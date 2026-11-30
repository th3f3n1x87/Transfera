//! Password storage.
//!
//! Regular installs use the operating system's credential vault (Windows Credential Manager,
//! macOS Keychain, Secret Service on Linux). Portable installs keep passwords in an encrypted
//! file next to their data instead ([`crate::vault`]), unlocked with a master password once per
//! session, so they travel with the folder.

use std::sync::Mutex;

use uuid::Uuid;

use crate::vault::{Vault, VaultError};
use crate::{Error, Result};

const SERVICE: &str = "transfera";

/// Where passwords go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Store {
    /// OS credential vault.
    Keyring,
    /// Encrypted `secrets.vault` protected by a master password (portable installs).
    Vault,
}

/// State of the master-password vault (only meaningful with [`Store::Vault`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultState {
    /// No vault file yet: a master password must be chosen.
    Missing,
    Locked,
    Unlocked,
}

static VAULT: Mutex<Option<Vault>> = Mutex::new(None);

fn unlocked() -> std::sync::MutexGuard<'static, Option<Vault>> {
    VAULT.lock().unwrap_or_else(|e| e.into_inner())
}

/// The store in use for this process.
pub fn store() -> Store {
    if crate::config::is_portable() {
        Store::Vault
    } else {
        Store::Keyring
    }
}

fn vault_path() -> std::path::PathBuf {
    Vault::path_in(&crate::config::config_dir())
}

pub fn vault_state() -> VaultState {
    if unlocked().is_some() {
        VaultState::Unlocked
    } else if vault_path().is_file() {
        VaultState::Locked
    } else {
        VaultState::Missing
    }
}

/// Creates the vault with `master` and keeps it unlocked.
pub fn create_vault(master: &str) -> Result<(), VaultError> {
    let v = Vault::create(&vault_path(), master)?;
    *unlocked() = Some(v);
    Ok(())
}

/// Unlocks the existing vault for the rest of the session.
pub fn unlock_vault(master: &str) -> Result<(), VaultError> {
    let v = Vault::unlock(&vault_path(), master)?;
    *unlocked() = Some(v);
    Ok(())
}

/// Re-encrypts the vault under `new` after checking `current`.
pub fn change_master_password(current: &str, new: &str) -> Result<(), VaultError> {
    // Verify against the file, not just the in-memory copy.
    Vault::unlock(&vault_path(), current)?;
    let mut guard = unlocked();
    match guard.as_mut() {
        Some(v) => v.change_password(new),
        None => {
            let mut v = Vault::unlock(&vault_path(), current)?;
            v.change_password(new)?;
            *guard = Some(v);
            Ok(())
        }
    }
}

fn entry(site_id: Uuid) -> Result<keyring::Entry> {
    keyring::Entry::new(SERVICE, &site_id.to_string()).map_err(|e| Error::Config(e.to_string()))
}

/// Stores the secret for a site.
pub fn set_password(site_id: Uuid, password: &str) -> Result<()> {
    match store() {
        Store::Keyring => entry(site_id)?
            .set_password(password)
            .map_err(|e| Error::Config(format!("keyring: {e}"))),
        Store::Vault => match unlocked().as_mut() {
            Some(v) => v
                .set(site_id, password)
                .map_err(|e| Error::Config(e.to_string())),
            None => Err(Error::Config("the password vault is locked".into())),
        },
    }
}

/// Retrieves the secret for a site, `None` when nothing is stored or the vault is unavailable.
pub fn get_password(site_id: Uuid) -> Option<String> {
    match store() {
        Store::Keyring => entry(site_id).ok()?.get_password().ok(),
        Store::Vault => unlocked().as_ref()?.get(site_id),
    }
}

/// Removes the stored secret (no-op if absent).
pub fn delete_password(site_id: Uuid) {
    match store() {
        Store::Keyring => {
            if let Ok(e) = entry(site_id) {
                let _ = e.delete_credential();
            }
        }
        Store::Vault => {
            if let Some(v) = unlocked().as_mut() {
                let _ = v.remove(site_id);
            }
        }
    }
}
