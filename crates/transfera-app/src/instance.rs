//! Single-instance support. The first Transfera process listens on a localhost socket; a second
//! launch (for example from an `sftp://` link while Transfera sits in the tray) hands its request
//! to it and exits instead of opening another window.
//!
//! The socket address and a random token live in `instance.lock` inside the configuration
//! directory, so only processes of the same user can talk to the running instance.

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

const LOCK_FILE: &str = "instance.lock";
const TIMEOUT: Duration = Duration::from_millis(1500);

/// What a launch asks the running instance to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Bring the window to the front.
    Show,
    /// Show the window and connect to a URL such as `sftp://user@host`.
    Open(String),
}

impl Request {
    fn encode(&self) -> String {
        match self {
            Request::Show => "SHOW".into(),
            Request::Open(url) => format!("OPEN {}", url.replace(['\r', '\n'], "")),
        }
    }

    fn decode(line: &str) -> Option<Self> {
        match line.split_once(' ') {
            Some(("OPEN", url)) if !url.is_empty() => Some(Request::Open(url.to_owned())),
            _ if line == "SHOW" => Some(Request::Show),
            _ => None,
        }
    }
}

/// Requests forwarded by later launches, for the running instance.
pub struct Listener {
    rx: mpsc::Receiver<Request>,
    ctx: Arc<OnceLock<egui::Context>>,
    lock: PathBuf,
    token: String,
}

impl Listener {
    /// Lets the listener wake the UI when a request arrives.
    pub fn attach(&self, ctx: &egui::Context) {
        let _ = self.ctx.set(ctx.clone());
    }

    pub fn poll(&self) -> Vec<Request> {
        self.rx.try_iter().collect()
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // Only remove the lock if it is still ours (a newer instance may have replaced it).
        if read_lock(&self.lock).is_some_and(|(_, token)| token == self.token) {
            let _ = std::fs::remove_file(&self.lock);
        }
    }
}

pub enum Startup {
    /// This is the first instance.
    Primary(Listener),
    /// Another instance took over the request; this process should exit.
    Forwarded,
}

/// Becomes the primary instance, or forwards `request` to the one already running in `dir`.
pub fn acquire(dir: &Path, request: &Request) -> Startup {
    let lock = dir.join(LOCK_FILE);
    if let Some((addr, token)) = read_lock(&lock)
        && forward(addr, &token, request).is_ok()
    {
        return Startup::Forwarded;
    }
    match listen(dir, lock) {
        Ok(listener) => Startup::Primary(listener),
        Err(e) => {
            tracing::warn!("single-instance listener unavailable: {e}");
            // Still run, just without forwarding support.
            let (_, rx) = mpsc::channel();
            Startup::Primary(Listener {
                rx,
                ctx: Arc::default(),
                lock: PathBuf::new(),
                token: String::new(),
            })
        }
    }
}

fn read_lock(path: &Path) -> Option<(SocketAddr, String)> {
    let text = std::fs::read_to_string(path).ok()?;
    let (addr, token) = text.trim().split_once(' ')?;
    Some((addr.parse().ok()?, token.to_owned()))
}

fn forward(addr: SocketAddr, token: &str, request: &Request) -> std::io::Result<()> {
    let mut stream = TcpStream::connect_timeout(&addr, TIMEOUT)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    writeln!(stream, "{token} {}", request.encode())?;
    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply)?;
    if reply.trim() == "OK" {
        Ok(())
    } else {
        Err(std::io::Error::other("unexpected reply"))
    }
}

fn listen(dir: &Path, lock: PathBuf) -> std::io::Result<Listener> {
    let socket = TcpListener::bind(("127.0.0.1", 0))?;
    let addr = socket.local_addr()?;
    let token = uuid::Uuid::new_v4().simple().to_string();
    std::fs::create_dir_all(dir)?;
    std::fs::write(&lock, format!("{addr} {token}"))?;

    let (tx, rx) = mpsc::channel();
    let ctx: Arc<OnceLock<egui::Context>> = Arc::default();
    let thread_ctx = ctx.clone();
    let expected = token.clone();
    std::thread::Builder::new()
        .name("transfera-instance".into())
        .spawn(move || {
            for stream in socket.incoming().flatten() {
                let Some(request) = serve(stream, &expected) else {
                    continue;
                };
                if tx.send(request).is_err() {
                    break;
                }
                if let Some(ctx) = thread_ctx.get() {
                    ctx.request_repaint();
                }
            }
        })?;
    Ok(Listener {
        rx,
        ctx,
        lock,
        token,
    })
}

fn serve(stream: TcpStream, token: &str) -> Option<Request> {
    stream.set_read_timeout(Some(TIMEOUT)).ok()?;
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let (got, body) = line.trim_end().split_once(' ')?;
    if got != token {
        return None;
    }
    let request = Request::decode(body)?;
    let mut stream = stream;
    let _ = stream.write_all(b"OK\n");
    Some(request)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_roundtrip() {
        for r in [Request::Show, Request::Open("sftp://bob@h:22/x y".into())] {
            assert_eq!(Request::decode(&r.encode()), Some(r));
        }
        assert_eq!(Request::decode("OPEN "), None);
        assert_eq!(Request::decode("RM -rf"), None);
    }

    #[test]
    fn second_launch_is_forwarded() {
        let dir = tempfile::tempdir().unwrap();
        let Startup::Primary(primary) = acquire(dir.path(), &Request::Show) else {
            panic!("first launch must be primary");
        };
        let url = Request::Open("scp://root@10.0.0.1".into());
        assert!(matches!(acquire(dir.path(), &url), Startup::Forwarded));
        // The request arrives on the primary's channel.
        let got = primary.rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(got, url);

        // A wrong token is ignored.
        let (addr, _) = read_lock(&dir.path().join(LOCK_FILE)).unwrap();
        assert!(forward(addr, "bogus", &Request::Show).is_err());

        // Once the primary is gone, the next launch becomes primary again.
        drop(primary);
        assert!(!dir.path().join(LOCK_FILE).exists());
        assert!(matches!(
            acquire(dir.path(), &Request::Show),
            Startup::Primary(_)
        ));
    }

    #[test]
    fn stale_lock_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(LOCK_FILE), "127.0.0.1:9 deadbeef").unwrap();
        assert!(matches!(
            acquire(dir.path(), &Request::Show),
            Startup::Primary(_)
        ));
    }
}
