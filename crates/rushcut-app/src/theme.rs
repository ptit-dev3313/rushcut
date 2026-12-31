use egui::{Color32, CornerRadius, Stroke, Style, Visuals};

pub const BG_BASE: Color32 = Color32::from_rgb(13, 15, 21);
pub const BG_PANEL: Color32 = Color32::from_rgb(20, 23, 32);
pub const BG_CARD: Color32 = Color32::from_rgb(28, 32, 44);
pub const ACCENT_INDIGO: Color32 = Color32::from_rgb(99, 102, 241);
pub const ACCENT_RECORD: Color32 = Color32::from_rgb(239, 68, 68);
pub const ACCENT_EMERALD: Color32 = Color32::from_rgb(16, 185, 129);
pub const ACCENT_AMBER: Color32 = Color32::from_rgb(245, 158, 11);
pub const ACCENT_PURPLE: Color32 = Color32::from_rgb(168, 85, 247);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(148, 163, 184);

pub fn apply_studio_theme(ctx: &egui::Context) {
    let mut style = Style::default();
    let mut visuals = Visuals::dark();

    visuals.window_fill = BG_PANEL;
    visuals.panel_fill = BG_BASE;
    visuals.faint_bg_color = BG_CARD;
    visuals.extreme_bg_color = Color32::from_rgb(9, 11, 16);

    visuals.selection.bg_fill = ACCENT_INDIGO;
    visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);

    visuals.widgets.inactive.bg_fill = BG_CARD;
    visuals.widgets.inactive.weak_bg_fill = BG_CARD;
    visuals.widgets.inactive.corner_radius = CornerRadius::same(6);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(45, 52, 70));

    visuals.widgets.hovered.bg_fill = Color32::from_rgb(40, 46, 64);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(6);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT_INDIGO);

    visuals.widgets.active.bg_fill = ACCENT_INDIGO;
    visuals.widgets.active.corner_radius = CornerRadius::same(6);

    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 6.0);
    ctx.set_style(style);
}
