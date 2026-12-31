use crossbeam_channel::{bounded, Receiver, Sender};
use rushcut_core::{evaluate_zoom, CanvasStyle, CursorTrack, ZoomSegment};
use rushcut_render::{compose_frame, FfmpegToolchain, RgbaFrame};
use std::collections::HashMap;
use std::path::PathBuf;
use std::thread;
use uuid::Uuid;

pub struct PreviewRequest {
    pub asset_id: Uuid,
    pub video_path: PathBuf,
    pub cursor_path: Option<PathBuf>,
    pub source_time_sec: f64,
    pub timeline_time_sec: f64,
    pub zoom_segments: Vec<ZoomSegment>,
    pub canvas: CanvasStyle,
}

pub struct PreviewResult {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Asynchronous preview frame renderer so timeline scrubbing & playback never block the GUI.
pub struct PreviewWorker {
    req_tx: Sender<PreviewRequest>,
    res_rx: Receiver<PreviewResult>,
}

impl PreviewWorker {
    pub fn spawn(ffmpeg: Option<FfmpegToolchain>) -> Self {
        let (req_tx, req_rx) = bounded::<PreviewRequest>(2);
        let (res_tx, res_rx) = bounded::<PreviewResult>(2);

        thread::spawn(move || {
            let mut cursor_cache: HashMap<Uuid, CursorTrack> = HashMap::new();
            const PREVIEW_W: u32 = 854;
            const PREVIEW_H: u32 = 480;

            while let Ok(mut req) = req_rx.recv() {
                // Drain queue to always render the latest playhead position!
                while let Ok(newer) = req_rx.try_recv() {
                    req = newer;
                }

                let Some(ref ff) = ffmpeg else {
                    continue;
                };

                let Ok(raw_rgba) =
                    ff.decode_frame_rgba(&req.video_path, req.source_time_sec, PREVIEW_W, PREVIEW_H)
                else {
                    continue;
                };

                let src = RgbaFrame {
                    width: PREVIEW_W,
                    height: PREVIEW_H,
                    data: raw_rgba,
                };

                let cursor_state = req.cursor_path.as_ref().and_then(|cp| {
                    let track = cursor_cache
                        .entry(req.asset_id)
                        .or_insert_with(|| CursorTrack::load(cp).unwrap_or_default());
                    track.sample_at(req.source_time_sec)
                });

                let zoom = evaluate_zoom(&req.zoom_segments, req.timeline_time_sec);
                let composed =
                    compose_frame(&src, PREVIEW_W, PREVIEW_H, zoom, &req.canvas, cursor_state);

                let _ = res_tx.try_send(PreviewResult {
                    width: composed.width,
                    height: composed.height,
                    rgba: composed.data,
                });
            }
        });

        Self { req_tx, res_rx }
    }

    pub fn request(&self, req: PreviewRequest) {
        let _ = self.req_tx.try_send(req);
    }

    pub fn poll(&self) -> Option<PreviewResult> {
        let mut latest = None;
        while let Ok(res) = self.res_rx.try_recv() {
            latest = Some(res);
        }
        latest
    }
}
