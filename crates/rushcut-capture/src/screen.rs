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
    #[cfg(windows)]
    surface: Option<Surface>,
}

impl ScreenCapturer {
    pub fn new(target: CaptureTarget) -> Result<Self> {
        let (_, _, raw_w, raw_h) = target.bounds();
        // Ensure even dimensions for H.264 yuv420p encoding
        let width = (raw_w & !1).max(2);
        let height = (raw_h & !1).max(2);
        Ok(Self {
            target,
            width,
            height,
            prev_left_down: false,
            #[cfg(windows)]
            surface: None,
        })
    }

    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Captures the next BGRA frame into `out`, which must hold `width * height * 4` bytes.
    #[cfg(windows)]
    pub fn capture_frame(&mut self, out: &mut [u8]) -> Result<()> {
        use windows::Win32::Foundation::{HWND, RECT};
        use windows::Win32::Graphics::Gdi::{BitBlt, GdiFlush, SRCCOPY};
        use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
        use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;

        let (w, h) = (self.width as i32, self.height as i32);
        if self.surface.is_none() {
            self.surface = Some(Surface::new(w, h)?);
        }
        let surface = self.surface.as_ref().expect("created above");

        unsafe {
            let blit = |x: i32, y: i32| {
                BitBlt(surface.mem_dc, 0, 0, w, h, surface.screen_dc, x, y, SRCCOPY)
            };
            match &self.target {
                CaptureTarget::Monitor(m) => blit(m.x, m.y)?,
                CaptureTarget::Window(win) => {
                    let hwnd = HWND(win.hwnd as *mut core::ffi::c_void);
                    // PW_RENDERFULLCONTENT (0x2) captures GPU-accelerated windows.
                    if !PrintWindow(hwnd, surface.mem_dc, PRINT_WINDOW_FLAGS(2)).as_bool() {
                        let mut rect = RECT::default();
                        GetWindowRect(hwnd, &mut rect)?;
                        blit(rect.left, rect.top)?;
                    }
                }
            }
            // GDI batches calls; finish them before reading the pixels.
            let _ = GdiFlush();
            out.copy_from_slice(surface.pixels());
        }

        // GDI leaves alpha undefined.
        for px in out.chunks_exact_mut(4) {
            px[3] = 255;
        }
        Ok(())
    }

    #[cfg(not(windows))]
    pub fn capture_frame(&mut self, _out: &mut [u8]) -> Result<()> {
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

/// Bitmap the screen is copied into, kept for the whole recording. Its memory is directly
/// readable, which saves a second copy through `GetDIBits`.
#[cfg(windows)]
struct Surface {
    screen_dc: windows::Win32::Graphics::Gdi::HDC,
    mem_dc: windows::Win32::Graphics::Gdi::HDC,
    bitmap: windows::Win32::Graphics::Gdi::HBITMAP,
    previous: windows::Win32::Graphics::Gdi::HGDIOBJ,
    bits: *const u8,
    len: usize,
}

#[cfg(windows)]
impl Surface {
    fn new(w: i32, h: i32) -> Result<Self> {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::Graphics::Gdi::{
            CreateCompatibleDC, CreateDIBSection, DeleteDC, GetDC, ReleaseDC, SelectObject,
            BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
        };
        unsafe {
            let screen_dc = GetDC(HWND::default());
            if screen_dc.is_invalid() {
                return Err(anyhow!("Could not access the screen"));
            }
            let mem_dc = CreateCompatibleDC(screen_dc);
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down rows
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            match CreateDIBSection(mem_dc, &info, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(bitmap) if !bits.is_null() => Ok(Self {
                    screen_dc,
                    mem_dc,
                    bitmap,
                    previous: SelectObject(mem_dc, bitmap),
                    bits: bits as *const u8,
                    len: w as usize * h as usize * 4,
                }),
                _ => {
                    let _ = DeleteDC(mem_dc);
                    ReleaseDC(HWND::default(), screen_dc);
                    Err(anyhow!("Could not create the capture bitmap"))
                }
            }
        }
    }

    fn pixels(&self) -> &[u8] {
        // SAFETY: the DIB section owns `len` bytes at `bits` until `bitmap` is deleted in
        // `drop`, and GDI only writes to it during capture calls on this same thread.
        unsafe { std::slice::from_raw_parts(self.bits, self.len) }
    }
}

#[cfg(windows)]
impl Drop for Surface {
    fn drop(&mut self) {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::Graphics::Gdi::{DeleteDC, DeleteObject, ReleaseDC, SelectObject};
        unsafe {
            SelectObject(self.mem_dc, self.previous);
            let _ = DeleteObject(self.bitmap);
            let _ = DeleteDC(self.mem_dc);
            ReleaseDC(HWND::default(), self.screen_dc);
        }
    }
}
