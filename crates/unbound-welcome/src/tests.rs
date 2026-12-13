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
    assert_eq!(root_sem.label.as_str(), "开始页");
}
