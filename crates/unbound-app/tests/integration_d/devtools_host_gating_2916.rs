//! `#2916` 审查拦截模式、统一性能浮层收口与爆炸视图宿主门控验收测试。
//!
//! 覆盖工单 `#2916` 全部验收标准：
//! 1. `BareSurface` 下 DevTools 默认关闭；显式开启时禁用单键 `F12`、支持 `Ctrl+Shift+I`/`Ctrl+Shift+C`；`DesktopApp` 保留原有热键；
//! 2. 审查拦截模式默认关闭（普通模式零右键注入、零 `Shift+RightClick` 劫持），开启后视口内全部鼠标事件与调试右键零穿透，`Esc`/关闭开关/关闭 DevTools 立即退出并恢复 100% 透传；
//! 3. 统一性能浮层淘汰旧 `managed_hotkey` 旁路并收口至 `CommandRegistry`（`Ctrl+Shift+O`），`BareSurface` 默认隐藏且启用 `click_through`（零焦点/`F6` 抢占），`PerformanceCollector::snapshot()` 保持稳定只读契约；
//! 4. `Exploded View` 受 `host_capabilities.devtools` 总开关门控，在 `BareSurface` 激活期间鼠标交互完全隔离不穿透，按 `Esc` 退出恢复。

use unbound_abi::{NodeFlags, RawNodeDesc};
use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome,
    HostCapabilities, Modifiers, ViewBuilder, is_perf_monitor_focus_id,
};
use unbound_devtools::{DevToolsContextAction, DevToolsContextTarget, DevToolsPolicy};
use unbound_input::PointerButton;
use unbound_math::Vec2;

const ROOT_KEY: u64 = 29_160_001;
const ACTION_BTN_KEY: u64 = 29_160_002;

#[derive(Default)]
struct HostProbeState {
    left_clicks: u32,
    right_downs: u32,
    middle_downs: u32,
    pointer_moves: u32,
    wheel_events: u32,
    f12_keys: u32,
    perf_hotkey_passthrough: u32,
}

struct HostProbeApp;

impl Application for HostProbeApp {
    type State = HostProbeState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        HostProbeState::default()
    }

    fn view(&mut self, _state: &Self::State, v: &mut ViewBuilder<'_>) {
        v.container(
            ROOT_KEY,
            RawNodeDesc::container().size(1280.0, 720.0),
            |v| {
                let mut btn = RawNodeDesc::container().size(220.0, 80.0);
                btn.flags |= (NodeFlags::INTERACTIVE | NodeFlags::FOCUSABLE).bits();
                v.container(ACTION_BTN_KEY, btn, |_| {});
            },
        );
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::Click { node, .. } if node == ACTION_BTN_KEY => {
                state.left_clicks += 1;
                EventOutcome::stopping(DirtyFlags::PAINT)
            }
            AppEvent::PointerDown { button, .. } => {
                match button {
                    PointerButton::Right => state.right_downs += 1,
                    PointerButton::Middle => state.middle_downs += 1,
                    _ => {}
                }
                EventOutcome::stopping(DirtyFlags::PAINT)
            }
            AppEvent::PointerMove { .. } => {
                state.pointer_moves += 1;
                EventOutcome::default()
            }
            AppEvent::Wheel { .. } => {
                state.wheel_events += 1;
                EventOutcome::stopping(DirtyFlags::PAINT)
            }
            AppEvent::Key {
                key: AppKey::F(12),
                pressed: true,
                ..
            } => {
                state.f12_keys += 1;
                EventOutcome::stopping(DirtyFlags::PAINT)
            }
            AppEvent::Key {
                key: AppKey::Character('o' | 'O'),
                pressed: true,
                modifiers,
            } if modifiers.ctrl && modifiers.shift => {
                state.perf_hotkey_passthrough += 1;
                EventOutcome::stopping(DirtyFlags::PAINT)
            }
            _ => EventOutcome::default(),
        }
    }
}

fn new_runtime(caps: HostCapabilities) -> AppRuntime<HostProbeApp> {
    let mut rt = AppRuntime::with_host_capabilities(HostProbeApp, Vec2::new(1280.0, 720.0), caps);
    rt.frame(1.0 / 60.0);
    rt
}

fn ctrl_shift() -> Modifiers {
    Modifiers {
        ctrl: true,
        shift: true,
        alt: false,
        meta: false,
    }
}

fn bare_mods() -> Modifiers {
    Modifiers::default()
}

#[test]
fn bare_surface_default_disables_devtools_hotkeys_and_exploded_view() {
    let mut rt = new_runtime(HostCapabilities::bare_surface());
    assert_eq!(rt.devtools_policy(), DevToolsPolicy::Disabled);
    assert!(!rt.inspector().enabled());
    assert!(!rt.is_inspect_intercept_active());
    assert!(!rt.is_exploded_view_active());

    // F12 / Ctrl+Shift+I / Ctrl+Shift+C 全部透传且不开启 DevTools。
    let (_, consumed_f12) = rt.key_with_repeat_consumed(AppKey::F(12), true, bare_mods(), false);
    assert!(!rt.inspector().enabled());
    assert_eq!(rt.state().f12_keys, 1);
    assert!(consumed_f12, "app consumed passed-through F12");

    let _ = rt.key_with_repeat_consumed(AppKey::Character('i'), true, ctrl_shift(), false);
    assert!(!rt.inspector().enabled());

    let _ = rt.key_with_repeat_consumed(AppKey::Character('c'), true, ctrl_shift(), false);
    assert!(!rt.inspector().enabled());
    assert!(!rt.is_inspect_intercept_active());

    // 显式 API 调用亦受 host_capabilities.devtools 硬门控。
    rt.set_devtools_policy(DevToolsPolicy::Enabled);
    assert_eq!(rt.devtools_policy(), DevToolsPolicy::Disabled);
    assert!(!rt.toggle_devtools());
    assert!(!rt.toggle_devtools_pick());
    assert!(!rt.toggle_inspect_intercept_mode());
    assert!(rt.inspect_at(Vec2::new(60.0, 40.0)).is_none());
    assert!(!rt.toggle_exploded_view());
    assert!(!rt.is_exploded_view_active());
}

#[test]
fn bare_surface_explicit_devtools_disables_f12_and_supports_ctrl_shift_i_c() {
    let mut rt = new_runtime(HostCapabilities::bare_surface().with_devtools(true));
    assert_eq!(rt.devtools_policy(), DevToolsPolicy::HotkeyOnly);
    assert!(!rt.devtools_policy().injects_context_menu_item());
    assert!(!rt.devtools_policy().allows_shift_right_click());

    // BareSurface 下单键 F12 禁用并透传给宿主应用。
    let _ = rt.key_with_repeat_consumed(AppKey::F(12), true, bare_mods(), false);
    assert!(
        !rt.inspector().enabled(),
        "F12 must not open DevTools in BareSurface"
    );
    assert_eq!(rt.state().f12_keys, 1);

    // Ctrl+Shift+I 开关 DevTools 面板。
    let (_, consumed_i) =
        rt.key_with_repeat_consumed(AppKey::Character('i'), true, ctrl_shift(), false);
    assert!(consumed_i);
    assert!(rt.inspector().enabled());
    assert!(!rt.is_inspect_intercept_active());

    // 普通模式下 Shift+RightClick 不劫持宿主右键。
    rt.set_modifiers(Modifiers {
        shift: true,
        ..Modifiers::default()
    });
    let btn_pos = Vec2::new(60.0, 40.0);
    rt.pointer_down(btn_pos, PointerButton::Right);
    rt.pointer_up(btn_pos, PointerButton::Right);
    rt.set_modifiers(bare_mods());
    assert_eq!(rt.state().right_downs, 1);
    assert!(!rt.inspector().devtools().context_menu.open);

    // Ctrl+Shift+C 切换审查拦截模式。
    let (_, consumed_c) =
        rt.key_with_repeat_consumed(AppKey::Character('c'), true, ctrl_shift(), false);
    assert!(consumed_c);
    assert!(rt.is_inspect_intercept_active());

    // DesktopApp 保留原有热键（F12、Ctrl+Shift+I、Ctrl+Shift+C）。
    let mut desktop = new_runtime(HostCapabilities::desktop_app());
    assert_eq!(desktop.devtools_policy(), DevToolsPolicy::Enabled);
    let (_, d_f12) = desktop.key_with_repeat_consumed(AppKey::F(12), true, bare_mods(), false);
    assert!(d_f12);
    assert!(desktop.inspector().enabled());
    assert_eq!(desktop.state().f12_keys, 0);

    let (_, d_i) =
        desktop.key_with_repeat_consumed(AppKey::Character('i'), true, ctrl_shift(), false);
    assert!(d_i);
    assert!(!desktop.inspector().enabled());

    let (_, d_c) =
        desktop.key_with_repeat_consumed(AppKey::Character('c'), true, ctrl_shift(), false);
    assert!(d_c);
    assert!(desktop.inspector().enabled());
    assert!(desktop.inspector().devtools().pick_mode.is_active());
}

#[test]
fn inspect_intercept_mode_absorbs_all_viewport_pointer_events_and_restores_passthrough() {
    let mut rt = new_runtime(HostCapabilities::bare_surface().with_devtools(true));
    let btn_pos = Vec2::new(60.0, 40.0);

    // 1. 默认非拦截模式：左键、滚轮与右键正常透传给宿主。
    rt.pointer_move(btn_pos);
    rt.pointer_down(btn_pos, PointerButton::Left);
    rt.pointer_up(btn_pos, PointerButton::Left);
    let _ = rt.wheel(btn_pos, Vec2::new(0.0, -40.0));
    assert_eq!(rt.state().left_clicks, 1);
    assert_eq!(rt.state().wheel_events, 1);

    // 2. 开启审查拦截模式（Ctrl+Shift+C）。
    let (_, consumed_c) =
        rt.key_with_repeat_consumed(AppKey::Character('c'), true, ctrl_shift(), false);
    assert!(consumed_c);
    assert!(rt.is_inspect_intercept_active());
    rt.frame(1.0 / 60.0);

    let clicks_before = rt.state().left_clicks;
    let rights_before = rt.state().right_downs;
    let middles_before = rt.state().middle_downs;
    let moves_before = rt.state().pointer_moves;
    let wheels_before = rt.state().wheel_events;

    // 视口内全部鼠标事件（move/left/middle/wheel）严格由 DevTools 吸收，零穿透至宿主。
    rt.pointer_move(btn_pos);
    rt.pointer_down(btn_pos, PointerButton::Left);
    rt.pointer_up(btn_pos, PointerButton::Left);
    rt.pointer_down(btn_pos, PointerButton::Middle);
    rt.pointer_up(btn_pos, PointerButton::Middle);
    let _ = rt.wheel(btn_pos, Vec2::new(0.0, -40.0));

    assert_eq!(rt.state().pointer_moves, moves_before);
    assert_eq!(rt.state().left_clicks, clicks_before);
    assert_eq!(rt.state().middle_downs, middles_before);
    assert_eq!(rt.state().wheel_events, wheels_before);
    assert!(
        rt.is_inspect_intercept_active(),
        "left-click pick in inspect intercept mode must keep intercept lock active"
    );

    // 视口内右键：零穿透至宿主，弹出 DevTools 独立调试右键菜单。
    rt.pointer_down(btn_pos, PointerButton::Right);
    rt.pointer_up(btn_pos, PointerButton::Right);
    assert_eq!(rt.state().right_downs, rights_before);
    assert!(rt.inspector().devtools().context_menu.open);
    assert!(matches!(
        rt.inspector().devtools().context_menu.target,
        Some(DevToolsContextTarget::Viewport { .. })
    ));
    let actions: Vec<DevToolsContextAction> = rt
        .inspector()
        .devtools()
        .context_menu
        .items
        .iter()
        .map(|i| i.action)
        .collect();
    assert!(actions.contains(&DevToolsContextAction::InspectElement));
    assert!(actions.contains(&DevToolsContextAction::CopyNodeScreenshot));
    assert!(actions.contains(&DevToolsContextAction::LocateInFrame));
    assert!(actions.contains(&DevToolsContextAction::ToggleExplodedView));

    // 3. 按 Esc 立即退出审查拦截模式并关闭调试右键菜单，恢复 100% 透传。
    let (_, esc_consumed) = rt.key_with_repeat_consumed(AppKey::Escape, true, bare_mods(), false);
    assert!(esc_consumed);
    assert!(!rt.is_inspect_intercept_active());
    assert!(!rt.inspector().devtools().context_menu.open);
    rt.frame(1.0 / 60.0);

    rt.pointer_move(btn_pos);
    rt.pointer_down(btn_pos, PointerButton::Left);
    rt.pointer_up(btn_pos, PointerButton::Left);
    let _ = rt.wheel(btn_pos, Vec2::new(0.0, -40.0));
    assert_eq!(rt.state().left_clicks, clicks_before + 1);
    assert_eq!(rt.state().wheel_events, wheels_before + 1);

    // 4. 再次开启后通过关闭 DevTools 面板同步退出拦截锁并恢复透传。
    assert!(rt.toggle_inspect_intercept_mode());
    assert!(rt.is_inspect_intercept_active());
    assert!(!rt.toggle_devtools());
    assert!(!rt.inspector().enabled());
    assert!(!rt.is_inspect_intercept_active());
    rt.frame(1.0 / 60.0);

    rt.pointer_down(btn_pos, PointerButton::Left);
    rt.pointer_up(btn_pos, PointerButton::Left);
    assert_eq!(rt.state().left_clicks, clicks_before + 2);
}

#[test]
fn perf_overlay_command_registry_gating_click_through_and_snapshot_contract() {
    // 1. BareSurface 默认 perf_overlay=false：Ctrl+Shift+O 透传，浮层不可显，snapshot() 仍可读。
    let mut bare_off = new_runtime(HostCapabilities::bare_surface());
    assert!(!bare_off.performance().managed_overlay);
    assert!(bare_off.performance().click_through);
    assert!(!bare_off.performance().is_overlay_visible());

    let _ = bare_off.key_with_repeat_consumed(AppKey::Character('o'), true, ctrl_shift(), false);
    assert!(!bare_off.performance().is_overlay_visible());
    assert_eq!(bare_off.state().perf_hotkey_passthrough, 1);
    let snap = bare_off.performance().snapshot();
    assert!(snap.fps >= 0.0);

    // 2. BareSurface 显式开启 perf_overlay=true：默认隐藏、默认鼠标穿透、Ctrl+Shift+O 切换、零焦点抢占。
    let mut bare_on = new_runtime(HostCapabilities::bare_surface().with_perf_overlay(true));
    assert!(bare_on.performance().managed_overlay);
    assert!(bare_on.performance().click_through);
    assert!(!bare_on.performance().is_overlay_visible());

    let (_, consumed_o) =
        bare_on.key_with_repeat_consumed(AppKey::Character('o'), true, ctrl_shift(), false);
    assert!(consumed_o);
    assert!(bare_on.performance().is_overlay_visible());
    bare_on.frame(1.0 / 60.0);

    // click_through == true 时，F6 不抢占焦点进入性能浮层。
    let _ = bare_on.key_with_repeat_consumed(AppKey::F(6), true, bare_mods(), false);
    assert!(
        !bare_on
            .focus()
            .focused()
            .is_some_and(is_perf_monitor_focus_id),
        "click-through perf overlay must never steal F6 landmark focus"
    );

    // 再次按 Ctrl+Shift+O 隐藏浮层。
    let (_, consumed_o2) =
        bare_on.key_with_repeat_consumed(AppKey::Character('o'), true, ctrl_shift(), false);
    assert!(consumed_o2);
    assert!(!bare_on.performance().is_overlay_visible());

    // 3. DesktopApp 下 Ctrl+Shift+O 切换浮层，旧 F9 旁路已彻底淘汰。
    let mut desktop = new_runtime(HostCapabilities::desktop_app());
    assert!(desktop.performance().managed_overlay);
    assert!(!desktop.performance().click_through);
    let _ = desktop.key_with_repeat_consumed(AppKey::F(9), true, bare_mods(), false);
    assert!(
        !desktop.performance().is_overlay_visible(),
        "legacy F9 bypass must no longer toggle performance overlay"
    );
    let (_, d_o) =
        desktop.key_with_repeat_consumed(AppKey::Character('o'), true, ctrl_shift(), false);
    assert!(d_o);
    assert!(desktop.performance().is_overlay_visible());
}

#[test]
fn exploded_view_host_gating_bare_surface_isolation_and_escape_exit() {
    let mut rt = new_runtime(HostCapabilities::bare_surface().with_devtools(true));
    let btn_pos = Vec2::new(60.0, 40.0);

    // 开启爆炸视图。
    assert!(rt.toggle_exploded_view());
    assert!(rt.is_exploded_view_active());
    rt.frame(1.0 / 60.0);

    let clicks_before = rt.state().left_clicks;
    let wheels_before = rt.state().wheel_events;

    // BareSurface 爆炸视图激活期间，鼠标点击与滚轮完全隔离不穿透宿主。
    rt.pointer_move(btn_pos);
    rt.pointer_down(btn_pos, PointerButton::Left);
    rt.pointer_up(btn_pos, PointerButton::Left);
    let _ = rt.wheel(btn_pos, Vec2::new(0.0, -40.0));
    assert_eq!(rt.state().left_clicks, clicks_before);
    assert_eq!(rt.state().wheel_events, wheels_before);

    // 按 Esc 立即触发退出爆炸视图，推进退场过渡帧后完全恢复宿主交互。
    let (_, esc_consumed) = rt.key_with_repeat_consumed(AppKey::Escape, true, bare_mods(), false);
    assert!(esc_consumed);
    for _ in 0..10 {
        let _ = rt.tick(0.1);
    }
    rt.frame(1.0 / 60.0);
    assert!(!rt.is_exploded_view_active());

    rt.pointer_down(btn_pos, PointerButton::Left);
    rt.pointer_up(btn_pos, PointerButton::Left);
    assert_eq!(rt.state().left_clicks, clicks_before + 1);
}
