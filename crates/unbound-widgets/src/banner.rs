//! 顶部全宽全局状态横幅（Banner，例如热重载或设备丢失提示）。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::alert::Severity;
use crate::primitive::{curve_stroke, glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 顶部全宽 [`Banner`] 描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct BannerDesc {
    /// 边界矩形。
    pub rect: Rect,
    /// 横幅消息。
    pub message: String,
    /// 严重级别色调。
    pub severity: Severity,
    /// 基础 z-index。
    pub z: u16,
}

impl BannerDesc {
    /// 创建横幅描述符。
    #[must_use]
    pub fn new(rect: Rect, message: impl Into<String>, severity: Severity) -> Self {
        Self {
            rect,
            message: message.into(),
            severity,
            z: 700,
        }
    }
}

/// 发射 Win11 `InfoBar` 规范横幅（柔和背景 + 1px 微弱描边 + 16×16 圆形状态徽章 + Subtle 关闭按钮 + 焦点环）。
#[must_use]
pub fn emit_banner(
    node: u64,
    desc: &BannerDesc,
    state: ControlState,
    label_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(8 + label_glyphs.len());
    let mut payloads = Vec::with_capacity(4 + label_glyphs.len());

    let (fill, accent) = match desc.severity {
        Severity::Info => (Token::INFO_SOFT, Token::INFO),
        Severity::Success => (Token::SUCCESS_SOFT, Token::SUCCESS),
        Severity::Warning => (Token::WARNING_SOFT, Token::WARNING),
        Severity::Error => (Token::ERROR_SOFT, Token::ERROR),
    };
    let hovered = state.phase == PointerPhase::Hovered;
    let pressed = state.phase == PointerPhase::Pressed;
    // 容器圆角与描边对齐 WinUI `InfoBar`：`ControlCornerRadius = 4`，柔和背景 + 1px `CARD_BORDER` 微弱描边。
    primitives.push(outlined(
        desc.rect,
        4.0,
        fill,
        Token::CARD_BORDER,
        1.0,
        0.0,
        desc.z,
    ));

    // 左侧 16×16 圆形语义状态徽章（替代旧版 4px 粗竖条）。
    let badge_size = 16.0;
    let badge_r = Rect::new(
        desc.rect.origin.x + 14.0,
        desc.rect.origin.y + (desc.rect.height() - badge_size) * 0.5,
        badge_size,
        badge_size,
    );
    primitives.push(surface(badge_r, badge_size * 0.5, accent, desc.z + 1));

    // 圆形徽章内部语义符号（固定图元数，跨 24 态保持结构恒定）。
    let bx = badge_r.center().x;
    let by = badge_r.center().y;
    match desc.severity {
        Severity::Info => {
            primitives.push(surface(
                Rect::new(bx - 1.0, by - 4.2, 2.0, 2.0),
                1.0,
                Token::ON_PRIMARY,
                desc.z + 2,
            ));
            curve_stroke(
                [bx, by - 1.0],
                [bx, by + 4.0],
                1.5,
                Token::ON_PRIMARY,
                desc.z + 2,
                &mut primitives,
                &mut payloads,
            );
        }
        Severity::Success => {
            curve_stroke(
                [bx - 3.5, by + 0.2],
                [bx - 1.0, by + 2.8],
                1.5,
                Token::ON_PRIMARY,
                desc.z + 2,
                &mut primitives,
                &mut payloads,
            );
            curve_stroke(
                [bx - 1.0, by + 2.8],
                [bx + 3.8, by - 2.6],
                1.5,
                Token::ON_PRIMARY,
                desc.z + 2,
                &mut primitives,
                &mut payloads,
            );
        }
        Severity::Warning => {
            curve_stroke(
                [bx, by - 4.0],
                [bx, by + 1.0],
                1.5,
                Token::ON_PRIMARY,
                desc.z + 2,
                &mut primitives,
                &mut payloads,
            );
            primitives.push(surface(
                Rect::new(bx - 1.0, by + 2.5, 2.0, 2.0),
                1.0,
                Token::ON_PRIMARY,
                desc.z + 2,
            ));
        }
        Severity::Error => {
            curve_stroke(
                [bx - 3.0, by - 3.0],
                [bx + 3.0, by + 3.0],
                1.5,
                Token::ON_PRIMARY,
                desc.z + 2,
                &mut primitives,
                &mut payloads,
            );
            curve_stroke(
                [bx + 3.0, by - 3.0],
                [bx - 3.0, by + 3.0],
                1.5,
                Token::ON_PRIMARY,
                desc.z + 2,
                &mut primitives,
                &mut payloads,
            );
        }
    }

    // 右侧关闭按钮采用透明 Subtle 风格（悬停/按下呈现淡薄纱，去掉实心亮色方块）。
    let close_size = 24.0_f32.min(desc.rect.height().max(16.0));
    let close_r = Rect::new(
        desc.rect.max().x - close_size - 8.0,
        desc.rect.origin.y + (desc.rect.height() - close_size) * 0.5,
        close_size,
        close_size,
    );
    let close_fill = if state.disabled {
        Token::NONE
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::NONE
    };
    let close_ink = if state.disabled {
        Token::TEXT_DISABLED
    } else if hovered || pressed {
        Token::TEXT_PRIMARY
    } else {
        Token::TEXT_SECONDARY
    };
    primitives.push(surface(close_r, 4.0, close_fill, desc.z + 1));
    let cx = close_r.center().x;
    let cy = close_r.center().y;
    curve_stroke(
        [cx - 3.5, cy - 3.5],
        [cx + 3.5, cy + 3.5],
        1.25,
        close_ink,
        desc.z + 2,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        [cx + 3.5, cy - 3.5],
        [cx - 3.5, cy + 3.5],
        1.25,
        close_ink,
        desc.z + 2,
        &mut primitives,
        &mut payloads,
    );

    let focus_visual = (state.focus_visible)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, 4.0));

    if !label_glyphs.is_empty() {
        glyphs(
            label_glyphs,
            Token::TEXT_PRIMARY,
            desc.z + 3,
            &mut primitives,
            &mut payloads,
        );
    }

    let hit = (!state.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
            .with_cursor(CursorKind::Pointer)
    });
    let a11y = A11yNode::new(Role::Alert, desc.message.clone(), desc.rect).disabled(state.disabled);

    WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !state.disabled,
        focus_visual,
        ..Default::default()
    }
}
