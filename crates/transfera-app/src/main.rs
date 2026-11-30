//! Transfera — a modern, cross-platform file transfer client.

// Hide the console window on Windows release builds.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

rust_i18n::i18n!("locales", fallback = "en");

mod app;
mod bridge;
mod format;
mod icon;
mod instance;
mod protocols;
mod session;
mod settings;
mod theme;
mod tray;
mod ui;
mod updater;

use transfera_core::config::Location;

fn main() -> eframe::Result {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,russh=warn,suppaftp=warn".into()),
        )
        .init();

    // Portable copy: the `data` folder next to the executable is created on first launch.
    if let Location::Portable(dir) = transfera_core::config::location()
        && let Err(e) = std::fs::create_dir_all(&dir)
    {
        tracing::error!(
            "cannot create the portable data folder {}: {e}",
            dir.display()
        );
    }

    // A portable copy that just replaced itself waits for the old process first.
    let args: Vec<String> = std::env::args().skip(1).collect();
    updater::finish_update(&args);

    let launch = protocols::Launch::from_args(args);
    let request = match &launch.url {
        Some(url) => instance::Request::Open(url.clone()),
        None => instance::Request::Show,
    };
    // A second launch (e.g. an sftp:// link) is handed to the running instance.
    let instance = match instance::acquire(&transfera_core::config::config_dir(), &request) {
        instance::Startup::Primary(listener) => listener,
        instance::Startup::Forwarded => return Ok(()),
    };

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Transfera")
            .with_app_id("transfera")
            .with_inner_size([1320.0, 840.0])
            .with_min_inner_size([720.0, 520.0])
            .with_visible(!launch.hidden)
            .with_icon(icon::icon_data()),
        persist_window: true,
        // With an explicit config dir (portable installs, tests) the UI state lives there too.
        persistence_path: match transfera_core::config::location() {
            Location::User(_) => None,
            other => Some(other.dir().join("ui.ron")),
        },
        ..Default::default()
    };
    eframe::run_native(
        "Transfera",
        options,
        Box::new(move |cc| Ok(Box::new(app::TransferaApp::new(cc, launch, instance)))),
    )
}
