//! 全量弹层控件与模态框三档视口几何契约测试矩阵（#1576 / ADR-0106）。
//!
//! 统一验证以下三档视口与内容组合：
//! 1. **短内容 + 高窗（`1920×1080`）**：紧贴内容自然高度收缩，不虚撑留白，不激活溢出滚动条；
//! 2. **长内容 + 高窗（`1920×1080`）**：突破旧经验高度上限（`> 600dp`）随视口安全区自然伸展；
//! 3. **长内容 + 矮窗（`1280×360`）**：严格钳制在视口安全区内零溢出，并触发按需滚动或压缩保护。

use unbound_math::{Rect, Vec2};
use unbound_text::{GlyphCache, TextEngine};
use unbound_widgets::calendar_date_picker::{
    CALENDAR_DATE_PICKER_PANEL_HEIGHT, CalendarDatePickerDesc,
};
use unbound_widgets::command_palette::{
    COMMAND_INPUT, COMMAND_ROW, Command, CommandPaletteDesc, CommandPaletteState,
    CommandPaletteTokens, emit_command_palette,
};
use unbound_widgets::hover_card::HoverCardDesc;
use unbound_widgets::input_dropdown::{
    INPUT_DROPDOWN_DEFAULT_ROW_HEIGHT, INPUT_DROPDOWN_PADDING, InputDropdownDesc,
    InputDropdownItem, InputDropdownState, compute_input_dropdown_layout, emit_input_dropdown,
};
use unbound_widgets::modal::{MODAL_VIEWPORT_INSET, ModalSizePreset};
use unbound_widgets::navigation_view::{
    NavigationViewDesc, NavigationViewDisplayMode, NavigationViewItem, NavigationViewMenuItem,
    NavigationViewPaneDisplayMode, NavigationViewState, emit_navigation_view,
};
use unbound_widgets::overlay::{Placement, TOOLTIP_VIEWPORT_MARGIN};
use unbound_widgets::popover::PopoverDesc;
use unbound_widgets::scroll::ScrollPersistence;
use unbound_widgets::search_box::{
    SEARCH_BOX_POPUP_PADDING, SEARCH_BOX_ROW_HEIGHT, SearchBoxDesc, SearchBoxEvent, SearchBoxMode,
    SearchBoxState, SearchBoxVisual, SearchItem, emit_search_box, reduce_search_box,
};
use unbound_widgets::shortcut_bar::{
    ShortcutBarDesc, ShortcutBarState, ShortcutEntry, emit_shortcut_bar_with_state,
};
use unbound_widgets::toolbar::{
    ToolbarDesc, ToolbarItem, ToolbarState, ToolbarTokens, emit_toolbar_overflow_menu,
};
use unbound_widgets::{ControlState, TextCtx};

const TALL_VIEWPORT: Rect = Rect::new(0.0, 0.0, 1920.0, 1080.0);
const SHORT_VIEWPORT: Rect = Rect::new(0.0, 0.0, 1280.0, 360.0);

fn assert_within_viewport(rect: Rect, viewport: Rect, label: &str) {
    assert!(
        rect.origin.x >= viewport.origin.x - 0.5
            && rect.origin.y >= viewport.origin.y - 0.5
            && rect.max().x <= viewport.max().x + 0.5
            && rect.max().y <= viewport.max().y + 0.5,
        "{label}: rect {rect:?} must stay within viewport {viewport:?}"
    );
}

#[test]
fn input_dropdown_three_tier_viewport_contract() {
    let anchor = Rect::new(80.0, 48.0, 320.0, 32.0);

    // 1. 短内容 + 高窗：紧贴内容自然高，无溢出滚动。
    let short_items: Vec<InputDropdownItem> = (0..3)
        .map(|i| InputDropdownItem::new(format!("id_{i}"), format!("Item {i}")))
        .collect();
    let short_desc = InputDropdownDesc::new(anchor, TALL_VIEWPORT).with_items(short_items);
    let mut short_state = InputDropdownState {
        open: true,
        ..InputDropdownState::new()
    };
    let short_out = emit_input_dropdown(101, &short_desc, &mut short_state);
    let expected_short_h = 3.0 * INPUT_DROPDOWN_DEFAULT_ROW_HEIGHT + INPUT_DROPDOWN_PADDING * 2.0;
    assert!((short_state.popup_rect.height() - expected_short_h).abs() < 1.0);
    assert_within_viewport(
        short_state.popup_rect,
        TALL_VIEWPORT,
        "input_dropdown_short",
    );
    assert!(
        !short_out
            .scroll_areas
            .iter()
            .any(|area| area.content_size.y > area.viewport.size.y + 0.5)
    );

    // 2. 长内容 + 高窗：突破旧 340dp / 8 行上限，伸展至 > 600dp。
    let long_items: Vec<InputDropdownItem> = (0..30)
        .map(|i| InputDropdownItem::new(format!("id_{i}"), format!("Item {i}")))
        .collect();
    let tall_desc = InputDropdownDesc::new(anchor, TALL_VIEWPORT).with_items(long_items.clone());
    let tall_layout = compute_input_dropdown_layout(&tall_desc);
    assert!(
        tall_layout.popup_rect.height() > 600.0,
        "tall viewport input dropdown should expand past 600dp, got {}",
        tall_layout.popup_rect.height()
    );
    assert_within_viewport(tall_layout.popup_rect, TALL_VIEWPORT, "input_dropdown_tall");

    // 3. 长内容 + 矮窗：严格钳制在安全区内并激活 Ephemeral 滚动条。
    let short_vp_desc = InputDropdownDesc::new(anchor, SHORT_VIEWPORT).with_items(long_items);
    let mut short_vp_state = InputDropdownState {
        open: true,
        ..InputDropdownState::new()
    };
    let short_vp_out = emit_input_dropdown(102, &short_vp_desc, &mut short_vp_state);
    assert_within_viewport(
        short_vp_state.popup_rect,
        SHORT_VIEWPORT,
        "input_dropdown_short_vp",
    );
    assert!(short_vp_out.scroll_areas.iter().any(|area| {
        area.persistence == ScrollPersistence::Ephemeral
            && area.content_size.y > area.viewport.size.y + 0.5
    }));
}

#[test]
fn command_palette_three_tier_viewport_contract() {
    let short_cmds: Vec<Command> = (0..3)
        .map(|i| Command::new(i + 1, format!("Command {i}"), "General"))
        .collect();
    let long_cmds: Vec<Command> = (0..30)
        .map(|i| Command::new(i + 1, format!("Command {i}"), "General"))
        .collect();

    // 默认不再受 8 行硬上限限制。
    let base = CommandPaletteDesc::new(Rect::new(0.0, 0.0, 560.0, 400.0));
    assert_eq!(base.max_rows, usize::MAX);

    // 1. 短内容 + 高窗：紧贴内容自然高，无溢出滚动。
    let mut short_state = CommandPaletteState::new(short_cmds);
    short_state.open();
    let short_desc = base.adaptive_in_viewport(short_state.results().len(), TALL_VIEWPORT);
    let expected_short_h = COMMAND_INPUT + 3.0 * COMMAND_ROW;
    assert!((short_desc.rect.height() - expected_short_h).abs() < 1.0);
    assert_within_viewport(short_desc.rect, TALL_VIEWPORT, "command_palette_short");
    let short_out =
        emit_command_palette(&short_desc, &short_state, CommandPaletteTokens::standard());
    assert!(
        !short_out
            .scroll_areas
            .iter()
            .any(|area| area.content_size.y > area.viewport.size.y + 0.5)
    );

    // 2. 长内容 + 高窗：突破旧 360dp / 8 行上限，伸展至 > 600dp。
    let mut long_state = CommandPaletteState::new(long_cmds);
    long_state.open();
    let tall_desc = base.adaptive_in_viewport(long_state.results().len(), TALL_VIEWPORT);
    assert!(
        tall_desc.rect.height() > 600.0,
        "tall viewport command palette should expand past 600dp, got {}",
        tall_desc.rect.height()
    );
    assert!(long_state.visible_results(&tall_desc).len() > 8);
    assert_within_viewport(tall_desc.rect, TALL_VIEWPORT, "command_palette_tall");

    // 3. 长内容 + 矮窗：严格钳制在安全区内并激活 Ephemeral 滚动条。
    let short_vp_desc = base.adaptive_in_viewport(long_state.results().len(), SHORT_VIEWPORT);
    assert_within_viewport(
        short_vp_desc.rect,
        SHORT_VIEWPORT,
        "command_palette_short_vp",
    );
    let short_vp_out = emit_command_palette(
        &short_vp_desc,
        &long_state,
        CommandPaletteTokens::standard(),
    );
    assert!(short_vp_out.scroll_areas.iter().any(|area| {
        area.persistence == ScrollPersistence::Ephemeral
            && area.content_size.y > area.viewport.size.y + 0.5
    }));
}

#[test]
fn search_box_three_tier_viewport_contract() {
    let anchor = Rect::new(80.0, 40.0, 320.0, 32.0);
    let short_items: Vec<SearchItem> = (0..3)
        .map(|i| SearchItem::new(format!("s_{i}"), format!("Result {i}")))
        .collect();
    let long_items: Vec<SearchItem> = (0..30)
        .map(|i| SearchItem::new(format!("l_{i}"), format!("Result {i}")))
        .collect();

    // 1. 短内容 + 高窗：紧贴内容自然高，无溢出滚动。
    let short_desc = SearchBoxDesc::new(anchor)
        .with_mode(SearchBoxMode::DropdownSuggest)
        .with_items(short_items);
    let mut short_state = SearchBoxState::new();
    reduce_search_box(
        &short_desc,
        &mut short_state,
        &SearchBoxEvent::FocusGained { now_ms: 1 },
    );
    reduce_search_box(
        &short_desc,
        &mut short_state,
        &SearchBoxEvent::ClickTrigger { now_ms: 2 },
    );
    let short_out = emit_search_box(
        201,
        &short_desc,
        &mut short_state,
        ControlState::default(),
        TALL_VIEWPORT,
        &SearchBoxVisual::default(),
    );
    let expected_short_h = 3.0 * SEARCH_BOX_ROW_HEIGHT + SEARCH_BOX_POPUP_PADDING * 2.0;
    let short_popup = short_out.overlays[0].bounds;
    assert!((short_popup.height() - expected_short_h).abs() < 1.0);
    assert_within_viewport(short_popup, TALL_VIEWPORT, "search_box_short");
    assert!(
        !short_out
            .scroll_areas
            .iter()
            .any(|area| area.content_size.y > area.viewport.size.y + 0.5)
    );

    // 2. 长内容 + 高窗：突破旧 320dp 上限，伸展至 > 600dp。
    let long_desc = SearchBoxDesc::new(anchor)
        .with_mode(SearchBoxMode::DropdownSuggest)
        .with_items(long_items);
    let mut tall_state = SearchBoxState::new();
    reduce_search_box(
        &long_desc,
        &mut tall_state,
        &SearchBoxEvent::FocusGained { now_ms: 1 },
    );
    reduce_search_box(
        &long_desc,
        &mut tall_state,
        &SearchBoxEvent::ClickTrigger { now_ms: 2 },
    );
    let tall_out = emit_search_box(
        202,
        &long_desc,
        &mut tall_state,
        ControlState::default(),
        TALL_VIEWPORT,
        &SearchBoxVisual::default(),
    );
    let tall_popup = tall_out.overlays[0].bounds;
    assert!(
        tall_popup.height() > 600.0,
        "tall viewport search box should expand past 600dp, got {}",
        tall_popup.height()
    );
    assert_within_viewport(tall_popup, TALL_VIEWPORT, "search_box_tall");

    // 3. 长内容 + 矮窗：严格钳制在安全区内并激活 Ephemeral 滚动条。
    let mut short_vp_state = SearchBoxState::new();
    reduce_search_box(
        &long_desc,
        &mut short_vp_state,
        &SearchBoxEvent::FocusGained { now_ms: 1 },
    );
    reduce_search_box(
        &long_desc,
        &mut short_vp_state,
        &SearchBoxEvent::ClickTrigger { now_ms: 2 },
    );
    let short_vp_out = emit_search_box(
        203,
        &long_desc,
        &mut short_vp_state,
        ControlState::default(),
        SHORT_VIEWPORT,
        &SearchBoxVisual::default(),
    );
    let short_vp_popup = short_vp_out.overlays[0].bounds;
    assert_within_viewport(short_vp_popup, SHORT_VIEWPORT, "search_box_short_vp");
    assert!(short_vp_out.scroll_areas.iter().any(|area| {
        area.persistence == ScrollPersistence::Ephemeral
            && area.content_size.y > area.viewport.size.y + 0.5
    }));
}

#[test]
fn popover_and_hover_card_three_tier_viewport_contract() {
    let anchor = Rect::new(120.0, 48.0, 120.0, 32.0);

    // Popover: 短内容高窗、长内容高窗（> 600dp）、长内容矮窗压缩不溢出。
    let pop_short = PopoverDesc::new(anchor, TALL_VIEWPORT, Vec2::new(260.0, 140.0)).rect();
    assert!((pop_short.height() - 140.0).abs() < 0.5);
    assert_within_viewport(pop_short, TALL_VIEWPORT, "popover_short");

    let pop_tall = PopoverDesc::new(anchor, TALL_VIEWPORT, Vec2::new(260.0, 720.0)).rect();
    assert!(pop_tall.height() > 600.0);
    assert_within_viewport(pop_tall, TALL_VIEWPORT, "popover_tall");

    let pop_short_vp = PopoverDesc::new(anchor, SHORT_VIEWPORT, Vec2::new(260.0, 720.0)).rect();
    assert_within_viewport(pop_short_vp, SHORT_VIEWPORT, "popover_short_vp");
    assert!(pop_short_vp.height() <= SHORT_VIEWPORT.height() - TOOLTIP_VIEWPORT_MARGIN * 2.0 + 0.5);

    // HoverCard: 同三档视口契约。
    let hc_short = HoverCardDesc::new(anchor, TALL_VIEWPORT, Vec2::new(280.0, 150.0))
        .with_placement(Placement::BottomStart)
        .rect();
    assert!((hc_short.height() - 150.0).abs() < 0.5);
    assert_within_viewport(hc_short, TALL_VIEWPORT, "hover_card_short");

    let hc_tall = HoverCardDesc::new(anchor, TALL_VIEWPORT, Vec2::new(280.0, 700.0)).rect();
    assert!(hc_tall.height() > 600.0);
    assert_within_viewport(hc_tall, TALL_VIEWPORT, "hover_card_tall");

    let hc_short_vp = HoverCardDesc::new(anchor, SHORT_VIEWPORT, Vec2::new(280.0, 700.0)).rect();
    assert_within_viewport(hc_short_vp, SHORT_VIEWPORT, "hover_card_short_vp");
    assert!(hc_short_vp.height() <= SHORT_VIEWPORT.height() - TOOLTIP_VIEWPORT_MARGIN * 2.0 + 0.5);
}

#[test]
fn toolbar_overflow_menu_three_tier_viewport_contract() {
    let make_items = |count: usize| -> Vec<ToolbarItem> {
        (0..count)
            .map(|i| ToolbarItem::button(i as u64 + 1, format!("Action {i}")))
            .collect()
    };

    // 1. 短溢出列表 + 高窗：紧贴自然高且无溢出滚动。
    let short_desc = ToolbarDesc::new(Rect::new(20.0, 16.0, 160.0, 40.0), make_items(6))
        .with_viewport(TALL_VIEWPORT);
    let short_layout = short_desc.layout();
    let short_state = ToolbarState {
        overflow_open: true,
        ..ToolbarState::new()
    };
    let short_out = emit_toolbar_overflow_menu(
        &short_desc,
        &short_layout,
        &short_state,
        ToolbarTokens::standard(),
    );
    assert_eq!(short_out.overlays.len(), 1);
    assert_within_viewport(short_out.overlays[0].bounds, TALL_VIEWPORT, "toolbar_short");
    assert!(
        !short_out
            .scroll_areas
            .iter()
            .any(|area| area.content_size.y > area.viewport.size.y + 0.5)
    );

    // 2. 长溢出列表 + 高窗：突破 600dp 自然伸展。
    let tall_desc = ToolbarDesc::new(Rect::new(20.0, 16.0, 160.0, 40.0), make_items(30))
        .with_viewport(TALL_VIEWPORT);
    let tall_layout = tall_desc.layout();
    let tall_out = emit_toolbar_overflow_menu(
        &tall_desc,
        &tall_layout,
        &short_state,
        ToolbarTokens::standard(),
    );
    assert!(
        tall_out.overlays[0].bounds.height() > 600.0,
        "tall viewport toolbar overflow should expand past 600dp, got {}",
        tall_out.overlays[0].bounds.height()
    );
    assert_within_viewport(tall_out.overlays[0].bounds, TALL_VIEWPORT, "toolbar_tall");

    // 3. 长溢出列表 + 矮窗：钳制于安全区内并激活 Ephemeral 滚动条。
    let short_vp_desc = ToolbarDesc::new(Rect::new(20.0, 16.0, 160.0, 40.0), make_items(30))
        .with_viewport(SHORT_VIEWPORT);
    let short_vp_layout = short_vp_desc.layout();
    let short_vp_out = emit_toolbar_overflow_menu(
        &short_vp_desc,
        &short_vp_layout,
        &short_state,
        ToolbarTokens::standard(),
    );
    assert_within_viewport(
        short_vp_out.overlays[0].bounds,
        SHORT_VIEWPORT,
        "toolbar_short_vp",
    );
    assert!(short_vp_out.scroll_areas.iter().any(|area| {
        area.persistence == ScrollPersistence::Ephemeral
            && area.content_size.y > area.viewport.size.y + 0.5
    }));
}

#[test]
fn navigation_view_overflow_and_submenu_three_tier_viewport_contract() {
    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut text_ctx = TextCtx {
        engine: &mut engine,
        cache: &mut cache,
        atlas_clock: 1,
        raster_scale: 1.0,
        caret_blink_visible: true,
    };

    let make_nav_items = |count: usize| -> Vec<NavigationViewMenuItem> {
        (0..count)
            .map(|i| {
                NavigationViewMenuItem::Item(NavigationViewItem::new(
                    i as u64 + 1,
                    format!("Navigation Destination Long Label {i}"),
                ))
            })
            .collect()
    };

    // 1. 短溢出列表 + 高窗：紧贴内容无溢出滚动。
    let short_desc = NavigationViewDesc::new(Rect::new(0.0, 0.0, 420.0, 1080.0), make_nav_items(5))
        .pane_display_mode(NavigationViewPaneDisplayMode::Top);
    let short_state = NavigationViewState {
        display_mode: NavigationViewDisplayMode::Expanded,
        overflow_menu_open: true,
        ..NavigationViewState::default()
    };
    let short_out = emit_navigation_view(
        301,
        &short_desc,
        ControlState::default(),
        &short_state,
        &mut text_ctx,
    );
    let Some(short_popup) = short_out.layout.overflow_popup_rect else {
        panic!("short navigation view must open overflow popup");
    };
    assert_within_viewport(short_popup, short_desc.rect, "nav_overflow_short");
    assert!(
        !short_out
            .output
            .scroll_areas
            .iter()
            .any(|area| area.content_size.y > area.viewport.size.y + 0.5)
    );

    // 2. 长溢出列表 + 高窗：突破 600dp 自然伸展。
    let tall_desc = NavigationViewDesc::new(Rect::new(0.0, 0.0, 420.0, 1080.0), make_nav_items(26))
        .pane_display_mode(NavigationViewPaneDisplayMode::Top);
    let tall_out = emit_navigation_view(
        302,
        &tall_desc,
        ControlState::default(),
        &short_state,
        &mut text_ctx,
    );
    let Some(tall_popup) = tall_out.layout.overflow_popup_rect else {
        panic!("tall navigation view must open overflow popup");
    };
    assert!(
        tall_popup.height() > 600.0,
        "tall viewport nav overflow should expand past 600dp, got {}",
        tall_popup.height()
    );
    assert_within_viewport(tall_popup, tall_desc.rect, "nav_overflow_tall");

    // 3. 长溢出列表 + 矮窗：钳制于安全区内并激活 Ephemeral 滚动条。
    let short_vp_desc =
        NavigationViewDesc::new(Rect::new(0.0, 0.0, 420.0, 360.0), make_nav_items(26))
            .pane_display_mode(NavigationViewPaneDisplayMode::Top);
    let short_vp_out = emit_navigation_view(
        303,
        &short_vp_desc,
        ControlState::default(),
        &short_state,
        &mut text_ctx,
    );
    let Some(short_vp_popup) = short_vp_out.layout.overflow_popup_rect else {
        panic!("short viewport navigation view must open overflow popup");
    };
    assert_within_viewport(short_vp_popup, short_vp_desc.rect, "nav_overflow_short_vp");
    assert!(short_vp_out.output.scroll_areas.iter().any(|area| {
        area.persistence == ScrollPersistence::Ephemeral
            && area.content_size.y > area.viewport.size.y + 0.5
    }));
}

#[test]
fn shortcut_bar_overflow_drawer_three_tier_viewport_contract() {
    let make_entries = |count: usize| -> Vec<ShortcutEntry> {
        (0..count)
            .map(|i| {
                ShortcutEntry::new(
                    format!("action.{i}"),
                    format!("Shortcut Action {i}"),
                    "Ctrl+K",
                )
            })
            .collect()
    };

    let open_state = ShortcutBarState {
        overflow_open: true,
        ..ShortcutBarState::default()
    };

    // 1. 短溢出抽屉 + 高窗：紧贴内容无溢出滚动。
    let short_desc = ShortcutBarDesc::new(Rect::new(0.0, 1044.0, 220.0, 36.0), make_entries(5))
        .with_viewport(TALL_VIEWPORT);
    let short_out =
        emit_shortcut_bar_with_state(401, &short_desc, ControlState::default(), &open_state, None);
    assert_eq!(short_out.overlays.len(), 1);
    assert_within_viewport(
        short_out.overlays[0].bounds,
        TALL_VIEWPORT,
        "shortcut_short",
    );
    assert!(
        !short_out
            .scroll_areas
            .iter()
            .any(|area| area.content_size.y > area.viewport.size.y + 0.5)
    );

    // 2. 长溢出抽屉 + 高窗：突破 600dp 自然伸展。
    let tall_desc = ShortcutBarDesc::new(Rect::new(0.0, 1044.0, 220.0, 36.0), make_entries(30))
        .with_viewport(TALL_VIEWPORT);
    let tall_out =
        emit_shortcut_bar_with_state(402, &tall_desc, ControlState::default(), &open_state, None);
    assert!(
        tall_out.overlays[0].bounds.height() > 600.0,
        "tall viewport shortcut bar drawer should expand past 600dp, got {}",
        tall_out.overlays[0].bounds.height()
    );
    assert_within_viewport(tall_out.overlays[0].bounds, TALL_VIEWPORT, "shortcut_tall");

    // 3. 长溢出抽屉 + 矮窗：钳制于安全区内并激活 Ephemeral 滚动条。
    let short_vp_desc = ShortcutBarDesc::new(Rect::new(0.0, 324.0, 220.0, 36.0), make_entries(30))
        .with_viewport(SHORT_VIEWPORT);
    let short_vp_out = emit_shortcut_bar_with_state(
        403,
        &short_vp_desc,
        ControlState::default(),
        &open_state,
        None,
    );
    assert_within_viewport(
        short_vp_out.overlays[0].bounds,
        SHORT_VIEWPORT,
        "shortcut_short_vp",
    );
    assert!(short_vp_out.scroll_areas.iter().any(|area| {
        area.persistence == ScrollPersistence::Ephemeral
            && area.content_size.y > area.viewport.size.y + 0.5
    }));
}

#[test]
fn calendar_date_picker_preserves_intrinsic_height_and_clamps_in_short_viewport() {
    // 高窗下保持固有 6x7 月历高度 280dp，不虚撑。
    let tall_desc = CalendarDatePickerDesc::new(Rect::new(80.0, 80.0, 200.0, 32.0))
        .with_viewport(TALL_VIEWPORT);
    let tall_panel = tall_desc.panel_rect();
    assert!((tall_panel.height() - CALENDAR_DATE_PICKER_PANEL_HEIGHT).abs() < 0.5);
    assert_within_viewport(tall_panel, TALL_VIEWPORT, "calendar_tall");

    // 矮窗贴中/贴底时经 place_adaptive_popup 自动翻转并压缩至安全区内零溢出。
    let short_desc = CalendarDatePickerDesc::new(Rect::new(80.0, 170.0, 200.0, 32.0))
        .with_viewport(SHORT_VIEWPORT);
    let short_panel = short_desc.panel_rect();
    assert_within_viewport(short_panel, SHORT_VIEWPORT, "calendar_short");
    assert!(short_panel.height() <= SHORT_VIEWPORT.height() - TOOLTIP_VIEWPORT_MARGIN * 2.0 + 0.5);
}

#[test]
fn modal_size_preset_width_presets_and_adaptive_height_contract() {
    let presets = [
        (ModalSizePreset::Sm, 420.0),
        (ModalSizePreset::Md, 560.0),
        (ModalSizePreset::Lg, 760.0),
        (ModalSizePreset::Xl, 960.0),
    ];

    for (preset, expected_w) in presets {
        assert_eq!(preset.preset_width(), Some(expected_w));
        assert!(preset.is_adaptive_height());

        // 1. 短内容 + 高窗：宽度按预设，高度紧贴 220dp。
        let short_rect = preset.resolve_adaptive_rect(TALL_VIEWPORT, 220.0);
        assert!((short_rect.width() - expected_w).abs() < 0.5);
        assert!((short_rect.height() - 220.0).abs() < 0.5);
        assert_within_viewport(short_rect, TALL_VIEWPORT, "modal_short");

        // 2. 长内容 + 高窗：高度突破 600dp 伸展至 900dp（上限 vp_h - 32）。
        let tall_rect = preset.resolve_adaptive_rect(TALL_VIEWPORT, 900.0);
        assert!((tall_rect.width() - expected_w).abs() < 0.5);
        assert!(tall_rect.height() > 600.0);
        assert!((tall_rect.height() - 900.0).abs() < 0.5);
        assert_within_viewport(tall_rect, TALL_VIEWPORT, "modal_tall");

        // 3. 长内容 + 矮窗：高度严格钳制在 vp_h - 32 = 328dp 内。
        let short_vp_rect = preset.resolve_adaptive_rect(SHORT_VIEWPORT, 900.0);
        assert!(
            (short_vp_rect.height() - (SHORT_VIEWPORT.height() - MODAL_VIEWPORT_INSET)).abs() < 0.5
        );
        assert_within_viewport(short_vp_rect, SHORT_VIEWPORT, "modal_short_vp");
    }

    // Full 保持近全屏 92% x 90% 语义。
    assert_eq!(ModalSizePreset::Full.preset_width(), None);
    assert!(!ModalSizePreset::Full.is_adaptive_height());
    let full_rect = ModalSizePreset::Full.resolve_adaptive_rect(TALL_VIEWPORT, 200.0);
    assert!((full_rect.width() - TALL_VIEWPORT.width() * 0.92).abs() < 1.0);
    assert!((full_rect.height() - TALL_VIEWPORT.height() * 0.90).abs() < 1.0);
}

fn assert_overlay_four_style_contract(
    chrome: unbound_widgets::SurfaceChrome,
    expected_tier: unbound_widgets::OverlayElevationTier,
    label: &str,
) {
    assert_eq!(
        chrome.role,
        unbound_widgets::SurfaceRole::Overlay,
        "{label}: chrome role must be Overlay"
    );
    assert_eq!(
        chrome.corner_radii, [8.0; 4],
        "{label}: outer overlay radius must lock to 8dp"
    );
    assert_eq!(
        chrome.elevation_shadow,
        expected_tier.shadow_radius(),
        "{label}: elevation shadow must match {expected_tier:?}"
    );

    let acrylic =
        chrome.resolve(unbound_widgets::SurfaceContext::default().with_supports_backdrop(true));
    assert!(
        acrylic.backdrop.is_some(),
        "{label}: Acrylic style must emit backdrop request"
    );
    assert_eq!(
        acrylic.primitives.len(),
        1,
        "{label}: Acrylic style must emit base without 1px top highlight"
    );
    assert_ne!(
        acrylic.primitives[0].shadow_blur, 0,
        "{label}: Acrylic style must keep elevation shadow"
    );

    let translucent = chrome.resolve(unbound_widgets::SurfaceContext {
        style: unbound_widgets::SurfaceStyle::Translucent,
        ..unbound_widgets::SurfaceContext::default()
    });
    assert!(
        translucent.backdrop.is_none(),
        "{label}: Translucent style must not emit blur backdrop"
    );
    assert_eq!(
        translucent.primitives.len(),
        1,
        "{label}: Translucent style must not emit 1px top highlight"
    );
    assert_ne!(
        translucent.primitives[0].shadow_blur, 0,
        "{label}: Translucent style must keep elevation shadow"
    );

    let solid = chrome.resolve(unbound_widgets::SurfaceContext {
        style: unbound_widgets::SurfaceStyle::Solid,
        ..unbound_widgets::SurfaceContext::default()
    });
    assert!(
        solid.backdrop.is_none(),
        "{label}: Solid style must not emit backdrop"
    );
    assert_eq!(
        solid.primitives.len(),
        1,
        "{label}: Solid style must not emit top highlight"
    );
    assert_ne!(
        solid.primitives[0].shadow_blur, 0,
        "{label}: Solid style must keep elevation shadow"
    );

    let flat = chrome.resolve(unbound_widgets::SurfaceContext {
        style: unbound_widgets::SurfaceStyle::Flat,
        ..unbound_widgets::SurfaceContext::default()
    });
    assert!(
        flat.backdrop.is_none(),
        "{label}: Flat style must not emit backdrop"
    );
    assert_eq!(
        flat.primitives.len(),
        1,
        "{label}: Flat style must not emit top highlight"
    );
    assert_eq!(
        flat.primitives[0].shadow_blur, 0,
        "{label}: Flat style must zero elevation shadow"
    );
}

#[test]
fn date_picker_family_and_input_overflow_surface_chrome_contract() {
    use unbound_widgets::OverlayElevationTier;
    use unbound_widgets::autocomplete::{AutoCompleteDesc, emit_autocomplete_with_suggestions};
    use unbound_widgets::calendar_date_picker::{
        CalendarDatePickerState, emit_calendar_date_picker,
    };
    use unbound_widgets::date_picker::{
        CalendarSelectionMode, CalendarState, DatePickerDesc, NaiveDate, emit_calendar,
    };
    use unbound_widgets::date_picker_wheel::{
        DatePickerWheelDesc, DatePickerWheelState, emit_date_picker_wheel,
    };
    use unbound_widgets::date_range_picker::{DateRangePickerDesc, emit_date_range_picker};
    use unbound_widgets::preset_number_input::{
        NumberPreset, PresetNumberInputDesc, emit_preset_number_popup,
    };

    // 1. AutoSuggestBox 建议下拉（OverlaySurface + Menu 阴影阶梯）。
    let ac_desc = AutoCompleteDesc::new(Rect::new(20.0, 20.0, 240.0, 32.0), "un", 2)
        .with_suggestions(vec!["Unbound".to_owned(), "Unity".to_owned()], true);
    let ac_out =
        emit_autocomplete_with_suggestions(1, &ac_desc, ControlState::default(), Some(0), &[], &[]);
    assert_eq!(ac_out.overlays.len(), 1);
    assert_overlay_four_style_contract(
        ac_out.overlays[0]
            .surface_chrome
            .expect("AutoSuggestBox overlay chrome"),
        OverlayElevationTier::Menu,
        "AutoSuggestBox",
    );

    // 2. CalendarDatePicker 展开面板（OverlaySurface + Flyout 阴影阶梯）。
    let cdp_desc = CalendarDatePickerDesc::new(Rect::new(20.0, 20.0, 220.0, 32.0))
        .with_viewport(TALL_VIEWPORT);
    let mut cdp_state = CalendarDatePickerState::new();
    cdp_state.toggle();
    let cdp_out =
        emit_calendar_date_picker(2, &cdp_desc, &cdp_state, ControlState::default(), &mut []);
    assert_eq!(cdp_out.overlays.len(), 1);
    assert_overlay_four_style_contract(
        cdp_out.overlays[0]
            .surface_chrome
            .expect("CalendarDatePicker overlay chrome"),
        OverlayElevationTier::Flyout,
        "CalendarDatePicker",
    );

    // 3. DatePicker 兼容日历面板（WidgetOutput::surfaces + Flyout 阴影阶梯）。
    let dp_state = CalendarState::new(
        NaiveDate::new(2024, 3, 15).expect("valid date"),
        CalendarSelectionMode::Single,
    );
    let dp_out = emit_calendar(
        3,
        &DatePickerDesc::new(Rect::new(20.0, 20.0, 280.0, 300.0)),
        &dp_state,
        ControlState::default(),
        &mut [],
    );
    assert_eq!(dp_out.surfaces.len(), 1);
    assert_overlay_four_style_contract(
        dp_out.surfaces[0],
        OverlayElevationTier::Flyout,
        "DatePicker",
    );

    // 4. DatePickerWheel 展开滚轮面板（WidgetOutput::surfaces + Flyout 阴影阶梯）。
    let dpw_desc = DatePickerWheelDesc::new(Rect::new(20.0, 20.0, 240.0, 32.0));
    let mut dpw_state = DatePickerWheelState::new(2024, 3, 15);
    dpw_state.open = true;
    let dpw_out =
        emit_date_picker_wheel(4, &dpw_desc, &dpw_state, ControlState::default(), &mut []);
    assert_eq!(dpw_out.surfaces.len(), 1);
    assert_overlay_four_style_contract(
        dpw_out.surfaces[0],
        OverlayElevationTier::Flyout,
        "DatePickerWheel",
    );

    // 5. DateRangePicker 双面板浮层（WidgetOutput::surfaces + Flyout 阴影阶梯）。
    let drp_desc = DateRangePickerDesc::new(Rect::new(20.0, 20.0, 320.0, 220.0), None);
    let drp_out = emit_date_range_picker(5, &drp_desc, ControlState::default(), &[]);
    assert_eq!(drp_out.surfaces.len(), 1);
    assert_overlay_four_style_contract(
        drp_out.surfaces[0],
        OverlayElevationTier::Flyout,
        "DateRangePicker",
    );

    // 6. PresetNumberInput 预设下拉菜单（OverlaySurface + Menu 阴影阶梯）。
    let pni_desc = PresetNumberInputDesc::new(
        Rect::new(20.0, 20.0, 180.0, 32.0),
        0.0,
        240.0,
        vec![
            NumberPreset::new("60 FPS", 60.0),
            NumberPreset::new("120 FPS", 120.0),
        ],
    );
    let pni_out =
        emit_preset_number_popup(6, &pni_desc, TALL_VIEWPORT, ControlState::default(), &[]);
    assert_eq!(pni_out.overlays.len(), 1);
    assert_overlay_four_style_contract(
        pni_out.overlays[0]
            .surface_chrome
            .expect("PresetNumberInput overlay chrome"),
        OverlayElevationTier::Menu,
        "PresetNumberInput",
    );

    // 7. ShortcutBar 溢出抽屉（OverlaySurface + Menu 阴影阶梯）。
    let sb_entries: Vec<ShortcutEntry> = (0..6)
        .map(|i| ShortcutEntry::new(format!("act.{i}"), format!("Action {i}"), "Ctrl+K"))
        .collect();
    let sb_desc = ShortcutBarDesc::new(Rect::new(0.0, 1044.0, 220.0, 36.0), sb_entries)
        .with_viewport(TALL_VIEWPORT);
    let sb_state = ShortcutBarState {
        overflow_open: true,
        ..ShortcutBarState::default()
    };
    let sb_out =
        emit_shortcut_bar_with_state(7, &sb_desc, ControlState::default(), &sb_state, None);
    assert_eq!(sb_out.overlays.len(), 1);
    assert_overlay_four_style_contract(
        sb_out.overlays[0]
            .surface_chrome
            .expect("ShortcutBar overflow overlay chrome"),
        OverlayElevationTier::Menu,
        "ShortcutBar",
    );

    // 8. Toolbar 溢出菜单（OverlaySurface + Menu 阴影阶梯）。
    let tb_items: Vec<ToolbarItem> = (0..8)
        .map(|i| ToolbarItem::button(i as u64 + 1, format!("Tool {i}")))
        .collect();
    let tb_desc =
        ToolbarDesc::new(Rect::new(20.0, 16.0, 160.0, 40.0), tb_items).with_viewport(TALL_VIEWPORT);
    let tb_layout = tb_desc.layout();
    let tb_state = ToolbarState {
        overflow_open: true,
        ..ToolbarState::new()
    };
    let tb_out =
        emit_toolbar_overflow_menu(&tb_desc, &tb_layout, &tb_state, ToolbarTokens::standard());
    assert_eq!(tb_out.overlays.len(), 1);
    assert_overlay_four_style_contract(
        tb_out.overlays[0]
            .surface_chrome
            .expect("Toolbar overflow overlay chrome"),
        OverlayElevationTier::Menu,
        "Toolbar",
    );
}
