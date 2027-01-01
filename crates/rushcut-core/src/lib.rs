pub mod canvas;
pub mod cursor;
pub mod preset;
pub mod project;
pub mod timeline;
pub mod zoom;

pub use canvas::{BackgroundStyle, CanvasStyle};
pub use cursor::{CursorSample, CursorState, CursorTrack};
pub use preset::{ExportPreset, HardwareEncoder};
pub use project::{
    next_export, project_dir, safe_file_name, versioned_export, AssetKind, MediaAsset, Project,
    EXPORTS_DIR, MEDIA_DIR, PROJECT_EXT,
};
pub use timeline::{AudioClip, AudioTrackKind, ClipSpan, Timeline, VideoClip};
pub use zoom::{evaluate_zoom, generate_auto_zooms, ZoomEasing, ZoomSegment, ZoomViewport, MAX_ZOOM, MIN_ZOOM};
