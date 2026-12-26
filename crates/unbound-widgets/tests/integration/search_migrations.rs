// lang-allow: 拼音检索与全仓迁移测试样本

use std::sync::{Mutex, MutexGuard};

use rustc_hash::FxHashSet;
use unbound_input::{CommandId, CommandMeta, CommandRegistry, KeyChord, KeymapOverrides};
use unbound_math::Rect;
use unbound_text::{
    PinyinConfig, SearchConfig, SearchMatcher, ShuangpinScheme, global_pinyin_config,
    set_global_pinyin_config, set_global_shuangpin_scheme,
};
use unbound_widgets::address_bar::{AddressBarDesc, AddressBarEvent, AddressBarState};
use unbound_widgets::cascader::{CascaderDesc, CascaderOption, CascaderState};
use unbound_widgets::combobox::{ComboItem, ComboboxDesc, ComboboxState};
use unbound_widgets::command_palette::{Command, CommandPaletteState};
use unbound_widgets::generic_data_table::GenericDataTableState;
use unbound_widgets::menu::{MenuDesc, MenuItem, MenuState};
use unbound_widgets::navigation_view::{
    NavigationViewDesc, NavigationViewItem, NavigationViewMenuItem, NavigationViewState,
};
use unbound_widgets::property_grid::{
    PropertyDesc, PropertyGridDesc, PropertySection, PropertyValue,
};
use unbound_widgets::select::{SelectDesc, SelectSearchState};
use unbound_widgets::shortcut_bar::{KeybindingManagerState, ShortcutEntry};
use unbound_widgets::shortcut_manager::ShortcutManagerState;
use unbound_widgets::tag_input::{TagInputDesc, TagInputState};
use unbound_widgets::text_input::TextInputEvent;
use unbound_widgets::transfer::{TransferItem, TransferState};
use unbound_widgets::tree_search_filter::{TreeFilterMode, TreeNodeMatchKind, TreeSearchFilter};
use unbound_widgets::tree_view::TreeViewState;
use unbound_world::TreeRow;

fn test_rect() -> Rect {
    Rect::new(0.0, 0.0, 480.0, 36.0)
}

fn sample_tree_label(id: u64) -> Option<&'static str> {
    match id {
        1 => Some("Root"),
        2 => Some("Network Settings"),
        3 => Some("Audio Devices"),
        4 => Some("Proxy Configuration"),
        5 => Some("Firewall Rules"),
        6 => Some("Microphone"),
        7 => Some("Unrelated Branch"),
        8 => Some("Hidden Leaf"),
        _ => None,
    }
}

fn sample_tree_children(id: u64) -> Vec<u64> {
    match id {
        1 => vec![2, 3],
        2 => vec![4, 5],
        3 => vec![6],
        7 => vec![8],
        _ => Vec::new(),
    }
}

#[test]
fn tree_search_filter_prune_with_ancestors_and_lossless_restore() {
    let mut filter = TreeSearchFilter::new();
    let roots = [1_u64, 7_u64];
    let mut initial_expanded = FxHashSet::default();
    initial_expanded.insert(1);
    initial_expanded.insert(3);

    let snap = filter.apply(
        "Proxy",
        &roots,
        &initial_expanded,
        sample_tree_label,
        sample_tree_children,
    );

    assert!(filter.is_active());
    assert_eq!(filter.query(), "Proxy");
    assert_eq!(snap.mode, TreeFilterMode::PruneWithAncestors);
    assert_eq!(snap.matched_order, vec![4]);
    assert!(snap.restored_expanded.is_none());

    assert!(filter.is_visible(4));
    let leaf_match = filter.match_info(4);
    assert!(leaf_match.is_some());
    if let Some(m) = leaf_match {
        assert_eq!(m.kind, TreeNodeMatchKind::DirectMatch);
        assert!(m.score > 0);
        assert!(!m.char_ranges.is_empty());
    }

    assert!(filter.is_visible(2));
    assert!(filter.is_visible(1));
    if let Some(ancestor_m) = filter.match_info(2) {
        assert_eq!(ancestor_m.kind, TreeNodeMatchKind::AncestorBridge);
        assert_eq!(ancestor_m.score, 0);
        assert!(ancestor_m.char_ranges.is_empty());
    }
    assert!(filter.auto_expanded().contains(&2));

    assert!(!filter.is_visible(3));
    assert!(!filter.is_visible(5));
    assert!(!filter.is_visible(6));
    assert!(!filter.is_visible(7));
    assert!(!filter.is_visible(8));
    assert!(filter.match_info(7).is_none());

    let mut mutated_expanded = initial_expanded.clone();
    mutated_expanded.insert(2);
    let _snap_second = filter.apply(
        "Mic",
        &roots,
        &mutated_expanded,
        sample_tree_label,
        sample_tree_children,
    );
    assert_eq!(filter.saved_expanded(), Some(&initial_expanded));

    let restored = filter.clear();
    assert!(!filter.is_active());
    assert_eq!(restored, Some(initial_expanded));
}

#[test]
fn tree_search_filter_highlight_jump_preserves_visibility_and_cycles() {
    let mut filter = TreeSearchFilter::new().with_mode(TreeFilterMode::HighlightJump);
    let roots = [1_u64, 7_u64];
    let initial_expanded = FxHashSet::default();

    let snap = filter.apply(
        "e",
        &roots,
        &initial_expanded,
        sample_tree_label,
        sample_tree_children,
    );
    assert_eq!(snap.mode, TreeFilterMode::HighlightJump);
    assert!(!snap.matched_order.is_empty());

    for id in 1_u64..=8_u64 {
        assert!(filter.is_visible(id));
    }

    let expected_order = snap.matched_order.clone();
    let count = expected_order.len();
    assert!(count >= 2);

    let first = filter.next_match();
    assert_eq!(first, Some(expected_order[0]));
    let find_next = unbound_input::CommandId::new(unbound_input::builtin_commands::FIND_NEXT);
    let find_prev = unbound_input::CommandId::new(unbound_input::builtin_commands::FIND_PREV);
    let second = filter.handle_command(&find_next);
    assert_eq!(second, Some(expected_order[1]));
    let back_to_first = filter.handle_command(&find_prev);
    assert_eq!(back_to_first, Some(expected_order[0]));
    let wrap_last = filter.prev_match();
    assert_eq!(wrap_last, Some(expected_order[count - 1]));

    let empty_snap = filter.apply(
        "NoSuchTreeNode",
        &roots,
        &initial_expanded,
        sample_tree_label,
        sample_tree_children,
    );
    assert!(empty_snap.matched_order.is_empty());
    assert!(filter.next_match().is_none());
    assert!(filter.prev_match().is_none());
    assert!(
        filter
            .handle_command(&unbound_input::CommandId::new("unbound.nav.confirm"))
            .is_none()
    );
}

#[test]
fn address_bar_inline_ghost_and_smart_enter_priority() {
    let desc = AddressBarDesc::new(test_rect(), vec!["Users".to_owned(), "alice".to_owned()])
        .with_completion_suggestions(vec![
            "/Users/alice/Documents".to_owned(),
            "/Users/alice/Downloads".to_owned(),
        ]);

    let mut state = AddressBarState::new();
    state.begin_edit("/Users/alice/Doc");

    let ghost = state.inline_ghost_suffix(&desc);
    assert_eq!(ghost.as_deref(), Some("uments"));

    assert!(!state.user_selected_suggestion);
    let handled = state.handle_key(&desc, KeyChord::named("Enter"));
    assert!(handled);
    let events = state.drain_events();
    assert!(events.iter().any(|ev| {
        matches!(ev, AddressBarEvent::PathSubmitted(path) if path == "/Users/alice/Doc")
    }));

    state.begin_edit("/Users/alice/Do");
    let _ = state.handle_key(&desc, KeyChord::named("ArrowDown"));
    assert!(state.user_selected_suggestion);
    let _ = state.handle_key(&desc, KeyChord::named("Enter"));
    let selected_events = state.drain_events();
    let submitted_suggestion = selected_events.iter().any(|ev| {
        matches!(
            ev,
            AddressBarEvent::PathSubmitted(path)
                | AddressBarEvent::HistorySelected { path, .. }
                if path == "/Users/alice/Documents"
        )
    });
    assert!(submitted_suggestion);
}

#[test]
fn address_bar_outside_dismiss_cancels_edit_and_closes_dropdown() {
    let desc = AddressBarDesc::new(test_rect(), vec!["Users".to_owned(), "alice".to_owned()])
        .with_history_paths(vec!["/Users/alice/Projects".to_owned()]);

    let mut state = AddressBarState::new();
    state.begin_edit("/Users/alice");
    let _ = state.open_history_dropdown(&desc);
    assert!(state.editing);
    assert!(state.dropdown_open);

    let dismissed = state.outside_dismiss(1000);
    assert!(dismissed);
    assert!(!state.editing);
    assert!(!state.dropdown_open);

    let events = state.drain_events();
    assert!(
        events
            .iter()
            .any(|ev| matches!(ev, AddressBarEvent::EditCancelled))
    );
}

#[test]
fn address_bar_query_seq_guards_stale_async_completions() {
    let desc = AddressBarDesc::new(test_rect(), vec!["root".to_owned()]);
    let mut state = AddressBarState::new();
    state.begin_edit("/a");

    let _ = state.handle_text_event(&desc, &TextInputEvent::Insert("b".to_owned()));
    let seq1 = state.path_search.query_seq;

    let _ = state.handle_text_event(&desc, &TextInputEvent::Insert("c".to_owned()));
    let seq2 = state.path_search.query_seq;
    assert!(seq2 > seq1);

    assert!(!state.apply_async_completions(seq1, vec!["/ab/stale".to_owned()]));
    assert!(state.apply_async_completions(seq2, vec!["/abc/fresh".to_owned()]));
}

#[test]
fn address_bar_mru_history_delete_and_shift_delete_event() {
    let desc = AddressBarDesc::new(test_rect(), vec!["var".to_owned()])
        .with_history_paths(vec!["/var/log".to_owned(), "/etc/hosts".to_owned()]);

    let mut state = AddressBarState::new();
    assert!(state.open_history_dropdown(&desc));

    let _ = state.handle_key(&desc, KeyChord::named("ArrowDown"));
    let _ = state.handle_command(
        &desc,
        &unbound_input::CommandId::new(unbound_input::builtin_commands::ADDRESS_BAR_DELETE_HISTORY),
    );

    let events = state.drain_events();
    assert!(events.iter().any(|ev| {
        matches!(
            ev,
            AddressBarEvent::HistoryDeleted { index: 0, path } if path == "/var/log"
        )
    }));

    assert!(
        !state
            .history_entries()
            .iter()
            .any(|entry| entry.title == "/var/log" || entry.query == "/var/log")
    );
    assert!(!state.delete_history_at(&desc, 99));
}

#[test]
fn command_palette_pinyin_shuangpin_ime_guard_recency_and_highlights() {
    let commands = vec![
        Command::new(1, "打开文件", "File"),
        Command::new(2, "关闭文件", "File"),
        Command::new(3, "保存配置", "Settings"),
    ];
    let mut state = CommandPaletteState::new(commands);
    state.open();

    state.set_query("dakai");
    let full_pinyin_hits = state.results_with_highlights();
    assert!(!full_pinyin_hits.is_empty());
    assert_eq!(state.commands[full_pinyin_hits[0].index].id, 1);
    assert!(!full_pinyin_hits[0].title_char_ranges.is_empty());

    let shuangpin_cfg = SearchConfig {
        pinyin: Some(PinyinConfig {
            shuangpin_scheme: ShuangpinScheme::Xiaohe,
            enable_full_pinyin: true,
            enable_shuangpin: true,
            enable_full_initials: true,
            enable_shuangpin_initials: true,
        }),
        ..SearchConfig::default()
    };
    state.set_query("bccy");
    let sp_hits = state.results_with_config(shuangpin_cfg);
    assert!(!sp_hits.is_empty());
    assert_eq!(state.commands[sp_hits[0].index].id, 3);

    state.set_query("");
    let _ = state.reduce_text(TextInputEvent::ImePreedit {
        text: "guan".to_owned(),
        cursor: Some(4),
    });
    assert!(state.search.is_composing());
    let _ = state.reduce_text(TextInputEvent::ImeCancel);
    assert!(!state.search.is_composing());
    assert_eq!(state.query(), "");

    state.record_use(2);
    state.record_use(2);
    state.set_query("wenjian");
    let ranked = state.results_with_highlights();
    assert!(ranked.len() >= 2);
    assert_eq!(state.commands[ranked[0].index].id, 2);
    assert!(ranked[0].score > ranked[1].score);
}

#[test]
fn combobox_pinyin_filtering_and_highlight_ranges() {
    let desc = ComboboxDesc::new(
        test_rect(),
        vec![
            ComboItem::new("new", "新建文档"),
            ComboItem::new("del", "删除项目"),
            ComboItem::new("cfg", "Preferences"),
        ],
    );
    let mut state = ComboboxState::new(&desc);
    state.open(&desc);

    state.set_query(&desc, "xinjian");
    assert_eq!(state.filtered(), &[0]);
    assert!(!state.char_ranges_for(0).is_empty());

    let cfg = SearchConfig {
        pinyin: Some(PinyinConfig {
            shuangpin_scheme: ShuangpinScheme::Xiaohe,
            enable_full_pinyin: true,
            enable_shuangpin: true,
            enable_full_initials: true,
            enable_shuangpin_initials: true,
        }),
        ..SearchConfig::default()
    };
    state.set_query(&desc, "uj");
    state.refilter_with_config(&desc, cfg);
    assert!(state.filtered().contains(&1));

    state.set_query(&desc, "nonexistent_combo_item");
    assert!(state.filtered().is_empty());
    assert!(state.char_ranges_for(0).is_empty());
    assert!(state.accept(&desc).is_none());
}

#[test]
fn navigation_view_pinyin_search_and_ime_guard() {
    let desc = NavigationViewDesc::new(
        Rect::new(0.0, 0.0, 1024.0, 640.0),
        vec![
            NavigationViewMenuItem::Item(NavigationViewItem::new(1, "系统设置")),
            NavigationViewMenuItem::Item(NavigationViewItem::new(2, "网络监控")),
            NavigationViewMenuItem::Item(NavigationViewItem::new(3, "日志审计")),
        ],
    )
    .with_auto_suggest_box("Search navigation");

    let mut state = NavigationViewState::from_desc(&desc);

    state.set_search_query("xitong");
    let matches = state.search_menu_items(&desc);
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].0, 1);
    assert!(!matches[0].1.field_matches.is_empty());

    state.set_search_query("");
    let _ = state.reduce_search_text(TextInputEvent::ImePreedit {
        text: "wangluo".to_owned(),
        cursor: Some(7),
    });
    assert!(state.search_box.is_composing());
    let _ = state.reduce_search_text(TextInputEvent::ImeCancel);
    assert!(!state.search_box.is_composing());
    assert_eq!(state.search_query(), "");
}

#[test]
fn generic_data_table_multi_term_and_separator_tolerant_filter() {
    let rows = vec![
        vec![
            "user_profile_service".to_owned(),
            "Active".to_owned(),
            "Beijing".to_owned(),
        ],
        vec![
            "order_history_repo".to_owned(),
            "Paused".to_owned(),
            "Shanghai".to_owned(),
        ],
        vec![
            "user_auth_token".to_owned(),
            "Active".to_owned(),
            "Shenzhen".to_owned(),
        ],
    ];

    let mut state = GenericDataTableState::new();
    state.set_filter_query("userprofile active");
    let matches = state.resolve_visible_matches(&rows);
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].row_index, 0);
    assert!(!matches[0].cell_ranges.is_empty());

    state.set_filter_query("userprofile paused");
    assert!(state.resolve_visible_matches(&rows).is_empty());
}

#[test]
fn transfer_and_shortcut_manager_chinese_pinyin_filter() {
    let transfer = TransferState {
        items: vec![
            TransferItem {
                key: 1,
                label: "权限管理".to_owned(),
                in_target: false,
                checked: false,
            },
            TransferItem {
                key: 2,
                label: "数据备份".to_owned(),
                in_target: false,
                checked: false,
            },
            TransferItem {
                key: 3,
                label: "系统日志".to_owned(),
                in_target: true,
                checked: false,
            },
        ],
    };

    let source_hits = transfer.filter_pane_items(false, "quanxian", SearchConfig::default());
    assert_eq!(source_hits.len(), 1);
    assert_eq!(source_hits[0].0.key, 1);
    assert!(source_hits[0].1.is_some());

    let target_hits = transfer.filter_pane_items(true, "rizhi", SearchConfig::default());
    assert_eq!(target_hits.len(), 1);
    assert_eq!(target_hits[0].0.key, 3);

    let mut registry = CommandRegistry::new();
    registry.register(CommandMeta::new(
        CommandId::new("app.save"),
        "保存工作区",
        "Workspace",
    ));
    registry.register(CommandMeta::new(
        CommandId::new("app.close_tab"),
        "关闭标签页",
        "Tabs",
    ));
    let overrides = KeymapOverrides::new();

    let mut mgr = ShortcutManagerState::new();
    mgr.set_search_query("baocun");
    let filtered = mgr.filtered_bindings_with_outcomes(&registry, &overrides);
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].0.command_id.as_str(), "app.save");
    assert!(filtered[0].1.is_some());

    mgr.set_search_query("nonexistent_shortcut");
    assert!(
        mgr.filtered_bindings_with_outcomes(&registry, &overrides)
            .is_empty()
    );
}

#[test]
fn select_searchable_option_filtering() {
    let mut desc = SelectDesc::new(
        test_rect(),
        vec!["北京".to_owned(), "上海".to_owned(), "深圳".to_owned()],
    );
    desc.searchable = true;

    let filtered = desc.filtered_options("shanghai");
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].0, 1);
    assert_eq!(filtered[0].1, "上海");
    assert!(filtered[0].2.is_some());

    let mut search_state = SelectSearchState::new();
    search_state.select.open();
    search_state.set_query(&desc, "shenzhen");
    search_state.step(&desc, true);
    assert_eq!(search_state.commit(&desc), Some(2));

    assert!(desc.filtered_options("guangzhou").is_empty());
}

#[test]
fn tag_input_suggestion_filtering_and_highlight_commit() {
    let desc = TagInputDesc::new(test_rect()).with_suggestions(["前端架构", "后端服务", "数据库"]);
    let mut state = TagInputState::new();
    state.set_input("qianduan");

    let suggestions = state.filtered_suggestions(&desc);
    assert_eq!(suggestions.len(), 1);
    assert_eq!(suggestions[0].index, 0);
    assert_eq!(suggestions[0].label, "前端架构");
    assert!(!suggestions[0].char_ranges.is_empty());

    assert!(state.step_suggestion(&desc, 1));
    assert!(state.commit_highlighted_suggestion(&desc));
    assert_eq!(state.tags(), &["前端架构".to_owned()]);
}

#[test]
fn cascader_flatten_search_and_full_path_backfill() {
    let desc = CascaderDesc::new(
        test_rect(),
        vec![CascaderOption::branch(
            "huadong",
            "华东",
            vec![
                CascaderOption::branch(
                    "zhejiang",
                    "浙江",
                    vec![CascaderOption::leaf("hangzhou", "杭州")],
                ),
                CascaderOption::branch(
                    "jiangsu",
                    "江苏",
                    vec![CascaderOption::leaf("nanjing", "南京")],
                ),
            ],
        )],
        Vec::new(),
    )
    .with_searchable(true);

    let hits = desc.search_paths("hangzhou");
    assert_eq!(hits.len(), 1);
    assert_eq!(
        hits[0].values,
        vec![
            "huadong".to_owned(),
            "zhejiang".to_owned(),
            "hangzhou".to_owned()
        ]
    );
    assert!(hits[0].display_path.contains("杭州"));
    assert!(!hits[0].char_ranges.is_empty());

    let mut state = CascaderState {
        path: Vec::new(),
        open: true,
        search: unbound_widgets::search_box::SearchBoxState::new(),
    };
    state.select_flat_path(&hits[0]);
    assert_eq!(
        state.path,
        vec![
            "huadong".to_owned(),
            "zhejiang".to_owned(),
            "hangzhou".to_owned()
        ]
    );
}

#[test]
fn property_grid_filter_sections_preserves_matching_groups() {
    let desc = PropertyGridDesc::new(
        Rect::new(0.0, 0.0, 360.0, 400.0),
        vec![
            PropertySection::new("外观 Appearance")
                .with_row(PropertyDesc::new(
                    "主题颜色",
                    PropertyValue::Color("#0078d4".to_owned()),
                ))
                .with_row(
                    PropertyDesc::new("字体大小", PropertyValue::Number(14.0))
                        .with_description("控制正文渲染字号"),
                ),
            PropertySection::new("网络 Network").with_row(PropertyDesc::new(
                "代理地址",
                PropertyValue::Text("127.0.0.1:7890".to_owned()),
            )),
        ],
    );

    let matcher = SearchMatcher::new();
    let sections = desc.filter_sections("ziti", &matcher);
    assert_eq!(sections.len(), 1);
    assert_eq!(sections[0].section_index, 0);
    assert_eq!(sections[0].title, "外观 Appearance");
    assert_eq!(sections[0].rows.len(), 1);
    assert_eq!(sections[0].rows[0].row_index, 1);
    assert!(!sections[0].rows[0].label_ranges.is_empty());

    assert!(
        desc.filter_sections("no_such_property", &matcher)
            .is_empty()
    );
}

#[test]
fn tree_view_search_filter_and_restore_expanded_state() {
    let roots = [TreeRow {
        id: 1,
        logical_id: 1,
        depth: 0,
        has_children: true,
        expanded: true,
        is_loaded: true,
        is_loading: false,
    }];
    let children_of = |id: u64| -> Vec<TreeRow> {
        match id {
            1 => vec![
                TreeRow {
                    id: 2,
                    logical_id: 2,
                    depth: 1,
                    has_children: true,
                    expanded: false,
                    is_loaded: true,
                    is_loading: false,
                },
                TreeRow {
                    id: 3,
                    logical_id: 3,
                    depth: 1,
                    has_children: false,
                    expanded: false,
                    is_loaded: true,
                    is_loading: false,
                },
            ],
            2 => vec![TreeRow {
                id: 4,
                logical_id: 4,
                depth: 2,
                has_children: false,
                expanded: false,
                is_loaded: true,
                is_loading: false,
            }],
            _ => Vec::new(),
        }
    };

    let mut state = TreeViewState::new(36.0);
    state.set_row_label(1, "工作区根目录");
    state.set_row_label(2, "子模块目录");
    state.set_row_label(3, "无关节点");
    state.set_row_label(4, "目标文件");
    state.set_expanded(1, true, &roots, children_of);
    state.rebuild(&roots, children_of);

    assert!(state.row(3).is_some());
    assert!(state.row(4).is_none());

    let snap = state.apply_search_filter("mubiao", &roots, children_of);
    assert_eq!(snap.matched_order, vec![4]);
    assert!(state.row(4).is_some());
    assert!(state.row(2).is_some());
    assert!(state.row(3).is_none());
    assert!(state.search_match_info(4).is_some());

    state.clear_search_filter(&roots, children_of);
    assert!(state.row(3).is_some());
    assert!(state.row(4).is_none());
    if let Some(node2) = state.row(2) {
        assert!(!node2.expanded);
    }
    if let Some(node1) = state.row(1) {
        assert!(node1.expanded);
    }
}

static GLOBAL_PINYIN_TEST_LOCK: Mutex<()> = Mutex::new(());

struct GlobalPinyinGuard {
    previous: PinyinConfig,
    _lock: MutexGuard<'static, ()>,
}

impl GlobalPinyinGuard {
    fn lock() -> Self {
        let lock = GLOBAL_PINYIN_TEST_LOCK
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

#[test]
fn shortcut_bar_filter_supports_pinyin_all_shuangpin_separators_fuzzy_and_global_config() {
    let _guard = GlobalPinyinGuard::lock();
    let mgr = KeybindingManagerState::new(vec![
        ShortcutEntry::new("file.save_shot", "保存截图", "Ctrl+S")
            .with_short_label("保存")
            .with_context("global"),
        ShortcutEntry::new("settings.open", "设置偏好", "Ctrl+,")
            .with_short_label("设置")
            .with_context("global"),
        ShortcutEntry::new("viewport_frame_sel", "框选聚焦", "Ctrl+Shift+F")
            .with_context("viewport"),
        ShortcutEntry::new("file.export_png", "导出图片", "Ctrl+E").with_context("global"),
    ]);

    let all_with_outcomes = mgr.filter_with_outcomes("   ", SearchConfig::new());
    assert_eq!(all_with_outcomes.len(), 4);
    assert!(
        all_with_outcomes
            .iter()
            .all(|(_, outcome)| outcome.is_none())
    );

    let chord_hits = mgr.filter("ctrl+s");
    assert!(!chord_hits.is_empty());
    assert_eq!(chord_hits[0].action_id, "file.save_shot");
    let ctx_hits = mgr.filter("viewport");
    assert_eq!(ctx_hits.len(), 1);
    assert_eq!(ctx_hits[0].action_id, "viewport_frame_sel");

    let full_pinyin = mgr.filter_with_outcomes("baocun", SearchConfig::new());
    assert_eq!(full_pinyin.len(), 1);
    assert_eq!(full_pinyin[0].0.action_id, "file.save_shot");
    assert!(full_pinyin[0].1.as_ref().is_some_and(|o| o.score > 0));

    let initials = mgr.filter("bcjt");
    assert_eq!(initials.len(), 1);
    assert_eq!(initials[0].action_id, "file.save_shot");

    let scheme_cases = [
        (ShuangpinScheme::Xiaohe, "bccy", "uevi"),
        (ShuangpinScheme::Natural, "bkcp", "uevi"),
        (ShuangpinScheme::Microsoft, "bkcp", "uevi"),
        (ShuangpinScheme::Sogou, "bkcp", "uevi"),
        (ShuangpinScheme::Ziguang, "bqcm", "ieui"),
        (ShuangpinScheme::SmartAbc, "bkcn", "veai"),
    ];
    for (scheme, save_code, settings_code) in scheme_cases {
        let cfg = SearchConfig::new().with_shuangpin_scheme(scheme);
        let save_hits = mgr.filter_with_config(save_code, cfg);
        assert_eq!(
            save_hits.first().map(|e| e.action_id.as_str()),
            Some("file.save_shot"),
            "scheme {scheme:?} should match save via {save_code}"
        );
        let settings_hits = mgr.filter_with_config(settings_code, cfg);
        assert_eq!(
            settings_hits.first().map(|e| e.action_id.as_str()),
            Some("settings.open"),
            "scheme {scheme:?} should match settings via {settings_code}"
        );
    }

    assert_eq!(
        mgr.filter("bccy").first().map(|e| e.action_id.as_str()),
        Some("file.save_shot")
    );
    set_global_shuangpin_scheme(ShuangpinScheme::Ziguang);
    assert_eq!(
        mgr.filter("bqcm").first().map(|e| e.action_id.as_str()),
        Some("file.save_shot")
    );
    assert_eq!(
        mgr.filter("ieui").first().map(|e| e.action_id.as_str()),
        Some("settings.open")
    );
    assert!(mgr.filter("bccy").is_empty());

    let sep_hits = mgr.filter("viewportframe");
    assert_eq!(sep_hits.len(), 1);
    assert_eq!(sep_hits[0].action_id, "viewport_frame_sel");

    let fuzzy_hits = mgr.filter("expng");
    assert_eq!(fuzzy_hits.len(), 1);
    assert_eq!(fuzzy_hits[0].action_id, "file.export_png");

    assert!(mgr.filter("nonexistent_shortcut_bar").is_empty());
}

#[test]
fn menu_typeahead_supports_chinese_pinyin_initials_polyphones_and_global_config() {
    let _guard = GlobalPinyinGuard::lock();
    let desc = MenuDesc::new(
        Rect::new(0.0, 0.0, 220.0, 320.0),
        vec![
            MenuItem::action("文件"),
            MenuItem::action("重命名"),
            MenuItem::action("行高调整"),
            MenuItem::action("设置"),
            MenuItem::action("删除").disabled(),
            MenuItem::action("Window"),
            MenuItem::separator(),
            MenuItem::action("长按提示"),
        ],
    );
    let mut state = MenuState::new();

    assert_eq!(state.typeahead(&desc, 'w'), Some(0));
    assert_eq!(state.typeahead(&desc, 'W'), Some(5));
    assert_eq!(state.typeahead(&desc, 'w'), Some(0));

    assert_eq!(state.typeahead(&desc, 'z'), Some(1));
    assert_eq!(state.typeahead(&desc, 'z'), Some(7));
    assert_eq!(state.typeahead(&desc, 'z'), Some(1));

    assert_eq!(state.typeahead(&desc, 'c'), Some(7));
    assert_eq!(state.typeahead(&desc, 'c'), Some(1));

    assert_eq!(state.typeahead(&desc, 'x'), Some(2));
    state.highlighted = None;
    assert_eq!(state.typeahead(&desc, 'h'), Some(2));

    assert_eq!(state.typeahead(&desc, 's'), Some(3));
    assert_eq!(state.typeahead(&desc, 's'), Some(3));

    state.highlighted = None;
    assert_eq!(state.typeahead(&desc, 'u'), Some(3));
    assert_eq!(state.typeahead(&desc, 'v'), Some(7));
    assert_eq!(state.typeahead(&desc, 'v'), Some(1));

    set_global_shuangpin_scheme(ShuangpinScheme::Ziguang);
    state.highlighted = None;
    assert_eq!(state.typeahead(&desc, 'i'), Some(3));
    assert_eq!(state.typeahead(&desc, 'u'), Some(7));
    assert_eq!(state.typeahead(&desc, 'u'), Some(1));

    set_global_pinyin_config(
        PinyinConfig::new()
            .with_full_initials(false)
            .with_shuangpin_initials(false),
    );
    state.highlighted = None;
    assert_eq!(state.typeahead(&desc, 'x'), None);
    assert_eq!(state.typeahead(&desc, 'w'), Some(5));
    assert_eq!(state.typeahead(&desc, '文'), Some(0));

    assert_eq!(state.typeahead(&desc, '\n'), Some(0));
}
