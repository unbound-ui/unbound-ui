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
    AlertDesc, BannerDesc, NoticeEntry, SelectableTextDesc, Severity, ToastEntry, ToastStack,
};

const ROOT_KEY: u64 = 0x9930_0001;
const SELECTABLE_KEY: u64 = 0x9930_0002;
const ALERT_KEY: u64 = 0x9930_0003;
const TOAST_KEY: u64 = 0x9930_0004;
const BANNER_KEY: u64 = 0x9930_0005;
const STANDARD_NOTICE_KEY: u64 = 0x9930_0006;
const SYSTEM_BANNER_KEY: u64 = 0x9930_0007;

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
                root.add(
                    STANDARD_NOTICE_KEY,
                    NoticeEntry::standard_card(201, "Heads up", "Check diagnostic logs.")
                        .with_severity(Severity::Warning),
                );
                root.add(
                    SYSTEM_BANNER_KEY,
                    NoticeEntry::system_banner(202, "Build succeeded", "Zero warnings reported")
                        .with_severity(Severity::Success),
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

fn click_at<A: Application>(rt: &mut AppRuntime<A>, pos: Vec2, button: PointerButton) {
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
fn unified_notice_family_supports_selection_ctrl_c_context_menu_and_preserves_buttons() {
    let mut rt = AppRuntime::new(SelectableNoticeApp, Vec2::new(640.0, 680.0));
    let _ = rt.frame(0.016);

    let cases = [
        (
            ALERT_KEY,
            "Network timeout\nFailed to reach upstream endpoint.",
        ),
        (TOAST_KEY, "Export complete\nSaved archive cleanly."),
        (BANNER_KEY, "Hot reload finished"),
        (STANDARD_NOTICE_KEY, "Heads up\nCheck diagnostic logs."),
        (SYSTEM_BANNER_KEY, "Build succeeded\nZero warnings reported"),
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

    // 回归校验：Alert 与 NoticeEntry 一键复制按钮命中仍正常，未被文本选区劫持。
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

    rt.context_mut().clipboard_set("");
    let notice_rect = rt
        .widget_rect(STANDARD_NOTICE_KEY)
        .expect("standard notice rect");
    let notice_probe = NoticeEntry::standard_card(201, "Heads up", "Check diagnostic logs.")
        .with_severity(Severity::Warning);
    let notice_copy_rect = unbound_widgets::layout_notice_card(&notice_probe, notice_rect, false)
        .copy_rect
        .expect("standard notice copy button rect");
    click_at(&mut rt, notice_copy_rect.center(), PointerButton::Left);
    assert_eq!(
        rt.context().clipboard_get().as_deref(),
        Some("Heads up\nCheck diagnostic logs.")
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

#[test]
fn builtin_text_context_menu_uses_semantic_ids_and_shift_f10_fallback() {
    let mut rt = AppRuntime::new(SelectableNoticeApp, Vec2::new(640.0, 680.0));
    let _ = rt.frame(0.016);

    // 1. 既有可选中文本右键打开 Selectable 档菜单（含 builtin.copy_text 与 builtin.select_all）。
    let sel_rect = rt.widget_rect(SELECTABLE_KEY).expect("selectable rect");
    let word_pos = Vec2::new(sel_rect.origin.x + 12.0, sel_rect.origin.y + 10.0);
    click_at(&mut rt, word_pos, PointerButton::Right);
    let copy_rect = rt
        .builtin_text_context_menu_item_rect_by_id(unbound_app::BUILTIN_COPY_TEXT_MENU_ID)
        .expect("builtin.copy_text should exist on selectable widget");
    let select_all_rect = rt
        .builtin_text_context_menu_item_rect_by_id(unbound_app::BUILTIN_SELECT_ALL_MENU_ID)
        .expect("builtin.select_all should exist on selectable widget");
    assert!(copy_rect.height() > 0.0 && select_all_rect.height() > 0.0);

    // 按 Escape 关闭菜单。
    rt.dispatch(AppEvent::Key {
        key: AppKey::Escape,
        pressed: true,
        modifiers: Modifiers::default(),
    });
    let _ = rt.frame(0.016);

    // 2. 通过 Shift+F10 键盘触发焦点元素回退菜单（与鼠标右键共享 helper）。
    rt.focus_node(Some(SELECTABLE_KEY));
    let _ = rt.frame(0.016);
    rt.key(
        AppKey::F(10),
        true,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    let _ = rt.frame(0.016);
    assert!(
        rt.builtin_text_context_menu_item_rect_by_id(unbound_app::BUILTIN_COPY_TEXT_MENU_ID)
            .is_some(),
        "Shift+F10 should open builtin text context menu via shared fallback"
    );
}

#[test]
fn builtin_text_context_menu_routes_tail_system_group_items() {
    let mut rt = AppRuntime::new(SelectableNoticeApp, Vec2::new(640.0, 680.0));
    rt.set_devtools_policy(unbound_devtools::DevToolsPolicy::Enabled);
    rt.set_context_menu_screenshot_policy(unbound_app::ContextMenuScreenshotPolicy::Always);
    let _ = rt.frame(0.016);

    let sel_rect = rt.widget_rect(SELECTABLE_KEY).expect("selectable rect");
    let word_pos = Vec2::new(sel_rect.origin.x + 12.0, sel_rect.origin.y + 10.0);

    // 1. 内置文本菜单左键快路径点击 builtin.copy_screenshot 不得被吞掉，必须进入待截图状态。
    click_at(&mut rt, word_pos, PointerButton::Right);
    let shot_rect = rt
        .builtin_text_context_menu_item_rect_by_id(
            unbound_devtools::BUILTIN_COPY_SCREENSHOT_MENU_ID,
        )
        .expect("builtin.copy_screenshot should be appended to builtin text menu");
    click_at(&mut rt, shot_rect.center(), PointerButton::Left);
    assert!(
        rt.has_pending_clipboard_screenshot(),
        "clicking builtin.copy_screenshot in builtin text menu must schedule screenshot"
    );
    rt.cancel_pending_clipboard_screenshot();

    // 2. 内置文本菜单左键快路径点击 devtools.inspect_element 不得被吞掉，必须开启 DevTools。
    click_at(&mut rt, word_pos, PointerButton::Right);
    let inspect_rect = rt
        .builtin_text_context_menu_item_rect_by_id(
            unbound_devtools::DEVTOOLS_INSPECT_CONTEXT_MENU_ID,
        )
        .expect("devtools.inspect_element should be appended to builtin text menu");
    click_at(&mut rt, inspect_rect.center(), PointerButton::Left);
    assert!(
        rt.inspector().enabled(),
        "clicking devtools.inspect_element in builtin text menu must open DevTools"
    );
}

#[test]
fn bare_text_arena_end_to_end_right_click_copies_full_unelided_text() {
    struct ArenaTextApp;
    impl Application for ArenaTextApp {
        type State = ();

        fn init(&mut self, _ctx: &mut unbound_app::AppContext) {}

        fn reduce(
            &mut self,
            _state: &mut (),
            _event: AppEvent,
            _ctx: &mut unbound_app::AppContext,
        ) -> unbound_app::EventOutcome {
            unbound_app::EventOutcome::default()
        }

        fn view(&mut self, _state: &(), view: &mut unbound_app::ViewBuilder<'_>) {
            view.container(
                0xBEEF,
                RawNodeDesc::container().size(640.0, 480.0),
                |_ui| {},
            );
            let unelided = "Full unelided status message beyond visual ellipsis";
            let mut arena = String::from(unelided);
            let clipped = "Clipped invisible text";
            let clipped_start = arena.len();
            arena.push_str(clipped);
            let spans = vec![
                unbound_app::TextHitSpan {
                    rect: Rect::new(20.0, 20.0, 140.0, 24.0),
                    clip_idx: u32::MAX,
                    z: 10,
                    start: 0,
                    end: unelided.len(),
                },
                unbound_app::TextHitSpan {
                    rect: Rect::new(20.0, 80.0, 140.0, 24.0),
                    clip_idx: 0,
                    z: 10,
                    start: clipped_start,
                    end: arena.len(),
                },
            ];
            let clips = vec![[20.0, 0.0, 160.0, 60.0]];
            view.set_frame_text_arena(arena, spans, clips);
        }
    }

    let mut rt = AppRuntime::new(ArenaTextApp, Vec2::new(640.0, 480.0));
    let _ = rt.frame(0.016);

    // 命中未裁剪的截断原文：右键弹出 CopyOnly 并复制完整原文。
    click_at(&mut rt, Vec2::new(40.0, 32.0), PointerButton::Right);
    let copy_rect = rt
        .builtin_text_context_menu_item_rect_by_id(unbound_app::BUILTIN_COPY_TEXT_MENU_ID)
        .expect("bare text arena span should open builtin CopyOnly context menu");
    click_at(&mut rt, copy_rect.center(), PointerButton::Left);
    assert_eq!(
        rt.context().clipboard_get().as_deref(),
        Some("Full unelided status message beyond visual ellipsis")
    );

    // 命中被裁剪在 clip AABB 之外的文本：不得误弹复制菜单。
    click_at(&mut rt, Vec2::new(40.0, 92.0), PointerButton::Right);
    assert!(
        rt.builtin_text_context_menu_item_rect_by_id(unbound_app::BUILTIN_COPY_TEXT_MENU_ID)
            .is_none(),
        "clipped text arena span must not open builtin text context menu"
    );
}

#[test]
fn blank_area_and_non_copyable_open_system_only_menu_without_copy_text() {
    struct VisualAndProtectedApp;

    impl Application for VisualAndProtectedApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut (),
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &(), view: &mut ViewBuilder<'_>) {
            view.container(
                0xC100,
                RawNodeDesc::container()
                    .column()
                    .width(Dim::px(640.0))
                    .height(Dim::px(480.0)),
                |root| {
                    root.add(
                        0xC101,
                        NoticeEntry::standard_card(301, "Secret Key", "DO-NOT-COPY-TOKEN")
                            .with_severity(Severity::Warning)
                            .with_copyable(false),
                    );
                },
            );
        }
    }

    let mut rt = AppRuntime::new(VisualAndProtectedApp, Vec2::new(640.0, 480.0));
    let _ = rt.frame(0.016);

    // 1. 空白区（target == None）右键：移除硬短路后弹出 SystemOnly（仅系统组，不含 Copy/SelectAll）。
    click_at(&mut rt, Vec2::new(500.0, 380.0), PointerButton::Right);
    assert!(
        rt.builtin_text_context_menu_item_rect_by_id(unbound_app::BUILTIN_COPY_TEXT_MENU_ID)
            .is_none(),
        "SystemOnly menu on blank area must not include builtin.copy_text"
    );
    assert!(
        rt.builtin_text_context_menu_item_rect_by_id(unbound_app::BUILTIN_SELECT_ALL_MENU_ID)
            .is_none(),
        "SystemOnly menu on blank area must not include builtin.select_all"
    );
    assert!(
        rt.builtin_text_context_menu_item_rect_by_id(
            unbound_devtools::BUILTIN_COPY_SCREENSHOT_MENU_ID
        )
        .is_some(),
        "SystemOnly menu must include copy screenshot action under default policy"
    );
    assert!(
        rt.builtin_text_context_menu_item_rect_by_id(
            unbound_devtools::DEVTOOLS_INSPECT_CONTEXT_MENU_ID
        )
        .is_some(),
        "SystemOnly menu must include inspect element action under default policy"
    );

    // 2. 命中 copyable:false 卡片：绝不注入 builtin.copy_text，也不复制敏感文本。
    rt.context_mut().clipboard_set("");
    let protected_rect = rt.widget_rect(0xC101).expect("protected notice rect");
    click_at(&mut rt, protected_rect.center(), PointerButton::Right);
    assert!(
        rt.builtin_text_context_menu_item_rect_by_id(unbound_app::BUILTIN_COPY_TEXT_MENU_ID)
            .is_none(),
        "copyable:false card must not expose builtin.copy_text"
    );
    assert!(
        rt.builtin_text_context_menu_item_rect_by_id(
            unbound_devtools::DEVTOOLS_INSPECT_CONTEXT_MENU_ID
        )
        .is_some(),
        "copyable:false card may still expose system inspect item"
    );
    assert_eq!(rt.context().clipboard_get().as_deref(), Some(""));
}

#[test]
fn emitted_text_widgets_coexist_with_view_frame_text_arena() {
    struct CoexistTextApp;

    impl Application for CoexistTextApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut (),
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &(), view: &mut ViewBuilder<'_>) {
            view.container(
                0xC200,
                RawNodeDesc::container()
                    .column()
                    .gap(8.0)
                    .width(Dim::px(480.0))
                    .height(Dim::px(320.0)),
                |root| {
                    root.text_inline(
                        0xC201,
                        "Emitted inline full text",
                        unbound_text::TextStyle::sized(14.0),
                        unbound_theme::Token::TEXT_PRIMARY,
                    );
                },
            );
            let canvas_text = "Canvas coexistence text";
            view.set_frame_text_arena(
                canvas_text.to_owned(),
                vec![unbound_app::TextHitSpan {
                    rect: Rect::new(20.0, 220.0, 180.0, 24.0),
                    clip_idx: 0,
                    z: 10,
                    start: 0,
                    end: canvas_text.len(),
                }],
                vec![[0.0, 200.0, 240.0, 260.0]],
            );
        }
    }

    let mut rt = AppRuntime::new(CoexistTextApp, Vec2::new(480.0, 320.0));
    let _ = rt.frame(0.016);

    let arena = rt.last_frame_text_arena();
    assert_eq!(
        arena.hit_test(Vec2::new(40.0, 232.0)),
        Some("Canvas coexistence text"),
        "view.set_frame_text_arena span must survive emit phase"
    );
    let inline_rect = rt.widget_rect(0xC201).expect("inline text rect");
    assert_eq!(
        arena.hit_test(inline_rect.center()),
        Some("Emitted inline full text"),
        "emit_text_inline must append span into FrameTextArena"
    );
    for span in &arena.spans {
        if span.clip_idx != u32::MAX {
            assert!(
                (span.clip_idx as usize) < arena.clip_aabbs.len(),
                "clip_idx {} must be in bounds of clip_aabbs len {}",
                span.clip_idx,
                arena.clip_aabbs.len()
            );
        }
    }
}
