use crossbeam_channel::{unbounded, Receiver, Sender};
use rushcut_core::{evaluate_zoom, CanvasStyle, CursorTrack, ZoomSegment};
use rushcut_render::{compose_frame, resize_rgba_nearest, Mp4VideoStream, RgbaFrame};
use std::collections::HashMap;
use std::path::PathBuf;
use std::thread;
use uuid::Uuid;

/// Longest side of decoded preview frames.
const MAX_SRC_SIDE: u32 = 1280;

pub struct PreviewRequest {
    pub asset_id: Uuid,
    pub video_path: PathBuf,
    pub cursor_path: Option<PathBuf>,
    pub source_time_sec: f64,
    pub timeline_time_sec: f64,
    pub zoom_segments: Vec<ZoomSegment>,
    pub canvas: CanvasStyle,
    /// Output size, in the aspect ratio of the export preset.
    pub size: (u32, u32),
}

enum Msg {
    Render(Box<PreviewRequest>),
    Clear,
}

/// Composited frame, or why it could not be produced.
pub type PreviewResult = Result<RgbaFrame, String>;

/// Asynchronous preview renderer with persistent MP4 stream caching and raw frame caching
/// (instant re-compositing when tweaking zooms or canvas).
pub struct PreviewWorker {
    tx: Sender<Msg>,
    res_rx: Receiver<PreviewResult>,
}

#[derive(Default)]
struct Caches {
    cursors: HashMap<Uuid, CursorTrack>,
    streams: HashMap<Uuid, Mp4VideoStream>,
    last_decoded: Option<(Uuid, i64, RgbaFrame)>,
}

impl PreviewWorker {
    pub fn spawn(ctx: egui::Context) -> Self {
        let (tx, rx) = unbounded::<Msg>();
        let (res_tx, res_rx) = unbounded::<PreviewResult>();

        thread::spawn(move || {
            let mut caches = Caches::default();
            while let Ok(first) = rx.recv() {
                // Jump to the newest request so scrubbing never lags behind.
                let mut latest = None;
                for msg in std::iter::once(first).chain(rx.try_iter()) {
                    match msg {
                        Msg::Render(r) => latest = Some(r),
                        Msg::Clear => {
                            caches = Caches::default();
                            latest = None;
                        }
                    }
                }
                let Some(req) = latest else { continue };
                if res_tx.send(caches.render(&req)).is_err() {
                    break;
                }
                // The UI sleeps when idle; wake it to show the frame.
                ctx.request_repaint();
            }
        });

        Self { tx, res_rx }
    }

    pub fn request(&self, req: PreviewRequest) {
        let _ = self.tx.send(Msg::Render(Box::new(req)));
    }

    /// Drops cached streams, releasing their files.
    pub fn clear(&self) {
        let _ = self.tx.send(Msg::Clear);
    }

    pub fn poll(&self) -> Option<PreviewResult> {
        self.res_rx.try_iter().last()
    }
}

impl Caches {
    fn render(&mut self, req: &PreviewRequest) -> PreviewResult {
        // Quantize source time to 30 fps buckets for cache hits during inspector edits.
        let bucket = (req.source_time_sec * 30.0).round() as i64;
        let cached = matches!(&self.last_decoded,
            Some((id, b, _)) if *id == req.asset_id && *b == bucket);
        if !cached {
            let frame = self.decode(req)?;
            self.last_decoded = Some((req.asset_id, bucket, frame));
        }
        let src = &self.last_decoded.as_ref().expect("decoded above").2;

        let cursor = req.cursor_path.as_ref().and_then(|cp| {
            self.cursors
                .entry(req.asset_id)
                .or_insert_with(|| CursorTrack::load(cp).unwrap_or_default())
                .sample_at(req.source_time_sec)
        });
        let zoom = evaluate_zoom(&req.zoom_segments, req.timeline_time_sec);
        let (w, h) = req.size;
        Ok(compose_frame(src, w, h, zoom, &req.canvas, cursor))
    }

    fn decode(&mut self, req: &PreviewRequest) -> PreviewResult {
        let name = || {
            req.video_path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        };
        if !self.streams.contains_key(&req.asset_id) {
            let stream = Mp4VideoStream::open(&req.video_path)
                .map_err(|e| {
                    if req.video_path.exists() {
                        format!("Can't open {}: {e}", name())
                    } else {
                        format!("{} was moved or deleted", name())
                    }
                })?;
            self.streams.insert(req.asset_id, stream);
        }
        let frame = self
            .streams
            .get_mut(&req.asset_id)
            .and_then(|s| s.frame_at_or_advance(req.source_time_sec))
            .ok_or_else(|| format!("Can't decode {} at this position", name()))?;

        // Keep the source aspect ratio, so non-16:9 windows are not stretched.
        let scale = (MAX_SRC_SIDE as f32 / frame.width.max(frame.height).max(1) as f32).min(1.0);
        let w = ((frame.width as f32 * scale) as u32).max(2);
        let h = ((frame.height as f32 * scale) as u32).max(2);
        Ok(RgbaFrame {
            width: w,
            height: h,
            data: resize_rgba_nearest(&frame.rgba, frame.width, frame.height, w, h),
        })
    }
}
