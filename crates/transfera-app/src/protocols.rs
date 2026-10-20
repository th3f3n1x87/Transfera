//! Opening `sftp://`, `scp://`, `ftp://` and `ftps://` links with Transfera.
//!
//! Installers register these schemes (see `Cargo.toml` → `package.metadata.packager`); on
//! Windows the user can also do it from Settings, which writes the per-user registry keys and
//! opens the system "Default apps" page where Windows asks for the final confirmation.

/// URL schemes Transfera can open.
pub const SCHEMES: [&str; 4] = ["sftp", "scp", "ftp", "ftps"];

/// Command line options understood by the executable.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Launch {
    /// Link to connect to (`transfera sftp://user@host/path`).
    pub url: Option<String>,
    /// Start hidden in the tray (`--hidden`, e.g. for autostart).
    pub hidden: bool,
}

impl Launch {
    pub fn from_args(args: impl IntoIterator<Item = String>) -> Self {
        let mut launch = Launch::default();
        for arg in args {
            if arg == "--hidden" || arg == "--minimized" {
                launch.hidden = true;
            } else if launch.url.is_none() && is_supported_url(&arg) {
                launch.url = Some(arg);
            }
        }
        launch
    }
}

/// Splits `user:password` found in a link and undoes percent-encoding (`%40` → `@`) in the
/// user name, password and path.
pub fn decode_credentials(site: &mut transfera_core::Site) {
    if let Some((user, pass)) = site.username.clone().split_once(':') {
        site.username = user.to_owned();
        site.password = Some(percent_decode(pass));
    }
    site.username = percent_decode(&site.username);
    site.initial_path = percent_decode(&site.initial_path);
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Some(b) = std::str::from_utf8(&bytes[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(b);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Whether `s` is a link with one of the [`SCHEMES`].
pub fn is_supported_url(s: &str) -> bool {
    s.split_once("://")
        .is_some_and(|(scheme, _)| SCHEMES.contains(&scheme.to_ascii_lowercase().as_str()))
}

/// Registers Transfera for [`SCHEMES`] for the current user and opens the system page where
/// the user confirms it as the default app.
#[cfg(windows)]
pub fn register_default_handler() -> Result<(), String> {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;

    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = exe.to_string_lossy();
    let command = format!("\"{exe}\" \"%1\"");
    let icon = format!("\"{exe}\",0");
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let err = |e: std::io::Error| e.to_string();

    // ProgID used by the "Default apps" capability below.
    let (progid, _) = hkcu
        .create_subkey(r"Software\Classes\Transfera.Url")
        .map_err(err)?;
    progid.set_value("", &"Transfera link").map_err(err)?;
    progid.set_value("URL Protocol", &"").map_err(err)?;
    progid
        .create_subkey("DefaultIcon")
        .and_then(|(k, _)| k.set_value("", &icon))
        .map_err(err)?;
    progid
        .create_subkey(r"shell\open\command")
        .and_then(|(k, _)| k.set_value("", &command))
        .map_err(err)?;

    let (caps, _) = hkcu
        .create_subkey(r"Software\Transfera\Capabilities")
        .map_err(err)?;
    caps.set_value("ApplicationName", &"Transfera")
        .map_err(err)?;
    caps.set_value(
        "ApplicationDescription",
        &"Modern SFTP, SCP, FTP, FTPS, WebDAV and S3 client",
    )
    .map_err(err)?;
    let (assoc, _) = caps.create_subkey("URLAssociations").map_err(err)?;

    for scheme in SCHEMES {
        // Direct per-user handler: effective when no other app holds the user's choice.
        let (key, _) = hkcu
            .create_subkey(format!(r"Software\Classes\{scheme}"))
            .map_err(err)?;
        key.set_value("", &format!("URL:{} Protocol", scheme.to_uppercase()))
            .map_err(err)?;
        key.set_value("URL Protocol", &"").map_err(err)?;
        key.create_subkey("DefaultIcon")
            .and_then(|(k, _)| k.set_value("", &icon))
            .map_err(err)?;
        key.create_subkey(r"shell\open\command")
            .and_then(|(k, _)| k.set_value("", &command))
            .map_err(err)?;
        assoc.set_value(scheme, &"Transfera.Url").map_err(err)?;
    }
    let (registered, _) = hkcu
        .create_subkey(r"Software\RegisteredApplications")
        .map_err(err)?;
    registered
        .set_value("Transfera", &r"Software\Transfera\Capabilities")
        .map_err(err)?;

    // Windows only lets the user change defaults: open the page for Transfera.
    let _ = std::process::Command::new("explorer")
        .arg("ms-settings:defaultapps?registeredAppUser=Transfera")
        .spawn();
    Ok(())
}

#[cfg(not(windows))]
pub fn register_default_handler() -> Result<(), String> {
    Err("handled by the installer on this platform".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_command_line() {
        let args = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(Launch::from_args(args(&[])), Launch::default());
        let l = Launch::from_args(args(&["--hidden", "SFTP://bob@host:2222/srv"]));
        assert!(l.hidden);
        assert_eq!(l.url.as_deref(), Some("SFTP://bob@host:2222/srv"));
        // Unknown schemes and stray arguments are ignored.
        let l = Launch::from_args(args(&["http://example.com", "-psn_0_1234"]));
        assert_eq!(l, Launch::default());
        assert!(is_supported_url("scp://root@10.0.0.2"));
        assert!(is_supported_url("ftps://h"));
        assert!(!is_supported_url("s3://bucket"));
    }

    #[test]
    fn decodes_link_credentials() {
        let mut site =
            transfera_core::Site::parse_url("sftp://me%40corp:p%3Ass@host/My%20Docs").unwrap();
        decode_credentials(&mut site);
        assert_eq!(site.username, "me@corp");
        assert_eq!(site.password.as_deref(), Some("p:ss"));
        assert_eq!(site.initial_path, "/My Docs");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%zz"), "%zz");
    }
}
