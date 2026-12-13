//! 启动闪屏窗口宿主预览（`SplashScreen`）。
//!
//! 对齐 WinUIEx `SplashScreen`：呈现品牌徽标占位、应用标题与启动进度条，
//! 并在 24 态下维持恒定图元数。

use accesskit::{Live, Role};
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 闪屏外框圆角半径（对齐 WinUI `OverlayCornerRadius = 8.0`）。
const PANEL_RADIUS: f32 = 8.0;
/// 品牌徽标内核圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const MARK_RADIUS: f32 = 4.0;
/// 启动进度条圆角半径。
const BAR_RADIUS: f32 = 0.0;
/// 闪屏内边距（逻辑像素）。
const PANEL_PADDING: f32 = 12.0;
/// 品牌徽标尺寸（逻辑像素）。
const BADGE_SIZE: f32 = 36.0;
/// 应用标题字号（逻辑像素）。
const TITLE_FONT_SIZE: f32 = 14.0;
/// 启动状态副标题字号（逻辑像素）。
const STATUS_FONT_SIZE: f32 = 11.0;
/// 启动进度条高度（逻辑像素）。
const PROGRESS_HEIGHT: f32 = 4.0;

/// 启动闪屏窗口描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct SplashScreenDesc {
    /// 闪屏外框矩形。
    pub rect: Rect,
    /// 应用标题文本。
    pub title: String,
    /// 启动状态提示文本。
    pub status: String,
    /// 启动加载进度（归一化到 `0.0..=1.0`）。
    pub progress: f32,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl SplashScreenDesc {
    /// 创建启动闪屏描述符。
    #[must_use]
    pub fn new(rect: Rect, title: impl Into<String>) -> Self {
        Self {
            rect,
            title: title.into(),
            status: "Loading...".to_owned(),
            progress: 0.6,
            z: 100.0,
        }
    }

    /// 设置启动状态提示文本。
    #[must_use]
    pub fn with_status(mut self, status: impl Into<String>) -> Self {
        self.status = status.into();
        self
    }

    /// 设置启动加载进度（钳制到 `0.0..=1.0`）。
    #[must_use]
    pub fn with_progress(mut self, progress: f32) -> Self {
        self.progress = progress.clamp(0.0, 1.0);
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（适配 `220x112`，标题 `"Unbound Studio"`）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "Unbound Studio")
            .with_status("Loading modules...")
            .with_progress(0.6)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射启动闪屏图元（不含文本字形塑形）。
#[must_use]
pub fn emit_splash_screen(
    node: u64,
    desc: &SplashScreenDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_splash_screen_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射启动闪屏图元，并通过外部字形塑形回调绘制标题与状态文本。
#[must_use]
pub fn emit_splash_screen_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &SplashScreenDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let panel_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::CARD_BG
    };
    let panel_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CARD_BORDER
    };
    let badge_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if pressed {
        Token::PRIMARY_PRESSED
    } else if hovered {
        Token::PRIMARY_HOVER
    } else {
        Token::PRIMARY
    };
    let badge_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::PRIMARY
    };
    let mark_color = if disabled {
        Token::CONTROL_DISABLED_THUMB
    } else {
        Token::ON_PRIMARY
    };
    let track_color = if disabled {
        Token::SLIDER_TRACK_DISABLED
    } else {
        Token::CONTROL_TRACK
    };
    let fill_color = if disabled {
        Token::SLIDER_FILL_DISABLED
    } else {
        Token::PRIMARY
    };
    let title_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let status_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };

    let inner_x = desc.rect.origin.x + PANEL_PADDING;
    let inner_y = desc.rect.origin.y + PANEL_PADDING;
    let inner_w = (desc.rect.width() - PANEL_PADDING * 2.0).max(0.0);
    let inner_h = (desc.rect.height() - PANEL_PADDING * 2.0).max(0.0);

    let badge_size = BADGE_SIZE.min(inner_h);
    let badge_rect = Rect::new(inner_x, inner_y, badge_size, badge_size);
    let mark_inset = (badge_size * 0.28).max(2.0);
    let mark_side = (badge_size - mark_inset * 2.0).max(0.0);
    let mark_rect = Rect::new(
        badge_rect.origin.x + mark_inset,
        badge_rect.origin.y + mark_inset,
        mark_side,
        mark_side,
    );

    let progress = desc.progress.clamp(0.0, 1.0);
    let track_y = inner_y + (inner_h - PROGRESS_HEIGHT).max(0.0);
    let track_rect = Rect::new(inner_x, track_y, inner_w, PROGRESS_HEIGHT);
    let fill_rect = Rect::new(inner_x, track_y, inner_w * progress, PROGRESS_HEIGHT);

    let mut primitives = Vec::with_capacity(6);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        PANEL_RADIUS,
        panel_bg,
        panel_border,
        1.0,
        0.0,
        base_z,
    ));
    primitives.push(outlined(
        badge_rect,
        PANEL_RADIUS,
        badge_bg,
        badge_border,
        1.0,
        0.0,
        base_z.saturating_add(1),
    ));
    primitives.push(surface(
        mark_rect,
        MARK_RADIUS,
        mark_color,
        base_z.saturating_add(2),
    ));
    primitives.push(surface(
        track_rect,
        BAR_RADIUS,
        track_color,
        base_z.saturating_add(2),
    ));
    primitives.push(surface(
        fill_rect,
        BAR_RADIUS,
        fill_color,
        base_z.saturating_add(3),
    ));

    let text_x = inner_x + badge_size + 10.0;
    let text_z = base_z.saturating_add(3);
    let title_quads = shape(&desc.title, Vec2::new(text_x, inner_y + 2.0), TITLE_FONT_SIZE);
    emit_glyphs(&title_quads, title_color, text_z, &mut primitives, &mut payloads);

    let status_quads = shape(
        &desc.status,
        Vec2::new(text_x, inner_y + TITLE_FONT_SIZE + 8.0),
        STATUS_FONT_SIZE,
    );
    emit_glyphs(
        &status_quads,
        status_color,
        text_z,
        &mut primitives,
        &mut payloads,
    );

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, PANEL_RADIUS));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(
                Shape::Rounded {
                    radii: [PANEL_RADIUS; 4],
                    corner_n: 2.0,
                },
            )
        }),
        a11y: Some(A11yNode::new(Role::Status, if desc.title.trim().is_empty() { "Splash screen".to_owned() } else { desc.title.clone() }, desc.rect).with_live(Live::Polite).disabled(disabled)),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::splash_screen::{emit_splash_screen, SplashScreenDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_sets_title_and_clamps_progress() {
        let desc = SplashScreenDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 112.0));
        assert_eq!(desc.title, "Unbound Studio");
        assert_eq!(desc.clone().with_progress(2.0).progress, 1.0);
        assert_eq!(desc.with_progress(-0.5).progress, 0.0);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = SplashScreenDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 112.0));
        let mut counts = Vec::with_capacity(24);
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let state = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        counts.push(emit_splash_screen(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
