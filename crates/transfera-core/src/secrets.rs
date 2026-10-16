//! Password storage in the operating system's credential vault
//! (Windows Credential Manager, macOS Keychain, Secret Service on Linux).

use uuid::Uuid;

use crate::{Error, Result};

const SERVICE: &str = "transfera";

fn entry(site_id: Uuid) -> Result<keyring::Entry> {
    keyring::Entry::new(SERVICE, &site_id.to_string()).map_err(|e| Error::Config(e.to_string()))
}

/// Stores the secret for a site.
pub fn set_password(site_id: Uuid, password: &str) -> Result<()> {
    entry(site_id)?
        .set_password(password)
        .map_err(|e| Error::Config(format!("keyring: {e}")))
}

/// Retrieves the secret for a site, `None` when nothing is stored or the vault is unavailable.
pub fn get_password(site_id: Uuid) -> Option<String> {
    entry(site_id).ok()?.get_password().ok()
}

/// Removes the stored secret (no-op if absent).
pub fn delete_password(site_id: Uuid) {
    if let Ok(e) = entry(site_id) {
        let _ = e.delete_credential();
    }
}
