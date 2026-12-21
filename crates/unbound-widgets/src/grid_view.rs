//! GridView：等宽网格集合视图。
//!
//! 每个单元始终输出「填充 + 选中描边」两个图元：选中与悬停只改令牌，
//! 因此换行、改列或切换状态都不会让后续图元重新编号。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{
    ActivationPolicy, CursorKind, FocusId, FocusNode, HitRegion, KeyChord, KeyName, Shape,
};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::ergonomics::{WidgetIntent, WidgetReduceOutcome};
use crate::primitive::{glyphs as emit_glyphs, outlined, outset_outline};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, FocusEmit, PointerPhase, WidgetOutput};
use unbound_math::Vec2;
use crate::ergonomics::{TextCtx, UiWidget, WidgetInputEvent, WidgetReduceCtx};

/// 网格单元间距。
pub const GRID_VIEW_GAP: f32 = 8.0;
/// 单元格圆角。
pub const GRID_VIEW_CELL_RADIUS: f32 = 6.0;

/// 网格集合视图描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct GridViewDesc {
    /// 控件矩形。
    pub rect: Rect,
    /// 列数（至少 1）。
    pub columns: usize,
    /// 行数（至少 1）。
    pub rows: usize,
    /// 单元间距。
    pub gap: f32,
    /// 当前选中单元索引。
    pub selected: Option<usize>,
    /// 当前悬停单元索引。
    pub hovered: Option<usize>,
    /// 禁用交互。
    pub disabled: bool,
    /// 可选显式稳定业务键（与单元索引一一对应，用于 `UiWidget` 运行时 FLIP 追踪）。
    pub item_keys: Vec<u64>,
    /// 绘制顺序键。
    pub z: u16,
}

impl GridViewDesc {
    /// 创建 `columns × rows` 的网格视图。
    #[must_use]
    pub fn new(rect: Rect, columns: usize, rows: usize) -> Self {
        Self {
            rect,
            columns: columns.max(1),
            rows: rows.max(1),
            gap: GRID_VIEW_GAP,
            selected: None,
            hovered: None,
            disabled: false,
            item_keys: Vec::new(),
            z: 716,
        }
    }

    /// 绑定跨帧稳定的单元业务键，供运行时 FLIP 布局过渡消费。
    #[must_use]
    pub fn with_item_keys(mut self, item_keys: Vec<u64>) -> Self {
        self.item_keys = item_keys;
        self
    }

    /// 设置选中单元。
    #[must_use]
    pub fn selected(mut self, index: usize) -> Self {
        self.selected = Some(index);
        self
    }

    /// 设置悬停单元。
    #[must_use]
    pub fn hovered(mut self, index: usize) -> Self {
        self.hovered = Some(index);
        self
    }

    /// 设置为禁用状态。
    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 单元总数。
    #[must_use]
    pub fn cell_count(&self) -> usize {
        self.columns * self.rows
    }

    /// 使用显式稳定业务键生成网格视图的声明式 FLIP 布局过渡快照。
    #[must_use]
    pub fn layout_transition_snapshot_with_keys(
        &self,
        item_keys: &[u64],
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        let count = self.cell_count();
        let mut items = Vec::with_capacity(count);
        for i in 0..count {
            let Some(rect) = self.cell_rect(i) else {
                continue;
            };
            let local_rect = crate::layout_transition::to_container_local_rect(
                rect,
                self.rect.origin,
                unbound_math::Vec2::ZERO,
            );
            // 严禁回退视觉下标作为 FLIP 键：缺少稳定业务键的单元格显式跳过不参与 FLIP。
            let Some(&key) = item_keys.get(i) else {
                continue;
            };
            items.push(unbound_anim::LayoutItemSnapshot::new(key, local_rect, true));
        }
        crate::layout_transition::WidgetLayoutTransitionSnapshot {
            viewport_rect: self.rect,
            scroll_offset: unbound_math::Vec2::ZERO,
            axis: unbound_anim::LayoutTransitionAxis::Vertical,
            items,
            suppression: crate::layout_transition::ReorderSuppressionSignal::none(),
        }
    }

    /// 使用描述符内置稳定业务键生成网格视图的声明式 FLIP 布局过渡快照。
    #[must_use]
    pub fn layout_transition_snapshot(
        &self,
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        self.layout_transition_snapshot_with_keys(&self.item_keys)
    }

    /// 第 `index` 个单元的矩形。
    #[must_use]
    pub fn cell_rect(&self, index: usize) -> Option<Rect> {
        if index >= self.cell_count() {
            return None;
        }
        let col = index % self.columns;
        let row = index / self.columns;
        let cell_w = (self.rect.width() - self.gap * (self.columns.saturating_sub(1)) as f32)
            / self.columns as f32;
        let cell_h = (self.rect.height() - self.gap * (self.rows.saturating_sub(1)) as f32)
            / self.rows as f32;
        Some(Rect::new(
            self.rect.origin.x + col as f32 * (cell_w + self.gap),
            self.rect.origin.y + row as f32 * (cell_h + self.gap),
            cell_w.max(0.0),
            cell_h.max(0.0),
        ))
    }
}

/// 网格集合视图第 `index` 单元对应的稳定子节点键。
#[must_use]
pub const fn grid_view_cell_node(node: u64, index: usize) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0x600 + index as u64)
}

/// 归约网格集合视图键盘导航与激活意图（方向键、`Home`/`End`/`PageUp`/`PageDown`/`Enter`/`Space`）。
pub fn reduce_grid_view_key(
    desc: &GridViewDesc,
    selected: &mut Option<usize>,
    chord: &KeyChord,
) -> WidgetReduceOutcome {
    let total = desc.cell_count();
    if desc.disabled || total == 0 || chord.ctrl || chord.alt || chord.meta {
        return WidgetReduceOutcome::ignored();
    }
    let cols = desc.columns.max(1);
    let page = cols.saturating_mul(desc.rows.clamp(1, 4));
    // shortcut-gate: allow: 兼容旧版直接按键调用，命令化入口为 reduce_grid_view_command
    match chord.key {
        KeyName::Named("ArrowLeft") => {
            let next = selected.map_or(0, |cur| cur.saturating_sub(1));
            *selected = Some(next);
            WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(next))
        }
        KeyName::Named("ArrowRight") => {
            let next = selected.map_or(0, |cur| (cur + 1).min(total - 1));
            *selected = Some(next);
            WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(next))
        }
        KeyName::Named("ArrowUp") => {
            let next = selected.map_or(0, |cur| cur.saturating_sub(cols));
            *selected = Some(next);
            WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(next))
        }
        KeyName::Named("ArrowDown") => {
            let next = selected.map_or(0, |cur| (cur + cols).min(total - 1));
            *selected = Some(next);
            WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(next))
        }
        KeyName::Named("Home") => {
            *selected = Some(0);
            WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(0))
        }
        KeyName::Named("End") => {
            let last = total - 1;
            *selected = Some(last);
            WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(last))
        }
        KeyName::Named("PageUp") => {
            let next = selected.map_or(0, |cur| cur.saturating_sub(page));
            *selected = Some(next);
            WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(next))
        }
        KeyName::Named("PageDown") => {
            let next = selected.map_or(0, |cur| (cur + page).min(total - 1));
            *selected = Some(next);
            WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(next))
        }
        KeyName::Named("Enter" | "Space") | KeyName::Char(' ') => {
            let active = selected.unwrap_or(0).min(total - 1);
            *selected = Some(active);
            WidgetReduceOutcome::with_intent(WidgetIntent::Activate {
                sub_key: Some(active as u64),
            })
        }
        _ => WidgetReduceOutcome::ignored(),
    }
}

/// 归约网格集合视图命令事件（方向导航、首末项、翻页与确认激活）。
pub fn reduce_grid_view_command(
    desc: &GridViewDesc,
    selected: &mut Option<usize>,
    id: &unbound_input::CommandId,
) -> WidgetReduceOutcome {
    let total = desc.cell_count();
    if desc.disabled || total == 0 {
        return WidgetReduceOutcome::ignored();
    }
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
    } else if cmd == unbound_input::commands::builtin_commands::NAV_PAGE_UP {
        unbound_input::NavAction::PageUp
    } else if cmd == unbound_input::commands::builtin_commands::NAV_PAGE_DOWN {
        unbound_input::NavAction::PageDown
    } else if cmd == unbound_input::commands::builtin_commands::NAV_CONFIRM {
        unbound_input::NavAction::Confirm
    } else {
        return WidgetReduceOutcome::ignored();
    };
    let cols = desc.columns.max(1);
    let page_size = cols.saturating_mul(desc.rows.clamp(1, 4));
    let initial_focus = if action == unbound_input::NavAction::Confirm {
        Some(selected.unwrap_or(0).min(total - 1))
    } else {
        *selected
    };
    let outcome = unbound_input::step_nav(
        unbound_input::NavTopology::FixedGrid {
            columns: cols,
            wrap: false,
        },
        unbound_input::NavState {
            focused_index: initial_focus,
            selected_index: *selected,
            count: total,
            page_size,
        },
        action,
        unbound_input::RovingActivation::FollowFocus,
        None,
    );
    *selected = outcome.selected_index.or(outcome.focused_index);
    if outcome.activated {
        let active = outcome.focused_index.unwrap_or(0);
        WidgetReduceOutcome::with_intent(WidgetIntent::Activate {
            sub_key: Some(active as u64),
        })
    } else if let Some(next) = outcome
        .moved
        .then(|| outcome.selected_index.or(outcome.focused_index))
        .flatten()
    {
        WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(next))
    } else {
        WidgetReduceOutcome::ignored()
    }
}

/// 输出网格集合视图的图元、命中区域与语义节点。
#[must_use]
pub fn emit_grid_view(
    node: u64,
    desc: &GridViewDesc,
    control: ControlState,
    cell_glyphs: &mut [GlyphQuad],
) -> WidgetOutput {
    let rect = desc.rect;
    let z = desc.z;
    let disabled = control.disabled || desc.disabled;
    let hovered = !disabled && control.phase == PointerPhase::Hovered;

    let border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if control.focused {
        Token::FOCUS_RING
    } else if hovered {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CONTROL_STROKE
    };

    let mut primitives = Vec::with_capacity(3 + desc.cell_count() * 2 + cell_glyphs.len());
    let mut payloads = Vec::with_capacity(cell_glyphs.len());
    let mut outset_outlines = Vec::with_capacity(desc.cell_count());

    primitives.push(outlined(
        rect,
        8.0,
        if disabled {
            Token::CONTROL_DISABLED_BG
        } else {
            Token::CARD_BG
        },
        border,
        1.0,
        0.0,
        z,
    ));

    for index in 0..desc.cell_count() {
        let cell = match desc.cell_rect(index) {
            Some(cell) => cell,
            None => continue,
        };
        let selected = desc.selected == Some(index);
        let cell_hovered = desc.hovered == Some(index);
        let fill = if disabled {
            Token::CONTROL_DISABLED_BG
        } else if selected {
            Token::PRIMARY_SOFT
        } else if cell_hovered || hovered {
            Token::CONTROL_HOVER
        } else {
            Token::SURFACE_SUNKEN
        };
        let static_border = if disabled {
            Token::CONTROL_DISABLED_BORDER
        } else if !selected && (cell_hovered || hovered) {
            Token::OUTLINE
        } else {
            Token::NONE
        };
        primitives.push(outlined(
            cell,
            GRID_VIEW_CELL_RADIUS,
            fill,
            static_border,
            1.0,
            0.0,
            z + 1,
        ));
        // 动态选中框采用纯外扩 Stroke（ADR-0084），不向内增厚侵占单元内容区；未选中时透明度为 0 保持图元数恒定。
        let outline_idx = primitives.len();
        primitives.push(outset_outline(
            cell,
            GRID_VIEW_CELL_RADIUS,
            Token::PRIMARY,
            2.0,
            0.0,
            if !disabled && selected { 1.0 } else { 0.0 },
            z + 2,
        ));
        outset_outlines.push(crate::OutsetOutlineSpec::uniform(
            outline_idx,
            cell,
            GRID_VIEW_CELL_RADIUS,
            crate::OutlineWidthRole::Primary,
        ));
    }

    emit_glyphs(
        cell_glyphs,
        if disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_PRIMARY
        },
        z + 3,
        &mut primitives,
        &mut payloads,
    );
    let focus_visual =
        (control.focus_visible && !disabled).then(|| crate::FocusVisualSpec::standard(rect, 8.0));

    let mut out = WidgetOutput {
        primitives,
        payloads,
        outset_outlines,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(z), rect)
                .with_shape(Shape::Rounded {
                    radii: [8.0; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer)
        }),
        a11y: Some({
            let mut root = A11yNode::new(Role::Grid, "Grid view", rect)
                .clickable()
                .disabled(disabled);
            root.active_descendant = desc
                .selected
                .filter(|&index| index < desc.cell_count())
                .map(|index| grid_view_cell_node(node, index));
            root
        }),
        focusable: !disabled,
        focus_emits: (!disabled)
            .then(|| {
                FocusEmit::Node(
                    FocusNode::new(FocusId::new(node))
                        .with_enabled(true)
                        .with_activation(ActivationPolicy::Custom)
                        .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
                )
            })
            .into_iter()
            .collect(),
        focus_visual,
        ..Default::default()
    };

    if !disabled {
        for index in 0..desc.cell_count() {
            if let Some(cell) = desc.cell_rect(index) {
                let key = grid_view_cell_node(node, index);
                out.with_sub_control(
                    key,
                    HitRegion::new(key, CONTROL_LAYER, u32::from(z) + 1, cell)
                        .with_cursor(CursorKind::Pointer),
                    A11yNode::new(Role::ListItem, format!("Item {}", index + 1), cell).clickable(),
                    true,
                );
            }
        }
    }

    out
}

impl UiWidget for GridViewDesc {
    type State = Option<usize>;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::RovingGroup { orientation: unbound_input::RovingOrientation::Both, activation: unbound_input::RovingActivation::FollowFocus };

    fn initial_state(&self) -> Self::State {
        self.selected
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(240.0), self.rect.height().max(160.0))
    }

    fn sync_state(&self, state: &mut Self::State) {
        if let Some(sel) = self.selected {
            if state.is_none() {
                *state = Some(sel);
            }
        }
        if let Some(cur) = *state {
            let count = self.cell_count();
            if count == 0 {
                *state = None;
            } else if cur >= count {
                *state = Some(count - 1);
            }
        }
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let mut desc = self.clone();
        desc.rect = rect;
        match event {
            WidgetInputEvent::Command { id, .. } => {
                crate::grid_view::reduce_grid_view_command(&desc, state, id)
            }
            // shortcut-gate: allow: 兼容既有网格键盘导航归约入口
            WidgetInputEvent::KeyDown(chord) => {
                crate::grid_view::reduce_grid_view_key(&desc, state, chord)
            }
            WidgetInputEvent::PointerDown { pos, .. } if !desc.disabled => {
                for idx in 0..desc.cell_count() {
                    if let Some(cell) = desc.cell_rect(idx) {
                        if cell.contains_point(*pos) {
                            *state = Some(idx);
                            return WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(
                                idx,
                            ));
                        }
                    }
                }
                WidgetReduceOutcome::ignored()
            }
            _ => WidgetReduceOutcome::ignored(),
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
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        if state.is_some() {
            desc.selected = *state;
        }
        crate::grid_view::emit_grid_view(node, &desc, control, &mut [])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> GridViewDesc {
        GridViewDesc::new(Rect::new(0.0, 0.0, 240.0, 160.0), 3, 2)
    }

    #[test]
    fn cells_fill_the_grid_without_overlap() {
        let d = desc();
        assert_eq!(d.cell_count(), 6);
        let first = d.cell_rect(0).expect("cell 0");
        let second = d.cell_rect(1).expect("cell 1");
        assert!(first.max().x <= second.origin.x);
        assert!(d.rect.contains_rect(&first));
        assert!(d.rect.contains_rect(&d.cell_rect(5).expect("cell 5")));
        assert!(d.cell_rect(6).is_none());
    }

    #[test]
    fn a_selected_cell_uses_the_primary_soft_fill() {
        let d = desc().selected(2);
        let output = emit_grid_view(1, &d, ControlState::default(), &mut []);
        // 外框占 1 个图元，随后每单元 2 个（填充在前）。
        let cell_fill = output.primitives[1 + 2 * 2].fill_token_or_uv as u16;
        assert_eq!(cell_fill, Token::PRIMARY_SOFT.raw());
    }

    #[test]
    fn the_primitive_count_is_constant_across_states() {
        let d = desc().selected(1).hovered(2);
        let mut counts = Vec::new();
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
                        counts.push(emit_grid_view(1, &d, state, &mut []).primitives.len());
                    }
                }
            }
        }
        assert!(
            counts.windows(2).all(|pair| pair[0] == pair[1]),
            "{counts:?}"
        );
    }

    #[test]
    fn selected_cell_outline_is_pure_outset_without_inward_thickening() {
        let d = desc().selected(2);
        let cell = d.cell_rect(2).expect("cell 2");
        let output = emit_grid_view(1, &d, ControlState::default(), &mut []);
        // 选中单元底板不再向内增厚描边。
        let cell_fill = output.primitives[1 + 2 * 2];
        assert_eq!(cell_fill.border_width, 0);
        // 选中选框必须为纯外扩 PrimType::Stroke，内沿紧贴 cell 外边界。
        let outline = output.primitives[1 + 2 * 2 + 1];
        assert_eq!(outline.prim_type(), unbound_gpu::data::PrimType::Stroke);
        assert_eq!(outline.border_token_or_tex, u32::from(Token::PRIMARY.raw()));
        assert_eq!(outline.border_width, unbound_math::f16::f32_to_f16(2.0));
        assert!((outline.opacity() - 1.0).abs() < 0.01);
        assert!((outline.local_pos[0] - (cell.origin.x - 2.0)).abs() < 1e-3);
        assert!((outline.local_pos[1] - (cell.origin.y - 2.0)).abs() < 1e-3);
        assert!((outline.size[0] - (cell.size.x + 4.0)).abs() < 1e-3);
        assert!((outline.size[1] - (cell.size.y + 4.0)).abs() < 1e-3);
        assert_eq!(
            outline.corner_radii,
            unbound_math::f16::pack_radii([GRID_VIEW_CELL_RADIUS + 2.0; 4])
        );
        // 未选中单元的选框槽位保持透明，维持恒定图元数。
        let idle_outline = output.primitives[1 + 1];
        assert_eq!(
            idle_outline.prim_type(),
            unbound_gpu::data::PrimType::Stroke
        );
        assert_eq!(idle_outline.opacity(), 0.0);
    }
}
