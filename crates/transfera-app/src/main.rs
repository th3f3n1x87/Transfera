//! Transfera — a modern, cross-platform file transfer client.

// Hide the console window on Windows release builds.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

rust_i18n::i18n!("locales", fallback = "en");

mod app;
mod bridge;
mod format;
mod icon;
mod settings;
mod theme;
mod ui;

fn main() -> eframe::Result {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,russh=warn,suppaftp=warn".into()),
        )
        .init();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Transfera")
            .with_app_id("transfera")
            .with_inner_size([1320.0, 840.0])
            .with_min_inner_size([980.0, 620.0])
            .with_icon(icon::icon_data()),
        persist_window: true,
        ..Default::default()
    };
    eframe::run_native(
        "Transfera",
        options,
        Box::new(|cc| Ok(Box::new(app::TransferaApp::new(cc)))),
    )
}
