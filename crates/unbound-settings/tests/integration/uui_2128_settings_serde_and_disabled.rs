// lang-allow: bilingual Chinese test fixtures for declarative SelectOption and 5-locale disabled_reason contract
//! 工单 #2128 集成测试：设置序列化 wire 契约快照、零静默吞错字段级容错、
//! 全量内置设置 typed setter 往返与声明式/内置设置页条件禁用。

use serde_json::{Value, json};
use unbound_anim::MotionCategory;
use unbound_app::i18n::Locale;
use unbound_app::prompt_decisions::{
    PROMPT_ACTION_WINDOW_CLOSE_EXIT, PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY,
};
use unbound_app::settings::select_option_key;
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
};
use unbound_gpu::{PresentMode, PresentSyncMode};
use unbound_input::FocusVisualPolicy;
use unbound_math::Vec2;
use unbound_platform::{
    FramePacingConfig, FramePacingTelemetry, FrameRateCap, InteractiveFrameRateCap,
    RenderThrottleState,
};
use unbound_settings::{
    AccentMode, BackdropPreference, BuiltinSettingsModule, ControlSpec, InstallArtifactAction,
    InstallArtifactCategory, InstallArtifactKind, InstallArtifactStatus, InstallScope,
    MirrorPresetCategory, MirrorRoutingMode, MirrorRuleValidationCode, MirrorRuleValidationField,
    NoopSettingsHooks, OutlineFocusSettings, PerformanceHealthStatus,
    SETTINGS_EXPANDER_FRAME_PACING_KEY, SETTINGS_SELECT_BACKDROP_KEY,
    SETTINGS_SELECT_INTERACTIVE_FRAME_CAP_KEY, SETTINGS_SELECT_PRESENT_SYNC_MODE_KEY,
    SettingDefinition, SettingValueType, SettingsActionDecoder, SettingsEvent, SettingsModuleId,
    SettingsRegistry, SettingsStore, SettingsStrings, SettingsViewConfig, SettingsViewState,
    StorageMigrationStrategy, UI_APPEARANCE_EXT_NAMESPACE, UI_BACKGROUND_EXT_NAMESPACE,
    UI_PROMPTS_EXT_NAMESPACE, UpdateChannel, declarative_control_key,
    render_declarative_definitions, render_settings_view, reset_settings_deserialize_error_count,
    settings_deserialize_error_count, store_accent_mode, store_backdrop_preference,
    store_background_settings, store_clamped_ui_scale, store_corner_settings,
    store_date_time_format_settings, store_devtools_policy, store_effective_backdrop_strength,
    store_font_settings, store_frame_pacing_config, store_loading_feedback, store_locale_tag,
    store_motion_settings, store_outline_focus_settings, store_set_accent_mode,
    store_set_backdrop_preference, store_set_backdrop_strength, store_set_background_settings,
    store_set_corner_settings, store_set_date_time_format_settings, store_set_devtools_policy,
    store_set_font_settings, store_set_frame_pacing_config, store_set_loading_feedback,
    store_set_locale_tag, store_set_motion_settings, store_set_outline_focus_settings,
    store_set_surface_style, store_set_tab_sizing, store_set_theme_preference,
    store_set_title_bar_accent, store_set_ui_scale, store_set_update_settings,
    store_set_window_close_policy, store_surface_style, store_tab_sizing, store_theme_preference,
    store_title_bar_accent, store_window_close_policy,
};
use unbound_settings_core::{LocalizedText as CoreLocalizedText, SelectOption};
use unbound_theme::{
    AccentBrand, BackgroundFit, BackgroundMode, BackgroundSettings, CornerPreset,
    CornerRadiusScale, CornerSettings, DateFormatPreference, DateTimeFormatSettings,
    DateTimeRegionPolicy, FontSettings, LoadingFeedbackSettings, MotionCategorySettings,
    MotionSettings, ReducedMotionMode, SurfaceStyle, TabSizingSettings, TabWidthModePreference,
    ThemePreference, TimeClockPreference, TimeSecondsPreference,
};

struct BuiltinPageTestApp {
    locale: Locale,
    store: SettingsStore,
    view_state: SettingsViewState,
    system_transparency_enabled: bool,
    supports_window_backdrop: bool,
    telemetry: Option<FramePacingTelemetry>,
    supports_immediate_present: Option<bool>,
}

impl Application for BuiltinPageTestApp {
    type State = (SettingsStore, SettingsViewState, SettingsRegistry);

    fn init(&mut self, _: &mut AppContext) -> Self::State {
        (
            std::mem::take(&mut self.store),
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
        let mut cfg = SettingsViewConfig::new(self.locale)
            .with_supports_window_backdrop(self.supports_window_backdrop)
            .with_frame_pacing_telemetry(self.telemetry)
            .with_supports_immediate_present(self.supports_immediate_present);
        cfg.system_transparency_enabled = self.system_transparency_enabled;
        let mut vs = state.1.clone();
        let mut hooks = NoopSettingsHooks;
        render_settings_view(
            ui,
            0x2128_0001,
            &cfg,
            &state.0,
            &mut vs,
            &state.2,
            &mut hooks,
        );
    }
}

struct DeclarativeSelectTestApp {
    locale: Locale,
    store: SettingsStore,
    defs: Vec<SettingDefinition>,
}

impl Application for DeclarativeSelectTestApp {
    type State = (SettingsStore, SettingsViewState);

    fn init(&mut self, _: &mut AppContext) -> Self::State {
        (
            std::mem::take(&mut self.store),
            SettingsViewState::default(),
        )
    }

    fn reduce(
        &mut self,
        _: &mut Self::State,
        _event: AppEvent,
        _: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let cfg = SettingsViewConfig::new(self.locale);
        let defs_ref: Vec<&SettingDefinition> = self.defs.iter().collect();
        let mut hooks = NoopSettingsHooks;
        ui.settings_page(0x2128_0010, |page| {
            render_declarative_definitions(
                page,
                0x2128_0011,
                &defs_ref,
                &cfg,
                &state.0,
                &state.1,
                &mut hooks,
            );
        });
    }
}

#[test]
fn present_sync_mode_wire_contract_canonical_and_legacy_alias() {
    // 1. StrictVSync 规范序列化必须输出 "strict_vsync"。
    let mut store = SettingsStore::new();
    store_set_frame_pacing_config(
        &mut store,
        FramePacingConfig {
            present_sync_mode: PresentSyncMode::StrictVSync,
            base_cap: FrameRateCap::Fixed(144),
            interactive_cap: InteractiveFrameRateCap::FollowInputWithCap(240),
            ..FramePacingConfig::default()
        },
    );
    let raw = store
        .get_value("display.frame_pacing")
        .expect("display.frame_pacing must be stored");
    assert_eq!(raw["present_sync_mode"], json!("strict_vsync"));
    assert_eq!(raw["base_cap"], json!({"kind": "fixed", "fps": 144}));
    assert_eq!(
        raw["interactive_cap"],
        json!({"kind": "follow_input_with_cap", "fps": 240})
    );
    assert_eq!(
        store_frame_pacing_config(&store).present_sync_mode,
        PresentSyncMode::StrictVSync
    );

    // 2. 向后兼容旧版 "strict_v_sync" 持久化数据且不触发错误计数。
    reset_settings_deserialize_error_count();
    let _ = store.set_value(
        "display.frame_pacing",
        json!({
            "base_cap": {"kind": "match_display"},
            "interactive_cap": {"kind": "unlimited"},
            "present_sync_mode": "strict_v_sync"
        }),
    );
    let loaded = store_frame_pacing_config(&store);
    assert_eq!(loaded.present_sync_mode, PresentSyncMode::StrictVSync);
    assert_eq!(loaded.base_cap, FrameRateCap::MatchDisplay);
    assert_eq!(loaded.interactive_cap, InteractiveFrameRateCap::Unlimited);
    assert_eq!(settings_deserialize_error_count(), 0);

    // 3. 锁定全部 PresentSyncMode 变体的 wire 字符串。
    for (mode, expected) in [
        (PresentSyncMode::Auto, "auto"),
        (PresentSyncMode::StrictVSync, "strict_vsync"),
        (PresentSyncMode::LowLatencyTearing, "low_latency_tearing"),
    ] {
        store_set_frame_pacing_config(
            &mut store,
            FramePacingConfig {
                present_sync_mode: mode,
                ..FramePacingConfig::default()
            },
        );
        let val = store.get_value("display.frame_pacing").unwrap();
        assert_eq!(val["present_sync_mode"], json!(expected));
        assert_eq!(store_frame_pacing_config(&store).present_sync_mode, mode);
    }
}

#[test]
fn all_snake_case_enums_wire_string_snapshots_locked() {
    fn assert_wire<T>(value: T, expected: &str)
    where
        T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
    {
        let serialized = serde_json::to_value(&value).expect("serialize enum");
        assert_eq!(serialized, json!(expected));
        let deserialized: T = serde_json::from_value(json!(expected)).expect("deserialize enum");
        assert_eq!(deserialized, value);
    }

    // MirrorRuleValidationField
    assert_wire(MirrorRuleValidationField::Name, "name");
    assert_wire(MirrorRuleValidationField::MatchPatterns, "match_patterns");
    assert_wire(MirrorRuleValidationField::Target, "target");
    assert_wire(MirrorRuleValidationField::Mode, "mode");

    // MirrorRuleValidationCode
    assert_wire(MirrorRuleValidationCode::EmptyTarget, "empty_target");
    assert_wire(
        MirrorRuleValidationCode::EmptyMatchPatterns,
        "empty_match_patterns",
    );
    assert_wire(
        MirrorRuleValidationCode::InvalidTargetUrl,
        "invalid_target_url",
    );
    assert_wire(
        MirrorRuleValidationCode::UnsupportedScheme,
        "unsupported_scheme",
    );
    assert_wire(MirrorRuleValidationCode::MissingHost, "missing_host");
    assert_wire(
        MirrorRuleValidationCode::UnbalancedTemplateBraces,
        "unbalanced_template_braces",
    );
    assert_wire(
        MirrorRuleValidationCode::EmptyTemplatePlaceholder,
        "empty_template_placeholder",
    );
    assert_wire(
        MirrorRuleValidationCode::UnknownTemplatePlaceholder,
        "unknown_template_placeholder",
    );
    assert_wire(
        MirrorRuleValidationCode::MissingTemplatePlaceholder,
        "missing_template_placeholder",
    );
    assert_wire(
        MirrorRuleValidationCode::InvalidExpandedTemplateUrl,
        "invalid_expanded_template_url",
    );
    assert_wire(
        MirrorRuleValidationCode::InvalidSampleUrl,
        "invalid_sample_url",
    );

    // MirrorPresetCategory（含缩写词规范输出与旧版别名兼容）
    assert_wire(MirrorPresetCategory::GitHubReleases, "github_releases");
    assert_wire(MirrorPresetCategory::GitHubRaw, "github_raw");
    assert_wire(MirrorPresetCategory::HuggingFace, "hugging_face");
    assert_wire(MirrorPresetCategory::PyPi, "pypi");
    assert_wire(MirrorPresetCategory::CratesIo, "crates_io");
    assert_wire(MirrorPresetCategory::Custom, "custom");
    assert_eq!(
        serde_json::from_value::<MirrorPresetCategory>(json!("git_hub_releases")).unwrap(),
        MirrorPresetCategory::GitHubReleases
    );
    assert_eq!(
        serde_json::from_value::<MirrorPresetCategory>(json!("git_hub_raw")).unwrap(),
        MirrorPresetCategory::GitHubRaw
    );
    assert_eq!(
        serde_json::from_value::<MirrorPresetCategory>(json!("py_pi")).unwrap(),
        MirrorPresetCategory::PyPi
    );

    // MirrorRoutingMode
    assert_wire(MirrorRoutingMode::Auto, "auto");
    assert_wire(MirrorRoutingMode::DirectOnly, "direct_only");
    assert_wire(MirrorRoutingMode::MirrorFirst, "mirror_first");

    // PerformanceHealthStatus
    assert_wire(PerformanceHealthStatus::Healthy, "healthy");
    assert_wire(PerformanceHealthStatus::Degraded, "degraded");
    assert_wire(PerformanceHealthStatus::Critical, "critical");

    // StorageMigrationStrategy
    assert_wire(StorageMigrationStrategy::MigrateCurrent, "migrate_current");
    assert_wire(StorageMigrationStrategy::UseExisting, "use_existing");

    // InstallScope / InstallArtifact*
    assert_wire(InstallScope::PerUser, "per_user");
    assert_wire(InstallScope::PerMachine, "per_machine");
    assert_wire(InstallArtifactCategory::Shortcuts, "shortcuts");
    assert_wire(
        InstallArtifactCategory::SystemIntegration,
        "system_integration",
    );
    assert_wire(InstallArtifactCategory::Maintenance, "maintenance");
    assert_wire(InstallArtifactKind::Toggle, "toggle");
    assert_wire(InstallArtifactKind::Action, "action");
    assert_wire(InstallArtifactStatus::Present, "present");
    assert_wire(InstallArtifactStatus::Missing, "missing");
    assert_wire(InstallArtifactStatus::Drifted, "drifted");
    assert_wire(InstallArtifactStatus::Unavailable, "unavailable");
    assert_wire(InstallArtifactAction::Enable, "enable");
    assert_wire(InstallArtifactAction::Disable, "disable");
    assert_wire(InstallArtifactAction::Repair, "repair");
}

#[test]
fn deserialization_is_field_fault_tolerant_and_records_errors() {
    reset_settings_deserialize_error_count();

    // 1. display.frame_pacing 单字段损坏时仅回退该字段，保留其余全部合法字段并递增诊断计数。
    let mut store = SettingsStore::new();
    let _ = store.set_value(
        "display.frame_pacing",
        json!({
            "base_cap": {"kind": "fixed", "fps": 120},
            "low_latency_interaction": false,
            "interactive_cap": {"kind": "follow_input_with_cap", "fps": 240},
            "interactive_tail_ms": 300,
            "present_sync_mode": "invalid_corrupted_mode",
            "unfocused_idle_fps": 15,
            "idle_grace_ms": 800,
            "suspend_when_occluded": false,
            "suspend_when_minimized": false
        }),
    );
    let before = settings_deserialize_error_count();
    let pacing = store_frame_pacing_config(&store);
    assert!(
        settings_deserialize_error_count() > before,
        "corrupted present_sync_mode must increment deserialize error count"
    );
    assert_eq!(pacing.present_sync_mode, PresentSyncMode::Auto);
    assert_eq!(pacing.base_cap, FrameRateCap::Fixed(120));
    assert!(!pacing.low_latency_interaction);
    assert_eq!(
        pacing.interactive_cap,
        InteractiveFrameRateCap::FollowInputWithCap(240)
    );
    assert_eq!(pacing.interactive_tail_ms, 300);
    assert_eq!(pacing.unfocused_idle_fps, Some(15));
    assert_eq!(pacing.idle_grace_ms, 800);
    assert!(!pacing.suspend_when_occluded);
    assert!(!pacing.suspend_when_minimized);

    // 2. _ui_appearance 单字段类型错误时保留其余合法扩展字段并递增诊断计数。
    let _ = store.set_namespace(
        UI_APPEARANCE_EXT_NAMESPACE,
        &json!({
            "surface_style_flat": true,
            "accent_brand": "NotABrand",
            "corner_preset": "XiaomiAlive"
        }),
    );
    let before_app = settings_deserialize_error_count();
    assert_eq!(store_surface_style(&store), SurfaceStyle::Flat);
    assert_eq!(
        store_corner_settings(&store).preset,
        CornerPreset::XiaomiAlive
    );
    assert!(
        settings_deserialize_error_count() > before_app,
        "corrupted accent_brand must increment deserialize error count"
    );

    // 3. _ui_background 单字段类型错误时保留 fit_span 并递增诊断计数。
    let _ = store.set_namespace(
        UI_BACKGROUND_EXT_NAMESPACE,
        &json!({
            "fit_span": true,
            "slideshow_shuffle": "wrong_type"
        }),
    );
    let before_bg = settings_deserialize_error_count();
    let bg = store_background_settings(&store);
    assert_eq!(bg.fit, BackgroundFit::Span);
    assert!(!bg.slideshow_shuffle);
    assert!(
        settings_deserialize_error_count() > before_bg,
        "corrupted slideshow_shuffle must increment deserialize error count"
    );

    // 4. _ui_prompts 单字段类型错误时保留另一字段并递增诊断计数。
    let _ = store.set_namespace(
        UI_PROMPTS_EXT_NAMESPACE,
        &json!({
            "loading_min_visible_ms": "not_a_number",
            "loading_delay_explicit": true
        }),
    );
    let before_prompts = settings_deserialize_error_count();
    let lf = store_loading_feedback(&store);
    assert!(lf.min_visible_ms > 0);
    assert!(
        settings_deserialize_error_count() > before_prompts,
        "corrupted loading_min_visible_ms must increment deserialize error count"
    );
}

#[test]
fn all_builtin_typed_setters_round_trip_cleanly() {
    reset_settings_deserialize_error_count();
    let mut store = SettingsStore::new();

    // Appearance
    store_set_theme_preference(&mut store, ThemePreference::HighContrast);
    assert_eq!(
        store_theme_preference(&store),
        ThemePreference::HighContrast
    );

    store_set_surface_style(&mut store, SurfaceStyle::Flat);
    assert_eq!(store_surface_style(&store), SurfaceStyle::Flat);

    store_set_accent_mode(&mut store, AccentMode::Brand(AccentBrand::Emerald));
    assert_eq!(
        store_accent_mode(&store),
        AccentMode::Brand(AccentBrand::Emerald)
    );

    store_set_backdrop_preference(&mut store, BackdropPreference::Acrylic);
    assert_eq!(
        store_backdrop_preference(&store),
        BackdropPreference::Acrylic
    );

    store_set_backdrop_strength(&mut store, 0.72);
    assert!((store_effective_backdrop_strength(&store) - 0.72).abs() < 1e-5);

    store_set_title_bar_accent(&mut store, true);
    assert!(store_title_bar_accent(&store));

    let corner = CornerSettings {
        preset: CornerPreset::XiaomiAlive,
        radius_scale: CornerRadiusScale::Generous,
        custom_n: 3.2,
    };
    store_set_corner_settings(&mut store, corner);
    let read_corner = store_corner_settings(&store);
    assert_eq!(read_corner.preset, CornerPreset::XiaomiAlive);
    assert_eq!(read_corner.radius_scale, CornerRadiusScale::Generous);
    assert!((read_corner.custom_n - 3.2).abs() < 1e-5);

    let outline = OutlineFocusSettings {
        primary_width: 2.5,
        outset_gap: 1.5,
        focus_visual_policy: FocusVisualPolicy::Always,
    };
    store_set_outline_focus_settings(&mut store, outline);
    let read_outline = store_outline_focus_settings(&store);
    assert!((read_outline.primary_width - 2.5).abs() < 1e-5);
    assert!((read_outline.outset_gap - 1.5).abs() < 1e-5);
    assert_eq!(read_outline.focus_visual_policy, FocusVisualPolicy::Always);

    let tab_sizing = TabSizingSettings {
        mode: TabWidthModePreference::Fixed,
        fixed_width: 180.0,
        min_width: 100.0,
        max_width: 260.0,
    };
    store_set_tab_sizing(&mut store, tab_sizing);
    let read_tab = store_tab_sizing(&store);
    assert_eq!(read_tab.mode, TabWidthModePreference::Fixed);
    assert!((read_tab.fixed_width - 180.0).abs() < 1e-5);

    let mut motion = MotionSettings {
        enabled: true,
        animation_speed: 1.5,
        reduced_motion: ReducedMotionMode::AlwaysOff,
        ..MotionSettings::default()
    };
    motion.categories.set(
        MotionCategory::Scrolling,
        MotionCategorySettings {
            enabled: true,
            speed_scale: Some(0.5),
        },
    );
    store_set_motion_settings(&mut store, &motion);
    let read_motion = store_motion_settings(&store);
    assert_eq!(read_motion.reduced_motion, ReducedMotionMode::AlwaysOff);
    assert_eq!(read_motion.categories.scrolling.speed_scale, Some(0.5));

    // Background（含 Span、blur 归一化钳制、scrim 与 slideshow_interval 显式写回）
    let bg = BackgroundSettings {
        mode: BackgroundMode::Slideshow,
        picture_path: Some("/tmp/wall.png".to_owned()),
        recent_pictures: vec!["/tmp/wall.png".to_owned()],
        solid_color: 0x11_2233,
        slideshow_folder: Some("/tmp/walls".to_owned()),
        slideshow_interval_secs: 600,
        slideshow_shuffle: true,
        video_path: None,
        fit: BackgroundFit::Span,
        opacity: 0.85,
        scrim_strength: 0.35,
        blur_strength: 0.5,
        ..BackgroundSettings::default()
    };
    store_set_background_settings(&mut store, &bg);
    let read_bg = store_background_settings(&store);
    assert_eq!(read_bg.mode, BackgroundMode::Slideshow);
    assert_eq!(read_bg.fit, BackgroundFit::Span);
    assert_eq!(read_bg.slideshow_interval_secs, 600);
    assert!(read_bg.slideshow_shuffle);
    assert!((read_bg.scrim_strength - 0.35).abs() < 1e-5);
    assert!((read_bg.blur_strength - 0.5).abs() < 1e-5);

    // 越界模糊度（例如误传像素值 64.0）应被规范钳制至 1.0。
    let mut overflow_bg = bg;
    overflow_bg.blur_strength = 64.0;
    store_set_background_settings(&mut store, &overflow_bg);
    assert!((store_background_settings(&store).blur_strength - 1.0).abs() < 1e-5);

    // Display & Frame Pacing
    store_set_ui_scale(&mut store, 1.25);
    assert!((store_clamped_ui_scale(&store) - 1.25).abs() < 1e-5);

    let font = FontSettings {
        ui_font_family: Some("Inter".to_owned()),
        mono_font_family: Some("JetBrains Mono".to_owned()),
        font_scale: 1.1,
    };
    store_set_font_settings(&mut store, &font);
    assert_eq!(store_font_settings(&store), font);

    let pacing = FramePacingConfig {
        base_cap: FrameRateCap::Fixed(165),
        low_latency_interaction: true,
        interactive_cap: InteractiveFrameRateCap::Unlimited,
        present_sync_mode: PresentSyncMode::StrictVSync,
        unfocused_idle_fps: Some(20),
        ..FramePacingConfig::default()
    };
    store_set_frame_pacing_config(&mut store, pacing);
    assert_eq!(store_frame_pacing_config(&store), pacing);

    // Language & DateTime
    store_set_locale_tag(&mut store, "zh-CN");
    assert_eq!(store_locale_tag(&store), "zh-CN");

    let dt = DateTimeFormatSettings {
        region_policy: DateTimeRegionPolicy::FollowAppLanguage,
        date_format: DateFormatPreference::Iso8601,
        clock_format: TimeClockPreference::Hour24,
        seconds_display: TimeSecondsPreference::Show,
    };
    store_set_date_time_format_settings(&mut store, dt);
    assert_eq!(store_date_time_format_settings(&store), dt);

    // Prompts & Behavior
    store_set_devtools_policy(&mut store, unbound_settings::DevToolsPolicy::Enabled);
    assert_eq!(
        store_devtools_policy(&store),
        unbound_settings::DevToolsPolicy::Enabled
    );

    store_set_window_close_policy(
        &mut store,
        Some(PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY),
    );
    assert_eq!(
        store_window_close_policy(&store),
        Some(PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY)
    );
    store_set_window_close_policy(&mut store, Some(PROMPT_ACTION_WINDOW_CLOSE_EXIT));
    assert_eq!(
        store_window_close_policy(&store),
        Some(PROMPT_ACTION_WINDOW_CLOSE_EXIT)
    );
    store_set_window_close_policy(&mut store, None);
    assert_eq!(store_window_close_policy(&store), None);

    let lf = LoadingFeedbackSettings {
        delay_ms: 250,
        min_visible_ms: 400,
    };
    store_set_loading_feedback(&mut store, lf.clone());
    assert_eq!(store_loading_feedback(&store), lf.normalized());

    // Updates
    assert!(!store.builtin().updates.auto_download);
    store_set_update_settings(&mut store, &UpdateChannel::Preview, false, true, true);
    assert!(!store.builtin().updates.auto_check);
    assert!(store.builtin().updates.auto_download);
    assert!(store.builtin().updates.apply_on_exit);

    assert_eq!(settings_deserialize_error_count(), 0);
}

#[test]
fn declarative_select_propagates_disabled_options_and_decoder_rejects_disabled() {
    let mut store = SettingsStore::new();
    let def = SettingDefinition::new(
        "demo.render_backend",
        "demo",
        SettingValueType::String,
        Value::String("auto".to_owned()),
        CoreLocalizedText::new("Render backend").with_translation("zh-CN", "渲染后端"),
        ControlSpec::Select {
            options: vec![
                SelectOption::new(
                    "auto",
                    CoreLocalizedText::new("Auto").with_translation("zh-CN", "自动"),
                ),
                SelectOption::new(
                    "dx12",
                    CoreLocalizedText::new("DirectX 12").with_translation("zh-CN", "DX12"),
                )
                .with_disabled_reason(
                    CoreLocalizedText::new("Requires Windows 11")
                        .with_translation("zh-CN", "需要 Windows 11"),
                ),
                SelectOption::new("metal", CoreLocalizedText::new("Metal")).with_disabled(true),
            ],
        },
    )
    .with_description(
        CoreLocalizedText::new("Choose backend").with_translation("zh-CN", "选择渲染后端"),
    );
    store.register_schema_only(def.clone());

    // 1. SettingsActionDecoder 必须拒绝解码被禁用的声明式选项，放行可用项。
    let ctrl_key = declarative_control_key("demo.render_backend");
    let registry = SettingsRegistry::with_default_modules();
    let mut view_state = SettingsViewState::default();
    assert_eq!(
        SettingsActionDecoder::decode_with_locale(
            select_option_key(ctrl_key, 0),
            &store,
            &mut view_state,
            &registry,
            Locale::ZhCn,
        ),
        Some(SettingsEvent::DeclarativeValueChanged {
            key: "demo.render_backend".to_owned(),
            value: Value::String("auto".to_owned()),
        })
    );
    assert_eq!(
        SettingsActionDecoder::decode_with_locale(
            select_option_key(ctrl_key, 1),
            &store,
            &mut view_state,
            &registry,
            Locale::ZhCn,
        ),
        None,
        "disabled declarative SelectOption must not decode to a value change"
    );
    assert_eq!(
        SettingsActionDecoder::decode_with_locale(
            select_option_key(ctrl_key, 2),
            &store,
            &mut view_state,
            &registry,
            Locale::ZhCn,
        ),
        None
    );

    // 2. 声明式渲染在无头运行时中不崩溃且完整渲染 Select 控件。
    let mut rt = AppRuntime::new(
        DeclarativeSelectTestApp {
            locale: Locale::ZhCn,
            store,
            defs: vec![def],
        },
        Vec2::new(1280.0, 900.0),
    );
    let _ = rt.frame(1.0 / 60.0);
    assert!(rt.widget_rect(ctrl_key).is_some());
}

#[test]
fn builtin_pages_conditional_disabled_reasons_cover_all_five_locales() {
    for locale in [
        Locale::EnUs,
        Locale::ZhCn,
        Locale::ZhTw,
        Locale::JaJp,
        Locale::KoKr,
    ] {
        let s = SettingsStrings::for_locale(locale);
        assert!(!s.backdrop_disabled_high_contrast.is_empty());
        assert!(!s.backdrop_disabled_transparency_off.is_empty());
        assert!(!s.backdrop_disabled_unsupported_platform.is_empty());
        assert!(!s.frame_pacing_interactive_cap_disabled_reason.is_empty());
        assert!(!s.frame_pacing_immediate_unsupported_reason.is_empty());
    }

    // 1. 背景页：关闭透明/高对比度/平台不支持下渲染 SETTINGS_SELECT_BACKDROP_KEY 均无异常。
    for (transparent, supported, high_contrast) in [
        (false, true, false),
        (true, false, false),
        (true, true, true),
    ] {
        let mut store = SettingsStore::new();
        if high_contrast {
            store_set_theme_preference(&mut store, ThemePreference::HighContrast);
        }
        let mut view_state = SettingsViewState::default();
        view_state.active_module = SettingsModuleId::Builtin(BuiltinSettingsModule::Background);
        view_state.expanded_sections.insert(
            unbound_settings::BuiltinExpander::BackgroundStyle
                .section_id()
                .to_owned(),
        );
        let mut rt = AppRuntime::new(
            BuiltinPageTestApp {
                locale: Locale::ZhCn,
                store,
                view_state,
                system_transparency_enabled: transparent,
                supports_window_backdrop: supported,
                telemetry: None,
                supports_immediate_present: None,
            },
            Vec2::new(1280.0, 1200.0),
        );
        let _ = rt.frame(1.0 / 60.0);
        assert!(rt.widget_rect(SETTINGS_SELECT_BACKDROP_KEY).is_some());
    }

    // 2. 显示页：关闭 low_latency_interaction 与不支持 Immediate 时正常渲染并注册禁用提示。
    let mut store = SettingsStore::new();
    store_set_frame_pacing_config(
        &mut store,
        FramePacingConfig {
            low_latency_interaction: false,
            present_sync_mode: PresentSyncMode::LowLatencyTearing,
            ..FramePacingConfig::default()
        },
    );
    let mut view_state = SettingsViewState::default();
    view_state.active_module = SettingsModuleId::Builtin(BuiltinSettingsModule::Display);
    if !view_state.is_section_expanded("display.frame_pacing") {
        view_state.toggle_section("display.frame_pacing");
    }
    let telemetry = FramePacingTelemetry {
        display_refresh_hz: 144.0,
        effective_cap_hz: Some(144.0),
        throttle_state: RenderThrottleState::Active,
        present_sync_mode: PresentSyncMode::LowLatencyTearing,
        actual_present_mode: Some(PresentMode::Fifo),
        interactive_boost_active: false,
        measured_present_fps: 143.5,
        ..FramePacingTelemetry::default()
    };
    let mut rt = AppRuntime::new(
        BuiltinPageTestApp {
            locale: Locale::ZhCn,
            store,
            view_state,
            system_transparency_enabled: true,
            supports_window_backdrop: true,
            telemetry: Some(telemetry),
            supports_immediate_present: Some(false),
        },
        Vec2::new(1280.0, 1400.0),
    );
    let _ = rt.frame(1.0 / 60.0);
    for _ in 0..10 {
        let _ = rt.tick(0.05);
        let _ = rt.frame(0.05);
    }
    assert!(rt.widget_rect(SETTINGS_EXPANDER_FRAME_PACING_KEY).is_some());
    assert!(
        rt.widget_rect(SETTINGS_SELECT_INTERACTIVE_FRAME_CAP_KEY)
            .is_some()
    );
    assert!(
        rt.widget_rect(SETTINGS_SELECT_PRESENT_SYNC_MODE_KEY)
            .is_some()
    );
}

#[test]
fn network_download_concurrency_defaults_and_serde_roundtrip() {
    use unbound_settings::{
        DownloadConcurrencyMode, NetworkSettingsState, SETTINGS_SELECT_DOWNLOAD_MODE_KEY,
        SETTINGS_SELECT_DOWNLOAD_THREADS_KEY, store_sync_network_section,
    };
    use unbound_settings_core::{BuiltinModuleId, NetworkSection};

    // 1. Default values and struct-level serde defaults resolve to Adaptive / 1 / 0.
    assert_eq!(
        DownloadConcurrencyMode::default(),
        DownloadConcurrencyMode::Adaptive
    );

    let default_section: NetworkSection =
        serde_json::from_value(json!({ "timeout_secs": 45 })).expect("default NetworkSection");
    assert_eq!(
        default_section.download_concurrency_mode,
        DownloadConcurrencyMode::Adaptive
    );
    assert_eq!(default_section.download_manual_threads, 1);
    assert_eq!(default_section.download_adaptive_max_threads, 0);

    let default_state: NetworkSettingsState =
        serde_json::from_value(json!({})).expect("default NetworkSettingsState");
    assert_eq!(
        default_state.download_concurrency_mode,
        DownloadConcurrencyMode::Adaptive
    );
    assert_eq!(default_state.download_manual_threads, 1);
    assert_eq!(default_state.download_adaptive_max_threads, 0);

    // 2. Manual mode serde roundtrip.
    let manual_section = NetworkSection {
        download_concurrency_mode: DownloadConcurrencyMode::Manual,
        download_manual_threads: 8,
        download_adaptive_max_threads: 0,
        ..NetworkSection::default()
    };
    let manual_json = serde_json::to_value(&manual_section).expect("serialize manual");
    assert_eq!(manual_json["download_concurrency_mode"], "manual");
    assert_eq!(manual_json["download_manual_threads"], 8);
    assert_eq!(manual_json["download_adaptive_max_threads"], 0);
    let manual_back: NetworkSection =
        serde_json::from_value(manual_json).expect("deserialize manual");
    assert_eq!(manual_back, manual_section);

    // 3. Adaptive mode serde roundtrip.
    let adaptive_state = NetworkSettingsState {
        download_concurrency_mode: DownloadConcurrencyMode::Adaptive,
        download_manual_threads: 4,
        download_adaptive_max_threads: 16,
        ..NetworkSettingsState::default()
    };
    let adaptive_json = serde_json::to_value(&adaptive_state).expect("serialize adaptive");
    assert_eq!(adaptive_json["download_concurrency_mode"], "adaptive");
    assert_eq!(adaptive_json["download_manual_threads"], 4);
    assert_eq!(adaptive_json["download_adaptive_max_threads"], 16);
    let adaptive_back: NetworkSettingsState =
        serde_json::from_value(adaptive_json).expect("deserialize adaptive");
    assert_eq!(adaptive_back, adaptive_state);

    // 4. store_sync_network_section writes normalized values.
    let mut store = SettingsStore::default();
    let draft = NetworkSettingsState {
        download_concurrency_mode: DownloadConcurrencyMode::Adaptive,
        download_manual_threads: 99,
        download_adaptive_max_threads: 1,
        ..NetworkSettingsState::default()
    };
    store_sync_network_section(&mut store, &draft);
    let _ = store.update_builtin(BuiltinModuleId::Network, |b| {
        assert_eq!(
            b.network.download_concurrency_mode,
            DownloadConcurrencyMode::Adaptive
        );
        assert_eq!(b.network.download_manual_threads, 16);
        assert_eq!(b.network.download_adaptive_max_threads, 2);
    });

    // 5. Decoder maps mode and thread dropdown selections.
    let registry = SettingsRegistry::with_default_modules();
    let mut view_state = SettingsViewState::default();
    let switch_to_adaptive = SettingsActionDecoder::decode(
        select_option_key(SETTINGS_SELECT_DOWNLOAD_MODE_KEY, 1),
        &store,
        &mut view_state,
        &registry,
    );
    match switch_to_adaptive {
        Some(SettingsEvent::NetworkSettingsDraftChanged(next)) => {
            assert_eq!(
                next.download_concurrency_mode,
                DownloadConcurrencyMode::Adaptive
            );
            assert!(next.is_dirty);
            view_state.network_draft = next;
        }
        other => panic!("unexpected event for mode switch: {other:?}"),
    }

    let select_adaptive_16 = SettingsActionDecoder::decode(
        select_option_key(SETTINGS_SELECT_DOWNLOAD_THREADS_KEY, 3),
        &store,
        &mut view_state,
        &registry,
    );
    match select_adaptive_16 {
        Some(SettingsEvent::NetworkSettingsDraftChanged(next)) => {
            assert_eq!(next.download_adaptive_max_threads, 16);
            assert!(next.is_dirty);
        }
        other => panic!("unexpected event for adaptive max select: {other:?}"),
    }

    view_state.network_draft.download_concurrency_mode = DownloadConcurrencyMode::Manual;
    let select_manual_8 = SettingsActionDecoder::decode(
        select_option_key(SETTINGS_SELECT_DOWNLOAD_THREADS_KEY, 3),
        &store,
        &mut view_state,
        &registry,
    );
    match select_manual_8 {
        Some(SettingsEvent::NetworkSettingsDraftChanged(next)) => {
            assert_eq!(next.download_manual_threads, 8);
            assert!(next.is_dirty);
        }
        other => panic!("unexpected event for manual threads select: {other:?}"),
    }
}
