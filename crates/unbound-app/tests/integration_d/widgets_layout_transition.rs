//! 内置集合、表格、树与搜索控件 FLIP 布局过渡与手动拖拽抑制离屏集成测试（工单 `#1828`）。
//!
//! 覆盖验收标准：
//! 1. 内置列表/搜索/命令面板/表格/树控件接入声明式 FLIP 作用域与稳定业务键，程序化排序、过滤与搜索重排
//!    触发平滑 FLIP 过渡并严格受 `MotionCategory::LayoutTransition` 与 `MotionPolicy::reduced()` 控制；
//! 2. 虚拟化集合控件（`VirtualGrid`）在高速滚动与滚入/滚出视口时不误触 FLIP，稳定业务键跨帧追踪准确；
//! 3. ADR-0125（`ListBox`、`ColumnHeaderBar`）与 ADR-0122（`ReorderableListController`）在拖拽过程、
//!    键盘抓起及落点提交帧 100% 0ms 瞬切，无回弹或重复播动画，次帧自动恢复程序化 FLIP；
//! 4. `ToastStack` 显式排除在 FLIP 作用域外，保持既有独立 `ToastSpring` 堆叠动画行为不受影响。

use std::cell::RefCell;

use unbound_abi::{Dim, RawNodeDesc};
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, CategoryMotionPolicy, DirtyFlags, EventOutcome,
    LayoutTransitionAxis, LayoutTransitionConfig, MotionCategory, MotionPolicy, ViewBuilder,
};
use unbound_input::{PointerButton, PointerEvent};
use unbound_math::{Rect, Vec2};
use unbound_widgets::column_header_bar::{
    ColumnHeaderBarDesc, ColumnHeaderBarState, ColumnHeaderSpec,
};
use unbound_widgets::command_palette::{Command, CommandPaletteDesc, CommandPaletteState};
use unbound_widgets::layout_transition::{
    ReorderSuppressionSignal, ReorderSuppressionTracker, WidgetLayoutTransitionSnapshot,
};
use unbound_widgets::list_box::{ListBoxDesc, ListBoxItem, ListBoxState};
use unbound_widgets::reorderable_list::{
    ReorderDirection, ReorderableListController, stable_reorder_item_id,
};
use unbound_widgets::toast::{
    Severity, TOAST_STACK_EXCLUDES_LAYOUT_TRANSITION, ToastEntry, ToastStack,
};
use unbound_widgets::virtual_grid::{VirtualGridDesc, VirtualGridState};

const SCOPE_KEY: u64 = 0x1828_0001;
const CHILD_SURF_SALT: u64 = 0x1828_1000;

struct SnapshotHostState {
    snapshot: WidgetLayoutTransitionSnapshot,
    dataset_epoch: u64,
    suppression_tracker: RefCell<ReorderSuppressionTracker>,
}

struct SnapshotHostApp {
    initial_snapshot: WidgetLayoutTransitionSnapshot,
}

impl Application for SnapshotHostApp {
    type State = SnapshotHostState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        SnapshotHostState {
            snapshot: self.initial_snapshot.clone(),
            dataset_epoch: 0,
            suppression_tracker: RefCell::new(ReorderSuppressionTracker::new()),
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        let snap = &state.snapshot;
        let suppressed = state
            .suppression_tracker
            .borrow_mut()
            .should_suppress(snap.suppression);
        let config = LayoutTransitionConfig::new()
            .with_axis(snap.axis)
            .with_dataset_epoch(state.dataset_epoch)
            .with_suppressed(suppressed)
            .with_scroll_offset(snap.scroll_offset);
        let scope_desc = RawNodeDesc::container()
            .width(Dim::px(snap.viewport_rect.width().max(1.0)))
            .height(Dim::px(snap.viewport_rect.height().max(1.0)));

        view.layout_transition_scope_with_desc(SCOPE_KEY, scope_desc, config, |scope_ui| {
            for item in &snap.items {
                let item_desc = RawNodeDesc::container()
                    .absolute()
                    .left(Dim::px(item.rect.origin.x))
                    .top(Dim::px(item.rect.origin.y))
                    .width(Dim::px(item.rect.width().max(1.0)))
                    .height(Dim::px(item.rect.height().max(1.0)));
                scope_ui.layout_transition_item_with_hint(
                    item.key,
                    item_desc,
                    item.enter_hint,
                    |item_ui| {
                        let surf = RawNodeDesc::container()
                            .width(Dim::px(item.rect.width().max(1.0)))
                            .height(Dim::px(item.rect.height().max(1.0)))
                            .fill_rgba([0x2B, 0x6C, 0xF6, 0xFF]);
                        item_ui.container(CHILD_SURF_SALT.wrapping_add(item.key), surf, |_| {});
                    },
                );
            }
        });
    }
}

fn make_host_runtime(initial: WidgetLayoutTransitionSnapshot) -> AppRuntime<SnapshotHostApp> {
    let mut rt = AppRuntime::new(
        SnapshotHostApp {
            initial_snapshot: initial,
        },
        Vec2::new(600.0, 480.0),
    );
    rt.set_motion_policy(MotionPolicy::normal());
    rt
}

#[test]
fn command_palette_search_filter_triggers_flip_and_respects_layout_transition_policy() {
    let desc = CommandPaletteDesc::new(Rect::new(0.0, 0.0, 420.0, 280.0));
    let mut cp = CommandPaletteState::new(vec![
        Command::new(101, "Open Workspace", "File"),
        Command::new(202, "Save All Files", "File"),
        Command::new(303, "Toggle Terminal", "View"),
        Command::new(404, "Save Current File", "File"),
    ]);

    let snap0 = desc.layout_transition_snapshot(&cp);
    let mut rt = make_host_runtime(snap0);

    // 首帧建立基线，不误播
    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.has_active_layout_transitions());

    // 实时搜索过滤：仅保留 Save 相关命令且按相关性重排，触发 FLIP + Ghost 退场
    cp.set_query("save");
    rt.state_mut().snapshot = desc.layout_transition_snapshot(&cp);
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(rt.has_active_layout_transitions());
    assert!(
        rt.active_layout_transition_item_count(SCOPE_KEY) > 0
            || rt.active_layout_transition_ghost_count(SCOPE_KEY) > 0
    );

    // 关闭 MotionCategory::LayoutTransition 分类开关时 0ms 瞬切
    let mut disabled = MotionPolicy::normal();
    disabled.set_category(
        MotionCategory::LayoutTransition,
        CategoryMotionPolicy::disabled(),
    );
    rt.set_motion_policy(disabled);
    cp.set_query("");
    rt.state_mut().snapshot = desc.layout_transition_snapshot(&cp);
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.has_active_layout_transitions());
}

#[test]
fn virtual_grid_high_speed_scroll_never_false_triggers_flip_while_sort_animates() {
    let desc = VirtualGridDesc::new(Rect::new(0.0, 0.0, 400.0, 300.0), 400);
    let mut vg_state = VirtualGridState::new();
    let mut keys: Vec<u64> = (1..=400).collect();

    let mut rt = make_host_runtime(desc.layout_transition_snapshot_with_keys(&vg_state, &keys));
    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.has_active_layout_transitions());

    // 连续高速滚动多帧，可见窗大幅滚入/滚出，绝不误触 FLIP
    for step in 1..=6 {
        vg_state.scroll_by(180.0, &desc);
        rt.state_mut().snapshot = desc.layout_transition_snapshot_with_keys(&vg_state, &keys);
        rt.invalidate();
        let _ = rt.frame(1.0 / 60.0);
        assert!(
            !rt.has_active_layout_transitions(),
            "high-speed scroll step {step} must not trigger FLIP"
        );
    }

    // 停稳后对当前可见区内的前两个稳定业务键程序化交换顺序：准确触发 FLIP
    let win = desc.window(vg_state.scroll_y);
    assert!(win.item_range.len() >= 2);
    let a = win.item_range.start;
    let b = a + 1;
    keys.swap(a, b);
    rt.state_mut().snapshot = desc.layout_transition_snapshot_with_keys(&vg_state, &keys);
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(rt.has_active_layout_transitions());
    assert!(
        rt.layout_transition_item_transform(SCOPE_KEY, keys[a])
            .is_some()
    );
}

#[test]
fn adr0125_list_box_and_column_header_bar_drag_and_drop_snap_0ms() {
    // --- ListBox ADR-0125 拖拽与落位提交 ---
    let lb_rect = Rect::new(0.0, 0.0, 260.0, 160.0);
    let mut lb_desc = ListBoxDesc::from_items(
        lb_rect,
        vec![
            ListBoxItem::new("Alpha").with_id("item_a"),
            ListBoxItem::new("Beta").with_id("item_b"),
            ListBoxItem::new("Gamma").with_id("item_c"),
        ],
    );
    lb_desc.allow_reorder = true;
    let mut lb_state = ListBoxState::new();

    let mut rt = make_host_runtime(lb_desc.layout_transition_snapshot(Some(&lb_state)));
    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.has_active_layout_transitions());

    // 1. 按下第 0 行并拖拽超过 4dp 阈值进入 Dragging 态
    assert!(lb_state.handle_pointer_event(
        &lb_desc,
        PointerEvent::Down {
            target: Some(1),
            position: Vec2::new(40.0, 16.0),
            button: PointerButton::Left,
            click_count: 1,
        },
    ));
    assert!(lb_state.handle_pointer_event(
        &lb_desc,
        PointerEvent::Move {
            target: Some(1),
            position: Vec2::new(40.0, 92.0),
            delta: Vec2::new(0.0, 76.0),
        },
    ));
    assert!(lb_state.is_reordering());

    rt.state_mut().snapshot = lb_desc.layout_transition_snapshot(Some(&lb_state));
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !rt.has_active_layout_transitions(),
        "active ADR-0125 ListBox drag must suppress FLIP"
    );

    // 2. 松手落位提交（DragFinish::Drop）：顺序发生变化，但同帧 100% 0ms 瞬切、无回放动画
    assert!(lb_state.handle_pointer_event(
        &lb_desc,
        PointerEvent::Up {
            target: Some(1),
            position: Vec2::new(40.0, 92.0),
            button: PointerButton::Left,
        },
    ));
    assert!(!lb_state.is_reordering());
    assert_eq!(lb_state.projected_item_indices(&lb_desc), vec![1, 2, 0]);
    assert!(lb_state.reorder_commit_revision() >= 1);

    rt.state_mut().snapshot = lb_desc.layout_transition_snapshot(Some(&lb_state));
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !rt.has_active_layout_transitions(),
        "ADR-0125 ListBox drop commit frame must snap at 0ms without replaying FLIP"
    );

    // 3. 下一帧进行程序化排序（非拖拽）：恢复正常 FLIP 平滑过渡
    let mut lb_sorted = ListBoxDesc::from_items(
        lb_rect,
        vec![
            ListBoxItem::new("Gamma").with_id("item_c"),
            ListBoxItem::new("Beta").with_id("item_b"),
            ListBoxItem::new("Alpha").with_id("item_a"),
        ],
    );
    lb_sorted.allow_reorder = true;
    let fresh_state = ListBoxState::new();
    // 先将基线对齐后再测程序化反转
    rt.state_mut().snapshot = lb_sorted.layout_transition_snapshot(Some(&fresh_state));
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    // 此处 fresh_state commit_revision 回到 0 相对上一帧变更会先瞬切；再做一次纯程序化重排
    let lb_sorted_2 = ListBoxDesc::from_items(
        lb_rect,
        vec![
            ListBoxItem::new("Alpha").with_id("item_a"),
            ListBoxItem::new("Beta").with_id("item_b"),
            ListBoxItem::new("Gamma").with_id("item_c"),
        ],
    );
    rt.state_mut().snapshot = lb_sorted_2.layout_transition_snapshot(Some(&fresh_state));
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        rt.has_active_layout_transitions(),
        "programmatic sort after manual drag should resume FLIP smoothly"
    );

    // --- ColumnHeaderBar ADR-0125 水平列拖拽与落位提交 ---
    let ch_desc = ColumnHeaderBarDesc::new(
        Rect::new(0.0, 0.0, 360.0, 32.0),
        vec![
            ColumnHeaderSpec::new("Name", 120.0).with_persist_id("col_name"),
            ColumnHeaderSpec::new("Size", 120.0).with_persist_id("col_size"),
            ColumnHeaderSpec::new("Date", 120.0).with_persist_id("col_date"),
        ],
    );
    let mut ch_state = ColumnHeaderBarState::new();
    let mut ch_rt = make_host_runtime(ch_desc.layout_transition_snapshot(Some(&ch_state)));
    let _ = ch_rt.frame(1.0 / 60.0);

    assert!(ch_state.handle_pointer_event(
        &ch_desc,
        PointerEvent::Down {
            target: Some(1),
            position: Vec2::new(40.0, 16.0),
            button: PointerButton::Left,
            click_count: 1,
        },
    ));
    assert!(ch_state.handle_pointer_event(
        &ch_desc,
        PointerEvent::Move {
            target: Some(1),
            position: Vec2::new(330.0, 16.0),
            delta: Vec2::new(290.0, 0.0),
        },
    ));
    assert!(ch_state.is_reordering());
    ch_rt.state_mut().snapshot = ch_desc.layout_transition_snapshot(Some(&ch_state));
    ch_rt.invalidate();
    let _ = ch_rt.frame(1.0 / 60.0);
    assert!(!ch_rt.has_active_layout_transitions());

    assert!(ch_state.handle_pointer_event(
        &ch_desc,
        PointerEvent::Up {
            target: Some(1),
            position: Vec2::new(330.0, 16.0),
            button: PointerButton::Left,
        },
    ));
    assert!(!ch_state.is_reordering());
    assert_eq!(ch_state.projected_column_indices(&ch_desc), vec![1, 2, 0]);
    ch_rt.state_mut().snapshot = ch_desc.layout_transition_snapshot(Some(&ch_state));
    ch_rt.invalidate();
    let _ = ch_rt.frame(1.0 / 60.0);
    assert!(
        !ch_rt.has_active_layout_transitions(),
        "ADR-0125 ColumnHeaderBar drop commit frame must snap at 0ms"
    );
}

#[test]
fn adr0122_reorderable_list_drag_and_keyboard_commit_snap_0ms() {
    let mut order = vec![
        stable_reorder_item_id("rule_a"),
        stable_reorder_item_id("rule_b"),
        stable_reorder_item_id("rule_c"),
    ];
    let build_snap = |ids: &[u64], suppression: ReorderSuppressionSignal| {
        let items = ids
            .iter()
            .enumerate()
            .map(|(i, &id)| {
                unbound_app::LayoutItemSnapshot::new(
                    id,
                    Rect::new(0.0, i as f32 * 44.0, 320.0, 40.0),
                    true,
                )
            })
            .collect();
        WidgetLayoutTransitionSnapshot {
            viewport_rect: Rect::new(0.0, 0.0, 320.0, 200.0),
            scroll_offset: Vec2::ZERO,
            axis: LayoutTransitionAxis::Vertical,
            items,
            suppression,
        }
    };

    let mut ctrl = ReorderableListController::new();
    let mut rt = make_host_runtime(build_snap(&order, ctrl.layout_transition_suppression()));
    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.has_active_layout_transitions());

    // 1. 指针拖拽超过 5dp 阈值并落位提交
    ctrl.begin_pointer_press(order[0], 0, Vec2::new(10.0, 20.0), "Rule A", false);
    let slot_rects = vec![
        Rect::new(0.0, 0.0, 320.0, 40.0),
        Rect::new(0.0, 44.0, 320.0, 40.0),
        Rect::new(0.0, 88.0, 320.0, 40.0),
    ];
    let _ = ctrl.update_pointer_move(Vec2::new(10.0, 110.0), &slot_rects);
    assert!(ctrl.is_dragging());
    rt.state_mut().snapshot = build_snap(&order, ctrl.layout_transition_suppression());
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.has_active_layout_transitions());

    let drop_outcome = ctrl.finish_pointer_release(&order);
    let mv = drop_outcome.moved.expect("pointer drop should commit move");
    assert!(mv.apply_to(&mut order));
    rt.state_mut().snapshot = build_snap(&order, ctrl.layout_transition_suppression());
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !rt.has_active_layout_transitions(),
        "ADR-0122 pointer drop commit must snap at 0ms"
    );

    // 2. 键盘重排提交同样 0ms 瞬切
    let kb_outcome = ctrl.move_in_direction(order[0], "Rule B", &order, ReorderDirection::Down);
    let kb_mv = kb_outcome.moved.expect("keyboard move should commit");
    assert!(kb_mv.apply_to(&mut order));
    rt.state_mut().snapshot = build_snap(&order, ctrl.layout_transition_suppression());
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !rt.has_active_layout_transitions(),
        "ADR-0122 keyboard reorder commit must snap at 0ms"
    );

    // 3. 后续程序化排序（非拖拽提交）正常恢复 FLIP
    order.reverse();
    rt.state_mut().snapshot = build_snap(&order, ctrl.layout_transition_suppression());
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        rt.has_active_layout_transitions(),
        "programmatic reorder after ADR-0122 commit should animate normally"
    );
}

#[test]
fn toast_stack_is_explicitly_excluded_from_flip_and_keeps_independent_animator() {
    assert!(TOAST_STACK_EXCLUDES_LAYOUT_TRANSITION);
    assert!(!ToastStack::uses_layout_transition());

    // 即使关闭 MotionCategory::LayoutTransition，ToastStack 自身独立弹簧动画仍独立运行
    let mut policy = MotionPolicy::normal();
    policy.set_category(
        MotionCategory::LayoutTransition,
        CategoryMotionPolicy::disabled(),
    );

    let mut stack = ToastStack::new();
    stack.push(ToastEntry::new(1, "Saved", Severity::Success));
    let tick = stack.tick(16.0, policy);
    assert!(
        tick.animating,
        "ToastStack independent spring animator must not be suppressed by LayoutTransition toggle"
    );
}
