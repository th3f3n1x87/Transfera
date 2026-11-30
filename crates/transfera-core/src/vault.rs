//! Encrypted password vault protected by a master password.
//!
//! Used by portable installs, where the OS credential store would tie the passwords to one
//! machine. The vault is a single file (`secrets.vault`) next to the other configuration files:
//!
//! ```text
//! magic "TFVAULT\x01" (8) | m_cost u32 LE | t_cost u32 LE | p_cost u32 LE | salt (16)
//! | nonce (24) | ciphertext + tag
//! ```
//!
//! The key is derived from the master password with **Argon2id** (`m_cost`/`t_cost`/`p_cost`
//! from the header) and the content — a TOML map `site id → password` — is sealed with
//! **XChaCha20-Poly1305**. The header (everything before the nonce) is authenticated as
//! associated data, so tampering with the KDF parameters is detected. Every save uses a fresh
//! nonce; changing the master password also picks a fresh salt.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, Generate, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use thiserror::Error;
use uuid::Uuid;
use zeroize::{Zeroize, Zeroizing};

const MAGIC: &[u8; 8] = b"TFVAULT\x01";
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 24;
const HEADER_LEN: usize = MAGIC.len() + 12 + SALT_LEN;

/// File name of the vault inside the configuration directory.
pub const FILE_NAME: &str = "secrets.vault";

/// Argon2id cost parameters (memory in KiB, iterations, lanes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KdfParams {
    pub m_cost: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

impl Default for KdfParams {
    /// 64 MiB, 3 passes, 1 lane: about half a second on a laptop, once per unlock.
    fn default() -> Self {
        Self {
            m_cost: 64 * 1024,
            t_cost: 3,
            p_cost: 1,
        }
    }
}

#[derive(Debug, Error)]
pub enum VaultError {
    #[error("wrong master password")]
    WrongPassword,
    #[error("the password vault is damaged or not a Transfera vault: {0}")]
    Corrupt(String),
    #[error("I/O error on the password vault: {0}")]
    Io(#[from] std::io::Error),
}

/// An unlocked vault: the derived key plus the decrypted passwords, kept in memory.
pub struct Vault {
    path: PathBuf,
    params: KdfParams,
    salt: [u8; SALT_LEN],
    key: Zeroizing<[u8; 32]>,
    entries: BTreeMap<Uuid, Zeroizing<String>>,
}

impl std::fmt::Debug for Vault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Vault")
            .field("path", &self.path)
            .field("entries", &self.entries.len())
            .finish_non_exhaustive()
    }
}

fn derive_key(
    password: &str,
    salt: &[u8],
    params: KdfParams,
) -> Result<Zeroizing<[u8; 32]>, VaultError> {
    let p = Params::new(params.m_cost, params.t_cost, params.p_cost, Some(32))
        .map_err(|e| VaultError::Corrupt(format!("KDF parameters: {e}")))?;
    let mut key = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, p)
        .hash_password_into(password.as_bytes(), salt, key.as_mut())
        .map_err(|e| VaultError::Corrupt(format!("KDF: {e}")))?;
    Ok(key)
}

fn cipher(key: &[u8; 32]) -> XChaCha20Poly1305 {
    XChaCha20Poly1305::new(&Key::from(*key))
}

fn header(params: KdfParams, salt: &[u8; SALT_LEN]) -> Vec<u8> {
    let mut h = Vec::with_capacity(HEADER_LEN);
    h.extend_from_slice(MAGIC);
    h.extend_from_slice(&params.m_cost.to_le_bytes());
    h.extend_from_slice(&params.t_cost.to_le_bytes());
    h.extend_from_slice(&params.p_cost.to_le_bytes());
    h.extend_from_slice(salt);
    h
}

impl Vault {
    /// Path of the vault in `dir`.
    pub fn path_in(dir: &Path) -> PathBuf {
        dir.join(FILE_NAME)
    }

    /// Creates a new, empty vault at `path` (overwriting any existing file) and saves it.
    pub fn create(path: &Path, password: &str) -> Result<Self, VaultError> {
        Self::create_with(path, password, KdfParams::default())
    }

    /// [`Vault::create`] with explicit KDF costs (tests use cheap ones).
    pub fn create_with(path: &Path, password: &str, params: KdfParams) -> Result<Self, VaultError> {
        let salt = <[u8; SALT_LEN]>::generate();
        let vault = Self {
            path: path.to_owned(),
            params,
            salt,
            key: derive_key(password, &salt, params)?,
            entries: BTreeMap::new(),
        };
        vault.save()?;
        Ok(vault)
    }

    /// Opens and decrypts the vault at `path`.
    pub fn unlock(path: &Path, password: &str) -> Result<Self, VaultError> {
        let data = std::fs::read(path)?;
        if data.len() < HEADER_LEN + NONCE_LEN + 16 || &data[..MAGIC.len()] != MAGIC {
            return Err(VaultError::Corrupt("bad header".into()));
        }
        let u32_at = |i: usize| u32::from_le_bytes(data[i..i + 4].try_into().expect("4 bytes"));
        let params = KdfParams {
            m_cost: u32_at(8),
            t_cost: u32_at(12),
            p_cost: u32_at(16),
        };
        // Refuse absurd costs from a tampered header before allocating memory for them.
        if params.m_cost > 4 * 1024 * 1024 || params.t_cost > 64 || params.p_cost > 16 {
            return Err(VaultError::Corrupt("KDF parameters out of range".into()));
        }
        let mut salt = [0u8; SALT_LEN];
        salt.copy_from_slice(&data[20..HEADER_LEN]);
        let key = derive_key(password, &salt, params)?;
        let nonce = XNonce::try_from(&data[HEADER_LEN..HEADER_LEN + NONCE_LEN])
            .map_err(|_| VaultError::Corrupt("bad nonce".into()))?;
        let cipher = cipher(&key);
        let plain = Zeroizing::new(
            cipher
                .decrypt(
                    &nonce,
                    Payload {
                        msg: &data[HEADER_LEN + NONCE_LEN..],
                        aad: &data[..HEADER_LEN],
                    },
                )
                // AEAD cannot tell a wrong key from altered data; a wrong password is by far
                // the more likely cause.
                .map_err(|_| VaultError::WrongPassword)?,
        );
        let text = std::str::from_utf8(&plain).map_err(|e| VaultError::Corrupt(e.to_string()))?;
        let raw: BTreeMap<String, String> =
            toml::from_str(text).map_err(|e| VaultError::Corrupt(e.to_string()))?;
        let entries = raw
            .into_iter()
            .filter_map(|(id, pw)| Some((Uuid::parse_str(&id).ok()?, Zeroizing::new(pw))))
            .collect();
        Ok(Self {
            path: path.to_owned(),
            params,
            salt,
            key,
            entries,
        })
    }

    /// Encrypts and writes the vault (atomically: temp file + rename).
    pub fn save(&self) -> Result<(), VaultError> {
        let mut raw: BTreeMap<String, String> = self
            .entries
            .iter()
            .map(|(id, pw)| (id.to_string(), pw.as_str().to_owned()))
            .collect();
        let mut plain = toml::to_string(&raw).map_err(|e| VaultError::Corrupt(e.to_string()))?;
        raw.values_mut().for_each(Zeroize::zeroize);

        let header = header(self.params, &self.salt);
        let nonce = XNonce::generate();
        let cipher = cipher(&self.key);
        let sealed = cipher
            .encrypt(
                &nonce,
                Payload {
                    msg: plain.as_bytes(),
                    aad: &header,
                },
            )
            .map_err(|_| VaultError::Corrupt("encryption failed".into()));
        plain.zeroize();
        let sealed = sealed?;

        let mut out = header;
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&sealed);
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = self.path.with_extension("vault.tmp");
        std::fs::write(&tmp, &out)?;
        std::fs::rename(&tmp, &self.path)?;
        Ok(())
    }

    pub fn get(&self, id: Uuid) -> Option<String> {
        self.entries.get(&id).map(|pw| pw.as_str().to_owned())
    }

    /// Stores a password and saves the vault.
    pub fn set(&mut self, id: Uuid, password: &str) -> Result<(), VaultError> {
        self.entries.insert(id, Zeroizing::new(password.to_owned()));
        self.save()
    }

    /// Removes a password (saves only when something changed).
    pub fn remove(&mut self, id: Uuid) -> Result<(), VaultError> {
        if self.entries.remove(&id).is_some() {
            self.save()?;
        }
        Ok(())
    }

    /// Re-encrypts the vault under a new master password (fresh salt).
    pub fn change_password(&mut self, new_password: &str) -> Result<(), VaultError> {
        let salt = <[u8; SALT_LEN]>::generate();
        self.key = derive_key(new_password, &salt, self.params)?;
        self.salt = salt;
        self.save()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHEAP: KdfParams = KdfParams {
        m_cost: 64,
        t_cost: 1,
        p_cost: 1,
    };

    #[test]
    fn round_trip_and_wrong_password() {
        let dir = tempfile::tempdir().unwrap();
        let path = Vault::path_in(dir.path());
        let id = Uuid::new_v4();
        let mut v = Vault::create_with(&path, "correct horse", CHEAP).unwrap();
        v.set(id, "s3cret").unwrap();

        let raw = std::fs::read(&path).unwrap();
        assert!(!raw.windows(6).any(|w| w == b"s3cret"), "stored in clear");

        let v = Vault::unlock(&path, "correct horse").unwrap();
        assert_eq!(v.get(id).as_deref(), Some("s3cret"));
        assert!(matches!(
            Vault::unlock(&path, "wrong"),
            Err(VaultError::WrongPassword)
        ));
    }

    #[test]
    fn change_password_and_remove() {
        let dir = tempfile::tempdir().unwrap();
        let path = Vault::path_in(dir.path());
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let mut v = Vault::create_with(&path, "old", CHEAP).unwrap();
        v.set(a, "pa").unwrap();
        v.set(b, "pb").unwrap();
        v.remove(a).unwrap();
        v.change_password("new").unwrap();

        assert!(Vault::unlock(&path, "old").is_err());
        let v = Vault::unlock(&path, "new").unwrap();
        assert_eq!(v.get(a), None);
        assert_eq!(v.get(b).as_deref(), Some("pb"));
        assert_eq!(v.len(), 1);
    }

    #[test]
    fn tampered_header_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let path = Vault::path_in(dir.path());
        Vault::create_with(&path, "pw", CHEAP).unwrap();
        let mut raw = std::fs::read(&path).unwrap();
        raw[12] ^= 1; // t_cost
        std::fs::write(&path, &raw).unwrap();
        assert!(Vault::unlock(&path, "pw").is_err());

        std::fs::write(&path, b"not a vault").unwrap();
        assert!(matches!(
            Vault::unlock(&path, "pw"),
            Err(VaultError::Corrupt(_))
        ));
    }
}
