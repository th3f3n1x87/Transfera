//! One session tab: its own local and remote panes and the state of its connection.

use std::sync::Arc;

use rust_i18n::t;
use transfera_core::Site;
use transfera_core::backends::local::LocalFs;

use crate::bridge::{Side, TabId};
use crate::ui::file_pane::Pane;

pub struct Session {
    pub id: TabId,
    pub local: Pane,
    pub remote: Pane,
    pub remote_site: Option<Site>,
    pub connecting: Option<Site>,
    /// Bumped on every connect/disconnect so late results of older attempts are dropped.
    pub session: u64,
    /// The current site is being re-opened after its connection dropped.
    pub reconnecting: bool,
    /// A failed listing already triggered one automatic reconnect (avoids loops).
    pub auto_reconnected: bool,
    pub focused: Side,
}

impl Session {
    pub fn new(id: TabId, local_path: String) -> Self {
        let mut local = Pane::new(Side::Local);
        local.conn = Some(Arc::new(LocalFs::default()));
        local.path = local_path;
        Self {
            id,
            local,
            remote: Pane::new(Side::Remote),
            remote_site: None,
            connecting: None,
            session: 0,
            reconnecting: false,
            auto_reconnected: false,
            focused: Side::Local,
        }
    }

    pub fn pane(&mut self, side: Side) -> &mut Pane {
        match side {
            Side::Local => &mut self.local,
            Side::Remote => &mut self.remote,
        }
    }

    /// Neither connected nor connecting: a new connection can take this tab over.
    pub fn is_idle(&self) -> bool {
        self.remote_site.is_none() && self.connecting.is_none()
    }

    /// The site shown in (or being opened by) this tab.
    pub fn site(&self) -> Option<&Site> {
        self.remote_site.as_ref().or(self.connecting.as_ref())
    }

    pub fn label(&self) -> String {
        match self.site() {
            Some(site) => site.display_name(),
            None => t!("tabs.new_tab").to_string(),
        }
    }
}
