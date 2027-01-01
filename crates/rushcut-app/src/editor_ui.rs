use crate::app::{RushCutApp, SelectedItem, SidePanelTab, TimelineDrag};
use crate::shortcuts::Action;
use crate::theme;
use crate::waveform::PEAKS_PER_SEC;
use egui::{
    Color32, CornerRadius, CursorIcon, Margin, Pos2, Rect, RichText, ScrollArea, Sense, Stroke,
    Vec2,
};
use rushcut_core::{
    evaluate_zoom, AssetKind, AudioTrackKind, BackgroundStyle, ZoomEasing,
};
use rushcut_render::video_rect;

const EDGE_GRAB_PX: f32 = 8.0;
const SNAP_PX: f32 = 9.0;
const LABEL_W: f32 = 112.0;
const MIN_PPS: f32 = 4.0;
const MAX_PPS: f32 = 240.0;
/// Shortest clip a trim can leave.
const MIN_CLIP_SEC: f64 = 0.15;

pub fn show(ctx: &egui::Context, app: &mut RushCutApp) {
    egui::SidePanel::right("editor_inspector")
        .exact_width(300.0)
        .resizable(false)
        .frame(
            egui::Frame::new()
                .fill(theme::BG_PANEL)
                .inner_margin(Margin::symmetric(12, 10)),
        )
        .show(ctx, |ui| {
            ui.columns(2, |cols| {
                for (col, (tab, label)) in cols.iter_mut().zip([
                    (SidePanelTab::Inspector, "Inspector"),
                    (SidePanelTab::Media, "Media"),
                ]) {
                    if theme::tab_button(col, label, app.side_tab == tab).clicked() {
                        app.side_tab = tab;
                    }
                }
            });
            ui.add_space(6.0);
            ScrollArea::vertical()
                .auto_shrink(false)
                .show(ui, |ui| match app.side_tab {
                    SidePanelTab::Inspector => show_inspector(ui, app),
                    SidePanelTab::Media => show_media(ui, app),
                });
        });

    // Bottom Multi-Track Interactive Timeline Panel
    egui::TopBottomPanel::bottom("editor_timeline")
        .resizable(true)
        .default_height(336.0)
        .min_height(230.0)
        .frame(
            egui::Frame::new()
                .fill(theme::BG_PANEL)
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
    let (canvas_w, canvas_h) = app.preview_size();
    let aspect = canvas_w as f32 / canvas_h as f32;
    let w = (total_avail.x - 16.0).min(preview_avail_h * aspect);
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
            let message = match &app.preview_error {
                Some(e) => e.clone(),
                None if app.preview_has_source => "Loading…".into(),
                None => "Nothing at the playhead".into(),
            };
            let mut job = egui::text::LayoutJob::simple(
                message,
                egui::FontId::proportional(16.0),
                theme::TEXT_SECONDARY,
                rect.width() - 40.0,
            );
            job.halign = egui::Align::Center;
            let galley = ui.fonts(|f| f.layout_job(job));
            let pos = rect.center() - Vec2::new(0.0, galley.size().y);
            painter.galley(pos, galley, theme::TEXT_SECONDARY);
            if app.project.timeline.video_clips.is_empty() {
                painter.text(
                    rect.center() + Vec2::new(0.0, 14.0),
                    egui::Align2::CENTER_CENTER,
                    "Record a clip, or drop a video file here",
                    egui::FontId::proportional(13.0),
                    theme::TEXT_MUTED,
                );
            }
        }

        painter.rect_stroke(
            rect,
            CornerRadius::same(12),
            Stroke::new(1.0_f32, theme::BORDER_SUBTLE),
            egui::StrokeKind::Inside,
        );

        // Click or drag on the preview to aim the selected zoom. Positions are mapped through
        // the canvas padding and the current zoom, so the marker sits on the actual pixel.
        let viewport = evaluate_zoom(&app.project.timeline.zoom_segments, app.playhead_sec);
        let (src_w, src_h) = app
            .project
            .timeline
            .video_at(app.playhead_sec)
            .and_then(|(c, _)| app.project.asset(c.asset_id))
            .map_or((1920, 1080), |a| (a.width, a.height));
        let (vx, vy, vw, vh) = video_rect(canvas_w, canvas_h, src_w, src_h, &app.project.canvas);
        let to_screen = rect.width() / canvas_w as f32;
        let video = Rect::from_min_size(
            rect.min + Vec2::new(vx, vy) * to_screen,
            Vec2::new(vw, vh) * to_screen,
        );
        let (cx, cy, cw, ch) = viewport.crop_rect(src_w, src_h);
        let crop = Rect::from_min_size(
            Pos2::new(cx / src_w as f32, cy / src_h as f32),
            Vec2::new(cw / src_w as f32, ch / src_h as f32),
        );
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
                if let Some(pos) = response
                    .interact_pointer_pos()
                    .filter(|_| response.clicked())
                {
                    let u = (pos - video.min) / video.size();
                    seg.target_x = (crop.min.x + u.x * crop.width()).clamp(0.0, 1.0);
                    seg.target_y = (crop.min.y + u.y * crop.height()).clamp(0.0, 1.0);
                    app.preview_dirty = true;
                }
                let target = Vec2::new(seg.target_x, seg.target_y);
                let marker =
                    video.min + (target - crop.min.to_vec2()) / crop.size() * video.size();
                painter.circle_filled(
                    marker,
                    18.0,
                    Color32::from_rgba_unmultiplied(139, 92, 246, 38),
                );
                painter.circle_stroke(marker, 15.0, Stroke::new(2.0_f32, theme::ACCENT_PURPLE));
                painter.circle_filled(marker, 3.0, Color32::WHITE);
            }
        }

        // Live zoom badge
        if viewport.scale > 1.01 {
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
                format!("Zoom {:.2}×", viewport.scale),
                egui::FontId::monospace(11.5),
                Color32::WHITE,
            );
        }

        ui.add_space(10.0);

        transport(ui, app);
    });
}

fn transport(ui: &mut egui::Ui, app: &mut RushCutApp) {
    let width = 270.0;
    ui.allocate_ui_with_layout(
        Vec2::new(width, 36.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            if ui
                .add(egui::Button::new(RichText::new("⏮").size(18.0)).frame(false))
                .on_hover_text(app.settings.shortcuts.hint("Go to start", Action::GoToStart))
                .clicked()
            {
                app.seek(0.0);
            }
            let play = if app.is_playing { "⏸  Pause" } else { "▶  Play" };
            if ui
                .add(
                    theme::filled_button(play, theme::ACCENT_INDIGO)
                        .min_size(Vec2::new(92.0, 32.0)),
                )
                .on_hover_text(app.settings.shortcuts.hint("Play or pause", Action::PlayPause))
                .clicked()
            {
                app.toggle_playback();
            }
            ui.add_space(8.0);
            ui.label(
                RichText::new(format!(
                    "{} / {}",
                    fmt_time(app.playhead_sec),
                    fmt_time(app.project.timeline.total_duration_sec())
                ))
                .monospace()
                .size(13.0),
            );
        },
    );
}

fn timeline_toolbar(ui: &mut egui::Ui, app: &mut RushCutApp) {
    ui.horizontal(|ui| {
        ui.menu_button("+ Add", |ui| {
            ui.set_min_width(170.0);
            if ui.button("Video…").clicked() {
                ui.close_menu();
                app.import_video_dialog();
            }
            if ui.button("Voiceover or audio…").clicked() {
                ui.close_menu();
                app.import_audio_overlay_dialog(AudioTrackKind::Voiceover);
            }
            if ui.button("Music or effects…").clicked() {
                ui.close_menu();
                app.import_audio_overlay_dialog(AudioTrackKind::Music);
            }
        });
        ui.separator();
        if ui
            .button("Split")
            .on_hover_text(app.settings.shortcuts.hint("Cut the clips at the playhead", Action::Split))
            .clicked()
        {
            app.split_at_playhead();
        }
        if ui
            .add_enabled(app.selected != SelectedItem::None, egui::Button::new("Delete"))
            .on_hover_text(app.settings.shortcuts.hint("Delete the selection", Action::Delete))
            .clicked()
        {
            app.delete_selected();
        }
        ui.separator();
        if ui
            .button("Zoom in")
            .on_hover_text(app.settings.shortcuts.hint("Add a smooth zoom at the playhead", Action::AddZoom))
            .clicked()
        {
            app.add_zoom_at_playhead();
        }
        if ui
            .button("Auto zoom")
            .on_hover_text(app.settings.shortcuts.hint("Create zooms from your recorded mouse clicks", Action::AutoZoom))
            .clicked()
        {
            app.auto_generate_zooms();
        }
        ui.separator();
        let recording = app.voiceover_recorder.is_some();
        let button = if recording {
            theme::filled_button("■ Stop voiceover", theme::ACCENT_RECORD)
        } else {
            egui::Button::new("Record voiceover")
        };
        if ui
            .add(button)
            .on_hover_text(app.settings.shortcuts.hint("Record your microphone while the video plays", Action::Voiceover))
            .clicked()
        {
            app.toggle_live_voiceover();
        }
        if recording {
            theme::vu_meter(ui, app.voiceover_meter.get(), theme::ACCENT_ROSE, 56.0);
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .button("Fit")
                .on_hover_text("Show the whole timeline")
                .clicked()
            {
                let dur = app.project.timeline.total_duration_sec().max(1.0) as f32;
                let lanes_w = ui.ctx().screen_rect().width() - 300.0 - LABEL_W - 60.0;
                app.timeline_px_per_sec = (lanes_w / dur).clamp(MIN_PPS, MAX_PPS);
            }
            ui.spacing_mut().slider_width = 90.0;
            ui.add(
                egui::Slider::new(&mut app.timeline_px_per_sec, MIN_PPS..=MAX_PPS)
                    .logarithmic(true)
                    .show_value(false),
            )
            .on_hover_text("Timeline scale (Ctrl + scroll)");
            ui.toggle_value(&mut app.snap_enabled, "Snap")
                .on_hover_text("Snap clips to the playhead and other clips");
        });
    });
}

fn show_timeline(ui: &mut egui::Ui, app: &mut RushCutApp) {
    timeline_toolbar(ui, app);
    ui.add_space(4.0);

    if ui.rect_contains_pointer(ui.available_rect_before_wrap()) {
        let zoom = ui.input(|i| i.zoom_delta());
        app.timeline_px_per_sec = (app.timeline_px_per_sec * zoom).clamp(MIN_PPS, MAX_PPS);
    }
    let total_dur = app.project.timeline.total_duration_sec().max(18.0) + 8.0;
    let pps = app.timeline_px_per_sec;
    let label_col_w = LABEL_W;
    let tracks_width = (total_dur as f32 * pps).max(ui.available_width() - label_col_w - 20.0);
    let ruler_end = (tracks_width / pps) as f64;

    let track_defs: &[(&str, Color32, f32)] = &[
        ("Zooms", theme::ACCENT_PURPLE, 30.0),
        ("Video", theme::ACCENT_INDIGO, 48.0),
        ("Computer", theme::ACCENT_EMERALD, 36.0),
        ("Microphone", theme::ACCENT_AMBER, 36.0),
        ("Voiceover", theme::ACCENT_ROSE, 36.0),
        ("Music", theme::ACCENT_CYAN, 32.0),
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
        let pinned_x = ui.clip_rect().min.x.max(rect.min.x);
        let lanes_left = pinned_x + label_col_w;

        // 1. Time Ruler
        let ruler_rect =
            Rect::from_min_size(Pos2::new(origin_x, origin_y), Vec2::new(tracks_width, ruler_h));
        painter.rect_filled(ruler_rect, CornerRadius::same(4), theme::BG_CARD);

        // Smallest round step that leaves room for the labels.
        let step_sec = [1.0, 2.0, 5.0, 10.0, 30.0, 60.0, 120.0]
            .into_iter()
            .find(|s| *s as f32 * pps >= 64.0)
            .unwrap_or(300.0);
        let mut t = 0.0;
        while t <= ruler_end {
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
        for (idx, (_, _, h)) in track_defs.iter().enumerate() {
            lane_ys.push((cur_y, *h));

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
            if rect.contains(hp)
                && hp.x >= lanes_left
                && ui.clip_rect().contains(hp)
                && app.timeline_drag.is_none() {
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
            if p.x >= lanes_left {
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
                    app.side_tab = SidePanelTab::Inspector;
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
                    // Empty track click: move the playhead and clear the selection
                    app.selected = SelectedItem::None;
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
                        if let Some(c) =
                            app.project.timeline.video_clips.iter_mut().find(|c| c.id == id)
                        {
                            let speed = c.speed.max(0.1) as f64;
                            let dt = dt
                                .min(orig_dur - MIN_CLIP_SEC)
                                .max(-orig_in / speed)
                                .max(-orig_start);
                            c.timeline_start_sec = orig_start + dt;
                            c.source_in_sec = (orig_in + dt * speed).max(0.0);
                            c.duration_sec = orig_dur - dt;
                            app.preview_dirty = true;
                        }
                    }
                    TimelineDrag::TrimVideoRight {
                        id,
                        orig_dur,
                        grab_x,
                    } => {
                        let dt = ((p.x - grab_x) / pps) as f64;
                        let clips = &app.project.timeline.video_clips;
                        let longest = clips
                            .iter()
                            .find(|c| c.id == id)
                            .map_or(f64::MAX, |c| app.project.max_video_duration(c));
                        if let Some(c) =
                            app.project.timeline.video_clips.iter_mut().find(|c| c.id == id)
                        {
                            c.duration_sec = (orig_dur + dt).min(longest).max(MIN_CLIP_SEC);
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
                        let dt = dt
                            .min(orig_dur - MIN_CLIP_SEC)
                            .max(-orig_in)
                            .max(-orig_start);
                        if let Some(c) =
                            app.project.timeline.audio_clips.iter_mut().find(|c| c.id == id)
                        {
                            c.timeline_start_sec = orig_start + dt;
                            c.source_in_sec = (orig_in + dt).max(0.0);
                            c.duration_sec = orig_dur - dt;
                        }
                    }
                    TimelineDrag::TrimAudioRight {
                        id,
                        orig_dur,
                        grab_x,
                    } => {
                        let dt = ((p.x - grab_x) / pps) as f64;
                        let clips = &app.project.timeline.audio_clips;
                        let longest = clips
                            .iter()
                            .find(|c| c.id == id)
                            .map_or(f64::MAX, |c| app.project.max_audio_duration(c));
                        if let Some(c) =
                            app.project.timeline.audio_clips.iter_mut().find(|c| c.id == id)
                        {
                            c.duration_sec = (orig_dur + dt).min(longest).max(MIN_CLIP_SEC);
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
                &format!("Zoom {:.2}×", seg.scale),
                None,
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
                None,
            );
        }

        // 5. Draw Audio Clips (lanes 2..=5) with their waveform
        for clip in &app.project.timeline.audio_clips {
            let lane_idx = 2 + clip.track.track_index();
            let (ay, ah) = lane_ys[lane_idx];
            let x0 = origin_x + clip.timeline_start_sec as f32 * pps;
            let w = (clip.duration_sec as f32 * pps).max(18.0);
            let r = Rect::from_min_size(Pos2::new(x0, ay + 2.0), Vec2::new(w, ah - 4.0));
            let is_sel = app.selected == SelectedItem::AudioClip(clip.id);

            let peaks = app
                .project
                .asset(clip.asset_id)
                .and_then(|a| app.waveforms.get(a.id, &a.path));

            let (fill, accent) = match clip.track {
                AudioTrackKind::SystemAudio => (Color32::from_rgb(16, 56, 48), theme::ACCENT_EMERALD),
                AudioTrackKind::Microphone => (Color32::from_rgb(66, 45, 16), theme::ACCENT_AMBER),
                AudioTrackKind::Voiceover => (Color32::from_rgb(76, 24, 52), theme::ACCENT_ROSE),
                AudioTrackKind::Music => (Color32::from_rgb(14, 52, 68), theme::ACCENT_CYAN),
            };
            let label = if clip.muted {
                format!("Muted: {}", clip.name)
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
                peaks.as_ref().map(|p| Waveform {
                    peaks: p,
                    source_in_sec: clip.source_in_sec,
                    duration_sec: clip.duration_sec,
                    gain: if clip.muted { 0.0 } else { clip.volume },
                }),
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

        // 8. Track names, pinned to the left while the lanes scroll
        let column = Rect::from_min_max(
            Pos2::new(pinned_x, rect.min.y),
            Pos2::new(pinned_x + label_col_w - 4.0, rect.max.y),
        );
        painter.rect_filled(column, CornerRadius::ZERO, theme::BG_PANEL);
        for ((name, accent, _), (y, h)) in track_defs.iter().zip(&lane_ys) {
            let dot = Pos2::new(pinned_x + 8.0, y + h * 0.5);
            painter.circle_filled(dot, 3.5, *accent);
            painter.text(
                dot + Vec2::new(12.0, 0.0),
                egui::Align2::LEFT_CENTER,
                *name,
                egui::FontId::proportional(12.5),
                theme::TEXT_SECONDARY,
            );
        }
    });
}

struct Waveform<'a> {
    peaks: &'a [f32],
    source_in_sec: f64,
    duration_sec: f64,
    gain: f32,
}

fn draw_styled_clip(
    painter: &egui::Painter,
    rect: Rect,
    bg_fill: Color32,
    accent: Color32,
    selected: bool,
    label: &str,
    waveform: Option<Waveform>,
) {
    let radius = CornerRadius::same(6);
    painter.rect_filled(rect, radius, bg_fill);

    if let Some(wave) = waveform.filter(|w| !w.peaks.is_empty()) {
        let color = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 110);
        let visible = rect.intersect(painter.clip_rect());
        let max_h = rect.height() * 0.44;
        let sec_per_px = wave.duration_sec / rect.width() as f64;
        let mut x = rect.min.x + ((visible.min.x - rect.min.x) / 3.0).ceil() * 3.0;
        while x < visible.max.x {
            let from = wave.source_in_sec + (x - rect.min.x) as f64 * sec_per_px;
            let to = from + 3.0 * sec_per_px;
            let lo = (from * PEAKS_PER_SEC as f64) as usize;
            let hi = ((to * PEAKS_PER_SEC as f64) as usize).max(lo + 1);
            let end = hi.min(wave.peaks.len());
            let peak = wave.peaks[lo.min(end)..end]
                .iter()
                .fold(0.0f32, |m, p| m.max(*p));
            let h = ((peak * wave.gain).min(1.0).sqrt() * max_h).max(0.5);
            painter.line_segment(
                [
                    Pos2::new(x, rect.center().y - h),
                    Pos2::new(x, rect.center().y + h),
                ],
                Stroke::new(2.0_f32, color),
            );
            x += 3.0;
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
            theme::section_label(ui, "Zoom");
            ui.add_space(4.0);
            ui.label(
                RichText::new("Click the preview to choose what to zoom in on.")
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
                    .add(egui::Slider::new(&mut seg.target_x, 0.0..=1.0).text("Across"))
                    .changed();
                changed |= ui
                    .add(egui::Slider::new(&mut seg.target_y, 0.0..=1.0).text("Down"))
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
                    .add(egui::Slider::new(&mut seg.transition_in_sec, 0.1..=1.0).text("Ease in"))
                    .changed();
                changed |= ui
                    .add(egui::Slider::new(&mut seg.transition_out_sec, 0.1..=1.0).text("Ease out"))
                    .changed();

                ui.horizontal(|ui| {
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
                if ui.button("Delete zoom").clicked() {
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
            theme::section_label(ui, "Video clip");
            ui.add_space(6.0);
            let mut changed = false;
            let mut delete_me = false;
            let clips = &app.project.timeline.video_clips;
            let clip_source_dur = clips
                .iter()
                .find(|c| c.id == id)
                .and_then(|c| app.project.asset(c.asset_id))
                .map(|a| a.duration_sec);
            if let Some(clip) = app
                .project
                .timeline
                .video_clips
                .iter_mut()
                .find(|c| c.id == id)
            {
                ui.text_edit_singleline(&mut clip.name);
                let source_dur = clip_source_dur.unwrap_or(7200.0);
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
                            .range(0.0..=(source_dur - 0.1).max(0.0))
                            .prefix("Source start ")
                            .suffix("s"),
                    )
                    .changed();
                // Changing speed plays the same part of the video, so the clip gets
                // shorter or longer.
                let old_speed = clip.speed.max(0.1);
                if ui
                    .add(egui::Slider::new(&mut clip.speed, 0.25..=3.0).text("Speed"))
                    .on_hover_text("Changes the picture only; audio keeps its normal speed")
                    .changed()
                {
                    clip.duration_sec *= (old_speed / clip.speed.max(0.1)) as f64;
                    changed = true;
                }
                let longest = (source_dur - clip.source_in_sec) / clip.speed.max(0.1) as f64;
                clip.duration_sec = clip.duration_sec.min(longest).max(0.1);
                ui.add(egui::Slider::new(&mut clip.volume, 0.0..=2.0).text("Volume"));
                ui.checkbox(&mut clip.muted, "Mute the video's own audio");
                ui.add_space(6.0);
                if ui.button("Delete and close gap").clicked() {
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
            theme::section_label(ui, "Audio clip");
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
                    RichText::new(format!("{} track. Drag the clip up or down to change it.", clip.track.label()))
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
                ui.add(egui::Slider::new(&mut clip.fade_in_sec, 0.0..=2.0).text("Fade in"));
                ui.add(egui::Slider::new(&mut clip.fade_out_sec, 0.0..=2.0).text("Fade out"));
                ui.checkbox(&mut clip.duck_other_tracks, "Lower other audio while this plays");
                ui.checkbox(&mut clip.muted, "Mute");
                ui.add_space(6.0);
                if ui.button("Delete").clicked() {
                    delete_me = true;
                }
            }
            if delete_me {
                app.project.timeline.delete_audio_clip(id);
                app.selected = SelectedItem::None;
            }
        }
        SelectedItem::None => {
            theme::section_label(ui, "Nothing selected");
            ui.add_space(4.0);
            ui.label(
                RichText::new(
                    "Select a clip or zoom on the timeline to change it.",
                )
                .size(12.0)
                .color(theme::TEXT_MUTED),
            );
        }
    });

    ui.add_space(10.0);

    // 2. Cap-Style Canvas Beautifier Card
    theme::studio_card(ui, |ui| {
        theme::section_label(ui, "Background");
        ui.add_space(6.0);
        let mut style_changed = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let size = Vec2::new((ui.available_width() - 24.0) / 4.0, 34.0);
            for (label, style) in theme::canvas_presets() {
                let selected = app.project.canvas.background == style.background;
                if theme::canvas_swatch(ui, label, &style, selected, size).clicked() {
                    app.project.canvas = style;
                    style_changed = true;
                }
            }
        });
        if let BackgroundStyle::Gradient {
            top_left,
            bottom_right,
        } = &mut app.project.canvas.background
        {
            ui.horizontal(|ui| {
                ui.label("Colors");
                style_changed |= ui.color_edit_button_srgb(top_left).changed();
                style_changed |= ui.color_edit_button_srgb(bottom_right).changed();
            });
        }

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
            .checkbox(&mut app.project.canvas.shadow_enabled, "Shadow")
            .changed();
        style_changed |= ui
            .checkbox(&mut app.project.canvas.cursor_highlight, "Highlight cursor")
            .changed();
        style_changed |= ui
            .checkbox(&mut app.project.canvas.click_ripples, "Show clicks")
            .changed();

        if style_changed {
            app.preview_dirty = true;
        }
    });
}

/// Everything in the project, including items no longer on the timeline.
fn show_media(ui: &mut egui::Ui, app: &mut RushCutApp) {
    if theme::wide_button(ui, egui::Button::new("+ Import video…"), 32.0).clicked()
    {
        app.import_video_dialog();
    }
    ui.add_space(4.0);
    if app.project.assets.is_empty() {
        theme::hint(
            ui,
            "Recordings and imported files appear here. You can also drop files on the window.",
        );
        return;
    }
    let mut add = None;
    let mut locate = None;
    for asset in &app.project.assets {
        let missing = app.missing_media.contains(&asset.id);
        egui::Frame::new()
            .fill(theme::BG_CARD)
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(10, 7))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if missing {
                            if ui.button("Locate…").clicked() {
                                locate = Some(asset.id);
                            }
                        } else if ui
                            .button("Add")
                            .on_hover_text("Add to the timeline")
                            .clicked()
                        {
                            add = Some(asset.id);
                        }
                        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.add(egui::Label::new(&asset.name).truncate())
                                .on_hover_text(asset.path.display().to_string());
                            let kind = match asset.kind {
                                AssetKind::VideoRush => "Video",
                                AssetKind::SystemAudio => "Computer audio",
                                AssetKind::MicrophoneAudio => "Microphone",
                                AssetKind::VoiceoverAudio => "Voiceover",
                                AssetKind::MusicAudio => "Music",
                            };
                            let (text, color) = if missing {
                                ("File not found".to_string(), theme::ACCENT_AMBER)
                            } else {
                                (
                                    format!("{kind}, {:.1}s", asset.duration_sec),
                                    theme::TEXT_MUTED,
                                )
                            };
                            ui.label(RichText::new(text).size(11.5).color(color));
                        });
                    });
                });
            });
    }
    if let Some(id) = add {
        app.add_asset_to_timeline(id);
    }
    if let Some(id) = locate {
        if let Some(file) = rfd::FileDialog::new().pick_file() {
            app.relink_media(id, file);
        }
    }
}

fn fmt_time(sec: f64) -> String {
    let total = sec.max(0.0);
    let mins = (total / 60.0).floor() as u32;
    let secs = total - (mins as f64) * 60.0;
    format!("{:02}:{:04.1}", mins, secs)
}
