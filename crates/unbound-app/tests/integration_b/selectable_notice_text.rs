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

    rt.pointer_down(word_pos, PointerButton::Left);
    rt.pointer_up(word_pos, PointerButton::Left);
    let _ = rt.frame(0.016);
    assert_eq!(
        rt.widget_selected_text(SELECTABLE_KEY).as_deref(),
        Some("alpha beta_word\ngamma delta")
    );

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

    rt.pointer_move(start);
    stack.set_hovered(toast_rect.contains_point(start));
    assert!(stack.paused());
    assert!(
        stack
            .tick(2000.0, unbound_anim::MotionPolicy::normal())
            .expired
            .is_empty()
    );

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

    rt.dispatch(AppEvent::Key {
        key: AppKey::Escape,
        pressed: true,
        modifiers: Modifiers::default(),
    });
    let _ = rt.frame(0.016);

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

    click_at(&mut rt, Vec2::new(40.0, 32.0), PointerButton::Right);
    let copy_rect = rt
        .builtin_text_context_menu_item_rect_by_id(unbound_app::BUILTIN_COPY_TEXT_MENU_ID)
        .expect("bare text arena span should open builtin CopyOnly context menu");
    click_at(&mut rt, copy_rect.center(), PointerButton::Left);
    assert_eq!(
        rt.context().clipboard_get().as_deref(),
        Some("Full unelided status message beyond visual ellipsis")
    );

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
