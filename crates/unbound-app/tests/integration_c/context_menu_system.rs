//! 统一上下文菜单体系（ADR-0073）端到端集成契约测试。
//!
//! 覆盖：
//! 1. `MenuComposer` 跨视图共享贡献与首尾/连续分隔符自动收敛；
//! 2. `ContextMenuService` 单会话令牌、原子替换、陈旧令牌拦截、按语义 ID 激活与保活切换；
//! 3. `AppRuntime` 对 `keep_open` 开关行零解散保活（不关闭菜单浮层与级联路径）与普通叶子自动解散；
//! 4. `AppRuntime::dismiss_transient_overlays` 批量轻关闭；
//! 5. `AddressBar` 面包屑分段与 `TreeView` 行/折叠箭头右键命中反解。

use unbound_app::prelude::*;
use unbound_app::{AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome};
use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};
use unbound_widgets::{
    AddressBarHitKind, ContextClose, ContextMenuState, MenuComposer, MenuContribution, MenuDesc,
    MenuItem, MenuSection, address_bar_sub_node, tree_toggle_node,
};

const ANCHOR_KEY: u64 = 0xA001;
const MENU_KEY: u64 = 0xC001;

struct KeepOpenMenuApp {
    service: ContextMenuService,
    include_subfolders: bool,
    run_count: usize,
}

impl KeepOpenMenuApp {
    fn new() -> Self {
        let mut service = ContextMenuService::new();
        let items = vec![
            MenuItem::switch("opt.subfolders", "Include subfolders", false),
            MenuItem::separator(),
            MenuItem::action("Run now").with_id("opt.run"),
        ];
        let _ = service.open(Vec2::new(20.0, 20.0), ANCHOR_KEY, None, items);
        Self {
            service,
            include_subfolders: false,
            run_count: 0,
        }
    }
}

impl Application for KeepOpenMenuApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) {}

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
        view.button(ANCHOR_KEY, ButtonDesc::label("Anchor"));
        let viewport = view.viewport_rect();
        if let Some(desc) = self.service.current_desc(200.0, 320.0, viewport) {
            view.context_menu(MENU_KEY, desc, self.service.state());
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::ContextMenuAction { menu, path } if menu == MENU_KEY => {
                let token = self.service.session_token();
                if let Some(interaction) = self.service.activate_by_path(&path, token) {
                    match interaction {
                        MenuInteraction::Toggled { id, checked, .. }
                            if id.as_str() == "opt.subfolders" =>
                        {
                            self.include_subfolders = checked;
                        }
                        MenuInteraction::Activated { id, .. } if id.as_str() == "opt.run" => {
                            self.run_count += 1;
                        }
                        _ => {}
                    }
                    return EventOutcome::stopping(DirtyFlags::ALL);
                }
            }
            AppEvent::OverlayDismissed { node } if node == MENU_KEY => {
                let _ = self.service.dismiss(ContextMenuDismissReason::ClickOutside);
                return EventOutcome::new(DirtyFlags::ALL);
            }
            _ => {}
        }
        EventOutcome::new(DirtyFlags::NONE)
    }
}

#[test]
fn runtime_keep_open_switch_stays_open_while_regular_leaf_dismisses() {
    let mut rt = AppRuntime::new(KeepOpenMenuApp::new(), Vec2::new(800.0, 600.0));
    rt.frame(0.0);

    assert!(rt.app().service.is_open());
    assert!(!rt.app().include_subfolders);
    assert!(rt.overlays().stack().contains(MENU_KEY));

    let menu_desc = rt
        .app()
        .service
        .current_desc(200.0, 320.0, Rect::new(0.0, 0.0, 800.0, 600.0))
        .expect("menu desc must exist");

    // 1. 点击第 0 项（Switch，keep_open = true）：菜单保持打开，状态翻转。
    let switch_pos = Vec2::new(
        menu_desc.rect.origin.x + 60.0,
        menu_desc.rect.origin.y + MENU_PANEL_PADDING + CONTEXT_MENU_ITEM_HEIGHT * 0.5,
    );
    rt.pointer_move(switch_pos);
    rt.pointer_down(switch_pos, PointerButton::Left);
    rt.pointer_up(switch_pos, PointerButton::Left);
    rt.frame(1.0 / 60.0);

    assert!(
        rt.app().include_subfolders,
        "switch toggle must update app state"
    );
    assert!(
        rt.app().service.is_open(),
        "keep_open switch click must keep menu open"
    );
    assert!(
        rt.overlays().stack().contains(MENU_KEY),
        "overlay must remain mounted after keep_open click"
    );

    // 2. 点击第 2 项（普通 Action，跨过第 0 项与分隔符）：触发执行并自动解散菜单。
    let run_pos = Vec2::new(
        menu_desc.rect.origin.x + 60.0,
        menu_desc.rect.origin.y
            + MENU_PANEL_PADDING
            + CONTEXT_MENU_ITEM_HEIGHT
            + MENU_SEPARATOR_HEIGHT
            + CONTEXT_MENU_ITEM_HEIGHT * 0.5,
    );
    rt.pointer_move(run_pos);
    rt.pointer_down(run_pos, PointerButton::Left);
    rt.pointer_up(run_pos, PointerButton::Left);
    rt.frame(1.0 / 60.0);

    assert_eq!(rt.app().run_count, 1);
    assert!(
        !rt.app().service.is_open(),
        "regular leaf activation must dismiss menu"
    );
    assert!(!rt.overlays().stack().contains(MENU_KEY));
}

#[test]
fn runtime_dismiss_transient_overlays_clears_open_context_menu() {
    let mut rt = AppRuntime::new(KeepOpenMenuApp::new(), Vec2::new(800.0, 600.0));
    rt.frame(0.0);
    assert!(rt.overlays().stack().contains(MENU_KEY));

    let closed = rt.dismiss_transient_overlays(false);
    assert_eq!(closed, vec![MENU_KEY]);
    assert!(!rt.overlays().stack().contains(MENU_KEY));
    assert!(!rt.app().service.is_open());
}

#[test]
fn address_bar_and_tree_view_context_hit_resolvers_work_deterministically() {
    let root = 0xABCD_1234;
    let seg2 = address_bar_sub_node(root, AddressBarHitKind::Segment(2));
    assert_eq!(resolve_address_bar_segment_hit(root, seg2, 5), Some(2));
    assert_eq!(resolve_address_bar_segment_hit(root, seg2, 2), None);
    assert_eq!(
        resolve_address_bar_sub_node(root, seg2, 5, 0, 0),
        Some(AddressBarHitKind::Segment(2))
    );

    let rows = [1001_u64, 1002_u64, 1003_u64];
    assert_eq!(resolve_tree_row_hit(1002, &rows), Some(1002));
    assert_eq!(
        resolve_tree_row_hit(tree_toggle_node(1002), &rows),
        Some(1002)
    );
    assert_eq!(resolve_tree_row_hit(9999, &rows), None);
}

#[test]
fn composer_and_service_end_to_end_semantic_routing() {
    const NAV: MenuSection = MenuSection::new("nav", 10);
    const OPS: MenuSection = MenuSection::new("ops", 20);

    let mut composer = MenuComposer::<bool>::new();
    composer.register_fn(|&is_root, out| {
        out.push(MenuContribution::new(
            NAV,
            10,
            MenuItem::action("Open").with_id("open"),
        ));
        if !is_root {
            out.push(MenuContribution::new(
                OPS,
                10,
                MenuItem::action("Rename").with_id("rename"),
            ));
        }
    });

    let mut svc = ContextMenuService::new();
    let token = svc
        .open(Vec2::new(10.0, 10.0), 1, None, composer.compose(&false))
        .expect("compose non-empty menu");
    let desc: MenuDesc = svc
        .current_desc(180.0, 320.0, Rect::new(0.0, 0.0, 800.0, 600.0))
        .expect("desc ready");
    assert!(desc.find_by_id("rename").is_some());
    assert_eq!(
        svc.activate_by_id("rename", token),
        Some(MenuInteraction::Activated {
            id: MenuItemId::new("rename"),
            token,
        })
    );
    assert!(!svc.is_open());
}

const TREE_CTX_KEY: u64 = 0x7001;

struct TreeContextMenuApp {
    tree: std::cell::RefCell<TreeViewState>,
    context_events: Vec<(u64, Vec2)>,
}

impl TreeContextMenuApp {
    fn new() -> Self {
        let mut tree = TreeViewState::new_with_density(TreeViewDensity::Compact);
        let roots = vec![
            unbound_world::virtualize::TreeRow::new(1, 0, true),
            unbound_world::virtualize::TreeRow::new(2, 0, false),
        ];
        tree.rebuild(&roots, |_| Vec::new());
        tree.selected.insert(1);
        Self {
            tree: std::cell::RefCell::new(tree),
            context_events: Vec::new(),
        }
    }
}

impl Application for TreeContextMenuApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) {}

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
        let desc = TreeViewDesc::new(Rect::new(20.0, 20.0, 240.0, 180.0))
            .with_density(TreeViewDensity::Compact)
            .with_navigation_pane(true);
        let mut tree = self.tree.borrow_mut();
        view.tree_view(TREE_CTX_KEY, desc, &mut tree);
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        if let AppEvent::ContextMenu { node, pos } = event {
            self.context_events.push((node, pos));
            return EventOutcome::stopping(DirtyFlags::ALL);
        }
        EventOutcome::new(DirtyFlags::NONE)
    }
}

#[test]
fn tree_view_background_right_click_dispatches_context_menu_and_context_target_highlights_row() {
    let mut rt = AppRuntime::new(TreeContextMenuApp::new(), Vec2::new(800.0, 600.0));
    rt.frame(0.0);

    // 两行紧凑高度共 56px（y: 20..76），y = 140 位于树行下方空白视口区域。
    let blank_pos = Vec2::new(120.0, 140.0);

    // 1. 悬停空白区域命中 TreeView 控件键，且不误高亮任何未选中树行。
    rt.pointer_move(blank_pos);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.router().hover(), Some(TREE_CTX_KEY));
    let (row2_start, _) = rt.scene().node_spans[&2];
    assert_eq!(
        rt.scene().primitives[row2_start as usize].fill_token_or_uv,
        u32::from(unbound_theme::Token::NONE.raw()),
        "hovering tree background must not highlight unselected rows"
    );

    // 2. 左键点击空白区域不破坏既有选中态，也不误高亮未选中行。
    rt.pointer_down(blank_pos, PointerButton::Left);
    rt.pointer_up(blank_pos, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    assert!(rt.app().tree.borrow().selected.contains(&1));
    assert!(!rt.app().tree.borrow().selected.contains(&2));
    assert!(rt.app().context_events.is_empty());

    // 3. 右键点击空白区域命中 TreeView 控件键并派发 AppEvent::ContextMenu。
    rt.pointer_down(blank_pos, PointerButton::Right);
    rt.pointer_up(blank_pos, PointerButton::Right);
    rt.frame(1.0 / 60.0);
    assert!(
        rt.app()
            .context_events
            .iter()
            .any(|(node, _)| *node == TREE_CTX_KEY),
        "right-clicking empty tree viewport must dispatch ContextMenu for the TreeView key"
    );

    // 4. 设置未选中第 2 行为 context_target，移开指针后仍保持保活高亮与 1.5px 描边。
    rt.app().tree.borrow_mut().set_context_target(Some(2));
    rt.pointer_move(Vec2::new(600.0, 400.0));
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    let (row2_start, row2_end) = rt.scene().node_spans[&2];
    let row2_prims = &rt.scene().primitives[row2_start as usize..row2_end as usize];
    let row2_bg = row2_prims[0];
    assert_eq!(
        row2_bg.fill_token_or_uv,
        u32::from(unbound_theme::Token::NAV_HOVER.raw()),
        "context_target unselected row must keep hover background fill"
    );
    assert_eq!(
        row2_bg.border_width, 0,
        "context_target row background must not draw inward border"
    );
    let Some(row2_outline) = row2_prims
        .iter()
        .find(|p| p.prim_type() == unbound_gpu::data::PrimType::Stroke)
    else {
        panic!("context_target row must emit outset Stroke outline");
    };
    assert_eq!(
        row2_outline.border_token_or_tex,
        u32::from(unbound_theme::Token::FOCUS_RING.raw()),
        "context_target row must render focus ring outset outline"
    );
    assert_eq!(
        row2_outline.border_width,
        unbound_math::f16::f32_to_f16(1.5)
    );
    assert!((row2_outline.opacity() - 1.0).abs() < 0.01);

    // 5. 清除 context_target 后恢复静息态。
    rt.app().tree.borrow_mut().set_context_target(None);
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    let (row2_start, row2_end) = rt.scene().node_spans[&2];
    let row2_prims = &rt.scene().primitives[row2_start as usize..row2_end as usize];
    let row2_bg = row2_prims[0];
    assert_eq!(
        row2_bg.fill_token_or_uv,
        u32::from(unbound_theme::Token::NONE.raw())
    );
    assert_eq!(row2_bg.border_width, 0);
    assert!(
        row2_prims
            .iter()
            .filter(|p| p.prim_type() == unbound_gpu::data::PrimType::Stroke)
            .all(|p| p.opacity() < 0.01),
        "cleared context_target row must hide outset outline"
    );
}

const TREE_ROW_CTX_KEY: u64 = 0x7101;
const TREE_ROW_MENU_KEY: u64 = 0x7102;
const TREE_ROW_BRANCH_ID: u64 = 101;
const TREE_ROW_LEAF_ID: u64 = 102;

struct TreeRowContextMenuApp {
    tree: std::cell::RefCell<TreeViewState>,
    menu_state: ContextMenuState,
    last_context_node: Option<u64>,
}

impl TreeRowContextMenuApp {
    fn new() -> Self {
        let mut tree = TreeViewState::new_with_density(TreeViewDensity::Compact);
        let roots = vec![
            unbound_world::virtualize::TreeRow::new(TREE_ROW_BRANCH_ID, 0, true),
            unbound_world::virtualize::TreeRow::new(TREE_ROW_LEAF_ID, 0, false),
        ];
        tree.rebuild(&roots, |_| Vec::new());
        Self {
            tree: std::cell::RefCell::new(tree),
            menu_state: ContextMenuState::new(),
            last_context_node: None,
        }
    }
}

impl Application for TreeRowContextMenuApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) {}

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
        let desc = TreeViewDesc::new(Rect::new(20.0, 20.0, 240.0, 180.0))
            .with_density(TreeViewDensity::Compact)
            .with_navigation_pane(true);
        {
            let mut tree = self.tree.borrow_mut();
            view.tree_view(TREE_ROW_CTX_KEY, desc, &mut tree);
        }
        let menu_desc = MenuDesc::context_menu(
            Rect::new(0.0, 0.0, 180.0, 0.0),
            vec![
                MenuItem::action("Open").with_id("tree.open"),
                MenuItem::separator(),
                MenuItem::action("Rename").with_id("tree.rename"),
            ],
        );
        view.context_menu(TREE_ROW_MENU_KEY, menu_desc, &self.menu_state);
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::ContextMenu { node, pos } => {
                self.last_context_node = Some(node);
                self.menu_state.open_at(pos, node, None);
                return EventOutcome::stopping(DirtyFlags::ALL);
            }
            AppEvent::OverlayDismissed { node } if node == TREE_ROW_MENU_KEY => {
                self.menu_state.close(ContextClose::ClickOutside);
                return EventOutcome::new(DirtyFlags::ALL);
            }
            _ => {}
        }
        EventOutcome::new(DirtyFlags::NONE)
    }
}

#[test]
fn tree_view_row_and_toggle_right_click_keeps_context_menu_alive_and_dismisses_outside() {
    let mut rt = AppRuntime::new(TreeRowContextMenuApp::new(), Vec2::new(800.0, 600.0));
    rt.frame(0.0);

    assert!(!rt.has_active_context_menu());
    let base_primitives = rt.scene().primitives.len();

    // 从首帧场景图元读取首行实际布局矩形，避免硬编码根容器偏移。
    let (branch_start, _) = rt.scene().node_spans[&TREE_ROW_BRANCH_ID];
    let branch_prim = rt.scene().primitives[branch_start as usize];
    let [bx, by] = branch_prim.local_pos;
    let [bw, bh] = branch_prim.size;

    // 场景 1：真实右键命中 TreeView 树行主体，打开上下文菜单后不被 prune_anchors 裁剪且图元正常渲染。
    let row_body_pos = Vec2::new(bx + bw * 0.5, by + bh * 0.5);
    rt.pointer_move(row_body_pos);
    rt.pointer_down(row_body_pos, PointerButton::Right);
    rt.pointer_up(row_body_pos, PointerButton::Right);
    rt.frame(1.0 / 60.0);

    assert_eq!(rt.app().last_context_node, Some(TREE_ROW_BRANCH_ID));
    assert!(
        rt.has_active_context_menu(),
        "context menu anchored to TreeView row must survive prune_anchors"
    );
    assert!(rt.overlays().stack().contains(TREE_ROW_MENU_KEY));
    assert!(
        !rt.context_menu_level_rects(TREE_ROW_MENU_KEY).is_empty(),
        "mounted context menu must report non-empty level rects"
    );
    assert!(
        rt.scene().primitives.len() > base_primitives,
        "context menu primitives must be emitted into the scene"
    );

    // 场景 3（先验证点击外部可正常收起，为场景 2 复位干净状态）。
    let outside_pos = Vec2::new(700.0, 500.0);
    rt.pointer_move(outside_pos);
    rt.pointer_down(outside_pos, PointerButton::Left);
    rt.pointer_up(outside_pos, PointerButton::Left);
    rt.frame(1.0 / 60.0);

    assert!(
        !rt.has_active_context_menu(),
        "clicking outside must dismiss active context menu"
    );
    assert!(!rt.overlays().stack().contains(TREE_ROW_MENU_KEY));
    assert!(!rt.app().menu_state.is_open());

    // 场景 2：真实右键命中 TreeView 树行的展开/折叠箭头（tree_toggle_node），浮层同样存活且渲染图元。
    // depth=0 时 arrow_x = branch_rect.x + 14，独立热区 toggle_r = (arrow_x - 4, y + 4, 20, 20)，中心 x = branch_rect.x + 20。
    let toggle_pos = Vec2::new(bx + 20.0, by + bh * 0.5);
    rt.pointer_move(toggle_pos);
    rt.pointer_down(toggle_pos, PointerButton::Right);
    rt.pointer_up(toggle_pos, PointerButton::Right);
    rt.frame(1.0 / 60.0);

    assert_eq!(
        rt.app().last_context_node,
        Some(tree_toggle_node(TREE_ROW_BRANCH_ID))
    );
    assert!(
        rt.has_active_context_menu(),
        "context menu anchored to TreeView toggle chevron must survive prune_anchors"
    );
    assert!(rt.overlays().stack().contains(TREE_ROW_MENU_KEY));
    assert!(
        !rt.context_menu_level_rects(TREE_ROW_MENU_KEY).is_empty(),
        "mounted context menu anchored to toggle chevron must report non-empty level rects"
    );
    assert!(
        rt.scene().primitives.len() > base_primitives,
        "context menu primitives must be emitted when anchored to toggle chevron"
    );

    // 再次点击外部验证收起。
    rt.pointer_move(outside_pos);
    rt.pointer_down(outside_pos, PointerButton::Left);
    rt.pointer_up(outside_pos, PointerButton::Left);
    rt.frame(1.0 / 60.0);

    assert!(!rt.has_active_context_menu());
    assert!(!rt.overlays().stack().contains(TREE_ROW_MENU_KEY));
    assert!(!rt.app().menu_state.is_open());
}

const TRANSIENT_HOST_KEY: u64 = 0x7201;
const TRANSIENT_CHILD_KEY: u64 = 0x7202;
const TRANSIENT_MENU_KEY: u64 = 0x7203;

struct TransientHoverMenuApp {
    service: ContextMenuService,
    last_context_node: Option<u64>,
    dismissed_count: usize,
    activated_count: usize,
}

impl TransientHoverMenuApp {
    fn new() -> Self {
        Self {
            service: ContextMenuService::new(),
            last_context_node: None,
            dismissed_count: 0,
            activated_count: 0,
        }
    }
}

impl Application for TransientHoverMenuApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) {}

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
        let show_transient = matches!(
            view.ctx.hovered,
            Some(TRANSIENT_HOST_KEY | TRANSIENT_CHILD_KEY)
        );
        view.button(
            TRANSIENT_HOST_KEY,
            ButtonDesc::new(Rect::new(20.0, 20.0, 220.0, 48.0), "Host"),
        );
        if show_transient {
            view.button(
                TRANSIENT_CHILD_KEY,
                ButtonDesc::new(Rect::new(20.0, 76.0, 120.0, 32.0), "Transient"),
            );
        }
        let viewport = view.viewport_rect();
        if let Some(desc) = self.service.current_desc(200.0, 320.0, viewport) {
            view.context_menu(TRANSIENT_MENU_KEY, desc, self.service.state());
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::ContextMenu { node, pos } => {
                self.last_context_node = Some(node);
                let items = vec![
                    MenuItem::action("Inspect").with_id("transient.inspect"),
                    MenuItem::action("Remove").with_id("transient.remove"),
                ];
                let _ = self.service.open(pos, node, None, items);
                return EventOutcome::stopping(DirtyFlags::ALL);
            }
            AppEvent::ContextMenuAction { menu, path } if menu == TRANSIENT_MENU_KEY => {
                let token = self.service.session_token();
                if let Some(MenuInteraction::Activated { id, .. }) =
                    self.service.activate_by_path(&path, token)
                {
                    if id.as_str() == "transient.inspect" {
                        self.activated_count += 1;
                    }
                    return EventOutcome::stopping(DirtyFlags::ALL);
                }
            }
            AppEvent::OverlayDismissed { node } if node == TRANSIENT_MENU_KEY => {
                self.dismissed_count += 1;
                let _ = self.service.dismiss(ContextMenuDismissReason::ClickOutside);
                return EventOutcome::new(DirtyFlags::ALL);
            }
            _ => {}
        }
        EventOutcome::new(DirtyFlags::NONE)
    }
}

#[test]
fn transient_hover_child_right_click_context_menu_does_not_flicker_and_activates_item() {
    let mut rt = AppRuntime::new(TransientHoverMenuApp::new(), Vec2::new(800.0, 600.0));
    rt.frame(0.0);

    // 1. 初始未悬停时，瞬态子节点尚未挂载。
    assert!(!rt.scene().node_spans.contains_key(&TRANSIENT_CHILD_KEY));

    // 2. 悬停宿主按钮使瞬态子节点挂载。
    let (host_start, _) = rt.scene().node_spans[&TRANSIENT_HOST_KEY];
    let host_prim = rt.scene().primitives[host_start as usize];
    let host_pos = Vec2::new(
        host_prim.local_pos[0] + host_prim.size[0] * 0.5,
        host_prim.local_pos[1] + host_prim.size[1] * 0.5,
    );
    rt.pointer_move(host_pos);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.router().hover(), Some(TRANSIENT_HOST_KEY));
    assert!(
        rt.scene().node_spans.contains_key(&TRANSIENT_CHILD_KEY),
        "hovering host must mount transient child"
    );

    // 3. 移至瞬态子节点并右键打开上下文菜单。
    let (child_start, _) = rt.scene().node_spans[&TRANSIENT_CHILD_KEY];
    let child_prim = rt.scene().primitives[child_start as usize];
    let child_pos = Vec2::new(
        child_prim.local_pos[0] + child_prim.size[0] * 0.5,
        child_prim.local_pos[1] + child_prim.size[1] * 0.5,
    );
    rt.pointer_move(child_pos);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.router().hover(), Some(TRANSIENT_CHILD_KEY));

    rt.pointer_down(child_pos, PointerButton::Right);
    rt.pointer_up(child_pos, PointerButton::Right);
    rt.frame(1.0 / 60.0);

    assert_eq!(rt.app().last_context_node, Some(TRANSIENT_CHILD_KEY));
    assert!(rt.app().service.is_open());
    assert!(rt.has_active_context_menu());
    assert!(rt.overlays().stack().contains(TRANSIENT_MENU_KEY));
    assert_eq!(rt.app().dismissed_count, 0);

    let level_rects = rt.context_menu_level_rects(TRANSIENT_MENU_KEY);
    assert!(
        !level_rects.is_empty(),
        "context menu must expose mounted level rect"
    );
    let menu_rect = level_rects[0];
    let first_item_y = menu_rect.origin.y + MENU_PANEL_PADDING + CONTEXT_MENU_ITEM_HEIGHT * 0.5;

    // 4. 指针移入菜单项并连续推进多帧：瞬态子节点卸载，但菜单每帧稳定存活且零意外关闭。
    for step in 0..5u32 {
        let move_pos = Vec2::new(menu_rect.origin.x + 24.0 + step as f32 * 8.0, first_item_y);
        rt.pointer_move(move_pos);
        rt.invalidate();
        rt.frame(1.0 / 60.0);

        assert!(
            !rt.scene().node_spans.contains_key(&TRANSIENT_CHILD_KEY),
            "transient child should unmount after pointer leaves host/child onto menu"
        );
        assert!(
            rt.has_active_context_menu(),
            "context menu must stay active without flickering on frame {step}"
        );
        assert!(
            rt.overlays().stack().contains(TRANSIENT_MENU_KEY),
            "context menu overlay must remain mounted on frame {step}"
        );
        assert!(
            rt.app().service.is_open(),
            "context menu service must stay open on frame {step}"
        );
        assert_eq!(
            rt.app().dismissed_count,
            0,
            "context menu must not receive unexpected OverlayDismissed on frame {step}"
        );
    }

    // 5. 点击首项可正常激活并收起菜单。
    let click_pos = Vec2::new(menu_rect.origin.x + 60.0, first_item_y);
    rt.pointer_move(click_pos);
    rt.pointer_down(click_pos, PointerButton::Left);
    rt.pointer_up(click_pos, PointerButton::Left);
    rt.frame(1.0 / 60.0);

    assert_eq!(rt.app().activated_count, 1);
    assert!(!rt.app().service.is_open());
    assert!(!rt.overlays().stack().contains(TRANSIENT_MENU_KEY));
}

const POPOVER_ANCHOR_KEY: u64 = 0x7301;
const POPOVER_OVERLAY_KEY: u64 = 0x7302;
const POPOVER_BODY_KEY: u64 = 0x7303;

struct AnchoredPopoverApp {
    show_anchor: bool,
    popover_open: bool,
    dismissed_nodes: Vec<u64>,
}

impl Application for AnchoredPopoverApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) {}

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
        if self.show_anchor {
            view.button(
                POPOVER_ANCHOR_KEY,
                ButtonDesc::new(Rect::new(20.0, 20.0, 96.0, 32.0), "Anchor"),
            );
        }
        if self.popover_open {
            view.flyout_simple(
                POPOVER_OVERLAY_KEY,
                FlyoutDesc::anchored(POPOVER_ANCHOR_KEY, unbound_widgets::Placement::BottomStart)
                    .with_sizing(FlyoutSizing::fixed(160.0, 90.0)),
                |pop| {
                    pop.spacer(POPOVER_BODY_KEY);
                },
            );
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        if let AppEvent::OverlayDismissed { node } = event {
            self.dismissed_nodes.push(node);
            if node == POPOVER_OVERLAY_KEY {
                self.popover_open = false;
                return EventOutcome::new(DirtyFlags::ALL);
            }
        }
        EventOutcome::new(DirtyFlags::NONE)
    }
}

#[test]
fn anchored_popover_anchor_unmount_dispatches_overlay_dismissed_and_reopens_cleanly() {
    let mut rt = AppRuntime::new(
        AnchoredPopoverApp {
            show_anchor: true,
            popover_open: true,
            dismissed_nodes: Vec::new(),
        },
        Vec2::new(800.0, 600.0),
    );
    rt.frame(0.0);

    assert!(rt.overlays().stack().contains(POPOVER_OVERLAY_KEY));
    assert!(rt.app().popover_open);
    assert!(rt.app().dismissed_nodes.is_empty());

    // 卸载锚点后，Popover 应被裁剪并同步向应用派发 OverlayDismissed 回执。
    rt.application_mut().show_anchor = false;
    rt.invalidate();
    rt.frame(1.0 / 60.0);

    assert!(
        !rt.overlays().stack().contains(POPOVER_OVERLAY_KEY),
        "popover must be pruned when its anchor unmounts"
    );
    assert_eq!(
        rt.app().dismissed_nodes,
        vec![POPOVER_OVERLAY_KEY],
        "anchor pruning must dispatch OverlayDismissed to keep app state synchronized"
    );
    assert!(
        !rt.app().popover_open,
        "app popover state must clear upon receiving OverlayDismissed"
    );

    // 推进一帧让应用停止声明后的同步流程清除 dismissed 标记，且不得重复派发回执。
    rt.frame(1.0 / 60.0);
    assert!(
        !rt.overlays().is_dismissed(POPOVER_OVERLAY_KEY),
        "dismissed flag must clear once app stops declaring the popover"
    );
    assert_eq!(rt.app().dismissed_nodes, vec![POPOVER_OVERLAY_KEY]);

    // 锚点恢复并重新打开 Popover，验证未陷入僵尸态。
    rt.application_mut().show_anchor = true;
    rt.application_mut().popover_open = true;
    rt.invalidate();
    rt.frame(1.0 / 60.0);

    assert!(
        rt.overlays().stack().contains(POPOVER_OVERLAY_KEY),
        "popover must reopen cleanly after anchor returns"
    );
    assert!(!rt.overlays().is_dismissed(POPOVER_OVERLAY_KEY));
}

const WIN11_MENU_KEY: u64 = 0xC024;

struct Win11ContextMenuApp {
    service: ContextMenuService,
    quick_action_hits: Vec<MenuItemId>,
    activated_ids: Vec<MenuItemId>,
    lazy_openings: Vec<(SessionToken, MenuItemId)>,
}

impl Win11ContextMenuApp {
    fn new() -> Self {
        let mut service = ContextMenuService::new();
        let quick = vec![
            MenuQuickAction::new("qa.cut", "Cut", WidgetIcon::None),
            MenuQuickAction::new("qa.paste", "Paste", WidgetIcon::None).with_enabled(false),
        ];
        let items = vec![
            MenuItem::loading_placeholder("shell.loading", "Loading..."),
            MenuItem::action("Open with")
                .with_id("open_with")
                .with_lazy_submenu(true),
            MenuItem::action("Properties").with_id("props"),
        ];
        let _ =
            service.open_with_quick_actions(Vec2::new(40.0, 40.0), ANCHOR_KEY, None, quick, items);
        Self {
            service,
            quick_action_hits: Vec::new(),
            activated_ids: Vec::new(),
            lazy_openings: Vec::new(),
        }
    }
}

impl Application for Win11ContextMenuApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) {}

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
        view.button(ANCHOR_KEY, ButtonDesc::label("Anchor"));
        let viewport = view.viewport_rect();
        if let Some(desc) = self.service.current_desc(220.0, 320.0, viewport) {
            view.context_menu(WIN11_MENU_KEY, desc, self.service.state());
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::ContextMenuQuickAction { menu, item_id } if menu == WIN11_MENU_KEY => {
                let token = self.service.session_token();
                if let Some(MenuInteraction::Activated { id, .. }) =
                    self.service.activate_by_id(item_id.as_str(), token)
                {
                    self.quick_action_hits.push(id);
                    return EventOutcome::stopping(DirtyFlags::ALL);
                }
            }
            AppEvent::ContextMenuAction { menu, path } if menu == WIN11_MENU_KEY => {
                let token = self.service.session_token();
                if let Some(MenuInteraction::Activated { id, .. }) =
                    self.service.activate_by_path(&path, token)
                {
                    self.activated_ids.push(id);
                    return EventOutcome::stopping(DirtyFlags::ALL);
                }
            }
            AppEvent::ContextMenuSubmenuOpening { session, item_id } => {
                self.lazy_openings.push((session, item_id));
                return EventOutcome::new(DirtyFlags::ALL);
            }
            AppEvent::OverlayDismissed { node } if node == WIN11_MENU_KEY => {
                let _ = self.service.dismiss(ContextMenuDismissReason::ClickOutside);
                return EventOutcome::new(DirtyFlags::ALL);
            }
            _ => {}
        }
        EventOutcome::new(DirtyFlags::NONE)
    }
}

#[test]
fn runtime_quick_action_dispatches_id_and_loading_row_stays_open() {
    let mut rt = AppRuntime::new(Win11ContextMenuApp::new(), Vec2::new(800.0, 600.0));
    rt.frame(0.0);

    let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
    let desc = rt
        .app()
        .service
        .current_desc(220.0, 320.0, viewport)
        .expect("menu desc");

    // 1. 点击禁用快捷按钮（qa.paste）：不派发事件且不关闭菜单。
    let disabled_qa_pos = desc.quick_action_rect(1).expect("qa 1 rect").center();
    rt.pointer_move(disabled_qa_pos);
    rt.pointer_down(disabled_qa_pos, PointerButton::Left);
    rt.pointer_up(disabled_qa_pos, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    assert!(rt.app().service.is_open());
    assert!(rt.app().quick_action_hits.is_empty());

    // 2. 点击加载占位行（索引 0）：不派发事件且不关闭菜单。
    let loading_pos = desc.item_rect(0).center();
    rt.pointer_move(loading_pos);
    rt.pointer_down(loading_pos, PointerButton::Left);
    rt.pointer_up(loading_pos, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    assert!(rt.app().service.is_open());
    assert!(rt.app().activated_ids.is_empty());

    // 3. 点击启用快捷按钮（qa.cut）：关闭菜单并按 MenuItemId 统一派发。
    let cut_pos = desc.quick_action_rect(0).expect("qa 0 rect").center();
    rt.pointer_move(cut_pos);
    rt.pointer_down(cut_pos, PointerButton::Left);
    rt.pointer_up(cut_pos, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    assert!(!rt.app().service.is_open());
    assert_eq!(rt.app().quick_action_hits, vec![MenuItemId::new("qa.cut")]);
}

#[test]
fn runtime_lazy_submenu_deduplicates_opening_event_and_patches_in_place() {
    let mut rt = AppRuntime::new(Win11ContextMenuApp::new(), Vec2::new(800.0, 600.0));
    rt.frame(0.0);

    let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
    let session = rt.app().service.session_token();
    let desc = rt
        .app()
        .service
        .current_desc(220.0, 320.0, viewport)
        .expect("menu desc");

    // 1. 首次悬停懒加载父项（index 1, "open_with"）：派发一次 ContextMenuSubmenuOpening。
    let lazy_row_pos = desc.item_rect(1).center();
    rt.pointer_move(lazy_row_pos);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.app().lazy_openings,
        vec![(session, MenuItemId::new("open_with"))]
    );
    assert!(rt.app().service.is_open());

    // 2. 移开再悬停回同一父项：同一会话内严格去重，不得重复派发。
    let props_pos = desc.item_rect(2).center();
    rt.pointer_move(props_pos);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(lazy_row_pos);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.app().lazy_openings.len(),
        1,
        "lazy submenu opening event must be deduplicated per session and item_id"
    );

    // 3. 宿主调用 patch_submenu 原地填充子菜单项，不关闭菜单且可点击激活子项。
    assert!(rt.application_mut().service.patch_submenu(
        session,
        &MenuItemId::new("open_with"),
        vec![
            MenuItem::action("Editor").with_id("app.editor"),
            MenuItem::action("Viewer").with_id("app.viewer"),
        ],
    ));
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    assert!(rt.app().service.is_open());

    // 子菜单展开在父项右侧，点击第一项（app.editor）激活并关闭菜单。
    let sub_item_pos = Vec2::new(
        desc.rect.max().x + 40.0,
        desc.item_rect(1).origin.y + CONTEXT_MENU_ITEM_HEIGHT * 0.5,
    );
    rt.pointer_move(sub_item_pos);
    rt.pointer_down(sub_item_pos, PointerButton::Left);
    rt.pointer_up(sub_item_pos, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.app().activated_ids, vec![MenuItemId::new("app.editor")]);
    assert!(!rt.app().service.is_open());
}

const SLIDER_MENU_KEY: u64 = 0xC009;

struct SliderContextMenuApp {
    service: ContextMenuService,
    slider_events: Vec<(Vec<usize>, f32, bool)>,
    action_events: Vec<Vec<usize>>,
}

impl SliderContextMenuApp {
    fn new() -> Self {
        let mut service = ContextMenuService::new();
        let items = vec![
            MenuItem::slider("opt.gain", "Gain", 0.0, 100.0, 10.0, 50.0)
                .with_value_label("50%")
                .with_disabled_hint("Locked"),
            MenuItem::slider("opt.locked", "Locked", 0.0, 100.0, 10.0, 20.0)
                .with_disabled(true)
                .with_disabled_hint("Unavailable"),
            MenuItem::action("Apply").with_id("opt.apply"),
        ];
        let _ = service.open(Vec2::new(40.0, 40.0), ANCHOR_KEY, None, items);
        Self {
            service,
            slider_events: Vec::new(),
            action_events: Vec::new(),
        }
    }
}

impl Application for SliderContextMenuApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) {}

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
        view.button(ANCHOR_KEY, ButtonDesc::label("Anchor"));
        let viewport = view.viewport_rect();
        if let Some(desc) = self.service.current_desc(220.0, 320.0, viewport) {
            view.context_menu(SLIDER_MENU_KEY, desc, self.service.state());
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::ContextMenuSliderChanged {
                menu,
                path,
                value,
                committed,
            } if menu == SLIDER_MENU_KEY => {
                let token = self.service.session_token();
                let _ = self.service.set_slider_value_by_path(&path, value, token);
                self.slider_events.push((path, value, committed));
                return EventOutcome::stopping(DirtyFlags::ALL);
            }
            AppEvent::ContextMenuAction { menu, path } if menu == SLIDER_MENU_KEY => {
                self.action_events.push(path);
                return EventOutcome::stopping(DirtyFlags::ALL);
            }
            AppEvent::OverlayDismissed { node } if node == SLIDER_MENU_KEY => {
                let _ = self.service.dismiss(ContextMenuDismissReason::Escape);
                return EventOutcome::new(DirtyFlags::ALL);
            }
            _ => {}
        }
        EventOutcome::new(DirtyFlags::NONE)
    }
}

#[test]
fn runtime_context_menu_slider_drag_outside_keeps_open_and_commits_on_release() {
    let mut rt = AppRuntime::new(SliderContextMenuApp::new(), Vec2::new(800.0, 600.0));
    rt.frame(0.0);

    let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
    let desc = rt
        .app()
        .service
        .current_desc(220.0, 320.0, viewport)
        .expect("slider menu desc");
    let track = desc
        .slider_track_rect_at(0, 0.0)
        .expect("enabled slider track rect");

    // 1. 点击禁用态滑块（索引 1）：完全忽略，不派发事件且不关闭菜单。
    let disabled_track = desc
        .slider_track_rect_at(1, 0.0)
        .expect("disabled slider track rect");
    let disabled_pos = disabled_track.center();
    rt.pointer_move(disabled_pos);
    rt.pointer_down(disabled_pos, PointerButton::Left);
    rt.pointer_up(disabled_pos, PointerButton::Left);
    rt.frame(1.0 / 60.0);

    assert!(
        rt.app().slider_events.is_empty(),
        "disabled slider item must ignore pointer input"
    );
    assert!(rt.app().service.is_open());

    // 2. 在启用滑块轨道 30% 位置按下：进入捕获态并派发 committed = false。
    let press_pos = Vec2::new(track.origin.x + track.width() * 0.30, track.center().y);
    rt.pointer_move(press_pos);
    rt.pointer_down(press_pos, PointerButton::Left);
    rt.frame(1.0 / 60.0);

    assert!(rt.app().service.is_open());
    assert!(rt.overlays().stack().contains(SLIDER_MENU_KEY));
    assert_eq!(rt.app().slider_events.len(), 1);
    assert_eq!(rt.app().slider_events[0].0, vec![0]);
    assert!((rt.app().slider_events[0].1 - 30.0).abs() < 1e-4);
    assert!(!rt.app().slider_events[0].2);

    // 3. 拖拽到菜单外侧右侧（超出菜单边界）：菜单保持打开且持续派发 committed = false（钳制至 100.0）。
    let outside_right = Vec2::new(desc.rect.max().x + 120.0, desc.rect.max().y + 80.0);
    rt.pointer_move(outside_right);
    rt.frame(1.0 / 60.0);

    assert!(
        rt.app().service.is_open(),
        "dragging slider outside menu must not dismiss menu"
    );
    assert!(rt.overlays().stack().contains(SLIDER_MENU_KEY));
    let last_drag = rt.app().slider_events.last().expect("drag event");
    assert!((last_drag.1 - 100.0).abs() < 1e-4);
    assert!(!last_drag.2);

    // 4. 在菜单外部释放鼠标：派发 committed = true，菜单仍保持打开且不误发 ContextMenuAction。
    rt.pointer_up(outside_right, PointerButton::Left);
    rt.frame(1.0 / 60.0);

    assert!(
        rt.app().service.is_open(),
        "releasing slider must keep menu open"
    );
    assert!(rt.overlays().stack().contains(SLIDER_MENU_KEY));
    assert!(rt.app().action_events.is_empty());
    let commit = rt.app().slider_events.last().expect("commit event");
    assert_eq!(commit.0, vec![0]);
    assert!((commit.1 - 100.0).abs() < 1e-4);
    assert!(commit.2);

    // 5. 键盘左右方向键微调（焦点停留在第 0 项，当前值 100.0）：ArrowLeft 步减 10 并直接提交。
    let _ = rt.key(
        unbound_app::AppKey::Left,
        true,
        unbound_app::Modifiers::default(),
    );
    rt.frame(1.0 / 60.0);
    let step_left = rt.app().slider_events.last().expect("arrow left event");
    assert_eq!(step_left.0, vec![0]);
    assert!((step_left.1 - 90.0).abs() < 1e-4);
    assert!(step_left.2);
    assert!(rt.app().service.is_open());

    let _ = rt.key(
        unbound_app::AppKey::Right,
        true,
        unbound_app::Modifiers::default(),
    );
    rt.frame(1.0 / 60.0);
    let step_right = rt.app().slider_events.last().expect("arrow right event");
    assert_eq!(step_right.0, vec![0]);
    assert!((step_right.1 - 100.0).abs() < 1e-4);
    assert!(step_right.2);
    assert!(rt.app().service.is_open());

    // 6. 拖拽途中按 Escape：通过 OverlayManager LIFO 关闭菜单并清理捕获态。
    rt.pointer_down(press_pos, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    let _ = rt.key(
        unbound_app::AppKey::Escape,
        true,
        unbound_app::Modifiers::default(),
    );
    rt.frame(1.0 / 60.0);

    assert!(!rt.app().service.is_open());
    assert!(!rt.overlays().stack().contains(SLIDER_MENU_KEY));
    let count_after_esc = rt.app().slider_events.len();
    rt.pointer_move(outside_right);
    rt.pointer_up(outside_right, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.app().slider_events.len(),
        count_after_esc,
        "Escape must clear active slider capture so subsequent pointer events do not fire"
    );
}

const BG_TIP_BTN_KEY: u64 = 0xB010;
const TIP_MENU_KEY: u64 = 0xC020;

struct ContextMenuTooltipApp {
    service: ContextMenuService,
    keep_open_toggled: bool,
    submenu_leaf_clicks: usize,
    quick_clicks: usize,
}

impl ContextMenuTooltipApp {
    fn new() -> Self {
        let mut service = ContextMenuService::new();
        let quick = vec![
            MenuQuickAction::new("qa.cut", "Cut", WidgetIcon::None)
                .with_tooltip("Cut selected items (Ctrl+X)"),
            MenuQuickAction::new("qa.copy", "Copy", WidgetIcon::None)
                .with_tooltip("Copy selected items (Ctrl+C)"),
        ];
        let items = vec![
            MenuItem::switch("opt.keep", "Keep open option", false)
                .with_tooltip("Toggle without dismissing the context menu"),
            MenuItem::action("View options")
                .with_id("sub.view")
                .with_tooltip("Configure view layout")
                .with_submenu(vec![
                    MenuItem::action("Compact density")
                        .with_id("sub.compact")
                        .with_tooltip("Reduce vertical row spacing"),
                ]),
            MenuItem::action("Sort options")
                .with_id("sub.sort")
                .with_tooltip("Configure sort order")
                .with_submenu(vec![
                    MenuItem::action("Sort by name")
                        .with_id("sub.sort_name")
                        .with_tooltip("Order items alphabetically"),
                ]),
        ];
        let _ = service.open_with_quick_actions(
            Vec2::new(40.0, 40.0),
            BG_TIP_BTN_KEY,
            None,
            quick,
            items,
        );
        Self {
            service,
            keep_open_toggled: false,
            submenu_leaf_clicks: 0,
            quick_clicks: 0,
        }
    }
}

impl Application for ContextMenuTooltipApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) {}

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
        // 底层主窗按钮（位于菜单外部右侧），带常规托管 Tooltip，菜单打开期间必须继续被屏蔽。
        view.button(
            BG_TIP_BTN_KEY,
            ButtonDesc::new(Rect::new(520.0, 40.0, 140.0, 36.0), "Background"),
        );
        view.tooltip_for(
            BG_TIP_BTN_KEY,
            TooltipDesc::labeled(Rect::ZERO, Rect::ZERO, "Background control tooltip"),
        );
        let viewport = view.viewport_rect();
        if let Some(desc) = self.service.current_desc(220.0, 360.0, viewport) {
            view.context_menu(TIP_MENU_KEY, desc, self.service.state());
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::ContextMenuQuickAction { menu, item_id } if menu == TIP_MENU_KEY => {
                let token = self.service.session_token();
                if self
                    .service
                    .activate_by_id(item_id.as_str(), token)
                    .is_some()
                {
                    self.quick_clicks += 1;
                    return EventOutcome::stopping(DirtyFlags::ALL);
                }
            }
            AppEvent::ContextMenuAction { menu, path } if menu == TIP_MENU_KEY => {
                let token = self.service.session_token();
                if let Some(interaction) = self.service.activate_by_path(&path, token) {
                    match interaction {
                        MenuInteraction::Toggled { id, checked, .. }
                            if id.as_str() == "opt.keep" =>
                        {
                            self.keep_open_toggled = checked;
                        }
                        MenuInteraction::Activated { id, .. } if id.as_str() == "sub.compact" => {
                            self.submenu_leaf_clicks += 1;
                        }
                        _ => {}
                    }
                    return EventOutcome::stopping(DirtyFlags::ALL);
                }
            }
            AppEvent::OverlayDismissed { node } if node == TIP_MENU_KEY => {
                let _ = self.service.dismiss(ContextMenuDismissReason::ClickOutside);
                return EventOutcome::new(DirtyFlags::ALL);
            }
            _ => {}
        }
        EventOutcome::new(DirtyFlags::NONE)
    }
}

#[test]
fn context_menu_managed_tooltip_pipeline_supports_quick_root_submenu_and_blocks_background() {
    let viewport = Rect::new(0.0, 0.0, 960.0, 640.0);
    let mut rt = AppRuntime::new(ContextMenuTooltipApp::new(), Vec2::new(960.0, 640.0));
    rt.frame(0.0);

    assert!(rt.app().service.is_open());
    assert!(rt.overlays().stack().contains(TIP_MENU_KEY));
    assert_eq!(rt.active_managed_tooltip(), None);

    let desc = rt
        .app()
        .service
        .current_desc(220.0, 360.0, viewport)
        .expect("menu desc");

    // 1. 菜单打开期间悬停底层主窗按钮：必须继续被拦截，不得弹出底层工具提示。
    rt.pointer_move(Vec2::new(580.0, 58.0));
    let _ = rt.tick_with_clock(0.1, 0.45);
    rt.frame(0.0);
    assert_eq!(
        rt.active_managed_tooltip(),
        None,
        "underlying main-window tooltip must stay blocked while context menu is open"
    );

    // 2. 悬停顶部快捷操作按钮 0：400ms 后弹出置顶、鼠标穿透、不抢焦点的 OverlayKind::Tooltip。
    let qa0_center = desc.quick_action_rect(0).expect("qa0 rect").center();
    let focus_before = rt.context().focused_raw();
    rt.pointer_move(qa0_center);
    assert_eq!(rt.active_managed_tooltip(), None);
    let _ = rt.tick_with_clock(0.1, 0.45);
    rt.frame(0.0);

    let qa_anchor = rt
        .active_managed_tooltip()
        .expect("hovering quick action with tooltip must activate managed tooltip");
    assert_eq!(
        rt.context().focused_raw(),
        focus_before,
        "context menu tooltip must never steal focus"
    );
    let tip_entry = rt
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.kind == OverlayKind::Tooltip && e.geometry_anchor == Some(qa_anchor))
        .expect("OverlayKind::Tooltip entry must be mounted for quick action");
    assert!(
        tip_entry.pass_through_outside_pointer,
        "tooltip overlay must be pass-through"
    );
    let tip_span = rt
        .scene()
        .node_spans
        .get(&tip_entry.node)
        .copied()
        .expect("tooltip primitives must be emitted in scene");
    let tip_min_z = rt.scene().primitives[tip_span.0 as usize..tip_span.1 as usize]
        .iter()
        .map(|p| p.depth_u16())
        .min()
        .expect("tooltip must emit at least one primitive");
    let menu_max_z = rt
        .scene()
        .primitives
        .iter()
        .enumerate()
        .filter(|(idx, _)| *idx < tip_span.0 as usize || *idx >= tip_span.1 as usize)
        .map(|(_, p)| p.depth_u16())
        .max()
        .unwrap_or(0);
    assert!(
        tip_min_z > menu_max_z,
        "tooltip z ({tip_min_z}) must be strictly above active menu top z ({menu_max_z})"
    );

    // 3. 滚轮滚动同步隐藏工具提示。
    rt.wheel(qa0_center, Vec2::new(0.0, -1.0));
    rt.frame(0.0);
    assert_eq!(rt.active_managed_tooltip(), None);
    assert!(
        !rt.overlays()
            .stack()
            .entries()
            .iter()
            .any(|e| e.kind == OverlayKind::Tooltip),
        "tooltip overlay must unmount after wheel scroll"
    );

    // 4. 悬停根菜单 keep_open 开关行弹出工具提示，随后点击开关行：
    //    不得触发 ClickOutside 误关闭，开关状态正确翻转且菜单保持打开。
    let keep_open_center = desc.item_rect(0).center();
    rt.pointer_move(keep_open_center);
    let _ = rt.tick_with_clock(0.1, 0.45);
    rt.frame(0.0);
    assert!(
        rt.active_managed_tooltip().is_some(),
        "root menu item tooltip must activate"
    );
    rt.pointer_down(keep_open_center, PointerButton::Left);
    rt.pointer_up(keep_open_center, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    assert!(
        rt.app().keep_open_toggled,
        "keep_open switch must toggle while tooltip was visible"
    );
    assert!(
        rt.app().service.is_open() && rt.overlays().stack().contains(TIP_MENU_KEY),
        "clicking keep_open item with active tooltip must not dismiss menu as ClickOutside"
    );

    // 5. 悬停带子菜单项展开级联子菜单，并悬停级联子菜单项弹出工具提示。
    let sub1_parent_center = desc.item_rect(1).center();
    rt.pointer_move(sub1_parent_center);
    rt.frame(1.0 / 60.0);
    let levels = rt.context_menu_level_rects(TIP_MENU_KEY);
    assert_eq!(levels.len(), 2, "cascading submenu level must expand");
    let sub_item0_center = Vec2::new(
        levels[1].center().x,
        levels[1].origin.y + MENU_PANEL_PADDING + CONTEXT_MENU_ITEM_HEIGHT * 0.5,
    );
    rt.pointer_move(sub_item0_center);
    let _ = rt.tick_with_clock(0.1, 0.45);
    rt.frame(0.0);
    let sub_anchor = rt
        .active_managed_tooltip()
        .expect("cascading submenu item with tooltip must activate managed tooltip");
    assert!(
        rt.overlays()
            .stack()
            .entries()
            .iter()
            .any(|e| e.kind == OverlayKind::Tooltip && e.geometry_anchor == Some(sub_anchor)),
        "cascading submenu tooltip overlay must be mounted"
    );

    // 6. 切换至另一个级联子菜单时，原工具提示必须同步隐藏。
    let sub2_parent_center = desc.item_rect(2).center();
    rt.pointer_move(sub2_parent_center);
    assert_eq!(
        rt.active_managed_tooltip(),
        None,
        "switching cascading submenu must synchronously hide active tooltip"
    );
    rt.frame(1.0 / 60.0);
    assert!(
        !rt.overlays()
            .stack()
            .entries()
            .iter()
            .any(|e| e.kind == OverlayKind::Tooltip),
        "previous submenu tooltip overlay must unmount after submenu switch"
    );

    // 7. 重新在子菜单 2 弹出工具提示后按 Escape 关闭菜单：工具提示同步隐藏并清理浮层。
    let levels_after_switch = rt.context_menu_level_rects(TIP_MENU_KEY);
    assert_eq!(levels_after_switch.len(), 2);
    let sub2_item0_center = Vec2::new(
        levels_after_switch[1].center().x,
        levels_after_switch[1].origin.y + MENU_PANEL_PADDING + CONTEXT_MENU_ITEM_HEIGHT * 0.5,
    );
    rt.pointer_move(sub2_item0_center);
    let _ = rt.tick_with_clock(0.1, 0.45);
    rt.frame(0.0);
    assert!(rt.active_managed_tooltip().is_some());

    let _ = rt.key(
        unbound_app::AppKey::Escape,
        true,
        unbound_app::Modifiers::default(),
    );
    rt.frame(1.0 / 60.0);
    assert!(!rt.app().service.is_open());
    assert_eq!(
        rt.active_managed_tooltip(),
        None,
        "dismissing menu must hide managed tooltip"
    );
    assert!(
        !rt.overlays()
            .stack()
            .entries()
            .iter()
            .any(|e| e.kind == OverlayKind::Tooltip),
        "tooltip overlay must unmount when context menu closes"
    );
    assert_eq!(rt.app().quick_clicks, 0);
    assert_eq!(rt.app().submenu_leaf_clicks, 0);
}

const FOOTER_MENU_KEY: u64 = 0xC401;
const FOOTER_ANCHOR_KEY: u64 = 0xA401;

struct FooterMenuState {
    service: ContextMenuService,
    activated_count: usize,
    bg_clicks: usize,
    host_mounted: bool,
}

struct FooterMenuApp {
    initial_anchor: Vec2,
}

impl FooterMenuApp {
    fn sample_footer() -> unbound_widgets::MenuFooter {
        unbound_widgets::MenuFooter::new()
            .with_shortcut_popover_title("Shortcuts")
            .with_shortcut_popover_description("Keyboard actions for this menu.")
            .with_shortcuts(vec![
                unbound_widgets::ShortcutHintItem::new("Solo / Invert", "Alt+Left Click"),
                unbound_widgets::ShortcutHintItem::new("Toggle Expand", "Enter / Space"),
            ])
    }

    fn sample_items() -> Vec<MenuItem> {
        vec![
            MenuItem::action("Open").with_id("item.open"),
            MenuItem::action("More Actions")
                .with_id("item.more")
                .with_submenu(vec![
                    MenuItem::action("Duplicate").with_id("item.dup"),
                    MenuItem::action("Archive").with_id("item.archive"),
                ]),
            MenuItem::separator(),
            MenuItem::action("Rename").with_id("item.rename"),
            MenuItem::action("Delete").with_id("item.delete"),
        ]
    }

    fn new(anchor: Vec2) -> Self {
        Self {
            initial_anchor: anchor,
        }
    }
}

impl Application for FooterMenuApp {
    type State = FooterMenuState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        let mut service = ContextMenuService::new();
        let _ = service.open_with_footer(
            self.initial_anchor,
            FOOTER_ANCHOR_KEY,
            None,
            Self::sample_items(),
            Some(Self::sample_footer()),
        );
        FooterMenuState {
            service,
            activated_count: 0,
            bg_clicks: 0,
            host_mounted: true,
        }
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder) {
        view.button(FOOTER_ANCHOR_KEY, ButtonDesc::label("Background"));
        let viewport = view.viewport_rect();
        if state.host_mounted {
            if let Some(desc) = state.service.current_desc(220.0, 320.0, viewport) {
                view.context_menu(FOOTER_MENU_KEY, desc, state.service.state());
            }
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::Click { node, .. } if node == FOOTER_ANCHOR_KEY => {
                state.bg_clicks += 1;
                EventOutcome::stopping(DirtyFlags::PAINT)
            }
            AppEvent::ContextMenuAction { menu, path } if menu == FOOTER_MENU_KEY => {
                let token = state.service.session_token();
                if state.service.activate_by_path(&path, token).is_some() {
                    state.activated_count += 1;
                    return EventOutcome::stopping(DirtyFlags::ALL);
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            AppEvent::OverlayDismissed { node } if node == FOOTER_MENU_KEY => {
                let _ = state
                    .service
                    .dismiss(ContextMenuDismissReason::ClickOutside);
                EventOutcome::new(DirtyFlags::ALL)
            }
            AppEvent::Text { text } if text == "__replace__" => {
                let _ = state.service.open(
                    Vec2::new(120.0, 120.0),
                    FOOTER_ANCHOR_KEY,
                    None,
                    vec![MenuItem::action("Plain").with_id("plain")],
                );
                EventOutcome::stopping(DirtyFlags::ALL)
            }
            AppEvent::Text { text } if text == "__unmount_host__" => {
                state.host_mounted = false;
                EventOutcome::stopping(DirtyFlags::ALL)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }
}

#[test]
fn context_menu_footer_hover_bridge_grace_and_boundary_clicks() {
    let mut rt = AppRuntime::new(
        FooterMenuApp::new(Vec2::new(260.0, 140.0)),
        Vec2::new(900.0, 640.0),
    );
    rt.frame(0.0);

    let desc = rt
        .context_menu_desc(FOOTER_MENU_KEY)
        .expect("root menu desc")
        .clone();
    let footer_rect = desc.footer_rect().expect("footer rect");
    let kb_rect = desc.footer_keyboard_rect().expect("keyboard button rect");

    let initial = rt
        .context_menu_hover_popover(FOOTER_MENU_KEY)
        .expect("hover popover state tracked");
    assert!(!initial.open, "popover must start closed");

    // 1. 悬停页脚键盘图标立即展开二级快捷键弹窗（零闪烁）。
    rt.pointer_move(kb_rect.center());
    let opened = rt
        .context_menu_hover_popover(FOOTER_MENU_KEY)
        .expect("hover state");
    assert!(opened.open, "hovering keyboard icon must open popover");
    rt.frame(1.0 / 60.0);
    let opened = rt
        .context_menu_hover_popover(FOOTER_MENU_KEY)
        .expect("hover state after frame");
    assert!(opened.open);
    assert!(
        !opened.popover_rect.is_empty(),
        "popover rect must be computed"
    );

    // 2. 经 6dp 安全桥接走廊移入二级弹窗保持打开且无倒计时。
    let bridge = unbound_widgets::nested_hover_bridge_rect(kb_rect, opened.popover_rect);
    assert!(!bridge.is_empty(), "bridge corridor rect must be non-empty");
    rt.pointer_move(bridge.center());
    let on_bridge = rt
        .context_menu_hover_popover(FOOTER_MENU_KEY)
        .expect("hover state on bridge");
    assert!(on_bridge.open, "bridge corridor must keep popover open");
    assert_eq!(
        on_bridge.close_deadline_ms, None,
        "bridge corridor must not schedule grace close"
    );

    rt.pointer_move(opened.popover_rect.center());
    let on_popover = rt
        .context_menu_hover_popover(FOOTER_MENU_KEY)
        .expect("hover state on popover");
    assert!(on_popover.open);
    assert_eq!(on_popover.close_deadline_ms, None);

    // 3. 点击二级弹窗内部、6dp 桥接走廊、页脚键盘图标与页脚底栏空白处：均不关闭菜单也不激活任何菜单项。
    for pt in [
        opened.popover_rect.center(),
        bridge.center(),
        kb_rect.center(),
        Vec2::new(footer_rect.origin.x + 12.0, footer_rect.center().y),
    ] {
        rt.pointer_move(pt);
        rt.pointer_down(pt, PointerButton::Left);
        rt.pointer_up(pt, PointerButton::Left);
        rt.frame(1.0 / 60.0);
        assert!(
            rt.state().service.is_open() && rt.overlays().stack().contains(FOOTER_MENU_KEY),
            "clicking footer or shortcut popover must not dismiss root context menu"
        );
        assert_eq!(
            rt.state().activated_count,
            0,
            "clicking footer or shortcut popover must not activate any menu item"
        );
        assert_eq!(
            rt.state().bg_clicks,
            0,
            "clicking footer or shortcut popover must not leak to background"
        );
    }

    // 4. 指针移出安全区后进入 120ms 宽限期，next_wake_in 返回有效唤醒间隔，到期后自动关闭弹窗。
    rt.pointer_move(kb_rect.center());
    rt.frame(1.0 / 60.0);
    assert!(
        rt.context_menu_hover_popover(FOOTER_MENU_KEY)
            .expect("open")
            .open
    );

    rt.pointer_move(Vec2::new(20.0, 20.0));
    let grace = rt
        .context_menu_hover_popover(FOOTER_MENU_KEY)
        .expect("grace state");
    assert!(grace.open, "popover must stay open during 120ms grace");
    assert!(
        grace.close_deadline_ms.is_some(),
        "leaving safe zone must schedule close deadline"
    );
    let wake = rt
        .next_wake_in()
        .expect("next_wake_in must report grace deadline");
    assert!(
        wake <= std::time::Duration::from_millis(
            unbound_widgets::DEFAULT_NESTED_HOVER_GRACE_MS + 16
        ),
        "wake interval must stay within 120ms grace window, got {wake:?}"
    );

    // 推进时钟跨过 120ms 宽限期，验证轮询自动关闭弹窗且根菜单保持打开。
    let _ = rt.tick_with_clock(0.016, 0.30);
    rt.frame(0.0);
    let after_grace = rt
        .context_menu_hover_popover(FOOTER_MENU_KEY)
        .expect("state after grace");
    assert!(
        !after_grace.open,
        "popover must close once 120ms grace expires"
    );
    assert!(
        rt.state().service.is_open(),
        "grace timeout must keep root context menu open"
    );
}

#[test]
fn context_menu_footer_hover_collapses_submenu_and_escape_closes_all() {
    let mut rt = AppRuntime::new(
        FooterMenuApp::new(Vec2::new(260.0, 140.0)),
        Vec2::new(900.0, 640.0),
    );
    rt.frame(0.0);

    let desc = rt
        .context_menu_desc(FOOTER_MENU_KEY)
        .expect("root desc")
        .clone();
    let kb_rect = desc.footer_keyboard_rect().expect("kb rect");

    // 1. 悬停带级联子菜单的第 1 项，展开子菜单并确认子菜单永不带页脚。
    rt.pointer_move(desc.item_rect(1).center());
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.context_menu_open_submenu_path(FOOTER_MENU_KEY),
        Some(&[1usize][..]),
        "hovering submenu row must open cascading submenu"
    );
    assert_eq!(rt.context_menu_level_rects(FOOTER_MENU_KEY).len(), 2);

    // 2. 悬停页脚键盘图标展开快捷键弹窗，同时主动折叠已展开的级联子菜单。
    rt.pointer_move(kb_rect.center());
    rt.frame(1.0 / 60.0);
    assert!(
        rt.context_menu_hover_popover(FOOTER_MENU_KEY)
            .is_some_and(|st| st.open),
        "hovering keyboard icon must open shortcut popover"
    );
    assert_eq!(
        rt.context_menu_open_submenu_path(FOOTER_MENU_KEY),
        Some(&[][..]),
        "opening footer shortcut popover must collapse cascading submenu"
    );
    assert_eq!(rt.context_menu_level_rects(FOOTER_MENU_KEY).len(), 1);

    // 3. 按一次 Escape 同时关闭根菜单与二级悬停弹窗，且零孤儿状态残留。
    let _ = rt.key(
        unbound_app::AppKey::Escape,
        true,
        unbound_app::Modifiers::default(),
    );
    rt.frame(1.0 / 60.0);
    assert!(
        !rt.state().service.is_open(),
        "single Esc must dismiss root menu even when shortcut popover is open"
    );
    assert!(!rt.overlays().stack().contains(FOOTER_MENU_KEY));
    assert_eq!(
        rt.context_menu_hover_popover_count(),
        0,
        "dismissing menu via Esc must leave zero orphan hover popovers"
    );
}

#[test]
fn context_menu_footer_cleanup_on_click_outside_activation_and_replace() {
    // 1. 点击外部关闭清理。
    let mut rt = AppRuntime::new(
        FooterMenuApp::new(Vec2::new(260.0, 140.0)),
        Vec2::new(900.0, 640.0),
    );
    rt.frame(0.0);
    let kb_rect = rt
        .context_menu_desc(FOOTER_MENU_KEY)
        .expect("desc")
        .footer_keyboard_rect()
        .expect("kb");
    rt.pointer_move(kb_rect.center());
    rt.frame(1.0 / 60.0);
    assert!(
        rt.context_menu_hover_popover(FOOTER_MENU_KEY)
            .is_some_and(|s| s.open)
    );

    let outside = Vec2::new(10.0, 10.0);
    rt.pointer_move(outside);
    rt.pointer_down(outside, PointerButton::Left);
    rt.pointer_up(outside, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    assert!(!rt.state().service.is_open());
    assert_eq!(
        rt.context_menu_hover_popover_count(),
        0,
        "click-outside dismiss must clear hover popover state"
    );

    // 2. 激活普通叶子项关闭清理。
    let mut rt_act = AppRuntime::new(
        FooterMenuApp::new(Vec2::new(260.0, 140.0)),
        Vec2::new(900.0, 640.0),
    );
    rt_act.frame(0.0);
    let desc = rt_act
        .context_menu_desc(FOOTER_MENU_KEY)
        .expect("activation desc")
        .clone();
    rt_act.pointer_move(desc.footer_keyboard_rect().expect("kb").center());
    rt_act.frame(1.0 / 60.0);
    assert!(
        rt_act
            .context_menu_hover_popover(FOOTER_MENU_KEY)
            .is_some_and(|s| s.open)
    );
    let leaf_pos = desc.item_rect(0).center();
    rt_act.pointer_move(leaf_pos);
    rt_act.pointer_down(leaf_pos, PointerButton::Left);
    rt_act.pointer_up(leaf_pos, PointerButton::Left);
    rt_act.frame(1.0 / 60.0);
    assert_eq!(rt_act.state().activated_count, 1);
    assert!(!rt_act.state().service.is_open());
    assert_eq!(
        rt_act.context_menu_hover_popover_count(),
        0,
        "activating leaf item must clear hover popover state"
    );

    // 3. 同键会话替换（Replaced）时必须重置旧悬停弹窗状态。
    let mut rt_rep = AppRuntime::new(
        FooterMenuApp::new(Vec2::new(260.0, 140.0)),
        Vec2::new(900.0, 640.0),
    );
    rt_rep.frame(0.0);
    let kb_rect = rt_rep
        .context_menu_desc(FOOTER_MENU_KEY)
        .expect("replace desc")
        .footer_keyboard_rect()
        .expect("kb");
    rt_rep.pointer_move(kb_rect.center());
    rt_rep.frame(1.0 / 60.0);
    assert!(
        rt_rep
            .context_menu_hover_popover(FOOTER_MENU_KEY)
            .is_some_and(|s| s.open)
    );
    let _ = rt_rep.text("__replace__");
    rt_rep.frame(1.0 / 60.0);
    assert_eq!(
        rt_rep.context_menu_hover_popover_count(),
        0,
        "replacing with footer-less session must clear previous hover popover"
    );

    // 4. 宿主卸载（HostGone，不再声明菜单）时必须清理悬停弹窗状态，零孤儿残留。
    let mut rt_gone = AppRuntime::new(
        FooterMenuApp::new(Vec2::new(260.0, 140.0)),
        Vec2::new(900.0, 640.0),
    );
    rt_gone.frame(0.0);
    let kb_rect = rt_gone
        .context_menu_desc(FOOTER_MENU_KEY)
        .expect("host-gone desc")
        .footer_keyboard_rect()
        .expect("kb");
    rt_gone.pointer_move(kb_rect.center());
    rt_gone.frame(1.0 / 60.0);
    assert!(
        rt_gone
            .context_menu_hover_popover(FOOTER_MENU_KEY)
            .is_some_and(|s| s.open),
        "popover must be open before host unmount"
    );
    let _ = rt_gone.text("__unmount_host__");
    rt_gone.frame(1.0 / 60.0);
    assert_eq!(
        rt_gone.context_menu_hover_popover_count(),
        0,
        "unmounting context menu host (HostGone) must leave zero orphan hover popovers"
    );
}

#[test]
fn context_menu_devtools_inspect_rebalance_preserves_footer_min_height() {
    let mut rt = AppRuntime::new(
        FooterMenuApp::new(Vec2::new(240.0, 90.0)),
        Vec2::new(640.0, 210.0),
    );
    rt.set_devtools_policy(unbound_devtools::DevToolsPolicy::Enabled);
    rt.frame(0.0);

    let desc = rt
        .context_menu_desc(FOOTER_MENU_KEY)
        .expect("resolved desc with DevTools Inspect Element");
    assert!(
        desc.items.iter().any(|item| {
            item.id
                .as_ref()
                .is_some_and(|id| id.as_str() == unbound_devtools::DEVTOOLS_INSPECT_CONTEXT_MENU_ID)
        }),
        "DevTools must inject Inspect Element item"
    );
    let expected_min_h =
        (CONTEXT_MENU_ITEM_HEIGHT * 3.0 + 8.0 + desc.footer_height()).min(desc.content_height());
    assert!(
        desc.rect.height() >= expected_min_h - 0.5,
        "rebalanced height {} must preserve footer_height() in min_h ({expected_min_h})",
        desc.rect.height()
    );
    let footer_rect = desc.footer_rect().expect("footer rect after rebalance");
    assert!(
        footer_rect.max().y <= desc.rect.max().y + 0.5,
        "footer rect must fit inside rebalanced menu rect"
    );
}

#[test]
fn context_menu_tail_system_group_order_and_policy_dedup() {
    // 1. FollowDevTools + Enabled：尾部顺序必须是 [separator] -> builtin.copy_screenshot -> devtools.inspect_element，
    //    且不向业务自定义菜单自动注入 builtin.copy_text。
    let mut rt = AppRuntime::new(
        FooterMenuApp::new(Vec2::new(240.0, 90.0)),
        Vec2::new(640.0, 320.0),
    );
    rt.set_devtools_policy(unbound_devtools::DevToolsPolicy::Enabled);
    rt.set_context_menu_screenshot_policy(unbound_app::ContextMenuScreenshotPolicy::FollowDevTools);
    rt.frame(0.0);

    let desc = rt
        .context_menu_desc(FOOTER_MENU_KEY)
        .expect("resolved desc with tail system group");
    let copy_text_count = desc
        .items
        .iter()
        .filter(|i| {
            i.id.as_ref()
                .is_some_and(|id| id.as_str() == "builtin.copy_text")
        })
        .count();
    assert_eq!(
        copy_text_count, 0,
        "business menu must not receive builtin.copy_text"
    );

    let screenshot_idx = desc
        .items
        .iter()
        .position(|i| {
            i.id.as_ref()
                .is_some_and(|id| id.as_str() == unbound_devtools::BUILTIN_COPY_SCREENSHOT_MENU_ID)
        })
        .expect("tail screenshot item present");
    let inspect_idx = desc
        .items
        .iter()
        .position(|i| {
            i.id.as_ref()
                .is_some_and(|id| id.as_str() == unbound_devtools::DEVTOOLS_INSPECT_CONTEXT_MENU_ID)
        })
        .expect("tail inspect item present");
    assert_eq!(inspect_idx, screenshot_idx + 1);
    assert!(desc.items[screenshot_idx - 1].is_separator());

    // 2. FollowDevTools + HotkeyOnly：两者均不注入。
    rt.set_devtools_policy(unbound_devtools::DevToolsPolicy::HotkeyOnly);
    rt.frame(0.0);
    let desc_hk = rt
        .context_menu_desc(FOOTER_MENU_KEY)
        .expect("resolved desc in HotkeyOnly");
    assert!(!desc_hk.items.iter().any(|i| {
        i.id.as_ref().is_some_and(|id| {
            id.as_str() == unbound_devtools::BUILTIN_COPY_SCREENSHOT_MENU_ID
                || id.as_str() == unbound_devtools::DEVTOOLS_INSPECT_CONTEXT_MENU_ID
        })
    }));

    // 3. Always + HotkeyOnly：仅注入 builtin.copy_screenshot。
    rt.set_context_menu_screenshot_policy(unbound_app::ContextMenuScreenshotPolicy::Always);
    rt.frame(0.0);
    let desc_always = rt
        .context_menu_desc(FOOTER_MENU_KEY)
        .expect("resolved desc in Always + HotkeyOnly");
    assert!(desc_always.items.iter().any(|i| {
        i.id.as_ref()
            .is_some_and(|id| id.as_str() == unbound_devtools::BUILTIN_COPY_SCREENSHOT_MENU_ID)
    }));
    assert!(!desc_always.items.iter().any(|i| {
        i.id.as_ref()
            .is_some_and(|id| id.as_str() == unbound_devtools::DEVTOOLS_INSPECT_CONTEXT_MENU_ID)
    }));
}
