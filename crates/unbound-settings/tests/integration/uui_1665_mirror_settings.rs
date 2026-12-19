use unbound_app::i18n::Locale;
use unbound_app::settings::select_option_key;
use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, CommandId, DirtyFlags, EventOutcome,
    Modifiers, ViewBuilder,
};
use unbound_input::{PointerButton, TriggerPhase};
use unbound_math::Vec2;
use unbound_settings::{
    BuiltinSettingsModule, MirrorRewriteMode, MirrorRuleView, NoopSettingsHooks,
    SETTINGS_MIRROR_RULES_LIST_KEY, SETTINGS_MIRROR_UNDO_REMOVE_KEY,
    SETTINGS_SELECT_MIRROR_PRESET_KEY, SettingsActionDecoder, SettingsEvent, SettingsModuleId,
    SettingsRegistry, SettingsStore, SettingsViewConfig, SettingsViewState, apply_event,
    encode_action_key, mirror_rule_key_hash, mirror_rule_section_key, render_settings_view,
    settings_mirror_rule_expander_key_for_id, settings_mirror_rule_hosts_input_key,
    settings_mirror_rule_mode_select_key_for_id, settings_mirror_rule_name_input_key,
    settings_mirror_rule_target_input_key,
};
use unbound_widgets::reorder_handle_key;

const ROOT_KEY: u64 = 0x1665_0001;

struct MirrorSettingsTestApp {
    initial_rules: Vec<MirrorRuleView>,
}

impl Application for MirrorSettingsTestApp {
    type State = (SettingsStore, SettingsViewState, SettingsRegistry);

    fn init(&mut self, _: &mut AppContext) -> Self::State {
        let state = SettingsStore::default();
        let mut view_state = SettingsViewState::new();
        view_state.network_draft.mirror_rules = self.initial_rules.clone();
        if !self.initial_rules.is_empty() {
            view_state
                .expanded_sections
                .insert("network.mirrors".to_owned());
        }
        view_state.active_module = SettingsModuleId::Builtin(BuiltinSettingsModule::Network);
        (state, view_state, SettingsRegistry::with_default_modules())
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        let mut dirty = DirtyFlags::NONE;
        if let Some(ev) =
            SettingsActionDecoder::handle_mirror_reorder_event(&state.0, &mut state.1, &event, ctx)
        {
            apply_event(&mut state.0, &mut state.1, &ev);
            dirty = DirtyFlags::ALL;
        } else if let AppEvent::Click { node, .. } = &event {
            if let Some(ev) = SettingsActionDecoder::decode(*node, &state.0, &mut state.1, &state.2)
            {
                apply_event(&mut state.0, &mut state.1, &ev);
                SettingsActionDecoder::apply_pending_mirror_focus(ctx, &mut state.1);
            }
            dirty = DirtyFlags::ALL;
        }
        SettingsActionDecoder::sync_mirror_rule_inputs(ctx, &mut state.0, &mut state.1);
        EventOutcome::new(dirty)
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let cfg = SettingsViewConfig::new(Locale::EnUs);
        let mut vs = state.1.clone();
        let mut hooks = NoopSettingsHooks;
        render_settings_view(ui, ROOT_KEY, &cfg, &state.0, &mut vs, &state.2, &mut hooks);
    }
}

fn sample_rules() -> Vec<MirrorRuleView> {
    vec![
        MirrorRuleView {
            id: "rule-1".to_owned(),
            name: "GitHub Primary".to_owned(),
            enabled: true,
            source_hosts: vec!["github.com".to_owned()],
            mode: MirrorRewriteMode::PrefixWrap,
            target: "https://mirror-1.example.invalid/".to_owned(),
            priority: 10,
            bypass_proxy: true,
            fallback_to_origin: true,
            builtin: false,
            ..MirrorRuleView::default()
        },
        MirrorRuleView {
            id: "rule-2".to_owned(),
            name: "GitHub Secondary".to_owned(),
            enabled: true,
            source_hosts: vec!["github.com".to_owned()],
            mode: MirrorRewriteMode::HostReplace,
            target: "https://mirror-2.example.invalid".to_owned(),
            priority: 20,
            bypass_proxy: true,
            fallback_to_origin: true,
            builtin: false,
            ..MirrorRuleView::default()
        },
        MirrorRuleView {
            id: "rule-3".to_owned(),
            name: "GitHub Raw Template".to_owned(),
            enabled: true,
            source_hosts: vec!["raw.githubusercontent.com".to_owned()],
            mode: MirrorRewriteMode::PathTemplate,
            target: "https://cdn.example.invalid/gh/{host}/{path_trim}".to_owned(),
            priority: 30,
            bypass_proxy: true,
            fallback_to_origin: false,
            builtin: false,
            ..MirrorRuleView::default()
        },
    ]
}

#[test]
fn mirror_rules_remove_old_move_buttons_and_wire_reorderable_drag_and_keyboard() {
    let mut rt = AppRuntime::new(
        MirrorSettingsTestApp {
            initial_rules: sample_rules(),
        },
        Vec2::new(1100.0, 900.0),
    );
    let _ = rt.frame(0.0);

    // 1. 验证每个规则卡片都在左侧 dx=17px 拥有正交重排抓手槽位，且旧上移/下移按钮键不存在。
    let h0 = reorder_handle_key(
        SETTINGS_MIRROR_RULES_LIST_KEY,
        mirror_rule_key_hash("rule-1"),
    );
    let h2 = reorder_handle_key(
        SETTINGS_MIRROR_RULES_LIST_KEY,
        mirror_rule_key_hash("rule-3"),
    );
    let h0_rect = rt.widget_rect(h0).expect("rule-1 reorder handle rect");
    let h2_rect = rt.widget_rect(h2).expect("rule-3 reorder handle rect");
    let card0_rect = rt
        .widget_rect(settings_mirror_rule_expander_key_for_id("rule-1"))
        .expect("rule-1 expander header rect");
    assert!(
        (h0_rect.origin.x - card0_rect.origin.x - 17.0).abs() <= 2.5,
        "handle slot must be inset at dx=17px (handle x={}, card x={})",
        h0_rect.origin.x,
        card0_rect.origin.x
    );
    assert!(rt.widget_rect(encode_action_key(0x00A2, 1)).is_none());
    assert!(rt.widget_rect(encode_action_key(0x00A3, 0)).is_none());

    // 2. 指针拖拽重排：将 rule-1 拖至 rule-3 下方。
    let start_pos = h0_rect.center();
    let end_pos = Vec2::new(h2_rect.center().x, h2_rect.max().y + 16.0);
    rt.dispatch(AppEvent::PointerDown {
        pos: start_pos,
        button: PointerButton::Left,
        target: Some(h0),
        click_count: 1,
    });
    rt.dispatch(AppEvent::PointerMove {
        pos: Vec2::new(start_pos.x, start_pos.y + 12.0),
        hovered: Some(h0),
    });
    rt.dispatch(AppEvent::PointerMove {
        pos: end_pos,
        hovered: None,
    });
    let _ = rt.frame(0.15);
    rt.dispatch(AppEvent::PointerUp {
        pos: end_pos,
        button: PointerButton::Left,
        target: Some(h0),
    });
    let _ = rt.frame(0.016);

    let ids_after_drag: Vec<&str> = rt
        .state()
        .1
        .network_draft
        .mirror_rules
        .iter()
        .map(|r| r.id.as_str())
        .collect();
    assert_eq!(ids_after_drag, vec!["rule-2", "rule-3", "rule-1"]);
    let priorities_after_drag: Vec<u32> = rt
        .state()
        .1
        .network_draft
        .mirror_rules
        .iter()
        .map(|r| r.priority)
        .collect();
    assert_eq!(priorities_after_drag, vec![10, 20, 30]);

    // 3. 键盘重排（ReorderableItem 命令）：将 rule-1 上移一位并验证焦点锚定与 LiveRegion 播报。
    let h1_after = reorder_handle_key(
        SETTINGS_MIRROR_RULES_LIST_KEY,
        mirror_rule_key_hash("rule-1"),
    );
    rt.dispatch(AppEvent::Command {
        id: CommandId("unbound.reorder.move_up".to_owned()),
        phase: TriggerPhase::Press,
        target: Some(h1_after),
    });
    let _ = rt.frame(0.016);
    let ids_after_kbd: Vec<&str> = rt
        .state()
        .1
        .network_draft
        .mirror_rules
        .iter()
        .map(|r| r.id.as_str())
        .collect();
    assert_eq!(ids_after_kbd, vec!["rule-2", "rule-1", "rule-3"]);
    assert!(
        rt.state().1.mirror_reorder.last_announcement.is_some(),
        "keyboard reorder must emit LiveRegion announcement"
    );
}

#[test]
fn mirror_rules_preset_add_auto_expands_and_focuses_target_input() {
    let mut rt = AppRuntime::new(
        MirrorSettingsTestApp {
            initial_rules: vec![],
        },
        Vec2::new(1100.0, 900.0),
    );
    let _ = rt.frame(0.0);

    // 选择预设列表中的第 1 项并触发解码。
    let presets = MirrorRuleView::multi_source_presets();
    assert!(presets.len() >= 6);
    rt.dispatch(AppEvent::Click {
        node: select_option_key(SETTINGS_SELECT_MIRROR_PRESET_KEY, 0),
        pos: Vec2::ZERO,
        count: 1,
    });
    let _ = rt.frame(0.016);

    assert_eq!(rt.state().1.network_draft.mirror_rules.len(), 1);
    let added = rt.state().1.network_draft.mirror_rules[0].clone();
    assert!(
        rt.state()
            .1
            .is_section_expanded(&mirror_rule_section_key(&added.id, 0)),
        "newly added preset rule must auto-expand"
    );
    assert_eq!(
        rt.context().focused_raw(),
        Some(settings_mirror_rule_target_input_key(&added.id)),
        "newly added rule must auto-focus its target URL input"
    );

    // 点击「+ 添加」自定义空白骨架，同样自动展开并聚焦新规则目标地址输入框。
    rt.dispatch(AppEvent::Click {
        node: encode_action_key(0x0098, 0),
        pos: Vec2::ZERO,
        count: 1,
    });
    let _ = rt.frame(0.016);
    assert_eq!(rt.state().1.network_draft.mirror_rules.len(), 2);
    let added2 = rt.state().1.network_draft.mirror_rules[1].clone();
    assert!(
        rt.state()
            .1
            .is_section_expanded(&mirror_rule_section_key(&added2.id, 1)),
        "newly added skeleton rule must auto-expand"
    );
    assert_eq!(
        rt.context().focused_raw(),
        Some(settings_mirror_rule_target_input_key(&added2.id)),
        "newly added skeleton rule must auto-focus its target URL input"
    );
}

#[test]
fn mirror_rules_multi_version_form_live_preview_esc_enter_and_save_blocking() {
    let mut rt = AppRuntime::new(
        MirrorSettingsTestApp {
            initial_rules: sample_rules(),
        },
        Vec2::new(1100.0, 900.0),
    );
    let _ = rt.frame(0.0);

    // 展开 rule-1 并同步输入框。
    let exp_key = settings_mirror_rule_expander_key_for_id("rule-1");
    rt.dispatch(AppEvent::Click {
        node: exp_key,
        pos: Vec2::ZERO,
        count: 1,
    });
    let _ = rt.frame(0.016);

    let name_key = settings_mirror_rule_name_input_key("rule-1");
    let hosts_key = settings_mirror_rule_hosts_input_key("rule-1");
    let target_key = settings_mirror_rule_target_input_key("rule-1");
    assert!(rt.widget_rect(name_key).is_some());
    assert!(rt.widget_rect(hosts_key).is_some());
    assert!(rt.widget_rect(target_key).is_some());
    assert!(
        rt.widget_rect(settings_mirror_rule_mode_select_key_for_id("rule-1"))
            .is_some()
    );

    // 在输入框聚焦时按 Esc / Enter 不得折叠外层 SettingsExpander。
    rt.context_mut().request_focus = Some((target_key, unbound_input::FocusCause::Keyboard));
    rt.dispatch(AppEvent::Key {
        key: AppKey::Escape,
        pressed: true,
        modifiers: Modifiers::default(),
    });
    rt.dispatch(AppEvent::Key {
        key: AppKey::Enter,
        pressed: true,
        modifiers: Modifiers::default(),
    });
    let _ = rt.frame(0.016);
    assert!(
        rt.state()
            .1
            .is_section_expanded(&mirror_rule_section_key("rule-1", 0)),
        "Esc/Enter inside expanded TextInput must not collapse SettingsExpander"
    );

    // 修改规则名称、域名并切换到 PathTemplate，验证双向同步与实时预览。
    rt.context_mut()
        .set_text_input_value(name_key, "Custom PathTemplate Mirror");
    rt.context_mut()
        .set_text_input_value(hosts_key, "github.com, raw.githubusercontent.com");
    rt.context_mut()
        .set_text_input_value(target_key, "https://cdn.example.invalid/{host}/{path_trim}");
    rt.dispatch(AppEvent::Click {
        node: select_option_key(settings_mirror_rule_mode_select_key_for_id("rule-1"), 2),
        pos: Vec2::ZERO,
        count: 1,
    });
    let _ = rt.frame(0.016);

    let r0 = &rt.state().1.network_draft.mirror_rules[0];
    assert_eq!(r0.name, "Custom PathTemplate Mirror");
    assert_eq!(
        r0.source_hosts,
        vec![
            "github.com".to_owned(),
            "raw.githubusercontent.com".to_owned()
        ]
    );
    assert_eq!(r0.mode, MirrorRewriteMode::PathTemplate);
    let preview = r0
        .preview_rewrite(
            "https://github.com/unbound-ui/unbound-ui/releases/download/v1.0.0/app.zip",
        )
        .expect("path template preview");
    assert_eq!(
        preview,
        "https://cdn.example.invalid/github.com/unbound-ui/unbound-ui/releases/download/v1.0.0/app.zip"
    );

    // 清空已启用规则的目标地址：保存前必须拦截并记录结构化错误提示。
    rt.context_mut().set_text_input_value(target_key, "");
    rt.dispatch(AppEvent::Key {
        key: AppKey::Backspace,
        pressed: false,
        modifiers: Modifiers::default(),
    });
    let _ = rt.frame(0.016);
    assert!(
        rt.state()
            .1
            .network_draft
            .has_invalid_mirror_rules_for_save()
    );

    {
        let (state, view_state, registry) = rt.state_mut();
        let save_ev = SettingsActionDecoder::decode(
            encode_action_key(0x0090, 0),
            state,
            view_state,
            registry,
        );
        assert!(
            save_ev.is_none(),
            "saving invalid enabled mirror rule must be blocked"
        );
        assert!(view_state.network_save_error.is_some());
    }

    // 禁用该草稿规则后，保存不再被拦截。
    {
        let (state, view_state, registry) = rt.state_mut();
        view_state.network_draft.mirror_rules[0].enabled = false;
        let save_ev = SettingsActionDecoder::decode(
            encode_action_key(0x0090, 0),
            state,
            view_state,
            registry,
        );
        assert_eq!(save_ev, Some(SettingsEvent::NetworkSaveRequested));
        assert!(view_state.network_save_error.is_none());
    }
}

#[test]
fn mirror_rules_delete_and_undo_restore_roundtrip() {
    let mut rt = AppRuntime::new(
        MirrorSettingsTestApp {
            initial_rules: sample_rules(),
        },
        Vec2::new(1100.0, 900.0),
    );
    let _ = rt.frame(0.0);

    // 删除第 2 条规则（rule-2）。
    rt.dispatch(AppEvent::Click {
        node: encode_action_key(0x00A7, 1),
        pos: Vec2::ZERO,
        count: 1,
    });
    let _ = rt.frame(0.016);

    assert_eq!(rt.state().1.network_draft.mirror_rules.len(), 2);
    assert_eq!(rt.state().1.network_draft.mirror_rules[1].id, "rule-3");
    assert_eq!(rt.state().1.network_draft.mirror_rules[1].priority, 20);
    assert!(
        rt.widget_rect(SETTINGS_MIRROR_UNDO_REMOVE_KEY).is_some(),
        "Undo restore button must appear after deleting a mirror rule"
    );

    // 点击撤销恢复按钮，rule-2 恢复至原位置并重新编号优先级。
    rt.dispatch(AppEvent::Click {
        node: SETTINGS_MIRROR_UNDO_REMOVE_KEY,
        pos: Vec2::ZERO,
        count: 1,
    });
    let _ = rt.frame(0.016);

    let restored_ids: Vec<&str> = rt
        .state()
        .1
        .network_draft
        .mirror_rules
        .iter()
        .map(|r| r.id.as_str())
        .collect();
    assert_eq!(restored_ids, vec!["rule-1", "rule-2", "rule-3"]);
    let priorities: Vec<u32> = rt
        .state()
        .1
        .network_draft
        .mirror_rules
        .iter()
        .map(|r| r.priority)
        .collect();
    assert_eq!(priorities, vec![10, 20, 30]);
    assert!(rt.widget_rect(SETTINGS_MIRROR_UNDO_REMOVE_KEY).is_none());
}
