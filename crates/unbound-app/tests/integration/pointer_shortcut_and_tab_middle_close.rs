//! L2 无头端到端回归测试（#1671 / 父 Spec #1669）：
//! 1. 水平 `TabsDesc` 与垂直 `WorkspaceWindowShell` 标签栏中键关闭单一所有权、防按下关闭、防拖拽误关、防自动滚动激活及改键/解绑；
//! 2. 光标位于界面元素上方时的鼠标/滚轮快捷键与 `FocusScope` 作用域上下文及命中即停止传播；
//! 3. 常规挂载控件（Checkbox / Switch / Slider）非左键按下/释放默认隔离零误触发；
//! 4. 键盘连发路由至 `Repeat`（保护 `Press`/`Hold` 并驱动 `PressRepeat`）、`pointer_move` 驱动 `Drag`、失焦 `clear_transient()` 防幽灵 `Hold`、`HotkeyInput` 鼠轮录制及 `WorkspaceWindowShell` 右键菜单单入口。

use std::cell::RefCell;

use unbound_abi::{Dim, NodeFlags, RawNodeDesc};
use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome, FocusScope,
    Modifiers, ScopeId, ViewBuilder, WorkspaceContentRenderContext, WorkspaceDelegate,
    WorkspaceShellConfig, WorkspaceTabMeta, WorkspaceWindowShell,
};
use unbound_input::{
    CommandId, CommandMeta, DefaultBinding, DragDirection, InputChord, InputKey, InputSequence,
    MouseButton, PointerButton, TriggerPhase, WheelDirection, builtin_commands,
};
use unbound_math::{Rect, Vec2};
use unbound_widgets::{
    CheckState, CheckboxDesc, HotkeyInputDesc, HotkeyInputState, SliderDesc, SwitchDesc, TabItem,
    TabViewStyle, TabWidthMode, TabsDesc, tab_item_node, workspace_tab_card_node,
};
use unbound_workspace::{ContentId, WindowId as WorkspaceWindowId, Workspace, WorkspacePolicy};

// ============================================================================
// 1. 水平 TabsDesc 中键关闭、防拖拽误关、防自动滚动、改键与解绑
// ============================================================================

const H_TABS_KEY: u64 = 9100;
const H_SCROLL_KEY: u64 = 9101;
const H_SPACER_KEY: u64 = 9102;

struct HorizontalTabsApp {
    desc: TabsDesc,
    close_target_cmds: Vec<(Option<u64>, TriggerPhase)>,
    middle_pointer_downs: usize,
    middle_pointer_ups: usize,
}

impl Application for HorizontalTabsApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) {}

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        // 将标签栏放入纵向溢出的可滚动容器内，用于同时校验按下可关闭标签时抑制中键自动滚动。
        ui.scroll_view(H_SCROLL_KEY, true, |sv| {
            sv.tabs(H_TABS_KEY, self.desc.clone());
            sv.container(
                H_SPACER_KEY,
                RawNodeDesc::container()
                    .width(Dim::px(800.0))
                    .height(Dim::px(1200.0)),
                |_| {},
            );
        });
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::Command { id, target, phase }
                if id.as_str() == builtin_commands::TAB_CLOSE_TARGET =>
            {
                self.close_target_cmds.push((target, phase));
                EventOutcome::new(DirtyFlags::PAINT)
            }
            AppEvent::PointerDown {
                button: PointerButton::Middle,
                ..
            } => {
                self.middle_pointer_downs += 1;
                EventOutcome::new(DirtyFlags::NONE)
            }
            AppEvent::PointerUp {
                button: PointerButton::Middle,
                ..
            } => {
                self.middle_pointer_ups += 1;
                EventOutcome::new(DirtyFlags::NONE)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }
}

#[test]
fn horizontal_tabs_middle_click_single_close_drag_guard_rebind_and_unbind() {
    let desc = TabsDesc::new(Rect::new(0.0, 0.0, 640.0, 40.0), &[])
        .with_items(vec![
            TabItem::new(201, "Alpha"),
            TabItem::new(202, "Beta"),
            TabItem::new(203, "Gamma"),
            TabItem::new(204, "Pinned").pinned(),
        ])
        .with_style(TabViewStyle::ShellChrome)
        .with_width_mode(TabWidthMode::adaptive_default());

    let app = HorizontalTabsApp {
        desc: desc.clone(),
        close_target_cmds: Vec::new(),
        middle_pointer_downs: 0,
        middle_pointer_ups: 0,
    };
    let mut rt = AppRuntime::new(app, Vec2::new(800.0, 200.0));
    rt.register_builtin_commands();
    let _ = rt.frame(0.0);

    let Some(rect) = rt.widget_rect(H_TABS_KEY) else {
        panic!("tabs widget rect must exist");
    };
    let mut laid = desc.clone();
    laid.rect = rect;
    let tab1_center = laid.label_rect(1, 0.0).center();
    let tab2_center = laid.label_rect(2, 0.0).center();
    let tab3_pinned = laid.label_rect(3, 0.0).center();

    // 1. 中键按下可关闭标签 1：绝不在 Down 关闭，且不启动中键自动滚动。
    rt.pointer_move(tab1_center);
    rt.pointer_down(tab1_center, PointerButton::Middle);
    assert!(rt.app().close_target_cmds.is_empty());
    assert!(!rt.is_auto_scrolling());

    // 2. 原地松手：发出唯一一次 TAB_CLOSE_TARGET，不走旧 take_tab_close_request，且不透传 PointerUp。
    let ups_before = rt.app().middle_pointer_ups;
    rt.pointer_up(tab1_center, PointerButton::Middle);
    assert_eq!(
        rt.app().close_target_cmds,
        vec![(Some(tab_item_node(H_TABS_KEY, 1)), TriggerPhase::Click)]
    );
    assert_eq!(rt.context().take_tab_close_request(H_TABS_KEY), None);
    assert_eq!(rt.app().middle_pointer_ups, ups_before);

    // 3. 中键按下标签 1 后拖到标签 2 松手：不得关闭任何标签。
    rt.pointer_move(tab1_center);
    rt.pointer_down(tab1_center, PointerButton::Middle);
    rt.pointer_move(tab2_center);
    rt.pointer_up(tab2_center, PointerButton::Middle);
    assert_eq!(rt.app().close_target_cmds.len(), 1);

    // 4. 中键按下标签 1 后拖出超过 click_slop 再拖回标签 1 松手：不得误关。
    let far_away = Vec2::new(tab1_center.x, tab1_center.y + 80.0);
    rt.pointer_move(tab1_center);
    rt.pointer_down(tab1_center, PointerButton::Middle);
    rt.pointer_move(far_away);
    rt.pointer_move(tab1_center);
    rt.pointer_up(tab1_center, PointerButton::Middle);
    assert_eq!(rt.app().close_target_cmds.len(), 1);

    // 5. 中键点击固定标签 3：不触发关闭。
    rt.pointer_move(tab3_pinned);
    rt.pointer_down(tab3_pinned, PointerButton::Middle);
    rt.pointer_up(tab3_pinned, PointerButton::Middle);
    assert_eq!(rt.app().close_target_cmds.len(), 1);

    // 6. 改键为 Ctrl+Middle Click：裸中键失效，Ctrl+Middle 生效。
    let ctrl_middle = InputChord::mouse(MouseButton::Middle).with_ctrl();
    let ok = rt.apply_keymap_override(
        CommandId::new(builtin_commands::TAB_CLOSE_TARGET),
        InputSequence::single(ctrl_middle),
        TriggerPhase::Click,
        None,
    );
    assert!(ok);
    rt.pointer_move(tab2_center);
    rt.pointer_down(tab2_center, PointerButton::Middle);
    rt.pointer_up(tab2_center, PointerButton::Middle);
    assert_eq!(rt.app().close_target_cmds.len(), 1);

    rt.set_modifiers(Modifiers {
        ctrl: true,
        ..Default::default()
    });
    rt.pointer_down(tab2_center, PointerButton::Middle);
    rt.pointer_up(tab2_center, PointerButton::Middle);
    rt.set_modifiers(Modifiers::default());
    assert_eq!(rt.app().close_target_cmds.len(), 2);
    assert_eq!(
        rt.app().close_target_cmds[1],
        (Some(tab_item_node(H_TABS_KEY, 2)), TriggerPhase::Click)
    );

    // 7. 解绑 TAB_CLOSE_TARGET 后：Ctrl+Middle 与裸中键均不再触发。
    let mut overrides = rt.keymap_overrides().clone();
    overrides.unbind(CommandId::new(builtin_commands::TAB_CLOSE_TARGET));
    rt.set_keymap_overrides(overrides);
    rt.set_modifiers(Modifiers {
        ctrl: true,
        ..Default::default()
    });
    rt.pointer_down(tab2_center, PointerButton::Middle);
    rt.pointer_up(tab2_center, PointerButton::Middle);
    rt.set_modifiers(Modifiers::default());
    rt.pointer_down(tab2_center, PointerButton::Middle);
    rt.pointer_up(tab2_center, PointerButton::Middle);
    assert_eq!(rt.app().close_target_cmds.len(), 2);
}

// ============================================================================
// 2. 垂直 WorkspaceWindowShell 标签栏中键关闭与右键菜单单入口
// ============================================================================

struct VerticalTestDelegate {
    next_id: u64,
}

impl WorkspaceDelegate for VerticalTestDelegate {
    fn tab_meta(&self, content_id: ContentId) -> WorkspaceTabMeta {
        WorkspaceTabMeta::new(format!("Doc {}", content_id.raw()))
    }

    fn render_content(
        &mut self,
        _content_id: ContentId,
        ctx: &WorkspaceContentRenderContext,
        ui: &mut ViewBuilder<'_>,
    ) {
        let mut desc = RawNodeDesc::container()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0))
            .flags(NodeFlags::CLIP);
        desc.min_width = Dim::px(0.0);
        desc.min_height = Dim::px(0.0);
        ui.container(ctx.mount_key ^ 0x33CC, desc, |_| {});
    }

    fn create_default_content(&mut self) -> Option<ContentId> {
        self.next_id += 1;
        Some(ContentId::new(self.next_id))
    }
}

struct VerticalShellApp {
    shell: RefCell<WorkspaceWindowShell>,
    delegate: RefCell<VerticalTestDelegate>,
}

impl Application for VerticalShellApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) {}

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let mut shell = self.shell.borrow_mut();
        let mut delegate = self.delegate.borrow_mut();
        shell.render(ui, &mut *delegate);
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        let mut shell = self.shell.borrow_mut();
        let mut delegate = self.delegate.borrow_mut();
        let out = shell.handle_event(&event, ctx, &mut *delegate);
        if out.handled {
            EventOutcome::new(out.dirty).stop()
        } else {
            EventOutcome::new(out.dirty)
        }
    }
}

#[test]
fn vertical_workspace_shell_middle_click_single_close_and_right_click_context_menu_on_up() {
    let mut ws = Workspace::new(
        WorkspaceWindowId::new(1),
        true,
        ContentId::new(1),
        WorkspacePolicy {
            vertical_tabs: true,
            vertical_strip_pinned: true,
            ..WorkspacePolicy::default()
        },
    );
    let gid = ws.focused_group_id();
    let Ok(s1) = ws.add_tab(gid, ContentId::new(2), false) else {
        panic!("add_tab s1 must succeed");
    };
    let Ok(s2) = ws.add_tab(gid, ContentId::new(3), false) else {
        panic!("add_tab s2 must succeed");
    };
    let _ = ws.set_tab_pinned(gid, s2, true);

    let app = VerticalShellApp {
        shell: RefCell::new(WorkspaceWindowShell::new(
            ws,
            WorkspaceShellConfig::default(),
        )),
        delegate: RefCell::new(VerticalTestDelegate { next_id: 100 }),
    };
    let mut rt = AppRuntime::new(app, Vec2::new(1280.0, 800.0));
    rt.register_builtin_commands();
    let _ = rt.frame(0.0);

    let group_key = rt.app().shell.borrow().group_node_key(gid);
    let card1_key = workspace_tab_card_node(group_key, s1.raw());
    let card2_pinned_key = workspace_tab_card_node(group_key, s2.raw());

    let Some(card1_pos) = rt
        .router()
        .regions()
        .iter()
        .find(|r| r.node == card1_key)
        .map(|r| r.bounds.center())
    else {
        panic!("vertical tab card 1 hit region must exist");
    };
    let Some(card2_pos) = rt
        .router()
        .regions()
        .iter()
        .find(|r| r.node == card2_pinned_key)
        .map(|r| r.bounds.center())
    else {
        panic!("vertical pinned tab card 2 hit region must exist");
    };

    // 1. 中键按下垂直标签 1 后拖出再拖回松手：不得关闭。
    rt.pointer_move(card1_pos);
    rt.pointer_down(card1_pos, PointerButton::Middle);
    assert_eq!(
        rt.app()
            .shell
            .borrow()
            .workspace()
            .root()
            .total_leaf_tab_count(),
        3
    );
    rt.pointer_move(Vec2::new(card1_pos.x + 120.0, card1_pos.y));
    rt.pointer_move(card1_pos);
    rt.pointer_up(card1_pos, PointerButton::Middle);
    assert_eq!(
        rt.app()
            .shell
            .borrow()
            .workspace()
            .root()
            .total_leaf_tab_count(),
        3
    );

    // 2. 中键点击固定标签 2：不得关闭。
    rt.pointer_move(card2_pos);
    rt.pointer_down(card2_pos, PointerButton::Middle);
    rt.pointer_up(card2_pos, PointerButton::Middle);
    assert_eq!(
        rt.app()
            .shell
            .borrow()
            .workspace()
            .root()
            .total_leaf_tab_count(),
        3
    );

    // 3. 中键单击可关闭垂直标签 1：按下不关，松手关闭唯一一次（总数 3 -> 2）。
    rt.pointer_move(card1_pos);
    rt.pointer_down(card1_pos, PointerButton::Middle);
    assert_eq!(
        rt.app()
            .shell
            .borrow()
            .workspace()
            .root()
            .total_leaf_tab_count(),
        3
    );
    rt.pointer_up(card1_pos, PointerButton::Middle);
    assert_eq!(
        rt.app()
            .shell
            .borrow()
            .workspace()
            .root()
            .total_leaf_tab_count(),
        2
    );

    // 4. 右键菜单单一入口：右键按下时不打开菜单，右键释放触发 ContextMenu 才打开一次。
    let _ = rt.frame(0.016);
    rt.pointer_move(card2_pos);
    rt.pointer_down(card2_pos, PointerButton::Right);
    assert!(!rt.app().shell.borrow().has_open_context_menu());
    rt.pointer_up(card2_pos, PointerButton::Right);
    assert!(rt.app().shell.borrow().has_open_context_menu());
}

// ============================================================================
// 3. 光标位于界面元素上的鼠标/滚轮快捷键、FocusScope 上下文与常规控件非左键隔离
// ============================================================================

const SCOPE_KEY: u64 = 9200;
const CHECKBOX_KEY: u64 = 9201;
const SWITCH_KEY: u64 = 9202;
const SLIDER_KEY: u64 = 9203;
const OUTSIDE_KEY: u64 = 9204;

struct WidgetsAndScopeShortcutApp {
    commands: Vec<(CommandId, TriggerPhase)>,
    pointer_downs_seen: Vec<PointerButton>,
    pointer_ups_seen: Vec<PointerButton>,
    wheels_seen: usize,
}

impl Application for WidgetsAndScopeShortcutApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) {}

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let scope_id = ScopeId::from_raw(SCOPE_KEY);
        ui.bind_scope_shortcut_context(scope_id, "EditorPanel");
        ui.column(9299, |col| {
            col.focus_scope(FocusScope::new(scope_id), |scoped| {
                scoped.checkbox(
                    CHECKBOX_KEY,
                    CheckboxDesc::new(Rect::new(20.0, 20.0, 140.0, 32.0), "Enable"),
                );
                scoped.switch(
                    SWITCH_KEY,
                    SwitchDesc::new(Rect::new(20.0, 64.0, 140.0, 32.0), "Toggle"),
                );
                scoped.slider(
                    SLIDER_KEY,
                    SliderDesc::new(Rect::new(20.0, 108.0, 200.0, 28.0), "Level", 0.25, 0.0, 1.0),
                );
            });
            col.checkbox(
                OUTSIDE_KEY,
                CheckboxDesc::new(Rect::new(20.0, 180.0, 140.0, 32.0), "Outside"),
            );
        });
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::Command { id, phase, .. } => {
                self.commands.push((id, phase));
                EventOutcome::new(DirtyFlags::PAINT)
            }
            AppEvent::PointerDown { button, .. } => {
                self.pointer_downs_seen.push(button);
                EventOutcome::new(DirtyFlags::NONE)
            }
            AppEvent::PointerUp { button, .. } => {
                self.pointer_ups_seen.push(button);
                EventOutcome::new(DirtyFlags::NONE)
            }
            AppEvent::Wheel { .. } => {
                self.wheels_seen += 1;
                EventOutcome::new(DirtyFlags::NONE)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }
}

#[test]
fn non_left_button_isolated_from_mounted_widgets_and_focus_scope_mouse_wheel_shortcuts_stop_propagation()
 {
    let app = WidgetsAndScopeShortcutApp {
        commands: Vec::new(),
        pointer_downs_seen: Vec::new(),
        pointer_ups_seen: Vec::new(),
        wheels_seen: 0,
    };
    let mut rt = AppRuntime::new(app, Vec2::new(600.0, 400.0));
    rt.register_command(
        CommandMeta::new("editor.ctrl_right", "Editor Ctrl Right", "Editor")
            .with_context("EditorPanel")
            .with_default_binding(DefaultBinding::press(
                InputChord::mouse(MouseButton::Right).with_ctrl(),
            )),
    );
    rt.register_command(
        CommandMeta::new("editor.ctrl_wheel_up", "Editor Wheel Zoom", "Editor")
            .with_context("EditorPanel")
            .with_default_binding(DefaultBinding::press(
                InputChord::wheel(WheelDirection::Up).with_ctrl(),
            )),
    );
    let _ = rt.frame(0.0);

    let Some(cb_rect) = rt.widget_rect(CHECKBOX_KEY) else {
        panic!("checkbox rect must exist");
    };
    let Some(sw_rect) = rt.widget_rect(SWITCH_KEY) else {
        panic!("switch rect must exist");
    };
    let Some(sl_rect) = rt.widget_rect(SLIDER_KEY) else {
        panic!("slider rect must exist");
    };
    let Some(out_rect) = rt.widget_rect(OUTSIDE_KEY) else {
        panic!("outside checkbox rect must exist");
    };

    // 1. 常规挂载控件在鼠标中键与右键按下/松开时零误触发左键交互。
    for btn in [PointerButton::Middle, PointerButton::Right] {
        rt.pointer_down(cb_rect.center(), btn);
        rt.pointer_up(cb_rect.center(), btn);
        rt.pointer_down(sw_rect.center(), btn);
        rt.pointer_up(sw_rect.center(), btn);
        let slider_right_pt = Vec2::new(sl_rect.max().x - 10.0, sl_rect.center().y);
        rt.pointer_down(slider_right_pt, btn);
        rt.pointer_up(slider_right_pt, btn);
    }
    let cb_state = rt
        .state_store()
        .get::<CheckState>(CHECKBOX_KEY)
        .copied()
        .unwrap_or(CheckState::Unchecked);
    assert_eq!(cb_state, CheckState::Unchecked);
    assert_eq!(rt.context().switch_value(SWITCH_KEY), Some(false));
    let slider_val = rt.context().slider_value(SLIDER_KEY).unwrap_or(-1.0);
    assert!(
        (slider_val - 0.25).abs() < 1e-4,
        "non-left click must not jump slider: {slider_val}"
    );

    // 2. 左键点击 Checkbox 仍正常翻转并把焦点放入 EditorPanel FocusScope。
    rt.pointer_down(cb_rect.center(), PointerButton::Left);
    rt.pointer_up(cb_rect.center(), PointerButton::Left);
    let cb_after_left = rt
        .state_store()
        .get::<CheckState>(CHECKBOX_KEY)
        .copied()
        .unwrap_or(CheckState::Unchecked);
    assert_eq!(cb_after_left, CheckState::Checked);

    // 3. 光标位于 Checkbox 元素上方且焦点在 EditorPanel 内：Ctrl+Right 快捷键命中并截断传播。
    let downs_before = rt.app().pointer_downs_seen.len();
    let ups_before = rt.app().pointer_ups_seen.len();
    rt.set_modifiers(Modifiers {
        ctrl: true,
        ..Default::default()
    });
    rt.pointer_down(cb_rect.center(), PointerButton::Right);
    rt.pointer_up(cb_rect.center(), PointerButton::Right);
    assert_eq!(rt.app().commands.len(), 1);
    assert_eq!(rt.app().commands[0].0.as_str(), "editor.ctrl_right");
    assert_eq!(rt.app().pointer_downs_seen.len(), downs_before);
    assert_eq!(rt.app().pointer_ups_seen.len(), ups_before);

    // 4. 光标位于 Checkbox 上方且焦点在 EditorPanel 内：Ctrl+WheelUp 命中并停止传播。
    let wheels_before = rt.app().wheels_seen;
    let (_, consumed) = rt.wheel_consumed(cb_rect.center(), Vec2::new(0.0, 1.0));
    assert!(consumed);
    assert_eq!(rt.app().commands.len(), 2);
    assert_eq!(rt.app().commands[1].0.as_str(), "editor.ctrl_wheel_up");
    assert_eq!(rt.app().wheels_seen, wheels_before);
    rt.set_modifiers(Modifiers::default());

    // 5. 焦点移出 EditorPanel（左键点击 Outside Checkbox）：FocusScope 上下文退出，Ctrl+Right 不再命中。
    rt.pointer_down(out_rect.center(), PointerButton::Left);
    rt.pointer_up(out_rect.center(), PointerButton::Left);
    rt.set_modifiers(Modifiers {
        ctrl: true,
        ..Default::default()
    });
    rt.pointer_down(cb_rect.center(), PointerButton::Right);
    rt.pointer_up(cb_rect.center(), PointerButton::Right);
    rt.set_modifiers(Modifiers::default());
    assert_eq!(rt.app().commands.len(), 2);
}

// ============================================================================
// 4. 键盘连发 Repeat、Drag、窗口失焦 clear_transient 与 HotkeyInput 鼠轮录制
// ============================================================================

const HOTKEY_KEY: u64 = 9300;

struct LifecycleAndRecordingApp {
    commands: Vec<(CommandId, TriggerPhase)>,
    pointer_ups_seen: Vec<PointerButton>,
    drag_ends_seen: Vec<PointerButton>,
    context_menus_seen: usize,
}

impl Application for LifecycleAndRecordingApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) {}

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        ui.hotkey_input(
            HOTKEY_KEY,
            HotkeyInputDesc::new(Rect::new(20.0, 20.0, 200.0, 32.0), "Ctrl+K"),
        );
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::Command { id, phase, .. } => {
                self.commands.push((id, phase));
                EventOutcome::new(DirtyFlags::PAINT)
            }
            AppEvent::PointerUp { button, .. } => {
                self.pointer_ups_seen.push(button);
                EventOutcome::new(DirtyFlags::NONE)
            }
            AppEvent::DragEnd { button, .. } => {
                self.drag_ends_seen.push(button);
                EventOutcome::new(DirtyFlags::NONE)
            }
            AppEvent::ContextMenu { .. } => {
                self.context_menus_seen += 1;
                EventOutcome::new(DirtyFlags::NONE)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }
}

#[test]
fn key_repeat_drag_blur_clear_transient_and_hotkey_input_mouse_wheel_recording() {
    let mut rt = AppRuntime::new(
        LifecycleAndRecordingApp {
            commands: Vec::new(),
            pointer_ups_seen: Vec::new(),
            drag_ends_seen: Vec::new(),
            context_menus_seen: 0,
        },
        Vec2::new(600.0, 300.0),
    );
    rt.register_command(
        CommandMeta::new("test.press_once", "Press Once", "Test").with_default_binding(
            DefaultBinding::press(InputChord::character('p').with_ctrl()),
        ),
    );
    rt.register_command(
        CommandMeta::new("test.press_repeat", "Press Repeat", "Test").with_default_binding(
            DefaultBinding::new(
                InputChord::character('r').with_ctrl(),
                TriggerPhase::PressRepeat,
            ),
        ),
    );
    rt.register_command(
        CommandMeta::new("test.hold", "Hold Action", "Test").with_default_binding(
            DefaultBinding::new(InputChord::character('h').with_ctrl(), TriggerPhase::Hold),
        ),
    );
    rt.register_command(
        CommandMeta::new("test.drag_right", "Drag Right", "Test").with_default_binding(
            DefaultBinding::new(
                InputChord::mouse(MouseButton::Right).with_alt(),
                TriggerPhase::Drag(DragDirection::Right),
            ),
        ),
    );
    rt.register_command(
        CommandMeta::new("test.hold_right", "Hold Right", "Test").with_default_binding(
            DefaultBinding::new(
                InputChord::mouse(MouseButton::Right).with_ctrl(),
                TriggerPhase::Hold,
            ),
        ),
    );
    let _ = rt.frame(0.0);

    let ctrl = Modifiers {
        ctrl: true,
        ..Default::default()
    };

    // 1. OS 键盘连发不重复触发 TriggerPhase::Press。
    rt.key_with_repeat(AppKey::Character('p'), true, ctrl, false);
    rt.key_with_repeat(AppKey::Character('p'), true, ctrl, true);
    rt.key_with_repeat(AppKey::Character('p'), true, ctrl, true);
    rt.key(AppKey::Character('p'), false, ctrl);
    let press_count = rt
        .app()
        .commands
        .iter()
        .filter(|(id, _)| id.as_str() == "test.press_once")
        .count();
    assert_eq!(press_count, 1);

    // 2. OS 键盘连发正常驱动 TriggerPhase::PressRepeat。
    rt.key_with_repeat(AppKey::Character('r'), true, ctrl, false);
    rt.key_with_repeat(AppKey::Character('r'), true, ctrl, true);
    rt.key_with_repeat(AppKey::Character('r'), true, ctrl, true);
    rt.key(AppKey::Character('r'), false, ctrl);
    let repeat_count = rt
        .app()
        .commands
        .iter()
        .filter(|(id, _)| id.as_str() == "test.press_repeat")
        .count();
    assert_eq!(repeat_count, 3);

    // 3. OS 键盘连发不重置 Hold 计时，越过阈值后稳定触发一次 Hold。
    rt.key_with_repeat(AppKey::Character('h'), true, ctrl, false);
    let _ = rt.frame(0.2);
    rt.key_with_repeat(AppKey::Character('h'), true, ctrl, true);
    let _ = rt.frame(0.2);
    rt.key_with_repeat(AppKey::Character('h'), true, ctrl, true);
    let _ = rt.frame(0.2);
    rt.key(AppKey::Character('h'), false, ctrl);
    let hold_count = rt
        .app()
        .commands
        .iter()
        .filter(|(id, phase)| id.as_str() == "test.hold" && *phase == TriggerPhase::Hold)
        .count();
    assert_eq!(hold_count, 1);

    // 4. 窗口失焦调用 clear_transient()：按住 Hold 切窗后推进时间不再产生幽灵 Hold。
    rt.key_with_repeat(AppKey::Character('h'), true, ctrl, false);
    let _ = rt.frame(0.1);
    rt.set_window_focused(false);
    let _ = rt.frame(0.6);
    rt.set_window_focused(true);
    let hold_count_after_blur = rt
        .app()
        .commands
        .iter()
        .filter(|(id, phase)| id.as_str() == "test.hold" && *phase == TriggerPhase::Hold)
        .count();
    assert_eq!(hold_count_after_blur, 1);

    // 5. 无 PointerTargetContext 表面：pointer_move 命中鼠标 Drag 后松手零透传（无 PointerUp/DragEnd/ContextMenu）。
    let ups_before_drag = rt.app().pointer_ups_seen.len();
    let drag_ends_before_drag = rt.app().drag_ends_seen.len();
    let menus_before_drag = rt.app().context_menus_seen;
    rt.set_modifiers(Modifiers {
        alt: true,
        ..Default::default()
    });
    rt.pointer_down(Vec2::new(300.0, 150.0), PointerButton::Right);
    rt.pointer_move(Vec2::new(340.0, 150.0));
    rt.pointer_up(Vec2::new(340.0, 150.0), PointerButton::Right);
    rt.set_modifiers(Modifiers::default());
    let drag_count = rt
        .app()
        .commands
        .iter()
        .filter(|(id, phase)| {
            id.as_str() == "test.drag_right" && *phase == TriggerPhase::Drag(DragDirection::Right)
        })
        .count();
    assert_eq!(drag_count, 1);
    assert_eq!(rt.app().pointer_ups_seen.len(), ups_before_drag);
    assert_eq!(rt.app().drag_ends_seen.len(), drag_ends_before_drag);
    assert_eq!(rt.app().context_menus_seen, menus_before_drag);

    // 5b. 无 PointerTargetContext 表面：Tick 命中鼠标 Hold 后松手零透传（无 PointerUp/DragEnd/ContextMenu）。
    let ups_before_hold = rt.app().pointer_ups_seen.len();
    let drag_ends_before_hold = rt.app().drag_ends_seen.len();
    let menus_before_hold = rt.app().context_menus_seen;
    rt.set_modifiers(ctrl);
    rt.pointer_down(Vec2::new(300.0, 150.0), PointerButton::Right);
    let _ = rt.tick(0.6);
    let mouse_hold_count = rt
        .app()
        .commands
        .iter()
        .filter(|(id, phase)| id.as_str() == "test.hold_right" && *phase == TriggerPhase::Hold)
        .count();
    assert_eq!(mouse_hold_count, 1);
    rt.pointer_up(Vec2::new(300.0, 150.0), PointerButton::Right);
    rt.set_modifiers(Modifiers::default());
    assert_eq!(rt.app().pointer_ups_seen.len(), ups_before_hold);
    assert_eq!(rt.app().drag_ends_seen.len(), drag_ends_before_hold);
    assert_eq!(rt.app().context_menus_seen, menus_before_hold);

    // 6. HotkeyInput 录制态支持直接录制鼠标中键与滚轮绑定。
    let Some(hk_rect) = rt.widget_rect(HOTKEY_KEY) else {
        panic!("hotkey_input rect must exist");
    };
    let hk_body = Vec2::new(hk_rect.origin.x + 24.0, hk_rect.center().y);
    rt.pointer_down(hk_body, PointerButton::Left);
    rt.pointer_up(hk_body, PointerButton::Left);
    let recording_after_click = rt
        .state_store()
        .get::<HotkeyInputState>(HOTKEY_KEY)
        .is_some_and(|st| st.recording);
    assert!(recording_after_click);

    rt.pointer_down(hk_body, PointerButton::Middle);
    rt.pointer_up(hk_body, PointerButton::Middle);
    let recorded_mouse = rt
        .state_store()
        .get::<HotkeyInputState>(HOTKEY_KEY)
        .and_then(|st| st.sequence.clone());
    assert_eq!(
        recorded_mouse,
        Some(InputSequence::single(InputChord::mouse(
            MouseButton::Middle
        )))
    );

    // 再次进入录制态并录制 Ctrl+WheelDown。
    rt.pointer_down(hk_body, PointerButton::Left);
    rt.pointer_up(hk_body, PointerButton::Left);
    rt.set_modifiers(ctrl);
    let (_, wheel_recorded) = rt.wheel_consumed(hk_body, Vec2::new(0.0, -1.0));
    rt.set_modifiers(Modifiers::default());
    assert!(wheel_recorded);
    let recorded_wheel = rt
        .state_store()
        .get::<HotkeyInputState>(HOTKEY_KEY)
        .and_then(|st| st.sequence.clone());
    assert_eq!(
        recorded_wheel,
        Some(InputSequence::single(
            InputChord::wheel(WheelDirection::Down).with_ctrl()
        ))
    );
    let wheel_key = recorded_wheel
        .and_then(|seq| seq.steps().first().copied())
        .map(|c| c.key);
    assert_eq!(wheel_key, Some(InputKey::Wheel(WheelDirection::Down)));
}
