//! lang-allow: 双语开始页核心单测
//! `unbound-welcome` 纯内存零 I/O 核心单元测试。

use unbound_app::i18n::Locale;
use unbound_icons::FluentIcon;
use unbound_widgets::{PersistKey, ScrollPersistence};

use super::{
    WELCOME_CLOSE_BUTTON_KEY, WELCOME_PRIMARY_ACTION_KEY, WELCOME_SCROLL_PERSIST_KEY,
    WELCOME_SECONDARY_ACTION_KEY, WELCOME_SHOW_ON_STARTUP_KEY, WelcomeActionDecoder,
    WelcomeBadgeTone, WelcomeCardInteraction, WelcomeCardItem, WelcomeEvent, WelcomeFooterConfig,
    WelcomeHero, WelcomeLayoutMode, WelcomePageModel, WelcomeQuickAction, WelcomeSection,
    WelcomeStrings, WelcomeViewState, apply_welcome_event, decode_action_key, encode_action_key,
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
fn bilingual_strings_are_complete_and_support_host_overrides() {
    let en = WelcomeStrings::for_locale(Locale::EnUs);
    let zh = WelcomeStrings::for_locale(Locale::ZhCn);

    for s in [&en, &zh] {
        assert!(!s.page_landmark_label.is_empty());
        assert!(!s.hero_landmark_label.is_empty());
        assert!(!s.sections_landmark_label.is_empty());
        assert!(!s.quick_actions_title.is_empty());
        assert!(!s.show_on_startup_label.is_empty());
        assert!(!s.primary_action_label.is_empty());
        assert!(!s.secondary_action_label.is_empty());
        assert!(!s.skip_label.is_empty());
        assert!(!s.done_label.is_empty());
        assert!(!s.close_label.is_empty());
        assert!(!s.expand_section_label.is_empty());
        assert!(!s.collapse_section_label.is_empty());
        assert!(!s.toggle_on.is_empty());
        assert!(!s.toggle_off.is_empty());
    }

    assert_eq!(en.primary_action_label, "Get started");
    assert_eq!(zh.primary_action_label, "立即开始");
    assert_eq!(zh.show_on_startup_label, "下次启动时显示开始页");

    let custom = en
        .with_primary_action_label("Launch workspace")
        .with_show_on_startup_label("Open on every launch")
        .with_quick_actions_title("Shortcuts");
    assert_eq!(custom.primary_action_label, "Launch workspace");
    assert_eq!(custom.show_on_startup_label, "Open on every launch");
    assert_eq!(custom.quick_actions_title, "Shortcuts");
}
