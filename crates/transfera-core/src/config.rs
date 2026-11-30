//! Location of Transfera's on-disk configuration.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Environment variable that overrides the configuration directory (used by tests).
pub const CONFIG_DIR_ENV: &str = "TRANSFERA_CONFIG_DIR";

/// Marker file shipped in the portable archives, next to the executable.
pub const PORTABLE_MARKER: &str = "portable.txt";

/// Folder created next to the executable that holds a portable install's data.
pub const PORTABLE_DATA_DIR: &str = "data";

/// Where the configuration lives and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Location {
    /// `TRANSFERA_CONFIG_DIR` is set.
    Env(PathBuf),
    /// Portable install: `data` next to the executable.
    Portable(PathBuf),
    /// The platform's per-user config directory.
    User(PathBuf),
}

impl Location {
    pub fn dir(&self) -> &Path {
        match self {
            Location::Env(p) | Location::Portable(p) | Location::User(p) => p,
        }
    }
}

/// Portable data directory for an executable living in `exe_dir`: present when the
/// [`PORTABLE_MARKER`] file or the `data` folder sits next to it.
pub fn portable_dir_for(exe_dir: &Path) -> Option<PathBuf> {
    let data = exe_dir.join(PORTABLE_DATA_DIR);
    (exe_dir.join(PORTABLE_MARKER).is_file() || data.is_dir()).then_some(data)
}

fn detect_installed() -> Location {
    if let Some(data) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().and_then(portable_dir_for))
    {
        return Location::Portable(data);
    }
    Location::User(
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("transfera"),
    )
}

/// The environment override wins; otherwise portable vs. per-user is resolved once per process.
pub fn location() -> Location {
    if let Some(dir) = std::env::var_os(CONFIG_DIR_ENV) {
        return Location::Env(PathBuf::from(dir));
    }
    static INSTALLED: OnceLock<Location> = OnceLock::new();
    INSTALLED.get_or_init(detect_installed).clone()
}

/// `true` for portable installs (data folder next to the executable).
pub fn is_portable() -> bool {
    matches!(location(), Location::Portable(_))
}

/// Directory holding `sites.toml`, `known_hosts`, … Created on demand.
pub fn config_dir() -> PathBuf {
    location().dir().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_detection() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(portable_dir_for(dir.path()), None);
        std::fs::write(dir.path().join(PORTABLE_MARKER), "").unwrap();
        assert_eq!(
            portable_dir_for(dir.path()),
            Some(dir.path().join(PORTABLE_DATA_DIR))
        );

        let other = tempfile::tempdir().unwrap();
        std::fs::create_dir(other.path().join(PORTABLE_DATA_DIR)).unwrap();
        assert_eq!(
            portable_dir_for(other.path()),
            Some(other.path().join(PORTABLE_DATA_DIR))
        );
    }
}
