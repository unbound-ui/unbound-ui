//! 路径选择器托管异步对话框编排选项、运行时状态与零 I/O 初始目录解析。
//!
//! 遵循 ADR-0062 与 ADR-0095：
//! - 渲染与构建阶段严禁任何磁盘 I/O；
//! - 仅在用户显式点击浏览按钮时由后台线程唤起原生文件/目录对话框；
//! - 底层直接复用 `unbound_platform::*_async`，自动兼容 `set_mock_dialog_path` 与
//!   `UNBOUND_E2E_DIALOG_PATH` 无头 E2E 模拟桩。

use std::path::{Path, PathBuf};

use unbound_platform::FileDialogConfig;
use unbound_widgets::{PathPickerMode, normalize_path_input};

/// 托管异步文件/目录对话框编排选项（由 `ViewBuilder::path_picker_managed` 消费）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathPickerDialogOptions {
    /// 底层平台对话框配置（标题、初始目录、默认文件名、扩展名过滤器等）。
    pub config: FileDialogConfig,
    /// 选中目录后若末尾分段不是该名称（不区分大小写）则自动追加的子目录名。
    pub append_subdir: Option<String>,
    /// 是否默认启用后台异步文件系统路径补全（`path_picker_managed` 默认 `true`）。
    pub fs_completion: bool,
    /// 可选的历史记录持久化键（默认 `None`，仅内存 MRU；遵循 ADR-0062）。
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
    /// 创建默认对话框编排选项（默认开启后台异步文件系统补全）。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 直接指定底层 [`FileDialogConfig`]。
    #[must_use]
    pub fn with_config(mut self, config: FileDialogConfig) -> Self {
        self.config = config;
        self
    }

    /// 设置对话框窗口标题。
    #[must_use]
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.config = self.config.title(title);
        self
    }

    /// 设置回退初始目录（当输入框为空或无法解析父目录时生效）。
    #[must_use]
    pub fn with_initial_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.config = self.config.initial_dir(dir);
        self
    }

    /// 设置保存文件对话框的默认文件名。
    #[must_use]
    pub fn with_default_name(mut self, name: impl Into<String>) -> Self {
        self.config = self.config.default_name(name);
        self
    }

    /// 追加文件类型过滤器（例如 `("Archive", "*.zip;*.tar.gz")`）。
    #[must_use]
    pub fn with_filter(mut self, label: impl Into<String>, pattern: impl Into<String>) -> Self {
        self.config = self.config.filter(label, pattern);
        self
    }

    /// 设置选中目录后自动补全的末尾子目录名（空串视为禁用）。
    #[must_use]
    pub fn with_append_subdir(mut self, subdir: impl Into<String>) -> Self {
        let s = subdir.into();
        self.append_subdir = (!s.trim().is_empty()).then_some(s);
        self
    }

    /// 控制是否启用后台异步文件系统路径补全（`path_picker_managed` 默认 `true`）。
    #[must_use]
    pub const fn with_fs_completion(mut self, enabled: bool) -> Self {
        self.fs_completion = enabled;
        self
    }

    /// 显式指定历史路径的持久化键（遵循 ADR-0062，默认 `None` 仅内存 MRU）。
    #[must_use]
    pub fn with_history_persist_key(mut self, key: unbound_widgets::PersistKey) -> Self {
        self.history_persist_key = Some(key);
        self
    }
}

/// 路径选择器在 `WidgetStateStore` 中按 `effective_root` 缓存的已收敛布局与提交状态。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PathPickerRuntimeState {
    /// 当前已收敛形态是否为窄形态（`< 340px` 切窄，`>= 360px` 切宽，`340..360px` 滞回保持）。
    pub compact: bool,
    /// 是否已完成首次容器宽度测量收敛。
    pub layout_initialized: bool,
    /// 上一次触发 `on_commit` 时的规范化路径值，用于 Blur 失焦时判重。
    pub last_committed: Option<String>,
}

/// 托管路径选择器在单帧内注册的对话框编排绑定信息。
#[derive(Clone, Debug)]
pub(crate) struct ManagedPathPickerBinding {
    /// 作用域解析后的根键。
    pub root_key: u64,
    /// 内部输入框派生键。
    pub input_key: u64,
    /// 路径选择模式（目录 / 打开文件 / 保存文件）。
    pub mode: PathPickerMode,
    /// 允许的文件扩展名白名单（用于异步补全过滤）。
    pub accept_extensions: Vec<String>,
    /// 对话框配置与目录补全选项。
    pub options: PathPickerDialogOptions,
    /// 是否启用后台异步文件系统路径补全。
    pub fs_completion: bool,
    /// 可选的历史记录持久化键。
    pub history_persist_key: Option<unbound_widgets::PersistKey>,
    /// 控件是否处于禁用态（禁用时禁止唤起异步对话框）。
    pub disabled: bool,
}

/// 零磁盘 I/O 解析原生对话框的初始目录。
///
/// - `Directory` 模式：优先直接采用规范化后的当前输入文本（由平台工作线程安全校验目录存在性）；
/// - `File` / `SaveFile` 模式：纯字符串提取最后一层路径分隔符之前的父目录，无分隔符时回退至 `fallback`；
/// - 输入为空时直接回退至 `fallback`。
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

/// 纯字符串提取路径父目录（不访问文件系统，兼容 Windows 盘符、UNC 与 POSIX 根路径）。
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
    // Windows 盘符根路径（例如 `C:\file.txt` -> `C:\`）。
    let bytes = prefix.as_bytes();
    if bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return trimmed.get(..=idx);
    }
    Some(prefix)
}

/// 包装共享 [`unbound_widgets::InputDropdownDesc`] 为零占位的锚定浮层 [`unbound_widgets::UiWidget`]，
/// 承载 `PathPicker` 补全与历史下拉渲染（与 `PathPickerCompletionState` 键隔离，行命中键对齐 `row_base_key`）。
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

        // 1. 嵌套 KeyScope 下读写完全一致。
        assert_eq!(
            rt.context().path_picker_value(expected_root).as_deref(),
            Some(r"C:\Apps\Demo")
        );
        // 420px >= 360px：宽形态按钮宽度应大于紧凑 32px。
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

        // 2. 零布局偏移：合法态 -> 校验错误态切换，下方按钮 Y 坐标严格 0×0px 不变，且错误信息挂载至托管 Tooltip。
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

        // 3. 缩窄至 280px (< 340px)：单帧同帧收敛为紧凑 32px 图标按钮并挂载 browse_tooltip。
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

        // 4. 滞回区间 350px（340..360）：从窄态进入 350px 保持窄态不震荡。
        rt.state_mut().container_width = 350.0;
        rt.force_rebuild = true;
        let _ = rt.frame(3.0 / 60.0);
        let hyst_compact_w = rt.mounted_widgets.get(&expected_browse).unwrap().0.width();
        assert!(
            (hyst_compact_w - unbound_widgets::PATH_PICKER_BROWSE_BUTTON_WIDTH).abs() < 0.5,
            "expected hysteresis to stay compact at 350px, got {hyst_compact_w}"
        );

        // 5. 扩宽至 360px 切回宽态，再回到 350px 滞回保持宽态。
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

        // 聚焦输入框并粘贴带双引号与换行符的路径，应立即去引号并触发 on_change。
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

        // Enter 提交触发 on_commit。
        let _ = rt.key(AppKey::Enter, true, Modifiers::default());
        assert_eq!(
            rt.state().commits,
            vec![r"C:\Program Files\My App".to_owned()]
        );

        // 无变更时按 Tab 失焦不应重复触发 on_commit，且焦点应落到浏览按钮（Tab 顺序：输入框 -> 浏览按钮）。
        let _ = rt.key(AppKey::Tab, true, Modifiers::default());
        assert_eq!(rt.context().focused_raw(), Some(browse_key));
        assert_eq!(rt.state().commits.len(), 1);

        // 切回输入框并追加字符后失焦，应触发第二次 on_commit。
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

        // 校验中文 i18n 自动注入与英文默认值区分生效。
        let zh_labels = crate::path_picker_labels(Locale::ZhCn);
        let en_labels = crate::path_picker_labels(Locale::EnUs);
        assert!(!zh_labels.browse_label.is_empty());
        assert_ne!(zh_labels.browse_label, en_labels.browse_label);

        // 1. E2E Mock 异步对话框回填 + append_subdir_if_missing + 防重入。
        unbound_platform::set_mock_dialog_path(Some(PathBuf::from(r"C:\Program Files")));
        let _ = rt.dispatch(AppEvent::Click {
            node: browse_key,
            pos: Vec2::ZERO,
            count: 1,
        });
        assert!(rt.in_flight_path_pickers.contains_key(&77));
        // 连点第二次应被防重入锁忽略，不产生第二条事件。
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
        // 焦点归还至浏览按钮。
        assert_eq!(rt.context().focused_raw(), Some(browse_key));

        // 2. 取消对话框（path: None）：解锁防重入、归还焦点、不改动原值、不触发回调。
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

        // 1. 普通 TextInput 首次获焦后未编辑直接 Blur，不应误触发 on_commit。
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

        // 2. 再次获焦并修改文本后 Blur，应触发一次 on_commit 并标脏。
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

        // 3. 禁用态 path_picker_managed 点击浏览按钮绝不唤起异步对话框。
        let disabled_browse = PathPickerDesc::browse_key(310);
        let _ = rt.dispatch(AppEvent::Click {
            node: disabled_browse,
            pos: Vec2::ZERO,
            count: 1,
        });
        assert!(!rt.in_flight_path_pickers.contains_key(&310));
    }
}
