//! lang-allow: 中文注释与文档
//!
//! 分层键作用域（Key Scope）与类型化 Action 交互接缝单元与集成测试。

use unbound_app::prelude::*;
use unbound_math::Vec2;

#[derive(Clone, Debug, PartialEq, Eq)]
enum CounterAction {
    Increment(u32),
    SelectTab(usize),
    Reset,
}

#[derive(Default)]
struct TestApp {
    count: u32,
    active_tab: usize,
    last_action: Option<CounterAction>,
}

impl Application for TestApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        if let Some(action) = event.action::<CounterAction>(ctx) {
            self.last_action = Some(action.clone());
            match action {
                CounterAction::Increment(delta) => {
                    self.count += delta;
                    return EventOutcome::new(DirtyFlags::PAINT);
                }
                CounterAction::SelectTab(tab) => {
                    self.active_tab = tab;
                    return EventOutcome::new(DirtyFlags::PAINT);
                }
                CounterAction::Reset => {
                    self.count = 0;
                    return EventOutcome::new(DirtyFlags::PAINT);
                }
            }
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
        view.scope("tabs", |tabs_ui| {
            for idx in 0..3 {
                tabs_ui.button_action(
                    idx,
                    ButtonDesc::label(format!("Tab {idx}")),
                    CounterAction::SelectTab(idx),
                );
            }
        });

        view.scope("items", |items_ui| {
            for idx in 0..4 {
                items_ui.scope(idx, |row| {
                    row.button_action(
                        "inc",
                        ButtonDesc::label("+1"),
                        CounterAction::Increment((idx + 1) as u32),
                    );
                    row.button_action("reset", ButtonDesc::label("Reset"), CounterAction::Reset);
                });
            }
        });
    }
}

#[test]
fn test_key_scope_hierarchy_and_determinism() {
    let root = KeyScope::root();
    assert!(root.is_root());
    assert_eq!(root.key(100), 100);

    let scope_a = KeyScope::new("category_a");
    let scope_b = KeyScope::new("category_b");
    assert!(!scope_a.is_root());
    assert!(!scope_b.is_root());
    assert_ne!(scope_a.raw(), scope_b.raw());

    // 相同相对局部键在不同作用域下派生出互不相同的全局键
    let key_a1 = scope_a.key(1);
    let key_b1 = scope_b.key(1);
    assert_ne!(key_a1, key_b1);

    // 确定性：重复派生必须完全一致
    assert_eq!(key_a1, scope_a.key(1));
    assert_eq!(key_b1, scope_b.key(1));

    // 嵌套作用域测试
    let item_scope_0 = scope_a.scope(0);
    let item_scope_1 = scope_a.scope(1);
    assert_ne!(item_scope_0.raw(), item_scope_1.raw());
    assert_ne!(item_scope_0.key("btn"), item_scope_1.key("btn"));

    // 匹配助手与索引查找
    assert!(scope_a.matches(key_a1, 1));
    assert!(!scope_a.matches(key_a1, 2));
    assert_eq!(scope_a.find_index(key_a1, 10), Some(1));
    assert_eq!(scope_a.find_index(999_999, 10), None);
}

#[test]
fn test_runtime_action_dispatch_and_extraction() {
    let app = TestApp::default();
    let mut runtime = AppRuntime::new(app, Vec2::new(800.0, 600.0));
    runtime.invalidate();
    let _ = runtime.frame(0.016);

    // 验证作用域下生成的确定性键
    let tabs_scope = KeyScope::new("tabs");
    let tab_2_key = tabs_scope.key(2);

    // 模拟点击 Tab 2 对应的按钮
    let dirty = runtime.dispatch(AppEvent::Click {
        node: tab_2_key,
        pos: Vec2::new(10.0, 10.0),
        count: 1,
    });

    assert!(dirty.contains(DirtyFlags::PAINT));
    assert_eq!(runtime.app().active_tab, 2);
    assert_eq!(runtime.app().last_action, Some(CounterAction::SelectTab(2)));

    // 模拟点击 items[2] 的 "inc" 按钮：应增加 3
    let item_2_scope = KeyScope::new("items").scope(2);
    let inc_btn_key = item_2_scope.key("inc");

    let dirty = runtime.dispatch(AppEvent::Click {
        node: inc_btn_key,
        pos: Vec2::new(10.0, 10.0),
        count: 1,
    });

    assert!(dirty.contains(DirtyFlags::PAINT));
    assert_eq!(runtime.app().count, 3);
    assert_eq!(runtime.app().last_action, Some(CounterAction::Increment(3)));

    // 模拟点击 items[0] 的 "reset" 按钮：应归零
    let item_0_scope = KeyScope::new("items").scope(0);
    let reset_btn_key = item_0_scope.key("reset");

    let _ = runtime.dispatch(AppEvent::Click {
        node: reset_btn_key,
        pos: Vec2::new(10.0, 10.0),
        count: 1,
    });

    assert_eq!(runtime.app().count, 0);
    assert_eq!(runtime.app().last_action, Some(CounterAction::Reset));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HitPromoAction {
    AutoRow,
    CustomCursorRow,
    PointerThroughRow,
    BadgeParentRow,
    WrongOrderRow,
}

#[derive(Default)]
struct HitPromoApp {
    clicked: Vec<u64>,
    actions: Vec<HitPromoAction>,
    mode: u8,
}

impl Application for HitPromoApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        if let AppEvent::Click { node, .. } = event {
            self.clicked.push(node);
            if let Some(action) = event.action::<HitPromoAction>(ctx).copied() {
                self.actions.push(action);
            }
            return EventOutcome::new(DirtyFlags::PAINT);
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        match self.mode {
            0 => {
                // 模式 0：无 fill 且无 INTERACTIVE 的容器在先 bind_action 后自动提升为交互命中，
                // 缺省使用 CursorKind::Pointer，显式声明的光标必须原样保留。
                ui.bind_action(10_001_u64, HitPromoAction::AutoRow);
                ui.container(
                    10_001,
                    RawNodeDesc::container()
                        .absolute()
                        .bounds(20.0, 20.0, 160.0, 40.0),
                    |_| {},
                );

                ui.bind_action(10_002_u64, HitPromoAction::CustomCursorRow);
                ui.container(
                    10_002,
                    RawNodeDesc::container()
                        .absolute()
                        .bounds(20.0, 80.0, 160.0, 40.0)
                        .cursor_icon(unbound_abi::NodeCursorIcon::Grab),
                    |_| {},
                );
            }
            1 => {
                // 模式 1：显式 POINTER_THROUGH 优先级严格高于 bind_action 自动提升。
                ui.container(
                    20_001,
                    RawNodeDesc::container()
                        .absolute()
                        .bounds(0.0, 0.0, 400.0, 200.0)
                        .flags(NodeFlags::INTERACTIVE),
                    |stage| {
                        stage.bind_action(20_002_u64, HitPromoAction::PointerThroughRow);
                        stage.container(
                            20_002,
                            RawNodeDesc::container()
                                .absolute()
                                .bounds(20.0, 20.0, 140.0, 60.0)
                                .fill_rgba([32, 32, 36, 200])
                                .pointer_through(),
                            |_| {},
                        );
                    },
                );
            }
            2 => {
                // 模式 2：装饰性 badge 覆盖在交互行上时，指针事件必须穿透至父行。
                ui.bind_action(30_001_u64, HitPromoAction::BadgeParentRow);
                ui.container(
                    30_001,
                    RawNodeDesc::container()
                        .row()
                        .absolute()
                        .bounds(20.0, 20.0, 240.0, 36.0),
                    |row| {
                        row.badge(30_002, BadgeDesc::tag("main"));
                    },
                );
            }
            _ => {
                // 模式 3：“先创建容器、后 bind_action”错序，不触发 panic 且记录诊断键。
                ui.container(
                    40_001,
                    RawNodeDesc::container()
                        .absolute()
                        .bounds(20.0, 20.0, 160.0, 40.0),
                    |_| {},
                );
                ui.bind_action(40_001_u64, HitPromoAction::WrongOrderRow);
            }
        }
    }
}

#[test]
fn test_bind_action_auto_promotes_container_hit_and_preserves_cursor() {
    let mut rt = AppRuntime::new(
        HitPromoApp {
            mode: 0,
            ..Default::default()
        },
        Vec2::new(400.0, 200.0),
    );
    let _ = rt.frame(0.016);

    // 1. 缺省光标自动提升为 CursorKind::Pointer
    let auto_pt = Vec2::new(60.0, 40.0);
    let hit_auto = rt.router().pick(auto_pt).expect("auto-promoted hit");
    assert_eq!(hit_auto.node, 10_001);
    assert_eq!(hit_auto.cursor, Some(CursorKind::Pointer));
    let _ = rt.pointer_down(auto_pt, PointerButton::Left);
    let _ = rt.pointer_up(auto_pt, PointerButton::Left);
    assert_eq!(rt.app().actions, vec![HitPromoAction::AutoRow]);

    // 2. 显式光标保留 CursorKind::Grab
    let grab_pt = Vec2::new(60.0, 100.0);
    let hit_grab = rt.router().pick(grab_pt).expect("custom-cursor hit");
    assert_eq!(hit_grab.node, 10_002);
    assert_eq!(hit_grab.cursor, Some(CursorKind::Grab));

    // 3. 所有绑定键均有命中区，诊断列表为空
    assert!(rt.unhit_bound_action_keys().is_empty());
}

#[test]
fn test_pointer_through_overrides_bind_action_auto_promotion() {
    let mut rt = AppRuntime::new(
        HitPromoApp {
            mode: 1,
            ..Default::default()
        },
        Vec2::new(400.0, 200.0),
    );
    let _ = rt.frame(0.016);

    let pt = Vec2::new(60.0, 50.0);
    assert_eq!(rt.router().pick(pt).map(|h| h.node), Some(20_001));
    let _ = rt.pointer_down(pt, PointerButton::Left);
    let _ = rt.pointer_up(pt, PointerButton::Left);
    assert_eq!(rt.app().clicked, vec![20_001]);
    assert!(rt.app().actions.is_empty());
    assert_eq!(rt.unhit_bound_action_keys(), &[20_002]);
}

#[test]
fn test_decorative_badge_passes_pointer_to_parent_row() {
    let mut rt = AppRuntime::new(
        HitPromoApp {
            mode: 2,
            ..Default::default()
        },
        Vec2::new(400.0, 200.0),
    );
    let _ = rt.frame(0.016);

    let badge_pt = Vec2::new(36.0, 32.0);
    assert_eq!(rt.router().pick(badge_pt).map(|h| h.node), Some(30_001));
    let _ = rt.pointer_down(badge_pt, PointerButton::Left);
    let _ = rt.pointer_up(badge_pt, PointerButton::Left);
    assert_eq!(rt.app().actions, vec![HitPromoAction::BadgeParentRow]);
    assert!(rt.unhit_bound_action_keys().is_empty());

    // 同时核验无溢出时的 inline_badge_strip 不产生任何命中区（装饰性可见徽标直接穿透）。
    let items = vec![unbound_widgets::InlineBadgeItem::new("main")];
    let desc = unbound_widgets::InlineBadgeStripDesc::new(
        unbound_math::Rect::new(0.0, 0.0, 200.0, 20.0),
        items,
    );
    let layout = unbound_widgets::measure_inline_badge_strip(&desc, |text, _size| {
        Vec2::new(text.len() as f32 * 7.0, 14.0)
    });
    let out = unbound_widgets::emit_inline_badge_strip(30_003, &desc, &layout, &[&[]], &[]);
    assert!(out.hit.is_none());
    assert!(out.sub_hits.is_empty());
}

#[test]
fn test_bind_action_after_container_records_unhit_diagnostic_without_panic() {
    let mut rt = AppRuntime::new(
        HitPromoApp {
            mode: 3,
            ..Default::default()
        },
        Vec2::new(400.0, 200.0),
    );
    let _ = rt.frame(0.016);

    assert_eq!(rt.unhit_bound_action_keys(), &[40_001]);
}
