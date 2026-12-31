use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Rect, RichText, Stroke, Style, TextStyle, Vec2, Visuals};

// Core Obsidian Dark Studio Palette (Cap / Linear / DaVinci inspired)
pub const BG_BASE: Color32 = Color32::from_rgb(10, 12, 16);
pub const BG_PANEL: Color32 = Color32::from_rgb(15, 18, 25);
pub const BG_CARD: Color32 = Color32::from_rgb(22, 26, 36);
pub const BG_ELEVATED: Color32 = Color32::from_rgb(30, 35, 48);
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(36, 42, 58);
pub const BORDER_BRIGHT: Color32 = Color32::from_rgb(64, 74, 98);

pub const ACCENT_INDIGO: Color32 = Color32::from_rgb(99, 102, 241);
pub const ACCENT_RECORD: Color32 = Color32::from_rgb(239, 68, 68);
pub const ACCENT_EMERALD: Color32 = Color32::from_rgb(16, 185, 129);
pub const ACCENT_AMBER: Color32 = Color32::from_rgb(245, 158, 11);
pub const ACCENT_PURPLE: Color32 = Color32::from_rgb(139, 92, 246);
pub const ACCENT_ROSE: Color32 = Color32::from_rgb(236, 72, 153);
pub const ACCENT_CYAN: Color32 = Color32::from_rgb(6, 182, 212);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(241, 245, 249);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(176, 186, 204);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(118, 130, 152);

pub fn apply_studio_theme(ctx: &egui::Context) {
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
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(7);

    visuals.widgets.inactive.bg_fill = BG_CARD;
    visuals.widgets.inactive.weak_bg_fill = BG_CARD;
    visuals.widgets.inactive.corner_radius = CornerRadius::same(7);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);

    visuals.widgets.hovered.bg_fill = BG_ELEVATED;
    visuals.widgets.hovered.weak_bg_fill = BG_ELEVATED;
    visuals.widgets.hovered.corner_radius = CornerRadius::same(7);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, BORDER_BRIGHT);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);

    visuals.widgets.active.bg_fill = ACCENT_INDIGO;
    visuals.widgets.active.weak_bg_fill = ACCENT_INDIGO;
    visuals.widgets.active.corner_radius = CornerRadius::same(7);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);

    visuals.widgets.open.bg_fill = BG_ELEVATED;
    visuals.widgets.open.corner_radius = CornerRadius::same(7);
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, ACCENT_INDIGO);

    style.visuals = visuals;
    style.spacing.item_spacing = Vec2::new(8.0, 7.0);
    style.spacing.button_padding = Vec2::new(12.0, 6.0);
    style.spacing.slider_width = 140.0;
    style.spacing.interact_size = Vec2::new(36.0, 26.0);

    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(15.5, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Body,
        FontId::new(13.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Button,
        FontId::new(12.5, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Small,
        FontId::new(11.5, FontFamily::Proportional),
    );

    ctx.set_style(style);
}

/// Renders an elevated dark studio card with subtle hairline border and padding.
pub fn studio_card(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(12))
        .show(ui, add_contents);
}

/// Uppercase muted section label for clean pro-studio hierarchy.
pub fn section_label(ui: &mut egui::Ui, text: &str) {
    ui.label(
        RichText::new(text.to_uppercase())
            .size(10.5)
            .strong()
            .color(TEXT_MUTED),
    );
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
