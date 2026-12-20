//! L2 无头集成测试：正交可重排卡片容器原语、`SettingsCardGroup::reorderable`、抓手槽位与稳定业务 ID 键盘排序（ADR-0122 / #1662）。

use unbound_app::prelude::*;
use unbound_app::{
    ActiveDragKind, AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags,
    EventOutcome, Modifiers, ReorderableItemMeta, SettingsIconSlot, ViewBuilder,
    reduce_reorderable_list_event,
};
use unbound_input::PointerButton;
use unbound_input::commands::{builtin_commands, builtin_contexts};
use unbound_widgets::ReorderableListController;
use unbound_widgets::{
    REORDER_CARD_STACK_GAP, REORDER_HANDLE_INSET_X, REORDER_HANDLE_SLOT_HEIGHT,
    REORDER_HANDLE_SLOT_WIDTH, REORDER_TEXT_BASELINE_X, reorder_ghost_overlay_key,
    reorder_handle_key, reorder_insertion_line_key, reorder_item_wrapper_key,
    reorder_live_region_key, stable_reorder_item_id,
};

const LIST_KEY: u64 = 91_000;
const SCROLL_KEY: u64 = 91_001;
const GROUP_KEY: u64 = 91_002;

#[derive(Clone, Debug)]
struct TestRule {
    stable_id: String,
    title: String,
    subtitle: String,
    expanded: bool,
    draft_note: String,
    with_icon: bool,
}

impl TestRule {
    fn new(id: &str, title: &str, with_icon: bool) -> Self {
        Self {
            stable_id: id.to_owned(),
            title: title.to_owned(),
            subtitle: format!("Subtitle for {title}"),
            expanded: false,
            draft_note: format!("draft-{id}"),
            with_icon,
        }
    }

    fn item_id(&self) -> u64 {
        stable_reorder_item_id(&self.stable_id)
    }

    fn expander_key(&self) -> u64 {
        self.item_id().wrapping_mul(0x517c_c1b7_2722_0a95) ^ 0x0e49_a001
    }
}

struct ReorderState {
    rules: Vec<TestRule>,
    controller: ReorderableListController,
}

struct ReorderTestApp {
    initial_rules: Vec<TestRule>,
    use_scroll_area: bool,
    scroll_height: f32,
}

impl ReorderTestApp {
    fn new(rules: Vec<TestRule>) -> Self {
        Self {
            initial_rules: rules,
            use_scroll_area: false,
            scroll_height: 220.0,
        }
    }

    fn with_scroll_area(mut self, height: f32) -> Self {
        self.use_scroll_area = true;
        self.scroll_height = height;
        self
    }
}

impl Application for ReorderTestApp {
    type State = ReorderState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        ReorderState {
            rules: self.initial_rules.clone(),
            controller: ReorderableListController::new(),
        }
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let build_list = |ui: &mut ViewBuilder<'_>| {
            ui.settings_card_group(GROUP_KEY, |group| {
                group.reorderable(LIST_KEY, &state.controller, state.rules.len(), |list| {
                    for rule in &state.rules {
                        let icon = if rule.with_icon {
                            SettingsIconSlot::fluent(FluentIcon::Globe)
                        } else {
                            SettingsIconSlot::ExplicitlyIconless
                        };
                        let draft = rule.draft_note.clone();
                        let exp_key = rule.expander_key();
                        list.expander(
                            rule.item_id(),
                            exp_key,
                            icon,
                            &rule.title,
                            &rule.subtitle,
                            rule.expanded,
                            |body| {
                                body.row(exp_key ^ 0x11, "Draft", draft, |_, _| {});
                            },
                        );
                    }
                });
            });
        };

        if self.use_scroll_area {
            let h = self.scroll_height;
            ui.container(
                91_009,
                RawNodeDesc::container()
                    .width(Dim::px(640.0))
                    .height(Dim::px(h)),
                |wrap| {
                    wrap.scroll_view(SCROLL_KEY, ScrollViewConfig::vertical(), build_list);
                },
            );
        } else {
            ui.col_stretch(91_010, 0.0, build_list);
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        let metas: Vec<ReorderableItemMeta<'_>> = state
            .rules
            .iter()
            .map(|r| ReorderableItemMeta::new(r.item_id(), &r.title, r.expanded))
            .collect();
        if let Some(outcome) =
            reduce_reorderable_list_event(LIST_KEY, &mut state.controller, &metas, &event, ctx)
        {
            if let Some(mv) = outcome.moved {
                mv.apply_to(&mut state.rules);
            }
            return EventOutcome::new(DirtyFlags::ALL);
        }
        if let AppEvent::Click { node, .. } = event {
            for rule in &mut state.rules {
                if node == rule.expander_key() {
                    rule.expanded = !rule.expanded;
                    return EventOutcome::new(DirtyFlags::ALL);
                }
            }
        }
        EventOutcome::new(DirtyFlags::NONE)
    }
}

fn rule_order(rt: &AppRuntime<ReorderTestApp>) -> Vec<&str> {
    rt.state()
        .rules
        .iter()
        .map(|r| r.stable_id.as_str())
        .collect()
}

fn live_region_text(rt: &AppRuntime<ReorderTestApp>) -> Option<String> {
    let live_key = reorder_live_region_key(LIST_KEY);
    rt.semantics()
        .iter()
        .find(|(id, _)| *id == live_key)
        .map(|(_, node)| node.label.clone())
}

#[test]
fn pointer_drag_reorder_commits_with_overlay_ghost_insertion_line_and_item_reorder_lock() {
    let mut rules = vec![
        TestRule::new("rule-a", "Alpha", true),
        TestRule::new("rule-b", "Beta", false),
        TestRule::new("rule-c", "Gamma", true),
    ];
    // 预先展开第一张卡片并保留草稿内容，验证拖起展开卡时不丢失草稿、且抓手点击不误折叠卡片。
    rules[0].expanded = true;
    rules[0].draft_note = "unsaved-mirror-draft".to_owned();

    let mut rt = AppRuntime::new(ReorderTestApp::new(rules), Vec2::new(720.0, 600.0));
    rt.register_builtin_commands();
    let _ = rt.frame(0.016);

    let id_a = stable_reorder_item_id("rule-a");
    let id_c = stable_reorder_item_id("rule-c");
    let handle_a = reorder_handle_key(LIST_KEY, id_a);
    let handle_rect = rt
        .widget_rect(handle_a)
        .expect("handle_a must have layout rect");
    let wrap_c = rt
        .widget_rect(reorder_item_wrapper_key(LIST_KEY, id_c))
        .expect("wrap_c must have layout rect");

    let start = handle_rect.center();
    rt.pointer_move(start);
    rt.pointer_down(start, PointerButton::Left);
    let _ = rt.frame(0.016);
    // 按下抓手尚未越过 5dp 阈值，不加锁且不折叠已展开卡片。
    assert_eq!(rt.active_drag_kind(), ActiveDragKind::None);
    assert!(rt.state().rules[0].expanded);

    // 拖到第三张卡片底部下方，越过阈值进入 ItemReorder 锁并渲染顶层 Overlay 幽灵条与 2px 插入线。
    let target_pos = Vec2::new(start.x, wrap_c.origin.y + wrap_c.size.y - 4.0);
    rt.pointer_move(target_pos);
    let _ = rt.frame(0.016);
    assert_eq!(
        rt.active_drag_kind(),
        ActiveDragKind::ItemReorder {
            window_id: unbound_workspace::WindowId::new(0),
            list_id: LIST_KEY,
            item_id: id_a,
        }
    );
    assert!(
        rt.widget_rect(reorder_ghost_overlay_key(LIST_KEY))
            .is_some(),
        "compact ghost bar must be mounted in top-level Overlay"
    );
    assert!(
        rt.widget_rect(reorder_insertion_line_key(LIST_KEY))
            .is_some(),
        "2px accent insertion line must be mounted while dragging"
    );

    // 推进单调时钟跨越 LayoutReorder 120ms 意图时长门控后释放提交。
    let _ = rt.frame(0.15);
    // 释放完成重排：顺序更新、锁释放、展开草稿保留且 LiveRegion 播报新位置。
    rt.pointer_up(target_pos, PointerButton::Left);
    let _ = rt.frame(0.016);
    assert_eq!(rt.active_drag_kind(), ActiveDragKind::None);
    assert_eq!(rule_order(&rt), vec!["rule-b", "rule-c", "rule-a"]);
    assert!(rt.state().rules[2].expanded);
    assert_eq!(rt.state().rules[2].draft_note, "unsaved-mirror-draft");
    assert_eq!(
        live_region_text(&rt).as_deref(),
        Some("Moved Alpha to position 3 of 3")
    );
}

#[test]
fn pointer_drag_cancel_rolls_back_without_mutating_order() {
    let rules = vec![
        TestRule::new("rule-a", "Alpha", true),
        TestRule::new("rule-b", "Beta", true),
        TestRule::new("rule-c", "Gamma", true),
    ];
    let mut rt = AppRuntime::new(ReorderTestApp::new(rules), Vec2::new(720.0, 600.0));
    rt.register_builtin_commands();
    let _ = rt.frame(0.016);

    let id_a = stable_reorder_item_id("rule-a");
    let handle_a = reorder_handle_key(LIST_KEY, id_a);
    let start = rt.widget_rect(handle_a).expect("handle_a rect").center();

    rt.pointer_move(start);
    rt.pointer_down(start, PointerButton::Left);
    rt.pointer_move(Vec2::new(start.x, start.y + 160.0));
    let _ = rt.frame(0.016);
    assert!(rt.active_drag_kind().is_item_reorder());

    // Esc 取消拖拽：释放 ItemReorder 锁并完整保留原始顺序。
    rt.key(AppKey::Escape, true, Modifiers::default());
    let _ = rt.frame(0.016);
    assert_eq!(rt.active_drag_kind(), ActiveDragKind::None);
    assert_eq!(rule_order(&rt), vec!["rule-a", "rule-b", "rule-c"]);
    assert_eq!(
        live_region_text(&rt).as_deref(),
        Some("Reorder cancelled for Alpha")
    );
}

#[test]
fn keyboard_ctrl_shift_reorder_and_rebound_keymap_anchor_stable_id_focus_and_live_region() {
    let rules = vec![
        TestRule::new("rule-a", "Alpha", true),
        TestRule::new("rule-b", "Beta", false),
        TestRule::new("rule-c", "Gamma", true),
    ];
    let mut rt = AppRuntime::new(ReorderTestApp::new(rules), Vec2::new(720.0, 600.0));
    rt.register_builtin_commands();
    let _ = rt.frame(0.016);

    let id_a = stable_reorder_item_id("rule-a");
    let handle_a = reorder_handle_key(LIST_KEY, id_a);
    rt.focus_node(Some(handle_a));
    let _ = rt.frame(0.016);

    let ctrl_shift = Modifiers {
        ctrl: true,
        shift: true,
        ..Default::default()
    };

    // Ctrl+Shift+Down: Alpha 0 -> 1，焦点始终锚定在 handle_a。
    rt.key(AppKey::Down, true, ctrl_shift);
    let _ = rt.frame(0.016);
    assert_eq!(rule_order(&rt), vec!["rule-b", "rule-a", "rule-c"]);
    assert_eq!(rt.focus().focused().map(FocusId::raw), Some(handle_a));
    assert_eq!(
        live_region_text(&rt).as_deref(),
        Some("Moved Alpha to position 2 of 3")
    );

    // Ctrl+Shift+End: Alpha 1 -> 2。
    rt.key(AppKey::End, true, ctrl_shift);
    let _ = rt.frame(0.016);
    assert_eq!(rule_order(&rt), vec!["rule-b", "rule-c", "rule-a"]);
    assert_eq!(rt.focus().focused().map(FocusId::raw), Some(handle_a));
    assert_eq!(
        live_region_text(&rt).as_deref(),
        Some("Moved Alpha to position 3 of 3")
    );

    // Ctrl+Shift+Home: Alpha 2 -> 0。
    rt.key(AppKey::Home, true, ctrl_shift);
    let _ = rt.frame(0.016);
    assert_eq!(rule_order(&rt), vec!["rule-a", "rule-b", "rule-c"]);
    assert_eq!(rt.focus().focused().map(FocusId::raw), Some(handle_a));
    assert_eq!(
        live_region_text(&rt).as_deref(),
        Some("Moved Alpha to position 1 of 3")
    );

    // 动态重绑定 REORDER_MOVE_DOWN 为 Alt+Shift+J：旧键 Ctrl+Shift+Down 失效，新键立即生效。
    assert!(rt.apply_keymap_override(
        CommandId::new(builtin_commands::REORDER_MOVE_DOWN),
        InputSequence::single(InputChord::character('j').with_alt().with_shift()),
        TriggerPhase::Press,
        Some(builtin_contexts::REORDERABLE_ITEM.to_owned()),
    ));

    rt.key(AppKey::Down, true, ctrl_shift);
    let _ = rt.frame(0.016);
    assert_eq!(
        rule_order(&rt),
        vec!["rule-a", "rule-b", "rule-c"],
        "old default chord must stop triggering after keymap override"
    );

    rt.key(
        AppKey::Character('j'),
        true,
        Modifiers {
            alt: true,
            shift: true,
            ..Default::default()
        },
    );
    let _ = rt.frame(0.016);
    assert_eq!(rule_order(&rt), vec!["rule-b", "rule-a", "rule-c"]);
    assert_eq!(rt.focus().focused().map(FocusId::raw), Some(handle_a));
    assert_eq!(
        live_region_text(&rt).as_deref(),
        Some("Moved Alpha to position 2 of 3")
    );
}

#[test]
fn handle_space_pickup_move_drop_and_escape_rollback() {
    let rules = vec![
        TestRule::new("rule-a", "Alpha", false),
        TestRule::new("rule-b", "Beta", false),
        TestRule::new("rule-c", "Gamma", false),
    ];
    let mut rt = AppRuntime::new(ReorderTestApp::new(rules), Vec2::new(720.0, 600.0));
    rt.register_builtin_commands();
    let _ = rt.frame(0.016);

    let id_b = stable_reorder_item_id("rule-b");
    let handle_b = reorder_handle_key(LIST_KEY, id_b);
    rt.focus_node(Some(handle_b));
    let _ = rt.frame(0.016);

    // Space 拾起 Beta -> ArrowDown 移至底部 -> Escape 取消回滚到位置 2。
    rt.key(AppKey::Space, true, Modifiers::default());
    let _ = rt.frame(0.016);
    assert_eq!(rt.state().controller.keyboard_grabbed_item_id(), Some(id_b));

    rt.key(AppKey::Down, true, Modifiers::default());
    let _ = rt.frame(0.016);
    assert_eq!(rule_order(&rt), vec!["rule-a", "rule-c", "rule-b"]);
    assert_eq!(rt.focus().focused().map(FocusId::raw), Some(handle_b));

    rt.key(AppKey::Escape, true, Modifiers::default());
    let _ = rt.frame(0.016);
    assert_eq!(rt.state().controller.keyboard_grabbed_item_id(), None);
    assert_eq!(rule_order(&rt), vec!["rule-a", "rule-b", "rule-c"]);
    assert_eq!(rt.focus().focused().map(FocusId::raw), Some(handle_b));

    // Space 拾起 -> ArrowUp 移至顶部 -> Space 放下提交。
    rt.key(AppKey::Space, true, Modifiers::default());
    let _ = rt.frame(0.016);
    rt.key(AppKey::Up, true, Modifiers::default());
    let _ = rt.frame(0.016);
    rt.key(AppKey::Space, true, Modifiers::default());
    let _ = rt.frame(0.016);
    assert_eq!(rt.state().controller.keyboard_grabbed_item_id(), None);
    assert_eq!(rule_order(&rt), vec!["rule-b", "rule-a", "rule-c"]);
    assert_eq!(
        live_region_text(&rt).as_deref(),
        Some("Dropped Beta at position 1 of 3")
    );
}

#[test]
fn keyboard_reorder_triggers_bring_into_view_inside_scroll_area() {
    let rules: Vec<TestRule> = (0..10)
        .map(|i| TestRule::new(&format!("rule-{i}"), &format!("Rule {i}"), i % 2 == 0))
        .collect();
    let mut rt = AppRuntime::new(
        ReorderTestApp::new(rules).with_scroll_area(200.0),
        Vec2::new(720.0, 260.0),
    );
    rt.register_builtin_commands();
    let _ = rt.frame(0.016);

    let id_0 = stable_reorder_item_id("rule-0");
    let handle_0 = reorder_handle_key(LIST_KEY, id_0);
    rt.focus_node(Some(handle_0));
    let _ = rt.frame(0.016);

    let initial_scroll = rt.context().scroll_offset(SCROLL_KEY);
    assert!(initial_scroll.y < 1.0);

    // Ctrl+Shift+End 将第 0 项直接移至第 10 项（视口之外），自动 BringIntoView 应向下滚动。
    rt.key(
        AppKey::End,
        true,
        Modifiers {
            ctrl: true,
            shift: true,
            ..Default::default()
        },
    );
    let _ = rt.frame(0.016);
    let _ = rt.frame(0.016);

    assert_eq!(rt.state().rules[9].stable_id, "rule-0");
    assert_eq!(rt.focus().focused().map(FocusId::raw), Some(handle_0));
    let after_scroll = rt.context().scroll_offset(SCROLL_KEY);
    assert!(
        after_scroll.y > 100.0,
        "expected BringIntoView to scroll down to follow moved item, got scroll_y={}",
        after_scroll.y
    );
}

#[test]
fn left_59px_baseline_handle_slot_17px_and_3px_card_gap_contract() {
    let rules = vec![
        TestRule::new("rule-icon", "With Icon", true),
        TestRule::new("rule-iconless", "Without Icon", false),
    ];
    let mut rt = AppRuntime::new(ReorderTestApp::new(rules), Vec2::new(720.0, 400.0));
    rt.register_builtin_commands();
    let _ = rt.frame(0.016);

    let id_1 = stable_reorder_item_id("rule-icon");
    let id_2 = stable_reorder_item_id("rule-iconless");
    let wrap_1 = rt
        .widget_rect(reorder_item_wrapper_key(LIST_KEY, id_1))
        .expect("wrap_1 rect");
    let wrap_2 = rt
        .widget_rect(reorder_item_wrapper_key(LIST_KEY, id_2))
        .expect("wrap_2 rect");
    let handle_1 = rt
        .widget_rect(reorder_handle_key(LIST_KEY, id_1))
        .expect("handle_1 rect");
    let handle_2 = rt
        .widget_rect(reorder_handle_key(LIST_KEY, id_2))
        .expect("handle_2 rect");

    // 1. 相邻卡片外框间距严格为 3px（SETTINGS_CARD_STACK_GAP）。
    let gap = wrap_2.origin.y - (wrap_1.origin.y + wrap_1.size.y);
    assert!(
        (gap - REORDER_CARD_STACK_GAP).abs() <= 0.5,
        "expected 3px card gap, got {gap}"
    );

    // 2. 带图标与无图标卡片的抓手槽位均对齐 dx = 17px（+ 1px 外框描边 = 18px）且尺寸为 24×20px，
    //    保证两者正文均严格落在 59px 左基线。
    let dx_1 = handle_1.origin.x - wrap_1.origin.x;
    let dx_2 = handle_2.origin.x - wrap_2.origin.x;
    assert!(
        (dx_1 - (REORDER_HANDLE_INSET_X + 1.0)).abs() <= 0.5,
        "expected icon card handle at dx=17+1px border, got {dx_1}"
    );
    assert!(
        (dx_2 - (REORDER_HANDLE_INSET_X + 1.0)).abs() <= 0.5,
        "expected iconless card handle at dx=17+1px border, got {dx_2}"
    );
    assert!((handle_1.size.x - REORDER_HANDLE_SLOT_WIDTH).abs() <= 0.5);
    assert!((handle_1.size.y - REORDER_HANDLE_SLOT_HEIGHT).abs() <= 0.5);
    assert!((handle_2.size.x - REORDER_HANDLE_SLOT_WIDTH).abs() <= 0.5);
    assert!((handle_2.size.y - REORDER_HANDLE_SLOT_HEIGHT).abs() <= 0.5);
    assert!((REORDER_TEXT_BASELINE_X - 59.0).abs() < f32::EPSILON);
}
