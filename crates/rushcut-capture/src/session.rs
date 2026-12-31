use crate::audio::{AudioLevelMeter, AudioRecorder};
use crate::screen::ScreenCapturer;
use crate::targets::CaptureTarget;
use anyhow::{anyhow, Result};
use chrono::Local;
use crossbeam_channel::{bounded, Receiver};
use rushcut_core::CursorTrack;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct CaptureConfig {
    pub target: CaptureTarget,
    pub fps: u32,
    pub record_system_audio: bool,
    pub system_audio_device: Option<String>,
    pub record_mic: bool,
    pub mic_device: Option<String>,
    pub output_dir: PathBuf,
    pub ffmpeg_path: PathBuf,
    pub video_encoder: String,
}

#[derive(Debug, Clone)]
pub struct PreviewImage {
    pub width: u32,
    pub height: u32,
    /// RGBA8888 downscaled preview frame for egui texture upload.
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct RecordedRush {
    pub name: String,
    pub video_path: PathBuf,
    pub system_audio_path: Option<PathBuf>,
    pub mic_audio_path: Option<PathBuf>,
    pub cursor_track_path: PathBuf,
    pub duration_sec: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f32,
}

#[derive(Clone, Default)]
pub struct RecordingStats {
    pub frames_captured: Arc<AtomicU64>,
    pub elapsed_ms: Arc<AtomicU64>,
    pub mic_meter: AudioLevelMeter,
    pub sys_meter: AudioLevelMeter,
}

pub struct CaptureSession {
    stop_flag: Arc<AtomicBool>,
    video_handle: Option<JoinHandle<Result<(CursorTrack, f64, u32, u32)>>>,
    sys_recorder: Option<AudioRecorder>,
    mic_recorder: Option<AudioRecorder>,
    preview_rx: Receiver<PreviewImage>,
    stats: RecordingStats,
    rush_name: String,
    video_path: PathBuf,
    sys_audio_path: Option<PathBuf>,
    mic_audio_path: Option<PathBuf>,
    cursor_path: PathBuf,
    fps: u32,
}

impl CaptureSession {
    pub fn start(config: CaptureConfig) -> Result<Self> {
        std::fs::create_dir_all(&config.output_dir)?;

        let stamp = Local::now().format("%Y%m%d_%H%M%S").to_string();
        let rush_name = format!("Rush_{}", stamp);
        let video_path = config.output_dir.join(format!("{}.mp4", rush_name));
        let sys_audio_path = config
            .record_system_audio
            .then(|| config.output_dir.join(format!("{}_sys.wav", rush_name)));
        let mic_audio_path = config
            .record_mic
            .then(|| config.output_dir.join(format!("{}_mic.wav", rush_name)));
        let cursor_path = config.output_dir.join(format!("{}_cursor.json", rush_name));

        let stats = RecordingStats::default();
        let stop_flag = Arc::new(AtomicBool::new(false));

        let mut capturer = ScreenCapturer::new(config.target.clone())?;
        let (width, height) = capturer.dimensions();

        // Start FFmpeg live encoding pipe
        let mut ffmpeg_child = spawn_ffmpeg_recorder(
            &config.ffmpeg_path,
            width,
            height,
            config.fps,
            &config.video_encoder,
            &video_path,
        )?;

        // Start audio streams right after FFmpeg is ready
        let sys_recorder = if let Some(ref p) = sys_audio_path {
            match AudioRecorder::start(
                config.system_audio_device.as_deref(),
                true,
                p,
                stats.sys_meter.clone(),
            ) {
                Ok(r) => Some(r),
                Err(e) => {
                    tracing::warn!("Could not start system audio loopback: {}", e);
                    None
                }
            }
        } else {
            None
        };

        let mic_recorder = if let Some(ref p) = mic_audio_path {
            match AudioRecorder::start(
                config.mic_device.as_deref(),
                false,
                p,
                stats.mic_meter.clone(),
            ) {
                Ok(r) => Some(r),
                Err(e) => {
                    tracing::warn!("Could not start microphone recorder: {}", e);
                    None
                }
            }
        } else {
            None
        };

        let (preview_tx, preview_rx) = bounded::<PreviewImage>(2);
        let stop_clone = stop_flag.clone();
        let stats_clone = stats.clone();
        let fps = config.fps.max(1);

        let video_handle = thread::spawn(move || -> Result<(CursorTrack, f64, u32, u32)> {
            let mut stdin = ffmpeg_child
                .stdin
                .take()
                .ok_or_else(|| anyhow!("Failed to open FFmpeg stdin"))?;

            let frame_interval = Duration::from_secs_f64(1.0 / fps as f64);
            let start = Instant::now();
            let mut next_tick = start;
            let mut cursor_track = CursorTrack::default();
            let mut frame_idx = 0u64;

            while !stop_clone.load(Ordering::Relaxed) {
                let now = Instant::now();
                let elapsed = now.duration_since(start).as_secs_f64();
                stats_clone
                    .elapsed_ms
                    .store((elapsed * 1000.0) as u64, Ordering::Relaxed);

                let cursor_sample = capturer.sample_cursor(elapsed);
                cursor_track.samples.push(cursor_sample);

                if let Ok(bgra) = capturer.capture_frame() {
                    if stdin.write_all(bgra).is_err() {
                        break;
                    }
                    frame_idx += 1;
                    stats_clone
                        .frames_captured
                        .store(frame_idx, Ordering::Relaxed);

                    // Send a downscaled preview every 3rd frame to keep UI ultra-snappy
                    if frame_idx % 3 == 0 && !preview_tx.is_full() {
                        let preview = downscale_bgra_to_rgba(bgra, width, height, 640);
                        let _ = preview_tx.try_send(preview);
                    }
                }

                next_tick += frame_interval;
                let now_after = Instant::now();
                if next_tick > now_after {
                    thread::sleep(next_tick - now_after);
                } else {
                    next_tick = now_after;
                }
            }

            let duration_sec = start.elapsed().as_secs_f64();
            drop(stdin);
            let status = ffmpeg_child.wait()?;
            if !status.success() {
                tracing::warn!("FFmpeg recorder exited with status: {}", status);
            }

            Ok((cursor_track, duration_sec, width, height))
        });

        Ok(Self {
            stop_flag,
            video_handle: Some(video_handle),
            sys_recorder,
            mic_recorder,
            preview_rx,
            stats,
            rush_name,
            video_path,
            sys_audio_path,
            mic_audio_path,
            cursor_path,
            fps,
        })
    }

    pub fn stats(&self) -> &RecordingStats {
        &self.stats
    }

    pub fn try_recv_preview(&self) -> Option<PreviewImage> {
        let mut latest = None;
        while let Ok(img) = self.preview_rx.try_recv() {
            latest = Some(img);
        }
        latest
    }

    pub fn stop(mut self) -> Result<RecordedRush> {
        self.stop_flag.store(true, Ordering::SeqCst);

        let sys_path = if let Some(rec) = self.sys_recorder.take() {
            rec.stop().ok()
        } else {
            None
        };

        let mic_path = if let Some(rec) = self.mic_recorder.take() {
            rec.stop().ok()
        } else {
            None
        };

        let (cursor_track, duration_sec, width, height) = self
            .video_handle
            .take()
            .ok_or_else(|| anyhow!("Capture thread missing"))?
            .join()
            .map_err(|_| anyhow!("Capture thread panicked"))??;

        cursor_track.save(&self.cursor_path)?;

        Ok(RecordedRush {
            name: self.rush_name,
            video_path: self.video_path,
            system_audio_path: sys_path.or(self.sys_audio_path.filter(|p| p.exists())),
            mic_audio_path: mic_path.or(self.mic_audio_path.filter(|p| p.exists())),
            cursor_track_path: self.cursor_path,
            duration_sec,
            width,
            height,
            fps: self.fps as f32,
        })
    }
}

fn spawn_ffmpeg_recorder(
    ffmpeg_path: &PathBuf,
    width: u32,
    height: u32,
    fps: u32,
    encoder: &str,
    output_path: &PathBuf,
) -> Result<Child> {
    let mut cmd = Command::new(ffmpeg_path);
    cmd.args([
        "-y",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "bgra",
        "-s",
        &format!("{}x{}", width, height),
        "-r",
        &fps.to_string(),
        "-i",
        "-",
        "-c:v",
        encoder,
    ]);

    if encoder == "libx264" {
        cmd.args(["-preset", "ultrafast", "-crf", "18"]);
    } else if encoder.contains("nvenc") {
        cmd.args(["-preset", "p3", "-cq", "20"]);
    } else {
        cmd.args(["-b:v", "14M"]);
    }

    cmd.args([
        "-pix_fmt",
        "yuv420p",
        "-movflags",
        "+faststart",
        output_path.to_str().ok_or_else(|| anyhow!("Invalid output path"))?,
    ])
    .stdin(Stdio::piped())
    .stdout(Stdio::null())
    .stderr(Stdio::null());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    Ok(cmd.spawn()?)
}

fn downscale_bgra_to_rgba(bgra: &[u8], src_w: u32, src_h: u32, max_w: u32) -> PreviewImage {
    let scale = (max_w as f32 / src_w.max(1) as f32).min(1.0);
    let dst_w = ((src_w as f32 * scale) as u32).max(2);
    let dst_h = ((src_h as f32 * scale) as u32).max(2);
    let mut rgba = vec![0u8; (dst_w * dst_h * 4) as usize];

    for dy in 0..dst_h {
        let sy = ((dy as f32 / dst_h as f32) * src_h as f32) as u32;
        let sy = sy.min(src_h - 1);
        for dx in 0..dst_w {
            let sx = ((dx as f32 / dst_w as f32) * src_w as f32) as u32;
            let sx = sx.min(src_w - 1);
            let si = ((sy * src_w + sx) * 4) as usize;
            let di = ((dy * dst_w + dx) * 4) as usize;
            rgba[di] = bgra[si + 2];
            rgba[di + 1] = bgra[si + 1];
            rgba[di + 2] = bgra[si];
            rgba[di + 3] = 255;
        }
    }

    PreviewImage {
        width: dst_w,
        height: dst_h,
        rgba,
    }
}
