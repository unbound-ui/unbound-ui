use unbound_theme::{
    AccentBrand, BackgroundFit, BackgroundMode, ReducedMotionMode, ThemePreference,
    WIN11_ACCENT_PALETTE, WIN11_SOLID_BACKGROUND_PALETTE,
};

use super::{
    KIND_ACCENT_BRAND, KIND_ACCENT_HEX_APPLY, KIND_ACCENT_PALETTE, KIND_ANIM_SPEED_PRESET,
    KIND_BACKDROP, KIND_BG_FIT, KIND_BG_MODE, KIND_BG_SOLID_PALETTE, KIND_LOCALE_SELECT,
    KIND_NAV_MODULE, KIND_REDUCED_MOTION, KIND_RESET_MODULE, KIND_SEARCH_HIT, KIND_SURFACE_STYLE,
    KIND_THEME_PREF, KIND_UI_SCALE_PRESET, SETTINGS_ACCENT_COLOR_PICKER_KEY, SettingsActionDecoder,
    decode_action_key, encode_action_key, format_hex_rgb, parse_hex_rgb,
};
use unbound_app::i18n::Locale;
use unbound_theme::SurfaceStyle;

use crate::{
    AccentMode, BackdropPreference, BuiltinSettingsModule, SettingsEvent, SettingsModuleId,
    SettingsRegistry, SettingsStore, SettingsStrings, SettingsViewConfig, SettingsViewState,
    apply_event, store_background_settings, store_set_background_settings, store_theme_preference,
};

#[test]
fn action_key_round_trips_and_rejects_foreign_keys() {
    let key = encode_action_key(KIND_THEME_PREF, 2);
    assert_eq!(decode_action_key(key), Some((KIND_THEME_PREF, 2)));
    assert_eq!(decode_action_key(0x1234_5678), None);
}

#[test]
fn hex_rgb_parser_accepts_full_and_short_forms() {
    assert_eq!(parse_hex_rgb("#0078D4"), Some(0x00_78D4));
    assert_eq!(parse_hex_rgb("0x202020"), Some(0x20_2020));
    assert_eq!(parse_hex_rgb("#abc"), Some(0xAA_BBCC));
    assert_eq!(parse_hex_rgb("not-a-color"), None);
    assert_eq!(format_hex_rgb(0x00_78D4), "#0078D4");
}

#[test]
fn decoder_maps_core_actions_into_typed_settings_events() {
    let mut state = SettingsStore::default();
    let mut view_state = SettingsViewState::new();
    let registry = SettingsRegistry::with_default_modules();

    // 切换主题。
    let ev = SettingsActionDecoder::decode(
        encode_action_key(KIND_THEME_PREF, 2),
        &state,
        &mut view_state,
        &registry,
    );
    assert_eq!(ev, Some(SettingsEvent::ThemeChanged(ThemePreference::Dark)));
    if let Some(ev) = ev {
        apply_event(&mut state, &mut view_state, &ev);
    }
    assert_eq!(store_theme_preference(&state), ThemePreference::Dark);

    // 表面材质与后景材质。
    let ev = SettingsActionDecoder::decode(
        encode_action_key(KIND_SURFACE_STYLE, 3),
        &state,
        &mut view_state,
        &registry,
    );
    assert_eq!(
        ev,
        Some(SettingsEvent::SurfaceStyleChanged(SurfaceStyle::Flat))
    );
    let ev = SettingsActionDecoder::decode(
        encode_action_key(KIND_BACKDROP, 2),
        &state,
        &mut view_state,
        &registry,
    );
    assert_eq!(
        ev,
        Some(SettingsEvent::BackdropChanged(BackdropPreference::Acrylic))
    );

    // 强调色品牌预设、48 色色板与自定义 Hex。
    let ev = SettingsActionDecoder::decode(
        encode_action_key(KIND_ACCENT_BRAND, 1),
        &state,
        &mut view_state,
        &registry,
    );
    assert_eq!(
        ev,
        Some(SettingsEvent::AccentModeChanged(AccentMode::Brand(
            AccentBrand::Indigo
        )))
    );
    let ev = SettingsActionDecoder::decode(
        encode_action_key(KIND_ACCENT_PALETTE, 0),
        &state,
        &mut view_state,
        &registry,
    );
    assert_eq!(
        ev,
        Some(SettingsEvent::AccentModeChanged(AccentMode::Custom(
            WIN11_ACCENT_PALETTE[0]
        )))
    );
    view_state.hex_input = "#112233".to_owned();
    let ev = SettingsActionDecoder::decode(
        encode_action_key(KIND_ACCENT_HEX_APPLY, 0),
        &state,
        &mut view_state,
        &registry,
    );
    assert_eq!(
        ev,
        Some(SettingsEvent::AccentModeChanged(AccentMode::Custom(
            0x11_2233
        )))
    );
    let ev_picker = SettingsActionDecoder::decode(
        SETTINGS_ACCENT_COLOR_PICKER_KEY,
        &state,
        &mut view_state,
        &registry,
    );
    assert_eq!(
        ev_picker,
        Some(SettingsEvent::AccentModeChanged(AccentMode::Custom(
            0x11_2233
        )))
    );
    assert_eq!(
        SettingsStrings::for_locale(Locale::EnUs).action_apply,
        "Apply"
    );
    assert_ne!(
        SettingsStrings::for_locale(Locale::ZhCn).action_apply,
        "Apply"
    );

    // 背景模式、24 色纯色与契合方式。
    let ev = SettingsActionDecoder::decode(
        encode_action_key(KIND_BG_MODE, 2),
        &state,
        &mut view_state,
        &registry,
    );
    assert!(matches!(
        ev,
        Some(SettingsEvent::BackgroundChanged(ref bg)) if bg.mode == BackgroundMode::SolidColor
    ));
    let ev = SettingsActionDecoder::decode(
        encode_action_key(KIND_BG_SOLID_PALETTE, 2),
        &state,
        &mut view_state,
        &registry,
    );
    assert!(matches!(
        ev,
        Some(SettingsEvent::BackgroundChanged(ref bg))
            if bg.solid_color == WIN11_SOLID_BACKGROUND_PALETTE[2]
    ));
    let ev = SettingsActionDecoder::decode(
        encode_action_key(KIND_BG_FIT, 1),
        &state,
        &mut view_state,
        &registry,
    );
    assert!(matches!(
        ev,
        Some(SettingsEvent::BackgroundChanged(ref bg)) if bg.fit == BackgroundFit::Fit
    ));

    // 缩放、语言、动效与重置。
    assert_eq!(
        SettingsActionDecoder::decode(
            encode_action_key(KIND_UI_SCALE_PRESET, 2),
            &state,
            &mut view_state,
            &registry,
        ),
        Some(SettingsEvent::UiScaleChanged(1.5))
    );
    assert_eq!(
        SettingsActionDecoder::decode(
            encode_action_key(KIND_LOCALE_SELECT, 0),
            &state,
            &mut view_state,
            &registry,
        ),
        Some(SettingsEvent::LocaleChanged(
            unbound_app::i18n::AUTO_LOCALE_TAG.to_owned()
        ))
    );
    assert_eq!(
        SettingsActionDecoder::decode(
            encode_action_key(KIND_LOCALE_SELECT, 2),
            &state,
            &mut view_state,
            &registry,
        ),
        Some(SettingsEvent::LocaleChanged("zh-CN".to_owned()))
    );
    assert!(matches!(
        SettingsActionDecoder::decode(
            encode_action_key(KIND_ANIM_SPEED_PRESET, 0),
            &state,
            &mut view_state,
            &registry,
        ),
        Some(SettingsEvent::MotionChanged(ref m)) if (m.animation_speed - 0.5).abs() < 1e-6
    ));
    assert!(matches!(
        SettingsActionDecoder::decode(
            encode_action_key(KIND_REDUCED_MOTION, 1),
            &state,
            &mut view_state,
            &registry,
        ),
        Some(SettingsEvent::MotionChanged(ref m))
            if m.reduced_motion == ReducedMotionMode::AlwaysOn
    ));
    assert_eq!(
        SettingsActionDecoder::decode(
            encode_action_key(KIND_RESET_MODULE, 0),
            &state,
            &mut view_state,
            &registry,
        ),
        Some(SettingsEvent::ResetRequested(Some(
            BuiltinSettingsModule::Appearance
        )))
    );

    // 模块导航与搜索命中跳转。
    let ev = SettingsActionDecoder::decode(
        encode_action_key(KIND_NAV_MODULE, 3),
        &state,
        &mut view_state,
        &registry,
    );
    assert_eq!(
        ev,
        Some(SettingsEvent::ModuleNavigated {
            module_id: SettingsModuleId::Builtin(BuiltinSettingsModule::Language),
            subpage_id: None,
        })
    );
    view_state.search_query = "mica".to_owned();
    let ev = SettingsActionDecoder::decode(
        encode_action_key(KIND_SEARCH_HIT, 0),
        &state,
        &mut view_state,
        &registry,
    );
    assert_eq!(
        ev,
        Some(SettingsEvent::ModuleNavigated {
            module_id: SettingsModuleId::Builtin(BuiltinSettingsModule::Background),
            subpage_id: None,
        })
    );
    assert_eq!(
        view_state.highlighted_item_id.as_deref(),
        Some("appearance.backdrop")
    );
}

#[test]
fn builtin_settings_modules_use_semantic_containers_and_update_hero_template() {
    use crate::{NoopSettingsHooks, SettingsViewConfig, UpdatePhaseState};
    use unbound_abi::Dim;
    use unbound_app::{AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome};
    use unbound_math::Vec2;

    const ROOT_KEY: u64 = 0x9200_0001;

    struct BuiltinSettingsTestApp {
        module: BuiltinSettingsModule,
        checking: bool,
    }
    impl Application for BuiltinSettingsTestApp {
        type State = (SettingsStore, SettingsViewState, SettingsRegistry);
        fn init(&mut self, _: &mut AppContext) -> Self::State {
            let state = SettingsStore::default();
            let mut vs = SettingsViewState::new();
            if self.checking {
                vs.updates_runtime.phase = UpdatePhaseState::Checking;
            }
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
            super::render_settings_view(
                ui, ROOT_KEY, &cfg, &state.0, &mut vs, &state.2, &mut hooks,
            );
        }
    }

    // 1. Appearance: SettingsCardGroup (3px gap) + 69px standard card
    let mut rt = AppRuntime::new(
        BuiltinSettingsTestApp {
            module: BuiltinSettingsModule::Appearance,
            checking: false,
        },
        Vec2::new(1280.0, 900.0),
    );
    let _ = rt.frame(0.0);
    let mod_key = unbound_app::mix_key(ROOT_KEY, 0xa99e_a200);
    let group_node = rt
        .world()
        .get(
            rt.world()
                .find_key(unbound_app::mix_key(mod_key, 0x10))
                .unwrap(),
        )
        .unwrap();
    assert_eq!(group_node.desc.gap_row, 3.0);
    let surface_row = rt
        .world()
        .get(
            rt.world()
                .find_key(unbound_app::mix_key(
                    unbound_app::mix_key(mod_key, 0x102),
                    0xca2d_0001,
                ))
                .unwrap(),
        )
        .unwrap();
    assert_eq!(surface_row.desc.min_height, Dim::px(69.0));

    // 2. Updates: SettingsUpdateHero (96×96 icon + 14px bottom gap) + Checking 态 293×3px 进度条与零跳动
    let mut rt_upd = AppRuntime::new(
        BuiltinSettingsTestApp {
            module: BuiltinSettingsModule::Updates,
            checking: false,
        },
        Vec2::new(1280.0, 900.0),
    );
    let _ = rt_upd.frame(0.0);
    let upd_mod = unbound_app::mix_key(ROOT_KEY, 0x09da_7e00);
    let hero_key = unbound_app::mix_key(upd_mod, 0x10);
    let idle_hero_rect = rt_upd.widget_rect(hero_key).unwrap();
    let idle_btn_rect = rt_upd
        .widget_rect(encode_action_key(super::KIND_UPDATE_CHECK, 0))
        .unwrap();

    rt_upd.state_mut().1.updates_runtime.phase = UpdatePhaseState::Checking;
    rt_upd.request_full_rebuild();
    let _ = rt_upd.frame(0.016);
    let checking_hero_rect = rt_upd.widget_rect(hero_key).unwrap();
    let checking_btn_rect = rt_upd
        .widget_rect(encode_action_key(super::KIND_UPDATE_CHECK, 0))
        .unwrap();
    assert_eq!(idle_hero_rect.size, checking_hero_rect.size);
    assert_eq!(idle_btn_rect, checking_btn_rect);

    // Win11 更新页节奏：Hero 底距 14px → 「更多选项」分节标题（8px 下距 + 3px 同节卡距）→ 32px 跨节距 → 本地包折叠卡。
    let hero_row_rect = rt_upd
        .widget_rect(unbound_app::mix_key(hero_key, 0x4e20_0001))
        .unwrap();
    let more_sec_key = unbound_app::mix_key(upd_mod, 0x40);
    let more_sec_rect = rt_upd.widget_rect(more_sec_key).unwrap();
    assert!(
        (more_sec_rect.origin.y - hero_row_rect.max().y - 14.0).abs() < 0.5,
        "Hero row bottom to More options section top must be 14px: hero_row={hero_row_rect:?}, more_sec={more_sec_rect:?}"
    );
    let more_sec_node = rt_upd
        .world()
        .get(rt_upd.world().find_key(more_sec_key).unwrap())
        .unwrap();
    assert_eq!(more_sec_node.desc.gap_row, 8.0);
    let offline_group_rect = rt_upd
        .widget_rect(unbound_app::mix_key(upd_mod, 0x28))
        .unwrap();
    assert!(
        (offline_group_rect.origin.y - more_sec_rect.max().y - 32.0).abs() < 0.5,
        "More options section bottom to offline/manual expander group top must be 32px: more_sec={more_sec_rect:?}, offline={offline_group_rect:?}"
    );

    // 更新偏好自动检查开关卡最小高 70px
    let auto_check_row = rt_upd
        .world()
        .get(
            rt_upd
                .world()
                .find_key(unbound_app::mix_key(
                    unbound_app::mix_key(upd_mod, 0x42),
                    0xca2d_0001,
                ))
                .unwrap(),
        )
        .unwrap();
    assert_eq!(auto_check_row.desc.min_height, Dim::px(70.0));
}

#[test]
fn updates_and_network_views_render_progress_card_infobar_manual_links_and_local_package() {
    use crate::{
        NoopSettingsHooks, SettingsViewConfig, UpdateDeltaSummary, UpdateDownloadLinks,
        UpdatePhaseState, UpdateVerificationLevel,
    };
    use unbound_app::{AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome};
    use unbound_math::Vec2;

    const ROOT_KEY: u64 = 0x9200_0099;

    struct UpdatesUiTestApp {
        module: BuiltinSettingsModule,
    }
    impl Application for UpdatesUiTestApp {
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
            super::render_settings_view(
                ui, ROOT_KEY, &cfg, &state.0, &mut vs, &state.2, &mut hooks,
            );
        }
    }

    let mut rt = AppRuntime::new(
        UpdatesUiTestApp {
            module: BuiltinSettingsModule::Updates,
        },
        Vec2::new(1280.0, 900.0),
    );
    let upd_mod = unbound_app::mix_key(ROOT_KEY, 0x09da_7e00);

    // 1. Downloading: Pause primary + Cancel secondary + standalone progress card + local package picker.
    rt.state_mut().1.updates_runtime.active_delta = Some(UpdateDeltaSummary {
        download_bytes: 12_000_000,
        full_package_bytes: 60_000_000,
        skipped_components: 10,
        is_incremental: true,
    });
    rt.state_mut().1.updates_runtime.phase = UpdatePhaseState::Downloading {
        target_version: "2.0.0".to_owned(),
        downloaded_bytes: 6_000_000,
        total_bytes: Some(12_000_000),
        bytes_per_sec: 1_500_000,
        progress_percent: Some(50),
        stage_detail: "Downloading delta package".to_owned(),
        active_mirror_name: Some("Mirror A".to_owned()),
        active_source_count: Some(3),
    };
    rt.request_full_rebuild();
    let _ = rt.frame(0.0);
    assert!(
        rt.widget_rect(encode_action_key(super::KIND_UPDATE_PAUSE, 0))
            .is_some()
    );
    assert!(
        rt.widget_rect(encode_action_key(super::KIND_UPDATE_CANCEL, 0))
            .is_some()
    );
    assert!(
        rt.widget_rect(unbound_app::mix_key(upd_mod, 0x18))
            .is_some()
    );
    // 「从本地安装包更新」默认折叠：仅显示 SettingsExpander 头卡，内部控件隐藏。
    assert!(
        rt.widget_rect(super::SETTINGS_EXPANDER_LOCAL_PACKAGE_KEY)
            .is_some()
    );
    assert!(
        rt.widget_rect(super::SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY)
            .is_none()
    );

    // 展开「从本地安装包更新」后渲染路径选择器、SHA-256 输入框与 ButtonSize::Md（32px）主按钮。
    rt.state_mut().1.updates_runtime.local_package_expanded = true;
    rt.request_full_rebuild();
    let _ = rt.frame(0.008);
    assert!(
        rt.widget_rect(super::SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY)
            .is_some()
    );
    assert!(
        rt.widget_rect(super::SETTINGS_UPDATE_LOCAL_SHA256_INPUT_KEY)
            .is_some()
    );
    let install_btn_rect = rt
        .widget_rect(encode_action_key(
            super::KIND_UPDATE_INSTALL_LOCAL_PACKAGE,
            0,
        ))
        .expect("local package verify & install button rect");
    assert_eq!(
        install_btn_rect.size.y,
        unbound_widgets::ButtonSize::Md.height()
    );

    // 2. Paused: Resume primary + Cancel secondary + standalone progress card.
    rt.state_mut().1.updates_runtime.phase = UpdatePhaseState::Paused {
        target_version: "2.0.0".to_owned(),
        downloaded_bytes: 6_000_000,
        total_bytes: Some(12_000_000),
        progress_percent: Some(50),
        active_mirror_name: Some("Mirror A".to_owned()),
    };
    rt.request_full_rebuild();
    let _ = rt.frame(0.016);
    assert!(
        rt.widget_rect(encode_action_key(super::KIND_UPDATE_RESUME, 0))
            .is_some()
    );
    assert!(
        rt.widget_rect(encode_action_key(super::KIND_UPDATE_CANCEL, 0))
            .is_some()
    );
    assert!(
        rt.widget_rect(unbound_app::mix_key(upd_mod, 0x18))
            .is_some()
    );

    // 3. Failed (can_resume = true): Resume primary + Retry check secondary + AlertDesc InfoBar + auto-expanded manual download.
    rt.state_mut().1.updates_runtime.download_links = UpdateDownloadLinks {
        mirror_url: Some("https://mirror.example/app.zip".to_owned()),
        direct_url: Some("https://github.com/org/repo/releases/download/v2.0.0/app.zip".to_owned()),
        release_page_url: Some("https://github.com/org/repo/releases/tag/v2.0.0".to_owned()),
    };
    rt.state_mut().1.updates_runtime.phase = UpdatePhaseState::Failed {
        summary: "Download failed".to_owned(),
        diagnostic_detail: Some("HTTP 502".to_owned()),
        is_network_related: true,
        can_resume: true,
        retry_count: 3,
        active_mirror_name: Some("Mirror A".to_owned()),
    };
    rt.request_full_rebuild();
    let _ = rt.frame(0.032);
    assert!(
        rt.widget_rect(encode_action_key(super::KIND_UPDATE_RESUME, 0))
            .is_some()
    );
    assert!(
        rt.widget_rect(encode_action_key(super::KIND_UPDATE_CHECK, 0))
            .is_some()
    );
    assert!(
        rt.widget_rect(unbound_app::mix_key(upd_mod, 0x1C))
            .is_some()
    );
    let open_net_rect = rt
        .widget_rect(encode_action_key(super::KIND_UPDATE_OPEN_NETWORK, 0))
        .expect("failed network settings button rect");
    assert_eq!(
        open_net_rect.size.y,
        unbound_widgets::ButtonSize::Md.height()
    );
    let failed_alert_rect = rt
        .widget_rect(unbound_app::mix_key(upd_mod, 0x1C))
        .expect("failed alert rect");
    let failed_net_card_rect = rt
        .widget_rect(unbound_app::mix_key(upd_mod, 0x1E))
        .expect("failed network settings card rect");
    assert!(
        (failed_net_card_rect.origin.y - failed_alert_rect.max().y - 3.0).abs() < 0.5,
        "Failed AlertDesc and network settings card must be stacked with 3px gap"
    );
    assert!(
        rt.widget_rect(super::SETTINGS_EXPANDER_MANUAL_DOWNLOAD_KEY)
            .is_some()
    );
    assert!(
        rt.widget_rect(encode_action_key(super::KIND_UPDATE_COPY_LINK, 0))
            .is_some()
    );
    assert!(
        rt.widget_rect(encode_action_key(super::KIND_UPDATE_OPEN_LINK, 2))
            .is_some()
    );

    // 4. ReadyToRestart + LocalUnverified renders warning AlertDesc.
    rt.state_mut().1.updates_runtime.staged_verification_level =
        UpdateVerificationLevel::LocalUnverified;
    rt.state_mut().1.updates_runtime.phase = UpdatePhaseState::ReadyToRestart {
        target_version: "2.0.0".to_owned(),
        requires_elevation: false,
    };
    rt.request_full_rebuild();
    let _ = rt.frame(0.048);
    assert!(
        rt.widget_rect(unbound_app::mix_key(upd_mod, 0x17))
            .is_some()
    );

    // 4b. ManagedReadOnly 权限形态下，auto_download 与 apply_on_exit 开关禁用并显示受管说明，不绑定点击动作。
    let k_auto_dl = encode_action_key(super::KIND_UPDATE_AUTO_DOWNLOAD, 0);
    let k_apply_exit = encode_action_key(super::KIND_UPDATE_APPLY_ON_EXIT, 0);
    assert!(
        rt.widget_rect(k_auto_dl).is_some(),
        "Updates page must render auto_download switch"
    );
    assert!(
        rt.widget_rect(k_apply_exit).is_some(),
        "Updates page must render apply_on_exit switch"
    );
    rt.state_mut().1.updates_runtime.install_capability =
        crate::UpdateInstallCapability::ManagedReadOnly;
    rt.state_mut().1.updates_runtime.phase = UpdatePhaseState::Idle;
    rt.request_full_rebuild();
    let _ = rt.frame(0.064);
    assert!(rt.widget_rect(k_auto_dl).is_some());
    assert!(rt.widget_rect(k_apply_exit).is_some());
    let ro_strings = crate::SettingsStrings::for_locale(unbound_app::i18n::Locale::EnUs);
    assert!(
        rt.semantics()
            .contains_text(ro_strings.updates_readonly_hint),
        "ManagedReadOnly must surface updates_readonly_hint in semantics"
    );
    assert!(
        rt.semantics()
            .contains_text(ro_strings.updates_auto_download_label),
        "Updates page must surface updates_auto_download_label in semantics"
    );

    // 5. Network module renders Restore built-in presets button.
    let mut rt_net = AppRuntime::new(
        UpdatesUiTestApp {
            module: BuiltinSettingsModule::Network,
        },
        Vec2::new(1280.0, 900.0),
    );
    let _ = rt_net.frame(0.0);
    assert!(
        rt_net
            .widget_rect(encode_action_key(
                super::KIND_NETWORK_RESTORE_BUILTIN_MIRRORS,
                0
            ))
            .is_some()
    );
}

#[test]
fn build_preview_card_passes_real_mode_backdrop_and_blur_without_solid_color_spoof() {
    let mut state = SettingsStore::default();
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::BackgroundChanged(unbound_theme::BackgroundSettings {
            mode: BackgroundMode::None,
            solid_color: 0xFF_00AA,
            ..unbound_theme::BackgroundSettings::default()
        }),
    );
    apply_event(
        &mut state,
        &mut SettingsViewState::default(),
        &SettingsEvent::BackdropChanged(BackdropPreference::None),
    );

    let config = super::SettingsViewConfig::default();

    let desc = super::builtin_pages::build_preview_card(&config, &state);
    assert_eq!(desc.background_mode, BackgroundMode::None);
    assert_eq!(desc.backdrop_kind, BackdropPreference::None);
    assert_eq!(desc.blur_strength, 0.0);

    let mut bg2 = store_background_settings(&state);
    bg2.mode = BackgroundMode::Slideshow;
    bg2.blur_strength = 0.75;
    store_set_background_settings(&mut state, &bg2);
    let media_desc = super::builtin_pages::build_preview_card(&config, &state);
    assert_eq!(media_desc.background_mode, BackgroundMode::Slideshow);
    assert!((media_desc.blur_strength - 0.75).abs() < 1e-6);
}

#[test]
fn mirror_rules_render_as_compound_settings_expanders_with_zero_overlap_across_viewports() {
    use crate::state::{MirrorProbeStatus, MirrorRewriteMode, MirrorRuleView};
    use unbound_abi::Dim;
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
    };
    use unbound_math::Vec2;

    struct NetworkMirrorTestApp;
    impl Application for NetworkMirrorTestApp {
        type State = (SettingsStore, SettingsViewState, SettingsRegistry);
        fn init(&mut self, _: &mut AppContext) -> Self::State {
            let state = SettingsStore::default();
            let mut vs = SettingsViewState::new();
            vs.network_draft.mirror_rules = vec![
                MirrorRuleView {
                    id: "builtin-gh-proxy".to_owned(),
                    name: "GitHub Public Mirror Acceleration Rule With Very Long Title For Narrow Layout Verification".to_owned(),
                    enabled: true,
                    source_hosts: vec![
                        "github.com".to_owned(),
                        "raw.githubusercontent.com".to_owned(),
                        "objects.githubusercontent.com".to_owned(),
                    ],
                    mode: MirrorRewriteMode::PrefixWrap,
                    target: "https://mirror-primary.example.invalid/proxy/".to_owned(),
                    priority: 10,
                    bypass_proxy: true,
                    fallback_to_origin: true,
                    builtin: true,
                    probe_status: MirrorProbeStatus::Failed {
                        reason: "HTTP 502 Bad Gateway upstream timeout after 15000ms".to_owned(),
                    },
                },
                MirrorRuleView {
                    id: "custom-mirror-2".to_owned(),
                    name: "Secondary Mirror".to_owned(),
                    enabled: false,
                    source_hosts: vec!["github.com".to_owned()],
                    mode: MirrorRewriteMode::HostReplace,
                    target: "https://mirror-secondary.example.invalid".to_owned(),
                    priority: 20,
                    bypass_proxy: false,
                    fallback_to_origin: true,
                    builtin: false,
                    probe_status: MirrorProbeStatus::Reachable { latency_ms: 145 },
                },
            ];
            vs.active_module = SettingsModuleId::Builtin(BuiltinSettingsModule::Network);
            vs.expanded_sections.insert("network.mirrors".to_owned());
            let registry = SettingsRegistry::with_default_modules();
            (state, vs, registry)
        }
        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }
        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let mut hooks = super::NoopSettingsHooks;
            let mut vs = state.1.clone();
            super::render_settings_view(
                ui,
                0x9500_0001,
                &super::SettingsViewConfig::default(),
                &state.0,
                &mut vs,
                &state.2,
                &mut hooks,
            );
        }
    }

    let mod_key = unbound_app::mix_key(0x9500_0001, 0x0e70_0100);
    let stable_id0 = super::mirror_rule_key_hash("builtin-gh-proxy");
    let row0_key = unbound_app::mix_key(mod_key, 0x400 + (stable_id0 & 0xFFFF_FFFF));
    let exp0_key = super::settings_mirror_rule_expander_key_for_id("builtin-gh-proxy");
    let exp1_key = super::settings_mirror_rule_expander_key_for_id("custom-mirror-2");

    for viewport in [
        Vec2::new(420.0, 720.0),
        Vec2::new(560.0, 720.0),
        Vec2::new(900.0, 720.0),
        Vec2::new(1920.0, 1080.0),
    ] {
        let mut rt = AppRuntime::new(NetworkMirrorTestApp, viewport);
        let _ = rt.frame(0.0);

        // 1. 折叠态：头卡存在、核心内联控件（徽标 + 测速 + 启用开关）存在且与文本列零重叠，子行未渲染。
        let hdr0_node = rt
            .world()
            .get(rt.world().find_key(exp0_key).unwrap())
            .unwrap();
        assert_eq!(hdr0_node.desc.min_height, Dim::px(68.0));
        let hdr0_rect = rt.widget_rect(exp0_key).unwrap();
        let text_col_rect = rt
            .widget_rect(unbound_app::mix_key(exp0_key, 0x5E77_0003))
            .unwrap();
        let right_box_rect = rt
            .widget_rect(unbound_app::mix_key(exp0_key, 0x5E77_0006))
            .unwrap();
        assert!(
            text_col_rect.origin.x + text_col_rect.size.x <= right_box_rect.origin.x + 0.5,
            "viewport {:?}: expander header text_col right ({}) must not overlap right controls left ({})",
            viewport,
            text_col_rect.origin.x + text_col_rect.size.x,
            right_box_rect.origin.x
        );
        let probe_rect = rt
            .widget_rect(encode_action_key(super::KIND_MIRROR_PROBE_ONE, 0))
            .expect("mirror probe button must exist in header");
        let switch_rect = rt
            .widget_rect(encode_action_key(super::KIND_MIRROR_TOGGLE_ENABLED, 0))
            .expect("mirror enabled switch must exist in header");
        assert!(
            probe_rect.origin.x + probe_rect.size.x <= switch_rect.origin.x + 0.5,
            "viewport {:?}: probe button right ({}) must not overlap switch left ({})",
            viewport,
            probe_rect.origin.x + probe_rect.size.x,
            switch_rect.origin.x
        );
        // 头卡核心控件（测速按钮 + 启用开关）须在卡片边界内且与文本列零重叠（水平并排或窄窗折行）。
        for (label, ctrl_rect) in [("probe", probe_rect), ("switch", switch_rect)] {
            let no_horiz_overlap =
                text_col_rect.origin.x + text_col_rect.size.x <= ctrl_rect.origin.x + 0.5;
            let no_vert_overlap =
                text_col_rect.origin.y + text_col_rect.size.y <= ctrl_rect.origin.y + 0.5;
            assert!(
                no_horiz_overlap || no_vert_overlap,
                "viewport {:?}: {} ({:?}) must not overlap text_col ({:?})",
                viewport,
                label,
                ctrl_rect,
                text_col_rect
            );
            assert!(
                ctrl_rect.origin.x + ctrl_rect.size.x
                    <= hdr0_rect.origin.x + hdr0_rect.size.x + 0.5,
                "viewport {:?}: {} right ({}) must fit inside header card ({})",
                viewport,
                label,
                ctrl_rect.origin.x + ctrl_rect.size.x,
                hdr0_rect.origin.x + hdr0_rect.size.x
            );
        }
        if viewport.x < 440.0 {
            // <640px 窄窗下头卡控件须响应式折行至文本列下方且与文本列纵向零重叠、水平不越界。
            let deferred_ctrl_rect = rt
                .widget_rect(unbound_app::mix_key(exp0_key, 0x5E77_0008))
                .expect("narrow viewport (<640px) must wrap header controls into deferred row");
            assert!(
                text_col_rect.origin.y + text_col_rect.size.y <= deferred_ctrl_rect.origin.y + 0.5,
                "viewport {:?}: wrapped header controls top ({}) must not overlap text_col bottom ({})",
                viewport,
                deferred_ctrl_rect.origin.y,
                text_col_rect.origin.y + text_col_rect.size.y
            );
            assert!(
                deferred_ctrl_rect.origin.x + deferred_ctrl_rect.size.x
                    <= hdr0_rect.origin.x + hdr0_rect.size.x + 0.5,
                "viewport {:?}: wrapped header controls right ({}) must fit inside header card ({})",
                viewport,
                deferred_ctrl_rect.origin.x + deferred_ctrl_rect.size.x,
                hdr0_rect.origin.x + hdr0_rect.size.x
            );
        }
        assert!(
            rt.widget_rect(unbound_app::mix_key(row0_key, 0x2))
                .is_some()
        );
        assert!(
            rt.widget_rect(encode_action_key(super::KIND_MIRROR_PROBE_ONE, 0))
                .is_some()
        );
        assert!(
            rt.widget_rect(encode_action_key(super::KIND_MIRROR_TOGGLE_ENABLED, 0))
                .is_some()
        );
        // 折叠态不渲染展开子行与子行内控件。
        assert!(
            rt.widget_rect(unbound_app::mix_key(row0_key, 0x10))
                .is_none()
        );
        assert!(
            rt.widget_rect(super::settings_mirror_rule_mode_select_key_for_id(
                "builtin-gh-proxy"
            ))
            .is_none()
        );

        // 相邻两条规则折叠卡组间距为 3px（SETTINGS_CARD_STACK_GAP）。
        let group_node = rt
            .world()
            .get(
                rt.world()
                    .find_key(unbound_app::mix_key(mod_key, 0x30))
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(group_node.desc.gap_row, 3.0);
        assert!(rt.widget_rect(exp1_key).is_some());

        // 2. 通过解码器切换规则 0 展开态并重绘，验证 5 条标准 50px / dx=59px / right=45px 子行。
        let (state, view_state, registry) = rt.state_mut();
        let decoded = super::SettingsActionDecoder::decode(exp0_key, state, view_state, registry);
        assert!(decoded.is_none());
        assert!(
            view_state.is_section_expanded(&super::mirror_rule_section_key("builtin-gh-proxy", 0))
        );

        rt.request_full_rebuild();
        let _ = rt.frame(0.016);

        for sub_offset in [0x10u64, 0x11, 0x12, 0x13, 0x14, 0x15, 0x19, 0x1A, 0x1C] {
            let sub_key = unbound_app::mix_key(row0_key, sub_offset);
            let sub_node = rt
                .world()
                .get(
                    rt.world()
                        .find_key(sub_key)
                        .expect("expanded subrow must exist"),
                )
                .unwrap();
            assert_eq!(sub_node.desc.min_height, Dim::px(50.0));
            if hdr0_rect.size.x < 440.0 {
                assert_eq!(sub_node.desc.padding.left, 16.0);
                assert_eq!(sub_node.desc.padding.right, 16.0);
            } else {
                assert_eq!(sub_node.desc.padding.left, 59.0);
                assert_eq!(sub_node.desc.padding.right, 45.0);
            }
        }

        assert!(
            rt.widget_rect(super::settings_mirror_rule_name_input_key(
                "builtin-gh-proxy"
            ))
            .is_some()
        );
        assert!(
            rt.widget_rect(super::settings_mirror_rule_hosts_input_key(
                "builtin-gh-proxy"
            ))
            .is_some()
        );
        assert!(
            rt.widget_rect(super::settings_mirror_rule_mode_select_key_for_id(
                "builtin-gh-proxy"
            ))
            .is_some()
        );
        assert!(
            rt.widget_rect(super::settings_mirror_rule_target_input_key(
                "builtin-gh-proxy"
            ))
            .is_some()
        );
        assert!(
            rt.widget_rect(encode_action_key(super::KIND_MIRROR_TOGGLE_BYPASS, 0))
                .is_some()
        );
        assert!(
            rt.widget_rect(encode_action_key(super::KIND_MIRROR_TOGGLE_FALLBACK, 0))
                .is_some()
        );
        assert!(
            rt.widget_rect(encode_action_key(super::KIND_MIRROR_REMOVE, 0))
                .is_some()
        );
    }
}

#[test]
fn non_root_key_scope_path_picker_browse_clicks_decode_settings_actions() {
    use super::{
        SETTINGS_BG_PICTURE_PICKER_KEY, SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY,
        SettingsActionDecoder, SettingsViewConfig, SettingsViewState, render_builtin_module_cards,
    };
    use crate::{BuiltinSettingsModule, SettingsEvent, SettingsRegistry, SettingsStore};
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
    };
    use unbound_math::Vec2;
    use unbound_widgets::PathPickerDesc;

    struct ScopedSettingsStore {
        settings: SettingsStore,
        view_state: SettingsViewState,
        registry: SettingsRegistry,
        decoded: Vec<SettingsEvent>,
    }

    struct ScopedSettingsApp {
        module: BuiltinSettingsModule,
    }

    impl Application for ScopedSettingsApp {
        type State = ScopedSettingsStore;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            let mut settings = SettingsStore::default();
            let mut bg_pic = store_background_settings(&settings);
            bg_pic.mode = BackgroundMode::Picture;
            bg_pic.picture_source = unbound_theme::BackgroundSource::Custom;
            store_set_background_settings(&mut settings, &bg_pic);
            let mut view_state = SettingsViewState::default();
            view_state.updates_runtime.local_package_expanded = true;
            ScopedSettingsStore {
                settings,
                view_state,
                registry: SettingsRegistry::with_default_modules(),
                decoded: Vec::new(),
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Click { node, .. } = event {
                let bound = ctx.action::<SettingsEvent>(node);
                let decoded = SettingsActionDecoder::decode(
                    node,
                    &state.settings,
                    &mut state.view_state,
                    &state.registry,
                );
                assert_eq!(
                    bound, decoded,
                    "bind_action and SettingsActionDecoder must agree"
                );
                if let Some(ev) = decoded {
                    state.decoded.push(ev);
                }
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let cfg = SettingsViewConfig::default();
            ui.scope("outer_settings_scope", |scoped| {
                render_builtin_module_cards(
                    scoped,
                    0x5E77_0000,
                    self.module,
                    &cfg,
                    &state.settings,
                    &state.view_state,
                    &state.registry,
                );
            });
        }
    }

    // 1. 背景模块图片路径选择器在非根 KeyScope 内渲染，点击浏览按钮应命中 SettingsActionDecoder。
    let mut bg_rt = AppRuntime::new(
        ScopedSettingsApp {
            module: BuiltinSettingsModule::Background,
        },
        Vec2::new(1000.0, 800.0),
    );
    let _ = bg_rt.frame(0.0);
    let bg_browse_key = PathPickerDesc::browse_key(SETTINGS_BG_PICTURE_PICKER_KEY);
    assert!(
        bg_rt.widget_rect(bg_browse_key).is_some(),
        "background picture browse button must mount at unscoped key"
    );
    let _ = bg_rt.dispatch(AppEvent::Click {
        node: bg_browse_key,
        pos: Vec2::ZERO,
        count: 1,
    });
    assert_eq!(
        bg_rt.state().decoded,
        vec![SettingsEvent::BrowsePictureRequested]
    );

    // 2. 更新模块本地安装包路径选择器在非根 KeyScope 内渲染，点击浏览按钮应命中 SettingsActionDecoder。
    let mut upd_rt = AppRuntime::new(
        ScopedSettingsApp {
            module: BuiltinSettingsModule::Updates,
        },
        Vec2::new(1000.0, 800.0),
    );
    let _ = upd_rt.frame(0.0);
    let upd_browse_key = PathPickerDesc::browse_key(SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY);
    assert!(
        upd_rt.widget_rect(upd_browse_key).is_some(),
        "updates local package browse button must mount at unscoped key"
    );
    let _ = upd_rt.dispatch(AppEvent::Click {
        node: upd_browse_key,
        pos: Vec2::ZERO,
        count: 1,
    });
    assert_eq!(
        upd_rt.state().decoded,
        vec![SettingsEvent::UpdateBrowseLocalPackageRequested]
    );
}

#[test]
fn dual_viewport_settings_path_picker_layout_and_clip_invariants() {
    use super::{
        SETTINGS_BG_PICTURE_PICKER_KEY, SETTINGS_BG_SLIDESHOW_PICKER_KEY,
        SETTINGS_BG_VIDEO_PICKER_KEY, SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY, SettingsViewConfig,
        SettingsViewState, render_builtin_module_cards,
    };
    use crate::{BuiltinSettingsModule, SettingsRegistry, SettingsStore};
    use unbound_abi::{Dim, RawNodeDesc};
    use unbound_app::testing::check_headless_layout_invariants;
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
    };
    use unbound_math::Vec2;
    use unbound_widgets::{PATH_PICKER_BROWSE_BUTTON_WIDTH, PathPickerDesc};

    struct DualViewportSettingsStore {
        settings: SettingsStore,
        view_state: SettingsViewState,
        registry: SettingsRegistry,
    }

    struct DualViewportSettingsApp {
        module: BuiltinSettingsModule,
        bg_mode: BackgroundMode,
    }

    impl Application for DualViewportSettingsApp {
        type State = DualViewportSettingsStore;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            let mut settings = SettingsStore::default();
            let mut bg = store_background_settings(&settings);
            bg.mode = self.bg_mode;
            bg.picture_path = Some(
                concat!(
                    "C:/Users/Administrator/Pictures/Wallpapers/UltraWide/2026/",
                    "fluent-2-acrylic-hero-4k-final-v3.png",
                )
                .to_owned(),
            );
            bg.slideshow_folder = Some(
                concat!(
                    "C:/Users/Administrator/Pictures/Wallpapers/Collections/",
                    "Desktop-UltraWide-Seasonal-Archive",
                )
                .to_owned(),
            );
            bg.video_path = Some(
                concat!(
                    "C:/Users/Administrator/Videos/LiveWallpapers/4K60/",
                    "ambient-aurora-loop-master.mp4",
                )
                .to_owned(),
            );
            store_set_background_settings(&mut settings, &bg);
            let mut view_state = SettingsViewState::default();
            view_state.updates_runtime.local_package_expanded = true;
            view_state.updates_runtime.local_package_path = concat!(
                "C:/Users/Administrator/Downloads/UnboundInstaller/Releases/",
                "unbound-ui-2.4.0-x86_64-pc-windows-msvc-offline.tar.gz",
            )
            .to_owned();
            DualViewportSettingsStore {
                settings,
                view_state,
                registry: SettingsRegistry::with_default_modules(),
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
            let mut col_desc = RawNodeDesc::container()
                .column()
                .width(Dim::percent(100.0))
                .gap(12.0);
            col_desc.min_width = Dim::px(0.0);
            ui.container(0x5E77_1570, col_desc, |col| {
                render_builtin_module_cards(
                    col,
                    0x5E77_0000,
                    self.module,
                    &cfg,
                    &state.settings,
                    &state.view_state,
                    &state.registry,
                );
            });
        }
    }

    let cases = [
        (
            BuiltinSettingsModule::Background,
            BackgroundMode::Picture,
            SETTINGS_BG_PICTURE_PICKER_KEY,
            "background picture",
        ),
        (
            BuiltinSettingsModule::Background,
            BackgroundMode::Slideshow,
            SETTINGS_BG_SLIDESHOW_PICKER_KEY,
            "background slideshow",
        ),
        (
            BuiltinSettingsModule::Background,
            BackgroundMode::Video,
            SETTINGS_BG_VIDEO_PICKER_KEY,
            "background video",
        ),
        (
            BuiltinSettingsModule::Updates,
            BackgroundMode::Picture,
            SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY,
            "updates local package",
        ),
    ];

    for viewport in [Vec2::new(640.0, 900.0), Vec2::new(1280.0, 900.0)] {
        for (module, bg_mode, picker_key, label) in cases {
            let mut rt = AppRuntime::new(DualViewportSettingsApp { module, bg_mode }, viewport);
            // 运行两帧以完成 PathPicker 宽窄态布局回写与文本裁剪节点提交。
            let _ = rt.frame(0.0);
            let _ = rt.frame(1.0 / 60.0);

            let report = check_headless_layout_invariants(&rt);
            report.assert_ok();
            assert!(
                report.checked_cards > 0,
                "{label} at {}px must check at least one settings card",
                viewport.x
            );
            assert!(
                report.checked_text_inputs > 0,
                "{label} at {}px must check at least one text input for glyph clipping",
                viewport.x
            );

            let picker_rect = rt
                .widget_rect(picker_key)
                .unwrap_or_else(|| panic!("{label} picker rect missing at {}px", viewport.x));
            let input_rect = rt
                .widget_rect(PathPickerDesc::input_key(picker_key))
                .unwrap_or_else(|| panic!("{label} input rect missing at {}px", viewport.x));
            let browse_rect = rt
                .widget_rect(PathPickerDesc::browse_key(picker_key))
                .unwrap_or_else(|| panic!("{label} browse rect missing at {}px", viewport.x));

            assert!(
                input_rect.size.x > 0.0 && browse_rect.size.x > 0.0,
                "{label} at {}px must lay out non-zero input and browse rects",
                viewport.x
            );
            assert!(
                browse_rect.max().x <= viewport.x + 1.0,
                "{label} browse button overflows {}px viewport: right={}",
                viewport.x,
                browse_rect.max().x
            );
            assert!(
                input_rect.max().x <= browse_rect.origin.x + 1.0,
                "{label} input overlaps browse button at {}px",
                viewport.x
            );
            assert!(
                (picker_rect.max().x - browse_rect.max().x).abs() <= 1.0,
                "{label} browse button right edge must align with full-width picker at {}px",
                viewport.x
            );
            if viewport.x >= 1200.0 {
                assert!(
                    browse_rect.size.x > PATH_PICKER_BROWSE_BUTTON_WIDTH,
                    "{label} at {}px must activate ADR-0095 wide browse button (got {}px)",
                    viewport.x,
                    browse_rect.size.x
                );
            }
        }
    }
}

#[test]
fn settings_view_config_strings_override_takes_effect_in_render() {
    use super::{SettingsViewConfig, render_settings_view};
    use crate::{NoopSettingsHooks, SettingsRegistry, SettingsStore, SettingsViewState};
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
    };
    use unbound_math::Vec2;

    let mut custom_strings = SettingsStrings::EN;
    custom_strings.settings_title = "Preferences";
    custom_strings.search_placeholder = "Search preferences";
    custom_strings.theme_label = "Custom theme label";

    let default_cfg = SettingsViewConfig::new(Locale::JaJp);
    assert_eq!(
        default_cfg.resolved_strings().settings_title,
        SettingsStrings::JA.settings_title
    );

    let override_cfg = SettingsViewConfig::new(Locale::JaJp).with_strings_override(&custom_strings);
    assert_eq!(
        override_cfg.resolved_strings().settings_title,
        "Preferences"
    );
    assert_eq!(
        override_cfg.resolved_strings().theme_label,
        "Custom theme label"
    );

    struct OverrideTestState {
        state: SettingsStore,
        view_state: SettingsViewState,
        registry: SettingsRegistry,
    }

    struct OverrideTestApp {
        custom_strings: SettingsStrings,
    }

    impl Application for OverrideTestApp {
        type State = OverrideTestState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            OverrideTestState {
                state: SettingsStore::default(),
                view_state: SettingsViewState::default(),
                registry: SettingsRegistry::with_default_modules(),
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

        fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
            let cfg =
                SettingsViewConfig::new(Locale::JaJp).with_strings_override(&self.custom_strings);
            let mut view_state = state.view_state.clone();
            let mut hooks = NoopSettingsHooks;
            let _ = render_settings_view(
                view,
                0x5E77_1561,
                &cfg,
                &state.state,
                &mut view_state,
                &state.registry,
                &mut hooks,
            );
        }
    }

    let mut rt = AppRuntime::new(OverrideTestApp { custom_strings }, Vec2::new(1100.0, 800.0));
    let _ = rt.frame(0.0);
    assert!(
        rt.semantics().contains_text("Preferences"),
        "expected overridden settings_title in rendered semantics tree"
    );
    assert!(
        rt.semantics().contains_text("Custom theme label"),
        "expected overridden theme_label in rendered semantics tree"
    );
}

#[test]
fn composite_full_page_search_badge_and_dropdown_decode_not_truncated() {
    use super::{
        DEFAULT_SETTINGS_MAX_SEARCH_RESULTS, SETTINGS_SEARCH_DROPDOWN_KEY, SettingsActionDecoder,
        SettingsSearchResultMode, SettingsViewConfig, render_settings_view,
    };
    use crate::{
        BuiltinSettingsModule, LocalizedText, NoopSettingsHooks, SettingsModuleDescriptor,
        SettingsRegistry, SettingsSearchIndex, SettingsStore, SettingsViewState,
    };
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
    };
    use unbound_icons::FluentIcon;
    use unbound_math::Vec2;
    use unbound_widgets::input_dropdown_row_node;

    // 构造纯复合模块注册表（各复合模块自身 items 为空，依赖动态聚合内置模块设置项）
    let mut registry = SettingsRegistry::empty();
    registry.register_module(SettingsModuleDescriptor::composite(
        "visuals",
        vec![
            BuiltinSettingsModule::Appearance,
            BuiltinSettingsModule::Background,
            BuiltinSettingsModule::Display,
        ],
        LocalizedText::new("Visuals"),
        LocalizedText::new("Appearance, background and display"),
        FluentIcon::Settings,
    ));
    registry.register_module(SettingsModuleDescriptor::composite(
        "system",
        vec![
            BuiltinSettingsModule::Language,
            BuiltinSettingsModule::Network,
            BuiltinSettingsModule::Updates,
        ],
        LocalizedText::new("System"),
        LocalizedText::new("Language, network and updates"),
        FluentIcon::Settings,
    ));
    assert_eq!(
        registry
            .modules()
            .iter()
            .map(|m| m.items.len())
            .sum::<usize>(),
        0,
        "composite modules should have empty direct items list"
    );

    let query = "a";
    let all_hits = SettingsSearchIndex::search(&registry, query, Locale::EnUs, usize::MAX);
    assert!(
        all_hits.len() > DEFAULT_SETTINGS_MAX_SEARCH_RESULTS,
        "expected composite search hits ({}) to exceed default dropdown cap ({})",
        all_hits.len(),
        DEFAULT_SETTINGS_MAX_SEARCH_RESULTS
    );

    struct CompositeSearchState {
        state: SettingsStore,
        view_state: SettingsViewState,
        registry: SettingsRegistry,
    }

    struct CompositeSearchApp {
        registry: SettingsRegistry,
        query: String,
    }

    impl Application for CompositeSearchApp {
        type State = CompositeSearchState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            let view_state = SettingsViewState {
                search_query: self.query.clone(),
                ..SettingsViewState::default()
            };
            CompositeSearchState {
                state: SettingsStore::default(),
                view_state,
                registry: self.registry.clone(),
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

        fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
            let cfg = SettingsViewConfig::new(Locale::EnUs)
                .with_search_result_mode(SettingsSearchResultMode::DropdownAndFullPage)
                .with_max_search_results(4);
            let mut view_state = state.view_state.clone();
            let mut hooks = NoopSettingsHooks;
            let _ = render_settings_view(
                view,
                0x5E77_1572,
                &cfg,
                &state.state,
                &mut view_state,
                &state.registry,
                &mut hooks,
            );
        }
    }

    let mut rt = AppRuntime::new(
        CompositeSearchApp {
            registry: registry.clone(),
            query: query.to_owned(),
        },
        Vec2::new(1200.0, 900.0),
    );
    let _ = rt.frame(0.0);

    let expected_summary = format!("\"{query}\" · {}", all_hits.len());
    assert!(
        rt.semantics().contains_text(&expected_summary),
        "expected full-page search summary `{expected_summary}` without truncation"
    );
    let expected_badge = all_hits.len().to_string();
    assert!(
        rt.semantics().contains_text(&expected_badge),
        "expected sidebar hit badge `{expected_badge}` without truncation"
    );

    // 验证下拉点击解码对超过 DEFAULT_SETTINGS_MAX_SEARCH_RESULTS 索引的条目仍能正确命中
    let deep_idx = all_hits.len() - 1;
    assert!(deep_idx >= DEFAULT_SETTINGS_MAX_SEARCH_RESULTS);
    let mut decode_view_state = SettingsViewState {
        search_query: query.to_owned(),
        ..SettingsViewState::default()
    };
    let ev = SettingsActionDecoder::decode_with_locale(
        input_dropdown_row_node(SETTINGS_SEARCH_DROPDOWN_KEY, deep_idx),
        &SettingsStore::default(),
        &mut decode_view_state,
        &registry,
        Locale::EnUs,
    );
    assert_eq!(
        ev,
        Some(SettingsEvent::ModuleNavigated {
            module_id: all_hits[deep_idx].module_id.clone(),
            subpage_id: all_hits[deep_idx].subpage_id.clone(),
        })
    );
}

#[test]
fn composite_appearance_and_background_dual_hex_inputs_do_not_clobber_each_other() {
    use super::{
        KIND_ACCENT_HEX_APPLY, KIND_BG_SOLID_HEX_APPLY, SETTINGS_ACCENT_HEX_INPUT_KEY,
        SETTINGS_BG_HEX_INPUT_KEY, SettingsActionDecoder, encode_action_key,
    };
    use crate::{
        AccentMode, BuiltinSettingsModule, LocalizedText, SettingsModuleDescriptor,
        SettingsModuleId, SettingsRegistry, SettingsStore, SettingsViewState,
    };
    use unbound_app::AppContext;
    use unbound_icons::FluentIcon;
    use unbound_math::Vec2;
    use unbound_theme::BackgroundMode;

    let mut registry = SettingsRegistry::empty();
    let composite_id = SettingsModuleId::Custom("personalization".to_owned());
    registry.register_module(SettingsModuleDescriptor::composite(
        "personalization",
        vec![
            BuiltinSettingsModule::Appearance,
            BuiltinSettingsModule::Background,
        ],
        LocalizedText::new("Personalization"),
        LocalizedText::new("Appearance and background"),
        FluentIcon::Settings,
    ));

    let mut state = SettingsStore::default();
    let mut bg_solid = store_background_settings(&state);
    bg_solid.mode = BackgroundMode::SolidColor;
    store_set_background_settings(&mut state, &bg_solid);
    let mut view_state = SettingsViewState {
        active_module: composite_id,
        ..SettingsViewState::default()
    };

    let ctx = AppContext::new(Vec2::new(1280.0, 800.0));
    // 第 1 帧：强调色为 #0078D4，用户输入背景纯色 #112233
    ctx.set_text_input_value(SETTINGS_ACCENT_HEX_INPUT_KEY, "#0078D4");
    ctx.set_text_input_value(SETTINGS_BG_HEX_INPUT_KEY, "#112233");
    SettingsActionDecoder::sync_text_inputs(
        &ctx,
        &mut view_state,
        &registry,
        &SettingsViewConfig::default(),
    );
    assert_eq!(view_state.hex_input, "#0078D4");
    assert_eq!(view_state.bg_hex_input, "#112233");

    // 第 2 帧：用户再次修改背景纯色为 #445566，强调色输入框保持不变
    ctx.set_text_input_value(SETTINGS_BG_HEX_INPUT_KEY, "#445566");
    SettingsActionDecoder::sync_text_inputs(
        &ctx,
        &mut view_state,
        &registry,
        &SettingsViewConfig::default(),
    );
    assert_eq!(view_state.hex_input, "#0078D4");
    assert_eq!(view_state.bg_hex_input, "#445566");

    // 第 3 帧：用户点击背景“应用”按钮，sync_text_inputs 后 decode 必须应用 #445566 而非强调色
    SettingsActionDecoder::sync_text_inputs(
        &ctx,
        &mut view_state,
        &registry,
        &SettingsViewConfig::default(),
    );
    let bg_ev = SettingsActionDecoder::decode(
        encode_action_key(KIND_BG_SOLID_HEX_APPLY, 0),
        &state,
        &mut view_state,
        &registry,
    );
    match bg_ev {
        Some(SettingsEvent::BackgroundChanged(bg)) => {
            assert_eq!(bg.mode, BackgroundMode::SolidColor);
            assert_eq!(bg.solid_color, 0x44_5566);
        }
        other => panic!("expected BackgroundChanged(#445566), got {other:?}"),
    }
    assert_eq!(view_state.hex_input, "#0078D4");
    assert_eq!(view_state.bg_hex_input, "#445566");

    // 同步验证点击强调色“应用”按钮只读取 hex_input，且不覆写 bg_hex_input
    let accent_ev = SettingsActionDecoder::decode(
        encode_action_key(KIND_ACCENT_HEX_APPLY, 0),
        &state,
        &mut view_state,
        &registry,
    );
    assert_eq!(
        accent_ev,
        Some(SettingsEvent::AccentModeChanged(AccentMode::Custom(
            0x00_78D4
        )))
    );
    assert_eq!(view_state.bg_hex_input, "#445566");
}

#[test]
fn settings_system_builder_wires_store_hooks_extension_slots_and_subscriptions() {
    use crate::{
        BuiltinSettingsModule, SettingsExtensionSlot, SettingsModuleDescriptor, SettingsModuleId,
        SettingsRenderHooks, SettingsSystemBuilder,
    };
    use serde::{Deserialize, Serialize};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use unbound_app::{AppRuntime, Application, ViewBuilder};
    use unbound_settings_core::{Namespace, SubscriptionFilter};

    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    struct CustomPluginPrefs {
        greeting: String,
        enabled: bool,
    }

    let ns: Namespace<CustomPluginPrefs> = Namespace::new("demo_plugin");
    let patch_count = Arc::new(AtomicUsize::new(0));
    let patch_count_cb = Arc::clone(&patch_count);

    let mut system = SettingsSystemBuilder::new()
        .register_namespace_default(&ns)
        .register_module(SettingsModuleDescriptor::new(
            SettingsModuleId::Custom("demo_plugin".to_owned()),
            crate::LocalizedText::new("Demo Plugin").with_translation("zh-CN", "示例插件"),
            crate::LocalizedText::new("Demo plugin settings")
                .with_translation("zh-CN", "示例插件设置"),
            unbound_icons::FluentIcon::Settings,
        ))
        .on_change(SubscriptionFilter::All, move |patch| {
            if !patch.is_empty() {
                patch_count_cb.fetch_add(1, Ordering::SeqCst);
            }
        })
        .build();

    // 默认初始化后保持洁净态，写入扩展命名空间与内置事件均走同一 SettingsStore。
    assert!(!system.store().is_dirty());
    let rev0 = system.store().revision();
    let _ = ns.update(system.store_mut(), |p| {
        p.greeting = "hello".to_owned();
        p.enabled = true;
    });
    assert!(system.store().revision() > rev0);
    assert!(system.store().is_dirty());
    assert!(patch_count.load(Ordering::SeqCst) >= 1);

    system.apply_event(&SettingsEvent::ThemeChanged(ThemePreference::Dark));
    assert_eq!(
        store_theme_preference(system.store()),
        ThemePreference::Dark
    );

    // 验证 SettingsRenderHooks 与 SettingsExtensionSlot 直连同一 SettingsStore。
    struct StoreReadingHooks {
        ns: Namespace<CustomPluginPrefs>,
        saw_slot_greeting: bool,
        saw_overlay_dark: bool,
    }

    impl SettingsRenderHooks for StoreReadingHooks {
        fn render_slot(
            &mut self,
            _page: &mut unbound_app::settings::SettingsPage<'_, '_>,
            slot: SettingsExtensionSlot<'_>,
            store: &SettingsStore,
        ) {
            if slot == SettingsExtensionSlot::ModuleExtraOptions(BuiltinSettingsModule::Appearance)
            {
                if let Ok(prefs) = self.ns.get(store) {
                    self.saw_slot_greeting = prefs.greeting == "hello" && prefs.enabled;
                }
            }
        }

        fn render_overlays(
            &mut self,
            _view: &mut ViewBuilder<'_>,
            store: &SettingsStore,
            _view_state: &SettingsViewState,
        ) {
            self.saw_overlay_dark = store_theme_preference(store) == ThemePreference::Dark;
        }
    }

    struct BuilderApp {
        system: Option<crate::SettingsSystem>,
        ns: Namespace<CustomPluginPrefs>,
    }

    impl Application for BuilderApp {
        type State = (crate::SettingsSystem, bool, bool);

        fn init(&mut self, _ctx: &mut unbound_app::AppContext) -> Self::State {
            (self.system.take().unwrap_or_default(), false, false)
        }

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: unbound_app::AppEvent,
            _ctx: &mut unbound_app::AppContext,
        ) -> unbound_app::EventOutcome {
            unbound_app::EventOutcome::new(unbound_app::DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let mut hooks = StoreReadingHooks {
                ns: self.ns.clone(),
                saw_slot_greeting: false,
                saw_overlay_dark: false,
            };
            let cfg = super::SettingsViewConfig::default();
            let mut vs = state.0.view_state().clone();
            vs.active_module = SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance);
            super::render_settings_view(
                ui,
                0x9988_7766,
                &cfg,
                state.0.store(),
                &mut vs,
                state.0.registry(),
                &mut hooks,
            );
            assert!(
                hooks.saw_slot_greeting,
                "SettingsExtensionSlot must read live SettingsStore namespace"
            );
            assert!(
                hooks.saw_overlay_dark,
                "render_overlays must read live SettingsStore builtin section"
            );
        }
    }

    let mut rt = AppRuntime::new(
        BuilderApp {
            system: Some(system),
            ns,
        },
        unbound_math::Vec2::new(1200.0, 800.0),
    );
    let _ = rt.frame(0.016);
}

#[test]
fn settings_view_state_manages_scroll_target_and_modal_transients() {
    let mut vs = SettingsViewState::new();
    assert!(vs.pending_scroll_target.is_none());
    assert!(vs.active_modal.is_none());

    vs.request_scroll_to("appearance.theme");
    assert_eq!(
        vs.pending_scroll_target.as_deref(),
        Some("appearance.theme")
    );
    assert_eq!(
        vs.take_pending_scroll_target().as_deref(),
        Some("appearance.theme")
    );
    assert!(vs.pending_scroll_target.is_none());

    vs.open_modal("unknown_fields_warning");
    assert_eq!(vs.active_modal.as_deref(), Some("unknown_fields_warning"));
    vs.close_modal();
    assert!(vs.active_modal.is_none());
}

#[test]
fn declarative_form_auto_renders_custom_module_and_syncs_by_revision() {
    use serde_json::Value;
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
    };
    use unbound_settings_core::{
        ControlSpec, LocalizedText as CoreLocalizedText, SelectOption, SettingDefinition,
        SettingSurface, SettingValueType,
    };

    let custom_module = crate::SettingsModuleDescriptor::new(
        SettingsModuleId::Custom("lab".to_owned()),
        crate::LocalizedText::new("Lab"),
        crate::LocalizedText::new("Experimental settings"),
        unbound_icons::FluentIcon::Settings,
    );

    let toggle_def = SettingDefinition::new(
        "lab.enable_gpu",
        "lab",
        SettingValueType::Bool,
        Value::Bool(false),
        CoreLocalizedText::new("Enable GPU"),
        ControlSpec::Toggle,
    )
    .with_surface(SettingSurface::settings_page(
        "lab",
        None::<String>,
        None::<String>,
    ));

    let select_def = SettingDefinition::new(
        "lab.backend",
        "lab",
        SettingValueType::String,
        Value::String("vulkan".to_owned()),
        CoreLocalizedText::new("Backend"),
        ControlSpec::Select {
            options: vec![
                SelectOption::new("vulkan", CoreLocalizedText::new("Vulkan")),
                SelectOption::new("metal", CoreLocalizedText::new("Metal")),
            ],
        },
    )
    .with_surface(SettingSurface::settings_page(
        "lab",
        None::<String>,
        None::<String>,
    ));

    let text_def = SettingDefinition::new(
        "lab.endpoint",
        "lab",
        SettingValueType::String,
        Value::String("https://example.invalid".to_owned()),
        CoreLocalizedText::new("Endpoint"),
        ControlSpec::TextInput { placeholder: None },
    )
    .with_surface(SettingSurface::settings_page(
        "lab",
        None::<String>,
        None::<String>,
    ));

    let system = crate::SettingsSystemBuilder::new()
        .register_module(custom_module)
        .register_definition(toggle_def)
        .register_definition(select_def)
        .register_definition(text_def)
        .with_initial_module(SettingsModuleId::Custom("lab".to_owned()))
        .build();

    let (mut store, registry, mut view_state) = system.into_parts();

    // 1. 验证 store.revision() 增量同步：首次同步返回 true，版本未变跳过返回 false，修改后再次返回 true。
    let ctx = AppContext::new(unbound_math::Vec2::new(1280.0, 800.0));
    assert!(super::sync_declarative_controls_from_store(
        &ctx,
        &store,
        &mut view_state
    ));
    assert_eq!(
        ctx.switch_value(super::declarative_toggle_key("lab.enable_gpu")),
        Some(false)
    );
    assert_eq!(
        ctx.select_index(super::declarative_control_key("lab.backend")),
        Some(0)
    );
    assert_eq!(
        ctx.text_input_value(super::declarative_control_key("lab.endpoint"))
            .as_deref(),
        Some("https://example.invalid")
    );
    assert!(!super::sync_declarative_controls_from_store(
        &ctx,
        &store,
        &mut view_state
    ));

    // 外部变更递增 revision 后重新投影。
    let _ = store.set_value("lab.enable_gpu", Value::Bool(true));
    assert!(super::sync_declarative_controls_from_store(
        &ctx,
        &store,
        &mut view_state
    ));
    assert_eq!(
        ctx.switch_value(super::declarative_toggle_key("lab.enable_gpu")),
        Some(true)
    );

    // 2. 用户编辑声明式控件写回 SettingsStore（递增 revision 并产生事件）。
    let rev_before = store.revision();
    ctx.set_text_input_value(
        super::declarative_control_key("lab.endpoint"),
        "https://updated.invalid".to_owned(),
    );
    let events = SettingsActionDecoder::sync_declarative_store(&ctx, &mut store, &mut view_state);
    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0],
        SettingsEvent::DeclarativeValueChanged {
            key: "lab.endpoint".to_owned(),
            value: Value::String("https://updated.invalid".to_owned()),
        }
    );
    assert!(store.revision() > rev_before);
    assert!(store.is_dirty());
    assert_eq!(
        store.get_value("lab.endpoint"),
        Some(Value::String("https://updated.invalid".to_owned()))
    );

    // 3. 无头渲染自定义模块：无需手写钩子或魔数键，自动渲染声明式卡片、控件与非默认指示。
    struct DeclarativeApp {
        store: SettingsStore,
        registry: SettingsRegistry,
        view_state: SettingsViewState,
    }
    impl Application for DeclarativeApp {
        type State = ();
        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}
        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _ev: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }
        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let cfg = super::SettingsViewConfig::default();
            let mut vs = self.view_state.clone();
            let mut hooks = super::NoopSettingsHooks;
            super::render_settings_view(
                ui,
                0x1979_0001,
                &cfg,
                &self.store,
                &mut vs,
                &self.registry,
                &mut hooks,
            );
        }
    }

    let mut rt = AppRuntime::new(
        DeclarativeApp {
            store,
            registry,
            view_state,
        },
        unbound_math::Vec2::new(1200.0, 800.0),
    );
    let _ = rt.frame(0.016);
    assert!(
        rt.world()
            .find_key(super::declarative_item_card_key("lab.enable_gpu"))
            .is_some()
    );
    assert!(
        rt.world()
            .find_key(super::declarative_toggle_key("lab.enable_gpu"))
            .is_some()
    );
    assert!(
        rt.world()
            .find_key(super::declarative_control_key("lab.backend"))
            .is_some()
    );
    assert!(
        rt.world()
            .find_key(super::declarative_control_key("lab.endpoint"))
            .is_some()
    );
    assert!(
        rt.world()
            .find_key(super::declarative_modified_dot_key("lab.enable_gpu"))
            .is_some()
    );
    assert!(
        rt.world()
            .find_key(super::declarative_item_reset_key("lab.enable_gpu"))
            .is_some()
    );
}

#[test]
fn unified_search_matches_chinese_quanpin_shuangpin_and_initials() {
    use serde_json::Value;
    use unbound_settings_core::{
        ControlSpec, LocalizedText as CoreLocalizedText, SettingDefinition, SettingSurface,
        SettingValueType, ShuangpinScheme,
    };

    let def = SettingDefinition::new(
        "updates.auto_channel_sync",
        "updates",
        SettingValueType::Bool,
        Value::Bool(true),
        CoreLocalizedText::new("Update Channel Sync").with_translation("zh-CN", "更新通道同步"), // lang-ok: pinyin test fixture
        ControlSpec::Toggle,
    )
    .with_surface(SettingSurface::settings_page(
        "updates",
        None::<String>,
        None::<String>,
    ));

    let system = crate::SettingsSystemBuilder::new()
        .register_definition(def)
        .build();

    // 1. 中文全拼匹配（gengxin -> 更新）。
    let quanpin_hits = system.search("gengxin", Locale::ZhCn, 16);
    assert!(
        quanpin_hits
            .iter()
            .any(|h| h.item_id == "updates.auto_channel_sync"),
        "quanpin query 'gengxin' must match Chinese setting title"
    );

    // 2. 中文首字母匹配（gxtd -> 更新通道）。
    let initials_hits = system.search("gxtd", Locale::ZhCn, 16);
    assert!(
        initials_hits
            .iter()
            .any(|h| h.item_id == "updates.auto_channel_sync"),
        "initials query 'gxtd' must match Chinese setting title"
    );

    // 3. 小鹤双拼匹配（ggxb -> 更新）。
    let xiaohe_hits =
        system.search_with_shuangpin_scheme("ggxb", Locale::ZhCn, ShuangpinScheme::Xiaohe, 16);
    assert!(
        xiaohe_hits
            .iter()
            .any(|h| h.item_id == "updates.auto_channel_sync"),
        "Xiaohe shuangpin query 'ggxb' must match Chinese setting title"
    );

    // 4. 微软双拼匹配（ggxn -> 更新）。
    let ms_hits =
        system.search_with_shuangpin_scheme("ggxn", Locale::ZhCn, ShuangpinScheme::Microsoft, 16);
    assert!(
        ms_hits
            .iter()
            .any(|h| h.item_id == "updates.auto_channel_sync"),
        "Microsoft shuangpin query 'ggxn' must match Chinese setting title"
    );
}

#[test]
fn search_hit_navigates_expands_parent_expander_and_requests_bring_into_view() {
    use serde_json::Value;
    use unbound_app::AppContext;
    use unbound_settings_core::{
        ControlSpec, LocalizedText as CoreLocalizedText, SettingDefinition, SettingSurface,
        SettingValueType,
    };

    let custom_module = crate::SettingsModuleDescriptor::new(
        SettingsModuleId::Custom("lab".to_owned()),
        crate::LocalizedText::new("Lab"),
        crate::LocalizedText::new("Experimental settings"),
        unbound_icons::FluentIcon::Settings,
    );
    let deep_def = SettingDefinition::new(
        "lab.deep_toggle",
        "lab",
        SettingValueType::Bool,
        Value::Bool(false),
        CoreLocalizedText::new("Deep Expander Toggle"),
        ControlSpec::Toggle,
    )
    .with_surface(SettingSurface::settings_page(
        "lab",
        Some("lab.advanced"),
        None::<String>,
    ));

    let mut system = crate::SettingsSystemBuilder::new()
        .register_module(custom_module)
        .register_definition(deep_def)
        .build();

    assert!(!system.view_state().is_section_expanded("lab.advanced"));
    system.view_state_mut().search_query = "Deep Expander Toggle".to_owned();

    let (store, registry, mut view_state) = system.into_parts();
    let hit_key = encode_action_key(KIND_SEARCH_HIT, 0);
    let ev = SettingsActionDecoder::decode(hit_key, &store, &mut view_state, &registry);
    assert_eq!(
        ev,
        Some(SettingsEvent::ModuleNavigated {
            module_id: SettingsModuleId::Custom("lab".to_owned()),
            subpage_id: None,
        })
    );
    assert_eq!(
        view_state.active_module,
        SettingsModuleId::Custom("lab".to_owned())
    );
    assert!(view_state.is_section_expanded("lab.advanced"));
    assert_eq!(
        view_state.highlighted_item_id.as_deref(),
        Some("lab.deep_toggle")
    );
    assert_eq!(
        view_state.pending_scroll_target.as_deref(),
        Some("lab.deep_toggle")
    );

    let mut ctx = AppContext::new(unbound_math::Vec2::new(1280.0, 800.0));
    let scroll_key = SettingsActionDecoder::apply_pending_scroll_target(&mut ctx, &mut view_state);
    assert_eq!(
        scroll_key,
        Some(super::declarative_item_card_key("lab.deep_toggle"))
    );
    assert!(view_state.pending_scroll_target.is_none());
}

#[test]
fn external_popup_search_hit_emits_open_external_popup_intent() {
    use serde_json::Value;
    use unbound_settings_core::{
        ControlSpec, LocalizedText as CoreLocalizedText, SettingDefinition, SettingSurface,
        SettingValueType,
    };

    let popup_def = SettingDefinition::new(
        "gpu.profiler_mode",
        "gpu",
        SettingValueType::Bool,
        Value::Bool(false),
        CoreLocalizedText::new("GPU Profiler Overlay"),
        ControlSpec::Toggle,
    )
    .with_surface(SettingSurface::external_popup(
        "popup.gpu_profiler",
        CoreLocalizedText::new("GPU Profiler"),
    ));

    let mut system = crate::SettingsSystemBuilder::new()
        .register_definition(popup_def)
        .build();
    system.view_state_mut().search_query = "GPU Profiler Overlay".to_owned();

    let (store, registry, mut view_state) = system.into_parts();
    let hit_key = encode_action_key(KIND_SEARCH_HIT, 0);
    let ev = SettingsActionDecoder::decode(hit_key, &store, &mut view_state, &registry);

    let expected_intent = crate::SettingsNavigationIntent::OpenExternalPopup {
        surface_id: "popup.gpu_profiler".to_owned(),
        item_id: "gpu.profiler_mode".to_owned(),
    };
    assert_eq!(
        ev,
        Some(SettingsEvent::NavigationIntent(expected_intent.clone()))
    );
    assert_eq!(
        view_state.take_pending_navigation_intent(),
        Some(expected_intent)
    );
}

#[test]
fn page_footer_action_slot_respects_config_and_decodes_actions() {
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
    };

    let make_dirty_store = || {
        let mut s = SettingsStore::default();
        let mut vs = SettingsViewState::new();
        apply_event(
            &mut s,
            &mut vs,
            &SettingsEvent::ThemeChanged(ThemePreference::Dark),
        );
        s
    };

    let store = make_dirty_store();
    let registry = SettingsRegistry::with_default_modules();
    let mut view_state = SettingsViewState::new();
    assert!(store.is_dirty());

    assert_eq!(
        SettingsActionDecoder::decode(
            super::SETTINGS_PAGE_FOOTER_EXPORT_KEY,
            &store,
            &mut view_state,
            &registry
        ),
        Some(SettingsEvent::ExportSettingsRequested)
    );
    assert_eq!(
        SettingsActionDecoder::decode(
            super::SETTINGS_PAGE_FOOTER_IMPORT_KEY,
            &store,
            &mut view_state,
            &registry
        ),
        Some(SettingsEvent::ImportSettingsRequested)
    );
    assert_eq!(
        SettingsActionDecoder::decode(
            super::SETTINGS_PAGE_FOOTER_RESET_PAGE_KEY,
            &store,
            &mut view_state,
            &registry
        ),
        Some(SettingsEvent::ResetDomainRequested("appearance".to_owned()))
    );
    assert_eq!(
        SettingsActionDecoder::decode(
            super::SETTINGS_PAGE_FOOTER_RESET_ALL_KEY,
            &store,
            &mut view_state,
            &registry
        ),
        Some(SettingsEvent::ResetAllRequested)
    );

    struct FooterApp {
        store: SettingsStore,
        registry: SettingsRegistry,
        view_state: SettingsViewState,
        actions: super::SettingsPageFooterActionsConfig,
    }
    impl Application for FooterApp {
        type State = ();
        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}
        fn reduce(
            &mut self,
            _s: &mut Self::State,
            _e: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }
        fn view(&mut self, _s: &Self::State, ui: &mut ViewBuilder<'_>) {
            let cfg = super::SettingsViewConfig::default().with_page_footer_actions(self.actions);
            let mut vs = self.view_state.clone();
            let mut hooks = super::NoopSettingsHooks;
            super::render_settings_view(
                ui,
                0x1979_0002,
                &cfg,
                &self.store,
                &mut vs,
                &self.registry,
                &mut hooks,
            );
        }
    }

    // 默认页尾动作区仅开启脏态徽章与本页重置，隐藏全局导入/导出/全部重置。
    let mut rt_default = AppRuntime::new(
        FooterApp {
            store,
            registry: registry.clone(),
            view_state: view_state.clone(),
            actions: super::SettingsPageFooterActionsConfig::default(),
        },
        unbound_math::Vec2::new(1200.0, 800.0),
    );
    let _ = rt_default.frame(0.016);
    assert!(
        rt_default
            .world()
            .find_key(super::SETTINGS_PAGE_FOOTER_DIRTY_BADGE_KEY)
            .is_some()
    );
    assert!(
        rt_default
            .world()
            .find_key(super::SETTINGS_PAGE_FOOTER_RESET_PAGE_KEY)
            .is_some()
    );
    assert!(
        rt_default
            .world()
            .find_key(super::SETTINGS_PAGE_FOOTER_EXPORT_KEY)
            .is_none()
    );
    assert!(
        rt_default
            .world()
            .find_key(super::SETTINGS_PAGE_FOOTER_IMPORT_KEY)
            .is_none()
    );
    assert!(
        rt_default
            .world()
            .find_key(super::SETTINGS_PAGE_FOOTER_RESET_ALL_KEY)
            .is_none()
    );

    // 显式开启 all() 时全部 5 项均渲染。
    let mut rt_all = AppRuntime::new(
        FooterApp {
            store: make_dirty_store(),
            registry: registry.clone(),
            view_state: view_state.clone(),
            actions: super::SettingsPageFooterActionsConfig::all(),
        },
        unbound_math::Vec2::new(1200.0, 800.0),
    );
    let _ = rt_all.frame(0.016);
    assert!(
        rt_all
            .world()
            .find_key(super::SETTINGS_PAGE_FOOTER_DIRTY_BADGE_KEY)
            .is_some()
    );
    assert!(
        rt_all
            .world()
            .find_key(super::SETTINGS_PAGE_FOOTER_EXPORT_KEY)
            .is_some()
    );
    assert!(
        rt_all
            .world()
            .find_key(super::SETTINGS_PAGE_FOOTER_IMPORT_KEY)
            .is_some()
    );
    assert!(
        rt_all
            .world()
            .find_key(super::SETTINGS_PAGE_FOOTER_RESET_PAGE_KEY)
            .is_some()
    );
    assert!(
        rt_all
            .world()
            .find_key(super::SETTINGS_PAGE_FOOTER_RESET_ALL_KEY)
            .is_some()
    );

    // 宿主隐藏页尾动作区配置生效。
    let mut rt_hidden = AppRuntime::new(
        FooterApp {
            store: make_dirty_store(),
            registry,
            view_state,
            actions: super::SettingsPageFooterActionsConfig::hidden(),
        },
        unbound_math::Vec2::new(1200.0, 800.0),
    );
    let _ = rt_hidden.frame(0.016);
    assert!(
        rt_hidden
            .world()
            .find_key(super::SETTINGS_PAGE_FOOTER_DIRTY_BADGE_KEY)
            .is_none()
    );
    assert!(
        rt_hidden
            .world()
            .find_key(super::SETTINGS_PAGE_FOOTER_EXPORT_KEY)
            .is_none()
    );
    assert!(
        rt_hidden
            .world()
            .find_key(super::SETTINGS_PAGE_FOOTER_IMPORT_KEY)
            .is_none()
    );
    assert!(
        rt_hidden
            .world()
            .find_key(super::SETTINGS_PAGE_FOOTER_RESET_PAGE_KEY)
            .is_none()
    );
    assert!(
        rt_hidden
            .world()
            .find_key(super::SETTINGS_PAGE_FOOTER_RESET_ALL_KEY)
            .is_none()
    );
}

#[test]
fn three_tier_reset_and_confirmation_dialogs_work_end_to_end() {
    use serde_json::Value;
    use unbound_settings_core::{
        ControlSpec, LocalizedText as CoreLocalizedText, SettingDefinition, SettingSurface,
        SettingValueType,
    };

    let def_a = SettingDefinition::new(
        "lab.alpha",
        "lab",
        SettingValueType::Bool,
        Value::Bool(false),
        CoreLocalizedText::new("Alpha"),
        ControlSpec::Toggle,
    )
    .with_surface(SettingSurface::settings_page(
        "lab",
        None::<String>,
        None::<String>,
    ));
    let def_b = SettingDefinition::new(
        "lab.beta",
        "lab",
        SettingValueType::Bool,
        Value::Bool(false),
        CoreLocalizedText::new("Beta"),
        ControlSpec::Toggle,
    )
    .with_surface(SettingSurface::settings_page(
        "lab",
        None::<String>,
        None::<String>,
    ));

    let mut store = SettingsStore::new();
    store.register_definition(def_a);
    store.register_definition(def_b);
    let registry = SettingsRegistry::with_default_modules();
    let mut view_state = SettingsViewState::new();

    // 修改两项 lab 设置和一项 appearance 设置。
    let _ = store.set_value("lab.alpha", Value::Bool(true));
    let _ = store.set_value("lab.beta", Value::Bool(true));
    apply_event(
        &mut store,
        &mut view_state,
        &SettingsEvent::ThemeChanged(ThemePreference::Dark),
    );
    assert!(store.is_modified_from_default("lab.alpha"));
    assert!(store.is_modified_from_default("lab.beta"));

    // 1. 单项重置（Item）。
    let item_reset_ev = SettingsActionDecoder::decode(
        super::declarative_item_reset_key("lab.alpha"),
        &store,
        &mut view_state,
        &registry,
    );
    assert_eq!(
        item_reset_ev,
        Some(SettingsEvent::DeclarativeItemResetRequested(
            "lab.alpha".to_owned()
        ))
    );
    if let Some(ev) = item_reset_ev {
        apply_event(&mut store, &mut view_state, &ev);
    }
    assert!(!store.is_modified_from_default("lab.alpha"));
    assert!(store.is_modified_from_default("lab.beta"));

    // 2. 本页重置（Domain，经二次确认弹窗）。
    apply_event(
        &mut store,
        &mut view_state,
        &SettingsEvent::ResetDomainRequested("lab".to_owned()),
    );
    assert_eq!(view_state.reset_confirm_domain(), Some("lab"));
    let confirm_domain = SettingsActionDecoder::decode(
        super::SETTINGS_RESET_CONFIRM_OK_KEY,
        &store,
        &mut view_state,
        &registry,
    );
    assert_eq!(
        confirm_domain,
        Some(SettingsEvent::ResetDomainConfirmed("lab".to_owned()))
    );
    if let Some(ev) = confirm_domain {
        apply_event(&mut store, &mut view_state, &ev);
    }
    assert!(!store.is_modified_from_default("lab.beta"));
    assert_eq!(store_theme_preference(&store), ThemePreference::Dark);
    assert!(view_state.active_modal.is_none());

    // 3. 全部重置（All，经二次确认弹窗）。
    apply_event(
        &mut store,
        &mut view_state,
        &SettingsEvent::ResetAllRequested,
    );
    assert!(view_state.is_reset_all_confirm_open());
    let confirm_all = SettingsActionDecoder::decode(
        super::SETTINGS_RESET_CONFIRM_OK_KEY,
        &store,
        &mut view_state,
        &registry,
    );
    assert_eq!(confirm_all, Some(SettingsEvent::ResetAllConfirmed));
    if let Some(ev) = confirm_all {
        apply_event(&mut store, &mut view_state, &ev);
    }
    assert_eq!(store_theme_preference(&store), ThemePreference::System);
    assert!(view_state.active_modal.is_none());
}

#[test]
fn soft_restart_three_state_banner_transitions_and_renders() {
    use serde_json::Value;
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
    };
    use unbound_settings_core::{
        ControlSpec, LocalizedText as CoreLocalizedText, SettingDefinition, SettingEffectLevel,
        SettingValueType,
    };

    let make_soft_restart_store = || {
        let mut def = SettingDefinition::new(
            "engine.gpu_backend",
            "appearance",
            SettingValueType::Bool,
            Value::Bool(false),
            CoreLocalizedText::new("GPU Backend"),
            ControlSpec::Toggle,
        );
        def.effect_level = SettingEffectLevel::SoftRestart;
        let mut s = SettingsStore::new();
        s.register_definition(def);
        s
    };

    let mut store = make_soft_restart_store();
    let registry = SettingsRegistry::with_default_modules();
    let mut view_state = SettingsViewState::new();

    assert_eq!(
        view_state.soft_restart_banner_state(&store),
        crate::SoftRestartBannerState::Hidden
    );

    // 变更 SoftRestart 项 -> PendingChanges { count: 1 }。
    apply_event(
        &mut store,
        &mut view_state,
        &SettingsEvent::DeclarativeValueChanged {
            key: "engine.gpu_backend".to_owned(),
            value: Value::Bool(true),
        },
    );
    assert_eq!(
        view_state.soft_restart_banner_state(&store),
        crate::SoftRestartBannerState::PendingChanges { count: 1 }
    );

    // 渲染提交栏并验证按钮节点存在。
    struct BannerApp {
        store: SettingsStore,
        registry: SettingsRegistry,
        view_state: SettingsViewState,
    }
    impl Application for BannerApp {
        type State = ();
        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}
        fn reduce(
            &mut self,
            _s: &mut Self::State,
            _e: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }
        fn view(&mut self, _s: &Self::State, ui: &mut ViewBuilder<'_>) {
            let cfg = super::SettingsViewConfig::default();
            let mut vs = self.view_state.clone();
            let mut hooks = super::NoopSettingsHooks;
            super::render_settings_view(
                ui,
                0x1979_0003,
                &cfg,
                &self.store,
                &mut vs,
                &self.registry,
                &mut hooks,
            );
        }
    }
    let mut render_store = make_soft_restart_store();
    let mut render_vs = SettingsViewState::new();
    apply_event(
        &mut render_store,
        &mut render_vs,
        &SettingsEvent::DeclarativeValueChanged {
            key: "engine.gpu_backend".to_owned(),
            value: Value::Bool(true),
        },
    );
    let mut rt = AppRuntime::new(
        BannerApp {
            store: render_store,
            registry: registry.clone(),
            view_state: render_vs,
        },
        unbound_math::Vec2::new(1200.0, 800.0),
    );
    let _ = rt.frame(0.016);
    assert!(
        rt.world()
            .find_key(super::SETTINGS_SOFT_RESTART_NOW_KEY)
            .is_some()
    );
    assert!(
        rt.world()
            .find_key(super::SETTINGS_SOFT_RESTART_LATER_KEY)
            .is_some()
    );
    assert!(
        rt.world()
            .find_key(super::SETTINGS_SOFT_RESTART_REVERT_KEY)
            .is_some()
    );

    // 点击「稍后」-> RestartDeferred { count: 1 }。
    let later_ev = SettingsActionDecoder::decode(
        super::SETTINGS_SOFT_RESTART_LATER_KEY,
        &store,
        &mut view_state,
        &registry,
    );
    assert_eq!(later_ev, Some(SettingsEvent::SoftRestartDeferred));
    if let Some(ev) = later_ev {
        apply_event(&mut store, &mut view_state, &ev);
    }
    assert_eq!(
        view_state.soft_restart_banner_state(&store),
        crate::SoftRestartBannerState::RestartDeferred { count: 1 }
    );

    // 撤销更改 -> 恢复默认值并回到 Hidden。
    apply_event(
        &mut store,
        &mut view_state,
        &SettingsEvent::SoftRestartRevertRequested,
    );
    assert_eq!(
        view_state.soft_restart_banner_state(&store),
        crate::SoftRestartBannerState::Hidden
    );
    assert_eq!(
        store.get_value("engine.gpu_backend"),
        Some(Value::Bool(false))
    );

    // 再次修改并完成应用 -> Applied -> 再次确认关闭回 Hidden。
    apply_event(
        &mut store,
        &mut view_state,
        &SettingsEvent::DeclarativeValueChanged {
            key: "engine.gpu_backend".to_owned(),
            value: Value::Bool(true),
        },
    );
    apply_event(
        &mut store,
        &mut view_state,
        &SettingsEvent::SoftRestartApplied,
    );
    assert_eq!(
        view_state.soft_restart_banner_state(&store),
        crate::SoftRestartBannerState::Applied
    );
    apply_event(
        &mut store,
        &mut view_state,
        &SettingsEvent::SoftRestartApplied,
    );
    assert_eq!(
        view_state.soft_restart_banner_state(&store),
        crate::SoftRestartBannerState::Hidden
    );
}

#[test]
fn unknown_fields_first_time_alert_dialog_renders_once_and_acknowledges() {
    use serde_json::Value;
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
    };

    let make_unknown_store = || {
        let mut s = SettingsStore::new();
        s.unknown_fields_mut()
            .record("legacy.obsolete_flag", Value::Bool(true));
        s
    };

    let mut store = make_unknown_store();
    assert!(store.unknown_fields().should_warn_first_time());

    let registry = SettingsRegistry::with_default_modules();
    let mut view_state = SettingsViewState::new();

    struct OverlayApp {
        store: SettingsStore,
        registry: SettingsRegistry,
        view_state: SettingsViewState,
    }
    impl Application for OverlayApp {
        type State = ();
        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}
        fn reduce(
            &mut self,
            _s: &mut Self::State,
            _e: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }
        fn view(&mut self, _s: &Self::State, ui: &mut ViewBuilder<'_>) {
            let cfg = super::SettingsViewConfig::default();
            let mut vs = self.view_state.clone();
            let mut hooks = super::NoopSettingsHooks;
            super::render_settings_view(
                ui,
                0x1979_0004,
                &cfg,
                &self.store,
                &mut vs,
                &self.registry,
                &mut hooks,
            );
        }
    }

    // 首次渲染应挂载未知字段标准告警弹窗。
    let mut rt_first = AppRuntime::new(
        OverlayApp {
            store: make_unknown_store(),
            registry: registry.clone(),
            view_state: view_state.clone(),
        },
        unbound_math::Vec2::new(1200.0, 800.0),
    );
    let _ = rt_first.frame(0.016);
    assert!(
        rt_first
            .semantics()
            .contains_text("Unrecognized settings preserved")
    );
    assert!(
        rt_first
            .world()
            .find_key(super::SETTINGS_UNKNOWN_FIELDS_ACK_KEY)
            .is_some()
    );

    // 点击「Keep and continue」确认后不再重复弹出。
    let ack_ev = SettingsActionDecoder::decode(
        super::SETTINGS_UNKNOWN_FIELDS_ACK_KEY,
        &store,
        &mut view_state,
        &registry,
    );
    assert_eq!(ack_ev, Some(SettingsEvent::UnknownFieldsAcknowledged));
    if let Some(ev) = ack_ev {
        apply_event(&mut store, &mut view_state, &ev);
    }
    assert!(!store.unknown_fields().should_warn_first_time());
    assert!(view_state.unknown_fields_acknowledged);

    let mut rt_after = AppRuntime::new(
        OverlayApp {
            store,
            registry,
            view_state,
        },
        unbound_math::Vec2::new(1200.0, 800.0),
    );
    let _ = rt_after.frame(0.016);
    assert!(
        !rt_after
            .semantics()
            .contains_text("Unrecognized settings preserved")
    );
}

#[test]
fn soft_restart_banner_geometry_contained_in_narrow_and_regular_viewports() {
    use serde_json::Value;
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
        mix_key,
    };
    use unbound_settings_core::{
        ControlSpec, LocalizedText as CoreLocalizedText, SettingDefinition, SettingEffectLevel,
        SettingValueType,
    };

    const ROOT_KEY: u64 = 0x2039_0001;
    let banner_key = mix_key(ROOT_KEY, 0x50f7_2e57);

    struct BannerGeomApp {
        store: SettingsStore,
        registry: SettingsRegistry,
        view_state: SettingsViewState,
        locale: Locale,
    }
    impl Application for BannerGeomApp {
        type State = ();
        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}
        fn reduce(
            &mut self,
            _s: &mut Self::State,
            _e: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }
        fn view(&mut self, _s: &Self::State, ui: &mut ViewBuilder<'_>) {
            let cfg = super::SettingsViewConfig {
                locale: self.locale,
                ..Default::default()
            };
            let mut vs = self.view_state.clone();
            let mut hooks = super::NoopSettingsHooks;
            super::render_settings_view(
                ui,
                ROOT_KEY,
                &cfg,
                &self.store,
                &mut vs,
                &self.registry,
                &mut hooks,
            );
        }
    }

    let make_store = || {
        let mut s = SettingsStore::new();
        let mut def1 = SettingDefinition::new(
            "engine.hw_decode",
            "appearance",
            SettingValueType::Bool,
            Value::Bool(false),
            CoreLocalizedText::new("Hardware Decode Acceleration"),
            ControlSpec::Toggle,
        );
        def1.effect_level = SettingEffectLevel::SoftRestart;
        let mut def2 = SettingDefinition::new(
            "engine.refresh_rate",
            "appearance",
            SettingValueType::Int,
            Value::from(60),
            CoreLocalizedText::new("Target Refresh Rate"),
            ControlSpec::Slider {
                min: 30.0,
                max: 240.0,
                step: 10.0,
                unit: Some("Hz".to_owned()),
            },
        );
        def2.effect_level = SettingEffectLevel::SoftRestart;
        s.register_definition(def1);
        s.register_definition(def2);
        s.capture_soft_restart_baseline();
        s
    };

    let registry = SettingsRegistry::with_default_modules();

    let assert_buttons_inside_banner =
        |rt: &AppRuntime<BannerGeomApp>, btn_keys: &[u64], label: &str| {
            let banner_node = rt
                .world()
                .find_key(banner_key)
                .unwrap_or_else(|| panic!("{label}: banner container node missing"));
            let banner_rect = rt.world().get(banner_node).unwrap().world_rect;
            assert!(
                banner_rect.size.x > 100.0 && banner_rect.size.y > 20.0,
                "{label}: degenerate banner_rect={banner_rect:?}"
            );
            for &btn_key in btn_keys {
                let btn_rect = rt
                    .widget_rect(btn_key)
                    .unwrap_or_else(|| panic!("{label}: button {btn_key:#x} rect missing"));
                assert!(
                    btn_rect.origin.x >= banner_rect.origin.x - 0.5,
                    "{label}: btn {btn_key:#x} left={} < banner left={}",
                    btn_rect.origin.x,
                    banner_rect.origin.x
                );
                assert!(
                    btn_rect.max().x <= banner_rect.max().x + 0.5,
                    "{label}: btn {btn_key:#x} right={} > banner right={}",
                    btn_rect.max().x,
                    banner_rect.max().x
                );
                assert!(
                    btn_rect.origin.y >= banner_rect.origin.y - 0.5,
                    "{label}: btn {btn_key:#x} top={} < banner top={}",
                    btn_rect.origin.y,
                    banner_rect.origin.y
                );
                assert!(
                    btn_rect.max().y <= banner_rect.max().y + 0.5,
                    "{label}: btn {btn_key:#x} bottom={} > banner bottom={}",
                    btn_rect.max().y,
                    banner_rect.max().y
                );
            }
        };

    let make_two_pending = || {
        let mut store = make_store();
        let mut vs = SettingsViewState::new();
        apply_event(
            &mut store,
            &mut vs,
            &SettingsEvent::DeclarativeValueChanged {
                key: "engine.hw_decode".to_owned(),
                value: Value::Bool(true),
            },
        );
        apply_event(
            &mut store,
            &mut vs,
            &SettingsEvent::DeclarativeValueChanged {
                key: "engine.refresh_rate".to_owned(),
                value: Value::from(120),
            },
        );
        apply_event(
            &mut store,
            &mut vs,
            &SettingsEvent::SoftRestartDetailsToggled,
        );
        (store, vs)
    };

    for viewport_width in [640.0_f32, 1000.0_f32] {
        // 1. PendingChanges (2 items, expanded)
        let (store_pending, vs_pending) = make_two_pending();
        let mut rt_pending = AppRuntime::new(
            BannerGeomApp {
                store: store_pending,
                registry: registry.clone(),
                view_state: vs_pending,
                locale: Locale::EnUs,
            },
            unbound_math::Vec2::new(viewport_width, 800.0),
        );
        let _ = rt_pending.frame(0.016);
        assert_buttons_inside_banner(
            &rt_pending,
            &[
                super::SETTINGS_SOFT_RESTART_DETAILS_TOGGLE_KEY,
                super::SETTINGS_SOFT_RESTART_REVERT_KEY,
                super::SETTINGS_SOFT_RESTART_LATER_KEY,
                super::SETTINGS_SOFT_RESTART_NOW_KEY,
            ],
            &format!("PendingChanges@{viewport_width}px"),
        );

        // 2. RestartDeferred (2 items, expanded)
        let (mut store_deferred, mut vs_deferred) = make_two_pending();
        apply_event(
            &mut store_deferred,
            &mut vs_deferred,
            &SettingsEvent::SoftRestartDeferred,
        );
        let mut rt_deferred = AppRuntime::new(
            BannerGeomApp {
                store: store_deferred,
                registry: registry.clone(),
                view_state: vs_deferred,
                locale: Locale::EnUs,
            },
            unbound_math::Vec2::new(viewport_width, 800.0),
        );
        let _ = rt_deferred.frame(0.016);
        assert_buttons_inside_banner(
            &rt_deferred,
            &[
                super::SETTINGS_SOFT_RESTART_DETAILS_TOGGLE_KEY,
                super::SETTINGS_SOFT_RESTART_REVERT_KEY,
                super::SETTINGS_SOFT_RESTART_NOW_KEY,
            ],
            &format!("RestartDeferred@{viewport_width}px"),
        );

        // 3. Applied
        let (mut store_applied, mut vs_applied) = make_two_pending();
        apply_event(
            &mut store_applied,
            &mut vs_applied,
            &SettingsEvent::SoftRestartApplied,
        );
        let mut rt_applied = AppRuntime::new(
            BannerGeomApp {
                store: store_applied,
                registry: registry.clone(),
                view_state: vs_applied,
                locale: Locale::EnUs,
            },
            unbound_math::Vec2::new(viewport_width, 800.0),
        );
        let _ = rt_applied.frame(0.016);
        assert_buttons_inside_banner(
            &rt_applied,
            &[super::SETTINGS_SOFT_RESTART_DISMISS_APPLIED_KEY],
            &format!("Applied@{viewport_width}px"),
        );
    }
}

#[test]
fn soft_restart_banner_tiered_details_sensitive_redaction_and_toggle() {
    use serde_json::Value;
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
    };
    use unbound_settings_core::{
        ControlSpec, LocalizedText as CoreLocalizedText, SelectOption, SettingDefinition,
        SettingEffectLevel, SettingValueType,
    };

    struct DetailsApp {
        store: SettingsStore,
        registry: SettingsRegistry,
        view_state: SettingsViewState,
        locale: Locale,
    }
    impl Application for DetailsApp {
        type State = ();
        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}
        fn reduce(
            &mut self,
            _s: &mut Self::State,
            _e: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }
        fn view(&mut self, _s: &Self::State, ui: &mut ViewBuilder<'_>) {
            let cfg = super::SettingsViewConfig {
                locale: self.locale,
                ..Default::default()
            };
            let mut vs = self.view_state.clone();
            let mut hooks = super::NoopSettingsHooks;
            super::render_settings_view(
                ui,
                0x2039_0002,
                &cfg,
                &self.store,
                &mut vs,
                &self.registry,
                &mut hooks,
            );
        }
    }

    let make_store = || {
        let mut s = SettingsStore::new();
        let mut toggle_def = SettingDefinition::new(
            "media.hw_decode",
            "appearance",
            SettingValueType::Bool,
            Value::Bool(false),
            CoreLocalizedText::new("Hardware Decode"),
            ControlSpec::Toggle,
        );
        toggle_def.effect_level = SettingEffectLevel::SoftRestart;

        let mut select_def = SettingDefinition::new(
            "media.renderer",
            "appearance",
            SettingValueType::String,
            Value::String("auto".to_owned()),
            CoreLocalizedText::new("Renderer Backend"),
            ControlSpec::Select {
                options: vec![
                    SelectOption::new("auto", CoreLocalizedText::new("Automatic")),
                    SelectOption::new("vulkan", CoreLocalizedText::new("Vulkan")),
                ],
            },
        );
        select_def.effect_level = SettingEffectLevel::SoftRestart;

        let mut secret_def = SettingDefinition::new(
            "media.api_secret",
            "appearance",
            SettingValueType::String,
            Value::String("old-super-secret".to_owned()),
            CoreLocalizedText::new("Media API Token"),
            ControlSpec::SecretInput { placeholder: None },
        );
        secret_def.effect_level = SettingEffectLevel::SoftRestart;
        secret_def.sensitive = true;

        s.register_definition(toggle_def);
        s.register_definition(select_def);
        s.register_definition(secret_def);
        s.capture_soft_restart_baseline();
        s
    };

    let registry = SettingsRegistry::with_default_modules();

    // 1 item: sensitive=true -> redacted as •••• → •••• without leaking secret text.
    let mut store_secret = make_store();
    let mut vs_secret = SettingsViewState::new();
    apply_event(
        &mut store_secret,
        &mut vs_secret,
        &SettingsEvent::DeclarativeValueChanged {
            key: "media.api_secret".to_owned(),
            value: Value::String("new-top-secret-token".to_owned()),
        },
    );
    let mut rt_secret = AppRuntime::new(
        DetailsApp {
            store: store_secret,
            registry: registry.clone(),
            view_state: vs_secret,
            locale: Locale::EnUs,
        },
        unbound_math::Vec2::new(1000.0, 800.0),
    );
    let _ = rt_secret.frame(0.016);
    assert!(rt_secret.semantics().contains_text("Media API Token"));
    assert!(rt_secret.semantics().contains_text("•••• → ••••"));
    assert!(!rt_secret.semantics().contains_text("old-super-secret"));
    assert!(!rt_secret.semantics().contains_text("new-top-secret-token"));
    assert!(
        rt_secret
            .world()
            .find_key(super::SETTINGS_SOFT_RESTART_DETAILS_TOGGLE_KEY)
            .is_none()
    );

    // 1-item Toggle inline summary ("Off → On").
    let mut store_single = make_store();
    let mut vs_single = SettingsViewState::new();
    apply_event(
        &mut store_single,
        &mut vs_single,
        &SettingsEvent::DeclarativeValueChanged {
            key: "media.hw_decode".to_owned(),
            value: Value::Bool(true),
        },
    );
    let mut rt_single = AppRuntime::new(
        DetailsApp {
            store: store_single,
            registry: registry.clone(),
            view_state: vs_single,
            locale: Locale::EnUs,
        },
        unbound_math::Vec2::new(1000.0, 800.0),
    );
    let _ = rt_single.frame(0.016);
    assert!(rt_single.semantics().contains_text("Hardware Decode"));
    assert!(rt_single.semantics().contains_text("Off → On"));

    // 2 items (Toggle + Select): collapsed by default, expanded via SoftRestartDetailsToggled.
    let make_two = || {
        let mut s = make_store();
        let mut vs = SettingsViewState::new();
        apply_event(
            &mut s,
            &mut vs,
            &SettingsEvent::DeclarativeValueChanged {
                key: "media.hw_decode".to_owned(),
                value: Value::Bool(true),
            },
        );
        apply_event(
            &mut s,
            &mut vs,
            &SettingsEvent::DeclarativeValueChanged {
                key: "media.renderer".to_owned(),
                value: Value::String("vulkan".to_owned()),
            },
        );
        (s, vs)
    };

    let (store_collapsed, vs_collapsed) = make_two();
    let mut rt_collapsed = AppRuntime::new(
        DetailsApp {
            store: store_collapsed,
            registry: registry.clone(),
            view_state: vs_collapsed,
            locale: Locale::EnUs,
        },
        unbound_math::Vec2::new(1000.0, 800.0),
    );
    let _ = rt_collapsed.frame(0.016);
    assert!(
        rt_collapsed
            .world()
            .find_key(super::SETTINGS_SOFT_RESTART_DETAILS_TOGGLE_KEY)
            .is_some()
    );
    assert!(
        rt_collapsed
            .semantics()
            .contains_text("2 settings require a restart")
    );
    assert!(!rt_collapsed.semantics().contains_text("Automatic → Vulkan"));

    // Decode toggle key -> SoftRestartDetailsToggled -> expanded shows both items.
    let (mut store_expanded, mut vs_expanded) = make_two();
    let toggle_ev = SettingsActionDecoder::decode(
        super::SETTINGS_SOFT_RESTART_DETAILS_TOGGLE_KEY,
        &store_expanded,
        &mut vs_expanded,
        &registry,
    );
    assert_eq!(toggle_ev, Some(SettingsEvent::SoftRestartDetailsToggled));
    apply_event(&mut store_expanded, &mut vs_expanded, &toggle_ev.unwrap());
    assert!(vs_expanded.soft_restart_details_expanded);

    let mut rt_expanded = AppRuntime::new(
        DetailsApp {
            store: store_expanded,
            registry: registry.clone(),
            view_state: vs_expanded,
            locale: Locale::EnUs,
        },
        unbound_math::Vec2::new(1000.0, 800.0),
    );
    let _ = rt_expanded.frame(0.016);
    assert!(
        rt_expanded
            .semantics()
            .contains_text("Hardware Decode: Off → On")
    );
    assert!(
        rt_expanded
            .semantics()
            .contains_text("Renderer Backend: Automatic → Vulkan")
    );

    // Defer restart -> details remain viewable in RestartDeferred state.
    let (mut store_deferred, mut vs_deferred) = make_two();
    apply_event(
        &mut store_deferred,
        &mut vs_deferred,
        &SettingsEvent::SoftRestartDetailsToggled,
    );
    apply_event(
        &mut store_deferred,
        &mut vs_deferred,
        &SettingsEvent::SoftRestartDeferred,
    );
    let mut rt_deferred = AppRuntime::new(
        DetailsApp {
            store: store_deferred,
            registry,
            view_state: vs_deferred,
            locale: Locale::EnUs,
        },
        unbound_math::Vec2::new(1000.0, 800.0),
    );
    let _ = rt_deferred.frame(0.016);
    assert!(
        rt_deferred
            .semantics()
            .contains_text("Renderer Backend: Automatic → Vulkan")
    );
}

#[test]
fn settings_view_zh_cn_renders_localized_banner_header_and_dialogs() {
    use serde_json::Value;
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
    };
    use unbound_settings_core::{
        ControlSpec, LocalizedText as CoreLocalizedText, SettingDefinition, SettingEffectLevel,
        SettingValueType,
    };

    struct ZhApp {
        store: SettingsStore,
        registry: SettingsRegistry,
        view_state: SettingsViewState,
    }
    impl Application for ZhApp {
        type State = ();
        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}
        fn reduce(
            &mut self,
            _s: &mut Self::State,
            _e: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }
        fn view(&mut self, _s: &Self::State, ui: &mut ViewBuilder<'_>) {
            let cfg = super::SettingsViewConfig {
                locale: Locale::ZhCn,
                page_footer_actions: super::SettingsPageFooterActionsConfig::all(),
                ..Default::default()
            };
            let mut vs = self.view_state.clone();
            let mut hooks = super::NoopSettingsHooks;
            super::render_settings_view(
                ui,
                0x2039_0003,
                &cfg,
                &self.store,
                &mut vs,
                &self.registry,
                &mut hooks,
            );
        }
    }

    let make_dirty_store = || {
        let mut s = SettingsStore::new();
        let mut def = SettingDefinition::new(
            "engine.gpu_backend",
            "appearance",
            SettingValueType::Bool,
            Value::Bool(false),
            CoreLocalizedText::new("GPU Backend"),
            ControlSpec::Toggle,
        );
        def.effect_level = SettingEffectLevel::SoftRestart;
        s.register_definition(def);
        s.capture_soft_restart_baseline();
        s
    };

    let zh = SettingsStrings::for_locale(Locale::ZhCn);
    let registry = SettingsRegistry::with_default_modules();

    let mut store = make_dirty_store();
    let mut vs = SettingsViewState::new();
    apply_event(
        &mut store,
        &mut vs,
        &SettingsEvent::DeclarativeValueChanged {
            key: "engine.gpu_backend".to_owned(),
            value: Value::Bool(true),
        },
    );

    let mut rt = AppRuntime::new(
        ZhApp {
            store,
            registry: registry.clone(),
            view_state: vs.clone(),
        },
        unbound_math::Vec2::new(1100.0, 800.0),
    );
    let _ = rt.frame(0.016);

    // Banner & Header action slot must render ZhCn strings with zero hardcoded English.
    for expected in [
        zh.soft_restart_badge_required,
        zh.soft_restart_btn_revert,
        zh.soft_restart_btn_later,
        zh.soft_restart_btn_restart_now,
        zh.header_unsaved_badge,
        zh.header_btn_import,
        zh.header_btn_export,
        zh.header_btn_reset_page,
        zh.header_btn_reset_all,
    ] {
        assert!(
            rt.semantics().contains_text(expected),
            "ZhCn view missing localized label: {expected}"
        );
    }
    for forbidden_en in [
        "Restart required",
        "Revert changes",
        "Later",
        "Restart now",
        "Unsaved",
        "Import",
        "Export",
        "Reset page",
        "Reset all",
    ] {
        assert!(
            !rt.semantics().contains_text(forbidden_en),
            "ZhCn view leaked hardcoded English: {forbidden_en}"
        );
    }

    // Confirmation dialog (Reset all) renders ZhCn title and buttons.
    let store_modal = make_dirty_store();
    vs.open_reset_all_confirm();
    let mut rt_modal = AppRuntime::new(
        ZhApp {
            store: store_modal,
            registry,
            view_state: vs,
        },
        unbound_math::Vec2::new(1100.0, 800.0),
    );
    let _ = rt_modal.frame(0.016);
    assert!(
        rt_modal
            .semantics()
            .contains_text(zh.dialog_reset_all_title)
    );
    assert!(rt_modal.semantics().contains_text(zh.dialog_btn_cancel));
    assert!(!rt_modal.semantics().contains_text("Reset all settings?"));
    assert!(!rt_modal.semantics().contains_text("Cancel"));
}

#[test]
fn minimal_sticky_header_purity_and_scroll_ownership_across_six_states() {
    use serde_json::Value;
    use unbound_app::settings::SettingsPage;
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
        mix_key,
    };
    use unbound_icons::FluentIcon;
    use unbound_math::Vec2;
    use unbound_settings_core::{
        ControlSpec, LocalizedText as CoreLocalizedText, SettingDefinition, SettingEffectLevel,
        SettingValueType,
    };
    use unbound_widgets::{AlertDesc, Severity};
    use unbound_world::{NodeId, UiWorld};

    const ROOT_KEY: u64 = 0x2124_0001;
    const HOST_TOP_BANNER_KEY: u64 = 0x2124_b001;
    const SUBPAGE_BODY_KEY: u64 = 0x2124_50b9;

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum ExpectedHeaderKind {
        SingleTitle,
        BackAndBreadcrumb,
    }

    fn is_descendant_of(world: &UiWorld, mut node_id: NodeId, ancestor_id: NodeId) -> bool {
        while let Some(node) = world.get(node_id) {
            if node_id == ancestor_id {
                return true;
            }
            if node.parent == node_id {
                break;
            }
            node_id = node.parent;
        }
        false
    }

    fn collect_subtree(world: &UiWorld, root: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            out.push(id);
            for child in world.children(id) {
                stack.push(child);
            }
        }
        out
    }

    fn assert_minimal_header_purity(
        world: &UiWorld,
        root_key: u64,
        expected: ExpectedHeaderKind,
        label: &str,
    ) {
        // 1. 严禁存在滚动区外固定横幅容器 0xc017_ba11 / 0xc017_ba12。
        assert!(
            world.find_key(mix_key(root_key, 0xc017_ba11)).is_none(),
            "[{label}] forbidden banner_wrap (0xc017_ba11) must not exist"
        );
        assert!(
            world.find_key(mix_key(root_key, 0xc017_ba12)).is_none(),
            "[{label}] forbidden banner_wrap inner (0xc017_ba12) must not exist"
        );

        // 2. 冻结头容器 0xc017_a001 必须存在，且其子树内绝不包含任何迁出元素。
        let header_wrap = world
            .find_key(mix_key(root_key, 0xc017_a001))
            .unwrap_or_else(|| panic!("[{label}] header_wrap (0xc017_a001) must exist"));
        for (name, forbidden_key) in [
            ("SoftRestart banner", mix_key(root_key, 0x50f7_2e57)),
            ("Host PageTopBanner", HOST_TOP_BANNER_KEY),
            ("module_subtitle", mix_key(root_key, 0xc017_50b1)),
            ("search_summary", mix_key(root_key, 0x5ea2_c010)),
            ("page_footer_actions", mix_key(root_key, 0xc017_f007)),
            ("dirty_badge", super::SETTINGS_PAGE_FOOTER_DIRTY_BADGE_KEY),
            ("export_btn", super::SETTINGS_PAGE_FOOTER_EXPORT_KEY),
            ("import_btn", super::SETTINGS_PAGE_FOOTER_IMPORT_KEY),
            ("reset_page_btn", super::SETTINGS_PAGE_FOOTER_RESET_PAGE_KEY),
            ("reset_all_btn", super::SETTINGS_PAGE_FOOTER_RESET_ALL_KEY),
            ("preview_card", mix_key(mix_key(root_key, 0xc017_a003), 0x1)),
        ] {
            if let Some(node_id) = world.find_key(forbidden_key) {
                assert!(
                    !is_descendant_of(world, node_id, header_wrap),
                    "[{label}] {name} must never be inside sticky header_wrap"
                );
            }
        }

        // 3. 冻结头内部子树严格纯净：仅含单行大标题或「返回按钮 + 面包屑」。
        let header_row = world
            .find_key(mix_key(root_key, 0x4ead_0001))
            .unwrap_or_else(|| panic!("[{label}] header row (0x4ead_0001) must exist"));
        assert!(
            is_descendant_of(world, header_row, header_wrap),
            "[{label}] header row must sit inside header_wrap"
        );
        let row_children: Vec<NodeId> = world.children(header_row).collect();
        match expected {
            ExpectedHeaderKind::SingleTitle => {
                assert_eq!(
                    row_children.len(),
                    1,
                    "[{label}] sticky header row must have exactly 1 title child, got {}",
                    row_children.len()
                );
                let title_id = world
                    .find_key(mix_key(mix_key(root_key, 0x4ead_0001), 0x1))
                    .unwrap_or_else(|| panic!("[{label}] single title text node must exist"));
                assert_eq!(row_children[0], title_id);
                assert_eq!(
                    world.children(title_id).count(),
                    0,
                    "[{label}] single title node must have zero children"
                );
                // 宽屏侧栏承载搜索框（#2871）后，右侧 header_wrap 子树节点数恒为 4：header_wrap -> readable_column -> header_row -> title_text。
                assert_eq!(
                    collect_subtree(world, header_wrap).len(),
                    4,
                    "[{label}] sticky header_wrap subtree must stay strictly minimal (4 nodes with sidebar search bar)"
                );
            }
            ExpectedHeaderKind::BackAndBreadcrumb => {
                assert_eq!(
                    row_children.len(),
                    1,
                    "[{label}] subpage sticky header row must wrap Back + Breadcrumb in 1 row"
                );
                let inner_row = world
                    .find_key(mix_key(mix_key(root_key, 0x4ead_0001), 0x3))
                    .unwrap_or_else(|| panic!("[{label}] subpage inner row must exist"));
                assert_eq!(row_children[0], inner_row);
                let inner_children: Vec<NodeId> = world.children(inner_row).collect();
                assert_eq!(
                    inner_children.len(),
                    2,
                    "[{label}] subpage sticky header must contain only Back button + Breadcrumb header"
                );
                let back_id = world
                    .find_key(encode_action_key(super::KIND_NAV_BACK, 0))
                    .unwrap_or_else(|| panic!("[{label}] Back button must exist"));
                let breadcrumb_id = world
                    .find_key(super::SETTINGS_BREADCRUMB_HEADER_KEY)
                    .unwrap_or_else(|| panic!("[{label}] Breadcrumb header must exist"));
                let back_slot_children: Vec<_> = world.children(inner_children[0]).collect();
                assert!(
                    inner_children[0] == back_id || back_slot_children == [back_id],
                    "[{label}] first child of subpage header must be Back button or its wrapper"
                );
                assert_eq!(inner_children[1], breadcrumb_id);
            }
        }
    }

    struct TestHooks {
        emit_host_banner: bool,
    }

    impl super::SettingsRenderHooks for TestHooks {
        fn render_slot(
            &mut self,
            page: &mut SettingsPage<'_, '_>,
            slot: super::SettingsExtensionSlot<'_>,
            _store: &SettingsStore,
        ) {
            if self.emit_host_banner && slot == super::SettingsExtensionSlot::PageTopBanner {
                page.alert(
                    HOST_TOP_BANNER_KEY,
                    AlertDesc::message(
                        Severity::Info,
                        "Host Banner",
                        "Host staged banner inside scroll container",
                    ),
                );
            }
        }

        fn subpage_title(
            &self,
            _module_id: &SettingsModuleId,
            subpage_id: &str,
            _locale: Locale,
        ) -> Option<String> {
            (subpage_id == "detail").then(|| "Detail Subpage".to_owned())
        }

        fn render_subpage(
            &mut self,
            page: &mut SettingsPage<'_, '_>,
            _module_id: &SettingsModuleId,
            subpage_id: &str,
            _store: &SettingsStore,
        ) -> bool {
            if subpage_id != "detail" {
                return false;
            }
            page.section(SUBPAGE_BODY_KEY, "Subpage Details", |sec| {
                for idx in 0..8u64 {
                    sec.card(
                        mix_key(SUBPAGE_BODY_KEY, idx + 1),
                        unbound_app::settings::SettingsIconSlot::fluent(FluentIcon::Settings),
                        format!("Subpage item {idx}"),
                        "Detail description",
                        |_, _| {},
                    );
                }
            });
            true
        }
    }

    struct MinimalHeaderTestApp {
        store: SettingsStore,
        registry: SettingsRegistry,
        view_state: SettingsViewState,
        page_footer_actions: super::SettingsPageFooterActionsConfig,
        emit_host_banner: bool,
    }

    impl Application for MinimalHeaderTestApp {
        type State = (SettingsViewState, SettingsRegistry, f32, f32);

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            (self.view_state.clone(), self.registry.clone(), 0.0, 0.0)
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::ScrollChanged { target, offset, .. } = event {
                let cfg = super::SettingsViewConfig::new(Locale::EnUs);
                let content_id = cfg
                    .resolve_content_scroll_target(state.0.current_route_id())
                    .0;
                let search_id = cfg
                    .resolve_search_results_scroll_target(&state.0.search_query)
                    .0;
                if target == content_id {
                    state.2 = offset.y;
                } else if target == search_id {
                    state.3 = offset.y;
                }
                return EventOutcome::new(DirtyFlags::PAINT);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let cfg = super::SettingsViewConfig::new(Locale::EnUs)
                .with_search_result_mode(super::SettingsSearchResultMode::DropdownAndFullPage)
                .with_page_footer_actions(self.page_footer_actions);
            let mut vs = state.0.clone();
            let mut hooks = TestHooks {
                emit_host_banner: self.emit_host_banner,
            };
            super::render_settings_view(
                ui,
                ROOT_KEY,
                &cfg,
                &self.store,
                &mut vs,
                &state.1,
                &mut hooks,
            );
        }
    }

    fn make_store_with_soft_restart(trigger_pending: bool) -> SettingsStore {
        let mut s = SettingsStore::new();
        let mut def = SettingDefinition::new(
            "engine.render_pipeline",
            "appearance",
            SettingValueType::Bool,
            Value::Bool(false),
            CoreLocalizedText::new("Render Pipeline"),
            ControlSpec::Toggle,
        );
        def.effect_level = SettingEffectLevel::SoftRestart;
        s.register_definition(def);
        s.capture_soft_restart_baseline();
        if trigger_pending {
            let mut vs = SettingsViewState::new();
            apply_event(
                &mut s,
                &mut vs,
                &SettingsEvent::DeclarativeValueChanged {
                    key: "engine.render_pipeline".to_owned(),
                    value: Value::Bool(true),
                },
            );
        }
        s
    }

    /// 复用 `unbound_app::testing::assert_scroll_shifts_nodes_visually` 校验冻结头与
    /// 滚动区目标节点的屏幕坐标位移，并补充断言 `ScrollChanged` 事件偏移与运行时一致。
    fn assert_scroll_shifts_nodes_visually(
        rt: &mut AppRuntime<MinimalHeaderTestApp>,
        header_wrap_key: u64,
        scroll_key: u64,
        is_search: bool,
        targets: &[(&str, u64)],
        label: &str,
    ) -> unbound_math::Rect {
        let verified = unbound_app::testing::assert_scroll_shifts_nodes_visually(
            rt,
            header_wrap_key,
            scroll_key,
            targets,
            label,
        );
        let event_offset_y = if is_search {
            rt.state().3
        } else {
            rt.state().2
        };
        assert!(
            (verified.scroll_offset_y - event_offset_y).abs() < 0.5,
            "[{label}] runtime scroll_offset ({}) must match ScrollChanged event ({event_offset_y})",
            verified.scroll_offset_y
        );
        verified.header_screen_rect
    }

    let registry = SettingsRegistry::with_default_modules();
    let header_wrap_key = mix_key(ROOT_KEY, 0xc017_a001);
    let footer_wrap_key = mix_key(ROOT_KEY, 0xc017_f007);
    let preview_card_key = mix_key(mix_key(ROOT_KEY, 0xc017_a003), 0x1);
    let soft_banner_key = mix_key(ROOT_KEY, 0x50f7_2e57);
    let subtitle_key = mix_key(ROOT_KEY, 0xc017_50b1);
    let search_summary_key = mix_key(ROOT_KEY, 0x5ea2_c010);
    let viewport = Vec2::new(1280.0, 420.0);

    // 1. 默认态：极简单行大标题，空态 SoftRestart::Hidden 与空 PageTopBanner 零占位，
    //    默认页尾仅呈现本页重置（无脏态徽章、无导入导出/全局重置），
    //    预览卡与页尾均位于滚动容器内且屏幕 Y 坐标随滚动精确上移，冻结头位于滚动视口上方且绝对静止。
    let mut rt_default = AppRuntime::new(
        MinimalHeaderTestApp {
            store: SettingsStore::default(),
            registry: registry.clone(),
            view_state: SettingsViewState::new(),
            page_footer_actions: super::SettingsPageFooterActionsConfig::default(),
            emit_host_banner: false,
        },
        viewport,
    );
    let _ = rt_default.frame(0.0);
    assert_minimal_header_purity(
        rt_default.world(),
        ROOT_KEY,
        ExpectedHeaderKind::SingleTitle,
        "default",
    );
    assert!(
        rt_default.world().find_key(soft_banner_key).is_none(),
        "[default] SoftRestart::Hidden must not render any placeholder node"
    );
    assert!(
        rt_default.world().find_key(HOST_TOP_BANNER_KEY).is_none(),
        "[default] empty PageTopBanner must not render any placeholder node"
    );
    assert!(
        rt_default
            .world()
            .find_key(super::SETTINGS_PAGE_FOOTER_RESET_PAGE_KEY)
            .is_some()
    );
    assert!(
        rt_default
            .world()
            .find_key(super::SETTINGS_PAGE_FOOTER_DIRTY_BADGE_KEY)
            .is_none()
    );
    assert!(
        rt_default
            .world()
            .find_key(super::SETTINGS_PAGE_FOOTER_IMPORT_KEY)
            .is_none()
    );
    assert!(
        rt_default
            .world()
            .find_key(super::SETTINGS_PAGE_FOOTER_EXPORT_KEY)
            .is_none()
    );
    assert!(
        rt_default
            .world()
            .find_key(super::SETTINGS_PAGE_FOOTER_RESET_ALL_KEY)
            .is_none()
    );
    assert!(
        rt_default.world().find_key(preview_card_key).is_none(),
        "[default] Appearance must omit redundant standalone hero preview card"
    );
    let first_card_key = mix_key(mix_key(ROOT_KEY, 0xa99e_a200), 0x102);
    let default_card_y_before = rt_default.widget_rect(first_card_key).unwrap().origin.y;
    let default_footer_y_before = rt_default.widget_rect(footer_wrap_key).unwrap().origin.y;
    assert!(default_footer_y_before > default_card_y_before);
    let test_cfg = super::SettingsViewConfig::new(Locale::EnUs);
    let default_scroll_key = test_cfg
        .resolve_content_scroll_target(rt_default.state().0.current_route_id())
        .0;
    let default_header_rect_before = assert_scroll_shifts_nodes_visually(
        &mut rt_default,
        header_wrap_key,
        default_scroll_key,
        false,
        &[
            ("first_card", first_card_key),
            ("page_footer_actions", footer_wrap_key),
        ],
        "default",
    );

    // 2. 脏态（store.is_dirty() == true）：脏态徽章与本页重置均位于滚动容器底部并随滚动上移，冻结头零污染。
    let mut dirty_store = SettingsStore::default();
    let mut dirty_vs = SettingsViewState::new();
    apply_event(
        &mut dirty_store,
        &mut dirty_vs,
        &SettingsEvent::ThemeChanged(ThemePreference::Dark),
    );
    assert!(dirty_store.is_dirty());
    let mut rt_dirty = AppRuntime::new(
        MinimalHeaderTestApp {
            store: dirty_store,
            registry: registry.clone(),
            view_state: dirty_vs,
            page_footer_actions: super::SettingsPageFooterActionsConfig::default(),
            emit_host_banner: false,
        },
        viewport,
    );
    let _ = rt_dirty.frame(0.0);
    assert_minimal_header_purity(
        rt_dirty.world(),
        ROOT_KEY,
        ExpectedHeaderKind::SingleTitle,
        "dirty",
    );
    let dirty_scroll_key = test_cfg
        .resolve_content_scroll_target(rt_dirty.state().0.current_route_id())
        .0;
    let _ = assert_scroll_shifts_nodes_visually(
        &mut rt_dirty,
        header_wrap_key,
        dirty_scroll_key,
        false,
        &[
            ("dirty_badge", super::SETTINGS_PAGE_FOOTER_DIRTY_BADGE_KEY),
            ("page_footer_actions", footer_wrap_key),
        ],
        "dirty",
    );

    // 3. SoftRestart::Pending 态 + 宿主 PageTopBanner：两者均位于滚动区首部并随滚动偏移同步位移。
    let mut rt_soft = AppRuntime::new(
        MinimalHeaderTestApp {
            store: make_store_with_soft_restart(true),
            registry: registry.clone(),
            view_state: SettingsViewState::new(),
            page_footer_actions: super::SettingsPageFooterActionsConfig::default(),
            emit_host_banner: true,
        },
        viewport,
    );
    let _ = rt_soft.frame(0.0);
    assert_minimal_header_purity(
        rt_soft.world(),
        ROOT_KEY,
        ExpectedHeaderKind::SingleTitle,
        "soft_restart_pending",
    );
    let soft_banner_rect = rt_soft.widget_rect(soft_banner_key).unwrap();
    let host_banner_rect = rt_soft.widget_rect(HOST_TOP_BANNER_KEY).unwrap();
    assert!(
        soft_banner_rect.origin.y + soft_banner_rect.size.y <= host_banner_rect.origin.y + 0.5,
        "[soft_restart] SoftRestart banner must precede host PageTopBanner inside scroll container"
    );
    let soft_scroll_key = test_cfg
        .resolve_content_scroll_target(rt_soft.state().0.current_route_id())
        .0;
    let _ = assert_scroll_shifts_nodes_visually(
        &mut rt_soft,
        header_wrap_key,
        soft_scroll_key,
        false,
        &[
            ("soft_restart_banner", soft_banner_key),
            ("host_top_banner", HOST_TOP_BANNER_KEY),
        ],
        "soft_restart_pending",
    );

    // 4. 含 module_subtitle 态：描述文字严格位于滚动区首部（在 PageTopBanner 之后、首张卡片之前），冻结头零副标题。
    let mut rt_sub = AppRuntime::new(
        MinimalHeaderTestApp {
            store: SettingsStore::default(),
            registry: registry.clone(),
            view_state: SettingsViewState::new(),
            page_footer_actions: super::SettingsPageFooterActionsConfig::default(),
            emit_host_banner: true,
        },
        viewport,
    );
    let _ = rt_sub.frame(0.0);
    assert_minimal_header_purity(
        rt_sub.world(),
        ROOT_KEY,
        ExpectedHeaderKind::SingleTitle,
        "module_subtitle",
    );
    let sub_host_banner_rect = rt_sub.widget_rect(HOST_TOP_BANNER_KEY).unwrap();
    let subtitle_rect = rt_sub.widget_rect(subtitle_key).unwrap();
    assert!(
        rt_sub.world().find_key(preview_card_key).is_none(),
        "[module_subtitle] Appearance must omit redundant standalone hero preview card"
    );
    let sub_first_card_rect = rt_sub
        .widget_rect(first_card_key)
        .expect("[module_subtitle] first Appearance card must render");
    assert!(
        sub_host_banner_rect.origin.y + sub_host_banner_rect.size.y <= subtitle_rect.origin.y + 0.5,
        "[module_subtitle] subtitle must follow host PageTopBanner"
    );
    assert!(
        subtitle_rect.origin.y + subtitle_rect.size.y <= sub_first_card_rect.origin.y + 0.5,
        "[module_subtitle] subtitle must precede first content block"
    );
    let sub_scroll_key = test_cfg
        .resolve_content_scroll_target(rt_sub.state().0.current_route_id())
        .0;
    let _ = assert_scroll_shifts_nodes_visually(
        &mut rt_sub,
        header_wrap_key,
        sub_scroll_key,
        false,
        &[
            ("host_top_banner", HOST_TOP_BANNER_KEY),
            ("module_subtitle", subtitle_key),
            ("first_card", first_card_key),
        ],
        "module_subtitle",
    );

    // 5. 二级子页态：冻结头仅含「返回按钮 + 面包屑」，零描述文字与操作槽，子页正文位于滚动区内并随滚动上移。
    let mut subpage_vs = SettingsViewState::new();
    subpage_vs.subpage_stack.push("detail".to_owned());
    let mut rt_subpage = AppRuntime::new(
        MinimalHeaderTestApp {
            store: SettingsStore::default(),
            registry: registry.clone(),
            view_state: subpage_vs,
            page_footer_actions: super::SettingsPageFooterActionsConfig::default(),
            emit_host_banner: false,
        },
        viewport,
    );
    let _ = rt_subpage.frame(0.0);
    assert_minimal_header_purity(
        rt_subpage.world(),
        ROOT_KEY,
        ExpectedHeaderKind::BackAndBreadcrumb,
        "subpage",
    );
    assert!(
        rt_subpage.world().find_key(subtitle_key).is_none(),
        "[subpage] module_subtitle must not render on subpages"
    );
    let subpage_scroll_key = test_cfg
        .resolve_content_scroll_target(rt_subpage.state().0.current_route_id())
        .0;
    let _ = assert_scroll_shifts_nodes_visually(
        &mut rt_subpage,
        header_wrap_key,
        subpage_scroll_key,
        false,
        &[("subpage_body", SUBPAGE_BODY_KEY)],
        "subpage",
    );

    // 6. 全页搜索态：与顶层模块页共享同一极简冻结大标题容器（零高度跳变），
    //    SoftRestart / PageTopBanner / 搜索命中摘要均位于搜索滚动容器内部并随滚动同步位移。
    let mut search_vs = SettingsViewState::new();
    search_vs.search_query = "a".to_owned();
    let mut rt_search = AppRuntime::new(
        MinimalHeaderTestApp {
            store: make_store_with_soft_restart(true),
            registry,
            view_state: search_vs,
            page_footer_actions: super::SettingsPageFooterActionsConfig::default(),
            emit_host_banner: true,
        },
        viewport,
    );
    let _ = rt_search.frame(0.0);
    assert_minimal_header_purity(
        rt_search.world(),
        ROOT_KEY,
        ExpectedHeaderKind::SingleTitle,
        "full_page_search",
    );
    let search_scroll_key = test_cfg
        .resolve_search_results_scroll_target(&rt_search.state().0.search_query)
        .0;
    let search_header_rect_before = assert_scroll_shifts_nodes_visually(
        &mut rt_search,
        header_wrap_key,
        search_scroll_key,
        true,
        &[
            ("search_summary", search_summary_key),
            ("soft_restart_banner", soft_banner_key),
            ("host_top_banner", HOST_TOP_BANNER_KEY),
        ],
        "full_page_search",
    );
    assert!(
        (search_header_rect_before.size.y - default_header_rect_before.size.y).abs() < 0.5,
        "[full_page_search] sticky header height ({}) must match regular module page ({}) with zero jump",
        search_header_rect_before.size.y,
        default_header_rect_before.size.y
    );
}

#[test]
fn reusable_backup_and_reset_section_renders_in_scroll_and_decodes_events() {
    use unbound_app::settings::SettingsPage;
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
        mix_key,
    };
    use unbound_math::Vec2;
    use unbound_world::{NodeId, UiWorld};

    const ROOT_KEY: u64 = 0x2124_0002;
    const BACKUP_SECTION_KEY: u64 = 0x2124_5ec0;

    fn is_descendant_of(world: &UiWorld, mut node_id: NodeId, ancestor_id: NodeId) -> bool {
        while let Some(node) = world.get(node_id) {
            if node_id == ancestor_id {
                return true;
            }
            if node.parent == node_id {
                break;
            }
            node_id = node.parent;
        }
        false
    }

    struct BackupSlotHooks;
    impl super::SettingsRenderHooks for BackupSlotHooks {
        fn render_slot(
            &mut self,
            page: &mut SettingsPage<'_, '_>,
            slot: super::SettingsExtensionSlot<'_>,
            store: &SettingsStore,
        ) {
            if slot
                == super::SettingsExtensionSlot::ModuleFooterSections(
                    BuiltinSettingsModule::Storage,
                )
            {
                let strings = SettingsStrings::for_locale(Locale::EnUs);
                super::render_settings_backup_and_reset_section(
                    page,
                    BACKUP_SECTION_KEY,
                    store,
                    &strings,
                );
            }
        }
    }

    struct BackupSectionApp {
        store: SettingsStore,
    }
    impl Application for BackupSectionApp {
        type State = (SettingsViewState, SettingsRegistry);
        fn init(&mut self, _: &mut AppContext) -> Self::State {
            let mut vs = SettingsViewState::new();
            vs.active_module = SettingsModuleId::Builtin(BuiltinSettingsModule::Storage);
            (vs, SettingsRegistry::with_default_modules())
        }
        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }
        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            // 同时启用 SettingsPageFooterActionsConfig::all() 与可复用备份重置卡片组，验证两者零节点键冲突。
            let cfg = super::SettingsViewConfig::new(Locale::EnUs)
                .with_page_footer_actions(super::SettingsPageFooterActionsConfig::all());
            let mut vs = state.0.clone();
            let mut hooks = BackupSlotHooks;
            super::render_settings_view(
                ui,
                ROOT_KEY,
                &cfg,
                &self.store,
                &mut vs,
                &state.1,
                &mut hooks,
            );
        }
    }

    let make_modified_store = || {
        let mut s = SettingsStore::default();
        let mut tmp_vs = SettingsViewState::new();
        apply_event(
            &mut s,
            &mut tmp_vs,
            &SettingsEvent::ThemeChanged(ThemePreference::Dark),
        );
        s
    };

    let mut rt = AppRuntime::new(
        BackupSectionApp {
            store: make_modified_store(),
        },
        Vec2::new(1280.0, 900.0),
    );
    let _ = rt.frame(0.0);

    let scroll_id = rt
        .world()
        .find_key(
            super::SettingsViewConfig::new(Locale::EnUs)
                .resolve_content_scroll_target(rt.state().0.current_route_id())
                .0,
        )
        .expect("storage content scroll node");
    let header_wrap_id = rt
        .world()
        .find_key(mix_key(ROOT_KEY, 0xc017_a001))
        .expect("sticky header_wrap");

    for (label, key) in [
        ("backup section", BACKUP_SECTION_KEY),
        (
            "backup import button",
            super::keys::SETTINGS_BACKUP_SECTION_IMPORT_KEY,
        ),
        (
            "backup export button",
            super::keys::SETTINGS_BACKUP_SECTION_EXPORT_KEY,
        ),
        (
            "backup reset all button",
            super::keys::SETTINGS_BACKUP_SECTION_RESET_ALL_KEY,
        ),
        (
            "footer import button",
            super::SETTINGS_PAGE_FOOTER_IMPORT_KEY,
        ),
        (
            "footer export button",
            super::SETTINGS_PAGE_FOOTER_EXPORT_KEY,
        ),
        (
            "footer reset all button",
            super::SETTINGS_PAGE_FOOTER_RESET_ALL_KEY,
        ),
    ] {
        let id = rt
            .world()
            .find_key(key)
            .unwrap_or_else(|| panic!("{label} must render without key collision"));
        assert!(
            is_descendant_of(rt.world(), id, scroll_id),
            "{label} must live inside content scroll container"
        );
        assert!(
            !is_descendant_of(rt.world(), id, header_wrap_id),
            "{label} must never live inside sticky header_wrap"
        );
    }

    let mut store = make_modified_store();
    let mut vs = SettingsViewState::new();
    vs.active_module = SettingsModuleId::Builtin(BuiltinSettingsModule::Storage);
    let registry = SettingsRegistry::with_default_modules();
    assert_eq!(
        SettingsActionDecoder::decode(
            super::keys::SETTINGS_BACKUP_SECTION_IMPORT_KEY,
            &store,
            &mut vs,
            &registry,
        ),
        Some(SettingsEvent::ImportSettingsRequested)
    );
    assert_eq!(
        SettingsActionDecoder::decode(
            super::keys::SETTINGS_BACKUP_SECTION_EXPORT_KEY,
            &store,
            &mut vs,
            &registry,
        ),
        Some(SettingsEvent::ExportSettingsRequested)
    );
    let reset_all_ev = SettingsActionDecoder::decode(
        super::keys::SETTINGS_BACKUP_SECTION_RESET_ALL_KEY,
        &store,
        &mut vs,
        &registry,
    );
    assert_eq!(reset_all_ev, Some(SettingsEvent::ResetAllRequested));
    apply_event(&mut store, &mut vs, &reset_all_ev.unwrap());
    assert_eq!(
        vs.active_modal.as_deref(),
        Some(crate::MODAL_ID_CONFIRM_RESET_ALL),
        "ResetAllRequested from backup/reset card group must open standardized confirmation modal"
    );

    assert_eq!(
        SettingsActionDecoder::decode(
            super::SETTINGS_PAGE_FOOTER_RESET_PAGE_KEY,
            &store,
            &mut vs,
            &registry,
        ),
        Some(SettingsEvent::ResetDomainRequested("storage".to_owned()))
    );
}

#[test]
fn composite_module_has_modified_settings_expands_child_builtins() {
    let mut registry = SettingsRegistry::empty();
    let composite_id = SettingsModuleId::Custom("personalization_bundle".to_owned());
    registry.register_module(crate::SettingsModuleDescriptor::composite(
        "personalization_bundle",
        vec![
            BuiltinSettingsModule::Appearance,
            BuiltinSettingsModule::Display,
        ],
        crate::LocalizedText::new("Personalization Bundle"),
        crate::LocalizedText::new("Combined appearance and display settings"),
        unbound_icons::FluentIcon::Settings,
    ));

    let mut store = SettingsStore::default();
    assert!(
        !super::header::module_has_modified_settings(&store, &composite_id, &registry),
        "unmodified composite module must report no modified settings"
    );

    let mut vs = SettingsViewState::new();
    apply_event(
        &mut store,
        &mut vs,
        &SettingsEvent::ThemeChanged(ThemePreference::Dark),
    );
    assert!(
        super::header::module_has_modified_settings(&store, &composite_id, &registry),
        "composite module must detect modifications in its child builtin Appearance domain"
    );
}

#[test]
fn settings_list_flip_search_shortcuts_and_mirror_rules_render_cleanly() {
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
    };

    struct FlipTestApp {
        store: SettingsStore,
        registry: SettingsRegistry,
        view_state: SettingsViewState,
    }

    impl Application for FlipTestApp {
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
        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let cfg = super::SettingsViewConfig::default();
            let mut hooks = super::NoopSettingsHooks;
            super::render_settings_view(
                ui,
                0x2090_0001,
                &cfg,
                &self.store,
                &mut self.view_state,
                &self.registry,
                &mut hooks,
            );
        }
    }

    let registry = SettingsRegistry::with_default_modules();

    // 1. 全页搜索结果列表过滤：验证 ViewBuilder::list_with_config 渲染无冲突。
    let mut vs_search = SettingsViewState::new();
    vs_search.search_query = "theme".to_owned();
    let mut rt_search = AppRuntime::new(
        FlipTestApp {
            store: SettingsStore::new(),
            registry: registry.clone(),
            view_state: vs_search,
        },
        unbound_math::Vec2::new(1100.0, 800.0),
    );
    let _ = rt_search.frame(0.016);

    // 2. 快捷键页面过滤：切至 Shortcuts 页并带过滤词验证 ViewBuilder::list_with_config。
    let mut vs_shortcuts = SettingsViewState::new();
    vs_shortcuts.active_module = SettingsModuleId::Builtin(BuiltinSettingsModule::Shortcuts);
    vs_shortcuts.shortcuts_runtime.enabled = true;
    vs_shortcuts.shortcuts_runtime.search_query = "save".to_owned();
    vs_shortcuts.shortcuts_search_input = "save".to_owned();
    let mut rt_shortcuts = AppRuntime::new(
        FlipTestApp {
            store: SettingsStore::new(),
            registry: registry.clone(),
            view_state: vs_shortcuts,
        },
        unbound_math::Vec2::new(1100.0, 800.0),
    );
    let _ = rt_shortcuts.frame(0.016);

    // 3. 网络镜像源列表：切至 Network 页验证非拖拽期 ViewBuilder::list_with_config 与抓手共存。
    let mut vs_net = SettingsViewState::new();
    vs_net.active_module = SettingsModuleId::Builtin(BuiltinSettingsModule::Network);
    let mut rt_net = AppRuntime::new(
        FlipTestApp {
            store: SettingsStore::new(),
            registry,
            view_state: vs_net,
        },
        unbound_math::Vec2::new(1100.0, 800.0),
    );
    let _ = rt_net.frame(0.016);
}

#[test]
fn settings_content_scroll_isolated_per_route_and_ephemeral() {
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
    };
    use unbound_math::Vec2;
    use unbound_widgets::ScrollPersistence;

    use crate::module::{BuiltinSettingsModule, SettingsModuleId, SettingsRegistry};
    use unbound_settings_core::SettingsStore;

    const ROOT_KEY: u64 = 0x5E77_0151_0001;

    struct RouteScrollApp {
        registry: SettingsRegistry,
        view_state: SettingsViewState,
    }

    impl Application for RouteScrollApp {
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

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let cfg = super::SettingsViewConfig::new(Locale::EnUs)
                .with_search_result_mode(super::SettingsSearchResultMode::DropdownAndFullPage);
            let mut vs = state.1.clone();
            let mut hooks = super::NoopSettingsHooks;
            super::render_settings_view(
                ui, ROOT_KEY, &cfg, &state.0, &mut vs, &state.2, &mut hooks,
            );
        }
    }

    let cfg = super::SettingsViewConfig::new(Locale::EnUs)
        .with_search_result_mode(super::SettingsSearchResultMode::DropdownAndFullPage);
    let mut rt = AppRuntime::new(
        RouteScrollApp {
            registry: SettingsRegistry::with_default_modules(),
            view_state: SettingsViewState::new(),
        },
        Vec2::new(1280.0, 420.0),
    );
    let _ = rt.frame(0.0);

    // 1. 初始页（Appearance）向下滚动并确认持久化策略为 Ephemeral。
    let appearance_route = rt.state().1.current_route_id();
    let (appearance_scroll_id, appearance_persist) =
        cfg.resolve_content_scroll_target(appearance_route);
    assert_eq!(appearance_persist, ScrollPersistence::Ephemeral);
    assert!(
        rt.scroll_areas()
            .iter()
            .any(|area| area.id == appearance_scroll_id
                && area.persistence == ScrollPersistence::Ephemeral),
        "Appearance content scroll area must register Ephemeral persistence"
    );
    rt.context_mut()
        .set_scroll_offset(appearance_scroll_id, Vec2::new(0.0, 180.0));
    rt.invalidate();
    let _ = rt.frame(0.0);
    let saved_appearance_y = rt.context().scroll_offset(appearance_scroll_id).y;
    assert!(
        saved_appearance_y > 10.0,
        "Appearance must scroll down before switching, got {saved_appearance_y}"
    );

    // 2. 切换至另一顶层模块（Network）：不得继承 Appearance 的滚动偏移，必须从顶部开始。
    rt.state_mut().1.navigate_to(
        SettingsModuleId::Builtin(BuiltinSettingsModule::Network),
        None,
    );
    rt.invalidate();
    let _ = rt.frame(0.0);
    let network_route = rt.state().1.current_route_id();
    let (network_scroll_id, _) = cfg.resolve_content_scroll_target(network_route);
    assert_ne!(appearance_scroll_id, network_scroll_id);
    let network_y = rt.context().scroll_offset(network_scroll_id).y;
    assert!(
        network_y.abs() < 0.5,
        "Switching to Network must start at top (0.0), got {network_y}"
    );

    // 3. 在同一 Tab 存活期内切回 Appearance：自动恢复此前自己的滚动位置。
    rt.state_mut().1.navigate_to(
        SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance),
        None,
    );
    rt.invalidate();
    let _ = rt.frame(0.0);
    let restored_appearance_y = rt.context().scroll_offset(appearance_scroll_id).y;
    assert!(
        (restored_appearance_y - saved_appearance_y).abs() < 1.0,
        "Returning to Appearance in same tab must restore {saved_appearance_y}, got {restored_appearance_y}"
    );

    // 4. 钻入二级子页：从顶部开始；弹出返回父页：恢复父页位置。
    rt.state_mut().1.push_subpage("detail");
    rt.invalidate();
    let _ = rt.frame(0.0);
    let subpage_route = rt.state().1.current_route_id();
    let (subpage_scroll_id, _) = cfg.resolve_content_scroll_target(subpage_route);
    assert_ne!(appearance_scroll_id, subpage_scroll_id);
    let subpage_y = rt.context().scroll_offset(subpage_scroll_id).y;
    assert!(
        subpage_y.abs() < 0.5,
        "Entering subpage must start at top (0.0), got {subpage_y}"
    );

    let _ = rt.state_mut().1.pop_subpage();
    rt.invalidate();
    let _ = rt.frame(0.0);
    let after_pop_y = rt.context().scroll_offset(appearance_scroll_id).y;
    assert!(
        (after_pop_y - saved_appearance_y).abs() < 1.0,
        "Popping back to parent page must restore {saved_appearance_y}, got {after_pop_y}"
    );

    // 5. 全页搜索查询词变化时派发独立滚动 ID，确保新结果从顶部开始。
    let (q1_id, q1_persist) = cfg.resolve_search_results_scroll_target("proxy");
    let (q2_id, q2_persist) = cfg.resolve_search_results_scroll_target("font");
    assert_eq!(q1_persist, ScrollPersistence::Ephemeral);
    assert_eq!(q2_persist, ScrollPersistence::Ephemeral);
    assert_ne!(q1_id, q2_id);
    assert_eq!(
        q1_id,
        cfg.resolve_search_results_scroll_target("  proxy  ").0
    );
}

#[test]
fn settings_search_bar_config_and_external_docking_preserve_key_and_overlay() {
    use super::{
        SETTINGS_SEARCH_DROPDOWN_KEY, SETTINGS_SEARCH_INPUT_KEY, SettingsViewBuilderExt,
        SettingsViewConfig, render_settings_view,
    };
    use crate::{
        NoopSettingsHooks, SettingsActionDecoder, SettingsRegistry, SettingsStore,
        SettingsViewState,
    };
    use unbound_abi::{Dim, NodeFlags, RawNodeDesc};
    use unbound_app::{
        AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome, Modifiers,
        ViewBuilder,
    };
    use unbound_math::Vec2;
    use unbound_widgets::{InputDropdownState, ScrollPersistence, input_dropdown_scroll_node};

    // 1. 默认 show_search_bar 为 true，with_search_bar(false) 正确关闭。
    let default_cfg = SettingsViewConfig::new(Locale::EnUs);
    assert!(default_cfg.show_search_bar);
    let hidden_cfg = SettingsViewConfig::new(Locale::EnUs).with_search_bar(false);
    assert!(!hidden_cfg.show_search_bar);

    struct DockState {
        store: SettingsStore,
        view_state: SettingsViewState,
        registry: SettingsRegistry,
        docked_external: bool,
    }

    struct DockApp;

    impl Application for DockApp {
        type State = DockState;

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            DockState {
                store: SettingsStore::default(),
                view_state: SettingsViewState::new(),
                registry: SettingsRegistry::with_default_modules(),
                docked_external: false,
            }
        }

        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
            let mut hooks = NoopSettingsHooks;
            let cfg = SettingsViewConfig::new(Locale::EnUs).with_search_bar(!state.docked_external);
            if state.docked_external {
                // 模拟带有 NodeFlags::CLIP 的融合标题栏 center 容器。
                let header_desc = RawNodeDesc::container()
                    .row()
                    .width(Dim::percent(100.0))
                    .height(Dim::px(40.0))
                    .flags(NodeFlags::CLIP);
                view.container(0x7171_e000, header_desc, |title_bar| {
                    title_bar.settings_search_bar(
                        0x7171_e001,
                        &cfg,
                        &state.store,
                        &state.view_state,
                        &state.registry,
                        Some(360.0),
                        Some(28.0),
                    );
                });
            }
            let mut vs = state.view_state.clone();
            render_settings_view(
                view,
                0x5e77_0001,
                &cfg,
                &state.store,
                &mut vs,
                &state.registry,
                &mut hooks,
            );
        }
    }

    let mut rt = AppRuntime::new(DockApp, Vec2::new(1280.0, 800.0));
    let _ = rt.frame(0.0);

    // 2. 页内态：默认挂载 SETTINGS_SEARCH_INPUT_KEY，无查询时不挂载下拉浮层。
    assert!(
        rt.context()
            .widget_rect(SETTINGS_SEARCH_INPUT_KEY)
            .is_some(),
        "default show_search_bar=true must render SETTINGS_SEARCH_INPUT_KEY in-page"
    );
    assert!(
        rt.context()
            .widget_rect(SETTINGS_SEARCH_DROPDOWN_KEY)
            .is_none(),
        "empty search query must not render SETTINGS_SEARCH_DROPDOWN_KEY"
    );

    // Tab 聚焦侧栏搜索框并输入查询词（宽屏下搜索框位于侧边栏标题下方，首次 Tab 即聚焦）。
    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    assert_eq!(rt.context().focused_raw(), Some(SETTINGS_SEARCH_INPUT_KEY));
    rt.context_mut()
        .set_text_input_value(SETTINGS_SEARCH_INPUT_KEY, "theme".to_owned());
    let mut vs = rt.state().view_state.clone();
    let registry = rt.state().registry.clone();
    SettingsActionDecoder::sync_text_inputs(
        rt.context(),
        &mut vs,
        &registry,
        &SettingsViewConfig::default(),
    );
    rt.state_mut().view_state = vs;
    assert!(rt.state().view_state.search_dropdown_open);

    // 3. 切换为外部停靠态（show_search_bar=false + 标题栏 CLIP 容器挂载 settings_search_bar）：
    //    焦点、文本值、搜索框键与联想下拉键均保持一致，且下拉以独立浮层输出不受 CLIP 裁剪。
    rt.state_mut().docked_external = true;
    rt.invalidate();
    let _ = rt.frame(0.0);
    let _ = rt.frame(0.0);

    let docked_rect = rt
        .context()
        .widget_rect(SETTINGS_SEARCH_INPUT_KEY)
        .expect("docked external settings_search_bar must mount SETTINGS_SEARCH_INPUT_KEY");
    assert!(
        (docked_rect.height() - 28.0).abs() <= 1.5,
        "compact input_height=Some(28.0) should constrain input height near 28px, got {}",
        docked_rect.height()
    );
    assert!(
        docked_rect.origin.y < 40.0,
        "docked search bar should reside inside title bar height (<=40px), got y={}",
        docked_rect.origin.y
    );
    assert_eq!(
        rt.context().focused_raw(),
        Some(SETTINGS_SEARCH_INPUT_KEY),
        "focus must survive docking switch"
    );
    assert_eq!(
        rt.context()
            .text_input_value(SETTINGS_SEARCH_INPUT_KEY)
            .as_deref(),
        Some("theme"),
        "search input text must survive docking switch"
    );
    let scroll_node = input_dropdown_scroll_node(SETTINGS_SEARCH_DROPDOWN_KEY);
    assert!(
        rt.scroll_areas()
            .iter()
            .any(|area| area.id == scroll_node && area.persistence == ScrollPersistence::Ephemeral),
        "docked search dropdown must register Ephemeral scroll overlay even inside NodeFlags::CLIP parent"
    );
    assert!(
        rt.context()
            .state_store()
            .get::<InputDropdownState>(SETTINGS_SEARCH_DROPDOWN_KEY)
            .is_some(),
        "docked search bar with query and open flag must mount SETTINGS_SEARCH_DROPDOWN_KEY"
    );

    // 4. 再切回页内态：焦点与搜索文本仍保持不丢失。
    rt.state_mut().docked_external = false;
    rt.invalidate();
    let _ = rt.frame(0.0);
    let in_page_rect = rt
        .context()
        .widget_rect(SETTINGS_SEARCH_INPUT_KEY)
        .expect("switching back to in-page mode must keep SETTINGS_SEARCH_INPUT_KEY");
    assert!(
        in_page_rect.origin.y >= 20.0,
        "in-page search bar should render inside settings page header"
    );
    assert_eq!(
        rt.context().focused_raw(),
        Some(SETTINGS_SEARCH_INPUT_KEY),
        "focus must survive switching back to in-page mode"
    );
    assert_eq!(
        rt.context()
            .text_input_value(SETTINGS_SEARCH_INPUT_KEY)
            .as_deref(),
        Some("theme"),
        "search input text must survive switching back to in-page mode"
    );
}

#[test]
fn settings_search_bar_hidden_in_page_without_external_host() {
    use super::{SETTINGS_SEARCH_INPUT_KEY, SettingsViewConfig, render_settings_view};
    use crate::{NoopSettingsHooks, SettingsRegistry, SettingsStore, SettingsViewState};
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
    };
    use unbound_math::Vec2;

    struct HiddenSearchApp;

    impl Application for HiddenSearchApp {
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

        fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
            let mut hooks = NoopSettingsHooks;
            let cfg = SettingsViewConfig::new(Locale::EnUs).with_search_bar(false);
            let mut vs = state.1.clone();
            render_settings_view(
                view,
                0x5e77_0002,
                &cfg,
                &state.0,
                &mut vs,
                &state.2,
                &mut hooks,
            );
        }
    }

    let mut rt = AppRuntime::new(HiddenSearchApp, Vec2::new(1280.0, 800.0));
    let _ = rt.frame(0.0);

    assert!(
        rt.context()
            .widget_rect(SETTINGS_SEARCH_INPUT_KEY)
            .is_none(),
        "show_search_bar=false without external host must not mount SETTINGS_SEARCH_INPUT_KEY"
    );
}

#[test]
fn settings_search_bar_sidebar_placement_single_instance_and_alignment() {
    use super::{SETTINGS_SEARCH_INPUT_KEY, SettingsViewConfig, render_settings_view};
    use crate::{NoopSettingsHooks, SettingsRegistry, SettingsStore, SettingsViewState};
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
    };
    use unbound_math::Vec2;
    use unbound_theme::typography;

    struct PlacementState {
        store: SettingsStore,
        view_state: SettingsViewState,
        registry: SettingsRegistry,
        show_sidebar: bool,
    }

    struct PlacementApp {
        show_sidebar: bool,
        nav_drawer_open: bool,
    }

    impl Application for PlacementApp {
        type State = PlacementState;

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            let mut vs = SettingsViewState::new();
            vs.nav_drawer_open = self.nav_drawer_open;
            PlacementState {
                store: SettingsStore::default(),
                view_state: vs,
                registry: SettingsRegistry::with_default_modules(),
                show_sidebar: self.show_sidebar,
            }
        }

        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
            let mut hooks = NoopSettingsHooks;
            let cfg = SettingsViewConfig::new(Locale::EnUs)
                .with_sidebar(state.show_sidebar)
                .with_search_bar(true);
            let mut vs = state.view_state.clone();
            render_settings_view(
                view,
                0x5e77_0003,
                &cfg,
                &state.store,
                &mut vs,
                &state.registry,
                &mut hooks,
            );
        }
    }

    let count_search_input_nodes = |rt: &AppRuntime<PlacementApp>| -> usize {
        let world = rt.world();
        world
            .walk(world.root())
            .filter(|id| world.node(*id).desc.key == SETTINGS_SEARCH_INPUT_KEY)
            .count()
    };

    // 1. 宽屏侧栏态（1280x800，show_sidebar=true）：仅挂载 1 次，左缘严格对齐 12px，占满侧栏净宽 (260 - 24 = 236px)。
    let mut rt_wide = AppRuntime::new(
        PlacementApp {
            show_sidebar: true,
            nav_drawer_open: false,
        },
        Vec2::new(1280.0, 800.0),
    );
    let _ = rt_wide.frame(0.0);
    assert_eq!(
        count_search_input_nodes(&rt_wide),
        1,
        "wide sidebar mode must mount SETTINGS_SEARCH_INPUT_KEY exactly once"
    );
    let wide_rect = rt_wide
        .context()
        .widget_rect(SETTINGS_SEARCH_INPUT_KEY)
        .expect("wide sidebar mode must have SETTINGS_SEARCH_INPUT_KEY rect");
    assert!(
        (wide_rect.origin.x - typography::geometry::SETTINGS_SIDEBAR_PADDING_X).abs() <= 0.5,
        "sidebar search bar left edge must align to SETTINGS_SIDEBAR_PADDING_X (12px), got {}",
        wide_rect.origin.x
    );
    assert!(
        (wide_rect.width() - (260.0 - typography::geometry::SETTINGS_SIDEBAR_PADDING_X * 2.0))
            .abs()
            <= 1.0,
        "sidebar search bar should fill sidebar net width (236px), got {}",
        wide_rect.width()
    );

    // 2. 窄屏抽屉关闭态（720x800，show_sidebar=true，nav_drawer_open=false）：仅挂载 1 次，回退至内容区。
    let mut rt_narrow_closed = AppRuntime::new(
        PlacementApp {
            show_sidebar: true,
            nav_drawer_open: false,
        },
        Vec2::new(720.0, 800.0),
    );
    let _ = rt_narrow_closed.frame(0.0);
    assert_eq!(
        count_search_input_nodes(&rt_narrow_closed),
        1,
        "narrow closed-drawer mode must mount SETTINGS_SEARCH_INPUT_KEY exactly once"
    );
    let narrow_rect = rt_narrow_closed
        .context()
        .widget_rect(SETTINGS_SEARCH_INPUT_KEY)
        .expect("narrow closed-drawer mode must have SETTINGS_SEARCH_INPUT_KEY rect");
    assert!(
        narrow_rect.origin.x >= typography::geometry::SETTINGS_PAGE_PADDING_NARROW - 0.5,
        "narrow fallback search bar should render inside content pane, got x={}",
        narrow_rect.origin.x
    );

    // 3. 窄屏抽屉展开态（720x800，show_sidebar=true，nav_drawer_open=true）：抽屉内严禁重复挂载，全树仍严格为 1 次。
    let mut rt_narrow_open = AppRuntime::new(
        PlacementApp {
            show_sidebar: true,
            nav_drawer_open: true,
        },
        Vec2::new(720.0, 800.0),
    );
    let _ = rt_narrow_open.frame(0.0);
    assert_eq!(
        count_search_input_nodes(&rt_narrow_open),
        1,
        "narrow open-drawer mode must not duplicate SETTINGS_SEARCH_INPUT_KEY inside drawer"
    );

    // 4. 无侧栏态（1280x800，show_sidebar=false）：仅挂载 1 次，回退至内容区。
    let mut rt_no_sidebar = AppRuntime::new(
        PlacementApp {
            show_sidebar: false,
            nav_drawer_open: false,
        },
        Vec2::new(1280.0, 800.0),
    );
    let _ = rt_no_sidebar.frame(0.0);
    assert_eq!(
        count_search_input_nodes(&rt_no_sidebar),
        1,
        "no-sidebar mode must mount SETTINGS_SEARCH_INPUT_KEY exactly once"
    );
    let no_sidebar_rect = rt_no_sidebar
        .context()
        .widget_rect(SETTINGS_SEARCH_INPUT_KEY)
        .expect("no-sidebar mode must have SETTINGS_SEARCH_INPUT_KEY rect");
    assert!(
        no_sidebar_rect.origin.x >= typography::geometry::SETTINGS_PAGE_PADDING_WIDE - 0.5,
        "no-sidebar fallback search bar should render inside content pane, got x={}",
        no_sidebar_rect.origin.x
    );
}

#[test]
fn updates_format_helpers_localize_saved_stage_and_multi_source() {
    use super::builtin_pages::updates;

    let zh = SettingsStrings::for_locale(Locale::ZhCn);
    let en = SettingsStrings::for_locale(Locale::EnUs);

    assert_eq!(
        updates::format_saved_percent_label(&zh, 38),
        "增量省流 38%" // lang-ok: 校验中文 i18n 文案输出
    );
    assert_eq!(updates::format_saved_percent_label(&en, 38), "Saved 38%");

    assert_eq!(
        updates::localize_stage_detail("downloading app.zip", &zh),
        "正在下载 app.zip" // lang-ok: 校验中文状态映射
    );
    assert_eq!(
        updates::localize_stage_detail("downloading app.zip", &en),
        "Downloading app.zip"
    );
    assert_eq!(
        updates::localize_stage_detail("downloading", &zh),
        "正在下载" // lang-ok: 校验中文状态映射
    );

    assert_eq!(
        updates::format_active_source_label(&zh, Some("v4.gh-proxy.org"), Some(3)),
        "多源并发（3 个源）· 主: v4.gh-proxy.org" // lang-ok: 校验多源并发中文展示
    );
    assert_eq!(
        updates::format_active_source_label(&en, Some("v4.gh-proxy.org"), Some(3)),
        "Multi-source (3) · Main: v4.gh-proxy.org"
    );
    assert_eq!(
        updates::format_active_source_label(&en, Some("Mirror A"), Some(1)),
        "Mirror A"
    );
    assert_eq!(
        updates::format_active_source_label(&en, None, Some(2)),
        "Multi-source (2) · Main: Direct"
    );
}

#[test]
fn network_advanced_expander_auto_expands_on_search_highlight() {
    use super::SettingsViewConfig;
    use super::builtin_pages::render_builtin_module_cards;
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
    };
    use unbound_math::Vec2;

    struct NetApp;
    impl Application for NetApp {
        type State = (
            SettingsStore,
            SettingsViewState,
            SettingsRegistry,
            BuiltinSettingsModule,
        );
        fn init(&mut self, _: &mut AppContext) -> Self::State {
            let store = SettingsStore::default();
            let mut vs = SettingsViewState::new();
            vs.network_draft.connectivity_status =
                Some("Network reachable, manifest returned HTTP 404".to_owned());
            vs.network_draft.connectivity_detail = Some(
                "primary_url=https://example.com/manifest.json\nprimary_status=404".to_owned(),
            );
            vs.network_draft.connectivity_level =
                Some(crate::state::ConnectivityAlertLevel::Warning);
            (
                store,
                vs,
                SettingsRegistry::with_default_modules(),
                BuiltinSettingsModule::Network,
            )
        }
        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }
        fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
            let cfg = SettingsViewConfig::new(Locale::ZhCn);
            render_builtin_module_cards(
                view,
                0x5e77_0003,
                state.3,
                &cfg,
                &state.0,
                &state.1,
                &state.2,
            );
        }
    }

    let mut rt = AppRuntime::new(NetApp, Vec2::new(1280.0, 900.0));
    let _ = rt.frame(0.0);

    // 默认折叠高级设置/档案管理，但连通性自检 AlertDesc 正常渲染且处于高优先级位置。
    assert!(
        rt.context()
            .widget_rect(super::SETTINGS_EXPANDER_NETWORK_ADVANCED_KEY)
            .is_some()
    );
    assert!(
        rt.context()
            .widget_rect(super::SETTINGS_SELECT_NETWORK_PROFILE_KEY)
            .is_none()
    );

    // 命中 network.profile_mode 搜索高亮时自动展开并呈现档案来源选择器。
    rt.state_mut().1.highlighted_item_id = Some("network.profile_mode".to_owned());
    rt.request_full_rebuild();
    let _ = rt.frame(0.016);
    assert!(
        rt.context()
            .widget_rect(super::SETTINGS_SELECT_NETWORK_PROFILE_KEY)
            .is_some(),
        "network.profile_mode search highlight must auto-expand advanced section"
    );
}

#[test]
fn all_select_slots_are_strictly_disjoint() {
    use super::keys::{
        BuiltinSelect, SETTINGS_SELECT_BG_LIVE_MOTION_DIMENSION_KEY,
        SETTINGS_SELECT_BG_LIVE_MOTION_PRESET_KEY, SETTINGS_SELECT_BG_SOURCE_KEY,
        SETTINGS_SELECT_DOWNLOAD_THREADS_KEY, SETTINGS_SELECT_MIRROR_PRESET_KEY, decode_action_key,
    };
    use std::collections::BTreeMap;

    let mut seen: BTreeMap<u32, String> = BTreeMap::new();
    for sel in BuiltinSelect::ALL {
        let (_, payload) = decode_action_key(sel.action_key()).expect("builtin select key");
        let slot = payload >> 16;
        let name = format!("BuiltinSelect::{sel:?}");
        if let Some(prev) = seen.insert(slot, name.clone()) {
            panic!("select slot collision at {slot}: {prev} vs {name}");
        }
    }

    assert_eq!(
        BuiltinSelect::from_action_key(SETTINGS_SELECT_BG_LIVE_MOTION_PRESET_KEY),
        Some(BuiltinSelect::BgLiveMotionPreset)
    );
    assert_eq!(
        BuiltinSelect::from_action_key(SETTINGS_SELECT_BG_LIVE_MOTION_DIMENSION_KEY),
        Some(BuiltinSelect::BgLiveMotionDimension)
    );
    assert_eq!(
        BuiltinSelect::from_action_key(SETTINGS_SELECT_BG_SOURCE_KEY),
        Some(BuiltinSelect::BgSource)
    );

    let standalone = [
        (
            "SETTINGS_SELECT_MIRROR_PRESET_KEY",
            SETTINGS_SELECT_MIRROR_PRESET_KEY,
        ),
        (
            "SETTINGS_SELECT_DOWNLOAD_THREADS_KEY",
            SETTINGS_SELECT_DOWNLOAD_THREADS_KEY,
        ),
    ];
    for (name, key) in standalone {
        let (_, payload) = decode_action_key(key).expect("standalone select key");
        let slot = payload >> 16;
        assert!(
            slot < 100,
            "standalone select slot {slot} for {name} must stay below dynamic prompt range 100+"
        );
        if let Some(prev) = seen.insert(slot, name.to_owned()) {
            panic!("select slot collision at {slot}: {prev} vs {name}");
        }
    }
}

#[test]
fn follow_desktop_and_page_bg_mode_decode_without_interference() {
    use super::keys::{SETTINGS_SELECT_BG_SOURCE_KEY, SETTINGS_SELECT_PAGE_BG_MODE_KEY};
    use unbound_app::settings::select_option_key;
    use unbound_theme::{BackgroundMode, BackgroundSource, PageBackgroundMode};

    let mut store = SettingsStore::default();
    let mut bg = store_background_settings(&store);
    bg.mode = BackgroundMode::Picture;
    bg.picture_source = BackgroundSource::Custom;
    store_set_background_settings(&mut store, &bg);

    let mut view_state = SettingsViewState::default();
    let registry = SettingsRegistry::with_default_modules();

    let ev_follow = SettingsActionDecoder::decode(
        select_option_key(SETTINGS_SELECT_BG_SOURCE_KEY, 0),
        &store,
        &mut view_state,
        &registry,
    );
    match ev_follow {
        Some(SettingsEvent::BackgroundChanged(next)) => {
            assert_eq!(next.picture_source, BackgroundSource::FollowDesktop);
        }
        other => panic!("expected BackgroundChanged(FollowDesktop), got {other:?}"),
    }

    let ev_page_solid = SettingsActionDecoder::decode(
        select_option_key(SETTINGS_SELECT_PAGE_BG_MODE_KEY, 1),
        &store,
        &mut view_state,
        &registry,
    );
    assert_eq!(
        ev_page_solid,
        Some(SettingsEvent::PageBackgroundModeChanged(
            PageBackgroundMode::Solid
        ))
    );
}

#[test]
fn background_sliders_and_color_pickers_are_draggable_and_decode() {
    use super::keys::{
        KIND_BG_LM_HEX_APPLY, SETTINGS_BG_LM_COLOR_PICKER_KEY, SETTINGS_BG_SOLID_COLOR_PICKER_KEY,
        SETTINGS_SLIDER_BG_BLUR_KEY, SETTINGS_SLIDER_BG_LIVE_MOTION_DENSITY_KEY,
        SETTINGS_SLIDER_BG_LIVE_MOTION_SPEED_KEY, SETTINGS_SLIDER_BG_OPACITY_KEY,
        SETTINGS_SLIDER_BG_SCRIM_KEY, encode_action_key,
    };

    for key in [
        SETTINGS_BG_SOLID_COLOR_PICKER_KEY,
        SETTINGS_BG_LM_COLOR_PICKER_KEY,
        SETTINGS_SLIDER_BG_LIVE_MOTION_DENSITY_KEY,
        SETTINGS_SLIDER_BG_LIVE_MOTION_SPEED_KEY,
        SETTINGS_SLIDER_BG_OPACITY_KEY,
        SETTINGS_SLIDER_BG_BLUR_KEY,
        SETTINGS_SLIDER_BG_SCRIM_KEY,
    ] {
        assert!(
            SettingsActionDecoder::is_draggable_control_key(key),
            "expected key {key:#x} to be registered as draggable"
        );
    }

    let store = SettingsStore::default();
    let mut view_state = SettingsViewState::default();
    let registry = SettingsRegistry::with_default_modules();

    view_state.bg_lm_density_input = 2.4;
    let ev = SettingsActionDecoder::decode(
        SETTINGS_SLIDER_BG_LIVE_MOTION_DENSITY_KEY,
        &store,
        &mut view_state,
        &registry,
    );
    match ev {
        Some(SettingsEvent::BackgroundChanged(next)) => {
            assert!((next.live_motion.density - 2.4).abs() < 1e-4);
        }
        other => panic!("expected density BackgroundChanged, got {other:?}"),
    }

    view_state.bg_lm_hex_input = "#33AAFF".to_owned();
    let ev_hex = SettingsActionDecoder::decode(
        encode_action_key(KIND_BG_LM_HEX_APPLY, 0),
        &store,
        &mut view_state,
        &registry,
    );
    match ev_hex {
        Some(SettingsEvent::BackgroundChanged(next)) => {
            assert!(!next.live_motion.sync_accent_color);
            assert_eq!(next.live_motion.custom_color_rgb, Some(0x33AAFF));
        }
        other => panic!("expected custom color BackgroundChanged, got {other:?}"),
    }
}

#[test]
fn color_picker_toggle_keys_decode_and_toggle_view_state() {
    use super::keys::{KIND_BG_LM_PICKER_TOGGLE, KIND_BG_SOLID_PICKER_TOGGLE, encode_action_key};

    let mut store = SettingsStore::default();
    let mut view_state = SettingsViewState::default();
    let registry = SettingsRegistry::with_default_modules();

    assert!(!view_state.bg_solid_picker_open);
    assert!(!view_state.bg_lm_picker_open);

    let ev_solid = SettingsActionDecoder::decode(
        encode_action_key(KIND_BG_SOLID_PICKER_TOGGLE, 0),
        &store,
        &mut view_state,
        &registry,
    );
    assert_eq!(ev_solid, Some(SettingsEvent::BackgroundSolidPickerToggled));
    apply_event(&mut store, &mut view_state, &ev_solid.unwrap());
    assert!(view_state.bg_solid_picker_open);

    let ev_solid_close = SettingsActionDecoder::decode(
        encode_action_key(KIND_BG_SOLID_PICKER_TOGGLE, 0),
        &store,
        &mut view_state,
        &registry,
    );
    assert_eq!(
        ev_solid_close,
        Some(SettingsEvent::BackgroundSolidPickerToggled)
    );
    apply_event(&mut store, &mut view_state, &ev_solid_close.unwrap());
    assert!(!view_state.bg_solid_picker_open);

    let ev_lm = SettingsActionDecoder::decode(
        encode_action_key(KIND_BG_LM_PICKER_TOGGLE, 0),
        &store,
        &mut view_state,
        &registry,
    );
    assert_eq!(
        ev_lm,
        Some(SettingsEvent::BackgroundLiveMotionPickerToggled)
    );
    apply_event(&mut store, &mut view_state, &ev_lm.unwrap());
    assert!(view_state.bg_lm_picker_open);
}

#[test]
fn contract_suite_builtin_selects_and_background_zero_rebound_pass() {
    crate::contract::assert_builtin_selects_unique_and_decodable();
    crate::contract::assert_builtin_background_selects_no_dead_click_and_zero_rebound();
}
