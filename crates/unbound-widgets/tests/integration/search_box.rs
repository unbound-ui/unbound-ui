//! lang-allow: 拼音检索与搜索框测试样本
//! SearchBox 公开 API 验收集成测试套件（Spec #555 / Ticket #558）。
//!
//! 本测试严格依据 `unbound_widgets` 公开契约编写，覆盖四段式 `Escape` 与 IME 阻断、
//! 键盘导航与跳项、`CompletionMode` 补全与 `AutoHidden` 键入即搜、指针 1.5px 死区与
//! 400ms 防重开守卫、自定义提交/多选/校验/MRU 历史、以及异步 `query_seq` 防竞态与
//! `emit_search_box` 浮层/滚动/虚拟化/ARIA 不变量。

use accesskit::Role;
use unbound_math::{Rect, Vec2};
use unbound_text::{GlyphQuad, SearchConfig};
use unbound_widgets::text_input::{TextInputEvent, TextInputVisual};
use unbound_widgets::{
    CompletionMode, ControlState, OverlayKind, ScrollPersistence, SearchBoxDesc,
    SearchBoxEscapeStage, SearchBoxEvent, SearchBoxKey, SearchBoxMode, SearchBoxOutcome,
    SearchBoxState, SearchBoxVisual, SearchItem, SearchItemKind, SearchSelectionMode, SearchSource,
    SearchVisibility, WidgetOutput, build_search_row_rich_text, emit_search_box, reduce_search_box,
};

const NODE_ID: u64 = 7001;

fn base_rect() -> Rect {
    Rect::new(24.0, 24.0, 320.0, 36.0)
}

fn viewport() -> Rect {
    Rect::new(0.0, 0.0, 1280.0, 800.0)
}

fn key(k: SearchBoxKey) -> SearchBoxEvent {
    SearchBoxEvent::Key {
        key: k,
        ctrl: false,
        alt: false,
        shift: false,
    }
}

fn key_with(k: SearchBoxKey, ctrl: bool, alt: bool, shift: bool) -> SearchBoxEvent {
    SearchBoxEvent::Key {
        key: k,
        ctrl,
        alt,
        shift,
    }
}

fn emit_default(desc: &SearchBoxDesc, state: &mut SearchBoxState) -> WidgetOutput {
    let visual = SearchBoxVisual {
        text_visual: TextInputVisual::default(),
        input_glyphs: &[],
        ghost_glyphs: &[],
        shortcut_glyphs: &[],
        validation_glyphs: &[],
        row_colored_glyphs: &[],
        row_decorations: &[],
    };
    emit_search_box(
        NODE_ID,
        desc,
        state,
        ControlState::default(),
        viewport(),
        &visual,
    )
}

fn sample_items() -> Vec<SearchItem> {
    vec![
        SearchItem::new("open", "Open File")
            .with_subtitle("Open workspace file")
            .with_shortcut_hint("Ctrl+O"),
        SearchItem::new("save", "Save File").with_shortcut_hint("Ctrl+S"),
        SearchItem::new("close", "Close Tab").with_shortcut_hint("Ctrl+W"),
    ]
}

// ============================================================================
// 1. 四段式 Escape 与 IME 组合态阻断（Q7, Q16）
// ============================================================================

#[test]
fn ime_preedit_blocks_enter_submission_and_keeps_dropdown_open() {
    let desc = SearchBoxDesc::new(base_rect())
        .with_mode(SearchBoxMode::DropdownSuggest)
        .with_allow_custom_input(true)
        .with_items(sample_items());
    let mut state = SearchBoxState::new();

    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::FocusGained { now_ms: 100 },
    );
    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::ClickTrigger { now_ms: 120 },
    );
    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::Text(TextInputEvent::Insert("op".to_owned())),
    );
    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::Text(TextInputEvent::ImePreedit {
            text: "en".to_owned(),
            cursor: Some(2),
        }),
    );

    assert!(state.is_composing());

    // IME 组合态期间按 Enter 绝不触发提交，也不关闭弹窗。
    let enter_out: SearchBoxOutcome =
        reduce_search_box(&desc, &mut state, &key(SearchBoxKey::Enter));
    assert_eq!(enter_out.submitted, None);
    assert_eq!(enter_out.custom_submitted, None);
    assert!(state.is_composing());

    let widget_out = emit_default(&desc, &mut state);
    assert!(!widget_out.overlays.is_empty());
}

#[test]
fn four_stage_escape_progresses_strictly_with_and_without_ime() {
    let desc = SearchBoxDesc::new(base_rect())
        .with_mode(SearchBoxMode::DropdownSuggest)
        .with_items(sample_items());
    let mut state = SearchBoxState::new();

    // 场景 A：存在 IME 组合态时，严格按 ImeCancel -> QueryCleared -> DropdownClosed -> Blurred 推进。
    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::FocusGained { now_ms: 100 },
    );
    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::ClickTrigger { now_ms: 120 },
    );
    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::Text(TextInputEvent::Insert("op".to_owned())),
    );
    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::Text(TextInputEvent::ImePreedit {
            text: "en".to_owned(),
            cursor: Some(2),
        }),
    );

    let esc1 = reduce_search_box(&desc, &mut state, &key(SearchBoxKey::Escape));
    assert_eq!(esc1.escape_stage, Some(SearchBoxEscapeStage::ImeCancel));
    assert!(!state.is_composing());
    assert_eq!(state.query(), "op");

    let esc2 = reduce_search_box(&desc, &mut state, &key(SearchBoxKey::Escape));
    assert_eq!(esc2.escape_stage, Some(SearchBoxEscapeStage::QueryCleared));
    assert_eq!(state.query(), "");
    // 清空查询后弹窗仍保持展开，且保留焦点。
    let out_after_clear = emit_default(&desc, &mut state);
    assert!(!out_after_clear.overlays.is_empty());

    let esc3 = reduce_search_box(&desc, &mut state, &key(SearchBoxKey::Escape));
    assert_eq!(
        esc3.escape_stage,
        Some(SearchBoxEscapeStage::DropdownClosed)
    );
    let out_after_close = emit_default(&desc, &mut state);
    assert!(out_after_close.overlays.is_empty());

    let esc4 = reduce_search_box(&desc, &mut state, &key(SearchBoxKey::Escape));
    assert_eq!(esc4.escape_stage, Some(SearchBoxEscapeStage::Blurred));

    // 负向边界：已失焦后再次按 Escape 不应继续触发阶段。
    let esc5 = reduce_search_box(&desc, &mut state, &key(SearchBoxKey::Escape));
    assert_eq!(esc5.escape_stage, None);
    assert!(!esc5.handled);

    // 场景 B：无 IME 组合态时，第一次 Escape 直接从 QueryCleared 起步。
    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::FocusGained { now_ms: 600 },
    );
    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::ClickTrigger { now_ms: 620 },
    );
    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::Text(TextInputEvent::Insert("sa".to_owned())),
    );

    let no_ime_esc1 = reduce_search_box(&desc, &mut state, &key(SearchBoxKey::Escape));
    assert_eq!(
        no_ime_esc1.escape_stage,
        Some(SearchBoxEscapeStage::QueryCleared)
    );
    let no_ime_esc2 = reduce_search_box(&desc, &mut state, &key(SearchBoxKey::Escape));
    assert_eq!(
        no_ime_esc2.escape_stage,
        Some(SearchBoxEscapeStage::DropdownClosed)
    );
    let no_ime_esc3 = reduce_search_box(&desc, &mut state, &key(SearchBoxKey::Escape));
    assert_eq!(
        no_ime_esc3.escape_stage,
        Some(SearchBoxEscapeStage::Blurred)
    );
}

// ============================================================================
// 2. 键盘导航、跳禁用/分组、翻页与 Home/End（Q7）
// ============================================================================

#[test]
fn arrow_and_ctrl_np_navigation_skips_headers_separators_and_disabled_with_wrap() {
    let items = vec![
        SearchItem::group_header("File Actions"),
        SearchItem::new("open", "Open"),
        SearchItem::separator(),
        SearchItem::new("locked", "Locked").with_disabled(true),
        SearchItem::new("save", "Save"),
        SearchItem::new("close", "Close"),
    ];
    let desc = SearchBoxDesc::new(base_rect())
        .with_mode(SearchBoxMode::DropdownSuggest)
        .with_items(items);
    let mut state = SearchBoxState::new();

    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::FocusGained { now_ms: 100 },
    );
    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::ClickTrigger { now_ms: 120 },
    );

    // 从第一条可选索引 1 向下导航，应跳过索引 2（Separator）和索引 3（disabled），落到索引 4。
    let down1 = reduce_search_box(&desc, &mut state, &key(SearchBoxKey::ArrowDown));
    assert_eq!(down1.scroll_into_index, Some(4));
    assert_eq!(state.highlighted_index, Some(4));

    let down2 = reduce_search_box(&desc, &mut state, &key(SearchBoxKey::ArrowDown));
    assert_eq!(down2.scroll_into_index, Some(5));
    assert_eq!(state.highlighted_index, Some(5));

    // 尾部向下环绕，应跳过索引 0（GroupHeader）回到索引 1。
    let wrap_down = reduce_search_box(&desc, &mut state, &key(SearchBoxKey::ArrowDown));
    assert_eq!(wrap_down.scroll_into_index, Some(1));
    assert_eq!(state.highlighted_index, Some(1));

    // 头部向上环绕，应回到索引 5。
    let wrap_up = reduce_search_box(&desc, &mut state, &key(SearchBoxKey::ArrowUp));
    assert_eq!(wrap_up.scroll_into_index, Some(5));
    assert_eq!(state.highlighted_index, Some(5));

    // Ctrl+P 向上并跳过禁用与分隔符。
    let ctrl_p1 = reduce_search_box(
        &desc,
        &mut state,
        &key_with(SearchBoxKey::Char('p'), true, false, false),
    );
    assert_eq!(ctrl_p1.scroll_into_index, Some(4));
    let ctrl_p2 = reduce_search_box(
        &desc,
        &mut state,
        &key_with(SearchBoxKey::Char('p'), true, false, false),
    );
    assert_eq!(ctrl_p2.scroll_into_index, Some(1));

    // Ctrl+N 向下并跳过分隔符与禁用项。
    let ctrl_n = reduce_search_box(
        &desc,
        &mut state,
        &key_with(SearchBoxKey::Char('n'), true, false, false),
    );
    assert_eq!(ctrl_n.scroll_into_index, Some(4));

    // 负向边界：当所有项均为不可选（GroupHeader/Separator/disabled）时，导航安全返回 None。
    let non_selectable_desc = SearchBoxDesc::new(base_rect())
        .with_mode(SearchBoxMode::DropdownSuggest)
        .with_items(vec![
            SearchItem::group_header("Only Header"),
            SearchItem::separator(),
            SearchItem::new("dis", "Disabled").with_disabled(true),
        ]);
    let mut empty_state = SearchBoxState::new();
    reduce_search_box(
        &non_selectable_desc,
        &mut empty_state,
        &SearchBoxEvent::ClickTrigger { now_ms: 200 },
    );
    let noop = reduce_search_box(
        &non_selectable_desc,
        &mut empty_state,
        &key(SearchBoxKey::ArrowDown),
    );
    assert_eq!(noop.scroll_into_index, None);
    assert_eq!(empty_state.highlighted_index, None);
}

#[test]
fn page_down_and_page_up_clamp_without_wrapping() {
    let items: Vec<SearchItem> = (0..20)
        .map(|i| SearchItem::new(format!("id_{i}"), format!("Item {i}")))
        .collect();
    let desc = SearchBoxDesc::new(base_rect())
        .with_mode(SearchBoxMode::DropdownSuggest)
        .with_row_height(32.0)
        .with_items(items);
    let mut state = SearchBoxState::new();

    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::FocusGained { now_ms: 100 },
    );
    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::ClickTrigger { now_ms: 120 },
    );

    let page1 = reduce_search_box(&desc, &mut state, &key(SearchBoxKey::PageDown));
    let Some(first_jump) = page1.scroll_into_index else {
        panic!("PageDown should produce scroll_into_index");
    };
    assert!(first_jump > 0 && first_jump < 19);

    // 连续 PageDown 应截断在末项 19，绝不环绕回 0。
    for _ in 0..10 {
        reduce_search_box(&desc, &mut state, &key(SearchBoxKey::PageDown));
    }
    assert_eq!(state.highlighted_index, Some(19));

    // 连续 PageUp 应截断在首项 0，绝不环绕回 19。
    for _ in 0..10 {
        reduce_search_box(&desc, &mut state, &key(SearchBoxKey::PageUp));
    }
    assert_eq!(state.highlighted_index, Some(0));
}

#[test]
fn home_end_moves_text_caret_while_alt_home_end_jumps_list_bounds() {
    let desc = SearchBoxDesc::new(base_rect())
        .with_mode(SearchBoxMode::DropdownSuggest)
        .with_items(vec![
            SearchItem::new("a1", "alpha one"),
            SearchItem::new("a2", "alpha two"),
            SearchItem::new("a3", "alpha three"),
            SearchItem::new("a4", "alpha four"),
        ]);
    let mut state = SearchBoxState::new();

    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::FocusGained { now_ms: 100 },
    );
    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::ClickTrigger { now_ms: 120 },
    );
    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::Text(TextInputEvent::Insert("alpha".to_owned())),
    );

    // 先将列表高亮移到第 2 项（索引 1）。
    reduce_search_box(&desc, &mut state, &key(SearchBoxKey::ArrowDown));
    let saved_highlight = state.highlighted_index;
    assert_eq!(saved_highlight, Some(1));

    // 聚焦且有文本时，普通 Home/End 移动文本光标而不抢占列表高亮。
    let home_out = reduce_search_box(&desc, &mut state, &key(SearchBoxKey::Home));
    assert_eq!(state.highlighted_index, saved_highlight);
    assert_eq!(home_out.scroll_into_index, None);

    let end_out = reduce_search_box(&desc, &mut state, &key(SearchBoxKey::End));
    assert_eq!(state.highlighted_index, saved_highlight);
    assert_eq!(end_out.scroll_into_index, None);

    // 验证 Home + Insert("X") + End + Insert("Y") 确实移动了文本光标。
    reduce_search_box(&desc, &mut state, &key(SearchBoxKey::Home));
    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::Text(TextInputEvent::Insert("X".to_owned())),
    );
    assert_eq!(state.query(), "Xalpha");

    reduce_search_box(&desc, &mut state, &key(SearchBoxKey::End));
    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::Text(TextInputEvent::Insert("Y".to_owned())),
    );
    assert_eq!(state.query(), "XalphaY");

    // 恢复匹配查询以测试 Alt+End / Alt+Home 列表首尾跳转。
    reduce_search_box(&desc, &mut state, &SearchBoxEvent::ClickClear);
    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::Text(TextInputEvent::Insert("alpha".to_owned())),
    );

    let alt_end = reduce_search_box(
        &desc,
        &mut state,
        &key_with(SearchBoxKey::End, false, true, false),
    );
    assert_eq!(alt_end.scroll_into_index, Some(3));
    assert_eq!(state.highlighted_index, Some(3));

    let alt_home = reduce_search_box(
        &desc,
        &mut state,
        &key_with(SearchBoxKey::Home, false, true, false),
    );
    assert_eq!(alt_home.scroll_into_index, Some(0));
    assert_eq!(state.highlighted_index, Some(0));
}

// ============================================================================
// 3. CompletionMode 补全与 AutoHidden 键入即搜（Q3, Q8）
// ============================================================================

#[test]
fn completion_modes_none_tab_fill_and_inline_ghost_behave_accurately() {
    let items = vec![
        SearchItem::new("apple", "apple"),
        SearchItem::new("apricot", "apricot"),
    ];

    // CompletionMode::None：Tab 不修改文本，也不产生 ghost 后缀。
    let none_desc = SearchBoxDesc::new(base_rect())
        .with_mode(SearchBoxMode::DropdownSuggest)
        .with_completion(CompletionMode::None)
        .with_items(items.clone());
    let mut none_state = SearchBoxState::new();
    reduce_search_box(
        &none_desc,
        &mut none_state,
        &SearchBoxEvent::FocusGained { now_ms: 10 },
    );
    reduce_search_box(
        &none_desc,
        &mut none_state,
        &SearchBoxEvent::ClickTrigger { now_ms: 20 },
    );
    reduce_search_box(
        &none_desc,
        &mut none_state,
        &SearchBoxEvent::Text(TextInputEvent::Insert("ap".to_owned())),
    );
    assert_eq!(none_state.inline_ghost_suffix(&none_desc).as_deref(), None);
    let tab_none = reduce_search_box(&none_desc, &mut none_state, &key(SearchBoxKey::Tab));
    assert_eq!(none_state.query(), "ap");
    assert!(!tab_none.query_changed);
    assert_eq!(tab_none.submitted, None);

    // CompletionMode::TabFill：Tab 回填高亮项但不提交。
    let tab_desc = SearchBoxDesc::new(base_rect())
        .with_mode(SearchBoxMode::DropdownSuggest)
        .with_completion(CompletionMode::TabFill)
        .with_items(items.clone());
    let mut tab_state = SearchBoxState::new();
    reduce_search_box(
        &tab_desc,
        &mut tab_state,
        &SearchBoxEvent::FocusGained { now_ms: 10 },
    );
    reduce_search_box(
        &tab_desc,
        &mut tab_state,
        &SearchBoxEvent::ClickTrigger { now_ms: 20 },
    );
    reduce_search_box(
        &tab_desc,
        &mut tab_state,
        &SearchBoxEvent::Text(TextInputEvent::Insert("ap".to_owned())),
    );
    let tab_fill = reduce_search_box(&tab_desc, &mut tab_state, &key(SearchBoxKey::Tab));
    assert!(tab_fill.query_changed);
    assert_eq!(tab_state.query(), "apple");
    assert_eq!(tab_fill.submitted, None);
    assert_eq!(tab_fill.custom_submitted, None);

    // CompletionMode::InlineGhost：返回后缀，光标非末尾时 ArrowRight 不接受，末尾时 ArrowRight 与 Tab 均接受。
    let ghost_desc = SearchBoxDesc::new(base_rect())
        .with_mode(SearchBoxMode::DropdownSuggest)
        .with_completion(CompletionMode::InlineGhost)
        .with_items(items);
    let mut ghost_state = SearchBoxState::new();
    reduce_search_box(
        &ghost_desc,
        &mut ghost_state,
        &SearchBoxEvent::FocusGained { now_ms: 10 },
    );
    reduce_search_box(
        &ghost_desc,
        &mut ghost_state,
        &SearchBoxEvent::ClickTrigger { now_ms: 20 },
    );
    reduce_search_box(
        &ghost_desc,
        &mut ghost_state,
        &SearchBoxEvent::Text(TextInputEvent::Insert("ap".to_owned())),
    );
    assert_eq!(
        ghost_state.inline_ghost_suffix(&ghost_desc).as_deref(),
        Some("ple")
    );

    // 负向边界：光标左移后不再处于末尾，ArrowRight 仅移动光标而不接受补全。
    reduce_search_box(
        &ghost_desc,
        &mut ghost_state,
        &SearchBoxEvent::Text(TextInputEvent::MoveLeft { extend: false }),
    );
    let mid_right = reduce_search_box(
        &ghost_desc,
        &mut ghost_state,
        &key(SearchBoxKey::ArrowRight),
    );
    assert_eq!(ghost_state.query(), "ap");
    assert!(!mid_right.query_changed);

    // 此时光标已回到末尾，再次按 ArrowRight 接受 inline ghost 补全。
    let end_right = reduce_search_box(
        &ghost_desc,
        &mut ghost_state,
        &key(SearchBoxKey::ArrowRight),
    );
    assert!(end_right.query_changed);
    assert_eq!(ghost_state.query(), "apple");
    assert_eq!(end_right.submitted, None);
}

#[test]
fn auto_hidden_expands_on_type_to_search_char() {
    let desc = SearchBoxDesc::new(base_rect())
        .with_visibility(SearchVisibility::AutoHidden)
        .with_items(sample_items());
    let mut state = SearchBoxState::new();

    assert!(!state.search_bar_expanded);
    assert_eq!(state.query(), "");

    let out = reduce_search_box(&desc, &mut state, &SearchBoxEvent::TypeToSearchChar('a'));
    assert!(out.handled);
    assert!(out.query_changed);
    assert!(state.search_bar_expanded);
    assert_eq!(state.query(), "a");
}

// ============================================================================
// 4. 指针 1.5px 死区与 400ms 防重开守卫（Q3, Q16）
// ============================================================================

#[test]
fn pointer_move_deadzone_prevents_micro_jitter_from_stealing_keyboard_highlight() {
    let desc = SearchBoxDesc::new(base_rect())
        .with_mode(SearchBoxMode::DropdownSuggest)
        .with_items(vec![
            SearchItem::new("i0", "Zero"),
            SearchItem::new("i1", "One"),
            SearchItem::new("i2", "Two"),
            SearchItem::new("i3", "Three"),
        ]);
    let mut state = SearchBoxState::new();

    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::FocusGained { now_ms: 100 },
    );
    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::ClickTrigger { now_ms: 120 },
    );

    // 先建立指针基线位置。
    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::PointerMove {
            pos: Vec2::new(100.0, 100.0),
            hovered_index: Some(0),
        },
    );
    assert_eq!(state.highlighted_index, Some(0));

    // 通过键盘向下导航两次到达索引 2。
    reduce_search_box(&desc, &mut state, &key(SearchBoxKey::ArrowDown));
    reduce_search_box(&desc, &mut state, &key(SearchBoxKey::ArrowDown));
    assert_eq!(state.highlighted_index, Some(2));

    // 微小位移（0.8px < 1.5px 死区）不得抢占键盘高亮。
    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::PointerMove {
            pos: Vec2::new(100.8, 100.0),
            hovered_index: Some(0),
        },
    );
    assert_eq!(state.highlighted_index, Some(2));

    // 位移达到 >= 1.5px 后切回指针模态并更新高亮。
    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::PointerMove {
            pos: Vec2::new(102.0, 100.0),
            hovered_index: Some(1),
        },
    );
    assert_eq!(state.highlighted_index, Some(1));
}

#[test]
fn outside_dismiss_400ms_guard_blocks_early_reopen_and_allows_after_threshold() {
    let desc = SearchBoxDesc::new(base_rect())
        .with_mode(SearchBoxMode::DropdownSuggest)
        .with_items(sample_items());
    let mut state = SearchBoxState::new();

    // 首次点击触发器展开弹窗。
    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::ClickTrigger { now_ms: 500 },
    );
    assert!(!emit_default(&desc, &mut state).overlays.is_empty());

    // 外部点击关闭弹窗。
    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::OutsideDismiss { now_ms: 1000 },
    );
    assert!(emit_default(&desc, &mut state).overlays.is_empty());

    // 400ms 守卫期内（1200ms）再次点击触发器不得重开弹窗。
    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::ClickTrigger { now_ms: 1200 },
    );
    assert!(emit_default(&desc, &mut state).overlays.is_empty());

    // 超过 400ms（1500ms）后允许重开弹窗。
    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::ClickTrigger { now_ms: 1500 },
    );
    assert!(!emit_default(&desc, &mut state).overlays.is_empty());
}

// ============================================================================
// 5. 自定义项提交、多选、校验、MRU 历史与 Shift+Delete（Q2, Q3, Q13）
// ============================================================================

#[test]
fn custom_input_submission_and_validation_banner_rendering() {
    let base_desc = SearchBoxDesc::new(base_rect())
        .with_mode(SearchBoxMode::DropdownSuggest)
        .with_allow_custom_input(true)
        .with_items(vec![SearchItem::new("apple", "apple")]);

    let mut state = SearchBoxState::new();
    reduce_search_box(
        &base_desc,
        &mut state,
        &SearchBoxEvent::FocusGained { now_ms: 10 },
    );
    reduce_search_box(
        &base_desc,
        &mut state,
        &SearchBoxEvent::ClickTrigger { now_ms: 20 },
    );
    reduce_search_box(
        &base_desc,
        &mut state,
        &SearchBoxEvent::Text(TextInputEvent::Insert("mango".to_owned())),
    );

    // 无精确匹配且 allow_custom_input = true 时，应包含 CustomAdd 项。
    let resolved = state.resolve_items(&base_desc);
    assert!(
        resolved
            .iter()
            .any(|entry| entry.item.kind == SearchItemKind::CustomAdd)
    );

    // 按 Enter 触发 custom_submitted。
    let custom_out = reduce_search_box(&base_desc, &mut state, &key(SearchBoxKey::Enter));
    assert_eq!(custom_out.custom_submitted.as_deref(), Some("mango"));
    assert_eq!(custom_out.submitted, None);

    // 负向用例：allow_custom_input = false 时不生成 CustomAdd，也不触发 custom_submitted。
    let strict_desc = SearchBoxDesc::new(base_rect())
        .with_mode(SearchBoxMode::DropdownSuggest)
        .with_allow_custom_input(false)
        .with_items(vec![SearchItem::new("apple", "apple")]);
    let mut strict_state = SearchBoxState::new();
    reduce_search_box(
        &strict_desc,
        &mut strict_state,
        &SearchBoxEvent::FocusGained { now_ms: 10 },
    );
    reduce_search_box(
        &strict_desc,
        &mut strict_state,
        &SearchBoxEvent::Text(TextInputEvent::Insert("mango".to_owned())),
    );
    assert!(
        strict_state
            .resolve_items(&strict_desc)
            .iter()
            .all(|entry| entry.item.kind != SearchItemKind::CustomAdd)
    );
    let strict_enter =
        reduce_search_box(&strict_desc, &mut strict_state, &key(SearchBoxKey::Enter));
    assert_eq!(strict_enter.custom_submitted, None);

    // 校验错误横幅发射：带 validation_error 时应发射校验区域与传入的 validation_glyphs。
    let err_desc = base_desc.with_validation_error(Some("Query must be valid".to_owned()));
    assert!(err_desc.validation_banner_rect().height() > 0.0);
    let dummy_glyph = GlyphQuad {
        rect: Rect::new(30.0, 64.0, 8.0, 12.0),
        uv: [0.0, 0.0, 1.0, 1.0],
        layer: 0,
        phase: 0,
        color: false,
        msdf: true,
    };
    let err_visual = SearchBoxVisual {
        text_visual: TextInputVisual::default(),
        input_glyphs: &[],
        ghost_glyphs: &[],
        shortcut_glyphs: &[],
        validation_glyphs: &[dummy_glyph],
        row_colored_glyphs: &[],
        row_decorations: &[],
    };
    let with_err_out = emit_search_box(
        NODE_ID,
        &err_desc,
        &mut state,
        ControlState::default(),
        viewport(),
        &err_visual,
    );
    let no_err_desc = SearchBoxDesc::new(base_rect()).with_items(sample_items());
    let no_err_out = emit_search_box(
        NODE_ID,
        &no_err_desc,
        &mut state,
        ControlState::default(),
        viewport(),
        &err_visual,
    );
    assert!(with_err_out.primitives.len() > no_err_out.primitives.len());
}

#[test]
fn multiple_selection_toggles_and_tracks_selected_ids() {
    let _desc = SearchBoxDesc::new(base_rect())
        .with_selection_mode(SearchSelectionMode::Multiple)
        .with_items(sample_items());
    let mut state = SearchBoxState::new();

    state.toggle_selected("open", SearchSelectionMode::Multiple);
    state.toggle_selected("close", SearchSelectionMode::Multiple);
    assert!(state.is_selected("open"));
    assert!(!state.is_selected("save"));
    assert!(state.is_selected("close"));

    state.toggle_selected("open", SearchSelectionMode::Multiple);
    assert!(!state.is_selected("open"));
    assert!(state.is_selected("close"));
}

#[test]
fn mru_history_recording_respects_flag_and_supports_shift_delete_and_click_delete() {
    // record_history = true 时写入 MRU，并可通过 Shift+Delete 与 ClickDeleteHistory 删除。
    let desc = SearchBoxDesc::new(base_rect())
        .with_mode(SearchBoxMode::DropdownSuggest)
        .with_record_history(true)
        .with_max_history_display(5)
        .with_items(sample_items());
    let mut state = SearchBoxState::new();

    state.push_history("open", "Open File");
    state.push_history("save", "Save File");

    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::FocusGained { now_ms: 250 },
    );
    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::ClickTrigger { now_ms: 260 },
    );

    let resolved = state.resolve_items(&desc);
    assert!(resolved.iter().any(|r| r.item.id == "save"));
    assert!(resolved.iter().any(|r| r.item.id == "open"));

    // ClickDeleteHistory 删除指定历史记录。
    let del_click = reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::ClickDeleteHistory {
            id: "open".to_owned(),
        },
    );
    assert_eq!(del_click.history_deleted.as_deref(), Some("open"));

    // Shift+Delete 删除当前高亮的历史记录（此时索引 0 为剩余历史 "save"）。
    let shift_del = reduce_search_box(
        &desc,
        &mut state,
        &key_with(SearchBoxKey::Delete, false, false, true),
    );
    assert!(shift_del.history_deleted.is_some());

    // 显式清空与负向用例：record_history = false 时提交不记录历史。
    state.clear_history();
    let no_hist_desc = SearchBoxDesc::new(base_rect())
        .with_mode(SearchBoxMode::DropdownSuggest)
        .with_record_history(false)
        .with_items(sample_items());
    let mut no_hist_state = SearchBoxState::new();
    reduce_search_box(
        &no_hist_desc,
        &mut no_hist_state,
        &SearchBoxEvent::ClickTrigger { now_ms: 300 },
    );
    let submit_out = reduce_search_box(
        &no_hist_desc,
        &mut no_hist_state,
        &SearchBoxEvent::ClickItem { index: 0 },
    );
    assert_eq!(submit_out.submitted.as_deref(), Some("open"));
    let shift_del_empty = reduce_search_box(
        &no_hist_desc,
        &mut no_hist_state,
        &key_with(SearchBoxKey::Delete, false, false, true),
    );
    assert_eq!(shift_del_empty.history_deleted, None);
}

// ============================================================================
// 6. 异步 query_seq 防竞态与 emit_search_box 浮层/滚动/虚拟化/ARIA（Q11, Q16）
// ============================================================================

#[test]
fn external_results_reject_stale_query_seq_and_accept_latest() {
    let desc = SearchBoxDesc::new(base_rect())
        .with_mode(SearchBoxMode::DropdownSuggest)
        .with_source(SearchSource::External { loading: true });
    let mut state = SearchBoxState::new();

    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::FocusGained { now_ms: 10 },
    );
    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::Text(TextInputEvent::Insert("a".to_owned())),
    );
    let stale_seq = state.query_seq;

    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::Text(TextInputEvent::Insert("b".to_owned())),
    );
    let latest_seq = state.query_seq;
    assert!(latest_seq > stale_seq);

    // 旧序列号必须被丢弃并返回 false。
    let rejected =
        state.apply_external_results(stale_seq, vec![SearchItem::new("stale_id", "Stale Result")]);
    assert!(!rejected);
    assert!(
        state
            .resolve_items(&desc)
            .iter()
            .all(|r| r.item.id != "stale_id")
    );

    // 最新序列号返回 true 并更新结果。
    let accepted = state.apply_external_results(
        latest_seq,
        vec![SearchItem::new("fresh_id", "Fresh Result")],
    );
    assert!(accepted);
    assert!(
        state
            .resolve_items(&desc)
            .iter()
            .any(|r| r.item.id == "fresh_id")
    );
}

#[test]
fn emit_dropdown_emits_popover_overlay_combobox_aria_and_virtualized_scroll() {
    // 场景 A：短内容在充裕视口下紧贴内容自然高度（Non-Necessary-No-Scrollbar），不激活溢出滚动条。
    let small_desc = SearchBoxDesc::new(base_rect())
        .with_mode(SearchBoxMode::DropdownSuggest)
        .with_row_height(32.0)
        .with_items(sample_items());
    let mut small_state = SearchBoxState::new();
    reduce_search_box(
        &small_desc,
        &mut small_state,
        &SearchBoxEvent::FocusGained { now_ms: 10 },
    );
    reduce_search_box(
        &small_desc,
        &mut small_state,
        &SearchBoxEvent::ClickTrigger { now_ms: 20 },
    );

    let small_out = emit_default(&small_desc, &mut small_state);
    assert_eq!(small_out.overlays.len(), 1);
    assert_eq!(small_out.overlays[0].kind, OverlayKind::Popover);

    let Some(a11y) = small_out.a11y.as_ref() else {
        panic!("emit_search_box must emit combobox a11y node");
    };
    assert_eq!(a11y.role, Role::ComboBox);
    assert_eq!(a11y.expanded, Some(true));

    let overflows_vertically = small_out
        .scroll_areas
        .iter()
        .any(|area| area.content_size.y > area.viewport.size.y);
    assert!(!overflows_vertically);

    // 场景 B：注入 10,000 条结果时，注册 Ephemeral ScrollableArea 且仅发射视口切片行节点。
    let large_items: Vec<SearchItem> = (0..10_000)
        .map(|i| SearchItem::new(format!("row_{i}"), format!("Entry {i}")))
        .collect();
    let large_desc = SearchBoxDesc::new(base_rect())
        .with_mode(SearchBoxMode::DropdownSuggest)
        .with_row_height(32.0)
        .with_items(large_items);
    let mut large_state = SearchBoxState::new();
    reduce_search_box(
        &large_desc,
        &mut large_state,
        &SearchBoxEvent::FocusGained { now_ms: 10 },
    );
    reduce_search_box(
        &large_desc,
        &mut large_state,
        &SearchBoxEvent::ClickTrigger { now_ms: 20 },
    );

    let large_out = emit_default(&large_desc, &mut large_state);
    assert_eq!(large_out.scroll_areas.len(), 1);
    let scroll = &large_out.scroll_areas[0];
    assert_eq!(scroll.persistence, ScrollPersistence::Ephemeral);
    assert!(scroll.content_size.y > scroll.viewport.size.y);

    let overlay = &large_out.overlays[0];
    // 视口切片虚拟化生效：单帧发射的浮层命中热区与无障碍节点数远小于 10,000。
    assert!(overlay.hits.len() < 100);
    assert!(overlay.a11y.len() < 100);
    assert!(overlay.primitives.len() < 500);
}

// ============================================================================
// 7. 补充契约：窄幅折叠、拼音检索与富文本行构造
// ============================================================================

#[test]
fn responsive_collapse_width_pinyin_matching_and_rich_text_row_builder() {
    let narrow_desc =
        SearchBoxDesc::new(Rect::new(0.0, 0.0, 120.0, 36.0)).with_collapse_below_width(Some(180.0));
    assert!(narrow_desc.is_collapsed_width());

    let wide_desc =
        SearchBoxDesc::new(Rect::new(0.0, 0.0, 260.0, 36.0)).with_collapse_below_width(Some(180.0));
    assert!(!wide_desc.is_collapsed_width());

    // 拼音检索测试样本。
    let pinyin_desc = SearchBoxDesc::new(base_rect())
        .with_search_config(SearchConfig::default())
        .with_items(vec![
            SearchItem::new("settings", "系统设置").with_keywords("preferences"),
            SearchItem::new("other", "其他选项"),
        ]);
    let mut pinyin_state = SearchBoxState::new();
    reduce_search_box(
        &pinyin_desc,
        &mut pinyin_state,
        &SearchBoxEvent::Text(TextInputEvent::Insert("shezhi".to_owned())),
    );
    let resolved = pinyin_state.resolve_items(&pinyin_desc);
    assert!(!resolved.is_empty());
    assert_eq!(resolved[0].item.id, "settings");

    let rich = build_search_row_rich_text(Rect::new(0.0, 0.0, 280.0, 32.0), &resolved[0], 14.0, 10);
    assert!(!rich.spans.is_empty());
}

#[test]
fn adaptive_popup_height_expands_without_hard_cap_and_anchors_acrylic_flush_scrollbar() {
    let items: Vec<SearchItem> = (0..18)
        .map(|i| SearchItem::new(format!("item_{i}"), format!("Item {i}")))
        .collect();
    let desc = SearchBoxDesc::new(base_rect())
        .with_mode(SearchBoxMode::DropdownSuggest)
        .with_row_height(32.0)
        .with_items(items);

    let mut state = SearchBoxState::new();
    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::FocusGained { now_ms: 10 },
    );
    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::ClickTrigger { now_ms: 20 },
    );

    // 高视口（800px）下 18 行（576 + 8 = 584px）完整展开，无需滚动溢出且具备亚克力背板与外框贴右锚定。
    let tall_out = emit_default(&desc, &mut state);
    assert_eq!(tall_out.overlays.len(), 1);
    let tall_overlay = &tall_out.overlays[0];
    assert!(tall_overlay.surface_chrome.is_some());
    assert!(tall_overlay.bounds.height() > 500.0);
    assert_eq!(tall_out.scroll_areas.len(), 1);
    assert_eq!(
        tall_out.scroll_areas[0].scrollbar_host_rect,
        Some(tall_overlay.bounds)
    );
    assert!(
        tall_out.scroll_areas[0].content_size.y
            <= tall_out.scroll_areas[0].viewport.height() + 1e-3
    );

    // 矮视口（280px）下自动收缩至安全视口内并触发垂直溢出。
    let visual = SearchBoxVisual::default();
    let short_out = emit_search_box(
        NODE_ID,
        &desc,
        &mut state,
        ControlState::default(),
        Rect::new(0.0, 0.0, 1280.0, 280.0),
        &visual,
    );
    let short_overlay = &short_out.overlays[0];
    assert!(short_overlay.bounds.max().y <= 280.0 - 8.0 + 1e-3);
    assert_eq!(
        short_out.scroll_areas[0].scrollbar_host_rect,
        Some(short_overlay.bounds)
    );
    assert!(short_out.scroll_areas[0].content_size.y > short_out.scroll_areas[0].viewport.height());
}

#[test]
fn dropdown_selection_indicator_uses_constant_slot_and_10px_content_inset() {
    use unbound_icons::FluentIcon;
    use unbound_theme::Token;

    let items = vec![
        SearchItem::new("open", "Open File").with_leading_icon(FluentIcon::Folder),
        SearchItem::new("save", "Save File").with_leading_icon(FluentIcon::Save),
    ];
    let desc = SearchBoxDesc::new(base_rect())
        .with_mode(SearchBoxMode::DropdownSuggest)
        .with_show_leading_icons(true)
        .with_items(items);
    let mut state = SearchBoxState::new();
    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::FocusGained { now_ms: 100 },
    );
    reduce_search_box(
        &desc,
        &mut state,
        &SearchBoxEvent::ClickTrigger { now_ms: 120 },
    );

    let out_initial = emit_default(&desc, &mut state);
    let ov0 = &out_initial.overlays[0];
    let prim_count_initial = ov0.primitives.len();

    let visible_pills: Vec<_> = ov0
        .primitives
        .iter()
        .filter(|p| {
            p.fill_token_or_uv == u32::from(Token::PRIMARY.raw())
                && (p.size[0] - 3.0).abs() < 1e-4
                && p.opacity() > 0.5
        })
        .collect();
    assert_eq!(visible_pills.len(), 1);
    assert!(
        ov0.primitives
            .iter()
            .any(|p| p.fill_token_or_uv == u32::from(Token::NAV_SELECTED.raw()))
    );

    // 验证前置图标左缘距行左缘为 10px（与 x+2..5 的 3px 指示条留有 5px 呼吸间距）。
    let row_origin_x = ov0.primitives[0].local_pos[0];
    let first_icon_x = ov0.icons[0].rect.origin.x;
    assert!(
        (first_icon_x - (row_origin_x + 10.0)).abs() < 1e-3,
        "expected leading content inset 10px from row left ({}), got {}",
        row_origin_x + 10.0,
        first_icon_x
    );

    // 切换高亮到下一项后，图元总数严格恒定（Stable Shape）。
    reduce_search_box(&desc, &mut state, &key(SearchBoxKey::ArrowDown));
    let out_moved = emit_default(&desc, &mut state);
    assert_eq!(out_moved.overlays[0].primitives.len(), prim_count_initial);
}
