//! Shared helpers for integration tests: embedded servers and a backend conformance suite.

#![allow(dead_code)]

use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;

use tokio::net::TcpListener;
use transfera_core::backends::Connection;
use transfera_core::transfer::{Direction, TransferEvent, TransferManager, TransferRequest};
use transfera_core::vfs::{self, RemoteFs};
use transfera_core::{EntryKind, Site};

/// Picks a free TCP port on localhost.
pub async fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// Starts an anonymous libunftp server rooted at `root`; returns its port.
pub async fn start_ftp_server(root: &Path) -> u16 {
    let port = free_port().await;
    let root = root.to_owned();
    let server = libunftp::ServerBuilder::new(Box::new(move || {
        unftp_sbe_fs::Filesystem::new(root.clone()).unwrap()
    }))
    .greeting("transfera test server")
    .passive_ports(50000..=65000)
    .build()
    .unwrap();
    let addr = format!("127.0.0.1:{port}");
    tokio::spawn(async move {
        let _ = server.listen(addr).await;
    });
    wait_for_port(port).await;
    port
}

/// Starts a dav-server WebDAV endpoint rooted at `root`; returns its port.
pub async fn start_webdav_server(root: &Path) -> u16 {
    use dav_server::{DavHandler, fakels::FakeLs, localfs::LocalFs};
    use hyper::server::conn::http1;
    use hyper::service::service_fn;
    use hyper_util::rt::TokioIo;

    let handler = DavHandler::builder()
        .filesystem(LocalFs::new(root, false, false, false))
        .locksystem(FakeLs::new())
        .build_handler();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let handler = handler.clone();
            tokio::spawn(async move {
                let _ =
                    http1::Builder::new()
                        .serve_connection(
                            TokioIo::new(stream),
                            service_fn(move |req| {
                                let handler = handler.clone();
                                async move {
                                    Ok::<_, std::convert::Infallible>(handler.handle(req).await)
                                }
                            }),
                        )
                        .await;
            });
        }
    });
    port
}

/// Credentials accepted by [`start_s3_server`].
pub const S3_ACCESS_KEY: &str = "transfera";
pub const S3_SECRET_KEY: &str = "transfera-secret";

/// Starts an in-process S3-compatible server (s3s-fs) rooted at `root` with a `bucket`
/// already created; returns its port.
pub async fn start_s3_server(root: &Path, bucket: &str) -> u16 {
    use hyper_util::rt::{TokioExecutor, TokioIo};
    use hyper_util::server::conn::auto::Builder;
    use s3s::auth::SimpleAuth;
    use s3s::service::S3ServiceBuilder;

    std::fs::create_dir_all(root.join(bucket)).unwrap();
    let fs = s3s_fs::FileSystem::new(root).unwrap();
    let mut builder = S3ServiceBuilder::new(fs);
    builder.set_auth(SimpleAuth::from_single(S3_ACCESS_KEY, S3_SECRET_KEY));
    let service = builder.build();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((socket, _)) = listener.accept().await else {
                return;
            };
            let service = service.clone();
            tokio::spawn(async move {
                let _ = Builder::new(TokioExecutor::new())
                    .serve_connection(TokioIo::new(socket), service)
                    .await;
            });
        }
    });
    port
}

async fn wait_for_port(port: u16) {
    let addr: SocketAddr = ([127, 0, 0, 1], port).into();
    for _ in 0..100 {
        if tokio::net::TcpStream::connect(addr).await.is_ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("server on port {port} did not start");
}

/// Exercises every [`RemoteFs`] operation under `root` (which must exist and be writable).
pub async fn conformance(fs: &dyn RemoteFs, root: &str) {
    let base = fs.join(root, "transfera-suite");
    let _ = vfs::remove_recursive(
        fs,
        &transfera_core::Entry {
            name: "transfera-suite".into(),
            path: base.clone(),
            kind: EntryKind::Dir,
            size: 0,
            modified: None,
            permissions: None,
        },
    )
    .await;

    fs.mkdir(&base).await.expect("mkdir");
    let nested = fs.join(&base, "nested dir");
    fs.mkdir(&nested).await.expect("mkdir nested");

    // Upload a payload larger than one buffer to exercise streaming.
    let payload: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    let file = fs.join(&nested, "data file.bin");
    let mut src: &[u8] = &payload;
    let sent = fs
        .upload(&file, &mut src, payload.len() as u64)
        .await
        .expect("upload");
    assert_eq!(sent, payload.len() as u64);

    let listing = fs.list(&nested).await.expect("list");
    assert_eq!(listing.len(), 1, "{listing:?}");
    assert_eq!(listing[0].name, "data file.bin");
    assert_eq!(listing[0].kind, EntryKind::File);
    assert_eq!(listing[0].size, payload.len() as u64);

    let top = fs.list(&base).await.expect("list base");
    assert!(
        top.iter().any(|e| e.name == "nested dir" && e.is_dir()),
        "{top:?}"
    );

    let st = fs.stat(&file).await.expect("stat");
    assert_eq!(st.size, payload.len() as u64);
    assert!(fs.stat(&nested).await.expect("stat dir").is_dir());

    let mut out = Vec::new();
    let got = fs.download(&file, &mut out).await.expect("download");
    assert_eq!(got, payload.len() as u64);
    assert_eq!(out, payload);

    let renamed = fs.join(&nested, "renamed.bin");
    fs.rename(&file, &renamed).await.expect("rename");
    let listing = fs.list(&nested).await.expect("list after rename");
    assert_eq!(listing.len(), 1);
    assert_eq!(listing[0].name, "renamed.bin");

    let missing = fs.stat(&fs.join(&base, "nope.txt")).await;
    assert!(missing.is_err());

    // Resumable transfers: ranged download and append-style upload.
    if fs.can_resume_download() {
        let mut tail = Vec::new();
        let n = fs
            .download_from(&renamed, 100_000, &mut tail)
            .await
            .expect("download_from");
        assert_eq!(n as usize, payload.len() - 100_000);
        assert_eq!(tail, payload[100_000..]);
    }
    if fs.can_resume_upload() {
        let partial = fs.join(&base, "partial.bin");
        let mut head: &[u8] = &payload[..120_000];
        fs.upload(&partial, &mut head, 120_000)
            .await
            .expect("upload head");
        let mut rest: &[u8] = &payload[120_000..];
        fs.upload_from(&partial, 120_000, &mut rest, payload.len() as u64)
            .await
            .expect("upload_from");
        assert_eq!(fs.stat(&partial).await.unwrap().size, payload.len() as u64);
        let mut whole = Vec::new();
        fs.download(&partial, &mut whole).await.unwrap();
        assert!(whole == payload, "resumed upload differs");
    }

    let base_entry = fs.stat(&base).await.expect("stat base");
    vfs::remove_recursive(fs, &base_entry)
        .await
        .expect("remove_recursive");
    let after = fs.list(root).await.expect("list root");
    assert!(
        !after.iter().any(|e| e.name == "transfera-suite"),
        "{after:?}"
    );
}

/// Uploads a local tree through the queue, downloads it back and compares.
pub async fn queue_roundtrip(site: Site, remote_root: &str, remote: &Connection) {
    let src = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(src.path().join("tree/sub/deeper")).unwrap();
    std::fs::write(src.path().join("tree/a.txt"), b"alpha").unwrap();
    std::fs::write(src.path().join("tree/sub/b.txt"), vec![7u8; 200_000]).unwrap();
    std::fs::write(src.path().join("tree/sub/deeper/c.txt"), b"").unwrap();

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let manager = TransferManager::new(3, tx);
    let remote_tree = remote.join(remote_root, "queue-tree");
    manager.enqueue(
        site.clone(),
        TransferRequest {
            direction: Direction::Upload,
            local_path: src.path().join("tree"),
            remote_path: remote_tree.clone(),
            is_dir: true,
            size: 0,
        },
    );
    wait_idle(&mut rx).await;

    let dst = tempfile::tempdir().unwrap();
    manager.enqueue(
        site,
        TransferRequest {
            direction: Direction::Download,
            local_path: dst.path().join("tree"),
            remote_path: remote_tree.clone(),
            is_dir: true,
            size: 0,
        },
    );
    wait_idle(&mut rx).await;

    for rel in ["a.txt", "sub/b.txt", "sub/deeper/c.txt"] {
        let a = std::fs::read(src.path().join("tree").join(rel)).unwrap();
        let b = std::fs::read(dst.path().join("tree").join(rel))
            .unwrap_or_else(|e| panic!("{rel} missing after roundtrip: {e}"));
        assert_eq!(a, b, "{rel} differs");
    }
    // No temporary part files left behind.
    let leftovers = walk(dst.path())
        .into_iter()
        .filter(|p| p.to_string_lossy().ends_with(".transfera-part"))
        .count();
    assert_eq!(leftovers, 0);

    let tree = remote.stat(&remote_tree).await.unwrap();
    vfs::remove_recursive(remote.as_ref(), &tree).await.unwrap();
}

/// Waits until the queue reports `Idle`, panicking on any failure.
pub async fn wait_idle(rx: &mut tokio::sync::mpsc::UnboundedReceiver<TransferEvent>) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    loop {
        let ev = tokio::time::timeout_at(deadline, rx.recv())
            .await
            .expect("queue did not become idle in time")
            .expect("event channel closed");
        match ev {
            TransferEvent::Idle => return,
            TransferEvent::Failed { id, error } => panic!("job {id} failed: {error}"),
            _ => {}
        }
    }
}

fn walk(p: &Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(p) {
        for e in rd.flatten() {
            let path = e.path();
            if path.is_dir() {
                out.extend(walk(&path));
            }
            out.push(path);
        }
    }
    out
}
