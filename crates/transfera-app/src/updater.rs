//! Update check against the GitHub releases of Transfera, and one-click updates.
//!
//! - The latest release is read anonymously from the public GitHub API.
//! - On Windows the update is applied in place: an installed copy downloads the NSIS installer
//!   and runs it in passive mode (it closes Transfera, installs and restarts it); a portable copy
//!   downloads the zip, swaps `transfera.exe` (a running executable can be renamed on Windows)
//!   and restarts.
//! - Elsewhere, and in debug builds, Transfera only points to the download page.
//!
//! Every download is checked against the `SHA256SUMS` file published with the release.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use futures::StreamExt;
use serde::Deserialize;
use sha2::{Digest, Sha256};

/// GitHub repository the releases come from.
pub const REPO: &str = "th3f3n1x87/Transfera";

/// Command-line flag of a freshly updated portable copy: wait for the old process to exit.
pub const AFTER_UPDATE_ARG: &str = "--after-update";

/// Semantic version (`major.minor.patch`); pre-release suffixes are ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u64, pub u64, pub u64);

impl Version {
    /// Parses `0.4.0` or `v0.4.0` (anything after `-`/`+` is dropped).
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim().trim_start_matches(['v', 'V']);
        let core = s.split(['-', '+']).next()?;
        let mut parts = core.split('.').map(|p| p.parse::<u64>().ok());
        let v = Version(
            parts.next()??,
            parts.next()??,
            parts.next().unwrap_or(Some(0))?,
        );
        parts.next().is_none().then_some(v)
    }

    pub fn current() -> Self {
        Self::parse(env!("CARGO_PKG_VERSION")).expect("valid crate version")
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[derive(Debug, Clone)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

#[derive(Debug, Clone)]
pub struct Release {
    pub version: Version,
    /// Release notes (Markdown, from the changelog).
    pub notes: String,
    /// Web page of the release.
    pub page: String,
    pub assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct ApiRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<ApiAsset>,
}

#[derive(Deserialize)]
struct ApiAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

fn parse_release(json: &str) -> Result<Release, String> {
    let r: ApiRelease = serde_json::from_str(json).map_err(|e| e.to_string())?;
    if r.draft || r.prerelease {
        return Err("the latest release is not a stable release".into());
    }
    let version =
        Version::parse(&r.tag_name).ok_or_else(|| format!("unexpected tag {}", r.tag_name))?;
    Ok(Release {
        version,
        notes: r.body.unwrap_or_default(),
        page: r.html_url,
        assets: r
            .assets
            .into_iter()
            .map(|a| Asset {
                name: a.name,
                url: a.browser_download_url,
                size: a.size,
            })
            .collect(),
    })
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        // GitHub requires a User-Agent; no other data is sent.
        .user_agent(concat!("Transfera/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())
}

/// Latest stable release published on GitHub.
pub async fn latest() -> Result<Release, String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let resp = client()?
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .timeout(std::time::Duration::from_secs(30))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("GitHub: HTTP {}", resp.status()));
    }
    parse_release(&resp.text().await.map_err(|e| e.to_string())?)
}

/// How this copy of Transfera can be updated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallKind {
    /// Installed with the NSIS setup: run the new installer.
    WindowsInstaller,
    /// Portable Windows copy: swap the executable.
    WindowsPortable,
    /// Point the user to the download page.
    Manual,
}

pub fn install_kind() -> InstallKind {
    if cfg!(debug_assertions) || !cfg!(all(windows, target_arch = "x86_64")) {
        InstallKind::Manual
    } else if transfera_core::config::is_portable() {
        InstallKind::WindowsPortable
    } else {
        InstallKind::WindowsInstaller
    }
}

/// The release file that updates this kind of install.
pub fn asset_for(kind: InstallKind, release: &Release) -> Option<&Asset> {
    let wanted = |name: &str| match kind {
        InstallKind::WindowsInstaller => name.ends_with("_x64-setup.exe"),
        InstallKind::WindowsPortable => name.ends_with("-x86_64-pc-windows-msvc.zip"),
        InstallKind::Manual => false,
    };
    release.assets.iter().find(|a| wanted(&a.name))
}

/// Expected SHA-256 of `name` in a `sha256sum` listing (`<hex>  <name>` or `<hex> *<name>`).
fn expected_hash(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let (hash, file) = line.trim().split_once(char::is_whitespace)?;
        (file.trim().trim_start_matches('*') == name).then(|| hash.to_ascii_lowercase())
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Download progress shared with the UI.
#[derive(Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub total: AtomicU64,
}

impl Progress {
    pub fn fraction(&self) -> f32 {
        let total = self.total.load(Ordering::Relaxed);
        if total == 0 {
            0.0
        } else {
            (self.done.load(Ordering::Relaxed) as f64 / total as f64).min(1.0) as f32
        }
    }
}

/// Downloads `asset` into a temporary folder and verifies it against the release's
/// `SHA256SUMS`. Returns the path of the verified file.
pub async fn download(
    release: Release,
    asset: Asset,
    progress: Arc<Progress>,
) -> Result<PathBuf, String> {
    let client = client()?;
    let sums_url = release
        .assets
        .iter()
        .find(|a| a.name == "SHA256SUMS")
        .map(|a| a.url.clone())
        .ok_or("the release has no SHA256SUMS file")?;
    let sums = client
        .get(sums_url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| e.to_string())?
        .text()
        .await
        .map_err(|e| e.to_string())?;
    let expected = expected_hash(&sums, &asset.name)
        .ok_or_else(|| format!("{} is not listed in SHA256SUMS", asset.name))?;

    let dir = std::env::temp_dir().join(format!("transfera-update-{}", release.version));
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| e.to_string())?;
    let path = dir.join(&asset.name);

    let resp = client
        .get(&asset.url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| e.to_string())?;
    progress.total.store(
        resp.content_length().unwrap_or(asset.size),
        Ordering::Relaxed,
    );
    let mut file = tokio::fs::File::create(&path)
        .await
        .map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| e.to_string())?;
        hasher.update(&chunk);
        tokio::io::AsyncWriteExt::write_all(&mut file, &chunk)
            .await
            .map_err(|e| e.to_string())?;
        progress
            .done
            .fetch_add(chunk.len() as u64, Ordering::Relaxed);
    }
    tokio::io::AsyncWriteExt::flush(&mut file)
        .await
        .map_err(|e| e.to_string())?;
    drop(file);

    let actual = hex(&hasher.finalize());
    if actual != expected {
        let _ = tokio::fs::remove_file(&path).await;
        return Err(format!(
            "checksum mismatch for {} (expected {expected}, got {actual})",
            asset.name
        ));
    }
    Ok(path)
}

/// Extracts `transfera.exe` from a portable release zip into `dest`.
fn extract_exe(zip_path: &Path, dest: &Path) -> Result<(), String> {
    let file = std::fs::File::open(zip_path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let name = entry.name().map_err(|e| e.to_string())?.into_owned();
        let is_exe = Path::new(&name)
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("transfera.exe"));
        if is_exe {
            let mut out = std::fs::File::create(dest).map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
            return Ok(());
        }
    }
    Err("transfera.exe not found in the archive".into())
}

/// Path of the previous executable kept aside by a portable update.
fn old_exe(exe: &Path) -> PathBuf {
    exe.with_extension("exe.old")
}

/// Applies a downloaded update. On success the caller must quit right away.
pub fn apply(kind: InstallKind, file: &Path) -> Result<(), String> {
    match kind {
        InstallKind::WindowsInstaller => {
            // Passive mode: progress bar only, closes and restarts Transfera (/R), keeps the
            // existing shortcuts (/NS).
            std::process::Command::new(file)
                .args(["/P", "/R", "/NS"])
                .spawn()
                .map_err(|e| e.to_string())?;
            Ok(())
        }
        InstallKind::WindowsPortable => {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let new = exe.with_extension("exe.new");
            extract_exe(file, &new)?;
            let old = old_exe(&exe);
            let _ = std::fs::remove_file(&old);
            std::fs::rename(&exe, &old).map_err(|e| e.to_string())?;
            if let Err(e) = std::fs::rename(&new, &exe) {
                let _ = std::fs::rename(&old, &exe);
                return Err(e.to_string());
            }
            std::process::Command::new(&exe)
                .args([AFTER_UPDATE_ARG, &std::process::id().to_string()])
                .spawn()
                .map_err(|e| e.to_string())?;
            Ok(())
        }
        InstallKind::Manual => Err("manual update".into()),
    }
}

/// Startup housekeeping after a portable update: wait for the previous process to exit (so
/// the single-instance lock is free) and delete the old executable.
pub fn finish_update(args: &[String]) {
    if let Some(pid) = args
        .iter()
        .position(|a| a == AFTER_UPDATE_ARG)
        .and_then(|i| args.get(i + 1))
        .and_then(|p| p.parse::<u32>().ok())
    {
        wait_for_exit(pid);
    }
    if let Ok(exe) = std::env::current_exe() {
        let old = old_exe(&exe);
        if old.exists() {
            let _ = std::fs::remove_file(old);
        }
    }
}

#[cfg(windows)]
fn wait_for_exit(pid: u32) {
    // Poll with `tasklist` (no extra Win32 bindings needed); give up after ~10 s.
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    for _ in 0..50 {
        let out = std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        match out {
            Ok(o) if String::from_utf8_lossy(&o.stdout).contains(&format!("\"{pid}\"")) => {
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            _ => return,
        }
    }
}

#[cfg(not(windows))]
fn wait_for_exit(_pid: u32) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(Version::parse("v0.4.0"), Some(Version(0, 4, 0)));
        assert_eq!(Version::parse("1.2"), Some(Version(1, 2, 0)));
        assert_eq!(Version::parse("1.2.3-rc.1"), Some(Version(1, 2, 3)));
        assert_eq!(Version::parse("1.2.3.4"), None);
        assert_eq!(Version::parse("latest"), None);
        assert!(Version(0, 10, 0) > Version(0, 9, 9));
        assert!(Version(1, 0, 0) > Version(0, 99, 0));
        assert_eq!(Version::current().to_string(), env!("CARGO_PKG_VERSION"));
    }

    const API: &str = r#"{
        "tag_name": "v0.5.0", "html_url": "https://github.com/x/y/releases/tag/v0.5.0",
        "body": "Added: things", "draft": false, "prerelease": false,
        "assets": [
            {"name": "SHA256SUMS", "browser_download_url": "https://e/SHA256SUMS", "size": 10},
            {"name": "transfera_0.5.0_x64-setup.exe", "browser_download_url": "https://e/s.exe", "size": 9},
            {"name": "transfera-v0.5.0-x86_64-pc-windows-msvc.zip", "browser_download_url": "https://e/p.zip", "size": 8},
            {"name": "transfera_0.5.0_amd64.deb", "browser_download_url": "https://e/d.deb", "size": 7}
        ]}"#;

    #[test]
    fn release_and_assets() {
        let r = parse_release(API).unwrap();
        assert_eq!(r.version, Version(0, 5, 0));
        assert!(r.notes.contains("things"));
        assert_eq!(
            asset_for(InstallKind::WindowsInstaller, &r).unwrap().url,
            "https://e/s.exe"
        );
        assert_eq!(
            asset_for(InstallKind::WindowsPortable, &r).unwrap().url,
            "https://e/p.zip"
        );
        assert!(asset_for(InstallKind::Manual, &r).is_none());

        let pre = API.replace(r#""prerelease": false"#, r#""prerelease": true"#);
        assert!(parse_release(&pre).is_err());
    }

    #[test]
    fn sha256sums_lookup() {
        let sums = "ABC123  transfera_0.5.0_x64-setup.exe\n\
                    def456 *transfera-v0.5.0-x86_64-pc-windows-msvc.zip\n";
        assert_eq!(
            expected_hash(sums, "transfera_0.5.0_x64-setup.exe").as_deref(),
            Some("abc123")
        );
        assert_eq!(
            expected_hash(sums, "transfera-v0.5.0-x86_64-pc-windows-msvc.zip").as_deref(),
            Some("def456")
        );
        assert_eq!(expected_hash(sums, "other"), None);
        assert_eq!(
            hex(&Sha256::digest(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn extracts_exe_from_zip() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("p.zip");
        let mut w = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        w.start_file("transfera-v0.5.0/README.md", opts).unwrap();
        w.write_all(b"readme").unwrap();
        w.start_file("transfera-v0.5.0/transfera.exe", opts)
            .unwrap();
        w.write_all(b"MZ new binary").unwrap();
        w.finish().unwrap();

        let out = dir.path().join("transfera.exe.new");
        extract_exe(&zip_path, &out).unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), b"MZ new binary");
    }

    /// Talks to GitHub: `cargo test -p transfera-app -- --ignored live_release`.
    #[test]
    #[ignore = "network"]
    fn live_release_download_and_extract() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let release = rt.block_on(latest()).unwrap();
        assert!(release.version >= Version(0, 4, 0));
        for kind in [InstallKind::WindowsInstaller, InstallKind::WindowsPortable] {
            assert!(asset_for(kind, &release).is_some(), "{kind:?}");
        }
        let asset = asset_for(InstallKind::WindowsPortable, &release)
            .unwrap()
            .clone();
        let progress = Arc::new(Progress::default());
        let zip = rt
            .block_on(download(release.clone(), asset, progress.clone()))
            .unwrap();
        assert!((progress.fraction() - 1.0).abs() < f32::EPSILON);

        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("transfera.exe.new");
        extract_exe(&zip, &exe).unwrap();
        assert_eq!(&std::fs::read(&exe).unwrap()[..2], b"MZ");

        // A corrupted download must be rejected by the SHA256SUMS check.
        let mut bad = release.clone();

        let other = bad
            .assets
            .iter()
            .find(|a| a.name.ends_with(".deb"))
            .unwrap()
            .url
            .clone();
        let mut swapped = asset_for(InstallKind::WindowsPortable, &release)
            .unwrap()
            .clone();
        swapped.url = other;

        bad.assets.retain(|a| a.name == "SHA256SUMS");
        let err = rt
            .block_on(download(bad, swapped, Arc::new(Progress::default())))
            .unwrap_err();
        assert!(err.contains("checksum mismatch"), "{err}");
    }
}
