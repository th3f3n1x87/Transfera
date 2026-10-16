//! Lightweight toast notifications in the bottom-right corner.

use std::time::{Duration, Instant};

use egui::{Align2, RichText, Stroke, vec2};
use egui_phosphor::regular as icons;

use crate::theme::Palette;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Error,
}

struct Toast {
    kind: ToastKind,
    text: String,
    born: Instant,
}

#[derive(Default)]
pub struct Toasts {
    items: Vec<Toast>,
}

const LIFETIME: Duration = Duration::from_millis(4500);
const FADE: f32 = 0.35;

impl Toasts {
    pub fn push(&mut self, kind: ToastKind, text: impl Into<String>) {
        self.items.push(Toast {
            kind,
            text: text.into(),
            born: Instant::now(),
        });
        if self.items.len() > 5 {
            self.items.remove(0);
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, p: &Palette, bottom_offset: f32) {
        self.items.retain(|t| t.born.elapsed() < LIFETIME);
        if self.items.is_empty() {
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(50));
        egui::Area::new(egui::Id::new("toasts"))
            .anchor(Align2::RIGHT_BOTTOM, vec2(-28.0, -bottom_offset))
            .order(egui::Order::Foreground)
            .interactable(true)
            .show(ctx, |ui| {
                ui.set_max_width(360.0);
                let mut dismiss = None;
                for (i, toast) in self.items.iter().enumerate() {
                    let age = toast.born.elapsed().as_secs_f32();
                    let remaining = LIFETIME.as_secs_f32() - age;
                    let opacity = (age / FADE).min(remaining / FADE).clamp(0.0, 1.0);
                    let (icon, color) = match toast.kind {
                        ToastKind::Info => (icons::INFO, p.accent),
                        ToastKind::Success => (icons::CHECK_CIRCLE, p.success),
                        ToastKind::Error => (icons::WARNING_CIRCLE, p.danger),
                    };
                    ui.scope(|ui| {
                        ui.set_opacity(opacity);
                        let resp = egui::Frame::new()
                            .fill(p.surface)
                            .stroke(Stroke::new(1.0, p.border))
                            .corner_radius(12.0)
                            .shadow(ui.visuals().popup_shadow)
                            .inner_margin(egui::Margin::symmetric(14, 10))
                            .show(ui, |ui| {
                                ui.set_width(330.0);
                                ui.horizontal(|ui| {
                                    let (r, _) = ui.allocate_exact_size(
                                        vec2(26.0, 26.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().circle_filled(
                                        r.center(),
                                        13.0,
                                        Palette::tint(color, 36),
                                    );
                                    ui.painter().text(
                                        r.center(),
                                        Align2::CENTER_CENTER,
                                        icon,
                                        egui::FontId::proportional(15.0),
                                        color,
                                    );
                                    ui.add(
                                        egui::Label::new(RichText::new(&toast.text).size(12.5))
                                            .wrap(),
                                    );
                                });
                            })
                            .response;
                        if resp.interact(egui::Sense::click()).clicked() {
                            dismiss = Some(i);
                        }
                    });
                    ui.add_space(8.0);
                }
                if let Some(i) = dismiss {
                    self.items.remove(i);
                }
            });
    }
}
