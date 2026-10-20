//! Saved connection profiles ("sites") and their TOML persistence.

use std::collections::BTreeMap;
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
    Scp,
    Ftp,
    Ftps,
    WebDav,
    S3,
    Local,
}

impl Protocol {
    /// Protocols a user can pick in the UI.
    pub const REMOTE: [Protocol; 6] = [
        Protocol::Sftp,
        Protocol::Scp,
        Protocol::Ftp,
        Protocol::Ftps,
        Protocol::WebDav,
        Protocol::S3,
    ];

    pub fn default_port(self) -> u16 {
        match self {
            Protocol::Sftp | Protocol::Scp => 22,
            Protocol::Ftp | Protocol::Ftps => 21,
            Protocol::WebDav | Protocol::S3 => 443,
            Protocol::Local => 0,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Protocol::Sftp => "SFTP",
            Protocol::Scp => "SCP",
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
            Protocol::Scp => "scp",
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
    /// SFTP/SCP: path to a private key (OpenSSH/PEM). Empty = password auth.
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
                    "scp" => Protocol::Scp,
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
    /// Groups created explicitly (they exist even while empty). Groups used by sites are
    /// implicit; see [`SiteStore::group_names`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<String>,
    #[serde(default, rename = "site")]
    pub sites: Vec<Site>,
}

/// Sites read from an export file, with their passwords when the file included them.
#[derive(Debug, Default, Clone)]
pub struct SiteExport {
    pub groups: Vec<String>,
    /// [`Site::password`] holds the exported secret, if any.
    pub sites: Vec<Site>,
}

/// What [`SiteStore::merge`] did.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct ImportReport {
    /// Newly added sites (with their imported passwords, to be stored in the keychain).
    pub added: Vec<Site>,
    /// Sites already present unchanged.
    pub unchanged: usize,
}

/// Version tag written into export files.
const EXPORT_VERSION: u32 = 1;

/// On-disk layout of an export file. Unlike `sites.toml` it may carry passwords.
#[derive(Debug, Default, Serialize, Deserialize)]
struct ExportFile {
    #[serde(default)]
    transfera_export: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    groups: Vec<String>,
    /// Site id -> secret, only when the user chose to include passwords.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    passwords: BTreeMap<String, String>,
    #[serde(default, rename = "site")]
    sites: Vec<Site>,
}

/// Serialises `sites` (and `groups`) into a portable TOML document. Passwords are written in
/// clear text, and only when `include_passwords` is set.
pub fn export_sites(groups: &[String], sites: &[Site], include_passwords: bool) -> Result<String> {
    let passwords = if include_passwords {
        sites
            .iter()
            .filter_map(|s| Some((s.id.to_string(), s.password.clone()?)))
            .collect()
    } else {
        BTreeMap::new()
    };
    let file = ExportFile {
        transfera_export: EXPORT_VERSION,
        groups: groups.to_vec(),
        passwords,
        sites: sites.to_vec(),
    };
    let body = toml::to_string_pretty(&file).map_err(|e| Error::Config(e.to_string()))?;
    Ok(format!(
        "# Transfera sites export\n# Keep this file private if it contains passwords.\n\n{body}"
    ))
}

/// Reads an export file (or a plain `sites.toml`).
pub fn import_sites(text: &str) -> Result<SiteExport> {
    let file: ExportFile =
        toml::from_str(text).map_err(|e| Error::Config(format!("not a Transfera export: {e}")))?;
    if file.transfera_export > EXPORT_VERSION {
        return Err(Error::Config(format!(
            "export format v{} is newer than this version of Transfera",
            file.transfera_export
        )));
    }
    let mut sites = file.sites;
    for site in &mut sites {
        site.password = file.passwords.get(&site.id.to_string()).cloned();
    }
    Ok(SiteExport {
        groups: file.groups,
        sites,
    })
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

    /// Every group (explicit or used by a site), sorted case-insensitively.
    pub fn group_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .groups
            .iter()
            .chain(self.sites.iter().map(|s| &s.group))
            .map(|g| g.trim().to_owned())
            .filter(|g| !g.is_empty())
            .collect();
        names.sort_by_key(|g| g.to_lowercase());
        names.dedup();
        names
    }

    /// Creates an (initially empty) group. Returns `false` if it already exists.
    pub fn add_group(&mut self, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() || self.group_names().iter().any(|g| g == name) {
            return false;
        }
        self.groups.push(name.to_owned());
        true
    }

    /// Renames a group, moving its sites. Renaming onto an existing group merges the two.
    pub fn rename_group(&mut self, old: &str, new: &str) {
        let new = new.trim();
        if new.is_empty() || old == new {
            return;
        }
        for site in self.sites.iter_mut().filter(|s| s.group == old) {
            site.group = new.to_owned();
        }
        self.groups.retain(|g| g != old && g != new);
        self.groups.push(new.to_owned());
    }

    /// Deletes a group; its sites stay, ungrouped.
    pub fn remove_group(&mut self, name: &str) {
        self.groups.retain(|g| g != name);
        for site in self.sites.iter_mut().filter(|s| s.group == name) {
            site.group.clear();
        }
    }

    /// Moves a site into `group` (empty = ungrouped).
    pub fn set_group(&mut self, id: Uuid, group: &str) {
        if let Some(site) = self.sites.iter_mut().find(|s| s.id == id) {
            site.group = group.trim().to_owned();
        }
    }

    /// Adds imported sites. A site whose id already exists is skipped when identical and
    /// added as a copy (with a new id) otherwise, so nothing local is ever overwritten.
    pub fn merge(&mut self, import: SiteExport) -> ImportReport {
        let mut report = ImportReport::default();
        for g in import.groups {
            self.add_group(&g);
        }
        for mut site in import.sites {
            let password = site.password.take();
            match self.get(site.id) {
                Some(existing) if *existing == site => {
                    report.unchanged += 1;
                    continue;
                }
                Some(_) => site.id = Uuid::new_v4(),
                None => {}
            }
            self.sites.push(site.clone());
            site.password = password;
            report.added.push(site);
        }
        report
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

        let s = Site::parse_url("scp://root@10.0.0.5").unwrap();
        assert_eq!(
            (s.protocol, s.port, s.username.as_str()),
            (Protocol::Scp, 22, "root")
        );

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
    fn group_management() {
        let mut store = SiteStore::default();
        let mut a = Site::new(Protocol::Ftp, "a");
        a.group = "Work".into();
        let b = Site::new(Protocol::Ftp, "b");
        store.upsert(a.clone());
        store.upsert(b.clone());
        assert!(store.add_group("Home"));
        assert!(!store.add_group("Work"));
        assert!(!store.add_group("  "));
        assert_eq!(store.group_names(), ["Home", "Work"]);

        store.set_group(b.id, "Home");
        store.rename_group("Home", "Family");
        assert_eq!(store.get(b.id).unwrap().group, "Family");
        assert_eq!(store.group_names(), ["Family", "Work"]);

        // Renaming onto an existing group merges them.
        store.rename_group("Family", "Work");
        assert_eq!(store.group_names(), ["Work"]);
        assert!(store.sites.iter().all(|s| s.group == "Work"));

        store.remove_group("Work");
        assert!(store.group_names().is_empty());
        assert_eq!(store.sites.len(), 2);
        assert!(store.sites.iter().all(|s| s.group.is_empty()));

        // Explicit (empty) groups survive a save/load cycle.
        store.add_group("Empty");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sites.toml");
        store.save(&path).unwrap();
        assert_eq!(SiteStore::load(&path).unwrap().group_names(), ["Empty"]);
    }

    #[test]
    fn export_import_roundtrip() {
        let mut a = Site::new(Protocol::Sftp, "a.example.com");
        a.name = "A".into();
        a.group = "Prod".into();
        a.password = Some("pw-a".into());
        let b = Site::new(Protocol::S3, "");
        let groups = vec!["Prod".to_string(), "Empty".to_string()];

        let without = export_sites(&groups, &[a.clone(), b.clone()], false).unwrap();
        assert!(!without.contains("pw-a"));
        let with = export_sites(&groups, &[a.clone(), b.clone()], true).unwrap();
        assert!(with.contains("pw-a"));

        let parsed = import_sites(&with).unwrap();
        assert_eq!(parsed.groups, groups);
        assert_eq!(parsed.sites.len(), 2);
        assert_eq!(parsed.sites[0].password.as_deref(), Some("pw-a"));
        assert_eq!(parsed.sites[1].password, None);

        // Merge: identical sites are skipped, changed ones are added as copies.
        let mut store = SiteStore::default();
        let mut stored_a = a.clone();
        stored_a.password = None;
        store.upsert(stored_a);
        let mut changed_b = b.clone();
        changed_b.name = "B".into();
        store.upsert(changed_b);
        let report = store.merge(parsed);
        assert_eq!(report.unchanged, 1);
        assert_eq!(report.added.len(), 1);
        assert_ne!(report.added[0].id, b.id);
        assert_eq!(store.sites.len(), 3);
        assert_eq!(store.group_names(), ["Empty", "Prod"]);

        // A plain sites.toml is accepted too; garbage and future versions are not.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sites.toml");
        store.save(&path).unwrap();
        let plain = import_sites(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(plain.sites.len(), 3);
        assert!(import_sites("site = 3").is_err());
        assert!(import_sites("transfera_export = 99").is_err());
    }

    #[test]
    fn missing_store_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let store = SiteStore::load(&dir.path().join("nope.toml")).unwrap();
        assert!(store.sites.is_empty());
    }
}
