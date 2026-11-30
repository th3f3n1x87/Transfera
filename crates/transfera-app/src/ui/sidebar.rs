//! Left sidebar: brand, saved sites (grouped) and quick settings.
//!
//! Below [`COMPACT_BELOW`] window width it collapses into an icon rail showing only avatars.

use egui::{Align, Layout, RichText, Sense, Stroke, Ui, vec2};
use egui_phosphor::regular as icons;
use rust_i18n::t;
use transfera_core::Site;
use uuid::Uuid;

use crate::settings::ThemeMode;
use crate::theme::{self, Palette};

/// Full sidebar width.
pub const WIDTH: f32 = 248.0;
/// Width of the compact icon rail.
pub const COMPACT_WIDTH: f32 = 64.0;
/// Window width under which the sidebar becomes a rail.
pub const COMPACT_BELOW: f32 = 1020.0;

pub enum SidebarAction {
    /// Open the "new version available" dialog.
    ShowUpdate,
    Connect(Site),
    /// Opens a second session to the site even when it is already open.
    ConnectNewTab(Site),
    NewSite,
    /// New site pre-filled with this group.
    NewSiteIn(String),
    Edit(Site),
    Duplicate(Site),
    Delete(Site),
    NewGroup,
    RenameGroup(String),
    DeleteGroup(String),
    ToggleGroup(String),
    /// Moves a site into a group (empty = no group).
    MoveToGroup(Uuid, String),
    Import,
    Export,
    CycleTheme,
    SetLanguage(&'static str),
    OpenSettings,
}

/// Drag payload of a site row.
#[derive(Clone, Copy)]
struct SiteDrag(Uuid);

/// Everything the sidebar shows, borrowed from the app.
pub struct SidebarState<'a> {
    pub sites: &'a [Site],
    pub groups: &'a [String],
    pub collapsed: &'a [String],
    /// Sites with an open session in some tab.
    pub connected: &'a [Uuid],
    pub theme_mode: ThemeMode,
    pub language: &'a str,
    /// A newer release is available (its version).
    pub update: Option<String>,
}

#[derive(Default)]
pub struct Sidebar {
    pub search: String,
}

impl Sidebar {
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        p: &Palette,
        state: SidebarState<'_>,
        compact: bool,
    ) -> Vec<SidebarAction> {
        let mut actions = Vec::new();
        if compact {
            self.rail(ui, p, &state, &mut actions);
        } else {
            self.full(ui, p, &state, &mut actions);
        }
        actions
    }

    fn full(
        &mut self,
        ui: &mut Ui,
        p: &Palette,
        state: &SidebarState<'_>,
        actions: &mut Vec<SidebarAction>,
    ) {
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            theme::logo(ui, p, 34.0);
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(RichText::new("Transfera").font(theme::semibold(18.0)));
                ui.label(
                    RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                        .size(11.0)
                        .color(p.text_faint),
                );
            });
        });
        if let Some(version) = &state.update {
            ui.add_space(10.0);
            let (rect, resp) =
                ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
            let fill = if resp.hovered() {
                Palette::tint(p.success, 46)
            } else {
                Palette::tint(p.success, 28)
            };
            ui.painter().rect_filled(rect, 9.0, fill);
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                format!(
                    "{}  {}",
                    icons::ARROW_CIRCLE_UP,
                    t!("update.sidebar", version = version)
                ),
                theme::semibold(12.0),
                p.success,
            );
            if resp
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                actions.push(SidebarAction::ShowUpdate);
            }
        }
        ui.add_space(18.0);

        // New site button (full width, subtle).
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
        let fill = if resp.hovered() {
            Palette::tint(p.accent, 40)
        } else {
            p.accent_soft
        };
        ui.painter().rect_filled(rect, 10.0, fill);
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            format!("{}  {}", icons::PLUS, t!("action.new_site")),
            theme::semibold(13.0),
            p.accent,
        );
        if resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            actions.push(SidebarAction::NewSite);
        }
        ui.add_space(14.0);

        if state.sites.len() > 4 {
            egui::Frame::new()
                .fill(p.surface_alt)
                .stroke(Stroke::new(1.0, p.border))
                .corner_radius(8.0)
                .inner_margin(egui::Margin::symmetric(8, 4))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(icons::MAGNIFYING_GLASS).color(p.text_faint));
                        ui.add(
                            egui::TextEdit::singleline(&mut self.search)
                                .frame(egui::Frame::NONE)
                                .hint_text(t!("sidebar.search"))
                                .desired_width(f32::INFINITY),
                        );
                    });
                });
            ui.add_space(10.0);
        }

        self.section_header(ui, p, actions);
        ui.add_space(4.0);

        let bottom_h = 54.0;
        let list_h = (ui.available_height() - bottom_h).max(40.0);
        egui::ScrollArea::vertical()
            .max_height(list_h)
            .auto_shrink([false, false])
            .show(ui, |ui| self.site_list(ui, p, state, actions));

        bottom_bar(ui, p, state, actions);
    }

    /// "SITES" label with the overflow menu; also a drop target that ungroups a site.
    fn section_header(&self, ui: &mut Ui, p: &Palette, actions: &mut Vec<SidebarAction>) {
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
        if resp.dnd_hover_payload::<SiteDrag>().is_some() {
            ui.painter()
                .rect_filled(rect, 6.0, Palette::tint(p.accent, 30));
        }
        if let Some(drop) = resp.dnd_release_payload::<SiteDrag>() {
            actions.push(SidebarAction::MoveToGroup(drop.0, String::new()));
        }
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        theme::section_label(&mut child, p, &t!("sidebar.sites"));
        child.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let more = theme::icon_button(ui, p, icons::DOTS_THREE, &t!("sidebar.more"), true);
            egui::Popup::menu(&more).show(|ui| {
                ui.set_min_width(190.0);
                if ui
                    .button(format!(
                        "{}  {}",
                        icons::FOLDER_PLUS,
                        t!("sidebar.new_group")
                    ))
                    .clicked()
                {
                    actions.push(SidebarAction::NewGroup);
                }
                ui.separator();
                if ui
                    .button(format!(
                        "{}  {}",
                        icons::DOWNLOAD_SIMPLE,
                        t!("sidebar.import")
                    ))
                    .clicked()
                {
                    actions.push(SidebarAction::Import);
                }
                if ui
                    .button(format!("{}  {}", icons::EXPORT, t!("sidebar.export")))
                    .clicked()
                {
                    actions.push(SidebarAction::Export);
                }
            });
        });
    }

    fn site_list(
        &self,
        ui: &mut Ui,
        p: &Palette,
        state: &SidebarState<'_>,
        actions: &mut Vec<SidebarAction>,
    ) {
        let needle = self.search.to_lowercase();
        let searching = !needle.is_empty();
        let filtered: Vec<&Site> = state
            .sites
            .iter()
            .filter(|s| {
                !searching
                    || s.display_name().to_lowercase().contains(&needle)
                    || s.host.to_lowercase().contains(&needle)
                    || s.group.to_lowercase().contains(&needle)
            })
            .collect();
        if filtered.is_empty() && (searching || state.groups.is_empty()) {
            ui.add_space(8.0);
            ui.label(
                RichText::new(if state.sites.is_empty() {
                    t!("sidebar.no_sites")
                } else {
                    t!("sidebar.no_match")
                })
                .size(12.0)
                .color(p.text_faint),
            );
        }

        // Ungrouped sites first, then every group (empty ones too, unless searching).
        for site in filtered.iter().filter(|s| s.group.trim().is_empty()) {
            site_row(ui, p, site, state, 0.0, actions);
        }
        for group in state.groups {
            let members: Vec<&&Site> = filtered.iter().filter(|s| s.group == *group).collect();
            if searching && members.is_empty() {
                continue;
            }
            let open = searching || !state.collapsed.contains(group);
            group_header(ui, p, group, members.len(), open, actions);
            if open {
                for site in members {
                    site_row(ui, p, site, state, 12.0, actions);
                }
            }
        }
    }

    /// Compact icon rail.
    fn rail(
        &mut self,
        ui: &mut Ui,
        p: &Palette,
        state: &SidebarState<'_>,
        actions: &mut Vec<SidebarAction>,
    ) {
        ui.add_space(16.0);
        ui.vertical_centered(|ui| {
            theme::logo(ui, p, 34.0);
            ui.add_space(14.0);
            if theme::icon_button(ui, p, icons::PLUS, &t!("action.new_site"), true).clicked() {
                actions.push(SidebarAction::NewSite);
            }
            ui.add_space(8.0);
        });
        let bottom_h = 96.0;
        let list_h = (ui.available_height() - bottom_h).max(40.0);
        egui::ScrollArea::vertical()
            .max_height(list_h)
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    let mut ordered: Vec<&Site> = state.sites.iter().collect();
                    ordered
                        .sort_by_key(|s| (s.group.to_lowercase(), s.display_name().to_lowercase()));
                    for site in ordered {
                        let connected = state.connected.contains(&site.id);
                        let resp = rail_avatar(ui, p, site, connected);
                        let resp = resp.on_hover_text(format!(
                            "{}\n{} · {}",
                            site.display_name(),
                            site.protocol.label(),
                            site.host
                        ));
                        if resp.clicked() {
                            actions.push(SidebarAction::Connect(site.clone()));
                        }
                        site_menu(&resp, site, state.groups, actions);
                    }
                });
            });
        ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
            ui.add_space(12.0);
            if theme::icon_button(ui, p, icons::GEAR, &t!("settings.title"), true).clicked() {
                actions.push(SidebarAction::OpenSettings);
            }
            let (icon, tip) = theme_icon(state.theme_mode);
            if theme::icon_button(ui, p, icon, &tip, true).clicked() {
                actions.push(SidebarAction::CycleTheme);
            }
        });
    }
}

fn theme_icon(mode: ThemeMode) -> (&'static str, String) {
    match mode {
        ThemeMode::System => (icons::CIRCLE_HALF, t!("sidebar.theme_system").to_string()),
        ThemeMode::Light => (icons::SUN, t!("sidebar.theme_light").to_string()),
        ThemeMode::Dark => (icons::MOON, t!("sidebar.theme_dark").to_string()),
    }
}

fn bottom_bar(
    ui: &mut Ui,
    p: &Palette,
    state: &SidebarState<'_>,
    actions: &mut Vec<SidebarAction>,
) {
    ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            let (icon, tip) = theme_icon(state.theme_mode);
            if theme::icon_button(ui, p, icon, &tip, true).clicked() {
                actions.push(SidebarAction::CycleTheme);
            }
            if theme::icon_button(ui, p, icons::GEAR, &t!("settings.title"), true).clicked() {
                actions.push(SidebarAction::OpenSettings);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                // IT / EN segmented switch.
                for (code, label) in [("it", "IT"), ("en", "EN")] {
                    let active = state.language == code;
                    let text = RichText::new(label)
                        .font(theme::semibold(11.5))
                        .color(if active { p.on_accent } else { p.text_muted });
                    let btn = egui::Button::new(text)
                        .fill(if active { p.accent } else { p.surface_alt })
                        .stroke(Stroke::NONE)
                        .corner_radius(6.0)
                        .min_size(vec2(30.0, 24.0));
                    if ui
                        .add(btn)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        actions.push(SidebarAction::SetLanguage(code));
                    }
                }
                ui.label(RichText::new(icons::TRANSLATE).color(p.text_faint));
            });
        });
    });
}

fn group_header(
    ui: &mut Ui,
    p: &Palette,
    group: &str,
    count: usize,
    open: bool,
    actions: &mut Vec<SidebarAction>,
) {
    ui.add_space(4.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    let dropping = resp.dnd_hover_payload::<SiteDrag>().is_some();
    if dropping {
        ui.painter().rect(
            rect,
            8.0,
            Palette::tint(p.accent, 30),
            Stroke::new(1.5, p.accent),
            egui::StrokeKind::Inside,
        );
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, 8.0, p.surface_alt);
    }
    if let Some(drop) = resp.dnd_release_payload::<SiteDrag>() {
        actions.push(SidebarAction::MoveToGroup(drop.0, group.to_owned()));
    }
    let painter = ui.painter();
    let caret = if open {
        icons::CARET_DOWN
    } else {
        icons::CARET_RIGHT
    };
    let mut x = rect.left() + 8.0;
    painter.text(
        egui::pos2(x, rect.center().y),
        egui::Align2::LEFT_CENTER,
        caret,
        egui::FontId::proportional(11.0),
        p.text_faint,
    );
    x += 16.0;
    let folder = if open {
        icons::FOLDER_OPEN
    } else {
        icons::FOLDER_SIMPLE
    };
    painter.text(
        egui::pos2(x, rect.center().y),
        egui::Align2::LEFT_CENTER,
        folder,
        egui::FontId::proportional(15.0),
        p.folder,
    );
    x += 22.0;
    // Count pill on the right, name truncated in between.
    let count_text = count.to_string();
    let pill_w = 10.0 + 7.0 * count_text.len() as f32;
    let pill = egui::Rect::from_center_size(
        egui::pos2(rect.right() - 8.0 - pill_w / 2.0, rect.center().y),
        vec2(pill_w + 6.0, 18.0),
    );
    painter.rect_filled(pill, 9.0, p.surface_alt);
    painter.text(
        pill.center(),
        egui::Align2::CENTER_CENTER,
        count_text,
        theme::semibold(10.5),
        p.text_muted,
    );
    let name_w = (pill.left() - 6.0 - x).max(10.0);
    let galley = painter.layout(
        group.to_owned(),
        theme::semibold(12.5),
        p.text_muted,
        f32::INFINITY,
    );
    let name_rect = egui::Rect::from_min_size(
        egui::pos2(x, rect.center().y - galley.size().y / 2.0),
        vec2(name_w, galley.size().y),
    );
    painter
        .with_clip_rect(name_rect)
        .galley(name_rect.min, galley, p.text_muted);

    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.clicked() {
        actions.push(SidebarAction::ToggleGroup(group.to_owned()));
    }
    resp.context_menu(|ui| {
        ui.set_min_width(190.0);
        if ui
            .button(format!("{}  {}", icons::PLUS, t!("sidebar.new_site_here")))
            .clicked()
        {
            actions.push(SidebarAction::NewSiteIn(group.to_owned()));
            ui.close();
        }
        if ui
            .button(format!(
                "{}  {}",
                icons::PENCIL_SIMPLE,
                t!("sidebar.rename_group")
            ))
            .clicked()
        {
            actions.push(SidebarAction::RenameGroup(group.to_owned()));
            ui.close();
        }
        ui.separator();
        let del = egui::Button::new(
            RichText::new(format!("{}  {}", icons::TRASH, t!("sidebar.delete_group")))
                .color(ui.visuals().error_fg_color),
        );
        if ui.add(del).clicked() {
            actions.push(SidebarAction::DeleteGroup(group.to_owned()));
            ui.close();
        }
    });
}

fn site_row(
    ui: &mut Ui,
    p: &Palette,
    site: &Site,
    state: &SidebarState<'_>,
    indent: f32,
    actions: &mut Vec<SidebarAction>,
) {
    let connected = state.connected.contains(&site.id);
    let height = 46.0;
    let (full, resp) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
    let rect = full.with_min_x(full.left() + indent);
    if connected {
        ui.painter().rect_filled(rect, 10.0, p.accent_soft);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, 10.0, p.surface_alt);
    }
    resp.dnd_set_drag_payload(SiteDrag(site.id));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(vec2(8.0, 6.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    let name = site.display_name();
    theme::avatar(&mut child, &name, theme::avatar_color(site.color), 32.0);
    child.add_space(4.0);
    child.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        ui.add(egui::Label::new(RichText::new(&name).font(theme::semibold(13.0))).truncate());
        let host = if site.host.is_empty() {
            &site.bucket
        } else {
            &site.host
        };
        ui.add(
            egui::Label::new(
                RichText::new(format!("{} · {}", site.protocol.label(), host))
                    .size(11.0)
                    .color(p.text_faint),
            )
            .truncate(),
        );
    });
    if connected {
        let dot = egui::pos2(rect.right() - 14.0, rect.center().y);
        ui.painter().circle_filled(dot, 4.0, p.success);
        ui.painter()
            .circle_stroke(dot, 7.0, Stroke::new(2.0, Palette::tint(p.success, 60)));
    }
    // Floating label while dragging the site towards a group.
    if resp.dragged()
        && let Some(pos) = ui.ctx().pointer_interact_pos()
    {
        egui::Area::new(egui::Id::new("site-drag-label"))
            .order(egui::Order::Tooltip)
            .fixed_pos(pos + vec2(14.0, 10.0))
            .interactable(false)
            .show(ui.ctx(), |ui| {
                egui::Frame::new()
                    .fill(p.accent)
                    .corner_radius(8.0)
                    .inner_margin(egui::Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(format!("{}  {name}", icons::HARD_DRIVES))
                                .color(p.on_accent)
                                .font(theme::semibold(12.0)),
                        );
                    });
            });
    }
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.clicked() {
        actions.push(SidebarAction::Connect(site.clone()));
    }
    site_menu(&resp, site, state.groups, actions);
}

/// Avatar button of the compact rail.
fn rail_avatar(ui: &mut Ui, p: &Palette, site: &Site, connected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::click());
    if connected {
        ui.painter().rect_filled(rect, 12.0, p.accent_soft);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, 12.0, p.surface_alt);
    }
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink(6.0))
            .layout(Layout::left_to_right(Align::Center)),
    );
    theme::avatar(
        &mut child,
        &site.display_name(),
        theme::avatar_color(site.color),
        32.0,
    );
    if connected {
        let dot = egui::pos2(rect.right() - 6.0, rect.top() + 6.0);
        ui.painter().circle_filled(dot, 4.0, p.success);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn site_menu(
    resp: &egui::Response,
    site: &Site,
    groups: &[String],
    actions: &mut Vec<SidebarAction>,
) {
    resp.context_menu(|ui| {
        ui.set_min_width(180.0);
        if ui
            .button(format!(
                "{}  {}",
                icons::PLUGS_CONNECTED,
                t!("action.connect")
            ))
            .clicked()
        {
            actions.push(SidebarAction::Connect(site.clone()));
            ui.close();
        }
        if ui
            .button(format!(
                "{}  {}",
                icons::PLUS_SQUARE,
                t!("sidebar.open_new_tab")
            ))
            .clicked()
        {
            actions.push(SidebarAction::ConnectNewTab(site.clone()));
            ui.close();
        }
        if ui
            .button(format!("{}  {}", icons::PENCIL_SIMPLE, t!("action.edit")))
            .clicked()
        {
            actions.push(SidebarAction::Edit(site.clone()));
            ui.close();
        }
        if ui
            .button(format!("{}  {}", icons::COPY, t!("action.duplicate")))
            .clicked()
        {
            actions.push(SidebarAction::Duplicate(site.clone()));
            ui.close();
        }
        ui.menu_button(
            format!("{}  {}", icons::FOLDER_SIMPLE, t!("sidebar.move_to")),
            |ui| {
                ui.set_min_width(160.0);
                if ui
                    .add_enabled(
                        !site.group.is_empty(),
                        egui::Button::new(t!("sidebar.no_group")),
                    )
                    .clicked()
                {
                    actions.push(SidebarAction::MoveToGroup(site.id, String::new()));
                    ui.close();
                }
                if !groups.is_empty() {
                    ui.separator();
                }
                for g in groups {
                    if ui
                        .add_enabled(site.group != *g, egui::Button::new(g.as_str()))
                        .clicked()
                    {
                        actions.push(SidebarAction::MoveToGroup(site.id, g.clone()));
                        ui.close();
                    }
                }
                ui.separator();
                if ui
                    .button(format!(
                        "{}  {}",
                        icons::FOLDER_PLUS,
                        t!("sidebar.new_group")
                    ))
                    .clicked()
                {
                    actions.push(SidebarAction::NewGroup);
                    ui.close();
                }
            },
        );
        ui.separator();
        let del = egui::Button::new(
            RichText::new(format!("{}  {}", icons::TRASH, t!("action.delete")))
                .color(ui.visuals().error_fg_color),
        );
        if ui.add(del).clicked() {
            actions.push(SidebarAction::Delete(site.clone()));
            ui.close();
        }
    });
}
