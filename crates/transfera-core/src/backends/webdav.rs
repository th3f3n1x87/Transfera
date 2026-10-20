//! WebDAV backend (Nextcloud, ownCloud, Apache mod_dav, NAS boxes…) over `reqwest`.

use async_trait::async_trait;
use bytes::Bytes;
use chrono::{DateTime, Utc};
use futures::StreamExt;
use percent_encoding::{AsciiSet, CONTROLS, percent_decode_str, utf8_percent_encode};
use quick_xml::events::Event;
use quick_xml::{Reader, XmlVersion};
use reqwest::{Client, Method, StatusCode};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::path;
use crate::vfs::{Entry, EntryKind, RemoteFs, Sink, Source};
use crate::{Error, Protocol, Result, Site};

/// Characters escaped inside a path segment.
const SEGMENT: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'[')
    .add(b']')
    .add(b'^')
    .add(b'`')
    .add(b'{')
    .add(b'|')
    .add(b'}');

const PROPFIND_BODY: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:"><d:prop><d:resourcetype/><d:getcontentlength/><d:getlastmodified/></d:prop></d:propfind>"#;

pub struct WebDavFs {
    client: Client,
    /// `https://host:port` without trailing slash.
    origin: String,
    /// Server-side mount point, e.g. `/remote.php/dav/files/alice` (no trailing slash, may be empty).
    base: String,
    username: String,
    password: Option<String>,
}

fn http_err(status: StatusCode, what: &str) -> Error {
    match status {
        StatusCode::UNAUTHORIZED => Error::Auth(format!("{what}: 401 Unauthorized")),
        StatusCode::FORBIDDEN => Error::PermissionDenied(what.to_owned()),
        StatusCode::NOT_FOUND => Error::NotFound(what.to_owned()),
        StatusCode::METHOD_NOT_ALLOWED if what.starts_with("MKCOL") => {
            Error::AlreadyExists(what.to_owned())
        }
        // Gateway / overload errors are usually temporary.
        StatusCode::BAD_GATEWAY | StatusCode::SERVICE_UNAVAILABLE | StatusCode::GATEWAY_TIMEOUT => {
            Error::Connection(format!("{what}: HTTP {status}"))
        }
        s => Error::Protocol(format!("{what}: HTTP {s}")),
    }
}

fn net_err(e: reqwest::Error) -> Error {
    Error::Connection(e.to_string())
}

impl WebDavFs {
    pub async fn connect(site: &Site) -> Result<Self> {
        let client = Client::builder()
            .danger_accept_invalid_certs(site.accept_invalid_certs)
            .connect_timeout(std::time::Duration::from_secs(20))
            .user_agent(concat!("Transfera/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(net_err)?;
        let scheme = if site.use_tls { "https" } else { "http" };
        let base = path::normalize(&site.initial_path);
        let fs = Self {
            client,
            origin: format!("{scheme}://{}:{}", site.host, site.port),
            base: if base == "/" { String::new() } else { base },
            username: site.username.clone(),
            password: site.password.clone(),
        };
        // Probe the root so authentication errors surface at connect time.
        fs.propfind("/", "0").await?;
        Ok(fs)
    }

    fn url(&self, p: &str) -> String {
        let full = format!("{}{}", self.base, path::normalize(p));
        let encoded: Vec<String> = full
            .split('/')
            .map(|seg| utf8_percent_encode(seg, SEGMENT).to_string())
            .collect();
        format!("{}{}", self.origin, encoded.join("/"))
    }

    fn request(&self, method: Method, p: &str) -> reqwest::RequestBuilder {
        let mut rb = self.client.request(method, self.url(p));
        if !self.username.is_empty() {
            rb = rb.basic_auth(&self.username, self.password.as_ref());
        }
        rb
    }

    async fn propfind(&self, p: &str, depth: &str) -> Result<Vec<Entry>> {
        let resp = self
            .request(Method::from_bytes(b"PROPFIND").unwrap(), p)
            .header("Depth", depth)
            .header("Content-Type", "application/xml; charset=utf-8")
            .body(PROPFIND_BODY)
            .send()
            .await
            .map_err(net_err)?;
        let status = resp.status();
        if status != StatusCode::MULTI_STATUS && !status.is_success() {
            return Err(http_err(status, &format!("PROPFIND {p}")));
        }
        let text = resp.text().await.map_err(net_err)?;
        parse_multistatus(&text, &self.base)
    }

    async fn simple(&self, method: &str, p: &str) -> Result<()> {
        let resp = self
            .request(Method::from_bytes(method.as_bytes()).unwrap(), p)
            .send()
            .await
            .map_err(net_err)?;
        if resp.status().is_success() {
            Ok(())
        } else {
            Err(http_err(resp.status(), &format!("{method} {p}")))
        }
    }
}

/// Parses a `207 Multi-Status` PROPFIND response into entries relative to `base`.
pub fn parse_multistatus(xml: &str, base: &str) -> Result<Vec<Entry>> {
    #[derive(Default)]
    struct Item {
        href: String,
        dir: bool,
        size: u64,
        modified: Option<DateTime<Utc>>,
    }

    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut items = Vec::new();
    let mut cur: Option<Item> = None;
    // Text of the element currently open; entity references arrive as separate events.
    let mut text = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let name = e.local_name().as_ref().to_ascii_lowercase();
                match name.as_str() {
                    "response" => cur = Some(Item::default()),
                    "collection" => {
                        if let Some(c) = cur.as_mut() {
                            c.dir = true;
                        }
                    }
                    _ => {}
                }
                text.clear();
            }
            Ok(Event::Empty(e)) => {
                if e.local_name().as_ref().eq_ignore_ascii_case("collection")
                    && let Some(c) = cur.as_mut()
                {
                    c.dir = true;
                }
            }
            Ok(Event::Text(t)) => text.push_str(&t.xml_content(XmlVersion::Implicit1_0)),
            Ok(Event::GeneralRef(r)) => {
                let resolved = match r.resolve_char_ref() {
                    Ok(Some(ch)) => Some(ch),
                    _ => match r.as_ref() {
                        "amp" => Some('&'),
                        "lt" => Some('<'),
                        "gt" => Some('>'),
                        "quot" => Some('"'),
                        "apos" => Some('\''),
                        _ => None,
                    },
                };
                if let Some(ch) = resolved {
                    text.push(ch);
                }
            }
            Ok(Event::End(e)) => {
                let name = e.local_name().as_ref().to_ascii_lowercase();
                if let Some(c) = cur.as_mut() {
                    let value = text.trim();
                    match name.as_str() {
                        "href" => c.href.push_str(value),
                        "getcontentlength" => c.size = value.parse().unwrap_or(0),
                        "getlastmodified" => {
                            c.modified = DateTime::parse_from_rfc2822(value)
                                .ok()
                                .map(|d| d.with_timezone(&Utc))
                        }
                        _ => {}
                    }
                }
                if name == "response"
                    && let Some(c) = cur.take()
                {
                    items.push(c);
                }
                text.clear();
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(Error::Protocol(format!("invalid PROPFIND XML: {e}"))),
            _ => {}
        }
    }

    Ok(items
        .into_iter()
        .map(|it| {
            // href may be absolute (`http://host/a/b`) or a path; strip origin and base.
            let mut href = it.href.as_str();
            if let Some(idx) = href.find("://") {
                href = href[idx + 3..]
                    .find('/')
                    .map_or("/", |i| &href[idx + 3 + i..]);
            }
            let decoded = percent_decode_str(href).decode_utf8_lossy().into_owned();
            let rel = decoded.strip_prefix(base).unwrap_or(&decoded);
            let p = path::normalize(rel);
            Entry {
                name: path::file_name(&p),
                path: p,
                kind: if it.dir {
                    EntryKind::Dir
                } else {
                    EntryKind::File
                },
                size: if it.dir { 0 } else { it.size },
                modified: it.modified,
                permissions: None,
            }
        })
        .collect())
}

#[async_trait]
impl RemoteFs for WebDavFs {
    fn protocol(&self) -> Protocol {
        Protocol::WebDav
    }

    async fn home(&self) -> Result<String> {
        Ok("/".into())
    }

    async fn list(&self, dir: &str) -> Result<Vec<Entry>> {
        let dir = path::normalize(dir);
        let entries = self.propfind(&dir, "1").await?;
        Ok(entries.into_iter().filter(|e| e.path != dir).collect())
    }

    async fn stat(&self, p: &str) -> Result<Entry> {
        let p = path::normalize(p);
        let mut entries = self.propfind(&p, "0").await?;
        let mut e = entries.pop().ok_or_else(|| Error::NotFound(p.clone()))?;
        e.path = p.clone();
        e.name = path::file_name(&p);
        Ok(e)
    }

    async fn mkdir(&self, p: &str) -> Result<()> {
        self.simple("MKCOL", p).await
    }

    async fn remove_file(&self, p: &str) -> Result<()> {
        self.simple("DELETE", p).await
    }

    async fn remove_dir(&self, p: &str) -> Result<()> {
        self.simple("DELETE", &format!("{}/", path::normalize(p)))
            .await
    }

    async fn rename(&self, from: &str, to: &str) -> Result<()> {
        let resp = self
            .request(Method::from_bytes(b"MOVE").unwrap(), from)
            .header("Destination", self.url(to))
            .header("Overwrite", "F")
            .send()
            .await
            .map_err(net_err)?;
        match resp.status() {
            s if s.is_success() => Ok(()),
            StatusCode::PRECONDITION_FAILED => Err(Error::AlreadyExists(to.to_owned())),
            s => Err(http_err(s, &format!("MOVE {from}"))),
        }
    }

    async fn download(&self, p: &str, sink: Sink<'_>) -> Result<u64> {
        self.download_from(p, 0, sink).await
    }

    fn can_resume_download(&self) -> bool {
        true
    }

    async fn download_from(&self, p: &str, offset: u64, sink: Sink<'_>) -> Result<u64> {
        let mut rb = self.request(Method::GET, p);
        if offset > 0 {
            rb = rb.header("Range", format!("bytes={offset}-"));
        }
        let resp = rb.send().await.map_err(net_err)?;
        if !resp.status().is_success() {
            return Err(http_err(resp.status(), &format!("GET {p}")));
        }
        // A server ignoring `Range` answers 200 with the whole body: drop the prefix ourselves.
        let mut skip = if resp.status() == StatusCode::PARTIAL_CONTENT {
            0
        } else {
            offset
        };
        let mut stream = resp.bytes_stream();
        let mut n = 0u64;
        while let Some(chunk) = stream.next().await {
            let mut chunk = chunk.map_err(net_err)?;
            if skip > 0 {
                let drop = skip.min(chunk.len() as u64);
                skip -= drop;
                chunk = chunk.slice(drop as usize..);
                if chunk.is_empty() {
                    continue;
                }
            }
            sink.write_all(&chunk).await?;
            n += chunk.len() as u64;
        }
        sink.flush().await?;
        Ok(n)
    }

    async fn upload(&self, p: &str, source: Source<'_>, size: u64) -> Result<u64> {
        // Pump the borrowed reader through a channel so the request body can be `'static`.
        let (tx, rx) = tokio::sync::mpsc::channel::<std::io::Result<Bytes>>(4);
        let body_stream = futures::stream::unfold(rx, |mut rx| async move {
            rx.recv().await.map(|item| (item, rx))
        });
        let request = self
            .request(Method::PUT, p)
            .header("Content-Length", size.to_string())
            .body(reqwest::Body::wrap_stream(body_stream))
            .send();

        let pump = async move {
            let mut total = 0u64;
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                let n = match source.read(&mut buf).await {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(e) => {
                        let msg = e.to_string();
                        let kind = e.kind();
                        let _ = tx.send(Err(std::io::Error::new(kind, msg))).await;
                        return Err(e);
                    }
                };
                total += n as u64;
                if tx
                    .send(Ok(Bytes::copy_from_slice(&buf[..n])))
                    .await
                    .is_err()
                {
                    break; // request aborted; its error is reported below
                }
            }
            Ok(total)
        };

        let (sent, resp) = tokio::join!(pump, request);
        let total = sent?;
        let resp = resp.map_err(net_err)?;
        if resp.status().is_success() {
            Ok(total)
        } else {
            Err(http_err(resp.status(), &format!("PUT {p}")))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nextcloud_style_multistatus() {
        let xml = r#"<?xml version="1.0"?>
<d:multistatus xmlns:d="DAV:">
  <d:response>
    <d:href>/remote.php/dav/files/alice/Docs/</d:href>
    <d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype>
      <d:getlastmodified>Mon, 01 Jan 2024 10:00:00 GMT</d:getlastmodified></d:prop></d:propstat>
  </d:response>
  <d:response>
    <d:href>/remote.php/dav/files/alice/Docs/My%20Report.pdf</d:href>
    <d:propstat><d:prop><d:resourcetype/><d:getcontentlength>2048</d:getcontentlength>
      <d:getlastmodified>Tue, 02 Jan 2024 11:00:00 GMT</d:getlastmodified></d:prop></d:propstat>
  </d:response>
  <d:response>
    <d:href>http://cloud.example.com/remote.php/dav/files/alice/Docs/Sub/</d:href>
    <d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop></d:propstat>
  </d:response>
</d:multistatus>"#;
        let entries = parse_multistatus(xml, "/remote.php/dav/files/alice").unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].path, "/Docs");
        assert!(entries[0].is_dir());
        assert_eq!(entries[1].name, "My Report.pdf");
        assert_eq!(entries[1].size, 2048);
        assert!(entries[1].modified.is_some());
        assert_eq!(entries[2].path, "/Docs/Sub");
        assert!(entries[2].is_dir());
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse_multistatus("<a><b></a>", "").is_err());
    }
}
