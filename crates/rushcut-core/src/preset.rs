use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum HardwareEncoder {
    Auto,
    SoftwareX264,
    Nvenc,
    Amf,
    QuickSync,
}

impl HardwareEncoder {
    pub fn label(self) -> &'static str {
        match self {
            HardwareEncoder::Auto => "Auto (GPU if available)",
            HardwareEncoder::SoftwareX264 => "CPU (libx264 High Quality)",
            HardwareEncoder::Nvenc => "NVIDIA NVENC (h264_nvenc)",
            HardwareEncoder::Amf => "AMD AMF (h264_amf)",
            HardwareEncoder::QuickSync => "Intel QuickSync (h264_qsv)",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum ExportPreset {
    YouTube1080p60,
    YouTube1440p60,
    YouTube4K60,
    YouTubeShorts1080x1920,
    FastDraft720p30,
}

impl Default for ExportPreset {
    fn default() -> Self {
        Self::YouTube1080p60
    }
}

impl ExportPreset {
    pub fn all() -> &'static [ExportPreset] {
        &[
            ExportPreset::YouTube1080p60,
            ExportPreset::YouTube1440p60,
            ExportPreset::YouTube4K60,
            ExportPreset::YouTubeShorts1080x1920,
            ExportPreset::FastDraft720p30,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            ExportPreset::YouTube1080p60 => "YouTube 1080p 60fps (12 Mbps)",
            ExportPreset::YouTube1440p60 => "YouTube 1440p 60fps (24 Mbps)",
            ExportPreset::YouTube4K60 => "YouTube 4K UHD 60fps (45 Mbps)",
            ExportPreset::YouTubeShorts1080x1920 => "YouTube Shorts 1080x1920 60fps",
            ExportPreset::FastDraft720p30 => "Fast Preview Draft 720p 30fps",
        }
    }

    pub fn resolution(self) -> (u32, u32) {
        match self {
            ExportPreset::YouTube1080p60 => (1920, 1080),
            ExportPreset::YouTube1440p60 => (2560, 1440),
            ExportPreset::YouTube4K60 => (3840, 2160),
            ExportPreset::YouTubeShorts1080x1920 => (1080, 1920),
            ExportPreset::FastDraft720p30 => (1280, 720),
        }
    }

    pub fn fps(self) -> u32 {
        match self {
            ExportPreset::FastDraft720p30 => 30,
            _ => 60,
        }
    }

    pub fn video_bitrate_kbps(self) -> u32 {
        match self {
            ExportPreset::YouTube1080p60 => 12_000,
            ExportPreset::YouTube1440p60 => 24_000,
            ExportPreset::YouTube4K60 => 45_000,
            ExportPreset::YouTubeShorts1080x1920 => 12_000,
            ExportPreset::FastDraft720p30 => 5_000,
        }
    }

    pub fn audio_bitrate_kbps(self) -> u32 {
        match self {
            ExportPreset::FastDraft720p30 => 192,
            _ => 320,
        }
    }
}
