//! 通用排序布局持久化快照、四级 `UiStateScope` 托管、Preview/Commit 隔离与水合清洗集成测试（ADR-0124 / #1712）。

use std::collections::BTreeMap;

use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, LinearOrderNode,
    LinearOrderOverlay, PERSISTED_UI_STATE_SCHEMA_VERSION, PersistedReorderLayout,
    PersistedUiStateSnapshot, ReorderLayoutOverlay, ReorderNode, SanitizeConfig, UiStateScope,
    UserGroupKind, ViewBuilder, WidgetStateStore,
};
use unbound_math::Vec2;
use unbound_widgets::{MAX_USER_NODES_PER_CONTAINER, PersistKey};

const WIDGET_EPHEMERAL_KEY: u64 = 0x1712_0001;
const WIDGET_SCOPED_KEY: u64 = 0x1712_0002;
const WIDGET_SESSION_KEY: u64 = 0x1712_0003;
const WIDGET_PERSISTENT_KEY: u64 = 0x1712_0004;

struct MinimalApp;

impl Application for MinimalApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, _ui: &mut ViewBuilder<'_>) {}
}

fn make_runtime() -> AppRuntime<MinimalApp> {
    let mut rt = AppRuntime::new(MinimalApp, Vec2::new(1024.0, 720.0));
    let _ = rt.frame(1.0 / 60.0);
    rt
}

fn sample_hierarchical(items: &[&str]) -> PersistedReorderLayout {
    PersistedReorderLayout::Hierarchical(ReorderLayoutOverlay::from_item_ids(items.iter().copied()))
}

fn sample_linear(items: &[&str]) -> PersistedReorderLayout {
    PersistedReorderLayout::Linear(LinearOrderOverlay::from_item_ids(items.iter().copied()))
}

#[test]
fn snapshot_v1_backward_compat_skip_empty_and_roundtrip() {
    // 1. 旧版 v1 JSON 缺少 reorder_layouts 字段时必须无损反序列化。
    let legacy_v1 = r#"{
        "schema_version": 1,
        "scroll_offsets": {
            "nav/main/scroll": { "x": 0.0, "y": 96.0 }
        }
    }"#;
    let parsed: PersistedUiStateSnapshot =
        serde_json::from_str(legacy_v1).expect("legacy v1 json should deserialize");
    assert_eq!(parsed.schema_version, PERSISTED_UI_STATE_SCHEMA_VERSION);
    assert!(parsed.reorder_layouts.is_empty());

    // 2. reorder_layouts 为空时必须跳过序列化，避免污染旧版输出。
    let default_json =
        serde_json::to_string(&PersistedUiStateSnapshot::default()).expect("serialize default");
    assert!(!default_json.contains("reorder_layouts"));

    // 3. 含层级与一维排序覆盖层的快照必须往返一致。
    let mut snap = PersistedUiStateSnapshot::default();
    snap.reorder_layouts.insert(
        PersistKey::new("nav/main/layout"),
        PersistedReorderLayout::Hierarchical(ReorderLayoutOverlay {
            nodes: vec![
                ReorderNode::ItemRef("item:home".to_owned()),
                ReorderNode::UserSeparator {
                    id: "user_sep:1".to_owned(),
                },
                ReorderNode::UserGroup {
                    id: "user_grp:1".to_owned(),
                    title: "Tools".to_owned(),
                    kind: UserGroupKind::Collapsible,
                    collapsed: false,
                    children: vec![ReorderNode::ItemRef("item:inspector".to_owned())],
                },
            ],
        }),
    );
    snap.reorder_layouts.insert(
        PersistKey::new("toolbar/main/layout"),
        PersistedReorderLayout::Linear(LinearOrderOverlay {
            nodes: vec![
                LinearOrderNode::ItemRef("item:save".to_owned()),
                LinearOrderNode::UserSeparator {
                    id: "user_sep:1".to_owned(),
                },
                LinearOrderNode::ItemRef("item:export".to_owned()),
            ],
        }),
    );

    let encoded = serde_json::to_string(&snap).expect("serialize snapshot with reorder_layouts");
    assert!(encoded.contains("reorder_layouts"));
    let decoded: PersistedUiStateSnapshot =
        serde_json::from_str(&encoded).expect("deserialize roundtrip snapshot");
    assert_eq!(decoded, snap);
}

#[test]
fn widget_state_store_four_scopes_preview_commit_and_cascade_gc() {
    let mut store = WidgetStateStore::new();
    let scope_ephemeral = UiStateScope::Ephemeral;
    let scope_scoped = UiStateScope::scoped(42, "tab/columns");
    let scope_session = UiStateScope::session("toolbar/session");
    let scope_persistent = UiStateScope::persistent("nav/main/layout");

    assert!(!store.is_persisted_reorder_dirty());
    assert_eq!(store.persisted_reorder_revision(), 0);

    // Ephemeral / Scoped / Session 提交绝不置脏标、不递增版本号。
    assert!(store.reorder_layouts_mut().set(
        WIDGET_EPHEMERAL_KEY,
        &scope_ephemeral,
        sample_linear(&["a", "b"]),
    ));
    assert!(store.reorder_layouts_mut().set(
        WIDGET_SCOPED_KEY,
        &scope_scoped,
        sample_linear(&["c", "d"]),
    ));
    assert!(store.reorder_layouts_mut().set(
        WIDGET_SESSION_KEY,
        &scope_session,
        sample_linear(&["e", "f"]),
    ));
    assert!(!store.is_persisted_reorder_dirty());
    assert_eq!(store.persisted_reorder_revision(), 0);
    assert!(store.reorder_layouts().export_persisted().is_empty());

    // Preview 期更新与 Esc 取消：resolve 可见预览，但不写持久化、不置脏、不递增 revision。
    let preview_layout = sample_hierarchical(&["item:b", "item:a"]);
    store
        .reorder_layouts_mut()
        .set_preview(WIDGET_PERSISTENT_KEY, preview_layout.clone());
    assert_eq!(
        store
            .reorder_layouts()
            .resolve(WIDGET_PERSISTENT_KEY, &scope_persistent),
        Some(&preview_layout)
    );
    assert_eq!(
        store
            .reorder_layouts()
            .get(WIDGET_PERSISTENT_KEY, &scope_persistent),
        None
    );
    assert!(!store.is_persisted_reorder_dirty());
    assert_eq!(store.persisted_reorder_revision(), 0);
    assert!(store.reorder_layouts().export_persisted().is_empty());

    assert!(
        store
            .reorder_layouts_mut()
            .cancel_preview(WIDGET_PERSISTENT_KEY)
    );
    assert_eq!(
        store
            .reorder_layouts()
            .resolve(WIDGET_PERSISTENT_KEY, &scope_persistent),
        None
    );
    assert!(!store.is_persisted_reorder_dirty());
    assert_eq!(store.persisted_reorder_revision(), 0);

    // Preview 提交至 Persistent 作用域：一次性置脏标并递增 revision。
    store
        .reorder_layouts_mut()
        .set_preview(WIDGET_PERSISTENT_KEY, preview_layout.clone());
    assert!(
        store
            .reorder_layouts_mut()
            .commit_preview(WIDGET_PERSISTENT_KEY, &scope_persistent)
    );
    assert!(store.is_persisted_reorder_dirty());
    assert_eq!(store.persisted_reorder_revision(), 1);
    assert!(store.take_persisted_reorder_dirty());
    assert!(!store.is_persisted_reorder_dirty());

    // 重复提交完全相同的布局不置脏、不递增 revision。
    assert!(!store.reorder_layouts_mut().set(
        WIDGET_PERSISTENT_KEY,
        &scope_persistent,
        preview_layout,
    ));
    assert!(!store.is_persisted_reorder_dirty());
    assert_eq!(store.persisted_reorder_revision(), 1);

    // 恢复默认（remove）实际移除 Persistent 记录时置脏并递增 revision。
    assert!(
        store
            .reorder_layouts_mut()
            .remove(WIDGET_PERSISTENT_KEY, &scope_persistent)
    );
    assert!(store.is_persisted_reorder_dirty());
    assert_eq!(store.persisted_reorder_revision(), 2);
    assert!(store.take_persisted_reorder_dirty());
    // 再次 remove 不存在的键不置脏。
    assert!(
        !store
            .reorder_layouts_mut()
            .remove(WIDGET_PERSISTENT_KEY, &scope_persistent)
    );
    assert!(!store.is_persisted_reorder_dirty());
    assert_eq!(store.persisted_reorder_revision(), 2);

    // Scoped 级联 GC：release_scope 清理 Scoped 条目，不影响 Session。
    assert_eq!(store.reorder_layouts().scoped_entry_count(42), 1);
    let _ = store.release_scope(42);
    assert_eq!(store.reorder_layouts().scoped_entry_count(42), 0);
    assert_eq!(
        store
            .reorder_layouts()
            .get(WIDGET_SCOPED_KEY, &scope_scoped),
        None
    );
    assert!(
        store
            .reorder_layouts()
            .get(WIDGET_SESSION_KEY, &scope_session)
            .is_some()
    );

    // Ephemeral 在节点卸载帧末自动回收。
    store.begin_frame();
    let _ = store.use_state::<u32>(WIDGET_EPHEMERAL_KEY);
    let _ = store.end_frame();
    assert!(
        store
            .reorder_layouts()
            .get(WIDGET_EPHEMERAL_KEY, &scope_ephemeral)
            .is_some()
    );
    store.begin_frame();
    let changes = store.end_frame();
    assert!(changes.unmounted.contains(&WIDGET_EPHEMERAL_KEY));
    assert_eq!(
        store
            .reorder_layouts()
            .get(WIDGET_EPHEMERAL_KEY, &scope_ephemeral),
        None
    );
}

#[test]
fn runtime_hydrate_sanitizes_without_dirty_and_preserves_orphan_keys() {
    let mut rt = make_runtime();
    let nav_key = PersistKey::new("nav/main/layout");
    let orphan_key = PersistKey::new("plugin/unmounted/sidebar");

    // 构造包含超限 3 层嵌套、控制字符标题、空白标题、重复项、环形分组与 > 128 分隔线的脏快照。
    let mut raw_nodes = vec![
        ReorderNode::ItemRef("item:home".to_owned()),
        ReorderNode::ItemRef("item:home".to_owned()), // 重复项
        ReorderNode::UserGroup {
            id: "user_grp:1".to_owned(),
            title: "  \u{0007}Outer\nGroup  ".to_owned(),
            kind: UserGroupKind::Collapsible,
            collapsed: false,
            children: vec![
                ReorderNode::UserGroup {
                    id: "user_grp:1".to_owned(), // 环形引用，应打断并保留业务项
                    title: "Cycle".to_owned(),
                    kind: UserGroupKind::Collapsible,
                    collapsed: false,
                    children: vec![ReorderNode::ItemRef("item:cycle_saved".to_owned())],
                },
                ReorderNode::UserGroup {
                    id: "user_grp:2".to_owned(),
                    title: "   \t\r\n  ".to_owned(), // 空白标题，回退默认英文名
                    kind: UserGroupKind::Collapsible,
                    collapsed: false,
                    children: vec![ReorderNode::UserGroup {
                        id: "user_grp:3".to_owned(), // 第 3 层超限，应平铺提级不丢业务项
                        title: "TooDeep".to_owned(),
                        kind: UserGroupKind::Collapsible,
                        collapsed: false,
                        children: vec![ReorderNode::ItemRef("item:deep_leaf".to_owned())],
                    }],
                },
            ],
        },
    ];
    for seq in 1..=(MAX_USER_NODES_PER_CONTAINER + 20) {
        raw_nodes.push(ReorderNode::UserSeparator {
            id: format!("user_sep:{seq}"),
        });
    }

    let mut reorder_layouts = BTreeMap::new();
    reorder_layouts.insert(
        nav_key.clone(),
        PersistedReorderLayout::Hierarchical(ReorderLayoutOverlay { nodes: raw_nodes }),
    );
    reorder_layouts.insert(
        orphan_key.clone(),
        sample_linear(&["col:alpha", "col:beta"]),
    );

    let incoming = PersistedUiStateSnapshot {
        reorder_layouts,
        ..PersistedUiStateSnapshot::default()
    };

    // 水合前先做一次持久化提交以验证水合不会递增已有 revision，且会将脏标清零。
    let pre_scope = UiStateScope::persistent("temp/pre");
    assert!(rt.commit_reorder_layout(
        WIDGET_PERSISTENT_KEY,
        &pre_scope,
        sample_linear(&["x", "y"]),
    ));
    assert!(rt.is_persisted_reorder_dirty());
    assert_eq!(rt.persisted_reorder_revision(), 1);

    rt.hydrate_persisted_ui_state(incoming);
    assert!(
        !rt.is_persisted_reorder_dirty(),
        "hydrate must not mark dirty"
    );
    assert_eq!(
        rt.persisted_reorder_revision(),
        1,
        "hydrate must not increment revision"
    );

    // 写入非 Persistent 作用域与 Preview，验证导出时绝不泄漏。
    let scoped = UiStateScope::scoped(99, "local/list");
    let session = UiStateScope::session("session/toolbar");
    let _ = rt.commit_reorder_layout(WIDGET_SCOPED_KEY, &scoped, sample_linear(&["s1"]));
    let _ = rt.commit_reorder_layout(WIDGET_SESSION_KEY, &session, sample_linear(&["t1"]));
    rt.set_reorder_layout_preview(WIDGET_PERSISTENT_KEY, sample_linear(&["preview_only"]));
    assert!(!rt.is_persisted_reorder_dirty());
    assert_eq!(rt.persisted_reorder_revision(), 1);

    // 导出快照：仅包含水合后的 nav_key（已清洗）与 orphan_key（未挂载但完整保留）。
    let exported = rt.export_persisted_ui_state();
    assert_eq!(exported.reorder_layouts.len(), 2);
    assert_eq!(
        exported.reorder_layouts.get(&orphan_key),
        Some(&sample_linear(&["col:alpha", "col:beta"]))
    );

    let Some(PersistedReorderLayout::Hierarchical(cleaned_nav)) =
        exported.reorder_layouts.get(&nav_key)
    else {
        panic!("expected hierarchical layout for nav/main/layout");
    };

    // 校验清洗不变量：深度 <= 2、业务项零丢失且去重、用户节点 <= 128、标题清洗与回退生效。
    let max_depth = cleaned_nav
        .nodes
        .iter()
        .map(ReorderNode::max_group_depth)
        .max()
        .unwrap_or(0);
    assert!(max_depth <= SanitizeConfig::navigation().max_group_depth);

    let mut items = Vec::new();
    let mut user_nodes = 0usize;
    let mut group_titles = Vec::new();
    fn walk(
        nodes: &[ReorderNode],
        items: &mut Vec<String>,
        user_nodes: &mut usize,
        titles: &mut Vec<String>,
    ) {
        for node in nodes {
            match node {
                ReorderNode::ItemRef(id) => items.push(id.clone()),
                ReorderNode::UserSeparator { .. } => *user_nodes += 1,
                ReorderNode::UserGroup {
                    title, children, ..
                } => {
                    *user_nodes += 1;
                    titles.push(title.clone());
                    walk(children, items, user_nodes, titles);
                }
            }
        }
    }
    walk(
        &cleaned_nav.nodes,
        &mut items,
        &mut user_nodes,
        &mut group_titles,
    );

    assert_eq!(
        items,
        vec![
            "item:home".to_owned(),
            "item:cycle_saved".to_owned(),
            "item:deep_leaf".to_owned(),
        ]
    );
    assert!(user_nodes <= MAX_USER_NODES_PER_CONTAINER);
    assert!(group_titles.iter().any(|t| t == "OuterGroup"));
    assert!(group_titles.iter().any(|t| t == "New Group"));

    // 验证 runtime.release_scope 同步级联清理 Scoped 排序布局。
    assert!(
        rt.resolve_reorder_layout(WIDGET_SCOPED_KEY, &scoped)
            .is_some()
    );
    let _ = rt.release_scope(99);
    assert!(
        rt.resolve_reorder_layout(WIDGET_SCOPED_KEY, &scoped)
            .is_none()
    );
}

#[test]
fn app_runtime_auto_bridges_navigation_view_reorder_persistence_and_context_menu() {
    use unbound_input::PointerButton;
    use unbound_math::Rect;
    use unbound_widgets::navigation_view::DEFAULT_NAVIGATION_VIEW_REORDER_PERSIST_KEY;
    use unbound_widgets::{
        NavigationViewDesc, NavigationViewItem, NavigationViewMenuItem,
        NavigationViewPaneDisplayMode, NavigationViewState,
    };

    const NAV_KEY: u64 = 0x1718_0001;

    struct NavApp {
        desc: NavigationViewDesc,
    }

    impl Application for NavApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.add(NAV_KEY, self.desc.clone());
        }
    }

    let desc = NavigationViewDesc::new(
        Rect::new(0.0, 0.0, 1024.0, 720.0),
        vec![
            NavigationViewMenuItem::item(NavigationViewItem::new(1, "Home").with_id("home")),
            NavigationViewMenuItem::item(NavigationViewItem::new(2, "Files").with_id("files")),
            NavigationViewMenuItem::item(NavigationViewItem::new(3, "Tools").with_id("tools")),
        ],
    )
    .pane_display_mode(NavigationViewPaneDisplayMode::Left);

    // 1. 挂载前向 AppRuntime 水合快照 -> 挂载后自动水合至 NavigationViewState 且不置脏标。
    let mut rt = AppRuntime::new(NavApp { desc: desc.clone() }, Vec2::new(1024.0, 720.0));
    let mut initial_snap = PersistedUiStateSnapshot::default();
    initial_snap.reorder_layouts.insert(
        PersistKey::new(DEFAULT_NAVIGATION_VIEW_REORDER_PERSIST_KEY),
        sample_hierarchical(&["tools", "home", "files"]),
    );
    rt.hydrate_persisted_ui_state(initial_snap);
    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.is_persisted_reorder_dirty());
    assert_eq!(rt.persisted_reorder_revision(), 0);

    let hydrated_overlay = rt
        .with_state::<NavigationViewState, _>(NAV_KEY, |st| st.export_reorder_overlay(&desc))
        .expect("NavigationViewState must auto-hydrate from WidgetStateStore::reorder_layouts");
    assert_eq!(
        hydrated_overlay.nodes,
        vec![
            ReorderNode::ItemRef("tools".to_owned()),
            ReorderNode::ItemRef("home".to_owned()),
            ReorderNode::ItemRef("files".to_owned()),
        ]
    );

    // 2. 右键点击导航项 -> AppRuntime 自动将 AppEvent::ContextMenu 路由至 NavigationViewState。
    let first_row_center = rt.with_state::<NavigationViewState, _>(NAV_KEY, |nav_state| {
        let layout = desc.compute_layout(nav_state);
        layout
            .rows
            .iter()
            .find(|r| r.item_id() == Some(3))
            .expect("tools row")
            .rect
            .center()
    });
    let _ = rt.pointer_move(first_row_center);
    let _ = rt.pointer_down(first_row_center, PointerButton::Right);
    let _ = rt.pointer_up(first_row_center, PointerButton::Right);
    let menu_anchor = rt
        .with_state::<NavigationViewState, _>(NAV_KEY, |st| {
            st.context_menu.as_ref().map(|m| m.anchor)
        })
        .expect(
            "AppEvent::ContextMenu must auto-route to NavigationViewState::handle_context_menu",
        );

    // 3. 点击右键菜单首项（在上方插入分隔线）-> 自动回写 WidgetStateStore::reorder_layouts 并置脏标。
    let menu_item_pos = Vec2::new(menu_anchor.x + 20.0, menu_anchor.y + 4.0 + 14.0);
    let _ = rt.pointer_move(menu_item_pos);
    let _ = rt.pointer_down(menu_item_pos, PointerButton::Left);
    let _ = rt.pointer_up(menu_item_pos, PointerButton::Left);

    assert!(
        rt.is_persisted_reorder_dirty(),
        "committing reorder action through AppRuntime must auto-sync and mark reorder dirty"
    );
    assert!(rt.persisted_reorder_revision() >= 1);
    let exported = rt.export_persisted_ui_state();
    assert!(
        exported.reorder_layouts.contains_key(&PersistKey::new(
            DEFAULT_NAVIGATION_VIEW_REORDER_PERSIST_KEY
        )),
        "exported PersistedUiStateSnapshot must contain auto-synced nav/main/layout"
    );
}
