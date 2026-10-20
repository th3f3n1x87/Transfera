//! SFTP backend (pure Rust: `russh` + `russh-sftp`) with trust-on-first-use host keys.

use std::io::SeekFrom;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use russh::client::Handle;
use russh_sftp::client::SftpSession;
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::protocol::{OpenFlags, StatusCode};
use tokio::io::{AsyncSeekExt, AsyncWriteExt};

use super::ssh::{self, ClientHandler};
use crate::known_hosts::KnownHosts;
use crate::path;
use crate::vfs::{Entry, EntryKind, RemoteFs, Sink, Source};
use crate::{Error, Protocol, Result, Site};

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
                StatusCode::NoConnection | StatusCode::ConnectionLost => Error::Connection(msg),
                _ => Error::Protocol(format!("{:?}: {msg}", status.status_code)),
            }
        }
        SftpError::IO(m) => Error::Connection(m),
        SftpError::Timeout => Error::Connection("timeout".into()),
        // The channel went away under us (session closed, network drop…).
        SftpError::UnexpectedBehavior(m) => Error::Connection(m),
        other => Error::Protocol(other.to_string()),
    }
}

impl SftpFs {
    pub async fn connect(site: &Site) -> Result<Self> {
        Self::connect_with(site, KnownHosts::load_default()?).await
    }

    /// Connects using an explicit known-hosts store (used by tests).
    pub async fn connect_with(site: &Site, known_hosts: KnownHosts) -> Result<Self> {
        let session = ssh::connect(site, known_hosts).await?;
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

    fn can_resume_download(&self) -> bool {
        true
    }

    fn can_resume_upload(&self) -> bool {
        true
    }

    async fn download_from(&self, p: &str, offset: u64, sink: Sink<'_>) -> Result<u64> {
        let mut file = self.sftp.open(path::normalize(p)).await.map_err(map_sftp)?;
        file.seek(SeekFrom::Start(offset)).await?;
        let n = tokio::io::copy(&mut file, sink).await?;
        sink.flush().await?;
        file.shutdown().await.ok();
        Ok(n)
    }

    async fn upload_from(
        &self,
        p: &str,
        offset: u64,
        source: Source<'_>,
        size: u64,
    ) -> Result<u64> {
        if offset == 0 {
            return self.upload(p, source, size).await;
        }
        let mut file = self
            .sftp
            .open_with_flags(path::normalize(p), OpenFlags::WRITE)
            .await
            .map_err(map_sftp)?;
        file.seek(SeekFrom::Start(offset)).await?;
        let n = tokio::io::copy(source, &mut file).await?;
        file.flush().await?;
        file.shutdown().await?;
        Ok(n)
    }

    async fn disconnect(&self) -> Result<()> {
        self.sftp.close().await.ok();
        ssh::disconnect(&self.session).await
    }
}
