//! L2/L3 端到端集成测试：多窗虚拟桌面测试宿主（[`VirtualDesktopHarness`]）、
//! 多屏 DPI 协调、分屏中线拖拽与磁吸、Tab 拖拽 `Alt` 嵌套与滚轮/方向键层级切换、
//! `TearOutPreview` 幽灵窗与建窗、副窗 `500ms` 悬停回靠与空副窗回收、
//! `VirtualPlatformDnD` 跨权限/遮挡/中断回滚，以及 L3 虚拟桌面 Z 序合成图与手势取证包。

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use unbound_abi::RawNodeDesc;
use unbound_app::testing::{GestureEvidenceStageMetadata, VirtualDesktopHarness, VirtualMonitor};
use unbound_app::{
    AppContext, AppEvent, AppKey, Application, DirtyFlags, EventOutcome, GhostPurpose, Modifiers,
    SemanticAnchorTarget, TabDragPhase, TabDragStartParams, ViewBuilder, WindowDragStartParams,
    WorkspaceDragCommit, WorkspaceDragCoordinator, WorkspaceDragModifiers,
    WorkspaceWindowDescriptor,
};
use unbound_math::{Rect, Vec2};
use unbound_platform::{
    InboundDropStrategy, PlatformDragCategory, PlatformDragInterrupt, PlatformDragPayload,
    PlatformDragProbe, ProcessElevationLevel, ProcessIntegrityLevel, ScreenRect,
    VirtualExternalDropEvent, VirtualExternalTarget, WindowConfig, WindowId as PlatformWindowId,
    WindowPosition, WindowRole,
};
use unbound_widgets::button::emit_button;
use unbound_widgets::{ButtonDesc, ButtonVariant, DragHudTone, SplitPane};
use unbound_workspace::{
    ContentId, DockCandidate, LayoutRect, LevelStep, Point2D, SlotId, SnapshotLayoutMetrics,
    SplitDirection, WindowId as WorkspaceWindowId, Workspace, WorkspacePolicy,
};

const SPLIT_KEY: u64 = 40501;
const SPACER_KEY: u64 = SPLIT_KEY ^ 0x5350_4C54_5F47u64;
const PRIMARY_BTN_KEY: u64 = 40510;
const TARGET_BTN_KEY: u64 = 40511;

/// 通用虚拟桌面测试应用：支持按窗口标题区分视觉按钮，并记录按键/滚轮事件。
struct DesktopProbeApp {
    label: String,
    primary_variant: bool,
}

#[derive(Default)]
struct DesktopProbeState {
    keys: Vec<(AppKey, bool, Modifiers)>,
    wheels: Vec<Vec2>,
    drag_active: bool,
}

impl Application for DesktopProbeApp {
    type State = DesktopProbeState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        DesktopProbeState::default()
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        let dirty = match event {
            AppEvent::DragStart { .. } | AppEvent::Drag { .. } => {
                state.drag_active = true;
                DirtyFlags::PAINT
            }
            AppEvent::DragEnd { .. } | AppEvent::PointerUp { .. } => {
                state.drag_active = false;
                DirtyFlags::PAINT
            }
            AppEvent::Key {
                key,
                pressed,
                modifiers,
            } => {
                state.keys.push((key, pressed, modifiers));
                if pressed && key == AppKey::Escape {
                    state.drag_active = false;
                }
                DirtyFlags::PAINT
            }
            AppEvent::Wheel { delta, .. } => {
                state.wheels.push(delta);
                DirtyFlags::PAINT
            }
            _ => DirtyFlags::NONE,
        };
        EventOutcome::new(dirty)
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
        let mut src = ButtonDesc::new(Rect::new(24.0, 24.0, 160.0, 48.0), self.label.as_str());
        src.variant = if self.primary_variant {
            ButtonVariant::Primary
        } else {
            ButtonVariant::Secondary
        };
        let src_ctrl = view.ctx.control_state(PRIMARY_BTN_KEY, false, false);
        view.push(
            PRIMARY_BTN_KEY,
            emit_button(PRIMARY_BTN_KEY, &src, src_ctrl, &mut []),
        );

        let dst = ButtonDesc::new(Rect::new(220.0, 140.0, 200.0, 96.0), "TargetZone");
        let dst_ctrl = view.ctx.control_state(TARGET_BTN_KEY, false, false);
        view.push(
            TARGET_BTN_KEY,
            emit_button(TARGET_BTN_KEY, &dst, dst_ctrl, &mut []),
        );
    }
}

fn desktop_probe_factory(_id: PlatformWindowId, cfg: &WindowConfig) -> DesktopProbeApp {
    let primary_variant = cfg.role != WindowRole::Standard;
    DesktopProbeApp {
        label: cfg.title.clone(),
        primary_variant,
    }
}

/// 受控分屏测试应用，用于在虚拟桌面宿主中验证中线拖拽与等分磁吸。
struct ControlledSplitApp {
    initial_ratio: f32,
    shared_ratio: Arc<Mutex<f32>>,
    commit_log: Arc<Mutex<Vec<f32>>>,
}

struct ControlledSplitState {
    ratio: f32,
}

impl Application for ControlledSplitApp {
    type State = ControlledSplitState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        ControlledSplitState {
            ratio: self.initial_ratio,
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        let synced = *self.shared_ratio.lock().expect("lock");
        if (state.ratio - synced).abs() > 1e-6 {
            state.ratio = synced;
        }
        EventOutcome::default()
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let external = *self.shared_ratio.lock().expect("lock");
        let ratio = if (external - state.ratio).abs() > 1e-6 {
            external
        } else {
            state.ratio
        };
        let shared = Arc::clone(&self.shared_ratio);
        let commits = Arc::clone(&self.commit_log);
        let split = SplitPane::horizontal()
            .with_ratio(ratio)
            .with_handle_size(6.0)
            .on_ratio_commit(move |r| {
                *shared.lock().expect("lock") = r;
                commits.lock().expect("lock").push(r);
            });
        ui.split_pane_with(
            SPLIT_KEY,
            split,
            |first| {
                first.container(40521, RawNodeDesc::container().size(1200.0, 40.0), |_| {});
            },
            |second| {
                second.container(40522, RawNodeDesc::container().size(120.0, 40.0), |_| {});
            },
        );
    }
}

fn make_workspace(win_id: u64, is_main: bool, contents: &[u64]) -> (Workspace, Vec<SlotId>) {
    let mut ws = Workspace::new(
        WorkspaceWindowId::new(win_id),
        is_main,
        ContentId::new(contents[0]),
        WorkspacePolicy::default(),
    );
    let gid = ws.focused_group_id();
    let first_slot = ws.root().find_group(gid).expect("root group").slots[0].id;
    let mut slots = vec![first_slot];
    for &cid in &contents[1..] {
        let sid = ws
            .add_tab(gid, ContentId::new(cid), false)
            .expect("add tab");
        slots.push(sid);
    }
    (ws, slots)
}

fn unique_temp_dir(name: &str) -> PathBuf {
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    std::env::temp_dir().join(format!("unbound_vdh_{name}_{pid}_{nanos}"))
}

#[test]
fn multi_monitor_window_lifecycle_tokens_roles_and_empty_secondary_recycle() {
    let primary_cfg = WindowConfig {
        title: "Main".to_owned(),
        width: 1000,
        height: 600,
        position: WindowPosition::Physical { x: 100, y: 100 },
        ..WindowConfig::default()
    };
    let left_hidpi = VirtualMonitor::new(-1280, 0, 1280, 720)
        .with_scale_factor(1.5)
        .into_work_area();
    let primary_mon = VirtualMonitor::new(0, 0, 1920, 1080)
        .primary()
        .with_bottom_taskbar(40)
        .into_work_area();

    let mut harness = VirtualDesktopHarness::new(primary_cfg, desktop_probe_factory)
        .with_monitors([left_hidpi, primary_mon]);

    assert_eq!(harness.monitors().len(), 2);
    assert!(
        (harness.primary_runtime().context().effective_scale() - 1.0).abs() < 1e-4,
        "primary window on 1.0x monitor must have effective_scale=1.0"
    );

    // 在左侧负坐标 1.5x HiDPI 辅屏创建副窗并验证 WindowLaunchToken 配对。
    let sec_cfg = WindowConfig {
        title: "Secondary".to_owned(),
        width: 600,
        height: 400,
        position: WindowPosition::Physical { x: -1000, y: 80 },
        ..WindowConfig::default()
    };
    let (sec_id, sec_token) = harness.open_window_with_token(sec_cfg);
    assert_ne!(sec_token.raw(), 0);
    assert_eq!(harness.window_role(sec_id), Some(WindowRole::Standard));
    assert!(
        (harness
            .runtime(sec_id)
            .expect("secondary runtime")
            .context()
            .effective_scale()
            - 1.5)
            .abs()
            < 1e-4,
        "secondary window on 1.5x monitor must sync os_scale=1.5"
    );

    // 生成浮岛、TearOutPreview 与 DragProxy 幽灵窗并校验角色与用途路由。
    let island_id = harness.spawn_floating_island("Island", ScreenRect::new(200, 200, 240, 120));
    let tear_out_id = harness.spawn_ghost_window(
        GhostPurpose::TearOutPreview,
        "TearOut",
        ScreenRect::new(500, 220, 320, 200),
    );
    let hud_id = harness.spawn_ghost_window(
        GhostPurpose::DragProxy,
        "DragHud",
        ScreenRect::new(540, 260, 180, 40),
    );

    assert_eq!(
        harness.window_role(island_id),
        Some(WindowRole::FloatingIsland)
    );
    assert_eq!(
        harness.ghost_purpose(tear_out_id),
        Some(GhostPurpose::TearOutPreview)
    );
    assert_eq!(harness.ghost_purpose(hud_id), Some(GhostPurpose::DragProxy));
    assert_eq!(
        harness.ghosts_by_purpose(GhostPurpose::TearOutPreview),
        vec![tear_out_id]
    );
    assert_eq!(
        harness.ghosts_by_purpose(GhostPurpose::DragProxy),
        vec![hud_id]
    );

    // 验证诊断快照中的 Z 序：Standard -> FloatingIsland -> TearOutPreview -> DragProxy。
    let snap = harness.drag_snapshot();
    let z_of = |id: PlatformWindowId| {
        snap.windows
            .iter()
            .find(|w| w.id == id.0)
            .expect("window in snapshot")
            .z_order
    };
    assert!(z_of(sec_id) < z_of(island_id));
    assert!(z_of(harness.primary_window_id()) < z_of(island_id));
    assert!(z_of(island_id) < z_of(tear_out_id));
    assert!(z_of(tear_out_id) < z_of(hud_id));

    // 空副窗延迟回收：禁止回收主窗，预约回收空副窗并在帧尾安全移除。
    assert!(!harness.schedule_empty_secondary_close(harness.primary_window_id()));
    assert!(harness.schedule_empty_secondary_close(sec_id));
    let _ = harness.step_frame(1.0 / 60.0);
    assert!(harness.runtime(sec_id).is_none());
    assert!(harness.runtime(harness.primary_window_id()).is_some());
}

#[test]
fn split_pane_divider_staged_gesture_drag_and_snap_to_center() {
    let shared_ratio = Arc::new(Mutex::new(0.35f32));
    let commit_log = Arc::new(Mutex::new(Vec::<f32>::new()));
    let shared_clone = Arc::clone(&shared_ratio);
    let commits_clone = Arc::clone(&commit_log);

    let mut harness = VirtualDesktopHarness::new_with_size(
        1000,
        600,
        move |_: unbound_platform::WindowId, _: &WindowConfig| ControlledSplitApp {
            initial_ratio: 0.35,
            shared_ratio: Arc::clone(&shared_clone),
            commit_log: Arc::clone(&commits_clone),
        },
    );
    let _ = harness.step_frame(0.0);

    let primary_id = harness.primary_window_id();
    let spacer = harness
        .primary_runtime()
        .widget_rect(SPACER_KEY)
        .expect("split pane spacer rect");
    let start = spacer.center();

    // 开启有状态手势并平滑拖动分隔条至距中线 8px 处（<= 12px 磁吸阈值）。
    let begin = harness
        .gesture_begin(SemanticAnchorTarget::raw_window_point(
            primary_id.0,
            start.x,
            start.y,
        ))
        .expect("begin divider drag");
    assert!(begin.session_id.is_some());

    let moved = harness
        .gesture_move(
            SemanticAnchorTarget::raw_window_point(primary_id.0, 508.0, start.y),
            6,
        )
        .expect("move divider into center snap zone");
    assert_eq!(moved.frames_stepped, 6);
    assert!(commit_log.lock().expect("lock").is_empty());

    // 松手提交后吸附至等分 0.50。
    let _ = harness.gesture_commit().expect("commit divider drag");
    let _ = harness.step_frame(1.0 / 60.0);
    let final_ratio = *shared_ratio.lock().expect("lock");
    assert!(
        (final_ratio - 0.5).abs() < 1e-4,
        "divider dragged within magnetic snap threshold must snap to 0.5, got {final_ratio}"
    );
}

#[test]
fn tab_drag_alt_nest_wheel_arrow_levels_and_staged_evidence_bundle() {
    let mut harness = VirtualDesktopHarness::new_with_size(1000, 600, desktop_probe_factory);
    let _ = harness.step_frame(0.0);
    let primary_id = harness.primary_window_id();

    // 构造含 2 层嵌套的工作区并联动 WorkspaceDragCoordinator。
    let (mut ws, top_slots) = make_workspace(primary_id.0, true, &[1, 2]);
    let root_gid = ws.focused_group_id();
    let (_nested_slot, inner_gid) = ws
        .create_nested_workbench(
            root_gid,
            vec![ContentId::new(100), ContentId::new(101)],
            Some("Editor".to_owned()),
        )
        .expect("create nested workbench");
    let _ = ws
        .split_group(inner_gid, SplitDirection::Right, ContentId::new(102))
        .expect("split inner");

    let desc = WorkspaceWindowDescriptor::new(
        WorkspaceWindowId::new(primary_id.0),
        true,
        LayoutRect::new(0.0, 0.0, 1000.0, 600.0),
        ws,
        SnapshotLayoutMetrics::default(),
    );
    let mut coord = WorkspaceDragCoordinator::new();

    // 阶段 1：开启分阶段手势并记录首阶段取证。
    let begin = harness
        .gesture_begin(SemanticAnchorTarget::node(PRIMARY_BTN_KEY))
        .expect("begin tab gesture");
    let session_id = begin.session_id.clone().expect("session_id");
    let _ = harness
        .gesture_move(SemanticAnchorTarget::node(TARGET_BTN_KEY), 4)
        .expect("move onto target");

    let start_update = coord
        .begin_tab_drag(
            TabDragStartParams {
                source_window: WorkspaceWindowId::new(primary_id.0),
                slot_id: top_slots[0],
                tab_title: "Doc 1".to_owned(),
                is_singleton: false,
                all_singletons: false,
                pinned: false,
                press_cursor: Point2D::new(80.0, 18.0),
                current_cursor: Point2D::new(250.0, 300.0),
                modifiers: WorkspaceDragModifiers::default(),
                tear_out_size: None,
                now_ms: harness.clock().now_ms(),
                dpi_scale: 1.0,
            },
            vec![desc],
        )
        .expect("begin workspace tab drag");
    harness.sync_workspace_drag_update(&start_update);
    let _ = harness.capture_stage("begin").expect("capture begin");

    // 阶段 2：按住 Alt 进入嵌套模式并中途采样，验证不结束手势。
    let modded = harness
        .gesture_modifier(Modifiers {
            alt: true,
            ctrl: false,
            shift: false,
            meta: false,
        })
        .expect("hold alt");
    assert!(modded.snapshot.modifiers.alt);
    let alt_update = coord
        .update_tab_drag(
            Point2D::new(250.0, 300.0),
            WorkspaceDragModifiers {
                ctrl: false,
                alt: true,
                shift: false,
            },
            1.0 / 60.0,
        )
        .expect("alt nest update");
    let alt_hud = alt_update
        .ghost_directive
        .as_ref()
        .and_then(|g| g.hud_layout.as_ref())
        .expect("alt hud");
    assert_eq!(alt_hud.tone, DragHudTone::Nest);
    harness.sync_workspace_drag_update(&alt_update);

    let mid_status = harness.gesture_status();
    assert_eq!(mid_status.session_id.as_deref(), Some(session_id.as_str()));
    assert!(harness.gesture_manager().is_active());
    assert!(mid_status.snapshot.modifiers.alt);
    assert!(!mid_status.snapshot.nesting_breadcrumb.is_empty());
    let _ = harness.capture_stage("alt_nest").expect("capture alt_nest");

    // 阶段 3：通过滚轮与方向键切换嵌套层级。
    let _ = harness
        .gesture_wheel(0.0, 120.0)
        .expect("wheel up during drag");
    let up_wheel = coord
        .step_level(LevelStep::WheelUp, 1.0 / 60.0)
        .expect("wheel up level");
    assert_eq!(up_wheel.breadcrumb.as_ref().expect("bc").active_index, 1);

    let _ = harness
        .gesture_key("ArrowDown", true)
        .expect("arrow down during drag");
    let down_arrow = coord
        .step_level(LevelStep::ArrowDown, 1.0 / 60.0)
        .expect("arrow down level");
    assert_eq!(down_arrow.breadcrumb.as_ref().expect("bc").active_index, 0);

    let _ = harness
        .gesture_key("ArrowLeft", true)
        .expect("arrow left during drag");
    let left_arrow = coord
        .step_level(LevelStep::ArrowLeft, 1.0 / 60.0)
        .expect("arrow left level");
    assert_eq!(left_arrow.breadcrumb.as_ref().expect("bc").active_index, 1);
    harness.sync_workspace_drag_update(&left_arrow);
    let _ = harness.capture_stage("level_up").expect("capture level_up");

    // 校验真实按键与滚轮均穿透至 AppRuntime。
    assert!(!harness.primary_runtime().state().wheels.is_empty());
    assert!(
        harness
            .primary_runtime()
            .state()
            .keys
            .iter()
            .any(|(k, pressed, _)| *k == AppKey::Left && *pressed)
    );

    // 提交手势并落盘 L2 取证包 JSON。
    let _ = coord.commit_tab_drag();
    let _ = harness.gesture_commit().expect("commit tab gesture");
    assert!(!harness.gesture_manager().is_active());

    let out_dir = unique_temp_dir("l2_evidence");
    let files = harness
        .dump_evidence_bundle(&out_dir)
        .expect("dump L2 evidence bundle");
    assert_eq!(files.len(), 3);
    assert!(out_dir.join("01_begin.json").exists());
    assert!(out_dir.join("02_alt_nest.json").exists());
    assert!(out_dir.join("03_level_up.json").exists());

    let raw = std::fs::read_to_string(out_dir.join("02_alt_nest.json")).expect("read stage json");
    let parsed: GestureEvidenceStageMetadata =
        serde_json::from_str(&raw).expect("parse stage json");
    assert_eq!(parsed.index, 2);
    assert_eq!(parsed.label, "alt_nest");
    assert!(parsed.snapshot.modifiers.alt);
    assert!(parsed.composite_metadata.is_some());

    let _ = std::fs::remove_dir_all(&out_dir);
}

#[test]
fn tear_out_outside_window_spawns_ghost_and_commits_new_window() {
    let mut harness = VirtualDesktopHarness::new_with_size(1000, 600, desktop_probe_factory);
    let _ = harness.step_frame(0.0);
    let primary_id = harness.primary_window_id();

    let (ws_main, main_slots) = make_workspace(primary_id.0, true, &[10, 20, 30]);
    let main_desc = WorkspaceWindowDescriptor::new(
        WorkspaceWindowId::new(primary_id.0),
        true,
        LayoutRect::new(0.0, 0.0, 1000.0, 600.0),
        ws_main,
        SnapshotLayoutMetrics::default(),
    );

    let mut coord = WorkspaceDragCoordinator::new();
    coord.set_monitor_bounds(vec![Rect::new(0.0, 0.0, 1920.0, 1080.0)]);

    let _ = harness
        .gesture_begin(SemanticAnchorTarget::node(PRIMARY_BTN_KEY))
        .expect("begin tear-out drag");
    let _ = coord
        .begin_tab_drag(
            TabDragStartParams {
                source_window: WorkspaceWindowId::new(primary_id.0),
                slot_id: main_slots[0],
                tab_title: "Doc 10".to_owned(),
                is_singleton: false,
                all_singletons: false,
                pinned: false,
                press_cursor: Point2D::new(80.0, 18.0),
                current_cursor: Point2D::new(120.0, 40.0),
                modifiers: WorkspaceDragModifiers::default(),
                tear_out_size: Some((720.0, 480.0)),
                now_ms: harness.clock().now_ms(),
                dpi_scale: 1.0,
            },
            vec![main_desc],
        )
        .expect("begin tab drag");

    // 使用窗外相对坐标拖至主窗右侧自由空间。
    let moved = harness
        .gesture_move(
            SemanticAnchorTarget::outside_window(primary_id.0, 180.0, 0.0),
            4,
        )
        .expect("move outside window");
    assert_eq!(moved.snapshot.hit_window, None);

    let stage3 = coord
        .update_tab_drag(
            Point2D::new(
                f64::from(moved.snapshot.pointer_screen[0]),
                f64::from(moved.snapshot.pointer_screen[1]),
            ),
            WorkspaceDragModifiers::default(),
            1.0 / 60.0,
        )
        .expect("stage 3 tear-out");
    assert!(matches!(
        stage3.tab_phase,
        Some(TabDragPhase::TearOutPreview { .. })
    ));

    // 将幽灵窗指令同步至真实 MultiWindowCoordinator 并具象化 TearOutPreview 幽灵窗。
    coord.sync_ghost_to_multi_window(primary_id, harness.coordinator_mut());
    let spawned = harness.pump_pending_windows();
    assert_eq!(spawned.len(), 1);
    assert_eq!(
        harness.drag_proxy_ghost().map(|g| g.purpose),
        Some(GhostPurpose::TearOutPreview)
    );
    assert_eq!(
        harness.ghosts_by_purpose(GhostPurpose::TearOutPreview),
        spawned
    );

    harness.sync_workspace_drag_update(&stage3);
    let snap = harness.drag_snapshot();
    assert_eq!(
        snap.dock_candidate.as_ref().map(|c| c.zone.as_str()),
        Some("tearOut")
    );

    // 松手提交：关闭幽灵窗并按 launch_token 创建真实新副窗。
    let _ = harness.gesture_commit().expect("commit tear-out");
    let commit = coord.commit_tab_drag();
    harness.coordinator_mut().close_drag_proxy_ghost_window();
    match commit {
        WorkspaceDragCommit::TearOutNewWindow(req) => {
            assert_eq!(req.candidate, DockCandidate::TearOut);
            let token = req.launch_token.expect("tear-out launch token");
            let bounds = req.desired_window_bounds.expect("desired bounds");
            let new_cfg = WindowConfig {
                title: "Doc 10".to_owned(),
                width: bounds.width.round().max(1.0) as u32,
                height: bounds.height.round().max(1.0) as u32,
                position: WindowPosition::Physical {
                    x: bounds.x.round() as i32,
                    y: bounds.y.round() as i32,
                },
                launch_token: Some(token),
                ..WindowConfig::default()
            };
            let (new_win_id, paired_token) = harness.open_window_with_token(new_cfg);
            assert_eq!(paired_token, token);
            assert_eq!(harness.window_role(new_win_id), Some(WindowRole::Standard));
            assert!(
                harness
                    .ghosts_by_purpose(GhostPurpose::TearOutPreview)
                    .is_empty()
            );
        }
        other => panic!("expected TearOutNewWindow commit, got {other:?}"),
    }
}

#[test]
fn secondary_window_hover_500ms_arms_dock_and_recycles_empty_secondary() {
    let mut harness = VirtualDesktopHarness::new_with_size(1000, 600, desktop_probe_factory);
    let primary_id = harness.primary_window_id();
    let sec_cfg = WindowConfig {
        title: "Secondary".to_owned(),
        width: 600,
        height: 500,
        position: WindowPosition::Physical { x: 1100, y: 0 },
        ..WindowConfig::default()
    };
    let sec_id = harness.open_window(sec_cfg);
    let _ = harness.step_frame(0.0);

    let (ws_main, _) = make_workspace(primary_id.0, true, &[1, 2]);
    let (ws_sec, _) = make_workspace(sec_id.0, false, &[77]);
    let main_desc = WorkspaceWindowDescriptor::new(
        WorkspaceWindowId::new(primary_id.0),
        true,
        LayoutRect::new(0.0, 0.0, 1000.0, 600.0),
        ws_main,
        SnapshotLayoutMetrics::default(),
    );
    let sec_desc = WorkspaceWindowDescriptor::new(
        WorkspaceWindowId::new(sec_id.0),
        false,
        LayoutRect::new(1100.0, 0.0, 600.0, 500.0),
        ws_sec,
        SnapshotLayoutMetrics::default(),
    );

    let mut coord = WorkspaceDragCoordinator::new();
    let _ = coord
        .begin_window_drag(
            WindowDragStartParams {
                source_window: WorkspaceWindowId::new(sec_id.0),
                cursor: Point2D::new(1200.0, 16.0),
                window_title: "Secondary".to_owned(),
                now_ms: harness.clock().now_ms(),
                dpi_scale: 1.0,
            },
            vec![main_desc, sec_desc],
        )
        .expect("begin secondary window drag");

    // 悬停 400ms（< 500ms）：确定性虚拟时钟推进，不武装回靠。
    let _ = coord.update_window_drag(Point2D::new(400.0, 300.0), 0);
    let r400 = harness.advance_ms(400);
    assert_eq!(r400.requested_ms, 400);
    let u400 = coord
        .update_window_drag(Point2D::new(404.0, 302.0), 400)
        .expect("400ms update");
    assert!(!u400.secondary_dock_armed);

    // 再悬停 100ms（累计 500ms）：武装整窗回靠。
    let _ = harness.advance_ms(100);
    let u500 = coord
        .update_window_drag(Point2D::new(406.0, 303.0), 100)
        .expect("500ms update");
    assert!(u500.secondary_dock_armed);
    assert_eq!(harness.clock().now_ms(), 500);

    // 武装后微调并提交回靠，随后回收空副窗。
    let _ = coord.update_window_drag(Point2D::new(920.0, 300.0), 16);
    assert!(matches!(
        coord.commit_window_drag(),
        WorkspaceDragCommit::SecondaryWindowDock { .. }
    ));
    assert!(harness.schedule_empty_secondary_close(sec_id));
    let _ = harness.step_frame(1.0 / 60.0);
    assert!(harness.runtime(sec_id).is_none());
}

#[test]
fn virtual_dnd_cross_privilege_uipi_occlusion_and_interrupt_rollback() {
    let mut harness = VirtualDesktopHarness::new_with_size(800, 600, desktop_probe_factory);
    let _ = harness.step_frame(0.0);
    let primary_id = harness.primary_window_id();

    // 1. Medium IL 默认策略为 NativeOleDropTarget；切换 High IL 降级为 ElevatedWmDropFilesFallback。
    assert_eq!(
        harness.virtual_dnd().inbound_drop_strategy(),
        InboundDropStrategy::NativeOleDropTarget
    );
    harness
        .virtual_dnd()
        .set_process_privilege(ProcessElevationLevel::Elevated, ProcessIntegrityLevel::High);
    assert_eq!(
        harness.virtual_dnd().inbound_drop_strategy(),
        InboundDropStrategy::ElevatedWmDropFilesFallback
    );

    // 2. 切回 Medium IL 模拟跨权限拖向 High IL 第三方遮挡窗，校验诊断快照反映 UIPI 阻断。
    harness.virtual_dnd().set_process_privilege(
        ProcessElevationLevel::Standard,
        ProcessIntegrityLevel::Medium,
    );
    let _ = harness
        .gesture_begin(SemanticAnchorTarget::node(PRIMARY_BTN_KEY))
        .expect("begin drag before occlusion");
    let _ = harness
        .gesture_move(SemanticAnchorTarget::node(TARGET_BTN_KEY), 3)
        .expect("move onto target");

    harness
        .virtual_dnd()
        .set_external_target(VirtualExternalTarget {
            hwnd: Some(9001),
            process_id: Some(7777),
            process_name: Some("elevated_host.exe".to_owned()),
            integrity: ProcessIntegrityLevel::High,
            rect: ScreenRect::new(0, 0, 800, 600),
            cursor_is_no_drop: true,
        });
    harness.virtual_dnd().set_occluded_by_external(true);

    let occluded_snap = harness.drag_snapshot();
    assert!(occluded_snap.occluded_by_external);
    assert_eq!(occluded_snap.hit_window, None);
    assert_eq!(
        occluded_snap
            .drop_negotiation
            .as_ref()
            .and_then(|d| d.reason.as_deref()),
        Some("uipiElevationBlocked")
    );

    // 3. 模拟外部进程文件拖入事件注入与排空消费。
    let payload = PlatformDragPayload::from_files(vec![PathBuf::from("/tmp/asset.png")]);
    harness.virtual_dnd().inject_external_enter(
        primary_id.0 as isize,
        (260, 180),
        unbound_platform::Modifiers::default(),
        payload.clone(),
    );
    harness.virtual_dnd().inject_external_drop(
        primary_id.0 as isize,
        (260, 180),
        unbound_platform::Modifiers::default(),
        payload,
    );
    let drained = harness.virtual_dnd().drain_external_drop_events();
    assert_eq!(drained.len(), 2);
    assert!(matches!(drained[0], VirtualExternalDropEvent::Enter { .. }));
    assert!(matches!(drained[1], VirtualExternalDropEvent::Drop { .. }));

    // 4. 系统级异常中断分流与回滚：FileData 在 Alt+Tab 时保持存活，Tab 切至外部进程时取消回滚。
    harness
        .virtual_dnd()
        .inject_interrupt(PlatformDragInterrupt::AltTab {
            to_external_process: true,
        });
    assert!(
        !harness
            .virtual_dnd()
            .drain_and_evaluate_interrupts(PlatformDragCategory::FileData)
            .should_cancel()
    );

    harness
        .virtual_dnd()
        .inject_interrupt(PlatformDragInterrupt::AltTab {
            to_external_process: true,
        });
    let action = harness
        .virtual_dnd()
        .drain_and_evaluate_interrupts(PlatformDragCategory::Tab);
    assert!(action.should_cancel());

    // 触发取消回滚后手势会话清理、左键释放。
    let _ = harness
        .gesture_cancel()
        .expect("cancel gesture on interrupt");
    assert!(!harness.gesture_manager().is_active());
    assert!(!harness.virtual_dnd().left_button_down());
}

#[cfg(feature = "offscreen-test")]
mod l3_virtual_desktop {
    use super::*;
    use unbound_app::testing::{OffscreenInitError, RgbaImage, composite_rgba_layers};

    #[test]
    fn composite_rgba_layers_respects_z_order_and_alpha_blending() {
        let solid_blue = RgbaImage {
            width: 4,
            height: 4,
            rgba: [20u8, 60, 220, 255].repeat(16),
        };
        let semi_red = RgbaImage {
            width: 2,
            height: 2,
            rgba: [240u8, 20, 20, 128].repeat(4),
        };

        let out = composite_rgba_layers(
            (0, 0),
            (4, 4),
            &[
                (&solid_blue, ScreenRect::new(0, 0, 4, 4)),
                (&semi_red, ScreenRect::new(1, 1, 2, 2)),
            ],
        );

        // 未被上层幽灵窗覆盖的角像素严格保持下层主窗蓝色。
        assert_eq!(out.pixel(0, 0), [20, 60, 220, 255]);
        // 被上层半透明幽灵窗覆盖的中心像素发生确定性混合（红色通道显著抬升）。
        let blended = out.pixel(1, 1);
        assert!(blended[0] > 110 && blended[0] < 150, "got {blended:?}");
        assert!(blended[2] > 90 && blended[2] < 130, "got {blended:?}");
        assert_eq!(blended[3], 255);
    }

    #[test]
    fn l3_virtual_desktop_composite_z_order_diff_and_evidence_bundle() {
        let primary_cfg = WindowConfig {
            title: "Main".to_owned(),
            width: 400,
            height: 300,
            position: WindowPosition::Physical { x: 0, y: 0 },
            ..WindowConfig::default()
        };
        let mut harness =
            match VirtualDesktopHarness::try_new_offscreen(primary_cfg, desktop_probe_factory) {
                Ok(h) => h,
                Err(OffscreenInitError::NoVulkanDevice(reason)) => {
                    eprintln!("[skip L3 virtual desktop] {reason}");
                    return;
                }
                Err(err) => panic!("unexpected L3 virtual desktop init error: {err}"),
            };

        let primary_id = harness.primary_window_id();
        let sec_id = harness.open_window(WindowConfig {
            title: "Secondary".to_owned(),
            width: 320,
            height: 260,
            position: WindowPosition::Physical { x: 420, y: 20 },
            ..WindowConfig::default()
        });
        let _ = harness.step_frame(0.0);

        // 单窗离屏渲染验证：主窗与副窗均为非纯色有效渲染。
        let main_img = harness
            .render_window(primary_id)
            .expect("render main window");
        assert_eq!((main_img.width, main_img.height), (400, 300));
        assert!(!main_img.region_is_uniform(Rect::new(0.0, 0.0, 400.0, 300.0)));

        let sec_img = harness
            .render_window(sec_id)
            .expect("render secondary window");
        assert_eq!((sec_img.width, sec_img.height), (320, 260));
        assert!(!sec_img.region_is_uniform(Rect::new(0.0, 0.0, 320.0, 260.0)));

        // 阶段 1：基线全景合成图（仅主窗 + 副窗）。
        let _ = harness.capture_stage("baseline").expect("capture baseline");
        let baseline_img = harness
            .evidence_bundle()
            .stages()
            .last()
            .and_then(|s| s.image.clone())
            .expect("baseline composite image");
        assert_eq!((baseline_img.width, baseline_img.height), (740, 300));

        // 生成覆盖在主窗之上的 TearOutPreview 与 DragProxy 幽灵窗。
        let tear_out_id = harness.spawn_ghost_window(
            GhostPurpose::TearOutPreview,
            "TearOut",
            ScreenRect::new(120, 80, 220, 140),
        );
        let hud_id = harness.spawn_ghost_window(
            GhostPurpose::DragProxy,
            "DragHud",
            ScreenRect::new(160, 110, 180, 64),
        );
        let _ = harness.step_frame(1.0 / 60.0);

        // 阶段 2：含幽灵窗的全景合成图，校验 Z 序元数据与重叠区像素差分。
        let _ = harness
            .capture_stage("with_ghosts")
            .expect("capture with_ghosts");
        let with_ghosts_stage = harness
            .evidence_bundle()
            .stages()
            .last()
            .expect("with_ghosts stage");
        let with_ghosts_img = with_ghosts_stage
            .image
            .as_ref()
            .expect("with_ghosts composite image");
        let meta = with_ghosts_stage
            .metadata
            .composite_metadata
            .as_ref()
            .expect("composite metadata");

        let z_of = |id: PlatformWindowId| {
            meta.windows
                .iter()
                .find(|w| w.id == id.0)
                .expect("window in composite metadata")
                .z_index
        };
        assert!(z_of(primary_id) < z_of(tear_out_id));
        assert!(z_of(tear_out_id) < z_of(hud_id));

        let diff_ratio = with_ghosts_img.diff_region_ratio(
            &baseline_img,
            Rect::new(120.0, 80.0, 220.0, 140.0),
            2,
        );
        assert!(
            diff_ratio > 0.01,
            "ghost window overlay region must produce measurable pixel diff, got {diff_ratio}"
        );

        // 落盘手势取证包并校验 PNG 魔数与 JSON 完整性。
        let out_dir = unique_temp_dir("l3_evidence");
        let written = harness
            .dump_evidence_bundle(&out_dir)
            .expect("dump L3 evidence bundle");
        assert_eq!(written.len(), 4);

        let png_bytes =
            std::fs::read(out_dir.join("02_with_ghosts.png")).expect("read composite png");
        assert!(
            png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
            "output PNG must have valid PNG header"
        );
        let json_raw =
            std::fs::read_to_string(out_dir.join("02_with_ghosts.json")).expect("read stage json");
        let parsed: GestureEvidenceStageMetadata =
            serde_json::from_str(&json_raw).expect("deserialize stage json");
        assert_eq!(parsed.png_file.as_deref(), Some("02_with_ghosts.png"));
        assert_eq!(
            parsed
                .composite_metadata
                .as_ref()
                .expect("meta")
                .windows
                .len(),
            4
        );

        let _ = std::fs::remove_dir_all(&out_dir);
    }

    #[test]
    fn mixed_dpi_physical_hit_test_hover_wake_and_delayed_ole_arbitration() {
        use unbound_platform::{
            InProcessFileDragSession, Modifiers, PlatformDragPayload, ScreenRect, ZOrderHitTarget,
        };

        let primary_mon = super::VirtualMonitor::new(0, 0, 1920, 1080)
            .primary()
            .with_bottom_taskbar(40)
            .into_work_area();
        let right_hidpi = super::VirtualMonitor::new(1920, 0, 2880, 1620)
            .with_bottom_taskbar(60)
            .into_work_area();
        let win_a_cfg = WindowConfig {
            title: "Source 1x".to_owned(),
            width: 800,
            height: 600,
            position: WindowPosition::Physical { x: 100, y: 100 },
            ..WindowConfig::default()
        };
        let mut harness = VirtualDesktopHarness::new(win_a_cfg, super::desktop_probe_factory)
            .with_monitors([primary_mon, right_hidpi]);
        let _ = harness.step_frame(0.0);
        let win_b = harness.open_window(WindowConfig {
            title: "Target 1.5x".to_owned(),
            width: 900,
            height: 600,
            position: WindowPosition::Physical { x: 2020, y: 150 },
            ..WindowConfig::default()
        });
        let _ = harness.step_frame(0.0);
        harness.coordinator_mut().set_window_os_scale(win_b, 1.5);

        // Unified virtual desktop physical pixel hit-test on win_b (1.5x DPI):
        // (2170 - 2020) / 1.5 = 100.0, (300 - 150) / 1.5 = 100.0
        let (hit_id, hit_local) = harness
            .coordinator()
            .hit_test_window_physical(2170, 300, None)
            .expect("win_b must hit at 1.5x physical coordinates");
        assert_eq!(hit_id, win_b);
        assert!((hit_local.x - 100.0).abs() < 1.0);
        assert!((hit_local.y - 100.0).abs() < 1.0);

        // Inter-window gap returns None and does NOT trigger OLE.
        assert!(
            harness
                .coordinator()
                .hit_test_window_physical(1500, 300, None)
                .is_none()
        );
        let mut session = InProcessFileDragSession::new();
        assert!(session.begin(
            101,
            PlatformDragPayload::from_files(vec![std::path::PathBuf::from("/tmp/doc.txt")]),
            1,
            (200, 200),
        ));
        let rect_b = ScreenRect {
            x: 2020,
            y: 150,
            width: 1350,
            height: 900,
        };
        session.update_pointer(
            (2170, 300),
            Modifiers::default(),
            &ZOrderHitTarget::AppWindow {
                hwnd: 202,
                rect: rect_b,
            },
        );
        assert!(!session.should_handoff_to_external_ole());
        session.update_pointer(
            (1500, 300),
            Modifiers::default(),
            &ZOrderHitTarget::DesktopBlank,
        );
        assert!(!session.should_handoff_to_external_ole());
        session.update_pointer(
            (50, 50),
            Modifiers::default(),
            &ZOrderHitTarget::ExternalWindow {
                hwnd: 0xBEEF,
                process_id: 9999,
                rect: ScreenRect {
                    x: 0,
                    y: 0,
                    width: 500,
                    height: 500,
                },
            },
        );
        assert!(session.should_handoff_to_external_ole());

        // Cross-window hover wake increments wake count on win_b.
        let wakes_before = harness.coordinator().cross_drag_wake_count();
        assert!(
            harness
                .coordinator_mut()
                .wake_window_for_cross_drag(win_b, std::time::Instant::now())
        );
        assert_eq!(
            harness.coordinator().cross_drag_wake_count(),
            wakes_before + 1
        );
    }
}
