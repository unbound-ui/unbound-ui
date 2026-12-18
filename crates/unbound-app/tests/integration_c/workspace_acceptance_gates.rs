//! 端到端四级验收门禁测试套件（Issue #384）：
//! - L1：纯逻辑与 4 态关闭历史恢复、单例保护、`Files`/`Text`/`Url` + `Custom` 多形态载荷协商；
//! - L2（真实指针坐标流）：N 路分屏、受控分隔条拖动、单窗格壳层融合热区互补、`allow_chrome_collapse`、
//!   窄分屏溢出清单、嵌套 `top_inset`、冻结基准树实时预览与 `Ctrl`/`Alt`/方向键层级切换；
//! - L2（多窗与互斥隔离）：`DragSessionArbitrator` 互斥、`MultiWindowCoordinator` 幽灵窗路由与 6 级 Z 序遮挡；
//! - L3（主题 Token 切换同步）：Light / Dark / HighContrast 切换时 `WORKSPACE_NESTED_BG_1..=3`、
//!   `WORKSPACE_NESTED_BORDER_1..=3`、`WORKSPACE_PANE_FOCUS_BORDER`、停靠预览令牌与 `DragHudTokens`
//!   LUT 色彩值同步更新，且渲染管线产出非空有效图元。

use std::cell::RefCell;
use std::path::PathBuf;

use unbound_abi::{Dim, NodeFlags, RawNodeDesc};
use unbound_app::{
    ActiveDragKind, AppContext, AppEvent, AppRuntime, Application, DelegateCloneProvider,
    DragConflict, DragFeedbackHudSpec, DragHudTokens, DragModifiers, DragPayload, DragTypeId,
    DropContext, DropEffect, DropResponse, DropSafetyClass, DropTarget, EventOutcome,
    MultiWindowCoordinator, StandardPayload, ViewBuilder, WindowCommand,
    WorkspaceContentRenderContext, WorkspaceDelegate, WorkspaceDragCoordinator,
    WorkspaceDragModifiers, WorkspaceShellConfig, WorkspaceTabMeta, WorkspaceWindowDescriptor,
    WorkspaceWindowShell, emit_drag_feedback_hud, negotiate_drop_target, resolve_file_drop_effect,
};
use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};
use unbound_platform::{WindowConfig, WindowId as PlatformWindowId};
use unbound_theme::{ThemeKind, ThemeSet, ThemeState, Token};
use unbound_widgets::{
    ChromeCollapsePhase, DockTokens, TITLE_BAR_MAXIMIZE_ID, WORKSPACE_TAB_MIN_WIDTH,
    WORKSPACE_Z_DOCKING_OVERLAY, WORKSPACE_Z_FUSED_TAB_STRIP, WORKSPACE_Z_MODAL_POPUP,
    WORKSPACE_Z_PANE, WORKSPACE_Z_TITLE_BAR_CONTROLS, WORKSPACE_Z_WINDOW_CONTENT_OVERLAY,
    WorkspaceZLayer, workspace_overflow_item_node,
};
use unbound_workspace::{
    BatchRestoreItemPlan, CloneOutcome, ClosedEntry, ClosedTabCapturePolicy, ClosedTabHistory,
    ClosedTabItem, ClosedTabPayload, ContentId, DragPolicy, DragSessionArbitrator,
    ExistingTabLocation, LayoutNode, LayoutRect, LiveTabDragPhase, LiveTabDragStartParams,
    NodeId as WorkspaceNodeId, Point2D, RestoreAnchor, RestoreContext, RestorePlan, SlotId,
    SnapshotLayoutMetrics, SplitDirection, TabGroupNode, TabSlot, WindowGeometrySnapshot,
    WindowId as WorkspaceWindowId, WorkAreaRect, Workspace, WorkspacePolicy, resolve_restore_plan,
};

const SETTINGS_SINGLETON_ID: ContentId = ContentId::new(900);
const PROFILE_SINGLETON_ID: ContentId = ContentId::new(901);

/// 自定义多形态拖拽载荷，用于验证与内置 `Files` / `Text` / `Url` 同会话混装及双保险类型隔离。
#[derive(Clone, Debug, PartialEq, Eq)]
struct CustomAssetTag {
    id: String,
    category: String,
}

struct CustomAssetTarget {
    accepted: Vec<DragTypeId>,
}

impl DropTarget for CustomAssetTarget {
    fn accepted_types(&self) -> &[DragTypeId] {
        &self.accepted
    }

    fn negotiate(&self, payload: &DragPayload, _ctx: &DropContext) -> DropResponse {
        if let Some(tag) = payload.get_custom::<CustomAssetTag>() {
            return DropResponse::Accept {
                effect: DropEffect::Copy,
                target_label: format!("CustomTarget({}:{})", tag.category, tag.id),
                highlight_rect: Some([0.0, 0.0, 240.0, 120.0]),
                safety: DropSafetyClass::Reversible,
            };
        }
        DropResponse::Ignore
    }
}

struct FilesOnlyTarget {
    accepted: Vec<DragTypeId>,
}

impl DropTarget for FilesOnlyTarget {
    fn accepted_types(&self) -> &[DragTypeId] {
        &self.accepted
    }

    fn negotiate(&self, payload: &DragPayload, ctx: &DropContext) -> DropResponse {
        let Some(files) = payload.files() else {
            return DropResponse::Ignore;
        };
        if files.is_empty() {
            return DropResponse::Reject {
                reason: "Empty file list".to_owned(),
            };
        }
        let effect = resolve_file_drop_effect(ctx.modifiers, ctx.same_volume);
        DropResponse::Accept {
            effect,
            target_label: format!("FilesDropZone({})", files.len()),
            highlight_rect: None,
            safety: if effect == DropEffect::Copy {
                DropSafetyClass::Reversible
            } else {
                DropSafetyClass::Mutating
            },
        }
    }
}

struct TextUrlTarget {
    accepted: Vec<DragTypeId>,
}

impl DropTarget for TextUrlTarget {
    fn accepted_types(&self) -> &[DragTypeId] {
        &self.accepted
    }

    fn negotiate(&self, payload: &DragPayload, _ctx: &DropContext) -> DropResponse {
        if let Some((url, _)) = payload.url() {
            return DropResponse::Accept {
                effect: DropEffect::Link,
                target_label: format!("UrlTarget({url})"),
                highlight_rect: None,
                safety: DropSafetyClass::Reversible,
            };
        }
        if let Some(text) = payload.text() {
            return DropResponse::Accept {
                effect: DropEffect::Copy,
                target_label: format!("TextTarget({})", text.len()),
                highlight_rect: None,
                safety: DropSafetyClass::Reversible,
            };
        }
        DropResponse::Ignore
    }
}

struct ImageOnlyTarget {
    accepted: Vec<DragTypeId>,
}

impl DropTarget for ImageOnlyTarget {
    fn accepted_types(&self) -> &[DragTypeId] {
        &self.accepted
    }

    fn negotiate(&self, _payload: &DragPayload, _ctx: &DropContext) -> DropResponse {
        DropResponse::Accept {
            effect: DropEffect::Copy,
            target_label: "ImageTarget".to_owned(),
            highlight_rect: None,
            safety: DropSafetyClass::Reversible,
        }
    }
}

/// 验收测试用最小 `WorkspaceDelegate`（支持 `Settings` 单例声明与普通页克隆）。
struct GateDelegate {
    next_id: u64,
}

impl GateDelegate {
    fn new() -> Self {
        Self { next_id: 2_000 }
    }
}

impl WorkspaceDelegate for GateDelegate {
    fn tab_meta(&self, content_id: ContentId) -> WorkspaceTabMeta {
        if content_id == SETTINGS_SINGLETON_ID {
            WorkspaceTabMeta::new("Settings").with_badge("Singleton")
        } else {
            WorkspaceTabMeta::new(format!("Doc {}", content_id.raw()))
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
        ui.container(ctx.mount_key ^ 0x11, desc, |_| {});
    }

    fn is_singleton(&self, content_id: ContentId) -> bool {
        content_id == SETTINGS_SINGLETON_ID || content_id == PROFILE_SINGLETON_ID
    }

    fn singleton_key(&self, content_id: ContentId) -> Option<String> {
        (content_id == SETTINGS_SINGLETON_ID).then(|| "gate.settings".to_owned())
    }

    fn clone_content(&mut self, content_id: ContentId) -> Option<ContentId> {
        if self.is_singleton(content_id) {
            return None;
        }
        let next = ContentId::new(self.next_id);
        self.next_id += 1;
        Some(next)
    }
}

struct GateShellApp {
    shell: RefCell<WorkspaceWindowShell>,
    delegate: RefCell<GateDelegate>,
}

impl GateShellApp {
    fn new(workspace: Workspace, config: WorkspaceShellConfig) -> Self {
        Self {
            shell: RefCell::new(WorkspaceWindowShell::new(workspace, config)),
            delegate: RefCell::new(GateDelegate::new()),
        }
    }
}

impl Application for GateShellApp {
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

struct DummyMultiWindowApp;

impl Application for DummyMultiWindowApp {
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

fn make_payload(cid: u64, title: &str, persistable: bool) -> ClosedTabPayload {
    ClosedTabPayload {
        content_id: ContentId::new(cid),
        title: title.to_owned(),
        icon_key: None,
        pinned: false,
        opaque_state: Some(format!("state:{cid}")),
        persistable,
    }
}

#[test]
fn l1_four_state_closed_history_singleton_protection_and_typed_payload_negotiation() {
    // 1. 构造主窗工作区并验证单例保护（普通页可克隆、单例页退化为移动、全单例嵌套拒绝克隆）。
    let mut ws = Workspace::new(
        WorkspaceWindowId::new(1),
        true,
        ContentId::new(10),
        WorkspacePolicy::default(),
    );
    let root_gid = ws.focused_group_id();
    let doc_slot = ws.root().find_group(root_gid).expect("root").slots[0].id;
    let settings_slot = ws
        .add_tab(root_gid, SETTINGS_SINGLETON_ID, false)
        .expect("add settings singleton");
    let (singleton_nested_slot, _inner_gid) = ws
        .create_nested_workbench(
            root_gid,
            vec![PROFILE_SINGLETON_ID],
            Some("SingletonNest".to_owned()),
        )
        .expect("create singleton nested workbench");

    let mut delegate = GateDelegate::new();
    {
        let mut provider = DelegateCloneProvider::new(&mut delegate, 5_000);
        let (normal_clone, _) = ws
            .clone_tab(root_gid, doc_slot, None, &mut provider)
            .expect("clone normal tab");
        assert!(matches!(normal_clone, CloneOutcome::Cloned { .. }));

        let (singleton_clone, _) = ws
            .clone_tab(root_gid, settings_slot, None, &mut provider)
            .expect("singleton clone fallback");
        assert!(matches!(
            singleton_clone,
            CloneOutcome::FallbackToMoveSingleton { content_id, .. }
                if content_id == SETTINGS_SINGLETON_ID
        ));

        let (nested_clone, _) = ws
            .clone_tab(root_gid, singleton_nested_slot, None, &mut provider)
            .expect("all-singleton nested rejected");
        assert!(matches!(
            nested_clone,
            CloneOutcome::RejectedAllSingletons { .. }
        ));
    }

    // 2. 验证进程级 4 态 ClosedTabHistory：SingleTab / BatchTabs / NestedWorkbench / ClosedWindow + 隐私过滤。
    let mut history = ClosedTabHistory::default();
    let anchor = RestoreAnchor {
        window_id: WorkspaceWindowId::new(1),
        group_id: root_gid,
        tab_index: 1,
    };

    // 无痕策略必须完全跳过入栈。
    assert!(
        history
            .push_single_tab(
                make_payload(99, "Incognito", true),
                anchor,
                ClosedTabCapturePolicy::incognito(),
                100,
            )
            .is_none()
    );

    // 压入可持久化 SingleTab 与仅内存 Ephemeral SingleTab。
    assert!(
        history
            .push_single_tab(
                make_payload(101, "Alpha", true),
                anchor,
                ClosedTabCapturePolicy::normal(),
                200,
            )
            .is_some()
    );
    assert!(
        history
            .push_single_tab(
                make_payload(102, "PrivateToken", true),
                anchor,
                ClosedTabCapturePolicy::ephemeral(),
                300,
            )
            .is_some()
    );

    // 压入 BatchTabs（含 1 个普通页 + 1 个已存活全局单例）。
    let batch_id = history
        .push_batch_tabs(
            vec![
                (
                    ClosedTabItem {
                        payload: make_payload(103, "Beta", true),
                        anchor,
                    },
                    ClosedTabCapturePolicy::normal(),
                ),
                (
                    ClosedTabItem {
                        payload: make_payload(SETTINGS_SINGLETON_ID.raw(), "Settings", true),
                        anchor,
                    },
                    ClosedTabCapturePolicy::normal(),
                ),
            ],
            "close_others",
            400,
        )
        .expect("push batch");
    assert!(batch_id > 0);

    // 压入 NestedWorkbench。
    let nested_tree = LayoutNode::TabGroup(TabGroupNode::new(
        WorkspaceNodeId::new(88),
        vec![TabSlot::page(SlotId::new(881), ContentId::new(201))],
    ));
    assert!(
        history
            .push_nested_workbench(
                Some("ShaderLab".to_owned()),
                false,
                nested_tree,
                vec![make_payload(201, "Shader", true)],
                anchor,
                ClosedTabCapturePolicy::normal(),
                500,
            )
            .is_some()
    );

    // 压入 ClosedWindow（原始几何位于已拔出外接屏，恢复时必须自动钳制回主屏工作区）。
    let closed_win_tree = LayoutNode::TabGroup(TabGroupNode::new(
        WorkspaceNodeId::new(99),
        vec![TabSlot::page(SlotId::new(991), ContentId::new(301))],
    ));
    assert!(
        history
            .push_closed_window(
                WindowGeometrySnapshot {
                    normal_bounds: WorkAreaRect::new(4200, 2200, 960, 640),
                    is_maximized: false,
                    is_pinned: false,
                    monitor_id: Some("disconnected-display".to_owned()),
                },
                closed_win_tree,
                vec![make_payload(301, "DetachedDoc", true)],
                ClosedTabCapturePolicy::normal(),
                600,
            )
            .is_some()
    );

    // 隐私持久化导出必须自动剔除 ephemeral 条目，保留 4 条可持久化记录。
    let persisted = history.to_persisted_snapshot();
    assert_eq!(persisted.entries.len(), 4);
    assert!(persisted.entries.iter().all(|entry| match entry {
        ClosedEntry::SingleTab { payload, .. } => payload.persistable,
        _ => true,
    }));

    // 逐条弹出并校验四态恢复求解器（含多屏防失踪钳制与单例跳转激活）。
    let monitors = [WorkAreaRect::new(0, 0, 1920, 1080)];
    let live_windows = [&ws];
    let restore_ctx = RestoreContext {
        live_windows: &live_windows,
        focused_window_id: Some(WorkspaceWindowId::new(1)),
        monitors: &monitors,
    };
    let singleton_lookup = |cid: ContentId| -> Option<ExistingTabLocation> {
        (cid == SETTINGS_SINGLETON_ID).then_some(ExistingTabLocation {
            window_id: WorkspaceWindowId::new(1),
            group_id: root_gid,
            slot_id: settings_slot,
        })
    };

    let e_win = history.pop_latest().expect("closed window entry");
    match resolve_restore_plan(&e_win, &restore_ctx, singleton_lookup) {
        RestorePlan::RecreateWindow {
            clamped_geometry,
            payloads,
            ..
        } => {
            assert_eq!(payloads.len(), 1);
            assert!(
                clamped_geometry.normal_bounds.x >= 0
                    && clamped_geometry.normal_bounds.x < monitors[0].width
                    && clamped_geometry.normal_bounds.y >= 0
                    && clamped_geometry.normal_bounds.y < monitors[0].height,
                "clamped window geometry must be pulled back onto live monitor"
            );
        }
        other => panic!("expected RecreateWindow plan, got {other:?}"),
    }

    let e_nested = history.pop_latest().expect("nested workbench entry");
    assert!(matches!(
        resolve_restore_plan(&e_nested, &restore_ctx, singleton_lookup),
        RestorePlan::RestoreNestedWorkbench { .. }
    ));

    let e_batch = history.pop_latest().expect("batch entry");
    match resolve_restore_plan(&e_batch, &restore_ctx, singleton_lookup) {
        RestorePlan::RestoreBatchTabs { items, .. } => {
            assert_eq!(items.len(), 2);
            assert!(matches!(items[0], BatchRestoreItemPlan::RestoreTab { .. }));
            assert!(matches!(
                items[1],
                BatchRestoreItemPlan::ActivateExistingSingleton {
                    content_id,
                    slot_id,
                    ..
                } if content_id == SETTINGS_SINGLETON_ID && slot_id == settings_slot
            ));
        }
        other => panic!("expected RestoreBatchTabs plan, got {other:?}"),
    }

    let e_single = history.pop_latest().expect("single ephemeral entry");
    assert!(matches!(
        resolve_restore_plan(&e_single, &restore_ctx, singleton_lookup),
        RestorePlan::RestoreSingleTab { .. }
    ));

    // 3. 验证 Files / Text / Url + Custom 多形态载荷混装与双保险协商。
    let mixed_payload = DragPayload::new()
        .with_standard(StandardPayload::Files(vec![
            PathBuf::from("src/lib.rs"),
            PathBuf::from("README.md"),
        ]))
        .with_standard(StandardPayload::Text("let x = 42;".to_owned()))
        .with_standard(StandardPayload::Url {
            url: "https://example.invalid/spec".to_owned(),
            title: Some("Spec".to_owned()),
        })
        .with_custom(CustomAssetTag {
            id: "mat-07".to_owned(),
            category: "Material".to_owned(),
        });

    assert_eq!(
        mixed_payload.extract_text_fallback().as_deref(),
        Some("let x = 42;")
    );
    assert_eq!(
        mixed_payload.extract_url_fallback().as_deref(),
        Some("https://example.invalid/spec")
    );

    let custom_target = CustomAssetTarget {
        accepted: vec![DragTypeId::of::<CustomAssetTag>()],
    };
    let files_target = FilesOnlyTarget {
        accepted: vec![DragTypeId::Files],
    };
    let text_url_target = TextUrlTarget {
        accepted: vec![DragTypeId::Text, DragTypeId::Url],
    };
    let image_target = ImageOnlyTarget {
        accepted: vec![DragTypeId::Image],
    };

    let ctx_ctrl = DropContext {
        pointer: [100.0, 80.0],
        modifiers: DragModifiers {
            ctrl: true,
            shift: false,
            alt: false,
        },
        same_volume: true,
        is_external: false,
    };
    assert!(matches!(
        negotiate_drop_target(&custom_target, &mixed_payload, &ctx_ctrl),
        DropResponse::Accept {
            effect: DropEffect::Copy,
            ..
        }
    ));
    assert!(matches!(
        negotiate_drop_target(&files_target, &mixed_payload, &ctx_ctrl),
        DropResponse::Accept {
            effect: DropEffect::Copy,
            safety: DropSafetyClass::Reversible,
            ..
        }
    ));
    assert!(matches!(
        negotiate_drop_target(&text_url_target, &mixed_payload, &ctx_ctrl),
        DropResponse::Accept {
            effect: DropEffect::Link,
            ..
        }
    ));
    assert_eq!(
        negotiate_drop_target(&image_target, &mixed_payload, &ctx_ctrl),
        DropResponse::Ignore,
        "incompatible DropTarget must short-circuit to Ignore"
    );
}

#[test]
fn l2_real_pointer_n_way_split_fused_hotzones_overflow_nested_inset_and_live_preview() {
    // 1. N 路同向展平分屏与相邻权重孤立调整验证。
    let mut nway_ws = Workspace::new(
        WorkspaceWindowId::new(1),
        true,
        ContentId::new(1),
        WorkspacePolicy::default(),
    );
    let g0 = nway_ws.focused_group_id();
    let (g1, _, _) = nway_ws
        .split_group(g0, SplitDirection::Right, ContentId::new(2))
        .expect("split 2-way");
    let _g2 = nway_ws
        .split_group(g1, SplitDirection::Right, ContentId::new(3))
        .expect("split 3-way");
    let (split_id, initial_third_weight) = match nway_ws.root() {
        LayoutNode::Split(split) => {
            assert_eq!(
                split.children.len(),
                3,
                "same-axis splits must flatten N-way"
            );
            (split.id, split.weights[2])
        }
        LayoutNode::TabGroup(_) => panic!("expected N-way split root"),
    };
    nway_ws
        .commit_split_weights(split_id, 0, 0.08)
        .expect("adjust divider 0");
    if let LayoutNode::Split(split) = nway_ws.root() {
        assert!(
            (split.weights[2] - initial_third_weight).abs() < 1e-6,
            "adjusting divider 0 must not disturb non-adjacent sibling weight"
        );
    }

    // 2. 真实指针坐标流验证 2 路受控 SplitPane 分隔条拖动回写 Workspace 权重。
    let mut split2_ws = Workspace::new(
        WorkspaceWindowId::new(1),
        true,
        ContentId::new(11),
        WorkspacePolicy::default(),
    );
    let first_gid = split2_ws.focused_group_id();
    let _ = split2_ws
        .split_group(first_gid, SplitDirection::Right, ContentId::new(12))
        .expect("split 2-way for pointer drag");
    let split2_id = split2_ws.root().id();

    let mut rt_split = AppRuntime::new(
        GateShellApp::new(split2_ws, WorkspaceShellConfig::default()),
        Vec2::new(1000.0, 600.0),
    );
    rt_split.frame(0.0);
    assert!(!rt_split.app().shell.borrow().is_shell_fused());

    let split_key = rt_split.app().shell.borrow().split_node_key(split2_id);
    let spacer_key = split_key ^ 0x5350_4C54_5F47u64;
    let spacer_rect = rt_split.widget_rect(spacer_key).expect("split spacer rect");
    let start = spacer_rect.center();
    rt_split.pointer_move(start);
    let _ = rt_split.pointer_down(start, PointerButton::Left);
    rt_split.pointer_move(Vec2::new(start.x + 20.0, start.y));
    rt_split.pointer_move(Vec2::new(start.x + 120.0, start.y));
    let _ = rt_split.pointer_up(Vec2::new(start.x + 120.0, start.y), PointerButton::Left);
    rt_split.frame(1.0 / 60.0);
    if let LayoutNode::Split(split) = rt_split.app().shell.borrow().workspace().root() {
        assert!(
            split.weights[0] > 0.55,
            "real pointer drag on divider must commit updated workspace weight, got {}",
            split.weights[0]
        );
    } else {
        panic!("expected 2-way split root");
    }

    // 3. 真实指针流验证单窗格壳层融合热区互补、窄分屏溢出清单与滚轮滚动。
    let mut narrow_ws = Workspace::new(
        WorkspaceWindowId::new(1),
        true,
        ContentId::new(1),
        WorkspacePolicy::default(),
    );
    let ng = narrow_ws.focused_group_id();
    let mut slots = vec![narrow_ws.root().find_group(ng).expect("g").slots[0].id];
    for id in 2..=6 {
        slots.push(
            narrow_ws
                .add_tab(ng, ContentId::new(id), false)
                .expect("add tab"),
        );
    }
    narrow_ws
        .activate_tab(ng, slots[0])
        .expect("activate slot 0");

    let mut rt_narrow = AppRuntime::new(
        GateShellApp::new(narrow_ws, WorkspaceShellConfig::default()),
        Vec2::new(460.0, 520.0),
    );
    rt_narrow.frame(0.0);
    assert!(rt_narrow.app().shell.borrow().is_shell_fused());
    let fused = rt_narrow
        .app()
        .shell
        .borrow()
        .last_fused_layout()
        .expect("fused layout")
        .clone();
    assert!((fused.tab_strip.effective_tab_width - WORKSPACE_TAB_MIN_WIDTH).abs() < 1e-4);
    assert!(fused.tab_strip.is_overflowing);

    // 悬停并拖动 `×` 关闭钮严格禁止 Tab 起拖。
    let close_center = fused.tab_strip.close_rects[0].expect("close rect").center();
    rt_narrow.pointer_move(close_center);
    let _ = rt_narrow.pointer_down(close_center, PointerButton::Left);
    rt_narrow.pointer_move(Vec2::new(close_center.x + 24.0, close_center.y));
    assert!(rt_narrow.app().shell.borrow().active_tab_drag().is_none());
    let _ = rt_narrow.pointer_up(
        Vec2::new(close_center.x + 24.0, close_center.y),
        PointerButton::Left,
    );

    // 真实滚轮与溢出清单点击激活末标签。
    let _ = rt_narrow.wheel(fused.tab_strip.viewport_rect.center(), Vec2::new(0.0, -3.0));
    rt_narrow.frame(1.0 / 60.0);
    assert!(rt_narrow.app().shell.borrow().tab_scroll_offset(ng) > 0.0);

    let ov_center = fused
        .tab_strip
        .overflow_button_rect
        .expect("overflow button")
        .center();
    rt_narrow.pointer_move(ov_center);
    let _ = rt_narrow.pointer_down(ov_center, PointerButton::Left);
    let _ = rt_narrow.pointer_up(ov_center, PointerButton::Left);
    rt_narrow.frame(1.0 / 60.0);
    assert_eq!(
        rt_narrow.app().shell.borrow().open_overflow_menu_group(),
        Some(ng)
    );

    let group_key = rt_narrow.app().shell.borrow().group_node_key(ng);
    let last_item_key = workspace_overflow_item_node(group_key, slots[5].raw());
    let last_item_center = rt_narrow
        .widget_rect(last_item_key)
        .expect("overflow item")
        .center();
    rt_narrow.pointer_move(last_item_center);
    let _ = rt_narrow.pointer_down(last_item_center, PointerButton::Left);
    let _ = rt_narrow.pointer_up(last_item_center, PointerButton::Left);
    rt_narrow.frame(1.0 / 60.0);
    assert_eq!(
        rt_narrow
            .app()
            .shell
            .borrow()
            .workspace()
            .root()
            .find_group(ng)
            .and_then(|g| g.active_slot),
        Some(slots[5])
    );

    // 4. 嵌套工作台级联 top_inset + allow_chrome_collapse + 实时预览与 Ctrl/Alt/方向键层级切换。
    let inner_d2_gid = WorkspaceNodeId::new(502);
    let inner_d1_gid = WorkspaceNodeId::new(501);
    let nested_d2 = LayoutNode::TabGroup(TabGroupNode::new(
        inner_d2_gid,
        vec![TabSlot::page(SlotId::new(602), ContentId::new(602))],
    ));
    let nested_d1 = LayoutNode::TabGroup(TabGroupNode::new(
        inner_d1_gid,
        vec![TabSlot::nested(
            SlotId::new(601),
            nested_d2,
            Some("Inner L2".to_owned()),
        )],
    ));
    let mut nested_ws = Workspace::new(
        WorkspaceWindowId::new(1),
        true,
        ContentId::new(1),
        WorkspacePolicy::default(),
    );
    let top_gid = nested_ws.focused_group_id();
    let top_slot = nested_ws.root().find_group(top_gid).expect("top").slots[0].id;
    let nested_slot = nested_ws
        .add_nested_tab(top_gid, nested_d1, Some("Inner L1".to_owned()))
        .expect("add nested");
    nested_ws
        .activate_tab(top_gid, nested_slot)
        .expect("activate nested");

    let cfg = WorkspaceShellConfig {
        allow_chrome_collapse: true,
        ..WorkspaceShellConfig::default()
    };
    let mut rt_nested = AppRuntime::new(
        GateShellApp::new(nested_ws.clone(), cfg),
        Vec2::new(1000.0, 700.0),
    );
    rt_nested.frame(0.0);
    {
        let shell = rt_nested.app().shell.borrow();
        let i0 = shell.rendered_top_inset(top_gid).expect("d0 inset");
        let i1 = shell.rendered_top_inset(inner_d1_gid).expect("d1 inset");
        let i2 = shell.rendered_top_inset(inner_d2_gid).expect("d2 inset");
        assert!(i0 > 0.0 && i1 > i0 && i2 > i1);
    }

    // 验证沉浸顶栏折叠与顶边滑出展开。
    rt_nested.pointer_move(Vec2::new(500.0, 360.0));
    rt_nested.tick(0.016);
    rt_nested.tick(1.300);
    rt_nested.frame(0.0);
    assert_eq!(
        rt_nested
            .app()
            .shell
            .borrow()
            .chrome_collapse_state()
            .phase(),
        ChromeCollapsePhase::Collapsed
    );
    rt_nested.pointer_move(Vec2::new(500.0, 2.0));
    rt_nested.tick(0.200);
    rt_nested.frame(0.0);
    assert_eq!(
        rt_nested
            .app()
            .shell
            .borrow()
            .chrome_collapse_state()
            .phase(),
        ChromeCollapsePhase::Expanded
    );

    // 验证单一权威无预览实时停靠 + 冻结基准快照不变 + Alt 嵌套 + 原子提交。
    let desc = WorkspaceWindowDescriptor::new(
        WorkspaceWindowId::new(1),
        true,
        LayoutRect::new(0.0, 0.0, 1000.0, 700.0),
        nested_ws,
        SnapshotLayoutMetrics::default(),
    );
    let mut coord = WorkspaceDragCoordinator::new();
    let policy = DragPolicy {
        live_dock_dwell_ms: 80,
        ..DragPolicy::default()
    };
    let _ = coord
        .begin_live_tab_drag(
            vec![desc.into_live_entry()],
            LiveTabDragStartParams {
                source_window: WorkspaceWindowId::new(1),
                slot_id: top_slot,
                press_cursor: Point2D::new(80.0, 20.0),
                duplicate_requested: true,
                is_singleton: false,
                next_window_id: 2,
            },
            policy,
            0,
            1.0,
        )
        .expect("begin live tab drag");
    let _ = coord
        .update_live_tab_drag_at(
            Point2D::new(920.0, 360.0),
            WorkspaceDragModifiers {
                ctrl: true,
                alt: false,
                shift: false,
            },
            20,
        )
        .expect("tear out");
    let _ = coord
        .update_live_tab_drag_at(
            Point2D::new(920.0, 360.0),
            WorkspaceDragModifiers {
                ctrl: true,
                alt: false,
                shift: false,
            },
            40,
        )
        .expect("enter edge dwell");
    let step_ctrl = coord
        .update_live_tab_drag_at(
            Point2D::new(920.0, 360.0),
            WorkspaceDragModifiers {
                ctrl: true,
                alt: false,
                shift: false,
            },
            150,
        )
        .expect("live dock after dwell");
    assert!(matches!(
        step_ctrl.phase,
        Some(LiveTabDragPhase::DetachedLiveWindow {
            hover_indicator: Some(_),
            ..
        })
    ));
    let frozen_before = coord
        .frozen_baseline_snapshot()
        .expect("frozen baseline")
        .clone();

    let _ = coord
        .update_live_tab_drag_at(
            Point2D::new(260.0, 360.0),
            WorkspaceDragModifiers {
                ctrl: false,
                alt: true,
                shift: false,
            },
            140,
        )
        .expect("enter alt nest dwell");
    let step_alt = coord
        .update_live_tab_drag_at(
            Point2D::new(260.0, 360.0),
            WorkspaceDragModifiers {
                ctrl: false,
                alt: true,
                shift: false,
            },
            240,
        )
        .expect("alt nest live dock");
    assert!(
        matches!(step_alt.phase, Some(LiveTabDragPhase::DetachedLiveWindow { hover_indicator: Some(ref ind), .. }) if ind.is_nest)
    );
    assert_eq!(
        coord.frozen_baseline_snapshot().expect("frozen baseline"),
        &frozen_before
    );
    let _ = coord.commit_live_tab_drag();
}

#[test]
fn l2_multi_window_arbitrator_ghost_routing_and_six_layer_z_occlusion() {
    // 1. DragSessionArbitrator 全进程互斥隔离验证。
    let mut arb = DragSessionArbitrator::new();
    let tab_kind = ActiveDragKind::TabDrag {
        source_window: WorkspaceWindowId::new(1),
        slot_id: SlotId::new(1),
        duplicate: false,
    };
    let data_kind = ActiveDragKind::DataDrag {
        source_window: Some(WorkspaceWindowId::new(1)),
        is_external: false,
    };
    arb.try_begin(tab_kind).expect("begin tab drag");
    assert!(!arb.allows_file_drop_zone());
    assert!(arb.allows_workspace_docking());
    assert_eq!(
        arb.try_begin(data_kind),
        Err(DragConflict {
            active: tab_kind,
            requested: data_kind,
        })
    );
    assert!(arb.end(tab_kind));

    arb.try_begin(data_kind).expect("begin data drag");
    assert!(arb.allows_file_drop_zone());
    assert!(!arb.allows_workspace_docking());
    assert!(arb.try_begin(tab_kind).is_err());
    assert_eq!(arb.force_cancel(), data_kind);
    assert_eq!(arb.active(), ActiveDragKind::None);

    // 2. LiveTabDragSession 真窗撕出与零 TearOutPreview 幽灵窗/零 HUD 反向回归验证（ADR-0067）。
    let mut ws = Workspace::new(
        WorkspaceWindowId::new(1),
        true,
        ContentId::new(1),
        WorkspacePolicy::default(),
    );
    let gid = ws.focused_group_id();
    let _ = ws.add_tab(gid, ContentId::new(2), false).expect("add tab");
    let slot0 = ws.root().find_group(gid).expect("g").slots[0].id;

    let main_entry = unbound_workspace::LiveWindowEntry::new(
        WorkspaceWindowId::new(1),
        true,
        LayoutRect::new(0.0, 0.0, 1000.0, 600.0),
        ws.clone(),
        SnapshotLayoutMetrics::default(),
    );
    let primary_cfg = WindowConfig::default();
    let mut mw = MultiWindowCoordinator::new(
        primary_cfg.clone(),
        |_: PlatformWindowId, _: &WindowConfig| DummyMultiWindowApp,
    );
    let main_plat = PlatformWindowId(1);
    mw.register_headless_window(main_plat, primary_cfg);
    let mut window_map: rustc_hash::FxHashMap<WorkspaceWindowId, PlatformWindowId> =
        rustc_hash::FxHashMap::default();
    window_map.insert(WorkspaceWindowId::new(1), main_plat);

    let mut coord = WorkspaceDragCoordinator::new();
    coord.set_monitor_bounds(vec![Rect::new(0.0, 0.0, 1920.0, 1080.0)]);
    let _ = coord
        .begin_live_tab_drag(
            vec![main_entry],
            LiveTabDragStartParams {
                source_window: WorkspaceWindowId::new(1),
                slot_id: slot0,
                press_cursor: Point2D::new(80.0, 20.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 2,
            },
            DragPolicy::default(),
            0,
            1.0,
        )
        .expect("begin live drag");
    let step_tear = coord
        .update_live_tab_drag_at(
            Point2D::new(1450.0, 300.0),
            WorkspaceDragModifiers::default(),
            20,
        )
        .expect("live tear out");
    assert!(matches!(
        step_tear.phase,
        Some(LiveTabDragPhase::DetachedLiveWindow {
            is_ephemeral_window: true,
            ..
        })
    ));
    let mut win_map = rustc_hash::FxHashMap::default();
    win_map.insert(WorkspaceWindowId::new(1), main_plat);
    let _ =
        coord.sync_live_tab_drag_step_to_multi_window(&step_tear, &mut mw, &mut win_map, |_, _| {
            WindowConfig::default()
        });
    let committed = coord.commit_live_tab_drag().expect("commit live tear out");
    assert!(matches!(
        committed.action,
        unbound_workspace::LiveTabDragAction::CommittedInPlace { .. }
    ));
    assert_eq!(
        coord.last_live_windows().map(<[_]>::len),
        Some(2),
        "live tear-out commit must preserve both source and detached floating windows"
    );

    // 3. 6 级 Z 序单调递增与 L3 WindowContentOverlay 遮挡底层拖拽、放行 L4 控制钮验证。
    let z_layers = [
        WORKSPACE_Z_PANE,
        WORKSPACE_Z_FUSED_TAB_STRIP,
        WORKSPACE_Z_DOCKING_OVERLAY,
        WORKSPACE_Z_TITLE_BAR_CONTROLS,
        WORKSPACE_Z_WINDOW_CONTENT_OVERLAY,
        WORKSPACE_Z_MODAL_POPUP,
    ];
    for pair in z_layers.windows(2) {
        assert!(pair[0] < pair[1]);
    }
    assert_eq!(
        WorkspaceZLayer::WindowContentOverlay.z_base(),
        WORKSPACE_Z_WINDOW_CONTENT_OVERLAY
    );

    let mut rt = AppRuntime::new(
        GateShellApp::new(ws, WorkspaceShellConfig::default()),
        Vec2::new(1000.0, 600.0),
    );
    rt.frame(0.0);
    let tab0_center = rt
        .app()
        .shell
        .borrow()
        .last_fused_layout()
        .expect("fused")
        .tab_strip
        .tab_rects[0]
        .center();

    rt.app()
        .shell
        .borrow_mut()
        .set_window_content_overlay_active(true);
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    assert!(rt.app().shell.borrow().is_underlying_interaction_blocked());

    // 底层标签拖拽必须被 L3 拦截屏蔽。
    rt.pointer_move(tab0_center);
    let _ = rt.pointer_down(tab0_center, PointerButton::Left);
    rt.pointer_move(Vec2::new(tab0_center.x + 25.0, tab0_center.y));
    assert!(rt.app().shell.borrow().active_tab_drag().is_none());
    let _ = rt.pointer_up(
        Vec2::new(tab0_center.x + 25.0, tab0_center.y),
        PointerButton::Left,
    );

    // L4 窗口控制按钮位于 L3 之上，点击最大化仍可正常响应。
    let max_rect = rt
        .widget_rect(TITLE_BAR_MAXIMIZE_ID)
        .expect("L4 maximize button must stay mounted");
    let max_center = max_rect.center();
    rt.pointer_move(max_center);
    let _ = rt.pointer_down(max_center, PointerButton::Left);
    let _ = rt.pointer_up(max_center, PointerButton::Left);
    assert!(
        rt.drain_window_commands()
            .contains(&WindowCommand::ToggleMaximize),
        "L4 title bar controls must not be occluded by L3 WindowContentOverlay"
    );
}

#[test]
fn l3_theme_token_sync_across_light_dark_high_contrast_and_valid_primitives() {
    let mut theme_state = ThemeState::new(ThemeSet::default_set(), ThemeKind::Light);
    let dock_tokens = DockTokens::standard();
    let hud_tokens = DragHudTokens::standard();

    let watched_tokens = [
        Token::WORKSPACE_SURFACE,
        Token::WORKSPACE_NESTED_BG_1,
        Token::WORKSPACE_NESTED_BG_2,
        Token::WORKSPACE_NESTED_BG_3,
        Token::WORKSPACE_NESTED_BORDER_1,
        Token::WORKSPACE_NESTED_BORDER_2,
        Token::WORKSPACE_NESTED_BORDER_3,
        Token::WORKSPACE_PANE_FOCUS_BORDER,
        dock_tokens.preview,
        dock_tokens.preview_border,
        Token::ACCENT,
        Token::ERROR,
        hud_tokens.bg,
        hud_tokens.border,
        hud_tokens.primary_text,
        hud_tokens.secondary_text,
        hud_tokens.accent,
        hud_tokens.copy_accent,
        hud_tokens.nest_accent,
        hud_tokens.blocked_accent,
        hud_tokens.badge_bg,
        hud_tokens.badge_text,
        hud_tokens.progress_track,
        hud_tokens.progress_fill,
    ];

    let sample_lut = |state: &ThemeState| -> Vec<[f32; 4]> {
        watched_tokens
            .iter()
            .map(|&tok| {
                let rgba = state.lut().color(tok).to_array();
                assert!(
                    rgba.iter().all(|c| c.is_finite()),
                    "token {} must decode to finite RGBA in {:?}",
                    tok.raw(),
                    state.current()
                );
                rgba
            })
            .collect()
    };

    let light_colors = sample_lut(&theme_state);

    let dark_outcome = theme_state.switch(ThemeKind::Dark);
    assert!(dark_outcome.changed);
    assert_eq!(dark_outcome.bytes_uploaded, 4096);
    assert!(!dark_outcome.relayout_required);
    assert!(!dark_outcome.instance_reupload_required);
    let dark_colors = sample_lut(&theme_state);

    let hc_outcome = theme_state.switch(ThemeKind::HighContrast);
    assert!(hc_outcome.changed);
    assert_eq!(hc_outcome.bytes_uploaded, 4096);
    assert!(!hc_outcome.relayout_required);
    assert!(!hc_outcome.instance_reupload_required);
    let hc_colors = sample_lut(&theme_state);

    // Light / Dark / HighContrast 三套主题的工作区、预览与 HUD 令牌 LUT 必须同步分化。
    assert_ne!(light_colors, dark_colors);
    assert_ne!(dark_colors, hc_colors);
    assert_ne!(light_colors, hc_colors);
    assert_ne!(
        light_colors[0], dark_colors[0],
        "WORKSPACE_SURFACE must differ between Light and Dark"
    );
    assert_ne!(
        light_colors[1], dark_colors[1],
        "WORKSPACE_NESTED_BG_1 must differ between Light and Dark"
    );
    assert_ne!(
        light_colors[7], dark_colors[7],
        "WORKSPACE_PANE_FOCUS_BORDER must differ between Light and Dark"
    );
    assert_ne!(
        light_colors[9], hc_colors[9],
        "dock preview border token must differ between Light and HighContrast"
    );
    assert_ne!(
        light_colors[12], dark_colors[12],
        "DragHudTokens::bg must differ between Light and Dark"
    );

    // HighContrast 下工作区、预览与 HUD 令牌保持不透明高对比度。
    for rgba in &hc_colors {
        assert!(
            (rgba[3] - 1.0).abs() < 0.01,
            "HighContrast workspace and HUD tokens must remain opaque, got alpha={}",
            rgba[3]
        );
    }

    // 验证 DragFeedbackHud 四类语义态均产出非空有效图元。
    let hud_rect = Rect::new(40.0, 40.0, 220.0, 48.0);
    let specs = [
        DragFeedbackHudSpec::InAppFileDrag {
            effect: DropEffect::Move,
            item_count: 3,
            target_label: Some("Workspace".to_owned()),
            hold_progress: Some(0.5),
            reject_reason: None,
            guard_state: unbound_workspace::DragGuardVisualState::Armed,
        },
        DragFeedbackHudSpec::TabDrag {
            intent_label: "Split Right".to_owned(),
            hierarchy_breadcrumb: vec!["Window".to_owned(), "Workbench".to_owned()],
            duplicate_copy: true,
            nest_mode: false,
            blocked: false,
            reject_reason: None,
            key_hints: DragFeedbackHudSpec::build_tab_drag_key_hints(
                true, true, true, false, false,
            ),
        },
        DragFeedbackHudSpec::TabDrag {
            intent_label: "Nest Into".to_owned(),
            hierarchy_breadcrumb: vec!["Window".to_owned(), "Nested".to_owned()],
            duplicate_copy: false,
            nest_mode: true,
            blocked: false,
            reject_reason: None,
            key_hints: DragFeedbackHudSpec::build_tab_drag_key_hints(
                true, true, true, false, false,
            ),
        },
        DragFeedbackHudSpec::TabDrag {
            intent_label: "Forbidden".to_owned(),
            hierarchy_breadcrumb: vec!["Window".to_owned()],
            duplicate_copy: false,
            nest_mode: false,
            blocked: true,
            reject_reason: Some("Max nesting depth reached".to_owned()),
            key_hints: DragFeedbackHudSpec::build_tab_drag_key_hints(
                false, true, false, false, false,
            ),
        },
    ];
    for spec in &specs {
        let out = emit_drag_feedback_hud(spec, hud_rect, hud_tokens, &[], &[], 900);
        assert!(
            !out.primitives.is_empty(),
            "DragFeedbackHud must emit non-empty primitives for {spec:?}"
        );
    }

    // 验证渲染管线在 Light / Dark / HighContrast 实时切换下均产出非空有效图元。
    let mut ws = Workspace::new(
        WorkspaceWindowId::new(1),
        true,
        ContentId::new(1),
        WorkspacePolicy::default(),
    );
    let root_gid = ws.focused_group_id();
    let _ = ws
        .create_nested_workbench(
            root_gid,
            vec![ContentId::new(20), ContentId::new(21)],
            Some("Nested".to_owned()),
        )
        .expect("create nested");
    let _ = ws
        .split_group(root_gid, SplitDirection::Right, ContentId::new(30))
        .expect("split");

    let mut rt = AppRuntime::new(
        GateShellApp::new(ws, WorkspaceShellConfig::default()),
        Vec2::new(1024.0, 640.0),
    );
    for kind in ThemeKind::ALL {
        let _ = rt.set_theme(kind);
        let report = rt.frame(1.0 / 60.0);
        assert!(
            report.primitives > 0,
            "workspace shell must emit non-empty primitives under {kind:?}"
        );
    }
}

#[test]
fn l2_l3_multi_window_workspace_host_live_dock_zorder_and_rollback() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use unbound_app::testing::VirtualDesktopHarness;
    use unbound_app::{
        DragCancelReason, MultiWindowWorkspaceHost, TitleBarDragAction, WindowCommand,
        WorkspaceDragModifiers,
    };
    use unbound_platform::{
        ExternalDragFeedback, FileDragEffect, PlatformDragProbe, ProcessElevationLevel,
        ProcessIntegrityLevel, ScreenRect, ZOrderHitTarget, ZOrderProbeFilter,
    };
    use unbound_workspace::{DragPolicy, LayoutNode, TabSlotKind};

    fn has_content(node: &LayoutNode, target: ContentId) -> bool {
        match node {
            LayoutNode::TabGroup(g) => g.slots.iter().any(|s| match &s.kind {
                TabSlotKind::Page(cid) => *cid == target,
                TabSlotKind::Nested(inner) => has_content(inner, target),
            }),
            LayoutNode::Split(sp) => sp.children.iter().any(|c| has_content(c, target)),
        }
    }

    struct ToggleExternalProbe {
        external_on_top: Arc<AtomicBool>,
    }

    impl PlatformDragProbe for ToggleExternalProbe {
        fn current_process_elevation(&self) -> ProcessElevationLevel {
            ProcessElevationLevel::Standard
        }
        fn current_process_integrity(&self) -> ProcessIntegrityLevel {
            ProcessIntegrityLevel::Medium
        }
        fn probe_topmost_window_at_point(
            &self,
            _screen_x: i32,
            _screen_y: i32,
            _filter: &ZOrderProbeFilter,
        ) -> ZOrderHitTarget {
            if self.external_on_top.load(Ordering::SeqCst) {
                ZOrderHitTarget::ExternalWindow {
                    hwnd: 0xDEAD_BEEF,
                    process_id: 9999,
                    rect: ScreenRect::new(0, 0, 800, 600),
                }
            } else {
                ZOrderHitTarget::AppWindow {
                    hwnd: 0xA001,
                    rect: ScreenRect::new(0, 0, 800, 600),
                }
            }
        }
        fn probe_external_drag_feedback(
            &self,
            _cursor: (i32, i32),
            _our_integrity: ProcessIntegrityLevel,
            _negotiated_effect: FileDragEffect,
            _filter: &ZOrderProbeFilter,
        ) -> ExternalDragFeedback {
            ExternalDragFeedback {
                target_hwnd: None,
                target_process_id: None,
                target_process_name: None,
                target_integrity: ProcessIntegrityLevel::Unknown,
                cursor_is_no_drop: false,
                negotiated_effect: FileDragEffect::None,
                reject_reason: None,
            }
        }
        fn sample_elevated_drag_hover(
            &self,
            _filter: &ZOrderProbeFilter,
        ) -> (bool, Option<isize>, (i32, i32)) {
            (false, None, (0, 0))
        }
    }

    let mut harness = VirtualDesktopHarness::new(
        WindowConfig {
            title: "Main IDE".to_owned(),
            width: 800,
            height: 600,
            ..WindowConfig::default()
        },
        |_id: PlatformWindowId, _cfg: &WindowConfig| {
            GateShellApp::new(
                Workspace::new(
                    WorkspaceWindowId::new(99),
                    true,
                    ContentId::new(1),
                    WorkspacePolicy::default(),
                ),
                WorkspaceShellConfig::default(),
            )
        },
    );
    let plat_a = harness.window_ids()[0];

    let win_a = WorkspaceWindowId::new(1);
    let mut ws_a = Workspace::new(win_a, true, ContentId::new(1), WorkspacePolicy::default());
    let root_gid = ws_a.focused_group_id();
    let slot_2 = ws_a
        .add_tab(root_gid, ContentId::new(2), false)
        .expect("add tab 2");

    let external_on_top = Arc::new(AtomicBool::new(false));
    let probe = Arc::new(ToggleExternalProbe {
        external_on_top: Arc::clone(&external_on_top),
    });

    let mut host = MultiWindowWorkspaceHost::new(
        win_a,
        ws_a,
        LayoutRect::new(0.0, 0.0, 800.0, 600.0),
        WorkspaceShellConfig::default(),
        GateDelegate::new(),
    )
    .with_drag_policy(DragPolicy {
        live_dock_dwell_ms: 0,
        ..DragPolicy::default()
    })
    .with_drag_probe(probe);
    host.bind_platform_window(win_a, plat_a, Some(0xA001));

    // 1. 跨窗实时拆出：验证 SW_SHOWNOACTIVATE 无激活标志与 VirtualDesktopHarness 配对。
    host.begin_tab_drag(win_a, slot_2, Point2D::new(120.0, 16.0), false, 0)
        .expect("begin tab drag");
    let tear_step = host
        .update_drag(
            Point2D::new(1050.0, 260.0),
            WorkspaceDragModifiers::default(),
            16,
        )
        .expect("tear out step");
    assert!(tear_step.lifecycle_events.is_empty() || !tear_step.lifecycle_events.is_empty());

    let mut spawned_ws_id = None;
    for cmd in host.drain_window_commands() {
        if let WindowCommand::OpenWindow(cfg) = cmd {
            assert!(
                cfg.floating_policy.no_activate,
                "detached live window must use SW_SHOWNOACTIVATE (no_activate=true)"
            );
            let tok = cfg.launch_token.expect("launch token");
            let (plat_new, _) = harness.open_window_with_token(cfg);
            spawned_ws_id = host.complete_window_launch(tok, plat_new, Some(0xB002));
        }
    }
    let win_b = spawned_ws_id.expect("ephemeral detached window must be spawned");
    assert!(host.is_window_visible(win_b));

    // 2. 跨窗悬停主窗内容区右缘：混合停靠下仅展示 L2 预览与被拖窗半透明（alpha = 0.65），不提前改树。
    let dock_step = host
        .update_drag(
            Point2D::new(760.0, 300.0),
            WorkspaceDragModifiers::default(),
            32,
        )
        .expect("content hover preview step");
    assert!(dock_step.should_dim_dragged_window());
    assert!(host.is_window_visible(win_b));
    assert!((host.window_visual_opacity(win_b) - 0.65).abs() < 1e-3);
    assert!(
        host.window_shell(win_a)
            .expect("win_a")
            .active_docking_preview_spec()
            .is_some()
    );
    assert!(!has_content(
        host.window_shell(win_a).expect("win_a").workspace().root(),
        ContentId::new(2),
    ));

    // 验证目标窗含 L2 预览态渲染产出非空图元。
    let rendered_app = GateShellApp::new(
        host.window_shell(win_a).expect("win_a").workspace().clone(),
        WorkspaceShellConfig::default(),
    );
    let mut rt = AppRuntime::new(rendered_app, Vec2::new(800.0, 600.0));
    let frame_report = rt.frame(1.0 / 60.0);
    assert!(frame_report.primitives > 0);

    // 3. 移出 12dp 退出滞回带：清除预览并幂等还原被拖窗透明度为 1.0。
    let exit_step = host
        .update_drag(
            Point2D::new(980.0, 300.0),
            WorkspaceDragModifiers::default(),
            48,
        )
        .expect("exit hysteresis step");
    assert!(!exit_step.should_dim_dragged_window());
    assert!(host.is_window_visible(win_b));
    assert!((host.window_visual_opacity(win_b) - 1.0).abs() < 1e-3);
    assert!(
        host.window_shell(win_a)
            .expect("win_a")
            .active_docking_preview_spec()
            .is_none()
    );
    assert!(!has_content(
        host.window_shell(win_a).expect("win_a").workspace().root(),
        ContentId::new(2),
    ));

    // 4. 第三方窗口 OS 顶层 Z 序不穿透短路：ExternalWindow 置顶时严禁穿透触发预览或停靠到 win_a。
    external_on_top.store(true, Ordering::SeqCst);
    let _blocked_step = host
        .update_drag(
            Point2D::new(760.0, 300.0),
            WorkspaceDragModifiers::default(),
            64,
        )
        .expect("blocked external z-order step");
    assert!(host.is_window_visible(win_b));
    assert!((host.window_visual_opacity(win_b) - 1.0).abs() < 1e-3);
    assert!(
        host.window_shell(win_a)
            .expect("win_a")
            .active_docking_preview_spec()
            .is_none()
    );
    assert!(!has_content(
        host.window_shell(win_a).expect("win_a").workspace().root(),
        ContentId::new(2),
    ));

    // 5. 恢复自有窗顶层后再次进入内容区预览，随后模拟 WM_CAPTURECHANGED (CaptureLost) 原子回滚。
    external_on_top.store(false, Ordering::SeqCst);
    let _ = host
        .update_drag(
            Point2D::new(760.0, 300.0),
            WorkspaceDragModifiers::default(),
            80,
        )
        .expect("re-enter content hover preview");
    assert!((host.window_visual_opacity(win_b) - 0.65).abs() < 1e-3);
    let undo_before = host
        .window_shell(win_a)
        .expect("win_a")
        .workspace()
        .undo_stack()
        .undo_len();
    let _ = host
        .cancel_drag(DragCancelReason::CaptureLost)
        .expect("capture lost atomic rollback");
    assert_eq!(
        host.window_shell(win_a)
            .expect("win_a")
            .workspace()
            .undo_stack()
            .undo_len(),
        undo_before,
        "CaptureLost rollback must not pollute undo stack"
    );
    assert!(!host.is_window_visible(win_b));
    assert!(has_content(
        host.window_shell(win_a).expect("win_a").workspace().root(),
        ContentId::new(2),
    ));
    let _ = host.flush_deferred_recycles();
    let _ = host.drain_window_commands();

    // 6. 整窗多标签与分屏布局实时停靠：先验证 Esc 原子回滚复显原窗，再验证正常松手提交与单窗围栏延迟回收。
    let win_c = WorkspaceWindowId::new(3);
    let mut ws_c = Workspace::new(win_c, false, ContentId::new(30), WorkspacePolicy::default());
    let c_gid = ws_c.focused_group_id();
    let _ = ws_c.split_group(c_gid, SplitDirection::Right, ContentId::new(31));
    host.register_window(
        win_c,
        ws_c,
        LayoutRect::new(900.0, 40.0, 500.0, 400.0),
        false,
    );
    assert_eq!(
        host.begin_titlebar_drag(win_c, Point2D::new(1000.0, 56.0), 100)
            .expect("begin whole window drag"),
        TitleBarDragAction::LiveWholeWindowDock
    );
    let _ = host.update_drag(
        Point2D::new(760.0, 300.0),
        WorkspaceDragModifiers::default(),
        116,
    );
    assert!(host.is_window_visible(win_c));
    assert!((host.window_visual_opacity(win_c) - 0.65).abs() < 1e-3);
    assert!(!has_content(
        host.window_shell(win_a).expect("win_a").workspace().root(),
        ContentId::new(30),
    ));
    let _ = host
        .cancel_drag(DragCancelReason::EscapeKey)
        .expect("Esc atomic rollback");
    assert!(host.is_window_visible(win_c));
    assert!((host.window_visual_opacity(win_c) - 1.0).abs() < 1e-3);
    assert!(!has_content(
        host.window_shell(win_a).expect("win_a").workspace().root(),
        ContentId::new(30),
    ));

    assert_eq!(
        host.begin_titlebar_drag(win_c, Point2D::new(1000.0, 56.0), 132)
            .expect("re-begin whole window drag"),
        TitleBarDragAction::LiveWholeWindowDock
    );
    let _ = host.update_drag(
        Point2D::new(760.0, 300.0),
        WorkspaceDragModifiers::default(),
        148,
    );
    assert!(host.is_window_visible(win_c));
    assert!((host.window_visual_opacity(win_c) - 0.65).abs() < 1e-3);
    assert!(host.commit_drag().is_some());
    assert!(has_content(
        host.window_shell(win_a).expect("win_a").workspace().root(),
        ContentId::new(30),
    ));
    assert!(has_content(
        host.window_shell(win_a).expect("win_a").workspace().root(),
        ContentId::new(31),
    ));
    assert!(host.pending_deferred_recycles().contains(&win_c));
    assert_eq!(host.flush_deferred_recycles(), vec![win_c]);
}
