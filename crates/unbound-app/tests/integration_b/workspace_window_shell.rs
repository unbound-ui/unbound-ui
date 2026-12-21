//! L2 无头集成测试：通过真实指针坐标流验证 `WorkspaceDelegate` 与 `WorkspaceWindowShell`。
//!
//! 严格经由 `pointer_move -> pointer_down -> pointer_move -> pointer_up`、`wheel` 与 `frame(dt)`
//! 驱动，严禁手工构造 `AppEvent::Drag` 绕过命中测试。
//! 覆盖：
//! 1. 仅实现 2 个必填方法的最小 `WorkspaceDelegate`；
//! 2. 壳层融合热区严格互补（Tab 卡片独占、悬停 `×` 禁用起拖、空白标题拖动带、双击最大化/还原）；
//! 3. 分屏自动退回各窗格内嵌标签栏 + 同窗 `ContentId` 跨组/分屏零重建；
//! 4. 6 级 Z 序遮挡屏蔽（`WindowContentOverlay` 与模态框屏蔽底层分屏/标签拖拽，且不遮挡 L4 控制钮）；
//! 5. 窄分屏标签最小宽度钳制（`100..=240dp`）+ 横向滚轮滚动 + 右侧溢出下拉清单；
//! 6. 沉浸顶栏折叠状态机（`700ms` 停顿 + `500ms` 淡出 + 顶边滑出 + 拖拽/分屏强制展开）；
//! 7. 嵌套工作台自动级联 `top_inset` 与按深度递进主题视觉 Token。

use std::sync::{Arc, Mutex};

use unbound_abi::{Dim, NodeFlags, RawNodeDesc};
use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, EventOutcome, Modifiers, ViewBuilder,
    WindowCommand, WorkspaceContentRenderContext, WorkspaceDelegate, WorkspaceShellConfig,
    WorkspaceTabMeta, WorkspaceWindowShell,
};
use unbound_input::PointerButton;
use unbound_math::Vec2;
use unbound_theme::Token;
use unbound_widgets::{
    ChromeCollapsePhase, TITLE_BAR_MAXIMIZE_ID, WORKSPACE_TAB_MIN_WIDTH, WorkspaceZLayer,
    tab_actions_flyout_item_node,
};
use unbound_workspace::{
    BeforeCloseContext, CloseDecision, ContentId, LayoutNode, NodeId as WorkspaceNodeId, SlotId,
    SplitDirection, TabGroupNode, TabSlot, WindowId, Workspace, WorkspaceLifecycleEvent,
    WorkspacePolicy,
};

/// 仅实现 `tab_meta` 与 `render_content` 两个必填方法的最小 `WorkspaceDelegate`，
/// 用于编译期验证其余所有扩展方法均具备默认实现。
struct MinimalDelegate;

impl WorkspaceDelegate for MinimalDelegate {
    fn tab_meta(&self, content_id: ContentId) -> WorkspaceTabMeta {
        WorkspaceTabMeta::new(format!("Doc {}", content_id.raw()))
    }

    fn render_content(
        &mut self,
        _content_id: ContentId,
        ctx: &WorkspaceContentRenderContext,
        ui: &mut ViewBuilder<'_>,
    ) {
        let mut desc = RawNodeDesc::container()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0))
            .flags(NodeFlags::CLIP);
        desc.min_width = Dim::px(0.0);
        desc.min_height = Dim::px(0.0);
        ui.container(ctx.mount_key ^ 0x1, desc, |_| {});
    }
}

/// 观测到的内容挂载作用域记录：`Arc<Mutex<Vec<(ContentId, 最终键, top_inset, 嵌套深度)>>>`。
type MountObservationLog = Arc<Mutex<Vec<(ContentId, u64, f32, usize)>>>;

/// 生命周期事件记录句柄。
type LifecycleEventLog = Arc<Mutex<Vec<WorkspaceLifecycleEvent>>>;

/// 带关闭拦截、生命周期日志与挂载作用域观测的测试用 `WorkspaceDelegate`。
struct RecordingDelegate {
    next_id: u64,
    cancel_close_for: Option<ContentId>,
    lifecycle_events: LifecycleEventLog,
    observed_mount_keys: MountObservationLog,
}

impl RecordingDelegate {
    fn new(lifecycle_events: LifecycleEventLog, observed_mount_keys: MountObservationLog) -> Self {
        Self {
            next_id: 100,
            cancel_close_for: None,
            lifecycle_events,
            observed_mount_keys,
        }
    }
}

impl WorkspaceDelegate for RecordingDelegate {
    fn tab_meta(&self, content_id: ContentId) -> WorkspaceTabMeta {
        WorkspaceTabMeta::new(format!("Tab {}", content_id.raw()))
    }

    fn render_content(
        &mut self,
        content_id: ContentId,
        ctx: &WorkspaceContentRenderContext,
        ui: &mut ViewBuilder<'_>,
    ) {
        // 记录本帧在作用域内解析出的最终节点键、top_inset 与嵌套深度，验证同窗零重建。
        let effective_leaf_key = ui.scoped_key(0xBEEF_u64);
        self.observed_mount_keys.lock().expect("lock").push((
            content_id,
            effective_leaf_key,
            ctx.top_inset,
            ctx.nesting_depth,
        ));
        let mut desc = RawNodeDesc::container()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0))
            .flags(NodeFlags::CLIP);
        desc.min_width = Dim::px(0.0);
        desc.min_height = Dim::px(0.0);
        ui.container(0xBEEF_u64, desc, |_| {});
    }

    fn create_default_content(&mut self) -> Option<ContentId> {
        self.next_id += 1;
        Some(ContentId::new(self.next_id))
    }

    fn before_close(&mut self, ctx: &BeforeCloseContext) -> CloseDecision {
        if let Some(blocked) = self.cancel_close_for {
            if ctx.content_ids.contains(&blocked) {
                return CloseDecision::Cancel;
            }
        }
        CloseDecision::Allow
    }

    fn on_lifecycle_event(&mut self, event: &WorkspaceLifecycleEvent) {
        self.lifecycle_events
            .lock()
            .expect("lock")
            .push(event.clone());
    }
}

/// 使用 `RefCell` 包装可变外壳与代理的真实无头运行宿主，完整走通 `AppRuntime::frame` 管线。
struct RefCellShellApp {
    shell: std::cell::RefCell<WorkspaceWindowShell>,
    delegate: std::cell::RefCell<RecordingDelegate>,
    last_esc_step: std::cell::Cell<Option<unbound_workspace::EscCancelStep>>,
}

impl RefCellShellApp {
    fn new(
        workspace: Workspace,
        config: WorkspaceShellConfig,
    ) -> (Self, LifecycleEventLog, MountObservationLog) {
        let lifecycle_events = Arc::new(Mutex::new(Vec::new()));
        let observed_mount_keys = Arc::new(Mutex::new(Vec::new()));
        let app = Self {
            shell: std::cell::RefCell::new(WorkspaceWindowShell::new(workspace, config)),
            delegate: std::cell::RefCell::new(RecordingDelegate::new(
                Arc::clone(&lifecycle_events),
                Arc::clone(&observed_mount_keys),
            )),
            last_esc_step: std::cell::Cell::new(None),
        };
        (app, lifecycle_events, observed_mount_keys)
    }
}

impl Application for RefCellShellApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        let mut shell = self.shell.borrow_mut();
        let mut delegate = self.delegate.borrow_mut();
        let out = shell.handle_event(&event, ctx, &mut *delegate);
        if out.esc_step.is_some() {
            self.last_esc_step.set(out.esc_step);
        }
        out.into_event_outcome()
    }

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let mut shell = self.shell.borrow_mut();
        let mut delegate = self.delegate.borrow_mut();
        shell.render(ui, &mut *delegate);
    }
}

#[test]
fn minimal_delegate_requires_only_two_methods() {
    let mut delegate = MinimalDelegate;
    let meta = delegate.tab_meta(ContentId::new(7));
    assert_eq!(meta.title, "Doc 7");
    assert!(!delegate.is_singleton(ContentId::new(7)));
    assert!(delegate.can_clone(ContentId::new(7)));
    assert!(delegate.clone_content(ContentId::new(7)).is_none());
    assert!(delegate.snapshot_state(ContentId::new(7)).is_none());
    assert_eq!(delegate.window_title(Some(ContentId::new(7))), "Doc 7");
}

#[test]
fn real_pointer_flow_verifies_fused_shell_hotzone_complementarity() {
    let mut ws = Workspace::new(
        WindowId::new(1),
        true,
        ContentId::new(1),
        WorkspacePolicy::default(),
    );
    let root_group = ws.root().first_group_id().expect("root group");
    let slot2 = ws
        .add_tab(root_group, ContentId::new(2), false)
        .expect("add tab 2");
    let slot1 = ws.root().find_group(root_group).expect("group").slots[0].id;
    ws.activate_tab(root_group, slot1).expect("activate slot 1");

    let (app, lifecycle_events, _) = RefCellShellApp::new(ws, WorkspaceShellConfig::default());
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
    rt.frame(0.0);

    let fused_layout = rt
        .app()
        .shell
        .borrow()
        .last_fused_layout()
        .expect("fused layout")
        .clone();
    assert!(rt.app().shell.borrow().is_shell_fused());

    // 1. 悬停并拖动第 1 张标签的 `×` 关闭钮：严格禁止 Tab 起拖，且不得触发窗口拖动。
    let close_rect = fused_layout.tab_strip.close_rects[0].expect("close rect");
    let close_center = close_rect.center();
    rt.pointer_move(close_center);
    assert_eq!(
        rt.app().shell.borrow().hovered_close_slot(),
        Some((root_group, slot1))
    );
    rt.pointer_down(close_center, PointerButton::Left);
    rt.pointer_move(Vec2::new(close_center.x + 30.0, close_center.y));
    assert!(
        rt.app().shell.borrow().active_tab_drag().is_none(),
        "dragging from close button must never start tab drag"
    );
    assert!(
        rt.drain_window_commands().is_empty(),
        "pressing close button must not bubble to title bar window drag"
    );
    rt.pointer_up(
        Vec2::new(close_center.x + 30.0, close_center.y),
        PointerButton::Left,
    );
    rt.frame(1.0 / 60.0);

    // 2. 在第 2 张 Tab 卡片非关闭钮主体区域起拖：独占自身区域并启动 Tab 拖拽，不得触发窗口拖动。
    let tab2_rect = fused_layout.tab_strip.tab_rects[1];
    let tab2_body = Vec2::new(tab2_rect.origin.x + 24.0, tab2_rect.center().y);
    rt.pointer_move(tab2_body);
    rt.pointer_down(tab2_body, PointerButton::Left);
    rt.pointer_move(Vec2::new(tab2_body.x + 20.0, tab2_body.y));
    assert!(
        rt.app()
            .shell
            .borrow()
            .active_tab_drag()
            .is_some_and(|s| s.dragging && s.slot_id == slot2),
        "dragging tab body past threshold must activate tab drag"
    );
    assert!(
        rt.drain_window_commands().is_empty(),
        "tab card drag must not emit window StartDrag"
    );
    rt.pointer_up(
        Vec2::new(tab2_body.x + 20.0, tab2_body.y),
        PointerButton::Left,
    );
    rt.frame(1.0 / 60.0);

    // 3. 空白标题拖动区（严格位于标签条右侧与控制钮左侧之间）：
    //    单击按压触发窗口拖动，双击触发最大化/还原。
    let drag_center = fused_layout.drag_strip_rect.center();
    assert!(fused_layout.tab_strip.occupied_right_x <= fused_layout.drag_strip_rect.origin.x + 0.5);
    assert!(
        fused_layout.drag_strip_rect.max().x <= fused_layout.caption_buttons_rect.origin.x + 0.5
    );

    rt.pointer_move(drag_center);
    rt.pointer_down(drag_center, PointerButton::Left);
    let cmds_single = rt.drain_window_commands();
    assert!(
        cmds_single.contains(&WindowCommand::StartDrag),
        "pressing blank title drag strip must emit StartDrag, got {cmds_single:?}"
    );
    assert!(rt.app().shell.borrow().active_tab_drag().is_none());
    rt.pointer_up(drag_center, PointerButton::Left);

    // 推进 0.6s 清除上一次双击计数窗口，随后执行真实双击空白标题区。
    rt.frame(0.6);
    rt.pointer_move(drag_center);
    rt.pointer_down(drag_center, PointerButton::Left);
    rt.pointer_up(drag_center, PointerButton::Left);
    let _ = rt.drain_window_commands();
    rt.frame(0.05);
    rt.pointer_down(drag_center, PointerButton::Left);
    rt.pointer_up(drag_center, PointerButton::Left);
    let cmds_double = rt.drain_window_commands();
    assert!(
        cmds_double.contains(&WindowCommand::ToggleMaximize),
        "double-clicking blank title drag strip must emit ToggleMaximize, got {cmds_double:?}"
    );

    // 4. 真实点击 `×` 关闭钮：先测试 `before_close` 拦截取消，再放行并触发 `Closed` 生命周期事件。
    rt.app().delegate.borrow_mut().cancel_close_for = Some(ContentId::new(1));
    rt.frame(0.6);
    rt.pointer_move(close_center);
    rt.pointer_down(close_center, PointerButton::Left);
    rt.pointer_up(close_center, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.app()
            .shell
            .borrow()
            .workspace()
            .root()
            .top_level_slot_count(),
        2,
        "before_close Cancel must keep tab alive"
    );

    rt.app().delegate.borrow_mut().cancel_close_for = None;
    rt.frame(0.6);
    rt.pointer_move(close_center);
    rt.pointer_down(close_center, PointerButton::Left);
    rt.pointer_up(close_center, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.app()
            .shell
            .borrow()
            .workspace()
            .root()
            .top_level_slot_count(),
        1
    );
    assert!(
        lifecycle_events
            .lock()
            .expect("lock")
            .iter()
            .any(|e| matches!(e, WorkspaceLifecycleEvent::Closed { .. })),
        "closing tab must deliver WorkspaceLifecycleEvent::Closed"
    );
}

#[test]
fn real_pointer_flow_verifies_6_level_z_blocking_and_content_id_zero_rebuild() {
    let mut ws = Workspace::new(
        WindowId::new(1),
        true,
        ContentId::new(10),
        WorkspacePolicy::default(),
    );
    let group_a = ws.root().first_group_id().expect("group a");
    let slot_a = ws.root().find_group(group_a).expect("g").slots[0].id;
    let (group_b, _, _) = ws
        .split_group(group_a, SplitDirection::Right, ContentId::new(20))
        .expect("split right");

    let (app, _, observed_mounts) = RefCellShellApp::new(ws, WorkspaceShellConfig::default());
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
    rt.frame(0.0);

    // 1. 分屏后自动退回非融合态，且验证 6 级 Z 序严格递增。
    assert!(!rt.app().shell.borrow().is_shell_fused());
    for pair in WorkspaceZLayer::ALL.windows(2) {
        assert!(pair[0].z_base() < pair[1].z_base());
    }

    // 记录分屏前 ContentId(10) 在 group_a 中的实际挂载键。
    let mount_key_before = observed_mounts
        .lock()
        .expect("lock")
        .iter()
        .find(|(cid, _, _, _)| *cid == ContentId::new(10))
        .expect("content 10 mounted")
        .1;

    // 2. 激活 L3 WindowContentOverlay：验证底层分屏分隔条拖动被屏蔽，而 L4 最大化控制钮仍可点击。
    rt.app()
        .shell
        .borrow_mut()
        .set_window_content_overlay_active(true);
    rt.invalidate();
    rt.frame(1.0 / 60.0);

    let split_id = rt.app().shell.borrow().workspace().root().id();
    let split_key = rt.app().shell.borrow().split_node_key(split_id);
    let spacer_key = split_key ^ 0x5350_4C54_5F47u64;
    let spacer_center = rt.widget_rect(spacer_key).expect("spacer").center();

    // 尝试用真实指针坐标流拖动分隔条至 x=700。
    rt.pointer_move(spacer_center);
    rt.pointer_down(spacer_center, PointerButton::Left);
    rt.pointer_move(Vec2::new(700.0, spacer_center.y));
    rt.pointer_up(Vec2::new(700.0, spacer_center.y), PointerButton::Left);
    rt.frame(1.0 / 60.0);

    let weights_after_blocked_drag = match rt.app().shell.borrow().workspace().root() {
        LayoutNode::Split(s) => s.weights.clone(),
        _ => panic!("expected split root"),
    };
    assert!(
        (weights_after_blocked_drag[0] - 0.5).abs() < 1e-4,
        "WindowContentOverlay must block underlying split divider drag"
    );

    // 点击右上角 L4 最大化按钮（TITLE_BAR_MAXIMIZE_ID）：L3 不得遮挡 L4 控制钮。
    let max_btn_rect = rt
        .widget_rect(TITLE_BAR_MAXIMIZE_ID)
        .expect("maximize button rect");
    let _ = rt.drain_window_commands();
    rt.pointer_move(max_btn_rect.center());
    rt.pointer_down(max_btn_rect.center(), PointerButton::Left);
    rt.pointer_up(max_btn_rect.center(), PointerButton::Left);
    let cmds = rt.drain_window_commands();
    assert!(
        cmds.contains(&WindowCommand::ToggleMaximize),
        "L4 TitleBar maximize button must remain clickable above L3 WindowContentOverlay"
    );

    // 按 Esc 沿四级取消链关闭 L3 WindowContentOverlay。
    rt.key(AppKey::Escape, true, Modifiers::default());
    rt.frame(1.0 / 60.0);
    assert!(!rt.app().shell.borrow().is_window_content_overlay_active());

    // 3. 将 ContentId(10) 从 group_a 跨组迁移至 group_b：同窗 `ContentId` 挂载键必须 100% 恒定（零重建）。
    observed_mounts.lock().expect("lock").clear();
    rt.app()
        .shell
        .borrow_mut()
        .workspace_mut()
        .dock_tab_within_window(slot_a, group_b, None)
        .expect("dock tab within window");
    rt.invalidate();
    rt.frame(1.0 / 60.0);

    let mount_key_after = observed_mounts
        .lock()
        .expect("lock")
        .iter()
        .find(|(cid, _, _, _)| *cid == ContentId::new(10))
        .expect("content 10 mounted after move")
        .1;
    assert_eq!(
        mount_key_before, mount_key_after,
        "ContentId mount key must stay identical across group/split moves (zero rebuild)"
    );
}

#[test]
fn real_pointer_flow_verifies_narrow_overflow_menu_and_wheel_scroll() {
    let mut ws = Workspace::new(
        WindowId::new(1),
        true,
        ContentId::new(1),
        WorkspacePolicy::default(),
    );
    let root_group = ws.root().first_group_id().expect("root group");
    let mut slots: Vec<SlotId> = vec![ws.root().find_group(root_group).expect("g").slots[0].id];
    for id in 2..=6 {
        let s = ws
            .add_tab(root_group, ContentId::new(id), false)
            .expect("add tab");
        slots.push(s);
    }
    ws.activate_tab(root_group, slots[0]).expect("activate 0");

    let (app, _, _) = RefCellShellApp::new(ws, WorkspaceShellConfig::default());
    // 窄视口 460px，6 个标签按 100dp 最小宽度钳制必然溢出。
    let mut rt = AppRuntime::new(app, Vec2::new(460.0, 500.0));
    rt.frame(0.0);

    let layout = rt
        .app()
        .shell
        .borrow()
        .last_fused_layout()
        .expect("fused layout")
        .clone();
    assert!((layout.tab_strip.effective_tab_width - WORKSPACE_TAB_MIN_WIDTH).abs() < 1e-4);
    assert!(layout.tab_strip.is_overflowing);
    let list_rect = layout
        .tab_strip
        .tab_list_button_rect
        .expect("left-end tab list button must exist");
    let scroll_right_rect = layout
        .tab_strip
        .scroll_right_button_rect
        .expect("scroll right button must exist in narrow strip");
    assert!(layout.tab_strip.scroll_left_button_rect.is_some());

    // 1. 真实点击 `>` 滚动按钮横向步进滚动标签栏。
    rt.pointer_move(scroll_right_rect.center());
    rt.pointer_down(scroll_right_rect.center(), PointerButton::Left);
    rt.pointer_up(scroll_right_rect.center(), PointerButton::Left);
    rt.frame(1.0 / 60.0);
    let after_btn_scroll = rt.app().shell.borrow().tab_scroll_offset(root_group);
    assert!(
        after_btn_scroll > 0.0,
        "clicking scroll right button must advance horizontal scroll offset"
    );

    // 2. 真实滚轮事件继续横向滚动标签栏。
    let strip_pos = layout.tab_strip.viewport_rect.center();
    rt.wheel(strip_pos, Vec2::new(0.0, -3.0));
    rt.frame(1.0 / 60.0);
    assert!(
        rt.app().shell.borrow().tab_scroll_offset(root_group) >= after_btn_scroll,
        "wheel scroll on overflowing tab strip must advance horizontal scroll offset"
    );

    // 3. 真实点击左端常驻「搜索/选择标签页」下拉按钮弹出紧凑 TabActionsFlyout，再点击第 6 个标签项激活。
    rt.pointer_move(list_rect.center());
    rt.pointer_down(list_rect.center(), PointerButton::Left);
    rt.pointer_up(list_rect.center(), PointerButton::Left);
    rt.frame(1.0 / 60.0);
    assert!(
        rt.app().shell.borrow().is_tab_actions_flyout_open(),
        "clicking tab list button must open compact tab actions flyout"
    );

    let base_key = rt.app().shell.borrow().config().base_key;
    let last_slot = slots[5];
    // 第 0 行为可折叠分组标题 `Open tabs`，6 个打开标签依次位于行索引 1..=6。
    let last_item_key = tab_actions_flyout_item_node(base_key, 6);
    rt.dispatch(unbound_app::AppEvent::Click {
        node: last_item_key,
        pos: Vec2::new(80.0, 200.0),
        count: 1,
    });
    rt.frame(1.0 / 60.0);

    assert_eq!(
        rt.app()
            .shell
            .borrow()
            .workspace()
            .root()
            .find_group(root_group)
            .and_then(|g| g.active_slot),
        Some(last_slot),
        "clicking item in tab list flyout must activate that tab"
    );
    assert!(!rt.app().shell.borrow().is_tab_actions_flyout_open());
}

#[test]
fn real_pointer_flow_verifies_chrome_collapse_and_cascading_nested_top_inset() {
    // 构造深度 0 -> 深度 1 -> 深度 2 的嵌套工作台。
    let inner_d2_group = WorkspaceNodeId::new(202);
    let inner_d1_group = WorkspaceNodeId::new(201);
    let nested_d2 = LayoutNode::TabGroup(TabGroupNode::new(
        inner_d2_group,
        vec![TabSlot::page(SlotId::new(302), ContentId::new(302))],
    ));
    let nested_d1 = LayoutNode::TabGroup(TabGroupNode::new(
        inner_d1_group,
        vec![TabSlot::nested(
            SlotId::new(301),
            nested_d2,
            Some("Level 2".to_owned()),
        )],
    ));

    let mut ws = Workspace::new(
        WindowId::new(1),
        true,
        ContentId::new(1),
        WorkspacePolicy::default(),
    );
    let root_group = ws.root().first_group_id().expect("root group");
    let nested_slot = ws
        .add_nested_tab(root_group, nested_d1, Some("Level 1".to_owned()))
        .expect("add nested tab");
    ws.activate_tab(root_group, nested_slot)
        .expect("activate nested");

    let cfg = WorkspaceShellConfig {
        allow_chrome_collapse: true,
        ..WorkspaceShellConfig::default()
    };
    let (app, _, _) = RefCellShellApp::new(ws, cfg);
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 700.0));
    rt.frame(0.0);

    // 1. 验证嵌套工作台级联 `top_inset` 与按深度递进主题视觉 Token。
    {
        let shell = rt.app().shell.borrow();
        let inset_d0 = shell.rendered_top_inset(root_group).expect("d0 inset");
        let inset_d1 = shell.rendered_top_inset(inner_d1_group).expect("d1 inset");
        let inset_d2 = shell.rendered_top_inset(inner_d2_group).expect("d2 inset");
        assert!(
            inset_d0 > 0.0 && inset_d1 > inset_d0 && inset_d2 > inset_d1,
            "nested top_inset must strictly cascade: d0={inset_d0}, d1={inset_d1}, d2={inset_d2}"
        );

        let m0 = shell.rendered_depth_metrics(root_group).expect("m0");
        let m1 = shell.rendered_depth_metrics(inner_d1_group).expect("m1");
        let m2 = shell.rendered_depth_metrics(inner_d2_group).expect("m2");
        assert_eq!(m0.surface_token, Token::WORKSPACE_SURFACE);
        assert_eq!(m1.surface_token, Token::WORKSPACE_NESTED_BG_1);
        assert_eq!(m2.surface_token, Token::WORKSPACE_NESTED_BG_2);
        assert_eq!(m1.border_token, Token::WORKSPACE_NESTED_BORDER_1);
        assert_eq!(m2.border_token, Token::WORKSPACE_NESTED_BORDER_2);
    }

    // 2. 验证单窗格 `allow_chrome_collapse` 沉浸顶栏状态机：
    //    指针移出顶栏 -> 700ms 停顿 -> 500ms 淡出 -> 折叠；悬停顶边滑出；拖拽/分屏强制展开。
    rt.pointer_move(Vec2::new(400.0, 320.0));
    rt.tick(0.016);
    rt.frame(0.0);
    assert_eq!(
        rt.app().shell.borrow().chrome_collapse_state().phase(),
        ChromeCollapsePhase::Holding
    );
    rt.tick(0.600);
    rt.frame(0.0);
    assert_eq!(
        rt.app().shell.borrow().chrome_collapse_state().phase(),
        ChromeCollapsePhase::Holding
    );
    rt.tick(0.350);
    rt.frame(0.0);
    assert_eq!(
        rt.app().shell.borrow().chrome_collapse_state().phase(),
        ChromeCollapsePhase::FadingOut
    );
    rt.tick(0.300);
    rt.frame(0.0);
    assert_eq!(
        rt.app().shell.borrow().chrome_collapse_state().phase(),
        ChromeCollapsePhase::Collapsed
    );

    // 悬停顶边（y = 3dp <= 6dp）滑出展开。
    rt.pointer_move(Vec2::new(400.0, 3.0));
    rt.tick(0.200);
    rt.frame(0.0);
    assert_eq!(
        rt.app().shell.borrow().chrome_collapse_state().phase(),
        ChromeCollapsePhase::Expanded
    );

    // 再次折叠后，进入拖拽停靠期必须强制立即展开。
    rt.pointer_move(Vec2::new(400.0, 320.0));
    rt.tick(0.016);
    rt.tick(1.300);
    rt.frame(0.0);
    assert!(
        rt.app()
            .shell
            .borrow()
            .chrome_collapse_state()
            .is_collapsed()
    );

    rt.app().shell.borrow_mut().set_docking_overlay_active(true);
    rt.frame(0.016);
    assert_eq!(
        rt.app().shell.borrow().chrome_collapse_state().phase(),
        ChromeCollapsePhase::Expanded
    );

    // 结束拖拽再次折叠后，分屏必须自动强制展开。
    rt.app()
        .shell
        .borrow_mut()
        .set_docking_overlay_active(false);
    rt.tick(0.016);
    rt.tick(1.300);
    rt.frame(0.0);
    assert!(
        rt.app()
            .shell
            .borrow()
            .chrome_collapse_state()
            .is_collapsed()
    );

    rt.app()
        .shell
        .borrow_mut()
        .workspace_mut()
        .split_group(root_group, SplitDirection::Right, ContentId::new(999))
        .expect("split group");
    rt.invalidate();
    rt.frame(0.016);
    assert_eq!(
        rt.app().shell.borrow().chrome_collapse_state().phase(),
        ChromeCollapsePhase::Expanded
    );
    assert!(!rt.app().shell.borrow().is_shell_fused());
}

#[test]
fn horizontal_add_dropdown_hooks_fallback_and_switcher_pill_toggle() {
    use unbound_app::{TabAddMenuContext, WorkspaceMenuAction};
    use unbound_math::Rect;
    use unbound_widgets::Placement;

    #[derive(Default)]
    struct AddMenuLog {
        add_tab_actions: Vec<(String, TabAddMenuContext)>,
        dropdown_actions: Vec<(String, TabAddMenuContext)>,
    }

    struct AddDropdownDelegate {
        next_id: u64,
        provide_add_menu: bool,
        log: Arc<Mutex<AddMenuLog>>,
    }

    impl WorkspaceDelegate for AddDropdownDelegate {
        fn tab_meta(&self, content_id: ContentId) -> WorkspaceTabMeta {
            WorkspaceTabMeta::new(format!("Tab {}", content_id.raw()))
        }

        fn render_content(
            &mut self,
            _content_id: ContentId,
            ctx: &WorkspaceContentRenderContext,
            ui: &mut ViewBuilder<'_>,
        ) {
            let mut desc = RawNodeDesc::container()
                .width(Dim::percent(100.0))
                .height(Dim::percent(100.0))
                .flags(NodeFlags::CLIP);
            desc.min_width = Dim::px(0.0);
            desc.min_height = Dim::px(0.0);
            ui.container(ctx.mount_key ^ 0x2, desc, |_| {});
        }

        fn create_default_content(&mut self) -> Option<ContentId> {
            self.next_id += 1;
            Some(ContentId::new(self.next_id))
        }

        fn add_tab_menu_items(&self, _ctx: &TabAddMenuContext) -> Vec<WorkspaceMenuAction> {
            if !self.provide_add_menu {
                return Vec::new();
            }
            vec![
                WorkspaceMenuAction::new("new_terminal", "New Terminal"),
                WorkspaceMenuAction::new("new_browser", "New Browser"),
            ]
        }

        fn on_add_tab_menu_action(&mut self, action_id: &str, ctx: &TabAddMenuContext) {
            self.log
                .lock()
                .expect("lock")
                .add_tab_actions
                .push((action_id.to_owned(), *ctx));
        }

        fn add_dropdown_menu_items(&self, _ctx: &TabAddMenuContext) -> Vec<WorkspaceMenuAction> {
            vec![
                WorkspaceMenuAction::new("profile_default", "Default Profile"),
                WorkspaceMenuAction::new("profile_split", "Split Profile")
                    .with_separator_before(true),
            ]
        }

        fn on_add_dropdown_action(&mut self, action_id: &str, ctx: &TabAddMenuContext) {
            self.log
                .lock()
                .expect("lock")
                .dropdown_actions
                .push((action_id.to_owned(), *ctx));
        }
    }

    struct AddMenuApp {
        shell: std::cell::RefCell<WorkspaceWindowShell>,
        delegate: std::cell::RefCell<AddDropdownDelegate>,
    }

    impl Application for AddMenuApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            let mut shell = self.shell.borrow_mut();
            let mut delegate = self.delegate.borrow_mut();
            shell
                .handle_event(&event, ctx, &mut *delegate)
                .into_event_outcome()
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let mut shell = self.shell.borrow_mut();
            let mut delegate = self.delegate.borrow_mut();
            shell.render(ui, &mut *delegate);
        }
    }

    let ws = Workspace::new(
        WindowId::new(1),
        true,
        ContentId::new(1),
        WorkspacePolicy::default(),
    );
    let root_group = ws.root().first_group_id().expect("root group");
    let log = Arc::new(Mutex::new(AddMenuLog::default()));
    let cfg = WorkspaceShellConfig {
        show_add_dropdown: true,
        show_workspace_switcher_pill: false,
        ..WorkspaceShellConfig::default()
    };
    let app = AddMenuApp {
        shell: std::cell::RefCell::new(WorkspaceWindowShell::new(ws, cfg)),
        delegate: std::cell::RefCell::new(AddDropdownDelegate {
            next_id: 10,
            provide_add_menu: false,
            log: Arc::clone(&log),
        }),
    };
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
    rt.frame(0.0);

    // 1. 验证 show_workspace_switcher_pill = false 释放左侧保留区，且 + | v 与 drag_strip 零交集。
    let fused_layout = rt
        .app()
        .shell
        .borrow()
        .last_fused_layout()
        .expect("fused layout")
        .clone();
    let list_btn_x = fused_layout
        .tab_strip
        .tab_list_button_rect
        .expect("left-end tab list button")
        .origin
        .x;
    assert!(
        list_btn_x < 24.0,
        "hiding switcher pill must release left reserve in fused title bar (list_btn_x={list_btn_x})"
    );
    let add_rect = fused_layout
        .tab_strip
        .add_button_rect
        .expect("add button rect");
    let drop_rect = fused_layout
        .tab_strip
        .add_dropdown_button_rect
        .expect("add dropdown rect");
    assert!(
        drop_rect.origin.x >= add_rect.max().x,
        "dropdown button must sit to the right of add button"
    );
    assert!(
        fused_layout.drag_strip_rect.origin.x >= drop_rect.max().x - 0.5,
        "dropdown button must not overlap drag strip"
    );

    // 2. add_tab_menu_items 为空时，点击 `+` 回退调用 create_default_content() 新建标签。
    let add_center = add_rect.center();
    rt.pointer_move(add_center);
    rt.pointer_down(add_center, PointerButton::Left);
    rt.pointer_up(add_center, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    assert!(
        !rt.app().shell.borrow().has_open_context_menu(),
        "empty add_tab_menu_items must fall back to creating a default tab"
    );
    assert_eq!(
        rt.app()
            .shell
            .borrow()
            .workspace()
            .root()
            .find_group(root_group)
            .expect("group")
            .slots
            .len(),
        2
    );

    // 3. 启用 add_tab_menu_items：点击 `+` 弹出 BottomStart 锚定菜单并回调 on_add_tab_menu_action。
    rt.app().delegate.borrow_mut().provide_add_menu = true;
    let fused_layout = rt
        .app()
        .shell
        .borrow()
        .last_fused_layout()
        .expect("fused layout")
        .clone();
    let add_rect = fused_layout
        .tab_strip
        .add_button_rect
        .expect("add button rect");
    let add_center = add_rect.center();
    rt.pointer_move(add_center);
    rt.pointer_down(add_center, PointerButton::Left);
    rt.pointer_up(add_center, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    {
        let shell = rt.app().shell.borrow();
        assert!(shell.has_open_context_menu());
        let cm = shell.context_menu_state();
        assert_eq!(cm.placement, Placement::BottomStart);
        assert_eq!(cm.anchor_rect, Some(add_rect));
        let placed = cm.place(Vec2::new(180.0, 72.0), Rect::new(0.0, 0.0, 1000.0, 600.0));
        assert!(placed.origin.y >= add_rect.max().y - 1.0);
    }
    let menu_key = rt.app().shell.borrow().context_menu_key();
    let mut dummy_ctx = AppContext::new(Vec2::new(1000.0, 600.0));
    {
        let mut shell = rt.app().shell.borrow_mut();
        let mut delegate = rt.app().delegate.borrow_mut();
        let out = shell.handle_event(
            &AppEvent::ContextMenuAction {
                menu: menu_key,
                path: vec![0],
            },
            &mut dummy_ctx,
            &mut *delegate,
        );
        assert!(out.handled);
        assert!(!shell.has_open_context_menu());
    }
    {
        let recorded = log.lock().expect("lock");
        assert_eq!(recorded.add_tab_actions.len(), 1);
        assert_eq!(recorded.add_tab_actions[0].0, "new_terminal");
        assert!(!recorded.add_tab_actions[0].1.is_vertical_tabs);
        assert_eq!(recorded.add_tab_actions[0].1.group_id, root_group);
    }

    // 4. 点击 `+ | v` 下拉钮：弹出 BottomStart 锚定菜单并回调 on_add_dropdown_action。
    rt.frame(1.0 / 60.0);
    let drop_rect = rt
        .app()
        .shell
        .borrow()
        .last_fused_layout()
        .expect("fused layout")
        .tab_strip
        .add_dropdown_button_rect
        .expect("dropdown rect");
    let drop_center = drop_rect.center();
    rt.pointer_move(drop_center);
    rt.pointer_down(drop_center, PointerButton::Left);
    rt.pointer_up(drop_center, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    {
        let shell = rt.app().shell.borrow();
        assert!(shell.has_open_context_menu());
        let cm = shell.context_menu_state();
        assert_eq!(cm.placement, Placement::BottomStart);
        assert_eq!(cm.anchor_rect, Some(drop_rect));
    }
    {
        let mut shell = rt.app().shell.borrow_mut();
        let mut delegate = rt.app().delegate.borrow_mut();
        let out = shell.handle_event(
            &AppEvent::ContextMenuAction {
                menu: menu_key,
                path: vec![2],
            },
            &mut dummy_ctx,
            &mut *delegate,
        );
        assert!(out.handled);
        assert!(!shell.has_open_context_menu());
    }
    {
        let recorded = log.lock().expect("lock");
        assert_eq!(recorded.dropdown_actions.len(), 1);
        assert_eq!(recorded.dropdown_actions[0].0, "profile_split");
        assert!(!recorded.dropdown_actions[0].1.is_vertical_tabs);
    }
}

#[test]
fn fused_and_split_embedded_tabs_render_widget_icon_and_fluent_icon_fallback() {
    use unbound_gpu::PrimType;
    use unbound_icons::FluentIcon;
    use unbound_math::Rect;
    use unbound_widgets::WidgetIcon;

    struct IconShellDelegate;

    impl WorkspaceDelegate for IconShellDelegate {
        fn tab_meta(&self, content_id: ContentId) -> WorkspaceTabMeta {
            match content_id.raw() {
                1 => WorkspaceTabMeta::new("Editor")
                    .with_widget_icon(WidgetIcon::fluent(FluentIcon::Documents)),
                2 | 5 => WorkspaceTabMeta::new("Console").with_icon(FluentIcon::Terminal),
                3 => WorkspaceTabMeta::new("Settings")
                    .with_icon(FluentIcon::Home)
                    .with_widget_icon(WidgetIcon::fluent(FluentIcon::Settings)),
                _ => WorkspaceTabMeta::new("Plain"),
            }
        }

        fn render_content(
            &mut self,
            _content_id: ContentId,
            ctx: &WorkspaceContentRenderContext,
            ui: &mut ViewBuilder<'_>,
        ) {
            let mut desc = RawNodeDesc::container()
                .width(Dim::percent(100.0))
                .height(Dim::percent(100.0))
                .flags(NodeFlags::CLIP);
            desc.min_width = Dim::px(0.0);
            desc.min_height = Dim::px(0.0);
            ui.container(ctx.mount_key ^ 0x4, desc, |_| {});
        }
    }

    struct IconShellApp {
        shell: std::cell::RefCell<WorkspaceWindowShell>,
        delegate: std::cell::RefCell<IconShellDelegate>,
    }

    impl Application for IconShellApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            let mut shell = self.shell.borrow_mut();
            let mut delegate = self.delegate.borrow_mut();
            shell
                .handle_event(&event, ctx, &mut *delegate)
                .into_event_outcome()
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let mut shell = self.shell.borrow_mut();
            let mut delegate = self.delegate.borrow_mut();
            shell.render(ui, &mut *delegate);
        }
    }

    let has_leading_16px_icon = |primitives: &[unbound_gpu::GpuPrimitiveInstance],
                                 tab_rect: Rect| {
        primitives.iter().any(|p| {
            (p.prim_type() == PrimType::Glyph || p.prim_type() == PrimType::Image)
                && p.opacity() > 0.5
                && p.local_pos[0] >= tab_rect.origin.x
                && p.local_pos[0] <= tab_rect.origin.x + 24.0
                && p.local_pos[1] >= tab_rect.origin.y
                && p.local_pos[1] + p.size[1] <= tab_rect.max().y + 1.0
                && (p.size[0] - 16.0).abs() <= 2.5
                && (p.size[1] - 16.0).abs() <= 2.5
        })
    };

    let mut ws = Workspace::new(
        WindowId::new(1),
        true,
        ContentId::new(1),
        WorkspacePolicy::default(),
    );
    let root_group = ws.root().first_group_id().expect("root group");
    let _ = ws
        .add_tab(root_group, ContentId::new(2), false)
        .expect("add tab 2");
    let _ = ws
        .add_tab(root_group, ContentId::new(3), false)
        .expect("add tab 3");
    let _ = ws
        .add_tab(root_group, ContentId::new(4), false)
        .expect("add tab 4");

    let app = IconShellApp {
        shell: std::cell::RefCell::new(WorkspaceWindowShell::new(
            ws,
            WorkspaceShellConfig::default(),
        )),
        delegate: std::cell::RefCell::new(IconShellDelegate),
    };
    let mut rt = AppRuntime::new(app, Vec2::new(1100.0, 640.0));
    rt.frame(0.0);

    // 1. 融合态：前 3 个含图标标签均发射前置 16×16 图标图元，第 4 个无图标标签不发射。
    let fused_layout = rt
        .app()
        .shell
        .borrow()
        .last_fused_layout()
        .expect("fused layout")
        .clone();
    assert!(rt.app().shell.borrow().is_shell_fused());
    let scene_prims = &rt.scene().primitives;
    assert!(
        has_leading_16px_icon(scene_prims, fused_layout.tab_strip.tab_rects[0]),
        "fused tab with meta.widget_icon must render leading 16px icon"
    );
    assert!(
        has_leading_16px_icon(scene_prims, fused_layout.tab_strip.tab_rects[1]),
        "fused tab with meta.icon fallback must render leading 16px icon"
    );
    assert!(
        has_leading_16px_icon(scene_prims, fused_layout.tab_strip.tab_rects[2]),
        "fused tab with both widget_icon and icon must render leading 16px icon"
    );
    assert!(
        !has_leading_16px_icon(scene_prims, fused_layout.tab_strip.tab_rects[3]),
        "plain fused tab without icon must not render a 16px leading icon"
    );

    // 2. 分屏内嵌态：拆分为左右两窗格后，内嵌标签栏同样完整渲染前置图标。
    let (right_group, _, _) = rt
        .app()
        .shell
        .borrow_mut()
        .workspace_mut()
        .split_group(root_group, SplitDirection::Right, ContentId::new(5))
        .expect("split group");
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    assert!(!rt.app().shell.borrow().is_shell_fused());

    let right_strip_key = rt.app().shell.borrow().tab_strip_node_key(right_group);
    let embedded_strip_rect = rt
        .widget_rect(right_strip_key)
        .expect("right split group strip rect");
    let right_embedded_has_icon = rt.scene().primitives.iter().any(|p| {
        (p.prim_type() == PrimType::Glyph || p.prim_type() == PrimType::Image)
            && p.opacity() > 0.5
            && p.local_pos[0] >= embedded_strip_rect.origin.x
            && p.local_pos[0] <= embedded_strip_rect.origin.x + 48.0
            && p.local_pos[1] >= embedded_strip_rect.origin.y
            && p.local_pos[1] + p.size[1] <= embedded_strip_rect.max().y + 1.0
            && (p.size[0] - 16.0).abs() <= 2.5
            && (p.size[1] - 16.0).abs() <= 2.5
    });
    assert!(
        right_embedded_has_icon,
        "split embedded tab strip must also render delegated tab icons"
    );
}

#[test]
fn tab_card_and_close_button_hover_press_states_are_independent_and_close_blocks_drag() {
    use unbound_gpu::PrimType;
    use unbound_math::Rect;
    use unbound_widgets::WorkspaceTabStripLayout;

    let rect_matches = |p: &unbound_gpu::GpuPrimitiveInstance, r: Rect| -> bool {
        (p.local_pos[0] - r.origin.x).abs() <= 1.5
            && (p.local_pos[1] - r.origin.y).abs() <= 1.5
            && (p.size[0] - r.size.x).abs() <= 1.5
            && (p.size[1] - r.size.y).abs() <= 1.5
    };
    let has_card_token = |prims: &[unbound_gpu::GpuPrimitiveInstance], r: Rect, tok: Token| {
        prims.iter().any(|p| {
            p.prim_type() == PrimType::RoundedRect
                && p.fill_token_or_uv == u32::from(tok.raw())
                && p.opacity() > 0.5
                && rect_matches(p, r)
        })
    };
    let has_close_token = |prims: &[unbound_gpu::GpuPrimitiveInstance], r: Rect, tok: Token| {
        prims.iter().any(|p| {
            p.prim_type() == PrimType::RoundedRect
                && p.fill_token_or_uv == u32::from(tok.raw())
                && p.radii() == [4.0; 4]
                && p.opacity() > 0.5
                && rect_matches(p, r)
        })
    };

    let mut ws = Workspace::new(
        WindowId::new(1),
        true,
        ContentId::new(1),
        WorkspacePolicy::default(),
    );
    let root_group = ws.root().first_group_id().expect("root group");
    let slot1 = ws.root().find_group(root_group).expect("group").slots[0].id;
    let slot2 = ws
        .add_tab(root_group, ContentId::new(2), false)
        .expect("add tab 2");
    let _slot3 = ws
        .add_tab(root_group, ContentId::new(3), false)
        .expect("add tab 3");
    ws.activate_tab(root_group, slot1).expect("activate slot 1");

    let (app, _, _) = RefCellShellApp::new(ws, WorkspaceShellConfig::default());
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
    rt.frame(0.0);

    let fused_layout = rt
        .app()
        .shell
        .borrow()
        .last_fused_layout()
        .expect("fused layout")
        .clone();
    let active_card_rect = fused_layout.tab_strip.tab_rects[0];
    let active_close_rect = fused_layout.tab_strip.close_rects[0].expect("active close rect");
    let inactive_card_rect = fused_layout.tab_strip.tab_rects[1];
    let inactive_close_rect = fused_layout.tab_strip.close_rects[1].expect("inactive close rect");
    let third_card_rect = fused_layout.tab_strip.tab_rects[2];

    let inactive_body_pt = Vec2::new(
        inactive_card_rect.origin.x + 28.0,
        inactive_card_rect.center().y,
    );
    let active_body_pt = Vec2::new(
        active_card_rect.origin.x + 28.0,
        active_card_rect.center().y,
    );

    // 1. 静息态：无悬停/按压态残留。
    assert!(!has_card_token(
        &rt.scene().primitives,
        inactive_card_rect,
        Token::NAV_HOVER
    ));
    assert!(!has_close_token(
        &rt.scene().primitives,
        inactive_close_rect,
        Token::HOVER
    ));

    // 2. 悬停非激活标签本体：仅该卡片呈 NAV_HOVER，关闭钮与兄弟卡片不串扰。
    rt.pointer_move(inactive_body_pt);
    rt.frame(1.0 / 60.0);
    assert!(has_card_token(
        &rt.scene().primitives,
        inactive_card_rect,
        Token::NAV_HOVER
    ));
    assert!(!has_card_token(
        &rt.scene().primitives,
        third_card_rect,
        Token::NAV_HOVER
    ));
    assert!(!has_close_token(
        &rt.scene().primitives,
        inactive_close_rect,
        Token::HOVER
    ));

    // 3. 按下非激活标签本体：仅该卡片呈 PRESSED，关闭钮不串扰；松手清除按压态。
    rt.pointer_down(inactive_body_pt, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    assert!(has_card_token(
        &rt.scene().primitives,
        inactive_card_rect,
        Token::PRESSED
    ));
    assert!(!has_close_token(
        &rt.scene().primitives,
        inactive_close_rect,
        Token::PRESSED
    ));
    rt.pointer_up(inactive_body_pt, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    assert!(!has_card_token(
        &rt.scene().primitives,
        inactive_card_rect,
        Token::PRESSED
    ));

    // 重新激活 slot1 以便继续验证激活卡片与非激活关闭钮。
    rt.app()
        .shell
        .borrow_mut()
        .workspace_mut()
        .activate_tab(root_group, slot1)
        .expect("reactivate slot 1");
    rt.frame(1.0 / 60.0);

    // 4. 悬停激活标签本体：激活卡片保持 CHROME_SURFACE，关闭钮不误亮。
    rt.pointer_move(active_body_pt);
    rt.frame(1.0 / 60.0);
    assert!(has_card_token(
        &rt.scene().primitives,
        active_card_rect,
        Token::CHROME_SURFACE
    ));
    assert!(!has_close_token(
        &rt.scene().primitives,
        active_close_rect,
        Token::HOVER
    ));

    // 5. 悬停与按下非激活标签关闭按钮：仅关闭钮亮 HOVER/PRESSED，底层卡片不串扰且拖动绝不起拖。
    let close_pt = inactive_close_rect.center();
    rt.pointer_move(close_pt);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.app().shell.borrow().hovered_close_slot(),
        Some((root_group, slot2))
    );
    assert!(has_close_token(
        &rt.scene().primitives,
        inactive_close_rect,
        Token::HOVER
    ));
    assert!(!has_card_token(
        &rt.scene().primitives,
        inactive_card_rect,
        Token::NAV_HOVER
    ));

    rt.pointer_down(close_pt, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    assert!(has_close_token(
        &rt.scene().primitives,
        inactive_close_rect,
        Token::PRESSED
    ));
    assert!(!has_card_token(
        &rt.scene().primitives,
        inactive_card_rect,
        Token::PRESSED
    ));
    rt.pointer_move(Vec2::new(close_pt.x + 24.0, close_pt.y));
    assert!(
        rt.app().shell.borrow().active_tab_drag().is_none(),
        "dragging from close button must never initiate tab drag"
    );
    rt.pointer_up(
        Vec2::new(close_pt.x + 24.0, close_pt.y),
        PointerButton::Left,
    );
    rt.frame(1.0 / 60.0);

    // 6. 单击关闭按钮：正常关闭 slot2。
    rt.pointer_move(close_pt);
    rt.pointer_down(close_pt, PointerButton::Left);
    rt.pointer_up(close_pt, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.app()
            .shell
            .borrow()
            .workspace()
            .root()
            .find_group(root_group)
            .expect("group")
            .slots
            .len(),
        2
    );

    // 7. 分屏内嵌态：同样验证单标签卡片与关闭钮独立悬停/按压态。
    let (_right_group, _, _) = rt
        .app()
        .shell
        .borrow_mut()
        .workspace_mut()
        .split_group(root_group, SplitDirection::Right, ContentId::new(10))
        .expect("split group");
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    assert!(!rt.app().shell.borrow().is_shell_fused());

    let left_strip_key = rt.app().shell.borrow().tab_strip_node_key(root_group);
    let left_strip_rect = rt.widget_rect(left_strip_key).expect("left strip rect");
    let left_items: Vec<_> = {
        let shell = rt.app().shell.borrow();
        let group = shell
            .workspace()
            .root()
            .find_group(root_group)
            .expect("left group");
        group
            .slots
            .iter()
            .map(|slot| {
                let mut item = unbound_widgets::WorkspaceTabVisualItem::new(
                    slot.id.raw(),
                    format!("Tab {}", slot.id.raw()),
                );
                item.active = group.active_slot == Some(slot.id);
                item.closable = true;
                item
            })
            .collect()
    };
    let emb_layout = WorkspaceTabStripLayout::compute(
        left_strip_rect,
        &left_items,
        0.0,
        WorkspaceShellConfig::default().tab_sizing.sanitized(),
        true,
        false,
        false,
        true,
    );
    let emb_inactive_rect = emb_layout.tab_rects[1];
    let emb_inactive_close_rect = emb_layout.close_rects[1].expect("embedded close rect");

    let emb_body_pt = Vec2::new(
        emb_inactive_rect.origin.x + 24.0,
        emb_inactive_rect.center().y,
    );
    rt.pointer_move(emb_body_pt);
    rt.frame(1.0 / 60.0);
    assert!(has_card_token(
        &rt.scene().primitives,
        emb_inactive_rect,
        Token::NAV_HOVER
    ));
    assert!(!has_close_token(
        &rt.scene().primitives,
        emb_inactive_close_rect,
        Token::HOVER
    ));

    let emb_close_pt = emb_inactive_close_rect.center();
    rt.pointer_move(emb_close_pt);
    rt.frame(1.0 / 60.0);
    assert!(has_close_token(
        &rt.scene().primitives,
        emb_inactive_close_rect,
        Token::HOVER
    ));
    assert!(!has_card_token(
        &rt.scene().primitives,
        emb_inactive_rect,
        Token::NAV_HOVER
    ));
}
