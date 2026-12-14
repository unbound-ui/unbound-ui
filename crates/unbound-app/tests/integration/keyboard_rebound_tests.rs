//! L2 无头集成测试：Widget-scoped 快捷键管线、L0 护栏、祖先上下文收集与动态重绑定（ADR-0119 / #1660）。

use std::sync::{Arc, Mutex};

use unbound_app::prelude::*;
use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome, ImeUpdate,
    Modifiers, ViewBuilder,
};
use unbound_input::HitRegion;
use unbound_input::commands::builtin_contexts;
use unbound_widgets::{
    ControlState, FocusEmit, TextCtx, UiWidget, WidgetInputEvent, WidgetOutput, WidgetReduceCtx,
    WidgetReduceOutcome,
};

/// 通用命令接收测试控件：声明指定 `shortcut_context` 与 `TextInputMode`，记录收到的 `Command` 与原始 `KeyDown`。
#[derive(Clone, Debug)]
struct CommandProbeWidget {
    shortcut_context: Option<&'static str>,
    text_input: TextInputMode,
    consume_commands: Vec<&'static str>,
    received_commands: Arc<Mutex<Vec<(CommandId, TriggerPhase)>>>,
    received_keys: Arc<Mutex<Vec<KeyChord>>>,
}

impl UiWidget for CommandProbeWidget {
    type State = ();

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(160.0, 32.0)
    }

    fn reduce(
        &self,
        _state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        match event {
            WidgetInputEvent::Command { id, phase } => {
                if self.consume_commands.iter().any(|c| *c == id.as_str()) {
                    if let Ok(mut guard) = self.received_commands.lock() {
                        guard.push((id.clone(), *phase));
                    }
                    return WidgetReduceOutcome::consumed();
                }
                WidgetReduceOutcome::ignored()
            }
            WidgetInputEvent::KeyDown(chord) => {
                if let Ok(mut guard) = self.received_keys.lock() {
                    guard.push(*chord);
                }
                WidgetReduceOutcome::ignored()
            }
            _ => WidgetReduceOutcome::ignored(),
        }
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        _control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut focus_node = FocusNode::new(FocusId::new(node)).with_text_input(self.text_input);
        if let Some(ctx) = self.shortcut_context {
            focus_node = focus_node.with_shortcut_context(ctx);
        }
        let mut out = WidgetOutput {
            hit: Some(HitRegion::ui(node, 0, rect)),
            ..Default::default()
        };
        out.focus_emits.push(FocusEmit::Node(focus_node));
        out
    }
}

struct ReboundTestApp {
    scope_context: Option<&'static str>,
    widget: CommandProbeWidget,
    app_commands: Vec<(CommandId, Option<u64>, TriggerPhase)>,
    app_keys: Vec<AppKey>,
}

const OUTER_SCOPE_KEY: u64 = 71_000;
const WIDGET_KEY: u64 = 71_001;

impl Application for ReboundTestApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let mut scope = FocusScope::new(ScopeId::from_raw(OUTER_SCOPE_KEY));
        if let Some(ctx) = self.scope_context {
            scope = scope.with_shortcut_context(ctx);
        }
        ui.focus_scope(scope, |scoped| {
            scoped.add(WIDGET_KEY, self.widget.clone());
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
                self.app_commands.push((id, target, phase));
                EventOutcome::new(DirtyFlags::PAINT)
            }
            AppEvent::Key {
                key, pressed: true, ..
            } => {
                self.app_keys.push(key);
                EventOutcome::new(DirtyFlags::NONE)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }
}

#[test]
fn focus_node_and_scope_contexts_collect_and_rebind_widget_commands() {
    let widget_cmds = Arc::new(Mutex::new(Vec::new()));
    let widget_keys = Arc::new(Mutex::new(Vec::new()));

    let app = ReboundTestApp {
        scope_context: Some(builtin_contexts::REORDERABLE_ITEM),
        widget: CommandProbeWidget {
            shortcut_context: Some(builtin_contexts::MEDIA_TRANSPORT),
            text_input: TextInputMode::None,
            consume_commands: vec![
                builtin_commands::MEDIA_PLAY_PAUSE,
                builtin_commands::REORDER_MOVE_UP,
            ],
            received_commands: Arc::clone(&widget_cmds),
            received_keys: Arc::clone(&widget_keys),
        },
        app_commands: Vec::new(),
        app_keys: Vec::new(),
    };

    let mut rt = AppRuntime::new(app, Vec2::new(800.0, 600.0));
    rt.register_builtin_commands();
    let _ = rt.frame(0.016);
    rt.focus_node(Some(WIDGET_KEY));

    // 1. 活跃上下文栈自动包含外层 FocusScope 与最内层 FocusNode（外层在前、内层在后）。
    let stack = rt.active_shortcut_context_stack();
    assert_eq!(
        stack.context_names(),
        vec![
            builtin_contexts::REORDERABLE_ITEM,
            builtin_contexts::MEDIA_TRANSPORT,
        ]
    );
    assert_eq!(
        stack.resolve_target_for_context(Some(builtin_contexts::REORDERABLE_ITEM)),
        Some(OUTER_SCOPE_KEY)
    );
    assert_eq!(
        stack.resolve_target_for_context(Some(builtin_contexts::MEDIA_TRANSPORT)),
        Some(WIDGET_KEY)
    );

    // 2. 默认 Space 触发 MEDIA_PLAY_PAUSE，被挂载控件在 Step 2.8 直接消费，不落入 Step 3 原始 KeyDown 或 Step 5 AppEvent::Command。
    rt.key(AppKey::Space, true, Modifiers::default());
    {
        let cmds = widget_cmds.lock().expect("lock widget_cmds");
        assert_eq!(cmds.len(), 1);
        assert_eq!(cmds[0].0.as_str(), builtin_commands::MEDIA_PLAY_PAUSE);
    }
    assert!(widget_keys.lock().expect("lock widget_keys").is_empty());
    assert!(rt.app().app_commands.is_empty());

    // 3. 祖先 FocusScope("ReorderableItem") 声明的 Ctrl+Shift+Up 同样自动命中并路由到聚焦控件。
    let ctrl_shift = Modifiers {
        ctrl: true,
        shift: true,
        ..Default::default()
    };
    rt.key(AppKey::Up, true, ctrl_shift);
    {
        let cmds = widget_cmds.lock().expect("lock widget_cmds");
        assert_eq!(cmds.len(), 2);
        assert_eq!(cmds[1].0.as_str(), builtin_commands::REORDER_MOVE_UP);
    }

    // 4. 动态重绑定 MEDIA_PLAY_PAUSE 至字符 'k'：旧键 Space 不再触发命令，新键 'k' 立即生效。
    assert!(rt.apply_keymap_override(
        CommandId::new(builtin_commands::MEDIA_PLAY_PAUSE),
        InputSequence::single(InputChord::character('k')),
        TriggerPhase::Press,
        Some(builtin_contexts::MEDIA_TRANSPORT.to_owned()),
    ));
    rt.key(AppKey::Space, true, Modifiers::default());
    assert_eq!(widget_cmds.lock().expect("lock widget_cmds").len(), 2);
    assert_eq!(widget_keys.lock().expect("lock widget_keys").len(), 1);

    rt.key(AppKey::Character('k'), true, Modifiers::default());
    {
        let cmds = widget_cmds.lock().expect("lock widget_cmds");
        assert_eq!(cmds.len(), 3);
        assert_eq!(cmds[2].0.as_str(), builtin_commands::MEDIA_PLAY_PAUSE);
    }

    // 5. 恢复默认绑定后 Space 重新触发 MEDIA_PLAY_PAUSE。
    rt.reset_keymap_override(&CommandId::new(builtin_commands::MEDIA_PLAY_PAUSE));
    rt.key(AppKey::Space, true, Modifiers::default());
    assert_eq!(widget_cmds.lock().expect("lock widget_cmds").len(), 4);
}

#[test]
fn unconsumed_widget_command_falls_back_to_step3_and_step5_without_double_eval() {
    let widget_cmds = Arc::new(Mutex::new(Vec::new()));
    let widget_keys = Arc::new(Mutex::new(Vec::new()));

    let app = ReboundTestApp {
        scope_context: None,
        widget: CommandProbeWidget {
            shortcut_context: Some(builtin_contexts::LIST),
            text_input: TextInputMode::None,
            consume_commands: Vec::new(),
            received_commands: Arc::clone(&widget_cmds),
            received_keys: Arc::clone(&widget_keys),
        },
        app_commands: Vec::new(),
        app_keys: Vec::new(),
    };

    let mut rt = AppRuntime::new(app, Vec2::new(800.0, 600.0));
    rt.register_builtin_commands();
    let _ = rt.frame(0.016);
    rt.focus_node(Some(WIDGET_KEY));

    // 1. 单步全局命令 Ctrl+Shift+P：控件不消费，依次经过 Step 3 原始 KeyDown，最终在 Step 5 派发唯一一次 AppEvent::Command。
    let ctrl_shift = Modifiers {
        ctrl: true,
        shift: true,
        ..Default::default()
    };
    rt.key(AppKey::Character('p'), true, ctrl_shift);
    assert!(widget_cmds.lock().expect("lock widget_cmds").is_empty());
    assert_eq!(widget_keys.lock().expect("lock widget_keys").len(), 1);
    assert_eq!(rt.app().app_commands.len(), 1);
    assert_eq!(
        rt.app().app_commands[0].0.as_str(),
        builtin_commands::PALETTE_TOGGLE
    );

    // 2. 多步序列命令 Ctrl+K, Ctrl+S：验证 Step 2.8 与 Step 5 绝不重复驱动状态机，第二步精准命中一次。
    let ctrl = Modifiers {
        ctrl: true,
        ..Default::default()
    };
    rt.key(AppKey::Character('k'), true, ctrl);
    assert_eq!(rt.app().app_commands.len(), 1);
    rt.key(AppKey::Character('s'), true, ctrl);
    assert_eq!(rt.app().app_commands.len(), 2);
    assert_eq!(
        rt.app().app_commands[1].0.as_str(),
        builtin_commands::SHORTCUT_MANAGER_TOGGLE
    );
}

#[test]
fn l0_guardrail_protects_text_edit_ime_tab_and_escape_from_single_key_hijack() {
    let widget_cmds = Arc::new(Mutex::new(Vec::new()));
    let widget_keys = Arc::new(Mutex::new(Vec::new()));

    let app = ReboundTestApp {
        scope_context: None,
        widget: CommandProbeWidget {
            shortcut_context: Some(builtin_contexts::TEXT_INPUT),
            text_input: TextInputMode::Active {
                ime_allowed: true,
                cursor_area: None,
            },
            consume_commands: vec![
                builtin_commands::TEXT_COPY,
                "test.hijack_char",
                "test.hijack_backspace",
                "test.hijack_left",
                "test.hijack_tab",
                "test.hijack_escape",
            ],
            received_commands: Arc::clone(&widget_cmds),
            received_keys: Arc::clone(&widget_keys),
        },
        app_commands: Vec::new(),
        app_keys: Vec::new(),
    };

    let mut rt = AppRuntime::new(app, Vec2::new(800.0, 600.0));
    rt.register_builtin_commands();
    for (id, chord) in [
        ("test.hijack_char", InputChord::character('a')),
        ("test.hijack_backspace", InputChord::named("Backspace")),
        ("test.hijack_left", InputChord::named("ArrowLeft")),
        ("test.hijack_tab", InputChord::named("Tab")),
        ("test.hijack_escape", InputChord::named("Escape")),
    ] {
        rt.register_command(
            CommandMeta::new(id, id, "Test")
                .with_context(builtin_contexts::TEXT_INPUT)
                .with_default_binding(DefaultBinding::press(chord)),
        );
    }
    let _ = rt.frame(0.016);
    rt.focus_node(Some(WIDGET_KEY));

    // 1. 文本编辑态下，裸字符/退格/方向键/Tab/Escape 均被 L0 护栏拦下，绝不触发任何单键命令。
    for key in [
        AppKey::Character('a'),
        AppKey::Backspace,
        AppKey::Left,
        AppKey::Tab,
        AppKey::Escape,
    ] {
        rt.key(key, true, Modifiers::default());
    }
    assert!(
        widget_cmds.lock().expect("lock widget_cmds").is_empty(),
        "L0 guardrail must prevent single-key command hijacking in TextInputMode::Active"
    );

    // 2. 同在文本编辑态下，带 Ctrl 修饰的 TEXT_COPY（Ctrl+C）正常通过 L0 护栏并送达控件。
    let ctrl = Modifiers {
        ctrl: true,
        ..Default::default()
    };
    rt.key(AppKey::Character('c'), true, ctrl);
    {
        let cmds = widget_cmds.lock().expect("lock widget_cmds");
        assert_eq!(cmds.len(), 1);
        assert_eq!(cmds[0].0.as_str(), builtin_commands::TEXT_COPY);
    }

    // 3. IME 组合预编辑态下，连 Ctrl+C 也必须被 L0 护栏屏蔽。
    rt.ime(ImeUpdate {
        enabled: true,
        preedit: "ni".to_owned(),
        cursor_range: None,
        commit: None,
        cancelled: false,
    });
    rt.key(AppKey::Character('c'), true, ctrl);
    assert_eq!(widget_cmds.lock().expect("lock widget_cmds").len(), 1);
}

struct TextInputRebindApp;

impl Application for TextInputRebindApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        ui.add(
            WIDGET_KEY,
            TextInputDesc::new(Rect::new(0.0, 0.0, 240.0, 32.0)),
        );
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }
}

#[test]
fn a_class_text_input_rebind_and_unbind_clipboard_commands() {
    let mut rt = AppRuntime::new(TextInputRebindApp, Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.016);
    rt.focus_node(Some(WIDGET_KEY));

    let ctrl = Modifiers {
        ctrl: true,
        ..Default::default()
    };
    let ctrl_shift = Modifiers {
        ctrl: true,
        shift: true,
        ..Default::default()
    };

    // 1. 默认 Ctrl+V 粘贴 + Ctrl+A 全选 + Ctrl+C 复制写入剪贴板。
    rt.clipboard_set("hello-uui-1663");
    rt.key(AppKey::Character('v'), true, ctrl);
    rt.clipboard_clear();
    rt.key(AppKey::Character('a'), true, ctrl);
    rt.key(AppKey::Character('c'), true, ctrl);
    assert_eq!(rt.clipboard_get().as_deref(), Some("hello-uui-1663"));

    // 2. 动态改键 TEXT_COPY -> Ctrl+Shift+Y：旧键 Ctrl+C 失效，新键生效。
    rt.clipboard_clear();
    assert!(rt.apply_keymap_override(
        CommandId::new(builtin_commands::TEXT_COPY),
        InputSequence::single(InputChord::character('y').with_ctrl().with_shift()),
        TriggerPhase::Press,
        Some(builtin_contexts::TEXT_INPUT.to_owned()),
    ));
    rt.key(AppKey::Character('c'), true, ctrl);
    assert_eq!(rt.clipboard_get(), None);

    rt.key(AppKey::Character('y'), true, ctrl_shift);
    assert_eq!(rt.clipboard_get().as_deref(), Some("hello-uui-1663"));

    // 3. 解绑 TEXT_COPY：旧键与新键均不触发复制。
    rt.clipboard_clear();
    let mut overrides = rt.keymap_overrides().clone();
    overrides.unbind(CommandId::new(builtin_commands::TEXT_COPY));
    rt.set_keymap_overrides(overrides);
    rt.key(AppKey::Character('c'), true, ctrl);
    rt.key(AppKey::Character('y'), true, ctrl_shift);
    assert_eq!(rt.clipboard_get(), None);
}

#[test]
fn host_exploded_view_and_devtools_commands_rebind_and_unbind() {
    let widget_cmds = Arc::new(Mutex::new(Vec::new()));
    let widget_keys = Arc::new(Mutex::new(Vec::new()));
    let app = ReboundTestApp {
        scope_context: None,
        widget: CommandProbeWidget {
            shortcut_context: None,
            text_input: TextInputMode::None,
            consume_commands: Vec::new(),
            received_commands: widget_cmds,
            received_keys: widget_keys,
        },
        app_commands: Vec::new(),
        app_keys: Vec::new(),
    };
    let mut rt = AppRuntime::new(app, Vec2::new(800.0, 600.0));
    rt.set_motion_policy(MotionPolicy {
        reduced_motion: true,
        ..Default::default()
    });
    let _ = rt.frame(0.016);

    let press = |rt: &mut AppRuntime<ReboundTestApp>, key: AppKey, mods: Modifiers| {
        rt.key(key, true, mods);
        rt.key(key, false, mods);
    };

    let ctrl_shift = Modifiers {
        ctrl: true,
        shift: true,
        ..Default::default()
    };
    let alt = Modifiers {
        alt: true,
        ..Default::default()
    };

    // 1. DEVTOOLS_TOGGLE 默认 F12 打开，改键至 Alt+F11 后旧键 F12 失效、新键生效。
    assert!(!rt.devtools_state_mut().open);
    press(&mut rt, AppKey::F(12), Modifiers::default());
    assert!(rt.devtools_state_mut().open);
    assert!(rt.apply_keymap_override(
        CommandId::new(builtin_commands::DEVTOOLS_TOGGLE),
        InputSequence::single(InputChord::function(11).with_alt()),
        TriggerPhase::Press,
        None,
    ));
    press(&mut rt, AppKey::F(12), Modifiers::default());
    assert!(rt.devtools_state_mut().open);
    press(&mut rt, AppKey::F(11), alt);
    assert!(!rt.devtools_state_mut().open);

    // 2. EXPLODED_VIEW_TOGGLE 默认 Ctrl+Shift+E 打开并关闭。
    assert!(!rt.exploded_view_mut().is_active());
    press(&mut rt, AppKey::Character('e'), ctrl_shift);
    assert!(rt.exploded_view_mut().is_active());
    press(&mut rt, AppKey::Character('e'), ctrl_shift);
    assert!(!rt.exploded_view_mut().is_active());

    // 3. 动态改键 EXPLODED_VIEW_TOGGLE -> Alt+F10：旧键 Ctrl+Shift+E 失效，新键生效。
    assert!(rt.apply_keymap_override(
        CommandId::new(builtin_commands::EXPLODED_VIEW_TOGGLE),
        InputSequence::single(InputChord::function(10).with_alt()),
        TriggerPhase::Press,
        None,
    ));
    press(&mut rt, AppKey::Character('e'), ctrl_shift);
    assert!(!rt.exploded_view_mut().is_active());
    press(&mut rt, AppKey::F(10), alt);
    assert!(rt.exploded_view_mut().is_active());

    // 4. 解绑 EXPLODED_VIEW_TOGGLE：Alt+F10 不再切换爆炸视图，Escape 安全退出仍保留。
    let mut overrides = rt.keymap_overrides().clone();
    overrides.unbind(CommandId::new(builtin_commands::EXPLODED_VIEW_TOGGLE));
    rt.set_keymap_overrides(overrides);
    press(&mut rt, AppKey::F(10), alt);
    assert!(rt.exploded_view_mut().is_active());
    press(&mut rt, AppKey::Escape, Modifiers::default());
    assert!(!rt.exploded_view_mut().is_active());
}
