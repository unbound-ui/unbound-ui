//! ItemsView：统一列表 / 网格布局的集合视图。
//!
//! 与 `GridView` 的区别在于布局可切换：`List` 单列堆叠，`Grid` 按列换行。
//! 两种布局下每个条目始终输出「填充 + 选中描边」两个图元。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined, outset_outline};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};
use unbound_math::Vec2;
use crate::ergonomics::{TextCtx, UiWidget, WidgetInputEvent, WidgetIntent, WidgetReduceCtx, WidgetReduceOutcome};

/// 条目间距。
pub const ITEMS_VIEW_GAP: f32 = 6.0;
/// 条目圆角。
pub const ITEMS_VIEW_RADIUS: f32 = 4.0;

/// 集合布局方式。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ItemsLayout {
    /// 单列列表。
    #[default]
    List,
    /// 多列网格。
    Grid,
}

/// 统一集合视图描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct ItemsViewDesc {
    /// 控件矩形。
    pub rect: Rect,
    /// 列数；`List` 布局下恒为 1。
    pub columns: usize,
    /// 条目总数。
    pub items: usize,
    /// 布局方式。
    pub layout: ItemsLayout,
    /// 选中条目索引。
    pub selected: Option<usize>,
    /// 禁用交互。
    pub disabled: bool,
    /// 可选显式稳定业务键（与条目索引一一对应，用于 `UiWidget` 运行时 FLIP 追踪）。
    pub item_keys: Vec<u64>,
    /// 绘制顺序键。
    pub z: u16,
}

impl ItemsViewDesc {
    /// 创建 `items` 个条目的集合视图。
    #[must_use]
    pub fn new(rect: Rect, items: usize) -> Self {
        Self {
            rect,
            columns: 3,
            items: items.max(1),
            layout: ItemsLayout::List,
            selected: None,
            disabled: false,
            item_keys: Vec::new(),
            z: 718,
        }
    }

    /// 绑定跨帧稳定的条目业务键，供运行时 FLIP 布局过渡消费。
    #[must_use]
    pub fn with_item_keys(mut self, item_keys: Vec<u64>) -> Self {
        self.item_keys = item_keys;
        self
    }

    /// 切换为网格布局并指定列数。
    #[must_use]
    pub fn grid(mut self, columns: usize) -> Self {
        self.layout = ItemsLayout::Grid;
        self.columns = columns.max(1);
        self
    }

    /// 设置选中条目。
    #[must_use]
    pub fn selected(mut self, index: usize) -> Self {
        self.selected = Some(index);
        self
    }

    /// 设置为禁用状态。
    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 有效列数：列表布局恒为 1。
    #[must_use]
    pub fn effective_columns(&self) -> usize {
        match self.layout {
            ItemsLayout::List => 1,
            ItemsLayout::Grid => self.columns.max(1),
        }
    }

    /// 行数。
    #[must_use]
    pub fn rows(&self) -> usize {
        let columns = self.effective_columns();
        self.items.div_ceil(columns)
    }

    /// 使用显式稳定业务键生成集合视图的声明式 FLIP 布局过渡快照（支持 `List`/`Grid` 切换与列数变化）。
    #[must_use]
    pub fn layout_transition_snapshot_with_keys(
        &self,
        item_keys: &[u64],
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        let mut items = Vec::with_capacity(self.items);
        for i in 0..self.items {
            let Some(rect) = self.item_rect(i) else {
                continue;
            };
            let local_rect = crate::layout_transition::to_container_local_rect(
                rect,
                self.rect.origin,
                unbound_math::Vec2::ZERO,
            );
            // 严禁回退视觉下标作为 FLIP 键：缺少稳定业务键的条目显式跳过不参与 FLIP。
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

    /// 使用描述符内置稳定业务键生成集合视图的声明式 FLIP 布局过渡快照。
    #[must_use]
    pub fn layout_transition_snapshot(
        &self,
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        self.layout_transition_snapshot_with_keys(&self.item_keys)
    }

    /// 第 `index` 个条目的矩形。
    #[must_use]
    pub fn item_rect(&self, index: usize) -> Option<Rect> {
        if index >= self.items {
            return None;
        }
        let columns = self.effective_columns();
        let rows = self.rows().max(1);
        let col = index % columns;
        let row = index / columns;
        let width = (self.rect.width() - ITEMS_VIEW_GAP * (columns.saturating_sub(1)) as f32)
            / columns as f32;
        let height =
            (self.rect.height() - ITEMS_VIEW_GAP * (rows.saturating_sub(1)) as f32) / rows as f32;
        Some(Rect::new(
            self.rect.origin.x + col as f32 * (width + ITEMS_VIEW_GAP),
            self.rect.origin.y + row as f32 * (height + ITEMS_VIEW_GAP),
            width.max(0.0),
            height.max(0.0),
        ))
    }
}

/// 输出统一集合视图的图元、命中区域与语义节点。
#[must_use]
pub fn emit_items_view(
    node: u64,
    desc: &ItemsViewDesc,
    control: ControlState,
    item_glyphs: &mut [GlyphQuad],
) -> WidgetOutput {
    let rect = desc.rect;
    let z = desc.z;
    let disabled = control.disabled || desc.disabled;
    let hovered = !disabled && control.phase == PointerPhase::Hovered;
    let pressed = !disabled && control.phase == PointerPhase::Pressed;

    let mut primitives = Vec::with_capacity(3 + desc.items * 2 + item_glyphs.len());
    let mut payloads = Vec::with_capacity(item_glyphs.len());
    let mut outset_outlines = Vec::with_capacity(desc.items);

    // 容器外框常态填充透明透出父级底板，保留 1px 描边与图元槽位。
    primitives.push(outlined(
        rect,
        8.0,
        if disabled {
            Token::CONTROL_DISABLED_BG
        } else {
            Token::NONE
        },
        if disabled {
            Token::CONTROL_DISABLED_BORDER
        } else if hovered {
            Token::INPUT_BORDER_HOVER
        } else {
            Token::CONTROL_STROKE
        },
        1.0,
        0.0,
        z,
    ));

    for index in 0..desc.items {
        let Some(item) = desc.item_rect(index) else {
            continue;
        };
        let selected = desc.selected == Some(index);
        // 卡片本体保留静态恒宽 1.0px 结构边，选中态绝不向内增厚。
        primitives.push(outlined(
            item,
            ITEMS_VIEW_RADIUS,
            if disabled {
                Token::CONTROL_DISABLED_BG
            } else if selected {
                Token::PRIMARY_SOFT
            } else if pressed {
                Token::PRESSED
            } else if hovered {
                Token::HOVER
            } else {
                Token::CARD_BG
            },
            if disabled {
                Token::NONE
            } else {
                Token::CARD_BORDER
            },
            1.0,
            0.0,
            z + 1,
        ));
        // 动态选中选框在静态结构边外侧纯外扩绘制，未选中时透明度为 0 保持图元数恒定。
        let outline_idx = primitives.len();
        primitives.push(outset_outline(
            item,
            ITEMS_VIEW_RADIUS,
            Token::PRIMARY,
            2.0,
            0.0,
            if !disabled && selected { 1.0 } else { 0.0 },
            z + 2,
        ));
        outset_outlines.push(crate::OutsetOutlineSpec::uniform(
            outline_idx,
            item,
            ITEMS_VIEW_RADIUS,
            crate::OutlineWidthRole::Primary,
        ));
    }

    emit_glyphs(
        item_glyphs,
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
            let mut a11y = A11yNode::new(Role::Grid, "Items view", rect)
                .clickable()
                .disabled(disabled);
            if let Some(active_idx) = desc.selected.filter(|&i| i < desc.items) {
                a11y = a11y.with_active_descendant(
                    unbound_input::derive_item_id(
                        unbound_input::FocusId::new(node),
                        active_idx as u64,
                    )
                    .raw(),
                );
            }
            a11y
        }),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    };

    let items_scope = unbound_input::derive_scope_id(unbound_input::FocusId::new(node), 0x4954_5601);
    out.with_focus_scope(
        unbound_input::FocusScope::new(items_scope)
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

    if !disabled {
        for index in 0..desc.items {
            if let Some(item) = desc.item_rect(index) {
                let key = unbound_input::derive_item_id(
                    unbound_input::FocusId::new(node),
                    index as u64,
                )
                .raw();
                out.with_sub_control(
                    key,
                    HitRegion::new(key, CONTROL_LAYER, u32::from(z) + 1, item)
                        .with_cursor(CursorKind::Pointer),
                    A11yNode::new(Role::ListItem, format!("Item {}", index + 1), item).clickable(),
                    false,
                );
            }
        }
    }

    out
}

impl UiWidget for ItemsViewDesc {
    type State = Option<usize>;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::RovingGroup {
            orientation: unbound_input::RovingOrientation::Both,
            activation: unbound_input::RovingActivation::FollowFocus,
        };

    fn initial_state(&self) -> Self::State {
        self.selected
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(240.0), self.rect.height().max(120.0))
    }

    fn sync_state(&self, state: &mut Self::State) {
        if let Some(sel) = self.selected {
            if state.is_none() {
                *state = Some(sel);
            }
        }
        if let Some(cur) = *state {
            if self.items == 0 {
                *state = None;
            } else if cur >= self.items {
                *state = Some(self.items - 1);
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
        if self.disabled || self.items == 0 {
            return WidgetReduceOutcome::ignored();
        }
        let mut desc = self.clone();
        desc.rect = rect;
        match event {
            WidgetInputEvent::PointerDown { pos, .. } => {
                for idx in 0..desc.items {
                    if let Some(item_r) = desc.item_rect(idx) {
                        if item_r.contains_point(*pos) {
                            *state = Some(idx);
                            return WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(
                                idx,
                            ));
                        }
                    }
                }
                WidgetReduceOutcome::ignored()
            }
            WidgetInputEvent::Command { id, .. } => {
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
                    return WidgetReduceOutcome::ignored();
                };
                let topology = match desc.layout {
                    ItemsLayout::List => unbound_input::NavTopology::Linear {
                        orientation: unbound_input::RovingOrientation::Vertical,
                        wrap: false,
                    },
                    ItemsLayout::Grid => unbound_input::NavTopology::FixedGrid {
                        columns: desc.columns.max(1),
                        wrap: false,
                    },
                };
                let outcome = unbound_input::step_nav(
                    topology,
                    unbound_input::NavState {
                        focused_index: *state,
                        selected_index: *state,
                        count: desc.items,
                        page_size: desc.columns.max(1),
                    },
                    action,
                    unbound_input::RovingActivation::FollowFocus,
                    None,
                );
                *state = outcome.selected_index.or(outcome.focused_index);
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
        crate::items_view::emit_items_view(node, &desc, control, &mut [])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> ItemsViewDesc {
        ItemsViewDesc::new(Rect::new(0.0, 0.0, 300.0, 120.0), 6)
    }

    #[test]
    fn the_list_layout_stacks_one_column() {
        let d = desc();
        assert_eq!(d.effective_columns(), 1);
        assert_eq!(d.rows(), 6);
        let first = d.item_rect(0).expect("item 0");
        let second = d.item_rect(1).expect("item 1");
        assert!((first.origin.x - second.origin.x).abs() < 1e-4);
        assert!(first.max().y <= second.origin.y);
    }

    #[test]
    fn the_grid_layout_wraps_into_columns() {
        let d = desc().grid(3);
        assert_eq!(d.effective_columns(), 3);
        assert_eq!(d.rows(), 2);
        let first = d.item_rect(0).expect("item 0");
        let second = d.item_rect(1).expect("item 1");
        assert!(first.max().x <= second.origin.x);
    }

    #[test]
    fn the_primitive_count_is_constant_across_states() {
        let d = desc().grid(3).selected(2);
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
                        counts.push(emit_items_view(1, &d, state, &mut []).primitives.len());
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
    fn selected_item_keeps_static_border_and_emits_outset_outline() {
        let d = desc().grid(3).selected(2);
        let item = d.item_rect(2).expect("item 2");
        let output = emit_items_view(1, &d, ControlState::default(), &mut []);
        // 卡片本体保持静态 1.0px 结构边，选中时不向内增厚。
        let selected_card = output.primitives[1 + 2 * 2];
        assert_eq!(
            selected_card.border_token_or_tex,
            u32::from(Token::CARD_BORDER.raw())
        );
        assert_eq!(
            selected_card.border_width,
            unbound_math::f16::f32_to_f16(1.0)
        );
        // 动态选中选框位于卡片与静态结构边外侧。
        let outline = output.primitives[1 + 2 * 2 + 1];
        assert_eq!(outline.prim_type(), unbound_gpu::data::PrimType::Stroke);
        assert_eq!(outline.border_token_or_tex, u32::from(Token::PRIMARY.raw()));
        assert_eq!(outline.border_width, unbound_math::f16::f32_to_f16(2.0));
        assert!((outline.opacity() - 1.0).abs() < 0.01);
        assert!((outline.local_pos[0] - (item.origin.x - 2.0)).abs() < 1e-3);
        assert!((outline.local_pos[1] - (item.origin.y - 2.0)).abs() < 1e-3);
        assert!((outline.size[0] - (item.size.x + 4.0)).abs() < 1e-3);
        assert!((outline.size[1] - (item.size.y + 4.0)).abs() < 1e-3);
        assert_eq!(
            outline.corner_radii,
            unbound_math::f16::pack_radii([ITEMS_VIEW_RADIUS + 2.0; 4])
        );
        // 未选中项的动态选框槽位保持不可见。
        let idle_outline = output.primitives[1 + 1];
        assert_eq!(
            idle_outline.prim_type(),
            unbound_gpu::data::PrimType::Stroke
        );
        assert_eq!(idle_outline.opacity(), 0.0);
    }

    #[test]
    fn items_view_hover_and_pressed_use_calibrated_subtle_tokens() {
        let desc = ItemsViewDesc::new(Rect::new(0.0, 0.0, 260.0, 140.0), 4);
        let hovered = emit_items_view(
            1,
            &desc,
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &mut [],
        );
        let pressed = emit_items_view(
            1,
            &desc,
            ControlState {
                phase: PointerPhase::Pressed,
                ..ControlState::default()
            },
            &mut [],
        );
        assert_eq!(hovered.primitives.len(), pressed.primitives.len());
        assert_eq!(
            hovered.primitives[1].fill_token_or_uv,
            u32::from(Token::HOVER.raw())
        );
        assert_eq!(
            pressed.primitives[1].fill_token_or_uv,
            u32::from(Token::PRESSED.raw())
        );
    }
}
