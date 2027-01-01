use egui::{
    Button, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Pos2,
    Rect, RichText, Stroke, Style, TextStyle, Theme, Vec2, Visuals,
};
use rushcut_core::{BackgroundStyle, CanvasStyle};
use std::sync::Arc;

// Core Obsidian Dark Studio Palette (Cap / Linear / DaVinci inspired)
pub const BG_BASE: Color32 = Color32::from_rgb(10, 12, 16);
pub const BG_PANEL: Color32 = Color32::from_rgb(15, 18, 25);
pub const BG_CARD: Color32 = Color32::from_rgb(22, 26, 36);
pub const BG_ELEVATED: Color32 = Color32::from_rgb(30, 35, 48);
pub const CONTROL: Color32 = Color32::from_rgb(46, 53, 72);
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(36, 42, 58);
pub const BORDER_BRIGHT: Color32 = Color32::from_rgb(64, 74, 98);

pub const ACCENT_INDIGO: Color32 = Color32::from_rgb(99, 102, 241);
pub const LINK: Color32 = Color32::from_rgb(150, 158, 255);
pub const ACCENT_RECORD: Color32 = Color32::from_rgb(239, 68, 68);
pub const ACCENT_EMERALD: Color32 = Color32::from_rgb(16, 185, 129);
pub const ACCENT_AMBER: Color32 = Color32::from_rgb(245, 158, 11);
pub const ACCENT_PURPLE: Color32 = Color32::from_rgb(139, 92, 246);
pub const ACCENT_ROSE: Color32 = Color32::from_rgb(236, 72, 153);
pub const ACCENT_CYAN: Color32 = Color32::from_rgb(6, 182, 212);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(241, 245, 249);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(176, 186, 204);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(118, 130, 152);

/// Font family for headings and primary actions.
pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

/// Uses the Windows UI fonts when present. The symbol font supplies icons that egui's
/// built-in fonts lack and would draw as empty boxes.
fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let windows = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    let dir = std::path::Path::new(&windows).join("Fonts");
    let mut add = |name: &str, file: &str| {
        let Ok(bytes) = std::fs::read(dir.join(file)) else {
            return false;
        };
        fonts
            .font_data
            .insert(name.into(), Arc::new(FontData::from_owned(bytes)));
        true
    };
    let regular = add("ui", "segoeui.ttf");
    let bold = add("ui-semibold", "seguisb.ttf");
    let symbols = add("ui-symbols", "seguisym.ttf");

    let proportional = fonts.families.entry(FontFamily::Proportional).or_default();
    if symbols {
        proportional.insert(0, "ui-symbols".into());
    }
    if regular {
        proportional.insert(0, "ui".into());
    }
    let mut heading = proportional.clone();
    if bold {
        heading.insert(0, "ui-semibold".into());
    }
    fonts.families.insert(semibold(), heading);
    if symbols {
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .push("ui-symbols".into());
    }
    ctx.set_fonts(fonts);
}

pub fn apply_studio_theme(ctx: &egui::Context) {
    install_fonts(ctx);
    let mut style = Style::default();
    let mut visuals = Visuals::dark();

    visuals.window_fill = BG_PANEL;
    visuals.panel_fill = BG_BASE;
    visuals.faint_bg_color = BG_CARD;
    visuals.extreme_bg_color = Color32::from_rgb(7, 9, 13);
    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.window_corner_radius = CornerRadius::same(10);

    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(99, 102, 241, 70);
    visuals.selection.stroke = Stroke::new(1.2_f32, ACCENT_INDIGO);

    visuals.widgets.noninteractive.bg_fill = BG_PANEL;
    visuals.widgets.noninteractive.weak_bg_fill = BG_PANEL;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_SECONDARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(5);

    // bg_fill: checkboxes, radios and slider rails. weak_bg_fill: buttons.
    visuals.widgets.inactive.bg_fill = CONTROL;
    visuals.widgets.inactive.weak_bg_fill = BG_ELEVATED;
    visuals.slider_trailing_fill = true;
    visuals.widgets.inactive.corner_radius = CornerRadius::same(5);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);

    visuals.widgets.hovered.bg_fill = BORDER_BRIGHT;
    visuals.widgets.hovered.weak_bg_fill = CONTROL;
    visuals.widgets.hovered.corner_radius = CornerRadius::same(5);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, BORDER_BRIGHT);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);

    visuals.widgets.active.bg_fill = ACCENT_INDIGO;
    visuals.widgets.active.weak_bg_fill = ACCENT_INDIGO;
    visuals.widgets.active.corner_radius = CornerRadius::same(5);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);

    visuals.widgets.open.bg_fill = BG_ELEVATED;
    visuals.widgets.open.corner_radius = CornerRadius::same(5);
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, ACCENT_INDIGO);

    style.visuals = visuals;
    style.spacing.item_spacing = Vec2::new(8.0, 7.0);
    style.spacing.button_padding = Vec2::new(12.0, 6.0);
    style.spacing.slider_width = 140.0;
    style.spacing.icon_width = 17.0;
    style.spacing.icon_width_inner = 10.0;
    style.spacing.interact_size = Vec2::new(36.0, 26.0);

    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(17.0, semibold()),
    );
    style.text_styles.insert(
        TextStyle::Body,
        FontId::new(13.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Button,
        FontId::new(13.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Small,
        FontId::new(11.5, FontFamily::Proportional),
    );

    // RushCut is always dark. Set both so a light system theme can't swap the style out.
    ctx.set_theme(Theme::Dark);
    ctx.set_style_of(Theme::Dark, style.clone());
    ctx.set_style_of(Theme::Light, style);
}

/// Renders an elevated dark studio card with subtle hairline border and padding.
pub fn studio_card(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui);
        });
}

pub fn section_label(ui: &mut egui::Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .family(semibold())
            .size(13.5)
            .color(TEXT_PRIMARY),
    );
}

/// Secondary explanatory text that wraps.
pub fn hint(ui: &mut egui::Ui, text: impl Into<String>) {
    ui.add(egui::Label::new(RichText::new(text).size(12.0).color(TEXT_MUTED)).wrap());
}

/// Filled button for the main action of a screen or dialog.
pub fn filled_button(text: impl Into<String>, fill: Color32) -> Button<'static> {
    Button::new(
        RichText::new(text)
            .family(semibold())
            .size(13.5)
            .color(Color32::WHITE),
    )
    .fill(fill)
    .stroke(Stroke::NONE)
    .corner_radius(CornerRadius::same(6))
}

/// Adds a button as wide as the available space, with centered text.
pub fn wide_button(ui: &mut egui::Ui, button: Button, height: f32) -> egui::Response {
    ui.add_sized(Vec2::new(ui.available_width(), height), button)
}

/// One of a row of mutually exclusive views.
pub fn tab_button(ui: &mut egui::Ui, label: &str, active: bool) -> egui::Response {
    let text = RichText::new(label).family(semibold()).color(if active {
        TEXT_PRIMARY
    } else {
        TEXT_MUTED
    });
    let fill = if active { BG_ELEVATED } else { Color32::TRANSPARENT };
    wide_button(ui, Button::new(text).fill(fill).stroke(Stroke::NONE), 32.0)
}

pub fn link(ui: &mut egui::Ui, text: impl Into<String>) -> egui::Response {
    ui.link(RichText::new(text).color(LINK))
}

pub fn background_colors(style: &CanvasStyle) -> (Color32, Color32) {
    let rgb = |c: [u8; 3]| Color32::from_rgb(c[0], c[1], c[2]);
    match style.background {
        BackgroundStyle::None => (Color32::from_rgb(12, 14, 18), Color32::from_rgb(12, 14, 18)),
        BackgroundStyle::Solid(c) => (rgb(c), rgb(c)),
        BackgroundStyle::Gradient {
            top_left,
            bottom_right,
        } => (rgb(top_left), rgb(bottom_right)),
    }
}

/// Miniature of a canvas style: its background with the framed video on top.
pub fn paint_canvas(painter: &egui::Painter, rect: Rect, style: &CanvasStyle) {
    let (a, b) = background_colors(style);
    let mid = a.lerp_to_gamma(b, 0.5);
    let mut mesh = egui::Mesh::default();
    for (pos, color) in [
        (rect.left_top(), a),
        (rect.right_top(), mid),
        (rect.right_bottom(), b),
        (rect.left_bottom(), mid),
    ] {
        mesh.colored_vertex(pos, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(mesh);

    let pad = rect.width() * (style.padding_px as f32 / 1920.0) * 2.2;
    painter.rect_filled(
        rect.shrink(pad),
        CornerRadius::same((style.corner_radius_px as f32 * 0.25) as u8),
        Color32::from_rgb(20, 24, 32),
    );
}

/// Selectable canvas preset swatch.
pub fn canvas_swatch(
    ui: &mut egui::Ui,
    label: &str,
    style: &CanvasStyle,
    selected: bool,
    size: Vec2,
) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(size + Vec2::new(0.0, 18.0), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, selected, label)
    });
    let swatch = Rect::from_min_size(rect.min, size);
    paint_canvas(ui.painter(), swatch, style);
    let stroke = if selected {
        Stroke::new(2.0_f32, ACCENT_INDIGO)
    } else if response.hovered() || response.has_focus() {
        Stroke::new(1.0_f32, TEXT_SECONDARY)
    } else {
        Stroke::new(1.0_f32, BORDER_SUBTLE)
    };
    ui.painter()
        .rect_stroke(swatch, CornerRadius::same(3), stroke, egui::StrokeKind::Outside);
    ui.painter().text(
        Pos2::new(swatch.center().x, swatch.max.y + 4.0),
        egui::Align2::CENTER_TOP,
        label,
        FontId::proportional(11.5),
        if selected { TEXT_PRIMARY } else { TEXT_MUTED },
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn canvas_presets() -> [(&'static str, CanvasStyle); 4] {
    [
        ("Midnight", CanvasStyle::midnight_indigo()),
        ("Sunset", CanvasStyle::sunset_coral()),
        ("Emerald", CanvasStyle::emerald_studio()),
        ("None", CanvasStyle::full_bleed()),
    ]
}

/// Custom-painted smooth segmented VU meter bar.
pub fn vu_meter(ui: &mut egui::Ui, level: f32, active_color: Color32, width: f32) {
    let height = 7.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(4), BG_BASE);
    painter.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0_f32, BORDER_SUBTLE),
        egui::StrokeKind::Inside,
    );

    let clamped = level.clamp(0.0, 1.0);
    if clamped > 0.005 {
        let fill_w = (rect.width() * clamped).max(4.0);
        let fill_rect = Rect::from_min_size(rect.min, Vec2::new(fill_w, rect.height()));
        let col = if clamped > 0.88 {
            ACCENT_RECORD
        } else {
            active_color
        };
        painter.rect_filled(fill_rect, CornerRadius::same(4), col);
    }
}
