use crate::shortcuts::Shortcuts;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const MAX_RECENT: usize = 20;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecentProject {
    pub name: String,
    pub path: PathBuf,
    pub opened_at: DateTime<Utc>,
}

/// User preferences, kept apart from projects.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    /// Where new projects are created unless another folder is chosen.
    pub projects_dir: PathBuf,
    pub recent: Vec<RecentProject>,
    pub autosave: bool,
    /// Download new versions in the background and install them on exit.
    pub auto_update: bool,
    pub capture_fps: u32,
    pub record_system_audio: bool,
    pub record_mic: bool,
    pub shortcuts: Shortcuts,
    #[serde(skip)]
    file: PathBuf,
}

impl Default for AppSettings {
    fn default() -> Self {
        let projects_dir = directories::UserDirs::new()
            .and_then(|d| d.video_dir().map(Path::to_path_buf))
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_default()
            .join("RushCut");
        Self {
            projects_dir,
            recent: Vec::new(),
            autosave: true,
            auto_update: true,
            capture_fps: 60,
            record_system_audio: true,
            record_mic: true,
            shortcuts: Shortcuts::default(),
            file: PathBuf::new(),
        }
    }
}

impl AppSettings {
    /// `RUSHCUT_CONFIG_DIR` overrides the location, e.g. to try things without touching
    /// the real settings.
    pub fn default_file() -> PathBuf {
        if let Some(dir) = std::env::var_os("RUSHCUT_CONFIG_DIR") {
            return PathBuf::from(dir).join("settings.json");
        }
        directories::ProjectDirs::from("com", "RushCut", "RushCut")
            .map(|d| d.config_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from(".rushcut"))
            .join("settings.json")
    }

    pub fn load(file: PathBuf) -> Self {
        let mut settings: Self = match std::fs::read_to_string(&file) {
            Ok(json) => serde_json::from_str(&json).unwrap_or_else(|e| {
                tracing::warn!("Ignoring unreadable settings file: {e}");
                Self::default()
            }),
            Err(_) => Self::default(),
        };
        settings.file = file;
        settings
    }

    pub fn save(&self) {
        let write = || -> anyhow::Result<()> {
            if let Some(dir) = self.file.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::write(&self.file, serde_json::to_string_pretty(self)?)?;
            Ok(())
        };
        if let Err(e) = write() {
            tracing::warn!("Could not save settings: {e}");
        }
    }

    pub fn remember(&mut self, name: &str, path: &Path) {
        self.recent.retain(|r| r.path != path);
        self.recent.insert(
            0,
            RecentProject {
                name: name.into(),
                path: path.into(),
                opened_at: Utc::now(),
            },
        );
        self.recent.truncate(MAX_RECENT);
        self.save();
    }

    pub fn forget(&mut self, path: &Path) {
        self.recent.retain(|r| r.path != path);
        self.save();
    }
}
