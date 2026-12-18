//! Showcase 228 个组件示例全面诊断修复的集成回归测试。
//!
//! 覆盖：
//! 1. 所有可编辑文本类控件点击仅获取焦点，绝不触发 `"Unbound "` 拼接或暗改文本内容。
//! 2. 多行文本框支持真实键入、回车换行、退格编辑与 Esc 失焦。
//! 3. 展示型/非按钮控件点击不盲目累加 `click_counts` 或轮播 `selected_indices`。
//! 4. `TagInput` 支持真实键入+回车新增芯片与点击关闭按钮删除芯片。
//! 5. `AddressBar` 支持面包屑跳转、历史后退/前进/上级/刷新及路径编辑态提交。
//! 6. 右侧可调参数面板高度自动满足所有旋钮行，不发生底部裁剪。

use showcase::layout_tree::ShellTree;
use showcase::pages::components::COMPONENTS_INFO;
use showcase::pages::layout::{
    WS_PART_ADD_TAB, WS_PART_LAUNCH_WORKBENCH, WS_PART_SPACE_BASE, WS_PART_TAB_BASE,
    WS_PART_TOGGLE_ORIENTATION,
};
use showcase::pages::{DemoKind, PageId};
use showcase::shell::GalleryApp;
use showcase::standalone_demo::StandaloneDemoKind;
use showcase::state::{
    COMPONENT_PART_LAUNCH_DEMO_BASE, ComponentSandboxState, GalleryState, reduce_showcase_component,
};
use showcase::target::{Target, id as target_id};
use unbound_math::{Rect, Vec2};
use unbound_platform::{Modifiers, PlatformKey};
use unbound_widgets::WidgetCatalogId;
use unbound_widgets::address_bar::{ADDRESS_BAR_HEIGHT, AddressBarDesc, compute_layout};
use unbound_widgets::tag_input::{TagInputDesc, layout_tags};

#[test]
fn editable_controls_click_focuses_without_mutating_text() {
    let editable_ids = [
        WidgetCatalogId::TextBox,
        WidgetCatalogId::TextBoxMultiline,
        WidgetCatalogId::PasswordBox,
        WidgetCatalogId::AutoSuggestBox,
        WidgetCatalogId::ComboBoxEditable,
        WidgetCatalogId::PinInput,
        WidgetCatalogId::CodeEditor,
        WidgetCatalogId::RichEditBox,
        WidgetCatalogId::RichSuggestBox,
        WidgetCatalogId::TerminalView,
        WidgetCatalogId::NumberBox,
        WidgetCatalogId::ExpressionNumberBox,
        WidgetCatalogId::HotkeyInput,
    ];

    let stage = Rect::new(0.0, 0.0, 480.0, 260.0);
    let mut sandbox = ComponentSandboxState::default();

    for id in editable_ids {
        let default = ComponentSandboxState::default_text_for(id);
        let before = sandbox.get_text(id, default).to_owned();
        for _ in 0..3 {
            let changed =
                reduce_showcase_component(id, &mut sandbox, Some(stage.center()), Some(stage), 1);
            assert!(changed, "{id:?} click must focus editor");
            assert_eq!(
                sandbox.active_text_widget,
                Some(id),
                "{id:?} must become active_text_widget after click"
            );
            let after = sandbox.get_text(id, default);
            assert_eq!(
                after, before,
                "{id:?} click must not mutate text (before={before:?}, after={after:?})"
            );
            assert!(
                !after.contains("Unbound Unbound"),
                "{id:?} must not append repeated Unbound text"
            );
        }
    }
}

#[test]
fn display_controls_click_does_not_mutate_dummy_state() {
    let display_ids = [
        WidgetCatalogId::Skeleton,
        WidgetCatalogId::ProgressBar,
        WidgetCatalogId::ProgressRing,
        WidgetCatalogId::AnalogClock,
        WidgetCatalogId::ColorSwatch,
        WidgetCatalogId::DataGrid,
        WidgetCatalogId::TreeView,
        WidgetCatalogId::CodeBlock,
    ];
    let stage = Rect::new(0.0, 0.0, 480.0, 260.0);
    let mut sandbox = ComponentSandboxState::default();

    for id in display_ids {
        let changed =
            reduce_showcase_component(id, &mut sandbox, Some(stage.center()), Some(stage), 1);
        assert!(
            !changed,
            "display control {id:?} click must not mutate dummy state"
        );
        assert_eq!(
            sandbox.get_clicks(id),
            0,
            "{id:?} must not increment click_counts"
        );
        assert_eq!(
            sandbox.get_selected(id),
            0,
            "{id:?} must not cycle selected_indices"
        );
    }
}

#[test]
fn multiline_textbox_supports_real_typing_newline_backspace_and_escape() {
    let mut app = GalleryApp::new();
    app.navigate_to_component(WidgetCatalogId::TextBoxMultiline);

    let stage = Rect::new(0.0, 0.0, 480.0, 260.0);
    assert!(reduce_showcase_component(
        WidgetCatalogId::TextBoxMultiline,
        &mut app.state.sandbox,
        Some(stage.center()),
        Some(stage),
        1,
    ));
    assert!(
        app.ime_active(),
        "focusing TextBoxMultiline must activate IME"
    );

    let initial = app
        .state
        .sandbox
        .get_text(WidgetCatalogId::TextBoxMultiline, "")
        .to_owned();
    app.key(
        &PlatformKey::Named("Enter".to_owned()),
        Modifiers::default(),
        None,
    );
    app.type_text("Line 4: Live edit");
    let after_type = app
        .state
        .sandbox
        .get_text(WidgetCatalogId::TextBoxMultiline, "");
    assert_eq!(after_type, format!("{initial}\nLine 4: Live edit"));

    app.key(
        &PlatformKey::Named("Backspace".to_owned()),
        Modifiers::default(),
        None,
    );
    let after_bs = app
        .state
        .sandbox
        .get_text(WidgetCatalogId::TextBoxMultiline, "");
    assert_eq!(after_bs, format!("{initial}\nLine 4: Live edi"));

    app.key(
        &PlatformKey::Named("Escape".to_owned()),
        Modifiers::default(),
        None,
    );
    assert_eq!(app.state.sandbox.active_text_widget, None);
}

#[test]
fn tag_input_supports_real_commit_and_close_chip() {
    let mut app = GalleryApp::new();
    app.navigate_to_component(WidgetCatalogId::TagInput);

    let initial_len = app.state.sandbox.tag_input.tags().len();
    assert!(initial_len >= 4);

    // 聚焦并输入新标签 + 回车提交。
    app.state
        .sandbox
        .focus_text_widget(WidgetCatalogId::TagInput, "");
    app.type_text("shaders");
    app.key(
        &PlatformKey::Named("Enter".to_owned()),
        Modifiers::default(),
        None,
    );
    assert_eq!(app.state.sandbox.tag_input.tags().len(), initial_len + 1);
    assert_eq!(
        app.state
            .sandbox
            .tag_input
            .tags()
            .last()
            .map(String::as_str),
        Some("shaders")
    );

    // 点击第一个芯片的关闭按钮应精确删除该芯片。
    let rect = Rect::new(20.0, 40.0, 420.0, 40.0);
    app.state.sandbox.tag_input_stage_rect.set(Some(rect));
    let desc = TagInputDesc::new(rect);
    let layout = layout_tags(&desc, &app.state.sandbox.tag_input, |s| {
        s.chars().count() as f32 * 7.2
    });
    let close_center = layout.close[0].center();
    let removed = reduce_showcase_component(
        WidgetCatalogId::TagInput,
        &mut app.state.sandbox,
        Some(close_center),
        Some(rect),
        1,
    );
    assert!(removed);
    assert_eq!(app.state.sandbox.tag_input.tags().len(), initial_len);
    assert!(
        !app.state
            .sandbox
            .tag_input
            .tags()
            .iter()
            .any(|t| t == "rust")
    );
}

#[test]
fn address_bar_supports_breadcrumb_history_up_refresh_and_edit_commit() {
    let mut app = GalleryApp::new();
    app.navigate_to_component(WidgetCatalogId::AddressBar);

    let stage = Rect::new(20.0, 20.0, 620.0, 260.0);
    let ab_r = Rect::new(stage.origin.x, stage.origin.y, 620.0, ADDRESS_BAR_HEIGHT);
    let desc = AddressBarDesc::new(ab_r, app.state.sandbox.address_bar_segments.clone());
    let layout = compute_layout(&desc);

    // 1. 点击上级按钮：Workspace/Assets/Shaders/PBR -> Workspace/Assets/Shaders
    let up_pos = layout.up_rect.expect("up rect").center();
    assert!(reduce_showcase_component(
        WidgetCatalogId::AddressBar,
        &mut app.state.sandbox,
        Some(up_pos),
        Some(stage),
        1,
    ));
    assert_eq!(
        app.state.sandbox.address_bar_segments,
        vec!["Workspace", "Assets", "Shaders"]
    );

    // 2. 点击后退按钮：回到 4 层
    let back_pos = layout.back_rect.expect("back rect").center();
    assert!(reduce_showcase_component(
        WidgetCatalogId::AddressBar,
        &mut app.state.sandbox,
        Some(back_pos),
        Some(stage),
        1,
    ));
    assert_eq!(app.state.sandbox.address_bar_segments.len(), 4);

    // 3. 点击刷新按钮：刷新计数递增
    let refresh_pos = layout.refresh_rect.expect("refresh rect").center();
    assert!(reduce_showcase_component(
        WidgetCatalogId::AddressBar,
        &mut app.state.sandbox,
        Some(refresh_pos),
        Some(stage),
        1,
    ));
    assert_eq!(app.state.sandbox.address_bar_refresh_count, 1);

    // 4. 点击路径空白区进入编辑态，输入新路径并回车提交
    let blank_pos = Vec2::new(
        layout.address_rect.max().x - 16.0,
        layout.address_rect.center().y,
    );
    assert!(reduce_showcase_component(
        WidgetCatalogId::AddressBar,
        &mut app.state.sandbox,
        Some(blank_pos),
        Some(stage),
        1,
    ));
    assert!(app.state.sandbox.address_bar_editing);
    app.type_text("Projects/Unbound/Docs");
    app.key(
        &PlatformKey::Named("Enter".to_owned()),
        Modifiers::default(),
        None,
    );
    assert!(!app.state.sandbox.address_bar_editing);
    assert_eq!(
        app.state.sandbox.address_bar_segments,
        vec!["Projects", "Unbound", "Docs"]
    );
}

#[test]
fn component_knob_panels_never_clip_bottom_controls() {
    let checked_ids = [
        WidgetCatalogId::AddressBar,
        WidgetCatalogId::CalendarView,
        WidgetCatalogId::DateRangePicker,
        WidgetCatalogId::CalendarDatePicker,
        WidgetCatalogId::DatePicker,
        WidgetCatalogId::TimePicker,
        WidgetCatalogId::TextBoxMultiline,
        WidgetCatalogId::TagInput,
    ];

    let mut tree = ShellTree::new();
    for id in checked_ids {
        let mut state = GalleryState::default();
        state.navigate_to_component(id);
        let _shell = tree.solve(&state, Rect::new(0.0, 0.0, 1440.0, 900.0), 240.0);
        let page = tree.page_layout(&state, 0.0);
        let card = page
            .cards
            .iter()
            .find(|c| {
                matches!(
                    PageId::Components.examples().get(c.index).map(|e| e.demo),
                    Some(DemoKind::Component { id: cid }) if cid == id
                )
            })
            .expect("target component card layout");
        if let Some(last_row) = card.knob_rows.last() {
            assert!(
                last_row.control.max().y <= card.knobs.max().y + 1.0,
                "{id:?} last knob row bottom ({}) must not overflow knob panel bottom ({})",
                last_row.control.max().y,
                card.knobs.max().y
            );
        }
    }
}

#[test]
fn components_info_description_matches_catalog_count() {
    let expected = format!("All {} standard components", WidgetCatalogId::COUNT);
    assert!(
        COMPONENTS_INFO.description.contains(&expected),
        "COMPONENTS_INFO.description must report exact WidgetCatalogId::COUNT ({}): {}",
        WidgetCatalogId::COUNT,
        COMPONENTS_INFO.description
    );
}

#[test]
fn workspace_spaces_card_supports_tab_space_switch_add_and_workbench_launch() {
    let mut app = GalleryApp::new();
    app.navigate(PageId::DragDrop);

    let page_idx = PageId::DragDrop.index() as u8;
    let initial_tabs = app.state.demo.workspace_spaces.current_tabs().len();
    assert_eq!(app.state.demo.workspace_spaces.active_space, 0);
    assert_eq!(app.state.demo.workspace_spaces.current_active_tab(), 0);
    assert!(app.state.demo.workspace_spaces.vertical_tabs);

    // 1. 点击第二个标签切换活动标签。
    app.click(
        target_id(Target::Demo(page_idx, 1, WS_PART_TAB_BASE + 1)),
        Vec2::ZERO,
    );
    assert_eq!(app.state.demo.workspace_spaces.current_active_tab(), 1);

    // 2. 点击 `+` 新建持久化标签并自动激活。
    app.click(
        target_id(Target::Demo(page_idx, 1, WS_PART_ADD_TAB)),
        Vec2::ZERO,
    );
    assert_eq!(
        app.state.demo.workspace_spaces.current_tabs().len(),
        initial_tabs + 1
    );
    assert_eq!(
        app.state.demo.workspace_spaces.current_active_tab(),
        initial_tabs
    );

    // 3. 点击垂直/水平切换按钮。
    app.click(
        target_id(Target::Demo(page_idx, 1, WS_PART_TOGGLE_ORIENTATION)),
        Vec2::ZERO,
    );
    assert!(!app.state.demo.workspace_spaces.vertical_tabs);

    // 4. 点击工作空间列表切换到 Design（索引 1）。
    app.click(
        target_id(Target::Demo(page_idx, 1, WS_PART_SPACE_BASE + 1)),
        Vec2::ZERO,
    );
    assert_eq!(app.state.demo.workspace_spaces.active_space, 1);

    // 5. 点击「打开独立工作台窗口」按钮触发 StandaloneDemoKind::Workbench。
    app.click(
        target_id(Target::Demo(page_idx, 1, WS_PART_LAUNCH_WORKBENCH)),
        Vec2::ZERO,
    );
    assert_eq!(
        app.take_pending_standalone_launches(),
        vec![StandaloneDemoKind::Workbench]
    );
}

#[test]
fn priority_s0_s1_controls_are_interactive_and_launch_standalone_demos() {
    let stage = Rect::new(0.0, 0.0, 480.0, 260.0);
    let mut sandbox = ComponentSandboxState::default();

    // 1. Dock: 切换标签、切换停靠预览方向、切换右侧分屏与启动独立 Dock 窗口。
    assert!(reduce_showcase_component(
        WidgetCatalogId::Dock,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        12,
    ));
    assert_eq!(sandbox.dock_active_tab, 2);
    assert!(reduce_showcase_component(
        WidgetCatalogId::Dock,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        32,
    ));
    assert_eq!(sandbox.dock_preview_zone, 2);
    assert!(reduce_showcase_component(
        WidgetCatalogId::Dock,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        34,
    ));
    assert!(sandbox.dock_split_right);
    assert!(reduce_showcase_component(
        WidgetCatalogId::Dock,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        COMPONENT_PART_LAUNCH_DEMO_BASE + StandaloneDemoKind::Docking.index() as u16,
    ));
    assert_eq!(
        sandbox.take_pending_standalone_demo(),
        Some(StandaloneDemoKind::Docking)
    );

    // 2. AppWindow: 切换材质主题、三键状态与启动多窗口协作演示。
    assert!(reduce_showcase_component(
        WidgetCatalogId::AppWindow,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        43,
    ));
    assert_eq!(sandbox.app_window_theme_idx, 1);
    assert!(reduce_showcase_component(
        WidgetCatalogId::AppWindow,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        45,
    ));
    assert_eq!(sandbox.app_window_caption_state, 2);
    assert!(reduce_showcase_component(
        WidgetCatalogId::AppWindow,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        COMPONENT_PART_LAUNCH_DEMO_BASE + StandaloneDemoKind::MultiWindow.index() as u16,
    ));
    assert_eq!(
        sandbox.take_pending_standalone_demo(),
        Some(StandaloneDemoKind::MultiWindow)
    );

    // 3. SplitPane: 快捷比例预设实时持久化。
    assert!(reduce_showcase_component(
        WidgetCatalogId::SplitPane,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        50,
    ));
    assert!((sandbox.split_pane_ratio - 0.30).abs() < 1e-4);
    assert!(reduce_showcase_component(
        WidgetCatalogId::SplitPane,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        52,
    ));
    assert!((sandbox.split_pane_ratio - 0.70).abs() < 1e-4);

    // 4. MultiSplit: 快捷比例预设实时改变分栏权重。
    assert!(reduce_showcase_component(
        WidgetCatalogId::MultiSplit,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        61,
    ));
    assert_eq!(sandbox.multi_split_preset, 1);
    assert!((sandbox.multi_split_weights_for_count(3)[1] - 0.60).abs() < 1e-4);

    // 5. TitleBar: 标题栏按钮状态反馈与启动 WindowChrome 窗口。
    assert!(reduce_showcase_component(
        WidgetCatalogId::TitleBar,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        72,
    ));
    assert!(sandbox.title_bar_maximized);
    assert_eq!(sandbox.title_bar_last_action, "Maximized");
    assert!(reduce_showcase_component(
        WidgetCatalogId::TitleBar,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        COMPONENT_PART_LAUNCH_DEMO_BASE + StandaloneDemoKind::WindowChrome.index() as u16,
    ));
    assert_eq!(
        sandbox.take_pending_standalone_demo(),
        Some(StandaloneDemoKind::WindowChrome)
    );

    // 6. AlertDialog: 区分 Confirm / Cancel 并支持重新触发打开。
    assert!(reduce_showcase_component(
        WidgetCatalogId::AlertDialog,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        82,
    ));
    assert!(!sandbox.alert_dialog_open);
    assert_eq!(sandbox.alert_dialog_result, "Confirmed");
    assert!(reduce_showcase_component(
        WidgetCatalogId::AlertDialog,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        80,
    ));
    assert!(sandbox.alert_dialog_open);
    assert!(reduce_showcase_component(
        WidgetCatalogId::AlertDialog,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        81,
    ));
    assert!(!sandbox.alert_dialog_open);
    assert_eq!(sandbox.alert_dialog_result, "Cancelled");

    // 7. Popconfirm: 区分 Confirm / Cancel 并支持触发切换。
    assert!(reduce_showcase_component(
        WidgetCatalogId::Popconfirm,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        85,
    ));
    assert!(!sandbox.popconfirm_open);
    assert_eq!(sandbox.popconfirm_result, "Confirmed");
    assert!(reduce_showcase_component(
        WidgetCatalogId::Popconfirm,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        83,
    ));
    assert!(sandbox.popconfirm_open);
    assert!(reduce_showcase_component(
        WidgetCatalogId::Popconfirm,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        84,
    ));
    assert!(!sandbox.popconfirm_open);
    assert_eq!(sandbox.popconfirm_result, "Cancelled");

    // 8. Toast: 支持触发、动作确认与关闭。
    let initial_toast_count = sandbox.toast_count;
    assert!(reduce_showcase_component(
        WidgetCatalogId::Toast,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        88,
    ));
    assert!(!sandbox.toast_visible);
    assert_eq!(sandbox.toast_last_action, "Dismissed");
    assert!(reduce_showcase_component(
        WidgetCatalogId::Toast,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        86,
    ));
    assert!(sandbox.toast_visible);
    assert_eq!(sandbox.toast_count, initial_toast_count + 1);
    assert_eq!(sandbox.toast_last_action, "Triggered");
    assert!(reduce_showcase_component(
        WidgetCatalogId::Toast,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        87,
    ));
    assert_eq!(sandbox.toast_last_action, "Action Confirmed");
}

#[test]
fn gallery_app_routes_component_card_standalone_launch_button() {
    let mut app = GalleryApp::new();
    app.navigate_to_component(WidgetCatalogId::Dock);
    let card_idx = PageId::Components
        .examples()
        .iter()
        .position(|e| matches!(e.demo, DemoKind::Component { id } if id == WidgetCatalogId::Dock))
        .expect("Dock component card index") as u8;
    let page_idx = PageId::Components.index() as u8;
    let launch_part = COMPONENT_PART_LAUNCH_DEMO_BASE + StandaloneDemoKind::Docking.index() as u16;
    app.click(
        target_id(Target::Demo(page_idx, card_idx, launch_part)),
        Vec2::ZERO,
    );
    assert_eq!(
        app.take_pending_standalone_launches(),
        vec![StandaloneDemoKind::Docking]
    );
}

#[test]
fn targeted_21_high_value_controls_have_real_interaction() {
    let stage = Rect::new(0.0, 0.0, 480.0, 260.0);
    let mut sandbox = ComponentSandboxState::default();

    // 1. NodeGraph: 循环切换选中节点并同步激活连线高亮。
    assert!(reduce_showcase_component(
        WidgetCatalogId::NodeGraph,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        1,
    ));
    assert_eq!(sandbox.get_selected(WidgetCatalogId::NodeGraph), 1);
    assert!(reduce_showcase_component(
        WidgetCatalogId::NodeGraph,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        1,
    ));
    assert_eq!(sandbox.get_selected(WidgetCatalogId::NodeGraph), 2);
    assert!(sandbox.get_toggle(WidgetCatalogId::NodeGraph));

    // 2. Minimap: 切换视口框锚定区域（4 象限 + 中心）。
    assert!(reduce_showcase_component(
        WidgetCatalogId::Minimap,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        1,
    ));
    assert_eq!(sandbox.get_selected(WidgetCatalogId::Minimap), 1);

    // 3. Gizmo: 循环切换 Translate / Rotate / Scale 操纵轴模式。
    assert!(reduce_showcase_component(
        WidgetCatalogId::Gizmo,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        1,
    ));
    assert_eq!(sandbox.get_selected(WidgetCatalogId::Gizmo), 1);

    // 4. CustomViewport: verify domain-agnostic knobs (Palette/MSAA/RenderScale/Animate) and 0-FPS idle sleep contract.
    {
        use showcase::custom_viewport_pass::ShowcaseViewportPalette;
        use showcase::pages::components::canvas_graph_and_devtools::{
            CUSTOM_VP_KNOB_ANIMATE, CUSTOM_VP_KNOB_MSAA, CUSTOM_VP_KNOB_PALETTE,
            CUSTOM_VP_KNOB_RENDER_SCALE,
        };

        let mut vp_app = GalleryApp::new();
        vp_app.open_custom_viewport_page();
        assert_eq!(
            vp_app.state.active_component,
            Some(WidgetCatalogId::CustomViewport)
        );
        assert!(
            !vp_app.state.tick_custom_viewport(0.1),
            "CustomViewport must stay idle (0-FPS) when Animate is disabled"
        );
        vp_app.set_custom_viewport_knob(CUSTOM_VP_KNOB_PALETTE, 2.0);
        vp_app.set_custom_viewport_knob(CUSTOM_VP_KNOB_MSAA, 1.0);
        vp_app.set_custom_viewport_knob(CUSTOM_VP_KNOB_RENDER_SCALE, 0.5);
        vp_app.set_custom_viewport_knob(CUSTOM_VP_KNOB_ANIMATE, 1.0);
        let knobs = vp_app.state.custom_viewport_knobs();
        assert_eq!(knobs.palette, ShowcaseViewportPalette::Emerald);
        assert_eq!(knobs.msaa, unbound_gpu::ViewportMsaa::X1);
        assert!((knobs.render_scale - 0.5).abs() < 1e-4);
        assert!(knobs.animate);

        let initial_phase = vp_app.state.custom_viewport.phase();
        assert!(vp_app.state.tick_custom_viewport(0.1));
        assert!(
            (vp_app.state.custom_viewport.phase() - initial_phase).abs() > 1e-3,
            "Animate tick should advance custom viewport phase"
        );
    }

    // 5. InkCanvas: 切换笔刷工具并更新笔画预览计数。
    assert!(reduce_showcase_component(
        WidgetCatalogId::InkCanvas,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        1,
    ));
    assert_eq!(sandbox.get_selected(WidgetCatalogId::InkCanvas), 1);
    assert_eq!(sandbox.get_clicks(WidgetCatalogId::InkCanvas), 1);

    // 6. MapControl: 切换选中地标点与缩放档位。
    assert!(reduce_showcase_component(
        WidgetCatalogId::MapControl,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        1,
    ));
    assert_eq!(sandbox.get_selected(WidgetCatalogId::MapControl), 1);
    assert_eq!(sandbox.get_clicks(WidgetCatalogId::MapControl), 1);

    // 7. MediaTransportControls: 切换播放/暂停、静音状态并更新进度。
    assert!(reduce_showcase_component(
        WidgetCatalogId::MediaTransportControls,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        1,
    ));
    assert!(sandbox.get_toggle(WidgetCatalogId::MediaTransportControls));
    assert!(
        sandbox
            .slider_values
            .get(&(WidgetCatalogId::MediaTransportControls as u8))
            .is_some_and(|&v| v > 35.0)
    );
    assert!(reduce_showcase_component(
        WidgetCatalogId::MediaTransportControls,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        11,
    ));
    assert_eq!(
        sandbox.get_selected(WidgetCatalogId::MediaTransportControls),
        1
    );

    // 8. MediaPlayerElement: 切换播放/暂停态并步进进度。
    assert!(reduce_showcase_component(
        WidgetCatalogId::MediaPlayerElement,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        1,
    ));
    assert!(sandbox.get_toggle(WidgetCatalogId::MediaPlayerElement));

    // 9. ScrollViewer: 切换滚动偏移位置（Top / Mid / Bottom）。
    assert!(reduce_showcase_component(
        WidgetCatalogId::ScrollViewer,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        1,
    ));
    assert_eq!(sandbox.get_selected(WidgetCatalogId::ScrollViewer), 1);
    assert_eq!(
        sandbox
            .slider_values
            .get(&(WidgetCatalogId::ScrollViewer as u8))
            .copied(),
        Some(50.0)
    );

    // 10. AnnotatedScrollBar: 切换高亮章节并同步滚动位置。
    assert!(reduce_showcase_component(
        WidgetCatalogId::AnnotatedScrollBar,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        12,
    ));
    assert_eq!(sandbox.get_selected(WidgetCatalogId::AnnotatedScrollBar), 2);
    assert_eq!(
        sandbox
            .slider_values
            .get(&(WidgetCatalogId::AnnotatedScrollBar as u8))
            .copied(),
        Some(50.0)
    );

    // 11. CommandPalette: 选中/执行命令并切换展开状态。
    assert!(reduce_showcase_component(
        WidgetCatalogId::CommandPalette,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        12,
    ));
    assert_eq!(sandbox.get_selected(WidgetCatalogId::CommandPalette), 2);
    assert_eq!(sandbox.get_clicks(WidgetCatalogId::CommandPalette), 1);

    // 12. CommandBarFlyout: 触发动作项并切换溢出菜单展开状态。
    assert!(reduce_showcase_component(
        WidgetCatalogId::CommandBarFlyout,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        11,
    ));
    assert_eq!(sandbox.get_selected(WidgetCatalogId::CommandBarFlyout), 1);
    assert!(reduce_showcase_component(
        WidgetCatalogId::CommandBarFlyout,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        20,
    ));
    assert!(sandbox.get_toggle(WidgetCatalogId::CommandBarFlyout));

    // 13. SplitMenuFlyoutItem: 区分主动作触发与子菜单展开状态。
    assert!(reduce_showcase_component(
        WidgetCatalogId::SplitMenuFlyoutItem,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        10,
    ));
    assert_eq!(sandbox.get_clicks(WidgetCatalogId::SplitMenuFlyoutItem), 1);
    assert!(reduce_showcase_component(
        WidgetCatalogId::SplitMenuFlyoutItem,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        11,
    ));
    assert!(sandbox.get_toggle(WidgetCatalogId::SplitMenuFlyoutItem));

    // 14. TabbedCommandBar: 切换顶部命令标签页。
    assert!(reduce_showcase_component(
        WidgetCatalogId::TabbedCommandBar,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        12,
    ));
    assert_eq!(sandbox.get_selected(WidgetCatalogId::TabbedCommandBar), 2);

    // 15. StepBarWizard: 推进向导当前步骤（0..=3）。
    assert!(reduce_showcase_component(
        WidgetCatalogId::StepBarWizard,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        1,
    ));
    assert_eq!(sandbox.get_selected(WidgetCatalogId::StepBarWizard), 1);

    // 16. Tour: 推进引导卡片步骤与重置。
    assert!(reduce_showcase_component(
        WidgetCatalogId::Tour,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        12,
    ));
    assert_eq!(sandbox.get_selected(WidgetCatalogId::Tour), 1);
    assert!(reduce_showcase_component(
        WidgetCatalogId::Tour,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        10,
    ));
    assert_eq!(sandbox.get_selected(WidgetCatalogId::Tour), 0);

    // 17. ExcelColumnFilterTable: 切换排序方向与列筛选激活态。
    assert!(reduce_showcase_component(
        WidgetCatalogId::ExcelColumnFilterTable,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        10,
    ));
    assert_eq!(
        sandbox.get_selected(WidgetCatalogId::ExcelColumnFilterTable),
        1
    );
    assert!(reduce_showcase_component(
        WidgetCatalogId::ExcelColumnFilterTable,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        11,
    ));
    assert!(sandbox.get_toggle(WidgetCatalogId::ExcelColumnFilterTable));

    // 18. PropertyGrid: 切换选中属性行并翻转布尔属性值。
    assert!(reduce_showcase_component(
        WidgetCatalogId::PropertyGrid,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        13,
    ));
    assert_eq!(sandbox.get_selected(WidgetCatalogId::PropertyGrid), 3);
    assert!(sandbox.get_toggle(WidgetCatalogId::PropertyGrid));

    // 19. ColorPickerButton: 切换预设色板与色值索引。
    assert!(reduce_showcase_component(
        WidgetCatalogId::ColorPickerButton,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        1,
    ));
    assert_eq!(sandbox.get_selected(WidgetCatalogId::ColorPickerButton), 1);
    assert!(sandbox.get_toggle(WidgetCatalogId::ColorPickerButton));

    // 20. Eyedropper: 切换取色采样点。
    assert!(reduce_showcase_component(
        WidgetCatalogId::Eyedropper,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        1,
    ));
    assert_eq!(sandbox.get_selected(WidgetCatalogId::Eyedropper), 1);

    // 21. Toast (Unified Notice System): 触发新通知与关闭状态迁移。
    assert!(reduce_showcase_component(
        WidgetCatalogId::Toast,
        &mut sandbox,
        Some(stage.center()),
        Some(stage),
        86,
    ));
    assert!(sandbox.toast_visible);
}

#[test]
fn showcase_settings_page_shares_single_icon_atlas_without_upload_overlap() {
    use showcase::pages::PageId;
    use showcase::shell::GalleryApp;
    use unbound_app::AppRuntime;
    use unbound_gpu::atlas::{AtlasKind, AtlasUpload};
    use unbound_icons::{ICON_R8_BASE_LAYER, ICON_RGBA8_BASE_LAYER};
    use unbound_math::Vec2;

    let mut rt = AppRuntime::new(GalleryApp::new(), Vec2::new(1280.0, 800.0));

    // 第 1 帧（默认主页）：渲染主侧边栏导航图标，验证全部进入 AppRuntime 共享 IconAtlas。
    let home_report = rt.frame(0.0);
    let is_icon_upload = |u: &&AtlasUpload| match u.kind {
        AtlasKind::R8 => u.layer >= ICON_R8_BASE_LAYER,
        AtlasKind::Rgba8 => u.layer >= ICON_RGBA8_BASE_LAYER,
    };
    let home_icon_uploads: Vec<AtlasUpload> = home_report
        .atlas_uploads
        .iter()
        .filter(is_icon_upload)
        .cloned()
        .collect();
    assert!(
        !home_icon_uploads.is_empty(),
        "Showcase sidebar must upload icons via AppRuntime shared IconAtlas on frame 1"
    );

    // 切换至 Settings 页，同时渲染主侧边栏与 `ViewBuilder::settings_system` 设置页图标。
    rt.application_mut().state.active_page = PageId::Settings;
    rt.application_mut().state.bump();
    rt.invalidate();
    let settings_report = rt.frame(0.016);
    let settings_icon_uploads: Vec<AtlasUpload> = settings_report
        .atlas_uploads
        .iter()
        .filter(is_icon_upload)
        .cloned()
        .collect();
    assert!(
        !settings_icon_uploads.is_empty(),
        "Settings page must upload new icons into the same shared IconAtlas"
    );

    // 回归门禁 1：运行时模式下 `GalleryApp.labels.icon_atlas` 严禁被写入（零双图集冲突）。
    let private_stats = rt.app().labels.icon_atlas.stats();
    assert_eq!(
        private_stats.r8_entries + private_stats.rgba8_entries,
        0,
        "GalleryApp private icon_atlas must stay empty under AppRuntime (ADR-0078)"
    );
    let shared_stats = rt.icon_atlas_stats();
    assert!(
        shared_stats.r8_entries + shared_stats.rgba8_entries
            >= home_icon_uploads.len() + settings_icon_uploads.len(),
        "AppRuntime shared icon_atlas must hold both sidebar and settings icon entries"
    );

    // 回归门禁 2：主侧边栏与 Settings 页先后上传的全部图标纹素区域 (kind, layer, x, y, w, h) 严格互不重叠。
    let all_uploads: Vec<&AtlasUpload> = home_icon_uploads
        .iter()
        .chain(settings_icon_uploads.iter())
        .collect();
    for i in 0..all_uploads.len() {
        for j in (i + 1)..all_uploads.len() {
            let a = all_uploads[i];
            let b = all_uploads[j];
            if a.kind == b.kind && a.layer == b.layer {
                let overlap_x = a.x < b.x + b.width && b.x < a.x + a.width;
                let overlap_y = a.y < b.y + b.height && b.y < a.y + a.height;
                assert!(
                    !(overlap_x && overlap_y),
                    "sidebar and Settings page icon uploads overlapped at layer={} ({:?}):                      [{}, {}, {}x{}] vs [{}, {}, {}x{}]",
                    a.layer,
                    a.kind,
                    a.x,
                    a.y,
                    a.width,
                    a.height,
                    b.x,
                    b.y,
                    b.width,
                    b.height,
                );
            }
        }
    }
}

#[test]
fn dialogs_overlay_and_popup_use_official_overlay_chrome_without_deprecated_popup() {
    let dialogs_src = include_str!("../../src/pages/components/dialogs_and_overlays.rs");
    let parity_src = include_str!("../../src/parity.rs");

    assert!(
        !dialogs_src.contains("PopupDesc") && !dialogs_src.contains("emit_popup_with_shaper"),
        "dialogs_and_overlays.rs must not reference deprecated PopupDesc or emit_popup_with_shaper"
    );
    assert!(
        !dialogs_src.contains("Token::OVERLAY_BG"),
        "dialogs_and_overlays.rs must use SurfaceChrome::panel instead of handwritten Token::OVERLAY_BG"
    );
    assert!(
        dialogs_src.contains("SurfaceChrome::panel("),
        "dialogs_and_overlays.rs Overlay demo must emit SurfaceChrome::panel in normal flow (< PORTAL_Z_BASE)"
    );
    assert!(
        !parity_src.contains("PopupDesc") && !parity_src.contains("emit_popup_with_shaper"),
        "parity.rs must not reference deprecated PopupDesc or emit_popup_with_shaper"
    );
    assert!(
        parity_src.contains("unbound_widgets::emit_popover("),
        "parity.rs Popup branch must route through official emit_popover"
    );
}
