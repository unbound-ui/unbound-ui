//! lang-allow: 中文目录名与全拼/双拼/首字母检索行为测试样本
//! Spec #1477 切片 `[2/5]`：`AddressBar` 面包屑下拉内嵌瞬态搜索框与独立 `breadcrumb_dropdown_footer` 集成测试。

use unbound_input::{FocusId, KeyChord, TextInputMode};
use unbound_math::{Rect, Vec2};
use unbound_text::{GlyphQuad, PinyinConfig, SearchConfig, ShuangpinScheme, SpanColor};
use unbound_theme::Token;
use unbound_widgets::address_bar::{
    ADDRESS_BAR_HEIGHT, AddressBarDesc, AddressBarEvent, AddressBarHitKind, AddressBarState,
    BreadcrumbDropdownAnchor, BreadcrumbDropdownItem, PathSegment,
    address_bar_breadcrumb_dropdown_overlay_key, address_bar_owns_node, address_bar_sub_node,
    build_breadcrumb_dropdown_row_rich_text, compute_layout, emit_address_bar,
    emit_address_bar_chrome, emit_address_bar_chrome_with_shaper,
};
use unbound_widgets::input_dropdown::{
    InputDropdownFooter, InputDropdownShortcutItem, input_dropdown_keyboard_node,
    input_dropdown_shortcut_popover_key,
};
use unbound_widgets::text_input::TextInputEvent;
use unbound_widgets::{ControlState, SceneCollector};

fn sample_breadcrumb_items() -> Vec<BreadcrumbDropdownItem> {
    vec![
        BreadcrumbDropdownItem::new("Alpha Archive", "C:/Work/AlphaArchive"),
        BreadcrumbDropdownItem::new("文档中心", "C:/Work/文档中心"),
        BreadcrumbDropdownItem::new("项目方案", "C:/Work/项目方案"),
        BreadcrumbDropdownItem::new("Beta-Notes", "C:/Work/Beta-Notes"),
        BreadcrumbDropdownItem::new("材质球", "C:/Work/材质球"),
    ]
}

fn sample_bdd_footer() -> InputDropdownFooter {
    InputDropdownFooter::new()
        .with_caption("Type to filter subfolders")
        .with_shortcut_popover_title("Breadcrumb shortcuts")
        .with_shortcuts(vec![
            InputDropdownShortcutItem::new("Filter", "Ctrl+F"),
            InputDropdownShortcutItem::new("Navigate", "Up+Down"),
            InputDropdownShortcutItem::new("Open", "Enter"),
            InputDropdownShortcutItem::new("Clear or close", "Esc"),
        ])
}

fn sample_edit_footer() -> InputDropdownFooter {
    InputDropdownFooter::new()
        .with_caption("Path history")
        .with_shortcuts(vec![InputDropdownShortcutItem::new("Focus", "Ctrl+L")])
}

fn sample_address_bar_desc() -> AddressBarDesc {
    AddressBarDesc::with_path_segments(
        Rect::new(0.0, 0.0, 680.0, ADDRESS_BAR_HEIGHT),
        "C:/Work",
        vec![
            PathSegment::new("This PC", "virtual://this-pc").with_subfolders(true),
            PathSegment::new("Local Disk (C:)", "C:/").with_subfolders(true),
            PathSegment::new("Work", "C:/Work").with_subfolders(true),
        ],
    )
    .with_breadcrumb_dropdown_items(sample_breadcrumb_items())
    .with_breadcrumb_dropdown_footer(sample_bdd_footer())
    .with_dropdown_footer(sample_edit_footer())
    .with_viewport(Rect::new(0.0, 0.0, 1280.0, 720.0))
}

#[test]
fn breadcrumb_dropdown_search_is_hidden_by_default_and_footer_is_decoupled_from_edit_footer() {
    let desc = sample_address_bar_desc();
    let layout = compute_layout(&desc);
    let mut state = AddressBarState::new();
    state.open_breadcrumb_dropdown(BreadcrumbDropdownAnchor::Segment(2));

    // 1. 刚打开面包屑下拉时搜索框默认隐藏（0 高度），且独立 Footer 已计入布局。
    assert!(!state.is_breadcrumb_dropdown_search_open());
    let bdd_initial = layout
        .compute_breadcrumb_dropdown_layout_for_state(&desc, &state)
        .expect("breadcrumb dropdown layout");
    assert!(bdd_initial.search_box_rect.is_none());
    assert!(bdd_initial.footer_rect.is_some());
    assert_eq!(bdd_initial.visible_items.len(), 5);

    // 2. 验证与编辑态 dropdown_footer 解耦：关闭编辑态 dropdown_footer 不影响面包屑 Footer。
    let mut desc_no_edit_footer = desc.clone();
    desc_no_edit_footer.dropdown_footer = None;
    let bdd_still_has_footer = layout
        .compute_breadcrumb_dropdown_layout_for_state(&desc_no_edit_footer, &state)
        .expect("breadcrumb dropdown layout without edit footer");
    assert!(bdd_still_has_footer.footer_rect.is_some());

    // 3. 悬停面包屑 Footer 键盘图标应弹出二级立体键帽快捷键浮层（nested_level == 1）。
    let _ = state.update_dropdown_hover(&desc, Vec2::new(0.0, 0.0), 1000);
    let kb_rect = state.breadcrumb_dropdown_footer_keyboard_rect;
    assert!(!kb_rect.is_empty());
    assert!(state.update_dropdown_hover(&desc, kb_rect.center(), 1010));
    assert!(state.breadcrumb_dropdown_shortcut_popover.open);
    assert!(!state.dropdown_shortcut_popover.open);
    assert!(
        state.owns_popup_point(
            &desc,
            state
                .breadcrumb_dropdown_shortcut_popover
                .popover_rect
                .center()
        )
    );

    let out = emit_address_bar_chrome(77, &desc, &state, ControlState::default());
    assert_eq!(out.overlays.len(), 2);
    assert_eq!(out.overlays[0].nested_level, 0);
    assert_eq!(out.overlays[1].nested_level, 1);

    // 4. 节点归属函数识别面包屑浮层、搜索框、键盘按钮与二级快捷键浮层节点。
    let bdd_key = address_bar_breadcrumb_dropdown_overlay_key(77);
    assert!(address_bar_owns_node(77, bdd_key, &desc, &state));
    assert!(address_bar_owns_node(
        77,
        address_bar_sub_node(77, AddressBarHitKind::BreadcrumbDropdownSearchBox),
        &desc,
        &state
    ));
    assert!(address_bar_owns_node(
        77,
        input_dropdown_keyboard_node(bdd_key),
        &desc,
        &state
    ));
    assert!(address_bar_owns_node(
        77,
        input_dropdown_shortcut_popover_key(bdd_key),
        &desc,
        &state
    ));
}

#[test]
fn typing_char_ime_preedit_and_ctrl_f_open_search_box_with_active_text_input_mode() {
    let desc = sample_address_bar_desc();
    let layout = compute_layout(&desc);
    let sb_focus_id = FocusId::new(address_bar_sub_node(
        88,
        AddressBarHitKind::BreadcrumbDropdownSearchBox,
    ));

    // 1. 搜索框隐藏时不应声明 TextInputMode::Active。
    let mut state = AddressBarState::new();
    state.open_breadcrumb_dropdown(BreadcrumbDropdownAnchor::Segment(2));
    let mut c_hidden = SceneCollector::new(1);
    c_hidden.push(
        88,
        emit_address_bar(88, &desc, &state, ControlState::default(), &[]),
    );
    assert_eq!(
        c_hidden.focus_tree().text_input_mode(sb_focus_id),
        TextInputMode::None
    );

    // 2. 任意可打印字符立即展开搜索框并吞入首字符，同时声明 TextInputMode::Active。
    let h_before = layout
        .compute_breadcrumb_dropdown_layout_for_state(&desc, &state)
        .expect("layout before typing")
        .popup_rect
        .height();
    assert!(state.handle_key(&desc, KeyChord::character('b')));
    assert!(state.is_breadcrumb_dropdown_search_open());
    assert_eq!(state.breadcrumb_dropdown_search_query(), "b");
    let bdd_open = layout
        .compute_breadcrumb_dropdown_layout_for_state(&desc, &state)
        .expect("layout after typing");
    assert!(bdd_open.search_box_rect.is_some());
    assert!(bdd_open.popup_rect.height() > 0.0);
    assert!(h_before > 0.0);

    let mut c_open = SceneCollector::new(1);
    c_open.push(
        88,
        emit_address_bar(88, &desc, &state, ControlState::default(), &[]),
    );
    assert!(
        c_open
            .focus_tree()
            .text_input_mode(sb_focus_id)
            .is_ime_allowed()
    );

    // 3. IME 预编辑事件直接触发搜索框展开并隔离 Enter 提交。
    state.open_breadcrumb_dropdown(BreadcrumbDropdownAnchor::Segment(2));
    assert!(!state.is_breadcrumb_dropdown_search_open());
    let preedit_out = state.handle_text_event(
        &desc,
        &TextInputEvent::ImePreedit {
            text: "wen".to_owned(),
            cursor: Some(3),
        },
    );
    assert!(preedit_out.changed);
    assert!(state.is_breadcrumb_dropdown_search_open());
    assert_eq!(
        state.breadcrumb_dropdown_search_core.preedit(),
        Some((0, 3))
    );
    // IME 组合态下按 Enter 绝不提交条目。
    assert!(!state.handle_key(&desc, KeyChord::named("Enter")));
    assert!(state.is_breadcrumb_dropdown_open());
    assert!(state.drain_events().is_empty());

    // 提交 IME 文本后正常过滤并可回车提交。
    let _ = state.handle_text_event(
        &desc,
        &TextInputEvent::ImeCommit {
            text: "文档".to_owned(),
        },
    );
    assert_eq!(state.breadcrumb_dropdown_search_core.preedit(), None);
    assert_eq!(state.breadcrumb_dropdown_search_query(), "文档");

    // 4. FIND_OPEN 命令立即展开空搜索框。
    state.open_breadcrumb_dropdown(BreadcrumbDropdownAnchor::Segment(2));
    assert!(!state.is_breadcrumb_dropdown_search_open());
    assert!(
        state
            .handle_command(
                &desc,
                &unbound_input::CommandId::new(unbound_input::builtin_commands::FIND_OPEN),
            )
            .handled
    );
    assert!(state.is_breadcrumb_dropdown_search_open());
    assert_eq!(state.breadcrumb_dropdown_search_query(), "");
}

#[test]
fn search_matcher_pinyin_shuangpin_highlights_and_original_index_return() {
    let mut desc = sample_address_bar_desc();
    // 显式指定小鹤双拼配置（隔离全局静态槽位，避免并发单测相互干扰）。
    desc.search_config = SearchConfig::new()
        .with_pinyin_config(PinyinConfig::new().with_scheme(ShuangpinScheme::Xiaohe));
    let layout = compute_layout(&desc);
    let mut state = AddressBarState::new();
    state.open_breadcrumb_dropdown(BreadcrumbDropdownAnchor::Segment(2));

    // 1. 全拼匹配 "wendang" -> 命中原始索引 1 ("文档中心") 并生成有效高亮区间。
    for ch in "wendang".chars() {
        assert!(state.handle_key(&desc, KeyChord::character(ch)));
    }
    let resolved = state.resolve_breadcrumb_dropdown_items(&desc);
    assert_eq!(resolved.len(), 1);
    assert_eq!(resolved[0].original_index, 1);
    assert_eq!(resolved[0].item.label, "文档中心");
    assert!(!resolved[0].label_char_ranges.is_empty());

    // 验证 build_highlight_spans 产出的富文本包含主题主色高亮片段。
    let rich = build_breadcrumb_dropdown_row_rich_text(
        Rect::new(0.0, 0.0, 240.0, 32.0),
        &resolved[0],
        14.0,
        2,
    );
    assert!(
        rich.spans
            .iter()
            .any(|s| s.color == SpanColor::Token(Token::PRIMARY))
    );

    // 点击过滤后的首行必须回传原始索引 1 与路径 "C:/Work/文档中心"。
    let bdd = layout
        .compute_breadcrumb_dropdown_layout_for_state(&desc, &state)
        .expect("filtered layout");
    assert_eq!(bdd.visible_items.len(), 1);
    assert_eq!(bdd.visible_items[0].0, 1);
    let row_center = bdd.visible_items[0].1.center();
    assert!(state.handle_click(&desc, row_center));
    assert!(!state.is_breadcrumb_dropdown_open());
    assert!(!state.is_breadcrumb_dropdown_search_open());
    assert_eq!(state.breadcrumb_dropdown_search_query(), "");
    assert_eq!(
        state.drain_events(),
        vec![AddressBarEvent::BreadcrumbDropdownItemSelected {
            anchor: BreadcrumbDropdownAnchor::Segment(2),
            index: 1,
            path: "C:/Work/文档中心".to_owned(),
        }]
    );

    // 2. 小鹤双拼匹配 "cdviqq"（材质球：cai=cd, zhi=vi, qiu=qq）并回车回传原始索引 4。
    state.open_breadcrumb_dropdown(BreadcrumbDropdownAnchor::Segment(2));
    for ch in "cdviqq".chars() {
        assert!(state.handle_key(&desc, KeyChord::character(ch)));
    }
    let resolved_sp = state.resolve_breadcrumb_dropdown_items(&desc);
    assert_eq!(resolved_sp.len(), 1);
    assert_eq!(resolved_sp[0].original_index, 4);
    assert!(!resolved_sp[0].label_char_ranges.is_empty());
    assert!(state.handle_key(&desc, KeyChord::named("Enter")));
    assert_eq!(
        state.drain_events(),
        vec![AddressBarEvent::BreadcrumbDropdownItemSelected {
            anchor: BreadcrumbDropdownAnchor::Segment(2),
            index: 4,
            path: "C:/Work/材质球".to_owned(),
        }]
    );

    // 3. 拼音首字母匹配 "xmfa"（项目方案）并回车回传原始索引 2。
    state.open_breadcrumb_dropdown(BreadcrumbDropdownAnchor::Segment(2));
    for ch in "xmfa".chars() {
        assert!(state.handle_key(&desc, KeyChord::character(ch)));
    }
    let resolved_init = state.resolve_breadcrumb_dropdown_items(&desc);
    assert!(!resolved_init.is_empty());
    assert_eq!(resolved_init[0].original_index, 2);
    assert!(state.handle_key(&desc, KeyChord::named("Enter")));
    assert_eq!(
        state.drain_events(),
        vec![AddressBarEvent::BreadcrumbDropdownItemSelected {
            anchor: BreadcrumbDropdownAnchor::Segment(2),
            index: 2,
            path: "C:/Work/项目方案".to_owned(),
        }]
    );

    // 4. 连接符容错匹配 "betanotes" -> 命中原始索引 3 ("Beta-Notes")。
    state.open_breadcrumb_dropdown(BreadcrumbDropdownAnchor::Segment(2));
    for ch in "betanotes".chars() {
        assert!(state.handle_key(&desc, KeyChord::character(ch)));
    }
    let resolved_sep = state.resolve_breadcrumb_dropdown_items(&desc);
    assert_eq!(resolved_sep.len(), 1);
    assert_eq!(resolved_sep[0].original_index, 3);
    assert!(!resolved_sep[0].label_char_ranges.is_empty());

    // 5. 无匹配时展示清晰空状态，按 Enter 不得误选条目。
    state.open_breadcrumb_dropdown(BreadcrumbDropdownAnchor::Segment(2));
    for ch in "zzzzzz".chars() {
        assert!(state.handle_key(&desc, KeyChord::character(ch)));
    }
    let bdd_empty = layout
        .compute_breadcrumb_dropdown_layout_for_state(&desc, &state)
        .expect("no-match layout");
    assert!(bdd_empty.visible_items.is_empty());
    assert!(bdd_empty.empty_rect.is_some());
    assert_eq!(
        desc.effective_breadcrumb_dropdown_empty_label(state.is_breadcrumb_dropdown_filtering()),
        "No matches"
    );
    let mut shaped_texts = Vec::new();
    let _ = emit_address_bar_chrome_with_shaper(
        99,
        &desc,
        &state,
        ControlState::default(),
        |text, pos, size| {
            shaped_texts.push(text.to_owned());
            vec![GlyphQuad {
                rect: Rect::new(pos.x, pos.y, text.len() as f32 * 7.0, size),
                uv: [0.0, 0.0, 1.0, 1.0],
                layer: 0,
                msdf: false,
                color: false,
                phase: 0,
            }]
        },
    );
    assert!(shaped_texts.iter().any(|t| t == "No matches"));
    let _ = state.handle_key(&desc, KeyChord::named("Enter"));
    assert!(state.is_breadcrumb_dropdown_open());
    assert!(state.drain_events().is_empty());
}

#[test]
fn backspace_auto_hides_two_stage_escape_and_close_resets_transient_state() {
    let desc = sample_address_bar_desc();
    let mut state = AddressBarState::new();
    state.open_breadcrumb_dropdown(BreadcrumbDropdownAnchor::Root);

    // 1. Backspace 删空搜索词时自动重新隐藏搜索框并恢复全量列表。
    assert!(state.handle_key(&desc, KeyChord::character('a')));
    assert!(state.is_breadcrumb_dropdown_search_open());
    assert!(state.resolve_breadcrumb_dropdown_items(&desc).len() < 5);

    assert!(state.handle_key(&desc, KeyChord::named("Backspace")));
    assert!(!state.is_breadcrumb_dropdown_search_open());
    assert_eq!(state.breadcrumb_dropdown_search_query(), "");
    assert!(state.is_breadcrumb_dropdown_open());
    assert_eq!(state.resolve_breadcrumb_dropdown_items(&desc).len(), 5);

    // 2. Esc 严格两段退栈：第一段清空并隐藏搜索框（下拉保持打开），第二段关闭下拉。
    assert!(state.handle_key(&desc, KeyChord::character('b')));
    assert!(state.is_breadcrumb_dropdown_search_open());
    assert!(state.handle_key(&desc, KeyChord::named("Escape")));
    assert!(!state.is_breadcrumb_dropdown_search_open());
    assert_eq!(state.breadcrumb_dropdown_search_query(), "");
    assert!(state.is_breadcrumb_dropdown_open());
    assert_eq!(state.resolve_breadcrumb_dropdown_items(&desc).len(), 5);

    assert!(state.handle_key(&desc, KeyChord::named("Escape")));
    assert!(!state.is_breadcrumb_dropdown_open());

    // 3. FIND_OPEN 命令展开空搜索框后同样遵循两段 Esc 退栈。
    state.open_breadcrumb_dropdown(BreadcrumbDropdownAnchor::Root);
    assert!(
        state
            .handle_command(
                &desc,
                &unbound_input::CommandId::new(unbound_input::builtin_commands::FIND_OPEN),
            )
            .handled
    );
    assert!(state.is_breadcrumb_dropdown_search_open());
    assert!(state.handle_key(&desc, KeyChord::named("Escape")));
    assert!(!state.is_breadcrumb_dropdown_search_open());
    assert!(state.is_breadcrumb_dropdown_open());
    assert!(state.handle_key(&desc, KeyChord::named("Escape")));
    assert!(!state.is_breadcrumb_dropdown_open());

    // 4. 外部点击 outside_dismiss 自动清空瞬态搜索词、关闭下拉与二级快捷键浮层。
    state.open_breadcrumb_dropdown(BreadcrumbDropdownAnchor::Root);
    assert!(state.handle_key(&desc, KeyChord::character('a')));
    let _ = state.update_dropdown_hover(&desc, Vec2::new(0.0, 0.0), 2000);
    let kb_center = state.breadcrumb_dropdown_footer_keyboard_rect.center();
    assert!(state.update_dropdown_hover(&desc, kb_center, 2010));
    assert!(state.breadcrumb_dropdown_shortcut_popover.open);

    assert!(state.outside_dismiss(2100));
    assert!(!state.is_breadcrumb_dropdown_open());
    assert!(!state.is_breadcrumb_dropdown_search_open());
    assert_eq!(state.breadcrumb_dropdown_search_query(), "");
    assert!(!state.breadcrumb_dropdown_shortcut_popover.open);
}

#[test]
fn breadcrumb_dropdown_anchors_selection_indicator_on_current_and_keeps_temp_highlight_subtle() {
    let mut items = sample_breadcrumb_items();
    items[1] = items[1].clone().with_current(true);
    let desc = AddressBarDesc::with_path_segments(
        Rect::new(0.0, 0.0, 680.0, ADDRESS_BAR_HEIGHT),
        "C:/Work",
        vec![
            PathSegment::new("This PC", "virtual://this-pc").with_subfolders(true),
            PathSegment::new("Work", "C:/Work").with_subfolders(true),
        ],
    )
    .with_breadcrumb_dropdown_items(items)
    .with_viewport(Rect::new(0.0, 0.0, 1280.0, 720.0));

    let mut state = AddressBarState::new();
    state.open_breadcrumb_dropdown(BreadcrumbDropdownAnchor::Segment(1));
    // 键盘移动到非当前目录项（index 0）作为临时高亮。
    state.breadcrumb_dropdown_highlighted = Some(0);

    let out = emit_address_bar_chrome(91, &desc, &state, ControlState::default());
    let ov = &out.overlays[0];

    let visible_pills: Vec<_> = ov
        .primitives
        .iter()
        .filter(|p| {
            p.fill_token_or_uv == u32::from(Token::PRIMARY.raw())
                && (p.size[0] - 3.0).abs() < 1e-4
                && p.opacity() > 0.5
        })
        .collect();
    assert_eq!(
        visible_pills.len(),
        1,
        "only the persistent is_current row should show a visible selection indicator pill"
    );

    let nav_selected_rows = ov
        .primitives
        .iter()
        .filter(|p| p.fill_token_or_uv == u32::from(Token::NAV_SELECTED.raw()))
        .count();
    let hover_rows = ov
        .primitives
        .iter()
        .filter(|p| p.fill_token_or_uv == u32::from(Token::HOVER.raw()))
        .count();
    assert_eq!(nav_selected_rows, 1);
    assert_eq!(hover_rows, 1);
}
