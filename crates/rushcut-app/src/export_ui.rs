use crate::app::{RushCutApp, UploadEvent};
use crate::project_ops::open_folder;
use crate::theme;
use crossbeam_channel::unbounded;
use egui::{Color32, ProgressBar, RichText, ScrollArea};
use rushcut_core::ExportPreset;
use rushcut_render::{export_project, ExportJob, ExportProgress};
use rushcut_youtube::{upload_video_resumable, PrivacyStatus};
use std::sync::atomic::Ordering;
use std::thread;

pub fn show(ctx: &egui::Context, app: &mut RushCutApp) {
    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(theme::BG_BASE)
                .inner_margin(egui::Margin::same(20)),
        )
        .show(ctx, |ui| {
            ScrollArea::vertical().show(ui, |ui| {
                ui.columns(2, |cols| {
                    // LEFT COLUMN: Local YouTube-Optimized MP4 Export
                    theme::studio_card(&mut cols[0], |ui| {
                    ui.heading("Video file");
                    ui.add_space(8.0);

                    ui.label(RichText::new("Format").strong());
                    for &preset in ExportPreset::all() {
                        ui.radio_value(&mut app.project.export_preset, preset, preset.label());
                    }

                    ui.add_space(8.0);
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label("Save to");
                        let mut p_str = app.export_output_path.to_string_lossy().to_string();
                        let field = egui::TextEdit::singleline(&mut p_str)
                            .desired_width(ui.available_width() - 110.0)
                            .margin(egui::Margin::symmetric(8, 5));
                        if ui.add(field).changed() {
                            app.export_output_path = p_str.into();
                        }
                        if ui.button("Browse…").clicked() {
                            if let Some(p) = rfd::FileDialog::new()
                                .set_directory(app.export_output_path.parent().unwrap_or(std::path::Path::new("")))
                                .set_file_name(app.export_output_path.file_name().unwrap_or_default().to_string_lossy())
                                .add_filter("MP4 Video", &["mp4"])
                                .save_file()
                            {
                                app.export_output_path = p;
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
                        let just_exported = app.last_exported_file.as_ref() == Some(&app.export_output_path);
                        if !just_exported && app.export_output_path.exists() {
                            theme::hint(ui, "This file exists and will be replaced.");
                        }
                    }

                    if let Some(ref prog) = app.export_progress {
                        ui.add_space(10.0);
                        ui.add(
                            ProgressBar::new(prog.progress)
                                .show_percentage()
                                .animate(!prog.done),
                        );
                        ui.label(RichText::new(&prog.stage).size(12.0));
                        if let Some(ref err) = prog.error {
                            ui.label(RichText::new(err).color(theme::ACCENT_RECORD));
                        }
                        let finished = app.last_exported_file.as_ref().filter(|_| prog.done);
                        if let Some(dir) = finished.and_then(|f| f.parent()) {
                            if theme::wide_button(ui, egui::Button::new("Show in folder"), 32.0).clicked() {
                                open_folder(dir);
                            }
                        }
                    }
                });

                // RIGHT COLUMN: Direct YouTube Data API v3 Upload
                theme::studio_card(&mut cols[1], |ui| {
                    ui.heading("YouTube");
                    ui.add_space(8.0);

                    egui::CollapsingHeader::new(if app.yt_connected {
                        "YouTube account connected"
                    } else {
                        "Connect a YouTube account"
                    })
                    .default_open(!app.yt_connected)
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("Paste the OAuth client ID and secret of your Google Cloud desktop app.")
                                .size(11.5)
                                .color(theme::TEXT_MUTED),
                        );
                        ui.horizontal(|ui| {
                            ui.label("Client ID:");
                            text_field(ui, &mut app.yt_creds.client_id);
                        });
                        ui.horizontal(|ui| {
                            ui.label("Secret:    ");
                            ui.add(
                                egui::TextEdit::singleline(&mut app.yt_creds.client_secret)
                                    .desired_width(f32::INFINITY)
                                    .margin(egui::Margin::symmetric(8, 5))
                                    .password(true),
                            );
                        });
                        ui.horizontal(|ui| {
                            if ui.button("Connect in browser").clicked() {
                                if let Some(ref auth) = app.yt_auth {
                                    match auth.authorize_interactive(&app.yt_creds) {
                                        Ok(_) => {
                                            app.yt_connected = true;
                                            app.set_status(
                                                "Connected to YouTube!",
                                                theme::ACCENT_EMERALD,
                                            );
                                        }
                                        Err(e) => app.set_status(
                                            format!("OAuth error: {}", e),
                                            theme::ACCENT_RECORD,
                                        ),
                                    }
                                }
                            }
                            if app.yt_connected && ui.button("Sign out").clicked() {
                                if let Some(ref auth) = app.yt_auth {
                                    auth.sign_out();
                                }
                                app.yt_connected = false;
                            }
                        });
                    });

                    ui.add_space(10.0);
                    ui.label(RichText::new("Title").strong());
                    text_field(ui, &mut app.yt_meta.title);

                    ui.label(RichText::new("Description").strong());
                    ui.text_edit_multiline(&mut app.yt_meta.description);

                    ui.label(RichText::new("Tags (comma-separated)").strong());
                    text_field(ui, &mut app.yt_tags_input);

                    ui.horizontal(|ui| {
                        ui.label("Visibility:");
                        ui.radio_value(&mut app.yt_meta.privacy, PrivacyStatus::Private, "Private");
                        ui.radio_value(&mut app.yt_meta.privacy, PrivacyStatus::Unlisted, "Unlisted");
                        ui.radio_value(&mut app.yt_meta.privacy, PrivacyStatus::Public, "Public");
                    });

                    ui.checkbox(&mut app.yt_meta.made_for_kids, "Made for kids");

                    ui.add_space(10.0);
                    let video_to_upload = app
                        .last_exported_file
                        .clone()
                        .filter(|p| p.exists())
                        .or_else(|| {
                            app.export_output_path
                                .exists()
                                .then(|| app.export_output_path.clone())
                        });

                    if let Some(ref vp) = video_to_upload {
                        ui.label(
                            RichText::new(format!("File ready: {}", vp.display()))
                                .size(11.5)
                                .color(theme::ACCENT_EMERALD),
                        );
                    } else {
                        ui.label(
                            RichText::new("Export the video first.")
                                .size(11.5)
                                .color(theme::TEXT_MUTED),
                        );
                    }

                    ui.add_space(6.0);
                    let can_upload =
                        app.yt_connected && video_to_upload.is_some() && app.yt_upload_rx.is_none();
                    ui.add_enabled_ui(can_upload, |ui| {
                        let up_btn = theme::filled_button("Upload to YouTube", theme::ACCENT_INDIGO);
                        if theme::wide_button(ui, up_btn, 40.0).clicked() {
                            if let Some(path) = video_to_upload {
                                start_youtube_upload(app, path);
                            }
                        }
                    });

                    if let Some(ref up) = app.yt_upload_progress {
                        ui.add_space(8.0);
                        ui.add(ProgressBar::new(up.fraction).show_percentage());
                        ui.label(format!(
                            "Uploaded {:.1} / {:.1} MB",
                            up.bytes_sent as f64 / 1_048_576.0,
                            up.total_bytes as f64 / 1_048_576.0
                        ));
                    }

                    if let Some(ref vid) = app.yt_uploaded_video {
                        ui.add_space(8.0);
                        ui.hyperlink_to(
                            RichText::new(format!("Open on YouTube: {}", vid.url))
                                .strong()
                                .color(theme::ACCENT_EMERALD),
                            &vid.url,
                        );
                    }
                });
            });
        });
    });
}

fn text_field(ui: &mut egui::Ui, text: &mut String) {
    ui.add(
        egui::TextEdit::singleline(text)
            .desired_width(f32::INFINITY)
            .margin(egui::Margin::symmetric(8, 5)),
    );
}

fn start_export(app: &mut RushCutApp) {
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

fn start_youtube_upload(app: &mut RushCutApp, video_path: std::path::PathBuf) {
    let Some(ref auth) = app.yt_auth else {
        return;
    };
    let token = match auth.ensure_valid_access_token() {
        Ok(t) => t,
        Err(e) => {
            app.set_status(format!("YouTube auth error: {}", e), theme::ACCENT_RECORD);
            return;
        }
    };

    let mut meta = app.yt_meta.clone();
    meta.tags = app
        .yt_tags_input
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    let (tx, rx) = unbounded();
    app.yt_upload_rx = Some(rx);
    app.yt_uploaded_video = None;

    thread::spawn(move || {
        let tx_prog = tx.clone();
        match upload_video_resumable(&token, &video_path, &meta, move |p| {
            let _ = tx_prog.send(Ok(UploadEvent::Progress(p)));
        }) {
            Ok(vid) => {
                let _ = tx.send(Ok(UploadEvent::Done(vid)));
            }
            Err(e) => {
                let _ = tx.send(Err(e.to_string()));
            }
        }
    });
}
