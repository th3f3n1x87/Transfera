//! FTP and FTPS (explicit `AUTH TLS` or implicit) backend built on `suppaftp`.

use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use suppaftp::list::{File, ListParser, PosixPexQuery};
use suppaftp::tokio::{AsyncRustlsConnector, AsyncRustlsFtpStream};
use suppaftp::types::FileType;
use suppaftp::{FtpError, Status};
use tokio::io::AsyncWriteExt;
use tokio::sync::Mutex;

use crate::path;
use crate::vfs::{Entry, EntryKind, RemoteFs, Sink, Source};
use crate::{Error, Protocol, Result, Site};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);

/// A single FTP control connection. Commands are serialised through a mutex.
pub struct FtpFs {
    stream: Mutex<AsyncRustlsFtpStream>,
    protocol: Protocol,
    mlsd: bool,
}

fn map_err(e: FtpError) -> Error {
    match e {
        FtpError::ConnectionError(io) => Error::Connection(io.to_string()),
        FtpError::SecureError(s) => Error::Connection(format!("TLS: {s}")),
        FtpError::UnexpectedResponse(resp) => {
            let body = String::from_utf8_lossy(&resp.body).trim().to_owned();
            let code = resp.status.code();
            match resp.status {
                Status::NotLoggedIn => Error::Auth(body),
                Status::FileUnavailable => Error::NotFound(body),
                // 421 service closing, 425/426 data connection problems, 450/451 transient
                // local errors: all worth retrying on a fresh connection.
                _ if matches!(code, 421 | 425 | 426 | 450 | 451) => {
                    Error::Connection(format!("{code} {body}"))
                }
                _ => Error::Protocol(format!("{code} {body}")),
            }
        }
        other => Error::Protocol(other.to_string()),
    }
}

fn tls_connector(site: &Site) -> AsyncRustlsConnector {
    let cfg = super::tls::client_config(site.accept_invalid_certs);
    AsyncRustlsConnector::from(tokio_rustls::TlsConnector::from(cfg))
}

impl FtpFs {
    pub async fn connect(site: &Site) -> Result<Self> {
        let addr = format!("{}:{}", site.host, site.port);
        let fut = async {
            let stream = if site.protocol == Protocol::Ftps && site.implicit_tls {
                AsyncRustlsFtpStream::connect_secure_implicit(
                    addr.as_str(),
                    tls_connector(site),
                    &site.host,
                )
                .await
                .map_err(map_err)?
            } else {
                let plain = AsyncRustlsFtpStream::connect(addr.as_str())
                    .await
                    .map_err(map_err)?;
                if site.protocol == Protocol::Ftps {
                    plain
                        .into_secure(tls_connector(site), &site.host)
                        .await
                        .map_err(map_err)?
                } else {
                    plain
                }
            };
            Ok::<_, Error>(stream)
        };
        let mut stream = tokio::time::timeout(CONNECT_TIMEOUT, fut)
            .await
            .map_err(|_| Error::Connection(format!("timed out connecting to {addr}")))??;

        if site.passive {
            stream.set_passive_nat_workaround(true);
        } else {
            stream = stream.active_mode(Duration::from_secs(30));
        }

        let user = if site.username.is_empty() {
            "anonymous"
        } else {
            site.username.as_str()
        };
        let pass = site.password.clone().unwrap_or_default();
        stream
            .login(user, pass.as_str())
            .await
            .map_err(|e| match map_err(e) {
                Error::Protocol(m) | Error::NotFound(m) => Error::Auth(m),
                other => other,
            })?;
        stream
            .transfer_type(FileType::Binary)
            .await
            .map_err(map_err)?;
        let mlsd = stream
            .feat()
            .await
            .map(|f| {
                f.keys()
                    .any(|k| k.eq_ignore_ascii_case("MLSD") || k.eq_ignore_ascii_case("MLST"))
            })
            .unwrap_or(false);

        Ok(Self {
            stream: Mutex::new(stream),
            protocol: site.protocol,
            mlsd,
        })
    }
}

fn file_to_entry(dir: &str, f: &File) -> Entry {
    let kind = if f.is_directory() {
        EntryKind::Dir
    } else if f.is_symlink() {
        EntryKind::Symlink
    } else {
        EntryKind::File
    };
    let mut mode = 0u32;
    for (i, who) in [
        PosixPexQuery::Owner,
        PosixPexQuery::Group,
        PosixPexQuery::Others,
    ]
    .into_iter()
    .enumerate()
    {
        let shift = 6 - 3 * i as u32;
        if f.can_read(who) {
            mode |= 4 << shift;
        }
        if f.can_write(who) {
            mode |= 2 << shift;
        }
        if f.can_execute(who) {
            mode |= 1 << shift;
        }
    }
    let modified = DateTime::<Utc>::from(f.modified());
    Entry {
        name: f.name().to_owned(),
        path: path::join(dir, f.name()),
        kind,
        size: if kind == EntryKind::Dir {
            0
        } else {
            f.size() as u64
        },
        // suppaftp yields UNIX_EPOCH when the date is unknown.
        modified: (modified.timestamp() > 0).then_some(modified),
        permissions: (mode != 0).then_some(mode),
    }
}

/// Parses raw `LIST`/`MLSD` output lines into entries, skipping `.`/`..` and junk lines.
pub fn parse_listing(dir: &str, lines: &[String], mlsd: bool) -> Vec<Entry> {
    lines
        .iter()
        .filter_map(|line| {
            let line = line.trim_end_matches(['\r', '\n']);
            if mlsd {
                ListParser::parse_mlsd(line).ok()
            } else {
                ListParser::parse_posix(line)
                    .or_else(|_| ListParser::parse_dos(line))
                    .ok()
            }
        })
        .filter(|f| f.name() != "." && f.name() != "..")
        .map(|f| file_to_entry(dir, &f))
        .collect()
}

#[async_trait]
impl RemoteFs for FtpFs {
    fn protocol(&self) -> Protocol {
        self.protocol
    }

    async fn home(&self) -> Result<String> {
        let pwd = self.stream.lock().await.pwd().await.map_err(map_err)?;
        Ok(path::normalize(&pwd))
    }

    async fn list(&self, dir: &str) -> Result<Vec<Entry>> {
        let dir = path::normalize(dir);
        let mut s = self.stream.lock().await;
        if self.mlsd
            && let Ok(lines) = s.mlsd(Some(&dir)).await
        {
            return Ok(parse_listing(&dir, &lines, true));
        }
        let lines = s.list(Some(&dir)).await.map_err(map_err)?;
        Ok(parse_listing(&dir, &lines, false))
    }

    async fn stat(&self, p: &str) -> Result<Entry> {
        let p = path::normalize(p);
        let name = path::file_name(&p);
        if p == "/" {
            return Ok(Entry {
                name: "/".into(),
                path: p,
                kind: EntryKind::Dir,
                size: 0,
                modified: None,
                permissions: None,
            });
        }
        let parent = path::parent(&p).unwrap_or_else(|| "/".into());
        self.list(&parent)
            .await?
            .into_iter()
            .find(|e| e.name == name)
            .ok_or(Error::NotFound(p))
    }

    async fn mkdir(&self, p: &str) -> Result<()> {
        self.stream
            .lock()
            .await
            .mkdir(path::normalize(p))
            .await
            .map_err(map_err)
    }

    async fn remove_file(&self, p: &str) -> Result<()> {
        self.stream
            .lock()
            .await
            .rm(path::normalize(p))
            .await
            .map_err(map_err)
    }

    async fn remove_dir(&self, p: &str) -> Result<()> {
        self.stream
            .lock()
            .await
            .rmdir(path::normalize(p))
            .await
            .map_err(map_err)
    }

    async fn rename(&self, from: &str, to: &str) -> Result<()> {
        self.stream
            .lock()
            .await
            .rename(path::normalize(from), path::normalize(to))
            .await
            .map_err(map_err)
    }

    async fn download(&self, p: &str, sink: Sink<'_>) -> Result<u64> {
        let mut s = self.stream.lock().await;
        let mut data = s
            .retr_as_stream(path::normalize(p))
            .await
            .map_err(map_err)?;
        let copied = tokio::io::copy(&mut data, sink).await;
        let finished = data.finish().await;
        let n = copied?;
        finished.map_err(map_err)?;
        sink.flush().await?;
        Ok(n)
    }

    async fn upload(&self, p: &str, source: Source<'_>, _size: u64) -> Result<u64> {
        let mut s = self.stream.lock().await;
        let mut data = s
            .put_with_stream(path::normalize(p))
            .await
            .map_err(map_err)?;
        let copied = tokio::io::copy(source, &mut data).await;
        let finished = data.finish().await;
        let n = copied?;
        finished.map_err(map_err)?;
        Ok(n)
    }

    fn can_resume_download(&self) -> bool {
        true
    }

    fn can_resume_upload(&self) -> bool {
        true
    }

    async fn download_from(&self, p: &str, offset: u64, sink: Sink<'_>) -> Result<u64> {
        let mut s = self.stream.lock().await;
        let offset = usize::try_from(offset)
            .map_err(|_| Error::Unsupported("offset too large for this platform".into()))?;
        s.resume_transfer(offset).await.map_err(map_err)?;
        let mut data = s
            .retr_as_stream(path::normalize(p))
            .await
            .map_err(map_err)?;
        let copied = tokio::io::copy(&mut data, sink).await;
        let finished = data.finish().await;
        let n = copied?;
        finished.map_err(map_err)?;
        sink.flush().await?;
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
        // APPE is far more widely supported than REST + STOR.
        let mut s = self.stream.lock().await;
        let mut data = s
            .append_with_stream(path::normalize(p))
            .await
            .map_err(map_err)?;
        let copied = tokio::io::copy(source, &mut data).await;
        let finished = data.finish().await;
        let n = copied?;
        finished.map_err(map_err)?;
        Ok(n)
    }

    async fn disconnect(&self) -> Result<()> {
        self.stream.lock().await.quit().await.map_err(map_err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_unix_and_dos_listings() {
        let lines = vec![
            "drwxr-xr-x    2 ftp      ftp          4096 Mar 01 12:00 pub".to_string(),
            "-rw-r--r--    1 ftp      ftp          1234 Jan 15  2024 readme.txt".to_string(),
            "drwxr-xr-x    2 ftp      ftp          4096 Mar 01 12:00 .".to_string(),
            "total 8".to_string(),
            "01-15-24  10:30AM                 2048 report.pdf".to_string(),
            "01-15-24  10:30AM       <DIR>          docs".to_string(),
        ];
        let entries = parse_listing("/root", &lines, false);
        let names: Vec<_> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["pub", "readme.txt", "report.pdf", "docs"]);
        assert!(entries[0].is_dir());
        assert_eq!(entries[1].size, 1234);
        assert_eq!(entries[1].path, "/root/readme.txt");
        assert_eq!(entries[1].permissions_string(), "-rw-r--r--");
        assert!(entries[3].is_dir());
    }

    #[test]
    fn parses_mlsd() {
        let lines = vec![
            "type=dir;modify=20240101120000;perm=el; photos".to_string(),
            "type=file;size=42;modify=20240101120000;perm=r; a.txt".to_string(),
            "type=cdir;modify=20240101120000; .".to_string(),
        ];
        let entries = parse_listing("/", &lines, true);
        assert_eq!(entries.len(), 2);
        assert!(entries[0].is_dir());
        assert_eq!(entries[1].size, 42);
        assert!(entries[1].modified.is_some());
    }
}
