//! 自适应列宽网格视图（`AdaptiveGridView`）。
//!
//! 对齐 WCT `AdaptiveGridView`：按 `desired_width` 自动推导列数并均分容器剩余宽度，
//! 排列网格卡片，并在 24 态下维持恒定图元数。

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

/// 网格单元圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const CELL_RADIUS: f32 = 4.0;
/// 单元格文本字号（逻辑像素）。
const CELL_FONT_SIZE: f32 = 12.0;

/// 自适应列宽网格视图的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct AdaptiveGridViewDesc {
    /// 容器外框矩形。
    pub rect: Rect,
    /// 期望单列最小宽度（逻辑像素）。
    pub desired_width: f32,
    /// 单行高度（逻辑像素）。
    pub item_height: f32,
    /// 单元格行列间距（逻辑像素）。
    pub spacing: f32,
    /// 网格子项标签列表。
    pub items: Vec<String>,
    /// 无障碍名称。
    pub label: String,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl AdaptiveGridViewDesc {
    /// 创建自适应列宽网格视图描述符。
    #[must_use]
    pub fn new(rect: Rect, items: Vec<String>) -> Self {
        Self {
            rect,
            desired_width: 64.0,
            item_height: 40.0,
            spacing: 6.0,
            items,
            label: "AdaptiveGridView".to_owned(),
            z: 710.0,
        }
    }

    /// 使用显式稳定业务键生成自适应网格视图的声明式 FLIP 布局过渡快照（列数变化自动平滑重排）。
    #[must_use]
    pub fn layout_transition_snapshot_with_keys(
        &self,
        item_keys: &[u64],
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        let cells = solve_adaptive_grid_cells(self);
        let fallback_keys = if item_keys.len() < cells.len() {
            crate::layout_transition::stable_layout_item_keys_from_labels(
                "adaptive_grid_view",
                &self.items,
            )
        } else {
            Vec::new()
        };
        let mut items = Vec::with_capacity(cells.len());
        for (i, cell) in cells.into_iter().enumerate() {
            let local_rect = crate::layout_transition::to_container_local_rect(
                cell,
                self.rect.origin,
                Vec2::ZERO,
            );
            let key = item_keys.get(i).copied().unwrap_or(fallback_keys[i]);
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

    /// 基于稳定标签生成自适应网格视图的声明式 FLIP 布局过渡快照。
    #[must_use]
    pub fn layout_transition_snapshot(
        &self,
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        self.layout_transition_snapshot_with_keys(&[])
    }

    /// 设置期望单列宽度。
    #[must_use]
    pub const fn with_desired_width(mut self, desired_width: f32) -> Self {
        self.desired_width = desired_width;
        self
    }

    /// 设置单行高度。
    #[must_use]
    pub const fn with_item_height(mut self, item_height: f32) -> Self {
        self.item_height = item_height;
        self
    }

    /// 设置行列间距。
    #[must_use]
    pub const fn with_spacing(mut self, spacing: f32) -> Self {
        self.spacing = spacing;
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub const fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 与 WCT `AdaptiveGridView` 对齐的默认样例描述符（6 项 `A..F`，`desired_width = 64.0`）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(
            rect,
            vec![
                "A".to_owned(),
                "B".to_owned(),
                "C".to_owned(),
                "D".to_owned(),
                "E".to_owned(),
                "F".to_owned(),
            ],
        )
        .with_desired_width(64.0)
        .with_item_height(40.0)
        .with_spacing(6.0)
    }
}

/// 纯数学求解自适应列宽网格中每个子项的矩形。
#[must_use]
pub fn solve_adaptive_grid_cells(desc: &AdaptiveGridViewDesc) -> Vec<Rect> {
    if desc.items.is_empty() {
        return Vec::new();
    }
    let gap = desc.spacing.max(0.0);
    let total_w = desc.rect.width().max(0.0);
    let desired = desc.desired_width.max(1.0);
    let cols = (((total_w + gap) / (desired + gap)).floor() as usize).max(1);
    let total_gap = gap * cols.saturating_sub(1) as f32;
    let cell_w = ((total_w - total_gap) / cols as f32).max(0.0);
    let cell_h = desc.item_height.max(0.0);

    (0..desc.items.len())
        .map(|idx| {
            let col = idx % cols;
            let row = idx / cols;
            Rect::new(
                desc.rect.origin.x + col as f32 * (cell_w + gap),
                desc.rect.origin.y + row as f32 * (cell_h + gap),
                cell_w,
                cell_h,
            )
        })
        .collect()
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射自适应列宽网格视图图元（不含文本字形塑形）。
#[must_use]
pub fn emit_adaptive_grid_view(
    node: u64,
    desc: &AdaptiveGridViewDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_adaptive_grid_view_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射自适应列宽网格视图图元，并通过外部字形塑形回调绘制各单元格标签。
#[must_use]
pub fn emit_adaptive_grid_view_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &AdaptiveGridViewDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let cell_bg = if disabled {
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
    let cell_border = if disabled {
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

    let cell_rects = solve_adaptive_grid_cells(desc);
    let mut primitives = Vec::with_capacity(cell_rects.len() + 1);
    let mut payloads = Vec::new();
    let mut sub_a11y = Vec::with_capacity(cell_rects.len());
    let text_z = base_z.saturating_add(1);

    for (index, (label, rect)) in desc.items.iter().zip(cell_rects.iter()).enumerate() {
        primitives.push(outlined(
            *rect,
            CELL_RADIUS,
            cell_bg,
            cell_border,
            1.0,
            0.0,
            base_z,
        ));
        let origin = Vec2::new(
            rect.origin.x + 8.0,
            rect.origin.y + (rect.height() - CELL_FONT_SIZE).max(0.0) * 0.5,
        );
        let quads = shape(label, origin, CELL_FONT_SIZE);
        emit_glyphs(&quads, text_color, text_z, &mut primitives, &mut payloads);
        let item_key =
            unbound_input::derive_item_id(unbound_input::FocusId::new(node), index as u64).raw();
        sub_a11y.push((
            item_key,
            A11yNode::new(Role::ListItem, label.clone(), *rect).disabled(disabled),
        ));
    }

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, CELL_RADIUS));

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(
                Shape::Rounded {
                    radii: [CELL_RADIUS; 4],
                    corner_n: 2.0,
                },
            )
        }),
        a11y: Some(A11yNode::new(Role::Grid, desc.label.clone(), desc.rect).disabled(disabled)),
        sub_a11y: sub_a11y.into(),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    };
    let grid_scope = unbound_input::derive_scope_id(unbound_input::FocusId::new(node), 0x4147_5601);
    out.with_focus_scope(
        unbound_input::FocusScope::new(grid_scope)
            .with_enabled(!disabled)
            .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
        |o| {
            o.push_focus_node(
                unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                    .with_enabled(!disabled)
                    .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
            );
        },
    );
    out
}

/// [`AdaptiveGridViewDesc`] 的持久化键盘焦点与选中状态。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AdaptiveGridViewState {
    /// 当前焦点索引（逻辑 `ActiveDescendant`）。
    pub focused_index: Option<usize>,
    /// 当前选中索引。
    pub selected_index: Option<usize>,
}

impl UiWidget for AdaptiveGridViewDesc {
    type State = AdaptiveGridViewState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::RovingGroup {
            orientation: unbound_input::RovingOrientation::Both,
            activation: unbound_input::RovingActivation::ManualActivate,
        };

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(240.0), self.rect.height().max(120.0))
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &crate::ergonomics::WidgetInputEvent,
        _ctx: &crate::ergonomics::WidgetReduceCtx,
    ) -> crate::ergonomics::WidgetReduceOutcome {
        if self.items.is_empty() {
            return crate::ergonomics::WidgetReduceOutcome::ignored();
        }
        let mut desc = self.clone();
        desc.rect = rect;
        let rects = solve_adaptive_grid_cells(&desc);
        let cols = rects
            .first()
            .map(|first| {
                rects
                    .iter()
                    .filter(|r| (r.origin.y - first.origin.y).abs() < 0.5)
                    .count()
                    .max(1)
            })
            .unwrap_or(1);
        match event {
            crate::ergonomics::WidgetInputEvent::PointerDown { pos, .. } => {
                for (idx, cell_r) in rects.iter().enumerate() {
                    if cell_r.contains_point(*pos) {
                        state.focused_index = Some(idx);
                        state.selected_index = Some(idx);
                        return crate::ergonomics::WidgetReduceOutcome::with_intent(
                            crate::ergonomics::WidgetIntent::SelectIndex(idx),
                        );
                    }
                }
                crate::ergonomics::WidgetReduceOutcome::ignored()
            }
            crate::ergonomics::WidgetInputEvent::Command { id, .. } => {
                let cmd = id.as_str();
                let action = if cmd == unbound_input::commands::builtin_commands::NAV_LEFT {
                    unbound_input::NavAction::Left
                } else if cmd == unbound_input::commands::builtin_commands::NAV_RIGHT {
                    unbound_input::NavAction::Right
                } else if cmd == unbound_input::commands::builtin_commands::NAV_UP {
                    unbound_input::NavAction::Up
                } else if cmd == unbound_input::commands::builtin_commands::NAV_DOWN {
                    unbound_input::NavAction::Down
                } else if cmd == unbound_input::commands::builtin_commands::NAV_HOME {
                    unbound_input::NavAction::Home
                } else if cmd == unbound_input::commands::builtin_commands::NAV_END {
                    unbound_input::NavAction::End
                } else if cmd == unbound_input::commands::builtin_commands::NAV_CONFIRM {
                    unbound_input::NavAction::Confirm
                } else {
                    return crate::ergonomics::WidgetReduceOutcome::ignored();
                };
                let outcome = unbound_input::step_nav(
                    unbound_input::NavTopology::FixedGrid {
                        columns: cols,
                        wrap: false,
                    },
                    unbound_input::NavState {
                        focused_index: state.focused_index.or(state.selected_index),
                        selected_index: state.selected_index,
                        count: self.items.len(),
                        page_size: cols,
                    },
                    action,
                    unbound_input::RovingActivation::ManualActivate,
                    None,
                );
                state.focused_index = outcome.focused_index;
                state.selected_index = outcome.selected_index;
                if outcome.activated {
                    let active = outcome.focused_index.unwrap_or(0);
                    crate::ergonomics::WidgetReduceOutcome::with_intent(
                        crate::ergonomics::WidgetIntent::Activate {
                            sub_key: Some(active as u64),
                        },
                    )
                } else if outcome.moved {
                    crate::ergonomics::WidgetReduceOutcome::consumed()
                } else {
                    crate::ergonomics::WidgetReduceOutcome::ignored()
                }
            }
            _ => crate::ergonomics::WidgetReduceOutcome::ignored(),
        }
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
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let mut out = crate::adaptive_grid_view::emit_adaptive_grid_view_with_shaper(
            node,
            &desc,
            control,
            |text, pos, size| {
                text_ctx.shape_line(
                    text,
                    Rect::new(pos.x, pos.y, self.desired_width.max(64.0), size + 4.0),
                    size,
                    400,
                    AlignX::Left,
                    AlignY::Top,
                )
            },
        );
        if let Some(active_idx) = state.focused_index.or(state.selected_index) {
            if let Some(a11y) = out.a11y.take() {
                out.a11y = Some(a11y.with_active_descendant(
                    unbound_input::derive_item_id(
                        unbound_input::FocusId::new(node),
                        active_idx as u64,
                    )
                    .raw(),
                ));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::adaptive_grid_view::{
        emit_adaptive_grid_view, solve_adaptive_grid_cells, AdaptiveGridViewDesc,
    };
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_resolves_three_columns_by_two_rows() {
        let desc = AdaptiveGridViewDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 92.0));
        let rects = solve_adaptive_grid_cells(&desc);
        assert_eq!(rects.len(), 6);
        assert_eq!(rects[0].origin.y, rects[2].origin.y);
        assert!(rects[3].origin.y > rects[0].origin.y);
        assert_eq!(rects[3].origin.x, rects[0].origin.x);
        assert!(rects[0].width() > 64.0);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = AdaptiveGridViewDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 92.0));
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
                        counts.push(emit_adaptive_grid_view(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
