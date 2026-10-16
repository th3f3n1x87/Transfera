//! Location of Transfera's on-disk configuration.

use std::path::PathBuf;

/// Environment variable that overrides the configuration directory (used by tests and portable installs).
pub const CONFIG_DIR_ENV: &str = "TRANSFERA_CONFIG_DIR";

/// Directory holding `sites.toml`, `known_hosts`, … Created on demand.
pub fn config_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os(CONFIG_DIR_ENV) {
        return PathBuf::from(dir);
    }
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("transfera")
}
