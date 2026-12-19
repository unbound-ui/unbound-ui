//! `#1714` `[4/5]` 设置侧边栏跨区排序分组、单源持久化、右键菜单 CRUD、内联重命名与镜像规则列表排序单元测试。

use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome, Modifiers,
    PersistedUiStateSnapshot, UiStateScope, ViewBuilder,
};
use unbound_icons::FluentIcon;
use unbound_input::commands::builtin_commands;
use unbound_math::{Rect, Vec2};
use unbound_widgets::reorder::{
    DropPlacement, LinearOrderOverlay, PersistedReorderLayout, ReorderDropTarget,
    ReorderLayoutOverlay, ReorderMenuAction, ReorderNode, UserGroupKind,
};
use unbound_widgets::{PersistKey, WidgetIcon};

use crate::{
    BuiltinSettingsModule, LocalizedText, MirrorRuleView, NoopSettingsHooks,
    SETTINGS_SIDEBAR_FOOTER_LAYOUT_PERSIST_KEY, SETTINGS_SIDEBAR_LAYOUT_PERSIST_KEY,
    SETTINGS_SIDEBAR_RENAME_INPUT_KEY, SettingsActionDecoder, SettingsEvent,
    SettingsModuleDescriptor, SettingsModuleId, SettingsRegistry, SettingsSidebarReorderOps,
    SettingsSidebarZone, SettingsStore, SettingsStrings, SettingsViewConfig, SettingsViewState,
    SidebarContextTarget, SidebarEntry, SidebarReorderOutcome, apply_event, encode_action_key,
    project_settings_sidebar_for_store, render_settings_view,
    settings_mirror_rule_expander_key_for_id, settings_sidebar_group_key,
    settings_sidebar_user_sep_key,
};

fn build_registry_with_two_footer_items() -> SettingsRegistry {
    let mut reg = SettingsRegistry::with_default_modules();
    reg.register_footer_module(SettingsModuleDescriptor::new(
        SettingsModuleId::Custom("about".to_owned()),
        LocalizedText::new("About"),
        LocalizedText::new("About this app"),
        WidgetIcon::fluent(FluentIcon::Info),
    ));
    reg.register_footer_module(SettingsModuleDescriptor::new(
        SettingsModuleId::Custom("help".to_owned()),
        LocalizedText::new("Help"),
        LocalizedText::new("Help and documentation"),
        WidgetIcon::fluent(FluentIcon::Info),
    ));
    reg
}

fn nav_key_for_module(registry: &SettingsRegistry, module_id: &SettingsModuleId) -> u64 {
    let idx = registry
        .modules()
        .iter()
        .position(|m| &m.id == module_id)
        .unwrap_or(0);
    encode_action_key(0x0001, idx as u32)
}

struct ReorderTestHarnessState {
    settings: SettingsStore,
    view_state: SettingsViewState,
    registry: SettingsRegistry,
}

struct ReorderTestApp {
    with_two_footer: bool,
    with_mirrors: bool,
}

impl Application for ReorderTestApp {
    type State = ReorderTestHarnessState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        let settings = SettingsStore::default();
        let mut view_state = SettingsViewState::default();
        if self.with_mirrors {
            view_state.network_draft.mirror_rules = vec![
                MirrorRuleView::blank_skeleton("m1", "Mirror 1", vec![], 1),
                MirrorRuleView::blank_skeleton("m2", "Mirror 2", vec![], 2),
                MirrorRuleView::blank_skeleton("m3", "Mirror 3", vec![], 3),
            ];
        }
        let registry = if self.with_two_footer {
            build_registry_with_two_footer_items()
        } else {
            SettingsRegistry::with_default_modules()
        };
        if self.with_mirrors {
            view_state.active_module = SettingsModuleId::Builtin(BuiltinSettingsModule::Network);
            view_state
                .expanded_sections
                .insert("network.mirrors".to_owned());
        }
        ReorderTestHarnessState {
            settings,
            view_state,
            registry,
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
        let mut hooks = NoopSettingsHooks;
        let mut vs_clone = state.view_state.clone();
        render_settings_view(
            ui,
            0x5e77_1714,
            &cfg,
            &state.settings,
            &mut vs_clone,
            &state.registry,
            &mut hooks,
        );
    }
}

#[test]
fn settings_view_config_defaults_allow_reorder_and_deterministic_persist_key() {
    let cfg = SettingsViewConfig::default();
    assert!(cfg.allow_sidebar_reorder);
    assert!(cfg.allow_mirror_rule_reorder);
    assert_eq!(
        cfg.resolved_sidebar_reorder_scope(),
        UiStateScope::Persistent(PersistKey::new(SETTINGS_SIDEBAR_LAYOUT_PERSIST_KEY))
    );
    assert_eq!(
        cfg.resolved_sidebar_footer_reorder_scope(),
        UiStateScope::Persistent(PersistKey::new(SETTINGS_SIDEBAR_FOOTER_LAYOUT_PERSIST_KEY))
    );

    // 显式覆写 PersistKey 与关闭逃生舱。
    let overridden = SettingsViewConfig::default()
        .with_sidebar_persist_key("custom/settings/sidebar")
        .with_allow_sidebar_reorder(false)
        .with_allow_mirror_rule_reorder(false);
    assert!(!overridden.allow_sidebar_reorder);
    assert!(!overridden.allow_mirror_rule_reorder);
    assert_eq!(
        overridden.resolved_sidebar_reorder_scope(),
        UiStateScope::Persistent(PersistKey::new("custom/settings/sidebar"))
    );

    let ephemeral =
        SettingsViewConfig::default().with_sidebar_reorder_scope(UiStateScope::Ephemeral);
    assert_eq!(
        ephemeral.resolved_sidebar_reorder_scope(),
        UiStateScope::Ephemeral
    );
    assert_eq!(
        ephemeral.resolved_sidebar_footer_reorder_scope(),
        UiStateScope::Ephemeral
    );
}

#[test]
fn cross_zone_reorder_preserves_registry_baseline_and_resets_cleanly() {
    let registry = SettingsRegistry::with_default_modules();
    let cfg = SettingsViewConfig::default();
    let ctx = AppContext::new(Vec2::new(1280.0, 800.0));
    let store = SettingsStore::default();
    let rev_before = store.revision();

    // 默认无覆盖层时严格等于 ADR-0079 三段式基线投影。
    let baseline = {
        let store = ctx.state_store();
        project_settings_sidebar_for_store(&store, &registry, &cfg)
    };
    assert_eq!(baseline, registry.project_sidebar(cfg.locale));

    // 将 System 分区的 updates 跨区拖拽到 Experience 分区 appearance 之前。
    assert!(SettingsSidebarReorderOps::move_main_node(
        &ctx,
        &registry,
        &cfg,
        SettingsModuleId::Builtin(BuiltinSettingsModule::Updates).id_str(),
        &ReorderDropTarget::new(
            SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance).id_str(),
            DropPlacement::Before,
        ),
    ));

    let reordered = {
        let store = ctx.state_store();
        project_settings_sidebar_for_store(&store, &registry, &cfg)
    };
    let flat_ids: Vec<String> = reordered
        .flatten_main_items()
        .into_iter()
        .map(|(_, id)| id.id_str().to_owned())
        .collect();
    assert_eq!(flat_ids.first().map(String::as_str), Some("updates"));
    assert_eq!(flat_ids.get(1).map(String::as_str), Some("appearance"));

    // 单一真源验证：SettingsStore 零变更，且 PersistedUiStateSnapshot::reorder_layouts 仅包含该键。
    assert_eq!(store.revision(), rev_before);
    assert!(!store.is_dirty());
    let persisted = ctx.state_store().reorder_layouts().export_persisted();
    assert!(persisted.contains_key(&PersistKey::new(SETTINGS_SIDEBAR_LAYOUT_PERSIST_KEY)));

    // 确认脏标与版本号已递增。
    assert!(ctx.state_store().reorder_layouts().is_persistent_dirty());
    let rev_after_move = ctx.state_store().reorder_layouts().persistent_revision();
    assert!(rev_after_move >= 1);

    // 一键恢复默认排序回到 ADR-0079 三段式基线，且递增版本号。
    let mut view_state = SettingsViewState::default();
    assert!(SettingsSidebarReorderOps::reset_to_default(
        &ctx,
        &mut view_state,
        &cfg
    ));
    let after_reset = {
        let store = ctx.state_store();
        project_settings_sidebar_for_store(&store, &registry, &cfg)
    };
    assert_eq!(after_reset, baseline);
    assert!(ctx.state_store().reorder_layouts().persistent_revision() > rev_after_move);
    assert_eq!(store.revision(), rev_before);
    assert!(!store.is_dirty());
}

#[test]
fn separator_and_single_level_collapsible_group_crud_and_lossless_ungroup() {
    let registry = SettingsRegistry::with_default_modules();
    let cfg = SettingsViewConfig::default();
    let ctx = AppContext::new(Vec2::new(1280.0, 800.0));
    let strings = SettingsStrings::EN;

    // 1. 插入自定义分隔线并校验投影出现 SidebarEntry::UserSeparator。
    let sep_id = SettingsSidebarReorderOps::insert_separator_adjacent(
        &ctx,
        &registry,
        &cfg,
        "appearance",
        true,
    )
    .expect("should insert user separator");
    let proj_sep = {
        let store = ctx.state_store();
        project_settings_sidebar_for_store(&store, &registry, &cfg)
    };
    assert!(
        proj_sep
            .entries
            .iter()
            .any(|e| matches!(e, SidebarEntry::UserSeparator { id } if id == &sep_id))
    );

    // 2. 删除自定义分隔线。
    assert!(SettingsSidebarReorderOps::delete_separator(
        &ctx, &registry, &cfg, &sep_id
    ));
    let proj_no_sep = {
        let store = ctx.state_store();
        project_settings_sidebar_for_store(&store, &registry, &cfg)
    };
    assert!(
        !proj_no_sep
            .entries
            .iter()
            .any(|e| matches!(e, SidebarEntry::UserSeparator { .. }))
    );

    // 3. 新建单层可折叠分组并拖入 2 个模块。
    let grp_id = SettingsSidebarReorderOps::create_group(
        &ctx,
        &registry,
        &cfg,
        Some("appearance"),
        Some(strings.sidebar_reorder_default_group_title),
    )
    .expect("should create group");
    assert!(SettingsSidebarReorderOps::move_main_node(
        &ctx,
        &registry,
        &cfg,
        "background",
        &ReorderDropTarget::new(grp_id.clone(), DropPlacement::IntoGroup),
    ));

    let proj_grp = {
        let store = ctx.state_store();
        project_settings_sidebar_for_store(&store, &registry, &cfg)
    };
    let grp_entry = proj_grp.entries.iter().find_map(|e| match e {
        SidebarEntry::CollapsibleGroup {
            id,
            title,
            collapsed,
            children,
        } if id == &grp_id => Some((title.clone(), *collapsed, children.len())),
        _ => None,
    });
    assert_eq!(grp_entry, Some(("New Group".to_owned(), false, 2)));

    // 4. 折叠分组与重命名分组。
    assert_eq!(
        SettingsSidebarReorderOps::toggle_group_collapsed(&ctx, &registry, &cfg, &grp_id),
        Some(true)
    );
    assert!(SettingsSidebarReorderOps::rename_group(
        &ctx, &registry, &cfg, &grp_id, "Visuals"
    ));
    let proj_collapsed = {
        let store = ctx.state_store();
        project_settings_sidebar_for_store(&store, &registry, &cfg)
    };
    let grp_after = proj_collapsed.entries.iter().find_map(|e| match e {
        SidebarEntry::CollapsibleGroup {
            id,
            title,
            collapsed,
            ..
        } if id == &grp_id => Some((title.clone(), *collapsed)),
        _ => None,
    });
    assert_eq!(grp_after, Some(("Visuals".to_owned(), true)));

    // 5. 解散分组：全部子项无损退回原位，零模块丢失。
    let before_count = proj_collapsed.flatten_main_items().len();
    assert!(SettingsSidebarReorderOps::ungroup(
        &ctx, &registry, &cfg, &grp_id
    ));
    let proj_ungrouped = {
        let store = ctx.state_store();
        project_settings_sidebar_for_store(&store, &registry, &cfg)
    };
    assert!(
        !proj_ungrouped
            .entries
            .iter()
            .any(|e| matches!(e, SidebarEntry::CollapsibleGroup { .. }))
    );
    let after_ids: Vec<String> = proj_ungrouped
        .flatten_main_items()
        .into_iter()
        .map(|(_, id)| id.id_str().to_owned())
        .collect();
    assert_eq!(after_ids.len(), before_count);
    assert!(after_ids.iter().any(|s| s == "appearance"));
    assert!(after_ids.iter().any(|s| s == "background"));
}

#[test]
fn hard_depth_cap_blocks_nested_groups_on_commit_and_hydration() {
    let registry = SettingsRegistry::with_default_modules();
    let cfg = SettingsViewConfig::default();
    let ctx = AppContext::new(Vec2::new(1280.0, 800.0));

    // 构造非法 2 层嵌套分组（user_grp:1 内嵌套 user_grp:2），模拟外部快照注入。
    let mut illegal_overlay = ReorderLayoutOverlay::new();
    illegal_overlay.nodes = vec![ReorderNode::UserGroup {
        id: "user_grp:1".to_owned(),
        title: "Outer".to_owned(),
        kind: UserGroupKind::Collapsible,
        collapsed: false,
        children: vec![
            ReorderNode::ItemRef("appearance".to_owned()),
            ReorderNode::UserGroup {
                id: "user_grp:2".to_owned(),
                title: "NestedIllegal".to_owned(),
                kind: UserGroupKind::Collapsible,
                collapsed: false,
                children: vec![ReorderNode::ItemRef("background".to_owned())],
            },
        ],
    }];

    let mut snapshot = PersistedUiStateSnapshot::default();
    snapshot.reorder_layouts.insert(
        PersistKey::new(SETTINGS_SIDEBAR_LAYOUT_PERSIST_KEY),
        PersistedReorderLayout::Hierarchical(illegal_overlay),
    );
    ctx.state_store_mut()
        .reorder_layouts_mut()
        .hydrate_persisted(&snapshot.reorder_layouts);

    // 水合不置脏标、不递增版本号。
    assert!(!ctx.state_store().reorder_layouts().is_persistent_dirty());
    assert_eq!(ctx.state_store().reorder_layouts().persistent_revision(), 0);

    // 投影时必须自动拍平至 1 层，绝不允许 2 层嵌套，且子项零丢失。
    let proj = {
        let store = ctx.state_store();
        project_settings_sidebar_for_store(&store, &registry, &cfg)
    };
    for entry in &proj.entries {
        if let SidebarEntry::CollapsibleGroup { children, .. } = entry {
            for child in children {
                assert!(
                    matches!(child, SidebarEntry::Item { .. }),
                    "nested collapsible group must be flattened to depth 1"
                );
            }
        }
    }
    let flat_ids: Vec<String> = proj
        .flatten_main_items()
        .into_iter()
        .map(|(_, id)| id.id_str().to_owned())
        .collect();
    assert!(flat_ids.iter().any(|s| s == "appearance"));
    assert!(flat_ids.iter().any(|s| s == "background"));
}

#[test]
fn inline_rename_enter_commits_and_esc_cancels() {
    let registry = SettingsRegistry::with_default_modules();
    let cfg = SettingsViewConfig::default();
    let ctx = AppContext::new(Vec2::new(1280.0, 800.0));
    let mut view_state = SettingsViewState::default();

    let grp_id = SettingsSidebarReorderOps::create_group(
        &ctx,
        &registry,
        &cfg,
        Some("appearance"),
        Some("Group A"),
    )
    .expect("create group");

    // 开启内联重命名并修改草稿，按 Esc 取消恢复原名。
    SettingsSidebarReorderOps::begin_inline_rename(
        &ctx,
        &mut view_state,
        &grp_id,
        "Group A",
        false,
    );
    ctx.set_text_input_value(
        SETTINGS_SIDEBAR_RENAME_INPUT_KEY,
        "Temporary Name".to_owned(),
    );
    SettingsActionDecoder::sync_text_inputs(&ctx, &mut view_state, &registry, &cfg);
    let esc_out = SettingsSidebarReorderOps::handle_key_event(
        AppKey::Escape,
        Modifiers::default(),
        &ctx,
        &mut view_state,
        &registry,
        &cfg,
    );
    SettingsSidebarReorderOps::sync_cached_overlays(&ctx, &mut view_state, &cfg);
    assert_eq!(esc_out, crate::SettingsKeyOutcome::Consumed);
    assert!(view_state.sidebar_reorder.renaming_group.is_none());

    // 再次开启内联重命名并按 Enter 提交。
    SettingsSidebarReorderOps::begin_inline_rename(
        &ctx,
        &mut view_state,
        &grp_id,
        "Group A",
        false,
    );
    ctx.set_text_input_value(
        SETTINGS_SIDEBAR_RENAME_INPUT_KEY,
        "Pinned Visuals".to_owned(),
    );
    SettingsActionDecoder::sync_text_inputs(&ctx, &mut view_state, &registry, &cfg);
    let enter_out = SettingsSidebarReorderOps::handle_key_event(
        AppKey::Enter,
        Modifiers::default(),
        &ctx,
        &mut view_state,
        &registry,
        &cfg,
    );
    SettingsSidebarReorderOps::sync_cached_overlays(&ctx, &mut view_state, &cfg);
    assert_eq!(enter_out, crate::SettingsKeyOutcome::Consumed);
    assert!(view_state.sidebar_reorder.renaming_group.is_none());

    let proj = {
        let store = ctx.state_store();
        project_settings_sidebar_for_store(&store, &registry, &cfg)
    };
    assert!(proj.entries.iter().any(|e| matches!(
        e,
        SidebarEntry::CollapsibleGroup { id, title, .. }
            if id == &grp_id && title == "Pinned Visuals"
    )));
}

#[test]
fn footer_stays_anchored_and_only_supports_internal_swap() {
    let mut rt = AppRuntime::new(
        ReorderTestApp {
            with_two_footer: true,
            with_mirrors: false,
        },
        Vec2::new(1280.0, 900.0),
    );
    rt.frame(0.016);

    let cfg = SettingsViewConfig::default();
    let registry = rt.state().registry.clone();
    let before = {
        let store = rt.context().state_store();
        project_settings_sidebar_for_store(&store, &registry, &cfg)
    };
    let before_footer: Vec<&str> = before
        .footer_items
        .iter()
        .map(|f| f.module_id.id_str())
        .collect();
    assert_eq!(before_footer, vec!["about", "help"]);

    // 聚焦底部第二项（help），执行 REORDER_MOVE_UP 内部互换。
    let help_key = nav_key_for_module(&registry, &SettingsModuleId::Custom("help".to_owned()));
    rt.focus_node(Some(help_key));
    let mut view_state = rt.state().view_state.clone();
    let _ = SettingsStore::default();
    let outcome = SettingsSidebarReorderOps::handle_reorder_command(
        rt.context(),
        &mut view_state,
        &registry,
        &cfg,
        builtin_commands::REORDER_MOVE_UP,
    );
    SettingsSidebarReorderOps::sync_cached_overlays(rt.context(), &mut view_state, &cfg);
    assert_eq!(
        outcome,
        SidebarReorderOutcome::Consumed {
            focus_node: Some(help_key),
        }
    );

    let after = {
        let store = rt.context().state_store();
        project_settings_sidebar_for_store(&store, &registry, &cfg)
    };
    let after_footer: Vec<&str> = after
        .footer_items
        .iter()
        .map(|f| f.module_id.id_str())
        .collect();
    assert_eq!(after_footer, vec!["help", "about"]);
    // 底栏模块绝不会混入主滚动区。
    assert!(
        !after
            .flatten_main_items()
            .iter()
            .any(|(_, id)| id.id_str() == "about" || id.id_str() == "help")
    );
}

#[test]
fn keyboard_reorder_commands_move_sidebar_and_mirror_rules_with_focus_follow() {
    let mut rt = AppRuntime::new(
        ReorderTestApp {
            with_two_footer: false,
            with_mirrors: true,
        },
        Vec2::new(1280.0, 900.0),
    );
    rt.frame(0.016);

    let cfg = SettingsViewConfig::default();
    let registry = rt.state().registry.clone();
    let mut settings = SettingsStore::default();
    let mut view_state = rt.state().view_state.clone();

    // 1. 侧栏模块键盘下移与置底，焦点跟随被移动模块。
    let app_key = nav_key_for_module(
        &registry,
        &SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance),
    );
    rt.focus_node(Some(app_key));
    assert!(SettingsSidebarReorderOps::is_reorderable_item_focused(
        rt.context(),
        &view_state,
        &registry,
        &cfg,
    ));
    let down_out = SettingsSidebarReorderOps::handle_reorder_command(
        rt.context(),
        &mut view_state,
        &registry,
        &cfg,
        builtin_commands::REORDER_MOVE_DOWN,
    );
    SettingsSidebarReorderOps::sync_cached_overlays(rt.context(), &mut view_state, &cfg);
    assert_eq!(
        down_out,
        SidebarReorderOutcome::Consumed {
            focus_node: Some(app_key),
        }
    );
    let proj_down = {
        let store = rt.context().state_store();
        project_settings_sidebar_for_store(&store, &registry, &cfg)
    };
    let ids_down: Vec<String> = proj_down
        .flatten_main_items()
        .into_iter()
        .map(|(_, id)| id.id_str().to_owned())
        .collect();
    assert_eq!(ids_down.get(1).map(String::as_str), Some("appearance"));

    // 置底后 appearance 位于主列表末尾。
    let bottom_out = SettingsSidebarReorderOps::handle_reorder_command(
        rt.context(),
        &mut view_state,
        &registry,
        &cfg,
        builtin_commands::REORDER_MOVE_BOTTOM,
    );
    SettingsSidebarReorderOps::sync_cached_overlays(rt.context(), &mut view_state, &cfg);
    assert_eq!(
        bottom_out,
        SidebarReorderOutcome::Consumed {
            focus_node: Some(app_key),
        }
    );
    let proj_bottom = {
        let store = rt.context().state_store();
        project_settings_sidebar_for_store(&store, &registry, &cfg)
    };
    assert_eq!(
        proj_bottom
            .flatten_main_items()
            .last()
            .map(|(_, id)| id.id_str().to_owned()),
        Some("appearance".to_owned())
    );

    // 2. 镜像规则列表键盘置顶：焦点在第 3 项（id="m3", idx=2），发射 MirrorRuleReordered { from: 2, to: 0 } 且焦点跟随至稳定 ID 键。
    let m3_key = settings_mirror_rule_expander_key_for_id("m3");
    rt.focus_node(Some(m3_key));
    assert!(SettingsSidebarReorderOps::is_reorderable_item_focused(
        rt.context(),
        &view_state,
        &registry,
        &cfg,
    ));
    let mirror_out = SettingsSidebarReorderOps::handle_reorder_command(
        rt.context(),
        &mut view_state,
        &registry,
        &cfg,
        builtin_commands::REORDER_MOVE_TOP,
    );
    SettingsSidebarReorderOps::sync_cached_overlays(rt.context(), &mut view_state, &cfg);
    assert_eq!(
        mirror_out,
        SidebarReorderOutcome::Event {
            event: SettingsEvent::MirrorRuleReordered { from: 2, to: 0 },
            focus_node: Some(m3_key),
        }
    );
    if let SidebarReorderOutcome::Event { event, .. } = mirror_out {
        apply_event(&mut settings, &mut view_state, &event);
    }
    let rule_ids: Vec<&str> = view_state
        .network_draft
        .mirror_rules
        .iter()
        .map(|r| r.id.as_str())
        .collect();
    assert_eq!(rule_ids, vec!["m3", "m1", "m2"]);
}

#[test]
fn pointer_drag_preview_esc_rollback_has_zero_dirty_and_commit_persists() {
    let mut rt = AppRuntime::new(
        ReorderTestApp {
            with_two_footer: false,
            with_mirrors: false,
        },
        Vec2::new(1280.0, 900.0),
    );
    rt.frame(0.016);

    let cfg = SettingsViewConfig::default();
    let registry = rt.state().registry.clone();
    let settings = SettingsStore::default();
    let mut view_state = rt.state().view_state.clone();

    let app_key = nav_key_for_module(
        &registry,
        &SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance),
    );
    let bg_key = nav_key_for_module(
        &registry,
        &SettingsModuleId::Builtin(BuiltinSettingsModule::Background),
    );
    let app_rect = rt.widget_rect(app_key).expect("appearance rect");
    let bg_rect = rt.widget_rect(bg_key).expect("background rect");
    view_state
        .sidebar_reorder
        .last_item_rects
        .insert(app_key, app_rect);
    view_state
        .sidebar_reorder
        .last_item_rects
        .insert(bg_key, bg_rect);

    // 1. 拖拽超 4dp 进入 Preview，随后 Esc 回滚：零脏标、零版本号递增。
    let start = Vec2::new(app_rect.center().x, app_rect.center().y);
    let drop_below_bg = Vec2::new(bg_rect.center().x, bg_rect.origin.y + bg_rect.size.y - 2.0);
    let _ = SettingsActionDecoder::handle_reorder_pointer_down(
        app_key,
        start,
        rt.context(),
        &settings,
        &mut view_state,
        &registry,
        &cfg,
    );
    let _ = SettingsSidebarReorderOps::handle_pointer_move(
        rt.context(),
        &mut view_state,
        &registry,
        &cfg,
        drop_below_bg,
        0.016,
    );
    SettingsSidebarReorderOps::sync_cached_overlays(rt.context(), &mut view_state, &cfg);
    assert!(view_state.sidebar_reorder.main_drag.is_dragging());
    assert!(
        !rt.context()
            .state_store()
            .reorder_layouts()
            .is_persistent_dirty()
    );
    assert_eq!(
        rt.context()
            .state_store()
            .reorder_layouts()
            .persistent_revision(),
        0
    );

    let esc = SettingsActionDecoder::handle_key_event(
        AppKey::Escape,
        Modifiers::default(),
        &mut view_state,
        &registry,
        rt.context(),
        cfg.locale,
    );
    assert_eq!(esc, crate::SettingsKeyOutcome::Consumed);
    assert!(!view_state.sidebar_reorder.main_drag.is_dragging());
    assert!(
        !rt.context()
            .state_store()
            .reorder_layouts()
            .is_persistent_dirty()
    );
    assert_eq!(
        rt.context()
            .state_store()
            .reorder_layouts()
            .persistent_revision(),
        0
    );

    // 2. 再次拖拽并抬起：唯一 Commit 点置脏标并提交新顺序。
    let _ = SettingsActionDecoder::handle_reorder_pointer_down(
        app_key,
        start,
        rt.context(),
        &settings,
        &mut view_state,
        &registry,
        &cfg,
    );
    let _ = SettingsSidebarReorderOps::handle_pointer_move(
        rt.context(),
        &mut view_state,
        &registry,
        &cfg,
        drop_below_bg,
        0.016,
    );
    SettingsSidebarReorderOps::sync_cached_overlays(rt.context(), &mut view_state, &cfg);
    let _ = rt.frame(0.15);
    let up = SettingsSidebarReorderOps::handle_pointer_up(
        rt.context(),
        &mut view_state,
        &registry,
        &cfg,
        drop_below_bg,
    );
    SettingsSidebarReorderOps::sync_cached_overlays(rt.context(), &mut view_state, &cfg);
    assert!(matches!(up, SidebarReorderOutcome::Consumed { .. }));
    assert!(
        rt.context()
            .state_store()
            .reorder_layouts()
            .is_persistent_dirty()
    );
    assert_eq!(
        rt.context()
            .state_store()
            .reorder_layouts()
            .persistent_revision(),
        1
    );

    // 3. 写回 view_state 并重新渲染一帧验证无崩溃且新顺序生效。
    rt.state_mut().view_state = view_state;
    rt.frame(0.016);
    let proj = {
        let store = rt.context().state_store();
        project_settings_sidebar_for_store(&store, &registry, &cfg)
    };
    let ids: Vec<String> = proj
        .flatten_main_items()
        .into_iter()
        .map(|(_, id)| id.id_str().to_owned())
        .collect();
    assert_eq!(ids.first().map(String::as_str), Some("background"));
    assert_eq!(ids.get(1).map(String::as_str), Some("appearance"));
}

#[test]
fn context_menu_crud_and_opt_out_escape_hatch() {
    let registry = SettingsRegistry::with_default_modules();
    let ctx = AppContext::new(Vec2::new(1280.0, 800.0));
    let mut view_state = SettingsViewState::default();

    // 关闭逃生舱：右键菜单不打开。
    let disabled_cfg = SettingsViewConfig::default().with_allow_sidebar_reorder(false);
    assert!(!SettingsSidebarReorderOps::open_context_menu(
        &mut view_state,
        SidebarContextTarget::Item {
            module_id: "appearance".to_owned(),
            in_group: false,
        },
        Vec2::new(40.0, 80.0),
        None,
        &disabled_cfg,
    ));

    // 默认开启：右键菜单包含新建分组、插入分隔线与恢复默认排序。
    let enabled_cfg = SettingsViewConfig::default();
    assert!(SettingsSidebarReorderOps::open_context_menu(
        &mut view_state,
        SidebarContextTarget::Item {
            module_id: "appearance".to_owned(),
            in_group: false,
        },
        Vec2::new(40.0, 80.0),
        None,
        &enabled_cfg,
    ));
    assert!(view_state.sidebar_reorder.context_menu.is_open());
    let menu_desc = SettingsSidebarReorderOps::build_context_menu_desc(&view_state, &enabled_cfg)
        .expect("menu desc");
    assert!(!menu_desc.items.is_empty());

    // 执行“新建分组”动作自动进入内联重命名模式。
    let outcome = SettingsSidebarReorderOps::apply_context_menu_action(
        &ctx,
        &mut view_state,
        &registry,
        &enabled_cfg,
        ReorderMenuAction::NewGroup,
    );
    assert!(matches!(outcome, SidebarReorderOutcome::Consumed { .. }));
    assert!(view_state.sidebar_reorder.renaming_group.is_some());
    assert!(!view_state.sidebar_reorder.context_menu.is_open());

    // 校验 user_sep / group key 确定性不冲突。
    assert_ne!(
        settings_sidebar_group_key("user_grp:1"),
        settings_sidebar_user_sep_key("user_sep:1")
    );
    let _ = (
        LinearOrderOverlay::default(),
        Rect::ZERO,
        SettingsSidebarZone::Experience,
    );
}

#[test]
fn sync_text_inputs_propagates_non_default_config_to_inline_rename() {
    let ctx = AppContext::new(Vec2::new(1280.0, 900.0));
    let registry = SettingsRegistry::with_default_modules();
    let mut view_state = SettingsViewState::default();
    let enabled_cfg = SettingsViewConfig::default().with_allow_sidebar_reorder(true);
    let grp_id = SettingsSidebarReorderOps::create_group(
        &ctx,
        &registry,
        &enabled_cfg,
        Some("appearance"),
        Some("Group A"),
    )
    .expect("create group");

    SettingsSidebarReorderOps::begin_inline_rename(
        &ctx,
        &mut view_state,
        &grp_id,
        "Group A",
        false,
    );
    ctx.set_text_input_value(
        SETTINGS_SIDEBAR_RENAME_INPUT_KEY,
        "Blocked Rename".to_owned(),
    );
    // 清除首次聚焦标志并模拟失焦：当传入 allow_sidebar_reorder = false 的非默认配置时，
    // 失焦自动提交必须遵从宿主 config 而不是静默回退 SettingsViewConfig::default()（true）。
    if let Some(rename) = view_state.sidebar_reorder.renaming_group.as_mut() {
        rename.needs_focus_and_select_all = false;
    }

    let disabled_cfg = SettingsViewConfig::default().with_allow_sidebar_reorder(false);
    SettingsActionDecoder::sync_text_inputs(&ctx, &mut view_state, &registry, &disabled_cfg);

    let proj = {
        let store = ctx.state_store();
        project_settings_sidebar_for_store(&store, &registry, &enabled_cfg)
    };
    assert!(proj.entries.iter().any(|e| matches!(
        e,
        SidebarEntry::CollapsibleGroup { id, title, .. }
            if id == &grp_id && title == "Group A"
    )));
    assert!(
        !proj.entries.iter().any(|e| matches!(
            e,
            SidebarEntry::CollapsibleGroup { id, title, .. }
                if id == &grp_id && title == "Blocked Rename"
        )),
        "disabled config must prevent inline rename commit"
    );
}
