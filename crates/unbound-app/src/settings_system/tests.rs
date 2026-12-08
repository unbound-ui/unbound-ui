//! lang-allow: 双语设置搜索与本地化单元测试
//! 模块化设置系统核心引擎单元测试。

use unbound_icons::FluentIcon;
use unbound_math::color::Color;
use unbound_theme::{
    AccentBrand, BackgroundFit, BackgroundMode, BackgroundSettings, FontSettings, MAX_APP_ZOOM,
    MIN_APP_ZOOM, MotionSettings, ReducedMotionMode, ThemeKind, ThemePreference,
};
use unbound_widgets::{PersistKey, ScrollPersistence};

use crate::i18n::Locale;

use super::{
    AccentMode, AppearanceSettings, BackdropPreferenceKind, BuiltinSettingsModule,
    CONTENT_SCROLL_PERSIST_KEY, DEFAULT_FALLBACK_ACCENT_RGB, DisplaySettings, LocaleOption,
    MAX_RECENT_ACCENT_COLORS, NAV_SCROLL_PERSIST_KEY, SettingsEvent, SettingsItemMeta,
    SettingsModuleDescriptor, SettingsModuleId, SettingsRegistry, SettingsSearchIndex,
    SettingsState, SettingsStrings, SettingsViewState, apply_event,
};

#[test]
fn default_registry_mounts_all_five_builtin_modules_and_locales() {
    let registry = SettingsRegistry::with_default_modules();
    assert!(registry.search_enabled());
    assert_eq!(registry.modules().len(), 5);

    let ids: Vec<SettingsModuleId> = registry.modules().iter().map(|m| m.id.clone()).collect();
    assert_eq!(
        ids,
        vec![
            SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance),
            SettingsModuleId::Builtin(BuiltinSettingsModule::Background),
            SettingsModuleId::Builtin(BuiltinSettingsModule::Display),
            SettingsModuleId::Builtin(BuiltinSettingsModule::Language),
            SettingsModuleId::Builtin(BuiltinSettingsModule::Motion),
        ]
    );

    for module in registry.modules() {
        assert!(!module.items.is_empty());
        assert!(!module.title_en.is_empty());
        assert!(!module.title_zh.is_empty());
    }

    let locales = registry.locales();
    assert_eq!(locales.len(), 2);
    assert_eq!(locales[0].tag, "en-US");
    assert_eq!(locales[1].tag, "zh-CN");
}

#[test]
fn registry_supports_trimming_custom_modules_reordering_and_extra_items() {
    let mut registry = SettingsRegistry::with_default_modules();

    // 裁剪内置模块（支持按枚举与按字符串 ID）。
    registry
        .without_module(BuiltinSettingsModule::Motion)
        .without_module("background");
    assert_eq!(registry.modules().len(), 3);
    assert!(
        registry
            .find_module(&SettingsModuleId::Builtin(BuiltinSettingsModule::Motion))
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
    let custom_id = SettingsModuleId::from("shortcuts");
    let custom_desc = SettingsModuleDescriptor {
        id: custom_id.clone(),
        title_en: "Shortcuts".to_owned(),
        title_zh: "快捷键".to_owned(),
        description_en: "Customize keyboard bindings".to_owned(),
        description_zh: "自定义键盘快捷键绑定".to_owned(),
        icon: FluentIcon::Keyboard,
        items: vec![SettingsItemMeta {
            item_id: "shortcuts.keymap".to_owned(),
            module_id: custom_id.clone(),
            subpage_id: None,
            title_en: "Keymap preset".to_owned(),
            title_zh: "键位预设".to_owned(),
            description_en: "Switch between standard and studio keymaps".to_owned(),
            description_zh: "在标准与专业键位方案间切换".to_owned(),
            keywords: vec![
                "hotkey".to_owned(),
                "keymap".to_owned(),
                "快捷键".to_owned(),
            ],
        }],
    };
    registry.insert_module_at(1, custom_desc);
    assert_eq!(registry.modules()[1].id, custom_id);

    // 重排模块顺序，未列出的模块保持原相对顺序跟在后面。
    registry.reorder_modules(&[
        SettingsModuleId::Builtin(BuiltinSettingsModule::Language),
        custom_id.clone(),
    ]);
    let reordered_ids: Vec<&str> = registry.modules().iter().map(|m| m.id.id_str()).collect();
    assert_eq!(
        reordered_ids,
        vec!["language", "shortcuts", "appearance", "display"]
    );

    // 向内置模块注入额外设置行插槽并纳入全局搜索。
    registry.register_extra_items(
        BuiltinSettingsModule::Appearance,
        vec![SettingsItemMeta {
            item_id: "appearance.compact_density".to_owned(),
            module_id: SettingsModuleId::Custom("ignored_and_normalized".to_owned()),
            subpage_id: Some("density".to_owned()),
            title_en: "Compact density".to_owned(),
            title_zh: "紧凑布局密度".to_owned(),
            description_en: "Tighten padding for data-heavy panels".to_owned(),
            description_zh: "收紧数据密集型面板的内边距".to_owned(),
            keywords: vec!["compact".to_owned(), "紧凑".to_owned()],
        }],
    );

    let hits = SettingsSearchIndex::search(&registry, "compact", Locale::EnUs, 5);
    assert_eq!(hits.len(), 1);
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
    let mut state = SettingsState::default();
    assert_eq!(state.effective_theme_kind(false), ThemeKind::Light);
    assert_eq!(state.effective_theme_kind(true), ThemeKind::Dark);

    // 系统强调色回退与自定义/品牌模式解析。
    assert_eq!(
        state.resolve_accent_color(None),
        Color::from_hex(DEFAULT_FALLBACK_ACCENT_RGB)
    );
    let os_accent = Color::from_hex(0x10_7C10);
    assert_eq!(state.resolve_accent_color(Some(os_accent)), os_accent);

    apply_event(
        &mut state,
        &SettingsEvent::ThemeChanged(ThemePreference::Dark),
    );
    assert_eq!(state.effective_theme_kind(false), ThemeKind::Dark);

    apply_event(&mut state, &SettingsEvent::TransparencyChanged(false));
    assert!(!state.appearance.transparency_enabled);

    apply_event(
        &mut state,
        &SettingsEvent::BackdropChanged(BackdropPreferenceKind::Acrylic),
    );
    assert_eq!(state.appearance.backdrop, BackdropPreferenceKind::Acrylic);

    apply_event(
        &mut state,
        &SettingsEvent::ShowAccentOnTitleBarChanged(true),
    );
    assert!(state.appearance.show_accent_on_title_bar);

    // 品牌强调色解析。
    apply_event(
        &mut state,
        &SettingsEvent::AccentModeChanged(AccentMode::Brand(AccentBrand::Emerald)),
    );
    assert_eq!(
        state.resolve_accent_color(Some(os_accent)),
        AccentBrand::Emerald.light_ramp().0
    );

    // 自定义强调色写入并自动记录最近 6 色（去重前置 + 截断）。
    for idx in 0..8u32 {
        let rgb = 0x10_0000 + idx;
        apply_event(
            &mut state,
            &SettingsEvent::AccentModeChanged(AccentMode::Custom(rgb)),
        );
    }
    assert_eq!(
        state.appearance.recent_accent_colors.len(),
        MAX_RECENT_ACCENT_COLORS
    );
    assert_eq!(state.appearance.recent_accent_colors[0], 0x10_0007);
    assert_eq!(state.resolve_accent_color(None), Color::from_hex(0x10_0007));

    // 重复色应提至首位且不增加数量。
    state.appearance.push_recent_accent(0xFF10_0004);
    assert_eq!(
        state.appearance.recent_accent_colors.len(),
        MAX_RECENT_ACCENT_COLORS
    );
    assert_eq!(state.appearance.recent_accent_colors[0], 0x10_0004);

    // UI 缩放夹紧（0.5..=3.0）与非有限值兜底。
    apply_event(&mut state, &SettingsEvent::UiScaleChanged(9.5));
    assert!((state.display.clamped_ui_scale() - MAX_APP_ZOOM).abs() < 1e-6);
    assert!((state.display.clamped_ui_scale() - 3.0).abs() < 1e-6);
    apply_event(&mut state, &SettingsEvent::UiScaleChanged(0.25));
    assert!((state.display.clamped_ui_scale() - MIN_APP_ZOOM).abs() < 1e-6);
    assert!((state.display.clamped_ui_scale() - 0.5).abs() < 1e-6);
    apply_event(&mut state, &SettingsEvent::UiScaleChanged(0.5));
    assert!((state.display.clamped_ui_scale() - 0.5).abs() < 1e-6);
    apply_event(&mut state, &SettingsEvent::UiScaleChanged(2.5));
    assert!((state.display.clamped_ui_scale() - 2.5).abs() < 1e-6);
    apply_event(&mut state, &SettingsEvent::UiScaleChanged(3.0));
    assert!((state.display.clamped_ui_scale() - 3.0).abs() < 1e-6);
    apply_event(&mut state, &SettingsEvent::UiScaleChanged(f32::NAN));
    assert!((state.display.clamped_ui_scale() - 1.0).abs() < 1e-6);

    // 语言与动效事件归约。
    apply_event(
        &mut state,
        &SettingsEvent::LocaleChanged("zh-CN".to_owned()),
    );
    assert_eq!(state.language.locale_tag, "zh-CN");
    apply_event(&mut state, &SettingsEvent::LocaleChanged("   ".to_owned()));
    assert_eq!(state.language.locale_tag, "zh-CN");

    let custom_motion = MotionSettings {
        animation_speed: 1.5,
        reduced_motion: ReducedMotionMode::AlwaysOff,
        smooth_scrolling: false,
    };
    apply_event(
        &mut state,
        &SettingsEvent::MotionChanged(custom_motion.clone()),
    );
    assert_eq!(state.motion, custom_motion);

    // 单模块重置只影响目标模块。
    apply_event(
        &mut state,
        &SettingsEvent::ResetRequested(Some(BuiltinSettingsModule::Appearance)),
    );
    assert_eq!(state.appearance, AppearanceSettings::default());
    assert_eq!(state.language.locale_tag, "zh-CN");
    assert_eq!(state.motion, custom_motion);

    // 全量重置恢复出厂默认。
    apply_event(&mut state, &SettingsEvent::ResetRequested(None));
    assert_eq!(state, SettingsState::default());
}

#[test]
fn settings_state_round_trips_json_across_all_accent_modes() {
    let state = SettingsState {
        appearance: AppearanceSettings {
            theme: ThemePreference::HighContrast,
            transparency_enabled: false,
            accent_mode: AccentMode::Brand(AccentBrand::Violet),
            recent_accent_colors: vec![0x00_78D4, 0xE8_1123],
            backdrop: BackdropPreferenceKind::Tabbed,
            show_accent_on_title_bar: true,
        },
        background: BackgroundSettings {
            mode: BackgroundMode::Picture,
            picture_path: Some("wallpapers/sunset.png".to_owned()),
            recent_pictures: vec!["wallpapers/sunset.png".to_owned()],
            solid_color: 0x1F_3A5F,
            slideshow_folder: Some("wallpapers".to_owned()),
            slideshow_interval_secs: 900,
            slideshow_shuffle: true,
            fit: BackgroundFit::Fit,
            opacity: 0.9,
            scrim_strength: 0.65,
        },
        display: DisplaySettings {
            ui_scale: 1.25,
            font: FontSettings {
                ui_font_family: Some("Segoe UI Variable".to_owned()),
                mono_font_family: Some("Cascadia Code".to_owned()),
                font_scale: 1.1,
            },
        },
        language: super::LanguageSettings {
            locale_tag: "ja-JP".to_owned(),
        },
        motion: MotionSettings {
            animation_speed: 0.75,
            reduced_motion: ReducedMotionMode::AlwaysOn,
            smooth_scrolling: false,
        },
    };

    let json = match serde_json::to_string(&state) {
        Ok(text) => text,
        Err(err) => panic!("failed to serialize SettingsState: {err}"),
    };
    let decoded: SettingsState = match serde_json::from_str(&json) {
        Ok(value) => value,
        Err(err) => panic!("failed to deserialize SettingsState: {err}"),
    };
    assert_eq!(decoded, state);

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
        ScrollPersistence::Persist(PersistKey::new(CONTENT_SCROLL_PERSIST_KEY))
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
    use crate::settings::select_option_key;

    let state = SettingsState::default();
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
        Some(SettingsEvent::BackdropChanged(
            BackdropPreferenceKind::Tabbed
        ))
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
        select_option_key(SETTINGS_SELECT_ANIM_SPEED_KEY, 4),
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
fn apply_settings_to_context_syncs_backdrop_scale_and_motion() {
    let mut state = SettingsState::default();
    state.appearance.theme = ThemePreference::Light;
    state.appearance.backdrop = BackdropPreferenceKind::Tabbed;
    state.appearance.transparency_enabled = true;
    state.display.ui_scale = 1.25;
    state.motion.animation_speed = 1.5;
    state.motion.smooth_scrolling = false;

    let mut ctx = crate::AppContext::new(unbound_math::Vec2::new(1280.0, 800.0));
    super::event::apply_settings_to_context(&state, &mut ctx, true, None);
    assert_eq!(ctx.theme, unbound_theme::ThemeKind::Light);
    assert!(!ctx.follow_system_theme);
    assert_eq!(
        ctx.backdrop(),
        Some(unbound_platform::WindowBackdropMaterial::Tabbed)
    );
    assert!((ctx.ui_scale - 1.25).abs() < 1e-4);
    assert!((ctx.motion_policy().speed_scale - 1.5).abs() < 1e-4);
    assert!(!ctx.smooth_scrolling());

    // 关闭透明效果时，窗口后景自动切为 None。
    state.appearance.transparency_enabled = false;
    super::event::apply_settings_to_context(&state, &mut ctx, true, None);
    assert_eq!(
        ctx.backdrop(),
        Some(unbound_platform::WindowBackdropMaterial::None)
    );
}

#[test]
fn settings_expander_anim_state_interpolates_and_respects_reduced_motion() {
    let mut anim = crate::settings::SettingsExpanderAnimState::new(false);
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
