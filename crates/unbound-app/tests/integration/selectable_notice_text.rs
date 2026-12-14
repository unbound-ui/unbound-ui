//! 通用只读划词选区（`SelectableTextDesc`）、全提示家族划词复制、内置右键「Copy / Select All」
//! 上下文菜单以及 `ToastStack` 悬停/活跃选区暂停自动过期的无头运行时集成测试。

use unbound_abi::{Dim, RawNodeDesc};
use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome, Modifiers,
    ViewBuilder,
};
use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};
use unbound_widgets::{
    AlertDesc, BannerDesc, CalloutDesc, GrowlDesc, GrowlSeverity, SelectableTextDesc, Severity,
    ToastEntry, ToastStack,
};

const ROOT_KEY: u64 = 0x9930_0001;
const SELECTABLE_KEY: u64 = 0x9930_0002;
const ALERT_KEY: u64 = 0x9930_0003;
const TOAST_KEY: u64 = 0x9930_0004;
const BANNER_KEY: u64 = 0x9930_0005;
const CALLOUT_KEY: u64 = 0x9930_0006;
const GROWL_KEY: u64 = 0x9930_0007;

struct SelectableNoticeApp;

impl Application for SelectableNoticeApp {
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
        view.container(
            ROOT_KEY,
            RawNodeDesc::container()
                .column()
                .gap(8.0)
                .width(Dim::px(540.0))
                .height(Dim::px(600.0)),
            move |root| {
                root.selectable_text(
                    SELECTABLE_KEY,
                    SelectableTextDesc::new(
                        Rect::new(0.0, 0.0, 480.0, 48.0),
                        "alpha beta_word\ngamma delta",
                    ),
                );
                root.alert(
                    ALERT_KEY,
                    AlertDesc::new(
                        Rect::new(0.0, 0.0, 480.0, 68.0),
                        Severity::Error,
                        "Network timeout",
                    )
                    .with_message("Failed to reach upstream endpoint.")
                    .dismissible(),
                );
                let mut toast = ToastEntry::new(101, "Export complete", Severity::Success)
                    .with_message("Saved archive cleanly.")
                    .with_duration(1200.0);
                toast.y_spring.value = 0.0;
                toast.opacity_spring.value = 1.0;
                root.toast(TOAST_KEY, toast);
                root.banner(
                    BANNER_KEY,
                    BannerDesc::new(
                        Rect::new(0.0, 0.0, 480.0, 44.0),
                        "Hot reload finished",
                        Severity::Info,
                    ),
                );
                root.callout(
                    CALLOUT_KEY,
                    CalloutDesc::new(
                        Rect::new(0.0, 0.0, 480.0, 68.0),
                        "Heads up",
                        Severity::Warning,
                    )
                    .message("Check diagnostic logs."),
                );
                root.growl(
                    GROWL_KEY,
                    GrowlDesc::new(
                        Rect::new(0.0, 0.0, 480.0, 68.0),
                        GrowlSeverity::Success,
                        "Build succeeded",
                        "Zero warnings reported",
                    ),
                );
            },
        );
    }
}

fn drag_select(rt: &mut AppRuntime<SelectableNoticeApp>, start: Vec2, end: Vec2) {
    rt.pointer_move(start);
    rt.pointer_down(start, PointerButton::Left);
    rt.pointer_move(end);
    rt.pointer_up(end, PointerButton::Left);
    let _ = rt.frame(0.016);
}

fn click_at(rt: &mut AppRuntime<SelectableNoticeApp>, pos: Vec2, button: PointerButton) {
    rt.pointer_move(pos);
    rt.pointer_down(pos, button);
    rt.pointer_up(pos, button);
    let _ = rt.frame(0.016);
}

fn press_ctrl_key(rt: &mut AppRuntime<SelectableNoticeApp>, ch: char) {
    let mods = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };
    rt.dispatch(AppEvent::Key {
        key: AppKey::Character(ch),
        pressed: true,
        modifiers: mods,
    });
    let _ = rt.frame(0.016);
}

#[test]
fn selectable_text_supports_drag_double_triple_click_ctrl_c_and_context_menu() {
    let mut rt = AppRuntime::new(SelectableNoticeApp, Vec2::new(640.0, 680.0));
    let _ = rt.frame(0.016);

    let rect = rt
        .widget_rect(SELECTABLE_KEY)
        .expect("selectable text rect");
    let line0_y = rect.origin.y + 9.0;

    // 1. 鼠标拖选第一行前部文本并按 Ctrl+C 复制到剪贴板。
    drag_select(
        &mut rt,
        Vec2::new(rect.origin.x + 2.0, line0_y),
        Vec2::new(rect.origin.x + 42.0, line0_y),
    );
    let dragged = rt
        .widget_selected_text(SELECTABLE_KEY)
        .expect("drag should create non-empty selection");
    assert!(!dragged.is_empty());
    press_ctrl_key(&mut rt, 'c');
    assert_eq!(
        rt.context().clipboard_get().as_deref(),
        Some(dragged.as_str())
    );

    // 2. 双击选词（命中 `beta_word`）。
    let word_pos = Vec2::new(rect.origin.x + 62.0, line0_y);
    rt.pointer_move(word_pos);
    rt.pointer_down(word_pos, PointerButton::Left);
    rt.pointer_up(word_pos, PointerButton::Left);
    rt.pointer_down(word_pos, PointerButton::Left);
    rt.pointer_up(word_pos, PointerButton::Left);
    let _ = rt.frame(0.016);
    assert_eq!(
        rt.widget_selected_text(SELECTABLE_KEY).as_deref(),
        Some("beta_word")
    );
    press_ctrl_key(&mut rt, 'c');
    assert_eq!(rt.context().clipboard_get().as_deref(), Some("beta_word"));

    // 3. 三击全选跨行文本。
    rt.pointer_down(word_pos, PointerButton::Left);
    rt.pointer_up(word_pos, PointerButton::Left);
    let _ = rt.frame(0.016);
    assert_eq!(
        rt.widget_selected_text(SELECTABLE_KEY).as_deref(),
        Some("alpha beta_word\ngamma delta")
    );

    // 4. 清空选区后右键打开内置上下文菜单，点击「Select All」再右键点击「Copy」。
    rt.dispatch(AppEvent::Key {
        key: AppKey::Escape,
        pressed: true,
        modifiers: Modifiers::default(),
    });
    let _ = rt.frame(0.016);
    assert!(!rt.widget_has_active_text_selection(SELECTABLE_KEY));

    click_at(&mut rt, word_pos, PointerButton::Right);
    let select_all_rect = rt
        .builtin_text_context_menu_item_rect(1)
        .expect("Select All menu item should be open");
    click_at(&mut rt, select_all_rect.center(), PointerButton::Left);
    assert_eq!(
        rt.widget_selected_text(SELECTABLE_KEY).as_deref(),
        Some("alpha beta_word\ngamma delta")
    );

    rt.context_mut().clipboard_set("");
    click_at(&mut rt, word_pos, PointerButton::Right);
    let copy_rect = rt
        .builtin_text_context_menu_item_rect(0)
        .expect("Copy menu item should be open");
    click_at(&mut rt, copy_rect.center(), PointerButton::Left);
    assert_eq!(
        rt.context().clipboard_get().as_deref(),
        Some("alpha beta_word\ngamma delta")
    );
}

#[test]
fn all_five_notice_widgets_support_selection_ctrl_c_context_menu_and_preserve_buttons() {
    let mut rt = AppRuntime::new(SelectableNoticeApp, Vec2::new(640.0, 680.0));
    let _ = rt.frame(0.016);

    let cases = [
        (
            ALERT_KEY,
            "Network timeout\nFailed to reach upstream endpoint.",
        ),
        (TOAST_KEY, "Export complete\nSaved archive cleanly."),
        (BANNER_KEY, "Hot reload finished"),
        (CALLOUT_KEY, "Heads up\nCheck diagnostic logs."),
        (GROWL_KEY, "Build succeeded\nZero warnings reported"),
    ];

    for (key, expected_full) in cases {
        let rect = rt.widget_rect(key).expect("notice rect");
        let text_start = Vec2::new(rect.origin.x + 50.0, rect.origin.y + rect.height() * 0.4);
        let text_end = Vec2::new(rect.origin.x + 120.0, rect.origin.y + rect.height() * 0.4);

        // 拖选部分文本 + Ctrl+C 复制。
        drag_select(&mut rt, text_start, text_end);
        let dragged = rt
            .widget_selected_text(key)
            .expect("notice text should be drag-selectable");
        assert!(
            expected_full.contains(&dragged),
            "dragged `{dragged}` should belong to `{expected_full}`"
        );
        press_ctrl_key(&mut rt, 'c');
        assert_eq!(
            rt.context().clipboard_get().as_deref(),
            Some(dragged.as_str())
        );

        // 右键菜单「Select All」+ 右键菜单「Copy」复制整条文本。
        click_at(&mut rt, text_start, PointerButton::Right);
        let select_all_rect = rt
            .builtin_text_context_menu_item_rect(1)
            .expect("Select All menu item should open on notice right-click");
        click_at(&mut rt, select_all_rect.center(), PointerButton::Left);
        assert_eq!(rt.widget_selected_text(key).as_deref(), Some(expected_full));

        rt.context_mut().clipboard_set("");
        click_at(&mut rt, text_start, PointerButton::Right);
        let copy_rect = rt
            .builtin_text_context_menu_item_rect(0)
            .expect("Copy menu item should open on notice right-click");
        click_at(&mut rt, copy_rect.center(), PointerButton::Left);
        assert_eq!(rt.context().clipboard_get().as_deref(), Some(expected_full));
    }

    // 回归校验：Alert 一键复制按钮与 Callout 关闭按钮命中仍正常，未被文本选区劫持。
    rt.context_mut().clipboard_set("");
    let alert_rect = rt.widget_rect(ALERT_KEY).expect("alert rect");
    let alert_copy_rect = AlertDesc::new(alert_rect, Severity::Error, "Network timeout")
        .with_message("Failed to reach upstream endpoint.")
        .dismissible()
        .copy_rect()
        .expect("alert copy button rect");
    click_at(&mut rt, alert_copy_rect.center(), PointerButton::Left);
    assert_eq!(
        rt.context().clipboard_get().as_deref(),
        Some("Network timeout\nFailed to reach upstream endpoint.")
    );

    let callout_rect = rt.widget_rect(CALLOUT_KEY).expect("callout rect");
    let callout_close_rect = CalloutDesc::new(callout_rect, "Heads up", Severity::Warning)
        .message("Check diagnostic logs.")
        .close_rect()
        .expect("callout close button rect");
    click_at(&mut rt, callout_close_rect.center(), PointerButton::Left);
    // 关闭后 Callout 不再响应划词选区或复制。
    rt.context_mut().clipboard_set("");
    let callout_copy_rect = CalloutDesc::new(callout_rect, "Heads up", Severity::Warning)
        .message("Check diagnostic logs.")
        .copy_rect()
        .expect("callout copy button rect");
    click_at(&mut rt, callout_copy_rect.center(), PointerButton::Left);
    assert_eq!(
        rt.context().clipboard_get().as_deref(),
        Some(""),
        "callout should be dismissed and ignore copy clicks after close button is clicked"
    );
}

#[test]
fn toast_stack_pauses_expiration_while_hovered_or_text_selection_active() {
    let mut rt = AppRuntime::new(SelectableNoticeApp, Vec2::new(640.0, 680.0));
    let _ = rt.frame(0.016);

    let mut stack = ToastStack::new();
    stack.push(
        ToastEntry::new(101, "Export complete", Severity::Success)
            .with_message("Saved archive cleanly.")
            .with_duration(1200.0),
    );

    let toast_rect = rt.widget_rect(TOAST_KEY).expect("toast rect");
    let start = Vec2::new(toast_rect.origin.x + 50.0, toast_rect.origin.y + 24.0);
    let end = Vec2::new(toast_rect.origin.x + 130.0, toast_rect.origin.y + 24.0);

    // 1. 悬停 Toast 时暂停倒计时。
    rt.pointer_move(start);
    stack.set_hovered(toast_rect.contains_point(start));
    assert!(stack.paused());
    assert!(
        stack
            .tick(2000.0, unbound_anim::MotionPolicy::normal())
            .expired
            .is_empty()
    );

    // 2. 拖选 Toast 文本并移走指针：非空选区存在期间仍保持暂停。
    drag_select(&mut rt, start, end);
    let away = Vec2::new(4.0, 4.0);
    rt.pointer_move(away);
    stack.set_hovered(toast_rect.contains_point(away));
    stack.set_selection_active(rt.widget_has_active_text_selection(TOAST_KEY));
    assert!(!stack.hovered());
    assert!(stack.selection_active());
    assert!(stack.paused());
    assert!(
        stack
            .tick(3000.0, unbound_anim::MotionPolicy::normal())
            .expired
            .is_empty()
    );

    // 3. 按 Escape 清空选区后，倒计时恢复并进入退场动画，弹簧收敛后移出。
    rt.dispatch(AppEvent::Key {
        key: AppKey::Escape,
        pressed: true,
        modifiers: Modifiers::default(),
    });
    let _ = rt.frame(0.016);
    stack.set_selection_active(rt.widget_has_active_text_selection(TOAST_KEY));
    assert!(!stack.selection_active());
    assert!(!stack.paused());
    let mut expired = stack
        .tick(1200.0, unbound_anim::MotionPolicy::normal())
        .expired;
    for _ in 0..120 {
        if !expired.is_empty() {
            break;
        }
        expired.extend(
            stack
                .tick(16.0, unbound_anim::MotionPolicy::normal())
                .expired,
        );
    }
    assert_eq!(expired, vec![101]);
    assert!(stack.is_empty());
}
