//! L2 无头交互回归测试：命令目录、上下文栈冒泡、增量覆盖表与安全护栏（#340）。

use std::cell::RefCell;
use std::rc::Rc;

use unbound_app::prelude::*;
use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome, ImeUpdate,
    KeyScope, Modifiers, ViewBuilder,
};
use unbound_widgets::command_palette::CommandPaletteState;
use unbound_widgets::shortcut_bar::ShortcutBarDesc;
use unbound_widgets::text_input::TextInputEvent;

#[derive(Default)]
struct CommandHarnessApp {
    commands_received: Vec<(CommandId, Option<u64>, TriggerPhase)>,
    keys_received: Vec<AppKey>,
}

impl Application for CommandHarnessApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        ui.column(1, |col| {
            let scope_a = KeyScope::new("input_a");
            let scope_b = KeyScope::new("input_b");
            col.panel_card(scope_a.key("box"), 8.0, 4.0, |_| {});
            col.panel_card(scope_b.key("box"), 8.0, 4.0, |_| {});
        });
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::Command { id, target, phase } => {
                self.commands_received.push((id, target, phase));
                EventOutcome::new(DirtyFlags::PAINT)
            }
            AppEvent::Key {
                key, pressed: true, ..
            } => {
                self.keys_received.push(key);
                EventOutcome::new(DirtyFlags::NONE)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }
}

#[test]
fn multi_instance_context_stack_routes_and_guards_ime_and_text_input() {
    let mut rt = AppRuntime::new(CommandHarnessApp::default(), Vec2::new(800.0, 600.0));
    rt.register_builtin_commands();
    rt.register_command(
        CommandMeta::new("host.bare_a", "Bare A Action", "Test")
            .with_default_binding(DefaultBinding::press(InputChord::character('a'))),
    );

    let scope_a = KeyScope::new("input_a").key("box");
    let scope_b = KeyScope::new("input_b").key("box");
    assert_ne!(scope_a, scope_b);

    // 1. 多实例 TextInput 共享同一 CommandId，仅派发给当前焦点实例 scope_b
    let mut stack = ShortcutContextStack::new();
    stack.push("Window", Some(1));
    stack.push("TextInput", Some(scope_b));
    rt.set_shortcut_context_stack(stack);

    let ctrl = Modifiers {
        ctrl: true,
        ..Default::default()
    };
    rt.key(AppKey::Character('c'), true, ctrl);
    assert_eq!(rt.app().commands_received.len(), 1);
    assert_eq!(
        rt.app().commands_received[0].0.as_str(),
        builtin_commands::TEXT_COPY
    );
    assert_eq!(rt.app().commands_received[0].1, Some(scope_b));
    assert_eq!(
        TextInputEvent::from_command(&rt.app().commands_received[0].0, None),
        Some(TextInputEvent::Copy)
    );

    // 2. TextInput 聚焦态下裸字符 'a' 隔离放行给文本输入，不触发全局 'a' 命令
    rt.key(AppKey::Character('a'), true, Modifiers::default());
    assert_eq!(rt.app().commands_received.len(), 1);
    assert_eq!(rt.app().keys_received, vec![AppKey::Character('a')]);

    // 3. IME 组合态激活时屏蔽快捷键（Ctrl+C 不触发命令）
    rt.ime(ImeUpdate {
        enabled: true,
        preedit: "zhong".to_owned(),
        cursor_range: None,
        commit: None,
        cancelled: false,
    });
    rt.key(AppKey::Character('c'), true, ctrl);
    assert_eq!(rt.app().commands_received.len(), 1);
}

#[test]
fn overrides_callback_left_click_guard_and_ecosystem_sync() {
    let mut rt = AppRuntime::new(CommandHarnessApp::default(), Vec2::new(800.0, 600.0));
    rt.register_builtin_commands();

    let callback_count = Rc::new(RefCell::new(0usize));
    let cb_clone = Rc::clone(&callback_count);
    rt.on_keymap_overrides_changed(move |ov| {
        *cb_clone.borrow_mut() += 1;
        assert!(!ov.entries.is_empty());
    });

    // 全局无修饰左键单击必须被拦截
    let blocked = rt.apply_keymap_override(
        CommandId::new(builtin_commands::PALETTE_TOGGLE),
        InputSequence::single(InputChord::mouse(MouseButton::Left)),
        TriggerPhase::Click,
        None,
    );
    assert!(!blocked);
    assert_eq!(*callback_count.borrow(), 0);

    // 合法改键触发回调并同步更新 CommandPalette / ShortcutBar
    let ok = rt.apply_keymap_override(
        CommandId::new(builtin_commands::PALETTE_TOGGLE),
        InputSequence::single(InputChord::function(1)),
        TriggerPhase::Press,
        None,
    );
    assert!(ok);
    assert_eq!(*callback_count.borrow(), 1);
    assert_eq!(
        rt.shortcut_label_for(builtin_commands::PALETTE_TOGGLE)
            .as_deref(),
        Some("F1")
    );

    let mut palette =
        CommandPaletteState::from_registry(rt.command_registry(), rt.keymap_overrides());
    let palette_cmd = palette
        .commands
        .iter()
        .find(|c| {
            c.command_id
                .as_ref()
                .is_some_and(|id| id.as_str() == builtin_commands::PALETTE_TOGGLE)
        })
        .expect("palette command present");
    assert_eq!(palette_cmd.shortcut.as_deref(), Some("F1"));

    let bar = ShortcutBarDesc::from_registry(
        Rect::new(0.0, 0.0, 800.0, 32.0),
        rt.command_registry(),
        rt.keymap_overrides(),
        None,
    );
    assert!(
        bar.entries
            .iter()
            .any(|e| e.action_id == builtin_commands::PALETTE_TOGGLE && e.chord == "F1")
    );

    // 再修改一次并通过 sync_shortcuts 同步
    let ok2 = rt.apply_keymap_override(
        CommandId::new(builtin_commands::PALETTE_TOGGLE),
        InputSequence::single(InputChord::function(2)),
        TriggerPhase::Press,
        None,
    );
    assert!(ok2);
    palette.sync_shortcuts(rt.command_registry(), rt.keymap_overrides());
    let updated = palette
        .commands
        .iter()
        .find(|c| {
            c.command_id
                .as_ref()
                .is_some_and(|id| id.as_str() == builtin_commands::PALETTE_TOGGLE)
        })
        .expect("palette command present");
    assert_eq!(updated.shortcut.as_deref(), Some("F2"));
}

#[test]
fn register_builtin_commands_exposes_completed_nav_reorder_and_host_catalog() {
    let mut rt = AppRuntime::new(CommandHarnessApp::default(), Vec2::new(800.0, 600.0));
    rt.register_builtin_commands();

    for (cmd_id, expected_label) in [
        (builtin_commands::NAV_LEFT, "ArrowLeft"),
        (builtin_commands::NAV_RIGHT, "ArrowRight"),
        (builtin_commands::NAV_HOME, "Home"),
        (builtin_commands::NAV_END, "End"),
        (builtin_commands::NAV_PAGE_UP, "PageUp"),
        (builtin_commands::NAV_PAGE_DOWN, "PageDown"),
        (builtin_commands::REORDER_MOVE_UP, "Ctrl+Shift+ArrowUp"),
        (builtin_commands::REORDER_MOVE_DOWN, "Ctrl+Shift+ArrowDown"),
        (builtin_commands::REORDER_MOVE_TOP, "Ctrl+Shift+Home"),
        (builtin_commands::REORDER_MOVE_BOTTOM, "Ctrl+Shift+End"),
        (builtin_commands::INLINE_RENAME, "F2"),
        (builtin_commands::PASSWORD_TOGGLE_REVEAL, "Alt+F8"),
        (builtin_commands::DEVTOOLS_TOGGLE, "F12"),
        (builtin_commands::PERF_MONITOR_TOGGLE, "Ctrl+Shift+O"),
    ] {
        assert_eq!(
            rt.shortcut_label_for(cmd_id).as_deref(),
            Some(expected_label),
            "builtin command {cmd_id} should resolve expected label"
        );
    }
    assert_eq!(
        rt.shortcut_label_for(builtin_commands::EXPLODED_VIEW_TOGGLE),
        None,
        "EXPLODED_VIEW_TOGGLE should have no default shortcut binding"
    );
}
