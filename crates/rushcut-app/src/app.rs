use crate::audio_player::TimelineAudioPlayer;
use crate::preview_worker::{PreviewRequest, PreviewWorker};
use crate::{editor_ui, export_ui, recorder_ui, theme};
use crossbeam_channel::Receiver;
use egui::{Color32, ColorImage, RichText, TextureHandle, TextureOptions};
use rushcut_capture::{
    enumerate_monitors, enumerate_windows, list_input_devices, list_loopback_devices,
    AudioDeviceInfo, AudioLevelMeter, AudioRecorder, CaptureConfig, CaptureSession, CaptureTarget,
    MonitorInfo, WindowInfo,
};
use rushcut_core::{
    generate_auto_zooms, AssetKind, AudioTrackKind, CursorTrack, MediaAsset, Project, ZoomSegment,
};
use rushcut_render::{mix_timeline_to_pcm, probe_media, ExportProgress};
use rushcut_youtube::{
    OAuthCredentials, UploadMetadata, UploadProgress, UploadedVideo, YouTubeAuth,
};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Instant;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StudioTab {
    Record,
    Edit,
    Export,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectedItem {
    None,
    VideoClip(Uuid),
    AudioClip(Uuid),
    Zoom(Uuid),
}

#[derive(Debug, Clone)]
pub enum TimelineDrag {
    ScrubPlayhead,
    MoveVideo {
        id: Uuid,
        orig_start: f64,
        grab_x: f32,
    },
    TrimVideoLeft {
        id: Uuid,
        orig_start: f64,
        orig_in: f64,
        orig_dur: f64,
        grab_x: f32,
    },
    TrimVideoRight {
        id: Uuid,
        orig_dur: f64,
        grab_x: f32,
    },
    MoveAudio {
        id: Uuid,
        orig_start: f64,
        grab_x: f32,
    },
    TrimAudioLeft {
        id: Uuid,
        orig_start: f64,
        orig_in: f64,
        orig_dur: f64,
        grab_x: f32,
    },
    TrimAudioRight {
        id: Uuid,
        orig_dur: f64,
        grab_x: f32,
    },
    MoveZoom {
        id: Uuid,
        orig_start: f64,
        orig_end: f64,
        grab_x: f32,
    },
    TrimZoomLeft {
        id: Uuid,
        orig_start: f64,
        orig_end: f64,
        grab_x: f32,
    },
    TrimZoomRight {
        id: Uuid,
        orig_start: f64,
        orig_end: f64,
        grab_x: f32,
    },
}

pub struct RushCutApp {
    pub tab: StudioTab,
    pub project: Project,
    pub project_path: Option<PathBuf>,
    pub rushes_dir: PathBuf,
    pub status_banner: Option<(String, Color32)>,

    // Recorder state
    pub monitors: Vec<MonitorInfo>,
    pub windows: Vec<WindowInfo>,
    pub selected_target: Option<CaptureTarget>,
    pub capture_fps: u32,
    pub record_system_audio: bool,
    pub record_mic: bool,
    pub input_devices: Vec<AudioDeviceInfo>,
    pub loopback_devices: Vec<AudioDeviceInfo>,
    pub selected_mic: Option<String>,
    pub selected_loopback: Option<String>,
    pub active_session: Option<CaptureSession>,
    pub rec_preview_tex: Option<TextureHandle>,

    // Editor state
    pub playhead_sec: f64,
    pub is_playing: bool,
    pub last_tick: Instant,
    pub timeline_px_per_sec: f32,
    pub snap_enabled: bool,
    pub timeline_drag: Option<TimelineDrag>,
    pub selected: SelectedItem,
    pub preview_worker: PreviewWorker,
    pub editor_preview_tex: Option<TextureHandle>,
    pub last_preview_requested_sec: f64,
    pub preview_dirty: bool,
    pub audio_player: Option<TimelineAudioPlayer>,

    // Live Voiceover recording over video in the editor!
    pub voiceover_recorder: Option<(AudioRecorder, PathBuf, f64, Instant)>,
    pub voiceover_meter: AudioLevelMeter,

    // Export state
    pub export_output_path: PathBuf,
    pub export_rx: Option<Receiver<ExportProgress>>,
    pub export_cancel: Arc<AtomicBool>,
    pub export_progress: Option<ExportProgress>,
    pub last_exported_file: Option<PathBuf>,

    // YouTube state
    pub yt_auth: Option<YouTubeAuth>,
    pub yt_creds: OAuthCredentials,
    pub yt_connected: bool,
    pub yt_meta: UploadMetadata,
    pub yt_tags_input: String,
    pub yt_upload_rx: Option<Receiver<Result<UploadEvent, String>>>,
    pub yt_upload_progress: Option<UploadProgress>,
    pub yt_uploaded_video: Option<UploadedVideo>,
}

pub enum UploadEvent {
    Progress(UploadProgress),
    Done(UploadedVideo),
}

impl RushCutApp {
    pub fn new() -> Self {
        let preview_worker = PreviewWorker::spawn();

        let base_dir = directories::UserDirs::new()
            .and_then(|d| d.video_dir().map(|v| v.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."))
            .join("RushCut");
        let rushes_dir = base_dir.join("Rushes");
        let _ = std::fs::create_dir_all(&rushes_dir);

        let monitors = enumerate_monitors();
        let windows = enumerate_windows();
        let selected_target = monitors.first().cloned().map(CaptureTarget::Monitor);

        let input_devices = list_input_devices();
        let loopback_devices = list_loopback_devices();
        let selected_mic = input_devices
            .iter()
            .find(|d| d.is_default)
            .or_else(|| input_devices.first())
            .map(|d| d.name.clone());
        let selected_loopback = loopback_devices
            .iter()
            .find(|d| d.is_default)
            .or_else(|| loopback_devices.first())
            .map(|d| d.name.clone());

        let yt_auth = YouTubeAuth::new().ok();
        let yt_creds = yt_auth
            .as_ref()
            .and_then(|a| a.load_credentials())
            .unwrap_or_default();
        let yt_connected = yt_auth
            .as_ref()
            .and_then(|a| a.load_tokens())
            .is_some();

        let status_banner = None;

        Self {
            tab: StudioTab::Record,
            project: Project::default(),
            project_path: None,
            rushes_dir: rushes_dir.clone(),
            status_banner,
            monitors,
            windows,
            selected_target,
            capture_fps: 60,
            record_system_audio: true,
            record_mic: true,
            input_devices,
            loopback_devices,
            selected_mic,
            selected_loopback,
            active_session: None,
            rec_preview_tex: None,
            playhead_sec: 0.0,
            is_playing: false,
            last_tick: Instant::now(),
            timeline_px_per_sec: 68.0,
            snap_enabled: true,
            timeline_drag: None,
            selected: SelectedItem::None,
            preview_worker,
            editor_preview_tex: None,
            last_preview_requested_sec: -1.0,
            preview_dirty: true,
            audio_player: None,
            voiceover_recorder: None,
            voiceover_meter: AudioLevelMeter::default(),
            export_output_path: base_dir.join("RushCut_YouTube_Export.mp4"),
            export_rx: None,
            export_cancel: Arc::new(AtomicBool::new(false)),
            export_progress: None,
            last_exported_file: None,
            yt_auth,
            yt_creds,
            yt_connected,
            yt_meta: UploadMetadata::default(),
            yt_tags_input: "tutorial, explainer, rust".into(),
            yt_upload_rx: None,
            yt_upload_progress: None,
            yt_uploaded_video: None,
        }
    }

    pub fn refresh_devices(&mut self) {
        self.monitors = enumerate_monitors();
        self.windows = enumerate_windows();
        self.input_devices = list_input_devices();
        self.loopback_devices = list_loopback_devices();
        if self.selected_target.is_none() {
            self.selected_target = self.monitors.first().cloned().map(CaptureTarget::Monitor);
        }
        self.set_status("Monitors, windows & audio devices refreshed!", theme::ACCENT_EMERALD);
    }

    pub fn set_status(&mut self, msg: impl Into<String>, color: Color32) {
        self.status_banner = Some((msg.into(), color));
    }

    pub fn start_recording(&mut self) {
        let Some(target) = self.selected_target.clone() else {
            self.set_status("Please select a monitor or app window to record.", theme::ACCENT_AMBER);
            return;
        };

        let cfg = CaptureConfig {
            target,
            fps: self.capture_fps,
            record_system_audio: self.record_system_audio,
            system_audio_device: self.selected_loopback.clone(),
            record_mic: self.record_mic,
            mic_device: self.selected_mic.clone(),
            output_dir: self.rushes_dir.clone(),
        };

        match CaptureSession::start(cfg) {
            Ok(session) => {
                self.active_session = Some(session);
                self.set_status("Recording in progress...", theme::ACCENT_RECORD);
            }
            Err(e) => {
                self.set_status(format!("Failed to start recording: {}", e), theme::ACCENT_RECORD);
            }
        }
    }

    pub fn stop_recording(&mut self) {
        let Some(session) = self.active_session.take() else {
            return;
        };
        match session.stop() {
            Ok(rush) => {
                let video_asset = MediaAsset {
                    id: Uuid::new_v4(),
                    name: rush.name.clone(),
                    kind: AssetKind::VideoRush,
                    path: rush.video_path,
                    duration_sec: rush.duration_sec.max(0.2),
                    width: rush.width,
                    height: rush.height,
                    fps: rush.fps,
                    cursor_track_path: Some(rush.cursor_track_path.clone()),
                };
                let vid_id = self.project.add_asset(video_asset);
                let (_clip_id, timeline_start) = self.project.timeline.append_video_clip(
                    vid_id,
                    rush.name.clone(),
                    rush.duration_sec.max(0.2),
                );

                if let Some(sys_p) = rush.system_audio_path {
                    let a_id = self.project.add_asset(MediaAsset {
                        id: Uuid::new_v4(),
                        name: format!("{} (System)", rush.name),
                        kind: AssetKind::SystemAudio,
                        path: sys_p,
                        duration_sec: rush.duration_sec.max(0.2),
                        width: 0,
                        height: 0,
                        fps: 0.0,
                        cursor_track_path: None,
                    });
                    self.project.timeline.add_audio_clip(
                        a_id,
                        format!("{} Sys", rush.name),
                        AudioTrackKind::SystemAudio,
                        timeline_start,
                        rush.duration_sec.max(0.2),
                    );
                }

                if let Some(mic_p) = rush.mic_audio_path {
                    let a_id = self.project.add_asset(MediaAsset {
                        id: Uuid::new_v4(),
                        name: format!("{} (Mic)", rush.name),
                        kind: AssetKind::MicrophoneAudio,
                        path: mic_p,
                        duration_sec: rush.duration_sec.max(0.2),
                        width: 0,
                        height: 0,
                        fps: 0.0,
                        cursor_track_path: None,
                    });
                    self.project.timeline.add_audio_clip(
                        a_id,
                        format!("{} Mic", rush.name),
                        AudioTrackKind::Microphone,
                        timeline_start,
                        rush.duration_sec.max(0.2),
                    );
                }

                self.preview_dirty = true;
                self.set_status(
                    format!("Saved {} ({:.1}s) and added to timeline!", rush.name, rush.duration_sec),
                    theme::ACCENT_EMERALD,
                );
            }
            Err(e) => {
                self.set_status(format!("Error stopping recording: {}", e), theme::ACCENT_RECORD);
            }
        }
    }

    /// Imports an external video rush (MP4/MOV/MKV/WEBM) into the project & timeline.
    pub fn import_video_dialog(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Video files", &["mp4", "mov", "mkv", "webm", "avi"])
            .pick_file()
        else {
            return;
        };

        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Imported Video")
            .to_string();

        let (dur, w, h, fps) = probe_media(&path)
            .map(|p| (p.duration_sec, p.width, p.height, p.fps))
            .unwrap_or((10.0, 1920, 1080, 30.0));

        let asset = MediaAsset {
            id: Uuid::new_v4(),
            name: name.clone(),
            kind: AssetKind::VideoRush,
            path,
            duration_sec: dur,
            width: w.max(2),
            height: h.max(2),
            fps,
            cursor_track_path: None,
        };
        let id = self.project.add_asset(asset);
        let (clip_id, _) = self.project.timeline.append_video_clip(id, name.clone(), dur);
        self.selected = SelectedItem::VideoClip(clip_id);
        self.preview_dirty = true;
        self.set_status(format!("Imported video '{}' ({:.1}s)", name, dur), theme::ACCENT_EMERALD);
    }

    /// Imports an audio file (WAV/MP3/AAC/FLAC/OGG) as a Voiceover or Music overlay at the playhead!
    pub fn import_audio_overlay_dialog(&mut self, track: AudioTrackKind) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Audio files", &["wav", "mp3", "m4a", "aac", "flac", "ogg"])
            .pick_file()
        else {
            return;
        };

        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Audio Overlay")
            .to_string();

        let dur = probe_media(&path)
            .map(|p| p.duration_sec)
            .unwrap_or(5.0);

        let kind = match track {
            AudioTrackKind::Music => AssetKind::MusicAudio,
            _ => AssetKind::VoiceoverAudio,
        };

        let asset_id = self.project.add_asset(MediaAsset {
            id: Uuid::new_v4(),
            name: name.clone(),
            kind,
            path,
            duration_sec: dur,
            width: 0,
            height: 0,
            fps: 0.0,
            cursor_track_path: None,
        });
        let clip_id = self.project.timeline.add_audio_clip(
            asset_id,
            name.clone(),
            track,
            self.playhead_sec,
            dur,
        );
        self.selected = SelectedItem::AudioClip(clip_id);
        self.set_status(
            format!("Added audio overlay '{}' at {:.1}s", name, self.playhead_sec),
            theme::ACCENT_EMERALD,
        );
    }

    /// Starts or stops recording a LIVE voiceover directly over the video at the current playhead!
    pub fn toggle_live_voiceover(&mut self) {
        if let Some((rec, path, start_sec, started_at)) = self.voiceover_recorder.take() {
            let dur = started_at.elapsed().as_secs_f64().max(0.2);
            self.stop_playback();
            match rec.stop() {
                Ok(_) => {
                    let name = format!("Voiceover @{:.1}s", start_sec);
                    let asset_id = self.project.add_asset(MediaAsset {
                        id: Uuid::new_v4(),
                        name: name.clone(),
                        kind: AssetKind::VoiceoverAudio,
                        path,
                        duration_sec: dur,
                        width: 0,
                        height: 0,
                        fps: 0.0,
                        cursor_track_path: None,
                    });
                    let clip_id = self.project.timeline.add_audio_clip(
                        asset_id,
                        name,
                        AudioTrackKind::Voiceover,
                        start_sec,
                        dur,
                    );
                    self.selected = SelectedItem::AudioClip(clip_id);
                    self.set_status(
                        format!("Voiceover recorded ({:.1}s) and placed on timeline!", dur),
                        theme::ACCENT_EMERALD,
                    );
                }
                Err(e) => {
                    self.set_status(format!("Voiceover save error: {}", e), theme::ACCENT_RECORD);
                }
            }
        } else {
            let stamp = chrono::Local::now().format("%Y%m%d_%H%M%S").to_string();
            let vo_path = self.rushes_dir.join(format!("Voiceover_{}.wav", stamp));
            match AudioRecorder::start(
                self.selected_mic.as_deref(),
                false,
                &vo_path,
                self.voiceover_meter.clone(),
            ) {
                Ok(rec) => {
                    let start_sec = self.playhead_sec;
                    self.voiceover_recorder = Some((rec, vo_path, start_sec, Instant::now()));
                    // Start playing video so the user can narrate directly over it!
                    self.start_playback(false);
                    self.set_status("Recording live voiceover over video...", theme::ACCENT_RECORD);
                }
                Err(e) => {
                    self.set_status(format!("Could not start mic for voiceover: {}", e), theme::ACCENT_RECORD);
                }
            }
        }
    }

    pub fn auto_generate_zooms(&mut self) {
        let mut added = 0usize;
        for clip in &self.project.timeline.video_clips {
            if let Some(asset) = self.project.asset(clip.asset_id) {
                if let Some(ref cp) = asset.cursor_track_path {
                    if let Ok(track) = CursorTrack::load(cp) {
                        let segs = generate_auto_zooms(
                            &track,
                            clip.timeline_start_sec,
                            clip.source_in_sec,
                            clip.duration_sec,
                            1.85,
                        );
                        added += segs.len();
                        self.project.timeline.zoom_segments.extend(segs);
                    }
                }
            }
        }
        self.preview_dirty = true;
        if added > 0 {
            self.set_status(
                format!("Auto-generated {} Cap-style smooth zoom segments from your clicks!", added),
                theme::ACCENT_PURPLE,
            );
        } else {
            self.set_status(
                "No recorded mouse clicks found. You can add manual Zoom keyframes with `+ Zoom` (Z)!",
                theme::ACCENT_AMBER,
            );
        }
    }

    pub fn add_zoom_at_playhead(&mut self) {
        let seg = ZoomSegment::new(self.playhead_sec, 2.5, 1.85, 0.5, 0.5);
        let id = seg.id;
        self.project.timeline.zoom_segments.push(seg);
        self.selected = SelectedItem::Zoom(id);
        self.preview_dirty = true;
    }

    pub fn start_playback(&mut self, with_audio: bool) {
        let total = self.project.timeline.total_duration_sec();
        if total <= 0.05 {
            return;
        }
        if self.playhead_sec >= total - 0.05 {
            self.playhead_sec = 0.0;
        }
        self.is_playing = true;
        self.last_tick = Instant::now();

        if with_audio {
            if let Ok(pcm) = mix_timeline_to_pcm(&self.project) {
                if !pcm.is_empty() {
                    self.audio_player =
                        TimelineAudioPlayer::play_from(Arc::new(pcm), self.playhead_sec).ok();
                }
            }
        }
    }

    pub fn stop_playback(&mut self) {
        self.is_playing = false;
        self.audio_player = None;
    }

    pub fn toggle_playback(&mut self) {
        if self.is_playing {
            self.stop_playback();
        } else {
            self.start_playback(true);
        }
    }

    pub fn save_project_dialog(&mut self) {
        let path = self.project_path.clone().or_else(|| {
            rfd::FileDialog::new()
                .set_file_name("project.rushcut.json")
                .add_filter("RushCut Project", &["json"])
                .save_file()
        });
        if let Some(p) = path {
            match self.project.save(&p) {
                Ok(()) => {
                    self.project_path = Some(p.clone());
                    self.set_status(format!("Project saved to {}", p.display()), theme::ACCENT_EMERALD);
                }
                Err(e) => self.set_status(format!("Save failed: {}", e), theme::ACCENT_RECORD),
            }
        }
    }

    pub fn open_project_dialog(&mut self) {
        if let Some(p) = rfd::FileDialog::new()
            .add_filter("RushCut Project", &["json"])
            .pick_file()
        {
            match Project::load(&p) {
                Ok(proj) => {
                    self.project = proj;
                    self.project_path = Some(p);
                    self.playhead_sec = 0.0;
                    self.preview_dirty = true;
                    self.tab = StudioTab::Edit;
                    self.set_status("Project loaded!", theme::ACCENT_EMERALD);
                }
                Err(e) => self.set_status(format!("Open failed: {}", e), theme::ACCENT_RECORD),
            }
        }
    }

    fn update_playback_and_previews(&mut self, ctx: &egui::Context) {
        // 1. Update live recorder preview texture
        if let Some(ref session) = self.active_session {
            if let Some(img) = session.try_recv_preview() {
                let color_img = ColorImage::from_rgba_unmultiplied(
                    [img.width as usize, img.height as usize],
                    &img.rgba,
                );
                self.rec_preview_tex = Some(ctx.load_texture(
                    "rec_preview",
                    color_img,
                    TextureOptions::LINEAR,
                ));
            }
            ctx.request_repaint();
        }

        // 2. Advance timeline playhead during playback
        if self.is_playing {
            let total = self.project.timeline.total_duration_sec();
            if let Some(ref player) = self.audio_player {
                self.playhead_sec = player.current_time_sec().min(total);
                if player.is_finished() {
                    self.stop_playback();
                }
            } else {
                let dt = self.last_tick.elapsed().as_secs_f64();
                self.last_tick = Instant::now();
                self.playhead_sec += dt;
                if self.playhead_sec >= total {
                    self.playhead_sec = total;
                    self.stop_playback();
                }
            }
            ctx.request_repaint();
        }

        // 3. Request editor preview frame when playhead or zoom/canvas changes
        if self.tab == StudioTab::Edit {
            let delta = (self.playhead_sec - self.last_preview_requested_sec).abs();
            if self.preview_dirty || delta >= 0.04 {
                self.preview_dirty = false;
                self.last_preview_requested_sec = self.playhead_sec;
                if let Some((clip, src_t)) = self.project.timeline.video_at(self.playhead_sec) {
                    if let Some(asset) = self.project.asset(clip.asset_id) {
                        self.preview_worker.request(PreviewRequest {
                            asset_id: asset.id,
                            video_path: asset.path.clone(),
                            cursor_path: asset.cursor_track_path.clone(),
                            source_time_sec: src_t,
                            timeline_time_sec: self.playhead_sec,
                            zoom_segments: self.project.timeline.zoom_segments.clone(),
                            canvas: self.project.canvas.clone(),
                        });
                    }
                }
            }

            if let Some(res) = self.preview_worker.poll() {
                let color_img = ColorImage::from_rgba_unmultiplied(
                    [res.width as usize, res.height as usize],
                    &res.rgba,
                );
                self.editor_preview_tex = Some(ctx.load_texture(
                    "editor_preview",
                    color_img,
                    TextureOptions::LINEAR,
                ));
            }
        }

        // 4. Poll export progress
        if let Some(ref rx) = self.export_rx {
            let mut finished = false;
            while let Ok(p) = rx.try_recv() {
                if let Some(ref out_p) = p.output_path {
                    self.last_exported_file = Some(out_p.clone());
                }
                if p.done || p.error.is_some() {
                    finished = true;
                }
                self.export_progress = Some(p);
            }
            if finished {
                self.export_rx = None;
            }
            ctx.request_repaint();
        }

        // 5. Poll YouTube upload progress
        let mut yt_status: Option<(String, Color32)> = None;
        if let Some(ref rx) = self.yt_upload_rx {
            let mut finished = false;
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    Ok(UploadEvent::Progress(p)) => self.yt_upload_progress = Some(p),
                    Ok(UploadEvent::Done(v)) => {
                        self.yt_uploaded_video = Some(v);
                        yt_status = Some(("Video published to YouTube!".into(), theme::ACCENT_EMERALD));
                        finished = true;
                    }
                    Err(e) => {
                        yt_status = Some((format!("YouTube upload failed: {}", e), theme::ACCENT_RECORD));
                        finished = true;
                    }
                }
            }
            if finished {
                self.yt_upload_rx = None;
            }
            ctx.request_repaint();
        }
        if let Some((msg, col)) = yt_status {
            self.set_status(msg, col);
        }
    }
}

impl eframe::App for RushCutApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.update_playback_and_previews(ctx);

        // Global editor keyboard shortcuts (when not typing in a text box)
        if self.tab == StudioTab::Edit && !ctx.wants_keyboard_input() {
            if ctx.input(|i| i.key_pressed(egui::Key::Space)) {
                self.toggle_playback();
            }
            if ctx.input(|i| i.key_pressed(egui::Key::S)) {
                if self.project.timeline.split_at(self.playhead_sec, true) {
                    self.preview_dirty = true;
                }
            }
            if ctx.input(|i| i.key_pressed(egui::Key::Z)) {
                self.add_zoom_at_playhead();
            }
            if ctx.input(|i| i.key_pressed(egui::Key::Delete)) {
                match self.selected {
                    SelectedItem::VideoClip(id) => {
                        self.project.timeline.delete_video_clip(id, true);
                        self.selected = SelectedItem::None;
                        self.preview_dirty = true;
                    }
                    SelectedItem::AudioClip(id) => {
                        self.project.timeline.delete_audio_clip(id);
                        self.selected = SelectedItem::None;
                    }
                    SelectedItem::Zoom(id) => {
                        self.project.timeline.delete_zoom(id);
                        self.selected = SelectedItem::None;
                        self.preview_dirty = true;
                    }
                    SelectedItem::None => {}
                }
            }
        }

        // Top Navigation Bar
        egui::TopBottomPanel::top("top_studio_bar")
            .exact_height(50.0)
            .frame(
                egui::Frame::new()
                    .fill(theme::BG_PANEL)
                    .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(14, 6)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(
                        RichText::new("◆ RUSHCUT")
                            .strong()
                            .size(16.0)
                            .color(theme::ACCENT_INDIGO),
                    );
                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(4.0);

                    for (tab_val, label) in [
                        (StudioTab::Record, "● Record"),
                        (StudioTab::Edit, "✂ Edit Studio"),
                        (StudioTab::Export, "▶ Export & YouTube"),
                    ] {
                        let active = self.tab == tab_val;
                        let btn = egui::Button::new(
                            RichText::new(label)
                                .strong()
                                .color(if active { Color32::WHITE } else { theme::TEXT_SECONDARY }),
                        )
                        .fill(if active { theme::ACCENT_INDIGO } else { Color32::TRANSPARENT })
                        .stroke(egui::Stroke::new(
                            1.0_f32,
                            if active { theme::ACCENT_INDIGO } else { Color32::TRANSPARENT },
                        ))
                        .corner_radius(egui::CornerRadius::same(7));
                        if ui.add(btn).clicked() {
                            self.tab = tab_val;
                            if tab_val == StudioTab::Edit {
                                self.preview_dirty = true;
                            }
                        }
                    }

                    ui.add_space(6.0);
                    ui.separator();
                    if ui.button("Open").clicked() {
                        self.open_project_dialog();
                    }
                    if ui.button("Save").clicked() {
                        self.save_project_dialog();
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        egui::Frame::new()
                            .fill(Color32::from_rgba_unmultiplied(16, 185, 129, 24))
                            .stroke(egui::Stroke::new(
                                1.0_f32,
                                Color32::from_rgba_unmultiplied(16, 185, 129, 80),
                            ))
                            .corner_radius(egui::CornerRadius::same(12))
                            .inner_margin(egui::Margin::symmetric(10, 3))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new("● 100% Pure Rust")
                                        .size(11.5)
                                        .color(theme::ACCENT_EMERALD),
                                );
                            });

                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!(
                                "{} rushes  •  {:.1}s",
                                self.project.timeline.video_clips.len(),
                                self.project.timeline.total_duration_sec()
                            ))
                            .size(12.0)
                            .color(theme::TEXT_MUTED),
                        );
                    });
                });
            });

        // Optional status banner
        if let Some((msg, color)) = self.status_banner.clone() {
            egui::TopBottomPanel::bottom("status_bar")
                .exact_height(28.0)
                .show(ctx, |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.label(RichText::new(msg).color(color).size(12.5));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("✕").clicked() {
                                self.status_banner = None;
                            }
                        });
                    });
                });
        }

        match self.tab {
            StudioTab::Record => recorder_ui::show(ctx, self),
            StudioTab::Edit => editor_ui::show(ctx, self),
            StudioTab::Export => export_ui::show(ctx, self),
        }
    }
}
