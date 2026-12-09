//! 声明式只读可选中复制输入框 `ReadOnlyInput` 交互无头集成测试。

use unbound_abi::{Dim, RawNodeDesc};
use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome, Modifiers,
    ViewBuilder,
};
use unbound_input::PointerButton;
use unbound_math::Vec2;
use unbound_widgets::{ElideMode, ReadOnlyInputDesc, read_only_copy_node};

const ROOT_KEY: u64 = 0x9910_0001;
const RO_KEY: u64 = 0x9910_0002;
const SAMPLE_PATH: &str = "C:/Users/tester/Desktop/dunting-diag-20261209-171500.zip";

struct ReadOnlyInputApp {
    value: String,
}

impl Application for ReadOnlyInputApp {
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
        let value = self.value.clone();
        view.container(
            ROOT_KEY,
            RawNodeDesc::container()
                .width(Dim::px(420.0))
                .height(Dim::px(80.0)),
            move |root| {
                let desc = ReadOnlyInputDesc::value_only(value.clone())
                    .with_label("Diagnostic Path")
                    .with_monospace(true)
                    .with_elide_mode(Some(ElideMode::Middle));
                root.read_only_input(RO_KEY, desc);
            },
        );
    }
}

#[test]
fn read_only_input_copy_button_writes_clipboard_and_resets_after_timeout() {
    let mut runtime = AppRuntime::new(
        ReadOnlyInputApp {
            value: SAMPLE_PATH.to_owned(),
        },
        Vec2::new(480.0, 120.0),
    );
    let _ = runtime.frame(0.016);

    let ro_rect = runtime
        .widget_rect(RO_KEY)
        .expect("ReadOnlyInput must be laid out");
    let copy_rect = ReadOnlyInputDesc::new(ro_rect, SAMPLE_PATH).copy_button_rect();
    let click_pos = Vec2::new(
        copy_rect.origin.x + copy_rect.width() * 0.5,
        copy_rect.origin.y + copy_rect.height() * 0.5,
    );

    let copy_sub_node = read_only_copy_node(RO_KEY);
    let _ = runtime.dispatch(AppEvent::PointerDown {
        pos: click_pos,
        button: PointerButton::Left,
        target: Some(copy_sub_node),
        click_count: 1,
    });
    let _ = runtime.dispatch(AppEvent::PointerUp {
        pos: click_pos,
        button: PointerButton::Left,
        target: Some(copy_sub_node),
    });

    assert_eq!(
        runtime.clipboard_get().as_deref(),
        Some(SAMPLE_PATH),
        "clicking embedded copy button must write full path to clipboard"
    );

    // 推进超过 1500ms 瞬态反馈期，应自动复原并请求重绘。
    let dirty = runtime.tick(1.6);
    assert!(
        dirty.contains(DirtyFlags::PAINT),
        "copy button feedback expiry must mark PAINT dirty"
    );
}

#[test]
fn read_only_input_allows_select_all_and_copy_but_rejects_edits() {
    let mut runtime = AppRuntime::new(
        ReadOnlyInputApp {
            value: SAMPLE_PATH.to_owned(),
        },
        Vec2::new(480.0, 120.0),
    );
    let _ = runtime.frame(0.016);

    let ro_rect = runtime
        .widget_rect(RO_KEY)
        .expect("ReadOnlyInput must be laid out");
    let text_pos = Vec2::new(ro_rect.origin.x + 16.0, ro_rect.origin.y + 16.0);

    // 聚焦文本区。
    let _ = runtime.dispatch(AppEvent::PointerDown {
        pos: text_pos,
        button: PointerButton::Left,
        target: Some(RO_KEY),
        click_count: 1,
    });
    let _ = runtime.dispatch(AppEvent::PointerUp {
        pos: text_pos,
        button: PointerButton::Left,
        target: Some(RO_KEY),
    });

    // 尝试输入与退格均不得修改只读内容。
    let _ = runtime.dispatch(AppEvent::Text {
        text: "MUTATED".to_owned(),
    });
    let _ = runtime.dispatch(AppEvent::Key {
        key: AppKey::Backspace,
        pressed: true,
        modifiers: Modifiers::default(),
    });

    // Ctrl+A 后 Ctrl+C 应复制完整原始文本。
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };
    let _ = runtime.dispatch(AppEvent::Key {
        key: AppKey::Character('a'),
        pressed: true,
        modifiers: ctrl,
    });
    let _ = runtime.dispatch(AppEvent::Key {
        key: AppKey::Character('c'),
        pressed: true,
        modifiers: ctrl,
    });

    assert_eq!(
        runtime.clipboard_get().as_deref(),
        Some(SAMPLE_PATH),
        "read-only input must remain immutable and copy full text via Ctrl+A/Ctrl+C"
    );
}
