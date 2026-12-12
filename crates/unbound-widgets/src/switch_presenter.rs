//! 条件切换呈现器（`SwitchPresenter`）。
//!
//! 对齐 Windows Community Toolkit 8.2 `SwitchPresenter`：根据当前 `value` 在一组
//! [`SwitchCase`] 分支中匹配并呈现对应的内容视图，未命中时回退至默认分支。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 容器圆角半径。
const SURFACE_RADIUS: f32 = 6.0;
/// 标题字号。
const CONTENT_FONT_SIZE: f32 = 13.0;

/// 单个条件分支。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SwitchCase {
    /// 匹配键值。
    pub value: String,
    /// 命中该分支时展示的文本内容。
    pub content: String,
}

impl SwitchCase {
    /// 创建条件分支。
    #[must_use]
    pub fn new(value: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            content: content.into(),
        }
    }
}

/// 条件切换呈现器的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct SwitchPresenterDesc {
    /// 外框矩形。
    pub rect: Rect,
    /// 当前激活的匹配值。
    pub active_value: String,
    /// 候选分支列表。
    pub cases: Vec<SwitchCase>,
    /// 未命中任何分支时的默认回退文本。
    pub default_content: String,
    /// 无障碍名称。
    pub label: String,
    /// 绘制深度。
    pub z: f32,
}

impl SwitchPresenterDesc {
    /// 创建条件切换呈现器描述符。
    #[must_use]
    pub fn new(rect: Rect, active_value: impl Into<String>, cases: Vec<SwitchCase>) -> Self {
        Self {
            rect,
            active_value: active_value.into(),
            cases,
            default_content: "Default".to_owned(),
            label: "SwitchPresenter".to_owned(),
            z: 713.0,
        }
    }

    /// 设置默认回退文本。
    #[must_use]
    pub fn with_default_content(mut self, content: impl Into<String>) -> Self {
        self.default_content = content.into();
        self
    }

    /// 解析当前应呈现的内容文本。
    #[must_use]
    pub fn resolved_content(&self) -> &str {
        self.cases
            .iter()
            .find(|c| c.value == self.active_value)
            .map_or(self.default_content.as_str(), |c| c.content.as_str())
    }

    /// 与 WinUI 3 WCT `SwitchPresenter` 1:1 像素对齐的默认样例描述符。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(
            rect,
            "Ready",
            vec![
                SwitchCase::new("Loading", "Loading..."),
                SwitchCase::new("Ready", "Case: Ready"),
                SwitchCase::new("Error", "Error state"),
            ],
        )
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射条件切换呈现器图元（不含文本字形塑形）。
#[must_use]
pub fn emit_switch_presenter(
    node: u64,
    desc: &SwitchPresenterDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_switch_presenter_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射条件切换呈现器图元，并通过外部字形塑形回调绘制命中分支的文本。
#[must_use]
pub fn emit_switch_presenter_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &SwitchPresenterDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if state.selected {
        Token::PRIMARY_SOFT
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CARD_BG
    };
    let border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CARD_BORDER
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let mut primitives = Vec::with_capacity(4);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        SURFACE_RADIUS,
        bg,
        border,
        1.0,
        0.0,
        base_z,
    ));

    let content = desc.resolved_content();
    if !content.is_empty() && desc.rect.width() > 8.0 && desc.rect.height() > 8.0 {
        let est_w = content.chars().count() as f32 * (CONTENT_FONT_SIZE * 0.54);
        let tx = desc.rect.origin.x + ((desc.rect.width() - est_w) * 0.5).max(8.0);
        let ty = desc.rect.origin.y + (desc.rect.height() - CONTENT_FONT_SIZE) * 0.5;
        let quads = shape(content, Vec2::new(tx, ty), CONTENT_FONT_SIZE);
        emit_glyphs(&quads, text_color, base_z.saturating_add(1), &mut primitives, &mut payloads);
    }

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, SURFACE_RADIUS));

    let hit = (!disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(Shape::Rect)
    });
    let a11y = Some(
        A11yNode::new(Role::Group, desc.label.clone(), desc.rect)
            .with_description(content.to_owned())
            .disabled(disabled),
    );

    WidgetOutput {
        primitives,
        payloads,
        clips: Vec::new(),
        hit,
        a11y,
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switch_presenter_matches_case_or_falls_back() {
        let mut desc = SwitchPresenterDesc::default_parity(Rect::new(0.0, 0.0, 180.0, 48.0));
        assert_eq!(desc.resolved_content(), "Case: Ready");
        desc.active_value = "Unknown".to_owned();
        assert_eq!(desc.resolved_content(), "Default");
    }

    #[test]
    fn switch_presenter_stable_shape() {
        let desc = SwitchPresenterDesc::default_parity(Rect::new(0.0, 0.0, 180.0, 48.0));
        let base = emit_switch_presenter(1, &desc, ControlState::default()).primitives.len();
        for st in [
            ControlState { phase: PointerPhase::Hovered, ..Default::default() },
            ControlState { focused: true, ..Default::default() },
            ControlState { disabled: true, ..Default::default() },
        ] {
            assert_eq!(emit_switch_presenter(1, &desc, st).primitives.len(), base);
        }
    }
}
