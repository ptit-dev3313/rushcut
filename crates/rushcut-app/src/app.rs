use crate::audio_player::TimelineAudioPlayer;
use crate::preview_worker::{PreviewRequest, PreviewWorker};
use crate::history::History;
use crate::options_ui::OptionsForm;
use crate::project_ops::{open_folder, Dialog, ProjectAction};
use crate::settings::AppSettings;
use crate::updater::Updater;
use crate::shortcuts::{Action, Shortcut};
use crate::waveform::WaveformCache;
use crate::window_mode::{WindowMode, WindowState, SETTLE_TIME};
use crate::{editor_ui, export_ui, home_ui, recorder_ui, theme};
use crossbeam_channel::{Receiver, Sender};
use egui::{Color32, ColorImage, RichText, TextureHandle, TextureOptions};
use rushcut_capture::{
    enumerate_monitors, enumerate_windows, list_input_devices, list_loopback_devices,
    AudioDeviceInfo, AudioLevelMeter, AudioRecorder, CaptureConfig, CaptureSession, CaptureTarget,
    GlobalHotkey, MonitorInfo, WindowInfo,
};
use rushcut_core::{
    evaluate_zoom, generate_auto_zooms, project_dir, AssetKind, AudioClip, AudioTrackKind, ClipSpan,
    CursorTrack, MediaAsset, Project, VideoClip, ZoomSegment, ZoomViewport,
};
use rushcut_render::{mix_timeline_to_pcm, probe_media, ExportProgress, Mp4VideoStream};
use rushcut_youtube::{
    OAuthCredentials, UploadMetadata, UploadProgress, UploadedVideo, YouTubeAuth,
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StudioTab {
    Record,
    Edit,
    Export,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidePanelTab {
    Inspector,
    Media,
}

pub struct StatusBanner {
    pub text: String,
    pub color: Color32,
    /// Errors stay until dismissed.
    pub expires: Option<Instant>,
}

/// Mixed timeline audio, reused until the clips change.
pub struct MixCache {
    video: Vec<VideoClip>,
    audio: Vec<AudioClip>,
    pcm: Arc<Vec<f32>>,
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
    /// Moves the dragged clip and everything selected with it.
    MoveClips {
        id: Uuid,
        spans: Vec<ClipSpan>,
        grab_x: f32,
    },
    /// Trims the dragged clip and the clips of its group that share the edge.
    TrimClips {
        start: bool,
        spans: Vec<ClipSpan>,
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

/// Dragging the zoom frame on the preview. Positions are in 0..=1 of the picture.
#[derive(Debug, Clone, Copy)]
pub enum ZoomDrag {
    /// Moves the frame; holds the pointer's distance from its top left corner.
    Move(f32, f32),
    /// Draws the frame from this fixed corner to the pointer.
    Stretch(f32, f32),
}

pub struct RushCutApp {
    pub tab: StudioTab,
    pub project: Project,
    /// File of the open project. `None` shows the home screen.
    pub project_path: Option<PathBuf>,
    /// The project as last written to disk.
    pub saved_project: Project,
    pub dirty_since: Option<Instant>,
    pub history: History,
    pub missing_media: HashSet<Uuid>,
    pub settings: AppSettings,
    /// Last change of each `settings.recent` entry; `None` if the file is gone.
    pub recent_modified: Vec<Option<SystemTime>>,
    pub dialog: Option<Dialog>,
    pub allow_close: bool,
    pub window_title: String,
    pub window: WindowState,
    pub updater: Updater,

    /// Off in tests: the shortcut would reach into other programs.
    pub hotkey_enabled: bool,
    hotkey: Option<GlobalHotkey>,
    hotkey_wanted: Option<Shortcut>,
    /// Why the recording shortcut doesn't work outside RushCut.
    pub hotkey_error: Option<String>,
    hotkey_tx: Sender<()>,
    hotkey_rx: Receiver<()>,
    pub status_banner: Option<StatusBanner>,

    // Recorder state
    pub monitors: Vec<MonitorInfo>,
    pub windows: Vec<WindowInfo>,
    pub selected_target: Option<CaptureTarget>,
    pub input_devices: Vec<AudioDeviceInfo>,
    pub loopback_devices: Vec<AudioDeviceInfo>,
    pub selected_mic: Option<String>,
    pub selected_loopback: Option<String>,
    pub active_session: Option<CaptureSession>,
    /// Set while the window shrinks, just before the capture starts.
    pub recording_requested: Option<Instant>,

    // Editor state
    pub playhead_sec: f64,
    pub is_playing: bool,
    pub last_tick: Instant,
    pub timeline_px_per_sec: f32,
    pub snap_enabled: bool,
    pub timeline_drag: Option<TimelineDrag>,
    pub selected: SelectedItem,
    /// Clips selected together, with Ctrl+click. Only counts while it holds `selected`.
    pub multi_selection: Vec<Uuid>,
    pub zoom_drag: Option<ZoomDrag>,
    /// Shows the zoomed picture while a zoom is selected, instead of its frame.
    pub zoom_result: bool,
    pub preview_worker: PreviewWorker,
    pub editor_preview_tex: Option<TextureHandle>,
    pub preview_error: Option<String>,
    pub side_tab: SidePanelTab,
    pub waveforms: WaveformCache,
    pub mix_cache: Option<MixCache>,
    pub last_preview_requested_sec: f64,
    last_preview_zoom: ZoomViewport,
    pub preview_dirty: bool,
    pub preview_has_source: bool,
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
    pub fn new(ctx: &egui::Context, settings: AppSettings, open: Option<PathBuf>) -> Self {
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

        let project = Project::default();
        let (hotkey_tx, hotkey_rx) = crossbeam_channel::bounded(1);
        let mut app = Self {
            tab: StudioTab::Record,
            saved_project: project.clone(),
            history: History::new(&project),
            project,
            project_path: None,
            dirty_since: None,
            missing_media: HashSet::new(),
            settings,
            recent_modified: Vec::new(),
            dialog: None,
            allow_close: false,
            window_title: String::new(),
            window: WindowState::default(),
            updater: Updater::disabled(),
            hotkey_enabled: false,
            hotkey: None,
            hotkey_wanted: None,
            hotkey_error: None,
            hotkey_tx,
            hotkey_rx,
            status_banner: None,
            monitors,
            windows,
            selected_target,
            input_devices,
            loopback_devices,
            selected_mic,
            selected_loopback,
            active_session: None,
            recording_requested: None,
            playhead_sec: 0.0,
            is_playing: false,
            last_tick: Instant::now(),
            timeline_px_per_sec: 68.0,
            snap_enabled: true,
            timeline_drag: None,
            selected: SelectedItem::None,
            multi_selection: Vec::new(),
            zoom_drag: None,
            zoom_result: false,
            preview_worker: PreviewWorker::spawn(ctx.clone()),
            editor_preview_tex: None,
            preview_error: None,
            side_tab: SidePanelTab::Inspector,
            waveforms: WaveformCache::spawn(ctx.clone()),
            mix_cache: None,
            last_preview_requested_sec: -1.0,
            last_preview_zoom: ZoomViewport::default(),
            preview_dirty: true,
            preview_has_source: false,
            audio_player: None,
            voiceover_recorder: None,
            voiceover_meter: AudioLevelMeter::default(),
            export_output_path: PathBuf::new(),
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
        };
        app.refresh_recent();
        if let Some(path) = open {
            app.request_action(ProjectAction::Open(path));
        }
        app
    }

    pub fn refresh_devices(&mut self) {
        self.monitors = enumerate_monitors();
        self.windows = enumerate_windows();
        self.input_devices = list_input_devices();
        self.loopback_devices = list_loopback_devices();
        if self.selected_target.is_none() {
            self.selected_target = self.monitors.first().cloned().map(CaptureTarget::Monitor);
        }
        self.set_status("Screens, windows and audio devices refreshed", theme::ACCENT_EMERALD);
    }

    pub fn set_status(&mut self, msg: impl Into<String>, color: Color32) {
        self.status_banner = Some(StatusBanner {
            text: msg.into(),
            color,
            expires: Some(Instant::now() + Duration::from_secs(8)),
        });
    }

    pub fn set_error(&mut self, msg: impl Into<String>) {
        self.status_banner = Some(StatusBanner {
            text: msg.into(),
            color: theme::ACCENT_RECORD,
            expires: None,
        });
    }

    /// Shrinks the window to the recording bar; the capture starts once that is done.
    pub fn start_recording(&mut self) {
        self.stop_playback();
        if self.selected_target.is_none() {
            self.set_status("Please select a monitor or app window to record.", theme::ACCENT_AMBER);
            return;
        }
        self.recording_requested = Some(Instant::now());
    }

    fn start_capture(&mut self) {
        let (Some(output_dir), Some(target)) = (self.media_dir(), self.selected_target.clone())
        else {
            return;
        };

        let cfg = CaptureConfig {
            target,
            fps: self.settings.capture_fps,
            record_system_audio: self.settings.record_system_audio,
            system_audio_device: self.selected_loopback.clone(),
            record_mic: self.settings.record_mic,
            mic_device: self.selected_mic.clone(),
            output_dir,
        };

        match CaptureSession::start(cfg) {
            Ok(session) => {
                self.active_session = Some(session);
                self.settings.save();
                self.status_banner = None;
            }
            Err(e) => {
                self.set_error(format!("Failed to start recording: {}", e));
            }
        }
    }

    pub fn stop_recording(&mut self) {
        let Some(session) = self.active_session.take() else {
            return;
        };
        match session.stop() {
            Ok(rush) => {
                let dur = rush.duration_sec.max(0.2);
                self.add_rush(
                    MediaAsset {
                        id: Uuid::new_v4(),
                        name: rush.name.clone(),
                        kind: AssetKind::VideoRush,
                        path: rush.video_path,
                        duration_sec: dur,
                        width: rush.width,
                        height: rush.height,
                        fps: rush.fps,
                        cursor_track_path: Some(rush.cursor_track_path),
                    },
                    rush.system_audio_path,
                    rush.mic_audio_path,
                );
                // A finished take must survive a crash, whatever the autosave setting.
                if self.save_project() {
                    self.set_status(
                        format!("Recorded {dur:.1}s and added it to the timeline"),
                        theme::ACCENT_EMERALD,
                    );
                }
            }
            Err(e) => {
                self.set_error(format!("Error stopping recording: {}", e));
            }
        }
    }

    /// Adds a video with its optional separate audio tracks to the project and timeline.
    fn add_rush(&mut self, video: MediaAsset, system: Option<PathBuf>, mic: Option<PathBuf>) {
        let (name, dur) = (video.name.clone(), video.duration_sec);
        let asset_id = self.project.add_asset(video);
        let (clip_id, start) =
            self.project
                .timeline
                .append_video_clip(asset_id, name.clone(), dur);

        let mut group = vec![clip_id];
        for (path, kind, track, suffix) in [
            (system, AssetKind::SystemAudio, AudioTrackKind::SystemAudio, "System"),
            (mic, AssetKind::MicrophoneAudio, AudioTrackKind::Microphone, "Mic"),
        ] {
            let Some(path) = path else { continue };
            let name = format!("{name} ({suffix})");
            let id = self.project.add_asset(audio_asset(name.clone(), kind, path, dur));
            let clip = self
                .project
                .timeline
                .add_audio_clip(id, name, track, start, dur);
            group.push(clip);
        }
        if group.len() > 1 {
            self.project.timeline.group(&group);
        }
        self.selected = SelectedItem::VideoClip(clip_id);
        self.preview_dirty = true;
    }

    pub fn import_video_dialog(&mut self) {
        if let Some(paths) = rfd::FileDialog::new()
            .add_filter("MP4 video (H.264)", VIDEO_EXTS)
            .pick_files()
        {
            self.import_files(&paths, AudioTrackKind::Voiceover);
        }
    }

    pub fn import_audio_overlay_dialog(&mut self, track: AudioTrackKind) {
        if let Some(paths) = rfd::FileDialog::new()
            .add_filter("Audio", AUDIO_EXTS)
            .pick_files()
        {
            self.import_files(&paths, track);
        }
    }

    /// Imports videos at the end of the timeline and audio at the playhead. Files are used
    /// where they are, not copied.
    pub fn import_files(&mut self, paths: &[PathBuf], audio_track: AudioTrackKind) {
        let mut imported = 0usize;
        let mut failed = Vec::new();
        for path in paths {
            let ext = path
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            let result = if VIDEO_EXTS.contains(&ext.as_str()) {
                self.import_video(path)
            } else if AUDIO_EXTS.contains(&ext.as_str()) {
                self.import_audio(path, audio_track)
            } else {
                Err("unsupported file type".into())
            };
            match result {
                Ok(()) => imported += 1,
                Err(e) => failed.push(format!("{}: {e}", file_name(path))),
            }
        }
        if !failed.is_empty() {
            self.set_error(format!("Could not import {}", failed.join(", ")));
        } else if imported > 0 {
            self.set_status(format!("Imported {}", count(imported, "file")), theme::ACCENT_EMERALD);
        }
    }

    fn import_video(&mut self, path: &Path) -> Result<(), String> {
        let info = probe_media(path).map_err(|_| "the file can't be read".to_string())?;
        if !info.has_video {
            return Err("no video track found".into());
        }
        // Decode one frame now: only H.264 is supported, and a silent black clip is worse
        // than an error.
        Mp4VideoStream::open(path)
            .and_then(|mut s| s.decode_at(0.0))
            .map_err(|_| "only H.264 video is supported".to_string())?;

        // RushCut recordings keep their audio and cursor data in files beside the video.
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let sidecar = |suffix: &str| {
            let p = path.with_file_name(format!("{stem}{suffix}"));
            p.exists().then_some(p)
        };
        self.add_rush(
            MediaAsset {
                id: Uuid::new_v4(),
                name: stem.to_string(),
                kind: AssetKind::VideoRush,
                path: path.to_path_buf(),
                duration_sec: info.duration_sec,
                width: info.width.max(2),
                height: info.height.max(2),
                fps: info.fps,
                cursor_track_path: sidecar("_cursor.json"),
            },
            sidecar("_sys.wav"),
            sidecar("_mic.wav"),
        );
        Ok(())
    }

    fn import_audio(&mut self, path: &Path, track: AudioTrackKind) -> Result<(), String> {
        let info = probe_media(path).map_err(|_| "the file can't be read".to_string())?;
        let name = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let kind = match track {
            AudioTrackKind::Music => AssetKind::MusicAudio,
            _ => AssetKind::VoiceoverAudio,
        };
        let asset = audio_asset(name, kind, path.to_path_buf(), info.duration_sec);
        let id = self.project.add_asset(asset);
        self.add_asset_to_timeline(id);
        Ok(())
    }

    /// Puts a media item on the timeline: video at the end, audio at the playhead.
    pub fn add_asset_to_timeline(&mut self, asset_id: Uuid) {
        let Some(asset) = self.project.asset(asset_id).cloned() else {
            return;
        };
        let track = match asset.kind {
            AssetKind::VideoRush => {
                let (id, _) = self.project.timeline.append_video_clip(
                    asset.id,
                    asset.name,
                    asset.duration_sec,
                );
                self.selected = SelectedItem::VideoClip(id);
                self.preview_dirty = true;
                return;
            }
            AssetKind::SystemAudio => AudioTrackKind::SystemAudio,
            AssetKind::MicrophoneAudio => AudioTrackKind::Microphone,
            AssetKind::VoiceoverAudio => AudioTrackKind::Voiceover,
            AssetKind::MusicAudio => AudioTrackKind::Music,
        };
        let id = self.project.timeline.add_audio_clip(
            asset.id,
            asset.name,
            track,
            self.playhead_sec,
            asset.duration_sec,
        );
        self.selected = SelectedItem::AudioClip(id);
    }

    /// Starts or stops recording a LIVE voiceover directly over the video at the current playhead!
    pub fn toggle_live_voiceover(&mut self) {
        if let Some((rec, path, start_sec, started_at)) = self.voiceover_recorder.take() {
            let dur = started_at.elapsed().as_secs_f64().max(0.2);
            self.stop_playback();
            match rec.stop() {
                Ok(_) => {
                    let name = format!("Voiceover @{:.1}s", start_sec);
                    let asset_id = self.project.add_asset(audio_asset(
                        name.clone(),
                        AssetKind::VoiceoverAudio,
                        path,
                        dur,
                    ));
                    let clip_id = self.project.timeline.add_audio_clip(
                        asset_id,
                        name,
                        AudioTrackKind::Voiceover,
                        start_sec,
                        dur,
                    );
                    self.selected = SelectedItem::AudioClip(clip_id);
                    self.set_status(
                        format!("Voiceover recorded ({dur:.1}s)"),
                        theme::ACCENT_EMERALD,
                    );
                }
                Err(e) => {
                    self.set_error(format!("Voiceover save error: {}", e));
                }
            }
        } else {
            let stamp = chrono::Local::now().format("%Y%m%d_%H%M%S").to_string();
            let Some(dir) = self.media_dir() else {
                return;
            };
            if let Err(e) = std::fs::create_dir_all(&dir) {
                self.set_error(format!("Could not create {}: {e}", dir.display()));
                return;
            }
            let vo_path = dir.join(format!("Voiceover_{}.wav", stamp));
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
                    self.set_status("Recording voiceover...", theme::ACCENT_RECORD);
                }
                Err(e) => {
                    self.set_error(format!("Could not start mic for voiceover: {}", e));
                }
            }
        }
    }

    pub fn auto_generate_zooms(&mut self) {
        let mut added = 0usize;
        // Regenerate instead of stacking duplicates; zooms added by hand stay.
        self.project
            .timeline
            .zoom_segments
            .retain(|z| !z.auto_generated);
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
                format!("Added {} from your clicks", count(added, "zoom")),
                theme::ACCENT_PURPLE,
            );
        } else {
            self.set_status(
                "No mouse clicks were recorded. Use Zoom in to add a zoom by hand.",
                theme::ACCENT_AMBER,
            );
        }
    }

    pub fn add_zoom_at_playhead(&mut self) {
        let seg = ZoomSegment::new(self.playhead_sec, 2.5, 1.85, 0.5, 0.5);
        let id = seg.id;
        self.project.timeline.zoom_segments.push(seg);
        self.selected = SelectedItem::Zoom(id);
        self.zoom_result = false;
        // Pause to choose the area, except while the user is talking over the video.
        if self.voiceover_recorder.is_none() {
            self.stop_playback();
        }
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
            if let Some(pcm) = self.mixed_audio().filter(|p| !p.is_empty()) {
                self.audio_player = TimelineAudioPlayer::play_from(pcm, self.playhead_sec).ok();
            }
            self.last_tick = Instant::now();
        }
    }

    fn mixed_audio(&mut self) -> Option<Arc<Vec<f32>>> {
        let t = &self.project.timeline;
        if let Some(c) = &self.mix_cache {
            if c.video == t.video_clips && c.audio == t.audio_clips {
                return Some(c.pcm.clone());
            }
        }
        let pcm = Arc::new(mix_timeline_to_pcm(&self.project).ok()?);
        self.mix_cache = Some(MixCache {
            video: t.video_clips.clone(),
            audio: t.audio_clips.clone(),
            pcm: pcm.clone(),
        });
        Some(pcm)
    }

    pub fn split_at_playhead(&mut self) {
        if self.project.timeline.split_at(self.playhead_sec, true) {
            self.preview_dirty = true;
        }
    }

    pub fn delete_selected(&mut self) {
        match self.selected {
            SelectedItem::VideoClip(_) | SelectedItem::AudioClip(_) => {
                let ids = self.selected_clips();
                self.project.timeline.delete_clips(&ids);
            }
            SelectedItem::Zoom(id) => {
                self.project.timeline.delete_zoom(id);
            }
            SelectedItem::None => return,
        }
        self.selected = SelectedItem::None;
        self.preview_dirty = true;
    }

    /// Every selected clip, including the ones grouped with them.
    pub fn selected_clips(&self) -> Vec<Uuid> {
        let (SelectedItem::VideoClip(id) | SelectedItem::AudioClip(id)) = self.selected else {
            return Vec::new();
        };
        if self.multi_selection.contains(&id) {
            self.project.timeline.with_groups(&self.multi_selection)
        } else {
            self.project.timeline.with_groups(&[id])
        }
    }

    /// Ctrl+click: adds a clip and its group to the selection, or takes them out.
    pub fn toggle_selected(&mut self, item: SelectedItem) {
        let (SelectedItem::VideoClip(id) | SelectedItem::AudioClip(id)) = item else {
            self.selected = item;
            return;
        };
        let mut all = self.selected_clips();
        let clicked = self.project.timeline.with_groups(&[id]);
        if all.contains(&id) {
            all.retain(|c| !clicked.contains(c));
            let t = &self.project.timeline;
            self.selected = match all.first() {
                Some(id) if t.video_clips.iter().any(|c| c.id == *id) => SelectedItem::VideoClip(*id),
                Some(id) => SelectedItem::AudioClip(*id),
                None => SelectedItem::None,
            };
        } else {
            all.extend(clicked);
            self.selected = item;
        }
        self.multi_selection = all;
    }

    pub fn group_selected(&mut self) {
        let ids = self.selected_clips();
        if ids.len() > 1 && !self.project.timeline.is_one_group(&ids) {
            self.project.timeline.group(&ids);
            self.set_status(format!("Grouped {}", count(ids.len(), "clip")), theme::ACCENT_EMERALD);
        }
    }

    pub fn ungroup_selected(&mut self) {
        let ids = self.selected_clips();
        if ids.len() > 1 {
            self.project.timeline.ungroup(&ids);
            // Only the clicked clip stays selected, so it can be moved on its own at once.
            self.multi_selection.clear();
        }
    }

    /// Whether the preview shows the whole picture with the frame of the selected zoom on it.
    pub fn is_framing_zoom(&self) -> bool {
        matches!(self.selected, SelectedItem::Zoom(_)) && !self.zoom_result && !self.is_playing
    }

    /// Selects a zoom and brings the playhead to it, so the picture it zooms on is shown.
    pub fn open_zoom(&mut self, id: Uuid) {
        self.selected = SelectedItem::Zoom(id);
        self.zoom_result = false;
        self.show_full_zoom(id);
    }

    /// Moves the playhead where the zoom is complete, unless it already is there.
    pub fn show_full_zoom(&mut self, id: Uuid) {
        let zooms = &self.project.timeline.zoom_segments;
        let Some(z) = zooms.iter().find(|z| z.id == id) else { return };
        if z.weight_at(self.playhead_sec) < 1.0 && !self.is_playing {
            let half = z.duration_sec() * 0.5;
            self.seek(z.start_sec + z.transition_in_sec.min(half));
        }
    }

    fn preview_zoom(&self) -> ZoomViewport {
        if self.is_framing_zoom() {
            ZoomViewport::default()
        } else {
            evaluate_zoom(&self.project.timeline.zoom_segments, self.playhead_sec)
        }
    }

    pub fn seek(&mut self, sec: f64) {
        self.stop_playback();
        self.playhead_sec = sec.clamp(0.0, self.project.timeline.total_duration_sec());
        self.preview_dirty = true;
    }

    /// Preview size in the aspect ratio of the export preset.
    pub fn preview_size(&self) -> (u32, u32) {
        let (w, h) = self.project.export_preset.resolution();
        let scale = 1280.0 / w.max(h) as f32;
        ((w as f32 * scale) as u32, (h as f32 * scale) as u32)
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

    fn update_playback_and_previews(&mut self, ctx: &egui::Context) {
        // 1. Recording: start it once the window has shrunk, then refresh time and meters.
        // 10 times a second is enough and leaves the computer to the capture.
        if let Some(requested) = self.recording_requested {
            if requested.elapsed() >= SETTLE_TIME {
                self.recording_requested = None;
                self.start_capture();
            }
        }
        if self.wanted_window_mode() == WindowMode::Bar {
            ctx.request_repaint_after(Duration::from_millis(100));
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
            request_next_frame(ctx);
        }

        // 3. Request editor preview frame when playhead or zoom/canvas changes
        if self.tab == StudioTab::Edit {
            let delta = (self.playhead_sec - self.last_preview_requested_sec).abs();
            let zoom = self.preview_zoom();
            if self.preview_dirty || delta >= 0.04 || zoom != self.last_preview_zoom {
                self.last_preview_zoom = zoom;
                self.preview_dirty = false;
                self.last_preview_requested_sec = self.playhead_sec;
                let clip = self.project.timeline.video_at(self.playhead_sec);
                let source =
                    clip.and_then(|(c, t)| self.project.asset(c.asset_id).map(|a| (a, t)));
                self.preview_has_source = source.is_some();
                if let Some((asset, source_time_sec)) = source {
                    self.preview_worker.request(PreviewRequest {
                        asset_id: asset.id,
                        video_path: asset.path.clone(),
                        cursor_path: asset.cursor_track_path.clone(),
                        source_time_sec,
                        zoom,
                        canvas: self.project.canvas.clone(),
                        size: self.preview_size(),
                    });
                } else {
                    self.editor_preview_tex = None;
                    self.preview_error = None;
                }
            }

            // A frame may still arrive after the playhead moved into a gap.
            match self.preview_worker.poll().filter(|_| self.preview_has_source) {
                Some(Ok(frame)) => {
                    self.preview_error = None;
                    let image = ColorImage::from_rgba_unmultiplied(
                        [frame.width as usize, frame.height as usize],
                        &frame.data,
                    );
                    set_texture(ctx, &mut self.editor_preview_tex, "editor_preview", image);
                }
                Some(Err(e)) => {
                    self.editor_preview_tex = None;
                    self.preview_error = Some(e);
                }
                None => {}
            }
            self.waveforms.poll();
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
            ctx.request_repaint_after(Duration::from_millis(100));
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
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if let Some((msg, col)) = yt_status {
            self.set_status(msg, col);
        }
    }
}

const VIDEO_EXTS: &[&str] = &["mp4", "m4v", "mov"];
const AUDIO_EXTS: &[&str] = &["wav", "mp3", "m4a", "aac", "flac", "ogg"];

fn audio_asset(name: String, kind: AssetKind, path: PathBuf, duration_sec: f64) -> MediaAsset {
    MediaAsset {
        id: Uuid::new_v4(),
        name,
        kind,
        path,
        duration_sec,
        width: 0,
        height: 0,
        fps: 0.0,
        cursor_track_path: None,
    }
}

/// Keeps playback near 120 frames per second; without vsync nothing else limits it.
fn request_next_frame(ctx: &egui::Context) {
    // egui subtracts the time it expects a frame to take from the delay.
    let predicted = ctx.input(|i| i.predicted_dt);
    ctx.request_repaint_after(Duration::from_secs_f32(predicted + 1.0 / 120.0));
}

/// "1 file", "2 files"
pub fn count(n: usize, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn set_texture(
    ctx: &egui::Context,
    slot: &mut Option<TextureHandle>,
    name: &str,
    image: ColorImage,
) {
    match slot {
        Some(tex) => tex.set(image, TextureOptions::LINEAR),
        None => *slot = Some(ctx.load_texture(name, image, TextureOptions::LINEAR)),
    }
}

impl eframe::App for RushCutApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.ui(ctx);
    }

    fn on_exit(&mut self) {
        self.updater.install_on_exit(self.settings.auto_update);
    }
}

impl RushCutApp {
    pub fn ui(&mut self, ctx: &egui::Context) {
        self.handle_window(ctx);
        self.update_playback_and_previews(ctx);
        let bar = self.window.mode == WindowMode::Bar;
        self.update_hotkey(ctx);
        if let Some(version) = self.updater.poll(ctx, self.settings.auto_update && !bar) {
            self.set_status(
                format!("RushCut {version} is ready to install. See Options."),
                theme::ACCENT_EMERALD,
            );
        }
        if self.dialog.is_none() {
            self.handle_shortcuts(ctx);
            if !bar {
                self.handle_dropped_files(ctx);
            }
        }

        if bar {
            recorder_ui::show_bar(ctx, self);
        } else if self.is_open() {
            self.top_bar(ctx);
            self.status_bar(ctx);
            match self.tab {
                StudioTab::Record => recorder_ui::show(ctx, self),
                StudioTab::Edit => editor_ui::show(ctx, self),
                StudioTab::Export => export_ui::show(ctx, self),
            }
        } else {
            if self.status_banner.is_some() {
                self.status_bar(ctx);
            }
            home_ui::show(ctx, self);
        }
        if !bar {
            home_ui::show_dialog(ctx, self);
        }

        self.track_changes(ctx);
        if self.allow_close {
            self.close_window(ctx);
        } else {
            self.sync_window(ctx);
        }
    }

    fn handle_window(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close {
            self.request_action(ProjectAction::Quit);
            if !self.allow_close {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
        }

        let title = if self.is_open() {
            format!("{} - RushCut", self.project.name)
        } else {
            "RushCut".into()
        };
        if title != self.window_title {
            if self.window_title.is_empty() {
                ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(egui::SystemTheme::Dark));
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }

        if let Some(expires) = self.status_banner.as_ref().and_then(|b| b.expires) {
            match expires.checked_duration_since(Instant::now()) {
                Some(left) => ctx.request_repaint_after(left),
                None => self.status_banner = None,
            }
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let paths: Vec<PathBuf> = ctx.input(|i| {
            let files = &i.raw.dropped_files;
            files.iter().filter_map(|f| f.path.clone()).collect()
        });
        let Some(first) = paths.first() else { return };
        if first.extension().is_some_and(|e| e == rushcut_core::PROJECT_EXT) {
            self.request_action(ProjectAction::Open(first.clone()));
        } else if self.is_open() {
            self.import_files(&paths, AudioTrackKind::Voiceover);
            self.tab = StudioTab::Edit;
            self.preview_dirty = true;
        } else {
            self.set_status("Create or open a project first", theme::ACCENT_AMBER);
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let bar = self.window.mode == WindowMode::Bar;
        let (open, editing) = (self.is_open(), self.tab == StudioTab::Edit);
        let pressed = self.settings.shortcuts.take_pressed(ctx, |action| match action {
            Action::ToggleRecording => true,
            _ if bar => false,
            Action::NewProject | Action::OpenProject | Action::Options => true,
            _ if action.is_editing() => open && editing,
            _ => open,
        });
        for action in pressed {
            self.run_action(action);
        }
    }

    fn run_action(&mut self, action: Action) {
        match action {
            Action::ToggleRecording => self.toggle_recording(),
            Action::NewProject => self.show_new_project(),
            Action::OpenProject => self.open_project_dialog(),
            Action::Options => self.dialog = Some(Dialog::Options(OptionsForm::default())),
            Action::Save => {
                if self.save_project() {
                    self.set_status("Project saved", theme::ACCENT_EMERALD);
                }
            }
            Action::SaveAs => self.save_as_dialog(),
            Action::PlayPause => self.toggle_playback(),
            Action::Split => self.split_at_playhead(),
            Action::Delete => self.delete_selected(),
            Action::Group => self.group_selected(),
            Action::Ungroup => self.ungroup_selected(),
            Action::AddZoom => self.add_zoom_at_playhead(),
            Action::AutoZoom => self.auto_generate_zooms(),
            Action::Voiceover => self.toggle_live_voiceover(),
            Action::Undo => self.undo(),
            Action::Redo => self.redo(),
            Action::StepBack => self.seek(self.playhead_sec - 1.0 / 30.0),
            Action::StepForward => self.seek(self.playhead_sec + 1.0 / 30.0),
            Action::GoToStart => self.seek(0.0),
            Action::GoToEnd => self.seek(f64::MAX),
        }
    }

    /// Starts or stops from anywhere; from the home screen it records into a new project.
    pub fn toggle_recording(&mut self) {
        if self.active_session.is_some() {
            self.stop_recording();
        } else if self.recording_requested.take().is_none() && self.dialog.is_none() {
            if self.voiceover_recorder.is_some() {
                self.toggle_live_voiceover();
            }
            if !self.is_open() {
                self.quick_recording();
            }
            if self.is_open() {
                self.tab = StudioTab::Record;
                self.start_recording();
            }
        }
    }

    /// Keeps the system-wide recording shortcut in step with the options, and obeys it.
    fn update_hotkey(&mut self, ctx: &egui::Context) {
        if !self.hotkey_enabled {
            return;
        }
        // Released while a new one is typed, so that the current one can be typed too.
        let listening =
            matches!(&self.dialog, Some(Dialog::Options(form)) if form.listening.is_some());
        let wanted = self
            .settings
            .shortcuts
            .get(Action::ToggleRecording)
            .filter(|_| !listening);
        if wanted != self.hotkey_wanted {
            self.hotkey_wanted = wanted;
            self.hotkey = None;
            self.hotkey_error = None;
            if let Some((shortcut, combo)) = wanted.and_then(|s| Some((s, s.hotkey()?))) {
                let (tx, ctx) = (self.hotkey_tx.clone(), ctx.clone());
                let registered = GlobalHotkey::register(combo, move || {
                    let _ = tx.try_send(());
                    ctx.request_repaint();
                });
                match registered {
                    Ok(hotkey) => self.hotkey = Some(hotkey),
                    Err(e) => {
                        self.hotkey_error = Some(format!(
                            "{shortcut} only works inside RushCut: {e}."
                        ));
                    }
                }
            }
        }
        if self.hotkey_rx.try_recv().is_ok() {
            self.toggle_recording();
        }
    }

    fn top_bar(&mut self, ctx: &egui::Context) {
        // The narrow recording panel has the tabs on their own row.
        let narrow = self.tab == StudioTab::Record;
        egui::TopBottomPanel::top("top_studio_bar")
            .exact_height(if narrow { 88.0 } else { 50.0 })
            .frame(
                egui::Frame::new()
                    .fill(theme::BG_PANEL)
                    .inner_margin(egui::Margin::symmetric(14, 6)),
            )
            .show(ctx, |ui| {
                let full = ui.max_rect();
                let (title_row, tabs_row) = if narrow {
                    full.split_top_bottom_at_y(full.top() + 38.0)
                } else {
                    (full, full)
                };
                let title_row = egui::UiBuilder::new()
                    .max_rect(title_row)
                    .layout(egui::Layout::left_to_right(egui::Align::Center));
                ui.scope_builder(title_row, |ui| {
                    self.project_menu(ui);
                    if self.tab == StudioTab::Edit {
                        let can_undo = self.history.can_undo();
                        let can_redo = self.history.can_redo();
                        if ui
                            .add_enabled(can_undo, egui::Button::new(RichText::new("↶").size(20.0)).frame(false))
                            .on_hover_text(self.settings.shortcuts.hint("Undo", Action::Undo))
                            .clicked()
                        {
                            self.undo();
                        }
                        if ui
                            .add_enabled(can_redo, egui::Button::new(RichText::new("↷").size(20.0)).frame(false))
                            .on_hover_text(self.settings.shortcuts.hint("Redo", Action::Redo))
                            .clicked()
                        {
                            self.redo();
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (text, color) = if self.is_dirty() {
                            ("Unsaved changes", theme::ACCENT_AMBER)
                        } else {
                            ("Saved", theme::TEXT_MUTED)
                        };
                        ui.label(RichText::new(text).size(12.0).color(color));
                    });
                });

                // Tabs are centered on the window, whatever the project name length.
                let tabs_w = if narrow { full.width() } else { 276.0 };
                let rect = egui::Rect::from_center_size(tabs_row.center(), egui::vec2(tabs_w, 34.0));
                ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                    ui.columns(3, |cols| {
                        for (col, (tab, label)) in cols.iter_mut().zip([
                            (StudioTab::Record, "Record"),
                            (StudioTab::Edit, "Edit"),
                            (StudioTab::Export, "Export"),
                        ]) {
                            if theme::tab_button(col, label, self.tab == tab).clicked() {
                                self.tab = tab;
                                self.preview_dirty = true;
                            }
                        }
                    });
                });
            });
    }

    fn project_menu(&mut self, ui: &mut egui::Ui) {
        let mut name: String = self.project.name.chars().take(28).collect();
        if name.len() < self.project.name.len() {
            name.push('…');
        }
        let title = RichText::new(format!("{name}  ⏷"))
            .family(theme::semibold())
            .size(14.0);
        ui.menu_button(title, |ui| {
            ui.set_min_width(240.0);
            ui.label(RichText::new("Project name").size(12.0).color(theme::TEXT_MUTED));
            ui.text_edit_singleline(&mut self.project.name);
            ui.separator();

            let keys = self.settings.shortcuts.clone();
            let item = |ui: &mut egui::Ui, text: &str, action: Option<Action>| {
                let shortcut = action.map(|a| keys.text(a)).unwrap_or_default();
                let clicked = ui
                    .add(egui::Button::new(text).shortcut_text(shortcut).frame(false))
                    .clicked();
                if clicked {
                    ui.close_menu();
                }
                clicked
            };
            if item(ui, "New project…", Some(Action::NewProject)) {
                self.show_new_project();
            }
            if item(ui, "Open project…", Some(Action::OpenProject)) {
                self.open_project_dialog();
            }
            if item(ui, "Save", Some(Action::Save)) && self.save_project() {
                self.set_status("Project saved", theme::ACCENT_EMERALD);
            }
            if item(ui, "Save as…", Some(Action::SaveAs)) {
                self.save_as_dialog();
            }
            if item(ui, "Show in folder", None) {
                if let Some(dir) = self.project_folder() {
                    open_folder(&dir);
                }
            }
            if ui
                .checkbox(&mut self.settings.autosave, "Save automatically")
                .changed()
            {
                self.settings.save();
            }
            ui.separator();
            if item(ui, "Options…", Some(Action::Options)) {
                self.run_action(Action::Options);
            }
            if item(ui, "Close project", None) {
                self.request_action(ProjectAction::CloseProject);
            }
        });
    }

    fn status_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("status_bar")
            .exact_height(28.0)
            .frame(
                egui::Frame::new()
                    .fill(theme::BG_PANEL)
                    .inner_margin(egui::Margin::symmetric(14, 0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // The narrow recording panel already links to the folder.
                        let path = self.project_path.as_ref();
                        if let Some(path) = path.filter(|_| self.tab != StudioTab::Record) {
                            let dir = project_dir(path);
                            let text = RichText::new(dir.display().to_string())
                                .size(12.0)
                                .color(theme::TEXT_MUTED);
                            if ui
                                .add(egui::Button::new(text).frame(false))
                                .on_hover_text("Open the project folder")
                                .clicked()
                            {
                                open_folder(&dir);
                            }
                        }
                        let mut dismissed = false;
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            let Some(banner) = &self.status_banner else {
                                return;
                            };
                            if banner.expires.is_none() {
                                dismissed = ui
                                    .add(egui::Button::new("✕").frame(false))
                                    .on_hover_text("Dismiss")
                                    .clicked();
                            }
                            let text = RichText::new(&banner.text).size(12.5).color(banner.color);
                            ui.add(egui::Label::new(text).truncate())
                                .on_hover_text(&banner.text);
                        });
                        if dismissed {
                            self.status_banner = None;
                        }
                    });
                });
            });
    }
}
