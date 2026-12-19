use unbound_icons::FluentIcon;
use unbound_math::Rect;
use unbound_theme::{Locale, ThemeKind, ThemePreference};
use unbound_widgets::{
    TITLE_BAR_ACTION_ALWAYS_ON_TOP, TITLE_BAR_ACTION_LANGUAGE, TITLE_BAR_ACTION_THEME_MODE,
    TITLE_BAR_ACTION_UPDATE, TITLE_BAR_OVERFLOW_HEADER_HEIGHT, TITLE_BAR_OVERFLOW_PADDING,
    TITLE_BAR_OVERFLOW_ROW_HEIGHT, TitleBarActionItem, TitleBarActionKind, TitleBarActionsConfig,
    TitleBarActionsLabels, TitleBarActionsState, TitleBarUpdateState,
    compute_title_bar_actions_strip_layout, compute_title_bar_overflow_popover_layout,
    cycle_theme_preference_three_state, language_dropdown_height, language_dropdown_items,
    normalize_theme_preference_three_state, theme_preference_icon,
};

#[test]
fn default_config_includes_four_framework_actions_without_shield() {
    let config = TitleBarActionsConfig::default();
    assert!(config.enabled);
    let items = config.build_items(
        Locale::ZhCn,
        false,
        ThemePreference::System,
        ThemeKind::Dark,
        &TitleBarUpdateState::Idle,
    );
    assert_eq!(items.len(), 4);
    let ids: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(
        ids,
        vec![
            TITLE_BAR_ACTION_ALWAYS_ON_TOP,
            TITLE_BAR_ACTION_THEME_MODE,
            TITLE_BAR_ACTION_LANGUAGE,
            TITLE_BAR_ACTION_UPDATE,
        ]
    );
    // 默认仅置顶按钮钉住到外侧。
    assert!(items[0].pinned_by_default);
    assert!(!items[1].pinned_by_default);
    assert!(!items[2].pinned_by_default);
    assert!(!items[3].pinned_by_default);
}

#[test]
fn theme_cycle_excludes_high_contrast_and_uses_expected_icons() {
    assert_eq!(
        normalize_theme_preference_three_state(ThemePreference::HighContrast),
        ThemePreference::System
    );
    assert_eq!(
        cycle_theme_preference_three_state(ThemePreference::System),
        ThemePreference::Light
    );
    assert_eq!(
        cycle_theme_preference_three_state(ThemePreference::Light),
        ThemePreference::Dark
    );
    assert_eq!(
        cycle_theme_preference_three_state(ThemePreference::Dark),
        ThemePreference::System
    );
    assert_eq!(
        cycle_theme_preference_three_state(ThemePreference::HighContrast),
        ThemePreference::Light
    );

    assert_eq!(
        theme_preference_icon(ThemePreference::System),
        FluentIcon::Desktop
    );
    assert_eq!(
        theme_preference_icon(ThemePreference::Light),
        FluentIcon::Sun
    );
    assert_eq!(
        theme_preference_icon(ThemePreference::Dark),
        FluentIcon::Moon
    );
}

#[test]
fn language_dropdown_covers_all_locales_with_adaptive_height() {
    let items = language_dropdown_items();
    assert_eq!(items.len(), Locale::ALL.len());
    assert_eq!(items[0].label, "English");
    assert_eq!(items[1].label, Locale::ZhCn.native_name());

    let full_h = language_dropdown_height(items.len(), 600.0);
    let clamped_h = language_dropdown_height(items.len(), 120.0);
    assert!(full_h > clamped_h);
    assert!((clamped_h - 120.0).abs() < f32::EPSILON);
}

#[test]
fn pin_toggle_persistence_and_context_menu_labels() {
    let config = TitleBarActionsConfig::default();
    let items = config.build_items(
        Locale::ZhCn,
        true,
        ThemePreference::System,
        ThemeKind::Dark,
        &TitleBarUpdateState::Available {
            version: "1.2.3".to_owned(),
        },
    );
    assert!(items[3].badge_dot);

    let mut state = TitleBarActionsState::new();
    state.init_defaults_if_needed(&items);
    assert!(state.is_pinned(TITLE_BAR_ACTION_ALWAYS_ON_TOP));
    assert!(!state.is_pinned(TITLE_BAR_ACTION_THEME_MODE));
    assert_eq!(
        state.context_menu_pin_label(TITLE_BAR_ACTION_ALWAYS_ON_TOP, Locale::ZhCn),
        TitleBarActionsLabels::for_locale(Locale::ZhCn).unpin_from_title_bar
    );
    assert_eq!(
        state.context_menu_pin_label(TITLE_BAR_ACTION_THEME_MODE, Locale::ZhCn),
        TitleBarActionsLabels::for_locale(Locale::ZhCn).pin_to_title_bar
    );

    // 切换主题钉住并导出/导入验证。
    assert!(state.toggle_pin(TITLE_BAR_ACTION_THEME_MODE));
    let exported = state.export_pinned_ids();
    assert_eq!(
        exported,
        vec![
            TITLE_BAR_ACTION_ALWAYS_ON_TOP.to_owned(),
            TITLE_BAR_ACTION_THEME_MODE.to_owned(),
        ]
    );

    let mut restored = TitleBarActionsState::new();
    restored.import_pinned_ids(exported);
    assert!(restored.is_pinned(TITLE_BAR_ACTION_THEME_MODE));
    // 已导入后再次 init 不应覆盖用户选择。
    restored.init_defaults_if_needed(&items);
    assert!(restored.is_pinned(TITLE_BAR_ACTION_THEME_MODE));
}

#[test]
fn strip_and_popover_layouts_have_no_footer_and_align_right() {
    let config = TitleBarActionsConfig::default().with_extra_item(
        TitleBarActionItem::custom("app.history", FluentIcon::Refresh, "History")
            .with_pinned_by_default(false),
    );
    let items = config.build_items(
        Locale::EnUs,
        false,
        ThemePreference::System,
        ThemeKind::Dark,
        &TitleBarUpdateState::Idle,
    );
    assert_eq!(items.len(), 5);
    assert_eq!(items[4].kind, TitleBarActionKind::Custom);

    let mut state = TitleBarActionsState::new();
    state.init_defaults_if_needed(&items);

    let strip = compute_title_bar_actions_strip_layout(800.0, 0.0, 32.0, &items, &state);
    assert_eq!(strip.pinned_rects.len(), 1);
    assert_eq!(strip.pinned_rects[0].0, TITLE_BAR_ACTION_ALWAYS_ON_TOP);
    assert!(strip.pinned_rects[0].1.max().x < strip.more_button_rect.origin.x);
    assert!((strip.more_button_rect.max().x - 800.0).abs() < f32::EPSILON);

    let popover = compute_title_bar_overflow_popover_layout(strip.more_button_rect, &items, &state);
    assert_eq!(popover.rows.len(), 5);
    let expected_height = TITLE_BAR_OVERFLOW_HEADER_HEIGHT
        + TITLE_BAR_OVERFLOW_PADDING * 2.0
        + 5.0 * TITLE_BAR_OVERFLOW_ROW_HEIGHT;
    assert!((popover.bounds.height() - expected_height).abs() < f32::EPSILON);
    assert!(popover.rows[0].pinned);
    assert!(!popover.rows[1].pinned);
    assert!(popover.rows[0].pin_button_rect.origin.x > popover.rows[0].icon_rect.max().x);
    assert!(Rect::new(0.0, 0.0, 1000.0, 1000.0).contains_rect(&popover.bounds));
}
