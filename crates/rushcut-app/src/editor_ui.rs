use crate::app::{RushCutApp, SelectedItem, TimelineDrag};
use crate::theme;
use egui::{
    Color32, CornerRadius, CursorIcon, Margin, Pos2, Rect, RichText, ScrollArea, Sense, Stroke,
    Vec2,
};
use rushcut_core::{evaluate_zoom, AudioTrackKind, CanvasStyle, ZoomEasing};

const EDGE_GRAB_PX: f32 = 8.0;
const SNAP_PX: f32 = 9.0;

pub fn show(ctx: &egui::Context, app: &mut RushCutApp) {
    // Right Inspector Panel (Zoom, Canvas Beautifier, Clip & Audio Properties)
    egui::SidePanel::right("editor_inspector")
        .exact_width(316.0)
        .frame(
            egui::Frame::new()
                .fill(theme::BG_PANEL)
                .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                .inner_margin(Margin::symmetric(12, 10)),
        )
        .show(ctx, |ui| {
            ScrollArea::vertical().show(ui, |ui| {
                show_inspector(ui, app);
            });
        });

    // Bottom Multi-Track Interactive Timeline Panel
    egui::TopBottomPanel::bottom("editor_timeline")
        .resizable(true)
        .default_height(310.0)
        .min_height(230.0)
        .frame(
            egui::Frame::new()
                .fill(theme::BG_PANEL)
                .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                .inner_margin(Margin::symmetric(10, 8)),
        )
        .show(ctx, |ui| {
            show_timeline(ui, app);
        });

    // Center Video Preview + Floating Transport Bar
    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(theme::BG_BASE)
                .inner_margin(Margin::symmetric(16, 10)),
        )
        .show(ctx, |ui| {
            show_preview_viewport(ui, app);
        });
}

fn show_preview_viewport(ui: &mut egui::Ui, app: &mut RushCutApp) {
    let total_avail = ui.available_size();
    let transport_h = 46.0;
    let preview_avail_h = (total_avail.y - transport_h - 12.0).max(160.0);
    let aspect = 16.0 / 9.0;
    let w = (total_avail.x - 16.0)
        .min(preview_avail_h * aspect)
        .max(240.0);
    let h = w / aspect;

    // 1. Centered Preview Canvas
    ui.vertical_centered(|ui| {
        let top_pad = ((preview_avail_h - h) * 0.5).max(2.0);
        ui.add_space(top_pad);

        let (rect, response) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
        let painter = ui.painter_at(rect);

        // Subtle outer studio frame
        painter.rect_filled(rect, CornerRadius::same(12), Color32::from_rgb(13, 16, 23));

        if let Some(ref tex) = app.editor_preview_tex {
            painter.image(
                tex.id(),
                rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            painter.text(
                rect.center() - Vec2::new(0.0, 10.0),
                egui::Align2::CENTER_CENTER,
                "No video frame at playhead",
                egui::FontId::proportional(16.0),
                theme::TEXT_SECONDARY,
            );
            painter.text(
                rect.center() + Vec2::new(0.0, 14.0),
                egui::Align2::CENTER_CENTER,
                "Record a rush or drag a video clip onto the timeline below",
                egui::FontId::proportional(12.5),
                theme::TEXT_MUTED,
            );
        }

        painter.rect_stroke(
            rect,
            CornerRadius::same(12),
            Stroke::new(1.0_f32, theme::BORDER_SUBTLE),
            egui::StrokeKind::Inside,
        );

        // Click on preview to aim selected Zoom segment!
        if let SelectedItem::Zoom(zoom_id) = app.selected {
            if let Some(seg) = app
                .project
                .timeline
                .zoom_segments
                .iter_mut()
                .find(|z| z.id == zoom_id)
            {
                if response.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
                }
                if response.clicked() {
                    if let Some(pos) = response.interact_pointer_pos() {
                        seg.target_x = ((pos.x - rect.min.x) / rect.width()).clamp(0.0, 1.0);
                        seg.target_y = ((pos.y - rect.min.y) / rect.height()).clamp(0.0, 1.0);
                        app.preview_dirty = true;
                    }
                }
                let fx = rect.min.x + seg.target_x * rect.width();
                let fy = rect.min.y + seg.target_y * rect.height();
                painter.circle_filled(
                    Pos2::new(fx, fy),
                    18.0,
                    Color32::from_rgba_unmultiplied(139, 92, 246, 38),
                );
                painter.circle_stroke(
                    Pos2::new(fx, fy),
                    15.0,
                    Stroke::new(2.0_f32, theme::ACCENT_PURPLE),
                );
                painter.circle_filled(Pos2::new(fx, fy), 3.0, Color32::WHITE);
            }
        }

        // Live zoom badge
        let vp = evaluate_zoom(&app.project.timeline.zoom_segments, app.playhead_sec);
        if vp.scale > 1.01 {
            let badge_rect =
                Rect::from_min_size(rect.min + Vec2::new(12.0, 12.0), Vec2::new(88.0, 24.0));
            painter.rect_filled(
                badge_rect,
                CornerRadius::same(12),
                Color32::from_rgba_unmultiplied(139, 92, 246, 225),
            );
            painter.text(
                badge_rect.center(),
                egui::Align2::CENTER_CENTER,
                format!("ZOOM {:.2}x", vp.scale),
                egui::FontId::monospace(11.5),
                Color32::WHITE,
            );
        }

        ui.add_space(10.0);

        // 2. Sleek Centered Transport & Studio Action Bar
        egui::Frame::new()
            .fill(theme::BG_PANEL)
            .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(12, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("⏮").on_hover_text("Jump to start").clicked() {
                        app.stop_playback();
                        app.playhead_sec = 0.0;
                        app.preview_dirty = true;
                    }

                    let play_text = if app.is_playing { "⏸ Pause" } else { "▶ Play" };
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(play_text).strong().color(Color32::WHITE),
                            )
                            .fill(theme::ACCENT_INDIGO)
                            .corner_radius(CornerRadius::same(7)),
                        )
                        .clicked()
                    {
                        app.toggle_playback();
                    }

                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!(
                            "{}  /  {}",
                            fmt_time(app.playhead_sec),
                            fmt_time(app.project.timeline.total_duration_sec())
                        ))
                        .monospace()
                        .size(12.5)
                        .color(theme::TEXT_PRIMARY),
                    );

                    ui.separator();

                    if ui
                        .button("✂ Split (S)")
                        .on_hover_text("Cut video & audio at playhead")
                        .clicked()
                    {
                        if app.project.timeline.split_at(app.playhead_sec, true) {
                            app.preview_dirty = true;
                        }
                    }

                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("🔍 + Zoom").color(Color32::WHITE),
                            )
                            .fill(Color32::from_rgb(109, 64, 212)),
                        )
                        .on_hover_text("Add Cap-style smooth zoom at playhead (Z)")
                        .clicked()
                    {
                        app.add_zoom_at_playhead();
                    }

                    if ui
                        .button("✨ Auto-Zoom")
                        .on_hover_text("Generate smooth zooms from your mouse clicks")
                        .clicked()
                    {
                        app.auto_generate_zooms();
                    }

                    ui.separator();

                    if ui
                        .button("🎵 + Audio")
                        .on_hover_text("Import WAV/MP3 narration or audio over video")
                        .clicked()
                    {
                        app.import_audio_overlay_dialog(AudioTrackKind::Voiceover);
                    }

                    let vo_rec = app.voiceover_recorder.is_some();
                    let vo_btn = egui::Button::new(
                        RichText::new(if vo_rec { "■ Stop VO" } else { "🎙 Voiceover" })
                            .color(Color32::WHITE),
                    )
                    .fill(if vo_rec {
                        theme::ACCENT_RECORD
                    } else {
                        theme::BG_ELEVATED
                    });
                    if ui
                        .add(vo_btn)
                        .on_hover_text("Record live microphone voiceover over your video")
                        .clicked()
                    {
                        app.toggle_live_voiceover();
                    }

                    if vo_rec {
                        theme::vu_meter(ui, app.voiceover_meter.get(), theme::ACCENT_ROSE, 56.0);
                    }
                });
            });
    });
}

fn show_timeline(ui: &mut egui::Ui, app: &mut RushCutApp) {
    // Timeline Header Toolbar
    ui.horizontal(|ui| {
        theme::section_label(ui, "Timeline");
        ui.add_space(6.0);

        ui.toggle_value(&mut app.snap_enabled, "🧲 Snap")
            .on_hover_text("Magnetic snap clips to playhead and other clip edges");

        ui.add(
            egui::Slider::new(&mut app.timeline_px_per_sec, 24.0..=200.0)
                .show_value(false)
                .text("Zoom"),
        );

        ui.separator();
        if ui.small_button("＋ Video Rush").clicked() {
            app.import_video_dialog();
        }
        if ui.small_button("＋ Voiceover / Audio").clicked() {
            app.import_audio_overlay_dialog(AudioTrackKind::Voiceover);
        }
        if ui.small_button("＋ Music / SFX").clicked() {
            app.import_audio_overlay_dialog(AudioTrackKind::Music);
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                RichText::new("Drag clips to move • Drag edges to trim • Space Play • S Split • Z Zoom • Del Delete")
                    .size(11.0)
                    .color(theme::TEXT_MUTED),
            );
        });
    });
    ui.add_space(4.0);

    let total_dur = app.project.timeline.total_duration_sec().max(18.0) + 8.0;
    let pps = app.timeline_px_per_sec;
    let label_col_w = 132.0;
    let tracks_width = (total_dur as f32 * pps).max(ui.available_width() - label_col_w - 20.0);

    let track_defs: &[(&str, Color32, f32)] = &[
        ("🔍 Zooms", theme::ACCENT_PURPLE, 30.0),
        ("🎬 Video Rushes", theme::ACCENT_INDIGO, 48.0),
        ("🔊 System Audio", theme::ACCENT_EMERALD, 36.0),
        ("🎤 Microphone", theme::ACCENT_AMBER, 36.0),
        ("🎙 Voiceover", theme::ACCENT_ROSE, 36.0),
        ("🎵 Music / SFX", theme::ACCENT_CYAN, 32.0),
    ];
    let ruler_h = 26.0;
    let lane_gap = 4.0;
    let total_h: f32 =
        ruler_h + track_defs.iter().map(|(_, _, h)| *h + lane_gap).sum::<f32>() + 10.0;

    let mut active_snap_x: Option<f32> = None;

    ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
        let (rect, response) = ui.allocate_exact_size(
            Vec2::new(label_col_w + tracks_width, total_h),
            Sense::click_and_drag(),
        );
        let painter = ui.painter_at(rect);

        // Canvas backdrop
        painter.rect_filled(rect, CornerRadius::same(6), theme::BG_BASE);

        let origin_x = rect.min.x + label_col_w;
        let origin_y = rect.min.y;

        // 1. Time Ruler
        let ruler_rect =
            Rect::from_min_size(Pos2::new(origin_x, origin_y), Vec2::new(tracks_width, ruler_h));
        painter.rect_filled(ruler_rect, CornerRadius::same(4), theme::BG_CARD);

        let step_sec = if pps > 110.0 {
            1.0
        } else if pps > 45.0 {
            2.0
        } else {
            5.0
        };
        let mut t = 0.0;
        while t <= total_dur {
            let x = origin_x + (t as f32) * pps;
            // Subtle vertical gridline through tracks
            painter.line_segment(
                [Pos2::new(x, origin_y + ruler_h), Pos2::new(x, rect.max.y)],
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 8)),
            );
            // Major tick
            painter.line_segment(
                [
                    Pos2::new(x, origin_y + ruler_h - 8.0),
                    Pos2::new(x, origin_y + ruler_h),
                ],
                Stroke::new(1.0_f32, theme::BORDER_BRIGHT),
            );
            painter.text(
                Pos2::new(x + 4.0, origin_y + 5.0),
                egui::Align2::LEFT_TOP,
                fmt_time(t),
                egui::FontId::monospace(10.5),
                theme::TEXT_MUTED,
            );
            t += step_sec;
        }

        // 2. Compute & Draw Track Lanes + Headers
        let mut lane_ys = Vec::with_capacity(track_defs.len());
        let mut cur_y = origin_y + ruler_h + lane_gap;
        for (idx, (name, accent, h)) in track_defs.iter().enumerate() {
            lane_ys.push((cur_y, *h));

            let hdr = Rect::from_min_size(
                Pos2::new(rect.min.x + 2.0, cur_y),
                Vec2::new(label_col_w - 8.0, *h),
            );
            painter.rect_filled(hdr, CornerRadius::same(6), theme::BG_CARD);
            // Accent pill on left of track header
            let pill = Rect::from_min_size(
                Pos2::new(hdr.min.x + 2.0, hdr.min.y + 6.0),
                Vec2::new(3.0, hdr.height() - 12.0),
            );
            painter.rect_filled(pill, CornerRadius::same(2), *accent);
            painter.text(
                hdr.left_center() + Vec2::new(10.0, 0.0),
                egui::Align2::LEFT_CENTER,
                *name,
                egui::FontId::proportional(11.5),
                theme::TEXT_SECONDARY,
            );

            let lane =
                Rect::from_min_size(Pos2::new(origin_x, cur_y), Vec2::new(tracks_width, *h));
            let lane_bg = if idx % 2 == 0 {
                Color32::from_rgb(14, 17, 24)
            } else {
                Color32::from_rgb(12, 15, 21)
            };
            painter.rect_filled(lane, CornerRadius::same(5), lane_bg);
            cur_y += *h + lane_gap;
        }

        // Collect all snap points (0s, playhead, clip boundaries)
        let snap_targets = collect_snap_points(app);

        // --- INTERACTION: Hover cursor & Drag Start ---
        let hover_pos = ui.input(|i| i.pointer.hover_pos());
        let press_pos = response.interact_pointer_pos();
        let drag_started = response.drag_started();
        let clicked = response.clicked();

        // Hit-test helper for all clips & zoom segments
        if let Some(hp) = hover_pos {
            if rect.contains(hp) && app.timeline_drag.is_none() {
                if let Some(hit) = hit_test_timeline(app, hp, origin_x, pps, &lane_ys) {
                    let icon = match hit {
                        TimelineHit::ZoomLeft(_)
                        | TimelineHit::ZoomRight(_)
                        | TimelineHit::VideoLeft(_)
                        | TimelineHit::VideoRight(_)
                        | TimelineHit::AudioLeft(_)
                        | TimelineHit::AudioRight(_) => CursorIcon::ResizeHorizontal,
                        _ => CursorIcon::Grab,
                    };
                    ui.ctx().set_cursor_icon(icon);
                }
            }
        }

        // Begin drag or click-select
        if (drag_started || clicked) && press_pos.is_some() {
            let p = press_pos.unwrap();
            if p.x >= origin_x {
                if p.y <= origin_y + ruler_h {
                    // Ruler scrub
                    let new_t = ((p.x - origin_x) / pps).max(0.0) as f64;
                    app.playhead_sec = new_t.min(total_dur);
                    app.preview_dirty = true;
                    if app.is_playing {
                        app.stop_playback();
                    }
                    if drag_started {
                        app.timeline_drag = Some(TimelineDrag::ScrubPlayhead);
                    }
                } else if let Some(hit) = hit_test_timeline(app, p, origin_x, pps, &lane_ys) {
                    match hit {
                        TimelineHit::VideoBody(id) => {
                            app.selected = SelectedItem::VideoClip(id);
                            if drag_started {
                                if let Some(c) =
                                    app.project.timeline.video_clips.iter().find(|c| c.id == id)
                                {
                                    app.timeline_drag = Some(TimelineDrag::MoveVideo {
                                        id,
                                        orig_start: c.timeline_start_sec,
                                        grab_x: p.x,
                                    });
                                }
                            }
                        }
                        TimelineHit::VideoLeft(id) => {
                            app.selected = SelectedItem::VideoClip(id);
                            if drag_started {
                                if let Some(c) =
                                    app.project.timeline.video_clips.iter().find(|c| c.id == id)
                                {
                                    app.timeline_drag = Some(TimelineDrag::TrimVideoLeft {
                                        id,
                                        orig_start: c.timeline_start_sec,
                                        orig_in: c.source_in_sec,
                                        orig_dur: c.duration_sec,
                                        grab_x: p.x,
                                    });
                                }
                            }
                        }
                        TimelineHit::VideoRight(id) => {
                            app.selected = SelectedItem::VideoClip(id);
                            if drag_started {
                                if let Some(c) =
                                    app.project.timeline.video_clips.iter().find(|c| c.id == id)
                                {
                                    app.timeline_drag = Some(TimelineDrag::TrimVideoRight {
                                        id,
                                        orig_dur: c.duration_sec,
                                        grab_x: p.x,
                                    });
                                }
                            }
                        }
                        TimelineHit::AudioBody(id) => {
                            app.selected = SelectedItem::AudioClip(id);
                            if drag_started {
                                if let Some(c) =
                                    app.project.timeline.audio_clips.iter().find(|c| c.id == id)
                                {
                                    app.timeline_drag = Some(TimelineDrag::MoveAudio {
                                        id,
                                        orig_start: c.timeline_start_sec,
                                        grab_x: p.x,
                                    });
                                }
                            }
                        }
                        TimelineHit::AudioLeft(id) => {
                            app.selected = SelectedItem::AudioClip(id);
                            if drag_started {
                                if let Some(c) =
                                    app.project.timeline.audio_clips.iter().find(|c| c.id == id)
                                {
                                    app.timeline_drag = Some(TimelineDrag::TrimAudioLeft {
                                        id,
                                        orig_start: c.timeline_start_sec,
                                        orig_in: c.source_in_sec,
                                        orig_dur: c.duration_sec,
                                        grab_x: p.x,
                                    });
                                }
                            }
                        }
                        TimelineHit::AudioRight(id) => {
                            app.selected = SelectedItem::AudioClip(id);
                            if drag_started {
                                if let Some(c) =
                                    app.project.timeline.audio_clips.iter().find(|c| c.id == id)
                                {
                                    app.timeline_drag = Some(TimelineDrag::TrimAudioRight {
                                        id,
                                        orig_dur: c.duration_sec,
                                        grab_x: p.x,
                                    });
                                }
                            }
                        }
                        TimelineHit::ZoomBody(id) => {
                            app.selected = SelectedItem::Zoom(id);
                            if drag_started {
                                if let Some(z) =
                                    app.project.timeline.zoom_segments.iter().find(|z| z.id == id)
                                {
                                    app.timeline_drag = Some(TimelineDrag::MoveZoom {
                                        id,
                                        orig_start: z.start_sec,
                                        orig_end: z.end_sec,
                                        grab_x: p.x,
                                    });
                                }
                            }
                        }
                        TimelineHit::ZoomLeft(id) => {
                            app.selected = SelectedItem::Zoom(id);
                            if drag_started {
                                if let Some(z) =
                                    app.project.timeline.zoom_segments.iter().find(|z| z.id == id)
                                {
                                    app.timeline_drag = Some(TimelineDrag::TrimZoomLeft {
                                        id,
                                        orig_start: z.start_sec,
                                        orig_end: z.end_sec,
                                        grab_x: p.x,
                                    });
                                }
                            }
                        }
                        TimelineHit::ZoomRight(id) => {
                            app.selected = SelectedItem::Zoom(id);
                            if drag_started {
                                if let Some(z) =
                                    app.project.timeline.zoom_segments.iter().find(|z| z.id == id)
                                {
                                    app.timeline_drag = Some(TimelineDrag::TrimZoomRight {
                                        id,
                                        orig_start: z.start_sec,
                                        orig_end: z.end_sec,
                                        grab_x: p.x,
                                    });
                                }
                            }
                        }
                    }
                } else {
                    // Empty track click -> move playhead
                    let new_t = ((p.x - origin_x) / pps).max(0.0) as f64;
                    app.playhead_sec = new_t.min(total_dur);
                    app.preview_dirty = true;
                    if app.is_playing {
                        app.stop_playback();
                    }
                    if drag_started {
                        app.timeline_drag = Some(TimelineDrag::ScrubPlayhead);
                    }
                }
            }
        }

        // --- INTERACTION: Active Drag Update ---
        if response.dragged() {
            if let (Some(drag), Some(p)) = (app.timeline_drag.clone(), press_pos) {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                let snap_thresh = if app.snap_enabled {
                    (SNAP_PX / pps) as f64
                } else {
                    0.0
                };

                match drag {
                    TimelineDrag::ScrubPlayhead => {
                        let new_t = ((p.x - origin_x) / pps).max(0.0) as f64;
                        app.playhead_sec = new_t.min(total_dur);
                        app.preview_dirty = true;
                    }
                    TimelineDrag::MoveVideo {
                        id,
                        orig_start,
                        grab_x,
                    } => {
                        let dt = ((p.x - grab_x) / pps) as f64;
                        let raw_start = (orig_start + dt).max(0.0);
                        let (snapped, guide) = snap_value(raw_start, &snap_targets, snap_thresh);
                        if let Some(g) = guide {
                            active_snap_x = Some(origin_x + g as f32 * pps);
                        }
                        if let Some(c) =
                            app.project.timeline.video_clips.iter_mut().find(|c| c.id == id)
                        {
                            c.timeline_start_sec = snapped;
                            app.preview_dirty = true;
                        }
                    }
                    TimelineDrag::TrimVideoLeft {
                        id,
                        orig_start,
                        orig_in,
                        orig_dur,
                        grab_x,
                    } => {
                        let dt = ((p.x - grab_x) / pps) as f64;
                        let clamped_dt = dt.clamp(-orig_in, orig_dur - 0.15);
                        if let Some(c) =
                            app.project.timeline.video_clips.iter_mut().find(|c| c.id == id)
                        {
                            c.timeline_start_sec = (orig_start + clamped_dt).max(0.0);
                            c.source_in_sec = (orig_in + clamped_dt).max(0.0);
                            c.duration_sec = (orig_dur - clamped_dt).max(0.15);
                            app.preview_dirty = true;
                        }
                    }
                    TimelineDrag::TrimVideoRight {
                        id,
                        orig_dur,
                        grab_x,
                    } => {
                        let dt = ((p.x - grab_x) / pps) as f64;
                        if let Some(c) =
                            app.project.timeline.video_clips.iter_mut().find(|c| c.id == id)
                        {
                            c.duration_sec = (orig_dur + dt).max(0.15);
                            app.preview_dirty = true;
                        }
                    }
                    TimelineDrag::MoveAudio {
                        id,
                        orig_start,
                        grab_x,
                    } => {
                        let dt = ((p.x - grab_x) / pps) as f64;
                        let raw_start = (orig_start + dt).max(0.0);
                        let (snapped, guide) = snap_value(raw_start, &snap_targets, snap_thresh);
                        if let Some(g) = guide {
                            active_snap_x = Some(origin_x + g as f32 * pps);
                        }
                        // Also allow moving vertically between audio lanes!
                        let new_track = audio_lane_at_y(p.y, &lane_ys);
                        if let Some(c) =
                            app.project.timeline.audio_clips.iter_mut().find(|c| c.id == id)
                        {
                            c.timeline_start_sec = snapped;
                            if let Some(tr) = new_track {
                                c.track = tr;
                            }
                        }
                    }
                    TimelineDrag::TrimAudioLeft {
                        id,
                        orig_start,
                        orig_in,
                        orig_dur,
                        grab_x,
                    } => {
                        let dt = ((p.x - grab_x) / pps) as f64;
                        let clamped_dt = dt.clamp(-orig_in, orig_dur - 0.15);
                        if let Some(c) =
                            app.project.timeline.audio_clips.iter_mut().find(|c| c.id == id)
                        {
                            c.timeline_start_sec = (orig_start + clamped_dt).max(0.0);
                            c.source_in_sec = (orig_in + clamped_dt).max(0.0);
                            c.duration_sec = (orig_dur - clamped_dt).max(0.15);
                        }
                    }
                    TimelineDrag::TrimAudioRight {
                        id,
                        orig_dur,
                        grab_x,
                    } => {
                        let dt = ((p.x - grab_x) / pps) as f64;
                        if let Some(c) =
                            app.project.timeline.audio_clips.iter_mut().find(|c| c.id == id)
                        {
                            c.duration_sec = (orig_dur + dt).max(0.15);
                        }
                    }
                    TimelineDrag::MoveZoom {
                        id,
                        orig_start,
                        orig_end,
                        grab_x,
                    } => {
                        let dt = ((p.x - grab_x) / pps) as f64;
                        let dur = (orig_end - orig_start).max(0.4);
                        let raw_start = (orig_start + dt).max(0.0);
                        let (snapped, guide) = snap_value(raw_start, &snap_targets, snap_thresh);
                        if let Some(g) = guide {
                            active_snap_x = Some(origin_x + g as f32 * pps);
                        }
                        if let Some(z) =
                            app.project.timeline.zoom_segments.iter_mut().find(|z| z.id == id)
                        {
                            z.start_sec = snapped;
                            z.end_sec = snapped + dur;
                            app.preview_dirty = true;
                        }
                    }
                    TimelineDrag::TrimZoomLeft {
                        id,
                        orig_start,
                        orig_end,
                        grab_x,
                    } => {
                        let dt = ((p.x - grab_x) / pps) as f64;
                        if let Some(z) =
                            app.project.timeline.zoom_segments.iter_mut().find(|z| z.id == id)
                        {
                            z.start_sec = (orig_start + dt).clamp(0.0, orig_end - 0.4);
                            app.preview_dirty = true;
                        }
                    }
                    TimelineDrag::TrimZoomRight {
                        id,
                        orig_start,
                        orig_end,
                        grab_x,
                    } => {
                        let dt = ((p.x - grab_x) / pps) as f64;
                        if let Some(z) =
                            app.project.timeline.zoom_segments.iter_mut().find(|z| z.id == id)
                        {
                            z.end_sec = (orig_end + dt).max(orig_start + 0.4);
                            app.preview_dirty = true;
                        }
                    }
                }
            }
        }

        if response.drag_stopped() {
            app.timeline_drag = None;
        }

        // 3. Draw Zoom Segments (lane 0)
        let (zy, zh) = lane_ys[0];
        for seg in &app.project.timeline.zoom_segments {
            let x0 = origin_x + seg.start_sec as f32 * pps;
            let w = (seg.duration_sec() as f32 * pps).max(20.0);
            let r = Rect::from_min_size(Pos2::new(x0, zy + 2.0), Vec2::new(w, zh - 4.0));
            let is_sel = app.selected == SelectedItem::Zoom(seg.id);
            draw_styled_clip(
                &painter,
                r,
                Color32::from_rgb(56, 36, 108),
                theme::ACCENT_PURPLE,
                is_sel,
                &format!("🔍 {:.1}x", seg.scale),
                false,
                seg.id.as_u128() as u64,
            );
        }

        // 4. Draw Video Clips (lane 1)
        let (vy, vh) = lane_ys[1];
        for clip in &app.project.timeline.video_clips {
            let x0 = origin_x + clip.timeline_start_sec as f32 * pps;
            let w = (clip.duration_sec as f32 * pps).max(18.0);
            let r = Rect::from_min_size(Pos2::new(x0, vy + 3.0), Vec2::new(w, vh - 6.0));
            let is_sel = app.selected == SelectedItem::VideoClip(clip.id);
            draw_styled_clip(
                &painter,
                r,
                Color32::from_rgb(35, 42, 86),
                theme::ACCENT_INDIGO,
                is_sel,
                &format!("{}  •  {:.1}s", clip.name, clip.duration_sec),
                false,
                clip.id.as_u128() as u64,
            );
        }

        // 5. Draw Audio Clips (lanes 2..=5) with subtle waveform bars!
        for clip in &app.project.timeline.audio_clips {
            let lane_idx = 2 + clip.track.track_index();
            let (ay, ah) = lane_ys[lane_idx];
            let x0 = origin_x + clip.timeline_start_sec as f32 * pps;
            let w = (clip.duration_sec as f32 * pps).max(18.0);
            let r = Rect::from_min_size(Pos2::new(x0, ay + 2.0), Vec2::new(w, ah - 4.0));
            let is_sel = app.selected == SelectedItem::AudioClip(clip.id);

            let (fill, accent) = match clip.track {
                AudioTrackKind::SystemAudio => (Color32::from_rgb(16, 56, 48), theme::ACCENT_EMERALD),
                AudioTrackKind::Microphone => (Color32::from_rgb(66, 45, 16), theme::ACCENT_AMBER),
                AudioTrackKind::Voiceover => (Color32::from_rgb(76, 24, 52), theme::ACCENT_ROSE),
                AudioTrackKind::Music => (Color32::from_rgb(14, 52, 68), theme::ACCENT_CYAN),
            };
            let label = if clip.muted {
                format!("🔇 {}", clip.name)
            } else {
                format!("{}  ({:.1}s)", clip.name, clip.duration_sec)
            };
            draw_styled_clip(
                &painter,
                r,
                fill,
                accent,
                is_sel,
                &label,
                !clip.muted,
                clip.id.as_u128() as u64,
            );
        }

        // 6. Magnetic Snap Guide Line
        if let Some(sx) = active_snap_x {
            painter.line_segment(
                [Pos2::new(sx, origin_y), Pos2::new(sx, rect.max.y)],
                Stroke::new(1.5_f32, theme::ACCENT_AMBER),
            );
        }

        // 7. Playhead Shield & Needle
        let px = origin_x + app.playhead_sec as f32 * pps;
        painter.line_segment(
            [Pos2::new(px, origin_y + 14.0), Pos2::new(px, rect.max.y)],
            Stroke::new(2.0_f32, theme::ACCENT_RECORD),
        );
        let head = Rect::from_center_size(Pos2::new(px, origin_y + 8.0), Vec2::new(12.0, 14.0));
        painter.rect_filled(head, CornerRadius::same(3), theme::ACCENT_RECORD);
    });
}

#[allow(clippy::too_many_arguments)]
fn draw_styled_clip(
    painter: &egui::Painter,
    rect: Rect,
    bg_fill: Color32,
    accent: Color32,
    selected: bool,
    label: &str,
    draw_waveform: bool,
    seed: u64,
) {
    let radius = CornerRadius::same(6);
    painter.rect_filled(rect, radius, bg_fill);

    // Subtle decorative waveform bars for audio clips
    if draw_waveform && rect.width() > 28.0 {
        let wave_col = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 58);
        let step = 4.0;
        let mut x = rect.min.x + 8.0;
        let mut i = 0u64;
        let mid_y = rect.center().y;
        let max_h = (rect.height() * 0.38).max(3.0);
        while x < rect.max.x - 6.0 {
            let hash = (seed.wrapping_mul(6364136223846793005).wrapping_add(i * 1442695040888963407) >> 32) as f32;
            let amp = (0.25 + (hash % 100.0) / 130.0).min(1.0);
            let h = max_h * amp;
            painter.line_segment(
                [Pos2::new(x, mid_y - h), Pos2::new(x, mid_y + h)],
                Stroke::new(2.0_f32, wave_col),
            );
            x += step;
            i += 1;
        }
    }

    // Bright left accent bar
    let bar = Rect::from_min_size(rect.min, Vec2::new(4.0, rect.height()));
    painter.rect_filled(bar, CornerRadius::same(2), accent);

    // Border (bright white when selected, subtle accent otherwise)
    let stroke = if selected {
        Stroke::new(1.6_f32, Color32::WHITE)
    } else {
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 120))
    };
    painter.rect_stroke(rect, radius, stroke, egui::StrokeKind::Inside);

    // Trim edge handles when selected
    if selected && rect.width() > 24.0 {
        let handle_l = Rect::from_center_size(
            Pos2::new(rect.min.x + 4.0, rect.center().y),
            Vec2::new(3.0, rect.height() * 0.45),
        );
        let handle_r = Rect::from_center_size(
            Pos2::new(rect.max.x - 4.0, rect.center().y),
            Vec2::new(3.0, rect.height() * 0.45),
        );
        painter.rect_filled(handle_l, CornerRadius::same(2), Color32::WHITE);
        painter.rect_filled(handle_r, CornerRadius::same(2), Color32::WHITE);
    }

    // Clipped label text
    if rect.width() > 26.0 {
        let clip_painter = painter.with_clip_rect(rect.shrink2(Vec2::new(6.0, 0.0)));
        clip_painter.text(
            rect.left_center() + Vec2::new(10.0, 0.0),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(11.5),
            Color32::WHITE,
        );
    }
}

enum TimelineHit {
    ZoomBody(uuid::Uuid),
    ZoomLeft(uuid::Uuid),
    ZoomRight(uuid::Uuid),
    VideoBody(uuid::Uuid),
    VideoLeft(uuid::Uuid),
    VideoRight(uuid::Uuid),
    AudioBody(uuid::Uuid),
    AudioLeft(uuid::Uuid),
    AudioRight(uuid::Uuid),
}

fn hit_test_timeline(
    app: &RushCutApp,
    p: Pos2,
    origin_x: f32,
    pps: f32,
    lane_ys: &[(f32, f32)],
) -> Option<TimelineHit> {
    // 1. Zoom lane (0)
    let (zy, zh) = lane_ys[0];
    if p.y >= zy && p.y <= zy + zh {
        for seg in app.project.timeline.zoom_segments.iter().rev() {
            let x0 = origin_x + seg.start_sec as f32 * pps;
            let w = (seg.duration_sec() as f32 * pps).max(20.0);
            if p.x >= x0 && p.x <= x0 + w {
                if p.x - x0 <= EDGE_GRAB_PX {
                    return Some(TimelineHit::ZoomLeft(seg.id));
                } else if (x0 + w) - p.x <= EDGE_GRAB_PX {
                    return Some(TimelineHit::ZoomRight(seg.id));
                } else {
                    return Some(TimelineHit::ZoomBody(seg.id));
                }
            }
        }
    }

    // 2. Video lane (1)
    let (vy, vh) = lane_ys[1];
    if p.y >= vy && p.y <= vy + vh {
        for clip in app.project.timeline.video_clips.iter().rev() {
            let x0 = origin_x + clip.timeline_start_sec as f32 * pps;
            let w = (clip.duration_sec as f32 * pps).max(18.0);
            if p.x >= x0 && p.x <= x0 + w {
                if p.x - x0 <= EDGE_GRAB_PX {
                    return Some(TimelineHit::VideoLeft(clip.id));
                } else if (x0 + w) - p.x <= EDGE_GRAB_PX {
                    return Some(TimelineHit::VideoRight(clip.id));
                } else {
                    return Some(TimelineHit::VideoBody(clip.id));
                }
            }
        }
    }

    // 3. Audio lanes (2..=5)
    for clip in app.project.timeline.audio_clips.iter().rev() {
        let lane_idx = 2 + clip.track.track_index();
        let (ay, ah) = lane_ys[lane_idx];
        if p.y >= ay && p.y <= ay + ah {
            let x0 = origin_x + clip.timeline_start_sec as f32 * pps;
            let w = (clip.duration_sec as f32 * pps).max(18.0);
            if p.x >= x0 && p.x <= x0 + w {
                if p.x - x0 <= EDGE_GRAB_PX {
                    return Some(TimelineHit::AudioLeft(clip.id));
                } else if (x0 + w) - p.x <= EDGE_GRAB_PX {
                    return Some(TimelineHit::AudioRight(clip.id));
                } else {
                    return Some(TimelineHit::AudioBody(clip.id));
                }
            }
        }
    }

    None
}

fn audio_lane_at_y(y: f32, lane_ys: &[(f32, f32)]) -> Option<AudioTrackKind> {
    let lanes = [
        (2, AudioTrackKind::SystemAudio),
        (3, AudioTrackKind::Microphone),
        (4, AudioTrackKind::Voiceover),
        (5, AudioTrackKind::Music),
    ];
    for (idx, kind) in lanes {
        let (ly, lh) = lane_ys[idx];
        if y >= ly && y <= ly + lh {
            return Some(kind);
        }
    }
    None
}

fn collect_snap_points(app: &RushCutApp) -> Vec<f64> {
    let mut pts = vec![0.0, app.playhead_sec];
    for c in &app.project.timeline.video_clips {
        pts.push(c.timeline_start_sec);
        pts.push(c.timeline_end_sec());
    }
    for c in &app.project.timeline.audio_clips {
        pts.push(c.timeline_start_sec);
        pts.push(c.timeline_end_sec());
    }
    pts
}

fn snap_value(val: f64, targets: &[f64], thresh: f64) -> (f64, Option<f64>) {
    if thresh <= 0.0 {
        return (val, None);
    }
    let mut best = val;
    let mut best_dist = thresh;
    let mut snapped = None;
    for &t in targets {
        let d = (val - t).abs();
        if d < best_dist {
            best_dist = d;
            best = t;
            snapped = Some(t);
        }
    }
    (best, snapped)
}

fn show_inspector(ui: &mut egui::Ui, app: &mut RushCutApp) {
    // 1. Selected Item Card
    theme::studio_card(ui, |ui| match app.selected {
        SelectedItem::Zoom(id) => {
            theme::section_label(ui, "Cap-Style Zoom");
            ui.add_space(4.0);
            ui.label(
                RichText::new("Click anywhere on the preview to aim the zoom target.")
                    .size(11.5)
                    .color(theme::ACCENT_PURPLE),
            );
            ui.add_space(6.0);
            let mut changed = false;
            let mut delete_me = false;
            if let Some(seg) = app
                .project
                .timeline
                .zoom_segments
                .iter_mut()
                .find(|z| z.id == id)
            {
                changed |= ui
                    .add(egui::Slider::new(&mut seg.scale, 1.1..=3.5).text("Scale"))
                    .changed();
                changed |= ui
                    .add(egui::Slider::new(&mut seg.target_x, 0.0..=1.0).text("Target X"))
                    .changed();
                changed |= ui
                    .add(egui::Slider::new(&mut seg.target_y, 0.0..=1.0).text("Target Y"))
                    .changed();
                ui.horizontal(|ui| {
                    changed |= ui
                        .add(
                            egui::DragValue::new(&mut seg.start_sec)
                                .speed(0.05)
                                .prefix("In ")
                                .suffix("s"),
                        )
                        .changed();
                    changed |= ui
                        .add(
                            egui::DragValue::new(&mut seg.end_sec)
                                .speed(0.05)
                                .prefix("Out ")
                                .suffix("s"),
                        )
                        .changed();
                });
                seg.end_sec = seg.end_sec.max(seg.start_sec + 0.4);
                changed |= ui
                    .add(egui::Slider::new(&mut seg.transition_in_sec, 0.1..=1.0).text("Ease In"))
                    .changed();
                changed |= ui
                    .add(egui::Slider::new(&mut seg.transition_out_sec, 0.1..=1.0).text("Ease Out"))
                    .changed();

                ui.horizontal(|ui| {
                    ui.label("Curve:");
                    changed |= ui
                        .selectable_value(&mut seg.easing, ZoomEasing::Snappy, "Snappy")
                        .changed();
                    changed |= ui
                        .selectable_value(&mut seg.easing, ZoomEasing::Smooth, "Smooth")
                        .changed();
                    changed |= ui
                        .selectable_value(&mut seg.easing, ZoomEasing::Linear, "Linear")
                        .changed();
                });

                ui.add_space(6.0);
                if ui.button("🗑 Delete Zoom").clicked() {
                    delete_me = true;
                }
            }
            if delete_me {
                app.project.timeline.delete_zoom(id);
                app.selected = SelectedItem::None;
                changed = true;
            }
            if changed {
                app.preview_dirty = true;
            }
        }
        SelectedItem::VideoClip(id) => {
            theme::section_label(ui, "Video Clip");
            ui.add_space(6.0);
            let mut changed = false;
            let mut delete_me = false;
            if let Some(clip) = app
                .project
                .timeline
                .video_clips
                .iter_mut()
                .find(|c| c.id == id)
            {
                ui.text_edit_singleline(&mut clip.name);
                ui.horizontal(|ui| {
                    changed |= ui
                        .add(
                            egui::DragValue::new(&mut clip.timeline_start_sec)
                                .speed(0.05)
                                .range(0.0..=7200.0)
                                .prefix("Start ")
                                .suffix("s"),
                        )
                        .changed();
                    changed |= ui
                        .add(
                            egui::DragValue::new(&mut clip.duration_sec)
                                .speed(0.05)
                                .range(0.1..=7200.0)
                                .prefix("Dur ")
                                .suffix("s"),
                        )
                        .changed();
                });
                changed |= ui
                    .add(
                        egui::DragValue::new(&mut clip.source_in_sec)
                            .speed(0.05)
                            .range(0.0..=7200.0)
                            .prefix("Trim In: ")
                            .suffix("s"),
                    )
                    .changed();
                changed |= ui
                    .add(egui::Slider::new(&mut clip.speed, 0.25..=3.0).text("Speed"))
                    .changed();
                ui.add(egui::Slider::new(&mut clip.volume, 0.0..=2.0).text("Volume"));
                ui.checkbox(&mut clip.muted, "Mute original audio");
                ui.add_space(6.0);
                if ui.button("🗑 Ripple Delete").clicked() {
                    delete_me = true;
                }
            }
            if delete_me {
                app.project.timeline.delete_video_clip(id, true);
                app.selected = SelectedItem::None;
                changed = true;
            }
            if changed {
                app.preview_dirty = true;
            }
        }
        SelectedItem::AudioClip(id) => {
            theme::section_label(ui, "Audio / Voiceover Clip");
            ui.add_space(6.0);
            let mut delete_me = false;
            if let Some(clip) = app
                .project
                .timeline
                .audio_clips
                .iter_mut()
                .find(|c| c.id == id)
            {
                ui.text_edit_singleline(&mut clip.name);
                ui.label(
                    RichText::new(format!("Track: {} (drag vertically to switch)", clip.track.label()))
                        .size(11.0)
                        .color(theme::TEXT_MUTED),
                );
                ui.horizontal(|ui| {
                    ui.add(
                        egui::DragValue::new(&mut clip.timeline_start_sec)
                            .speed(0.05)
                            .range(0.0..=7200.0)
                            .prefix("Start ")
                            .suffix("s"),
                    );
                    ui.add(
                        egui::DragValue::new(&mut clip.duration_sec)
                            .speed(0.05)
                            .range(0.1..=7200.0)
                            .prefix("Dur ")
                            .suffix("s"),
                    );
                });
                ui.add(egui::Slider::new(&mut clip.volume, 0.0..=2.5).text("Volume"));
                ui.add(egui::Slider::new(&mut clip.fade_in_sec, 0.0..=2.0).text("Fade In"));
                ui.add(egui::Slider::new(&mut clip.fade_out_sec, 0.0..=2.0).text("Fade Out"));
                ui.checkbox(&mut clip.duck_other_tracks, "Auto-duck System/Music");
                ui.checkbox(&mut clip.muted, "Mute clip");
                ui.add_space(6.0);
                if ui.button("🗑 Delete Audio").clicked() {
                    delete_me = true;
                }
            }
            if delete_me {
                app.project.timeline.delete_audio_clip(id);
                app.selected = SelectedItem::None;
            }
        }
        SelectedItem::None => {
            theme::section_label(ui, "Inspector");
            ui.add_space(4.0);
            ui.label(
                RichText::new(
                    "Click any video rush, audio clip, or zoom pill on the timeline to inspect or drag it freely.",
                )
                .size(12.0)
                .color(theme::TEXT_MUTED),
            );
        }
    });

    ui.add_space(10.0);

    // 2. Cap-Style Canvas Beautifier Card
    theme::studio_card(ui, |ui| {
        theme::section_label(ui, "Cap-Style Canvas");
        ui.add_space(6.0);
        let mut style_changed = false;
        ui.horizontal_wrapped(|ui| {
            if ui.small_button("Midnight").clicked() {
                app.project.canvas = CanvasStyle::midnight_indigo();
                style_changed = true;
            }
            if ui.small_button("Sunset").clicked() {
                app.project.canvas = CanvasStyle::sunset_coral();
                style_changed = true;
            }
            if ui.small_button("Emerald").clicked() {
                app.project.canvas = CanvasStyle::emerald_studio();
                style_changed = true;
            }
            if ui.small_button("Full Bleed").clicked() {
                app.project.canvas = CanvasStyle::full_bleed();
                style_changed = true;
            }
        });

        ui.add_space(4.0);
        style_changed |= ui
            .add(egui::Slider::new(&mut app.project.canvas.padding_px, 0..=140).text("Padding"))
            .changed();
        style_changed |= ui
            .add(
                egui::Slider::new(&mut app.project.canvas.corner_radius_px, 0..=48)
                    .text("Corners"),
            )
            .changed();
        style_changed |= ui
            .checkbox(&mut app.project.canvas.shadow_enabled, "Drop Shadow")
            .changed();
        style_changed |= ui
            .checkbox(&mut app.project.canvas.cursor_highlight, "Cursor Spotlight")
            .changed();
        style_changed |= ui
            .checkbox(&mut app.project.canvas.click_ripples, "Click Ripples")
            .changed();

        if style_changed {
            app.preview_dirty = true;
        }
    });
}

fn fmt_time(sec: f64) -> String {
    let total = sec.max(0.0);
    let mins = (total / 60.0).floor() as u32;
    let secs = total - (mins as f64) * 60.0;
    format!("{:02}:{:04.1}", mins, secs)
}
