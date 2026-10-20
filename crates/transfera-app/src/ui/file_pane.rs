//! One file browser pane (local or remote).

use std::collections::BTreeSet;
use std::path::PathBuf;

use egui::{Align, Color32, CursorIcon, FontId, Key, Layout, RichText, Sense, Stroke, Ui, vec2};
use egui_extras::{Column, TableBuilder};
use egui_phosphor::regular as icons;
use rust_i18n::t;
use transfera_core::backends::Connection;
use transfera_core::{Entry, EntryKind, Protocol};

use crate::bridge::Side;
use crate::format;
use crate::theme::{self, Palette};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    Name,
    Size,
    Modified,
}

/// Payload carried while dragging rows between panes.
#[derive(Clone)]
pub struct DragRows {
    pub from: Side,
    pub entries: Vec<Entry>,
}

/// What the user asked the pane to do; executed by the app.
pub enum PaneAction {
    Navigate(String),
    Refresh,
    /// Send entries to the other pane (upload or download).
    Transfer(Vec<Entry>),
    NewFolder,
    Rename(Entry),
    Delete(Vec<Entry>),
    /// Entries dropped onto this pane from the other one.
    Dropped(DragRows),
    /// Files dropped from the operating system onto this pane.
    OsFiles(Vec<PathBuf>),
    Connect,
    CopyPath(String),
}

pub struct Pane {
    pub side: Side,
    pub conn: Option<Connection>,
    pub title: String,
    pub protocol: Option<Protocol>,
    pub path: String,
    pub entries: Vec<Entry>,
    pub selected: BTreeSet<String>,
    anchor: Option<usize>,
    pub filter: String,
    pub sort: (SortKey, bool),
    pub loading: bool,
    pub error: Option<String>,
    pub token: u64,
    path_edit: Option<String>,
    path_edit_focus: bool,
    back: Vec<String>,
    forward: Vec<String>,
    /// Remote pane: a connection attempt is running.
    pub connecting: bool,
    /// Narrow pane: the filter field is shown on its own row.
    search_open: bool,
    /// Focus the filter field on the next frame.
    search_focus: bool,
}

/// Pane width under which the header compacts (filter behind an icon).
const NARROW: f32 = 470.0;

impl Pane {
    pub fn new(side: Side) -> Self {
        Self {
            side,
            conn: None,
            title: String::new(),
            protocol: None,
            path: String::new(),
            entries: Vec::new(),
            selected: BTreeSet::new(),
            anchor: None,
            filter: String::new(),
            sort: (SortKey::Name, true),
            loading: false,
            error: None,
            token: 0,
            path_edit: None,
            path_edit_focus: false,
            back: Vec::new(),
            forward: Vec::new(),
            connecting: false,
            search_open: false,
            search_focus: false,
        }
    }

    pub fn is_connected(&self) -> bool {
        self.conn.is_some()
    }

    /// Resets the pane after a disconnect.
    pub fn clear(&mut self) {
        let side = self.side;
        *self = Self::new(side);
    }

    /// Records navigation history; call before listing a new folder.
    pub fn push_history(&mut self, new_path: &str) {
        if !self.path.is_empty() && self.path != new_path {
            self.back.push(self.path.clone());
            self.forward.clear();
        }
    }

    pub fn selected_entries(&self) -> Vec<Entry> {
        self.entries
            .iter()
            .filter(|e| self.selected.contains(&e.path))
            .cloned()
            .collect()
    }

    /// Entries after hidden-file filtering, search filter and sorting.
    pub fn visible(&self, show_hidden: bool) -> Vec<Entry> {
        let needle = self.filter.to_lowercase();
        let mut v: Vec<Entry> = self
            .entries
            .iter()
            .filter(|e| show_hidden || !e.name.starts_with('.'))
            .filter(|e| needle.is_empty() || e.name.to_lowercase().contains(&needle))
            .cloned()
            .collect();
        let (key, asc) = self.sort;
        v.sort_by(|a, b| {
            let ord = match key {
                SortKey::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                SortKey::Size => a.size.cmp(&b.size),
                SortKey::Modified => a.modified.cmp(&b.modified),
            };
            let ord = if asc { ord } else { ord.reverse() };
            // Folders always first.
            b.is_dir().cmp(&a.is_dir()).then(ord)
        });
        v
    }

    fn parent_path(&self) -> Option<String> {
        self.conn.as_ref()?.parent(&self.path)
    }

    /// Renders the pane and returns the actions requested this frame.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        p: &Palette,
        other_connected: bool,
        show_hidden: bool,
        focused: bool,
    ) -> Vec<PaneAction> {
        let mut actions = Vec::new();
        let card = theme::card(p).stroke(Stroke::new(
            1.0,
            if focused { p.border_strong } else { p.border },
        ));
        let inner = card.show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            ui.set_max_width(ui.available_width());
            self.header(ui, p, &mut actions);
            ui.add_space(2.0);
            self.breadcrumbs(ui, p, &mut actions);
            ui.add_space(4.0);
            ui.painter().hline(
                ui.max_rect().x_range(),
                ui.cursor().top(),
                Stroke::new(1.0, p.border),
            );
            let footer_h = 44.0;
            let body_h = (ui.available_height() - footer_h).max(60.0);
            let visible = self.visible(show_hidden);
            ui.allocate_ui(vec2(ui.available_width(), body_h), |ui| {
                ui.set_min_height(body_h);
                self.body(ui, p, &visible, other_connected, &mut actions);
            });
            self.footer(ui, p, &visible, other_connected, &mut actions);
        });

        let rect = inner.response.rect;
        self.handle_drops(ui, p, rect, &mut actions);
        if focused {
            self.keyboard(ui, show_hidden, other_connected, &mut actions);
        }
        actions
    }

    fn header(&mut self, ui: &mut Ui, p: &Palette, actions: &mut Vec<PaneAction>) {
        let title = if self.title.is_empty() {
            match self.side {
                Side::Local => t!("pane.local").to_string(),
                Side::Remote => t!("pane.remote").to_string(),
            }
        } else {
            self.title.clone()
        };
        // Width budget: icon, title, badge and five navigation buttons are fixed; the filter
        // field takes what is left and turns into an icon when that is too little.
        let title_natural = ui
            .painter()
            .layout_no_wrap(title.clone(), theme::semibold(14.5), p.text)
            .size()
            .x;
        let inner = ui.available_width() - 24.0;
        let fixed = 30.0 + if self.protocol.is_some() { 60.0 } else { 0.0 } + 5.0 * 38.0;
        let room = inner - fixed - title_natural - 16.0;
        let narrow = room < 110.0 || inner < NARROW;
        let search_w = (room - 50.0).clamp(60.0, 160.0);
        egui::Frame::new()
            .inner_margin(egui::Margin {
                left: 14,
                right: 10,
                top: 10,
                bottom: 4,
            })
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (icon, color) = match self.side {
                        Side::Local => (icons::DESKTOP, p.accent),
                        Side::Remote if self.is_connected() => (icons::CLOUD, p.success),
                        Side::Remote => (icons::CLOUD, p.text_faint),
                    };
                    ui.label(RichText::new(icon).size(18.0).color(color));
                    let right = 5.0 * 38.0 + if narrow { 38.0 } else { search_w + 50.0 };
                    let badge_w = if self.protocol.is_some() { 60.0 } else { 0.0 };
                    let title_w = (ui.available_width() - right - badge_w).max(24.0);
                    ui.scope(|ui| {
                        ui.set_max_width(title_w);
                        ui.add(
                            egui::Label::new(RichText::new(&title).font(theme::semibold(14.5)))
                                .truncate(),
                        )
                        .on_hover_text(&title);
                    });
                    if let Some(proto) = self.protocol {
                        theme::badge(ui, proto.label(), p.accent);
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let enabled = self.is_connected();
                        if theme::icon_button(
                            ui,
                            p,
                            icons::FOLDER_PLUS,
                            &t!("action.new_folder"),
                            enabled,
                        )
                        .clicked()
                        {
                            actions.push(PaneAction::NewFolder);
                        }
                        if theme::icon_button(
                            ui,
                            p,
                            icons::ARROWS_CLOCKWISE,
                            &t!("action.refresh"),
                            enabled,
                        )
                        .clicked()
                        {
                            actions.push(PaneAction::Refresh);
                        }
                        let up = self.parent_path();
                        if theme::icon_button(
                            ui,
                            p,
                            icons::ARROW_UP,
                            &t!("action.up"),
                            up.is_some(),
                        )
                        .clicked()
                            && let Some(up) = up
                        {
                            actions.push(PaneAction::Navigate(up));
                        }
                        if theme::icon_button(
                            ui,
                            p,
                            icons::ARROW_RIGHT,
                            &t!("action.forward"),
                            !self.forward.is_empty(),
                        )
                        .clicked()
                            && let Some(next) = self.forward.pop()
                        {
                            self.back.push(self.path.clone());
                            self.path_after_history(next, actions);
                        }
                        if theme::icon_button(
                            ui,
                            p,
                            icons::ARROW_LEFT,
                            &t!("action.back"),
                            !self.back.is_empty(),
                        )
                        .clicked()
                            && let Some(prev) = self.back.pop()
                        {
                            self.forward.push(self.path.clone());
                            self.path_after_history(prev, actions);
                        }
                        if narrow {
                            let active = self.search_open || !self.filter.is_empty();
                            let icon = if active {
                                icons::X
                            } else {
                                icons::MAGNIFYING_GLASS
                            };
                            if theme::icon_button(ui, p, icon, &t!("pane.filter"), enabled)
                                .clicked()
                            {
                                if active {
                                    self.filter.clear();
                                    self.search_open = false;
                                } else {
                                    self.search_open = true;
                                    self.search_focus = true;
                                }
                            }
                        } else {
                            ui.add_space(4.0);
                            search_box(ui, p, &mut self.filter, enabled, search_w, false);
                        }
                    });
                });
                // Narrow panes show the filter on a row of its own.
                if narrow && (self.search_open || !self.filter.is_empty()) {
                    ui.add_space(4.0);
                    let w = ui.available_width() - 8.0;
                    let focus = std::mem::take(&mut self.search_focus);
                    let enabled = self.is_connected();
                    search_box(ui, p, &mut self.filter, enabled, w - 60.0, focus);
                }
            });
    }

    /// Navigates without touching history (used by back/forward).
    fn path_after_history(&mut self, path: String, actions: &mut Vec<PaneAction>) {
        self.path = path.clone();
        actions.push(PaneAction::Refresh);
    }

    fn breadcrumbs(&mut self, ui: &mut Ui, p: &Palette, actions: &mut Vec<PaneAction>) {
        egui::Frame::new()
            .inner_margin(egui::Margin {
                left: 12,
                right: 12,
                top: 0,
                bottom: 4,
            })
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if !self.is_connected() {
                        ui.add_space(4.0);
                        ui.label(RichText::new(t!("pane.no_path")).color(p.text_faint));
                        return;
                    }
                    if let Some(edit) = &mut self.path_edit {
                        let resp = ui.add(
                            egui::TextEdit::singleline(edit)
                                .desired_width(ui.available_width() - 8.0)
                                .font(FontId::monospace(12.5)),
                        );
                        if std::mem::take(&mut self.path_edit_focus) {
                            resp.request_focus();
                        }
                        if resp.lost_focus() {
                            let target = edit.trim().to_owned();
                            let submitted = ui.input(|i| i.key_pressed(Key::Enter));
                            self.path_edit = None;
                            if submitted && !target.is_empty() {
                                actions.push(PaneAction::Navigate(target));
                            }
                        }
                        return;
                    }
                    let crumbs = crumbs_for(self.side, &self.path);
                    let count = crumbs.len();
                    let crumbs_w = (ui.available_width() - 36.0).max(40.0);
                    // Long paths scroll horizontally, always showing the deepest folder.
                    egui::ScrollArea::horizontal()
                        .id_salt(("crumbs", self.side as u8))
                        .max_width(crumbs_w)
                        .stick_to_right(true)
                        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                for (i, (label, target)) in crumbs.into_iter().enumerate() {
                                    let last = i + 1 == count;
                                    let text = RichText::new(&label).color(if last {
                                        p.text
                                    } else {
                                        p.text_muted
                                    });
                                    let text = if last {
                                        text.font(theme::semibold(12.5))
                                    } else {
                                        text.size(12.5)
                                    };
                                    let resp = ui.add(
                                        egui::Button::new(text)
                                            .frame(false)
                                            .min_size(vec2(0.0, 24.0)),
                                    );
                                    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                        actions.push(PaneAction::Navigate(target));
                                    }
                                    if !last {
                                        ui.label(
                                            RichText::new(icons::CARET_RIGHT)
                                                .size(11.0)
                                                .color(p.text_faint),
                                        );
                                    }
                                }
                            });
                        });
                    // Click on the empty space (or the pencil) to type a path.
                    let rest = ui.available_rect_before_wrap();
                    let edit_w = 30.0;
                    let filler = egui::Rect::from_min_max(
                        rest.min,
                        egui::pos2((rest.max.x - edit_w).max(rest.min.x), rest.max.y),
                    );
                    let resp = ui.allocate_rect(filler, Sense::click());
                    let clicked_space = resp.on_hover_cursor(CursorIcon::Text).clicked();
                    let clicked_icon = theme::icon_button(
                        ui,
                        p,
                        icons::PENCIL_SIMPLE,
                        &t!("pane.edit_path"),
                        true,
                    )
                    .clicked();
                    if clicked_space || clicked_icon {
                        self.path_edit = Some(self.path.clone());
                        self.path_edit_focus = true;
                    }
                });
            });
    }

    fn body(
        &mut self,
        ui: &mut Ui,
        p: &Palette,
        visible: &[Entry],
        other_connected: bool,
        actions: &mut Vec<PaneAction>,
    ) {
        if !self.is_connected() {
            if self.side == Side::Remote {
                empty_state(
                    ui,
                    p,
                    icons::PLUGS,
                    &t!("pane.not_connected"),
                    &t!("pane.not_connected_hint"),
                    |ui| {
                        ui.add_space(10.0);
                        let label = format!("{}  {}", icons::PLUS, t!("action.new_site"));
                        if theme::primary_button(ui, p, label, true).clicked() {
                            actions.push(PaneAction::Connect);
                        }
                    },
                    self.connecting,
                );
            }
            return;
        }
        if let Some(err) = self.error.clone() {
            empty_state(
                ui,
                p,
                icons::WARNING_CIRCLE,
                &t!("pane.error"),
                &err,
                |ui| {
                    ui.add_space(10.0);
                    if theme::secondary_button(ui, p, t!("action.retry")).clicked() {
                        actions.push(PaneAction::Refresh);
                    }
                },
                false,
            );
            return;
        }
        if self.loading && self.entries.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.add(egui::Spinner::new().size(26.0).color(p.accent));
            });
            return;
        }
        if visible.is_empty() {
            let (title, hint) = if self.filter.is_empty() {
                (t!("pane.empty"), t!("pane.empty_hint"))
            } else {
                (t!("pane.no_match"), t!("pane.no_match_hint"))
            };
            empty_state(ui, p, icons::FOLDER_SIMPLE, &title, &hint, |_| {}, false);
            return;
        }

        let width = ui.available_width();
        let show_modified = width >= 420.0;
        let show_perms = width >= 680.0
            && self.side == Side::Remote
            && visible.iter().any(|e| e.permissions.is_some());
        let row_h = 30.0;
        let mut header_clicked: Option<SortKey> = None;
        // The name column is not resizable: it always takes what the other columns leave, so
        // the table never grows wider than the pane (egui keeps resized widths otherwise).
        let mut table = TableBuilder::new(ui)
            .id_salt(("pane-table", self.side as u8))
            .striped(false)
            .resizable(true)
            .sense(Sense::click_and_drag())
            .cell_layout(Layout::left_to_right(Align::Center))
            .column(
                Column::remainder()
                    .at_least(110.0)
                    .clip(true)
                    .resizable(false),
            )
            .column(Column::initial(84.0).range(60.0..=160.0));
        if show_modified {
            table = table.column(Column::initial(128.0).range(80.0..=220.0));
        }
        if show_perms {
            table = table.column(Column::initial(88.0).range(60.0..=140.0));
        }
        let sort = self.sort;
        table
            .header(26.0, |mut header| {
                let mut col = |ui: &mut Ui, key: Option<SortKey>, label: String| {
                    ui.add_space(6.0);
                    let active = key.is_some_and(|k| k == sort.0);
                    let arrow = if active {
                        if sort.1 {
                            icons::CARET_UP
                        } else {
                            icons::CARET_DOWN
                        }
                    } else {
                        ""
                    };
                    let text = RichText::new(format!("{label} {arrow}"))
                        .font(theme::semibold(11.5))
                        .color(if active { p.text } else { p.text_muted });
                    let resp = ui.add(egui::Label::new(text).sense(Sense::click()));
                    if let Some(k) = key
                        && resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
                    {
                        header_clicked = Some(k);
                    }
                };
                header.col(|ui| col(ui, Some(SortKey::Name), t!("col.name").to_string()));
                header.col(|ui| col(ui, Some(SortKey::Size), t!("col.size").to_string()));
                if show_modified {
                    header
                        .col(|ui| col(ui, Some(SortKey::Modified), t!("col.modified").to_string()));
                }
                if show_perms {
                    header.col(|ui| col(ui, None, t!("col.permissions").to_string()));
                }
            })
            .body(|body| {
                body.rows(row_h, visible.len(), |mut row| {
                    let idx = row.index();
                    let entry = &visible[idx];
                    let selected = self.selected.contains(&entry.path);
                    row.set_selected(selected);
                    row.col(|ui| {
                        ui.add_space(8.0);
                        let (icon, color) = file_icon(entry, p);
                        ui.label(RichText::new(icon).size(17.0).color(color));
                        ui.add_space(2.0);
                        ui.add(
                            egui::Label::new(RichText::new(&entry.name).color(p.text))
                                .truncate()
                                .selectable(false),
                        );
                    });
                    row.col(|ui| {
                        ui.add_space(6.0);
                        let s = if entry.is_dir() {
                            "—".to_string()
                        } else {
                            format::size(entry.size)
                        };
                        ui.label(RichText::new(s).color(p.text_muted).size(12.5));
                    });
                    if show_modified {
                        row.col(|ui| {
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(format::date(entry.modified))
                                    .color(p.text_muted)
                                    .size(12.5),
                            );
                        });
                    }
                    if show_perms {
                        row.col(|ui| {
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(entry.permissions_string())
                                    .font(FontId::monospace(11.5))
                                    .color(p.text_faint),
                            );
                        });
                    }
                    let resp = row.response();
                    self.row_interaction(&resp, idx, visible, other_connected, actions);
                });
            });

        if let Some(k) = header_clicked {
            self.sort = if self.sort.0 == k {
                (k, !self.sort.1)
            } else {
                (k, true)
            };
        }
    }

    fn row_interaction(
        &mut self,
        resp: &egui::Response,
        idx: usize,
        visible: &[Entry],
        other_connected: bool,
        actions: &mut Vec<PaneAction>,
    ) {
        let entry = &visible[idx];
        let modifiers = resp.ctx.input(|i| i.modifiers);
        if resp.clicked() {
            if modifiers.shift
                && let Some(anchor) = self.anchor
            {
                let (a, b) = if anchor <= idx {
                    (anchor, idx)
                } else {
                    (idx, anchor)
                };
                if !modifiers.command {
                    self.selected.clear();
                }
                for e in &visible[a..=b] {
                    self.selected.insert(e.path.clone());
                }
            } else if modifiers.command {
                if !self.selected.remove(&entry.path) {
                    self.selected.insert(entry.path.clone());
                }
                self.anchor = Some(idx);
            } else {
                self.selected.clear();
                self.selected.insert(entry.path.clone());
                self.anchor = Some(idx);
            }
        }
        if resp.secondary_clicked() && !self.selected.contains(&entry.path) {
            self.selected.clear();
            self.selected.insert(entry.path.clone());
            self.anchor = Some(idx);
        }
        if resp.double_clicked() {
            if entry.is_dir() {
                actions.push(PaneAction::Navigate(entry.path.clone()));
            } else if other_connected {
                actions.push(PaneAction::Transfer(vec![entry.clone()]));
            }
        }
        if resp.drag_started() {
            if !self.selected.contains(&entry.path) {
                self.selected.clear();
                self.selected.insert(entry.path.clone());
            }
            egui::DragAndDrop::set_payload(
                &resp.ctx,
                DragRows {
                    from: self.side,
                    entries: self.selected_entries(),
                },
            );
        }

        let side = self.side;
        let selection = self.selected_entries();
        resp.context_menu(|ui| {
            ui.set_min_width(190.0);
            let n = selection.len().max(1);
            if entry.is_dir()
                && ui
                    .button(format!("{}  {}", icons::FOLDER_OPEN, t!("action.open")))
                    .clicked()
            {
                actions.push(PaneAction::Navigate(entry.path.clone()));
                ui.close();
            }
            let label = match side {
                Side::Local => {
                    format!("{}  {}", icons::UPLOAD_SIMPLE, t!("action.upload_n", n = n))
                }
                Side::Remote => format!(
                    "{}  {}",
                    icons::DOWNLOAD_SIMPLE,
                    t!("action.download_n", n = n)
                ),
            };
            if ui
                .add_enabled(other_connected, egui::Button::new(label))
                .clicked()
            {
                actions.push(PaneAction::Transfer(selection.clone()));
                ui.close();
            }
            ui.separator();
            if ui
                .button(format!("{}  {}", icons::PENCIL_SIMPLE, t!("action.rename")))
                .clicked()
            {
                actions.push(PaneAction::Rename(entry.clone()));
                ui.close();
            }
            if ui
                .button(format!("{}  {}", icons::COPY, t!("action.copy_path")))
                .clicked()
            {
                actions.push(PaneAction::CopyPath(entry.path.clone()));
                ui.close();
            }
            if ui
                .button(format!(
                    "{}  {}",
                    icons::FOLDER_PLUS,
                    t!("action.new_folder")
                ))
                .clicked()
            {
                actions.push(PaneAction::NewFolder);
                ui.close();
            }
            ui.separator();
            let del = egui::Button::new(
                RichText::new(format!(
                    "{}  {}",
                    icons::TRASH,
                    t!("action.delete_n", n = n)
                ))
                .color(ui.visuals().error_fg_color),
            );
            if ui.add(del).clicked() {
                actions.push(PaneAction::Delete(selection.clone()));
                ui.close();
            }
        });
    }

    fn footer(
        &mut self,
        ui: &mut Ui,
        p: &Palette,
        visible: &[Entry],
        other_connected: bool,
        actions: &mut Vec<PaneAction>,
    ) {
        ui.painter().hline(
            ui.max_rect().x_range(),
            ui.cursor().top(),
            Stroke::new(1.0, p.border),
        );
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(12, 5))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.set_min_height(34.0);
                    if self.is_connected() {
                        let sel = self.selected_entries();
                        let text = if sel.is_empty() {
                            t!(
                                if visible.len() == 1 {
                                    "pane.items_one"
                                } else {
                                    "pane.items"
                                },
                                n = visible.len()
                            )
                            .to_string()
                        } else {
                            let bytes: u64 = sel.iter().map(|e| e.size).sum();
                            t!(
                                if sel.len() == 1 {
                                    "pane.selected_one"
                                } else {
                                    "pane.selected"
                                },
                                n = sel.len(),
                                size = format::size(bytes)
                            )
                            .to_string()
                        };
                        let button_w = 130.0;
                        ui.scope(|ui| {
                            ui.set_max_width((ui.available_width() - button_w).max(40.0));
                            ui.add(
                                egui::Label::new(
                                    RichText::new(text).size(12.0).color(p.text_muted),
                                )
                                .truncate(),
                            );
                        });
                        if self.loading {
                            ui.add(egui::Spinner::new().size(12.0).color(p.text_faint));
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let enabled = other_connected && !sel.is_empty();
                            let label = match self.side {
                                Side::Local => {
                                    format!("{}  {}", t!("action.upload"), icons::ARROW_RIGHT)
                                }
                                Side::Remote => {
                                    format!("{}  {}", icons::ARROW_LEFT, t!("action.download"))
                                }
                            };
                            if theme::primary_button(ui, p, label, enabled).clicked() {
                                actions.push(PaneAction::Transfer(sel));
                            }
                        });
                    }
                });
            });
    }

    fn handle_drops(
        &mut self,
        ui: &mut Ui,
        p: &Palette,
        rect: egui::Rect,
        actions: &mut Vec<PaneAction>,
    ) {
        let ctx = ui.ctx().clone();
        let pointer = ctx.input(|i| i.pointer.hover_pos());
        let inside = pointer.is_some_and(|pos| rect.contains(pos));

        // Rows dragged from the other pane.
        if let Some(payload) = egui::DragAndDrop::payload::<DragRows>(&ctx) {
            // Only a drag that really started outside this pane can drop here.
            let from_outside = ctx
                .input(|i| i.pointer.press_origin())
                .is_some_and(|origin| !rect.contains(origin));
            if payload.from != self.side && self.is_connected() {
                if inside && from_outside {
                    drop_highlight(ui, p, rect, &t!("pane.drop_here"));
                    if ctx.input(|i| i.pointer.any_released())
                        && let Some(rows) = egui::DragAndDrop::take_payload::<DragRows>(&ctx)
                    {
                        actions.push(PaneAction::Dropped((*rows).clone()));
                    }
                }
            } else if payload.from == self.side
                && let Some(pos) = pointer
            {
                // Floating label following the cursor.
                let text = t!(
                    if payload.entries.len() == 1 {
                        "pane.dragging_one"
                    } else {
                        "pane.dragging"
                    },
                    n = payload.entries.len()
                )
                .to_string();
                egui::Area::new(egui::Id::new("drag-label"))
                    .order(egui::Order::Tooltip)
                    .fixed_pos(pos + vec2(14.0, 10.0))
                    .interactable(false)
                    .show(&ctx, |ui| {
                        egui::Frame::new()
                            .fill(p.accent)
                            .corner_radius(8.0)
                            .inner_margin(egui::Margin::symmetric(10, 5))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(text)
                                        .color(p.on_accent)
                                        .font(theme::semibold(12.0)),
                                );
                            });
                    });
            }
        }

        // Files dragged from the OS (only meaningful for the remote pane).
        if self.side == Side::Remote && self.is_connected() {
            let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
            if hovering {
                drop_highlight(ui, p, rect, &t!("pane.drop_upload"));
            }
            let dropped: Vec<PathBuf> = ctx.input(|i| {
                i.raw
                    .dropped_files
                    .iter()
                    .map(|f| f.path().to_path_buf())
                    .filter(|p| !p.as_os_str().is_empty())
                    .collect()
            });
            if !dropped.is_empty() {
                actions.push(PaneAction::OsFiles(dropped));
            }
        }
    }

    fn keyboard(
        &mut self,
        ui: &mut Ui,
        show_hidden: bool,
        other_connected: bool,
        actions: &mut Vec<PaneAction>,
    ) {
        if !self.is_connected() || ui.ctx().egui_wants_keyboard_input() {
            return;
        }
        let (f5, del, f2, back, enter, select_all, ctrl_r) = ui.input(|i| {
            (
                i.key_pressed(Key::F5),
                i.key_pressed(Key::Delete),
                i.key_pressed(Key::F2),
                i.key_pressed(Key::Backspace),
                i.key_pressed(Key::Enter),
                i.modifiers.command && i.key_pressed(Key::A),
                i.modifiers.command && i.key_pressed(Key::R),
            )
        });
        if f5 || ctrl_r {
            actions.push(PaneAction::Refresh);
        }
        let sel = self.selected_entries();
        if del && !sel.is_empty() {
            actions.push(PaneAction::Delete(sel.clone()));
        }
        if f2 && sel.len() == 1 {
            actions.push(PaneAction::Rename(sel[0].clone()));
        }
        if back && let Some(up) = self.parent_path() {
            actions.push(PaneAction::Navigate(up));
        }
        if enter && sel.len() == 1 {
            if sel[0].is_dir() {
                actions.push(PaneAction::Navigate(sel[0].path.clone()));
            } else if other_connected {
                actions.push(PaneAction::Transfer(sel));
            }
        }
        if select_all {
            self.selected = self
                .visible(show_hidden)
                .into_iter()
                .map(|e| e.path)
                .collect();
        }
    }
}

/// Breadcrumb segments for local (OS) or remote (POSIX) paths.
fn crumbs_for(side: Side, path: &str) -> Vec<(String, String)> {
    if side == Side::Remote {
        return transfera_core::path::breadcrumbs(path);
    }
    let mut out = Vec::new();
    let mut acc = PathBuf::new();
    for comp in std::path::Path::new(path).components() {
        acc.push(comp.as_os_str());
        let label = match comp {
            std::path::Component::RootDir => {
                if out.is_empty() {
                    "/".to_string()
                } else {
                    continue;
                }
            }
            std::path::Component::Prefix(p) => {
                // Windows drive: show `C:` and include the root separator in the target.
                acc.push(std::path::MAIN_SEPARATOR_STR);
                p.as_os_str().to_string_lossy().into_owned()
            }
            other => other.as_os_str().to_string_lossy().into_owned(),
        };
        out.push((label, acc.to_string_lossy().into_owned()));
    }
    out
}

fn search_box(ui: &mut Ui, p: &Palette, text: &mut String, enabled: bool, width: f32, focus: bool) {
    let frame = egui::Frame::new()
        .fill(p.surface_alt)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(8.0)
        .inner_margin(egui::Margin::symmetric(8, 3));
    frame.show(ui, |ui| {
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(RichText::new(icons::MAGNIFYING_GLASS).color(p.text_faint));
            let resp = ui.add_enabled(
                enabled,
                egui::TextEdit::singleline(text)
                    .frame(egui::Frame::NONE)
                    .hint_text(t!("pane.filter"))
                    .desired_width(width.max(40.0)),
            );
            if focus {
                resp.request_focus();
            }
            if !text.is_empty()
                && ui
                    .add(
                        egui::Button::new(RichText::new(icons::X).color(p.text_faint)).frame(false),
                    )
                    .clicked()
            {
                text.clear();
            }
        });
    });
}

fn empty_state(
    ui: &mut Ui,
    p: &Palette,
    icon: &str,
    title: &str,
    hint: &str,
    extra: impl FnOnce(&mut Ui),
    busy: bool,
) {
    ui.vertical_centered(|ui| {
        let top = (ui.available_height() * 0.28).max(16.0);
        ui.add_space(top);
        let (rect, _) = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::hover());
        ui.painter()
            .circle_filled(rect.center(), 32.0, Palette::tint(p.accent, 24));
        if busy {
            ui.put(
                rect.shrink(16.0),
                egui::Spinner::new().size(30.0).color(p.accent),
            );
        } else {
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                icon,
                FontId::proportional(30.0),
                p.accent,
            );
        }
        ui.add_space(12.0);
        ui.label(RichText::new(title).font(theme::semibold(15.0)));
        ui.add_space(2.0);
        ui.add(egui::Label::new(RichText::new(hint).color(p.text_muted).size(12.5)).wrap());
        extra(ui);
    });
}

fn drop_highlight(ui: &Ui, p: &Palette, rect: egui::Rect, text: &str) {
    let painter = ui.ctx().layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::new(("drop", rect.min.x as i32)),
    ));
    painter.rect(
        rect.shrink(2.0),
        14.0,
        Palette::tint(p.accent, 30),
        Stroke::new(2.0, p.accent),
        egui::StrokeKind::Inside,
    );
    let galley = painter.layout_no_wrap(
        format!("{}  {}", icons::DOWNLOAD_SIMPLE, text),
        theme::semibold(15.0),
        p.on_accent,
    );
    let pill = egui::Rect::from_center_size(rect.center(), galley.size() + vec2(28.0, 16.0));
    painter.rect_filled(pill, 12.0, p.accent);
    painter.galley(pill.center() - galley.size() / 2.0, galley, p.on_accent);
}

/// Icon and tint for an entry based on its kind and extension.
pub fn file_icon(entry: &Entry, p: &Palette) -> (&'static str, Color32) {
    if entry.kind == EntryKind::Dir {
        return (icons::FOLDER_SIMPLE, p.folder);
    }
    if entry.kind == EntryKind::Symlink {
        return (icons::LINK_SIMPLE, p.text_muted);
    }
    let ext = entry
        .name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "ico" | "heic" | "tiff" => {
            (icons::FILE_IMAGE, Color32::from_rgb(0xEC, 0x5F, 0xA0))
        }
        "zip" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "7z" | "rar" | "zst" => {
            (icons::FILE_ZIP, Color32::from_rgb(0xF5, 0x7F, 0x4A))
        }
        "pdf" => (icons::FILE_PDF, Color32::from_rgb(0xE5, 0x48, 0x4D)),
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" => {
            (icons::FILE_AUDIO, Color32::from_rgb(0x9B, 0x6B, 0xFF))
        }
        "mp4" | "mkv" | "mov" | "avi" | "webm" => {
            (icons::FILE_VIDEO, Color32::from_rgb(0x9B, 0x6B, 0xFF))
        }
        "xls" | "xlsx" | "ods" | "numbers" => {
            (icons::FILE_XLS, Color32::from_rgb(0x21, 0xA3, 0x66))
        }
        "csv" | "tsv" => (icons::FILE_CSV, Color32::from_rgb(0x21, 0xA3, 0x66)),
        "doc" | "docx" | "odt" | "rtf" | "pages" => {
            (icons::FILE_DOC, Color32::from_rgb(0x3B, 0x82, 0xF6))
        }
        "ppt" | "pptx" | "odp" | "key" => (icons::FILE_PPT, Color32::from_rgb(0xF5, 0x7F, 0x4A)),
        "iso" | "img" | "dmg" | "vhd" | "vhdx" | "vmdk" | "qcow2" => {
            (icons::DISC, Color32::from_rgb(0x8A, 0x94, 0xA8))
        }
        "html" | "htm" => (icons::FILE_HTML, Color32::from_rgb(0xF5, 0x7F, 0x4A)),
        "css" | "scss" => (icons::FILE_CSS, Color32::from_rgb(0x3B, 0x82, 0xF6)),
        "js" | "mjs" | "jsx" => (icons::FILE_JS, Color32::from_rgb(0xF5, 0xC2, 0x4C)),
        "ts" | "tsx" => (icons::FILE_TS, Color32::from_rgb(0x3B, 0x82, 0xF6)),
        "py" => (icons::FILE_PY, Color32::from_rgb(0x3B, 0x82, 0xF6)),
        "rs" => (icons::FILE_RS, Color32::from_rgb(0xF5, 0x7F, 0x4A)),
        "sql" | "db" | "sqlite" => (icons::FILE_SQL, Color32::from_rgb(0x2F, 0xB8, 0xD0)),
        "go" | "c" | "h" | "cpp" | "java" | "kt" | "php" | "rb" | "sh" | "ps1" | "bat" | "json"
        | "toml" | "yaml" | "yml" | "xml" | "lua" | "swift" | "cs" => {
            (icons::FILE_CODE, Color32::from_rgb(0x2F, 0xB8, 0xD0))
        }
        "md" | "markdown" => (icons::FILE_MD, p.accent),
        "lock" | "pem" | "crt" | "p12" | "pfx" => (icons::FILE_LOCK, p.warning),
        "txt" | "log" | "ini" | "conf" | "cfg" | "env" => (icons::FILE_TXT, p.accent),
        _ => (icons::FILE, p.text_muted),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, kind: EntryKind, size: u64) -> Entry {
        Entry {
            name: name.into(),
            path: format!("/{name}"),
            kind,
            size,
            modified: None,
            permissions: None,
        }
    }

    #[test]
    fn visible_filters_sorts_and_hides_dotfiles() {
        let mut pane = Pane::new(Side::Remote);
        pane.entries = vec![
            entry("b.txt", EntryKind::File, 10),
            entry(".hidden", EntryKind::File, 1),
            entry("zeta", EntryKind::Dir, 0),
            entry("a.txt", EntryKind::File, 99),
        ];
        let names = |v: Vec<Entry>| v.into_iter().map(|e| e.name).collect::<Vec<_>>();
        assert_eq!(names(pane.visible(false)), ["zeta", "a.txt", "b.txt"]);
        assert_eq!(names(pane.visible(true)).len(), 4);

        pane.sort = (SortKey::Size, false);
        assert_eq!(names(pane.visible(false)), ["zeta", "a.txt", "b.txt"]);
        pane.sort = (SortKey::Size, true);
        assert_eq!(names(pane.visible(false)), ["zeta", "b.txt", "a.txt"]);

        pane.filter = "A.T".into();
        assert_eq!(names(pane.visible(false)), ["a.txt"]);
    }

    #[test]
    fn remote_crumbs() {
        let c = crumbs_for(Side::Remote, "/var/www");
        assert_eq!(
            c.last().unwrap(),
            &("www".to_string(), "/var/www".to_string())
        );
    }

    #[test]
    fn icons_by_extension() {
        let p = Palette::dark();
        assert_eq!(
            file_icon(&entry("x.PNG", EntryKind::File, 0), &p).0,
            icons::FILE_IMAGE
        );
        assert_eq!(
            file_icon(&entry("d", EntryKind::Dir, 0), &p).0,
            icons::FOLDER_SIMPLE
        );
        assert_eq!(
            file_icon(&entry("noext", EntryKind::File, 0), &p).0,
            icons::FILE
        );
    }
}
