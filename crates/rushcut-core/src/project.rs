use crate::canvas::CanvasStyle;
use crate::preset::{ExportPreset, HardwareEncoder};
use crate::timeline::Timeline;
use anyhow::Result;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum AssetKind {
    VideoRush,
    SystemAudio,
    MicrophoneAudio,
    VoiceoverAudio,
    MusicAudio,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaAsset {
    pub id: Uuid,
    pub name: String,
    pub kind: AssetKind,
    pub path: PathBuf,
    pub duration_sec: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f32,
    pub cursor_track_path: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub id: Uuid,
    pub name: String,
    pub created_at: DateTime<Utc>,
    pub assets: Vec<MediaAsset>,
    pub timeline: Timeline,
    pub canvas: CanvasStyle,
    pub export_preset: ExportPreset,
    pub hardware_encoder: HardwareEncoder,
}

impl Default for Project {
    fn default() -> Self {
        Self::new("Untitled RushCut Project")
    }
}

impl Project {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            created_at: Utc::now(),
            assets: Vec::new(),
            timeline: Timeline::default(),
            canvas: CanvasStyle::default(),
            export_preset: ExportPreset::YouTube1080p60,
            hardware_encoder: HardwareEncoder::Auto,
        }
    }

    pub fn asset(&self, id: Uuid) -> Option<&MediaAsset> {
        self.assets.iter().find(|a| a.id == id)
    }

    pub fn add_asset(&mut self, asset: MediaAsset) -> Uuid {
        let id = asset.id;
        self.assets.push(asset);
        id
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)?;
        std::fs::write(path, json)?;
        Ok(())
    }

    pub fn load(path: &Path) -> Result<Self> {
        let json = std::fs::read_to_string(path)?;
        Ok(serde_json::from_str(&json)?)
    }
}
