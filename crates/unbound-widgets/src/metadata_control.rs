//! 元数据条目栏（`MetadataControl`）。
//!
//! 对齐 Windows Community Toolkit 8.2 `MetadataControl`：
//! 将多条轻量元数据标签以分隔符（默认 `" • "`）拼接为单行摘要栏，并在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{focus_ring, glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 外框圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const BAR_RADIUS: f32 = 4.0;
/// 水平内边距（逻辑像素）。
const BAR_PADDING_X: f32 = 8.0;
/// 元数据文本字号（逻辑像素）。
const META_FONT_SIZE: f32 = 12.0;

/// 单条元数据项。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MetadataItem {
    /// 展示文本。
    pub label: String,
    /// 可选无障碍朗读标签。
    pub accessible_label: Option<String>,
}

impl MetadataItem {
    /// 创建一个元数据项。
    #[must_use]
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            accessible_label: None,
        }
    }

    /// 设置自定义无障碍朗读标签。
    #[must_use]
    pub fn with_accessible_label(mut self, label: impl Into<String>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }
}

/// 元数据条目栏的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct MetadataControlDesc {
    /// 条目栏外框矩形。
    pub rect: Rect,
    /// 元数据条目列表。
    pub items: Vec<MetadataItem>,
    /// 条目之间的分隔符（默认 `" • "`）。
    pub separator: String,
    /// 无障碍名称。
    pub label: String,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl MetadataControlDesc {
    /// 创建指定外框与条目列表的元数据条目栏描述符。
    #[must_use]
    pub fn new(rect: Rect, items: Vec<MetadataItem>) -> Self {
        Self {
            rect,
            items,
            separator: " • ".to_owned(),
            label: "MetadataControl".to_owned(),
            z: 710.0,
        }
    }

    /// 设置条目分隔符。
    #[must_use]
    pub fn with_separator(mut self, separator: impl Into<String>) -> Self {
        self.separator = separator.into();
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub const fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 拼接全部非空条目为单行展示字符串。
    #[must_use]
    pub fn formatted_text(&self) -> String {
        let mut out = String::new();
        for item in &self.items {
            if item.label.is_empty() {
                continue;
            }
            if !out.is_empty() {
                out.push_str(&self.separator);
            }
            out.push_str(&item.label);
        }
        out
    }

    /// 与 WinUI 3 WCT `MetadataControl` 对齐的默认样例描述符。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(
            rect,
            vec![
                MetadataItem::new("WinUI 3"),
                MetadataItem::new("WCT 8.2"),
                MetadataItem::new("MIT"),
            ],
        )
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射元数据条目栏图元（不含文本字形塑形）。
#[must_use]
pub fn emit_metadata_control(
    node: u64,
    desc: &MetadataControlDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_metadata_control_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射元数据条目栏图元，并通过外部字形塑形回调绘制拼接后的元数据文本。
#[must_use]
pub fn emit_metadata_control_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &MetadataControlDesc,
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
        Token::TEXT_SECONDARY
    };

    let mut primitives = Vec::with_capacity(2);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        BAR_RADIUS,
        bg,
        border,
        1.0,
        0.0,
        base_z,
    ));

    let formatted = desc.formatted_text();
    let origin = Vec2::new(
        desc.rect.origin.x + BAR_PADDING_X,
        desc.rect.origin.y + (desc.rect.height() - META_FONT_SIZE).max(0.0) * 0.5,
    );
    let quads = shape(&formatted, origin, META_FONT_SIZE);
    emit_glyphs(
        &quads,
        text_color,
        base_z.saturating_add(1),
        &mut primitives,
        &mut payloads,
    );

    primitives.push(focus_ring(
        desc.rect,
        BAR_RADIUS,
        Token::FOCUS_RING,
        2.0,
        base_z.saturating_add(4),
        state.focused && !disabled,
    ));

    let a11y_name = if formatted.is_empty() {
        desc.label.clone()
    } else {
        formatted
    };

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(
                Shape::Rounded {
                    radii: [BAR_RADIUS; 4],
                },
            )
        }),
        a11y: Some(A11yNode::new(Role::Group, a11y_name, desc.rect).disabled(disabled)),
        focusable: !disabled,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::metadata_control::{emit_metadata_control, MetadataControlDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_joins_items_with_bullet_separator() {
        let desc = MetadataControlDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 28.0));
        assert_eq!(desc.formatted_text(), "WinUI 3 • WCT 8.2 • MIT");
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = MetadataControlDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 28.0));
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
                        counts.push(emit_metadata_control(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
