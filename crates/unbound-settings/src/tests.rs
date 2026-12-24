//! lang-allow: 双语设置搜索与本地化单元测试
//! 模块化设置系统核心引擎单元测试。

use crate::{NoopSettingsHooks, SettingsViewConfig};
use unbound_icons::FluentIcon;
use unbound_math::color::Color;
use unbound_theme::{
    AccentBrand, BackgroundFit, BackgroundMode, BackgroundSettings, FontSettings, MAX_APP_ZOOM,
    MIN_APP_ZOOM, MotionSettings, ReducedMotionMode, SurfaceStyle, ThemeKind, ThemePreference,
};
use unbound_widgets::{PersistKey, ScrollPersistence};

use unbound_app::i18n::Locale;

use unbound_app::prompt_decisions::{PROMPT_ID_WINDOW_CLOSE, PromptDecisionStore};

use super::event::reset_builtin_module;
use super::state::*;
use super::{
    BuiltinModuleId, BuiltinSettingsModule, LocaleOption, LocalizedText, MigrationPipeline,
    NAV_SCROLL_PERSIST_KEY, SettingsEvent, SettingsItemMeta, SettingsModuleDescriptor,
    SettingsModuleId, SettingsModuleKind, SettingsModulePlacement, SettingsRegistry,
    SettingsSearchIndex, SettingsStore, SettingsStrings, SettingsViewState, apply_event,
};

fn clone_store_for_test(store: &SettingsStore) -> SettingsStore {
    let val = store.to_json_value().expect("store json");
    SettingsStore::from_json_value_with_migrations(
        val,
        &MigrationPipeline::new(unbound_settings_core::CURRENT_SCHEMA_VERSION),
    )
    .expect("clone store")
    .store
}

#[test]
fn default_registry_mounts_all_seven_builtin_modules_and_locales() {
    let registry = SettingsRegistry::with_default_modules();
    assert!(registry.search_enabled());
    assert_eq!(registry.modules().len(), 15);

    let ids: Vec<SettingsModuleId> = registry.modules().iter().map(|m| m.id.clone()).collect();
    assert_eq!(
        ids,
        BuiltinSettingsModule::ALL
            .into_iter()
            .map(SettingsModuleId::Builtin)
            .collect::<Vec<_>>()
    );

    for module in registry.modules() {
        assert!(!module.items.is_empty());
        assert_eq!(module.placement, SettingsModulePlacement::Primary);
        for locale in Locale::ALL {
            assert!(!module.title_for(locale).is_empty());
            assert!(!module.description_for(locale).is_empty());
        }
    }

    let locales = registry.locales();
    assert_eq!(locales.len(), 3);
    assert_eq!(locales[0].tag, unbound_app::i18n::AUTO_LOCALE_TAG);
    assert_eq!(locales[1].tag, "en-US");
    assert_eq!(locales[2].tag, "zh-CN");
}

#[test]
fn registry_supports_trimming_custom_modules_reordering_and_extra_items() {
    let mut registry = SettingsRegistry::with_default_modules();

    // 裁剪内置模块（支持按枚举与按字符串 ID）。
    registry
        .without_module(BuiltinSettingsModule::Display)
        .without_module("background");
    assert_eq!(registry.modules().len(), 13);
    assert!(
        registry
            .find_module(&SettingsModuleId::Builtin(BuiltinSettingsModule::Display))
            .is_none()
    );
    assert!(
        registry
            .find_module(&SettingsModuleId::Builtin(
                BuiltinSettingsModule::Background
            ))
            .is_none()
    );

    // 注册自定义业务模块并插入到指定位置。
    let custom_id = SettingsModuleId::from("custom_keybindings");
    let custom_desc = SettingsModuleDescriptor::new(
        custom_id.clone(),
        LocalizedText::new("Custom Keybindings").with_translation("zh-CN", "自定义键位"),
        LocalizedText::new("Customize keyboard bindings")
            .with_translation("zh-CN", "自定义键盘快捷键绑定"),
        FluentIcon::Keyboard,
    )
    .with_items(vec![SettingsItemMeta {
        item_id: "custom_keybindings.keymap".to_owned(),
        module_id: custom_id.clone(),
        subpage_id: None,
        title: LocalizedText::new("Keymap preset").with_translation("zh-CN", "键位预设"),
        description: LocalizedText::new("Switch between standard and studio keymaps")
            .with_translation("zh-CN", "在标准与专业键位方案间切换"),
        keywords: vec![
            "hotkey".to_owned(),
            "keymap".to_owned(),
            "快捷键".to_owned(),
        ],
    }]);
    // insert_module_at 与 reorder_modules 仅在 App 区内生效，不跨区移动内置模块。
    registry.insert_module_at(1, custom_desc);
    assert_eq!(
        registry.zone_of(&custom_id),
        Some(crate::SettingsSidebarZone::App)
    );
    assert_eq!(registry.modules()[5].id, custom_id);

    // 尝试将内置模块放入 reorder_modules 不会改变 Experience / System 权威顺序。
    registry.reorder_modules(&[
        SettingsModuleId::Builtin(BuiltinSettingsModule::Language),
        custom_id.clone(),
    ]);
    let reordered_ids: Vec<&str> = registry.modules().iter().map(|m| m.id.id_str()).collect();
    assert_eq!(
        reordered_ids,
        vec![
            "appearance",
            "language",
            "workspace",
            "input_and_search",
            "shortcuts",
            "custom_keybindings",
            "network",
            "prompts_and_behavior",
            "storage",
            "diagnostics",
            "mcp",
            "system_and_permissions",
            "installation",
            "updates"
        ]
    );

    // 向内置模块注入额外设置行插槽并纳入全局搜索。
    registry.register_extra_items(
        BuiltinSettingsModule::Appearance,
        vec![SettingsItemMeta {
            item_id: "appearance.compact_density".to_owned(),
            module_id: SettingsModuleId::Custom("ignored_and_normalized".to_owned()),
            subpage_id: Some("density".to_owned()),
            title: LocalizedText::new("Compact density").with_translation("zh-CN", "紧凑布局密度"),
            description: LocalizedText::new("Tighten padding for data-heavy panels")
                .with_translation("zh-CN", "收紧数据密集型面板的内边距"),
            keywords: vec!["compact".to_owned(), "紧凑".to_owned()],
        }],
    );

    let hits = SettingsSearchIndex::search(&registry, "compact", Locale::EnUs, 5);
    assert!(!hits.is_empty());
    assert_eq!(hits[0].item_id, "appearance.compact_density");
    assert_eq!(
        hits[0].module_id,
        SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance)
    );
    assert_eq!(hits[0].subpage_id.as_deref(), Some("density"));

    // 替换自定义语种列表（不局限于中英双语）。
    registry.set_locales(vec![
        LocaleOption::new("en-US", "English", "English"),
        LocaleOption::new("ja-JP", "日本語", "Japanese"),
        LocaleOption::new("de-DE", "Deutsch", "German"),
    ]);
    assert_eq!(registry.locales().len(), 3);
    assert_eq!(registry.locales()[1].tag, "ja-JP");
}

#[test]
fn bilingual_search_matches_english_and_chinese_keywords_and_sorts_by_score() {
    let mut registry = SettingsRegistry::with_default_modules();

    // 无论界面是英文还是中文，搜 "mica" 与 "云母" 均能命中后景材质设置项。
    let en_mica = SettingsSearchIndex::search(&registry, "mica", Locale::EnUs, 10);
    assert!(!en_mica.is_empty());
    assert_eq!(en_mica[0].item_id, "appearance.backdrop");
    assert_eq!(en_mica[0].title, "Window backdrop material");

    let zh_mica = SettingsSearchIndex::search(&registry, "mica", Locale::ZhCn, 10);
    assert!(!zh_mica.is_empty());
    assert_eq!(zh_mica[0].item_id, "appearance.backdrop");
    assert_eq!(zh_mica[0].title, "窗口后景材质");

    let en_yunmu = SettingsSearchIndex::search(&registry, "云母", Locale::EnUs, 10);
    assert!(!en_yunmu.is_empty());
    assert_eq!(en_yunmu[0].item_id, "appearance.backdrop");

    // 多词空格分词 AND 匹配：同时包含 "accent" 与 "title" 应优先命中标题栏强调色。
    let multi = SettingsSearchIndex::search(&registry, "ACCENT title", Locale::EnUs, 10);
    assert!(!multi.is_empty());
    assert_eq!(multi[0].item_id, "appearance.title_bar_accent");

    // 精确标题匹配得分应高于仅描述/关键词命中的结果。
    let theme_hits = SettingsSearchIndex::search(&registry, "app theme", Locale::EnUs, 10);
    assert!(!theme_hits.is_empty());
    assert_eq!(theme_hits[0].item_id, "appearance.theme");
    if theme_hits.len() > 1 {
        assert!(theme_hits[0].score >= theme_hits[1].score);
    }

    // 空白查询与关闭搜索开关均应返回空集。
    assert!(SettingsSearchIndex::search(&registry, "   ", Locale::EnUs, 10).is_empty());
    registry.set_search_enabled(false);
    assert!(SettingsSearchIndex::search(&registry, "mica", Locale::EnUs, 10).is_empty());
}

#[test]
fn state_theme_resolution_accent_recent_colors_and_event_reducer() {
    let mut state = SettingsStore::default();
    assert_eq!(store_effective_theme_kind(&state, false), ThemeKind::Light);
    assert_eq!(store_effective_theme_kind(&state, true), ThemeKind::Dark);

    // 系统强调色回退与自定义/品牌模式解析。
    assert_eq!(
        store_resolve_accent_color(&state, None),
        Color::from_hex(DEFAULT_FALLBACK_ACCENT_RGB)
    );
    let os_accent = Color::from_hex(0x10_7C10);
    assert_eq!(
        store_resolve_accent_color(&state, Some(os_accent)),
        os_accent
    );

    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::ThemeChanged(ThemePreference::Dark),
    );
    assert_eq!(store_effective_theme_kind(&state, false), ThemeKind::Dark);

    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::SurfaceStyleChanged(SurfaceStyle::Translucent),
    );
    assert_eq!(store_surface_style(&state), SurfaceStyle::Translucent);

    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::BackdropChanged(BackdropPreference::Acrylic),
    );
    assert_eq!(
        store_backdrop_preference(&state),
        BackdropPreference::Acrylic
    );

    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::ShowAccentOnTitleBarChanged(true),
    );
    assert!(state.builtin().appearance.title_bar_accent);

    // 品牌强调色解析。
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::AccentModeChanged(AccentMode::Brand(AccentBrand::Emerald)),
    );
    assert_eq!(
        store_resolve_accent_color(&state, Some(os_accent)),
        AccentBrand::Emerald.light_ramp().0
    );

    // 自定义强调色写入并自动记录最近 6 色（去重前置 + 截断）。
    for idx in 0..8u32 {
        let rgb = 0x10_0000 + idx;
        apply_event(
            &mut state,
            &mut SettingsViewState::default(),
            &SettingsEvent::AccentModeChanged(AccentMode::Custom(rgb)),
        );
    }
    assert_eq!(
        state.builtin().appearance.recent_accent_colors.len(),
        MAX_RECENT_ACCENT_COLORS
    );
    assert_eq!(
        state.builtin().appearance.recent_accent_colors[0],
        0x10_0007
    );
    assert_eq!(
        store_resolve_accent_color(&state, None),
        Color::from_hex(0x10_0007)
    );

    // 重复色应提至首位且不增加数量。
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::AccentModeChanged(AccentMode::Custom(0xFF10_0004)),
    );
    assert_eq!(
        state.builtin().appearance.recent_accent_colors.len(),
        MAX_RECENT_ACCENT_COLORS
    );
    assert_eq!(
        state.builtin().appearance.recent_accent_colors[0],
        0x10_0004
    );

    // UI 缩放夹紧（0.5..=3.0）与非有限值兜底。
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::UiScaleChanged(9.5),
    );
    assert!((store_clamped_ui_scale(&state) - MAX_APP_ZOOM).abs() < 1e-6);
    assert!((store_clamped_ui_scale(&state) - 3.5).abs() < 1e-6);
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::UiScaleChanged(0.25),
    );
    assert!((store_clamped_ui_scale(&state) - MIN_APP_ZOOM).abs() < 1e-6);
    assert!((store_clamped_ui_scale(&state) - 1.0).abs() < 1e-6);
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::UiScaleChanged(0.5),
    );
    assert!((store_clamped_ui_scale(&state) - 1.0).abs() < 1e-6);
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::UiScaleChanged(2.5),
    );
    assert!((store_clamped_ui_scale(&state) - 2.5).abs() < 1e-6);
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::UiScaleChanged(3.0),
    );
    assert!((store_clamped_ui_scale(&state) - 3.0).abs() < 1e-6);
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::UiScaleChanged(f32::NAN),
    );
    assert!((store_clamped_ui_scale(&state) - 1.0).abs() < 1e-6);

    // 语言与动效事件归约。
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::LocaleChanged("zh-CN".to_owned()),
    );
    assert_eq!(state.builtin().language.locale, "zh-CN");
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::LocaleChanged("   ".to_owned()),
    );
    assert_eq!(state.builtin().language.locale, "zh-CN");

    let mut custom_motion = MotionSettings {
        animation_speed: 1.5,
        reduced_motion: ReducedMotionMode::AlwaysOff,
        ..MotionSettings::default()
    };
    custom_motion.categories.scrolling.enabled = false;
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::MotionChanged(custom_motion.clone()),
    );
    assert_eq!(store_motion_settings(&state), custom_motion);

    // 单模块重置只影响目标模块（Animations 已收口至 Appearance，重置 Appearance 会同步恢复默认动效）。
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::ResetRequested(Some(BuiltinSettingsModule::Appearance)),
    );
    assert_eq!(store_theme_preference(&state), ThemePreference::System);
    assert_eq!(store_accent_mode(&state), AccentMode::System);
    assert_eq!(state.builtin().language.locale, "zh-CN");
    assert_eq!(store_motion_settings(&state), MotionSettings::default());

    // 切回跟随系统（"auto"）必须原样透传保存。
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::LocaleChanged(unbound_app::i18n::AUTO_LOCALE_TAG.to_owned()),
    );
    assert_eq!(
        state.builtin().language.locale,
        unbound_app::i18n::AUTO_LOCALE_TAG
    );

    // 全量重置恢复出厂默认（语言默认为 "auto"）。
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::ResetRequested(None),
    );
    assert_eq!(store_theme_preference(&state), ThemePreference::System);
    assert_eq!(store_clamped_ui_scale(&state), 1.0);
    assert_eq!(
        state.builtin().language.locale,
        unbound_app::i18n::AUTO_LOCALE_TAG
    );
}

#[test]
fn language_settings_defaults_to_auto_with_follow_system_option_and_five_locale_strings() {
    let default_store = SettingsStore::default();
    assert_eq!(
        default_store.builtin().language.locale,
        unbound_app::i18n::AUTO_LOCALE_TAG
    );

    let locales = LocaleOption::default_locales();
    assert!(!locales.is_empty());
    assert_eq!(locales[0].tag, unbound_app::i18n::AUTO_LOCALE_TAG);
    assert!(!locales[0].native_name.is_empty());
    assert_eq!(locales[0].english_name, "Follow System");

    for locale in Locale::ALL {
        let strings = SettingsStrings::for_locale(locale);
        assert!(
            !strings.language_follow_system.trim().is_empty(),
            "language_follow_system must not be empty for {locale:?}"
        );
    }
}

#[test]
fn settings_state_round_trips_json_across_all_accent_modes() {
    let mut store = SettingsStore::new();
    let mut vs = SettingsViewState::default();
    apply_event(
        &mut store,
        &mut vs,
        &SettingsEvent::ThemeChanged(ThemePreference::HighContrast),
    );
    apply_event(
        &mut store,
        &mut vs,
        &SettingsEvent::SurfaceStyleChanged(SurfaceStyle::Flat),
    );
    apply_event(
        &mut store,
        &mut vs,
        &SettingsEvent::AccentModeChanged(AccentMode::Custom(0x00_78D4)),
    );
    apply_event(
        &mut store,
        &mut vs,
        &SettingsEvent::AccentModeChanged(AccentMode::Custom(0xE8_1123)),
    );
    apply_event(
        &mut store,
        &mut vs,
        &SettingsEvent::AccentModeChanged(AccentMode::Brand(AccentBrand::Violet)),
    );
    apply_event(
        &mut store,
        &mut vs,
        &SettingsEvent::BackdropChanged(BackdropPreference::Tabbed),
    );
    apply_event(
        &mut store,
        &mut vs,
        &SettingsEvent::BackdropStrengthChanged(0.65),
    );
    apply_event(
        &mut store,
        &mut vs,
        &SettingsEvent::ShowAccentOnTitleBarChanged(true),
    );
    apply_event(
        &mut store,
        &mut vs,
        &SettingsEvent::BackgroundChanged(BackgroundSettings {
            mode: BackgroundMode::Picture,
            picture_path: Some("wallpapers/sunset.png".to_owned()),
            video_path: None,
            recent_pictures: vec!["wallpapers/sunset.png".to_owned()],
            solid_color: 0x1F_3A5F,
            slideshow_folder: Some("wallpapers".to_owned()),
            slideshow_interval_secs: 900,
            slideshow_shuffle: true,
            fit: BackgroundFit::Fit,
            opacity: 0.9,
            scrim_strength: 0.65,
            blur_strength: 0.25,
            ..BackgroundSettings::default()
        }),
    );
    apply_event(&mut store, &mut vs, &SettingsEvent::UiScaleChanged(1.25));
    apply_event(
        &mut store,
        &mut vs,
        &SettingsEvent::FontChanged(FontSettings {
            ui_font_family: Some("Segoe UI Variable".to_owned()),
            cjk_font_family: Some("Microsoft YaHei UI".to_owned()),
            mono_font_family: Some("Cascadia Code".to_owned()),
            font_scale: 1.1,
        }),
    );
    apply_event(
        &mut store,
        &mut vs,
        &SettingsEvent::LocaleChanged("ja-JP".to_owned()),
    );
    apply_event(
        &mut store,
        &mut vs,
        &SettingsEvent::DateTimeFormatChanged(super::DateTimeFormatSettings {
            region_policy: super::DateTimeRegionPolicy::FollowAppLanguage,
            date_format: super::DateFormatPreference::YmdSlash,
            clock_format: super::TimeClockPreference::Hour24,
            seconds_display: super::TimeSecondsPreference::Show,
        }),
    );
    let mut custom_motion = MotionSettings {
        animation_speed: 0.75,
        reduced_motion: ReducedMotionMode::AlwaysOn,
        ..MotionSettings::default()
    };
    custom_motion.categories.scrolling.enabled = false;
    apply_event(
        &mut store,
        &mut vs,
        &SettingsEvent::MotionChanged(custom_motion),
    );

    let val = store
        .to_json_value()
        .expect("failed to serialize SettingsStore");
    let decoded = SettingsStore::from_json_value_with_migrations(
        val,
        &MigrationPipeline::new(unbound_settings_core::CURRENT_SCHEMA_VERSION),
    )
    .expect("failed to deserialize SettingsStore")
    .store;
    assert_eq!(
        store_theme_preference(&decoded),
        ThemePreference::HighContrast
    );
    assert_eq!(store_surface_style(&decoded), SurfaceStyle::Flat);
    assert_eq!(
        store_accent_mode(&decoded),
        AccentMode::Brand(AccentBrand::Violet)
    );
    assert_eq!(
        store_backdrop_preference(&decoded),
        BackdropPreference::Tabbed
    );
    assert_eq!(decoded.builtin().language.locale, "ja-JP");
    assert_eq!(store_clamped_ui_scale(&decoded), 1.25);

    // 验证 Custom 强调色变体的序列化往返。
    let custom_mode = AccentMode::Custom(0xAB_CDEF);
    let mode_json = match serde_json::to_string(&custom_mode) {
        Ok(text) => text,
        Err(err) => panic!("failed to serialize AccentMode::Custom: {err}"),
    };
    let mode_back: AccentMode = match serde_json::from_str(&mode_json) {
        Ok(value) => value,
        Err(err) => panic!("failed to deserialize AccentMode::Custom: {err}"),
    };
    assert_eq!(mode_back, custom_mode);
}

#[test]
fn view_state_breadcrumb_stack_scroll_persistence_and_i18n_strings() {
    let mut view = SettingsViewState::new();
    assert_eq!(
        view.active_module,
        SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance)
    );
    assert!(view.current_subpage().is_none());

    // 校验 ADR-0062 持久化键显式声明。
    assert_eq!(
        view.nav_scroll.persistence,
        ScrollPersistence::Persist(PersistKey::new(NAV_SCROLL_PERSIST_KEY))
    );
    assert_eq!(
        view.content_scroll.persistence,
        ScrollPersistence::Ephemeral
    );

    // 面包屑钻入、防重复压栈与回退。
    view.push_subpage("colors");
    view.push_subpage("colors");
    view.push_subpage("custom_picker");
    assert_eq!(view.subpage_stack, vec!["colors", "custom_picker"]);
    assert_eq!(view.current_subpage(), Some("custom_picker"));
    assert_eq!(view.pop_subpage().as_deref(), Some("custom_picker"));
    assert_eq!(view.current_subpage(), Some("colors"));

    // 跨模块跳转清空原有面包屑并可直达子页面。
    view.navigate_to(
        BuiltinSettingsModule::Background,
        Some("picture".to_owned()),
    );
    assert_eq!(
        view.active_module,
        SettingsModuleId::Builtin(BuiltinSettingsModule::Background)
    );
    assert_eq!(view.subpage_stack, vec!["picture"]);

    // 搜索命中跳转自动定位并收起下拉框。
    let registry = SettingsRegistry::with_default_modules();
    let hits = SettingsSearchIndex::search(&registry, "picture", Locale::EnUs, 3);
    assert!(!hits.is_empty());
    view.search_dropdown_open = true;
    view.navigate_to_hit(&hits[0]);
    assert!(!view.search_dropdown_open);
    assert_eq!(
        view.highlighted_item_id.as_deref(),
        Some(hits[0].item_id.as_str())
    );

    // 折叠卡展开切换。
    assert!(view.is_section_expanded("appearance.theme"));
    assert!(!view.toggle_section("appearance.theme"));
    assert!(!view.is_section_expanded("appearance.theme"));
    assert!(view.toggle_section("appearance.theme"));

    // 中英双语文案校验。
    let en = SettingsStrings::for_locale(Locale::EnUs);
    let zh = SettingsStrings::for_locale(Locale::ZhCn);
    assert_eq!(en.settings_title, "Settings");
    assert_eq!(zh.settings_title, "设置");
    assert_ne!(en.search_placeholder, zh.search_placeholder);
}

#[test]
fn select_dropdown_keys_decode_backdrop_scale_theme_and_motion() {
    use super::view::{
        SETTINGS_SELECT_ANIM_SPEED_KEY, SETTINGS_SELECT_BACKDROP_KEY, SETTINGS_SELECT_THEME_KEY,
        SETTINGS_SELECT_UI_SCALE_KEY, SettingsActionDecoder, UI_SCALE_DROPDOWN_PRESETS,
    };
    use unbound_app::settings::select_option_key;

    let state = SettingsStore::default();
    let mut view_state = SettingsViewState::default();
    let registry = SettingsRegistry::with_default_modules();

    let ev_theme = SettingsActionDecoder::decode(
        select_option_key(SETTINGS_SELECT_THEME_KEY, 2),
        &state,
        &mut view_state,
        &registry,
    );
    assert_eq!(
        ev_theme,
        Some(SettingsEvent::ThemeChanged(ThemePreference::Dark))
    );

    let ev_backdrop = SettingsActionDecoder::decode(
        select_option_key(SETTINGS_SELECT_BACKDROP_KEY, 1),
        &state,
        &mut view_state,
        &registry,
    );
    assert_eq!(
        ev_backdrop,
        Some(SettingsEvent::BackdropChanged(BackdropPreference::Tabbed))
    );

    let ev_scale = SettingsActionDecoder::decode(
        select_option_key(SETTINGS_SELECT_UI_SCALE_KEY, 6),
        &state,
        &mut view_state,
        &registry,
    );
    assert_eq!(
        ev_scale,
        Some(SettingsEvent::UiScaleChanged(UI_SCALE_DROPDOWN_PRESETS[6]))
    );

    let ev_speed = SettingsActionDecoder::decode(
        select_option_key(SETTINGS_SELECT_ANIM_SPEED_KEY, 5),
        &state,
        &mut view_state,
        &registry,
    );
    assert!(matches!(
        ev_speed,
        Some(SettingsEvent::MotionChanged(ref m)) if (m.animation_speed - 2.0).abs() < 1e-4
    ));
}

#[test]
fn apply_settings_to_context_syncs_surface_style_backdrop_scale_and_motion() {
    let mut state = SettingsStore::default();
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::ThemeChanged(ThemePreference::Light),
    );
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::BackdropChanged(BackdropPreference::Tabbed),
    );
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::SurfaceStyleChanged(SurfaceStyle::Translucent),
    );
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::UiScaleChanged(1.25),
    );
    {
        let mut m = store_motion_settings(&state);
        m.reduced_motion = unbound_theme::ReducedMotionMode::AlwaysOff;
        m.animation_speed = 1.5;
        m.categories.scrolling.enabled = false;
        apply_event(
            &mut state,
            &mut SettingsViewState::default(),
            &SettingsEvent::MotionChanged(m),
        );
    }

    let mut ctx = unbound_app::AppContext::new(unbound_math::Vec2::new(1280.0, 800.0));
    super::event::apply_settings_to_context(&state, &mut ctx, true, None);
    assert_eq!(ctx.theme, unbound_theme::ThemeKind::Light);
    assert!(!ctx.follow_system_theme);
    assert_eq!(ctx.surface_style(), SurfaceStyle::Translucent);
    assert_eq!(
        ctx.backdrop(),
        Some(unbound_platform::WindowBackdropMaterial::Tabbed)
    );
    assert!((ctx.ui_scale - 1.25).abs() < 1e-4);
    assert!((ctx.motion_policy().speed_scale - 1.5).abs() < 1e-4);
    assert!(
        !ctx.motion_policy()
            .category(unbound_anim::MotionCategory::Scrolling)
            .enabled
    );

    // 只读 OS 透明策略关闭时，窗口后景自动降级为 None，但不改写已保存的 surface_style 与 backdrop 偏好。
    ctx.set_transparency_enabled(false);
    super::event::apply_settings_to_context(&state, &mut ctx, true, None);
    assert!(!ctx.transparency_enabled());
    assert_eq!(
        ctx.backdrop(),
        Some(unbound_platform::WindowBackdropMaterial::None)
    );
    assert_eq!(ctx.surface_style(), SurfaceStyle::Translucent);
    assert_eq!(
        store_backdrop_preference(&state),
        BackdropPreference::Tabbed
    );
    assert_eq!(store_surface_style(&state), SurfaceStyle::Translucent);

    // 恢复 OS 透明策略后，窗口后景无损恢复。
    ctx.set_transparency_enabled(true);
    super::event::apply_settings_to_context(&state, &mut ctx, true, None);
    assert_eq!(
        ctx.backdrop(),
        Some(unbound_platform::WindowBackdropMaterial::Tabbed)
    );
}

#[test]
fn surface_style_and_backdrop_are_orthogonal_independent_controls() {
    let mut state = SettingsStore::default();
    assert_eq!(store_backdrop_preference(&state), BackdropPreference::Mica);
    assert_eq!(store_surface_style(&state), SurfaceStyle::Acrylic);

    for style in SurfaceStyle::ALL {
        apply_event(
            &mut state,
            &mut SettingsViewState::default(),
            &SettingsEvent::SurfaceStyleChanged(style),
        );
        assert_eq!(store_surface_style(&state), style);
        assert_eq!(store_backdrop_preference(&state), BackdropPreference::Mica);
    }

    for backdrop in [
        BackdropPreference::Tabbed,
        BackdropPreference::Acrylic,
        BackdropPreference::None,
        BackdropPreference::Mica,
    ] {
        apply_event(
            &mut state,
            &mut SettingsViewState::default(),
            &SettingsEvent::BackdropChanged(backdrop),
        );
        assert_eq!(store_backdrop_preference(&state), backdrop);
        assert_eq!(store_surface_style(&state), SurfaceStyle::Flat);
    }
}

#[test]
fn legacy_appearance_json_with_transparency_enabled_deserializes_losslessly() {
    let legacy_json = r#"{
        "appearance": {
            "theme": "dark",
            "transparency_enabled": false,
            "accent_source": "system",
            "recent_accent_colors": [],
            "backdrop": "mica_alt",
            "title_bar_accent": true
        }
    }"#;
    let parsed_val: serde_json::Value =
        serde_json::from_str(legacy_json).expect("legacy JSON must parse");
    let decoded = SettingsStore::from_json_value_with_migrations(
        parsed_val,
        &MigrationPipeline::new(unbound_settings_core::CURRENT_SCHEMA_VERSION),
    )
    .expect("legacy JSON must deserialize cleanly")
    .store;
    assert_eq!(store_theme_preference(&decoded), ThemePreference::Dark);
    assert_eq!(
        store_backdrop_preference(&decoded),
        BackdropPreference::Tabbed
    );
    assert_eq!(store_surface_style(&decoded), SurfaceStyle::Acrylic);
}

#[test]
fn appearance_registry_removes_manual_transparency_and_matches_bilingual_surface_keywords() {
    let registry = SettingsRegistry::with_default_modules();
    let appearance = registry
        .find_module(&SettingsModuleId::Builtin(
            BuiltinSettingsModule::Appearance,
        ))
        .expect("appearance module must exist");
    assert!(
        appearance
            .items
            .iter()
            .all(|item| item.item_id != "appearance.transparency"),
        "manual transparency toggle item must be removed from appearance module"
    );
    assert!(
        appearance
            .items
            .iter()
            .all(|item| item.item_id != "appearance.style_preset"),
        "style preset item must be removed from appearance module"
    );
    assert!(
        appearance
            .items
            .iter()
            .any(|item| item.item_id == "appearance.surface_style")
    );

    // 旧项 ID 不应再被搜出。
    assert!(
        SettingsSearchIndex::search(&registry, "appearance.transparency", Locale::EnUs, 10)
            .is_empty()
    );
    assert!(
        SettingsSearchIndex::search(&registry, "appearance.style_preset", Locale::EnUs, 10)
            .is_empty()
    );

    // 中英双语关键词检索覆盖表面材质。
    for (query, locale) in [
        ("毛玻璃", Locale::ZhCn),
        ("表面材质", Locale::ZhCn),
        ("扁平", Locale::ZhCn),
        ("薄纱", Locale::ZhCn),
        ("Acrylic", Locale::EnUs),
        ("Surface Style", Locale::EnUs),
        ("Flat", Locale::EnUs),
        ("Translucent", Locale::EnUs),
    ] {
        let hits = SettingsSearchIndex::search(&registry, query, locale, 10);
        assert!(
            hits.iter().any(|h| h.item_id == "appearance.surface_style"),
            "query `{query}` ({locale:?}) should match surface_style, got: {hits:?}"
        );
    }
}

#[test]
fn select_dropdown_keys_decode_surface_style_options() {
    use super::view::{SETTINGS_SELECT_SURFACE_STYLE_KEY, SettingsActionDecoder};
    use unbound_app::settings::select_option_key;

    let state = SettingsStore::default();
    let mut view_state = SettingsViewState::default();
    let registry = SettingsRegistry::with_default_modules();

    for (idx, expected) in [
        (0, SurfaceStyle::Acrylic),
        (1, SurfaceStyle::Solid),
        (2, SurfaceStyle::Translucent),
        (3, SurfaceStyle::Flat),
    ] {
        assert_eq!(
            SettingsActionDecoder::decode(
                select_option_key(SETTINGS_SELECT_SURFACE_STYLE_KEY, idx),
                &state,
                &mut view_state,
                &registry,
            ),
            Some(SettingsEvent::SurfaceStyleChanged(expected))
        );
    }
}

#[test]
fn settings_expander_anim_state_interpolates_and_respects_reduced_motion() {
    let mut anim = unbound_app::settings::SettingsExpanderAnimState::new(false);
    assert_eq!(anim.progress, 0.0);
    anim.target_expanded = true;
    let changed = anim.step(0.09, unbound_anim::MotionPolicy::new(false, 1.0));
    assert!(changed);
    assert!(anim.progress > 0.1 && anim.progress < 0.9);
    let _ = anim.step(0.20, unbound_anim::MotionPolicy::new(false, 1.0));
    assert!((anim.progress - 1.0).abs() < 1e-4);

    // 减弱动态效果或动画速度为 0 时直接瞬切至终态。
    anim.target_expanded = false;
    let snapped = anim.step(0.016, unbound_anim::MotionPolicy::new(true, 1.0));
    assert!(snapped);
    assert_eq!(anim.progress, 0.0);
}

#[test]
fn network_and_updates_modules_state_reduction_search_and_trimming() {
    use super::{
        MirrorProbeStatus, MirrorRewriteMode, MirrorRuleView, NetworkProfileMode, ProxyMode,
        ProxyProtocol, UpdateChannel, UpdateDeltaSummary, UpdatePhaseState,
    };

    // 1. 搜索命中 Network 与 Updates 双语设置项，并支持 without_module 零开销裁剪。
    let mut registry = SettingsRegistry::with_default_modules();
    let proxy_hits = SettingsSearchIndex::search(&registry, "代理", Locale::ZhCn, 5);
    assert!(!proxy_hits.is_empty());
    assert_eq!(proxy_hits[0].item_id, "network.proxy");

    let mirror_hits = SettingsSearchIndex::search(&registry, "mirror", Locale::EnUs, 5);
    assert!(!mirror_hits.is_empty());
    assert_eq!(mirror_hits[0].item_id, "network.mirrors");

    let update_hits = SettingsSearchIndex::search(&registry, "检查更新", Locale::ZhCn, 5);
    assert!(!update_hits.is_empty());
    assert_eq!(update_hits[0].item_id, "updates.check");

    registry
        .without_module(BuiltinSettingsModule::Network)
        .without_module(BuiltinSettingsModule::Updates);
    assert!(SettingsSearchIndex::search(&registry, "mirror", Locale::EnUs, 5).is_empty());
    assert!(SettingsSearchIndex::search(&registry, "检查更新", Locale::ZhCn, 5).is_empty());

    // 2. Network 默认零硬编码镜像规则、草稿脏态归约、超时夹紧与延迟排序。
    let mut state = SettingsStore::default();
    let mut view_state = SettingsViewState::default();
    assert!(view_state.network_draft.mirror_rules.is_empty());
    assert!(!view_state.network_draft.is_dirty);

    apply_event(
        &mut state,
        &mut view_state,
        &SettingsEvent::NetworkProfileModeChanged(NetworkProfileMode::Independent),
    );
    assert_eq!(
        view_state.network_draft.profile_mode,
        NetworkProfileMode::Independent
    );
    assert!(view_state.network_draft.is_dirty);

    let mut draft = view_state.network_draft.clone();
    draft.proxy.mode = ProxyMode::Manual;
    draft.proxy.protocol = ProxyProtocol::Socks5;
    draft.proxy.timeout_secs = 999; // 超出上限，归约时应夹紧至 300。
    draft.add_common_source_skeleton("Rule A", vec!["example.org".to_owned()]);
    draft.add_common_source_skeleton("Rule B", vec!["example.org".to_owned()]);
    assert!(draft.mirror_rules[0].target.is_empty());
    draft.mirror_rules[0].target = "https://mirror-a.example".to_owned();
    draft.mirror_rules[0].probe_status = MirrorProbeStatus::Reachable { latency_ms: 420 };
    draft.mirror_rules[1].mode = MirrorRewriteMode::HostReplace;
    draft.mirror_rules[1].target = "mirror-b.example".to_owned();
    draft.mirror_rules[1].probe_status = MirrorProbeStatus::Reachable { latency_ms: 95 };

    // 预览改写完整保留 path 与 query。
    assert_eq!(
        draft.mirror_rules[0].preview_rewrite("https://example.org/a/b.zip?sig=1"),
        Some("https://mirror-a.example/https://example.org/a/b.zip?sig=1".to_owned())
    );
    assert_eq!(
        draft.mirror_rules[1].preview_rewrite("https://example.org/a/b.zip?sig=1"),
        Some("https://mirror-b.example/a/b.zip?sig=1".to_owned())
    );

    apply_event(
        &mut state,
        &mut view_state,
        &SettingsEvent::NetworkSettingsDraftChanged(draft),
    );
    assert_eq!(view_state.network_draft.proxy.timeout_secs, 300);

    apply_event(
        &mut state,
        &mut view_state,
        &SettingsEvent::MirrorRulesSortedByLatency,
    );
    assert_eq!(view_state.network_draft.mirror_rules[0].name, "Rule B");
    assert_eq!(view_state.network_draft.mirror_rules[0].priority, 10);
    assert_eq!(view_state.network_draft.mirror_rules[1].name, "Rule A");
    assert_eq!(view_state.network_draft.mirror_rules[1].priority, 20);

    apply_event(
        &mut state,
        &mut view_state,
        &SettingsEvent::MirrorRuleReordered { from: 1, to: 0 },
    );
    assert_eq!(view_state.network_draft.mirror_rules[0].name, "Rule A");

    // 3. Updates 状态机忙碌防重入、增量节省计算与偏好归约。
    assert!(!UpdatePhaseState::Idle.is_busy());
    assert!(UpdatePhaseState::Checking.is_busy());
    assert!(
        UpdatePhaseState::Verifying {
            target_version: "1.2.0".to_owned()
        }
        .is_busy()
    );
    assert!(
        !UpdatePhaseState::ReadyToRestart {
            target_version: "1.2.0".to_owned(),
            requires_elevation: false
        }
        .is_busy()
    );

    let delta = UpdateDeltaSummary {
        download_bytes: 12_000_000,
        full_package_bytes: 60_000_000,
        skipped_components: 14,
        is_incremental: true,
    };
    assert_eq!(delta.saved_bytes(), 48_000_000);
    assert_eq!(delta.saved_percent(), 80);

    assert!(!view_state.updates_runtime.auto_download);
    assert!(!state.builtin().updates.auto_download);

    apply_event(
        &mut state,
        &mut view_state,
        &SettingsEvent::UpdateSettingsChanged {
            channel: UpdateChannel::Preview,
            auto_check: false,
            auto_download: true,
            apply_on_exit: false,
        },
    );
    assert_eq!(view_state.updates_runtime.channel, UpdateChannel::Preview);
    assert!(!view_state.updates_runtime.auto_check);
    assert!(view_state.updates_runtime.auto_download);
    assert!(!view_state.updates_runtime.apply_on_exit);
    assert!(!state.builtin().updates.auto_check);
    assert!(state.builtin().updates.auto_download);
    assert!(!state.builtin().updates.apply_on_exit);

    assert!(!view_state.updates_runtime.release_notes_expanded);
    apply_event(
        &mut state,
        &mut view_state,
        &SettingsEvent::UpdateReleaseNotesToggled(true),
    );
    assert!(view_state.updates_runtime.release_notes_expanded);

    // 单模块重置只影响目标模块。
    view_state.network_draft.mirror_rules.push(MirrorRuleView {
        name: "temp".to_owned(),
        ..Default::default()
    });
    apply_event(
        &mut state,
        &mut view_state,
        &SettingsEvent::ResetRequested(Some(BuiltinSettingsModule::Network)),
    );
    assert!(view_state.network_draft.mirror_rules.is_empty());
    assert_eq!(view_state.updates_runtime.channel, UpdateChannel::Preview);
    assert!(view_state.updates_runtime.auto_download);

    // 重置 Updates 模块必须将 auto_download 复原为 false。
    apply_event(
        &mut state,
        &mut view_state,
        &SettingsEvent::ResetRequested(Some(BuiltinSettingsModule::Updates)),
    );
    assert_eq!(view_state.updates_runtime.channel, UpdateChannel::Stable);
    assert!(view_state.updates_runtime.auto_check);
    assert!(!view_state.updates_runtime.auto_download);
    assert!(view_state.updates_runtime.apply_on_exit);
    assert!(!state.builtin().updates.auto_download);
}

#[test]
fn updates_auto_download_decode_orthogonality_managed_readonly_and_search() {
    use super::UpdateChannel;
    use super::state::UpdateInstallCapability;
    use super::view::keys::{
        KIND_UPDATE_APPLY_ON_EXIT, KIND_UPDATE_AUTO_CHECK, KIND_UPDATE_AUTO_DOWNLOAD,
    };
    use super::view::{SettingsActionDecoder, encode_action_key};

    let mut state = SettingsStore::default();
    let mut view_state = SettingsViewState::default();
    let registry = SettingsRegistry::with_default_modules();

    assert!(!view_state.updates_runtime.auto_download);
    assert!(view_state.updates_runtime.auto_check);
    assert!(view_state.updates_runtime.apply_on_exit);

    // 1. 开启 auto_download 保持与 auto_check 正交独立。
    let ev_auto_dl = SettingsActionDecoder::decode(
        encode_action_key(KIND_UPDATE_AUTO_DOWNLOAD, 0),
        &state,
        &mut view_state,
        &registry,
    );
    assert_eq!(
        ev_auto_dl,
        Some(SettingsEvent::UpdateSettingsChanged {
            channel: UpdateChannel::Stable,
            auto_check: true,
            auto_download: true,
            apply_on_exit: true,
        })
    );
    apply_event(&mut state, &mut view_state, ev_auto_dl.as_ref().unwrap());
    assert!(view_state.updates_runtime.auto_download);
    assert!(state.builtin().updates.auto_download);

    // 2. 关闭 auto_check 不篡改 auto_download。
    let ev_auto_chk = SettingsActionDecoder::decode(
        encode_action_key(KIND_UPDATE_AUTO_CHECK, 0),
        &state,
        &mut view_state,
        &registry,
    );
    assert_eq!(
        ev_auto_chk,
        Some(SettingsEvent::UpdateSettingsChanged {
            channel: UpdateChannel::Stable,
            auto_check: false,
            auto_download: true,
            apply_on_exit: true,
        })
    );
    apply_event(&mut state, &mut view_state, ev_auto_chk.as_ref().unwrap());
    assert!(!view_state.updates_runtime.auto_check);
    assert!(view_state.updates_runtime.auto_download);
    assert!(state.builtin().updates.auto_download);

    // 3. ManagedReadOnly 权限形态下禁用 auto_download 与 apply_on_exit，不触发偏好变更事件。
    view_state.updates_runtime.install_capability = UpdateInstallCapability::ManagedReadOnly;
    assert_eq!(
        SettingsActionDecoder::decode(
            encode_action_key(KIND_UPDATE_AUTO_DOWNLOAD, 0),
            &state,
            &mut view_state,
            &registry,
        ),
        None
    );
    assert_eq!(
        SettingsActionDecoder::decode(
            encode_action_key(KIND_UPDATE_APPLY_ON_EXIT, 0),
            &state,
            &mut view_state,
            &registry,
        ),
        None
    );
    // auto_check 在受管只读模式下仍允许只读检查更新开关解码。
    assert!(matches!(
        SettingsActionDecoder::decode(
            encode_action_key(KIND_UPDATE_AUTO_CHECK, 0),
            &state,
            &mut view_state,
            &registry,
        ),
        Some(SettingsEvent::UpdateSettingsChanged {
            auto_check: true,
            auto_download: true,
            ..
        })
    ));

    // 4. 设置搜索可命中 updates.auto_download（英文与中文关键词）。
    let en_hits = SettingsSearchIndex::search(&registry, "auto download", Locale::EnUs, 10);
    assert!(
        en_hits.iter().any(|h| h.item_id == "updates.auto_download"),
        "expected updates.auto_download hit in English search: {en_hits:?}"
    );
    let zh_hits = SettingsSearchIndex::search(&registry, "自动下载", Locale::ZhCn, 10); // lang-ok
    assert!(
        zh_hits.iter().any(|h| h.item_id == "updates.auto_download"),
        "expected updates.auto_download hit in Chinese search: {zh_hits:?}"
    );
}

#[test]
fn release_notes_sanitizer_strips_handles_pr_links_changelog_and_html() {
    use super::{
        ReleaseNotesGroup, sanitize_release_notes_groups, sanitize_release_notes_markdown,
    };

    let raw_md = "\
## New Features
- Improved startup speed by @alice in https://github.com/internal-org/private-repo/pull/456 (#456)
- Added keyboard shortcuts <script>alert(1)</script> ![tracker](https://evil.example/pixel.png)
- See [unsafe](javascript:alert(1)) and [docs](https://docs.example.org/guide)

### Bug Fixes
- Fixed crash @bob (#789)
- **Full Changelog**: https://github.com/internal-org/private-repo/compare/v1.0.0...v1.1.0
";

    let groups = sanitize_release_notes_markdown(raw_md, Some("public-org/public-app"));
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].heading, "New Features");
    assert_eq!(groups[0].items.len(), 3);
    assert_eq!(groups[0].items[0], "Improved startup speed");
    assert!(!groups[0].items[0].contains("@alice"));
    assert!(!groups[0].items[0].contains("pull/456"));
    assert!(!groups[0].items[0].contains("#456"));

    assert_eq!(groups[0].items[1], "Added keyboard shortcuts alert(1)");
    assert!(!groups[0].items[1].contains("<script>"));
    assert!(!groups[0].items[1].contains("evil.example"));

    assert_eq!(groups[0].items[2], "See unsafe and docs");
    assert!(!groups[0].items[2].contains("javascript:"));

    assert_eq!(groups[1].heading, "Bug Fixes");
    assert_eq!(groups[1].items, vec!["Fixed crash".to_owned()]);

    // 全部行都被过滤时返回空集合（供渲染层回退默认说明文案）。
    let only_noise = vec![ReleaseNotesGroup {
        heading: "Misc".to_owned(),
        items: vec![
            "**Full Changelog**: https://github.com/org/repo/compare/v1...v2".to_owned(),
            "![img](https://example.org/a.png)".to_owned(),
            "by @someone (#12)".to_owned(),
        ],
    }];
    assert!(sanitize_release_notes_groups(&only_noise, None).is_empty());
}

#[test]
fn settings_action_decoder_decodes_network_and_updates_controls() {
    use super::view::{
        SETTINGS_EXPANDER_RELEASE_NOTES_KEY, SETTINGS_SELECT_NETWORK_PROFILE_KEY,
        SETTINGS_SELECT_PROXY_MODE_KEY, SETTINGS_SELECT_UPDATE_CHANNEL_KEY, SettingsActionDecoder,
    };
    use super::{NetworkProfileMode, ProxyMode, UpdateChannel};
    use unbound_app::settings::select_option_key;

    let state = SettingsStore::default();
    let mut view_state = SettingsViewState::default();
    let registry = SettingsRegistry::with_default_modules();

    let ev_prof = SettingsActionDecoder::decode(
        select_option_key(SETTINGS_SELECT_NETWORK_PROFILE_KEY, 1),
        &state,
        &mut view_state,
        &registry,
    );
    assert_eq!(
        ev_prof,
        Some(SettingsEvent::NetworkProfileModeChanged(
            NetworkProfileMode::Independent
        ))
    );

    let ev_proxy = SettingsActionDecoder::decode(
        select_option_key(SETTINGS_SELECT_PROXY_MODE_KEY, 2),
        &state,
        &mut view_state,
        &registry,
    );
    assert!(matches!(
        ev_proxy,
        Some(SettingsEvent::NetworkSettingsDraftChanged(ref net)) if net.proxy.mode == ProxyMode::Direct && net.is_dirty
    ));

    let ev_chan = SettingsActionDecoder::decode(
        select_option_key(SETTINGS_SELECT_UPDATE_CHANNEL_KEY, 1),
        &state,
        &mut view_state,
        &registry,
    );
    assert!(matches!(
        ev_chan,
        Some(SettingsEvent::UpdateSettingsChanged {
            channel: UpdateChannel::Preview,
            ..
        })
    ));

    let ev_notes = SettingsActionDecoder::decode(
        SETTINGS_EXPANDER_RELEASE_NOTES_KEY,
        &state,
        &mut view_state,
        &registry,
    );
    assert_eq!(
        ev_notes,
        Some(SettingsEvent::UpdateReleaseNotesToggled(true))
    );
}

#[test]
fn store_sync_network_section_writes_unified_enums() {
    use super::{
        NetworkProfileMode, NetworkSettingsState, ProxyMode, ProxyProtocol,
        store_sync_network_section,
    };

    let mut store = SettingsStore::default();
    let mut draft = NetworkSettingsState {
        profile_mode: NetworkProfileMode::Independent,
        ..NetworkSettingsState::default()
    };
    draft.proxy.mode = ProxyMode::Manual;
    draft.proxy.protocol = ProxyProtocol::Socks5;
    store_sync_network_section(&mut store, &draft);

    assert_eq!(
        store.builtin().network.profile_mode,
        NetworkProfileMode::Independent
    );
    assert_eq!(store.builtin().network.proxy_mode, ProxyMode::Manual);
    assert_eq!(
        store.builtin().network.proxy_protocol,
        ProxyProtocol::Socks5
    );

    draft.profile_mode = NetworkProfileMode::Shared;
    draft.proxy.mode = ProxyMode::System;
    draft.proxy.protocol = ProxyProtocol::Https;
    store_sync_network_section(&mut store, &draft);

    assert_eq!(
        store.builtin().network.profile_mode,
        NetworkProfileMode::Shared
    );
    assert_eq!(store.builtin().network.proxy_mode, ProxyMode::System);
    assert_eq!(store.builtin().network.proxy_protocol, ProxyProtocol::Https);
}

#[test]
fn video_background_mode_and_browse_video_action_decode_and_reduce() {
    let mut state = SettingsStore::default();
    let mut view_state = SettingsViewState::default();
    let registry = SettingsRegistry::with_default_modules();

    // 选择背景内容下拉第 6 项（索引 5）应解码为 BackgroundMode::Video。
    let ev_mode = super::view::SettingsActionDecoder::decode(
        unbound_app::select_option_key(super::view::SETTINGS_SELECT_BG_MODE_KEY, 5),
        &state,
        &mut view_state,
        &registry,
    );
    let Some(SettingsEvent::BackgroundChanged(mut bg)) = ev_mode else {
        panic!("expected BackgroundChanged for video mode, got {ev_mode:?}");
    };
    assert_eq!(bg.mode, BackgroundMode::Video);
    bg.video_path = Some("C:/Media/ambient.mp4".to_owned());
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::BackgroundChanged(bg),
    );
    assert_eq!(
        store_background_settings(&state).mode,
        BackgroundMode::Video
    );
    assert_eq!(
        store_background_settings(&state).video_path.as_deref(),
        Some("C:/Media/ambient.mp4")
    );

    // 浏览视频按钮动作应解码为 BrowseVideoRequested（纯意图事件，apply_event 不修改状态）。
    let browse_key = super::view::encode_action_key(0x002B, 0);
    let ev_browse =
        super::view::SettingsActionDecoder::decode(browse_key, &state, &mut view_state, &registry);
    assert_eq!(ev_browse, Some(SettingsEvent::BrowseVideoRequested));
    let before = state.to_json_value().unwrap();
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::BrowseVideoRequested,
    );
    assert_eq!(state.to_json_value().unwrap(), before);

    // 自定义视频背景下，apply_settings_to_context 应自动让渡 DWM 后景为 None（避免桌面壁纸穿透）。
    let mut ctx = unbound_app::AppContext::new(unbound_math::Vec2::new(1280.0, 800.0));
    super::event::apply_settings_to_context(&state, &mut ctx, true, None);
    assert_eq!(
        ctx.backdrop(),
        Some(unbound_platform::WindowBackdropMaterial::None)
    );
}

#[test]
fn preview_card_config_propagates_real_handles_and_backdrop_metadata() {
    use unbound_asset::{AssetId, VideoSurfaceHandle};
    use unbound_widgets::PreviewBackdropVisual;

    let mut state = SettingsStore::default();
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::BackdropChanged(BackdropPreference::Acrylic),
    );
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::ShowAccentOnTitleBarChanged(true),
    );
    {
        let mut bg = store_background_settings(&state);
        bg.mode = BackgroundMode::Video;
        bg.fit = BackgroundFit::Fit;
        bg.opacity = 0.8;
        store_set_background_settings(&mut state, &bg);
    }

    let default_config = super::view::SettingsViewConfig::default();
    let config = default_config
        .with_preview_backdrop_visual(PreviewBackdropVisual::VideoSurface(VideoSurfaceHandle(19)))
        .with_preview_blurred_backdrop_asset(Some(AssetId(23)));
    assert_eq!(
        config.preview_backdrop_visual,
        PreviewBackdropVisual::VideoSurface(VideoSurfaceHandle(19))
    );
    assert_eq!(config.preview_blurred_backdrop_asset, Some(AssetId(23)));
}

#[test]
fn builtin_modules_default_to_l1_fluent_color_icons_and_support_widget_icon_ergonomics() {
    use unbound_icons::{DuotonePreset, FluentColorIcon, IconSource};
    use unbound_widgets::WidgetIcon;

    let registry = SettingsRegistry::with_default_modules();
    let expected = [
        (
            BuiltinSettingsModule::Appearance,
            FluentColorIcon::Appearance,
        ),
        (
            BuiltinSettingsModule::Background,
            FluentColorIcon::Background,
        ),
        (BuiltinSettingsModule::Display, FluentColorIcon::Display),
        (BuiltinSettingsModule::Language, FluentColorIcon::Language),
        (BuiltinSettingsModule::Network, FluentColorIcon::Network),
        (BuiltinSettingsModule::Updates, FluentColorIcon::Updates),
        (
            BuiltinSettingsModule::PromptsAndBehavior,
            FluentColorIcon::Settings,
        ),
        (BuiltinSettingsModule::Installation, FluentColorIcon::Apps),
    ];

    for (module, expected_color) in expected {
        assert_eq!(module.color_icon(), expected_color);
        let desc = registry
            .find_module(&SettingsModuleId::Builtin(module))
            .expect("builtin module must be registered");
        assert_eq!(
            desc.icon,
            WidgetIcon::Source(IconSource::FluentColor(expected_color)),
            "L1 settings sidebar module {module:?} must default to FluentColorIcon::{expected_color:?}"
        );
    }

    // 验证单槽构造器兼容 FluentIcon / FluentColorIcon / DuotonePreset。
    let fluent_mod = SettingsModuleDescriptor::new(
        "plugins",
        LocalizedText::new("Plugins").with_translation("zh-CN", "插件"),
        LocalizedText::new("Manage extensions").with_translation("zh-CN", "管理扩展插件"),
        FluentIcon::Keyboard,
    );
    assert_eq!(fluent_mod.icon, WidgetIcon::fluent(FluentIcon::Keyboard));

    let duotone_mod = fluent_mod.with_icon(DuotonePreset::FolderAccent);
    assert_eq!(
        duotone_mod.icon,
        WidgetIcon::from(DuotonePreset::FolderAccent)
    );
}

#[test]
fn updates_paused_failed_manual_links_local_package_and_mirror_restore_reduction() {
    use super::{MirrorRuleView, UpdateDownloadLinks, UpdatePhaseState, UpdateVerificationLevel};

    // 1. Paused 不属于忙碌态，Failed 携带可续传/重试/镜像上下文。
    let paused = UpdatePhaseState::Paused {
        target_version: "2.1.0".to_owned(),
        downloaded_bytes: 5_000_000,
        total_bytes: Some(10_000_000),
        progress_percent: Some(50),
        active_mirror_name: Some("GitHub Mirror #1".to_owned()),
    };
    assert!(!paused.is_busy());

    let failed = UpdatePhaseState::Failed {
        summary: "Connection reset".to_owned(),
        diagnostic_detail: Some("EOF while reading body".to_owned()),
        is_network_related: true,
        can_resume: true,
        retry_count: 3,
        active_mirror_name: Some("GitHub Mirror #1".to_owned()),
    };
    assert!(!failed.is_busy());

    // 2. 手动下载折叠卡默认折叠、失败态自动展开，且尊重用户手动切换。
    let mut state = SettingsStore::default();
    let mut view_state = SettingsViewState::default();
    assert!(!view_state.updates_runtime.download_links.has_any());
    assert!(
        !view_state
            .updates_runtime
            .effective_manual_download_expanded()
    );

    view_state.updates_runtime.phase = failed;
    assert!(
        view_state
            .updates_runtime
            .effective_manual_download_expanded()
    );

    apply_event(
        &mut state,
        &mut view_state,
        &SettingsEvent::UpdateManualDownloadToggled(false),
    );
    assert!(
        !view_state
            .updates_runtime
            .effective_manual_download_expanded()
    );

    apply_event(
        &mut state,
        &mut view_state,
        &SettingsEvent::UpdateManualDownloadToggled(true),
    );
    assert!(
        view_state
            .updates_runtime
            .effective_manual_download_expanded()
    );

    view_state.updates_runtime.download_links = UpdateDownloadLinks {
        mirror_url: Some(
            "https://mirror.example/https://github.com/org/app/releases/download/v2.1.0/app.zip"
                .to_owned(),
        ),
        direct_url: Some("https://github.com/org/app/releases/download/v2.1.0/app.zip".to_owned()),
        release_page_url: Some("https://github.com/org/app/releases/tag/v2.1.0".to_owned()),
    };
    assert!(view_state.updates_runtime.download_links.has_any());

    // 3. 本地离线安装包折叠态默认折叠，支持事件归约；路径与可选 SHA-256 归约，以及未校验标记。
    assert!(!view_state.updates_runtime.local_package_expanded);
    apply_event(
        &mut state,
        &mut view_state,
        &SettingsEvent::UpdateLocalPackageToggled(true),
    );
    assert!(view_state.updates_runtime.local_package_expanded);
    apply_event(
        &mut state,
        &mut view_state,
        &SettingsEvent::UpdateLocalPackageToggled(false),
    );
    assert!(!view_state.updates_runtime.local_package_expanded);
    assert_eq!(
        SettingsStrings::EN.updates_more_options_section,
        "More options"
    );
    assert_eq!(SettingsStrings::ZH.updates_more_options_section, "更多选项");

    apply_event(
        &mut state,
        &mut view_state,
        &SettingsEvent::UpdateLocalPackagePathChanged("/tmp/app-v2.1.0.zip".to_owned()),
    );
    apply_event(
        &mut state,
        &mut view_state,
        &SettingsEvent::UpdateLocalPackageSha256Changed("abcdef0123456789".to_owned()),
    );
    assert_eq!(
        view_state.updates_runtime.local_package_path,
        "/tmp/app-v2.1.0.zip"
    );
    assert_eq!(
        view_state.updates_runtime.local_package_sha256,
        "abcdef0123456789"
    );
    view_state.updates_runtime.staged_verification_level = UpdateVerificationLevel::LocalUnverified;
    assert_eq!(
        view_state.updates_runtime.staged_verification_level,
        UpdateVerificationLevel::LocalUnverified
    );

    // 4. 异步意图事件在 apply_event 中保持零副作用（ADR-0062）。
    let snapshot = state.to_json_value().unwrap();
    for intent in [
        SettingsEvent::UpdatePauseRequested,
        SettingsEvent::UpdateResumeRequested,
        SettingsEvent::UpdateCopyDownloadLinkRequested("https://example.org/a.zip".to_owned()),
        SettingsEvent::UpdateOpenDownloadLinkRequested("https://example.org/release".to_owned()),
        SettingsEvent::UpdateBrowseLocalPackageRequested,
        SettingsEvent::UpdateInstallLocalPackageRequested {
            path: "/tmp/app-v2.1.0.zip".to_owned(),
            expected_sha256: Some("abcdef0123456789".to_owned()),
        },
        SettingsEvent::NetworkRestoreBuiltinMirrorsRequested,
    ] {
        apply_event(&mut state, &mut view_state, &intent);
    }
    assert_eq!(state.to_json_value().unwrap(), snapshot);

    // 5. MirrorRuleView.builtin 默认 false 且向后兼容旧 JSON 反序列化。
    let legacy_rule: MirrorRuleView = serde_json::from_str(
        r#"{"id":"m1","name":"Custom","enabled":true,"source_hosts":["github.com"],"target":"https://mirror.example"}"#,
    )
    .expect("legacy MirrorRuleView JSON must deserialize");
    assert!(!legacy_rule.builtin);
}

#[test]
fn settings_action_decoder_covers_new_updates_and_network_actions() {
    use super::view::{
        SETTINGS_EXPANDER_LOCAL_PACKAGE_KEY, SETTINGS_EXPANDER_MANUAL_DOWNLOAD_KEY,
        SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY, SETTINGS_UPDATE_LOCAL_SHA256_INPUT_KEY,
        SettingsActionDecoder, encode_action_key,
    };
    use super::{UpdateDownloadLinks, UpdatePhaseState};
    use unbound_widgets::PathPickerDesc;

    let state = SettingsStore::default();
    let mut view_state = SettingsViewState::default();
    let registry = SettingsRegistry::with_default_modules();

    // 暂停、继续与恢复内置镜像。
    assert_eq!(
        SettingsActionDecoder::decode(
            encode_action_key(0x0087, 0),
            &state,
            &mut view_state,
            &registry,
        ),
        Some(SettingsEvent::UpdatePauseRequested)
    );
    assert_eq!(
        SettingsActionDecoder::decode(
            encode_action_key(0x0088, 0),
            &state,
            &mut view_state,
            &registry,
        ),
        Some(SettingsEvent::UpdateResumeRequested)
    );
    assert_eq!(
        SettingsActionDecoder::decode(
            encode_action_key(0x009A, 0),
            &state,
            &mut view_state,
            &registry,
        ),
        Some(SettingsEvent::NetworkRestoreBuiltinMirrorsRequested)
    );

    // 手动下载折叠卡切换（默认折叠 -> true；失败态默认展开 -> false）。
    assert_eq!(
        SettingsActionDecoder::decode(
            SETTINGS_EXPANDER_MANUAL_DOWNLOAD_KEY,
            &state,
            &mut view_state,
            &registry,
        ),
        Some(SettingsEvent::UpdateManualDownloadToggled(true))
    );
    view_state.updates_runtime.phase = UpdatePhaseState::Failed {
        summary: "Timeout".to_owned(),
        diagnostic_detail: None,
        is_network_related: true,
        can_resume: false,
        retry_count: 1,
        active_mirror_name: None,
    };
    assert_eq!(
        SettingsActionDecoder::decode(
            SETTINGS_EXPANDER_MANUAL_DOWNLOAD_KEY,
            &state,
            &mut view_state,
            &registry,
        ),
        Some(SettingsEvent::UpdateManualDownloadToggled(false))
    );

    // 三类手动下载链接复制与打开解码（空链接返回 None）。
    assert_eq!(
        SettingsActionDecoder::decode(
            encode_action_key(0x0089, 0),
            &state,
            &mut view_state,
            &registry,
        ),
        None
    );
    view_state.updates_runtime.download_links = UpdateDownloadLinks {
        mirror_url: Some("https://mirror.example/pkg.zip".to_owned()),
        direct_url: Some("https://github.com/org/repo/releases/download/v1.0.0/pkg.zip".to_owned()),
        release_page_url: Some("https://github.com/org/repo/releases/tag/v1.0.0".to_owned()),
    };
    assert_eq!(
        SettingsActionDecoder::decode(
            encode_action_key(0x0089, 0),
            &state,
            &mut view_state,
            &registry,
        ),
        Some(SettingsEvent::UpdateCopyDownloadLinkRequested(
            "https://mirror.example/pkg.zip".to_owned()
        ))
    );
    assert_eq!(
        SettingsActionDecoder::decode(
            encode_action_key(0x008A, 1),
            &state,
            &mut view_state,
            &registry,
        ),
        Some(SettingsEvent::UpdateOpenDownloadLinkRequested(
            "https://github.com/org/repo/releases/download/v1.0.0/pkg.zip".to_owned()
        ))
    );
    assert_eq!(
        SettingsActionDecoder::decode(
            encode_action_key(0x008A, 2),
            &state,
            &mut view_state,
            &registry,
        ),
        Some(SettingsEvent::UpdateOpenDownloadLinkRequested(
            "https://github.com/org/repo/releases/tag/v1.0.0".to_owned()
        ))
    );

    // 本地安装包折叠卡切换解码（默认折叠 -> true；展开后 -> false）。
    assert_eq!(
        SettingsActionDecoder::decode(
            SETTINGS_EXPANDER_LOCAL_PACKAGE_KEY,
            &state,
            &mut view_state,
            &registry,
        ),
        Some(SettingsEvent::UpdateLocalPackageToggled(true))
    );
    view_state.updates_runtime.local_package_expanded = true;
    assert_eq!(
        SettingsActionDecoder::decode(
            SETTINGS_EXPANDER_LOCAL_PACKAGE_KEY,
            &state,
            &mut view_state,
            &registry,
        ),
        Some(SettingsEvent::UpdateLocalPackageToggled(false))
    );

    // 本地安装包浏览、输入编辑与校验安装解码。
    assert_eq!(
        SettingsActionDecoder::decode(
            PathPickerDesc::browse_key(SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY),
            &state,
            &mut view_state,
            &registry,
        ),
        Some(SettingsEvent::UpdateBrowseLocalPackageRequested)
    );
    assert_eq!(
        SettingsActionDecoder::decode(
            encode_action_key(0x008B, 0),
            &state,
            &mut view_state,
            &registry,
        ),
        None
    );
    view_state.local_package_path_input = " /downloads/release.tar.gz ".to_owned();
    view_state.local_package_sha256_input = "   ".to_owned();
    assert_eq!(
        SettingsActionDecoder::decode(
            PathPickerDesc::input_key(SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY),
            &state,
            &mut view_state,
            &registry,
        ),
        Some(SettingsEvent::UpdateLocalPackagePathChanged(
            " /downloads/release.tar.gz ".to_owned()
        ))
    );
    assert_eq!(
        SettingsActionDecoder::decode(
            encode_action_key(0x008B, 0),
            &state,
            &mut view_state,
            &registry,
        ),
        Some(SettingsEvent::UpdateInstallLocalPackageRequested {
            path: "/downloads/release.tar.gz".to_owned(),
            expected_sha256: None,
        })
    );
    view_state.local_package_sha256_input = "deadbeef".to_owned();
    assert_eq!(
        SettingsActionDecoder::decode(
            SETTINGS_UPDATE_LOCAL_SHA256_INPUT_KEY,
            &state,
            &mut view_state,
            &registry,
        ),
        Some(SettingsEvent::UpdateLocalPackageSha256Changed(
            "deadbeef".to_owned()
        ))
    );
    assert_eq!(
        SettingsActionDecoder::decode(
            encode_action_key(0x008B, 0),
            &state,
            &mut view_state,
            &registry,
        ),
        Some(SettingsEvent::UpdateInstallLocalPackageRequested {
            path: "/downloads/release.tar.gz".to_owned(),
            expected_sha256: Some("deadbeef".to_owned()),
        })
    );
}

#[test]
fn bilingual_strings_and_search_cover_new_updates_and_mirror_restore_entries() {
    let en = SettingsStrings::for_locale(Locale::EnUs);
    let zh = SettingsStrings::for_locale(Locale::ZhCn);
    for (en_val, zh_val) in [
        (
            en.network_mirrors_restore_builtin,
            zh.network_mirrors_restore_builtin,
        ),
        (
            en.network_mirror_builtin_badge,
            zh.network_mirror_builtin_badge,
        ),
        (
            en.network_mirror_custom_badge,
            zh.network_mirror_custom_badge,
        ),
        (
            en.network_mirror_status_unreachable,
            zh.network_mirror_status_unreachable,
        ),
        (
            en.network_mirror_status_probing,
            zh.network_mirror_status_probing,
        ),
        (
            en.network_mirror_overview_label,
            zh.network_mirror_overview_label,
        ),
        (en.network_mirror_hosts_any, zh.network_mirror_hosts_any),
        (
            en.network_mirror_probe_detail_failed,
            zh.network_mirror_probe_detail_failed,
        ),
        (en.network_mirror_mode_label, zh.network_mirror_mode_label),
        (
            en.network_mirror_actions_label,
            zh.network_mirror_actions_label,
        ),
        (en.updates_status_paused, zh.updates_status_paused),
        (en.updates_btn_pause, zh.updates_btn_pause),
        (en.updates_btn_resume, zh.updates_btn_resume),
        (en.updates_btn_retry_download, zh.updates_btn_retry_download),
        (en.updates_btn_retry_check, zh.updates_btn_retry_check),
        (
            en.updates_manual_download_title,
            zh.updates_manual_download_title,
        ),
        (
            en.updates_local_package_title,
            zh.updates_local_package_title,
        ),
        (en.updates_btn_verify_install, zh.updates_btn_verify_install),
        (
            en.updates_local_unverified_title,
            zh.updates_local_unverified_title,
        ),
    ] {
        assert!(!en_val.trim().is_empty());
        assert!(!zh_val.trim().is_empty());
        assert_ne!(en_val, zh_val);
    }

    let registry = SettingsRegistry::with_default_modules();
    for (query, locale, expected_id) in [
        ("断点续传", Locale::ZhCn, "updates.check"),
        ("resume", Locale::EnUs, "updates.check"),
        ("手动下载", Locale::ZhCn, "updates.manual_download"),
        ("manual download", Locale::EnUs, "updates.manual_download"),
        ("离线安装包", Locale::ZhCn, "updates.local_package"),
        ("offline", Locale::EnUs, "updates.local_package"),
        ("恢复内置镜像", Locale::ZhCn, "network.mirrors"),
        ("restore", Locale::EnUs, "network.mirrors"),
    ] {
        let hits = SettingsSearchIndex::search(&registry, query, locale, 10);
        assert!(
            hits.iter().any(|h| h.item_id == expected_id),
            "query `{query}` ({locale:?}) should match `{expected_id}`, got: {hits:?}"
        );
    }
}

#[test]
fn appearance_theme_preview_card_selector_decodes_all_four_cards_and_keeps_legacy_select() {
    use super::view::{
        SETTINGS_SELECT_THEME_KEY, SETTINGS_THEME_CARD_DARK_KEY,
        SETTINGS_THEME_CARD_HIGH_CONTRAST_KEY, SETTINGS_THEME_CARD_LIGHT_KEY,
        SETTINGS_THEME_CARD_SYSTEM_KEY, SettingsActionDecoder,
    };
    use unbound_app::settings::select_option_key;

    let state = SettingsStore::default();
    let mut view_state = SettingsViewState::default();
    let registry = SettingsRegistry::with_default_modules();

    // 4 张横向主题预览卡依次解码为对应 ThemePreference。
    for (key, expected) in [
        (SETTINGS_THEME_CARD_DARK_KEY, ThemePreference::Dark),
        (SETTINGS_THEME_CARD_LIGHT_KEY, ThemePreference::Light),
        (
            SETTINGS_THEME_CARD_HIGH_CONTRAST_KEY,
            ThemePreference::HighContrast,
        ),
        (SETTINGS_THEME_CARD_SYSTEM_KEY, ThemePreference::System),
    ] {
        assert_eq!(
            SettingsActionDecoder::decode(key, &state, &mut view_state, &registry),
            Some(SettingsEvent::ThemeChanged(expected))
        );
    }

    // 保留历史下拉键兼容解码，避免破坏既有单测与外部调用方。
    for (idx, expected) in [
        (0, ThemePreference::System),
        (1, ThemePreference::Light),
        (2, ThemePreference::Dark),
        (3, ThemePreference::HighContrast),
    ] {
        assert_eq!(
            SettingsActionDecoder::decode(
                select_option_key(SETTINGS_SELECT_THEME_KEY, idx),
                &state,
                &mut view_state,
                &registry,
            ),
            Some(SettingsEvent::ThemeChanged(expected))
        );
    }

    // 确认 "appearance.theme" 搜索索引条目在双语环境下依然有效。
    let en_hits = SettingsSearchIndex::search(&registry, "theme", Locale::EnUs, 10);
    assert!(en_hits.iter().any(|h| h.item_id == "appearance.theme"));
    let zh_hits = SettingsSearchIndex::search(&registry, "主题", Locale::ZhCn, 10);
    assert!(zh_hits.iter().any(|h| h.item_id == "appearance.theme"));
}

#[test]
fn appearance_module_renders_four_theme_preview_cards_in_order_wraps_and_highlights_search() {
    use super::NoopSettingsHooks;
    use super::view::{
        SETTINGS_SELECT_THEME_KEY, SETTINGS_THEME_CARD_DARK_KEY,
        SETTINGS_THEME_CARD_HIGH_CONTRAST_KEY, SETTINGS_THEME_CARD_LIGHT_KEY,
        SETTINGS_THEME_CARD_SYSTEM_KEY, SettingsViewConfig, render_settings_view,
    };
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, mix_key,
    };
    use unbound_math::Vec2;
    use unbound_theme::Token;

    const ROOT_KEY: u64 = 0x9201_1201;

    struct ThemeSelectorTestApp {
        module: BuiltinSettingsModule,
    }

    impl Application for ThemeSelectorTestApp {
        type State = (SettingsStore, SettingsViewState, SettingsRegistry);

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            let state = SettingsStore::default();
            let mut vs = SettingsViewState::new();
            vs.active_module = SettingsModuleId::Builtin(self.module);
            (state, vs, SettingsRegistry::with_default_modules())
        }

        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut unbound_app::ViewBuilder<'_>) {
            let cfg = SettingsViewConfig::new(Locale::EnUs);
            let mut vs = state.1.clone();
            let mut hooks = NoopSettingsHooks;
            render_settings_view(ui, ROOT_KEY, &cfg, &state.0, &mut vs, &state.2, &mut hooks);
        }
    }

    // 1. 宽视口下 4 张主题预览卡按深色/浅色/高对比/跟随系统横向单行排列，且不再渲染旧下拉框。
    let mut rt = AppRuntime::new(
        ThemeSelectorTestApp {
            module: BuiltinSettingsModule::Appearance,
        },
        Vec2::new(1280.0, 900.0),
    );
    let _ = rt.frame(0.0);

    let dark_rect = rt
        .widget_rect(SETTINGS_THEME_CARD_DARK_KEY)
        .expect("dark theme preview card must render");
    let light_rect = rt
        .widget_rect(SETTINGS_THEME_CARD_LIGHT_KEY)
        .expect("light theme preview card must render");
    let hc_rect = rt
        .widget_rect(SETTINGS_THEME_CARD_HIGH_CONTRAST_KEY)
        .expect("high-contrast theme preview card must render");
    let system_rect = rt
        .widget_rect(SETTINGS_THEME_CARD_SYSTEM_KEY)
        .expect("system tri-split theme preview card must render");

    assert!(dark_rect.origin.x < light_rect.origin.x);
    assert!(light_rect.origin.x < hc_rect.origin.x);
    assert!(hc_rect.origin.x < system_rect.origin.x);
    assert!((dark_rect.origin.y - system_rect.origin.y).abs() < 1.0);
    assert!(
        rt.widget_rect(SETTINGS_SELECT_THEME_KEY).is_none(),
        "legacy theme dropdown must be removed from Appearance module"
    );

    // 2. 搜索高亮 "appearance.theme" 时高亮 4 卡选择器外层容器。
    let app_mod_key = mix_key(ROOT_KEY, 0xa99e_a200);
    let selector_key = mix_key(app_mod_key, 0x100);
    rt.state_mut().1.highlighted_item_id = Some("appearance.theme".to_owned());
    rt.request_full_rebuild();
    let _ = rt.frame(0.016);
    let selector_node = rt
        .world()
        .get(
            rt.world()
                .find_key(selector_key)
                .expect("selector container must exist"),
        )
        .expect("selector node must exist");
    assert_eq!(
        selector_node.desc.border_color,
        u32::from(Token::CARD_BORDER.raw())
    );
    assert!((selector_node.desc.border_width - 1.0).abs() < 1e-4);
    assert_eq!(
        selector_node.desc.outline_color,
        u32::from(Token::PRIMARY.raw())
    );
    assert!((selector_node.desc.outline_width - 2.0).abs() < 1e-4);
    assert_eq!(
        selector_node.desc.resolved_outline_z_offset(),
        unbound_abi::OUTLINE_Z_ELEVATED.as_u16_clamped()
    );

    // 3. 窄视口下 4 卡选择器自动折行。
    let mut rt_narrow = AppRuntime::new(
        ThemeSelectorTestApp {
            module: BuiltinSettingsModule::Appearance,
        },
        Vec2::new(640.0, 900.0),
    );
    let _ = rt_narrow.frame(0.0);
    let narrow_dark = rt_narrow
        .widget_rect(SETTINGS_THEME_CARD_DARK_KEY)
        .expect("dark card must render on narrow viewport");
    let narrow_system = rt_narrow
        .widget_rect(SETTINGS_THEME_CARD_SYSTEM_KEY)
        .expect("system card must render on narrow viewport");
    assert!(
        narrow_system.origin.y > narrow_dark.origin.y + 10.0,
        "4-card theme selector should wrap across rows on narrow viewports"
    );

    // 4. Background 模块在非吸顶模式下由滚动列首位统一渲染单张实时预览卡，并屏蔽子模块重复渲染。
    let mut rt_bg = AppRuntime::new(
        ThemeSelectorTestApp {
            module: BuiltinSettingsModule::Background,
        },
        Vec2::new(1280.0, 900.0),
    );
    let _ = rt_bg.frame(0.0);
    let unified_preview_key = mix_key(ROOT_KEY, 0xc017_a003);
    let bg_mod_key = mix_key(ROOT_KEY, 0xbac4_0000);
    assert!(
        rt_bg
            .widget_rect(mix_key(unified_preview_key, 0x0))
            .is_some(),
        "Background module must render unified live preview card at scroll column lead"
    );
    assert!(
        rt_bg.widget_rect(mix_key(bg_mod_key, 0x0)).is_none(),
        "Background module must suppress duplicate inline preview card"
    );

    // 5. Appearance 模块不再在顶部渲染冗余的孤立预览卡（下方已有 4 张主题预览选择卡）。
    let preview_key = mix_key(ROOT_KEY, 0xc017_a003);
    assert!(
        rt.widget_rect(mix_key(preview_key, 0x0)).is_none(),
        "Appearance module must omit redundant standalone hero preview card"
    );
}

#[test]
fn settings_sidebar_aligns_win11_40px_pitch_and_12px_symmetric_inset() {
    use super::NoopSettingsHooks;
    use super::view::{
        SETTINGS_SEARCH_INPUT_KEY, SettingsViewConfig, encode_action_key, render_settings_view,
    };
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, mix_key,
    };
    use unbound_math::Vec2;

    const ROOT_KEY: u64 = 0x9201_51de;

    struct SidebarTestApp;
    impl Application for SidebarTestApp {
        type State = (SettingsStore, SettingsViewState, SettingsRegistry);

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            (
                SettingsStore::default(),
                SettingsViewState::new(),
                SettingsRegistry::with_default_modules(),
            )
        }

        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut unbound_app::ViewBuilder<'_>) {
            let cfg = SettingsViewConfig::new(Locale::EnUs);
            let mut vs = state.1.clone();
            let mut hooks = NoopSettingsHooks;
            render_settings_view(ui, ROOT_KEY, &cfg, &state.0, &mut vs, &state.2, &mut hooks);
        }
    }

    let mut rt = AppRuntime::new(SidebarTestApp, Vec2::new(1280.0, 900.0));
    let _ = rt.frame(0.0);

    let sidebar_key = mix_key(ROOT_KEY, 0x51de_ba20);
    let sidebar_rect = rt
        .widget_rect(sidebar_key)
        .expect("settings sidebar must render on wide viewport");
    let title_rect = rt
        .widget_rect(mix_key(sidebar_key, 0x1))
        .expect("sidebar title must render");
    let search_rect = rt
        .widget_rect(SETTINGS_SEARCH_INPUT_KEY)
        .expect("sidebar search input must render");

    // 导航项高 36px + 项间距 4px = 40px Win11 标准节距。
    let nav0 = rt
        .widget_rect(encode_action_key(0x0001, 0))
        .expect("first nav item must render");
    let nav1 = rt
        .widget_rect(encode_action_key(0x0001, 1))
        .expect("second nav item must render");

    // 侧栏容器不绘制四边外边框，统一使用 SETTINGS_SIDEBAR_PADDING_X = 12px 左右对称内边距，
    // 标题、搜索框与导航选中胶囊左右边缘严格齐平。
    let sidebar_node = rt
        .world()
        .find_key(sidebar_key)
        .map(|id| rt.world().node(id))
        .expect("settings sidebar node must exist");
    assert!(
        sidebar_node.desc.border_width.abs() < 1e-4,
        "settings sidebar must have no outer border, got {}",
        sidebar_node.desc.border_width
    );
    let expected_inset = unbound_theme::typography::geometry::SETTINGS_SIDEBAR_PADDING_X;
    assert!(
        (nav0.origin.x - (sidebar_rect.origin.x + expected_inset)).abs() < 1.0,
        "nav item x ({}) should be sidebar.x ({}) + {expected_inset} (12px padding, no outer border)",
        nav0.origin.x,
        sidebar_rect.origin.x
    );
    let right_inset = sidebar_rect.max().x - nav0.max().x;
    assert!(
        (right_inset - expected_inset).abs() < 1.0,
        "nav item right inset ({right_inset}) should be symmetric with left inset ({expected_inset})"
    );
    assert!(
        (title_rect.origin.x - nav0.origin.x).abs() < 1.0,
        "sidebar title x ({}) should align with nav capsule left edge ({})",
        title_rect.origin.x,
        nav0.origin.x
    );
    // 搜索框位于宽屏左侧边栏标题下方（#2871），验证其左缘与导航胶囊严格齐平且完整落在侧栏净宽内。
    assert!(
        (search_rect.origin.x - nav0.origin.x).abs() < 1.0
            && (sidebar_rect.max().x - search_rect.max().x - expected_inset).abs() < 1.0,
        "sidebar search bar (x={}, max_x={}) should align with nav capsule (x={}) and sidebar right inset ({expected_inset}, sidebar max_x={})",
        search_rect.origin.x,
        search_rect.max().x,
        nav0.origin.x,
        sidebar_rect.max().x
    );
    assert!(
        ((nav1.origin.y - nav0.origin.y) - 40.0).abs() < 1.0,
        "sidebar nav pitch should be 40.0px, got {}",
        nav1.origin.y - nav0.origin.y
    );
}

#[test]
fn effective_window_backdrop_suspends_dwm_in_all_custom_modes_and_restores() {
    let mut state = SettingsStore::default();
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::ThemeChanged(ThemePreference::Dark),
    );
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::BackdropChanged(BackdropPreference::Tabbed),
    );
    {
        let mut bg = store_background_settings(&state);
        bg.mode = BackgroundMode::None;
        store_set_background_settings(&mut state, &bg);
    }

    assert_eq!(
        store_effective_window_backdrop(&state, unbound_theme::ThemeKind::Dark, true),
        unbound_platform::WindowBackdropMaterial::Tabbed
    );

    let mut ctx = unbound_app::AppContext::new(unbound_math::Vec2::new(1280.0, 800.0));
    super::event::apply_settings_to_context(&state, &mut ctx, true, None);
    assert_eq!(
        ctx.backdrop(),
        Some(unbound_platform::WindowBackdropMaterial::Tabbed)
    );

    // 双层叠加语义：全部自定义背景模式在半透明（opacity < 1.0）时保留底层 DWM 后景；
    // 仅在完全不透明（opacity == 1.0）时安全挂起运行期 DWM 后景，且绝不改写 store_backdrop_preference(&state)。
    for mode in [
        BackgroundMode::Picture,
        BackgroundMode::SolidColor,
        BackgroundMode::Slideshow,
        BackgroundMode::LiveMotion,
        BackgroundMode::Video,
    ] {
        let mut semi_bg = store_background_settings(&state).clone();
        semi_bg.mode = mode;
        semi_bg.opacity = 0.5;
        apply_event(
            &mut state,
            &mut SettingsViewState::default(),
            &SettingsEvent::BackgroundChanged(semi_bg),
        );
        assert_eq!(
            store_effective_window_backdrop(&state, unbound_theme::ThemeKind::Dark, true),
            unbound_platform::WindowBackdropMaterial::Tabbed
        );
        super::event::apply_settings_to_context(&state, &mut ctx, true, None);
        assert_eq!(
            ctx.backdrop(),
            Some(unbound_platform::WindowBackdropMaterial::Tabbed)
        );

        let mut opaque_bg = store_background_settings(&state).clone();
        opaque_bg.mode = mode;
        opaque_bg.opacity = 1.0;
        apply_event(
            &mut state,
            &mut SettingsViewState::default(),
            &SettingsEvent::BackgroundChanged(opaque_bg),
        );
        assert_eq!(
            store_effective_window_backdrop(&state, unbound_theme::ThemeKind::Dark, true),
            unbound_platform::WindowBackdropMaterial::None
        );
        super::event::apply_settings_to_context(&state, &mut ctx, true, None);
        assert_eq!(
            ctx.backdrop(),
            Some(unbound_platform::WindowBackdropMaterial::None)
        );
        assert_eq!(
            store_backdrop_preference(&state),
            BackdropPreference::Tabbed
        );
    }

    // 切回 None 时无损恢复先前保存的 Tabbed 后景材质。
    let mut back_bg = store_background_settings(&state).clone();
    back_bg.mode = BackgroundMode::None;
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::BackgroundChanged(back_bg),
    );
    assert_eq!(
        store_effective_window_backdrop(&state, unbound_theme::ThemeKind::Dark, true),
        unbound_platform::WindowBackdropMaterial::Tabbed
    );
    super::event::apply_settings_to_context(&state, &mut ctx, true, None);
    assert_eq!(
        ctx.backdrop(),
        Some(unbound_platform::WindowBackdropMaterial::Tabbed)
    );
    assert_eq!(
        store_backdrop_preference(&state),
        BackdropPreference::Tabbed
    );
}

#[test]
fn search_index_places_backdrop_and_blur_under_background_module() {
    let registry = SettingsRegistry::with_default_modules();
    let appearance = registry
        .find_module(&SettingsModuleId::Builtin(
            BuiltinSettingsModule::Appearance,
        ))
        .expect("appearance module must exist");
    assert!(
        appearance
            .items
            .iter()
            .all(|item| item.item_id != "appearance.backdrop"),
        "appearance.backdrop must move out of Appearance module"
    );

    let background = registry
        .find_module(&SettingsModuleId::Builtin(
            BuiltinSettingsModule::Background,
        ))
        .expect("background module must exist");
    assert!(
        background
            .items
            .iter()
            .any(|item| item.item_id == "appearance.backdrop")
    );
    assert!(
        background
            .items
            .iter()
            .any(|item| item.item_id == "background.blur")
    );

    for (query, locale) in [
        ("mica", Locale::EnUs),
        ("云母", Locale::ZhCn),
        ("后景", Locale::ZhCn),
    ] {
        let hits = SettingsSearchIndex::search(&registry, query, locale, 10);
        assert!(!hits.is_empty(), "query {query} must return hits");
        assert_eq!(hits[0].item_id, "appearance.backdrop");
        assert_eq!(
            hits[0].module_id,
            SettingsModuleId::Builtin(BuiltinSettingsModule::Background)
        );
    }

    for (query, locale) in [("blur", Locale::EnUs), ("背景模糊", Locale::ZhCn)] {
        let hits = SettingsSearchIndex::search(&registry, query, locale, 10);
        assert!(!hits.is_empty(), "query {query} must return hits");
        assert_eq!(hits[0].item_id, "background.blur");
        assert_eq!(
            hits[0].module_id,
            SettingsModuleId::Builtin(BuiltinSettingsModule::Background)
        );
    }
}

#[test]
fn action_decoder_decodes_bg_blur_presets_and_updates_state() {
    use super::view::{BG_BLUR_PRESETS, SETTINGS_SELECT_BG_BLUR_KEY, SettingsActionDecoder};

    let registry = SettingsRegistry::with_default_modules();
    let mut state = SettingsStore::default();
    {
        let mut bg = store_background_settings(&state);
        bg.mode = BackgroundMode::Slideshow;
        store_set_background_settings(&mut state, &bg);
    }
    let mut view_state = SettingsViewState::default();

    for (idx, &expected_blur) in BG_BLUR_PRESETS.iter().enumerate() {
        let key = unbound_app::select_option_key(SETTINGS_SELECT_BG_BLUR_KEY, idx);
        let ev = SettingsActionDecoder::decode(key, &state, &mut view_state, &registry);
        let Some(SettingsEvent::BackgroundChanged(next_bg)) = ev else {
            panic!("expected BackgroundChanged for blur preset idx {idx}");
        };
        assert!((next_bg.blur_strength - expected_blur).abs() < 1e-6);
        apply_event(
            &mut state,
            &mut SettingsViewState::default(),
            &SettingsEvent::BackgroundChanged(next_bg),
        );
        assert!((store_background_settings(&state).blur_strength - expected_blur).abs() < 1e-6);
    }
}

#[test]
fn effective_window_backdrop_respects_high_contrast_and_system_transparency_gate() {
    let mut state = SettingsStore::default();
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::BackdropChanged(BackdropPreference::Mica),
    );
    {
        let mut bg = store_background_settings(&state);
        bg.mode = BackgroundMode::None;
        store_set_background_settings(&mut state, &bg);
    }

    // 高对比度主题下即使系统透明开启且处于 None（无上层内容），窗口后景也必须降级为 None。
    assert_eq!(
        store_effective_window_backdrop(&state, ThemeKind::HighContrast, true),
        unbound_platform::WindowBackdropMaterial::None
    );
    // 系统关闭透明效果时，窗口后景必须降级为 None。
    assert_eq!(
        store_effective_window_backdrop(&state, ThemeKind::Dark, false),
        unbound_platform::WindowBackdropMaterial::None
    );

    let mut ctx = unbound_app::AppContext::new(unbound_math::Vec2::new(1280.0, 800.0));
    ctx.set_transparency_enabled(true);
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::ThemeChanged(ThemePreference::HighContrast),
    );
    super::event::apply_settings_to_context(&state, &mut ctx, false, None);
    assert_eq!(ctx.theme, ThemeKind::HighContrast);
    assert_eq!(
        ctx.backdrop(),
        Some(unbound_platform::WindowBackdropMaterial::None)
    );
    assert_eq!(store_backdrop_preference(&state), BackdropPreference::Mica);

    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::ThemeChanged(ThemePreference::Dark),
    );
    ctx.set_transparency_enabled(false);
    super::event::apply_settings_to_context(&state, &mut ctx, true, None);
    assert_eq!(ctx.theme, ThemeKind::Dark);
    assert_eq!(
        ctx.backdrop(),
        Some(unbound_platform::WindowBackdropMaterial::None)
    );
    assert_eq!(store_backdrop_preference(&state), BackdropPreference::Mica);
}

#[test]
fn action_decoder_decodes_kind_bg_blur_preset_keys() {
    use super::view::{
        BG_BLUR_PRESETS, KIND_BG_BLUR_PRESET, SettingsActionDecoder, encode_action_key,
    };

    let registry = SettingsRegistry::with_default_modules();
    let mut state = SettingsStore::default();
    {
        let mut bg = store_background_settings(&state);
        bg.mode = BackgroundMode::Picture;
        store_set_background_settings(&mut state, &bg);
    }
    let mut view_state = SettingsViewState::default();

    for (idx, &expected_blur) in BG_BLUR_PRESETS.iter().enumerate() {
        let key = encode_action_key(KIND_BG_BLUR_PRESET, idx as u32);
        let ev = SettingsActionDecoder::decode(key, &state, &mut view_state, &registry);
        let Some(SettingsEvent::BackgroundChanged(next_bg)) = ev else {
            panic!("expected BackgroundChanged for KIND_BG_BLUR_PRESET idx {idx}");
        };
        assert!((next_bg.blur_strength - expected_blur).abs() < 1e-6);
        apply_event(
            &mut state,
            &mut SettingsViewState::default(),
            &SettingsEvent::BackgroundChanged(next_bg),
        );
        assert!((store_background_settings(&state).blur_strength - expected_blur).abs() < 1e-6);
    }

    // 越界 payload 必须安全返回 None。
    let oob = encode_action_key(KIND_BG_BLUR_PRESET, BG_BLUR_PRESETS.len() as u32);
    assert!(SettingsActionDecoder::decode(oob, &state, &mut view_state, &registry).is_none());
}

#[test]
fn prompts_and_behavior_serde_roundtrip_persists_only_persistent_and_syncs_devtools_policy() {
    use unbound_app::prompt_decisions::{
        PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY, PromptDescriptor, PromptDisplayPlacement,
        PromptSuppressionScope,
    };
    use unbound_app::{AppContext, DevToolsPolicy};

    let mut registry = SettingsRegistry::with_default_modules();
    registry.register_prompt_decision(
        PromptDescriptor::new("app.confirm.export", "Confirm export", "确认导出")
            .action("overwrite", "Overwrite", "覆盖")
            .action("skip", "Skip", "跳过")
            .scope(PromptSuppressionScope::Persistent)
            .placement(PromptDisplayPlacement::GenericList),
    );
    registry.register_prompt_decision(
        PromptDescriptor::new("app.session.paste", "Large paste", "大文本粘贴")
            .action("paste", "Paste", "粘贴")
            .scope(PromptSuppressionScope::SessionOnly)
            .placement(PromptDisplayPlacement::GenericList),
    );

    let mut state = SettingsStore::default();
    assert_eq!(store_devtools_policy(&state), DevToolsPolicy::Enabled);
    assert!(store_devtools_policy(&state).injects_context_menu_item());
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::WindowCloseBehaviorChanged(Some(
            PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY.to_owned(),
        )),
    );
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::PromptDecisionChanged {
            prompt_id: "app.confirm.export".to_owned(),
            action_id: "overwrite".to_owned(),
            scope: PromptSuppressionScope::Persistent,
        },
    );
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::PromptDecisionChanged {
            prompt_id: "app.session.paste".to_owned(),
            action_id: "paste".to_owned(),
            scope: PromptSuppressionScope::SessionOnly,
        },
    );
    // NeverSuppress 必须被存储层拒绝且不改变状态。
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::PromptDecisionChanged {
            prompt_id: "app.danger.wipe".to_owned(),
            action_id: "wipe".to_owned(),
            scope: PromptSuppressionScope::NeverSuppress,
        },
    );
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::DevToolsPolicyChanged(DevToolsPolicy::HotkeyOnly),
    );

    assert!(
        !store_prompt_decision_store(&state, &PromptDecisionStore::default())
            .contains("app.danger.wipe")
    );
    assert_eq!(store_devtools_policy(&state), DevToolsPolicy::HotkeyOnly);

    // serde 往返：仅持久化 Persistent 决策与 DevToolsPolicy，SessionOnly 绝不落盘。
    let json = state
        .to_json_string_pretty()
        .expect("SettingsStore must serialize");
    assert!(json.contains("app.confirm.export"));
    assert!(!json.contains("app.session.paste"));

    let restored_val: serde_json::Value =
        serde_json::from_str(&json).expect("SettingsStore json must parse");
    let restored = SettingsStore::from_json_value_with_migrations(
        restored_val,
        &MigrationPipeline::new(unbound_settings_core::CURRENT_SCHEMA_VERSION),
    )
    .expect("SettingsStore must deserialize")
    .store;
    assert_eq!(
        store_prompt_decision_store(&restored, &PromptDecisionStore::default())
            .window_close_action(),
        Some(PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY)
    );
    assert_eq!(
        store_prompt_decision_store(&restored, &PromptDecisionStore::default())
            .get("app.confirm.export"),
        Some("overwrite")
    );
    assert_eq!(
        store_prompt_decision_store(&restored, &PromptDecisionStore::default())
            .get("app.session.paste"),
        None
    );
    assert_eq!(store_devtools_policy(&restored), DevToolsPolicy::HotkeyOnly);

    // apply_settings_to_context 必须同步 DevToolsPolicy 到 AppContext。
    let mut ctx = AppContext::new(unbound_math::Vec2::new(1280.0, 800.0));
    super::apply_settings_to_context(&restored, &mut ctx, true, None);
    assert_eq!(ctx.devtools_policy, DevToolsPolicy::HotkeyOnly);
}

#[test]
fn prompts_and_behavior_section1_select_clear_orphan_and_wysiwyg_clear_all() {
    use unbound_app::prompt_decisions::{
        PROMPT_ACTION_WINDOW_CLOSE_EXIT, PromptDescriptor, PromptDisplayPlacement,
        PromptSuppressionScope,
    };
    use unbound_app::settings::select_option_key;

    use super::{
        SETTINGS_PROMPT_CLEAR_ALL_KEY, SettingsActionDecoder, settings_prompt_decision_clear_key,
        settings_prompt_decision_select_key,
    };

    let mut registry = SettingsRegistry::with_default_modules();
    registry.register_prompt_decision(
        PromptDescriptor::new("app.confirm.export", "Confirm export", "确认导出")
            .action("overwrite", "Overwrite", "覆盖")
            .action("skip", "Skip", "跳过")
            .scope(PromptSuppressionScope::Persistent)
            .placement(PromptDisplayPlacement::GenericList),
    );

    let mut state = SettingsStore::default();
    let mut view_state = SettingsViewState::new();
    view_state.navigate_to(BuiltinSettingsModule::PromptsAndBehavior, None);

    // 写入 1 条 DedicatedControl（unbound.window.close）、1 条已注册 GenericList、1 条未注册残留旧键。
    apply_event(
        &mut state,
        &mut view_state,
        &SettingsEvent::PromptDecisionChanged {
            prompt_id: PROMPT_ID_WINDOW_CLOSE.to_owned(),
            action_id: PROMPT_ACTION_WINDOW_CLOSE_EXIT.to_owned(),
            scope: PromptSuppressionScope::Persistent,
        },
    );
    apply_event(
        &mut state,
        &mut view_state,
        &SettingsEvent::PromptDecisionChanged {
            prompt_id: "app.confirm.export".to_owned(),
            action_id: "overwrite".to_owned(),
            scope: PromptSuppressionScope::Persistent,
        },
    );
    apply_event(
        &mut state,
        &mut view_state,
        &SettingsEvent::PromptDecisionChanged {
            prompt_id: "legacy.orphan.key".to_owned(),
            action_id: "allow".to_owned(),
            scope: PromptSuppressionScope::Persistent,
        },
    );

    // 通用列表仅含 2 条（按字典序：0 = app.confirm.export, 1 = legacy.orphan.key），不含 DedicatedControl。
    assert_eq!(
        store_prompt_decision_store(&state, &view_state.session_prompt_decisions)
            .generic_list_count(registry.prompt_decisions()),
        2
    );

    // 1. 通过 Select 下拉改选第 0 行的第 1 个合法动作（"skip"）。
    let select0_key = settings_prompt_decision_select_key(0);
    let ev_change = SettingsActionDecoder::decode(
        select_option_key(select0_key, 1),
        &state,
        &mut view_state,
        &registry,
    )
    .expect("selecting registered action must decode");
    assert_eq!(
        ev_change,
        SettingsEvent::PromptDecisionChanged {
            prompt_id: "app.confirm.export".to_owned(),
            action_id: "skip".to_owned(),
            scope: PromptSuppressionScope::Persistent,
        }
    );
    apply_event(&mut state, &mut view_state, &ev_change);
    assert_eq!(
        store_prompt_decision_store(&state, &view_state.session_prompt_decisions)
            .get("app.confirm.export"),
        Some("skip")
    );

    // 2. 点击未注册残留旧键（第 1 行）的「清除」按钮。
    let ev_clear_orphan = SettingsActionDecoder::decode(
        settings_prompt_decision_clear_key(1),
        &state,
        &mut view_state,
        &registry,
    )
    .expect("clearing unregistered orphan key must decode");
    assert_eq!(
        ev_clear_orphan,
        SettingsEvent::PromptDecisionForgotten("legacy.orphan.key".to_owned())
    );
    apply_event(&mut state, &mut view_state, &ev_clear_orphan);
    assert!(
        !store_prompt_decision_store(&state, &view_state.session_prompt_decisions)
            .contains("legacy.orphan.key")
    );

    // 3. 点击「清空全部决策」：所见即所清，清空剩余通用项但绝不重置 unbound.window.close！
    let ev_clear_all = SettingsActionDecoder::decode(
        SETTINGS_PROMPT_CLEAR_ALL_KEY,
        &state,
        &mut view_state,
        &registry,
    )
    .expect("clear all decisions must decode when generic list non-empty");
    apply_event(&mut state, &mut view_state, &ev_clear_all);
    assert_eq!(
        store_prompt_decision_store(&state, &view_state.session_prompt_decisions)
            .generic_list_count(registry.prompt_decisions()),
        0
    );
    assert_eq!(
        store_prompt_decision_store(&state, &view_state.session_prompt_decisions)
            .window_close_action(),
        Some(PROMPT_ACTION_WINDOW_CLOSE_EXIT),
        "Clear all decisions must never clear DedicatedControl unbound.window.close"
    );

    // 4. 再次切回「每次询问（移除记忆）」选项（最后一项 index = actions.len()）。
    apply_event(
        &mut state,
        &mut view_state,
        &SettingsEvent::PromptDecisionChanged {
            prompt_id: "app.confirm.export".to_owned(),
            action_id: "overwrite".to_owned(),
            scope: PromptSuppressionScope::Persistent,
        },
    );
    let ev_ask = SettingsActionDecoder::decode(
        select_option_key(settings_prompt_decision_select_key(0), 2),
        &state,
        &mut view_state,
        &registry,
    )
    .expect("selecting Ask every time must decode to PromptDecisionForgotten");
    assert_eq!(
        ev_ask,
        SettingsEvent::PromptDecisionForgotten("app.confirm.export".to_owned())
    );
    apply_event(&mut state, &mut view_state, &ev_ask);
    assert!(
        !store_prompt_decision_store(&state, &view_state.session_prompt_decisions)
            .contains("app.confirm.export")
    );
}

#[test]
fn prompts_and_behavior_section2_controls_conditional_visibility_and_extension_slots() {
    use unbound_app::prompt_decisions::{
        PROMPT_ACTION_WINDOW_CLOSE_EXIT, PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY,
    };
    use unbound_app::settings::select_option_key;
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DevToolsPolicy, DirtyFlags, EventOutcome,
    };
    use unbound_math::Vec2;

    use super::{
        SETTINGS_DEVTOOLS_OPEN_KEY, SETTINGS_SELECT_DEVTOOLS_POLICY_KEY,
        SETTINGS_SELECT_WINDOW_CLOSE_KEY, SettingsActionDecoder, SettingsExtensionSlot,
        SettingsRenderHooks, SettingsViewConfig, render_settings_view,
    };

    const ROOT_KEY: u64 = 0x5E77_9101;
    const EXTRA_SLOT_KEY: u64 = 0x5E77_9102;
    const FOOTER_SLOT_KEY: u64 = 0x5E77_9103;

    struct SlotTestHooks;
    impl SettingsRenderHooks for SlotTestHooks {
        fn render_slot(
            &mut self,
            page: &mut unbound_app::settings::SettingsPage<'_, '_>,
            slot: SettingsExtensionSlot<'_>,
            _store: &SettingsStore,
        ) {
            match slot {
                SettingsExtensionSlot::ModuleExtraOptions(
                    BuiltinSettingsModule::PromptsAndBehavior,
                ) => {
                    page.custom_block(EXTRA_SLOT_KEY ^ 0x100, |view| {
                        view.text_muted(EXTRA_SLOT_KEY, "Host extra option", 12.0);
                    });
                }
                SettingsExtensionSlot::ModuleFooterSections(
                    BuiltinSettingsModule::PromptsAndBehavior,
                ) => {
                    page.custom_block(FOOTER_SLOT_KEY ^ 0x100, |view| {
                        view.text_muted(FOOTER_SLOT_KEY, "Host footer section", 12.0);
                    });
                }
                _ => {}
            }
        }
    }

    struct PromptsBehaviorApp {
        state: SettingsStore,
        view_state: SettingsViewState,
        registry: SettingsRegistry,
        supports_window_close: bool,
    }

    impl Application for PromptsBehaviorApp {
        type State = (SettingsStore, SettingsViewState, SettingsRegistry, bool);

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            (
                clone_store_for_test(&self.state),
                self.view_state.clone(),
                self.registry.clone(),
                self.supports_window_close,
            )
        }

        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut unbound_app::ViewBuilder<'_>) {
            let cfg = SettingsViewConfig::new(Locale::ZhCn).with_window_close_policy(state.3);
            let mut vs = state.1.clone();
            let mut hooks = SlotTestHooks;
            render_settings_view(ui, ROOT_KEY, &cfg, &state.0, &mut vs, &state.2, &mut hooks);
        }
    }

    let mut vs = SettingsViewState::new();
    vs.navigate_to(BuiltinSettingsModule::PromptsAndBehavior, None);

    // 1. 宿主未声明支持关窗策略（default = false）：隐藏关窗 Select；DevTools 为 Enabled 时展示「打开 (F12)」。
    let mut rt_hidden = AppRuntime::new(
        PromptsBehaviorApp {
            state: SettingsStore::default(),
            view_state: vs.clone(),
            registry: SettingsRegistry::with_default_modules(),
            supports_window_close: false,
        },
        Vec2::new(1280.0, 900.0),
    );
    let _ = rt_hidden.frame(0.0);
    assert!(
        rt_hidden
            .widget_rect(SETTINGS_SELECT_WINDOW_CLOSE_KEY)
            .is_none(),
        "Window close Select must be hidden when host does not declare supports_window_close_policy"
    );
    assert!(
        rt_hidden
            .widget_rect(SETTINGS_SELECT_DEVTOOLS_POLICY_KEY)
            .is_some(),
        "DevTools policy Select must render"
    );
    assert!(
        rt_hidden.widget_rect(SETTINGS_DEVTOOLS_OPEN_KEY).is_some(),
        "Open (F12) button must render when DevToolsPolicy != Disabled"
    );
    assert!(
        rt_hidden.widget_rect(EXTRA_SLOT_KEY).is_some(),
        "ModuleExtraOptions(PromptsAndBehavior) extension slot must render"
    );
    assert!(
        rt_hidden.widget_rect(FOOTER_SLOT_KEY).is_some(),
        "ModuleFooterSections(PromptsAndBehavior) extension slot must render"
    );

    // 2. 宿主声明支持关窗策略且 DevTools 为 Disabled：展示关窗 Select，隐藏「打开 (F12)」按钮。
    let mut disabled_state = SettingsStore::default();
    apply_event(
        &mut disabled_state,
        &mut SettingsViewState::default(),
        &SettingsEvent::DevToolsPolicyChanged(DevToolsPolicy::Disabled),
    );
    let mut rt_shown = AppRuntime::new(
        PromptsBehaviorApp {
            state: clone_store_for_test(&disabled_state),
            view_state: vs.clone(),
            registry: SettingsRegistry::with_default_modules(),
            supports_window_close: true,
        },
        Vec2::new(1280.0, 900.0),
    );
    let _ = rt_shown.frame(0.0);
    assert!(
        rt_shown
            .widget_rect(SETTINGS_SELECT_WINDOW_CLOSE_KEY)
            .is_some(),
        "Window close Select must render when supports_window_close_policy is true"
    );
    assert!(
        rt_shown.widget_rect(SETTINGS_DEVTOOLS_OPEN_KEY).is_none(),
        "Open (F12) button must be hidden when DevToolsPolicy == Disabled"
    );

    // 3. 验证 Select 解码与归约：关窗行为与 DevTools 策略 + Open (F12) 事件。
    let registry = SettingsRegistry::with_default_modules();
    let mut state = SettingsStore::default();
    let ev_tray = SettingsActionDecoder::decode(
        select_option_key(SETTINGS_SELECT_WINDOW_CLOSE_KEY, 1),
        &state,
        &mut vs,
        &registry,
    )
    .expect("minimize_to_tray option must decode");
    assert_eq!(
        ev_tray,
        SettingsEvent::WindowCloseBehaviorChanged(Some(
            PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY.to_owned()
        ))
    );
    apply_event(&mut state, &mut vs, &ev_tray);
    assert_eq!(
        store_prompt_decision_store(&state, &vs.session_prompt_decisions).window_close_action(),
        Some(PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY)
    );

    let ev_exit = SettingsActionDecoder::decode(
        select_option_key(SETTINGS_SELECT_WINDOW_CLOSE_KEY, 2),
        &state,
        &mut vs,
        &registry,
    )
    .expect("exit option must decode");
    apply_event(&mut state, &mut vs, &ev_exit);
    assert_eq!(
        store_prompt_decision_store(&state, &vs.session_prompt_decisions).window_close_action(),
        Some(PROMPT_ACTION_WINDOW_CLOSE_EXIT)
    );

    let ev_open_enabled =
        SettingsActionDecoder::decode(SETTINGS_DEVTOOLS_OPEN_KEY, &state, &mut vs, &registry);
    assert_eq!(ev_open_enabled, Some(SettingsEvent::DevToolsOpenRequested));

    let ev_disable = SettingsActionDecoder::decode(
        select_option_key(SETTINGS_SELECT_DEVTOOLS_POLICY_KEY, 2),
        &state,
        &mut vs,
        &registry,
    )
    .expect("DevTools Disabled option must decode");
    apply_event(&mut state, &mut SettingsViewState::default(), &ev_disable);
    assert_eq!(store_devtools_policy(&state), DevToolsPolicy::Disabled);
    assert_eq!(
        SettingsActionDecoder::decode(SETTINGS_DEVTOOLS_OPEN_KEY, &state, &mut vs, &registry),
        None
    );
}

#[test]
fn prompts_and_behavior_bilingual_search_covers_builtin_and_registered_descriptors() {
    use unbound_app::prompt_decisions::{
        PromptDescriptor, PromptDisplayPlacement, PromptSuppressionScope,
    };

    let mut registry = SettingsRegistry::with_default_modules();
    registry.register_prompt_decision(
        PromptDescriptor::new(
            "app.confirm.export_archive",
            "Confirm archive export",
            "确认导出归档包",
        )
        .description("Ask before exporting archive", "导出归档文件前询问")
        .action("export", "Export", "导出")
        .scope(PromptSuppressionScope::Persistent)
        .placement(PromptDisplayPlacement::GenericList)
        .keywords(["archive", "归档"]),
    );

    for (query, locale, expected_item_id) in [
        (
            "提示",
            Locale::ZhCn,
            "prompts_and_behavior.remembered_decisions",
        ),
        (
            "关闭主窗口",
            Locale::ZhCn,
            "prompts_and_behavior.window_close",
        ),
        ("调试工具", Locale::ZhCn, "prompts_and_behavior.devtools"),
        ("DevTools", Locale::EnUs, "prompts_and_behavior.devtools"),
        (
            "确认导出归档包",
            Locale::ZhCn,
            "prompts_and_behavior.decision.app.confirm.export_archive",
        ),
        (
            "archive export",
            Locale::EnUs,
            "prompts_and_behavior.decision.app.confirm.export_archive",
        ),
    ] {
        let hits = SettingsSearchIndex::search(&registry, query, locale, 8);
        assert!(
            hits.iter().any(|h| h.item_id == expected_item_id
                && h.module_id
                    == SettingsModuleId::Builtin(BuiltinSettingsModule::PromptsAndBehavior)),
            "query '{query}' ({locale:?}) must hit '{expected_item_id}', got: {hits:?}"
        );
    }

    // 裁剪 PromptsAndBehavior 模块后，其内置项与关联 PromptDescriptor 均不应再出现在搜索结果中。
    registry.without_module(BuiltinSettingsModule::PromptsAndBehavior);
    let after_trim = SettingsSearchIndex::search(&registry, "DevTools", Locale::EnUs, 8);
    assert!(
        after_trim
            .iter()
            .all(|h| h.module_id
                != SettingsModuleId::Builtin(BuiltinSettingsModule::PromptsAndBehavior)),
        "trimmed PromptsAndBehavior module must not appear in search hits"
    );
}

#[test]
fn settings_sidebar_roving_tab_once_selected_bar_coexistence_f6_landmarks_and_expander_keyboard() {
    use super::NoopSettingsHooks;
    use super::event::apply_event;
    use super::view::{
        SETTINGS_EXPANDER_ACCENT_KEY, SettingsActionDecoder, SettingsViewConfig, encode_action_key,
        render_settings_view,
    };
    use unbound_app::{
        AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome, Modifiers,
        mix_key,
    };
    use unbound_input::{FocusId, ScopeId};
    use unbound_math::Vec2;
    use unbound_theme::Token;

    const ROOT_KEY: u64 = 0x9201_f601;

    struct SettingsFocusApp;
    impl Application for SettingsFocusApp {
        type State = (SettingsStore, SettingsViewState, SettingsRegistry);

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            (
                SettingsStore::default(),
                SettingsViewState::new(),
                SettingsRegistry::with_default_modules(),
            )
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Click { node, .. } = event {
                if let Some(ev) =
                    SettingsActionDecoder::decode(node, &state.0, &mut state.1, &state.2)
                {
                    apply_event(&mut state.0, &mut SettingsViewState::default(), &ev);
                }
                return EventOutcome::new(DirtyFlags::LAYOUT);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut unbound_app::ViewBuilder<'_>) {
            let cfg = SettingsViewConfig::new(Locale::EnUs);
            let mut vs = state.1.clone();
            let mut hooks = NoopSettingsHooks;
            render_settings_view(ui, ROOT_KEY, &cfg, &state.0, &mut vs, &state.2, &mut hooks);
        }
    }

    let mut rt = AppRuntime::new(SettingsFocusApp, Vec2::new(1280.0, 900.0));
    let _ = rt.frame(0.0);

    let nav0 = encode_action_key(0x0001, 0); // Appearance
    let nav1 = encode_action_key(0x0001, 1); // Background
    let sidebar_key = mix_key(ROOT_KEY, 0x51de_ba20);
    let header_landmark = ScopeId::from_raw(mix_key(sidebar_key, 0x10f6));
    let nav_landmark = ScopeId::from_raw(mix_key(sidebar_key, 0x20f6));
    let content_landmark = ScopeId::from_raw(mix_key(ROOT_KEY, 0xc017_f600));

    // 1. 宽屏搜索框位于侧边栏标题下方（#2871）：首次 Tab 聚焦侧边栏搜索框，第 2 次 Tab 进入侧边栏第一项，焦点环与选中态 Accent 竖条独立共存。
    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(0.0);
    assert_eq!(
        rt.context().focused_raw(),
        Some(crate::SETTINGS_SEARCH_INPUT_KEY)
    );
    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(0.0);
    assert_eq!(rt.context().focused_raw(), Some(nav0));
    assert!(rt.focus().focus_visual(FocusId::new(nav0)).show_focus_ring);
    let adorner_nav0 = rt
        .scene()
        .focus_adorner_span(nav0)
        .expect("focused sidebar item must emit dual-layer focus adorner");
    assert_eq!(adorner_nav0.len(), 2);
    assert_eq!(
        adorner_nav0[0].border_token_or_tex,
        u32::from(Token::FOCUS_RING_INNER.raw())
    );
    assert_eq!(
        adorner_nav0[1].border_token_or_tex,
        u32::from(Token::FOCUS_RING.raw())
    );
    assert!(
        rt.scene()
            .primitives
            .iter()
            .any(|p| p.fill_token_or_uv == u32::from(Token::PRIMARY.raw())
                && (p.size[0] - 3.0).abs() < 0.5
                && (p.size[1] - 16.0).abs() < 0.5),
        "selected sidebar item must keep 3x16 Accent vertical indicator bar alongside focus adorner"
    );

    // 2. 下方向键在侧边栏导航项间垂直漫游，选中态仍停留在 Appearance，焦点框移至 Background。
    let _ = rt.key(AppKey::Down, true, Modifiers::default());
    let _ = rt.frame(0.0);
    assert_eq!(rt.context().focused_raw(), Some(nav1));
    assert_eq!(
        rt.state().1.active_module,
        SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance)
    );
    assert!(
        rt.scene().focus_adorner_span(nav1).is_some(),
        "roved sidebar item must render independent focus adorner"
    );

    // 3. Enter 激活当前漫游项并切换模块至 Background。
    let _ = rt.key(AppKey::Enter, true, Modifiers::default());
    let _ = rt.frame(0.0);
    assert_eq!(
        rt.state().1.active_module,
        SettingsModuleId::Builtin(BuiltinSettingsModule::Background)
    );

    // 4. Tab 单停点折叠（TabNavigationMode::Once）：从侧边栏一次 Tab 即离开侧边栏进入主内容区。
    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(0.0);
    assert!(
        rt.context().focused_raw().is_some(),
        "Tab from sidebar must enter main content pane"
    );
    assert!(
        !rt.context().is_focus_within(nav_landmark),
        "TabNavigationMode::Once must exit sidebar in a single Tab press"
    );

    // 5. 宽屏搜索框位于侧边栏头部（#2871）后，F6 / Shift+F6 在侧边栏搜索头、侧边栏导航与主内容区三个含焦点地标间确定性循环跳转。
    let _ = rt.key(AppKey::F(6), true, Modifiers::default());
    assert!(rt.context().is_focus_within(header_landmark));

    let _ = rt.key(AppKey::F(6), true, Modifiers::default());
    assert!(rt.context().is_focus_within(nav_landmark));

    let _ = rt.key(AppKey::F(6), true, Modifiers::default());
    assert!(rt.context().is_focus_within(content_landmark));

    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    let _ = rt.key(AppKey::F(6), true, shift);
    assert!(rt.context().is_focus_within(nav_landmark));

    // 6. 切回 Appearance 模块，键盘聚焦 Accent SettingsExpander 后 Enter/Space 可展开与折叠。
    let _ = rt.key(AppKey::Up, true, Modifiers::default());
    let _ = rt.key(AppKey::Enter, true, Modifiers::default());
    let _ = rt.frame(0.0);
    assert_eq!(
        rt.state().1.active_module,
        SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance)
    );
    let initial_expanded = rt.state().1.is_section_expanded("appearance.accent");
    rt.focus_node(Some(SETTINGS_EXPANDER_ACCENT_KEY));
    let _ = rt.frame(0.0);
    let _ = rt.key(AppKey::Enter, true, Modifiers::default());
    let _ = rt.frame(0.0);
    assert_ne!(
        rt.state().1.is_section_expanded("appearance.accent"),
        initial_expanded,
        "Enter on focused SettingsExpander must toggle expanded state"
    );
    let _ = rt.key(AppKey::Space, true, Modifiers::default());
    let _ = rt.frame(0.0);
    assert_eq!(
        rt.state().1.is_section_expanded("appearance.accent"),
        initial_expanded,
        "Space on focused SettingsExpander must toggle expanded state back"
    );
}

#[test]
fn standalone_theme_preview_card_selector_renders_four_cards_and_binds_actions() {
    use unbound_app::prelude::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
    };
    use unbound_math::Vec2;

    struct StandaloneThemeSelectorApp;

    impl Application for StandaloneThemeSelectorApp {
        type State = SettingsStore;

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            SettingsStore::default()
        }

        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let config = crate::SettingsViewConfig::default();
            ui.col_stretch(1, 0.0, |col| {
                crate::render_theme_preview_card_selector(col, 100, &config, state, false);
            });
        }
    }

    let mut runtime = AppRuntime::new(StandaloneThemeSelectorApp, Vec2::new(1024.0, 640.0));
    let _ = runtime.frame(0.0);

    for card_key in [
        crate::SETTINGS_THEME_CARD_DARK_KEY,
        crate::SETTINGS_THEME_CARD_LIGHT_KEY,
        crate::SETTINGS_THEME_CARD_HIGH_CONTRAST_KEY,
        crate::SETTINGS_THEME_CARD_SYSTEM_KEY,
    ] {
        let rect = runtime
            .widget_rect(card_key)
            .expect("standalone theme preview card selector must render all four cards");
        assert!(rect.size.x > 0.0 && rect.size.y > 0.0);
    }
}

#[test]
fn mirror_rule_expander_toggle_and_controls_decode_cleanly() {
    use super::state::{MirrorRewriteMode, MirrorRuleView};
    use super::view::{
        SETTINGS_MIRROR_UNDO_REMOVE_KEY, SettingsActionDecoder, encode_action_key,
        mirror_rule_section_key, settings_mirror_rule_expander_key_for_id,
        settings_mirror_rule_mode_select_key,
    };
    use unbound_app::settings::select_option_key;

    let mut state = SettingsStore::default();
    let mut view_state = SettingsViewState::new();
    view_state.network_draft.mirror_rules = vec![
        MirrorRuleView {
            id: "rule-alpha".to_owned(),
            name: "Alpha".to_owned(),
            enabled: true,
            source_hosts: vec!["github.com".to_owned()],
            mode: MirrorRewriteMode::PrefixWrap,
            target: "https://mirror-a.example.invalid/".to_owned(),
            priority: 10,
            bypass_proxy: true,
            fallback_to_origin: true,
            builtin: true,
            ..MirrorRuleView::default()
        },
        MirrorRuleView {
            id: "rule-beta".to_owned(),
            name: "Beta".to_owned(),
            enabled: true,
            source_hosts: vec!["github.com".to_owned()],
            mode: MirrorRewriteMode::HostReplace,
            target: "https://mirror-b.example.invalid".to_owned(),
            priority: 20,
            bypass_proxy: false,
            fallback_to_origin: false,
            builtin: false,
            ..MirrorRuleView::default()
        },
    ];
    let registry = SettingsRegistry::with_default_modules();

    let sec_key = mirror_rule_section_key("rule-alpha", 0);
    assert!(!view_state.is_section_expanded(&sec_key));

    // 第一次点击头卡展开（按稳定规则 ID 派生键）
    let ev = SettingsActionDecoder::decode(
        settings_mirror_rule_expander_key_for_id("rule-alpha"),
        &state,
        &mut view_state,
        &registry,
    );
    assert!(ev.is_none());
    assert!(view_state.is_section_expanded(&sec_key));

    // 第二次点击头卡收起
    let ev2 = SettingsActionDecoder::decode(
        settings_mirror_rule_expander_key_for_id("rule-alpha"),
        &state,
        &mut view_state,
        &registry,
    );
    assert!(ev2.is_none());
    assert!(!view_state.is_section_expanded(&sec_key));

    // 模式切换（含 PathTemplate）、绕过代理、失败回退、测速、删除与撤销恢复均正常解码；旧上移/下移键已彻底移除
    assert!(matches!(
        SettingsActionDecoder::decode(
            select_option_key(settings_mirror_rule_mode_select_key(0), 2),
            &state,
            &mut view_state,
            &registry,
        ),
        Some(SettingsEvent::NetworkSettingsDraftChanged(draft)) if draft.mirror_rules[0].mode == MirrorRewriteMode::PathTemplate
    ));
    assert!(matches!(
        SettingsActionDecoder::decode(encode_action_key(0x00A4, 0), &state, &mut view_state, &registry),
        Some(SettingsEvent::NetworkSettingsDraftChanged(draft)) if !draft.mirror_rules[0].bypass_proxy
    ));
    assert!(matches!(
        SettingsActionDecoder::decode(encode_action_key(0x00A5, 0), &state, &mut view_state, &registry),
        Some(SettingsEvent::NetworkSettingsDraftChanged(draft)) if !draft.mirror_rules[0].fallback_to_origin
    ));
    assert_eq!(
        SettingsActionDecoder::decode(
            encode_action_key(0x00A6, 0),
            &state,
            &mut view_state,
            &registry
        ),
        Some(SettingsEvent::NetworkProbeSingleMirrorRequested(
            "rule-alpha".to_owned()
        ))
    );
    assert!(
        SettingsActionDecoder::decode(
            encode_action_key(0x00A2, 1),
            &state,
            &mut view_state,
            &registry
        )
        .is_none(),
        "legacy move-up key must be removed"
    );
    assert!(
        SettingsActionDecoder::decode(
            encode_action_key(0x00A3, 0),
            &state,
            &mut view_state,
            &registry
        )
        .is_none(),
        "legacy move-down key must be removed"
    );
    let removed_ev = SettingsActionDecoder::decode(
        encode_action_key(0x00A7, 1),
        &state,
        &mut view_state,
        &registry,
    );
    match removed_ev {
        Some(ref e @ SettingsEvent::NetworkSettingsDraftChanged(ref draft)) => {
            assert_eq!(draft.mirror_rules.len(), 1);
            super::event::apply_event(&mut state, &mut view_state, e);
        }
        other => panic!("expected NetworkSettingsDraftChanged after remove, got {other:?}"),
    }
    let undo_ev = SettingsActionDecoder::decode(
        SETTINGS_MIRROR_UNDO_REMOVE_KEY,
        &state,
        &mut view_state,
        &registry,
    );
    assert!(matches!(
        undo_ev,
        Some(SettingsEvent::NetworkSettingsDraftChanged(draft)) if draft.mirror_rules.len() == 2 && draft.mirror_rules[1].id == "rule-beta"
    ));
}

#[test]
fn corner_settings_legacy_json_deserializes_with_default() {
    use unbound_theme::CornerSettings;

    // 旧版 AppearanceSettings JSON 不含 corner 字段时必须平滑缺省回退至默认值。
    let legacy_json = r#"{
        "theme": "dark",
        "surface_style": "translucent",
        "accent_source": "system",
        "recent_accent_colors": [],
        "title_bar_accent": true,
        "backdrop": "mica"
    }"#;
    let parsed_val: serde_json::Value = serde_json::from_str(legacy_json).expect("valid json");
    let parsed = SettingsStore::from_json_value_with_migrations(
        serde_json::json!({"appearance": parsed_val}),
        &MigrationPipeline::new(unbound_settings_core::CURRENT_SCHEMA_VERSION),
    )
    .expect("legacy json")
    .store;
    assert_eq!(store_corner_settings(&parsed), CornerSettings::default());
}

#[test]
fn corner_events_reduce_preset_scale_and_custom_clamping() {
    use unbound_theme::{CornerPreset, CornerRadiusScale};

    let mut state = SettingsStore::default();

    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::CornerPresetChanged(CornerPreset::IosSquircle),
    );
    assert_eq!(
        store_corner_settings(&state).preset,
        CornerPreset::IosSquircle
    );
    assert!((store_corner_settings(&state).effective_n() - 4.5).abs() < 1e-4);

    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::CornerRadiusScaleChanged(CornerRadiusScale::Compact),
    );
    assert_eq!(
        store_corner_settings(&state).radius_scale,
        CornerRadiusScale::Compact
    );

    // 拖动自定义曲率滑块自动切到 Custom 且钳制到 [1.0, 10.0]。
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::CornerCustomNChanged(3.6),
    );
    assert_eq!(store_corner_settings(&state).preset, CornerPreset::Custom);
    assert!((store_corner_settings(&state).custom_n - 3.6).abs() < 1e-4);

    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::CornerCustomNChanged(99.0),
    );
    assert!((store_corner_settings(&state).custom_n - 10.0).abs() < 1e-4);

    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::CornerCustomNChanged(0.2),
    );
    assert!((store_corner_settings(&state).custom_n - 1.0).abs() < 1e-4);
}

#[test]
fn apply_settings_to_context_syncs_corner_and_window_preference() {
    use unbound_platform::WindowCornerPreference;
    use unbound_theme::{CornerPreset, CornerRadiusScale};

    let mut state = SettingsStore::default();
    let mut ctx = unbound_app::AppContext::new(unbound_math::Vec2::new(1280.0, 800.0));

    // 直角模式 -> DoNotRound。
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::CornerPresetChanged(CornerPreset::Sharp),
    );
    super::event::apply_settings_to_context(&state, &mut ctx, true, None);
    assert_eq!(ctx.corner_settings(), store_corner_settings(&state));
    assert!(ctx.surface_context().corner.settings.is_sharp());
    assert_eq!(
        ctx.take_pending_corner_preference(),
        Some(WindowCornerPreference::DoNotRound)
    );

    // 紧凑尺度 + iOS 连续圆角 -> RoundSmall。
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::CornerPresetChanged(CornerPreset::IosSquircle),
    );
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::CornerRadiusScaleChanged(CornerRadiusScale::Compact),
    );
    super::event::apply_settings_to_context(&state, &mut ctx, true, None);
    assert_eq!(ctx.corner_settings(), store_corner_settings(&state));
    assert_eq!(
        ctx.take_pending_corner_preference(),
        Some(WindowCornerPreference::RoundSmall)
    );

    // 标准尺度 + 小米超椭圆 -> Round。
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::CornerPresetChanged(CornerPreset::XiaomiAlive),
    );
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::CornerRadiusScaleChanged(CornerRadiusScale::Standard),
    );
    super::event::apply_settings_to_context(&state, &mut ctx, true, None);
    assert_eq!(ctx.corner_settings(), store_corner_settings(&state));
    assert_eq!(
        ctx.take_pending_corner_preference(),
        Some(WindowCornerPreference::Round)
    );
}

#[test]
fn bilingual_search_hits_corner_system_for_squircle_and_chinese() {
    let registry = SettingsRegistry::with_default_modules();
    for (query, locale) in [
        ("squircle", Locale::EnUs),
        ("superellipse", Locale::EnUs),
        ("xiaomi", Locale::EnUs),
        ("圆角", Locale::ZhCn),
        ("超椭圆", Locale::ZhCn),
    ] {
        let hits = SettingsSearchIndex::search(&registry, query, locale, 8);
        assert!(
            hits.iter().any(|h| h.item_id == "appearance.corner_system"
                && h.module_id == SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance)),
            "query '{query}' ({locale:?}) must hit 'appearance.corner_system', got: {hits:?}"
        );
    }
}

#[test]
fn background_path_pickers_decode_browse_and_input_changes_without_disk_io() {
    use super::view::{
        SETTINGS_BG_PICTURE_PICKER_KEY, SETTINGS_BG_SLIDESHOW_PICKER_KEY,
        SETTINGS_BG_VIDEO_PICKER_KEY, SettingsActionDecoder,
    };
    use unbound_widgets::PathPickerDesc;

    let state = SettingsStore::default();
    let mut view_state = SettingsViewState::default();
    let registry = SettingsRegistry::with_default_modules();

    // 1. 浏览按钮派生键均解码为对应的纯意图事件（零磁盘 I/O）。
    assert_eq!(
        SettingsActionDecoder::decode(
            PathPickerDesc::browse_key(SETTINGS_BG_PICTURE_PICKER_KEY),
            &state,
            &mut view_state,
            &registry,
        ),
        Some(SettingsEvent::BrowsePictureRequested)
    );
    assert_eq!(
        SettingsActionDecoder::decode(
            PathPickerDesc::browse_key(SETTINGS_BG_SLIDESHOW_PICKER_KEY),
            &state,
            &mut view_state,
            &registry,
        ),
        Some(SettingsEvent::BrowseSlideshowFolderRequested)
    );
    assert_eq!(
        SettingsActionDecoder::decode(
            PathPickerDesc::browse_key(SETTINGS_BG_VIDEO_PICKER_KEY),
            &state,
            &mut view_state,
            &registry,
        ),
        Some(SettingsEvent::BrowseVideoRequested)
    );

    // 2. 输入框变更解码为对应 BackgroundChanged，允许空值清空路径。
    view_state.background_picture_path_input = " C:/Wallpapers/sky.png ".to_owned();
    let ev_pic = SettingsActionDecoder::decode(
        PathPickerDesc::input_key(SETTINGS_BG_PICTURE_PICKER_KEY),
        &state,
        &mut view_state,
        &registry,
    );
    let Some(SettingsEvent::BackgroundChanged(bg_pic)) = ev_pic else {
        panic!("expected BackgroundChanged for picture path, got {ev_pic:?}");
    };
    assert_eq!(
        bg_pic.picture_path.as_deref(),
        Some("C:/Wallpapers/sky.png")
    );

    view_state.background_slideshow_folder_input = "C:/Wallpapers/Album".to_owned();
    let ev_folder = SettingsActionDecoder::decode(
        PathPickerDesc::input_key(SETTINGS_BG_SLIDESHOW_PICKER_KEY),
        &state,
        &mut view_state,
        &registry,
    );
    let Some(SettingsEvent::BackgroundChanged(bg_folder)) = ev_folder else {
        panic!("expected BackgroundChanged for slideshow folder, got {ev_folder:?}");
    };
    assert_eq!(
        bg_folder.slideshow_folder.as_deref(),
        Some("C:/Wallpapers/Album")
    );

    view_state.background_video_path_input = "   ".to_owned();
    let ev_video_clear = SettingsActionDecoder::decode(
        PathPickerDesc::input_key(SETTINGS_BG_VIDEO_PICKER_KEY),
        &state,
        &mut view_state,
        &registry,
    );
    let Some(SettingsEvent::BackgroundChanged(bg_video)) = ev_video_clear else {
        panic!("expected BackgroundChanged for empty video path, got {ev_video_clear:?}");
    };
    assert_eq!(bg_video.video_path, None);
}

#[test]
fn theme_selector_toggle_selection_and_highlight_has_zero_layout_topology_and_weight_shift() {
    use super::view::{
        SETTINGS_THEME_CARD_DARK_KEY, SETTINGS_THEME_CARD_HIGH_CONTRAST_KEY,
        SETTINGS_THEME_CARD_LIGHT_KEY, SETTINGS_THEME_CARD_SYSTEM_KEY, SettingsViewConfig,
        render_theme_preview_card_selector,
    };
    use unbound_abi::{Edges, OUTLINE_Z_ELEVATED};
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
        mix_key,
    };
    use unbound_math::Vec2;
    use unbound_theme::Token;

    const MOD_KEY: u64 = 0x7700_1465;

    struct SelectorZeroLayoutApp;

    impl Application for SelectorZeroLayoutApp {
        type State = (SettingsStore, bool);

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            let mut state = SettingsStore::default();
            apply_event(
                &mut state,
                &mut SettingsViewState::default(),
                &SettingsEvent::ThemeChanged(ThemePreference::Dark),
            );
            (state, false)
        }

        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let config = SettingsViewConfig::default();
            ui.col_stretch(0x7700_0001, 0.0, |col| {
                render_theme_preview_card_selector(col, MOD_KEY, &config, &state.0, state.1);
            });
        }
    }

    let mut rt = AppRuntime::new(SelectorZeroLayoutApp, Vec2::new(1024.0, 640.0));
    let _ = rt.frame(0.0);

    let selector_key = mix_key(MOD_KEY, 0x100);
    let card_keys = [
        SETTINGS_THEME_CARD_DARK_KEY,
        SETTINGS_THEME_CARD_LIGHT_KEY,
        SETTINGS_THEME_CARD_HIGH_CONTRAST_KEY,
        SETTINGS_THEME_CARD_SYSTEM_KEY,
    ];

    let mut rects_before = Vec::new();
    let mut inner_ids_before = Vec::new();
    let mut label_fps_before = Vec::new();
    let mut label_rects_before = Vec::new();

    for &card_key in &card_keys {
        let Some(card_id) = rt.world().find_key(card_key) else {
            panic!("theme card node must exist before toggle");
        };
        let card = rt.world().node(card_id);
        rects_before.push(card.world_rect);
        assert!((card.desc.border_width - 1.0).abs() < 1e-4);
        assert_eq!(card.desc.padding, Edges::all(8.0));

        let Some(outer_id) = rt.world().find_key(mix_key(card_key, 0x30)) else {
            panic!("radio outer node must exist before toggle");
        };
        assert!((rt.world().node(outer_id).desc.border_width - 1.0).abs() < 1e-4);

        let Some(inner_id) = rt.world().find_key(mix_key(card_key, 0x40)) else {
            panic!("radio inner dot node must always be mounted for constant topology");
        };
        inner_ids_before.push(inner_id);
        let expected_opacity = if card_key == SETTINGS_THEME_CARD_DARK_KEY {
            1.0
        } else {
            0.0
        };
        assert!((rt.world().node(inner_id).desc.opacity - expected_opacity).abs() < 1e-4);

        let Some(label_id) = rt.world().find_key(mix_key(card_key, 0x50)) else {
            panic!("theme card label node must exist before toggle");
        };
        label_fps_before.push(rt.world().measure_fingerprint(label_id));
        label_rects_before.push(rt.world().node(label_id).world_rect);
    }

    // 切换选中主题（Dark -> Light）并同步开启区块高亮，验证零布局、零拓扑变化、零字重跳变。
    apply_event(
        &mut rt.state_mut().0,
        &mut SettingsViewState::default(),
        &SettingsEvent::ThemeChanged(ThemePreference::Light),
    );
    rt.state_mut().1 = true;
    rt.invalidate_paint();
    let _ = rt.frame(1.0 / 60.0);

    let layout_stats = rt.last_layout_stats();
    assert_eq!(
        layout_stats.boundaries_solved, 0,
        "theme selection and highlight toggle must cause zero relayout boundaries"
    );
    assert_eq!(
        layout_stats.nodes_visited, 0,
        "theme selection and highlight toggle must visit zero layout nodes"
    );

    let Some(selector_id) = rt.world().find_key(selector_key) else {
        panic!("selector container must exist after toggle");
    };
    let selector = rt.world().node(selector_id);
    assert!((selector.desc.border_width - 1.0).abs() < 1e-4);
    assert_eq!(selector.desc.outline_color, u32::from(Token::PRIMARY.raw()));
    assert!((selector.desc.outline_width - 2.0).abs() < 1e-4);
    assert_eq!(
        selector.desc.resolved_outline_z_offset(),
        OUTLINE_Z_ELEVATED.as_u16_clamped()
    );

    for (idx, &card_key) in card_keys.iter().enumerate() {
        let Some(card_id) = rt.world().find_key(card_key) else {
            panic!("theme card node must exist after toggle");
        };
        let card = rt.world().node(card_id);
        assert_eq!(
            card.world_rect, rects_before[idx],
            "theme card rect must not shift on selection toggle"
        );
        assert!((card.desc.border_width - 1.0).abs() < 1e-4);
        assert_eq!(card.desc.padding, Edges::all(8.0));

        let is_light = card_key == SETTINGS_THEME_CARD_LIGHT_KEY;
        let expected_outline_w = if is_light { 2.0 } else { 0.0 };
        assert!((card.desc.outline_width - expected_outline_w).abs() < 1e-4);
        if is_light {
            assert_eq!(card.desc.outline_color, u32::from(Token::PRIMARY.raw()));
            assert_eq!(
                card.desc.resolved_outline_z_offset(),
                OUTLINE_Z_ELEVATED.as_u16_clamped()
            );
        }

        let Some(inner_id) = rt.world().find_key(mix_key(card_key, 0x40)) else {
            panic!("radio inner dot node must remain mounted after toggle");
        };
        assert_eq!(
            inner_id, inner_ids_before[idx],
            "radio inner dot must keep identical NodeId (zero topology_dirty)"
        );
        let expected_opacity = if is_light { 1.0 } else { 0.0 };
        assert!((rt.world().node(inner_id).desc.opacity - expected_opacity).abs() < 1e-4);

        let Some(label_id) = rt.world().find_key(mix_key(card_key, 0x50)) else {
            panic!("theme card label node must exist after toggle");
        };
        assert_eq!(
            rt.world().measure_fingerprint(label_id),
            label_fps_before[idx],
            "theme card label measure fingerprint (font weight) must stay constant"
        );
        assert_eq!(
            rt.world().node(label_id).world_rect,
            label_rects_before[idx],
            "theme card label rect must stay constant"
        );
    }
}

#[test]
fn corner_system_section_is_expanded_by_default_and_has_bilingual_preview_strings() {
    use super::event::DEFAULT_EXPANDED_SECTIONS;

    assert!(
        DEFAULT_EXPANDED_SECTIONS.contains(&"appearance.corner_system"),
        "appearance.corner_system must be included in DEFAULT_EXPANDED_SECTIONS"
    );
    let view_state = SettingsViewState::default();
    assert!(
        view_state.is_section_expanded("appearance.corner_system"),
        "appearance.corner_system must be expanded by default"
    );

    let en = SettingsStrings::for_locale(Locale::EnUs);
    let zh = SettingsStrings::for_locale(Locale::ZhCn);
    for (label, en_val, zh_val) in [
        (
            "corner_preview_title",
            en.corner_preview_title,
            zh.corner_preview_title,
        ),
        (
            "corner_preview_sharp_readout",
            en.corner_preview_sharp_readout,
            zh.corner_preview_sharp_readout,
        ),
        (
            "corner_preview_reference_legend",
            en.corner_preview_reference_legend,
            zh.corner_preview_reference_legend,
        ),
        (
            "corner_preview_reference_exact",
            en.corner_preview_reference_exact,
            zh.corner_preview_reference_exact,
        ),
        (
            "corner_preview_pill_exempt_note",
            en.corner_preview_pill_exempt_note,
            zh.corner_preview_pill_exempt_note,
        ),
        (
            "corner_preview_a11y_label",
            en.corner_preview_a11y_label,
            zh.corner_preview_a11y_label,
        ),
    ] {
        assert!(!en_val.is_empty(), "{label} (en-US) must not be empty");
        assert!(!zh_val.is_empty(), "{label} (zh-CN) must not be empty");
        assert_ne!(
            en_val, zh_val,
            "{label} should have distinct English and Chinese translations"
        );
    }
}

#[test]
fn mirror_routing_mode_dropdown_decodes_all_three_modes_and_marks_dirty() {
    use super::{MirrorRoutingMode, SETTINGS_SELECT_MIRROR_ROUTING_KEY, SettingsActionDecoder};
    use unbound_app::settings::select_option_key;

    let state = SettingsStore::default();
    let registry = SettingsRegistry::with_default_modules();
    let mut view = SettingsViewState::default();

    for (idx, expected) in [
        (0usize, MirrorRoutingMode::Auto),
        (1usize, MirrorRoutingMode::DirectOnly),
        (2usize, MirrorRoutingMode::MirrorFirst),
    ] {
        let key = select_option_key(SETTINGS_SELECT_MIRROR_ROUTING_KEY, idx);
        let ev = SettingsActionDecoder::decode(key, &state, &mut view, &registry)
            .expect("mirror routing option key must decode");
        match ev {
            SettingsEvent::NetworkSettingsDraftChanged(draft) => {
                assert_eq!(draft.mirror_routing_mode, expected);
                assert!(draft.is_dirty);
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }

    for locale in [Locale::EnUs, Locale::ZhCn] {
        let strings = SettingsStrings::for_locale(locale);
        assert!(!strings.network_mirror_routing_label.is_empty());
        assert!(!strings.network_mirror_routing_desc.is_empty());
        assert!(!strings.network_mirror_routing_auto.is_empty());
        assert!(!strings.network_mirror_routing_direct.is_empty());
        assert!(!strings.network_mirror_routing_mirror_first.is_empty());
    }
}

#[test]
fn appearance_corner_preview_mounts_responsive_layout_and_readonly_image_a11y() {
    use super::NoopSettingsHooks;
    use super::view::{
        SETTINGS_CORNER_PREVIEW_KEY, SETTINGS_SELECT_CORNER_SCALE_KEY,
        SETTINGS_SLIDER_CORNER_N_KEY, SettingsViewConfig, render_settings_view,
    };
    use accesskit::Role;
    use unbound_app::{AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome};
    use unbound_math::Vec2;

    const ROOT_KEY: u64 = 0x9201_1527;

    struct CornerPreviewSettingsApp {
        locale: Locale,
    }

    impl Application for CornerPreviewSettingsApp {
        type State = (SettingsStore, SettingsViewState, SettingsRegistry);

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            let vs = SettingsViewState {
                active_module: SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance),
                ..Default::default()
            };
            (
                SettingsStore::default(),
                vs,
                SettingsRegistry::with_default_modules(),
            )
        }

        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut unbound_app::ViewBuilder<'_>) {
            let cfg = SettingsViewConfig::new(self.locale).with_sidebar(false);
            let mut vs = state.1.clone();
            let mut hooks = NoopSettingsHooks;
            render_settings_view(ui, ROOT_KEY, &cfg, &state.0, &mut vs, &state.2, &mut hooks);
        }
    }

    // 1. 宽视口（1000px）：默认展开圆角卡片，左侧控件与右侧大尺寸预览画布左右并排，且只读 Role::Image 无障碍节点就绪。
    let mut wide_rt = AppRuntime::new(
        CornerPreviewSettingsApp {
            locale: Locale::EnUs,
        },
        Vec2::new(1000.0, 1200.0),
    );
    let _ = wide_rt.frame(0.0);

    let wide_slider = wide_rt
        .widget_rect(SETTINGS_SLIDER_CORNER_N_KEY)
        .expect("corner curvature slider must render when expanded by default");
    let wide_scale = wide_rt
        .widget_rect(SETTINGS_SELECT_CORNER_SCALE_KEY)
        .expect("corner radius scale dropdown must render when expanded by default");
    let wide_preview = wide_rt
        .widget_rect(SETTINGS_CORNER_PREVIEW_KEY)
        .expect("corner preview canvas must render in wide viewport");

    assert!(
        wide_preview.size.x >= 279.0 && wide_preview.size.y >= 195.0,
        "wide preview canvas must preserve ~280x196 size, got {:?}",
        wide_preview.size
    );
    assert!(
        wide_preview.origin.x >= wide_slider.origin.x + wide_slider.size.x - 1.0,
        "wide layout must place preview to the right of controls: slider={wide_slider:?}, preview={wide_preview:?}"
    );
    assert!(
        wide_preview.origin.x + wide_preview.size.x <= 1000.0 + 0.5,
        "wide preview must not overflow viewport right edge: {wide_preview:?}"
    );
    assert!(
        wide_scale.size.x > 0.0 && wide_scale.size.y > 0.0,
        "corner scale selector must have positive bounds"
    );

    let a11y_node = wide_rt
        .semantics()
        .get(SETTINGS_CORNER_PREVIEW_KEY)
        .expect("corner preview must emit an A11yNode");
    assert_eq!(a11y_node.role, Role::Image);
    assert!(
        a11y_node.read_only,
        "corner preview A11yNode must be read-only"
    );
    assert!(
        !a11y_node.focusable,
        "corner preview A11yNode must not enter keyboard focus tab order"
    );
    assert!(
        !a11y_node.label.is_empty(),
        "corner preview A11yNode must carry a non-empty label"
    );

    // 2. 窄视口（480px < 640px 断点）：自动切换为上下堆叠，预览位于滑块下方且不发生水平溢出或裁切。
    let mut narrow_rt = AppRuntime::new(
        CornerPreviewSettingsApp {
            locale: Locale::ZhCn,
        },
        Vec2::new(480.0, 1400.0),
    );
    let _ = narrow_rt.frame(0.0);

    let narrow_slider = narrow_rt
        .widget_rect(SETTINGS_SLIDER_CORNER_N_KEY)
        .expect("corner slider must render in narrow viewport");
    let narrow_preview = narrow_rt
        .widget_rect(SETTINGS_CORNER_PREVIEW_KEY)
        .expect("corner preview must render in narrow viewport");

    assert!(
        narrow_preview.origin.y >= narrow_slider.origin.y + narrow_slider.size.y - 1.0,
        "narrow layout must stack preview below controls: slider={narrow_slider:?}, preview={narrow_preview:?}"
    );
    assert!(
        narrow_preview.origin.x >= 0.0
            && narrow_preview.origin.x + narrow_preview.size.x <= 480.0 + 0.5,
        "narrow preview must not overflow 480px viewport: {narrow_preview:?}"
    );
    assert!(
        narrow_preview.size.x > 0.0 && narrow_preview.size.y > 0.0,
        "narrow preview must keep non-zero positive bounds: {narrow_preview:?}"
    );
}

#[test]
fn backdrop_strength_legacy_json_deserializes_with_default_and_event_sanitizes() {
    // 旧版 AppearanceSettings JSON 不含 backdrop_strength 字段时必须平滑回退至默认 1.0。
    let legacy_json = r#"{
        "theme": "dark",
        "surface_style": "translucent",
        "accent_source": "system",
        "recent_accent_colors": [],
        "title_bar_accent": false,
        "backdrop": "mica"
    }"#;
    let parsed_val: serde_json::Value = serde_json::from_str(legacy_json).expect("valid json");
    let parsed = SettingsStore::from_json_value_with_migrations(
        serde_json::json!({"appearance": parsed_val}),
        &MigrationPipeline::new(unbound_settings_core::CURRENT_SCHEMA_VERSION),
    )
    .expect("legacy json")
    .store;
    assert!(
        (store_effective_backdrop_strength(&parsed) - super::DEFAULT_BACKDROP_STRENGTH).abs()
            < 1e-6
    );

    let mut state = SettingsStore::default();
    assert!((store_effective_backdrop_strength(&state) - 1.0).abs() < 1e-6);

    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::BackdropStrengthChanged(0.42),
    );
    assert!((store_effective_backdrop_strength(&state) - 0.42).abs() < 1e-6);

    // 越界与非有限值必须规范化（钳制至 0.0..=1.0，NaN / ±inf 回退 1.0）。
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::BackdropStrengthChanged(-0.3),
    );
    assert!((store_effective_backdrop_strength(&state) - 0.0).abs() < 1e-6);

    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::BackdropStrengthChanged(1.7),
    );
    assert!((store_effective_backdrop_strength(&state) - 1.0).abs() < 1e-6);

    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::BackdropStrengthChanged(f32::NAN),
    );
    assert!((store_effective_backdrop_strength(&state) - 1.0).abs() < 1e-6);

    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::BackdropStrengthChanged(f32::INFINITY),
    );
    assert!((store_effective_backdrop_strength(&state) - 1.0).abs() < 1e-6);

    // apply_settings_to_context 必须将后景效果强度透传至 AppContext::set_backdrop_strength。
    let mut ctx = unbound_app::AppContext::new(unbound_math::Vec2::new(1280.0, 800.0));
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::BackdropStrengthChanged(0.35),
    );
    super::event::apply_settings_to_context(&state, &mut ctx, true, None);
    assert!((ctx.backdrop_strength() - 0.35).abs() < 1e-6);
}

#[test]
fn bilingual_search_hits_backdrop_strength_item() {
    let registry = SettingsRegistry::with_default_modules();
    let background = registry
        .find_module(&SettingsModuleId::Builtin(
            BuiltinSettingsModule::Background,
        ))
        .expect("background module must exist");
    assert!(
        background
            .items
            .iter()
            .any(|item| item.item_id == "appearance.backdrop_strength"),
        "Background module must register appearance.backdrop_strength"
    );

    for (query, locale) in [
        ("backdrop strength", Locale::EnUs),
        ("strength", Locale::EnUs),
        ("mica strength", Locale::EnUs),
        ("intensity", Locale::EnUs),
        ("后景效果强度", Locale::ZhCn),
        ("强弱", Locale::ZhCn),
        ("云母 强度", Locale::ZhCn),
    ] {
        let hits = SettingsSearchIndex::search(&registry, query, locale, 10);
        assert!(!hits.is_empty(), "query {query} must return hits");
        assert_eq!(
            hits[0].item_id, "appearance.backdrop_strength",
            "query {query} should rank appearance.backdrop_strength first"
        );
        assert_eq!(
            hits[0].module_id,
            SettingsModuleId::Builtin(BuiltinSettingsModule::Background)
        );
    }

    // 泛化词「强度」同时匹配「模糊强度」与「后景效果强度」，验证必中且归属背景模块。
    let generic_hits = SettingsSearchIndex::search(&registry, "强度", Locale::ZhCn, 10);
    assert!(
        generic_hits.iter().any(|hit| {
            hit.item_id == "appearance.backdrop_strength"
                && hit.module_id == SettingsModuleId::Builtin(BuiltinSettingsModule::Background)
        }),
        "query 强度 must hit appearance.backdrop_strength under Background module"
    );
}

#[test]
fn backdrop_strength_slider_conditional_visibility_and_drag_emits_event() {
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
    };
    use unbound_input::PointerButton;
    use unbound_math::Vec2;

    use super::{
        SETTINGS_SLIDER_BACKDROP_STRENGTH_KEY, SettingsActionDecoder, SettingsViewConfig,
        view::render_builtin_module_cards,
    };

    struct BackdropStrengthSliderState {
        settings: SettingsStore,
        view_state: SettingsViewState,
        registry: SettingsRegistry,
        emitted: Vec<SettingsEvent>,
    }

    struct BackdropStrengthSliderApp {
        initial: SettingsStore,
    }

    impl Application for BackdropStrengthSliderApp {
        type State = BackdropStrengthSliderState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            let mut view_state = SettingsViewState::new();
            view_state.active_module = SettingsModuleId::Builtin(BuiltinSettingsModule::Background);
            BackdropStrengthSliderState {
                settings: clone_store_for_test(&self.initial),
                view_state,
                registry: SettingsRegistry::with_default_modules(),
                emitted: Vec::new(),
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            SettingsActionDecoder::sync_text_inputs(
                ctx,
                &mut state.view_state,
                &state.registry,
                &SettingsViewConfig::default(),
            );
            let node = match event {
                AppEvent::DragStart { node, .. }
                | AppEvent::Drag { node, .. }
                | AppEvent::Click { node, .. } => Some(node),
                _ => None,
            };
            if let Some(action_key) = node
                && let Some(ev) = SettingsActionDecoder::decode(
                    action_key,
                    &state.settings,
                    &mut state.view_state,
                    &state.registry,
                )
            {
                apply_event(&mut state.settings, &mut SettingsViewState::default(), &ev);
                state.emitted.push(ev);
                return EventOutcome::new(DirtyFlags::LAYOUT);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let cfg = SettingsViewConfig::default();
            render_builtin_module_cards(
                ui,
                0x5E77_0000,
                BuiltinSettingsModule::Background,
                &cfg,
                &state.settings,
                &state.view_state,
                &state.registry,
            );
        }
    }

    // 1. FollowDesktop + Mica + 非高对比度：滑块可见（高 32px、宽 141..=222px），拖拽应发射 BackdropStrengthChanged。
    let mut visible_settings = SettingsStore::default();
    let mut tmp_vs = SettingsViewState::default();
    apply_event(
        &mut visible_settings,
        &mut tmp_vs,
        &SettingsEvent::BackdropChanged(BackdropPreference::Mica),
    );
    apply_event(
        &mut visible_settings,
        &mut tmp_vs,
        &SettingsEvent::ThemeChanged(ThemePreference::Dark),
    );
    apply_event(
        &mut visible_settings,
        &mut tmp_vs,
        &SettingsEvent::BackdropStrengthChanged(1.0),
    );

    let mut rt = AppRuntime::new(
        BackdropStrengthSliderApp {
            initial: visible_settings,
        },
        Vec2::new(1000.0, 800.0),
    );
    let _ = rt.frame(0.0);

    let slider_rect = rt
        .widget_rect(SETTINGS_SLIDER_BACKDROP_STRENGTH_KEY)
        .expect("backdrop strength slider must render in FollowDesktop + Mica + Dark");
    assert!(
        (slider_rect.size.y - 32.0).abs() < 1.0,
        "backdrop strength slider height must be ~32px, got {}",
        slider_rect.size.y
    );
    assert!(
        (141.0..=222.0).contains(&slider_rect.size.x),
        "backdrop strength slider width must be within 141..=222px, got {}",
        slider_rect.size.x
    );

    let y = slider_rect.origin.y + slider_rect.size.y * 0.5;
    let x_start = slider_rect.origin.x + slider_rect.size.x * 0.75;
    let x_end = slider_rect.origin.x + slider_rect.size.x * 0.25;
    let _ = rt.pointer_move(Vec2::new(x_start, y));
    let _ = rt.pointer_down(Vec2::new(x_start, y), PointerButton::Left);
    let _ = rt.pointer_move(Vec2::new(x_end, y));
    let _ = rt.pointer_up(Vec2::new(x_end, y), PointerButton::Left);

    let strength_events: Vec<f32> = rt
        .state()
        .emitted
        .iter()
        .filter_map(|ev| match ev {
            SettingsEvent::BackdropStrengthChanged(v) => Some(*v),
            _ => None,
        })
        .collect();
    assert!(
        !strength_events.is_empty(),
        "dragging backdrop strength slider must emit SettingsEvent::BackdropStrengthChanged"
    );
    let final_strength = *strength_events.last().expect("at least one strength event");
    assert!(
        (0.0..0.95).contains(&final_strength),
        "dragging slider leftward should reduce backdrop strength below 0.95, got {final_strength}"
    );
    assert!(
        (rt.state().settings.builtin().appearance.backdrop_strength - final_strength).abs() < 1e-6
    );

    // 2. BackdropPreference::None 时隐藏，且不篡改已持久化的 backdrop_strength。
    let mut none_backdrop = SettingsStore::default();
    apply_event(
        &mut none_backdrop,
        &mut tmp_vs,
        &SettingsEvent::BackdropChanged(BackdropPreference::None),
    );
    apply_event(
        &mut none_backdrop,
        &mut tmp_vs,
        &SettingsEvent::BackdropStrengthChanged(0.45),
    );
    let mut rt_none = AppRuntime::new(
        BackdropStrengthSliderApp {
            initial: none_backdrop,
        },
        Vec2::new(1000.0, 800.0),
    );
    let _ = rt_none.frame(0.0);
    assert!(
        rt_none
            .widget_rect(SETTINGS_SLIDER_BACKDROP_STRENGTH_KEY)
            .is_none(),
        "backdrop strength slider must be hidden when backdrop is None"
    );
    assert!(
        (rt_none
            .state()
            .settings
            .builtin()
            .appearance
            .backdrop_strength
            - 0.45)
            .abs()
            < 1e-6
    );

    // 3. 高对比度主题下隐藏，且不篡改已持久化的 backdrop_strength。
    let mut hc_settings = SettingsStore::default();
    apply_event(
        &mut hc_settings,
        &mut tmp_vs,
        &SettingsEvent::BackdropChanged(BackdropPreference::Mica),
    );
    apply_event(
        &mut hc_settings,
        &mut tmp_vs,
        &SettingsEvent::ThemeChanged(ThemePreference::HighContrast),
    );
    apply_event(
        &mut hc_settings,
        &mut tmp_vs,
        &SettingsEvent::BackdropStrengthChanged(0.6),
    );
    let mut rt_hc = AppRuntime::new(
        BackdropStrengthSliderApp {
            initial: hc_settings,
        },
        Vec2::new(1000.0, 800.0),
    );
    let _ = rt_hc.frame(0.0);
    assert!(
        rt_hc
            .widget_rect(SETTINGS_SLIDER_BACKDROP_STRENGTH_KEY)
            .is_none(),
        "backdrop strength slider must be hidden in HighContrast theme"
    );
    assert!(
        (rt_hc
            .state()
            .settings
            .builtin()
            .appearance
            .backdrop_strength
            - 0.6)
            .abs()
            < 1e-6
    );

    // 4. 双层叠加语义：在 Picture 模式下仍显示底层后景强度滑块，且保留已持久化的 backdrop_strength。
    let mut pic_settings = SettingsStore::default();
    let mut pic_bg = store_background_settings(&pic_settings);
    pic_bg.mode = BackgroundMode::Picture;
    store_set_background_settings(&mut pic_settings, &pic_bg);
    apply_event(
        &mut pic_settings,
        &mut tmp_vs,
        &SettingsEvent::BackdropChanged(BackdropPreference::Tabbed),
    );
    apply_event(
        &mut pic_settings,
        &mut tmp_vs,
        &SettingsEvent::BackdropStrengthChanged(0.55),
    );
    let mut rt_pic = AppRuntime::new(
        BackdropStrengthSliderApp {
            initial: pic_settings,
        },
        Vec2::new(1000.0, 800.0),
    );
    let _ = rt_pic.frame(0.0);
    assert!(
        rt_pic
            .widget_rect(SETTINGS_SLIDER_BACKDROP_STRENGTH_KEY)
            .is_some(),
        "backdrop strength slider must remain visible in Picture mode under dual-layer stacking"
    );
    assert!(
        (rt_pic
            .state()
            .settings
            .builtin()
            .appearance
            .backdrop_strength
            - 0.55)
            .abs()
            < 1e-6
    );
}

#[test]
fn settings_action_decoder_identifies_draggable_controls_and_excludes_buttons() {
    use super::view::{
        SETTINGS_ACCENT_COLOR_PICKER_KEY, SETTINGS_SELECT_BACKDROP_KEY,
        SETTINGS_SLIDER_BACKDROP_STRENGTH_KEY, SETTINGS_SLIDER_CORNER_N_KEY,
        SETTINGS_THEME_CARD_DARK_KEY, SettingsActionDecoder,
    };
    assert!(SettingsActionDecoder::is_draggable_control_key(
        SETTINGS_SLIDER_BACKDROP_STRENGTH_KEY
    ));
    assert!(SettingsActionDecoder::is_draggable_control_key(
        SETTINGS_SLIDER_CORNER_N_KEY
    ));
    assert!(SettingsActionDecoder::is_draggable_control_key(
        SETTINGS_ACCENT_COLOR_PICKER_KEY
    ));
    assert!(!SettingsActionDecoder::is_draggable_control_key(
        SETTINGS_SELECT_BACKDROP_KEY
    ));
    assert!(!SettingsActionDecoder::is_draggable_control_key(
        SETTINGS_THEME_CARD_DARK_KEY
    ));
}

#[test]
fn settings_content_pane_hoists_static_header_outside_transition_host_and_scroll() {
    use super::NoopSettingsHooks;
    use super::view::{SettingsViewConfig, render_settings_view};
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, mix_key,
    };
    use unbound_math::Vec2;

    const ROOT_KEY: u64 = 0x9201_4ead;

    struct StaticHeaderSettingsApp {
        active_module: SettingsModuleId,
    }

    impl Application for StaticHeaderSettingsApp {
        type State = (SettingsStore, SettingsViewState, SettingsRegistry);

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            let mut vs = SettingsViewState::new();
            vs.active_module = self.active_module.clone();
            (
                SettingsStore::default(),
                vs,
                SettingsRegistry::with_default_modules(),
            )
        }

        fn reduce(
            &mut self,
            _: &mut Self::State,
            event: AppEvent,
            _: &mut AppContext,
        ) -> EventOutcome {
            let dirty = match event {
                AppEvent::Resize { .. } => DirtyFlags::LAYOUT.merge(DirtyFlags::PAINT),
                _ => DirtyFlags::NONE,
            };
            EventOutcome::new(dirty)
        }

        fn view(&mut self, state: &Self::State, ui: &mut unbound_app::ViewBuilder<'_>) {
            let cfg = SettingsViewConfig::new(Locale::EnUs);
            let mut vs = state.1.clone();
            let mut hooks = NoopSettingsHooks;
            render_settings_view(ui, ROOT_KEY, &cfg, &state.0, &mut vs, &state.2, &mut hooks);
        }
    }

    let mut rt = AppRuntime::new(
        StaticHeaderSettingsApp {
            active_module: SettingsModuleId::Builtin(BuiltinSettingsModule::Display),
        },
        Vec2::new(1280.0, 900.0),
    );
    rt.set_motion_policy(unbound_anim::MotionPolicy::normal());
    let _ = rt.frame(1.0 / 60.0);

    let header_wrap_key = mix_key(ROOT_KEY, 0xc017_a001);
    let header_col_key = mix_key(ROOT_KEY, 0xc017_a002);
    let host_key = mix_key(ROOT_KEY, 0xc017_72a5);
    let body_col_key = mix_key(ROOT_KEY, 0xc017_c010);

    let Some(header_wrap_rect) = rt.widget_rect(header_wrap_key) else {
        panic!("minimal sticky header wrapper must exist");
    };
    let Some(header_col_rect) = rt.widget_rect(header_col_key) else {
        panic!("static header readable column must exist");
    };
    let Some(host_rect) = rt.widget_rect(host_key) else {
        panic!("content_transition_host must exist below static header");
    };
    let Some(body_col_rect) = rt.widget_rect(body_col_key) else {
        panic!("body readable column must exist inside content_transition_host");
    };

    // 1. 静态 Header 严格位于 content_transition_host 上方外部，且阅读列左缘像素对齐。
    assert!(
        header_wrap_rect.origin.y + header_wrap_rect.size.y <= host_rect.origin.y + 0.5,
        "static header ({header_wrap_rect:?}) must sit above transition host ({host_rect:?})"
    );
    assert!(
        (header_col_rect.origin.x - body_col_rect.origin.x).abs() < 1.0,
        "header column left ({}) must align with body column left ({})",
        header_col_rect.origin.x,
        body_col_rect.origin.x
    );

    // 2. 切换模块触发默认 SingleEnter 入场动画，期间静态 Header 位置不变并最终收敛至静止零脏标。
    rt.state_mut().1.active_module = SettingsModuleId::Builtin(BuiltinSettingsModule::Language);
    let _ = rt.resize(Vec2::new(1280.0, 900.0));
    let _ = rt.frame(1.0 / 60.0);
    assert_ne!(rt.tick(1.0 / 60.0), DirtyFlags::NONE);
    let _ = rt.frame(1.0 / 60.0);
    let Some(header_during) = rt.widget_rect(header_wrap_key) else {
        panic!("static header must remain mounted during module switch");
    };
    assert!(
        (header_during.origin.y - header_wrap_rect.origin.y).abs() < 0.5,
        "static header origin.y must remain stationary during transition"
    );

    let mut settled = false;
    for _ in 0..80 {
        let d = rt.tick(0.05);
        let _ = rt.frame(0.05);
        if d == DirtyFlags::NONE {
            settled = true;
            break;
        }
    }
    assert!(settled, "settings content transition must settle to idle");
}

#[test]
fn composite_module_aggregates_builtins_in_order_and_module_contains_builtin_works() {
    // 1. 默认注册表维持平铺全部 8 个内置模块（含条件内置模块 Installation）。
    let default_registry = SettingsRegistry::with_default_modules();
    assert_eq!(default_registry.modules().len(), 15);
    for builtin in BuiltinSettingsModule::ALL {
        let id = SettingsModuleId::Builtin(builtin);
        assert!(default_registry.module_contains_builtin(&id, builtin));
        for other in BuiltinSettingsModule::ALL {
            if other != builtin {
                assert!(!default_registry.module_contains_builtin(&id, other));
            }
        }
    }

    // 2. 复合模块按声明顺序聚合任意多个内置模块，自动去重且保留声明顺序。
    let mut registry = SettingsRegistry::empty();
    let composite_id = SettingsModuleId::Custom("general_appearance".to_owned());
    let composite = SettingsModuleDescriptor::composite(
        composite_id.clone(),
        vec![
            BuiltinSettingsModule::Appearance,
            BuiltinSettingsModule::Background,
            BuiltinSettingsModule::Display,
            BuiltinSettingsModule::Appearance,
            BuiltinSettingsModule::Language,
        ],
        LocalizedText::new("General & Appearance").with_translation("zh-CN", "常规与外观"),
        LocalizedText::new("Theme, wallpaper, display scaling, and motion preferences")
            .with_translation("zh-CN", "主题、背景、显示缩放与动效偏好"),
        FluentIcon::Palette,
    );
    assert_eq!(
        composite.kind,
        SettingsModuleKind::Composite {
            builtins: vec![
                BuiltinSettingsModule::Appearance,
                BuiltinSettingsModule::Background,
                BuiltinSettingsModule::Display,
                BuiltinSettingsModule::Language,
            ],
        }
    );
    registry.register_module(composite);

    let custom_id = SettingsModuleId::Custom("about".to_owned());
    registry.register_module(SettingsModuleDescriptor::new(
        custom_id.clone(),
        LocalizedText::new("About").with_translation("zh-CN", "关于"),
        LocalizedText::new("Application version and licenses")
            .with_translation("zh-CN", "应用版本与开源许可"),
        FluentIcon::Info,
    ));

    // 3. module_contains_builtin 准确识别复合模块、自定义模块与未注册模块。
    assert!(registry.module_contains_builtin(&composite_id, BuiltinSettingsModule::Appearance));
    assert!(registry.module_contains_builtin(&composite_id, BuiltinSettingsModule::Background));
    assert!(registry.module_contains_builtin(&composite_id, BuiltinSettingsModule::Display));
    assert!(registry.module_contains_builtin(&composite_id, BuiltinSettingsModule::Language));
    assert!(!registry.module_contains_builtin(&composite_id, BuiltinSettingsModule::Network));
    assert!(!registry.module_contains_builtin(&composite_id, BuiltinSettingsModule::Updates));
    assert!(!registry.module_contains_builtin(&custom_id, BuiltinSettingsModule::Appearance));
    assert!(!registry.module_contains_builtin(
        &SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance),
        BuiltinSettingsModule::Appearance,
    ));
}

#[test]
fn builtin_seven_modules_and_items_have_complete_five_locale_metadata() {
    let registry = SettingsRegistry::with_default_modules();
    assert_eq!(registry.modules().len(), 15);

    for module in registry.modules() {
        for locale in Locale::ALL {
            let title = module.title_for(locale);
            let desc = module.description_for(locale);
            assert!(
                !title.is_empty(),
                "module {:?} missing title for {locale:?}",
                module.id
            );
            assert!(
                !desc.is_empty(),
                "module {:?} missing description for {locale:?}",
                module.id
            );
        }
        // 非英文语种至少应有独立本地化译文（不全部退化为英文）。
        assert_ne!(
            module.title_for(Locale::ZhTw),
            module.title_for(Locale::EnUs)
        );
        assert_ne!(
            module.title_for(Locale::JaJp),
            module.title_for(Locale::EnUs)
        );
        assert_ne!(
            module.title_for(Locale::KoKr),
            module.title_for(Locale::EnUs)
        );

        for item in &module.items {
            for locale in Locale::ALL {
                assert!(
                    !item.title_for(locale).is_empty(),
                    "item {} missing title for {locale:?}",
                    item.item_id
                );
                assert!(
                    !item.description_for(locale).is_empty(),
                    "item {} missing description for {locale:?}",
                    item.item_id
                );
            }
            assert_ne!(
                item.description_for(Locale::JaJp),
                item.description_for(Locale::EnUs),
                "item {} must provide Japanese description",
                item.item_id
            );
            assert_ne!(
                item.description_for(Locale::KoKr),
                item.description_for(Locale::EnUs),
                "item {} must provide Korean description",
                item.item_id
            );
        }
    }
}

#[test]
fn module_descriptor_supports_pinned_bottom_placement_and_flat_sidebar_budget() {
    let primary = SettingsModuleDescriptor::new(
        "workspace",
        LocalizedText::new("Workspace").with_translation("zh-CN", "工作区"),
        LocalizedText::new("Workspace paths and defaults")
            .with_translation("zh-CN", "工作区路径与默认项"),
        FluentIcon::Settings,
    );
    assert_eq!(primary.placement, SettingsModulePlacement::Primary);

    let pinned = SettingsModuleDescriptor::new(
        "about",
        LocalizedText::new("About").with_translation("zh-CN", "关于"),
        LocalizedText::new("Version and diagnostics").with_translation("zh-CN", "版本与诊断"),
        FluentIcon::Info,
    )
    .with_placement(SettingsModulePlacement::PinnedBottom);
    assert_eq!(pinned.placement, SettingsModulePlacement::PinnedBottom);

    let preset = SettingsRegistry::with_standard_desktop_preset(
        &crate::StandardDesktopCapabilities::minimal(),
    );
    assert!(
        preset.visible_sidebar_item_count(None) <= crate::SETTINGS_SIDEBAR_RECOMMENDED_MAX_ITEMS
    );
    assert!(
        !preset
            .project_sidebar(Locale::ZhCn)
            .entries
            .iter()
            .any(|e| matches!(e, crate::SidebarEntry::Header { .. }))
    );
}

#[test]
fn search_index_matches_all_five_locales_and_attributes_composite_hits_to_composite_entry() {
    use super::PromptDescriptor;

    // 1. 默认注册表全五语种检索命中验证。
    let default_registry = SettingsRegistry::with_default_modules();
    let five_locale_queries = [
        (Locale::EnUs, "Accent color", "appearance.accent"),
        (Locale::ZhCn, "应用主题", "appearance.theme"),
        (Locale::ZhTw, "視窗背景材質", "appearance.backdrop"),
        (Locale::JaJp, "アクセントカラー", "appearance.accent"),
        (
            Locale::KoKr,
            "부드러운 스크롤",
            "appearance.animations.scrolling",
        ),
    ];
    for (locale, query, expected_item) in five_locale_queries {
        let hits = SettingsSearchIndex::search(&default_registry, query, locale, 10);
        assert!(
            hits.first().is_some_and(|h| h.item_id == expected_item),
            "locale {locale:?} query `{query}` must rank {expected_item} first, got: {hits:?}"
        );
        // 跨语种兜底：英文界面下也能搜到日文/韩文/繁中词条。
        let cross_hits = SettingsSearchIndex::search(&default_registry, query, Locale::EnUs, 10);
        assert!(
            cross_hits.iter().any(|h| h.item_id == expected_item),
            "cross-locale query `{query}` must match {expected_item}, got: {cross_hits:?}"
        );
    }

    // 2. 复合模块聚合多个内置模块（含 PromptsAndBehavior）及额外扩展项。
    let mut registry = SettingsRegistry::empty();
    let composite_id = SettingsModuleId::Custom("general_bundle".to_owned());
    registry.register_module(SettingsModuleDescriptor::composite(
        composite_id.clone(),
        vec![
            BuiltinSettingsModule::Appearance,
            BuiltinSettingsModule::Background,
            BuiltinSettingsModule::PromptsAndBehavior,
        ],
        LocalizedText::new("General Bundle")
            .with_translation("zh-CN", "常规聚合")
            .with_translation("ja-JP", "一般バンドル")
            .with_translation("ko-KR", "일반 번들"),
        LocalizedText::new("Aggregated core settings").with_translation("zh-CN", "聚合核心设置"),
        FluentIcon::Palette,
    ));
    registry.register_extra_items(
        BuiltinSettingsModule::Appearance,
        vec![SettingsItemMeta::new(
            "appearance.custom_density",
            BuiltinSettingsModule::Appearance,
            LocalizedText::new("Compact card density")
                .with_translation("zh-CN", "紧凑卡片密度")
                .with_translation("ja-JP", "コンパクトカード密度"),
            LocalizedText::new("Tighten card padding").with_translation("zh-CN", "收紧卡片内边距"),
        )],
    );
    registry.register_prompt_decision(PromptDescriptor::new(
        "composite_confirm_delete",
        "Confirm batch deletion",
        "批量删除确认",
    ));

    // 所含内置模块设置项（含五语种检索）均归属至复合模块入口。
    let backdrop_hits = SettingsSearchIndex::search(&registry, "視窗背景材質", Locale::ZhTw, 10);
    assert_eq!(
        backdrop_hits.first().map(|h| h.item_id.as_str()),
        Some("appearance.backdrop")
    );
    assert_eq!(backdrop_hits[0].module_id, composite_id);
    assert_eq!(backdrop_hits[0].module_title, "General Bundle");

    let theme_hits = SettingsSearchIndex::search(&registry, "アプリテーマ", Locale::JaJp, 10);
    assert_eq!(
        theme_hits.first().map(|h| h.item_id.as_str()),
        Some("appearance.theme")
    );
    assert_eq!(theme_hits[0].module_id, composite_id);
    assert_eq!(theme_hits[0].module_title, "一般バンドル");

    // 复合模块内动态 PromptDescriptor 与通过 BuiltinSettingsModule 注册的扩展项也归属至复合模块。
    let prompt_hits = SettingsSearchIndex::search(&registry, "批量删除确认", Locale::ZhCn, 10);
    assert!(prompt_hits.iter().any(|h| {
        h.item_id == "prompts_and_behavior.decision.composite_confirm_delete"
            && h.module_id == composite_id
    }));

    let extra_hits =
        SettingsSearchIndex::search(&registry, "コンパクトカード密度", Locale::JaJp, 10);
    assert_eq!(
        extra_hits.first().map(|h| h.item_id.as_str()),
        Some("appearance.custom_density")
    );
    assert_eq!(extra_hits[0].module_id, composite_id);
}

#[test]
fn sync_text_inputs_works_when_composite_module_is_active() {
    use super::{
        SETTINGS_ACCENT_HEX_INPUT_KEY, SETTINGS_BG_PICTURE_PICKER_KEY,
        SETTINGS_PROXY_HOST_INPUT_KEY, SETTINGS_SEARCH_INPUT_KEY, SETTINGS_SLIDER_CORNER_N_KEY,
        SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY, SETTINGS_UPDATE_LOCAL_SHA256_INPUT_KEY,
        SettingsActionDecoder,
    };
    use unbound_app::AppContext;
    use unbound_math::Vec2;

    let mut registry = SettingsRegistry::empty();
    let composite_id = SettingsModuleId::Custom("unified_all".to_owned());
    registry.register_module(SettingsModuleDescriptor::composite(
        composite_id.clone(),
        vec![
            BuiltinSettingsModule::Appearance,
            BuiltinSettingsModule::Background,
            BuiltinSettingsModule::Network,
            BuiltinSettingsModule::Updates,
        ],
        LocalizedText::new("Unified").with_translation("zh-CN", "统一聚合"),
        LocalizedText::new("All-in-one composite page").with_translation("zh-CN", "一体化复合页"),
        FluentIcon::Settings,
    ));

    let ctx = AppContext::new(Vec2::new(1280.0, 800.0));
    ctx.set_text_input_value(SETTINGS_SEARCH_INPUT_KEY, "accent");
    ctx.set_text_input_value(SETTINGS_ACCENT_HEX_INPUT_KEY, "#336699");
    ctx.set_slider_value(SETTINGS_SLIDER_CORNER_N_KEY, 4.5);
    ctx.set_path_picker_value(SETTINGS_BG_PICTURE_PICKER_KEY, "/wallpapers/hero.png");
    ctx.set_text_input_value(SETTINGS_PROXY_HOST_INPUT_KEY, "127.0.0.1");
    ctx.set_path_picker_value(
        SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY,
        "/tmp/release.tar.gz",
    );
    ctx.set_text_input_value(SETTINGS_UPDATE_LOCAL_SHA256_INPUT_KEY, "deadbeef");

    let mut view_state = SettingsViewState {
        active_module: composite_id,
        ..SettingsViewState::default()
    };

    SettingsActionDecoder::sync_text_inputs(
        &ctx,
        &mut view_state,
        &registry,
        &SettingsViewConfig::default(),
    );

    assert_eq!(view_state.search_query, "accent");
    assert!(view_state.search_dropdown_open);
    assert_eq!(view_state.hex_input, "#336699");
    assert!((view_state.corner_custom_n_input - 4.5).abs() < 1e-4);
    assert_eq!(
        view_state.background_picture_path_input,
        "/wallpapers/hero.png"
    );
    assert_eq!(view_state.proxy_host_input, "127.0.0.1");
    assert_eq!(view_state.local_package_path_input, "/tmp/release.tar.gz");
    assert_eq!(view_state.local_package_sha256_input, "deadbeef");
}

#[test]
fn structured_slots_composite_rendering_and_sticky_preview_work_together() {
    use std::cell::RefCell;
    use std::rc::Rc;

    use unbound_app::{AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome};
    use unbound_math::Vec2;

    use super::{
        SETTINGS_THEME_CARD_DARK_KEY, SettingsExtensionSlot, SettingsRenderHooks,
        SettingsViewConfig, render_settings_view,
    };

    const ROOT_KEY: u64 = 0x5E77_A100;
    const TOP_BANNER_KEY: u64 = 0x5E77_A101;
    const APPEARANCE_EXTRA_KEY: u64 = 0x5E77_A102;
    const APPEARANCE_FOOTER_KEY: u64 = 0x5E77_A103;
    const DISPLAY_EXTRA_KEY: u64 = 0x5E77_A104;
    const DISPLAY_FOOTER_KEY: u64 = 0x5E77_A105;
    const COMPOSITE_FOOTER_KEY: u64 = 0x5E77_A106;

    let recorded_slots: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));

    struct CompositeSlotHooks {
        recorded: Rc<RefCell<Vec<String>>>,
    }

    impl SettingsRenderHooks for CompositeSlotHooks {
        fn render_slot(
            &mut self,
            page: &mut unbound_app::settings::SettingsPage<'_, '_>,
            slot: SettingsExtensionSlot<'_>,
            _store: &SettingsStore,
        ) {
            let tag = match slot {
                SettingsExtensionSlot::PageTopBanner => {
                    page.banner_block(TOP_BANNER_KEY ^ 0x100, |view| {
                        view.text_muted(TOP_BANNER_KEY, "Pending changes banner", 12.0);
                    });
                    "banner".to_owned()
                }
                SettingsExtensionSlot::ModuleExtraOptions(m) => {
                    if m == BuiltinSettingsModule::Appearance {
                        page.custom_block(APPEARANCE_EXTRA_KEY ^ 0x100, |view| {
                            view.text_muted(APPEARANCE_EXTRA_KEY, "Appearance extra", 12.0);
                        });
                    } else if m == BuiltinSettingsModule::Display {
                        page.custom_block(DISPLAY_EXTRA_KEY ^ 0x100, |view| {
                            view.text_muted(DISPLAY_EXTRA_KEY, "Display extra", 12.0);
                        });
                    }
                    format!("extra:{}", m.id())
                }
                SettingsExtensionSlot::ModuleFooterSections(m) => {
                    if m == BuiltinSettingsModule::Appearance {
                        page.custom_block(APPEARANCE_FOOTER_KEY ^ 0x100, |view| {
                            view.text_muted(APPEARANCE_FOOTER_KEY, "Appearance footer", 12.0);
                        });
                    } else if m == BuiltinSettingsModule::Display {
                        page.custom_block(DISPLAY_FOOTER_KEY ^ 0x100, |view| {
                            view.text_muted(DISPLAY_FOOTER_KEY, "Display footer", 12.0);
                        });
                    }
                    format!("footer:{}", m.id())
                }
                SettingsExtensionSlot::CompositeFooterSections(id) => {
                    page.custom_block(COMPOSITE_FOOTER_KEY ^ 0x100, |view| {
                        view.text_muted(COMPOSITE_FOOTER_KEY, "Composite footer", 12.0);
                    });
                    format!("composite:{id}")
                }
            };
            self.recorded.borrow_mut().push(tag);
        }
    }

    struct CompositeApp {
        registry: SettingsRegistry,
        view_state: SettingsViewState,
        recorded: Rc<RefCell<Vec<String>>>,
    }

    impl Application for CompositeApp {
        type State = (SettingsStore, SettingsViewState, SettingsRegistry);

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            (
                SettingsStore::default(),
                self.view_state.clone(),
                self.registry.clone(),
            )
        }

        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut unbound_app::ViewBuilder<'_>) {
            let cfg = SettingsViewConfig::new(Locale::EnUs);
            let mut vs = state.1.clone();
            let mut hooks = CompositeSlotHooks {
                recorded: Rc::clone(&self.recorded),
            };
            render_settings_view(ui, ROOT_KEY, &cfg, &state.0, &mut vs, &state.2, &mut hooks);
        }
    }

    let mut registry = SettingsRegistry::empty();
    let composite_id = SettingsModuleId::Custom("visual_bundle".to_owned());
    registry.register_module(SettingsModuleDescriptor::composite(
        composite_id.clone(),
        vec![
            BuiltinSettingsModule::Appearance,
            BuiltinSettingsModule::Display,
        ],
        LocalizedText::new("Visual Bundle"),
        LocalizedText::new("Combined appearance and display settings"),
        FluentIcon::Palette,
    ));

    let mut vs = SettingsViewState::new();
    vs.navigate_to(composite_id, None);

    let mut rt = AppRuntime::new(
        CompositeApp {
            registry,
            view_state: vs,
            recorded: Rc::clone(&recorded_slots),
        },
        Vec2::new(1280.0, 900.0),
    );
    let _ = rt.frame(0.0);

    // 验证复合模块一级页触发主模块插槽与复合页脚插槽（次级模块以钻入卡承接，进入二级子页后触发其插槽）。
    assert_eq!(
        *recorded_slots.borrow(),
        vec![
            "banner",
            "extra:appearance",
            "footer:appearance",
            "composite:visual_bundle",
        ]
    );

    // 验证内容顶栏、内置模块控件与复合页脚均实际渲染并保持纵向顺序（纯 Appearance 复合模块不渲染孤立顶部预览卡）。
    let banner_rect = rt
        .widget_rect(TOP_BANNER_KEY)
        .expect("ContentTopBanner must render");
    assert!(
        rt.widget_rect(unbound_app::mix_key(
            unbound_app::mix_key(ROOT_KEY, 0xc017_a003),
            0x1,
        ))
        .is_none(),
        "Composite module without Background must omit redundant standalone preview card"
    );
    let theme_card_rect = rt
        .widget_rect(SETTINGS_THEME_CARD_DARK_KEY)
        .expect("Appearance cards must render inside composite page");
    let display_drill_key =
        crate::view::keys::encode_action_key(crate::view::keys::KIND_COMPOSITE_BUILTIN_DRILL_IN, 2);
    let display_drill_rect = rt
        .widget_rect(display_drill_key)
        .expect("Display drill-in card must render inside composite page");
    assert!(
        rt.widget_rect(DISPLAY_EXTRA_KEY).is_none(),
        "Display inline slots must be deferred to builtin:display subpage"
    );
    let composite_footer_rect = rt
        .widget_rect(COMPOSITE_FOOTER_KEY)
        .expect("CompositeFooterSections must render at end of composite page");

    assert!(banner_rect.origin.y < theme_card_rect.origin.y);
    assert!(theme_card_rect.origin.y < display_drill_rect.origin.y);
    assert!(display_drill_rect.origin.y < composite_footer_rect.origin.y);
}

#[test]
fn render_overlays_subpage_title_and_render_subpage_hooks_form_complete_loop() {
    use unbound_abi::{Dim, Position, RawNodeDesc};
    use unbound_app::{AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome};
    use unbound_math::Vec2;

    use super::{
        SETTINGS_THEME_CARD_DARK_KEY, SettingsRenderHooks, SettingsViewConfig, render_settings_view,
    };

    const ROOT_KEY: u64 = 0x5E77_A200;
    const OVERLAY_KEY: u64 = 0x5E77_A201;
    const SUBPAGE_BODY_KEY: u64 = 0x5E77_A202;

    struct SubpageOverlayHooks {
        take_over: bool,
    }

    impl SettingsRenderHooks for SubpageOverlayHooks {
        fn render_overlays(
            &mut self,
            view: &mut unbound_app::ViewBuilder<'_>,
            _store: &SettingsStore,
            _view_state: &SettingsViewState,
        ) {
            let mut overlay_desc = RawNodeDesc::container()
                .width(Dim::px(240.0))
                .height(Dim::px(120.0));
            overlay_desc.position = Position::Absolute as u8;
            view.container(OVERLAY_KEY, overlay_desc, |_| {});
        }

        fn subpage_title(
            &self,
            _module_id: &SettingsModuleId,
            subpage_id: &str,
            _locale: Locale,
        ) -> Option<String> {
            (subpage_id == "accent_editor").then(|| "Accent Editor".to_owned())
        }

        fn render_subpage(
            &mut self,
            page: &mut unbound_app::settings::SettingsPage<'_, '_>,
            _module_id: &SettingsModuleId,
            subpage_id: &str,
            _store: &SettingsStore,
        ) -> bool {
            if self.take_over && subpage_id == "accent_editor" {
                page.custom_block(SUBPAGE_BODY_KEY ^ 0x100, |view| {
                    view.text_muted(SUBPAGE_BODY_KEY, "Custom subpage body", 14.0);
                });
                true
            } else {
                false
            }
        }
    }

    struct SubpageApp {
        view_state: SettingsViewState,
        take_over: bool,
    }

    impl Application for SubpageApp {
        type State = (SettingsStore, SettingsViewState, SettingsRegistry);

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            (
                SettingsStore::default(),
                self.view_state.clone(),
                SettingsRegistry::with_default_modules(),
            )
        }

        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut unbound_app::ViewBuilder<'_>) {
            let cfg = SettingsViewConfig::new(Locale::EnUs);
            let mut vs = state.1.clone();
            let mut hooks = SubpageOverlayHooks {
                take_over: self.take_over,
            };
            render_settings_view(ui, ROOT_KEY, &cfg, &state.0, &mut vs, &state.2, &mut hooks);
        }
    }

    let mut vs = SettingsViewState::new();
    vs.navigate_to(
        BuiltinSettingsModule::Appearance,
        Some("accent_editor".to_owned()),
    );

    // 1. 宿主接管子页（返回 true）：渲染自定义子页体与脚手架外浮层，跳过默认外观卡片。
    let mut rt_taken = AppRuntime::new(
        SubpageApp {
            view_state: vs.clone(),
            take_over: true,
        },
        Vec2::new(1280.0, 900.0),
    );
    let _ = rt_taken.frame(0.0);
    assert!(
        rt_taken.widget_rect(OVERLAY_KEY).is_some(),
        "render_overlays must render outside scaffold"
    );
    assert!(
        rt_taken.widget_rect(SUBPAGE_BODY_KEY).is_some(),
        "render_subpage returning true must render host subpage body"
    );
    assert!(
        rt_taken.widget_rect(SETTINGS_THEME_CARD_DARK_KEY).is_none(),
        "Default builtin cards must be skipped when render_subpage takes over"
    );

    // 2. 宿主不接管子页（返回 false）：回退至默认外观模块渲染，但仍保留顶层浮层。
    let mut rt_fallback = AppRuntime::new(
        SubpageApp {
            view_state: vs,
            take_over: false,
        },
        Vec2::new(1280.0, 900.0),
    );
    let _ = rt_fallback.frame(0.0);
    assert!(rt_fallback.widget_rect(OVERLAY_KEY).is_some());
    assert!(rt_fallback.widget_rect(SUBPAGE_BODY_KEY).is_none());
    assert!(
        rt_fallback
            .widget_rect(SETTINGS_THEME_CARD_DARK_KEY)
            .is_some(),
        "Default builtin cards must render when render_subpage returns false"
    );

    // 3. 验证 subpage_title 解析与未知子页回退语义。
    let hooks = SubpageOverlayHooks { take_over: true };
    let appearance = SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance);
    assert_eq!(
        hooks.subpage_title(&appearance, "accent_editor", Locale::EnUs),
        Some("Accent Editor".to_owned())
    );
    assert_eq!(
        hooks.subpage_title(&appearance, "unknown", Locale::EnUs),
        None
    );
}

#[test]
fn sidebar_surface_responsive_breakpoints_groups_pinned_bottom_and_badges() {
    use unbound_app::{AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome};
    use unbound_math::Vec2;

    use super::{
        DEFAULT_SETTINGS_SIDEBAR_WIDTH, NARROW_SETTINGS_SIDEBAR_WIDTH, SettingsBadge,
        SettingsRenderHooks, SettingsSidebarSurface, SettingsViewConfig, encode_action_key,
        render_settings_view,
    };

    const ROOT_KEY: u64 = 0x5E77_A300;
    const KIND_NAV_MODULE: u16 = 0x0001;

    // 1. 验证默认材质为 Transparent 及响应式宽度断点（宽屏 260px、< 760px 缩至 240px）。
    let default_cfg = SettingsViewConfig::default();
    assert_eq!(
        default_cfg.sidebar_surface,
        SettingsSidebarSurface::Transparent
    );
    assert!((default_cfg.sidebar_width - DEFAULT_SETTINGS_SIDEBAR_WIDTH).abs() < 1e-4);
    assert!((DEFAULT_SETTINGS_SIDEBAR_WIDTH - 260.0).abs() < 1e-4);
    assert!((NARROW_SETTINGS_SIDEBAR_WIDTH - 240.0).abs() < 1e-4);
    assert!((default_cfg.resolved_sidebar_width(1280.0) - 260.0).abs() < 1e-4);
    assert!((default_cfg.resolved_sidebar_width(820.0) - 260.0).abs() < 1e-4);
    assert!((default_cfg.resolved_sidebar_width(720.0) - 240.0).abs() < 1e-4);

    struct BadgeHooks;
    impl SettingsRenderHooks for BadgeHooks {
        fn module_badge(&self, module_id: &SettingsModuleId) -> Option<SettingsBadge> {
            match module_id {
                SettingsModuleId::Custom(id) if id == "about" => Some(SettingsBadge::Dot),
                SettingsModuleId::Builtin(BuiltinSettingsModule::Network) => {
                    Some(SettingsBadge::Count(3))
                }
                SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance) => {
                    Some(SettingsBadge::Count(0))
                }
                _ => None,
            }
        }
    }

    struct SidebarShellApp {
        registry: SettingsRegistry,
        surface: SettingsSidebarSurface,
        drawer_open: bool,
    }

    impl Application for SidebarShellApp {
        type State = (SettingsStore, SettingsViewState, SettingsRegistry);

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            let mut vs = SettingsViewState::new();
            vs.nav_drawer_open = self.drawer_open;
            (SettingsStore::default(), vs, self.registry.clone())
        }

        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut unbound_app::ViewBuilder<'_>) {
            let cfg = SettingsViewConfig::new(Locale::EnUs).with_sidebar_surface(self.surface);
            let mut vs = state.1.clone();
            let mut hooks = BadgeHooks;
            render_settings_view(ui, ROOT_KEY, &cfg, &state.0, &mut vs, &state.2, &mut hooks);
        }
    }

    let mut registry = SettingsRegistry::empty();
    registry.register_module(SettingsModuleDescriptor::new(
        BuiltinSettingsModule::Appearance,
        LocalizedText::new("Appearance"),
        LocalizedText::new("Theme and colors"),
        FluentIcon::Palette,
    ));
    registry.register_module(SettingsModuleDescriptor::new(
        BuiltinSettingsModule::Network,
        LocalizedText::new("Network"),
        LocalizedText::new("Proxy and mirrors"),
        FluentIcon::Cloud,
    ));
    registry.register_footer_module(SettingsModuleDescriptor::new(
        "about",
        LocalizedText::new("About"),
        LocalizedText::new("App version and diagnostics"),
        FluentIcon::Info,
    ));

    // 2. 宽屏（1280px）下渲染固定侧栏（260px）、分组头、置底区与提示圆点/数字徽标。
    let mut rt_wide = AppRuntime::new(
        SidebarShellApp {
            registry: registry.clone(),
            surface: SettingsSidebarSurface::NavBg,
            drawer_open: false,
        },
        Vec2::new(1280.0, 900.0),
    );
    let _ = rt_wide.frame(0.0);

    let sidebar_key = unbound_app::mix_key(ROOT_KEY, 0x51de_ba20);
    let sidebar_rect = rt_wide
        .widget_rect(sidebar_key)
        .expect("Wide viewport must render fixed sidebar");
    assert!(
        (sidebar_rect.size.x - 260.0).abs() < 1.0,
        "Wide sidebar must be 260px, got {}",
        sidebar_rect.size.x
    );

    let appearance_key = encode_action_key(KIND_NAV_MODULE, 0);
    let network_key = encode_action_key(KIND_NAV_MODULE, 1);
    let updates_key = encode_action_key(KIND_NAV_MODULE, 2);

    let appearance_rect = rt_wide.widget_rect(appearance_key).unwrap();
    let updates_rect = rt_wide.widget_rect(updates_key).unwrap();
    assert!(
        updates_rect.origin.y > appearance_rect.origin.y + 400.0,
        "PinnedBottom module must be anchored at bottom of sidebar"
    );

    // 提示圆点徽标（Token::ACCENT，对齐 ADR-0121）、数字徽标与 Count(0) 隐藏校验。
    let dot_rect = rt_wide
        .widget_rect(unbound_app::mix_key(updates_key, 0xbad9_0001))
        .expect("Dot badge must render on Updates");
    assert!(
        rt_wide.scene().primitives.iter().any(|p| {
            p.fill_token_or_uv == u32::from(unbound_theme::Token::ACCENT.raw())
                && (p.size[0] - dot_rect.size.x).abs() < 0.5
                && (p.size[1] - dot_rect.size.y).abs() < 0.5
        }),
        "SettingsBadge::Dot must render with Token::ACCENT (ADR-0121)"
    );
    assert!(
        !rt_wide.scene().primitives.iter().any(|p| {
            p.fill_token_or_uv == u32::from(unbound_theme::Token::ERROR.raw())
                && (p.size[0] - dot_rect.size.x).abs() < 0.5
                && (p.size[1] - dot_rect.size.y).abs() < 0.5
        }),
        "SettingsBadge::Dot must not render with Token::ERROR"
    );
    assert!(
        rt_wide
            .widget_rect(unbound_app::mix_key(network_key, 0xbad9_0002))
            .is_some(),
        "Numeric badge must render on Network"
    );
    assert!(
        rt_wide
            .widget_rect(unbound_app::mix_key(appearance_key, 0xbad9_0002))
            .is_none(),
        "Zero count badge must stay hidden"
    );

    // 3. 窄屏（< 760px）关闭抽屉时侧栏折叠隐藏；打开抽屉时宽度收敛至 240px。
    let mut rt_narrow_closed = AppRuntime::new(
        SidebarShellApp {
            registry: registry.clone(),
            surface: SettingsSidebarSurface::Transparent,
            drawer_open: false,
        },
        Vec2::new(720.0, 900.0),
    );
    let _ = rt_narrow_closed.frame(0.0);
    assert!(
        rt_narrow_closed.widget_rect(sidebar_key).is_none(),
        "Sidebar must collapse below 900px when drawer is closed"
    );

    let mut rt_narrow_open = AppRuntime::new(
        SidebarShellApp {
            registry,
            surface: SettingsSidebarSurface::Transparent,
            drawer_open: true,
        },
        Vec2::new(720.0, 900.0),
    );
    let _ = rt_narrow_open.frame(0.0);
    let drawer_key = unbound_app::mix_key(ROOT_KEY, 0xd2a3_0001);
    let drawer_rect = rt_narrow_open
        .widget_rect(drawer_key)
        .expect("Drawer must render when drawer_open is true");
    assert!(
        (drawer_rect.size.x - 240.0).abs() < 0.5,
        "Drawer width below 760px must shrink to 240px, got {}",
        drawer_rect.size.x
    );
    assert!(
        rt_narrow_open.widget_rect(sidebar_key).is_some(),
        "Sidebar must render inside drawer when drawer_open is true"
    );
}

#[test]
fn scroll_persist_prefix_and_reset_button_visibility_work_as_configured() {
    use unbound_app::{AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome};
    use unbound_math::Vec2;
    use unbound_widgets::{PersistKey, ScrollPersistence};

    use super::{
        NAV_SCROLL_PERSIST_KEY, NoopSettingsHooks, SettingsViewConfig, render_settings_view,
    };

    const ROOT_KEY: u64 = 0x5E77_A400;

    // 1. 默认无前缀兼容既有键；配置前缀时带命名空间隔离。
    let default_cfg = SettingsViewConfig::default();
    assert_eq!(
        default_cfg.nav_scroll_persistence(),
        ScrollPersistence::Persist(PersistKey::new(NAV_SCROLL_PERSIST_KEY))
    );
    assert_eq!(
        default_cfg.content_scroll_persistence(),
        ScrollPersistence::Ephemeral
    );

    let prefixed_cfg = SettingsViewConfig::default().with_scroll_persist_prefix(Some("host_app"));
    assert_eq!(
        prefixed_cfg.nav_scroll_persistence(),
        ScrollPersistence::Persist(PersistKey::new(format!(
            "host_app.{NAV_SCROLL_PERSIST_KEY}"
        )))
    );
    assert_eq!(
        prefixed_cfg.content_scroll_persistence(),
        ScrollPersistence::Ephemeral
    );
    assert_ne!(
        default_cfg.resolve_content_scroll_target(1).0,
        prefixed_cfg.resolve_content_scroll_target(1).0,
        "scroll_persist_prefix must isolate content scroll node IDs across hosts"
    );

    // 2. 验证滚动区页尾动作区本页重置按钮显隐开关。
    struct ResetToggleApp {
        show_reset: bool,
    }

    impl Application for ResetToggleApp {
        type State = (SettingsStore, SettingsViewState, SettingsRegistry);

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            (
                SettingsStore::default(),
                SettingsViewState::new(),
                SettingsRegistry::with_default_modules(),
            )
        }

        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut unbound_app::ViewBuilder<'_>) {
            let footer = if self.show_reset {
                super::SettingsPageFooterActionsConfig::default()
            } else {
                super::SettingsPageFooterActionsConfig::hidden()
            };
            let cfg = SettingsViewConfig::new(Locale::EnUs)
                .with_scroll_persist_prefix(Some("host_app"))
                .with_page_footer_actions(footer);
            let mut vs = state.1.clone();
            let mut hooks = NoopSettingsHooks;
            render_settings_view(ui, ROOT_KEY, &cfg, &state.0, &mut vs, &state.2, &mut hooks);
        }
    }

    let reset_key = super::SETTINGS_PAGE_FOOTER_RESET_PAGE_KEY;

    let mut rt_shown = AppRuntime::new(
        ResetToggleApp { show_reset: true },
        Vec2::new(1280.0, 900.0),
    );
    let _ = rt_shown.frame(0.0);
    assert!(
        rt_shown.widget_rect(reset_key).is_some(),
        "Footer page reset button must render when page_footer_actions is default"
    );

    let mut rt_hidden = AppRuntime::new(
        ResetToggleApp { show_reset: false },
        Vec2::new(1280.0, 900.0),
    );
    let _ = rt_hidden.frame(0.0);
    assert!(
        rt_hidden.widget_rect(reset_key).is_none(),
        "Footer page reset button must be hidden when page_footer_actions is hidden"
    );
}

#[test]
fn settings_search_input_dropdown_keyboard_navigation_and_overlay_row_click() {
    use unbound_app::{
        AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome, Modifiers,
    };
    use unbound_math::Vec2;
    use unbound_widgets::{
        InputDropdownState, ScrollPersistence, input_dropdown_row_node, input_dropdown_scroll_node,
    };

    use super::view::{
        NoopSettingsHooks, SETTINGS_SEARCH_DROPDOWN_KEY, SETTINGS_SEARCH_INPUT_KEY,
        SettingsActionDecoder, SettingsKeyOutcome, SettingsViewConfig, render_settings_view,
    };

    const ROOT_KEY: u64 = 0x5E77_1564_0001;

    struct SearchDropdownApp;
    impl Application for SearchDropdownApp {
        type State = (SettingsStore, SettingsViewState, SettingsRegistry);

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            (
                SettingsStore::default(),
                SettingsViewState::new(),
                SettingsRegistry::with_default_modules(),
            )
        }

        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut unbound_app::ViewBuilder<'_>) {
            let cfg = SettingsViewConfig::new(Locale::EnUs);
            let mut vs = state.1.clone();
            let mut hooks = NoopSettingsHooks;
            render_settings_view(ui, ROOT_KEY, &cfg, &state.0, &mut vs, &state.2, &mut hooks);
        }
    }

    let mut rt = AppRuntime::new(SearchDropdownApp, Vec2::new(1280.0, 860.0));
    let _ = rt.frame(0.0);

    // 宽屏搜索框位于侧边栏标题下方（#2871）：第 1 次 Tab 直接进入搜索框。
    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    assert_eq!(rt.context().focused_raw(), Some(SETTINGS_SEARCH_INPUT_KEY));
    rt.context_mut()
        .set_text_input_value(SETTINGS_SEARCH_INPUT_KEY, "theme".to_owned());
    let mut vs = rt.state().1.clone();
    let registry = rt.state().2.clone();
    SettingsActionDecoder::sync_text_inputs(
        rt.context(),
        &mut vs,
        &registry,
        &SettingsViewConfig::default(),
    );
    rt.state_mut().1 = vs;
    assert!(rt.state().1.search_dropdown_open);
    assert_eq!(rt.state().1.search_highlighted_index, Some(0));

    let _ = rt.frame(0.0);
    let scroll_node = input_dropdown_scroll_node(SETTINGS_SEARCH_DROPDOWN_KEY);
    assert!(
        rt.scroll_areas()
            .iter()
            .any(|area| area.id == scroll_node && area.persistence == ScrollPersistence::Ephemeral),
        "InputDropdown overlay list must explicitly register Ephemeral ScrollPersistence (ADR-0062)"
    );
    assert!(
        rt.context()
            .state_store()
            .get::<InputDropdownState>(SETTINGS_SEARCH_DROPDOWN_KEY)
            .is_some(),
        "SettingsSearchDropdownWidget must store InputDropdownState"
    );

    // 键盘 ArrowDown / ArrowUp 切换高亮项，Enter 跳转并清空搜索态。
    let hits = SettingsSearchIndex::search(&registry, "theme", Locale::EnUs, 8);
    assert!(!hits.is_empty());

    let mut vs = rt.state().1.clone();
    let down_outcome = SettingsActionDecoder::handle_key_event(
        AppKey::Down,
        Modifiers::default(),
        &mut vs,
        &registry,
        rt.context(),
        Locale::EnUs,
    );
    assert_eq!(down_outcome, SettingsKeyOutcome::Consumed);
    let expected_after_down = if hits.len() > 1 { 1 } else { 0 };
    assert_eq!(vs.search_highlighted_index, Some(expected_after_down));

    let up_outcome = SettingsActionDecoder::handle_key_event(
        AppKey::Up,
        Modifiers::default(),
        &mut vs,
        &registry,
        rt.context(),
        Locale::EnUs,
    );
    assert_eq!(up_outcome, SettingsKeyOutcome::Consumed);
    assert_eq!(vs.search_highlighted_index, Some(0));

    let enter_outcome = SettingsActionDecoder::handle_key_event(
        AppKey::Enter,
        Modifiers::default(),
        &mut vs,
        &registry,
        rt.context(),
        Locale::EnUs,
    );
    assert_eq!(
        enter_outcome,
        SettingsKeyOutcome::Event(SettingsEvent::ModuleNavigated {
            module_id: hits[0].module_id.clone(),
            subpage_id: hits[0].subpage_id.clone(),
        })
    );
    assert!(vs.search_query.is_empty());
    assert!(!vs.search_dropdown_open);
    assert_eq!(
        rt.context()
            .text_input_value(SETTINGS_SEARCH_INPUT_KEY)
            .as_deref(),
        Some("")
    );

    // 再次输入查询后按 Esc 清空并收起搜索浮层。
    rt.context_mut()
        .set_text_input_value(SETTINGS_SEARCH_INPUT_KEY, "proxy".to_owned());
    SettingsActionDecoder::sync_text_inputs(
        rt.context(),
        &mut vs,
        &registry,
        &SettingsViewConfig::default(),
    );
    assert!(vs.search_dropdown_open);
    let esc_outcome = SettingsActionDecoder::handle_key_event(
        AppKey::Escape,
        Modifiers::default(),
        &mut vs,
        &registry,
        rt.context(),
        Locale::EnUs,
    );
    assert_eq!(esc_outcome, SettingsKeyOutcome::Consumed);
    assert!(vs.search_query.is_empty());
    assert!(!vs.search_dropdown_open);
    assert_eq!(
        rt.context()
            .text_input_value(SETTINGS_SEARCH_INPUT_KEY)
            .as_deref(),
        Some("")
    );

    // 验证点击 InputDropdown 行节点键（input_dropdown_row_node）也可直接解码跳转并回写清空输入框。
    rt.context_mut()
        .set_text_input_value(SETTINGS_SEARCH_INPUT_KEY, "proxy".to_owned());
    SettingsActionDecoder::sync_text_inputs(
        rt.context(),
        &mut vs,
        &registry,
        &SettingsViewConfig::default(),
    );
    let row0_key = input_dropdown_row_node(SETTINGS_SEARCH_DROPDOWN_KEY, 0);
    let settings_state = clone_store_for_test(&rt.state().0);
    let decoded = SettingsActionDecoder::decode_with_locale(
        row0_key,
        &settings_state,
        &mut vs,
        &registry,
        Locale::EnUs,
    );
    assert!(matches!(
        decoded,
        Some(SettingsEvent::ModuleNavigated {
            module_id: SettingsModuleId::Builtin(BuiltinSettingsModule::Network),
            ..
        })
    ));
    SettingsActionDecoder::sync_text_inputs(
        rt.context(),
        &mut vs,
        &registry,
        &SettingsViewConfig::default(),
    );
    assert!(vs.search_query.is_empty());
    assert_eq!(
        rt.context()
            .text_input_value(SETTINGS_SEARCH_INPUT_KEY)
            .as_deref(),
        Some("")
    );
}

#[test]
fn settings_full_page_search_mode_switches_pane_badge_and_scroll_persistence() {
    use super::view::{
        NoopSettingsHooks, SETTINGS_SEARCH_HIT_COUNT_BADGE_KEY, SETTINGS_SEARCH_INPUT_KEY,
        SettingsActionDecoder, SettingsSearchResultMode, SettingsViewConfig, encode_action_key,
        render_settings_view,
    };
    use unbound_app::{AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome};
    use unbound_math::Vec2;
    use unbound_widgets::ScrollPersistence;

    const ROOT_KEY: u64 = 0x5E77_1564_0002;
    const KIND_SEARCH_HIT: u16 = 0x0002;

    let default_cfg = SettingsViewConfig::default();
    assert_eq!(
        default_cfg.search_result_mode,
        SettingsSearchResultMode::DropdownOnly
    );
    assert_eq!(
        default_cfg.search_results_scroll_persistence(),
        ScrollPersistence::Ephemeral
    );
    let prefixed_cfg = SettingsViewConfig::default()
        .with_scroll_persist_prefix(Some("custom_host"))
        .with_search_result_mode(SettingsSearchResultMode::DropdownAndFullPage);
    assert_eq!(
        prefixed_cfg.search_results_scroll_persistence(),
        ScrollPersistence::Ephemeral
    );

    struct FullPageSearchApp;
    impl Application for FullPageSearchApp {
        type State = (SettingsStore, SettingsViewState, SettingsRegistry);

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            (
                SettingsStore::default(),
                SettingsViewState::new(),
                SettingsRegistry::with_default_modules(),
            )
        }

        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut unbound_app::ViewBuilder<'_>) {
            let cfg = SettingsViewConfig::new(Locale::EnUs)
                .with_search_result_mode(SettingsSearchResultMode::DropdownAndFullPage)
                .with_scroll_persist_prefix(Some("custom_host"));
            let mut vs = state.1.clone();
            let mut hooks = NoopSettingsHooks;
            render_settings_view(ui, ROOT_KEY, &cfg, &state.0, &mut vs, &state.2, &mut hooks);
        }
    }

    let mut rt = AppRuntime::new(FullPageSearchApp, Vec2::new(1280.0, 900.0));
    let _ = rt.frame(0.0);
    assert!(
        rt.widget_rect(SETTINGS_SEARCH_HIT_COUNT_BADGE_KEY)
            .is_none(),
        "Hit-count badge must stay hidden when query is empty"
    );

    // 输入非空查询：右侧切换全页搜索结果列表，侧栏展示命中计数徽标，且全页滚动区声明 Persist。
    rt.context_mut()
        .set_text_input_value(SETTINGS_SEARCH_INPUT_KEY, "proxy".to_owned());
    let mut vs = rt.state().1.clone();
    let registry = rt.state().2.clone();
    SettingsActionDecoder::sync_text_inputs(
        rt.context(),
        &mut vs,
        &registry,
        &SettingsViewConfig::default(),
    );
    rt.state_mut().1 = vs;
    rt.invalidate();
    let _ = rt.frame(0.0);
    assert!(
        rt.widget_rect(SETTINGS_SEARCH_HIT_COUNT_BADGE_KEY)
            .is_some(),
        "DropdownAndFullPage mode must display sidebar hit-count badge for non-empty query"
    );
    let (expected_scroll_id, expected_persistence) =
        prefixed_cfg.resolve_search_results_scroll_target("proxy");
    assert_eq!(expected_persistence, ScrollPersistence::Ephemeral);
    assert!(
        rt.scroll_areas()
            .iter()
            .any(|area| area.id == expected_scroll_id
                && area.persistence == ScrollPersistence::Ephemeral),
        "Full-page search results must register explicit Ephemeral ScrollPersistence (ADR-0062 / ADR-0151)"
    );
    let first_card_key = encode_action_key(KIND_SEARCH_HIT, 0);
    assert!(
        rt.widget_rect(first_card_key).is_some(),
        "Full-page search results must render clickable hit cards"
    );

    // 点击全页搜索结果卡：跳转至 Network 模块并清空/收起搜索态，右侧恢复模块视图。
    let settings_state = clone_store_for_test(&rt.state().0);
    let mut vs = rt.state().1.clone();
    let ev = SettingsActionDecoder::decode_with_locale(
        first_card_key,
        &settings_state,
        &mut vs,
        &registry,
        Locale::EnUs,
    );
    assert!(matches!(
        ev,
        Some(SettingsEvent::ModuleNavigated {
            module_id: SettingsModuleId::Builtin(BuiltinSettingsModule::Network),
            ..
        })
    ));
    SettingsActionDecoder::sync_text_inputs(
        rt.context(),
        &mut vs,
        &registry,
        &SettingsViewConfig::default(),
    );
    rt.state_mut().1 = vs;
    rt.invalidate();
    let _ = rt.frame(0.0);
    assert!(rt.state().1.search_query.is_empty());
    assert!(
        rt.widget_rect(SETTINGS_SEARCH_HIT_COUNT_BADGE_KEY)
            .is_none(),
        "Clearing search after hit click must hide hit-count badge"
    );
}

#[test]
fn settings_win11_breadcrumb_header_click_and_page_transition_lifecycle() {
    use unbound_anim::MotionPolicy;
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
        mix_key, win11_breadcrumb_segment_key,
    };
    use unbound_math::Vec2;

    use super::view::{
        SETTINGS_BREADCRUMB_HEADER_KEY, SettingsActionDecoder, SettingsRenderHooks,
        SettingsViewConfig, render_settings_view,
    };

    const ROOT_KEY: u64 = 0x5E77_1564_0003;
    const SUBPAGE_BODY_KEY: u64 = 0x5E77_1564_BEEF;

    struct SubpageHooks;
    impl SettingsRenderHooks for SubpageHooks {
        fn subpage_title(
            &self,
            _module_id: &SettingsModuleId,
            subpage_id: &str,
            _locale: Locale,
        ) -> Option<String> {
            match subpage_id {
                "installed" => Some("Installed extensions".to_owned()),
                "detail" => Some("Extension details".to_owned()),
                _ => None,
            }
        }

        fn render_subpage(
            &mut self,
            page: &mut unbound_app::settings::SettingsPage<'_, '_>,
            _module_id: &SettingsModuleId,
            subpage_id: &str,
            _store: &SettingsStore,
        ) -> bool {
            page.custom_block(SUBPAGE_BODY_KEY ^ 0x100, |view| {
                view.unscoped(|ui| {
                    ui.text_primary(
                        SUBPAGE_BODY_KEY,
                        format!("Subpage: {subpage_id}"),
                        14.0,
                        400,
                    );
                });
            });
            true
        }
    }

    struct BreadcrumbApp;
    impl Application for BreadcrumbApp {
        type State = (SettingsStore, SettingsViewState, SettingsRegistry);

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            (
                SettingsStore::default(),
                SettingsViewState::new(),
                SettingsRegistry::with_default_modules(),
            )
        }

        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let cfg = SettingsViewConfig::new(Locale::EnUs);
            let mut vs = state.1.clone();
            let mut hooks = SubpageHooks;
            render_settings_view(ui, ROOT_KEY, &cfg, &state.0, &mut vs, &state.2, &mut hooks);
        }
    }

    let host_key = mix_key(ROOT_KEY, 0xc017_72a5);
    let mut rt = AppRuntime::new(BreadcrumbApp, Vec2::new(1280.0, 860.0));
    let _ = rt.frame(0.0);
    assert!(
        rt.widget_rect(host_key).is_some(),
        "Settings content pane must mount managed content_transition_host"
    );
    assert!(!rt.state().1.page_transition.is_animating());

    // 钻入两级子页：由 content_transition_host 统一承载转场，不再启用手工 page_transition 状态机。
    rt.state_mut().1.push_subpage("installed");
    assert!(!rt.state().1.page_transition.is_animating());
    assert!(!rt.state().1.page_transition_transform().active);

    rt.state_mut().1.push_subpage("detail");
    rt.invalidate();
    let _ = rt.frame(0.0);
    assert!(
        rt.widget_rect(SETTINGS_BREADCRUMB_HEADER_KEY).is_some(),
        "Nested subpage must render standard win11_breadcrumb_header"
    );
    let seg0_key = win11_breadcrumb_segment_key(SETTINGS_BREADCRUMB_HEADER_KEY, 0);
    let seg1_key = win11_breadcrumb_segment_key(SETTINGS_BREADCRUMB_HEADER_KEY, 1);
    assert!(
        rt.widget_rect(seg0_key).is_some() && rt.widget_rect(seg1_key).is_some(),
        "Breadcrumb ancestor segments 0 and 1 must be clickable hit targets"
    );
    assert!(
        rt.widget_rect(SUBPAGE_BODY_KEY).is_some(),
        "render_subpage hook must take over subpage body rendering"
    );

    // 点击第 1 段面包屑（"Installed extensions"）：回退至第一层子页。
    let settings_state = clone_store_for_test(&rt.state().0);
    let registry = rt.state().2.clone();
    let mut vs = rt.state().1.clone();
    let ev_seg1 = SettingsActionDecoder::decode_with_locale(
        seg1_key,
        &settings_state,
        &mut vs,
        &registry,
        Locale::EnUs,
    );
    assert_eq!(
        ev_seg1,
        Some(SettingsEvent::ModuleNavigated {
            module_id: SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance),
            subpage_id: Some("installed".to_owned()),
        })
    );
    assert_eq!(vs.subpage_stack, vec!["installed".to_owned()]);
    assert!(!vs.page_transition.is_animating());

    // 点击第 0 段面包屑（模块根标题）：回退至模块顶层并清空子页栈。
    let ev_seg0 = SettingsActionDecoder::decode_with_locale(
        seg0_key,
        &settings_state,
        &mut vs,
        &registry,
        Locale::EnUs,
    );
    assert_eq!(
        ev_seg0,
        Some(SettingsEvent::ModuleNavigated {
            module_id: SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance),
            subpage_id: None,
        })
    );
    assert!(vs.subpage_stack.is_empty());

    // 兼容存根 tick_page_transition* 恒返回 false，且不阻断内容区。
    assert!(!vs.tick_page_transition(0.016));
    assert!(!vs.tick_page_transition_with_policy(0.016, MotionPolicy::reduced()));
    assert!(!vs.page_transition.is_animating());
    assert!(!vs.page_transition_transform().active);
}

#[test]
fn settings_managed_transition_keeps_content_subpage_and_full_search_opaque_without_manual_tick() {
    use unbound_anim::MotionPolicy;
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
        mix_key,
    };
    use unbound_math::{Rect, Vec2};

    use super::view::{
        SETTINGS_PAGE_TRANSITION_KEY, SettingsRenderHooks, SettingsSearchResultMode,
        SettingsViewConfig, render_settings_view,
    };

    const ROOT_KEY: u64 = 0x5E77_1725_0001;
    const SUBPAGE_CARD_KEY: u64 = 0x5E77_1725_50B1;

    struct SubpageHooks;
    impl SettingsRenderHooks for SubpageHooks {
        fn subpage_title(
            &self,
            _module_id: &SettingsModuleId,
            subpage_id: &str,
            _locale: Locale,
        ) -> Option<String> {
            Some(format!("Subpage {subpage_id}"))
        }

        fn render_subpage(
            &mut self,
            page: &mut unbound_app::settings::SettingsPage<'_, '_>,
            _module_id: &SettingsModuleId,
            subpage_id: &str,
            _store: &SettingsStore,
        ) -> bool {
            page.custom_block(SUBPAGE_CARD_KEY ^ 0x100, |view| {
                view.unscoped(|ui| {
                    ui.text_primary(
                        SUBPAGE_CARD_KEY,
                        format!("Subpage content: {subpage_id}"),
                        14.0,
                        400,
                    );
                });
            });
            true
        }
    }

    struct ManagedTransitionApp;
    impl Application for ManagedTransitionApp {
        type State = (SettingsStore, SettingsViewState, SettingsRegistry);

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            (
                SettingsStore::default(),
                SettingsViewState::new(),
                SettingsRegistry::with_default_modules(),
            )
        }

        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let cfg = SettingsViewConfig::new(Locale::EnUs)
                .with_search_result_mode(SettingsSearchResultMode::DropdownAndFullPage);
            let mut vs = state.1.clone();
            let mut hooks = SubpageHooks;
            render_settings_view(ui, ROOT_KEY, &cfg, &state.0, &mut vs, &state.2, &mut hooks);
        }
    }

    let host_key = mix_key(ROOT_KEY, 0xc017_72a5);
    let body_col_key = mix_key(ROOT_KEY, 0xc017_c010);
    let pane_key = mix_key(ROOT_KEY, 0xc017_a000);

    let count_opaque_primitives_in =
        |rt: &AppRuntime<ManagedTransitionApp>, bounds: Rect| -> usize {
            rt.scene()
                .primitives
                .iter()
                .filter(|p| {
                    let cx = p.local_pos[0] + p.size[0] * 0.5;
                    let cy = p.local_pos[1] + p.size[1] * 0.5;
                    cx >= bounds.origin.x
                        && cx <= bounds.origin.x + bounds.size.x
                        && cy >= bounds.origin.y
                        && cy <= bounds.origin.y + bounds.size.y
                        && (p.opacity() - 1.0).abs() < 1e-3
                })
                .count()
        };

    let settle_runtime = |rt: &mut AppRuntime<ManagedTransitionApp>| {
        for _ in 0..80 {
            let dirty = rt.tick(0.05);
            let _ = rt.frame(0.05);
            if dirty == DirtyFlags::NONE {
                break;
            }
        }
    };

    let mut rt = AppRuntime::new(ManagedTransitionApp, Vec2::new(1280.0, 860.0));
    rt.set_motion_policy(MotionPolicy::normal());
    let _ = rt.frame(0.0);

    // 不得在 content_transition_host 内再嵌套手工 page_transition_container。
    assert!(
        rt.widget_rect(SETTINGS_PAGE_TRANSITION_KEY).is_none(),
        "nested manual page_transition_container must be removed"
    );
    assert!(
        rt.widget_rect(host_key).is_some(),
        "content_transition_host must be mounted"
    );

    // 1. 模块切换（完全不调用 tick_page_transition*）：由 AppRuntime::tick 自动收敛至 opacity = 1.0。
    rt.state_mut().1.navigate_to(
        SettingsModuleId::Builtin(BuiltinSettingsModule::Display),
        None,
    );
    assert!(!rt.state_mut().1.tick_page_transition(0.016));
    assert!(
        !rt.state_mut()
            .1
            .tick_page_transition_with_policy(0.016, MotionPolicy::normal())
    );
    rt.invalidate();
    let _ = rt.frame(0.0);
    settle_runtime(&mut rt);

    let body_rect = rt
        .widget_rect(body_col_key)
        .expect("display module body must be laid out after module switch");
    assert!(
        count_opaque_primitives_in(&rt, body_rect) > 0,
        "module body primitives must settle to opacity 1.0 without manual tick_page_transition"
    );

    // 2. 钻入/弹出子页（完全不调用 tick_page_transition*）：通过 active_page_id 触发托管转场并保持可见。
    rt.state_mut().1.push_subpage("advanced");
    rt.invalidate();
    let _ = rt.frame(0.0);
    assert_ne!(
        rt.tick(1.0 / 60.0),
        DirtyFlags::NONE,
        "push_subpage must trigger managed content_transition_host animation"
    );
    settle_runtime(&mut rt);

    let subpage_rect = rt
        .widget_rect(SUBPAGE_CARD_KEY)
        .expect("subpage body must remain mounted after push_subpage");
    assert!(
        count_opaque_primitives_in(&rt, subpage_rect) > 0,
        "subpage body primitives must settle to opacity 1.0 without manual tick"
    );

    let popped = rt.state_mut().1.pop_subpage();
    assert_eq!(popped.as_deref(), Some("advanced"));
    rt.invalidate();
    let _ = rt.frame(0.0);
    settle_runtime(&mut rt);

    let returned_body_rect = rt
        .widget_rect(body_col_key)
        .expect("parent module body must be restored after pop_subpage");
    assert!(
        count_opaque_primitives_in(&rt, returned_body_rect) > 0,
        "parent module body primitives must settle to opacity 1.0 after pop_subpage"
    );

    // 3. 模块切换后立即进入全页搜索（无任何手动 tick）：全页搜索分支无手工阻塞门控，立即不透明可见。
    rt.state_mut().1.navigate_to(
        SettingsModuleId::Builtin(BuiltinSettingsModule::Language),
        None,
    );
    rt.state_mut().1.search_query = "theme".to_owned();
    rt.invalidate();
    let _ = rt.frame(0.0);

    let pane_rect = rt
        .widget_rect(pane_key)
        .expect("settings content pane must exist in full-page search mode");
    assert!(
        rt.widget_rect(SETTINGS_PAGE_TRANSITION_KEY).is_none(),
        "full-page search must not be gated by manual page_transition_container"
    );
    assert!(
        count_opaque_primitives_in(&rt, pane_rect) > 0,
        "full-page search results must render with opacity 1.0 immediately without manual tick"
    );
}

#[test]
fn settings_sidebar_zone_registry_protects_builtins_and_scopes_reorder_to_app() {
    use crate::{SettingsSidebarZone, SidebarEntry};
    use unbound_widgets::WidgetIcon;

    let mut registry = SettingsRegistry::with_default_modules();

    // 1. 内置模块防篡改：register_module 不可覆盖标题、图标或分区，仅合并额外可搜索项。
    let tampered = SettingsModuleDescriptor {
        id: SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance),
        kind: SettingsModuleKind::Builtin(BuiltinSettingsModule::Appearance),
        title: LocalizedText::new("Hacked").with_translation("zh-CN", "篡改"),
        description: LocalizedText::new("Hacked desc"),
        icon: WidgetIcon::from(FluentIcon::Warning),
        placement: SettingsModulePlacement::PinnedBottom,
        conditional: false,
        items: vec![SettingsItemMeta::new(
            "appearance.extra_probe",
            BuiltinSettingsModule::Appearance,
            LocalizedText::new("Extra Probe").with_translation("zh-CN", "额外探测"),
            LocalizedText::new("Extra searchable item"),
        )],
    };
    registry.register_module(tampered);

    let appearance = registry
        .find_module(&SettingsModuleId::Builtin(
            BuiltinSettingsModule::Appearance,
        ))
        .unwrap();
    assert_eq!(appearance.title_for(Locale::EnUs), "Appearance");
    assert_eq!(appearance.title_for(Locale::ZhCn), "外观");
    assert_eq!(
        appearance.icon,
        WidgetIcon::fluent_color(BuiltinSettingsModule::Appearance.color_icon())
    );
    assert_eq!(appearance.placement, SettingsModulePlacement::Primary);
    assert_eq!(
        registry.zone_of(&SettingsModuleId::Builtin(
            BuiltinSettingsModule::Appearance
        )),
        Some(SettingsSidebarZone::Experience)
    );
    assert!(
        appearance
            .items
            .iter()
            .any(|item| item.item_id == "appearance.extra_probe")
    );

    // 2. 自定义模块默认归入 App 区；register_module_in_zone 可追加 System 尾项。
    registry.register_module(SettingsModuleDescriptor::new(
        "custom_projects",
        LocalizedText::new("Projects").with_translation("zh-CN", "项目"),
        LocalizedText::new("Project defaults"),
        FluentIcon::Folder,
    ));
    registry.register_module(SettingsModuleDescriptor::new(
        "extensions",
        LocalizedText::new("Extensions").with_translation("zh-CN", "扩展"),
        LocalizedText::new("Extension host"),
        FluentIcon::Settings,
    ));
    registry.register_module_in_zone(
        SettingsSidebarZone::System,
        SettingsModuleDescriptor::new(
            "custom_telemetry",
            LocalizedText::new("Telemetry").with_translation("zh-CN", "遥测"),
            LocalizedText::new("Runtime telemetry"),
            FluentIcon::Info,
        ),
    );

    assert_eq!(
        registry.zone_of(&SettingsModuleId::from("custom_projects")),
        Some(SettingsSidebarZone::App)
    );
    assert_eq!(
        registry.zone_of(&SettingsModuleId::from("custom_telemetry")),
        Some(SettingsSidebarZone::System)
    );

    // 3. reorder_modules 与 insert_module_at 仅在 App 区内生效。
    registry.reorder_modules(&[
        SettingsModuleId::Builtin(BuiltinSettingsModule::Updates),
        SettingsModuleId::from("extensions"),
        SettingsModuleId::from("custom_projects"),
    ]);
    registry.insert_module_at(
        1,
        SettingsModuleDescriptor::new(
            "keybindings",
            LocalizedText::new("Keybindings").with_translation("zh-CN", "快捷键"),
            LocalizedText::new("Keybinding presets"),
            FluentIcon::Keyboard,
        ),
    );

    let projection = registry.project_sidebar(Locale::EnUs);
    let item_ids: Vec<&str> = projection
        .entries
        .iter()
        .filter_map(|e| match e {
            SidebarEntry::Item { module_id, .. } => Some(module_id.id_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        item_ids,
        vec![
            "appearance",
            "background",
            "display",
            "language",
            "workspace",
            "input_and_search",
            "extensions",
            "keybindings",
            "custom_projects",
            "network",
            "prompts_and_behavior",
            "storage",
            "updates",
            "custom_telemetry",
        ]
    );
}

#[test]
fn project_sidebar_folds_empty_zones_and_eliminates_orphan_separators() {
    use crate::{SETTINGS_SIDEBAR_FOOTER_MAX_ITEMS, SettingsSidebarZone, SidebarEntry};

    fn assert_no_orphan_separators(entries: &[SidebarEntry]) {
        assert!(!matches!(entries.first(), Some(SidebarEntry::Separator)));
        assert!(!matches!(entries.last(), Some(SidebarEntry::Separator)));
        for pair in entries.windows(2) {
            assert!(
                !(matches!(pair[0], SidebarEntry::Separator)
                    && matches!(pair[1], SidebarEntry::Separator)),
                "Consecutive separators detected in {entries:?}"
            );
        }
    }

    // 1. 默认 8 模块（无 App 项）：Experience(5) + Separator + System(3)。
    let default_reg = SettingsRegistry::with_default_modules();
    let default_proj = default_reg.project_sidebar(Locale::EnUs);
    assert_no_orphan_separators(&default_proj.entries);
    assert_eq!(
        default_proj
            .entries
            .iter()
            .filter(|e| matches!(e, SidebarEntry::Separator))
            .count(),
        1
    );
    assert!(default_proj.footer_items.is_empty());

    // 2. 三区均有内容时保持扁平无分组头：Experience + Sep + App + Sep + System。
    let mut three_zone = SettingsRegistry::with_default_modules();
    three_zone.register_module_in_zone(
        SettingsSidebarZone::App,
        SettingsModuleDescriptor::new(
            "editor",
            LocalizedText::new("Editor").with_translation("zh-CN", "编辑器"),
            LocalizedText::new("Editor options"),
            FluentIcon::Edit,
        ),
    );
    three_zone.register_module_in_zone(
        SettingsSidebarZone::App,
        SettingsModuleDescriptor::new(
            "terminal",
            LocalizedText::new("Terminal").with_translation("zh-CN", "终端"),
            LocalizedText::new("Terminal options"),
            FluentIcon::Code,
        ),
    );
    let three_proj = three_zone.project_sidebar(Locale::ZhCn);
    assert_no_orphan_separators(&three_proj.entries);
    assert_eq!(
        three_proj
            .entries
            .iter()
            .filter(|e| matches!(e, SidebarEntry::Separator))
            .count(),
        2
    );
    assert!(
        !three_proj
            .entries
            .iter()
            .any(|e| matches!(e, SidebarEntry::Header { .. }))
    );

    // 3. 裁剪整个 Experience 区：无首部孤儿分隔线。
    let mut no_exp = three_zone.clone();
    for b in [
        BuiltinSettingsModule::Appearance,
        BuiltinSettingsModule::Background,
        BuiltinSettingsModule::Display,
        BuiltinSettingsModule::Language,
        BuiltinSettingsModule::Workspace,
        BuiltinSettingsModule::InputAndSearch,
        BuiltinSettingsModule::Shortcuts,
    ] {
        no_exp.without_module(b);
    }
    let no_exp_proj = no_exp.project_sidebar(Locale::EnUs);
    assert_no_orphan_separators(&no_exp_proj.entries);
    assert_eq!(
        no_exp_proj
            .entries
            .iter()
            .filter(|e| matches!(e, SidebarEntry::Separator))
            .count(),
        1
    );

    // 4. 裁剪整个 System 区：无尾部孤儿分隔线。
    let mut no_sys = three_zone.clone();
    for b in [
        BuiltinSettingsModule::Network,
        BuiltinSettingsModule::PromptsAndBehavior,
        BuiltinSettingsModule::Storage,
        BuiltinSettingsModule::Diagnostics,
        BuiltinSettingsModule::Mcp,
        BuiltinSettingsModule::SystemAndPermissions,
        BuiltinSettingsModule::Installation,
        BuiltinSettingsModule::Updates,
    ] {
        no_sys.without_module(b);
    }
    let no_sys_proj = no_sys.project_sidebar(Locale::EnUs);
    assert_no_orphan_separators(&no_sys_proj.entries);
    assert_eq!(
        no_sys_proj
            .entries
            .iter()
            .filter(|e| matches!(e, SidebarEntry::Separator))
            .count(),
        1
    );

    // 5. 仅剩单区单模块：零分隔线。
    let mut single = SettingsRegistry::empty();
    single.register_module_in_zone(
        SettingsSidebarZone::System,
        SettingsModuleDescriptor::new(
            "about",
            LocalizedText::new("About"),
            LocalizedText::new("About"),
            FluentIcon::Info,
        ),
    );
    let single_proj = single.project_sidebar(Locale::EnUs);
    assert_no_orphan_separators(&single_proj.entries);
    assert_eq!(single_proj.entries.len(), 1);

    // 6. Footer 硬限 ≤ 2 项。
    single
        .register_footer_module(SettingsModuleDescriptor::new(
            "footer_1",
            LocalizedText::new("Footer 1"),
            LocalizedText::new("Footer 1"),
            FluentIcon::Info,
        ))
        .register_footer_module(SettingsModuleDescriptor::new(
            "footer_2",
            LocalizedText::new("Footer 2"),
            LocalizedText::new("Footer 2"),
            FluentIcon::Help,
        ));
    let footer_proj = single.project_sidebar(Locale::EnUs);
    assert_eq!(
        footer_proj.footer_items.len(),
        SETTINGS_SIDEBAR_FOOTER_MAX_ITEMS
    );
}

#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "at most 2 modules")]
fn footer_exceeding_two_items_triggers_debug_assert() {
    let mut reg = SettingsRegistry::empty();
    for idx in 1..=3 {
        reg.register_footer_module(SettingsModuleDescriptor::new(
            format!("footer_{idx}"),
            LocalizedText::new(format!("Footer {idx}")),
            LocalizedText::new("Footer"),
            FluentIcon::Info,
        ));
    }
}

#[test]
fn authoritative_bilingual_naming_syncs_sidebar_header_and_search_with_short_keywords() {
    use crate::SettingsSearchIndex;

    let reg = SettingsRegistry::with_default_modules();
    let lang = reg
        .find_module(&SettingsModuleId::Builtin(BuiltinSettingsModule::Language))
        .unwrap();
    let net = reg
        .find_module(&SettingsModuleId::Builtin(BuiltinSettingsModule::Network))
        .unwrap();

    assert_eq!(lang.title_for(Locale::EnUs), "Language & Region");
    assert_eq!(lang.title_for(Locale::ZhCn), "语言与区域");
    assert_eq!(net.title_for(Locale::EnUs), "Network & Proxy");
    assert_eq!(net.title_for(Locale::ZhCn), "网络与代理");

    // 旧短词检索零退化，且命中结果的 module_title 返回新权威命名。
    let hits_lang_en = SettingsSearchIndex::search(&reg, "Language", Locale::EnUs, 8);
    assert!(hits_lang_en.iter().any(|h| h.module_id
        == SettingsModuleId::Builtin(BuiltinSettingsModule::Language)
        && h.module_title == "Language & Region"));
    let hits_lang_zh = SettingsSearchIndex::search(&reg, "语言", Locale::ZhCn, 8);
    assert!(hits_lang_zh.iter().any(|h| h.module_id
        == SettingsModuleId::Builtin(BuiltinSettingsModule::Language)
        && h.module_title == "语言与区域"));
    let hits_net_en = SettingsSearchIndex::search(&reg, "Network", Locale::EnUs, 8);
    assert!(hits_net_en.iter().any(|h| h.module_id
        == SettingsModuleId::Builtin(BuiltinSettingsModule::Network)
        && h.module_title == "Network & Proxy"));
    let hits_net_zh = SettingsSearchIndex::search(&reg, "网络", Locale::ZhCn, 8);
    assert!(hits_net_zh.iter().any(|h| h.module_id
        == SettingsModuleId::Builtin(BuiltinSettingsModule::Network)
        && h.module_title == "网络与代理"));
}

#[test]
fn declarative_sidebar_focus_skips_headers_and_separators_and_aligns_geometry() {
    use super::{NoopSettingsHooks, SettingsViewConfig, encode_action_key, render_settings_view};
    use unbound_app::{
        AppContext, AppEvent, AppKey, Application, DirtyFlags, EventOutcome, KeyboardA11yHarness,
        Modifiers, mix_key,
    };
    use unbound_theme::typography;

    const ROOT_KEY: u64 = 0x5E77_1636;
    const KIND_NAV_MODULE: u16 = 0x0001;

    struct ZoneSidebarApp {
        registry: SettingsRegistry,
    }

    impl Application for ZoneSidebarApp {
        type State = (SettingsStore, SettingsViewState, SettingsRegistry);

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            (
                SettingsStore::default(),
                SettingsViewState::new(),
                self.registry.clone(),
            )
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Click { node, .. } = event
                && let Some(ev) = ctx.take_action::<SettingsEvent>(node)
            {
                if let SettingsEvent::ModuleNavigated { module_id, .. } = &ev {
                    state.1.active_module = module_id.clone();
                }
                crate::apply_event(&mut state.0, &mut SettingsViewState::default(), &ev);
                return EventOutcome::stopping(DirtyFlags::ALL);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut unbound_app::ViewBuilder<'_>) {
            let cfg = SettingsViewConfig::new(Locale::EnUs);
            let mut vs = state.1.clone();
            let mut hooks = NoopSettingsHooks;
            render_settings_view(ui, ROOT_KEY, &cfg, &state.0, &mut vs, &state.2, &mut hooks);
        }
    }

    let mut reg = SettingsRegistry::with_default_modules();
    reg.register_module_in_zone(
        crate::SettingsSidebarZone::App,
        SettingsModuleDescriptor::new(
            "custom_keybindings",
            LocalizedText::new("Custom Keybindings").with_translation("zh-CN", "自定义键位"),
            LocalizedText::new("Keyboard shortcuts"),
            FluentIcon::Keyboard,
        ),
    );
    reg.register_footer_module(SettingsModuleDescriptor::new(
        "about",
        LocalizedText::new("About").with_translation("zh-CN", "关于"),
        LocalizedText::new("Version info"),
        FluentIcon::Info,
    ));

    let mut h = KeyboardA11yHarness::new(ZoneSidebarApp { registry: reg }, 1280, 900);
    let _ = h.settle_frame();

    let sidebar_key = mix_key(ROOT_KEY, 0x51de_ba20);
    // Experience(6 项默认可见) 后索引 6 为 Separator，无静态分组头。
    let sep_after_exp_key = mix_key(sidebar_key, 0x5e9a_0000 ^ 6);

    let sep_rect = h
        .runtime()
        .widget_rect(sep_after_exp_key)
        .expect("Separator between Experience and App must render");
    assert!(
        (sep_rect.size.y - typography::geometry::SETTINGS_SIDEBAR_SEPARATOR_HEIGHT).abs() < 0.5,
        "Separator height must match 9.0px constant, got {}",
        sep_rect.size.y
    );

    // 验证键盘 Roving 导航自动跳过 Separator 与 Header，从 InputAndSearch(idx 5) 直接跳到 custom_keybindings(idx 6)，再到 Storage(idx 7)。
    let language_key = encode_action_key(KIND_NAV_MODULE, 5);
    let shortcuts_key = encode_action_key(KIND_NAV_MODULE, 7);
    let network_key = encode_action_key(KIND_NAV_MODULE, 8);

    h.runtime_mut().focus_node(Some(language_key));
    let _ = h.settle_frame();
    assert_eq!(h.focused(), Some(language_key));

    let bare = Modifiers::default();
    let _ = h.key_down(AppKey::Down, bare);
    let _ = h.key_up(AppKey::Down, bare);
    let _ = h.settle_frame();
    assert_eq!(
        h.focused(),
        Some(shortcuts_key),
        "ArrowDown from Language must skip Separator & Header and land on shortcuts"
    );

    let _ = h.key_down(AppKey::Down, bare);
    let _ = h.key_up(AppKey::Down, bare);
    let _ = h.settle_frame();
    assert_eq!(
        h.focused(),
        Some(network_key),
        "ArrowDown from shortcuts must skip Separator and land on Network & Proxy"
    );

    // 验证 Enter 激活与模块 ID 1:1 一致。
    let _ = h.enter();
    let _ = h.settle_frame();
    assert_eq!(
        h.state().1.active_module,
        SettingsModuleId::Builtin(BuiltinSettingsModule::Network)
    );
}

struct AnimationsTestApp {
    locale: Locale,
    motion: MotionSettings,
    sys_reduced: bool,
    view_state: SettingsViewState,
}

impl unbound_app::Application for AnimationsTestApp {
    type State = (SettingsStore, SettingsViewState, SettingsRegistry);

    fn init(&mut self, _: &mut unbound_app::AppContext) -> Self::State {
        let mut state = SettingsStore::default();
        store_set_motion_settings(&mut state, &self.motion);
        (
            state,
            self.view_state.clone(),
            SettingsRegistry::with_default_modules(),
        )
    }

    fn reduce(
        &mut self,
        _: &mut Self::State,
        event: unbound_app::AppEvent,
        _: &mut unbound_app::AppContext,
    ) -> unbound_app::EventOutcome {
        let dirty = match event {
            unbound_app::AppEvent::Resize { .. } => {
                unbound_app::DirtyFlags::LAYOUT.merge(unbound_app::DirtyFlags::PAINT)
            }
            _ => unbound_app::DirtyFlags::NONE,
        };
        unbound_app::EventOutcome::new(dirty)
    }

    fn view(&mut self, state: &Self::State, ui: &mut unbound_app::ViewBuilder<'_>) {
        let cfg = super::SettingsViewConfig::new(self.locale)
            .with_system_reduced_motion(self.sys_reduced);
        let mut vs = state.1.clone();
        let mut hooks = super::NoopSettingsHooks;
        super::render_settings_view(
            ui,
            0xA114_0001,
            &cfg,
            &state.0,
            &mut vs,
            &state.2,
            &mut hooks,
        );
    }
}

#[test]
fn appearance_animations_expander_renders_six_rows_and_deprecates_zero_speed() {
    use unbound_anim::MotionCategory;
    use unbound_app::AppRuntime;
    use unbound_math::Vec2;

    assert_eq!(
        super::ANIMATION_SPEED_PRESETS,
        [0.5, 0.75, 1.0, 1.25, 1.5, 2.0]
    );
    assert!(
        super::ANIMATION_SPEED_PRESETS
            .iter()
            .all(|&s| (s - 0.0).abs() > 0.1),
        "0.0x Off speed preset must be deprecated"
    );

    let mut view_state = SettingsViewState::default();
    view_state.toggle_section("appearance.animations");

    let mut rt = AppRuntime::new(
        AnimationsTestApp {
            locale: Locale::EnUs,
            motion: MotionSettings::default(),
            sys_reduced: false,
            view_state,
        },
        Vec2::new(1280.0, 1080.0),
    );
    let _ = rt.frame(1.0 / 60.0);
    for _ in 0..30 {
        let _ = rt.tick(0.05);
        let _ = rt.frame(0.05);
    }

    assert!(
        rt.widget_rect(super::SETTINGS_EXPANDER_ANIMATIONS_KEY)
            .is_some()
    );
    assert!(
        rt.widget_rect(super::SETTINGS_SWITCH_ANIMATIONS_MASTER_KEY)
            .is_some()
    );
    assert!(
        rt.widget_rect(super::SETTINGS_SELECT_REDUCED_MOTION_KEY)
            .is_some()
    );
    assert!(
        rt.widget_rect(super::SETTINGS_SELECT_ANIM_SPEED_KEY)
            .is_some()
    );
    assert_eq!(MotionCategory::ALL.len(), 5);
    for cat in MotionCategory::ALL {
        assert!(
            rt.widget_rect(super::settings_motion_category_speed_key(cat))
                .is_some(),
            "missing speed select for {cat:?}"
        );
        assert!(
            rt.widget_rect(super::settings_motion_category_toggle_key(cat))
                .is_some(),
            "missing toggle switch for {cat:?}"
        );
    }
}

#[test]
fn appearance_animations_anti_lockout_disabled_matrix() {
    use unbound_anim::MotionCategory;
    use unbound_app::AppRuntime;
    use unbound_math::Vec2;

    let find_disabled = |rt: &AppRuntime<AnimationsTestApp>, key: u64| {
        rt.semantics()
            .iter()
            .find(|(id, _)| *id == key)
            .map(|(_, node)| node.disabled)
    };

    let render_case = |motion: MotionSettings, sys_reduced: bool| {
        let mut view_state = SettingsViewState::default();
        view_state.toggle_section("appearance.animations");

        let mut rt = AppRuntime::new(
            AnimationsTestApp {
                locale: Locale::EnUs,
                motion,
                sys_reduced,
                view_state,
            },
            Vec2::new(1280.0, 1080.0),
        );
        let _ = rt.frame(1.0 / 60.0);
        for _ in 0..30 {
            let _ = rt.tick(0.05);
            let _ = rt.frame(0.05);
        }
        rt
    };

    // 1. 总开关关闭：第 1–6 行全部禁用。
    let rt_off = render_case(
        MotionSettings {
            enabled: false,
            ..MotionSettings::default()
        },
        false,
    );
    assert_eq!(
        find_disabled(&rt_off, super::SETTINGS_SELECT_REDUCED_MOTION_KEY),
        Some(true)
    );
    assert_eq!(
        find_disabled(&rt_off, super::SETTINGS_SELECT_ANIM_SPEED_KEY),
        Some(true)
    );
    for cat in MotionCategory::ALL {
        assert_eq!(
            find_disabled(&rt_off, super::settings_motion_category_speed_key(cat)),
            Some(true)
        );
        assert_eq!(
            find_disabled(&rt_off, super::settings_motion_category_toggle_key(cat)),
            Some(true)
        );
    }

    // 2. 总开关开启 + 减弱动态生效（FollowSystem 且 OS 开启）：第 1 行必须保持可用（防锁死），第 2–6 行禁用。
    let rt_reduced = render_case(MotionSettings::default(), true);
    assert_eq!(
        find_disabled(&rt_reduced, super::SETTINGS_SELECT_REDUCED_MOTION_KEY),
        Some(false),
        "Reduced motion selector must remain enabled to prevent lockout"
    );
    assert_eq!(
        find_disabled(&rt_reduced, super::SETTINGS_SELECT_ANIM_SPEED_KEY),
        Some(true)
    );
    for cat in MotionCategory::ALL {
        assert_eq!(
            find_disabled(&rt_reduced, super::settings_motion_category_speed_key(cat)),
            Some(true)
        );
        assert_eq!(
            find_disabled(&rt_reduced, super::settings_motion_category_toggle_key(cat)),
            Some(true)
        );
    }

    // 3. 总开关开启 + 仅关闭 Scrolling 分类：仅禁用 Scrolling 的速度 Select，开关与其他分类仍可用。
    let mut partial = MotionSettings::default();
    partial.categories.scrolling.enabled = false;
    let rt_partial = render_case(partial, false);
    assert_eq!(
        find_disabled(&rt_partial, super::SETTINGS_SELECT_REDUCED_MOTION_KEY),
        Some(false)
    );
    assert_eq!(
        find_disabled(&rt_partial, super::SETTINGS_SELECT_ANIM_SPEED_KEY),
        Some(false)
    );
    assert_eq!(
        find_disabled(
            &rt_partial,
            super::settings_motion_category_speed_key(MotionCategory::Scrolling)
        ),
        Some(true)
    );
    assert_eq!(
        find_disabled(
            &rt_partial,
            super::settings_motion_category_toggle_key(MotionCategory::Scrolling)
        ),
        Some(false)
    );
    assert_eq!(
        find_disabled(
            &rt_partial,
            super::settings_motion_category_speed_key(MotionCategory::Movement)
        ),
        Some(false)
    );
    assert_eq!(
        find_disabled(
            &rt_partial,
            super::settings_motion_category_speed_key(MotionCategory::LayoutTransition)
        ),
        Some(false)
    );

    // 4. 总开关开启 + 仅关闭 LayoutTransition 分类：仅禁用 LayoutTransition 的速度 Select，开关与其他分类仍可用。
    let mut partial_lt = MotionSettings::default();
    partial_lt.categories.layout_transition.enabled = false;
    let rt_partial_lt = render_case(partial_lt, false);
    assert_eq!(
        find_disabled(
            &rt_partial_lt,
            super::settings_motion_category_speed_key(MotionCategory::LayoutTransition)
        ),
        Some(true)
    );
    assert_eq!(
        find_disabled(
            &rt_partial_lt,
            super::settings_motion_category_toggle_key(MotionCategory::LayoutTransition)
        ),
        Some(false)
    );
    assert_eq!(
        find_disabled(
            &rt_partial_lt,
            super::settings_motion_category_speed_key(MotionCategory::Scrolling)
        ),
        Some(false)
    );
}

#[test]
fn appearance_animations_search_routes_expands_and_highlights() {
    use unbound_anim::MotionCategory;
    use unbound_app::AppRuntime;
    use unbound_math::Vec2;

    let registry = SettingsRegistry::with_default_modules();
    let cases = [
        ("animations", Locale::EnUs, "appearance.animations"),
        ("动画", Locale::ZhCn, "appearance.animations"),
        (
            "reduced motion",
            Locale::EnUs,
            "appearance.animations.reduced_motion",
        ),
        (
            "减弱动态效果",
            Locale::ZhCn,
            "appearance.animations.reduced_motion",
        ),
        (
            "default animation speed",
            Locale::EnUs,
            "appearance.animations.speed",
        ),
        ("默认动画速度", Locale::ZhCn, "appearance.animations.speed"),
        ("movement", Locale::EnUs, "appearance.animations.movement"),
        ("移动与转场", Locale::ZhCn, "appearance.animations.movement"),
        (
            "surface transitions",
            Locale::EnUs,
            "appearance.animations.surface_fade",
        ),
        (
            "显隐与材质",
            Locale::ZhCn,
            "appearance.animations.surface_fade",
        ),
        (
            "smooth scrolling",
            Locale::EnUs,
            "appearance.animations.scrolling",
        ),
        ("平滑滚动", Locale::ZhCn, "appearance.animations.scrolling"),
        (
            "decorative",
            Locale::EnUs,
            "appearance.animations.decorative",
        ),
        (
            "装饰与循环",
            Locale::ZhCn,
            "appearance.animations.decorative",
        ),
        (
            "layout transition",
            Locale::EnUs,
            "appearance.animations.layout_transition",
        ),
        (
            "布局与列表过渡",
            Locale::ZhCn,
            "appearance.animations.layout_transition",
        ),
        (
            "排序动画",
            Locale::ZhCn,
            "appearance.animations.layout_transition",
        ),
    ];

    for (query, locale, expected_id) in cases {
        let hits = SettingsSearchIndex::search(&registry, query, locale, 8);
        assert!(
            hits.iter().any(|h| {
                h.module_id == SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance)
                    && h.item_id == expected_id
            }),
            "query '{query}' ({locale:?}) must hit '{expected_id}' in Appearance, got: {hits:?}"
        );
    }

    // 验证命中四分类子行后自动导航至 Appearance 并自动展开 appearance.animations 折叠块。
    let hits = SettingsSearchIndex::search(&registry, "平滑滚动", Locale::ZhCn, 8);
    let scrolling_hit = hits
        .into_iter()
        .find(|h| h.item_id == "appearance.animations.scrolling")
        .expect("scrolling hit must exist");

    let mut view_state = SettingsViewState {
        active_module: SettingsModuleId::Builtin(BuiltinSettingsModule::Display),
        ..Default::default()
    };
    view_state.navigate_to_hit(&scrolling_hit);
    assert_eq!(
        view_state.active_module,
        SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance)
    );
    assert_eq!(
        view_state.highlighted_item_id.as_deref(),
        Some("appearance.animations.scrolling")
    );

    let mut rt = AppRuntime::new(
        AnimationsTestApp {
            locale: Locale::ZhCn,
            motion: MotionSettings::default(),
            sys_reduced: false,
            view_state,
        },
        Vec2::new(1280.0, 1080.0),
    );
    let _ = rt.frame(1.0 / 60.0);
    for _ in 0..30 {
        let _ = rt.tick(0.05);
        let _ = rt.frame(0.05);
    }
    assert!(
        rt.widget_rect(super::settings_motion_category_speed_key(
            MotionCategory::Scrolling
        ))
        .is_some(),
        "navigating to hit inside appearance.animations must auto-expand the expander"
    );
    assert!(
        rt.widget_rect(super::settings_motion_category_speed_key(
            MotionCategory::LayoutTransition
        ))
        .is_some(),
        "expanded appearance.animations must also expose LayoutTransition speed select"
    );
}

#[test]
fn outline_focus_legacy_json_deserializes_to_defaults_and_round_trips() {
    use unbound_input::FocusVisualPolicy;

    // 旧版无 `outline_focus` 字段的 JSON 必须无损反序列化为默认值（2.0px / 0.0px / Auto）。
    let legacy_json = r#"{
        "appearance": {
            "theme": "dark",
            "surface_style": "translucent"
        }
    }"#;
    let legacy_val: serde_json::Value =
        serde_json::from_str(legacy_json).expect("legacy JSON without outline_focus");
    let legacy = SettingsStore::from_json_value_with_migrations(
        legacy_val,
        &MigrationPipeline::new(unbound_settings_core::CURRENT_SCHEMA_VERSION),
    )
    .expect("legacy JSON without outline_focus")
    .store;
    let legacy_of = store_outline_focus_settings(&legacy);
    assert_eq!(legacy_of, super::OutlineFocusSettings::default());
    assert_eq!(legacy_of.primary_width, 1.0);
    assert_eq!(legacy_of.outset_gap, 0.0);
    assert_eq!(legacy_of.focus_visual_policy, FocusVisualPolicy::Auto);

    // 往返序列化必须完整保留自定义外框宽度、外扩间距与焦点显示策略。
    let mut custom = SettingsStore::default();
    let mut view_state = SettingsViewState::default();
    apply_event(
        &mut custom,
        &mut view_state,
        &SettingsEvent::OutlinePrimaryWidthChanged(3.0),
    );
    apply_event(
        &mut custom,
        &mut view_state,
        &SettingsEvent::OutlineOutsetGapChanged(1.5),
    );
    apply_event(
        &mut custom,
        &mut view_state,
        &SettingsEvent::FocusVisualPolicyChanged(FocusVisualPolicy::Always),
    );
    let encoded = custom
        .to_json_string_pretty()
        .expect("serialize custom outline_focus");
    let decoded_val: serde_json::Value =
        serde_json::from_str(&encoded).expect("parse round-trip json");
    let decoded = SettingsStore::from_json_value_with_migrations(
        decoded_val,
        &MigrationPipeline::new(unbound_settings_core::CURRENT_SCHEMA_VERSION),
    )
    .expect("deserialize round-trip")
    .store;
    assert_eq!(
        store_outline_focus_settings(&decoded),
        store_outline_focus_settings(&custom)
    );
}

#[test]
fn outline_focus_appearance_reset_restores_defaults() {
    use unbound_input::FocusVisualPolicy;

    let mut state = SettingsStore::default();
    {
        let mut _vs = SettingsViewState::default();
        apply_event(
            &mut state,
            &mut _vs,
            &SettingsEvent::OutlinePrimaryWidthChanged(3.5),
        );
        apply_event(
            &mut state,
            &mut _vs,
            &SettingsEvent::OutlineOutsetGapChanged(2.0),
        );
        apply_event(
            &mut state,
            &mut _vs,
            &SettingsEvent::FocusVisualPolicyChanged(FocusVisualPolicy::Always),
        );
    }
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::UiScaleChanged(1.5),
    );

    reset_builtin_module(
        &mut state,
        &mut SettingsViewState::default(),
        BuiltinSettingsModule::Appearance,
    );
    assert_eq!(
        store_outline_focus_settings(&state),
        super::OutlineFocusSettings::default()
    );
    assert_eq!(state.builtin().display.ui_scale, 1.5);
}

#[test]
fn apply_settings_to_context_syncs_and_clamps_outline_focus_settings() {
    use unbound_input::FocusVisualPolicy;

    let mut state = SettingsStore::default();
    let mut ctx = unbound_app::AppContext::new(unbound_math::Vec2::new(1280.0, 800.0));

    // 默认值同步：1.0px 主框、0.75px 轻焦点、0.0px 间距、0.5x 焦点环缩放、Auto 策略。
    super::event::apply_settings_to_context(&state, &mut ctx, true, None);
    let metrics = ctx.outline_metrics();
    assert_eq!(metrics.selection_outline_width, 1.0);
    assert_eq!(metrics.light_focus_outline_width, 0.75);
    assert_eq!(metrics.outset_gap, 0.0);
    assert_eq!(metrics.focus_ring_scale, 0.5);
    assert_eq!(metrics.focus_ring_outer_width, 1.0);
    assert_eq!(metrics.focus_ring_inner_width, 0.5);
    assert_eq!(ctx.focus_visual_policy(), FocusVisualPolicy::Auto);

    // 正常范围自定义值 + Always 策略。
    {
        let mut _vs = SettingsViewState::default();
        apply_event(
            &mut state,
            &mut _vs,
            &SettingsEvent::OutlinePrimaryWidthChanged(3.0),
        );
        apply_event(
            &mut state,
            &mut _vs,
            &SettingsEvent::OutlineOutsetGapChanged(2.0),
        );
        apply_event(
            &mut state,
            &mut _vs,
            &SettingsEvent::FocusVisualPolicyChanged(FocusVisualPolicy::Always),
        );
    }
    super::event::apply_settings_to_context(&state, &mut ctx, true, None);
    let metrics = ctx.outline_metrics();
    assert_eq!(metrics.selection_outline_width, 3.0);
    assert_eq!(metrics.light_focus_outline_width, 2.25);
    assert_eq!(metrics.outset_gap, 2.0);
    assert_eq!(metrics.focus_ring_scale, 1.5);
    assert_eq!(metrics.focus_ring_outer_width, 3.0);
    assert_eq!(metrics.focus_ring_inner_width, 1.5);
    assert_eq!(ctx.focus_visual_policy(), FocusVisualPolicy::Always);

    // 超界负值/过大值同步时必须被钳制至 1.0..=4.0px 与 0.0..=4.0px。
    {
        let mut _vs = SettingsViewState::default();
        apply_event(
            &mut state,
            &mut _vs,
            &SettingsEvent::OutlinePrimaryWidthChanged(10.0),
        );
        apply_event(
            &mut state,
            &mut _vs,
            &SettingsEvent::OutlineOutsetGapChanged(-3.0),
        );
        apply_event(
            &mut state,
            &mut _vs,
            &SettingsEvent::FocusVisualPolicyChanged(FocusVisualPolicy::Never),
        );
    }
    super::event::apply_settings_to_context(&state, &mut ctx, true, None);
    let clamped = ctx.outline_metrics();
    assert_eq!(clamped.selection_outline_width, 4.0);
    assert_eq!(clamped.light_focus_outline_width, 3.0);
    assert_eq!(clamped.outset_gap, 0.0);
    assert_eq!(clamped.focus_ring_scale, 2.0);
    assert_eq!(clamped.focus_ring_outer_width, 4.0);
    assert_eq!(clamped.focus_ring_inner_width, 2.0);
    assert_eq!(ctx.focus_visual_policy(), FocusVisualPolicy::Auto);
}

#[test]
fn outline_focus_events_reduce_clamp_and_reset_module() {
    use unbound_input::FocusVisualPolicy;

    let mut state = SettingsStore::default();

    // 正常范围内主宽度、外扩贴合间距与焦点策略归约。
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::OutlinePrimaryWidthChanged(3.25),
    );
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::OutlineOutsetGapChanged(1.5),
    );
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::FocusVisualPolicyChanged(FocusVisualPolicy::Always),
    );
    assert_eq!(store_outline_focus_settings(&state).primary_width, 3.25);
    assert_eq!(store_outline_focus_settings(&state).outset_gap, 1.5);
    assert_eq!(
        store_outline_focus_settings(&state).focus_visual_policy,
        FocusVisualPolicy::Always
    );

    // 超界与非有限值必须钳制/回退，Never 规范化为 Auto。
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::OutlinePrimaryWidthChanged(9.0),
    );
    assert_eq!(store_outline_focus_settings(&state).primary_width, 4.0);
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::OutlinePrimaryWidthChanged(0.25),
    );
    assert_eq!(store_outline_focus_settings(&state).primary_width, 1.0);
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::OutlinePrimaryWidthChanged(f32::NAN),
    );
    assert_eq!(store_outline_focus_settings(&state).primary_width, 1.0);

    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::OutlineOutsetGapChanged(-2.0),
    );
    assert_eq!(store_outline_focus_settings(&state).outset_gap, 0.0);
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::OutlineOutsetGapChanged(8.0),
    );
    assert_eq!(store_outline_focus_settings(&state).outset_gap, 4.0);
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::OutlineOutsetGapChanged(f32::INFINITY),
    );
    assert_eq!(store_outline_focus_settings(&state).outset_gap, 0.0);

    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::FocusVisualPolicyChanged(FocusVisualPolicy::Never),
    );
    assert_eq!(
        store_outline_focus_settings(&state).focus_visual_policy,
        FocusVisualPolicy::Auto
    );

    // Appearance 模块重置事件必须恢复外框与焦点默认值。
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::OutlinePrimaryWidthChanged(3.5),
    );
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::OutlineOutsetGapChanged(2.0),
    );
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::FocusVisualPolicyChanged(FocusVisualPolicy::Always),
    );
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::ResetRequested(Some(BuiltinSettingsModule::Appearance)),
    );
    assert_eq!(
        store_outline_focus_settings(&state),
        super::OutlineFocusSettings::default()
    );
}

#[test]
fn outline_focus_bilingual_search_hits_and_action_decoder_work() {
    use super::view::{
        OUTLINE_OUTSET_GAP_PRESETS, OUTLINE_PRIMARY_WIDTH_PRESETS,
        SETTINGS_SELECT_FOCUS_POLICY_KEY, SETTINGS_SELECT_OUTLINE_GAP_KEY,
        SETTINGS_SELECT_OUTLINE_WIDTH_KEY, SETTINGS_SLIDER_OUTLINE_GAP_KEY,
        SETTINGS_SLIDER_OUTLINE_WIDTH_KEY, SettingsActionDecoder,
    };
    use unbound_app::settings::select_option_key;
    use unbound_input::FocusVisualPolicy;

    let registry = SettingsRegistry::with_default_modules();
    let queries = [
        ("外框", Locale::ZhCn, "appearance.outline_primary_width"),
        ("选框", Locale::ZhCn, "appearance.outline_primary_width"),
        ("贴合间距", Locale::ZhCn, "appearance.outline_outset_gap"),
        (
            "焦点显示策略",
            Locale::ZhCn,
            "appearance.focus_visual_policy",
        ),
        ("焦点环", Locale::ZhCn, "appearance.focus_visual_policy"),
        ("outline", Locale::EnUs, "appearance.outline_primary_width"),
        ("outset gap", Locale::EnUs, "appearance.outline_outset_gap"),
        ("focus ring", Locale::EnUs, "appearance.focus_visual_policy"),
        (
            "focus policy",
            Locale::EnUs,
            "appearance.focus_visual_policy",
        ),
    ];
    for (query, locale, expected_id) in queries {
        let hits = SettingsSearchIndex::search(&registry, query, locale, 10);
        assert!(
            hits.iter().any(|h| {
                h.module_id == SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance)
                    && h.item_id == expected_id
            }),
            "query '{query}' ({locale:?}) must hit '{expected_id}' in Appearance, got: {hits:?}"
        );
    }

    // 滑块必须注册为可连续拖拽预览控件。
    assert!(SettingsActionDecoder::is_draggable_control_key(
        SETTINGS_SLIDER_OUTLINE_WIDTH_KEY
    ));
    assert!(SettingsActionDecoder::is_draggable_control_key(
        SETTINGS_SLIDER_OUTLINE_GAP_KEY
    ));

    let state = SettingsStore::default();
    let mut view_state = SettingsViewState::default();

    // 下拉选择末项「自定义」置粘性标志为 true 且不改值；拖滑条经过预设值不关闭粘性标志；切回预设值关闭标志。
    assert!(!view_state.outline_primary_width_custom_active);
    let custom_width_idx = OUTLINE_PRIMARY_WIDTH_PRESETS.len();
    assert_eq!(
        SettingsActionDecoder::decode_with_locale(
            select_option_key(SETTINGS_SELECT_OUTLINE_WIDTH_KEY, custom_width_idx),
            &state,
            &mut view_state,
            &registry,
            Locale::ZhCn,
        ),
        None
    );
    assert!(view_state.outline_primary_width_custom_active);

    assert!(!view_state.outline_outset_gap_custom_active);
    let custom_gap_idx = OUTLINE_OUTSET_GAP_PRESETS.len();
    assert_eq!(
        SettingsActionDecoder::decode_with_locale(
            select_option_key(SETTINGS_SELECT_OUTLINE_GAP_KEY, custom_gap_idx),
            &state,
            &mut view_state,
            &registry,
            Locale::ZhCn,
        ),
        None
    );
    assert!(view_state.outline_outset_gap_custom_active);

    // 滑块同步与解码（拖拽经过预设值 3.0 / 2.0 不关闭自定义标志）。
    let ctx = unbound_app::AppContext::new(unbound_math::Vec2::new(1280.0, 800.0));
    ctx.set_slider_value(SETTINGS_SLIDER_OUTLINE_WIDTH_KEY, 3.0);
    ctx.set_slider_value(SETTINGS_SLIDER_OUTLINE_GAP_KEY, 2.0);
    SettingsActionDecoder::sync_text_inputs(
        &ctx,
        &mut view_state,
        &registry,
        &SettingsViewConfig::default(),
    );
    assert_eq!(
        SettingsActionDecoder::decode_with_locale(
            SETTINGS_SLIDER_OUTLINE_WIDTH_KEY,
            &state,
            &mut view_state,
            &registry,
            Locale::EnUs,
        ),
        Some(SettingsEvent::OutlinePrimaryWidthChanged(3.0))
    );
    assert!(view_state.outline_primary_width_custom_active);
    assert_eq!(
        SettingsActionDecoder::decode_with_locale(
            SETTINGS_SLIDER_OUTLINE_GAP_KEY,
            &state,
            &mut view_state,
            &registry,
            Locale::EnUs,
        ),
        Some(SettingsEvent::OutlineOutsetGapChanged(2.0))
    );
    assert!(view_state.outline_outset_gap_custom_active);

    // 下拉切回预设值：关闭自定义标志并写入预设值。
    assert_eq!(
        SettingsActionDecoder::decode_with_locale(
            select_option_key(SETTINGS_SELECT_OUTLINE_WIDTH_KEY, 2),
            &state,
            &mut view_state,
            &registry,
            Locale::EnUs,
        ),
        Some(SettingsEvent::OutlinePrimaryWidthChanged(2.0))
    );
    assert!(!view_state.outline_primary_width_custom_active);
    assert_eq!(
        SettingsActionDecoder::decode_with_locale(
            select_option_key(SETTINGS_SELECT_OUTLINE_GAP_KEY, 1),
            &state,
            &mut view_state,
            &registry,
            Locale::EnUs,
        ),
        Some(SettingsEvent::OutlineOutsetGapChanged(1.0))
    );
    assert!(!view_state.outline_outset_gap_custom_active);

    // 焦点显示策略下拉选项解码。
    assert_eq!(
        SettingsActionDecoder::decode_with_locale(
            select_option_key(SETTINGS_SELECT_FOCUS_POLICY_KEY, 0),
            &state,
            &mut view_state,
            &registry,
            Locale::EnUs,
        ),
        Some(SettingsEvent::FocusVisualPolicyChanged(
            FocusVisualPolicy::Auto
        ))
    );
    assert_eq!(
        SettingsActionDecoder::decode_with_locale(
            select_option_key(SETTINGS_SELECT_FOCUS_POLICY_KEY, 1),
            &state,
            &mut view_state,
            &registry,
            Locale::EnUs,
        ),
        Some(SettingsEvent::FocusVisualPolicyChanged(
            FocusVisualPolicy::Always
        ))
    );
}

#[test]
fn outline_focus_cards_render_independently_and_show_sticky_custom_sliders() {
    use super::view::{
        SETTINGS_SELECT_FOCUS_POLICY_KEY, SETTINGS_SELECT_OUTLINE_GAP_KEY,
        SETTINGS_SELECT_OUTLINE_WIDTH_KEY, SETTINGS_SLIDER_OUTLINE_GAP_KEY,
        SETTINGS_SLIDER_OUTLINE_WIDTH_KEY,
    };
    use unbound_app::AppRuntime;
    use unbound_math::Vec2;
    use unbound_theme::MotionSettings;

    let registry = SettingsRegistry::with_default_modules();
    let hits = SettingsSearchIndex::search(&registry, "贴合间距", Locale::ZhCn, 8);
    let gap_hit = hits
        .into_iter()
        .find(|h| h.item_id == "appearance.outline_outset_gap")
        .expect("outset_gap search hit must exist");

    // 1. 默认预设态：三个独立下拉框挂载，两个自定义滑条隐藏。
    let mut default_vs = SettingsViewState {
        active_module: SettingsModuleId::Builtin(BuiltinSettingsModule::Display),
        ..Default::default()
    };
    default_vs.navigate_to_hit(&gap_hit);

    let mut rt_default = AppRuntime::new(
        AnimationsTestApp {
            locale: Locale::ZhCn,
            motion: MotionSettings::default(),
            sys_reduced: false,
            view_state: default_vs,
        },
        Vec2::new(1280.0, 1200.0),
    );
    let _ = rt_default.frame(1.0 / 60.0);
    for _ in 0..30 {
        let _ = rt_default.tick(0.05);
        let _ = rt_default.frame(0.05);
    }

    assert!(
        rt_default
            .widget_rect(SETTINGS_SELECT_OUTLINE_WIDTH_KEY)
            .is_some(),
        "outline primary width dropdown must mount"
    );
    assert!(
        rt_default
            .widget_rect(SETTINGS_SELECT_OUTLINE_GAP_KEY)
            .is_some(),
        "outline outset gap dropdown must mount"
    );
    assert!(
        rt_default
            .widget_rect(SETTINGS_SELECT_FOCUS_POLICY_KEY)
            .is_some(),
        "focus visual policy dropdown must mount"
    );
    assert!(
        rt_default
            .widget_rect(SETTINGS_SLIDER_OUTLINE_WIDTH_KEY)
            .is_none(),
        "width custom slider must stay hidden on preset value"
    );
    assert!(
        rt_default
            .widget_rect(SETTINGS_SLIDER_OUTLINE_GAP_KEY)
            .is_none(),
        "gap custom slider must stay hidden on preset value"
    );

    // 2. 粘性自定义态：展开「外框与焦点」后，即使当前值仍等于默认预设（1.0px / 0.0px），两滑条仍须展开。
    let mut custom_vs = SettingsViewState {
        active_module: SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance),
        outline_primary_width_custom_active: true,
        outline_outset_gap_custom_active: true,
        ..Default::default()
    };
    custom_vs.expanded_sections.insert(
        super::view::BuiltinExpander::OutlineFocus
            .section_id()
            .to_owned(),
    );
    let mut rt_custom = AppRuntime::new(
        AnimationsTestApp {
            locale: Locale::ZhCn,
            motion: MotionSettings::default(),
            sys_reduced: false,
            view_state: custom_vs,
        },
        Vec2::new(1280.0, 1200.0),
    );
    let _ = rt_custom.frame(1.0 / 60.0);
    for _ in 0..30 {
        let _ = rt_custom.tick(0.05);
        let _ = rt_custom.frame(0.05);
    }

    assert!(
        rt_custom
            .widget_rect(SETTINGS_SLIDER_OUTLINE_WIDTH_KEY)
            .is_some(),
        "primary width slider must mount when sticky custom flag is active"
    );
    assert!(
        rt_custom
            .widget_rect(SETTINGS_SLIDER_OUTLINE_GAP_KEY)
            .is_some(),
        "outset gap slider must mount when sticky custom flag is active"
    );

    // 3. 外观模块重置：必须清零粘性自定义标志并收起自定义滑条子卡。
    let mut reset_store = SettingsStore::default();
    let mut reset_vs = SettingsViewState {
        active_module: SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance),
        outline_primary_width_custom_active: true,
        outline_outset_gap_custom_active: true,
        ..Default::default()
    };
    apply_event(
        &mut reset_store,
        &mut reset_vs,
        &SettingsEvent::ResetRequested(Some(BuiltinSettingsModule::Appearance)),
    );
    assert!(
        !reset_vs.outline_primary_width_custom_active,
        "Appearance reset must clear outline_primary_width_custom_active"
    );
    assert!(
        !reset_vs.outline_outset_gap_custom_active,
        "Appearance reset must clear outline_outset_gap_custom_active"
    );
    let mut rt_reset = AppRuntime::new(
        AnimationsTestApp {
            locale: Locale::ZhCn,
            motion: MotionSettings::default(),
            sys_reduced: false,
            view_state: reset_vs,
        },
        Vec2::new(1280.0, 1200.0),
    );
    let _ = rt_reset.frame(1.0 / 60.0);
    for _ in 0..30 {
        let _ = rt_reset.tick(0.05);
        let _ = rt_reset.frame(0.05);
    }
    assert!(
        rt_reset
            .widget_rect(SETTINGS_SLIDER_OUTLINE_WIDTH_KEY)
            .is_none(),
        "primary width custom slider must collapse after Appearance reset"
    );
    assert!(
        rt_reset
            .widget_rect(SETTINGS_SLIDER_OUTLINE_GAP_KEY)
            .is_none(),
        "outset gap custom slider must collapse after Appearance reset"
    );
}

#[test]
fn builtin_expander_all_roundtrip_and_decode_toggle() {
    use super::view::{
        BuiltinExpander, SettingsActionDecoder, declarative_expander_key, is_builtin_expander_key,
        settings_mirror_rule_expander_key, settings_mirror_rule_expander_key_for_id,
    };

    let store = SettingsStore::default();
    let registry = SettingsRegistry::with_default_modules();

    for &exp in BuiltinExpander::ALL {
        let key = exp.action_key();
        assert!(
            is_builtin_expander_key(key),
            "is_builtin_expander_key must recognize {exp:?}"
        );
        assert_eq!(
            BuiltinExpander::from_action_key(key),
            Some(exp),
            "from_action_key must roundtrip {exp:?}"
        );

        let mut view_state = SettingsViewState::default();
        match exp {
            BuiltinExpander::ReleaseNotes => {
                let before = view_state.updates_runtime.release_notes_expanded;
                let ev = SettingsActionDecoder::decode_with_locale(
                    key,
                    &store,
                    &mut view_state,
                    &registry,
                    Locale::EnUs,
                )
                .expect("release notes expander must emit toggle event");
                assert_eq!(ev, SettingsEvent::UpdateReleaseNotesToggled(!before));
            }
            BuiltinExpander::ManualDownload => {
                let before = view_state
                    .updates_runtime
                    .effective_manual_download_expanded();
                let ev = SettingsActionDecoder::decode_with_locale(
                    key,
                    &store,
                    &mut view_state,
                    &registry,
                    Locale::EnUs,
                )
                .expect("manual download expander must emit toggle event");
                assert_eq!(ev, SettingsEvent::UpdateManualDownloadToggled(!before));
            }
            BuiltinExpander::LocalPackage => {
                let before = view_state.updates_runtime.local_package_expanded;
                let ev = SettingsActionDecoder::decode_with_locale(
                    key,
                    &store,
                    &mut view_state,
                    &registry,
                    Locale::EnUs,
                )
                .expect("local package expander must emit toggle event");
                assert_eq!(ev, SettingsEvent::UpdateLocalPackageToggled(!before));
            }
            _ => {
                let before = view_state.is_section_expanded(exp.section_id());
                let ev = SettingsActionDecoder::decode_with_locale(
                    key,
                    &store,
                    &mut view_state,
                    &registry,
                    Locale::EnUs,
                );
                assert!(ev.is_none(), "{exp:?} should toggle view_state directly");
                assert_eq!(
                    view_state.is_section_expanded(exp.section_id()),
                    !before,
                    "decode_with_locale must flip section state for {exp:?}"
                );
            }
        }
    }

    assert!(is_builtin_expander_key(settings_mirror_rule_expander_key(
        0
    )));
    assert!(is_builtin_expander_key(
        settings_mirror_rule_expander_key_for_id("ghproxy")
    ));
    assert!(is_builtin_expander_key(declarative_expander_key(
        "custom.section"
    )));
    assert!(!is_builtin_expander_key(0));
}

#[test]
fn builtin_select_all_roundtrip_and_bounds_check() {
    use std::collections::BTreeSet;
    use unbound_app::settings::select_option_key;

    use super::view::keys::BuiltinSelect;
    use super::view::{
        SETTINGS_SELECT_DOWNLOAD_THREADS_KEY, SETTINGS_SELECT_LOCALE_KEY,
        SETTINGS_SELECT_MIRROR_PRESET_KEY, SettingsActionDecoder,
    };

    let store = SettingsStore::default();
    let registry = SettingsRegistry::with_default_modules();
    let mut seen_keys = BTreeSet::new();

    for &select in BuiltinSelect::ALL {
        let key = select.action_key();
        assert!(
            seen_keys.insert(key),
            "duplicate action_key detected for {select:?}"
        );
        assert_eq!(
            BuiltinSelect::from_action_key(key),
            Some(select),
            "from_action_key must roundtrip {select:?}"
        );
        assert_eq!(
            BuiltinSelect::from_action_key(key | 1),
            None,
            "from_action_key must reject non-zero low payload bits for {select:?}"
        );

        let count = select.option_count();
        assert!(count > 0, "option_count must be positive for {select:?}");

        for idx in 0..count {
            let opt_key = select_option_key(key, idx);
            assert_eq!(
                select.decode_option_index(opt_key),
                Some(idx),
                "decode_option_index must roundtrip {select:?}[{idx}]"
            );
            assert_eq!(
                BuiltinSelect::decode_option_key(opt_key),
                Some((select, idx)),
                "decode_option_key must roundtrip {select:?}[{idx}]"
            );

            let mut test_store = SettingsStore::default();
            if matches!(select, BuiltinSelect::BgSource) {
                let mut bg = store_background_settings(&test_store);
                bg.mode = BackgroundMode::Picture;
                store_set_background_settings(&mut test_store, &bg);
            }
            let mut view_state = SettingsViewState::default();
            let decoded = SettingsActionDecoder::decode_with_locale(
                opt_key,
                &test_store,
                &mut view_state,
                &registry,
                Locale::EnUs,
            );
            match (select, idx) {
                (BuiltinSelect::OutlineWidth, i) if i + 1 == count => {
                    assert!(decoded.is_none());
                    assert!(view_state.outline_primary_width_custom_active);
                }
                (BuiltinSelect::OutlineGap, i) if i + 1 == count => {
                    assert!(decoded.is_none());
                    assert!(view_state.outline_outset_gap_custom_active);
                }
                _ => {
                    assert!(
                        decoded.is_some(),
                        "decode_with_locale must emit event for {select:?}[{idx}]"
                    );
                }
            }
        }

        let oob_key = select_option_key(key, count);
        assert_eq!(
            select.decode_option_index(oob_key),
            None,
            "decode_option_index must reject out-of-bounds index for {select:?}"
        );
        assert_eq!(
            BuiltinSelect::decode_option_key(oob_key),
            None,
            "decode_option_key must reject out-of-bounds index for {select:?}"
        );
        let mut view_state = SettingsViewState::default();
        assert!(
            SettingsActionDecoder::decode_with_locale(
                oob_key,
                &store,
                &mut view_state,
                &registry,
                Locale::EnUs,
            )
            .is_none(),
            "decode_with_locale must reject out-of-bounds option for {select:?}"
        );
    }

    assert_eq!(BuiltinSelect::from_action_key(0), None);
    assert_eq!(
        BuiltinSelect::from_action_key(SETTINGS_SELECT_LOCALE_KEY),
        None
    );
    assert_eq!(
        BuiltinSelect::from_action_key(SETTINGS_SELECT_MIRROR_PRESET_KEY),
        None
    );
    assert_eq!(
        BuiltinSelect::from_action_key(SETTINGS_SELECT_DOWNLOAD_THREADS_KEY),
        None
    );
}

#[test]
fn settings_hero_preview_scroll_and_sticky_spacing_contracts() {
    use super::NoopSettingsHooks;
    use super::i18n::LocalizedText;
    use super::module::SettingsModuleDescriptor;
    use super::view::{SettingsViewConfig, render_settings_view};
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, mix_key,
    };
    use unbound_icons::FluentIcon;
    use unbound_math::Vec2;

    const ROOT_KEY: u64 = 0x1833_4e20;

    struct HeroLayoutApp {
        registry: SettingsRegistry,
        active_module: SettingsModuleId,
    }

    impl Application for HeroLayoutApp {
        type State = (SettingsStore, SettingsViewState, SettingsRegistry);

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            let mut vs = SettingsViewState::new();
            vs.active_module = self.active_module.clone();
            (SettingsStore::default(), vs, self.registry.clone())
        }

        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut unbound_app::ViewBuilder<'_>) {
            let cfg = SettingsViewConfig::new(Locale::EnUs)
                .with_page_footer_actions(super::SettingsPageFooterActionsConfig::hidden());
            let mut vs = state.1.clone();
            let mut hooks = NoopSettingsHooks;
            render_settings_view(ui, ROOT_KEY, &cfg, &state.0, &mut vs, &state.2, &mut hooks);
        }
    }

    let preview_card_key = mix_key(mix_key(ROOT_KEY, 0xc017_a003), 0x1);
    let host_key = mix_key(ROOT_KEY, 0xc017_72a5);
    let app_mod_key = mix_key(ROOT_KEY, 0xa99e_a200);
    let app_first_card_key = mix_key(app_mod_key, 0x100);
    let bg_mod_key = mix_key(ROOT_KEY, 0xbac4_0000);
    let bg_first_card_key = mix_key(bg_mod_key, 0x20);

    // 1. 默认滚动预览模式：Appearance 单页不再渲染冗余的孤立顶部预览卡（首张卡片直接位于 ScrollView 宿主顶部）。
    let mut rt_app = AppRuntime::new(
        HeroLayoutApp {
            registry: SettingsRegistry::with_default_modules(),
            active_module: SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance),
        },
        Vec2::new(1280.0, 900.0),
    );
    let _ = rt_app.frame(0.0);
    let host_rect = rt_app.widget_rect(host_key).expect("host rect");
    assert!(
        rt_app.widget_rect(preview_card_key).is_none(),
        "Appearance must omit redundant standalone hero preview card"
    );
    let first_card_rect = rt_app
        .widget_rect(app_first_card_key)
        .expect("first appearance card must render");
    assert!(
        first_card_rect.origin.y >= host_rect.origin.y - 0.5,
        "first appearance card must sit inside ScrollView host: card={first_card_rect:?}, host={host_rect:?}"
    );

    // 2. 默认非吸顶模式：Background 单页统一渲染一次预览卡，经平铺分节标题距首张设置卡 ~46px，无重复内联预览卡。
    let mut rt_bg = AppRuntime::new(
        HeroLayoutApp {
            registry: SettingsRegistry::with_default_modules(),
            active_module: SettingsModuleId::Builtin(BuiltinSettingsModule::Background),
        },
        Vec2::new(1280.0, 900.0),
    );
    let _ = rt_bg.frame(0.0);
    let bg_preview_rect = rt_bg
        .widget_rect(preview_card_key)
        .expect("scrolling preview card must render on Background");
    let bg_first_card_rect = rt_bg
        .widget_rect(bg_first_card_key)
        .expect("first background card must render");
    assert!(
        rt_bg.widget_rect(mix_key(bg_mod_key, 0x0)).is_none(),
        "Background module must not render duplicate inline preview card"
    );
    let bg_gap = bg_first_card_rect.origin.y - (bg_preview_rect.origin.y + bg_preview_rect.size.y);
    assert!(
        (bg_gap - 46.0).abs() < 2.0,
        "scrolling preview to first Background card (via section title) gap must be ~46px, got {bg_gap}"
    );

    // 3. 复合模块 [Appearance, Background, Display] 在非吸顶模式下仅渲染一次预览卡，
    //    且第 2/3 个内置子模块补齐 Win11 标准分节标题（32px + 标题高 + 8px = ~59px 跨节节奏）。
    let mut composite_reg = SettingsRegistry::empty();
    let composite_id = SettingsModuleId::Custom("general_appearance".to_owned());
    composite_reg.register_module(SettingsModuleDescriptor::composite(
        composite_id.clone(),
        vec![
            BuiltinSettingsModule::Appearance,
            BuiltinSettingsModule::Background,
            BuiltinSettingsModule::Display,
        ],
        LocalizedText::new("General & Appearance"),
        LocalizedText::new("Combined appearance, background and display settings"),
        FluentIcon::Palette,
    ));
    let mut rt_comp = AppRuntime::new(
        HeroLayoutApp {
            registry: composite_reg,
            active_module: composite_id,
        },
        Vec2::new(1280.0, 900.0),
    );
    let _ = rt_comp.frame(0.0);
    let comp_preview = rt_comp
        .widget_rect(preview_card_key)
        .expect("composite page must render unified preview card");
    let comp_first_card = rt_comp
        .widget_rect(app_first_card_key)
        .expect("composite page must render first Appearance card");
    assert!(
        rt_comp.widget_rect(mix_key(bg_mod_key, 0x0)).is_none(),
        "composite page must suppress duplicate Background preview card"
    );
    let comp_preview_gap = comp_first_card.origin.y - (comp_preview.origin.y + comp_preview.size.y);
    assert!(
        (comp_preview_gap - 46.0).abs() < 2.0,
        "composite preview to first card (via section title) gap must be ~46px, got {comp_preview_gap}"
    );

    // 验证次级内置模块（Background / Display）在复合页 L1 收拢为标准钻入卡，而不是全量纵向堆叠。
    let bg_drill_key =
        crate::view::keys::encode_action_key(crate::view::keys::KIND_COMPOSITE_BUILTIN_DRILL_IN, 1);
    let display_drill_key =
        crate::view::keys::encode_action_key(crate::view::keys::KIND_COMPOSITE_BUILTIN_DRILL_IN, 2);
    assert!(
        rt_comp.widget_rect(bg_drill_key).is_some(),
        "Background drill-in card must render in multi-builtin composite module"
    );
    assert!(
        rt_comp.widget_rect(display_drill_key).is_some(),
        "Display drill-in card must render in multi-builtin composite module"
    );
    assert!(
        rt_comp.widget_rect(bg_first_card_key).is_none(),
        "Background inline cards must be deferred to builtin:background subpage"
    );
}

#[test]
fn appearance_and_network_cards_stack_with_win11_3px_gap() {
    use super::NoopSettingsHooks;
    use super::view::{SettingsViewConfig, render_settings_view};
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, mix_key,
    };
    use unbound_math::Vec2;

    const ROOT_KEY: u64 = 0x1833_39a9;

    struct StackSpacingApp {
        module: BuiltinSettingsModule,
    }

    impl Application for StackSpacingApp {
        type State = (SettingsStore, SettingsViewState, SettingsRegistry);

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            let mut vs = SettingsViewState::new();
            vs.active_module = SettingsModuleId::Builtin(self.module);
            (
                SettingsStore::default(),
                vs,
                SettingsRegistry::with_default_modules(),
            )
        }

        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut unbound_app::ViewBuilder<'_>) {
            let cfg = SettingsViewConfig::new(Locale::EnUs);
            let mut vs = state.1.clone();
            let mut hooks = NoopSettingsHooks;
            render_settings_view(ui, ROOT_KEY, &cfg, &state.0, &mut vs, &state.2, &mut hooks);
        }
    }

    // 1. 外观模块按语义拆分为两节：「主题与材质」3 张卡 + 「界面与交互细节」4 张卡，相邻外框间距均严格为 3px。
    let mut rt_app = AppRuntime::new(
        StackSpacingApp {
            module: BuiltinSettingsModule::Appearance,
        },
        Vec2::new(1280.0, 1400.0),
    );
    let _ = rt_app.frame(0.0);
    let app_mod_key = mix_key(ROOT_KEY, 0xa99e_a200);
    for (sec_suffix, expected_cards, label) in [
        (0x057a_c400_u64, 3usize, "Theme & material"),
        (0x057a_c410_u64, 4usize, "Interface & interaction details"),
    ] {
        let sec_key = mix_key(app_mod_key, sec_suffix);
        let sec_id = rt_app
            .world()
            .find_key(sec_key)
            .unwrap_or_else(|| panic!("Appearance section '{label}' must exist"));
        let sec_children: Vec<_> = rt_app.world().children(sec_id).collect();
        assert_eq!(
            sec_children.len(),
            2,
            "Appearance section '{label}' must contain [title, card_stack]"
        );
        let cards: Vec<_> = rt_app.world().children(sec_children[1]).collect();
        assert_eq!(
            cards.len(),
            expected_cards,
            "Appearance section '{label}' must contain {expected_cards} cards"
        );
        for pair in cards.windows(2) {
            let prev = rt_app.world().get(pair[0]).unwrap().world_rect;
            let next = rt_app.world().get(pair[1]).unwrap().world_rect;
            let gap = next.origin.y - (prev.origin.y + prev.size.y);
            assert!(
                (gap - 3.0).abs() < 0.5,
                "adjacent Appearance cards in '{label}' must have 3px outer frame gap, got {gap}"
            );
        }
    }

    // 2. 网络模块主节 6 张独立核心卡片（代理 3 张 + 下载加速 2 张 + 镜像源 1 张）位于 settings_card_stack 内且相邻外框间距严格为 3px；高级设置已独立分组。
    let mut rt_net = AppRuntime::new(
        StackSpacingApp {
            module: BuiltinSettingsModule::Network,
        },
        Vec2::new(1280.0, 1400.0),
    );
    let _ = rt_net.frame(0.0);
    let net_stack_key = mix_key(mix_key(ROOT_KEY, 0x0e70_0100), 0x057a_c401);
    let net_stack_id = rt_net
        .world()
        .find_key(net_stack_key)
        .expect("Network settings_card_stack must exist");
    let net_children: Vec<_> = rt_net.world().children(net_stack_id).collect();
    assert_eq!(
        net_children.len(),
        6,
        "Network primary settings_card_stack must contain 6 independent core cards"
    );
    for pair in net_children.windows(2) {
        let prev = rt_net.world().get(pair[0]).unwrap().world_rect;
        let next = rt_net.world().get(pair[1]).unwrap().world_rect;
        let gap = next.origin.y - (prev.origin.y + prev.size.y);
        assert!(
            (gap - 3.0).abs() < 0.5,
            "adjacent Network cards must have 3px outer frame gap, got {gap}"
        );
    }
}

#[test]
fn settings_and_full_page_search_preserve_bottom_inset_at_max_scroll() {
    use super::NoopSettingsHooks;
    use super::view::{SettingsSearchResultMode, SettingsViewConfig, render_settings_view};
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, mix_key,
    };
    use unbound_math::Vec2;

    const ROOT_KEY: u64 = 0x1833_b077;

    struct BottomInsetApp {
        search_query: String,
    }

    impl Application for BottomInsetApp {
        type State = (SettingsStore, SettingsViewState, SettingsRegistry);

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            let mut vs = SettingsViewState::new();
            vs.active_module = SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance);
            vs.search_query = self.search_query.clone();
            (
                SettingsStore::default(),
                vs,
                SettingsRegistry::with_default_modules(),
            )
        }

        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut unbound_app::ViewBuilder<'_>) {
            let cfg = SettingsViewConfig::new(Locale::EnUs)
                .with_search_result_mode(SettingsSearchResultMode::DropdownAndFullPage)
                .with_page_footer_actions(super::SettingsPageFooterActionsConfig::hidden());
            let mut vs = state.1.clone();
            let mut hooks = NoopSettingsHooks;
            render_settings_view(ui, ROOT_KEY, &cfg, &state.0, &mut vs, &state.2, &mut hooks);
        }
    }

    // 1. 普通设置页（Appearance）：滚至 max_offset 时末卡底边距视口底边保留完整 32px 留白。
    let mut rt_settings = AppRuntime::new(
        BottomInsetApp {
            search_query: String::new(),
        },
        Vec2::new(1280.0, 480.0),
    );
    let _ = rt_settings.frame(0.0);
    let scroll_key = SettingsViewConfig::new(Locale::EnUs)
        .resolve_content_scroll_target(rt_settings.state().1.current_route_id())
        .0;
    let scroll_id = rt_settings
        .world()
        .find_key(scroll_key)
        .expect("settings content scroll_node must exist");
    let content_key = scroll_key
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(17);
    let content_id = rt_settings
        .world()
        .find_key(content_key)
        .expect("settings content_node must exist");
    let scroll_rect = rt_settings.world().get(scroll_id).unwrap().world_rect;
    let content_rect = rt_settings.world().get(content_id).unwrap().world_rect;
    let body_col_rect = rt_settings
        .widget_rect(mix_key(ROOT_KEY, 0xc017_c010))
        .expect("settings readable column must exist");
    let max_offset = (content_rect.size.y - scroll_rect.size.y).max(0.0);
    assert!(
        max_offset > 0.0,
        "Appearance page at 480px viewport must be scrollable"
    );
    let visual_bottom = body_col_rect.origin.y + body_col_rect.size.y - max_offset;
    let bottom_inset = (scroll_rect.origin.y + scroll_rect.size.y) - visual_bottom;
    assert!(
        (bottom_inset - 32.0).abs() < 1.0,
        "settings page at max_offset must preserve 32px bottom inset with zero clipping, got {bottom_inset}"
    );

    // 2. 全页搜索结果页：滚至 max_offset 时末卡底边同样保留完整 32px 留白且零反裁切。
    let mut rt_search = AppRuntime::new(
        BottomInsetApp {
            search_query: "a".to_owned(),
        },
        Vec2::new(1280.0, 360.0),
    );
    let _ = rt_search.frame(0.0);
    let search_scroll_key = SettingsViewConfig::new(Locale::EnUs)
        .with_search_result_mode(SettingsSearchResultMode::DropdownAndFullPage)
        .resolve_search_results_scroll_target("a")
        .0;
    let search_scroll_id = rt_search
        .world()
        .find_key(search_scroll_key)
        .expect("search results scroll_node must exist");
    let search_content_key = search_scroll_key
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(17);
    let search_content_id = rt_search
        .world()
        .find_key(search_content_key)
        .expect("search results content_node must exist");
    let s_scroll_rect = rt_search.world().get(search_scroll_id).unwrap().world_rect;
    let s_content_rect = rt_search.world().get(search_content_id).unwrap().world_rect;
    let s_col_rect = rt_search
        .widget_rect(mix_key(ROOT_KEY, 0x5ea2_c002))
        .expect("search results readable column must exist");
    let s_max_offset = (s_content_rect.size.y - s_scroll_rect.size.y).max(0.0);
    assert!(
        s_max_offset > 0.0,
        "full-page search results at 360px viewport must be scrollable"
    );
    let s_visual_bottom = s_col_rect.origin.y + s_col_rect.size.y - s_max_offset;
    let s_bottom_inset = (s_scroll_rect.origin.y + s_scroll_rect.size.y) - s_visual_bottom;
    assert!(
        (s_bottom_inset - 32.0).abs() < 1.0,
        "full-page search results at max_offset must preserve 32px bottom inset, got {s_bottom_inset}"
    );
}

#[test]
fn language_settings_legacy_json_without_date_time_defaults_and_resets_cleanly() {
    // 历史配置仅含 `locale_tag`、缺失 `date_time` 字段时无损回退默认跟随系统。
    let legacy_lang = SettingsStore::from_json_value_with_migrations(
        serde_json::json!({"language": {"locale": "zh-CN"}}),
        &MigrationPipeline::new(unbound_settings_core::CURRENT_SCHEMA_VERSION),
    )
    .expect("legacy Language JSON")
    .store;
    assert_eq!(legacy_lang.builtin().language.locale, "zh-CN");
    assert_eq!(
        store_date_time_format_settings(&legacy_lang),
        super::DateTimeFormatSettings::default()
    );

    let legacy_state = SettingsStore::from_json_value_with_migrations(
        serde_json::json!({"language": {"locale": "ja-JP"}}),
        &MigrationPipeline::new(unbound_settings_core::CURRENT_SCHEMA_VERSION),
    )
    .expect("legacy SettingsStore JSON")
    .store;
    assert_eq!(legacy_state.builtin().language.locale, "ja-JP");
    assert_eq!(
        store_date_time_format_settings(&legacy_state),
        super::DateTimeFormatSettings::default()
    );

    // 通过 SettingsEvent::DateTimeFormatChanged 归约并验证 Language 模块一键重置。
    let mut state = legacy_state;
    let custom = super::DateTimeFormatSettings {
        region_policy: super::DateTimeRegionPolicy::FollowAppLanguage,
        date_format: super::DateFormatPreference::DmyDot,
        clock_format: super::TimeClockPreference::Hour12,
        seconds_display: super::TimeSecondsPreference::Show,
    };
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::DateTimeFormatChanged(custom),
    );
    assert_eq!(store_date_time_format_settings(&state), custom);

    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::ResetRequested(Some(BuiltinSettingsModule::Language)),
    );
    assert_eq!(
        state.builtin().language.locale,
        unbound_app::i18n::AUTO_LOCALE_TAG
    );
    assert_eq!(
        store_date_time_format_settings(&state),
        super::DateTimeFormatSettings::default()
    );
}

#[test]
fn apply_settings_to_context_syncs_date_time_format_and_global_state() {
    use unbound_app::{
        AppContext, global_date_time_format, global_date_time_format_fingerprint,
        set_global_date_time_format,
    };
    use unbound_math::Vec2;

    struct RestoreGlobalFormat(unbound_theme::ResolvedDateTimeFormat);
    impl Drop for RestoreGlobalFormat {
        fn drop(&mut self) {
            set_global_date_time_format(self.0.clone());
        }
    }
    let _restore = RestoreGlobalFormat(global_date_time_format());

    let mut ctx = AppContext::new(Vec2::new(800.0, 600.0));
    let mut state = SettingsStore::default();
    let custom = super::DateTimeFormatSettings {
        region_policy: super::DateTimeRegionPolicy::FollowAppLanguage,
        date_format: super::DateFormatPreference::Iso8601,
        clock_format: super::TimeClockPreference::Hour24,
        seconds_display: super::TimeSecondsPreference::Show,
    };
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::DateTimeFormatChanged(custom),
    );
    super::apply_settings_to_context(&state, &mut ctx, true, None);

    assert_eq!(ctx.date_time_format_settings(), custom);
    assert_eq!(
        global_date_time_format_fingerprint(),
        ctx.date_time_format_fingerprint()
    );
}

#[test]
fn date_time_select_actions_decode_all_four_dimensions() {
    use unbound_app::settings::select_option_key;

    let registry = SettingsRegistry::with_default_modules();
    let mut view_state = SettingsViewState::default();
    let mut state = SettingsStore::default();

    let ev_region = super::SettingsActionDecoder::decode(
        select_option_key(
            super::SETTINGS_SELECT_DATE_TIME_REGION_KEY,
            super::DateTimeRegionPolicy::FollowAppLanguage.index(),
        ),
        &state,
        &mut view_state,
        &registry,
    );
    assert_eq!(
        ev_region,
        Some(SettingsEvent::DateTimeFormatChanged(
            super::DateTimeFormatSettings {
                region_policy: super::DateTimeRegionPolicy::FollowAppLanguage,
                ..super::DateTimeFormatSettings::default()
            }
        ))
    );
    if let Some(ev) = ev_region {
        apply_event(&mut state, &mut SettingsViewState::default(), &ev);
    }

    let ev_date = super::SettingsActionDecoder::decode(
        select_option_key(
            super::SETTINGS_SELECT_DATE_FORMAT_KEY,
            super::DateFormatPreference::DmyDash.index(),
        ),
        &state,
        &mut view_state,
        &registry,
    );
    assert_eq!(
        ev_date,
        Some(SettingsEvent::DateTimeFormatChanged(
            super::DateTimeFormatSettings {
                region_policy: super::DateTimeRegionPolicy::FollowAppLanguage,
                date_format: super::DateFormatPreference::DmyDash,
                ..super::DateTimeFormatSettings::default()
            }
        ))
    );
    if let Some(ev) = ev_date {
        apply_event(&mut state, &mut SettingsViewState::default(), &ev);
    }

    let ev_clock = super::SettingsActionDecoder::decode(
        select_option_key(
            super::SETTINGS_SELECT_CLOCK_FORMAT_KEY,
            super::TimeClockPreference::Hour12.index(),
        ),
        &state,
        &mut view_state,
        &registry,
    );
    assert_eq!(
        ev_clock,
        Some(SettingsEvent::DateTimeFormatChanged(
            super::DateTimeFormatSettings {
                region_policy: super::DateTimeRegionPolicy::FollowAppLanguage,
                date_format: super::DateFormatPreference::DmyDash,
                clock_format: super::TimeClockPreference::Hour12,
                seconds_display: super::TimeSecondsPreference::System,
            }
        ))
    );
    if let Some(ev) = ev_clock {
        apply_event(&mut state, &mut SettingsViewState::default(), &ev);
    }

    let ev_seconds = super::SettingsActionDecoder::decode(
        select_option_key(
            super::SETTINGS_SELECT_SECONDS_DISPLAY_KEY,
            super::TimeSecondsPreference::Show.index(),
        ),
        &state,
        &mut view_state,
        &registry,
    );
    assert_eq!(
        ev_seconds,
        Some(SettingsEvent::DateTimeFormatChanged(
            super::DateTimeFormatSettings {
                region_policy: super::DateTimeRegionPolicy::FollowAppLanguage,
                date_format: super::DateFormatPreference::DmyDash,
                clock_format: super::TimeClockPreference::Hour12,
                seconds_display: super::TimeSecondsPreference::Show,
            }
        ))
    );
}

#[test]
fn date_time_settings_search_hits_multilingual_and_pinyin_queries() {
    let registry = SettingsRegistry::with_default_modules();

    let cases = [
        (
            "date format",
            Locale::EnUs,
            "language.date_time.date_format",
        ),
        ("日期格式", Locale::ZhCn, "language.date_time.date_format"),
        ("riqigeshi", Locale::ZhCn, "language.date_time.date_format"),
        ("日付の形式", Locale::JaJp, "language.date_time.date_format"),
        ("날짜 형식", Locale::KoKr, "language.date_time.date_format"),
        ("24-hour", Locale::EnUs, "language.date_time.clock_format"),
        ("时间制式", Locale::ZhCn, "language.date_time.clock_format"),
        (
            "shijianzhishi",
            Locale::ZhCn,
            "language.date_time.clock_format",
        ),
        (
            "seconds",
            Locale::EnUs,
            "language.date_time.seconds_display",
        ),
        (
            "秒数显示",
            Locale::ZhCn,
            "language.date_time.seconds_display",
        ),
        (
            "miaoshuxianshi",
            Locale::ZhCn,
            "language.date_time.seconds_display",
        ),
        (
            "regional format",
            Locale::EnUs,
            "language.date_time.region_policy",
        ),
        (
            "区域格式策略",
            Locale::ZhCn,
            "language.date_time.region_policy",
        ),
        (
            "quyugeshicelue",
            Locale::ZhCn,
            "language.date_time.region_policy",
        ),
    ];

    for (query, locale, expected_id) in cases {
        let hits = SettingsSearchIndex::search(&registry, query, locale, 10);
        assert!(
            hits.iter().any(|h| h.item_id == expected_id),
            "query `{query}` ({locale:?}) must match `{expected_id}`, got: {hits:?}"
        );
    }
}

#[test]
fn date_time_strings_non_empty_across_all_five_locales() {
    for locale in Locale::ALL {
        let s = SettingsStrings::for_locale(locale);
        let fields = [
            s.date_time_section_title,
            s.date_time_preview_title,
            s.date_time_preview_date_label,
            s.date_time_preview_time_label,
            s.date_time_preview_full_label,
            s.date_time_preview_source_system,
            s.date_time_preview_source_app,
            s.date_time_region_policy_label,
            s.date_time_region_policy_description,
            s.date_time_region_follow_system,
            s.date_time_region_follow_app,
            s.date_time_date_format_label,
            s.date_time_date_format_description,
            s.date_format_system,
            s.date_format_iso8601,
            s.date_format_ymd_slash,
            s.date_format_ymd_dot,
            s.date_format_mdy_slash,
            s.date_format_dmy_slash,
            s.date_format_dmy_dot,
            s.date_format_dmy_dash,
            s.date_format_localized_short,
            s.date_format_localized_medium,
            s.date_format_localized_long,
            s.date_time_clock_format_label,
            s.date_time_clock_format_description,
            s.clock_format_system,
            s.clock_format_24h,
            s.clock_format_12h,
            s.date_time_seconds_display_label,
            s.date_time_seconds_display_description,
            s.seconds_display_system,
            s.seconds_display_show,
            s.seconds_display_hide,
        ];
        for text in fields {
            assert!(
                !text.trim().is_empty(),
                "date/time SettingsStrings field must not be empty for {locale:?}"
            );
        }
    }
}

#[test]
fn language_module_date_time_dual_viewport_headless_layout_invariants_and_deterministic_preview() {
    use unbound_app::testing::check_headless_layout_invariants;
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
    };
    use unbound_math::Vec2;

    struct LanguageDateTimeApp {
        locale: Locale,
        preview_dt: super::DateTimeParts,
        date_time: super::DateTimeFormatSettings,
        view_state: SettingsViewState,
    }

    impl Application for LanguageDateTimeApp {
        type State = (SettingsStore, SettingsRegistry);

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            let mut settings = SettingsStore::default();
            store_set_date_time_format_settings(&mut settings, self.date_time);
            self.view_state.active_module =
                SettingsModuleId::Builtin(BuiltinSettingsModule::Language);
            (settings, SettingsRegistry::with_default_modules())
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
            let cfg =
                super::SettingsViewConfig::new(self.locale).with_preview_date_time(self.preview_dt);
            super::render_settings_view(
                ui,
                0x5E77_1854,
                &cfg,
                &state.0,
                &mut self.view_state,
                &state.1,
                &mut super::NoopSettingsHooks,
            );
        }
    }

    let fixed_dt = super::DateTimeParts::from_ymd_hms(2026, 12, 16, 14, 30, 5)
        .expect("fixed preview datetime must be valid");
    let custom_dt = super::DateTimeFormatSettings {
        region_policy: super::DateTimeRegionPolicy::FollowAppLanguage,
        date_format: super::DateFormatPreference::LocalizedLong,
        clock_format: super::TimeClockPreference::Hour12,
        seconds_display: super::TimeSecondsPreference::Show,
    };

    for viewport in [Vec2::new(640.0, 900.0), Vec2::new(1280.0, 900.0)] {
        let mut rt = AppRuntime::new(
            LanguageDateTimeApp {
                locale: Locale::EnUs,
                preview_dt: fixed_dt,
                date_time: custom_dt,
                view_state: SettingsViewState::default(),
            },
            viewport,
        );
        let _ = rt.frame(0.0);
        let _ = rt.frame(1.0 / 60.0);

        let report = check_headless_layout_invariants(&rt);
        report.assert_ok();
        assert!(
            report.checked_cards >= 5,
            "Language module at {}px must check display language + preview + 4 date/time cards, got {}",
            viewport.x,
            report.checked_cards
        );

        for select_key in [
            super::SETTINGS_SELECT_LOCALE_KEY,
            super::SETTINGS_SELECT_DATE_TIME_REGION_KEY,
            super::SETTINGS_SELECT_DATE_FORMAT_KEY,
            super::SETTINGS_SELECT_CLOCK_FORMAT_KEY,
            super::SETTINGS_SELECT_SECONDS_DISPLAY_KEY,
        ] {
            let rect = rt.widget_rect(select_key).unwrap_or_else(|| {
                panic!("select key {select_key:#x} missing at {}px", viewport.x)
            });
            assert!(
                rect.size.x > 0.0 && rect.size.y > 0.0,
                "select key {select_key:#x} must have positive geometry at {}px, got {rect:?}",
                viewport.x
            );
        }
    }
}

#[test]
fn uui_1848_network_mirror_rules_remove_colored_pills_and_use_6px_semantic_dots() {
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, mix_key,
    };
    use unbound_math::Vec2;
    use unbound_theme::Token;

    use super::{
        BuiltinSettingsModule, MirrorProbeStatus, MirrorRewriteMode, MirrorRuleView,
        NoopSettingsHooks, SettingsModuleId, SettingsRegistry, SettingsStore, SettingsViewConfig,
        SettingsViewState, mirror_rule_key_hash, mirror_rule_section_key, render_settings_view,
    };

    const ROOT_KEY: u64 = 0x1848_0001;
    let mod_key = mix_key(ROOT_KEY, 0x0e70_0100);

    struct MirrorBadgeCleanupApp;
    impl Application for MirrorBadgeCleanupApp {
        type State = (SettingsStore, SettingsViewState, SettingsRegistry);

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            let state = SettingsStore::default();
            let mut view_state = SettingsViewState::new();
            view_state.network_draft.mirror_rules = vec![
                MirrorRuleView {
                    id: "mirror-ok".to_owned(),
                    name: "Fast Mirror".to_owned(),
                    enabled: true,
                    source_hosts: vec!["github.com".to_owned()],
                    mode: MirrorRewriteMode::PrefixWrap,
                    target: "https://mirror-fast.example.invalid/".to_owned(),
                    priority: 10,
                    builtin: true,
                    probe_status: MirrorProbeStatus::Reachable { latency_ms: 120 },
                    ..MirrorRuleView::default()
                },
                MirrorRuleView {
                    id: "mirror-idle".to_owned(),
                    name: "Idle Mirror".to_owned(),
                    enabled: true,
                    source_hosts: vec!["github.com".to_owned()],
                    mode: MirrorRewriteMode::PrefixWrap,
                    target: "https://mirror-idle.example.invalid/".to_owned(),
                    priority: 20,
                    builtin: false,
                    probe_status: MirrorProbeStatus::Idle,
                    ..MirrorRuleView::default()
                },
            ];
            view_state.active_module = SettingsModuleId::Builtin(BuiltinSettingsModule::Network);
            view_state
                .expanded_sections
                .insert("network.mirrors".to_owned());
            view_state
                .expanded_sections
                .insert(mirror_rule_section_key("mirror-ok", 0));
            (state, view_state, SettingsRegistry::with_default_modules())
        }

        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut unbound_app::ViewBuilder<'_>) {
            let cfg = SettingsViewConfig::new(Locale::EnUs);
            let mut vs = state.1.clone();
            let mut hooks = NoopSettingsHooks;
            render_settings_view(ui, ROOT_KEY, &cfg, &state.0, &mut vs, &state.2, &mut hooks);
        }
    }

    let mut rt = AppRuntime::new(MirrorBadgeCleanupApp, Vec2::new(1280.0, 960.0));
    let _ = rt.frame(0.0);

    // 1. 可达镜像头卡：右侧不再是 22px 延迟大药丸，而是 6x6px 语义状态圆点（Token::SUCCESS）。
    let ok_row_key = mix_key(
        mod_key,
        0x400 + (mirror_rule_key_hash("mirror-ok") & 0xFFFF_FFFF),
    );
    let ok_dot_rect = rt
        .widget_rect(mix_key(ok_row_key, 0x2))
        .expect("Reachable mirror must render 6px semantic status dot");
    assert!(
        (ok_dot_rect.size.x - 6.0).abs() < 0.5 && (ok_dot_rect.size.y - 6.0).abs() < 0.5,
        "mirror status indicator must be 6x6px dot instead of pill, got {:?}",
        ok_dot_rect.size
    );
    assert!(
        rt.scene().primitives.iter().any(|p| {
            p.fill_token_or_uv == u32::from(Token::SUCCESS.raw())
                && (p.size[0] - 6.0).abs() < 0.5
                && (p.size[1] - 6.0).abs() < 0.5
        }),
        "low-latency reachable mirror dot must use Token::SUCCESS"
    );

    // 2. Idle 镜像头卡：无状态圆点。
    let idle_row_key = mix_key(
        mod_key,
        0x400 + (mirror_rule_key_hash("mirror-idle") & 0xFFFF_FFFF),
    );
    assert!(
        rt.widget_rect(mix_key(idle_row_key, 0x2)).is_none(),
        "Idle mirror must not render a status dot"
    );

    // 3. 展开体子行 1「内置/自定义」渲染纯次级文本（不再有实心 ACCENT 胶囊）；子行 6 实时改写预览静默无胶囊（0x16 键不存在）。
    assert!(
        rt.widget_rect(mix_key(ok_row_key, 0x1B)).is_some(),
        "expanded sub-row 1 must render builtin/custom secondary text"
    );
    assert!(
        rt.widget_rect(mix_key(ok_row_key, 0x16)).is_none(),
        "expanded sub-row 6 preview must stay silent without a status badge"
    );
}

#[test]
fn uui_1848_updates_and_prompts_remove_redundant_badges() {
    use unbound_app::prompt_decisions::PromptSuppressionScope;
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, mix_key,
    };
    use unbound_math::Vec2;

    use super::{
        BuiltinSettingsModule, NoopSettingsHooks, SettingsModuleId, SettingsRegistry,
        SettingsStore, SettingsViewConfig, SettingsViewState, UpdateDeltaSummary, UpdatePhaseState,
        render_settings_view,
    };

    const ROOT_KEY: u64 = 0x1848_0002;
    let updates_mod_key = mix_key(ROOT_KEY, 0x09da_7e00);
    let prompts_mod_key = mix_key(ROOT_KEY, 0x0010_8200);

    struct PhaseApp {
        state: SettingsStore,
        view_state: SettingsViewState,
        module: BuiltinSettingsModule,
    }
    impl Application for PhaseApp {
        type State = (SettingsStore, SettingsViewState, SettingsRegistry);

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            let mut vs = self.view_state.clone();
            vs.active_module = SettingsModuleId::Builtin(self.module);
            (
                clone_store_for_test(&self.state),
                vs,
                SettingsRegistry::with_default_modules(),
            )
        }

        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut unbound_app::ViewBuilder<'_>) {
            let cfg = SettingsViewConfig::new(Locale::EnUs);
            let mut vs = state.1.clone();
            let mut hooks = NoopSettingsHooks;
            render_settings_view(ui, ROOT_KEY, &cfg, &state.0, &mut vs, &state.2, &mut hooks);
        }
    }

    // 1. 更新进度卡（Downloading）：移除标题行右侧双胶囊（0x3 镜像名 + 0x4 -XX%）。
    let dl_state = SettingsStore::default();
    let mut dl_view_state = SettingsViewState::new();
    dl_view_state.updates_runtime.active_delta = Some(UpdateDeltaSummary {
        download_bytes: 10 * 1024 * 1024,
        full_package_bytes: 40 * 1024 * 1024,
        skipped_components: 5,
        is_incremental: true,
    });
    dl_view_state.updates_runtime.phase = UpdatePhaseState::Downloading {
        target_version: "2.1.0".to_owned(),
        downloaded_bytes: 5 * 1024 * 1024,
        total_bytes: Some(10 * 1024 * 1024),
        bytes_per_sec: 1024 * 1024,
        progress_percent: Some(50),
        stage_detail: "Downloading delta patch".to_owned(),
        active_mirror_name: Some("Mirror CN".to_owned()),
        active_source_count: None,
    };
    let mut rt_dl = AppRuntime::new(
        PhaseApp {
            state: dl_state,
            view_state: dl_view_state,
            module: BuiltinSettingsModule::Updates,
        },
        Vec2::new(1280.0, 900.0),
    );
    let _ = rt_dl.frame(0.0);
    let progress_card_key = mix_key(updates_mod_key, 0x18);
    assert!(
        rt_dl.widget_rect(mix_key(progress_card_key, 0x3)).is_none(),
        "update progress card must not render mirror pill badge"
    );
    assert!(
        rt_dl.widget_rect(mix_key(progress_card_key, 0x4)).is_none(),
        "update progress card must not render delta savings pill badge"
    );

    // 2. 更新可用卡（Available）：移除右侧重复的 -XX% 绿胶囊（0x22）。
    let avail_state = SettingsStore::default();
    let mut avail_view_state = SettingsViewState::new();
    avail_view_state.updates_runtime.phase = UpdatePhaseState::Available {
        target_version: "2.1.0".to_owned(),
        published_date: Some("2026-12-16".to_owned()),
        delta: UpdateDeltaSummary {
            download_bytes: 10 * 1024 * 1024,
            full_package_bytes: 40 * 1024 * 1024,
            skipped_components: 5,
            is_incremental: true,
        },
        release_notes: Vec::new(),
        raw_release_notes: None,
    };
    let mut rt_avail = AppRuntime::new(
        PhaseApp {
            state: avail_state,
            view_state: avail_view_state,
            module: BuiltinSettingsModule::Updates,
        },
        Vec2::new(1280.0, 900.0),
    );
    let _ = rt_avail.frame(0.0);
    assert!(
        rt_avail
            .widget_rect(mix_key(updates_mod_key, 0x22))
            .is_none(),
        "update available card must not render duplicate -XX% green pill badge"
    );

    // 3. 提示与行为设置页未注册旧键行：移除右侧重复 Neutral 胶囊（mix_key(row_key, 0x2)）。
    let mut prompts_state = SettingsStore::default();
    let mut prompts_vs = SettingsViewState::new();
    apply_event(
        &mut prompts_state,
        &mut prompts_vs,
        &SettingsEvent::PromptDecisionChanged {
            prompt_id: "legacy.orphan.key".to_owned(),
            action_id: "allow".to_owned(),
            scope: PromptSuppressionScope::Persistent,
        },
    );
    let mut rt_prompts = AppRuntime::new(
        PhaseApp {
            state: prompts_state,
            view_state: prompts_vs,
            module: BuiltinSettingsModule::PromptsAndBehavior,
        },
        Vec2::new(1280.0, 900.0),
    );
    let _ = rt_prompts.frame(0.0);
    let orphan_row_key = mix_key(prompts_mod_key, 0x100);
    assert!(
        rt_prompts.widget_rect(orphan_row_key).is_some(),
        "orphan prompt decision row must render"
    );
    assert!(
        rt_prompts
            .widget_rect(mix_key(orphan_row_key, 0x2))
            .is_none(),
        "orphan prompt decision row must not render duplicate Neutral badge"
    );
}

#[test]
fn prompts_and_behavior_loading_delay_control_emits_event_resets_and_ignores_motion_disable() {
    use unbound_app::{AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome};
    use unbound_math::Vec2;
    use unbound_theme::{LoadingFeedbackPolicy, LoadingFeedbackSettings, ReducedMotionMode};

    use super::{
        NoopSettingsHooks, SETTINGS_SLIDER_LOADING_DELAY_KEY, SettingsActionDecoder,
        SettingsViewConfig, apply_settings_to_context, render_settings_view,
    };

    const ROOT_KEY: u64 = 0x5E77_8870;

    struct LoadingDelayTestApp {
        state: SettingsStore,
        view_state: SettingsViewState,
        registry: SettingsRegistry,
    }

    impl Application for LoadingDelayTestApp {
        type State = (SettingsStore, SettingsViewState, SettingsRegistry);

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            (
                clone_store_for_test(&self.state),
                self.view_state.clone(),
                self.registry.clone(),
            )
        }

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut unbound_app::ViewBuilder<'_>) {
            let cfg = SettingsViewConfig::new(Locale::ZhCn);
            let mut vs = state.1.clone();
            let mut hooks = NoopSettingsHooks;
            render_settings_view(ui, ROOT_KEY, &cfg, &state.0, &mut vs, &state.2, &mut hooks);
        }
    }

    let registry = SettingsRegistry::with_default_modules();
    let mut state = SettingsStore::default();
    // 关闭动画总开关并强制开启减弱动态，验证加载占位延迟控件绝不被禁用或锁死。
    {
        let mut m = store_motion_settings(&state);
        m.enabled = false;
        m.reduced_motion = ReducedMotionMode::AlwaysOn;
        apply_event(
            &mut state,
            &mut SettingsViewState::default(),
            &SettingsEvent::MotionChanged(m),
        );
    }

    let mut view_state = SettingsViewState::new();
    view_state.navigate_to(BuiltinSettingsModule::PromptsAndBehavior, None);

    let mut rt = AppRuntime::new(
        LoadingDelayTestApp {
            state: clone_store_for_test(&state),
            view_state: view_state.clone(),
            registry: registry.clone(),
        },
        Vec2::new(1280.0, 900.0),
    );
    let _ = rt.frame(0.0);
    assert!(
        rt.widget_rect(SETTINGS_SLIDER_LOADING_DELAY_KEY).is_some(),
        "PromptsAndBehavior must render SETTINGS_SLIDER_LOADING_DELAY_KEY even when motion is disabled"
    );
    assert!(
        SettingsActionDecoder::is_draggable_control_key(SETTINGS_SLIDER_LOADING_DELAY_KEY),
        "loading delay slider key must be registered as draggable control"
    );

    // 模拟滑块调节至 450ms，验证发射 SettingsEvent::LoadingFeedbackChanged 并保留 min_visible_ms。
    view_state.loading_delay_ms_input = 450;
    let decoded = SettingsActionDecoder::decode(
        SETTINGS_SLIDER_LOADING_DELAY_KEY,
        &state,
        &mut view_state,
        &registry,
    );
    assert_eq!(
        decoded,
        Some(SettingsEvent::LoadingFeedbackChanged(
            LoadingFeedbackSettings {
                delay_ms: 450,
                min_visible_ms: 200,
            }
        ))
    );

    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &decoded.expect("decoded event"),
    );
    assert_eq!(store_loading_feedback(&state).delay_ms, 450);
    assert_eq!(store_loading_feedback(&state).min_visible_ms, 200);

    // 验证 apply_settings_to_context 同时同步 motion 与 loading_feedback。
    let mut ctx = AppContext::new(Vec2::new(1280.0, 800.0));
    apply_settings_to_context(&state, &mut ctx, true, None);
    assert!(!ctx.motion_policy().enabled);
    assert!(ctx.motion_policy().reduced_motion);
    assert_eq!(
        ctx.loading_feedback_policy(),
        LoadingFeedbackPolicy::new(450, 200)
    );

    // 重置 PromptsAndBehavior 模块时同步复位加载延迟配置至默认 250ms / 200ms。
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::ResetRequested(Some(BuiltinSettingsModule::PromptsAndBehavior)),
    );
    assert_eq!(
        store_loading_feedback(&state),
        LoadingFeedbackSettings::default()
    );
    apply_settings_to_context(&state, &mut ctx, true, None);
    assert_eq!(
        ctx.loading_feedback_policy(),
        LoadingFeedbackPolicy::default()
    );
}

#[test]
fn settings_search_icon_motion_keywords_hit_decorative_category() {
    let reg = SettingsRegistry::with_default_modules();
    for query in ["图标动效", "悬停微动效", "icon motion"] {
        let hits = SettingsSearchIndex::search(&reg, query, Locale::ZhCn, 10);
        assert!(
            hits.iter()
                .any(|h| h.item_id == "appearance.animations.decorative"),
            "query `{query}` should match `appearance.animations.decorative`, got: {:?}",
            hits.iter().map(|h| &h.item_id).collect::<Vec<_>>()
        );
    }
    let en_hits = SettingsSearchIndex::search(&reg, "icon motion", Locale::EnUs, 10);
    assert!(
        en_hits
            .iter()
            .any(|h| h.item_id == "appearance.animations.decorative"),
        "English query `icon motion` should match `appearance.animations.decorative`"
    );
    for locale in [
        Locale::EnUs,
        Locale::ZhCn,
        Locale::ZhTw,
        Locale::JaJp,
        Locale::KoKr,
    ] {
        let strings = SettingsStrings::for_locale(locale);
        assert!(!strings.motion_cat_decorative_subtitle.is_empty());
    }
}

#[test]
fn prompts_and_behavior_single_click_cooldown_defaults_roundtrips_and_syncs_context() {
    let default_state = SettingsStore::default();
    assert_eq!(
        default_state
            .builtin()
            .prompts_and_behavior
            .single_click_cooldown_ms,
        0
    );

    // 历史配置缺失 single_click_cooldown_ms 字段时必须默认回退为 0。
    let legacy = SettingsStore::from_json_value_with_migrations(
        serde_json::json!({"prompts_and_behavior":{}}),
        &MigrationPipeline::new(unbound_settings_core::CURRENT_SCHEMA_VERSION),
    )
    .unwrap()
    .store;
    assert_eq!(
        legacy
            .builtin()
            .prompts_and_behavior
            .single_click_cooldown_ms,
        0
    );

    let mut state = SettingsStore::default();
    let _ = state.update_builtin(BuiltinModuleId::PromptsAndBehavior, |b| {
        b.prompts_and_behavior.single_click_cooldown_ms = 65
    });
    let json = state.to_json_string_pretty().unwrap();
    let restored_val: serde_json::Value = serde_json::from_str(&json).unwrap();
    let restored = SettingsStore::from_json_value_with_migrations(
        restored_val,
        &MigrationPipeline::new(unbound_settings_core::CURRENT_SCHEMA_VERSION),
    )
    .unwrap()
    .store;
    assert_eq!(
        restored
            .builtin()
            .prompts_and_behavior
            .single_click_cooldown_ms,
        65
    );

    let mut ctx = unbound_app::AppContext::new(unbound_math::Vec2::new(1280.0, 800.0));
    assert_eq!(ctx.single_click_cooldown_ms(), 0);
    super::apply_settings_to_context(&restored, &mut ctx, true, None);
    assert_eq!(ctx.single_click_cooldown_ms(), 65);
    assert_eq!(ctx.take_pending_single_click_cooldown_ms(), Some(65));

    // 重置 PromptsAndBehavior 模块后恢复默认 0ms 并同步至 AppContext。
    super::apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &super::SettingsEvent::ResetRequested(Some(
            super::BuiltinSettingsModule::PromptsAndBehavior,
        )),
    );
    assert_eq!(
        state
            .builtin()
            .prompts_and_behavior
            .single_click_cooldown_ms,
        0
    );
    super::apply_settings_to_context(&state, &mut ctx, true, None);
    assert_eq!(ctx.single_click_cooldown_ms(), 0);
    assert_eq!(ctx.take_pending_single_click_cooldown_ms(), Some(0));
}

#[test]
fn builtin_1980_conditional_modules_hidden_when_inactive_and_visible_when_enabled() {
    use crate::{SettingsSystemBuilder, SidebarEntry};

    let default_system = SettingsSystemBuilder::new().build();
    let reg = default_system.registry();
    let vs = default_system.view_state();

    let conditional_modules = [
        BuiltinSettingsModule::Shortcuts,
        BuiltinSettingsModule::Diagnostics,
        BuiltinSettingsModule::Mcp,
        BuiltinSettingsModule::SystemAndPermissions,
        BuiltinSettingsModule::Installation,
    ];
    let always_visible_new = [
        BuiltinSettingsModule::Workspace,
        BuiltinSettingsModule::InputAndSearch,
        BuiltinSettingsModule::Storage,
    ];

    // 默认未启用时，五大条件模块在侧栏投影中必须完全隐藏；三大纯数据新模块默认可见。
    let default_proj = reg.project_sidebar_for_state(Locale::EnUs, vs);
    let visible_ids: Vec<SettingsModuleId> = default_proj
        .entries
        .iter()
        .filter_map(|e| match e {
            SidebarEntry::Item { module_id, .. } => Some(module_id.clone()),
            _ => None,
        })
        .collect();

    for m in always_visible_new {
        assert!(
            visible_ids.contains(&SettingsModuleId::Builtin(m)),
            "Pure-data builtin module {m:?} must be visible by default"
        );
    }
    for m in conditional_modules {
        assert!(
            !visible_ids.contains(&SettingsModuleId::Builtin(m)),
            "Conditional builtin module {m:?} must be hidden by default"
        );
    }

    // 未启用时全局搜索也不得命中任何条件模块条目。
    for query in ["shortcut", "diagnostics", "mcp", "autostart"] {
        let hits = default_system.search(query, Locale::EnUs, 32);
        for m in conditional_modules {
            assert!(
                !hits
                    .iter()
                    .any(|h| h.module_id == SettingsModuleId::Builtin(m)),
                "Hidden conditional module {m:?} leaked into search hits for `{query}`"
            );
        }
    }

    // 经 SettingsSystemBuilder 启用四大新条件模块后，在侧栏与全局搜索中全部可见并可检索。
    let enabled_system = SettingsSystemBuilder::new()
        .enable_shortcuts()
        .enable_diagnostics()
        .enable_mcp()
        .enable_system_and_permissions()
        .build();
    let enabled_proj = enabled_system
        .registry()
        .project_sidebar_for_state(Locale::EnUs, enabled_system.view_state());
    let enabled_ids: Vec<SettingsModuleId> = enabled_proj
        .entries
        .iter()
        .filter_map(|e| match e {
            SidebarEntry::Item { module_id, .. } => Some(module_id.clone()),
            _ => None,
        })
        .collect();

    for m in [
        BuiltinSettingsModule::Shortcuts,
        BuiltinSettingsModule::Diagnostics,
        BuiltinSettingsModule::Mcp,
        BuiltinSettingsModule::SystemAndPermissions,
    ] {
        assert!(
            enabled_ids.contains(&SettingsModuleId::Builtin(m)),
            "Enabled conditional module {m:?} must appear in sidebar projection"
        );
    }
    assert!(
        !enabled_ids.contains(&SettingsModuleId::Builtin(
            BuiltinSettingsModule::Installation
        )),
        "Installation remains hidden unless install_artifacts is available"
    );

    assert!(
        enabled_system
            .search("shortcut", Locale::EnUs, 20)
            .iter()
            .any(|h| {
                h.module_id == SettingsModuleId::Builtin(BuiltinSettingsModule::Shortcuts)
            })
    );
    assert!(
        enabled_system
            .search("diagnostics", Locale::EnUs, 20)
            .iter()
            .any(|h| {
                h.module_id == SettingsModuleId::Builtin(BuiltinSettingsModule::Diagnostics)
            })
    );
    assert!(
        enabled_system
            .search("mcp", Locale::EnUs, 20)
            .iter()
            .any(|h| { h.module_id == SettingsModuleId::Builtin(BuiltinSettingsModule::Mcp) })
    );
    assert!(
        enabled_system
            .search("autostart", Locale::EnUs, 20)
            .iter()
            .any(|h| {
                h.module_id
                    == SettingsModuleId::Builtin(BuiltinSettingsModule::SystemAndPermissions)
            })
    );
}

#[test]
fn builtin_1980_seven_new_modules_and_standalone_shortcuts_render_cleanly() {
    use unbound_app::{
        AppContext, AppEvent, Application, DirtyFlags, EventOutcome, KeyboardA11yHarness,
        ViewBuilder,
    };

    use crate::{
        SettingsSystem, SettingsSystemBuilder, ShortcutEntrySnapshot, ShortcutsSnapshot,
        render_shortcuts_manager_content, shortcut_entry_matches_filters,
    };

    struct RenderBuiltinModulesApp {
        system: SettingsSystem,
        active: BuiltinSettingsModule,
    }

    impl Application for RenderBuiltinModulesApp {
        type State = ();

        fn init(&mut self, _: &mut AppContext) -> Self::State {}

        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
            self.system.view_state_mut().active_module = SettingsModuleId::Builtin(self.active);
            let cfg = SettingsViewConfig::new(Locale::EnUs);
            let mut hooks = NoopSettingsHooks;
            self.system.render(ui, 0x1980_0001, &cfg, &mut hooks);
        }
    }

    let sample_shortcuts = ShortcutsSnapshot {
        presets: vec!["default".to_owned(), "compact".to_owned()],
        active_preset: "default".to_owned(),
        entries: vec![ShortcutEntrySnapshot {
            command_id: "workspace.new_tab".to_owned(),
            title: "New Tab".to_owned(),
            category: "Workspace".to_owned(),
            scope: "Workspace".to_owned(),
            default_bindings: vec!["Ctrl+T".to_owned()],
            effective_bindings: vec!["Ctrl+T".to_owned()],
            overridden: false,
            conflict_with: Vec::new(),
        }],
    };

    for module in [
        BuiltinSettingsModule::Workspace,
        BuiltinSettingsModule::InputAndSearch,
        BuiltinSettingsModule::Shortcuts,
        BuiltinSettingsModule::Storage,
        BuiltinSettingsModule::Diagnostics,
        BuiltinSettingsModule::Mcp,
        BuiltinSettingsModule::SystemAndPermissions,
    ] {
        let system = SettingsSystemBuilder::new()
            .with_shortcuts_snapshot(sample_shortcuts.clone())
            .enable_diagnostics()
            .enable_mcp()
            .enable_system_and_permissions()
            .build();
        let mut harness = KeyboardA11yHarness::new(
            RenderBuiltinModulesApp {
                system,
                active: module,
            },
            1280,
            800,
        );
        let _ = harness.settle_frame();
    }

    // 验证独立弹窗/标签页快捷键复用入口函数与筛选函数。
    let store = SettingsStore::new();
    assert!(shortcut_entry_matches_filters(
        &sample_shortcuts.entries[0],
        Some("Workspace"),
        false,
        "Ctrl+T",
        &store,
    ));
    assert!(!shortcut_entry_matches_filters(
        &sample_shortcuts.entries[0],
        Some("Global"),
        false,
        "",
        &store,
    ));

    struct StandaloneShortcutsApp {
        store: SettingsStore,
        vs: SettingsViewState,
    }
    impl Application for StandaloneShortcutsApp {
        type State = ();
        fn init(&mut self, _: &mut AppContext) -> Self::State {}
        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }
        fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
            let strings = SettingsStrings::for_locale(Locale::EnUs);
            render_shortcuts_manager_content(ui, 0x1980_0002, &self.store, &self.vs, &strings);
        }
    }

    let mut vs = SettingsViewState::new();
    vs.shortcuts_runtime.apply_snapshot(sample_shortcuts);
    let mut standalone = KeyboardA11yHarness::new(
        StandaloneShortcutsApp {
            store: SettingsStore::new(),
            vs,
        },
        960,
        640,
    );
    let _ = standalone.settle_frame();
}

#[test]
fn builtin_1980_confirmation_dialogs_flow_and_render_overlays() {
    use unbound_app::{
        AppContext, AppEvent, Application, DirtyFlags, EventOutcome, KeyboardA11yHarness,
        ViewBuilder,
    };
    use unbound_settings_core::{DataRootMode, McpTransportMode};

    use crate::{
        SettingsSystemBuilder, ShortcutEntrySnapshot, ShortcutsSnapshot, StorageMigrationStrategy,
        render_overlays,
    };

    let mut system = SettingsSystemBuilder::new()
        .with_shortcuts_snapshot(ShortcutsSnapshot {
            presets: vec!["default".to_owned()],
            active_preset: "default".to_owned(),
            entries: vec![
                ShortcutEntrySnapshot {
                    command_id: "cmd.a".to_owned(),
                    title: "Command A".to_owned(),
                    category: "General".to_owned(),
                    scope: "Global".to_owned(),
                    default_bindings: vec!["Ctrl+K".to_owned()],
                    effective_bindings: vec!["Ctrl+K".to_owned()],
                    overridden: false,
                    conflict_with: Vec::new(),
                },
                ShortcutEntrySnapshot {
                    command_id: "cmd.b".to_owned(),
                    title: "Command B".to_owned(),
                    category: "General".to_owned(),
                    scope: "Global".to_owned(),
                    default_bindings: vec!["Ctrl+L".to_owned()],
                    effective_bindings: vec!["Ctrl+L".to_owned()],
                    overridden: false,
                    conflict_with: Vec::new(),
                },
            ],
        })
        .enable_mcp()
        .build();

    // 1. MCP UI control 二次确认：默认关闭 -> 请求打开弹窗 -> 确认后才生效。
    assert!(!system.store().builtin().mcp.ui_control_enabled);
    system.apply_event(&SettingsEvent::McpEnableUiControlRequested);
    assert!(system.view_state().is_mcp_ui_control_confirm_open());
    assert!(!system.store().builtin().mcp.ui_control_enabled);
    system.apply_event(&SettingsEvent::McpEnableUiControlConfirmed);
    assert!(!system.view_state().is_mcp_ui_control_confirm_open());
    assert!(system.store().builtin().mcp.ui_control_enabled);

    // 2. MCP Remote exposure 二次确认：默认关闭 -> 请求打开弹窗 -> 确认后才生效。
    assert_ne!(
        system.store().builtin().mcp.transport,
        McpTransportMode::CrossDeviceHttp
    );
    system.apply_event(&SettingsEvent::McpEnableRemoteExposureRequested);
    assert!(system.view_state().is_mcp_remote_exposure_confirm_open());
    assert_ne!(
        system.store().builtin().mcp.transport,
        McpTransportMode::CrossDeviceHttp
    );
    system.apply_event(&SettingsEvent::McpEnableRemoteExposureConfirmed);
    assert!(!system.view_state().is_mcp_remote_exposure_confirm_open());
    assert_eq!(
        system.store().builtin().mcp.transport,
        McpTransportMode::CrossDeviceHttp
    );

    // 3. Shortcuts 冲突覆盖二次确认。
    system.apply_event(&SettingsEvent::ShortcutsBindingSubmitted {
        command_id: "cmd.b".to_owned(),
        chord: "Ctrl+K".to_owned(),
    });
    assert!(system.view_state().is_shortcuts_conflict_confirm_open());
    system.apply_event(&SettingsEvent::ShortcutsConflictOverrideConfirmed);
    assert!(!system.view_state().is_shortcuts_conflict_confirm_open());

    // 4. Shortcuts 恢复默认二次确认。
    system.apply_event(&SettingsEvent::ShortcutsResetDefaultRequested);
    assert!(system.view_state().is_shortcuts_reset_confirm_open());
    system.apply_event(&SettingsEvent::ShortcutsResetDefaultConfirmed);
    assert!(!system.view_state().is_shortcuts_reset_confirm_open());

    // 5. Storage 数据根迁移冲突二次确认，并渲染 overlays 验证弹窗节点无 panic。
    system.apply_event(&SettingsEvent::StorageDataRootSwitchRequested {
        mode: DataRootMode::Portable,
        custom_path: "/data/portable".to_owned(),
        existing_entries: 3,
    });
    assert!(system.view_state().is_storage_migration_confirm_open());

    struct OverlayRenderApp {
        store: SettingsStore,
        vs: SettingsViewState,
    }
    impl Application for OverlayRenderApp {
        type State = ();
        fn init(&mut self, _: &mut AppContext) -> Self::State {}
        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }
        fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
            let cfg = SettingsViewConfig::new(Locale::EnUs);
            render_overlays(ui, &self.store, &self.vs, &cfg);
        }
    }

    let mut overlay_harness = KeyboardA11yHarness::new(
        OverlayRenderApp {
            store: clone_store_for_test(system.store()),
            vs: system.view_state().clone(),
        },
        1280,
        800,
    );
    let _ = overlay_harness.settle_frame();

    system.apply_event(&SettingsEvent::StorageMigrationConfirmed(
        StorageMigrationStrategy::MigrateCurrent,
    ));
    assert!(!system.view_state().is_storage_migration_confirm_open());
    assert_eq!(
        system.store().builtin().storage.data_root_mode,
        DataRootMode::Portable
    );
}

#[test]
fn appearance_tab_sizing_legacy_json_compat_and_sanitize() {
    use unbound_theme::{
        DEFAULT_TAB_FIXED_WIDTH, DEFAULT_TAB_MAX_WIDTH, DEFAULT_TAB_MIN_WIDTH, MAX_TAB_FIXED_WIDTH,
        MIN_TAB_FIXED_WIDTH, TabSizingSettings, TabWidthModePreference,
    };

    // 历史 JSON 缺失 tab_sizing 扩展字段时必须安全回退为默认值（Adaptive / 140 / 100 / 240）。
    let legacy = SettingsStore::from_json_value_with_migrations(
        serde_json::json!({
            "schema_version": unbound_settings_core::CURRENT_SCHEMA_VERSION,
            "appearance": { "theme": "dark" }
        }),
        &MigrationPipeline::new(unbound_settings_core::CURRENT_SCHEMA_VERSION),
    )
    .expect("legacy appearance json should deserialize")
    .store;
    assert_eq!(
        crate::store_theme_preference(&legacy),
        ThemePreference::Dark
    );
    let default_tabs = crate::store_tab_sizing(&legacy);
    assert_eq!(default_tabs, TabSizingSettings::default());
    assert_eq!(default_tabs.mode, TabWidthModePreference::Adaptive);
    assert!((default_tabs.fixed_width - DEFAULT_TAB_FIXED_WIDTH).abs() < 1e-6);
    assert!((default_tabs.min_width - DEFAULT_TAB_MIN_WIDTH).abs() < 1e-6);
    assert!((default_tabs.max_width - DEFAULT_TAB_MAX_WIDTH).abs() < 1e-6);

    // 验证 store_set_tab_sizing / store_tab_sizing 钳制越界值、NaN/Inf 并保证 min_width <= max_width。
    let mut store = SettingsStore::new();
    crate::store_set_tab_sizing(
        &mut store,
        TabSizingSettings {
            mode: TabWidthModePreference::Fixed,
            fixed_width: 420.0,
            min_width: 260.0,
            max_width: 120.0,
        },
    );
    let sanitized = crate::store_tab_sizing(&store);
    assert!((sanitized.fixed_width - MAX_TAB_FIXED_WIDTH).abs() < 1e-6);
    assert!(sanitized.min_width <= sanitized.max_width);

    crate::store_set_tab_sizing(
        &mut store,
        TabSizingSettings {
            mode: TabWidthModePreference::Fixed,
            fixed_width: 12.0,
            min_width: f32::NAN,
            max_width: f32::INFINITY,
        },
    );
    let sanitized = crate::store_tab_sizing(&store);
    assert!((sanitized.fixed_width - MIN_TAB_FIXED_WIDTH).abs() < 1e-6);
    assert!((sanitized.min_width - DEFAULT_TAB_MIN_WIDTH).abs() < 1e-6);
    assert!((sanitized.max_width - DEFAULT_TAB_MAX_WIDTH).abs() < 1e-6);
}

#[test]
fn appearance_tab_sizing_apply_event_and_reset_module() {
    use unbound_theme::{
        DEFAULT_TAB_FIXED_WIDTH, MAX_TAB_FIXED_WIDTH, MIN_TAB_FIXED_WIDTH, TabSizingSettings,
        TabWidthModePreference,
    };

    let mut store = SettingsStore::new();
    let mut vs = SettingsViewState::default();
    assert_eq!(
        crate::store_tab_sizing(&store).mode,
        TabWidthModePreference::Adaptive
    );

    apply_event(
        &mut store,
        &mut vs,
        &SettingsEvent::TabWidthModeChanged(TabWidthModePreference::Fixed),
    );
    assert_eq!(
        crate::store_tab_sizing(&store).mode,
        TabWidthModePreference::Fixed
    );

    apply_event(
        &mut store,
        &mut vs,
        &SettingsEvent::TabFixedWidthChanged(180.0),
    );
    assert!((crate::store_tab_sizing(&store).fixed_width - 180.0).abs() < 1e-6);

    // 越界与非有限值均应被纯归约器安全钳制或回退。
    apply_event(
        &mut store,
        &mut vs,
        &SettingsEvent::TabFixedWidthChanged(40.0),
    );
    assert!((crate::store_tab_sizing(&store).fixed_width - MIN_TAB_FIXED_WIDTH).abs() < 1e-6);

    apply_event(
        &mut store,
        &mut vs,
        &SettingsEvent::TabFixedWidthChanged(999.0),
    );
    assert!((crate::store_tab_sizing(&store).fixed_width - MAX_TAB_FIXED_WIDTH).abs() < 1e-6);

    apply_event(
        &mut store,
        &mut vs,
        &SettingsEvent::TabFixedWidthChanged(f32::NAN),
    );
    assert!((crate::store_tab_sizing(&store).fixed_width - DEFAULT_TAB_FIXED_WIDTH).abs() < 1e-6);

    apply_event(
        &mut store,
        &mut vs,
        &SettingsEvent::TabSizingChanged(TabSizingSettings {
            mode: TabWidthModePreference::Fixed,
            fixed_width: 220.0,
            min_width: 110.0,
            max_width: 260.0,
        }),
    );
    assert_eq!(
        crate::store_tab_sizing(&store).mode,
        TabWidthModePreference::Fixed
    );
    assert!((crate::store_tab_sizing(&store).fixed_width - 220.0).abs() < 1e-6);

    // 重置外观模块时同步恢复标签宽度模式与尺寸为默认值。
    apply_event(
        &mut store,
        &mut vs,
        &SettingsEvent::ResetRequested(Some(BuiltinSettingsModule::Appearance)),
    );
    assert_eq!(
        crate::store_tab_sizing(&store),
        TabSizingSettings::default()
    );
}

#[test]
fn appearance_tab_sizing_view_conditional_slider_and_decoder() {
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome,
        settings::select_option_key,
    };
    use unbound_math::Vec2;
    use unbound_theme::TabWidthModePreference;

    use super::{
        NoopSettingsHooks, SETTINGS_SELECT_TAB_WIDTH_MODE_KEY, SETTINGS_SLIDER_TAB_FIXED_WIDTH_KEY,
        SettingsActionDecoder, SettingsViewConfig, render_settings_view,
    };

    const ROOT_KEY: u64 = 0x5E77_9720;

    struct TabSizingViewTestApp {
        store: SettingsStore,
        view_state: SettingsViewState,
        registry: SettingsRegistry,
    }

    impl Application for TabSizingViewTestApp {
        type State = (SettingsStore, SettingsViewState, SettingsRegistry);

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            (
                std::mem::take(&mut self.store),
                self.view_state.clone(),
                self.registry.clone(),
            )
        }

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut unbound_app::ViewBuilder<'_>) {
            let cfg = SettingsViewConfig::new(Locale::ZhCn);
            let mut vs = state.1.clone();
            let mut hooks = NoopSettingsHooks;
            render_settings_view(ui, ROOT_KEY, &cfg, &state.0, &mut vs, &state.2, &mut hooks);
        }
    }

    let registry = SettingsRegistry::with_default_modules();
    let mut store = SettingsStore::new();
    let mut view_state = SettingsViewState::new();
    view_state.navigate_to(BuiltinSettingsModule::Appearance, None);

    // Adaptive 模式下必须渲染模式选择器，且不展示固定宽度滑块。
    let mut rt_adaptive = AppRuntime::new(
        TabSizingViewTestApp {
            store: clone_store_for_test(&store),
            view_state: view_state.clone(),
            registry: registry.clone(),
        },
        Vec2::new(1280.0, 1200.0),
    );
    let _ = rt_adaptive.frame(0.0);
    assert!(
        rt_adaptive
            .widget_rect(SETTINGS_SELECT_TAB_WIDTH_MODE_KEY)
            .is_some(),
        "Appearance must render SETTINGS_SELECT_TAB_WIDTH_MODE_KEY"
    );
    assert!(
        rt_adaptive
            .widget_rect(SETTINGS_SLIDER_TAB_FIXED_WIDTH_KEY)
            .is_none(),
        "Adaptive mode must hide SETTINGS_SLIDER_TAB_FIXED_WIDTH_KEY"
    );

    // 验证下拉解码切到 Fixed 模式后，视图条件渲染固定宽度滑块并注册为可拖拽控件。
    let decoded_fixed = SettingsActionDecoder::decode(
        select_option_key(SETTINGS_SELECT_TAB_WIDTH_MODE_KEY, 1),
        &store,
        &mut view_state,
        &registry,
    );
    assert_eq!(
        decoded_fixed,
        Some(SettingsEvent::TabWidthModeChanged(
            TabWidthModePreference::Fixed
        ))
    );
    apply_event(
        &mut store,
        &mut view_state,
        &decoded_fixed.expect("decoded mode event"),
    );

    let mut rt_fixed = AppRuntime::new(
        TabSizingViewTestApp {
            store: clone_store_for_test(&store),
            view_state: view_state.clone(),
            registry: registry.clone(),
        },
        Vec2::new(1280.0, 1200.0),
    );
    let _ = rt_fixed.frame(0.0);
    assert!(
        rt_fixed
            .widget_rect(SETTINGS_SLIDER_TAB_FIXED_WIDTH_KEY)
            .is_some(),
        "Fixed mode must render SETTINGS_SLIDER_TAB_FIXED_WIDTH_KEY"
    );
    assert!(
        SettingsActionDecoder::is_draggable_control_key(SETTINGS_SLIDER_TAB_FIXED_WIDTH_KEY),
        "tab fixed width slider must be registered as draggable control"
    );

    view_state.tab_fixed_width_input = 200.0;
    let decoded_slider = SettingsActionDecoder::decode(
        SETTINGS_SLIDER_TAB_FIXED_WIDTH_KEY,
        &store,
        &mut view_state,
        &registry,
    );
    assert_eq!(
        decoded_slider,
        Some(SettingsEvent::TabFixedWidthChanged(200.0))
    );
}

#[test]
fn appearance_tab_sizing_search_keywords_and_five_locale_i18n() {
    let reg = SettingsRegistry::with_default_modules();
    for (query, locale) in [
        ("tab width", Locale::EnUs),
        ("fixed width", Locale::EnUs),
        ("标签宽度", Locale::ZhCn),
        ("固定宽度", Locale::ZhCn),
        ("自适应", Locale::ZhCn),
    ] {
        let hits = SettingsSearchIndex::search(&reg, query, locale, 10);
        assert!(
            hits.iter().any(|h| h.item_id == "appearance.tab_sizing"),
            "query `{query}` should hit `appearance.tab_sizing`, got: {:?}",
            hits.iter().map(|h| &h.item_id).collect::<Vec<_>>()
        );
    }

    for locale in [
        Locale::EnUs,
        Locale::ZhCn,
        Locale::ZhTw,
        Locale::JaJp,
        Locale::KoKr,
    ] {
        let strings = SettingsStrings::for_locale(locale);
        for field in [
            strings.tab_width_mode_label,
            strings.tab_width_mode_description,
            strings.tab_width_mode_adaptive,
            strings.tab_width_mode_fixed,
            strings.tab_fixed_width_label,
            strings.tab_fixed_width_description,
        ] {
            assert!(
                !field.trim().is_empty(),
                "tab sizing i18n string must be non-empty for {locale:?}"
            );
        }
    }
}

#[test]
fn apply_settings_to_context_syncs_tab_sizing() {
    let mut store = SettingsStore::new();
    crate::store_set_tab_sizing(
        &mut store,
        unbound_theme::TabSizingSettings {
            mode: unbound_theme::TabWidthModePreference::Fixed,
            fixed_width: 190.0,
            min_width: 110.0,
            max_width: 260.0,
        },
    );
    let mut ctx = unbound_app::AppContext::new(unbound_math::Vec2::new(1280.0, 720.0));
    super::event::apply_settings_to_context(&store, &mut ctx, true, None);
    assert_eq!(
        ctx.tab_sizing(),
        unbound_theme::TabSizingSettings {
            mode: unbound_theme::TabWidthModePreference::Fixed,
            fixed_width: 190.0,
            min_width: 110.0,
            max_width: 260.0,
        }
    );

    // 非法越界值应通过 sanitize 安全钳制后同步至 AppContext。
    crate::store_set_tab_sizing(
        &mut store,
        unbound_theme::TabSizingSettings {
            mode: unbound_theme::TabWidthModePreference::Fixed,
            fixed_width: 999.0,
            min_width: 110.0,
            max_width: 260.0,
        },
    );
    super::event::apply_settings_to_context(&store, &mut ctx, false, None);
    assert_eq!(
        ctx.tab_sizing().fixed_width,
        unbound_theme::MAX_TAB_FIXED_WIDTH
    );
}

#[test]
fn apply_settings_to_context_syncs_drag_guard_toggle_preset_and_advanced_params() {
    let mut store = SettingsStore::new();
    let mut ctx = unbound_app::AppContext::new(unbound_math::Vec2::new(1280.0, 720.0));

    // 默认开启且使用收紧后的 Standard 档位参数。
    super::event::apply_settings_to_context(&store, &mut ctx, true, None);
    let default_cfg = ctx.drag_guard_config();
    assert!(default_cfg.enabled());
    assert_eq!(default_cfg.min_intent_ms(), 280);
    assert_eq!(default_cfg.mutating_dwell_ms(), 220);
    assert_eq!(default_cfg.mutating_chain_dwell_ms(), 140);
    assert_eq!(ctx.take_pending_drag_guard_config(), Some(default_cfg));

    // 切换至 Strict 档位并微调高级参数。
    let _ = store.update_builtin(BuiltinModuleId::InputAndSearch, |b| {
        b.input_and_search
            .drag_guard
            .apply_preset(unbound_settings_core::DragGuardPresetSetting::Strict);
        b.input_and_search.drag_guard.drag_start_dp = 12.0;
        b.input_and_search.drag_guard.origin_cancel_radius_dp = 20.0;
    });
    super::event::apply_settings_to_context(&store, &mut ctx, true, None);
    let strict_cfg = ctx.drag_guard_config();
    assert!(strict_cfg.enabled());
    assert_eq!(strict_cfg.min_intent_ms(), 360);
    assert_eq!(strict_cfg.mutating_dwell_ms(), 300);
    assert_eq!(strict_cfg.mutating_chain_dwell_ms(), 180);
    assert_eq!(strict_cfg.drag_start_dp(), 12.0);
    assert_eq!(strict_cfg.origin_cancel_radius_dp(), 20.0);

    // 关闭开关应保留原有预设与微调参数，重新开启无损恢复。
    let _ = store.update_builtin(BuiltinModuleId::InputAndSearch, |b| {
        b.input_and_search.drag_guard.enabled = false;
    });
    super::event::apply_settings_to_context(&store, &mut ctx, false, None);
    let disabled_cfg = ctx.drag_guard_config();
    assert!(!disabled_cfg.enabled());
    assert_eq!(disabled_cfg.min_intent_ms(), 360);
    assert_eq!(disabled_cfg.drag_start_dp(), 12.0);

    // 非法低值应在同步时经安全下限钳制。
    let _ = store.update_builtin(BuiltinModuleId::InputAndSearch, |b| {
        b.input_and_search.drag_guard.enabled = true;
        b.input_and_search.drag_guard.drag_start_dp = 0.0;
        b.input_and_search.drag_guard.min_intent_ms = 0;
        b.input_and_search.drag_guard.mutating_dwell_ms = 0;
    });
    super::event::apply_settings_to_context(&store, &mut ctx, true, None);
    let clamped_cfg = ctx.drag_guard_config();
    assert!(clamped_cfg.enabled());
    assert_eq!(clamped_cfg.drag_start_dp(), 5.0);
    assert_eq!(clamped_cfg.min_intent_ms(), 120);
    assert_eq!(clamped_cfg.mutating_dwell_ms(), 40);
}

#[test]
fn builtin_settings_modules_pass_headless_layout_invariants() {
    use super::state::{ReleaseNotesGroup, UpdatePhaseState};
    use super::{
        BuiltinSettingsModule, NoopSettingsHooks, SettingsModuleId, SettingsRegistry,
        SettingsViewConfig, SettingsViewState, render_settings_view,
    };
    use unbound_app::testing::check_headless_layout_invariants;
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, Locale,
    };
    use unbound_math::Vec2;
    use unbound_settings_core::SettingsStore;

    const ROOT_KEY: u64 = 0x5E77_9901;

    struct InvariantSettingsApp {
        locale: Locale,
        view_state: SettingsViewState,
        registry: SettingsRegistry,
    }

    impl Application for InvariantSettingsApp {
        type State = (SettingsStore, SettingsViewState, SettingsRegistry);

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            (
                SettingsStore::default(),
                self.view_state.clone(),
                self.registry.clone(),
            )
        }

        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut unbound_app::ViewBuilder<'_>) {
            let cfg = SettingsViewConfig::new(self.locale);
            let mut vs = state.1.clone();
            let mut hooks = NoopSettingsHooks;
            render_settings_view(ui, ROOT_KEY, &cfg, &state.0, &mut vs, &state.2, &mut hooks);
        }
    }

    let viewports = [Vec2::new(640.0, 900.0), Vec2::new(1000.0, 900.0)];
    let locales = [Locale::EnUs, Locale::ZhCn];

    // 全量 15 个内置模块（零豁免，含 Network）× 双视口（640px / 1000px）× 双语（EnUs / ZhCn）。
    for module in BuiltinSettingsModule::ALL {
        for locale in locales {
            for viewport in viewports {
                let mut view_state = SettingsViewState {
                    active_module: SettingsModuleId::Builtin(module),
                    ..Default::default()
                };
                if module == BuiltinSettingsModule::Updates {
                    view_state.updates_runtime.release_notes_expanded = true;
                    view_state.updates_runtime.phase = UpdatePhaseState::Available {
                        target_version: "2.0.0".to_owned(),
                        release_notes: vec![
                            ReleaseNotesGroup {
                                heading: "Added".to_owned(),
                                items: vec![
                                    "First feature".to_owned(),
                                    "Second feature".to_owned(),
                                ],
                            },
                            ReleaseNotesGroup {
                                heading: "Fixed".to_owned(),
                                items: vec!["Spacing fix".to_owned()],
                            },
                        ],
                        raw_release_notes: None,
                        published_date: Some("2026-12-16".to_owned()),
                        delta: super::state::UpdateDeltaSummary::default(),
                    };
                }
                let registry = SettingsRegistry::with_default_modules();
                let mut rt = AppRuntime::new(
                    InvariantSettingsApp {
                        locale,
                        view_state,
                        registry,
                    },
                    viewport,
                );
                let _ = rt.frame(0.0);
                let report = check_headless_layout_invariants(&rt);
                assert!(
                    report.is_ok(),
                    "headless layout invariants failed for module={module:?}, locale={locale:?}, viewport={}x{}: {:?}",
                    viewport.x,
                    viewport.y,
                    report.violations,
                );
            }
        }
    }
}

#[test]
fn declarative_all_controls_and_soft_restart_banner_pass_headless_layout_invariants() {
    use super::{
        NoopSettingsHooks, SettingsModuleDescriptor, SettingsModuleId, SettingsRegistry,
        SettingsViewConfig, SettingsViewState, render_settings_view,
    };
    use serde_json::json;
    use unbound_app::testing::check_headless_layout_invariants;
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, Locale,
    };
    use unbound_math::Vec2;
    use unbound_settings_core::{
        ControlSpec, LocalizedText, SelectOption, SettingDefinition, SettingEffectLevel,
        SettingSurface, SettingValueType, SettingsStore,
    };

    const ROOT_KEY: u64 = 0x5E77_9902;
    const MODULE_ID: &str = "kitchen_sink";

    fn build_kitchen_sink_store() -> SettingsStore {
        let mut store = SettingsStore::default();
        let surface = SettingSurface::SettingsPage {
            module_id: MODULE_ID.to_owned(),
            subpage_id: None,
            section_id: None,
        };
        let defs = vec![
            SettingDefinition::new(
                "ks.toggle",
                MODULE_ID,
                SettingValueType::Bool,
                json!(true),
                LocalizedText::new("Enable background indexing")
                    .with_translation("zh-CN", "启用后台索引"), // lang-allow
                ControlSpec::Toggle,
            )
            .with_description(
                LocalizedText::new("Continuously index workspace changes in background")
                    .with_translation("zh-CN", "在后台持续索引工作区变更"),
            ) // lang-allow
            .with_surface(surface.clone())
            .with_effect_level(SettingEffectLevel::SoftRestart),
            SettingDefinition::new(
                "ks.select",
                MODULE_ID,
                SettingValueType::String,
                json!("balanced"),
                LocalizedText::new("Rendering performance profile")
                    .with_translation("zh-CN", "渲染性能配置"), // lang-allow
                ControlSpec::Select {
                    options: vec![
                        SelectOption::new(
                            "balanced",
                            LocalizedText::new("Balanced (Recommended)")
                                .with_translation("zh-CN", "均衡（推荐）"), // lang-allow
                        ),
                        SelectOption::new(
                            "quality",
                            LocalizedText::new("Maximum Visual Fidelity")
                                .with_translation("zh-CN", "最高视觉保真度"), // lang-allow
                        ),
                    ],
                },
            )
            .with_surface(surface.clone())
            .with_effect_level(SettingEffectLevel::SoftRestart),
            SettingDefinition::new(
                "ks.slider",
                MODULE_ID,
                SettingValueType::Float,
                json!(75.0),
                LocalizedText::new("Background blur opacity")
                    .with_translation("zh-CN", "背景模糊不透明度"), // lang-allow
                ControlSpec::Slider {
                    min: 0.0,
                    max: 100.0,
                    step: 5.0,
                    unit: Some("%".to_owned()),
                },
            )
            .with_surface(surface.clone()),
            SettingDefinition::new(
                "ks.number",
                MODULE_ID,
                SettingValueType::Int,
                json!(18420),
                LocalizedText::new("Listen Port").with_translation("zh-CN", "监听端口"), // lang-allow
                ControlSpec::NumberInput {
                    min: 1024.0,
                    max: 65535.0,
                    step: 1.0,
                    unit: Some("TCP".to_owned()),
                },
            )
            .with_surface(surface.clone()),
            SettingDefinition::new(
                "ks.text",
                MODULE_ID,
                SettingValueType::String,
                json!("127.0.0.1"),
                LocalizedText::new("Bind host address").with_translation("zh-CN", "绑定主机地址"), // lang-allow
                ControlSpec::TextInput {
                    placeholder: Some(
                        LocalizedText::new("Enter hostname or IP")
                            .with_translation("zh-CN", "输入主机名或 IP"),
                    ), // lang-allow
                },
            )
            .with_surface(surface.clone()),
            SettingDefinition::new(
                "ks.secret",
                MODULE_ID,
                SettingValueType::String,
                json!(""),
                LocalizedText::new("Bearer Access Token").with_translation("zh-CN", "访问令牌"), // lang-allow
                ControlSpec::SecretInput {
                    placeholder: Some(
                        LocalizedText::new("Paste secret token")
                            .with_translation("zh-CN", "粘贴密钥令牌"),
                    ), // lang-allow
                },
            )
            .with_surface(surface.clone()),
            SettingDefinition::new(
                "ks.color",
                MODULE_ID,
                SettingValueType::String,
                json!("#0067C0"),
                LocalizedText::new("Custom accent color").with_translation("zh-CN", "自定义强调色"), // lang-allow
                ControlSpec::ColorPicker,
            )
            .with_surface(surface.clone()),
            SettingDefinition::new(
                "ks.path",
                MODULE_ID,
                SettingValueType::String,
                json!("/tmp/cache"),
                LocalizedText::new("Cache root directory").with_translation("zh-CN", "缓存根目录"), // lang-allow
                ControlSpec::PathPicker { directory: true },
            )
            .with_surface(surface.clone()),
            SettingDefinition::new(
                "ks.keybinding",
                MODULE_ID,
                SettingValueType::String,
                json!("Ctrl+Shift+P"),
                LocalizedText::new("Quick command shortcut")
                    .with_translation("zh-CN", "快捷命令热键"), // lang-allow
                ControlSpec::KeybindingRecorder,
            )
            .with_surface(surface.clone()),
            SettingDefinition::new(
                "ks.custom",
                MODULE_ID,
                SettingValueType::String,
                json!("default"),
                LocalizedText::new("Host custom widget")
                    .with_translation("zh-CN", "宿主自定义控件"), // lang-allow
                ControlSpec::Custom {
                    widget_id: "host.custom.demo".to_owned(),
                },
            )
            .with_surface(surface),
        ];
        for def in defs {
            store.register_definition(def);
        }
        store.capture_soft_restart_baseline();
        store
    }

    struct KitchenSinkApp {
        locale: Locale,
        store: Option<SettingsStore>,
        view_state: SettingsViewState,
        registry: SettingsRegistry,
    }

    impl Application for KitchenSinkApp {
        type State = (SettingsStore, SettingsViewState, SettingsRegistry);

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            (
                self.store.take().expect("kitchen sink store"),
                self.view_state.clone(),
                self.registry.clone(),
            )
        }

        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut unbound_app::ViewBuilder<'_>) {
            let cfg = SettingsViewConfig::new(self.locale);
            let mut vs = state.1.clone();
            let mut hooks = NoopSettingsHooks;
            render_settings_view(ui, ROOT_KEY, &cfg, &state.0, &mut vs, &state.2, &mut hooks);
        }
    }

    #[derive(Clone, Copy, Debug)]
    enum BannerCase {
        PendingExpanded,
        Deferred,
        Applied,
    }

    let viewports = [Vec2::new(640.0, 900.0), Vec2::new(1000.0, 900.0)];
    let locales = [Locale::EnUs, Locale::ZhCn];
    let banner_cases = [
        BannerCase::PendingExpanded,
        BannerCase::Deferred,
        BannerCase::Applied,
    ];

    let mut registry = SettingsRegistry::with_default_modules();
    registry.register_module(SettingsModuleDescriptor::new(
        SettingsModuleId::Custom(MODULE_ID.to_owned()),
        super::i18n::LocalizedText::new("Kitchen Sink").with_translation("zh-CN", "全控件展台"), // lang-allow
        super::i18n::LocalizedText::new("All 10 ControlSpec variants")
            .with_translation("zh-CN", "全 10 种控件组合"), // lang-allow
        unbound_icons::FluentIcon::Settings,
    ));

    for banner_case in banner_cases {
        for locale in locales {
            for viewport in viewports {
                let mut store = build_kitchen_sink_store();
                let mut view_state = SettingsViewState {
                    active_module: SettingsModuleId::Custom(MODULE_ID.to_owned()),
                    ..Default::default()
                };
                // 触发部分控件处于已修改态（展示修改指示点与重置按钮组合）。
                let _ = store.set_value("ks.number", json!(19000));
                let _ = store.set_value("ks.color", json!("#107C10"));

                match banner_case {
                    BannerCase::PendingExpanded => {
                        let _ = store.set_value("ks.toggle", json!(false));
                        let _ = store.set_value("ks.select", json!("quality"));
                        view_state.soft_restart_details_expanded = true;
                    }
                    BannerCase::Deferred => {
                        let _ = store.set_value("ks.toggle", json!(false));
                        view_state.soft_restart_deferred = true;
                    }
                    BannerCase::Applied => {
                        view_state.soft_restart_applied = true;
                    }
                }

                let mut rt = AppRuntime::new(
                    KitchenSinkApp {
                        locale,
                        store: Some(store),
                        view_state,
                        registry: registry.clone(),
                    },
                    viewport,
                );
                let _ = rt.frame(0.0);
                let report = check_headless_layout_invariants(&rt);
                assert!(
                    report.is_ok(),
                    "kitchen-sink layout invariants failed for banner={banner_case:?}, locale={locale:?}, viewport={}x{}: {:?}",
                    viewport.x,
                    viewport.y,
                    report.violations,
                );
            }
        }
    }
}

#[test]
fn register_namespace_default_checks_existing_namespace_and_never_pollutes_soft_restart() {
    use serde::{Deserialize, Serialize};
    use serde_json::json;
    use unbound_settings_core::{
        ControlSpec, Namespace, SettingDefinition, SettingEffectLevel, SettingValueType,
    };

    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    struct MediaExtension {
        hw_decode_enabled: bool,
    }

    impl Default for MediaExtension {
        fn default() -> Self {
            Self {
                hw_decode_enabled: true,
            }
        }
    }

    let ns = Namespace::<MediaExtension>::new("media_ext");
    let make_def = || {
        SettingDefinition::new(
            "media_ext.hw_decode_enabled",
            "media_ext",
            SettingValueType::Bool,
            json!(false),
            unbound_settings_core::LocalizedText::new("Hardware Decode"),
            ControlSpec::Toggle,
        )
        .with_effect_level(SettingEffectLevel::SoftRestart)
    };

    // 1. 空白存储注册默认命名空间：写入 T::default()，同步基线且不污染 pending_soft_restart。
    let fresh = crate::SettingsSystem::builder()
        .register_definition(make_def())
        .register_namespace_default(&ns)
        .build();
    assert!(fresh.store().has_namespace("media_ext"));
    assert_eq!(
        ns.get(fresh.store()).expect("read fresh namespace"),
        MediaExtension {
            hw_decode_enabled: true
        }
    );
    assert!(!fresh.store().is_dirty());
    assert!(!fresh.store().requires_soft_restart());
    assert!(fresh.store().pending_soft_restart_changes().is_empty());

    // 2. 已水合存储再次注册默认命名空间：正确判重并保留已水合的非默认值，绝不覆写也不污染待重启状态。
    let mut hydrated = SettingsStore::new();
    hydrated.register_definition(make_def());
    ns.set(
        &mut hydrated,
        &MediaExtension {
            hw_decode_enabled: false,
        },
    )
    .expect("hydrate namespace");
    hydrated.capture_soft_restart_baseline();
    hydrated.mark_clean();

    let built = crate::SettingsSystem::builder()
        .with_store(hydrated)
        .register_definition(make_def())
        .register_namespace_default(&ns)
        .build();
    assert_eq!(
        ns.get(built.store()).expect("read hydrated namespace"),
        MediaExtension {
            hw_decode_enabled: false
        }
    );
    assert!(!built.store().is_dirty());
    assert!(!built.store().requires_soft_restart());
    assert!(built.store().pending_soft_restart_changes().is_empty());
}

#[test]
fn soft_restart_revert_requested_event_restores_non_default_baseline() {
    use serde_json::{Value, json};
    use unbound_settings_core::{
        ControlSpec, SettingDefinition, SettingEffectLevel, SettingValueType,
    };

    let mut store = SettingsStore::new();
    store.register_definition(
        SettingDefinition::new(
            "engine.hw_decode",
            "engine",
            SettingValueType::Bool,
            json!(false),
            unbound_settings_core::LocalizedText::new("Hardware Decode"),
            ControlSpec::Toggle,
        )
        .with_effect_level(SettingEffectLevel::SoftRestart),
    );
    store
        .set_value("storage.data_root_mode", json!("portable"))
        .expect("hydrate data_root_mode");
    store
        .set_value("engine.hw_decode", json!(true))
        .expect("hydrate hw_decode");
    store.capture_soft_restart_baseline();
    store.mark_clean();

    let mut view_state = SettingsViewState::new();
    assert_eq!(
        view_state.soft_restart_banner_state(&store),
        crate::SoftRestartBannerState::Hidden
    );

    apply_event(
        &mut store,
        &mut view_state,
        &SettingsEvent::DeclarativeValueChanged {
            key: "storage.data_root_mode".to_owned(),
            value: json!("custom"),
        },
    );
    apply_event(
        &mut store,
        &mut view_state,
        &SettingsEvent::DeclarativeValueChanged {
            key: "engine.hw_decode".to_owned(),
            value: Value::Bool(false),
        },
    );
    assert_eq!(
        view_state.soft_restart_banner_state(&store),
        crate::SoftRestartBannerState::PendingChanges { count: 2 }
    );

    apply_event(
        &mut store,
        &mut view_state,
        &SettingsEvent::SoftRestartRevertRequested,
    );
    assert_eq!(
        view_state.soft_restart_banner_state(&store),
        crate::SoftRestartBannerState::Hidden
    );
    assert!(!store.requires_soft_restart());
    assert_eq!(
        store.get_value("storage.data_root_mode"),
        Some(json!("portable"))
    );
    assert_eq!(store.get_value("engine.hw_decode"), Some(Value::Bool(true)));
}

#[test]
fn declarative_mcp_controls_preserve_values_no_dirty_pollution_and_pass_layout_invariants() {
    use super::view::declarative::{
        render_declarative_module_definitions, sync_declarative_controls_from_store,
        sync_declarative_inputs_to_store,
    };
    use super::view::keys::{
        declarative_control_key, declarative_number_dec_key, declarative_number_inc_key,
    };
    use super::{
        BuiltinSettingsModule, NoopSettingsHooks, SettingsModuleId, SettingsViewConfig,
        SettingsViewState,
    };
    use serde_json::json;
    use unbound_app::testing::assert_headless_layout_invariants;
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, Locale,
    };
    use unbound_math::Vec2;
    use unbound_settings_core::{ControlSpec, SettingDefinition, SettingValueType, SettingsStore};

    const ROOT_KEY: u64 = 0x5E77_A205;

    struct DeclarativeRegressionApp;

    impl Application for DeclarativeRegressionApp {
        type State = (SettingsStore, SettingsViewState);

        fn init(&mut self, ctx: &mut AppContext) -> Self::State {
            let mut store = SettingsStore::new();
            // 注册一个声明式 Slider 以同步验证不重复渲染标题且高度保持 32px。
            store.register_definition(SettingDefinition::new(
                "mcp.max_concurrency",
                "mcp",
                SettingValueType::Int,
                json!(4),
                unbound_settings_core::LocalizedText::new("MCP Max Concurrency"),
                ControlSpec::Slider {
                    min: 1.0,
                    max: 16.0,
                    step: 1.0,
                    unit: Some("req".to_owned()),
                },
            ));
            store.mark_clean();
            let mut vs = SettingsViewState {
                active_module: SettingsModuleId::Builtin(BuiltinSettingsModule::Mcp),
                ..Default::default()
            };
            sync_declarative_controls_from_store(ctx, &store, &mut vs);
            (store, vs)
        }

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut unbound_app::ViewBuilder<'_>) {
            let cfg = SettingsViewConfig::new(Locale::EnUs);
            let mut hooks = NoopSettingsHooks;
            ui.settings_page(ROOT_KEY, |page| {
                render_declarative_module_definitions(
                    page, ROOT_KEY, "mcp", None, false, &cfg, &state.0, &state.1, &mut hooks,
                );
            });
        }
    }

    let mut rt = AppRuntime::new(DeclarativeRegressionApp, Vec2::new(640.0, 900.0));
    let _ = rt.frame(0.0);
    // 再渲染一帧验证 sync_state 不会用标题覆盖数值或空密码框。
    let _ = rt.frame(0.016);

    let port_key = declarative_control_key("mcp.port");
    let port_dec_key = declarative_number_dec_key("mcp.port");
    let port_inc_key = declarative_number_inc_key("mcp.port");
    let token_key = declarative_control_key("mcp.bearer_token");
    let slider_key = declarative_control_key("mcp.max_concurrency");

    assert_eq!(
        rt.context().text_input_value(port_key).as_deref(),
        Some("18420"),
        "MCP Listen Port must display numeric value 18420 instead of accessible label"
    );
    assert_eq!(
        rt.context().text_input_value(token_key).as_deref(),
        Some(""),
        "MCP Bearer Token with empty default must remain empty"
    );

    // 验证同步回写 SettingsStore 不会误标脏态。
    let mut store_copy = SettingsStore::new();
    store_copy.register_definition(SettingDefinition::new(
        "mcp.max_concurrency",
        "mcp",
        SettingValueType::Int,
        json!(4),
        unbound_settings_core::LocalizedText::new("MCP Max Concurrency"),
        ControlSpec::Slider {
            min: 1.0,
            max: 16.0,
            step: 1.0,
            unit: Some("req".to_owned()),
        },
    ));
    store_copy.mark_clean();
    let mut vs_copy = rt.state().1.clone();
    let emitted = sync_declarative_inputs_to_store(rt.context(), &mut store_copy, &mut vs_copy);
    assert!(
        emitted.is_empty(),
        "untouched declarative inputs must not emit spurious change events: {emitted:?}"
    );
    assert!(
        !store_copy.is_dirty(),
        "empty SecretInput/TextInput must not pollute SettingsStore dirty state"
    );

    // 验证步进器 - / input / + 零重叠。
    let dec_r = rt.widget_rect(port_dec_key).expect("port dec rect");
    let inp_r = rt.widget_rect(port_key).expect("port input rect");
    let inc_r = rt.widget_rect(port_inc_key).expect("port inc rect");
    assert!(
        dec_r.max().x <= inp_r.origin.x + 0.5 && inp_r.max().x <= inc_r.origin.x + 0.5,
        "number stepper controls must not overlap: dec={dec_r:?}, inp={inp_r:?}, inc={inc_r:?}"
    );

    // 验证 Slider 不重复渲染主标题，保持 32px 标准高度而非 44px。
    let slider_r = rt.widget_rect(slider_key).expect("slider rect");
    assert!(
        (slider_r.height() - unbound_theme::typography::geometry::INPUT_HEIGHT).abs() < 1.0,
        "declarative Slider must use unlabeled INPUT_HEIGHT (32px), got {:?}",
        slider_r
    );

    // 640px 窄视口全量无头布局不变量必须零违例。
    assert_headless_layout_invariants(&rt);
}

#[test]
fn b1_to_b7_builtin_pages_zh_cn_zero_hardcoded_english_residuals() {
    use super::view::render_settings_view;
    use super::{
        BuiltinSettingsModule, NoopSettingsHooks, SettingsModuleId, SettingsRegistry,
        SettingsViewConfig, SettingsViewState,
    };
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, Locale,
    };
    use unbound_math::Vec2;
    use unbound_settings_core::SettingsStore;

    struct SinglePageApp {
        module: BuiltinSettingsModule,
        store: SettingsStore,
        registry: SettingsRegistry,
        view_state: SettingsViewState,
    }

    impl Application for SinglePageApp {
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

        fn view(&mut self, _state: &Self::State, ui: &mut unbound_app::ViewBuilder<'_>) {
            let cfg = SettingsViewConfig::new(Locale::ZhCn);
            let mut hooks = NoopSettingsHooks;
            let mut vs = self.view_state.clone();
            vs.active_module = SettingsModuleId::Builtin(self.module);
            let _ = render_settings_view(
                ui,
                0x2054_0001,
                &cfg,
                &self.store,
                &mut vs,
                &self.registry,
                &mut hooks,
            );
        }
    }

    // 覆盖 B1–B7 全部 7 个内置设置页：断言中文主文案存在且旧硬编码英文文案彻底清零。
    let cases: [(BuiltinSettingsModule, &[&str], &[&str]); 7] = [
        (
            BuiltinSettingsModule::Mcp,
            &[
                "启用 MCP 服务",
                "传输模式",
                "轮换令牌",
                "只读能力权限",
                "界面操控能力权限",
            ],
            &[
                "Enable MCP service",
                "Stdio IPC channel",
                "Transport mode",
                "Bind host & port",
                "Rotate token",
                "Allowed Hosts & Origins",
                "Read-only capability",
                "UI control capability",
                "MCP service is stopped",
            ],
        ),
        (
            BuiltinSettingsModule::Diagnostics,
            &[
                "性能状态与目标档位",
                "运行日志级别",
                "打开日志目录",
                "导出诊断包",
            ],
            &[
                "Performance status & target tier",
                "Runtime log level",
                "Write logs to file",
                "Open log directory",
                "Anonymous diagnostics telemetry",
                "Export bundle",
            ],
        ),
        (
            BuiltinSettingsModule::InputAndSearch,
            &[
                "滚轮滚动倍率",
                "防误拖拽保护",
                "默认右键菜单模式",
                "全拼搜索匹配",
                "双拼键位方案",
            ],
            &[
                "Wheel scroll multiplier",
                "Mouse drag debounce threshold",
                "Single-click accidental cooldown",
                "Disabled (0 ms)",
                "Default context menu mode",
                "Quanpin search matching",
                "Shuangpin keyboard scheme",
                "Pinyin initials matching",
            ],
        ),
        (
            BuiltinSettingsModule::Workspace,
            &[
                "启动时恢复上次会话",
                "关闭多个标签页前确认",
                "垂直标签页",
                "标签页悬停预览",
                "页面持久化策略",
            ],
            &[
                "Restore previous session",
                "Confirm before closing multiple tabs",
                "Recently closed tab limit",
                "Vertical tabs",
                "Pin vertical tab rail",
                "Tab hover preview",
                "Show welcome page on startup",
                "Page persistence policy",
            ],
        ),
        (
            BuiltinSettingsModule::Shortcuts,
            &[
                "当前预设方案",
                "按作用域与关键词筛选",
                "仅显示冲突项",
                "导入 JSON",
                "命令快捷键绑定",
            ],
            &[
                "Active preset",
                "Filter by scope & keyword",
                "Show conflicts only",
                "Import JSON",
                "Export Markdown",
                "Reset defaults",
                "Command bindings",
                "No matching shortcuts",
            ],
        ),
        (
            BuiltinSettingsModule::SystemAndPermissions,
            &[
                "登录时自动启动",
                "启动时最小化到系统托盘",
                "打开欢迎页",
                "应用能力权限",
                "在任务栏隐藏最近使用的项目",
            ],
            &[
                "Launch at login",
                "Start minimized to tray",
                "Reopen welcome page",
                "Open welcome page",
                "Application capability permissions",
                "No capability permissions registered",
                "Hide recent items in taskbar",
                "Redact local paths in exported reports",
            ],
        ),
        (
            BuiltinSettingsModule::Storage,
            &[
                "缓存目录",
                "最大缓存容量",
                "自动清理缺失资源缓存",
                "数据根目录模式",
                "切换并迁移",
            ],
            &[
                "Cache directory",
                "Default application cache directory",
                "Maximum cache size",
                "Auto-clean missing assets",
                "Data root mode",
                "Custom data root path",
                "Switch & migrate",
            ],
        ),
    ];

    let registry = SettingsRegistry::with_default_modules();
    for (module, expected_zh, forbidden_en) in cases {
        let mut rt = AppRuntime::new(
            SinglePageApp {
                module,
                store: SettingsStore::new(),
                registry: registry.clone(),
                view_state: {
                    let mut vs = SettingsViewState::new();
                    vs.shortcuts_runtime.enabled = true;
                    vs.diagnostics_runtime.enabled = true;
                    vs.mcp_runtime.enabled = true;
                    vs.system_integration_runtime.enabled = true;
                    vs
                },
            },
            Vec2::new(1280.0, 1200.0),
        );
        let _ = rt.frame(0.016);
        let sem = rt.semantics();
        for zh in expected_zh {
            assert!(
                sem.contains_text(zh),
                "module {module:?} in ZhCn missing expected localized text: {zh:?}"
            );
        }
        for en in forbidden_en {
            assert!(
                !sem.contains_text(en),
                "module {module:?} in ZhCn leaked hardcoded English residual: {en:?}"
            );
        }
    }
}

#[test]
fn declarative_builtin_schema_all_29_items_render_localized_in_zh_cn() {
    use super::view::declarative::render_declarative_definitions;
    use super::{NoopSettingsHooks, SettingsViewConfig, SettingsViewState};
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, Locale,
    };
    use unbound_math::Vec2;
    use unbound_settings_core::{SettingDefinition, SettingsStore, default_builtin_schema};

    struct AllBuiltinSchemaApp {
        store: SettingsStore,
        view_state: SettingsViewState,
    }

    impl Application for AllBuiltinSchemaApp {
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

        fn view(&mut self, _state: &Self::State, ui: &mut unbound_app::ViewBuilder<'_>) {
            let cfg = SettingsViewConfig::new(Locale::ZhCn);
            let mut hooks = NoopSettingsHooks;
            let defs: Vec<&SettingDefinition> = self.store.schema().iter().collect();
            ui.settings_page(0x2054_0002, |page| {
                render_declarative_definitions(
                    page,
                    0x2054_0002,
                    &defs,
                    &cfg,
                    &self.store,
                    &self.view_state,
                    &mut hooks,
                );
            });
        }
    }

    let reg = default_builtin_schema();
    let mut rt = AppRuntime::new(
        AllBuiltinSchemaApp {
            store: SettingsStore::new(),
            view_state: SettingsViewState::new(),
        },
        Vec2::new(1280.0, 2600.0),
    );
    let _ = rt.frame(0.016);
    let sem = rt.semantics();

    for def in reg.iter() {
        let zh_title = def.title.resolve_tag("zh-CN");
        let en_title = def.title.en();
        assert!(
            sem.contains_text(zh_title),
            "builtin schema item {} missing ZhCn title {zh_title:?} in rendered semantics",
            def.id
        );
        assert!(
            !sem.contains_text(en_title),
            "builtin schema item {} leaked English title {en_title:?} in ZhCn mode",
            def.id
        );
    }
}

#[test]
fn standard_desktop_preset_enforces_three_zone_skeleton_and_five_locale_constants() {
    use super::module::{
        BuiltinSettingsModule, SETTINGS_PAGE_TITLE, STANDARD_GENERAL_MODULE_ID, SettingsModuleId,
        SettingsModuleKind, SettingsRegistry, SettingsSidebarZone, StandardDesktopCapabilities,
        settings_page_title, standard_general_module_title,
    };
    use unbound_app::i18n::Locale;

    // 1. 底层 15 项原子基线零破坏
    let baseline = SettingsRegistry::with_default_modules();
    assert_eq!(baseline.modules().len(), 15);
    assert!(!baseline.is_standard_desktop_preset());

    // 2. 五语种顶层页签标准常量校验
    assert_eq!(
        SETTINGS_PAGE_TITLE,
        [
            ("en-US", "Settings"),
            ("zh-CN", "设置"),
            ("zh-TW", "設定"),
            ("ja-JP", "設定"),
            ("ko-KR", "설정"),
        ]
    );
    assert_eq!(settings_page_title(Locale::ZhCn), "设置");
    assert_eq!(settings_page_title(Locale::ZhTw), "設定");
    assert_eq!(settings_page_title(Locale::EnUs), "Settings");
    assert_eq!(settings_page_title(Locale::JaJp), "設定");
    assert_eq!(settings_page_title(Locale::KoKr), "설정");

    // 3. general 复合页五语种标题校验
    let general_title = standard_general_module_title();
    assert_eq!(general_title.resolve(Locale::EnUs), "General & Appearance");
    assert_eq!(general_title.resolve(Locale::ZhCn), "常规与外观");
    assert_eq!(general_title.resolve(Locale::ZhTw), "一般與外觀");
    assert_eq!(general_title.resolve(Locale::JaJp), "一般と外観");
    assert_eq!(general_title.resolve(Locale::KoKr), "일반 및 모양");

    // 4. 默认/最小能力集
    let min_caps = StandardDesktopCapabilities::default();
    assert_eq!(min_caps, StandardDesktopCapabilities::minimal());
    let min_reg = SettingsRegistry::with_standard_desktop_preset(&min_caps);
    assert!(min_reg.is_standard_desktop_preset());
    let min_ids: Vec<&str> = min_reg.modules().iter().map(|m| m.id.id_str()).collect();
    assert_eq!(
        min_ids,
        vec![
            STANDARD_GENERAL_MODULE_ID,
            "language",
            "network",
            "prompts_and_behavior",
            "updates",
        ]
    );
    let general_desc = min_reg
        .find_module(&SettingsModuleId::Custom(
            STANDARD_GENERAL_MODULE_ID.to_owned(),
        ))
        .expect("general composite module must exist");
    assert_eq!(
        general_desc.kind,
        SettingsModuleKind::Composite {
            builtins: vec![
                BuiltinSettingsModule::Appearance,
                BuiltinSettingsModule::Background,
                BuiltinSettingsModule::Display,
            ],
        }
    );
    assert_eq!(
        min_reg.zone_of(&SettingsModuleId::Custom(
            STANDARD_GENERAL_MODULE_ID.to_owned()
        )),
        Some(SettingsSidebarZone::Experience)
    );
    assert_eq!(
        min_reg.zone_of(&SettingsModuleId::Builtin(BuiltinSettingsModule::Updates)),
        Some(SettingsSidebarZone::System)
    );

    // 5. 全开能力集
    let full_reg =
        SettingsRegistry::with_standard_desktop_preset(&StandardDesktopCapabilities::all());
    let full_ids: Vec<&str> = full_reg.modules().iter().map(|m| m.id.id_str()).collect();
    assert_eq!(
        full_ids,
        vec![
            STANDARD_GENERAL_MODULE_ID,
            "language",
            "workspace",
            "input_and_search",
            "shortcuts",
            "storage",
            "mcp",
            "system_and_permissions",
            "network",
            "prompts_and_behavior",
            "diagnostics",
            "installation",
            "updates",
        ]
    );
    for app_mod in [
        BuiltinSettingsModule::Workspace,
        BuiltinSettingsModule::InputAndSearch,
        BuiltinSettingsModule::Shortcuts,
        BuiltinSettingsModule::Storage,
        BuiltinSettingsModule::Mcp,
        BuiltinSettingsModule::SystemAndPermissions,
    ] {
        assert_eq!(
            full_reg.zone_of(&SettingsModuleId::Builtin(app_mod)),
            Some(SettingsSidebarZone::App),
            "optional module {app_mod:?} must live in App zone under standard desktop preset"
        );
    }
    for sys_mod in [
        BuiltinSettingsModule::Network,
        BuiltinSettingsModule::PromptsAndBehavior,
        BuiltinSettingsModule::Diagnostics,
        BuiltinSettingsModule::Installation,
        BuiltinSettingsModule::Updates,
    ] {
        assert_eq!(
            full_reg.zone_of(&SettingsModuleId::Builtin(sys_mod)),
            Some(SettingsSidebarZone::System),
            "system module {sys_mod:?} must live in System zone under standard desktop preset"
        );
    }
}

#[test]
fn standard_desktop_general_composite_renders_declarative_definitions_without_duplication() {
    use super::builder::SettingsSystemBuilder;
    use super::module::{STANDARD_GENERAL_MODULE_ID, StandardDesktopCapabilities};
    use super::view::{NoopSettingsHooks, SettingsViewConfig};
    use serde_json::json;
    use unbound_app::testing::assert_headless_layout_invariants;
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, Locale,
    };
    use unbound_math::Vec2;
    use unbound_settings_core::{ControlSpec, SettingDefinition, SettingValueType};

    const ROOT_KEY: u64 = 0x5E77_2507;

    struct CompositeDeclApp {
        system: super::builder::SettingsSystem,
    }

    impl Application for CompositeDeclApp {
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

        fn view(&mut self, _state: &Self::State, view: &mut unbound_app::ViewBuilder<'_>) {
            let mut hooks = NoopSettingsHooks;
            let cfg = SettingsViewConfig {
                locale: Locale::EnUs,
                ..SettingsViewConfig::default()
            };
            self.system.render(view, ROOT_KEY, &cfg, &mut hooks);
        }
    }

    let system = SettingsSystemBuilder::standard_desktop(StandardDesktopCapabilities::minimal())
        .register_definition(SettingDefinition::new(
            "general.custom_toggle",
            STANDARD_GENERAL_MODULE_ID,
            SettingValueType::Bool,
            json!(true),
            unbound_settings_core::LocalizedText::new("Custom General Option"),
            ControlSpec::Toggle,
        ))
        .register_definition(SettingDefinition::new(
            "appearance.host_extra_toggle",
            "appearance",
            SettingValueType::Bool,
            json!(false),
            unbound_settings_core::LocalizedText::new("Host Appearance Extension"),
            ControlSpec::Toggle,
        ))
        .build();

    assert_eq!(
        system.view_state().active_module.id_str(),
        STANDARD_GENERAL_MODULE_ID
    );

    let mut rt = AppRuntime::new(CompositeDeclApp { system }, Vec2::new(1280.0, 1400.0));
    let _ = rt.frame(0.016);
    assert_headless_layout_invariants(&rt);
    let sem = rt.semantics();
    assert!(
        sem.contains_text("Custom General Option"),
        "composite declarative definition must render"
    );
    assert!(
        sem.contains_text("Host Appearance Extension"),
        "host extension definition on child builtin must render"
    );
}

#[test]
fn reset_runtime_state_single_entry_routes_to_storage_or_falls_back_to_updates() {
    use super::module::{
        BuiltinSettingsModule, ResetCleanupHostPolicy, SettingsModuleDescriptor, SettingsModuleId,
        SettingsRegistry, StandardDesktopCapabilities,
    };

    // 1. Auto + 启用 Storage：唯一承载模块为 Some(Builtin(Storage))
    let with_storage =
        SettingsRegistry::with_standard_desktop_preset(&StandardDesktopCapabilities {
            storage: true,
            ..StandardDesktopCapabilities::minimal()
        });
    assert_eq!(
        with_storage.reset_cleanup_host_module(),
        Some(SettingsModuleId::Builtin(BuiltinSettingsModule::Storage))
    );

    // 2. Auto + 未启用 Storage：自动回落至 Some(Builtin(Updates))，避免双入口并存
    let without_storage =
        SettingsRegistry::with_standard_desktop_preset(&StandardDesktopCapabilities::minimal());
    assert_eq!(
        without_storage.reset_cleanup_host_module(),
        Some(SettingsModuleId::Builtin(BuiltinSettingsModule::Updates))
    );

    // 3. Auto + 15 项原子默认注册表包含 Storage，故唯一承载模块为 Some(Builtin(Storage))
    let default_reg = SettingsRegistry::with_default_modules();
    assert_eq!(
        default_reg.reset_cleanup_host_module(),
        Some(SettingsModuleId::Builtin(BuiltinSettingsModule::Storage))
    );
    let mut trimmed = default_reg.clone();
    trimmed.without_module(SettingsModuleId::Builtin(BuiltinSettingsModule::Storage));
    assert_eq!(
        trimmed.reset_cleanup_host_module(),
        Some(SettingsModuleId::Builtin(BuiltinSettingsModule::Updates))
    );

    // 4. Auto + 同时移除 Storage 与 Updates：返回 None（不静默指向不存在模块）
    trimmed.without_module(SettingsModuleId::Builtin(BuiltinSettingsModule::Updates));
    assert_eq!(trimmed.reset_cleanup_host_module(), None);

    // 5. Builtin 策略：已注册时返回指定内置模块，未注册时返回 None
    let explicit_updates =
        default_reg
            .clone()
            .with_reset_cleanup_host(ResetCleanupHostPolicy::Builtin(
                BuiltinSettingsModule::Updates,
            ));
    assert_eq!(
        explicit_updates.reset_cleanup_host_module(),
        Some(SettingsModuleId::Builtin(BuiltinSettingsModule::Updates))
    );
    let missing_builtin = trimmed
        .clone()
        .with_reset_cleanup_host(ResetCleanupHostPolicy::Builtin(
            BuiltinSettingsModule::Storage,
        ));
    assert_eq!(missing_builtin.reset_cleanup_host_module(), None);

    // 6. Custom 策略：已注册时返回 Custom ID，未注册时返回 None
    let custom_id = SettingsModuleId::Custom("storage".to_owned());
    let mut with_custom =
        SettingsRegistry::with_standard_desktop_preset(&StandardDesktopCapabilities::minimal());
    with_custom.register_module(SettingsModuleDescriptor::new(
        custom_id.clone(),
        super::i18n::LocalizedText::new("Storage"),
        super::i18n::LocalizedText::new("Custom storage page"),
        unbound_widgets::WidgetIcon::fluent_color(unbound_icons::FluentColorIcon::Folder),
    ));
    let with_custom =
        with_custom.with_reset_cleanup_host(ResetCleanupHostPolicy::Custom(custom_id.clone()));
    assert_eq!(with_custom.reset_cleanup_host_module(), Some(custom_id));
    let missing_custom =
        default_reg
            .clone()
            .with_reset_cleanup_host(ResetCleanupHostPolicy::Custom(SettingsModuleId::Custom(
                "nonexistent".to_owned(),
            )));
    assert_eq!(missing_custom.reset_cleanup_host_module(), None);

    // 7. Disabled 策略：始终返回 None（彻底消除 Updates 页双重置入口回落）
    let disabled = with_storage.with_reset_cleanup_host(ResetCleanupHostPolicy::Disabled);
    assert_eq!(disabled.reset_cleanup_host_module(), None);
}

#[test]
fn soft_restart_banner_renders_custom_applied_summary_and_diagnostics_footer_slot() {
    use super::builder::SettingsSystemBuilder;
    use super::event::{SettingsEvent, SoftRestartBannerState};
    use super::module::{BuiltinSettingsModule, SettingsModuleId, StandardDesktopCapabilities};
    use super::view::{SettingsExtensionSlot, SettingsRenderHooks, SettingsViewConfig};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use unbound_app::settings::SettingsPage;
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, Locale,
    };
    use unbound_icons::FluentIcon;
    use unbound_math::Vec2;
    use unbound_settings_core::{
        ControlSpec, SettingDefinition, SettingEffectLevel, SettingValueType, SettingsStore,
    };

    struct DiagFooterHook {
        diag_footer_called: Arc<AtomicBool>,
    }

    impl SettingsRenderHooks for DiagFooterHook {
        fn render_slot(
            &mut self,
            page: &mut SettingsPage<'_, '_>,
            slot: SettingsExtensionSlot<'_>,
            _store: &SettingsStore,
        ) {
            if slot
                == SettingsExtensionSlot::ModuleFooterSections(BuiltinSettingsModule::Diagnostics)
            {
                self.diag_footer_called.store(true, Ordering::SeqCst);
                page.section(0x01A6_F001, "Host Diagnostics Extra", |sec| {
                    sec.card(
                        0x01A6_F002,
                        unbound_app::settings::SettingsIconSlot::fluent(FluentIcon::Pulse),
                        "Extra Diagnostics Card",
                        "Diagnostics footer slot",
                        |_, _| {},
                    );
                });
            }
        }
    }

    struct BannerAndResetApp {
        diag_footer_called: Arc<AtomicBool>,
        initial_system: Option<super::builder::SettingsSystem>,
    }

    impl Application for BannerAndResetApp {
        type State = (super::builder::SettingsSystem,);

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            (self.initial_system.take().unwrap_or_default(),)
        }

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, view: &mut unbound_app::ViewBuilder<'_>) {
            let mut hooks = DiagFooterHook {
                diag_footer_called: Arc::clone(&self.diag_footer_called),
            };
            let cfg = SettingsViewConfig {
                locale: Locale::EnUs,
                ..SettingsViewConfig::default()
            };
            let mut view_state = state.0.view_state().clone();
            let _ = super::view::render_settings_view(
                view,
                0x5E77_2508,
                &cfg,
                state.0.store(),
                &mut view_state,
                state.0.registry(),
                &mut hooks,
            );
        }
    }

    let mut system = SettingsSystemBuilder::standard_desktop(StandardDesktopCapabilities {
        diagnostics: true,
        ..StandardDesktopCapabilities::minimal()
    })
    .register_definition(
        SettingDefinition::new(
            "engine.restart_flag",
            "diagnostics",
            SettingValueType::Bool,
            serde_json::json!(false),
            unbound_settings_core::LocalizedText::new("Restart Flag"),
            ControlSpec::Toggle,
        )
        .with_effect_level(SettingEffectLevel::SoftRestart),
    )
    .build();

    // 1. 触发 SoftRestart 变更 -> Applied 自定义摘要 -> 一键关闭回 Hidden
    system.apply_event(&SettingsEvent::DeclarativeValueChanged {
        key: "engine.restart_flag".to_owned(),
        value: serde_json::json!(true),
    });
    assert_eq!(
        system
            .view_state()
            .soft_restart_banner_state(system.store()),
        SoftRestartBannerState::PendingChanges { count: 1 }
    );
    system.apply_event(&SettingsEvent::SoftRestartApplied);
    system.view_state_mut().soft_restart_applied_summary =
        Some("Hot-applied 1 setting.".to_owned());
    assert_eq!(
        system
            .view_state()
            .soft_restart_banner_state(system.store()),
        SoftRestartBannerState::Applied
    );

    // 2. 激活 Diagnostics 条件模块并校验 ModuleFooterSections(Diagnostics) 与 Applied 自定义摘要
    system.view_state_mut().diagnostics_runtime.enabled = true;
    system.view_state_mut().active_module =
        SettingsModuleId::Builtin(BuiltinSettingsModule::Diagnostics);

    let diag_footer_called = Arc::new(AtomicBool::new(false));
    let mut rt = AppRuntime::new(
        BannerAndResetApp {
            diag_footer_called: Arc::clone(&diag_footer_called),
            initial_system: Some(system),
        },
        Vec2::new(1280.0, 1200.0),
    );
    let _ = rt.frame(0.016);
    assert!(
        diag_footer_called.load(Ordering::SeqCst),
        "ModuleFooterSections(Diagnostics) must be invoked"
    );
    let sem = rt.semantics();
    assert!(
        sem.contains_text("Hot-applied 1 setting."),
        "Applied banner must render custom receipt summary"
    );
    assert!(sem.contains_text("Extra Diagnostics Card"));

    // 3. 点击关闭（再次派发 SoftRestartApplied）回到 Hidden 零占位
    rt.state_mut()
        .0
        .apply_event(&SettingsEvent::SoftRestartApplied);
    assert_eq!(
        rt.state()
            .0
            .view_state()
            .soft_restart_banner_state(rt.state().0.store()),
        SoftRestartBannerState::Hidden
    );
    assert!(
        rt.state()
            .0
            .view_state()
            .soft_restart_applied_summary
            .is_none()
    );

    // 4. 切换至 Updates（未启用 Storage）应回落渲染统一重置入口
    let mut upd_system =
        SettingsSystemBuilder::standard_desktop(StandardDesktopCapabilities::minimal()).build();
    upd_system.view_state_mut().active_module =
        SettingsModuleId::Builtin(BuiltinSettingsModule::Updates);
    let mut upd_rt = AppRuntime::new(
        BannerAndResetApp {
            diag_footer_called: Arc::new(AtomicBool::new(false)),
            initial_system: Some(upd_system),
        },
        Vec2::new(1280.0, 2400.0),
    );
    let _ = upd_rt.frame(0.016);
    let upd_strings = super::i18n::SettingsStrings::for_locale(Locale::EnUs);
    assert!(
        upd_rt
            .semantics()
            .contains_text(upd_strings.storage_reset_section_title),
        "Updates must host reset cleanup section when Storage is disabled"
    );
}

#[test]
fn declarative_value_changed_clears_soft_restart_applied_summary() {
    use super::event::{SettingsEvent, SettingsViewState, apply_event};
    use unbound_settings_core::{
        ControlSpec, LocalizedText, SettingDefinition, SettingEffectLevel, SettingValueType,
        SettingsStore,
    };

    let mut store = SettingsStore::new();
    store.register_definition(
        SettingDefinition::new(
            "demo.worker_count",
            "demo",
            SettingValueType::Int,
            serde_json::json!(4),
            LocalizedText::new("Worker count"),
            ControlSpec::Slider {
                min: 1.0,
                max: 16.0,
                step: 1.0,
                unit: None,
            },
        )
        .with_effect_level(SettingEffectLevel::SoftRestart),
    );
    store.capture_soft_restart_baseline();

    let mut view_state = SettingsViewState {
        soft_restart_applied: true,
        soft_restart_applied_summary: Some("Stale applied summary".to_owned()),
        ..SettingsViewState::default()
    };

    apply_event(
        &mut store,
        &mut view_state,
        &SettingsEvent::DeclarativeValueChanged {
            key: "demo.worker_count".to_owned(),
            value: serde_json::json!(8),
        },
    );

    assert!(!view_state.soft_restart_applied);
    assert!(view_state.soft_restart_applied_summary.is_none());
}

#[test]
fn page_background_mode_search_decode_and_apply_roundtrip() {
    use super::event::{SettingsEvent, SettingsViewState, apply_event};
    use super::state::{PageBackgroundMode, store_page_background_mode};
    use super::view::{SETTINGS_SELECT_PAGE_BG_MODE_KEY, SettingsActionDecoder};
    use unbound_app::settings::select_option_key;

    let registry = SettingsRegistry::with_default_modules();
    let background = registry
        .find_module(&SettingsModuleId::Builtin(
            BuiltinSettingsModule::Background,
        ))
        .expect("background module must exist");
    assert!(
        background
            .items
            .iter()
            .any(|item| item.item_id == "appearance.page_background_mode"),
        "Background module must register appearance.page_background_mode"
    );

    for (query, locale) in [
        ("page background", Locale::EnUs),
        ("页面背景", Locale::ZhCn),
        ("跟随窗口", Locale::ZhCn),
        ("纯色", Locale::ZhCn),
    ] {
        let hits = SettingsSearchIndex::search(&registry, query, locale, 10);
        assert!(
            hits.iter().any(|h| {
                h.item_id == "appearance.page_background_mode"
                    && h.module_id == SettingsModuleId::Builtin(BuiltinSettingsModule::Background)
            }),
            "query {query} ({locale:?}) must hit appearance.page_background_mode under Background"
        );
    }

    let mut store = SettingsStore::new();
    let mut view_state = SettingsViewState::default();
    assert_eq!(
        store_page_background_mode(&store),
        PageBackgroundMode::FollowWindow
    );

    let ev_solid = SettingsActionDecoder::decode_with_locale(
        select_option_key(SETTINGS_SELECT_PAGE_BG_MODE_KEY, 1),
        &store,
        &mut view_state,
        &registry,
        Locale::ZhCn,
    )
    .expect("option 1 must decode to PageBackgroundModeChanged");
    assert_eq!(
        ev_solid,
        SettingsEvent::PageBackgroundModeChanged(PageBackgroundMode::Solid)
    );
    apply_event(&mut store, &mut view_state, &ev_solid);
    assert_eq!(
        store_page_background_mode(&store),
        PageBackgroundMode::Solid
    );

    let ev_follow = SettingsActionDecoder::decode_with_locale(
        select_option_key(SETTINGS_SELECT_PAGE_BG_MODE_KEY, 0),
        &store,
        &mut view_state,
        &registry,
        Locale::EnUs,
    )
    .expect("option 0 must decode to PageBackgroundModeChanged");
    assert_eq!(
        ev_follow,
        SettingsEvent::PageBackgroundModeChanged(PageBackgroundMode::FollowWindow)
    );
    apply_event(&mut store, &mut view_state, &ev_follow);
    assert_eq!(
        store_page_background_mode(&store),
        PageBackgroundMode::FollowWindow
    );
}

#[test]
fn background_and_display_expanders_default_collapsed_and_auto_expand_on_highlight() {
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
    };
    use unbound_math::Vec2;

    use super::event::SettingsViewState;
    use super::view::{
        BuiltinExpander, SETTINGS_SELECT_BACKDROP_KEY, SETTINGS_SELECT_FONT_SCALE_KEY,
        SETTINGS_SELECT_PAGE_BG_MODE_KEY, SettingsViewConfig, render_builtin_module_cards,
    };

    struct PageRenderState {
        store: SettingsStore,
        registry: SettingsRegistry,
        view_state: SettingsViewState,
    }

    struct PageRenderApp {
        module: BuiltinSettingsModule,
        highlighted: Option<String>,
    }

    impl Application for PageRenderApp {
        type State = PageRenderState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            let mut view_state = SettingsViewState::new();
            view_state.active_module = SettingsModuleId::Builtin(self.module);
            view_state.highlighted_item_id = self.highlighted.clone();
            PageRenderState {
                store: SettingsStore::default(),
                registry: SettingsRegistry::with_default_modules(),
                view_state,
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
            let cfg = SettingsViewConfig::default();
            render_builtin_module_cards(
                ui,
                0x5E77_1000,
                self.module,
                &cfg,
                &state.store,
                &state.view_state,
                &state.registry,
            );
        }
    }

    // 1. Background 已改为平铺分组：后景材质与页面背景模式卡均默认直接可见
    let mut bg_rt = AppRuntime::new(
        PageRenderApp {
            module: BuiltinSettingsModule::Background,
            highlighted: None,
        },
        Vec2::new(1280.0, 1200.0),
    );
    let _ = bg_rt.frame(0.016);
    assert!(
        bg_rt
            .widget_rect(SETTINGS_SELECT_PAGE_BG_MODE_KEY)
            .is_some(),
        "page background mode card must remain top-level visible"
    );
    assert!(
        bg_rt.widget_rect(SETTINGS_SELECT_BACKDROP_KEY).is_some(),
        "backdrop selector must be visible in flattened background page"
    );

    // 搜索高亮命中后景材质时自动展开
    let mut bg_hl_rt = AppRuntime::new(
        PageRenderApp {
            module: BuiltinSettingsModule::Background,
            highlighted: Some("appearance.backdrop".to_owned()),
        },
        Vec2::new(1280.0, 1200.0),
    );
    let _ = bg_hl_rt.frame(0.016);
    assert!(
        bg_hl_rt.widget_rect(SETTINGS_SELECT_BACKDROP_KEY).is_some(),
        "backdrop selector must auto-expand when highlighted by search"
    );

    // 2. Display 字体与排版折叠卡默认收起，高亮命中字体缩放时自动展开
    let mut disp_rt = AppRuntime::new(
        PageRenderApp {
            module: BuiltinSettingsModule::Display,
            highlighted: None,
        },
        Vec2::new(1280.0, 1200.0),
    );
    let _ = disp_rt.frame(0.016);
    assert!(
        !disp_rt
            .state()
            .view_state
            .is_section_expanded(BuiltinExpander::Typography.section_id())
    );
    assert!(
        disp_rt
            .widget_rect(SETTINGS_SELECT_FONT_SCALE_KEY)
            .is_none(),
        "font scale selector must be folded under Typography by default"
    );

    let mut disp_hl_rt = AppRuntime::new(
        PageRenderApp {
            module: BuiltinSettingsModule::Display,
            highlighted: Some("display.font_scale".to_owned()),
        },
        Vec2::new(1280.0, 1200.0),
    );
    let _ = disp_hl_rt.frame(0.016);
    assert!(
        disp_hl_rt
            .widget_rect(SETTINGS_SELECT_FONT_SCALE_KEY)
            .is_some(),
        "font scale selector must auto-expand when highlighted by search"
    );
}

#[test]
fn composite_module_drills_into_secondary_builtins_with_search_deep_link() {
    let registry = SettingsRegistry::with_standard_desktop_preset(
        &crate::StandardDesktopCapabilities::minimal(),
    );
    let store = SettingsStore::new();
    let general_id = SettingsModuleId::Custom(crate::STANDARD_GENERAL_MODULE_ID.to_owned());

    // 1. 搜索次级内置模块（Background / Display）应自动带 builtin:<id> 二级子页标识。
    let bg_hits = SettingsSearchIndex::search_with_store(
        &registry,
        &store,
        None,
        "wallpaper",
        Locale::EnUs,
        20,
    );
    assert!(
        bg_hits.iter().any(|h| {
            h.module_id == general_id && h.subpage_id.as_deref() == Some("builtin:background")
        }),
        "Background search hit inside composite general must deep-link to builtin:background, got: {bg_hits:#?}"
    );

    let disp_hits = SettingsSearchIndex::search_with_store(
        &registry,
        &store,
        None,
        "UI scale",
        Locale::EnUs,
        20,
    );
    assert!(
        disp_hits.iter().any(|h| {
            h.module_id == general_id && h.subpage_id.as_deref() == Some("builtin:display")
        }),
        "Display search hit inside composite general must deep-link to builtin:display, got: {disp_hits:#?}"
    );

    // 2. 解码复合钻入卡动作键应压入对应 builtin:<id> 二级子页。
    let mut vs = SettingsViewState::default();
    vs.navigate_to(general_id.clone(), None);
    let bg_idx = BuiltinSettingsModule::ALL
        .iter()
        .position(|b| *b == BuiltinSettingsModule::Background)
        .expect("Background must exist in BuiltinSettingsModule::ALL");
    let drill_key = crate::view::keys::encode_action_key(
        crate::view::keys::KIND_COMPOSITE_BUILTIN_DRILL_IN,
        bg_idx as u32,
    );
    let ev = crate::view::SettingsActionDecoder::decode(drill_key, &store, &mut vs, &registry);
    assert_eq!(
        ev,
        Some(SettingsEvent::ModuleNavigated {
            module_id: general_id,
            subpage_id: Some("builtin:background".to_owned()),
        })
    );
    assert_eq!(vs.current_subpage(), Some("builtin:background"));
    assert_eq!(
        crate::parse_composite_builtin_subpage_id("builtin:background"),
        Some(BuiltinSettingsModule::Background)
    );
}

#[test]
fn subpage_keyboard_back_and_return_focus_restoration() {
    use unbound_app::{AppContext, AppKey, Modifiers};
    use unbound_math::Vec2;

    let registry = SettingsRegistry::with_standard_desktop_preset(
        &crate::module::StandardDesktopCapabilities::default(),
    );
    let store = SettingsStore::default();
    let general_id = SettingsModuleId::Custom(crate::STANDARD_GENERAL_MODULE_ID.to_owned());
    let mut vs = SettingsViewState::default();
    vs.navigate_to(general_id.clone(), None);
    let mut ctx = AppContext::new(Vec2::new(1000.0, 720.0));

    let bg_idx = BuiltinSettingsModule::ALL
        .iter()
        .position(|b| *b == BuiltinSettingsModule::Background)
        .expect("Background must exist");
    let drill_key = crate::view::keys::encode_action_key(
        crate::view::keys::KIND_COMPOSITE_BUILTIN_DRILL_IN,
        bg_idx as u32,
    );

    // 1. 钻入子页并验证 Alt+Left 返回父页且恢复来源钻入卡焦点。
    let _ = crate::view::SettingsActionDecoder::decode(drill_key, &store, &mut vs, &registry);
    assert_eq!(vs.current_subpage(), Some("builtin:background"));

    let alt_left = crate::view::SettingsActionDecoder::handle_key_event(
        AppKey::Left,
        Modifiers {
            alt: true,
            ..Modifiers::default()
        },
        &mut vs,
        &registry,
        &ctx,
        Locale::EnUs,
    );
    assert_eq!(
        alt_left,
        crate::view::SettingsKeyOutcome::Event(SettingsEvent::ModuleNavigated {
            module_id: general_id.clone(),
            subpage_id: None,
        })
    );
    assert_eq!(vs.current_subpage(), None);
    assert_eq!(vs.pending_subpage_return_focus_key, Some(drill_key));
    let restored =
        crate::view::SettingsActionDecoder::apply_pending_subpage_return_focus(&mut ctx, &mut vs);
    assert_eq!(restored, Some(drill_key));
    assert_eq!(
        ctx.request_focus,
        Some((drill_key, unbound_input::FocusCause::Programmatic))
    );
    assert_eq!(vs.pending_subpage_return_focus_key, None);

    // 2. 再次钻入子页并验证无浮层时 Escape 返回父页且恢复焦点。
    let _ = crate::view::SettingsActionDecoder::decode(drill_key, &store, &mut vs, &registry);
    assert_eq!(vs.current_subpage(), Some("builtin:background"));
    let esc = crate::view::SettingsActionDecoder::handle_key_event(
        AppKey::Escape,
        Modifiers::default(),
        &mut vs,
        &registry,
        &ctx,
        Locale::EnUs,
    );
    assert_eq!(
        esc,
        crate::view::SettingsKeyOutcome::Event(SettingsEvent::ModuleNavigated {
            module_id: general_id,
            subpage_id: None,
        })
    );
    assert_eq!(vs.current_subpage(), None);
    assert_eq!(vs.pending_subpage_return_focus_key, Some(drill_key));
}

#[test]
fn background_sliders_emit_settings_event_actions_on_drag_without_manual_decoder() {
    use crate::view::{
        NoopSettingsHooks, SETTINGS_SLIDER_BACKDROP_STRENGTH_KEY,
        SETTINGS_SLIDER_BG_LIVE_MOTION_DENSITY_KEY, SETTINGS_SLIDER_BG_LIVE_MOTION_SPEED_KEY,
        SETTINGS_SLIDER_BG_OPACITY_KEY, SettingsActionDecoder, SettingsViewConfig,
        render_settings_view,
    };
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
    };
    use unbound_input::PointerButton;
    use unbound_math::Vec2;

    struct BgSliderActionState {
        store: SettingsStore,
        view_state: SettingsViewState,
        registry: SettingsRegistry,
        received_bg_events: usize,
        received_backdrop_events: usize,
    }

    struct BgSliderActionApp;

    impl Application for BgSliderActionApp {
        type State = BgSliderActionState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            let registry = SettingsRegistry::with_default_modules();
            let mut store = SettingsStore::new();
            let mut bg = store_background_settings(&store);
            bg.mode = unbound_theme::BackgroundMode::LiveMotion;
            bg.opacity = 1.0;
            bg.live_motion.density = 1.2;
            bg.live_motion.speed = 1.0;
            crate::state::store_set_background_settings(&mut store, &bg);
            crate::state::store_set_backdrop_preference(&mut store, BackdropPreference::Mica);
            crate::state::store_set_backdrop_strength(&mut store, 1.0);
            let mut view_state = SettingsViewState::new();
            view_state.active_module = SettingsModuleId::Builtin(BuiltinSettingsModule::Background);
            BgSliderActionState {
                store,
                view_state,
                registry,
                received_bg_events: 0,
                received_backdrop_events: 0,
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            let is_slider_event = match &event {
                AppEvent::Click { .. } => true,
                AppEvent::PointerDown {
                    target: Some(node),
                    button: PointerButton::Left,
                    ..
                }
                | AppEvent::DragStart {
                    node,
                    button: PointerButton::Left,
                    ..
                }
                | AppEvent::Drag { node, .. } => {
                    SettingsActionDecoder::is_draggable_control_key(*node)
                }
                _ => false,
            };
            if is_slider_event && let Some(ev) = event.action::<SettingsEvent>(ctx) {
                match &ev {
                    SettingsEvent::BackgroundChanged(_) => state.received_bg_events += 1,
                    SettingsEvent::BackdropStrengthChanged(_) => {
                        state.received_backdrop_events += 1;
                    }
                    _ => {}
                }
                crate::event::apply_event(&mut state.store, &mut state.view_state, &ev);
                return EventOutcome::stopping(DirtyFlags::ALL);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let config = SettingsViewConfig::new(Locale::ZhCn)
                .with_sidebar(false)
                .with_system_transparency(true);
            let mut hooks = NoopSettingsHooks;
            let mut vs = state.view_state.clone();
            render_settings_view(
                ui,
                0xBEEF_0001,
                &config,
                &state.store,
                &mut vs,
                &state.registry,
                &mut hooks,
            );
        }
    }

    let mut rt = AppRuntime::new(BgSliderActionApp, Vec2::new(1280.0, 1400.0));
    let _ = rt.frame(0.016);

    let drag_slider_to_ratio = |rt: &mut AppRuntime<BgSliderActionApp>, key: u64, ratio: f32| {
        let rect = rt
            .widget_rect(key)
            .unwrap_or_else(|| panic!("slider rect missing for key {key:#x}"));
        let y = rect.origin.y + rect.height() * 0.5;
        let x0 = rect.origin.x + rect.width() * 0.5;
        let x1 = rect.origin.x + rect.width() * ratio;
        let _ = rt.pointer_move(Vec2::new(x0, y));
        let _ = rt.pointer_down(Vec2::new(x0, y), PointerButton::Left);
        let _ = rt.frame(0.016);
        let _ = rt.pointer_move(Vec2::new(x1, y));
        let _ = rt.frame(0.016);
        let _ = rt.pointer_up(Vec2::new(x1, y), PointerButton::Left);
        let _ = rt.frame(0.016);
    };

    // 1. 拖动背景不透明度滑块到 ~35%，必须直接通过 slider_action 更新 store。
    drag_slider_to_ratio(&mut rt, SETTINGS_SLIDER_BG_OPACITY_KEY, 0.35);
    let opacity = store_background_settings(&rt.state().store).clamped_opacity();
    assert!(
        (opacity - 0.35).abs() < 0.12,
        "opacity slider drag must update BackgroundSettings.opacity near 0.35, got {opacity}"
    );

    // 2. 拖动画面密度滑块到 ~80%。
    drag_slider_to_ratio(&mut rt, SETTINGS_SLIDER_BG_LIVE_MOTION_DENSITY_KEY, 0.80);
    let density = store_background_settings(&rt.state().store)
        .live_motion
        .clamped_density();
    assert!(
        density > 2.0,
        "density slider drag must increase live_motion.density above 2.0, got {density}"
    );

    // 3. 拖动动效速率滑块到 ~80%。
    drag_slider_to_ratio(&mut rt, SETTINGS_SLIDER_BG_LIVE_MOTION_SPEED_KEY, 0.80);
    let speed = store_background_settings(&rt.state().store)
        .live_motion
        .clamped_speed();
    assert!(
        speed > 1.7,
        "speed slider drag must increase live_motion.speed above 1.7, got {speed}"
    );

    // 4. 拖动后景效果强度滑块到 ~40%。
    drag_slider_to_ratio(&mut rt, SETTINGS_SLIDER_BACKDROP_STRENGTH_KEY, 0.40);
    let strength = crate::state::store_effective_backdrop_strength(&rt.state().store);
    assert!(
        (strength - 0.40).abs() < 0.12,
        "backdrop strength slider drag must update store near 0.40, got {strength}"
    );

    assert!(rt.state().received_bg_events >= 3);
    assert!(rt.state().received_backdrop_events >= 1);
}

#[test]
fn navigation_guard_save_and_leave_persists_network_draft_and_clears_dirty() {
    let mut store = SettingsStore::new();
    let mut view_state = SettingsViewState {
        active_module: SettingsModuleId::Builtin(BuiltinSettingsModule::Network),
        active_modal: Some("navigation_guard".to_owned()),
        pending_navigation_guard: Some(crate::event::PendingNavigationGuard {
            target_module: SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance),
            target_subpage: None,
            has_network_draft: true,
            has_install_pending: false,
        }),
        ..Default::default()
    };
    view_state.network_draft.proxy.host = "127.0.0.1".to_owned();
    view_state.network_draft.proxy.port = 8088;
    view_state.network_draft.is_dirty = true;

    apply_event(
        &mut store,
        &mut view_state,
        &SettingsEvent::NavigationGuardSaveAndLeave,
    );

    assert_eq!(store.builtin().network.proxy_host, "127.0.0.1");
    assert_eq!(store.builtin().network.proxy_port, 8088);
    assert!(!view_state.network_draft.is_dirty);
    assert!(view_state.pending_navigation_guard.is_none());
    assert!(view_state.active_modal.is_none());
    assert_eq!(
        view_state.active_module,
        SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance)
    );
}

#[test]
fn expand_path_template_rejects_control_characters_in_url() {
    assert!(
        crate::state::expand_path_template(
            "https://mirror.example/{url}",
            "https://origin.example/a\x00b"
        )
        .is_err()
    );
    assert!(
        crate::state::expand_path_template(
            "https://mirror.example/{url}",
            "https://origin.example/a\x1bb"
        )
        .is_err()
    );
}

#[test]
fn shortcuts_import_json_rejects_oversized_payload() {
    let mut store = SettingsStore::new();
    let mut view_state = SettingsViewState::default();
    let oversized = " ".repeat(256 * 1024 + 1);
    apply_event(
        &mut store,
        &mut view_state,
        &SettingsEvent::ShortcutsImportJsonRequested(oversized),
    );
    let err = view_state
        .shortcuts_import_error
        .as_deref()
        .expect("oversized shortcuts JSON must produce an error");
    assert!(err.contains("maximum size"), "unexpected error: {err}");
}
