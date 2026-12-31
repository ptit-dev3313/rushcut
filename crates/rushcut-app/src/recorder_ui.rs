use crate::app::{RushCutApp, StudioTab};
use crate::theme;
use egui::{Color32, CornerRadius, Margin, Pos2, Rect, RichText, ScrollArea, Stroke, Vec2};
use rushcut_capture::CaptureTarget;
use rushcut_core::AssetKind;
use std::sync::atomic::Ordering;

pub fn show(ctx: &egui::Context, app: &mut RushCutApp) {
    // Left Studio Controls Sidebar
    egui::SidePanel::left("recorder_controls")
        .exact_width(356.0)
        .frame(
            egui::Frame::new()
                .fill(theme::BG_PANEL)
                .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                .inner_margin(Margin::symmetric(12, 10)),
        )
        .show(ctx, |ui| {
            ScrollArea::vertical().show(ui, |ui| {
                let is_rec = app.active_session.is_some();

                // Card 1: Capture Source
                theme::studio_card(ui, |ui| {
                    ui.horizontal(|ui| {
                        theme::section_label(ui, "Capture Source");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add_enabled(!is_rec, egui::Button::new("↻ Refresh").small())
                                .clicked()
                            {
                                app.refresh_devices();
                            }
                        });
                    });
                    ui.add_space(6.0);

                    ui.add_enabled_ui(!is_rec, |ui| {
                        ui.label(RichText::new("Monitors").size(12.0).color(theme::TEXT_SECONDARY));
                        for mon in app.monitors.clone() {
                            let target = CaptureTarget::Monitor(mon.clone());
                            let selected = app.selected_target.as_ref() == Some(&target);
                            if ui.selectable_label(selected, target.label()).clicked() {
                                app.selected_target = Some(target);
                            }
                        }

                        ui.add_space(8.0);
                        ui.label(RichText::new("Application Window").size(12.0).color(theme::TEXT_SECONDARY));
                        egui::ComboBox::from_id_salt("window_picker")
                            .width(302.0)
                            .selected_text(match &app.selected_target {
                                Some(CaptureTarget::Window(w)) => w.title.clone(),
                                _ => "Select a specific app window...".into(),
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
                    });
                });

                ui.add_space(10.0);

                // Card 2: Video & Dual Audio
                theme::studio_card(ui, |ui| {
                    theme::section_label(ui, "Video & Audio Streams");
                    ui.add_space(6.0);

                    ui.add_enabled_ui(!is_rec, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Frame Rate:");
                            ui.selectable_value(&mut app.capture_fps, 30, "30 FPS");
                            ui.selectable_value(&mut app.capture_fps, 60, "60 FPS");
                        });

                        ui.add_space(6.0);
                        ui.checkbox(&mut app.record_system_audio, "Computer Audio (WASAPI Loopback)");
                        if app.record_system_audio {
                            egui::ComboBox::from_id_salt("sys_audio_dev")
                                .width(302.0)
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
                        ui.checkbox(&mut app.record_mic, "Microphone");
                        if app.record_mic {
                            egui::ComboBox::from_id_salt("mic_dev")
                                .width(302.0)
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
                });

                ui.add_space(10.0);

                // Record Action Block
                if is_rec {
                    let stop_btn = egui::Button::new(
                        RichText::new("■  STOP RECORDING")
                            .strong()
                            .size(14.5)
                            .color(Color32::WHITE),
                    )
                    .fill(theme::ACCENT_RECORD)
                    .corner_radius(CornerRadius::same(9))
                    .min_size(Vec2::new(330.0, 44.0));
                    if ui.add(stop_btn).clicked() {
                        app.stop_recording();
                    }

                    if let Some(ref sess) = app.active_session {
                        let stats = sess.stats();
                        let elapsed = stats.elapsed_ms.load(Ordering::Relaxed) as f64 / 1000.0;
                        let frames = stats.frames_captured.load(Ordering::Relaxed);
                        ui.add_space(8.0);
                        theme::studio_card(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("● REC  {:.1}s", elapsed))
                                        .strong()
                                        .color(theme::ACCENT_RECORD),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(
                                            RichText::new(format!("{} frames", frames))
                                                .monospace()
                                                .size(11.5)
                                                .color(theme::TEXT_MUTED),
                                        );
                                    },
                                );
                            });
                            ui.add_space(6.0);
                            ui.label(RichText::new("System Audio").size(11.0).color(theme::TEXT_MUTED));
                            theme::vu_meter(ui, stats.sys_meter.get(), theme::ACCENT_EMERALD, 300.0);
                            ui.add_space(4.0);
                            ui.label(RichText::new("Microphone").size(11.0).color(theme::TEXT_MUTED));
                            theme::vu_meter(ui, stats.mic_meter.get(), theme::ACCENT_AMBER, 300.0);
                        });
                    }
                } else {
                    let rec_btn = egui::Button::new(
                        RichText::new("●  START RECORDING RUSH")
                            .strong()
                            .size(14.5)
                            .color(Color32::WHITE),
                    )
                    .fill(theme::ACCENT_RECORD)
                    .corner_radius(CornerRadius::same(9))
                    .min_size(Vec2::new(330.0, 44.0));
                    if ui.add(rec_btn).clicked() {
                        app.start_recording();
                    }

                    ui.add_space(6.0);
                    if ui
                        .add(
                            egui::Button::new("＋ Import Video Rush...")
                                .corner_radius(CornerRadius::same(8))
                                .min_size(Vec2::new(330.0, 34.0)),
                        )
                        .clicked()
                    {
                        app.import_video_dialog();
                    }
                }

                ui.add_space(10.0);

                // Card 3: Recorded Rushes Bin
                theme::studio_card(ui, |ui| {
                    theme::section_label(ui, "Recorded Rushes");
                    ui.add_space(6.0);
                    let video_assets: Vec<_> = app
                        .project
                        .assets
                        .iter()
                        .filter(|a| a.kind == AssetKind::VideoRush)
                        .cloned()
                        .collect();

                    if video_assets.is_empty() {
                        ui.label(
                            RichText::new("No rushes yet. Record your screen or import a clip.")
                                .size(12.0)
                                .color(theme::TEXT_MUTED),
                        );
                    } else {
                        for asset in video_assets {
                            egui::Frame::new()
                                .fill(theme::BG_ELEVATED)
                                .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                                .corner_radius(CornerRadius::same(7))
                                .inner_margin(Margin::symmetric(10, 7))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.vertical(|ui| {
                                            ui.label(RichText::new(&asset.name).strong().size(12.5));
                                            ui.label(
                                                RichText::new(format!(
                                                    "{}×{}  •  {:.1}s",
                                                    asset.width, asset.height, asset.duration_sec
                                                ))
                                                .size(11.0)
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
                            ui.add_space(4.0);
                        }

                        ui.add_space(6.0);
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Open All Rushes in Edit Studio →")
                                        .strong()
                                        .color(Color32::WHITE),
                                )
                                .fill(theme::ACCENT_INDIGO)
                                .corner_radius(CornerRadius::same(8))
                                .min_size(Vec2::new(304.0, 36.0)),
                            )
                            .clicked()
                        {
                            app.tab = StudioTab::Edit;
                            app.preview_dirty = true;
                        }
                    }
                });
            });
        });

    // Main Live Preview Canvas
    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(theme::BG_BASE)
                .inner_margin(Margin::same(20)),
        )
        .show(ctx, |ui| {
            let avail = ui.available_size();
            let aspect = 16.0 / 9.0;
            let w = (avail.x - 16.0).min((avail.y - 16.0) * aspect).max(240.0);
            let h = w / aspect;

            ui.centered_and_justified(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), egui::Sense::hover());
                let painter = ui.painter_at(rect);
                painter.rect_filled(rect, CornerRadius::same(14), theme::BG_PANEL);

                if let Some(ref tex) = app.rec_preview_tex {
                    painter.image(
                        tex.id(),
                        rect,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                } else {
                    painter.text(
                        rect.center() - Vec2::new(0.0, 16.0),
                        egui::Align2::CENTER_CENTER,
                        "Ready to Record",
                        egui::FontId::proportional(24.0),
                        theme::TEXT_PRIMARY,
                    );
                    painter.text(
                        rect.center() + Vec2::new(0.0, 16.0),
                        egui::Align2::CENTER_CENTER,
                        "Choose a screen or app window on the left — cursor clicks are tracked automatically for Cap-style Auto-Zoom",
                        egui::FontId::proportional(13.0),
                        theme::TEXT_MUTED,
                    );
                }

                painter.rect_stroke(
                    rect,
                    CornerRadius::same(14),
                    Stroke::new(1.0_f32, theme::BORDER_SUBTLE),
                    egui::StrokeKind::Inside,
                );
            });
        });
}
