use crate::app::{RushCutApp, StudioTab};
use crate::theme;
use egui::{Color32, ProgressBar, RichText, ScrollArea, Vec2};
use rushcut_capture::CaptureTarget;
use rushcut_core::AssetKind;
use std::sync::atomic::Ordering;

pub fn show(ctx: &egui::Context, app: &mut RushCutApp) {
    // Left configuration sidebar
    egui::SidePanel::left("recorder_controls")
        .exact_width(340.0)
        .show(ctx, |ui| {
            ScrollArea::vertical().show(ui, |ui| {
                ui.add_space(6.0);
                ui.heading("Capture Source");
                ui.label(
                    RichText::new("Record a full monitor or any specific application window.")
                        .size(12.0)
                        .color(theme::TEXT_MUTED),
                );
                ui.add_space(6.0);

                let is_rec = app.active_session.is_some();

                ui.add_enabled_ui(!is_rec, |ui| {
                    if ui.button("↻ Refresh Monitors, Windows & Audio").clicked() {
                        app.refresh_devices();
                    }
                    ui.add_space(6.0);

                    ui.label(RichText::new("Monitors").strong());
                    for mon in app.monitors.clone() {
                        let target = CaptureTarget::Monitor(mon.clone());
                        let selected = app.selected_target.as_ref() == Some(&target);
                        if ui.selectable_label(selected, target.label()).clicked() {
                            app.selected_target = Some(target);
                        }
                    }

                    ui.add_space(8.0);
                    ui.label(RichText::new("App Windows").strong());
                    egui::ComboBox::from_id_salt("window_picker")
                        .width(300.0)
                        .selected_text(match &app.selected_target {
                            Some(CaptureTarget::Window(w)) => w.title.clone(),
                            _ => "Choose an open application window...".into(),
                        })
                        .show_ui(ui, |ui| {
                            for win in app.windows.clone() {
                                let target = CaptureTarget::Window(win.clone());
                                let selected = app.selected_target.as_ref() == Some(&target);
                                if ui.selectable_label(selected, target.label()).clicked() {
                                    app.selected_target = Some(target);
                                }
                            }
                        });

                    ui.add_space(10.0);
                    ui.separator();
                    ui.heading("Video & Audio");

                    ui.horizontal(|ui| {
                        ui.label("Frame Rate:");
                        ui.selectable_value(&mut app.capture_fps, 30, "30 FPS");
                        ui.selectable_value(&mut app.capture_fps, 60, "60 FPS");
                    });

                    ui.add_space(6.0);
                    ui.checkbox(&mut app.record_system_audio, "Record Computer Audio (WASAPI Loopback)");
                    if app.record_system_audio {
                        egui::ComboBox::from_id_salt("sys_audio_dev")
                            .width(300.0)
                            .selected_text(
                                app.selected_loopback
                                    .clone()
                                    .unwrap_or_else(|| "Default Output".into()),
                            )
                            .show_ui(ui, |ui| {
                                for dev in &app.loopback_devices {
                                    ui.selectable_value(
                                        &mut app.selected_loopback,
                                        Some(dev.name.clone()),
                                        &dev.name,
                                    );
                                }
                            });
                    }

                    ui.add_space(6.0);
                    ui.checkbox(&mut app.record_mic, "Record Microphone");
                    if app.record_mic {
                        egui::ComboBox::from_id_salt("mic_dev")
                            .width(300.0)
                            .selected_text(
                                app.selected_mic
                                    .clone()
                                    .unwrap_or_else(|| "Default Microphone".into()),
                            )
                            .show_ui(ui, |ui| {
                                for dev in &app.input_devices {
                                    ui.selectable_value(
                                        &mut app.selected_mic,
                                        Some(dev.name.clone()),
                                        &dev.name,
                                    );
                                }
                            });
                    }
                });

                ui.add_space(14.0);
                ui.separator();

                if is_rec {
                    let stop_btn = egui::Button::new(
                        RichText::new("■ STOP RECORDING")
                            .strong()
                            .size(15.0)
                            .color(Color32::WHITE),
                    )
                    .fill(theme::ACCENT_RECORD)
                    .min_size(Vec2::new(300.0, 44.0));
                    if ui.add(stop_btn).clicked() {
                        app.stop_recording();
                    }

                    if let Some(ref sess) = app.active_session {
                        let stats = sess.stats();
                        let elapsed = stats.elapsed_ms.load(Ordering::Relaxed) as f64 / 1000.0;
                        let frames = stats.frames_captured.load(Ordering::Relaxed);
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(format!("REC  {:.1}s  |  {} frames", elapsed, frames))
                                .strong()
                                .color(theme::ACCENT_RECORD),
                        );

                        ui.label(RichText::new("System Audio Level").size(11.5).color(theme::TEXT_MUTED));
                        ui.add(
                            ProgressBar::new(stats.sys_meter.get())
                                .fill(theme::ACCENT_EMERALD)
                                .desired_height(8.0),
                        );

                        ui.label(RichText::new("Microphone Level").size(11.5).color(theme::TEXT_MUTED));
                        ui.add(
                            ProgressBar::new(stats.mic_meter.get())
                                .fill(theme::ACCENT_AMBER)
                                .desired_height(8.0),
                        );
                    }
                } else {
                    let rec_btn = egui::Button::new(
                        RichText::new("● START RECORDING RUSH")
                            .strong()
                            .size(15.0)
                            .color(Color32::WHITE),
                    )
                    .fill(theme::ACCENT_RECORD)
                    .min_size(Vec2::new(300.0, 44.0));
                    if ui.add(rec_btn).clicked() {
                        app.start_recording();
                    }

                    ui.add_space(6.0);
                    if ui
                        .add(
                            egui::Button::new("＋ Import Existing Video Rush...")
                                .min_size(Vec2::new(300.0, 32.0)),
                        )
                        .clicked()
                    {
                        app.import_video_dialog();
                    }
                }

                ui.add_space(12.0);
                ui.separator();
                ui.heading("Recorded Rushes Bin");
                let video_assets: Vec<_> = app
                    .project
                    .assets
                    .iter()
                    .filter(|a| a.kind == AssetKind::VideoRush)
                    .cloned()
                    .collect();

                if video_assets.is_empty() {
                    ui.label(
                        RichText::new("No rushes yet. Record your screen or import a clip!")
                            .size(12.0)
                            .color(theme::TEXT_MUTED),
                    );
                } else {
                    for asset in video_assets {
                        egui::Frame::group(ui.style())
                            .fill(theme::BG_CARD)
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new(&asset.name).strong());
                                        ui.label(
                                            RichText::new(format!(
                                                "{}x{} • {:.1}s",
                                                asset.width, asset.height, asset.duration_sec
                                            ))
                                            .size(11.5)
                                            .color(theme::TEXT_MUTED),
                                        );
                                    });
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui.small_button("Edit →").clicked() {
                                                app.tab = StudioTab::Edit;
                                                app.preview_dirty = true;
                                            }
                                        },
                                    );
                                });
                            });
                    }

                    ui.add_space(8.0);
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Open All Rushes in Edit Studio →")
                                    .strong()
                                    .color(Color32::WHITE),
                            )
                            .fill(theme::ACCENT_INDIGO)
                            .min_size(Vec2::new(300.0, 36.0)),
                        )
                        .clicked()
                    {
                        app.tab = StudioTab::Edit;
                        app.preview_dirty = true;
                    }
                }
            });
        });

    // Main Live Preview Canvas
    egui::CentralPanel::default().show(ctx, |ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(12.0);
            if let Some(ref tex) = app.rec_preview_tex {
                let avail = ui.available_size() - Vec2::new(32.0, 48.0);
                let aspect = tex.size_vec2().x / tex.size_vec2().y.max(1.0);
                let w = avail.x.min(avail.y * aspect).max(100.0);
                let h = w / aspect;
                ui.image((tex.id(), Vec2::new(w, h)));
            } else {
                ui.add_space(120.0);
                ui.label(
                    RichText::new("Ready to Record")
                        .size(26.0)
                        .strong()
                        .color(Color32::WHITE),
                );
                ui.add_space(8.0);
                ui.label(
                    RichText::new(
                        "Pick a monitor or app window on the left, enable Computer Audio & Mic,\nand hit START RECORDING. Your cursor clicks are tracked automatically for Cap-style Auto-Zoom!",
                    )
                    .size(14.0)
                    .color(theme::TEXT_MUTED),
                );
            }
        });
    });
}
