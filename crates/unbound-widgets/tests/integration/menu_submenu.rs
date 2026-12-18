//! 菜单展开嵌套子行与可滚动主体测试。
//!
//! 测试按 `ArrowRight`、`ArrowLeft`、悬停与键入前缀的方式驱动 `open_path` 高亮，
//! 并在无 GPU 环境下验证夹紧后的几何位置与内嵌的 [`ScrollState`]。
//!

use unbound_math::{Rect, Vec2};
use unbound_widgets::ControlState;
use unbound_widgets::menu::{MenuDesc, MenuItem, MenuState, emit_menu};

fn nested() -> MenuDesc {
    MenuDesc::new(
        Rect::new(0.0, 0.0, 200.0, 90.0),
        vec![
            MenuItem::action("File").with_submenu(vec![
                MenuItem::action("New"),
                MenuItem::action("Open"),
                MenuItem::action("Recent").with_submenu(vec![MenuItem::action("a.txt")]),
            ]),
            MenuItem::action("Edit"),
        ],
    )
}

#[test]
fn arrow_right_opens_the_highlighted_submenu_and_arrow_left_closes_it() {
    let desc = nested();
    let mut state = MenuState::new();
    state.highlighted = Some(0);

    assert!(state.expand(&desc), "File has a submenu");
    assert_eq!(state.open_path, vec![0]);
    assert_eq!(state.open_items(&desc).len(), 3, "the nested level");

    // 第二次按 ArrowRight 打开更深一层的嵌套子菜单。
    state.highlighted = Some(2);
    assert!(state.expand(&desc));
    assert_eq!(state.open_path, vec![0, 2]);
    assert_eq!(state.open_items(&desc).len(), 1);

    // ArrowLeft 逐级退回并重新高亮父项。
    assert!(state.collapse());
    assert_eq!(state.open_path, vec![0]);
    assert_eq!(state.highlighted, Some(2));
    assert!(state.collapse());
    assert_eq!(state.open_path, Vec::<usize>::new());
    assert_eq!(state.highlighted, Some(0));
    assert!(!state.collapse(), "nothing is open at the root");
}

#[test]
fn hovering_a_submenu_row_expands_it_and_a_leaf_closes_it() {
    let desc = nested();
    let mut state = MenuState::new();

    state.hover(&desc, Vec2::new(10.0, 10.0));
    assert_eq!(state.open_path, vec![0], "hover opens like ArrowRight");

    state.hover(&desc, Vec2::new(10.0, 40.0));
    assert!(state.open_path.is_empty(), "a root leaf closes the submenu");
    assert_eq!(state.highlighted, Some(1));
}

#[test]
fn typeahead_selects_by_first_letter_and_skips_disabled_rows() {
    let desc = MenuDesc::new(
        Rect::new(0.0, 0.0, 200.0, 120.0),
        vec![
            MenuItem::action("File"),
            MenuItem::action("Edit"),
            MenuItem::action("View").disabled(),
            MenuItem::action("Export"),
        ],
    );
    let mut state = MenuState::new();

    assert_eq!(state.typeahead(&desc, 'e'), Some(1), "Edit comes first");
    assert_eq!(state.typeahead(&desc, 'E'), Some(3), "then Export, cycling");
    assert_eq!(state.typeahead(&desc, 'e'), Some(1), "wraps around");
    assert_eq!(
        state.typeahead(&desc, 'v'),
        Some(1),
        "View is disabled, so the highlight stays put"
    );
    assert_eq!(state.typeahead(&desc, 'f'), Some(0));
}

#[test]
fn a_menu_item_carries_an_icon_a_check_state_and_a_submenu() {
    let icon = unbound_widgets::WidgetIcon::external_texture(9);
    let item = MenuItem::action("Grid")
        .with_widget_icon(icon.clone())
        .checked(true)
        .with_submenu(vec![MenuItem::action("Compact")]);

    assert_eq!(item.widget_icon, icon);
    assert_eq!(item.checked, Some(true));
    assert!(item.has_submenu());
    assert_eq!(item.submenu.as_ref().map(Vec::len), Some(1));
    assert_eq!(MenuItem::action("Plain").checked, None);
}

#[test]
fn a_tall_menu_clamps_to_the_viewport_and_embeds_a_scroll_state() {
    let items = (0..20)
        .map(|index| MenuItem::action(format!("Row {index}")))
        .collect::<Vec<_>>();
    let mut desc = MenuDesc::new(Rect::new(0.0, 0.0, 200.0, 600.0), items);
    desc.viewport = Some(Rect::new(0.0, 0.0, 800.0, 200.0));
    assert_eq!(desc.content_height(), 740.0);

    assert!(desc.clamp_height(), "20 rows do not fit in 200px");
    assert_eq!(desc.rect.height(), 200.0);

    let mut state = MenuState::new();
    assert!(state.ensure_scroll(&desc));
    assert!(state.scroll.is_some(), "the body owns a ScrollState");

    state.scroll_by(&desc, Vec2::new(0.0, 100.0));
    assert_eq!(state.scroll_offset().y, 100.0);

    let output = emit_menu(1, 2, &desc, &state, ControlState::default()).0;
    // 表面底板迁入 SurfaceChrome 后，首行高亮胶囊位于索引 0，随滚动偏移一起移动。
    assert_eq!(output.surfaces.len(), 1);
    assert_eq!(output.primitives[0].local_pos[1], -98.0);
    // 20 行 * 3（背景 + 内容槽 + 选中指示条恒定槽位）+ 溢出态按需叠加滚动条 2 个稳定槽位（外框由 SurfaceChrome 解析）。
    assert_eq!(output.primitives.len(), 62);
    assert!(output.sub_hits.iter().any(|h| {
        h.node
            == unbound_widgets::scroll::scrollbar_thumb_node(
                1,
                unbound_widgets::scroll::ScrollbarAxis::Vertical,
            )
    }));
    assert!(output.sub_hits.iter().any(|h| {
        h.node
            == unbound_widgets::scroll::scrollbar_track_node(
                1,
                unbound_widgets::scroll::ScrollbarAxis::Vertical,
            )
    }));
}

#[test]
fn a_short_menu_needs_no_scroll_state() {
    let desc = nested();
    let mut state = MenuState::new();
    assert!(!state.ensure_scroll(&desc));
    assert!(state.scroll.is_none());
    assert_eq!(state.scroll_offset(), Vec2::ZERO);
    let output = emit_menu(1, 2, &desc, &state, ControlState::default()).0;
    assert!(!output.sub_hits.iter().any(|h| {
        h.node
            == unbound_widgets::scroll::scrollbar_thumb_node(
                1,
                unbound_widgets::scroll::ScrollbarAxis::Vertical,
            )
            || h.node
                == unbound_widgets::scroll::scrollbar_track_node(
                    1,
                    unbound_widgets::scroll::ScrollbarAxis::Vertical,
                )
    }));
}
