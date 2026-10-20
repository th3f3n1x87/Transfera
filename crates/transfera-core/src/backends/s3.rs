//! S3-compatible object storage backend (AWS, MinIO, Backblaze B2, Wasabi, Cloudflare R2…).
//!
//! Objects are presented as a file tree: `/` delimited prefixes become folders and
//! empty `prefix/` marker objects are used to create folders explicitly.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use s3::creds::Credentials;
use s3::error::S3Error;
use s3::{Bucket, Region};
use tokio::io::AsyncWriteExt;

use crate::path;
use crate::vfs::{Entry, EntryKind, RemoteFs, Sink, Source};
use crate::{Error, Protocol, Result, Site};

pub struct S3Fs {
    bucket: Box<Bucket>,
}

fn map_err(e: S3Error) -> Error {
    match &e {
        S3Error::HttpFailWithBody(code, body) => match code {
            401 | 403 => {
                if body.contains("SignatureDoesNotMatch") || body.contains("InvalidAccessKeyId") {
                    Error::Auth(body.clone())
                } else {
                    Error::PermissionDenied(body.clone())
                }
            }
            404 => Error::NotFound(body.clone()),
            // InternalError / SlowDown: S3 asks clients to retry.
            500 | 502 | 503 | 504 => Error::Connection(format!("HTTP {code}: {body}")),
            _ => Error::Protocol(format!("HTTP {code}: {body}")),
        },
        S3Error::Credentials(c) => Error::Auth(c.to_string()),
        _ => {
            let msg = e.to_string();
            if msg.contains("error sending request") || msg.contains("connect") {
                Error::Connection(msg)
            } else {
                Error::Protocol(msg)
            }
        }
    }
}

/// `/a/b` → `a/b`
fn key_of(p: &str) -> String {
    path::normalize(p).trim_start_matches('/').to_owned()
}

/// `/a/b` → `a/b/`, `/` → ``
fn prefix_of(p: &str) -> String {
    let k = key_of(p);
    if k.is_empty() { k } else { format!("{k}/") }
}

impl S3Fs {
    pub async fn connect(site: &Site) -> Result<Self> {
        let region_name = if site.region.trim().is_empty() {
            "us-east-1".to_owned()
        } else {
            site.region.trim().to_owned()
        };
        let region = if site.host.trim().is_empty() {
            region_name
                .parse::<Region>()
                .map_err(|e| Error::Config(format!("invalid region: {e}")))?
        } else {
            let scheme = if site.use_tls { "https" } else { "http" };
            let default_port = if site.use_tls { 443 } else { 80 };
            let endpoint = if site.port == 0 || site.port == default_port {
                format!("{scheme}://{}", site.host.trim())
            } else {
                format!("{scheme}://{}:{}", site.host.trim(), site.port)
            };
            Region::Custom {
                region: region_name,
                endpoint,
            }
        };
        let credentials = Credentials::new(
            Some(&site.username),
            site.password.as_deref(),
            None,
            None,
            None,
        )
        .map_err(|e| Error::Auth(e.to_string()))?;
        let mut bucket = Bucket::new(site.bucket.trim(), region, credentials).map_err(map_err)?;
        if site.path_style {
            bucket = bucket.with_path_style();
        }
        let fs = Self { bucket };
        // Probe so bad credentials / bucket names fail at connect time.
        fs.bucket
            .list_page(String::new(), Some("/".into()), None, None, Some(1))
            .await
            .map_err(map_err)?;
        Ok(fs)
    }
}

#[async_trait]
impl RemoteFs for S3Fs {
    fn protocol(&self) -> Protocol {
        Protocol::S3
    }

    async fn home(&self) -> Result<String> {
        Ok("/".into())
    }

    async fn list(&self, dir: &str) -> Result<Vec<Entry>> {
        let dir = path::normalize(dir);
        let prefix = prefix_of(&dir);
        let pages = self
            .bucket
            .list(prefix.clone(), Some("/".into()))
            .await
            .map_err(map_err)?;
        let mut out = Vec::new();
        for page in pages {
            for cp in page.common_prefixes.unwrap_or_default() {
                let name = cp.prefix[prefix.len()..].trim_end_matches('/').to_owned();
                if name.is_empty() {
                    continue;
                }
                out.push(Entry {
                    path: path::join(&dir, &name),
                    name,
                    kind: EntryKind::Dir,
                    size: 0,
                    modified: None,
                    permissions: None,
                });
            }
            for obj in page.contents {
                let name = obj.key[prefix.len().min(obj.key.len())..].to_owned();
                if name.is_empty() || name.contains('/') {
                    continue; // the folder marker itself
                }
                out.push(Entry {
                    path: path::join(&dir, &name),
                    name,
                    kind: EntryKind::File,
                    size: obj.size,
                    modified: DateTime::parse_from_rfc3339(&obj.last_modified)
                        .ok()
                        .map(|d| d.with_timezone(&Utc)),
                    permissions: None,
                });
            }
        }
        Ok(out)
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
        if let Ok((head, code)) = self.bucket.head_object(key_of(&p)).await
            && code < 300
        {
            return Ok(Entry {
                name,
                path: p,
                kind: EntryKind::File,
                size: head.content_length.unwrap_or(0).max(0) as u64,
                modified: head
                    .last_modified
                    .and_then(|d| DateTime::parse_from_rfc2822(&d).ok())
                    .map(|d| d.with_timezone(&Utc)),
                permissions: None,
            });
        }
        // A "folder" exists if anything lives under its prefix.
        let page = self
            .bucket
            .list_page(prefix_of(&p), Some("/".into()), None, None, Some(1))
            .await
            .map_err(map_err)?
            .0;
        if page.contents.is_empty() && page.common_prefixes.unwrap_or_default().is_empty() {
            return Err(Error::NotFound(p));
        }
        Ok(Entry {
            name,
            path: p,
            kind: EntryKind::Dir,
            size: 0,
            modified: None,
            permissions: None,
        })
    }

    async fn mkdir(&self, p: &str) -> Result<()> {
        self.bucket
            .put_object(prefix_of(p), b"")
            .await
            .map_err(map_err)?;
        Ok(())
    }

    async fn remove_file(&self, p: &str) -> Result<()> {
        self.bucket
            .delete_object(key_of(p))
            .await
            .map_err(map_err)?;
        Ok(())
    }

    async fn remove_dir(&self, p: &str) -> Result<()> {
        // Deleting a missing marker is not an error in S3.
        self.bucket
            .delete_object(prefix_of(p))
            .await
            .map_err(map_err)?;
        Ok(())
    }

    async fn rename(&self, from: &str, to: &str) -> Result<()> {
        let entry = self.stat(from).await?;
        if entry.is_dir() {
            return Err(Error::Unsupported(
                "renaming folders is not supported on S3".into(),
            ));
        }
        self.bucket
            .copy_object_internal(key_of(from), key_of(to))
            .await
            .map_err(map_err)?;
        self.remove_file(from).await
    }

    async fn download(&self, p: &str, sink: Sink<'_>) -> Result<u64> {
        let mut counter = CountingWriter { inner: sink, n: 0 };
        let code = self
            .bucket
            .get_object_to_writer(key_of(p), &mut counter)
            .await
            .map_err(map_err)?;
        if code >= 300 {
            return Err(Error::Protocol(format!("GET {p}: HTTP {code}")));
        }
        counter.inner.flush().await?;
        Ok(counter.n)
    }

    fn can_resume_download(&self) -> bool {
        true
    }

    async fn download_from(&self, p: &str, offset: u64, sink: Sink<'_>) -> Result<u64> {
        if offset == 0 {
            return self.download(p, sink).await;
        }
        let mut counter = CountingWriter { inner: sink, n: 0 };
        let code = self
            .bucket
            .get_object_range_to_writer(key_of(p), offset, None, &mut counter)
            .await
            .map_err(map_err)?;
        if code >= 300 {
            return Err(Error::Protocol(format!("GET {p}: HTTP {code}")));
        }
        counter.inner.flush().await?;
        Ok(counter.n)
    }

    async fn upload(&self, p: &str, source: Source<'_>, _size: u64) -> Result<u64> {
        let resp = self
            .bucket
            .put_object_stream(source, key_of(p))
            .await
            .map_err(map_err)?;
        Ok(resp.uploaded_bytes() as u64)
    }
}

/// Counts bytes passing through an `AsyncWrite`.
struct CountingWriter<'a> {
    inner: Sink<'a>,
    n: u64,
}

impl tokio::io::AsyncWrite for CountingWriter<'_> {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        let poll = std::pin::Pin::new(&mut *self.inner).poll_write(cx, buf);
        if let std::task::Poll::Ready(Ok(n)) = poll {
            self.n += n as u64;
        }
        poll
    }

    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut *self.inner).poll_flush(cx)
    }

    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut *self.inner).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_prefixes() {
        assert_eq!(key_of("/a/b.txt"), "a/b.txt");
        assert_eq!(prefix_of("/"), "");
        assert_eq!(prefix_of("/photos/2024/"), "photos/2024/");
    }
}
