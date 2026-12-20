//! `ScrollableArea` 持久化导出、延迟滚动恢复票据与用户中断优先无头集成测试（ADR-0062）。

use std::cell::Cell;

use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, PersistedScrollEntry,
    PersistedUiStateSnapshot, ViewBuilder,
};
use unbound_math::{Rect, Vec2};
use unbound_widgets::{PersistKey, ScrollPersistence, ScrollableArea};

const LIST_AREA_ID: u64 = 0xA062_0001;
const EPHEMERAL_AREA_ID: u64 = 0xA062_0002;
const VIEWPORT: Rect = Rect::new(0.0, 0.0, 400.0, 200.0);

struct AsyncListState {
    content_height: f32,
    last_observed_offset: Cell<Vec2>,
    pending_scroll_to: Option<Vec2>,
}

struct AsyncListApp {
    initial_height: f32,
}

impl Application for AsyncListApp {
    type State = AsyncListState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        AsyncListState {
            content_height: self.initial_height,
            last_observed_offset: Cell::new(Vec2::ZERO),
            pending_scroll_to: None,
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        if let Some(target) = state.pending_scroll_to.take() {
            ctx.scroll_to(LIST_AREA_ID, target);
            return EventOutcome::new(DirtyFlags::LAYOUT.merge(DirtyFlags::PAINT));
        }
        match event {
            AppEvent::ScrollChanged { .. } | AppEvent::Tick { .. } | AppEvent::Resize { .. } => {
                EventOutcome::new(DirtyFlags::LAYOUT.merge(DirtyFlags::PAINT))
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        state
            .last_observed_offset
            .set(view.scroll_offset(LIST_AREA_ID));
        view.register_scroll_area(ScrollableArea::vertical(
            LIST_AREA_ID,
            VIEWPORT,
            state.content_height,
            ScrollPersistence::persist("tab:1/main"),
        ));
        view.register_scroll_area(ScrollableArea::vertical(
            EPHEMERAL_AREA_ID,
            Rect::new(420.0, 0.0, 200.0, 200.0),
            1200.0,
            ScrollPersistence::Ephemeral,
        ));
    }
}

fn make_runtime(initial_height: f32) -> AppRuntime<AsyncListApp> {
    AppRuntime::new(AsyncListApp { initial_height }, Vec2::new(800.0, 600.0))
}

#[test]
fn sync_export_and_hydrate_roundtrip_excludes_ephemeral() {
    let mut rt1 = make_runtime(2000.0);
    let _ = rt1.frame(1.0 / 60.0);
    rt1.state_mut().pending_scroll_to = Some(Vec2::new(0.0, 540.0));
    let _ = rt1.resize(Vec2::new(800.0, 600.0));
    let _ = rt1.frame(1.0 / 60.0);
    let _ = rt1.frame(1.0 / 60.0);

    let snap = rt1.export_persisted_ui_state();
    assert_eq!(snap.scroll_offsets.len(), 1);
    let entry = snap
        .scroll_offsets
        .get(&PersistKey::new("tab:1/main"))
        .expect("persisted key must exist");
    assert!((entry.y - 540.0).abs() < 1.0);

    // 冷重启到新运行时并水合
    let mut rt2 = make_runtime(2000.0);
    rt2.hydrate_persisted_ui_state(snap);
    let _ = rt2.frame(1.0 / 60.0);
    let _ = rt2.frame(1.0 / 60.0);

    assert!(!rt2.has_pending_scroll_restore(&PersistKey::new("tab:1/main")));
    assert!((rt2.state().last_observed_offset.get().y - 540.0).abs() < 1.0);
}

#[test]
fn deferred_ticket_survives_zero_content_frames_and_applies_when_loaded() {
    let key = PersistKey::new("tab:1/main");
    let mut snap = PersistedUiStateSnapshot::default();
    snap.scroll_offsets.insert(
        key.clone(),
        PersistedScrollEntry::from_vec2(Vec2::new(0.0, 780.0)),
    );

    // 冷启动首 3 帧异步目录尚未加载完成（content_height = 0）
    let mut rt = make_runtime(0.0);
    rt.hydrate_persisted_ui_state(snap);
    for _ in 0..3 {
        let _ = rt.resize(Vec2::new(800.0, 600.0));
        let _ = rt.frame(1.0 / 60.0);
    }
    assert!(
        rt.has_pending_scroll_restore(&key),
        "ticket must remain pending while content_height is 0"
    );
    // 未消费时导出快照必须保留原目标，不能回写为 0
    let mid_export = rt.export_persisted_ui_state();
    assert!((mid_export.scroll_offsets[&key].y - 780.0).abs() < 1.0);

    // 第 4 帧异步内容加载完成
    rt.state_mut().content_height = 2400.0;
    let _ = rt.resize(Vec2::new(800.0, 600.0));
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.frame(1.0 / 60.0);

    assert!(!rt.has_pending_scroll_restore(&key));
    assert!((rt.state().last_observed_offset.get().y - 780.0).abs() < 1.0);
}

#[test]
fn host_anchor_override_replaces_pending_scroll_target() {
    let key = PersistKey::new("tab:1/main");
    let mut snap = PersistedUiStateSnapshot::default();
    snap.scroll_offsets.insert(
        key.clone(),
        PersistedScrollEntry::from_vec2(Vec2::new(0.0, 600.0)),
    );

    let mut rt = make_runtime(0.0);
    rt.hydrate_persisted_ui_state(snap);
    let _ = rt.frame(1.0 / 60.0);
    assert!(rt.has_pending_scroll_restore(&key));

    // 内容加载后，宿主根据首可见条目锚点算出新偏移 912.0 并覆写票据
    rt.state_mut().content_height = 3000.0;
    rt.override_pending_scroll_target(&key, Vec2::new(0.0, 912.0));
    let _ = rt.resize(Vec2::new(800.0, 600.0));
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.frame(1.0 / 60.0);

    assert!(!rt.has_pending_scroll_restore(&key));
    assert!((rt.state().last_observed_offset.get().y - 912.0).abs() < 1.0);
}

#[test]
fn user_wheel_interrupts_and_cancels_pending_ticket() {
    let key = PersistKey::new("tab:1/main");
    let mut snap = PersistedUiStateSnapshot::default();
    snap.scroll_offsets.insert(
        key.clone(),
        PersistedScrollEntry::from_vec2(Vec2::new(0.0, 820.0)),
    );

    // 初始高度不足，票据处于等待状态
    let mut rt = make_runtime(300.0);
    rt.hydrate_persisted_ui_state(snap);
    let _ = rt.frame(1.0 / 60.0);
    assert!(rt.has_pending_scroll_restore(&key));

    // 用户在恢复完成前主动滚轮交互
    let _ = rt.wheel(Vec2::new(100.0, 100.0), Vec2::new(0.0, -1.0));
    assert!(
        !rt.has_pending_scroll_restore(&key),
        "user wheel must immediately cancel pending scroll restore ticket"
    );

    // 后续内容完全加载，绝不得跳回旧目标 820.0
    rt.state_mut().content_height = 2400.0;
    let _ = rt.resize(Vec2::new(800.0, 600.0));
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.frame(1.0 / 60.0);

    let y = rt.state().last_observed_offset.get().y;
    assert!(
        y < 150.0,
        "must not jump back to canceled target 820.0, got {y}"
    );
}

#[test]
fn timeout_and_content_ready_safely_clamp_and_consume_ticket() {
    let key = PersistKey::new("tab:1/main");
    let mut snap = PersistedUiStateSnapshot::default();
    snap.scroll_offsets.insert(
        key.clone(),
        PersistedScrollEntry::from_vec2(Vec2::new(0.0, 1500.0)),
    );

    // 最终内容总高度只有 500.0（最大合法偏移 300.0），小于保存的 1500.0
    let mut rt = make_runtime(500.0);
    rt.set_scroll_restore_timeout_ms(500);
    rt.hydrate_persisted_ui_state(snap);
    let _ = rt.frame(1.0 / 60.0);
    assert!(rt.has_pending_scroll_restore(&key));

    // 宿主显式标记内容已就绪（或超时后）应立即安全钳制至 300.0 并消费票据
    rt.mark_scroll_content_ready(&key);
    let _ = rt.tick_with_clock(0.6, 0.6);
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.frame(1.0 / 60.0);

    assert!(!rt.has_pending_scroll_restore(&key));
    assert!((rt.state().last_observed_offset.get().y - 300.0).abs() < 1.0);
}

#[test]
fn combined_workspace_and_ui_state_snapshot_roundtrip() {
    use std::collections::BTreeMap;
    use unbound_workspace::{
        ClosedTabHistory, ContentId, LayoutNode, NodeId, PrimaryClosePolicy, SlotId, TabGroupNode,
        TabSlot, WindowGeometrySnapshot, WindowId, WindowSessionSnapshot, WorkAreaRect,
        WorkspacePolicy, WorkspaceSessionSnapshot, restore_session_tolerant,
    };

    let mut ui_snapshot = PersistedUiStateSnapshot::default();
    ui_snapshot.scroll_offsets.insert(
        PersistKey::new("tab:1/main"),
        PersistedScrollEntry::from_vec2(Vec2::new(0.0, 640.0)),
    );
    let ui_json = serde_json::to_string(&ui_snapshot).expect("serialize ui snapshot");

    let root = LayoutNode::TabGroup(TabGroupNode::new(
        NodeId::new(1),
        vec![TabSlot::page(SlotId::new(1), ContentId::new(1))],
    ));
    let win_snap = WindowSessionSnapshot {
        window_id: WindowId::new(1),
        geometry: WindowGeometrySnapshot {
            normal_bounds: WorkAreaRect::new(0, 0, 1280, 800),
            is_maximized: false,
            is_pinned: false,
            monitor_id: None,
        },
        root,
        focused_group_id: NodeId::new(1),
        zoomed_group_id: None,
    };
    let mut payloads = BTreeMap::new();
    payloads.insert(ContentId::new(1), ui_json);

    let session = WorkspaceSessionSnapshot::new(
        PrimaryClosePolicy::ExitOrTrayAllWindows,
        win_snap,
        Vec::new(),
        &ClosedTabHistory::default(),
        payloads,
    );
    let serialized = serde_json::to_string(&session).expect("serialize session");
    let parsed: WorkspaceSessionSnapshot =
        serde_json::from_str(&serialized).expect("deserialize session");
    let restored = restore_session_tolerant(
        &parsed,
        &[WorkAreaRect::new(0, 0, 1920, 1080)],
        &WorkspacePolicy::default(),
        |_cid, raw| match raw {
            Some(s) => serde_json::from_str::<PersistedUiStateSnapshot>(s)
                .map(|_| ())
                .map_err(|e| e.to_string()),
            None => Err("missing payload".to_owned()),
        },
    )
    .expect("tolerant restore");

    let raw_payload = restored
        .primary_window
        .payloads
        .get(&ContentId::new(1))
        .expect("payload preserved");
    let restored_ui: PersistedUiStateSnapshot =
        serde_json::from_str(raw_payload).expect("decode ui payload");
    assert_eq!(restored_ui, ui_snapshot);
}

#[test]
fn scroll_to_and_reset_scroll_are_immediately_visible_before_flush() {
    let mut rt = make_runtime(2000.0);
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(rt.context().scroll_offset(LIST_AREA_ID), Vec2::ZERO);

    // 写入 scroll_to 后未经过下一帧 flush，立即读取应立即可见（且按当前 max_offset=1800 夹紧）
    rt.context_mut()
        .scroll_to(LIST_AREA_ID, Vec2::new(0.0, 480.0));
    assert_eq!(
        rt.context().scroll_offset(LIST_AREA_ID),
        Vec2::new(0.0, 480.0),
        "scroll_to write must be immediately readable before frame-end flush"
    );

    // 超界写入应按已注册滚动区域边界夹紧（height=2000, viewport=200 -> max=1800）
    rt.context_mut()
        .scroll_to(LIST_AREA_ID, Vec2::new(50.0, 9999.0));
    assert_eq!(
        rt.context().scroll_offset(LIST_AREA_ID),
        Vec2::new(0.0, 1800.0),
        "immediate scroll_to read-back must be clamped to scroll bounds"
    );

    // 写入 reset_scroll 后未经过 flush，立即读取应立即归零
    rt.context_mut().reset_scroll(LIST_AREA_ID);
    assert_eq!(
        rt.context().scroll_offset(LIST_AREA_ID),
        Vec2::ZERO,
        "reset_scroll write must immediately return zero before frame-end flush"
    );

    // 再写入 scroll_to 并执行真实帧 flush，状态仍保持一致
    rt.context_mut()
        .scroll_to(LIST_AREA_ID, Vec2::new(0.0, 320.0));
    assert_eq!(
        rt.context().scroll_offset(LIST_AREA_ID),
        Vec2::new(0.0, 320.0)
    );
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.context().scroll_offset(LIST_AREA_ID),
        Vec2::new(0.0, 320.0)
    );
}

