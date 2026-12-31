use anyhow::{anyhow, Result};
use rushcut_core::HardwareEncoder;
use serde::Deserialize;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug, Clone)]
pub struct FfmpegToolchain {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
    pub available_encoders: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct MediaProbeInfo {
    pub duration_sec: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f32,
    pub has_audio: bool,
    pub has_video: bool,
}

impl FfmpegToolchain {
    /// Auto-discovers ffmpeg & ffprobe from PATH, local ./bin, or common Windows install dirs.
    pub fn discover() -> Option<Self> {
        let ffmpeg = find_binary("ffmpeg")?;
        let ffprobe = find_binary("ffprobe").unwrap_or_else(|| {
            ffmpeg
                .parent()
                .map(|p| p.join("ffprobe.exe"))
                .unwrap_or_else(|| PathBuf::from("ffprobe"))
        });

        let available_encoders = detect_encoders(&ffmpeg);

        Some(Self {
            ffmpeg,
            ffprobe,
            available_encoders,
        })
    }

    pub fn select_encoder(&self, pref: HardwareEncoder) -> String {
        let has = |name: &str| self.available_encoders.iter().any(|e| e == name);
        match pref {
            HardwareEncoder::SoftwareX264 => "libx264".to_string(),
            HardwareEncoder::Nvenc if has("h264_nvenc") => "h264_nvenc".to_string(),
            HardwareEncoder::Amf if has("h264_amf") => "h264_amf".to_string(),
            HardwareEncoder::QuickSync if has("h264_qsv") => "h264_qsv".to_string(),
            HardwareEncoder::Auto => {
                if has("h264_nvenc") {
                    "h264_nvenc".to_string()
                } else if has("h264_amf") {
                    "h264_amf".to_string()
                } else if has("h264_qsv") {
                    "h264_qsv".to_string()
                } else {
                    "libx264".to_string()
                }
            }
            _ => "libx264".to_string(),
        }
    }

    pub fn probe(&self, path: &Path) -> Result<MediaProbeInfo> {
        let mut cmd = Command::new(&self.ffprobe);
        cmd.args([
            "-v",
            "quiet",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
            path.to_str().ok_or_else(|| anyhow!("Invalid media path"))?,
        ]);
        hide_window(&mut cmd);

        let output = cmd.output()?;
        if !output.status.success() {
            return Err(anyhow!("ffprobe failed on {:?}", path));
        }

        #[derive(Deserialize)]
        struct ProbeOut {
            streams: Option<Vec<ProbeStream>>,
            format: Option<ProbeFormat>,
        }
        #[derive(Deserialize)]
        struct ProbeStream {
            codec_type: Option<String>,
            width: Option<u32>,
            height: Option<u32>,
            r_frame_rate: Option<String>,
            duration: Option<String>,
        }
        #[derive(Deserialize)]
        struct ProbeFormat {
            duration: Option<String>,
        }

        let parsed: ProbeOut = serde_json::from_slice(&output.stdout)?;
        let mut duration = parsed
            .format
            .and_then(|f| f.duration)
            .and_then(|d| d.parse::<f64>().ok())
            .unwrap_or(0.0);

        let mut width = 0;
        let mut height = 0;
        let mut fps = 30.0f32;
        let mut has_video = false;
        let mut has_audio = false;

        if let Some(streams) = parsed.streams {
            for s in streams {
                match s.codec_type.as_deref() {
                    Some("video") => {
                        has_video = true;
                        width = s.width.unwrap_or(width);
                        height = s.height.unwrap_or(height);
                        if let Some(fr) = s.r_frame_rate {
                            fps = parse_fraction(&fr).unwrap_or(fps);
                        }
                        if duration <= 0.0 {
                            if let Some(d) = s.duration.and_then(|v| v.parse::<f64>().ok()) {
                                duration = d;
                            }
                        }
                    }
                    Some("audio") => {
                        has_audio = true;
                    }
                    _ => {}
                }
            }
        }

        Ok(MediaProbeInfo {
            duration_sec: duration.max(0.1),
            width,
            height,
            fps,
            has_audio,
            has_video,
        })
    }

    /// Extracts a single RGBA frame at `time_sec` scaled to `(target_w, target_h)`.
    pub fn decode_frame_rgba(
        &self,
        path: &Path,
        time_sec: f64,
        target_w: u32,
        target_h: u32,
    ) -> Result<Vec<u8>> {
        let mut cmd = Command::new(&self.ffmpeg);
        cmd.args([
            "-ss",
            &format!("{:.3}", time_sec.max(0.0)),
            "-i",
            path.to_str().ok_or_else(|| anyhow!("Invalid path"))?,
            "-frames:v",
            "1",
            "-vf",
            &format!("scale={}:{}", target_w, target_h),
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-v",
            "error",
            "pipe:1",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
        hide_window(&mut cmd);

        let mut child = cmd.spawn()?;
        let expected = (target_w * target_h * 4) as usize;
        let mut buf = vec![0u8; expected];
        let mut stdout = child.stdout.take().ok_or_else(|| anyhow!("No stdout"))?;
        stdout.read_exact(&mut buf)?;
        let _ = child.wait();
        Ok(buf)
    }

    /// Decodes any audio/video file's audio track to interleaved stereo f32 at `sample_rate`.
    pub fn decode_audio_stereo_f32(&self, path: &Path, sample_rate: u32) -> Result<Vec<f32>> {
        let mut cmd = Command::new(&self.ffmpeg);
        cmd.args([
            "-i",
            path.to_str().ok_or_else(|| anyhow!("Invalid path"))?,
            "-vn",
            "-ac",
            "2",
            "-ar",
            &sample_rate.to_string(),
            "-f",
            "f32le",
            "-v",
            "error",
            "pipe:1",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
        hide_window(&mut cmd);

        let output = cmd.output()?;
        if !output.status.success() {
            return Ok(Vec::new());
        }
        let samples = output
            .stdout
            .chunks_exact(4)
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        Ok(samples)
    }
}

fn find_binary(name: &str) -> Option<PathBuf> {
    let exe = if cfg!(windows) {
        format!("{}.exe", name)
    } else {
        name.to_string()
    };

    // 1. Check PATH
    let mut cmd = Command::new(&exe);
    cmd.arg("-version").stdout(Stdio::null()).stderr(Stdio::null());
    hide_window(&mut cmd);
    if cmd.status().map(|s| s.success()).unwrap_or(false) {
        return Some(PathBuf::from(exe));
    }

    // 2. Check common local/Windows locations
    let mut candidates = vec![
        PathBuf::from("bin").join(&exe),
        PathBuf::from(r"C:\ffmpeg\bin").join(&exe),
        PathBuf::from(r"C:\Program Files\ffmpeg\bin").join(&exe),
    ];

    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        candidates.push(
            PathBuf::from(&local_app)
                .join(r"Microsoft\WinGet\Links")
                .join(&exe),
        );
    }

    for path in candidates {
        if path.exists() {
            return Some(path);
        }
    }

    None
}

fn detect_encoders(ffmpeg: &Path) -> Vec<String> {
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-hide_banner", "-encoders"]);
    hide_window(&mut cmd);

    let Ok(out) = cmd.output() else {
        return vec!["libx264".into()];
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let mut found = Vec::new();
    for candidate in ["h264_nvenc", "h264_amf", "h264_qsv", "libx264"] {
        if text.contains(candidate) {
            found.push(candidate.to_string());
        }
    }
    if found.is_empty() {
        found.push("libx264".into());
    }
    found
}

fn parse_fraction(s: &str) -> Option<f32> {
    if let Some((a, b)) = s.split_once('/') {
        let num: f32 = a.parse().ok()?;
        let den: f32 = b.parse().ok()?;
        if den > 0.0 {
            return Some(num / den);
        }
    }
    s.parse().ok()
}

pub(crate) fn hide_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}
