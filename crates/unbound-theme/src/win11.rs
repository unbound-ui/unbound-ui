use unbound_math::color::{Color, Oklch};

use crate::{Palette, ThemeKind, Token};

#[deprecated(note = "use unbound_theme::CornerRole and CornerContext instead")]
pub const ITEM_SELECTED_CORNER_RADIUS: f32 = crate::corner::CornerRole::ItemSelected.base_radius();

fn c(r: u8, g: u8, b: u8, a: u8) -> Color {
    Color::from_srgb8(r, g, b, a)
}

pub(crate) fn veil(alpha: u8) -> u8 {
    const BASE: f32 = 32.0;
    let base_linear = unbound_math::color::srgb_to_linear(BASE / 255.0);
    let target = BASE + (255.0 - BASE) * (f32::from(alpha) / 255.0);
    let target_linear = unbound_math::color::srgb_to_linear(target / 255.0);
    let linear = ((target_linear - base_linear) / (1.0 - base_linear)).clamp(0.0, 1.0);
    (linear * 255.0).round() as u8
}

fn dark_black_veil(alpha: u8) -> u8 {
    const BASE: f32 = 32.0;
    let base_linear = unbound_math::color::srgb_to_linear(BASE / 255.0);
    let target = BASE * (1.0 - f32::from(alpha) / 255.0);
    let target_linear = unbound_math::color::srgb_to_linear(target / 255.0);
    let linear = ((base_linear - target_linear) / base_linear).clamp(0.0, 1.0);
    (linear * 255.0).round() as u8
}

pub(crate) fn apply_transparent_mica_srgb_calibration(kind: ThemeKind, entries: &mut [Color]) {
    match kind {
        ThemeKind::Dark => {
            entries[Token::PILL_INPUT_FILL.index()] = c(255, 255, 255, 14);
            entries[Token::CHROME_SURFACE.index()] = c(255, 255, 255, 20);
            entries[Token::ITEM_SELECTED_BG.index()] = c(255, 255, 255, 28);
            entries[Token::ITEM_SELECTED_BORDER.index()] = c(255, 255, 255, 110);
            entries[Token::FLYOUT_STROKE.index()] = c(255, 255, 255, 18);
            entries[Token::SURFACE_TOP_HIGHLIGHT.index()] = c(255, 255, 255, 20);
            entries[Token::DIVIDER.index()] = c(255, 255, 255, 14);
            entries[Token::CARD_BORDER_HOVER.index()] = c(255, 255, 255, 18);
            entries[Token::CARD_BORDER_HOVER_TOP.index()] = c(255, 255, 255, 24);
            entries[Token::CARD_BORDER_HOVER_BOTTOM.index()] = c(255, 255, 255, 18);
            entries[Token::INFO_SOFT.index()] = c(255, 255, 255, 10);
            entries[Token::HOVER.index()] = c(255, 255, 255, 15);
            entries[Token::PRESSED.index()] = c(255, 255, 255, 10);
            entries[Token::DISABLED.index()] = c(255, 255, 255, 15);
            entries[Token::CONTROL_TRACK_STROKE.index()] = c(255, 255, 255, 139);
            entries[Token::SCROLLBAR_THUMB.index()] = c(255, 255, 255, 139);
            entries[Token::SWITCH_THUMB_OFF.index()] = c(255, 255, 255, 197);
            entries[Token::CONTROL_HOVER.index()] = c(255, 255, 255, 26);
            entries[Token::CONTROL_PRESSED.index()] = c(0, 0, 0, 16);
            entries[Token::CONTROL_DISABLED_BORDER.index()] = c(255, 255, 255, 10);
            entries[Token::NAV_HOVER.index()] = c(255, 255, 255, 15);
            entries[Token::NAV_SELECTED.index()] = c(255, 255, 255, 14);
            entries[Token::CARD_BG.index()] = c(255, 255, 255, 13);
            entries[Token::CARD_BG_HOVER.index()] = c(255, 255, 255, 20);
            entries[Token::CARD_BG_PRESSED.index()] = c(255, 255, 255, 8);
            entries[Token::EXPANDER_CONTENT_BG.index()] = c(255, 255, 255, 8);
            entries[Token::NAV_CONTENT_BG.index()] = c(255, 255, 255, 6);
            entries[Token::CONTROL_STROKE_SUBTLE.index()] = c(255, 255, 255, 18);
            entries[Token::INPUT_BG.index()] = c(255, 255, 255, 12);
            entries[Token::CONTROL_FILL.index()] = c(255, 255, 255, 19);
            entries[Token::CONTROL_STROKE.index()] = c(255, 255, 255, 24);
            entries[Token::INPUT_BORDER_HOVER.index()] = c(255, 255, 255, 51);
            entries[Token::GRID.index()] = c(255, 255, 255, 30);
            entries[Token::GRID_DOT.index()] = c(255, 255, 255, 30);
        }
        ThemeKind::Light => {
            entries[Token::ITEM_SELECTED_BG.index()] = c(0, 0, 0, 16);
            entries[Token::ITEM_SELECTED_BORDER.index()] = c(0, 0, 0, 96);
            entries[Token::DIVIDER.index()] = c(0, 0, 0, 18);
            entries[Token::CARD_BORDER.index()] = c(0, 0, 0, 15);
            entries[Token::CARD_BORDER_HOVER.index()] = c(0, 0, 0, 15);
            entries[Token::CARD_BORDER_HOVER_TOP.index()] = c(0, 0, 0, 15);
            entries[Token::CARD_BORDER_HOVER_BOTTOM.index()] = c(0, 0, 0, 41);
            entries[Token::HOVER.index()] = c(0, 0, 0, 9);
            entries[Token::PRESSED.index()] = c(0, 0, 0, 6);
            entries[Token::DISABLED.index()] = c(0, 0, 0, 12);
            entries[Token::CONTROL_TRACK_STROKE.index()] = c(0, 0, 0, 114);
            entries[Token::SWITCH_THUMB_OFF.index()] = c(0, 0, 0, 158);
            entries[Token::CONTROL_DISABLED_BORDER.index()] = c(0, 0, 0, 12);
            entries[Token::NAV_HOVER.index()] = c(0, 0, 0, 8);
            entries[Token::NAV_SELECTED.index()] = c(0, 0, 0, 9);
            entries[Token::NAV_CONTENT_STROKE.index()] = c(0, 0, 0, 15);
            entries[Token::CONTROL_STROKE_SUBTLE.index()] = c(0, 0, 0, 15);
            entries[Token::CONTROL_STROKE.index()] = c(0, 0, 0, 15);
            entries[Token::INPUT_BORDER_HOVER.index()] = c(26, 26, 26, 90);
        }
        ThemeKind::HighContrast => {}
    }
}

fn light_base_veil(alpha: u8) -> u8 {
    const BASE: f32 = 243.0;
    let base_linear = unbound_math::color::srgb_to_linear(BASE / 255.0);
    let target = BASE * (1.0 - f32::from(alpha) / 255.0);
    let target_linear = unbound_math::color::srgb_to_linear(target / 255.0);
    let linear = ((base_linear - target_linear) / base_linear).clamp(0.0, 1.0);
    (linear * 255.0).round() as u8
}

#[must_use]
pub fn dark() -> Palette {
    dark_ref().clone()
}

pub(crate) fn dark_ref() -> &'static Palette {
    static DARK: std::sync::OnceLock<Palette> = std::sync::OnceLock::new();
    DARK.get_or_init(build_dark)
}

fn build_dark() -> Palette {
    let mut entries: Vec<(Token, Color)> = vec![
        (Token::SURFACE, c(32, 32, 32, 255)),
        (Token::SURFACE_RAISED, c(43, 43, 43, 255)),
        (Token::SURFACE_SUNKEN, c(26, 26, 26, 255)),
        (Token::WORKSPACE_SURFACE, c(25, 25, 25, 255)),
        (Token::STATUS_BAR_SURFACE, c(28, 28, 28, 255)),
        (Token::PILL_INPUT_FILL, c(255, 255, 255, veil(14))),
        (Token::CHROME_SURFACE, c(255, 255, 255, veil(20))),
        (Token::ITEM_SELECTED_BG, c(255, 255, 255, veil(28))),
        (Token::ITEM_SELECTED_BORDER, c(255, 255, 255, veil(110))),
        (Token::WORKSPACE_NESTED_BG_1, c(31, 31, 31, 255)),
        (Token::WORKSPACE_NESTED_BG_2, c(37, 37, 37, 255)),
        (Token::WORKSPACE_NESTED_BG_3, c(44, 44, 44, 255)),
        (Token::WORKSPACE_NESTED_BORDER_1, c(56, 56, 56, 255)),
        (Token::WORKSPACE_NESTED_BORDER_2, c(72, 72, 72, 255)),
        (Token::WORKSPACE_NESTED_BORDER_3, c(92, 92, 92, 255)),
        (Token::WORKSPACE_PANE_FOCUS_BORDER, c(96, 205, 255, 160)),
        (Token::ACRYLIC_TINT_TRANSIENT, c(44, 44, 44, 255)),
        (Token::ACRYLIC_FALLBACK, c(44, 44, 44, 255)),
        (Token::FLYOUT_STROKE, c(255, 255, 255, veil(18))),
        (Token::SURFACE_TOP_HIGHLIGHT, c(255, 255, 255, veil(20))),
        (Token::CAPTION_CLOSE_HOVER, c(196, 43, 28, 255)),
        (Token::CAPTION_CLOSE_PRESSED, c(178, 42, 26, 255)),
        (Token::ON_CAPTION_CLOSE, c(255, 255, 255, 255)),
        (Token::ON_SURFACE, c(255, 255, 255, 255)),
        (Token::ON_SURFACE_MUTED, c(197, 197, 197, 255)),
        (Token::TEXT_PRIMARY, c(255, 255, 255, 255)),
        (Token::TEXT_SECONDARY, c(197, 197, 197, 255)),
        (Token::TEXT_DISABLED, c(255, 255, 255, 42)),
        (Token::OUTLINE, c(58, 58, 58, 255)),
        (Token::OUTLINE_STRONG, c(92, 92, 92, 255)),
        (Token::DIVIDER, c(255, 255, 255, veil(14))),
        (Token::SETTINGS_CARD_DIVIDER, c(29, 29, 29, 255)),
        (Token::CARD_BORDER, c(0, 0, 0, 38)),
        (Token::CARD_BORDER_HOVER, c(255, 255, 255, veil(18))),
        (Token::CARD_BORDER_HOVER_TOP, c(255, 255, 255, veil(24))),
        (Token::CARD_BORDER_HOVER_BOTTOM, c(255, 255, 255, veil(18))),
        (Token::ERROR, c(255, 153, 164, 255)),
        (Token::ON_ERROR, c(0, 0, 0, 255)),
        (Token::WARNING, c(252, 225, 0, 255)),
        (Token::SUCCESS, c(108, 203, 95, 255)),
        (Token::INFO, c(96, 205, 255, 255)),
        (Token::ERROR_SOFT, c(58, 34, 36, 255)),
        (Token::WARNING_SOFT, c(51, 41, 12, 255)),
        (Token::SUCCESS_SOFT, c(35, 43, 30, 255)),
        (Token::INFO_SOFT, c(255, 255, 255, veil(10))),
        (Token::SHADOW, c(0, 0, 0, 140)),
        (Token::SCRIM, c(0, 0, 0, 128)),
        (Token::PRIMARY, c(76, 194, 255, 255)),
        (Token::ON_PRIMARY, c(0, 0, 0, 255)),
        (Token::PRIMARY_HOVER, c(71, 178, 233, 255)),
        (Token::PRIMARY_PRESSED, c(67, 161, 210, 255)),
        (Token::PRIMARY_SOFT, c(10, 46, 66, 255)),
        (Token::ACCENT, c(153, 235, 255, 255)),
        (Token::ON_ACCENT, c(0, 20, 32, 255)),
        (Token::ACCENT_SOFT, c(10, 46, 66, 255)),
        (Token::SECONDARY, c(153, 235, 255, 255)),
        (Token::SECONDARY_SOFT, c(27, 42, 51, 255)),
        (Token::FOCUS_RING, c(255, 255, 255, 255)),
        (Token::FOCUS_RING_INNER, c(0, 0, 0, 0xB3)),
        (Token::INDETERMINATE_FILL, c(96, 205, 255, 255)),
        (Token::PREEDIT_UNDERLINE, c(96, 205, 255, 255)),
        (Token::SELECTION, c(96, 205, 255, 90)),
        (Token::ON_SELECTION, c(255, 255, 255, 255)),
        (Token::HOVER, c(255, 255, 255, veil(15))),
        (Token::PRESSED, c(255, 255, 255, veil(10))),
        (Token::DISABLED, c(255, 255, 255, veil(15))),
        (Token::ON_DISABLED, c(255, 255, 255, 42)),
        (Token::CONTROL_TRACK, c(154, 154, 154, 255)),
        (Token::CONTROL_TRACK_STROKE, c(255, 255, 255, veil(139))),
        (Token::SCROLLBAR_THUMB, c(255, 255, 255, veil(139))),
        (Token::CONTROL_THUMB_ON, c(0, 0, 0, 255)),
        (Token::SWITCH_THUMB_OFF, c(255, 255, 255, veil(197))),
        (Token::CONTROL_THUMB, c(255, 255, 255, 255)),
        (Token::CONTROL_HOVER, c(255, 255, 255, veil(26))),
        (Token::CONTROL_PRESSED, c(0, 0, 0, dark_black_veil(16))),
        (Token::CONTROL_DISABLED_BG, c(42, 42, 42, 255)),
        (Token::CONTROL_DISABLED_BORDER, c(255, 255, 255, veil(10))),
        (Token::CONTROL_DISABLED_THUMB, c(116, 116, 116, 255)),
        (Token::CONTROL_ALT_FILL_SECONDARY, c(39, 39, 39, 255)),
        (Token::CONTROL_ALT_FILL_DISABLED, c(36, 36, 36, 255)),
        (Token::CONTROL_STRONG_STROKE_DISABLED, c(67, 67, 67, 255)),
        (Token::SLIDER_TRACK_DISABLED, c(87, 87, 87, 255)),
        (Token::SLIDER_FILL_DISABLED, c(113, 113, 113, 255)),
        (Token::SLIDER_THUMB_DISABLED, c(98, 98, 98, 255)),
        (Token::SLIDER_THUMB_DISK, c(69, 69, 69, 255)),
        (Token::HEADER_BG, c(32, 32, 32, 0)),
        (Token::NAV_BG, c(32, 32, 32, 0)),
        (Token::NAV_HOVER, c(255, 255, 255, veil(15))),
        (Token::NAV_SELECTED, c(255, 255, 255, 3)),
        (Token::NAV_TEXT, c(255, 255, 255, 255)),
        (Token::NAV_TEXT_MUTED, c(197, 197, 197, 255)),
        (Token::CARD_BG, c(235, 235, 235, 3)),
        (Token::CARD_BG_HOVER, c(240, 240, 240, 5)),
        (Token::CARD_BG_PRESSED, c(225, 225, 225, 2)),
        (Token::EXPANDER_CONTENT_BG, c(215, 215, 215, 2)),
        (Token::NAV_CONTENT_BG, c(255, 255, 255, veil(6))),
        (Token::NAV_CONTENT_STROKE, c(0, 0, 0, 38)),
        (Token::CONTROL_STROKE_SUBTLE, c(255, 255, 255, veil(18))),
        (Token::OVERLAY_BG, c(44, 44, 44, 255)),
        (Token::HUD_BG, c(44, 44, 44, 240)),
        (Token::HUD_TEXT, c(255, 255, 255, 255)),
        (Token::INPUT_BG, c(255, 255, 255, veil(12))),
        (Token::CONTROL_FILL, c(255, 255, 255, veil(19))),
        (Token::CONTROL_STROKE, c(255, 255, 255, veil(24))),
        (Token::CONTROL_STROKE_SECONDARY, c(0, 0, 0, 44)),
        (Token::CONTROL_STROKE_STRONG, c(255, 255, 255, 76)),
        (Token::INPUT_BORDER_HOVER, c(255, 255, 255, veil(51))),
        (Token::INPUT_BORDER_ERROR, c(255, 153, 164, 255)),
        (Token::INPUT_BORDER_WARNING, c(252, 225, 0, 255)),
        (Token::SUBMENU_ARROW, c(197, 197, 197, 255)),
        (Token::CODE_BG, c(26, 26, 26, 255)),
        (Token::CODE_TEXT, c(214, 214, 214, 255)),
        (Token::CANVAS_BACKDROP, c(26, 26, 26, 255)),
        (Token::CANVAS_NODE, c(43, 43, 43, 255)),
        (Token::CANVAS_NODE_SELECTED, c(96, 205, 255, 255)),
        (Token::SNAP_GUIDE, c(255, 153, 164, 255)),
        (Token::GRID, c(255, 255, 255, veil(30))),
        (Token::GRID_DOT, c(255, 255, 255, veil(30))),
        (Token::HERO_START, c(96, 205, 255, 255)),
        (Token::HERO_END, c(120, 150, 255, 255)),
        (Token::ON_HERO, c(0, 20, 32, 255)),
        (Token::HERO_SCRIM, c(0, 0, 0, 180)),
        (Token::ANSI_BLACK, c(118, 118, 118, 255)),
        (Token::ANSI_RED, c(231, 72, 86, 255)),
        (Token::ANSI_GREEN, c(22, 198, 12, 255)),
        (Token::ANSI_YELLOW, c(249, 241, 165, 255)),
        (Token::ANSI_BLUE, c(59, 120, 255, 255)),
        (Token::ANSI_MAGENTA, c(180, 0, 158, 255)),
        (Token::ANSI_CYAN, c(97, 214, 214, 255)),
        (Token::ANSI_WHITE, c(204, 204, 204, 255)),
        (Token::ANSI_BRIGHT_BLACK, c(140, 140, 140, 255)),
        (Token::ANSI_BRIGHT_RED, c(255, 107, 122, 255)),
        (Token::ANSI_BRIGHT_GREEN, c(78, 201, 78, 255)),
        (Token::ANSI_BRIGHT_YELLOW, c(252, 225, 0, 255)),
        (Token::ANSI_BRIGHT_BLUE, c(96, 205, 255, 255)),
        (Token::ANSI_BRIGHT_MAGENTA, c(216, 132, 232, 255)),
        (Token::ANSI_BRIGHT_CYAN, c(122, 232, 232, 255)),
        (Token::ANSI_BRIGHT_WHITE, c(242, 242, 242, 255)),
        (Token::ICON_PRIMARY, c(255, 255, 255, 255)),
        (Token::ICON_SECONDARY, c(197, 197, 197, 255)),
        (Token::ICON_ACCENT, c(153, 235, 255, 255)),
        (Token::ICON_ACCENT_SOFT, c(96, 205, 255, 72)),
        (Token::SKELETON_BASE, c(46, 46, 46, 255)),
        (Token::SKELETON_SHIMMER, c(62, 62, 62, 255)),
        (Token::DAG_LANE_0, c(102, 178, 255, 255)),
        (Token::DAG_LANE_1, c(78, 206, 196, 255)),
        (Token::DAG_LANE_2, c(240, 172, 84, 255)),
        (Token::DAG_LANE_3, c(192, 146, 242, 255)),
        (Token::DAG_LANE_4, c(104, 206, 136, 255)),
        (Token::DAG_LANE_5, c(242, 128, 168, 255)),
        (Token::DAG_LANE_6, c(144, 164, 248, 255)),
        (Token::DAG_LANE_7, c(244, 142, 110, 255)),
    ];
    entries.extend(swatch_ramp(true));
    Palette::new(ThemeKind::Dark, &entries)
}

#[must_use]
pub fn light() -> Palette {
    light_ref().clone()
}

pub(crate) fn light_ref() -> &'static Palette {
    static LIGHT: std::sync::OnceLock<Palette> = std::sync::OnceLock::new();
    LIGHT.get_or_init(build_light)
}

fn build_light() -> Palette {
    let mut entries: Vec<(Token, Color)> = vec![
        (Token::SURFACE, c(243, 243, 243, 255)),
        (Token::SURFACE_RAISED, c(255, 255, 255, 255)),
        (Token::SURFACE_SUNKEN, c(233, 233, 233, 255)),
        (Token::WORKSPACE_SURFACE, c(255, 255, 255, 255)),
        (Token::STATUS_BAR_SURFACE, c(243, 243, 243, 255)),
        (Token::PILL_INPUT_FILL, c(255, 255, 255, 204)),
        (Token::CHROME_SURFACE, c(255, 255, 255, 179)),
        (Token::ITEM_SELECTED_BG, c(0, 0, 0, light_base_veil(16))),
        (Token::ITEM_SELECTED_BORDER, c(0, 0, 0, light_base_veil(96))),
        (Token::WORKSPACE_NESTED_BG_1, c(247, 247, 247, 255)),
        (Token::WORKSPACE_NESTED_BG_2, c(239, 239, 239, 255)),
        (Token::WORKSPACE_NESTED_BG_3, c(230, 230, 230, 255)),
        (Token::WORKSPACE_NESTED_BORDER_1, c(218, 218, 218, 255)),
        (Token::WORKSPACE_NESTED_BORDER_2, c(196, 196, 196, 255)),
        (Token::WORKSPACE_NESTED_BORDER_3, c(172, 172, 172, 255)),
        (Token::WORKSPACE_PANE_FOCUS_BORDER, c(0, 95, 184, 150)),
        (Token::ACRYLIC_TINT_TRANSIENT, c(252, 252, 252, 255)),
        (Token::ACRYLIC_FALLBACK, c(249, 249, 249, 255)),
        (Token::FLYOUT_STROKE, c(0, 0, 0, 15)),
        (Token::SURFACE_TOP_HIGHLIGHT, c(255, 255, 255, 178)),
        (Token::CAPTION_CLOSE_HOVER, c(196, 43, 28, 255)),
        (Token::CAPTION_CLOSE_PRESSED, c(178, 42, 26, 255)),
        (Token::ON_CAPTION_CLOSE, c(255, 255, 255, 255)),
        (Token::ON_SURFACE, c(26, 26, 26, 255)),
        (Token::ON_SURFACE_MUTED, c(92, 92, 92, 255)),
        (Token::TEXT_PRIMARY, c(26, 26, 26, 255)),
        (Token::TEXT_SECONDARY, c(92, 92, 92, 255)),
        (Token::TEXT_DISABLED, c(26, 26, 26, 164)),
        (Token::OUTLINE, c(209, 209, 209, 255)),
        (Token::OUTLINE_STRONG, c(134, 134, 134, 255)),
        (Token::DIVIDER, c(0, 0, 0, light_base_veil(18))),
        (Token::SETTINGS_CARD_DIVIDER, c(229, 229, 229, 255)),
        (Token::CARD_BORDER, c(0, 0, 0, light_base_veil(15))),
        (Token::CARD_BORDER_HOVER, c(0, 0, 0, light_base_veil(15))),
        (
            Token::CARD_BORDER_HOVER_TOP,
            c(0, 0, 0, light_base_veil(15)),
        ),
        (
            Token::CARD_BORDER_HOVER_BOTTOM,
            c(0, 0, 0, light_base_veil(41)),
        ),
        (Token::ERROR, c(196, 43, 28, 255)),
        (Token::ON_ERROR, c(255, 255, 255, 255)),
        (Token::WARNING, c(157, 93, 0, 255)),
        (Token::SUCCESS, c(15, 123, 15, 255)),
        (Token::INFO, c(0, 95, 184, 255)),
        (Token::ERROR_SOFT, c(253, 231, 233, 255)),
        (Token::WARNING_SOFT, c(252, 240, 214, 255)),
        (Token::SUCCESS_SOFT, c(223, 246, 221, 255)),
        (Token::INFO_SOFT, c(244, 244, 244, 255)),
        (Token::SHADOW, c(0, 0, 0, 36)),
        (Token::SCRIM, c(0, 0, 0, 90)),
        (Token::PRIMARY, c(0, 103, 192, 255)),
        (Token::ON_PRIMARY, c(255, 255, 255, 255)),
        (Token::PRIMARY_HOVER, c(24, 117, 197, 255)),
        (Token::PRIMARY_PRESSED, c(49, 131, 203, 255)),
        (Token::PRIMARY_SOFT, c(219, 235, 250, 255)),
        (Token::ACCENT, c(0, 103, 192, 255)),
        (Token::ON_ACCENT, c(255, 255, 255, 255)),
        (Token::ACCENT_SOFT, c(232, 240, 250, 255)),
        (Token::SECONDARY, c(0, 103, 192, 255)),
        (Token::SECONDARY_SOFT, c(232, 240, 250, 255)),
        (Token::FOCUS_RING, c(0, 0, 0, 0xE4)),
        (Token::FOCUS_RING_INNER, c(255, 255, 255, 0xB3)),
        (Token::INDETERMINATE_FILL, c(0, 95, 184, 255)),
        (Token::PREEDIT_UNDERLINE, c(0, 95, 184, 255)),
        (Token::SELECTION, c(0, 95, 184, 64)),
        (Token::ON_SELECTION, c(255, 255, 255, 255)),
        (Token::HOVER, c(0, 0, 0, light_base_veil(9))),
        (Token::PRESSED, c(0, 0, 0, light_base_veil(6))),
        (Token::DISABLED, c(0, 0, 0, light_base_veil(12))),
        (Token::ON_DISABLED, c(26, 26, 26, 164)),
        (Token::CONTROL_TRACK, c(138, 138, 138, 255)),
        (
            Token::CONTROL_TRACK_STROKE,
            c(0, 0, 0, light_base_veil(114)),
        ),
        (Token::SCROLLBAR_THUMB, c(134, 134, 134, 255)),
        (Token::CONTROL_THUMB_ON, c(255, 255, 255, 255)),
        (Token::SWITCH_THUMB_OFF, c(0, 0, 0, light_base_veil(158))),
        (Token::CONTROL_THUMB, c(255, 255, 255, 255)),
        (Token::CONTROL_HOVER, c(249, 249, 249, 128)),
        (Token::CONTROL_PRESSED, c(245, 245, 245, 128)),
        (Token::CONTROL_DISABLED_BG, c(245, 245, 245, 255)),
        (
            Token::CONTROL_DISABLED_BORDER,
            c(0, 0, 0, light_base_veil(12)),
        ),
        (Token::CONTROL_DISABLED_THUMB, c(153, 153, 153, 255)),
        (Token::CONTROL_ALT_FILL_SECONDARY, c(245, 245, 245, 255)),
        (Token::CONTROL_ALT_FILL_DISABLED, c(240, 240, 240, 255)),
        (Token::CONTROL_STRONG_STROKE_DISABLED, c(191, 191, 191, 255)),
        (Token::SLIDER_TRACK_DISABLED, c(166, 166, 166, 255)),
        (Token::SLIDER_FILL_DISABLED, c(130, 130, 130, 255)),
        (Token::SLIDER_THUMB_DISABLED, c(200, 200, 200, 255)),
        (Token::SLIDER_THUMB_DISK, c(255, 255, 255, 255)),
        (Token::HEADER_BG, c(243, 243, 243, 0)),
        (Token::NAV_BG, c(243, 243, 243, 0)),
        (Token::NAV_HOVER, c(0, 0, 0, light_base_veil(8))),
        (Token::NAV_SELECTED, c(0, 0, 0, light_base_veil(9))),
        (Token::NAV_TEXT, c(26, 26, 26, 255)),
        (Token::NAV_TEXT_MUTED, c(92, 92, 92, 255)),
        (Token::CARD_BG, c(255, 255, 255, 178)),
        (Token::CARD_BG_HOVER, c(249, 249, 249, 128)),
        (Token::CARD_BG_PRESSED, c(247, 247, 247, 128)),
        (Token::EXPANDER_CONTENT_BG, c(255, 255, 255, 128)),
        (Token::NAV_CONTENT_BG, c(255, 255, 255, 128)),
        (Token::NAV_CONTENT_STROKE, c(0, 0, 0, light_base_veil(15))),
        (
            Token::CONTROL_STROKE_SUBTLE,
            c(0, 0, 0, light_base_veil(15)),
        ),
        (Token::OVERLAY_BG, c(249, 249, 249, 255)),
        (Token::HUD_BG, c(249, 249, 249, 246)),
        (Token::HUD_TEXT, c(26, 26, 26, 255)),
        (Token::INPUT_BG, c(255, 255, 255, 178)),
        (Token::CONTROL_FILL, c(255, 255, 255, 178)),
        (Token::CONTROL_STROKE, c(0, 0, 0, light_base_veil(15))),
        (Token::CONTROL_STROKE_SECONDARY, c(0, 0, 0, 58)),
        (Token::CONTROL_STROKE_STRONG, c(0, 0, 0, 114)),
        (
            Token::INPUT_BORDER_HOVER,
            c(26, 26, 26, light_base_veil(90)),
        ),
        (Token::INPUT_BORDER_ERROR, c(196, 43, 28, 255)),
        (Token::INPUT_BORDER_WARNING, c(157, 93, 0, 255)),
        (Token::SUBMENU_ARROW, c(92, 92, 92, 255)),
        (Token::CODE_BG, c(255, 255, 255, 255)),
        (Token::CODE_TEXT, c(26, 26, 26, 255)),
        (Token::CANVAS_BACKDROP, c(233, 233, 233, 255)),
        (Token::CANVAS_NODE, c(255, 255, 255, 255)),
        (Token::CANVAS_NODE_SELECTED, c(0, 95, 184, 255)),
        (Token::SNAP_GUIDE, c(196, 43, 28, 255)),
        (Token::GRID, c(0, 0, 0, 26)),
        (Token::GRID_DOT, c(0, 0, 0, 26)),
        (Token::HERO_START, c(0, 95, 184, 255)),
        (Token::HERO_END, c(0, 120, 212, 255)),
        (Token::ON_HERO, c(255, 255, 255, 255)),
        (Token::HERO_SCRIM, c(0, 0, 0, 160)),
        (Token::ANSI_BLACK, c(31, 31, 31, 255)),
        (Token::ANSI_RED, c(197, 15, 31, 255)),
        (Token::ANSI_GREEN, c(19, 161, 14, 255)),
        (Token::ANSI_YELLOW, c(154, 103, 0, 255)),
        (Token::ANSI_BLUE, c(0, 55, 218, 255)),
        (Token::ANSI_MAGENTA, c(136, 23, 152, 255)),
        (Token::ANSI_CYAN, c(10, 123, 131, 255)),
        (Token::ANSI_WHITE, c(89, 89, 89, 255)),
        (Token::ANSI_BRIGHT_BLACK, c(110, 110, 110, 255)),
        (Token::ANSI_BRIGHT_RED, c(209, 52, 56, 255)),
        (Token::ANSI_BRIGHT_GREEN, c(14, 122, 13, 255)),
        (Token::ANSI_BRIGHT_YELLOW, c(138, 87, 0, 255)),
        (Token::ANSI_BRIGHT_BLUE, c(0, 95, 184, 255)),
        (Token::ANSI_BRIGHT_MAGENTA, c(154, 46, 166, 255)),
        (Token::ANSI_BRIGHT_CYAN, c(0, 110, 117, 255)),
        (Token::ANSI_BRIGHT_WHITE, c(17, 17, 17, 255)),
        (Token::ICON_PRIMARY, c(26, 26, 26, 255)),
        (Token::ICON_SECONDARY, c(97, 97, 97, 255)),
        (Token::ICON_ACCENT, c(0, 103, 192, 255)),
        (Token::ICON_ACCENT_SOFT, c(0, 103, 192, 56)),
        (Token::SKELETON_BASE, c(230, 230, 230, 255)),
        (Token::SKELETON_SHIMMER, c(245, 245, 245, 255)),
        (Token::DAG_LANE_0, c(0, 103, 192, 255)),
        (Token::DAG_LANE_1, c(0, 122, 118, 255)),
        (Token::DAG_LANE_2, c(176, 92, 0, 255)),
        (Token::DAG_LANE_3, c(128, 68, 178, 255)),
        (Token::DAG_LANE_4, c(22, 126, 62, 255)),
        (Token::DAG_LANE_5, c(186, 45, 98, 255)),
        (Token::DAG_LANE_6, c(68, 84, 186, 255)),
        (Token::DAG_LANE_7, c(194, 65, 36, 255)),
    ];
    entries.extend(swatch_ramp(false));
    Palette::new(ThemeKind::Light, &entries)
}

fn swatch_ramp(dark_mode: bool) -> Vec<(Token, Color)> {
    crate::AccentBrand::ALL
        .iter()
        .enumerate()
        .map(|(idx, brand)| (Token::accent_swatch(idx), accent_ramp(*brand, dark_mode).0))
        .collect()
}

#[must_use]
pub fn accent_ramp(
    brand: crate::AccentBrand,
    dark_mode: bool,
) -> (Color, Color, Color, Color, Color) {
    let (hue, chroma) = brand.oklch_hue_chroma();
    if dark_mode {
        let chroma = chroma.min(0.10);
        (
            Oklch::new(0.80, chroma, hue, 1.0).to_linear(),
            Oklch::new(0.75, chroma, hue, 1.0).to_linear(),
            Oklch::new(0.70, chroma, hue, 1.0).to_linear(),
            Oklch::new(0.30, chroma * 0.45, hue, 1.0).to_linear(),
            Oklch::new(0.16, 0.02, hue, 1.0).to_linear(),
        )
    } else {
        let chroma = chroma.min(0.12);
        (
            Oklch::new(0.52, chroma, hue, 1.0).to_linear(),
            Oklch::new(0.57, chroma, hue, 1.0).to_linear(),
            Oklch::new(0.62, chroma, hue, 1.0).to_linear(),
            Oklch::new(0.94, chroma * 0.18, hue, 1.0).to_linear(),
            Color::WHITE,
        )
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Win11AccentPalette {
    pub light3: Color,
    pub light2: Color,
    pub light1: Color,
    pub base: Color,
    pub dark1: Color,
    pub dark2: Color,
    pub dark3: Color,
}

#[inline]
fn sanitize_palette_color(color: Color) -> Color {
    let r = if color.r.is_finite() { color.r } else { 0.0 };
    let g = if color.g.is_finite() { color.g } else { 0.0 };
    let b = if color.b.is_finite() { color.b } else { 0.0 };
    let a = if color.a.is_finite() {
        color.a.clamp(0.0, 1.0)
    } else {
        1.0
    };
    Color::new(r, g, b, a)
}

fn mix_srgb_with_backdrop(fg: Color, backdrop_srgb: f32, fg_weight: f32) -> Color {
    let to_srgb = |v: f32| {
        if !v.is_finite() {
            return 0.0;
        }
        let v = v.clamp(0.0, 1.0);
        if v <= 0.003_130_8 {
            v * 12.92
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        }
    };
    let fg_w = if fg_weight.is_finite() {
        fg_weight.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let bg_srgb = if backdrop_srgb.is_finite() {
        backdrop_srgb.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let bg_weight = 1.0 - fg_w;
    let r = (to_srgb(fg.r) * fg_w + bg_srgb * bg_weight).clamp(0.0, 1.0);
    let g = (to_srgb(fg.g) * fg_w + bg_srgb * bg_weight).clamp(0.0, 1.0);
    let b = (to_srgb(fg.b) * fg_w + bg_srgb * bg_weight).clamp(0.0, 1.0);
    let alpha = if fg.a.is_finite() {
        fg.a.clamp(0.0, 1.0)
    } else {
        1.0
    };
    Color::new(
        unbound_math::color::srgb_to_linear(r),
        unbound_math::color::srgb_to_linear(g),
        unbound_math::color::srgb_to_linear(b),
        alpha,
    )
}

#[must_use]
pub fn accent_ramp_from_palette(
    palette: Win11AccentPalette,
    dark_mode: bool,
) -> (Color, Color, Color, Color, Color) {
    let base_oklch = palette.base.to_oklch();
    let hue = if base_oklch.h_deg.is_finite() {
        base_oklch.h_deg
    } else {
        255.0
    };
    let raw_chroma = if base_oklch.c.is_finite() {
        base_oklch.c.max(0.0)
    } else {
        0.10
    };

    if dark_mode {
        let primary = sanitize_palette_color(palette.light2);
        let hover = mix_srgb_with_backdrop(primary, 32.0 / 255.0, 0.90);
        let pressed = mix_srgb_with_backdrop(primary, 32.0 / 255.0, 0.80);
        let soft = Oklch::new(0.30, (raw_chroma * 0.45).min(0.08), hue, 1.0).to_linear();
        let on_primary = if primary.luminance_perceptual() > 0.62 {
            Oklch::new(0.16, 0.02, hue, 1.0).to_linear()
        } else {
            Color::WHITE
        };
        (primary, hover, pressed, soft, on_primary)
    } else {
        let primary = sanitize_palette_color(palette.dark1);
        let hover = mix_srgb_with_backdrop(primary, 243.0 / 255.0, 0.90);
        let pressed = mix_srgb_with_backdrop(primary, 243.0 / 255.0, 0.80);
        let soft = Oklch::new(0.94, (raw_chroma * 0.18).min(0.05), hue, 1.0).to_linear();
        let on_primary = if primary.luminance_perceptual() > 0.72 {
            Oklch::new(0.16, 0.02, hue, 1.0).to_linear()
        } else {
            Color::WHITE
        };
        (primary, hover, pressed, soft, on_primary)
    }
}

#[must_use]
pub fn accent_ramp_from_color(base: Color, dark_mode: bool) -> (Color, Color, Color, Color, Color) {
    let oklch = base.to_oklch();
    let hue = if oklch.h_deg.is_finite() {
        oklch.h_deg
    } else {
        255.0
    };
    let raw_chroma = if oklch.c.is_finite() {
        oklch.c.clamp(0.0, 0.37)
    } else {
        0.14
    };
    if dark_mode {
        let chroma = raw_chroma;
        let l_primary = if oklch.l.is_finite() {
            oklch.l.clamp(0.64, 0.84)
        } else {
            0.74
        };
        let primary = Oklch::new(l_primary, chroma, hue, 1.0).to_linear();
        let hover = Oklch::new((l_primary - 0.05).max(0.56), chroma, hue, 1.0).to_linear();
        let pressed = Oklch::new((l_primary - 0.10).max(0.50), chroma, hue, 1.0).to_linear();
        let soft = Oklch::new(0.30, (chroma * 0.45).min(0.08), hue, 1.0).to_linear();
        let on_primary = if primary.luminance_perceptual() > 0.62 {
            Oklch::new(0.16, 0.02, hue, 1.0).to_linear()
        } else {
            Color::WHITE
        };
        (primary, hover, pressed, soft, on_primary)
    } else {
        let chroma = raw_chroma;
        let l_primary = if oklch.l.is_finite() {
            oklch.l.clamp(0.42, 0.58)
        } else {
            0.52
        };
        let primary = Oklch::new(l_primary, chroma, hue, 1.0).to_linear();
        let hover = Oklch::new((l_primary + 0.05).min(0.66), chroma, hue, 1.0).to_linear();
        let pressed = Oklch::new((l_primary + 0.10).min(0.72), chroma, hue, 1.0).to_linear();
        let soft = Oklch::new(0.94, (chroma * 0.18).min(0.05), hue, 1.0).to_linear();
        (primary, hover, pressed, soft, Color::WHITE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[expect(deprecated)]
    fn win11_dark_surface_layering_and_neutral_selection_tokens_match_spec() {
        let dark = dark();
        let light = light();

        assert_eq!(dark.color(Token::WORKSPACE_SURFACE), c(25, 25, 25, 255));
        assert_eq!(dark.color(Token::STATUS_BAR_SURFACE), c(28, 28, 28, 255));
        let pill = dark.color(Token::PILL_INPUT_FILL);
        assert_eq!(pill, c(255, 255, 255, veil(14)));
        assert!(pill.a > 0.0 && pill.a < 0.5);
        let chrome_dark = dark.color(Token::CHROME_SURFACE);
        assert_eq!(chrome_dark, c(255, 255, 255, veil(20)));
        assert!(chrome_dark.a > 0.0 && chrome_dark.a < 0.5);
        let chrome_light = light.color(Token::CHROME_SURFACE);
        assert_eq!(chrome_light, c(255, 255, 255, 179));
        assert!(chrome_light.a > 0.5 && chrome_light.a < 1.0);

        let sel_bg = dark.color(Token::ITEM_SELECTED_BG);
        let sel_border = dark.color(Token::ITEM_SELECTED_BORDER);
        assert!(sel_bg.a > 0.0 && sel_bg.a < 0.5);
        assert!((sel_bg.r - sel_bg.g).abs() < 1e-4 && (sel_bg.g - sel_bg.b).abs() < 1e-4);
        assert!(sel_border.a > sel_bg.a);
        assert!(
            (sel_border.r - sel_border.g).abs() < 1e-4
                && (sel_border.g - sel_border.b).abs() < 1e-4
        );
        assert!((ITEM_SELECTED_CORNER_RADIUS - 4.0).abs() < 1e-4);

        assert_eq!(
            light.color(Token::CARD_BORDER),
            c(0, 0, 0, light_base_veil(15))
        );

        for tok in [
            Token::WORKSPACE_SURFACE,
            Token::STATUS_BAR_SURFACE,
            Token::PILL_INPUT_FILL,
            Token::ITEM_SELECTED_BG,
            Token::ITEM_SELECTED_BORDER,
        ] {
            assert!(light.color(tok).a > 0.0, "light {tok:?} must be visible");
        }
    }

    #[test]
    fn accent_ramp_from_color_preserves_hue_and_ensures_dark_light_contrast() {
        let orchid = Color::from_srgb8(0xDB, 0x9A, 0xE5, 255);
        let (dp, dh, dpr, dsoft, don) = accent_ramp_from_color(orchid, true);
        let (lp, lh, lpr, lsoft, lon) = accent_ramp_from_color(orchid, false);

        for c in [dp, dh, dpr, dsoft, don, lp, lh, lpr, lsoft, lon] {
            assert!(c.is_finite());
            assert!((c.a - 1.0).abs() < 1e-4);
        }
        assert!(dp.r > dp.g && dp.b > dp.g);
        assert!(lp.luminance_perceptual() < dp.luminance_perceptual());
        assert_eq!(lon, Color::WHITE);
    }

    #[test]
    fn accent_ramp_from_palette_uses_win11_native_slots_1to1() {
        let pal = Win11AccentPalette {
            light3: Color::from_srgb8(0x99, 0xEB, 0xFF, 255),
            light2: Color::from_srgb8(0x60, 0xCD, 0xFF, 255),
            light1: Color::from_srgb8(0x4C, 0xC2, 0xFF, 255),
            base: Color::from_srgb8(0x00, 0x78, 0xD4, 255),
            dark1: Color::from_srgb8(0x00, 0x5F, 0xB8, 255),
            dark2: Color::from_srgb8(0x00, 0x4E, 0x98, 255),
            dark3: Color::from_srgb8(0x00, 0x3D, 0x73, 255),
        };
        let (dp, dh, dpr, dsoft, don) = accent_ramp_from_palette(pal, true);
        assert_eq!(dp, pal.light2);
        assert!(
            dp.luminance() > dh.luminance() && dh.luminance() > dpr.luminance(),
            "dark accent_ramp_from_palette must darken monotonically: rest={}, hover={}, pressed={}",
            dp.luminance(),
            dh.luminance(),
            dpr.luminance()
        );
        assert!(dsoft.is_finite() && don.is_finite());

        let (lp, lh, lpr, lsoft, lon) = accent_ramp_from_palette(pal, false);
        assert_eq!(lp, pal.dark1);
        assert!(
            lp.luminance() < lh.luminance() && lh.luminance() < lpr.luminance(),
            "light accent_ramp_from_palette must brighten monotonically: rest={}, hover={}, pressed={}",
            lp.luminance(),
            lh.luminance(),
            lpr.luminance()
        );
        assert!(lsoft.is_finite());
        assert_eq!(lon, Color::WHITE);
    }

    #[test]
    fn accent_ramp_from_color_retains_vivid_chroma_and_hue_for_red() {
        let vivid_red = Color::from_srgb8(0xE8, 0x11, 0x23, 255);
        let base_oklch = vivid_red.to_oklch();
        let (dp, _, _, _, _) = accent_ramp_from_color(vivid_red, true);
        let (lp, _, _, _, _) = accent_ramp_from_color(vivid_red, false);
        let dp_oklch = dp.to_oklch();
        let lp_oklch = lp.to_oklch();

        assert!(
            lp_oklch.c > 0.18,
            "light red chroma should stay vivid, got {}",
            lp_oklch.c
        );
        assert!(
            dp_oklch.c > 0.16,
            "dark red chroma should stay vivid, got {}",
            dp_oklch.c
        );
        let hue_diff = (dp_oklch.h_deg - base_oklch.h_deg).abs();
        let hue_diff = hue_diff.min(360.0 - hue_diff);
        assert!(hue_diff < 1.0, "dark red hue drifted by {hue_diff}°");
    }

    fn composite_over(fg: Color, bg: Color) -> Color {
        let inv = 1.0 - fg.a;
        Color::new(
            fg.r * fg.a + bg.r * inv,
            fg.g * fg.a + bg.g * inv,
            fg.b * fg.a + bg.b * inv,
            fg.a + bg.a * inv,
        )
    }

    #[test]
    fn light_and_dark_hover_pressed_brightness_directions_match_measured_spec() {
        let light = light();
        let dark = dark();

        let l_canvas = light.color(Token::SURFACE);
        let l_card_rest = composite_over(light.color(Token::CARD_BG), l_canvas);
        let l_card_hover = composite_over(light.color(Token::CARD_BG_HOVER), l_canvas);
        let l_card_pressed = composite_over(light.color(Token::CARD_BG_PRESSED), l_canvas);
        assert!(
            light.color(Token::CARD_BG_HOVER).r > 0.85
                && light.color(Token::CARD_BG_HOVER).a > 0.0
                && light.color(Token::CARD_BG_HOVER).a < 1.0,
            "light CARD_BG_HOVER must be a translucent soft white veil"
        );
        assert!(
            light.color(Token::CARD_BG_PRESSED).r > 0.80
                && light.color(Token::CARD_BG_PRESSED).a > 0.0
                && light.color(Token::CARD_BG_PRESSED).a < 1.0,
            "light CARD_BG_PRESSED must be a translucent soft white veil"
        );
        assert!(
            light.color(Token::CONTROL_HOVER).r > 0.90
                && light.color(Token::CONTROL_HOVER).a > 0.0
                && light.color(Token::CONTROL_HOVER).a < 1.0,
            "light CONTROL_HOVER must be a translucent white veil"
        );
        let stroke_strong_a = light.color(Token::CONTROL_STROKE_STRONG).a;
        assert!(
            (stroke_strong_a - 0.447).abs() < 0.02,
            "light CONTROL_STROKE_STRONG alpha should align with WinUI 3 ~0.445 gray, got {stroke_strong_a}"
        );
        assert!(
            l_card_rest.luminance() > l_card_hover.luminance()
                && l_card_hover.luminance() > l_card_pressed.luminance(),
            "light neutral card must darken monotonically: rest={}, hover={}, pressed={}",
            l_card_rest.luminance(),
            l_card_hover.luminance(),
            l_card_pressed.luminance()
        );

        for bg in [l_canvas, l_card_rest] {
            let rest = composite_over(light.color(Token::CONTROL_FILL), bg);
            let hover = composite_over(light.color(Token::CONTROL_HOVER), bg);
            let pressed = composite_over(light.color(Token::CONTROL_PRESSED), bg);
            assert!(
                rest.luminance() > hover.luminance() && hover.luminance() > pressed.luminance(),
                "light neutral control must darken monotonically: rest={}, hover={}, pressed={}",
                rest.luminance(),
                hover.luminance(),
                pressed.luminance()
            );
        }

        let l_pri = light.color(Token::PRIMARY);
        let l_pri_h = light.color(Token::PRIMARY_HOVER);
        let l_pri_p = light.color(Token::PRIMARY_PRESSED);
        assert_eq!(l_pri, c(0, 103, 192, 255));
        assert_eq!(l_pri_h, c(24, 117, 197, 255));
        assert_eq!(l_pri_p, c(49, 131, 203, 255));
        assert!(
            l_pri.luminance() < l_pri_h.luminance() && l_pri_h.luminance() < l_pri_p.luminance(),
            "light AccentButton must brighten monotonically"
        );

        let d_canvas = dark.color(Token::SURFACE);
        let d_card_rest = composite_over(dark.color(Token::CARD_BG), d_canvas);
        let d_card_hover = composite_over(dark.color(Token::CARD_BG_HOVER), d_canvas);
        let d_card_pressed = composite_over(dark.color(Token::CARD_BG_PRESSED), d_canvas);
        assert!(
            d_card_hover.luminance() > d_card_rest.luminance()
                && d_card_pressed.luminance() < d_card_rest.luminance(),
            "dark neutral card must brighten on hover and darken below rest on pressed: rest={}, hover={}, pressed={}",
            d_card_rest.luminance(),
            d_card_hover.luminance(),
            d_card_pressed.luminance()
        );

        for bg in [d_canvas, d_card_rest] {
            let rest = composite_over(dark.color(Token::CONTROL_FILL), bg);
            let hover = composite_over(dark.color(Token::CONTROL_HOVER), bg);
            let pressed = composite_over(dark.color(Token::CONTROL_PRESSED), bg);
            assert!(
                hover.luminance() > rest.luminance() && pressed.luminance() < rest.luminance(),
                "dark neutral control must brighten on hover and darken below rest on pressed: rest={}, hover={}, pressed={}",
                rest.luminance(),
                hover.luminance(),
                pressed.luminance()
            );
        }

        let d_pri = dark.color(Token::PRIMARY);
        let d_pri_h = dark.color(Token::PRIMARY_HOVER);
        let d_pri_p = dark.color(Token::PRIMARY_PRESSED);
        assert_eq!(d_pri, c(76, 194, 255, 255));
        assert_eq!(d_pri_h, c(71, 178, 233, 255));
        assert_eq!(d_pri_p, c(67, 161, 210, 255));
        assert!(
            d_pri.luminance() > d_pri_h.luminance() && d_pri_h.luminance() > d_pri_p.luminance(),
            "dark AccentButton must darken monotonically"
        );

        for brand in crate::AccentBrand::ALL {
            let (lp, lh, lpr, _, _) = accent_ramp(brand, false);
            assert!(lp.luminance() < lh.luminance() && lh.luminance() < lpr.luminance());
            let (dp, dh, dpr, _, _) = accent_ramp(brand, true);
            assert!(dp.luminance() > dh.luminance() && dh.luminance() > dpr.luminance());
        }
        let sample = c(0x00, 0x78, 0xD4, 255);
        let (lp, lh, lpr, _, _) = accent_ramp_from_color(sample, false);
        assert!(lp.luminance() < lh.luminance() && lh.luminance() < lpr.luminance());
        let (dp, dh, dpr, _, _) = accent_ramp_from_color(sample, true);
        assert!(dp.luminance() > dh.luminance() && dh.luminance() > dpr.luminance());
    }

    #[test]
    fn dark_card_and_expander_tokens_match_win11_opaque_and_transparent_mica_targets() {
        let dark_pal = dark();
        let canvas = dark_pal.color(Token::SURFACE);
        let to_srgb8 = |v: f32| {
            let s = if v <= 0.003_130_8 {
                v * 12.92
            } else {
                1.055 * v.powf(1.0 / 2.4) - 0.055
            };
            (s.clamp(0.0, 1.0) * 255.0).round()
        };

        let card_srgb = to_srgb8(composite_over(dark_pal.color(Token::CARD_BG), canvas).r);
        let exp_srgb =
            to_srgb8(composite_over(dark_pal.color(Token::EXPANDER_CONTENT_BG), canvas).r);
        assert!(
            (card_srgb - 43.0).abs() <= 1.0,
            "dark CARD_BG over #202020 should be ~43 (#2B2B2B), got {card_srgb}"
        );
        assert!(
            (exp_srgb - 39.0).abs() <= 1.0,
            "dark EXPANDER_CONTENT_BG over #202020 should be ~39 (#272727), got {exp_srgb}"
        );
        assert_eq!(
            dark_pal.color(Token::FLYOUT_STROKE),
            c(255, 255, 255, veil(18))
        );

        let mica_pal = dark_pal.with_transparent_mica_calibration(true);
        assert_eq!(mica_pal.color(Token::CARD_BG), c(255, 255, 255, 13));
        assert_eq!(mica_pal.color(Token::CARD_BG_HOVER), c(255, 255, 255, 20));
        assert_eq!(mica_pal.color(Token::CARD_BG_PRESSED), c(255, 255, 255, 8));
        assert_eq!(
            mica_pal.color(Token::EXPANDER_CONTENT_BG),
            c(255, 255, 255, 8)
        );
        assert_eq!(mica_pal.color(Token::NAV_SELECTED), c(255, 255, 255, 14));
        let mica_card_a = mica_pal.color(Token::CARD_BG).a;
        let dwm_card_srgb = 255.0 * mica_card_a + 32.0 * (1.0 - mica_card_a);
        let dwm_lift = dwm_card_srgb - 32.0;
        assert!(
            (10.0..=13.0).contains(&dwm_lift),
            "dark transparent mica CARD_BG lift over #202020 must match +10..+13 baseline, got +{dwm_lift:.2}"
        );

        let dark_card = composite_over(dark_pal.color(Token::CARD_BG), canvas);
        let dark_exp = composite_over(dark_pal.color(Token::EXPANDER_CONTENT_BG), canvas);
        let div_over_card =
            to_srgb8(composite_over(dark_pal.color(Token::SETTINGS_CARD_DIVIDER), dark_card).r);
        let div_over_exp =
            to_srgb8(composite_over(dark_pal.color(Token::SETTINGS_CARD_DIVIDER), dark_exp).r);
        let mica_div =
            to_srgb8(composite_over(mica_pal.color(Token::SETTINGS_CARD_DIVIDER), canvas).r);
        assert!(
            (div_over_card - 29.0).abs() <= 1.0,
            "dark SETTINGS_CARD_DIVIDER over CARD_BG should hit #1D1D1D (29), got {div_over_card}"
        );
        assert!(
            (div_over_exp - 29.0).abs() <= 1.0,
            "dark SETTINGS_CARD_DIVIDER over EXPANDER_CONTENT_BG should hit #1D1D1D (29), got {div_over_exp}"
        );
        assert!(
            (mica_div - 29.0).abs() <= 1.0,
            "dark Mica SETTINGS_CARD_DIVIDER should hit #1D1D1D (29), got {mica_div}"
        );
        assert_eq!(dark_pal.color(Token::CARD_BORDER), c(0, 0, 0, 38));
        assert_eq!(dark_pal.color(Token::DIVIDER), c(255, 255, 255, veil(14)));

        let light_pal = light();
        let light_canvas = light_pal.color(Token::SURFACE);
        let light_card = composite_over(light_pal.color(Token::CARD_BG), light_canvas);
        let light_div =
            to_srgb8(composite_over(light_pal.color(Token::SETTINGS_CARD_DIVIDER), light_card).r);
        assert!(
            (light_div - 229.0).abs() <= 1.0,
            "light SETTINGS_CARD_DIVIDER over CARD_BG should hit #E5E5E5 (229), got {light_div}"
        );
        assert_eq!(
            light_pal.color(Token::CARD_BORDER),
            c(0, 0, 0, light_base_veil(15))
        );
        assert_eq!(
            light_pal.color(Token::DIVIDER),
            c(0, 0, 0, light_base_veil(18))
        );
        assert_eq!(
            light_pal
                .with_transparent_mica_calibration(true)
                .color(Token::CARD_BG),
            light_pal.color(Token::CARD_BG)
        );
    }

    #[test]
    fn four_quadrant_opaque_and_transparent_mica_composite_parity_and_targets() {
        let to_srgb8 = |v: f32| {
            let v = v.clamp(0.0, 1.0);
            let s = if v <= 0.003_130_8 {
                v * 12.92
            } else {
                1.055 * v.powf(1.0 / 2.4) - 0.055
            };
            s * 255.0
        };
        let opaque_srgb = |fg: Color, bg: Color| to_srgb8(composite_over(fg, bg).r);
        let mica_srgb = |fg: Color, bg_srgb: f32| to_srgb8(fg.r) * fg.a + bg_srgb * (1.0 - fg.a);

        let base_set = crate::ThemeSet::default_set();
        let mica_set = base_set.with_transparent_mica_calibration(true);

        assert_eq!(
            mica_set.palette(ThemeKind::HighContrast),
            base_set.palette(ThemeKind::HighContrast)
        );
        assert_eq!(
            base_set
                .palette(ThemeKind::Light)
                .color(Token::SURFACE_SUNKEN),
            c(233, 233, 233, 255)
        );
        assert_eq!(
            base_set
                .palette(ThemeKind::Dark)
                .color(Token::SURFACE_SUNKEN),
            c(26, 26, 26, 255)
        );

        let light_op = base_set.palette(ThemeKind::Light);
        let light_mc = mica_set.palette(ThemeKind::Light);
        let light_bg = light_op.color(Token::SURFACE);
        for (tok, target, tol) in [
            (Token::CARD_BG, 251.0_f32, 1.5_f32),
            (Token::CARD_BG_HOVER, 246.0, 1.5),
            (Token::CARD_BG_PRESSED, 245.0, 1.5),
            (Token::EXPANDER_CONTENT_BG, 249.0, 1.5),
            (Token::CONTROL_FILL, 251.0, 2.0),
            (Token::CONTROL_HOVER, 246.0, 2.0),
            (Token::CONTROL_PRESSED, 244.0, 2.0),
            (Token::HOVER, 234.4, 2.0),
            (Token::PRESSED, 237.4, 2.0),
            (Token::NAV_HOVER, 235.4, 2.0),
            (Token::NAV_SELECTED, 234.4, 2.0),
            (Token::CARD_BORDER, 228.7, 2.0),
            (Token::CARD_BORDER_HOVER_BOTTOM, 204.0, 2.0),
            (Token::DIVIDER, 225.8, 2.0),
            (Token::CONTROL_TRACK_STROKE, 134.4, 2.0),
        ] {
            let op_v = opaque_srgb(light_op.color(tok), light_bg);
            let mc_v = mica_srgb(light_mc.color(tok), 243.0);
            assert!(
                (op_v - target).abs() <= tol,
                "light opaque {tok:?} expected {target} +/- {tol}, got {op_v:.2}"
            );
            assert!(
                (mc_v - target).abs() <= tol,
                "light mica {tok:?} expected {target} +/- {tol}, got {mc_v:.2}"
            );
            assert!(
                (op_v - mc_v).abs() <= 2.0,
                "light opaque vs mica drift for {tok:?}: op={op_v:.2}, mica={mc_v:.2}"
            );
        }
        assert!(
            light_op.color(Token::CONTROL_PRESSED).a > 0.0
                && light_op.color(Token::CONTROL_PRESSED).a < 1.0
        );

        let dark_op = base_set.palette(ThemeKind::Dark);
        let dark_mc = mica_set.palette(ThemeKind::Dark);
        let dark_bg = dark_op.color(Token::SURFACE);
        for (tok, target, tol) in [
            (Token::CARD_BG, 43.0_f32, 1.5_f32),
            (Token::CARD_BG_HOVER, 50.0, 1.5),
            (Token::CARD_BG_PRESSED, 39.0, 1.5),
            (Token::EXPANDER_CONTENT_BG, 39.0, 1.5),
            (Token::CONTROL_FILL, 48.5, 2.0),
            (Token::CONTROL_HOVER, 54.6, 2.0),
            (Token::CONTROL_PRESSED, 30.0, 2.0),
            (Token::HOVER, 45.0, 2.0),
            (Token::PRESSED, 41.0, 2.0),
            (Token::NAV_HOVER, 45.0, 2.0),
            (Token::NAV_SELECTED, 45.0, 2.0),
            (Token::CARD_BORDER_HOVER, 48.0, 2.0),
            (Token::CARD_BORDER_HOVER_TOP, 52.5, 2.0),
            (Token::CONTROL_STROKE, 52.5, 2.0),
            (Token::DIVIDER, 44.5, 2.0),
        ] {
            let op_v = opaque_srgb(dark_op.color(tok), dark_bg);
            let mc_v = mica_srgb(dark_mc.color(tok), 32.0);
            assert!(
                (op_v - target).abs() <= tol,
                "dark opaque {tok:?} expected {target} +/- {tol}, got {op_v:.2}"
            );
            assert!(
                (mc_v - target).abs() <= tol,
                "dark mica {tok:?} expected {target} +/- {tol}, got {mc_v:.2}"
            );
            assert!(
                (op_v - mc_v).abs() <= 2.0,
                "dark opaque vs mica drift for {tok:?}: op={op_v:.2}, mica={mc_v:.2}"
            );
        }
        assert!(
            dark_op.color(Token::CONTROL_PRESSED).a > 0.0
                && dark_op.color(Token::CONTROL_PRESSED).a < 1.0
        );
        assert_eq!(dark_mc.color(Token::CONTROL_PRESSED), c(0, 0, 0, 16));

        for base_u8 in [32u8, 37u8] {
            let bg = c(base_u8, base_u8, base_u8, 255);
            let op_hover = opaque_srgb(dark_op.color(Token::NAV_HOVER), bg);
            let op_pressed = opaque_srgb(dark_op.color(Token::PRESSED), bg);
            assert!(
                op_hover > op_pressed && op_pressed > f32::from(base_u8),
                "dark opaque NAV_HOVER ({op_hover:.2}) > PRESSED ({op_pressed:.2}) > base ({base_u8})"
            );
            assert!(
                (op_hover.round() as u8) > (op_pressed.round() as u8)
                    && (op_pressed.round() as u8) > base_u8,
                "dark opaque 8-bit monotonicity failed on base {base_u8}: hover={}, pressed={}",
                op_hover.round() as u8,
                op_pressed.round() as u8
            );

            let mc_hover = mica_srgb(dark_mc.color(Token::NAV_HOVER), f32::from(base_u8));
            let mc_pressed = mica_srgb(dark_mc.color(Token::PRESSED), f32::from(base_u8));
            assert!(
                mc_hover > mc_pressed && mc_pressed > f32::from(base_u8),
                "dark mica NAV_HOVER ({mc_hover:.2}) > PRESSED ({mc_pressed:.2}) > base ({base_u8})"
            );
            assert!(
                (mc_hover.round() as u8) > (mc_pressed.round() as u8)
                    && (mc_pressed.round() as u8) > base_u8,
                "dark mica 8-bit monotonicity failed on base {base_u8}: hover={}, pressed={}",
                mc_hover.round() as u8,
                mc_pressed.round() as u8
            );
        }
    }

    #[test]
    fn skeleton_tokens_preserve_opaque_parity_under_transparent_mica() {
        let base_set = crate::ThemeSet::default_set();
        let mica_set = base_set.with_transparent_mica_calibration(true);

        let dark_op = base_set.palette(ThemeKind::Dark);
        let dark_mc = mica_set.palette(ThemeKind::Dark);
        for tok in [Token::SKELETON_BASE, Token::SKELETON_SHIMMER] {
            assert_eq!(dark_op.color(tok), dark_mc.color(tok));
            assert_eq!(dark_op.color(tok).a, 1.0);
        }
        assert!(
            dark_op.color(Token::SKELETON_BASE).luminance()
                > dark_op.color(Token::WORKSPACE_SURFACE).luminance()
        );
        assert!(
            dark_op.color(Token::SKELETON_BASE).luminance()
                > dark_op.color(Token::SURFACE).luminance()
        );
        assert!(
            dark_op.color(Token::SKELETON_SHIMMER).luminance()
                > dark_op.color(Token::SKELETON_BASE).luminance()
        );

        let light_op = base_set.palette(ThemeKind::Light);
        let light_mc = mica_set.palette(ThemeKind::Light);
        for tok in [Token::SKELETON_BASE, Token::SKELETON_SHIMMER] {
            assert_eq!(light_op.color(tok), light_mc.color(tok));
            assert_eq!(light_op.color(tok).a, 1.0);
        }
        assert!(
            light_op.color(Token::SKELETON_BASE).luminance()
                < light_op.color(Token::WORKSPACE_SURFACE).luminance()
        );
        assert!(
            light_op.color(Token::SKELETON_SHIMMER).luminance()
                < light_op.color(Token::WORKSPACE_SURFACE).luminance()
        );
        assert!(
            light_op.color(Token::SKELETON_SHIMMER).luminance()
                > light_op.color(Token::SKELETON_BASE).luminance()
        );
    }

    #[test]
    fn accent_ramps_sanitize_nan_inf_and_out_of_bounds_alpha() {
        let dirty = Color::new(f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 2.5);
        let dirty_neg_alpha = Color::new(0.2, 0.4, 0.8, -0.75);
        let dirty_pal = Win11AccentPalette {
            base: dirty,
            light1: dirty,
            light2: dirty,
            light3: dirty,
            dark1: dirty_neg_alpha,
            dark2: dirty_neg_alpha,
            dark3: dirty_neg_alpha,
        };
        for dark_mode in [false, true] {
            let ramp_pal = accent_ramp_from_palette(dirty_pal, dark_mode);
            let ramp_col = accent_ramp_from_color(dirty, dark_mode);
            for col in [
                ramp_pal.0, ramp_pal.1, ramp_pal.2, ramp_pal.3, ramp_pal.4, ramp_col.0, ramp_col.1,
                ramp_col.2, ramp_col.3, ramp_col.4,
            ] {
                assert!(
                    col.r.is_finite()
                        && col.g.is_finite()
                        && col.b.is_finite()
                        && col.a.is_finite()
                        && (0.0..=1.0).contains(&col.a),
                    "derived accent color must be finite with alpha in [0, 1], got {col:?}"
                );
            }
        }
    }
}
