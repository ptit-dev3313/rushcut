use crate::targets::CaptureTarget;
use anyhow::{anyhow, Result};
use rushcut_core::CursorSample;

#[derive(Debug, Clone)]
pub struct CapturedFrame {
    pub width: u32,
    pub height: u32,
    /// BGRA8888 tightly packed pixel data (4 bytes per pixel).
    pub bgra: Vec<u8>,
}

/// High-performance zero-reallocation Windows screen & app-window capturer.
pub struct ScreenCapturer {
    target: CaptureTarget,
    width: u32,
    height: u32,
    prev_left_down: bool,
    buffer: Vec<u8>,
}

impl ScreenCapturer {
    pub fn new(target: CaptureTarget) -> Result<Self> {
        let (_, _, raw_w, raw_h) = target.bounds();
        // Ensure even dimensions for H.264 yuv420p encoding
        let width = (raw_w & !1).max(2);
        let height = (raw_h & !1).max(2);
        let buffer = vec![0u8; (width * height * 4) as usize];
        Ok(Self {
            target,
            width,
            height,
            prev_left_down: false,
            buffer,
        })
    }

    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Captures the next BGRA frame into an internal reusable buffer and returns a slice.
    #[cfg(windows)]
    pub fn capture_frame(&mut self) -> Result<&[u8]> {
        use windows::Win32::Foundation::{HWND, RECT};
        use windows::Win32::Graphics::Gdi::{
            BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC,
            GetDIBits, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
            DIB_RGB_COLORS, SRCCOPY,
        };
        use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
        use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;

        let w = self.width as i32;
        let h = self.height as i32;

        unsafe {
            let screen_dc = GetDC(HWND::default());
            if screen_dc.is_invalid() {
                return Err(anyhow!("Failed to acquire screen HDC"));
            }

            let mem_dc = CreateCompatibleDC(screen_dc);
            let hbm = CreateCompatibleBitmap(screen_dc, w, h);
            let old_obj = SelectObject(mem_dc, hbm);

            match &self.target {
                CaptureTarget::Monitor(m) => {
                    let _ = BitBlt(mem_dc, 0, 0, w, h, screen_dc, m.x, m.y, SRCCOPY);
                }
                CaptureTarget::Window(win) => {
                    let hwnd = HWND(win.hwnd as *mut core::ffi::c_void);
                    // PW_RENDERFULLCONTENT (0x2) captures DirectComposition/GPU-accelerated windows!
                    let ok = PrintWindow(hwnd, mem_dc, PRINT_WINDOW_FLAGS(2)).as_bool();
                    if !ok {
                        let mut rect = RECT::default();
                        if GetWindowRect(hwnd, &mut rect).is_ok() {
                            let _ = BitBlt(
                                mem_dc, 0, 0, w, h, screen_dc, rect.left, rect.top, SRCCOPY,
                            );
                        }
                    }
                }
            }

            let mut bmi = BITMAPINFO::default();
            bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bmi.bmiHeader.biWidth = w;
            // Negative height requests top-down DIB so no vertical flip is needed!
            bmi.bmiHeader.biHeight = -h;
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            bmi.bmiHeader.biCompression = BI_RGB.0;

            let lines = GetDIBits(
                mem_dc,
                hbm,
                0,
                self.height,
                Some(self.buffer.as_mut_ptr() as *mut core::ffi::c_void),
                &mut bmi,
                DIB_RGB_COLORS,
            );

            SelectObject(mem_dc, old_obj);
            let _ = DeleteObject(hbm);
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(HWND::default(), screen_dc);

            if lines == 0 {
                return Err(anyhow!("GetDIBits failed to copy frame"));
            }
        }

        // Force alpha channel to 255 for clean compositing
        for chunk in self.buffer.chunks_exact_mut(4) {
            chunk[3] = 255;
        }

        Ok(&self.buffer)
    }

    #[cfg(not(windows))]
    pub fn capture_frame(&mut self) -> Result<&[u8]> {
        Err(anyhow!("Screen capture is only supported on Windows"))
    }

    /// Samples current cursor position normalized to capture bounds and detects mouse clicks.
    #[cfg(windows)]
    pub fn sample_cursor(&mut self, time_sec: f64) -> CursorSample {
        use windows::Win32::Foundation::{HWND, POINT, RECT};
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON,
        };
        use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetWindowRect};

        let mut pt = POINT::default();
        let (ox, oy, bw, bh) = match &self.target {
            CaptureTarget::Monitor(m) => (m.x, m.y, m.width.max(1) as f32, m.height.max(1) as f32),
            CaptureTarget::Window(w) => {
                let mut rect = RECT::default();
                let hwnd = HWND(w.hwnd as *mut core::ffi::c_void);
                if unsafe { GetWindowRect(hwnd, &mut rect).is_ok() } {
                    (
                        rect.left,
                        rect.top,
                        (rect.right - rect.left).max(1) as f32,
                        (rect.bottom - rect.top).max(1) as f32,
                    )
                } else {
                    (w.x, w.y, w.width.max(1) as f32, w.height.max(1) as f32)
                }
            }
        };

        unsafe {
            let _ = GetCursorPos(&mut pt);
        }

        let left_down = unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 };
        let right_down = unsafe { (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0 };
        let clicked = left_down && !self.prev_left_down;
        self.prev_left_down = left_down;

        let nx = ((pt.x - ox) as f32 / bw).clamp(0.0, 1.0);
        let ny = ((pt.y - oy) as f32 / bh).clamp(0.0, 1.0);

        CursorSample {
            time_sec,
            x: nx,
            y: ny,
            left_down,
            right_down,
            clicked,
        }
    }

    #[cfg(not(windows))]
    pub fn sample_cursor(&mut self, time_sec: f64) -> CursorSample {
        CursorSample {
            time_sec,
            x: 0.5,
            y: 0.5,
            left_down: false,
            right_down: false,
            clicked: false,
        }
    }
}
