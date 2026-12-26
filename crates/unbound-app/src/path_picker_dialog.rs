use std::path::{Path, PathBuf};

use unbound_platform::FileDialogConfig;
use unbound_widgets::{PathPickerMode, normalize_path_input};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathPickerDialogOptions {
    pub config: FileDialogConfig,
    pub append_subdir: Option<String>,
    pub fs_completion: bool,
    pub history_persist_key: Option<unbound_widgets::PersistKey>,
}

impl Default for PathPickerDialogOptions {
    fn default() -> Self {
        Self {
            config: FileDialogConfig::default(),
            append_subdir: None,
            fs_completion: true,
            history_persist_key: None,
        }
    }
}

impl PathPickerDialogOptions {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn with_config(mut self, config: FileDialogConfig) -> Self {
        self.config = config;
        self
    }

    #[must_use]
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.config = self.config.title(title);
        self
    }

    #[must_use]
    pub fn with_initial_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.config = self.config.initial_dir(dir);
        self
    }

    #[must_use]
    pub fn with_default_name(mut self, name: impl Into<String>) -> Self {
        self.config = self.config.default_name(name);
        self
    }

    #[must_use]
    pub fn with_filter(mut self, label: impl Into<String>, pattern: impl Into<String>) -> Self {
        self.config = self.config.filter(label, pattern);
        self
    }

    #[must_use]
    pub fn with_append_subdir(mut self, subdir: impl Into<String>) -> Self {
        let s = subdir.into();
        self.append_subdir = (!s.trim().is_empty()).then_some(s);
        self
    }

    #[must_use]
    pub const fn with_fs_completion(mut self, enabled: bool) -> Self {
        self.fs_completion = enabled;
        self
    }

    #[must_use]
    pub fn with_history_persist_key(mut self, key: unbound_widgets::PersistKey) -> Self {
        self.history_persist_key = Some(key);
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PathPickerRuntimeState {
    pub compact: bool,
    pub layout_initialized: bool,
    pub last_committed: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct ManagedPathPickerBinding {
    pub root_key: u64,
    pub input_key: u64,
    pub mode: PathPickerMode,
    pub accept_extensions: Vec<String>,
    pub options: PathPickerDialogOptions,
    pub fs_completion: bool,
    pub history_persist_key: Option<unbound_widgets::PersistKey>,
    pub disabled: bool,
}

#[must_use]
pub fn resolve_dialog_initial_dir(
    mode: PathPickerMode,
    current_text: &str,
    fallback: Option<&Path>,
) -> Option<PathBuf> {
    let normalized = normalize_path_input(current_text);
    if normalized.is_empty() {
        return fallback.map(Path::to_path_buf);
    }

    match mode {
        PathPickerMode::Directory => Some(PathBuf::from(normalized)),
        PathPickerMode::File | PathPickerMode::SaveFile => {
            if let Some(parent) = extract_parent_dir_str(&normalized) {
                Some(PathBuf::from(parent))
            } else {
                fallback.map(Path::to_path_buf)
            }
        }
    }
}

fn extract_parent_dir_str(path: &str) -> Option<&str> {
    let trimmed = path.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return path.starts_with('/').then_some("/");
    }
    let idx = trimmed.rfind(['/', '\\'])?;
    if idx == 0 {
        return trimmed.get(..1);
    }
    let prefix = trimmed.get(..idx)?;
    let bytes = prefix.as_bytes();
    if bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return trimmed.get(..=idx);
    }
    Some(prefix)
}

#[derive(Clone, Debug)]
pub(crate) struct PathPickerDropdownWidget {
    row_base_key: u64,
    desc: unbound_widgets::InputDropdownDesc,
}

impl PathPickerDropdownWidget {
    pub(crate) const fn new(row_base_key: u64, desc: unbound_widgets::InputDropdownDesc) -> Self {
        Self { row_base_key, desc }
    }
}

impl unbound_widgets::UiWidget for PathPickerDropdownWidget {
    type State = unbound_widgets::InputDropdownState;

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::OverlayHost;

    fn initial_state(&self) -> Self::State {
        let mut state = unbound_widgets::InputDropdownState::new();
        state.open = true;
        state.selected_index = self.desc.selected_index;
        state.hovered_index = self.desc.hovered_index;
        state
    }

    fn sync_state(&self, state: &mut Self::State) {
        state.open = true;
        state.selected_index = self.desc.selected_index;
        if self.desc.hovered_index.is_some() {
            state.hovered_index = self.desc.hovered_index;
        }
    }

    fn intrinsic_size(&self, _text_ctx: &mut unbound_widgets::TextCtx<'_>) -> unbound_math::Vec2 {
        unbound_math::Vec2::ZERO
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        _rect: unbound_math::Rect,
        event: &unbound_widgets::WidgetInputEvent,
        _ctx: &unbound_widgets::WidgetReduceCtx,
    ) -> unbound_widgets::WidgetReduceOutcome {
        let layout = unbound_widgets::compute_input_dropdown_layout(&self.desc);
        state.popup_rect = layout.popup_rect;
        match event {
            unbound_widgets::WidgetInputEvent::PointerMove { pos } => {
                let prev_hovered = state.hovered_index;
                if layout.list_viewport.contains_point(*pos) {
                    let rel_y = pos.y - layout.list_viewport.origin.y + state.scroll_offset;
                    let row_h = self.desc.row_height.max(1.0);
                    let idx = (rel_y / row_h).floor() as usize;
                    state.hovered_index = (idx < self.desc.items.len()
                        && self.desc.items[idx].enabled)
                        .then_some(idx);
                } else {
                    state.hovered_index = None;
                }
                if state.hovered_index != prev_hovered {
                    return unbound_widgets::WidgetReduceOutcome::consumed();
                }
                unbound_widgets::WidgetReduceOutcome::ignored()
            }
            unbound_widgets::WidgetInputEvent::Wheel { delta } => {
                let total_h = self.desc.items.len() as f32 * self.desc.row_height.max(1.0);
                let max_scroll = (total_h - layout.list_viewport.height()).max(0.0);
                let next = (state.scroll_offset - delta.y).clamp(0.0, max_scroll);
                if (next - state.scroll_offset).abs() > f32::EPSILON {
                    state.scroll_offset = next;
                    return unbound_widgets::WidgetReduceOutcome::consumed();
                }
                unbound_widgets::WidgetReduceOutcome::ignored()
            }
            _ => unbound_widgets::WidgetReduceOutcome::ignored(),
        }
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        _rect: unbound_math::Rect,
        _control: unbound_widgets::ControlState,
        state: &Self::State,
        text_ctx: &mut unbound_widgets::TextCtx<'_>,
    ) -> unbound_widgets::WidgetOutput {
        let mut local_state = state.clone();
        local_state.open = true;
        local_state.selected_index = self.desc.selected_index;
        if self.desc.hovered_index.is_some() {
            local_state.hovered_index = self.desc.hovered_index;
        }
        unbound_widgets::emit_input_dropdown_with_shaper(
            self.row_base_key,
            &self.desc,
            &mut local_state,
            |text, origin, size| {
                text_ctx.shape_line(
                    text,
                    unbound_math::Rect::new(origin.x, origin.y, 1024.0, (size * 1.4).max(16.0)),
                    size,
                    400,
                    unbound_widgets::AlignX::Left,
                    unbound_widgets::AlignY::Top,
                )
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_dialog_initial_dir_handles_directory_file_save_file_and_fallbacks() {
        let fallback = Path::new("/fallback/dir");

        assert_eq!(
            resolve_dialog_initial_dir(
                PathPickerMode::Directory,
                r#"  "C:\Apps\Demo"  "#,
                Some(fallback),
            ),
            Some(PathBuf::from(r"C:\Apps\Demo"))
        );
        assert_eq!(
            resolve_dialog_initial_dir(PathPickerMode::Directory, "   ", Some(fallback)),
            Some(PathBuf::from("/fallback/dir"))
        );
        assert_eq!(
            resolve_dialog_initial_dir(
                PathPickerMode::File,
                r"C:\Apps\Demo\pkg.zip",
                Some(fallback),
            ),
            Some(PathBuf::from(r"C:\Apps\Demo"))
        );
        assert_eq!(
            resolve_dialog_initial_dir(
                PathPickerMode::SaveFile,
                "/tmp/export/out.json",
                Some(fallback),
            ),
            Some(PathBuf::from("/tmp/export"))
        );
        assert_eq!(
            resolve_dialog_initial_dir(PathPickerMode::File, "/root_file.txt", Some(fallback)),
            Some(PathBuf::from("/"))
        );
        assert_eq!(
            resolve_dialog_initial_dir(PathPickerMode::File, r"C:\root_file.txt", Some(fallback)),
            Some(PathBuf::from(r"C:\"))
        );
        assert_eq!(
            resolve_dialog_initial_dir(PathPickerMode::SaveFile, "bare_name.txt", Some(fallback)),
            Some(PathBuf::from("/fallback/dir"))
        );
    }

    #[test]
    fn nested_key_scope_responsive_hysteresis_and_zero_layout_shift() {
        use crate::{
            AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, KeyScope,
            ViewBuilder,
        };
        use unbound_abi::{Dim, RawNodeDesc};
        use unbound_math::Vec2;
        use unbound_widgets::{ButtonDesc, PathPickerDesc};

        struct TestState {
            container_width: f32,
            path: String,
        }

        struct TestApp;
        impl Application for TestApp {
            type State = TestState;
            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
                TestState {
                    container_width: 420.0,
                    path: r"C:\Apps\Demo".to_owned(),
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
                    .width(Dim::px(state.container_width))
                    .gap(8.0);
                ui.container(10, wrap, |col| {
                    col.scope("section", |sec| {
                        sec.scope("card", |card| {
                            let desc = PathPickerDesc::directory(state.path.clone())
                                .with_browse_tooltip("Choose destination");
                            card.path_picker_bound::<TestState>(100, desc, |s, v| {
                                s.path = v.to_owned();
                            });
                        });
                    });
                    col.button(200, ButtonDesc::new(unbound_math::Rect::ZERO, "Below"));
                });
            }
        }

        let mut rt = AppRuntime::new(TestApp, Vec2::new(600.0, 300.0));
        let _ = rt.frame(0.0);

        let expected_root = KeyScope::root().scope("section").scope("card").key(100u64);
        let expected_input = PathPickerDesc::input_key(expected_root);
        let expected_browse = PathPickerDesc::browse_key(expected_root);

        assert_eq!(
            rt.context().path_picker_value(expected_root).as_deref(),
            Some(r"C:\Apps\Demo")
        );
        let wide_btn_w = rt
            .mounted_widgets
            .get(&expected_browse)
            .expect("browse button mounted")
            .0
            .width();
        assert!(
            wide_btn_w > 40.0,
            "expected expanded button, got width {wide_btn_w}"
        );

        let below_y_valid = rt.mounted_widgets.get(&200).expect("below btn").0.origin.y;
        rt.state_mut().path = r"C:\Bad*Dir".to_owned();
        rt.context_mut()
            .set_path_picker_value(expected_root, r"C:\Bad*Dir");
        rt.force_rebuild = true;
        let _ = rt.frame(1.0 / 60.0);
        let below_y_invalid = rt.mounted_widgets.get(&200).expect("below btn").0.origin.y;
        assert_eq!(
            below_y_valid, below_y_invalid,
            "validation toggle must produce 0px vertical layout shift"
        );
        assert!(
            rt.managed_tooltip
                .registered_anchors
                .contains_key(&expected_input),
            "invalid path without helper_text must register managed tooltip on input"
        );

        rt.state_mut().container_width = 280.0;
        rt.force_rebuild = true;
        let _ = rt.frame(2.0 / 60.0);
        let compact_btn_w = rt
            .mounted_widgets
            .get(&expected_browse)
            .expect("browse button mounted")
            .0
            .width();
        assert!(
            (compact_btn_w - unbound_widgets::PATH_PICKER_BROWSE_BUTTON_WIDTH).abs() < 0.5,
            "expected compact 32px button in same frame, got {compact_btn_w}"
        );
        assert!(
            rt.managed_tooltip
                .registered_anchors
                .contains_key(&expected_browse),
            "compact browse button must register managed tooltip"
        );

        rt.state_mut().container_width = 350.0;
        rt.force_rebuild = true;
        let _ = rt.frame(3.0 / 60.0);
        let hyst_compact_w = rt.mounted_widgets.get(&expected_browse).unwrap().0.width();
        assert!(
            (hyst_compact_w - unbound_widgets::PATH_PICKER_BROWSE_BUTTON_WIDTH).abs() < 0.5,
            "expected hysteresis to stay compact at 350px, got {hyst_compact_w}"
        );

        rt.state_mut().container_width = 360.0;
        rt.force_rebuild = true;
        let _ = rt.frame(4.0 / 60.0);
        assert!(rt.mounted_widgets.get(&expected_browse).unwrap().0.width() > 40.0);
        rt.state_mut().container_width = 350.0;
        rt.force_rebuild = true;
        let _ = rt.frame(5.0 / 60.0);
        assert!(rt.mounted_widgets.get(&expected_browse).unwrap().0.width() > 40.0);
    }

    #[test]
    fn paste_quote_stripping_enter_blur_commit_and_tab_order() {
        use crate::{
            AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome,
            Modifiers, ViewBuilder,
        };
        use unbound_abi::{Dim, RawNodeDesc};
        use unbound_input::FocusCause;
        use unbound_math::Vec2;
        use unbound_widgets::PathPickerDesc;

        struct CommitState {
            path: String,
            changes: Vec<String>,
            commits: Vec<String>,
        }

        struct CommitApp;
        impl Application for CommitApp {
            type State = CommitState;
            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
                CommitState {
                    path: String::new(),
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
                let wrap = RawNodeDesc::container().column().width(Dim::px(420.0));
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
                });
            }
        }

        let mut rt = AppRuntime::new(CommitApp, Vec2::new(500.0, 200.0));
        let _ = rt.frame(0.0);

        let input_key = PathPickerDesc::input_key(50);
        let browse_key = PathPickerDesc::browse_key(50);

        rt.context_mut().request_focus = Some((input_key, FocusCause::Programmatic));
        let _ = rt.dispatch(AppEvent::Custom {
            id: 0,
            payload: String::new(),
        });
        rt.sync_focus_context();
        rt.context_mut()
            .clipboard_set("  \"C:\\Program Files\\My App\"  \r\n");
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        let _ = rt.key(AppKey::Character('v'), true, ctrl);
        assert_eq!(rt.state().path, r"C:\Program Files\My App");
        assert_eq!(
            rt.state().changes,
            vec![r"C:\Program Files\My App".to_owned()]
        );
        assert!(rt.state().commits.is_empty());

        let _ = rt.key(AppKey::Enter, true, Modifiers::default());
        assert_eq!(
            rt.state().commits,
            vec![r"C:\Program Files\My App".to_owned()]
        );

        let _ = rt.key(AppKey::Tab, true, Modifiers::default());
        assert_eq!(rt.context().focused_raw(), Some(browse_key));
        assert_eq!(rt.state().commits.len(), 1);

        rt.context_mut().request_focus = Some((input_key, FocusCause::Programmatic));
        let _ = rt.dispatch(AppEvent::Custom {
            id: 1,
            payload: String::new(),
        });
        rt.sync_focus_context();
        let _ = rt.text(r"\Sub");
        assert_eq!(rt.state().path, r"C:\Program Files\My App\Sub");
        let _ = rt.key(AppKey::Tab, true, Modifiers::default());
        assert_eq!(rt.context().focused_raw(), Some(browse_key));
        assert_eq!(
            rt.state().commits,
            vec![
                r"C:\Program Files\My App".to_owned(),
                r"C:\Program Files\My App\Sub".to_owned(),
            ]
        );
    }

    #[test]
    fn managed_path_picker_reentrancy_append_subdir_cancel_and_focus_return() {
        use crate::{
            AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, Locale,
            ViewBuilder,
        };
        use unbound_abi::{Dim, RawNodeDesc};
        use unbound_math::Vec2;
        use unbound_widgets::PathPickerDesc;

        struct ManagedState {
            path: String,
            changes: Vec<String>,
            commits: Vec<String>,
            completed_events: Vec<(u64, Option<PathBuf>)>,
        }

        struct ManagedApp;
        impl Application for ManagedApp {
            type State = ManagedState;
            fn init(&mut self, ctx: &mut AppContext) -> Self::State {
                ctx.set_locale("zh-CN");
                ManagedState {
                    path: r"C:\Initial".to_owned(),
                    changes: Vec::new(),
                    commits: Vec::new(),
                    completed_events: Vec::new(),
                }
            }
            fn reduce(
                &mut self,
                state: &mut Self::State,
                event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                if let AppEvent::PathPickerDialogCompleted { key, path } = event {
                    state.completed_events.push((key, path));
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
                let wrap = RawNodeDesc::container().column().width(Dim::px(420.0));
                ui.container(10, wrap, |col| {
                    let opts = PathPickerDialogOptions::new()
                        .with_title("Select folder")
                        .with_append_subdir("MyApp");
                    col.path_picker_managed_with_commit::<ManagedState>(
                        77,
                        PathPickerDesc::directory(state.path.clone()),
                        opts,
                        |s, v| {
                            s.path = v.to_owned();
                            s.changes.push(v.to_owned());
                        },
                        |s, v| {
                            s.commits.push(v.to_owned());
                        },
                    );
                });
            }
        }

        let mut rt = AppRuntime::new(ManagedApp, Vec2::new(500.0, 200.0));
        let _ = rt.frame(0.0);

        let browse_key = PathPickerDesc::browse_key(77);

        let zh_labels = crate::path_picker_labels(Locale::ZhCn);
        let en_labels = crate::path_picker_labels(Locale::EnUs);
        assert!(!zh_labels.browse_label.is_empty());
        assert_ne!(zh_labels.browse_label, en_labels.browse_label);

        unbound_platform::set_mock_dialog_path(Some(PathBuf::from(r"C:\Program Files")));
        let _ = rt.dispatch(AppEvent::Click {
            node: browse_key,
            pos: Vec2::ZERO,
            count: 1,
        });
        assert!(rt.in_flight_path_pickers.contains_key(&77));
        let _ = rt.dispatch(AppEvent::Click {
            node: browse_key,
            pos: Vec2::ZERO,
            count: 1,
        });

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while rt.state().completed_events.is_empty() && std::time::Instant::now() < deadline {
            let _ = rt.poll_async();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }

        assert!(!rt.in_flight_path_pickers.contains_key(&77));
        assert_eq!(rt.state().path, r"C:\Program Files\MyApp");
        assert_eq!(
            rt.state().changes,
            vec![r"C:\Program Files\MyApp".to_owned()]
        );
        assert_eq!(
            rt.state().commits,
            vec![r"C:\Program Files\MyApp".to_owned()]
        );
        assert_eq!(rt.state().completed_events.len(), 1);
        assert_eq!(rt.state().completed_events[0].0, 77);
        assert_eq!(rt.context().focused_raw(), Some(browse_key));

        rt.in_flight_path_pickers
            .insert(77, Some("MyApp".to_owned()));
        let _ = rt.dispatch(AppEvent::PathPickerDialogCompleted {
            key: 77,
            path: None,
        });
        assert!(!rt.in_flight_path_pickers.contains_key(&77));
        assert_eq!(rt.state().path, r"C:\Program Files\MyApp");
        assert_eq!(rt.state().changes.len(), 1);
        assert_eq!(rt.state().commits.len(), 1);
        assert_eq!(rt.state().completed_events.len(), 2);
        assert_eq!(rt.state().completed_events[1], (77, None));
        assert_eq!(rt.context().focused_raw(), Some(browse_key));
        unbound_platform::set_mock_dialog_path(None);
    }

    #[test]
    fn plain_text_input_blur_baseline_and_disabled_managed_picker_guard() {
        use crate::{
            AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome,
            Modifiers, ViewBuilder,
        };
        use unbound_abi::{Dim, RawNodeDesc};
        use unbound_input::FocusCause;
        use unbound_math::{Rect, Vec2};
        use unbound_widgets::{ButtonDesc, PathPickerDesc, TextInputDesc};

        struct GuardState {
            commits: Vec<String>,
        }

        struct GuardApp;
        impl Application for GuardApp {
            type State = GuardState;

            fn init(&mut self, ctx: &mut AppContext) -> Self::State {
                ctx.set_text_input_value(301, "initial");
                GuardState {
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

            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                let wrap = RawNodeDesc::container().column().width(Dim::px(420.0));
                ui.container(300, wrap, |col| {
                    col.bind_text_commit::<GuardState>(301, |s, v| {
                        s.commits.push(v.to_owned());
                    });
                    col.add(301, TextInputDesc::new(Rect::ZERO));
                    col.add(302, ButtonDesc::new(Rect::ZERO, "Other"));
                    col.path_picker_managed::<GuardState>(
                        310,
                        PathPickerDesc::directory(r"C:\Locked").with_disabled(true),
                        PathPickerDialogOptions::new(),
                        |_s, _v| {},
                    );
                });
            }
        }

        let mut rt = AppRuntime::new(GuardApp, Vec2::new(500.0, 240.0));
        let _ = rt.frame(0.0);

        rt.context_mut().request_focus = Some((301, FocusCause::Programmatic));
        let _ = rt.dispatch(AppEvent::Custom {
            id: 0,
            payload: String::new(),
        });
        rt.sync_focus_context();
        rt.context_mut().request_focus = Some((302, FocusCause::Programmatic));
        let _ = rt.dispatch(AppEvent::Custom {
            id: 1,
            payload: String::new(),
        });
        rt.sync_focus_context();
        assert!(
            rt.state().commits.is_empty(),
            "blur without editing must not fire on_commit, got {:?}",
            rt.state().commits
        );

        rt.context_mut().request_focus = Some((301, FocusCause::Programmatic));
        let _ = rt.dispatch(AppEvent::Custom {
            id: 2,
            payload: String::new(),
        });
        rt.sync_focus_context();
        let _ = rt.text("!");
        let _ = rt.key(AppKey::Tab, true, Modifiers::default());
        assert_eq!(rt.state().commits, vec!["initial!".to_owned()]);
        assert!(rt.dirty().contains(DirtyFlags::LAYOUT));

        let disabled_browse = PathPickerDesc::browse_key(310);
        let _ = rt.dispatch(AppEvent::Click {
            node: disabled_browse,
            pos: Vec2::ZERO,
            count: 1,
        });
        assert!(!rt.in_flight_path_pickers.contains_key(&310));
    }
}
