//! Trust-on-first-use store for SSH host keys.
//!
//! Format: one `host:port <openssh public key>` per line, `#` comments allowed.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::Result;

/// Outcome of a host-key lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostKeyStatus {
    Trusted,
    Unknown,
    /// The stored key differs; carries the stored key.
    Mismatch(String),
}

#[derive(Debug, Clone, Default)]
pub struct KnownHosts {
    path: PathBuf,
    entries: HashMap<String, String>,
}

fn key_for(host: &str, port: u16) -> String {
    format!("{}:{}", host.to_ascii_lowercase(), port)
}

impl KnownHosts {
    pub fn default_path() -> PathBuf {
        crate::config::config_dir().join("known_hosts")
    }

    /// Loads the default store.
    pub fn load_default() -> Result<Self> {
        Self::load(&Self::default_path())
    }

    pub fn load(path: &Path) -> Result<Self> {
        let mut entries = HashMap::new();
        match std::fs::read_to_string(path) {
            Ok(text) => {
                for line in text.lines().map(str::trim) {
                    if line.is_empty() || line.starts_with('#') {
                        continue;
                    }
                    if let Some((host, key)) = line.split_once(' ') {
                        entries.insert(host.to_owned(), key.trim().to_owned());
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        Ok(Self {
            path: path.to_owned(),
            entries,
        })
    }

    pub fn check(&self, host: &str, port: u16, key: &str) -> HostKeyStatus {
        match self.entries.get(&key_for(host, port)) {
            None => HostKeyStatus::Unknown,
            Some(stored) if stored == key.trim() => HostKeyStatus::Trusted,
            Some(stored) => HostKeyStatus::Mismatch(stored.clone()),
        }
    }

    /// Trusts `key` for `host:port` (replacing any previous key) and persists the file.
    pub fn add(&mut self, host: &str, port: u16, key: &str) -> Result<()> {
        self.entries
            .insert(key_for(host, port), key.trim().to_owned());
        self.save()
    }

    pub fn remove(&mut self, host: &str, port: u16) -> Result<()> {
        self.entries.remove(&key_for(host, port));
        self.save()
    }

    fn save(&self) -> Result<()> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut lines: Vec<_> = self
            .entries
            .iter()
            .map(|(h, k)| format!("{h} {k}"))
            .collect();
        lines.sort();
        let mut text = String::from("# Transfera known hosts (managed automatically)\n");
        text.push_str(&lines.join("\n"));
        text.push('\n');
        std::fs::write(&self.path, text)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tofu_flow() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("known_hosts");
        let mut kh = KnownHosts::load(&path).unwrap();
        assert_eq!(
            kh.check("Host", 22, "ssh-ed25519 AAA"),
            HostKeyStatus::Unknown
        );
        kh.add("Host", 22, "ssh-ed25519 AAA").unwrap();

        let kh = KnownHosts::load(&path).unwrap();
        assert_eq!(
            kh.check("host", 22, "ssh-ed25519 AAA"),
            HostKeyStatus::Trusted
        );
        assert_eq!(
            kh.check("host", 2222, "ssh-ed25519 AAA"),
            HostKeyStatus::Unknown
        );
        assert_eq!(
            kh.check("host", 22, "ssh-ed25519 BBB"),
            HostKeyStatus::Mismatch("ssh-ed25519 AAA".into())
        );
    }
}
