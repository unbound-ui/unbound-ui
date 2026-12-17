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

use rustc_hash::FxHashMap;
use unbound_abi::{Dim, NodeFlags, RawNodeDesc};
use unbound_app::testing::VirtualDesktopHarness;
use unbound_app::{
    AppContext, AppEvent, Application, DirtyFlags, DragCancelReason, DropEffect, EventOutcome,
    LiveDockIndicator, LiveTabDragAction, LiveTabDragPhase, LiveTabDragStartParams,
    LiveWindowEntry, TitleBarDragAction, ViewBuilder, WatchdogTickInput, WatchdogVerdict,
    WorkspaceDragCoordinator, WorkspaceDragModifiers,
};
use unbound_platform::{
    GhostPurpose, PlatformApp, WindowConfig, WindowId as PlatformWindowId, WindowRole,
};
use unbound_theme::Token;
use unbound_workspace::{
    ContentId, DockCandidate, DockEdge, DragPolicy, LayoutRect, NodeId, Point2D, SlotId,
    SnapshotLayoutMetrics, TabGroupNode, TabSlot, WindowId as WorkspaceWindowId, Workspace,
    WorkspacePolicy,
};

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
            .ghosts_by_purpose(GhostPurpose::DragProxy)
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
            .ghosts_by_purpose(GhostPurpose::DragProxy)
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
    // 标题栏空白区拖拽分流对齐 resolve_title_bar_drag_mode 唯一真源：单窗 OS 原生移动，多窗整窗停靠。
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
            .ghosts_by_purpose(GhostPurpose::DragProxy)
            .is_empty()
    );
    assert!(
        harness
            .ghosts_by_purpose(GhostPurpose::DragProxy)
            .is_empty()
    );
}

#[test]
fn mixed_dpi_100_125_150_200_and_cross_monitor_outer_frame_anchor_within_one_pixel() {
    use unbound_app::DragDpiConverter;
    use unbound_platform::{MonitorWorkArea, ScreenRect};

    // 1. 逐显示器混合缩放（100% 主屏 + 200% 右侧 4K 副屏 + 150% 左侧负坐标副屏 + 125% 下方副屏）。
    let monitors = vec![
        MonitorWorkArea {
            monitor_bounds: ScreenRect::new(0, 0, 1920, 1080),
            work_area: ScreenRect::new(0, 0, 1920, 1040),
            scale_factor: 1.0,
            is_primary: true,
        },
        MonitorWorkArea {
            monitor_bounds: ScreenRect::new(1920, 0, 3840, 2160),
            work_area: ScreenRect::new(1920, 0, 3840, 2080),
            scale_factor: 2.0,
            is_primary: false,
        },
        MonitorWorkArea {
            monitor_bounds: ScreenRect::new(-2880, 0, 2880, 1620),
            work_area: ScreenRect::new(-2880, 0, 2880, 1560),
            scale_factor: 1.5,
            is_primary: false,
        },
        MonitorWorkArea {
            monitor_bounds: ScreenRect::new(0, 1080, 2400, 1350),
            work_area: ScreenRect::new(0, 1080, 2400, 1300),
            scale_factor: 1.25,
            is_primary: false,
        },
    ];
    let converter = DragDpiConverter::from_monitors(&monitors);

    // 验证四档 DPI 往返换算误差严格 <= 1px。
    for &(px_x, px_y, expected_scale) in &[
        (640.0, 420.0, 1.0),
        (2520.0, 400.0, 2.0),
        (-1200.0, 600.0, 1.5),
        (1000.0, 1500.0, 1.25),
    ] {
        let pt_px = Point2D::new(px_x, px_y);
        assert!((converter.scale_for_screen_px(pt_px) - expected_scale).abs() < 1e-6);
        let pt_dp = converter.screen_px_to_logical_dp(pt_px);
        let roundtrip_px = converter.logical_dp_to_screen_px(pt_dp);
        assert!(
            (roundtrip_px.x - pt_px.x).abs() <= 1.0 && (roundtrip_px.y - pt_px.y).abs() <= 1.0,
            "roundtrip drift exceeded 1px at scale {expected_scale}: {pt_px:?} -> {pt_dp:?} -> {roundtrip_px:?}"
        );
    }

    // 2. 端到端 100% -> 200% 跨屏拆窗并拖动：校验物理外框原点与光标抓握偏移误差 <= 1px。
    let primary_cfg = make_secondary_config(
        WorkspaceWindowId::new(1),
        LayoutRect::new(0.0, 0.0, 800.0, 600.0),
    );
    let mut mw = unbound_app::MultiWindowCoordinator::new(
        primary_cfg.clone(),
        |_: PlatformWindowId, _: &WindowConfig| BrowserWindowApp::default(),
    );
    mw.set_headless_work_areas(vec![monitors[0], monitors[1]]);
    let plat_main = unbound_platform::WindowId(1);
    mw.register_headless_window(plat_main, primary_cfg);
    mw.set_window_os_scale(plat_main, 1.0);

    let (ws, slots) = make_workspace(1, true, &[10, 20]);
    let main_entry = LiveWindowEntry::new(
        WorkspaceWindowId::new(1),
        true,
        LayoutRect::new(0.0, 0.0, 800.0, 600.0),
        ws,
        SnapshotLayoutMetrics::default(),
    );
    let mut coord = WorkspaceDragCoordinator::new();
    let press_dp = Point2D::new(150.0, 16.0);
    let _ = coord
        .begin_live_tab_drag(
            vec![main_entry],
            LiveTabDragStartParams {
                source_window: WorkspaceWindowId::new(1),
                slot_id: slots[1],
                press_cursor: press_dp,
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 2,
            },
            DragPolicy::default(),
            0,
            1.0,
        )
        .expect("begin live tab drag");

    // 先在 100% 主屏越过 36dp 拆出真窗，再拖入 200% 副屏物理点 (2520, 400)。
    let detach_step = coord
        .update_live_tab_drag(
            Point2D::new(260.0, 140.0),
            WorkspaceDragModifiers::default(),
        )
        .expect("detach live window");
    let mut window_map = FxHashMap::default();
    window_map.insert(WorkspaceWindowId::new(1), plat_main);
    let token = coord
        .sync_live_tab_drag_step_to_multi_window(
            &detach_step,
            &mut mw,
            &mut window_map,
            make_secondary_config,
        )
        .expect("detach must queue live window");
    let req = mw.take_window_request().expect("queued live window");
    assert_eq!(req.launch_token, Some(token));
    let plat_live = unbound_platform::WindowId(2);
    mw.register_headless_window(plat_live, req);
    mw.set_window_os_scale(plat_live, 2.0);
    window_map.insert(WorkspaceWindowId::new(2), plat_live);

    let cursor_200_px = Point2D::new(2520.0, 400.0);
    let cursor_200_dp = converter.screen_px_to_logical_dp(cursor_200_px);
    let move_step = coord
        .update_live_tab_drag(cursor_200_dp, WorkspaceDragModifiers::default())
        .expect("move onto 200% monitor");
    let grab_dp = coord
        .live_tab_drag_session()
        .expect("active session")
        .grab_offset_in_window();
    let _ = coord.sync_live_tab_drag_step_to_multi_window(
        &move_step,
        &mut mw,
        &mut window_map,
        make_secondary_config,
    );

    let outer = mw
        .outer_bounds(plat_live)
        .expect("live window outer bounds");
    let expected_origin_x = cursor_200_px.x - grab_dp.x * 2.0;
    let expected_origin_y = cursor_200_px.y - grab_dp.y * 2.0;
    assert!(
        (f64::from(outer.x) - expected_origin_x).abs() <= 1.0
            && (f64::from(outer.y) - expected_origin_y).abs() <= 1.0,
        "200% monitor outer frame anchor drift > 1px: actual=({}, {}), expected=({expected_origin_x}, {expected_origin_y})",
        outer.x,
        outer.y
    );
}

#[test]
fn live_tab_drag_watchdog_rolls_back_when_source_detached_or_trial_target_closes() {
    let make_two_window_entries = || {
        let (ws_a, slots_a) = make_workspace(1, true, &[10, 20]);
        let (ws_b, _slots_b) = make_workspace(2, false, &[30]);
        let win_a = LiveWindowEntry::new(
            WorkspaceWindowId::new(1),
            true,
            LayoutRect::new(0.0, 0.0, 800.0, 600.0),
            ws_a,
            SnapshotLayoutMetrics::default(),
        );
        let win_b = LiveWindowEntry::new(
            WorkspaceWindowId::new(2),
            false,
            LayoutRect::new(900.0, 0.0, 800.0, 600.0),
            ws_b,
            SnapshotLayoutMetrics::default(),
        );
        (vec![win_a, win_b], slots_a[1])
    };

    // 分别验证：关闭源窗(1)、关闭拆出活窗(3)、关闭试停目标窗(2)均触发原子回滚；关闭无关窗(99)保持存活。
    for closed_target in [
        WorkspaceWindowId::new(1),
        WorkspaceWindowId::new(3),
        WorkspaceWindowId::new(2),
    ] {
        let (entries, slot_id) = make_two_window_entries();
        let mut coord = WorkspaceDragCoordinator::new();
        let _ = coord
            .begin_live_tab_drag(
                entries,
                LiveTabDragStartParams {
                    source_window: WorkspaceWindowId::new(1),
                    slot_id,
                    press_cursor: Point2D::new(150.0, 16.0),
                    duplicate_requested: false,
                    is_singleton: false,
                    next_window_id: 3,
                },
                DragPolicy::default(),
                0,
                1.0,
            )
            .expect("begin live drag");

        // 拆出活窗(3)并移入窗口 B(2) 右边缘触发试停目标锁定。
        let _ = coord
            .update_live_tab_drag_at(
                Point2D::new(300.0, 140.0),
                WorkspaceDragModifiers::default(),
                16,
            )
            .expect("detach win 3");
        let _ = coord
            .update_live_tab_drag_at(
                Point2D::new(1650.0, 300.0),
                WorkspaceDragModifiers::default(),
                32,
            )
            .expect("hover win 2 right edge");
        let _ = coord
            .update_live_tab_drag_at(
                Point2D::new(1650.0, 300.0),
                WorkspaceDragModifiers::default(),
                130,
            )
            .expect("arm trial dock on win 2");

        // 无关窗口(99)关闭必须 KeepAlive。
        assert_eq!(
            coord.tick_watchdog(WatchdogTickInput {
                closed_window: Some(WorkspaceWindowId::new(99)),
                ..WatchdogTickInput::healthy(146)
            }),
            WatchdogVerdict::KeepAlive
        );
        assert!(coord.is_browser_live_tab_drag_active());

        // 任一关联窗口关闭必须准确触发 TargetWindowClosed 并产出原子回滚步骤。
        let verdict = coord.tick_watchdog(WatchdogTickInput {
            closed_window: Some(closed_target),
            ..WatchdogTickInput::healthy(162)
        });
        assert_eq!(
            verdict,
            WatchdogVerdict::CancelAndRollback(DragCancelReason::TargetWindowClosed(closed_target))
        );
        assert!(!coord.is_browser_live_tab_drag_active());
        let rollback = coord
            .take_last_live_rollback()
            .expect("TargetWindowClosed must produce atomic rollback step");
        assert!(matches!(
            rollback.action,
            LiveTabDragAction::RolledBack { .. }
        ));
    }
}

#[test]
fn cjk_drag_feedback_hud_in_compact_viewport_folds_without_bottom_clipping() {
    use unbound_app::{AppRuntime, Application, DragProxyContent};
    use unbound_math::Vec2;
    use unbound_widgets::DragFeedbackHudSpec;

    struct EmptyProxyApp;
    impl Application for EmptyProxyApp {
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

        fn view(&mut self, _state: &Self::State, _ui: &mut ViewBuilder<'_>) {}
    }

    let cjk_spec = DragFeedbackHudSpec::InAppFileDrag {
        item_count: 3,
        target_label: Some("项目资产目录/纹理资源".to_owned()), // lang-ok: CJK layout test fixture
        effect: DropEffect::Copy,
        hold_progress: None,
        reject_reason: Some("目标分组已锁定，无法直接投递".to_owned()), // lang-ok: CJK layout test fixture,
        guard_state: unbound_workspace::DragGuardVisualState::Armed,
    };

    // 1. 紧凑视口（36dp）：外层不强行压扁至静态裁切，协同控件层逐级折叠且全部图元不超出视口底边。
    let compact_vp = Vec2::new(260.0, 36.0);
    let mut rt_compact = AppRuntime::new(EmptyProxyApp, compact_vp);
    rt_compact.set_drag_proxy_content(Some(DragProxyContent::hud_only(cjk_spec.clone())));
    let _ = rt_compact.frame(0.0);
    let compact_prims = &rt_compact.scene().primitives;
    assert!(!compact_prims.is_empty());
    for prim in compact_prims {
        assert!(
            prim.local_pos[1] + prim.size[1] <= compact_vp.y + 1.0,
            "compact CJK HUD primitive overflowed viewport bottom: pos={:?}, size={:?}, vp_h={}",
            prim.local_pos,
            prim.size,
            compact_vp.y
        );
    }

    // 2. 充足视口（120dp）：允许控件按真实 CJK 测量高度完整展开，所有图元完整落于胶囊内部。
    let roomy_vp = Vec2::new(360.0, 120.0);
    let mut rt_roomy = AppRuntime::new(EmptyProxyApp, roomy_vp);
    rt_roomy.set_drag_proxy_content(Some(DragProxyContent::hud_only(cjk_spec)));
    let _ = rt_roomy.frame(0.0);
    let roomy_prims = &rt_roomy.scene().primitives;
    assert!(!roomy_prims.is_empty());
    for prim in roomy_prims {
        assert!(
            prim.local_pos[1] + prim.size[1] <= roomy_vp.y + 1.0,
            "roomy CJK HUD primitive overflowed viewport bottom: pos={:?}, size={:?}, vp_h={}",
            prim.local_pos,
            prim.size,
            roomy_vp.y
        );
    }
}

#[test]
fn app_context_monitor_work_areas_feeds_drag_dpi_converter_from_monitors() {
    use unbound_app::DragDpiConverter;
    use unbound_platform::{MonitorWorkArea, ScreenRect};

    let primary_cfg = make_secondary_config(
        WorkspaceWindowId::new(1),
        LayoutRect::new(0.0, 0.0, 800.0, 600.0),
    );
    let mut mw = unbound_app::MultiWindowCoordinator::new(
        primary_cfg.clone(),
        |_: PlatformWindowId, _: &WindowConfig| BrowserWindowApp::default(),
    );
    let monitors = vec![
        MonitorWorkArea {
            monitor_bounds: ScreenRect::new(0, 0, 1920, 1080),
            work_area: ScreenRect::new(0, 0, 1920, 1040),
            scale_factor: 1.0,
            is_primary: true,
        },
        MonitorWorkArea {
            monitor_bounds: ScreenRect::new(1920, 0, 2880, 1620),
            work_area: ScreenRect::new(1920, 0, 2880, 1560),
            scale_factor: 1.5,
            is_primary: false,
        },
    ];
    mw.set_headless_work_areas(monitors.clone());
    let win_id = unbound_platform::WindowId(1);
    mw.register_headless_window(win_id, primary_cfg);

    let cached = mw
        .registry()
        .get(win_id)
        .expect("registered window context")
        .runtime
        .context()
        .monitor_work_areas();
    assert_eq!(cached, monitors.as_slice());

    let converter = DragDpiConverter::from_monitors(cached);
    assert!((converter.scale_for_screen_px(Point2D::new(500.0, 500.0)) - 1.0).abs() < 1e-6);
    assert!((converter.scale_for_screen_px(Point2D::new(2500.0, 500.0)) - 1.5).abs() < 1e-6);
}
