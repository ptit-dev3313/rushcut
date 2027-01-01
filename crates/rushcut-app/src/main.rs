// A windowed program: no console window behind the app. `cargo run` keeps its console.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod audio_player;
mod editor_ui;
mod export_ui;
mod history;
mod home_ui;
mod options_ui;
mod preview_worker;
mod project_ops;
mod recorder_ui;
mod settings;
mod shortcuts;
mod theme;
#[cfg(test)]
mod ui_tests;
mod updater;
mod waveform;
mod window_mode;

use anyhow::Result;

/// Hides the graphics card list and harmless driver warnings, such as present modes that recent
/// drivers offer and it doesn't know. Setting `RUST_LOG` replaces this.
const DEFAULT_LOG: &str = "info,egui_wgpu=warn,wgpu_hal=error";

fn main() -> Result<()> {
    // First: the installer also starts the app for its own steps, and then it exits here.
    // Updates are installed by `Updater` only, which checks that no other window is open.
    velopack::VelopackApp::build()
        .set_auto_apply_on_startup(false)
        .run();
    start_log();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("RushCut")
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png"))
                    .expect("valid embedded icon"),
            )
            .with_inner_size(window_mode::FULL_SIZE)
            .with_min_inner_size(window_mode::FULL_MIN),
        renderer: eframe::Renderer::Wgpu,
        // eframe draws a frame on the window's thread for every mouse step of a window move.
        // Waiting for vsync there makes the window stutter behind the mouse.
        wgpu_options: eframe::egui_wgpu::WgpuConfiguration {
            present_mode: eframe::wgpu::PresentMode::AutoNoVsync,
            ..Default::default()
        },
        ..Default::default()
    };

    eframe::run_native(
        "RushCut",
        options,
        Box::new(|cc| {
            theme::apply_studio_theme(&cc.egui_ctx);
            let settings = settings::AppSettings::load(settings::AppSettings::default_file());
            // `rushcut-app <file.rushcut>` opens that project, e.g. from "Open with".
            let project = std::env::args_os().nth(1).map(std::path::PathBuf::from);
            let mut app = app::RushCutApp::new(&cc.egui_ctx, settings, project);
            app.hotkey_enabled = true;
            app.updater = updater::Updater::start();
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| anyhow::anyhow!("eframe error: {}", e))
}

/// Logs to the console in debug builds, and else to `rushcut.log` beside the settings, with the
/// reason of a crash. The file only covers the last run.
fn start_log() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(DEFAULT_LOG));
    let log = tracing_subscriber::fmt().with_env_filter(filter);
    if cfg!(debug_assertions) {
        return log.init();
    }
    let path = settings::AppSettings::default_file().with_file_name("rushcut.log");
    let _ = std::fs::create_dir_all(path.parent().unwrap_or(&path));
    if let Ok(file) = std::fs::File::create(&path) {
        log.with_ansi(false)
            .with_writer(std::sync::Mutex::new(file))
            .init();
        std::panic::set_hook(Box::new(|info| tracing::error!("{info}")));
    }
}
