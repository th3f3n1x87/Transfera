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
    /// Create (`original = None`) or rename a group.
    GroupName {
        original: Option<String>,
        name: String,
    },
    ConfirmDeleteGroup {
        name: String,
        sites: usize,
    },
    Export {
        sites: usize,
        include_passwords: bool,
    },
    /// First time the window is closed: quit, or keep running in the tray?
    CloseChoice,
    /// Master password of the portable password vault.
    Vault(VaultDialog),
    /// A newer release is available.
    Update(UpdateDialog),
}

pub struct UpdateDialog {
    pub release: crate::updater::Release,
    pub kind: crate::updater::InstallKind,
    /// Set while the update downloads.
    pub progress: Option<std::sync::Arc<crate::updater::Progress>>,
    pub error: Option<String>,
    /// Transfers are running: they will stop and resume after the restart.
    pub busy: bool,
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
    SaveGroup {
        original: Option<String>,
        name: String,
    },
    DeleteGroup(String),
    Export {
        include_passwords: bool,
    },
    /// Register Transfera as the handler of sftp://, ftp://… links (dialog stays open).
    RegisterProtocols,
    CloseChoice {
        to_tray: bool,
    },
    /// Open the master-password dialog (from Settings).
    OpenVault(VaultMode),
    VaultCreate(String),
    VaultUnlock(String),
    VaultChange {
        current: String,
        new: String,
    },
    /// Settings: look for a new release now.
    CheckUpdates,
    /// Download and apply the update.
    InstallUpdate,
    /// Open a web page (release notes / downloads).
    OpenPage(String),
    /// Never offer this version again.
    SkipUpdate(String),
}

/// What the master-password dialog is for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum VaultMode {
    /// First run of a portable copy: choose a master password.
    Create,
    Unlock,
    Change,
}

/// Minimum length of a new master password.
pub const MIN_MASTER_LEN: usize = 8;

pub struct VaultDialog {
    pub mode: VaultMode,
    pub current: String,
    pub password: String,
    pub confirm: String,
    pub show: bool,
    pub error: Option<String>,
}

impl VaultDialog {
    pub fn new(mode: VaultMode) -> Self {
        Self {
            mode,
            current: String::new(),
            password: String::new(),
            confirm: String::new(),
            show: false,
            error: None,
        }
    }
}

impl Drop for VaultDialog {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.current.zeroize();
        self.password.zeroize();
        self.confirm.zeroize();
    }
}

pub struct SiteEditor {
    pub site: Site,
    pub password: String,
    pub show_password: bool,
    pub is_new: bool,
    pub error: Option<String>,
    /// Existing groups offered by the group picker.
    pub groups: Vec<String>,
}

impl SiteEditor {
    pub fn new(site: Site, is_new: bool, groups: Vec<String>) -> Self {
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
            groups,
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
        Dialog::GroupName { .. } => "group",
        Dialog::ConfirmDeleteGroup { .. } => "delete-group",
        Dialog::Export { .. } => "export",
        Dialog::CloseChoice => "close",
        Dialog::Vault(_) => "vault",
        Dialog::Update(_) => "update",
    };
    // Modals never exceed the window: narrower on small screens, scrollable when too tall.
    let screen = ctx.content_rect();
    let margin = 48.0;
    let modal = egui::Modal::new(egui::Id::new(("transfera-modal", kind)))
        .frame(modal_frame(p))
        .backdrop_color(egui::Color32::from_black_alpha(if p.dark {
            150
        } else {
            90
        }));
    let resp = modal.show(ctx, |ui| {
        let wanted: f32 = match dialog {
            Dialog::SiteEditor(_) | Dialog::Update(_) => 540.0,
            Dialog::HostKey { .. } | Dialog::HostKeyMismatch { .. } => 500.0,
            Dialog::Settings(_) => 520.0,
            Dialog::Export { .. } | Dialog::CloseChoice | Dialog::Vault(_) => 440.0,
            _ => 400.0,
        };
        ui.set_width(wanted.min(screen.width() - margin * 2.0).max(260.0));
        // An egui Area never offers more room than it had last frame, so a modal whose first
        // (sizing) frame came out short would stay clipped. Ask for last frame's content height.
        let max_height = (screen.height() - margin * 2.0 - 44.0).max(160.0);
        let height_id = egui::Id::new(("transfera-modal-height", kind));
        let last_height = ui.data(|d| d.get_temp::<f32>(height_id)).unwrap_or(0.0);
        let scroll = egui::ScrollArea::vertical()
            .max_height(max_height)
            .min_scrolled_height(last_height.min(max_height).max(64.0))
            .auto_shrink([false, true])
            .show(ui, |ui| {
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
                        let r =
                            text_field(ui, name, &t!("dialog.folder_name"), ui.available_width());
                        // Read Enter before re-focusing: `lost_focus()` is evaluated lazily.
                        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if !enter && ui.memory(|m| m.focused().is_none()) {
                            r.request_focus();
                        }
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
                        // Read Enter before re-focusing: `lost_focus()` is evaluated lazily.
                        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if !enter && ui.memory(|m| m.focused().is_none()) {
                            r.request_focus();
                        }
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
                    Dialog::Vault(v) => vault(ui, p, v),
                    Dialog::Update(u) => update(ui, p, u),
                    Dialog::GroupName { original, name } => {
                        let title = if original.is_some() {
                            t!("dialog.rename_group")
                        } else {
                            t!("dialog.new_group")
                        };
                        header(
                            ui,
                            p,
                            icons::FOLDER_SIMPLE_PLUS,
                            p.folder,
                            &title,
                            original.as_deref().unwrap_or_default(),
                        );
                        let r =
                            text_field(ui, name, &t!("dialog.group_name"), ui.available_width());
                        // Read Enter before re-focusing: `lost_focus()` is evaluated lazily.
                        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if !enter && ui.memory(|m| m.focused().is_none()) {
                            r.request_focus();
                        }
                        let valid =
                            !name.trim().is_empty() && original.as_deref() != Some(name.trim());
                        let confirm = if original.is_some() {
                            t!("action.rename")
                        } else {
                            t!("action.create")
                        };
                        buttons(ui, p, &confirm, valid, false, enter, || {
                            DialogOutcome::SaveGroup {
                                original: original.clone(),
                                name: name.trim().to_owned(),
                            }
                        })
                    }
                    Dialog::ConfirmDeleteGroup { name, sites } => {
                        header(
                            ui,
                            p,
                            icons::TRASH,
                            p.danger,
                            &t!("dialog.delete_group"),
                            name,
                        );
                        ui.label(
                            RichText::new(t!("dialog.delete_group_body", n = *sites))
                                .color(p.text_muted),
                        );
                        buttons(ui, p, &t!("action.delete"), true, true, false, || {
                            DialogOutcome::DeleteGroup(name.clone())
                        })
                    }
                    Dialog::CloseChoice => {
                        header(ui, p, icons::TRAY, p.accent, &t!("dialog.close_title"), "");
                        ui.add(
                            egui::Label::new(
                                RichText::new(t!("dialog.close_body")).color(p.text_muted),
                            )
                            .wrap(),
                        );
                        ui.add_space(18.0);
                        let mut out = DialogOutcome::None;
                        ui.allocate_ui_with_layout(
                            vec2(ui.available_width(), 36.0),
                            Layout::right_to_left(Align::Center),
                            |ui| {
                                if theme::primary_button(
                                    ui,
                                    p,
                                    format!("{}  {}", icons::TRAY, t!("dialog.close_to_tray")),
                                    true,
                                )
                                .clicked()
                                {
                                    out = DialogOutcome::CloseChoice { to_tray: true };
                                }
                                if theme::secondary_button(ui, p, t!("dialog.close_quit")).clicked()
                                {
                                    out = DialogOutcome::CloseChoice { to_tray: false };
                                }
                            },
                        );
                        out
                    }
                    Dialog::Export {
                        sites,
                        include_passwords,
                    } => {
                        header(
                            ui,
                            p,
                            icons::EXPORT,
                            p.accent,
                            &t!("dialog.export_title"),
                            &t!("dialog.export_subtitle", n = *sites),
                        );
                        ui.checkbox(include_passwords, t!("dialog.export_passwords"));
                        if *include_passwords {
                            ui.add_space(6.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!(
                                        "{}  {}",
                                        icons::WARNING,
                                        t!("dialog.export_passwords_warning")
                                    ))
                                    .color(p.warning),
                                )
                                .wrap(),
                            );
                        }
                        let include = *include_passwords;
                        buttons(
                            ui,
                            p,
                            &t!("dialog.export_save"),
                            *sites > 0,
                            false,
                            false,
                            || DialogOutcome::Export {
                                include_passwords: include,
                            },
                        )
                    }
                };
            });
        ui.data_mut(|d| d.insert_temp(height_id, scroll.content_size.y));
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
    // Second grid column: everything right of the labels.
    let field_w = (full - 128.0).max(140.0);

    // Protocol segmented control.
    field_label(ui, p, &t!("site.protocol"));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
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
            .min_size(vec2(
                ((full - 4.0 * (Protocol::REMOTE.len() - 1) as f32)
                    / Protocol::REMOTE.len() as f32)
                    .max(40.0),
                30.0,
            ));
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
            text_field(ui, &mut s.name, &t!("site.name_hint"), field_w);
            ui.end_row();

            if s.protocol == Protocol::S3 {
                field_label(ui, p, &t!("site.endpoint"));
                ui.horizontal(|ui| {
                    text_field(ui, &mut s.host, &t!("site.endpoint_hint"), field_w - 90.0);
                    port_field(ui, &mut s.port);
                });
                ui.end_row();
                field_label(ui, p, &t!("site.bucket"));
                text_field(ui, &mut s.bucket, "my-bucket", field_w);
                ui.end_row();
                field_label(ui, p, &t!("site.region"));
                text_field(ui, &mut s.region, "us-east-1", field_w);
                ui.end_row();
                field_label(ui, p, &t!("connect.access_key"));
                text_field(ui, &mut s.username, "", field_w);
                ui.end_row();
            } else {
                field_label(ui, p, &t!("site.host"));
                ui.horizontal(|ui| {
                    text_field(ui, &mut s.host, "example.com", field_w - 90.0);
                    port_field(ui, &mut s.port);
                });
                ui.end_row();
                field_label(ui, p, &t!("connect.user"));
                text_field(ui, &mut s.username, "", field_w);
                ui.end_row();
            }

            let pass_label = match s.protocol {
                Protocol::S3 => t!("connect.secret_key"),
                Protocol::Sftp | Protocol::Scp if !s.key_path.trim().is_empty() => {
                    t!("site.passphrase")
                }
                _ => t!("connect.password"),
            };
            field_label(ui, p, &pass_label);
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut ed.password)
                        .password(!ed.show_password)
                        .desired_width(field_w - 40.0)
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

            if matches!(s.protocol, Protocol::Sftp | Protocol::Scp) {
                field_label(ui, p, &t!("site.key"));
                ui.horizontal(|ui| {
                    text_field(ui, &mut s.key_path, &t!("site.key_hint"), field_w - 40.0);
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
            text_field(ui, &mut s.initial_path, hint, field_w);
            ui.end_row();

            field_label(ui, p, &t!("site.group"));
            ui.horizontal(|ui| {
                text_field(ui, &mut s.group, &t!("site.group_hint"), field_w - 40.0);
                let pick = theme::icon_button(
                    ui,
                    p,
                    icons::CARET_DOWN,
                    &t!("site.pick_group"),
                    !ed.groups.is_empty(),
                );
                egui::Popup::menu(&pick).show(|ui| {
                    ui.set_min_width(160.0);
                    if ui.button(t!("sidebar.no_group")).clicked() {
                        s.group.clear();
                    }
                    ui.separator();
                    for g in &ed.groups {
                        if ui.selectable_label(s.group == *g, g.as_str()).clicked() {
                            s.group = g.clone();
                        }
                    }
                });
            });
            ui.end_row();

            field_label(ui, p, &t!("site.color"));
            ui.horizontal_wrapped(|ui| {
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
    let mut out = DialogOutcome::None;
    let grid = |ui: &mut Ui, id: &str, add: &mut dyn FnMut(&mut Ui)| {
        egui::Grid::new(id)
            .num_columns(2)
            .spacing(vec2(16.0, 12.0))
            .min_col_width(150.0)
            .show(ui, |ui| add(ui));
    };

    theme::section_label(ui, p, &t!("settings.section_transfers"));
    ui.add_space(4.0);
    grid(ui, "settings-transfers", &mut |ui| {
        field_label(ui, p, &t!("settings.concurrency"));
        ui.horizontal_wrapped(|ui| {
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

        field_label(ui, p, &t!("settings.attempts"));
        ui.add(egui::Slider::new(&mut s.retry.max_attempts, 1..=20))
            .on_hover_text(t!("settings.attempts_hint"));
        ui.end_row();

        field_label(ui, p, &t!("settings.retry_delay"));
        ui.add(egui::Slider::new(&mut s.retry.delay_secs, 1..=60).suffix(" s"))
            .on_hover_text(t!("settings.retry_delay_hint"));
        ui.end_row();

        field_label(ui, p, &t!("settings.resume"));
        ui.checkbox(&mut s.retry.resume, t!("settings.resume_hint"));
        ui.end_row();
    });

    ui.add_space(12.0);
    theme::section_label(ui, p, &t!("settings.section_general"));
    ui.add_space(4.0);
    grid(ui, "settings-general", &mut |ui| {
        field_label(ui, p, &t!("settings.hidden"));
        ui.checkbox(&mut s.show_hidden, "");
        ui.end_row();

        field_label(ui, p, &t!("settings.close_to_tray"));
        ui.checkbox(&mut s.close_to_tray, t!("settings.close_to_tray_hint"));
        ui.end_row();

        if cfg!(windows) {
            field_label(ui, p, &t!("settings.default_app"));
            ui.vertical(|ui| {
                if theme::secondary_button(
                    ui,
                    p,
                    format!(
                        "{}  {}",
                        icons::LINK_SIMPLE,
                        t!("settings.default_app_button")
                    ),
                )
                .clicked()
                {
                    out = DialogOutcome::RegisterProtocols;
                }
                ui.add(
                    egui::Label::new(
                        RichText::new(t!("settings.default_app_hint"))
                            .size(11.0)
                            .color(p.text_faint),
                    )
                    .wrap(),
                );
            });
            ui.end_row();
        }
    });

    ui.add_space(12.0);
    theme::section_label(ui, p, &t!("settings.section_updates"));
    ui.add_space(4.0);
    grid(ui, "settings-updates", &mut |ui| {
        field_label(ui, p, &t!("settings.version"));
        ui.label(RichText::new(format!("v{}", env!("CARGO_PKG_VERSION"))).size(12.5));
        ui.end_row();

        field_label(ui, p, &t!("settings.check_updates"));
        ui.vertical(|ui| {
            ui.checkbox(&mut s.check_updates, t!("settings.check_updates_hint"));
            if theme::secondary_button(
                ui,
                p,
                format!("{}  {}", icons::ARROWS_CLOCKWISE, t!("settings.check_now")),
            )
            .clicked()
            {
                out = DialogOutcome::CheckUpdates;
            }
        });
        ui.end_row();
    });

    if transfera_core::secrets::store() == transfera_core::secrets::Store::Vault {
        use transfera_core::secrets::VaultState;
        ui.add_space(12.0);
        theme::section_label(ui, p, &t!("settings.section_portable"));
        ui.add_space(4.0);
        grid(ui, "settings-portable", &mut |ui| {
            field_label(ui, p, &t!("settings.data_folder"));
            ui.add(
                egui::Label::new(
                    RichText::new(transfera_core::config::config_dir().display().to_string())
                        .size(12.0)
                        .color(p.text_muted),
                )
                .wrap(),
            );
            ui.end_row();

            field_label(ui, p, &t!("settings.master_password"));
            let (label, mode) = match transfera_core::secrets::vault_state() {
                VaultState::Missing => (t!("vault.create_button"), VaultMode::Create),
                VaultState::Locked => (t!("vault.unlock_button"), VaultMode::Unlock),
                VaultState::Unlocked => (t!("vault.change_title"), VaultMode::Change),
            };
            if theme::secondary_button(ui, p, format!("{}  {label}", icons::LOCK_KEY)).clicked() {
                out = DialogOutcome::OpenVault(mode);
            }
            ui.end_row();
        });
    }

    let snapshot = s.clone();
    let save = buttons(ui, p, &t!("action.save"), true, false, false, || {
        DialogOutcome::ApplySettings(snapshot)
    });
    if matches!(out, DialogOutcome::None) {
        save
    } else {
        out
    }
}

/// Release notes are Markdown: show them as plain text without the markup noise.
fn plain_notes(md: &str) -> String {
    // Paragraphs and list items are hard-wrapped in the changelog: join their lines again.
    let mut blocks: Vec<String> = Vec::new();
    let mut joinable = false;
    for line in md.lines() {
        let t = line.trim();
        if t.is_empty() {
            joinable = false;
            continue;
        }
        let heading = t.starts_with('#');
        let text = t.trim_start_matches('#').trim_start();
        let text = match text.strip_prefix("- ").or_else(|| text.strip_prefix("* ")) {
            Some(item) => format!("\u{2022}  {item}"),
            None if joinable && !heading => {
                let last = blocks.last_mut().expect("joinable implies a block");
                last.push(' ');
                last.push_str(text);
                continue;
            }
            None => text.to_owned(),
        };
        if heading && !blocks.is_empty() {
            blocks.push(String::new());
        }
        blocks.push(text);
        joinable = !heading;
    }
    blocks.join("\n").replace("**", "").replace('`', "")
}

fn update(ui: &mut Ui, p: &Palette, u: &mut UpdateDialog) -> DialogOutcome {
    use crate::updater::{InstallKind, Version};
    header(
        ui,
        p,
        icons::ARROW_CIRCLE_UP,
        p.success,
        &t!("update.title"),
        // The arrow comes from the icon font: Inter has no U+2192.
        &format!(
            "Transfera v{}  {}  v{}",
            Version::current(),
            icons::ARROW_RIGHT,
            u.release.version
        ),
    );
    field_label(ui, p, &t!("update.whats_new"));
    egui::Frame::new()
        .fill(p.surface_alt)
        .corner_radius(10.0)
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("update-notes")
                .max_height(220.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    let notes = plain_notes(&u.release.notes);
                    let text = if notes.is_empty() {
                        t!("update.no_notes").to_string()
                    } else {
                        notes
                    };
                    ui.add(egui::Label::new(RichText::new(text).size(12.5)).wrap());
                });
        });

    let installing = u.progress.is_some();
    if let Some(progress) = &u.progress {
        ui.add_space(12.0);
        ui.label(
            RichText::new(t!(
                "update.downloading",
                pct = (progress.fraction() * 100.0).round() as u32
            ))
            .size(12.0)
            .color(p.text_muted),
        );
        ui.add_space(4.0);
        let w = ui.available_width();
        theme::progress_bar(ui, p, progress.fraction(), w, p.accent);
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(100));
    } else if u.busy && u.kind != InstallKind::Manual {
        ui.add_space(10.0);
        ui.add(
            egui::Label::new(
                RichText::new(format!("{}  {}", icons::INFO, t!("update.busy")))
                    .size(12.0)
                    .color(p.warning),
            )
            .wrap(),
        );
    }
    if let Some(e) = &u.error {
        ui.add_space(10.0);
        ui.add(
            egui::Label::new(RichText::new(format!("{}  {e}", icons::WARNING)).color(p.danger))
                .wrap(),
        );
    }
    if u.kind == InstallKind::Manual && !installing {
        ui.add_space(8.0);
        ui.add(
            egui::Label::new(
                RichText::new(t!("update.manual_hint"))
                    .size(11.5)
                    .color(p.text_faint),
            )
            .wrap(),
        );
    }

    ui.add_space(18.0);
    let mut out = DialogOutcome::None;
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 36.0),
        Layout::right_to_left(Align::Center),
        |ui| {
            let primary = match u.kind {
                InstallKind::Manual => {
                    format!("{}  {}", icons::DOWNLOAD_SIMPLE, t!("update.download"))
                }
                _ => format!("{}  {}", icons::ARROW_CIRCLE_UP, t!("update.install")),
            };
            if theme::primary_button(ui, p, primary, !installing).clicked() && !installing {
                out = match u.kind {
                    InstallKind::Manual => DialogOutcome::OpenPage(u.release.page.clone()),
                    _ => DialogOutcome::InstallUpdate,
                };
            }
            if !installing {
                if theme::secondary_button(ui, p, t!("update.later")).clicked()
                    || ui.input(|i| i.key_pressed(egui::Key::Escape))
                {
                    out = DialogOutcome::Close;
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    if ui
                        .link(
                            RichText::new(t!("update.skip"))
                                .size(12.0)
                                .color(p.text_muted),
                        )
                        .clicked()
                    {
                        out = DialogOutcome::SkipUpdate(u.release.version.to_string());
                    }
                    ui.add_space(8.0);
                    if ui
                        .link(
                            RichText::new(t!("update.notes_page"))
                                .size(12.0)
                                .color(p.text_muted),
                        )
                        .clicked()
                    {
                        out = DialogOutcome::OpenPage(u.release.page.clone());
                    }
                });
            }
        },
    );
    out
}

fn password_field(ui: &mut Ui, value: &mut String, show: bool) -> egui::Response {
    ui.add(
        egui::TextEdit::singleline(value)
            .password(!show)
            .desired_width(ui.available_width())
            .margin(egui::Margin::symmetric(8, 7)),
    )
}

/// Why a new master password cannot be accepted yet.
fn new_master_problem(v: &VaultDialog) -> Option<String> {
    if v.password.chars().count() < MIN_MASTER_LEN {
        Some(t!("vault.too_short", n = MIN_MASTER_LEN).to_string())
    } else if v.password != v.confirm {
        Some(t!("vault.mismatch").to_string())
    } else {
        None
    }
}

fn vault(ui: &mut Ui, p: &Palette, v: &mut VaultDialog) -> DialogOutcome {
    let (icon, title, subtitle) = match v.mode {
        VaultMode::Create => (
            icons::SHIELD_CHECK,
            t!("vault.create_title"),
            t!("vault.create_subtitle"),
        ),
        VaultMode::Unlock => (
            icons::LOCK_KEY,
            t!("vault.unlock_title"),
            t!("vault.unlock_subtitle"),
        ),
        VaultMode::Change => (
            icons::PASSWORD,
            t!("vault.change_title"),
            t!("vault.create_subtitle"),
        ),
    };
    header(ui, p, icon, p.accent, &title, &subtitle);
    if v.mode == VaultMode::Create {
        ui.add(
            egui::Label::new(
                RichText::new(t!("vault.create_body"))
                    .size(12.5)
                    .color(p.text_muted),
            )
            .wrap(),
        );
        ui.add_space(10.0);
    }

    let show = v.show;
    let mut enter = false;
    let mut first: Option<egui::Response> = None;
    let mut field = |ui: &mut Ui, label: &str, value: &mut String| {
        field_label(ui, p, label);
        let r = password_field(ui, value, show);
        // Read Enter before re-focusing: `lost_focus()` is evaluated lazily.
        enter |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        first.get_or_insert(r);
        ui.add_space(8.0);
    };
    match v.mode {
        VaultMode::Unlock => field(ui, &t!("vault.master"), &mut v.password),
        VaultMode::Create => {
            field(ui, &t!("vault.new"), &mut v.password);
            field(ui, &t!("vault.confirm"), &mut v.confirm);
        }
        VaultMode::Change => {
            field(ui, &t!("vault.current"), &mut v.current);
            field(ui, &t!("vault.new"), &mut v.password);
            field(ui, &t!("vault.confirm"), &mut v.confirm);
        }
    }
    if let Some(r) = first
        && !enter
        && ui.memory(|m| m.focused().is_none())
    {
        r.request_focus();
    }
    ui.checkbox(&mut v.show, t!("vault.show"));

    let problem = match v.mode {
        VaultMode::Unlock => None,
        _ => new_master_problem(v),
    };
    let valid = match v.mode {
        VaultMode::Unlock => !v.password.is_empty(),
        VaultMode::Create => problem.is_none(),
        VaultMode::Change => problem.is_none() && !v.current.is_empty(),
    };
    // Validation hints appear only once the user is typing the confirmation.
    let message = match (&v.error, problem) {
        (Some(e), _) => Some((e.clone(), p.danger)),
        (None, Some(m)) if !v.confirm.is_empty() => Some((m, p.warning)),
        _ => None,
    };
    if let Some((msg, color)) = message {
        ui.add_space(6.0);
        ui.add(
            egui::Label::new(RichText::new(format!("{}  {msg}", icons::WARNING)).color(color))
                .wrap(),
        );
    }
    if v.mode != VaultMode::Unlock {
        ui.add_space(6.0);
        ui.add(
            egui::Label::new(
                RichText::new(t!("vault.no_recovery"))
                    .size(11.0)
                    .color(p.text_faint),
            )
            .wrap(),
        );
    }

    ui.add_space(18.0);
    let mut out = DialogOutcome::None;
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 36.0),
        Layout::right_to_left(Align::Center),
        |ui| {
            let confirm = match v.mode {
                VaultMode::Create => t!("vault.create_button"),
                VaultMode::Unlock => t!("vault.unlock_button"),
                VaultMode::Change => t!("vault.change_button"),
            };
            let clicked = theme::primary_button(ui, p, confirm, valid).clicked();
            if (clicked || enter) && valid {
                out = match v.mode {
                    VaultMode::Create => DialogOutcome::VaultCreate(v.password.clone()),
                    VaultMode::Unlock => DialogOutcome::VaultUnlock(v.password.clone()),
                    VaultMode::Change => DialogOutcome::VaultChange {
                        current: v.current.clone(),
                        new: v.password.clone(),
                    },
                };
            } else {
                let cancel = match v.mode {
                    VaultMode::Change => t!("action.cancel"),
                    _ => t!("vault.later"),
                };
                if theme::secondary_button(ui, p, cancel).clicked()
                    || ui.input(|i| i.key_pressed(egui::Key::Escape))
                {
                    out = DialogOutcome::Close;
                }
            }
        },
    );
    out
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

#[cfg(test)]
mod tests {
    use super::plain_notes;

    #[test]
    fn release_notes_are_unwrapped() {
        let md = "### Added\n\n- **Portable mode**: the zip ships a\n  `portable.txt` marker.\n- Vault\n\n### Fixed\n\n- Dialogs\n  were clipped.";
        assert_eq!(
            plain_notes(md),
            "Added\n\u{2022}  Portable mode: the zip ships a portable.txt marker.\n\u{2022}  Vault\n\nFixed\n\u{2022}  Dialogs were clipped."
        );
    }
}
