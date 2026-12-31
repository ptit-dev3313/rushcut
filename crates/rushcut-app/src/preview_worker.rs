use crossbeam_channel::{bounded, Receiver, Sender};
use rushcut_core::{evaluate_zoom, CanvasStyle, CursorTrack, ZoomSegment};
use rushcut_render::{compose_frame, resize_rgba_nearest, Mp4VideoStream, RgbaFrame};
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

/// High-FPS asynchronous preview renderer with persistent MP4 stream caching
/// and raw frame caching (instant re-compositing when tweaking zooms or canvas!).
pub struct PreviewWorker {
    req_tx: Sender<PreviewRequest>,
    res_rx: Receiver<PreviewResult>,
}

impl PreviewWorker {
    pub fn spawn() -> Self {
        let (req_tx, req_rx) = bounded::<PreviewRequest>(2);
        let (res_tx, res_rx) = bounded::<PreviewResult>(2);

        thread::spawn(move || {
            let mut cursor_cache: HashMap<Uuid, CursorTrack> = HashMap::new();
            let mut stream_cache: HashMap<Uuid, Mp4VideoStream> = HashMap::new();
            let mut last_decoded: Option<(Uuid, i64, RgbaFrame)> = None;

            const PREVIEW_W: u32 = 854;
            const PREVIEW_H: u32 = 480;

            while let Ok(mut req) = req_rx.recv() {
                // Always jump to the newest request so scrubbing never lags behind!
                while let Ok(newer) = req_rx.try_recv() {
                    req = newer;
                }

                // Quantize source time to ~30fps buckets for instant cache hits during inspector edits
                let bucket = (req.source_time_sec * 30.0).round() as i64;
                let src = match &last_decoded {
                    Some((aid, b, frame)) if *aid == req.asset_id && *b == bucket => frame.clone(),
                    _ => {
                        if !stream_cache.contains_key(&req.asset_id) {
                            if let Ok(s) = Mp4VideoStream::open(&req.video_path) {
                                stream_cache.insert(req.asset_id, s);
                            }
                        }
                        let Some(stream) = stream_cache.get_mut(&req.asset_id) else {
                            continue;
                        };
                        let Some(decoded) = stream.frame_at_or_advance(req.source_time_sec) else {
                            continue;
                        };
                        let resized = resize_rgba_nearest(
                            &decoded.rgba,
                            decoded.width,
                            decoded.height,
                            PREVIEW_W,
                            PREVIEW_H,
                        );
                        let frame = RgbaFrame {
                            width: PREVIEW_W,
                            height: PREVIEW_H,
                            data: resized,
                        };
                        last_decoded = Some((req.asset_id, bucket, frame.clone()));
                        frame
                    }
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
