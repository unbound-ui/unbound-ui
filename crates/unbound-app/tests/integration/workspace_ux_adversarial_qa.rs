//! L2 端到端对抗式 UX 质检套件（反作弊铁律：100% 穿透 `WorkspaceWindowShell` + `AppRuntime`
//! + `WorkspaceDelegate` + `MultiWindowCoordinator` / `VirtualDesktopHarness` 真实事件与渲染链路）。
//!
//! 严禁绕过 `WorkspaceWindowShell` 手工调用 `coord.begin_tab_drag` / `coord.update_tab_drag`
//! 伪造通过结果；所有断言均由真实指针坐标、点击、拖拽、滚轮、按键与失焦事件驱动。

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use rustc_hash::{FxHashMap, FxHashSet};
use unbound_abi::{Dim, NodeFlags, RawNodeDesc};
use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, DragCancelReason, DragUpgradeMode,
    EventOutcome, GhostPurpose, LivePreviewRenderMode, MAX_TEAR_OUT_WORK_AREA_RATIO,
    MIN_TEAR_OUT_PREVIEW_SIZE, Modifiers, MultiWindowCoordinator, TabDragPhase,
    TearOutFrameSnapshot, ViewBuilder, WORKSPACE_SHELL_BASE_KEY, WatchdogTickInput,
    WatchdogVerdict, WindowCommand, WorkspaceContentRenderContext, WorkspaceDelegate,
    WorkspaceShellConfig, WorkspaceTabMeta, WorkspaceWindowShell, mix_key,
};
use unbound_gpu::data::PrimType;
use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};
use unbound_platform::{WindowConfig, WindowId as PlatformWindowId};
use unbound_widgets::{
    DragFeedbackHudSpec, DragHudTone, TITLE_BAR_MAXIMIZE_ID, WORKSPACE_PINNED_TAB_WIDTH,
    WORKSPACE_TAB_MIN_WIDTH, WorkspaceZLayer, build_drag_hud_layout, format_unnamed_nested_title,
    workspace_tab_card_node, workspace_tab_close_node,
};
use unbound_workspace::{
    ActiveDragKind, BeforeCloseContext, CloseDecision, ContentId, DockCandidate, EscCancelStep,
    LastTabPolicy, LayoutNode, NodeId as WorkspaceNodeId, SlotId, SplitDirection, TabGroupNode,
    TabSlot, TabSlotKind, WindowId as WorkspaceWindowId, Workspace, WorkspaceLifecycleEvent,
    WorkspacePolicy,
};

type LifecycleLog = Arc<Mutex<Vec<WorkspaceLifecycleEvent>>>;
type ClonedPairsLog = Arc<Mutex<Vec<(ContentId, ContentId)>>>;
type DefaultCreatedLog = Arc<Mutex<Vec<ContentId>>>;

/// 全功能质检代理：支持自定义标题、单例集合、克隆记录、默认页生成记录、关闭拦截与生命周期日志。
struct QaDelegate {
    titles: FxHashMap<ContentId, String>,
    singletons: FxHashSet<ContentId>,
    next_default_id: u64,
    next_clone_id: u64,
    cancel_close_for: Option<ContentId>,
    lifecycle_events: LifecycleLog,
    cloned_pairs: ClonedPairsLog,
    created_defaults: DefaultCreatedLog,
}

impl QaDelegate {
    fn new(
        lifecycle_events: LifecycleLog,
        cloned_pairs: ClonedPairsLog,
        created_defaults: DefaultCreatedLog,
    ) -> Self {
        Self {
            titles: FxHashMap::default(),
            singletons: FxHashSet::default(),
            next_default_id: 9000,
            next_clone_id: 5000,
            cancel_close_for: None,
            lifecycle_events,
            cloned_pairs,
            created_defaults,
        }
    }

    fn set_title(&mut self, cid: ContentId, title: impl Into<String>) {
        self.titles.insert(cid, title.into());
    }

    fn mark_singleton(&mut self, cid: ContentId) {
        self.singletons.insert(cid);
    }
}

impl WorkspaceDelegate for QaDelegate {
    fn tab_meta(&self, content_id: ContentId) -> WorkspaceTabMeta {
        let title = self
            .titles
            .get(&content_id)
            .cloned()
            .unwrap_or_else(|| format!("Doc {}", content_id.raw()));
        WorkspaceTabMeta::new(title)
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

    fn is_singleton(&self, content_id: ContentId) -> bool {
        self.singletons.contains(&content_id)
    }

    fn singleton_key(&self, content_id: ContentId) -> Option<String> {
        self.singletons
            .contains(&content_id)
            .then(|| format!("singleton:{}", content_id.raw()))
    }

    fn clone_content(&mut self, content_id: ContentId) -> Option<ContentId> {
        if self.singletons.contains(&content_id) {
            return None;
        }
        self.next_clone_id += 1;
        let cloned = ContentId::new(self.next_clone_id);
        self.cloned_pairs
            .lock()
            .expect("cloned_pairs lock")
            .push((content_id, cloned));
        Some(cloned)
    }

    fn create_default_content(&mut self) -> Option<ContentId> {
        self.next_default_id += 1;
        let created = ContentId::new(self.next_default_id);
        self.created_defaults
            .lock()
            .expect("created_defaults lock")
            .push(created);
        Some(created)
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
            .expect("lifecycle lock")
            .push(event.clone());
    }
}

/// 真实外壳宿主应用：完整经由 `AppRuntime::frame` 驱动 `WorkspaceWindowShell` 事件与渲染。
struct QaShellApp {
    shell: RefCell<WorkspaceWindowShell>,
    delegate: RefCell<QaDelegate>,
    last_esc_step: Cell<Option<EscCancelStep>>,
}

struct QaHandles {
    lifecycle: LifecycleLog,
    cloned: ClonedPairsLog,
    defaults: DefaultCreatedLog,
}

impl QaShellApp {
    fn new(workspace: Workspace, config: WorkspaceShellConfig) -> (Self, QaHandles) {
        let lifecycle = Arc::new(Mutex::new(Vec::new()));
        let cloned = Arc::new(Mutex::new(Vec::new()));
        let defaults = Arc::new(Mutex::new(Vec::new()));
        let app = Self {
            shell: RefCell::new(WorkspaceWindowShell::new(workspace, config)),
            delegate: RefCell::new(QaDelegate::new(
                Arc::clone(&lifecycle),
                Arc::clone(&cloned),
                Arc::clone(&defaults),
            )),
            last_esc_step: Cell::new(None),
        };
        (
            app,
            QaHandles {
                lifecycle,
                cloned,
                defaults,
            },
        )
    }
}

impl Application for QaShellApp {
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

/// 供 `MultiWindowCoordinator` 幽灵窗/看门狗验证使用的轻量空宿主。
struct EmptyHostApp;

impl Application for EmptyHostApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::default()
    }

    fn view(&mut self, _state: &Self::State, _ui: &mut ViewBuilder<'_>) {}
}

/// 构造包含指定内容列表的顶层单组工作区。
fn make_workspace(
    win_id: u64,
    is_main: bool,
    contents: &[u64],
    policy: WorkspacePolicy,
) -> (Workspace, WorkspaceNodeId, Vec<SlotId>) {
    let mut ws = Workspace::new(
        WorkspaceWindowId::new(win_id),
        is_main,
        ContentId::new(contents[0]),
        policy,
    );
    let gid = ws.focused_group_id();
    let first = ws.root().find_group(gid).expect("root group").slots[0].id;
    let mut slots = vec![first];
    for &cid in &contents[1..] {
        let sid = ws
            .add_tab(gid, ContentId::new(cid), false)
            .expect("add tab");
        slots.push(sid);
    }
    ws.activate_tab(gid, slots[0]).expect("activate first");
    (ws, gid, slots)
}

/// 从真实渲染场景 `SceneCollector::regions` 定位任意子热区（融合/内嵌标签卡、`×` 关闭钮均适用）。
fn hit_region_rect(rt: &AppRuntime<QaShellApp>, node_key: u64) -> Option<Rect> {
    rt.router()
        .regions()
        .iter()
        .find(|r| r.node == node_key)
        .map(|r| r.bounds)
}

/// 获取指定标签卡片的安全起拖主体坐标（严格避开右侧 `×` 关闭钮热区）。
fn tab_body_point(rt: &AppRuntime<QaShellApp>, group_id: WorkspaceNodeId, slot_id: SlotId) -> Vec2 {
    let group_key = rt.app().shell.borrow().group_node_key(group_id);
    let card_key = workspace_tab_card_node(group_key, slot_id.raw());
    let card = hit_region_rect(rt, card_key).expect("tab card hit region must exist");
    Vec2::new(
        card.origin.x + (card.width() * 0.32).clamp(8.0, 24.0),
        card.center().y,
    )
}

/// 获取指定标签的 `×` 关闭钮中心坐标。
fn tab_close_center(
    rt: &AppRuntime<QaShellApp>,
    group_id: WorkspaceNodeId,
    slot_id: SlotId,
) -> Vec2 {
    let group_key = rt.app().shell.borrow().group_node_key(group_id);
    let close_key = workspace_tab_close_node(group_key, slot_id.raw());
    hit_region_rect(rt, close_key)
        .expect("tab close button hit region must exist")
        .center()
}

/// 经真实指针事件执行单击。
fn real_click(rt: &mut AppRuntime<QaShellApp>, pos: Vec2) {
    rt.pointer_move(pos);
    rt.pointer_down(pos, PointerButton::Left);
    rt.pointer_up(pos, PointerButton::Left);
    rt.frame(1.0 / 60.0);
}

/// 经真实指针事件起拖标签并分两步平滑移动至目标点（不松手，便于中途断言 HUD/预览/修饰键）。
fn real_drag_to(rt: &mut AppRuntime<QaShellApp>, start: Vec2, target: Vec2) {
    rt.pointer_move(start);
    rt.pointer_down(start, PointerButton::Left);
    let mid = Vec2::new(start.x + 12.0, start.y + 4.0);
    rt.pointer_move(mid);
    rt.pointer_move(target);
    rt.frame(1.0 / 60.0);
}

/// 判断图元包围盒是否与给定矩形相交。
fn prim_overlaps_rect(prim: &unbound_gpu::data::GpuPrimitiveInstance, rect: Rect) -> bool {
    let px0 = prim.local_pos[0];
    let py0 = prim.local_pos[1];
    let px1 = px0 + prim.size[0];
    let py1 = py0 + prim.size[1];
    px1 >= rect.origin.x && px0 <= rect.max().x && py1 >= rect.origin.y && py0 <= rect.max().y
}

/// 构造非纯色棋盘格 RGBA8 帧快照。
fn make_checkerboard_snapshot(width: u32, height: u32) -> TearOutFrameSnapshot {
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let dark = ((x / 4) + (y / 4)) % 2 == 0;
            if dark {
                rgba.extend_from_slice(&[28, 42, 68, 255]);
            } else {
                rgba.extend_from_slice(&[220, 148, 64, 255]);
            }
        }
    }
    TearOutFrameSnapshot::new(width, height, rgba).expect("valid checkerboard snapshot")
}

/// 构造用于验证幽灵窗与看门狗的无头 `MultiWindowCoordinator`。
fn make_headless_multi_window() -> (MultiWindowCoordinator<EmptyHostApp>, PlatformWindowId) {
    let primary_cfg = WindowConfig {
        title: "Main".to_owned(),
        width: 1000,
        height: 600,
        ..WindowConfig::default()
    };
    let mut mw = MultiWindowCoordinator::new(
        primary_cfg.clone(),
        |_: PlatformWindowId, _: &WindowConfig| EmptyHostApp,
    );
    let main_id = PlatformWindowId(1);
    mw.register_headless_window(main_id, primary_cfg);
    (mw, main_id)
}

/// 从 `DragFeedbackHudSpec::TabDrag` 的面包屑字符串中解析当前高亮层索引（`[Segment]`）。
fn active_breadcrumb_index(spec: &DragFeedbackHudSpec) -> Option<usize> {
    match spec {
        DragFeedbackHudSpec::TabDrag {
            hierarchy_breadcrumb,
            ..
        } => hierarchy_breadcrumb
            .iter()
            .position(|seg| seg.starts_with('[') && seg.ends_with(']')),
        _ => None,
    }
}

// ============================================================================
// 用例 1：关闭按钮视觉 `×` 交叉描边 + 嵌套内关闭自动拆包坍缩 + LastTabPolicy 双策略
// ============================================================================
#[test]
fn qa_01_close_glyph_cross_strokes_nested_close_unwrap_and_last_tab_policies() {
    // 1. 构造「顶层仅 1 个未命名嵌套工作台（内含 3 个 Tab）」工作区。
    let root_gid = WorkspaceNodeId::new(1);
    let inner_gid = WorkspaceNodeId::new(2);
    let inner_s1 = SlotId::new(11);
    let inner_s2 = SlotId::new(12);
    let inner_s3 = SlotId::new(13);
    let outer_nested_slot = SlotId::new(10);

    let inner_tree = LayoutNode::TabGroup(TabGroupNode::new(
        inner_gid,
        vec![
            TabSlot::page(inner_s1, ContentId::new(101)),
            TabSlot::page(inner_s2, ContentId::new(102)),
            TabSlot::page(inner_s3, ContentId::new(103)),
        ],
    ));
    let root_tree = LayoutNode::TabGroup(TabGroupNode::new(
        root_gid,
        vec![TabSlot::nested(outer_nested_slot, inner_tree, None)],
    ));

    let policy = WorkspacePolicy {
        main_window_last_tab_policy: LastTabPolicy::PreventClose,
        auto_unwrap_single_nested: true,
        ..WorkspacePolicy::default()
    };
    let ws = Workspace::from_tree(WorkspaceWindowId::new(1), true, root_tree, policy)
        .expect("build sole nested workspace");

    let (app, handles) = QaShellApp::new(ws, WorkspaceShellConfig::default());
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 640.0));
    rt.frame(0.0);

    // 2. 断言关闭热区内真实输出了 `×` 双交叉 `PrimType::Curve` 描边（绝非空框）。
    let inner_group_key = rt.app().shell.borrow().group_node_key(inner_gid);
    let inner_close3_rect = hit_region_rect(
        &rt,
        workspace_tab_close_node(inner_group_key, inner_s3.raw()),
    )
    .expect("inner tab 3 close rect must exist");
    let cross_strokes: Vec<_> = rt
        .scene()
        .primitives
        .iter()
        .filter(|p| p.prim_type() == PrimType::Curve && prim_overlaps_rect(p, inner_close3_rect))
        .collect();
    assert!(
        cross_strokes.len() >= 2,
        "close button must emit >= 2 crossing Curve strokes for '×', found {}",
        cross_strokes.len()
    );
    for stroke in &cross_strokes {
        assert!(
            (stroke.extra_payload_idx as usize) < rt.scene().payloads.len(),
            "curve stroke payload index must point to a valid curve payload"
        );
    }

    // 3. 真实指针点击内层第 3 个 Tab 的 `×` 关闭钮 -> 内层剩余 2 个 Tab。
    real_click(&mut rt, inner_close3_rect.center());
    assert_eq!(
        rt.app().shell.borrow().workspace().total_leaf_tab_count(),
        2,
        "closing inner tab 3 must leave 2 inner tabs"
    );

    // 4. 再点击内层第 2 个 Tab 的 `×` 关闭钮 -> 仅剩 1 个未命名普通 Tab，自动拆包坍缩回顶层！
    let inner_close2_center = tab_close_center(&rt, inner_gid, inner_s2);
    real_click(&mut rt, inner_close2_center);
    {
        let shell = rt.app().shell.borrow();
        let ws_ref = shell.workspace();
        assert_eq!(ws_ref.total_leaf_tab_count(), 1);
        match ws_ref.root() {
            LayoutNode::TabGroup(g) => {
                assert_eq!(g.slots.len(), 1);
                assert!(
                    matches!(g.slots[0].kind, TabSlotKind::Page(cid) if cid == ContentId::new(101)),
                    "unnamed nested workbench reduced to 1 normal tab must auto-unwrap to top-level Page(101), got {:?}",
                    g.slots[0].kind
                );
            }
            other => panic!("expected top-level TabGroup after auto-unwrap, got {other:?}"),
        }
    }

    // 5. 最后剩全窗唯 1 Tab：先验证 `LastTabPolicy::PreventClose` 阻止关闭。
    let sole_group_id = rt
        .app()
        .shell
        .borrow()
        .workspace()
        .root()
        .first_group_id()
        .expect("sole group");
    let sole_slot_id = rt
        .app()
        .shell
        .borrow()
        .workspace()
        .root()
        .find_group(sole_group_id)
        .expect("group")
        .slots[0]
        .id;
    let sole_close_center = tab_close_center(&rt, sole_group_id, sole_slot_id);
    real_click(&mut rt, sole_close_center);
    assert_eq!(
        rt.app()
            .shell
            .borrow()
            .workspace()
            .root()
            .collect_content_ids(),
        vec![ContentId::new(101)],
        "PreventClose must keep the sole last tab alive"
    );

    // 6. 切换至 `LastTabPolicy::ReplaceWithDefault`：点击 `×` 必须调用 `delegate.create_default_content()` 而非硬编码 ID。
    rt.app()
        .shell
        .borrow_mut()
        .workspace_mut()
        .policy_mut()
        .main_window_last_tab_policy = LastTabPolicy::ReplaceWithDefault;
    let sole_close_center = tab_close_center(&rt, sole_group_id, sole_slot_id);
    real_click(&mut rt, sole_close_center);

    let created_defaults = handles.defaults.lock().expect("defaults lock").clone();
    assert_eq!(
        created_defaults.len(),
        1,
        "ReplaceWithDefault must invoke delegate.create_default_content() exactly once"
    );
    let expected_default = created_defaults[0];
    assert_eq!(
        rt.app()
            .shell
            .borrow()
            .workspace()
            .root()
            .collect_content_ids(),
        vec![expected_default],
        "sole tab must be replaced with delegate-generated default content id"
    );
}

// ============================================================================
// 用例 2：起拖即常驻按键引导 HUD（无需先按 Alt）+ 多层切层提示 + 全单例嵌套按 Ctrl 退化提示
// ============================================================================
#[test]
fn qa_02_persistent_drag_hud_key_hints_nested_step_hint_and_singleton_degrade() {
    let (mut ws, root_gid, slots) = make_workspace(1, true, &[10, 20], WorkspacePolicy::default());
    // 增加一个带分屏的嵌套工作台（提供多层嵌套区）以及一个全单例嵌套工作台。
    let (nested_multi_slot, inner_gid) = ws
        .create_nested_workbench(
            root_gid,
            vec![ContentId::new(100), ContentId::new(101)],
            Some("EditorBench".to_owned()),
        )
        .expect("create nested workbench");
    let _ = ws
        .split_group(inner_gid, SplitDirection::Right, ContentId::new(102))
        .expect("split inner");
    let (nested_singleton_slot, _) = ws
        .create_nested_workbench(
            root_gid,
            vec![ContentId::new(501), ContentId::new(502)],
            Some("SingletonBench".to_owned()),
        )
        .expect("create singleton nested workbench");
    ws.activate_tab(root_gid, nested_multi_slot)
        .expect("activate nested multi");

    let (app, _) = QaShellApp::new(ws, WorkspaceShellConfig::default());
    app.delegate
        .borrow_mut()
        .mark_singleton(ContentId::new(501));
    app.delegate
        .borrow_mut()
        .mark_singleton(ContentId::new(502));
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 640.0));
    rt.frame(0.0);

    // 1. 不按任何修饰键，真实指针起拖普通 Tab 0（停留在标签带附近）。
    let tab0_start = tab_body_point(&rt, root_gid, slots[0]);
    real_drag_to(
        &mut rt,
        tab0_start,
        Vec2::new(tab0_start.x + 18.0, tab0_start.y + 4.0),
    );
    {
        let shell = rt.app().shell.borrow();
        let hud = shell
            .active_drag_hud()
            .expect("DragFeedbackHud must be rendered immediately on drag start without Alt");
        match hud {
            DragFeedbackHudSpec::TabDrag { key_hints, .. } => {
                assert!(
                    key_hints.iter().any(|h| h.contains("Alt Nest")),
                    "expected 'Alt Nest' in key_hints, got {key_hints:?}"
                );
                assert!(
                    key_hints.iter().any(|h| h.contains("Ctrl Copy")),
                    "expected 'Ctrl Copy' in key_hints, got {key_hints:?}"
                );
                assert!(
                    key_hints.iter().any(|h| h.contains("Esc Cancel")),
                    "expected 'Esc Cancel' in key_hints, got {key_hints:?}"
                );
            }
            other => panic!("expected TabDrag HUD spec, got {other:?}"),
        }
    }
    // 验证 HUD 控件真实落入场景树并拥有正尺寸矩形。
    let hud_node_key = mix_key(WORKSPACE_SHELL_BASE_KEY, 0x4448_5544);
    let hud_rect = rt
        .widget_rect(hud_node_key)
        .expect("DragFeedbackHud widget must be mounted in rendered scene");
    assert!(hud_rect.width() > 40.0 && hud_rect.height() >= 32.0);

    // 2. 拖入多层嵌套区：动态追加 `Wheel/Arrows Level` 提示。
    rt.pointer_move(Vec2::new(320.0, 320.0));
    rt.frame(1.0 / 60.0);
    {
        let shell = rt.app().shell.borrow();
        let hud = shell.active_drag_hud().expect("HUD inside nested zone");
        match hud {
            DragFeedbackHudSpec::TabDrag { key_hints, .. } => {
                assert!(
                    key_hints.iter().any(|h| h.contains("Wheel/Arrows Level")),
                    "dragging over multi-level nested zone must append 'Wheel/Arrows Level', got {key_hints:?}"
                );
            }
            other => panic!("expected TabDrag HUD spec, got {other:?}"),
        }
    }
    rt.key(AppKey::Escape, true, Modifiers::default());
    rt.frame(1.0 / 60.0);

    // 3. 拖动全单例嵌套工作台并按住 `Ctrl`：HUD 显示「Singleton cannot copy」退化提示且不开启复制角标。
    let singleton_start = tab_body_point(&rt, root_gid, nested_singleton_slot);
    real_drag_to(&mut rt, singleton_start, Vec2::new(880.0, 320.0));
    rt.key(
        AppKey::Character('\0'),
        true,
        Modifiers {
            ctrl: true,
            ..Default::default()
        },
    );
    rt.frame(1.0 / 60.0);
    {
        let shell = rt.app().shell.borrow();
        let hud = shell
            .active_drag_hud()
            .expect("HUD during all-singleton nested Ctrl drag");
        match hud {
            DragFeedbackHudSpec::TabDrag {
                duplicate_copy,
                key_hints,
                ..
            } => {
                assert!(
                    !duplicate_copy,
                    "all-singleton nested workbench must degrade Ctrl copy to move"
                );
                assert!(
                    key_hints
                        .iter()
                        .any(|h| h.contains("Singleton cannot copy")),
                    "HUD must explain singleton copy degradation, got {key_hints:?}"
                );
            }
            other => panic!("expected TabDrag HUD spec, got {other:?}"),
        }
    }
    rt.key(AppKey::Escape, true, Modifiers::default());
    rt.frame(1.0 / 60.0);
}

// ============================================================================
// 用例 3：单 Tab 窗口 & 唯 1 嵌套工作台外层整壳拖出守卫（UpgradeToWindowMove）
// ============================================================================
#[test]
fn qa_03_single_tab_and_sole_nested_shell_tear_out_upgrades_to_window_move() {
    // Part A：窗口仅含 1 个普通 Tab -> 拖出窗外必须升级为 UpgradeToWindowMove。
    let (ws_single, gid, slots) = make_workspace(1, true, &[10], WorkspacePolicy::default());
    let (app, _) = QaShellApp::new(ws_single, WorkspaceShellConfig::default());
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
    rt.frame(0.0);

    let (mut mw, main_plat_id) = make_headless_multi_window();
    let start = tab_body_point(&rt, gid, slots[0]);
    let outside = Vec2::new(1240.0, 320.0);
    real_drag_to(&mut rt, start, outside);

    {
        let shell = rt.app().shell.borrow();
        let coord = shell.drag_coordinator().lock().expect("coord lock");
        assert!(
            matches!(
                coord.drag_upgrade_mode(),
                DragUpgradeMode::WindowMove { window_id, .. }
                    if window_id == WorkspaceWindowId::new(1)
            ),
            "single-tab drag outside bounds must trigger UpgradeToWindowMove, got {:?}",
            coord.drag_upgrade_mode()
        );
        assert_ne!(
            coord.ghost_directive().map(|g| g.purpose),
            Some(GhostPurpose::TearOutPreview),
            "single-tab drag must NEVER emit GhostPurpose::TearOutPreview"
        );
        coord.sync_ghost_to_multi_window(main_plat_id, &mut mw);
        assert!(
            mw.ghosts_by_purpose(GhostPurpose::TearOutPreview)
                .is_empty(),
            "MultiWindowCoordinator must never spawn TearOutPreview ghost for sole tab"
        );
    }

    rt.pointer_up(outside, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    {
        let mut shell = rt.app().shell.borrow_mut();
        assert!(
            shell.drain_pending_transfers().is_empty(),
            "sole-tab tear-out must NEVER emit TearOutNewWindow transfer"
        );
        let moves = shell.drain_pending_window_moves();
        assert_eq!(
            moves.len(),
            1,
            "sole-tab tear-out release must emit WindowMove command"
        );
        assert_eq!(
            shell.workspace().total_leaf_tab_count(),
            1,
            "sole-tab window move must never duplicate tabs"
        );
    }

    // Part B：窗口顶层仅 1 个嵌套工作台（内含 2 Tab），拖动其外层整壳越界 -> 同样升级为 UpgradeToWindowMove。
    let root_gid = WorkspaceNodeId::new(1);
    let inner_gid = WorkspaceNodeId::new(2);
    let outer_nested_slot = SlotId::new(10);
    let inner_tree = LayoutNode::TabGroup(TabGroupNode::new(
        inner_gid,
        vec![
            TabSlot::page(SlotId::new(11), ContentId::new(101)),
            TabSlot::page(SlotId::new(12), ContentId::new(102)),
        ],
    ));
    let root_tree = LayoutNode::TabGroup(TabGroupNode::new(
        root_gid,
        vec![TabSlot::nested(
            outer_nested_slot,
            inner_tree,
            Some("SoleBench".to_owned()),
        )],
    ));
    let ws_nested = Workspace::from_tree(
        WorkspaceWindowId::new(1),
        true,
        root_tree,
        WorkspacePolicy::default(),
    )
    .expect("sole nested workspace");
    let (app2, _) = QaShellApp::new(ws_nested, WorkspaceShellConfig::default());
    let mut rt2 = AppRuntime::new(app2, Vec2::new(1000.0, 600.0));
    rt2.frame(0.0);

    let outer_start = tab_body_point(&rt2, root_gid, outer_nested_slot);
    real_drag_to(&mut rt2, outer_start, outside);
    {
        let shell = rt2.app().shell.borrow();
        let coord = shell.drag_coordinator().lock().expect("coord lock");
        assert!(
            matches!(
                coord.drag_upgrade_mode(),
                DragUpgradeMode::WindowMove { .. }
            ),
            "dragging sole top-level nested shell outside window must upgrade to WindowMove"
        );
        assert_ne!(
            coord.ghost_directive().map(|g| g.purpose),
            Some(GhostPurpose::TearOutPreview)
        );
    }
    rt2.pointer_up(outside, PointerButton::Left);
    rt2.frame(1.0 / 60.0);
    {
        let mut shell = rt2.app().shell.borrow_mut();
        assert!(shell.drain_pending_transfers().is_empty());
        assert_eq!(shell.drain_pending_window_moves().len(), 1);
        assert_eq!(shell.workspace().total_leaf_tab_count(), 2);
    }
}

// ============================================================================
// 用例 4：嵌套内层 Tab 拖出 & 整棵嵌套工作台拖出自动拆壳 + 1:1 比例尺寸钳制
// ============================================================================
#[test]
fn qa_04_nested_inner_tab_tear_out_and_whole_nested_auto_unwrap_with_proportional_bounds() {
    // Part A：顶层仅 1 个嵌套工作台（内含 3 Tab）-> 拖出其中 1 个内部 Tab 到窗外 -> 允许撕出为单 Tab 副窗。
    let root_gid = WorkspaceNodeId::new(1);
    let inner_gid = WorkspaceNodeId::new(2);
    let inner_s1 = SlotId::new(11);
    let inner_s2 = SlotId::new(12);
    let inner_s3 = SlotId::new(13);
    let inner_tree = LayoutNode::TabGroup(TabGroupNode::new(
        inner_gid,
        vec![
            TabSlot::page(inner_s1, ContentId::new(11)),
            TabSlot::page(inner_s2, ContentId::new(12)),
            TabSlot::page(inner_s3, ContentId::new(13)),
        ],
    ));
    let root_tree = LayoutNode::TabGroup(TabGroupNode::new(
        root_gid,
        vec![TabSlot::nested(
            SlotId::new(10),
            inner_tree,
            Some("NestedHost".to_owned()),
        )],
    ));
    let ws = Workspace::from_tree(
        WorkspaceWindowId::new(1),
        true,
        root_tree,
        WorkspacePolicy::default(),
    )
    .expect("workspace");
    let (app, _) = QaShellApp::new(ws, WorkspaceShellConfig::default());
    app.shell
        .borrow()
        .drag_coordinator()
        .lock()
        .expect("coord")
        .set_monitor_bounds(vec![Rect::new(0.0, 0.0, 1920.0, 1080.0)]);
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 640.0));
    rt.frame(0.0);

    let inner_start = tab_body_point(&rt, inner_gid, inner_s2);
    let outside = Vec2::new(1240.0, 320.0);
    real_drag_to(&mut rt, inner_start, outside);
    {
        let shell = rt.app().shell.borrow();
        let coord = shell.drag_coordinator().lock().expect("coord");
        assert_eq!(
            coord.drag_upgrade_mode(),
            DragUpgradeMode::None,
            "tearing out an inner tab from a multi-tab sole nested workbench must be allowed"
        );
        assert!(matches!(
            coord.current_tab_phase(),
            Some(TabDragPhase::TearOutPreview { .. })
        ));
    }
    rt.pointer_up(outside, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    let transfers = rt.app().shell.borrow_mut().drain_pending_transfers();
    assert_eq!(transfers.len(), 1);
    let req = &transfers[0];
    assert_eq!(req.candidate, DockCandidate::TearOut);
    assert_eq!(req.slot_id, inner_s2);
    let (detached_inner, _, _) = rt
        .app()
        .shell
        .borrow_mut()
        .workspace_mut()
        .detach_tab_for_transfer(req.slot_id)
        .expect("detach inner tab");
    let sec_ws_inner = Workspace::from_detached_slot(
        WorkspaceWindowId::new(2),
        detached_inner,
        WorkspacePolicy::default(),
    )
    .expect("from_detached_slot inner");
    assert_eq!(sec_ws_inner.total_leaf_tab_count(), 1);
    assert_eq!(
        sec_ws_inner.root().collect_content_ids(),
        vec![ContentId::new(12)]
    );

    // Part B：拖出整棵嵌套工作台（内含分屏/多 Tab）-> from_detached_slot 自动拆去外层嵌套壳，
    // 且 TearOutPreview 与新副窗尺寸 1:1 相等并满足 480×360 下限与工作区 90% 上限。
    let (mut ws2, root_gid2, _) = make_workspace(1, true, &[1], WorkspacePolicy::default());
    let (nested_slot2, inner_gid2) = ws2
        .create_nested_workbench(
            root_gid2,
            vec![ContentId::new(21), ContentId::new(22)],
            Some("SplitNested".to_owned()),
        )
        .expect("create nested");
    let _ = ws2
        .split_group(inner_gid2, SplitDirection::Right, ContentId::new(23))
        .expect("split nested inner");
    ws2.activate_tab(root_gid2, nested_slot2)
        .expect("activate nested");

    let (app2, _) = QaShellApp::new(ws2, WorkspaceShellConfig::default());
    app2.shell
        .borrow()
        .drag_coordinator()
        .lock()
        .expect("coord")
        .set_monitor_bounds(vec![Rect::new(0.0, 0.0, 1920.0, 1080.0)]);
    let mut rt2 = AppRuntime::new(app2, Vec2::new(1000.0, 640.0));
    rt2.frame(0.0);

    let nested_start = tab_body_point(&rt2, root_gid2, nested_slot2);
    real_drag_to(&mut rt2, nested_start, outside);
    let preview_rect = {
        let shell = rt2.app().shell.borrow();
        let coord = shell.drag_coordinator().lock().expect("coord");
        match coord.current_tab_phase() {
            Some(TabDragPhase::TearOutPreview { outline_rect }) => *outline_rect,
            other => panic!("expected TearOutPreview phase, got {other:?}"),
        }
    };
    assert!(preview_rect.width >= MIN_TEAR_OUT_PREVIEW_SIZE.0 - 1e-3);
    assert!(preview_rect.height >= MIN_TEAR_OUT_PREVIEW_SIZE.1 - 1e-3);
    assert!(preview_rect.width <= 1920.0 * MAX_TEAR_OUT_WORK_AREA_RATIO + 1e-3);
    assert!(preview_rect.height <= 1080.0 * MAX_TEAR_OUT_WORK_AREA_RATIO + 1e-3);

    rt2.pointer_up(outside, PointerButton::Left);
    rt2.frame(1.0 / 60.0);
    let transfers2 = rt2.app().shell.borrow_mut().drain_pending_transfers();
    assert_eq!(transfers2.len(), 1);
    let req2 = &transfers2[0];
    let desired = req2
        .desired_window_bounds
        .expect("desired_window_bounds must be present");
    assert!(
        (desired.width - preview_rect.width).abs() < 1e-3
            && (desired.height - preview_rect.height).abs() < 1e-3,
        "TearOutPreview ({preview_rect:?}) and new secondary window ({desired:?}) must match 1:1"
    );

    let (detached_nested, _, _) = rt2
        .app()
        .shell
        .borrow_mut()
        .workspace_mut()
        .detach_tab_for_transfer(req2.slot_id)
        .expect("detach nested slot");
    assert_eq!(
        req2.content_ids.len(),
        3,
        "SlotTransferRequest must recursively collect all nested leaf content IDs"
    );
    let unwrapped_ws = Workspace::from_detached_slot(
        WorkspaceWindowId::new(3),
        detached_nested,
        WorkspacePolicy::default(),
    )
    .expect("from_detached_slot nested");
    assert!(
        matches!(unwrapped_ws.root(), LayoutNode::Split(_)),
        "tearing out whole nested workbench must unwrap outer shell so root is the inner Split"
    );
    assert_eq!(unwrapped_ws.total_leaf_tab_count(), 3);

    // Part C：极端尺寸钳制验证（窄分屏源视口 < 480×360 触发下限；大窗配小屏触发 90% 工作区上限）。
    let (mut ws_narrow, g1, _) = make_workspace(1, true, &[1, 2], WorkspacePolicy::default());
    let (g2, _, _) = ws_narrow
        .split_group(g1, SplitDirection::Right, ContentId::new(3))
        .expect("split 2");
    let _ = ws_narrow
        .split_group(g2, SplitDirection::Right, ContentId::new(4))
        .expect("split 3");
    let narrow_slot = ws_narrow.root().find_group(g1).expect("g1").slots[0].id;
    let (app_narrow, _) = QaShellApp::new(ws_narrow, WorkspaceShellConfig::default());
    app_narrow
        .shell
        .borrow()
        .drag_coordinator()
        .lock()
        .expect("coord")
        .set_monitor_bounds(vec![Rect::new(0.0, 0.0, 1920.0, 1080.0)]);
    let mut rt_narrow = AppRuntime::new(app_narrow, Vec2::new(900.0, 500.0));
    rt_narrow.frame(0.0);
    let narrow_start = tab_body_point(&rt_narrow, g1, narrow_slot);
    real_drag_to(&mut rt_narrow, narrow_start, Vec2::new(1100.0, 260.0));
    let narrow_phase = rt_narrow
        .app()
        .shell
        .borrow()
        .drag_coordinator()
        .lock()
        .expect("coord")
        .current_tab_phase()
        .cloned();
    if let Some(TabDragPhase::TearOutPreview { outline_rect }) = narrow_phase {
        assert!(
            outline_rect.width >= MIN_TEAR_OUT_PREVIEW_SIZE.0 - 1e-3
                && outline_rect.height >= MIN_TEAR_OUT_PREVIEW_SIZE.1 - 1e-3,
            "narrow pane tear-out must clamp up to 480x360 floor, got {outline_rect:?}"
        );
    } else {
        panic!("expected TearOutPreview for narrow pane tear-out");
    }
    rt_narrow.key(AppKey::Escape, true, Modifiers::default());

    let (ws_big, g_big, slots_big) = make_workspace(1, true, &[1, 2], WorkspacePolicy::default());
    let (app_big, _) = QaShellApp::new(ws_big, WorkspaceShellConfig::default());
    app_big
        .shell
        .borrow()
        .drag_coordinator()
        .lock()
        .expect("coord")
        .set_monitor_bounds(vec![Rect::new(0.0, 0.0, 800.0, 600.0)]);
    let mut rt_big = AppRuntime::new(app_big, Vec2::new(1200.0, 900.0));
    rt_big.frame(0.0);
    let big_start = tab_body_point(&rt_big, g_big, slots_big[0]);
    real_drag_to(&mut rt_big, big_start, Vec2::new(1400.0, 300.0));
    let big_phase = rt_big
        .app()
        .shell
        .borrow()
        .drag_coordinator()
        .lock()
        .expect("coord")
        .current_tab_phase()
        .cloned();
    if let Some(TabDragPhase::TearOutPreview { outline_rect }) = big_phase {
        assert!(
            outline_rect.width <= 800.0 * MAX_TEAR_OUT_WORK_AREA_RATIO + 1e-3
                && outline_rect.height <= 600.0 * MAX_TEAR_OUT_WORK_AREA_RATIO + 1e-3,
            "oversized tear-out must clamp to 90% of work area (720x540), got {outline_rect:?}"
        );
    } else {
        panic!("expected TearOutPreview for oversized window tear-out");
    }
    rt_big.key(AppKey::Escape, true, Modifiers::default());
}

// ============================================================================
// 用例 5：TearOutPreview 真实帧快照非空断言与半透明窗口壳渲染
// ============================================================================
#[test]
fn qa_05_tear_out_preview_real_frame_snapshot_non_empty_rendering() {
    let (ws, gid, slots) = make_workspace(1, true, &[10, 20], WorkspacePolicy::default());
    let (app, _) = QaShellApp::new(ws, WorkspaceShellConfig::default());
    let snapshot = make_checkerboard_snapshot(32, 24);
    let unique_colors: HashSet<[u8; 4]> = snapshot
        .rgba
        .chunks_exact(4)
        .map(|c| [c[0], c[1], c[2], c[3]])
        .collect();
    assert!(unique_colors.len() > 1, "test snapshot must be non-solid");

    app.shell
        .borrow()
        .drag_coordinator()
        .lock()
        .expect("coord")
        .set_tear_out_frame_snapshot(Some(snapshot.clone()));

    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
    rt.frame(0.0);

    let (mut mw, main_plat_id) = make_headless_multi_window();
    let start = tab_body_point(&rt, gid, slots[0]);
    let outside = Vec2::new(1240.0, 320.0);
    real_drag_to(&mut rt, start, outside);

    {
        let shell = rt.app().shell.borrow();
        let coord = shell.drag_coordinator().lock().expect("coord");
        coord.sync_ghost_to_multi_window(main_plat_id, &mut mw);
    }

    let held = mw
        .active_tear_out_snapshot()
        .expect("MultiWindowCoordinator must hold non-empty TearOutFrameSnapshot");
    assert_eq!(held, &snapshot);

    // 真实调用 emit_tear_out_preview_ghost：断言输出半透明窗口壳 + 带纹理句柄的 Image 快照图元（非空白框）。
    let ghost_rect = Rect::new(0.0, 0.0, 720.0, 480.0);
    let textured_out = mw.emit_tear_out_preview_ghost(ghost_rect, Some(77), None, 600);
    assert!(
        textured_out
            .primitives
            .iter()
            .any(|p| p.prim_type() == PrimType::Image && p.border_token_or_tex == 77),
        "emit_tear_out_preview_ghost must render PrimType::Image bound to snapshot texture handle"
    );
    assert!(
        textured_out
            .primitives
            .iter()
            .any(|p| p.prim_type() == PrimType::RoundedRect && p.opacity() < 0.99),
        "emit_tear_out_preview_ghost must render translucent window shell chrome"
    );

    // 无 GPU 纹理句柄时也必须渲染结构化骨架而非空白框。
    let fallback_out = mw.emit_tear_out_preview_ghost(ghost_rect, None, None, 600);
    assert!(
        fallback_out.primitives.len() >= 5,
        "fallback tear-out ghost must render chrome + skeleton bars, got {} primitives",
        fallback_out.primitives.len()
    );

    rt.key(AppKey::Escape, true, Modifiers::default());
    rt.frame(1.0 / 60.0);
}

// ============================================================================
// 用例 6：实时布局预览渲染与 Esc / 右键 / 失焦三路取消零残留
// ============================================================================
#[test]
fn qa_06_live_layout_preview_render_and_zero_residue_on_esc_right_click_focus_loss() {
    let (ws, gid, slots) = make_workspace(1, true, &[10, 20], WorkspacePolicy::default());
    let (app, _) = QaShellApp::new(ws, WorkspaceShellConfig::default());
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
    rt.frame(0.0);

    let right_edge = Vec2::new(920.0, 320.0);
    let assert_preview_rendered = |rt: &AppRuntime<QaShellApp>| {
        let shell = rt.app().shell.borrow();
        assert!(
            matches!(
                shell.live_preview_mode(),
                Some(LivePreviewRenderMode::SameWindowLiveContent {
                    predicted_layout: LayoutNode::Split(_),
                    ..
                })
            ),
            "hovering right pane edge must populate SameWindowLiveContent split preview"
        );
        assert!(shell.active_drag_hud().is_some());
        // 无预览实时停靠模式彻底移除半透明 Dock 预览边框，不再发射 LivePreviewBorderWidget。
        let forbidden_border_z = WorkspaceZLayer::DockingOverlay.z_base().saturating_add(1);
        assert!(
            !rt.scene().primitives.iter().any(|p| {
                p.prim_type() == PrimType::Stroke && p.depth_u16() == forbidden_border_z
            }),
            "preview-less live docking must not emit LivePreviewBorderWidget stroke primitive"
        );
    };
    let assert_zero_residue = |rt: &AppRuntime<QaShellApp>, label: &str| {
        let shell = rt.app().shell.borrow();
        assert!(
            shell.live_preview_mode().is_none(),
            "{label}: live_preview_mode must be cleared"
        );
        assert!(
            shell.active_drag_hud().is_none(),
            "{label}: active_drag_hud must be cleared"
        );
        assert!(
            shell.active_tab_drag().is_none(),
            "{label}: active_tab_drag must be cleared"
        );
        assert!(
            !shell.is_docking_overlay_active(),
            "{label}: docking_overlay_active must be cleared"
        );
        assert!(
            !shell.is_split(),
            "{label}: cancelled drag must roll back layout without splitting"
        );
    };

    // 路径 1：Esc Cancel。
    let start = tab_body_point(&rt, gid, slots[0]);
    real_drag_to(&mut rt, start, right_edge);
    assert_preview_rendered(&rt);
    rt.key(AppKey::Escape, true, Modifiers::default());
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.app().last_esc_step.get(),
        Some(EscCancelStep::CancelActiveDrag)
    );
    assert_zero_residue(&rt, "Escape");

    // 路径 2：拖拽中途点击右键取消。
    let start = tab_body_point(&rt, gid, slots[0]);
    real_drag_to(&mut rt, start, right_edge);
    assert_preview_rendered(&rt);
    rt.pointer_down(right_edge, PointerButton::Right);
    rt.pointer_up(right_edge, PointerButton::Right);
    rt.frame(1.0 / 60.0);
    assert_zero_residue(&rt, "RightClick");

    // 路径 3：窗口失焦取消。
    let start = tab_body_point(&rt, gid, slots[0]);
    real_drag_to(&mut rt, start, right_edge);
    assert_preview_rendered(&rt);
    rt.set_window_focused(false);
    rt.frame(1.0 / 60.0);
    assert_zero_residue(&rt, "WindowFocusLost");
}

// ============================================================================
// 用例 7：N 路分屏（3 栏与 4 栏）真实分隔条拖动 + 失焦回滚基线权重
// ============================================================================
#[test]
fn qa_07_n_way_split_3_and_4_panes_real_gutter_drag_and_focus_loss_rollback() {
    let (mut ws, g1, _) = make_workspace(1, true, &[1], WorkspacePolicy::default());
    let (g2, _, _) = ws
        .split_group(g1, SplitDirection::Right, ContentId::new(2))
        .expect("split 2nd");
    let (g3, _, _) = ws
        .split_group(g2, SplitDirection::Right, ContentId::new(3))
        .expect("split 3rd");

    let split_id = ws.root().id();
    let (app, _) = QaShellApp::new(ws, WorkspaceShellConfig::default());
    let mut rt = AppRuntime::new(app, Vec2::new(1200.0, 600.0));
    rt.frame(0.0);

    let read_weights = |rt: &AppRuntime<QaShellApp>| -> Vec<f64> {
        match rt.app().shell.borrow().workspace().root() {
            LayoutNode::Split(s) => s.weights.clone(),
            other => panic!("expected Split root, got {other:?}"),
        }
    };

    let w0 = read_weights(&rt);
    assert_eq!(w0.len(), 3);

    // 1. 3 栏分屏：真实指针拖动第 1 根分隔条（divider_index = 0）向右 90dp -> 仅前两栏变化，第 3 栏不变。
    let gutter0_key = rt
        .app()
        .shell
        .borrow()
        .multi_split_gutter_node_key(split_id, 0);
    let gutter0_center = rt
        .widget_rect(gutter0_key)
        .expect("3-way split gutter 0 rect")
        .center();
    rt.pointer_move(gutter0_center);
    rt.pointer_down(gutter0_center, PointerButton::Left);
    rt.pointer_move(Vec2::new(gutter0_center.x + 90.0, gutter0_center.y));
    rt.pointer_up(
        Vec2::new(gutter0_center.x + 90.0, gutter0_center.y),
        PointerButton::Left,
    );
    rt.frame(1.0 / 60.0);

    let w1 = read_weights(&rt);
    assert!(
        w1[0] > w0[0] + 0.03,
        "col 0 weight must grow: {w0:?} -> {w1:?}"
    );
    assert!(
        w1[1] < w0[1] - 0.03,
        "col 1 weight must shrink: {w0:?} -> {w1:?}"
    );
    assert!(
        (w1[2] - w0[2]).abs() < 1e-4,
        "col 2 weight must remain strictly unchanged: {w0:?} -> {w1:?}"
    );

    // 2. 拖动中窗口失焦 -> 立即回滚回拖动前基线权重 `w1`。
    let gutter0_after = rt
        .widget_rect(gutter0_key)
        .expect("gutter 0 rect after resize")
        .center();
    rt.pointer_move(gutter0_after);
    rt.pointer_down(gutter0_after, PointerButton::Left);
    rt.pointer_move(Vec2::new(gutter0_after.x + 70.0, gutter0_after.y));
    rt.frame(1.0 / 60.0);
    let w_mid = read_weights(&rt);
    assert!(w_mid[0] > w1[0] + 0.02);

    rt.set_window_focused(false);
    rt.frame(1.0 / 60.0);
    let w_rolled = read_weights(&rt);
    assert!(
        (w_rolled[0] - w1[0]).abs() < 1e-4 && (w_rolled[1] - w1[1]).abs() < 1e-4,
        "focus loss during N-way gutter drag must roll back to baseline {w1:?}, got {w_rolled:?}"
    );
    rt.set_window_focused(true);

    // 3. 4 栏分屏：拖动第 2 根分隔条（divider_index = 1）-> 仅中间两栏变化，首尾两栏不变。
    rt.app()
        .shell
        .borrow_mut()
        .workspace_mut()
        .split_group(g3, SplitDirection::Right, ContentId::new(4))
        .expect("split 4th");
    rt.invalidate();
    rt.frame(1.0 / 60.0);

    let w4_before = read_weights(&rt);
    assert_eq!(w4_before.len(), 4);
    let split4_id = rt.app().shell.borrow().workspace().root().id();
    let gutter1_key = rt
        .app()
        .shell
        .borrow()
        .multi_split_gutter_node_key(split4_id, 1);
    let gutter1_center = rt
        .widget_rect(gutter1_key)
        .expect("4-way split gutter 1 rect")
        .center();
    rt.pointer_move(gutter1_center);
    rt.pointer_down(gutter1_center, PointerButton::Left);
    rt.pointer_move(Vec2::new(gutter1_center.x - 60.0, gutter1_center.y));
    rt.pointer_up(
        Vec2::new(gutter1_center.x - 60.0, gutter1_center.y),
        PointerButton::Left,
    );
    rt.frame(1.0 / 60.0);

    let w4_after = read_weights(&rt);
    assert!(
        (w4_after[0] - w4_before[0]).abs() < 1e-4,
        "4-way col 0 must not change: {w4_before:?} -> {w4_after:?}"
    );
    assert!(w4_after[1] < w4_before[1] - 0.02);
    assert!(w4_after[2] > w4_before[2] + 0.02);
    assert!(
        (w4_after[3] - w4_before[3]).abs() < 1e-4,
        "4-way col 3 must not change: {w4_before:?} -> {w4_after:?}"
    );
}

// ============================================================================
// 用例 8：Pinned 固定标签视觉分区 + 拖出至分屏边缘或窗外自动解固与 HUD 提示
// ============================================================================
#[test]
fn qa_08_pinned_tab_visual_partition_and_drag_out_auto_unpin() {
    let (mut ws, gid, slots) = make_workspace(1, true, &[1, 2, 3], WorkspacePolicy::default());
    ws.set_tab_pinned(gid, slots[0], true).expect("pin slot 0");
    ws.set_tab_pinned(gid, slots[1], true).expect("pin slot 1");

    let (app, handles) = QaShellApp::new(ws, WorkspaceShellConfig::default());
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
    rt.frame(0.0);

    // 1. 断言紧凑 Pinned 宽度、无关闭钮、图钉几何描边与 pinned_divider_rect 分隔线。
    let fused = rt
        .app()
        .shell
        .borrow()
        .last_fused_layout()
        .expect("fused layout")
        .clone();
    let pinned_rect = fused.tab_strip.tab_rects[0];
    let normal_rect = fused.tab_strip.tab_rects[2];
    assert!(
        (pinned_rect.width() - WORKSPACE_PINNED_TAB_WIDTH).abs() < 1e-3,
        "pinned tab must use compact width {WORKSPACE_PINNED_TAB_WIDTH}, got {}",
        pinned_rect.width()
    );
    assert!(normal_rect.width() >= WORKSPACE_TAB_MIN_WIDTH - 1e-3);
    assert!(fused.tab_strip.close_rects[0].is_none());
    assert!(fused.tab_strip.close_rects[2].is_some());
    let div_rect = fused
        .tab_strip
        .pinned_divider_rect
        .expect("pinned_divider_rect must be emitted between pinned and normal tabs");
    assert!(div_rect.origin.x >= fused.tab_strip.tab_rects[1].max().x - 1.0);
    assert!(div_rect.max().x <= normal_rect.origin.x + 1.0);
    assert!(
        rt.scene()
            .primitives
            .iter()
            .any(|p| p.prim_type() == PrimType::Curve && prim_overlaps_rect(p, pinned_rect)),
        "pinned tab must emit pin needle Curve glyph inside its card"
    );

    // 2. 把 Pinned 标签 0 拖到分屏右边缘：HUD 显示 `Unpinned`，松手后 `pinned = false` 并发出 `UnpinnedByDrag`。
    let pin0_start = tab_body_point(&rt, gid, slots[0]);
    let right_edge = Vec2::new(920.0, 320.0);
    real_drag_to(&mut rt, pin0_start, right_edge);
    {
        let shell = rt.app().shell.borrow();
        let hud = shell.active_drag_hud().expect("HUD during pinned drag");
        match hud {
            DragFeedbackHudSpec::TabDrag { key_hints, .. } => {
                assert!(
                    key_hints.iter().any(|h| h.contains("Unpinned")),
                    "dragging pinned tab to split edge must show 'Unpinned' HUD hint, got {key_hints:?}"
                );
            }
            other => panic!("expected TabDrag HUD, got {other:?}"),
        }
    }
    rt.pointer_up(right_edge, PointerButton::Left);
    rt.frame(1.0 / 60.0);

    let moved_slot_pinned = {
        let shell = rt.app().shell.borrow();
        let new_gid = shell
            .workspace()
            .root()
            .find_slot_group(slots[0])
            .expect("slot 0 must exist after split");
        shell
            .workspace()
            .root()
            .find_group(new_gid)
            .and_then(|g| g.find_slot(slots[0]))
            .expect("slot 0")
            .pinned
    };
    assert!(
        !moved_slot_pinned,
        "pinned tab dragged to split edge must automatically become unpinned"
    );
    assert!(
        handles
            .lifecycle
            .lock()
            .expect("lifecycle lock")
            .iter()
            .any(|e| matches!(e, WorkspaceLifecycleEvent::UnpinnedByDrag { slot_id, .. } if *slot_id == slots[0])),
        "dragging pinned tab to split edge must emit WorkspaceLifecycleEvent::UnpinnedByDrag"
    );

    // 3. 把剩余 Pinned 标签 1 拖出窗外：HUD 同样显示 `Unpinned`，撕出后新窗 `pinned = false`。
    let pin1_start = tab_body_point(&rt, gid, slots[1]);
    let outside = Vec2::new(1240.0, 320.0);
    real_drag_to(&mut rt, pin1_start, outside);
    {
        let shell = rt.app().shell.borrow();
        let hud = shell.active_drag_hud().expect("HUD during pinned tear-out");
        match hud {
            DragFeedbackHudSpec::TabDrag { key_hints, .. } => {
                assert!(
                    key_hints.iter().any(|h| h.contains("Unpinned")),
                    "dragging pinned tab outside window must show 'Unpinned' hint, got {key_hints:?}"
                );
            }
            other => panic!("expected TabDrag HUD, got {other:?}"),
        }
    }
    rt.pointer_up(outside, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    let transfers = rt.app().shell.borrow_mut().drain_pending_transfers();
    assert_eq!(transfers.len(), 1);
    let (detached_pin, _, _) = rt
        .app()
        .shell
        .borrow_mut()
        .workspace_mut()
        .detach_tab_for_transfer(transfers[0].slot_id)
        .expect("detach pinned tab");
    let torn_ws = Workspace::from_detached_slot(
        WorkspaceWindowId::new(2),
        detached_pin,
        WorkspacePolicy::default(),
    )
    .expect("from_detached_slot pinned");
    let torn_gid = torn_ws.root().first_group_id().expect("torn group");
    assert!(
        !torn_ws.root().find_group(torn_gid).expect("g").slots[0].pinned,
        "pinned tab torn out to new window must be unpinned"
    );
}

// ============================================================================
// 用例 9：未命名嵌套工作台动态标题 `<首标签> +N` 与显式重命名不坍缩分界
// ============================================================================
#[test]
fn qa_09_unnamed_nested_dynamic_titles_vs_custom_title_collapse_boundary() {
    let (mut ws, root_gid, _) = make_workspace(1, true, &[1], WorkspacePolicy::default());
    let (unnamed_a, _) = ws
        .create_nested_workbench(
            root_gid,
            vec![
                ContentId::new(101),
                ContentId::new(102),
                ContentId::new(103),
            ],
            None,
        )
        .expect("unnamed A");
    let (unnamed_b, inner_b_gid) = ws
        .create_nested_workbench(
            root_gid,
            vec![ContentId::new(201), ContentId::new(202)],
            None,
        )
        .expect("unnamed B");
    let (named_c, inner_c_gid) = ws
        .create_nested_workbench(
            root_gid,
            vec![ContentId::new(301), ContentId::new(302)],
            Some("MyCustomBench".to_owned()),
        )
        .expect("named C");

    let (app, _) = QaShellApp::new(ws, WorkspaceShellConfig::default());
    {
        let mut d = app.delegate.borrow_mut();
        d.set_title(ContentId::new(101), "Alpha");
        d.set_title(ContentId::new(102), "Beta");
        d.set_title(ContentId::new(103), "Gamma");
        d.set_title(ContentId::new(201), "Delta");
        d.set_title(ContentId::new(202), "Epsilon");
        d.set_title(ContentId::new(301), "Omega");
        d.set_title(ContentId::new(302), "Sigma");
    }
    let mut rt = AppRuntime::new(app, Vec2::new(1100.0, 640.0));
    rt.frame(0.0);

    // 1. 验证两个未命名嵌套工作台通过外壳推导的动态标题严格为 `<首标签> +N` 互不混淆。
    assert_eq!(format_unnamed_nested_title(Some("Alpha"), 3), "Alpha +2");
    assert_eq!(format_unnamed_nested_title(Some("Delta"), 2), "Delta +1");

    let probe_drag_title = |rt: &mut AppRuntime<QaShellApp>, slot: SlotId| -> String {
        let start = tab_body_point(rt, root_gid, slot);
        real_drag_to(rt, start, Vec2::new(-120.0, 220.0));
        let title = rt
            .app()
            .shell
            .borrow()
            .drag_coordinator()
            .lock()
            .expect("coord")
            .ghost_directive()
            .expect("ghost directive")
            .title
            .clone();
        rt.key(AppKey::Escape, true, Modifiers::default());
        rt.frame(1.0 / 60.0);
        title
    };

    let title_a = probe_drag_title(&mut rt, unnamed_a);
    let title_b = probe_drag_title(&mut rt, unnamed_b);
    let title_c = probe_drag_title(&mut rt, named_c);
    assert_eq!(title_a, "Alpha +2");
    assert_eq!(title_b, "Delta +1");
    assert_ne!(title_a, title_b);
    assert_eq!(title_c, "MyCustomBench");

    // 2. 激活未命名嵌套 B，真实指针点击关闭其第 2 个内层 Tab -> 减至 1 个普通 Tab 自动坍缩回顶层 Page(201)。
    let tab_b_pt = tab_body_point(&rt, root_gid, unnamed_b);
    real_click(&mut rt, tab_b_pt);
    let inner_b_slot2 = rt
        .app()
        .shell
        .borrow()
        .workspace()
        .root()
        .find_group(inner_b_gid)
        .expect("inner B")
        .slots[1]
        .id;
    let close_b2 = tab_close_center(&rt, inner_b_gid, inner_b_slot2);
    real_click(&mut rt, close_b2);
    {
        let shell = rt.app().shell.borrow();
        let root_group = shell
            .workspace()
            .root()
            .find_group(root_gid)
            .expect("root group");
        assert!(
            root_group
                .slots
                .iter()
                .any(|s| matches!(s.kind, TabSlotKind::Page(cid) if cid == ContentId::new(201))),
            "unnamed nested workbench B reduced to 1 normal tab must auto-collapse into top-level Page(201)"
        );
    }

    // 3. 激活显式命名嵌套 C，真实指针点击关闭其第 2 个内层 Tab -> 减至 1 个 Tab 绝不坍缩，保留自定义名。
    let tab_c_pt = tab_body_point(&rt, root_gid, named_c);
    real_click(&mut rt, tab_c_pt);
    let inner_c_slot2 = rt
        .app()
        .shell
        .borrow()
        .workspace()
        .root()
        .find_group(inner_c_gid)
        .expect("inner C")
        .slots[1]
        .id;
    let close_c2 = tab_close_center(&rt, inner_c_gid, inner_c_slot2);
    real_click(&mut rt, close_c2);
    {
        let shell = rt.app().shell.borrow();
        let root_group = shell
            .workspace()
            .root()
            .find_group(root_gid)
            .expect("root group");
        let slot_c = root_group
            .find_slot(named_c)
            .expect("named nested workbench C must still exist");
        assert!(
            matches!(slot_c.kind, TabSlotKind::Nested(_)),
            "explicitly named nested workbench must NOT collapse when reduced to 1 tab"
        );
        assert_eq!(slot_c.custom_title.as_deref(), Some("MyCustomBench"));
    }
}

// ============================================================================
// 用例 10：修饰键与层级切换连招对抗（Alt Nest -> Wheel/Arrows Level -> >72dp 复位 -> Ctrl 真复制 & 全单例退化）
// ============================================================================
#[test]
fn qa_10_modifier_and_level_step_combo_alt_wheel_72dp_reset_ctrl_clone_and_singleton() {
    let (mut ws, root_gid, slots) = make_workspace(1, true, &[10, 20], WorkspacePolicy::default());
    let (nested_slot, inner_gid) = ws
        .create_nested_workbench(
            root_gid,
            vec![ContentId::new(100), ContentId::new(101)],
            Some("DeepBench".to_owned()),
        )
        .expect("nested");
    let _ = ws
        .split_group(inner_gid, SplitDirection::Right, ContentId::new(102))
        .expect("split inner");
    let (singleton_nested, _) = ws
        .create_nested_workbench(
            root_gid,
            vec![ContentId::new(601), ContentId::new(602)],
            Some("OnlySingletons".to_owned()),
        )
        .expect("singleton nested");
    ws.activate_tab(root_gid, nested_slot)
        .expect("activate nested");

    let (app, handles) = QaShellApp::new(ws, WorkspaceShellConfig::default());
    app.delegate
        .borrow_mut()
        .mark_singleton(ContentId::new(601));
    app.delegate
        .borrow_mut()
        .mark_singleton(ContentId::new(602));
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 640.0));
    rt.frame(0.0);

    // 1. 真实起拖 Tab 0 进入嵌套窗格区 -> 按住 Alt 进入嵌套模式。
    let start = tab_body_point(&rt, root_gid, slots[0]);
    let inside_nested = Vec2::new(260.0, 320.0);
    real_drag_to(&mut rt, start, inside_nested);
    rt.key(
        AppKey::Character('\0'),
        true,
        Modifiers {
            alt: true,
            ..Default::default()
        },
    );
    rt.frame(1.0 / 60.0);
    {
        let shell = rt.app().shell.borrow();
        let hud = shell.active_drag_hud().expect("Alt HUD");
        let layout = build_drag_hud_layout(hud);
        assert_eq!(layout.tone, DragHudTone::Nest);
        assert_eq!(active_breadcrumb_index(hud), Some(0));
    }

    // 2. 滚轮向上 & 方向键 ↑/↓ 切换嵌套层级。
    rt.wheel(inside_nested, Vec2::new(0.0, 120.0));
    rt.frame(1.0 / 60.0);
    {
        let shell = rt.app().shell.borrow();
        let hud = shell.active_drag_hud().expect("HUD after wheel up");
        assert_eq!(
            active_breadcrumb_index(hud),
            Some(1),
            "wheel up must step breadcrumb level from 0 to 1"
        );
    }

    rt.key(
        AppKey::Down,
        true,
        Modifiers {
            alt: true,
            ..Default::default()
        },
    );
    rt.frame(1.0 / 60.0);
    {
        let shell = rt.app().shell.borrow();
        let hud = shell.active_drag_hud().expect("HUD after ArrowDown");
        assert_eq!(active_breadcrumb_index(hud), Some(0));
    }

    rt.key(
        AppKey::Up,
        true,
        Modifiers {
            alt: true,
            ..Default::default()
        },
    );
    rt.frame(1.0 / 60.0);
    {
        let shell = rt.app().shell.borrow();
        let hud = shell.active_drag_hud().expect("HUD after ArrowUp");
        assert_eq!(active_breadcrumb_index(hud), Some(1));
    }

    // 3. 光标移动 > 72dp：层级自动复位回最深活跃层（index 0）。
    let moved_far = Vec2::new(inside_nested.x + 90.0, inside_nested.y);
    rt.pointer_move(moved_far);
    rt.frame(1.0 / 60.0);
    {
        let shell = rt.app().shell.borrow();
        let hud = shell.active_drag_hud().expect("HUD after >72dp move");
        assert_eq!(
            active_breadcrumb_index(hud),
            Some(0),
            "moving cursor >72dp must auto-reset nesting level to deepest active level (0)"
        );
    }

    // 4. 切换为 Ctrl Copy并拖至右边缘松手 -> 真正调用 `delegate.clone_content` 完成复制！
    let leaf_before = rt.app().shell.borrow().workspace().total_leaf_tab_count();
    rt.key(
        AppKey::Character('\0'),
        true,
        Modifiers {
            ctrl: true,
            alt: false,
            ..Default::default()
        },
    );
    let right_edge = Vec2::new(920.0, 320.0);
    rt.pointer_move(right_edge);
    rt.frame(1.0 / 60.0);
    {
        let shell = rt.app().shell.borrow();
        let hud = shell.active_drag_hud().expect("Ctrl copy HUD");
        assert_eq!(build_drag_hud_layout(hud).tone, DragHudTone::Copy);
    }
    rt.pointer_up(right_edge, PointerButton::Left);
    rt.frame(1.0 / 60.0);

    let cloned_log = handles.cloned.lock().expect("cloned lock").clone();
    assert!(
        cloned_log.iter().any(|(src, _)| *src == ContentId::new(10)),
        "Ctrl+Drop must actually call delegate.clone_content for ContentId(10), log={cloned_log:?}"
    );
    assert_eq!(
        rt.app().shell.borrow().workspace().total_leaf_tab_count(),
        leaf_before + 1,
        "Ctrl+Drop must increase total leaf tab count by 1"
    );

    // 5. 全单例嵌套按住 Ctrl 拖至左边缘松手 -> 退化为移动，绝不调用 clone_content，总叶数不变。
    let leaf_before_singleton = rt.app().shell.borrow().workspace().total_leaf_tab_count();
    let cloned_count_before = handles.cloned.lock().expect("cloned lock").len();
    let singleton_group = rt
        .app()
        .shell
        .borrow()
        .workspace()
        .root()
        .find_slot_group(singleton_nested)
        .expect("singleton group");
    let s_start = tab_body_point(&rt, singleton_group, singleton_nested);
    let left_edge = Vec2::new(40.0, 320.0);
    real_drag_to(&mut rt, s_start, left_edge);
    rt.key(
        AppKey::Character('\0'),
        true,
        Modifiers {
            ctrl: true,
            ..Default::default()
        },
    );
    rt.frame(1.0 / 60.0);
    rt.pointer_up(left_edge, PointerButton::Left);
    rt.frame(1.0 / 60.0);

    assert_eq!(
        handles.cloned.lock().expect("cloned lock").len(),
        cloned_count_before,
        "all-singleton nested Ctrl+Drop must never call clone_content"
    );
    assert_eq!(
        rt.app().shell.borrow().workspace().total_leaf_tab_count(),
        leaf_before_singleton,
        "all-singleton nested Ctrl+Drop must degrade to move without adding tabs"
    );
}

// ============================================================================
// 用例 11：ClosedTabHistory 与 Ctrl+Shift+T 以完整嵌套工作台原粒度还原
// ============================================================================
#[test]
fn qa_11_closed_tab_history_ctrl_shift_t_restores_whole_nested_workbench_atomically() {
    let (mut ws, root_gid, _) = make_workspace(1, true, &[1], WorkspacePolicy::default());
    let (nested_slot, inner_gid) = ws
        .create_nested_workbench(
            root_gid,
            vec![ContentId::new(21), ContentId::new(22)],
            Some("ResearchBench".to_owned()),
        )
        .expect("create nested");
    let _ = ws
        .split_group(inner_gid, SplitDirection::Right, ContentId::new(23))
        .expect("split nested");

    let (app, _) = QaShellApp::new(ws, WorkspaceShellConfig::default());
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 640.0));
    rt.frame(0.0);

    // 1. 真实指针点击外层嵌套工作台的 `×` 关闭钮，整棵关闭入栈。
    let close_nested = tab_close_center(&rt, root_gid, nested_slot);
    real_click(&mut rt, close_nested);
    {
        let shell = rt.app().shell.borrow();
        assert_eq!(shell.workspace().total_leaf_tab_count(), 1);
        assert_eq!(
            shell.closed_history().len(),
            1,
            "closing whole nested workbench must push 1 atomic entry to ClosedTabHistory"
        );
    }

    // 2. 发送真实 `Ctrl+Shift+T` 按键：必须以完整嵌套工作台原粒度还原（而非拆成零散单页）。
    rt.key(
        AppKey::Character('t'),
        true,
        Modifiers {
            ctrl: true,
            shift: true,
            ..Default::default()
        },
    );
    rt.frame(1.0 / 60.0);

    let shell = rt.app().shell.borrow();
    let root_group = shell
        .workspace()
        .root()
        .find_group(root_gid)
        .expect("root group");
    assert_eq!(
        root_group.slots.len(),
        2,
        "Ctrl+Shift+T must restore nested workbench as 1 atomic slot (total 2 top-level slots), not loose tabs"
    );
    let restored = root_group
        .slots
        .iter()
        .find(|s| matches!(s.kind, TabSlotKind::Nested(_)))
        .expect("restored slot must be TabSlotKind::Nested");
    assert_eq!(restored.custom_title.as_deref(), Some("ResearchBench"));
    if let TabSlotKind::Nested(sub) = &restored.kind {
        assert!(matches!(sub.as_ref(), LayoutNode::Split(_)));
        let mut cids = sub.collect_content_ids();
        cids.sort_by_key(|c| c.raw());
        assert_eq!(
            cids,
            vec![ContentId::new(21), ContentId::new(22), ContentId::new(23)]
        );
    }
}

// ============================================================================
// 自主对抗用例 12：<5dp 微抖点击绝不误起拖、绝不闪现 HUD 或预测布局
// ============================================================================
#[test]
fn qa_12_micro_jitter_under_5dp_click_never_starts_drag_or_hud() {
    let (ws, gid, slots) = make_workspace(1, true, &[10, 20], WorkspacePolicy::default());
    let (app, _) = QaShellApp::new(ws, WorkspaceShellConfig::default());
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
    rt.frame(0.0);

    let tab1_pt = tab_body_point(&rt, gid, slots[1]);
    rt.pointer_move(tab1_pt);
    rt.pointer_down(tab1_pt, PointerButton::Left);
    // 仅微抖 (3.0, 2.5)，欧氏距离 ~3.905dp < 5.0dp 默认阈值。
    let jittered = Vec2::new(tab1_pt.x + 3.0, tab1_pt.y + 2.5);
    rt.pointer_move(jittered);
    rt.frame(1.0 / 60.0);
    {
        let shell = rt.app().shell.borrow();
        assert!(
            shell.active_tab_drag().is_some_and(|s| !s.dragging),
            "micro-jitter <5dp must NOT cross dragging threshold"
        );
        assert!(shell.active_drag_hud().is_none());
        assert!(shell.live_preview_mode().is_none());
    }
    rt.pointer_up(jittered, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    {
        let shell = rt.app().shell.borrow();
        assert_eq!(
            shell
                .workspace()
                .root()
                .find_group(gid)
                .and_then(|g| g.active_slot),
            Some(slots[1]),
            "jittered click must simply activate tab 1"
        );
        assert!(!shell.is_split());
        assert!(shell.active_tab_drag().is_none());
    }
}

// ============================================================================
// 自主对抗用例 13：连续多次撕出新副窗绝不出现双窗同 ContentId 冲突或丢页
// ============================================================================
#[test]
fn qa_13_sequential_tear_outs_maintain_unique_content_ids_across_windows() {
    let (ws, gid, slots) = make_workspace(1, true, &[10, 20, 30], WorkspacePolicy::default());
    let (app, _) = QaShellApp::new(ws, WorkspaceShellConfig::default());
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
    rt.frame(0.0);

    let outside = Vec2::new(1240.0, 320.0);
    let mut secondary_windows: Vec<Workspace> = Vec::new();

    for (idx, &slot_id) in [slots[0], slots[1]].iter().enumerate() {
        let start = tab_body_point(&rt, gid, slot_id);
        real_drag_to(&mut rt, start, outside);
        rt.pointer_up(outside, PointerButton::Left);
        rt.frame(1.0 / 60.0);
        let transfers = rt.app().shell.borrow_mut().drain_pending_transfers();
        assert_eq!(transfers.len(), 1);
        let (detached, _, _) = rt
            .app()
            .shell
            .borrow_mut()
            .workspace_mut()
            .detach_tab_for_transfer(transfers[0].slot_id)
            .expect("detach torn slot");
        rt.invalidate();
        rt.frame(1.0 / 60.0);
        secondary_windows.push(
            Workspace::from_detached_slot(
                WorkspaceWindowId::new((idx + 2) as u64),
                detached,
                WorkspacePolicy::default(),
            )
            .expect("from_detached_slot stress"),
        );
    }

    let mut all_cids: Vec<ContentId> = rt
        .app()
        .shell
        .borrow()
        .workspace()
        .root()
        .collect_content_ids();
    for sec in &secondary_windows {
        all_cids.extend(sec.root().collect_content_ids());
    }
    let unique: HashSet<ContentId> = all_cids.iter().copied().collect();
    assert_eq!(
        all_cids.len(),
        3,
        "total tabs across 3 windows must stay exactly 3"
    );
    assert_eq!(
        unique.len(),
        3,
        "sequential tear-outs must NEVER create duplicate ContentId across windows: {all_cids:?}"
    );
}

// ============================================================================
// 自主对抗用例 14：单窗格融合态空白标题带 / Tab 卡片 / 关闭钮 / 系统控制钮零误触
// ============================================================================
#[test]
fn qa_14_fused_shell_edge_title_strip_and_tab_zero_false_trigger() {
    let (ws, gid, slots) = make_workspace(1, true, &[10, 20], WorkspacePolicy::default());
    let (app, _) = QaShellApp::new(ws, WorkspaceShellConfig::default());
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
    rt.frame(0.0);

    let fused = rt
        .app()
        .shell
        .borrow()
        .last_fused_layout()
        .expect("fused layout")
        .clone();

    // 1. 按压空白标题拖动带：仅发 WindowCommand::StartDrag，绝不启动 Tab 拖拽或 HUD。
    let _ = rt.drain_window_commands();
    let blank_drag = fused.drag_strip_rect.center();
    rt.pointer_move(blank_drag);
    rt.pointer_down(blank_drag, PointerButton::Left);
    assert!(
        rt.drain_window_commands()
            .contains(&WindowCommand::StartDrag)
    );
    assert!(rt.app().shell.borrow().active_tab_drag().is_none());
    assert!(rt.app().shell.borrow().active_drag_hud().is_none());
    rt.pointer_up(blank_drag, PointerButton::Left);
    rt.frame(1.0 / 60.0);

    // 2. 点击右上角最大化按钮：仅发 ToggleMaximize，绝不关闭或切换标签。
    let max_rect = rt
        .widget_rect(TITLE_BAR_MAXIMIZE_ID)
        .expect("maximize button");
    real_click(&mut rt, max_rect.center());
    assert!(
        rt.drain_window_commands()
            .contains(&WindowCommand::ToggleMaximize)
    );
    assert_eq!(
        rt.app().shell.borrow().workspace().total_leaf_tab_count(),
        2
    );

    // 3. 在 Tab 卡片主体起拖：绝不误触发 WindowCommand::StartDrag。
    let _ = rt.drain_window_commands();
    let body = tab_body_point(&rt, gid, slots[1]);
    real_drag_to(&mut rt, body, Vec2::new(body.x + 24.0, body.y + 4.0));
    assert!(
        !rt.drain_window_commands()
            .contains(&WindowCommand::StartDrag),
        "dragging tab body must never trigger window StartDrag"
    );
    rt.key(AppKey::Escape, true, Modifiers::default());
    rt.frame(1.0 / 60.0);
}

// ============================================================================
// 自主对抗用例 15：看门狗 `tick_drag_watchdog` 异常中断（锁屏/DPI突变/物理松键）全链路自愈
// ============================================================================
#[test]
fn qa_15_watchdog_abnormal_interrupt_self_heals_shell_and_multi_window() {
    let (ws, gid, slots) = make_workspace(1, true, &[10, 20], WorkspacePolicy::default());
    let (app, _) = QaShellApp::new(ws, WorkspaceShellConfig::default());
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
    rt.frame(0.0);

    let (mut mw, main_plat_id) = make_headless_multi_window();
    let sec_id = PlatformWindowId(2);
    mw.register_headless_window(sec_id, WindowConfig::default());

    // 1. 锁屏中断自愈：真实起拖至窗外 TearOutPreview + 注入帧快照 + 副窗半透明 -> 锁屏看门狗一键清空残留。
    let start = tab_body_point(&rt, gid, slots[0]);
    let outside = Vec2::new(1240.0, 320.0);
    rt.app()
        .shell
        .borrow()
        .drag_coordinator()
        .lock()
        .expect("coord")
        .set_tear_out_frame_snapshot(Some(make_checkerboard_snapshot(16, 16)));
    real_drag_to(&mut rt, start, outside);
    mw.sync_window_drag_opacity(sec_id, 0.55);

    {
        let shell = rt.app().shell.borrow();
        let mut coord = shell.drag_coordinator().lock().expect("coord");
        coord.sync_ghost_to_multi_window(main_plat_id, &mut mw);
        assert!(mw.active_tear_out_snapshot().is_some());
        assert!((mw.window_drag_opacity(sec_id) - 0.55).abs() < 1e-4);

        let mut lock_input = WatchdogTickInput::healthy(32);
        lock_input.screen_locked = true;
        let verdict = mw.tick_drag_watchdog(&mut coord, lock_input);
        assert_eq!(
            verdict,
            WatchdogVerdict::CancelAndRollback(DragCancelReason::ScreenLocked)
        );
        assert_eq!(coord.active_drag_kind(), ActiveDragKind::None);
    }
    assert!(mw.active_drag_hud().is_none());
    assert!(mw.active_tear_out_snapshot().is_none());
    assert!((mw.window_drag_opacity(sec_id) - 1.0).abs() < 1e-4);

    // 清理外壳指针态后，再验证 DPI 突变中断自愈。
    rt.pointer_up(outside, PointerButton::Left);
    rt.frame(1.0 / 60.0);

    let start2 = tab_body_point(&rt, gid, slots[1]);
    real_drag_to(&mut rt, start2, outside);
    {
        let shell = rt.app().shell.borrow();
        let mut coord = shell.drag_coordinator().lock().expect("coord");
        coord.sync_ghost_to_multi_window(main_plat_id, &mut mw);
        let mut dpi_input = WatchdogTickInput::healthy(64);
        dpi_input.dpi_scale = Some(1.5);
        let verdict = mw.tick_drag_watchdog(&mut coord, dpi_input);
        assert_eq!(
            verdict,
            WatchdogVerdict::CancelAndRollback(DragCancelReason::DpiChanged {
                previous: 1.0,
                current: 1.5,
            })
        );
        assert_eq!(coord.active_drag_kind(), ActiveDragKind::None);
    }
    assert!(mw.active_drag_hud().is_none());
    rt.pointer_up(outside, PointerButton::Left);
    rt.frame(1.0 / 60.0);
}

// ============================================================================
// 自主对抗用例 16：嵌套深度达上限时按住 Alt 停靠安全拒收且绝不崩溃
// ============================================================================
#[test]
fn qa_16_max_nesting_depth_reached_alt_nest_rejected_gracefully_without_panic() {
    let policy = WorkspacePolicy {
        max_nesting_depth: 2,
        ..WorkspacePolicy::default()
    };

    let d2_gid = WorkspaceNodeId::new(202);
    let d1_gid = WorkspaceNodeId::new(201);
    let root_gid = WorkspaceNodeId::new(1);

    let d2_tree = LayoutNode::TabGroup(TabGroupNode::new(
        d2_gid,
        vec![TabSlot::page(SlotId::new(302), ContentId::new(302))],
    ));
    let d1_tree = LayoutNode::TabGroup(TabGroupNode::new(
        d1_gid,
        vec![TabSlot::nested(
            SlotId::new(301),
            d2_tree,
            Some("Depth2".to_owned()),
        )],
    ));
    let root_tree = LayoutNode::TabGroup(TabGroupNode::new(
        root_gid,
        vec![
            TabSlot::page(SlotId::new(1), ContentId::new(1)),
            TabSlot::nested(SlotId::new(2), d1_tree, Some("Depth1".to_owned())),
        ],
    ));

    let mut ws = Workspace::from_tree(WorkspaceWindowId::new(1), true, root_tree, policy)
        .expect("depth-2 workspace");
    ws.activate_tab(root_gid, SlotId::new(2))
        .expect("activate depth-1 nested");

    let (app, _) = QaShellApp::new(ws, WorkspaceShellConfig::default());
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 640.0));
    rt.frame(0.0);

    // 拖起顶层 Tab 1 进入深度 2 窗格中心并按住 Alt 尝试继续嵌套 -> 严禁崩溃，松手后深度绝不超过上限 2。
    let start = tab_body_point(&rt, root_gid, SlotId::new(1));
    let deep_center = Vec2::new(500.0, 360.0);
    real_drag_to(&mut rt, start, deep_center);
    rt.key(
        AppKey::Character('\0'),
        true,
        Modifiers {
            alt: true,
            ..Default::default()
        },
    );
    rt.frame(1.0 / 60.0);

    rt.pointer_up(deep_center, PointerButton::Left);
    rt.frame(1.0 / 60.0);

    let shell = rt.app().shell.borrow();
    assert!(
        shell.workspace().root().max_nesting_depth() <= 2,
        "Alt-nesting at max_nesting_depth=2 must never exceed policy limit, got {}",
        shell.workspace().root().max_nesting_depth()
    );
    let mut cids = shell.workspace().root().collect_content_ids();
    cids.sort_by_key(|c| c.raw());
    assert_eq!(
        cids,
        vec![ContentId::new(1), ContentId::new(302)],
        "all tabs must remain intact after max-depth Alt-nest rejection"
    );
}
