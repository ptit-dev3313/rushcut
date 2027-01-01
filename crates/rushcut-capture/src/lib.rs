pub mod audio;
pub mod hotkey;
pub mod screen;
pub mod session;
pub mod targets;

pub use audio::{
    audio_host, list_input_devices, list_loopback_devices, AudioDeviceInfo, AudioLevelMeter,
    AudioRecorder,
};
pub use hotkey::{GlobalHotkey, HotkeyCombo};
pub use screen::{CapturedFrame, ScreenCapturer};
pub use session::{CaptureConfig, CaptureSession, RecordedRush, RecordingStats};
pub use targets::{enumerate_monitors, enumerate_windows, CaptureTarget, MonitorInfo, WindowInfo};
