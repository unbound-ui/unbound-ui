//! `menus_and_toolbars` 分类组件的真实交互示例、专属旋钮与 API 代码片段。
//! lang-allow: bilingual showcase labels and widget API snippets

use crate::demo_i18n::DemoLocaleExt as _;
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};
use unbound_input::{CommandRegistry, HitLayer, HitRegion, KeyDisplayDialect, KeymapOverrides};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;
use unbound_widgets::app_bar::{
    APP_BAR_ITEM_SIZE, AppBarButtonDesc, AppBarSeparatorDesc, AppBarToggleButtonDesc,
    emit_app_bar_button, emit_app_bar_separator, emit_app_bar_toggle_button,
};
use unbound_widgets::app_bar_element_container::{
    AppBarElementContainerDesc, emit_app_bar_element_container_with_shaper,
};
use unbound_widgets::command_bar_flyout::{CommandBarFlyoutDesc, emit_command_bar_flyout};
use unbound_widgets::command_palette::{
    COMMAND_INPUT, COMMAND_ROW, Command, CommandPaletteDesc, CommandPaletteState,
    CommandPaletteTokens, emit_command_palette, emit_command_row_with_text_ctx_aligned,
};
use unbound_widgets::context_menu::ContextMenuState;
use unbound_widgets::kbd::{KbdSize, KbdVariant};
use unbound_widgets::menu::{
    MenuDesc, MenuFooter, MenuItem, MenuState, emit_menu_with_quick_actions_and_footer_text_ctx,
    emit_menu_with_text_ctx, menu_footer_keyboard_node, menu_footer_shortcut_popover_key,
    menu_item_node,
};
use unbound_widgets::menubar::{
    MENUBAR_HEIGHT, MenuBarDesc, MenuBarItem, MenuBarState, MenuBarTokens, emit_menubar,
    emit_menubar_item,
};
use unbound_widgets::shortcut_bar::{
    ShortcutBarDesc, ShortcutBarState, ShortcutEntry, emit_shortcut_bar_with_state,
};
use unbound_widgets::shortcut_hint::{ShortcutHintDesc, emit_shortcut_hint};
use unbound_widgets::shortcut_manager::{DeviceFilter, ShortcutManagerDesc, emit_shortcut_manager};
use unbound_widgets::split_menu_flyout_item::{
    SplitMenuFlyoutItemDesc, emit_split_menu_flyout_item_with_shaper,
};
use unbound_widgets::tabbed_command_bar::{
    TabbedCommandBarDesc, TabbedCommandBarTab, emit_tabbed_command_bar_with_shaper,
};
use unbound_widgets::toolbar::{
    StatusBarDesc, StatusSegment, TOOLBAR_HEIGHT, ToolbarDesc, ToolbarItem, ToolbarItemKind,
    ToolbarState, ToolbarTokens, emit_status_bar, emit_status_segment, emit_toolbar,
    emit_toolbar_item, emit_toolbar_overflow, emit_toolbar_overflow_menu,
};
use unbound_widgets::{ControlState, IconDrawCommand, PointerPhase, WidgetCatalogId, WidgetIcon};
use unbound_widgets::{NestedHoverPopoverState, ShortcutHintItem};

use crate::canvas::{AlignX, AlignY};
use crate::pages::{DemoCtx, KnobSpec};

const KNOBS_MENU_BAR: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::segmented("Open Menu", &["None", "File", "Edit", "View"], 1),
    KnobSpec::slider("Item Padding", 6.0, 20.0, 2.0, 10.0, "px"),
];

const KNOBS_MENU_FLYOUT: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::segmented("Highlight", &["Open File", "Save", "Rename", "Delete"], 0),
    KnobSpec::toggle("Show Icons", true),
];

const KNOBS_CONTEXT_MENU: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::segmented("Density", &["Standard", "Win11 Acrylic"], 1),
    KnobSpec::segmented("Anchor", &["TopLeft", "BottomRight"], 0),
    KnobSpec::toggle("Shortcut Footer", true),
    KnobSpec::toggle("Shortcut Popover", false),
];

const KNOBS_COMMAND_BAR: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::toggle("Overflow Open", false),
    KnobSpec::slider("Bar Width", 180.0, 520.0, 20.0, 360.0, "px"),
    KnobSpec::toggle("Grid Active", true),
];

const KNOBS_COMMAND_BAR_FLYOUT: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::slider("Items", 1.0, 5.0, 1.0, 4.0, ""),
    KnobSpec::toggle("Show More", true),
];

const KNOBS_APP_BAR_BUTTON: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::segmented("Action", &["Add", "Run", "Undo", "Search"], 0),
    KnobSpec::slider("Corner Radius", 0.0, 8.0, 2.0, 4.0, "px"),
];

const KNOBS_APP_BAR_TOGGLE: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::toggle("Checked", true),
    KnobSpec::slider("Corner Radius", 0.0, 8.0, 2.0, 4.0, "px"),
];

const KNOBS_APP_BAR_SEPARATOR: &[KnobSpec] = &[
    KnobSpec::slider("Height", 16.0, 48.0, 4.0, 32.0, "px"),
    KnobSpec::slider("Slot Width", 5.0, 21.0, 4.0, 9.0, "px"),
];

const KNOBS_COMMAND_PALETTE: &[KnobSpec] = &[
    KnobSpec::toggle("Open", true),
    KnobSpec::segmented("Query Filter", &["All", "File", "Build", "View"], 0),
    KnobSpec::slider("Max Rows", 2.0, 6.0, 1.0, 5.0, ""),
];

const KNOBS_STATUS_BAR: &[KnobSpec] = &[
    KnobSpec::slider("Padding", 4.0, 20.0, 2.0, 10.0, "px"),
    KnobSpec::toggle("Show Right Info", true),
    KnobSpec::toggle("Show Diagnostics", true),
];

const KNOBS_SHORTCUT_BAR: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::segmented("Dialect", &["Windows", "macOS"], 0),
    KnobSpec::slider("Bar Width", 160.0, 560.0, 20.0, 420.0, "px"),
    KnobSpec::toggle("Overflow Drawer", false),
];

const KNOBS_SHORTCUT_HINT: &[KnobSpec] = &[
    KnobSpec::segmented("Dialect", &["Windows", "macOS"], 0),
    KnobSpec::segmented("Size", &["Xs", "Sm", "Md"], 1),
    KnobSpec::segmented("Variant", &["Plain", "Subtle", "Outline", "Solid"], 0),
    KnobSpec::slider("Avail Width", 40.0, 320.0, 10.0, 260.0, "px"),
];

const KNOBS_SHORTCUT_MANAGER: &[KnobSpec] = &[
    KnobSpec::segmented("Device Filter", &["All", "Keyboard", "Mouse", "Wheel"], 0),
    KnobSpec::segmented("Dialect", &["Windows", "macOS"], 0),
    KnobSpec::slider("Max Rows", 3.0, 6.0, 1.0, 4.0, ""),
];

const KNOBS_APP_BAR_CONTAINER: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::toggle("Selected", false),
    KnobSpec::segmented(
        "Content",
        &["Status: Ready", "Zoom: 100%", "Branch: main"],
        0,
    ),
];

const KNOBS_SPLIT_MENU_ITEM: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::toggle("Selected", false),
    KnobSpec::toggle("Show Shortcut", true),
];

const KNOBS_TABBED_COMMAND_BAR: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::segmented("Active Tab", &["Home", "Insert", "View"], 0),
    KnobSpec::toggle("Selected Border", false),
];

/// 返回该分类下各组件的专属属性旋钮；未覆盖时返回 `None` 走默认回退。
#[must_use]
pub const fn knobs_for(id: WidgetCatalogId) -> Option<&'static [KnobSpec]> {
    match id {
        WidgetCatalogId::MenuBar => Some(KNOBS_MENU_BAR),
        WidgetCatalogId::MenuFlyout => Some(KNOBS_MENU_FLYOUT),
        WidgetCatalogId::ContextMenu => Some(KNOBS_CONTEXT_MENU),
        WidgetCatalogId::CommandBar => Some(KNOBS_COMMAND_BAR),
        WidgetCatalogId::CommandBarFlyout => Some(KNOBS_COMMAND_BAR_FLYOUT),
        WidgetCatalogId::AppBarButton => Some(KNOBS_APP_BAR_BUTTON),
        WidgetCatalogId::AppBarToggleButton => Some(KNOBS_APP_BAR_TOGGLE),
        WidgetCatalogId::AppBarSeparator => Some(KNOBS_APP_BAR_SEPARATOR),
        WidgetCatalogId::CommandPalette => Some(KNOBS_COMMAND_PALETTE),
        WidgetCatalogId::StatusBar => Some(KNOBS_STATUS_BAR),
        WidgetCatalogId::ShortcutBar => Some(KNOBS_SHORTCUT_BAR),
        WidgetCatalogId::ShortcutHint => Some(KNOBS_SHORTCUT_HINT),
        WidgetCatalogId::ShortcutManager => Some(KNOBS_SHORTCUT_MANAGER),
        WidgetCatalogId::AppBarElementContainer => Some(KNOBS_APP_BAR_CONTAINER),
        WidgetCatalogId::SplitMenuFlyoutItem => Some(KNOBS_SPLIT_MENU_ITEM),
        WidgetCatalogId::TabbedCommandBar => Some(KNOBS_TABBED_COMMAND_BAR),
        _ => None,
    }
}

/// 返回该分类下各组件的真实 API 示例代码；未覆盖时返回 `None` 走默认回退。
#[must_use]
pub const fn code_for(id: WidgetCatalogId) -> Option<&'static str> {
    match id {
        WidgetCatalogId::MenuBar => Some(
            "let desc = MenuBarDesc::new(bar_rect, vec![MenuBarItem::new(1, \"File\"), MenuBarItem::new(2, \"Edit\"), MenuBarItem::new(3, \"View\")]);\n\
             let bg = emit_menubar(&desc, MenuBarTokens::standard());\n\
             let anchor = desc.popup_anchor(0, &widths);\n\
             let popup = MenuDesc::new(Rect::new(anchor.x, anchor.y + 4.0, 224.0, 180.0), file_items);\n\
             let (menu_out, _overlay) = emit_menu_with_text_ctx(popup_node, popup_node, &popup, &menu_state, ctrl, &phases, 13.0, &mut text_ctx);",
        ),
        WidgetCatalogId::MenuFlyout => Some(
            "let desc = MenuDesc::new(rect, vec![\n\
                 MenuItem::action(\"Open File...\").with_shortcut(\"Ctrl+O\"),\n\
                 MenuItem::action(\"Save\").with_shortcut(\"Ctrl+S\").checked(true),\n\
                 MenuItem::separator(),\n\
                 MenuItem::action(\"Delete\").with_shortcut(\"Del\").danger(true),\n\
             ]);\n\
             let (out, _overlay) = emit_menu_with_text_ctx(node, node, &desc, &menu_state, ctrl, &row_phases, 13.0, &mut text_ctx);",
        ),
        WidgetCatalogId::ContextMenu => Some(
            "let mut ctx_menu = ContextMenuState::new();\n\
             ctx_menu.open_at(anchor, target_node, None);\n\
             let footer = MenuFooter::new()\n\
                 .with_shortcut_popover_title(\"Shortcuts\")\n\
                 .with_shortcuts(vec![ShortcutHintItem::new(\"Format Document\", \"Shift+Alt+F\")]);\n\
             let desc = MenuDesc::context_menu(rect, items).with_footer(footer);\n\
             let placed = ctx_menu.desc_at_auto_width(desc, 200.0, 260.0, viewport);\n\
             let (out, _overlay) = emit_menu_with_quick_actions_and_footer_text_ctx(\n\
                 node, node, &placed, &ctx_menu.menu, ctrl, &row_phases, &[], 13.0, &mut text_ctx, Some(&mut footer_popover),\n\
             );",
        ),
        WidgetCatalogId::CommandBar => Some(
            "let desc = ToolbarDesc::new(rect, vec![\n\
                 ToolbarItem::button(1, \"New\").with_width(68.0),\n\
                 ToolbarItem::button(2, \"Undo\").with_width(72.0),\n\
                 ToolbarItem::separator(),\n\
                 ToolbarItem::toggle(4, \"Grid\").with_width(68.0),\n\
             ]);\n\
             let layout = desc.layout();\n\
             let bar = emit_toolbar(&desc, ToolbarTokens::standard());\n\
             let item = emit_toolbar_item(&desc, &tb_state, 0, item_rect, ctrl, &quads, ToolbarTokens::standard());",
        ),
        WidgetCatalogId::CommandBarFlyout => Some(
            "let desc = CommandBarFlyoutDesc::new(rect).with_items(4);\n\
             let out = emit_command_bar_flyout(node, &desc, ctrl, &mut icon_glyphs);",
        ),
        WidgetCatalogId::AppBarButton => Some(
            "let desc = AppBarButtonDesc::new(rect, \"Add\");\n\
             let out = emit_app_bar_button(node, &desc, ctrl, &mut label_glyphs);",
        ),
        WidgetCatalogId::AppBarToggleButton => Some(
            "let desc = AppBarToggleButtonDesc::new(rect, \"Bold\", true);\n\
             let out = emit_app_bar_toggle_button(node, &desc, ctrl, &mut label_glyphs);",
        ),
        WidgetCatalogId::AppBarSeparator => Some(
            "let desc = AppBarSeparatorDesc::vertical(rect);\n\
             let out = emit_app_bar_separator(&desc);",
        ),
        WidgetCatalogId::CommandPalette => Some(
            "let desc = CommandPaletteDesc::new(rect);\n\
             let shell = emit_command_palette(&desc, &palette, CommandPaletteTokens::standard());\n\
             let row = emit_command_row_with_text_ctx(&desc, &palette, 0, ctrl, 13.0, CommandPaletteTokens::standard(), &mut text_ctx);",
        ),
        WidgetCatalogId::StatusBar => Some(
            "let desc = StatusBarDesc::new(rect, vec![\n\
                 StatusSegment::left(1, \"git: main\"),\n\
                 StatusSegment::right(2, \"Rust\"),\n\
                 StatusSegment::right(3, \"UTF-8\"),\n\
                 StatusSegment::right(4, \"Ln 42, Col 18\"),\n\
             ]);\n\
             let bar = emit_status_bar(&desc, ToolbarTokens::standard());\n\
             let seg = emit_status_segment(&desc, seg_rect, &desc.segments[0], &quads, ToolbarTokens::standard());",
        ),
        WidgetCatalogId::ShortcutBar => Some(
            "let desc = ShortcutBarDesc::new(rect, entries).with_dialect(KeyDisplayDialect::Windows).with_viewport(viewport);\n\
             let out = emit_shortcut_bar_with_state(node, &desc, ctrl, &sb_state, Some(&mut text_ctx));",
        ),
        WidgetCatalogId::ShortcutHint => Some(
            "let desc = ShortcutHintDesc::parse(rect, \"Ctrl+Shift+P / Alt+Enter\")?\n\
                 .with_dialect(KeyDisplayDialect::Windows).with_size(KbdSize::Sm);\n\
             let out = emit_shortcut_hint(node, &desc, ctrl, Some(&mut text_ctx));",
        ),
        WidgetCatalogId::ShortcutManager => Some(
            "let desc = ShortcutManagerDesc::new(rect).with_dialect(KeyDisplayDialect::Windows);\n\
             let out = emit_shortcut_manager(node, &desc, &mgr_state, &registry, &overrides, ctrl, &mut text_ctx);",
        ),
        WidgetCatalogId::AppBarElementContainer => Some(
            "let desc = AppBarElementContainerDesc::new(rect, \"Status: Ready\");\n\
             let out = emit_app_bar_element_container_with_shaper(node, &desc, ctrl, shape_fn);",
        ),
        WidgetCatalogId::SplitMenuFlyoutItem => Some(
            "let desc = SplitMenuFlyoutItemDesc::new(rect, \"Export\").with_shortcut_str(\"Ctrl+Shift+E\");\n\
             let out = emit_split_menu_flyout_item_with_shaper(node, &desc, ctrl, shape_fn);",
        ),
        WidgetCatalogId::TabbedCommandBar => Some(
            "let desc = TabbedCommandBarDesc::new(rect, tabs).with_selected_index(0);\n\
             let out = emit_tabbed_command_bar_with_shaper(node, &desc, ctrl, shape_fn);",
        ),
        _ => None,
    }
}

/// 渲染该分类下组件的真实交互舞台；已处理返回 `true`，否则返回 `false` 走默认回退。
pub fn render(ctx: &mut DemoCtx<'_, '_>, id: WidgetCatalogId) -> bool {
    if !matches!(
        id,
        WidgetCatalogId::MenuBar
            | WidgetCatalogId::MenuFlyout
            | WidgetCatalogId::ContextMenu
            | WidgetCatalogId::CommandBar
            | WidgetCatalogId::CommandBarFlyout
            | WidgetCatalogId::AppBarButton
            | WidgetCatalogId::AppBarToggleButton
            | WidgetCatalogId::AppBarSeparator
            | WidgetCatalogId::CommandPalette
            | WidgetCatalogId::StatusBar
            | WidgetCatalogId::ShortcutBar
            | WidgetCatalogId::ShortcutHint
            | WidgetCatalogId::ShortcutManager
            | WidgetCatalogId::AppBarElementContainer
            | WidgetCatalogId::SplitMenuFlyoutItem
            | WidgetCatalogId::TabbedCommandBar
    ) {
        return false;
    }

    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let checked = ctx.state.sandbox.get_toggle(id);
    // 仅真正动作按钮展示点击反馈，切换按钮展示真实开关状态，其余控件仅显示模块名。
    let title_text = match id {
        WidgetCatalogId::AppBarButton => {
            let clicks = ctx.state.sandbox.get_clicks(id);
            if clicks > 0 {
                format!(
                    "{} • {} {}",
                    id.module_name(),
                    clicks,
                    ctx.state.locale.demo_pick("clicks", "次点击")
                )
            } else {
                id.module_name().to_owned()
            }
        }
        WidgetCatalogId::AppBarToggleButton => {
            let is_checked = ctx.knob_on(1) != checked;
            format!(
                "{} • Bold: {}",
                id.module_name(),
                if is_checked { "On" } else { "Off" }
            )
        }
        _ => id.module_name().to_owned(),
    };

    ctx.canvas.text(
        &title_text,
        Rect::new(
            rect.origin.x + 16.0,
            rect.origin.y + 12.0,
            rect.size.x - 32.0,
            18.0,
        ),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Top,
    );

    let stage = Rect::new(
        rect.origin.x + 20.0,
        rect.origin.y + 42.0,
        (rect.size.x - 40.0).max(40.0),
        (rect.size.y - 66.0).max(40.0),
    );
    ctx.state.sandbox.set_stage_rect(id, stage);

    let node = ctx.part(1);
    let selected_idx = ctx.state.sandbox.get_selected(id);
    let base_state = ctx.canvas.control_state(node, false, false);

    match id {
        WidgetCatalogId::MenuBar => {
            render_menu_bar(ctx, id, node, stage, base_state);
        }
        WidgetCatalogId::MenuFlyout => {
            render_menu_flyout(ctx, id, node, stage, base_state);
        }
        WidgetCatalogId::ContextMenu => {
            render_context_menu(ctx, id, node, stage, base_state, selected_idx);
        }
        WidgetCatalogId::CommandBar => {
            render_command_bar(ctx, id, node, stage, base_state);
        }
        WidgetCatalogId::CommandBarFlyout => {
            render_command_bar_flyout(ctx, id, node, stage, base_state);
        }
        WidgetCatalogId::AppBarButton => {
            render_app_bar_button(ctx, id, node, stage, base_state);
        }
        WidgetCatalogId::AppBarToggleButton => {
            render_app_bar_toggle_button(ctx, id, node, stage, base_state, checked);
        }
        WidgetCatalogId::AppBarSeparator => {
            render_app_bar_separator(ctx, id, node, stage);
        }
        WidgetCatalogId::CommandPalette => {
            render_command_palette(ctx, id, node, stage, base_state);
        }
        WidgetCatalogId::StatusBar => {
            render_status_bar(ctx, id, node, stage);
        }
        WidgetCatalogId::ShortcutBar => {
            render_shortcut_bar(ctx, id, node, stage, base_state);
        }
        WidgetCatalogId::ShortcutHint => {
            render_shortcut_hint(ctx, id, node, stage, base_state);
        }
        WidgetCatalogId::ShortcutManager => {
            render_shortcut_manager(ctx, id, node, stage, base_state);
        }
        WidgetCatalogId::AppBarElementContainer => {
            render_app_bar_element_container(ctx, id, node, stage, base_state);
        }
        WidgetCatalogId::SplitMenuFlyoutItem => {
            render_split_menu_flyout_item(ctx, id, node, stage, base_state);
        }
        WidgetCatalogId::TabbedCommandBar => {
            render_tabbed_command_bar(ctx, id, node, stage, base_state);
        }
        _ => return false,
    }

    true
}

fn render_menu_bar(
    ctx: &mut DemoCtx<'_, '_>,
    id: WidgetCatalogId,
    node: u64,
    stage: Rect,
    base_state: ControlState,
) {
    let disabled = ctx.knob_on(0);
    let open_knob = knob_usize(ctx, 1);
    let item_padding = ctx.knob(2).clamp(6.0, 20.0);

    let labels = ["File", "Edit", "View"];
    let mut desc = MenuBarDesc::new(
        Rect::new(stage.origin.x, stage.origin.y, stage.size.x, MENUBAR_HEIGHT),
        vec![
            MenuBarItem::new(1, "File"),
            MenuBarItem::new(2, "Edit"),
            MenuBarItem::new(3, "View"),
        ],
    );
    desc.item_padding = item_padding;

    let mut mb_state = MenuBarState::new();
    let open_target = if !disabled && open_knob > 0 {
        Some((open_knob - 1).min(labels.len() - 1))
    } else {
        None
    };
    if let Some(idx) = open_target {
        mb_state.open(idx);
    }

    let widths: Vec<f32> = labels
        .iter()
        .enumerate()
        .map(|(i, _)| desc.item_width(i, None))
        .collect();
    let rects = desc.layout(&widths);
    let tokens = MenuBarTokens::standard();
    let mut out = emit_menubar(&desc, tokens);

    for (idx, (item_r, _)) in rects.iter().enumerate() {
        let item_node = ctx.part(10 + idx as u16);
        let item_state = ctx.canvas.control_state(
            item_node,
            disabled || base_state.disabled,
            open_target == Some(idx),
        );
        let (quads, _) =
            ctx.canvas
                .layout_text(labels[idx], *item_r, 13.0, AlignX::Center, AlignY::Center);
        let item_out =
            emit_menubar_item(&desc, &mb_state, idx, *item_r, item_state, &quads, tokens);
        if let Some(mut hit) = item_out.hit.clone() {
            hit.node = item_node;
            out.sub_hits.push(hit);
        }
        if let Some(a11y) = item_out.a11y.clone() {
            out.sub_a11y.push((item_node, a11y));
        }
        out.append_child_primitives(item_out);
    }

    // 当某个顶层菜单展开时，在其锚点下方渲染对应的真实下拉菜单浮层。
    if let Some(open_idx) = open_target {
        let popup_items = match open_idx {
            0 => vec![
                MenuItem::action("New File")
                    .with_shortcut("Ctrl+N")
                    .with_widget_icon(WidgetIcon::fluent(FluentIcon::Plus)),
                MenuItem::action("Open File...")
                    .with_shortcut("Ctrl+O")
                    .with_widget_icon(WidgetIcon::fluent(FluentIcon::Layers)),
                MenuItem::action("Save").with_shortcut("Ctrl+S"),
                MenuItem::separator(),
                MenuItem::action("Export").with_shortcut("Ctrl+Shift+E"),
                MenuItem::action("Exit").with_shortcut("Alt+F4"),
            ],
            1 => vec![
                MenuItem::action("Undo")
                    .with_shortcut("Ctrl+Z")
                    .with_widget_icon(WidgetIcon::fluent(FluentIcon::Undo)),
                MenuItem::action("Redo")
                    .with_shortcut("Ctrl+Y")
                    .with_widget_icon(WidgetIcon::fluent(FluentIcon::Redo)),
                MenuItem::separator(),
                MenuItem::action("Cut").with_shortcut("Ctrl+X"),
                MenuItem::action("Copy").with_shortcut("Ctrl+C"),
                MenuItem::action("Paste").with_shortcut("Ctrl+V"),
            ],
            _ => vec![
                MenuItem::action("Command Palette...")
                    .with_shortcut("Ctrl+Shift+P")
                    .with_widget_icon(WidgetIcon::fluent(FluentIcon::Search)),
                MenuItem::separator(),
                MenuItem::action("Show Sidebar")
                    .with_shortcut("Ctrl+B")
                    .checked(true),
                MenuItem::action("Toggle Terminal")
                    .with_shortcut("Ctrl+`")
                    .with_widget_icon(WidgetIcon::fluent(FluentIcon::Terminal)),
                MenuItem::action("Zoom In").with_shortcut("Ctrl+="),
            ],
        };

        let anchor = desc.popup_anchor(open_idx, &widths);
        let popup_w = 236.0_f32.min(stage.size.x.max(160.0));
        let popup_x = anchor.x.min((stage.max().x - popup_w).max(stage.origin.x));
        let popup_y = anchor.y + 4.0;
        let avail_h = (stage.max().y - popup_y).max(40.0);

        let mut popup_desc =
            MenuDesc::new(Rect::new(popup_x, popup_y, popup_w, avail_h), popup_items);
        popup_desc.rect.size.y = popup_desc.content_height().min(avail_h);

        let mut popup_state = MenuState::new();
        popup_state.highlighted = Some(0);
        let popup_node = ctx.part(40);
        let popup_ctrl = ControlState {
            disabled: disabled || base_state.disabled,
            ..ControlState::default()
        };
        let row_phases: Vec<PointerPhase> = (0..popup_desc.items.len())
            .map(|i| row_pointer_phase(ctx, menu_item_node(popup_node, i), popup_ctrl.disabled))
            .collect();

        let mut text_ctx = ctx.canvas.text_ctx(1);
        let (mut popup_out, _) = emit_menu_with_text_ctx(
            popup_node,
            popup_node,
            &popup_desc,
            &popup_state,
            popup_ctrl,
            &row_phases,
            13.0,
            &mut text_ctx,
        );
        popup_out.flatten_overlays_for_preview();
        out.sub_hits.extend(popup_out.sub_hits.drain(..));
        out.sub_a11y.extend(popup_out.sub_a11y.drain(..));
        out.append_child_primitives(popup_out);
    }

    ctx.canvas.widget_output(id, node, &out);
}

fn render_menu_flyout(
    ctx: &mut DemoCtx<'_, '_>,
    id: WidgetCatalogId,
    node: u64,
    stage: Rect,
    base_state: ControlState,
) {
    let disabled = ctx.knob_on(0);
    let highlight_choice = knob_usize(ctx, 1);
    let show_icons = ctx.knob_on(2);

    let mut open_item = MenuItem::action("Open File...").with_shortcut("Ctrl+O");
    let mut save_item = MenuItem::action("Save").with_shortcut("Ctrl+S");
    let mut rename_item = MenuItem::action("Rename").with_shortcut("F2");
    let mut share_item = MenuItem::action("Share Link").with_shortcut("Ctrl+Shift+L");
    let mut delete_item = MenuItem::action("Delete").with_shortcut("Del").danger(true);
    if show_icons {
        open_item = open_item.with_widget_icon(WidgetIcon::fluent(FluentIcon::Layers));
        save_item = save_item.checked(true);
        rename_item = rename_item.with_widget_icon(WidgetIcon::fluent(FluentIcon::Code));
        share_item = share_item.with_widget_icon(WidgetIcon::fluent(FluentIcon::Play));
        delete_item = delete_item.with_widget_icon(WidgetIcon::fluent(FluentIcon::Close));
    }

    let items = vec![
        open_item,
        save_item,
        rename_item,
        MenuItem::separator(),
        share_item,
        delete_item,
    ];
    let menu_w = stage.size.x.min(264.0);
    let mut desc = MenuDesc::new(
        Rect::new(stage.origin.x, stage.origin.y, menu_w, stage.size.y),
        items,
    );
    desc.rect.size.y = desc.content_height().min(stage.size.y);

    let mut menu_state = MenuState::new();
    menu_state.highlighted = Some(match highlight_choice {
        0 => 0,
        1 => 1,
        2 => 2,
        _ => 5,
    });

    let control = ControlState {
        disabled: disabled || base_state.disabled,
        ..base_state
    };
    let row_phases: Vec<PointerPhase> = (0..desc.items.len())
        .map(|idx| row_pointer_phase(ctx, menu_item_node(node, idx), control.disabled))
        .collect();

    let mut text_ctx = ctx.canvas.text_ctx(1);
    let (mut out, _) = emit_menu_with_text_ctx(
        node,
        node,
        &desc,
        &menu_state,
        control,
        &row_phases,
        13.0,
        &mut text_ctx,
    );
    out.flatten_overlays_for_preview();
    ctx.canvas.widget_output(id, node, &out);
}

fn render_context_menu(
    ctx: &mut DemoCtx<'_, '_>,
    id: WidgetCatalogId,
    node: u64,
    stage: Rect,
    base_state: ControlState,
    selected_idx: usize,
) {
    let disabled = ctx.knob_on(0);
    let density = knob_usize(ctx, 1);
    let anchor_corner = knob_usize(ctx, 2);
    let show_footer = ctx.knob_on(3);
    let popover_knob_open = ctx.knob_on(4);

    let items = vec![
        MenuItem::action("Cut").with_shortcut("Ctrl+X"),
        MenuItem::action("Copy").with_shortcut("Ctrl+C"),
        MenuItem::action("Paste").with_shortcut("Ctrl+V"),
        MenuItem::separator(),
        MenuItem::action("Format Document").with_shortcut("Shift+Alt+F"),
        MenuItem::action("Inspect Element").with_shortcut("F12"),
    ];
    let base_rect = Rect::new(stage.origin.x, stage.origin.y, 240.0, 0.0);
    let mut raw_desc = if density == 0 {
        MenuDesc::new(base_rect, items)
    } else {
        MenuDesc::context_menu(base_rect, items)
    };
    if show_footer {
        raw_desc = raw_desc.with_footer(
            MenuFooter::new()
                .with_shortcut_popover_title("Context Menu Shortcuts")
                .with_shortcut_popover_description(
                    "Hover the keyboard icon to inspect available shortcuts without closing the menu.",
                )
                .with_shortcuts(vec![
                    ShortcutHintItem::new("Format document", "Shift+Alt+F"),
                    ShortcutHintItem::new("Quick copy", "Ctrl+C"),
                    ShortcutHintItem::new("Inspect element", "F12"),
                ]),
        );
    }

    let anchor = if anchor_corner == 0 {
        Vec2::new(stage.origin.x + 10.0, stage.origin.y + 10.0)
    } else {
        Vec2::new(stage.max().x - 10.0, stage.max().y - 10.0)
    };

    let mut context = ContextMenuState::new();
    context.open_at(anchor, node, None);
    let selectable_rows = [0usize, 1, 2, 4, 5];
    let highlighted = selectable_rows
        .get(selected_idx)
        .copied()
        .unwrap_or(selectable_rows[0]);
    context.menu.highlighted = Some(highlighted);

    let placed = context.desc_at_auto_width(raw_desc, 200.0, 268.0, stage);
    let control = ControlState {
        disabled: disabled || base_state.disabled,
        ..base_state
    };
    let row_phases: Vec<PointerPhase> = (0..placed.items.len())
        .map(|idx| row_pointer_phase(ctx, menu_item_node(node, idx), control.disabled))
        .collect();

    let kb_hovered = ctx.canvas.hovered(menu_footer_keyboard_node(node))
        || ctx.canvas.hovered(menu_footer_shortcut_popover_key(node));
    let mut footer_popover = NestedHoverPopoverState::new();
    footer_popover.open = show_footer && !control.disabled && (popover_knob_open || kb_hovered);

    let mut text_ctx = ctx.canvas.text_ctx(1);
    let (out, _) = emit_menu_with_quick_actions_and_footer_text_ctx(
        node,
        node,
        &placed,
        &context.menu,
        control,
        &row_phases,
        &[],
        13.0,
        &mut text_ctx,
        show_footer.then_some(&mut footer_popover),
    );
    ctx.canvas.widget_output(id, node, &out);
}

fn render_command_bar(
    ctx: &mut DemoCtx<'_, '_>,
    id: WidgetCatalogId,
    node: u64,
    stage: Rect,
    base_state: ControlState,
) {
    let disabled = ctx.knob_on(0);
    let overflow_open = ctx.knob_on(1);
    let bar_w = ctx.knob(2).clamp(180.0, 520.0).min(stage.size.x);
    let grid_active = ctx.knob_on(3);

    let bar_r = Rect::new(stage.origin.x, stage.origin.y, bar_w, TOOLBAR_HEIGHT);
    let desc = ToolbarDesc::new(
        bar_r,
        vec![
            ToolbarItem::button(1, "New").with_width(68.0),
            ToolbarItem::button(2, "Undo").with_width(72.0),
            ToolbarItem::button(3, "Redo").with_width(72.0),
            ToolbarItem::separator(),
            ToolbarItem::toggle(4, "Grid").with_width(68.0),
            ToolbarItem::button(5, "Run").with_width(66.0),
            ToolbarItem::button(6, "Share").with_width(74.0),
        ],
    );
    let item_icons: [Option<FluentIcon>; 7] = [
        Some(FluentIcon::Plus),
        Some(FluentIcon::Undo),
        Some(FluentIcon::Redo),
        None,
        Some(FluentIcon::Grid),
        Some(FluentIcon::Play),
        Some(FluentIcon::Layers),
    ];

    let mut tb_state = ToolbarState::new();
    if grid_active {
        tb_state.toggle(4);
    }
    tb_state.overflow_open = overflow_open && !disabled;

    let layout = desc.layout();
    let tokens = ToolbarTokens::standard();
    let mut out = emit_toolbar(&desc, tokens);

    for (idx, rect_opt) in layout.rects.iter().enumerate() {
        let Some(item_r) = rect_opt else {
            continue;
        };
        let Some(item) = desc.items.get(idx) else {
            continue;
        };
        let item_node = ctx.part(10 + idx as u16);
        let is_on = tb_state.is_on(item.id);
        let item_state =
            ctx.canvas
                .control_state(item_node, disabled || base_state.disabled, is_on);
        let icon = item_icons.get(idx).copied().flatten();
        let (quads, _) = if item.kind == ToolbarItemKind::Separator {
            (Vec::new(), Rect::ZERO)
        } else {
            let text_left = if icon.is_some() { 26.0 } else { 8.0 };
            let text_r = Rect::new(
                item_r.origin.x + text_left,
                item_r.origin.y,
                (item_r.size.x - text_left - 6.0).max(0.0),
                item_r.size.y,
            );
            ctx.canvas
                .layout_text(&item.label, text_r, 12.0, AlignX::Start, AlignY::Center)
        };
        let mut item_out =
            emit_toolbar_item(&desc, &tb_state, idx, *item_r, item_state, &quads, tokens);
        if let Some(fluent_icon) = icon {
            let icon_color = if disabled || base_state.disabled {
                Token::TEXT_DISABLED
            } else if is_on {
                tokens.icon_on
            } else {
                tokens.icon
            };
            let icon_r = Rect::new(
                item_r.origin.x + 8.0,
                item_r.origin.y + (item_r.size.y - 14.0).max(0.0) * 0.5,
                14.0,
                14.0,
            );
            item_out.icons.push(IconDrawCommand::centered(
                IconSource::fluent(fluent_icon),
                icon_r,
                14.0,
                IconRenderOptions::new(icon_color).with_z(desc.z.saturating_add(1)),
            ));
        }
        if let Some(mut hit) = item_out.hit.clone() {
            hit.node = item_node;
            out.sub_hits.push(hit);
        }
        if let Some(a11y) = item_out.a11y.clone() {
            out.sub_a11y.push((item_node, a11y));
        }
        out.append_child_primitives(item_out);
    }

    if let Some(overflow_r) = layout.overflow {
        let ov_node = ctx.part(50);
        let ov_state = ctx.canvas.control_state(
            ov_node,
            disabled || base_state.disabled,
            tb_state.overflow_open,
        );
        let ov_out = emit_toolbar_overflow(ov_node, overflow_r, ov_state, tokens, desc.z);
        if let Some(mut hit) = ov_out.hit.clone() {
            hit.node = ov_node;
            out.sub_hits.push(hit);
        }
        if let Some(a11y) = ov_out.a11y.clone() {
            out.sub_a11y.push((ov_node, a11y));
        }
        out.append_child_primitives(ov_out);
    }

    if tb_state.overflow_open {
        let mut menu_out = emit_toolbar_overflow_menu(&desc, &layout, &tb_state, tokens);
        // 溢出菜单底层只绘制行底板，此处为每条溢出命令补齐真实文字标签。
        if let (Some(overlay), Some(menu)) = (
            menu_out.overlays.first_mut(),
            layout.overflow_menu_layout(&desc),
        ) {
            for entry in &menu.item_rects {
                let Some(item) = desc.items.get(entry.index) else {
                    continue;
                };
                let label_r = Rect::new(
                    entry.rect.origin.x + 10.0,
                    entry.rect.origin.y,
                    (entry.rect.size.x - 20.0).max(0.0),
                    entry.rect.size.y,
                );
                let (quads, _) = ctx.canvas.layout_text(
                    &item.label,
                    label_r,
                    12.5,
                    AlignX::Start,
                    AlignY::Center,
                );
                unbound_widgets::primitive::glyphs(
                    &quads,
                    tokens.text,
                    2,
                    &mut overlay.primitives,
                    &mut overlay.payloads,
                );
            }
        }
        out.overlays.extend(menu_out.overlays);
    }
    out.flatten_overlays_for_preview();
    ctx.canvas.widget_output(id, node, &out);
}

fn render_command_bar_flyout(
    ctx: &mut DemoCtx<'_, '_>,
    id: WidgetCatalogId,
    node: u64,
    stage: Rect,
    base_state: ControlState,
) {
    let disabled = ctx.knob_on(0);
    let item_count = knob_usize(ctx, 1).clamp(1, 5);
    let show_more = ctx.knob_on(2);

    // 紧凑包裹当前启用的操作项与可选溢出按钮，避免工具条右侧出现多余空白。
    let ideal_w = item_count as f32 * 34.0 + if show_more { 48.0 } else { 10.0 };
    let cb_w = ideal_w.clamp(80.0, stage.size.x.min(280.0));
    let cb_r = Rect::new(stage.origin.x + 8.0, stage.origin.y + 8.0, cb_w, 44.0);
    let mut desc = CommandBarFlyoutDesc::new(cb_r)
        .with_items(item_count)
        .disabled(disabled || base_state.disabled);
    if !show_more {
        desc = desc.without_more();
    }

    let marks = ["B", "I", "U", "S", "</>"];
    let mut glyphs = Vec::new();
    for (index, mark) in marks.iter().take(item_count).enumerate() {
        let item_r = desc.item_rect(index);
        if item_r.width() > 0.0 {
            let font_size = if mark.len() > 1 { 10.0 } else { 12.5 };
            let (q, _) =
                ctx.canvas
                    .layout_text(mark, item_r, font_size, AlignX::Center, AlignY::Center);
            glyphs.extend(q);
        }
    }
    if show_more {
        let (q, _) = ctx.canvas.layout_text(
            "...",
            desc.more_rect(),
            12.0,
            AlignX::Center,
            AlignY::Center,
        );
        glyphs.extend(q);
    }

    let active_idx = ctx.state.sandbox.get_selected(id) % item_count;
    let expanded = ctx.state.sandbox.get_toggle(id);
    let clicks = ctx.state.sandbox.get_clicks(id);
    let control = ControlState {
        disabled: disabled || base_state.disabled,
        selected: expanded,
        ..base_state
    };
    let mut out = emit_command_bar_flyout(node, &desc, control, &mut glyphs);
    for index in 0..item_count {
        let item_r = desc.item_rect(index);
        if item_r.width() > 0.0 {
            if clicks > 0 && index == active_idx {
                out.primitives.push(unbound_widgets::primitive::surface(
                    item_r,
                    4.0,
                    Token::PRIMARY_SOFT,
                    desc.z + 1,
                ));
            }
            out.sub_hits.push(HitRegion::new(
                ctx.part(10 + index as u16),
                HitLayer::Flow,
                0,
                item_r,
            ));
        }
    }
    if show_more {
        out.sub_hits.push(HitRegion::new(
            ctx.part(20),
            HitLayer::Flow,
            0,
            desc.more_rect(),
        ));
    }
    let action_names = ["Bold", "Italic", "Underline", "Strike", "Code"];
    let status_text = if clicks > 0 || expanded {
        format!(
            "Action: {} · {} (×{})",
            action_names[active_idx],
            if expanded { "Overflow Open" } else { "Compact" },
            clicks
        )
    } else {
        "Click an action or '...' to toggle overflow".to_owned()
    };
    let status_r = Rect::new(
        cb_r.origin.x,
        cb_r.max().y + 10.0,
        (stage.size.x - 16.0).max(120.0),
        20.0,
    );
    if status_r.max().y <= stage.max().y {
        let (sq, _) =
            ctx.canvas
                .layout_text(&status_text, status_r, 11.5, AlignX::Start, AlignY::Center);
        unbound_widgets::primitive::glyphs(
            &sq,
            if expanded {
                Token::PRIMARY
            } else {
                Token::TEXT_SECONDARY
            },
            desc.z + 2,
            &mut out.primitives,
            &mut out.payloads,
        );
    }
    ctx.canvas.widget_output(id, node, &out);
}

fn render_app_bar_button(
    ctx: &mut DemoCtx<'_, '_>,
    id: WidgetCatalogId,
    node: u64,
    stage: Rect,
    base_state: ControlState,
) {
    let disabled = ctx.knob_on(0);
    let action_idx = knob_usize(ctx, 1);
    let radius = ctx.knob(2).clamp(0.0, 8.0);

    let (icon, label) = match action_idx {
        1 => (FluentIcon::Play, "Run"),
        2 => (FluentIcon::Undo, "Undo"),
        3 => (FluentIcon::Search, "Search"),
        _ => (FluentIcon::Plus, "Add"),
    };

    let ab_r = Rect::new(
        stage.origin.x + 16.0,
        stage.origin.y + 12.0,
        APP_BAR_ITEM_SIZE,
        APP_BAR_ITEM_SIZE,
    );
    let mut desc = AppBarButtonDesc::new(ab_r, label).disabled(disabled || base_state.disabled);
    desc.radius = radius;

    let mut glyphs = Vec::new();
    let control = ControlState {
        disabled: disabled || base_state.disabled,
        ..base_state
    };
    let mut out = emit_app_bar_button(node, &desc, control, &mut glyphs);
    let icon_color = if disabled || base_state.disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let icon_r = Rect::new(
        ab_r.origin.x + (ab_r.size.x - 16.0) * 0.5,
        ab_r.origin.y + (ab_r.size.y - 16.0) * 0.5,
        16.0,
        16.0,
    );
    out.icons.push(IconDrawCommand::centered(
        IconSource::fluent(icon),
        icon_r,
        16.0,
        IconRenderOptions::new(icon_color).with_z(desc.z.saturating_add(1)),
    ));
    ctx.canvas.widget_output(id, node, &out);

    let palette = *ctx.canvas.palette;
    ctx.canvas.text(
        label,
        Rect::new(
            ab_r.origin.x - 12.0,
            ab_r.max().y + 6.0,
            ab_r.size.x + 24.0,
            16.0,
        ),
        12.0,
        palette.text_muted,
        AlignX::Center,
        AlignY::Top,
    );
}

fn render_app_bar_toggle_button(
    ctx: &mut DemoCtx<'_, '_>,
    id: WidgetCatalogId,
    node: u64,
    stage: Rect,
    base_state: ControlState,
    sandbox_toggled: bool,
) {
    let disabled = ctx.knob_on(0);
    let is_checked = ctx.knob_on(1) != sandbox_toggled;
    let radius = ctx.knob(2).clamp(0.0, 8.0);

    let at_r = Rect::new(
        stage.origin.x + 16.0,
        stage.origin.y + 12.0,
        APP_BAR_ITEM_SIZE,
        APP_BAR_ITEM_SIZE,
    );
    let mut desc = AppBarToggleButtonDesc::new(at_r, "Bold", is_checked)
        .disabled(disabled || base_state.disabled);
    desc.radius = radius;

    let (mut glyphs, _) = ctx
        .canvas
        .layout_text("B", at_r, 14.0, AlignX::Center, AlignY::Center);
    let control = ControlState {
        disabled: disabled || base_state.disabled,
        selected: is_checked,
        ..base_state
    };
    let out = emit_app_bar_toggle_button(node, &desc, control, &mut glyphs);
    ctx.canvas.widget_output(id, node, &out);

    let palette = *ctx.canvas.palette;
    ctx.canvas.text(
        "Bold",
        Rect::new(
            at_r.origin.x - 12.0,
            at_r.max().y + 6.0,
            at_r.size.x + 24.0,
            16.0,
        ),
        12.0,
        palette.text_muted,
        AlignX::Center,
        AlignY::Top,
    );
}

fn render_app_bar_separator(
    ctx: &mut DemoCtx<'_, '_>,
    id: WidgetCatalogId,
    node: u64,
    stage: Rect,
) {
    let height = ctx.knob(0).clamp(16.0, 48.0).min(stage.size.y);
    let slot_w = ctx.knob(1).clamp(5.0, 21.0);
    let row_y = stage.origin.y + 12.0;
    let btn_y = row_y + (height - APP_BAR_ITEM_SIZE).max(0.0) * 0.5;

    // 两侧放置命令栏按钮上下文，直观呈现 AppBarSeparator 的分组视觉与间距变化。
    let left_r = Rect::new(
        stage.origin.x + 12.0,
        btn_y,
        APP_BAR_ITEM_SIZE,
        APP_BAR_ITEM_SIZE,
    );
    let sep_r = Rect::new(left_r.max().x + 4.0, row_y, slot_w, height);
    let right_r = Rect::new(
        sep_r.max().x + 4.0,
        btn_y,
        APP_BAR_ITEM_SIZE,
        APP_BAR_ITEM_SIZE,
    );

    let left_desc = AppBarButtonDesc::new(left_r, "Undo");
    let right_desc = AppBarButtonDesc::new(right_r, "Layers");
    let mut empty_glyphs = Vec::new();
    let mut left_out = emit_app_bar_button(
        ctx.part(20),
        &left_desc,
        ControlState::default(),
        &mut empty_glyphs,
    );
    left_out.icons.push(IconDrawCommand::centered(
        IconSource::fluent(FluentIcon::Undo),
        Rect::new(left_r.origin.x + 8.0, left_r.origin.y + 8.0, 16.0, 16.0),
        16.0,
        IconRenderOptions::new(Token::TEXT_SECONDARY).with_z(left_desc.z.saturating_add(1)),
    ));
    let mut right_out = emit_app_bar_button(
        ctx.part(21),
        &right_desc,
        ControlState::default(),
        &mut empty_glyphs,
    );
    right_out.icons.push(IconDrawCommand::centered(
        IconSource::fluent(FluentIcon::Layers),
        Rect::new(right_r.origin.x + 8.0, right_r.origin.y + 8.0, 16.0, 16.0),
        16.0,
        IconRenderOptions::new(Token::TEXT_SECONDARY).with_z(right_desc.z.saturating_add(1)),
    ));

    let desc = AppBarSeparatorDesc::vertical(sep_r);
    let mut out = emit_app_bar_separator(&desc);
    out.append_child_primitives(left_out);
    out.append_child_primitives(right_out);
    ctx.canvas.widget_output(id, node, &out);
}

fn render_command_palette(
    ctx: &mut DemoCtx<'_, '_>,
    id: WidgetCatalogId,
    node: u64,
    stage: Rect,
    base_state: ControlState,
) {
    let is_open = ctx
        .state
        .sandbox
        .toggles
        .get(&(id as u8))
        .copied()
        .unwrap_or_else(|| ctx.knob_on(0));
    let filter_idx = knob_usize(ctx, 1);
    let max_rows = knob_usize(ctx, 2).clamp(2, 6);
    let cmd_titles = [
        "Open File...",
        "Save Workspace",
        "Format Document",
        "Rebuild Workspace",
        "Run Test Suite",
        "Toggle Sidebar",
        "Toggle Terminal",
        "Git: Commit Staged",
    ];

    let mut palette = CommandPaletteState::new(vec![
        Command::new(1, cmd_titles[0], "File").with_shortcut("Ctrl+O"),
        Command::new(2, cmd_titles[1], "File").with_shortcut("Ctrl+S"),
        Command::new(3, cmd_titles[2], "Edit").with_shortcut("Shift+Alt+F"),
        Command::new(4, cmd_titles[3], "Build").with_shortcut("Ctrl+Shift+B"),
        Command::new(5, cmd_titles[4], "Build").with_shortcut("Ctrl+Shift+T"),
        Command::new(6, cmd_titles[5], "View").with_shortcut("Ctrl+B"),
        Command::new(7, cmd_titles[6], "View").with_shortcut("Ctrl+`"),
        Command::new(8, cmd_titles[7], "Git").with_shortcut("Ctrl+Enter"),
    ]);
    if is_open {
        palette.open();
    }
    let query = match filter_idx {
        1 => "File",
        2 => "Build",
        3 => "View",
        _ => "",
    };
    if !query.is_empty() {
        palette.set_query(query);
    }

    let palette_w = stage.size.x.min(540.0);
    let mut probe_desc = CommandPaletteDesc::new(Rect::new(
        stage.origin.x,
        stage.origin.y,
        palette_w,
        stage.size.y,
    ));
    probe_desc.max_rows = max_rows;
    let visible = palette.visible_results(&probe_desc);

    let panel_h = if is_open {
        (COMMAND_INPUT + visible.len() as f32 * COMMAND_ROW + 8.0).min(stage.size.y)
    } else {
        COMMAND_INPUT
    };
    let mut desc = CommandPaletteDesc::new(Rect::new(
        stage.origin.x,
        stage.origin.y,
        palette_w,
        panel_h,
    ));
    desc.max_rows = max_rows;
    let exec_count = ctx.state.sandbox.get_clicks(id);
    palette.selected = if visible.is_empty() {
        0
    } else {
        ctx.state.sandbox.get_selected(id) % visible.len()
    };

    let tokens = CommandPaletteTokens::standard();
    let mut out = emit_command_palette(&desc, &palette, tokens);
    if out.hit.is_none() {
        out.hit = Some(HitRegion::new(node, HitLayer::Flow, 0, desc.rect));
    }

    let input_r = desc.input_rect();
    let last_run_title = visible
        .get(palette.selected)
        .and_then(|&idx| cmd_titles.get(idx))
        .copied()
        .unwrap_or(cmd_titles[0]);
    let last_run_display = format!("Last run: {last_run_title} (×{exec_count})");
    let input_text = if !palette.query().is_empty() {
        palette.query()
    } else if exec_count > 0 {
        last_run_display.as_str()
    } else {
        desc.placeholder.as_str()
    };
    let input_text_rect = Rect::new(
        input_r.origin.x + 12.0,
        input_r.origin.y,
        (input_r.size.x - 24.0).max(0.0),
        input_r.size.y,
    );
    let (input_quads, _) = ctx.canvas.layout_text(
        input_text,
        input_text_rect,
        13.0,
        AlignX::Start,
        AlignY::Center,
    );
    let input_color = if palette.query().is_empty() {
        tokens.hint
    } else {
        tokens.text
    };
    unbound_widgets::primitive::glyphs(
        &input_quads,
        input_color,
        desc.z + 1,
        &mut out.primitives,
        &mut out.payloads,
    );

    if is_open {
        let row_ctrls: Vec<_> = (0..visible.len())
            .map(|vis_idx| {
                let row_node = ctx.part(10 + vis_idx as u16);
                let ctrl = ctx.canvas.control_state(
                    row_node,
                    base_state.disabled,
                    vis_idx == palette.selected,
                );
                (row_node, ctrl)
            })
            .collect();
        let mut text_ctx = ctx.canvas.text_ctx(1);
        let shortcut_col_w = palette.shortcut_column_width(Some(&mut text_ctx));
        let aligned_shortcut_col_w = (shortcut_col_w > 0.0).then_some(shortcut_col_w);
        for (vis_idx, &(row_node, row_ctrl)) in row_ctrls.iter().enumerate() {
            let row_out = emit_command_row_with_text_ctx_aligned(
                &desc,
                &palette,
                vis_idx,
                row_ctrl,
                13.0,
                tokens,
                aligned_shortcut_col_w,
                &mut text_ctx,
            );
            if let Some(mut hit) = row_out.hit.clone() {
                hit.node = row_node;
                out.sub_hits.push(hit);
            }
            if let Some(a11y) = row_out.a11y.clone() {
                out.sub_a11y.push((row_node, a11y));
            }
            out.append_child_primitives(row_out);
        }
    }

    ctx.canvas.widget_output(id, node, &out);
}

fn render_status_bar(ctx: &mut DemoCtx<'_, '_>, id: WidgetCatalogId, node: u64, stage: Rect) {
    let padding = ctx.knob(0).clamp(4.0, 20.0);
    let show_right = ctx.knob_on(1);
    let show_diagnostics = ctx.knob_on(2);

    let mut segments = vec![StatusSegment::left(1, "git: main")];
    if show_diagnostics {
        segments.push(StatusSegment::left(2, "0 errors, 0 warnings"));
    }
    if show_right {
        // 右侧分段按从右向左顺序排布，视觉呈现为 `Ln 42, Col 18   UTF-8   Rust`。
        segments.push(StatusSegment::right(3, "Rust"));
        segments.push(StatusSegment::right(4, "UTF-8"));
        segments.push(StatusSegment::right(5, "Ln 42, Col 18"));
    }

    let bar_r = Rect::new(stage.origin.x, stage.origin.y + 12.0, stage.size.x, 28.0);
    let mut desc = StatusBarDesc::new(bar_r, segments);
    desc.padding = padding;

    let tokens = ToolbarTokens::standard();
    let mut out = emit_status_bar(&desc, tokens);
    let widths = desc.widths();
    let rects = desc.layout(&widths);

    for (idx, seg_r_opt) in rects.into_iter().enumerate() {
        let Some(seg_r) = seg_r_opt else {
            continue;
        };
        let Some(segment) = desc.segments.get(idx) else {
            continue;
        };
        let text_r = Rect::new(
            seg_r.origin.x + desc.padding,
            seg_r.origin.y,
            (seg_r.size.x - desc.padding * 2.0).max(0.0),
            seg_r.size.y,
        );
        let (quads, _) =
            ctx.canvas
                .layout_text(&segment.label, text_r, 11.5, AlignX::Start, AlignY::Center);
        let seg_out = emit_status_segment(&desc, seg_r, segment, &quads, tokens);
        if let Some(a11y) = seg_out.a11y.clone() {
            out.sub_a11y.push((ctx.part(10 + idx as u16), a11y));
        }
        out.append_child_primitives(seg_out);
    }

    ctx.canvas.widget_output(id, node, &out);
}

fn render_shortcut_bar(
    ctx: &mut DemoCtx<'_, '_>,
    id: WidgetCatalogId,
    node: u64,
    stage: Rect,
    base_state: ControlState,
) {
    let disabled = ctx.knob_on(0);
    let dialect = if knob_usize(ctx, 1) == 1 {
        KeyDisplayDialect::MacOs
    } else {
        KeyDisplayDialect::Windows
    };
    let bar_w = ctx.knob(2).clamp(160.0, 560.0).min(stage.size.x);
    let overflow_open = ctx.knob_on(3);

    let sb_r = Rect::new(stage.origin.x, stage.origin.y + 8.0, bar_w, 34.0);
    let entries = vec![
        ShortcutEntry::new("quick_open", "Quick Open", "Ctrl+P")
            .with_short_label("Open")
            .with_priority(0),
        ShortcutEntry::new("palette", "Commands", "Ctrl+Shift+P")
            .with_short_label("Palette")
            .with_priority(1),
        ShortcutEntry::new("save_all", "Save All", "Ctrl+Shift+S")
            .with_short_label("Save")
            .with_priority(2),
        ShortcutEntry::new("terminal", "Terminal", "Ctrl+`")
            .with_short_label("Term")
            .with_priority(3),
        ShortcutEntry::new("inspect", "DevTools", "F12")
            .with_short_label("Inspect")
            .with_priority(4),
    ];
    let desc = ShortcutBarDesc::new(sb_r, entries)
        .with_dialect(dialect)
        .with_viewport(stage);
    let sb_state = ShortcutBarState {
        overflow_open: overflow_open && !disabled,
        ..ShortcutBarState::default()
    };
    let control = ControlState {
        disabled: disabled || base_state.disabled,
        ..base_state
    };

    let mut text_ctx = ctx.canvas.text_ctx(1);
    let mut out =
        emit_shortcut_bar_with_state(node, &desc, control, &sb_state, Some(&mut text_ctx));
    out.flatten_overlays_for_preview();
    ctx.canvas.widget_output(id, node, &out);
}

fn render_shortcut_hint(
    ctx: &mut DemoCtx<'_, '_>,
    id: WidgetCatalogId,
    node: u64,
    stage: Rect,
    base_state: ControlState,
) {
    let dialect = if knob_usize(ctx, 0) == 1 {
        KeyDisplayDialect::MacOs
    } else {
        KeyDisplayDialect::Windows
    };
    let size = match knob_usize(ctx, 1) {
        0 => KbdSize::Xs,
        2 => KbdSize::Md,
        _ => KbdSize::Sm,
    };
    let variant = match knob_usize(ctx, 2) {
        1 => KbdVariant::Subtle,
        2 => KbdVariant::Outline,
        3 => KbdVariant::Solid,
        _ => KbdVariant::Plain,
    };
    let avail_w = ctx.knob(3).clamp(40.0, 320.0).min(stage.size.x);

    let hint_r = Rect::new(
        stage.origin.x + 8.0,
        stage.origin.y + 12.0,
        avail_w,
        size.height(),
    );
    let desc = ShortcutHintDesc::parse(hint_r, "Ctrl+Shift+P / Alt+Enter")
        .unwrap_or_else(|_| ShortcutHintDesc::default_parity(hint_r))
        .with_dialect(dialect)
        .with_size(size)
        .with_variant(variant)
        .with_available_width(Some(avail_w));

    let mut text_ctx = ctx.canvas.text_ctx(1);
    let out = emit_shortcut_hint(node, &desc, base_state, Some(&mut text_ctx));
    ctx.canvas.widget_output(id, node, &out);
}

fn render_shortcut_manager(
    ctx: &mut DemoCtx<'_, '_>,
    id: WidgetCatalogId,
    node: u64,
    stage: Rect,
    base_state: ControlState,
) {
    let device_filter = match knob_usize(ctx, 0) {
        1 => DeviceFilter::Keyboard,
        2 => DeviceFilter::Mouse,
        3 => DeviceFilter::Wheel,
        _ => DeviceFilter::All,
    };
    let dialect = if knob_usize(ctx, 1) == 1 {
        KeyDisplayDialect::MacOs
    } else {
        KeyDisplayDialect::Windows
    };
    let max_rows = knob_usize(ctx, 2).clamp(3, 6);

    let mut desc = ShortcutManagerDesc::new(stage).with_dialect(dialect);
    desc.row_height = 28.0;
    desc.max_visible_rows = max_rows;

    let reg = CommandRegistry::with_builtin_defaults();
    let ov = KeymapOverrides::new();
    let mut mgr_state = unbound_widgets::ShortcutManagerState {
        device_filter,
        ..Default::default()
    };
    if let Some(first) = mgr_state.filtered_bindings(&reg, &ov).first() {
        mgr_state.selected_command = Some(first.command_id.clone());
    }

    let mut text_ctx = ctx.canvas.text_ctx(1);
    let out = emit_shortcut_manager(
        node,
        &desc,
        &mgr_state,
        &reg,
        &ov,
        base_state,
        &mut text_ctx,
    );
    ctx.canvas.widget_output(id, node, &out);
}

fn render_app_bar_element_container(
    ctx: &mut DemoCtx<'_, '_>,
    id: WidgetCatalogId,
    node: u64,
    stage: Rect,
    base_state: ControlState,
) {
    let disabled = ctx.knob_on(0);
    let selected = ctx.knob_on(1);
    let label = match knob_usize(ctx, 2) {
        1 => "Zoom: 100%",
        2 => "Branch: main",
        _ => "Status: Ready",
    };

    let slot_r = Rect::new(
        stage.origin.x + 8.0,
        stage.origin.y + 12.0,
        stage.size.x.min(220.0),
        36.0,
    );
    let desc = AppBarElementContainerDesc::new(slot_r, label);
    let control = ControlState {
        disabled: disabled || base_state.disabled,
        selected,
        ..base_state
    };
    let out =
        emit_app_bar_element_container_with_shaper(node, &desc, control, |text, origin, size| {
            ctx.canvas.shape(text, origin, size)
        });
    ctx.canvas.widget_output(id, node, &out);
}

fn render_split_menu_flyout_item(
    ctx: &mut DemoCtx<'_, '_>,
    id: WidgetCatalogId,
    node: u64,
    stage: Rect,
    base_state: ControlState,
) {
    let disabled = ctx.knob_on(0);
    let selected = ctx.knob_on(1);
    let show_shortcut = ctx.knob_on(2);

    let item_r = Rect::new(
        stage.origin.x + 8.0,
        stage.origin.y + 12.0,
        stage.size.x.min(280.0),
        36.0,
    );
    let mut desc = SplitMenuFlyoutItemDesc::new(item_r, "Export");
    if show_shortcut {
        desc = desc.with_shortcut_str("Ctrl+Shift+E");
    }

    let clicks = ctx.state.sandbox.get_clicks(id);
    let submenu_open = ctx.state.sandbox.get_toggle(id);
    let control = ControlState {
        disabled: disabled || base_state.disabled,
        selected: selected || submenu_open,
        ..base_state
    };
    let mut out =
        emit_split_menu_flyout_item_with_shaper(node, &desc, control, |text, origin, size| {
            ctx.canvas.shape(text, origin, size)
        });
    out.sub_hits.push(HitRegion::new(
        ctx.part(10),
        HitLayer::Flow,
        0,
        desc.main_rect(),
    ));
    out.sub_hits.push(HitRegion::new(
        ctx.part(11),
        HitLayer::Flow,
        0,
        desc.trigger_rect(),
    ));
    let feedback = if submenu_open {
        format!("Submenu Open: PNG · SVG · PDF  (Primary ×{clicks})")
    } else if clicks > 0 {
        format!("Primary Export triggered ×{clicks}")
    } else {
        "Click label to run Export, or chevron to open submenu".to_owned()
    };
    let fb_r = Rect::new(
        item_r.origin.x,
        item_r.max().y + 10.0,
        (stage.size.x - 16.0).max(160.0),
        20.0,
    );
    if fb_r.max().y <= stage.max().y {
        let (fq, _) = ctx
            .canvas
            .layout_text(&feedback, fb_r, 11.5, AlignX::Start, AlignY::Center);
        unbound_widgets::primitive::glyphs(
            &fq,
            if submenu_open {
                Token::PRIMARY
            } else {
                Token::TEXT_SECONDARY
            },
            10,
            &mut out.primitives,
            &mut out.payloads,
        );
    }
    ctx.canvas.widget_output(id, node, &out);
}

fn render_tabbed_command_bar(
    ctx: &mut DemoCtx<'_, '_>,
    id: WidgetCatalogId,
    node: u64,
    stage: Rect,
    base_state: ControlState,
) {
    let disabled = ctx.knob_on(0);
    let active_tab = ctx
        .state
        .sandbox
        .selected_indices
        .get(&(id as u8))
        .copied()
        .map_or_else(|| knob_usize(ctx, 1).min(2), |i| i % 3);
    let selected_border = ctx.knob_on(2);

    let tcb_r = Rect::new(
        stage.origin.x,
        stage.origin.y + 8.0,
        stage.size.x.min(420.0),
        stage.size.y.min(82.0),
    );
    let desc = TabbedCommandBarDesc::new(
        tcb_r,
        vec![
            TabbedCommandBarTab::new(
                "Home",
                vec![
                    "Cut".to_owned(),
                    "Copy".to_owned(),
                    "Paste".to_owned(),
                    "Format".to_owned(),
                ],
            ),
            TabbedCommandBarTab::new(
                "Insert",
                vec![
                    "Table".to_owned(),
                    "Image".to_owned(),
                    "Chart".to_owned(),
                    "Link".to_owned(),
                ],
            ),
            TabbedCommandBarTab::new(
                "View",
                vec![
                    "Zoom".to_owned(),
                    "Grid".to_owned(),
                    "Ruler".to_owned(),
                    "Split".to_owned(),
                ],
            ),
        ],
    )
    .with_selected_index(active_tab);

    let control = ControlState {
        disabled: disabled || base_state.disabled,
        selected: selected_border,
        ..base_state
    };
    let mut out =
        emit_tabbed_command_bar_with_shaper(node, &desc, control, |text, origin, size| {
            ctx.canvas.shape(text, origin, size)
        });
    let tab_w = (tcb_r.size.x / 3.0).max(40.0);
    for tab_idx in 0..3 {
        let tab_r = Rect::new(
            tcb_r.origin.x + tab_idx as f32 * tab_w,
            tcb_r.origin.y,
            tab_w,
            32.0_f32.min(tcb_r.size.y),
        );
        out.sub_hits.push(HitRegion::new(
            ctx.part(10 + tab_idx as u16),
            HitLayer::Flow,
            0,
            tab_r,
        ));
    }
    ctx.canvas.widget_output(id, node, &out);
}

/// 将滑块或分段旋钮的浮点值安全转换为非负整数索引。
fn knob_usize(ctx: &DemoCtx<'_, '_>, index: usize) -> usize {
    let val = ctx.knob(index).round();
    if val <= 0.0 || !val.is_finite() {
        0
    } else {
        val as usize
    }
}

/// 解析多行菜单项对应的指针交互阶段。
fn row_pointer_phase(ctx: &DemoCtx<'_, '_>, item_node: u64, disabled: bool) -> PointerPhase {
    if disabled {
        PointerPhase::Idle
    } else if ctx.canvas.pressed(item_node) {
        PointerPhase::Pressed
    } else if ctx.canvas.hovered(item_node) {
        PointerPhase::Hovered
    } else {
        PointerPhase::Idle
    }
}
