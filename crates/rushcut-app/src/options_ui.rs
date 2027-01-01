//! Options dialog: preferences and keyboard shortcuts.

use crate::app::RushCutApp;
use crate::home_ui::pick_folder;
use crate::shortcuts::{Action, Shortcut, GROUPS};
use crate::theme;
use crate::updater::{self, UpdateState};
use egui::{Align, Event, Key, Layout, RichText, ScrollArea, Vec2};

#[derive(Default)]
pub struct OptionsForm {
    /// Action whose new shortcut is being typed.
    pub listening: Option<Action>,
    /// What to say under an action's row.
    note: Option<(Action, Note)>,
}

enum Note {
    Problem(&'static str),
    /// The typed shortcut belongs to another action.
    Taken(Shortcut, Action),
}

impl OptionsForm {
    /// Reads the keys typed for a new shortcut. Runs before the dialog is drawn, so that they
    /// don't also close it or press its buttons.
    pub fn listen(&mut self, ctx: &egui::Context, app: &mut RushCutApp) {
        let Some(action) = self.listening else { return };
        let mut typed = None;
        ctx.input_mut(|i| {
            i.events.retain(|e| match e {
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    typed.get_or_insert(Ok(Shortcut::new(*modifiers, *key)));
                    false
                }
                Event::Copy | Event::Cut | Event::Paste(_) => {
                    typed.get_or_insert(Err("Ctrl+C, Ctrl+X and Ctrl+V are kept for text."));
                    false
                }
                Event::Text(_) => false,
                _ => true,
            });
        });
        let Some(typed) = typed else { return };
        self.listening = None;
        self.note = match typed {
            Ok(s) if s == Shortcut::new(egui::Modifiers::NONE, Key::Escape) => None,
            Err(problem) => Some((action, Note::Problem(problem))),
            Ok(s) => {
                if let Some(problem) = s.problem(action) {
                    Some((action, Note::Problem(problem)))
                } else if let Some(other) =
                    app.settings.shortcuts.owner(s).filter(|o| *o != action)
                {
                    Some((action, Note::Taken(s, other)))
                } else {
                    app.settings.shortcuts.set(action, Some(s));
                    app.settings.save();
                    None
                }
            }
        };
    }
}

/// Returns whether the dialog should close.
pub fn show(ui: &mut egui::Ui, app: &mut RushCutApp, form: &mut OptionsForm) -> bool {
    ui.heading("Options");
    ui.add_space(6.0);

    let height = (ui.ctx().screen_rect().height() - 210.0).min(560.0);
    ScrollArea::vertical()
        .max_height(height)
        .min_scrolled_height(height)
        .show(ui, |ui| {
            // Keeps the buttons clear of the scroll bar.
            ui.set_width(ui.available_width() - 14.0);
            updates(ui, app);
            general(ui, app);
            for (title, actions) in GROUPS {
                ui.add_space(14.0);
                theme::section_label(ui, title);
                ui.add_space(2.0);
                for action in actions {
                    row(ui, app, form, *action);
                }
            }
        });

    ui.add_space(14.0);
    let mut done = false;
    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
        let button = theme::filled_button("Done", theme::ACCENT_INDIGO);
        done = ui.add(button.min_size(Vec2::new(90.0, 32.0))).clicked();
        ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
            let changed = !app.settings.shortcuts.all_default();
            let reset = egui::Button::new("Reset all shortcuts").min_size(Vec2::new(0.0, 32.0));
            if ui.add_enabled(changed, reset).clicked() {
                app.settings.shortcuts.reset_all();
                app.settings.save();
                *form = OptionsForm::default();
            }
        });
    });
    done
}

fn general(ui: &mut egui::Ui, app: &mut RushCutApp) {
    theme::section_label(ui, "General");
    ui.add_space(2.0);
    let autosave = ui.checkbox(&mut app.settings.autosave, "Save projects automatically");
    if autosave.changed() {
        app.settings.save();
    }
    ui.horizontal(|ui| {
        ui.label("New projects go in");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button("Browse…").clicked() {
                if let Some(dir) = pick_folder(&app.settings.projects_dir) {
                    app.settings.projects_dir = dir;
                    app.settings.save();
                }
            }
            let dir = app.settings.projects_dir.display().to_string();
            ui.add(egui::Label::new(RichText::new(&dir).color(theme::TEXT_MUTED)).truncate())
                .on_hover_text(dir);
        });
    });
}

/// Which version this is, whether it is the latest, and the one thing to do about it.
fn updates(ui: &mut egui::Ui, app: &mut RushCutApp) {
    let (status, color) = match &app.updater.state {
        UpdateState::Unavailable => (
            "Only the installed app updates itself".to_owned(),
            theme::TEXT_MUTED,
        ),
        UpdateState::Idle => ("Not checked yet".to_owned(), theme::TEXT_MUTED),
        UpdateState::Working => ("Looking for updates…".to_owned(), theme::TEXT_SECONDARY),
        UpdateState::UpToDate => {
            let at = app.updater.checked_at.format("%H:%M");
            (
                format!("You have the latest version. Checked at {at}."),
                theme::ACCENT_EMERALD,
            )
        }
        UpdateState::Ready(asset) => (
            format!("Version {} is ready to install", asset.Version),
            theme::ACCENT_EMERALD,
        ),
        UpdateState::Failed => (
            "Could not check. Is the internet connection working?".to_owned(),
            theme::ACCENT_AMBER,
        ),
    };
    egui::Frame::new()
        .fill(theme::BG_CARD)
        .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
        .corner_radius(8)
        .inner_margin(12)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_min_height(38.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let size = Vec2::new(140.0, 32.0);
                    match &app.updater.state {
                        UpdateState::Unavailable => {}
                        UpdateState::Ready(_) => {
                            let button =
                                theme::filled_button("Restart to update", theme::ACCENT_INDIGO);
                            if ui.add(button.min_size(size)).clicked() {
                                app.restart_to_update();
                            }
                        }
                        state => {
                            let idle = !matches!(state, UpdateState::Working);
                            let button = egui::Button::new("Check for updates").min_size(size);
                            if ui.add_enabled(idle, button).clicked() {
                                app.updater.check(ui.ctx());
                            }
                            if !idle {
                                ui.add(egui::Spinner::new().size(16.0));
                            }
                        }
                    }
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        ui.label(
                            RichText::new(format!("RushCut {}", updater::VERSION))
                                .family(theme::semibold())
                                .size(15.0),
                        );
                        let text = RichText::new(&status).size(12.5).color(color);
                        ui.add(egui::Label::new(text).truncate());
                    });
                });
            });
        });
    if !matches!(app.updater.state, UpdateState::Unavailable) {
        ui.add_space(4.0);
        let auto = ui
            .checkbox(&mut app.settings.auto_update, "Update automatically")
            .on_hover_text("Downloads new versions in the background and installs them on exit");
        if auto.changed() {
            app.settings.save();
        }
    }
    ui.add_space(14.0);
}

fn row(ui: &mut egui::Ui, app: &mut RushCutApp, form: &mut OptionsForm, action: Action) {
    let listening = form.listening == Some(action);
    let current = app.settings.shortcuts.get(action);
    ui.horizontal(|ui| {
        ui.set_min_height(28.0);
        ui.label(action.label());
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let text = match current {
                _ if listening => RichText::new("Press keys…").color(theme::TEXT_PRIMARY),
                Some(s) => RichText::new(s.to_string()),
                None => RichText::new("None").color(theme::TEXT_MUTED),
            };
            let mut button = egui::Button::new(text).min_size(Vec2::new(128.0, 28.0));
            if listening {
                button = button.stroke(egui::Stroke::new(1.5_f32, theme::ACCENT_INDIGO));
            }
            let button = ui.add(button);
            button.widget_info(|| {
                let label = format!("Change: {}", action.label());
                egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label)
            });
            if button.on_hover_text("Click, then press the new keys").clicked() {
                form.note = None;
                form.listening = (!listening).then_some(action);
            }

            let small = |text: &str| egui::Button::new(text).frame(false);
            if current.is_some() && ui.add(small("✕")).on_hover_text("Remove").clicked() {
                app.settings.shortcuts.set(action, None);
                app.settings.save();
                *form = OptionsForm::default();
            }
            if !app.settings.shortcuts.is_default(action)
                && ui.add(small("↶")).on_hover_text("Back to default").clicked()
            {
                app.settings.shortcuts.reset(action);
                app.settings.save();
                *form = OptionsForm::default();
            }
        });
    });

    if action.is_global() {
        match &app.hotkey_error {
            Some(e) if !listening => warning(ui, e),
            _ => theme::hint(ui, "Works even when another program is in front."),
        }
    }
    let mut replace = None;
    match &form.note {
        Some((a, Note::Problem(text))) if *a == action => warning(ui, text),
        Some((a, Note::Taken(s, other))) if *a == action => {
            ui.horizontal(|ui| {
                warning(ui, &format!("{s} is used by \"{}\".", other.label()));
                if theme::link(ui, "Use it here").clicked() {
                    replace = Some(*s);
                }
            });
        }
        _ => {}
    }
    if replace.is_some() {
        app.settings.shortcuts.set(action, replace);
        app.settings.save();
        form.note = None;
    }
}

fn warning(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(12.0).color(theme::ACCENT_AMBER));
}
