//! 左右抽屉收敛（`drawer_left` / `drawer_right` -> `StandardModal` 停靠变体）与
//! 托管浮层宿主入口（`ToastHost`、`CommandPalette`、`Tour`）集成契约测试（#1734 / ADR-0126）。

use unbound_app::prelude::*;
use unbound_app::{Edges, ModalSizePreset, StandardModal, collect_backdrops};
use unbound_input::{DefaultActionPolicy, EscapePolicy};

const HOST_BTN_KEY: u64 = 0xD173_4001;
const DRAWER_SCRIM_KEY: u64 = 0xD173_4010;
const DRAWER_CARD_KEY: u64 = 0xD173_4011;
const DRAWER_BTN_A: u64 = 0xD173_4012;
const DRAWER_BTN_B: u64 = 0xD173_4013;

const TOAST_HOST_KEY: u64 = 0xD173_4020;
const FLOATING_ISLAND_KEY: u64 = 0xD173_4021;
const FLOATING_BTN_KEY: u64 = 0xD173_4022;

const PALETTE_KEY: u64 = 0xD173_4030;
const TOUR_KEY: u64 = 0xD173_4040;

// ============================================================================
// 1. Drawer 左右停靠对称契约（StandardModal 停靠变体薄包装）
// ============================================================================

#[derive(Clone, Copy, PartialEq, Eq)]
enum DrawerSideMode {
    Left,
    Right,
}

struct DrawerSymmetryState {
    side: DrawerSideMode,
    open: bool,
    dismissed: Vec<u64>,
    clicked: Vec<u64>,
}

struct DrawerSymmetryApp;

impl Application for DrawerSymmetryApp {
    type State = DrawerSymmetryState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        DrawerSymmetryState {
            side: DrawerSideMode::Left,
            open: true,
            dismissed: Vec::new(),
            clicked: Vec::new(),
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::OverlayDismissed { node } => {
                state.dismissed.push(node);
                if node == DRAWER_SCRIM_KEY {
                    state.open = false;
                }
                EventOutcome::new(DirtyFlags::ALL)
            }
            AppEvent::Click { node, .. } => {
                state.clicked.push(node);
                EventOutcome::new(DirtyFlags::NONE)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        ui.button(
            HOST_BTN_KEY,
            ButtonDesc::new(Rect::new(360.0, 40.0, 120.0, 32.0), "Host Button"),
        );
        if state.open {
            let build_body = |drawer: &mut ViewBuilder<'_>| {
                drawer.button(DRAWER_BTN_A, ButtonDesc::label("Action A"));
                drawer.button(DRAWER_BTN_B, ButtonDesc::label("Action B"));
            };
            match state.side {
                DrawerSideMode::Left => {
                    ui.drawer_left(DRAWER_SCRIM_KEY, DRAWER_CARD_KEY, 300.0, build_body);
                }
                DrawerSideMode::Right => {
                    ui.drawer_right(DRAWER_SCRIM_KEY, DRAWER_CARD_KEY, 300.0, build_body);
                }
            }
        }
    }
}

#[test]
fn drawer_left_and_right_share_standard_modal_contract_and_surface_chrome() {
    // 1. 构造层契约对称：内边距、EscapePolicy、DefaultActionPolicy 与 ResizableSpec 行为一致。
    let left_cfg = StandardModal::drawer_left(DRAWER_SCRIM_KEY, DRAWER_CARD_KEY, 300.0)
        .default_action(DefaultActionPolicy::Confirm(DRAWER_BTN_A))
        .with_resizable(ResizableSpec::new(UiStateScope::Ephemeral));
    let right_cfg = StandardModal::drawer_right(DRAWER_SCRIM_KEY, DRAWER_CARD_KEY, 300.0)
        .default_action(DefaultActionPolicy::Confirm(DRAWER_BTN_A))
        .with_resizable(ResizableSpec::new(UiStateScope::Ephemeral));

    assert_eq!(
        left_cfg.placement,
        ModalPlacement::DockedLeft { margin: 0.0 }
    );
    assert_eq!(
        right_cfg.placement,
        ModalPlacement::DockedRight { margin: 0.0 }
    );
    assert_eq!(
        left_cfg.resolved_content_padding(),
        OverlayPaddingPreset::Comfortable.to_edges()
    );
    assert_eq!(
        left_cfg.resolved_content_padding(),
        right_cfg.resolved_content_padding()
    );
    assert_eq!(left_cfg.resolved_escape_policy(), EscapePolicy::Dismiss);
    assert_eq!(
        left_cfg.resolved_escape_policy(),
        right_cfg.resolved_escape_policy()
    );
    assert_eq!(
        left_cfg.resolved_default_action(),
        DefaultActionPolicy::Confirm(DRAWER_BTN_A)
    );
    assert_eq!(
        left_cfg.resolved_default_action(),
        right_cfg.resolved_default_action()
    );
    assert_eq!(
        left_cfg.resize_behavior_mode(),
        ResizeBehaviorMode::SingleEdge
    );
    assert_eq!(
        right_cfg.resize_behavior_mode(),
        ResizeBehaviorMode::SingleEdge
    );
    assert_ne!(left_cfg.resolve_resize_edges_mask(), 0);
    assert_ne!(right_cfg.resolve_resize_edges_mask(), 0);
    assert_ne!(
        left_cfg.resolve_resize_edges_mask() & ResizeHandle::Right.bit(),
        0
    );
    assert_ne!(
        right_cfg.resolve_resize_edges_mask() & ResizeHandle::Left.bit(),
        0
    );

    // 2. 运行时对称验证：左右停靠均走 SurfaceChrome::overlay、Modal 焦点陷阱与 Esc 退栈。
    for side in [DrawerSideMode::Left, DrawerSideMode::Right] {
        let mut rt = AppRuntime::new(DrawerSymmetryApp, Vec2::new(960.0, 640.0));
        rt.state_mut().side = side;
        rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
        rt.invalidate();
        let _ = rt.frame(1.0 / 60.0);

        // 左右抽屉保持 SurfaceRole::Panel 亚克力透底表面（SurfaceStyle::Acrylic 下产生背板模糊请求）。
        let acrylic_backdrops = collect_backdrops(&rt.scene().backdrops, 1.0);
        assert!(
            !acrylic_backdrops.is_empty(),
            "drawer must use SurfaceRole::Panel acrylic backdrop in SurfaceStyle::Acrylic"
        );

        // 切至 Solid 后同样保持零模糊
        rt.context_mut().set_surface_style(SurfaceStyle::Solid);
        let _ = rt.frame(1.0 / 60.0);
        let solid_backdrops = collect_backdrops(&rt.scene().backdrops, 1.0);
        assert!(
            solid_backdrops.is_empty(),
            "drawer must remain zero-blur in SurfaceStyle::Solid"
        );

        // 模态焦点陷阱已挂载到 DRAWER_SCRIM_KEY 对应作用域
        assert_eq!(
            rt.focus().active_modal_scope(),
            Some(ScopeId::from_raw(DRAWER_SCRIM_KEY)),
            "drawer must install FocusTrapLevel::Modal"
        );
        let session = rt
            .overlays()
            .keyboard_session(DRAWER_SCRIM_KEY)
            .expect("drawer keyboard session");
        assert_eq!(session.escape_policy, EscapePolicy::Dismiss);

        // 点击抽屉内部不得冒泡触发遮罩键
        let drawer_bounds = rt
            .overlays()
            .stack()
            .entries()
            .iter()
            .find(|e| e.node == DRAWER_SCRIM_KEY)
            .expect("drawer overlay entry")
            .bounds;
        let inside = Vec2::new(
            drawer_bounds.origin.x + drawer_bounds.width() * 0.5,
            drawer_bounds.max().y - 16.0,
        );
        let _ = rt.pointer_down(inside, PointerButton::Left);
        let _ = rt.pointer_up(inside, PointerButton::Left);
        assert!(
            !rt.state().clicked.contains(&DRAWER_SCRIM_KEY),
            "clicking inside drawer must not bubble to scrim"
        );

        // Esc 统一退栈关闭
        let (_, consumed) =
            rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
        let _ = rt.frame(1.0 / 60.0);
        assert!(consumed, "Escape must be consumed by drawer");
        assert!(!rt.state().open, "Escape must dismiss drawer");
        assert_eq!(rt.state().dismissed, vec![DRAWER_SCRIM_KEY]);
    }
}

// ============================================================================
// 2. ToastHost 声明式托管宿主：TopMost + SurfaceChrome::overlay + 避让注册
// ============================================================================

struct ToastHostAppState {
    stack: ToastStack,
}

struct ToastHostApp;

impl Application for ToastHostApp {
    type State = ToastHostAppState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        let mut stack = ToastStack::new();
        let mut t1 = ToastEntry::new(1, "Build finished", Severity::Success)
            .with_message("All checks passed.");
        t1.opacity_spring.value = 1.0;
        t1.y_spring.value = 0.0;
        let mut t2 = ToastEntry::new(2, "Sync ready", Severity::Info)
            .with_message("Workspace synchronized.");
        t2.opacity_spring.value = 1.0;
        t2.y_spring.value = 0.0;
        stack.push(t1);
        stack.push(t2);
        ToastHostAppState { stack }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        #[expect(deprecated)]
        let _ = ui.toast_host(
            TOAST_HOST_KEY,
            &state.stack,
            ToastHostDesc::new()
                .with_anchor(ToastAnchor::BottomEnd)
                .with_width(320.0),
        );

        // 在右下角与 ToastHost 重叠的位置声明一个开启避让的悬浮岛，验证避让坐标注册生效。
        let island_desc = FloatingSurfaceDesc::row(Vec2::new(500.0, 480.0)).with_avoidance(
            FlyoutAvoidanceConfig {
                priority: 10,
                role: AvoidanceRole::Movable,
                ..FlyoutAvoidanceConfig::default()
            },
        );
        let _ = ui.floating_surface(FLOATING_ISLAND_KEY, island_desc, |island| {
            island.button(FLOATING_BTN_KEY, ButtonDesc::label("Status"));
        });
    }
}

#[test]
fn toast_host_mounts_topmost_overlay_surface_and_registers_avoidance_zone() {
    let mut rt = AppRuntime::new(ToastHostApp, Vec2::new(800.0, 600.0));
    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
    let _ = rt.frame(1.0 / 60.0);

    // 1. ToastHost 以 OverlayKind::Toast 注册且不阻断、不抢焦，两条通知节点均已挂载。
    let toast_entry = rt
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == TOAST_HOST_KEY)
        .expect("ToastHost must register in OverlayStack");
    assert_eq!(toast_entry.kind, OverlayKind::Toast);
    assert!(rt.overlays().is_non_blocking_overlay(TOAST_HOST_KEY));
    assert!(
        rt.world()
            .find_key(toast_host_item_key(TOAST_HOST_KEY, 1))
            .is_some()
    );
    assert!(
        rt.world()
            .find_key(toast_host_item_key(TOAST_HOST_KEY, 2))
            .is_some()
    );

    // 2. 经 SurfaceChrome::overlay 渲染：Acrylic 产出模糊请求，切至 Solid 归零。
    let acrylic_backdrops = collect_backdrops(&rt.scene().backdrops, 1.0);
    assert!(
        !acrylic_backdrops.is_empty(),
        "ToastHost cards must emit backdrop blur via SurfaceChrome::overlay in Acrylic style"
    );

    // 3. 避让排除区生效：重叠区的 FloatingSurface 必须避开 ToastHost 包围盒。
    let island_bounds = rt
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == FLOATING_ISLAND_KEY)
        .expect("FloatingSurface entry")
        .bounds;
    assert!(
        !island_bounds.intersects(&toast_entry.bounds),
        "FloatingSurface must avoid ToastHost exclusion zone: island={island_bounds:?}, toast={:?}",
        toast_entry.bounds
    );

    rt.context_mut().set_surface_style(SurfaceStyle::Solid);
    let _ = rt.frame(1.0 / 60.0);
    let solid_backdrops = collect_backdrops(&rt.scene().backdrops, 1.0);
    assert!(
        solid_backdrops.is_empty(),
        "ToastHost must respond to SurfaceStyle::Solid by disabling backdrop blur"
    );

    // 4. 清空堆栈后自动卸载浮层。
    rt.state_mut().stack.clear();
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.overlays().stack().contains(TOAST_HOST_KEY));
}

// ============================================================================
// 3. CommandPalette 声明式托管宿主：入焦、焦点陷阱、Esc/快捷键关闭与焦点归还
// ============================================================================

struct CommandPaletteHostState {
    palette: CommandPaletteState,
    dismissed: Vec<u64>,
}

struct CommandPaletteHostApp;

impl Application for CommandPaletteHostApp {
    type State = CommandPaletteHostState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        let cmds = vec![
            Command::new(1, "Open File", "File"),
            Command::new(2, "Toggle Theme", "Appearance"),
        ];
        CommandPaletteHostState {
            palette: CommandPaletteState::new(cmds),
            dismissed: Vec::new(),
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::OverlayDismissed { node } => {
                state.dismissed.push(node);
                if node == PALETTE_KEY {
                    state.palette.close();
                }
                EventOutcome::new(DirtyFlags::ALL)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        ui.button(
            HOST_BTN_KEY,
            ButtonDesc::new(Rect::new(20.0, 20.0, 120.0, 32.0), "Trigger"),
        );
        ui.command_palette(
            PALETTE_KEY,
            CommandPaletteDesc::new(Rect::ZERO),
            &state.palette,
        );
    }
}

#[test]
fn command_palette_host_manages_focus_trap_escape_shortcut_close_and_surface_chrome() {
    let mut rt = AppRuntime::new(CommandPaletteHostApp, Vec2::new(1024.0, 720.0));
    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
    let _ = rt.frame(1.0 / 60.0);

    // 1. 打开前焦点位于宿主按钮。
    rt.focus_node(Some(HOST_BTN_KEY));
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(rt.focus().focused(), Some(FocusId::new(HOST_BTN_KEY)));

    // 2. 打开命令面板：自动入焦至命令面板主体、激活 Modal 焦点陷阱并走 SurfaceChrome::overlay。
    rt.state_mut().palette.open();
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    let expected_cp_focus = FocusId::new(command_palette_input_key(PALETTE_KEY));
    assert_eq!(
        rt.focus().focused(),
        Some(expected_cp_focus),
        "opening CommandPalette must focus its input/body node"
    );
    assert_eq!(
        rt.focus().active_modal_scope(),
        Some(ScopeId::from_raw(PALETTE_KEY)),
        "CommandPalette must install FocusTrapLevel::Modal"
    );
    assert!(
        !collect_backdrops(&rt.scene().backdrops, 1.0).is_empty(),
        "CommandPalette must emit backdrop via SurfaceChrome::overlay in Acrylic style"
    );

    // 3. Tab 导航不得逃逸至宿主按钮。
    rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(1.0 / 60.0);
    assert_ne!(
        rt.focus().focused(),
        Some(FocusId::new(HOST_BTN_KEY)),
        "Tab inside CommandPalette must stay trapped inside modal scope"
    );

    // 4. 切换至 SurfaceStyle::Solid 后关闭模糊。
    rt.context_mut().set_surface_style(SurfaceStyle::Solid);
    let _ = rt.frame(1.0 / 60.0);
    assert!(collect_backdrops(&rt.scene().backdrops, 1.0).is_empty());

    // 5. Esc 退栈关闭并归还焦点至原宿主按钮。
    let (_, consumed) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(1.0 / 60.0);
    assert!(consumed);
    assert!(!rt.state().palette.open);
    assert_eq!(rt.state().dismissed, vec![PALETTE_KEY]);
    assert_eq!(
        rt.focus().focused(),
        Some(FocusId::new(HOST_BTN_KEY)),
        "Escape dismissing CommandPalette must restore focus to previous host control"
    );

    // 6. 再次打开后通过应用快捷键/状态切换关闭（state.close()），同样归还焦点。
    rt.state_mut().palette.open();
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(rt.focus().focused(), Some(expected_cp_focus));

    rt.state_mut().palette.close();
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.overlays().stack().contains(PALETTE_KEY));
    assert_eq!(
        rt.focus().focused(),
        Some(FocusId::new(HOST_BTN_KEY)),
        "programmatic/shortcut close of CommandPalette must restore focus"
    );
}

// ============================================================================
// 4. Tour 托管宿主：OverlayManager 焦点与 Esc 退栈 + SurfaceChrome::overlay
// ============================================================================

struct TourHostState {
    tour: TourState,
    dismissed: Vec<u64>,
}

struct TourHostApp;

impl Application for TourHostApp {
    type State = TourHostState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        TourHostState {
            tour: TourState {
                active: false,
                step: 0,
            },
            dismissed: Vec::new(),
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::OverlayDismissed { node } => {
                state.dismissed.push(node);
                if node == TOUR_KEY {
                    state.tour.active = false;
                }
                EventOutcome::new(DirtyFlags::ALL)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let target = Rect::new(120.0, 100.0, 140.0, 36.0);
        ui.button(HOST_BTN_KEY, ButtonDesc::new(target, "Target Control"));
        let desc = TourDesc::new(Rect::ZERO, target, "Step 1: Try this button");
        let _ = ui.tour(TOUR_KEY, desc, &state.tour);
    }
}

#[test]
fn tour_host_integrates_overlay_manager_focus_escape_and_surface_style() {
    let mut rt = AppRuntime::new(TourHostApp, Vec2::new(960.0, 640.0));
    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
    let _ = rt.frame(1.0 / 60.0);

    // 1. 启动前焦点在目标宿主按钮。
    rt.focus_node(Some(HOST_BTN_KEY));
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(rt.focus().focused(), Some(FocusId::new(HOST_BTN_KEY)));

    // 2. 启动 Tour：接入 OverlayManager 模态陷阱、自动入焦至 Next 按钮、气泡经 SurfaceChrome::overlay 渲染。
    rt.state_mut().tour.active = true;
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    let expected_next_btn = FocusId::new(tour_next_node(tour_widget_key(TOUR_KEY)));
    assert!(rt.overlays().stack().contains(TOUR_KEY));
    assert_eq!(
        rt.focus().active_modal_scope(),
        Some(ScopeId::from_raw(TOUR_KEY))
    );
    assert_eq!(
        rt.focus().focused(),
        Some(expected_next_btn),
        "opening Tour must focus its Next action button"
    );
    assert!(
        !collect_backdrops(&rt.scene().backdrops, 1.0).is_empty(),
        "Tour bubble must emit backdrop via SurfaceChrome::overlay in Acrylic style"
    );

    // 3. 切换全局 SurfaceStyle 至 Solid 与 Flat 均正常响应并关闭模糊。
    for style in [SurfaceStyle::Solid, SurfaceStyle::Flat] {
        rt.context_mut().set_surface_style(style);
        let _ = rt.frame(1.0 / 60.0);
        assert!(
            collect_backdrops(&rt.scene().backdrops, 1.0).is_empty(),
            "Tour bubble must disable backdrop blur in {style:?}"
        );
    }

    // 4. Esc 退栈关闭并归还焦点至原宿主按钮。
    let (_, consumed) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(1.0 / 60.0);
    assert!(consumed);
    assert!(!rt.state().tour.active);
    assert_eq!(rt.state().dismissed, vec![TOUR_KEY]);
    assert_eq!(
        rt.focus().focused(),
        Some(FocusId::new(HOST_BTN_KEY)),
        "Escape dismissing Tour must restore focus to previous host button"
    );

    // 额外校验：StandardModal::docked_left 快捷构造器与 Edges 对齐。
    let docked_left = StandardModal::new(DRAWER_SCRIM_KEY, ModalSizePreset::Sm)
        .docked_left(12.0)
        .content_padding_preset(OverlayPaddingPreset::Compact);
    assert_eq!(
        docked_left.placement,
        ModalPlacement::DockedLeft { margin: 12.0 }
    );
    assert_eq!(docked_left.resolved_content_padding(), Edges::all(4.0));
}

// ============================================================================
// 5. 运行时托管 Drawer：消费 MotionPolicy（reduced_motion / speed_scale）与自动步进
// ============================================================================

const MANAGED_DRAWER_KEY: u64 = 0xD173_4090;
const MANAGED_DRAWER_CHILD_KEY: u64 = 0xD173_4091;

struct ManagedDrawerState {
    open: bool,
    side: unbound_widgets::DrawerSide,
}

struct ManagedDrawerApp;

impl Application for ManagedDrawerApp {
    type State = ManagedDrawerState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        ManagedDrawerState {
            open: false,
            side: unbound_widgets::DrawerSide::Right,
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::default()
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        ui.drawer(
            MANAGED_DRAWER_KEY,
            state.side,
            280.0,
            state.open,
            |drawer| {
                drawer.button(MANAGED_DRAWER_CHILD_KEY, ButtonDesc::label("Drawer Item"));
            },
        );
    }
}

#[test]
fn managed_drawer_auto_steps_and_respects_motion_policy_reduced_and_speed_scale() {
    // 1. 默认策略：打开抽屉后由 AppRuntime 自动步进直至收敛，收敛后次帧零唤醒。
    let mut rt = AppRuntime::new(ManagedDrawerApp, Vec2::new(960.0, 640.0));
    rt.frame(0.0);
    assert_eq!(rt.drawer_openness(MANAGED_DRAWER_KEY), Some(0.0));
    assert!(!rt.has_active_animations());

    rt.state_mut().open = true;
    rt.invalidate();
    rt.frame(0.0);
    assert!(rt.has_active_animations());

    let mid_dirty = rt.tick(1.0 / 60.0);
    let _ = rt.frame(0.0);
    assert!(mid_dirty.contains(DirtyFlags::LAYOUT | DirtyFlags::PAINT));
    let normal_openness = rt.drawer_openness(MANAGED_DRAWER_KEY).unwrap();
    assert!(normal_openness > 0.0 && normal_openness < 1.0);

    for _ in 0..80 {
        let _ = rt.tick(1.0 / 60.0);
        let _ = rt.frame(0.0);
    }
    assert!((rt.drawer_openness(MANAGED_DRAWER_KEY).unwrap() - 1.0).abs() < 1e-4);
    assert_eq!(rt.tick(1.0 / 60.0), DirtyFlags::NONE);
    assert!(!rt.has_active_animations());

    // 2. 2.0x 倍速推进比 1.0x 更快。
    let mut fast_rt = AppRuntime::new(ManagedDrawerApp, Vec2::new(960.0, 640.0));
    fast_rt.set_motion_policy(unbound_anim::MotionPolicy::new(false, 2.0));
    fast_rt.frame(0.0);
    fast_rt.state_mut().open = true;
    fast_rt.invalidate();
    fast_rt.frame(0.0);
    let _ = fast_rt.tick(1.0 / 60.0);
    let _ = fast_rt.frame(0.0);
    let fast_openness = fast_rt.drawer_openness(MANAGED_DRAWER_KEY).unwrap();
    assert!(
        fast_openness > normal_openness,
        "2.0x speed_scale should open drawer faster: fast={fast_openness} vs normal={normal_openness}"
    );

    // 3. reduced_motion 0ms 瞬切且零唤醒。
    rt.set_motion_policy(unbound_anim::MotionPolicy::reduced());
    rt.state_mut().open = false;
    rt.invalidate();
    rt.frame(0.0);
    assert_eq!(rt.drawer_openness(MANAGED_DRAWER_KEY), Some(0.0));
    assert!(!rt.has_active_animations());
    assert_eq!(rt.tick(1.0 / 60.0), DirtyFlags::NONE);
}

struct ToastDismissDirectionState {
    stack: ToastStack,
    anchor: ToastAnchor,
}

struct ToastDismissDirectionApp;

impl Application for ToastDismissDirectionApp {
    type State = ToastDismissDirectionState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        let mut stack = ToastStack::new();
        for id in 1..=3 {
            let mut entry = ToastEntry::new(id, format!("Toast {id}"), Severity::Info)
                .with_message("Exit direction contract");
            entry.opacity_spring.value = 1.0;
            entry.y_spring.value = 0.0;
            stack.push(entry);
        }
        ToastDismissDirectionState {
            stack,
            anchor: ToastAnchor::BottomEnd,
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

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        #[expect(deprecated)]
        let _ = ui.toast_host(
            TOAST_HOST_KEY,
            &state.stack,
            ToastHostDesc::new()
                .with_anchor(state.anchor)
                .with_width(320.0),
        );
    }
}

#[test]
fn toast_host_dismissing_first_item_slides_toward_anchor_without_reverse_jump() {
    for (anchor, expect_downward) in [(ToastAnchor::BottomEnd, true), (ToastAnchor::TopEnd, false)]
    {
        let mut rt = AppRuntime::new(ToastDismissDirectionApp, Vec2::new(800.0, 600.0));
        rt.context_mut().set_reduced_motion(false);
        rt.state_mut().anchor = anchor;
        rt.invalidate();
        let _ = rt.frame(1.0 / 60.0);

        let first_id = rt.state().stack.render_entries()[0].id;
        let first_key = toast_host_item_key(TOAST_HOST_KEY, first_id);
        let span_before = rt
            .scene()
            .node_spans
            .get(&first_key)
            .copied()
            .expect("toast span before dismiss");
        let y_before = rt.scene().primitives[span_before.0 as usize].local_pos[1];

        // 关闭首项：立即保持原槽位，绝不因队尾追加产生反向弹跳。
        rt.state_mut().stack.dismiss(first_id);
        rt.invalidate();
        let _ = rt.frame(1.0 / 60.0);
        let span_first = rt
            .scene()
            .node_spans
            .get(&first_key)
            .copied()
            .expect("toast span on first dismissing frame");
        let y_first = rt.scene().primitives[span_first.0 as usize].local_pos[1];
        assert!(
            (y_first - y_before).abs() < 1e-2,
            "{anchor:?}: first dismissing frame must stay pinned at slot 0: before={y_before}, first={y_first}"
        );

        // 推进 3 帧退场弹簧：BottomEnd 单调向下滑出，TopEnd 单调向上滑出。
        for _ in 0..3 {
            let _ = rt
                .state_mut()
                .stack
                .tick(16.0, unbound_anim::MotionPolicy::normal());
        }
        rt.invalidate();
        let _ = rt.frame(1.0 / 60.0);
        let span_mid = rt
            .scene()
            .node_spans
            .get(&first_key)
            .copied()
            .expect("toast span mid-dismiss");
        let y_mid = rt.scene().primitives[span_mid.0 as usize].local_pos[1];
        if expect_downward {
            assert!(
                y_mid > y_before + 1.0,
                "{anchor:?}: dismissing toast must slide downward: before={y_before}, mid={y_mid}"
            );
        } else {
            assert!(
                y_mid < y_before - 1.0,
                "{anchor:?}: dismissing toast must slide upward: before={y_before}, mid={y_mid}"
            );
        }
    }
}
