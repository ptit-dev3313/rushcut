use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CursorSample {
    pub time_sec: f64,
    /// Normalized X position in capture bounds [0.0, 1.0].
    pub x: f32,
    /// Normalized Y position in capture bounds [0.0, 1.0].
    pub y: f32,
    pub left_down: bool,
    pub right_down: bool,
    /// True on the frame a mouse click starts.
    pub clicked: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct CursorState {
    pub x: f32,
    pub y: f32,
    pub left_down: bool,
    /// 0.0..=1.0 progress of a recent click ripple animation, if active.
    pub click_ripple_progress: Option<f32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CursorTrack {
    pub samples: Vec<CursorSample>,
}

impl CursorTrack {
    pub fn load(path: &Path) -> Result<Self> {
        let data = std::fs::read_to_string(path)?;
        Ok(serde_json::from_str(&data)?)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let data = serde_json::to_string_pretty(self)?;
        std::fs::write(path, data)?;
        Ok(())
    }

    /// Interpolates smoothed cursor position and click ripple at `time_sec`.
    pub fn sample_at(&self, time_sec: f64) -> Option<CursorState> {
        if self.samples.is_empty() {
            return None;
        }

        let idx = self
            .samples
            .partition_point(|s| s.time_sec <= time_sec)
            .min(self.samples.len());

        let (x, y, left_down) = if idx == 0 {
            let s = &self.samples[0];
            (s.x, s.y, s.left_down)
        } else if idx >= self.samples.len() {
            let s = self.samples.last().unwrap();
            (s.x, s.y, s.left_down)
        } else {
            let a = &self.samples[idx - 1];
            let b = &self.samples[idx];
            let dt = (b.time_sec - a.time_sec).max(1e-6);
            let t = ((time_sec - a.time_sec) / dt).clamp(0.0, 1.0) as f32;
            // Smoothstep for natural Cap-like cursor glide
            let st = t * t * (3.0 - 2.0 * t);
            (
                a.x + (b.x - a.x) * st,
                a.y + (b.y - a.y) * st,
                a.left_down,
            )
        };

        // Check for a recent click within 0.45s for ripple animation
        const RIPPLE_DURATION: f64 = 0.45;
        let mut click_ripple_progress = None;
        let search_start = idx.saturating_sub(40);
        for s in &self.samples[search_start..idx.min(self.samples.len())] {
            if s.clicked {
                let age = time_sec - s.time_sec;
                if (0.0..=RIPPLE_DURATION).contains(&age) {
                    click_ripple_progress = Some((age / RIPPLE_DURATION) as f32);
                }
            }
        }

        Some(CursorState {
            x: x.clamp(0.0, 1.0),
            y: y.clamp(0.0, 1.0),
            left_down,
            click_ripple_progress,
        })
    }

    pub fn clicks(&self) -> Vec<&CursorSample> {
        self.samples.iter().filter(|s| s.clicked).collect()
    }
}
