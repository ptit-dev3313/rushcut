use crate::app::{RushCutApp, UploadEvent};
use crate::theme;
use crossbeam_channel::unbounded;
use egui::{Color32, ProgressBar, RichText, ScrollArea, Vec2};
use rushcut_core::{ExportPreset, HardwareEncoder};
use rushcut_render::{export_project, ExportJob, ExportProgress};
use rushcut_youtube::{upload_video_resumable, PrivacyStatus};
use std::sync::atomic::Ordering;
use std::thread;

pub fn show(ctx: &egui::Context, app: &mut RushCutApp) {
    egui::CentralPanel::default().show(ctx, |ui| {
        ScrollArea::vertical().show(ui, |ui| {
            ui.columns(2, |cols| {
                // LEFT COLUMN: Local YouTube-Optimized MP4 Export
                cols[0].group(|ui| {
                    ui.heading("1. Render YouTube-Ready MP4");
                    ui.label(
                        RichText::new(
                            "Composites all cuts, Cap-style zooms, rounded frames, and mixed audio (System + Mic + Voiceover).",
                        )
                        .size(12.0)
                        .color(theme::TEXT_MUTED),
                    );
                    ui.add_space(8.0);

                    ui.label(RichText::new("YouTube Preset").strong());
                    for &preset in ExportPreset::all() {
                        ui.radio_value(&mut app.project.export_preset, preset, preset.label());
                    }

                    ui.add_space(8.0);
                    ui.label(RichText::new("Encoder").strong());
                    egui::ComboBox::from_id_salt("hw_enc_combo")
                        .width(280.0)
                        .selected_text(app.project.hardware_encoder.label())
                        .show_ui(ui, |ui| {
                            for enc in [
                                HardwareEncoder::Auto,
                                HardwareEncoder::Nvenc,
                                HardwareEncoder::Amf,
                                HardwareEncoder::QuickSync,
                                HardwareEncoder::SoftwareX264,
                            ] {
                                ui.selectable_value(&mut app.project.hardware_encoder, enc, enc.label());
                            }
                        });

                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label("Output:");
                        let mut p_str = app.export_output_path.to_string_lossy().to_string();
                        if ui.text_edit_singleline(&mut p_str).changed() {
                            app.export_output_path = p_str.into();
                        }
                        if ui.button("Browse...").clicked() {
                            if let Some(p) = rfd::FileDialog::new()
                                .set_file_name("RushCut_YouTube.mp4")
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
                                egui::Button::new(RichText::new("Cancel Export").color(Color32::WHITE))
                                    .fill(theme::ACCENT_RECORD),
                            )
                            .clicked()
                        {
                            app.export_cancel.store(true, Ordering::SeqCst);
                        }
                    } else {
                        let btn = egui::Button::new(
                            RichText::new("⚡ EXPORT VIDEO")
                                .strong()
                                .size(15.0)
                                .color(Color32::WHITE),
                        )
                        .fill(theme::ACCENT_EMERALD)
                        .min_size(Vec2::new(240.0, 40.0));
                        if ui.add(btn).clicked() {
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
                        ui.label(RichText::new(&prog.stage).size(12.0));
                        if let Some(ref err) = prog.error {
                            ui.label(RichText::new(err).color(theme::ACCENT_RECORD));
                        }
                    }
                });

                // RIGHT COLUMN: Direct YouTube Data API v3 Upload
                cols[1].group(|ui| {
                    ui.heading("2. Upload Directly to YouTube");
                    ui.label(
                        RichText::new(
                            "Uses YouTube Data API v3 chunked resumable upload with OAuth 2.0 PKCE.",
                        )
                        .size(12.0)
                        .color(theme::TEXT_MUTED),
                    );
                    ui.add_space(8.0);

                    egui::CollapsingHeader::new(if app.yt_connected {
                        "✓ YouTube Account Connected (OAuth Settings)"
                    } else {
                        "🔑 Connect YouTube OAuth 2.0 Credentials"
                    })
                    .default_open(!app.yt_connected)
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("Paste your Google Cloud Desktop OAuth Client ID & Secret:")
                                .size(11.5)
                                .color(theme::TEXT_MUTED),
                        );
                        ui.horizontal(|ui| {
                            ui.label("Client ID:");
                            ui.text_edit_singleline(&mut app.yt_creds.client_id);
                        });
                        ui.horizontal(|ui| {
                            ui.label("Secret:   ");
                            ui.add(
                                egui::TextEdit::singleline(&mut app.yt_creds.client_secret)
                                    .password(true),
                            );
                        });
                        ui.horizontal(|ui| {
                            if ui.button("Connect in Browser").clicked() {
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
                            if app.yt_connected && ui.button("Sign Out").clicked() {
                                if let Some(ref auth) = app.yt_auth {
                                    auth.sign_out();
                                }
                                app.yt_connected = false;
                            }
                        });
                    });

                    ui.add_space(10.0);
                    ui.label(RichText::new("Video Title").strong());
                    ui.text_edit_singleline(&mut app.yt_meta.title);

                    ui.label(RichText::new("Description").strong());
                    ui.text_edit_multiline(&mut app.yt_meta.description);

                    ui.label(RichText::new("Tags (comma-separated)").strong());
                    ui.text_edit_singleline(&mut app.yt_tags_input);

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
                            RichText::new("Export your video first (left panel) before uploading.")
                                .size(11.5)
                                .color(theme::TEXT_MUTED),
                        );
                    }

                    ui.add_space(6.0);
                    let can_upload =
                        app.yt_connected && video_to_upload.is_some() && app.yt_upload_rx.is_none();
                    ui.add_enabled_ui(can_upload, |ui| {
                        let up_btn = egui::Button::new(
                            RichText::new("▶ UPLOAD TO YOUTUBE")
                                .strong()
                                .size(15.0)
                                .color(Color32::WHITE),
                        )
                        .fill(theme::ACCENT_INDIGO)
                        .min_size(Vec2::new(240.0, 40.0));
                        if ui.add(up_btn).clicked() {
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
                            RichText::new(format!("🎉 Open on YouTube: {}", vid.url))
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

fn start_export(app: &mut RushCutApp) {
    let Some(ff) = app.ffmpeg.clone() else {
        app.set_status(
            "FFmpeg is required for export. Run `winget install Gyan.FFmpeg` then click Refresh.",
            theme::ACCENT_RECORD,
        );
        return;
    };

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
        if let Err(e) = export_project(job, &ff, tx.clone(), cancel) {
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
