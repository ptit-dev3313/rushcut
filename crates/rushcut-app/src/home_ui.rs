use crate::app::RushCutApp;
use crate::project_ops::{open_folder, Dialog, NewProjectForm, ProjectAction};
use crate::options_ui::{self, OptionsForm};
use crate::shortcuts::Action;
use crate::theme;
use egui::{Align, CornerRadius, Layout, Margin, RichText, ScrollArea, Sense, Stroke, Vec2};
use rushcut_core::project_dir;
use std::time::SystemTime;

pub fn show(ctx: &egui::Context, app: &mut RushCutApp) {
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(theme::BG_BASE))
        .show(ctx, |ui| {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                let width = (ui.available_width() - 48.0).min(820.0);
                let side = (ui.available_width() - width) * 0.5;
                ui.horizontal_top(|ui| {
                    ui.add_space(side);
                    ui.vertical(|ui| {
                        ui.set_width(width);
                        contents(ui, app);
                        ui.add_space(24.0);
                    });
                });
            });
        });
}

fn contents(ui: &mut egui::Ui, app: &mut RushCutApp) {
    ui.add_space(56.0);
    ui.label(
        RichText::new("RushCut")
            .family(theme::semibold())
            .size(32.0),
    );
    ui.label(
        RichText::new("Record your screen, edit it, and export it.")
            .size(14.5)
            .color(theme::TEXT_SECONDARY),
    );
    ui.add_space(20.0);

    ui.horizontal(|ui| {
        if ui
            .add(theme::filled_button("New project", theme::ACCENT_INDIGO).min_size(Vec2::new(130.0, 38.0)))
            .clicked()
        {
            app.show_new_project();
        }
        if ui
            .add(egui::Button::new("Open project…").min_size(Vec2::new(130.0, 38.0)))
            .clicked()
        {
            app.open_project_dialog();
        }
        if ui
            .add(egui::Button::new("Quick recording").min_size(Vec2::new(130.0, 38.0)))
            .on_hover_text("Creates a project named after the current time and goes straight to recording")
            .clicked()
        {
            app.quick_recording();
        }
        let hint = app.settings.shortcuts.hint("Preferences and keyboard shortcuts", Action::Options);
        if ui
            .add(egui::Button::new("Options").min_size(Vec2::new(90.0, 38.0)))
            .on_hover_text(hint)
            .clicked()
        {
            app.dialog = Some(Dialog::Options(OptionsForm::default()));
        }
    });
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("New projects are saved in").color(theme::TEXT_MUTED));
        ui.label(app.settings.projects_dir.display().to_string());
        if theme::link(ui, "Change").clicked() {
            if let Some(dir) = pick_folder(&app.settings.projects_dir) {
                app.settings.projects_dir = dir;
                app.settings.save();
            }
        }
    });

    if let Some(version) = app.updater.ready_version() {
        let text = format!("RushCut {version} is ready to install.");
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(text).color(theme::ACCENT_EMERALD));
            if theme::link(ui, "Restart to update").clicked() {
                app.restart_to_update();
            }
        });
    }

    ui.add_space(32.0);
    ui.label(
        RichText::new("Recent projects")
            .family(theme::semibold())
            .size(16.0),
    );
    ui.add_space(6.0);

    if app.settings.recent.is_empty() {
        theme::hint(ui, "Projects you create or open will be listed here.");
        return;
    }
    let mut open = None;
    let mut forget = None;
    for (i, recent) in app.settings.recent.iter().enumerate() {
        let modified = app.recent_modified.get(i).copied().flatten();
        let exists = modified.is_some();
        let bg = ui.painter().add(egui::Shape::Noop);
        let inner = egui::Frame::new()
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.menu_button("…", |ui| {
                            if exists && ui.button("Show in folder").clicked() {
                                open_folder(&project_dir(&recent.path));
                                ui.close_menu();
                            }
                            if ui
                                .button("Remove from list")
                                .on_hover_text("The project's files are not deleted")
                                .clicked()
                            {
                                forget = Some(recent.path.clone());
                                ui.close_menu();
                            }
                        });
                        ui.label(
                            RichText::new(modified.map_or("File not found".into(), ago))
                                .size(12.0)
                                .color(if exists {
                                    theme::TEXT_MUTED
                                } else {
                                    theme::ACCENT_AMBER
                                }),
                        );
                        ui.with_layout(Layout::top_down(Align::Min), |ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            let color = if exists {
                                theme::TEXT_PRIMARY
                            } else {
                                theme::TEXT_MUTED
                            };
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&recent.name)
                                        .family(theme::semibold())
                                        .size(14.0)
                                        .color(color),
                                )
                                .selectable(false)
                                .truncate(),
                            );
                            ui.add(
                                egui::Label::new(
                                    RichText::new(project_dir(&recent.path).display().to_string())
                                        .size(12.0)
                                        .color(theme::TEXT_MUTED),
                                )
                                .selectable(false)
                                .truncate(),
                            );
                        });
                    });
                });
            });

        // The row is one click target, except for its menu button on the right.
        let mut hit = inner.response.rect;
        hit.max.x -= 64.0;
        let row = ui.interact(
            hit,
            ui.id().with(&recent.path),
            if exists { Sense::click() } else { Sense::hover() },
        );
        row.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Button,
                exists,
                format!("Open {}", recent.name),
            )
        });
        let active = exists && (row.hovered() || row.has_focus());
        ui.painter().set(
            bg,
            egui::Shape::Rect(egui::epaint::RectShape::new(
                inner.response.rect,
                CornerRadius::same(8),
                if active { theme::BG_ELEVATED } else { theme::BG_PANEL },
                Stroke::new(1.0_f32, theme::BORDER_SUBTLE),
                egui::StrokeKind::Inside,
            )),
        );
        if exists
            && row
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
        {
            open = Some(recent.path.clone());
        }
    }
    if let Some(path) = forget {
        app.settings.forget(&path);
        app.refresh_recent();
    }
    if let Some(path) = open {
        app.request_action(ProjectAction::Open(path));
    }
}

pub fn pick_folder(start: &std::path::Path) -> Option<std::path::PathBuf> {
    // The default folder may not exist yet; start at its closest existing parent.
    let start = start.ancestors().find(|p| p.is_dir());
    let mut dialog = rfd::FileDialog::new();
    if let Some(start) = start {
        dialog = dialog.set_directory(start);
    }
    dialog.pick_folder()
}

fn ago(time: SystemTime) -> String {
    let mins = time.elapsed().unwrap_or_default().as_secs() / 60;
    match mins {
        0 => "Edited just now".into(),
        1..=59 => format!("Edited {mins} min ago"),
        60..=1439 => format!("Edited {} h ago", mins / 60),
        1440..=10079 => format!("Edited {} d ago", mins / 1440),
        _ => chrono::DateTime::<chrono::Local>::from(time)
            .format("Edited %Y-%m-%d")
            .to_string(),
    }
}

enum Outcome {
    Keep,
    Close,
    /// Leave the current project safely, then run.
    Request(ProjectAction),
    /// Run now, discarding changes.
    Run(ProjectAction),
    /// Save, then run.
    SaveThen(ProjectAction),
    /// Continue past the export warning.
    Leave(ProjectAction),
}

pub fn show_dialog(ctx: &egui::Context, app: &mut RushCutApp) {
    let Some(mut dialog) = app.dialog.take() else {
        return;
    };
    let frame = egui::Frame::new()
        .fill(theme::BG_PANEL)
        .stroke(Stroke::new(1.0_f32, theme::BORDER_BRIGHT))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(20));
    if let Dialog::Options(form) = &mut dialog {
        form.listen(ctx, app);
    }
    let modal = egui::Modal::new(egui::Id::new("dialog"))
        .frame(frame)
        .show(ctx, |ui| match &mut dialog {
            Dialog::NewProject(form) => new_project(ui, app, form),
            Dialog::Options(form) => {
                set_dialog_width(ui, 520.0);
                if options_ui::show(ui, app, form) {
                    Outcome::Close
                } else {
                    Outcome::Keep
                }
            }
            Dialog::Unsaved(action) => confirm(
                ui,
                "Save changes?",
                &format!("\"{}\" has changes that are not saved.", app.project.name),
                &[
                    ("Save", Outcome::SaveThen(action.clone())),
                    ("Don't save", Outcome::Run(action.clone())),
                ],
            ),
            Dialog::Exporting(action) => confirm(
                ui,
                "Stop the export?",
                "A video is still being exported. Quitting now cancels it.",
                &[("Quit anyway", Outcome::Leave(action.clone()))],
            ),
        });
    let outcome = match modal.inner {
        Outcome::Keep if modal.should_close() => Outcome::Close,
        other => other,
    };
    match outcome {
        Outcome::Keep => app.dialog = Some(dialog),
        Outcome::Close => {}
        Outcome::Request(action) => app.request_action(action),
        Outcome::Run(action) => app.perform(action),
        Outcome::SaveThen(action) => {
            if app.save_project() {
                app.perform(action);
            }
        }
        Outcome::Leave(action) => app.leave_then(action),
    }
}

/// Dialogs also open over the narrow recording panel.
fn set_dialog_width(ui: &mut egui::Ui, wanted: f32) -> f32 {
    let width = wanted.min(ui.ctx().screen_rect().width() - 64.0);
    ui.set_width(width);
    width
}

fn confirm(
    ui: &mut egui::Ui,
    title: &str,
    body: &str,
    choices: &[(&str, Outcome)],
) -> Outcome {
    set_dialog_width(ui, 400.0);
    ui.heading(title);
    ui.add_space(4.0);
    ui.label(RichText::new(body).color(theme::TEXT_SECONDARY));
    ui.add_space(16.0);
    let mut out = Outcome::Keep;
    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
        for (i, (label, outcome)) in choices.iter().enumerate() {
            let button = if i == 0 {
                theme::filled_button(*label, theme::ACCENT_INDIGO)
            } else {
                egui::Button::new(*label)
            };
            if ui.add(button.min_size(Vec2::new(90.0, 32.0))).clicked() {
                out = match outcome {
                    Outcome::SaveThen(a) => Outcome::SaveThen(a.clone()),
                    Outcome::Leave(a) => Outcome::Leave(a.clone()),
                    Outcome::Run(a) => Outcome::Run(a.clone()),
                    Outcome::Request(a) => Outcome::Request(a.clone()),
                    Outcome::Keep | Outcome::Close => Outcome::Close,
                };
            }
        }
        if ui
            .add(egui::Button::new("Cancel").min_size(Vec2::new(90.0, 32.0)))
            .clicked()
        {
            out = Outcome::Close;
        }
    });
    out
}

fn new_project(ui: &mut egui::Ui, app: &mut RushCutApp, form: &mut NewProjectForm) -> Outcome {
    let width = set_dialog_width(ui, 500.0);
    ui.heading("New project");
    ui.add_space(10.0);

    let label = ui.label("Name");
    let name = ui
        .add(
            egui::TextEdit::singleline(&mut form.name)
                .desired_width(f32::INFINITY)
                .margin(Margin::symmetric(10, 7)),
        )
        .labelled_by(label.id);
    if !form.focused {
        form.focused = true;
        name.request_focus();
    }
    let mut changed = name.changed();
    let enter = name.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));

    ui.add_space(8.0);
    let label = ui.label("Save in");
    ui.horizontal(|ui| {
        let mut parent = form.parent.to_string_lossy().into_owned();
        let field = ui
            .add(
                egui::TextEdit::singleline(&mut parent)
                    .desired_width(ui.available_width() - 118.0)
                    .margin(Margin::symmetric(10, 7)),
            )
            .labelled_by(label.id);
        if field.changed() {
            form.parent = parent.into();
            changed = true;
        }
        if ui
            .add(egui::Button::new("Browse…").min_size(Vec2::new(90.0, 32.0)))
            .clicked()
        {
            if let Some(dir) = pick_folder(&form.parent) {
                form.parent = dir;
                changed = true;
            }
        }
    });
    if changed {
        form.validate();
    }

    ui.add_space(8.0);
    ui.label("Background");
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        let swatch = Vec2::new(1.0, 0.56) * ((width - 36.0) / 4.0).floor();
        for (label, style) in theme::canvas_presets() {
            let selected = form.canvas == style;
            if theme::canvas_swatch(ui, label, &style, selected, swatch).clicked() {
                form.canvas = style;
            }
        }
    });

    ui.add_space(12.0);
    match &form.check {
        Ok(path) => theme::hint(
            ui,
            format!(
                "Creates {} with the project, its recordings and its exports.",
                project_dir(path).display()
            ),
        ),
        Err(e) => {
            ui.label(RichText::new(e).size(12.5).color(theme::ACCENT_AMBER));
        }
    }
    ui.add_space(14.0);

    let mut out = Outcome::Keep;
    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
        let create = theme::filled_button("Create project", theme::ACCENT_INDIGO)
            .min_size(Vec2::new(130.0, 34.0));
        let clicked = ui.add_enabled(form.check.is_ok(), create).clicked();
        if form.check.is_ok() && (clicked || enter) {
            // Remember the chosen location for next time.
            if app.settings.projects_dir != form.parent {
                app.settings.projects_dir = form.parent.clone();
                app.settings.save();
            }
            out = Outcome::Request(ProjectAction::Create {
                name: form.name.clone(),
                parent: form.parent.clone(),
                canvas: form.canvas.clone(),
            });
        }
        if ui
            .add(egui::Button::new("Cancel").min_size(Vec2::new(90.0, 34.0)))
            .clicked()
        {
            out = Outcome::Close;
        }
    });
    out
}
