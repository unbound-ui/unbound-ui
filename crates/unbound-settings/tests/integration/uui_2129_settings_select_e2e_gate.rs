//! 工单 #2129 端到端硬门禁：
//! 1. 遍历 `unbound-settings` 内置设置页全部 `Select` 控件的每个可用选项，
//!    模拟完整“点击触发器 → 点击选项 → `SettingsActionDecoder` / `select_action` + `apply_event`
//!    写回 → 下一帧 `rebuild`”，强断言选中值稳定、`select_controlled_rollback_count() == 0`
//!    且 `settings_deserialize_error_count() == 0`。
//! 2. 验证内置设置页条件禁用项（背景页高对比度/关闭透明/不支持平台禁用 Mica/Tabbed/Acrylic，
//!    显示页不支持 Immediate 禁用低延迟允许撕裂）点击不关窗/不改值/不派发事件、
//!    键盘导航跳过禁用项、A11y `SetValue` 拒绝禁用项，以及悬停禁用项触发 5-locale 托管 Tooltip 白名单放行。

use std::collections::BTreeSet;

use accesskit::Role;
use unbound_a11y::A11yAction;
use unbound_app::i18n::Locale;
use unbound_app::settings::select_option_key;
use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome, Modifiers,
    ViewBuilder,
};
use unbound_gpu::{PresentMode, PresentSyncMode};
use unbound_input::PointerButton;
use unbound_math::Vec2;
use unbound_platform::{FramePacingConfig, FramePacingTelemetry, RenderThrottleState};
use unbound_settings::{
    BackdropPreferenceKind, BuiltinSettingsModule, NoopSettingsHooks, PRESENT_SYNC_MODE_PRESETS,
    ProxyMode, SETTINGS_SELECT_BACKDROP_KEY, SETTINGS_SELECT_INTERACTIVE_FRAME_CAP_KEY,
    SETTINGS_SELECT_PRESENT_SYNC_MODE_KEY, SettingsActionDecoder, SettingsEvent, SettingsModuleId,
    SettingsRegistry, SettingsStore, SettingsViewConfig, SettingsViewState,
    StorageMigrationStrategy, apply_event, mirror_rule_section_key, render_settings_view,
    reset_settings_deserialize_error_count, settings_deserialize_error_count,
    store_backdrop_preference, store_frame_pacing_config, store_set_backdrop_preference,
    store_set_background_settings, store_set_corner_settings, store_set_frame_pacing_config,
    store_set_tab_sizing, store_set_theme_preference,
};
use unbound_theme::{
    BackgroundMode, BackgroundSettings, CornerPreset, CornerSettings, TabSizingSettings,
    TabWidthModePreference, ThemePreference,
};
use unbound_widgets::overlay::OverlayKind;

struct SettingsE2eState {
    store: SettingsStore,
    view_state: SettingsViewState,
    registry: SettingsRegistry,
    locale: Locale,
    system_transparency_enabled: bool,
    supports_window_backdrop: bool,
    telemetry: Option<FramePacingTelemetry>,
    supports_immediate_present: Option<bool>,
    applied_events: Vec<SettingsEvent>,
}

struct SettingsE2eApp {
    initial_state: Option<SettingsE2eState>,
}

impl SettingsE2eApp {
    fn new(state: SettingsE2eState) -> Self {
        Self {
            initial_state: Some(state),
        }
    }
}

impl Application for SettingsE2eApp {
    type State = SettingsE2eState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        self.initial_state
            .take()
            .expect("SettingsE2eApp initial state must be present")
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::Click { node, .. } => {
                // 严格复用真实宿主守卫：若可用选项点击被误标为 widget_consumed，此处将立刻暴露回弹。
                if ctx.is_widget_consumed() {
                    return EventOutcome::new(DirtyFlags::NONE);
                }
                if let Some(ev) = ctx.take_action::<SettingsEvent>(node) {
                    let needs_storage_confirm =
                        matches!(ev, SettingsEvent::StorageDataRootSwitchRequested { .. });
                    apply_event(&mut state.store, &mut state.view_state, &ev);
                    state.applied_events.push(ev);
                    if needs_storage_confirm {
                        // 存储数据根切换采用二步确认弹窗契约：模拟用户确认迁移策略并关闭弹窗。
                        let confirm = SettingsEvent::StorageMigrationConfirmed(
                            StorageMigrationStrategy::UseExisting,
                        );
                        apply_event(&mut state.store, &mut state.view_state, &confirm);
                        state.view_state.active_modal = None;
                        state.applied_events.push(confirm);
                    }
                    return EventOutcome::new(DirtyFlags::ALL);
                }
                if let Some(ev) = SettingsActionDecoder::decode_with_locale(
                    node,
                    &state.store,
                    &mut state.view_state,
                    &state.registry,
                    state.locale,
                ) {
                    apply_event(&mut state.store, &mut state.view_state, &ev);
                    state.applied_events.push(ev);
                    return EventOutcome::new(DirtyFlags::ALL);
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            AppEvent::Resize { .. } => {
                EventOutcome::new(DirtyFlags::LAYOUT.merge(DirtyFlags::PAINT))
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let mut cfg = SettingsViewConfig::new(state.locale)
            .with_supports_window_backdrop(state.supports_window_backdrop)
            .with_frame_pacing_telemetry(state.telemetry)
            .with_supports_immediate_present(state.supports_immediate_present);
        cfg.system_transparency_enabled = state.system_transparency_enabled;
        let mut vs = state.view_state.clone();
        let mut hooks = NoopSettingsHooks;
        render_settings_view(
            ui,
            0x2129_0001,
            &cfg,
            &state.store,
            &mut vs,
            &state.registry,
            &mut hooks,
        );
    }
}

/// 推进多帧，确保折叠动画与布局完全稳定。
fn settle_frames(rt: &mut AppRuntime<SettingsE2eApp>) {
    rt.invalidate();
    let _ = rt.frame(0.016);
    for _ in 0..8 {
        let _ = rt.tick(0.05);
        let _ = rt.frame(0.05);
    }
}

/// 模拟完整左键点击（按下 → 抬起 → 渲染帧）。
fn click_point(rt: &mut AppRuntime<SettingsE2eApp>, pos: Vec2) {
    let _ = rt.pointer_down(pos, PointerButton::Left);
    let _ = rt.frame(0.016);
    let _ = rt.pointer_up(pos, PointerButton::Left);
    let _ = rt.frame(0.016);
}

/// 收集当前页面所有已挂载且未整体禁用的 `Select`（`Role::ComboBox`）控件键。
fn collect_enabled_select_keys(rt: &AppRuntime<SettingsE2eApp>) -> Vec<u64> {
    let mut keys: Vec<u64> = rt
        .semantics()
        .iter()
        .filter(|(_, node)| node.role == Role::ComboBox && !node.disabled)
        .map(|(key, _)| key)
        .filter(|key| rt.widget_rect(*key).is_some())
        .collect();
    keys.sort_unstable();
    keys.dedup();
    keys
}

/// 展开指定的内置设置折叠区（若尚未展开）。
fn ensure_section_expanded(vs: &mut SettingsViewState, section_id: &str) {
    if !vs.is_section_expanded(section_id) {
        vs.toggle_section(section_id);
    }
}

/// 针对给定模块与初始状态，逐项遍历页面内所有 `Select` 的全部可用选项，
/// 强断言零回弹、零反序列化错误且选中索引跨帧稳定。
fn exercise_page_selects(
    page_label: &str,
    module: BuiltinSettingsModule,
    build_store: impl Fn() -> SettingsStore,
    mut base_view_state: SettingsViewState,
    tested_select_keys: &mut BTreeSet<u64>,
) -> usize {
    base_view_state.active_module = SettingsModuleId::Builtin(module);

    let mut rt = AppRuntime::new(
        SettingsE2eApp::new(SettingsE2eState {
            store: build_store(),
            view_state: base_view_state.clone(),
            registry: SettingsRegistry::with_default_modules(),
            locale: Locale::EnUs,
            system_transparency_enabled: true,
            supports_window_backdrop: true,
            telemetry: None,
            supports_immediate_present: Some(true),
            applied_events: Vec::new(),
        }),
        Vec2::new(1400.0, 5200.0),
    );
    settle_frames(&mut rt);

    let select_keys = collect_enabled_select_keys(&rt);
    let mut exercised_options = 0usize;

    for select_key in select_keys {
        // 每个 Select 开始前恢复该场景的基准状态，避免前置 Select 切换导致兄弟控件被卸载。
        rt.state_mut().store = build_store();
        rt.state_mut().view_state = base_view_state.clone();
        settle_frames(&mut rt);

        let Some(trigger_rect) = rt.widget_rect(select_key) else {
            continue;
        };

        // 1. 先点开弹窗探测总选项数与可用选项索引集合。
        click_point(&mut rt, trigger_rect.center());
        assert!(
            rt.context().select_is_open(select_key),
            "page={page_label} select=0x{select_key:x}: clicking trigger must open popup"
        );

        let mut enabled_indices = Vec::new();
        for idx in 0..64 {
            let opt_key = select_option_key(select_key, idx);
            if rt.widget_rect(opt_key).is_none() {
                break;
            }
            let is_disabled = rt.semantics().get(opt_key).is_some_and(|sem| sem.disabled);
            if !is_disabled {
                enabled_indices.push(idx);
            }
        }
        assert!(
            !enabled_indices.is_empty(),
            "page={page_label} select=0x{select_key:x}: popup must contain at least one enabled option"
        );

        // 先按 Escape 收起探测弹窗，再逐个可用选项走完整闭环。
        let _ = rt.key(AppKey::Escape, true, Modifiers::default());
        let _ = rt.frame(0.016);

        for target_idx in enabled_indices {
            let current_trigger_rect = rt
                .widget_rect(select_key)
                .unwrap_or_else(|| {
                    panic!(
                        "page={page_label} select=0x{select_key:x}: trigger missing before target_idx={target_idx}"
                    )
                });
            click_point(&mut rt, current_trigger_rect.center());
            assert!(
                rt.context().select_is_open(select_key),
                "page={page_label} select=0x{select_key:x}: popup must open for target_idx={target_idx}"
            );

            let opt_key = select_option_key(select_key, target_idx);
            let opt_rect = rt.widget_rect(opt_key).unwrap_or_else(|| {
                panic!(
                    "page={page_label} select=0x{select_key:x}: option rect missing for target_idx={target_idx}"
                )
            });

            // 点击目标选项并连续推进两帧验证下一帧 rebuild 稳定无回弹。
            click_point(&mut rt, opt_rect.center());
            let _ = rt.frame(0.016);

            assert!(
                !rt.context().select_is_open(select_key),
                "page={page_label} select=0x{select_key:x} target_idx={target_idx}: popup must close after enabled click"
            );
            assert_eq!(
                rt.context().select_index(select_key),
                Some(target_idx),
                "page={page_label} select=0x{select_key:x}: selected index rebounded after rebuild (expected {target_idx})"
            );
            assert_eq!(
                rt.select_controlled_rollback_count(),
                0,
                "page={page_label} select=0x{select_key:x} target_idx={target_idx}: controlled rollback detected"
            );
            assert_eq!(
                settings_deserialize_error_count(),
                0,
                "page={page_label} select=0x{select_key:x} target_idx={target_idx}: settings deserialize error detected"
            );

            exercised_options += 1;
        }

        tested_select_keys.insert(select_key);
    }

    exercised_options
}

#[test]
fn builtin_settings_all_selects_e2e_zero_rebound_and_zero_deserialize_errors() {
    reset_settings_deserialize_error_count();

    let mut tested_select_keys = BTreeSet::new();
    let mut total_option_clicks = 0usize;

    // 1. 外观页：展开所有折叠区并启用自定义圆角与固定标签宽度，使全部 Select 均挂载。
    {
        let mut vs = SettingsViewState::default();
        for section in [
            "appearance.accent",
            "appearance.corner_system",
            "appearance.animations",
        ] {
            ensure_section_expanded(&mut vs, section);
        }
        total_option_clicks += exercise_page_selects(
            "Appearance",
            BuiltinSettingsModule::Appearance,
            || {
                let mut store = SettingsStore::new();
                store_set_corner_settings(
                    &mut store,
                    CornerSettings {
                        preset: CornerPreset::Custom,
                        ..CornerSettings::default()
                    },
                );
                store_set_tab_sizing(
                    &mut store,
                    TabSizingSettings {
                        mode: TabWidthModePreference::Fixed,
                        ..TabSizingSettings::default()
                    },
                );
                store
            },
            vs,
            &mut tested_select_keys,
        );
    }

    // 2. 背景页（FollowDesktop 模式）：覆盖背景模式与窗口后景材质 Select。
    {
        total_option_clicks += exercise_page_selects(
            "Background(FollowDesktop)",
            BuiltinSettingsModule::Background,
            || {
                let mut store = SettingsStore::new();
                store_set_background_settings(
                    &mut store,
                    &BackgroundSettings {
                        mode: BackgroundMode::FollowDesktop,
                        ..BackgroundSettings::default()
                    },
                );
                store
            },
            SettingsViewState::default(),
            &mut tested_select_keys,
        );
    }

    // 3. 背景页（Slideshow 模式）：覆盖幻灯片间隔、填充、模糊、不透明度与薄纱 Select。
    {
        total_option_clicks += exercise_page_selects(
            "Background(Slideshow)",
            BuiltinSettingsModule::Background,
            || {
                let mut store = SettingsStore::new();
                store_set_background_settings(
                    &mut store,
                    &BackgroundSettings {
                        mode: BackgroundMode::Slideshow,
                        ..BackgroundSettings::default()
                    },
                );
                store
            },
            SettingsViewState::default(),
            &mut tested_select_keys,
        );
    }

    // 4. 显示与性能页：展开帧率与同步折叠区且开启低延迟交互，覆盖全部 8 个 Select。
    {
        let mut vs = SettingsViewState::default();
        ensure_section_expanded(&mut vs, "display.frame_pacing");
        total_option_clicks += exercise_page_selects(
            "Display",
            BuiltinSettingsModule::Display,
            || {
                let mut store = SettingsStore::new();
                store_set_frame_pacing_config(
                    &mut store,
                    FramePacingConfig {
                        low_latency_interaction: true,
                        ..FramePacingConfig::default()
                    },
                );
                store
            },
            vs,
            &mut tested_select_keys,
        );
    }

    // 5. 网络页：启用手动代理并展开首条镜像规则，覆盖全部网络与镜像 Select。
    {
        let mut vs = SettingsViewState::default();
        vs.network_draft.proxy.mode = ProxyMode::Manual;
        if let Some(first_rule) = vs.network_draft.mirror_rules.first() {
            let sec = mirror_rule_section_key(&first_rule.id, 0);
            ensure_section_expanded(&mut vs, &sec);
        }
        total_option_clicks += exercise_page_selects(
            "Network",
            BuiltinSettingsModule::Network,
            SettingsStore::new,
            vs,
            &mut tested_select_keys,
        );
    }

    // 6. 其余全部内置设置页：Language / Workspace / InputAndSearch / Shortcuts /
    //    PromptsAndBehavior / Storage / Diagnostics / Mcp / SystemAndPermissions /
    //    Installation / Updates。
    let remaining_modules = [
        ("Language", BuiltinSettingsModule::Language),
        ("Workspace", BuiltinSettingsModule::Workspace),
        ("InputAndSearch", BuiltinSettingsModule::InputAndSearch),
        ("Shortcuts", BuiltinSettingsModule::Shortcuts),
        (
            "PromptsAndBehavior",
            BuiltinSettingsModule::PromptsAndBehavior,
        ),
        ("Storage", BuiltinSettingsModule::Storage),
        ("Diagnostics", BuiltinSettingsModule::Diagnostics),
        ("Mcp", BuiltinSettingsModule::Mcp),
        (
            "SystemAndPermissions",
            BuiltinSettingsModule::SystemAndPermissions,
        ),
        ("Installation", BuiltinSettingsModule::Installation),
        ("Updates", BuiltinSettingsModule::Updates),
    ];
    for (label, module) in remaining_modules {
        total_option_clicks += exercise_page_selects(
            label,
            module,
            SettingsStore::new,
            SettingsViewState::default(),
            &mut tested_select_keys,
        );
    }

    // 强守卫：确保测试确实覆盖了内置设置页全量 Select，防止未来页面改名导致空跑通过。
    assert!(
        tested_select_keys.len() >= 40,
        "expected at least 40 distinct built-in settings Select controls, got {}",
        tested_select_keys.len()
    );
    assert!(
        total_option_clicks >= 120,
        "expected at least 120 enabled option transitions, got {total_option_clicks}"
    );
    assert_eq!(settings_deserialize_error_count(), 0);
}

#[test]
fn builtin_settings_disabled_select_options_e2e_guard_and_tooltip_whitelist() {
    reset_settings_deserialize_error_count();

    // -------------------------------------------------------------------------
    // 场景 A：背景页受限上下文（高对比度 / 关闭系统透明 / 平台不支持后景材质）
    // Mica(0)/Tabbed(1)/Acrylic(2) 必须被禁用，仅 None(3) 可用；
    // 点击禁用项不关窗、不改值、不发事件；键盘跳过禁用项；A11y SetValue 拒绝禁用项；
    // 悬停禁用项在 5 种语种下均通过白名单放行托管 Tooltip 且不触发轻关闭。
    // -------------------------------------------------------------------------
    let backdrop_scenarios = [
        (Locale::EnUs, true, true, true),   // 高对比度
        (Locale::ZhCn, false, true, false), // 关闭系统透明
        (Locale::ZhTw, true, false, false), // 平台不支持后景材质
        (Locale::JaJp, true, true, true),   // 日语高对比度
        (Locale::KoKr, false, true, false), // 韩语关闭透明
    ];

    for (locale, transparent, supported, high_contrast) in backdrop_scenarios {
        let mut store = SettingsStore::new();
        if high_contrast {
            store_set_theme_preference(&mut store, ThemePreference::HighContrast);
        }
        store_set_background_settings(
            &mut store,
            &BackgroundSettings {
                mode: BackgroundMode::FollowDesktop,
                ..BackgroundSettings::default()
            },
        );
        store_set_backdrop_preference(&mut store, BackdropPreferenceKind::None);

        let mut view_state = SettingsViewState::default();
        view_state.active_module = SettingsModuleId::Builtin(BuiltinSettingsModule::Background);
        view_state.expanded_sections.insert(
            unbound_settings::BuiltinExpander::BackgroundStyle
                .section_id()
                .to_owned(),
        );

        let mut rt = AppRuntime::new(
            SettingsE2eApp::new(SettingsE2eState {
                store,
                view_state,
                registry: SettingsRegistry::with_default_modules(),
                locale,
                system_transparency_enabled: transparent,
                supports_window_backdrop: supported,
                telemetry: None,
                supports_immediate_present: Some(true),
                applied_events: Vec::new(),
            }),
            Vec2::new(1280.0, 1400.0),
        );
        settle_frames(&mut rt);

        let trigger_rect = rt
            .widget_rect(SETTINGS_SELECT_BACKDROP_KEY)
            .expect("backdrop select trigger rect");
        click_point(&mut rt, trigger_rect.center());
        assert!(rt.context().select_is_open(SETTINGS_SELECT_BACKDROP_KEY));

        // 校验 0..3 禁用、3 可用。
        for idx in 0..3 {
            let opt_key = select_option_key(SETTINGS_SELECT_BACKDROP_KEY, idx);
            let sem = rt
                .semantics()
                .get(opt_key)
                .expect("disabled backdrop option semantics");
            assert!(
                sem.disabled,
                "locale={locale:?}: backdrop option {idx} must be disabled"
            );
        }
        let opt_none_key = select_option_key(SETTINGS_SELECT_BACKDROP_KEY, 3);
        assert!(
            !rt.semantics()
                .get(opt_none_key)
                .expect("none backdrop option semantics")
                .disabled,
            "locale={locale:?}: BackdropPreferenceKind::None must remain enabled"
        );

        // 点击禁用项 Mica(0)：不关窗、不改值、不派发事件。
        let opt_mica_key = select_option_key(SETTINGS_SELECT_BACKDROP_KEY, 0);
        let opt_mica_rect = rt
            .widget_rect(opt_mica_key)
            .expect("disabled Mica option rect");
        click_point(&mut rt, opt_mica_rect.center());
        assert!(
            rt.context().select_is_open(SETTINGS_SELECT_BACKDROP_KEY)
                && rt.widget_rect(opt_mica_key).is_some(),
            "locale={locale:?}: clicking disabled Mica option must keep popup open"
        );
        assert_eq!(
            store_backdrop_preference(&rt.state().store),
            BackdropPreferenceKind::None
        );
        assert!(
            rt.state().applied_events.is_empty(),
            "locale={locale:?}: clicking disabled Mica option must not emit SettingsEvent"
        );

        // 悬停禁用项超过延迟阈值：托管 Tooltip 白名单放行，弹窗保持打开。
        let _ = rt.pointer_move(opt_mica_rect.center());
        let _ = rt.frame(0.016);
        let _ = rt.frame(0.6);
        assert_eq!(
            rt.active_managed_tooltip(),
            Some(opt_mica_key),
            "locale={locale:?}: hovering disabled backdrop option must show managed tooltip"
        );
        assert!(
            rt.overlays()
                .stack()
                .entries()
                .iter()
                .any(|e| e.kind == OverlayKind::Tooltip),
            "locale={locale:?}: disabled option tooltip must mount Tooltip overlay"
        );
        assert!(
            rt.widget_rect(opt_mica_key).is_some(),
            "locale={locale:?}: showing tooltip must not dismiss select popup"
        );

        // 键盘方向键 + 回车跳过所有禁用项，保持选中 None(3)。
        let _ = rt.key(AppKey::Up, true, Modifiers::default());
        let _ = rt.frame(0.016);
        let _ = rt.key(AppKey::Enter, true, Modifiers::default());
        let _ = rt.frame(0.016);
        assert_eq!(
            rt.context().select_index(SETTINGS_SELECT_BACKDROP_KEY),
            Some(3)
        );
        assert_eq!(
            store_backdrop_preference(&rt.state().store),
            BackdropPreferenceKind::None
        );

        // A11y SetValue 拒绝禁用索引 "0"（Mica）。
        let dirty = rt.a11y(
            SETTINGS_SELECT_BACKDROP_KEY,
            A11yAction::SetValue,
            Some("0".to_owned()),
        );
        assert_eq!(
            dirty,
            DirtyFlags::NONE,
            "locale={locale:?}: A11y SetValue must reject disabled backdrop index"
        );
        assert_eq!(
            rt.context().select_index(SETTINGS_SELECT_BACKDROP_KEY),
            Some(3)
        );
        assert_eq!(rt.select_controlled_rollback_count(), 0);
    }

    // -------------------------------------------------------------------------
    // 场景 B：显示页不支持 Immediate 呈现时，禁用「低延迟（允许撕裂）」：
    // 验证点击拦截、悬停 Tooltip 白名单放行、键盘方向键跳过禁用项直达 StrictVSync、
    // A11y SetValue 拒绝禁用索引，且全流程零回弹。
    // -------------------------------------------------------------------------
    {
        let mut store = SettingsStore::new();
        store_set_frame_pacing_config(
            &mut store,
            FramePacingConfig {
                present_sync_mode: PresentSyncMode::Auto,
                ..FramePacingConfig::default()
            },
        );
        let mut view_state = SettingsViewState::default();
        view_state.active_module = SettingsModuleId::Builtin(BuiltinSettingsModule::Display);
        ensure_section_expanded(&mut view_state, "display.frame_pacing");

        let telemetry = FramePacingTelemetry {
            display_refresh_hz: 144.0,
            effective_cap_hz: Some(144.0),
            throttle_state: RenderThrottleState::Active,
            present_sync_mode: PresentSyncMode::Auto,
            actual_present_mode: Some(PresentMode::Fifo),
            interactive_boost_active: false,
            measured_present_fps: 143.5,
            ..FramePacingTelemetry::default()
        };

        let mut rt = AppRuntime::new(
            SettingsE2eApp::new(SettingsE2eState {
                store,
                view_state,
                registry: SettingsRegistry::with_default_modules(),
                locale: Locale::EnUs,
                system_transparency_enabled: true,
                supports_window_backdrop: true,
                telemetry: Some(telemetry),
                supports_immediate_present: Some(false),
                applied_events: Vec::new(),
            }),
            Vec2::new(1280.0, 2000.0),
        );
        settle_frames(&mut rt);

        let tearing_idx = PRESENT_SYNC_MODE_PRESETS
            .iter()
            .position(|&mode| mode == PresentSyncMode::LowLatencyTearing)
            .expect("LowLatencyTearing preset index");
        let strict_idx = PRESENT_SYNC_MODE_PRESETS
            .iter()
            .position(|&mode| mode == PresentSyncMode::StrictVSync)
            .expect("StrictVSync preset index");

        let trigger_rect = rt
            .widget_rect(SETTINGS_SELECT_PRESENT_SYNC_MODE_KEY)
            .expect("present sync mode select rect");
        click_point(&mut rt, trigger_rect.center());
        assert!(
            rt.context()
                .select_is_open(SETTINGS_SELECT_PRESENT_SYNC_MODE_KEY)
        );

        let tearing_opt_key = select_option_key(SETTINGS_SELECT_PRESENT_SYNC_MODE_KEY, tearing_idx);
        let tearing_sem = rt
            .semantics()
            .get(tearing_opt_key)
            .expect("tearing option semantics");
        assert!(
            tearing_sem.disabled,
            "LowLatencyTearing option must be disabled when Immediate is unsupported"
        );

        // 点击被禁用的 LowLatencyTearing：不关窗、不改值、不发事件。
        let tearing_rect = rt
            .widget_rect(tearing_opt_key)
            .expect("tearing option rect");
        click_point(&mut rt, tearing_rect.center());
        assert!(
            rt.context()
                .select_is_open(SETTINGS_SELECT_PRESENT_SYNC_MODE_KEY)
                && rt.widget_rect(tearing_opt_key).is_some(),
            "clicking disabled LowLatencyTearing must keep popup open"
        );
        assert_eq!(
            store_frame_pacing_config(&rt.state().store).present_sync_mode,
            PresentSyncMode::Auto
        );
        assert!(rt.state().applied_events.is_empty());

        // 悬停禁用项触发托管 Tooltip 白名单放行。
        let _ = rt.pointer_move(tearing_rect.center());
        let _ = rt.frame(0.016);
        let _ = rt.frame(0.6);
        assert_eq!(
            rt.active_managed_tooltip(),
            Some(tearing_opt_key),
            "hovering disabled LowLatencyTearing must show managed tooltip"
        );
        assert!(rt.widget_rect(tearing_opt_key).is_some());

        // 键盘 Down 自动跳过禁用的 LowLatencyTearing，Enter 直接提交 StrictVSync。
        let _ = rt.key(AppKey::Down, true, Modifiers::default());
        let _ = rt.frame(0.016);
        let _ = rt.key(AppKey::Enter, true, Modifiers::default());
        let _ = rt.frame(0.016);
        let _ = rt.frame(0.016);
        assert_eq!(
            store_frame_pacing_config(&rt.state().store).present_sync_mode,
            PresentSyncMode::StrictVSync
        );
        assert_eq!(
            rt.context()
                .select_index(SETTINGS_SELECT_PRESENT_SYNC_MODE_KEY),
            Some(strict_idx)
        );

        // A11y SetValue 拒绝禁用索引。
        let dirty = rt.a11y(
            SETTINGS_SELECT_PRESENT_SYNC_MODE_KEY,
            A11yAction::SetValue,
            Some(tearing_idx.to_string()),
        );
        assert_eq!(dirty, DirtyFlags::NONE);
        assert_eq!(
            store_frame_pacing_config(&rt.state().store).present_sync_mode,
            PresentSyncMode::StrictVSync
        );
        assert_eq!(rt.select_controlled_rollback_count(), 0);
        assert_eq!(settings_deserialize_error_count(), 0);
    }
}

#[test]
fn disabled_interactive_frame_cap_select_triggers_managed_tooltip_on_hover() {
    reset_settings_deserialize_error_count();

    let mut store = SettingsStore::new();
    store_set_frame_pacing_config(
        &mut store,
        FramePacingConfig {
            low_latency_interaction: false,
            ..FramePacingConfig::default()
        },
    );
    let mut view_state = SettingsViewState::default();
    view_state.active_module = SettingsModuleId::Builtin(BuiltinSettingsModule::Display);
    ensure_section_expanded(&mut view_state, "display.frame_pacing");

    let mut rt = AppRuntime::new(
        SettingsE2eApp::new(SettingsE2eState {
            store,
            view_state,
            registry: SettingsRegistry::with_default_modules(),
            locale: Locale::EnUs,
            system_transparency_enabled: true,
            supports_window_backdrop: true,
            telemetry: None,
            supports_immediate_present: Some(true),
            applied_events: Vec::new(),
        }),
        Vec2::new(1280.0, 2000.0),
    );
    settle_frames(&mut rt);

    let sem = rt
        .semantics()
        .get(SETTINGS_SELECT_INTERACTIVE_FRAME_CAP_KEY)
        .expect("interactive frame cap select semantics");
    assert!(
        sem.disabled,
        "interactive frame cap select must be disabled when low_latency_interaction is false"
    );

    let cap_rect = rt
        .widget_rect(SETTINGS_SELECT_INTERACTIVE_FRAME_CAP_KEY)
        .expect("interactive frame cap select rect");
    // 悬停禁用态交互帧率上限控件，应稳定命中只读热区并触发托管 Tooltip。
    let _ = rt.pointer_move(cap_rect.center());
    let _ = rt.frame(0.016);
    let _ = rt.frame(0.6);
    assert_eq!(
        rt.active_managed_tooltip(),
        Some(SETTINGS_SELECT_INTERACTIVE_FRAME_CAP_KEY),
        "hovering disabled interactive frame cap select must trigger managed tooltip"
    );

    // 点击禁用态控件不得展开弹窗或派发设置事件。
    click_point(&mut rt, cap_rect.center());
    assert!(
        !rt.context()
            .select_is_open(SETTINGS_SELECT_INTERACTIVE_FRAME_CAP_KEY),
        "clicking disabled interactive frame cap select must not open popup"
    );
    assert!(rt.state().applied_events.is_empty());
    assert_eq!(rt.select_controlled_rollback_count(), 0);
    assert_eq!(settings_deserialize_error_count(), 0);
}
