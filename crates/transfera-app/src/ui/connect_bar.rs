//! Top bar: quick connect form and live connection status.

use egui::{Align, Layout, RichText, Stroke, Ui, vec2};
use egui_phosphor::regular as icons;
use rust_i18n::t;
use transfera_core::{Protocol, Site};

use crate::theme::{self, Palette};

pub enum ConnectAction {
    Connect(Site),
    Disconnect,
    SaveSite(Site),
    Cancel,
}

pub struct ConnectBar {
    pub protocol: Protocol,
    pub host: String,
    pub port: String,
    pub user: String,
    pub password: String,
}

impl Default for ConnectBar {
    fn default() -> Self {
        Self {
            protocol: Protocol::Sftp,
            host: String::new(),
            port: String::new(),
            user: String::new(),
            password: String::new(),
        }
    }
}

/// Live connection state shown on the right.
pub struct Status<'a> {
    pub site: Option<&'a Site>,
    pub connecting: Option<&'a Site>,
    pub saved: bool,
}

impl ConnectBar {
    /// Builds a site from the form. `host` may be a full URL (`sftp://user@host:port/path`).
    pub fn to_site(&self) -> Result<Site, String> {
        let host = self.host.trim();
        let mut site = if host.contains("://") {
            Site::parse_url(host).map_err(|e| e.to_string())?
        } else {
            let mut s = Site::new(self.protocol, host);
            if self.protocol == Protocol::S3 {
                s.bucket = host.to_owned();
                s.host.clear();
            }
            s
        };
        if !self.port.trim().is_empty() {
            site.port = self
                .port
                .trim()
                .parse()
                .map_err(|_| t!("connect.bad_port").to_string())?;
        }
        if !self.user.trim().is_empty() {
            site.username = self.user.trim().to_owned();
        }
        if !self.password.is_empty() {
            site.password = Some(self.password.clone());
        }
        if site.protocol == Protocol::Ftps && site.port == 990 {
            site.implicit_tls = true;
        }
        site.validate().map_err(|e| e.to_string())?;
        Ok(site)
    }

    pub fn ui(&mut self, ui: &mut Ui, p: &Palette, status: Status<'_>) -> Vec<ConnectAction> {
        let mut actions = Vec::new();
        let avail = ui.available_width();
        let has_status = status.connecting.is_some() || status.site.is_some();
        // Room for the status chip and its buttons when they share the row.
        let status_w = if has_status { 400.0 } else { 0.0 };
        let two_rows = has_status && avail - status_w < 560.0;
        let capsule_w = if two_rows || !has_status {
            avail
        } else {
            avail - status_w
        }
        .min(820.0);

        if two_rows {
            self.capsule(ui, p, capsule_w, &status, &mut actions);
            error_label(ui, p);
            ui.add_space(6.0);
            ui.allocate_ui_with_layout(
                vec2(avail, 36.0),
                Layout::right_to_left(Align::Center),
                |ui| status_area(ui, p, &status, &mut actions),
            );
        } else {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                self.capsule(ui, p, capsule_w, &status, &mut actions);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    status_area(ui, p, &status, &mut actions);
                    error_label(ui, p);
                });
            });
        }
        actions
    }

    /// Quick-connect "capsule" fitted into `width`; wraps onto two lines when narrow.
    fn capsule(
        &mut self,
        ui: &mut Ui,
        p: &Palette,
        width: f32,
        status: &Status<'_>,
        actions: &mut Vec<ConnectAction>,
    ) {
        // Fixed parts: protocol picker, port, connect button, dividers and margins.
        let fixed = 96.0 + 58.0 + 120.0 + 40.0;
        let flexible = width - fixed;
        let wrap = flexible < 240.0;
        egui::Frame::new()
            .fill(p.surface)
            .stroke(Stroke::new(1.0, p.border))
            .corner_radius(10.0)
            .inner_margin(egui::Margin::symmetric(4, 3))
            .show(ui, |ui| {
                ui.set_max_width(width);
                let mut submit = false;
                if wrap {
                    let line = width - 16.0;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        self.protocol_picker(ui, p);
                        divider(ui, p);
                        let host_w = (line - 96.0 - 58.0).max(60.0);
                        submit |= self.host_field(ui, host_w);
                        divider(ui, p);
                        self.port_field(ui);
                    });
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        let half = ((line - 124.0) / 2.0).max(50.0);
                        self.user_field(ui, half);
                        divider(ui, p);
                        submit |= self.password_field(ui, half);
                        ui.add_space(4.0);
                        self.connect_button(ui, p, status, submit, actions);
                    });
                } else {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        self.protocol_picker(ui, p);
                        divider(ui, p);
                        let host_w = (flexible * 0.44).clamp(90.0, 260.0);
                        let cred_w = ((flexible - host_w) / 2.0).clamp(60.0, 140.0);
                        submit |= self.host_field(ui, host_w);
                        divider(ui, p);
                        self.port_field(ui);
                        divider(ui, p);
                        self.user_field(ui, cred_w);
                        divider(ui, p);
                        submit |= self.password_field(ui, cred_w);
                        ui.add_space(4.0);
                        self.connect_button(ui, p, status, submit, actions);
                    });
                }
            });
    }

    fn protocol_picker(&mut self, ui: &mut Ui, p: &Palette) {
        egui::ComboBox::from_id_salt("qc-proto")
            .selected_text(
                RichText::new(self.protocol.label())
                    .font(theme::semibold(12.5))
                    .color(p.accent),
            )
            .width(78.0)
            .show_ui(ui, |ui| {
                for proto in Protocol::REMOTE {
                    ui.selectable_value(&mut self.protocol, proto, proto.label());
                }
            });
    }

    /// Returns `true` when Enter was pressed in the field.
    fn host_field(&mut self, ui: &mut Ui, width: f32) -> bool {
        let hint = if self.protocol == Protocol::S3 {
            t!("connect.bucket_hint")
        } else {
            t!("connect.host_hint")
        };
        let r = ui.add(input(&mut self.host, &hint, width));
        r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
    }

    fn port_field(&mut self, ui: &mut Ui) {
        let port_hint = self.protocol.default_port().to_string();
        ui.add(input(&mut self.port, &port_hint, 44.0));
    }

    fn user_field(&mut self, ui: &mut Ui, width: f32) {
        let user_hint = if self.protocol == Protocol::S3 {
            t!("connect.access_key")
        } else {
            t!("connect.user")
        };
        ui.add(input(&mut self.user, &user_hint, width));
    }

    fn password_field(&mut self, ui: &mut Ui, width: f32) -> bool {
        let pass_hint = if self.protocol == Protocol::S3 {
            t!("connect.secret_key")
        } else {
            t!("connect.password")
        };
        let r = ui.add(input(&mut self.password, &pass_hint, width).password(true));
        r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
    }

    fn connect_button(
        &mut self,
        ui: &mut Ui,
        p: &Palette,
        status: &Status<'_>,
        enter: bool,
        actions: &mut Vec<ConnectAction>,
    ) {
        let busy = status.connecting.is_some();
        let label = format!("{}  {}", icons::PLUGS_CONNECTED, t!("action.connect"));
        if (theme::primary_button(ui, p, label, !busy && !self.host.trim().is_empty()).clicked()
            || enter)
            && !busy
        {
            match self.to_site() {
                Ok(site) => actions.push(ConnectAction::Connect(site)),
                Err(e) => {
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(egui::Id::new("qc-error"), e));
                }
            }
        }
    }
}

fn error_label(ui: &mut Ui, p: &Palette) {
    if let Some(err) = ui
        .ctx()
        .data(|d| d.get_temp::<String>(egui::Id::new("qc-error")))
    {
        ui.add(
            egui::Label::new(
                RichText::new(format!("{} {}", icons::WARNING_CIRCLE, err))
                    .color(p.danger)
                    .size(12.0),
            )
            .truncate(),
        );
        if ui.input(|i| i.pointer.any_click()) {
            ui.ctx()
                .data_mut(|d| d.remove::<String>(egui::Id::new("qc-error")));
        }
    }
}

/// Connection status chip and its buttons, laid out right-to-left.
fn status_area(ui: &mut Ui, p: &Palette, status: &Status<'_>, actions: &mut Vec<ConnectAction>) {
    if let Some(site) = status.connecting {
        if theme::secondary_button(ui, p, t!("action.cancel")).clicked() {
            actions.push(ConnectAction::Cancel);
        }
        status_chip(ui, p, site, false);
    } else if let Some(site) = status.site {
        if theme::secondary_button(
            ui,
            p,
            format!("{}  {}", icons::SIGN_OUT, t!("action.disconnect")),
        )
        .clicked()
        {
            actions.push(ConnectAction::Disconnect);
        }
        if !status.saved
            && theme::icon_button(ui, p, icons::FLOPPY_DISK, &t!("connect.save_site"), true)
                .clicked()
        {
            actions.push(ConnectAction::SaveSite(site.clone()));
        }
        status_chip(ui, p, site, true);
    }
}

fn input<'a>(text: &'a mut String, hint: &str, width: f32) -> egui::TextEdit<'a> {
    egui::TextEdit::singleline(text)
        .hint_text(hint)
        .frame(egui::Frame::NONE)
        .margin(egui::Margin::symmetric(6, 6))
        .desired_width(width)
}

fn divider(ui: &mut Ui, p: &Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(1.0, 20.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 0.0, p.border);
}

fn status_chip(ui: &mut Ui, p: &Palette, site: &Site, connected: bool) {
    egui::Frame::new()
        .fill(if connected {
            Palette::tint(p.success, 22)
        } else {
            Palette::tint(p.warning, 22)
        })
        .corner_radius(10.0)
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                if connected {
                    let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), egui::Sense::hover());
                    ui.painter().circle_filled(r.center(), 4.0, p.success);
                } else {
                    ui.add(egui::Spinner::new().size(12.0).color(p.warning));
                }
                ui.scope(|ui| {
                    ui.set_max_width(170.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(site.display_name()).font(theme::semibold(12.5)),
                        )
                        .truncate(),
                    );
                });
                theme::badge(ui, site.protocol.label(), p.accent);
                if site.protocol.default_port() != site.port && site.port != 0 {
                    ui.label(
                        RichText::new(format!(":{}", site.port))
                            .size(11.5)
                            .color(p.text_muted),
                    );
                }
                if matches!(
                    site.protocol,
                    transfera_core::Protocol::Sftp
                        | transfera_core::Protocol::Scp
                        | transfera_core::Protocol::Ftps
                ) || site.use_tls
                    && matches!(
                        site.protocol,
                        transfera_core::Protocol::WebDav | transfera_core::Protocol::S3
                    )
                {
                    ui.label(RichText::new(icons::LOCK_SIMPLE).color(p.success))
                        .on_hover_text(t!("connect.encrypted"));
                }
            });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_site_from_form() {
        let bar = ConnectBar {
            protocol: Protocol::Ftp,
            host: "ftp.example.com".into(),
            port: "2121".into(),
            user: "bob".into(),
            password: "pw".into(),
        };
        let s = bar.to_site().unwrap();
        assert_eq!(
            (s.protocol, s.port, s.username.as_str()),
            (Protocol::Ftp, 2121, "bob")
        );
        assert_eq!(s.password.as_deref(), Some("pw"));

        let bar = ConnectBar {
            host: "sftp://alice@h:2222".into(),
            ..Default::default()
        };
        let s = bar.to_site().unwrap();
        assert_eq!((s.username.as_str(), s.port), ("alice", 2222));

        let bar = ConnectBar {
            host: "h".into(),
            port: "x".into(),
            ..Default::default()
        };
        assert!(bar.to_site().is_err());
    }
}
