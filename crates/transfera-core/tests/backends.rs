//! Backend conformance tests.
//!
//! Local, FTP (embedded libunftp) and WebDAV (embedded dav-server) always run.
//! SFTP and S3 need real servers and only run when these variables are set
//! (CI provides them through service containers):
//!
//! * `TRANSFERA_TEST_SFTP=user:password@host:port`
//! * `TRANSFERA_TEST_SCP=user:password@host:port` (needs a shell account with `scp`)
//! * `TRANSFERA_TEST_S3=access:secret@host:port/bucket`

mod common;

use std::sync::Arc;

use transfera_core::backends::{self, Connection, local::LocalFs};
use transfera_core::{Protocol, Site};

#[tokio::test]
async fn local_conformance() {
    let dir = tempfile::tempdir().unwrap();
    let fs = LocalFs::new(Some(dir.path().to_owned()));
    common::conformance(&fs, &dir.path().to_string_lossy()).await;
}

#[tokio::test]
async fn local_queue_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let mut site = Site::local();
    site.root = Some(dir.path().to_owned());
    let conn: Connection = Arc::new(LocalFs::new(Some(dir.path().to_owned())));
    common::queue_roundtrip(site, &dir.path().to_string_lossy(), &conn).await;
}

fn ftp_site(port: u16) -> Site {
    let mut site = Site::new(Protocol::Ftp, "127.0.0.1");
    site.port = port;
    site.username = "anonymous".into();
    site.password = Some("test@example.com".into());
    site
}

#[tokio::test]
async fn ftp_conformance() {
    let dir = tempfile::tempdir().unwrap();
    let port = common::start_ftp_server(dir.path()).await;
    let conn = backends::connect(&ftp_site(port))
        .await
        .expect("ftp connect");
    assert_eq!(conn.home().await.unwrap(), "/");
    common::conformance(conn.as_ref(), "/").await;
    conn.disconnect().await.unwrap();
}

#[tokio::test]
async fn ftp_queue_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let port = common::start_ftp_server(dir.path()).await;
    let site = ftp_site(port);
    let conn = backends::connect(&site).await.unwrap();
    common::queue_roundtrip(site, "/", &conn).await;
}

#[tokio::test]
async fn ftp_refuses_closed_port() {
    let port = common::free_port().await;
    let err = backends::connect(&ftp_site(port))
        .await
        .err()
        .expect("must fail");
    assert!(
        matches!(err, transfera_core::Error::Connection(_)),
        "{err:?}"
    );
}

fn webdav_site(port: u16) -> Site {
    let mut site = Site::new(Protocol::WebDav, "127.0.0.1");
    site.port = port;
    site.use_tls = false;
    site
}

#[tokio::test]
async fn webdav_conformance() {
    let dir = tempfile::tempdir().unwrap();
    let port = common::start_webdav_server(dir.path()).await;
    let conn = backends::connect(&webdav_site(port))
        .await
        .expect("webdav connect");
    common::conformance(conn.as_ref(), "/").await;
}

#[tokio::test]
async fn webdav_queue_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let port = common::start_webdav_server(dir.path()).await;
    let site = webdav_site(port);
    let conn = backends::connect(&site).await.unwrap();
    common::queue_roundtrip(site, "/", &conn).await;
}

/// Parses `user:pass@host:port[/extra]`.
fn parse_env(var: &str) -> Option<(String, String, String, u16, String)> {
    let raw = std::env::var(var).ok()?;
    let (creds, rest) = raw.rsplit_once('@')?;
    let (user, pass) = creds.split_once(':')?;
    let (hostport, extra) = rest.split_once('/').unwrap_or((rest, ""));
    let (host, port) = hostport.rsplit_once(':')?;
    Some((
        user.into(),
        pass.into(),
        host.into(),
        port.parse().ok()?,
        extra.into(),
    ))
}

/// Connects to the SSH test server described by `var`, trusting its host key on first use.
async fn ssh_suite(protocol: Protocol, var: &str) {
    let Some((user, pass, host, port, extra)) = parse_env(var) else {
        eprintln!("{var} not set; skipping");
        return;
    };
    // One config dir (and so one known_hosts) for every SSH test in this binary.
    static CONFIG: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    let cfg = CONFIG.get_or_init(|| tempfile::tempdir().unwrap());
    // SAFETY: every test touching the variable sets the same value.
    unsafe { std::env::set_var(transfera_core::config::CONFIG_DIR_ENV, cfg.path()) };

    let mut site = Site::new(protocol, host);
    site.port = port;
    site.username = user;
    site.password = Some(pass);

    // First contact: unknown host key must be reported, then trusted.
    let conn = match backends::connect(&site).await {
        Err(transfera_core::Error::UnknownHostKey {
            host, port, key, ..
        }) => {
            let mut kh = transfera_core::known_hosts::KnownHosts::load_default().unwrap();
            kh.add(&host, port, &key).unwrap();
            backends::connect(&site).await.expect("connect")
        }
        // The other SSH test may have trusted the key already.
        Ok(conn) => conn,
        Err(e) => panic!("expected UnknownHostKey, got {e:?}"),
    };
    assert_eq!(conn.protocol(), protocol);
    let base = if extra.is_empty() {
        conn.home().await.unwrap()
    } else {
        format!("/{extra}")
    };
    // SFTP and SCP may share one server: give each its own folder.
    let root = conn.join(&base, &format!("suite-{}", protocol.scheme()));
    let _ = conn.mkdir(&root).await;
    common::conformance(conn.as_ref(), &root).await;
    common::queue_roundtrip(site, &root, &conn).await;
    conn.remove_dir(&root).await.unwrap();
}

#[tokio::test]
async fn sftp_conformance() {
    ssh_suite(Protocol::Sftp, "TRANSFERA_TEST_SFTP").await;
}

#[tokio::test]
async fn scp_conformance() {
    ssh_suite(Protocol::Scp, "TRANSFERA_TEST_SCP").await;
}

fn s3_site(access: &str, secret: &str, host: &str, port: u16, bucket: &str) -> Site {
    let mut site = Site::new(Protocol::S3, host);
    site.port = port;
    site.use_tls = false;
    site.path_style = true;
    site.username = access.into();
    site.password = Some(secret.into());
    site.bucket = bucket.into();
    site
}

#[tokio::test]
async fn s3_conformance() {
    let dir = tempfile::tempdir().unwrap();
    let port = common::start_s3_server(dir.path(), "transfera").await;
    let site = s3_site(
        common::S3_ACCESS_KEY,
        common::S3_SECRET_KEY,
        "127.0.0.1",
        port,
        "transfera",
    );
    let conn = backends::connect(&site).await.expect("s3 connect");
    common::conformance(conn.as_ref(), "/").await;
    common::queue_roundtrip(site, "/", &conn).await;
}

#[tokio::test]
async fn s3_rejects_bad_credentials() {
    let dir = tempfile::tempdir().unwrap();
    let port = common::start_s3_server(dir.path(), "transfera").await;
    let site = s3_site(
        common::S3_ACCESS_KEY,
        "wrong",
        "127.0.0.1",
        port,
        "transfera",
    );
    assert!(backends::connect(&site).await.is_err());
}

/// Same suite against a real S3-compatible service (AWS, MinIO, …) when configured.
#[tokio::test]
async fn s3_external_conformance() {
    let Some((access, secret, host, port, bucket)) = parse_env("TRANSFERA_TEST_S3") else {
        eprintln!("TRANSFERA_TEST_S3 not set; skipping");
        return;
    };
    let mut site = s3_site(&access, &secret, &host, port, &bucket);
    site.use_tls = port == 443;
    let conn = backends::connect(&site).await.expect("s3 connect");
    common::conformance(conn.as_ref(), "/").await;
    common::queue_roundtrip(site, "/", &conn).await;
}
