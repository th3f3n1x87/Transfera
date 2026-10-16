//! Local FTP + WebDAV servers for trying Transfera without a real server.
//!
//! ```sh
//! cargo run -p transfera-core --example test_servers [ROOT_DIR]
//! ```
//!
//! * FTP:    `ftp://anonymous@127.0.0.1:2121`  (any password)
//! * WebDAV: `http://127.0.0.1:4918`
//!
//! Both serve the same folder (a temporary demo folder unless `ROOT_DIR` is given).

use std::convert::Infallible;
use std::path::PathBuf;

use dav_server::{DavHandler, fakels::FakeLs, localfs::LocalFs};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use tokio::net::TcpListener;

#[tokio::main]
async fn main() {
    let root: PathBuf = match std::env::args().nth(1) {
        Some(dir) => dir.into(),
        None => {
            let dir = std::env::temp_dir().join("transfera-demo");
            seed_demo(&dir);
            dir
        }
    };
    println!("Serving {}", root.display());

    let ftp_root = root.clone();
    let ftp = libunftp::ServerBuilder::new(Box::new(move || {
        unftp_sbe_fs::Filesystem::new(ftp_root.clone()).unwrap()
    }))
    .greeting("Transfera demo FTP server")
    .passive_ports(50000..=50100)
    .build()
    .unwrap();
    tokio::spawn(async move {
        println!("FTP     ftp://anonymous@127.0.0.1:2121");
        if let Err(e) = ftp.listen("127.0.0.1:2121").await {
            eprintln!("FTP server error: {e}");
        }
    });

    let dav = DavHandler::builder()
        .filesystem(LocalFs::new(&root, false, false, false))
        .locksystem(FakeLs::new())
        .build_handler();
    let listener = TcpListener::bind("127.0.0.1:4918").await.unwrap();
    println!("WebDAV  http://127.0.0.1:4918");
    println!("Press Ctrl+C to stop.");
    loop {
        let (stream, _) = listener.accept().await.unwrap();
        let dav = dav.clone();
        tokio::spawn(async move {
            let _ = http1::Builder::new()
                .serve_connection(
                    TokioIo::new(stream),
                    service_fn(move |req| {
                        let dav = dav.clone();
                        async move { Ok::<_, Infallible>(dav.handle(req).await) }
                    }),
                )
                .await;
        });
    }
}

fn seed_demo(dir: &std::path::Path) {
    let files: &[(&str, usize)] = &[
        ("Documents/Report Q3.pdf", 482_000),
        ("Documents/Notes.md", 2_400),
        ("Documents/Budget 2026.xlsx", 96_000),
        ("Photos/Holiday/beach.jpg", 2_800_000),
        ("Photos/Holiday/sunset.png", 3_400_000),
        ("Photos/portrait.heic", 1_900_000),
        ("Projects/website/index.html", 12_000),
        ("Projects/website/style.css", 6_400),
        ("Projects/website/app.js", 48_000),
        ("Projects/backup-2026-10.tar.gz", 24_000_000),
        ("Music/demo.flac", 18_000_000),
        ("README.txt", 1_200),
        ("installer.zip", 9_800_000),
        ("video-presentation.mp4", 42_000_000),
    ];
    for (path, size) in files {
        let p = dir.join(path);
        if p.exists() {
            continue;
        }
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        let data: Vec<u8> = (0..*size).map(|i| (i % 251) as u8).collect();
        std::fs::write(&p, data).unwrap();
    }
}
