use crate::audio_mix::{mix_timeline_to_pcm, MASTER_SAMPLE_RATE};
use crate::compositor::{compose_frame, RgbaFrame};
use anyhow::{anyhow, Result};
use crossbeam_channel::{bounded, Sender};
use rushcut_codec::{Mp4EncoderConfig, Mp4VideoStream, Mp4VideoWriter};
use rushcut_core::{evaluate_zoom, CursorTrack, Project};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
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

/// Export pipeline:
/// Decodes rushes (`mp4` + `openh264`), composites Cap-style smooth zooms & canvas (`rayon`),
/// mixes multi-track audio (`hound` + `symphonia`), encodes H.264 + AAC-LC (`openh264` + `fdk-aac`),
/// and writes an MP4 that can start playing before it is fully downloaded (`mp4`).
///
/// Renders to a `.part` file first, so a cancelled or failed export never leaves a broken
/// video behind or destroys the previous one.
pub fn export_project(
    job: ExportJob,
    progress_tx: Sender<ExportProgress>,
    cancel_flag: Arc<AtomicBool>,
) -> Result<PathBuf> {
    let mut part = job.output_path.clone().into_os_string();
    part.push(".part");
    let part = PathBuf::from(part);

    let result = render_to(&job, &part, &progress_tx, &cancel_flag)
        .and_then(|()| Ok(std::fs::rename(&part, &job.output_path)?));
    if let Err(e) = result {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }

    let _ = progress_tx.send(ExportProgress {
        stage: "Export complete".into(),
        progress: 1.0,
        current_frame: 0,
        total_frames: 0,
        done: true,
        error: None,
        output_path: Some(job.output_path.clone()),
    });
    Ok(job.output_path)
}

/// Rendered frames waiting for the encoder. A 4K one takes 33 MB.
const FRAMES_AHEAD: usize = 2;

fn total_frames(project: &Project) -> u64 {
    (project.timeline.total_duration_sec() * project.export_preset.fps() as f64).ceil() as u64
}

fn render_to(
    job: &ExportJob,
    part: &Path,
    progress_tx: &Sender<ExportProgress>,
    cancel_flag: &AtomicBool,
) -> Result<()> {
    let project = &job.project;
    let total_dur = project.timeline.total_duration_sec();
    if total_dur <= 0.05 {
        return Err(anyhow!("Timeline is empty — add a rush before exporting."));
    }

    let (out_w, out_h) = project.export_preset.resolution();
    let fps = project.export_preset.fps();
    let total_frames = total_frames(project);

    let _ = progress_tx.send(ExportProgress {
        stage: "Mixing audio...".into(),
        progress: 0.02,
        current_frame: 0,
        total_frames,
        done: false,
        error: None,
        output_path: None,
    });

    // 1. Mix multi-track audio to stereo 48kHz f32 PCM
    let pcm = mix_timeline_to_pcm(project)?;

    // 2. Load any cursor telemetry tracks referenced by assets
    let mut cursor_tracks: HashMap<Uuid, CursorTrack> = HashMap::new();
    for asset in &project.assets {
        if let Some(ref cp) = asset.cursor_track_path {
            if let Ok(track) = CursorTrack::load(cp) {
                cursor_tracks.insert(asset.id, track);
            }
        }
    }

    // 3. Create the MP4 writer (H.264 + AAC-LC + Fast-Start)
    let mut writer = Mp4VideoWriter::create(
        part,
        Mp4EncoderConfig {
            width: out_w,
            height: out_h,
            fps,
            video_bitrate_bps: project.export_preset.video_bitrate_kbps() * 1000,
            title: Some(project.name.clone()),
            expected_frames: Some(total_frames),
            realtime: false,
        },
    )?;

    writer.set_stereo_audio(
        pcm,
        MASTER_SAMPLE_RATE,
        project.export_preset.audio_bitrate_kbps() * 1000,
    )?;

    // 4. Encode on another thread: each frame is drawn while the previous ones are encoded.
    let (frames_tx, frames_rx) = bounded::<Vec<u8>>(FRAMES_AHEAD);
    thread::scope(|scope| {
        let encoder = scope.spawn(move || -> Result<Mp4VideoWriter> {
            for frame in frames_rx {
                writer.write_rgba_frame(&frame)?;
            }
            Ok(writer)
        });
        let rendered = render_frames(job, &cursor_tracks, frames_tx, progress_tx, cancel_flag);
        let writer = encoder
            .join()
            .map_err(|_| anyhow!("The video encoder crashed"))??;
        rendered?;
        writer.finish()
    })
}

/// Draws every frame of the timeline and sends it to the encoder.
fn render_frames(
    job: &ExportJob,
    cursor_tracks: &HashMap<Uuid, CursorTrack>,
    frames: Sender<Vec<u8>>,
    progress_tx: &Sender<ExportProgress>,
    cancel_flag: &AtomicBool,
) -> Result<()> {
    let project = &job.project;
    let (out_w, out_h) = project.export_preset.resolution();
    let fps = project.export_preset.fps();
    let total_frames = total_frames(project);

    let black_src = RgbaFrame::solid(out_w, out_h, [10, 12, 16, 255]);
    let mut active_stream: Option<(Uuid, Mp4VideoStream)> = None;

    for frame_idx in 0..total_frames {
        if cancel_flag.load(Ordering::Relaxed) {
            return Err(anyhow!("Export cancelled by user"));
        }

        let t = frame_idx as f64 / fps as f64;
        let zoom = evaluate_zoom(&project.timeline.zoom_segments, t);

        let (src_frame, cursor_state) = if let Some((clip, src_t)) = project.timeline.video_at(t) {
            let needs_new = active_stream
                .as_ref()
                .map(|(cid, _)| *cid != clip.id)
                .unwrap_or(true);

            if needs_new {
                active_stream = None;
                if let Some(asset) = project.asset(clip.asset_id) {
                    if let Ok(mut stream) = Mp4VideoStream::open(&asset.path) {
                        let _ = stream.decode_at(src_t);
                        active_stream = Some((clip.id, stream));
                    }
                }
            }

            let frame = active_stream
                .as_mut()
                .and_then(|(_, s)| s.frame_at_or_advance(src_t))
                .map(|f| RgbaFrame {
                    width: f.width,
                    height: f.height,
                    data: f.rgba,
                })
                .unwrap_or_else(|| black_src.clone());

            let cursor = cursor_tracks
                .get(&clip.asset_id)
                .and_then(|ct| ct.sample_at(src_t));

            (frame, cursor)
        } else {
            active_stream = None;
            (black_src.clone(), None)
        };

        let composed = compose_frame(&src_frame, out_w, out_h, zoom, &project.canvas, cursor_state);
        // Fails only if the encoder stopped with an error, reported by the caller.
        if frames.send(composed.data).is_err() {
            break;
        }

        if frame_idx % 8 == 0 || frame_idx + 1 == total_frames {
            let pct = 0.05 + 0.94 * (frame_idx as f32 / total_frames.max(1) as f32);
            let _ = progress_tx.send(ExportProgress {
                stage: format!(
                    "Rendering frame {} of {}",
                    frame_idx + 1,
                    total_frames
                ),
                progress: pct,
                current_frame: frame_idx + 1,
                total_frames,
                done: false,
                error: None,
                output_path: None,
            });
        }
    }
    Ok(())
}
