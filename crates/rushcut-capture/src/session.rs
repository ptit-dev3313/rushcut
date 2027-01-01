use crate::audio::{AudioLevelMeter, AudioRecorder};
use crate::screen::ScreenCapturer;
use crate::targets::CaptureTarget;
use anyhow::{anyhow, Result};
use chrono::Local;
use crossbeam_channel::bounded;
use rushcut_codec::{Mp4EncoderConfig, Mp4VideoWriter};
use rushcut_core::CursorTrack;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Frames in flight between capture and encoding.
const FRAME_BUFFERS: usize = 4;

#[derive(Debug, Clone)]
pub struct CaptureConfig {
    pub target: CaptureTarget,
    pub fps: u32,
    pub record_system_audio: bool,
    pub system_audio_device: Option<String>,
    pub record_mic: bool,
    pub mic_device: Option<String>,
    pub output_dir: PathBuf,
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

        let target = config.target.clone();
        let (width, height) = ScreenCapturer::new(target.clone())?.dimensions();
        let fps = config.fps.max(1);

        // Pure-Rust H.264 + MP4 writer (zero external FFmpeg!)
        let mut mp4_writer = Mp4VideoWriter::create(
            &video_path,
            Mp4EncoderConfig {
                width,
                height,
                fps,
                video_bitrate_bps: 16_000_000,
                audio_sample_rate: None,
                audio_bitrate_bps: 0,
                title: Some(rush_name.clone()),
                realtime: true,
            },
        )?;

        // Start audio streams right after video writer is ready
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

        let stop_clone = stop_flag.clone();
        let stats_clone = stats.clone();

        // Encoding runs on its own thread, so it doesn't add to the time between captures.
        // Buffers circulate between the two; when encoding falls behind, capture waits for a
        // free buffer and simply produces fewer frames, each with its correct time.
        let (full_tx, full_rx) = bounded::<(Vec<u8>, f64)>(FRAME_BUFFERS);
        let (free_tx, free_rx) = bounded::<Vec<u8>>(FRAME_BUFFERS);
        for _ in 0..FRAME_BUFFERS {
            let _ = free_tx.send(vec![0u8; (width * height * 4) as usize]);
        }
        let encoder = thread::spawn(move || -> Result<()> {
            for (frame, pts) in full_rx {
                mp4_writer.write_bgra_frame_at(&frame, pts)?;
                let _ = free_tx.send(frame);
            }
            mp4_writer.finish()
        });

        let video_handle = thread::spawn(move || -> Result<(CursorTrack, f64, u32, u32)> {
            // Created here because GDI handles belong to one thread.
            let mut capturer = ScreenCapturer::new(target)?;
            let frame_interval = Duration::from_secs_f64(1.0 / fps as f64);
            let start = Instant::now();
            let mut next_tick = start;
            let mut cursor_track = CursorTrack::default();
            let mut frames = 0u64;
            let mut spare = None;

            while !stop_clone.load(Ordering::Relaxed) {
                // Fails only if the encoder stopped with an error, reported by `join` below.
                let Some(mut frame) = spare.take().or_else(|| free_rx.recv().ok()) else {
                    break;
                };

                let now = start.elapsed();
                let elapsed = now.as_secs_f64();
                stats_clone
                    .elapsed_ms
                    .store(now.as_millis() as u64, Ordering::Relaxed);
                cursor_track.samples.push(capturer.sample_cursor(elapsed));

                match capturer.capture_frame(&mut frame) {
                    Ok(()) => {
                        // The first frame starts the video, whatever its capture took.
                        let pts = if frames == 0 { 0.0 } else { elapsed };
                        if full_tx.send((frame, pts)).is_err() {
                            break;
                        }
                        frames += 1;
                        stats_clone.frames_captured.store(frames, Ordering::Relaxed);
                    }
                    Err(e) => {
                        tracing::warn!("Skipped a frame: {e}");
                        spare = Some(frame);
                    }
                }

                next_tick += frame_interval;
                let now = Instant::now();
                if next_tick > now {
                    thread::sleep(next_tick - now);
                } else {
                    next_tick = now;
                }
            }

            let duration_sec = start.elapsed().as_secs_f64();
            drop(full_tx);
            encoder
                .join()
                .map_err(|_| anyhow!("Encoder thread panicked"))??;
            if frames == 0 {
                return Err(anyhow!("No frame could be captured from this source"));
            }
            Ok((cursor_track, duration_sec, width, height))
        });

        Ok(Self {
            stop_flag,
            video_handle: Some(video_handle),
            sys_recorder,
            mic_recorder,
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
