//! SFTP backend (pure Rust: `russh` + `russh-sftp`) with trust-on-first-use host keys.

use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use russh::client::{self, Handle};
use russh::keys::{HashAlg, PrivateKeyWithHashAlg, PublicKeyOrCertificate, load_secret_key};
use russh_sftp::client::SftpSession;
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::protocol::StatusCode;
use tokio::io::AsyncWriteExt;

use crate::known_hosts::{HostKeyStatus, KnownHosts};
use crate::path;
use crate::vfs::{Entry, EntryKind, RemoteFs, Sink, Source};
use crate::{Error, Protocol, Result, Site};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);

/// Host-key problem detected during the handshake, reported after `connect` fails.
#[derive(Debug, Clone)]
enum KeyIssue {
    Unknown { fingerprint: String, key: String },
    Mismatch { expected: String, actual: String },
}

struct ClientHandler {
    host: String,
    port: u16,
    known_hosts: KnownHosts,
    issue: Arc<StdMutex<Option<KeyIssue>>>,
}

impl client::Handler for ClientHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> std::result::Result<bool, Self::Error> {
        let key = server_public_key.public_key();
        let openssh = key.to_openssh().unwrap_or_default();
        match self.known_hosts.check(&self.host, self.port, &openssh) {
            HostKeyStatus::Trusted => Ok(true),
            HostKeyStatus::Unknown => {
                *self.issue.lock().unwrap() = Some(KeyIssue::Unknown {
                    fingerprint: key.fingerprint(HashAlg::Sha256).to_string(),
                    key: openssh,
                });
                Ok(false)
            }
            HostKeyStatus::Mismatch(expected) => {
                *self.issue.lock().unwrap() = Some(KeyIssue::Mismatch {
                    expected,
                    actual: openssh,
                });
                Ok(false)
            }
        }
    }
}

/// Live SFTP session.
pub struct SftpFs {
    session: Handle<ClientHandler>,
    sftp: SftpSession,
}

fn map_sftp(e: SftpError) -> Error {
    match e {
        SftpError::Status(status) => {
            let msg = status.error_message.clone();
            match status.status_code {
                StatusCode::NoSuchFile => Error::NotFound(msg),
                StatusCode::PermissionDenied => Error::PermissionDenied(msg),
                StatusCode::OpUnsupported => Error::Unsupported(msg),
                _ => Error::Protocol(format!("{:?}: {msg}", status.status_code)),
            }
        }
        SftpError::IO(m) => Error::Connection(m),
        SftpError::Timeout => Error::Connection("timeout".into()),
        other => Error::Protocol(other.to_string()),
    }
}

impl SftpFs {
    pub async fn connect(site: &Site) -> Result<Self> {
        Self::connect_with(site, KnownHosts::load_default()?).await
    }

    /// Connects using an explicit known-hosts store (used by tests).
    pub async fn connect_with(site: &Site, known_hosts: KnownHosts) -> Result<Self> {
        let issue = Arc::new(StdMutex::new(None));
        let handler = ClientHandler {
            host: site.host.clone(),
            port: site.port,
            known_hosts,
            issue: issue.clone(),
        };
        let config = Arc::new(client::Config {
            inactivity_timeout: Some(Duration::from_secs(600)),
            keepalive_interval: Some(Duration::from_secs(30)),
            ..Default::default()
        });
        let connecting = client::connect(config, (site.host.as_str(), site.port), handler);
        let result = tokio::time::timeout(CONNECT_TIMEOUT, connecting)
            .await
            .map_err(|_| Error::Connection(format!("timed out connecting to {}", site.host)))?;

        let mut session = match result {
            Ok(s) => s,
            Err(e) => {
                let found = issue.lock().unwrap().take();
                return Err(match found {
                    Some(KeyIssue::Unknown { fingerprint, key }) => Error::UnknownHostKey {
                        host: site.host.clone(),
                        port: site.port,
                        fingerprint,
                        key,
                    },
                    Some(KeyIssue::Mismatch { expected, actual }) => Error::HostKeyMismatch {
                        host: site.host.clone(),
                        expected,
                        actual,
                    },
                    None => Error::Connection(e.to_string()),
                });
            }
        };

        let secret = site.password.clone().unwrap_or_default();
        let auth = if !site.key_path.trim().is_empty() {
            let passphrase = (!secret.is_empty()).then_some(secret.as_str());
            let key = load_secret_key(site.key_path.trim(), passphrase)
                .map_err(|e| Error::Auth(format!("cannot load private key: {e}")))?;
            let hash = session
                .best_supported_rsa_hash()
                .await
                .map_err(|e| Error::Connection(e.to_string()))?
                .flatten();
            session
                .authenticate_publickey(
                    site.username.clone(),
                    PrivateKeyWithHashAlg::new(Arc::new(key), hash),
                )
                .await
        } else {
            session
                .authenticate_password(site.username.clone(), secret)
                .await
        }
        .map_err(|e| Error::Auth(e.to_string()))?;
        if !auth.success() {
            return Err(Error::Auth("the server rejected the credentials".into()));
        }

        let channel = session
            .channel_open_session()
            .await
            .map_err(|e| Error::Connection(e.to_string()))?;
        channel
            .request_subsystem(true, "sftp")
            .await
            .map_err(|e| Error::Connection(e.to_string()))?;
        let sftp = SftpSession::new(channel.into_stream())
            .await
            .map_err(map_sftp)?;
        Ok(Self { session, sftp })
    }
}

fn to_entry(dir: &str, name: &str, meta: &russh_sftp::client::fs::Metadata) -> Entry {
    let kind = if meta.is_dir() {
        EntryKind::Dir
    } else if meta.is_symlink() {
        EntryKind::Symlink
    } else {
        EntryKind::File
    };
    Entry {
        name: name.to_owned(),
        path: path::join(dir, name),
        kind,
        size: if kind == EntryKind::Dir {
            0
        } else {
            meta.size.unwrap_or(0)
        },
        modified: meta
            .mtime
            .and_then(|t| DateTime::<Utc>::from_timestamp(t as i64, 0)),
        permissions: meta.permissions.map(|p| p & 0o777),
    }
}

#[async_trait]
impl RemoteFs for SftpFs {
    fn protocol(&self) -> Protocol {
        Protocol::Sftp
    }

    async fn home(&self) -> Result<String> {
        Ok(path::normalize(
            &self.sftp.canonicalize(".").await.map_err(map_sftp)?,
        ))
    }

    async fn list(&self, dir: &str) -> Result<Vec<Entry>> {
        let dir = path::normalize(dir);
        let rd = self.sftp.read_dir(dir.clone()).await.map_err(map_sftp)?;
        let mut out = Vec::new();
        for de in rd {
            let name = de.file_name();
            if name == "." || name == ".." {
                continue;
            }
            let mut entry = to_entry(&dir, &name, &de.metadata());
            // Resolve links so folders behave like folders.
            if entry.kind == EntryKind::Symlink
                && let Ok(target) = self.sftp.metadata(entry.path.clone()).await
                && target.is_dir()
            {
                entry.kind = EntryKind::Dir;
                entry.size = 0;
            }
            out.push(entry);
        }
        Ok(out)
    }

    async fn stat(&self, p: &str) -> Result<Entry> {
        let p = path::normalize(p);
        let meta = self.sftp.metadata(p.clone()).await.map_err(map_sftp)?;
        let parent = path::parent(&p).unwrap_or_else(|| "/".into());
        let mut e = to_entry(&parent, &path::file_name(&p), &meta);
        e.path = p;
        Ok(e)
    }

    async fn mkdir(&self, p: &str) -> Result<()> {
        self.sftp
            .create_dir(path::normalize(p))
            .await
            .map_err(map_sftp)
    }

    async fn remove_file(&self, p: &str) -> Result<()> {
        self.sftp
            .remove_file(path::normalize(p))
            .await
            .map_err(map_sftp)
    }

    async fn remove_dir(&self, p: &str) -> Result<()> {
        self.sftp
            .remove_dir(path::normalize(p))
            .await
            .map_err(map_sftp)
    }

    async fn rename(&self, from: &str, to: &str) -> Result<()> {
        self.sftp
            .rename(path::normalize(from), path::normalize(to))
            .await
            .map_err(map_sftp)
    }

    async fn download(&self, p: &str, sink: Sink<'_>) -> Result<u64> {
        let mut file = self.sftp.open(path::normalize(p)).await.map_err(map_sftp)?;
        let n = tokio::io::copy(&mut file, sink).await?;
        sink.flush().await?;
        file.shutdown().await.ok();
        Ok(n)
    }

    async fn upload(&self, p: &str, source: Source<'_>, _size: u64) -> Result<u64> {
        let mut file = self
            .sftp
            .create(path::normalize(p))
            .await
            .map_err(map_sftp)?;
        let n = tokio::io::copy(source, &mut file).await?;
        file.flush().await?;
        file.shutdown().await?;
        Ok(n)
    }

    async fn disconnect(&self) -> Result<()> {
        self.sftp.close().await.ok();
        self.session
            .disconnect(russh::Disconnect::ByApplication, "bye", "en")
            .await
            .map_err(|e| Error::Connection(e.to_string()))
    }
}
