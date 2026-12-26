// lang-allow: 独立测试审计：面包屑下拉、Menu typeahead 与 ShortcutBar 中文拼音及边界测试样本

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

    assert!(!state.handle_key(&desc, KeyChord::named("ArrowDown")));
    assert!(!state.handle_key(&desc, KeyChord::named("ArrowUp")));
    assert!(state.handle_key(&desc, KeyChord::named("Enter")));
    assert!(state.is_breadcrumb_dropdown_open());
    assert!(state.drain_events().is_empty());

    assert!(state.handle_key(&desc, KeyChord::named("Backspace")));
    assert!(!state.is_breadcrumb_dropdown_search_open());
    assert!(state.is_breadcrumb_dropdown_open());
}

#[test]
fn breadcrumb_dropdown_ime_empty_preedit_and_cancel_paths() {
    let desc = sample_desc();
    let mut state = AddressBarState::new();
    state.open_breadcrumb_dropdown(BreadcrumbDropdownAnchor::Segment(2));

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

    assert!(state.handle_key(&desc, KeyChord::named("Escape")));
    assert!(!state.is_breadcrumb_dropdown_search_open());
    assert!(state.is_breadcrumb_dropdown_open());
    assert!(state.handle_key(&desc, KeyChord::named("Escape")));
    assert!(!state.is_breadcrumb_dropdown_open());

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

    assert!(state.handle_key(&desc, KeyChord::named("ArrowUp")));
    assert_eq!(state.breadcrumb_dropdown_highlighted, Some(4));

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

    assert!(state.handle_key(&desc, KeyChord::named("ArrowDown")));
    assert_eq!(state.breadcrumb_dropdown_highlighted, Some(second_orig));
    assert!(state.handle_key(&desc, KeyChord::named("ArrowDown")));
    assert_eq!(state.breadcrumb_dropdown_highlighted, Some(first_orig));
    assert!(state.handle_key(&desc, KeyChord::named("ArrowUp")));
    assert_eq!(state.breadcrumb_dropdown_highlighted, Some(second_orig));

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

    for ch in "notes".chars() {
        assert!(state.handle_key(&desc, KeyChord::character(ch)));
    }
    let resolved = state.resolve_breadcrumb_dropdown_items(&desc);
    assert_eq!(resolved.len(), 2);

    let bdd = layout
        .compute_breadcrumb_dropdown_layout_for_state(&desc, &state)
        .expect("filtered layout");
    assert_eq!(bdd.visible_items.len(), 2);

    let sb_center = bdd.search_box_rect.expect("search box rect").center();
    assert_eq!(
        state.hit_test(&desc, sb_center),
        Some(AddressBarHitKind::BreadcrumbDropdownSearchBox)
    );
    assert!(state.handle_click(&desc, sb_center));
    assert!(state.is_breadcrumb_dropdown_open());
    assert!(state.is_breadcrumb_dropdown_search_open());
    assert!(state.drain_events().is_empty());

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

    for ch in "abc".chars() {
        assert!(state.handle_key(&desc, KeyChord::character(ch)));
    }
    assert!(state.is_breadcrumb_dropdown_search_open());
    assert_eq!(state.breadcrumb_dropdown_search_query(), "abc");

    let _ = state.handle_key(&desc, KeyChord::named("ArrowLeft"));
    let _ = state.handle_key(&desc, KeyChord::named("Backspace"));
    assert_eq!(state.breadcrumb_dropdown_search_query(), "ac");
    assert!(state.is_breadcrumb_dropdown_search_open());

    let _ = state.handle_key(&desc, KeyChord::named("Backspace"));
    assert_eq!(state.breadcrumb_dropdown_search_query(), "c");
    assert!(state.is_breadcrumb_dropdown_search_open());

    let _ = state.handle_key(&desc, KeyChord::named("Backspace"));
    assert_eq!(state.breadcrumb_dropdown_search_query(), "c");
    assert!(state.is_breadcrumb_dropdown_search_open());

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

    state.begin_edit("C:/Work");
    assert!(state.open_history_dropdown(&desc_edit_only));
    let _ = state.update_dropdown_hover(&desc_edit_only, Vec2::ZERO, 200);
    let edit_kb = state.dropdown_footer_keyboard_rect;
    assert!(!edit_kb.is_empty());
    assert!(state.update_dropdown_hover(&desc_edit_only, edit_kb.center(), 210));
    assert!(state.dropdown_shortcut_popover.open);
    assert!(!state.breadcrumb_dropdown_shortcut_popover.open);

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

    let empty_desc = MenuDesc::new(Rect::new(0.0, 0.0, 200.0, 120.0), Vec::new());
    let mut empty_state = MenuState::new();
    assert_eq!(empty_state.typeahead(&empty_desc, 'a'), None);
    assert_eq!(empty_state.highlighted, None);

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

    assert_eq!(state.typeahead(&desc, 'q'), None);
    assert_eq!(state.highlighted, None);

    assert_eq!(state.typeahead(&desc, 'W'), Some(1));
    assert_eq!(state.typeahead(&desc, 'z'), Some(1));
    assert_eq!(state.highlighted, Some(1));

    assert_eq!(state.typeahead(&desc, '1'), Some(2));
    assert_eq!(state.typeahead(&desc, '-'), Some(3));
    assert_eq!(state.typeahead(&desc, '9'), Some(3));
    assert_eq!(state.typeahead(&desc, ' '), Some(3));

    assert_eq!(state.typeahead(&desc, '\0'), Some(3));
    assert_eq!(state.typeahead(&desc, '\t'), Some(3));
    assert_eq!(state.typeahead(&desc, '\x1b'), Some(3));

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

        assert_eq!(state.typeahead(&desc, zh_key), Some(0), "{scheme:?} zh #1");
        assert_eq!(state.typeahead(&desc, zh_key), Some(1), "{scheme:?} zh #2");
        assert_eq!(state.typeahead(&desc, zh_key), Some(3), "{scheme:?} zh #3");
        assert_eq!(
            state.typeahead(&desc, zh_key),
            Some(0),
            "{scheme:?} zh wrap"
        );

        state.highlighted = None;
        assert_eq!(state.typeahead(&desc, ch_key), Some(1), "{scheme:?} ch #1");
        assert_eq!(state.typeahead(&desc, ch_key), Some(3), "{scheme:?} ch #2");
        assert_eq!(
            state.typeahead(&desc, ch_key),
            Some(1),
            "{scheme:?} ch wrap"
        );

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

    let multi_hit = mgr.filter("appearance bmcz");
    assert_eq!(multi_hit.len(), 1);
    assert_eq!(multi_hit[0].action_id, "surface.material");
    assert!(mgr.filter("appearance viewport").is_empty());
    assert!(mgr.filter("bmcz security").is_empty());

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
