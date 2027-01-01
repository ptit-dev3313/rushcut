use crate::cursor::CursorTrack;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum ZoomEasing {
    Smooth,
    Snappy,
    Linear,
}

impl ZoomEasing {
    pub fn apply(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            ZoomEasing::Linear => t,
            ZoomEasing::Smooth => {
                // Cubic ease-in-out
                if t < 0.5 {
                    4.0 * t * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
                }
            }
            ZoomEasing::Snappy => {
                // Quintic ease-out / snappy Cap-like curve
                if t < 0.5 {
                    16.0 * t.powi(5)
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(5) / 2.0
                }
            }
        }
    }
}

/// Smallest and largest magnification a zoom can have.
pub const MIN_ZOOM: f32 = 1.1;
pub const MAX_ZOOM: f32 = 4.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ZoomSegment {
    pub id: Uuid,
    pub start_sec: f64,
    pub end_sec: f64,
    pub transition_in_sec: f64,
    pub transition_out_sec: f64,
    /// Zoom magnification factor, e.g. 1.8 = 180% zoom.
    pub scale: f32,
    /// Normalized focal point X [0.0, 1.0].
    pub target_x: f32,
    /// Normalized focal point Y [0.0, 1.0].
    pub target_y: f32,
    pub easing: ZoomEasing,
    pub auto_generated: bool,
}

impl ZoomSegment {
    pub fn new(start_sec: f64, duration_sec: f64, scale: f32, target_x: f32, target_y: f32) -> Self {
        let dur = duration_sec.max(0.4);
        let trans = (dur * 0.22).clamp(0.18, 0.55);
        Self {
            id: Uuid::new_v4(),
            start_sec: start_sec.max(0.0),
            end_sec: start_sec.max(0.0) + dur,
            transition_in_sec: trans,
            transition_out_sec: trans,
            scale: scale.clamp(1.0, MAX_ZOOM),
            target_x: target_x.clamp(0.0, 1.0),
            target_y: target_y.clamp(0.0, 1.0),
            easing: ZoomEasing::Snappy,
            auto_generated: false,
        }
    }

    pub fn duration_sec(&self) -> f64 {
        (self.end_sec - self.start_sec).max(0.0)
    }

    /// Part of the picture shown at full zoom, as `(x, y, size)` in 0..=1 of the picture.
    /// It has the proportions of the picture, so one size covers both directions.
    pub fn area(&self) -> (f32, f32, f32) {
        let size = 1.0 / self.scale.clamp(1.0, MAX_ZOOM);
        let corner = |center: f32| (center - size * 0.5).clamp(0.0, 1.0 - size);
        (corner(self.target_x), corner(self.target_y), size)
    }

    /// Zooms on this part of the picture, moved inside it if needed.
    pub fn set_area(&mut self, x: f32, y: f32, size: f32) {
        self.scale = (1.0 / size.max(1e-3)).clamp(MIN_ZOOM, MAX_ZOOM);
        let size = 1.0 / self.scale;
        self.target_x = x.clamp(0.0, 1.0 - size) + size * 0.5;
        self.target_y = y.clamp(0.0, 1.0 - size) + size * 0.5;
        // Chosen by hand, so Auto zoom must not replace it.
        self.auto_generated = false;
    }

    /// Zooms on the square between `anchor` and `pointer`, which starts at `anchor`.
    pub fn stretch_area(&mut self, anchor: (f32, f32), pointer: (f32, f32)) {
        let (dx, dy) = (pointer.0 - anchor.0, pointer.1 - anchor.1);
        let room = |from: f32, d: f32| if d < 0.0 { from } else { 1.0 - from };
        let size = dx
            .abs()
            .max(dy.abs())
            .min(room(anchor.0, dx))
            .min(room(anchor.1, dy))
            .clamp(1.0 / MAX_ZOOM, 1.0 / MIN_ZOOM);
        let corner = |from: f32, d: f32| if d < 0.0 { from - size } else { from };
        self.set_area(corner(anchor.0, dx), corner(anchor.1, dy), size);
    }

    /// Returns 0.0 (unzoomed) ..= 1.0 (full zoom) weight at `time_sec`.
    pub fn weight_at(&self, time_sec: f64) -> f32 {
        if time_sec <= self.start_sec || time_sec >= self.end_sec {
            return 0.0;
        }
        let dur = self.duration_sec();
        if dur <= 1e-6 {
            return 0.0;
        }

        let t_in = self.transition_in_sec.min(dur * 0.5).max(0.01);
        let t_out = self.transition_out_sec.min(dur * 0.5).max(0.01);

        if time_sec < self.start_sec + t_in {
            let p = ((time_sec - self.start_sec) / t_in) as f32;
            self.easing.apply(p)
        } else if time_sec > self.end_sec - t_out {
            let p = ((self.end_sec - time_sec) / t_out) as f32;
            self.easing.apply(p)
        } else {
            1.0
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ZoomViewport {
    pub scale: f32,
    pub center_x: f32,
    pub center_y: f32,
}

impl Default for ZoomViewport {
    fn default() -> Self {
        Self {
            scale: 1.0,
            center_x: 0.5,
            center_y: 0.5,
        }
    }
}

impl ZoomViewport {
    /// Computes the clamped pixel crop rectangle `(x, y, w, h)` in source coordinates.
    /// Always stays strictly within `[0, src_w] x [0, src_h]`.
    pub fn crop_rect(&self, src_w: u32, src_h: u32) -> (f32, f32, f32, f32) {
        let s = self.scale.clamp(1.0, MAX_ZOOM);
        let crop_w = (src_w as f32) / s;
        let crop_h = (src_h as f32) / s;

        let desired_x = self.center_x * (src_w as f32) - crop_w * 0.5;
        let desired_y = self.center_y * (src_h as f32) - crop_h * 0.5;

        let x = desired_x.clamp(0.0, (src_w as f32 - crop_w).max(0.0));
        let y = desired_y.clamp(0.0, (src_h as f32 - crop_h).max(0.0));
        (x, y, crop_w, crop_h)
    }
}

/// Evaluates all zoom segments at `time_sec`, smoothly blending if segments overlap.
pub fn evaluate_zoom(segments: &[ZoomSegment], time_sec: f64) -> ZoomViewport {
    let mut best_weight = 0.0f32;
    let mut active: Option<&ZoomSegment> = None;

    for seg in segments {
        let w = seg.weight_at(time_sec);
        if w > best_weight {
            best_weight = w;
            active = Some(seg);
        }
    }

    match active {
        Some(seg) if best_weight > 0.0001 => {
            let scale = 1.0 + (seg.scale - 1.0) * best_weight;
            let center_x = 0.5 + (seg.target_x - 0.5) * best_weight;
            let center_y = 0.5 + (seg.target_y - 0.5) * best_weight;
            ZoomViewport {
                scale,
                center_x,
                center_y,
            }
        }
        _ => ZoomViewport::default(),
    }
}

/// Cap-style Auto-Zoom generator: analyzes recorded mouse clicks and creates
/// smooth zoom-in segments clustered around user interactions.
pub fn generate_auto_zooms(
    track: &CursorTrack,
    timeline_offset_sec: f64,
    clip_source_in_sec: f64,
    clip_duration_sec: f64,
    default_scale: f32,
) -> Vec<ZoomSegment> {
    let clip_source_end = clip_source_in_sec + clip_duration_sec;
    let clicks: Vec<_> = track
        .clicks()
        .into_iter()
        .filter(|c| c.time_sec >= clip_source_in_sec && c.time_sec <= clip_source_end)
        .collect();

    if clicks.is_empty() {
        return Vec::new();
    }

    // Group clicks occurring within 2.2 seconds of each other into one smooth zoom segment
    const CLUSTER_GAP_SEC: f64 = 2.2;
    const LEAD_IN_SEC: f64 = 0.35;
    const HOLD_AFTER_SEC: f64 = 1.45;

    let mut segments = Vec::new();
    let mut cluster_start = clicks[0].time_sec;
    let mut cluster_end = clicks[0].time_sec;
    let mut sum_x = clicks[0].x;
    let mut sum_y = clicks[0].y;
    let mut count = 1.0f32;

    for click in clicks.iter().skip(1) {
        if click.time_sec - cluster_end <= CLUSTER_GAP_SEC {
            cluster_end = click.time_sec;
            sum_x += click.x;
            sum_y += click.y;
            count += 1.0;
        } else {
            let start = (timeline_offset_sec + (cluster_start - clip_source_in_sec) - LEAD_IN_SEC)
                .max(timeline_offset_sec);
            let end = (timeline_offset_sec + (cluster_end - clip_source_in_sec) + HOLD_AFTER_SEC)
                .min(timeline_offset_sec + clip_duration_sec);
            if end - start >= 0.8 {
                let mut seg = ZoomSegment::new(
                    start,
                    end - start,
                    default_scale,
                    sum_x / count,
                    sum_y / count,
                );
                seg.auto_generated = true;
                segments.push(seg);
            }
            cluster_start = click.time_sec;
            cluster_end = click.time_sec;
            sum_x = click.x;
            sum_y = click.y;
            count = 1.0;
        }
    }

    // Flush final cluster
    let start = (timeline_offset_sec + (cluster_start - clip_source_in_sec) - LEAD_IN_SEC)
        .max(timeline_offset_sec);
    let end = (timeline_offset_sec + (cluster_end - clip_source_in_sec) + HOLD_AFTER_SEC)
        .min(timeline_offset_sec + clip_duration_sec);
    if end - start >= 0.8 {
        let mut seg = ZoomSegment::new(
            start,
            end - start,
            default_scale,
            sum_x / count,
            sum_y / count,
        );
        seg.auto_generated = true;
        segments.push(seg);
    }

    segments
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cursor::CursorSample;

    #[test]
    fn zoom_viewport_clamps_within_bounds() {
        let vp = ZoomViewport {
            scale: 2.0,
            center_x: 0.02,
            center_y: 0.99,
        };
        let (x, y, w, h) = vp.crop_rect(1920, 1080);
        assert!(x >= 0.0 && y >= 0.0);
        assert!(x + w <= 1920.01 && y + h <= 1080.01);
        assert!((w - 960.0).abs() < 0.01);
        assert!((h - 540.0).abs() < 0.01);
    }

    #[test]
    fn a_zoom_shows_exactly_the_chosen_area() {
        let mut z = ZoomSegment::new(0.0, 2.0, 2.0, 0.5, 0.5);
        let check = |z: &ZoomSegment, x: f32, y: f32, size: f32| {
            let shown = evaluate_zoom(std::slice::from_ref(z), 1.0).crop_rect(1000, 1000);
            let area = z.area();
            for (got, want) in [
                (area.0, x),
                (area.1, y),
                (area.2, size),
                (shown.0 / 1000.0, x),
                (shown.1 / 1000.0, y),
                (shown.2 / 1000.0, size),
            ] {
                assert!((got - want).abs() < 1e-4, "{got} is not {want}");
            }
        };
        z.set_area(0.1, 0.3, 0.4);
        check(&z, 0.1, 0.3, 0.4);
        z.set_area(0.9, -1.0, 0.5);
        check(&z, 0.5, 0.0, 0.5);
        z.stretch_area((0.2, 0.2), (0.5, 0.7));
        check(&z, 0.2, 0.2, 0.5);
        // Towards the top left, stopped by the border, then by the largest zoom.
        z.stretch_area((0.4, 0.8), (-0.3, 0.0));
        check(&z, 0.0, 0.4, 0.4);
        z.stretch_area((0.95, 0.95), (1.0, 1.0));
        check(&z, 0.75, 0.75, 0.25);
    }

    #[test]
    fn auto_zoom_clusters_clicks() {
        let track = CursorTrack {
            samples: vec![
                CursorSample { time_sec: 1.0, x: 0.2, y: 0.3, left_down: true, right_down: false, clicked: true },
                CursorSample { time_sec: 2.0, x: 0.24, y: 0.34, left_down: true, right_down: false, clicked: true },
                CursorSample { time_sec: 8.0, x: 0.8, y: 0.7, left_down: true, right_down: false, clicked: true },
            ],
        };
        let segs = generate_auto_zooms(&track, 0.0, 0.0, 12.0, 2.0);
        assert_eq!(segs.len(), 2);
        assert!((segs[0].target_x - 0.22).abs() < 0.01);
        assert!((segs[1].target_x - 0.8).abs() < 0.01);
    }
}
