//! `WorkspaceWindowShell` N 路分屏 `SplitterBar` 与 `VerticalTabStrip` 调宽分割条端到端契约测试。

use std::cell::RefCell;

use accesskit::Role;
use unbound_a11y::A11yAction;
use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, EventOutcome, Modifiers, ViewBuilder,
    WorkspaceContentRenderContext, WorkspaceDelegate, WorkspaceShellConfig, WorkspaceTabMeta,
    WorkspaceWindowShell,
};
use unbound_input::{CursorKind, FocusId, PointerButton};
use unbound_math::Vec2;
use unbound_theme::Token;
use unbound_widgets::{
    SPLIT_HANDLE, VERTICAL_STRIP_DEFAULT_WIDTH, VERTICAL_STRIP_MAX_WIDTH, VERTICAL_STRIP_MIN_WIDTH,
    vertical_tab_resize_edge_node,
};
use unbound_workspace::{
    ContentId, LayoutNode, SplitDirection, WindowId as WorkspaceWindowId, Workspace,
    WorkspacePolicy,
};

struct SimpleDelegate;

impl WorkspaceDelegate for SimpleDelegate {
    fn tab_meta(&self, content_id: ContentId) -> WorkspaceTabMeta {
        WorkspaceTabMeta::new(format!("Tab {}", content_id.raw()))
    }

    fn render_content(
        &mut self,
        _content_id: ContentId,
        _ctx: &WorkspaceContentRenderContext,
        _ui: &mut ViewBuilder<'_>,
    ) {
    }
}

struct ShellHarnessApp {
    shell: RefCell<WorkspaceWindowShell>,
    delegate: RefCell<SimpleDelegate>,
}

impl ShellHarnessApp {
    fn new(workspace: Workspace, config: WorkspaceShellConfig) -> Self {
        Self {
            shell: RefCell::new(WorkspaceWindowShell::new(workspace, config)),
            delegate: RefCell::new(SimpleDelegate),
        }
    }
}

impl Application for ShellHarnessApp {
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

fn make_single_group_workspace(policy: WorkspacePolicy) -> (Workspace, unbound_workspace::NodeId) {
    let ws = Workspace::new(WorkspaceWindowId::new(1), true, ContentId::new(1), policy);
    let gid = ws.focused_group_id();
    (ws, gid)
}

#[test]
fn workspace_n_way_split_uses_splitter_bar_with_a11y_snap_and_double_click_reset() {
    let (mut ws, g1) = make_single_group_workspace(WorkspacePolicy::default());
    let (g2, _, _) = ws
        .split_group(g1, SplitDirection::Right, ContentId::new(2))
        .expect("split 2nd");
    let _g3 = ws
        .split_group(g2, SplitDirection::Right, ContentId::new(3))
        .expect("split 3rd");

    let mut rt = AppRuntime::new(
        ShellHarnessApp::new(ws, WorkspaceShellConfig::default()),
        Vec2::new(1000.0, 600.0),
    );
    rt.frame(1.0 / 60.0);

    let split_id = rt.app().shell.borrow().workspace().root().id();
    let gutter0_key = rt
        .app()
        .shell
        .borrow()
        .multi_split_gutter_node_key(split_id, 0);
    let gutter1_key = rt
        .app()
        .shell
        .borrow()
        .multi_split_gutter_node_key(split_id, 1);

    // 1. 验证热区宽度为 SPLIT_HANDLE(8px)、光标为 ResizeEastWest、发射 Role::Splitter（含数值范围与 Increment/Decrement）。
    let gutter0_rect = rt.widget_rect(gutter0_key).expect("gutter 0 rect");
    assert!(
        (gutter0_rect.width() - SPLIT_HANDLE).abs() < 1e-3,
        "N-way split gutter width must equal SPLIT_HANDLE (8.0), got {}",
        gutter0_rect.width()
    );
    for key in [gutter0_key, gutter1_key] {
        let a11y = rt
            .semantics()
            .get(key)
            .expect("N-way SplitterBar must register Role::Splitter A11yNode");
        assert_eq!(a11y.role, Role::Splitter);
        assert!(a11y.actions.contains(A11yAction::Click));
        assert!(a11y.numeric_value.is_some());
        assert!(a11y.min_numeric_value.is_some());
        assert!(a11y.max_numeric_value.is_some());
        assert!(a11y.actions.contains(A11yAction::Increment));
        assert!(a11y.actions.contains(A11yAction::Decrement));
    }

    let g0_center = gutter0_rect.center();
    rt.pointer_move(g0_center);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.cursor(), CursorKind::ResizeEastWest);
    // 悬停高亮应绘制 2px Token::PRIMARY。
    assert!(
        rt.host_primitives()
            .iter()
            .any(|p| p.fill_token_or_uv == Token::PRIMARY.raw() as u32
                && (p.size[0] - 2.0).abs() < 1e-3),
        "hovered N-way SplitterBar must highlight with 2px Token::PRIMARY"
    );

    let read_weights = |rt: &AppRuntime<ShellHarnessApp>| -> Vec<f64> {
        match rt.app().shell.borrow().workspace().root() {
            LayoutNode::Split(s) => s.weights.clone(),
            other => panic!("expected Split root, got {other:?}"),
        }
    };

    // 2. 拖离等分位再拖回磁吸区（<= 16px）触发磁吸 3px 高亮与相邻两栏等分对齐。
    rt.pointer_down(g0_center, PointerButton::Left);
    rt.pointer_move(Vec2::new(g0_center.x + 80.0, g0_center.y));
    rt.frame(1.0 / 60.0);
    let w_moved = read_weights(&rt);
    assert!(w_moved[0] > w_moved[1] + 0.05);

    // 初始 3 路权重为 [0.5, 0.25, 0.25]，相邻两栏等分位为 0.375（相对起点偏移 -0.125 * usable_extent）。
    // 拖至距离等分位 6px 处（落入 SPLIT_HANDLE * 2.0 = 16px 磁吸阈值）。
    let usable_w = 1000.0 - 2.0 * SPLIT_HANDLE;
    let equal_x = g0_center.x - 0.125 * usable_w;
    rt.pointer_move(Vec2::new(equal_x + 6.0, g0_center.y));
    rt.frame(1.0 / 60.0);
    let w_snapped = read_weights(&rt);
    assert!(
        (w_snapped[0] - w_snapped[1]).abs() < 1e-4,
        "dragging within magnetic snap threshold must equalize adjacent panes: {w_snapped:?}"
    );
    assert!(
        rt.host_primitives()
            .iter()
            .any(|p| p.fill_token_or_uv == Token::PRIMARY.raw() as u32
                && (p.size[0] - 3.0).abs() < 1e-3),
        "snapped N-way SplitterBar must render 3px Token::PRIMARY"
    );

    // 拖离并松手，保持非等分状态以测试双击等分复位。
    let far_pos = Vec2::new(g0_center.x + 90.0, g0_center.y);
    rt.pointer_move(far_pos);
    rt.pointer_up(far_pos, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    let w_unequal = read_weights(&rt);
    assert!(w_unequal[0] > w_unequal[1] + 0.05);
    let col2_before_reset = w_unequal[2];

    // 3. 双击第 1 根分隔条：相邻前两栏精确等分复位，第 3 栏权重纹丝不动。
    let gutter0_after = rt.widget_rect(gutter0_key).expect("gutter 0 rect").center();
    rt.pointer_move(gutter0_after);
    rt.pointer_down(gutter0_after, PointerButton::Left);
    rt.pointer_up(gutter0_after, PointerButton::Left);
    rt.pointer_down(gutter0_after, PointerButton::Left);
    rt.pointer_up(gutter0_after, PointerButton::Left);
    rt.frame(1.0 / 60.0);

    let w_reset = read_weights(&rt);
    assert!(
        (w_reset[0] - w_reset[1]).abs() < 1e-4,
        "double-click must equalize adjacent panes 0 and 1: {w_reset:?}"
    );
    assert!(
        (w_reset[2] - col2_before_reset).abs() < 1e-4,
        "double-click on gutter 0 must not alter pane 2 weight: {w_reset:?}"
    );
}

#[test]
fn workspace_vertical_n_way_split_emits_north_south_cursor_and_role_splitter() {
    let (mut ws, g1) = make_single_group_workspace(WorkspacePolicy::default());
    let (g2, _, _) = ws
        .split_group(g1, SplitDirection::Down, ContentId::new(2))
        .expect("split 2nd vertical");
    let _g3 = ws
        .split_group(g2, SplitDirection::Down, ContentId::new(3))
        .expect("split 3rd vertical");

    let mut rt = AppRuntime::new(
        ShellHarnessApp::new(ws, WorkspaceShellConfig::default()),
        Vec2::new(900.0, 720.0),
    );
    rt.frame(1.0 / 60.0);

    let split_id = rt.app().shell.borrow().workspace().root().id();
    let gutter0_key = rt
        .app()
        .shell
        .borrow()
        .multi_split_gutter_node_key(split_id, 0);
    let gutter0_rect = rt.widget_rect(gutter0_key).expect("vertical gutter 0 rect");
    assert!((gutter0_rect.height() - SPLIT_HANDLE).abs() < 1e-3);

    let a11y = rt
        .semantics()
        .get(gutter0_key)
        .expect("vertical N-way SplitterBar must register Role::Splitter");
    assert_eq!(a11y.role, Role::Splitter);

    rt.pointer_move(gutter0_rect.center());
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.cursor(), CursorKind::ResizeNorthSouth);
}

#[test]
fn workspace_vertical_tab_strip_splitter_hover_drag_double_click_reset_and_a11y() {
    let policy = WorkspacePolicy {
        vertical_tabs: true,
        vertical_strip_pinned: true,
        ..WorkspacePolicy::default()
    };
    let (ws, g1) = make_single_group_workspace(policy);

    let mut rt = AppRuntime::new(
        ShellHarnessApp::new(ws, WorkspaceShellConfig::default()),
        Vec2::new(1000.0, 640.0),
    );
    rt.frame(1.0 / 60.0);

    let group_key = rt.app().shell.borrow().group_node_key(g1);
    let resize_key = vertical_tab_resize_edge_node(group_key);

    // 1. 验证垂直标签栏右边缘调宽手柄发射 Role::Splitter（范围 160..=360dp）与 ResizeEastWest 光标。
    let a11y = rt
        .semantics()
        .get(resize_key)
        .expect("vertical tab strip resize edge must register Role::Splitter");
    assert_eq!(a11y.role, Role::Splitter);
    assert!(a11y.actions.contains(A11yAction::Click));
    assert_eq!(
        a11y.min_numeric_value,
        Some(f64::from(VERTICAL_STRIP_MIN_WIDTH))
    );
    assert_eq!(
        a11y.max_numeric_value,
        Some(f64::from(VERTICAL_STRIP_MAX_WIDTH))
    );
    assert!(a11y.actions.contains(A11yAction::Increment));
    assert!(a11y.actions.contains(A11yAction::Decrement));

    let initial_w = rt
        .app()
        .shell
        .borrow()
        .workspace()
        .policy()
        .clamped_vertical_strip_width_dp();
    assert!((initial_w - VERTICAL_STRIP_DEFAULT_WIDTH).abs() < 1e-3);

    // 指针移至右边缘 8px 热区中心，应切换为 ResizeEastWest 光标并显露 2px Token::PRIMARY 高亮。
    let edge_pt = Vec2::new(initial_w - SPLIT_HANDLE * 0.5, 220.0);
    rt.pointer_move(edge_pt);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.cursor(), CursorKind::ResizeEastWest);
    assert!(
        rt.host_primitives()
            .iter()
            .any(|p| p.fill_token_or_uv == Token::PRIMARY.raw() as u32
                && (p.size[0] - 2.0).abs() < 1e-3),
        "hovered vertical tab strip resize edge must reveal 2px Token::PRIMARY"
    );

    // 2. 拖拽加宽 +60dp -> 宽度变为 300dp。
    rt.pointer_down(edge_pt, PointerButton::Left);
    let dragged_pt = Vec2::new(edge_pt.x + 60.0, edge_pt.y);
    rt.pointer_move(dragged_pt);
    rt.pointer_up(dragged_pt, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    let widened_w = rt
        .app()
        .shell
        .borrow()
        .workspace()
        .policy()
        .clamped_vertical_strip_width_dp();
    assert!(
        (widened_w - (VERTICAL_STRIP_DEFAULT_WIDTH + 60.0)).abs() < 1.0,
        "expected vertical strip width ~300dp, got {widened_w}"
    );

    // 3. 双击右边缘调宽热区 -> 立即复位回默认宽度 240dp。
    let new_edge_pt = Vec2::new(widened_w - SPLIT_HANDLE * 0.5, 220.0);
    rt.pointer_move(new_edge_pt);
    rt.pointer_down(new_edge_pt, PointerButton::Left);
    rt.pointer_up(new_edge_pt, PointerButton::Left);
    rt.pointer_down(new_edge_pt, PointerButton::Left);
    rt.pointer_up(new_edge_pt, PointerButton::Left);
    rt.frame(1.0 / 60.0);

    let reset_w = rt
        .app()
        .shell
        .borrow()
        .workspace()
        .policy()
        .clamped_vertical_strip_width_dp();
    assert!(
        (reset_w - VERTICAL_STRIP_DEFAULT_WIDTH).abs() < 1e-3,
        "double-click on vertical strip resize edge must reset width to {VERTICAL_STRIP_DEFAULT_WIDTH}, got {reset_w}"
    );
}

#[test]
fn vertical_tab_strip_resize_edge_supports_focus_ring_keyboard_a11y_and_drag_arbitration() {
    let policy = WorkspacePolicy {
        vertical_tabs: true,
        vertical_strip_pinned: true,
        ..WorkspacePolicy::default()
    };
    let (ws, g1) = make_single_group_workspace(policy);
    let mut rt = AppRuntime::new(
        ShellHarnessApp::new(ws, WorkspaceShellConfig::default()),
        Vec2::new(1000.0, 600.0),
    );
    rt.frame(1.0 / 60.0);

    let group_key = rt.app().shell.borrow().group_node_key(g1);
    let resize_key = vertical_tab_resize_edge_node(group_key);

    // 1. 聚焦垂直标签栏右边缘分割条后，验证键盘方向键微调、Shift 粗调与 A11y Increment/Decrement。
    rt.a11y(resize_key, A11yAction::Focus, None);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.focus().focused(), Some(FocusId::new(resize_key)));

    let base_w = rt
        .app()
        .shell
        .borrow()
        .workspace()
        .policy()
        .clamped_vertical_strip_width_dp();
    rt.key(AppKey::Right, true, Modifiers::default());
    rt.frame(1.0 / 60.0);
    let after_right = rt
        .app()
        .shell
        .borrow()
        .workspace()
        .policy()
        .clamped_vertical_strip_width_dp();
    assert!(
        (after_right - (base_w + 8.0)).abs() < 1e-3,
        "ArrowRight should widen vertical strip by 8dp, got {after_right}"
    );

    rt.key(AppKey::Left, true, Modifiers::default());
    rt.frame(1.0 / 60.0);
    let after_left = rt
        .app()
        .shell
        .borrow()
        .workspace()
        .policy()
        .clamped_vertical_strip_width_dp();
    assert!(
        (after_left - base_w).abs() < 1e-3,
        "ArrowLeft should narrow vertical strip back to {base_w}, got {after_left}"
    );

    rt.a11y(resize_key, A11yAction::Increment, None);
    rt.frame(1.0 / 60.0);
    let after_inc = rt
        .app()
        .shell
        .borrow()
        .workspace()
        .policy()
        .clamped_vertical_strip_width_dp();
    assert!(
        (after_inc - (base_w + 8.0)).abs() < 1e-3,
        "A11yAction::Increment should widen vertical strip by 8dp, got {after_inc}"
    );

    rt.a11y(resize_key, A11yAction::Decrement, None);
    rt.frame(1.0 / 60.0);
    let after_dec = rt
        .app()
        .shell
        .borrow()
        .workspace()
        .policy()
        .clamped_vertical_strip_width_dp();
    assert!(
        (after_dec - base_w).abs() < 1e-3,
        "A11yAction::Decrement should restore vertical strip to {base_w}, got {after_dec}"
    );

    // 2. 验证拖拽启动接入 drag_coordinator 仲裁，失焦时回滚宽度并释放仲裁器。
    let edge_pt = Vec2::new(base_w - SPLIT_HANDLE * 0.5, 220.0);
    rt.pointer_move(edge_pt);
    rt.pointer_down(edge_pt, PointerButton::Left);
    assert!(
        rt.app()
            .shell
            .borrow()
            .drag_coordinator()
            .lock()
            .expect("drag coordinator lock")
            .active_drag_kind()
            .is_active(),
        "vertical tab strip resize drag must register with drag_coordinator"
    );
    rt.pointer_move(Vec2::new(edge_pt.x + 40.0, edge_pt.y));
    rt.frame(1.0 / 60.0);
    let dragged_w = rt
        .app()
        .shell
        .borrow()
        .workspace()
        .policy()
        .clamped_vertical_strip_width_dp();
    assert!(dragged_w > base_w + 30.0);

    rt.dispatch(AppEvent::WindowFocused(false));
    rt.frame(1.0 / 60.0);
    let rolled_back_w = rt
        .app()
        .shell
        .borrow()
        .workspace()
        .policy()
        .clamped_vertical_strip_width_dp();
    assert!(
        (rolled_back_w - base_w).abs() < 1e-3,
        "window focus loss must roll back vertical strip width to {base_w}, got {rolled_back_w}"
    );
    assert!(
        !rt.app()
            .shell
            .borrow()
            .drag_coordinator()
            .lock()
            .expect("drag coordinator lock")
            .active_drag_kind()
            .is_active(),
        "window focus loss must release drag_coordinator"
    );
}
