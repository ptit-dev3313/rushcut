//! Drives the real UI headlessly. Set `RUSHCUT_SCREENSHOTS=<dir>` to also write PNGs.

use crate::app::{RushCutApp, SelectedItem, SidePanelTab, StudioTab};
use crate::project_ops::{Dialog, ProjectAction};
use crate::settings::AppSettings;
use crate::theme;
use crate::updater::UpdateState;
use crate::window_mode::{WindowMode, BAR_SIZE, PANEL_SIZE};
use egui::{Key, Modifiers, Pos2, Vec2};
use egui_kittest::{kittest::Queryable, Harness};
use rushcut_codec::{Mp4EncoderConfig, Mp4VideoWriter};
use rushcut_core::{AudioTrackKind, CanvasStyle, Project};
use rushcut_render::write_pcm_to_wav;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tempfile::TempDir;

struct Ui {
    harness: Harness<'static, RushCutApp>,
    dir: TempDir,
}

impl Ui {
    fn start(size: Vec2) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut settings = AppSettings::load(dir.path().join("config/settings.json"));
        settings.projects_dir = dir.path().join("Projects");
        let ctx = egui::Context::default();
        let app = RushCutApp::new(&ctx, settings, None);
        let mut builder = Harness::builder().with_size(size);
        if std::env::var_os("RUSHCUT_SCREENSHOTS").is_some() {
            builder = builder.wgpu();
        }
        let mut themed = false;
        let harness = builder.build_state(
            move |ctx, app: &mut RushCutApp| {
                if !themed {
                    themed = true;
                    theme::apply_studio_theme(ctx);
                    // Custom fonts only exist from the next frame on.
                    return;
                }
                app.ui(ctx)
            },
            app,
        );
        let mut ui = Self { harness, dir };
        ui.steps();
        ui
    }

    fn app(&mut self) -> &mut RushCutApp {
        self.harness.state_mut()
    }

    fn steps(&mut self) {
        self.harness.run_steps(4);
    }

    fn click(&mut self, label: &str) {
        self.harness.get_by_label(label).click();
        self.steps();
    }

    fn key(&mut self, modifiers: Modifiers, key: Key) {
        self.harness.press_key_modifiers(modifiers, key);
        self.steps();
    }

    fn press(&mut self, pos: Pos2, pressed: bool, modifiers: Modifiers) {
        let events = &mut self.harness.input_mut().events;
        events.push(egui::Event::PointerMoved(pos));
        events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers,
        });
        self.harness.input_mut().modifiers = modifiers;
        self.harness.step();
        self.harness.input_mut().modifiers = Modifiers::NONE;
    }

    fn click_at(&mut self, pos: Pos2, modifiers: Modifiers) {
        self.press(pos, true, modifiers);
        self.press(pos, false, modifiers);
        self.steps();
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.press(from, true, Modifiers::NONE);
        for i in 1..=5 {
            let pos = from + (to - from) * (i as f32 / 5.0);
            self.harness.input_mut().events.push(egui::Event::PointerMoved(pos));
            self.harness.step();
        }
        self.press(to, false, Modifiers::NONE);
        self.steps();
    }

    fn wait(&mut self, what: &str, done: impl Fn(&RushCutApp) -> bool) {
        let start = Instant::now();
        while !done(self.harness.state()) {
            assert!(start.elapsed() < Duration::from_secs(30), "timed out: {what}");
            std::thread::sleep(Duration::from_millis(15));
            self.harness.step();
        }
    }

    fn create_project(&mut self, name: &str) -> PathBuf {
        let parent = self.dir.path().join("Projects");
        self.app().request_action(ProjectAction::Create {
            name: name.into(),
            parent,
            canvas: CanvasStyle::default(),
        });
        self.steps();
        self.app().project_path.clone().expect("project is open")
    }

    /// A 4 s clip with the audio file a RushCut recording has beside it.
    fn import_clip(&mut self) {
        let video = self.dir.path().join("clip.mp4");
        make_video(&video, 320, 180, 4);
        let tone: Vec<f32> = (0..48_000 * 4)
            .flat_map(|i| {
                let t = i as f32 / 48_000.0;
                let s = (t * 440.0 * std::f32::consts::TAU).sin() * (t * 2.0).sin().abs() * 0.6;
                [s, s]
            })
            .collect();
        write_pcm_to_wav(&tone, &self.dir.path().join("clip_mic.wav")).unwrap();
        self.app().import_files(&[video], AudioTrackKind::Voiceover);
        self.steps();
    }

    fn screenshot(&mut self, name: &str) {
        if let Some(dir) = std::env::var_os("RUSHCUT_SCREENSHOTS") {
            let image = self.harness.render().unwrap();
            image.save(Path::new(&dir).join(format!("{name}.png"))).unwrap();
        }
    }
}

fn make_video(path: &Path, width: u32, height: u32, seconds: u32) {
    let mut writer = Mp4VideoWriter::create(
        path,
        Mp4EncoderConfig {
            width,
            height,
            fps: 30,
            video_bitrate_bps: 2_000_000,
            expected_frames: None,
            title: None,
            realtime: false,
        },
    )
    .unwrap();
    for f in 0..seconds * 30 {
        let mut frame = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            for x in 0..width {
                let tile = ((x / 20 + y / 20 + f / 10) % 2 * 60) as u8;
                frame.extend([60 + tile, 90 + (y * 100 / height) as u8, 150, 255]);
            }
        }
        writer.write_rgba_frame(&frame).unwrap();
    }
    writer.finish().unwrap();
}

const BIG: Vec2 = Vec2::new(1440.0, 900.0);
const SMALL: Vec2 = Vec2::new(1080.0, 700.0);

#[test]
fn create_a_project_in_a_chosen_folder() {
    let mut ui = Ui::start(BIG);
    ui.screenshot("home_empty");
    ui.click("New project");
    let elsewhere = ui.dir.path().join("Elsewhere");

    let Some(Dialog::NewProject(form)) = &mut ui.app().dialog else {
        panic!("dialog should be open");
    };
    form.name = "Product: demo".into();
    form.parent = elsewhere.clone();
    form.validate();
    ui.steps();
    ui.screenshot("new_project");
    ui.click("Create project");

    let file = elsewhere.join("Product- demo").join("Product- demo.rushcut");
    assert_eq!(ui.app().project_path.as_ref(), Some(&file));
    assert!(file.is_file());
    assert_eq!(ui.app().media_dir(), Some(file.with_file_name("Media")));
    assert_eq!(
        ui.app().export_output_path,
        file.with_file_name("Exports").join("Product- demo v1.mp4")
    );
    // The location is remembered for the next project.
    let settings = AppSettings::load(ui.dir.path().join("config/settings.json"));
    assert_eq!(settings.projects_dir, elsewhere);
    assert_eq!(settings.recent[0].path, file);
    assert_eq!(ui.app().window.mode, WindowMode::Panel);
    ui.harness.set_size(PANEL_SIZE);
    ui.steps();
    ui.screenshot("record");

    // The same name can't be created twice.
    ui.app().show_new_project();
    if let Some(Dialog::NewProject(form)) = &mut ui.app().dialog {
        form.name = "Product: demo".into();
        form.validate();
        assert!(form.check.is_err());
    }
    ui.steps();
    ui.screenshot("new_project_taken");
    ui.key(Modifiers::NONE, Key::Escape);
    assert!(ui.app().dialog.is_none());
}

#[test]
fn edit_undo_autosave_and_reopen() {
    let mut ui = Ui::start(BIG);
    let file = ui.create_project("Edit");
    ui.import_clip();
    assert_eq!(ui.app().project.timeline.video_clips.len(), 1);
    assert_eq!(ui.app().project.timeline.audio_clips.len(), 1, "sidecar audio");

    ui.click("Edit");
    ui.wait("preview frame", |a| a.editor_preview_tex.is_some());
    ui.app().seek(2.0);
    ui.steps();
    ui.key(Modifiers::NONE, Key::S);
    assert_eq!(ui.app().project.timeline.video_clips.len(), 2);
    ui.key(Modifiers::NONE, Key::Z);
    assert_eq!(ui.app().project.timeline.zoom_segments.len(), 1);
    ui.key(Modifiers::COMMAND, Key::Z);
    ui.key(Modifiers::COMMAND, Key::Z);
    assert_eq!(ui.app().project.timeline.video_clips.len(), 1);
    assert!(ui.app().project.timeline.zoom_segments.is_empty());
    assert_eq!(ui.app().selected, SelectedItem::None);
    ui.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
    ui.key(Modifiers::COMMAND, Key::Y);
    assert_eq!(ui.app().project.timeline.zoom_segments.len(), 1);

    ui.app().seek(3.0);
    ui.wait("autosave", |a| !a.is_dirty());
    std::thread::sleep(Duration::from_millis(200));
    ui.steps();
    ui.screenshot("edit_zoom");
    let expected = ui.app().project.clone();
    assert_eq!(Project::load(&file).unwrap(), expected);

    ui.app().request_action(ProjectAction::CloseProject);
    ui.steps();
    assert!(!ui.app().is_open());
    ui.screenshot("home");
    ui.click("Open Edit");
    assert_eq!(ui.app().project, expected);
    assert_eq!(ui.app().tab, StudioTab::Edit);
}

/// On the timeline of a [`BIG`] window, at the default scale.
fn at(sec: f32, lane_y: f32) -> Pos2 {
    Pos2::new(122.0 + sec * 68.0, lane_y)
}
const ZOOMS: f32 = 629.0;
const VIDEO: f32 = 672.0;
const MIC: f32 = 758.0;

#[test]
fn clips_move_with_their_sound_until_ungrouped() {
    let mut ui = Ui::start(BIG);
    let file = ui.create_project("Groups");
    ui.import_clip();
    ui.app().snap_enabled = false;
    ui.click("Edit");
    let starts = |ui: &mut Ui| {
        let t = &ui.app().project.timeline;
        let round = |s: f64| (s * 10.0).round() / 10.0;
        (
            round(t.video_clips[0].timeline_start_sec),
            round(t.audio_clips[0].timeline_start_sec),
        )
    };

    ui.drag(at(2.0, VIDEO), at(5.0, VIDEO));
    assert_eq!(starts(&mut ui), (3.0, 3.0), "the sound follows the video");
    ui.drag(at(5.0, MIC), at(3.0, MIC));
    assert_eq!(starts(&mut ui), (1.0, 1.0), "the video follows the sound");
    ui.key(Modifiers::COMMAND, Key::Z);
    assert_eq!(starts(&mut ui), (3.0, 3.0), "one undo brings both back");

    // Trimming the end: 7 s to 6 s.
    ui.drag(at(6.97, VIDEO), at(5.97, VIDEO));
    let t = &ui.app().project.timeline;
    assert!((t.video_clips[0].duration_sec - 3.0).abs() < 0.02);
    assert_eq!(t.video_clips[0].duration_sec, t.audio_clips[0].duration_sec);

    // Shorter moves than the snap distance are not swallowed.
    ui.app().snap_enabled = true;
    ui.app().seek(0.0);
    ui.drag(at(4.0, VIDEO), at(4.0, VIDEO) + Vec2::new(8.0, 0.0));
    let start = ui.app().project.timeline.video_clips[0].timeline_start_sec;
    assert!((start - 3.0 - 8.0 / 68.0).abs() < 0.01, "{start}");
    ui.app().snap_enabled = false;
    ui.key(Modifiers::COMMAND, Key::Z);

    ui.click("Ungroup");
    ui.drag(at(4.0, MIC), at(3.0, MIC));
    assert_eq!(starts(&mut ui), (3.0, 2.0), "ungrouped clips move alone");
    ui.screenshot("ungrouped");
    ui.wait("autosave", |a| !a.is_dirty());
    assert_eq!(Project::load(&file).unwrap(), ui.app().project, "stays ungrouped");

    // Back together as they are now, with Ctrl+click and the shortcut.
    ui.click_at(at(5.0, VIDEO), Modifiers::COMMAND);
    assert_eq!(ui.app().selected_clips().len(), 2);
    ui.screenshot("two_selected");
    ui.key(Modifiers::COMMAND, Key::G);
    ui.drag(at(4.0, VIDEO), at(5.0, VIDEO));
    assert_eq!(starts(&mut ui), (4.0, 3.0));
    ui.screenshot("grouped");

    // Ctrl+click takes the whole group out again.
    ui.click_at(at(5.0, VIDEO), Modifiers::COMMAND);
    assert_eq!(ui.app().selected, SelectedItem::None);
    ui.click_at(at(5.0, VIDEO), Modifiers::NONE);
    ui.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::G);
    assert_eq!(ui.app().selected_clips().len(), 1);
    ui.key(Modifiers::COMMAND, Key::Z);
    ui.key(Modifiers::NONE, Key::Delete);
    let t = &ui.app().project.timeline;
    assert!(t.video_clips.is_empty() && t.audio_clips.is_empty());
}

#[test]
fn the_zoom_area_is_chosen_on_the_preview() {
    let mut ui = Ui::start(BIG);
    ui.create_project("Zoom");
    ui.import_clip();
    ui.click("Edit");
    ui.app().seek(1.0);
    ui.click("Zoom in");
    ui.wait("preview frame", |a| a.editor_preview_tex.is_some());
    assert!(ui.app().is_framing_zoom());
    // Where the picture is on the preview.
    let picture = |x: f32, y: f32| Pos2::new(236.8 + x * 666.6, 78.3 + y * 375.0);
    let check = |ui: &mut Ui, want: (f32, f32, f32)| {
        let got = ui.app().project.timeline.zoom_segments[0].area();
        for (g, w) in [(got.0, want.0), (got.1, want.1), (got.2, want.2)] {
            assert!((g - w).abs() < 0.01, "{got:?} is not {want:?}");
        }
    };
    let size = 1.0 / 1.85;
    let edge = (1.0 - size) / 2.0;
    check(&mut ui, (edge, edge, size));

    // Moving it, and not past the border.
    ui.drag(picture(0.5, 0.5), picture(0.6, 0.4));
    check(&mut ui, (edge + 0.1, edge - 0.1, size));
    ui.drag(picture(0.5, 0.5), picture(0.0, 0.0));
    check(&mut ui, (0.0, 0.0, size));
    // Its bottom right corner.
    ui.drag(picture(size, size), picture(0.4, 0.4));
    check(&mut ui, (0.0, 0.0, 0.4));
    // A new one, drawn beside it.
    ui.drag(picture(0.5, 0.45), picture(0.9, 0.85));
    check(&mut ui, (0.5, 0.45, 0.4));
    ui.screenshot("zoom_area");
    // A click brings it there.
    ui.click_at(picture(0.3, 0.3), Modifiers::NONE);
    check(&mut ui, (0.1, 0.1, 0.4));

    ui.click("See result");
    assert!(!ui.app().is_framing_zoom());
    let z = ui.app().project.timeline.zoom_segments[0].clone();
    assert_eq!(z.weight_at(ui.app().playhead_sec), 1.0);
    std::thread::sleep(Duration::from_millis(300));
    ui.steps();
    ui.screenshot("zoom_result");

    // Selecting it later comes back to its picture and its frame.
    ui.app().selected = SelectedItem::None;
    ui.app().seek(0.0);
    ui.click_at(at(2.0, ZOOMS), Modifiers::NONE);
    assert_eq!(ui.app().selected, SelectedItem::Zoom(z.id));
    assert!(ui.app().is_framing_zoom());
    assert_eq!(z.weight_at(ui.app().playhead_sec), 1.0);
}

#[test]
fn unsaved_changes_are_never_dropped_silently() {
    let mut ui = Ui::start(SMALL);
    let file = ui.create_project("Manual");
    ui.app().settings.autosave = false;
    ui.app().project.canvas.padding_px = 77;
    ui.app().request_action(ProjectAction::CloseProject);
    ui.steps();
    ui.screenshot("unsaved");
    ui.click("Cancel");
    assert!(ui.app().is_open());
    assert_ne!(Project::load(&file).unwrap().canvas.padding_px, 77);

    ui.app().request_action(ProjectAction::CloseProject);
    ui.steps();
    ui.click("Save");
    assert!(!ui.app().is_open());
    assert_eq!(Project::load(&file).unwrap().canvas.padding_px, 77);

    // Discarding while creating another project must not ask again.
    ui.app().request_action(ProjectAction::Open(file.clone()));
    ui.app().project.canvas.padding_px = 5;
    let parent = ui.dir.path().to_path_buf();
    ui.app().request_action(ProjectAction::Create {
        name: "Next".into(),
        parent,
        canvas: CanvasStyle::default(),
    });
    ui.steps();
    ui.click("Don't save");
    assert_eq!(ui.app().project.name, "Next");
    assert_eq!(Project::load(&file).unwrap().canvas.padding_px, 77);
}

#[test]
fn missing_media_is_reported_and_relinked() {
    let mut ui = Ui::start(SMALL);
    let file = ui.create_project("Missing");
    ui.import_clip();
    ui.app().save_project();
    ui.app().request_action(ProjectAction::CloseProject);
    let moved = ui.dir.path().join("moved");
    std::fs::create_dir(&moved).unwrap();
    for f in ["clip.mp4", "clip_mic.wav"] {
        std::fs::rename(ui.dir.path().join(f), moved.join(f)).unwrap();
    }

    ui.app().request_action(ProjectAction::Open(file));
    ui.app().side_tab = SidePanelTab::Media;
    ui.wait("preview error", |a| a.preview_error.is_some());
    ui.steps();
    assert_eq!(ui.app().missing_media.len(), 2);
    ui.screenshot("missing_media");
    let id = ui.app().project.assets[0].id;
    ui.app().relink_media(id, moved.join("clip.mp4"));
    assert!(ui.app().missing_media.is_empty(), "audio is found next to it");
    ui.wait("preview frame", |a| a.editor_preview_tex.is_some());
    ui.screenshot("edit_small");
}

#[test]
fn shortcuts_can_be_changed() {
    use crate::shortcuts::Action;
    let mut ui = Ui::start(BIG);
    ui.create_project("Keys");
    ui.import_clip();
    ui.click("Edit");
    let change = |ui: &mut Ui, action: Action, modifiers, key| {
        ui.click(&format!("Change: {}", action.label()));
        ui.key(modifiers, key);
    };
    let text = |ui: &mut Ui, a| ui.app().settings.shortcuts.text(a);

    ui.key(Modifiers::COMMAND, Key::Comma);
    ui.screenshot("options");
    change(&mut ui, Action::Split, Modifiers::NONE, Key::X);
    assert_eq!(text(&mut ui, Action::Split), "X");
    // Escape only stops listening.
    change(&mut ui, Action::Split, Modifiers::NONE, Key::Escape);
    assert_eq!(text(&mut ui, Action::Split), "X");
    assert!(ui.app().dialog.is_some());
    // A used shortcut is only taken over on request.
    change(&mut ui, Action::AddZoom, Modifiers::COMMAND, Key::S);
    assert_eq!(text(&mut ui, Action::AddZoom), "Z");
    ui.screenshot("options_taken");
    ui.click("Use it here");
    assert_eq!(text(&mut ui, Action::AddZoom), "Ctrl+S");
    assert_eq!(text(&mut ui, Action::Save), "");
    // The recording shortcut can't be a plain letter.
    change(&mut ui, Action::ToggleRecording, Modifiers::NONE, Key::R);
    assert_eq!(text(&mut ui, Action::ToggleRecording), "Ctrl+Shift+F9");
    change(&mut ui, Action::ToggleRecording, Modifiers::NONE, Key::F9);
    ui.click("Done");
    assert!(ui.app().dialog.is_none());

    ui.app().seek(2.0);
    ui.steps();
    ui.key(Modifiers::NONE, Key::S);
    assert_eq!(ui.app().project.timeline.video_clips.len(), 1);
    ui.key(Modifiers::NONE, Key::X);
    assert_eq!(ui.app().project.timeline.video_clips.len(), 2);
    ui.key(Modifiers::COMMAND, Key::S);
    assert_eq!(ui.app().project.timeline.zoom_segments.len(), 1);
    ui.key(Modifiers::NONE, Key::Backspace);
    assert!(ui.app().project.timeline.zoom_segments.is_empty());

    let saved = AppSettings::load(ui.dir.path().join("config/settings.json"));
    assert_eq!(saved.shortcuts, ui.app().settings.shortcuts);

    // Starts from the editor, and a second press before the capture begins cancels.
    ui.key(Modifiers::NONE, Key::F9);
    assert_eq!(ui.app().window.mode, WindowMode::Bar);
    ui.key(Modifiers::NONE, Key::F9);
    assert_eq!(ui.app().window.mode, WindowMode::Panel);
    assert!(ui.app().active_session.is_none());

    ui.harness.set_size(PANEL_SIZE);
    ui.key(Modifiers::COMMAND, Key::Comma);
    ui.screenshot("options_panel");
}

#[test]
fn a_downloaded_update_is_offered() {
    let mut ui = Ui::start(Vec2::new(1280.0, 800.0));
    ui.create_project("Update");
    ui.app().updater.state = UpdateState::UpToDate;
    ui.app().dialog = Some(Dialog::Options(Default::default()));
    ui.steps();
    ui.harness.get_by_label_contains("You have the latest version");
    ui.harness.get_by_label("Check for updates");
    ui.screenshot("options_up_to_date");

    for (state, name) in [(UpdateState::Working, "working"), (UpdateState::Failed, "failed")] {
        ui.app().updater.state = state;
        ui.steps();
        ui.screenshot(&format!("options_update_{name}"));
    }

    ui.app().updater.state = UpdateState::Ready(Box::new(velopack::VelopackAsset {
        Version: "9.9.9".into(),
        ..Default::default()
    }));
    ui.steps();
    ui.harness.get_by_label("Version 9.9.9 is ready to install");
    ui.screenshot("options_update_ready");

    ui.app().dialog = None;
    ui.app().request_action(ProjectAction::CloseProject);
    ui.steps();
    ui.harness.get_by_label("RushCut 9.9.9 is ready to install.");
    ui.screenshot("home_update_ready");
    assert!(!ui.app().allow_close);
    ui.click("Restart to update");
    assert!(ui.app().allow_close);
}

#[test]
fn bad_imports_are_refused() {
    let mut ui = Ui::start(SMALL);
    ui.create_project("Bad");
    let fake = ui.dir.path().join("fake.mp4");
    std::fs::write(&fake, b"not a video").unwrap();
    ui.app().import_files(&[fake], AudioTrackKind::Voiceover);
    assert!(ui.app().project.assets.is_empty());
    assert!(ui.app().status_banner.as_ref().unwrap().expires.is_none());
}

#[test]
fn export_writes_into_the_project() {
    let mut ui = Ui::start(BIG);
    ui.create_project("Out");
    ui.import_clip();
    // Keep the render short.
    let t = &mut ui.app().project.timeline;
    t.video_clips[0].duration_sec = 0.3;
    t.audio_clips[0].duration_sec = 0.3;
    ui.app().project.export_preset = rushcut_core::ExportPreset::FastDraft720p30;
    ui.click("Export");
    let out = ui.app().export_output_path.clone();
    let second = out.with_file_name("Out v2.mp4");
    for (file, next) in [(&out, "Out v2.mp4"), (&second, "Out v3.mp4")] {
        ui.click("Export video");
        ui.wait("export", |a| a.export_rx.is_none());
        ui.steps();
        assert_eq!(ui.app().last_exported_file.as_ref(), Some(file));
        assert_eq!(ui.app().export_output_path, out.with_file_name(next));
    }
    assert!(rushcut_render::probe_media(&out).unwrap().has_video);
    let left_over = std::fs::read_dir(out.parent().unwrap()).unwrap().count();
    assert_eq!(left_over, 2, "no .part file remains");
    ui.screenshot("export");
}

/// Real screen capture. Needs a running RushCut window:
/// `cargo test -p rushcut-app -- --ignored`. Set `RUSHCUT_KEEP=<dir>` to keep the project.
#[test]
#[ignore]
fn recording_is_saved_inside_the_project() {
    let mut ui = Ui::start(BIG);
    if let Some(dir) = std::env::var_os("RUSHCUT_KEEP") {
        ui.app().settings.projects_dir = dir.into();
    }
    ui.app().settings.record_mic = false;
    ui.app().settings.record_system_audio = false;
    ui.click("Quick recording");
    let window = rushcut_capture::enumerate_windows()
        .into_iter()
        .find(|w| w.title == "RushCut")
        .expect("a RushCut window on its home screen");
    ui.app().selected_target = Some(rushcut_capture::CaptureTarget::Window(window));
    ui.steps();
    ui.click("●  Start recording");
    assert_eq!(ui.app().window.mode, WindowMode::Bar);
    ui.harness.set_size(BAR_SIZE);
    ui.wait("capture", |a| a.active_session.is_some());
    let until = Instant::now() + Duration::from_secs(2);
    while Instant::now() < until {
        ui.harness.step();
    }
    ui.screenshot("recording");
    ui.click("■  Stop");
    assert_eq!(ui.app().window.mode, WindowMode::Panel);
    ui.harness.set_size(PANEL_SIZE);
    ui.steps();
    ui.screenshot("recorded");

    let file = ui.app().project_path.clone().unwrap();
    let saved = Project::load(&file).unwrap();
    assert_eq!(saved.timeline.video_clips.len(), 1);
    assert!(saved.assets[0].path.starts_with(file.with_file_name("Media")));
    assert!(saved.assets[0].path.is_file());
    ui.click("Edit recordings");
    assert_eq!(ui.app().window.mode, WindowMode::Full);
    ui.harness.set_size(BIG);
    ui.wait("preview", |a| a.editor_preview_tex.is_some());
    ui.screenshot("edit_recorded");
}

/// Walks a real window through its sizes while recording the screen for a second:
/// `cargo test -p rushcut-app -- --ignored real_window`
#[test]
#[ignore]
fn real_window_follows_the_mode() {
    use egui::Rect;
    use rushcut_capture::{CaptureTarget, ScreenCapturer};
    use std::sync::{Arc, Mutex};

    struct Script {
        app: RushCutApp,
        step: usize,
        next: Instant,
        /// Window rectangle and share of the screen pixels there that are RushCut's own.
        seen: Arc<Mutex<Vec<(Rect, f32)>>>,
    }
    impl eframe::App for Script {
        fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
            if Instant::now() >= self.next && self.step < 6 {
                let rect = ctx.input(|i| i.viewport().inner_rect).unwrap();
                let share = own_pixels(rect * ctx.pixels_per_point());
                self.seen.lock().unwrap().push((rect, share));
                match self.step {
                    0 => self.app.quick_recording(),
                    1 => self.app.start_recording(),
                    2 => {
                        assert!(self.app.active_session.is_some());
                        self.app.stop_recording();
                    }
                    3 => self.app.tab = StudioTab::Edit,
                    4 => self.app.tab = StudioTab::Record,
                    _ => self.app.request_action(ProjectAction::Quit),
                }
                self.step += 1;
                self.next = Instant::now() + Duration::from_millis(1500);
            }
            self.app.ui(ctx);
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }
    fn own_pixels(rect: Rect) -> f32 {
        let m = rushcut_capture::enumerate_monitors()
            .into_iter()
            .find(|m| m.is_primary)
            .unwrap();
        let mut frame = vec![0; (m.width * m.height * 4) as usize];
        let mut capturer = ScreenCapturer::new(CaptureTarget::Monitor(m.clone())).unwrap();
        capturer.capture_frame(&mut frame).unwrap();
        let (mut own, mut all) = (0, 0);
        for y in rect.top() as i32..rect.bottom() as i32 {
            for x in rect.left() as i32..rect.right() as i32 {
                let (x, y) = (x - m.x, y - m.y);
                if (0..m.width as i32).contains(&x) && (0..m.height as i32).contains(&y) {
                    let i = ((y * m.width as i32 + x) * 4) as usize;
                    let c = egui::Color32::from_rgb(frame[i + 2], frame[i + 1], frame[i]);
                    all += 1;
                    own += [theme::BG_BASE, theme::BG_PANEL, theme::BG_CARD].contains(&c) as u32;
                }
            }
        }
        own as f32 / all.max(1) as f32
    }

    let dir = tempfile::tempdir().unwrap();
    let mut settings = AppSettings::load(dir.path().join("settings.json"));
    settings.projects_dir = dir.path().to_path_buf();
    settings.record_mic = false;
    settings.record_system_audio = false;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(crate::window_mode::FULL_SIZE)
            .with_position([40.0, 40.0])
            .with_always_on_top(),
        persist_window: false,
        event_loop_builder: Some(Box::new(|b| {
            use winit::platform::windows::EventLoopBuilderExtWindows;
            b.with_any_thread(true);
        })),
        ..Default::default()
    };
    eframe::run_native(
        "RushCut window test",
        options,
        Box::new(move |cc| {
            theme::apply_studio_theme(&cc.egui_ctx);
            Ok(Box::new(Script {
                app: RushCutApp::new(&cc.egui_ctx, settings, None),
                step: 0,
                next: Instant::now() + Duration::from_millis(1500),
                seen: log,
            }))
        }),
    )
    .unwrap();

    let seen = seen.lock().unwrap();
    println!("{seen:#?}");
    let size = |i: usize| seen[i].0.size().round();
    assert_eq!(seen.len(), 6, "closed after the last step");
    assert_eq!(size(1), PANEL_SIZE);
    assert_eq!(size(2), BAR_SIZE);
    assert!(seen[2].1 < 0.2, "the bar is visible in the recording");
    assert_eq!(seen[3].0, seen[1].0, "the panel comes back in place");
    assert_eq!(seen[4].0, seen[0].0, "the full window comes back in place");
    assert_eq!(seen[5].0, seen[1].0);
}
