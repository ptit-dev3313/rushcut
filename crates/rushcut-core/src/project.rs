use crate::canvas::CanvasStyle;
use crate::preset::{ExportPreset, HardwareEncoder};
use crate::timeline::{AudioClip, ClipSpan, Timeline, VideoClip};
use anyhow::{bail, Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// Extension of RushCut project files (JSON inside).
pub const PROJECT_EXT: &str = "rushcut";
/// Recordings and voiceovers, inside the project folder.
pub const MEDIA_DIR: &str = "Media";
/// Default destination of rendered videos, inside the project folder.
pub const EXPORTS_DIR: &str = "Exports";

/// Version of the project file. Files without one are 0: their clips have no groups.
const FORMAT: u32 = 1;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum AssetKind {
    VideoRush,
    SystemAudio,
    MicrophoneAudio,
    VoiceoverAudio,
    MusicAudio,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    #[serde(default)]
    format: u32,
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
            format: FORMAT,
            id: Uuid::new_v4(),
            name: name.into(),
            created_at: Utc::now(),
            assets: Vec::new(),
            timeline: Timeline::default(),
            canvas: CanvasStyle::default(),
            export_preset: ExportPreset::Hd1080p60,
            hardware_encoder: HardwareEncoder::Auto,
        }
    }

    pub fn asset(&self, id: Uuid) -> Option<&MediaAsset> {
        self.assets.iter().find(|a| a.id == id)
    }

    /// Longest a video clip can be on the timeline before running past its source.
    pub fn max_video_duration(&self, clip: &VideoClip) -> f64 {
        self.asset(clip.asset_id).map_or(f64::MAX, |a| {
            (a.duration_sec - clip.source_in_sec) / clip.speed.max(0.1) as f64
        })
    }

    /// Longest an audio clip can be on the timeline before running past its source.
    pub fn max_audio_duration(&self, clip: &AudioClip) -> f64 {
        self.asset(clip.asset_id)
            .map_or(f64::MAX, |a| a.duration_sec - clip.source_in_sec)
    }

    /// Current place of the given clips, to move or trim them from.
    pub fn clip_spans(&self, ids: &[Uuid]) -> Vec<ClipSpan> {
        let t = &self.timeline;
        let video = t.video_clips.iter().map(|c| ClipSpan {
            id: c.id,
            start: c.timeline_start_sec,
            source_in: c.source_in_sec,
            duration: c.duration_sec,
            speed: c.speed.max(0.1) as f64,
            longest: self.max_video_duration(c),
        });
        let audio = t.audio_clips.iter().map(|c| ClipSpan {
            id: c.id,
            start: c.timeline_start_sec,
            source_in: c.source_in_sec,
            duration: c.duration_sec,
            speed: 1.0,
            longest: self.max_audio_duration(c),
        });
        video.chain(audio).filter(|s| ids.contains(&s.id)).collect()
    }

    /// Groups recorded videos with their own sound, where the two still line up.
    fn group_recordings(&mut self) {
        let mut groups = Vec::new();
        for v in &self.timeline.video_clips {
            let Some(video) = self.asset(v.asset_id) else { continue };
            let mut ids = vec![v.id];
            for a in &self.timeline.audio_clips {
                let recorded_with = self.asset(a.asset_id).is_some_and(|s| {
                    [" (System)", " (Mic)"]
                        .iter()
                        .any(|end| s.name.strip_suffix(end) == Some(video.name.as_str()))
                });
                let close = |x: f64, y: f64| (x - y).abs() < 0.01;
                if recorded_with
                    && close(a.timeline_start_sec, v.timeline_start_sec)
                    && close(a.source_in_sec, v.source_in_sec)
                {
                    ids.push(a.id);
                }
            }
            if ids.len() > 1 {
                groups.push(ids);
            }
        }
        for ids in groups {
            self.timeline.group(&ids);
        }
    }

    pub fn add_asset(&mut self, asset: MediaAsset) -> Uuid {
        let id = asset.id;
        self.assets.push(asset);
        id
    }

    /// Creates `<parent>/<name>/` with `Media` and `Exports` folders and an initial
    /// project file inside. Never touches an existing non-empty folder.
    pub fn create_on_disk(mut self, parent: &Path) -> Result<(Self, PathBuf)> {
        self.name = self.name.trim().to_string();
        let path = Self::planned_path(&self.name, parent)?;
        let dir = project_dir(&path);
        std::fs::create_dir_all(dir.join(MEDIA_DIR))
            .with_context(|| format!("Could not create {}", dir.display()))?;
        std::fs::create_dir_all(dir.join(EXPORTS_DIR))?;
        self.save(&path)?;
        Ok((self, path))
    }

    /// Validates a name and location, returning the project file that would be created.
    pub fn planned_path(name: &str, parent: &Path) -> Result<PathBuf> {
        let folder = safe_file_name(name);
        if folder.is_empty() {
            bail!("Enter a project name");
        }
        if !parent.is_absolute() {
            bail!("Choose a folder to save the project in");
        }
        let dir = parent.join(&folder);
        if dir.is_file() {
            bail!("A file named \"{folder}\" already exists there");
        }
        if std::fs::read_dir(&dir).is_ok_and(|mut d| d.next().is_some()) {
            bail!("A folder named \"{folder}\" already exists there");
        }
        Ok(dir.join(format!("{folder}.{PROJECT_EXT}")))
    }

    /// Saves atomically (temp file + rename), so a crash cannot truncate the project.
    /// Media inside the project folder is stored with relative paths, which keeps the
    /// project working when its folder is moved.
    pub fn save(&self, path: &Path) -> Result<()> {
        let dir = project_dir(path);
        std::fs::create_dir_all(&dir)?;

        let mut on_disk = self.clone();
        for media in on_disk.media_paths_mut() {
            if let Ok(rel) = media.strip_prefix(&dir) {
                *media = PathBuf::from(rel.to_string_lossy().replace('\\', "/"));
            }
        }

        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".tmp");
        let tmp = PathBuf::from(tmp);
        std::fs::write(&tmp, serde_json::to_string_pretty(&on_disk)?)?;
        if let Err(e) = std::fs::rename(&tmp, path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e.into());
        }
        Ok(())
    }

    pub fn load(path: &Path) -> Result<Self> {
        let json = std::fs::read_to_string(path)?;
        let mut project: Self =
            serde_json::from_str(&json).context("This is not a valid RushCut project")?;
        let dir = project_dir(path);
        for media in project.media_paths_mut() {
            if media.is_relative() {
                // Re-collect so separators are native.
                *media = dir.join(media.components().collect::<PathBuf>());
            }
        }
        if project.format < 1 {
            project.group_recordings();
        }
        project.format = FORMAT;
        Ok(project)
    }

    fn media_paths_mut(&mut self) -> impl Iterator<Item = &mut PathBuf> {
        self.assets
            .iter_mut()
            .flat_map(|a| std::iter::once(&mut a.path).chain(a.cursor_track_path.as_mut()))
    }
}

/// Folder holding a project file.
pub fn project_dir(project_file: &Path) -> PathBuf {
    project_file
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default()
}

/// `<name> v1.mp4` in `dir`, or the number after the highest one there.
pub fn next_export(dir: &Path, name: &str) -> PathBuf {
    let taken = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let last = taken
        .filter_map(|file| {
            let file = PathBuf::from(file.file_name());
            let is_mp4 = file.extension()?.eq_ignore_ascii_case("mp4");
            let (base, number) = split_version(file.file_stem()?.to_str()?)?;
            (is_mp4 && base.to_lowercase() == name.to_lowercase()).then_some(number)
        })
        .max()
        .unwrap_or(0);
    dir.join(format!("{name} v{}.mp4", last + 1))
}

/// The file to export to when `path` is asked for: numbered, and never an existing one.
pub fn versioned_export(path: &Path) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let is_mp4 = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp4"));
    let base = match split_version(&stem) {
        Some(_) if is_mp4 && !path.exists() => return path.to_path_buf(),
        Some((base, _)) => base,
        None => &stem,
    };
    next_export(&project_dir(path), base)
}

/// Splits `Demo v12` into `Demo` and 12.
fn split_version(stem: &str) -> Option<(&str, u32)> {
    let (base, number) = stem.rsplit_once(" v")?;
    let digits = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
    // Leaves room to count on.
    let number = number.parse().ok().filter(|n| digits && *n < u32::MAX)?;
    Some((base, number))
}

/// Turns a display name into a valid Windows file name. Empty if nothing usable remains.
pub fn safe_file_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '-',
            c if c.is_control() => '-',
            c => c,
        })
        .take(100)
        .collect();
    let cleaned = cleaned.trim_matches([' ', '.']).to_string();
    let stem = cleaned.split('.').next().unwrap_or("").trim().to_uppercase();
    let numbered = (stem.starts_with("COM") || stem.starts_with("LPT"))
        && stem.len() == 4
        && stem.ends_with(|c: char| c.is_ascii_digit());
    if numbered || matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") {
        format!("_{cleaned}")
    } else {
        cleaned
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(path: PathBuf) -> MediaAsset {
        MediaAsset {
            id: Uuid::new_v4(),
            name: "a".into(),
            kind: AssetKind::VideoRush,
            path,
            duration_sec: 1.0,
            width: 2,
            height: 2,
            fps: 30.0,
            cursor_track_path: None,
        }
    }

    #[test]
    fn project_survives_moving_its_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut project, path) = Project::new("Demo").create_on_disk(tmp.path()).unwrap();
        assert_eq!(path, tmp.path().join("Demo").join("Demo.rushcut"));
        assert!(tmp.path().join("Demo").join(MEDIA_DIR).is_dir());

        let outside = tmp.path().join("outside.mp4");
        let mut inside = asset(project_dir(&path).join(MEDIA_DIR).join("r.mp4"));
        inside.cursor_track_path = Some(project_dir(&path).join(MEDIA_DIR).join("r.json"));
        project.add_asset(inside);
        project.add_asset(asset(outside.clone()));
        project.save(&path).unwrap();
        assert_eq!(Project::load(&path).unwrap(), project);

        let moved = tmp.path().join("Moved");
        std::fs::rename(tmp.path().join("Demo"), &moved).unwrap();
        let loaded = Project::load(&moved.join("Demo.rushcut")).unwrap();
        assert_eq!(loaded.assets[0].path, moved.join(MEDIA_DIR).join("r.mp4"));
        assert_eq!(
            loaded.assets[0].cursor_track_path,
            Some(moved.join(MEDIA_DIR).join("r.json"))
        );
        assert_eq!(loaded.assets[1].path, outside);
    }

    #[test]
    fn create_refuses_existing_folder_and_bad_input() {
        let tmp = tempfile::tempdir().unwrap();
        Project::new("Demo").create_on_disk(tmp.path()).unwrap();
        assert!(Project::new("Demo").create_on_disk(tmp.path()).is_err());
        assert!(Project::new("  ").create_on_disk(tmp.path()).is_err());
        assert!(Project::new("x").create_on_disk(Path::new("relative")).is_err());
    }

    #[test]
    fn exports_are_numbered_and_never_replaced() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let file = |name: &str| dir.join(name);
        let make = |name: &str| std::fs::write(file(name), b"").unwrap();
        assert_eq!(next_export(&dir.join("missing"), "Demo"), dir.join("missing/Demo v1.mp4"));
        // Files without a number, of other projects or of other kinds don't count.
        for name in ["Demo.mp4", "Demo 2 v7.mp4", "Demo v8.txt", "Demo v9.mp4.part", "Demo vX.mp4"] {
            make(name);
        }
        assert_eq!(next_export(dir, "Demo"), file("Demo v1.mp4"));
        make("Demo v1.mp4");
        make("demo V3.mp4");
        make("demo v10.mp4");
        assert_eq!(next_export(dir, "Demo"), file("Demo v11.mp4"));
        // A project can have a number in its own name.
        assert_eq!(next_export(dir, "Demo v1"), file("Demo v1 v1.mp4"));

        assert_eq!(versioned_export(&file("Demo v1.mp4")), file("Demo v11.mp4"), "exists");
        assert_eq!(versioned_export(&file("Demo v20.mp4")), file("Demo v20.mp4"), "free");
        assert_eq!(versioned_export(&file("Demo.mp4")), file("Demo v11.mp4"));
        assert_eq!(versioned_export(&file("Other")), file("Other v1.mp4"));
    }

    #[test]
    fn file_names_are_safe_on_windows() {
        assert_eq!(safe_file_name("a/b: c?"), "a-b- c-");
        assert_eq!(safe_file_name(" trailing. "), "trailing");
        assert_eq!(safe_file_name("con"), "_con");
        assert_eq!(safe_file_name("COM1.x"), "_COM1.x");
        assert_eq!(safe_file_name("Été 2026"), "Été 2026");
        assert_eq!(safe_file_name("..."), "");
    }
}
