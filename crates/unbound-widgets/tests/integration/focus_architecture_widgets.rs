//! 工单 #1132 声明式焦点树、TextInputMode、Roving 与 OverlayStack 契约测试。

use unbound_input::{
    FocusCause, FocusId, FocusKey, FocusManager, FocusNode, FocusScope, RovingKey,
    RovingOrientation, RovingPolicy, ScopeId, TabNavigationMode, TextInputMode,
};
use unbound_math::Rect;
use unbound_widgets::address_bar::{
    AddressBarDesc, AddressBarHitKind, AddressBarState, address_bar_sub_node, emit_address_bar,
};
use unbound_widgets::combobox::{
    ComboItem, ComboboxDesc, ComboboxState, combobox_input_node, emit_combobox_trigger,
};
use unbound_widgets::data_grid::{DataGridDesc, emit_data_grid};
use unbound_widgets::hotkey_input::{HotkeyInputDesc, emit_hotkey_input};
use unbound_widgets::inline_editable_text::{InlineEditableTextDesc, emit_inline_editable_text};
use unbound_widgets::number_input::{NumberInputDesc, NumberInputState, emit_number_input};
use unbound_widgets::overlay::{OverlayEntry, OverlayStack};
use unbound_widgets::password_box::{PasswordBoxDesc, PasswordBoxState, emit_password_box};
use unbound_widgets::radio::RadioGroupDesc;
use unbound_widgets::radio_buttons::{
    RadioButtonsDesc, emit_radio_buttons, radio_button_item_node,
};
use unbound_widgets::search_box::{
    SearchBoxDesc, SearchBoxState, SearchBoxVisual, emit_search_box, search_box_input_node,
};
use unbound_widgets::segmented::{SegmentedDesc, emit_segmented, segmented_item_node};
use unbound_widgets::tabs::{TabsDesc, TabsState, tabs_focus_scope};
use unbound_widgets::text_area::{TextAreaDesc, TextAreaState, TextAreaVisual, emit_text_area};
use unbound_widgets::text_input::{TextEditState, TextInputDesc, TextInputVisual, emit_text_input};
use unbound_widgets::toolbar::toolbar_focus_scope;
use unbound_widgets::tree_view::{
    TreeViewDesc, TreeViewRow, TreeViewState, TreeViewTokens, emit_tree_background_with_state,
    emit_tree_row,
};
use unbound_widgets::{ControlState, SceneCollector};
use unbound_world::virtualize::TreeRow;

#[test]
fn scene_collector_builds_focus_tree_and_reuses_capacity_on_reset() {
    let mut collector = SceneCollector::new(1);
    let scope_id = ScopeId::from_raw(100);
    collector.begin_focus_scope(
        FocusScope::new(scope_id)
            .with_navigation(TabNavigationMode::Once)
            .with_roving(RovingPolicy::linear(RovingOrientation::Horizontal, true)),
    );
    collector.push_focus_node(FocusNode::new(FocusId::new(101)));
    collector.push_focus_node(FocusNode::new(FocusId::new(102)));
    collector.end_focus_scope();

    let tree = collector.focus_tree();
    assert!(tree.scope(scope_id).is_some());
    assert!(tree.is_focusable(FocusId::new(101)));
    assert!(tree.is_focusable(FocusId::new(102)));

    let cap_before = tree.node_capacity();
    collector.reset(1);
    assert_eq!(collector.focus_tree().node_count(), 0);
    assert!(collector.focus_tree().node_capacity() >= cap_before);
}

#[test]
fn pure_text_inputs_declare_text_input_mode_and_respect_readonly_disabled_and_password() {
    let rect = Rect::new(10.0, 10.0, 220.0, 32.0);
    let edit = TextEditState::new();
    let visual = TextInputVisual {
        caret: Rect::new(20.0, 14.0, 1.0, 18.0),
        ..TextInputVisual::default()
    };

    // 1. TextInput：常规可编辑、只读、禁用、密码模式。
    let mut collector = SceneCollector::new(1);
    let normal_desc = TextInputDesc::new(rect);
    let mut ro_desc = TextInputDesc::new(rect);
    ro_desc.read_only = true;
    let mut pwd_desc = TextInputDesc::new(rect);
    pwd_desc.password = true;

    collector.push(
        10,
        emit_text_input(
            10,
            &normal_desc,
            ControlState::default(),
            &edit,
            &visual,
            &mut [],
        ),
    );
    collector.push(
        11,
        emit_text_input(
            11,
            &ro_desc,
            ControlState::default(),
            &edit,
            &visual,
            &mut [],
        ),
    );
    collector.push(
        12,
        emit_text_input(
            12,
            &normal_desc,
            ControlState {
                disabled: true,
                ..ControlState::default()
            },
            &edit,
            &visual,
            &mut [],
        ),
    );
    collector.push(
        13,
        emit_text_input(
            13,
            &pwd_desc,
            ControlState::default(),
            &edit,
            &visual,
            &mut [],
        ),
    );

    let tree = collector.focus_tree();
    assert!(tree.text_input_mode(FocusId::new(10)).is_active());
    assert!(tree.text_input_mode(FocusId::new(10)).is_ime_allowed());
    assert_eq!(
        tree.text_input_mode(FocusId::new(10)).cursor_area(),
        Some([20.0, 14.0, 1.0, 18.0])
    );
    assert_eq!(tree.text_input_mode(FocusId::new(11)), TextInputMode::None);
    assert_eq!(tree.text_input_mode(FocusId::new(12)), TextInputMode::None);
    assert!(tree.text_input_mode(FocusId::new(13)).is_active());
    assert!(!tree.text_input_mode(FocusId::new(13)).is_ime_allowed());

    // 2. TextArea：常规与只读。
    let mut area_collector = SceneCollector::new(1);
    let ta_state = TextAreaState::new();
    let ta_visual = TextAreaVisual {
        caret: Rect::new(16.0, 18.0, 1.0, 16.0),
        ..TextAreaVisual::default()
    };
    let ta_normal = TextAreaDesc::new(Rect::new(0.0, 0.0, 300.0, 120.0));
    let mut ta_ro = ta_normal.clone();
    ta_ro.read_only = true;
    area_collector.push(
        20,
        emit_text_area(
            20,
            &ta_normal,
            &ta_state,
            ControlState::default(),
            &ta_visual,
            &mut [],
        ),
    );
    area_collector.push(
        21,
        emit_text_area(
            21,
            &ta_ro,
            &ta_state,
            ControlState::default(),
            &ta_visual,
            &mut [],
        ),
    );
    assert!(
        area_collector
            .focus_tree()
            .text_input_mode(FocusId::new(20))
            .is_ime_allowed()
    );
    assert_eq!(
        area_collector
            .focus_tree()
            .text_input_mode(FocusId::new(21)),
        TextInputMode::None
    );

    // 3. PasswordBox：强制 ime_allowed == false，仅开启文本编辑保护。
    let mut pb_collector = SceneCollector::new(1);
    let pb_desc = PasswordBoxDesc::new(rect);
    let pb_state = PasswordBoxState::new();
    pb_collector.push(
        30,
        emit_password_box(30, &pb_desc, &pb_state, ControlState::default(), &mut []),
    );
    let pb_mode = pb_collector.focus_tree().text_input_mode(FocusId::new(30));
    assert!(pb_mode.is_active());
    assert!(!pb_mode.is_ime_allowed());

    // 4. NumberInput（滑动步进态 None / 显式编辑态 Active）/ HotkeyInput / InlineEditableText。
    let mut misc = SceneCollector::new(1);
    let num_desc = NumberInputDesc::new(rect, 0.0, 100.0);
    let num_state = NumberInputState::new(10.0);
    let mut num_edit_state = NumberInputState::new(10.0);
    num_edit_state.begin_edit(&num_desc);
    misc.push(
        40,
        emit_number_input(40, &num_desc, &num_state, ControlState::default(), &mut []),
    );
    misc.push(
        45,
        emit_number_input(
            45,
            &num_desc,
            &num_edit_state,
            ControlState::default(),
            &mut [],
        ),
    );
    let mut hk_desc = HotkeyInputDesc::new(rect, "Ctrl+K");
    hk_desc.recording = true;
    misc.push(
        41,
        emit_hotkey_input(41, &hk_desc, ControlState::default(), &[]),
    );
    let hk_idle = HotkeyInputDesc::new(rect, "Ctrl+K");
    misc.push(
        42,
        emit_hotkey_input(42, &hk_idle, ControlState::default(), &[]),
    );
    let ie_view = InlineEditableTextDesc::new(rect, "Title");
    let mut ie_edit = InlineEditableTextDesc::new(rect, "Title");
    ie_edit.editing = true;
    misc.push(
        43,
        emit_inline_editable_text(43, &ie_view, ControlState::default(), &[]),
    );
    misc.push(
        44,
        emit_inline_editable_text(44, &ie_edit, ControlState::default(), &[]),
    );

    let mt = misc.focus_tree();
    assert_eq!(mt.text_input_mode(FocusId::new(40)), TextInputMode::None);
    assert!(mt.text_input_mode(FocusId::new(45)).is_ime_allowed());
    assert!(mt.text_input_mode(FocusId::new(41)).is_active());
    assert!(!mt.text_input_mode(FocusId::new(41)).is_ime_allowed());
    assert_eq!(mt.text_input_mode(FocusId::new(42)), TextInputMode::None);
    assert_eq!(mt.text_input_mode(FocusId::new(43)), TextInputMode::None);
    assert!(mt.text_input_mode(FocusId::new(44)).is_ime_allowed());
}

#[test]
fn segmented_and_radio_buttons_emit_once_roving_scopes_and_support_arrow_navigation() {
    let mut collector = SceneCollector::new(1);

    let seg_desc = SegmentedDesc::new(Rect::new(0.0, 0.0, 240.0, 32.0), &["A", "B", "C"])
        .with_disabled(1, true);
    collector.push(50, emit_segmented(50, &seg_desc, ControlState::default()));

    let rb_desc = RadioButtonsDesc::default_parity(Rect::new(0.0, 40.0, 220.0, 120.0));
    collector.push(
        60,
        emit_radio_buttons(60, &rb_desc, ControlState::default()),
    );

    let tree = collector.focus_tree();
    let seg_scope = tree.scope(ScopeId::from_raw(50)).expect("segmented scope");
    assert_eq!(seg_scope.navigation, TabNavigationMode::Once);
    assert_eq!(
        seg_scope.roving,
        Some(RovingPolicy::linear(RovingOrientation::Horizontal, true))
    );

    let rb_scope = tree
        .scope(ScopeId::from_raw(60))
        .expect("radio buttons scope");
    assert_eq!(rb_scope.navigation, TabNavigationMode::Once);
    assert_eq!(
        rb_scope.roving,
        Some(
            RovingPolicy::linear(RovingOrientation::Both, true)
                .with_activation(unbound_input::RovingActivation::FollowFocus)
        )
    );

    // Tab 整域折叠为单个停点，方向键漫游自动跳过禁用项 1。
    let mut focus = FocusManager::default();
    focus.reconcile(tree);
    let first = focus
        .handle_key(tree, FocusKey::Tab)
        .expect("tab into segmented");
    assert_eq!(first.to, Some(FocusId::new(segmented_item_node(50, 0))));

    let roved = focus
        .handle_roving(tree, RovingKey::Right)
        .expect("roving right skips disabled index 1");
    assert_eq!(roved.to, Some(FocusId::new(segmented_item_node(50, 2))));

    // 再次 Tab 直接离开 Segmented 进入 RadioButtons。
    let next = focus
        .handle_key(tree, FocusKey::Tab)
        .expect("tab to radio buttons");
    assert_eq!(next.to, Some(FocusId::new(radio_button_item_node(60, 0))));

    let rb_roved = focus
        .handle_roving(tree, RovingKey::Down)
        .expect("radio buttons roving down");
    assert_eq!(
        rb_roved.to,
        Some(FocusId::new(radio_button_item_node(60, 1)))
    );

    // 辅助作用域构造函数契约。
    assert_eq!(tabs_focus_scope(70).navigation, TabNavigationMode::Once);
    assert_eq!(toolbar_focus_scope(71).navigation, TabNavigationMode::Once);
    assert_eq!(
        RadioGroupDesc::focus_scope(72, true).navigation,
        TabNavigationMode::Once
    );
    let _tabs_smoke = TabsDesc::new(Rect::new(0.0, 0.0, 300.0, 36.0), &["One", "Two"]);
    let _tabs_state = TabsState::new(1);
}

#[test]
fn hybrid_composite_controls_emit_self_focusable_scope_and_conditional_text_input() {
    let rect = Rect::new(0.0, 0.0, 480.0, 36.0);
    let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);

    // 1. AddressBar：面包屑态 EditTrigger 为 TextInputMode::None，编辑态切为 Active。
    let ab_desc = AddressBarDesc::new(rect, vec![]);
    let mut ab_state = AddressBarState::new();
    let mut c1 = SceneCollector::new(1);
    c1.push(
        80,
        emit_address_bar(80, &ab_desc, &ab_state, ControlState::default(), &[]),
    );
    let edit_sub = FocusId::new(address_bar_sub_node(80, AddressBarHitKind::EditTrigger));
    assert!(
        c1.focus_tree()
            .scope(ScopeId::from_raw(80))
            .is_some_and(|s| s.self_focusable)
    );
    assert_eq!(
        c1.focus_tree().text_input_mode(edit_sub),
        TextInputMode::None
    );

    ab_state.editing = true;
    let mut c2 = SceneCollector::new(1);
    c2.push(
        80,
        emit_address_bar(80, &ab_desc, &ab_state, ControlState::default(), &[]),
    );
    assert!(c2.focus_tree().text_input_mode(edit_sub).is_ime_allowed());

    // 2. SearchBox：窄宽折叠图标态为 None，展开态挂载内部文本编辑节点为 Active。
    let mut sb_state = SearchBoxState::new();
    let sb_visual = SearchBoxVisual::default();
    let sb_collapsed_desc = SearchBoxDesc::new(Rect::new(0.0, 0.0, 32.0, 32.0));
    let mut c3 = SceneCollector::new(1);
    c3.push(
        90,
        emit_search_box(
            90,
            &sb_collapsed_desc,
            &mut sb_state,
            ControlState::default(),
            viewport,
            &sb_visual,
        ),
    );
    assert!(
        c3.focus_tree()
            .scope(ScopeId::from_raw(90))
            .is_some_and(|s| s.self_focusable)
    );
    assert_eq!(
        c3.focus_tree()
            .text_input_mode(FocusId::new(search_box_input_node(90))),
        TextInputMode::None
    );

    let sb_expanded_desc = SearchBoxDesc::new(Rect::new(0.0, 0.0, 220.0, 32.0));
    let mut c4 = SceneCollector::new(1);
    c4.push(
        90,
        emit_search_box(
            90,
            &sb_expanded_desc,
            &mut sb_state,
            ControlState::default(),
            viewport,
            &sb_visual,
        ),
    );
    assert!(
        c4.focus_tree()
            .text_input_mode(FocusId::new(search_box_input_node(90)))
            .is_ime_allowed()
    );

    // 3. Combobox：关闭态不激活文本编辑，展开态挂载内部过滤编辑节点为 Active。
    let cb_desc = ComboboxDesc::new(
        Rect::new(0.0, 0.0, 200.0, 32.0),
        vec![ComboItem::new("1", "Alpha"), ComboItem::new("2", "Beta")],
    );
    let mut cb_state = ComboboxState::new(&cb_desc);
    let mut c5 = SceneCollector::new(1);
    c5.push(
        95,
        emit_combobox_trigger(95, &cb_desc, &cb_state, ControlState::default(), &mut []),
    );
    assert!(
        c5.focus_tree()
            .scope(ScopeId::from_raw(95))
            .is_some_and(|s| s.self_focusable)
    );
    assert!(
        !c5.focus_tree()
            .contains(FocusId::new(combobox_input_node(95)))
    );

    cb_state.set_open(true);
    let mut c6 = SceneCollector::new(1);
    c6.push(
        95,
        emit_combobox_trigger(95, &cb_desc, &cb_state, ControlState::default(), &mut []),
    );
    assert!(
        c6.focus_tree()
            .text_input_mode(FocusId::new(combobox_input_node(95)))
            .is_ime_allowed()
    );
}

#[test]
fn virtualized_tree_view_and_data_grid_keep_single_container_focus_node() {
    let rect = Rect::new(0.0, 0.0, 320.0, 400.0);
    let desc = TreeViewDesc::new(rect);
    let mut state = TreeViewState::new(24.0);
    let roots: Vec<TreeRow> = (1..=20).map(|id| TreeRow::new(id, 0, false)).collect();
    state.rebuild(&roots, |_| Vec::new());

    let mut collector = SceneCollector::new(1);
    collector.push(
        200,
        emit_tree_background_with_state(200, &desc, &state, TreeViewTokens::standard(), false),
    );
    for idx in 0..20 {
        let id = (idx + 1) as u64;
        let row = TreeViewRow {
            row: TreeRow {
                id,
                logical_id: id,
                depth: 0,
                has_children: false,
                expanded: false,
                is_loaded: true,
                is_loading: false,
            },
            item: idx,
            rect: Rect::new(0.0, idx as f32 * 24.0, 320.0, 24.0),
        };
        collector.push(
            id,
            emit_tree_row(
                &desc,
                &row,
                false,
                ControlState::default(),
                &[],
                TreeViewTokens::standard(),
            ),
        );
    }
    // 20 个可见行仅在 FocusTree 中产生 1 个容器级 FocusNode。
    assert_eq!(collector.focus_tree().node_count(), 1);
    assert!(collector.focus_tree().is_focusable(FocusId::new(200)));
    assert_eq!(
        collector.focus_tree().text_input_mode(FocusId::new(200)),
        TextInputMode::None
    );

    // 进入行内重命名态后，容器级 FocusNode 切换为 TextInputMode::Active。
    assert!(state.begin_rename(1, "Node 0"));
    let mut renaming = SceneCollector::new(1);
    renaming.push(
        200,
        emit_tree_background_with_state(200, &desc, &state, TreeViewTokens::standard(), false),
    );
    assert!(
        renaming
            .focus_tree()
            .text_input_mode(FocusId::new(200))
            .is_ime_allowed()
    );

    // DataGrid：单容器 FocusNode，仅 editing == true 时声明 TextInputMode::Active。
    let mut dg_collector = SceneCollector::new(1);
    let dg_idle = DataGridDesc::new(rect, (0, 0), false);
    let dg_edit = DataGridDesc::new(rect, (0, 0), true);
    dg_collector.push(
        210,
        emit_data_grid(210, &dg_idle, ControlState::default(), &[]),
    );
    dg_collector.push(
        211,
        emit_data_grid(211, &dg_edit, ControlState::default(), &[]),
    );
    assert_eq!(dg_collector.focus_tree().node_count(), 2);
    assert_eq!(
        dg_collector.focus_tree().text_input_mode(FocusId::new(210)),
        TextInputMode::None
    );
    assert!(
        dg_collector
            .focus_tree()
            .text_input_mode(FocusId::new(211))
            .is_ime_allowed()
    );
}

#[test]
fn overlay_stack_uses_scope_id_and_pass_through_outside_pointer_policy() {
    let mut stack = OverlayStack::new();
    let pop = OverlayEntry::popover(
        10,
        unbound_widgets::overlay::OverlayAnchor::Mounted(
            unbound_widgets::overlay::MountedKey::from_raw(1),
        ),
        Rect::new(0.0, 0.0, 120.0, 80.0),
    );
    assert_eq!(pop.focus_scope, Some(ScopeId::from_raw(10)));
    assert!(!pop.pass_through_outside_pointer);
    stack.push(pop);
    assert!(!stack.top_pass_through_outside_pointer());

    let pass_pop = OverlayEntry::popover(
        11,
        unbound_widgets::overlay::OverlayAnchor::Mounted(
            unbound_widgets::overlay::MountedKey::from_raw(1),
        ),
        Rect::new(0.0, 0.0, 120.0, 80.0),
    )
    .with_pass_through_outside_pointer(true);
    stack.push(pass_pop);
    assert!(stack.top_pass_through_outside_pointer());

    let modal_scope = ScopeId::from_raw(999);
    stack.push(OverlayEntry::modal(
        20,
        Rect::new(0.0, 0.0, 400.0, 300.0),
        modal_scope,
    ));
    assert_eq!(stack.focus_scope(), Some(modal_scope));
    assert!(!stack.top_pass_through_outside_pointer());

    let mut focus = FocusManager::default();
    let mut collector = SceneCollector::new(1);
    collector
        .begin_focus_scope(FocusScope::new(modal_scope).with_navigation(TabNavigationMode::Cycle));
    collector.push_focus_node(FocusNode::new(FocusId::new(21)));
    collector.end_focus_scope();
    focus.request_focus_in_tree(
        collector.focus_tree(),
        FocusId::new(21),
        FocusCause::Programmatic,
    );
    assert_eq!(focus.focused(), Some(FocusId::new(21)));
}

#[test]
fn declarative_focus_visual_tiers_and_text_input_suppression_contract() {
    use unbound_widgets::FocusVisualMargin;
    use unbound_widgets::checkbox::{CheckboxDesc, CheckboxTokens, emit_checkbox};
    use unbound_widgets::code_editor::{CodeEditorDesc, emit_code_editor};
    use unbound_widgets::radio::{RadioDesc, RadioTokens, emit_radio};
    use unbound_widgets::search_box::{
        SearchBoxDesc, SearchBoxState, SearchBoxVisual, emit_search_box,
    };
    use unbound_widgets::slider::{SliderDesc, SliderTokens, emit_slider};
    use unbound_widgets::switch::{SwitchDesc, SwitchTokens, emit_switch};

    let kb_focused = ControlState {
        focused: true,
        focus_visible: true,
        ..ControlState::default()
    };
    let ptr_focused = ControlState {
        focused: true,
        focus_visible: false,
        ..ControlState::default()
    };
    let rect = Rect::new(20.0, 20.0, 240.0, 32.0);
    let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);

    // 1. 文本输入家族（TextInput、展开态 SearchBox、TextArea、PasswordBox、CodeEditor、NumberInput）
    //    即使 focus_visible=true 也不发射外围双层焦点框。
    let ti = emit_text_input(
        101,
        &TextInputDesc::new(rect),
        kb_focused,
        &TextEditState::with_text("abc"),
        &TextInputVisual::default(),
        &mut [],
    );
    assert!(
        ti.focus_visual.is_none(),
        "TextInput must suppress outer focus visual"
    );

    let mut sb_state = SearchBoxState::default();
    let sb_expanded = emit_search_box(
        102,
        &SearchBoxDesc::new(rect),
        &mut sb_state,
        kb_focused,
        viewport,
        &SearchBoxVisual::default(),
    );
    assert!(
        sb_expanded.focus_visual.is_none(),
        "expanded SearchBox must suppress outer focus visual"
    );

    // 折叠态（窄宽度触发按钮形态）的 SearchBox 按钮保留 Standard 双层焦点框。
    let mut sb_collapsed_state = SearchBoxState::default();
    let collapsed_rect = Rect::new(20.0, 20.0, 36.0, 32.0);
    let sb_collapsed_desc = SearchBoxDesc::new(collapsed_rect);
    assert!(sb_collapsed_desc.is_collapsed_width());
    let sb_collapsed = emit_search_box(
        103,
        &sb_collapsed_desc,
        &mut sb_collapsed_state,
        kb_focused,
        viewport,
        &SearchBoxVisual::default(),
    );
    assert_eq!(
        sb_collapsed.focus_visual.map(|f| f.margin),
        Some(FocusVisualMargin::Standard),
        "collapsed SearchBox button must emit Standard focus visual"
    );

    let ta = emit_text_area(
        104,
        &TextAreaDesc::new(Rect::new(0.0, 0.0, 240.0, 80.0)),
        &TextAreaState::with_text("hi"),
        kb_focused,
        &TextAreaVisual::default(),
        &mut [],
    );
    assert!(
        ta.focus_visual.is_none(),
        "TextArea must suppress outer focus visual"
    );

    let pw = emit_password_box(
        105,
        &PasswordBoxDesc::new(rect),
        &PasswordBoxState::new(),
        kb_focused,
        &mut [],
    );
    assert!(
        pw.focus_visual.is_none(),
        "PasswordBox must suppress outer focus visual"
    );

    let ce = emit_code_editor(
        106,
        &CodeEditorDesc::new(Rect::new(0.0, 0.0, 320.0, 160.0), 2, 0),
        kb_focused,
        &[],
    );
    assert!(
        ce.focus_visual.is_none(),
        "CodeEditor must suppress outer focus visual"
    );

    let num = emit_number_input(
        107,
        &NumberInputDesc::new(rect, 0.0, 100.0),
        &NumberInputState::new(1.0),
        kb_focused,
        &mut [],
    );
    assert!(
        num.focus_visual.is_none(),
        "NumberInput must suppress outer focus visual"
    );

    // 2. 复合图文控件（Switch / Radio / Checkbox）：使用 Composite(-7,-3) 与 4px 基准圆角，且指针聚焦不显示。
    let sw_desc = SwitchDesc::new(rect, "Wi-Fi");
    let sw_kb = emit_switch(201, &sw_desc, kb_focused, &[], SwitchTokens::standard());
    let sw_fv = sw_kb
        .focus_visual
        .expect("keyboard-focused Switch must emit focus visual");
    assert_eq!(sw_fv.margin, FocusVisualMargin::Composite);
    assert_eq!(sw_fv.rect, sw_desc.rect);
    assert_eq!(sw_fv.base_radius, 4.0);
    assert!(
        emit_switch(201, &sw_desc, ptr_focused, &[], SwitchTokens::standard())
            .focus_visual
            .is_none()
    );

    let radio_desc = RadioDesc::new(rect, "Option A");
    let radio_fv = emit_radio(202, &radio_desc, kb_focused, &[], RadioTokens::standard())
        .focus_visual
        .expect("keyboard-focused Radio must emit focus visual");
    assert_eq!(radio_fv.margin, FocusVisualMargin::Composite);
    assert_eq!(radio_fv.rect, radio_desc.rect);
    assert_eq!(radio_fv.base_radius, 4.0);

    let cb_desc = CheckboxDesc::new(rect, "Enable");
    let cb_fv = emit_checkbox(
        203,
        &cb_desc,
        kb_focused,
        &[],
        &[],
        CheckboxTokens::standard(),
    )
    .focus_visual
    .expect("keyboard-focused Checkbox must emit focus visual");
    assert_eq!(cb_fv.margin, FocusVisualMargin::Composite);
    assert_eq!(cb_fv.rect, cb_desc.rect);
    assert_eq!(cb_fv.base_radius, 4.0);

    // 3. Slider：使用 Slider(-7,0) 包围整条轨道容器而非仅 thumb。
    let sl_desc = SliderDesc::new(rect, "Volume", 50.0, 0.0, 100.0);
    let sl_fv = emit_slider(204, &sl_desc, kb_focused, &[], SliderTokens::standard())
        .focus_visual
        .expect("keyboard-focused Slider must emit focus visual");
    assert_eq!(sl_fv.margin, FocusVisualMargin::Slider);
    assert_eq!(sl_fv.rect, sl_desc.rect);
    assert!(
        emit_slider(204, &sl_desc, ptr_focused, &[], SliderTokens::standard())
            .focus_visual
            .is_none()
    );
}

#[test]
fn self_focusable_scope_adorner_fallback_draws_only_on_eligible_keyboard_focus() {
    let scope_id = ScopeId::from_raw(9001);
    let child_id = FocusId::new(9002);
    let scope = FocusScope::new(scope_id).with_self_focusable(true);
    let scope_rect = Rect::new(20.0, 30.0, 200.0, 120.0);

    // 1. 键盘聚焦自聚焦容器且无显式 focus_visual：兜底补画 2 槽双层焦点指示器。
    let mut collector = SceneCollector::new(1);
    collector.begin_focus_scope(scope);
    collector.record_self_focusable_scope_rect(scope, scope_rect);
    collector.push_focus_node(FocusNode::new(child_id));
    collector.end_focus_scope();

    let drawn =
        collector.apply_self_focusable_scope_adorner_fallback(scope_id.as_focus_id(), true, 4.0);
    assert!(
        drawn,
        "eligible self-focusable scope should draw fallback adorner"
    );
    let span = collector
        .focus_adorner_span(scope_id.as_focus_id().raw())
        .expect("fallback adorner span should be recorded");
    assert_eq!(span.len(), 2, "fallback adorner must emit [inner, outer]");

    // 2. 再次调用（已存在显式 focus_adorner_spans）：禁止双画。
    assert!(!collector.apply_self_focusable_scope_adorner_fallback(
        scope_id.as_focus_id(),
        true,
        4.0,
    ));

    // 3. 指针点击态 / 失活窗口（show_focus_ring == false）：禁止补画。
    let mut ptr_collector = SceneCollector::new(1);
    ptr_collector.begin_focus_scope(scope);
    ptr_collector.record_self_focusable_scope_rect(scope, scope_rect);
    ptr_collector.end_focus_scope();
    assert!(!ptr_collector.apply_self_focusable_scope_adorner_fallback(
        scope_id.as_focus_id(),
        false,
        4.0,
    ));
    assert!(
        ptr_collector
            .focus_adorner_span(scope_id.as_focus_id().raw())
            .is_none()
    );

    // 4. FocusVisualPolicy::Never：禁止补画。
    ptr_collector.set_focus_visual_policy(unbound_input::FocusVisualPolicy::Never);
    assert!(!ptr_collector.apply_self_focusable_scope_adorner_fallback(
        scope_id.as_focus_id(),
        true,
        4.0,
    ));

    // 5. 普通子节点聚焦：不误画容器指示器。
    let mut child_collector = SceneCollector::new(1);
    child_collector.begin_focus_scope(scope);
    child_collector.record_self_focusable_scope_rect(scope, scope_rect);
    child_collector.push_focus_node(FocusNode::new(child_id));
    child_collector.end_focus_scope();
    assert!(!child_collector.apply_self_focusable_scope_adorner_fallback(child_id, true, 4.0));
    assert!(
        child_collector
            .focus_adorner_span(scope_id.as_focus_id().raw())
            .is_none()
    );

    // 6. 零尺寸矩形：禁止补画。
    let mut zero_collector = SceneCollector::new(1);
    zero_collector.begin_focus_scope(scope);
    zero_collector.record_self_focusable_scope_rect(scope, Rect::new(0.0, 0.0, 0.0, 40.0));
    zero_collector.end_focus_scope();
    assert!(!zero_collector.apply_self_focusable_scope_adorner_fallback(
        scope_id.as_focus_id(),
        true,
        4.0,
    ));

    // 7. 文本输入家族节点：绝对不触碰。
    let text_scope_id = ScopeId::from_raw(9003);
    let text_scope = FocusScope::new(text_scope_id).with_self_focusable(true);
    let mut text_collector = SceneCollector::new(1);
    text_collector.begin_focus_scope(text_scope);
    text_collector.record_self_focusable_scope_rect(text_scope, scope_rect);
    text_collector.push_focus_node(
        FocusNode::new(text_scope_id.as_focus_id())
            .with_text_input(unbound_input::TextInputMode::active(true)),
    );
    text_collector.end_focus_scope();
    assert!(!text_collector.apply_self_focusable_scope_adorner_fallback(
        text_scope_id.as_focus_id(),
        true,
        4.0,
    ));
}

#[test]
fn full_bleed_scope_adorner_clamps_to_viewport_when_no_scroll_clip() {
    let scope_id = ScopeId::from_raw(9101);
    let scope = FocusScope::new(scope_id).with_self_focusable(true);
    let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
    let full_bleed = Rect::new(0.0, 32.0, 1280.0, 688.0);

    let mut collector = SceneCollector::new(1);
    collector.set_viewport(viewport);
    collector.begin_focus_scope(scope);
    collector.record_self_focusable_scope_rect(scope, full_bleed);
    collector.end_focus_scope();

    let drawn =
        collector.apply_self_focusable_scope_adorner_fallback(scope_id.as_focus_id(), true, 4.0);
    assert!(
        drawn,
        "full-bleed self-focusable scope should draw fallback adorner"
    );

    let span = collector
        .focus_adorner_span(scope_id.as_focus_id().raw())
        .expect("adorner span should exist");
    assert_eq!(span.len(), 2);
    let outer = &span[1];
    assert!(
        outer.local_pos[0] >= viewport.min().x && outer.local_pos[1] >= viewport.min().y,
        "outer focus ring origin must be clamped inside viewport: pos={:?} size={:?}",
        outer.local_pos,
        outer.size
    );
    assert!(
        outer.local_pos[0] + outer.size[0] <= viewport.max().x + 1e-3
            && outer.local_pos[1] + outer.size[1] <= viewport.max().y + 1e-3,
        "outer focus ring max edge must stay inside viewport: pos={:?} size={:?}",
        outer.local_pos,
        outer.size
    );
}

#[test]
fn ordinary_focus_node_adorner_fallback_draws_when_visual_missing() {
    let node_id = FocusId::new(9201);
    let rect = Rect::new(40.0, 50.0, 120.0, 32.0);
    let mut output = unbound_widgets::WidgetOutput {
        focusable: true,
        hit: Some(unbound_input::HitRegion::new(
            node_id.raw(),
            unbound_input::HitLayer::Canvas,
            0,
            rect,
        )),
        ..Default::default()
    };
    output.push_focus_node(FocusNode::new(node_id));

    let mut collector = SceneCollector::new(1);
    collector.set_viewport(Rect::new(0.0, 0.0, 800.0, 600.0));
    collector.push(node_id.raw(), output);

    assert!(collector.focus_adorner_span(node_id.raw()).is_none());
    assert!(collector.apply_focus_node_adorner_fallback(node_id, true, 4.0));
    assert_eq!(
        collector
            .focus_adorner_span(node_id.raw())
            .expect("fallback adorner should exist")
            .len(),
        2
    );
    // 禁止双画。
    assert!(!collector.apply_focus_node_adorner_fallback(node_id, true, 4.0));
    // 指针态禁止补画。
    assert!(!collector.apply_focus_node_adorner_fallback(node_id, false, 4.0));
}
