//! Creating, opening, saving and leaving projects.

use crate::app::{count, RushCutApp, SelectedItem, StudioTab};
use crate::history::History;
use crate::options_ui::OptionsForm;
use crate::theme;
use rushcut_core::{project_dir, safe_file_name, CanvasStyle, Project, EXPORTS_DIR, MEDIA_DIR, PROJECT_EXT};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const AUTOSAVE_DELAY: Duration = Duration::from_millis(1500);
const AUTOSAVE_RETRY: Duration = Duration::from_secs(20);

#[derive(Debug, Clone)]
pub enum ProjectAction {
    Create {
        name: String,
        parent: PathBuf,
        canvas: CanvasStyle,
    },
    Open(PathBuf),
    CloseProject,
    Quit,
    /// Quits, installs the downloaded update and comes back to the same project.
    RestartToUpdate,
}

impl ProjectAction {
    pub fn quits(&self) -> bool {
        matches!(self, Self::Quit | Self::RestartToUpdate)
    }
}

pub struct NewProjectForm {
    pub name: String,
    pub parent: PathBuf,
    pub canvas: CanvasStyle,
    /// Project file that would be created, or why it can't be.
    pub check: Result<PathBuf, String>,
    pub focused: bool,
}

impl NewProjectForm {
    pub fn validate(&mut self) {
        self.check = Project::planned_path(&self.name, &self.parent).map_err(|e| e.to_string());
    }
}

pub enum Dialog {
    NewProject(NewProjectForm),
    /// Leaving a project with unsaved changes.
    Unsaved(ProjectAction),
    /// Quitting while a video is being exported.
    Exporting(ProjectAction),
    Options(OptionsForm),
}

impl RushCutApp {
    pub fn is_open(&self) -> bool {
        self.project_path.is_some()
    }

    pub fn project_folder(&self) -> Option<PathBuf> {
        self.project_path.as_deref().map(project_dir)
    }

    /// Where recordings and voiceovers of the open project go.
    pub fn media_dir(&self) -> Option<PathBuf> {
        self.project_folder().map(|d| d.join(MEDIA_DIR))
    }

    pub fn is_dirty(&self) -> bool {
        self.is_open() && self.saved_project != self.project
    }

    pub fn show_new_project(&mut self) {
        let parent = self.settings.projects_dir.clone();
        let name = (1..)
            .map(|n| if n == 1 { "My project".into() } else { format!("My project {n}") })
            .find(|n: &String| !parent.join(n).exists())
            .unwrap_or_default();
        let mut form = NewProjectForm {
            name,
            parent,
            canvas: CanvasStyle::default(),
            check: Err(String::new()),
            focused: false,
        };
        form.validate();
        self.dialog = Some(Dialog::NewProject(form));
    }

    /// One click from the home screen to a project that is ready to record.
    pub fn quick_recording(&mut self) {
        let stamp = chrono::Local::now().format("%Y-%m-%d %H.%M.%S");
        self.request_action(ProjectAction::Create {
            name: format!("Recording {stamp}"),
            parent: self.settings.projects_dir.clone(),
            canvas: CanvasStyle::default(),
        });
    }

    pub fn open_project_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .set_directory(&self.settings.projects_dir)
            .add_filter("RushCut project", &[PROJECT_EXT, "json"])
            .pick_file()
        {
            self.request_action(ProjectAction::Open(path));
        }
    }

    pub fn restart_to_update(&mut self) {
        if self.updater.other_window_open() {
            self.set_status(
                "Close the other RushCut windows first, then restart to update.",
                theme::ACCENT_AMBER,
            );
        } else {
            self.request_action(ProjectAction::RestartToUpdate);
        }
    }

    /// Runs `action` once it is safe to leave the current project, asking first if needed.
    pub fn request_action(&mut self, action: ProjectAction) {
        if self.voiceover_recorder.is_some() {
            self.toggle_live_voiceover();
        }
        self.recording_requested = None;
        if self.active_session.is_some() {
            self.stop_recording();
        }
        self.stop_playback();

        if action.quits() && self.export_rx.is_some() {
            self.dialog = Some(Dialog::Exporting(action));
            return;
        }
        self.leave_then(action);
    }

    /// Second half of [`Self::request_action`]: deals with unsaved changes.
    pub fn leave_then(&mut self, action: ProjectAction) {
        if self.is_dirty() && !(self.settings.autosave && self.save_project()) {
            self.dialog = Some(Dialog::Unsaved(action));
            return;
        }
        self.perform(action);
    }

    /// Runs `action` immediately, discarding unsaved changes.
    pub fn perform(&mut self, action: ProjectAction) {
        self.dialog = None;
        match action {
            ProjectAction::Create {
                name,
                parent,
                canvas,
            } => {
                let mut project = Project::new(name);
                project.canvas = canvas;
                match project.create_on_disk(&parent) {
                    Ok((project, path)) => {
                        self.enter_project(project, path);
                        self.tab = StudioTab::Record;
                        self.set_status("Project created", theme::ACCENT_EMERALD);
                    }
                    Err(e) => self.set_error(format!("Could not create the project: {e}")),
                }
            }
            ProjectAction::Open(path) => match Project::load(&path) {
                Ok(project) => {
                    self.enter_project(project, path);
                    self.tab = if self.project.timeline.total_duration_sec() > 0.0 {
                        StudioTab::Edit
                    } else {
                        StudioTab::Record
                    };
                    if self.missing_media.is_empty() {
                        self.set_status("Project opened", theme::ACCENT_EMERALD);
                    } else {
                        self.set_error(format!(
                            "{} not found. Locate them in Edit, under Media.",
                            count(self.missing_media.len(), "media file")
                        ));
                    }
                }
                Err(e) => self.set_error(format!("Could not open {}: {e}", path.display())),
            },
            ProjectAction::CloseProject => {
                self.project_path = None;
                self.reset_project_state(Project::default());
                self.status_banner = None;
                self.refresh_recent();
            }
            ProjectAction::Quit => self.allow_close = true,
            ProjectAction::RestartToUpdate => {
                self.updater.restart_with(self.project_path.clone());
                self.allow_close = true;
            }
        }
    }

    fn enter_project(&mut self, project: Project, path: PathBuf) {
        self.reset_project_state(project);
        if self.export_rx.is_none() {
            self.export_progress = None;
            self.last_exported_file = None;
        }
        self.export_output_path = project_dir(&path)
            .join(EXPORTS_DIR)
            .join(format!("{}.mp4", safe_file_name(&self.project.name)));
        self.yt_meta.title = self.project.name.clone();
        self.settings.remember(&self.project.name, &path);
        self.project_path = Some(path);
        self.find_missing_media();
    }

    fn reset_project_state(&mut self, project: Project) {
        self.stop_playback();
        self.history = History::new(&project);
        self.saved_project = project.clone();
        self.project = project;
        self.dirty_since = None;
        self.playhead_sec = 0.0;
        self.selected = SelectedItem::None;
        self.timeline_drag = None;
        self.missing_media.clear();
        self.mix_cache = None;
        self.editor_preview_tex = None;
        self.preview_error = None;
        self.preview_dirty = true;
        self.preview_worker.clear();
        self.waveforms.clear();
    }

    /// Saves to the current file. Returns whether it worked.
    pub fn save_project(&mut self) -> bool {
        let Some(path) = self.project_path.clone() else {
            return false;
        };
        match self.project.save(&path) {
            Ok(()) => {
                self.saved_project = self.project.clone();
                self.dirty_since = None;
                true
            }
            Err(e) => {
                self.set_error(format!("Could not save the project: {e}"));
                false
            }
        }
    }

    pub fn save_as_dialog(&mut self) {
        let Some(path) = self.project_path.clone() else {
            return;
        };
        if let Some(target) = rfd::FileDialog::new()
            .set_directory(project_dir(&path))
            .set_file_name(format!("{}.{PROJECT_EXT}", safe_file_name(&self.project.name)))
            .add_filter("RushCut project", &[PROJECT_EXT])
            .save_file()
        {
            self.save_as(target);
        }
    }

    /// Continues in a new project file. Existing media stays where it is; new recordings go
    /// next to the new file.
    pub fn save_as(&mut self, target: PathBuf) {
        let previous = self.project_path.replace(target.clone());
        if self.save_project() {
            self.settings.remember(&self.project.name, &target);
            self.export_output_path = project_dir(&target)
                .join(EXPORTS_DIR)
                .join(format!("{}.mp4", safe_file_name(&self.project.name)));
            self.set_status(format!("Saved as {}", target.display()), theme::ACCENT_EMERALD);
        } else {
            self.project_path = previous;
        }
    }

    /// Records undo steps and autosaves, whenever the user is not in the middle of a gesture.
    pub fn track_changes(&mut self, ctx: &egui::Context) {
        if !self.is_open() {
            return;
        }
        let busy = self.timeline_drag.is_some()
            || ctx.input(|i| i.pointer.any_down())
            || ctx.wants_keyboard_input();
        if !busy {
            self.history.commit(&self.project);
        }
        if !self.is_dirty() {
            self.dirty_since = None;
            return;
        }
        let since = *self.dirty_since.get_or_insert_with(Instant::now);
        if !self.settings.autosave {
            return;
        }
        match AUTOSAVE_DELAY.checked_sub(since.elapsed()) {
            Some(wait) if !wait.is_zero() => ctx.request_repaint_after(wait),
            _ if busy => ctx.request_repaint_after(AUTOSAVE_DELAY),
            _ => {
                if !self.save_project() {
                    self.dirty_since = Some(Instant::now() + AUTOSAVE_RETRY);
                }
            }
        }
    }

    pub fn undo(&mut self) {
        if self.history.undo(&mut self.project) {
            self.after_history_jump();
        }
    }

    pub fn redo(&mut self) {
        if self.history.redo(&mut self.project) {
            self.after_history_jump();
        }
    }

    fn after_history_jump(&mut self) {
        let t = &self.project.timeline;
        let exists = match self.selected {
            SelectedItem::None => true,
            SelectedItem::VideoClip(id) => t.video_clips.iter().any(|c| c.id == id),
            SelectedItem::AudioClip(id) => t.audio_clips.iter().any(|c| c.id == id),
            SelectedItem::Zoom(id) => t.zoom_segments.iter().any(|z| z.id == id),
        };
        if !exists {
            self.selected = SelectedItem::None;
        }
        self.preview_dirty = true;
    }

    pub fn refresh_recent(&mut self) {
        self.recent_modified = self
            .settings
            .recent
            .iter()
            .map(|r| std::fs::metadata(&r.path).and_then(|m| m.modified()).ok())
            .collect();
    }

    pub fn find_missing_media(&mut self) {
        self.missing_media = self
            .project
            .assets
            .iter()
            .filter(|a| !a.path.exists())
            .map(|a| a.id)
            .collect();
    }

    /// Points a missing asset at `file`, then looks for other missing media beside it.
    pub fn relink_media(&mut self, asset_id: uuid::Uuid, file: PathBuf) {
        let dir = file.parent().map(Path::to_path_buf).unwrap_or_default();
        for asset in &mut self.project.assets {
            if asset.id == asset_id {
                asset.path = file.clone();
            } else if !asset.path.exists() {
                if let Some(found) = sibling(&dir, &asset.path) {
                    asset.path = found;
                }
            }
            if let Some(cursor) = &mut asset.cursor_track_path {
                if !cursor.exists() {
                    if let Some(found) = sibling(&dir, cursor) {
                        *cursor = found;
                    }
                }
            }
        }
        self.find_missing_media();
        self.preview_worker.clear();
        self.waveforms.clear();
        self.mix_cache = None;
        self.preview_dirty = true;
    }
}

/// A file with the same name as `path`, in `dir`.
fn sibling(dir: &Path, path: &Path) -> Option<PathBuf> {
    path.file_name().map(|n| dir.join(n)).filter(|p| p.exists())
}

/// Opens a folder in the system file manager.
pub fn open_folder(dir: &Path) {
    #[cfg(windows)]
    let program = "explorer";
    #[cfg(target_os = "macos")]
    let program = "open";
    #[cfg(all(unix, not(target_os = "macos")))]
    let program = "xdg-open";
    if let Err(e) = std::process::Command::new(program).arg(dir).spawn() {
        tracing::warn!("Could not open {}: {e}", dir.display());
    }
}
