// lang-allow: bilingual Chinese search index and i18n copy contract test
//! Spec #1945 / 工单 #1949（ADR-0136）黑盒契约测试：`unbound-settings` 帧率调度透明设置卡片。
//!
//! 仅通过 `unbound-settings` 公开 API 验证：
//! 1. 状态归约、非法边界钳制、JSON 序列化/历史缺省兼容、`Display` 模块级重置与 `apply_settings_to_context` 热同步；
//! 2. `SettingsActionDecoder` 对折叠卡、开关与全部 4 个下拉框选项的确定性事件派发；
//! 3. 中英文双语搜索索引命中（“帧率”“限帧”“垂直同步”“主动交互”“frame pacing”“vsync”等）与五语种词条非空；
//! 4. 无头视图渲染：默认态、自定义 144 Hz 遥测态（含探测刷新率/实际呈现模式/实测 FPS/交互加速状态）与 `StrictVSync` 透明硬件钳制提示。

use unbound_app::i18n::Locale;
use unbound_app::settings::select_option_key;
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
};
use unbound_gpu::{PresentMode, PresentSyncMode};
use unbound_math::Vec2;
use unbound_platform::{
    FramePacingConfig, FramePacingTelemetry, FrameRateCap, InteractiveFrameRateCap, MIN_FPS_LIMIT,
    RenderThrottleState,
};
use unbound_settings::{
    BASE_FRAME_RATE_CAP_PRESETS, BuiltinSettingsModule, DEFAULT_EXPANDED_SECTIONS,
    INTERACTIVE_FRAME_RATE_CAP_PRESETS, MAX_FRAME_PACING_FPS_CAP, MAX_IDLE_GRACE_MS,
    MAX_INTERACTIVE_TAIL_MS, MIN_UNFOCUSED_IDLE_FPS, NoopSettingsHooks, PRESENT_SYNC_MODE_PRESETS,
    SETTINGS_EXPANDER_FRAME_PACING_KEY, SETTINGS_SELECT_BASE_FRAME_CAP_KEY,
    SETTINGS_SELECT_INTERACTIVE_FRAME_CAP_KEY, SETTINGS_SELECT_PRESENT_SYNC_MODE_KEY,
    SETTINGS_SELECT_UNFOCUSED_IDLE_FPS_KEY, SETTINGS_SWITCH_LOW_LATENCY_INTERACTION_KEY,
    SettingsActionDecoder, SettingsEvent, SettingsModuleId, SettingsRegistry, SettingsSearchIndex,
    SettingsState, SettingsStrings, SettingsViewConfig, SettingsViewState,
    UNFOCUSED_IDLE_FPS_PRESETS, apply_event, apply_settings_to_context, render_settings_view,
};

struct FramePacingSettingsTestApp {
    locale: Locale,
    state: SettingsState,
    view_state: SettingsViewState,
    telemetry: Option<FramePacingTelemetry>,
}

impl Application for FramePacingSettingsTestApp {
    type State = (SettingsState, SettingsViewState, SettingsRegistry);

    fn init(&mut self, _: &mut AppContext) -> Self::State {
        (
            self.state.clone(),
            self.view_state.clone(),
            SettingsRegistry::with_default_modules(),
        )
    }

    fn reduce(&mut self, _: &mut Self::State, event: AppEvent, _: &mut AppContext) -> EventOutcome {
        let dirty = match event {
            AppEvent::Resize { .. } => DirtyFlags::LAYOUT.merge(DirtyFlags::PAINT),
            _ => DirtyFlags::NONE,
        };
        EventOutcome::new(dirty)
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let cfg = SettingsViewConfig::new(self.locale).with_frame_pacing_telemetry(self.telemetry);
        let mut vs = state.1.clone();
        let mut hooks = NoopSettingsHooks;
        render_settings_view(
            ui,
            0x1949_0001,
            &cfg,
            &state.0,
            &mut vs,
            &state.2,
            &mut hooks,
        );
    }
}

fn render_display_settings(
    locale: Locale,
    state: SettingsState,
    telemetry: Option<FramePacingTelemetry>,
    expanded: bool,
) -> AppRuntime<FramePacingSettingsTestApp> {
    let mut view_state = SettingsViewState::default();
    view_state.active_module = SettingsModuleId::Builtin(BuiltinSettingsModule::Display);
    if view_state.is_section_expanded("display.frame_pacing") != expanded {
        view_state.toggle_section("display.frame_pacing");
    }

    let mut rt = AppRuntime::new(
        FramePacingSettingsTestApp {
            locale,
            state,
            view_state,
            telemetry,
        },
        Vec2::new(1280.0, 1400.0),
    );
    let _ = rt.frame(1.0 / 60.0);
    for _ in 0..10 {
        let _ = rt.tick(0.05);
        let _ = rt.frame(0.05);
    }
    rt
}

fn collect_semantic_texts(rt: &AppRuntime<FramePacingSettingsTestApp>) -> Vec<String> {
    let mut texts = Vec::new();
    for (_, node) in rt.semantics().iter() {
        if !node.label.is_empty() {
            texts.push(node.label.clone());
        }
        if !node.description.is_empty() {
            texts.push(node.description.clone());
        }
        if !node.value.is_empty() {
            texts.push(node.value.clone());
        }
    }
    texts
}

#[test]
fn frame_pacing_state_reduction_sanitization_serde_reset_and_context_sync() {
    let mut state = SettingsState::default();
    state.network.proxy.timeout_secs = 42;
    assert!(DEFAULT_EXPANDED_SECTIONS.contains(&"display.frame_pacing"));
    assert_eq!(state.display.frame_pacing, FramePacingConfig::default());

    // 1. 合法配置归约并同步至 AppContext。
    let custom = FramePacingConfig {
        base_cap: FrameRateCap::Fixed(144),
        low_latency_interaction: true,
        interactive_cap: InteractiveFrameRateCap::FollowInputWithCap(360),
        interactive_tail_ms: 200,
        present_sync_mode: PresentSyncMode::StrictVSync,
        unfocused_idle_fps: Some(15),
        idle_grace_ms: 1_000,
        suspend_when_occluded: true,
        suspend_when_minimized: true,
    };
    apply_event(&mut state, &SettingsEvent::FramePacingChanged(custom));
    assert_eq!(state.display.frame_pacing, custom);

    let mut ctx = AppContext::new(Vec2::new(1280.0, 720.0));
    apply_settings_to_context(&state, &mut ctx, true, None);
    assert_eq!(ctx.frame_pacing_config(), custom);

    // 2. JSON 往返序列化与旧版本缺省字段无损回退。
    let json = serde_json::to_string(&state).expect("serialize SettingsState with frame_pacing");
    let roundtrip: SettingsState =
        serde_json::from_str(&json).expect("deserialize SettingsState with frame_pacing");
    assert_eq!(roundtrip.display.frame_pacing, custom);

    let legacy_display_json = r#"{"ui_scale": 1.25}"#;
    let legacy_display: unbound_settings::DisplaySettings =
        serde_json::from_str(legacy_display_json)
            .expect("legacy DisplaySettings without frame_pacing");
    assert_eq!(legacy_display.ui_scale, 1.25);
    assert_eq!(legacy_display.frame_pacing, FramePacingConfig::default());

    // 3. 极端非法值边界钳制。
    let invalid = FramePacingConfig {
        base_cap: FrameRateCap::Fixed(0),
        low_latency_interaction: false,
        interactive_cap: InteractiveFrameRateCap::FollowInputWithCap(9_999),
        interactive_tail_ms: 99_999,
        present_sync_mode: PresentSyncMode::LowLatencyTearing,
        unfocused_idle_fps: Some(0),
        idle_grace_ms: 999_999,
        suspend_when_occluded: false,
        suspend_when_minimized: false,
    };
    apply_event(&mut state, &SettingsEvent::FramePacingChanged(invalid));
    assert_eq!(
        state.display.frame_pacing.base_cap,
        FrameRateCap::Fixed(MIN_FPS_LIMIT)
    );
    assert_eq!(
        state.display.frame_pacing.interactive_cap,
        InteractiveFrameRateCap::FollowInputWithCap(MAX_FRAME_PACING_FPS_CAP)
    );
    assert_eq!(
        state.display.frame_pacing.interactive_tail_ms,
        MAX_INTERACTIVE_TAIL_MS
    );
    assert_eq!(
        state.display.frame_pacing.unfocused_idle_fps,
        Some(MIN_UNFOCUSED_IDLE_FPS)
    );
    assert_eq!(state.display.frame_pacing.idle_grace_ms, MAX_IDLE_GRACE_MS);

    // 4. Display 模块级重置仅恢复 display（含 frame_pacing），不波及 network。
    apply_event(
        &mut state,
        &SettingsEvent::ResetRequested(Some(BuiltinSettingsModule::Display)),
    );
    assert_eq!(state.display.frame_pacing, FramePacingConfig::default());
    assert_eq!(state.network.proxy.timeout_secs, 42);
}

#[test]
fn frame_pacing_action_decoder_dispatches_expander_switch_and_all_selects() {
    let mut state = SettingsState::default();
    let mut view_state = SettingsViewState::default();
    let registry = SettingsRegistry::with_default_modules();

    // 1. 折叠卡展开/收起切换。
    assert!(view_state.is_section_expanded("display.frame_pacing"));
    let ev = SettingsActionDecoder::decode_with_locale(
        SETTINGS_EXPANDER_FRAME_PACING_KEY,
        &state,
        &mut view_state,
        &registry,
        Locale::EnUs,
    );
    assert!(ev.is_none());
    assert!(!view_state.is_section_expanded("display.frame_pacing"));

    // 2. 主动交互低延迟开关。
    let ev = SettingsActionDecoder::decode_with_locale(
        SETTINGS_SWITCH_LOW_LATENCY_INTERACTION_KEY,
        &state,
        &mut view_state,
        &registry,
        Locale::EnUs,
    )
    .expect("switch action must emit FramePacingChanged");
    apply_event(&mut state, &ev);
    assert!(!state.display.frame_pacing.low_latency_interaction);

    // 3. 常规与动画帧率上限下拉选择（选中 Fixed(144)）。
    let idx_144 = BASE_FRAME_RATE_CAP_PRESETS
        .iter()
        .position(|&p| p == FrameRateCap::Fixed(144))
        .expect("144 FPS preset");
    let ev = SettingsActionDecoder::decode_with_locale(
        select_option_key(SETTINGS_SELECT_BASE_FRAME_CAP_KEY, idx_144),
        &state,
        &mut view_state,
        &registry,
        Locale::EnUs,
    )
    .expect("base cap select must emit FramePacingChanged");
    apply_event(&mut state, &ev);
    assert_eq!(
        state.display.frame_pacing.base_cap,
        FrameRateCap::Fixed(144)
    );

    // 4. 主动交互频率上限下拉选择（选中 Unlimited）。
    let idx_unlimited = INTERACTIVE_FRAME_RATE_CAP_PRESETS
        .iter()
        .position(|&p| p == InteractiveFrameRateCap::Unlimited)
        .expect("Unlimited interactive preset");
    let ev = SettingsActionDecoder::decode_with_locale(
        select_option_key(SETTINGS_SELECT_INTERACTIVE_FRAME_CAP_KEY, idx_unlimited),
        &state,
        &mut view_state,
        &registry,
        Locale::EnUs,
    )
    .expect("interactive cap select must emit FramePacingChanged");
    apply_event(&mut state, &ev);
    assert_eq!(
        state.display.frame_pacing.interactive_cap,
        InteractiveFrameRateCap::Unlimited
    );

    // 5. 呈现同步模式下拉选择（选中 StrictVSync）。
    let idx_strict = PRESENT_SYNC_MODE_PRESETS
        .iter()
        .position(|&p| p == PresentSyncMode::StrictVSync)
        .expect("StrictVSync preset");
    let ev = SettingsActionDecoder::decode_with_locale(
        select_option_key(SETTINGS_SELECT_PRESENT_SYNC_MODE_KEY, idx_strict),
        &state,
        &mut view_state,
        &registry,
        Locale::EnUs,
    )
    .expect("present sync select must emit FramePacingChanged");
    apply_event(&mut state, &ev);
    assert_eq!(
        state.display.frame_pacing.present_sync_mode,
        PresentSyncMode::StrictVSync
    );

    // 6. 后台失焦降帧下拉选择：遍历全部预设（含 5 FPS），验证均无损往返且不被 MIN_FPS_LIMIT 静默钳制。
    assert!(
        UNFOCUSED_IDLE_FPS_PRESETS.contains(&Some(5)),
        "5 FPS preset must remain selectable in UNFOCUSED_IDLE_FPS_PRESETS"
    );
    for (idx, &expected_idle_fps) in UNFOCUSED_IDLE_FPS_PRESETS.iter().enumerate() {
        let ev = SettingsActionDecoder::decode_with_locale(
            select_option_key(SETTINGS_SELECT_UNFOCUSED_IDLE_FPS_KEY, idx),
            &state,
            &mut view_state,
            &registry,
            Locale::EnUs,
        )
        .expect("unfocused idle select must emit FramePacingChanged");
        apply_event(&mut state, &ev);
        assert_eq!(
            state.display.frame_pacing.unfocused_idle_fps, expected_idle_fps,
            "unfocused idle preset at index {idx} ({expected_idle_fps:?}) must round-trip without clamping"
        );
    }
}

#[test]
fn frame_pacing_bilingual_search_and_five_locale_strings() {
    let registry = SettingsRegistry::with_default_modules();
    for (query, locale, expected_item) in [
        ("帧率调度", Locale::ZhCn, "display.frame_pacing"),
        ("frame pacing", Locale::EnUs, "display.frame_pacing"),
        (
            "常规与动画帧率",
            Locale::ZhCn,
            "display.frame_pacing.base_cap",
        ),
        (
            "主动交互低延迟",
            Locale::ZhCn,
            "display.frame_pacing.low_latency_interaction",
        ),
        (
            "interactive boost",
            Locale::EnUs,
            "display.frame_pacing.low_latency_interaction",
        ),
        (
            "严格 VSync",
            Locale::ZhCn,
            "display.frame_pacing.present_sync",
        ),
        (
            "present sync",
            Locale::EnUs,
            "display.frame_pacing.present_sync",
        ),
        (
            "后台失焦降帧",
            Locale::ZhCn,
            "display.frame_pacing.unfocused_idle",
        ),
        (
            "unfocused idle",
            Locale::EnUs,
            "display.frame_pacing.unfocused_idle",
        ),
    ] {
        let hits = SettingsSearchIndex::search(&registry, query, locale, 10);
        assert!(
            hits.iter().any(|h| {
                h.module_id == SettingsModuleId::Builtin(BuiltinSettingsModule::Display)
                    && h.item_id == expected_item
            }),
            "query {query:?} ({locale:?}) must hit Display/{expected_item}, got: {hits:?}"
        );
    }

    for locale in [
        Locale::EnUs,
        Locale::ZhCn,
        Locale::ZhTw,
        Locale::JaJp,
        Locale::KoKr,
    ] {
        let s = SettingsStrings::for_locale(locale);
        assert!(!s.frame_pacing_label.is_empty());
        assert!(!s.frame_pacing_telemetry_label.is_empty());
        assert!(!s.frame_pacing_base_cap_label.is_empty());
        assert!(!s.frame_pacing_low_latency_label.is_empty());
        assert!(!s.frame_pacing_interactive_cap_label.is_empty());
        assert!(!s.frame_pacing_present_sync_label.is_empty());
        assert!(!s.frame_pacing_strict_vsync_notice_prefix.is_empty());
        assert!(!s.frame_pacing_strict_vsync_notice_suffix.is_empty());
        assert!(!s.frame_pacing_unfocused_idle_label.is_empty());
    }
}

#[test]
fn frame_pacing_headless_view_renders_telemetry_and_strict_vsync_notice() {
    let telemetry = FramePacingTelemetry {
        display_refresh_hz: 144.0,
        effective_cap_hz: Some(240.0),
        throttle_state: RenderThrottleState::Active,
        present_sync_mode: PresentSyncMode::Auto,
        actual_present_mode: Some(PresentMode::FifoLatestReady),
        interactive_boost_active: true,
        measured_present_fps: 143.8,
    };

    // 1. 默认 Auto 模式下展示探测 144 Hz、实际呈现模式与交互加速态，且不出现 StrictVSync 钳制横幅。
    let state_auto = SettingsState::default();
    let rt_auto = render_display_settings(Locale::ZhCn, state_auto, Some(telemetry), true);
    let texts_auto = collect_semantic_texts(&rt_auto);
    let joined_auto = texts_auto.join("\n");
    assert!(
        joined_auto.contains("144 Hz"),
        "must render detected 144 Hz refresh rate, got:\n{joined_auto}"
    );
    assert!(
        joined_auto.contains("FifoLatestReady"),
        "must render actual present mode, got:\n{joined_auto}"
    );
    assert!(
        joined_auto.contains("143.8 FPS"),
        "must render measured present FPS, got:\n{joined_auto}"
    );
    assert!(
        joined_auto.contains("交互加速中"),
        "must render active interactive boost status, got:\n{joined_auto}"
    );
    assert!(
        !joined_auto.contains("硬件垂直同步会将有效帧率钳制"),
        "Auto mode must not render StrictVSync hardware clamp notice"
    );

    // 2. 切换至 StrictVSync 后透明呈现硬件钳制提示横幅（中英文均覆盖）。
    let mut state_strict = SettingsState::default();
    state_strict.display.frame_pacing.present_sync_mode = PresentSyncMode::StrictVSync;
    state_strict.display.frame_pacing.base_cap = FrameRateCap::Fixed(240);
    let telemetry_strict = FramePacingTelemetry {
        display_refresh_hz: 60.0,
        effective_cap_hz: Some(60.0),
        throttle_state: RenderThrottleState::Active,
        present_sync_mode: PresentSyncMode::StrictVSync,
        actual_present_mode: Some(PresentMode::Fifo),
        interactive_boost_active: false,
        measured_present_fps: 59.9,
    };
    let rt_strict_zh = render_display_settings(
        Locale::ZhCn,
        state_strict.clone(),
        Some(telemetry_strict),
        true,
    );
    let joined_strict_zh = collect_semantic_texts(&rt_strict_zh).join("\n");
    assert!(
        joined_strict_zh.contains("硬件垂直同步会将有效帧率钳制")
            && joined_strict_zh.contains("60 Hz"),
        "StrictVSync zh-CN must render transparent hardware clamp notice with 60 Hz, got:\n{joined_strict_zh}"
    );

    let rt_strict_en =
        render_display_settings(Locale::EnUs, state_strict, Some(telemetry_strict), true);
    let joined_strict_en = collect_semantic_texts(&rt_strict_en).join("\n");
    assert!(
        joined_strict_en.contains("Strict VSync is active") && joined_strict_en.contains("60 Hz"),
        "StrictVSync en-US must render transparent hardware clamp notice with 60 Hz, got:\n{joined_strict_en}"
    );
}
