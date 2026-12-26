use std::path::PathBuf;
use std::time::{Duration, Instant};

use unbound_abi::{Dim, RawNodeDesc};
use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome, FocusCause,
    KeyScope, Modifiers, PathPickerDialogOptions, ViewBuilder,
};
use unbound_math::{Rect, Vec2};
use unbound_platform::set_mock_dialog_path;
use unbound_widgets::{
    ButtonDesc, PATH_PICKER_BROWSE_BUTTON_WIDTH, PathPickerDesc, PathPickerMode, TextInputDesc,
};

#[test]
fn nested_key_scope_path_picker_read_write_and_browse_action_align() {
    #[derive(Clone, Debug, PartialEq, Eq)]
    enum Action {
        BrowseClicked,
    }

    struct ScopedState {
        path: String,
        changes: Vec<String>,
        browse_clicks: usize,
    }

    struct ScopedApp;
    impl Application for ScopedApp {
        type State = ScopedState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            ScopedState {
                path: r"C:\Workspace\Project".to_owned(),
                changes: Vec::new(),
                browse_clicks: 0,
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Click { node, .. } = event {
                if let Some(Action::BrowseClicked) = ctx.take_action::<Action>(node) {
                    state.browse_clicks += 1;
                    return EventOutcome::new(DirtyFlags::ALL);
                }
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let wrap = RawNodeDesc::container().column().width(Dim::px(440.0));
            ui.container(10, wrap, |col| {
                col.scope("settings", |settings| {
                    settings.scope("storage", |storage| {
                        let desc = PathPickerDesc::directory(state.path.clone())
                            .with_browse_tooltip("Browse storage folder");
                        storage.path_picker_action::<ScopedState, Action>(
                            42,
                            desc,
                            |s, v| {
                                s.path = v.to_owned();
                                s.changes.push(v.to_owned());
                            },
                            Action::BrowseClicked,
                        );
                    });
                });
            });
        }
    }

    let mut rt = AppRuntime::new(ScopedApp, Vec2::new(640.0, 240.0));
    let _ = rt.frame(0.0);

    let scoped_root = KeyScope::root()
        .scope("settings")
        .scope("storage")
        .key(42u64);
    let scoped_browse = PathPickerDesc::browse_key(scoped_root);

    assert_eq!(
        rt.context().path_picker_value(scoped_root).as_deref(),
        Some(r"C:\Workspace\Project")
    );

    rt.context_mut()
        .set_path_picker_value(scoped_root, r"C:\Workspace\Updated");
    assert_eq!(
        rt.context().path_picker_value(scoped_root).as_deref(),
        Some(r"C:\Workspace\Updated")
    );

    let browse_rect = rt
        .widget_rect(scoped_browse)
        .expect("scoped browse button rect");
    let _ = rt.dispatch(AppEvent::Click {
        node: scoped_browse,
        pos: browse_rect.center(),
        count: 1,
    });
    assert_eq!(rt.state().browse_clicks, 1);
}

#[test]
fn responsive_hysteresis_same_frame_switch_and_validation_zero_layout_shift() {
    struct ResponsiveState {
        width: f32,
        path: String,
    }

    struct ResponsiveApp;
    impl Application for ResponsiveApp {
        type State = ResponsiveState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            ResponsiveState {
                width: 400.0,
                path: r"C:\Valid\Path".to_owned(),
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

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let wrap = RawNodeDesc::container()
                .column()
                .width(Dim::px(state.width))
                .gap(8.0);
            ui.container(10, wrap, |col| {
                col.path_picker_bound::<ResponsiveState>(
                    100,
                    PathPickerDesc::directory(state.path.clone())
                        .with_browse_tooltip("Choose folder"),
                    |s, v| s.path = v.to_owned(),
                );
                col.button(200, ButtonDesc::new(Rect::ZERO, "Sibling"));
            });
        }
    }

    let mut rt = AppRuntime::new(ResponsiveApp, Vec2::new(640.0, 320.0));
    let _ = rt.frame(0.0);

    let browse_key = PathPickerDesc::browse_key(100);
    let sibling_before = rt.widget_rect(200).expect("sibling rect before");

    let wide_w = rt.widget_rect(browse_key).expect("wide browse").size.x;
    assert!(
        wide_w > PATH_PICKER_BROWSE_BUTTON_WIDTH + 10.0,
        "expected expanded browse button at 400px, got {wide_w}"
    );

    rt.state_mut().path = r"C:\Invalid*Path".to_owned();
    rt.context_mut()
        .set_path_picker_value(100, r"C:\Invalid*Path");
    rt.request_full_rebuild();
    let _ = rt.frame(1.0 / 60.0);
    let sibling_invalid = rt.widget_rect(200).expect("sibling rect invalid");
    assert_eq!(
        sibling_before, sibling_invalid,
        "validation error toggle must cause 0x0px layout shift"
    );

    rt.state_mut().width = 350.0;
    rt.request_full_rebuild();
    let _ = rt.frame(2.0 / 60.0);
    let hyst_wide_w = rt.widget_rect(browse_key).expect("hyst wide").size.x;
    assert!(
        hyst_wide_w > PATH_PICKER_BROWSE_BUTTON_WIDTH + 10.0,
        "expected hysteresis to keep expanded mode at 350px, got {hyst_wide_w}"
    );

    rt.state_mut().width = 300.0;
    rt.request_full_rebuild();
    let _ = rt.frame(3.0 / 60.0);
    let compact_rect = rt.widget_rect(browse_key).expect("compact browse");
    assert!(
        (compact_rect.size.x - PATH_PICKER_BROWSE_BUTTON_WIDTH).abs() < 0.5,
        "expected 32px compact button at 300px in same frame, got {}",
        compact_rect.size.x
    );

    rt.state_mut().width = 350.0;
    rt.request_full_rebuild();
    let _ = rt.frame(4.0 / 60.0);
    let hyst_compact_w = rt.widget_rect(browse_key).expect("hyst compact").size.x;
    assert!(
        (hyst_compact_w - PATH_PICKER_BROWSE_BUTTON_WIDTH).abs() < 0.5,
        "expected hysteresis to keep compact mode at 350px, got {hyst_compact_w}"
    );

    rt.state_mut().width = 360.0;
    rt.request_full_rebuild();
    let _ = rt.frame(5.0 / 60.0);
    let reexpanded_w = rt
        .widget_rect(browse_key)
        .expect("reexpanded browse")
        .size
        .x;
    assert!(
        reexpanded_w > PATH_PICKER_BROWSE_BUTTON_WIDTH + 10.0,
        "expected expanded mode at 360px, got {reexpanded_w}"
    );
}

#[test]
fn paste_quote_stripping_enter_blur_commit_dedup_and_tab_order() {
    struct CommitState {
        path: String,
        plain: String,
        changes: Vec<String>,
        commits: Vec<String>,
    }

    struct CommitApp;
    impl Application for CommitApp {
        type State = CommitState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            CommitState {
                path: String::new(),
                plain: String::new(),
                changes: Vec::new(),
                commits: Vec::new(),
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

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let wrap = RawNodeDesc::container()
                .column()
                .width(Dim::px(440.0))
                .gap(8.0);
            ui.container(10, wrap, |col| {
                col.path_picker_bound_with_commit::<CommitState>(
                    50,
                    PathPickerDesc::directory(state.path.clone()).with_allow_empty(true),
                    |s, v| {
                        s.path = v.to_owned();
                        s.changes.push(v.to_owned());
                    },
                    |s, v| {
                        s.commits.push(v.to_owned());
                    },
                );
                col.text_input_bound::<CommitState>(
                    60,
                    TextInputDesc::new(Rect::ZERO).placeholder("Plain"),
                    |s, v| s.plain = v.to_owned(),
                );
            });
        }
    }

    let mut rt = AppRuntime::new(CommitApp, Vec2::new(600.0, 260.0));
    let _ = rt.frame(0.0);

    let input_key = PathPickerDesc::input_key(50);
    let browse_key = PathPickerDesc::browse_key(50);
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };

    rt.context_mut().request_focus = Some((input_key, FocusCause::Programmatic));
    let _ = rt.dispatch(AppEvent::Custom {
        id: 0,
        payload: String::new(),
    });
    rt.context_mut()
        .clipboard_set("  \"C:\\Program Files\\Demo App\"  \r\n");
    let _ = rt.key(AppKey::Character('v'), true, ctrl);
    assert_eq!(rt.state().path, r"C:\Program Files\Demo App");
    assert_eq!(
        rt.state().changes,
        vec![r"C:\Program Files\Demo App".to_owned()]
    );
    assert!(rt.state().commits.is_empty());

    let _ = rt.key(AppKey::Enter, true, Modifiers::default());
    assert_eq!(
        rt.state().commits,
        vec![r"C:\Program Files\Demo App".to_owned()]
    );

    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    assert_eq!(rt.context().focused_raw(), Some(browse_key));
    assert_eq!(rt.state().commits.len(), 1);

    rt.context_mut().request_focus = Some((input_key, FocusCause::Programmatic));
    let _ = rt.dispatch(AppEvent::Custom {
        id: 1,
        payload: String::new(),
    });
    let _ = rt.text(r"\Data");
    assert_eq!(rt.state().path, r"C:\Program Files\Demo App\Data");
    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    assert_eq!(rt.context().focused_raw(), Some(browse_key));
    assert_eq!(
        rt.state().commits,
        vec![
            r"C:\Program Files\Demo App".to_owned(),
            r"C:\Program Files\Demo App\Data".to_owned(),
        ]
    );

    rt.context_mut().request_focus = Some((60, FocusCause::Programmatic));
    let _ = rt.dispatch(AppEvent::Custom {
        id: 2,
        payload: String::new(),
    });
    rt.context_mut().clipboard_set("\"quoted text\"");
    let _ = rt.key(AppKey::Character('v'), true, ctrl);
    assert_eq!(rt.state().plain, "\"quoted text\"");
}

#[test]
fn managed_path_picker_reentrancy_cancel_append_subdir_focus_return_and_modes() {
    struct ManagedState {
        dir_path: String,
        save_path: String,
        dir_changes: Vec<String>,
        dir_commits: Vec<String>,
        save_commits: Vec<String>,
        completed: Vec<(u64, Option<PathBuf>)>,
    }

    struct ManagedApp;
    impl Application for ManagedApp {
        type State = ManagedState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            ManagedState {
                dir_path: r"C:\Initial".to_owned(),
                save_path: String::new(),
                dir_changes: Vec::new(),
                dir_commits: Vec::new(),
                save_commits: Vec::new(),
                completed: Vec::new(),
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::PathPickerDialogCompleted { key, path } = event {
                state.completed.push((key, path));
                return EventOutcome::new(DirtyFlags::ALL);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let wrap = RawNodeDesc::container()
                .column()
                .width(Dim::px(440.0))
                .gap(8.0);
            ui.container(10, wrap, |col| {
                let dir_opts = PathPickerDialogOptions::new()
                    .with_title("Pick root folder")
                    .with_append_subdir("Library");
                col.path_picker_managed_with_commit::<ManagedState>(
                    77,
                    PathPickerDesc::directory(state.dir_path.clone()),
                    dir_opts,
                    |s, v| {
                        s.dir_path = v.to_owned();
                        s.dir_changes.push(v.to_owned());
                    },
                    |s, v| {
                        s.dir_commits.push(v.to_owned());
                    },
                );

                let save_opts = PathPickerDialogOptions::new()
                    .with_title("Save export")
                    .with_default_name("export.json")
                    .with_filter("JSON", "*.json");
                let save_desc = PathPickerDesc::new(state.save_path.clone())
                    .with_mode(PathPickerMode::SaveFile)
                    .with_allow_empty(true);
                col.path_picker_managed_with_commit::<ManagedState>(
                    88,
                    save_desc,
                    save_opts,
                    |s, v| s.save_path = v.to_owned(),
                    |s, v| s.save_commits.push(v.to_owned()),
                );
            });
        }
    }

    let mut rt = AppRuntime::new(ManagedApp, Vec2::new(600.0, 260.0));
    let _ = rt.frame(0.0);

    let dir_browse = PathPickerDesc::browse_key(77);
    let save_browse = PathPickerDesc::browse_key(88);

    set_mock_dialog_path(Some(PathBuf::from(r"C:\Users\Demo")));
    let _ = rt.dispatch(AppEvent::Click {
        node: dir_browse,
        pos: Vec2::ZERO,
        count: 1,
    });
    let _ = rt.dispatch(AppEvent::Click {
        node: dir_browse,
        pos: Vec2::ZERO,
        count: 1,
    });

    let deadline = Instant::now() + Duration::from_secs(2);
    while rt.state().completed.is_empty() && Instant::now() < deadline {
        let _ = rt.poll_async();
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(30));
    let _ = rt.poll_async();

    assert_eq!(rt.state().completed.len(), 1);
    assert_eq!(rt.state().dir_path, r"C:\Users\Demo\Library");
    assert_eq!(
        rt.state().dir_changes,
        vec![r"C:\Users\Demo\Library".to_owned()]
    );
    assert_eq!(
        rt.state().dir_commits,
        vec![r"C:\Users\Demo\Library".to_owned()]
    );
    assert_eq!(rt.context().focused_raw(), Some(dir_browse));

    let _ = rt.dispatch(AppEvent::PathPickerDialogCompleted {
        key: 77,
        path: None,
    });
    assert_eq!(rt.state().dir_path, r"C:\Users\Demo\Library");
    assert_eq!(rt.state().dir_changes.len(), 1);
    assert_eq!(rt.state().dir_commits.len(), 1);
    assert_eq!(rt.state().completed.len(), 2);
    assert_eq!(rt.state().completed[1], (77, None));
    assert_eq!(rt.context().focused_raw(), Some(dir_browse));

    set_mock_dialog_path(Some(PathBuf::from(r"C:\Archive\Library")));
    let _ = rt.dispatch(AppEvent::Click {
        node: dir_browse,
        pos: Vec2::ZERO,
        count: 1,
    });
    let deadline = Instant::now() + Duration::from_secs(2);
    while rt.state().completed.len() < 3 && Instant::now() < deadline {
        let _ = rt.poll_async();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(rt.state().dir_path, r"C:\Archive\Library");
    assert_eq!(rt.state().dir_commits.len(), 2);

    set_mock_dialog_path(Some(PathBuf::from(r"C:\Exports\report.json")));
    let _ = rt.dispatch(AppEvent::Click {
        node: save_browse,
        pos: Vec2::ZERO,
        count: 1,
    });
    let deadline = Instant::now() + Duration::from_secs(2);
    while rt.state().completed.len() < 4 && Instant::now() < deadline {
        let _ = rt.poll_async();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(rt.state().save_path, r"C:\Exports\report.json");
    assert_eq!(
        rt.state().save_commits,
        vec![r"C:\Exports\report.json".to_owned()]
    );
    assert_eq!(rt.context().focused_raw(), Some(save_browse));

    set_mock_dialog_path(None);
}

#[test]
fn path_picker_validation_focus_hover_bubble_zero_layout_shift_and_custom_error_channel() {
    use unbound_widgets::text_input::ValidationState;

    struct ValidationStateApp {
        path: String,
        allow_relative: bool,
        custom_error: Option<String>,
        custom_validation: ValidationState,
        sibling_clicks: usize,
    }

    struct ValidationApp;
    impl Application for ValidationApp {
        type State = ValidationStateApp;

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            ValidationStateApp {
                path: r"C:\Workspace\ok.png".to_owned(),
                allow_relative: false,
                custom_error: None,
                custom_validation: ValidationState::None,
                sibling_clicks: 0,
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Click { node: 200, .. } = event {
                state.sibling_clicks += 1;
                return EventOutcome::new(DirtyFlags::NONE);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let wrap = RawNodeDesc::container()
                .column()
                .width(Dim::px(420.0))
                .gap(8.0);
            ui.container(10, wrap, |col| {
                let mut desc = PathPickerDesc::file(state.path.clone())
                    .with_accept_extensions(["png", "jpg"])
                    .with_allow_relative(state.allow_relative);
                if state.custom_validation != ValidationState::None {
                    desc = desc.with_validation(state.custom_validation);
                }
                if let Some(err) = state.custom_error.as_deref() {
                    desc = desc.with_error_text(err);
                }
                col.path_picker_bound::<ValidationStateApp>(100, desc, |s, v| {
                    s.path = v.to_owned();
                });
                col.button(200, ButtonDesc::new(Rect::ZERO, "Sibling"));
            });
        }
    }

    let mut rt = AppRuntime::new(ValidationApp, Vec2::new(640.0, 320.0));
    let _ = rt.frame(0.0);

    let input_key = PathPickerDesc::input_key(100);
    let tip_key = PathPickerDesc::validation_tooltip_key(100);
    let input_rect = rt.widget_rect(input_key).expect("input rect");
    let sibling_valid_rect = rt.widget_rect(200).expect("sibling rect valid");

    assert!(
        rt.widget_rect(tip_key).is_none(),
        "valid path must not show validation bubble"
    );

    rt.context_mut().request_focus = Some((input_key, FocusCause::Programmatic));
    let _ = rt.dispatch(AppEvent::Custom {
        id: 0,
        payload: String::new(),
    });
    rt.state_mut().path = "asdfgh".to_owned();
    rt.context_mut().set_path_picker_value(100, "asdfgh");
    rt.request_full_rebuild();
    let _ = rt.frame(0.016);

    assert_eq!(
        rt.context().focused_raw(),
        Some(input_key),
        "validation bubble must never steal focus from input"
    );
    let tip_rect = rt
        .widget_rect(tip_key)
        .expect("focused invalid PathPicker must immediately show validation bubble");
    assert!(
        tip_rect.origin.y >= input_rect.max().y - 0.5,
        "validation bubble ({tip_rect:?}) must anchor directly below input ({input_rect:?})"
    );
    assert_eq!(
        rt.widget_rect(200).expect("sibling rect invalid"),
        sibling_valid_rect,
        "switching valid -> invalid must produce 0x0px layout shift"
    );

    for bad in [
        "Z:",
        "Z:foo",
        r"\\",
        r"\\server",
        r"C:\Workspace\",
        r"C:\Workspace\doc.txt",
    ] {
        rt.state_mut().path = bad.to_owned();
        rt.context_mut().set_path_picker_value(100, bad);
        rt.request_full_rebuild();
        let _ = rt.frame(0.032);
        assert!(
            rt.widget_rect(tip_key).is_some(),
            "focused invalid input {bad:?} must display validation bubble"
        );
    }

    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.pointer_move(Vec2::new(600.0, 300.0));
    let _ = rt.frame(0.048);
    assert!(
        rt.widget_rect(tip_key).is_none(),
        "unfocused and unhovered PathPicker must hide validation bubble"
    );

    let trailing_icon_point = Vec2::new(input_rect.max().x - 12.0, input_rect.center().y);
    let _ = rt.pointer_move(trailing_icon_point);
    let _ = rt.frame(0.064);
    assert!(
        rt.widget_rect(tip_key).is_some(),
        "hovering trailing status icon area must show validation bubble"
    );

    rt.state_mut().path = r"C:\Workspace\ok.png".to_owned();
    rt.context_mut()
        .set_path_picker_value(100, r"C:\Workspace\ok.png");
    rt.state_mut().custom_validation = ValidationState::Warning;
    rt.state_mut().custom_error = Some("File does not exist on disk yet".to_owned());
    rt.request_full_rebuild();
    let _ = rt.frame(0.080);
    assert!(
        rt.widget_rect(tip_key).is_some(),
        "business with_error_text + Warning must reuse validation bubble channel"
    );
    assert_eq!(
        rt.widget_rect(200).expect("sibling rect custom warning"),
        sibling_valid_rect,
        "business custom warning must preserve 0x0px layout shift"
    );

    rt.state_mut().custom_error = None;
    rt.state_mut().custom_validation = ValidationState::None;
    rt.state_mut().allow_relative = true;
    rt.state_mut().path = "./assets/cover.png".to_owned();
    rt.context_mut()
        .set_path_picker_value(100, "./assets/cover.png");
    rt.request_full_rebuild();
    let _ = rt.frame(0.096);
    assert!(
        rt.widget_rect(tip_key).is_none(),
        "allow_relative(true) must accept relative file path with matching extension"
    );
}

#[test]
fn async_path_completer_debounce_seq_limit_and_mode_extension_filtering() {
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    use unbound_app::path_completion::{
        AsyncPathCompleter, PATH_COMPLETION_MAX_ENTRIES, is_bare_unc_host,
        normalize_drive_prefix_input,
    };
    use unbound_widgets::PathPickerMode;

    assert!(is_bare_unc_host(r"\\"));
    assert!(is_bare_unc_host(r"\\server"));
    assert!(is_bare_unc_host(r"\\server\"));
    assert!(!is_bare_unc_host(r"\\server\share"));
    assert_eq!(normalize_drive_prefix_input("C:"), r"C:\");

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let temp_dir = std::env::temp_dir().join(format!("unbound_path_comp_{stamp}"));
    std::fs::create_dir_all(temp_dir.join("alpha_dir")).expect("create alpha_dir");
    std::fs::create_dir_all(temp_dir.join("zeta_dir")).expect("create zeta_dir");
    std::fs::write(temp_dir.join("b_file.png"), b"").expect("create b_file.png");
    std::fs::write(temp_dir.join("c_file.txt"), b"").expect("create c_file.txt");
    for idx in 0..70 {
        std::fs::write(temp_dir.join(format!("item_{idx:02}.png")), b"").expect("create item file");
    }

    let query = format!("{}{}", temp_dir.display(), std::path::MAIN_SEPARATOR);
    let completer = AsyncPathCompleter::new();

    let seq1 = completer.request(1, &query, PathPickerMode::Directory, Vec::new());
    let seq2 = completer.request(1, &query, PathPickerMode::File, vec!["png".to_owned()]);
    assert!(seq2 > seq1);

    let res = completer
        .recv_timeout(Duration::from_secs(2))
        .expect("completer must return debounced result");
    assert_eq!(
        res.query_seq, seq2,
        "debounce must coalesce to latest request"
    );
    assert!(
        res.suggestions.len() <= PATH_COMPLETION_MAX_ENTRIES,
        "single directory results must be capped at 64 entries"
    );
    assert!(
        res.suggestions[0].contains("alpha_dir"),
        "directories must sort before files"
    );
    assert!(
        res.suggestions[1].contains("zeta_dir"),
        "directories must sort before files"
    );
    assert!(
        !res.suggestions.iter().any(|s| s.ends_with(".txt")),
        "non-matching extensions must be filtered out"
    );

    let dir_seq = completer.request(1, &query, PathPickerMode::Directory, Vec::new());
    let dir_res = completer
        .recv_timeout(Duration::from_secs(2))
        .expect("completer must return directory-only result");
    assert_eq!(dir_res.query_seq, dir_seq);
    assert_eq!(dir_res.suggestions.len(), 2);

    let unc_seq = completer.request(1, r"\\server", PathPickerMode::Directory, Vec::new());
    let unc_res = completer
        .recv_timeout(Duration::from_secs(2))
        .expect("completer must return empty result for bare UNC");
    assert_eq!(unc_res.query_seq, unc_seq);
    assert!(unc_res.suggestions.is_empty());

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn path_picker_managed_fs_completion_defaults_on_and_zero_io_shells_default_off() {
    use unbound_app::PathPickerDialogOptions;

    let default_opts = PathPickerDialogOptions::new();
    assert!(
        default_opts.fs_completion,
        "path_picker_managed options must enable fs_completion by default"
    );
    assert!(
        default_opts.history_persist_key.is_none(),
        "history persistence must be opt-in via explicit PersistKey (ADR-0062)"
    );

    let disabled_opts = PathPickerDialogOptions::new().with_fs_completion(false);
    assert!(
        !disabled_opts.fs_completion,
        "with_fs_completion(false) must disable async fs completion"
    );

    let desc = PathPickerDesc::directory("");
    assert!(desc.completion_suggestions.is_empty());
    assert!(desc.history_paths.is_empty());
    assert!(desc.record_history);
}

#[test]
fn path_picker_dropdown_open_hides_focused_validation_bubble_with_zero_shift() {
    use unbound_widgets::PathPickerCompletionState;

    struct BubbleMutexState {
        path: String,
    }
    struct BubbleMutexApp;

    impl Application for BubbleMutexApp {
        type State = BubbleMutexState;
        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            BubbleMutexState {
                path: r"C:\Invalid*Path".to_owned(),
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
        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let wrap = RawNodeDesc::container()
                .column()
                .width(Dim::px(420.0))
                .gap(8.0);
            ui.container(10, wrap, |col| {
                let desc = PathPickerDesc::directory(state.path.clone())
                    .with_completion_suggestions(vec![r"C:\Apps\".to_owned()]);
                col.path_picker_bound::<BubbleMutexState>(100, desc, |s, v| {
                    s.path = v.to_owned();
                });
                col.button(200, ButtonDesc::new(Rect::ZERO, "Below"));
            });
        }
    }

    let mut rt = AppRuntime::new(BubbleMutexApp, Vec2::new(640.0, 360.0));
    let _ = rt.frame(0.0);
    let sibling_rect = rt.widget_rect(200).expect("sibling rect baseline");
    let input_key = PathPickerDesc::input_key(100);
    let tip_key = PathPickerDesc::validation_tooltip_key(100);
    let dropdown_key = PathPickerDesc::dropdown_key(100);

    rt.focus_node(Some(input_key));
    rt.request_full_rebuild();
    let _ = rt.frame(0.016);
    assert!(
        rt.widget_rect(tip_key).is_some(),
        "focused invalid path picker must show validation bubble when dropdown is closed"
    );

    let desc = PathPickerDesc::directory(r"C:\Invalid*Path")
        .with_completion_suggestions(vec![r"C:\Apps\".to_owned()]);
    {
        let mut store = rt.context().state_store_mut();
        let comp = store.entry::<PathPickerCompletionState>(dropdown_key);
        comp.on_focus_gained(&desc, r"C:\Invalid*Path");
        comp.on_text_changed(&desc, r"C:\Invalid*Path");
        assert!(comp.dropdown_open);
    }
    rt.request_full_rebuild();
    let _ = rt.frame(0.032);
    assert!(
        rt.widget_rect(tip_key).is_none(),
        "open completion dropdown must temporarily hide validation bubble (ADR-0143)"
    );
    assert_eq!(
        rt.widget_rect(200).expect("sibling rect with dropdown"),
        sibling_rect,
        "dropdown mutex must preserve 0x0px layout shift"
    );
}

#[test]
fn path_picker_managed_end_to_end_completion_dropdown_history_persistence_and_escape() {
    use std::time::{Duration, Instant};
    use unbound_app::{AppKey, Modifiers, PathPickerDialogOptions};
    use unbound_widgets::{PathPickerCompletionState, PersistKey};

    let temp_dir = std::env::temp_dir().join(format!(
        "unbound_path_picker_e2e_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let alpha_dir = temp_dir.join("alpha_dir");
    std::fs::create_dir_all(&alpha_dir).expect("create temp alpha_dir");
    let base_prefix = format!("{}{}", temp_dir.display(), std::path::MAIN_SEPARATOR);

    struct E2eState {
        path: String,
        committed: Vec<String>,
    }
    struct E2eApp;

    impl Application for E2eApp {
        type State = E2eState;
        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            E2eState {
                path: String::new(),
                committed: Vec::new(),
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
        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let wrap = RawNodeDesc::container()
                .column()
                .width(Dim::px(480.0))
                .gap(8.0);
            ui.container(10, wrap, |col| {
                let opts = PathPickerDialogOptions::new()
                    .with_history_persist_key(PersistKey::new("test.path_picker.e2e_history"));
                col.path_picker_managed_with_commit::<E2eState>(
                    100,
                    PathPickerDesc::directory(state.path.clone()),
                    opts,
                    |s, v| {
                        s.path = v.to_owned();
                    },
                    |s, v| {
                        s.committed.push(v.to_owned());
                    },
                );
            });
        }
    }

    let mut rt = AppRuntime::new(E2eApp, Vec2::new(640.0, 360.0));
    let _ = rt.frame(0.0);
    let input_key = PathPickerDesc::input_key(100);
    let dropdown_key = PathPickerDesc::dropdown_key(100);
    let overlay_key = PathPickerDesc::dropdown_overlay_key(100);

    rt.focus_node(Some(input_key));
    let _ = rt.text(format!("{base_prefix}a"));
    let deadline = Instant::now() + Duration::from_secs(3);
    while rt.path_completion_suggestions(100).is_empty() && Instant::now() < deadline {
        let _ = rt.poll_async();
        let _ = rt.frame(0.016);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        rt.path_completion_suggestions(100)
            .iter()
            .any(|s| s.contains("alpha_dir")),
        "expected alpha_dir in async completion suggestions, got {:?}",
        rt.path_completion_suggestions(100)
    );
    let _ = rt.frame(0.032);
    assert!(
        rt.overlays().stack().contains(overlay_key),
        "open PathPicker completion dropdown must mount popover overlay"
    );

    let (_, esc1_consumed) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    assert!(esc1_consumed);
    let _ = rt.frame(0.048);
    assert!(!rt.overlays().stack().contains(overlay_key));
    assert_eq!(rt.state().path, format!("{base_prefix}a"));

    let _ = rt.key(AppKey::Down, true, Modifiers::default());
    let _ = rt.key(AppKey::Enter, true, Modifiers::default());
    let _ = rt.frame(0.064);
    assert!(
        rt.state().committed.iter().any(|p| p.contains("alpha_dir")),
        "smart Enter on highlighted directory must commit, got {:?}",
        rt.state().committed
    );
    let snapshot = rt.export_persisted_ui_state();
    assert!(
        snapshot.extensions.contains_key("path_picker_history"),
        "history_persist_key must serialize into PersistedUiStateSnapshot::extensions"
    );

    let mut rt2 = AppRuntime::new(E2eApp, Vec2::new(640.0, 360.0));
    rt2.hydrate_persisted_ui_state(snapshot);
    let _ = rt2.frame(0.0);
    rt2.focus_node(Some(input_key));
    let _ = rt2.frame(0.016);
    assert!(
        rt2.overlays().stack().contains(overlay_key),
        "empty focused picker with persisted history must auto-open history dropdown"
    );
    let _ = rt2.key(AppKey::Down, true, Modifiers::default());
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    let _ = rt2.key(AppKey::Delete, true, shift);
    let _ = rt2.frame(0.032);
    {
        let store = rt2.state_store();
        let comp = store
            .get::<PathPickerCompletionState>(dropdown_key)
            .expect("PathPickerCompletionState mounted");
        assert!(
            comp.search.history.is_empty(),
            "Shift+Delete must delete highlighted history item"
        );
    }

    let _ = std::fs::remove_dir_all(&temp_dir);
}
