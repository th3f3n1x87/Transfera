//! User preferences persisted through eframe's storage.

use serde::{Deserialize, Serialize};
use transfera_core::transfer::OverwritePolicy;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemeMode,
    /// `en` or `it`; empty = detect from the OS.
    pub language: String,
    /// Parallel transfers (applied at startup).
    pub concurrency: usize,
    pub overwrite: OverwritePolicy,
    pub show_hidden: bool,
    /// Last folder shown in the local pane.
    pub local_path: Option<String>,
    /// Recent quick-connect addresses.
    pub history: Vec<String>,
    pub transfers_height: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeMode::System,
            language: String::new(),
            concurrency: 3,
            overwrite: OverwritePolicy::Overwrite,
            show_hidden: false,
            local_path: None,
            history: Vec::new(),
            transfers_height: 240.0,
        }
    }
}

pub const STORAGE_KEY: &str = "transfera.settings";

/// Best-effort OS language detection (`it` for Italian locales, `en` otherwise).
pub fn detect_language() -> String {
    let candidates = ["LC_ALL", "LC_MESSAGES", "LANG", "LANGUAGE"];
    for var in candidates {
        if let Ok(v) = std::env::var(var)
            && !v.is_empty()
        {
            return normalize_lang(&v);
        }
    }
    #[cfg(windows)]
    {
        if let Some(lang) = windows_ui_language() {
            return normalize_lang(&lang);
        }
    }
    "en".into()
}

pub fn normalize_lang(raw: &str) -> String {
    if raw.to_ascii_lowercase().starts_with("it") {
        "it".into()
    } else {
        "en".into()
    }
}

#[cfg(windows)]
fn windows_ui_language() -> Option<String> {
    // `Get-Culture` would need PowerShell; the registry value is instant and dependency-free.
    let out = std::process::Command::new("reg")
        .args([
            "query",
            r"HKCU\Control Panel\International",
            "/v",
            "LocaleName",
        ])
        .creation_flags_no_window()
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    text.split_whitespace().last().map(str::to_owned)
}

#[cfg(windows)]
trait NoWindow {
    fn creation_flags_no_window(&mut self) -> &mut Self;
}

#[cfg(windows)]
impl NoWindow for std::process::Command {
    fn creation_flags_no_window(&mut self) -> &mut Self {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        self.creation_flags(CREATE_NO_WINDOW)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages() {
        assert_eq!(normalize_lang("it_IT.UTF-8"), "it");
        assert_eq!(normalize_lang("it-IT"), "it");
        assert_eq!(normalize_lang("en_US"), "en");
        assert_eq!(normalize_lang("de_DE"), "en");
    }

    #[test]
    fn settings_roundtrip() {
        let s = Settings::default();
        let json = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.concurrency, 3);
    }
}
