mod app;
mod audio_player;
mod editor_ui;
mod export_ui;
mod preview_worker;
mod recorder_ui;
mod theme;

use anyhow::Result;

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("RushCut — Rust Screen Recorder & Cap-Style Video Studio")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([1080.0, 700.0]),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };

    eframe::run_native(
        "RushCut",
        options,
        Box::new(|cc| {
            theme::apply_studio_theme(&cc.egui_ctx);
            Ok(Box::new(app::RushCutApp::new()))
        }),
    )
    .map_err(|e| anyhow::anyhow!("eframe error: {}", e))
}
