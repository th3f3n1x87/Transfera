//! Strip of session tabs above the connect bar: one tab per open server.

use egui::{Color32, CursorIcon, Rect, Sense, Stroke, Ui, vec2};
use egui_phosphor::regular as icons;
use rust_i18n::t;

use crate::theme::{self, Palette};

pub enum TabAction {
    Select(usize),
    Close(usize),
    CloseOthers(usize),
    Duplicate(usize),
    New,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TabState {
    Idle,
    Connecting,
    Connected,
}

/// What one tab shows, borrowed from its session.
pub struct TabInfo {
    pub label: String,
    /// Avatar colour of the site; `None` for an empty tab.
    pub color: Option<Color32>,
    pub state: TabState,
    pub tooltip: Option<String>,
}

pub const HEIGHT: f32 = 34.0;
const MAX_WIDTH: f32 = 220.0;
const MIN_WIDTH: f32 = 72.0;
const PLUS: f32 = 30.0;

pub fn ui(ui: &mut Ui, p: &Palette, tabs: &[TabInfo], active: usize) -> Vec<TabAction> {
    let mut actions = Vec::new();
    let avail = ui.available_width();
    let gap = 4.0;
    let n = tabs.len().max(1) as f32;
    let width = ((avail - PLUS - gap * n) / n).clamp(MIN_WIDTH, MAX_WIDTH);
    let only_empty = tabs.len() == 1 && tabs[0].state == TabState::Idle;

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (i, tab) in tabs.iter().enumerate() {
            let (rect, resp) = ui.allocate_exact_size(vec2(width, HEIGHT), Sense::click());
            let is_active = i == active;
            let hovered = resp.hovered();
            if is_active {
                ui.painter().rect(
                    rect,
                    9.0,
                    p.surface,
                    Stroke::new(1.0, p.border),
                    egui::StrokeKind::Inside,
                );
                // Accent underline marks the tab whose panes are shown.
                let line = Rect::from_min_max(
                    egui::pos2(rect.left() + 12.0, rect.bottom() - 2.5),
                    egui::pos2(rect.right() - 12.0, rect.bottom() - 0.5),
                );
                ui.painter().rect_filled(line, 1.0, p.accent);
            } else if hovered {
                ui.painter().rect_filled(rect, 9.0, p.surface_alt);
            }

            // Leading mark: site avatar, spinner while connecting, a plus for an empty tab.
            let mark = Rect::from_center_size(
                egui::pos2(rect.left() + 20.0, rect.center().y),
                vec2(18.0, 18.0),
            );
            match (tab.state, tab.color) {
                (TabState::Connecting, _) => {
                    egui::Spinner::new()
                        .size(14.0)
                        .color(p.accent)
                        .paint_at(ui, mark);
                }
                (_, Some(color)) => {
                    ui.painter().rect_filled(mark, 6.0, color);
                    ui.painter().text(
                        mark.center(),
                        egui::Align2::CENTER_CENTER,
                        theme::initials(&tab.label),
                        theme::semibold(8.5),
                        Color32::WHITE,
                    );
                }
                (_, None) => {
                    ui.painter().text(
                        mark.center(),
                        egui::Align2::CENTER_CENTER,
                        icons::BROWSER,
                        egui::FontId::proportional(15.0),
                        p.text_faint,
                    );
                }
            }
            if tab.state == TabState::Connected {
                let dot = egui::pos2(mark.right() - 0.5, mark.bottom() - 0.5);
                ui.painter().circle_filled(dot, 4.0, p.surface);
                ui.painter().circle_filled(dot, 2.8, p.success);
            }

            // Close button: on the active and the hovered tab (never on a lone empty one).
            let show_close = !only_empty && (is_active || hovered) && width >= 96.0;
            let close_rect = Rect::from_center_size(
                egui::pos2(rect.right() - 16.0, rect.center().y),
                vec2(20.0, 20.0),
            );
            let mut close_clicked = false;
            if show_close {
                let close = ui.interact(close_rect, ui.id().with(("tab-close", i)), Sense::click());
                if close.hovered() {
                    ui.painter().rect_filled(close_rect, 6.0, p.border);
                }
                ui.painter().text(
                    close_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    icons::X,
                    egui::FontId::proportional(12.0),
                    if close.hovered() {
                        p.text
                    } else {
                        p.text_muted
                    },
                );
                close_clicked = close
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(t!("tabs.close_shortcut"))
                    .clicked();
            }

            // Label, elided with "…" when it does not fit.
            let left = mark.right() + 8.0;
            let right = if show_close {
                close_rect.left() - 4.0
            } else {
                rect.right() - 10.0
            };
            let color = if is_active { p.text } else { p.text_muted };
            let mut job = egui::text::LayoutJob::simple_singleline(
                tab.label.clone(),
                theme::semibold(12.5),
                color,
            );
            job.wrap = egui::text::TextWrapping {
                max_width: (right - left).max(0.0),
                max_rows: 1,
                break_anywhere: true,
                overflow_character: Some('…'),
            };
            let galley = ui.painter().layout_job(job);
            let pos = egui::pos2(left, rect.center().y - galley.size().y / 2.0);
            ui.painter().galley(pos, galley, color);

            let resp = match &tab.tooltip {
                Some(tip) => resp.on_hover_text(tip),
                None => resp,
            };
            if close_clicked || (resp.middle_clicked() && !only_empty) {
                actions.push(TabAction::Close(i));
            } else if resp.clicked() {
                actions.push(TabAction::Select(i));
            }
            resp.context_menu(|ui| {
                ui.set_min_width(190.0);
                if ui
                    .add_enabled(
                        tab.state != TabState::Idle,
                        egui::Button::new(format!("{}  {}", icons::COPY, t!("tabs.duplicate"))),
                    )
                    .clicked()
                {
                    actions.push(TabAction::Duplicate(i));
                    ui.close();
                }
                ui.separator();
                if ui
                    .add_enabled(
                        !only_empty,
                        egui::Button::new(format!("{}  {}", icons::X, t!("tabs.close"))),
                    )
                    .clicked()
                {
                    actions.push(TabAction::Close(i));
                    ui.close();
                }
                if ui
                    .add_enabled(
                        tabs.len() > 1,
                        egui::Button::new(format!(
                            "{}  {}",
                            icons::X_SQUARE,
                            t!("tabs.close_others")
                        )),
                    )
                    .clicked()
                {
                    actions.push(TabAction::CloseOthers(i));
                    ui.close();
                }
            });
        }
        if theme::icon_button(ui, p, icons::PLUS, &t!("tabs.new_shortcut"), true).clicked() {
            actions.push(TabAction::New);
        }
    });
    actions
}
