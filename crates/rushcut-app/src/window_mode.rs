//! Fits the native window to what is on screen: full size to edit, a narrow panel to set up a
//! recording, and a small floating bar while recording.

use crate::app::{RushCutApp, StudioTab};
use egui::{vec2, Context, Pos2, Rect, Vec2, ViewportCommand, WindowLevel};
use rushcut_capture::MonitorInfo;
use std::time::Duration;

pub const FULL_SIZE: Vec2 = vec2(1440.0, 900.0);
pub const FULL_MIN: Vec2 = vec2(1080.0, 700.0);
pub const PANEL_SIZE: Vec2 = vec2(400.0, 720.0);
const PANEL_MIN: Vec2 = vec2(380.0, 480.0);
pub const BAR_SIZE: Vec2 = vec2(420.0, 56.0);
/// Space between the bar and the bottom of the screen; clears the taskbar.
const BAR_MARGIN: f32 = 72.0;
/// Lets the window finish shrinking before the first frame is captured.
pub const SETTLE_TIME: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WindowMode {
    #[default]
    Full,
    Panel,
    Bar,
}

#[derive(Debug, Clone, Copy)]
struct Placement {
    pos: Pos2,
    size: Vec2,
    maximized: bool,
}

#[derive(Default)]
pub struct WindowState {
    pub mode: WindowMode,
    started: bool,
    full: Option<Placement>,
    panel: Option<Placement>,
}

impl RushCutApp {
    pub fn wanted_window_mode(&self) -> WindowMode {
        if self.active_session.is_some() || self.recording_requested.is_some() {
            WindowMode::Bar
        } else if self.is_open() && self.tab == StudioTab::Record {
            WindowMode::Panel
        } else {
            WindowMode::Full
        }
    }

    /// Resizes the window when the mode changed. Call at the end of a frame.
    pub fn sync_window(&mut self, ctx: &Context) {
        if !self.window.started {
            self.window.started = true;
            // The saved size is the small one if the app was killed in a small mode.
            let size = ctx.input(|i| i.viewport().inner_rect).map(|r| r.size());
            if size.is_some_and(|s| !fits_full(s)) {
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(FULL_SIZE));
            }
        }
        self.remember_placement(ctx);
        let mode = self.wanted_window_mode();
        if mode != self.window.mode {
            self.set_window_mode(ctx, mode);
        }
    }

    /// Closes for good. The full-size placement is restored first, out of sight, because
    /// eframe saves the placement on exit for the next start.
    pub fn close_window(&mut self, ctx: &Context) {
        if self.window.mode != WindowMode::Full {
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            self.set_window_mode(ctx, WindowMode::Full);
        }
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    /// Done every frame: once minimized, a window no longer has a placement to save.
    fn remember_placement(&mut self, ctx: &Context) {
        let Some(current) = current_placement(ctx) else {
            return;
        };
        match self.window.mode {
            WindowMode::Full => {
                let keep_size = !current.maximized && fits_full(current.size);
                let size = if keep_size { current.size } else { FULL_SIZE };
                self.window.full = Some(Placement { size, ..current });
            }
            WindowMode::Panel => self.window.panel = Some(current),
            WindowMode::Bar => {}
        }
    }

    fn set_window_mode(&mut self, ctx: &Context, mode: WindowMode) {
        self.window.mode = mode;

        let bar = mode == WindowMode::Bar;
        let (min, size, pos, maximized) = match mode {
            WindowMode::Full => {
                let p = self.window.full;
                (
                    FULL_MIN,
                    p.map_or(FULL_SIZE, |p| p.size),
                    p.map(|p| p.pos),
                    p.is_some_and(|p| p.maximized),
                )
            }
            WindowMode::Panel => match self.window.panel {
                Some(p) => (PANEL_MIN, p.size, Some(p.pos), p.maximized),
                // First time: where the large window was, centered on it.
                None => {
                    let pos = self.window.full.map(|f| {
                        f.pos + vec2((f.size.x - PANEL_SIZE.x) * 0.5, 0.0)
                    });
                    (PANEL_MIN, PANEL_SIZE, pos, false)
                }
            },
            WindowMode::Bar => {
                let monitor = self.selected_monitor();
                let pos = monitor.map(|m| bar_position(m, ctx.pixels_per_point()));
                (BAR_SIZE, BAR_SIZE, pos, false)
            }
        };

        let send = |cmd| ctx.send_viewport_cmd(cmd);
        // First, so that the bar never shows up in the recording.
        send(ViewportCommand::ContentProtected(bar));
        if bar {
            // The shortcut also starts a recording while the window is minimized.
            send(ViewportCommand::Minimized(false));
        }
        send(ViewportCommand::Maximized(false));
        send(ViewportCommand::Decorations(!bar));
        send(ViewportCommand::Resizable(!bar));
        send(ViewportCommand::MinInnerSize(min));
        send(ViewportCommand::InnerSize(size));
        if let Some(pos) = pos {
            send(ViewportCommand::OuterPosition(pos));
        }
        if maximized {
            send(ViewportCommand::Maximized(true));
        }
        send(ViewportCommand::WindowLevel(if bar {
            WindowLevel::AlwaysOnTop
        } else {
            WindowLevel::Normal
        }));
        ctx.request_repaint();
    }

    /// The screen being recorded, or the one that shows the recorded window.
    fn selected_monitor(&self) -> Option<&MonitorInfo> {
        let (x, y, w, h) = self.selected_target.as_ref()?.bounds();
        let (cx, cy) = (x + w as i32 / 2, y + h as i32 / 2);
        self.monitors
            .iter()
            .find(|m| {
                (m.x..m.x + m.width as i32).contains(&cx)
                    && (m.y..m.y + m.height as i32).contains(&cy)
            })
            .or_else(|| self.monitors.first())
    }
}

fn fits_full(size: Vec2) -> bool {
    // Rounding to pixels can lose a fraction of a point.
    size.x > FULL_MIN.x - 2.0 && size.y > FULL_MIN.y - 2.0
}

fn current_placement(ctx: &Context) -> Option<Placement> {
    ctx.input(|i| {
        let v = i.viewport();
        let inner: Rect = v.inner_rect?;
        Some(Placement {
            pos: v.outer_rect?.min,
            size: inner.size(),
            maximized: v.maximized.unwrap_or(false),
        })
    })
}

/// Bottom center of the screen, in points.
fn bar_position(m: &MonitorInfo, pixels_per_point: f32) -> Pos2 {
    let min = Pos2::new(m.x as f32, m.y as f32) / pixels_per_point;
    let size = vec2(m.width as f32, m.height as f32) / pixels_per_point;
    min + vec2(
        (size.x - BAR_SIZE.x) * 0.5,
        size.y - BAR_SIZE.y - BAR_MARGIN,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_sits_at_the_bottom_of_the_recorded_screen() {
        let m = MonitorInfo {
            id: 1,
            name: String::new(),
            x: -1920,
            y: 0,
            width: 1920,
            height: 1080,
            is_primary: false,
        };
        assert_eq!(bar_position(&m, 1.0), Pos2::new(-1170.0, 952.0));
        // At 150 % the same screen is 1280 x 720 points.
        assert_eq!(bar_position(&m, 1.5), Pos2::new(-850.0, 592.0));
    }
}
