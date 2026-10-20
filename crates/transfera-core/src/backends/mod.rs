//! Protocol implementations of [`RemoteFs`](crate::vfs::RemoteFs).

use std::sync::Arc;

use crate::{Error, Protocol, RemoteFs, Result, Site};

#[cfg(feature = "ftp")]
pub mod ftp;
pub mod local;
#[cfg(feature = "s3")]
pub mod s3;
#[cfg(feature = "scp")]
pub mod scp;
#[cfg(feature = "sftp")]
pub mod sftp;
#[cfg(any(feature = "sftp", feature = "scp"))]
pub mod ssh;
#[cfg(feature = "webdav")]
pub mod webdav;

#[cfg(feature = "ftp")]
pub(crate) mod tls;

/// Shared, thread-safe handle to a live connection.
pub type Connection = Arc<dyn RemoteFs>;

/// Opens a connection described by `site`.
///
/// For SFTP/SCP the host key is checked against [`crate::known_hosts`]; an unknown key yields
/// [`Error::UnknownHostKey`] so the UI can ask the user before retrying.
pub async fn connect(site: &Site) -> Result<Connection> {
    site.validate()?;
    let conn: Connection = match site.protocol {
        Protocol::Local => Arc::new(local::LocalFs::new(site.root.clone())),
        #[cfg(feature = "ftp")]
        Protocol::Ftp | Protocol::Ftps => Arc::new(ftp::FtpFs::connect(site).await?),
        #[cfg(feature = "sftp")]
        Protocol::Sftp => Arc::new(sftp::SftpFs::connect(site).await?),
        #[cfg(feature = "scp")]
        Protocol::Scp => Arc::new(scp::ScpFs::connect(site).await?),
        #[cfg(feature = "webdav")]
        Protocol::WebDav => Arc::new(webdav::WebDavFs::connect(site).await?),
        #[cfg(feature = "s3")]
        Protocol::S3 => Arc::new(s3::S3Fs::connect(site).await?),
        #[allow(unreachable_patterns)]
        p => {
            return Err(Error::Unsupported(format!(
                "{} support was not compiled in",
                p.label()
            )));
        }
    };
    Ok(conn)
}
