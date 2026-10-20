//! System tray icon: lets Transfera keep running (and transferring) with its window hidden.

use std::sync::mpsc;

use rust_i18n::t;
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

/// What the user picked in the tray.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    Show,
    TogglePause,
    Quit,
}

pub struct Tray {
    icon: TrayIcon,
    rx: mpsc::Receiver<TrayCommand>,
    show: MenuItem,
    pause: MenuItem,
    quit: MenuItem,
    /// Last values pushed to the OS, to avoid redundant updates every frame.
    state: (String, bool, String),
}

impl Tray {
    /// Creates the tray icon. Returns `None` where the platform offers no tray.
    pub fn new(ctx: &egui::Context) -> Option<Self> {
        let show = MenuItem::new(t!("tray.show"), true, None);
        let pause = MenuItem::new(t!("transfers.pause"), true, None);
        let quit = MenuItem::new(t!("tray.quit"), true, None);
        let menu = Menu::new();
        menu.append_items(&[&show, &pause, &PredefinedMenuItem::separator(), &quit])
            .ok()?;

        let size = 64;
        let icon = tray_icon::Icon::from_rgba(crate::icon::render(size), size, size).ok()?;
        let tray = TrayIconBuilder::new()
            .with_icon(icon)
            .with_tooltip("Transfera")
            .with_title("Transfera")
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build();
        let icon = match tray {
            Ok(t) => t,
            Err(e) => {
                tracing::warn!("system tray unavailable: {e}");
                return None;
            }
        };

        // Handlers run on the platform's event thread: forward to the UI and wake it up
        // (the window may be hidden, so nothing else would make it run).
        let (tx, rx) = mpsc::channel();
        let ids: [(MenuId, TrayCommand); 3] = [
            (show.id().clone(), TrayCommand::Show),
            (pause.id().clone(), TrayCommand::TogglePause),
            (quit.id().clone(), TrayCommand::Quit),
        ];
        let menu_tx = tx.clone();
        let menu_ctx = ctx.clone();
        MenuEvent::set_event_handler(Some(move |ev: MenuEvent| {
            if let Some((_, cmd)) = ids.iter().find(|(id, _)| *id == ev.id) {
                let _ = menu_tx.send(*cmd);
                menu_ctx.request_repaint();
            }
        }));
        let click_ctx = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |ev: TrayIconEvent| {
            let open = matches!(
                ev,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } | TrayIconEvent::DoubleClick { .. }
            );
            if open {
                let _ = tx.send(TrayCommand::Show);
                click_ctx.request_repaint();
            }
        }));

        Some(Self {
            icon,
            rx,
            show,
            pause,
            quit,
            state: (String::new(), false, String::new()),
        })
    }

    pub fn poll(&self) -> Vec<TrayCommand> {
        self.rx.try_iter().collect()
    }

    /// Refreshes the tooltip, the pause label and the menu language.
    pub fn update(&mut self, tooltip: &str, paused: bool) {
        let lang = rust_i18n::locale().to_string();
        let next = (tooltip.to_owned(), paused, lang);
        if next == self.state {
            return;
        }
        let _ = self.icon.set_tooltip(Some(tooltip));
        self.pause.set_text(if paused {
            t!("transfers.resume")
        } else {
            t!("transfers.pause")
        });
        if next.2 != self.state.2 {
            self.show.set_text(t!("tray.show"));
            self.quit.set_text(t!("tray.quit"));
        }
        self.state = next;
    }
}
