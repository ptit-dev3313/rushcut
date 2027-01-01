use crate::app::{RushCutApp, StudioTab};
use crate::project_ops::open_folder;
use crate::shortcuts::Action;
use crate::theme;
use egui::{Align, CornerRadius, Layout, Margin, RichText, ScrollArea, Stroke, Vec2};
use rushcut_capture::CaptureTarget;
use rushcut_core::AssetKind;
use std::sync::atomic::Ordering;

pub fn show(ctx: &egui::Context, app: &mut RushCutApp) {
    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(theme::BG_PANEL)
                .inner_margin(Margin::symmetric(12, 10)),
        )
        .show(ctx, |ui| {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                // Card 1: Capture Source
                theme::studio_card(ui, |ui| {
                    ui.horizontal(|ui| {
                        theme::section_label(ui, "What to record");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(egui::Button::new("Refresh").small())
                                .clicked()
                            {
                                app.refresh_devices();
                            }
                        });
                    });
                    ui.add_space(6.0);

                    ui.scope(|ui| {
                        ui.label(RichText::new("Screen").size(12.0).color(theme::TEXT_SECONDARY));
                        for mon in app.monitors.clone() {
                            let target = CaptureTarget::Monitor(mon.clone());
                            let selected = app.selected_target.as_ref() == Some(&target);
                            if ui.selectable_label(selected, target.label()).clicked() {
                                app.selected_target = Some(target);
                            }
                        }

                        ui.add_space(8.0);
                        ui.label(RichText::new("Or a single window").size(12.0).color(theme::TEXT_SECONDARY));
                        egui::ComboBox::from_id_salt("window_picker")
                            .width(ui.available_width())
                            .truncate()
                            .selected_text(match &app.selected_target {
                                Some(CaptureTarget::Window(w)) => w.title.clone(),
                                _ => "Choose a window…".into(),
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
                    theme::section_label(ui, "Quality and sound");
                    ui.add_space(6.0);

                    ui.scope(|ui| {
                        ui.horizontal(|ui| {
                            ui.label("Frames per second");
                            ui.selectable_value(&mut app.settings.capture_fps, 30, "30");
                            ui.selectable_value(&mut app.settings.capture_fps, 60, "60");
                        });

                        ui.add_space(6.0);
                        ui.checkbox(&mut app.settings.record_system_audio, "Computer audio");
                        if app.settings.record_system_audio {
                            egui::ComboBox::from_id_salt("sys_audio_dev")
                                .width(ui.available_width())
                            .truncate()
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
                        ui.checkbox(&mut app.settings.record_mic, "Microphone");
                        if app.settings.record_mic {
                            egui::ComboBox::from_id_salt("mic_dev")
                                .width(ui.available_width())
                            .truncate()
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
                let rec_btn = theme::filled_button("●  Start recording", theme::ACCENT_RECORD);
                if theme::wide_button(ui, rec_btn, 44.0).clicked() {
                    app.start_recording();
                }
                if app.hotkey_error.is_none() {
                    if let Some(s) = app.settings.shortcuts.get(Action::ToggleRecording) {
                        theme::hint(ui, format!("{s} starts and stops it from any program."));
                    }
                }

                ui.add_space(6.0);
                if theme::wide_button(ui, egui::Button::new("Import video…"), 34.0).clicked()
                {
                    app.import_video_dialog();
                }

                ui.add_space(10.0);

                if let Some(dir) = app.media_dir() {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Saved in")
                                .size(12.0)
                                .color(theme::TEXT_MUTED),
                        );
                        let folder = app.project_folder().unwrap_or_default();
                        let name = folder.file_name().unwrap_or_default().to_string_lossy();
                        if ui
                            .link(
                                RichText::new(format!("{name}\\Media"))
                                    .size(12.0)
                                    .color(theme::LINK),
                            )
                            .on_hover_text(dir.display().to_string())
                            .clicked()
                        {
                            open_folder(&dir);
                        }
                    });
                    ui.add_space(6.0);
                }

                // Card 3: Recorded Rushes Bin
                theme::studio_card(ui, |ui| {
                    theme::section_label(ui, "Recordings in this project");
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
                            RichText::new("Nothing recorded yet.")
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
                                    ui.set_width(ui.available_width());
                                    ui.add(egui::Label::new(&asset.name).truncate());
                                    ui.label(
                                        RichText::new(format!(
                                            "{}×{}, {:.1}s",
                                            asset.width, asset.height, asset.duration_sec
                                        ))
                                        .size(11.5)
                                        .color(theme::TEXT_MUTED),
                                    );
                                });
                            ui.add_space(4.0);
                        }

                        ui.add_space(6.0);
                        let button = theme::filled_button("Edit recordings", theme::ACCENT_INDIGO);
                        if theme::wide_button(ui, button, 36.0).clicked() {
                            app.tab = StudioTab::Edit;
                            app.preview_dirty = true;
                        }
                    }
                });
            });
        });
}

/// Floating bar shown while recording. It is hidden from screen captures.
pub fn show_bar(ctx: &egui::Context, app: &mut RushCutApp) {
    let frame = egui::Frame::new()
        .fill(theme::BG_PANEL)
        .stroke(Stroke::new(1.0_f32, theme::BORDER_BRIGHT))
        .inner_margin(Margin::symmetric(14, 8));
    egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
        ui.style_mut().interaction.selectable_labels = false;
        // The bar has no title bar: drag it from anywhere but the button.
        let drag = ui.interact(ui.max_rect(), ui.id().with("drag"), egui::Sense::drag());
        if drag.drag_started() {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }

        ui.horizontal_centered(|ui| {
            let stats = app.active_session.as_ref().map(|s| s.stats().clone());
            let seconds = stats.as_ref().map(|s| s.elapsed_ms.load(Ordering::Relaxed) / 1000);
            ui.label(RichText::new("●").size(15.0).color(theme::ACCENT_RECORD));
            let time = match seconds {
                Some(s) => format!("{:02}:{:02}", s / 60, s % 60),
                None => "Starting…".into(),
            };
            ui.label(RichText::new(time).family(theme::semibold()).size(17.0));

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let stop = theme::filled_button("■  Stop", theme::ACCENT_RECORD)
                    .min_size(Vec2::new(84.0, 34.0));
                let hint = app.settings.shortcuts.hint("Stop recording", Action::ToggleRecording);
                let stop = ui.add_enabled(stats.is_some(), stop).on_hover_text(hint);
                if stop.clicked() {
                    app.stop_recording();
                    return;
                }
                let Some(stats) = stats else { return };
                ui.add_space(8.0);
                let meters = [
                    (app.settings.record_mic, "Mic", stats.mic_meter.get(), theme::ACCENT_AMBER),
                    (
                        app.settings.record_system_audio,
                        "PC",
                        stats.sys_meter.get(),
                        theme::ACCENT_EMERALD,
                    ),
                ];
                for (_, label, level, color) in meters.into_iter().filter(|m| m.0) {
                    theme::vu_meter(ui, level, color, 44.0);
                    ui.label(RichText::new(label).size(11.5).color(theme::TEXT_MUTED));
                }
            });
        });
    });
}
