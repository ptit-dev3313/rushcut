//! Records the primary screen for 4 s without audio, reports the achieved rate, and deletes
//! the result: `cargo run --release -p rushcut-capture --example bench`
use rushcut_capture::{enumerate_monitors, CaptureConfig, CaptureSession, CaptureTarget};
use std::time::Duration;

fn main() -> anyhow::Result<()> {
    let dir = std::env::temp_dir().join(format!("rushcut-bench-{}", std::process::id()));
    let session = CaptureSession::start(CaptureConfig {
        target: CaptureTarget::Monitor(enumerate_monitors().remove(0)),
        fps: 60,
        record_system_audio: false,
        system_audio_device: None,
        record_mic: false,
        mic_device: None,
        output_dir: dir.clone(),
    })?;
    std::thread::sleep(Duration::from_secs(4));
    let rush = session.stop()?;
    let info = rushcut_codec::probe_media(&rush.video_path)?;
    println!(
        "{}x{}: {:.1} fps, recorded {:.2}s, video lasts {:.2}s",
        rush.width, rush.height, info.fps, rush.duration_sec, info.duration_sec
    );
    std::fs::remove_dir_all(dir)?;
    Ok(())
}
