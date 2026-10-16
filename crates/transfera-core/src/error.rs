//! Unified error type shared by every backend.

use thiserror::Error;

/// Convenient result alias.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Everything that can go wrong while talking to a remote server.
#[derive(Debug, Error)]
pub enum Error {
    /// TCP/TLS/handshake failure.
    #[error("connection failed: {0}")]
    Connection(String),
    /// The server rejected the credentials.
    #[error("authentication failed: {0}")]
    Auth(String),
    /// The SSH host key has never been seen before; the user must decide whether to trust it.
    #[error("unknown host key for {host} ({fingerprint})")]
    UnknownHostKey {
        host: String,
        port: u16,
        fingerprint: String,
        /// Public key in OpenSSH format, ready to be stored in `known_hosts`.
        key: String,
    },
    /// The SSH host key differs from the stored one: possible man-in-the-middle attack.
    #[error("host key mismatch for {host}: expected {expected}, got {actual}")]
    HostKeyMismatch {
        host: String,
        expected: String,
        actual: String,
    },
    #[error("not found: {0}")]
    NotFound(String),
    #[error("permission denied: {0}")]
    PermissionDenied(String),
    #[error("already exists: {0}")]
    AlreadyExists(String),
    #[error("not supported: {0}")]
    Unsupported(String),
    #[error("cancelled")]
    Cancelled,
    #[error("invalid configuration: {0}")]
    Config(String),
    #[error("protocol error: {0}")]
    Protocol(String),
    #[error("I/O error: {0}")]
    Io(std::io::Error),
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        use std::io::ErrorKind;
        match e.kind() {
            ErrorKind::NotFound => Error::NotFound(e.to_string()),
            ErrorKind::PermissionDenied => Error::PermissionDenied(e.to_string()),
            ErrorKind::AlreadyExists => Error::AlreadyExists(e.to_string()),
            ErrorKind::Interrupted if e.to_string() == crate::transfer::CANCELLED_MSG => {
                Error::Cancelled
            }
            _ => Error::Io(e),
        }
    }
}

impl Error {
    /// Whether retrying the same operation could succeed (network hiccups, timeouts…).
    pub fn is_transient(&self) -> bool {
        matches!(self, Error::Connection(_) | Error::Io(_))
    }
}
