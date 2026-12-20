// lang-allow: bilingual Chinese search index and i18n copy contract test
//! Spec #1755（ADR-0124）独立黑盒契约与回归测试：`unbound-settings` 外观「外框与焦点」面板与双语搜索。
//!
//! 仅通过 `unbound-settings` 公开 API 验证：
//! 1. 状态归约（主宽度/外扩间距超界与非有限值钳制、策略切换与 `Never -> Auto` 规范化、
//!    `Appearance` 模块级重置恢复默认且不影响其他模块、JSON 缺省兼容与同步至 `AppContext`）；
//! 2. 中英文双语搜索命中（“外框”“选框”“焦点环”“贴合间距”“outline”“focus ring”“outset gap”等）；
//! 3. 外观设置 UI 卡片在默认态与自定义态下构建与展开渲染无 panic，且呈现准确实时读数。

use unbound_app::i18n::Locale;
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
};
use unbound_input::FocusVisualPolicy;
use unbound_math::Vec2;
use unbound_settings::{
    BuiltinExpander, BuiltinSettingsModule, MigrationPipeline, NoopSettingsHooks,
    OutlineFocusSettings, SETTINGS_SELECT_FOCUS_POLICY_KEY, SETTINGS_SELECT_OUTLINE_GAP_KEY,
    SETTINGS_SELECT_OUTLINE_WIDTH_KEY, SETTINGS_SLIDER_OUTLINE_GAP_KEY,
    SETTINGS_SLIDER_OUTLINE_WIDTH_KEY, SettingsEvent, SettingsModuleId, SettingsRegistry,
    SettingsSearchIndex, SettingsStore, SettingsViewConfig, SettingsViewState, apply_event,
    apply_settings_to_context, render_settings_view, store_outline_focus_settings,
};

struct OutlineSettingsTestApp {
    locale: Locale,
    state: Option<SettingsStore>,
    view_state: SettingsViewState,
}

impl Application for OutlineSettingsTestApp {
    type State = (SettingsStore, SettingsViewState, SettingsRegistry);

    fn init(&mut self, _: &mut AppContext) -> Self::State {
        (
            self.state.take().unwrap_or_default(),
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
        let cfg = SettingsViewConfig::new(self.locale);
        let mut vs = state.1.clone();
        let mut hooks = NoopSettingsHooks;
        render_settings_view(
            ui,
            0x1755_0001,
            &cfg,
            &state.0,
            &mut vs,
            &state.2,
            &mut hooks,
        );
    }
}

fn render_outline_settings(
    locale: Locale,
    state: SettingsStore,
    custom_sliders_active: bool,
) -> AppRuntime<OutlineSettingsTestApp> {
    let mut view_state = SettingsViewState::default();
    view_state.active_module = SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance);
    view_state.outline_primary_width_custom_active = custom_sliders_active;
    view_state.outline_outset_gap_custom_active = custom_sliders_active;
    view_state
        .expanded_sections
        .insert(BuiltinExpander::OutlineFocus.section_id().to_owned());

    let mut rt = AppRuntime::new(
        OutlineSettingsTestApp {
            locale,
            state: Some(state),
            view_state,
        },
        Vec2::new(1280.0, 1400.0),
    );
    let _ = rt.frame(1.0 / 60.0);
    for _ in 0..20 {
        let _ = rt.tick(0.05);
        let _ = rt.frame(0.05);
    }
    rt
}

fn collect_semantic_texts(rt: &AppRuntime<OutlineSettingsTestApp>) -> Vec<String> {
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
fn outline_focus_reduction_clamps_bounds_switches_policy_resets_module_and_syncs_context() {
    let mut state = SettingsStore::default();
    let mut vs = SettingsViewState::default();
    vs.network_draft.proxy.timeout_secs = 42;

    // 1. 合法区间内归约。
    apply_event(
        &mut state,
        &mut vs,
        &SettingsEvent::OutlinePrimaryWidthChanged(3.0),
    );
    apply_event(
        &mut state,
        &mut vs,
        &SettingsEvent::OutlineOutsetGapChanged(2.0),
    );
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::FocusVisualPolicyChanged(FocusVisualPolicy::Always),
    );
    assert_eq!(store_outline_focus_settings(&state).primary_width, 3.0);
    assert_eq!(store_outline_focus_settings(&state).outset_gap, 2.0);
    assert_eq!(
        store_outline_focus_settings(&state).focus_visual_policy,
        FocusVisualPolicy::Always
    );

    // 2. 超界与非有限值钳制/回退。
    for (input, expected) in [
        (0.2_f32, 1.0_f32),
        (9.0, 4.0),
        (f32::NAN, 1.0),
        (f32::NEG_INFINITY, 1.0),
    ] {
        apply_event(
            &mut state,
            &mut SettingsViewState::default(),
            &SettingsEvent::OutlinePrimaryWidthChanged(input),
        );
        assert_eq!(store_outline_focus_settings(&state).primary_width, expected);
    }
    for (input, expected) in [
        (-1.5_f32, 0.0_f32),
        (9.5, 4.0),
        (f32::INFINITY, 0.0),
        (f32::NAN, 0.0),
    ] {
        apply_event(
            &mut state,
            &mut vs,
            &SettingsEvent::OutlineOutsetGapChanged(input),
        );
        assert_eq!(store_outline_focus_settings(&state).outset_gap, expected);
    }

    // 3. 焦点显示策略切换与 Never -> Auto 规范化。
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::FocusVisualPolicyChanged(FocusVisualPolicy::Never),
    );
    assert_eq!(
        store_outline_focus_settings(&state).focus_visual_policy,
        FocusVisualPolicy::Auto
    );
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::FocusVisualPolicyChanged(FocusVisualPolicy::Always),
    );
    assert_eq!(
        store_outline_focus_settings(&state).focus_visual_policy,
        FocusVisualPolicy::Always
    );

    // 4. 同步至 AppContext 后 ThemeState 度量与策略严格一致。
    apply_event(
        &mut state,
        &mut vs,
        &SettingsEvent::OutlinePrimaryWidthChanged(4.0),
    );
    apply_event(
        &mut state,
        &mut vs,
        &SettingsEvent::OutlineOutsetGapChanged(2.0),
    );
    let mut ctx = AppContext::new(Vec2::new(1280.0, 800.0));
    apply_settings_to_context(&state, &mut ctx, false, None);
    let metrics = ctx.outline_metrics();
    assert_eq!(metrics.selection_outline_width, 4.0);
    assert_eq!(metrics.light_focus_outline_width, 3.0);
    assert_eq!(metrics.outset_gap, 2.0);
    assert_eq!(metrics.focus_ring_outer_width, 4.0);
    assert_eq!(metrics.focus_ring_inner_width, 2.0);
    assert_eq!(ctx.focus_visual_policy(), FocusVisualPolicy::Always);

    // 5. Appearance 模块重置必须恢复 outline_focus 默认值，且不影响 Network 模块。
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::ResetRequested(Some(BuiltinSettingsModule::Appearance)),
    );
    assert_eq!(
        store_outline_focus_settings(&state),
        OutlineFocusSettings::default()
    );
    assert_eq!(vs.network_draft.proxy.timeout_secs, 42);

    // 6. 旧版 JSON 缺省反序列化向后兼容。
    let legacy = SettingsStore::from_json_value_with_migrations(
        serde_json::json!({}),
        &MigrationPipeline::new(unbound_settings_core::CURRENT_SCHEMA_VERSION),
    )
    .expect("legacy empty json")
    .store;
    assert_eq!(
        store_outline_focus_settings(&legacy),
        OutlineFocusSettings::default()
    );
}

#[test]
fn outline_focus_bilingual_search_hits_chinese_and_english_terms() {
    let registry = SettingsRegistry::with_default_modules();
    let cases = [
        ("外框", Locale::ZhCn, "appearance.outline_primary_width"),
        ("选框", Locale::ZhCn, "appearance.outline_primary_width"),
        ("焦点环", Locale::ZhCn, "appearance.focus_visual_policy"),
        ("贴合间距", Locale::ZhCn, "appearance.outline_outset_gap"),
        ("外扩间距", Locale::ZhCn, "appearance.outline_outset_gap"),
        ("外框宽度", Locale::ZhCn, "appearance.outline_primary_width"),
        ("轻焦点", Locale::ZhCn, "appearance.outline_primary_width"),
        ("outline", Locale::EnUs, "appearance.outline_primary_width"),
        ("focus ring", Locale::EnUs, "appearance.focus_visual_policy"),
        ("outset gap", Locale::EnUs, "appearance.outline_outset_gap"),
        (
            "focus policy",
            Locale::EnUs,
            "appearance.focus_visual_policy",
        ),
        (
            "selection outline",
            Locale::EnUs,
            "appearance.outline_primary_width",
        ),
    ];

    for (query, locale, expected_id) in cases {
        let hits = SettingsSearchIndex::search(&registry, query, locale, 12);
        assert!(
            hits.iter().any(|h| {
                h.module_id == SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance)
                    && h.item_id == expected_id
            }),
            "query '{query}' ({locale:?}) must hit '{expected_id}', got: {hits:?}"
        );
    }
}

#[test]
fn outline_focus_card_builds_independently_and_displays_live_readouts_without_panic() {
    // 1. 默认预设态：3 个独立下拉挂载，自定义滑条默认收起。
    for locale in [Locale::ZhCn, Locale::EnUs] {
        let rt_preset = render_outline_settings(locale, SettingsStore::default(), false);
        assert!(
            rt_preset
                .widget_rect(SETTINGS_SELECT_OUTLINE_WIDTH_KEY)
                .is_some_and(|r| r.size.x > 0.0 && r.size.y > 0.0),
            "outline width dropdown must render ({locale:?})"
        );
        assert!(
            rt_preset
                .widget_rect(SETTINGS_SELECT_OUTLINE_GAP_KEY)
                .is_some_and(|r| r.size.x > 0.0 && r.size.y > 0.0),
            "outline gap dropdown must render ({locale:?})"
        );
        assert!(
            rt_preset
                .widget_rect(SETTINGS_SELECT_FOCUS_POLICY_KEY)
                .is_some_and(|r| r.size.x > 0.0 && r.size.y > 0.0),
            "focus policy dropdown must render ({locale:?})"
        );
        assert!(
            rt_preset
                .widget_rect(SETTINGS_SLIDER_OUTLINE_WIDTH_KEY)
                .is_none(),
            "width slider must be hidden on default preset ({locale:?})"
        );
        assert!(
            rt_preset
                .widget_rect(SETTINGS_SLIDER_OUTLINE_GAP_KEY)
                .is_none(),
            "gap slider must be hidden on default preset ({locale:?})"
        );
    }

    // 2. 粘性自定义态（1.0px / 0.0px / Auto）：两滑条展开，读数包含 1.00px、0.75px、1.00 / 0.50px、0.00px。
    for locale in [Locale::ZhCn, Locale::EnUs] {
        let rt = render_outline_settings(locale, SettingsStore::default(), true);
        assert!(
            rt.widget_rect(SETTINGS_SLIDER_OUTLINE_WIDTH_KEY).is_some(),
            "width slider must mount when sticky custom is active ({locale:?})"
        );
        assert!(
            rt.widget_rect(SETTINGS_SLIDER_OUTLINE_GAP_KEY).is_some(),
            "gap slider must mount when sticky custom is active ({locale:?})"
        );

        let texts = collect_semantic_texts(&rt);
        let joined = texts.join(" | ");
        assert!(
            joined.contains("1.00px")
                && joined.contains("0.75px")
                && joined.contains("1.00 / 0.50px"),
            "default width live readout missing ({locale:?}): {joined}"
        );
        assert!(
            joined.contains("0.00px"),
            "default gap live readout missing ({locale:?}): {joined}"
        );
    }

    // 3. 非预设值态（2.25px / 1.50px / Always）：即使粘性标志为 false，滑条也必须自动展开并展示实时读数。
    let mut custom = SettingsStore::default();
    let mut custom_vs = SettingsViewState::default();
    apply_event(
        &mut custom,
        &mut custom_vs,
        &SettingsEvent::OutlinePrimaryWidthChanged(2.25),
    );
    apply_event(
        &mut custom,
        &mut custom_vs,
        &SettingsEvent::OutlineOutsetGapChanged(1.5),
    );
    apply_event(
        &mut custom,
        &mut SettingsViewState::default(),
        &SettingsEvent::FocusVisualPolicyChanged(FocusVisualPolicy::Always),
    );

    for locale in [Locale::ZhCn, Locale::EnUs] {
        let cloned_custom = SettingsStore::from_json_value_with_migrations(
            custom.to_json_value().expect("json"),
            &MigrationPipeline::new(unbound_settings_core::CURRENT_SCHEMA_VERSION),
        )
        .expect("clone")
        .store;
        let rt = render_outline_settings(locale, cloned_custom, false);
        assert!(
            rt.widget_rect(SETTINGS_SLIDER_OUTLINE_WIDTH_KEY).is_some(),
            "width slider must auto-expand for non-preset value ({locale:?})"
        );
        assert!(
            rt.widget_rect(SETTINGS_SLIDER_OUTLINE_GAP_KEY).is_some(),
            "gap slider must auto-expand for non-preset value ({locale:?})"
        );
        let texts = collect_semantic_texts(&rt);
        let joined = texts.join(" | ");
        assert!(
            joined.contains("2.25px") && joined.contains("1.50px"),
            "non-preset live readout missing ({locale:?}): {joined}"
        );
    }
}
