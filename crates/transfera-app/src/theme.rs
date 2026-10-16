//! Transfera design system: colour tokens, typography and small reusable widgets.
//!
//! Everything visual goes through [`Palette`] so light and dark themes stay consistent.

use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame, Margin, Response,
    RichText, Sense, Shadow, Stroke, TextStyle, Ui, Vec2, epaint, vec2,
};

/// Named font family for semibold text.
pub const SEMIBOLD: &str = "InterSemiBold";

/// Colour tokens for one theme.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark: bool,
    /// Window background.
    pub bg: Color32,
    /// Sidebar background.
    pub sidebar: Color32,
    /// Cards and panes.
    pub surface: Color32,
    /// Inputs, hovered rows, secondary buttons.
    pub surface_alt: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub text: Color32,
    pub text_muted: Color32,
    pub text_faint: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_soft: Color32,
    pub on_accent: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub danger: Color32,
    pub folder: Color32,
}

impl Palette {
    pub fn dark() -> Self {
        Self {
            dark: true,
            bg: Color32::from_rgb(0x0E, 0x11, 0x18),
            sidebar: Color32::from_rgb(0x12, 0x15, 0x1E),
            surface: Color32::from_rgb(0x17, 0x1B, 0x26),
            surface_alt: Color32::from_rgb(0x1F, 0x24, 0x33),
            border: Color32::from_rgb(0x26, 0x2C, 0x3C),
            border_strong: Color32::from_rgb(0x34, 0x3B, 0x50),
            text: Color32::from_rgb(0xE8, 0xEB, 0xF3),
            text_muted: Color32::from_rgb(0x9A, 0xA2, 0xB8),
            text_faint: Color32::from_rgb(0x64, 0x6C, 0x84),
            accent: Color32::from_rgb(0x6E, 0x8B, 0xFF),
            accent_hover: Color32::from_rgb(0x86, 0x9F, 0xFF),
            accent_soft: Color32::from_rgba_unmultiplied(0x6E, 0x8B, 0xFF, 38),
            on_accent: Color32::WHITE,
            success: Color32::from_rgb(0x3D, 0xD6, 0x8C),
            warning: Color32::from_rgb(0xF5, 0xB7, 0x4A),
            danger: Color32::from_rgb(0xF8, 0x71, 0x71),
            folder: Color32::from_rgb(0xF5, 0xC2, 0x4C),
        }
    }

    pub fn light() -> Self {
        Self {
            dark: false,
            bg: Color32::from_rgb(0xF3, 0xF5, 0xFA),
            sidebar: Color32::from_rgb(0xEC, 0xEF, 0xF6),
            surface: Color32::WHITE,
            surface_alt: Color32::from_rgb(0xF1, 0xF3, 0xF9),
            border: Color32::from_rgb(0xE1, 0xE5, 0xEF),
            border_strong: Color32::from_rgb(0xCB, 0xD1, 0xDF),
            text: Color32::from_rgb(0x16, 0x1A, 0x26),
            text_muted: Color32::from_rgb(0x5B, 0x63, 0x78),
            text_faint: Color32::from_rgb(0x94, 0x9B, 0xAE),
            accent: Color32::from_rgb(0x4A, 0x67, 0xF5),
            accent_hover: Color32::from_rgb(0x3A, 0x56, 0xE0),
            accent_soft: Color32::from_rgba_unmultiplied(0x4A, 0x67, 0xF5, 26),
            on_accent: Color32::WHITE,
            success: Color32::from_rgb(0x12, 0xA1, 0x5E),
            warning: Color32::from_rgb(0xD9, 0x8A, 0x06),
            danger: Color32::from_rgb(0xE0, 0x3E, 0x3E),
            folder: Color32::from_rgb(0xF0, 0xA8, 0x20),
        }
    }

    /// Translucent version of a colour, for tinted backgrounds.
    pub fn tint(c: Color32, alpha: u8) -> Color32 {
        Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha)
    }
}

/// Avatar colours for saved sites.
pub const AVATAR_COLORS: [Color32; 8] = [
    Color32::from_rgb(0x6E, 0x8B, 0xFF),
    Color32::from_rgb(0x9B, 0x6B, 0xFF),
    Color32::from_rgb(0xEC, 0x5F, 0xA0),
    Color32::from_rgb(0xF5, 0x7F, 0x4A),
    Color32::from_rgb(0xF5, 0xB7, 0x4A),
    Color32::from_rgb(0x3D, 0xC7, 0x8C),
    Color32::from_rgb(0x2F, 0xB8, 0xD0),
    Color32::from_rgb(0x8A, 0x94, 0xA8),
];

pub fn avatar_color(index: u8) -> Color32 {
    AVATAR_COLORS[index as usize % AVATAR_COLORS.len()]
}

/// Registers Inter + Phosphor icons. Call once at startup.
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "Inter".into(),
        FontData::from_static(include_bytes!("../../../assets/fonts/Inter-400.ttf")).into(),
    );
    fonts.font_data.insert(
        SEMIBOLD.into(),
        FontData::from_static(include_bytes!("../../../assets/fonts/Inter-600.ttf")).into(),
    );
    if let Some(prop) = fonts.families.get_mut(&FontFamily::Proportional) {
        prop.insert(0, "Inter".into());
    }
    // Semibold family falls back to the regular stack (emoji, CJK, icons…).
    let mut semi = vec![SEMIBOLD.to_owned()];
    semi.extend(
        fonts
            .families
            .get(&FontFamily::Proportional)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|f| f != "Inter"),
    );
    fonts
        .families
        .insert(FontFamily::Name(SEMIBOLD.into()), semi);
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    // Make icons available to the semibold family too.
    if let Some(semi) = fonts.families.get_mut(&FontFamily::Name(SEMIBOLD.into())) {
        semi.push("phosphor".into());
    }
    ctx.set_fonts(fonts);
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

/// Applies the palette to egui's global style.
pub fn apply(ctx: &egui::Context, p: &Palette) {
    let theme = if p.dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    ctx.set_theme(theme);
    let mut style = (*ctx.global_style()).clone();
    style.text_styles = [
        (TextStyle::Small, FontId::proportional(11.5)),
        (TextStyle::Body, FontId::proportional(13.5)),
        (TextStyle::Button, FontId::proportional(13.5)),
        (TextStyle::Heading, semibold(19.0)),
        (TextStyle::Monospace, FontId::monospace(12.5)),
    ]
    .into();

    let s = &mut style.spacing;
    s.item_spacing = vec2(8.0, 6.0);
    s.button_padding = vec2(12.0, 6.0);
    s.interact_size = vec2(32.0, 30.0);
    s.menu_margin = Margin::same(8);
    s.window_margin = Margin::same(18);
    s.scroll.bar_width = 8.0;
    s.scroll.floating = true;
    s.combo_width = 120.0;

    let mut v = if p.dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    v.panel_fill = p.bg;
    v.window_fill = p.surface;
    v.extreme_bg_color = p.surface_alt;
    v.faint_bg_color = p.surface_alt;
    v.code_bg_color = p.surface_alt;
    v.window_stroke = Stroke::new(1.0, p.border);
    v.window_corner_radius = CornerRadius::same(16);
    v.menu_corner_radius = CornerRadius::same(12);
    v.window_shadow = Shadow {
        offset: [0, 12],
        blur: 40,
        spread: 0,
        color: Color32::from_black_alpha(if p.dark { 140 } else { 40 }),
    };
    v.popup_shadow = Shadow {
        offset: [0, 6],
        blur: 20,
        spread: 0,
        color: Color32::from_black_alpha(if p.dark { 120 } else { 30 }),
    };
    v.selection.bg_fill = p.accent_soft;
    v.selection.stroke = Stroke::new(1.0, p.accent);
    v.hyperlink_color = p.accent;
    v.override_text_color = Some(p.text);
    v.weak_text_color = Some(p.text_muted);
    v.warn_fg_color = p.warning;
    v.error_fg_color = p.danger;
    v.striped = false;
    v.slider_trailing_fill = true;
    v.indent_has_left_vline = false;

    let radius = CornerRadius::same(8);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.surface;
    w.noninteractive.weak_bg_fill = p.surface;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    w.noninteractive.corner_radius = radius;

    w.inactive.bg_fill = p.surface_alt;
    w.inactive.weak_bg_fill = p.surface_alt;
    w.inactive.bg_stroke = Stroke::new(1.0, p.border);
    w.inactive.fg_stroke = Stroke::new(1.0, p.text);
    w.inactive.corner_radius = radius;

    w.hovered.bg_fill = p.surface_alt;
    w.hovered.weak_bg_fill = Palette::tint(p.accent, if p.dark { 28 } else { 18 });
    w.hovered.bg_stroke = Stroke::new(1.0, p.border_strong);
    w.hovered.fg_stroke = Stroke::new(1.5, p.text);
    w.hovered.corner_radius = radius;
    w.hovered.expansion = 0.0;

    w.active.bg_fill = p.surface_alt;
    w.active.weak_bg_fill = Palette::tint(p.accent, if p.dark { 44 } else { 30 });
    w.active.bg_stroke = Stroke::new(1.0, p.accent);
    w.active.fg_stroke = Stroke::new(1.5, p.text);
    w.active.corner_radius = radius;
    w.active.expansion = 0.0;

    w.open.bg_fill = p.surface_alt;
    w.open.weak_bg_fill = p.surface_alt;
    w.open.bg_stroke = Stroke::new(1.0, p.accent);
    w.open.corner_radius = radius;

    style.visuals = v;
    style.animation_time = 0.12;
    style.interaction.selectable_labels = false;
    // egui only has the debug style options in debug builds.
    #[cfg(debug_assertions)]
    if std::env::var_os("TRANSFERA_DEBUG_UI").is_some() {
        // Outline every interactive widget (handy when chasing layout or hit-test issues).
        style.debug.show_interactive_widgets = true;
        style.debug.debug_on_hover = true;
    }
    ctx.set_style_of(theme, style);
}

/// Card container used for panes and panels.
pub fn card(p: &Palette) -> Frame {
    Frame::new()
        .fill(p.surface)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::same(0))
        .shadow(Shadow {
            offset: [0, 2],
            blur: 12,
            spread: 0,
            color: Color32::from_black_alpha(if p.dark { 60 } else { 14 }),
        })
}

/// Frameless square icon button with hover highlight and tooltip.
pub fn icon_button(ui: &mut Ui, p: &Palette, icon: &str, tooltip: &str, enabled: bool) -> Response {
    let size = Vec2::splat(30.0);
    let (rect, resp) = ui.allocate_exact_size(
        size,
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    if ui.is_rect_visible(rect) {
        let hovered = enabled && resp.hovered();
        if hovered {
            ui.painter().rect_filled(rect, 8.0, p.surface_alt);
        }
        let color = if !enabled {
            p.text_faint
        } else if hovered {
            p.text
        } else {
            p.text_muted
        };
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            icon,
            FontId::proportional(17.0),
            color,
        );
    }
    let resp = if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    };
    if tooltip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tooltip)
    }
}

/// Filled accent button.
pub fn primary_button(
    ui: &mut Ui,
    p: &Palette,
    text: impl Into<String>,
    enabled: bool,
) -> Response {
    let text = text.into();
    let galley = ui.painter().layout_no_wrap(
        text,
        semibold(13.5),
        if enabled {
            p.on_accent
        } else {
            Palette::tint(p.on_accent, 150)
        },
    );
    let size = vec2(galley.size().x + 28.0, 34.0);
    let (rect, resp) = ui.allocate_exact_size(
        size,
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    if ui.is_rect_visible(rect) {
        let fill = if !enabled {
            Palette::tint(p.accent, 110)
        } else if resp.hovered() || resp.is_pointer_button_down_on() {
            p.accent_hover
        } else {
            p.accent
        };
        ui.painter().rect_filled(rect, 10.0, fill);
        if enabled {
            // Soft top highlight for a subtle "lit" look.
            let top = egui::Rect::from_min_max(rect.min, egui::pos2(rect.max.x, rect.center().y));
            ui.painter().rect_filled(
                top,
                CornerRadius {
                    nw: 10,
                    ne: 10,
                    sw: 0,
                    se: 0,
                },
                Color32::from_white_alpha(14),
            );
        }
        ui.painter()
            .galley(rect.center() - galley.size() / 2.0, galley, p.on_accent);
    }
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Outlined secondary button.
pub fn secondary_button(ui: &mut Ui, p: &Palette, text: impl Into<String>) -> Response {
    let text = text.into();
    let galley = ui
        .painter()
        .layout_no_wrap(text, FontId::proportional(13.5), p.text);
    let size = vec2(galley.size().x + 26.0, 34.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if resp.hovered() {
            p.surface_alt
        } else {
            p.surface
        };
        ui.painter().rect(
            rect,
            10.0,
            fill,
            Stroke::new(
                1.0,
                if resp.hovered() {
                    p.border_strong
                } else {
                    p.border
                },
            ),
            egui::StrokeKind::Inside,
        );
        ui.painter()
            .galley(rect.center() - galley.size() / 2.0, galley, p.text);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Red destructive button.
pub fn danger_button(ui: &mut Ui, p: &Palette, text: impl Into<String>) -> Response {
    let text = text.into();
    let galley = ui
        .painter()
        .layout_no_wrap(text, semibold(13.5), Color32::WHITE);
    let size = vec2(galley.size().x + 28.0, 34.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        // A deeper red than the text colour keeps white labels readable in dark mode.
        let base = if p.dark {
            Color32::from_rgb(0xD9, 0x3B, 0x3B)
        } else {
            p.danger
        };
        let fill = if resp.hovered() {
            base.gamma_multiply(0.88)
        } else {
            base
        };
        ui.painter().rect_filled(rect, 10.0, fill);
        ui.painter()
            .galley(rect.center() - galley.size() / 2.0, galley, Color32::WHITE);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Small rounded pill, e.g. a protocol label.
pub fn badge(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), semibold(10.5), color);
    let size = vec2(galley.size().x + 12.0, 18.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter()
        .rect_filled(rect, 9.0, Palette::tint(color, 30));
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, color);
    resp
}

/// Circular avatar with initials.
pub fn avatar(ui: &mut Ui, label: &str, color: Color32, size: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, size * 0.32, color);
    painter.rect_filled(
        egui::Rect::from_min_max(rect.min, egui::pos2(rect.max.x, rect.center().y)),
        CornerRadius {
            nw: (size * 0.32) as u8,
            ne: (size * 0.32) as u8,
            sw: 0,
            se: 0,
        },
        Color32::from_white_alpha(22),
    );
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        initials(label),
        semibold(size * 0.4),
        Color32::WHITE,
    );
    resp
}

/// Up to two initials from a site name.
pub fn initials(name: &str) -> String {
    let words: Vec<&str> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let s: String = match words.as_slice() {
        [] => "?".into(),
        [one] => one.chars().take(2).collect(),
        [a, b, ..] => a.chars().take(1).chain(b.chars().take(1)).collect(),
    };
    s.to_uppercase()
}

/// Muted uppercase section heading.
pub fn section_label(ui: &mut Ui, p: &Palette, text: &str) {
    ui.label(
        RichText::new(text.to_uppercase())
            .font(semibold(10.5))
            .color(p.text_faint)
            .extra_letter_spacing(0.8),
    );
}

/// Rounded progress bar.
pub fn progress_bar(ui: &mut Ui, p: &Palette, fraction: f32, width: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 6.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 3.0, p.surface_alt);
    let f = fraction.clamp(0.0, 1.0);
    if f > 0.0 {
        let mut fill = rect;
        fill.set_width((rect.width() * f).max(6.0));
        painter.rect_filled(fill, 3.0, color);
    }
}

/// Paints the Transfera logo mark (gradient tile with two arrows).
pub fn logo(ui: &mut Ui, p: &Palette, size: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let painter = ui.painter();
    // Vertical gradient via a mesh: accent at the top, violet at the bottom.
    let top = p.accent;
    let bottom = Color32::from_rgb(0x9B, 0x6B, 0xFF);
    let r = size * 0.28;
    painter.rect_filled(rect, r, bottom);
    let mut mesh = epaint::Mesh::default();
    let inner = rect.shrink2(vec2(0.0, r));
    mesh.colored_vertex(inner.left_top(), top);
    mesh.colored_vertex(inner.right_top(), top);
    mesh.colored_vertex(inner.left_bottom(), bottom);
    mesh.colored_vertex(inner.right_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 2, 3);
    painter.rect_filled(
        egui::Rect::from_min_max(rect.min, egui::pos2(rect.max.x, inner.min.y + 1.0)),
        CornerRadius {
            nw: r as u8,
            ne: r as u8,
            sw: 0,
            se: 0,
        },
        top,
    );
    painter.add(mesh);
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        egui_phosphor::regular::ARROWS_LEFT_RIGHT,
        FontId::proportional(size * 0.58),
        Color32::WHITE,
    );
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Clicks the centre of whatever `widget` draws and reports whether it saw the click.
    fn simulate_click(widget: impl Fn(&mut Ui) -> Response) -> bool {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        let mut rect = egui::Rect::NOTHING;
        let mut clicked = false;
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(400.0, 300.0));
        let frame = |events: Vec<egui::Event>, rect: &mut egui::Rect, clicked: &mut bool| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let r = widget(ui);
                    *rect = r.rect;
                    *clicked |= r.clicked();
                });
            });
            out.textures_delta.clear();
        };
        frame(vec![], &mut rect, &mut clicked);
        let pos = rect.center();
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        // Pointer arrives and presses in the same frame (fast clicks, touch screens).
        frame(
            vec![egui::Event::PointerMoved(pos), button(true)],
            &mut rect,
            &mut clicked,
        );
        frame(vec![button(false)], &mut rect, &mut clicked);
        frame(vec![], &mut rect, &mut clicked);
        clicked
    }

    #[test]
    fn custom_buttons_are_clickable() {
        let p = Palette::dark();
        assert!(simulate_click(|ui| icon_button(ui, &p, "x", "tip", true)));
        assert!(simulate_click(|ui| icon_button(ui, &p, "x", "", true)));
        assert!(simulate_click(|ui| primary_button(ui, &p, "Go", true)));
        assert!(!simulate_click(|ui| icon_button(ui, &p, "x", "tip", false)));
    }

    #[test]
    fn initials_are_sensible() {
        assert_eq!(initials("My Server"), "MS");
        assert_eq!(initials("prod"), "PR");
        assert_eq!(initials("bob@host.com"), "BH");
        assert_eq!(initials(""), "?");
    }
}
