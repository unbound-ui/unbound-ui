//! lang-allow: 双语开始页核心单测
//! `unbound-welcome` 纯内存零 I/O 核心单元测试。

use unbound_app::i18n::Locale;
use unbound_icons::FluentIcon;
use unbound_widgets::{PersistKey, ScrollPersistence};

use super::{
    WELCOME_CLOSE_BUTTON_KEY, WELCOME_PRIMARY_ACTION_KEY, WELCOME_RECENT_CLEAR_ALL_KEY,
    WELCOME_RECENT_DISMISS_UNDO_KEY, WELCOME_RECENT_UNDO_KEY, WELCOME_SCROLL_PERSIST_KEY,
    WELCOME_SECONDARY_ACTION_KEY, WELCOME_SHOW_ON_STARTUP_KEY, WelcomeActionDecoder,
    WelcomeBadgeTone, WelcomeCardInteraction, WelcomeCardItem, WelcomeEvent, WelcomeFooterConfig,
    WelcomeHero, WelcomeLayoutMode, WelcomePageModel, WelcomeQuickAction, WelcomeRecentItem,
    WelcomeRecentUndoBuffer, WelcomeSection, WelcomeStep, WelcomeStrings, WelcomeViewState,
    apply_welcome_event, decode_action_key, encode_action_key,
};

fn sample_model() -> WelcomePageModel {
    WelcomePageModel::new(
        WelcomeHero::new("Workspace Studio", "Configure your workspace in minutes")
            .with_badge("Preview")
            .with_version_label("v1.0.0")
            .with_icon(FluentIcon::Home),
    )
    .with_section(
        WelcomeSection::new("setup", "Essential setup")
            .with_description("Choose how this workspace starts and integrates.")
            .with_collapsible(true, true)
            .with_card(
                WelcomeCardItem::toggle(
                    "setup.auto_sync",
                    "Automatic workspace sync",
                    "Keep preferences synchronized across sessions.",
                    false,
                )
                .with_icon(FluentIcon::Sync)
                .with_status_badge("Recommended", WelcomeBadgeTone::Accent),
            )
            .with_card(
                WelcomeCardItem::action(
                    "setup.theme",
                    "Personalize appearance",
                    "Adjust theme, backdrop material, and typography.",
                )
                .with_icon(FluentIcon::Settings),
            )
            .with_card(WelcomeCardItem::custom_slot(
                "setup.custom",
                "Host integration",
                "Rendered by host hooks.",
                "slot.integration",
            ))
            .with_card(
                WelcomeCardItem::action(
                    "setup.disabled",
                    "Unavailable step",
                    "Disabled card must not emit events.",
                )
                .with_disabled(true),
            ),
    )
    .with_section(
        WelcomeSection::new("tips", "Workflow tips")
            .with_collapsible(true, false)
            .with_card(WelcomeCardItem::informational(
                "tips.shortcuts",
                "Keyboard navigation",
                "Use Tab and Enter to navigate without a pointer.",
            )),
    )
    .with_quick_action(
        WelcomeQuickAction::new("quick.new_project", "New workspace")
            .with_subtitle("Start from a clean layout")
            .with_icon(FluentIcon::Folder),
    )
    .with_quick_action(
        WelcomeQuickAction::new("quick.disabled", "Disabled shortcut").with_disabled(true),
    )
    .with_footer(
        WelcomeFooterConfig::default()
            .with_show_on_startup(true, false)
            .with_primary_action("start_now", None)
            .with_secondary_action("skip_tour", None)
            .with_close_button(true),
    )
}

#[test]
fn model_serializes_roundtrip_and_preserves_layout_modes() {
    let model = sample_model();
    let json = serde_json::to_string(&model).expect("serialize welcome model");
    let restored: WelcomePageModel = serde_json::from_str(&json).expect("deserialize model");

    assert_eq!(restored.hero.title, "Workspace Studio");
    assert_eq!(restored.hero.badge.as_deref(), Some("Preview"));
    assert_eq!(restored.sections.len(), 2);
    assert_eq!(restored.quick_actions.len(), 2);
    assert_eq!(
        restored.footer.primary_action_id.as_deref(),
        Some("start_now")
    );

    let tab_json = serde_json::to_string(&WelcomeLayoutMode::WorkspaceTab).expect("serialize mode");
    let centered_json =
        serde_json::to_string(&WelcomeLayoutMode::StandaloneCentered).expect("serialize mode");
    assert_eq!(
        serde_json::from_str::<WelcomeLayoutMode>(&tab_json).expect("deserialize"),
        WelcomeLayoutMode::WorkspaceTab
    );
    assert_eq!(
        serde_json::from_str::<WelcomeLayoutMode>(&centered_json).expect("deserialize"),
        WelcomeLayoutMode::StandaloneCentered
    );
}

#[test]
fn view_state_explicitly_declares_adr0062_scroll_persistence_and_syncs_sections() {
    let model = sample_model();
    let mut state = WelcomeViewState::from_model(&model);

    assert_eq!(state.layout_mode, WelcomeLayoutMode::WorkspaceTab);
    assert_eq!(state.scroll_persistence(), &ScrollPersistence::Ephemeral);
    assert!(state.is_section_expanded("setup"));
    assert!(!state.is_section_expanded("tips"));

    assert!(state.toggle_section("tips"));
    assert!(state.is_section_expanded("tips"));
    assert!(!state.toggle_section("tips"));
    assert!(!state.is_section_expanded("tips"));

    let persisted = WelcomeViewState::with_scroll_persistence(ScrollPersistence::Persist(
        PersistKey::new(WELCOME_SCROLL_PERSIST_KEY),
    ))
    .with_layout_mode(WelcomeLayoutMode::StandaloneCentered);
    assert_eq!(persisted.layout_mode, WelcomeLayoutMode::StandaloneCentered);
    assert_eq!(
        persisted.scroll_persistence(),
        &ScrollPersistence::Persist(PersistKey::new(WELCOME_SCROLL_PERSIST_KEY))
    );
}

#[test]
fn action_decoder_roundtrips_all_controls_and_rejects_disabled_or_foreign_keys() {
    let model = sample_model();
    let state = WelcomeViewState::from_model(&model);

    // 编解码基础魔数一致性校验。
    let raw = encode_action_key(0x0042, 0x1234_5678);
    assert_eq!(decode_action_key(raw), Some((0x0042, 0x1234_5678)));
    assert_eq!(decode_action_key(0x1111_0000_0000_0001), None);

    // 分组折叠键。
    assert_eq!(
        WelcomeActionDecoder::decode(WelcomeActionDecoder::section_toggle_key(0), &model, &state),
        Some(WelcomeEvent::SectionToggled {
            section_id: "setup".to_owned(),
            expanded: false,
        })
    );
    assert_eq!(
        WelcomeActionDecoder::decode(WelcomeActionDecoder::section_toggle_key(1), &model, &state),
        Some(WelcomeEvent::SectionToggled {
            section_id: "tips".to_owned(),
            expanded: true,
        })
    );

    // 卡片开关、动作卡片、自定义槽与禁用卡片。
    assert_eq!(
        WelcomeActionDecoder::decode(WelcomeActionDecoder::card_toggle_key(0, 0), &model, &state),
        Some(WelcomeEvent::CardToggled {
            card_id: "setup.auto_sync".to_owned(),
            enabled: true,
        })
    );
    assert_eq!(
        WelcomeActionDecoder::decode(WelcomeActionDecoder::card_action_key(0, 1), &model, &state),
        Some(WelcomeEvent::CardActivated("setup.theme".to_owned()))
    );
    assert_eq!(
        WelcomeActionDecoder::decode(WelcomeActionDecoder::card_action_key(0, 2), &model, &state),
        None
    );
    assert_eq!(
        WelcomeActionDecoder::decode(WelcomeActionDecoder::card_action_key(0, 3), &model, &state),
        None
    );
    assert_eq!(
        WelcomeActionDecoder::decode(WelcomeActionDecoder::card_action_key(1, 0), &model, &state),
        None
    );

    // 快捷操作与禁用项。
    assert_eq!(
        WelcomeActionDecoder::decode(WelcomeActionDecoder::quick_action_key(0), &model, &state),
        Some(WelcomeEvent::QuickActionTriggered(
            "quick.new_project".to_owned()
        ))
    );
    assert_eq!(
        WelcomeActionDecoder::decode(WelcomeActionDecoder::quick_action_key(1), &model, &state),
        None
    );

    // 底栏控件。
    assert_eq!(
        WelcomeActionDecoder::decode(WELCOME_SHOW_ON_STARTUP_KEY, &model, &state),
        Some(WelcomeEvent::ShowOnStartupChanged(true))
    );
    assert_eq!(
        WelcomeActionDecoder::decode(WELCOME_PRIMARY_ACTION_KEY, &model, &state),
        Some(WelcomeEvent::PrimaryActionTriggered("start_now".to_owned()))
    );
    assert_eq!(
        WelcomeActionDecoder::decode(WELCOME_SECONDARY_ACTION_KEY, &model, &state),
        Some(WelcomeEvent::SecondaryActionTriggered(
            "skip_tour".to_owned()
        ))
    );
    assert_eq!(
        WelcomeActionDecoder::decode(WELCOME_CLOSE_BUTTON_KEY, &model, &state),
        Some(WelcomeEvent::CloseRequested)
    );
}

#[test]
fn reducer_mutates_in_memory_state_deterministically_and_leaves_intent_events_pure() {
    let mut model = sample_model();
    let mut state = WelcomeViewState::from_model(&model);

    // 切换卡片开关。
    let changed = apply_welcome_event(
        &mut model,
        &mut state,
        &WelcomeEvent::CardToggled {
            card_id: "setup.auto_sync".to_owned(),
            enabled: true,
        },
    );
    assert!(changed);
    assert_eq!(
        model.find_card("setup.auto_sync").map(|c| &c.interaction),
        Some(&WelcomeCardInteraction::Toggle { enabled: true })
    );
    assert_eq!(state.focused_item_id.as_deref(), Some("setup.auto_sync"));

    // 重复相同值应幂等返回 false。
    assert!(!apply_welcome_event(
        &mut model,
        &mut state,
        &WelcomeEvent::CardToggled {
            card_id: "setup.auto_sync".to_owned(),
            enabled: true,
        },
    ));

    // 切换分组展开态。
    assert!(apply_welcome_event(
        &mut model,
        &mut state,
        &WelcomeEvent::SectionToggled {
            section_id: "setup".to_owned(),
            expanded: false,
        },
    ));
    assert!(!state.is_section_expanded("setup"));

    // 切换「启动时显示」。
    assert!(apply_welcome_event(
        &mut model,
        &mut state,
        &WelcomeEvent::ShowOnStartupChanged(true),
    ));
    assert!(model.footer.show_on_startup);

    // 意图型事件仅更新逻辑焦点，不修改模型数据。
    assert!(!apply_welcome_event(
        &mut model,
        &mut state,
        &WelcomeEvent::QuickActionTriggered("quick.new_project".to_owned()),
    ));
    assert_eq!(state.focused_item_id.as_deref(), Some("quick.new_project"));
    assert!(!apply_welcome_event(
        &mut model,
        &mut state,
        &WelcomeEvent::CloseRequested,
    ));
}

#[test]
fn seven_locale_strings_are_complete_and_support_cow_overrides() {
    let all_locales = [
        Locale::EnUs,
        Locale::ZhCn,
        Locale::ZhTw,
        Locale::JaJp,
        Locale::KoKr,
        Locale::DeDe,
        Locale::FrFr,
    ];

    for locale in all_locales {
        let s = WelcomeStrings::for_locale(locale);
        for field in [
            &s.page_landmark_label,
            &s.hero_landmark_label,
            &s.sections_landmark_label,
            &s.quick_actions_title,
            &s.show_on_startup_label,
            &s.primary_action_label,
            &s.secondary_action_label,
            &s.skip_label,
            &s.back_label,
            &s.next_label,
            &s.finish_label,
            &s.done_label,
            &s.close_label,
            &s.expand_section_label,
            &s.collapse_section_label,
            &s.toggle_on,
            &s.toggle_off,
            &s.recent_items_title,
            &s.recent_pinned_group_label,
            &s.recent_unpinned_group_label,
            &s.recent_clear_all_label,
            &s.recent_pin_label,
            &s.recent_unpin_label,
            &s.recent_remove_label,
            &s.recent_invalid_path_badge,
            &s.recent_invalid_path_hint,
            &s.recent_empty_title,
            &s.recent_empty_description,
            &s.recent_undo_single_message,
            &s.recent_undo_cleared_message,
            &s.recent_undo_action_label,
            &s.recent_undo_dismiss_label,
        ] {
            assert!(!field.trim().is_empty(), "empty field for {locale:?}");
            assert!(
                matches!(field, std::borrow::Cow::Borrowed(_)),
                "built-in entry must be Cow::Borrowed for {locale:?}"
            );
        }
    }

    let en = WelcomeStrings::for_locale(Locale::EnUs);
    let zh = WelcomeStrings::for_locale(Locale::ZhCn);
    let zh_tw = WelcomeStrings::for_locale(Locale::ZhTw);
    let ja = WelcomeStrings::for_locale(Locale::JaJp);
    let ko = WelcomeStrings::for_locale(Locale::KoKr);
    let de = WelcomeStrings::for_locale(Locale::DeDe);
    let fr = WelcomeStrings::for_locale(Locale::FrFr);

    assert_eq!(WelcomeStrings::default(), en);
    assert_eq!(WelcomeStrings::en_us(), en);
    assert_eq!(WelcomeStrings::zh_cn(), zh);

    assert_eq!(en.primary_action_label, "Get started");
    assert_eq!(en.page_landmark_label, "Onboarding");
    assert_eq!(en.show_on_startup_label, "Show onboarding on startup");
    assert_eq!(en.recent_items_title, "Recent projects");
    assert_eq!(en.recent_clear_all_label, "Clear all");
    assert_eq!(en.recent_undo_action_label, "Undo");
    assert_eq!(zh.page_landmark_label, "引导页");
    assert_eq!(zh.primary_action_label, "开始使用");
    assert_eq!(zh.show_on_startup_label, "下次启动时显示引导页");
    assert_eq!(zh.skip_label, "跳过引导");
    assert_eq!(zh.back_label, "上一步");
    assert_eq!(zh.next_label, "下一步");
    assert_eq!(zh.finish_label, "开始使用");
    assert_eq!(zh.recent_items_title, "最近项目");
    assert_eq!(zh.recent_clear_all_label, "清空全部");
    assert_eq!(zh.recent_undo_action_label, "撤销");
    assert_eq!(zh_tw.page_landmark_label, "導覽頁");
    assert_eq!(zh_tw.skip_label, "略過導覽");
    assert_eq!(zh_tw.recent_items_title, "最近專案");
    assert_eq!(ja.page_landmark_label, "オンボーディング");
    assert_eq!(ja.close_label, "閉じる");
    assert_eq!(ja.recent_items_title, "最近のプロジェクト");
    assert_eq!(ko.page_landmark_label, "온보딩");
    assert_eq!(ko.close_label, "닫기");
    assert_eq!(ko.recent_items_title, "최근 프로젝트");
    assert_eq!(de.page_landmark_label, "Einführung");
    assert_eq!(de.close_label, "Schließen");
    assert_eq!(de.recent_items_title, "Zuletzt verwendete Projekte");
    assert_eq!(fr.page_landmark_label, "Prise en main");
    assert_eq!(fr.close_label, "Fermer");
    assert_eq!(fr.recent_items_title, "Projets récents");

    // 7 语种主文案应互相独立，避免静默回退英文或简体中文。
    assert_ne!(zh_tw.page_landmark_label, zh.page_landmark_label);
    assert_ne!(zh_tw.recent_items_title, zh.recent_items_title);
    assert_ne!(ja.primary_action_label, en.primary_action_label);
    assert_ne!(ko.primary_action_label, en.primary_action_label);
    assert_ne!(de.primary_action_label, en.primary_action_label);
    assert_ne!(fr.primary_action_label, en.primary_action_label);

    let mut custom = en
        .with_primary_action_label("Launch workspace")
        .with_show_on_startup_label(String::from("Open on every launch"))
        .with_quick_actions_title("Shortcuts");
    custom.close_label = std::borrow::Cow::Owned(String::from("Dismiss"));

    assert_eq!(custom.primary_action_label, "Launch workspace");
    assert_eq!(custom.show_on_startup_label, "Open on every launch");
    assert!(matches!(
        custom.show_on_startup_label,
        std::borrow::Cow::Owned(_)
    ));
    assert_eq!(custom.quick_actions_title, "Shortcuts");
    assert_eq!(custom.close_label, "Dismiss");
}

// ── 无头渲染、双布局几何、宽窄窗断点、指针命中、扩展钩子、键盘焦点与无障碍语义测试 ──

#[test]
fn headless_dual_layout_and_responsive_breakpoints_render_without_overlap() {
    use super::{
        DEFAULT_WELCOME_MAX_WIDTH_STANDALONE, DEFAULT_WELCOME_MAX_WIDTH_TAB,
        DEFAULT_WELCOME_TWO_COLUMN_BREAKPOINT, NoopWelcomeHooks, WelcomeViewConfig,
        render_welcome_view, resolve_welcome_columns,
    };
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
        mix_key,
    };
    use unbound_math::Vec2;

    const ROOT_KEY: u64 = 0x5745_0001;

    assert_eq!(
        resolve_welcome_columns(1200.0, DEFAULT_WELCOME_TWO_COLUMN_BREAKPOINT),
        2
    );
    assert_eq!(
        resolve_welcome_columns(600.0, DEFAULT_WELCOME_TWO_COLUMN_BREAKPOINT),
        1
    );

    struct LayoutHarnessApp {
        mode: WelcomeLayoutMode,
    }
    impl Application for LayoutHarnessApp {
        type State = (WelcomePageModel, WelcomeViewState);

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            let model = sample_model();
            let state = WelcomeViewState::from_model(&model).with_layout_mode(self.mode);
            (model, state)
        }

        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let cfg = WelcomeViewConfig::new(Locale::EnUs);
            let mut hooks = NoopWelcomeHooks;
            render_welcome_view(ui, ROOT_KEY, &cfg, &state.0, &state.1, &mut hooks);
        }
    }

    // 1. 宽窗 WorkspaceTab：两张卡片并排（同行不同列且互不重叠），内容列宽度不超过 Tab 上限。
    let mut wide_tab = AppRuntime::new(
        LayoutHarnessApp {
            mode: WelcomeLayoutMode::WorkspaceTab,
        },
        Vec2::new(1280.0, 860.0),
    );
    let _ = wide_tab.frame(0.0);

    let content_rect = wide_tab
        .widget_rect(mix_key(ROOT_KEY, 0x5745_c001))
        .expect("workspace tab content surface must lay out");
    assert!(content_rect.size.x <= DEFAULT_WELCOME_MAX_WIDTH_TAB + 1.0);
    assert!(content_rect.size.x > 700.0);

    let card0_key = mix_key(ROOT_KEY, 0x5745_3000);
    let card1_key = mix_key(ROOT_KEY, 0x5745_3001);
    let c0_wide = wide_tab.widget_rect(card0_key).expect("wide card 0 rect");
    let c1_wide = wide_tab.widget_rect(card1_key).expect("wide card 1 rect");
    assert!(
        (c0_wide.origin.y - c1_wide.origin.y).abs() < 2.0,
        "wide viewport must arrange first two cards side-by-side"
    );
    assert!(
        c1_wide.origin.x >= c0_wide.max().x - 0.5,
        "side-by-side cards must not overlap horizontally"
    );

    // 2. 窄窗 WorkspaceTab：自动折叠为单列垂直堆叠，互不重叠且不溢出视口。
    let mut narrow_tab = AppRuntime::new(
        LayoutHarnessApp {
            mode: WelcomeLayoutMode::WorkspaceTab,
        },
        Vec2::new(560.0, 860.0),
    );
    let _ = narrow_tab.frame(0.0);

    let c0_narrow = narrow_tab
        .widget_rect(card0_key)
        .expect("narrow card 0 rect");
    let c1_narrow = narrow_tab
        .widget_rect(card1_key)
        .expect("narrow card 1 rect");
    assert!(
        c1_narrow.origin.y >= c0_narrow.max().y - 0.5,
        "narrow viewport must stack cards vertically without overlap"
    );
    assert!(
        c0_narrow.max().x <= 560.5 && c1_narrow.max().x <= 560.5,
        "narrow cards must stay within viewport width"
    );

    // 3. StandaloneCentered 模式：限宽收窄至独立页宽度并水平居中。
    let mut standalone = AppRuntime::new(
        LayoutHarnessApp {
            mode: WelcomeLayoutMode::StandaloneCentered,
        },
        Vec2::new(1280.0, 960.0),
    );
    let _ = standalone.frame(0.0);
    let standalone_rect = standalone
        .widget_rect(mix_key(ROOT_KEY, 0x5745_c001))
        .expect("standalone centered surface must lay out");
    assert!(standalone_rect.size.x <= DEFAULT_WELCOME_MAX_WIDTH_STANDALONE + 1.0);
    let left_margin = standalone_rect.origin.x;
    let right_margin = 1280.0 - standalone_rect.max().x;
    assert!(
        (left_margin - right_margin).abs() < 4.0,
        "standalone surface must be horizontally centered: left={left_margin}, right={right_margin}"
    );
}

#[test]
fn headless_hooks_pointer_hit_keyboard_focus_and_a11y_semantics_work_end_to_end() {
    use super::{WelcomeRenderHooks, WelcomeViewConfig, render_welcome_view};
    use accesskit::Role;
    use unbound_app::{
        AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome, Modifiers,
        ViewBuilder, mix_key,
    };
    use unbound_input::{PointerButton, ScopeId};
    use unbound_math::{Rect, Vec2};
    use unbound_widgets::{ButtonDesc, ButtonVariant};

    const ROOT_KEY: u64 = 0x5745_0002;
    const HOOK_CARD_BTN_KEY: u64 = 0x7777_0001;
    const HOOK_SECTION_BTN_KEY: u64 = 0x7777_0002;

    struct CustomWelcomeHooks;
    impl WelcomeRenderHooks for CustomWelcomeHooks {
        fn render_card_trailing(
            &mut self,
            view: &mut ViewBuilder<'_>,
            _card_id: &str,
            slot_id: &str,
        ) {
            if slot_id == "slot.integration" {
                view.unscoped(|ui| {
                    ui.button(
                        HOOK_CARD_BTN_KEY,
                        ButtonDesc::new(Rect::ZERO, "Configure")
                            .with_variant(ButtonVariant::Secondary),
                    );
                });
            }
        }

        fn render_section_extra(
            &mut self,
            view: &mut ViewBuilder<'_>,
            _section_id: &str,
            slot_id: &str,
        ) {
            if slot_id == "slot.section_footer" {
                view.unscoped(|ui| {
                    ui.button(
                        HOOK_SECTION_BTN_KEY,
                        ButtonDesc::new(Rect::ZERO, "Learn more")
                            .with_variant(ButtonVariant::Subtle),
                    );
                });
            }
        }
    }

    struct InteractiveWelcomeApp;
    impl Application for InteractiveWelcomeApp {
        type State = (WelcomePageModel, WelcomeViewState, Vec<WelcomeEvent>);

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            let mut model = sample_model();
            model.sections[0].custom_slot = Some("slot.section_footer".to_owned());
            let state = WelcomeViewState::from_model(&model);
            (model, state, Vec::new())
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            if let Some(ev) =
                WelcomeActionDecoder::decode_app_event(&event, ctx, &state.0, &state.1)
            {
                apply_welcome_event(&mut state.0, &mut state.1, &ev);
                state.2.push(ev);
                return EventOutcome::new(DirtyFlags::LAYOUT);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let cfg = WelcomeViewConfig::new(Locale::ZhCn);
            let mut hooks = CustomWelcomeHooks;
            render_welcome_view(ui, ROOT_KEY, &cfg, &state.0, &state.1, &mut hooks);
        }
    }

    let mut rt = AppRuntime::new(InteractiveWelcomeApp, Vec2::new(1120.0, 900.0));
    let _ = rt.frame(0.0);

    // 1. 验证自定义扩展钩子成功注入卡片尾部与分组扩展槽。
    assert!(
        rt.widget_rect(HOOK_CARD_BTN_KEY).is_some(),
        "custom card trailing hook button must be laid out"
    );
    assert!(
        rt.widget_rect(HOOK_SECTION_BTN_KEY).is_some(),
        "custom section extra hook button must be laid out"
    );

    // 2. 指针点击卡片开关与「启动时显示」勾选框，验证动作解码与状态归约闭环。
    let toggle_key = WelcomeActionDecoder::card_toggle_key(0, 0);
    let toggle_rect = rt.widget_rect(toggle_key).expect("toggle switch rect");
    let toggle_center = Vec2::new(
        toggle_rect.origin.x + toggle_rect.size.x * 0.5,
        toggle_rect.origin.y + toggle_rect.size.y * 0.5,
    );
    let _ = rt.pointer_move(toggle_center);
    let _ = rt.pointer_down(toggle_center, PointerButton::Left);
    let _ = rt.pointer_up(toggle_center, PointerButton::Left);
    let _ = rt.frame(0.0);
    assert_eq!(
        rt.state()
            .0
            .find_card("setup.auto_sync")
            .map(|c| &c.interaction),
        Some(&WelcomeCardInteraction::Toggle { enabled: true })
    );

    let startup_rect = rt
        .widget_rect(WELCOME_SHOW_ON_STARTUP_KEY)
        .expect("show-on-startup checkbox rect");
    let startup_center = Vec2::new(
        startup_rect.origin.x + startup_rect.size.x * 0.5,
        startup_rect.origin.y + startup_rect.size.y * 0.5,
    );
    let _ = rt.pointer_move(startup_center);
    let _ = rt.pointer_down(startup_center, PointerButton::Left);
    let _ = rt.pointer_up(startup_center, PointerButton::Left);
    let _ = rt.frame(0.0);
    assert!(rt.state().0.footer.show_on_startup);

    // 3. 键盘焦点流转：Tab 进入交互控件，且聚焦主操作按钮后按 Enter 发射 PrimaryActionTriggered。
    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(0.0);
    assert!(
        rt.context().focused_raw().is_some(),
        "Tab must move keyboard focus into welcome controls"
    );

    rt.focus_node(Some(WELCOME_PRIMARY_ACTION_KEY));
    let _ = rt.frame(0.0);
    let _ = rt.key(AppKey::Enter, true, Modifiers::default());
    let _ = rt.frame(0.0);
    assert!(
        rt.state().2.contains(&WelcomeEvent::PrimaryActionTriggered(
            "start_now".to_owned()
        )),
        "Enter on focused primary action button must emit PrimaryActionTriggered"
    );

    // 4. 验证 F6 地标作用域与 AccessKit 无障碍语义树（中文 Region 标签）。
    let sections_landmark = ScopeId::from_raw(mix_key(mix_key(ROOT_KEY, 0x5745_2000), 0x00f6));
    rt.focus_node(Some(toggle_key));
    assert!(rt.context().is_focus_within(sections_landmark));

    let sem = rt.semantics();
    let root_sem = sem
        .get(ROOT_KEY)
        .expect("a11y semantics tree must contain welcome page root Region");
    assert_eq!(root_sem.role, Role::Region);
    assert_eq!(root_sem.label.as_str(), "引导页");
}

fn sample_wizard_model() -> WelcomePageModel {
    WelcomePageModel::new(
        WelcomeHero::new("Studio Onboarding", "Set up your creative workspace")
            .with_badge("v2.0")
            .with_icon(FluentIcon::Home),
    )
    .with_step(
        WelcomeStep::new("step.welcome", "Welcome")
            .with_subtitle("Get oriented in a few quick steps.")
            .with_highlight("GPU-accelerated zero-copy rendering")
            .with_quick_action(
                WelcomeQuickAction::new("qa.new", "New Project")
                    .with_subtitle("Blank canvas")
                    .with_icon(FluentIcon::Folder),
            )
            .with_quick_action(
                WelcomeQuickAction::new("qa.open", "Open Workspace")
                    .with_subtitle("Browse recent")
                    .with_icon(FluentIcon::Folder),
            )
            .with_quick_action(
                WelcomeQuickAction::new("qa.import", "Import Assets")
                    .with_subtitle("From local disk")
                    .with_icon(FluentIcon::Settings),
            )
            .with_quick_action(
                WelcomeQuickAction::new("qa.docs", "Documentation")
                    .with_subtitle("Read guides")
                    .with_icon(FluentIcon::Info),
            )
            .with_footer_note("You can revisit this onboarding anytime.")
            .with_extra_link("Release notes", "https://example.com/releases"),
    )
    .with_step(
        WelcomeStep::new("step.prefs", "Preferences")
            .with_subtitle("Configure synchronization and appearance.")
            .with_section(
                WelcomeSection::new("prefs.sec", "Behavior")
                    .with_card(
                        WelcomeCardItem::toggle(
                            "prefs.sync",
                            "Automatic workspace sync",
                            "Keep preferences synchronized across sessions.",
                            false,
                        )
                        .with_icon(FluentIcon::Sync),
                    )
                    .with_card(
                        WelcomeCardItem::action(
                            "prefs.theme",
                            "Appearance",
                            "Pick light or dark Fluent theme.",
                        )
                        .with_icon(FluentIcon::Settings),
                    ),
            ),
    )
    .with_step(
        WelcomeStep::new("step.ready", "All set")
            .with_subtitle("Everything is ready to launch.")
            .with_highlight("Press Get started to begin."),
    )
}

#[test]
fn wizard_model_state_and_action_decoder_handle_steps_and_boundaries() {
    use super::{WELCOME_WIZARD_FINISH_KEY, WELCOME_WIZARD_NEXT_KEY, WELCOME_WIZARD_PREV_KEY};

    let mut model = sample_wizard_model();
    assert!(model.is_wizard());
    assert_eq!(model.step_count(), 3);

    // Serde roundtrip preserves steps.
    let json = serde_json::to_string(&model).expect("serialize wizard model");
    let restored: WelcomePageModel = serde_json::from_str(&json).expect("deserialize wizard model");
    assert_eq!(restored.steps.len(), 3);
    assert_eq!(restored.steps[0].quick_actions.len(), 4);

    let mut state = WelcomeViewState::from_model(&model);
    assert_eq!(state.current_step, 0);
    assert_eq!(state.step_count(), 3);

    // Step 0: prev -> None, next -> StepChanged(1), step_key(2) -> StepChanged(2), out-of-range -> None.
    assert_eq!(
        WelcomeActionDecoder::decode(WELCOME_WIZARD_PREV_KEY, &model, &state),
        None
    );
    assert_eq!(
        WelcomeActionDecoder::decode(WELCOME_WIZARD_NEXT_KEY, &model, &state),
        Some(WelcomeEvent::StepChanged(1))
    );
    assert_eq!(
        WelcomeActionDecoder::decode(WelcomeActionDecoder::step_key(2), &model, &state),
        Some(WelcomeEvent::StepChanged(2))
    );
    assert_eq!(
        WelcomeActionDecoder::decode(WelcomeActionDecoder::step_key(99), &model, &state),
        None
    );
    assert_eq!(
        WelcomeActionDecoder::decode(WelcomeActionDecoder::step_extra_link_key(0), &model, &state),
        Some(WelcomeEvent::ExtraLinkActivated(
            "https://example.com/releases".to_owned()
        ))
    );

    // Boundary clamping on set_step & apply_welcome_event.
    assert!(apply_welcome_event(
        &mut model,
        &mut state,
        &WelcomeEvent::StepChanged(1)
    ));
    assert_eq!(state.current_step, 1);

    // Step 1 toggle card decoding & reduction inside wizard step.
    let toggle_ev =
        WelcomeActionDecoder::decode(WelcomeActionDecoder::card_toggle_key(0, 0), &model, &state)
            .expect("step 1 card toggle must decode");
    assert_eq!(
        toggle_ev,
        WelcomeEvent::CardToggled {
            card_id: "prefs.sync".to_owned(),
            enabled: true,
        }
    );
    assert!(apply_welcome_event(&mut model, &mut state, &toggle_ev));

    // Jump to last step (clamped if >= len).
    assert!(apply_welcome_event(
        &mut model,
        &mut state,
        &WelcomeEvent::StepChanged(10)
    ));
    assert_eq!(state.current_step, 2);
    assert_eq!(
        WelcomeActionDecoder::decode(WELCOME_WIZARD_NEXT_KEY, &model, &state),
        None
    );
    assert_eq!(
        WelcomeActionDecoder::decode(WELCOME_WIZARD_PREV_KEY, &model, &state),
        Some(WelcomeEvent::StepChanged(1))
    );
    assert_eq!(
        WelcomeActionDecoder::decode(WELCOME_WIZARD_FINISH_KEY, &model, &state),
        Some(WelcomeEvent::PrimaryActionTriggered(
            "get_started".to_owned()
        ))
    );
}

#[test]
fn headless_wizard_layout_switch_a11y_tiles_and_footer_navigation_work_end_to_end() {
    use super::{
        DEFAULT_WELCOME_MAX_WIDTH_WIZARD, NoopWelcomeHooks, WELCOME_WIZARD_FINISH_KEY,
        WELCOME_WIZARD_NEXT_KEY, WELCOME_WIZARD_PREV_KEY, WelcomeViewConfig, render_welcome_view,
    };
    use accesskit::Role;
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
        mix_key,
    };
    use unbound_input::PointerButton;
    use unbound_math::Vec2;

    const ROOT_KEY: u64 = 0x5745_9900;

    struct WizardApp;
    impl Application for WizardApp {
        type State = (WelcomePageModel, WelcomeViewState, Vec<WelcomeEvent>);

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            let model = sample_wizard_model();
            let state = WelcomeViewState::from_model(&model)
                .with_layout_mode(WelcomeLayoutMode::StandaloneCentered);
            (model, state, Vec::new())
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            if let Some(ev) =
                WelcomeActionDecoder::decode_app_event(&event, ctx, &state.0, &state.1)
            {
                apply_welcome_event(&mut state.0, &mut state.1, &ev);
                state.2.push(ev);
                return EventOutcome::new(DirtyFlags::LAYOUT);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let cfg = WelcomeViewConfig::new(Locale::ZhCn);
            let mut hooks = NoopWelcomeHooks;
            render_welcome_view(ui, ROOT_KEY, &cfg, &state.0, &state.1, &mut hooks);
        }
    }

    let mut rt = AppRuntime::new(WizardApp, Vec2::new(1280.0, 900.0));
    let _ = rt.frame(0.0);

    // 1. 居中单列限宽 680-720px。
    let surface_rect = rt
        .widget_rect(mix_key(ROOT_KEY, 0x5745_c001))
        .expect("wizard surface must lay out");
    assert!(
        surface_rect.size.x <= DEFAULT_WELCOME_MAX_WIDTH_WIZARD + 1.0,
        "wizard surface width {} must be <= {}",
        surface_rect.size.x,
        DEFAULT_WELCOME_MAX_WIDTH_WIZARD
    );

    // 2. Step 0：2x2 整卡可点击快捷瓷贴，零重叠且等高；底栏有 Skip + Next，无 Back / Close。
    let qa0 = rt
        .widget_rect(WelcomeActionDecoder::quick_action_key(0))
        .expect("qa0 tile");
    let qa1 = rt
        .widget_rect(WelcomeActionDecoder::quick_action_key(1))
        .expect("qa1 tile");
    let qa2 = rt
        .widget_rect(WelcomeActionDecoder::quick_action_key(2))
        .expect("qa2 tile");
    assert!(
        qa1.origin.x >= qa0.max().x - 0.5,
        "qa0 and qa1 must not overlap"
    );
    assert!(qa2.origin.y >= qa0.max().y - 0.5, "qa2 must sit below qa0");
    assert!(
        (qa0.size.y - qa1.size.y).abs() < 1.0,
        "row tiles must have equal height"
    );

    // 点击瓷贴整卡触发 QuickActionTriggered。
    let qa0_center = Vec2::new(qa0.center().x, qa0.center().y);
    let _ = rt.pointer_move(qa0_center);
    let _ = rt.pointer_down(qa0_center, PointerButton::Left);
    let _ = rt.pointer_up(qa0_center, PointerButton::Left);
    let _ = rt.frame(0.0);
    assert!(
        rt.state()
            .2
            .contains(&WelcomeEvent::QuickActionTriggered("qa.new".to_owned()))
    );

    assert!(rt.widget_rect(WELCOME_WIZARD_PREV_KEY).is_none());
    assert!(rt.widget_rect(WELCOME_CLOSE_BUTTON_KEY).is_none());
    assert!(rt.widget_rect(WELCOME_SECONDARY_ACTION_KEY).is_some());
    let next_rect = rt
        .widget_rect(WELCOME_WIZARD_NEXT_KEY)
        .expect("next button on step 0");

    // 3. 点击「下一步」进入 Step 1（卡片流 + 隐藏视觉标签开关 + AccessKit 完整名称）。
    let next_center = Vec2::new(next_rect.center().x, next_rect.center().y);
    let _ = rt.pointer_move(next_center);
    let _ = rt.pointer_down(next_center, PointerButton::Left);
    let _ = rt.pointer_up(next_center, PointerButton::Left);
    let _ = rt.frame(0.0);
    assert_eq!(rt.state().1.current_step, 1);

    // Step 1 单列卡片，min_height >= 69px，互不重叠。
    let c0 = rt
        .widget_rect(mix_key(ROOT_KEY, 0x5745_3000))
        .expect("step 1 card 0");
    let c1 = rt
        .widget_rect(mix_key(ROOT_KEY, 0x5745_3001))
        .expect("step 1 card 1");
    assert!(
        c0.size.y >= 69.0,
        "SettingsCard min height must be >= 69px, got {}",
        c0.size.y
    );
    assert!(
        c1.origin.y >= c0.max().y - 0.5,
        "single-column cards must not overlap"
    );

    // SwitchDesc 安全包围盒 >= 42x22px，且 AccessKit 语义节点保留完整卡片标题。
    let toggle_key = WelcomeActionDecoder::card_toggle_key(0, 0);
    let sw_rect = rt.widget_rect(toggle_key).expect("step 1 switch rect");
    assert!(sw_rect.size.x >= 42.0 && sw_rect.size.y >= 22.0);
    let sem = rt.semantics();
    let sw_sem = sem.get(toggle_key).expect("switch must emit a11y node");
    assert_eq!(sw_sem.role, Role::Switch);
    assert_eq!(sw_sem.label.as_str(), "Automatic workspace sync");

    // Step 1 底部应同时存在 Back、Skip、Next。
    assert!(rt.widget_rect(WELCOME_WIZARD_PREV_KEY).is_some());
    assert!(rt.widget_rect(WELCOME_SECONDARY_ACTION_KEY).is_some());
    let next_rect_1 = rt
        .widget_rect(WELCOME_WIZARD_NEXT_KEY)
        .expect("next button on step 1");

    // 4. 点击「下一步」进入末步 Step 2：隐藏 Skip，显示 Back + Finish。
    let next1_center = Vec2::new(next_rect_1.center().x, next_rect_1.center().y);
    let _ = rt.pointer_move(next1_center);
    let _ = rt.pointer_down(next1_center, PointerButton::Left);
    let _ = rt.pointer_up(next1_center, PointerButton::Left);
    let _ = rt.frame(0.0);
    assert_eq!(rt.state().1.current_step, 2);
    assert!(rt.widget_rect(WELCOME_SECONDARY_ACTION_KEY).is_none());
    assert!(rt.widget_rect(WELCOME_WIZARD_PREV_KEY).is_some());
    assert!(rt.widget_rect(WELCOME_WIZARD_FINISH_KEY).is_some());
}

#[test]
fn headless_wizard_hero_gating_dedup_header_and_sticky_footer_in_800x600() {
    use super::{
        DEFAULT_WELCOME_MAX_WIDTH_WIZARD, NoopWelcomeHooks, WELCOME_SECONDARY_ACTION_KEY,
        WELCOME_WIZARD_FINISH_KEY, WELCOME_WIZARD_NEXT_KEY, WELCOME_WIZARD_PREV_KEY,
        WelcomeViewConfig, render_welcome_view,
    };
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
        mix_key,
    };
    use unbound_math::Vec2;

    const ROOT_KEY: u64 = 0x5745_9901;

    fn tall_wizard_model() -> WelcomePageModel {
        WelcomePageModel::new(
            WelcomeHero::new("Studio Onboarding", "Set up your creative workspace")
                .with_badge("v2.0")
                .with_icon(FluentIcon::Home),
        )
        .with_step(
            WelcomeStep::new("step.welcome", "Welcome")
                .with_subtitle("Get oriented in a few quick steps.")
                .with_section(
                    WelcomeSection::new("welcome.highlights", "")
                        .with_card(WelcomeCardItem::informational(
                            "hl.1",
                            "Native Rust Performance",
                            "Zero-copy rendering pipeline.",
                        ))
                        .with_card(WelcomeCardItem::informational(
                            "hl.2",
                            "3D Explorer",
                            "Inspect directories in 3D.",
                        ))
                        .with_card(WelcomeCardItem::informational(
                            "hl.3",
                            "Safe Integration",
                            "Reversible HKCU settings.",
                        )),
                )
                .with_quick_action(WelcomeQuickAction::new("qa.1", "New Project"))
                .with_quick_action(WelcomeQuickAction::new("qa.2", "Open Workspace")),
        )
        .with_step(
            WelcomeStep::new("step.system", "System Integration")
                .with_subtitle("Configure desktop integration.")
                .with_section(
                    WelcomeSection::new("sys.sec", "System Integration")
                        .with_description("Configure desktop integration.")
                        .with_card(WelcomeCardItem::toggle(
                            "sys.1",
                            "Win + E Shortcut",
                            "Replace default Explorer shortcut.",
                            true,
                        ))
                        .with_card(WelcomeCardItem::toggle(
                            "sys.2",
                            "Context Menu",
                            "Add open-with entry.",
                            true,
                        ))
                        .with_card(WelcomeCardItem::toggle(
                            "sys.3",
                            "Startup Launch",
                            "Start minimized in tray.",
                            false,
                        ))
                        .with_card(WelcomeCardItem::toggle(
                            "sys.4",
                            "Telemetry",
                            "Local diagnostics only.",
                            false,
                        )),
                ),
        )
        .with_step(
            WelcomeStep::new("step.ready", "All set")
                .with_subtitle("Everything is ready.")
                .with_highlight("Press Get started to begin."),
        )
    }

    struct NarrowWizardApp;
    impl Application for NarrowWizardApp {
        type State = (WelcomePageModel, WelcomeViewState);

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            let model = tall_wizard_model();
            let state = WelcomeViewState::from_model(&model)
                .with_layout_mode(WelcomeLayoutMode::WorkspaceTab);
            (model, state)
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            if let Some(ev) =
                WelcomeActionDecoder::decode_app_event(&event, ctx, &state.0, &state.1)
            {
                apply_welcome_event(&mut state.0, &mut state.1, &ev);
                return EventOutcome::new(DirtyFlags::LAYOUT);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let cfg = WelcomeViewConfig::new(Locale::ZhCn);
            let mut hooks = NoopWelcomeHooks;
            render_welcome_view(ui, ROOT_KEY, &cfg, &state.0, &state.1, &mut hooks);
        }
    }

    let mut rt = AppRuntime::new(NarrowWizardApp, Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);

    let hero_key = mix_key(ROOT_KEY, 0x5745_1000);
    let sec0_key = mix_key(ROOT_KEY, 0x5745_2100);
    let footer_inner_key = mix_key(mix_key(ROOT_KEY, 0x5745_5000), 0x03);

    // Step 0: Hero 必须渲染；空标题分组不渲染标题节点；底栏固定在 800x600 视口底部（bottom <= 600.0）。
    assert!(
        rt.widget_rect(hero_key).is_some(),
        "step 0 must render Hero card"
    );
    assert!(
        rt.widget_rect(mix_key(sec0_key, 0x01)).is_none(),
        "empty section title must not render heading node"
    );
    assert!(
        rt.widget_rect(mix_key(ROOT_KEY, 0x5745_3000)).is_some(),
        "cards inside empty-title section must still render"
    );

    let footer_rect_0 = rt
        .widget_rect(footer_inner_key)
        .expect("sticky footer inner container on step 0");
    assert!(
        footer_rect_0.size.x <= DEFAULT_WELCOME_MAX_WIDTH_WIZARD + 1.0,
        "sticky footer width {} must be <= {}",
        footer_rect_0.size.x,
        DEFAULT_WELCOME_MAX_WIDTH_WIZARD
    );
    let next_0 = rt
        .widget_rect(WELCOME_WIZARD_NEXT_KEY)
        .expect("next button on step 0");
    let skip_0 = rt
        .widget_rect(WELCOME_SECONDARY_ACTION_KEY)
        .expect("skip button on step 0");
    assert!(
        next_0.origin.y >= 0.0 && next_0.max().y <= 600.0,
        "step 0 next button must stay within 800x600 viewport: {next_0:?}"
    );
    assert!(
        skip_0.origin.y >= 0.0 && skip_0.max().y <= 600.0,
        "step 0 skip button must stay within 800x600 viewport: {skip_0:?}"
    );

    // 点击「下一步」切换至 Step 1：不渲染 Hero；与 step.title 同名的分组标题和副标题不重复渲染；底栏仍在 600px 视口内。
    let next0_center = Vec2::new(next_0.center().x, next_0.center().y);
    let _ = rt.pointer_move(next0_center);
    let _ = rt.pointer_down(next0_center, unbound_input::PointerButton::Left);
    let _ = rt.pointer_up(next0_center, unbound_input::PointerButton::Left);
    let _ = rt.frame(0.0);
    assert_eq!(rt.state().1.current_step, 1);

    assert!(
        rt.widget_rect(hero_key).is_none(),
        "step 1+ must NOT render Hero card"
    );
    assert!(
        rt.widget_rect(mix_key(sec0_key, 0x01)).is_none(),
        "duplicate section title matching step.title must be skipped"
    );
    assert!(
        rt.widget_rect(mix_key(sec0_key, 0x02)).is_none(),
        "duplicate section description must be skipped when section header is skipped"
    );
    assert!(
        rt.widget_rect(mix_key(ROOT_KEY, 0x5745_3000)).is_some(),
        "step 1 cards must still render"
    );

    let prev_1 = rt
        .widget_rect(WELCOME_WIZARD_PREV_KEY)
        .expect("prev button on step 1");
    let next_1 = rt
        .widget_rect(WELCOME_WIZARD_NEXT_KEY)
        .expect("next button on step 1");
    assert!(
        prev_1.origin.y >= 0.0 && prev_1.max().y <= 600.0,
        "step 1 prev button must stay within 800x600 viewport: {prev_1:?}"
    );
    assert!(
        next_1.origin.y >= 0.0 && next_1.max().y <= 600.0,
        "step 1 next button must stay within 800x600 viewport: {next_1:?}"
    );

    // 点击「下一步」切换至末步 Step 2：无 Hero，完成按钮仍在 800x600 视口内。
    let next1_center = Vec2::new(next_1.center().x, next_1.center().y);
    let _ = rt.pointer_move(next1_center);
    let _ = rt.pointer_down(next1_center, unbound_input::PointerButton::Left);
    let _ = rt.pointer_up(next1_center, unbound_input::PointerButton::Left);
    let _ = rt.frame(0.0);
    assert_eq!(rt.state().1.current_step, 2);
    assert!(
        rt.widget_rect(hero_key).is_none(),
        "last step must NOT render Hero card"
    );
    let finish_2 = rt
        .widget_rect(WELCOME_WIZARD_FINISH_KEY)
        .expect("finish button on last step");
    assert!(
        finish_2.origin.y >= 0.0 && finish_2.max().y <= 600.0,
        "last step finish button must stay within 800x600 viewport: {finish_2:?}"
    );
}

#[test]
fn welcome_standard_and_wizard_views_pass_headless_layout_invariants() {
    use super::{NoopWelcomeHooks, WelcomeViewConfig, render_welcome_view};
    use unbound_app::testing::assert_headless_layout_invariants;
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
    };
    use unbound_math::Vec2;

    const ROOT_KEY: u64 = 0x5745_9901;

    struct InvariantWelcomeApp {
        model: WelcomePageModel,
        state: WelcomeViewState,
    }

    impl Application for InvariantWelcomeApp {
        type State = (WelcomePageModel, WelcomeViewState);

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            (self.model.clone(), self.state.clone())
        }

        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let cfg = WelcomeViewConfig::new(Locale::EnUs);
            let mut hooks = NoopWelcomeHooks;
            render_welcome_view(ui, ROOT_KEY, &cfg, &state.0, &state.1, &mut hooks);
        }
    }

    // 1. 标准多分组欢迎页（宽窗双列 + 窄窗单列）。
    for viewport in [Vec2::new(1200.0, 900.0), Vec2::new(640.0, 900.0)] {
        let model = sample_model();
        let mut state = WelcomeViewState::new();
        state.layout_mode = WelcomeLayoutMode::WorkspaceTab;
        let mut rt = AppRuntime::new(InvariantWelcomeApp { model, state }, viewport);
        let _ = rt.frame(0.0);
        assert_headless_layout_invariants(&rt);
    }

    // 2. 多步骤向导欢迎页（Step 0 与 Step 1）。
    for step_idx in [0usize, 1usize] {
        let model = sample_wizard_model();
        let mut state = WelcomeViewState::new();
        state.layout_mode = WelcomeLayoutMode::StandaloneCentered;
        state.current_step = step_idx;
        let mut rt = AppRuntime::new(
            InvariantWelcomeApp { model, state },
            Vec2::new(960.0, 760.0),
        );
        let _ = rt.frame(0.0);
        assert_headless_layout_invariants(&rt);
    }
}

#[test]
fn t10_behavior_gaps_scroll_reset_collapse_persistence_and_wizard_guards() {
    use super::WELCOME_WIZARD_FINISH_KEY;
    use unbound_app::{
        AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome, Modifiers,
        ViewBuilder,
    };
    use unbound_input::{CommandId, TriggerPhase, builtin_commands};
    use unbound_math::Vec2;

    // 1. Gap #6: StepChanged / set_step resets content_scroll.id to step-specific key.
    let mut wizard = sample_wizard_model();
    let mut state = WelcomeViewState::from_model(&wizard);
    let scroll_id_step_0 = state.content_scroll.id;
    assert!(apply_welcome_event(
        &mut wizard,
        &mut state,
        &WelcomeEvent::StepChanged(1)
    ));
    let scroll_id_step_1 = state.content_scroll.id;
    assert_ne!(scroll_id_step_0, scroll_id_step_1);
    assert!(state.set_step(0));
    assert_eq!(state.content_scroll.id, scroll_id_step_0);

    // 2. Gap #7: sync_from_model preserves user-collapsed/expanded choices on known sections,
    //    while applying default_expanded only to newly added collapsible sections.
    let mut model = sample_model();
    let mut page_state = WelcomeViewState::from_model(&model);
    assert!(page_state.is_section_expanded("setup"));
    assert!(!page_state.is_section_expanded("tips"));
    assert!(!page_state.toggle_section("setup")); // user collapses default-expanded section
    assert!(page_state.toggle_section("tips")); // user expands default-collapsed section
    model
        .sections
        .push(WelcomeSection::new("new_sec", "New section").with_collapsible(true, true));
    page_state.sync_from_model(&model);
    assert!(
        !page_state.is_section_expanded("setup"),
        "sync_from_model must preserve user-collapsed section"
    );
    assert!(
        page_state.is_section_expanded("tips"),
        "sync_from_model must preserve user-expanded section"
    );
    assert!(
        page_state.is_section_expanded("new_sec"),
        "sync_from_model must apply default_expanded to newly added collapsible section"
    );

    // 3. Gap #8: KIND_WIZARD_FINISH requires the last step.
    let mut wiz_state = WelcomeViewState::from_model(&wizard);
    assert_eq!(
        WelcomeActionDecoder::decode(WELCOME_WIZARD_FINISH_KEY, &wizard, &wiz_state),
        None
    );
    assert!(wiz_state.set_step(1));
    assert_eq!(
        WelcomeActionDecoder::decode(WELCOME_WIZARD_FINISH_KEY, &wizard, &wiz_state),
        None
    );
    assert!(wiz_state.set_step(2));
    assert_eq!(
        WelcomeActionDecoder::decode(WELCOME_WIZARD_FINISH_KEY, &wizard, &wiz_state),
        Some(WelcomeEvent::PrimaryActionTriggered(
            "get_started".to_owned()
        ))
    );

    // 4. Gap #8: Escape & NAV_CANCEL decode to WelcomeEvent::CloseRequested.
    struct EscDecodeApp {
        model: WelcomePageModel,
        state: WelcomeViewState,
        decoded: Vec<Option<WelcomeEvent>>,
    }
    impl Application for EscDecodeApp {
        type State = (WelcomePageModel, WelcomeViewState);

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            (self.model.clone(), self.state.clone())
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            self.decoded.push(WelcomeActionDecoder::decode_app_event(
                &event, ctx, &state.0, &state.1,
            ));
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _: &Self::State, _: &mut ViewBuilder<'_>) {}
    }

    let mut rt = AppRuntime::new(
        EscDecodeApp {
            model: wizard,
            state: wiz_state,
            decoded: Vec::new(),
        },
        Vec2::new(800.0, 600.0),
    );
    rt.dispatch(AppEvent::Key {
        key: AppKey::Escape,
        pressed: true,
        modifiers: Modifiers::default(),
    });
    rt.dispatch(AppEvent::Key {
        key: AppKey::Escape,
        pressed: false,
        modifiers: Modifiers::default(),
    });
    rt.dispatch(AppEvent::Command {
        id: CommandId::new(builtin_commands::NAV_CANCEL),
        target: None,
        phase: TriggerPhase::Press,
    });
    let decoded = &rt.app().decoded;
    assert_eq!(decoded.len(), 3);
    assert_eq!(decoded[0], Some(WelcomeEvent::CloseRequested));
    assert_eq!(decoded[1], None);
    assert_eq!(decoded[2], Some(WelcomeEvent::CloseRequested));
}

fn sample_recent_model() -> WelcomePageModel {
    WelcomePageModel::new(
        WelcomeHero::new("Workspace Studio", "Jump back into your projects")
            .with_icon(FluentIcon::Home),
    )
    .with_recent_item(
        WelcomeRecentItem::new("proj.alpha", "Alpha Engine", "/work/alpha")
            .with_meta("2 hours ago")
            .with_pinned(true)
            .with_icon(FluentIcon::Folder),
    )
    .with_recent_item(
        WelcomeRecentItem::new("proj.beta", "Beta Renderer", "/work/beta").with_meta("Yesterday"),
    )
    .with_recent_item(
        WelcomeRecentItem::new("proj.missing", "Archived Scene", "/mnt/removed/scene")
            .with_invalid_reason("Drive disconnected"),
    )
}

#[test]
fn recent_items_lifecycle_pin_remove_clear_undo_and_serde_roundtrip() {
    let mut model = sample_recent_model();
    let mut state = WelcomeViewState::from_model(&model);

    // 1. Serde 往返保持置顶与失效路径字段，且旧版 JSON 缺省字段向下兼容。
    let json = serde_json::to_string(&model).expect("serialize recent model");
    let restored: WelcomePageModel = serde_json::from_str(&json).expect("deserialize recent model");
    assert_eq!(restored.recent_items.len(), 3);
    assert!(restored.recent_items[0].pinned);
    assert!(restored.recent_items[0].path_valid);
    assert!(!restored.recent_items[2].path_valid);
    assert_eq!(
        restored.recent_items[2].invalid_reason.as_deref(),
        Some("Drive disconnected")
    );

    // 2. 动作键解码：打开、置顶切换、单条移除、清空全部。
    assert_eq!(
        WelcomeActionDecoder::decode(
            WelcomeActionDecoder::recent_item_open_key(1),
            &model,
            &state
        ),
        Some(WelcomeEvent::RecentItemActivated("proj.beta".to_owned()))
    );
    assert_eq!(
        WelcomeActionDecoder::decode(WelcomeActionDecoder::recent_item_pin_key(1), &model, &state),
        Some(WelcomeEvent::RecentItemPinToggled {
            item_id: "proj.beta".to_owned(),
            pinned: true,
        })
    );
    assert_eq!(
        WelcomeActionDecoder::decode(
            WelcomeActionDecoder::recent_item_remove_key(1),
            &model,
            &state
        ),
        Some(WelcomeEvent::RecentItemRemoved("proj.beta".to_owned()))
    );
    assert_eq!(
        WelcomeActionDecoder::decode(WELCOME_RECENT_CLEAR_ALL_KEY, &model, &state),
        Some(WelcomeEvent::RecentItemsCleared)
    );
    assert_eq!(
        WelcomeActionDecoder::decode(WELCOME_RECENT_UNDO_KEY, &model, &state),
        None
    );

    // 3. 置顶切换归约。
    assert!(apply_welcome_event(
        &mut model,
        &mut state,
        &WelcomeEvent::RecentItemPinToggled {
            item_id: "proj.beta".to_owned(),
            pinned: true,
        },
    ));
    assert!(
        model
            .find_recent_item("proj.beta")
            .is_some_and(|i| i.pinned)
    );

    // 4. 单条移除进入撤销缓冲，撤销后按原下标精准恢复。
    assert!(apply_welcome_event(
        &mut model,
        &mut state,
        &WelcomeEvent::RecentItemRemoved("proj.beta".to_owned()),
    ));
    assert_eq!(model.recent_items.len(), 2);
    assert!(state.has_recent_undo());
    assert_eq!(
        state
            .recent_undo
            .as_ref()
            .map(WelcomeRecentUndoBuffer::count),
        Some(1)
    );
    assert_eq!(
        state
            .recent_undo
            .as_ref()
            .and_then(WelcomeRecentUndoBuffer::single_title),
        Some("Beta Renderer")
    );
    assert_eq!(
        WelcomeActionDecoder::decode(WELCOME_RECENT_UNDO_KEY, &model, &state),
        Some(WelcomeEvent::RecentItemsUndoRequested)
    );
    assert!(apply_welcome_event(
        &mut model,
        &mut state,
        &WelcomeEvent::RecentItemsUndoRequested,
    ));
    assert_eq!(model.recent_items.len(), 3);
    assert_eq!(model.recent_items[1].id, "proj.beta");
    assert!(!state.has_recent_undo());

    // 5. 全部清空进入批量撤销缓冲，清空后撤销完整恢复；忽略后丢弃缓冲。
    assert!(apply_welcome_event(
        &mut model,
        &mut state,
        &WelcomeEvent::RecentItemsCleared,
    ));
    assert!(model.recent_items.is_empty());
    assert_eq!(
        state
            .recent_undo
            .as_ref()
            .map(WelcomeRecentUndoBuffer::count),
        Some(3)
    );
    assert_eq!(
        WelcomeActionDecoder::decode(WELCOME_RECENT_CLEAR_ALL_KEY, &model, &state),
        None
    );
    assert!(apply_welcome_event(
        &mut model,
        &mut state,
        &WelcomeEvent::RecentItemsUndoRequested,
    ));
    assert_eq!(model.recent_items.len(), 3);
    assert!(!state.has_recent_undo());

    // 6. 移除后忽略撤销提示条。
    assert!(apply_welcome_event(
        &mut model,
        &mut state,
        &WelcomeEvent::RecentItemRemoved("proj.missing".to_owned()),
    ));
    assert_eq!(
        WelcomeActionDecoder::decode(WELCOME_RECENT_DISMISS_UNDO_KEY, &model, &state),
        Some(WelcomeEvent::RecentItemsUndoDismissed)
    );
    assert!(apply_welcome_event(
        &mut model,
        &mut state,
        &WelcomeEvent::RecentItemsUndoDismissed,
    ));
    assert!(!state.has_recent_undo());
}

#[test]
fn headless_recent_items_grouping_delete_key_clear_all_and_undo_work_end_to_end() {
    use super::{NoopWelcomeHooks, WelcomeViewConfig, render_welcome_view};
    use accesskit::Role;
    use unbound_app::testing::assert_headless_layout_invariants;
    use unbound_app::{
        AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome, Modifiers,
        ViewBuilder,
    };
    use unbound_input::PointerButton;
    use unbound_math::Vec2;

    const ROOT_KEY: u64 = 0x5745_8800;

    struct RecentWelcomeApp;
    impl Application for RecentWelcomeApp {
        type State = (WelcomePageModel, WelcomeViewState, Vec<WelcomeEvent>);

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            let model = sample_recent_model();
            let state = WelcomeViewState::from_model(&model);
            (model, state, Vec::new())
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            if let Some(ev) =
                WelcomeActionDecoder::decode_app_event(&event, ctx, &state.0, &state.1)
            {
                apply_welcome_event(&mut state.0, &mut state.1, &ev);
                state.2.push(ev);
                return EventOutcome::new(DirtyFlags::LAYOUT);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let cfg = WelcomeViewConfig::new(Locale::ZhCn);
            let mut hooks = NoopWelcomeHooks;
            render_welcome_view(ui, ROOT_KEY, &cfg, &state.0, &state.1, &mut hooks);
        }
    }

    let mut rt = AppRuntime::new(RecentWelcomeApp, Vec2::new(1080.0, 860.0));
    let _ = rt.frame(0.0);
    assert_headless_layout_invariants(&rt);

    // 1. 置顶项目应位于未置顶项目上方，且每条最近项目带 Role::ListItem 无障碍语义。
    let open0 = rt
        .widget_rect(WelcomeActionDecoder::recent_item_open_key(0))
        .expect("pinned recent item 0 rect");
    let open1 = rt
        .widget_rect(WelcomeActionDecoder::recent_item_open_key(1))
        .expect("unpinned recent item 1 rect");
    assert!(
        open1.origin.y >= open0.max().y - 0.5,
        "pinned group must render above recent group"
    );
    let sem = rt.semantics();
    let item0_sem = sem
        .get(WelcomeActionDecoder::recent_item_open_key(0))
        .expect("recent item 0 a11y node");
    assert_eq!(item0_sem.role, Role::ListItem);
    assert_eq!(item0_sem.label.as_str(), "Alpha Engine");

    // 2. 聚焦第二条最近项目并按 Delete 键触发单条移除并展示撤销提示条。
    rt.focus_node(Some(WelcomeActionDecoder::recent_item_open_key(1)));
    let _ = rt.frame(0.0);
    let _ = rt.key(AppKey::Delete, true, Modifiers::default());
    let _ = rt.frame(0.0);
    assert_eq!(rt.state().0.recent_items.len(), 2);
    assert!(rt.widget_rect(WELCOME_RECENT_UNDO_KEY).is_some());
    assert_headless_layout_invariants(&rt);

    // 3. 点击撤销提示条「撤销」按钮恢复刚删除的项目。
    let undo_rect = rt
        .widget_rect(WELCOME_RECENT_UNDO_KEY)
        .expect("undo button rect");
    let undo_center = Vec2::new(undo_rect.center().x, undo_rect.center().y);
    let _ = rt.pointer_move(undo_center);
    let _ = rt.pointer_down(undo_center, PointerButton::Left);
    let _ = rt.pointer_up(undo_center, PointerButton::Left);
    let _ = rt.frame(0.0);
    assert_eq!(rt.state().0.recent_items.len(), 3);
    assert!(rt.widget_rect(WELCOME_RECENT_UNDO_KEY).is_none());

    // 4. 点击「清空全部」后列表清空且空态与撤销提示条同时可见，点击撤销完整恢复。
    let clear_rect = rt
        .widget_rect(WELCOME_RECENT_CLEAR_ALL_KEY)
        .expect("clear all button rect");
    let clear_center = Vec2::new(clear_rect.center().x, clear_rect.center().y);
    let _ = rt.pointer_move(clear_center);
    let _ = rt.pointer_down(clear_center, PointerButton::Left);
    let _ = rt.pointer_up(clear_center, PointerButton::Left);
    let _ = rt.frame(0.0);
    assert!(rt.state().0.recent_items.is_empty());
    assert!(rt.widget_rect(WELCOME_RECENT_UNDO_KEY).is_some());
    assert_headless_layout_invariants(&rt);

    // 聚焦非最近项目按钮时按 Delete 键不应误删最近项目。
    let undo_rect2 = rt
        .widget_rect(WELCOME_RECENT_UNDO_KEY)
        .expect("undo button after clear all");
    let undo_center2 = Vec2::new(undo_rect2.center().x, undo_rect2.center().y);
    let _ = rt.pointer_move(undo_center2);
    let _ = rt.pointer_down(undo_center2, PointerButton::Left);
    let _ = rt.pointer_up(undo_center2, PointerButton::Left);
    let _ = rt.frame(0.0);
    assert_eq!(rt.state().0.recent_items.len(), 3);

    rt.focus_node(Some(WELCOME_PRIMARY_ACTION_KEY));
    let _ = rt.frame(0.0);
    let _ = rt.key(AppKey::Delete, true, Modifiers::default());
    let _ = rt.frame(0.0);
    assert_eq!(rt.state().0.recent_items.len(), 3);
}

#[test]
fn welcome_layout_and_wizard_boundaries_handle_non_finite_and_overflow_inputs() {
    use super::{
        DEFAULT_WELCOME_MAX_WIDTH_STANDALONE, DEFAULT_WELCOME_MAX_WIDTH_TAB,
        WELCOME_WIZARD_FINISH_KEY, WELCOME_WIZARD_NEXT_KEY, WelcomeViewConfig,
        resolve_welcome_columns,
    };

    // 非有限或非正视口/断点必须安全回退为单列布局。
    assert_eq!(resolve_welcome_columns(f32::NAN, 840.0), 1);
    assert_eq!(resolve_welcome_columns(1200.0, f32::NAN), 1);
    assert_eq!(resolve_welcome_columns(1200.0, f32::NEG_INFINITY), 1);
    assert_eq!(resolve_welcome_columns(1200.0, 0.0), 1);
    assert_eq!(resolve_welcome_columns(-10.0, -20.0), 1);
    assert_eq!(resolve_welcome_columns(840.0, 840.0), 2);

    // 直接写入非有限或负值 max_content_width 时，effective_max_width 应安全回退默认值。
    let mut cfg = WelcomeViewConfig {
        max_content_width: Some(f32::NAN),
        ..Default::default()
    };
    assert_eq!(
        cfg.effective_max_width(WelcomeLayoutMode::WorkspaceTab),
        DEFAULT_WELCOME_MAX_WIDTH_TAB
    );
    cfg.max_content_width = Some(-320.0);
    assert_eq!(
        cfg.effective_max_width(WelcomeLayoutMode::StandaloneCentered),
        DEFAULT_WELCOME_MAX_WIDTH_STANDALONE
    );

    // 极端 current_step == usize::MAX 下解码 Next/Finish 不得整数溢出 panic。
    let model = WelcomePageModel::new(WelcomeHero::new("App", "Sub"))
        .with_step(WelcomeStep::new("s1", "Step 1"))
        .with_step(WelcomeStep::new("s2", "Step 2"));
    let mut state = WelcomeViewState::new();
    state.current_step = usize::MAX;
    assert_eq!(
        WelcomeActionDecoder::decode(WELCOME_WIZARD_NEXT_KEY, &model, &state),
        None
    );
    assert!(matches!(
        WelcomeActionDecoder::decode(WELCOME_WIZARD_FINISH_KEY, &model, &state),
        Some(WelcomeEvent::PrimaryActionTriggered(_))
    ));
    state.reset_scroll_to_top();
    state.sync_from_model(&model);
    assert_eq!(state.current_step, 1);
}

#[test]
fn welcome_recent_item_render_sanitizes_bidi_and_control_characters() {
    use super::{NoopWelcomeHooks, WelcomeViewConfig, render_welcome_view};
    use unbound_app::testing::assert_headless_layout_invariants;
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
    };
    use unbound_math::Vec2;

    struct SanitizeWelcomeApp;
    impl Application for SanitizeWelcomeApp {
        type State = (WelcomePageModel, WelcomeViewState);

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            let model = WelcomePageModel::new(WelcomeHero::new("App", "Sub")).with_recent_item(
                WelcomeRecentItem::new("r1", "Project\u{202E}txt\x00", "/tmp/work\r\n\u{2066}dir")
                    .with_invalid_reason("missing\u{202E}file\x07"),
            );
            let state = WelcomeViewState::from_model(&model);
            (model, state)
        }

        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let cfg = WelcomeViewConfig::default();
            let mut hooks = NoopWelcomeHooks;
            render_welcome_view(ui, 0x5745_9900, &cfg, &state.0, &state.1, &mut hooks);
        }
    }

    let mut rt = AppRuntime::new(SanitizeWelcomeApp, Vec2::new(1024.0, 720.0));
    let _ = rt.frame(0.0);
    assert_headless_layout_invariants(&rt);
    let sem = rt.semantics();
    let item_sem = sem
        .get(WelcomeActionDecoder::recent_item_open_key(0))
        .expect("sanitized recent item a11y node");
    assert_eq!(item_sem.label.as_str(), "Projecttxt");
}
