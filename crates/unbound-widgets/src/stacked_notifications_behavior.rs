//! 堆叠通知栏行为控件（`StackedNotificationsBehavior`）。
//!
//! 对齐 Windows Community Toolkit 8.2 `StackedNotificationsBehavior`：
//! 展示顶部当前活动通知卡片、底部堆叠队列层次卡片与排队摘要，并在 24 态下维持恒定图元数。

use accesskit::{Live, Role};
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 通知卡片圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const CARD_RADIUS: f32 = 4.0;
/// 左侧状态色条宽度（逻辑像素）。
const ACCENT_WIDTH: f32 = 4.0;
/// 顶部通知标题字号（逻辑像素）。
const TITLE_FONT_SIZE: f32 = 13.0;
/// 排队摘要字号（逻辑像素）。
const DETAIL_FONT_SIZE: f32 = 11.0;

/// 单条堆叠通知内容。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StackedNotificationItem {
    /// 通知主标题。
    pub title: String,
    /// 通知副文本或排队摘要。
    pub summary: String,
}

impl StackedNotificationItem {
    /// 创建一条堆叠通知内容。
    #[must_use]
    pub fn new(title: impl Into<String>, summary: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            summary: summary.into(),
        }
    }
}

/// 堆叠通知栏的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct StackedNotificationsBehaviorDesc {
    /// 通知栏外框矩形。
    pub rect: Rect,
    /// 当前位于栈顶的活动通知。
    pub active: StackedNotificationItem,
    /// 队列中等待展示的后续通知数量。
    pub queued_count: usize,
    /// 无障碍名称。
    pub label: String,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl StackedNotificationsBehaviorDesc {
    /// 创建堆叠通知栏描述符。
    #[must_use]
    pub fn new(rect: Rect, active: StackedNotificationItem, queued_count: usize) -> Self {
        Self {
            rect,
            active,
            queued_count,
            label: "StackedNotificationsBehavior".to_owned(),
            z: 710.0,
        }
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub const fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 与 WCT 8.2 `StackedNotificationsBehavior` 对齐的默认样例描述符。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, StackedNotificationItem::new("Saved", "2 queued"), 2)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射堆叠通知栏图元（不含文本字形塑形）。
#[must_use]
pub fn emit_stacked_notifications_behavior(
    node: u64,
    desc: &StackedNotificationsBehaviorDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_stacked_notifications_behavior_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射堆叠通知栏图元，并通过外部字形塑形回调绘制标题与队列摘要。
#[must_use]
pub fn emit_stacked_notifications_behavior_with_shaper<
    F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>,
>(
    node: u64,
    desc: &StackedNotificationsBehaviorDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let back_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::SURFACE_SUNKEN
    };
    let card_bg = if disabled {
        Token::CONTROL_DISABLED_BG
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
    let accent = if disabled {
        Token::CONTROL_DISABLED_THUMB
    } else {
        Token::SUCCESS
    };
    let title_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let summary_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };

    let mut primitives = Vec::with_capacity(4);
    let mut payloads = Vec::new();

    // 底层堆叠队列卡片，体现后续排队通知层次。
    let stack_offset = 6.0_f32;
    let back_rect = Rect::new(
        desc.rect.origin.x + 8.0,
        desc.rect.origin.y + stack_offset,
        (desc.rect.width() - 16.0).max(0.0),
        (desc.rect.height() - stack_offset).max(0.0),
    );
    primitives.push(outlined(
        back_rect,
        CARD_RADIUS,
        back_bg,
        border,
        1.0,
        0.0,
        base_z,
    ));

    // 顶层当前活动通知卡片。
    let front_h = (desc.rect.height() - stack_offset).max(0.0);
    let front_rect = Rect::new(desc.rect.origin.x, desc.rect.origin.y, desc.rect.width(), front_h);
    let front_z = base_z.saturating_add(1);
    let text_z = base_z.saturating_add(2);

    primitives.push(outlined(
        front_rect,
        CARD_RADIUS,
        card_bg,
        border,
        1.0,
        0.0,
        front_z,
    ));

    let bar_rect = Rect::new(
        front_rect.origin.x + 4.0,
        front_rect.origin.y + 6.0,
        ACCENT_WIDTH,
        (front_h - 12.0).max(0.0),
    );
    primitives.push(surface(bar_rect, CARD_RADIUS, accent, text_z));

    let title_origin = Vec2::new(front_rect.origin.x + 16.0, front_rect.origin.y + 8.0);
    let title_quads = shape(&desc.active.title, title_origin, TITLE_FONT_SIZE);
    emit_glyphs(
        &title_quads,
        title_color,
        text_z,
        &mut primitives,
        &mut payloads,
    );

    let summary_origin = Vec2::new(
        front_rect.origin.x + 16.0,
        front_rect.origin.y + 26.0,
    );
    let summary_quads = shape(&desc.active.summary, summary_origin, DETAIL_FONT_SIZE);
    emit_glyphs(
        &summary_quads,
        summary_color,
        text_z,
        &mut primitives,
        &mut payloads,
    );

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
        a11y: Some(
            A11yNode::new(
                Role::Status,
                if desc.active.title.trim().is_empty() {
                    "Notification".to_owned()
                } else {
                    desc.active.title.clone()
                },
                desc.rect,
            )
            .with_live(Live::Polite)
            .disabled(disabled),
        ),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::stacked_notifications_behavior::{
        emit_stacked_notifications_behavior, StackedNotificationsBehaviorDesc,
    };
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_sets_saved_and_queued_summary() {
        let desc = StackedNotificationsBehaviorDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 56.0));
        assert_eq!(desc.active.title, "Saved");
        assert_eq!(desc.active.summary, "2 queued");
        assert_eq!(desc.queued_count, 2);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = StackedNotificationsBehaviorDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 56.0));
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
                        counts.push(
                            emit_stacked_notifications_behavior(1, &desc, state)
                                .primitives
                                .len(),
                        );
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
