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
use unbound_widgets::alert::Severity;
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
use unbound_widgets::toast::{TOAST_STACK_EXCLUDES_LAYOUT_TRANSITION, ToastEntry, ToastStack};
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
                let item_desc = RawNodeDesc::container().absolute().bounds(
                    item.rect.origin.x,
                    item.rect.origin.y,
                    item.rect.width().max(1.0),
                    item.rect.height().max(1.0),
                );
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
    let mut cats = [CategoryMotionPolicy::normal(); 5];
    cats[MotionCategory::LayoutTransition.index()].enabled = false;
    let disabled = MotionPolicy::with_categories(true, false, 1.0, cats);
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
        1_000,
    ));
    assert!(lb_state.handle_pointer_event(
        &lb_desc,
        PointerEvent::Move {
            target: Some(1),
            position: Vec2::new(40.0, 92.0),
            delta: Vec2::new(0.0, 76.0),
        },
        1_060,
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
        1_200,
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
            ColumnHeaderSpec::new("Name", 120.0).with_id("col_name"),
            ColumnHeaderSpec::new("Size", 120.0).with_id("col_size"),
            ColumnHeaderSpec::new("Date", 120.0).with_id("col_date"),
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
        1_000,
    ));
    assert!(ch_state.handle_pointer_event(
        &ch_desc,
        PointerEvent::Move {
            target: Some(1),
            position: Vec2::new(330.0, 16.0),
            delta: Vec2::new(290.0, 0.0),
        },
        1_060,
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
        1_200,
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
    ctrl.begin_pointer_press_at(order[0], 0, Vec2::new(10.0, 20.0), "Rule A", false, 1_000);
    let slot_rects = vec![
        (order[0], Rect::new(0.0, 0.0, 320.0, 40.0)),
        (order[1], Rect::new(0.0, 44.0, 320.0, 40.0)),
        (order[2], Rect::new(0.0, 88.0, 320.0, 40.0)),
    ];
    let _ = ctrl.update_pointer_move_at(Vec2::new(10.0, 110.0), &slot_rects, 1_060);
    assert!(ctrl.is_dragging());
    rt.state_mut().snapshot = build_snap(&order, ctrl.layout_transition_suppression());
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.has_active_layout_transitions());

    let drop_outcome = ctrl.finish_pointer_release_at(&order, 1_200);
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
    const { assert!(TOAST_STACK_EXCLUDES_LAYOUT_TRANSITION) };
    assert!(!ToastStack::uses_layout_transition());

    // 即使关闭 MotionCategory::LayoutTransition，ToastStack 自身独立弹簧动画仍独立运行
    let mut cats = [CategoryMotionPolicy::normal(); 5];
    cats[MotionCategory::LayoutTransition.index()].enabled = false;
    let policy = MotionPolicy::with_categories(true, false, 1.0, cats);

    let mut stack = ToastStack::new();
    stack.push(ToastEntry::new(1, "Saved", Severity::Success));
    let tick = stack.tick(16.0, policy);
    assert!(
        tick.animating,
        "ToastStack independent spring animator must not be suppressed by LayoutTransition toggle"
    );
}

const REAL_CP_KEY: u64 = 0x1828_A001;
const REAL_CHB_KEY: u64 = 0x1828_A002;
const REAL_GDT_KEY: u64 = 0x1828_A003;
const REAL_LB_KEY: u64 = 0x1828_A004;
const REAL_TV_KEY: u64 = 0x1828_A005;

struct RealCommandPaletteState {
    cp: CommandPaletteState,
}

struct RealCommandPaletteApp;

impl Application for RealCommandPaletteApp {
    type State = RealCommandPaletteState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        let mut cp = CommandPaletteState::new(vec![
            Command::new(101, "Open Workspace", "File"),
            Command::new(202, "Save All Files", "File"),
            Command::new(303, "Toggle Terminal", "View"),
            Command::new(404, "Save Current File", "File"),
        ]);
        cp.open();
        RealCommandPaletteState { cp }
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
        let desc = CommandPaletteDesc::new(Rect::new(40.0, 40.0, 420.0, 280.0));
        view.command_palette(REAL_CP_KEY, desc, &state.cp);
    }
}

#[test]
fn real_command_palette_view_builder_search_triggers_flip_and_ghost() {
    let mut rt = AppRuntime::new(RealCommandPaletteApp, Vec2::new(640.0, 480.0));
    rt.set_motion_policy(MotionPolicy::normal());

    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.has_active_layout_transitions());

    // 通过真实 view.command_palette(...) 管线驱动搜索过滤与重排。
    rt.state_mut().cp.set_query("save");
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        rt.has_active_layout_transitions(),
        "real view.command_palette search must trigger FLIP"
    );
    assert!(
        rt.active_layout_transition_ghost_count(unbound_app::command_palette_input_key(
            REAL_CP_KEY
        )) > 0,
        "filtered-out commands must emit Ghost exit in real command_palette pipeline"
    );
    assert!(
        rt.scene().transforms.len() > 1,
        "real command_palette FLIP must inject non-identity GpuTransform"
    );

    // 后续动画帧保持 ZeroLayout。
    let _ = rt.frame(0.04);
    assert!(!rt.last_frame_ran_layout());

    // 关闭 LayoutTransition 分类时 0ms 瞬切。
    let mut cats = [CategoryMotionPolicy::normal(); 5];
    cats[MotionCategory::LayoutTransition.index()].enabled = false;
    let disabled = MotionPolicy::with_categories(true, false, 1.0, cats);
    rt.set_motion_policy(disabled);
    rt.state_mut().cp.set_query("");
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.has_active_layout_transitions());
}

struct RealColumnHeaderBarState {
    columns: Vec<ColumnHeaderSpec>,
    header_state: ColumnHeaderBarState,
}

struct RealColumnHeaderBarApp;

impl Application for RealColumnHeaderBarApp {
    type State = RealColumnHeaderBarState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        RealColumnHeaderBarState {
            columns: vec![
                ColumnHeaderSpec::new("Name", 120.0).with_id("col_name"),
                ColumnHeaderSpec::new("Size", 120.0).with_id("col_size"),
                ColumnHeaderSpec::new("Date", 120.0).with_id("col_date"),
            ],
            header_state: ColumnHeaderBarState::new(),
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
        let desc =
            ColumnHeaderBarDesc::new(Rect::new(0.0, 0.0, 360.0, 32.0), state.columns.clone());
        view.column_header_bar(REAL_CHB_KEY, desc, &state.header_state);
    }
}

#[test]
fn real_column_header_bar_view_builder_manual_drag_snaps_and_programmatic_reorder_flips() {
    let mut rt = AppRuntime::new(RealColumnHeaderBarApp, Vec2::new(600.0, 200.0));
    rt.set_motion_policy(MotionPolicy::normal());

    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.has_active_layout_transitions());

    // 1. 程序化列重排（非手动拖拽）：通过真实 view.column_header_bar(...) 管线触发平滑 FLIP 变换。
    rt.state_mut().columns.reverse();
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        rt.has_active_layout_transitions(),
        "real column_header_bar programmatic reorder must trigger FLIP"
    );
    assert!(
        rt.scene().transforms.len() > 1,
        "real column_header_bar FLIP must inject non-identity GpuTransform"
    );
    for _ in 0..15 {
        let _ = rt.frame(0.05);
    }
    assert!(!rt.has_active_layout_transitions());

    // 2. 通过真实 view.column_header_bar(...) 执行 ADR-0125 手动拖拽与落位提交：必须 0ms 瞬切。
    let ch_desc =
        ColumnHeaderBarDesc::new(Rect::new(0.0, 0.0, 360.0, 32.0), rt.state().columns.clone());
    assert!(rt.state_mut().header_state.handle_pointer_event(
        &ch_desc,
        PointerEvent::Down {
            target: Some(1),
            position: Vec2::new(40.0, 16.0),
            button: PointerButton::Left,
            click_count: 1,
        },
        1_000,
    ));
    assert!(rt.state_mut().header_state.handle_pointer_event(
        &ch_desc,
        PointerEvent::Move {
            target: Some(1),
            position: Vec2::new(330.0, 16.0),
            delta: Vec2::new(290.0, 0.0),
        },
        1_060,
    ));
    assert!(rt.state().header_state.is_reordering());
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !rt.has_active_layout_transitions(),
        "real column_header_bar active drag must suppress FLIP"
    );

    assert!(rt.state_mut().header_state.handle_pointer_event(
        &ch_desc,
        PointerEvent::Up {
            target: Some(1),
            position: Vec2::new(330.0, 16.0),
            button: PointerButton::Left,
        },
        1_200,
    ));
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !rt.has_active_layout_transitions(),
        "real column_header_bar drop commit must snap at 0ms"
    );
}

struct RealTableAndListState {
    rows: Vec<Vec<String>>,
    lb_items: Vec<ListBoxItem>,
}

struct RealTableAndListApp;

impl Application for RealTableAndListApp {
    type State = RealTableAndListState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        RealTableAndListState {
            rows: vec![
                vec!["Charlie".to_owned(), "30".to_owned()],
                vec!["Alpha".to_owned(), "10".to_owned()],
                vec!["Bravo".to_owned(), "20".to_owned()],
            ],
            lb_items: vec![
                ListBoxItem::new("Alpha").with_id("lb_a"),
                ListBoxItem::new("Beta").with_id("lb_b"),
                ListBoxItem::new("Gamma").with_id("lb_c"),
            ],
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        if matches!(event, AppEvent::NodePointerEnter { node, .. } if node == REAL_GDT_KEY) {
            let mut store = ctx.state_store_mut();
            let gdt_state = store.use_state::<unbound_widgets::GenericDataTableState>(REAL_GDT_KEY);
            gdt_state.cycle_sort(0);
            return EventOutcome::new(DirtyFlags::LAYOUT.merge(DirtyFlags::PAINT));
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        use unbound_widgets::{DataColumnSpec, GenericDataTableDesc};

        let gdt = GenericDataTableDesc::new(
            Rect::new(0.0, 0.0, 320.0, 200.0),
            vec![
                DataColumnSpec::new("name", "Name", 180.0),
                DataColumnSpec::new("score", "Score", 100.0),
            ],
            6,
        )
        .with_rows(state.rows.clone());
        view.generic_data_table(REAL_GDT_KEY, gdt);

        let mut lb =
            ListBoxDesc::from_items(Rect::new(0.0, 220.0, 260.0, 140.0), state.lb_items.clone());
        lb.allow_reorder = true;
        view.add(REAL_LB_KEY, lb);
    }
}

#[test]
fn real_generic_data_table_and_list_box_view_builder_flip_and_drag_snap() {
    let mut rt = AppRuntime::new(RealTableAndListApp, Vec2::new(640.0, 480.0));
    rt.set_motion_policy(MotionPolicy::normal());

    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.has_active_layout_transitions());

    // 1. 通过真实 view.generic_data_table(...) 的列排序触发 FLIP 并注入 GpuTransform。
    let _ = rt.dispatch(AppEvent::NodePointerEnter {
        node: REAL_GDT_KEY,
        local_pos: Vec2::ZERO,
    });
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        rt.active_layout_transition_item_count(REAL_GDT_KEY) >= 2,
        "real view.generic_data_table sort must trigger FLIP on reordered rows"
    );
    assert!(
        rt.scene().transforms.len() > 1,
        "real generic_data_table FLIP must inject non-identity GpuTransform"
    );

    // 推进至收敛。
    for _ in 0..15 {
        let _ = rt.frame(0.02);
        if !rt.has_active_layout_transitions() {
            break;
        }
    }
    assert!(!rt.has_active_layout_transitions());

    // 2. 通过真实 view.add(REAL_LB_KEY, ListBoxDesc) 执行程序化重排触发 FLIP。
    rt.state_mut().lb_items.reverse();
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        rt.active_layout_transition_item_count(REAL_LB_KEY) >= 2,
        "real view.add(ListBoxDesc) programmatic reorder must trigger FLIP"
    );
    assert!(rt.scene().transforms.len() > 1);
}

struct RealTreeViewState {
    tree_state: RefCell<unbound_widgets::TreeViewState>,
}

struct RealTreeViewApp;

impl Application for RealTreeViewApp {
    type State = RealTreeViewState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        use unbound_widgets::TreeViewDensity;
        use unbound_world::TreeRow;
        let mut ts = unbound_widgets::TreeViewState::new_with_density(TreeViewDensity::Standard);
        let roots = vec![TreeRow::new(1, 0, true), TreeRow::new(2, 0, false)];
        ts.set_expanded(1, true, &roots, |id| {
            if id == 1 {
                vec![TreeRow::new(11, 1, false), TreeRow::new(12, 1, false)]
            } else {
                Vec::new()
            }
        });
        ts.set_row_label(1, "Folder A");
        ts.set_row_label(11, "Child 1");
        ts.set_row_label(12, "Child 2");
        ts.set_row_label(2, "Sibling B");
        RealTreeViewState {
            tree_state: RefCell::new(ts),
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
        let desc = unbound_widgets::TreeViewDesc::new(Rect::new(0.0, 0.0, 260.0, 220.0));
        let mut ts = state.tree_state.borrow_mut();
        view.tree_view(REAL_TV_KEY, desc, &mut ts);
    }
}

#[test]
fn real_tree_view_view_builder_collapse_triggers_flip_and_ghost() {
    let mut rt = AppRuntime::new(RealTreeViewApp, Vec2::new(400.0, 320.0));
    // 关闭 Movement 令原生 SubtreeTransition 瞬切，验证独立 LayoutTransition 分类仍驱动 TreeView FLIP 与 Ghost。
    let layout_only = MotionPolicy::normal().with_category(
        MotionCategory::Movement,
        unbound_anim::CategoryMotionPolicy::new(false, 1.0),
    );
    rt.set_motion_policy(layout_only);

    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.has_active_layout_transitions());

    // 折叠父节点 1：子节点 11/12 退场 Ghost，兄弟节点 2 上移 FLIP。
    {
        use unbound_world::TreeRow;
        let roots = vec![TreeRow::new(1, 0, true), TreeRow::new(2, 0, false)];
        rt.state()
            .tree_state
            .borrow_mut()
            .set_expanded(1, false, &roots, |_| Vec::new());
    }
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        rt.has_active_layout_transitions(),
        "real view.tree_view collapse must trigger FLIP"
    );
    assert!(
        rt.active_layout_transition_item_count(REAL_TV_KEY) >= 1,
        "sibling row moving upward after tree collapse must animate FLIP"
    );
    assert_eq!(
        rt.active_layout_transition_ghost_count(REAL_TV_KEY),
        2,
        "collapsed child rows must emit 2 exiting Ghosts"
    );
    assert!(rt.scene().transforms.len() > 1);
}

struct TreeClickEventRecord {
    clicks: Vec<(u64, u8)>,
    double_clicks: Vec<u64>,
}

struct TreeClickTestState {
    tree_state: RefCell<unbound_widgets::TreeViewState>,
    events: TreeClickEventRecord,
}

struct TreeClickTestApp;

impl Application for TreeClickTestApp {
    type State = TreeClickTestState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        use unbound_widgets::TreeViewDensity;
        use unbound_world::TreeRow;
        let mut ts = unbound_widgets::TreeViewState::new_with_density(TreeViewDensity::Standard);
        let roots = vec![TreeRow::new(1, 0, true), TreeRow::new(2, 0, false)];
        ts.set_expanded(1, true, &roots, |id| {
            if id == 1 {
                vec![TreeRow::new(11, 1, false)]
            } else {
                Vec::new()
            }
        });
        ts.set_row_label(1, "Folder A");
        ts.set_row_label(11, "Child 1");
        ts.set_row_label(2, "Sibling B");
        TreeClickTestState {
            tree_state: RefCell::new(ts),
            events: TreeClickEventRecord {
                clicks: Vec::new(),
                double_clicks: Vec::new(),
            },
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::Click { node, count, .. } => {
                state.events.clicks.push((node, count));
                EventOutcome::stopping(DirtyFlags::NONE)
            }
            AppEvent::DoubleClick { node, .. } => {
                state.events.double_clicks.push(node);
                EventOutcome::stopping(DirtyFlags::NONE)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        let desc = unbound_widgets::TreeViewDesc::new(Rect::new(0.0, 0.0, 260.0, 220.0));
        let mut ts = state.tree_state.borrow_mut();
        view.tree_view(REAL_TV_KEY, desc, &mut ts);
    }
}

#[test]
fn tree_view_toggle_chevron_blocks_double_click_while_row_body_keeps_double_click() {
    use unbound_input::PointerButton;

    let mut rt = AppRuntime::new(TreeClickTestApp, Vec2::new(400.0, 320.0));
    let _ = rt.frame(1.0 / 60.0);

    let toggle_key = unbound_widgets::tree_toggle_node(1);
    let toggle_bounds = rt
        .semantics()
        .get(toggle_key)
        .expect("tree toggle button semantic node must exist")
        .bounds;
    let toggle_center = Vec2::new(
        toggle_bounds.origin.x + toggle_bounds.size.x * 0.5,
        toggle_bounds.origin.y + toggle_bounds.size.y * 0.5,
    );

    // 在 500ms 双击窗口内快速连续点击展开/折叠箭头两次：
    // 框架应派发两次 Click(1) / Click(2)，但绝不派发 DoubleClick。
    let _ = rt.pointer_move(toggle_center);
    let _ = rt.pointer_down(toggle_center, PointerButton::Left);
    let _ = rt.pointer_up(toggle_center, PointerButton::Left);
    let _ = rt.frame(0.10);
    let _ = rt.pointer_down(toggle_center, PointerButton::Left);
    let _ = rt.pointer_up(toggle_center, PointerButton::Left);

    assert_eq!(
        rt.state().events.clicks,
        vec![(toggle_key, 1), (toggle_key, 2)],
        "rapid clicks on tree_toggle_node must still dispatch Click(1) and Click(2)"
    );
    assert!(
        rt.state().events.double_clicks.is_empty(),
        "tree_toggle_node must never dispatch AppEvent::DoubleClick"
    );

    // 超过 500ms 双击窗口后双击树行本体（远离箭头热区），应正常派发 DoubleClick。
    let _ = rt.frame(0.60);
    let row_bounds = rt
        .semantics()
        .get(1)
        .expect("tree row semantic node must exist")
        .bounds;
    let row_body_pos = Vec2::new(
        row_bounds.origin.x + row_bounds.size.x * 0.65,
        row_bounds.origin.y + row_bounds.size.y * 0.5,
    );
    let _ = rt.pointer_move(row_body_pos);
    let _ = rt.pointer_down(row_body_pos, PointerButton::Left);
    let _ = rt.pointer_up(row_body_pos, PointerButton::Left);
    let _ = rt.frame(0.10);
    let _ = rt.pointer_down(row_body_pos, PointerButton::Left);
    let _ = rt.pointer_up(row_body_pos, PointerButton::Left);

    assert_eq!(
        rt.state().events.double_clicks,
        vec![1],
        "double-clicking the tree row body must still dispatch AppEvent::DoubleClick"
    );
}

#[test]
fn tree_view_active_subtree_transition_suppresses_flip_and_forbids_node_id_fallback() {
    use unbound_gpu::PrimType;
    use unbound_world::TreeRow;

    let mut rt = AppRuntime::new(RealTreeViewApp, Vec2::new(400.0, 320.0));
    rt.set_motion_policy(MotionPolicy::normal());

    // 令子节点 11 带标签，子节点 12 显式无标签，验证快照保留与严禁回退 `Node <u64>`。
    {
        let mut ts = rt.state().tree_state.borrow_mut();
        ts.clear_row_labels();
        ts.set_row_label(1, "Folder A");
        ts.set_row_label(11, "Documents");
        ts.set_row_label(2, "Sibling B");
    }
    let _ = rt.frame(1.0 / 60.0);
    // 推进至初始展开态完全静息。
    {
        let mut ts = rt.state().tree_state.borrow_mut();
        let _ = ts.step_animations(0.30, MotionPolicy::normal());
    }
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !rt.state()
            .tree_state
            .borrow()
            .has_active_subtree_transitions()
    );
    assert!(!rt.has_active_layout_transitions());

    // 1. 正常开启动效时折叠父节点 1，并立即清空 row_labels 模拟宿主同步行为。
    {
        let roots = vec![TreeRow::new(1, 0, true), TreeRow::new(2, 0, false)];
        let mut ts = rt.state().tree_state.borrow_mut();
        assert!(ts.set_expanded(1, false, &roots, |_| Vec::new()));
        ts.clear_row_labels();
    }
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    assert!(
        rt.state()
            .tree_state
            .borrow()
            .has_active_subtree_transitions(),
        "normal motion collapse must activate native SubtreeTransition"
    );
    assert!(
        !rt.has_active_layout_transitions(),
        "active SubtreeTransition must suppress FLIP layout transitions"
    );
    assert_eq!(
        rt.active_layout_transition_item_count(REAL_TV_KEY),
        0,
        "active SubtreeTransition must not trigger FLIP Reorder springs"
    );
    assert_eq!(
        rt.active_layout_transition_ghost_count(REAL_TV_KEY),
        0,
        "active SubtreeTransition must emit zero FLIP exiting Ghosts"
    );

    // 验证折叠快照行 11 保留了 "Documents" 字形图元，而无标签的 12 零字形（绝不回退 `Node 12`）。
    let collapse_span_11 = rt.scene().node_spans[&(11 ^ 0x5452_4545_0003)];
    let glyphs_11 = rt.scene().primitives[collapse_span_11.0 as usize..collapse_span_11.1 as usize]
        .iter()
        .filter(|p| p.prim_type() == PrimType::Glyph)
        .count();
    assert!(
        glyphs_11 > 0,
        "labeled collapsing row must preserve its snapshot label glyphs after clear_row_labels"
    );

    let collapse_span_12 = rt.scene().node_spans[&(12 ^ 0x5452_4545_0003)];
    let glyphs_12 = rt.scene().primitives[collapse_span_12.0 as usize..collapse_span_12.1 as usize]
        .iter()
        .filter(|p| p.prim_type() == PrimType::Glyph)
        .count();
    assert_eq!(
        glyphs_12, 0,
        "unlabeled collapsing row must omit text rather than falling back to `Node <id>`"
    );

    // 2. 收敛尾帧后 FLIP 仍应保持静息，不因残余像素差误触 Reorder 弹簧。
    {
        let mut ts = rt.state().tree_state.borrow_mut();
        let _ = ts.step_animations(0.30, MotionPolicy::normal());
    }
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !rt.state()
            .tree_state
            .borrow()
            .has_active_subtree_transitions()
    );
    assert!(
        !rt.has_active_layout_transitions(),
        "settling SubtreeTransition must snap FLIP baseline without tail Reorder spring"
    );

    // 3. 再次展开父节点 1：展开过渡期同样抑制 FLIP。
    {
        let roots = vec![TreeRow::new(1, 0, true), TreeRow::new(2, 0, false)];
        let mut ts = rt.state().tree_state.borrow_mut();
        assert!(ts.set_expanded(1, true, &roots, |id| {
            if id == 1 {
                vec![TreeRow::new(11, 1, false), TreeRow::new(12, 1, false)]
            } else {
                Vec::new()
            }
        }));
    }
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        rt.state()
            .tree_state
            .borrow()
            .has_active_subtree_transitions()
    );
    assert!(
        !rt.has_active_layout_transitions(),
        "expanding SubtreeTransition must also suppress FLIP"
    );
}

// =========================================================================
// 工单 #2088：InputDropdown / AddressBar 三浮层与下拉控件族原生 Overlay-aware FLIP
// =========================================================================

const AB_OVERLAY_TEST_KEY: u64 = 0x2088_0001;

struct AddressBarOverlayFlipState {
    desc: unbound_widgets::AddressBarDesc,
    ab_state: unbound_widgets::AddressBarState,
}

struct AddressBarOverlayFlipApp {
    initial_desc: unbound_widgets::AddressBarDesc,
    initial_state: unbound_widgets::AddressBarState,
}

impl Application for AddressBarOverlayFlipApp {
    type State = AddressBarOverlayFlipState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        AddressBarOverlayFlipState {
            desc: self.initial_desc.clone(),
            ab_state: self.initial_state.clone(),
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
        view.address_bar(AB_OVERLAY_TEST_KEY, state.desc.clone(), &state.ab_state);
    }
}

#[test]
fn address_bar_breadcrumb_dropdown_flip_segment_epoch_snap_and_close_clear() {
    use unbound_widgets::address_bar::{
        AddressBarDesc, AddressBarState, BreadcrumbDropdownAnchor, BreadcrumbDropdownItem,
        address_bar_breadcrumb_dropdown_overlay_key,
    };

    let bdd_scope = address_bar_breadcrumb_dropdown_overlay_key(AB_OVERLAY_TEST_KEY);
    let initial_desc = AddressBarDesc::new(
        Rect::new(0.0, 0.0, 560.0, 32.0),
        vec![
            "Workspace".to_owned(),
            "Projects".to_owned(),
            "App".to_owned(),
        ],
    )
    .with_breadcrumb_dropdown_items(vec![
        BreadcrumbDropdownItem::new("Alpha", "/Workspace/Projects/Alpha"),
        BreadcrumbDropdownItem::new("Beta", "/Workspace/Projects/Beta"),
        BreadcrumbDropdownItem::new("Gamma", "/Workspace/Projects/Gamma"),
        BreadcrumbDropdownItem::new("Delta", "/Workspace/Projects/Delta"),
    ]);

    let initial_state = AddressBarState::new();

    let mut rt = AppRuntime::new(
        AddressBarOverlayFlipApp {
            initial_desc,
            initial_state,
        },
        Vec2::new(800.0, 480.0),
    );
    rt.set_motion_policy(MotionPolicy::normal());

    // 1. 初始关闭态：零 FLIP 活动。
    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.has_active_layout_transitions());

    // 2. closed -> open 首帧：0ms 静默建基线，绝不与 overlay_motion 叠播。
    rt.state_mut().ab_state.breadcrumb_dropdown_anchor = Some(BreadcrumbDropdownAnchor::Segment(1));
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !rt.has_active_layout_transitions(),
        "breadcrumb dropdown first open must snap baseline at 0ms"
    );

    // 3. 同一段（segment 1）实时过滤移除 Beta/Gamma，Delta 上移：触发 FLIP 与退场 Ghost。
    rt.state_mut().desc.breadcrumb_dropdown_items = vec![
        BreadcrumbDropdownItem::new("Alpha", "/Workspace/Projects/Alpha"),
        BreadcrumbDropdownItem::new("Delta", "/Workspace/Projects/Delta"),
    ];
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        rt.has_active_layout_transitions(),
        "breadcrumb dropdown live filter on same segment must trigger FLIP"
    );
    assert!(
        rt.active_layout_transition_item_count(bdd_scope) > 0
            || rt.active_layout_transition_ghost_count(bdd_scope) > 0,
        "breadcrumb dropdown overlay scope must carry active FLIP items or ghosts"
    );

    // 4. 切换面包屑段（segment 1 -> segment 0）：dataset_epoch 变更执行 0ms 瞬切。
    rt.state_mut().ab_state.breadcrumb_dropdown_anchor = Some(BreadcrumbDropdownAnchor::Segment(0));
    rt.state_mut().desc.breadcrumb_dropdown_items = vec![
        BreadcrumbDropdownItem::new("Docs", "/Workspace/Docs"),
        BreadcrumbDropdownItem::new("Projects", "/Workspace/Projects"),
    ];
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !rt.has_active_layout_transitions(),
        "switching breadcrumb segment must snap at 0ms via dataset_epoch"
    );

    // 5. open -> closed 立即清空作用域，后续重新打开仍为 0ms 静默首帧。
    rt.state_mut().ab_state.breadcrumb_dropdown_anchor = None;
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.has_active_layout_transitions());

    rt.state_mut().ab_state.breadcrumb_dropdown_anchor = Some(BreadcrumbDropdownAnchor::Segment(0));
    rt.state_mut().desc.breadcrumb_dropdown_items = vec![
        BreadcrumbDropdownItem::new("Projects", "/Workspace/Projects"),
        BreadcrumbDropdownItem::new("Docs", "/Workspace/Docs"),
    ];
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !rt.has_active_layout_transitions(),
        "reopening breadcrumb dropdown after close must start from a clean 0ms baseline"
    );
}

#[test]
fn address_bar_history_delete_flip_and_mode_switch_epoch_snap() {
    use unbound_widgets::address_bar::{
        AddressBarDesc, AddressBarState, address_bar_dropdown_overlay_key,
    };

    let dd_scope = address_bar_dropdown_overlay_key(AB_OVERLAY_TEST_KEY);
    let mut initial_desc = AddressBarDesc::new(
        Rect::new(0.0, 0.0, 560.0, 32.0),
        vec!["Workspace".to_owned(), "App".to_owned()],
    )
    .with_history_paths(vec![
        "/Workspace/Alpha".to_owned(),
        "/Workspace/Beta".to_owned(),
        "/Workspace/Gamma".to_owned(),
        "/Workspace/Delta".to_owned(),
    ]);
    initial_desc.completion_suggestions = vec![
        "/Workspace/CompA".to_owned(),
        "/Workspace/CompB".to_owned(),
        "/Workspace/CompC".to_owned(),
    ];

    let mut initial_state = AddressBarState::new();
    initial_state.editing = false;
    initial_state.dropdown_open = false;

    let mut rt = AppRuntime::new(
        AddressBarOverlayFlipApp {
            initial_desc,
            initial_state,
        },
        Vec2::new(800.0, 480.0),
    );
    rt.set_motion_policy(MotionPolicy::normal());

    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.has_active_layout_transitions());

    // 1. 历史下拉首帧展开：0ms 静默建基线。
    rt.state_mut().ab_state.dropdown_open = true;
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !rt.has_active_layout_transitions(),
        "history dropdown first open must snap baseline at 0ms"
    );

    // 2. 历史下拉单条删除（移除 Beta）：Gamma/Delta 上移并触发退场 Ghost。
    rt.state_mut().desc.history_paths = vec![
        "/Workspace/Alpha".to_owned(),
        "/Workspace/Gamma".to_owned(),
        "/Workspace/Delta".to_owned(),
    ];
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        rt.has_active_layout_transitions(),
        "deleting a history item must trigger FLIP on the history dropdown overlay"
    );
    assert!(
        rt.active_layout_transition_item_count(dd_scope) > 0,
        "remaining history rows should animate smoothly upward"
    );
    assert!(
        rt.active_layout_transition_ghost_count(dd_scope) > 0,
        "deleted history row should produce a clip-safe exiting Ghost"
    );

    // 3. History -> Completion 模式切换（dataset_epoch 从 1 切至 2）：0ms 瞬切。
    rt.state_mut().ab_state.editing = true;
    rt.state_mut().ab_state.dropdown_open = true;
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !rt.has_active_layout_transitions(),
        "switching between History and Completion modes must snap at 0ms"
    );

    // 4. Completion 模式下实时过滤（移除 CompA，CompB/CompC 上移）：触发 FLIP。
    rt.state_mut().desc.completion_suggestions =
        vec!["/Workspace/CompB".to_owned(), "/Workspace/CompC".to_owned()];
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        rt.has_active_layout_transitions(),
        "live filtering completions must trigger FLIP"
    );
    assert!(
        rt.active_layout_transition_item_count(dd_scope) > 0
            || rt.active_layout_transition_ghost_count(dd_scope) > 0
    );

    // 5. 关闭下拉后立即清理作用域。
    rt.state_mut().ab_state.dropdown_open = false;
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.has_active_layout_transitions());
}

const COMBO_OVERLAY_KEY: u64 = 0x2088_0101;
const SELECT_OVERLAY_KEY: u64 = 0x2088_0102;
const CASCADER_OVERLAY_KEY: u64 = 0x2088_0103;
const SEARCHBOX_OVERLAY_KEY: u64 = 0x2088_0104;
const AUTOCOMPLETE_OVERLAY_KEY: u64 = 0x2088_0105;

struct DropdownFamilyState {
    combo_items: Vec<unbound_widgets::ComboItem>,
    select_query: String,
    search_items: Vec<unbound_widgets::SearchItem>,
    ac_suggestions: Vec<String>,
}

struct DropdownFamilyApp;

impl Application for DropdownFamilyApp {
    type State = DropdownFamilyState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        DropdownFamilyState {
            combo_items: vec![
                unbound_widgets::ComboItem::new("c1", "Alpha"),
                unbound_widgets::ComboItem::new("c2", "Beta"),
                unbound_widgets::ComboItem::new("c3", "Gamma"),
                unbound_widgets::ComboItem::new("c4", "Delta"),
                unbound_widgets::ComboItem::new("c5", "Epsilon"),
            ],
            select_query: String::new(),
            search_items: vec![
                unbound_widgets::SearchItem::new("s1", "Rust Compiler"),
                unbound_widgets::SearchItem::new("s2", "Cargo Workspace"),
                unbound_widgets::SearchItem::new("s3", "Rust Analyzer"),
                unbound_widgets::SearchItem::new("s4", "Clippy Lint"),
            ],
            ac_suggestions: vec![
                "apple".to_owned(),
                "apricot".to_owned(),
                "banana".to_owned(),
                "blueberry".to_owned(),
            ],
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
        use unbound_widgets::autocomplete::AutoCompleteDesc;
        use unbound_widgets::cascader::{CascaderDesc, CascaderOption};
        use unbound_widgets::combobox::ComboboxDesc;
        use unbound_widgets::search_box::{SearchBoxDesc, SearchBoxMode};
        use unbound_widgets::select::SelectDesc;

        // 贴底布局（y = 216, viewport 高 260），强制触发向上翻转以验证真实几何与视口透传。
        view.add_with_layout(
            COMBO_OVERLAY_KEY,
            RawNodeDesc::container()
                .absolute()
                .bounds(20.0, 216.0, 220.0, 32.0),
            ComboboxDesc::new(Rect::ZERO, state.combo_items.clone()).max_visible(3),
        );

        view.add_with_layout(
            SELECT_OVERLAY_KEY,
            RawNodeDesc::container()
                .absolute()
                .bounds(260.0, 216.0, 220.0, 32.0),
            SelectDesc::new(
                Rect::ZERO,
                vec![
                    "Alpha".to_owned(),
                    "Beta".to_owned(),
                    "Gamma".to_owned(),
                    "Delta".to_owned(),
                ],
            )
            .with_searchable(true)
            .with_search_query(state.select_query.clone()),
        );

        let cascader_opts = vec![
            CascaderOption::branch(
                "us",
                "United States",
                vec![
                    CascaderOption::leaf("ca", "California"),
                    CascaderOption::leaf("ny", "New York"),
                ],
            ),
            CascaderOption::branch("jp", "Japan", vec![CascaderOption::leaf("tyo", "Tokyo")]),
        ];
        view.add_with_layout(
            CASCADER_OVERLAY_KEY,
            RawNodeDesc::container()
                .absolute()
                .bounds(500.0, 216.0, 220.0, 32.0),
            CascaderDesc::new(Rect::ZERO, cascader_opts, Vec::new()).with_searchable(true),
        );

        view.add_with_layout(
            SEARCHBOX_OVERLAY_KEY,
            RawNodeDesc::container()
                .absolute()
                .bounds(20.0, 20.0, 220.0, 32.0),
            SearchBoxDesc::new(Rect::ZERO)
                .with_mode(SearchBoxMode::DropdownSuggest)
                .with_items(state.search_items.clone()),
        );

        view.add_with_layout(
            AUTOCOMPLETE_OVERLAY_KEY,
            RawNodeDesc::container()
                .absolute()
                .bounds(260.0, 20.0, 220.0, 32.0),
            AutoCompleteDesc::new(Rect::ZERO, "", state.ac_suggestions.len())
                .with_suggestions(state.ac_suggestions.clone(), false),
        );
    }
}

#[test]
fn dropdown_widgets_overlay_flip_real_geometry_flip_up_and_scroll() {
    use unbound_widgets::autocomplete::{AutoCompleteState, autocomplete_overlay_key};
    use unbound_widgets::cascader::{CascaderState, cascader_overlay_key};
    use unbound_widgets::combobox::{ComboboxDesc, ComboboxState, combobox_overlay_key};
    use unbound_widgets::search_box::{SearchBoxState, SearchItem, search_box_overlay_key};
    use unbound_widgets::select::{SelectState, select_overlay_key};

    let mut rt = AppRuntime::new(DropdownFamilyApp, Vec2::new(760.0, 260.0));
    rt.set_motion_policy(MotionPolicy::normal());

    // 1. 初始全部关闭：零 FLIP 活动。
    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.has_active_layout_transitions());

    // 2. 同时打开五个下拉浮层（含贴底翻转向上）：首帧 0ms 静默。
    let combo_desc = ComboboxDesc::new(
        Rect::new(20.0, 216.0, 220.0, 32.0),
        rt.state().combo_items.clone(),
    )
    .max_visible(3);
    {
        let mut store = rt.context().state_store_mut();
        let mut cb = ComboboxState::new(&combo_desc);
        cb.open(&combo_desc);
        store.insert_state(COMBO_OVERLAY_KEY, cb);

        let mut sel = SelectState::new();
        sel.open();
        store.insert_state(SELECT_OVERLAY_KEY, sel);

        let cas = CascaderState {
            open: true,
            ..Default::default()
        };
        store.insert_state(CASCADER_OVERLAY_KEY, cas);

        let mut sb = SearchBoxState::new();
        sb.open = true;
        store.insert_state(SEARCHBOX_OVERLAY_KEY, sb);

        let ac = AutoCompleteState {
            open: true,
            ..Default::default()
        };
        store.insert_state(AUTOCOMPLETE_OVERLAY_KEY, ac);
    }
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !rt.has_active_layout_transitions(),
        "all five dropdown overlays must snap baseline at 0ms on first open"
    );

    // 2.5 纯滚动 Combobox 列表（贴底翻转向上 + 非零 scroll_offset_y）：滚动帧必须 0ms 抑制，绝不误触 FLIP。
    {
        let mut store = rt.context().state_store_mut();
        if let Some(cb) = store.get_mut::<ComboboxState>(COMBO_OVERLAY_KEY) {
            cb.set_scroll_offset_y(&combo_desc, 16.0);
        }
    }
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !rt.has_active_layout_transitions(),
        "pure scroll on flipped-up Combobox must suppress FLIP"
    );
    {
        let mut store = rt.context().state_store_mut();
        if let Some(cb) = store.get_mut::<ComboboxState>(COMBO_OVERLAY_KEY) {
            cb.set_scroll_offset_y(&combo_desc, 0.0);
        }
    }
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.has_active_layout_transitions());

    // 3. 五个控件同步执行实时过滤/重排：各自独立 overlay_key 均应准确触发 FLIP。
    {
        let mut store = rt.context().state_store_mut();
        if let Some(cb) = store.get_mut::<ComboboxState>(COMBO_OVERLAY_KEY) {
            cb.set_query(&combo_desc, "d");
        }
        if let Some(cas) = store.get_mut::<CascaderState>(CASCADER_OVERLAY_KEY) {
            cas.set_search_query("Tokyo");
        }
        if let Some(ac) = store.get_mut::<AutoCompleteState>(AUTOCOMPLETE_OVERLAY_KEY) {
            ac.query = "b".to_owned();
        }
    }
    rt.state_mut().select_query = "a".to_owned();
    rt.state_mut().search_items = vec![
        SearchItem::new("s3", "Rust Analyzer"),
        SearchItem::new("s1", "Rust Compiler"),
    ];
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    for (name, scope) in [
        ("Combobox", combobox_overlay_key(COMBO_OVERLAY_KEY)),
        ("Select", select_overlay_key(SELECT_OVERLAY_KEY)),
        ("Cascader", cascader_overlay_key(CASCADER_OVERLAY_KEY)),
        ("SearchBox", search_box_overlay_key(SEARCHBOX_OVERLAY_KEY)),
        (
            "AutoComplete",
            autocomplete_overlay_key(AUTOCOMPLETE_OVERLAY_KEY),
        ),
    ] {
        let active = rt.active_layout_transition_item_count(scope)
            + rt.active_layout_transition_ghost_count(scope);
        assert!(
            active > 0,
            "{name} live filter/reorder must activate native overlay FLIP (scope={scope:#x})"
        );
    }

    // 4. 全部关闭：所有浮层作用域立即清理。
    {
        let mut store = rt.context().state_store_mut();
        if let Some(cb) = store.get_mut::<ComboboxState>(COMBO_OVERLAY_KEY) {
            cb.close();
        }
        if let Some(sel) = store.get_mut::<SelectState>(SELECT_OVERLAY_KEY) {
            sel.close();
        }
        if let Some(cas) = store.get_mut::<CascaderState>(CASCADER_OVERLAY_KEY) {
            cas.open = false;
        }
        if let Some(sb) = store.get_mut::<SearchBoxState>(SEARCHBOX_OVERLAY_KEY) {
            sb.open = false;
        }
        if let Some(ac) = store.get_mut::<AutoCompleteState>(AUTOCOMPLETE_OVERLAY_KEY) {
            ac.open = false;
        }
    }
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !rt.has_active_layout_transitions(),
        "closing all dropdown overlays must immediately clear FLIP scopes"
    );
}

const TIER_B_GRID_KEY: u64 = 0x2089_0001;
const TIER_B_ITEMS_KEY: u64 = 0x2089_0002;
const TIER_B_TABLE_KEY: u64 = 0x2089_0003;
const TIER_B_VGRID_KEY: u64 = 0x2089_0004;
const TIER_B_VMASONRY_KEY: u64 = 0x2089_0005;
const TIER_B_RSB_KEY: u64 = 0x2089_0006;

struct TierBWidgetsState {
    grid_keys: Vec<u64>,
    items_keys: Vec<u64>,
    table_keys: Vec<u64>,
    vgrid_keys: Vec<u64>,
    vmasonry_keys: Vec<u64>,
    rsb_text: String,
    rsb_items: Vec<unbound_widgets::SearchItem>,
}

struct TierBWidgetsApp;

impl Application for TierBWidgetsApp {
    type State = TierBWidgetsState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        TierBWidgetsState {
            grid_keys: vec![1, 2, 3, 4],
            items_keys: vec![10, 20, 30, 40],
            table_keys: vec![100, 200, 300, 400],
            vgrid_keys: vec![1001, 1002, 1003, 1004],
            vmasonry_keys: vec![2001, 2002, 2003, 2004, 2005, 2006],
            rsb_text: "Hello @".to_owned(),
            rsb_items: vec![
                unbound_widgets::SearchItem::new("m1", "Alice"),
                unbound_widgets::SearchItem::new("m2", "Bob"),
                unbound_widgets::SearchItem::new("m3", "Charlie"),
                unbound_widgets::SearchItem::new("m4", "Diana"),
            ],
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
        use unbound_widgets::grid_view::GridViewDesc;
        use unbound_widgets::items_view::ItemsViewDesc;
        use unbound_widgets::rich_suggest_box::RichSuggestBoxDesc;
        use unbound_widgets::table::{ColumnSpec, TableDesc};
        use unbound_widgets::virtual_grid::VirtualGridDesc;
        use unbound_widgets::virtual_masonry::VirtualMasonryDesc;

        let gv_rows = state.grid_keys.len().max(1).div_ceil(2);
        view.add_with_layout(
            TIER_B_GRID_KEY,
            RawNodeDesc::container()
                .absolute()
                .bounds(10.0, 10.0, 200.0, 120.0),
            GridViewDesc::new(Rect::ZERO, 2, gv_rows).with_item_keys(state.grid_keys.clone()),
        );

        view.add_with_layout(
            TIER_B_ITEMS_KEY,
            RawNodeDesc::container()
                .absolute()
                .bounds(220.0, 10.0, 200.0, 120.0),
            ItemsViewDesc::new(Rect::ZERO, state.items_keys.len().max(1))
                .with_item_keys(state.items_keys.clone()),
        );

        view.add_with_layout(
            TIER_B_TABLE_KEY,
            RawNodeDesc::container()
                .absolute()
                .bounds(430.0, 10.0, 240.0, 180.0),
            TableDesc::new(Rect::ZERO, vec![ColumnSpec::new("Name", 200.0)])
                .with_row_keys(state.table_keys.clone()),
        );

        view.add_with_layout(
            TIER_B_VGRID_KEY,
            RawNodeDesc::container()
                .absolute()
                .bounds(10.0, 200.0, 320.0, 180.0),
            VirtualGridDesc::new(Rect::ZERO, state.vgrid_keys.len())
                .with_row_height(60.0)
                .with_item_keys(state.vgrid_keys.clone()),
        );

        view.add_with_layout(
            TIER_B_VMASONRY_KEY,
            RawNodeDesc::container()
                .absolute()
                .bounds(340.0, 200.0, 320.0, 180.0),
            VirtualMasonryDesc::new(Rect::ZERO, 2)
                .item_count(state.vmasonry_keys.len())
                .with_item_keys(state.vmasonry_keys.clone()),
        );

        view.add_with_layout(
            TIER_B_RSB_KEY,
            RawNodeDesc::container()
                .absolute()
                .bounds(680.0, 10.0, 220.0, 36.0),
            RichSuggestBoxDesc::new(Rect::ZERO, "Type @...")
                .with_text(state.rsb_text.clone())
                .with_items(state.rsb_items.clone()),
        );
    }
}

#[test]
fn tier_b_six_widgets_runtime_flip_ghost_and_reduced_motion() {
    use unbound_widgets::rich_suggest_box::rich_suggest_box_overlay_key;
    use unbound_widgets::search_box::SearchBoxState;

    let mut rt = AppRuntime::new(TierBWidgetsApp, Vec2::new(960.0, 440.0));
    rt.set_motion_policy(MotionPolicy::normal());

    // 1. 打开 RichSuggestBox 下拉并渲染首帧：6 个控件首帧均 0ms 静默建基线。
    {
        let mut store = rt.context().state_store_mut();
        let mut rsb = SearchBoxState::new();
        rsb.open = true;
        store.insert_state(TIER_B_RSB_KEY, rsb);
    }
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !rt.has_active_layout_transitions(),
        "first frame of all 6 Tier B widgets must establish a 0ms silent baseline"
    );

    // 2. 6 个控件同步执行过滤/重排/删除：均触发真实运行时 FLIP 与退场 Ghost。
    {
        let st = rt.state_mut();
        st.grid_keys = vec![4, 2, 1];
        st.items_keys = vec![40, 20, 10];
        st.table_keys = vec![400, 200, 100];
        st.vgrid_keys = vec![1004, 1002, 1001];
        st.vmasonry_keys = vec![2006, 2004, 2002, 2001];
        st.rsb_text = "Hello @a".to_owned();
    }
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(rt.has_active_layout_transitions());

    let rsb_scope = rich_suggest_box_overlay_key(TIER_B_RSB_KEY);
    for (name, scope) in [
        ("GridView", TIER_B_GRID_KEY),
        ("ItemsView", TIER_B_ITEMS_KEY),
        ("Table", TIER_B_TABLE_KEY),
        ("VirtualGrid", TIER_B_VGRID_KEY),
        ("VirtualMasonry", TIER_B_VMASONRY_KEY),
        ("RichSuggestBox", rsb_scope),
    ] {
        let items = rt.active_layout_transition_item_count(scope);
        let ghosts = rt.active_layout_transition_ghost_count(scope);
        assert!(
            items > 0,
            "{name} must produce active FLIP item transforms after reorder/filter (scope={scope:#x})"
        );
        assert!(
            ghosts > 0,
            "{name} must produce exiting Ghost after removing items (scope={scope:#x})"
        );
    }

    // 3. 关闭 RichSuggestBox 浮层立即清空其作用域。
    {
        let mut store = rt.context().state_store_mut();
        if let Some(rsb) = store.get_mut::<SearchBoxState>(TIER_B_RSB_KEY) {
            rsb.open = false;
        }
    }
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(rt.active_layout_transition_item_count(rsb_scope), 0);
    assert_eq!(rt.active_layout_transition_ghost_count(rsb_scope), 0);

    // 4. reduced_motion 下全部 6 个控件 0ms 瞬切。
    rt.set_motion_policy(MotionPolicy::reduced());
    {
        let mut store = rt.context().state_store_mut();
        if let Some(rsb) = store.get_mut::<SearchBoxState>(TIER_B_RSB_KEY) {
            rsb.open = true;
        }
    }
    {
        let st = rt.state_mut();
        st.grid_keys = vec![1, 4, 2];
        st.items_keys = vec![10, 40, 20];
        st.table_keys = vec![100, 400, 200];
        st.vgrid_keys = vec![1001, 1004, 1002];
        st.vmasonry_keys = vec![2001, 2002, 2004, 2006];
        st.rsb_text = "Hello @".to_owned();
    }
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !rt.has_active_layout_transitions(),
        "reduced_motion must snap all 6 Tier B widgets at 0ms"
    );
}

const TASK_HUD_RUNTIME_KEY: u64 = 0x2089_0100;

struct TaskHudFlipState {
    tasks: Vec<unbound_widgets::TaskActivityItem>,
    collapsed: bool,
}

struct TaskHudFlipApp;

impl Application for TaskHudFlipApp {
    type State = TaskHudFlipState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        TaskHudFlipState {
            tasks: Vec::new(),
            collapsed: false,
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
        let desc = unbound_widgets::TaskHudDesc::new(Rect::ZERO, state.tasks.clone())
            .with_collapsed(state.collapsed);
        view.task_hud(TASK_HUD_RUNTIME_KEY, desc);
    }
}

#[test]
fn task_hud_runtime_flip_add_exit_reorder_collapse_close_and_reduced_motion() {
    use unbound_widgets::TaskActivityItem;

    let mut rt = AppRuntime::new(TaskHudFlipApp, Vec2::new(1024.0, 640.0));
    rt.set_motion_policy(MotionPolicy::normal());

    // 1. 初始空队列：零 FLIP。
    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.has_active_layout_transitions());

    // 2. 折叠态挂入多任务：摘要胶囊不建立列表 FLIP 动画。
    rt.state_mut().tasks = vec![
        TaskActivityItem::new(1, "Compile Shaders", 0.4),
        TaskActivityItem::new(2, "Export Archive", 0.2),
        TaskActivityItem::new(3, "Sync Index", 0.8),
    ];
    rt.state_mut().collapsed = true;
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.has_active_layout_transitions());

    // 3. 折叠 -> 展开首帧：0ms 静默建立基线，绝不乱飞。
    rt.state_mut().collapsed = false;
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !rt.has_active_layout_transitions(),
        "TaskHud expand first frame must snap baseline at 0ms"
    );

    // 4. 任务状态排序重排（1, 2, 3 -> 3, 1, 2）：触发真实运行时 FLIP 位移动画。
    rt.state_mut().tasks = vec![
        TaskActivityItem::new(3, "Sync Index", 0.8),
        TaskActivityItem::new(1, "Compile Shaders", 0.5),
        TaskActivityItem::new(2, "Export Archive", 0.3),
    ];
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(rt.has_active_layout_transitions());
    assert!(
        rt.active_layout_transition_item_count(TASK_HUD_RUNTIME_KEY) >= 2,
        "reordering TaskHud items must animate displaced rows"
    );

    // 5. 任务完成退场（移除任务 3）：剩余任务上移 + 退场 Ghost 且 Ghost 严格绑定浮层裁切。
    rt.state_mut().tasks = vec![
        TaskActivityItem::new(1, "Compile Shaders", 0.7),
        TaskActivityItem::new(2, "Export Archive", 0.5),
    ];
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        rt.active_layout_transition_item_count(TASK_HUD_RUNTIME_KEY) > 0,
        "remaining TaskHud rows must FLIP upward when a task exits"
    );
    assert!(
        rt.active_layout_transition_ghost_count(TASK_HUD_RUNTIME_KEY) > 0,
        "dismissed TaskHud task must produce an exiting Ghost"
    );
    assert!(
        rt.scene()
            .primitives
            .iter()
            .any(|p| p.clip_idx != unbound_gpu::data::CLIP_NONE),
        "TaskHud FLIP/Ghost primitives must carry list viewport clip_idx"
    );

    // 6. 折叠或清空队列关闭：立即清场；再次展开首帧仍为 0ms 静默基线。
    rt.state_mut().tasks.clear();
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !rt.has_active_layout_transitions(),
        "closing TaskHud must immediately clear active FLIP and Ghosts"
    );

    rt.state_mut().tasks = vec![
        TaskActivityItem::new(2, "Export Archive", 0.6),
        TaskActivityItem::new(1, "Compile Shaders", 0.9),
    ];
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !rt.has_active_layout_transitions(),
        "reopening TaskHud after close must start from a clean 0ms baseline"
    );

    // 7. reduced_motion 下新增与重排任务强制 0ms 瞬切。
    rt.set_motion_policy(MotionPolicy::reduced());
    rt.state_mut().tasks = vec![
        TaskActivityItem::new(4, "Verify Checksum", 0.1),
        TaskActivityItem::new(1, "Compile Shaders", 1.0),
    ];
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !rt.has_active_layout_transitions(),
        "TaskHud must snap at 0ms under reduced_motion"
    );
}
