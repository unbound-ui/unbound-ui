//! 单选按钮组控件（`RadioButtons`）。
//!
//! 对齐 WinUI 3 `RadioButtons`：提供带分组标题的互斥单选集合，
//! 绘制标题、各选项圆环单选框与选中实心圆点，并在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{
    ActivationPolicy, CursorKind, FocusId, FocusNode, FocusScope, HitRegion, KeyChord, KeyName,
    RovingActivation, RovingOrientation, RovingPolicy, ScopeId, Shape, TabNavigationMode,
};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 容器外框圆角半径（对齐 WinUI `OverlayCornerRadius = 8.0`）。
const PANEL_RADIUS: f32 = 8.0;
/// 容器内边距（逻辑像素）。
const PANEL_PADDING: f32 = 0.0;
/// 分组标题行高（逻辑像素）。
const HEADER_HEIGHT: f32 = 22.0;
/// 分组标题字号（逻辑像素）。
const HEADER_FONT_SIZE: f32 = 14.0;
/// 选项标签字号（逻辑像素）。
const ITEM_FONT_SIZE: f32 = 14.0;
/// 单选外圆直径（对齐 WinUI `RadioButton` OuterEllipse = 20.0）。
const RADIO_SIZE: f32 = 20.0;
/// 外圆描边宽度（逻辑像素）。
const RADIO_STROKE: f32 = 1.0;
/// 常态选中圆点直径（逻辑像素）。
const RADIO_DOT: f32 = 12.0;
/// 悬停态选中圆点直径（逻辑像素）。
const RADIO_DOT_HOVER: f32 = 14.0;
/// 按下态选中圆点直径（逻辑像素）。
const RADIO_DOT_PRESSED: f32 = 10.0;
/// 圆圈与选项标签之间的水平间距（逻辑像素）。
const RADIO_LABEL_GAP: f32 = 8.0;
/// 单个选项行默认最小高度（逻辑像素）。
const DEFAULT_ROW_HEIGHT: f32 = 28.0;

/// 单选按钮组描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct RadioButtonsDesc {
    /// 容器外框矩形。
    pub rect: Rect,
    /// 分组标题文本。
    pub header: String,
    /// 选项标签列表。
    pub items: Vec<String>,
    /// 当前选中项索引（0-based）。
    pub selected_index: usize,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl RadioButtonsDesc {
    /// 创建单选按钮组描述符。
    #[must_use]
    pub fn new(rect: Rect, header: impl Into<String>, items: Vec<String>) -> Self {
        Self {
            rect,
            header: header.into(),
            items,
            selected_index: 0,
            z: 100.0,
        }
    }

    /// 设置当前选中项索引。
    #[must_use]
    pub fn with_selected_index(mut self, selected_index: usize) -> Self {
        self.selected_index = selected_index;
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（标题 `"Options"`，3 个选项，默认选中第 0 项）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(
            rect,
            "Options",
            vec![
                "Option A".to_owned(),
                "Option B".to_owned(),
                "Option C".to_owned(),
            ],
        )
        .with_selected_index(0)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射单选按钮组图元（不含文本字形塑形）。
#[must_use]
pub fn emit_radio_buttons(node: u64, desc: &RadioButtonsDesc, state: ControlState) -> WidgetOutput {
    emit_radio_buttons_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射单选按钮组图元，并通过外部字形塑形回调绘制标题与选项文本。
#[must_use]
pub fn emit_radio_buttons_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &RadioButtonsDesc,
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
        Token::CONTROL_STRONG_STROKE_DISABLED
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

    let mut primitives = Vec::with_capacity(2 + desc.items.len() * 2);
    let mut payloads = Vec::new();

    let _ = (panel_bg, panel_border);
    primitives.push(outlined(
        desc.rect,
        PANEL_RADIUS,
        Token::NONE,
        Token::NONE,
        0.0,
        0.0,
        base_z,
    ));

    let inner_x = desc.rect.origin.x + PANEL_PADDING;
    let inner_y = desc.rect.origin.y + PANEL_PADDING;
    let inner_h = (desc.rect.height() - PANEL_PADDING * 2.0).max(0.0);

    let header_origin = Vec2::new(
        inner_x,
        inner_y + (HEADER_HEIGHT - HEADER_FONT_SIZE).max(0.0) * 0.5,
    );
    let text_z = base_z.saturating_add(2);
    let header_quads = shape(&desc.header, header_origin, HEADER_FONT_SIZE);
    emit_glyphs(
        &header_quads,
        text_color,
        text_z,
        &mut primitives,
        &mut payloads,
    );

    let item_count = desc.items.len();
    let list_top = inner_y + HEADER_HEIGHT + 4.0;
    let avail_h = (inner_h - HEADER_HEIGHT - 4.0).max(0.0);
    let row_h = if item_count > 0 && avail_h > 0.0 {
        (avail_h / item_count as f32).min(DEFAULT_ROW_HEIGHT)
    } else {
        DEFAULT_ROW_HEIGHT
    };
    let active_index = if item_count > 0 {
        desc.selected_index.min(item_count - 1)
    } else {
        0
    };

    let ring_z = base_z.saturating_add(1);
    let dot_z = base_z.saturating_add(2);
    let dot_size = if disabled {
        RADIO_DOT
    } else {
        match state.phase {
            PointerPhase::Pressed => RADIO_DOT_PRESSED,
            PointerPhase::Hovered => RADIO_DOT_HOVER,
            PointerPhase::Idle => RADIO_DOT,
        }
    };

    for (index, label) in desc.items.iter().enumerate() {
        let is_selected = index == active_index;
        let row_y = list_top + index as f32 * row_h;
        let circle_rect = Rect::new(
            inner_x,
            row_y + (row_h - RADIO_SIZE) * 0.5,
            RADIO_SIZE,
            RADIO_SIZE,
        );

        let circle_fill = if disabled {
            Token::CONTROL_DISABLED_BG
        } else if pressed && is_selected {
            Token::PRESSED
        } else if hovered && is_selected {
            Token::CONTROL_HOVER
        } else {
            Token::CARD_BG
        };
        let circle_border = if disabled {
            Token::CONTROL_STRONG_STROKE_DISABLED
        } else if is_selected {
            Token::PRIMARY
        } else if hovered || pressed {
            Token::OUTLINE_STRONG
        } else {
            Token::CONTROL_STROKE_STRONG
        };

        primitives.push(outlined(
            circle_rect,
            RADIO_SIZE * 0.5,
            circle_fill,
            circle_border,
            RADIO_STROKE,
            0.0,
            ring_z,
        ));

        // 为每个选项恒定发射内圆点图元（未选中时使用 Token::NONE），保证 24 态拓扑不变。
        let dot_fill = if !is_selected {
            Token::NONE
        } else if disabled {
            Token::CONTROL_STRONG_STROKE_DISABLED
        } else if state.selected {
            Token::PRIMARY_HOVER
        } else {
            Token::PRIMARY
        };
        let dot_inset = (RADIO_SIZE - dot_size) * 0.5;
        let dot_rect = Rect::new(
            circle_rect.origin.x + dot_inset,
            circle_rect.origin.y + dot_inset,
            dot_size,
            dot_size,
        );
        primitives.push(surface(dot_rect, dot_size * 0.5, dot_fill, dot_z));

        let label_origin = Vec2::new(
            inner_x + RADIO_SIZE + RADIO_LABEL_GAP,
            row_y + (row_h - ITEM_FONT_SIZE).max(0.0) * 0.5,
        );
        let item_quads = shape(label, label_origin, ITEM_FONT_SIZE);
        emit_glyphs(
            &item_quads,
            text_color,
            text_z,
            &mut primitives,
            &mut payloads,
        );
    }


    let group_label = if desc.header.is_empty() {
        "Radio group".to_owned()
    } else {
        desc.header.clone()
    };
    let mut group_a11y = A11yNode::new(Role::RadioGroup, group_label, desc.rect)
        .disabled(disabled)
        .with_size_of_set(desc.items.len());
    if !desc.items.is_empty() {
        group_a11y = group_a11y.with_active_descendant(radio_button_item_node(node, active_index));
    }
    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect)
                .with_shape(Shape::Rounded {
                    radii: [PANEL_RADIUS; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer)
        }),
        a11y: Some(group_a11y),
        focusable: !disabled,
        focus_visual: (state.focus_visible && !disabled)
            .then(|| crate::FocusVisualSpec::composite(desc.rect, 4.0)),
        ..Default::default()
    };
    let item_count = desc.items.len();
    for (index, label) in desc.items.iter().enumerate() {
        let row_y = list_top + index as f32 * row_h;
        let row_rect = Rect::new(inner_x, row_y, (desc.rect.width() - (inner_x - desc.rect.origin.x) * 2.0).max(0.0), row_h);
        let item_label = if label.is_empty() {
            format!("Option {}", index + 1)
        } else {
            label.clone()
        };
        let item_a11y = A11yNode::new(Role::RadioButton, item_label, row_rect)
            .clickable()
            .disabled(disabled)
            .selected(index == active_index)
            .with_position_in_set(index + 1, item_count);
        out.sub_a11y.push((radio_button_item_node(node, index), item_a11y));
    }
    let scope = FocusScope::new(ScopeId::from_raw(node))
        .with_navigation(TabNavigationMode::Once)
        .with_roving(
            RovingPolicy::linear(RovingOrientation::Both, true)
                .with_activation(RovingActivation::FollowFocus),
        )
        .with_enabled(!disabled)
        .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST);
    out.with_focus_scope(scope, |o| {
        for idx in 0..desc.items.len() {
            o.push_focus_node(
                FocusNode::new(FocusId::new(radio_button_item_node(node, idx)))
                    .with_enabled(!disabled)
                    .with_activation(ActivationPolicy::Button)
                    .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
            );
        }
    });
    out
}

/// 生成 [`RadioButtonsDesc`] 第 `index` 个选项的确定性焦点子节点键。
#[must_use]
pub const fn radio_button_item_node(node: u64, index: usize) -> u64 {
    node ^ (0x5241_4449_4F00 ^ (index as u64))
}

/// 归约单选组方向键与 `Home`/`End` 导航（遵循 `FollowFocus`：移焦即同步产出 `SelectIndex` 意图）。
#[must_use]
pub fn reduce_radio_buttons_key(
    desc: &RadioButtonsDesc,
    selected: &mut usize,
    chord: &KeyChord,
) -> crate::ergonomics::WidgetReduceOutcome {
    if desc.items.is_empty() {
        return crate::ergonomics::WidgetReduceOutcome::ignored();
    }
    if chord.ctrl || chord.alt || chord.meta {
        return crate::ergonomics::WidgetReduceOutcome::ignored();
    }
    let count = desc.items.len();
    let current = (*selected).min(count - 1);
    // shortcut-gate: allow: 兼容旧版直接按键调用，命令化入口为 reduce_radio_buttons_command
    let next = match chord.key {
        KeyName::Named("ArrowDown" | "ArrowRight") => (current + 1) % count,
        KeyName::Named("ArrowUp" | "ArrowLeft") => (current + count - 1) % count,
        KeyName::Named("Home") => 0,
        KeyName::Named("End") => count - 1,
        KeyName::Named("Space") | KeyName::Char(' ') => current,
        _ => return crate::ergonomics::WidgetReduceOutcome::ignored(),
    };
    *selected = next;
    crate::ergonomics::WidgetReduceOutcome::with_intent(
        crate::ergonomics::WidgetIntent::SelectIndex(next),
    )
}

/// 归约单选组命令事件（上下左右、首末项导航）。
#[must_use]
pub fn reduce_radio_buttons_command(
    desc: &RadioButtonsDesc,
    selected: &mut usize,
    id: &unbound_input::CommandId,
) -> crate::ergonomics::WidgetReduceOutcome {
    if desc.items.is_empty() {
        return crate::ergonomics::WidgetReduceOutcome::ignored();
    }
    let count = desc.items.len();
    let current = (*selected).min(count - 1);
    let cmd = id.as_str();
    let next = if cmd == unbound_input::commands::builtin_commands::NAV_DOWN
        || cmd == unbound_input::commands::builtin_commands::NAV_RIGHT
    {
        (current + 1) % count
    } else if cmd == unbound_input::commands::builtin_commands::NAV_UP
        || cmd == unbound_input::commands::builtin_commands::NAV_LEFT
    {
        (current + count - 1) % count
    } else if cmd == unbound_input::commands::builtin_commands::NAV_HOME {
        0
    } else if cmd == unbound_input::commands::builtin_commands::NAV_END {
        count - 1
    } else {
        return crate::ergonomics::WidgetReduceOutcome::ignored();
    };
    *selected = next;
    crate::ergonomics::WidgetReduceOutcome::with_intent(
        crate::ergonomics::WidgetIntent::SelectIndex(next),
    )
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;
    use unbound_theme::Token;

    use crate::radio_buttons::{RadioButtonsDesc, emit_radio_buttons};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn disabled_state_uses_disabled_stroke_token() {
        let desc = RadioButtonsDesc::default_parity(Rect::new(0.0, 0.0, 200.0, 132.0));
        let output = emit_radio_buttons(
            1,
            &desc,
            ControlState {
                disabled: true,
                ..ControlState::default()
            },
        );
        assert_eq!(
            output.primitives[1].border_token_or_tex,
            u32::from(Token::CONTROL_STRONG_STROKE_DISABLED.raw())
        );
        assert_eq!(
            output.primitives[2].fill_token_or_uv,
            u32::from(Token::CONTROL_STRONG_STROKE_DISABLED.raw())
        );
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = RadioButtonsDesc::default_parity(Rect::new(0.0, 0.0, 200.0, 132.0));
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
                        counts.push(emit_radio_buttons(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
