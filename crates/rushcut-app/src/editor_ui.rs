use crate::app::{RushCutApp, SelectedItem};
use crate::theme;
use egui::{Color32, CornerRadius, Pos2, ProgressBar, Rect, RichText, ScrollArea, Sense, Stroke, Vec2};
use rushcut_core::{evaluate_zoom, AudioTrackKind, CanvasStyle, ZoomEasing};

pub fn show(ctx: &egui::Context, app: &mut RushCutApp) {
    // Right Inspector Panel (Zoom, Canvas Beautifier, Clip & Audio Properties)
    egui::SidePanel::right("editor_inspector")
        .exact_width(310.0)
        .show(ctx, |ui| {
            ScrollArea::vertical().show(ui, |ui| {
                ui.add_space(6.0);
                show_inspector(ui, app);
            });
        });

    // Bottom Multi-Track Timeline Panel
    egui::TopBottomPanel::bottom("editor_timeline")
        .resizable(true)
        .default_height(290.0)
        .min_height(210.0)
        .show(ctx, |ui| {
            show_timeline(ui, app);
        });

    // Center Video Preview Viewport
    egui::CentralPanel::default().show(ctx, |ui| {
        show_preview_viewport(ui, app);
    });
}

fn show_preview_viewport(ui: &mut egui::Ui, app: &mut RushCutApp) {
    // Transport & Quick Actions Toolbar
    ui.horizontal_wrapped(|ui| {
        let play_label = if app.is_playing { "⏸ Pause" } else { "▶ Play" };
        if ui
            .add(egui::Button::new(RichText::new(play_label).strong()).fill(theme::ACCENT_INDIGO))
            .clicked()
        {
            app.toggle_playback();
        }
        if ui.button("⏮").on_hover_text("Jump to start").clicked() {
            app.stop_playback();
            app.playhead_sec = 0.0;
            app.preview_dirty = true;
        }

        ui.label(
            RichText::new(format!(
                "{} / {}",
                fmt_time(app.playhead_sec),
                fmt_time(app.project.timeline.total_duration_sec())
            ))
            .monospace()
            .strong(),
        );

        ui.separator();

        if ui
            .button("✂ Split (S)")
            .on_hover_text("Razor-cut video & audio at playhead")
            .clicked()
        {
            if app.project.timeline.split_at(app.playhead_sec, true) {
                app.preview_dirty = true;
            }
        }

        if ui
            .add(egui::Button::new("🔍 + Zoom (Z)").fill(theme::ACCENT_PURPLE))
            .on_hover_text("Add Cap-style smooth zoom at playhead")
            .clicked()
        {
            app.add_zoom_at_playhead();
        }

        if ui
            .button("✨ Auto-Zoom Clicks")
            .on_hover_text("Automatically place smooth zooms where you clicked during recording")
            .clicked()
        {
            app.auto_generate_zooms();
        }

        ui.separator();

        // Add Audio Over Video!
        if ui
            .button("🎵 + Audio Over Video")
            .on_hover_text("Import WAV/MP3 narration or music at playhead")
            .clicked()
        {
            app.import_audio_overlay_dialog(AudioTrackKind::Voiceover);
        }

        let vo_recording = app.voiceover_recorder.is_some();
        let vo_btn = egui::Button::new(
            RichText::new(if vo_recording {
                "■ Stop Voiceover"
            } else {
                "🎙 Record Voiceover"
            })
            .color(Color32::WHITE),
        )
        .fill(if vo_recording {
            theme::ACCENT_RECORD
        } else {
            theme::BG_CARD
        });
        if ui
            .add(vo_btn)
            .on_hover_text("Record live microphone narration directly over the video")
            .clicked()
        {
            app.toggle_live_voiceover();
        }

        if vo_recording {
            ui.add(
                ProgressBar::new(app.voiceover_meter.get())
                    .desired_width(60.0)
                    .desired_height(10.0)
                    .fill(theme::ACCENT_RECORD),
            );
        }
    });

    ui.separator();

    // Preview Canvas
    let avail = ui.available_size();
    let aspect = 16.0 / 9.0;
    let w = (avail.x - 16.0).min((avail.y - 24.0) * aspect).max(200.0);
    let h = w / aspect;

    ui.centered_and_justified(|ui| {
        let (rect, response) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
        let painter = ui.painter_at(rect);

        if let Some(ref tex) = app.editor_preview_tex {
            painter.image(
                tex.id(),
                rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            painter.rect_filled(rect, CornerRadius::same(10), Color32::from_rgb(16, 18, 26));
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Record a rush or import a video to start editing",
                egui::FontId::proportional(16.0),
                theme::TEXT_MUTED,
            );
        }

        // If a zoom segment is selected, allow clicking directly on the preview to set its focal target!
        if let SelectedItem::Zoom(zoom_id) = app.selected {
            if let Some(seg) = app
                .project
                .timeline
                .zoom_segments
                .iter_mut()
                .find(|z| z.id == zoom_id)
            {
                if response.clicked() {
                    if let Some(pos) = response.interact_pointer_pos() {
                        seg.target_x = ((pos.x - rect.min.x) / rect.width()).clamp(0.0, 1.0);
                        seg.target_y = ((pos.y - rect.min.y) / rect.height()).clamp(0.0, 1.0);
                        app.preview_dirty = true;
                    }
                }
                // Draw focal crosshair overlay
                let fx = rect.min.x + seg.target_x * rect.width();
                let fy = rect.min.y + seg.target_y * rect.height();
                painter.circle_stroke(
                    Pos2::new(fx, fy),
                    14.0,
                    Stroke::new(2.0_f32, theme::ACCENT_PURPLE),
                );
                painter.circle_filled(Pos2::new(fx, fy), 3.0, Color32::WHITE);
            }
        }

        // Live zoom badge in top-left of preview
        let vp = evaluate_zoom(&app.project.timeline.zoom_segments, app.playhead_sec);
        if vp.scale > 1.01 {
            let badge_rect = Rect::from_min_size(rect.min + Vec2::new(10.0, 10.0), Vec2::new(82.0, 22.0));
            painter.rect_filled(badge_rect, CornerRadius::same(6), Color32::from_rgba_unmultiplied(168, 85, 247, 210));
            painter.text(
                badge_rect.center(),
                egui::Align2::CENTER_CENTER,
                format!("ZOOM {:.2}x", vp.scale),
                egui::FontId::monospace(11.5),
                Color32::WHITE,
            );
        }
    });
}

fn show_timeline(ui: &mut egui::Ui, app: &mut RushCutApp) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("TIMELINE").strong().color(theme::TEXT_MUTED));
        ui.add(
            egui::Slider::new(&mut app.timeline_px_per_sec, 20.0..=180.0)
                .text("Scale")
                .show_value(false),
        );
        if ui.small_button("+ Video Rush").clicked() {
            app.import_video_dialog();
        }
        if ui.small_button("+ Music / SFX").clicked() {
            app.import_audio_overlay_dialog(AudioTrackKind::Music);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                RichText::new("Shortcuts: Space = Play | S = Split | Z = Add Zoom | Del = Ripple Delete")
                    .size(11.0)
                    .color(theme::TEXT_MUTED),
            );
        });
    });
    ui.separator();

    let total_dur = app.project.timeline.total_duration_sec().max(15.0) + 5.0;
    let pps = app.timeline_px_per_sec;
    let label_col_w = 115.0;
    let tracks_width = (total_dur as f32 * pps).max(ui.available_width() - label_col_w - 20.0);

    let track_defs: &[(&str, f32)] = &[
        ("Zooms", 30.0),
        ("Video Rushes", 46.0),
        ("System Audio", 34.0),
        ("Microphone", 34.0),
        ("Voiceover / Audio", 34.0),
        ("Music / SFX", 30.0),
    ];
    let ruler_h = 24.0;
    let total_h: f32 = ruler_h + track_defs.iter().map(|(_, h)| *h + 4.0).sum::<f32>() + 12.0;

    ScrollArea::both().show(ui, |ui| {
        let (rect, response) = ui.allocate_exact_size(
            Vec2::new(label_col_w + tracks_width, total_h),
            Sense::click_and_drag(),
        );
        let painter = ui.painter_at(rect);

        // Background
        painter.rect_filled(rect, 0.0, Color32::from_rgb(14, 16, 22));

        let origin_x = rect.min.x + label_col_w;
        let origin_y = rect.min.y;

        // 1. Time Ruler
        let ruler_rect = Rect::from_min_size(Pos2::new(origin_x, origin_y), Vec2::new(tracks_width, ruler_h));
        painter.rect_filled(ruler_rect, 0.0, theme::BG_PANEL);

        let step_sec = if pps > 90.0 { 1.0 } else if pps > 40.0 { 2.0 } else { 5.0 };
        let mut t = 0.0;
        while t <= total_dur {
            let x = origin_x + (t as f32) * pps;
            painter.line_segment(
                [Pos2::new(x, origin_y + ruler_h - 8.0), Pos2::new(x, origin_y + ruler_h)],
                Stroke::new(1.0_f32, theme::TEXT_MUTED),
            );
            painter.text(
                Pos2::new(x + 3.0, origin_y + 4.0),
                egui::Align2::LEFT_TOP,
                fmt_time(t),
                egui::FontId::monospace(10.5),
                theme::TEXT_MUTED,
            );
            t += step_sec;
        }

        // Scrub playhead when clicking/dragging in ruler or empty area
        let mut clicked_item = false;
        let pointer_pos = response.interact_pointer_pos();
        let clicked = response.clicked();

        // 2. Draw track lanes & headers
        let mut lane_ys = Vec::new();
        let mut cur_y = origin_y + ruler_h + 4.0;
        for (idx, (name, h)) in track_defs.iter().enumerate() {
            lane_ys.push((cur_y, *h));
            let hdr = Rect::from_min_size(Pos2::new(rect.min.x, cur_y), Vec2::new(label_col_w - 4.0, *h));
            painter.rect_filled(hdr, CornerRadius::same(4), theme::BG_PANEL);
            painter.text(
                hdr.left_center() + Vec2::new(8.0, 0.0),
                egui::Align2::LEFT_CENTER,
                *name,
                egui::FontId::proportional(11.5),
                theme::TEXT_MUTED,
            );

            let lane = Rect::from_min_size(Pos2::new(origin_x, cur_y), Vec2::new(tracks_width, *h));
            let lane_bg = if idx % 2 == 0 {
                Color32::from_rgb(18, 21, 29)
            } else {
                Color32::from_rgb(15, 18, 25)
            };
            painter.rect_filled(lane, CornerRadius::same(3), lane_bg);
            cur_y += *h + 4.0;
        }

        // 3. Draw Zoom Segments (lane 0)
        let (zy, zh) = lane_ys[0];
        for seg in &app.project.timeline.zoom_segments {
            let x0 = origin_x + seg.start_sec as f32 * pps;
            let w = (seg.duration_sec() as f32 * pps).max(16.0);
            let r = Rect::from_min_size(Pos2::new(x0, zy + 2.0), Vec2::new(w, zh - 4.0));
            let is_sel = app.selected == SelectedItem::Zoom(seg.id);
            painter.rect_filled(
                r,
                CornerRadius::same(5),
                if is_sel { theme::ACCENT_PURPLE } else { Color32::from_rgb(112, 56, 178) },
            );
            if is_sel {
                painter.rect_stroke(r, CornerRadius::same(5), Stroke::new(1.5_f32, Color32::WHITE), egui::StrokeKind::Inside);
            }
            painter.text(
                r.left_center() + Vec2::new(6.0, 0.0),
                egui::Align2::LEFT_CENTER,
                format!("🔍 {:.1}x", seg.scale),
                egui::FontId::proportional(11.0),
                Color32::WHITE,
            );
            if clicked && pointer_pos.map(|p| r.contains(p)).unwrap_or(false) {
                app.selected = SelectedItem::Zoom(seg.id);
                clicked_item = true;
            }
        }

        // 4. Draw Video Clips (lane 1)
        let (vy, vh) = lane_ys[1];
        for clip in &app.project.timeline.video_clips {
            let x0 = origin_x + clip.timeline_start_sec as f32 * pps;
            let w = (clip.duration_sec as f32 * pps).max(12.0);
            let r = Rect::from_min_size(Pos2::new(x0, vy + 2.0), Vec2::new(w, vh - 4.0));
            let is_sel = app.selected == SelectedItem::VideoClip(clip.id);
            painter.rect_filled(
                r,
                CornerRadius::same(6),
                if is_sel { theme::ACCENT_INDIGO } else { Color32::from_rgb(56, 65, 148) },
            );
            if is_sel {
                painter.rect_stroke(r, CornerRadius::same(6), Stroke::new(1.5_f32, Color32::WHITE), egui::StrokeKind::Inside);
            }
            painter.text(
                r.left_center() + Vec2::new(8.0, 0.0),
                egui::Align2::LEFT_CENTER,
                format!("{} ({:.1}s)", clip.name, clip.duration_sec),
                egui::FontId::proportional(12.0),
                Color32::WHITE,
            );
            if clicked && pointer_pos.map(|p| r.contains(p)).unwrap_or(false) {
                app.selected = SelectedItem::VideoClip(clip.id);
                clicked_item = true;
            }
        }

        // 5. Draw Audio Clips (lanes 2..=5)
        for clip in &app.project.timeline.audio_clips {
            let lane_idx = 2 + clip.track.track_index();
            let (ay, ah) = lane_ys[lane_idx];
            let x0 = origin_x + clip.timeline_start_sec as f32 * pps;
            let w = (clip.duration_sec as f32 * pps).max(12.0);
            let r = Rect::from_min_size(Pos2::new(x0, ay + 2.0), Vec2::new(w, ah - 4.0));
            let is_sel = app.selected == SelectedItem::AudioClip(clip.id);
            let base_col = match clip.track {
                AudioTrackKind::SystemAudio => Color32::from_rgb(16, 128, 96),
                AudioTrackKind::Microphone => Color32::from_rgb(180, 114, 18),
                AudioTrackKind::Voiceover => Color32::from_rgb(190, 48, 110),
                AudioTrackKind::Music => Color32::from_rgb(24, 132, 168),
            };
            painter.rect_filled(r, CornerRadius::same(5), base_col);
            if is_sel {
                painter.rect_stroke(r, CornerRadius::same(5), Stroke::new(1.5_f32, Color32::WHITE), egui::StrokeKind::Inside);
            }
            let prefix = if clip.muted { "🔇 " } else { "🔊 " };
            painter.text(
                r.left_center() + Vec2::new(6.0, 0.0),
                egui::Align2::LEFT_CENTER,
                format!("{}{}", prefix, clip.name),
                egui::FontId::proportional(11.0),
                Color32::WHITE,
            );
            if clicked && pointer_pos.map(|p| r.contains(p)).unwrap_or(false) {
                app.selected = SelectedItem::AudioClip(clip.id);
                clicked_item = true;
            }
        }

        // Scrubbing playhead
        if (response.dragged() || (clicked && !clicked_item))
            && pointer_pos.map(|p| p.x >= origin_x).unwrap_or(false)
        {
            if let Some(pos) = pointer_pos {
                let new_t = ((pos.x - origin_x) / pps).max(0.0) as f64;
                app.playhead_sec = new_t.min(total_dur);
                app.preview_dirty = true;
                if app.is_playing {
                    app.stop_playback();
                }
            }
        }

        // 6. Playhead vertical needle
        let px = origin_x + app.playhead_sec as f32 * pps;
        painter.line_segment(
            [Pos2::new(px, origin_y), Pos2::new(px, rect.max.y)],
            Stroke::new(2.0_f32, theme::ACCENT_RECORD),
        );
        painter.circle_filled(Pos2::new(px, origin_y + 6.0), 5.0, theme::ACCENT_RECORD);
    });
}

fn show_inspector(ui: &mut egui::Ui, app: &mut RushCutApp) {
    // 1. Selected Item Inspector
    match app.selected {
        SelectedItem::Zoom(id) => {
            ui.heading("🔍 Cap-Style Zoom");
            ui.label(
                RichText::new("Tip: Click anywhere on the video preview to aim the zoom target!")
                    .size(11.5)
                    .color(theme::ACCENT_PURPLE),
            );
            ui.add_space(4.0);
            let mut changed = false;
            let mut delete_me = false;
            if let Some(seg) = app
                .project
                .timeline
                .zoom_segments
                .iter_mut()
                .find(|z| z.id == id)
            {
                changed |= ui.add(egui::Slider::new(&mut seg.scale, 1.1..=3.5).text("Zoom Scale")).changed();
                changed |= ui.add(egui::Slider::new(&mut seg.target_x, 0.0..=1.0).text("Target X")).changed();
                changed |= ui.add(egui::Slider::new(&mut seg.target_y, 0.0..=1.0).text("Target Y")).changed();
                changed |= ui.add(egui::DragValue::new(&mut seg.start_sec).speed(0.05).prefix("Start: ").suffix("s")).changed();
                changed |= ui.add(egui::DragValue::new(&mut seg.end_sec).speed(0.05).prefix("End: ").suffix("s")).changed();
                seg.end_sec = seg.end_sec.max(seg.start_sec + 0.4);
                changed |= ui.add(egui::Slider::new(&mut seg.transition_in_sec, 0.1..=1.0).text("Ease In (s)")).changed();
                changed |= ui.add(egui::Slider::new(&mut seg.transition_out_sec, 0.1..=1.0).text("Ease Out (s)")).changed();

                ui.horizontal(|ui| {
                    ui.label("Curve:");
                    changed |= ui.selectable_value(&mut seg.easing, ZoomEasing::Snappy, "Snappy").changed();
                    changed |= ui.selectable_value(&mut seg.easing, ZoomEasing::Smooth, "Smooth").changed();
                    changed |= ui.selectable_value(&mut seg.easing, ZoomEasing::Linear, "Linear").changed();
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
            ui.separator();
        }
        SelectedItem::VideoClip(id) => {
            ui.heading("🎬 Video Clip");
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
                changed |= ui.add(egui::DragValue::new(&mut clip.timeline_start_sec).speed(0.05).prefix("Start: ").suffix("s")).changed();
                changed |= ui.add(egui::DragValue::new(&mut clip.source_in_sec).speed(0.05).prefix("Trim In: ").suffix("s")).changed();
                changed |= ui.add(egui::DragValue::new(&mut clip.duration_sec).speed(0.05).range(0.1..=7200.0).prefix("Duration: ").suffix("s")).changed();
                changed |= ui.add(egui::Slider::new(&mut clip.speed, 0.25..=3.0).text("Speed")).changed();
                ui.add(egui::Slider::new(&mut clip.volume, 0.0..=2.0).text("Audio Vol"));
                ui.checkbox(&mut clip.muted, "Mute clip audio");
                ui.add_space(6.0);
                if ui.button("🗑 Ripple Delete Clip").clicked() {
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
            ui.separator();
        }
        SelectedItem::AudioClip(id) => {
            ui.heading("🔊 Audio / Voiceover Clip");
            let mut delete_me = false;
            if let Some(clip) = app
                .project
                .timeline
                .audio_clips
                .iter_mut()
                .find(|c| c.id == id)
            {
                ui.text_edit_singleline(&mut clip.name);
                ui.label(RichText::new(clip.track.label()).size(11.5).color(theme::TEXT_MUTED));
                ui.add(egui::DragValue::new(&mut clip.timeline_start_sec).speed(0.05).range(0.0..=7200.0).prefix("Start: ").suffix("s"));
                ui.add(egui::DragValue::new(&mut clip.source_in_sec).speed(0.05).range(0.0..=7200.0).prefix("Trim In: ").suffix("s"));
                ui.add(egui::DragValue::new(&mut clip.duration_sec).speed(0.05).range(0.1..=7200.0).prefix("Duration: ").suffix("s"));
                ui.add(egui::Slider::new(&mut clip.volume, 0.0..=2.5).text("Volume"));
                ui.add(egui::Slider::new(&mut clip.fade_in_sec, 0.0..=2.0).text("Fade In"));
                ui.add(egui::Slider::new(&mut clip.fade_out_sec, 0.0..=2.0).text("Fade Out"));
                ui.checkbox(&mut clip.duck_other_tracks, "Auto-duck System/Music when speaking");
                ui.checkbox(&mut clip.muted, "Mute");
                ui.add_space(6.0);
                if ui.button("🗑 Delete Audio Clip").clicked() {
                    delete_me = true;
                }
            }
            if delete_me {
                app.project.timeline.delete_audio_clip(id);
                app.selected = SelectedItem::None;
            }
            ui.separator();
        }
        SelectedItem::None => {
            ui.heading("Inspector");
            ui.label(
                RichText::new("Select a video clip, audio overlay, or zoom pill on the timeline to edit it.")
                    .size(12.0)
                    .color(theme::TEXT_MUTED),
            );
            ui.separator();
        }
    }

    // 2. Cap-Style Canvas Beautifier (always accessible!)
    ui.heading("🎨 Cap-Style Canvas");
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

    style_changed |= ui
        .add(egui::Slider::new(&mut app.project.canvas.padding_px, 0..=140).text("Padding"))
        .changed();
    style_changed |= ui
        .add(egui::Slider::new(&mut app.project.canvas.corner_radius_px, 0..=48).text("Corners"))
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
}

fn fmt_time(sec: f64) -> String {
    let total = sec.max(0.0);
    let mins = (total / 60.0).floor() as u32;
    let secs = total - (mins as f64) * 60.0;
    format!("{:02}:{:04.1}", mins, secs)
}
