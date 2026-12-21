//! L2 无头端到端集成测试：覆盖 Spec #1143 Edge 风格垂直标签栏、慢拖 `400ms` 自动成组、
//! 标签色彩组全生命周期（水平/垂直）、窗口顶层双入口唯一性及三态休眠命名工作区。
//!
//! 全程通过真实 `AppRuntime` + `WorkspaceWindowShell` 与真实指针/滚轮/键盘事件流驱动，
//! 验证视觉布局几何、命中热区、状态机时序与业务页零后台渲染开销。

use std::cell::RefCell;
use std::sync::{Arc, Mutex};

use unbound_abi::{Dim, NodeFlags, RawNodeDesc};
use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, EventOutcome, Modifiers, ViewBuilder,
    WorkspaceContentRenderContext, WorkspaceDelegate, WorkspaceShellConfig, WorkspaceTabMeta,
    WorkspaceWindowShell,
};
use unbound_input::PointerButton;
use unbound_math::Vec2;
use unbound_widgets::{
    VERTICAL_STRIP_COLLAPSED_WIDTH, VERTICAL_STRIP_DIVIDER_HEIGHT, workspace_color_group_add_node,
    workspace_color_group_edit_node, workspace_color_group_preset_rgba,
};
use unbound_workspace::{
    ContentId, OpenSpaceInNewWindowOutcome, SlotId, SplitDirection, TabGroupColor, WindowId,
    Workspace, WorkspaceHibernationState, WorkspaceLifecycleTransition, WorkspacePolicy,
    WorkspaceSpaceIcon, validate_tree,
};

/// 记录每帧触发 `render_content` 的业务内容标识，用于验证三态休眠后台零帧渲染与多窗格全量渲染。
type RenderLog = Arc<Mutex<Vec<ContentId>>>;

/// 带内容渲染观测日志与默认新建页工厂的集成测试代理。
struct EdgeTestDelegate {
    next_content_id: u64,
    rendered_contents: RenderLog,
}

impl EdgeTestDelegate {
    fn new(rendered_contents: RenderLog) -> Self {
        Self {
            next_content_id: 1000,
            rendered_contents,
        }
    }
}

impl WorkspaceDelegate for EdgeTestDelegate {
    fn tab_meta(&self, content_id: ContentId) -> WorkspaceTabMeta {
        WorkspaceTabMeta::new(format!("Page {}", content_id.raw()))
    }

    fn render_content(
        &mut self,
        content_id: ContentId,
        ctx: &WorkspaceContentRenderContext,
        ui: &mut ViewBuilder<'_>,
    ) {
        self.rendered_contents
            .lock()
            .expect("render log lock")
            .push(content_id);
        let mut desc = RawNodeDesc::container()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0))
            .flags(NodeFlags::CLIP);
        desc.min_width = Dim::px(0.0);
        desc.min_height = Dim::px(0.0);
        ui.container(ctx.mount_key ^ 0x55AA, desc, |_| {});
    }

    fn create_default_content(&mut self) -> Option<ContentId> {
        self.next_content_id += 1;
        Some(ContentId::new(self.next_content_id))
    }
}

/// 包装 `WorkspaceWindowShell` 与 `EdgeTestDelegate` 的无头运行应用宿主。
struct EdgeShellApp {
    shell: RefCell<WorkspaceWindowShell>,
    delegate: RefCell<EdgeTestDelegate>,
}

impl EdgeShellApp {
    fn new(workspace: Workspace, config: WorkspaceShellConfig) -> (Self, RenderLog) {
        let rendered = Arc::new(Mutex::new(Vec::new()));
        let app = Self {
            shell: RefCell::new(WorkspaceWindowShell::new(workspace, config)),
            delegate: RefCell::new(EdgeTestDelegate::new(Arc::clone(&rendered))),
        };
        (app, rendered)
    }
}

impl Application for EdgeShellApp {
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

/// 创建含 `tab_count` 张初始标签页的默认工作区与根组标识。
fn make_workspace_with_tabs(
    tab_count: usize,
) -> (Workspace, unbound_workspace::NodeId, Vec<SlotId>) {
    let mut ws = Workspace::new(
        WindowId::new(1),
        true,
        ContentId::new(1),
        WorkspacePolicy::default(),
    );
    let root_group = ws.root().first_group_id().expect("root group");
    let first_slot = ws.root().find_group(root_group).expect("group").slots[0].id;
    let mut slots = vec![first_slot];
    for idx in 2..=tab_count {
        let slot_id = ws
            .add_tab(root_group, ContentId::new(idx as u64), false)
            .expect("add tab");
        slots.push(slot_id);
    }
    ws.activate_tab(root_group, first_slot)
        .expect("activate first slot");
    (ws, root_group, slots)
}

/// 辅助按节点键从当前帧场景命中表中定位矩形中心。
fn hit_center_by_node(rt: &AppRuntime<EdgeShellApp>, target_node: u64) -> Option<Vec2> {
    rt.router()
        .regions()
        .iter()
        .find(|r| r.node == target_node)
        .map(|r| r.bounds.center())
}

#[test]
fn vertical_tab_bar_dual_state_new_tab_pinned_divider_and_wheel_scroll() {
    let (ws, root_group, slots) = make_workspace_with_tabs(3);
    let (app, _) = EdgeShellApp::new(ws, WorkspaceShellConfig::default());
    let mut rt = AppRuntime::new(app, Vec2::new(1200.0, 560.0));

    // 1. 切换至 Edge 风格垂直标签栏并固定 1 张标签页：验证固定区下方 1px 分割线与非溢出紧跟态。
    {
        let mut shell = rt.app().shell.borrow_mut();
        shell.set_vertical_tabs(true);
        shell
            .workspace_mut()
            .set_tab_pinned(root_group, slots[0], true)
            .expect("pin first tab");
    }
    rt.request_full_rebuild();
    rt.frame(0.0);

    let non_overflow_layout = rt
        .app()
        .shell
        .borrow()
        .last_vertical_strip_layout()
        .expect("vertical layout")
        .clone();
    let pinned_div = non_overflow_layout
        .pinned_divider_rect
        .expect("1px divider below pinned tab grid");
    assert!((pinned_div.size.y - VERTICAL_STRIP_DIVIDER_HEIGHT).abs() < 0.01);
    assert!(
        !non_overflow_layout.add_button_sticky,
        "non-overflow vertical strip must place + New Tab directly below the last tab"
    );
    let add_div = non_overflow_layout
        .add_divider_rect
        .expect("1px divider above + New Tab");
    let last_normal_tab = non_overflow_layout.tab_rects[2];
    assert!(
        add_div.origin.y >= last_normal_tab.max().y - 0.5
            && add_div.origin.y < last_normal_tab.max().y + 24.0,
        "following divider must sit immediately below the last tab row"
    );
    assert!(non_overflow_layout.max_scroll_y <= 0.01);

    // 2. 追加 24 张普通标签触发垂直溢出：验证 `+ New Tab` 自动切换为吸底固定态。
    {
        let mut shell = rt.app().shell.borrow_mut();
        for id in 10..34_u64 {
            shell
                .workspace_mut()
                .add_tab(root_group, ContentId::new(id), false)
                .expect("add overflow tab");
        }
    }
    rt.request_full_rebuild();
    rt.frame(1.0 / 60.0);

    let overflow_layout = rt
        .app()
        .shell
        .borrow()
        .last_vertical_strip_layout()
        .expect("overflow vertical layout")
        .clone();
    assert!(
        overflow_layout.add_button_sticky,
        "overflowing vertical strip must stick + New Tab to bottom"
    );
    assert!(overflow_layout.max_scroll_y > 100.0);
    let add_btn = overflow_layout
        .add_button_rect
        .expect("sticky add button rect");
    assert!(
        add_btn.max().y >= overflow_layout.scroll_viewport_rect.max().y,
        "sticky + New Tab must remain anchored below the scroll viewport"
    );

    // 3. 在垂直标签滚动区派发真实滚轮事件：验证垂直滚动偏移与首张普通标签行 Y 坐标联动上移。
    let before_tab_y = overflow_layout.tab_rects[1].origin.y;
    let wheel_pos = overflow_layout.scroll_viewport_rect.center();
    rt.pointer_move(wheel_pos);
    rt.wheel(wheel_pos, Vec2::new(0.0, -2.5));
    rt.frame(1.0 / 60.0);

    let scroll_after = rt.app().shell.borrow().tab_scroll_offset(root_group);
    assert!(
        scroll_after > 0.0,
        "wheel event must advance vertical tab scroll offset"
    );
    let scrolled_layout = rt
        .app()
        .shell
        .borrow()
        .last_vertical_strip_layout()
        .expect("scrolled layout")
        .clone();
    let after_tab_y = scrolled_layout.tab_rects[1].origin.y;
    assert!(
        after_tab_y < before_tab_y - 10.0,
        "vertical tabs must shift up after scroll ({before_tab_y} -> {after_tab_y})"
    );
}

#[test]
fn vertical_unpinned_rail_120ms_open_200ms_close_and_overlay_collapse_lock() {
    let (mut ws, root_group, slots) = make_workspace_with_tabs(3);
    let cg_id = ws
        .create_color_group(
            root_group,
            &[slots[0], slots[1]],
            "Alpha",
            TabGroupColor::Blue,
        )
        .expect("create color group");

    let (app, _) = EdgeShellApp::new(ws, WorkspaceShellConfig::default());
    let mut rt = AppRuntime::new(app, Vec2::new(1200.0, 720.0));

    // 启用垂直标签栏并取消固定：进入 48dp 窄图标条模式。
    {
        let mut shell = rt.app().shell.borrow_mut();
        shell.set_vertical_tabs(true);
        let pinned = shell.toggle_vertical_strip_pinned();
        assert!(!pinned, "vertical strip should now be unpinned");
    }
    rt.request_full_rebuild();
    rt.frame(0.0);

    let rail_layout = rt
        .app()
        .shell
        .borrow()
        .last_vertical_strip_layout()
        .expect("rail layout")
        .clone();
    assert!(
        (rail_layout.bounds.size.x - VERTICAL_STRIP_COLLAPSED_WIDTH).abs() < 0.5,
        "unpinned rail must measure 48dp wide"
    );
    assert!(!rt.app().shell.borrow().vertical_hover_state().flyout_open);

    // 1. 指针移入 48dp 窄条：80ms (<120ms) 不得误展开，累计 140ms (>=120ms) 展开亚克力浮层。
    rt.pointer_move(Vec2::new(20.0, 140.0));
    rt.tick(0.08);
    rt.frame(0.0);
    assert!(
        !rt.app().shell.borrow().vertical_hover_state().flyout_open,
        "80ms hover must stay closed before 120ms open debounce"
    );
    rt.tick(0.06);
    rt.frame(0.0);
    assert!(
        rt.app().shell.borrow().vertical_hover_state().flyout_open,
        "140ms hover must open acrylic flyout"
    );

    // 2. 指针移出窄条但分别打开 TabActions / WorkspaceSpaces / ColorGroupEditor：均锁定不收起。
    rt.pointer_move(Vec2::new(720.0, 320.0));

    // 2a. TabActionsFlyout 锁定。
    rt.app().shell.borrow_mut().toggle_tab_actions_flyout();
    rt.request_full_rebuild();
    rt.tick(0.35);
    rt.frame(0.0);
    assert!(rt.app().shell.borrow().is_vertical_hover_locked());
    assert!(
        rt.app().shell.borrow().vertical_hover_state().flyout_open,
        "TabActionsFlyout must lock vertical hover-expand against collapse"
    );
    rt.app().shell.borrow_mut().close_tab_actions_flyout();

    // 2b. WorkspaceSpacesFlyout 锁定。
    rt.app().shell.borrow_mut().open_workspace_spaces_flyout();
    rt.request_full_rebuild();
    rt.tick(0.35);
    rt.frame(0.0);
    assert!(rt.app().shell.borrow().is_vertical_hover_locked());
    assert!(
        rt.app().shell.borrow().vertical_hover_state().flyout_open,
        "WorkspaceSpacesFlyout must lock vertical hover-expand against collapse"
    );
    rt.app().shell.borrow_mut().close_workspace_spaces_flyout();

    // 2c. ColorGroupEditorPopover 锁定。
    let opened = rt.app().shell.borrow_mut().open_color_group_editor_for(
        root_group,
        cg_id,
        Vec2::new(120.0, 160.0),
    );
    assert!(opened);
    rt.request_full_rebuild();
    rt.tick(0.35);
    rt.frame(0.0);
    assert!(rt.app().shell.borrow().is_vertical_hover_locked());
    assert!(
        rt.app().shell.borrow().vertical_hover_state().flyout_open,
        "ColorGroupEditorPopover must lock vertical hover-expand against collapse"
    );

    // Esc 关闭编辑气泡解除锁定。
    rt.key(AppKey::Escape, true, Modifiers::default());
    rt.key(AppKey::Escape, false, Modifiers::default());
    rt.frame(0.01);
    assert!(!rt.app().shell.borrow().has_open_color_group_editor());
    assert!(!rt.app().shell.borrow().is_vertical_hover_locked());

    // 3. 解除锁定后指针仍在窗外：100ms (<200ms) 仍保持展开，累计 250ms (>=200ms) 平滑收起。
    rt.tick(0.10);
    rt.frame(0.0);
    assert!(
        rt.app().shell.borrow().vertical_hover_state().flyout_open,
        "100ms leave must stay open before 200ms close debounce"
    );
    rt.tick(0.15);
    rt.frame(0.0);
    assert!(
        !rt.app().shell.borrow().vertical_hover_state().flyout_open,
        "250ms leave after unlock must collapse flyout"
    );
}

#[test]
fn horizontal_slow_drag_400ms_auto_group_and_editor_popover_lifecycle() {
    let (ws, root_group, _slots) = make_workspace_with_tabs(3);
    let config = WorkspaceShellConfig {
        show_workspace_switcher_pill: false,
        ..WorkspaceShellConfig::default()
    };
    let (app, _) = EdgeShellApp::new(ws, config);
    let mut rt = AppRuntime::new(app, Vec2::new(1200.0, 700.0));
    rt.frame(0.0);

    let fused = rt
        .app()
        .shell
        .borrow()
        .last_fused_layout()
        .expect("fused layout")
        .clone();
    let tab1_start = Vec2::new(
        fused.tab_strip.tab_rects[0].origin.x + 24.0,
        fused.tab_strip.tab_rects[0].center().y,
    );
    let tab2_center = fused.tab_strip.tab_rects[1].center();

    // 1. 慢拖不足 400ms（仅 200ms）停留在第 2 张标签中心 50% 区并释放：不得误创建色彩组。
    rt.pointer_move(tab1_start);
    rt.pointer_down(tab1_start, PointerButton::Left);
    rt.pointer_move(tab2_center);
    rt.tick(0.20);
    rt.frame(0.0);
    assert!(
        rt.app().shell.borrow().group_merge_preview().is_none(),
        "200ms dwell (<400ms) must not trigger group merge preview"
    );
    rt.pointer_up(tab2_center, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    assert!(
        rt.app()
            .shell
            .borrow()
            .workspace()
            .root()
            .find_group(root_group)
            .expect("group")
            .color_groups
            .is_empty(),
        "dropping before 400ms must not create a color group"
    );

    // 2. 重新拖动首张标签并停留在次张标签中心 50% 区满 450ms (>=400ms)：显示预览环并落点自动成组 + 弹气泡。
    let fused2 = rt
        .app()
        .shell
        .borrow()
        .last_fused_layout()
        .expect("fused layout 2")
        .clone();
    let drag_origin = Vec2::new(
        fused2.tab_strip.tab_rects[0].origin.x + 24.0,
        fused2.tab_strip.tab_rects[0].center().y,
    );
    let target_center = fused2.tab_strip.tab_rects[1].center();
    let (expected_dragged_slot, expected_target_slot) = {
        let shell = rt.app().shell.borrow();
        let g = shell
            .workspace()
            .root()
            .find_group(root_group)
            .expect("group");
        (g.slots[0].id, g.slots[1].id)
    };

    rt.pointer_move(drag_origin);
    rt.pointer_down(drag_origin, PointerButton::Left);
    rt.pointer_move(target_center);
    rt.tick(0.25);
    rt.frame(0.0);
    rt.tick(0.20);
    rt.frame(0.0);
    let preview = rt
        .app()
        .shell
        .borrow()
        .group_merge_preview()
        .expect("450ms dwell in horizontal center 50% zone must activate merge preview");
    assert_eq!(preview.dragged_slot_id, expected_dragged_slot.raw());
    assert_eq!(preview.target_slot_id, expected_target_slot.raw());

    rt.pointer_up(target_center, PointerButton::Left);
    rt.frame(1.0 / 60.0);

    assert!(
        rt.app().shell.borrow().has_open_color_group_editor(),
        "auto-grouping via slow drag must automatically open ColorGroupEditorPopover"
    );
    let cg_id = {
        let shell = rt.app().shell.borrow();
        let group = shell
            .workspace()
            .root()
            .find_group(root_group)
            .expect("group");
        assert_eq!(group.color_groups.len(), 1);
        let cg = &group.color_groups[0];
        assert_eq!(group.color_group_slot_ids(cg.id).len(), 2);
        assert!(
            group
                .color_group_slot_ids(cg.id)
                .contains(&expected_dragged_slot)
        );
        assert!(
            group
                .color_group_slot_ids(cg.id)
                .contains(&expected_target_slot)
        );
        cg.id
    };

    // 3. 在自动弹出的编辑气泡中验证 9 色改色（含深/浅调色板 1:1 对齐）、输入重命名与 Ungroup。
    let green_swatch_key = rt.app().shell.borrow().color_group_editor_swatch_key(2);
    let green_pos = hit_center_by_node(&rt, green_swatch_key).expect("green swatch hit");
    rt.pointer_move(green_pos);
    rt.pointer_down(green_pos, PointerButton::Left);
    rt.pointer_up(green_pos, PointerButton::Left);
    rt.frame(1.0 / 60.0);

    {
        let mut shell = rt.app().shell.borrow_mut();
        let cg_color = shell
            .workspace()
            .root()
            .find_group(root_group)
            .expect("group")
            .find_color_group(cg_id)
            .expect("color group")
            .color;
        assert_eq!(cg_color, TabGroupColor::Green);
        assert_eq!(
            cg_color.rgba(false),
            workspace_color_group_preset_rgba(2, false)
        );
        shell.set_dark_mode(true);
        assert!(shell.is_dark_mode());
        assert_eq!(
            cg_color.rgba(true),
            workspace_color_group_preset_rgba(2, true)
        );
    }

    // 键入新名称并按 Enter 提交关闭气泡。
    rt.text("Focus");
    rt.key(AppKey::Enter, true, Modifiers::default());
    rt.key(AppKey::Enter, false, Modifiers::default());
    rt.frame(1.0 / 60.0);
    assert!(!rt.app().shell.borrow().has_open_color_group_editor());
    {
        let shell = rt.app().shell.borrow();
        let cg = shell
            .workspace()
            .root()
            .find_group(root_group)
            .expect("group")
            .find_color_group(cg_id)
            .expect("color group");
        assert_eq!(cg.title, "Focus");
    }

    // 重新打开气泡并点击 Ungroup：色彩组解散，但所有标签页保留。
    assert!(rt.app().shell.borrow_mut().open_color_group_editor_for(
        root_group,
        cg_id,
        Vec2::new(160.0, 48.0),
    ));
    rt.request_full_rebuild();
    rt.frame(1.0 / 60.0);
    let ungroup_key = rt.app().shell.borrow().color_group_editor_ungroup_key();
    let ungroup_pos = hit_center_by_node(&rt, ungroup_key).expect("ungroup hit");
    rt.pointer_move(ungroup_pos);
    rt.pointer_down(ungroup_pos, PointerButton::Left);
    rt.pointer_up(ungroup_pos, PointerButton::Left);
    rt.frame(1.0 / 60.0);

    let shell = rt.app().shell.borrow();
    let group = shell
        .workspace()
        .root()
        .find_group(root_group)
        .expect("group");
    assert!(group.color_groups.is_empty());
    assert_eq!(group.slots.len(), 3);
}

#[test]
fn vertical_slow_drag_400ms_inline_group_actions_reorder_and_4edge_split_dock() {
    let (ws, root_group, slots) = make_workspace_with_tabs(3);
    let (app, rendered) = EdgeShellApp::new(ws, WorkspaceShellConfig::default());
    let mut rt = AppRuntime::new(app, Vec2::new(1280.0, 720.0));

    rt.app().shell.borrow_mut().set_vertical_tabs(true);
    rt.request_full_rebuild();
    rt.frame(0.0);

    let v_layout = rt
        .app()
        .shell
        .borrow()
        .last_vertical_strip_layout()
        .expect("vertical layout")
        .clone();
    let row0_start = Vec2::new(
        v_layout.tab_rects[0].origin.x + 28.0,
        v_layout.tab_rects[0].center().y,
    );
    let row1_center = v_layout.tab_rects[1].center();

    // 1. 垂直主轴 Y 慢拖满 450ms 成组并自动弹出编辑气泡。
    rt.pointer_move(row0_start);
    rt.pointer_down(row0_start, PointerButton::Left);
    rt.pointer_move(row1_center);
    rt.tick(0.25);
    rt.frame(0.0);
    rt.tick(0.20);
    rt.frame(0.0);
    let preview = rt
        .app()
        .shell
        .borrow()
        .group_merge_preview()
        .expect("vertical 450ms dwell must trigger group merge preview");
    assert_eq!(preview.dragged_slot_id, slots[0].raw());
    assert_eq!(preview.target_slot_id, slots[1].raw());

    rt.pointer_up(row1_center, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    assert!(rt.app().shell.borrow().has_open_color_group_editor());

    // 按 Esc 关闭自动弹出的气泡，准备验证组头右侧内联 `+` / `✎` 按钮。
    rt.key(AppKey::Escape, true, Modifiers::default());
    rt.key(AppKey::Escape, false, Modifiers::default());
    rt.frame(1.0 / 60.0);
    assert!(!rt.app().shell.borrow().has_open_color_group_editor());

    let (group_key, cg_id) = {
        let shell = rt.app().shell.borrow();
        let g = shell
            .workspace()
            .root()
            .find_group(root_group)
            .expect("group");
        assert_eq!(g.color_groups.len(), 1);
        (shell.group_node_key(root_group), g.color_groups[0].id)
    };

    // 2. 点击垂直组头右侧 `+` 快捷按钮：直接向该色彩组追加一张新标签页（成员数 2 -> 3）。
    let add_node = workspace_color_group_add_node(group_key, cg_id.raw());
    let add_pos = hit_center_by_node(&rt, add_node).expect("vertical color group + hit");
    rt.pointer_move(add_pos);
    rt.pointer_down(add_pos, PointerButton::Left);
    rt.pointer_up(add_pos, PointerButton::Left);
    rt.frame(1.0 / 60.0);

    {
        let shell = rt.app().shell.borrow();
        let g = shell
            .workspace()
            .root()
            .find_group(root_group)
            .expect("group");
        assert_eq!(g.color_group_slot_ids(cg_id).len(), 3);
    }

    // 3. 点击垂直组头右侧 `✎` 快捷按钮：重新打开内联编辑气泡。
    let edit_node = workspace_color_group_edit_node(group_key, cg_id.raw());
    let edit_pos = hit_center_by_node(&rt, edit_node).expect("vertical color group edit hit");
    rt.pointer_move(edit_pos);
    rt.pointer_down(edit_pos, PointerButton::Left);
    rt.pointer_up(edit_pos, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    assert!(rt.app().shell.borrow().has_open_color_group_editor());

    rt.key(AppKey::Escape, true, Modifiers::default());
    rt.key(AppKey::Escape, false, Modifiers::default());
    rt.frame(1.0 / 60.0);

    // 4. 整组重排至末尾，再通过整组四边实时停靠（`attach_color_group_as_split`）拆成右侧独立分屏。
    {
        let mut shell = rt.app().shell.borrow_mut();
        let ws = shell.workspace_mut();
        let total_slots = ws.root().find_group(root_group).expect("group").slots.len();
        ws.reorder_color_group(root_group, cg_id, total_slots)
            .expect("reorder color group to tail");
        let (cg, moved_slots, _, emptied) = ws
            .detach_color_group_for_transfer(root_group, cg_id)
            .expect("detach color group");
        assert!(
            !emptied,
            "remaining standalone tab keeps source group alive"
        );
        assert_eq!(moved_slots.len(), 3);
        let (new_group_id, _, _) = ws
            .attach_color_group_as_split(cg, moved_slots, root_group, SplitDirection::Right)
            .expect("attach color group as right split");
        assert!(validate_tree(ws.root(), ws.policy()).is_ok());
        let new_group = ws.root().find_group(new_group_id).expect("new split group");
        assert_eq!(new_group.color_groups.len(), 1);
        assert_eq!(new_group.slots.len(), 3);
    }

    // 5. 全量重建并跑一帧：验证左右两个分屏窗格的可见业务页均真实触发 `render_content`。
    rendered.lock().expect("lock").clear();
    rt.request_full_rebuild();
    rt.frame(1.0 / 60.0);
    let rendered_ids = rendered.lock().expect("lock").clone();
    assert!(
        rendered_ids.len() >= 2,
        "both split panes must render their active content pages (got {rendered_ids:?})"
    );
}

#[test]
fn multi_pane_top_chrome_uniqueness_and_three_state_workspace_hibernation() {
    let (mut ws, root_group, _) = make_workspace_with_tabs(2);
    let (right_group, _, _) = ws
        .split_group(root_group, SplitDirection::Right, ContentId::new(20))
        .expect("split right pane");

    let (app, rendered) = EdgeShellApp::new(ws, WorkspaceShellConfig::default());
    let mut rt = AppRuntime::new(app, Vec2::new(1280.0, 760.0));
    rt.frame(0.0);

    // 1. 水平多窗格分屏：验证窗口顶层保留且仅发射 1 个工作区切换药丸，旧左上角 `v` 按钮已彻底移除。
    let _ = right_group;
    let pill_key = rt.app().shell.borrow().workspace_switcher_pill_key();
    let horiz_pill_count = rt
        .router()
        .regions()
        .iter()
        .filter(|r| r.node == pill_key)
        .count();
    assert_eq!(
        horiz_pill_count, 1,
        "multi-pane horizontal window must emit exactly one window-level WorkspaceSwitcherPill"
    );

    // 切换至垂直标签栏多窗格分屏。
    rt.app().shell.borrow_mut().set_vertical_tabs(true);
    rt.request_full_rebuild();
    rt.frame(1.0 / 60.0);

    // 2. 验证窗口顶层工作区切换药丸通过真实 `AppRuntime` 指针命中开关 `WorkspaceSpacesFlyout`（每窗唯一）。
    let vert_pill_count = rt
        .router()
        .regions()
        .iter()
        .filter(|r| r.node == pill_key)
        .count();
    assert_eq!(
        vert_pill_count, 1,
        "multi-pane vertical window must emit exactly one window-level WorkspaceSwitcherPill"
    );
    let pill_pos = hit_center_by_node(&rt, pill_key).expect("workspace switcher pill hit");
    rt.pointer_move(pill_pos);
    rt.pointer_down(pill_pos, PointerButton::Left);
    rt.pointer_up(pill_pos, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    assert!(
        rt.app().shell.borrow().is_workspace_spaces_flyout_open(),
        "clicking real WorkspaceSwitcherPill must open WorkspaceSpacesFlyout"
    );
    rt.app().shell.borrow_mut().close_workspace_spaces_flyout();
    rt.frame(1.0 / 60.0);

    // 3. 三态休眠命名工作区：Active -> WarmSuspended (LRU=3) -> ColdSnapshot 淘汰 + 零后台帧渲染。
    let (default_id, ws2_id, ws3_id, ws4_id, ws5_id) = {
        let mut shell = rt.app().shell.borrow_mut();
        let default_id = shell.space_manager().default_space_id();
        let policy = WorkspacePolicy::default();
        let ws2 = shell
            .space_manager_mut()
            .create_space_with_default_tab(
                "Design",
                WorkspaceSpaceIcon::Layers,
                TabGroupColor::Teal,
                ContentId::new(200),
                &policy,
            )
            .expect("create ws2");
        let ws3 = shell
            .space_manager_mut()
            .create_space_with_default_tab(
                "Research",
                WorkspaceSpaceIcon::Globe,
                TabGroupColor::Green,
                ContentId::new(300),
                &policy,
            )
            .expect("create ws3");
        let ws4 = shell
            .space_manager_mut()
            .create_space_with_default_tab(
                "Review",
                WorkspaceSpaceIcon::Code,
                TabGroupColor::Purple,
                ContentId::new(400),
                &policy,
            )
            .expect("create ws4");
        let ws5 = shell
            .space_manager_mut()
            .create_space_with_default_tab(
                "Release",
                WorkspaceSpaceIcon::Sparkles,
                TabGroupColor::Orange,
                ContentId::new(500),
                &policy,
            )
            .expect("create ws5");
        assert_eq!(
            shell.space_hibernation_state(ws2),
            Some(WorkspaceHibernationState::ColdSnapshot)
        );
        (default_id, ws2, ws3, ws4, ws5)
    };

    // 连续切换 Default -> ws2 -> ws3 -> ws4 -> ws5：验证 LRU=3 将 Default 淘汰为 ColdSnapshot。
    {
        let mut shell = rt.app().shell.borrow_mut();
        for target in [ws2_id, ws3_id, ws4_id, ws5_id] {
            let focus = shell.switch_space_in_place(target).expect("switch space");
            assert!(focus.is_none());
        }
        assert_eq!(
            shell.space_hibernation_state(ws5_id),
            Some(WorkspaceHibernationState::Active(WindowId::new(1)))
        );
        assert_eq!(
            shell.space_hibernation_state(ws4_id),
            Some(WorkspaceHibernationState::WarmSuspended)
        );
        assert_eq!(
            shell.space_hibernation_state(ws3_id),
            Some(WorkspaceHibernationState::WarmSuspended)
        );
        assert_eq!(
            shell.space_hibernation_state(ws2_id),
            Some(WorkspaceHibernationState::WarmSuspended)
        );
        assert_eq!(
            shell.space_hibernation_state(default_id),
            Some(WorkspaceHibernationState::ColdSnapshot),
            "oldest warm space beyond LRU=3 must evict to ColdSnapshot"
        );
        let transitions = shell.drain_space_lifecycle_transitions();
        assert!(
            transitions.iter().any(|ev| matches!(
                ev,
                WorkspaceLifecycleTransition::EvictedToColdSnapshot { space_id }
                    if *space_id == default_id
            )),
            "LRU eviction must emit EvictedToColdSnapshot for default space"
        );
    }

    // 验证后台工作区零帧渲染开销：仅当前活跃工作区 ws5 的 ContentId(500) 触发 render_content。
    rendered.lock().expect("lock").clear();
    rt.request_full_rebuild();
    rt.frame(1.0 / 60.0);
    let active_rendered = rendered.lock().expect("lock").clone();
    assert!(active_rendered.contains(&ContentId::new(500)));
    for bg_id in [1_u64, 20, 200, 300, 400] {
        assert!(
            !active_rendered.contains(&ContentId::new(bg_id)),
            "hibernated workspace content {bg_id} must never render in the active frame"
        );
    }

    // 4. 验证热唤醒（WarmResumed）、冷懒激活（ColdHydrated）与全局单活跨窗防双写聚焦。
    {
        let mut shell = rt.app().shell.borrow_mut();
        let _ = shell
            .switch_space_in_place(ws4_id)
            .expect("warm resume ws4");
        let t_warm = shell.drain_space_lifecycle_transitions();
        assert!(t_warm.iter().any(|ev| matches!(
            ev,
            WorkspaceLifecycleTransition::WarmResumed { space_id, .. } if *space_id == ws4_id
        )));

        let _ = shell
            .switch_space_in_place(default_id)
            .expect("cold hydrate default");
        let t_cold = shell.drain_space_lifecycle_transitions();
        assert!(t_cold.iter().any(|ev| matches!(
            ev,
            WorkspaceLifecycleTransition::ColdHydrated { space_id, .. }
                if *space_id == default_id
        )));

        // 尝试在新窗口打开已活跃的 default_id：严格返回 FocusExistingWindow(WindowId(1))。
        let dup = shell
            .open_space_in_new_window(default_id, WindowId::new(2))
            .expect("single-active check");
        assert!(
            matches!(
                dup,
                OpenSpaceInNewWindowOutcome::FocusExistingWindow(win) if win == WindowId::new(1)
            ),
            "opening an already-active workspace in another window must focus existing window"
        );
    }
}

#[test]
fn vertical_expanded_and_48dp_collapsed_add_dropdown_menu_placement_and_ctrl_shift_a() {
    use unbound_app::{TabAddMenuContext, WorkspaceMenuAction};
    use unbound_math::Rect;
    use unbound_widgets::Placement;

    struct VerticalAddDropdownDelegate {
        dropdown_actions: Arc<Mutex<Vec<(String, TabAddMenuContext)>>>,
    }

    impl WorkspaceDelegate for VerticalAddDropdownDelegate {
        fn tab_meta(&self, content_id: ContentId) -> WorkspaceTabMeta {
            WorkspaceTabMeta::new(format!("VTab {}", content_id.raw()))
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
            ui.container(ctx.mount_key ^ 0x3, desc, |_| {});
        }

        fn add_dropdown_menu_items(&self, _ctx: &TabAddMenuContext) -> Vec<WorkspaceMenuAction> {
            vec![
                WorkspaceMenuAction::new("v_profile_a", "Profile A"),
                WorkspaceMenuAction::new("v_profile_b", "Profile B"),
            ]
        }

        fn on_add_dropdown_action(&mut self, action_id: &str, ctx: &TabAddMenuContext) {
            self.dropdown_actions
                .lock()
                .expect("lock")
                .push((action_id.to_owned(), *ctx));
        }
    }

    struct VerticalAddApp {
        shell: std::cell::RefCell<WorkspaceWindowShell>,
        delegate: std::cell::RefCell<VerticalAddDropdownDelegate>,
    }

    impl Application for VerticalAddApp {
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

    let policy = WorkspacePolicy {
        vertical_tabs: true,
        vertical_strip_pinned: true,
        ..WorkspacePolicy::default()
    };
    let ws = Workspace::new(WindowId::new(1), true, ContentId::new(1), policy);
    let log = Arc::new(Mutex::new(Vec::new()));
    let cfg = WorkspaceShellConfig {
        show_add_dropdown: true,
        show_workspace_switcher_pill: false,
        ..WorkspaceShellConfig::default()
    };
    let app = VerticalAddApp {
        shell: std::cell::RefCell::new(WorkspaceWindowShell::new(ws, cfg)),
        delegate: std::cell::RefCell::new(VerticalAddDropdownDelegate {
            dropdown_actions: Arc::clone(&log),
        }),
    };
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
    rt.frame(0.0);

    // 1. 垂直展开态：点击 `+ | v` 弹出 BottomStart 锚定菜单并触发 on_add_dropdown_action。
    let expanded_drop = rt
        .app()
        .shell
        .borrow()
        .last_vertical_strip_layout()
        .expect("vertical layout")
        .add_dropdown_button_rect
        .expect("expanded dropdown rect");
    let expanded_center = expanded_drop.center();
    rt.pointer_move(expanded_center);
    rt.pointer_down(expanded_center, PointerButton::Left);
    rt.pointer_up(expanded_center, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    {
        let shell = rt.app().shell.borrow();
        assert!(shell.has_open_context_menu());
        let cm = shell.context_menu_state();
        assert_eq!(cm.placement, Placement::BottomStart);
        assert_eq!(cm.anchor_rect, Some(expanded_drop));
    }
    let menu_key = rt.app().shell.borrow().context_menu_key();
    let mut dummy_ctx = AppContext::new(Vec2::new(1000.0, 600.0));
    {
        let mut shell = rt.app().shell.borrow_mut();
        let mut delegate = rt.app().delegate.borrow_mut();
        let out = shell.handle_event(
            &AppEvent::ContextMenuAction {
                menu: menu_key,
                path: vec![1],
            },
            &mut dummy_ctx,
            &mut *delegate,
        );
        assert!(out.handled);
        assert!(!shell.has_open_context_menu());
    }
    {
        let recorded = log.lock().expect("lock");
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].0, "v_profile_b");
        assert!(recorded[0].1.is_vertical_tabs);
    }

    // 2. 切至 48dp 折叠态：底部 `+` 下方叠放 `28x28` `v` 按钮，点击弹出 RightStart 菜单并自动防裁切。
    rt.app().shell.borrow_mut().toggle_vertical_strip_pinned();
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    let collapsed_layout = rt
        .app()
        .shell
        .borrow()
        .last_vertical_strip_layout()
        .expect("collapsed layout")
        .clone();
    let collapsed_add = collapsed_layout
        .add_button_rect
        .expect("collapsed add rect");
    let collapsed_drop = collapsed_layout
        .add_dropdown_button_rect
        .expect("collapsed dropdown rect");
    assert!(
        collapsed_drop.origin.y >= collapsed_add.max().y,
        "48dp collapsed dropdown button must stack below + button"
    );
    assert!((collapsed_drop.size.x - 28.0).abs() < 0.5);
    assert!((collapsed_drop.size.y - 28.0).abs() < 0.5);

    let collapsed_center = collapsed_drop.center();
    rt.pointer_move(collapsed_center);
    rt.pointer_down(collapsed_center, PointerButton::Left);
    rt.pointer_up(collapsed_center, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    {
        let shell = rt.app().shell.borrow();
        assert!(shell.has_open_context_menu());
        let cm = shell.context_menu_state();
        assert_eq!(cm.placement, Placement::RightStart);
        assert_eq!(cm.anchor_rect, Some(collapsed_drop));
        let viewport = Rect::new(0.0, 0.0, 1000.0, 600.0);
        let placed = cm.place(Vec2::new(180.0, 120.0), viewport);
        assert!(
            placed.origin.x >= collapsed_drop.max().x - 1.0,
            "RightStart menu must expand to the right of 48dp rail"
        );
        assert!(
            placed.max().y <= viewport.max().y,
            "RightStart menu near bottom edge must stay inside viewport without clipping"
        );
    }

    // 3. Esc 关闭菜单后，Ctrl+Shift+A 仍可正常切换 TabActionsFlyout（无回归）。
    rt.key(AppKey::Escape, true, Modifiers::default());
    rt.key(AppKey::Escape, false, Modifiers::default());
    rt.frame(1.0 / 60.0);
    assert!(!rt.app().shell.borrow().has_open_context_menu());
    let ctrl_shift = Modifiers {
        ctrl: true,
        shift: true,
        ..Modifiers::default()
    };
    rt.key(AppKey::Character('a'), true, ctrl_shift);
    rt.key(AppKey::Character('a'), false, ctrl_shift);
    rt.frame(1.0 / 60.0);
    assert!(
        rt.app().shell.borrow().is_tab_actions_flyout_open(),
        "Ctrl+Shift+A must still open TabActionsFlyout after top-left button removal"
    );
}
