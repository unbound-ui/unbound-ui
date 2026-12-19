//! L2 无头集成测试：验证树形视图运行时 2D 横向滚动全链路、防字形消失塑形与截断状态暴露（#2179 / #2176）：
//! - `TreeViewSpec` 携带 `scroll_x` / `content_width` 与 `ViewBuilder::tree_view` 二维滚轮 + `Shift+Wheel` 增量同步（不覆盖程序化水平滚动）；
//! - `emit_tree_view` 在开启 `horizontal_scroll` 且内容超宽时注册显式 `ScrollPersistence::Ephemeral` 双向 `ScrollableArea` 并发射横向滚动条；
//! - `horizontal_scroll = false` 时严格保持单轴纵向行为零回归；
//! - 深层级节点（`depth >= 12` 窄视口 `180px`）开启横向滚动时按完整内容宽塑形并应用 `scroll_x` 偏移，彻底消除 `avail_width <= 0` 字形消失；
//! - `AppRuntime::is_tree_row_label_truncated`、`ViewBuilder::is_tree_row_label_truncated` 与 `TreeViewState::is_row_label_truncated` 准确区分截断与未截断行标签。

use std::cell::RefCell;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, Modifiers, ViewBuilder,
};
use unbound_gpu::data::PrimType;
use unbound_math::{Rect, Vec2};
use unbound_widgets::{
    ScrollAxis, ScrollBehavior, ScrollPersistence, ScrollbarAxis, TreeIndentPolicy, TreeViewDesc,
    TreeViewState,
};
use unbound_world::virtualize::TreeRow;

const TREE_KEY: u64 = 92_179;
const ROW_SHORT_ID: u64 = 1001;
const ROW_LONG_ID: u64 = 1002;
const ROW_DEEP_ID: u64 = 2013;

struct Tree2dApp {
    viewport_rect: Rect,
    horizontal_scroll: bool,
    indent_policy: TreeIndentPolicy,
    include_deep_chain: bool,
    programmatic_scroll_to_deep: Arc<AtomicBool>,
    observed_view_truncated_short: Arc<AtomicBool>,
    observed_view_truncated_long: Arc<AtomicBool>,
}

impl Tree2dApp {
    fn new(viewport_rect: Rect, horizontal_scroll: bool, include_deep_chain: bool) -> Self {
        Self {
            viewport_rect,
            horizontal_scroll,
            indent_policy: TreeIndentPolicy::Linear,
            include_deep_chain,
            programmatic_scroll_to_deep: Arc::new(AtomicBool::new(false)),
            observed_view_truncated_short: Arc::new(AtomicBool::new(false)),
            observed_view_truncated_long: Arc::new(AtomicBool::new(false)),
        }
    }

    fn build_desc(&self) -> TreeViewDesc {
        TreeViewDesc::new(self.viewport_rect)
            .with_horizontal_scroll(self.horizontal_scroll)
            .with_indent_policy(self.indent_policy)
    }
}

struct Tree2dState {
    tree: RefCell<TreeViewState>,
}

impl Application for Tree2dApp {
    type State = Tree2dState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        let mut tree = TreeViewState::new(28.0);
        if self.include_deep_chain {
            let roots = vec![TreeRow::new(2000, 0, true)];
            for depth in 0u16..13 {
                tree.tree.set_expanded(2000 + u64::from(depth), true);
            }
            tree.rebuild(&roots, |parent_id| {
                if (2000..2013).contains(&parent_id) {
                    let next_id = parent_id + 1;
                    let next_depth = (next_id - 2000) as u16;
                    vec![TreeRow::new(next_id, next_depth, next_id < 2013)]
                } else {
                    Vec::new()
                }
            });
            for depth in 0u16..13 {
                tree.set_row_label(2000 + u64::from(depth), format!("dir_{depth}"));
            }
            tree.set_row_label(ROW_DEEP_ID, "deep_leaf_visible_label_node");
        } else {
            let roots = vec![
                TreeRow::new(ROW_SHORT_ID, 0, false),
                TreeRow::new(ROW_LONG_ID, 0, false),
            ];
            tree.rebuild(&roots, |_| Vec::new());
            tree.set_row_label(ROW_SHORT_ID, "src");
            tree.set_row_label(
                ROW_LONG_ID,
                "very_long_directory_and_module_identifier_exceeding_narrow_viewport_width",
            );
        }
        Tree2dState {
            tree: RefCell::new(tree),
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::default()
    }

    fn view(&mut self, state: &Self::State, v: &mut ViewBuilder<'_>) {
        let desc = self.build_desc();
        let mut tree = state.tree.borrow_mut();
        if self
            .programmatic_scroll_to_deep
            .swap(false, Ordering::SeqCst)
        {
            let target_id = if self.include_deep_chain {
                ROW_DEEP_ID
            } else {
                ROW_LONG_ID
            };
            let _ = tree.ensure_row_horizontally_visible(&desc, target_id, ScrollBehavior::Instant);
        }
        self.observed_view_truncated_short.store(
            v.is_tree_row_label_truncated(TREE_KEY, ROW_SHORT_ID),
            Ordering::SeqCst,
        );
        self.observed_view_truncated_long.store(
            v.is_tree_row_label_truncated(TREE_KEY, ROW_LONG_ID),
            Ordering::SeqCst,
        );
        let _ = v.tree_view(TREE_KEY, desc, &mut tree);
    }
}

fn glyph_xs_in_y_band(rt: &AppRuntime<Tree2dApp>, min_y: f32, max_y: f32) -> Vec<f32> {
    rt.host_primitives()
        .iter()
        .filter(|p| {
            (p.prim_type_and_flags & 0xFF) == PrimType::Glyph as u32
                && p.local_pos[1] >= min_y
                && p.local_pos[1] <= max_y
        })
        .map(|p| p.local_pos[0])
        .collect()
}

#[test]
fn tree_view_2d_wheel_shift_wheel_and_programmatic_horizontal_scroll_sync() {
    let rect = Rect::new(0.0, 0.0, 180.0, 200.0);
    let app = Tree2dApp::new(rect, true, false);
    let trigger_prog = Arc::clone(&app.programmatic_scroll_to_deep);
    let mut rt = AppRuntime::new(app, Vec2::new(640.0, 480.0));
    let _ = rt.frame(0.0);

    // 1. 开启 horizontal_scroll 且内容超宽时注册显式 Ephemeral 双向 ScrollableArea 与横向滚动条
    let area = rt
        .scroll_areas()
        .iter()
        .find(|a| a.id == TREE_KEY)
        .expect("overflowing tree_view with horizontal_scroll must register ScrollableArea");
    assert_eq!(area.axis, ScrollAxis::Both);
    assert_eq!(area.persistence, ScrollPersistence::Ephemeral);
    assert!(
        area.content_size.x > rect.width(),
        "content_size.x ({}) must exceed viewport width ({})",
        area.content_size.x,
        rect.width()
    );
    assert!(
        rt.scrollbar_track_rect(TREE_KEY, ScrollbarAxis::Horizontal)
            .is_some(),
        "overflowing horizontal tree_view must emit horizontal scrollbar track"
    );

    // 2. 二维滚轮水平分量 (delta.x < 0 向右滚) 正确同步至 TreeViewState::scroll_offset_x
    let center = Vec2::new(90.0, 40.0);
    let dirty = rt.wheel(center, Vec2::new(-1.0, 0.0));
    assert_ne!(dirty, DirtyFlags::NONE);
    let _ = rt.frame(0.0);
    let after_2d_x = rt.state().tree.borrow().scroll_offset_x();
    assert!(
        after_2d_x > 20.0,
        "2D horizontal wheel must advance TreeViewState scroll_offset_x, got {after_2d_x}"
    );

    // 3. Shift+Wheel (delta.y < 0 + Shift) 正确映射为水平滚动增量并同步至 TreeViewState
    rt.set_modifiers(Modifiers {
        shift: true,
        ..Modifiers::default()
    });
    let _ = rt.wheel(center, Vec2::new(0.0, -1.0));
    rt.set_modifiers(Modifiers::default());
    let _ = rt.frame(0.0);
    let after_shift_x = rt.state().tree.borrow().scroll_offset_x();
    assert!(
        after_shift_x > after_2d_x + 20.0,
        "Shift+Wheel must further advance scroll_offset_x ({after_shift_x} vs {after_2d_x})"
    );

    // 4. 程序化水平滚动 (ensure_row_horizontally_visible) 不被后续帧的旧滚轮水位覆盖
    trigger_prog.store(true, Ordering::SeqCst);
    rt.request_full_rebuild();
    let _ = rt.frame(0.0);
    let after_prog_x = rt.state().tree.borrow().scroll_offset_x();
    // 再重建一帧无滚轮事件，验证程序化偏移稳定保持
    rt.request_full_rebuild();
    let _ = rt.frame(0.0);
    let stable_x = rt.state().tree.borrow().scroll_offset_x();
    assert!(
        (stable_x - after_prog_x).abs() < 0.05,
        "programmatic horizontal scroll ({after_prog_x}) must not be overwritten on next frame ({stable_x})"
    );
}

#[test]
fn tree_view_horizontal_scroll_disabled_keeps_vertical_only_compatibility() {
    let rect = Rect::new(0.0, 0.0, 180.0, 200.0);
    let app = Tree2dApp::new(rect, false, false);
    let mut rt = AppRuntime::new(app, Vec2::new(640.0, 480.0));
    let _ = rt.frame(0.0);

    // 关闭 horizontal_scroll 且内容未纵向溢出时，不应注册横向滚动区或横向滚动条
    assert!(
        rt.scroll_areas()
            .iter()
            .all(|a| a.id != TREE_KEY || a.axis == ScrollAxis::Vertical),
        "horizontal_scroll=false must never register a horizontal/both ScrollableArea"
    );
    assert!(
        rt.scrollbar_track_rect(TREE_KEY, ScrollbarAxis::Horizontal)
            .is_none(),
        "horizontal_scroll=false must not emit horizontal scrollbar"
    );

    // 即使派发水平滚轮或 Shift+Wheel，水平偏移仍保持 0.0
    let center = Vec2::new(90.0, 40.0);
    let _ = rt.wheel(center, Vec2::new(-2.0, 0.0));
    rt.set_modifiers(Modifiers {
        shift: true,
        ..Modifiers::default()
    });
    let _ = rt.wheel(center, Vec2::new(0.0, -2.0));
    rt.set_modifiers(Modifiers::default());
    let _ = rt.frame(0.0);
    let offset_x = rt.state().tree.borrow().scroll_offset_x();
    assert!(
        offset_x.abs() < 1e-4,
        "horizontal_scroll=false must keep scroll_offset_x at 0.0, got {offset_x}"
    );
}

#[test]
fn tree_view_deep_node_in_narrow_viewport_shapes_glyphs_and_shifts_with_scroll_x() {
    // depth = 13 在 Linear (16px/层) 下缩进 208px，远超 180px 窄视口（常规 avail_width <= 0）
    let rect = Rect::new(0.0, 0.0, 180.0, 440.0);
    let app = Tree2dApp::new(rect, true, true);
    let mut rt = AppRuntime::new(app, Vec2::new(640.0, 480.0));
    let _ = rt.frame(0.0);

    // 第 14 行 (index 13, depth 13) 位于 y ∈ [13 * 28, 14 * 28) = [364, 392)
    let deep_glyphs_before = glyph_xs_in_y_band(&rt, 364.0, 392.0);
    assert!(
        !deep_glyphs_before.is_empty(),
        "deep node (depth=13) in 180px narrow viewport with horizontal_scroll=true must emit non-empty glyphs"
    );
    let min_x_before = deep_glyphs_before
        .iter()
        .copied()
        .fold(f32::INFINITY, f32::min);

    // 通过横向滚轮向右滚动后，深层级节点字形 X 坐标应向左平移
    let _ = rt.wheel(Vec2::new(90.0, 200.0), Vec2::new(-2.0, 0.0));
    let _ = rt.frame(0.0);
    let deep_glyphs_after = glyph_xs_in_y_band(&rt, 364.0, 392.0);
    assert!(
        !deep_glyphs_after.is_empty(),
        "deep node glyphs must remain non-empty after horizontal scrolling"
    );
    let min_x_after = deep_glyphs_after
        .iter()
        .copied()
        .fold(f32::INFINITY, f32::min);
    assert!(
        min_x_after < min_x_before - 20.0,
        "horizontal scroll must shift deep node glyphs left ({min_x_after} vs {min_x_before})"
    );
}

#[test]
fn tree_view_exposes_row_label_truncation_state_for_both_elided_and_horizontal_modes() {
    let rect = Rect::new(0.0, 0.0, 180.0, 200.0);

    // 1. 默认省略截断模式 (horizontal_scroll = false)：短标签未截断，超长标签被截断
    let app_elide = Tree2dApp::new(rect, false, false);
    let vb_short = Arc::clone(&app_elide.observed_view_truncated_short);
    let vb_long = Arc::clone(&app_elide.observed_view_truncated_long);
    let mut rt_elide = AppRuntime::new(app_elide, Vec2::new(640.0, 480.0));
    let _ = rt_elide.frame(0.0);
    assert!(
        !rt_elide.is_tree_row_label_truncated(TREE_KEY, ROW_SHORT_ID),
        "short label must not be marked truncated"
    );
    assert!(
        rt_elide.is_tree_row_label_truncated(TREE_KEY, ROW_LONG_ID),
        "long label exceeding narrow viewport must be marked truncated"
    );
    // 再重建一帧验证 ViewBuilder 与 TreeViewState 同步收到上一帧截断状态
    rt_elide.request_full_rebuild();
    let _ = rt_elide.frame(0.0);
    assert!(!vb_short.load(Ordering::SeqCst));
    assert!(vb_long.load(Ordering::SeqCst));
    {
        let st = rt_elide.state().tree.borrow();
        assert!(!st.is_row_label_truncated(ROW_SHORT_ID));
        assert!(st.is_row_label_truncated(ROW_LONG_ID));
    }

    // 2. 开启水平滚动模式 (horizontal_scroll = true)：视口内完整可见的短标签为 false，超出视口右缘的长标签为 true
    let app_h = Tree2dApp::new(rect, true, false);
    let mut rt_h = AppRuntime::new(app_h, Vec2::new(640.0, 480.0));
    let _ = rt_h.frame(0.0);
    assert!(
        !rt_h.is_tree_row_label_truncated(TREE_KEY, ROW_SHORT_ID),
        "short label fitting inside viewport must not be marked truncated in horizontal_scroll mode"
    );
    assert!(
        rt_h.is_tree_row_label_truncated(TREE_KEY, ROW_LONG_ID),
        "long label overflowing viewport right edge must be marked truncated in horizontal_scroll mode"
    );
    rt_h.request_full_rebuild();
    let _ = rt_h.frame(0.0);
    {
        let st = rt_h.state().tree.borrow();
        assert!(!st.is_row_label_truncated(ROW_SHORT_ID));
        assert!(st.is_row_label_truncated(ROW_LONG_ID));
    }
}

#[test]
fn tree_view_pointer_move_updates_hovered_and_repaints() {
    let rect = Rect::new(0.0, 0.0, 260.0, 200.0);
    let app = Tree2dApp::new(rect, false, false);
    let mut rt = AppRuntime::new(app, Vec2::new(640.0, 480.0));
    let _ = rt.frame(0.0);

    // 1. 指针移入第 1 行（y = 14.0）：hovered 更新为 ROW_SHORT_ID 且触发 PAINT 脏标。
    let dirty_enter = rt.pointer_move(Vec2::new(80.0, 14.0));
    assert!(dirty_enter.contains(DirtyFlags::PAINT));
    assert_eq!(rt.context().hovered, Some(ROW_SHORT_ID));

    // 2. 指针切换到第 2 行（y = 42.0）：hovered 更新为 ROW_LONG_ID 且触发 PAINT 脏标。
    let dirty_switch = rt.pointer_move(Vec2::new(80.0, 42.0));
    assert!(dirty_switch.contains(DirtyFlags::PAINT));
    assert_eq!(rt.context().hovered, Some(ROW_LONG_ID));

    // 3. 指针移出树视口（y = 300.0）：hovered 清空且触发 PAINT 脏标。
    let dirty_leave = rt.pointer_move(Vec2::new(80.0, 300.0));
    assert!(dirty_leave.contains(DirtyFlags::PAINT));
    assert_eq!(rt.context().hovered, None);
}
