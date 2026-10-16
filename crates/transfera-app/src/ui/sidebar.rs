//! Left sidebar: brand, saved sites and quick settings.

use egui::{Align, Layout, RichText, Sense, Stroke, Ui, vec2};
use egui_phosphor::regular as icons;
use rust_i18n::t;
use transfera_core::Site;
use uuid::Uuid;

use crate::settings::ThemeMode;
use crate::theme::{self, Palette};

pub enum SidebarAction {
    Connect(Site),
    NewSite,
    Edit(Site),
    Duplicate(Site),
    Delete(Site),
    CycleTheme,
    SetLanguage(&'static str),
    OpenSettings,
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
        sites: &[Site],
        connected: Option<Uuid>,
        theme_mode: ThemeMode,
        language: &str,
    ) -> Vec<SidebarAction> {
        let mut actions = Vec::new();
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

        if sites.len() > 4 {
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

        theme::section_label(ui, p, &t!("sidebar.sites"));
        ui.add_space(4.0);

        let bottom_h = 54.0;
        let list_h = (ui.available_height() - bottom_h).max(40.0);
        egui::ScrollArea::vertical()
            .max_height(list_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let needle = self.search.to_lowercase();
                let filtered: Vec<&Site> = sites
                    .iter()
                    .filter(|s| {
                        needle.is_empty()
                            || s.display_name().to_lowercase().contains(&needle)
                            || s.host.to_lowercase().contains(&needle)
                    })
                    .collect();
                if filtered.is_empty() {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(if sites.is_empty() {
                            t!("sidebar.no_sites")
                        } else {
                            t!("sidebar.no_match")
                        })
                        .size(12.0)
                        .color(p.text_faint),
                    );
                }
                let mut groups: Vec<&str> = filtered.iter().map(|s| s.group.as_str()).collect();
                groups.sort_unstable();
                groups.dedup();
                for group in groups {
                    if !group.is_empty() {
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!("{}  {group}", icons::FOLDER_SIMPLE))
                                .size(11.5)
                                .color(p.text_muted),
                        );
                    }
                    for site in filtered.iter().filter(|s| s.group == group) {
                        site_row(ui, p, site, connected == Some(site.id), &mut actions);
                    }
                }
            });

        // Bottom bar.
        ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                let (icon, tip) = match theme_mode {
                    ThemeMode::System => (icons::CIRCLE_HALF, t!("sidebar.theme_system")),
                    ThemeMode::Light => (icons::SUN, t!("sidebar.theme_light")),
                    ThemeMode::Dark => (icons::MOON, t!("sidebar.theme_dark")),
                };
                if theme::icon_button(ui, p, icon, &tip, true).clicked() {
                    actions.push(SidebarAction::CycleTheme);
                }
                if theme::icon_button(ui, p, icons::GEAR, &t!("settings.title"), true).clicked() {
                    actions.push(SidebarAction::OpenSettings);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    // IT / EN segmented switch.
                    for (code, label) in [("it", "IT"), ("en", "EN")] {
                        let active = language == code;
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
        actions
    }
}

fn site_row(
    ui: &mut Ui,
    p: &Palette,
    site: &Site,
    connected: bool,
    actions: &mut Vec<SidebarAction>,
) {
    let height = 46.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    if connected {
        ui.painter().rect_filled(rect, 10.0, p.accent_soft);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, 10.0, p.surface_alt);
    }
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
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.double_clicked() || resp.clicked() {
        actions.push(SidebarAction::Connect(site.clone()));
    }
    resp.context_menu(|ui| {
        ui.set_min_width(170.0);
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
