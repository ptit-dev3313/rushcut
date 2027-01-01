use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum BackgroundStyle {
    None,
    Solid([u8; 3]),
    Gradient {
        top_left: [u8; 3],
        bottom_right: [u8; 3],
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CanvasStyle {
    pub background: BackgroundStyle,
    pub padding_px: u32,
    pub corner_radius_px: u32,
    pub shadow_enabled: bool,
    pub cursor_highlight: bool,
    pub click_ripples: bool,
}

impl Default for CanvasStyle {
    fn default() -> Self {
        Self::midnight_indigo()
    }
}

impl CanvasStyle {
    pub fn midnight_indigo() -> Self {
        Self {
            background: BackgroundStyle::Gradient {
                top_left: [24, 28, 58],
                bottom_right: [76, 36, 118],
            },
            padding_px: 44,
            corner_radius_px: 18,
            shadow_enabled: true,
            cursor_highlight: true,
            click_ripples: true,
        }
    }

    pub fn sunset_coral() -> Self {
        Self {
            background: BackgroundStyle::Gradient {
                top_left: [232, 93, 117],
                bottom_right: [249, 178, 92],
            },
            padding_px: 48,
            corner_radius_px: 20,
            shadow_enabled: true,
            cursor_highlight: true,
            click_ripples: true,
        }
    }

    pub fn emerald_studio() -> Self {
        Self {
            background: BackgroundStyle::Gradient {
                top_left: [14, 52, 64],
                bottom_right: [22, 128, 108],
            },
            padding_px: 44,
            corner_radius_px: 18,
            shadow_enabled: true,
            cursor_highlight: true,
            click_ripples: true,
        }
    }

    pub fn full_bleed() -> Self {
        Self {
            background: BackgroundStyle::None,
            padding_px: 0,
            corner_radius_px: 0,
            shadow_enabled: false,
            cursor_highlight: false,
            click_ripples: false,
        }
    }
}
