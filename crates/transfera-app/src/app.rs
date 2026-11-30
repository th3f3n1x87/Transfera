//! Application state and the per-frame update loop.

use std::path::{Path, PathBuf};

use egui::{Frame, Key, Margin, Modifiers, Ui};
use rust_i18n::t;
use transfera_core::backends::{self, Connection};
use transfera_core::known_hosts::KnownHosts;
use transfera_core::site::{self as sites, SiteStore};
use transfera_core::transfer::{Direction, TransferRequest, sanitize_name};
use transfera_core::{Entry, Error, Site, secrets, vfs};

use crate::bridge::{AppEvent, Bridge, Side, TabId};
use crate::instance::{self, Request};
use crate::protocols::{self, Launch};
use crate::session::Session;
use crate::settings::{self, Settings, ThemeMode};
use crate::theme::{self, Palette};
use crate::tray::{Tray, TrayCommand};
use crate::ui::connect_bar::{ConnectAction, ConnectBar, Status};
use crate::ui::dialogs::{
    self, Dialog, DialogOutcome, SiteEditor, UpdateDialog, VaultDialog, VaultMode,
};
use crate::ui::file_pane::PaneAction;
use crate::ui::sidebar::{self, Sidebar, SidebarAction, SidebarState};
use crate::ui::tabs::{self, TabAction, TabInfo, TabState};
use crate::ui::toasts::{ToastKind, Toasts};
use crate::ui::transfers::{Level, TransferAction, TransfersPanel};
use crate::updater;

pub struct TransferaApp {
    bridge: Bridge,
    settings: Settings,
    palette: Palette,
    applied: Option<bool>,
    sites: SiteStore,
    sites_path: PathBuf,
    sidebar: Sidebar,
    connect_bar: ConnectBar,
    /// Open session tabs (never empty) and the one on screen.
    tabs: Vec<Session>,
    active: usize,
    next_tab: TabId,
    transfers: TransfersPanel,
    dialog: Option<Dialog>,
    toasts: Toasts,
    title: String,
    tray: Option<Tray>,
    instance: instance::Listener,
    /// The window is hidden in the tray.
    hidden: bool,
    /// Quit for real even though closing normally hides to the tray.
    quitting: bool,
    /// Requested from a dialog; applied in `logic` where the context is at hand.
    pending_hide: bool,
    pending_quit: bool,
    /// The transfer panel was just expanded: give it back its previous height.
    restore_transfers_height: bool,
    /// Portable copy: a site password waiting for the master-password vault to be unlocked.
    pending_secret: Option<(uuid::Uuid, zeroize::Zeroizing<String>)>,
    /// Newest release found on GitHub, when newer than this build.
    update: Option<updater::Release>,
    /// When the last automatic update check started (`None` = not yet).
    update_checked_at: Option<std::time::Instant>,
    update_checking: bool,
    /// Web page to open on the next frame (needs the context).
    open_page: Option<String>,
    started: std::time::Instant,
}

impl TransferaApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        launch: Launch,
        instance: instance::Listener,
    ) -> Self {
        theme::install_fonts(&cc.egui_ctx);

        let mut settings: Settings = cc
            .storage
            .and_then(|s| eframe::get_value(s, settings::STORAGE_KEY))
            .unwrap_or_default();
        if settings.language.is_empty() {
            settings.language = settings::detect_language();
        }
        rust_i18n::set_locale(&settings.language);

        let bridge = Bridge::new(cc.egui_ctx.clone(), settings.concurrency);
        bridge.transfers.set_policy(settings.overwrite);
        bridge.transfers.set_retry_policy(settings.retry);

        let sites_path = SiteStore::default_path();
        let sites = SiteStore::load(&sites_path).unwrap_or_else(|e| {
            tracing::error!("cannot load sites: {e}");
            SiteStore::default()
        });

        let local_path = settings
            .local_path
            .clone()
            .filter(|p| Path::new(p).is_dir())
            .or_else(|| dirs::home_dir().map(|h| h.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "/".into());

        let mut app = Self {
            bridge,
            settings,
            palette: Palette::dark(),
            applied: None,
            sites,
            sites_path,
            sidebar: Sidebar::default(),
            connect_bar: ConnectBar::default(),
            tabs: vec![Session::new(1, local_path)],
            active: 0,
            next_tab: 2,
            transfers: TransfersPanel::default(),
            dialog: None,
            toasts: Toasts::default(),
            title: String::new(),
            tray: Tray::new(&cc.egui_ctx),
            instance,
            hidden: launch.hidden,
            quitting: false,
            pending_hide: false,
            pending_quit: false,
            restore_transfers_height: false,
            pending_secret: None,
            update: None,
            update_checked_at: None,
            update_checking: false,
            open_page: None,
            started: std::time::Instant::now(),
        };
        // Portable copy: ask for the master password before anything else.
        if secrets::store() == secrets::Store::Vault {
            match secrets::vault_state() {
                secrets::VaultState::Missing => {
                    app.dialog = Some(Dialog::Vault(VaultDialog::new(VaultMode::Create)))
                }
                secrets::VaultState::Locked => {
                    app.dialog = Some(Dialog::Vault(VaultDialog::new(VaultMode::Unlock)))
                }
                secrets::VaultState::Unlocked => {}
            }
        }
        app.instance.attach(&cc.egui_ctx);
        // Starting hidden needs a tray icon to come back from.
        if launch.hidden && app.tray.is_none() {
            app.show_window(&cc.egui_ctx);
        }
        if let Some(url) = &launch.url {
            app.open_url(url);
        }
        app.transfers.log(Level::Info, t!("log.welcome"));
        app.transfers.collapsed = app.settings.transfers_collapsed;
        app.transfers.interrupted = app.bridge.transfers.restorable().len();
        if app.transfers.interrupted > 0 {
            let n = app.transfers.interrupted;
            app.transfers.log(
                Level::Info,
                t!(
                    if n == 1 {
                        "log.interrupted_one"
                    } else {
                        "log.interrupted"
                    },
                    n = n
                ),
            );
        }
        app.list(1, Side::Local);
        app
    }

    // ------------------------------------------------------------------- tabs

    fn tab(&mut self, id: TabId) -> Option<&mut Session> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    fn current(&mut self) -> &mut Session {
        &mut self.tabs[self.active]
    }

    fn active_id(&self) -> TabId {
        self.tabs[self.active].id
    }

    /// Opens an empty tab next to the current one, starting in the same local folder.
    fn new_tab(&mut self) -> TabId {
        let id = self.next_tab;
        self.next_tab += 1;
        let local_path = self.tabs[self.active].local.path.clone();
        self.tabs
            .insert(self.active + 1, Session::new(id, local_path));
        self.active += 1;
        self.list(id, Side::Local);
        id
    }

    /// The tab a new connection goes to: the current one when it is free, a new one otherwise.
    fn tab_for_connection(&mut self) -> TabId {
        if self.tabs[self.active].is_idle() {
            self.active_id()
        } else {
            self.new_tab()
        }
    }

    fn tab_with_site(&self, id: uuid::Uuid) -> Option<usize> {
        self.tabs
            .iter()
            .position(|t| t.site().is_some_and(|s| s.id == id))
    }

    /// Connects a site from the sidebar: shows its tab when it is already open.
    fn open_site(&mut self, site: Site) {
        if let Some(i) = self.tab_with_site(site.id) {
            self.active = i;
        } else {
            let tab = self.tab_for_connection();
            self.connect(tab, site);
        }
    }

    fn close_tab(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        let id = self.tabs[index].id;
        self.disconnect(id);
        if self.tabs.len() == 1 {
            // The last tab stays, just disconnected.
            return;
        }
        self.tabs.remove(index);
        if self.active > index || self.active == self.tabs.len() {
            self.active -= 1;
        }
    }

    fn close_other_tabs(&mut self, keep: usize) {
        let keep_id = self.tabs[keep].id;
        let others: Vec<TabId> = self
            .tabs
            .iter()
            .map(|t| t.id)
            .filter(|id| *id != keep_id)
            .collect();
        for id in others {
            self.disconnect(id);
        }
        self.tabs.retain(|t| t.id == keep_id);
        self.active = 0;
    }

    /// Opens a second session to the same server, in the same folders.
    fn duplicate_tab(&mut self, index: usize) {
        let source = &self.tabs[index];
        let Some(mut site) = source.site().cloned() else {
            return;
        };
        if source.remote.is_connected() && !source.remote.path.is_empty() {
            site.initial_path = source.remote.path.clone();
        }
        self.active = index;
        let id = self.new_tab();
        self.connect(id, site);
    }

    fn tab_action(&mut self, action: TabAction) {
        match action {
            TabAction::Select(i) => self.active = i.min(self.tabs.len() - 1),
            TabAction::Close(i) => self.close_tab(i),
            TabAction::CloseOthers(i) => self.close_other_tabs(i),
            TabAction::Duplicate(i) => self.duplicate_tab(i),
            TabAction::New => {
                self.new_tab();
            }
        }
    }

    /// Ctrl+T new tab, Ctrl+W close it, Ctrl+(Shift+)Tab cycle through tabs.
    fn tab_shortcuts(&mut self, ctx: &egui::Context) {
        if self.dialog.is_some() {
            return;
        }
        let (new, close, prev, next) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::COMMAND, Key::T),
                i.consume_key(Modifiers::COMMAND, Key::W),
                // Shift first: the plain pattern would also match Ctrl+Shift+Tab.
                i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Tab),
                i.consume_key(Modifiers::COMMAND, Key::Tab),
            )
        });
        let n = self.tabs.len();
        if new {
            self.new_tab();
        } else if close {
            self.close_tab(self.active);
        } else if prev {
            self.active = (self.active + n - 1) % n;
        } else if next {
            self.active = (self.active + 1) % n;
        }
    }

    // ---------------------------------------------------------------- listing

    fn list(&mut self, tab: TabId, side: Side) {
        let Some(s) = self.tabs.iter_mut().find(|t| t.id == tab) else {
            return;
        };
        let pane = s.pane(side);
        let Some(conn) = pane.conn.clone() else {
            return;
        };
        pane.token += 1;
        pane.loading = true;
        let token = pane.token;
        let path = pane.path.clone();
        self.bridge.spawn(async move {
            let result = conn.list(&path).await;
            AppEvent::Listed {
                tab,
                side,
                token,
                path,
                result,
            }
        });
    }

    fn navigate(&mut self, tab: TabId, side: Side, path: String) {
        let Some(s) = self.tab(tab) else {
            return;
        };
        let pane = s.pane(side);
        pane.push_history(&path);
        pane.path = path;
        pane.selected.clear();
        pane.filter.clear();
        pane.error = None;
        self.list(tab, side);
    }

    // ------------------------------------------------------------- connection

    fn connect(&mut self, tab: TabId, mut site: Site) {
        if site.password.is_none() && self.sites.get(site.id).is_some() {
            site.password = secrets::get_password(site.id);
        }
        let Some(s) = self.tabs.iter_mut().find(|t| t.id == tab) else {
            return;
        };
        if let Some(conn) = s.remote.conn.take() {
            self.bridge.spawn_detached(async move {
                let _ = conn.disconnect().await;
            });
        }
        s.remote.clear();
        s.remote_site = None;
        s.remote.connecting = true;
        s.session += 1;
        s.reconnecting = false;
        s.auto_reconnected = false;
        s.connecting = Some(site.clone());
        let session = s.session;
        self.transfers
            .log(Level::Info, t!("log.connecting", site = site.url()));
        self.bridge.spawn(async move {
            match backends::connect(&site).await {
                Ok(conn) => {
                    let home = conn.home().await.unwrap_or_else(|_| "/".into());
                    AppEvent::Connected {
                        tab,
                        session,
                        site,
                        conn,
                        home,
                    }
                }
                Err(error) => AppEvent::ConnectFailed {
                    tab,
                    session,
                    site,
                    error,
                },
            }
        });
    }

    /// Opens a fresh connection to the tab's site and lists the folder that was shown,
    /// e.g. after the server or the network dropped the previous one.
    fn reconnect(&mut self, tab: TabId) {
        let Some(s) = self.tabs.iter_mut().find(|t| t.id == tab) else {
            return;
        };
        let Some(site) = s.remote_site.clone() else {
            return;
        };
        if s.reconnecting {
            return;
        }
        s.reconnecting = true;
        s.session += 1;
        s.remote.error = None;
        s.remote.loading = true;
        let session = s.session;
        self.transfers
            .log(Level::Info, t!("log.reconnecting", site = site.url()));
        self.bridge.spawn(async move {
            AppEvent::Reconnected {
                tab,
                session,
                result: backends::connect(&site).await,
            }
        });
    }

    /// Connects to a `sftp://user@host/path` style link, reusing a matching saved site.
    fn open_url(&mut self, url: &str) {
        let mut site = match Site::parse_url(url) {
            Ok(s) => s,
            Err(e) => {
                self.toasts.push(ToastKind::Error, e.to_string());
                return;
            }
        };
        protocols::decode_credentials(&mut site);
        let saved = self.sites.sites.iter().find(|s| {
            s.protocol == site.protocol
                && s.host.eq_ignore_ascii_case(&site.host)
                && s.port == site.port
                && (site.username.is_empty() || s.username == site.username)
        });
        if let Some(saved) = saved {
            let mut saved = saved.clone();
            if !site.initial_path.is_empty() {
                saved.initial_path = site.initial_path.clone();
            }
            if site.password.is_some() {
                saved.password = site.password.clone();
            }
            site = saved;
        }
        let tab = self.tab_for_connection();
        self.connect(tab, site);
    }

    fn show_window(&mut self, ctx: &egui::Context) {
        self.hidden = false;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    fn hide_window(&mut self, ctx: &egui::Context) {
        self.hidden = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        self.transfers.log(Level::Info, t!("log.hidden_to_tray"));
    }

    fn quit(&mut self, ctx: &egui::Context) {
        self.quitting = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn register_protocols(&mut self) {
        match protocols::register_default_handler() {
            Ok(()) => self
                .toasts
                .push(ToastKind::Success, t!("toast.protocols_registered")),
            Err(e) => self.toasts.push(ToastKind::Error, e),
        }
    }

    /// Hiding to the tray instead of quitting, asking the first time.
    fn handle_close_request(&mut self, ctx: &egui::Context) {
        if self.quitting || self.tray.is_none() {
            return;
        }
        if !self.settings.tray_hint_shown {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.dialog = Some(Dialog::CloseChoice);
        } else if self.settings.close_to_tray {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.hide_window(ctx);
        }
    }

    fn tray_tooltip(&self) -> String {
        let pending = self.bridge.transfers.pending();
        if pending == 0 {
            "Transfera".to_owned()
        } else if self.transfers.paused {
            t!("tray.tooltip_paused", n = pending).to_string()
        } else {
            t!("tray.tooltip_active", n = pending).to_string()
        }
    }

    fn disconnect(&mut self, tab: TabId) {
        let Some(s) = self.tabs.iter_mut().find(|t| t.id == tab) else {
            return;
        };
        if let Some(conn) = s.remote.conn.take() {
            self.bridge.spawn_detached(async move {
                let _ = conn.disconnect().await;
            });
        }
        if let Some(site) = s.remote_site.take() {
            self.transfers.log(
                Level::Info,
                t!("log.disconnected", site = site.display_name()),
            );
        }
        s.remote.clear();
        s.connecting = None;
        s.reconnecting = false;
        s.session += 1;
        s.focused = Side::Local;
    }

    /// Shows a dialog raised by a (possibly background) tab, bringing that tab to the front
    /// so the dialog's outcome applies to it. Never replaces a dialog already on screen.
    fn tab_dialog(&mut self, tab: TabId, dialog: Dialog) -> bool {
        if self.dialog.is_some() {
            return false;
        }
        if let Some(i) = self.tabs.iter().position(|t| t.id == tab) {
            self.active = i;
        }
        self.dialog = Some(dialog);
        true
    }

    // ---------------------------------------------------------------- events

    fn handle_event(&mut self, ev: AppEvent) {
        match ev {
            AppEvent::Connected {
                tab,
                session,
                site,
                conn,
                home,
            } => {
                let Some(s) = self
                    .tabs
                    .iter_mut()
                    .find(|t| t.id == tab && t.session == session)
                else {
                    // Cancelled, replaced or the tab was closed meanwhile.
                    self.bridge.spawn_detached(async move {
                        let _ = conn.disconnect().await;
                    });
                    return;
                };
                s.connecting = None;
                s.remote.connecting = false;
                s.remote.conn = Some(conn);
                s.remote.title = site.display_name();
                s.remote.protocol = Some(site.protocol);
                let start = if site.initial_path.trim().is_empty()
                    || site.protocol == transfera_core::Protocol::WebDav
                {
                    home
                } else {
                    transfera_core::path::normalize(&site.initial_path)
                };
                s.remote.path = start;
                s.focused = Side::Remote;
                self.toasts.push(
                    ToastKind::Success,
                    t!("toast.connected", site = site.display_name()),
                );
                self.transfers
                    .log(Level::Success, t!("log.connected", site = site.url()));
                let url = site.url();
                self.settings.history.retain(|h| h != &url);
                self.settings.history.insert(0, url);
                self.settings.history.truncate(10);
                s.remote_site = Some(site);
                self.list(tab, Side::Remote);
            }
            AppEvent::ConnectFailed {
                tab,
                session,
                site,
                error,
            } => {
                let Some(s) = self
                    .tabs
                    .iter_mut()
                    .find(|t| t.id == tab && t.session == session)
                else {
                    return;
                };
                s.connecting = None;
                s.remote.connecting = false;
                match error {
                    Error::UnknownHostKey {
                        host,
                        port,
                        fingerprint,
                        key,
                    } => {
                        let shown = self.tab_dialog(
                            tab,
                            Dialog::HostKey {
                                site: site.clone(),
                                host: host.clone(),
                                port,
                                fingerprint,
                                key,
                            },
                        );
                        if !shown {
                            let msg = t!("hostkey.unknown_busy", host = host).to_string();
                            self.transfers.log(Level::Error, msg.clone());
                            self.toasts.push(ToastKind::Error, msg);
                        }
                    }
                    Error::HostKeyMismatch {
                        host,
                        expected,
                        actual,
                    } => {
                        self.transfers.log(
                            Level::Error,
                            t!("log.hostkey_mismatch", host = host.clone()),
                        );
                        self.tab_dialog(
                            tab,
                            Dialog::HostKeyMismatch {
                                host,
                                expected,
                                actual,
                            },
                        );
                    }
                    other => {
                        let msg = other.to_string();
                        self.transfers.log(
                            Level::Error,
                            t!("log.connect_failed", site = site.url(), error = msg.clone()),
                        );
                        self.toasts.push(ToastKind::Error, msg);
                    }
                }
            }
            AppEvent::Reconnected {
                tab,
                session,
                result,
            } => {
                let Some(s) = self
                    .tabs
                    .iter_mut()
                    .find(|t| t.id == tab && t.session == session)
                else {
                    if let Ok(conn) = result {
                        self.bridge.spawn_detached(async move {
                            let _ = conn.disconnect().await;
                        });
                    }
                    return;
                };
                s.reconnecting = false;
                match result {
                    Ok(conn) => {
                        if let Some(old) = s.remote.conn.replace(conn) {
                            self.bridge.spawn_detached(async move {
                                let _ = old.disconnect().await;
                            });
                        }
                        if let Some(site) = &s.remote_site {
                            self.transfers
                                .log(Level::Success, t!("log.reconnected", site = site.url()));
                        }
                        self.list(tab, Side::Remote);
                    }
                    Err(e) => {
                        let msg = t!("pane.reconnect_failed", error = e.to_string()).to_string();
                        s.remote.loading = false;
                        s.remote.error = Some(msg.clone());
                        self.transfers.log(Level::Error, msg);
                    }
                }
            }
            AppEvent::Listed {
                tab,
                side,
                token,
                path,
                result,
            } => {
                let active = self.active_id() == tab;
                let Some(s) = self.tabs.iter_mut().find(|t| t.id == tab) else {
                    return;
                };
                let auto_reconnected = s.auto_reconnected;
                let pane = s.pane(side);
                if token != pane.token {
                    return;
                }
                pane.loading = false;
                match result {
                    Ok(mut entries) => {
                        vfs::sort_entries(&mut entries);
                        pane.selected
                            .retain(|p| entries.iter().any(|e| &e.path == p));
                        pane.entries = entries;
                        pane.error = None;
                        match side {
                            // Remember the folder of the tab on screen for the next start.
                            Side::Local if active => self.settings.local_path = Some(path),
                            Side::Local => {}
                            Side::Remote => s.auto_reconnected = false,
                        }
                    }
                    // The connection died (timeout, server restart, network change…):
                    // reconnect once on our own and show the same folder again.
                    Err(e) if side == Side::Remote && e.is_transient() && !auto_reconnected => {
                        s.auto_reconnected = true;
                        self.transfers.log(Level::Error, e.to_string());
                        self.reconnect(tab);
                    }
                    Err(e) => {
                        let e = e.to_string();
                        pane.entries.clear();
                        pane.error = Some(e.clone());
                        self.transfers.log(Level::Error, e);
                    }
                }
            }
            AppEvent::OpFinished {
                tab,
                side,
                message,
                error,
            } => {
                let lost = error
                    .as_ref()
                    .is_some_and(|e| side == Side::Remote && e.is_transient());
                match error {
                    None => self.transfers.log(Level::Info, message),
                    Some(e) => {
                        let e = e.to_string();
                        self.transfers.log(Level::Error, format!("{message}: {e}"));
                        self.toasts.push(ToastKind::Error, e);
                    }
                }
                if lost {
                    self.reconnect(tab);
                } else {
                    self.list(tab, side);
                }
            }
            AppEvent::UpdateChecked { result, manual } => {
                self.update_checking = false;
                match result {
                    Ok(release) if release.version > updater::Version::current() => {
                        let skipped = release.version.to_string() == self.settings.skipped_version;
                        let version = release.version;
                        self.update = Some(release);
                        if manual || !skipped {
                            self.transfers
                                .log(Level::Info, t!("update.log_available", version = version));
                            self.show_update_dialog();
                        }
                    }
                    Ok(_) => {
                        self.update = None;
                        if manual {
                            self.toasts
                                .push(ToastKind::Success, t!("update.up_to_date"));
                        }
                    }
                    Err(e) => {
                        tracing::warn!("update check failed: {e}");
                        if manual {
                            self.toasts
                                .push(ToastKind::Error, t!("update.check_failed", error = e));
                        }
                    }
                }
            }
            AppEvent::UpdateDownloaded(result) => {
                let kind = updater::install_kind();
                let outcome = result.and_then(|file| updater::apply(kind, &file));
                match outcome {
                    Ok(()) => {
                        self.transfers.log(Level::Info, t!("update.restarting"));
                        // The installer / new copy takes over: leave now.
                        self.pending_quit = true;
                    }
                    Err(e) => {
                        if let Some(Dialog::Update(u)) = &mut self.dialog {
                            u.progress = None;
                            u.error = Some(t!("update.failed", error = e).to_string());
                        } else {
                            self.toasts
                                .push(ToastKind::Error, t!("update.failed", error = e));
                        }
                    }
                }
            }
            AppEvent::Transfer(ev) => {
                let idle = matches!(ev, transfera_core::transfer::TransferEvent::Idle);
                self.transfers.apply(ev);
                if idle {
                    // Refresh every tab's panes so new files show up.
                    let ids: Vec<TabId> = self.tabs.iter().map(|t| t.id).collect();
                    for id in ids {
                        self.list(id, Side::Local);
                        self.list(id, Side::Remote);
                    }
                }
            }
        }
    }

    // --------------------------------------------------------------- actions

    fn enqueue(&mut self, from: Side, entries: Vec<Entry>) {
        let s = &self.tabs[self.active];
        let Some(site) = s.remote_site.clone() else {
            return;
        };
        let Some(remote) = s.remote.conn.clone() else {
            return;
        };
        let count = entries.len();
        for e in entries {
            let req = match from {
                Side::Local => TransferRequest {
                    direction: Direction::Upload,
                    remote_path: remote.join(&s.remote.path, &e.name),
                    local_path: PathBuf::from(&e.path),
                    is_dir: e.is_dir(),
                    size: e.size,
                },
                Side::Remote => TransferRequest {
                    direction: Direction::Download,
                    local_path: Path::new(&s.local.path).join(sanitize_name(&e.name)),
                    remote_path: e.path.clone(),
                    is_dir: e.is_dir(),
                    size: e.size,
                },
            };
            self.bridge.transfers.enqueue(site.clone(), req);
        }
        if count > 0 {
            self.toasts.push(
                ToastKind::Info,
                t!(
                    if count == 1 {
                        "toast.queued_one"
                    } else {
                        "toast.queued"
                    },
                    n = count
                ),
            );
        }
    }

    fn upload_os_files(&mut self, paths: Vec<PathBuf>) {
        let entries: Vec<Entry> = paths
            .into_iter()
            .filter_map(|p| {
                let meta = std::fs::metadata(&p).ok()?;
                Some(Entry {
                    name: p.file_name()?.to_string_lossy().into_owned(),
                    path: p.to_string_lossy().into_owned(),
                    kind: if meta.is_dir() {
                        transfera_core::EntryKind::Dir
                    } else {
                        transfera_core::EntryKind::File
                    },
                    size: meta.len(),
                    modified: None,
                    permissions: None,
                })
            })
            .collect();
        self.enqueue(Side::Local, entries);
    }

    /// Handles an action of a pane of the tab on screen.
    fn pane_action(&mut self, ctx: &egui::Context, side: Side, action: PaneAction) {
        let tab = self.active_id();
        match action {
            PaneAction::Navigate(path) => self.navigate(tab, side, path),
            // After an error the remote connection may be dead: open a new one.
            PaneAction::Refresh
                if side == Side::Remote && self.current().remote.error.is_some() =>
            {
                self.reconnect(tab);
            }
            PaneAction::Refresh => {
                self.current().pane(side).error = None;
                self.list(tab, side);
            }
            PaneAction::Transfer(entries) => self.enqueue(side, entries),
            PaneAction::Dropped(rows) => self.enqueue(rows.from, rows.entries),
            PaneAction::OsFiles(paths) => self.upload_os_files(paths),
            PaneAction::NewFolder => {
                self.dialog = Some(Dialog::NewFolder {
                    side,
                    name: String::new(),
                })
            }
            PaneAction::Rename(entry) => {
                self.dialog = Some(Dialog::Rename {
                    side,
                    name: entry.name.clone(),
                    entry,
                })
            }
            PaneAction::Delete(entries) => {
                if !entries.is_empty() {
                    self.dialog = Some(Dialog::ConfirmDelete { side, entries });
                }
            }
            PaneAction::Connect => self.open_new_site(),
            PaneAction::CopyPath(path) => {
                ctx.copy_text(path);
                self.toasts.push(ToastKind::Info, t!("toast.copied"));
            }
        }
    }

    fn open_new_site(&mut self) {
        self.open_new_site_in(String::new());
    }

    fn open_new_site_in(&mut self, group: String) {
        let site = Site {
            color: (self.sites.sites.len() % theme::AVATAR_COLORS.len()) as u8,
            group,
            ..Site::default()
        };
        self.open_site_editor(site, true);
    }

    fn open_site_editor(&mut self, site: Site, is_new: bool) {
        let groups = self.sites.group_names();
        self.dialog = Some(Dialog::SiteEditor(SiteEditor::new(site, is_new, groups)));
    }

    fn save_sites(&mut self) {
        if let Err(e) = self.sites.save(&self.sites_path) {
            self.toasts.push(ToastKind::Error, e.to_string());
        }
    }

    fn import_sites(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter(t!("dialog.export_filter"), &["toml"])
            .pick_file()
        else {
            return;
        };
        let parsed = std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|text| sites::import_sites(&text).map_err(|e| e.to_string()));
        let import = match parsed {
            Ok(i) => i,
            Err(e) => {
                self.toasts
                    .push(ToastKind::Error, t!("toast.import_failed", error = e));
                return;
            }
        };
        let report = self.sites.merge(import);
        for site in &report.added {
            if site.save_password
                && let Some(pw) = &site.password
                && let Err(e) = secrets::set_password(site.id, pw)
            {
                self.toasts.push(ToastKind::Error, e.to_string());
            }
        }
        self.save_sites();
        self.transfers.log(
            Level::Info,
            t!(
                "log.imported",
                n = report.added.len(),
                skipped = report.unchanged,
                file = path.display().to_string()
            ),
        );
        self.toasts.push(
            ToastKind::Success,
            t!(
                if report.added.len() == 1 {
                    "toast.imported_one"
                } else {
                    "toast.imported"
                },
                n = report.added.len(),
                skipped = report.unchanged
            ),
        );
    }

    fn export_sites(&mut self, include_passwords: bool) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter(t!("dialog.export_filter"), &["toml"])
            .set_file_name("transfera-sites.toml")
            .save_file()
        else {
            return;
        };
        let mut list = self.sites.sites.clone();
        if include_passwords {
            for site in &mut list {
                site.password = secrets::get_password(site.id);
            }
        }
        let groups = self.sites.group_names();
        let res = sites::export_sites(&groups, &list, include_passwords)
            .and_then(|text| std::fs::write(&path, text).map_err(Into::into));
        match res {
            Ok(()) => {
                self.dialog = None;
                self.toasts.push(
                    ToastKind::Success,
                    t!(
                        "toast.exported",
                        n = list.len(),
                        file = path.display().to_string()
                    ),
                );
            }
            Err(e) => self.toasts.push(ToastKind::Error, e.to_string()),
        }
    }

    /// Runs a file operation on a pane of the tab on screen.
    fn run_op<F>(&mut self, side: Side, message: String, op: F)
    where
        F: FnOnce(Connection) -> futures::future::BoxFuture<'static, transfera_core::Result<()>>,
    {
        let tab = self.active_id();
        let Some(conn) = self.current().pane(side).conn.clone() else {
            return;
        };
        let fut = op(conn);
        self.bridge.spawn(async move {
            let error = fut.await.err();
            AppEvent::OpFinished {
                tab,
                side,
                message,
                error,
            }
        });
    }

    fn dialog_outcome(&mut self, outcome: DialogOutcome) {
        match outcome {
            DialogOutcome::None => {}
            DialogOutcome::Close => {
                self.dialog = None;
                if self.pending_secret.take().is_some() {
                    self.toasts
                        .push(ToastKind::Info, t!("toast.vault_password_not_saved"));
                }
            }
            DialogOutcome::SaveSite { site, connect } => {
                self.dialog = None;
                let mut stored = site.clone();
                stored.password = None;
                let vault_closed = secrets::store() == secrets::Store::Vault
                    && secrets::vault_state() != secrets::VaultState::Unlocked;
                if site.save_password {
                    if let Some(pw) = &site.password {
                        if vault_closed {
                            // Saved as soon as the user creates / unlocks the vault.
                            self.pending_secret =
                                Some((site.id, zeroize::Zeroizing::new(pw.clone())));
                            self.dialog = Some(Dialog::Vault(VaultDialog::new(
                                if secrets::vault_state() == secrets::VaultState::Missing {
                                    VaultMode::Create
                                } else {
                                    VaultMode::Unlock
                                },
                            )));
                        } else if let Err(e) = secrets::set_password(site.id, pw) {
                            self.toasts.push(ToastKind::Error, e.to_string());
                        }
                    }
                } else {
                    secrets::delete_password(site.id);
                }
                self.sites.upsert(stored);
                match self.sites.save(&self.sites_path) {
                    Ok(()) => self.toasts.push(
                        ToastKind::Success,
                        t!("toast.site_saved", site = site.display_name()),
                    ),
                    Err(e) => self.toasts.push(ToastKind::Error, e.to_string()),
                }
                if connect {
                    // Reconnect the tab already showing this site with the new details.
                    let tab = match self.tab_with_site(site.id) {
                        Some(i) => {
                            self.active = i;
                            self.active_id()
                        }
                        None => self.tab_for_connection(),
                    };
                    self.connect(tab, site);
                } else {
                    for s in &mut self.tabs {
                        if let Some(current) = &mut s.remote_site
                            && current.id == site.id
                        {
                            current.name = site.name.clone();
                            s.remote.title = site.display_name();
                        }
                    }
                }
            }
            DialogOutcome::TrustHost {
                site,
                host,
                port,
                key,
            } => {
                self.dialog = None;
                match KnownHosts::load_default().and_then(|mut kh| kh.add(&host, port, &key)) {
                    Ok(()) => {
                        self.transfers
                            .log(Level::Info, t!("log.hostkey_trusted", host = host));
                        // The dialog brought the tab that asked to the front.
                        let tab = self.active_id();
                        self.connect(tab, site);
                    }
                    Err(e) => self.toasts.push(ToastKind::Error, e.to_string()),
                }
            }
            DialogOutcome::CreateFolder { side, name } => {
                self.dialog = None;
                let Some(conn) = self.current().pane(side).conn.clone() else {
                    return;
                };
                let path = conn.join(&self.current().pane(side).path, &name);
                let msg = t!("log.folder_created", path = path.clone()).to_string();
                self.run_op(side, msg, move |c| {
                    Box::pin(async move { c.mkdir(&path).await })
                });
            }
            DialogOutcome::Rename { side, entry, name } => {
                self.dialog = None;
                let Some(conn) = self.current().pane(side).conn.clone() else {
                    return;
                };
                let dir = conn
                    .parent(&entry.path)
                    .unwrap_or_else(|| self.current().pane(side).path.clone());
                let to = conn.join(&dir, &name);
                let msg = t!("log.renamed", from = entry.name.clone(), to = name).to_string();
                self.run_op(side, msg, move |c| {
                    Box::pin(async move { c.rename(&entry.path, &to).await })
                });
            }
            DialogOutcome::Delete { side, entries } => {
                self.dialog = None;
                let msg = t!(
                    if entries.len() == 1 {
                        "log.deleted_one"
                    } else {
                        "log.deleted"
                    },
                    n = entries.len()
                )
                .to_string();
                self.current().pane(side).selected.clear();
                self.run_op(side, msg, move |c| {
                    Box::pin(async move {
                        for e in &entries {
                            vfs::remove_recursive(c.as_ref(), e).await?;
                        }
                        Ok(())
                    })
                });
            }
            DialogOutcome::DeleteSite(site) => {
                self.dialog = None;
                self.sites.remove(site.id);
                secrets::delete_password(site.id);
                self.save_sites();
            }
            DialogOutcome::SaveGroup { original, name } => {
                self.dialog = None;
                match original {
                    Some(old) => {
                        self.sites.rename_group(&old, &name);
                        if let Some(c) = self
                            .settings
                            .collapsed_groups
                            .iter_mut()
                            .find(|g| **g == old)
                        {
                            *c = name.clone();
                        }
                        for s in &mut self.tabs {
                            if let Some(site) = &mut s.remote_site
                                && site.group == old
                            {
                                site.group = name.clone();
                            }
                        }
                    }
                    None => {
                        if !self.sites.add_group(&name) {
                            self.toasts
                                .push(ToastKind::Info, t!("toast.group_exists", group = name));
                            return;
                        }
                    }
                }
                self.save_sites();
            }
            DialogOutcome::DeleteGroup(name) => {
                self.dialog = None;
                self.sites.remove_group(&name);
                self.settings.collapsed_groups.retain(|g| *g != name);
                self.save_sites();
            }
            DialogOutcome::Export { include_passwords } => self.export_sites(include_passwords),
            DialogOutcome::CloseChoice { to_tray } => {
                self.dialog = None;
                self.settings.tray_hint_shown = true;
                self.settings.close_to_tray = to_tray;
                if to_tray {
                    // The dialog is closed from inside ui(): hide on the next frame's logic.
                    self.pending_hide = true;
                } else {
                    self.pending_quit = true;
                }
            }
            DialogOutcome::RegisterProtocols => self.register_protocols(),
            DialogOutcome::CheckUpdates => {
                // Keep the Settings dialog open; the result arrives as a toast or dialog.
                self.check_updates(true);
            }
            DialogOutcome::OpenPage(url) => {
                self.open_page = Some(url);
            }
            DialogOutcome::SkipUpdate(version) => {
                self.dialog = None;
                self.settings.skipped_version = version;
            }
            DialogOutcome::InstallUpdate => self.install_update(),
            DialogOutcome::OpenVault(mode) => {
                self.dialog = Some(Dialog::Vault(VaultDialog::new(mode)));
            }
            DialogOutcome::VaultCreate(pw) => {
                let pw = zeroize::Zeroizing::new(pw);
                self.vault_result(secrets::create_vault(&pw), "toast.vault_created");
            }
            DialogOutcome::VaultUnlock(pw) => {
                let pw = zeroize::Zeroizing::new(pw);
                self.vault_result(secrets::unlock_vault(&pw), "toast.vault_unlocked");
            }
            DialogOutcome::VaultChange { current, new } => {
                let (current, new) = (
                    zeroize::Zeroizing::new(current),
                    zeroize::Zeroizing::new(new),
                );
                self.vault_result(
                    secrets::change_master_password(&current, &new),
                    "toast.vault_changed",
                );
            }
            DialogOutcome::ApplySettings(s) => {
                self.dialog = None;
                let refresh = s.show_hidden != self.settings.show_hidden;
                self.bridge.transfers.set_policy(s.overwrite);
                self.bridge.transfers.set_retry_policy(s.retry);
                let language = self.settings.language.clone();
                self.settings = Settings { language, ..s };
                if refresh {
                    let ids: Vec<TabId> = self.tabs.iter().map(|t| t.id).collect();
                    for id in ids {
                        self.list(id, Side::Local);
                    }
                }
                self.toasts
                    .push(ToastKind::Success, t!("toast.settings_saved"));
            }
        }
    }

    /// Starts an update check (automatic ones are silent unless something is found).
    fn check_updates(&mut self, manual: bool) {
        if self.update_checking {
            return;
        }
        self.update_checking = true;
        self.update_checked_at = Some(std::time::Instant::now());
        self.bridge.spawn(async move {
            AppEvent::UpdateChecked {
                result: updater::latest().await,
                manual,
            }
        });
    }

    fn show_update_dialog(&mut self) {
        let Some(release) = self.update.clone() else {
            return;
        };
        if self.dialog.is_some() && !matches!(self.dialog, Some(Dialog::Settings(_))) {
            // Never replace another dialog; the sidebar badge stays available.
            return;
        }
        self.dialog = Some(Dialog::Update(UpdateDialog {
            release,
            kind: updater::install_kind(),
            progress: None,
            error: None,
            busy: self.bridge.transfers.pending() > 0,
        }));
    }

    fn install_update(&mut self) {
        let Some(Dialog::Update(u)) = &mut self.dialog else {
            return;
        };
        let Some(asset) = updater::asset_for(u.kind, &u.release).cloned() else {
            u.error = Some(t!("update.no_asset").to_string());
            return;
        };
        let progress = std::sync::Arc::new(updater::Progress::default());
        u.progress = Some(progress.clone());
        u.error = None;
        let release = u.release.clone();
        self.bridge.spawn(async move {
            AppEvent::UpdateDownloaded(updater::download(release, asset, progress).await)
        });
    }

    /// Closes the master-password dialog on success; otherwise shows the error inside it.
    fn vault_result(
        &mut self,
        result: Result<(), transfera_core::vault::VaultError>,
        success: &str,
    ) {
        match result {
            Ok(()) => {
                self.dialog = None;
                self.toasts.push(ToastKind::Success, t!(success));
                if let Some((id, pw)) = self.pending_secret.take()
                    && let Err(e) = secrets::set_password(id, &pw)
                {
                    self.toasts.push(ToastKind::Error, e.to_string());
                }
            }
            Err(e) => {
                let msg = match e {
                    transfera_core::vault::VaultError::WrongPassword => {
                        t!("vault.wrong").to_string()
                    }
                    other => other.to_string(),
                };
                if let Some(Dialog::Vault(v)) = &mut self.dialog {
                    v.error = Some(msg);
                    v.password.clear();
                    v.current.clear();
                    v.confirm.clear();
                } else {
                    self.toasts.push(ToastKind::Error, msg);
                }
            }
        }
    }

    fn sidebar_action(&mut self, action: SidebarAction) {
        match action {
            SidebarAction::ShowUpdate => self.show_update_dialog(),
            SidebarAction::Connect(site) => self.open_site(site),
            SidebarAction::ConnectNewTab(site) => {
                let tab = self.new_tab();
                self.connect(tab, site);
            }
            SidebarAction::NewSite => self.open_new_site(),
            SidebarAction::NewSiteIn(group) => self.open_new_site_in(group),
            SidebarAction::Edit(site) => self.open_site_editor(site, false),
            SidebarAction::NewGroup => {
                self.dialog = Some(Dialog::GroupName {
                    original: None,
                    name: String::new(),
                })
            }
            SidebarAction::RenameGroup(group) => {
                self.dialog = Some(Dialog::GroupName {
                    name: group.clone(),
                    original: Some(group),
                })
            }
            SidebarAction::DeleteGroup(name) => {
                let sites = self.sites.sites.iter().filter(|s| s.group == name).count();
                self.dialog = Some(Dialog::ConfirmDeleteGroup { name, sites });
            }
            SidebarAction::ToggleGroup(group) => {
                let collapsed = &mut self.settings.collapsed_groups;
                if let Some(i) = collapsed.iter().position(|g| *g == group) {
                    collapsed.remove(i);
                } else {
                    collapsed.push(group);
                }
            }
            SidebarAction::MoveToGroup(id, group) => {
                if self.sites.get(id).is_some_and(|s| s.group != group) {
                    self.sites.set_group(id, &group);
                    self.save_sites();
                }
            }
            SidebarAction::Import => self.import_sites(),
            SidebarAction::Export => {
                self.dialog = Some(Dialog::Export {
                    sites: self.sites.sites.len(),
                    include_passwords: false,
                })
            }
            SidebarAction::Duplicate(site) => {
                let mut copy = site.clone();
                copy.id = uuid::Uuid::new_v4();
                copy.name = format!("{} {}", site.display_name(), t!("sidebar.copy_suffix"));
                if let Some(pw) = secrets::get_password(site.id) {
                    let _ = secrets::set_password(copy.id, &pw);
                }
                self.sites.upsert(copy);
                self.save_sites();
            }
            SidebarAction::Delete(site) => self.dialog = Some(Dialog::ConfirmDeleteSite(site)),
            SidebarAction::CycleTheme => {
                self.settings.theme = match self.settings.theme {
                    ThemeMode::System => ThemeMode::Light,
                    ThemeMode::Light => ThemeMode::Dark,
                    ThemeMode::Dark => ThemeMode::System,
                };
            }
            SidebarAction::SetLanguage(code) => {
                self.settings.language = code.to_owned();
                rust_i18n::set_locale(code);
            }
            SidebarAction::OpenSettings => {
                self.dialog = Some(Dialog::Settings(self.settings.clone()))
            }
        }
    }

    fn transfer_action(&mut self, action: TransferAction) {
        match action {
            TransferAction::Cancel(id) => self.bridge.transfers.cancel(id),
            TransferAction::CancelAll => self.bridge.transfers.cancel_all(),
            TransferAction::TogglePause => self.toggle_pause(),
            TransferAction::ToggleCollapsed => {
                self.transfers.collapsed = !self.transfers.collapsed;
                self.settings.transfers_collapsed = self.transfers.collapsed;
                self.restore_transfers_height = !self.transfers.collapsed;
            }
            TransferAction::Retry(id) => self.retry_job(id),
            TransferAction::RetryAll => {
                for id in self.bridge.transfers.failed_jobs() {
                    self.retry_job(id);
                }
            }
            TransferAction::ClearFinished => {
                for id in self.transfers.clear_finished() {
                    self.bridge.transfers.discard(id);
                }
            }
            TransferAction::ResumeInterrupted => {
                let open = self.open_sites();
                let saved = &self.sites;
                let n = self.bridge.transfers.resume_restorable(|site| {
                    fill_password(site, &open, saved);
                });
                self.transfers.interrupted = 0;
                self.toasts.push(
                    ToastKind::Info,
                    t!(
                        if n == 1 {
                            "toast.queued_one"
                        } else {
                            "toast.queued"
                        },
                        n = n
                    ),
                );
            }
            TransferAction::DiscardInterrupted => {
                self.bridge.transfers.discard_restorable();
                self.transfers.interrupted = 0;
            }
        }
    }

    /// Queues a failed job again; the engine remembers its site, connected or not.
    fn retry_job(&mut self, id: transfera_core::transfer::JobId) {
        let open = self.open_sites();
        let saved = &self.sites;
        let retried = self.bridge.transfers.retry_with(id, |site| {
            if site.password.is_none() {
                fill_password(site, &open, saved);
            }
        });
        if retried.is_some() {
            self.transfers.jobs.remove(&id);
        }
    }

    /// Sites connected in any tab (with the password they were opened with).
    fn open_sites(&self) -> Vec<Site> {
        self.tabs
            .iter()
            .filter_map(|t| t.remote_site.clone())
            .collect()
    }

    fn toggle_pause(&mut self) {
        let paused = !self.bridge.transfers.is_paused();
        self.bridge.transfers.set_paused(paused);
        self.transfers.paused = paused;
    }

    // ------------------------------------------------------------------ view

    fn resolve_palette(&mut self, ctx: &egui::Context) {
        let dark = match self.settings.theme {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::System => ctx
                .system_theme()
                .map(|t| t == egui::Theme::Dark)
                .unwrap_or(true),
        };
        if self.applied != Some(dark) {
            self.palette = if dark {
                Palette::dark()
            } else {
                Palette::light()
            };
            theme::apply(ctx, &self.palette);
            self.applied = Some(dark);
        }
    }

    fn update_title(&mut self, ctx: &egui::Context) {
        let title = match &self.tabs[self.active].remote_site {
            Some(site) => format!("{} — Transfera", site.display_name()),
            None => "Transfera".to_owned(),
        };
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }

    fn central(&mut self, ui: &mut Ui) {
        let p = self.palette;
        let gap = 12.0;
        let mut avail = ui.available_rect_before_wrap();
        // Too narrow for two usable panes side by side: show one, with a switch on top.
        let single = avail.width() < 2.0 * PANE_MIN_WIDTH + gap;
        let (left_rect, right_rect) = if single {
            let switch = egui::Rect::from_min_size(avail.min, egui::vec2(avail.width(), 34.0));
            self.pane_switch(ui, switch);
            avail.min.y += 34.0 + 8.0;
            (avail, avail)
        } else {
            let w = ((avail.width() - gap) / 2.0).max(200.0);
            (
                egui::Rect::from_min_size(avail.min, egui::vec2(w, avail.height())),
                egui::Rect::from_min_size(
                    egui::pos2(avail.min.x + w + gap, avail.min.y),
                    egui::vec2(w, avail.height()),
                ),
            )
        };

        let show_hidden = self.settings.show_hidden;
        let modal_open = self.dialog.is_some();
        let s = &mut self.tabs[self.active];

        // Focus follows the last click.
        if !single
            && let Some(pos) = ui.input(|i| {
                i.pointer
                    .any_pressed()
                    .then(|| i.pointer.interact_pos())
                    .flatten()
            })
        {
            if left_rect.contains(pos) {
                s.focused = Side::Local;
            } else if right_rect.contains(pos) {
                s.focused = Side::Remote;
            }
        }

        let remote_connected = s.remote.is_connected();
        let focused = s.focused;

        let mut local_actions = Vec::new();
        let mut remote_actions = Vec::new();
        // Widget state (scroll offsets, column widths…) is kept per tab.
        ui.push_id(("session", s.id), |ui| {
            if !single || focused == Side::Local {
                ui.scope_builder(egui::UiBuilder::new().max_rect(left_rect), |ui| {
                    local_actions = s.local.ui(
                        ui,
                        &p,
                        remote_connected,
                        show_hidden,
                        focused == Side::Local && !modal_open,
                    );
                });
            }
            if !single || focused == Side::Remote {
                ui.scope_builder(egui::UiBuilder::new().max_rect(right_rect), |ui| {
                    remote_actions = s.remote.ui(
                        ui,
                        &p,
                        true,
                        show_hidden,
                        focused == Side::Remote && !modal_open,
                    );
                });
            }
        });
        ui.allocate_rect(ui.available_rect_before_wrap(), egui::Sense::hover());

        let ctx = ui.ctx().clone();
        for a in local_actions {
            self.pane_action(&ctx, Side::Local, a);
        }
        for a in remote_actions {
            self.pane_action(&ctx, Side::Remote, a);
        }
    }

    /// Segmented "This computer | Remote" switch used when only one pane fits.
    fn pane_switch(&mut self, ui: &mut Ui, rect: egui::Rect) {
        let p = self.palette;
        let s = &mut self.tabs[self.active];
        ui.painter().rect_filled(rect, 10.0, p.surface_alt);
        let half = rect.width() / 2.0;
        let remote_label = if s.remote_site.is_some() {
            s.remote.title.clone()
        } else {
            t!("pane.remote").to_string()
        };
        let items = [
            (
                Side::Local,
                egui_phosphor::regular::DESKTOP,
                t!("pane.local").to_string(),
            ),
            (Side::Remote, egui_phosphor::regular::CLOUD, remote_label),
        ];
        for (i, (side, icon, label)) in items.into_iter().enumerate() {
            let r = egui::Rect::from_min_size(
                egui::pos2(rect.left() + half * i as f32, rect.top()),
                egui::vec2(half, rect.height()),
            )
            .shrink(3.0);
            let resp = ui.interact(r, egui::Id::new(("pane-switch", i)), egui::Sense::click());
            let active = s.focused == side;
            if active {
                ui.painter().rect_filled(r, 8.0, p.surface);
            } else if resp.hovered() {
                ui.painter()
                    .rect_filled(r, 8.0, Palette::tint(p.surface, 120));
            }
            let color = if active { p.text } else { p.text_muted };
            // One line, elided with "…" when the site name is long.
            let mut job = egui::text::LayoutJob::simple_singleline(
                format!("{icon}  {label}"),
                theme::semibold(12.5),
                color,
            );
            job.wrap = egui::text::TextWrapping {
                max_width: r.width() - 28.0,
                max_rows: 1,
                break_anywhere: true,
                overflow_character: Some('…'),
            };
            let galley = ui.painter().layout_job(job);
            let pos = r.center() - galley.size() / 2.0;
            ui.painter().with_clip_rect(r).galley(pos, galley, color);
            if side == Side::Remote && s.remote.is_connected() {
                ui.painter().circle_filled(
                    egui::pos2(r.right() - 12.0, r.center().y),
                    3.5,
                    p.success,
                );
            }
            if resp
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                s.focused = side;
            }
        }
    }
}

/// Completes a site loaded from the queue with a password: from an open session to the same
/// site if there is one, otherwise from the keychain for saved sites.
fn fill_password(site: &mut Site, open: &[Site], saved: &SiteStore) {
    site.password = match open.iter().find(|c| c.id == site.id) {
        Some(c) => c.password.clone(),
        _ if saved.get(site.id).is_some() => secrets::get_password(site.id),
        _ => site.password.take(),
    };
}

fn tab_info(s: &Session) -> TabInfo {
    let state = if s.connecting.is_some() || s.reconnecting {
        TabState::Connecting
    } else if s.remote.is_connected() {
        TabState::Connected
    } else {
        TabState::Idle
    };
    TabInfo {
        label: s.label(),
        color: s.site().map(|site| theme::avatar_color(site.color)),
        state,
        tooltip: s.site().map(|site| site.url()),
    }
}

/// Narrowest comfortable width of a file pane.
const PANE_MIN_WIDTH: f32 = 380.0;

impl eframe::App for TransferaApp {
    /// Runs before every frame and also while the window is hidden in the tray, so transfers,
    /// tray clicks and links forwarded by other launches are handled in the background.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        for ev in self.bridge.poll() {
            self.handle_event(ev);
        }
        for request in self.instance.poll() {
            self.show_window(ctx);
            if let Request::Open(url) = request {
                self.open_url(&url);
            }
        }
        let commands = self.tray.as_ref().map(Tray::poll).unwrap_or_default();
        for cmd in commands {
            match cmd {
                TrayCommand::Show => self.show_window(ctx),
                TrayCommand::TogglePause => self.toggle_pause(),
                TrayCommand::Quit => self.quit(ctx),
            }
        }
        if std::mem::take(&mut self.pending_hide) {
            self.hide_window(ctx);
        }
        if std::mem::take(&mut self.pending_quit) {
            self.quit(ctx);
        }
        if let Some(url) = self.open_page.take() {
            ctx.open_url(egui::OpenUrl::new_tab(url));
        }
        // Update check: a few seconds after startup, then once a day.
        if self.settings.check_updates && !self.update_checking {
            const DAY: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);
            match self.update_checked_at {
                None if self.started.elapsed() >= std::time::Duration::from_secs(5) => {
                    self.check_updates(false)
                }
                None => ctx.request_repaint_after(std::time::Duration::from_secs(5)),
                Some(at) if at.elapsed() >= DAY => self.check_updates(false),
                Some(at) => ctx.request_repaint_after(DAY.saturating_sub(at.elapsed())),
            }
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            self.handle_close_request(ctx);
        }
        let tooltip = self.tray_tooltip();
        let paused = self.transfers.paused;
        if let Some(tray) = &mut self.tray {
            tray.update(&tooltip, paused);
        }
        // Keep progress (and the hidden window's logic) ticking while transfers run.
        let busy = self
            .tabs
            .iter()
            .any(|t| t.connecting.is_some() || t.reconnecting);
        if self.bridge.transfers.pending() > 0 || busy {
            ctx.request_repaint_after(std::time::Duration::from_millis(if self.hidden {
                1000
            } else {
                100
            }));
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.resolve_palette(&ctx);
        self.tab_shortcuts(&ctx);
        self.update_title(&ctx);
        let p = self.palette;

        // Sidebar (an icon rail on narrow windows).
        let compact = ctx.content_rect().width() < sidebar::COMPACT_BELOW;
        let groups = self.sites.group_names();
        let connected: Vec<uuid::Uuid> = self
            .tabs
            .iter()
            .filter_map(|t| t.remote_site.as_ref().map(|s| s.id))
            .collect();
        let sidebar_actions = egui::Panel::left("sidebar")
            .exact_size(if compact {
                sidebar::COMPACT_WIDTH
            } else {
                sidebar::WIDTH
            })
            .resizable(false)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(p.sidebar)
                    .inner_margin(Margin::symmetric(if compact { 8 } else { 14 }, 0))
                    .stroke(egui::Stroke::new(1.0, p.border)),
            )
            .show(ui, |ui| {
                self.sidebar.ui(
                    ui,
                    &p,
                    SidebarState {
                        sites: &self.sites.sites,
                        groups: &groups,
                        collapsed: &self.settings.collapsed_groups,
                        connected: &connected,
                        theme_mode: self.settings.theme,
                        language: &self.settings.language,
                        update: self.update.as_ref().map(|r| r.version.to_string()),
                    },
                    compact,
                )
            })
            .inner;
        for a in sidebar_actions {
            self.sidebar_action(a);
        }

        // Session tabs, then the connect bar of the tab on screen.
        let infos: Vec<TabInfo> = self.tabs.iter().map(tab_info).collect();
        let tab_actions = egui::Panel::top("tabs")
            .show_separator_line(false)
            .frame(Frame::new().fill(p.bg).inner_margin(Margin {
                left: 14,
                right: 14,
                top: 10,
                bottom: 0,
            }))
            .show(ui, |ui| tabs::ui(ui, &p, &infos, self.active))
            .inner;
        if self.dialog.is_none() {
            for a in tab_actions {
                self.tab_action(a);
            }
        }

        let s = &self.tabs[self.active];
        let saved = s
            .remote_site
            .as_ref()
            .is_some_and(|s| self.sites.get(s.id).is_some());
        let connect_actions = egui::Panel::top("topbar")
            .show_separator_line(false)
            .frame(Frame::new().fill(p.bg).inner_margin(Margin {
                left: 14,
                right: 14,
                top: 10,
                bottom: 10,
            }))
            .show(ui, |ui| {
                self.connect_bar.ui(
                    ui,
                    &p,
                    Status {
                        site: s.remote_site.as_ref(),
                        connecting: s.connecting.as_ref(),
                        saved,
                    },
                )
            })
            .inner;
        for a in connect_actions {
            match a {
                ConnectAction::Connect(site) => {
                    self.connect_bar.protocol = site.protocol;
                    self.connect_bar.port = site.port.to_string();
                    let tab = self.tab_for_connection();
                    self.connect(tab, site);
                }
                ConnectAction::Disconnect => self.disconnect(self.active_id()),
                ConnectAction::Cancel => {
                    let s = self.current();
                    s.session += 1;
                    s.connecting = None;
                    s.remote.connecting = false;
                }
                ConnectAction::SaveSite(site) => self.open_site_editor(site, true),
            }
        }

        // Transfers: at most ~40% of the window (less on short ones) so the panes stay usable;
        // collapsed it is just its tab bar.
        let window_h = ctx.content_rect().height();
        let share = if window_h < 700.0 { 0.32 } else { 0.42 };
        let max_transfers = (window_h * share).clamp(130.0, 600.0);
        let collapsed = self.transfers.collapsed;
        let panel = egui::Panel::bottom("transfers").show_separator_line(false);
        let panel = if collapsed {
            panel.resizable(false).exact_size(66.0)
        } else if std::mem::take(&mut self.restore_transfers_height) {
            panel
                .resizable(true)
                .exact_size(self.settings.transfers_height.clamp(130.0, max_transfers))
        } else {
            panel
                .resizable(true)
                .default_size(self.settings.transfers_height.min(max_transfers))
                .size_range(130.0..=max_transfers)
        };
        let transfer_actions = panel
            .frame(Frame::new().fill(p.bg).inner_margin(Margin {
                left: 14,
                right: 14,
                top: 6,
                bottom: 14,
            }))
            .show(ui, |ui| {
                if !collapsed {
                    self.settings.transfers_height = ui.available_height() + 20.0;
                }
                self.transfers.ui(ui, &p)
            })
            .inner;
        for a in transfer_actions {
            self.transfer_action(a);
        }

        // Panes.
        egui::CentralPanel::default()
            .frame(Frame::new().fill(p.bg).inner_margin(Margin {
                left: 14,
                right: 14,
                top: 0,
                bottom: 6,
            }))
            .show(ui, |ui| self.central(ui));

        // Modal + toasts on top.
        if let Some(dialog) = &mut self.dialog {
            let outcome = dialogs::show(&ctx, &p, dialog);
            self.dialog_outcome(outcome);
            // Hiding / quitting happens in `logic`: make sure another pass runs right away.
            if self.pending_hide || self.pending_quit {
                ctx.request_repaint();
            }
        }
        self.toasts.show(&ctx, &p, 28.0);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, settings::STORAGE_KEY, &self.settings);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Unfinished jobs stay in the journal (and partial files on disk) so they can be
        // resumed on the next start instead of being cancelled.
        if let Err(e) = self.bridge.transfers.flush_journal() {
            tracing::error!("cannot save the transfer queue: {e}");
        }
    }
}
