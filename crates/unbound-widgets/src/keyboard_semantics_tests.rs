//! P1 控件键盘语义、受控意图流与浮层状态机的无渲染单元测试。

use unbound_input::commands::{CommandId, builtin_commands};
use unbound_input::{
    ActivationPolicy, KeyChord, KeyName, RovingActivation, TextInputMode, TriggerPhase,
};
use unbound_math::{Rect, Vec2};
use unbound_world::virtualize::TreeRow;

use crate::combobox::{ComboItem, ComboboxDesc, ComboboxState};
use crate::context_menu::{ContextKey, ContextMenuKeyAction, ContextMenuState};
use crate::ergonomics::{UiWidget, WidgetInputEvent, WidgetIntent, WidgetReduceCtx};
use crate::list_box::{ListBoxDesc, emit_list_box, list_box_item_node, reduce_list_box_key};
use crate::menu::{MenuDesc, MenuItem};
use crate::number_input::{NumberInputDesc, NumberInputState, emit_number_input};
use crate::radio_buttons::{RadioButtonsDesc, emit_radio_buttons, reduce_radio_buttons_key};
use crate::segmented::{SegmentedDesc, SegmentedState, segmented_item_node, segmented_slot_node};
use crate::select::{SelectDesc, SelectState};
use crate::settings_expander::{SettingsExpanderDesc, SettingsExpanderState};
use crate::tabs::{TabsDesc, TabsState, tab_item_node, tabs_focus_scope};
use crate::tree_view::{TreeViewEvent, TreeViewState};
use crate::{ControlState, FocusEmit};

fn named_chord(name: &'static str) -> KeyChord {
    KeyChord::new(KeyName::Named(name))
}

fn ctrl_named_chord(name: &'static str) -> KeyChord {
    let mut chord = KeyChord::new(KeyName::Named(name));
    chord.ctrl = true;
    chord
}

fn cmd_event(id: &'static str) -> WidgetInputEvent {
    WidgetInputEvent::Command {
        id: CommandId::new(id),
        phase: TriggerPhase::Press,
    }
}

#[test]
fn context_menu_keyboard_session_submenu_navigation_typeahead_and_compat() {
    let menu = MenuDesc::new(
        Rect::new(10.0, 10.0, 220.0, 160.0),
        vec![
            MenuItem::action("Copy"),
            MenuItem::action("More")
                .with_submenu(vec![MenuItem::action("Alpha"), MenuItem::action("Beta")]),
            MenuItem::action("Paste"),
        ],
    );
    let mut state = ContextMenuState::default();
    state.open_at(Vec2::new(10.0, 10.0), 1, None);

    // Home / End / 首字母 Typeahead 跳转
    assert_eq!(
        state.handle_keyboard_session(&menu, ContextKey::End),
        ContextMenuKeyAction::Moved(Some(2))
    );
    assert_eq!(state.menu.highlighted, Some(2));
    assert_eq!(
        state.handle_keyboard_session(&menu, ContextKey::Home),
        ContextMenuKeyAction::Moved(Some(0))
    );
    assert_eq!(state.menu.highlighted, Some(0));
    assert_eq!(
        state.handle_keyboard_session(&menu, ContextKey::Char('m')),
        ContextMenuKeyAction::Moved(Some(1))
    );
    assert_eq!(state.menu.highlighted, Some(1));

    // Right 展开子菜单并高亮首子项
    assert_eq!(
        state.handle_keyboard_session(&menu, ContextKey::Right),
        ContextMenuKeyAction::SubmenuOpened {
            open_path: vec![1],
            highlighted: Some(0),
        }
    );
    assert_eq!(state.menu.open_path.as_slice(), &[1]);
    assert_eq!(state.menu.highlighted, Some(0));

    // Down 移动到子菜单第二项，Enter 激活返回完整路径与子项索引
    assert_eq!(
        state.handle_keyboard_session(&menu, ContextKey::Down),
        ContextMenuKeyAction::Moved(Some(1))
    );
    assert_eq!(
        state.key_with_path(&menu, ContextKey::Enter),
        Some((vec![1], 1))
    );
    assert!(!state.is_open());

    // 重新打开并验证 Left 收起子菜单后保留父项高亮，以及旧 key() 向后兼容
    state.open_at(Vec2::new(10.0, 10.0), 1, None);
    let _ = state.handle_keyboard_session(&menu, ContextKey::Down);
    let _ = state.handle_keyboard_session(&menu, ContextKey::Down);
    assert_eq!(state.menu.highlighted, Some(1));
    assert_eq!(
        state.handle_keyboard_session(&menu, ContextKey::Right),
        ContextMenuKeyAction::SubmenuOpened {
            open_path: vec![1],
            highlighted: Some(0),
        }
    );
    assert_eq!(
        state.handle_keyboard_session(&menu, ContextKey::Left),
        ContextMenuKeyAction::SubmenuClosed {
            open_path: vec![],
            highlighted: Some(1),
        }
    );
    assert_eq!(state.menu.open_path.as_slice(), &[] as &[usize]);
    assert_eq!(state.menu.highlighted, Some(1));

    // 向下到根级叶子项，验证原 key() 仍返回 Option<usize>
    let _ = state.handle_keyboard_session(&menu, ContextKey::Down);
    assert_eq!(state.key(&menu, ContextKey::Space), Some(2));
}

#[test]
fn segmented_unifies_slot_and_item_keys_and_emits_select_intent() {
    let host_key = 0x1234_5678u64;
    for index in 0..4 {
        assert_eq!(
            segmented_item_node(host_key, index),
            segmented_slot_node(host_key, index)
        );
    }

    let rect = Rect::new(0.0, 0.0, 240.0, 32.0);
    let desc = SegmentedDesc::new(rect, &["Day", "Week", "Month"]);
    let mut state = SegmentedState::new(0);
    let ctx = WidgetReduceCtx {
        host_key,
        active_sub_key: Some(segmented_slot_node(host_key, 2)),
        is_key_repeat: false,
        now_ms: 0,
        ..WidgetReduceCtx::default()
    };

    // 方向键命令产出受控 SelectIndex 意图
    let right = desc.reduce(
        &mut state,
        rect,
        &cmd_event(builtin_commands::NAV_RIGHT),
        &ctx,
    );
    assert_eq!(right.intent, Some(WidgetIntent::SelectIndex(1)));
    assert_eq!(state.selected, 1);

    // 带 Ctrl 修饰键的原始按键忽略，不劫持全局快捷键
    let ignored = desc.reduce(
        &mut state,
        rect,
        &WidgetInputEvent::KeyDown(ctrl_named_chord("ArrowRight")),
        &ctx,
    );
    assert!(!ignored.is_consumed());

    // Enter 结合 active_sub_key 激活目标槽位
    let enter = desc.reduce(
        &mut state,
        rect,
        &cmd_event(builtin_commands::NAV_CONFIRM),
        &ctx,
    );
    assert_eq!(enter.intent, Some(WidgetIntent::SelectIndex(2)));
    assert_eq!(state.selected, 2);
}

#[test]
fn radio_buttons_follow_focus_and_key_navigation_emits_select_index() {
    let rect = Rect::new(0.0, 0.0, 200.0, 120.0);
    let desc = RadioButtonsDesc::new(
        rect,
        "Theme",
        vec!["Light".into(), "Dark".into(), "System".into()],
    );
    let out = emit_radio_buttons(42, &desc, ControlState::default());

    let has_follow_focus_scope = out.focus_emits.iter().any(|emit| {
        matches!(
            emit,
            FocusEmit::BeginScope(scope)
                if scope.roving.is_some_and(|r| r.activation() == RovingActivation::FollowFocus)
        )
    });
    assert!(has_follow_focus_scope);

    let mut selected = 0usize;
    let outcome = reduce_radio_buttons_key(&desc, &mut selected, &named_chord("ArrowDown"));
    assert_eq!(outcome.intent, Some(WidgetIntent::SelectIndex(1)));
    assert_eq!(selected, 1);

    let end = reduce_radio_buttons_key(&desc, &mut selected, &named_chord("End"));
    assert_eq!(end.intent, Some(WidgetIntent::SelectIndex(2)));
    assert_eq!(selected, 2);
}

#[test]
fn tabs_manual_activate_and_sub_key_enter_emits_select_index() {
    let host_key = 9001u64;
    let rect = Rect::new(0.0, 0.0, 360.0, 36.0);
    let desc = TabsDesc::new(rect, &["General", "Network", "About"]);
    let scope = tabs_focus_scope(host_key);
    assert_eq!(
        scope.roving.map(|r| r.activation()),
        Some(RovingActivation::ManualActivate)
    );

    let mut state = TabsState::default();
    let ctx = WidgetReduceCtx {
        host_key,
        active_sub_key: Some(tab_item_node(host_key, 2)),
        is_key_repeat: false,
        now_ms: 0,
        ..WidgetReduceCtx::default()
    };
    let enter = desc.reduce(
        &mut state,
        rect,
        &cmd_event(builtin_commands::NAV_CONFIRM),
        &ctx,
    );
    assert_eq!(enter.intent, Some(WidgetIntent::SelectIndex(2)));
    assert_eq!(state.active, 2);

    let home = desc.reduce(
        &mut state,
        rect,
        &cmd_event(builtin_commands::NAV_HOME),
        &ctx,
    );
    assert_eq!(home.intent, Some(WidgetIntent::SelectIndex(0)));
    assert_eq!(state.active, 0);
}

#[test]
fn tree_view_keyboard_navigation_expand_collapse_and_activate() {
    let roots = vec![
        TreeRow {
            id: 1,
            logical_id: 1,
            depth: 0,
            has_children: true,
            expanded: false,
            is_loaded: true,
            is_loading: false,
        },
        TreeRow {
            id: 2,
            logical_id: 2,
            depth: 0,
            has_children: false,
            expanded: false,
            is_loaded: true,
            is_loading: false,
        },
    ];
    let children_of = |id: u64| {
        if id == 1 {
            vec![TreeRow {
                id: 11,
                logical_id: 11,
                depth: 1,
                has_children: false,
                expanded: false,
                is_loaded: true,
                is_loading: false,
            }]
        } else {
            Vec::new()
        }
    };

    let mut state = TreeViewState::new(32.0);
    state.rebuild(&roots, children_of);
    state.select(1, false);

    // ArrowRight 展开父节点，再次 ArrowRight 进入首个子节点
    assert!(state.handle_key(&named_chord("ArrowRight"), &roots, children_of));
    assert!(state.tree.is_expanded(1));
    assert!(state.handle_key(&named_chord("ArrowRight"), &roots, children_of));
    assert_eq!(state.focused, Some(11));

    // ArrowLeft 从子节点退回父节点，再次 ArrowLeft 折叠父节点
    assert!(state.handle_key(&named_chord("ArrowLeft"), &roots, children_of));
    assert_eq!(state.focused, Some(1));
    assert!(state.handle_key(&named_chord("ArrowLeft"), &roots, children_of));
    assert!(!state.tree.is_expanded(1));

    // End / Home / Enter 激活
    assert!(state.handle_key(&named_chord("End"), &roots, children_of));
    assert_eq!(state.focused, Some(2));
    assert!(state.handle_key(&named_chord("Home"), &roots, children_of));
    assert_eq!(state.focused, Some(1));
    assert!(state.handle_key(&named_chord("Enter"), &roots, children_of));
    assert!(state.drain_events().iter().any(|ev| {
        matches!(
            ev,
            TreeViewEvent::Activated {
                occurrence_key: 1,
                logical_id: 1
            }
        )
    }));
}

#[test]
fn list_box_keyboard_navigation_and_active_descendant() {
    let rect = Rect::new(0.0, 0.0, 200.0, 64.0);
    let desc = ListBoxDesc::new(rect, ["A", "B", "C", "D", "E"]).selected(1);
    let out = emit_list_box(77, &desc, ControlState::default(), &mut []);
    let a11y = out.a11y.as_ref().expect("list box a11y");
    assert_eq!(a11y.active_descendant, Some(list_box_item_node(77, 1)));

    let mut selected = Some(1);
    let pgdn = reduce_list_box_key(&desc, &mut selected, &named_chord("PageDown"));
    assert_eq!(pgdn.intent, Some(WidgetIntent::SelectIndex(3)));
    let end = reduce_list_box_key(&desc, &mut selected, &named_chord("End"));
    assert_eq!(end.intent, Some(WidgetIntent::SelectIndex(4)));
    let home = reduce_list_box_key(&desc, &mut selected, &named_chord("Home"));
    assert_eq!(home.intent, Some(WidgetIntent::SelectIndex(0)));
    let enter = reduce_list_box_key(&desc, &mut selected, &named_chord("Enter"));
    assert_eq!(
        enter.intent,
        Some(WidgetIntent::Activate { sub_key: Some(0) })
    );
}

#[test]
fn select_and_combobox_open_navigation_emit_select_index_on_commit() {
    let rect = Rect::new(0.0, 0.0, 200.0, 32.0);
    let ctx = WidgetReduceCtx::default();

    // Select 展开态导航与提交
    let select_desc = SelectDesc::new(rect, vec!["One".into(), "Two".into(), "Three".into()]);
    let mut select_state = SelectState {
        open: true,
        selected: Some(0),
        highlighted: Some(0),
    };
    let end = select_desc.reduce(
        &mut select_state,
        rect,
        &cmd_event(builtin_commands::NAV_END),
        &ctx,
    );
    assert!(end.is_consumed());
    assert_eq!(select_state.highlighted, Some(2));
    let commit = select_desc.reduce(
        &mut select_state,
        rect,
        &cmd_event(builtin_commands::NAV_CONFIRM),
        &ctx,
    );
    assert_eq!(commit.intent, Some(WidgetIntent::SelectIndex(2)));
    assert!(!select_state.open);

    // Combobox 展开态 Home/End 与 Enter 提交
    let combo_desc = ComboboxDesc::new(
        rect,
        vec![
            ComboItem::new("a", "Alpha"),
            ComboItem::new("b", "Beta"),
            ComboItem::new("c", "Gamma"),
        ],
    );
    let mut combo_state = ComboboxState::new(&combo_desc);
    combo_state.open(&combo_desc);
    let combo_end = combo_desc.reduce(
        &mut combo_state,
        rect,
        &cmd_event(builtin_commands::NAV_END),
        &ctx,
    );
    assert!(combo_end.is_consumed());
    assert_eq!(combo_state.highlighted(), Some(2));
    let combo_commit = combo_desc.reduce(
        &mut combo_state,
        rect,
        &cmd_event(builtin_commands::NAV_CONFIRM),
        &ctx,
    );
    assert_eq!(combo_commit.intent, Some(WidgetIntent::SelectIndex(2)));
}

#[test]
fn select_keyboard_confirm_and_space_reject_disabled_highlight() {
    let rect = Rect::new(0.0, 0.0, 200.0, 32.0);
    let ctx = WidgetReduceCtx::default();
    let select_desc = SelectDesc::new(rect, vec!["One".into(), "Two".into(), "Three".into()])
        .with_disabled_option_reason(1, "Unavailable");
    let mut select_state = SelectState {
        open: true,
        selected: Some(0),
        highlighted: Some(1),
    };

    // Enter 确认禁用高亮项时必须拦截，保持弹窗打开且不改选中态。
    let enter_res = select_desc.reduce(
        &mut select_state,
        rect,
        &cmd_event(builtin_commands::NAV_CONFIRM),
        &ctx,
    );
    assert!(enter_res.is_consumed());
    assert_eq!(enter_res.intent, None);
    assert!(select_state.open);
    assert_eq!(select_state.selected, Some(0));

    // Space 激活禁用高亮项同样被拦截。
    let space_res = select_desc.reduce(
        &mut select_state,
        rect,
        &WidgetInputEvent::KeyDown(named_chord("Space")),
        &ctx,
    );
    assert!(space_res.is_consumed());
    assert_eq!(space_res.intent, None);
    assert!(select_state.open);
    assert_eq!(select_state.selected, Some(0));
}

#[test]
fn settings_expander_filters_modifiers_and_repeat_and_emits_expanded_intent() {
    let rect = Rect::new(0.0, 0.0, 400.0, 64.0);
    let desc = SettingsExpanderDesc::new(rect, "Advanced");
    let mut state = SettingsExpanderState::new(false);
    let ctx = WidgetReduceCtx::default();

    // 带 Ctrl 修饰键被忽略
    let ignored_mod = desc.reduce(
        &mut state,
        rect,
        &WidgetInputEvent::KeyDown(ctrl_named_chord("Enter")),
        &ctx,
    );
    assert!(!ignored_mod.is_consumed());
    assert!(!state.expanded);

    // 键盘连发被忽略
    let repeat_ctx = WidgetReduceCtx {
        is_key_repeat: true,
        ..WidgetReduceCtx::default()
    };
    let ignored_repeat = desc.reduce(
        &mut state,
        rect,
        &WidgetInputEvent::KeyDown(named_chord("Space")),
        &repeat_ctx,
    );
    assert!(!ignored_repeat.is_consumed());

    // 正常 Enter 命令切换并产出 Expanded(true)
    let toggle = desc.reduce(
        &mut state,
        rect,
        &cmd_event(builtin_commands::NAV_CONFIRM),
        &ctx,
    );
    assert_eq!(toggle.intent, Some(WidgetIntent::Expanded(true)));
    assert!(state.expanded);
}

#[test]
fn number_input_isolates_text_input_mode_and_steps_with_value_changed() {
    let rect = Rect::new(0.0, 0.0, 180.0, 32.0);
    let mut desc = NumberInputDesc::new(rect, 0.0, 100.0);
    desc.step = 5.0;
    let mut state = NumberInputState::new(10.0);
    let ctx = WidgetReduceCtx::default();

    // 滑动步进态下 TextInputMode 必须为 None，且声明 ActivationPolicy::Custom
    let scrub_out = emit_number_input(55, &desc, &state, ControlState::default(), &mut []);
    assert_eq!(scrub_out.text_input_mode, TextInputMode::None);
    assert!(scrub_out.focus_emits.iter().any(|emit| {
        matches!(emit, FocusEmit::Node(node) if node.activation == ActivationPolicy::Custom)
    }));

    // ArrowUp 命令步进并产出 ValueChanged(15.0)
    let up = desc.reduce(&mut state, rect, &cmd_event(builtin_commands::NAV_UP), &ctx);
    assert_eq!(up.intent, Some(WidgetIntent::ValueChanged(15.0)));

    // Enter 命令进入编辑态后 TextInputMode 切换为 Active
    let enter_edit = desc.reduce(
        &mut state,
        rect,
        &cmd_event(builtin_commands::NAV_CONFIRM),
        &ctx,
    );
    assert!(enter_edit.is_consumed());
    assert!(state.is_editing());
    let edit_out = emit_number_input(55, &desc, &state, ControlState::default(), &mut []);
    assert!(matches!(
        edit_out.text_input_mode,
        TextInputMode::Active {
            ime_allowed: true,
            cursor_area: Some(_)
        }
    ));
}
