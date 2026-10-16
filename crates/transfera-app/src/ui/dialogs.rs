//! Modal dialogs.

use egui::{Align, Layout, RichText, Ui, vec2};
use egui_phosphor::regular as icons;
use rust_i18n::t;
use transfera_core::transfer::OverwritePolicy;
use transfera_core::{Entry, Protocol, Site};

use crate::bridge::Side;
use crate::settings::Settings;
use crate::theme::{self, Palette};

/// The modal currently on screen (at most one).
pub enum Dialog {
    SiteEditor(SiteEditor),
    HostKey {
        site: Site,
        host: String,
        port: u16,
        fingerprint: String,
        key: String,
    },
    HostKeyMismatch {
        host: String,
        expected: String,
        actual: String,
    },
    NewFolder {
        side: Side,
        name: String,
    },
    Rename {
        side: Side,
        entry: Entry,
        name: String,
    },
    ConfirmDelete {
        side: Side,
        entries: Vec<Entry>,
    },
    ConfirmDeleteSite(Site),
    Settings(Settings),
}

/// Result of interacting with a dialog this frame.
pub enum DialogOutcome {
    None,
    Close,
    SaveSite {
        site: Site,
        connect: bool,
    },
    TrustHost {
        site: Site,
        host: String,
        port: u16,
        key: String,
    },
    CreateFolder {
        side: Side,
        name: String,
    },
    Rename {
        side: Side,
        entry: Entry,
        name: String,
    },
    Delete {
        side: Side,
        entries: Vec<Entry>,
    },
    DeleteSite(Site),
    ApplySettings(Settings),
}

pub struct SiteEditor {
    pub site: Site,
    pub password: String,
    pub show_password: bool,
    pub is_new: bool,
    pub error: Option<String>,
}

impl SiteEditor {
    pub fn new(site: Site, is_new: bool) -> Self {
        let password = site
            .password
            .clone()
            .or_else(|| {
                (!is_new)
                    .then(|| transfera_core::secrets::get_password(site.id))
                    .flatten()
            })
            .unwrap_or_default();
        Self {
            site,
            password,
            show_password: false,
            is_new,
            error: None,
        }
    }
}

fn modal_frame(p: &Palette) -> egui::Frame {
    egui::Frame::new()
        .fill(p.surface)
        .stroke(egui::Stroke::new(1.0, p.border))
        .corner_radius(18.0)
        .inner_margin(egui::Margin::same(22))
        .shadow(egui::Shadow {
            offset: [0, 18],
            blur: 48,
            spread: 0,
            color: egui::Color32::from_black_alpha(if p.dark { 160 } else { 50 }),
        })
}

fn header(ui: &mut Ui, p: &Palette, icon: &str, color: egui::Color32, title: &str, subtitle: &str) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(40.0, 40.0), egui::Sense::hover());
        ui.painter().rect_filled(r, 12.0, Palette::tint(color, 34));
        ui.painter().text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            icon,
            egui::FontId::proportional(21.0),
            color,
        );
        ui.add_space(6.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(RichText::new(title).font(theme::semibold(17.0)));
            if !subtitle.is_empty() {
                ui.label(RichText::new(subtitle).size(12.5).color(p.text_muted));
            }
        });
    });
    ui.add_space(14.0);
}

fn field_label(ui: &mut Ui, p: &Palette, text: &str) {
    ui.label(RichText::new(text).size(12.0).color(p.text_muted));
}

fn text_field(ui: &mut Ui, value: &mut String, hint: &str, width: f32) -> egui::Response {
    ui.add(
        egui::TextEdit::singleline(value)
            .hint_text(hint)
            .desired_width(width)
            .margin(egui::Margin::symmetric(8, 7)),
    )
}

/// Draws `dialog` and reports what the user decided.
pub fn show(ctx: &egui::Context, p: &Palette, dialog: &mut Dialog) -> DialogOutcome {
    let mut outcome = DialogOutcome::None;
    // One id per dialog kind so each modal sizes itself independently.
    let kind = match dialog {
        Dialog::SiteEditor(_) => "site",
        Dialog::HostKey { .. } => "hostkey",
        Dialog::HostKeyMismatch { .. } => "mismatch",
        Dialog::NewFolder { .. } => "mkdir",
        Dialog::Rename { .. } => "rename",
        Dialog::ConfirmDelete { .. } => "delete",
        Dialog::ConfirmDeleteSite(_) => "delete-site",
        Dialog::Settings(_) => "settings",
    };
    let modal = egui::Modal::new(egui::Id::new(("transfera-modal", kind)))
        .frame(modal_frame(p))
        .backdrop_color(egui::Color32::from_black_alpha(if p.dark {
            150
        } else {
            90
        }));
    let resp = modal.show(ctx, |ui| {
        ui.set_width(match dialog {
            Dialog::SiteEditor(_) => 520.0,
            Dialog::HostKey { .. } | Dialog::HostKeyMismatch { .. } => 500.0,
            Dialog::Settings(_) => 460.0,
            _ => 400.0,
        });
        outcome = match dialog {
            Dialog::SiteEditor(ed) => site_editor(ui, p, ed),
            Dialog::HostKey {
                site,
                host,
                port,
                fingerprint,
                key,
            } => host_key(ui, p, site, host, *port, fingerprint, key),
            Dialog::HostKeyMismatch {
                host,
                expected,
                actual,
            } => host_key_mismatch(ui, p, host, expected, actual),
            Dialog::NewFolder { side, name } => {
                header(
                    ui,
                    p,
                    icons::FOLDER_PLUS,
                    p.folder,
                    &t!("dialog.new_folder"),
                    "",
                );
                let r = text_field(ui, name, &t!("dialog.folder_name"), ui.available_width());
                if ui.memory(|m| m.focused().is_none()) {
                    r.request_focus();
                }
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                buttons(
                    ui,
                    p,
                    &t!("action.create"),
                    !name.trim().is_empty(),
                    false,
                    enter,
                    || DialogOutcome::CreateFolder {
                        side: *side,
                        name: name.trim().to_owned(),
                    },
                )
            }
            Dialog::Rename { side, entry, name } => {
                header(
                    ui,
                    p,
                    icons::PENCIL_SIMPLE,
                    p.accent,
                    &t!("dialog.rename"),
                    &entry.name,
                );
                let r = text_field(ui, name, "", ui.available_width());
                if ui.memory(|m| m.focused().is_none()) {
                    r.request_focus();
                }
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let valid = !name.trim().is_empty() && name.trim() != entry.name;
                buttons(ui, p, &t!("action.rename"), valid, false, enter, || {
                    DialogOutcome::Rename {
                        side: *side,
                        entry: entry.clone(),
                        name: name.trim().to_owned(),
                    }
                })
            }
            Dialog::ConfirmDelete { side, entries } => {
                let subtitle = if entries.len() == 1 {
                    entries[0].name.clone()
                } else {
                    t!("dialog.n_items", n = entries.len()).to_string()
                };
                header(
                    ui,
                    p,
                    icons::TRASH,
                    p.danger,
                    &t!("dialog.delete_title"),
                    &subtitle,
                );
                ui.label(RichText::new(t!("dialog.delete_body")).color(p.text_muted));
                if entries.iter().any(|e| e.is_dir()) {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!(
                            "{}  {}",
                            icons::WARNING,
                            t!("dialog.delete_recursive")
                        ))
                        .color(p.warning),
                    );
                }
                buttons(ui, p, &t!("action.delete"), true, true, false, || {
                    DialogOutcome::Delete {
                        side: *side,
                        entries: entries.clone(),
                    }
                })
            }
            Dialog::ConfirmDeleteSite(site) => {
                header(
                    ui,
                    p,
                    icons::TRASH,
                    p.danger,
                    &t!("dialog.delete_site"),
                    &site.display_name(),
                );
                ui.label(RichText::new(t!("dialog.delete_site_body")).color(p.text_muted));
                buttons(ui, p, &t!("action.delete"), true, true, false, || {
                    DialogOutcome::DeleteSite(site.clone())
                })
            }
            Dialog::Settings(s) => settings(ui, p, s),
        };
    });
    if resp.should_close() && matches!(outcome, DialogOutcome::None) {
        outcome = DialogOutcome::Close;
    }
    outcome
}

/// Cancel + confirm row. Returns the confirm outcome when clicked (or `enter`).
fn buttons(
    ui: &mut Ui,
    p: &Palette,
    confirm: &str,
    enabled: bool,
    danger: bool,
    enter: bool,
    on_confirm: impl FnOnce() -> DialogOutcome,
) -> DialogOutcome {
    ui.add_space(18.0);
    let mut out = DialogOutcome::None;
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 36.0),
        Layout::right_to_left(Align::Center),
        |ui| {
            let clicked = if danger {
                theme::danger_button(ui, p, confirm).clicked()
            } else {
                theme::primary_button(ui, p, confirm, enabled).clicked()
            };
            if (clicked || enter) && enabled {
                out = on_confirm();
            } else if theme::secondary_button(ui, p, t!("action.cancel")).clicked()
                || ui.input(|i| i.key_pressed(egui::Key::Escape))
            {
                out = DialogOutcome::Close;
            }
        },
    );
    out
}

fn site_editor(ui: &mut Ui, p: &Palette, ed: &mut SiteEditor) -> DialogOutcome {
    let title = if ed.is_new {
        t!("site.new_title")
    } else {
        t!("site.edit_title")
    };
    header(
        ui,
        p,
        icons::HARD_DRIVES,
        theme::avatar_color(ed.site.color),
        &title,
        &t!("site.subtitle"),
    );

    let s = &mut ed.site;
    let full = ui.available_width();

    // Protocol segmented control.
    field_label(ui, p, &t!("site.protocol"));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for proto in Protocol::REMOTE {
            let active = s.protocol == proto;
            let btn = egui::Button::new(
                RichText::new(proto.label())
                    .font(theme::semibold(12.5))
                    .color(if active { p.on_accent } else { p.text_muted }),
            )
            .fill(if active { p.accent } else { p.surface_alt })
            .stroke(egui::Stroke::NONE)
            .corner_radius(8.0)
            .min_size(vec2((full - 16.0) / 5.0, 30.0));
            if ui.add(btn).clicked() && !active {
                let default_port = s.port == s.protocol.default_port()
                    || (s.protocol == Protocol::Ftps && s.port == 990);
                s.protocol = proto;
                if default_port {
                    s.port = proto.default_port();
                }
            }
        }
    });
    ui.add_space(10.0);

    egui::Grid::new("site-grid")
        .num_columns(2)
        .spacing(vec2(12.0, 10.0))
        .min_col_width(110.0)
        .show(ui, |ui| {
            field_label(ui, p, &t!("site.name"));
            text_field(ui, &mut s.name, &t!("site.name_hint"), 340.0);
            ui.end_row();

            if s.protocol == Protocol::S3 {
                field_label(ui, p, &t!("site.endpoint"));
                ui.horizontal(|ui| {
                    text_field(ui, &mut s.host, &t!("site.endpoint_hint"), 250.0);
                    port_field(ui, &mut s.port);
                });
                ui.end_row();
                field_label(ui, p, &t!("site.bucket"));
                text_field(ui, &mut s.bucket, "my-bucket", 340.0);
                ui.end_row();
                field_label(ui, p, &t!("site.region"));
                text_field(ui, &mut s.region, "us-east-1", 340.0);
                ui.end_row();
                field_label(ui, p, &t!("connect.access_key"));
                text_field(ui, &mut s.username, "", 340.0);
                ui.end_row();
            } else {
                field_label(ui, p, &t!("site.host"));
                ui.horizontal(|ui| {
                    text_field(ui, &mut s.host, "example.com", 250.0);
                    port_field(ui, &mut s.port);
                });
                ui.end_row();
                field_label(ui, p, &t!("connect.user"));
                text_field(ui, &mut s.username, "", 340.0);
                ui.end_row();
            }

            let pass_label = match s.protocol {
                Protocol::S3 => t!("connect.secret_key"),
                Protocol::Sftp if !s.key_path.trim().is_empty() => t!("site.passphrase"),
                _ => t!("connect.password"),
            };
            field_label(ui, p, &pass_label);
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut ed.password)
                        .password(!ed.show_password)
                        .desired_width(300.0)
                        .margin(egui::Margin::symmetric(8, 7)),
                );
                let eye = if ed.show_password {
                    icons::EYE_SLASH
                } else {
                    icons::EYE
                };
                if theme::icon_button(ui, p, eye, "", true).clicked() {
                    ed.show_password = !ed.show_password;
                }
            });
            ui.end_row();

            ui.label("");
            ui.checkbox(&mut s.save_password, t!("site.save_password"));
            ui.end_row();

            if s.protocol == Protocol::Sftp {
                field_label(ui, p, &t!("site.key"));
                ui.horizontal(|ui| {
                    text_field(ui, &mut s.key_path, &t!("site.key_hint"), 300.0);
                    if theme::icon_button(ui, p, icons::KEY, &t!("site.browse"), true).clicked()
                        && let Some(path) = rfd::FileDialog::new().pick_file()
                    {
                        s.key_path = path.to_string_lossy().into_owned();
                    }
                });
                ui.end_row();
            }

            field_label(ui, p, &t!("site.initial_path"));
            let hint = if s.protocol == Protocol::WebDav {
                "/remote.php/dav/files/me"
            } else {
                "/"
            };
            text_field(ui, &mut s.initial_path, hint, 340.0);
            ui.end_row();

            field_label(ui, p, &t!("site.group"));
            text_field(ui, &mut s.group, &t!("site.group_hint"), 340.0);
            ui.end_row();

            field_label(ui, p, &t!("site.color"));
            ui.horizontal(|ui| {
                for (i, c) in theme::AVATAR_COLORS.iter().enumerate() {
                    let (r, resp) = ui.allocate_exact_size(vec2(22.0, 22.0), egui::Sense::click());
                    ui.painter().circle_filled(r.center(), 9.0, *c);
                    if s.color as usize == i {
                        ui.painter().circle_stroke(
                            r.center(),
                            11.0,
                            egui::Stroke::new(2.0, p.text),
                        );
                    }
                    if resp
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        s.color = i as u8;
                    }
                }
            });
            ui.end_row();
        });

    // Protocol specific options.
    ui.add_space(6.0);
    egui::CollapsingHeader::new(RichText::new(t!("site.advanced")).color(p.text_muted))
        .default_open(false)
        .show(ui, |ui| match s.protocol {
            Protocol::Ftp | Protocol::Ftps => {
                ui.checkbox(&mut s.passive, t!("site.passive"));
                if s.protocol == Protocol::Ftps {
                    ui.checkbox(&mut s.implicit_tls, t!("site.implicit_tls"));
                    ui.checkbox(&mut s.accept_invalid_certs, t!("site.accept_invalid"));
                }
            }
            Protocol::WebDav | Protocol::S3 => {
                ui.checkbox(&mut s.use_tls, t!("site.use_tls"));
                ui.checkbox(&mut s.accept_invalid_certs, t!("site.accept_invalid"));
                if s.protocol == Protocol::S3 {
                    ui.checkbox(&mut s.path_style, t!("site.path_style"));
                }
            }
            _ => {
                ui.label(RichText::new(t!("site.no_advanced")).color(p.text_faint));
            }
        });

    if let Some(err) = &ed.error {
        ui.add_space(6.0);
        ui.label(RichText::new(format!("{}  {err}", icons::WARNING_CIRCLE)).color(p.danger));
    }

    ui.add_space(18.0);
    let mut out = DialogOutcome::None;
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 36.0),
        Layout::right_to_left(Align::Center),
        |ui| {
            let finish = |connect: bool, ed: &mut SiteEditor| {
                let mut site = ed.site.clone();
                site.password = (!ed.password.is_empty()).then(|| ed.password.clone());
                match site.validate() {
                    Ok(()) => DialogOutcome::SaveSite { site, connect },
                    Err(e) => {
                        ed.error = Some(e.to_string());
                        DialogOutcome::None
                    }
                }
            };
            if theme::primary_button(
                ui,
                p,
                format!("{}  {}", icons::PLUGS_CONNECTED, t!("site.save_connect")),
                true,
            )
            .clicked()
            {
                out = finish(true, ed);
            }
            if theme::secondary_button(ui, p, t!("action.save")).clicked() {
                out = finish(false, ed);
            }
            if theme::secondary_button(ui, p, t!("action.cancel")).clicked()
                || ui.input(|i| i.key_pressed(egui::Key::Escape))
            {
                out = DialogOutcome::Close;
            }
        },
    );
    out
}

fn port_field(ui: &mut Ui, port: &mut u16) {
    ui.add(egui::DragValue::new(port).range(0..=65535).speed(0.0));
}

fn host_key(
    ui: &mut Ui,
    p: &Palette,
    site: &Site,
    host: &str,
    port: u16,
    fingerprint: &str,
    key: &str,
) -> DialogOutcome {
    header(
        ui,
        p,
        icons::SHIELD_CHECK,
        p.warning,
        &t!("hostkey.title"),
        &format!("{host}:{port}"),
    );
    ui.label(RichText::new(t!("hostkey.body")).color(p.text_muted));
    ui.add_space(10.0);
    egui::Frame::new()
        .fill(p.surface_alt)
        .corner_radius(10.0)
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(t!("hostkey.fingerprint"))
                    .size(11.5)
                    .color(p.text_faint),
            );
            ui.add(
                egui::Label::new(RichText::new(fingerprint).font(egui::FontId::monospace(12.5)))
                    .wrap()
                    .selectable(true),
            );
            let algo = key.split_whitespace().next().unwrap_or_default();
            ui.label(RichText::new(algo).size(11.5).color(p.text_muted));
        });
    buttons(ui, p, &t!("hostkey.trust"), true, false, false, || {
        DialogOutcome::TrustHost {
            site: site.clone(),
            host: host.to_owned(),
            port,
            key: key.to_owned(),
        }
    })
}

fn host_key_mismatch(
    ui: &mut Ui,
    p: &Palette,
    host: &str,
    expected: &str,
    actual: &str,
) -> DialogOutcome {
    header(
        ui,
        p,
        icons::WARNING,
        p.danger,
        &t!("hostkey.mismatch_title"),
        host,
    );
    ui.label(RichText::new(t!("hostkey.mismatch_body")).color(p.text_muted));
    ui.add_space(8.0);
    for (label, value) in [
        (t!("hostkey.expected"), expected),
        (t!("hostkey.actual"), actual),
    ] {
        ui.label(RichText::new(label).size(11.5).color(p.text_faint));
        ui.add(
            egui::Label::new(RichText::new(value).font(egui::FontId::monospace(11.0)))
                .wrap()
                .selectable(true),
        );
        ui.add_space(4.0);
    }
    ui.add_space(12.0);
    let mut out = DialogOutcome::None;
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 36.0),
        Layout::right_to_left(Align::Center),
        |ui| {
            if theme::secondary_button(ui, p, t!("action.close")).clicked() {
                out = DialogOutcome::Close;
            }
        },
    );
    out
}

fn settings(ui: &mut Ui, p: &Palette, s: &mut Settings) -> DialogOutcome {
    header(ui, p, icons::GEAR, p.accent, &t!("settings.title"), "");
    egui::Grid::new("settings-grid")
        .num_columns(2)
        .spacing(vec2(16.0, 12.0))
        .show(ui, |ui| {
            field_label(ui, p, &t!("settings.concurrency"));
            ui.horizontal(|ui| {
                ui.add(egui::Slider::new(&mut s.concurrency, 1..=8));
                ui.label(
                    RichText::new(t!("settings.restart"))
                        .size(11.0)
                        .color(p.text_faint),
                );
            });
            ui.end_row();

            field_label(ui, p, &t!("settings.overwrite"));
            egui::ComboBox::from_id_salt("overwrite")
                .width(220.0)
                .selected_text(policy_label(s.overwrite))
                .show_ui(ui, |ui| {
                    for pol in [
                        OverwritePolicy::Overwrite,
                        OverwritePolicy::IfNewer,
                        OverwritePolicy::IfDifferentSize,
                        OverwritePolicy::Skip,
                    ] {
                        ui.selectable_value(&mut s.overwrite, pol, policy_label(pol));
                    }
                });
            ui.end_row();

            field_label(ui, p, &t!("settings.hidden"));
            ui.checkbox(&mut s.show_hidden, "");
            ui.end_row();
        });
    let snapshot = s.clone();
    buttons(ui, p, &t!("action.save"), true, false, false, || {
        DialogOutcome::ApplySettings(snapshot)
    })
}

pub fn policy_label(p: OverwritePolicy) -> String {
    match p {
        OverwritePolicy::Overwrite => t!("policy.overwrite"),
        OverwritePolicy::Skip => t!("policy.skip"),
        OverwritePolicy::IfNewer => t!("policy.newer"),
        OverwritePolicy::IfDifferentSize => t!("policy.size"),
    }
    .to_string()
}
