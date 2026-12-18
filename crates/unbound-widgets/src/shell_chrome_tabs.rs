//! 共享 `ShellChrome` 标签栏视觉内核（唯一视觉真值源）。
//!
//! 供水平 [`crate::tabs::TabsDesc`]（`TabViewStyle::ShellChrome`）与工作区
//! [`crate::workspace_chrome::WorkspaceTabStripWidget`]（融合态 `48dp` 与分屏内嵌态 `36dp`）
//! 同源消费，确保激活/非激活底面令牌、顶部 `8px` 圆角、底部左右 `8px` 解析外凹圆角、
//! 相邻非激活 `1×16px` 竖线、前置 `16×16` 图标槽、`24×24` 带 `4px` 圆角悬停/按压底框的关闭按钮
//! 以及 `BODY (14.0px)` 字号/字重保持单一真值源、零视觉漂移。

use unbound_gpu::data::{GpuPayload, GpuPrimitiveInstance, PrimType, SubElement};
use unbound_math::Rect;
use unbound_theme::Token;

use crate::PointerPhase;
use crate::button::BUTTON_RADIUS;
use crate::primitive::{concave_corner_with_opacity, curve_stroke, instance, outlined};

/// 壳层融合态激活标签顶部圆角与底部外凹圆角半径（对齐 WinUI `OverlayCornerRadius = 8`）。
pub const SHELL_CHROME_CORNER_RADIUS: f32 = 8.0;

/// 壳层融合态非激活标签悬停/按压圆角半径（对齐 WinUI `ControlCornerRadius = 4`）。
pub const SHELL_CHROME_INACTIVE_RADIUS: f32 = BUTTON_RADIUS;

/// 壳层融合态标准 `48px` 标签栏的卡片高度（对齐 Win11 原生 `38px` 尺度）。
pub const SHELL_CHROME_ITEM_HEIGHT: f32 = 38.0;

/// 壳层融合态标准 `48px` 标签栏的顶部留白（`48px - 38px = 10px`）。
pub const SHELL_CHROME_TOP_INSET: f32 = 10.0;

/// 壳层融合态紧凑高度（如 `36px` DevTools 顶栏或分屏内嵌条）保留的最小顶部留白（`4px`）。
pub const SHELL_CHROME_COMPACT_MIN_TOP_INSET: f32 = 4.0;

/// 壳层融合态首标签左侧最小留白（不小于外凹圆角半径 `8px`，避免左外凹角被左边界裁切）。
pub const SHELL_CHROME_LEFT_INSET: f32 = SHELL_CHROME_CORNER_RADIUS;

/// 相邻非激活标签间竖直分隔线宽度（`1px`）。
pub const SHELL_CHROME_DIVIDER_WIDTH: f32 = 1.0;

/// 相邻非激活标签间竖直分隔线高度（`16px`）。
pub const SHELL_CHROME_DIVIDER_HEIGHT: f32 = 16.0;

/// 标签前置 `WidgetIcon` 槽位光学尺寸（`16×16`）。
pub const SHELL_CHROME_ICON_SIZE: f32 = 16.0;

/// 标签前置图标距卡片左缘的内边距（`12px`）。
pub const SHELL_CHROME_ICON_LEFT_INSET: f32 = 12.0;

/// 标签前置图标与标题文本之间的水平间距（`8px`）。
pub const SHELL_CHROME_ICON_LABEL_GAP: f32 = 8.0;

/// 标签关闭按钮独立命中盒边长（`24×24`，内部居中 `12×12` 叉号图标）。
pub const SHELL_CHROME_CLOSE_HIT_SIZE: f32 = 24.0;

/// 标签关闭按钮内部叉号图标盒尺寸（`12×12`）。
pub const SHELL_CHROME_CLOSE_GLYPH_SIZE: f32 = 12.0;

/// 标签关闭按钮悬停/按压背景框圆角半径（`4px`）。
pub const SHELL_CHROME_CLOSE_RADIUS: f32 = BUTTON_RADIUS;

/// 共享 `ShellChrome` 标签标题字号（`BODY = 14.0px`）。
pub const SHELL_CHROME_FONT_SIZE: f32 = unbound_theme::typography::font_size::BODY;

/// 共享 `ShellChrome` 激活标签字重（`600` SemiBold）。
pub const SHELL_CHROME_ACTIVE_FONT_WEIGHT: u16 = 600;

/// 共享 `ShellChrome` 非激活标签字重（`400` Regular）。
pub const SHELL_CHROME_INACTIVE_FONT_WEIGHT: u16 = 400;

/// 共享 `ShellChrome` 标签视觉语义令牌集合。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShellChromeTabTokens {
    /// 激活标签卡片填充令牌（attached 为 `CHROME_SURFACE`，detached 为 `SURFACE_RAISED`）。
    pub active_fill: Token,
    /// 非激活静息态填充令牌（默认 `NONE` 透明）。
    pub inactive_fill: Token,
    /// 非激活悬停态填充令牌（`NAV_HOVER`）。
    pub hover_fill: Token,
    /// 非激活按压态填充令牌（`PRESSED`）。
    pub pressed_fill: Token,
    /// 相邻非激活标签间 `1×16px` 竖线令牌（`DIVIDER`）。
    pub divider: Token,
    /// 激活态标题与前置图标前景色（`TEXT_PRIMARY`）。
    pub text_active: Token,
    /// 非激活态标题与前置图标前景色（`TEXT_SECONDARY`）。
    pub text_inactive: Token,
    /// 禁用态标题与图标前景色（`TEXT_DISABLED`）。
    pub text_disabled: Token,
    /// 关闭按钮静息/悬停前景色（`TEXT_PRIMARY`）。
    pub close_fg: Token,
    /// 关闭按钮非激活态前景色（`TEXT_SECONDARY`）。
    pub close_fg_inactive: Token,
    /// 关闭按钮悬停背景框令牌（`HOVER`）。
    pub close_hover_bg: Token,
    /// 关闭按钮按压背景框令牌（`PRESSED`）。
    pub close_pressed_bg: Token,
}

impl ShellChromeTabTokens {
    /// 默认 attached 融合态令牌集（激活标签与底部外凹圆角共享 [`Token::CHROME_SURFACE`]）。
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

    /// 无底部横带 detached 浮起态令牌集（激活标签采用 [`Token::SURFACE_RAISED`]）。
    #[must_use]
    pub const fn detached() -> Self {
        Self {
            active_fill: Token::SURFACE_RAISED,
            ..Self::attached()
        }
    }
}

/// 计算 attached `ShellChrome` 标签栏的顶部留白高度。
///
/// - 标准 `48px` 融合态精确返回 `10.0px`（卡片高度 `38.0px`），保持既有像素级零回归；
/// - 紧凑高度（`< SHELL_CHROME_ITEM_HEIGHT + SHELL_CHROME_COMPACT_MIN_TOP_INSET`，如 `36px`）
///   保留最小 `4.0px` 顶部留白（卡片高度 `32.0px`），避免顶缘贴死且与工具栏图标视觉协调。
#[must_use]
pub fn shell_chrome_attached_top_inset(strip_height: f32) -> f32 {
    let max_safe = (strip_height - 1.0).max(0.0);
    let min_top = SHELL_CHROME_COMPACT_MIN_TOP_INSET.min(max_safe);
    (strip_height - SHELL_CHROME_ITEM_HEIGHT).clamp(min_top, SHELL_CHROME_TOP_INSET)
}

/// 解析 `ShellChrome` 标签卡片四角圆角半径。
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

/// 按激活态与指针交互阶段解析 `ShellChrome` 标签卡片背景填充令牌。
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

/// 解析 `ShellChrome` 标签文本语义样式 `(foreground_token, font_size, font_weight)`。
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

/// 发射单个 `ShellChrome` 标签卡片底面图元（单图元 `RoundedRect`，支持可选高亮描边）。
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

/// 发射相邻非激活标签右侧的 `1×16px` 垂直分隔线（恒定输出 1 个图元，隐藏时 `opacity = 0.0`）。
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

/// 发射激活标签底边左右两侧的 `8px` 解析外凹圆角（恒定输出 2 个图元，隐藏时 `opacity = 0.0`）。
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

/// 在关闭按钮热区内发射居中的 `×` 解析双交叉描边（不发射背景框）。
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
    // Win11 标准 `12×12` 关闭叉号图标盒内对角线跨度取 `8.0px`（落在 `8.0..=9.0px` 区间），
    // 兼顾 100% 与高 DPI 下的锐利度。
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

/// 发射共享标签关闭按钮图元：恒定 1 个 `4px` 圆角五态悬停/按压底框 + 2 条居中 `×` 解析交叉描边。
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
