//! Saved connection profiles ("sites") and their TOML persistence.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{Error, Result};

/// Supported transfer protocols.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    #[default]
    Sftp,
    Ftp,
    Ftps,
    WebDav,
    S3,
    Local,
}

impl Protocol {
    /// Protocols a user can pick in the UI.
    pub const REMOTE: [Protocol; 5] = [
        Protocol::Sftp,
        Protocol::Ftp,
        Protocol::Ftps,
        Protocol::WebDav,
        Protocol::S3,
    ];

    pub fn default_port(self) -> u16 {
        match self {
            Protocol::Sftp => 22,
            Protocol::Ftp | Protocol::Ftps => 21,
            Protocol::WebDav | Protocol::S3 => 443,
            Protocol::Local => 0,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Protocol::Sftp => "SFTP",
            Protocol::Ftp => "FTP",
            Protocol::Ftps => "FTPS",
            Protocol::WebDav => "WebDAV",
            Protocol::S3 => "S3",
            Protocol::Local => "Local",
        }
    }

    /// URL-like scheme used for quick-connect strings.
    pub fn scheme(self) -> &'static str {
        match self {
            Protocol::Sftp => "sftp",
            Protocol::Ftp => "ftp",
            Protocol::Ftps => "ftps",
            Protocol::WebDav => "webdav",
            Protocol::S3 => "s3",
            Protocol::Local => "file",
        }
    }
}

/// A saved (or quick-connect) connection profile.
///
/// Passwords are *never* serialised: they live in the OS keyring (see [`crate::secrets`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Site {
    pub id: Uuid,
    pub name: String,
    pub protocol: Protocol,
    pub host: String,
    pub port: u16,
    pub username: String,
    /// Transient secret (password, key passphrase or S3 secret key). Not persisted in TOML.
    #[serde(skip)]
    pub password: Option<String>,
    /// Remember the password in the OS keyring.
    pub save_password: bool,
    /// Directory opened after connecting (empty = server default/home).
    pub initial_path: String,
    /// Optional free-form folder used to group sites in the sidebar.
    pub group: String,
    /// Accent colour index for the sidebar avatar.
    pub color: u8,
    /// SFTP: path to a private key (OpenSSH/PEM). Empty = password auth.
    pub key_path: String,
    /// FTP: use passive mode (recommended behind NAT).
    pub passive: bool,
    /// FTPS: implicit TLS (port 990) instead of explicit `AUTH TLS`.
    pub implicit_tls: bool,
    /// FTPS/WebDAV/S3: accept self-signed or otherwise invalid certificates.
    pub accept_invalid_certs: bool,
    /// WebDAV/S3: use HTTPS.
    pub use_tls: bool,
    /// S3: bucket name.
    pub bucket: String,
    /// S3: region (e.g. `eu-west-1`, `us-east-1` for MinIO).
    pub region: String,
    /// S3: use path-style URLs (needed by MinIO and most self-hosted stores).
    pub path_style: bool,
    /// Local backend: root directory (used by tests and the local pane).
    pub root: Option<PathBuf>,
}

impl Default for Site {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            name: String::new(),
            protocol: Protocol::Sftp,
            host: String::new(),
            port: Protocol::Sftp.default_port(),
            username: String::new(),
            password: None,
            save_password: true,
            initial_path: String::new(),
            group: String::new(),
            color: 0,
            key_path: String::new(),
            passive: true,
            implicit_tls: false,
            accept_invalid_certs: false,
            use_tls: true,
            bucket: String::new(),
            region: "us-east-1".into(),
            path_style: true,
            root: None,
        }
    }
}

impl Site {
    pub fn new(protocol: Protocol, host: impl Into<String>) -> Self {
        Self {
            protocol,
            host: host.into(),
            port: protocol.default_port(),
            ..Default::default()
        }
    }

    /// A site pointing at the local file system.
    pub fn local() -> Self {
        Self {
            name: "Local".into(),
            ..Self::new(Protocol::Local, "localhost")
        }
    }

    /// Short human label: the name, or `user@host`.
    pub fn display_name(&self) -> String {
        if !self.name.trim().is_empty() {
            return self.name.clone();
        }
        let host = if self.protocol == Protocol::S3 && self.host.is_empty() {
            &self.bucket
        } else {
            &self.host
        };
        if self.username.is_empty() || self.protocol == Protocol::S3 {
            host.clone()
        } else {
            format!("{}@{}", self.username, host)
        }
    }

    /// `sftp://user@host:22` style URL (without secrets).
    pub fn url(&self) -> String {
        let user = if self.username.is_empty() || self.protocol == Protocol::S3 {
            String::new()
        } else {
            format!("{}@", self.username)
        };
        format!(
            "{}://{}{}:{}",
            self.protocol.scheme(),
            user,
            self.host,
            self.port
        )
    }

    /// Checks the fields required by the selected protocol.
    pub fn validate(&self) -> Result<()> {
        if self.protocol == Protocol::Local {
            return Ok(());
        }
        if self.host.trim().is_empty() && self.protocol != Protocol::S3 {
            return Err(Error::Config("host is required".into()));
        }
        if self.protocol == Protocol::S3 && self.bucket.trim().is_empty() {
            return Err(Error::Config("bucket is required".into()));
        }
        Ok(())
    }

    /// Parses a quick-connect string such as `sftp://user@example.com:2222/var/www`.
    /// A bare host defaults to SFTP.
    pub fn parse_url(input: &str) -> Result<Self> {
        let input = input.trim();
        if input.is_empty() {
            return Err(Error::Config("empty address".into()));
        }
        let (protocol, rest) = match input.split_once("://") {
            Some((scheme, rest)) => {
                let p = match scheme.to_ascii_lowercase().as_str() {
                    "sftp" | "ssh" => Protocol::Sftp,
                    "ftp" => Protocol::Ftp,
                    "ftps" => Protocol::Ftps,
                    "webdav" | "dav" | "http" | "https" | "davs" | "webdavs" => Protocol::WebDav,
                    "s3" => Protocol::S3,
                    other => return Err(Error::Config(format!("unknown scheme `{other}`"))),
                };
                (p, rest)
            }
            None => (Protocol::Sftp, input),
        };
        let mut site = Site::new(protocol, "");
        if input.to_ascii_lowercase().starts_with("http://") {
            site.use_tls = false;
            site.port = 80;
        }
        let (authority, path) = match rest.find('/') {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, ""),
        };
        let host_port = match authority.rsplit_once('@') {
            Some((user, hp)) => {
                site.username = user.to_owned();
                hp
            }
            None => authority,
        };
        // Handle `[ipv6]:port`, `host:port` and bare hosts.
        let (host, port) = if let Some(rest) = host_port.strip_prefix('[') {
            match rest.split_once(']') {
                Some((h, tail)) => (h, tail.strip_prefix(':')),
                None => (rest, None),
            }
        } else {
            match host_port.rsplit_once(':') {
                Some((h, p)) => (h, Some(p)),
                None => (host_port, None),
            }
        };
        site.host = host.to_owned();
        if let Some(p) = port.filter(|p| !p.is_empty()) {
            site.port = p
                .parse()
                .map_err(|_| Error::Config(format!("invalid port `{p}`")))?;
        }
        site.initial_path = path.to_owned();
        if protocol == Protocol::S3 {
            // s3://bucket/prefix
            site.bucket = std::mem::take(&mut site.host);
        }
        Ok(site)
    }
}

/// On-disk collection of sites (`sites.toml`).
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct SiteStore {
    #[serde(default, rename = "site")]
    pub sites: Vec<Site>,
}

impl SiteStore {
    pub fn default_path() -> PathBuf {
        crate::config::config_dir().join("sites.toml")
    }

    /// Loads the store; a missing file yields an empty store.
    pub fn load(path: &Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).map_err(|e| Error::Config(e.to_string())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }

    /// Atomically writes the store (temp file + rename).
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = toml::to_string_pretty(self).map_err(|e| Error::Config(e.to_string()))?;
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    pub fn upsert(&mut self, site: Site) {
        match self.sites.iter_mut().find(|s| s.id == site.id) {
            Some(existing) => *existing = site,
            None => self.sites.push(site),
        }
    }

    pub fn remove(&mut self, id: Uuid) -> Option<Site> {
        let idx = self.sites.iter().position(|s| s.id == id)?;
        Some(self.sites.remove(idx))
    }

    pub fn get(&self, id: Uuid) -> Option<&Site> {
        self.sites.iter().find(|s| s.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_quick_connect_urls() {
        let s = Site::parse_url("sftp://bob@example.com:2222/var/www").unwrap();
        assert_eq!(s.protocol, Protocol::Sftp);
        assert_eq!(s.username, "bob");
        assert_eq!(s.host, "example.com");
        assert_eq!(s.port, 2222);
        assert_eq!(s.initial_path, "/var/www");

        let s = Site::parse_url("example.org").unwrap();
        assert_eq!((s.protocol, s.port), (Protocol::Sftp, 22));

        let s = Site::parse_url("ftp://ftp.gnu.org").unwrap();
        assert_eq!((s.protocol, s.port), (Protocol::Ftp, 21));

        let s = Site::parse_url("s3://my-bucket/photos").unwrap();
        assert_eq!(s.bucket, "my-bucket");
        assert_eq!(s.initial_path, "/photos");

        let s = Site::parse_url("http://nas.local:8080/dav").unwrap();
        assert_eq!(s.protocol, Protocol::WebDav);
        assert!(!s.use_tls);
        assert_eq!(s.port, 8080);

        let s = Site::parse_url("sftp://[::1]:2200").unwrap();
        assert_eq!((s.host.as_str(), s.port), ("::1", 2200));

        assert!(Site::parse_url("gopher://x").is_err());
        assert!(Site::parse_url("ftp://h:notaport").is_err());
        assert!(Site::parse_url("").is_err());
    }

    #[test]
    fn store_roundtrip_never_persists_passwords() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sites.toml");
        let mut store = SiteStore::default();
        let mut site = Site::new(Protocol::Ftp, "ftp.example.com");
        site.name = "Example".into();
        site.password = Some("hunter2".into());
        store.upsert(site.clone());
        store.save(&path).unwrap();

        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("hunter2"));

        let loaded = SiteStore::load(&path).unwrap();
        assert_eq!(loaded.sites.len(), 1);
        assert_eq!(loaded.sites[0].name, "Example");
        assert_eq!(loaded.sites[0].password, None);

        let mut store = loaded;
        site.name = "Renamed".into();
        store.upsert(site.clone());
        assert_eq!(store.sites.len(), 1);
        assert_eq!(store.get(site.id).unwrap().name, "Renamed");
        assert!(store.remove(site.id).is_some());
        assert!(store.sites.is_empty());
    }

    #[test]
    fn missing_store_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let store = SiteStore::load(&dir.path().join("nope.toml")).unwrap();
        assert!(store.sites.is_empty());
    }
}
