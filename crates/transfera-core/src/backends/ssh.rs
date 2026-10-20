//! SSH session setup shared by the SFTP and SCP backends: handshake, trust-on-first-use host
//! keys and password / private-key authentication.

use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use russh::client::{self, Handle};
use russh::keys::{HashAlg, PrivateKeyWithHashAlg, PublicKeyOrCertificate, load_secret_key};

use crate::known_hosts::{HostKeyStatus, KnownHosts};
use crate::{Error, Result, Site};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);

/// Host-key problem detected during the handshake, reported after `connect` fails.
#[derive(Debug, Clone)]
enum KeyIssue {
    Unknown { fingerprint: String, key: String },
    Mismatch { expected: String, actual: String },
}

pub struct ClientHandler {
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

/// Opens an authenticated SSH session to `site`.
pub async fn connect(site: &Site, known_hosts: KnownHosts) -> Result<Handle<ClientHandler>> {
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
    Ok(session)
}

/// Closes an SSH session politely.
pub async fn disconnect(session: &Handle<ClientHandler>) -> Result<()> {
    session
        .disconnect(russh::Disconnect::ByApplication, "bye", "en")
        .await
        .map_err(|e| Error::Connection(e.to_string()))
}
