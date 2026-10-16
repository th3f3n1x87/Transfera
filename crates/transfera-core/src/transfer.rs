//! Concurrent transfer queue.
//!
//! A [`TransferManager`] owns `N` worker tasks. Each worker pulls jobs from a shared queue,
//! keeps its own connection per site (so FTP's single data channel is never shared), streams
//! bytes through a progress/cancellation wrapper and reports everything as [`TransferEvent`]s.
//!
//! Directory jobs are expanded by the worker into one job per file, so huge trees start
//! transferring immediately and every file shows up individually in the UI.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::sync::{Mutex, mpsc, watch};
use uuid::Uuid;

use crate::backends::{self, Connection};
use crate::vfs::{self, EntryKind};
use crate::{Error, Result, Site};

/// Message carried by the `io::Error` raised when a job is cancelled mid-stream.
pub const CANCELLED_MSG: &str = "transfer cancelled by user";

const PROGRESS_INTERVAL: Duration = Duration::from_millis(120);
const IDLE_DISCONNECT: Duration = Duration::from_secs(90);
const MAX_ATTEMPTS: u32 = 3;
const PART_SUFFIX: &str = ".transfera-part";

pub type JobId = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Direction {
    Upload,
    Download,
}

/// What to do when the destination already exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum OverwritePolicy {
    #[default]
    Overwrite,
    Skip,
    /// Overwrite only when the source is newer than the destination.
    IfNewer,
    /// Overwrite only when sizes differ (cheap "sync").
    IfDifferentSize,
}

/// A request to move one file or folder between the local machine and a site.
#[derive(Debug, Clone)]
pub struct TransferRequest {
    pub direction: Direction,
    /// Local file/folder (source for uploads, destination for downloads).
    pub local_path: PathBuf,
    /// Remote file/folder (destination for uploads, source for downloads).
    pub remote_path: String,
    pub is_dir: bool,
    /// Size in bytes if known (0 otherwise).
    pub size: u64,
}

/// Static description of a job, sent once when it is queued.
#[derive(Debug, Clone)]
pub struct JobInfo {
    pub id: JobId,
    pub parent: Option<JobId>,
    pub name: String,
    pub direction: Direction,
    pub local_path: PathBuf,
    pub remote_path: String,
    pub is_dir: bool,
    pub size: u64,
    pub site_name: String,
}

/// Everything the UI needs to render the queue.
#[derive(Debug, Clone)]
pub enum TransferEvent {
    Queued(JobInfo),
    Started {
        id: JobId,
    },
    Progress {
        id: JobId,
        transferred: u64,
        total: u64,
        bytes_per_sec: f64,
    },
    Completed {
        id: JobId,
        bytes: u64,
    },
    Skipped {
        id: JobId,
        reason: String,
    },
    Failed {
        id: JobId,
        error: String,
    },
    Cancelled {
        id: JobId,
    },
    /// No job is queued or running any more.
    Idle,
}

struct Job {
    id: JobId,
    site: Arc<Site>,
    req: TransferRequest,
    cancel: Arc<AtomicBool>,
}

struct Shared {
    queue_tx: mpsc::UnboundedSender<Job>,
    queue_rx: Mutex<mpsc::UnboundedReceiver<Job>>,
    events: mpsc::UnboundedSender<TransferEvent>,
    cancels: StdMutex<HashMap<JobId, Arc<AtomicBool>>>,
    next_id: AtomicU64,
    pending: AtomicUsize,
    paused: watch::Sender<bool>,
    policy: StdMutex<OverwritePolicy>,
}

impl Shared {
    fn emit(&self, ev: TransferEvent) {
        let _ = self.events.send(ev);
    }

    fn push(&self, site: Arc<Site>, req: TransferRequest, parent: Option<JobId>) -> JobId {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancels.lock().unwrap().insert(id, cancel.clone());
        let name = match req.direction {
            Direction::Upload => req
                .local_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            Direction::Download => crate::path::file_name(&req.remote_path),
        };
        self.emit(TransferEvent::Queued(JobInfo {
            id,
            parent,
            name,
            direction: req.direction,
            local_path: req.local_path.clone(),
            remote_path: req.remote_path.clone(),
            is_dir: req.is_dir,
            size: req.size,
            site_name: site.display_name(),
        }));
        self.pending.fetch_add(1, Ordering::SeqCst);
        let _ = self.queue_tx.send(Job {
            id,
            site,
            req,
            cancel,
        });
        id
    }

    fn finish(&self, id: JobId, ev: TransferEvent) {
        self.cancels.lock().unwrap().remove(&id);
        self.emit(ev);
        if self.pending.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.emit(TransferEvent::Idle);
        }
    }
}

/// Handle to the transfer engine. Cheap to clone.
#[derive(Clone)]
pub struct TransferManager {
    shared: Arc<Shared>,
}

impl TransferManager {
    /// Spawns `concurrency` workers on the current Tokio runtime.
    pub fn new(concurrency: usize, events: mpsc::UnboundedSender<TransferEvent>) -> Self {
        let (queue_tx, queue_rx) = mpsc::unbounded_channel();
        let (paused, _) = watch::channel(false);
        let shared = Arc::new(Shared {
            queue_tx,
            queue_rx: Mutex::new(queue_rx),
            events,
            cancels: StdMutex::new(HashMap::new()),
            next_id: AtomicU64::new(0),
            pending: AtomicUsize::new(0),
            paused,
            policy: StdMutex::new(OverwritePolicy::default()),
        });
        for _ in 0..concurrency.max(1) {
            tokio::spawn(worker(shared.clone()));
        }
        Self { shared }
    }

    /// Queues a transfer and returns its id.
    pub fn enqueue(&self, site: Site, req: TransferRequest) -> JobId {
        self.shared.push(Arc::new(site), req, None)
    }

    pub fn cancel(&self, id: JobId) {
        if let Some(flag) = self.shared.cancels.lock().unwrap().get(&id) {
            flag.store(true, Ordering::SeqCst);
        }
    }

    pub fn cancel_all(&self) {
        for flag in self.shared.cancels.lock().unwrap().values() {
            flag.store(true, Ordering::SeqCst);
        }
    }

    /// Pauses/resumes picking up *new* jobs (running ones complete).
    pub fn set_paused(&self, paused: bool) {
        self.shared.paused.send_replace(paused);
    }

    pub fn is_paused(&self) -> bool {
        *self.shared.paused.borrow()
    }

    pub fn set_policy(&self, policy: OverwritePolicy) {
        *self.shared.policy.lock().unwrap() = policy;
    }

    /// Number of jobs queued or running.
    pub fn pending(&self) -> usize {
        self.shared.pending.load(Ordering::SeqCst)
    }
}

async fn worker(shared: Arc<Shared>) {
    let mut conns: HashMap<Uuid, Connection> = HashMap::new();
    let mut paused_rx = shared.paused.subscribe();
    loop {
        let job = {
            let mut rx = shared.queue_rx.lock().await;
            match tokio::time::timeout(IDLE_DISCONNECT, rx.recv()).await {
                Ok(Some(job)) => job,
                Ok(None) => return,
                Err(_) => {
                    drop(rx);
                    for (_, c) in conns.drain() {
                        let _ = c.disconnect().await;
                    }
                    continue;
                }
            }
        };
        while *paused_rx.borrow_and_update() && !job.cancel.load(Ordering::SeqCst) {
            if paused_rx.changed().await.is_err() {
                return;
            }
        }
        let id = job.id;
        if job.cancel.load(Ordering::SeqCst) {
            shared.finish(id, TransferEvent::Cancelled { id });
            continue;
        }
        shared.emit(TransferEvent::Started { id });

        let mut attempt = 0;
        let outcome = loop {
            attempt += 1;
            let res = run_job(&shared, &mut conns, &job).await;
            match res {
                Err(e) if e.is_transient() && attempt < MAX_ATTEMPTS => {
                    if job.cancel.load(Ordering::SeqCst) {
                        break Err(Error::Cancelled);
                    }
                    // Drop a possibly broken connection and retry with backoff.
                    conns.remove(&job.site.id);
                    tokio::time::sleep(Duration::from_millis(500 * attempt as u64)).await;
                }
                other => break other,
            }
        };

        let ev = match outcome {
            Ok(Outcome::Done(bytes)) => TransferEvent::Completed { id, bytes },
            Ok(Outcome::Skipped(reason)) => TransferEvent::Skipped { id, reason },
            Err(_) if job.cancel.load(Ordering::SeqCst) => TransferEvent::Cancelled { id },
            Err(Error::Cancelled) => TransferEvent::Cancelled { id },
            Err(e) => {
                if matches!(e, Error::Connection(_)) {
                    conns.remove(&job.site.id);
                }
                TransferEvent::Failed {
                    id,
                    error: e.to_string(),
                }
            }
        };
        shared.finish(id, ev);
    }
}

enum Outcome {
    Done(u64),
    Skipped(String),
}

async fn connection(conns: &mut HashMap<Uuid, Connection>, site: &Site) -> Result<Connection> {
    if let Some(c) = conns.get(&site.id) {
        return Ok(c.clone());
    }
    let c = backends::connect(site).await?;
    conns.insert(site.id, c.clone());
    Ok(c)
}

async fn run_job(
    shared: &Arc<Shared>,
    conns: &mut HashMap<Uuid, Connection>,
    job: &Job,
) -> Result<Outcome> {
    let fs = connection(conns, &job.site).await?;
    let fs = fs.as_ref();
    let req = &job.req;
    if req.is_dir {
        return expand_dir(shared, fs, job).await;
    }
    let policy = *shared.policy.lock().unwrap();
    let mut tracker = Tracker::new(job.id, req.size, job.cancel.clone(), shared.events.clone());

    match req.direction {
        Direction::Download => {
            let src = fs.stat(&req.remote_path).await?;
            tracker.total = src.size;
            if let Ok(meta) = tokio::fs::metadata(&req.local_path).await {
                let dst_time = meta
                    .modified()
                    .ok()
                    .map(chrono::DateTime::<chrono::Utc>::from);
                if let Some(reason) =
                    should_skip(policy, src.size, src.modified, meta.len(), dst_time)
                {
                    return Ok(Outcome::Skipped(reason));
                }
            }
            if let Some(dir) = req.local_path.parent() {
                tokio::fs::create_dir_all(dir).await?;
            }
            let part = part_path(&req.local_path);
            let file = tokio::fs::File::create(&part).await?;
            let mut sink = ProgressIo {
                inner: file,
                tracker,
            };
            let res = fs.download(&req.remote_path, &mut sink).await;
            let res = match res {
                Ok(n) => sink.inner.flush().await.map(|_| n).map_err(Error::from),
                Err(e) => Err(e),
            };
            drop(sink);
            match res {
                Ok(n) => {
                    if tokio::fs::try_exists(&req.local_path)
                        .await
                        .unwrap_or(false)
                    {
                        tokio::fs::remove_file(&req.local_path).await?;
                    }
                    tokio::fs::rename(&part, &req.local_path).await?;
                    Ok(Outcome::Done(n))
                }
                Err(e) => {
                    let _ = tokio::fs::remove_file(&part).await;
                    Err(e)
                }
            }
        }
        Direction::Upload => {
            let meta = tokio::fs::metadata(&req.local_path).await?;
            tracker.total = meta.len();
            if let Ok(dst) = fs.stat(&req.remote_path).await {
                let src_time = meta
                    .modified()
                    .ok()
                    .map(chrono::DateTime::<chrono::Utc>::from);
                if let Some(reason) =
                    should_skip(policy, meta.len(), src_time, dst.size, dst.modified)
                {
                    return Ok(Outcome::Skipped(reason));
                }
            }
            let file = tokio::fs::File::open(&req.local_path).await?;
            let mut source = ProgressIo {
                inner: file,
                tracker,
            };
            let n = fs.upload(&req.remote_path, &mut source, meta.len()).await?;
            Ok(Outcome::Done(n))
        }
    }
}

fn part_path(p: &Path) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(PART_SUFFIX);
    PathBuf::from(s)
}

/// Decides whether an existing destination should be kept.
fn should_skip(
    policy: OverwritePolicy,
    src_size: u64,
    src_time: Option<chrono::DateTime<chrono::Utc>>,
    dst_size: u64,
    dst_time: Option<chrono::DateTime<chrono::Utc>>,
) -> Option<String> {
    match policy {
        OverwritePolicy::Overwrite => None,
        OverwritePolicy::Skip => Some("destination exists".into()),
        OverwritePolicy::IfDifferentSize => (src_size == dst_size).then(|| "same size".into()),
        OverwritePolicy::IfNewer => match (src_time, dst_time) {
            (Some(s), Some(d)) if s <= d => Some("destination is newer".into()),
            _ => None,
        },
    }
}

/// Expands a folder job into child jobs, creating the destination folders.
async fn expand_dir(shared: &Arc<Shared>, fs: &dyn vfs::RemoteFs, job: &Job) -> Result<Outcome> {
    let req = &job.req;
    let mut files = 0u64;
    match req.direction {
        Direction::Upload => {
            vfs::mkdir_all(fs, &req.remote_path).await?;
            let mut stack = vec![(req.local_path.clone(), req.remote_path.clone())];
            while let Some((local, remote)) = stack.pop() {
                if job.cancel.load(Ordering::SeqCst) {
                    return Err(Error::Cancelled);
                }
                let mut rd = tokio::fs::read_dir(&local).await?;
                while let Some(de) = rd.next_entry().await? {
                    let name = de.file_name().to_string_lossy().into_owned();
                    let meta = de.metadata().await?;
                    let child_remote = fs.join(&remote, &name);
                    if meta.is_dir() {
                        match fs.mkdir(&child_remote).await {
                            Ok(()) | Err(Error::AlreadyExists(_)) => {}
                            Err(e) => {
                                if !fs
                                    .stat(&child_remote)
                                    .await
                                    .map(|e| e.is_dir())
                                    .unwrap_or(false)
                                {
                                    return Err(e);
                                }
                            }
                        }
                        stack.push((de.path(), child_remote));
                    } else {
                        files += 1;
                        shared.push(
                            job.site.clone(),
                            TransferRequest {
                                direction: Direction::Upload,
                                local_path: de.path(),
                                remote_path: child_remote,
                                is_dir: false,
                                size: meta.len(),
                            },
                            Some(job.id),
                        );
                    }
                }
            }
        }
        Direction::Download => {
            tokio::fs::create_dir_all(&req.local_path).await?;
            let mut stack = vec![(req.remote_path.clone(), req.local_path.clone())];
            while let Some((remote, local)) = stack.pop() {
                if job.cancel.load(Ordering::SeqCst) {
                    return Err(Error::Cancelled);
                }
                for entry in fs.list(&remote).await? {
                    let child_local = local.join(sanitize_name(&entry.name));
                    if entry.kind == EntryKind::Dir {
                        tokio::fs::create_dir_all(&child_local).await?;
                        stack.push((entry.path.clone(), child_local));
                    } else {
                        files += 1;
                        shared.push(
                            job.site.clone(),
                            TransferRequest {
                                direction: Direction::Download,
                                local_path: child_local,
                                remote_path: entry.path.clone(),
                                is_dir: false,
                                size: entry.size,
                            },
                            Some(job.id),
                        );
                    }
                }
            }
        }
    }
    Ok(Outcome::Done(files))
}

/// Replaces characters that are invalid in local file names (mostly a Windows concern).
pub fn sanitize_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    match cleaned.as_str() {
        "" | "." | ".." => "_".into(),
        _ => cleaned,
    }
}

/// Progress bookkeeping shared by the read and write wrappers.
struct Tracker {
    id: JobId,
    total: u64,
    done: u64,
    started: Instant,
    last: Instant,
    cancel: Arc<AtomicBool>,
    events: mpsc::UnboundedSender<TransferEvent>,
}

impl Tracker {
    fn new(
        id: JobId,
        total: u64,
        cancel: Arc<AtomicBool>,
        events: mpsc::UnboundedSender<TransferEvent>,
    ) -> Self {
        let now = Instant::now();
        Self {
            id,
            total,
            done: 0,
            started: now,
            last: now - PROGRESS_INTERVAL,
            cancel,
            events,
        }
    }

    fn check(&self) -> std::io::Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                CANCELLED_MSG,
            ))
        } else {
            Ok(())
        }
    }

    fn advance(&mut self, n: usize) {
        self.done += n as u64;
        let now = Instant::now();
        if now.duration_since(self.last) >= PROGRESS_INTERVAL
            || (self.total > 0 && self.done >= self.total)
        {
            self.last = now;
            let secs = now.duration_since(self.started).as_secs_f64().max(0.001);
            let _ = self.events.send(TransferEvent::Progress {
                id: self.id,
                transferred: self.done,
                total: self.total.max(self.done),
                bytes_per_sec: self.done as f64 / secs,
            });
        }
    }
}

/// Wraps a reader or writer, reporting progress and honouring cancellation.
struct ProgressIo<T> {
    inner: T,
    tracker: Tracker,
}

impl<T: AsyncRead + Unpin> AsyncRead for ProgressIo<T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        self.tracker.check()?;
        let before = buf.filled().len();
        let poll = Pin::new(&mut self.inner).poll_read(cx, buf);
        if let Poll::Ready(Ok(())) = poll {
            let n = buf.filled().len() - before;
            self.tracker.advance(n);
        }
        poll
    }
}

impl<T: AsyncWrite + Unpin> AsyncWrite for ProgressIo<T> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        self.tracker.check()?;
        let poll = Pin::new(&mut self.inner).poll_write(cx, buf);
        if let Poll::Ready(Ok(n)) = poll {
            self.tracker.advance(n);
        }
        poll
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skip_policy() {
        let t0 = chrono::DateTime::from_timestamp(1_000, 0);
        let t1 = chrono::DateTime::from_timestamp(2_000, 0);
        assert!(should_skip(OverwritePolicy::Overwrite, 1, t0, 1, t1).is_none());
        assert!(should_skip(OverwritePolicy::Skip, 1, t0, 1, t1).is_some());
        assert!(should_skip(OverwritePolicy::IfNewer, 1, t0, 1, t1).is_some());
        assert!(should_skip(OverwritePolicy::IfNewer, 1, t1, 1, t0).is_none());
        assert!(should_skip(OverwritePolicy::IfDifferentSize, 5, t0, 5, t1).is_some());
        assert!(should_skip(OverwritePolicy::IfDifferentSize, 5, t0, 6, t1).is_none());
    }

    #[test]
    fn sanitizes_names() {
        assert_eq!(sanitize_name("a:b?.txt"), "a_b_.txt");
        assert_eq!(sanitize_name(".."), "_");
        assert_eq!(sanitize_name("ok.txt"), "ok.txt");
    }

    #[test]
    fn part_suffix() {
        assert!(
            part_path(Path::new("x/y.bin"))
                .to_string_lossy()
                .ends_with(".bin.transfera-part")
        );
    }
}
