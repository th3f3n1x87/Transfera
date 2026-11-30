//! Glue between the immediate-mode UI thread and the Tokio runtime.
//!
//! The UI never blocks: it spawns futures through [`Bridge::spawn`] and drains finished
//! results with [`Bridge::poll`] at the start of every frame.

use std::future::Future;
use std::sync::mpsc;

use transfera_core::backends::Connection;
use transfera_core::transfer::{TransferEvent, TransferManager};
use transfera_core::{Entry, Error, Site};

/// Which file pane an operation belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    Local,
    Remote,
}

/// Identifies a session tab; events carry it so results land in the tab that asked for them.
pub type TabId = u64;

/// Results delivered back to the UI.
pub enum AppEvent {
    Connected {
        tab: TabId,
        session: u64,
        site: Site,
        conn: Connection,
        home: String,
    },
    ConnectFailed {
        tab: TabId,
        session: u64,
        site: Site,
        error: Error,
    },
    /// Result of re-opening the current site after the connection dropped.
    Reconnected {
        tab: TabId,
        session: u64,
        result: Result<Connection, Error>,
    },
    Listed {
        tab: TabId,
        side: Side,
        token: u64,
        path: String,
        result: Result<Vec<Entry>, Error>,
    },
    OpFinished {
        tab: TabId,
        side: Side,
        message: String,
        error: Option<Error>,
    },
    Transfer(TransferEvent),
    /// Result of an update check (`manual` = asked from Settings).
    UpdateChecked {
        result: Result<crate::updater::Release, String>,
        manual: bool,
    },
    /// The update file was downloaded and verified (or failed).
    UpdateDownloaded(Result<std::path::PathBuf, String>),
}

pub struct Bridge {
    rt: tokio::runtime::Runtime,
    tx: mpsc::Sender<AppEvent>,
    rx: mpsc::Receiver<AppEvent>,
    ctx: egui::Context,
    pub transfers: TransferManager,
}

impl Bridge {
    pub fn new(ctx: egui::Context, concurrency: usize) -> Self {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .thread_name("transfera-io")
            .enable_all()
            .build()
            .expect("failed to start the Tokio runtime");
        let (tx, rx) = mpsc::channel();

        let (ttx, mut trx) = tokio::sync::mpsc::unbounded_channel();
        let transfers = {
            let _guard = rt.enter();
            TransferManager::with_journal(
                concurrency,
                ttx,
                Some(TransferManager::default_journal_path()),
            )
        };
        // Forward transfer events to the UI channel and wake the UI.
        let fwd_tx = tx.clone();
        let fwd_ctx = ctx.clone();
        rt.spawn(async move {
            while let Some(ev) = trx.recv().await {
                if fwd_tx.send(AppEvent::Transfer(ev)).is_err() {
                    break;
                }
                fwd_ctx.request_repaint();
            }
        });

        Self {
            rt,
            tx,
            rx,
            ctx,
            transfers,
        }
    }

    /// Runs `fut` on the runtime and delivers its event to the UI.
    pub fn spawn<F>(&self, fut: F)
    where
        F: Future<Output = AppEvent> + Send + 'static,
    {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.rt.spawn(async move {
            let ev = fut.await;
            let _ = tx.send(ev);
            ctx.request_repaint();
        });
    }

    /// Fire-and-forget background work with no UI result.
    pub fn spawn_detached<F>(&self, fut: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        self.rt.spawn(fut);
    }

    /// Drains all results that arrived since the last frame.
    pub fn poll(&self) -> Vec<AppEvent> {
        self.rx.try_iter().collect()
    }
}
