//! Chrome 风格可视化 UI DevTools L2 无头交互回归测试套件（Spec #613 / 工单 #665）。
//!
//! 仅验证外部可观测行为，覆盖全部架构红线：
//! 1. 热键解耦：`F12` / `Ctrl+Shift+I` 独占 DevTools，`F9` 独占 `PerformanceMonitor`；
//! 2. Pick 模式拾取与防穿透、零自拾取（含配对 `pointer_up` 吞噬）；
//! 3. DevTools 抽屉面板完全阻断底层按钮点击与滚轮事件穿透；
//! 4. 面板完整交互：搜索框焦点与键盘隔离、祖先路径保留与清空恢复、树折叠/展开/悬停/选中、
//!    三详情 Tab 切换、源码位置复制、违规项点击跳转、渲染诊断叠层切换、停靠切换与拖拽调宽；
//! 5. ADR-0071 零自激重绘：含几何违规节点并开启 DevTools 后，连续静置 5 帧保持 `DirtyFlags::NONE`。

use unbound_abi::{Dim, Edges, NodeFlags, RawNodeDesc};
use unbound_app::testing::{HeadlessTestHarness, InteractionDriver};
use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome, Modifiers,
    ViewBuilder,
};
use unbound_devtools::{
    DevToolsDockSide, DevToolsEventFilter, DevToolsLayoutSnapshot, DevToolsTab,
    DevToolsTargetWindow, PseudoStateKind, devtools_copy_source_key, devtools_dock_option_key,
    devtools_dock_toggle_key, devtools_resize_handle_key, devtools_search_box_key,
    devtools_tab_key, devtools_toggle_hit_regions_key, devtools_toggle_layout_bounds_key,
    devtools_toggle_violations_key, devtools_tree_row_key, devtools_tree_toggle_key,
    devtools_violation_row_key, is_devtools_key,
};
use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};
use unbound_widgets::{ButtonDesc, ButtonVariant, PointerPhase, ScrollPersistence, ScrollableArea};

const ROOT_KEY: u64 = 1000;
const LEFT_SECTION_KEY: u64 = 1100;
const TARGET_BTN_KEY: u64 = 1101;
const SIBLING_BTN_KEY: u64 = 1102;
const TINY_VIOLATION_KEY: u64 = 1103;
const RIGHT_PANEL_AREA_KEY: u64 = 1200;
const RIGHT_BTN_KEY: u64 = 1201;
const RIGHT_SCROLL_KEY: u64 = 1202;

/// DevTools L2 回归测试共用应用状态。
#[derive(Default)]
struct DevToolsProbeState {
    left_clicks: u32,
    right_clicks: u32,
    wheel_events: u32,
    received_keys: Vec<AppKey>,
    received_texts: Vec<String>,
}

/// 构造包含左侧交互按钮、右侧可滚动区/按钮与可选几何违规节点的测试应用。
struct DevToolsProbeApp {
    include_violation: bool,
}

impl DevToolsProbeApp {
    const fn new(include_violation: bool) -> Self {
        Self { include_violation }
    }
}

impl Application for DevToolsProbeApp {
    type State = DevToolsProbeState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        DevToolsProbeState::default()
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::Click { node, .. } if node == TARGET_BTN_KEY => {
                state.left_clicks += 1;
                EventOutcome::new(DirtyFlags::PAINT)
            }
            AppEvent::Click { node, .. } if node == RIGHT_BTN_KEY => {
                state.right_clicks += 1;
                EventOutcome::new(DirtyFlags::PAINT)
            }
            AppEvent::Wheel { .. } => {
                state.wheel_events += 1;
                EventOutcome::new(DirtyFlags::PAINT)
            }
            AppEvent::Key { key, pressed, .. } if pressed => {
                state.received_keys.push(key);
                EventOutcome::new(DirtyFlags::NONE)
            }
            AppEvent::Text { text } => {
                state.received_texts.push(text);
                EventOutcome::new(DirtyFlags::NONE)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
        view.container(
            ROOT_KEY,
            RawNodeDesc::container()
                .row()
                .width(Dim::px(1280.0))
                .height(Dim::px(800.0)),
            |root| {
                // 左侧区域：嵌套分组 + 目标按钮 + 兄弟按钮 + 可选几何违规节点（6x6 触控目标过小）。
                root.container(
                    LEFT_SECTION_KEY,
                    RawNodeDesc::container()
                        .column()
                        .width(Dim::px(640.0))
                        .height(Dim::px(800.0))
                        .padding(Edges::all(24.0))
                        .gap(16.0),
                    |left| {
                        left.button(
                            TARGET_BTN_KEY,
                            ButtonDesc::label("TargetAction").variant(ButtonVariant::Primary),
                        );
                        left.button(
                            SIBLING_BTN_KEY,
                            ButtonDesc::label("OtherAction").variant(ButtonVariant::Secondary),
                        );
                        if self.include_violation {
                            left.container(
                                TINY_VIOLATION_KEY,
                                RawNodeDesc::container()
                                    .size(6.0, 6.0)
                                    .flags(NodeFlags::INTERACTIVE),
                                |_| {},
                            );
                        }
                    },
                );

                // 右侧区域：刻意布置在默认右侧 DevTools 抽屉（宽度 380px，x >= 900）覆盖范围内。
                root.container(
                    RIGHT_PANEL_AREA_KEY,
                    RawNodeDesc::container()
                        .column()
                        .width(Dim::px(640.0))
                        .height(Dim::px(800.0))
                        .padding(Edges::ltrb(320.0, 40.0, 40.0, 40.0))
                        .gap(20.0),
                    |right| {
                        right.button(
                            RIGHT_BTN_KEY,
                            ButtonDesc::label("CoveredRightButton").variant(ButtonVariant::Primary),
                        );
                        // 注册右侧瞬态可滚动区域（显式遵循 ADR-0062）。
                        right.register_scroll_area(ScrollableArea::vertical(
                            RIGHT_SCROLL_KEY,
                            Rect::new(920.0, 120.0, 320.0, 520.0),
                            2400.0,
                            ScrollPersistence::Ephemeral,
                        ));
                    },
                );
            },
        );
    }
}

/// 构造 `Ctrl+Shift` 修饰键组合。
const fn ctrl_shift() -> Modifiers {
    Modifiers {
        ctrl: true,
        shift: true,
        alt: false,
        meta: false,
    }
}

/// 在最近一帧 DevTools 快照中查找指定节点键对应的 `snapshot.nodes` 下标。
fn devtools_node_index<A: Application>(rt: &AppRuntime<A>, node_key: u64) -> usize {
    rt.inspector()
        .last_snapshot()
        .expect("DevTools snapshot must exist")
        .nodes
        .iter()
        .position(|n| n.key == node_key)
        .unwrap_or_else(|| panic!("expected node key {node_key} in DevTools snapshot"))
}

/// 在当前帧的命中区域表中查找指定 DevTools 热区键的可点击中心点（自动避开裁剪区外侧）。
fn devtools_hit_center<A: Application>(rt: &AppRuntime<A>, key: u64) -> Vec2 {
    let region = rt
        .router()
        .regions()
        .iter()
        .rev()
        .find(|r| r.node == key)
        .unwrap_or_else(|| panic!("expected devtools hit region for key {key:#x}"));
    if let Some(clip) = region.clip {
        let min_x = region.bounds.origin.x.max(clip.rect.origin.x);
        let min_y = region.bounds.origin.y.max(clip.rect.origin.y);
        let max_x = region.bounds.max().x.min(clip.rect.max().x);
        let max_y = region.bounds.max().y.min(clip.rect.max().y);
        assert!(
            max_x > min_x && max_y > min_y,
            "devtools hit region {key:#x} is completely clipped out: bounds={:?}, clip={:?}",
            region.bounds,
            clip.rect
        );
        Vec2::new((min_x + max_x) * 0.5, (min_y + max_y) * 0.5)
    } else {
        region.bounds.center()
    }
}

#[test]
fn devtools_hotkeys_decoupled_from_performance_monitor() {
    let mut harness = HeadlessTestHarness::new(DevToolsProbeApp::new(false), 1280, 800);
    harness.step_frames(1, 1.0 / 60.0);

    assert!(!harness.runtime().inspector().enabled());
    assert!(!harness.runtime().is_performance_monitor_active());

    // 1. F12 仅开启/关闭 DevTools，PerformanceMonitor 始终保持关闭。
    harness.key_tap(AppKey::F(12), Modifiers::default());
    harness.step_frames(1, 1.0 / 60.0);
    assert!(harness.runtime().inspector().enabled());
    assert!(!harness.runtime().is_performance_monitor_active());

    harness.key_tap(AppKey::F(12), Modifiers::default());
    harness.step_frames(1, 1.0 / 60.0);
    assert!(!harness.runtime().inspector().enabled());
    assert!(!harness.runtime().is_performance_monitor_active());

    // 2. Ctrl+Shift+I 可切换 DevTools，且同样不触发 PerformanceMonitor。
    harness.key_tap(AppKey::Character('i'), ctrl_shift());
    harness.step_frames(1, 1.0 / 60.0);
    assert!(harness.runtime().inspector().enabled());
    assert!(!harness.runtime().is_performance_monitor_active());

    harness.key_tap(AppKey::Character('I'), ctrl_shift());
    harness.step_frames(1, 1.0 / 60.0);
    assert!(!harness.runtime().inspector().enabled());
    assert!(!harness.runtime().is_performance_monitor_active());

    // 3. F9 仅开启/关闭 PerformanceMonitor，DevTools 始终保持关闭。
    harness.key_tap(
        AppKey::Character('o'),
        Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::default()
        },
    );
    harness.step_frames(1, 1.0 / 60.0);
    assert!(harness.runtime().is_performance_monitor_active());
    assert!(!harness.runtime().inspector().enabled());

    harness.key_tap(
        AppKey::Character('o'),
        Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::default()
        },
    );
    harness.step_frames(1, 1.0 / 60.0);
    assert!(!harness.runtime().is_performance_monitor_active());
    assert!(!harness.runtime().inspector().enabled());
}

#[test]
fn devtools_pick_mode_selects_without_passthrough_or_self_pick() {
    let mut harness = HeadlessTestHarness::new(DevToolsProbeApp::new(false), 1280, 800);
    harness.step_frames(1, 1.0 / 60.0);

    let btn_rect = harness
        .runtime()
        .widget_rect(TARGET_BTN_KEY)
        .expect("target button rect must be laid out");
    let btn_center = btn_rect.center();

    // Ctrl+Shift+C 自动打开 DevTools 并进入 Pick 模式。
    harness.key_tap(AppKey::Character('c'), ctrl_shift());
    harness.step_frames(1, 1.0 / 60.0);
    assert!(harness.runtime().inspector().enabled());
    assert!(harness.runtime().devtools_state().pick_mode.is_active());

    // 1. 鼠标悬停到页面左侧按钮：inspector().picked() 必须命中该按钮。
    let _ = harness.runtime_mut().pointer_move(btn_center);
    harness.step_frames(1, 1.0 / 60.0);
    let picked = harness
        .runtime()
        .inspector()
        .picked()
        .expect("pick mode hover must report target button");
    assert_eq!(picked.key, TARGET_BTN_KEY);

    // 2. 鼠标悬停到右侧 DevTools 面板：严禁自拾取（不得命中 DEVTOOLS_KEY_BASE）。
    let panel_rect = harness
        .runtime()
        .devtools_state()
        .panel_rect(Vec2::new(1280.0, 800.0));
    let _ = harness.runtime_mut().pointer_move(panel_rect.center());
    harness.step_frames(1, 1.0 / 60.0);
    if let Some(panel_picked) = harness.runtime().inspector().picked() {
        assert!(
            !is_devtools_key(panel_picked.key),
            "DevTools must never self-pick its own panel node: {:#x}",
            panel_picked.key
        );
    }

    // 3. 鼠标回到按钮并执行完整 pointer_down + pointer_up：锁定选中、退出 Pick 且底层零穿透。
    let _ = harness.runtime_mut().pointer_move(btn_center);
    let _ = harness
        .runtime_mut()
        .pointer_down(btn_center, PointerButton::Left);
    let _ = harness
        .runtime_mut()
        .pointer_up(btn_center, PointerButton::Left);
    harness.step_frames(1, 1.0 / 60.0);

    assert_eq!(
        harness.runtime().devtools_state().selected_key,
        Some(TARGET_BTN_KEY)
    );
    assert!(!harness.runtime().devtools_state().pick_mode.is_active());
    assert_eq!(
        harness.runtime().state().left_clicks,
        0,
        "Pick click must be fully consumed without triggering underlying button"
    );
}

#[test]
fn devtools_panel_blocks_click_and_wheel_passthrough() {
    let mut harness = HeadlessTestHarness::new(DevToolsProbeApp::new(false), 1280, 800);
    harness.step_frames(1, 1.0 / 60.0);

    let right_btn_rect = harness
        .runtime()
        .widget_rect(RIGHT_BTN_KEY)
        .expect("right button rect must exist");
    let right_btn_center = right_btn_rect.center();

    // 按 F12 打开右侧 DevTools 抽屉覆盖右侧按钮与可滚动容器。
    harness.key_tap(AppKey::F(12), Modifiers::default());
    harness.step_frames(1, 1.0 / 60.0);

    let panel_rect = harness
        .runtime()
        .devtools_state()
        .panel_rect(Vec2::new(1280.0, 800.0));
    assert!(
        panel_rect.contains_point(right_btn_center),
        "right button center {right_btn_center:?} must be covered by DevTools panel {panel_rect:?}"
    );

    let scroll_before = harness.runtime().context().scroll_offset(RIGHT_SCROLL_KEY);

    // 点击被面板覆盖的右侧按钮位置，并在右侧滚动区域上方滚动滚轮。
    harness.click(right_btn_center);
    let wheel_pos = Vec2::new(panel_rect.center().x, 300.0);
    harness.wheel(wheel_pos, Vec2::new(0.0, 120.0));
    harness.step_frames(1, 1.0 / 60.0);

    assert_eq!(
        harness.runtime().state().right_clicks,
        0,
        "clicks on DevTools panel must not pass through to underlying button"
    );
    assert_eq!(
        harness.runtime().state().wheel_events,
        0,
        "wheel events over DevTools panel must not pass through to underlying app"
    );
    assert_eq!(
        harness.runtime().context().scroll_offset(RIGHT_SCROLL_KEY),
        scroll_before,
        "underlying scroll container offset must remain unchanged"
    );
}

#[test]
fn devtools_panel_tree_tabs_search_and_keyboard_isolation() {
    let mut harness = HeadlessTestHarness::new(DevToolsProbeApp::new(true), 1280, 800);
    harness.runtime_mut().enable_debug_sanitizers(true);
    harness.step_frames(1, 1.0 / 60.0);

    // 打开 DevTools 面板。
    harness.key_tap(AppKey::F(12), Modifiers::default());
    harness.step_frames(1, 1.0 / 60.0);
    assert!(harness.runtime().inspector().enabled());

    // 确认初始违规体检已捕获 6x6 违规节点。
    assert!(
        !harness.runtime().inspector().violations().is_empty(),
        "6x6 interactive node must produce at least one violation"
    );
    let expected_violation_node = harness.runtime().inspector().violations()[0].node;

    // 预先展开应用根节点 ROOT_KEY（其位于世界隐式根节点下方），再展开 LEFT_SECTION_KEY，
    // 便于验证搜索过滤与清空搜索词后无损恢复展开态。
    if !harness
        .runtime()
        .devtools_state()
        .expanded_keys
        .contains(&ROOT_KEY)
    {
        let root_idx = devtools_node_index(harness.runtime(), ROOT_KEY);
        let root_toggle =
            devtools_hit_center(harness.runtime(), devtools_tree_toggle_key(root_idx));
        harness.click(root_toggle);
        harness.step_frames(1, 1.0 / 60.0);
    }
    if !harness
        .runtime()
        .devtools_state()
        .expanded_keys
        .contains(&LEFT_SECTION_KEY)
    {
        let section_idx = devtools_node_index(harness.runtime(), LEFT_SECTION_KEY);
        let section_toggle =
            devtools_hit_center(harness.runtime(), devtools_tree_toggle_key(section_idx));
        harness.click(section_toggle);
        harness.step_frames(1, 1.0 / 60.0);
    }

    // 1. 搜索框聚焦、文本过滤、祖先路径保留、Backspace/Esc 与键盘隔离。
    let search_pos = devtools_hit_center(harness.runtime(), devtools_search_box_key());
    harness.click(search_pos);
    harness.step_frames(1, 1.0 / 60.0);
    assert!(harness.runtime().devtools_state().search_focused);

    let keys_before = harness.runtime().state().received_keys.len();
    let texts_before = harness.runtime().state().received_texts.len();

    harness.text_input("target");
    harness.step_frames(1, 1.0 / 60.0);
    assert_eq!(harness.runtime().devtools_state().search_query(), "target");
    assert_eq!(
        harness.runtime().state().received_keys.len(),
        keys_before,
        "underlying app must receive zero key events while search box is focused"
    );
    assert_eq!(
        harness.runtime().state().received_texts.len(),
        texts_before,
        "underlying app must receive zero text events while search box is focused"
    );

    {
        let snap = harness
            .runtime()
            .inspector()
            .last_snapshot()
            .expect("DevTools snapshot must exist");
        let visible = harness
            .runtime()
            .devtools_state()
            .visible_tree_rows(&snap.nodes);
        let visible_keys: Vec<u64> = visible.iter().map(|n| n.key).collect();
        assert!(
            visible_keys.contains(&TARGET_BTN_KEY),
            "filtered rows must include matched target node: {visible_keys:?}"
        );
        assert!(
            visible_keys.contains(&LEFT_SECTION_KEY) && visible_keys.contains(&ROOT_KEY),
            "filtered rows must preserve ancestor path: {visible_keys:?}"
        );
        assert!(
            !visible_keys.contains(&SIBLING_BTN_KEY),
            "non-matching sibling node must be filtered out: {visible_keys:?}"
        );
    }

    // 连续按 Backspace 清空搜索词，验证键盘不泄漏且清空后恢复原展开态。
    for _ in 0..6 {
        harness.key_tap(AppKey::Backspace, Modifiers::default());
    }
    harness.step_frames(1, 1.0 / 60.0);
    assert!(harness.runtime().devtools_state().search_query().is_empty());
    {
        let snap = harness.runtime().inspector().last_snapshot().unwrap();
        let visible = harness
            .runtime()
            .devtools_state()
            .visible_tree_rows(&snap.nodes);
        assert!(
            visible.iter().any(|n| n.key == SIBLING_BTN_KEY),
            "clearing search query must restore expanded tree including SIBLING_BTN_KEY"
        );
    }

    // 按 Esc 退出搜索聚焦，不关闭 DevTools，也不泄漏给底层应用。
    harness.key_tap(AppKey::Escape, Modifiers::default());
    harness.step_frames(1, 1.0 / 60.0);
    assert!(!harness.runtime().devtools_state().search_focused);
    assert!(harness.runtime().inspector().enabled());
    assert_eq!(harness.runtime().state().received_keys.len(), keys_before);
    assert_eq!(harness.runtime().state().received_texts.len(), texts_before);

    // 确认清空搜索词后，先展开 LEFT_SECTION_KEY（若默认仅展开根节点），再测试折叠/展开/悬停/选中。
    let section_idx = devtools_node_index(harness.runtime(), LEFT_SECTION_KEY);
    let section_toggle =
        devtools_hit_center(harness.runtime(), devtools_tree_toggle_key(section_idx));
    let initially_expanded = harness
        .runtime()
        .devtools_state()
        .expanded_keys
        .contains(&LEFT_SECTION_KEY);
    if !initially_expanded {
        harness.click(section_toggle);
        harness.step_frames(1, 1.0 / 60.0);
    }
    assert!(
        harness
            .runtime()
            .devtools_state()
            .expanded_keys
            .contains(&LEFT_SECTION_KEY),
        "LEFT_SECTION_KEY must be expanded before collapse test"
    );

    // 2. 点击树节点折叠/展开按钮，验证子行隐藏与恢复。
    let section_idx = devtools_node_index(harness.runtime(), LEFT_SECTION_KEY);
    let toggle_pos = devtools_hit_center(harness.runtime(), devtools_tree_toggle_key(section_idx));
    harness.click(toggle_pos);
    harness.step_frames(1, 1.0 / 60.0);
    assert!(
        !harness
            .runtime()
            .devtools_state()
            .expanded_keys
            .contains(&LEFT_SECTION_KEY)
    );
    {
        let snap = harness.runtime().inspector().last_snapshot().unwrap();
        let visible = harness
            .runtime()
            .devtools_state()
            .visible_tree_rows(&snap.nodes);
        assert!(
            !visible.iter().any(|n| n.key == TARGET_BTN_KEY),
            "collapsed section must hide child TARGET_BTN_KEY"
        );
    }

    // 再次点击展开按钮恢复子节点可见。
    let section_idx = devtools_node_index(harness.runtime(), LEFT_SECTION_KEY);
    let toggle_pos = devtools_hit_center(harness.runtime(), devtools_tree_toggle_key(section_idx));
    harness.click(toggle_pos);
    harness.step_frames(1, 1.0 / 60.0);
    assert!(
        harness
            .runtime()
            .devtools_state()
            .expanded_keys
            .contains(&LEFT_SECTION_KEY)
    );

    // 悬停树行更新 hovered_tree_key，点击树行切换 selected_key。
    let target_idx = devtools_node_index(harness.runtime(), TARGET_BTN_KEY);
    let row_pos = devtools_hit_center(harness.runtime(), devtools_tree_row_key(target_idx));
    let _ = harness.runtime_mut().pointer_move(row_pos);
    harness.step_frames(1, 1.0 / 60.0);
    assert_eq!(
        harness.runtime().devtools_state().hovered_tree_key,
        Some(TARGET_BTN_KEY)
    );

    harness.click(row_pos);
    harness.step_frames(1, 1.0 / 60.0);
    assert_eq!(
        harness.runtime().devtools_state().selected_key,
        Some(TARGET_BTN_KEY)
    );

    // 3. 依次点击 3 个详情 Tab 验证 active_tab 切换（已移除冗余的 Perf 子页签）。
    assert_eq!(DevToolsTab::ALL.len(), 3);
    for tab in [
        DevToolsTab::A11y,
        DevToolsTab::EventsAndHealth,
        DevToolsTab::StylesAndLayout,
    ] {
        let tab_pos = devtools_hit_center(harness.runtime(), devtools_tab_key(tab));
        harness.click(tab_pos);
        harness.step_frames(1, 1.0 / 60.0);
        assert_eq!(harness.runtime().devtools_state().active_tab, tab);
    }

    // 4. 在 StylesAndLayout 点击 CopySourceButton 验证 last_copied_source 与剪贴板写入非空定位。
    let copy_pos = devtools_hit_center(harness.runtime(), devtools_copy_source_key());
    harness.click(copy_pos);
    harness.step_frames(1, 1.0 / 60.0);
    let copied = harness
        .runtime()
        .devtools_state()
        .last_copied_source
        .clone()
        .expect("CopySourceButton must populate last_copied_source");
    assert!(
        !copied.trim().is_empty(),
        "copied source location must not be empty"
    );
    if let Some(clip) = harness.runtime().context().clipboard_get() {
        assert_eq!(clip, copied);
    }

    // 5. 切到 EventsAndHealth 并点击违规项，验证选中节点跳转到对应违规节点。
    let events_tab_pos = devtools_hit_center(
        harness.runtime(),
        devtools_tab_key(DevToolsTab::EventsAndHealth),
    );
    harness.click(events_tab_pos);
    harness.step_frames(1, 1.0 / 60.0);
    let violation_pos = devtools_hit_center(harness.runtime(), devtools_violation_row_key(0));
    harness.click(violation_pos);
    harness.step_frames(1, 1.0 / 60.0);
    assert_eq!(
        harness.runtime().devtools_state().selected_key,
        Some(expected_violation_node)
    );

    // 6. 点击 DockToggleButton 打开四态停靠下拉菜单，并通过菜单选项验证 Right <-> Bottom 切换。
    assert_eq!(
        harness.runtime().devtools_state().dock,
        DevToolsDockSide::Right
    );
    let dock_pos = devtools_hit_center(harness.runtime(), devtools_dock_toggle_key());
    harness.click(dock_pos);
    harness.step_frames(1, 1.0 / 60.0);
    assert!(
        harness.runtime().devtools_state().dock_menu_open,
        "clicking DockToggleButton must open the 4-state dock menu"
    );
    let bottom_opt = devtools_hit_center(
        harness.runtime(),
        devtools_dock_option_key(DevToolsDockSide::Bottom),
    );
    harness.click(bottom_opt);
    harness.step_frames(1, 1.0 / 60.0);
    assert_eq!(
        harness.runtime().devtools_state().dock,
        DevToolsDockSide::Bottom
    );

    let dock_pos = devtools_hit_center(harness.runtime(), devtools_dock_toggle_key());
    harness.click(dock_pos);
    harness.step_frames(1, 1.0 / 60.0);
    let right_opt = devtools_hit_center(
        harness.runtime(),
        devtools_dock_option_key(DevToolsDockSide::Right),
    );
    harness.click(right_opt);
    harness.step_frames(1, 1.0 / 60.0);
    assert_eq!(
        harness.runtime().devtools_state().dock,
        DevToolsDockSide::Right
    );

    // 7. 拖拽 ResizeHandle 验证 panel_size 变化。
    let size_before = harness.runtime().devtools_state().panel_size;
    let handle_pos = devtools_hit_center(harness.runtime(), devtools_resize_handle_key());
    let drag_target = Vec2::new(handle_pos.x - 64.0, handle_pos.y);
    harness.drag(handle_pos, drag_target, 6);
    harness.step_frames(1, 1.0 / 60.0);
    assert!(
        harness.runtime().devtools_state().panel_size > size_before + 20.0,
        "dragging right-dock resize handle leftward must widen panel: before={size_before}, after={}",
        harness.runtime().devtools_state().panel_size
    );
}

#[test]
fn devtools_zero_self_triggered_redraw_even_with_violations() {
    let mut rt = AppRuntime::new(DevToolsProbeApp::new(true), Vec2::new(1280.0, 800.0));
    rt.enable_debug_sanitizers(true);
    let _ = rt.frame(0.0);

    // 按 F12 打开 DevTools 并渲染稳定帧。
    rt.key_tap(AppKey::F(12), Modifiers::default());
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.frame(1.0 / 60.0);

    assert!(rt.inspector().enabled());
    assert!(
        !rt.inspector().violations().is_empty(),
        "violation must be present to verify static highlight does not self-trigger redraws"
    );

    // 连续静置 5 帧，断言零自激重绘（ADR-0071）。
    for idx in 0..5 {
        let tick_dirty = rt.tick(1.0 / 60.0);
        assert_eq!(
            tick_dirty,
            DirtyFlags::NONE,
            "idle tick #{idx} with DevTools + violations must not dirty the frame"
        );
        assert_eq!(
            rt.dirty(),
            DirtyFlags::NONE,
            "runtime dirty flags must remain NONE on idle frame #{idx}"
        );
    }
}

#[test]
fn devtools_policy_gates_hotkeys_and_shift_right_click_inspect() {
    let mut rt = AppRuntime::new(DevToolsProbeApp::new(false), Vec2::new(1280.0, 800.0));
    let _ = rt.frame(0.0);

    let shift_mods = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    let ctrl_shift_mods = Modifiers {
        ctrl: true,
        shift: true,
        ..Modifiers::default()
    };

    // 默认策略为 Enabled：Shift+右键直接开启 DevTools 并锁定命中节点。
    assert_eq!(rt.devtools_policy(), unbound_app::DevToolsPolicy::Enabled);
    let btn_rect = rt.widget_rect(TARGET_BTN_KEY).expect("target button rect");
    let center = btn_rect.center();
    rt.key(AppKey::Character('\0'), false, shift_mods);
    rt.pointer_down(center, PointerButton::Right);
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        rt.inspector().enabled(),
        "Shift+RightClick under Enabled policy must open DevTools"
    );
    assert_eq!(
        rt.devtools_state().selected_key,
        Some(TARGET_BTN_KEY),
        "Shift+RightClick must directly select element under cursor"
    );

    // 切换为 Disabled：自动关闭 DevTools 且 F12 / Ctrl+Shift+C / Shift+右键均失效。
    rt.set_devtools_policy(unbound_app::DevToolsPolicy::Disabled);
    assert!(!rt.inspector().enabled());
    rt.key_tap(AppKey::F(12), Modifiers::default());
    assert!(!rt.inspector().enabled());
    rt.key_tap(AppKey::Character('c'), ctrl_shift_mods);
    assert!(!rt.inspector().enabled());
    rt.key(AppKey::Character('\0'), false, shift_mods);
    rt.pointer_down(center, PointerButton::Right);
    assert!(!rt.inspector().enabled());

    // 切换为 HotkeyOnly：仅保留热键直达，不向普通上下文菜单注入项，也不拦截 Shift+右键。
    rt.set_devtools_policy(unbound_app::DevToolsPolicy::HotkeyOnly);
    assert!(!rt.devtools_policy().injects_context_menu_item());
    assert!(!rt.devtools_policy().allows_shift_right_click());
    rt.key(AppKey::Character('\0'), false, shift_mods);
    rt.pointer_down(center, PointerButton::Right);
    assert!(
        !rt.inspector().enabled(),
        "Shift+RightClick under HotkeyOnly policy must not open DevTools"
    );
    rt.key_tap(AppKey::F(12), Modifiers::default());
    assert!(rt.inspector().enabled());
}

#[test]
fn devtools_breadcrumb_and_copy_summary_work_end_to_end() {
    let mut rt = AppRuntime::new(DevToolsProbeApp::new(false), Vec2::new(1280.0, 800.0));
    let _ = rt.frame(0.0);

    let btn_rect = rt.widget_rect(TARGET_BTN_KEY).expect("target button rect");
    let picked = rt.inspect_at(btn_rect.center());
    assert_eq!(picked, Some(TARGET_BTN_KEY));
    let _ = rt.frame(1.0 / 60.0);

    // 点击 CopySummaryButton：写入紧凑诊断摘要并回填 last_copied_summary。
    let summary_hit = devtools_hit_center(&rt, unbound_devtools::devtools_copy_summary_key());
    rt.pointer_down(summary_hit, PointerButton::Left);
    rt.pointer_up(summary_hit, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);
    let summary = rt
        .devtools_state()
        .last_copied_summary
        .as_deref()
        .expect("last_copied_summary must be populated");
    assert!(summary.contains("rect="));
    assert!(summary.contains("primitives="));

    // 底栏必须产出祖先面包屑热区，点击根面包屑可将选中切换到根节点。
    let root_crumb = devtools_hit_center(&rt, unbound_devtools::devtools_breadcrumb_node_key(0));
    rt.pointer_down(root_crumb, PointerButton::Left);
    rt.pointer_up(root_crumb, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);
    let root_key = rt.inspector().last_snapshot().expect("snapshot").nodes[0].key;
    assert_eq!(rt.devtools_state().selected_key, Some(root_key));
}

#[test]
fn devtools_fallback_projected_tree_populates_non_world_views() {
    struct RawSceneOnlyApp;

    impl Application for RawSceneOnlyApp {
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

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
            let collector = view.collector();
            collector.regions.push(unbound_input::HitRegion::new(
                0xABCD_0001,
                unbound_input::HitLayer::Canvas,
                10,
                Rect::new(40.0, 60.0, 120.0, 36.0),
            ));
            collector.semantics.reset(1);
            collector.semantics.upsert(
                1,
                unbound_a11y::A11yNode::new(
                    accesskit::Role::Window,
                    "RawWindow",
                    Rect::new(0.0, 0.0, 800.0, 600.0),
                ),
            );
            collector.semantics.upsert(
                0xABCD_0001,
                unbound_a11y::A11yNode::new(
                    accesskit::Role::Button,
                    "ProjectedButton",
                    Rect::new(40.0, 60.0, 120.0, 36.0),
                ),
            );
            collector.semantics.set_children(1, &[0xABCD_0001]);
        }
    }

    let mut rt = AppRuntime::new(RawSceneOnlyApp, Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);
    let picked = rt.inspect_at(Vec2::new(80.0, 75.0));
    assert_eq!(picked, Some(0xABCD_0001));
    let _ = rt.frame(1.0 / 60.0);

    let snap = rt.inspector().last_snapshot().expect("fallback snapshot");
    assert!(
        snap.nodes.len() >= 2,
        "fallback projected tree must expose semantics/region nodes, got {}",
        snap.nodes.len()
    );
    let detail = snap.selected.as_ref().expect("projected selected detail");
    assert_eq!(detail.key, 0xABCD_0001);
    assert_eq!(detail.label, "ProjectedButton");
}

#[test]
fn devtools_resize_and_splitter_cursors_stay_stable_across_redraw_frames() {
    use unbound_devtools::{
        compute_panel_layout, devtools_pick_button_key, devtools_splitter_handle_key,
    };
    use unbound_input::CursorKind;

    let viewport = Vec2::new(1280.0, 800.0);
    let mut rt = AppRuntime::new(DevToolsProbeApp::new(false), viewport);
    let _ = rt.frame(0.0);

    // 1. 先将鼠标移至带 `CursorKind::Pointer` 的宿主交互按钮，模拟用户从宿主区进入面板前状态。
    let btn_rect = rt
        .widget_rect(TARGET_BTN_KEY)
        .expect("TARGET_BTN_KEY must have a layout rect");
    let btn_center = btn_rect.center();
    rt.pointer_move(btn_center);
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.cursor(),
        CursorKind::Pointer,
        "hovering host interactive button must resolve to Pointer"
    );

    // 2. 开启 DevTools（默认右侧停靠），渲染一帧以生成面板全部热区。
    assert!(rt.toggle_devtools());
    let _ = rt.frame(1.0 / 60.0);

    // 3. 移入外边缘调宽手柄，连续执行多轮重绘帧（每帧触发 router.set_regions + sync_router_context），
    //    断言每帧前后光标均稳定为 ResizeEastWest，绝不闪回宿主按钮的 Pointer。
    let resize_pos = devtools_hit_center(&rt, devtools_resize_handle_key());
    rt.pointer_move(resize_pos);
    assert_eq!(rt.cursor(), CursorKind::ResizeEastWest);
    for step in 0..5 {
        let _ = rt.frame(1.0 / 60.0);
        assert_eq!(
            rt.cursor(),
            CursorKind::ResizeEastWest,
            "resize handle cursor flickered on frame {step}"
        );
        // 模拟在手柄上微动 0.5px 触发下一轮移动与重绘。
        rt.pointer_move(Vec2::new(resize_pos.x, resize_pos.y + (step as f32) * 0.5));
        assert_eq!(rt.cursor(), CursorKind::ResizeEastWest);
    }

    // 4. 移入内部树/详情分隔条，连续多轮重绘断言始终稳定为 ResizeNorthSouth。
    let splitter_pos = devtools_hit_center(&rt, devtools_splitter_handle_key());
    rt.pointer_move(splitter_pos);
    assert_eq!(rt.cursor(), CursorKind::ResizeNorthSouth);
    for step in 0..5 {
        let _ = rt.frame(1.0 / 60.0);
        assert_eq!(
            rt.cursor(),
            CursorKind::ResizeNorthSouth,
            "splitter handle cursor flickered on frame {step}"
        );
    }

    // 5. 移入面板空白区（底层右侧按钮在其正下方），连续重绘断言稳定为 Default，不被底层 Pointer 穿透。
    let layout = compute_panel_layout(rt.devtools_state(), viewport);
    let blank_pos = Vec2::new(
        layout.detail_rect.origin.x + layout.detail_rect.size.x - 12.0,
        layout.detail_rect.origin.y + layout.detail_rect.size.y - 12.0,
    );
    rt.pointer_move(blank_pos);
    assert_eq!(rt.cursor(), CursorKind::Default);
    for step in 0..3 {
        let _ = rt.frame(1.0 / 60.0);
        assert_eq!(
            rt.cursor(),
            CursorKind::Default,
            "panel blank area cursor leaked lower-layer cursor on frame {step}"
        );
    }

    // 6. 开启 Pick 模式并将鼠标移到画布按钮上，连续多帧断言稳定为 Crosshair。
    let pick_btn = devtools_hit_center(&rt, devtools_pick_button_key());
    rt.pointer_down(pick_btn, PointerButton::Left);
    rt.pointer_up(pick_btn, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);
    assert!(rt.devtools_state().pick_mode.is_active());

    rt.pointer_move(btn_center);
    assert_eq!(rt.cursor(), CursorKind::Crosshair);
    for step in 0..3 {
        let _ = rt.frame(1.0 / 60.0);
        assert_eq!(
            rt.cursor(),
            CursorKind::Crosshair,
            "pick mode canvas cursor must stay Crosshair on frame {step}"
        );
    }
}

#[test]
fn devtools_semantic_meta_bilingual_i18n_tree_path_and_track_caller_source_loc() {
    use unbound_app::{Locale, NodeDebugMeta};

    const WIN_ROOT_KEY: u64 = 9001;
    const BROWSER_KEY: u64 = 9002;
    const GRID_KEY: u64 = 9003;

    struct SemanticI18nApp;

    impl Application for SemanticI18nApp {
        type State = ();

        fn init(&mut self, ctx: &mut AppContext) -> Self::State {
            ctx.i18n_mut().register_bilingual(&[
                ("node.window_root", "Window Root", "窗口根容器"), // lang-ok: zh-CN i18n test fixture
                ("node.file_browser", "File Browser", "文件浏览器"), // lang-ok: zh-CN i18n test fixture
                ("node.content_grid", "Content Grid", "内容网格"), // lang-ok: zh-CN i18n test fixture
            ]);
            ctx.set_locale("en-US");
        }

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
            view.named_container(
                WIN_ROOT_KEY,
                NodeDebugMeta::new("WindowRoot")
                    .with_i18n_key("node.window_root")
                    .with_role_name("Window"),
                RawNodeDesc::container()
                    .column()
                    .width(Dim::px(1280.0))
                    .height(Dim::px(800.0)),
                |root| {
                    root.named_container(
                        BROWSER_KEY,
                        NodeDebugMeta::new("FileBrowser")
                            .with_i18n_key("node.file_browser")
                            .with_role_name("Region"),
                        RawNodeDesc::container()
                            .column()
                            .width(Dim::px(800.0))
                            .height(Dim::px(600.0)),
                        |browser| {
                            browser.container(
                                GRID_KEY,
                                RawNodeDesc::container()
                                    .row()
                                    .width(Dim::px(600.0))
                                    .height(Dim::px(400.0)),
                                |grid| {
                                    grid.annotate_current_node(
                                        NodeDebugMeta::new("ContentGrid")
                                            .with_i18n_key("node.content_grid")
                                            .with_role_name("Grid"),
                                    );
                                },
                            );
                        },
                    );
                },
            );
        }
    }

    let mut rt = AppRuntime::new(SemanticI18nApp, Vec2::new(1280.0, 800.0));
    assert!(rt.toggle_devtools());
    rt.devtools_state_mut().selected_key = Some(GRID_KEY);
    let _ = rt.frame(0.0);

    // 1. 英文环境下校验 Locale、本地化 display_name、tree_path 与 #[track_caller] 源码位置。
    assert_eq!(rt.devtools_state().locale, Locale::EnUs);
    let snap_en = rt.inspector().last_snapshot().expect("en-US snapshot");
    let grid_en = snap_en
        .nodes
        .iter()
        .find(|n| n.key == GRID_KEY)
        .expect("ContentGrid node in en-US snapshot");
    assert_eq!(grid_en.tag, "Grid");
    assert_eq!(grid_en.semantic_id.as_deref(), Some("ContentGrid"));
    assert_eq!(grid_en.display_name.as_deref(), Some("Content Grid"));
    assert!(
        grid_en
            .tree_path
            .ends_with("WindowRoot > FileBrowser > ContentGrid"),
        "unexpected tree_path: {}",
        grid_en.tree_path
    );

    let detail_en = snap_en.selected.as_ref().expect("selected detail");
    assert_eq!(detail_en.semantic_id.as_deref(), Some("ContentGrid"));
    assert_eq!(detail_en.i18n_key.as_deref(), Some("node.content_grid"));
    assert_eq!(detail_en.display_name.as_deref(), Some("Content Grid"));
    assert!(
        detail_en.source_loc.contains("devtools_inspector_l2.rs"),
        "source_loc must point to caller test file, got: {}",
        detail_en.source_loc
    );
    assert!(
        !detail_en.source_loc.contains("unbound-app/src/lib.rs"),
        "source_loc must not point to framework internal lib.rs, got: {}",
        detail_en.source_loc
    );

    // 2. 热切换至 zh-CN 后，DevToolsState::locale 与 Elements 树节点名立即中文化。
    let _ = rt.set_locale("zh-CN");
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(rt.devtools_state().locale, Locale::ZhCn);
    let snap_zh = rt.inspector().last_snapshot().expect("zh-CN snapshot");
    let browser_zh = snap_zh
        .nodes
        .iter()
        .find(|n| n.key == BROWSER_KEY)
        .expect("FileBrowser node in zh-CN snapshot");
    assert_eq!(
        browser_zh.display_name.as_deref(),
        Some("文件浏览器") // lang-ok: zh-CN i18n test fixture
    );
    let grid_zh = snap_zh
        .nodes
        .iter()
        .find(|n| n.key == GRID_KEY)
        .expect("ContentGrid node in zh-CN snapshot");
    assert_eq!(
        grid_zh.display_name.as_deref(),
        Some("内容网格") // lang-ok: zh-CN i18n test fixture
    );
}

/// 构造用于选区复制与右键菜单 L2 测试的三层语义化节点测试应用。
struct DevToolsUxProbeApp;

const UX_ROOT_KEY: u64 = 9101;
const UX_BROWSER_KEY: u64 = 9102;
const UX_GRID_KEY: u64 = 9103;
const UX_LEAF_BTN_KEY: u64 = 9104;

impl Application for DevToolsUxProbeApp {
    type State = u32;

    fn init(&mut self, ctx: &mut AppContext) -> Self::State {
        ctx.i18n_mut().register_bilingual(&[
            ("ux.window_root", "Window Root", "窗口根容器"), // lang-ok: zh-CN i18n test fixture
            ("ux.file_browser", "File Browser", "文件浏览器"), // lang-ok: zh-CN i18n test fixture
            ("ux.content_grid", "Content Grid", "内容网格"), // lang-ok: zh-CN i18n test fixture
        ]);
        ctx.set_locale("en-US");
        0
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        if let AppEvent::Click { node, .. } = event {
            if node == UX_LEAF_BTN_KEY {
                *state += 1;
                return EventOutcome::new(DirtyFlags::PAINT);
            }
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
        use unbound_app::NodeDebugMeta;

        view.named_container(
            UX_ROOT_KEY,
            NodeDebugMeta::new("WindowRoot")
                .with_i18n_key("ux.window_root")
                .with_role_name("Window"),
            RawNodeDesc::container()
                .column()
                .width(Dim::px(1280.0))
                .height(Dim::px(800.0)),
            |root| {
                root.named_container(
                    UX_BROWSER_KEY,
                    NodeDebugMeta::new("FileBrowser")
                        .with_i18n_key("ux.file_browser")
                        .with_role_name("Region"),
                    RawNodeDesc::container()
                        .column()
                        .width(Dim::px(600.0))
                        .height(Dim::px(500.0)),
                    |browser| {
                        browser.named_container(
                            UX_GRID_KEY,
                            NodeDebugMeta::new("ContentGrid")
                                .with_i18n_key("ux.content_grid")
                                .with_role_name("Grid"),
                            RawNodeDesc::container()
                                .row()
                                .width(Dim::px(400.0))
                                .height(Dim::px(200.0))
                                .padding(Edges::all(12.0)),
                            |grid| {
                                grid.button(
                                    UX_LEAF_BTN_KEY,
                                    ButtonDesc::label("ExportReport")
                                        .variant(ButtonVariant::Primary),
                                );
                            },
                        );
                    },
                );
            },
        );
    }
}

/// 构造 `Ctrl` 单修饰键。
const fn ctrl_only() -> Modifiers {
    Modifiers {
        ctrl: true,
        shift: false,
        alt: false,
        meta: false,
    }
}

/// 辅助：在当前打开的 DevTools 右键菜单中按动作枚举查找条目下标并左键点击。
fn click_devtools_menu_action<A: Application>(
    rt: &mut AppRuntime<A>,
    action: unbound_devtools::DevToolsContextAction,
) {
    let idx = rt
        .devtools_state()
        .context_menu
        .items
        .iter()
        .position(|item| item.action == action && item.enabled && item.submenu.is_empty())
        .unwrap_or_else(|| panic!("expected enabled DevTools menu action {action:?}"));
    let pos = devtools_hit_center(rt, unbound_devtools::devtools_context_menu_item_key(idx));
    rt.pointer_move(pos);
    rt.pointer_down(pos, PointerButton::Left);
    rt.pointer_up(pos, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);
}

#[test]
fn devtools_detail_text_drag_double_click_and_ctrl_c_copy() {
    use unbound_devtools::DevToolsSpanSection;
    use unbound_input::CursorKind;

    let mut rt = AppRuntime::new(DevToolsUxProbeApp, Vec2::new(1280.0, 800.0));
    assert!(rt.toggle_devtools());
    rt.devtools_state_mut().selected_key = Some(UX_GRID_KEY);
    let _ = rt.frame(0.0);
    let _ = rt.frame(1.0 / 60.0);

    // 定位 Styles -> Identity 区中文本为 "ContentGrid" 的可选中跨度。
    let span = rt
        .devtools_state()
        .selectable_spans
        .iter()
        .find(|s| s.tab_section == DevToolsSpanSection::StylesIdentity && s.text == "ContentGrid")
        .cloned()
        .expect("expected ContentGrid selectable span in Identity section");

    // 悬停详情文本跨度必须呈现标准 I-beam（CursorKind::Text）光标。
    let mid_y = span.rect.center().y;
    let start_x = span.rect.origin.x + span.char_xs[0] + 0.5;
    let end_x = span.rect.origin.x + span.char_xs[7] - 0.5;
    rt.pointer_move(Vec2::new(start_x, mid_y));
    assert_eq!(rt.cursor(), CursorKind::Text);

    // 1. 鼠标拖选前 7 个字符（"Content"）并按 Ctrl+C 复制到 MemoryClipboard。
    rt.pointer_down(Vec2::new(start_x, mid_y), PointerButton::Left);
    rt.pointer_move(Vec2::new(end_x, mid_y));
    rt.pointer_up(Vec2::new(end_x, mid_y), PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);

    let sel_preview = rt
        .devtools_state()
        .selected_text()
        .expect("drag selection must produce non-empty selected_text");
    assert_eq!(sel_preview, "Content");

    rt.key_tap(AppKey::Character('c'), ctrl_only());
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.context().clipboard_get().as_deref(),
        Some("Content"),
        "Ctrl+C must copy dragged substring into MemoryClipboard"
    );
    assert!(
        rt.devtools_state().copy_feedback.is_some(),
        "copying must trigger transient copy feedback badge"
    );

    // 2. 在 350ms 内双击同一跨度触发全选并 Ctrl+C 复制整段文本 "ContentGrid"。
    let dbl_pos = Vec2::new(span.rect.origin.x + span.char_xs[2], mid_y);
    rt.pointer_down(dbl_pos, PointerButton::Left);
    rt.pointer_up(dbl_pos, PointerButton::Left);
    let _ = rt.frame(0.05);
    rt.pointer_down(dbl_pos, PointerButton::Left);
    rt.pointer_up(dbl_pos, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);

    assert_eq!(
        rt.devtools_state().selected_text().as_deref(),
        Some("ContentGrid")
    );
    rt.key_tap(AppKey::Character('c'), ctrl_only());
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.context().clipboard_get().as_deref(),
        Some("ContentGrid"),
        "double-click + Ctrl+C must copy entire span text"
    );
}

#[test]
fn devtools_tree_context_menu_isolated_and_all_actions_work() {
    use unbound_devtools::DevToolsContextAction;
    use unbound_widgets::TreeViewContextAction;

    let mut rt = AppRuntime::new(DevToolsUxProbeApp, Vec2::new(1280.0, 800.0));
    assert!(rt.toggle_devtools());
    let _ = rt.frame(0.0);
    // 展开所有祖先以便 FileBrowser 行在 Elements 树中可见。
    if let Some(snap) = rt.inspector().last_snapshot().cloned() {
        rt.devtools_state_mut().expand_recursively(&snap, 0);
    }
    let _ = rt.frame(1.0 / 60.0);

    let open_browser_menu = |rt: &mut AppRuntime<DevToolsUxProbeApp>| {
        let browser_idx = devtools_node_index(rt, UX_BROWSER_KEY);
        let row_pos = devtools_hit_center(rt, devtools_tree_row_key(browser_idx));
        rt.pointer_down(row_pos, PointerButton::Right);
        rt.pointer_up(row_pos, PointerButton::Right);
        let _ = rt.frame(1.0 / 60.0);
        assert!(rt.devtools_state().context_menu.open);
        // 严禁向宿主上下文菜单泄漏，也不得包含 ADR-0074 的 "Inspect Element"。
        assert!(
            !rt.has_active_context_menu(),
            "DevTools right-click must never leak into host active_context_menus"
        );
        assert!(
            rt.devtools_state()
                .context_menu
                .items
                .iter()
                .all(|item| !item.label.contains("Inspect Element")),
            "DevTools menu must never inject host Inspect Element item"
        );
    };

    // 1. CopyDisplayName
    open_browser_menu(&mut rt);
    click_devtools_menu_action(&mut rt, DevToolsContextAction::CopyDisplayName);
    assert_eq!(
        rt.context().clipboard_get().as_deref(),
        Some("File Browser")
    );
    assert!(!rt.devtools_state().context_menu.open);

    // 2. CopySemanticId
    open_browser_menu(&mut rt);
    click_devtools_menu_action(&mut rt, DevToolsContextAction::CopySemanticId);
    assert_eq!(rt.context().clipboard_get().as_deref(), Some("FileBrowser"));

    // 3. CopyTreePath
    open_browser_menu(&mut rt);
    click_devtools_menu_action(&mut rt, DevToolsContextAction::CopyTreePath);
    let copied_path = rt
        .context()
        .clipboard_get()
        .expect("CopyTreePath must write clipboard");
    assert!(copied_path.ends_with("WindowRoot > FileBrowser"));

    // 4. CopyNodeKey / CopySourceLocation / CopyNodeSummary
    open_browser_menu(&mut rt);
    click_devtools_menu_action(&mut rt, DevToolsContextAction::CopyNodeKey);
    assert_eq!(
        rt.context().clipboard_get().as_deref(),
        Some(format!("{UX_BROWSER_KEY:#x}").as_str())
    );

    open_browser_menu(&mut rt);
    click_devtools_menu_action(&mut rt, DevToolsContextAction::CopySourceLocation);
    let copied_loc = rt
        .context()
        .clipboard_get()
        .expect("CopySourceLocation must write clipboard");
    assert!(copied_loc.contains("devtools_inspector_l2.rs"));

    open_browser_menu(&mut rt);
    click_devtools_menu_action(&mut rt, DevToolsContextAction::CopyNodeSummary);
    let copied_summary = rt
        .context()
        .clipboard_get()
        .expect("CopyNodeSummary must write clipboard");
    assert!(copied_summary.contains("rect="));

    // 5. TreeAction(CollapseSubtree) -> TreeAction(ExpandSubtree)（Elements 树已迁移至统一 TreeView 级联菜单）
    open_browser_menu(&mut rt);
    click_devtools_menu_action(
        &mut rt,
        DevToolsContextAction::TreeAction(TreeViewContextAction::CollapseSubtree),
    );
    assert!(!rt.devtools_state().expanded_keys.contains(&UX_BROWSER_KEY));
    assert!(!rt.devtools_state().expanded_keys.contains(&UX_GRID_KEY));

    open_browser_menu(&mut rt);
    click_devtools_menu_action(
        &mut rt,
        DevToolsContextAction::TreeAction(TreeViewContextAction::ExpandSubtree),
    );
    assert!(rt.devtools_state().expanded_keys.contains(&UX_BROWSER_KEY));
    assert!(rt.devtools_state().expanded_keys.contains(&UX_GRID_KEY));

    // 6. ToggleBoxModel
    let box_before = rt.devtools_state().show_box_model;
    open_browser_menu(&mut rt);
    click_devtools_menu_action(&mut rt, DevToolsContextAction::ToggleBoxModel);
    assert_eq!(rt.devtools_state().show_box_model, !box_before);

    // 7. SelectParent（FileBrowser 的父节点为 WindowRoot）
    open_browser_menu(&mut rt);
    click_devtools_menu_action(&mut rt, DevToolsContextAction::SelectParent);
    assert_eq!(rt.devtools_state().selected_key, Some(UX_ROOT_KEY));

    // 8. FilterByTag（FileBrowser 的 role_name 为 Region）
    open_browser_menu(&mut rt);
    click_devtools_menu_action(&mut rt, DevToolsContextAction::FilterByTag);
    assert_eq!(rt.devtools_state().search_query(), "Region");
}

#[test]
fn devtools_detail_span_context_menu_copy_value_property_and_selection() {
    use unbound_devtools::{
        DevToolsContextAction, DevToolsSpanSection, devtools_selectable_span_key,
    };

    let mut rt = AppRuntime::new(DevToolsUxProbeApp, Vec2::new(1280.0, 800.0));
    assert!(rt.toggle_devtools());
    rt.devtools_state_mut().selected_key = Some(UX_GRID_KEY);
    let _ = rt.frame(0.0);
    let _ = rt.frame(1.0 / 60.0);

    let find_sem_span = |rt: &AppRuntime<DevToolsUxProbeApp>| {
        rt.devtools_state()
            .selectable_spans
            .iter()
            .find(|s| {
                s.tab_section == DevToolsSpanSection::StylesIdentity && s.text == "ContentGrid"
            })
            .cloned()
            .expect("expected ContentGrid span")
    };

    // 1. 右键属性行 -> CopyValue
    let span = find_sem_span(&rt);
    let pos = devtools_hit_center(&rt, devtools_selectable_span_key(span.id));
    rt.pointer_down(pos, PointerButton::Right);
    rt.pointer_up(pos, PointerButton::Right);
    let _ = rt.frame(1.0 / 60.0);
    assert!(rt.devtools_state().context_menu.open);
    assert!(!rt.has_active_context_menu());
    click_devtools_menu_action(&mut rt, DevToolsContextAction::CopyValue);
    assert_eq!(rt.context().clipboard_get().as_deref(), Some("ContentGrid"));

    // 2. 右键属性行 -> CopyProperty
    let span = find_sem_span(&rt);
    let pos = devtools_hit_center(&rt, devtools_selectable_span_key(span.id));
    rt.pointer_down(pos, PointerButton::Right);
    rt.pointer_up(pos, PointerButton::Right);
    let _ = rt.frame(1.0 / 60.0);
    click_devtools_menu_action(&mut rt, DevToolsContextAction::CopyProperty);
    assert_eq!(
        rt.context().clipboard_get().as_deref(),
        Some("Semantic ID: ContentGrid")
    );

    // 3. 先拖选 "Content"，再右键 -> CopySelection
    let span = find_sem_span(&rt);
    let mid_y = span.rect.center().y;
    let start_x = span.rect.origin.x + span.char_xs[0] + 0.5;
    let end_x = span.rect.origin.x + span.char_xs[7] - 0.5;
    rt.pointer_down(Vec2::new(start_x, mid_y), PointerButton::Left);
    rt.pointer_move(Vec2::new(end_x, mid_y));
    rt.pointer_up(Vec2::new(end_x, mid_y), PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);

    let span = find_sem_span(&rt);
    let pos = devtools_hit_center(&rt, devtools_selectable_span_key(span.id));
    rt.pointer_down(pos, PointerButton::Right);
    rt.pointer_up(pos, PointerButton::Right);
    let _ = rt.frame(1.0 / 60.0);
    click_devtools_menu_action(&mut rt, DevToolsContextAction::CopySelection);
    assert_eq!(rt.context().clipboard_get().as_deref(), Some("Content"));
}

#[test]
fn devtools_context_menu_tracks_zh_cn_locale_and_closes_on_escape_or_outside_click() {
    use unbound_app::{DevToolsStrings, Locale};
    use unbound_devtools::DevToolsContextAction;

    let mut rt = AppRuntime::new(DevToolsUxProbeApp, Vec2::new(1280.0, 800.0));
    assert!(rt.toggle_devtools());
    let _ = rt.set_locale("zh-CN");
    let _ = rt.frame(0.0);
    if let Some(snap) = rt.inspector().last_snapshot().cloned() {
        rt.devtools_state_mut().expand_recursively(&snap, 0);
    }
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(rt.devtools_state().locale, Locale::ZhCn);

    let browser_idx = devtools_node_index(&rt, UX_BROWSER_KEY);
    let row_pos = devtools_hit_center(&rt, devtools_tree_row_key(browser_idx));
    rt.pointer_down(row_pos, PointerButton::Right);
    rt.pointer_up(row_pos, PointerButton::Right);
    let _ = rt.frame(1.0 / 60.0);
    assert!(rt.devtools_state().context_menu.open);

    // 校验右键菜单文案已同步中文化。
    let zh = DevToolsStrings::for_locale(Locale::ZhCn);
    let copy_item = rt
        .devtools_state()
        .context_menu
        .items
        .iter()
        .find(|item| item.action == DevToolsContextAction::CopyDisplayName)
        .expect("CopyDisplayName item");
    assert_eq!(copy_item.label, zh.menu_copy_display_name);

    // 1. 按 Escape 关闭右键菜单，且 DevTools 保持打开。
    rt.key_tap(AppKey::Escape, Modifiers::default());
    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.devtools_state().context_menu.open);
    assert!(rt.inspector().enabled());

    // 2. 再次打开菜单后点击菜单外部区域（例如页面左侧按钮处）：关闭菜单并消费事件不误触底层按钮。
    let row_pos = devtools_hit_center(&rt, devtools_tree_row_key(browser_idx));
    rt.pointer_down(row_pos, PointerButton::Right);
    rt.pointer_up(row_pos, PointerButton::Right);
    let _ = rt.frame(1.0 / 60.0);
    assert!(rt.devtools_state().context_menu.open);

    let outside_pos = rt
        .widget_rect(UX_LEAF_BTN_KEY)
        .map(|r| r.center())
        .unwrap_or(Vec2::new(60.0, 60.0));
    rt.pointer_down(outside_pos, PointerButton::Left);
    rt.pointer_up(outside_pos, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.devtools_state().context_menu.open);
    assert_eq!(
        *rt.state(),
        0,
        "outside click that dismisses DevTools context menu must be consumed without triggering underlying button"
    );
}

#[test]
fn devtools_top_level_viewport_split_right_bottom_left_and_undocked_restore() {
    let mut rt = AppRuntime::new(DevToolsProbeApp::new(false), Vec2::new(1280.0, 800.0));
    let _ = rt.frame(0.0);
    assert_eq!(rt.context().viewport, Vec2::new(1280.0, 800.0));
    assert_eq!(rt.full_viewport(), Vec2::new(1280.0, 800.0));

    // 1. 默认右侧停靠：宿主内容视口宽度被顶层切分收缩，高度保持 800。
    rt.key_tap(AppKey::F(12), Modifiers::default());
    let _ = rt.frame(1.0 / 60.0);
    let right_vp = rt.devtools_content_viewport();
    assert_eq!(right_vp.origin, Vec2::ZERO);
    assert!(
        right_vp.size.x < 1280.0 && right_vp.size.x >= 240.0,
        "Right dock must shrink host viewport width, got {right_vp:?}"
    );
    assert_eq!(right_vp.size.y, 800.0);
    assert_eq!(rt.context().viewport, right_vp.size);

    // 2. 切换到底部停靠：宿主宽度恢复 1280，高度收缩。
    let full_vp = rt.full_viewport();
    rt.devtools_state_mut().apply_action(
        unbound_devtools::DevToolsAction::SetDockSide(DevToolsDockSide::Bottom),
        full_vp,
    );
    let _ = rt.frame(1.0 / 60.0);
    let bottom_vp = rt.devtools_content_viewport();
    assert_eq!(bottom_vp.origin, Vec2::ZERO);
    assert_eq!(bottom_vp.size.x, 1280.0);
    assert!(
        bottom_vp.size.y < 800.0 && bottom_vp.size.y >= 180.0,
        "Bottom dock must shrink host viewport height, got {bottom_vp:?}"
    );
    assert_eq!(rt.context().viewport, bottom_vp.size);

    // 3. 切换到左侧停靠：宿主视口 origin.x > 0，宿主图元与热区向右平移 +origin.x，点击宿主按钮仍精准命中。
    let full_vp = rt.full_viewport();
    rt.devtools_state_mut().apply_action(
        unbound_devtools::DevToolsAction::SetDockSide(DevToolsDockSide::Left),
        full_vp,
    );
    let _ = rt.frame(1.0 / 60.0);
    let left_vp = rt.devtools_content_viewport();
    assert!(
        left_vp.origin.x > 200.0,
        "Left dock must shift host content origin rightward, got {left_vp:?}"
    );
    assert_eq!(rt.context().viewport, left_vp.size);
    let btn_rect = rt
        .widget_rect(TARGET_BTN_KEY)
        .expect("target button rect must exist under Left dock");
    assert!(
        btn_rect.origin.x >= left_vp.origin.x,
        "target button {btn_rect:?} must be shifted right of left-dock panel ({})",
        left_vp.origin.x
    );
    rt.pointer_move(btn_rect.center());
    rt.pointer_down(btn_rect.center(), PointerButton::Left);
    rt.pointer_up(btn_rect.center(), PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state().left_clicks,
        1,
        "clicking shifted host button under Left dock must reach host app"
    );

    // 4. 切换到 Undocked 独立窗口模式：宿主恢复完整视口，且宿主路由器不再含面板热区。
    let full_vp = rt.full_viewport();
    rt.devtools_state_mut().apply_action(
        unbound_devtools::DevToolsAction::SetDockSide(DevToolsDockSide::Undocked),
        full_vp,
    );
    let _ = rt.frame(1.0 / 60.0);
    assert!(rt.devtools_wants_undocked_window());
    assert_eq!(rt.context().viewport, Vec2::new(1280.0, 800.0));
    assert!(
        !rt.router()
            .regions()
            .iter()
            .any(|r| is_devtools_key(r.node)),
        "Undocked mode must not emit DevTools panel hit regions in host window"
    );
}

#[test]
fn devtools_undocked_window_render_and_event_bridge_roundtrip() {
    let mut rt = AppRuntime::new(DevToolsProbeApp::new(false), Vec2::new(1280.0, 800.0));
    let _ = rt.frame(0.0);
    rt.key_tap(AppKey::F(12), Modifiers::default());
    let full_vp = rt.full_viewport();
    rt.devtools_state_mut().apply_action(
        unbound_devtools::DevToolsAction::SetDockSide(DevToolsDockSide::Undocked),
        full_vp,
    );
    rt.set_devtools_target_windows(
        vec![
            DevToolsTargetWindow {
                id: 1,
                title: "Main Window".to_owned(),
                is_active: true,
                is_ghost: false,
            },
            DevToolsTargetWindow {
                id: 2,
                title: "Secondary Window".to_owned(),
                is_active: false,
                is_ghost: false,
            },
        ],
        1,
    );
    let _ = rt.frame(1.0 / 60.0);

    let mut text_engine = unbound_text::TextEngine::new();
    let mut glyph_cache = unbound_text::GlyphCache::new();
    let dt_vp = Vec2::new(960.0, 640.0);
    let primitives =
        rt.render_undocked_devtools_primitives(dt_vp, 1.0, &mut text_engine, &mut glyph_cache);
    assert!(
        !primitives.is_empty(),
        "undocked DevTools renderer must emit panel primitives"
    );

    // 向独立 DevTools 窗口发送 CloseRequested：仅关闭 DevTools，不破坏宿主状态。
    let changed = rt.handle_undocked_devtools_window_event(
        &unbound_platform::PlatformEvent::CloseRequested,
        dt_vp,
    );
    assert!(changed);
    assert!(!rt.inspector().enabled());
    assert!(!rt.devtools_wants_undocked_window());
}

#[test]
fn devtools_keyboard_navigation_search_cycling_hide_and_forced_pseudo_states() {
    let mut rt = AppRuntime::new(DevToolsProbeApp::new(false), Vec2::new(1280.0, 800.0));
    let _ = rt.frame(0.0);
    rt.key_tap(AppKey::F(12), Modifiers::default());
    let _ = rt.frame(1.0 / 60.0);
    if let Some(snap) = rt.inspector().last_snapshot().cloned() {
        rt.devtools_state_mut().expand_recursively(&snap, 0);
    }
    let _ = rt.frame(1.0 / 60.0);

    // 聚焦面板并验证方向键树导航（Down / Up）。
    let target_idx = devtools_node_index(&rt, TARGET_BTN_KEY);
    let row_pos = devtools_hit_center(&rt, devtools_tree_row_key(target_idx));
    rt.pointer_down(row_pos, PointerButton::Left);
    rt.pointer_up(row_pos, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(rt.devtools_state().selected_key, Some(TARGET_BTN_KEY));

    rt.key_tap(AppKey::Down, Modifiers::default());
    let _ = rt.frame(1.0 / 60.0);
    let after_down = rt.devtools_state().selected_key;
    assert_ne!(
        after_down,
        Some(TARGET_BTN_KEY),
        "ArrowDown must move selection to next visible tree node"
    );

    rt.key_tap(AppKey::Up, Modifiers::default());
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.devtools_state().selected_key,
        Some(TARGET_BTN_KEY),
        "ArrowUp must move selection back to target button"
    );

    // 按 H 键隐藏选中节点，并验证图元数量减少；再按 H 键恢复。
    let prims_before_hide = rt.scene().primitives.len();
    rt.key_tap(AppKey::Character('h'), Modifiers::default());
    let _ = rt.frame(1.0 / 60.0);
    assert!(rt.devtools_state().is_node_hidden(TARGET_BTN_KEY));
    assert!(
        rt.scene().primitives.len() < prims_before_hide,
        "hiding target node must omit its emitted primitives"
    );
    rt.key_tap(AppKey::Character('h'), Modifiers::default());
    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.devtools_state().is_node_hidden(TARGET_BTN_KEY));

    // 强制伪状态覆写（:hover / :active / :focus / :disabled）实时驱动 effective_control_state。
    rt.devtools_state_mut()
        .toggle_forced_state(TARGET_BTN_KEY, PseudoStateKind::Hover);
    let hovered_state = rt.effective_control_state(TARGET_BTN_KEY, false, false);
    assert_eq!(hovered_state.phase, PointerPhase::Hovered);

    rt.devtools_state_mut()
        .toggle_forced_state(TARGET_BTN_KEY, PseudoStateKind::Active);
    let active_state = rt.effective_control_state(TARGET_BTN_KEY, false, false);
    assert_eq!(active_state.phase, PointerPhase::Pressed);

    rt.devtools_state_mut()
        .toggle_forced_state(TARGET_BTN_KEY, PseudoStateKind::Focus);
    let focused_state = rt.effective_control_state(TARGET_BTN_KEY, false, false);
    assert!(focused_state.focused);

    rt.devtools_state_mut()
        .toggle_forced_state(TARGET_BTN_KEY, PseudoStateKind::Disabled);
    let disabled_state = rt.effective_control_state(TARGET_BTN_KEY, false, false);
    assert!(disabled_state.disabled);
    assert_eq!(disabled_state.phase, PointerPhase::Idle);

    // Ctrl+F 聚焦搜索框，输入过滤词并按 Enter / Shift+Enter 在匹配间跳转。
    rt.key_tap(AppKey::Character('f'), ctrl_only());
    assert!(rt.devtools_state().search_focused);
    rt.text("Button");
    let _ = rt.frame(1.0 / 60.0);
    assert!(rt.devtools_state().search_match_count >= 1);
    rt.key_tap(AppKey::Enter, Modifiers::default());
    let _ = rt.frame(1.0 / 60.0);
    assert!(rt.devtools_state().selected_key.is_some());

    // 校验性能环形历史与事件录制暂停/清空。
    assert!(
        !rt.devtools_state()
            .perf_stats
            .frame_time_history_ms
            .is_empty()
    );
    rt.devtools_state_mut().events_paused = true;
    rt.inspector_mut().clear_events();
    assert!(rt.inspector().event_history().is_empty());
    rt.devtools_state_mut().event_filter = DevToolsEventFilter::Pointer;
}

#[test]
fn devtools_layout_snapshot_roundtrip_persists_dock_size_tab_and_overlays() {
    let mut rt = AppRuntime::new(DevToolsProbeApp::new(false), Vec2::new(1280.0, 800.0));
    let _ = rt.frame(0.0);

    let saved = DevToolsLayoutSnapshot {
        dock_side: DevToolsDockSide::Left,
        panel_size: 420.0,
        split_ratio: 0.6,
        active_tab: DevToolsTab::EventsAndHealth,
        show_box_model: false,
        show_layout_bounds: true,
        show_hit_regions: true,
        show_health_overlay: false,
        ..DevToolsLayoutSnapshot::default()
    };
    rt.apply_devtools_layout_snapshot(&saved);
    let _ = rt.frame(1.0 / 60.0);

    let restored = rt.devtools_layout_snapshot();
    assert_eq!(restored.dock_side, DevToolsDockSide::Left);
    assert!((restored.panel_size - 420.0).abs() < 1e-3);
    assert!((restored.split_ratio - 0.6).abs() < 1e-3);
    assert_eq!(restored.active_tab, DevToolsTab::EventsAndHealth);
    assert!(!restored.show_box_model);
    assert!(restored.show_layout_bounds);
    assert!(restored.show_hit_regions);
    assert!(!restored.show_health_overlay);

    // 校验 AppContext 镜像同步一致。
    let ctx_snap = rt.context().devtools_layout_snapshot();
    assert_eq!(ctx_snap, restored);
}

#[test]
fn devtools_docked_toolbar_hover_updates_key_deduplicates_redraws_and_clears_on_exit() {
    use unbound_devtools::{devtools_close_button_key, devtools_pick_button_key};

    let mut rt = AppRuntime::new(DevToolsProbeApp::new(false), Vec2::new(1280.0, 800.0));
    let _ = rt.frame(0.0);
    rt.key_tap(AppKey::F(12), Modifiers::default());
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(rt.devtools_state().hovered_key, None);

    // 1. 指针首次移入顶栏 Pick 按钮：更新 hovered_key 并触发重绘。
    let pick_pos = devtools_hit_center(&rt, devtools_pick_button_key());
    let first_dirty = rt.pointer_move(pick_pos);
    assert_ne!(
        first_dirty,
        DirtyFlags::NONE,
        "entering a toolbar button must request paint for hover/tooltip state"
    );
    assert_eq!(
        rt.devtools_state().hovered_key,
        Some(devtools_pick_button_key())
    );
    let _ = rt.frame(1.0 / 60.0);

    // 2. 在同一按钮热区内微动：不产生冗余重绘，hovered_key 保持不变。
    let stay_dirty = rt.pointer_move(Vec2::new(pick_pos.x + 1.0, pick_pos.y));
    assert_eq!(
        stay_dirty,
        DirtyFlags::NONE,
        "staying on the same toolbar button must not trigger redundant redraw"
    );
    assert_eq!(
        rt.devtools_state().hovered_key,
        Some(devtools_pick_button_key())
    );

    // 3. 移入另一顶栏按钮（Close）：切换到新的 hovered_key 并触发重绘。
    let close_pos = devtools_hit_center(&rt, devtools_close_button_key());
    let switch_dirty = rt.pointer_move(close_pos);
    assert_ne!(
        switch_dirty,
        DirtyFlags::NONE,
        "switching hover to another toolbar button must request paint"
    );
    assert_eq!(
        rt.devtools_state().hovered_key,
        Some(devtools_close_button_key())
    );
    let _ = rt.frame(1.0 / 60.0);

    // 4. 指针移出 DevTools 面板回到宿主区域：清空 hovered_key。
    let _ = rt.pointer_move(Vec2::new(40.0, 40.0));
    assert_eq!(
        rt.devtools_state().hovered_key,
        None,
        "leaving the docked DevTools panel must clear hovered_key"
    );
}

#[test]
fn devtools_undocked_frame_with_icons_resolves_icons_and_uploads_icon_atlas() {
    let mut rt = AppRuntime::new(DevToolsProbeApp::new(false), Vec2::new(1280.0, 800.0));
    let _ = rt.frame(0.0);
    rt.key_tap(AppKey::F(12), Modifiers::default());
    let full_vp = rt.full_viewport();
    rt.devtools_state_mut().apply_action(
        unbound_devtools::DevToolsAction::SetDockSide(DevToolsDockSide::Undocked),
        full_vp,
    );
    let _ = rt.frame(1.0 / 60.0);

    let mut text_engine = unbound_text::TextEngine::new();
    let mut glyph_cache = unbound_text::GlyphCache::new();
    let mut icon_atlas = unbound_icons::IconAtlas::new();
    let dt_vp = Vec2::new(960.0, 640.0);

    // 1. 首帧独立窗口渲染：必须解析 DevTools 矢量图标并产生图标图集纹理上传。
    icon_atlas.begin_frame(1);
    let frame1 = rt.render_undocked_devtools_frame_with_icons(
        dt_vp,
        1.0,
        &mut text_engine,
        &mut glyph_cache,
        &mut icon_atlas,
    );
    assert!(
        !frame1.primitives.is_empty(),
        "undocked DevTools frame must emit primitives"
    );
    assert!(
        !frame1.atlas_uploads.is_empty(),
        "undocked DevTools frame must emit atlas uploads for icons and glyphs"
    );
    let r8_icon_layers = unbound_icons::ICON_R8_BASE_LAYER
        ..(unbound_icons::ICON_R8_BASE_LAYER + unbound_icons::ICON_R8_MAX_PAGES);
    assert!(
        frame1
            .atlas_uploads
            .iter()
            .any(|upload| r8_icon_layers.contains(&upload.layer)),
        "undocked DevTools frame must upload rasterized icons into dedicated R8 icon atlas layers"
    );
    let stats_after_first = icon_atlas.stats();
    assert!(
        stats_after_first.r8_entries > 0 && stats_after_first.rasterizations > 0,
        "undocked IconAtlas must populate R8 icon entries on first frame, got {stats_after_first:?}"
    );

    // 2. 第二帧复用同一 IconAtlas：命中缓存且零重复光栅化。
    icon_atlas.begin_frame(2);
    let frame2 = rt.render_undocked_devtools_frame_with_icons(
        dt_vp,
        1.0,
        &mut text_engine,
        &mut glyph_cache,
        &mut icon_atlas,
    );
    assert!(!frame2.primitives.is_empty());
    let stats_after_second = icon_atlas.stats();
    assert!(
        stats_after_second.cache_hits > stats_after_first.cache_hits,
        "second undocked frame must reuse cached DevTools icons"
    );
    assert_eq!(
        stats_after_second.rasterizations, stats_after_first.rasterizations,
        "second undocked frame must not re-rasterize unchanged DevTools icons"
    );

    // 3. 独立窗口失焦时清空 hovered_key。
    rt.devtools_state_mut().hovered_key = Some(devtools_dock_toggle_key());
    let changed = rt.handle_undocked_devtools_window_event(
        &unbound_platform::PlatformEvent::Focused(false),
        dt_vp,
    );
    assert!(changed);
    assert_eq!(rt.devtools_state().hovered_key, None);
}

#[test]
fn devtools_events_tab_toggles_rendering_overlays() {
    let mut harness = HeadlessTestHarness::new(DevToolsProbeApp::new(false), 1280, 900);
    harness.step_frames(1, 1.0 / 60.0);

    harness.key_tap(AppKey::F(12), Modifiers::default());
    harness.step_frames(1, 1.0 / 60.0);
    assert!(harness.runtime().devtools_state().open);
    assert_eq!(DevToolsTab::ALL.len(), 3);

    // 切换至 EventsAndHealth 详情页签。
    let events_tab_pos = devtools_hit_center(
        harness.runtime(),
        devtools_tab_key(DevToolsTab::EventsAndHealth),
    );
    harness.click(events_tab_pos);
    harness.step_frames(1, 1.0 / 60.0);
    assert_eq!(
        harness.runtime().devtools_state().active_tab,
        DevToolsTab::EventsAndHealth
    );

    // 滚动详情区到底部以确保 Rendering Overlays 复选开关组完全可见。
    harness
        .runtime_mut()
        .devtools_state_mut()
        .detail_scroll
        .set_offset_unclamped(Vec2::new(0.0, 400.0));
    harness.step_frames(1, 1.0 / 60.0);

    assert!(!harness.runtime().devtools_state().show_layout_bounds);
    assert!(!harness.runtime().devtools_state().show_hit_regions);
    assert!(harness.runtime().devtools_state().show_violations);

    // 依次点击布局边界、命中热区与几何体检叠层复选框并验证状态切换。
    let bounds_pos = devtools_hit_center(harness.runtime(), devtools_toggle_layout_bounds_key());
    harness.click(bounds_pos);
    harness.step_frames(1, 1.0 / 60.0);
    assert!(harness.runtime().devtools_state().show_layout_bounds);

    let hit_regions_pos = devtools_hit_center(harness.runtime(), devtools_toggle_hit_regions_key());
    harness.click(hit_regions_pos);
    harness.step_frames(1, 1.0 / 60.0);
    assert!(harness.runtime().devtools_state().show_hit_regions);

    let violations_pos = devtools_hit_center(harness.runtime(), devtools_toggle_violations_key());
    harness.click(violations_pos);
    harness.step_frames(1, 1.0 / 60.0);
    assert!(!harness.runtime().devtools_state().show_violations);
}

#[test]
fn devtools_non_pick_mode_does_not_pick_or_highlight_on_page_hover() {
    let mut harness = HeadlessTestHarness::new(DevToolsProbeApp::new(false), 1280, 800);
    harness.step_frames(1, 1.0 / 60.0);

    let btn_rect = harness
        .runtime()
        .widget_rect(TARGET_BTN_KEY)
        .expect("target button rect must be laid out");
    let btn_center = btn_rect.center();

    // 1. 按 F12 打开 DevTools（默认处于 Elements 面板且未开启拾取模式）。
    harness.key_tap(AppKey::F(12), Modifiers::default());
    harness.step_frames(1, 1.0 / 60.0);
    assert!(harness.runtime().inspector().enabled());
    assert!(!harness.runtime().devtools_state().pick_mode.is_active());
    assert_eq!(harness.runtime().devtools_state().selected_key, None);

    // 2. 在页面按钮上悬停移动并推进多帧：不得触发页面拾取、不得填充 hovered_node_key 或 selected。
    let _ = harness.runtime_mut().pointer_move(btn_center);
    harness.step_frames(2, 1.0 / 60.0);
    assert!(
        harness.runtime().inspector().picked().is_none(),
        "non-pick mode must not populate inspector.picked() on page hover"
    );
    let snap_off = harness
        .runtime()
        .inspector()
        .last_snapshot()
        .expect("devtools snapshot must exist");
    assert_eq!(snap_off.hovered_node_key, None);
    assert!(
        snap_off.selected.is_none(),
        "non-pick mode must not populate snapshot.selected on page hover"
    );

    // 3. 点击工具栏拾取按钮开启元素拾取模式：悬停按钮应命中预览，且点击前不篡改 selected。
    let pick_btn_pos = devtools_hit_center(
        harness.runtime(),
        unbound_devtools::devtools_pick_button_key(),
    );
    harness.click(pick_btn_pos);
    harness.step_frames(1, 1.0 / 60.0);
    assert!(harness.runtime().devtools_state().pick_mode.is_element());

    let _ = harness.runtime_mut().pointer_move(btn_center);
    harness.step_frames(1, 1.0 / 60.0);
    assert_eq!(
        harness.runtime().inspector().picked().map(|p| p.key),
        Some(TARGET_BTN_KEY)
    );
    let snap_on = harness
        .runtime()
        .inspector()
        .last_snapshot()
        .expect("devtools snapshot must exist");
    assert_eq!(snap_on.hovered_node_key, Some(TARGET_BTN_KEY));
    assert!(snap_on.selected.is_none());

    // 4. 再次点击工具栏拾取按钮关闭拾取模式：拾取缓存必须立刻清空，后续移回页面仍不得拾取。
    harness.click(pick_btn_pos);
    harness.step_frames(1, 1.0 / 60.0);
    assert!(!harness.runtime().devtools_state().pick_mode.is_active());
    assert!(harness.runtime().inspector().picked().is_none());

    let _ = harness.runtime_mut().pointer_move(btn_center);
    harness.step_frames(2, 1.0 / 60.0);
    assert!(
        harness.runtime().inspector().picked().is_none(),
        "turning off pick mode must stay off across subsequent frames"
    );
    let snap_after_off = harness
        .runtime()
        .inspector()
        .last_snapshot()
        .expect("devtools snapshot must exist");
    assert_eq!(snap_after_off.hovered_node_key, None);
    assert!(snap_after_off.selected.is_none());
}
