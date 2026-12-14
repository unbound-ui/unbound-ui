//! 属性调尺寸手柄（`PropertySizer`）。
//!
//! 对齐 Windows Community Toolkit 8.2 `PropertySizer`：继承 `SizerBase` 拖拽交互，
//! 将用户拖拽增量直接映射到外部数值属性（如侧栏宽度、面板高度），并钳制在
//! `[minimum, maximum]` 区间内。

use accesskit::Role;
use unbound_a11y::{A11yAction, A11yActions, A11yNode};
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::Rect;
use unbound_theme::Token;

use crate::primitive::surface;
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 手柄胶囊圆角半径。
const THUMB_RADIUS: f32 = 2.0;
/// 手柄胶囊默认粗细（逻辑像素）。
const THUMB_THICKNESS: f32 = 4.0;
/// 手柄胶囊默认长度（逻辑像素）。
const THUMB_LENGTH: f32 = 24.0;

/// 调尺寸手柄方向。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SizerOrientation {
    /// 垂直条（左右拖拽调节宽度）。
    #[default]
    Vertical,
    /// 水平条（上下拖拽调节高度）。
    Horizontal,
}

/// 属性调尺寸手柄的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct PropertySizerDesc {
    /// 手柄命中与绘制矩形。
    pub rect: Rect,
    /// 方向（默认垂直条，左右拖拽）。
    pub orientation: SizerOrientation,
    /// 当前绑定数值。
    pub binding_value: f32,
    /// 数值下限。
    pub minimum: f32,
    /// 数值上限。
    pub maximum: f32,
    /// 是否反转拖拽方向。
    pub is_drag_inverted: bool,
    /// 无障碍名称。
    pub label: String,
    /// 绘制深度。
    pub z: f32,
}

impl PropertySizerDesc {
    /// 创建属性调尺寸手柄描述符。
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            orientation: SizerOrientation::Vertical,
            binding_value: 240.0,
            minimum: 120.0,
            maximum: 480.0,
            is_drag_inverted: false,
            label: "PropertySizer".to_owned(),
            z: 716.0,
        }
    }

    /// 设置方向。
    #[must_use]
    pub const fn with_orientation(mut self, orientation: SizerOrientation) -> Self {
        self.orientation = orientation;
        self
    }

    /// 设置当前值与 `[minimum, maximum]` 范围。
    #[must_use]
    pub const fn with_range(mut self, value: f32, minimum: f32, maximum: f32) -> Self {
        self.binding_value = value;
        self.minimum = minimum;
        self.maximum = maximum;
        self
    }

    /// 设置是否反转拖拽方向。
    #[must_use]
    pub const fn with_drag_inverted(mut self, inverted: bool) -> Self {
        self.is_drag_inverted = inverted;
        self
    }

    /// 根据拖拽增量计算钳制后的新绑定值。
    #[must_use]
    pub fn apply_drag_delta(&self, delta: f32) -> f32 {
        let signed = if self.is_drag_inverted { -delta } else { delta };
        (self.binding_value + signed).clamp(self.minimum, self.maximum)
    }

    /// 与 WinUI 3 WCT `PropertySizer` 1:1 像素对齐的默认样例描述符。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect).with_orientation(SizerOrientation::Vertical)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射属性调尺寸手柄图元。
#[must_use]
pub fn emit_property_sizer(
    node: u64,
    desc: &PropertySizerDesc,
    state: ControlState,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let track_bg = if disabled {
        Token::NONE
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::NONE
    };
    let thumb_color = if disabled {
        Token::TEXT_DISABLED
    } else if pressed || state.selected {
        Token::PRIMARY
    } else if hovered {
        Token::TEXT_PRIMARY
    } else {
        Token::TEXT_SECONDARY
    };

    let (tw, th) = match desc.orientation {
        SizerOrientation::Vertical => (
            THUMB_THICKNESS.min(desc.rect.width().max(2.0)),
            THUMB_LENGTH.min((desc.rect.height() - 8.0).max(8.0)),
        ),
        SizerOrientation::Horizontal => (
            THUMB_LENGTH.min((desc.rect.width() - 8.0).max(8.0)),
            THUMB_THICKNESS.min(desc.rect.height().max(2.0)),
        ),
    };
    let thumb_rect = Rect::new(
        desc.rect.origin.x + (desc.rect.width() - tw) * 0.5,
        desc.rect.origin.y + (desc.rect.height() - th) * 0.5,
        tw,
        th,
    );

    let primitives = vec![
        surface(desc.rect, THUMB_RADIUS, track_bg, base_z),
        surface(thumb_rect, THUMB_RADIUS, thumb_color, base_z.saturating_add(1)),
    ];

    let cursor = match desc.orientation {
        SizerOrientation::Vertical => CursorKind::ResizeEastWest,
        SizerOrientation::Horizontal => CursorKind::ResizeNorthSouth,
    };
    let hit = (!disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect)
            .with_shape(Shape::Rect)
            .with_cursor(cursor)
    });
    let mut sizer_a11y = A11yNode::new(
        Role::Splitter,
        if desc.label.trim().is_empty() {
            "Resize handle".to_owned()
        } else {
            desc.label.clone()
        },
        desc.rect,
    )
    .disabled(disabled)
    .with_focusable(!disabled);
    if !disabled {
        sizer_a11y = sizer_a11y.with_actions(A11yActions::from_iter([
            A11yAction::Focus,
            A11yAction::Increment,
            A11yAction::Decrement,
        ]));
    }
    let a11y = Some(sizer_a11y);

    WidgetOutput {
        primitives,
        payloads: Vec::new(),
        clips: Vec::new(),
        hit,
        a11y,
        focusable: !disabled,
        focus_visual: (state.focus_visible && !disabled)
            .then(|| crate::FocusVisualSpec::standard(desc.rect, THUMB_RADIUS)),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn property_sizer_clamps_and_inverts_drag_delta() {
        let desc = PropertySizerDesc::new(Rect::new(0.0, 0.0, 12.0, 96.0))
            .with_range(200.0, 100.0, 300.0)
            .with_drag_inverted(true);
        assert!((desc.apply_drag_delta(40.0) - 160.0).abs() < 0.01);
        assert!((desc.apply_drag_delta(200.0) - 100.0).abs() < 0.01);
    }

    #[test]
    fn property_sizer_stable_shape() {
        let desc = PropertySizerDesc::default_parity(Rect::new(0.0, 0.0, 12.0, 96.0));
        let base = emit_property_sizer(1, &desc, ControlState::default()).primitives.len();
        for st in [
            ControlState { phase: PointerPhase::Hovered, ..Default::default() },
            ControlState { phase: PointerPhase::Pressed, ..Default::default() },
            ControlState { focused: true, ..Default::default() },
            ControlState { disabled: true, ..Default::default() },
        ] {
            assert_eq!(emit_property_sizer(1, &desc, st).primitives.len(), base);
        }
    }
}
