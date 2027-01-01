//! A keyboard shortcut that works while any program has the focus.

use anyhow::{anyhow, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HotkeyCombo {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    /// Windows virtual-key code.
    pub vk: u32,
}

/// Registered until dropped.
pub struct GlobalHotkey {
    #[cfg(windows)]
    thread_id: u32,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl GlobalHotkey {
    /// Calls `on_press` from a background thread. Fails if another program has the shortcut.
    #[cfg(windows)]
    pub fn register(combo: HotkeyCombo, on_press: impl Fn() + Send + 'static) -> Result<Self> {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::System::Threading::GetCurrentThreadId;
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
        };
        use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, WM_HOTKEY};

        let mut modifiers = MOD_NOREPEAT;
        for (on, flag) in [
            (combo.ctrl, MOD_CONTROL),
            (combo.shift, MOD_SHIFT),
            (combo.alt, MOD_ALT),
        ] {
            if on {
                modifiers |= flag;
            }
        }
        let (tx, rx) = crossbeam_channel::bounded(1);
        // Windows sends the presses to the thread that registered the shortcut.
        let thread = std::thread::spawn(move || unsafe {
            let registered = RegisterHotKey(HWND::default(), 1, modifiers, combo.vk);
            let ok = registered.is_ok();
            let _ = tx.send(registered.map(|()| GetCurrentThreadId()));
            if !ok {
                return;
            }
            let mut msg = MSG::default();
            // 0 is WM_QUIT, -1 an error.
            while GetMessageW(&mut msg, HWND::default(), 0, 0).0 > 0 {
                if msg.message == WM_HOTKEY {
                    on_press();
                }
            }
            let _ = UnregisterHotKey(HWND::default(), 1);
        });
        let thread_id = rx
            .recv()?
            .map_err(|_| anyhow!("already used by another program"))?;
        Ok(Self {
            thread_id,
            thread: Some(thread),
        })
    }

    #[cfg(not(windows))]
    pub fn register(_: HotkeyCombo, _: impl Fn() + Send + 'static) -> Result<Self> {
        Err(anyhow!("only available on Windows"))
    }
}

impl Drop for GlobalHotkey {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            use windows::Win32::Foundation::{LPARAM, WPARAM};
            use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};
            // Without the message the thread would never end, so don't wait for it then.
            if PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)).is_err() {
                return;
            }
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn a_shortcut_is_exclusive_until_dropped() {
        // Ctrl+Shift+Alt+F23: not on real keyboards.
        let combo = HotkeyCombo {
            ctrl: true,
            shift: true,
            alt: true,
            vk: 0x86,
        };
        let first = GlobalHotkey::register(combo, || {}).unwrap();
        assert!(GlobalHotkey::register(combo, || {}).is_err());
        drop(first);
        assert!(GlobalHotkey::register(combo, || {}).is_ok());
    }
}
