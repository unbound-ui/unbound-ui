//! 通用四级 `UiStateScope`、持久化弹窗尺寸协议与共享缩放会话底座无头集成测试（ADR-0113 / #1588）。

use std::collections::BTreeMap;

use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DEFAULT_RESIZE_CORNER_SIZE_DP,
    DEFAULT_RESIZE_EDGE_THICKNESS_DP, DirtyFlags, EventOutcome, PERSISTED_UI_STATE_SCHEMA_VERSION,
    PersistedPopupSize, PersistedUiStateSnapshot, PopupResizeSession, PopupSizeStore,
    ResizableSpec, ResizeBehaviorMode, ResizeEdges, ResizeHandle, UiStateScope, ViewBuilder,
    WidgetStateStore, WindowCommand, clamp_popup_size_to_bounds, compute_handle_rects,
    compute_resized_size,
};
use unbound_input::CursorKind;
use unbound_math::{Rect, Vec2};
use unbound_widgets::{PersistKey, Placement, overlay::OverlayEntry};

const POPUP_EPHEMERAL_KEY: u64 = 0xA112_0001;
const POPUP_SCOPED_KEY: u64 = 0xA112_0002;
const POPUP_SESSION_KEY: u64 = 0xA112_0003;
const POPUP_PERSISTENT_KEY: u64 = 0xA112_0004;
const POPUP_OVERFLOW_KEY: u64 = 0xA112_0005;

struct MinimalState {
    mount_ephemeral: bool,
}

struct MinimalApp;

impl Application for MinimalApp {
    type State = MinimalState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        MinimalState {
            mount_ephemeral: true,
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
        if state.mount_ephemeral {
            let _ = view.use_state::<u8>(POPUP_EPHEMERAL_KEY);
        }
    }
}

fn make_runtime() -> AppRuntime<MinimalApp> {
    AppRuntime::new(MinimalApp, Vec2::new(800.0, 600.0))
}

#[test]
fn four_tier_ui_state_scope_isolates_lifecycles_and_export() {
    let mut rt = make_runtime();
    let _ = rt.frame(1.0 / 60.0);

    let ephemeral_spec = ResizableSpec::new(UiStateScope::Ephemeral);
    let scoped_spec = ResizableSpec::new(UiStateScope::scoped(101, "tab-filter"));
    let session_spec = ResizableSpec::new(UiStateScope::session("quick-inspector"));
    let persistent_spec = ResizableSpec::new(UiStateScope::persistent("popup/viewer/settings"));

    // 分别在四级作用域写入期望尺寸
    rt.begin_popup_resize(
        POPUP_EPHEMERAL_KEY,
        &ephemeral_spec,
        ResizeHandle::Right,
        ResizeBehaviorMode::SingleEdge,
        Vec2::new(300.0, 200.0),
        Vec2::new(300.0, 200.0),
    );
    let _ = rt.update_popup_resize_preview(Vec2::new(380.0, 200.0));
    let commit_ephemeral = rt.commit_popup_resize().expect("ephemeral commit");
    assert!(!commit_ephemeral.marked_persistent_dirty);
    assert!(!rt.is_persisted_popup_sizes_dirty());

    rt.begin_popup_resize(
        POPUP_SCOPED_KEY,
        &scoped_spec,
        ResizeHandle::BottomRight,
        ResizeBehaviorMode::SingleEdge,
        Vec2::new(300.0, 200.0),
        Vec2::new(300.0, 200.0),
    );
    let _ = rt.update_popup_resize_preview(Vec2::new(420.0, 310.0));
    let commit_scoped = rt.commit_popup_resize().expect("scoped commit");
    assert!(!commit_scoped.marked_persistent_dirty);
    assert!(!rt.is_persisted_popup_sizes_dirty());

    rt.begin_popup_resize(
        POPUP_SESSION_KEY,
        &session_spec,
        ResizeHandle::Bottom,
        ResizeBehaviorMode::SingleEdge,
        Vec2::new(300.0, 200.0),
        Vec2::new(300.0, 200.0),
    );
    let _ = rt.update_popup_resize_preview(Vec2::new(300.0, 340.0));
    let commit_session = rt.commit_popup_resize().expect("session commit");
    assert!(!commit_session.marked_persistent_dirty);
    assert!(!rt.is_persisted_popup_sizes_dirty());

    rt.begin_popup_resize(
        POPUP_PERSISTENT_KEY,
        &persistent_spec,
        ResizeHandle::BottomRight,
        ResizeBehaviorMode::SingleEdge,
        Vec2::new(400.0, 300.0),
        Vec2::new(400.0, 300.0),
    );
    let _ = rt.update_popup_resize_preview(Vec2::new(520.0, 440.0));
    let commit_persistent = rt.commit_popup_resize().expect("persistent commit");
    assert!(commit_persistent.marked_persistent_dirty);
    assert!(rt.is_persisted_popup_sizes_dirty());

    // 导出快照仅允许包含 Persistent 层级，严禁泄露 Ephemeral / Scoped / Session
    let snapshot = rt.export_persisted_ui_state();
    assert_eq!(snapshot.schema_version, PERSISTED_UI_STATE_SCHEMA_VERSION);
    assert_eq!(snapshot.popup_sizes.len(), 1);
    let saved = snapshot
        .popup_sizes
        .get(&PersistKey::new("popup/viewer/settings"))
        .expect("persistent popup size must be exported");
    assert_eq!(*saved, PersistedPopupSize::new(520.0, 440.0));

    // 关闭（卸载）瞬态弹窗节点后，帧末自动回收 Ephemeral 尺寸；Session / Scoped / Persistent 保持存活
    rt.state_mut().mount_ephemeral = false;
    let _ = rt.resize(Vec2::new(800.0, 600.0));
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.resolve_popup_desired_size(POPUP_EPHEMERAL_KEY, &ephemeral_spec),
        None
    );
    assert_eq!(
        rt.resolve_popup_desired_size(POPUP_SCOPED_KEY, &scoped_spec),
        Some(Vec2::new(420.0, 310.0))
    );
    assert_eq!(
        rt.resolve_popup_desired_size(POPUP_SESSION_KEY, &session_spec),
        Some(Vec2::new(300.0, 340.0))
    );

    // 模拟冷重启：新运行时水合快照后仅恢复 Persistent，且水合本身不置脏标
    let mut rt2 = make_runtime();
    rt2.hydrate_persisted_ui_state(snapshot);
    assert!(!rt2.is_persisted_popup_sizes_dirty());
    assert_eq!(
        rt2.resolve_popup_desired_size(POPUP_PERSISTENT_KEY, &persistent_spec),
        Some(Vec2::new(520.0, 440.0))
    );
    assert_eq!(
        rt2.resolve_popup_desired_size(POPUP_SESSION_KEY, &session_spec),
        None
    );
    assert_eq!(
        rt2.resolve_popup_desired_size(POPUP_SCOPED_KEY, &scoped_spec),
        None
    );
}

#[test]
fn widget_state_store_release_scope_cascades_gc_for_scoped_popup_sizes() {
    let mut store = WidgetStateStore::new();
    let scope_a_1 = UiStateScope::scoped(10, "filter-panel");
    let scope_a_2 = UiStateScope::scoped(10, "sort-panel");
    let scope_b_1 = UiStateScope::scoped(20, "filter-panel");
    let session = UiStateScope::session("global-inspector");
    let persistent = UiStateScope::persistent("popup/viewer/hotkey-cheatsheet");

    assert!(
        store
            .popup_sizes_mut()
            .set(1, &scope_a_1, Vec2::new(420.0, 300.0))
    );
    assert!(
        store
            .popup_sizes_mut()
            .set(2, &scope_a_2, Vec2::new(360.0, 260.0))
    );
    assert!(
        store
            .popup_sizes_mut()
            .set(3, &scope_b_1, Vec2::new(500.0, 380.0))
    );
    assert!(
        store
            .popup_sizes_mut()
            .set(4, &session, Vec2::new(480.0, 320.0))
    );
    assert!(
        store
            .popup_sizes_mut()
            .set(5, &persistent, Vec2::new(560.0, 440.0))
    );
    assert_eq!(store.popup_sizes().scoped_entry_count(10), 2);
    assert_eq!(store.popup_sizes().scoped_entry_count(20), 1);

    // 直接调用 WidgetStateStore::release_scope(10) 必须级联清理 scope 10 下全部条目
    let _ = store.release_scope(10);
    assert_eq!(store.popup_sizes().scoped_entry_count(10), 0);
    assert_eq!(store.popup_sizes().get(1, &scope_a_1), None);
    assert_eq!(store.popup_sizes().get(2, &scope_a_2), None);

    // 其他作用域、Session 与 Persistent 条目必须丝毫不受影响
    assert_eq!(store.popup_sizes().scoped_entry_count(20), 1);
    assert_eq!(
        store.popup_sizes().get(3, &scope_b_1),
        Some(Vec2::new(500.0, 380.0))
    );
    assert_eq!(
        store.popup_sizes().get(4, &session),
        Some(Vec2::new(480.0, 320.0))
    );
    assert_eq!(
        store.popup_sizes().get(5, &persistent),
        Some(Vec2::new(560.0, 440.0))
    );
}

#[test]
fn snapshot_schema_v1_backward_compat_and_dirty_data_sanitization() {
    // 旧版 schema_version = 1 快照缺少 popup_sizes 字段时必须兼容反序列化
    let legacy_json = r#"{"schema_version":1,"scroll_offsets":{}}"#;
    let decoded: PersistedUiStateSnapshot =
        serde_json::from_str(legacy_json).expect("legacy snapshot must deserialize");
    assert_eq!(decoded.schema_version, 1);
    assert!(decoded.popup_sizes.is_empty());

    // 空 popup_sizes 序列化时自动跳过，保持向后兼容
    let re_encoded = serde_json::to_string(&decoded).expect("serialize empty snapshot");
    assert!(!re_encoded.contains("popup_sizes"));

    // 注入脏数据（NaN / Inf / 0 / 负数）与合法数据混合水合
    let mut dirty_entries = BTreeMap::new();
    dirty_entries.insert(
        PersistKey::new("popup/bad/nan"),
        PersistedPopupSize::new(f32::NAN, 300.0),
    );
    dirty_entries.insert(
        PersistKey::new("popup/bad/inf"),
        PersistedPopupSize::new(400.0, f32::INFINITY),
    );
    dirty_entries.insert(
        PersistKey::new("popup/bad/neg-inf"),
        PersistedPopupSize::new(f32::NEG_INFINITY, 300.0),
    );
    dirty_entries.insert(
        PersistKey::new("popup/bad/zero"),
        PersistedPopupSize::new(0.0, 300.0),
    );
    dirty_entries.insert(
        PersistKey::new("popup/bad/negative"),
        PersistedPopupSize::new(400.0, -24.0),
    );
    dirty_entries.insert(
        PersistKey::new("popup/good/cheatsheet"),
        PersistedPopupSize::new(720.0, 540.0),
    );

    let snap = PersistedUiStateSnapshot {
        popup_sizes: dirty_entries,
        ..PersistedUiStateSnapshot::default()
    };

    let mut rt = make_runtime();
    rt.hydrate_persisted_ui_state(snap);
    let exported = rt.export_persisted_ui_state();
    assert_eq!(exported.popup_sizes.len(), 1);
    assert_eq!(
        exported
            .popup_sizes
            .get(&PersistKey::new("popup/good/cheatsheet")),
        Some(&PersistedPopupSize::new(720.0, 540.0))
    );

    // 期望尺寸 vs 有效尺寸分离：主窗临时缩小只钳制 effective_size，不污染 desired_size
    let spec = ResizableSpec::new(UiStateScope::persistent("popup/good/cheatsheet"))
        .with_size_bounds(Vec2::new(360.0, 220.0), Vec2::new(860.0, 900.0));
    let desired = rt
        .resolve_popup_desired_size(POPUP_PERSISTENT_KEY, &spec)
        .expect("desired size present");
    assert_eq!(desired, Vec2::new(720.0, 540.0));

    let effective_small_vp = spec
        .resolve_effective_size(desired, Vec2::new(600.0, 400.0), 16.0)
        .expect("effective size in small viewport");
    assert_eq!(effective_small_vp, Vec2::new(568.0, 368.0));

    // 极端小视口（小于 min_size）下也安全收敛不 panic
    let effective_tiny_vp = clamp_popup_size_to_bounds(
        desired,
        Vec2::new(360.0, 220.0),
        Vec2::new(860.0, 900.0),
        Vec2::new(240.0, 180.0),
        16.0,
    )
    .expect("effective size in tiny viewport");
    assert_eq!(effective_tiny_vp, Vec2::new(208.0, 148.0));

    // 恢复大视口后，desired_size 仍原封不动为 720x540
    assert_eq!(
        rt.resolve_popup_desired_size(POPUP_PERSISTENT_KEY, &spec),
        Some(Vec2::new(720.0, 540.0))
    );
}

#[test]
fn preview_commit_isolation_cursor_lock_native_popup_suppression_and_double_click_reset() {
    let mut rt = make_runtime();
    let mut entry =
        OverlayEntry::popover(POPUP_OVERFLOW_KEY, 0, Rect::new(720.0, 480.0, 320.0, 240.0));
    entry.prefer_native_popup = true;
    rt.open_overlay(entry);
    let _ = rt.frame(1.0 / 60.0);
    // 消费首帧生成的原生弹出窗同步命令
    let _ = rt.drain_window_commands();

    let key = PersistKey::new("popup/viewer/hotkey-cheatsheet");
    let spec = ResizableSpec::new(UiStateScope::persistent(key.clone()))
        .with_size_bounds(Vec2::new(360.0, 220.0), Vec2::new(860.0, 900.0));

    // 预先写入一个旧的持久化尺寸
    let mut initial_snap = PersistedUiStateSnapshot::default();
    initial_snap
        .popup_sizes
        .insert(key.clone(), PersistedPopupSize::new(460.0, 320.0));
    rt.hydrate_persisted_ui_state(initial_snap);
    assert!(!rt.is_persisted_popup_sizes_dirty());

    // 启动 TopLeft 拖拽缩放
    let cursor = rt.begin_popup_resize(
        POPUP_PERSISTENT_KEY,
        &spec,
        ResizeHandle::TopLeft,
        ResizeBehaviorMode::SingleEdge,
        Vec2::new(300.0, 240.0),
        Vec2::new(460.0, 320.0),
    );
    assert_eq!(cursor, CursorKind::ResizeNorthWestSouthEast);
    assert_eq!(rt.cursor(), CursorKind::ResizeNorthWestSouthEast);
    assert!(rt.is_popup_resizing());
    assert!(rt.is_popup_resizing_node(POPUP_PERSISTENT_KEY));
    assert!(rt.is_native_popup_sync_suppressed());

    // 向左上拖拽（dx = -80, dy = -60）-> 宽 +80、高 +60 => 540 x 380
    let preview = rt
        .update_popup_resize_preview(Vec2::new(220.0, 180.0))
        .expect("preview updated");
    assert_eq!(preview, Vec2::new(540.0, 380.0));
    // 拖拽期间 Preview 屏蔽外部覆盖，且不置持久化脏标
    assert_eq!(
        rt.resolve_popup_desired_size(POPUP_PERSISTENT_KEY, &spec),
        Some(Vec2::new(540.0, 380.0))
    );
    assert!(!rt.is_persisted_popup_sizes_dirty());
    assert_eq!(
        rt.export_persisted_ui_state().popup_sizes.get(&key),
        Some(&PersistedPopupSize::new(460.0, 320.0))
    );

    // 指针滑出热区到空白处仍必须保持 Resize 光标锁定不闪烁
    let _ = rt.pointer_move(Vec2::new(10.0, 10.0));
    assert_eq!(rt.cursor(), CursorKind::ResizeNorthWestSouthEast);

    // 拖拽期间即使主窗尺寸变化，sync_native_popups 也必须被抑制（禁止发 SyncNativePopup）
    let _ = rt.resize(Vec2::new(760.0, 560.0));
    let _ = rt.frame(1.0 / 60.0);
    let cmds_during_drag = rt.drain_window_commands();
    assert!(
        !cmds_during_drag
            .iter()
            .any(|cmd| matches!(cmd, WindowCommand::SyncNativePopup { .. })),
        "native popup sync must be suppressed while popup resize drag is active"
    );

    // 指针释放提交：一次性写入存储、置位脏标、解除光标锁定与原生窗抑制
    let commit = rt.commit_popup_resize().expect("commit must succeed");
    assert_eq!(commit.committed_size, Vec2::new(540.0, 380.0));
    assert!(commit.marked_persistent_dirty);
    assert!(!rt.is_popup_resizing());
    assert!(!rt.is_native_popup_sync_suppressed());
    assert!(rt.is_persisted_popup_sizes_dirty());
    assert!(rt.take_persisted_popup_sizes_dirty());
    assert!(!rt.is_persisted_popup_sizes_dirty());
    assert_eq!(rt.persisted_popup_sizes_revision(), 1);
    assert_eq!(
        rt.export_persisted_ui_state().popup_sizes.get(&key),
        Some(&PersistedPopupSize::new(540.0, 380.0))
    );

    // 禁用 double_click_reset 时双击复位必须被忽略
    let no_reset_spec = spec.clone().with_double_click_reset(false);
    assert_eq!(
        rt.reset_popup_size(POPUP_PERSISTENT_KEY, &no_reset_spec),
        None
    );
    assert!(!rt.is_persisted_popup_sizes_dirty());

    // 启用 double_click_reset 时双击复位清除记录并再次置位持久化脏标
    let reset = rt
        .reset_popup_size(POPUP_PERSISTENT_KEY, &spec)
        .expect("double click reset must succeed");
    assert!(reset.removed_existing);
    assert!(reset.marked_persistent_dirty);
    assert!(rt.is_persisted_popup_sizes_dirty());
    assert_eq!(rt.persisted_popup_sizes_revision(), 2);
    assert_eq!(
        rt.resolve_popup_desired_size(POPUP_PERSISTENT_KEY, &spec),
        None
    );
    assert!(rt.export_persisted_ui_state().popup_sizes.is_empty());
}

#[test]
fn cancel_drag_discards_preview_without_polluting_store_or_dirty_flag() {
    let mut store = PopupSizeStore::new();
    let mut session = PopupResizeSession::new();
    let spec = ResizableSpec::new(UiStateScope::persistent("popup/diagnostics/unknown-fields"))
        .with_size_bounds(Vec2::new(300.0, 200.0), Vec2::new(900.0, 700.0));
    assert!(store.set(77, &spec.scope, Vec2::new(420.0, 300.0)));
    let _ = store.take_persistent_dirty();

    let _ = session.begin_drag(
        77,
        &spec,
        ResizeHandle::Right,
        ResizeBehaviorMode::SymmetricCenter,
        Vec2::new(500.0, 300.0),
        Vec2::new(420.0, 300.0),
    );
    // 对称缩放：右边右移 +50 => 宽 +100 => 520
    assert_eq!(
        session.drag_to_preview(Vec2::new(550.0, 300.0)),
        Some(Vec2::new(520.0, 300.0))
    );
    assert_eq!(
        session.resolve_desired_size(77, &spec, &store),
        Some(Vec2::new(520.0, 300.0))
    );

    // 取消拖拽：回退到原值 420x300 且脏标为 false
    assert!(session.cancel_drag().is_some());
    assert!(!session.is_dragging());
    assert!(!store.is_persistent_dirty());
    assert_eq!(
        session.resolve_desired_size(77, &spec, &store),
        Some(Vec2::new(420.0, 300.0))
    );
}

#[test]
fn anchored_auto_edges_symmetric_math_and_inset_handle_rects() {
    // TopEnd（右下角按钮上方锚定）仅启用 Left / Top / TopLeft 3 向
    let top_end_mask = ResizeEdges::AutoFromPlacement.resolve_mask_for_anchored(Placement::TopEnd);
    let top_end_handles = ResizeEdges::handles_from_mask(top_end_mask);
    assert_eq!(
        top_end_handles,
        vec![ResizeHandle::TopLeft, ResizeHandle::Top, ResizeHandle::Left]
    );

    // 反向增量：Left 向左拖 -60dp 宽 +60dp；Top 向上拖 -40dp 高 +40dp
    let resized_anchored = compute_resized_size(
        Vec2::new(440.0, 300.0),
        ResizeHandle::TopLeft,
        Vec2::new(-60.0, -40.0),
        ResizeBehaviorMode::SingleEdge,
        Vec2::new(360.0, 220.0),
        Vec2::new(860.0, 900.0),
    );
    assert_eq!(resized_anchored, Vec2::new(500.0, 340.0));

    // 居中模态对称缩放：BottomRight 右下拖 (+30, +25) => 宽 +60、高 +50
    let resized_modal = compute_resized_size(
        Vec2::new(500.0, 400.0),
        ResizeHandle::BottomRight,
        Vec2::new(30.0, 25.0),
        ResizeBehaviorMode::SymmetricCenter,
        Vec2::new(300.0, 200.0),
        Vec2::new(900.0, 800.0),
    );
    assert_eq!(resized_modal, Vec2::new(560.0, 450.0));

    // 所有手柄热区必须严格内嵌在 popup_rect 内部（满足 Light-Dismiss 子树保护不变量）
    let popup_rect = Rect::new(100.0, 80.0, 440.0, 320.0);
    let all_mask = ResizeEdges::AutoFromPlacement.resolve_mask_for_centered_modal();
    let handle_rects = compute_handle_rects(
        popup_rect,
        all_mask,
        DEFAULT_RESIZE_EDGE_THICKNESS_DP,
        DEFAULT_RESIZE_CORNER_SIZE_DP,
    );
    assert_eq!(handle_rects.len(), 8);
    for (handle, rect) in handle_rects {
        assert!(
            rect.origin.x >= popup_rect.origin.x
                && rect.origin.y >= popup_rect.origin.y
                && rect.max().x <= popup_rect.max().x
                && rect.max().y <= popup_rect.max().y,
            "handle {handle:?} rect {rect:?} must stay strictly inside popup_rect {popup_rect:?}"
        );
        // 子节点键派生与反解必须闭环
        let node_key = handle.handle_node_key(POPUP_PERSISTENT_KEY);
        assert_eq!(
            ResizeHandle::decode_handle_node_key(POPUP_PERSISTENT_KEY, node_key),
            Some(handle)
        );
    }
}
