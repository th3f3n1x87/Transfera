//! Concurrent transfer queue.
//!
//! A [`TransferManager`] owns `N` worker tasks. Each worker pulls jobs from a shared queue,
//! keeps its own connection per site (so FTP's single data channel is never shared), streams
//! bytes through a progress/cancellation wrapper and reports everything as [`TransferEvent`]s.
//!
//! Directory jobs are expanded by the worker into one job per file, so huge trees start
//! transferring immediately and every file shows up individually in the UI.
//!
//! Failed attempts are retried automatically ([`RetryPolicy`]) and, when the protocol allows
//! it, continue from the byte where they stopped: downloads keep their `.transfera-part` file,
//! uploads append to the partial remote file. Unfinished jobs are written to a journal so they
//! can be resumed after the application restarts.

use std::collections::{HashMap, HashSet};
use std::io::SeekFrom;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncSeekExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::sync::{Mutex, mpsc, watch};
use uuid::Uuid;

use crate::backends::{self, Connection};
use crate::vfs::{self, EntryKind};
use crate::{Error, Result, Site};

/// Message carried by the `io::Error` raised when a job is cancelled mid-stream.
pub const CANCELLED_MSG: &str = "transfer cancelled by user";

const PROGRESS_INTERVAL: Duration = Duration::from_millis(120);
const IDLE_DISCONNECT: Duration = Duration::from_secs(90);
const MAX_RETRY_DELAY: Duration = Duration::from_secs(60);
const JOURNAL_FLUSH: Duration = Duration::from_secs(1);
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

/// Automatic retry and resume behaviour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RetryPolicy {
    /// Attempts per job, including the first one (1 = never retry).
    pub max_attempts: u32,
    /// Wait before the first retry; every further retry waits one more step (max 60 s).
    pub delay_secs: u32,
    /// Continue interrupted transfers from where they stopped instead of starting over.
    pub resume: bool,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 5,
            delay_secs: 3,
            resume: true,
        }
    }
}

impl RetryPolicy {
    /// Pause before the next attempt once `failed` attempts have failed.
    pub fn delay(&self, failed: u32) -> Duration {
        (Duration::from_secs(self.delay_secs as u64) * failed).min(MAX_RETRY_DELAY)
    }
}

/// A request to move one file or folder between the local machine and a site.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    /// The transfer continues after `offset` bytes already on the destination.
    Resumed {
        id: JobId,
        offset: u64,
    },
    Progress {
        id: JobId,
        transferred: u64,
        total: u64,
        bytes_per_sec: f64,
    },
    /// An attempt failed; attempt number `attempt` (of `max_attempts`) starts after `delay`.
    Retrying {
        id: JobId,
        attempt: u32,
        max_attempts: u32,
        delay: Duration,
        error: String,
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

/// An unfinished job as stored in the journal (passwords are never written).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingTransfer {
    /// Job id in the session that wrote the journal (used to drop duplicated folder children).
    #[serde(default)]
    pub id: JobId,
    #[serde(default)]
    pub parent: Option<JobId>,
    /// The upload already wrote bytes to the destination, which may be continued.
    #[serde(default)]
    pub started: bool,
    /// All attempts failed; the job was waiting for a manual retry.
    #[serde(default)]
    pub failed: bool,
    pub request: TransferRequest,
    pub site: Site,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct JournalFile {
    #[serde(default, rename = "transfer")]
    transfers: Vec<PendingTransfer>,
}

/// Loads a journal, dropping children whose folder job is also present (the folder will be
/// expanded again and would queue them twice).
fn load_journal(path: &Path) -> Vec<PendingTransfer> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let file: JournalFile = match toml::from_str(&text) {
        Ok(f) => f,
        Err(e) => {
            tracing::warn!(
                "ignoring unreadable transfer journal {}: {e}",
                path.display()
            );
            return Vec::new();
        }
    };
    let ids: HashSet<JobId> = file.transfers.iter().map(|t| t.id).collect();
    file.transfers
        .into_iter()
        .filter(|t| t.parent.is_none_or(|p| !ids.contains(&p)))
        .collect()
}

struct Job {
    id: JobId,
    site: Arc<Site>,
    req: TransferRequest,
    cancel: Arc<AtomicBool>,
    started: Arc<AtomicBool>,
    /// Children already queued by a folder job (a retried expansion must not queue them twice).
    expanded: StdMutex<HashSet<String>>,
}

/// Book-keeping for jobs that are queued, running or failed (manual retry + journal).
struct Record {
    site: Arc<Site>,
    req: TransferRequest,
    parent: Option<JobId>,
    started: Arc<AtomicBool>,
    failed: bool,
}

struct Shared {
    queue_tx: mpsc::UnboundedSender<Job>,
    queue_rx: Mutex<mpsc::UnboundedReceiver<Job>>,
    events: mpsc::UnboundedSender<TransferEvent>,
    cancels: StdMutex<HashMap<JobId, Arc<AtomicBool>>>,
    records: StdMutex<HashMap<JobId, Record>>,
    /// Jobs found in the journal at startup, waiting for the user to resume or discard them.
    restorable: StdMutex<Vec<PendingTransfer>>,
    journal: Option<PathBuf>,
    dirty: AtomicBool,
    next_id: AtomicU64,
    pending: AtomicUsize,
    paused: watch::Sender<bool>,
    policy: StdMutex<OverwritePolicy>,
    retry: StdMutex<RetryPolicy>,
}

impl Shared {
    fn emit(&self, ev: TransferEvent) {
        let _ = self.events.send(ev);
    }

    fn push(
        &self,
        site: Arc<Site>,
        req: TransferRequest,
        parent: Option<JobId>,
        started: bool,
    ) -> JobId {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        let cancel = Arc::new(AtomicBool::new(false));
        let started = Arc::new(AtomicBool::new(started));
        self.cancels.lock().unwrap().insert(id, cancel.clone());
        self.records.lock().unwrap().insert(
            id,
            Record {
                site: site.clone(),
                req: req.clone(),
                parent,
                started: started.clone(),
                failed: false,
            },
        );
        self.dirty.store(true, Ordering::Relaxed);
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
            started,
            expanded: StdMutex::new(HashSet::new()),
        });
        id
    }

    fn finish(&self, id: JobId, ev: TransferEvent) {
        self.cancels.lock().unwrap().remove(&id);
        {
            let mut records = self.records.lock().unwrap();
            if matches!(ev, TransferEvent::Failed { .. }) {
                if let Some(r) = records.get_mut(&id) {
                    r.failed = true;
                }
            } else {
                records.remove(&id);
            }
        }
        self.dirty.store(true, Ordering::Relaxed);
        self.emit(ev);
        if self.pending.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.emit(TransferEvent::Idle);
        }
    }

    fn snapshot(&self) -> JournalFile {
        let mut transfers: Vec<PendingTransfer> = self
            .records
            .lock()
            .unwrap()
            .iter()
            .map(|(id, r)| PendingTransfer {
                id: *id,
                parent: r.parent,
                started: r.started.load(Ordering::Relaxed),
                failed: r.failed,
                request: r.req.clone(),
                site: (*r.site).clone(),
            })
            .collect();
        transfers.sort_by_key(|t| t.id);
        transfers.extend(self.restorable.lock().unwrap().iter().cloned());
        JournalFile { transfers }
    }

    /// Writes the journal now (atomically: temp file + rename).
    fn write_journal(&self) -> Result<()> {
        let Some(path) = &self.journal else {
            return Ok(());
        };
        self.dirty.store(false, Ordering::Relaxed);
        let file = self.snapshot();
        if file.transfers.is_empty() {
            return match std::fs::remove_file(path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
                _ => Ok(()),
            };
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = toml::to_string_pretty(&file).map_err(|e| Error::Config(e.to_string()))?;
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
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
        Self::with_journal(concurrency, events, None)
    }

    /// Like [`TransferManager::new`], persisting unfinished jobs to `journal` (TOML). Jobs left
    /// over by a previous run are available through [`TransferManager::restorable`].
    pub fn with_journal(
        concurrency: usize,
        events: mpsc::UnboundedSender<TransferEvent>,
        journal: Option<PathBuf>,
    ) -> Self {
        let (queue_tx, queue_rx) = mpsc::unbounded_channel();
        let (paused, _) = watch::channel(false);
        let restorable = journal.as_deref().map(load_journal).unwrap_or_default();
        let shared = Arc::new(Shared {
            queue_tx,
            queue_rx: Mutex::new(queue_rx),
            events,
            cancels: StdMutex::new(HashMap::new()),
            records: StdMutex::new(HashMap::new()),
            restorable: StdMutex::new(restorable),
            journal,
            dirty: AtomicBool::new(false),
            next_id: AtomicU64::new(0),
            pending: AtomicUsize::new(0),
            paused,
            policy: StdMutex::new(OverwritePolicy::default()),
            retry: StdMutex::new(RetryPolicy::default()),
        });
        for _ in 0..concurrency.max(1) {
            tokio::spawn(worker(shared.clone()));
        }
        if shared.journal.is_some() {
            let flusher = shared.clone();
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(JOURNAL_FLUSH).await;
                    if flusher.dirty.load(Ordering::Relaxed) {
                        let s = flusher.clone();
                        let res = tokio::task::spawn_blocking(move || s.write_journal()).await;
                        if let Ok(Err(e)) = res {
                            tracing::warn!("cannot write transfer journal: {e}");
                        }
                    }
                }
            });
        }
        Self { shared }
    }

    /// Default journal location inside the configuration directory.
    pub fn default_journal_path() -> PathBuf {
        crate::config::config_dir().join("queue.toml")
    }

    /// Queues a transfer and returns its id.
    pub fn enqueue(&self, site: Site, req: TransferRequest) -> JobId {
        self.shared.push(Arc::new(site), req, None, false)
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

    /// Queues a failed job again, continuing where it stopped. Returns the new job id.
    pub fn retry(&self, id: JobId) -> Option<JobId> {
        self.retry_with(id, |_| {})
    }

    /// Like [`TransferManager::retry`], letting `fill` complete the site first (e.g. a
    /// password that was not available when the job was queued).
    pub fn retry_with(&self, id: JobId, fill: impl FnOnce(&mut Site)) -> Option<JobId> {
        let record = {
            let mut records = self.shared.records.lock().unwrap();
            if !records.get(&id).is_some_and(|r| r.failed) {
                return None;
            }
            records.remove(&id)?
        };
        let started = record.started.load(Ordering::Relaxed);
        let mut site = (*record.site).clone();
        fill(&mut site);
        // Keep sharing the original `Arc` unless `fill` changed something.
        let site = if site == *record.site {
            record.site
        } else {
            Arc::new(site)
        };
        Some(self.shared.push(site, record.req, None, started))
    }

    /// Ids of the jobs that failed and can be retried, oldest first.
    pub fn failed_jobs(&self) -> Vec<JobId> {
        let records = self.shared.records.lock().unwrap();
        let mut ids: Vec<JobId> = records
            .iter()
            .filter(|(_, r)| r.failed)
            .map(|(id, _)| *id)
            .collect();
        ids.sort_unstable();
        ids
    }

    /// Forgets a failed job and deletes its partial download.
    pub fn discard(&self, id: JobId) {
        let removed = {
            let mut records = self.shared.records.lock().unwrap();
            if records.get(&id).is_some_and(|r| r.failed) {
                records.remove(&id)
            } else {
                None
            }
        };
        if let Some(r) = removed {
            remove_partial(&r.req);
            self.shared.dirty.store(true, Ordering::Relaxed);
        }
    }

    /// Jobs left unfinished by a previous run (see [`TransferManager::with_journal`]).
    pub fn restorable(&self) -> Vec<PendingTransfer> {
        self.shared.restorable.lock().unwrap().clone()
    }

    /// Queues the jobs of a previous run again. `fill` completes each site (e.g. with the
    /// password from the keychain) before its jobs are queued. Returns how many were queued.
    pub fn resume_restorable(&self, mut fill: impl FnMut(&mut Site)) -> usize {
        let pending = std::mem::take(&mut *self.shared.restorable.lock().unwrap());
        let n = pending.len();
        // Jobs of the same site share one `Arc` site, like freshly queued ones do.
        let mut sites: HashMap<Uuid, Arc<Site>> = HashMap::new();
        for mut t in pending {
            let site = sites
                .entry(t.site.id)
                .or_insert_with(|| {
                    fill(&mut t.site);
                    Arc::new(t.site.clone())
                })
                .clone();
            self.shared.push(site, t.request, None, t.started);
        }
        self.shared.dirty.store(true, Ordering::Relaxed);
        n
    }

    /// Drops the jobs of a previous run together with their partial downloads.
    pub fn discard_restorable(&self) {
        let pending = std::mem::take(&mut *self.shared.restorable.lock().unwrap());
        for t in &pending {
            remove_partial(&t.request);
        }
        self.shared.dirty.store(true, Ordering::Relaxed);
    }

    /// Writes the journal immediately (call before exiting).
    pub fn flush_journal(&self) -> Result<()> {
        self.shared.write_journal()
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

    pub fn set_retry_policy(&self, retry: RetryPolicy) {
        *self.shared.retry.lock().unwrap() = retry;
    }

    /// Number of jobs queued or running.
    pub fn pending(&self) -> usize {
        self.shared.pending.load(Ordering::SeqCst)
    }
}

/// Deletes the `.transfera-part` file (and its sidecar) of an abandoned download.
fn remove_partial(req: &TransferRequest) {
    if req.direction == Direction::Download && !req.is_dir {
        let part = part_path(&req.local_path);
        let _ = std::fs::remove_file(meta_path(&part));
        let _ = std::fs::remove_file(part);
    }
}

/// Sleeps for `delay`; returns `false` early if the job gets cancelled meanwhile.
async fn wait_or_cancel(delay: Duration, cancel: &AtomicBool) -> bool {
    let step = Duration::from_millis(200);
    let mut left = delay;
    while !left.is_zero() {
        if cancel.load(Ordering::SeqCst) {
            return false;
        }
        let d = left.min(step);
        tokio::time::sleep(d).await;
        left -= d;
    }
    !cancel.load(Ordering::SeqCst)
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
            let retry = *shared.retry.lock().unwrap();
            match res {
                Err(e)
                    if e.is_transient()
                        && attempt < retry.max_attempts
                        && !job.cancel.load(Ordering::SeqCst) =>
                {
                    // Drop a possibly broken connection and retry with backoff.
                    conns.remove(&job.site.id);
                    let delay = retry.delay(attempt);
                    shared.emit(TransferEvent::Retrying {
                        id,
                        attempt: attempt + 1,
                        max_attempts: retry.max_attempts,
                        delay,
                        error: e.to_string(),
                    });
                    if !wait_or_cancel(delay, &job.cancel).await {
                        break Err(Error::Cancelled);
                    }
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
                if e.is_transient() {
                    conns.remove(&job.site.id);
                }
                TransferEvent::Failed {
                    id,
                    error: e.to_string(),
                }
            }
        };
        if matches!(ev, TransferEvent::Cancelled { .. }) {
            remove_partial(&job.req);
        }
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
    let resume = shared.retry.lock().unwrap().resume;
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
            let fingerprint = part_fingerprint(src.size, src.modified);
            let can_resume = resume && fs.can_resume_download();
            let mut offset = 0;
            if can_resume && let Ok(meta) = tokio::fs::metadata(&part).await {
                let saved = tokio::fs::read_to_string(meta_path(&part)).await.ok();
                offset = resume_offset(meta.len(), src.size, saved.as_deref(), &fingerprint);
            }
            let res = if offset > 0 && offset == src.size {
                Ok(0) // every byte arrived earlier; only the final rename was missing
            } else {
                let file = if offset > 0 {
                    let mut f = tokio::fs::OpenOptions::new()
                        .write(true)
                        .open(&part)
                        .await?;
                    f.set_len(offset).await?;
                    f.seek(SeekFrom::Start(offset)).await?;
                    shared.emit(TransferEvent::Resumed { id: job.id, offset });
                    f
                } else {
                    // Remember which remote file the part belongs to, for a later resume.
                    tokio::fs::write(meta_path(&part), &fingerprint).await?;
                    tokio::fs::File::create(&part).await?
                };
                tracker.start_at(offset);
                let mut sink = ProgressIo {
                    inner: file,
                    tracker,
                };
                let res = fs.download_from(&req.remote_path, offset, &mut sink).await;
                let res = match res {
                    Ok(n) => sink.inner.flush().await.map(|_| n).map_err(Error::from),
                    Err(e) => Err(e),
                };
                drop(sink);
                res
            };
            let res = res.and_then(|n| {
                let got = offset + n;
                if src.size > 0 && got < src.size {
                    // The stream ended early: keep the part so the retry can continue it.
                    Err(Error::Connection(format!(
                        "transfer interrupted after {got} of {} bytes",
                        src.size
                    )))
                } else {
                    Ok(got)
                }
            });
            match res {
                Ok(n) => {
                    if tokio::fs::try_exists(&req.local_path)
                        .await
                        .unwrap_or(false)
                    {
                        tokio::fs::remove_file(&req.local_path).await?;
                    }
                    tokio::fs::rename(&part, &req.local_path).await?;
                    let _ = tokio::fs::remove_file(meta_path(&part)).await;
                    Ok(Outcome::Done(n))
                }
                Err(e) => {
                    // Keep what arrived so far when a later attempt can continue from it.
                    if !can_resume || job.cancel.load(Ordering::SeqCst) {
                        remove_partial(req);
                    }
                    Err(e)
                }
            }
        }
        Direction::Upload => {
            let meta = tokio::fs::metadata(&req.local_path).await?;
            let size = meta.len();
            tracker.total = size;
            let started = job.started.load(Ordering::SeqCst);
            let mut offset = 0;
            if let Ok(dst) = fs.stat(&req.remote_path).await {
                if started {
                    // The partial destination is ours: continue it instead of applying the policy.
                    if resume && fs.can_resume_upload() && !dst.is_dir() && dst.size < size {
                        offset = dst.size;
                    }
                } else {
                    let src_time = meta
                        .modified()
                        .ok()
                        .map(chrono::DateTime::<chrono::Utc>::from);
                    if let Some(reason) =
                        should_skip(policy, size, src_time, dst.size, dst.modified)
                    {
                        return Ok(Outcome::Skipped(reason));
                    }
                }
            }
            let mut file = tokio::fs::File::open(&req.local_path).await?;
            if offset > 0 {
                file.seek(SeekFrom::Start(offset)).await?;
                shared.emit(TransferEvent::Resumed { id: job.id, offset });
            }
            tracker.start_at(offset);
            let mut source = ProgressIo {
                inner: file,
                tracker,
            };
            if !job.started.swap(true, Ordering::SeqCst) {
                shared.dirty.store(true, Ordering::Relaxed);
            }
            let n = fs
                .upload_from(&req.remote_path, offset, &mut source, size)
                .await?;
            if offset > 0 {
                // Appending is only correct if the server kept exactly the bytes we expected.
                let written = fs.stat(&req.remote_path).await.map(|e| e.size).ok();
                if written != Some(size) {
                    job.started.store(false, Ordering::SeqCst);
                    return Err(Error::Connection(format!(
                        "resumed upload has an unexpected size ({written:?} instead of {size}); \
                         starting over"
                    )));
                }
            }
            Ok(Outcome::Done(offset + n))
        }
    }
}

/// Identifies the remote file a partial download was taken from (size + modification time,
/// exactly as the backend reports them, so server clock or time zone quirks cancel out).
fn part_fingerprint(size: u64, modified: Option<chrono::DateTime<chrono::Utc>>) -> String {
    format!("{size} {}", modified.map_or(0, |t| t.timestamp()))
}

/// Bytes of an existing partial download that can be kept (0 = start over).
fn resume_offset(part_len: u64, remote_size: u64, saved: Option<&str>, current: &str) -> u64 {
    // Without a matching fingerprint the remote file may have changed since.
    if part_len > 0 && part_len <= remote_size && saved.map(str::trim) == Some(current) {
        part_len
    } else {
        0
    }
}

fn part_path(p: &Path) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(PART_SUFFIX);
    PathBuf::from(s)
}

/// Sidecar of a part file holding its [`part_fingerprint`].
fn meta_path(part: &Path) -> PathBuf {
    let mut s = part.as_os_str().to_owned();
    s.push(".meta");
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

/// Queues one child of a folder job unless a previous attempt already did.
fn push_child(shared: &Shared, job: &Job, req: TransferRequest) {
    let key = match req.direction {
        Direction::Upload => req.remote_path.clone(),
        Direction::Download => req.local_path.to_string_lossy().into_owned(),
    };
    if job.expanded.lock().unwrap().insert(key) {
        shared.push(job.site.clone(), req, Some(job.id), false);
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
                        push_child(
                            shared,
                            job,
                            TransferRequest {
                                direction: Direction::Upload,
                                local_path: de.path(),
                                remote_path: child_remote,
                                is_dir: false,
                                size: meta.len(),
                            },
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
                        push_child(
                            shared,
                            job,
                            TransferRequest {
                                direction: Direction::Download,
                                local_path: child_local,
                                remote_path: entry.path.clone(),
                                is_dir: false,
                                size: entry.size,
                            },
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
    /// Bytes already present when this attempt started (excluded from the speed).
    base: u64,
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
            base: 0,
            started: now,
            last: now - PROGRESS_INTERVAL,
            cancel,
            events,
        }
    }

    /// Counts `offset` bytes as already transferred (resumed jobs).
    fn start_at(&mut self, offset: u64) {
        self.done = offset;
        self.base = offset;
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
                bytes_per_sec: (self.done - self.base) as f64 / secs,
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
    fn resume_offset_rules() {
        let t0 = chrono::DateTime::from_timestamp(1_000, 0);
        let fp = part_fingerprint(100, t0);
        assert_eq!(fp, "100 1000");
        assert_eq!(resume_offset(40, 100, Some("100 1000\n"), &fp), 40);
        assert_eq!(resume_offset(100, 100, Some(&fp), &fp), 100);
        // Remote changed, no sidecar, part larger than the source, empty part.
        assert_eq!(resume_offset(40, 100, Some("100 999"), &fp), 0);
        assert_eq!(resume_offset(40, 100, None, &fp), 0);
        assert_eq!(resume_offset(140, 100, Some(&fp), &fp), 0);
        assert_eq!(resume_offset(0, 100, Some(&fp), &fp), 0);
    }

    #[test]
    fn retry_delay_grows_and_caps() {
        let r = RetryPolicy {
            max_attempts: 10,
            delay_secs: 5,
            resume: true,
        };
        assert_eq!(r.delay(1), Duration::from_secs(5));
        assert_eq!(r.delay(3), Duration::from_secs(15));
        assert_eq!(r.delay(30), MAX_RETRY_DELAY);
    }

    #[test]
    fn journal_roundtrip_drops_children_of_pending_folders() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("queue.toml");
        let mut site = Site::new(crate::Protocol::Sftp, "example.com");
        site.password = Some("secret".into());
        let req = |remote: &str, is_dir| TransferRequest {
            direction: Direction::Download,
            local_path: dir.path().join("x"),
            remote_path: remote.into(),
            is_dir,
            size: 3,
        };
        let entry = |id, parent, r| PendingTransfer {
            id,
            parent,
            started: false,
            failed: false,
            request: r,
            site: site.clone(),
        };
        let file = JournalFile {
            transfers: vec![
                entry(1, None, req("/folder", true)),
                entry(2, Some(1), req("/folder/a", false)),
                entry(3, Some(99), req("/other/b", false)),
            ],
        };
        std::fs::write(&path, toml::to_string_pretty(&file).unwrap()).unwrap();
        assert!(!std::fs::read_to_string(&path).unwrap().contains("secret"));
        let loaded = load_journal(&path);
        let remotes: Vec<_> = loaded
            .iter()
            .map(|t| t.request.remote_path.as_str())
            .collect();
        assert_eq!(remotes, ["/folder", "/other/b"]);
        assert_eq!(loaded[0].site.host, "example.com");
        assert!(load_journal(&dir.path().join("missing.toml")).is_empty());
    }

    #[test]
    fn part_suffix() {
        assert!(
            part_path(Path::new("x/y.bin"))
                .to_string_lossy()
                .ends_with(".bin.transfera-part")
        );
    }

    /// Collects events until the queue is idle.
    async fn drain(rx: &mut mpsc::UnboundedReceiver<TransferEvent>) -> Vec<TransferEvent> {
        let mut out = Vec::new();
        loop {
            let ev = tokio::time::timeout(Duration::from_secs(20), rx.recv())
                .await
                .expect("queue did not become idle")
                .expect("channel closed");
            if matches!(ev, TransferEvent::Idle) {
                return out;
            }
            out.push(ev);
        }
    }

    fn payload() -> Vec<u8> {
        (0..300_000u32).map(|i| (i % 253) as u8).collect()
    }

    #[tokio::test]
    async fn download_continues_from_part_file() {
        let dir = tempfile::tempdir().unwrap();
        let remote = dir.path().join("remote.bin");
        let local = dir.path().join("out").join("remote.bin");
        let data = payload();
        std::fs::write(&remote, &data).unwrap();
        std::fs::create_dir_all(local.parent().unwrap()).unwrap();

        // What an interrupted earlier attempt leaves behind.
        let fs = crate::backends::local::LocalFs::default();
        let src = vfs::RemoteFs::stat(&fs, &remote.to_string_lossy())
            .await
            .unwrap();
        let part = part_path(&local);
        std::fs::write(&part, &data[..100_000]).unwrap();
        std::fs::write(meta_path(&part), part_fingerprint(src.size, src.modified)).unwrap();

        let (tx, mut rx) = mpsc::unbounded_channel();
        let manager = TransferManager::new(1, tx);
        manager.enqueue(
            Site::local(),
            TransferRequest {
                direction: Direction::Download,
                local_path: local.clone(),
                remote_path: remote.to_string_lossy().into_owned(),
                is_dir: false,
                size: data.len() as u64,
            },
        );
        let events = drain(&mut rx).await;
        assert!(
            events.iter().any(|e| matches!(
                e,
                TransferEvent::Resumed {
                    offset: 100_000,
                    ..
                }
            )),
            "{events:?}"
        );
        assert!(
            events
                .iter()
                .any(|e| matches!(e, TransferEvent::Completed { bytes: 300_000, .. }))
        );
        assert!(std::fs::read(&local).unwrap() == data);
        assert!(!part.exists() && !meta_path(&part).exists());
    }

    #[tokio::test]
    async fn stale_part_file_is_discarded() {
        let dir = tempfile::tempdir().unwrap();
        let remote = dir.path().join("remote.bin");
        let local = dir.path().join("local.bin");
        let data = payload();
        std::fs::write(&remote, &data).unwrap();
        let part = part_path(&local);
        std::fs::write(&part, b"garbage from another file").unwrap();
        std::fs::write(meta_path(&part), "1 1").unwrap();

        let (tx, mut rx) = mpsc::unbounded_channel();
        let manager = TransferManager::new(1, tx);
        manager.enqueue(
            Site::local(),
            TransferRequest {
                direction: Direction::Download,
                local_path: local.clone(),
                remote_path: remote.to_string_lossy().into_owned(),
                is_dir: false,
                size: 0,
            },
        );
        let events = drain(&mut rx).await;
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, TransferEvent::Resumed { .. }))
        );
        assert!(std::fs::read(&local).unwrap() == data);
    }

    #[tokio::test]
    async fn journal_restores_and_continues_an_upload() {
        let dir = tempfile::tempdir().unwrap();
        let journal = dir.path().join("queue.toml");
        let local = dir.path().join("big.bin");
        let remote = dir.path().join("uploaded.bin");
        let data = payload();
        std::fs::write(&local, &data).unwrap();
        // The previous run managed to upload the first 120 000 bytes.
        std::fs::write(&remote, &data[..120_000]).unwrap();
        let file = JournalFile {
            transfers: vec![PendingTransfer {
                id: 7,
                parent: None,
                started: true,
                failed: false,
                request: TransferRequest {
                    direction: Direction::Upload,
                    local_path: local.clone(),
                    remote_path: remote.to_string_lossy().into_owned(),
                    is_dir: false,
                    size: data.len() as u64,
                },
                site: Site::local(),
            }],
        };
        std::fs::write(&journal, toml::to_string_pretty(&file).unwrap()).unwrap();

        let (tx, mut rx) = mpsc::unbounded_channel();
        let manager = TransferManager::with_journal(1, tx, Some(journal.clone()));
        assert_eq!(manager.restorable().len(), 1);
        let mut filled = 0;
        assert_eq!(manager.resume_restorable(|_| filled += 1), 1);
        assert_eq!(filled, 1);
        let events = drain(&mut rx).await;
        assert!(
            events.iter().any(|e| matches!(
                e,
                TransferEvent::Resumed {
                    offset: 120_000,
                    ..
                }
            )),
            "{events:?}"
        );
        assert!(std::fs::read(&remote).unwrap() == data);
        // Nothing left to resume: the journal disappears.
        manager.flush_journal().unwrap();
        assert!(!journal.exists());
    }

    #[tokio::test]
    async fn failed_jobs_can_be_retried_by_id() {
        let dir = tempfile::tempdir().unwrap();
        let remote = dir.path().join("later.bin");
        let local = dir.path().join("later-local.bin");
        let (tx, mut rx) = mpsc::unbounded_channel();
        let manager = TransferManager::new(1, tx);
        manager.set_retry_policy(RetryPolicy {
            max_attempts: 1,
            ..RetryPolicy::default()
        });
        let id = manager.enqueue(
            Site::local(),
            TransferRequest {
                direction: Direction::Download,
                local_path: local.clone(),
                remote_path: remote.to_string_lossy().into_owned(),
                is_dir: false,
                size: 0,
            },
        );
        let events = drain(&mut rx).await;
        assert!(
            events
                .iter()
                .any(|e| matches!(e, TransferEvent::Failed { .. }))
        );
        assert_eq!(manager.failed_jobs(), vec![id]);

        std::fs::write(&remote, b"now it exists").unwrap();
        let new_id = manager.retry(id).expect("retry");
        assert_ne!(new_id, id);
        drain(&mut rx).await;
        assert_eq!(std::fs::read(&local).unwrap(), b"now it exists");
        assert!(manager.failed_jobs().is_empty());
        assert!(manager.retry(id).is_none());
    }
}
