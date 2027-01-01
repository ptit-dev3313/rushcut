use crate::app::RushCutApp;
use crate::project_ops::open_folder;
use crate::theme;
use crossbeam_channel::unbounded;
use egui::{Color32, ProgressBar, RichText, ScrollArea};
use rushcut_core::{versioned_export, ExportPreset};
use rushcut_render::{export_project, ExportJob, ExportProgress};
use std::sync::atomic::Ordering;
use std::thread;

const CARD_WIDTH: f32 = 640.0;

pub fn show(ctx: &egui::Context, app: &mut RushCutApp) {
    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(theme::BG_BASE)
                .inner_margin(egui::Margin::same(20)),
        )
        .show(ctx, |ui| {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                let width = CARD_WIDTH.min(ui.available_width());
                let side = (ui.available_width() - width) / 2.0;
                ui.horizontal(|ui| {
                    ui.add_space(side);
                    ui.vertical(|ui| {
                        ui.set_width(width);
                        theme::studio_card(ui, |ui| export_card(ui, app));
                    });
                });
            });
        });
}

fn export_card(ui: &mut egui::Ui, app: &mut RushCutApp) {
    ui.heading("Video file");
    ui.add_space(8.0);

    ui.label(RichText::new("Format").strong());
    for &preset in ExportPreset::all() {
        ui.radio_value(&mut app.project.export_preset, preset, preset.label());
    }

    ui.add_space(12.0);
    ui.horizontal(|ui| {
        ui.label("Save to");
        let mut p_str = app.export_output_path.to_string_lossy().to_string();
        let field = egui::TextEdit::singleline(&mut p_str)
            .desired_width(ui.available_width() - 110.0)
            .margin(egui::Margin::symmetric(8, 5));
        let field = ui.add(field);
        if field.changed() {
            app.export_output_path = p_str.into();
        }
        // Shows the number once the name is typed.
        if field.lost_focus() {
            app.export_output_path = versioned_export(&app.export_output_path);
        }
        if ui.button("Browse…").clicked() {
            if let Some(p) = rfd::FileDialog::new()
                .set_directory(app.export_output_path.parent().unwrap_or(std::path::Path::new("")))
                .set_file_name(app.export_output_path.file_name().unwrap_or_default().to_string_lossy())
                .add_filter("MP4 Video", &["mp4"])
                .save_file()
            {
                app.export_output_path = versioned_export(&p);
            }
        }
    });

    ui.add_space(12.0);
    let exporting = app.export_rx.is_some();
    if exporting {
        if ui
            .add(
                egui::Button::new(RichText::new("Cancel export").color(Color32::WHITE))
                    .fill(theme::ACCENT_RECORD),
            )
            .clicked()
        {
            app.export_cancel.store(true, Ordering::SeqCst);
        }
    } else {
        let btn = theme::filled_button("Export video", theme::ACCENT_INDIGO);
        let empty = app.project.timeline.total_duration_sec() <= 0.05;
        if ui
            .add_enabled_ui(!empty, |ui| theme::wide_button(ui, btn, 40.0))
            .inner
            .on_disabled_hover_text("The timeline is empty")
            .clicked()
        {
            start_export(app);
        }
    }

    if let Some(ref prog) = app.export_progress {
        ui.add_space(10.0);
        ui.add(
            ProgressBar::new(prog.progress)
                .show_percentage()
                .animate(!prog.done),
        );
        let finished = app.last_exported_file.as_ref().filter(|_| prog.done && prog.error.is_none());
        let stage = match finished.and_then(|f| f.file_name()) {
            Some(name) => format!("Exported {}", name.to_string_lossy()),
            None => prog.stage.clone(),
        };
        ui.label(RichText::new(stage).size(12.0));
        if let Some(ref err) = prog.error {
            ui.label(RichText::new(err).color(theme::ACCENT_RECORD));
        }
        if let Some(dir) = finished.and_then(|f| f.parent()) {
            if theme::wide_button(ui, egui::Button::new("Show in folder"), 32.0).clicked() {
                open_folder(dir);
            }
        }
    }
}

fn start_export(app: &mut RushCutApp) {
    app.export_output_path = versioned_export(&app.export_output_path);
    let (tx, rx) = unbounded::<ExportProgress>();
    app.export_cancel.store(false, Ordering::SeqCst);
    let cancel = app.export_cancel.clone();
    let job = ExportJob {
        project: app.project.clone(),
        output_path: app.export_output_path.clone(),
    };

    app.export_rx = Some(rx);
    app.export_progress = Some(ExportProgress {
        stage: "Starting export...".into(),
        progress: 0.0,
        current_frame: 0,
        total_frames: 1,
        done: false,
        error: None,
        output_path: None,
    });

    thread::spawn(move || {
        if let Err(e) = export_project(job, tx.clone(), cancel) {
            let _ = tx.send(ExportProgress {
                stage: "Export failed".into(),
                progress: 0.0,
                current_frame: 0,
                total_frames: 1,
                done: true,
                error: Some(e.to_string()),
                output_path: None,
            });
        }
    });
}
