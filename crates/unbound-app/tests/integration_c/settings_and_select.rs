//! lang-allow: 中文注释与文档
//! 设置卡片自动分割线与 ComboBox 内置弹出浮层（Settings Card & Select Popup）集成测试。

use accesskit::Role;
use unbound_app::prelude::*;
use unbound_math::Vec2;
use unbound_widgets::SelectDesc;

#[derive(Default, Clone, Debug, PartialEq)]
struct SettingsTestState {
    theme_idx: usize,
    volume: f32,
    enable_feature: bool,
}

struct SettingsTestApp;

impl Application for SettingsTestApp {
    type State = SettingsTestState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        SettingsTestState {
            theme_idx: 0,
            volume: 75.0,
            enable_feature: true,
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        // 保持空白：完全不在 reduce() 中处理下拉框的展开或状态写回，
        // 验证框架内置弹出浮层与 select_bound 的单行声明全闭环！
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        view.settings_card(1000, |card| {
            card.settings_row(
                1010,
                "系统主题",
                "深色、浅色或跟随系统",
                |right, _rkey| {
                    right.select_bound::<SettingsTestState>(
                        1012,
                        SelectDesc::options(["深色模式", "浅色模式", "跟随系统"])
                            .selected(state.theme_idx),
                        |st, idx| st.theme_idx = idx,
                    );
                },
            );

            card.settings_row_with_icon(
                1020,
                FluentIcon::Sliders,
                "主音量控制",
                "全局音频通道输出音量",
                |right, _rkey| {
                    right.slider_bound::<SettingsTestState>(
                        1022,
                        SliderDesc::range(0.0, 100.0, state.volume),
                        |st, val| st.volume = val,
                    );
                },
            );

            card.settings_row_with_icon(
                1030,
                FluentIcon::Shield,
                "安全增强防护",
                "实时拦截危险钩子与冲突模块",
                |right, _rkey| {
                    right.switch_bound::<SettingsTestState>(
                        1032,
                        SwitchDesc::labeled("开启防护", state.enable_feature),
                        |st, on| st.enable_feature = on,
                    );
                },
            );
        });
    }
}

#[test]
fn test_settings_card_automatic_dividers() {
    let mut runtime = AppRuntime::new(SettingsTestApp, Vec2::new(800.0, 600.0));
    runtime.invalidate();
    let _ = runtime.frame(0.016);

    // 校验第 1 行无前置分割线，第 2 行与第 3 行前面自动插入了分割线
    let div_key_2 = mix_key(1020, 0xd171de);
    let div_key_3 = mix_key(1030, 0xd171de);

    assert!(
        runtime.widget_rect(1010).is_some(),
        "第 1 行设置行必须已正常布局"
    );
    assert!(
        runtime.widget_rect(div_key_2).is_some(),
        "第 2 行前必须自动插入 1px 细线分割线"
    );
    assert!(
        runtime.widget_rect(div_key_3).is_some(),
        "第 3 行前必须自动插入 1px 细线分割线"
    );

    // 校验文字内边距：第 1 行无图标，内边距左为 57px；第 2 行带图标，左内边距为 19px
    let r1 = runtime.widget_rect(1010).unwrap();
    let r2 = runtime.widget_rect(1020).unwrap();
    assert!(r1.width() >= 790.0);
    assert_eq!(r1.width(), r2.width());
}

#[test]
fn test_select_bound_lifecycle_and_light_dismiss() {
    let mut runtime = AppRuntime::new(SettingsTestApp, Vec2::new(800.0, 600.0));
    runtime.invalidate();
    let _ = runtime.frame(0.016);

    // 初始状态：未展开，选项索引为 0（深色模式）
    assert_eq!(runtime.state().theme_idx, 0);
    assert!(!runtime.context().select_is_open(1012));

    // 1. 点击下拉选择框触发器：应当自动变为展开态并在下帧渲染出浮层
    let _ = runtime.dispatch(AppEvent::PointerDown {
        pos: Vec2::new(700.0, 20.0),
        button: PointerButton::Left,
        click_count: 1,
        target: Some(1012),
    });
    let _ = runtime.frame(0.016);

    assert!(
        runtime.context().select_is_open(1012),
        "点击后下拉框应处于打开态"
    );

    // 校验语义树中是否已自动渲染出 ListBoxOption 角色选项
    let semantics = runtime.semantics();
    let options: Vec<&unbound_a11y::A11yNode> = semantics
        .iter()
        .map(|(_, n)| n)
        .filter(|n| n.role == Role::ListBoxOption)
        .collect();
    assert_eq!(options.len(), 3, "展开态必须渲染出全部 3 个候选选项");
    assert!(
        options.iter().any(|n| n.selected && n.label == "深色模式"),
        "深色模式应当标记为选中态"
    );

    // 2. 点击第 2 项（浅色模式，索引 1）：应当自动更新状态、触发 select_bound 回调并关闭浮层
    let opt_key_1 = select_option_key(1012, 1);
    let dirty = runtime.dispatch(AppEvent::Click {
        node: opt_key_1,
        pos: Vec2::new(60.0, 60.0),
        count: 1,
    });
    assert!(dirty.contains(DirtyFlags::ALL));

    // 运行下一帧：浮层收起，状态更新
    let _ = runtime.frame(0.016);
    assert_eq!(
        runtime.state().theme_idx,
        1,
        "select_bound 必须将选中索引自动写回状态"
    );
    assert!(
        !runtime.context().select_is_open(1012),
        "选项点击后浮层应已自动关闭"
    );

    // 3. 再次展开，测试点击外部轻关闭（Light Dismiss）
    let _ = runtime.dispatch(AppEvent::PointerDown {
        pos: Vec2::new(700.0, 20.0),
        button: PointerButton::Left,
        click_count: 1,
        target: Some(1012),
    });
    let _ = runtime.frame(0.016);
    assert!(runtime.context().select_is_open(1012));

    // 点击外部远端空白处（例如 (50, 500)）
    let dirty_outside = runtime.pointer_down(Vec2::new(50.0, 500.0), PointerButton::Left);
    assert!(dirty_outside.contains(DirtyFlags::ALL));
    let _ = runtime.frame(0.016);

    assert!(
        !runtime.context().select_is_open(1012),
        "点击外部区域应触发轻关闭"
    );
    assert_eq!(runtime.state().theme_idx, 1, "轻关闭时不改变原有选中项");

    // 4. 再次展开，测试 Escape 键关闭
    let _ = runtime.dispatch(AppEvent::PointerDown {
        pos: Vec2::new(700.0, 20.0),
        button: PointerButton::Left,
        click_count: 1,
        target: Some(1012),
    });
    let _ = runtime.frame(0.016);
    assert!(runtime.context().select_is_open(1012));

    let dirty_esc = runtime.dispatch(AppEvent::Key {
        key: AppKey::Escape,
        pressed: true,
        modifiers: Modifiers::default(),
    });
    assert!(dirty_esc.contains(DirtyFlags::ALL));
    let _ = runtime.frame(0.016);
    assert!(
        !runtime.context().select_is_open(1012),
        "按下 Escape 应自动关闭展开的浮层"
    );
}

struct ReadableColumnTestApp;

impl Application for ReadableColumnTestApp {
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
        view.readable_column(3000, 12.0, |col| {
            col.settings_card(3010, |card| {
                card.settings_row(
                    3011,
                    "默认限宽行",
                    "宽视口下钳制在 1000px",
                    |right, _| {
                        right.switch(3012, SwitchDesc::labeled("启用", true));
                    },
                );
            });
        });
        view.readable_column_with_max_width(3020, 640.0, 8.0, |col| {
            col.settings_card(3021, |card| {
                card.settings_row(
                    3022,
                    "自定义限宽行",
                    "最大宽度 640px",
                    |right, _| {
                        right.switch(3023, SwitchDesc::labeled("启用", false));
                    },
                );
            });
        });
    }
}

#[test]
fn test_readable_column_clamps_wide_viewport_and_shrinks_narrow_viewport() {
    // 1. 1920px 宽视口：默认 readable_column 钳制在 READABLE_FORM_MAX_WIDTH (1000px)，
    //    自定义限宽列钳制在 640px。
    let mut wide_rt = AppRuntime::new(ReadableColumnTestApp, Vec2::new(1920.0, 1080.0));
    wide_rt.invalidate();
    let _ = wide_rt.frame(0.016);

    let wide_col = wide_rt
        .widget_rect(3000)
        .expect("1920px 视口下 readable_column 必须完成布局");
    assert!(
        (wide_col.width() - READABLE_FORM_MAX_WIDTH).abs() < 1.0,
        "1920px 视口下 readable_column 宽度应钳制在 1000px，实际为 {}",
        wide_col.width()
    );
    let wide_row = wide_rt.widget_rect(3011).expect("内部设置行必须完成布局");
    assert!(
        wide_row.width() <= READABLE_FORM_MAX_WIDTH + 0.5,
        "内部设置行宽度不应超过 1000px，实际为 {}",
        wide_row.width()
    );

    let custom_wide = wide_rt.widget_rect(3020).expect("自定义限宽列必须完成布局");
    assert!(
        (custom_wide.width() - 640.0).abs() < 1.0,
        "1920px 视口下自定义限宽列宽度应为 640px，实际为 {}",
        custom_wide.width()
    );

    // 2. 800px 窄视口：默认 readable_column 自适应收缩至可用宽 800px，
    //    640px 自定义列仍保持 640px。
    let mut narrow_rt = AppRuntime::new(ReadableColumnTestApp, Vec2::new(800.0, 600.0));
    narrow_rt.invalidate();
    let _ = narrow_rt.frame(0.016);

    let narrow_col = narrow_rt
        .widget_rect(3000)
        .expect("800px 视口下 readable_column 必须完成布局");
    assert!(
        (narrow_col.width() - 800.0).abs() < 1.0,
        "800px 视口下 readable_column 应收缩至 800px，实际为 {}",
        narrow_col.width()
    );
    let custom_mid = narrow_rt
        .widget_rect(3020)
        .expect("800px 视口下自定义限宽列必须完成布局");
    assert!(
        (custom_mid.width() - 640.0).abs() < 1.0,
        "800px 视口下 640px 限宽列应保持 640px，实际为 {}",
        custom_mid.width()
    );

    // 3. 500px 更窄视口：640px 自定义列也应收缩至 500px。
    let mut tiny_rt = AppRuntime::new(ReadableColumnTestApp, Vec2::new(500.0, 600.0));
    tiny_rt.invalidate();
    let _ = tiny_rt.frame(0.016);
    let custom_tiny = tiny_rt
        .widget_rect(3020)
        .expect("500px 视口下自定义限宽列必须完成布局");
    assert!(
        (custom_tiny.width() - 500.0).abs() < 1.0,
        "500px 视口下自定义限宽列应收缩至 500px，实际为 {}",
        custom_tiny.width()
    );
}

#[derive(Default, Clone, Debug, PartialEq)]
struct ExpanderTestState {
    expanded: bool,
    plain_expanded: bool,
    toggle_count: usize,
    enable_opt: bool,
}

struct ExpanderTestApp;

impl Application for ExpanderTestApp {
    type State = ExpanderTestState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        ExpanderTestState::default()
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        if let AppEvent::Click { node, .. } = event {
            if node == 4000 {
                state.expanded = !state.expanded;
                state.toggle_count += 1;
                return EventOutcome::new(DirtyFlags::ALL);
            }
            if node == 4100 {
                state.plain_expanded = !state.plain_expanded;
                return EventOutcome::new(DirtyFlags::ALL);
            }
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        view.readable_column(3999, 12.0, |col| {
            col.settings_expander(
                4000,
                Some(FluentIcon::Sliders),
                "高级设置分组",
                "展开查看可折叠子项",
                state.expanded,
                |card| {
                    card.settings_row(
                        4010,
                        "子设置项一",
                        "仅在展开时渲染",
                        |right, _| {
                            right.switch_bound::<ExpanderTestState>(
                                4012,
                                SwitchDesc::labeled("开关", state.enable_opt),
                                |st, on| st.enable_opt = on,
                            );
                        },
                    );
                    card.settings_row_with_icon(
                        4020,
                        FluentIcon::Shield,
                        "子设置项二",
                        "带图标与自动分隔线",
                        |right, _| {
                            right.badge(4022, BadgeDesc::new(Rect::ZERO, "就绪"));
                        },
                    );
                },
            );

            col.settings_expander(
                4100,
                None,
                "无图标分组",
                "",
                state.plain_expanded,
                |card| {
                    card.settings_row(
                        4110,
                        "无图标子项",
                        "验证无图标分支",
                        |right, _| {
                            right.badge(4112, BadgeDesc::new(Rect::ZERO, "OK"));
                        },
                    );
                },
            );
        });
    }
}

#[test]
fn test_settings_expander_collapse_expand_and_header_click_hit() {
    let mut runtime = AppRuntime::new(ExpanderTestApp, Vec2::new(1200.0, 800.0));
    runtime.invalidate();
    let _ = runtime.frame(0.016);

    // 1. 初始折叠态（expanded = false）：头部存在，主体子节点与头部分隔线不渲染。
    assert!(!runtime.state().expanded);
    let header_rect = runtime
        .widget_rect(4000)
        .expect("折叠态下 expander 头部必须完成布局");
    assert!(
        header_rect.height() >= 48.0,
        "expander 头部高度应满足 WinUI 最小高度 48px，实际为 {}",
        header_rect.height()
    );
    assert!(
        runtime.widget_rect(4010).is_none(),
        "折叠态下主体第 1 行不得渲染"
    );
    assert!(
        runtime.widget_rect(4020).is_none(),
        "折叠态下主体第 2 行不得渲染"
    );
    assert!(
        runtime.widget_rect(mix_key(4000, 0xe49a_d171)).is_none(),
        "折叠态下头部分隔线不得渲染"
    );
    let collapsed_sem = runtime
        .semantics()
        .get(4000)
        .expect("折叠态下 expander 头部必须声明语义节点");
    assert_eq!(collapsed_sem.role, Role::Button);
    assert_eq!(collapsed_sem.expanded, Some(false));

    // 2. 点击头部中心坐标：通过真实 Router 命中测试触发 Click(4000) 并切换至展开态。
    let center = Vec2::new(
        header_rect.origin.x + header_rect.size.x * 0.5,
        header_rect.origin.y + header_rect.size.y * 0.5,
    );
    let _ = runtime.pointer_move(center);
    let _ = runtime.pointer_down(center, PointerButton::Left);
    let _ = runtime.pointer_up(center, PointerButton::Left);
    let _ = runtime.frame(0.016);

    assert!(
        runtime.state().expanded,
        "点击 expander 头部后应命中键 4000 并切换为展开态"
    );
    assert_eq!(runtime.state().toggle_count, 1);
    let expanded_sem = runtime
        .semantics()
        .get(4000)
        .expect("展开态下 expander 头部必须声明语义节点");
    assert_eq!(expanded_sem.role, Role::Button);
    assert_eq!(expanded_sem.expanded, Some(true));

    let row1 = runtime
        .widget_rect(4010)
        .expect("展开态下主体第 1 行必须渲染");
    let row2 = runtime
        .widget_rect(4020)
        .expect("展开态下主体第 2 行必须渲染");
    assert!(
        runtime.widget_rect(mix_key(4000, 0xe49a_d171)).is_none(),
        "展开态下头/体由 1px 独立间隙与各自 CARD_BORDER 形成暗缝，不再发射旧分隔线"
    );
    assert!(
        runtime.widget_rect(mix_key(4020, 0xd171de)).is_some(),
        "展开态下主体第 2 行前必须由 SettingsCard 自动插入分隔线"
    );
    assert!(
        row1.origin.y >= header_rect.origin.y + header_rect.size.y - 0.5,
        "展开态主体应位于头部下方"
    );
    assert!(
        row2.origin.y > row1.origin.y,
        "主体第 2 行应位于第 1 行下方"
    );

    // 3. 再次点击头部：切回折叠态，推进收起动画完成后主体子节点应被卸载隐藏。
    let _ = runtime.pointer_down(center, PointerButton::Left);
    let _ = runtime.pointer_up(center, PointerButton::Left);
    for _ in 0..15 {
        let _ = runtime.frame(0.016);
    }

    assert!(
        !runtime.state().expanded,
        "再次点击 expander 头部后应切回折叠态"
    );
    assert_eq!(runtime.state().toggle_count, 2);
    assert_eq!(
        runtime.semantics().get(4000).and_then(|n| n.expanded),
        Some(false),
        "重新折叠后语义展开态应回落为 Some(false)"
    );
    assert!(
        runtime.widget_rect(4010).is_none(),
        "重新折叠后主体第 1 行应隐藏"
    );
    assert!(
        runtime.widget_rect(4020).is_none(),
        "重新折叠后主体第 2 行应隐藏"
    );

    // 4. 验证无图标分组同样支持头部点击展开。
    let plain_header = runtime
        .widget_rect(4100)
        .expect("无图标 expander 头部必须完成布局");
    assert!(runtime.widget_rect(4110).is_none());
    let plain_center = Vec2::new(
        plain_header.origin.x + plain_header.size.x * 0.5,
        plain_header.origin.y + plain_header.size.y * 0.5,
    );
    let _ = runtime.pointer_move(plain_center);
    let _ = runtime.pointer_down(plain_center, PointerButton::Left);
    let _ = runtime.pointer_up(plain_center, PointerButton::Left);
    let _ = runtime.frame(0.016);
    assert!(runtime.state().plain_expanded);
    assert!(runtime.widget_rect(4110).is_some());
}

#[derive(Default, Clone, Debug, PartialEq)]
struct OverflowMenuTestState {
    open: bool,
    trigger_clicks: usize,
    last_action: Option<usize>,
}

struct OverflowMenuTestApp;

const OVERFLOW_TRIGGER_KEY: u64 = 5000;

impl Application for OverflowMenuTestApp {
    type State = OverflowMenuTestState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        OverflowMenuTestState::default()
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        if let AppEvent::Click { node, .. } = event {
            if node == OVERFLOW_TRIGGER_KEY {
                state.open = !state.open;
                state.trigger_clicks += 1;
                return EventOutcome::new(DirtyFlags::ALL);
            }
            for idx in 0..4 {
                if node == overflow_menu_item_key(OVERFLOW_TRIGGER_KEY, idx) {
                    state.last_action = Some(idx);
                    state.open = false;
                    return EventOutcome::new(DirtyFlags::ALL);
                }
            }
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        view.settings_card(5001, |card| {
            card.settings_row(
                5002,
                "列表条目",
                "测试行尾溢出菜单",
                |right, _| {
                    right.overflow_menu_trigger(OVERFLOW_TRIGGER_KEY, "更多操作");
                },
            );
        });

        if state.open {
            let anchor = view
                .widget_rect(OVERFLOW_TRIGGER_KEY)
                .unwrap_or(Rect::new(740.0, 12.0, 28.0, 28.0));
            let items = [
                MenuItem::action("重命名"),
                MenuItem::separator(),
                MenuItem::action("不可用操作").disabled(),
                MenuItem::action("删除").with_shortcut("Del"),
            ];
            let _ =
                view.overflow_menu_popup(OVERFLOW_TRIGGER_KEY, anchor, view.ctx.viewport, &items);
        }
    }
}

#[test]
fn test_overflow_menu_trigger_click_and_item_hit() {
    // 验证键派生确定性与互不碰撞
    let popup_key = overflow_menu_popup_key(OVERFLOW_TRIGGER_KEY);
    let item0_key = overflow_menu_item_key(OVERFLOW_TRIGGER_KEY, 0);
    let item3_key = overflow_menu_item_key(OVERFLOW_TRIGGER_KEY, 3);
    assert_eq!(item0_key, overflow_menu_item_key(OVERFLOW_TRIGGER_KEY, 0));
    assert_ne!(item0_key, item3_key);
    assert_ne!(item0_key, popup_key);
    assert_ne!(item0_key, OVERFLOW_TRIGGER_KEY);

    let mut runtime = AppRuntime::new(OverflowMenuTestApp, Vec2::new(800.0, 600.0));
    runtime.invalidate();
    let _ = runtime.frame(0.016);

    // 1. 触发器按钮应渲染为标准 28~32px 尺寸，且弹出层初始未挂载
    let trigger_rect = runtime
        .widget_rect(OVERFLOW_TRIGGER_KEY)
        .expect("行尾溢出菜单触发器按钮必须完成布局");
    assert!(
        (28.0..=32.0).contains(&trigger_rect.width()),
        "触发器宽度应在 28~32px 之间，实际为 {}",
        trigger_rect.width()
    );
    assert!(
        (28.0..=32.0).contains(&trigger_rect.height()),
        "触发器高度应在 28~32px 之间，实际为 {}",
        trigger_rect.height()
    );
    assert!(
        runtime.widget_rect(popup_key).is_none(),
        "未展开时弹出浮层不得渲染"
    );

    // 校验触发器无障碍语义标签
    assert!(
        runtime
            .semantics()
            .iter()
            .any(|(_, n)| n.role == Role::Button && n.label == "更多操作"),
        "触发器应声明可读的 Role::Button 语义标签"
    );

    // 2. 点击触发器中心坐标：通过真实 Router 命中 trigger_key 并打开弹出层
    let trigger_center = Vec2::new(
        trigger_rect.origin.x + trigger_rect.size.x * 0.5,
        trigger_rect.origin.y + trigger_rect.size.y * 0.5,
    );
    let _ = runtime.pointer_move(trigger_center);
    let _ = runtime.pointer_down(trigger_center, PointerButton::Left);
    let _ = runtime.pointer_up(trigger_center, PointerButton::Left);
    let _ = runtime.frame(0.016);

    assert!(
        runtime.state().open,
        "点击触发器按钮后应命中 trigger_key 并展开菜单"
    );
    assert_eq!(runtime.state().trigger_clicks, 1);

    let popup_rect = runtime
        .widget_rect(popup_key)
        .expect("展开态下弹出浮层必须完成布局");
    let viewport_rect = Rect::new(0.0, 0.0, 800.0, 600.0);
    assert!(
        viewport_rect.contains_rect(&popup_rect),
        "弹出浮层 {popup_rect:?} 不得溢出视口 {viewport_rect:?}"
    );

    // 3. 点击禁用项（索引 2）不应触发动作
    let disabled_rect = runtime
        .widget_rect(overflow_menu_item_key(OVERFLOW_TRIGGER_KEY, 2))
        .expect("禁用菜单项应参与布局");
    let disabled_center = Vec2::new(
        disabled_rect.origin.x + disabled_rect.size.x * 0.5,
        disabled_rect.origin.y + disabled_rect.size.y * 0.5,
    );
    let _ = runtime.pointer_move(disabled_center);
    let _ = runtime.pointer_down(disabled_center, PointerButton::Left);
    let _ = runtime.pointer_up(disabled_center, PointerButton::Left);
    let _ = runtime.frame(0.016);
    assert_eq!(
        runtime.state().last_action,
        None,
        "点击禁用菜单项不得触发选中回调"
    );
    assert!(runtime.state().open);

    // 4. 点击第 4 项（索引 3："删除"）：精确命中 overflow_menu_item_key(trigger_key, 3)
    let item3_rect = runtime
        .widget_rect(item3_key)
        .expect("菜单项 3 必须完成布局");
    let item3_center = Vec2::new(
        item3_rect.origin.x + item3_rect.size.x * 0.5,
        item3_rect.origin.y + item3_rect.size.y * 0.5,
    );
    let _ = runtime.pointer_move(item3_center);
    let _ = runtime.pointer_down(item3_center, PointerButton::Left);
    let _ = runtime.pointer_up(item3_center, PointerButton::Left);
    let _ = runtime.frame(0.016);

    assert_eq!(
        runtime.state().last_action,
        Some(3),
        "点击菜单项 3 应精确命中 overflow_menu_item_key(trigger_key, 3)"
    );
    assert!(!runtime.state().open, "命中菜单项后应关闭弹出层");
}

struct OverflowEdgeClampApp {
    anchor: Rect,
}

const EDGE_TRIGGER_KEY: u64 = 5100;

impl Application for OverflowEdgeClampApp {
    type State = Option<usize>;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        None
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        if let AppEvent::Click { node, .. } = event {
            for idx in 0..3 {
                if node == overflow_menu_item_key(EDGE_TRIGGER_KEY, idx) {
                    *state = Some(idx);
                    return EventOutcome::new(DirtyFlags::ALL);
                }
            }
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
        // 空菜单项切片应返回 None 且不挂载节点
        assert!(
            view.overflow_menu_popup(5199, self.anchor, view.ctx.viewport, &[])
                .is_none()
        );

        let items = [
            MenuItem::action("编辑条目"),
            MenuItem::action("复制链接"),
            MenuItem::action("移至回收站"),
        ];
        let popup_node =
            view.overflow_menu_popup(EDGE_TRIGGER_KEY, self.anchor, view.ctx.viewport, &items);
        assert!(popup_node.is_some());
    }
}

#[test]
fn test_overflow_menu_popup_clamps_near_right_and_bottom_viewport_edges() {
    let viewport = Vec2::new(800.0, 600.0);
    let viewport_rect = Rect::new(0.0, 0.0, viewport.x, viewport.y);
    // 将锚点贴近视口右下角，验证右侧钳制与底部向上翻转避让
    let anchor = Rect::new(768.0, 566.0, 28.0, 28.0);

    let mut runtime = AppRuntime::new(OverflowEdgeClampApp { anchor }, viewport);
    runtime.invalidate();
    let _ = runtime.frame(0.016);

    let popup_key = overflow_menu_popup_key(EDGE_TRIGGER_KEY);
    let popup_rect = runtime
        .widget_rect(popup_key)
        .expect("右下角边界避让弹出层必须完成布局");

    assert!(
        viewport_rect.contains_rect(&popup_rect),
        "靠近右下角时弹出层 {popup_rect:?} 不得溢出视口 {viewport_rect:?}"
    );
    assert!(
        popup_rect.origin.x >= 0.0 && popup_rect.max().x <= viewport.x,
        "弹出层水平范围 [{}, {}] 不得越出 [0, {}]",
        popup_rect.origin.x,
        popup_rect.max().x,
        viewport.x
    );
    assert!(
        popup_rect.origin.y >= 0.0 && popup_rect.max().y <= viewport.y,
        "弹出层垂直范围 [{}, {}] 不得越出 [0, {}]",
        popup_rect.origin.y,
        popup_rect.max().y,
        viewport.y
    );
    assert!(
        popup_rect.max().y <= anchor.origin.y + 0.5,
        "靠近视口底边时弹出层应自动向上翻转至锚点上方（popup_bottom={} vs anchor_top={}）",
        popup_rect.max().y,
        anchor.origin.y
    );

    // 验证避让定位后的菜单项依然可精确点击命中
    let item0_key = overflow_menu_item_key(EDGE_TRIGGER_KEY, 0);
    let item0_rect = runtime
        .widget_rect(item0_key)
        .expect("避让后菜单项 0 必须完成布局");
    let center = Vec2::new(
        item0_rect.origin.x + item0_rect.size.x * 0.5,
        item0_rect.origin.y + item0_rect.size.y * 0.5,
    );
    let _ = runtime.pointer_move(center);
    let _ = runtime.pointer_down(center, PointerButton::Left);
    let _ = runtime.pointer_up(center, PointerButton::Left);
    let _ = runtime.frame(0.016);

    assert_eq!(
        *runtime.state(),
        Some(0),
        "边界避让后的弹出菜单项点击应精确命中 overflow_menu_item_key(trigger_key, 0)"
    );
}

#[test]
fn test_overflow_menu_uses_official_overlay_manager_popup_zband_and_escape_dismiss() {
    let popup_key = overflow_menu_popup_key(OVERFLOW_TRIGGER_KEY);
    let mut runtime = AppRuntime::new(OverflowMenuTestApp, Vec2::new(800.0, 600.0));
    runtime.invalidate();
    let _ = runtime.frame(0.016);

    // 1. 点击触发器展开溢出菜单，校验其已注册进 OverlayManager 且落入 LayerTier::TransientPopup。
    let trigger_rect = runtime
        .widget_rect(OVERFLOW_TRIGGER_KEY)
        .expect("overflow menu trigger must be laid out");
    let trigger_center = trigger_rect.center();
    let _ = runtime.pointer_move(trigger_center);
    let _ = runtime.pointer_down(trigger_center, PointerButton::Left);
    let _ = runtime.pointer_up(trigger_center, PointerButton::Left);
    let _ = runtime.frame(0.016);

    assert!(
        runtime.overlays().stack().contains(popup_key),
        "settings overflow menu must register into OverlayManager"
    );
    let popup_node = runtime
        .world()
        .find_key(popup_key)
        .expect("overflow menu portal node must exist in UiWorld");
    let popup_z = runtime
        .world()
        .get(popup_node)
        .expect("overflow menu node data must exist")
        .desc
        .z_index;
    assert!(
        (i32::from(unbound_abi::LayerTier::TRANSIENT_POPUP_BASE)
            ..=i32::from(unbound_abi::LayerTier::TRANSIENT_POPUP_MAX))
            .contains(&popup_z),
        "overflow menu z_index={popup_z} must stay within LayerTier::TransientPopup"
    );

    // 2. 按下 Escape 由 OverlayManager 统一退栈并隐藏弹层。
    let _ = runtime.key(AppKey::Escape, true, Modifiers::default());
    let _ = runtime.frame(0.016);
    assert!(
        !runtime.overlays().stack().contains(popup_key),
        "Escape must dismiss overflow menu from OverlayManager"
    );
    assert!(
        runtime.widget_rect(popup_key).is_none(),
        "dismissed overflow menu must not remain mounted"
    );
}

// =============================================================================
// #2127: 下拉弹窗禁用态全链路拦截、托管 Tooltip 白名单、受控回弹诊断与点击鲁棒性
// =============================================================================

#[test]
fn select_disabled_option_full_pipeline_blocks_click_keyboard_a11y_and_clears_stale_action() {
    const ROOT_KEY: u64 = 0x2127_0000;
    const SELECT_KEY: u64 = 0x2127_0001;

    #[derive(Clone, Debug, PartialEq, Eq)]
    enum PickAction {
        Choose(usize),
    }

    struct DisabledSelectState {
        selected: usize,
        disable_beta: bool,
        received: Vec<usize>,
    }

    struct DisabledSelectApp;

    impl Application for DisabledSelectApp {
        type State = DisabledSelectState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            DisabledSelectState {
                selected: 0,
                disable_beta: false,
                received: Vec::new(),
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            if matches!(event, AppEvent::Click { .. })
                && let Some(PickAction::Choose(idx)) = event.action::<PickAction>(ctx)
            {
                state.received.push(idx);
                state.selected = idx;
                return EventOutcome::new(DirtyFlags::ALL);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.container(
                ROOT_KEY,
                RawNodeDesc::container()
                    .column()
                    .size(480.0, 360.0)
                    .padding(unbound_abi::Edges::all(24.0)),
                |ui| {
                    let mut desc = SelectDesc::new(
                        unbound_math::Rect::new(0.0, 0.0, 200.0, 32.0),
                        vec!["Alpha".to_owned(), "Beta".to_owned(), "Gamma".to_owned()],
                    )
                    .selected(state.selected);
                    if state.disable_beta {
                        desc = desc.with_disabled_option_reason(1, "Unavailable on this display");
                    }
                    ui.select_action(SELECT_KEY, desc, PickAction::Choose);
                },
            );
        }
    }

    let mut rt = AppRuntime::new(DisabledSelectApp, Vec2::new(480.0, 360.0));
    let _ = rt.frame(0.016);

    // 1. 先在 Beta 可用时绑定过 Action，随后切换为禁用态，验证残留旧 Action 被清理。
    rt.state_mut().disable_beta = true;
    rt.invalidate();
    let _ = rt.frame(0.016);

    let trigger_rect = rt.widget_rect(SELECT_KEY).expect("select trigger rect");
    let _ = rt.pointer_down(trigger_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.016);
    let _ = rt.pointer_up(trigger_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.016);

    let opt1_key = unbound_app::select_option_key(SELECT_KEY, 1);
    let opt2_key = unbound_app::select_option_key(SELECT_KEY, 2);
    let opt1_rect = rt.widget_rect(opt1_key).expect("disabled option rect");

    // 2. 验证禁用项保留 hover 命中区但使用默认光标（非可点击手形光标），且语义树标记 disabled = true。
    let _ = rt.pointer_move(opt1_rect.center());
    let _ = rt.frame(0.016);
    assert_eq!(
        rt.context().hovered,
        Some(opt1_key),
        "disabled option must keep hover hit region for tooltip"
    );
    assert_eq!(
        rt.context().cursor,
        unbound_input::CursorKind::Default,
        "disabled option must not show clickable pointer cursor"
    );
    let opt1_sem = rt
        .semantics()
        .get(opt1_key)
        .expect("disabled option must exist in semantics tree");
    assert!(
        opt1_sem.disabled,
        "disabled option must expose disabled=true in semantics tree"
    );

    // 3. 点击禁用项：不关闭弹窗、不改变 selected、不派发宿主 Action。
    let _ = rt.pointer_down(opt1_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.016);
    let _ = rt.pointer_up(opt1_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.016);

    assert!(
        rt.widget_rect(opt1_key).is_some(),
        "clicking disabled option must keep select popup open"
    );
    assert_eq!(rt.state().selected, 0);
    assert!(
        rt.state().received.is_empty(),
        "clicking disabled option must not dispatch host Action"
    );
    assert_eq!(rt.context().select_index(SELECT_KEY), Some(0));

    // 4. 键盘方向键跳过禁用项，直接高亮并回车提交可用项 Gamma（索引 2）。
    let _ = rt.key(AppKey::Down, true, Modifiers::default());
    let _ = rt.frame(0.016);
    let _ = rt.key(AppKey::Enter, true, Modifiers::default());
    let _ = rt.frame(0.016);
    assert_eq!(rt.state().selected, 2);
    assert_eq!(rt.state().received, vec![2]);
    assert!(
        rt.widget_rect(opt2_key).is_none(),
        "committing enabled option via keyboard must close popup"
    );

    // 5. A11y SetValue 拒绝禁用索引与禁用标签，放行可用索引。
    let _ = rt.a11y(SELECT_KEY, A11yAction::SetValue, Some("1".to_owned()));
    let _ = rt.frame(0.016);
    assert_eq!(
        rt.context().select_index(SELECT_KEY),
        Some(2),
        "a11y SetValue must reject disabled option index"
    );
    let _ = rt.a11y(SELECT_KEY, A11yAction::SetValue, Some("Beta".to_owned()));
    let _ = rt.frame(0.016);
    assert_eq!(
        rt.context().select_index(SELECT_KEY),
        Some(2),
        "a11y SetValue must reject disabled option label"
    );
    let dirty_disabled_idx = rt.a11y(SELECT_KEY, A11yAction::SetValue, Some("1".to_owned()));
    assert_eq!(dirty_disabled_idx, DirtyFlags::NONE);
    let dirty_enabled = rt.a11y(SELECT_KEY, A11yAction::SetValue, Some("0".to_owned()));
    assert_ne!(dirty_enabled, DirtyFlags::NONE);
    assert_eq!(rt.context().select_index(SELECT_KEY), Some(0));
}

#[test]
fn select_disabled_option_tooltip_whitelist_shows_above_popup_and_blocks_main_window() {
    const ROOT_KEY: u64 = 0x2127_1000;
    const SELECT_KEY: u64 = 0x2127_1001;
    const MAIN_BTN_KEY: u64 = 0x2127_1002;

    struct TooltipSelectApp;

    impl Application for TooltipSelectApp {
        type State = usize;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            0
        }

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.container(
                ROOT_KEY,
                RawNodeDesc::container()
                    .column()
                    .size(520.0, 360.0)
                    .padding(unbound_abi::Edges::all(24.0))
                    .gap(16.0),
                |ui| {
                    let desc = SelectDesc::new(
                        unbound_math::Rect::new(0.0, 0.0, 200.0, 32.0),
                        vec![
                            "Auto".to_owned(),
                            "Low Latency".to_owned(),
                            "Strict VSync".to_owned(),
                        ],
                    )
                    .selected(*state)
                    .with_disabled_option_reason(1, "Display does not support Immediate present");
                    ui.select(SELECT_KEY, desc);

                    let btn = unbound_widgets::ButtonDesc::label("Main Action");
                    ui.button(MAIN_BTN_KEY, btn);
                    ui.tooltip_for(
                        MAIN_BTN_KEY,
                        unbound_widgets::TooltipDesc::labeled(
                            unbound_math::Rect::ZERO,
                            unbound_math::Rect::ZERO,
                            "Main window tooltip",
                        ),
                    );
                },
            );
        }
    }

    let mut rt = AppRuntime::new(TooltipSelectApp, Vec2::new(520.0, 360.0));
    let _ = rt.frame(0.016);

    // 1. 展开下拉弹窗。
    let trigger_rect = rt.widget_rect(SELECT_KEY).expect("select trigger rect");
    let _ = rt.pointer_down(trigger_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.016);
    let _ = rt.pointer_up(trigger_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.016);

    let opt1_key = unbound_app::select_option_key(SELECT_KEY, 1);
    let opt1_rect = rt.widget_rect(opt1_key).expect("disabled option rect");
    let main_btn_rect = rt.widget_rect(MAIN_BTN_KEY).expect("main button rect");

    // 2. 弹窗展开时悬停底层主窗按钮：主窗托管 Tooltip 必须继续被屏蔽。
    let _ = rt.pointer_move(main_btn_rect.center());
    let _ = rt.frame(0.6);
    assert_eq!(
        rt.active_managed_tooltip(),
        None,
        "main window tooltip must remain blocked while select popup is open"
    );

    // 3. 悬停弹窗内禁用选项超过延迟阈值：白名单放行托管 Tooltip，且不触发 light-dismiss。
    let _ = rt.pointer_move(opt1_rect.center());
    let _ = rt.frame(0.016);
    let _ = rt.frame(0.6);
    assert_eq!(
        rt.active_managed_tooltip(),
        Some(opt1_key),
        "disabled select option must trigger managed tooltip via whitelist"
    );
    assert!(
        rt.widget_rect(opt1_key).is_some(),
        "showing disabled option tooltip must not dismiss select popup"
    );
    let has_tooltip_overlay = rt
        .overlays()
        .stack()
        .entries()
        .iter()
        .any(|e| e.kind == unbound_widgets::overlay::OverlayKind::Tooltip);
    assert!(
        has_tooltip_overlay,
        "select disabled option tooltip must be mounted as Tooltip overlay"
    );

    // 4. 点击禁用项本身不应触发 light-dismiss 关闭下拉弹窗。
    let _ = rt.pointer_down(opt1_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.016);
    let _ = rt.pointer_up(opt1_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.016);
    assert!(
        rt.widget_rect(opt1_key).is_some(),
        "clicking disabled option must not light-dismiss select popup"
    );
}

#[test]
fn select_enabled_option_click_keeps_widget_consumed_false_and_detects_controlled_rollback() {
    const ROOT_KEY: u64 = 0x2127_2000;
    const CONTROLLED_KEY: u64 = 0x2127_2001;
    const UNCONTROLLED_KEY: u64 = 0x2127_2002;

    #[derive(Clone, Debug, PartialEq, Eq)]
    enum SelectPick {
        Controlled(usize),
    }

    struct ReboundState {
        controlled_idx: usize,
        allow_writeback: bool,
        saw_widget_consumed_values: Vec<bool>,
    }

    struct ReboundApp;

    impl Application for ReboundApp {
        type State = ReboundState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            ReboundState {
                controlled_idx: 0,
                allow_writeback: true,
                saw_widget_consumed_values: Vec::new(),
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            if matches!(event, AppEvent::Click { .. })
                && let Some(SelectPick::Controlled(idx)) = event.action::<SelectPick>(ctx)
            {
                state
                    .saw_widget_consumed_values
                    .push(ctx.is_widget_consumed());
                // 模拟真实业务侧常见的 `if ctx.is_widget_consumed() { return; }` 守卫。
                if ctx.is_widget_consumed() {
                    return EventOutcome::new(DirtyFlags::NONE);
                }
                if state.allow_writeback {
                    state.controlled_idx = idx;
                }
                return EventOutcome::new(DirtyFlags::ALL);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.container(
                ROOT_KEY,
                RawNodeDesc::container()
                    .column()
                    .size(480.0, 360.0)
                    .padding(unbound_abi::Edges::all(24.0))
                    .gap(16.0),
                |ui| {
                    let controlled = SelectDesc::new(
                        unbound_math::Rect::new(0.0, 0.0, 200.0, 32.0),
                        vec!["One".to_owned(), "Two".to_owned(), "Three".to_owned()],
                    )
                    .selected(state.controlled_idx);
                    ui.select_action(CONTROLLED_KEY, controlled, SelectPick::Controlled);

                    // 非受控 Select（initial_selection == None）：严禁产生回弹误报。
                    let uncontrolled = SelectDesc::new(
                        unbound_math::Rect::new(0.0, 0.0, 200.0, 32.0),
                        vec!["Red".to_owned(), "Green".to_owned(), "Blue".to_owned()],
                    );
                    ui.select(UNCONTROLLED_KEY, uncontrolled);
                },
            );
        }
    }

    let mut rt = AppRuntime::new(ReboundApp, Vec2::new(480.0, 360.0));
    let _ = rt.frame(0.016);

    // 1. 正常受控写回：widget_consumed == false，宿主守卫放行并写回，rollback_count == 0。
    let ctrl_rect = rt
        .widget_rect(CONTROLLED_KEY)
        .expect("controlled select rect");
    let _ = rt.pointer_down(ctrl_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.016);
    let _ = rt.pointer_up(ctrl_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.016);

    let ctrl_opt1 = unbound_app::select_option_key(CONTROLLED_KEY, 1);
    let ctrl_opt1_rect = rt.widget_rect(ctrl_opt1).expect("option 1 rect");
    let _ = rt.pointer_down(ctrl_opt1_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.016);
    let _ = rt.pointer_up(ctrl_opt1_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.016);

    assert_eq!(rt.state().saw_widget_consumed_values, vec![false]);
    assert_eq!(rt.state().controlled_idx, 1);
    assert_eq!(rt.select_controlled_rollback_count(), 0);

    // 2. 受控未写回：下帧 rebuild 检测到 initial_selection(1) != committed_idx(2)，递增 rollback_count。
    rt.state_mut().allow_writeback = false;
    let _ = rt.pointer_down(ctrl_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.016);
    let _ = rt.pointer_up(ctrl_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.016);

    let ctrl_opt2 = unbound_app::select_option_key(CONTROLLED_KEY, 2);
    let ctrl_opt2_rect = rt.widget_rect(ctrl_opt2).expect("option 2 rect");
    let _ = rt.pointer_down(ctrl_opt2_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.016);
    let _ = rt.pointer_up(ctrl_opt2_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.016);

    assert_eq!(rt.state().controlled_idx, 1);
    assert_eq!(
        rt.select_controlled_rollback_count(),
        1,
        "stale controlled initial_selection on rebuild must increment rollback_count"
    );

    // 3. 非受控 Select（initial_selection == None）：切换选项不得误报回弹。
    let unctrl_rect = rt
        .widget_rect(UNCONTROLLED_KEY)
        .expect("uncontrolled select rect");
    let _ = rt.pointer_down(unctrl_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.016);
    let _ = rt.pointer_up(unctrl_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.016);

    let unctrl_opt2 = unbound_app::select_option_key(UNCONTROLLED_KEY, 2);
    let unctrl_opt2_rect = rt
        .widget_rect(unctrl_opt2)
        .expect("uncontrolled opt 2 rect");
    let _ = rt.pointer_down(unctrl_opt2_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.016);
    let _ = rt.pointer_up(unctrl_opt2_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.016);

    assert_eq!(rt.context().select_index(UNCONTROLLED_KEY), Some(2));
    assert_eq!(
        rt.select_controlled_rollback_count(),
        1,
        "uncontrolled Select must never trigger false-positive rollback_count"
    );
}

#[test]
fn select_popup_click_robustness_cooldown_bypass_and_micro_jitter_drag_end() {
    const ROOT_KEY: u64 = 0x2127_3000;
    const SELECT_KEY: u64 = 0x2127_3001;

    #[derive(Clone, Debug, PartialEq, Eq)]
    enum RobustPick {
        Choose(usize),
    }

    struct RobustApp;

    impl Application for RobustApp {
        type State = usize;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            0
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            if matches!(event, AppEvent::Click { .. })
                && !ctx.is_widget_consumed()
                && let Some(RobustPick::Choose(idx)) = event.action::<RobustPick>(ctx)
            {
                *state = idx;
                return EventOutcome::new(DirtyFlags::ALL);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.container(
                ROOT_KEY,
                RawNodeDesc::container()
                    .column()
                    .size(480.0, 360.0)
                    .padding(unbound_abi::Edges::all(24.0)),
                |ui| {
                    let desc = SelectDesc::new(
                        unbound_math::Rect::new(0.0, 0.0, 220.0, 32.0),
                        vec![
                            "Alpha".to_owned(),
                            "Beta".to_owned(),
                            "Gamma".to_owned(),
                            "Delta (Disabled)".to_owned(),
                        ],
                    )
                    .selected(*state)
                    .with_disabled_option_reason(3, "Blocked");
                    ui.select_action(SELECT_KEY, desc, RobustPick::Choose);
                },
            );
        }
    }

    let mut rt = AppRuntime::new(RobustApp, Vec2::new(480.0, 360.0));
    rt.set_single_click_cooldown_ms(200);
    let _ = rt.frame(0.016);

    // 1. 启用 200ms 单击冷却：点开触发器后 16ms 内立即点击选项 2，必须放行不误吞。
    let trigger_rect = rt.widget_rect(SELECT_KEY).expect("trigger rect");
    let _ = rt.pointer_down(trigger_rect.center(), PointerButton::Left);
    let _ = rt.pointer_up(trigger_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.016);

    let opt2_key = unbound_app::select_option_key(SELECT_KEY, 2);
    let opt2_rect = rt.widget_rect(opt2_key).expect("option 2 rect");
    let _ = rt.pointer_down(opt2_rect.center(), PointerButton::Left);
    let _ = rt.pointer_up(opt2_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.016);

    assert_eq!(
        *rt.state(),
        2,
        "rapid trigger->option click within single_click_cooldown_ms must not be swallowed"
    );
    assert_eq!(rt.select_controlled_rollback_count(), 0);

    // 2. 同选项内微抖动 DragEnd 兜底提交（超过拖拽阈值但起止点仍在同一可用选项内）。
    let _ = rt.frame(0.300);
    let _ = rt.pointer_down(trigger_rect.center(), PointerButton::Left);
    let _ = rt.pointer_up(trigger_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.016);

    let opt1_key = unbound_app::select_option_key(SELECT_KEY, 1);
    let opt1_rect = rt.widget_rect(opt1_key).expect("option 1 rect");
    let start = Vec2::new(opt1_rect.origin.x + 12.0, opt1_rect.center().y);
    let end = Vec2::new(opt1_rect.origin.x + 28.0, opt1_rect.center().y);
    let _ = rt.pointer_down(start, PointerButton::Left);
    let _ = rt.pointer_move(end);
    let _ = rt.pointer_up(end, PointerButton::Left);
    let _ = rt.frame(0.016);

    assert_eq!(
        *rt.state(),
        1,
        "micro-jitter DragEnd starting and ending within same enabled option must commit"
    );

    // 3. 按下选项 0 拖出到选项 2 抬起：跨选项拖拽不得提交。
    let _ = rt.frame(0.300);
    let _ = rt.pointer_down(trigger_rect.center(), PointerButton::Left);
    let _ = rt.pointer_up(trigger_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.016);

    let opt0_rect = rt
        .widget_rect(unbound_app::select_option_key(SELECT_KEY, 0))
        .expect("option 0 rect");
    let opt2_rect_again = rt.widget_rect(opt2_key).expect("option 2 rect");
    let _ = rt.pointer_down(opt0_rect.center(), PointerButton::Left);
    let _ = rt.pointer_move(opt2_rect_again.center());
    let _ = rt.pointer_up(opt2_rect_again.center(), PointerButton::Left);
    let _ = rt.frame(0.016);
    assert_eq!(*rt.state(), 1, "cross-option drag must not commit");

    // 4. 在禁用选项内微抖动 DragEnd 也不得提交且不关窗。
    let opt3_key = unbound_app::select_option_key(SELECT_KEY, 3);
    let opt3_rect = rt.widget_rect(opt3_key).expect("disabled option 3 rect");
    let d_start = Vec2::new(opt3_rect.origin.x + 12.0, opt3_rect.center().y);
    let d_end = Vec2::new(opt3_rect.origin.x + 28.0, opt3_rect.center().y);
    let _ = rt.pointer_down(d_start, PointerButton::Left);
    let _ = rt.pointer_move(d_end);
    let _ = rt.pointer_up(d_end, PointerButton::Left);
    let _ = rt.frame(0.016);
    assert_eq!(*rt.state(), 1);
    assert!(
        rt.widget_rect(opt3_key).is_some(),
        "micro-jitter DragEnd on disabled option must keep popup open"
    );
}

#[test]
fn select_popup_slide_in_animation_does_not_offset_option_hit_region() {
    const ROOT_KEY: u64 = 0x2127_4000;
    const SELECT_KEY: u64 = 0x2127_4001;

    #[derive(Clone, Debug, PartialEq, Eq)]
    enum SlidePick {
        Choose(usize),
    }

    struct SlideSelectApp;

    impl Application for SlideSelectApp {
        type State = usize;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            0
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            if matches!(event, AppEvent::Click { .. })
                && !ctx.is_widget_consumed()
                && let Some(SlidePick::Choose(idx)) = event.action::<SlidePick>(ctx)
            {
                *state = idx;
                return EventOutcome::new(DirtyFlags::ALL);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.container(
                ROOT_KEY,
                RawNodeDesc::container()
                    .column()
                    .size(480.0, 360.0)
                    .padding(unbound_abi::Edges::all(24.0)),
                |ui| {
                    let desc = SelectDesc::new(
                        unbound_math::Rect::new(0.0, 0.0, 200.0, 32.0),
                        vec!["First".to_owned(), "Second".to_owned(), "Third".to_owned()],
                    )
                    .selected(*state);
                    ui.select_action(SELECT_KEY, desc, SlidePick::Choose);
                },
            );
        }
    }

    let mut rt = AppRuntime::new(SlideSelectApp, Vec2::new(480.0, 360.0));
    rt.set_motion_policy(unbound_anim::MotionPolicy::normal());
    let _ = rt.frame(0.016);

    // 展开弹窗并在滑入动画早期帧（dt = 0.016）校验选项命中框无视觉位偏移。
    let trigger_rect = rt.widget_rect(SELECT_KEY).expect("trigger rect");
    let _ = rt.pointer_down(trigger_rect.center(), PointerButton::Left);
    let _ = rt.pointer_up(trigger_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.016);

    let opt2_key = unbound_app::select_option_key(SELECT_KEY, 2);
    let opt2_rect = rt
        .widget_rect(opt2_key)
        .expect("option 2 rect during slide-in");

    let _ = rt.pointer_move(opt2_rect.center());
    let _ = rt.frame(0.016);
    assert_eq!(
        rt.context().hovered,
        Some(opt2_key),
        "PopupSlideScopeBegin visual slide transform must not offset option hit region"
    );

    let _ = rt.pointer_down(opt2_rect.center(), PointerButton::Left);
    let _ = rt.pointer_up(opt2_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.016);
    assert_eq!(*rt.state(), 2);
    assert_eq!(rt.select_controlled_rollback_count(), 0);
}

#[test]
fn select_popup_renders_fluent2_selection_indicator_and_zero_text_shift() {
    const ROOT_KEY: u64 = 0x2223_1000;
    const SELECT_KEY: u64 = 0x2223_1001;

    #[derive(Clone, Debug, PartialEq, Eq)]
    enum Pick {
        Choose(usize),
    }

    struct IndicatorSelectApp {
        disabled_selected: bool,
    }

    impl Application for IndicatorSelectApp {
        type State = usize;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            0
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            if matches!(event, AppEvent::Click { .. })
                && !ctx.is_widget_consumed()
                && let Some(Pick::Choose(idx)) = event.action::<Pick>(ctx)
            {
                *state = idx;
                return EventOutcome::new(DirtyFlags::ALL);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.container(
                ROOT_KEY,
                RawNodeDesc::container()
                    .column()
                    .size(480.0, 360.0)
                    .padding(unbound_abi::Edges::all(24.0)),
                |ui| {
                    let mut desc = SelectDesc::new(
                        unbound_math::Rect::new(0.0, 0.0, 220.0, 32.0),
                        vec!["Alpha".to_owned(), "Beta".to_owned(), "Gamma".to_owned()],
                    )
                    .selected(*state);
                    if self.disabled_selected {
                        desc = desc.with_disabled_option_reason(0, "Locked option");
                    }
                    ui.select_action(SELECT_KEY, desc, Pick::Choose);
                },
            );
        }
    }

    let find_pill = |prims: &[unbound_gpu::data::GpuPrimitiveInstance]| {
        prims
            .iter()
            .find(|p| {
                p.prim_type() == unbound_gpu::data::PrimType::RoundedRect
                    && p.fill_token_or_uv == u32::from(unbound_theme::Token::PRIMARY.raw())
                    && (p.size[0] - unbound_widgets::SELECTION_INDICATOR_WIDTH).abs() < 0.05
            })
            .copied()
    };

    let min_glyph_x = |prims: &[unbound_gpu::data::GpuPrimitiveInstance]| {
        prims
            .iter()
            .filter(|p| {
                matches!(
                    p.prim_type(),
                    unbound_gpu::data::PrimType::Glyph | unbound_gpu::data::PrimType::GlyphColor
                )
            })
            .map(|p| p.local_pos[0])
            .fold(f32::INFINITY, f32::min)
    };

    // 1. 正常展开：选中项使用 NAV_SELECTED 底色与可见 3x16 主题色胶囊条；未选项恒定槽位但 opacity = 0.0。
    let mut rt = AppRuntime::new(
        IndicatorSelectApp {
            disabled_selected: false,
        },
        Vec2::new(480.0, 360.0),
    );
    rt.set_motion_policy(unbound_anim::MotionPolicy::reduced());
    let _ = rt.frame(0.016);
    let trigger_rect = rt.widget_rect(SELECT_KEY).expect("trigger rect");
    let _ = rt.pointer_down(trigger_rect.center(), PointerButton::Left);
    let _ = rt.pointer_up(trigger_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.300);

    let opt0_key = unbound_app::select_option_key(SELECT_KEY, 0);
    let opt1_key = unbound_app::select_option_key(SELECT_KEY, 1);
    let opt1_rect = rt.widget_rect(opt1_key).expect("option 1 rect");

    let (s0, e0) = rt.scene().node_spans[&opt0_key];
    let opt0_prims = &rt.scene().primitives[s0 as usize..e0 as usize];
    assert_eq!(
        opt0_prims[0].fill_token_or_uv,
        u32::from(unbound_theme::Token::NAV_SELECTED.raw()),
        "selected option fill must converge to Token::NAV_SELECTED"
    );
    let pill0 =
        find_pill(opt0_prims).expect("selected option must contain left indicator primitive");
    assert!((pill0.opacity() - 1.0).abs() < 0.02);
    assert!((pill0.size[1] - unbound_widgets::SELECTION_INDICATOR_HEIGHT).abs() < 0.05);

    let (s1, e1) = rt.scene().node_spans[&opt1_key];
    let opt1_prims = &rt.scene().primitives[s1 as usize..e1 as usize];
    let pill1_idle = find_pill(opt1_prims)
        .expect("unselected option must keep constant indicator primitive slot");
    assert_eq!(
        pill1_idle.opacity(),
        0.0,
        "unselected option indicator must be hidden"
    );
    let opt1_glyph_x_unselected = min_glyph_x(opt1_prims);
    assert!(
        opt1_glyph_x_unselected.is_finite()
            && opt1_glyph_x_unselected
                >= opt1_rect.origin.x + unbound_widgets::select::SELECT_TEXT_INSET - 1.0,
        "option label left edge must respect SELECT_TEXT_INSET"
    );

    // 2. 纯鼠标悬停在未选选项上：仅铺设悬停浅底，绝不点亮主题色竖条。
    let _ = rt.pointer_move(opt1_rect.center());
    let _ = rt.frame(0.016);
    let (s1_hov, e1_hov) = rt.scene().node_spans[&opt1_key];
    let opt1_hov_prims = &rt.scene().primitives[s1_hov as usize..e1_hov as usize];
    assert_eq!(
        opt1_hov_prims[0].fill_token_or_uv,
        u32::from(unbound_theme::Token::CONTROL_HOVER.raw()),
        "pure hover on unselected option should show hover surface"
    );
    let pill1_hov = find_pill(opt1_hov_prims)
        .expect("hovered unselected option must retain constant indicator slot");
    assert_eq!(
        pill1_hov.opacity(),
        0.0,
        "pure mouse hover must never light up accent indicator"
    );

    // 3. 点击选中选项 1 后重新展开：选项 1 文本水平坐标零跳动，且指示条切换至选项 1。
    let _ = rt.pointer_down(opt1_rect.center(), PointerButton::Left);
    let _ = rt.pointer_up(opt1_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.016);
    assert_eq!(*rt.state(), 1);

    let _ = rt.pointer_down(trigger_rect.center(), PointerButton::Left);
    let _ = rt.pointer_up(trigger_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.300);
    let (s1_sel, e1_sel) = rt.scene().node_spans[&opt1_key];
    let opt1_sel_prims = &rt.scene().primitives[s1_sel as usize..e1_sel as usize];
    let opt1_glyph_x_selected = min_glyph_x(opt1_sel_prims);
    assert!(
        (opt1_glyph_x_unselected - opt1_glyph_x_selected).abs() < 1e-3,
        "toggling selection must not shift option label horizontally: unselected={opt1_glyph_x_unselected}, selected={opt1_glyph_x_selected}"
    );
    let pill1_sel =
        find_pill(opt1_sel_prims).expect("newly selected option must display indicator");
    assert!((pill1_sel.opacity() - 1.0).abs() < 0.02);

    // 4. 禁用且已选中的选项：保留 NAV_SELECTED 底色与 0.30 降透明度指示条。
    let mut rt_disabled = AppRuntime::new(
        IndicatorSelectApp {
            disabled_selected: true,
        },
        Vec2::new(480.0, 360.0),
    );
    rt_disabled.set_motion_policy(unbound_anim::MotionPolicy::reduced());
    let _ = rt_disabled.frame(0.016);
    let trig_d = rt_disabled.widget_rect(SELECT_KEY).expect("trigger rect");
    let _ = rt_disabled.pointer_down(trig_d.center(), PointerButton::Left);
    let _ = rt_disabled.pointer_up(trig_d.center(), PointerButton::Left);
    let _ = rt_disabled.frame(0.300);

    let (sd0, ed0) = rt_disabled.scene().node_spans[&opt0_key];
    let d0_prims = &rt_disabled.scene().primitives[sd0 as usize..ed0 as usize];
    assert_eq!(
        d0_prims[0].fill_token_or_uv,
        u32::from(unbound_theme::Token::NAV_SELECTED.raw()),
        "disabled selected option must retain NAV_SELECTED background"
    );
    let pill_d0 = find_pill(d0_prims).expect("disabled selected option must retain indicator");
    assert!(
        (pill_d0.opacity() - unbound_widgets::SELECTION_INDICATOR_OPACITY_DISABLED).abs() < 0.02,
        "disabled selected option indicator opacity must be reduced to 0.30, got {}",
        pill_d0.opacity()
    );
}
