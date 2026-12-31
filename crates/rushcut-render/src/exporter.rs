use crate::audio_mix::{mix_timeline_to_pcm, write_pcm_to_wav};
use crate::compositor::{compose_frame, RgbaFrame};
use crate::ffmpeg::{hide_window, FfmpegToolchain};
use anyhow::{anyhow, Result};
use crossbeam_channel::Sender;
use rushcut_core::{evaluate_zoom, CursorTrack, Project};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct ExportJob {
    pub project: Project,
    pub output_path: PathBuf,
}

#[derive(Debug, Clone)]
pub struct ExportProgress {
    pub stage: String,
    pub progress: f32,
    pub current_frame: u64,
    pub total_frames: u64,
    pub done: bool,
    pub error: Option<String>,
    pub output_path: Option<PathBuf>,
}

/// Renders the full edited timeline (cuts, Cap-style smooth zooms, rounded canvas,
/// cursor highlights, multi-track mixed audio + voiceover) into a YouTube-ready MP4.
pub fn export_project(
    job: ExportJob,
    ffmpeg: &FfmpegToolchain,
    progress_tx: Sender<ExportProgress>,
    cancel_flag: Arc<AtomicBool>,
) -> Result<PathBuf> {
    let project = &job.project;
    let total_dur = project.timeline.total_duration_sec();
    if total_dur <= 0.05 {
        return Err(anyhow!("Timeline is empty — add a rush before exporting."));
    }

    let (out_w, out_h) = project.export_preset.resolution();
    let fps = project.export_preset.fps();
    let total_frames = (total_dur * fps as f64).ceil() as u64;
    let encoder = ffmpeg.select_encoder(project.hardware_encoder);

    let _ = progress_tx.send(ExportProgress {
        stage: "Mixing audio tracks (System + Mic + Voiceover)...".into(),
        progress: 0.02,
        current_frame: 0,
        total_frames,
        done: false,
        error: None,
        output_path: None,
    });

    // 1. Mix multi-track audio to a temp WAV file
    let pcm = mix_timeline_to_pcm(project, Some(ffmpeg))?;
    let temp_wav = job.output_path.with_extension("rushcut_mix.wav");
    let has_audio = !pcm.is_empty();
    if has_audio {
        write_pcm_to_wav(&pcm, &temp_wav)?;
    }

    // 2. Load any cursor telemetry tracks referenced by assets
    let mut cursor_tracks: HashMap<Uuid, CursorTrack> = HashMap::new();
    for asset in &project.assets {
        if let Some(ref cp) = asset.cursor_track_path {
            if let Ok(track) = CursorTrack::load(cp) {
                cursor_tracks.insert(asset.id, track);
            }
        }
    }

    // 3. Spawn YouTube-optimized FFmpeg encoder process
    let mut enc_cmd = Command::new(&ffmpeg.ffmpeg);
    enc_cmd.args([
        "-y",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "-s",
        &format!("{}x{}", out_w, out_h),
        "-r",
        &fps.to_string(),
        "-i",
        "-",
    ]);

    if has_audio {
        enc_cmd.args(["-i", temp_wav.to_str().unwrap_or_default()]);
    }

    enc_cmd.args([
        "-c:v",
        &encoder,
        "-b:v",
        &format!("{}k", project.export_preset.video_bitrate_kbps()),
        "-pix_fmt",
        "yuv420p",
    ]);

    if encoder == "libx264" {
        enc_cmd.args(["-preset", "medium", "-profile:v", "high"]);
    }

    if has_audio {
        enc_cmd.args([
            "-c:a",
            "aac",
            "-b:a",
            &format!("{}k", project.export_preset.audio_bitrate_kbps()),
            "-ar",
            "48000",
            "-shortest",
        ]);
    }

    enc_cmd
        .args([
            "-movflags",
            "+faststart",
            job.output_path
                .to_str()
                .ok_or_else(|| anyhow!("Invalid export path"))?,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    hide_window(&mut enc_cmd);

    let mut enc_child = enc_cmd.spawn()?;
    let mut enc_stdin = enc_child
        .stdin
        .take()
        .ok_or_else(|| anyhow!("Failed to open encoder stdin"))?;

    // 4. Render timeline frame-by-frame with sequential clip decoder
    let black_src = RgbaFrame::solid(out_w, out_h, [10, 12, 16, 255]);
    let mut active_decoder: Option<ClipStreamDecoder> = None;

    for frame_idx in 0..total_frames {
        if cancel_flag.load(Ordering::Relaxed) {
            drop(enc_stdin);
            let _ = enc_child.kill();
            let _ = std::fs::remove_file(&temp_wav);
            return Err(anyhow!("Export cancelled by user"));
        }

        let t = frame_idx as f64 / fps as f64;
        let zoom = evaluate_zoom(&project.timeline.zoom_segments, t);

        let (src_frame, cursor_state) = if let Some((clip, src_t)) = project.timeline.video_at(t) {
            let needs_new = active_decoder
                .as_ref()
                .map(|d| d.clip_id != clip.id)
                .unwrap_or(true);

            if needs_new {
                active_decoder = None;
                if let Some(asset) = project.asset(clip.asset_id) {
                    let dec_w = asset.width.max(2);
                    let dec_h = asset.height.max(2);
                    active_decoder = ClipStreamDecoder::spawn(
                        ffmpeg,
                        clip.id,
                        &asset.path,
                        clip.source_in_sec,
                        clip.duration_sec * clip.speed as f64,
                        dec_w,
                        dec_h,
                        (fps as f32 * clip.speed).max(1.0),
                    )
                    .ok();
                }
            }

            let frame = active_decoder
                .as_mut()
                .and_then(|d| d.next_frame())
                .unwrap_or_else(|| black_src.clone());

            let cursor = cursor_tracks
                .get(&clip.asset_id)
                .and_then(|ct| ct.sample_at(src_t));

            (frame, cursor)
        } else {
            active_decoder = None;
            (black_src.clone(), None)
        };

        let composed = compose_frame(&src_frame, out_w, out_h, zoom, &project.canvas, cursor_state);
        enc_stdin.write_all(&composed.data)?;

        if frame_idx % 8 == 0 || frame_idx + 1 == total_frames {
            let pct = 0.05 + 0.92 * (frame_idx as f32 / total_frames.max(1) as f32);
            let _ = progress_tx.send(ExportProgress {
                stage: format!("Rendering frame {}/{} ({})", frame_idx + 1, total_frames, encoder),
                progress: pct,
                current_frame: frame_idx + 1,
                total_frames,
                done: false,
                error: None,
                output_path: None,
            });
        }
    }

    drop(active_decoder);
    drop(enc_stdin);

    let status = enc_child.wait()?;
    let _ = std::fs::remove_file(&temp_wav);

    if !status.success() {
        return Err(anyhow!("FFmpeg export failed with status {}", status));
    }

    let _ = progress_tx.send(ExportProgress {
        stage: "Export complete! Ready for YouTube.".into(),
        progress: 1.0,
        current_frame: total_frames,
        total_frames,
        done: true,
        error: None,
        output_path: Some(job.output_path.clone()),
    });

    Ok(job.output_path)
}

struct ClipStreamDecoder {
    clip_id: Uuid,
    width: u32,
    height: u32,
    child: std::process::Child,
    stdout: std::process::ChildStdout,
    last_frame: Option<RgbaFrame>,
}

impl ClipStreamDecoder {
    #[allow(clippy::too_many_arguments)]
    fn spawn(
        ffmpeg: &FfmpegToolchain,
        clip_id: Uuid,
        path: &PathBuf,
        source_in_sec: f64,
        source_dur_sec: f64,
        width: u32,
        height: u32,
        fps: f32,
    ) -> Result<Self> {
        let mut cmd = Command::new(&ffmpeg.ffmpeg);
        cmd.args([
            "-ss",
            &format!("{:.3}", source_in_sec.max(0.0)),
            "-t",
            &format!("{:.3}", source_dur_sec.max(0.1)),
            "-i",
            path.to_str().ok_or_else(|| anyhow!("Invalid path"))?,
            "-vf",
            &format!("fps={:.3},scale={}:{}", fps, width, height),
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-v",
            "error",
            "pipe:1",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
        hide_window(&mut cmd);

        let mut child = cmd.spawn()?;
        let stdout = child.stdout.take().ok_or_else(|| anyhow!("No decoder stdout"))?;
        Ok(Self {
            clip_id,
            width,
            height,
            child,
            stdout,
            last_frame: None,
        })
    }

    fn next_frame(&mut self) -> Option<RgbaFrame> {
        let len = (self.width * self.height * 4) as usize;
        let mut data = vec![0u8; len];
        match self.stdout.read_exact(&mut data) {
            Ok(()) => {
                let frame = RgbaFrame {
                    width: self.width,
                    height: self.height,
                    data,
                };
                self.last_frame = Some(frame.clone());
                Some(frame)
            }
            Err(_) => self.last_frame.clone(),
        }
    }
}

impl Drop for ClipStreamDecoder {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
