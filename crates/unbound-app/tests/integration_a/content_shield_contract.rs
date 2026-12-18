//! 通用窗口内容护盾状态机、多缓冲清零与全窗口统一 `CloakBeforeReveal` 门控契约测试（#2194）。

use std::time::{Duration, Instant};

use unbound_app::{
    AppContext, AppEvent, Application, DeferredHideState, DeferredHideTarget, DeferredRevealState,
    DirtyFlags, EventOutcome, MultiWindowCoordinator, ShieldRevealFallbackOutcome,
    SwapchainFlushMode, ViewBuilder, WindowContentShieldPolicy, WindowContentShieldState,
};
use unbound_platform::{WindowConfig, WindowId, WindowRole};

#[derive(Default)]
struct ShieldTestApp;

impl Application for ShieldTestApp {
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

fn shield_policy_all_enabled() -> WindowContentShieldPolicy {
    WindowContentShieldPolicy {
        cloak_on_minimize: true,
        cloak_on_session_lock: true,
        cloak_on_power_suspend: true,
        intercept_nc_minimize_button: true,
        enable_iconic_placeholder_on_trigger: true,
    }
}

fn make_window_config(title: &str, width: u32, height: u32, visible: bool) -> WindowConfig {
    WindowConfig {
        title: title.into(),
        width,
        height,
        visible,
        ..WindowConfig::default()
    }
}

fn make_coordinator() -> (MultiWindowCoordinator<ShieldTestApp>, WindowId) {
    let primary = make_window_config("Primary", 960, 640, true);
    let mut coord =
        MultiWindowCoordinator::new(primary.clone(), |_id: WindowId, _cfg: &WindowConfig| {
            ShieldTestApp
        });
    let main_id = WindowId(1);
    coord.register_headless_window(main_id, primary);
    (coord, main_id)
}

#[test]
fn ordinary_window_has_zero_cloak_and_zero_extra_delay() {
    let state = WindowContentShieldState::new();
    assert!(!state.is_enabled());
    assert!(!state.is_active());
    assert!(!state.requires_cloak_before_reveal());
    assert!(!state.requires_high_priority_redraw());
    assert_eq!(state.pending_flush_mode(), SwapchainFlushMode::None);

    // 未启用护盾的普通窗口：DeferredRevealState 走常规路径，允许普通 fallback_reveal。
    let mut reveal = DeferredRevealState::new();
    assert!(reveal.request_show(false, true));
    assert!(!reveal.is_cloak_before_reveal());
    assert!(!reveal.is_shield_protected());
    let action = reveal
        .fallback_reveal()
        .expect("ordinary unshielded window must allow regular fallback_reveal");
    assert!(action.activate_foreground);

    // 多窗协调器：未启用护盾的副窗与 Ghost 窗保持零 Cloak 零延迟直通路径。
    let (mut coord, _main_id) = make_coordinator();
    let secondary_cfg = make_window_config("Secondary", 640, 480, false);
    let sec_id = WindowId(2);
    coord.register_headless_window(sec_id, secondary_cfg);

    let mut ghost_cfg = make_window_config("Ghost", 320, 120, false);
    ghost_cfg.role = WindowRole::Ghost;
    ghost_cfg.floating_policy.no_activate = true;
    let ghost_id = WindowId(3);
    coord.register_headless_window(ghost_id, ghost_cfg);

    let _ = coord.take_pending_floating_syncs();
    let _ = coord.take_pending_shield_syncs();

    assert!(coord.set_target_window_visible(sec_id, true));
    assert!(coord.set_target_window_visible(ghost_id, true));

    let shield_syncs = coord.take_pending_shield_syncs();
    assert!(
        shield_syncs.is_empty(),
        "ordinary unshielded window must not emit any cloak or shield sync"
    );

    let float_syncs = coord.take_pending_floating_syncs();
    let sec_sync = float_syncs
        .iter()
        .find(|(id, _)| *id == sec_id)
        .map(|(_, s)| s)
        .expect("ordinary secondary window must keep direct FloatingLiveSync");
    assert_eq!(sec_sync.visible, Some(true));
    let ghost_sync = float_syncs
        .iter()
        .find(|(id, _)| *id == ghost_id)
        .map(|(_, s)| s)
        .expect("ordinary ghost window must keep direct FloatingLiveSync");
    assert_eq!(ghost_sync.visible, Some(true));
}

#[test]
fn deferred_reveal_forbids_dirty_fallback_when_shield_protected() {
    let mut reveal = DeferredRevealState::new();
    assert!(reveal.request_cloaked_reveal(true, true));
    assert!(reveal.is_pending());
    assert!(reveal.is_cloak_before_reveal());
    assert!(reveal.is_shield_protected());

    // 护盾保护态严禁普通 fallback_reveal 放行未重绘脏帧。
    assert!(reveal.fallback_reveal().is_none());
    assert!(reveal.is_pending());

    // 仅允许在提交纯主题色 ClearColor 清屏帧之后完成解除 Cloak。
    let action = reveal
        .finish_after_clear_color_fallback()
        .expect("reveal action must complete after ClearColor fallback present");
    assert!(action.activate_foreground);
    assert!(!reveal.is_pending());
    assert!(!reveal.is_cloak_before_reveal());
    assert!(!reveal.is_shield_protected());
}

#[test]
fn shield_state_machine_non_minimized_flush_recreate_and_fallback_contract() {
    let mut shield = WindowContentShieldState::new();
    shield.set_policy(shield_policy_all_enabled());
    assert!(shield.set_active(true));

    // 路径 A：非最小化恢复且未重建交换链时，三缓冲（image_count = 3）须连续完成 3 帧干净 present。
    let t0 = Instant::now();
    shield.arm_cloak_before_reveal(t0, 3, true);
    assert!(shield.is_cloaked());
    assert!(shield.needs_clean_present_before_uncloak());
    assert!(shield.needs_swapchain_recreate());
    assert!(shield.requires_high_priority_redraw());
    assert_eq!(
        shield.pending_flush_mode(),
        SwapchainFlushMode::RecreateOrFlushAllBuffers {
            required_clean_presents: 3,
            completed_clean_presents: 0,
        }
    );

    assert!(!shield.on_clean_frame_presented(false));
    assert_eq!(
        shield.pending_flush_mode(),
        SwapchainFlushMode::RecreateOrFlushAllBuffers {
            required_clean_presents: 3,
            completed_clean_presents: 1,
        }
    );
    assert!(!shield.on_clean_frame_presented(false));
    assert_eq!(
        shield.pending_flush_mode(),
        SwapchainFlushMode::RecreateOrFlushAllBuffers {
            required_clean_presents: 3,
            completed_clean_presents: 2,
        }
    );
    assert!(shield.on_clean_frame_presented(false));
    assert!(!shield.is_cloaked());
    assert!(!shield.needs_clean_present_before_uncloak());
    assert_eq!(shield.pending_flush_mode(), SwapchainFlushMode::None);

    // 路径 B：非最小化恢复时若当帧已重建交换链，1 帧干净 present 即可解除 Cloak。
    shield.arm_cloak_before_reveal(t0, 3, true);
    assert!(shield.on_clean_frame_presented(true));
    assert!(!shield.is_cloaked());
    assert!(!shield.needs_clean_present_before_uncloak());

    // 路径 C：极端失败或超时兜底路径。
    shield.arm_cloak_before_reveal_with_timeout(t0, Duration::from_millis(120), 2, false);
    assert_eq!(
        shield.evaluate_fallback(t0 + Duration::from_millis(30), false),
        ShieldRevealFallbackOutcome::WaitForCleanPresent
    );
    assert_eq!(
        shield.evaluate_fallback(t0 + Duration::from_millis(120), false),
        ShieldRevealFallbackOutcome::SubmitClearColorThenUncloak
    );
    assert_eq!(
        shield.evaluate_fallback(t0 + Duration::from_millis(5), true),
        ShieldRevealFallbackOutcome::SubmitClearColorThenUncloak
    );
    shield.on_clear_color_fallback_presented();
    assert!(!shield.is_cloaked());
    assert!(!shield.needs_clean_present_before_uncloak());
}

#[test]
fn minimize_after_clean_present_normal_cancel_race_and_timeout() {
    let t0 = Instant::now();
    let mut hide = DeferredHideState::new();

    // 正常路径：挂起净帧最小化 -> 干净帧 present 完成 -> 返回 Minimize 目标。
    assert!(hide.request_minimize(true, t0));
    assert!(hide.is_pending());
    assert!(hide.is_pending_minimize());
    assert!(!hide.is_pending_hide());
    assert_eq!(hide.target(), Some(DeferredHideTarget::Minimize));
    assert_eq!(
        hide.on_frame_presented_target(),
        Some(DeferredHideTarget::Minimize)
    );
    assert!(!hide.is_pending());
    assert_eq!(hide.target(), None);

    // 复显取消竞态：挂起净帧最小化期间被显窗/激活打断 -> 取消成功且不执行最小化。
    assert!(hide.request_minimize(true, t0));
    assert!(hide.cancel());
    assert!(!hide.is_pending());
    assert_eq!(hide.on_frame_presented_target(), None);

    // 超时兜底：未能在超时窗口内提交干净帧 -> poll_timeout_target 触发兜底最小化。
    assert!(hide.request_minimize_with_timeout(true, t0, Duration::from_millis(80)));
    assert_eq!(
        hide.poll_timeout_target(t0 + Duration::from_millis(40)),
        None
    );
    assert_eq!(
        hide.poll_timeout_target(t0 + Duration::from_millis(80)),
        Some(DeferredHideTarget::Minimize)
    );
    assert!(!hide.is_pending());
}

#[test]
fn multi_window_unifies_cloak_before_reveal_for_main_secondary_and_ghost() {
    let (mut coord, main_id) = make_coordinator();

    let sec_cfg = make_window_config("Secondary", 720, 480, true);
    let sec_id = WindowId(2);
    coord.register_headless_window(sec_id, sec_cfg);

    let mut ghost_cfg = make_window_config("Ghost", 320, 120, true);
    ghost_cfg.role = WindowRole::Ghost;
    ghost_cfg.floating_policy.no_activate = true;
    let ghost_id = WindowId(3);
    coord.register_headless_window(ghost_id, ghost_cfg);

    // 通过主窗跨窗命令定向下发护盾策略、激活态与同步 Cloak 瞬隐。
    let policy = shield_policy_all_enabled();
    {
        let main_ctx = coord
            .registry_mut()
            .get_mut(main_id)
            .expect("primary window must exist in registry");
        main_ctx
            .runtime
            .context_mut()
            .set_content_shield_policy(policy);
        main_ctx
            .runtime
            .context_mut()
            .set_content_shield_active(true, None);
        main_ctx
            .runtime
            .context_mut()
            .set_target_content_shield_policy(sec_id, policy);
        main_ctx
            .runtime
            .context_mut()
            .set_target_content_shield_active(sec_id, true, None);
        main_ctx
            .runtime
            .context_mut()
            .set_target_content_shield_active(ghost_id, true, None);
        main_ctx
            .runtime
            .context_mut()
            .hide_target_window_after_immediate_cloak(sec_id);
        main_ctx
            .runtime
            .context_mut()
            .hide_target_window_after_immediate_cloak(ghost_id);
    }
    let to_close = coord.route_window_commands(main_id);
    assert!(to_close.is_empty());

    // 校验副窗与幽灵窗均已进入同步 Cloak 瞬隐态。
    for target in [sec_id, ghost_id] {
        let ctx = coord
            .registry()
            .get(target)
            .expect("target window must exist in registry");
        assert!(!ctx.residency().is_visible());
        assert!(ctx.content_shield().is_cloaked());
        assert!(ctx.content_shield().needs_clean_present_before_uncloak());
    }
    let shield_syncs = coord.take_pending_shield_syncs();
    for target in [sec_id, ghost_id] {
        let entry = shield_syncs
            .iter()
            .find(|(id, _)| *id == target)
            .map(|(_, s)| s)
            .expect("target window must emit PendingShieldLiveSync");
        assert!(entry.immediate_cloak_hide);
    }
    let _ = coord.take_pending_floating_syncs();

    // 复显副窗与幽灵窗：必须废除直接显窗捷径，统一走 CloakBeforeReveal。
    assert!(coord.set_target_window_visible(sec_id, true));
    assert!(coord.set_target_window_visible(ghost_id, true));

    let float_syncs = coord.take_pending_floating_syncs();
    for target in [sec_id, ghost_id] {
        let sync = float_syncs
            .iter()
            .find(|(id, _)| *id == target)
            .map(|(_, s)| s)
            .expect("shielded reveal must enqueue a redraw request");
        assert_eq!(
            sync.visible, None,
            "shielded secondary/ghost window must not bypass CloakBeforeReveal via FloatingLiveSync::visible=Some(true)"
        );
        assert!(sync.request_redraw);
    }

    let reveal_syncs = coord.take_pending_shield_syncs();
    for target in [sec_id, ghost_id] {
        let sync = reveal_syncs
            .iter()
            .find(|(id, _)| *id == target)
            .map(|(_, s)| s)
            .expect("shielded reveal must enqueue arm_cloaked_reveal");
        assert_eq!(sync.arm_cloaked_reveal, Some(false));
    }

    // 跨窗激活隐藏护盾副窗：同样必须经由 CloakBeforeReveal，不得提前直接推入 pending_window_activations。
    assert!(coord.hide_target_window_after_immediate_cloak(sec_id));
    let _ = coord.take_pending_shield_syncs();
    let _ = coord.take_pending_window_activations();

    assert!(coord.activate_target_window(sec_id));
    assert!(
        coord.take_pending_window_activations().is_empty(),
        "shielded hidden secondary window must not activate foreground before clean present"
    );
    let act_syncs = coord.take_pending_shield_syncs();
    let sec_act = act_syncs
        .iter()
        .find(|(id, _)| *id == sec_id)
        .map(|(_, s)| s)
        .expect("shielded secondary window activation must enqueue arm_cloaked_reveal(true)");
    assert_eq!(sec_act.arm_cloaked_reveal, Some(true));

    // 主窗承接 MinimizeRequested 拦截请求。
    assert!(coord.handle_minimize_requested_headless(main_id));
}

#[test]
fn platform_app_drains_pending_shield_syncs_and_enforces_obscured_flush_and_shield_invariant() {
    use unbound_platform::PlatformApp;

    let (mut coord, _main_id) = make_coordinator();
    let sec_id = WindowId(2);
    coord.register_headless_window(sec_id, make_window_config("Secondary", 640, 480, true));

    // 1. [B1] 静止副窗同步 Cloak 瞬隐后，PlatformApp::take_pending_shield_syncs 必须能立即排空。
    assert!(coord.hide_target_window_after_immediate_cloak(sec_id));
    let drained = PlatformApp::take_pending_shield_syncs(&mut coord);
    let sec_hide = drained
        .iter()
        .find(|(id, _)| *id == sec_id)
        .map(|(_, s)| s)
        .expect("PlatformApp::take_pending_shield_syncs must yield immediate_cloak_hide");
    assert!(sec_hide.immediate_cloak_hide);
    assert!(
        PlatformApp::take_pending_shield_syncs(&mut coord).is_empty(),
        "second drain must be empty"
    );

    // 2. [M2] 即使 active == false，仅因瞬隐进入 Cloak 的副窗复显与激活仍须保持 shield_protected == true。
    assert!(
        !coord
            .registry()
            .get(sec_id)
            .expect("secondary window exists")
            .content_shield()
            .is_active()
    );
    assert!(coord.set_target_window_visible(sec_id, true));
    let sec_ctx = coord
        .registry()
        .get(sec_id)
        .expect("secondary window exists");
    assert!(sec_ctx.deferred_reveal().is_cloak_before_reveal());
    assert!(
        sec_ctx.deferred_reveal().is_shield_protected(),
        "set_target_window_visible must keep shield_protected=true in CloakBeforeReveal"
    );
    let reveal_syncs = PlatformApp::take_pending_shield_syncs(&mut coord);
    assert!(
        reveal_syncs
            .iter()
            .any(|(id, s)| *id == sec_id && s.arm_cloaked_reveal == Some(false)),
        "PlatformApp::take_pending_shield_syncs must yield arm_cloaked_reveal(false)"
    );

    assert!(coord.hide_target_window_after_immediate_cloak(sec_id));
    let _ = PlatformApp::take_pending_shield_syncs(&mut coord);
    assert!(coord.activate_target_window(sec_id));
    let sec_ctx = coord
        .registry()
        .get(sec_id)
        .expect("secondary window exists");
    assert!(
        sec_ctx.deferred_reveal().is_shield_protected(),
        "activate_target_window must keep shield_protected=true in CloakBeforeReveal"
    );
    let act_syncs = PlatformApp::take_pending_shield_syncs(&mut coord);
    assert!(
        act_syncs
            .iter()
            .any(|(id, s)| *id == sec_id && s.arm_cloaked_reveal == Some(true)),
        "PlatformApp::take_pending_shield_syncs must yield arm_cloaked_reveal(true)"
    );

    // 3. [B2 + m4] 隐藏/后台态跨窗激活护盾必须同步置位 Cloak、保守三缓冲冲刷与原生透传标记。
    assert!(coord.hide_target_window_after_immediate_cloak(sec_id));
    let _ = PlatformApp::take_pending_shield_syncs(&mut coord);
    assert!(coord.set_target_content_shield_active(sec_id, true, None));
    let sec_ctx = coord
        .registry()
        .get(sec_id)
        .expect("secondary window exists");
    assert!(sec_ctx.content_shield().is_cloaked());
    assert!(
        sec_ctx
            .content_shield()
            .needs_clean_present_before_uncloak()
    );
    assert_eq!(
        sec_ctx.content_shield().pending_flush_mode(),
        SwapchainFlushMode::RecreateOrFlushAllBuffers {
            required_clean_presents: 3,
            completed_clean_presents: 0,
        },
        "headless multi-window shield activation must conservatively arm 3-buffer flush"
    );
    let active_syncs = PlatformApp::take_pending_shield_syncs(&mut coord);
    let sec_active = active_syncs
        .iter()
        .find(|(id, _)| *id == sec_id)
        .map(|(_, s)| s)
        .expect("cross-window shield activation must queue PendingShieldLiveSync");
    assert_eq!(sec_active.active, Some(true));
    assert!(
        sec_active.cloak_and_mark_needs_clean_present,
        "hidden target shield activation must propagate cloak_and_mark_needs_clean_present"
    );
}

#[test]
fn multi_window_hidden_deactivation_arms_cloak_and_preserves_zero_intrusion() {
    use unbound_platform::PlatformApp;

    let (mut coord, _main_id) = make_coordinator();
    let sec_id = WindowId(2);
    let ordinary_id = WindowId(3);
    coord.register_headless_window(sec_id, make_window_config("Secondary", 640, 480, true));
    coord.register_headless_window(ordinary_id, make_window_config("Ordinary", 640, 480, false));

    // 1. 副窗先激活护盾，再切换至隐藏态后失活（不变量 2：隐藏路径补挂 Cloak + 单帧净帧门控，并透传原生同步）。
    assert!(coord.set_target_content_shield_active(sec_id, true, None));
    let _ = PlatformApp::take_pending_shield_syncs(&mut coord);
    assert!(coord.set_target_window_visible(sec_id, false));
    let _ = PlatformApp::take_pending_shield_syncs(&mut coord);

    assert!(coord.set_target_content_shield_active(sec_id, false, None));
    let sec_ctx = coord
        .registry()
        .get(sec_id)
        .expect("secondary window exists");
    assert!(!sec_ctx.content_shield().is_active());
    assert!(sec_ctx.content_shield().is_cloaked());
    assert!(
        sec_ctx
            .content_shield()
            .needs_clean_present_before_uncloak()
    );
    assert_eq!(
        sec_ctx.content_shield().pending_flush_mode(),
        SwapchainFlushMode::SingleCleanPresent
    );

    let syncs = PlatformApp::take_pending_shield_syncs(&mut coord);
    let sec_sync = syncs
        .iter()
        .find(|(id, _)| *id == sec_id)
        .map(|(_, s)| s)
        .expect("deactivating hidden shielded window must queue PendingShieldLiveSync");
    assert_eq!(sec_sync.active, Some(false));
    assert!(
        sec_sync.cloak_and_mark_needs_clean_present,
        "hidden deactivation must propagate cloak_and_mark_needs_clean_present"
    );

    // 2. 失活后的隐藏副窗恢复显示时仍须走 CloakBeforeReveal，直到干净帧呈像后解除 Cloak。
    assert!(coord.set_target_window_visible(sec_id, true));
    let sec_ctx = coord
        .registry()
        .get(sec_id)
        .expect("secondary window exists");
    assert!(sec_ctx.deferred_reveal().is_cloak_before_reveal());
    assert!(sec_ctx.deferred_reveal().is_shield_protected());

    // 3. 普通未启用护盾窗口在隐藏态收到失活指令，保持零 Cloak、零净帧门控与零透传。
    assert!(coord.set_target_content_shield_active(ordinary_id, false, None));
    let ord_ctx = coord
        .registry()
        .get(ordinary_id)
        .expect("ordinary window exists");
    assert!(!ord_ctx.content_shield().is_active());
    assert!(!ord_ctx.content_shield().is_cloaked());
    assert!(
        !ord_ctx
            .content_shield()
            .needs_clean_present_before_uncloak()
    );
    assert_eq!(
        ord_ctx.content_shield().pending_flush_mode(),
        SwapchainFlushMode::None
    );
    assert!(
        !ord_ctx.has_pending_pacer_immediate(),
        "ordinary window deactivation must not wake pacer_pending_immediate"
    );
    let ord_syncs = PlatformApp::take_pending_shield_syncs(&mut coord);
    let ord_sync = ord_syncs
        .iter()
        .find(|(id, _)| *id == ordinary_id)
        .map(|(_, s)| s)
        .expect("ordinary deactivation sync entry exists");
    assert_eq!(ord_sync.active, Some(false));
    assert!(!ord_sync.cloak_and_mark_needs_clean_present);
}
