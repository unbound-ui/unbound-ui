use unbound_gpu::data::{GpuPayload, GpuPrimitiveInstance, PrimType, SubElement};
use unbound_math::Rect;
use unbound_theme::Token;

use crate::PointerPhase;
use crate::button::BUTTON_RADIUS;
use crate::primitive::{concave_corner_with_opacity, curve_stroke, instance, outlined};

pub const SHELL_CHROME_CORNER_RADIUS: f32 = 8.0;

pub const SHELL_CHROME_INACTIVE_RADIUS: f32 = BUTTON_RADIUS;

pub const SHELL_CHROME_ITEM_HEIGHT: f32 = 38.0;

pub const SHELL_CHROME_TOP_INSET: f32 = 10.0;

pub const SHELL_CHROME_COMPACT_MIN_TOP_INSET: f32 = 4.0;

pub const SHELL_CHROME_LEFT_INSET: f32 = SHELL_CHROME_CORNER_RADIUS;

pub const SHELL_CHROME_DIVIDER_WIDTH: f32 = 1.0;

pub const SHELL_CHROME_DIVIDER_HEIGHT: f32 = 16.0;

pub const SHELL_CHROME_ICON_SIZE: f32 = 16.0;

pub const SHELL_CHROME_ICON_LEFT_INSET: f32 = 12.0;

pub const SHELL_CHROME_ICON_LABEL_GAP: f32 = 8.0;

pub const SHELL_CHROME_CLOSE_HIT_SIZE: f32 = 24.0;

pub const SHELL_CHROME_CLOSE_GLYPH_SIZE: f32 = 12.0;

pub const SHELL_CHROME_CLOSE_RADIUS: f32 = BUTTON_RADIUS;

pub const SHELL_CHROME_FONT_SIZE: f32 = unbound_theme::typography::font_size::BODY;

pub const SHELL_CHROME_ACTIVE_FONT_WEIGHT: u16 = 600;

pub const SHELL_CHROME_INACTIVE_FONT_WEIGHT: u16 = 400;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShellChromeTabTokens {
    pub active_fill: Token,
    pub inactive_fill: Token,
    pub hover_fill: Token,
    pub pressed_fill: Token,
    pub divider: Token,
    pub text_active: Token,
    pub text_inactive: Token,
    pub text_disabled: Token,
    pub close_fg: Token,
    pub close_fg_inactive: Token,
    pub close_hover_bg: Token,
    pub close_pressed_bg: Token,
}

impl ShellChromeTabTokens {
    #[must_use]
    pub const fn attached() -> Self {
        Self {
            active_fill: Token::CHROME_SURFACE,
            inactive_fill: Token::NONE,
            hover_fill: Token::NAV_HOVER,
            pressed_fill: Token::PRESSED,
            divider: Token::DIVIDER,
            text_active: Token::TEXT_PRIMARY,
            text_inactive: Token::TEXT_SECONDARY,
            text_disabled: Token::TEXT_DISABLED,
            close_fg: Token::TEXT_PRIMARY,
            close_fg_inactive: Token::TEXT_SECONDARY,
            close_hover_bg: Token::HOVER,
            close_pressed_bg: Token::PRESSED,
        }
    }

    #[must_use]
    pub const fn detached() -> Self {
        Self {
            active_fill: Token::SURFACE_RAISED,
            ..Self::attached()
        }
    }
}

#[must_use]
pub fn shell_chrome_attached_top_inset(strip_height: f32) -> f32 {
    let max_safe = (strip_height - 1.0).max(0.0);
    let min_top = SHELL_CHROME_COMPACT_MIN_TOP_INSET.min(max_safe);
    (strip_height - SHELL_CHROME_ITEM_HEIGHT).clamp(min_top, SHELL_CHROME_TOP_INSET)
}

#[must_use]
pub const fn shell_chrome_card_radii(active: bool, detached: bool) -> [f32; 4] {
    if active {
        if detached {
            [SHELL_CHROME_CORNER_RADIUS; 4]
        } else {
            [
                SHELL_CHROME_CORNER_RADIUS,
                SHELL_CHROME_CORNER_RADIUS,
                0.0,
                0.0,
            ]
        }
    } else {
        [SHELL_CHROME_INACTIVE_RADIUS; 4]
    }
}

#[must_use]
pub const fn shell_chrome_card_fill(
    active: bool,
    phase: PointerPhase,
    tokens: ShellChromeTabTokens,
) -> Token {
    if active {
        tokens.active_fill
    } else {
        match phase {
            PointerPhase::Pressed => tokens.pressed_fill,
            PointerPhase::Hovered => tokens.hover_fill,
            PointerPhase::Idle => tokens.inactive_fill,
        }
    }
}

#[must_use]
pub const fn shell_chrome_text_style(
    active: bool,
    disabled: bool,
    tokens: ShellChromeTabTokens,
) -> (Token, f32, u16) {
    let color = if disabled {
        tokens.text_disabled
    } else if active {
        tokens.text_active
    } else {
        tokens.text_inactive
    };
    let weight = if active {
        SHELL_CHROME_ACTIVE_FONT_WEIGHT
    } else {
        SHELL_CHROME_INACTIVE_FONT_WEIGHT
    };
    (color, SHELL_CHROME_FONT_SIZE, weight)
}

#[must_use]
#[expect(
    clippy::too_many_arguments,
    reason = "shared ShellChrome primitive helper passes explicit layout args directly"
)]
pub fn emit_shell_chrome_tab_card_surface(
    rect: Rect,
    active: bool,
    detached: bool,
    phase: PointerPhase,
    tokens: ShellChromeTabTokens,
    border: Token,
    border_width: f32,
    z: u16,
    opacity: f32,
) -> GpuPrimitiveInstance {
    let radii = shell_chrome_card_radii(active, detached);
    let fill = shell_chrome_card_fill(active, phase, tokens);
    let mut prim = instance(
        rect,
        radii,
        fill,
        border,
        border_width,
        0.0,
        PrimType::RoundedRect,
        SubElement::Background,
        z,
    );
    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, opacity.clamp(0.0, 1.0));
    prim
}

#[must_use]
pub fn emit_shell_chrome_tab_divider(
    card_rect: Rect,
    visible: bool,
    token: Token,
    z: u16,
    opacity: f32,
) -> GpuPrimitiveInstance {
    let div_h = SHELL_CHROME_DIVIDER_HEIGHT.min(card_rect.size.y.max(0.0));
    let mut divider = instance(
        Rect::new(
            (card_rect.max().x - SHELL_CHROME_DIVIDER_WIDTH).max(card_rect.origin.x),
            card_rect.origin.y + (card_rect.size.y - div_h) * 0.5,
            SHELL_CHROME_DIVIDER_WIDTH,
            div_h,
        ),
        [0.0; 4],
        token,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Line,
        SubElement::Background,
        z,
    );
    let effective_opacity = if visible {
        opacity.clamp(0.0, 1.0)
    } else {
        0.0
    };
    divider.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, effective_opacity);
    divider
}

#[must_use]
pub fn emit_shell_chrome_concave_flares(
    card_rect: Rect,
    visible: bool,
    fill_token: Token,
    z: u16,
    opacity: f32,
) -> [GpuPrimitiveInstance; 2] {
    let flare_r = SHELL_CHROME_CORNER_RADIUS;
    let flare_opacity = if visible {
        opacity.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let flare_token = if flare_opacity > 0.0 {
        fill_token
    } else {
        Token::NONE
    };
    let left = concave_corner_with_opacity(
        Rect::new(
            card_rect.origin.x - flare_r,
            card_rect.max().y - flare_r,
            flare_r,
            flare_r,
        ),
        [0.0, 0.0],
        flare_r,
        flare_token,
        flare_opacity,
        z,
    );
    let right = concave_corner_with_opacity(
        Rect::new(
            card_rect.max().x,
            card_rect.max().y - flare_r,
            flare_r,
            flare_r,
        ),
        [flare_r, 0.0],
        flare_r,
        flare_token,
        flare_opacity,
        z,
    );
    [left, right]
}

pub fn emit_shell_chrome_close_glyph(
    close_rect: Rect,
    fg_token: Token,
    z: u16,
    opacity: f32,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let icon_size = SHELL_CHROME_CLOSE_GLYPH_SIZE
        .min(close_rect.size.x)
        .min(close_rect.size.y)
        .max(0.0);
    let glyph_rect = Rect::new(
        close_rect.origin.x + (close_rect.size.x - icon_size) * 0.5,
        close_rect.origin.y + (close_rect.size.y - icon_size) * 0.5,
        icon_size,
        icon_size,
    );
    let span = 8.0_f32.min(glyph_rect.size.x - 2.0).max(4.0);
    let inset = (glyph_rect.size.x - span) * 0.5;
    let thickness = 1.4;
    let clamped_opacity = opacity.clamp(0.0, 1.0);
    for (start, end) in [
        (
            [glyph_rect.origin.x + inset, glyph_rect.origin.y + inset],
            [glyph_rect.max().x - inset, glyph_rect.max().y - inset],
        ),
        (
            [glyph_rect.max().x - inset, glyph_rect.origin.y + inset],
            [glyph_rect.origin.x + inset, glyph_rect.max().y - inset],
        ),
    ] {
        curve_stroke(start, end, thickness, fg_token, z, primitives, payloads);
        if let Some(prim) = primitives.last_mut() {
            prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, clamped_opacity);
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "shared ShellChrome primitive helper passes explicit layout args directly"
)]
pub fn emit_shell_chrome_close_button_primitives(
    close_rect: Rect,
    phase: PointerPhase,
    disabled: bool,
    fg_token: Token,
    z: u16,
    opacity: f32,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let tokens = ShellChromeTabTokens::attached();
    let bg = if disabled {
        Token::NONE
    } else {
        match phase {
            PointerPhase::Pressed => tokens.close_pressed_bg,
            PointerPhase::Hovered => tokens.close_hover_bg,
            PointerPhase::Idle => Token::NONE,
        }
    };
    let clamped_opacity = opacity.clamp(0.0, 1.0);
    let mut bg_prim = outlined(
        close_rect,
        SHELL_CHROME_CLOSE_RADIUS,
        bg,
        Token::NONE,
        0.0,
        0.0,
        z,
    );
    bg_prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, clamped_opacity);
    primitives.push(bg_prim);

    emit_shell_chrome_close_glyph(
        close_rect,
        fg_token,
        z,
        clamped_opacity,
        primitives,
        payloads,
    );
}
