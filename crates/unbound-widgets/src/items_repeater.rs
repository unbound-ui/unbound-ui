//! 数据驱动条目重复器（`ItemsRepeater`）。
//!
//! 对齐 WinUI 3 `ItemsRepeater`：按固定间距垂直排列一组独立的圆角卡片条目，
//! 并在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};
use crate::ergonomics::{AlignX, AlignY, TextCtx, UiWidget};

/// 单张卡片圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const CARD_RADIUS: f32 = 4.0;
/// 卡片文本水平内边距（逻辑像素）。
const CARD_TEXT_INSET: f32 = 10.0;
/// 卡片文本字号（逻辑像素）。
const ITEM_FONT_SIZE: f32 = 14.0;
/// 默认单张卡片高度（逻辑像素）。
const DEFAULT_CARD_HEIGHT: f32 = 30.0;

/// 条目重复器描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct ItemsRepeaterDesc {
    /// 容器外框矩形。
    pub rect: Rect,
    /// 条目文本列表。
    pub items: Vec<String>,
    /// 相邻卡片之间的间距（逻辑像素）。
    pub spacing: f32,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl ItemsRepeaterDesc {
    /// 创建条目重复器描述符。
    #[must_use]
    pub fn new(rect: Rect, items: Vec<String>) -> Self {
        Self {
            rect,
            items,
            spacing: 4.0,
            z: 100.0,
        }
    }

    /// 设置卡片间距。
    #[must_use]
    pub fn with_spacing(mut self, spacing: f32) -> Self {
        self.spacing = spacing.max(0.0);
        self
    }

    /// 使用显式稳定业务键生成条目重复器的声明式 FLIP 布局过渡快照。
    #[must_use]
    pub fn layout_transition_snapshot_with_keys(
        &self,
        item_keys: &[u64],
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        let item_count = self.items.len();
        let fallback_keys = if item_keys.len() < item_count {
            crate::layout_transition::stable_layout_item_keys_from_labels(
                "items_repeater",
                &self.items,
            )
        } else {
            Vec::new()
        };
        let gap = self.spacing.max(0.0);
        let total_gap = gap * item_count.saturating_sub(1) as f32;
        let usable_h = (self.rect.height() - total_gap).max(0.0);
        let card_h = if item_count > 0 && usable_h > 0.0 {
            (usable_h / item_count as f32).min(DEFAULT_CARD_HEIGHT)
        } else {
            DEFAULT_CARD_HEIGHT
        };
        let mut items = Vec::with_capacity(item_count);
        for (i, &fallback_key) in fallback_keys.iter().enumerate().take(item_count) {
            let y = i as f32 * (card_h + gap);
            let local_rect = Rect::new(0.0, y, self.rect.width(), card_h);
            let key = item_keys.get(i).copied().unwrap_or(fallback_key);
            items.push(unbound_anim::LayoutItemSnapshot::new(key, local_rect, true));
        }
        crate::layout_transition::WidgetLayoutTransitionSnapshot {
            viewport_rect: self.rect,
            scroll_offset: Vec2::ZERO,
            axis: unbound_anim::LayoutTransitionAxis::Vertical,
            items,
            suppression: crate::layout_transition::ReorderSuppressionSignal::none(),
        }
    }

    /// 基于稳定条目文本标签生成条目重复器的声明式 FLIP 布局过渡快照。
    #[must_use]
    pub fn layout_transition_snapshot(
        &self,
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        self.layout_transition_snapshot_with_keys(&[])
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（3 张独立卡片，间距 `4.0`）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(
            rect,
            vec![
                "Repeater 1".to_owned(),
                "Repeater 2".to_owned(),
                "Repeater 3".to_owned(),
            ],
        )
        .with_spacing(4.0)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射条目重复器图元（不含文本字形塑形）。
#[must_use]
pub fn emit_items_repeater(
    node: u64,
    desc: &ItemsRepeaterDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_items_repeater_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射条目重复器图元，并通过外部字形塑形回调绘制每张卡片的文本。
#[must_use]
pub fn emit_items_repeater_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &ItemsRepeaterDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let card_bg = if disabled {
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
    let card_border = if disabled {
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

    let item_count = desc.items.len();
    let gap = desc.spacing.max(0.0);
    let total_gap = gap * item_count.saturating_sub(1) as f32;
    let usable_h = (desc.rect.height() - total_gap).max(0.0);
    let card_h = if item_count > 0 && usable_h > 0.0 {
        (usable_h / item_count as f32).min(DEFAULT_CARD_HEIGHT)
    } else {
        DEFAULT_CARD_HEIGHT
    };

    let mut primitives = Vec::with_capacity(item_count + 1);
    let mut payloads = Vec::new();
    let text_z = base_z.saturating_add(1);

    for (index, label) in desc.items.iter().enumerate() {
        let card_y = desc.rect.origin.y + index as f32 * (card_h + gap);
        let card_rect = Rect::new(desc.rect.origin.x, card_y, desc.rect.width(), card_h);
        primitives.push(outlined(
            card_rect,
            CARD_RADIUS,
            card_bg,
            card_border,
            1.0,
            0.0,
            base_z,
        ));

        let origin = Vec2::new(
            card_rect.origin.x + CARD_TEXT_INSET,
            card_rect.origin.y + (card_h - ITEM_FONT_SIZE).max(0.0) * 0.5,
        );
        let quads = shape(label, origin, ITEM_FONT_SIZE);
        emit_glyphs(&quads, text_color, text_z, &mut primitives, &mut payloads);
    }

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, CARD_RADIUS));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(
                Shape::Rounded {
                    radii: [CARD_RADIUS; 4],
                    corner_n: 2.0,
                },
            )
        }),
        a11y: Some(A11yNode::new(Role::List, "ItemsRepeater", desc.rect).disabled(disabled)),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

impl UiWidget for ItemsRepeaterDesc {
    type State = ();

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::Decorative;

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(220.0), self.rect.height().max(120.0))
    }

    fn layout_transition_snapshot(
        &self,
        rect: Rect,
        _state: &Self::State,
    ) -> Option<crate::layout_transition::WidgetLayoutTransitionSnapshot> {
        let mut desc = self.clone();
        desc.rect = rect;
        Some(desc.layout_transition_snapshot())
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        crate::items_repeater::emit_items_repeater_with_shaper(
            node,
            &desc,
            control,
            |text, pos, size| {
                text_ctx.shape_line(
                    text,
                    Rect::new(pos.x, pos.y, rect.width().max(80.0), size + 4.0),
                    size,
                    400,
                    AlignX::Left,
                    AlignY::Top,
                )
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::items_repeater::{emit_items_repeater, ItemsRepeaterDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_has_three_cards_and_spacing() {
        let desc = ItemsRepeaterDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 108.0));
        assert_eq!(desc.items, vec!["Repeater 1", "Repeater 2", "Repeater 3"]);
        assert_eq!(desc.spacing, 4.0);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = ItemsRepeaterDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 108.0));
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
                        counts.push(emit_items_repeater(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
