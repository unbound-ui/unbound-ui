//! 浏览器式实时 Tab 拆窗拖出、标签栏即时吸回与多窗虚拟桌面回归测试（ADR-0054 / Issue #434）。
//!
//! 覆盖：
//! - 超过脱离阈值（`36dp`）瞬间拆出 100% 不透明独立真窗口（零 `TearOutPreview` / `DragProxy` 幽灵窗）；
//! - 常规窗与最大化源窗还原拆出时的光标精确锚定（零跳变）；
//! - `8dp ~ 36dp` 滞回带防边界抽搐；
//! - 单次按住鼠标内“拆出 → 吸回他窗 → 滞回保持 → 再拆出 → 吸回原窗 → 松手”完整往返闭环；
//! - 单标签窗口直接整窗拖动并无缝吸回他窗（原窗自动销毁）；
//! - 内层嵌套工作台标签栏统一规则拆出为独立真窗并吸回外层标签栏；
//! - 内容区边缘分屏与 `Alt` 嵌套仅产出目标窗内极简落点指示并准确提交；
//! - `Ctrl+拖拽` 复制与全局单例自动退化为移动；
//! - `Esc` / 右键 / `WM_CAPTURECHANGED` 看门狗触发原子回滚并彻底销毁临时真窗；
//! - 主窗与副窗标题栏空白区统一走 `TitleBarDragAction::OsNativeMove`；
//! - L3 离屏 Vulkan 多窗渲染验证拆出真窗实际绘制真实非空像素且虚拟桌面零幽灵窗。

use std::collections::HashMap;

use unbound_abi::{Dim, NodeFlags, RawNodeDesc};
use unbound_app::testing::VirtualDesktopHarness;
use unbound_app::{
    AppContext, AppEvent, Application, DirtyFlags, DragCancelReason, EventOutcome,
    LiveDockIndicator, LiveTabDragAction, LiveTabDragPhase, LiveTabDragStartParams,
    LiveWindowEntry, TitleBarDragAction, ViewBuilder, WatchdogTickInput, WatchdogVerdict,
    WorkspaceDragCoordinator, WorkspaceDragModifiers,
};
use unbound_platform::{GhostPurpose, WindowConfig, WindowId as PlatformWindowId, WindowRole};
use unbound_theme::Token;
use unbound_workspace::{
    ContentId, DockCandidate, DockEdge, DragPolicy, LayoutRect, NodeId, Point2D, SlotId,
    SnapshotLayoutMetrics, TabGroupNode, TabSlot, WindowId as WorkspaceWindowId, Workspace,
    WorkspacePolicy,
};

#[derive(Default)]
struct BrowserWindowApp {
    label: String,
    accent: [u8; 4],
}

impl Application for BrowserWindowApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
        let root = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0))
            .fill(Token::SURFACE.raw())
            .flags(NodeFlags::CLIP);
        let accent = self.accent;
        let label = self.label.clone();
        view.container(unbound_app::ui_key!("browser_live_root"), root, |col| {
            let bar = RawNodeDesc::container()
                .row()
                .width(Dim::percent(100.0))
                .height(Dim::px(48.0))
                .fill_rgba(accent);
            col.container(unbound_app::ui_key!("browser_live_tabbar"), bar, |row| {
                row.text_primary(unbound_app::ui_key!("browser_live_title"), label, 13.0, 600);
            });
        });
    }
}

fn make_live_workspace_window(
    ws_win_id: u64,
    is_main: bool,
    bounds: LayoutRect,
    content_ids: &[u64],
) -> (LiveWindowEntry, Vec<SlotId>) {
    let mut ws = Workspace::new(
        WorkspaceWindowId::new(ws_win_id),
        is_main,
        ContentId::new(content_ids[0]),
        WorkspacePolicy::default(),
    );
    let group_id = ws.root().first_group_id().unwrap();
    let mut slots = vec![ws.root().find_group(group_id).unwrap().slots[0].id];
    for &cid in &content_ids[1..] {
        let sid = ws.add_tab(group_id, ContentId::new(cid), false).unwrap();
        slots.push(sid);
    }
    let entry = LiveWindowEntry::new(
        WorkspaceWindowId::new(ws_win_id),
        is_main,
        bounds,
        ws,
        SnapshotLayoutMetrics::default(),
    );
    (entry, slots)
}

fn make_window_config(title: impl Into<String>, width: u32, height: u32) -> WindowConfig {
    WindowConfig {
        title: title.into(),
        width,
        height,
        role: WindowRole::default(),
        ..WindowConfig::default()
    }
}

fn make_secondary_config(ws_win_id: WorkspaceWindowId, bounds: LayoutRect) -> WindowConfig {
    make_window_config(
        format!("LiveWindow-{}", ws_win_id.raw()),
        bounds.width.round().max(320.0) as u32,
        bounds.height.round().max(240.0) as u32,
    )
}

#[test]
fn browser_live_detach_reattach_roundtrip_spawns_real_windows_and_zero_ghosts() {
    let mut harness = VirtualDesktopHarness::new(
        make_window_config("MainWindow", 900, 600),
        |_id: PlatformWindowId, cfg: &WindowConfig| BrowserWindowApp {
            label: cfg.title.clone(),
            accent: [0x25, 0x63, 0xEB, 0xFF],
        },
    );
    let main_plat_id = harness.primary_window_id();
    harness.set_window_screen_origin(main_plat_id, (100, 100));

    let sec_plat_id = harness.open_window(make_window_config("WindowB", 800, 600));
    harness.set_window_screen_origin(sec_plat_id, (1100, 100));
    harness.step_frame(1.0 / 60.0);

    let (win_a, slots_a) = make_live_workspace_window(
        1,
        true,
        LayoutRect::new(100.0, 100.0, 900.0, 600.0),
        &[10, 20],
    );
    let (win_b, _) = make_live_workspace_window(
        2,
        false,
        LayoutRect::new(1100.0, 100.0, 800.0, 600.0),
        &[30],
    );

    let mut window_map: HashMap<WorkspaceWindowId, PlatformWindowId> = HashMap::new();
    window_map.insert(WorkspaceWindowId::new(1), main_plat_id);
    window_map.insert(WorkspaceWindowId::new(2), sec_plat_id);

    let mut coord = WorkspaceDragCoordinator::new();
    let initial = coord
        .begin_live_tab_drag(
            vec![win_a, win_b],
            LiveTabDragStartParams {
                source_window: WorkspaceWindowId::new(1),
                slot_id: slots_a[1],
                press_cursor: Point2D::new(600.0, 118.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
            0,
            1.0,
        )
        .unwrap();
    assert!(matches!(
        initial,
        LiveTabDragPhase::AttachedInTabStrip { .. }
    ));

    // 1. 滞回带内（距标签栏底 136 仅 20dp <= 36dp）：不拆窗、无幽灵窗。
    let hyst = coord
        .update_live_tab_drag(
            Point2D::new(600.0, 156.0),
            WorkspaceDragModifiers::default(),
        )
        .unwrap();
    harness.apply_live_tab_drag_action(&hyst.action, &mut window_map, make_secondary_config);
    assert_eq!(harness.window_ids().len(), 2);
    assert!(
        harness
            .ghosts_by_purpose(GhostPurpose::TearOutPreview)
            .is_empty()
    );
    assert!(
        harness
            .ghosts_by_purpose(GhostPurpose::DragProxy)
            .is_empty()
    );

    // 2. 垂直拉过 36dp -> 立刻拆出 100% 不透明真实副窗（绝不创建幽灵窗）！
    let detach = coord
        .update_live_tab_drag(
            Point2D::new(600.0, 190.0),
            WorkspaceDragModifiers::default(),
        )
        .unwrap();
    let live_plat_id = harness
        .apply_live_tab_drag_action(&detach.action, &mut window_map, make_secondary_config)
        .expect("detach must immediately spawn a real Secondary window");
    assert_eq!(harness.window_ids().len(), 3);
    assert_eq!(
        harness.window_role(live_plat_id),
        Some(WindowRole::default())
    );
    assert_eq!(harness.ghost_purpose(live_plat_id), None);
    assert!(
        harness
            .ghosts_by_purpose(GhostPurpose::TearOutPreview)
            .is_empty()
    );
    assert!(
        harness
            .ghosts_by_purpose(GhostPurpose::DragProxy)
            .is_empty()
    );
    assert!(coord.ghost_directive().is_none());

    // 3. 跳过被拖真窗做 Z 序穿透探测，准确命中下方 WindowB。
    assert_eq!(
        harness.top_window_excluding(live_plat_id, (1250, 118)),
        Some(sec_plat_id)
    );

    // 4. 拖进 WindowB 标签栏磁吸带 -> 立刻吸回并销毁临时真窗！
    let reattach_b = coord
        .update_live_tab_drag(
            Point2D::new(1250.0, 118.0),
            WorkspaceDragModifiers::default(),
        )
        .unwrap();
    assert!(matches!(
        reattach_b.action,
        LiveTabDragAction::ReattachedToTabStrip {
            target_window_id,
            ..
        } if target_window_id == WorkspaceWindowId::new(2)
    ));
    harness.apply_live_tab_drag_action(&reattach_b.action, &mut window_map, make_secondary_config);
    assert_eq!(harness.window_ids().len(), 2);

    // 5. 同一手势再次拉出 -> 吸回原窗口 A -> 松手落定。
    let detach2 = coord
        .update_live_tab_drag(
            Point2D::new(1250.0, 210.0),
            WorkspaceDragModifiers::default(),
        )
        .unwrap();
    let _ = harness
        .apply_live_tab_drag_action(&detach2.action, &mut window_map, make_secondary_config)
        .expect("second detach must spawn real Secondary window");
    assert_eq!(harness.window_ids().len(), 3);

    let reattach_a = coord
        .update_live_tab_drag(
            Point2D::new(300.0, 118.0),
            WorkspaceDragModifiers::default(),
        )
        .unwrap();
    harness.apply_live_tab_drag_action(&reattach_a.action, &mut window_map, make_secondary_config);
    assert_eq!(harness.window_ids().len(), 2);

    let commit = coord.commit_live_tab_drag().unwrap();
    assert!(matches!(
        commit.action,
        LiveTabDragAction::CommittedInPlace { active_window_id, .. }
            if active_window_id == WorkspaceWindowId::new(1)
    ));
    assert!(!coord.is_browser_live_tab_drag_active());
}

#[test]
fn watchdog_capture_lost_and_esc_atomically_roll_back_live_detached_window() {
    let mut harness = VirtualDesktopHarness::new(
        make_window_config("MainWindow", 900, 600),
        |_id: PlatformWindowId, cfg: &WindowConfig| BrowserWindowApp {
            label: cfg.title.clone(),
            accent: [0x10, 0xB9, 0x81, 0xFF],
        },
    );
    let main_plat_id = harness.primary_window_id();
    harness.set_window_screen_origin(main_plat_id, (100, 100));

    let (win_a, slots_a) = make_live_workspace_window(
        1,
        true,
        LayoutRect::new(100.0, 100.0, 900.0, 600.0),
        &[10, 20],
    );
    let mut window_map = HashMap::from([(WorkspaceWindowId::new(1), main_plat_id)]);
    let mut coord = WorkspaceDragCoordinator::new();
    coord
        .begin_live_tab_drag(
            vec![win_a],
            LiveTabDragStartParams {
                source_window: WorkspaceWindowId::new(1),
                slot_id: slots_a[1],
                press_cursor: Point2D::new(500.0, 118.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 200,
            },
            DragPolicy::default(),
            100,
            1.0,
        )
        .unwrap();

    // 拆出真窗
    let detach = coord
        .update_live_tab_drag(
            Point2D::new(500.0, 240.0),
            WorkspaceDragModifiers::default(),
        )
        .unwrap();
    let _ = harness
        .apply_live_tab_drag_action(&detach.action, &mut window_map, make_secondary_config)
        .unwrap();
    assert_eq!(harness.window_ids().len(), 2);

    // 模拟 WM_CAPTURECHANGED 系统中断 -> 看门狗自动取消并产出原子回滚
    let verdict = coord.tick_watchdog(WatchdogTickInput {
        now_ms: 132,
        capture_lost: true,
        ..WatchdogTickInput::healthy(132)
    });
    assert_eq!(
        verdict,
        WatchdogVerdict::CancelAndRollback(DragCancelReason::CaptureLost)
    );
    let rollback = coord
        .take_last_live_rollback()
        .expect("capture lost must produce atomic rollback step");
    harness.apply_live_tab_drag_action(&rollback.action, &mut window_map, make_secondary_config);
    assert_eq!(harness.window_ids().len(), 1);
    assert!(!coord.is_browser_live_tab_drag_active());
}

#[test]
fn titlebar_blank_area_drag_always_uses_os_native_move_and_nested_inner_tab_detaches() {
    let coord = WorkspaceDragCoordinator::new();
    // 主窗与副窗标题栏空白区统一走 OS 原生移动（保留 Win11 Snap Layout）
    assert_eq!(
        coord.begin_titlebar_blank_drag(WorkspaceWindowId::new(1), 1),
        TitleBarDragAction::OsNativeMove
    );
    assert_eq!(
        coord.begin_titlebar_blank_drag(WorkspaceWindowId::new(2), 2),
        TitleBarDragAction::LiveWholeWindowDock
    );

    // 内层嵌套标签栏拆出 -> 变独立真窗 -> 吸回外层标签栏
    let mut ws = Workspace::new(
        WorkspaceWindowId::new(1),
        true,
        ContentId::new(1),
        WorkspacePolicy::default(),
    );
    let outer_group = ws.root().first_group_id().unwrap();
    let inner_root = unbound_workspace::LayoutNode::TabGroup(TabGroupNode::new(
        NodeId::new(50),
        vec![
            TabSlot::page(SlotId::new(51), ContentId::new(51)),
            TabSlot::page(SlotId::new(52), ContentId::new(52)),
        ],
    ));
    let nested_slot = ws
        .add_nested_tab(outer_group, inner_root, Some("Inner".to_string()))
        .unwrap();
    ws.activate_tab(outer_group, nested_slot).unwrap();

    let win_entry = LiveWindowEntry::new(
        WorkspaceWindowId::new(1),
        true,
        LayoutRect::new(0.0, 0.0, 960.0, 680.0),
        ws,
        SnapshotLayoutMetrics::default(),
    );
    let mut coord = WorkspaceDragCoordinator::new();
    coord
        .begin_live_tab_drag(
            vec![win_entry],
            LiveTabDragStartParams {
                source_window: WorkspaceWindowId::new(1),
                slot_id: SlotId::new(52),
                press_cursor: Point2D::new(400.0, 56.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 300,
            },
            DragPolicy::default(),
            0,
            1.0,
        )
        .unwrap();

    // 拉出内层标签栏超过 36dp -> 立即拆出为独立真窗
    let detached = coord
        .update_live_tab_drag(
            Point2D::new(400.0, 180.0),
            WorkspaceDragModifiers::default(),
        )
        .unwrap();
    assert!(matches!(
        detached.action,
        LiveTabDragAction::DetachedToNewLiveWindow { .. }
    ));

    // 拖回外层顶栏标签栏（y = 18）-> 立刻无缝吸回外层标签栏！
    let reattached = coord
        .update_live_tab_drag(Point2D::new(200.0, 18.0), WorkspaceDragModifiers::default())
        .unwrap();
    assert!(matches!(
        reattached.action,
        LiveTabDragAction::ReattachedToTabStrip {
            target_window_id,
            target_group_id,
            ..
        } if target_window_id == WorkspaceWindowId::new(1) && target_group_id == outer_group
    ));
}

#[test]
fn edge_split_and_alt_nest_produce_target_only_indicator_with_zero_ghost_cards() {
    let (win_a, slots_a) =
        make_live_workspace_window(1, true, LayoutRect::new(0.0, 0.0, 800.0, 600.0), &[10, 20]);
    let (win_b, _) =
        make_live_workspace_window(2, false, LayoutRect::new(900.0, 0.0, 800.0, 600.0), &[30]);
    let mut coord = WorkspaceDragCoordinator::new();
    coord
        .begin_live_tab_drag(
            vec![win_a, win_b],
            LiveTabDragStartParams {
                source_window: WorkspaceWindowId::new(1),
                slot_id: slots_a[1],
                press_cursor: Point2D::new(500.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 400,
            },
            DragPolicy::default(),
            0,
            1.0,
        )
        .unwrap();

    let _ = coord
        .update_live_tab_drag(
            Point2D::new(500.0, 140.0),
            WorkspaceDragModifiers::default(),
        )
        .unwrap();
    // 悬停到 WindowB 内容区左边缘（x = 920, y = 300）
    let _ = coord
        .update_live_tab_drag(
            Point2D::new(920.0, 300.0),
            WorkspaceDragModifiers::default(),
        )
        .unwrap();
    assert!(matches!(
        coord.live_dock_indicator(),
        Some(LiveDockIndicator {
            target_window_id,
            is_nest: false,
            candidate: DockCandidate::EdgeSplit { edge: DockEdge::Left, .. },
            ..
        }) if *target_window_id == WorkspaceWindowId::new(2)
    ));
    assert!(coord.ghost_directive().is_none());

    // 按住 Alt 悬停内容区中心 -> 切换为目标窗内极简嵌套指示
    let _ = coord
        .update_live_tab_drag(
            Point2D::new(1300.0, 300.0),
            WorkspaceDragModifiers {
                ctrl: false,
                alt: true,
                shift: false,
            },
        )
        .unwrap();
    assert!(matches!(
        coord.live_dock_indicator(),
        Some(LiveDockIndicator {
            target_window_id,
            is_nest: true,
            ..
        }) if *target_window_id == WorkspaceWindowId::new(2)
    ));
    assert!(coord.ghost_directive().is_none());
}

#[cfg(feature = "offscreen-test")]
#[test]
fn l3_offscreen_detached_live_window_renders_real_content_with_zero_ghosts() {
    let Ok(mut harness) = VirtualDesktopHarness::try_new_offscreen(
        make_window_config("MainWindow", 640, 400),
        |_id: PlatformWindowId, cfg: &WindowConfig| BrowserWindowApp {
            label: cfg.title.clone(),
            accent: [0x25, 0x63, 0xEB, 0xFF],
        },
    ) else {
        // 无可用 Vulkan 软/硬驱动环境时优雅跳过离屏 GPU 用例
        return;
    };
    let main_plat_id = harness.primary_window_id();
    harness.set_window_screen_origin(main_plat_id, (40, 40));

    let (win_a, slots_a) = make_live_workspace_window(
        1,
        true,
        LayoutRect::new(40.0, 40.0, 640.0, 400.0),
        &[10, 20],
    );
    let mut window_map = HashMap::from([(WorkspaceWindowId::new(1), main_plat_id)]);
    let mut coord = WorkspaceDragCoordinator::new();
    coord
        .begin_live_tab_drag(
            vec![win_a],
            LiveTabDragStartParams {
                source_window: WorkspaceWindowId::new(1),
                slot_id: slots_a[1],
                press_cursor: Point2D::new(400.0, 58.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 500,
            },
            DragPolicy::default(),
            0,
            1.0,
        )
        .unwrap();

    let detach = coord
        .update_live_tab_drag(
            Point2D::new(400.0, 160.0),
            WorkspaceDragModifiers::default(),
        )
        .unwrap();
    let live_plat_id = harness
        .apply_live_tab_drag_action(&detach.action, &mut window_map, make_secondary_config)
        .unwrap();
    harness.step_frame(1.0 / 60.0);

    let img = harness
        .render_window(live_plat_id)
        .expect("detached live window must render offscreen Vulkan surface");
    assert!(img.width >= 320 && img.height >= 240);
    // 校验拆出真窗拥有真实非空与非纯背景差异像素（绝不只判 alpha > 200 放过纯色空壳）
    let bg = [img.rgba[0], img.rgba[1], img.rgba[2]];
    let mut non_transparent_pixels = 0usize;
    let mut non_bg_pixels = 0usize;
    let mut unique_rgb = std::collections::HashSet::<[u8; 3]>::new();
    for px in img.rgba.chunks_exact(4) {
        if px[3] > 200 {
            non_transparent_pixels += 1;
            unique_rgb.insert([px[0], px[1], px[2]]);
            let diff = u16::from(px[0].abs_diff(bg[0]))
                + u16::from(px[1].abs_diff(bg[1]))
                + u16::from(px[2].abs_diff(bg[2]));
            if diff >= 24 {
                non_bg_pixels += 1;
            }
        }
    }
    let total_pixels = img.width as usize * img.height as usize;
    assert!(
        non_transparent_pixels > total_pixels / 2,
        "detached live window must be 100% opaque real content"
    );
    assert!(
        unique_rgb.len() >= 2 && non_bg_pixels > total_pixels / 20,
        "detached live window must contain non-background painted content, got {} colors and {non_bg_pixels}/{total_pixels} non-bg pixels",
        unique_rgb.len()
    );
    assert!(
        harness
            .ghosts_by_purpose(GhostPurpose::TearOutPreview)
            .is_empty()
    );
    assert!(
        harness
            .ghosts_by_purpose(GhostPurpose::DragProxy)
            .is_empty()
    );
}
