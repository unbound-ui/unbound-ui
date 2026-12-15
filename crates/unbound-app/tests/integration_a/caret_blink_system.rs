//! 输入框光标闪烁驱动、交互归零与低功耗定时唤醒的无头 L2 回归测试。

use std::time::Duration;
use unbound_abi::{Align, Dim, Edges, RawNodeDesc};
use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome, Modifiers,
    ViewBuilder,
};
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;
use unbound_widgets::{
    AddressBarDesc, AddressBarState, DEFAULT_CARET_BLINK_MS, TextInputDesc, TextInputEvent,
};

const VIEWPORT: Vec2 = Vec2::new(800.0, 600.0);
const ROOT_KEY: u64 = 0x9440_0001;
const INPUT_KEY: u64 = 0x9440_0002;
const ADDR_KEY: u64 = 0x9440_0003;

/// 在已发射的宿主图元列表中定位唯一的光标竖线图元并返回其不透明度。
fn caret_opacity(primitives: &[GpuPrimitiveInstance]) -> f32 {
    let token = u32::from(Token::TEXT_PRIMARY.raw());
    let mut matches = primitives.iter().filter(|prim| {
        prim.fill_token_or_uv == token && (prim.size[0] - 1.5).abs() < 0.05 && prim.size[1] >= 8.0
    });
    let caret = matches.next();
    assert!(caret.is_some(), "caret primitive must be emitted");
    assert!(
        matches.next().is_none(),
        "exactly one caret primitive should match in single-input test scene"
    );
    caret.map_or(0.0, GpuPrimitiveInstance::opacity)
}

// ---------------------------------------------------------------------------
// 场景 1~3：标准 TextInput 闪烁节拍、交互归零与零空转门控
// ---------------------------------------------------------------------------

struct TextInputBlinkState {
    disabled: bool,
    read_only: bool,
}

struct TextInputBlinkApp {
    disabled: bool,
    read_only: bool,
}

impl Application for TextInputBlinkApp {
    type State = TextInputBlinkState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        TextInputBlinkState {
            disabled: self.disabled,
            read_only: self.read_only,
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        view.container(
            ROOT_KEY,
            RawNodeDesc::container()
                .column()
                .align(Align::FlexStart)
                .width(Dim::percent(100.0))
                .height(Dim::percent(100.0))
                .padding(Edges::all(24.0)),
            |root| {
                let mut desc = TextInputDesc::new(Rect::new(0.0, 0.0, 260.0, 32.0));
                desc.disabled = state.disabled;
                desc.read_only = state.read_only;
                root.text_input(INPUT_KEY, desc);
            },
        );
    }
}

#[test]
fn focused_text_input_blinks_at_530ms_and_resets_on_input_and_cursor_move() {
    let mut rt = AppRuntime::new(
        TextInputBlinkApp {
            disabled: false,
            read_only: false,
        },
        VIEWPORT,
    );
    let _ = rt.frame(0.0);
    // 初始未聚焦：光标隐藏且无定时唤醒。
    assert_eq!(caret_opacity(rt.host_primitives()), 0.0);
    assert_eq!(rt.next_wake_in(), None);

    // 聚焦输入框：t=0 光标常亮且预约 530ms 后唤醒。
    rt.focus_node(Some(INPUT_KEY));
    let _ = rt.frame(0.0);
    assert_eq!(caret_opacity(rt.host_primitives()), 1.0);
    assert_eq!(
        rt.next_wake_in(),
        Some(Duration::from_millis(DEFAULT_CARET_BLINK_MS))
    );

    // 推进真实时钟 530ms：光标熄灭并继续预约下一半周期 530ms。
    let _ = rt.tick_with_clock(0.016, 0.530_001);
    let _ = rt.frame(0.0);
    assert_eq!(caret_opacity(rt.host_primitives()), 0.0);
    assert_eq!(
        rt.next_wake_in(),
        Some(Duration::from_millis(DEFAULT_CARET_BLINK_MS))
    );

    // 再推进 530ms：光标恢复可见。
    let _ = rt.tick_with_clock(0.016, 0.530_001);
    let _ = rt.frame(0.0);
    assert_eq!(caret_opacity(rt.host_primitives()), 1.0);
    assert_eq!(
        rt.next_wake_in(),
        Some(Duration::from_millis(DEFAULT_CARET_BLINK_MS))
    );

    // 再次进入熄灭半周期，随后键入字符：必须立即归零常亮且重置唤醒为 530ms。
    let _ = rt.tick_with_clock(0.016, 0.530_001);
    let _ = rt.frame(0.0);
    assert_eq!(caret_opacity(rt.host_primitives()), 0.0);

    let _ = rt.text("ab");
    let _ = rt.frame(0.0);
    assert_eq!(caret_opacity(rt.host_primitives()), 1.0);
    assert_eq!(
        rt.next_wake_in(),
        Some(Duration::from_millis(DEFAULT_CARET_BLINK_MS))
    );

    // 推进至熄灭后移动光标：同样立即归零常亮且重置唤醒为 530ms。
    let _ = rt.tick_with_clock(0.016, 0.530_001);
    let _ = rt.frame(0.0);
    assert_eq!(caret_opacity(rt.host_primitives()), 0.0);

    let _ = rt.key(AppKey::Left, true, Modifiers::default());
    let _ = rt.frame(0.0);
    assert_eq!(caret_opacity(rt.host_primitives()), 1.0);
    assert_eq!(
        rt.next_wake_in(),
        Some(Duration::from_millis(DEFAULT_CARET_BLINK_MS))
    );
}

#[test]
fn selection_blur_window_unfocused_disabled_and_read_only_disable_blink_wakeups() {
    let mut rt = AppRuntime::new(
        TextInputBlinkApp {
            disabled: false,
            read_only: false,
        },
        VIEWPORT,
    );
    let _ = rt.frame(0.0);
    rt.focus_node(Some(INPUT_KEY));
    let _ = rt.frame(0.0);
    let _ = rt.text("hello");
    let _ = rt.frame(0.0);
    assert_eq!(
        rt.next_wake_in(),
        Some(Duration::from_millis(DEFAULT_CARET_BLINK_MS))
    );

    // Ctrl+A 全选形成非空选区：隐藏光标且零定时唤醒。
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };
    let _ = rt.key(AppKey::Character('a'), true, ctrl);
    let _ = rt.frame(0.0);
    assert_eq!(caret_opacity(rt.host_primitives()), 0.0);
    assert_eq!(rt.next_wake_in(), None);

    // 取消选区后恢复闪烁。
    let _ = rt.key(AppKey::Right, true, Modifiers::default());
    let _ = rt.frame(0.0);
    assert_eq!(caret_opacity(rt.host_primitives()), 1.0);
    assert_eq!(
        rt.next_wake_in(),
        Some(Duration::from_millis(DEFAULT_CARET_BLINK_MS))
    );

    // 窗口失焦：隐藏光标且零定时唤醒。
    let _ = rt.set_window_focused(false);
    assert_eq!(rt.next_wake_in(), None);
    let _ = rt.frame(0.0);
    assert_eq!(caret_opacity(rt.host_primitives()), 0.0);
    assert_eq!(rt.next_wake_in(), None);

    // 窗口恢复聚焦后恢复闪烁。
    let _ = rt.set_window_focused(true);
    let _ = rt.frame(0.0);
    assert_eq!(caret_opacity(rt.host_primitives()), 1.0);
    assert_eq!(
        rt.next_wake_in(),
        Some(Duration::from_millis(DEFAULT_CARET_BLINK_MS))
    );

    // 控件失焦：零定时唤醒。
    rt.focus_node(None);
    let _ = rt.frame(0.0);
    assert_eq!(caret_opacity(rt.host_primitives()), 0.0);
    assert_eq!(rt.next_wake_in(), None);

    // disabled 输入框即使聚焦也不闪烁、不唤醒。
    let mut rt_disabled = AppRuntime::new(
        TextInputBlinkApp {
            disabled: true,
            read_only: false,
        },
        VIEWPORT,
    );
    let _ = rt_disabled.frame(0.0);
    rt_disabled.focus_node(Some(INPUT_KEY));
    let _ = rt_disabled.frame(0.0);
    assert_eq!(caret_opacity(rt_disabled.host_primitives()), 0.0);
    assert_eq!(rt_disabled.next_wake_in(), None);

    // read_only 输入框即使聚焦也不闪烁、不唤醒。
    let mut rt_readonly = AppRuntime::new(
        TextInputBlinkApp {
            disabled: false,
            read_only: true,
        },
        VIEWPORT,
    );
    let _ = rt_readonly.frame(0.0);
    rt_readonly.focus_node(Some(INPUT_KEY));
    let _ = rt_readonly.frame(0.0);
    assert_eq!(caret_opacity(rt_readonly.host_primitives()), 0.0);
    assert_eq!(rt_readonly.next_wake_in(), None);
}

// ---------------------------------------------------------------------------
// 场景 4：外部受控 AddressBar 编辑态闪烁、交互归零与退出编辑零空转
// ---------------------------------------------------------------------------

struct ControlledAddressBarState {
    bar: AddressBarState,
}

struct ControlledAddressBarApp;

impl Application for ControlledAddressBarApp {
    type State = ControlledAddressBarState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        ControlledAddressBarState {
            bar: AddressBarState::default(),
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        let desc = AddressBarDesc::new(
            Rect::new(0.0, 0.0, 640.0, 34.0),
            vec!["workspace".to_owned(), "src".to_owned()],
        );
        match event {
            AppEvent::Text { text } if state.bar.editing => {
                let _ = state
                    .bar
                    .handle_text_event(&desc, &TextInputEvent::Insert(text));
                EventOutcome::new(DirtyFlags::PAINT)
            }
            AppEvent::Key {
                key: AppKey::Left,
                pressed: true,
                ..
            } if state.bar.editing => {
                let _ = state
                    .bar
                    .handle_text_event(&desc, &TextInputEvent::MoveLeft { extend: false });
                EventOutcome::new(DirtyFlags::PAINT)
            }
            AppEvent::Key {
                key: AppKey::Right,
                pressed: true,
                ..
            } if state.bar.editing => {
                let _ = state
                    .bar
                    .handle_text_event(&desc, &TextInputEvent::MoveRight { extend: false });
                EventOutcome::new(DirtyFlags::PAINT)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        let desc = AddressBarDesc::new(
            Rect::new(0.0, 0.0, 640.0, 34.0),
            vec!["workspace".to_owned(), "src".to_owned()],
        );
        view.container(
            ROOT_KEY,
            RawNodeDesc::container()
                .column()
                .align(Align::FlexStart)
                .width(Dim::percent(100.0))
                .height(Dim::percent(100.0))
                .padding(Edges::all(24.0)),
            |root| {
                root.address_bar(ADDR_KEY, desc, &state.bar);
            },
        );
    }
}

#[test]
fn external_controlled_address_bar_blinks_resets_and_stops_on_exit() {
    let mut rt = AppRuntime::new(ControlledAddressBarApp, VIEWPORT);
    let _ = rt.frame(0.0);
    // 非编辑态：零定时唤醒。
    assert_eq!(rt.next_wake_in(), None);

    // 外部受控进入编辑态：默认全选路径，存在选区时光标隐藏且无定时唤醒。
    rt.state_mut().bar.begin_edit("/workspace/src");
    rt.invalidate_paint();
    let _ = rt.frame(0.0);
    assert_eq!(caret_opacity(rt.host_primitives()), 0.0);
    assert_eq!(rt.next_wake_in(), None);

    // 按 Right 折叠选区至末尾：立即开始 530ms 闪烁。
    let _ = rt.key(AppKey::Right, true, Modifiers::default());
    let _ = rt.frame(0.0);
    assert_eq!(caret_opacity(rt.host_primitives()), 1.0);
    assert_eq!(
        rt.next_wake_in(),
        Some(Duration::from_millis(DEFAULT_CARET_BLINK_MS))
    );

    // 推进 530ms：熄灭。
    let _ = rt.tick_with_clock(0.016, 0.530_001);
    let _ = rt.frame(0.0);
    assert_eq!(caret_opacity(rt.host_primitives()), 0.0);
    assert_eq!(
        rt.next_wake_in(),
        Some(Duration::from_millis(DEFAULT_CARET_BLINK_MS))
    );

    // 熄灭期间键入字符：立即归零常亮且重置唤醒为 530ms。
    let _ = rt.text("/lib.rs");
    let _ = rt.frame(0.0);
    assert_eq!(caret_opacity(rt.host_primitives()), 1.0);
    assert_eq!(
        rt.next_wake_in(),
        Some(Duration::from_millis(DEFAULT_CARET_BLINK_MS))
    );

    // 再次推进 530ms 熄灭后移动光标：立即恢复常亮。
    let _ = rt.tick_with_clock(0.016, 0.530_001);
    let _ = rt.frame(0.0);
    assert_eq!(caret_opacity(rt.host_primitives()), 0.0);

    let _ = rt.key(AppKey::Left, true, Modifiers::default());
    let _ = rt.frame(0.0);
    assert_eq!(caret_opacity(rt.host_primitives()), 1.0);
    assert_eq!(
        rt.next_wake_in(),
        Some(Duration::from_millis(DEFAULT_CARET_BLINK_MS))
    );

    // 退出编辑态：立即停止闪烁，next_wake_in 返回 None。
    rt.state_mut().bar.cancel_edit();
    rt.invalidate_paint();
    let _ = rt.frame(0.0);
    assert_eq!(rt.next_wake_in(), None);
}
