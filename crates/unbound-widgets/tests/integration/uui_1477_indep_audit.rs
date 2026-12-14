//! lang-allow: 独立测试审计：面包屑下拉、Menu typeahead 与 ShortcutBar 中文拼音及边界测试样本
//! Spec #1477 独立测试子 Agent 增补审计套件（覆盖边界值、状态机异常与 6 套双拼实时切换）。

use std::sync::{Mutex, MutexGuard};

use unbound_input::KeyChord;
use unbound_math::{Rect, Vec2};
use unbound_text::{
    PinyinConfig, SearchConfig, ShuangpinScheme, global_pinyin_config, global_pinyin_epoch,
    set_global_pinyin_config, set_global_shuangpin_scheme,
};
use unbound_widgets::address_bar::{
    ADDRESS_BAR_HEIGHT, AddressBarDesc, AddressBarEvent, AddressBarHitKind, AddressBarState,
    BreadcrumbDropdownAnchor, BreadcrumbDropdownItem, PathSegment, compute_layout,
};
use unbound_widgets::input_dropdown::{InputDropdownFooter, InputDropdownShortcutItem};
use unbound_widgets::menu::{MenuDesc, MenuItem, MenuState};
use unbound_widgets::shortcut_bar::{KeybindingManagerState, ShortcutEntry};
use unbound_widgets::text_input::TextInputEvent;

/// 串行化依赖全局拼音配置的独立测试用例，退出（含 panic）时自动恢复原配置。
static INDEP_GLOBAL_PINYIN_LOCK: Mutex<()> = Mutex::new(());

struct GlobalPinyinGuard {
    previous: PinyinConfig,
    _lock: MutexGuard<'static, ()>,
}

impl GlobalPinyinGuard {
    fn lock() -> Self {
        let lock = INDEP_GLOBAL_PINYIN_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let previous = global_pinyin_config();
        set_global_pinyin_config(PinyinConfig::new());
        Self {
            previous,
            _lock: lock,
        }
    }
}

impl Drop for GlobalPinyinGuard {
    fn drop(&mut self) {
        set_global_pinyin_config(self.previous);
    }
}

fn sample_items() -> Vec<BreadcrumbDropdownItem> {
    vec![
        BreadcrumbDropdownItem::new("Alpha Archive", "C:/Work/AlphaArchive"),
        BreadcrumbDropdownItem::new("文档中心", "C:/Work/文档中心"),
        BreadcrumbDropdownItem::new("Alpha Notes", "C:/Work/AlphaNotes"),
        BreadcrumbDropdownItem::new("Beta-Notes", "C:/Work/Beta-Notes"),
        BreadcrumbDropdownItem::new("Zeta Vault", "C:/Work/ZetaVault"),
    ]
}

fn sample_bdd_footer() -> InputDropdownFooter {
    InputDropdownFooter::new()
        .with_caption("Type to filter subfolders")
        .with_shortcut_popover_title("Breadcrumb shortcuts")
        .with_shortcuts(vec![
            InputDropdownShortcutItem::new("Filter", "Ctrl+F"),
            InputDropdownShortcutItem::new("Open", "Enter"),
        ])
}

fn sample_edit_footer() -> InputDropdownFooter {
    InputDropdownFooter::new()
        .with_caption("Path history")
        .with_shortcut_popover_title("History shortcuts")
        .with_shortcuts(vec![InputDropdownShortcutItem::new("Focus", "Ctrl+L")])
}

fn sample_desc() -> AddressBarDesc {
    AddressBarDesc::with_path_segments(
        Rect::new(0.0, 0.0, 680.0, ADDRESS_BAR_HEIGHT),
        "C:/Work",
        vec![
            PathSegment::new("This PC", "virtual://this-pc").with_subfolders(true),
            PathSegment::new("Local Disk (C:)", "C:/").with_subfolders(true),
            PathSegment::new("Work", "C:/Work").with_subfolders(true),
        ],
    )
    .with_breadcrumb_dropdown_items(sample_items())
    .with_breadcrumb_dropdown_footer(sample_bdd_footer())
    .with_dropdown_footer(sample_edit_footer())
    .with_history_paths(vec!["C:/Work/AlphaArchive".to_owned()])
    .with_viewport(Rect::new(0.0, 0.0, 1280.0, 720.0))
}

#[test]
fn breadcrumb_dropdown_empty_list_typing_and_backspace_recovery() {
    let desc = sample_desc()
        .with_breadcrumb_dropdown_items(Vec::new())
        .with_breadcrumb_dropdown_empty_label("No subfolders");
    let layout = compute_layout(&desc);
    let mut state = AddressBarState::new();
    state.open_breadcrumb_dropdown(BreadcrumbDropdownAnchor::Segment(2));

    // 空列表打开时键入字符：展开搜索框，但仍保留原始空列表文案（非 "No matches"）。
    assert!(state.handle_key(&desc, KeyChord::character('a')));
    assert!(state.is_breadcrumb_dropdown_search_open());
    assert!(state.is_breadcrumb_dropdown_filtering());
    assert_eq!(state.breadcrumb_dropdown_search_query(), "a");
    assert!(state.resolve_breadcrumb_dropdown_items(&desc).is_empty());
    assert_eq!(state.breadcrumb_dropdown_highlighted, None);
    assert_eq!(
        desc.effective_breadcrumb_dropdown_empty_label(state.is_breadcrumb_dropdown_filtering()),
        "No subfolders"
    );

    let bdd = layout
        .compute_breadcrumb_dropdown_layout_for_state(&desc, &state)
        .expect("empty breadcrumb dropdown layout");
    assert!(bdd.search_box_rect.is_some());
    assert!(bdd.visible_items.is_empty());
    assert!(bdd.empty_rect.is_some());

    // 空列表下方向键与回车均不得误触发导航或崩溃。
    assert!(!state.handle_key(&desc, KeyChord::named("ArrowDown")));
    assert!(!state.handle_key(&desc, KeyChord::named("ArrowUp")));
    assert!(state.handle_key(&desc, KeyChord::named("Enter")));
    assert!(state.is_breadcrumb_dropdown_open());
    assert!(state.drain_events().is_empty());

    // Backspace 删空后自动收起搜索框，下拉本体保持展开。
    assert!(state.handle_key(&desc, KeyChord::named("Backspace")));
    assert!(!state.is_breadcrumb_dropdown_search_open());
    assert!(state.is_breadcrumb_dropdown_open());
}

#[test]
fn breadcrumb_dropdown_ime_empty_preedit_and_cancel_paths() {
    let desc = sample_desc();
    let mut state = AddressBarState::new();
    state.open_breadcrumb_dropdown(BreadcrumbDropdownAnchor::Segment(2));

    // 1. 搜索框未展开时，空 ImePreedit 与空 ImeCommit 不得误展开搜索框。
    let empty_pre = state.handle_text_event(
        &desc,
        &TextInputEvent::ImePreedit {
            text: String::new(),
            cursor: None,
        },
    );
    assert!(!empty_pre.changed);
    assert!(!state.is_breadcrumb_dropdown_search_open());
    assert_eq!(state.breadcrumb_dropdown_search_core.preedit(), None);

    let empty_commit = state.handle_text_event(
        &desc,
        &TextInputEvent::ImeCommit {
            text: String::new(),
        },
    );
    assert!(!empty_commit.changed);
    assert!(!state.is_breadcrumb_dropdown_search_open());

    // 2. IME 预编辑展开后经由 ImeCancel 取消：退出组合态、清空词并恢复全量列表。
    let pre = state.handle_text_event(
        &desc,
        &TextInputEvent::ImePreedit {
            text: "wen".to_owned(),
            cursor: Some(3),
        },
    );
    assert!(pre.changed);
    assert!(state.is_breadcrumb_dropdown_search_open());
    assert_eq!(
        state.breadcrumb_dropdown_search_core.preedit(),
        Some((0, 3))
    );

    let cancel = state.handle_text_event(&desc, &TextInputEvent::ImeCancel);
    assert!(cancel.changed);
    assert_eq!(state.breadcrumb_dropdown_search_core.preedit(), None);
    assert_eq!(state.breadcrumb_dropdown_search_query(), "");
    assert!(!state.is_breadcrumb_dropdown_filtering());
    assert_eq!(state.resolve_breadcrumb_dropdown_items(&desc).len(), 5);
    assert_eq!(state.breadcrumb_dropdown_highlighted, None);

    // 取消后 Esc 两段退栈仍保持确定行为。
    assert!(state.handle_key(&desc, KeyChord::named("Escape")));
    assert!(!state.is_breadcrumb_dropdown_search_open());
    assert!(state.is_breadcrumb_dropdown_open());
    assert!(state.handle_key(&desc, KeyChord::named("Escape")));
    assert!(!state.is_breadcrumb_dropdown_open());

    // 3. IME 预编辑期间收到空 preedit（宿主输入法清空候选串）：清空查询并恢复全量列表，
    //    随后 Esc 优先退出空组合态 -> 再按 Esc 隐藏搜索框 -> 再按 Esc 关闭下拉。
    state.open_breadcrumb_dropdown(BreadcrumbDropdownAnchor::Segment(2));
    let _ = state.handle_text_event(
        &desc,
        &TextInputEvent::ImePreedit {
            text: "alpha".to_owned(),
            cursor: Some(5),
        },
    );
    assert!(state.resolve_breadcrumb_dropdown_items(&desc).len() < 5);

    let cleared = state.handle_text_event(
        &desc,
        &TextInputEvent::ImePreedit {
            text: String::new(),
            cursor: None,
        },
    );
    assert!(cleared.changed);
    assert_eq!(state.breadcrumb_dropdown_search_query(), "");
    assert!(!state.is_breadcrumb_dropdown_filtering());
    assert_eq!(state.resolve_breadcrumb_dropdown_items(&desc).len(), 5);
    assert_eq!(state.breadcrumb_dropdown_highlighted, None);

    assert!(state.handle_key(&desc, KeyChord::named("Escape")));
    assert_eq!(state.breadcrumb_dropdown_search_core.preedit(), None);
    assert!(state.is_breadcrumb_dropdown_search_open());
    assert!(state.handle_key(&desc, KeyChord::named("Escape")));
    assert!(!state.is_breadcrumb_dropdown_search_open());
    assert!(state.is_breadcrumb_dropdown_open());
    assert!(state.handle_key(&desc, KeyChord::named("Escape")));
    assert!(!state.is_breadcrumb_dropdown_open());
}

#[test]
fn breadcrumb_dropdown_filter_selection_clamp_and_arrow_wraparound() {
    let desc = sample_desc();
    let mut state = AddressBarState::new();
    state.open_breadcrumb_dropdown(BreadcrumbDropdownAnchor::Segment(2));

    // 先把高亮移动到最后一个原始条目（index 4: "Zeta Vault"）。
    assert!(state.handle_key(&desc, KeyChord::named("ArrowUp")));
    assert_eq!(state.breadcrumb_dropdown_highlighted, Some(4));

    // 键入 "alpha" 过滤仅剩 2 项（原始索引 0 与 2）；高亮必须自动钳位到过滤首项，不再停留于 4。
    for ch in "alpha".chars() {
        assert!(state.handle_key(&desc, KeyChord::character(ch)));
    }
    let resolved = state.resolve_breadcrumb_dropdown_items(&desc);
    assert_eq!(resolved.len(), 2);
    let first_orig = resolved[0].original_index;
    let second_orig = resolved[1].original_index;
    assert_ne!(first_orig, 4);
    assert_ne!(second_orig, 4);
    assert_eq!(state.breadcrumb_dropdown_highlighted, Some(first_orig));

    // ArrowDown / ArrowUp 在过滤结果集内首尾环绕。
    assert!(state.handle_key(&desc, KeyChord::named("ArrowDown")));
    assert_eq!(state.breadcrumb_dropdown_highlighted, Some(second_orig));
    assert!(state.handle_key(&desc, KeyChord::named("ArrowDown")));
    assert_eq!(state.breadcrumb_dropdown_highlighted, Some(first_orig));
    assert!(state.handle_key(&desc, KeyChord::named("ArrowUp")));
    assert_eq!(state.breadcrumb_dropdown_highlighted, Some(second_orig));

    // ADDRESS_BAR_NEXT_CANDIDATE / ADDRESS_BAR_PREV_CANDIDATE 同样在过滤集内环绕。
    assert!(
        state
            .handle_command(
                &desc,
                &unbound_input::CommandId::new(
                    unbound_input::builtin_commands::ADDRESS_BAR_NEXT_CANDIDATE
                ),
            )
            .handled
    );
    assert_eq!(state.breadcrumb_dropdown_highlighted, Some(first_orig));
    assert!(
        state
            .handle_command(
                &desc,
                &unbound_input::CommandId::new(
                    unbound_input::builtin_commands::ADDRESS_BAR_PREV_CANDIDATE
                ),
            )
            .handled
    );
    assert_eq!(state.breadcrumb_dropdown_highlighted, Some(second_orig));

    // 模拟外部状态注入越界高亮下标（Some(99)）：ArrowDown 钳位到过滤首项，Enter 亦安全回退至过滤首项。
    state.breadcrumb_dropdown_highlighted = Some(99);
    assert!(state.handle_key(&desc, KeyChord::named("ArrowDown")));
    assert_eq!(state.breadcrumb_dropdown_highlighted, Some(first_orig));

    state.breadcrumb_dropdown_highlighted = Some(99);
    assert!(state.handle_key(&desc, KeyChord::named("Enter")));
    assert_eq!(
        state.drain_events(),
        vec![AddressBarEvent::BreadcrumbDropdownItemSelected {
            anchor: BreadcrumbDropdownAnchor::Segment(2),
            index: first_orig,
            path: desc.breadcrumb_dropdown_items[first_orig].path.clone(),
        }]
    );
}

#[test]
fn breadcrumb_dropdown_zero_match_enter_never_navigates() {
    let desc = sample_desc();
    let mut state = AddressBarState::new();
    state.open_breadcrumb_dropdown(BreadcrumbDropdownAnchor::Segment(2));

    for ch in "unmatched_xyz_000".chars() {
        assert!(state.handle_key(&desc, KeyChord::character(ch)));
    }
    assert!(state.resolve_breadcrumb_dropdown_items(&desc).is_empty());
    assert_eq!(state.breadcrumb_dropdown_highlighted, None);
    assert!(!state.handle_key(&desc, KeyChord::named("ArrowDown")));
    assert!(!state.handle_key(&desc, KeyChord::named("ArrowUp")));

    // 即使残留陈旧高亮索引，过滤 0 项时回车也绝不得误触发导航。
    state.breadcrumb_dropdown_highlighted = Some(0);
    assert!(state.handle_key(&desc, KeyChord::named("Enter")));
    assert!(state.is_breadcrumb_dropdown_open());
    assert!(state.drain_events().is_empty());
}

#[test]
fn breadcrumb_dropdown_click_filtered_non_first_item_and_search_box() {
    let desc = sample_desc();
    let layout = compute_layout(&desc);
    let mut state = AddressBarState::new();
    state.open_breadcrumb_dropdown(BreadcrumbDropdownAnchor::Segment(1));

    // 过滤 "notes" -> 命中原始索引 2 ("Alpha Notes") 与 3 ("Beta-Notes")。
    for ch in "notes".chars() {
        assert!(state.handle_key(&desc, KeyChord::character(ch)));
    }
    let resolved = state.resolve_breadcrumb_dropdown_items(&desc);
    assert_eq!(resolved.len(), 2);

    let bdd = layout
        .compute_breadcrumb_dropdown_layout_for_state(&desc, &state)
        .expect("filtered layout");
    assert_eq!(bdd.visible_items.len(), 2);

    // 点击搜索框自身应保持展开且不触发导航事件。
    let sb_center = bdd.search_box_rect.expect("search box rect").center();
    assert_eq!(
        state.hit_test(&desc, sb_center),
        Some(AddressBarHitKind::BreadcrumbDropdownSearchBox)
    );
    assert!(state.handle_click(&desc, sb_center));
    assert!(state.is_breadcrumb_dropdown_open());
    assert!(state.is_breadcrumb_dropdown_search_open());
    assert!(state.drain_events().is_empty());

    // 点击过滤列表中的第 2 行（非首行），精确回传原始 index 与 path。
    let (second_orig_idx, second_row_rect) = bdd.visible_items[1];
    assert_eq!(second_orig_idx, resolved[1].original_index);
    assert!(state.handle_click(&desc, second_row_rect.center()));
    assert!(!state.is_breadcrumb_dropdown_open());
    assert!(!state.is_breadcrumb_dropdown_search_open());
    assert_eq!(
        state.drain_events(),
        vec![AddressBarEvent::BreadcrumbDropdownItemSelected {
            anchor: BreadcrumbDropdownAnchor::Segment(1),
            index: second_orig_idx,
            path: desc.breadcrumb_dropdown_items[second_orig_idx].path.clone(),
        }]
    );
}

#[test]
fn breadcrumb_dropdown_multi_char_mid_cursor_backspace_until_empty() {
    let desc = sample_desc();
    let mut state = AddressBarState::new();
    state.open_breadcrumb_dropdown(BreadcrumbDropdownAnchor::Segment(2));

    // 连续键入 "abc"。
    for ch in "abc".chars() {
        assert!(state.handle_key(&desc, KeyChord::character(ch)));
    }
    assert!(state.is_breadcrumb_dropdown_search_open());
    assert_eq!(state.breadcrumb_dropdown_search_query(), "abc");

    // 左移一格至 'b'|'c'，按 Backspace 删除中间字符 'b' -> 剩余 "ac"，搜索框不得提前收起。
    let _ = state.handle_key(&desc, KeyChord::named("ArrowLeft"));
    let _ = state.handle_key(&desc, KeyChord::named("Backspace"));
    assert_eq!(state.breadcrumb_dropdown_search_query(), "ac");
    assert!(state.is_breadcrumb_dropdown_search_open());

    // 再按 Backspace 删除 'a' -> 光标在 0，剩余 "c"，搜索框仍不得收起。
    let _ = state.handle_key(&desc, KeyChord::named("Backspace"));
    assert_eq!(state.breadcrumb_dropdown_search_query(), "c");
    assert!(state.is_breadcrumb_dropdown_search_open());

    // 光标已在 0 位置再按 Backspace（无字符可删，文本仍非空 "c"）：仍不得提前收起。
    let _ = state.handle_key(&desc, KeyChord::named("Backspace"));
    assert_eq!(state.breadcrumb_dropdown_search_query(), "c");
    assert!(state.is_breadcrumb_dropdown_search_open());

    // 右移至末尾并按 Backspace 真正删空 -> 搜索框自动收起，恢复全部 5 项。
    let _ = state.handle_key(&desc, KeyChord::named("ArrowRight"));
    assert!(state.handle_key(&desc, KeyChord::named("Backspace")));
    assert_eq!(state.breadcrumb_dropdown_search_query(), "");
    assert!(!state.is_breadcrumb_dropdown_search_open());
    assert!(state.is_breadcrumb_dropdown_open());
    assert_eq!(state.resolve_breadcrumb_dropdown_items(&desc).len(), 5);
}

#[test]
fn breadcrumb_dropdown_two_stage_esc_and_outside_dismiss_reopen_clean() {
    let desc = sample_desc();
    let mut state = AddressBarState::new();

    // 1. Esc 两段退栈关闭后再次打开，确认无任何残留搜索词或过滤态。
    state.open_breadcrumb_dropdown(BreadcrumbDropdownAnchor::Segment(2));
    for ch in "alpha".chars() {
        assert!(state.handle_key(&desc, KeyChord::character(ch)));
    }
    assert!(state.handle_key(&desc, KeyChord::named("Escape")));
    assert!(!state.is_breadcrumb_dropdown_search_open());
    assert!(state.is_breadcrumb_dropdown_open());
    assert!(state.handle_key(&desc, KeyChord::named("Escape")));
    assert!(!state.is_breadcrumb_dropdown_open());

    state.open_breadcrumb_dropdown(BreadcrumbDropdownAnchor::Segment(2));
    assert!(!state.is_breadcrumb_dropdown_search_open());
    assert_eq!(state.breadcrumb_dropdown_search_query(), "");
    assert!(!state.is_breadcrumb_dropdown_filtering());
    assert_eq!(state.resolve_breadcrumb_dropdown_items(&desc).len(), 5);

    // 2. outside_dismiss 关闭后再次打开，同样确认无残留搜索词与二级浮层。
    for ch in "beta".chars() {
        assert!(state.handle_key(&desc, KeyChord::character(ch)));
    }
    let _ = state.update_dropdown_hover(&desc, Vec2::ZERO, 100);
    let kb_center = state.breadcrumb_dropdown_footer_keyboard_rect.center();
    assert!(state.update_dropdown_hover(&desc, kb_center, 110));
    assert!(state.breadcrumb_dropdown_shortcut_popover.open);

    assert!(state.outside_dismiss(200));
    assert!(!state.is_breadcrumb_dropdown_open());
    assert!(!state.is_breadcrumb_dropdown_search_open());
    assert_eq!(state.breadcrumb_dropdown_search_query(), "");
    assert!(!state.breadcrumb_dropdown_shortcut_popover.open);

    state.open_breadcrumb_dropdown(BreadcrumbDropdownAnchor::Segment(2));
    assert!(!state.is_breadcrumb_dropdown_search_open());
    assert_eq!(state.breadcrumb_dropdown_search_query(), "");
    assert!(!state.breadcrumb_dropdown_shortcut_popover.open);
    assert_eq!(state.resolve_breadcrumb_dropdown_items(&desc).len(), 5);
}

#[test]
fn breadcrumb_dropdown_footer_and_edit_footer_bidirectional_isolation() {
    let layout = compute_layout(&sample_desc());

    // 1. 仅配置编辑态 dropdown_footer，清空 breadcrumb_dropdown_footer：面包屑下拉无 Footer 且不弹二级浮层。
    let mut desc_edit_only = sample_desc();
    desc_edit_only.breadcrumb_dropdown_footer = None;
    let mut state = AddressBarState::new();
    state.open_breadcrumb_dropdown(BreadcrumbDropdownAnchor::Segment(2));
    let bdd_no_footer = layout
        .compute_breadcrumb_dropdown_layout_for_state(&desc_edit_only, &state)
        .expect("bdd layout");
    assert!(bdd_no_footer.footer_rect.is_none());
    assert!(!state.update_breadcrumb_dropdown_hover(&desc_edit_only, Vec2::ZERO, 100));
    assert!(!state.breadcrumb_dropdown_shortcut_popover.open);

    // 切换到编辑态历史下拉，编辑态 Footer 二级浮层独立工作，不污染面包屑浮层状态。
    state.begin_edit("C:/Work");
    assert!(state.open_history_dropdown(&desc_edit_only));
    let _ = state.update_dropdown_hover(&desc_edit_only, Vec2::ZERO, 200);
    let edit_kb = state.dropdown_footer_keyboard_rect;
    assert!(!edit_kb.is_empty());
    assert!(state.update_dropdown_hover(&desc_edit_only, edit_kb.center(), 210));
    assert!(state.dropdown_shortcut_popover.open);
    assert!(!state.breadcrumb_dropdown_shortcut_popover.open);

    // 2. 同时配置两个 Footer，但将 breadcrumb_dropdown_footer 设为 visible=false：
    //    仅隐藏面包屑 Footer，编辑态 Footer 仍保持有效。
    let desc_bdd_hidden =
        sample_desc().with_breadcrumb_dropdown_footer(sample_bdd_footer().with_visible(false));
    let mut state2 = AddressBarState::new();
    state2.open_breadcrumb_dropdown(BreadcrumbDropdownAnchor::Segment(2));
    let bdd_hidden = layout
        .compute_breadcrumb_dropdown_layout_for_state(&desc_bdd_hidden, &state2)
        .expect("bdd layout with hidden footer");
    assert!(bdd_hidden.footer_rect.is_none());
    assert!(
        desc_bdd_hidden
            .dropdown_footer
            .as_ref()
            .is_some_and(|f| f.is_active())
    );
}

#[test]
fn menu_typeahead_unmatched_disabled_only_empty_case_and_non_alpha_boundaries() {
    let _guard = GlobalPinyinGuard::lock();

    // 1. 空菜单：任意按键均返回 None 且不崩溃。
    let empty_desc = MenuDesc::new(Rect::new(0.0, 0.0, 200.0, 120.0), Vec::new());
    let mut empty_state = MenuState::new();
    assert_eq!(empty_state.typeahead(&empty_desc, 'a'), None);
    assert_eq!(empty_state.highlighted, None);

    // 2. 全禁用项 + 分隔符菜单：绝不死循环且恒返回 None。
    let disabled_desc = MenuDesc::new(
        Rect::new(0.0, 0.0, 200.0, 200.0),
        vec![
            MenuItem::action("文件").disabled(),
            MenuItem::separator(),
            MenuItem::action("Window").disabled(),
            MenuItem::action("设置").disabled(),
        ],
    );
    let mut disabled_state = MenuState::new();
    assert_eq!(disabled_state.typeahead(&disabled_desc, 'w'), None);
    assert_eq!(disabled_state.typeahead(&disabled_desc, 's'), None);
    assert_eq!(disabled_state.typeahead(&disabled_desc, '文'), None);
    assert_eq!(disabled_state.highlighted, None);

    // 3. 混合边界菜单：无匹配首字母保留原高亮、空标签跳过、大小写与数字/标点/控制字符边界。
    let desc = MenuDesc::new(
        Rect::new(0.0, 0.0, 220.0, 260.0),
        vec![
            MenuItem::action(""),
            MenuItem::action("文档"),
            MenuItem::action("1. Recent"),
            MenuItem::action("- Dash Item"),
            MenuItem::action("alpha"),
        ],
    );
    let mut state = MenuState::new();

    // 无匹配首字母在初始态下保持 None。
    assert_eq!(state.typeahead(&desc, 'q'), None);
    assert_eq!(state.highlighted, None);

    // 大写字母 'W' 可命中中文 "文档"（经小写归一化后按拼音首字母匹配）。
    assert_eq!(state.typeahead(&desc, 'W'), Some(1));
    // 无匹配首字母 'z' 必须保留既有高亮 Some(1)，不得重置为 None。
    assert_eq!(state.typeahead(&desc, 'z'), Some(1));
    assert_eq!(state.highlighted, Some(1));

    // 数字键与标点键直接按首字符匹配，不误触发拼音路径。
    assert_eq!(state.typeahead(&desc, '1'), Some(2));
    assert_eq!(state.typeahead(&desc, '-'), Some(3));
    assert_eq!(state.typeahead(&desc, '9'), Some(3));
    assert_eq!(state.typeahead(&desc, ' '), Some(3));

    // 控制字符（\0 / \t / Esc）不改变高亮。
    assert_eq!(state.typeahead(&desc, '\0'), Some(3));
    assert_eq!(state.typeahead(&desc, '\t'), Some(3));
    assert_eq!(state.typeahead(&desc, '\x1b'), Some(3));

    // 大写 'A' 匹配小写 "alpha"。
    assert_eq!(state.typeahead(&desc, 'A'), Some(4));
}

#[test]
fn menu_typeahead_polyphone_cycling_across_all_six_shuangpin_schemes() {
    let _guard = GlobalPinyinGuard::lock();
    let desc = MenuDesc::new(
        Rect::new(0.0, 0.0, 220.0, 260.0),
        vec![
            MenuItem::action("着色器"),
            MenuItem::action("重命名"),
            MenuItem::action("设置项"),
            MenuItem::action("长按提示"),
        ],
    );

    // 验证全部 6 套双拼方案切换后，zh / ch / sh 声母键立即生效并在多音字间正确循环。
    let scheme_initials = [
        (ShuangpinScheme::Xiaohe, 'v', 'i', 'u'),
        (ShuangpinScheme::Natural, 'v', 'i', 'u'),
        (ShuangpinScheme::Microsoft, 'v', 'i', 'u'),
        (ShuangpinScheme::Sogou, 'v', 'i', 'u'),
        (ShuangpinScheme::Ziguang, 'u', 'a', 'i'),
        (ShuangpinScheme::SmartAbc, 'a', 'e', 'v'),
    ];
    for (scheme, zh_key, ch_key, sh_key) in scheme_initials {
        set_global_shuangpin_scheme(scheme);
        let mut state = MenuState::new();

        // zh 声母键应在 "着色器"(0) -> "重命名"(1, zhong) -> "长按提示"(3, zhang) 间循环回绕。
        assert_eq!(state.typeahead(&desc, zh_key), Some(0), "{scheme:?} zh #1");
        assert_eq!(state.typeahead(&desc, zh_key), Some(1), "{scheme:?} zh #2");
        assert_eq!(state.typeahead(&desc, zh_key), Some(3), "{scheme:?} zh #3");
        assert_eq!(
            state.typeahead(&desc, zh_key),
            Some(0),
            "{scheme:?} zh wrap"
        );

        // ch 声母键应在 "重命名"(1, chong) <-> "长按提示"(3, chang) 间循环回绕。
        state.highlighted = None;
        assert_eq!(state.typeahead(&desc, ch_key), Some(1), "{scheme:?} ch #1");
        assert_eq!(state.typeahead(&desc, ch_key), Some(3), "{scheme:?} ch #2");
        assert_eq!(
            state.typeahead(&desc, ch_key),
            Some(1),
            "{scheme:?} ch wrap"
        );

        // sh 声母键命中 "设置项"(2)。
        state.highlighted = None;
        assert_eq!(state.typeahead(&desc, sh_key), Some(2), "{scheme:?} sh");
    }
}

#[test]
fn shortcut_bar_global_all_six_shuangpin_multi_term_and_symbol_boundaries() {
    let _guard = GlobalPinyinGuard::lock();
    let mgr = KeybindingManagerState::new(vec![
        ShortcutEntry::new("surface.material", "表面材质", "Ctrl+Shift+M")
            .with_short_label("材质")
            .with_context("appearance"),
        ShortcutEntry::new("security.policy", "安全策略", "Ctrl+,")
            .with_short_label("策略")
            .with_context("security"),
        ShortcutEntry::new("viewport.reset", "重置视口", "Ctrl+0").with_context("viewport"),
    ]);

    // 1. 逐一通过 set_global_shuangpin_scheme 切换全部 6 套双拼方案，验证 filter() 立即生效。
    let all_six = [
        (ShuangpinScheme::Xiaohe, "bnmmcdvi", "anqrcelt", "bbmfcpui"),
        (ShuangpinScheme::Natural, "bcmmclvi", "anqrcelt", "ojqrcelv"),
        (
            ShuangpinScheme::Microsoft,
            "bcmmclvi",
            "ojqrcelv",
            "anqrcelt",
        ),
        (ShuangpinScheme::Sogou, "bcmmclvi", "ojqrcelv", "bbmfcpui"),
        (ShuangpinScheme::Ziguang, "bbmfcpui", "orqlcelt", "bnmmcdvi"),
        (
            ShuangpinScheme::SmartAbc,
            "bzmwclai",
            "ojqpcelt",
            "bbmfcpui",
        ),
    ];
    let mut prev_epoch = global_pinyin_epoch();
    for (scheme, surface_code, policy_code, incompatible_code) in all_six {
        set_global_shuangpin_scheme(scheme);
        let cur_epoch = global_pinyin_epoch();
        assert!(
            cur_epoch >= prev_epoch,
            "global_pinyin_epoch must be monotonic across {scheme:?}"
        );
        prev_epoch = cur_epoch;

        assert_eq!(
            mgr.filter(surface_code)
                .first()
                .map(|e| e.action_id.as_str()),
            Some("surface.material"),
            "scheme {scheme:?} should immediately match surface.material via {surface_code}"
        );
        assert_eq!(
            mgr.filter(policy_code)
                .first()
                .map(|e| e.action_id.as_str()),
            Some("security.policy"),
            "scheme {scheme:?} should immediately match security.policy via {policy_code}"
        );
        assert!(
            mgr.filter(incompatible_code).is_empty(),
            "scheme {scheme:?} must reject incompatible code {incompatible_code}"
        );
    }

    // 2. 多词 AND（跨字段正向命中 + 缺词负向淘汰）。
    let multi_hit = mgr.filter("appearance bmcz");
    assert_eq!(multi_hit.len(), 1);
    assert_eq!(multi_hit[0].action_id, "surface.material");
    assert!(mgr.filter("appearance viewport").is_empty());
    assert!(mgr.filter("bmcz security").is_empty());

    // 3. 纯空白查询返回全部条目且明细为 None；特殊符号（标点/正则元字符）不崩溃且精确匹配。
    for ws in ["", "   ", "\t\n\r "] {
        let out = mgr.filter_with_outcomes(ws, SearchConfig::new());
        assert_eq!(out.len(), 3);
        assert!(out.iter().all(|(_, outcome)| outcome.is_none()));
    }
    let comma_chord = mgr.filter("Ctrl+,");
    assert_eq!(comma_chord.len(), 1);
    assert_eq!(comma_chord[0].action_id, "security.policy");
    for sym in ["!@#$%^&*()[]{}|;:'\"<>?/", "---", "___", "..."] {
        assert!(
            mgr.filter(sym).is_empty(),
            "symbol query `{sym}` should return empty without panic"
        );
    }
}
