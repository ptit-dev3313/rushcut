use rayon::prelude::*;
use rushcut_core::{BackgroundStyle, CanvasStyle, CursorState, ZoomViewport};

#[derive(Debug, Clone)]
pub struct RgbaFrame {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl RgbaFrame {
    pub fn solid(width: u32, height: u32, rgba: [u8; 4]) -> Self {
        let mut data = vec![0u8; (width * height * 4) as usize];
        for px in data.chunks_exact_mut(4) {
            px.copy_from_slice(&rgba);
        }
        Self { width, height, data }
    }
}

fn canvas_scale(out_w: u32, out_h: u32) -> f32 {
    (out_w as f32 / 1920.0).min(out_h as f32 / 1080.0).max(0.25)
}

/// Where the video lands inside the canvas, as `(x, y, w, h)` in output pixels.
pub fn video_rect(
    out_w: u32,
    out_h: u32,
    src_w: u32,
    src_h: u32,
    style: &CanvasStyle,
) -> (f32, f32, f32, f32) {
    let pad = (style.padding_px as f32 * canvas_scale(out_w, out_h)).round();
    let avail_w = (out_w as f32 - pad * 2.0).max(16.0);
    let avail_h = (out_h as f32 - pad * 2.0).max(16.0);
    let src_aspect = src_w.max(1) as f32 / src_h.max(1) as f32;
    let (w, h) = if src_aspect > avail_w / avail_h {
        (avail_w, avail_w / src_aspect)
    } else {
        (avail_h * src_aspect, avail_h)
    };
    ((out_w as f32 - w) * 0.5, (out_h as f32 - h) * 0.5, w, h)
}

/// High-speed Rayon-parallelized Cap-style compositor.
/// Renders background, rounded framed video with smooth zoom/pan, drop shadow,
/// and optional cursor spotlight + click ripple!
pub fn compose_frame(
    src: &RgbaFrame,
    out_w: u32,
    out_h: u32,
    zoom: ZoomViewport,
    style: &CanvasStyle,
    cursor: Option<CursorState>,
) -> RgbaFrame {
    let mut out = vec![0u8; (out_w * out_h * 4) as usize];

    let scale_factor = canvas_scale(out_w, out_h);
    let pad = (style.padding_px as f32 * scale_factor).round();
    let radius = (style.corner_radius_px as f32 * scale_factor).max(0.0);
    let (dst_x0, dst_y0, dst_w, dst_h) =
        video_rect(out_w, out_h, src.width, src.height, style);
    let dst_x1 = dst_x0 + dst_w;
    let dst_y1 = dst_y0 + dst_h;

    let (crop_x, crop_y, crop_w, crop_h) = zoom.crop_rect(src.width, src.height);

    // Compute cursor position in output pixel coordinates (if visible inside zoomed viewport)
    let cursor_out = cursor.map(|c| {
        let sx = c.x * src.width as f32;
        let sy = c.y * src.height as f32;
        let u = (sx - crop_x) / crop_w.max(1.0);
        let v = (sy - crop_y) / crop_h.max(1.0);
        (
            dst_x0 + u * dst_w,
            dst_y0 + v * dst_h,
            c.left_down,
            c.click_ripple_progress,
        )
    });

    let row_bytes = (out_w * 4) as usize;
    let src_w = src.width as i32;
    let src_h = src.height as i32;
    let src_data = &src.data;

    out.par_chunks_exact_mut(row_bytes)
        .enumerate()
        .for_each(|(y_idx, row)| {
            let py = y_idx as f32 + 0.5;
            let ty = y_idx as f32 / out_h.max(1) as f32;

            for x_idx in 0..out_w as usize {
                let px = x_idx as f32 + 0.5;
                let tx = x_idx as f32 / out_w.max(1) as f32;

                // 1. Background pixel
                let mut bg = sample_background(&style.background, tx, ty);

                // 2. Soft drop shadow beneath the rounded video frame
                if style.shadow_enabled && pad > 2.0 {
                    let sh_dist = rounded_rect_sdf(
                        px,
                        py - 8.0 * scale_factor,
                        dst_x0,
                        dst_y0,
                        dst_x1,
                        dst_y1,
                        radius,
                    );
                    if sh_dist > 0.0 && sh_dist < 34.0 * scale_factor {
                        let a = (1.0 - sh_dist / (34.0 * scale_factor)).powi(2) * 0.42;
                        bg[0] = (bg[0] as f32 * (1.0 - a)) as u8;
                        bg[1] = (bg[1] as f32 * (1.0 - a)) as u8;
                        bg[2] = (bg[2] as f32 * (1.0 - a)) as u8;
                    }
                }

                // 3. Video frame inside rounded rect with anti-aliased edge
                let dist = rounded_rect_sdf(px, py, dst_x0, dst_y0, dst_x1, dst_y1, radius);
                let mut color = bg;

                if dist < 1.0 {
                    let u = ((px - dst_x0) / dst_w).clamp(0.0, 1.0);
                    let v = ((py - dst_y0) / dst_h).clamp(0.0, 1.0);
                    let sx = crop_x + u * (crop_w - 1.0).max(0.0);
                    let sy = crop_y + v * (crop_h - 1.0).max(0.0);

                    let video_rgb = sample_bilinear(src_data, src_w, src_h, sx, sy);
                    let coverage = (0.5 - dist).clamp(0.0, 1.0);
                    color = lerp_rgb(bg, video_rgb, coverage);

                    // 4. Cap-style cursor spotlight & click ripple
                    if let Some((cx, cy, _down, ripple)) = cursor_out {
                        let dx = px - cx;
                        let dy = py - cy;
                        let d = (dx * dx + dy * dy).sqrt();

                        if style.cursor_highlight {
                            let ring_r = 22.0 * scale_factor;
                            if d < ring_r {
                                let alpha = (1.0 - d / ring_r) * 0.24;
                                color = lerp_rgb(color, [255, 224, 102], alpha);
                            }
                        }

                        if style.click_ripples {
                            if let Some(rp) = ripple {
                                let r_outer = (10.0 + rp * 48.0) * scale_factor;
                                let thickness = 4.5 * scale_factor;
                                if (d - r_outer).abs() < thickness {
                                    let ring_alpha = (1.0 - rp)
                                        * (1.0 - (d - r_outer).abs() / thickness)
                                        * 0.85;
                                    color = lerp_rgb(color, [96, 200, 255], ring_alpha);
                                }
                            }
                        }
                    }
                }

                let idx = x_idx * 4;
                row[idx] = color[0];
                row[idx + 1] = color[1];
                row[idx + 2] = color[2];
                row[idx + 3] = 255;
            }
        });

    RgbaFrame {
        width: out_w,
        height: out_h,
        data: out,
    }
}

#[inline]
fn sample_background(bg: &BackgroundStyle, tx: f32, ty: f32) -> [u8; 3] {
    match *bg {
        BackgroundStyle::None => [12, 14, 18],
        BackgroundStyle::Solid(c) => c,
        BackgroundStyle::Gradient {
            top_left,
            bottom_right,
        } => {
            let t = ((tx + ty) * 0.5).clamp(0.0, 1.0);
            lerp_rgb(top_left, bottom_right, t)
        }
    }
}

#[inline]
fn lerp_rgb(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let inv = 1.0 - t;
    [
        (a[0] as f32 * inv + b[0] as f32 * t) as u8,
        (a[1] as f32 * inv + b[1] as f32 * t) as u8,
        (a[2] as f32 * inv + b[2] as f32 * t) as u8,
    ]
}

#[inline]
fn rounded_rect_sdf(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> f32 {
    let cx = (x0 + x1) * 0.5;
    let cy = (y0 + y1) * 0.5;
    let hx = ((x1 - x0) * 0.5 - r).max(0.0);
    let hy = ((y1 - y0) * 0.5 - r).max(0.0);
    let dx = (px - cx).abs() - hx;
    let dy = (py - cy).abs() - hy;
    let outside = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
    let inside = dx.max(dy).min(0.0);
    outside + inside - r
}

#[inline]
fn sample_bilinear(data: &[u8], w: i32, h: i32, x: f32, y: f32) -> [u8; 3] {
    let x0 = (x.floor() as i32).clamp(0, w - 1);
    let y0 = (y.floor() as i32).clamp(0, h - 1);
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;

    let i00 = ((y0 * w + x0) * 4) as usize;
    let i10 = ((y0 * w + x1) * 4) as usize;
    let i01 = ((y1 * w + x0) * 4) as usize;
    let i11 = ((y1 * w + x1) * 4) as usize;

    let w00 = (1.0 - fx) * (1.0 - fy);
    let w10 = fx * (1.0 - fy);
    let w01 = (1.0 - fx) * fy;
    let w11 = fx * fy;

    let r = data[i00] as f32 * w00
        + data[i10] as f32 * w10
        + data[i01] as f32 * w01
        + data[i11] as f32 * w11;
    let g = data[i00 + 1] as f32 * w00
        + data[i10 + 1] as f32 * w10
        + data[i01 + 1] as f32 * w01
        + data[i11 + 1] as f32 * w11;
    let b = data[i00 + 2] as f32 * w00
        + data[i10 + 2] as f32 * w10
        + data[i01 + 2] as f32 * w01
        + data[i11 + 2] as f32 * w11;

    [r as u8, g as u8, b as u8]
}
