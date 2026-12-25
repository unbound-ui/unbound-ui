//! 命令目录（[`CommandRegistry`]）、运行时快捷键上下文栈（[`ShortcutContextStack`]）、
//! 增量键绑定覆盖表（[`KeymapOverrides`]）与分级冲突检测。
//!
//! 本模块与 `unbound_app::KeyScope`（负责 UI 节点 ID 哈希）严格正交：
//! [`ShortcutContextStack`] 仅表达当前焦点与命中冒泡链路（例如
//! `Window -> Pane -> TextInput`），用于决定命令归属与由内向外冒泡优先级。

#![forbid(unsafe_op_in_unsafe_fn)]

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::shortcut::{
    InputChord, InputKey, InputSequence, MouseButton, ShortcutBinding, ShortcutEngine, TriggerPhase,
};
use crate::shortcut_display::ShortcutDisplaySpec;

/// 稳定语义命令标识（例如 `"unbound.text_input.copy"`）。
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CommandId(pub String);

impl CommandId {
    /// 创建语义命令标识。
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// 返回底层字符串切片。
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for CommandId {
    fn from(id: &str) -> Self {
        Self(id.to_owned())
    }
}

impl From<String> for CommandId {
    fn from(id: String) -> Self {
        Self(id)
    }
}

impl fmt::Display for CommandId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// 内置标准快捷键语义上下文常量集（供 `FocusNode::with_shortcut_context` 与命令注册复用，ADR-0119）。
pub mod builtin_contexts {
    pub const TEXT_INPUT: &str = "TextInput";
    pub const LIST: &str = "List";
    pub const MODAL: &str = "Modal";
    pub const TAB_VIEW: &str = "TabView";
    pub const TREE_VIEW: &str = "TreeView";
    pub const MEDIA_TRANSPORT: &str = "MediaTransport";
    pub const ADDRESS_BAR: &str = "AddressBar";
    pub const SEARCH: &str = "Search";
    pub const INLINE_EDIT: &str = "InlineEdit";
    pub const PASSWORD_BOX: &str = "PasswordBox";
    pub const DROPDOWN: &str = "Dropdown";
    pub const REORDERABLE_ITEM: &str = "ReorderableItem";
    pub const DEVTOOLS: &str = "DevTools";
    pub const EXPLODED_VIEW: &str = "ExplodedView";
}

/// 内置标准组件与宿主命令 ID 常量集（ADR-0119）。
pub mod builtin_commands {
    pub const TEXT_COPY: &str = "unbound.text_input.copy";
    pub const TEXT_CUT: &str = "unbound.text_input.cut";
    pub const TEXT_PASTE: &str = "unbound.text_input.paste";
    pub const TEXT_SELECT_ALL: &str = "unbound.text_input.select_all";
    pub const TEXT_UNDO: &str = "unbound.text_input.undo";
    pub const TEXT_REDO: &str = "unbound.text_input.redo";
    pub const TEXT_SUBMIT: &str = "unbound.text_input.submit";

    pub const NAV_UP: &str = "unbound.nav.up";
    pub const NAV_DOWN: &str = "unbound.nav.down";
    pub const NAV_LEFT: &str = "unbound.nav.left";
    pub const NAV_RIGHT: &str = "unbound.nav.right";
    pub const NAV_HOME: &str = "unbound.nav.home";
    pub const NAV_END: &str = "unbound.nav.end";
    pub const NAV_PAGE_UP: &str = "unbound.nav.page_up";
    pub const NAV_PAGE_DOWN: &str = "unbound.nav.page_down";
    pub const NAV_CONFIRM: &str = "unbound.nav.confirm";
    pub const NAV_CANCEL: &str = "unbound.nav.cancel";

    pub const TAB_CLOSE: &str = "unbound.tab_view.close";
    pub const TAB_CLOSE_TARGET: &str = "unbound.tab_view.close_target";
    pub const TAB_DUPLICATE: &str = "unbound.tab_view.duplicate";
    pub const TAB_REOPEN_CLOSED: &str = "unbound.tab_view.reopen_closed";
    pub const TAB_TOGGLE_VERTICAL: &str = "unbound.tab_view.toggle_vertical";
    pub const TAB_SEARCH: &str = "unbound.tab_view.search";
    pub const TAB_NEXT: &str = "unbound.tab_view.next";
    pub const TAB_PREV: &str = "unbound.tab_view.prev";

    pub const TREE_EXPAND: &str = "unbound.tree_view.expand";
    pub const TREE_COLLAPSE: &str = "unbound.tree_view.collapse";

    pub const MEDIA_PLAY_PAUSE: &str = "unbound.media.play_pause";
    pub const MEDIA_SEEK_BACKWARD: &str = "unbound.media.seek_backward";
    pub const MEDIA_SEEK_FORWARD: &str = "unbound.media.seek_forward";
    pub const MEDIA_SEEK_START: &str = "unbound.media.seek_start";
    pub const MEDIA_SEEK_END: &str = "unbound.media.seek_end";

    pub const ADDRESS_BAR_FOCUS: &str = "unbound.address_bar.focus";
    pub const ADDRESS_BAR_DELETE_HISTORY: &str = "unbound.address_bar.delete_history";
    pub const ADDRESS_BAR_NEXT_CANDIDATE: &str = "unbound.address_bar.next_candidate";
    pub const ADDRESS_BAR_PREV_CANDIDATE: &str = "unbound.address_bar.prev_candidate";

    pub const FIND_OPEN: &str = "unbound.search.find";
    pub const FIND_NEXT: &str = "unbound.search.find_next";
    pub const FIND_PREV: &str = "unbound.search.find_prev";

    pub const INLINE_RENAME: &str = "unbound.inline_edit.rename";
    pub const PASSWORD_TOGGLE_REVEAL: &str = "unbound.password_box.toggle_reveal";

    pub const DROPDOWN_OPEN: &str = "unbound.dropdown.open";
    pub const DROPDOWN_CLOSE: &str = "unbound.dropdown.close";

    pub const REORDER_MOVE_UP: &str = "unbound.reorder.move_up";
    pub const REORDER_MOVE_DOWN: &str = "unbound.reorder.move_down";
    pub const REORDER_MOVE_TOP: &str = "unbound.reorder.move_top";
    pub const REORDER_MOVE_BOTTOM: &str = "unbound.reorder.move_bottom";

    pub const VIEW_ZOOM_IN: &str = "unbound.view.zoom_in";
    pub const VIEW_ZOOM_OUT: &str = "unbound.view.zoom_out";
    pub const VIEW_ZOOM_RESET: &str = "unbound.view.zoom_reset";

    pub const DEVTOOLS_TOGGLE: &str = "unbound.devtools.toggle";
    pub const DEVTOOLS_PICK_NODE: &str = "unbound.devtools.pick_node";
    pub const DEVTOOLS_CLEAR_CONSOLE: &str = "unbound.devtools.clear_console";
    pub const PERF_MONITOR_TOGGLE: &str = "unbound.perf_monitor.toggle";
    pub const EXPLODED_VIEW_TOGGLE: &str = "unbound.exploded_view.toggle";
    pub const EXPLODED_VIEW_RESET_CAMERA: &str = "unbound.exploded_view.reset_camera";

    pub const PALETTE_TOGGLE: &str = "unbound.command_palette.toggle";
    pub const SHORTCUT_MANAGER_TOGGLE: &str = "unbound.shortcut_manager.toggle";
}

/// 内置指针命中目标上下文常量集（用于指针目标快捷键的局部作用域与目标身份传递）。
pub mod pointer_target_contexts {
    /// 可关闭标签页指针命中目标上下文（覆盖水平 `TabView` 与垂直 `WorkspaceShell` 标签栏）。
    pub const TAB_ITEM: &str = "TabItem";
}

/// 命令注册来源。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CommandSource {
    /// 框架内置交互组件注册的标准命令。
    #[default]
    Builtin,
    /// 宿主应用注册的业务命令。
    Host,
}

/// 框架内置命令的分层分组，支持按宿主模式选择性注册。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BuiltinCommandGroup {
    /// 控件上下文命令组：仅在聚焦到具体基础交互控件语义上下文时激活
    /// （文本编辑、列表/弹窗导航、树视图、媒体传输、密码框、下拉框、可重排列表）。
    WidgetContext,
    /// 桌面外壳全局命令组：桌面应用外壳与开发者诊断命令
    /// （标签页、地址栏、页内搜索、行内重命名、全局视图缩放、命令面板、快捷键管理器与开发者工具）。
    DesktopShell,
}

/// 命令的默认绑定描述。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DefaultBinding {
    /// 默认和弦序列。
    pub sequence: InputSequence,
    /// 默认触发时机。
    pub phase: TriggerPhase,
}

impl DefaultBinding {
    /// 创建单步默认按下绑定。
    #[must_use]
    pub fn press(chord: InputChord) -> Self {
        Self {
            sequence: InputSequence::single(chord),
            phase: TriggerPhase::Press,
        }
    }

    /// 创建指定序列与触发时机的默认绑定。
    #[must_use]
    pub fn new(sequence: impl Into<InputSequence>, phase: TriggerPhase) -> Self {
        Self {
            sequence: sequence.into(),
            phase,
        }
    }
}

/// 注册到命令目录中的单条命令元数据（不含业务逻辑闭包）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandMeta {
    /// 稳定语义命令 ID。
    pub id: CommandId,
    /// 显示标题（英文）。
    pub title: String,
    /// 所属分组（英文）。
    pub group: String,
    /// 搜索关键词。
    pub keywords: Vec<String>,
    /// 默认快捷键上下文；`None` 表示全局。
    pub context: Option<String>,
    /// 出厂默认绑定（可为空，表示默认未绑定）。
    pub default_binding: Option<DefaultBinding>,
    /// 可选的附加出厂默认绑定（如 DevTools 同时支持 `F12` 与 `Ctrl+Shift+I`），仅在未被用户覆写时生效。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secondary_default_bindings: Vec<DefaultBinding>,
    /// 命令来源（内置或宿主）。
    pub source: CommandSource,
}

impl CommandMeta {
    /// 创建宿主命令元数据。
    #[must_use]
    pub fn new(
        id: impl Into<CommandId>,
        title: impl Into<String>,
        group: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            group: group.into(),
            keywords: Vec::new(),
            context: None,
            default_binding: None,
            secondary_default_bindings: Vec::new(),
            source: CommandSource::Host,
        }
    }

    /// 标记为内置命令。
    #[must_use]
    pub const fn with_source(mut self, source: CommandSource) -> Self {
        self.source = source;
        self
    }

    /// 设置快捷键上下文。
    #[must_use]
    pub fn with_context(mut self, context: impl Into<String>) -> Self {
        self.context = Some(context.into());
        self
    }

    /// 设置搜索关键词。
    #[must_use]
    pub fn with_keywords(mut self, keywords: &[&str]) -> Self {
        self.keywords = keywords.iter().map(|s| (*s).to_owned()).collect();
        self
    }

    /// 设置默认绑定。
    #[must_use]
    pub fn with_default_binding(mut self, binding: DefaultBinding) -> Self {
        self.default_binding = Some(binding);
        self
    }

    /// 追加一条附加默认绑定（仅在命令未被用户覆写时随主默认绑定一同生效）。
    #[must_use]
    pub fn with_secondary_default_binding(mut self, binding: DefaultBinding) -> Self {
        self.secondary_default_bindings.push(binding);
        self
    }
}

/// 合并默认目录与增量覆盖后的当前生效绑定。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffectiveBinding {
    /// 命令 ID。
    pub command_id: CommandId,
    /// 命令标题。
    pub title: String,
    /// 命令分组。
    pub group: String,
    /// 当前生效的和弦序列（`None` 表示已被解绑）。
    pub sequence: Option<InputSequence>,
    /// 当前生效的触发时机。
    pub phase: TriggerPhase,
    /// 当前生效的上下文。
    pub context: Option<String>,
    /// 是否被用户增量覆盖。
    pub overridden: bool,
    /// 命令来源。
    pub source: CommandSource,
}

/// 中心化命令目录：维护所有可快捷键触发命令的元数据与默认绑定真相源。
#[derive(Clone, Debug, Default)]
pub struct CommandRegistry {
    commands: Vec<CommandMeta>,
}

impl CommandRegistry {
    /// 创建空命令目录。
    #[must_use]
    pub fn new() -> Self {
        Self {
            commands: Vec::new(),
        }
    }

    /// 创建并预注册框架全部内置默认命令的目录（控件上下文组 + 桌面外壳全局组）。
    #[must_use]
    pub fn with_builtin_defaults() -> Self {
        let mut reg = Self::new();
        reg.register_builtin_defaults();
        reg
    }

    /// 创建并仅预注册「控件上下文组」内置命令的目录（不含桌面外壳全局命令）。
    #[must_use]
    pub fn with_builtin_widget_context() -> Self {
        let mut reg = Self::new();
        reg.register_builtin_widget_context();
        reg
    }

    /// 按显式指定的内置命令分组列表构造目录。
    #[must_use]
    pub fn with_builtin_groups(groups: &[BuiltinCommandGroup]) -> Self {
        let mut reg = Self::new();
        for &group in groups {
            reg.register_builtin_group(group);
        }
        reg
    }

    /// 查询指定内置命令 ID 所属的分层分组；非内置命令返回 `None`。
    #[must_use]
    pub fn builtin_group_of(command_id: &str) -> Option<BuiltinCommandGroup> {
        match command_id {
            builtin_commands::TEXT_COPY
            | builtin_commands::TEXT_CUT
            | builtin_commands::TEXT_PASTE
            | builtin_commands::TEXT_SELECT_ALL
            | builtin_commands::TEXT_UNDO
            | builtin_commands::TEXT_REDO
            | builtin_commands::TEXT_SUBMIT
            | builtin_commands::NAV_UP
            | builtin_commands::NAV_DOWN
            | builtin_commands::NAV_LEFT
            | builtin_commands::NAV_RIGHT
            | builtin_commands::NAV_HOME
            | builtin_commands::NAV_END
            | builtin_commands::NAV_PAGE_UP
            | builtin_commands::NAV_PAGE_DOWN
            | builtin_commands::NAV_CONFIRM
            | builtin_commands::NAV_CANCEL
            | builtin_commands::TREE_EXPAND
            | builtin_commands::TREE_COLLAPSE
            | builtin_commands::MEDIA_PLAY_PAUSE
            | builtin_commands::MEDIA_SEEK_BACKWARD
            | builtin_commands::MEDIA_SEEK_FORWARD
            | builtin_commands::MEDIA_SEEK_START
            | builtin_commands::MEDIA_SEEK_END
            | builtin_commands::PASSWORD_TOGGLE_REVEAL
            | builtin_commands::DROPDOWN_OPEN
            | builtin_commands::DROPDOWN_CLOSE
            | builtin_commands::REORDER_MOVE_UP
            | builtin_commands::REORDER_MOVE_DOWN
            | builtin_commands::REORDER_MOVE_TOP
            | builtin_commands::REORDER_MOVE_BOTTOM => Some(BuiltinCommandGroup::WidgetContext),
            builtin_commands::TAB_CLOSE
            | builtin_commands::TAB_CLOSE_TARGET
            | builtin_commands::TAB_DUPLICATE
            | builtin_commands::TAB_REOPEN_CLOSED
            | builtin_commands::TAB_TOGGLE_VERTICAL
            | builtin_commands::TAB_SEARCH
            | builtin_commands::TAB_NEXT
            | builtin_commands::TAB_PREV
            | builtin_commands::ADDRESS_BAR_FOCUS
            | builtin_commands::ADDRESS_BAR_DELETE_HISTORY
            | builtin_commands::ADDRESS_BAR_NEXT_CANDIDATE
            | builtin_commands::ADDRESS_BAR_PREV_CANDIDATE
            | builtin_commands::FIND_OPEN
            | builtin_commands::FIND_NEXT
            | builtin_commands::FIND_PREV
            | builtin_commands::INLINE_RENAME
            | builtin_commands::VIEW_ZOOM_IN
            | builtin_commands::VIEW_ZOOM_OUT
            | builtin_commands::VIEW_ZOOM_RESET
            | builtin_commands::DEVTOOLS_TOGGLE
            | builtin_commands::DEVTOOLS_PICK_NODE
            | builtin_commands::DEVTOOLS_CLEAR_CONSOLE
            | builtin_commands::PERF_MONITOR_TOGGLE
            | builtin_commands::EXPLODED_VIEW_TOGGLE
            | builtin_commands::EXPLODED_VIEW_RESET_CAMERA
            | builtin_commands::PALETTE_TOGGLE
            | builtin_commands::SHORTCUT_MANAGER_TOGGLE => Some(BuiltinCommandGroup::DesktopShell),
            _ => None,
        }
    }

    /// 注册或更新一条命令元数据（同 `CommandId` 覆盖更新）。
    pub fn register(&mut self, meta: CommandMeta) {
        if let Some(existing) = self.commands.iter_mut().find(|c| c.id == meta.id) {
            *existing = meta;
        } else {
            self.commands.push(meta);
        }
    }

    /// 注销指定命令 ID；若存在并已移除则返回 `true`。
    pub fn unregister(&mut self, id: &CommandId) -> bool {
        let before = self.commands.len();
        self.commands.retain(|c| c.id != *id);
        self.commands.len() != before
    }

    /// 按分层分组注册对应内置命令集。
    pub fn register_builtin_group(&mut self, group: BuiltinCommandGroup) {
        match group {
            BuiltinCommandGroup::WidgetContext => self.register_builtin_widget_context(),
            BuiltinCommandGroup::DesktopShell => self.register_builtin_desktop_shell(),
        }
    }

    /// 批量注册全部内置默认命令（控件上下文组 + 桌面外壳全局组）。
    pub fn register_builtin_defaults(&mut self) {
        self.register_builtin_widget_context();
        self.register_builtin_desktop_shell();
    }

    /// 注册「控件上下文组」内置命令（全部带显式控件语义上下文，无全局常驻热键）。
    pub fn register_builtin_widget_context(&mut self) {
        let builtins = [
            CommandMeta::new(builtin_commands::TEXT_COPY, "Copy", "Editing")
                .with_source(CommandSource::Builtin)
                .with_context("TextInput")
                .with_keywords(&["copy", "clipboard"])
                .with_default_binding(DefaultBinding::press(
                    InputChord::character('c').with_ctrl(),
                )),
            CommandMeta::new(builtin_commands::TEXT_CUT, "Cut", "Editing")
                .with_source(CommandSource::Builtin)
                .with_context("TextInput")
                .with_keywords(&["cut", "clipboard"])
                .with_default_binding(DefaultBinding::press(
                    InputChord::character('x').with_ctrl(),
                )),
            CommandMeta::new(builtin_commands::TEXT_PASTE, "Paste", "Editing")
                .with_source(CommandSource::Builtin)
                .with_context("TextInput")
                .with_keywords(&["paste", "clipboard"])
                .with_default_binding(DefaultBinding::press(
                    InputChord::character('v').with_ctrl(),
                )),
            CommandMeta::new(builtin_commands::TEXT_SELECT_ALL, "Select All", "Editing")
                .with_source(CommandSource::Builtin)
                .with_context("TextInput")
                .with_keywords(&["select", "all"])
                .with_default_binding(DefaultBinding::press(
                    InputChord::character('a').with_ctrl(),
                )),
            CommandMeta::new(builtin_commands::TEXT_UNDO, "Undo", "Editing")
                .with_source(CommandSource::Builtin)
                .with_context("TextInput")
                .with_keywords(&["undo", "history"])
                .with_default_binding(DefaultBinding::press(
                    InputChord::character('z').with_ctrl(),
                )),
            CommandMeta::new(builtin_commands::TEXT_REDO, "Redo", "Editing")
                .with_source(CommandSource::Builtin)
                .with_context("TextInput")
                .with_keywords(&["redo", "history"])
                .with_default_binding(DefaultBinding::press(
                    InputChord::character('y').with_ctrl(),
                )),
            CommandMeta::new(builtin_commands::TEXT_SUBMIT, "Submit Input", "Editing")
                .with_source(CommandSource::Builtin)
                .with_context("TextInput")
                .with_keywords(&["enter", "submit", "confirm"])
                .with_default_binding(DefaultBinding::press(InputChord::named("Enter"))),
            CommandMeta::new(builtin_commands::NAV_UP, "Move Up", "Navigation")
                .with_source(CommandSource::Builtin)
                .with_context("List")
                .with_default_binding(DefaultBinding::new(
                    InputChord::named("ArrowUp"),
                    TriggerPhase::PressRepeat,
                )),
            CommandMeta::new(builtin_commands::NAV_DOWN, "Move Down", "Navigation")
                .with_source(CommandSource::Builtin)
                .with_context(builtin_contexts::LIST)
                .with_default_binding(DefaultBinding::new(
                    InputChord::named("ArrowDown"),
                    TriggerPhase::PressRepeat,
                )),
            CommandMeta::new(builtin_commands::NAV_LEFT, "Move Left", "Navigation")
                .with_source(CommandSource::Builtin)
                .with_context(builtin_contexts::LIST)
                .with_default_binding(DefaultBinding::new(
                    InputChord::named("ArrowLeft"),
                    TriggerPhase::PressRepeat,
                )),
            CommandMeta::new(builtin_commands::NAV_RIGHT, "Move Right", "Navigation")
                .with_source(CommandSource::Builtin)
                .with_context(builtin_contexts::LIST)
                .with_default_binding(DefaultBinding::new(
                    InputChord::named("ArrowRight"),
                    TriggerPhase::PressRepeat,
                )),
            CommandMeta::new(builtin_commands::NAV_HOME, "Move to First", "Navigation")
                .with_source(CommandSource::Builtin)
                .with_context(builtin_contexts::LIST)
                .with_default_binding(DefaultBinding::press(InputChord::named("Home"))),
            CommandMeta::new(builtin_commands::NAV_END, "Move to Last", "Navigation")
                .with_source(CommandSource::Builtin)
                .with_context(builtin_contexts::LIST)
                .with_default_binding(DefaultBinding::press(InputChord::named("End"))),
            CommandMeta::new(builtin_commands::NAV_PAGE_UP, "Page Up", "Navigation")
                .with_source(CommandSource::Builtin)
                .with_context(builtin_contexts::LIST)
                .with_default_binding(DefaultBinding::new(
                    InputChord::named("PageUp"),
                    TriggerPhase::PressRepeat,
                )),
            CommandMeta::new(builtin_commands::NAV_PAGE_DOWN, "Page Down", "Navigation")
                .with_source(CommandSource::Builtin)
                .with_context(builtin_contexts::LIST)
                .with_default_binding(DefaultBinding::new(
                    InputChord::named("PageDown"),
                    TriggerPhase::PressRepeat,
                )),
            CommandMeta::new(
                builtin_commands::NAV_CONFIRM,
                "Confirm Selection",
                "Navigation",
            )
            .with_source(CommandSource::Builtin)
            .with_context("List")
            .with_default_binding(DefaultBinding::press(InputChord::named("Enter"))),
            CommandMeta::new(builtin_commands::NAV_CANCEL, "Cancel / Close", "Navigation")
                .with_source(CommandSource::Builtin)
                .with_context("Modal")
                .with_default_binding(DefaultBinding::press(InputChord::named("Escape"))),
            CommandMeta::new(builtin_commands::TREE_EXPAND, "Expand Node", "Tree")
                .with_source(CommandSource::Builtin)
                .with_context("TreeView")
                .with_default_binding(DefaultBinding::press(InputChord::named("ArrowRight"))),
            CommandMeta::new(builtin_commands::TREE_COLLAPSE, "Collapse Node", "Tree")
                .with_source(CommandSource::Builtin)
                .with_context(builtin_contexts::TREE_VIEW)
                .with_default_binding(DefaultBinding::press(InputChord::named("ArrowLeft"))),
            CommandMeta::new(builtin_commands::MEDIA_PLAY_PAUSE, "Play / Pause", "Media")
                .with_source(CommandSource::Builtin)
                .with_context(builtin_contexts::MEDIA_TRANSPORT)
                .with_keywords(&["media", "play", "pause", "toggle"])
                .with_default_binding(DefaultBinding::press(InputChord::named("Space"))),
            CommandMeta::new(
                builtin_commands::MEDIA_SEEK_BACKWARD,
                "Seek Backward",
                "Media",
            )
            .with_source(CommandSource::Builtin)
            .with_context(builtin_contexts::MEDIA_TRANSPORT)
            .with_keywords(&["media", "seek", "rewind", "backward"])
            .with_default_binding(DefaultBinding::new(
                InputChord::named("ArrowLeft"),
                TriggerPhase::PressRepeat,
            )),
            CommandMeta::new(
                builtin_commands::MEDIA_SEEK_FORWARD,
                "Seek Forward",
                "Media",
            )
            .with_source(CommandSource::Builtin)
            .with_context(builtin_contexts::MEDIA_TRANSPORT)
            .with_keywords(&["media", "seek", "forward"])
            .with_default_binding(DefaultBinding::new(
                InputChord::named("ArrowRight"),
                TriggerPhase::PressRepeat,
            )),
            CommandMeta::new(builtin_commands::MEDIA_SEEK_START, "Seek to Start", "Media")
                .with_source(CommandSource::Builtin)
                .with_context(builtin_contexts::MEDIA_TRANSPORT)
                .with_keywords(&["media", "seek", "start", "home"])
                .with_default_binding(DefaultBinding::press(InputChord::named("Home"))),
            CommandMeta::new(builtin_commands::MEDIA_SEEK_END, "Seek to End", "Media")
                .with_source(CommandSource::Builtin)
                .with_context(builtin_contexts::MEDIA_TRANSPORT)
                .with_keywords(&["media", "seek", "end"])
                .with_default_binding(DefaultBinding::press(InputChord::named("End"))),
            CommandMeta::new(
                builtin_commands::PASSWORD_TOGGLE_REVEAL,
                "Toggle Password Visibility",
                "Editing",
            )
            .with_source(CommandSource::Builtin)
            .with_context(builtin_contexts::PASSWORD_BOX)
            .with_keywords(&["password", "reveal", "show", "hide"])
            .with_default_binding(DefaultBinding::press(InputChord::function(8).with_alt())),
            CommandMeta::new(
                builtin_commands::DROPDOWN_OPEN,
                "Open Dropdown",
                "Navigation",
            )
            .with_source(CommandSource::Builtin)
            .with_context(builtin_contexts::DROPDOWN)
            .with_keywords(&["dropdown", "open", "expand", "popup"])
            .with_default_binding(DefaultBinding::press(
                InputChord::named("ArrowDown").with_alt(),
            )),
            CommandMeta::new(
                builtin_commands::DROPDOWN_CLOSE,
                "Close Dropdown",
                "Navigation",
            )
            .with_source(CommandSource::Builtin)
            .with_context(builtin_contexts::DROPDOWN)
            .with_keywords(&["dropdown", "close", "collapse", "popup"])
            .with_default_binding(DefaultBinding::press(
                InputChord::named("ArrowUp").with_alt(),
            )),
            CommandMeta::new(builtin_commands::REORDER_MOVE_UP, "Move Item Up", "Reorder")
                .with_source(CommandSource::Builtin)
                .with_context(builtin_contexts::REORDERABLE_ITEM)
                .with_keywords(&["reorder", "move", "up", "sort"])
                .with_default_binding(DefaultBinding::new(
                    InputChord::named("ArrowUp").with_ctrl().with_shift(),
                    TriggerPhase::PressRepeat,
                )),
            CommandMeta::new(
                builtin_commands::REORDER_MOVE_DOWN,
                "Move Item Down",
                "Reorder",
            )
            .with_source(CommandSource::Builtin)
            .with_context(builtin_contexts::REORDERABLE_ITEM)
            .with_keywords(&["reorder", "move", "down", "sort"])
            .with_default_binding(DefaultBinding::new(
                InputChord::named("ArrowDown").with_ctrl().with_shift(),
                TriggerPhase::PressRepeat,
            )),
            CommandMeta::new(
                builtin_commands::REORDER_MOVE_TOP,
                "Move Item to Top",
                "Reorder",
            )
            .with_source(CommandSource::Builtin)
            .with_context(builtin_contexts::REORDERABLE_ITEM)
            .with_keywords(&["reorder", "move", "top", "first", "sort"])
            .with_default_binding(DefaultBinding::press(
                InputChord::named("Home").with_ctrl().with_shift(),
            )),
            CommandMeta::new(
                builtin_commands::REORDER_MOVE_BOTTOM,
                "Move Item to Bottom",
                "Reorder",
            )
            .with_source(CommandSource::Builtin)
            .with_context(builtin_contexts::REORDERABLE_ITEM)
            .with_keywords(&["reorder", "move", "bottom", "last", "sort"])
            .with_default_binding(DefaultBinding::press(
                InputChord::named("End").with_ctrl().with_shift(),
            )),
        ];
        for meta in builtins {
            self.register(meta);
        }
    }

    /// 注册「桌面外壳全局组」内置命令（标签页、地址栏、搜索、行内重命名、视图缩放、命令面板、快捷键管理器与开发者工具）。
    pub fn register_builtin_desktop_shell(&mut self) {
        let builtins = [
            CommandMeta::new(builtin_commands::TAB_CLOSE, "Close Tab", "Tabs")
                .with_source(CommandSource::Builtin)
                .with_context("TabView")
                .with_default_binding(DefaultBinding::press(
                    InputChord::character('w').with_ctrl(),
                )),
            CommandMeta::new(
                builtin_commands::TAB_CLOSE_TARGET,
                "Close Target Tab",
                "Tabs",
            )
            .with_source(CommandSource::Builtin)
            .with_context(pointer_target_contexts::TAB_ITEM)
            .with_keywords(&["close", "tab", "middle", "click", "target"])
            .with_default_binding(DefaultBinding::new(
                InputChord::mouse(MouseButton::Middle),
                TriggerPhase::Click,
            )),
            CommandMeta::new(builtin_commands::TAB_DUPLICATE, "Duplicate Tab", "Tabs")
                .with_source(CommandSource::Builtin)
                .with_context("TabView")
                .with_default_binding(DefaultBinding::press(
                    InputChord::character('k').with_ctrl().with_shift(),
                )),
            CommandMeta::new(
                builtin_commands::TAB_REOPEN_CLOSED,
                "Reopen Closed Tab",
                "Tabs",
            )
            .with_source(CommandSource::Builtin)
            .with_context("TabView")
            .with_default_binding(DefaultBinding::press(
                InputChord::character('t').with_ctrl().with_shift(),
            )),
            CommandMeta::new(
                builtin_commands::TAB_TOGGLE_VERTICAL,
                "Toggle Vertical Tabs",
                "Tabs",
            )
            .with_source(CommandSource::Builtin)
            .with_context("TabView")
            .with_default_binding(DefaultBinding::press(
                InputChord::character(',').with_ctrl().with_shift(),
            )),
            CommandMeta::new(builtin_commands::TAB_SEARCH, "Search Tabs", "Tabs")
                .with_source(CommandSource::Builtin)
                .with_context("TabView")
                .with_keywords(&["search", "tabs", "switch", "find", "workspaces"])
                .with_default_binding(DefaultBinding::press(
                    InputChord::character('a').with_ctrl().with_shift(),
                )),
            CommandMeta::new(builtin_commands::TAB_NEXT, "Next Tab", "Tabs")
                .with_source(CommandSource::Builtin)
                .with_context("TabView")
                .with_default_binding(DefaultBinding::press(InputChord::named("Tab").with_ctrl())),
            CommandMeta::new(builtin_commands::TAB_PREV, "Previous Tab", "Tabs")
                .with_source(CommandSource::Builtin)
                .with_context("TabView")
                .with_default_binding(DefaultBinding::press(
                    InputChord::named("Tab").with_ctrl().with_shift(),
                )),
            CommandMeta::new(
                builtin_commands::ADDRESS_BAR_FOCUS,
                "Focus Address Bar",
                "Address Bar",
            )
            .with_source(CommandSource::Builtin)
            .with_context(builtin_contexts::ADDRESS_BAR)
            .with_keywords(&["address", "url", "location", "focus"])
            .with_default_binding(DefaultBinding::press(
                InputChord::character('l').with_ctrl(),
            )),
            CommandMeta::new(
                builtin_commands::ADDRESS_BAR_DELETE_HISTORY,
                "Delete History Entry",
                "Address Bar",
            )
            .with_source(CommandSource::Builtin)
            .with_context(builtin_contexts::ADDRESS_BAR)
            .with_keywords(&["address", "history", "delete", "remove"])
            .with_default_binding(DefaultBinding::press(
                InputChord::named("Delete").with_shift(),
            )),
            CommandMeta::new(
                builtin_commands::ADDRESS_BAR_NEXT_CANDIDATE,
                "Next Suggestion",
                "Address Bar",
            )
            .with_source(CommandSource::Builtin)
            .with_context(builtin_contexts::ADDRESS_BAR)
            .with_keywords(&["address", "suggestion", "next"])
            .with_default_binding(DefaultBinding::new(
                InputChord::character('n').with_ctrl(),
                TriggerPhase::PressRepeat,
            )),
            CommandMeta::new(
                builtin_commands::ADDRESS_BAR_PREV_CANDIDATE,
                "Previous Suggestion",
                "Address Bar",
            )
            .with_source(CommandSource::Builtin)
            .with_context(builtin_contexts::ADDRESS_BAR)
            .with_keywords(&["address", "suggestion", "previous"])
            .with_default_binding(DefaultBinding::new(
                InputChord::character('p').with_ctrl(),
                TriggerPhase::PressRepeat,
            )),
            CommandMeta::new(builtin_commands::FIND_OPEN, "Find", "Search")
                .with_source(CommandSource::Builtin)
                .with_context(builtin_contexts::SEARCH)
                .with_keywords(&["find", "search", "filter"])
                .with_default_binding(DefaultBinding::press(
                    InputChord::character('f').with_ctrl(),
                )),
            CommandMeta::new(builtin_commands::FIND_NEXT, "Find Next Match", "Search")
                .with_source(CommandSource::Builtin)
                .with_context(builtin_contexts::SEARCH)
                .with_keywords(&["find", "next", "match"])
                .with_default_binding(DefaultBinding::new(
                    InputChord::function(3),
                    TriggerPhase::PressRepeat,
                )),
            CommandMeta::new(builtin_commands::FIND_PREV, "Find Previous Match", "Search")
                .with_source(CommandSource::Builtin)
                .with_context(builtin_contexts::SEARCH)
                .with_keywords(&["find", "previous", "match"])
                .with_default_binding(DefaultBinding::new(
                    InputChord::function(3).with_shift(),
                    TriggerPhase::PressRepeat,
                )),
            CommandMeta::new(builtin_commands::INLINE_RENAME, "Rename Inline", "Editing")
                .with_source(CommandSource::Builtin)
                .with_context(builtin_contexts::INLINE_EDIT)
                .with_keywords(&["rename", "edit", "inline"])
                .with_default_binding(DefaultBinding::press(InputChord::function(2))),
            CommandMeta::new(builtin_commands::VIEW_ZOOM_IN, "Zoom In", "View")
                .with_source(CommandSource::Builtin)
                .with_keywords(&["zoom", "scale", "in", "enlarge"])
                .with_default_binding(DefaultBinding::press(
                    InputChord::character('=').with_ctrl(),
                )),
            CommandMeta::new(builtin_commands::VIEW_ZOOM_OUT, "Zoom Out", "View")
                .with_source(CommandSource::Builtin)
                .with_keywords(&["zoom", "scale", "out", "shrink"])
                .with_default_binding(DefaultBinding::press(
                    InputChord::character('-').with_ctrl(),
                )),
            CommandMeta::new(builtin_commands::VIEW_ZOOM_RESET, "Reset Zoom", "View")
                .with_source(CommandSource::Builtin)
                .with_keywords(&["zoom", "scale", "reset"])
                .with_default_binding(DefaultBinding::press(
                    InputChord::character('0').with_ctrl(),
                )),
            CommandMeta::new(
                builtin_commands::DEVTOOLS_TOGGLE,
                "Toggle DevTools",
                "Developer",
            )
            .with_source(CommandSource::Builtin)
            .with_keywords(&["devtools", "inspector", "debug"])
            .with_default_binding(DefaultBinding::press(InputChord::function(12)))
            .with_secondary_default_binding(DefaultBinding::press(
                InputChord::character('i').with_ctrl().with_shift(),
            )),
            CommandMeta::new(
                builtin_commands::DEVTOOLS_PICK_NODE,
                "Toggle Node Picker",
                "Developer",
            )
            .with_source(CommandSource::Builtin)
            .with_keywords(&["devtools", "picker", "inspect", "element"])
            .with_default_binding(DefaultBinding::press(
                InputChord::character('c').with_ctrl().with_shift(),
            )),
            CommandMeta::new(
                builtin_commands::DEVTOOLS_CLEAR_CONSOLE,
                "Clear Console",
                "Developer",
            )
            .with_source(CommandSource::Builtin)
            .with_context(builtin_contexts::DEVTOOLS)
            .with_keywords(&["devtools", "console", "clear"])
            .with_default_binding(DefaultBinding::press(
                InputChord::character('l').with_ctrl(),
            )),
            CommandMeta::new(
                builtin_commands::PERF_MONITOR_TOGGLE,
                "Toggle Performance Monitor",
                "Developer",
            )
            .with_source(CommandSource::Builtin)
            .with_keywords(&["performance", "fps", "monitor", "hud"])
            .with_default_binding(DefaultBinding::press(
                InputChord::character('o').with_ctrl().with_shift(),
            )),
            CommandMeta::new(
                builtin_commands::EXPLODED_VIEW_TOGGLE,
                "Toggle Exploded View",
                "Developer",
            )
            .with_source(CommandSource::Builtin)
            .with_keywords(&["exploded", "3d", "layers", "inspector"]),
            CommandMeta::new(
                builtin_commands::EXPLODED_VIEW_RESET_CAMERA,
                "Reset Exploded View Camera",
                "Developer",
            )
            .with_source(CommandSource::Builtin)
            .with_context(builtin_contexts::EXPLODED_VIEW)
            .with_keywords(&["exploded", "camera", "reset"])
            .with_default_binding(DefaultBinding::press(InputChord::character('r').with_alt())),
            CommandMeta::new(
                builtin_commands::PALETTE_TOGGLE,
                "Toggle Command Palette",
                "Application",
            )
            .with_source(CommandSource::Builtin)
            .with_keywords(&["palette", "commands", "search"])
            .with_default_binding(DefaultBinding::press(
                InputChord::character('p').with_ctrl().with_shift(),
            )),
            CommandMeta::new(
                builtin_commands::SHORTCUT_MANAGER_TOGGLE,
                "Open Shortcut Manager",
                "Application",
            )
            .with_source(CommandSource::Builtin)
            .with_keywords(&["shortcuts", "keybindings", "hotkeys"])
            .with_default_binding(DefaultBinding::new(
                [
                    InputChord::character('k').with_ctrl(),
                    InputChord::character('s').with_ctrl(),
                ],
                TriggerPhase::Press,
            )),
        ];
        for meta in builtins {
            self.register(meta);
        }
    }

    /// 按命令 ID 查找元数据。
    #[must_use]
    pub fn get(&self, id: &CommandId) -> Option<&CommandMeta> {
        self.commands.iter().find(|c| &c.id == id)
    }

    /// 返回全部已注册命令切片。
    #[must_use]
    pub fn all(&self) -> &[CommandMeta] {
        &self.commands
    }

    /// 结合增量覆盖表计算所有命令的当前生效绑定列表。
    #[must_use]
    pub fn resolve_effective_bindings(&self, overrides: &KeymapOverrides) -> Vec<EffectiveBinding> {
        self.commands
            .iter()
            .map(|meta| {
                if let Some(entry) = overrides.get(&meta.id) {
                    match &entry.kind {
                        KeymapOverrideKind::Unbind => EffectiveBinding {
                            command_id: meta.id.clone(),
                            title: meta.title.clone(),
                            group: meta.group.clone(),
                            sequence: None,
                            phase: meta
                                .default_binding
                                .as_ref()
                                .map_or(TriggerPhase::Press, |d| d.phase),
                            context: meta.context.clone(),
                            overridden: true,
                            source: meta.source,
                        },
                        KeymapOverrideKind::Bind {
                            sequence,
                            phase,
                            context,
                        } => EffectiveBinding {
                            command_id: meta.id.clone(),
                            title: meta.title.clone(),
                            group: meta.group.clone(),
                            sequence: Some(sequence.clone()),
                            phase: *phase,
                            context: context.clone().or_else(|| meta.context.clone()),
                            overridden: true,
                            source: meta.source,
                        },
                    }
                } else {
                    EffectiveBinding {
                        command_id: meta.id.clone(),
                        title: meta.title.clone(),
                        group: meta.group.clone(),
                        sequence: meta.default_binding.as_ref().map(|d| d.sequence.clone()),
                        phase: meta
                            .default_binding
                            .as_ref()
                            .map_or(TriggerPhase::Press, |d| d.phase),
                        context: meta.context.clone(),
                        overridden: false,
                        source: meta.source,
                    }
                }
            })
            .collect()
    }

    /// 从命令目录与增量覆盖表构建运行时 [`ShortcutEngine<CommandId>`]。
    #[must_use]
    pub fn build_engine(&self, overrides: &KeymapOverrides) -> ShortcutEngine<CommandId> {
        self.build_engine_filtered(overrides, |_| true)
    }

    /// 按谓词过滤命令目录后，结合增量覆盖表构建运行时 [`ShortcutEngine<CommandId>`]。
    #[must_use]
    pub fn build_engine_filtered(
        &self,
        overrides: &KeymapOverrides,
        predicate: impl Fn(&CommandMeta) -> bool,
    ) -> ShortcutEngine<CommandId> {
        let mut engine = ShortcutEngine::new();
        for eff in self.resolve_effective_bindings(overrides) {
            let Some(meta) = self.get(&eff.command_id) else {
                continue;
            };
            if !predicate(meta) {
                continue;
            }
            if let Some(seq) = eff.sequence {
                engine.bind(ShortcutBinding {
                    sequence: seq,
                    phase: eff.phase,
                    context: eff.context.clone(),
                    action: eff.command_id.clone(),
                });
            }
            if !eff.overridden {
                for extra in &meta.secondary_default_bindings {
                    engine.bind(ShortcutBinding {
                        sequence: extra.sequence.clone(),
                        phase: extra.phase,
                        context: meta.context.clone(),
                        action: meta.id.clone(),
                    });
                }
            }
        }
        engine
    }

    /// 查找指定命令的当前生效绑定详情（已合并默认绑定与增量覆盖）。
    #[must_use]
    pub fn effective_binding_for(
        &self,
        id: &CommandId,
        overrides: &KeymapOverrides,
    ) -> Option<EffectiveBinding> {
        self.resolve_effective_bindings(overrides)
            .into_iter()
            .find(|b| &b.command_id == id)
    }

    /// 查找指定命令当前的格式化快捷键字符串（供 `CommandPalette` / `ShortcutBar` 消费）。
    #[must_use]
    pub fn shortcut_label_for(
        &self,
        id: &CommandId,
        overrides: &KeymapOverrides,
    ) -> Option<String> {
        self.effective_binding_for(id, overrides)
            .and_then(|b| b.sequence.map(|s| s.display_label()))
    }

    /// 查找指定命令当前的统一快捷键展示规格 IR（若未注册或已解绑则返回 `None`）。
    #[must_use]
    pub fn display_spec_for(
        &self,
        id: &CommandId,
        overrides: &KeymapOverrides,
    ) -> Option<ShortcutDisplaySpec> {
        self.effective_binding_for(id, overrides)
            .as_ref()
            .and_then(ShortcutDisplaySpec::from_effective_binding)
    }
}

/// 增量键绑定覆盖项类型。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeymapOverrideKind {
    /// 覆盖为新的和弦序列、触发时机或上下文。
    Bind {
        sequence: InputSequence,
        phase: TriggerPhase,
        context: Option<String>,
    },
    /// 显式解绑该命令。
    Unbind,
}

/// 单条增量键绑定覆盖记录。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeymapOverrideEntry {
    pub command_id: CommandId,
    pub kind: KeymapOverrideKind,
}

/// 纯增量可序列化键绑定覆盖表（仅记录相对默认命令目录的变更）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeymapOverrides {
    pub entries: Vec<KeymapOverrideEntry>,
}

impl KeymapOverrides {
    /// 创建空覆盖表。
    #[must_use]
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// 查找某条命令的覆盖记录。
    #[must_use]
    pub fn get(&self, id: &CommandId) -> Option<&KeymapOverrideEntry> {
        self.entries.iter().find(|e| &e.command_id == id)
    }

    /// 是否存在覆盖记录。
    #[must_use]
    pub fn is_overridden(&self, id: &CommandId) -> bool {
        self.get(id).is_some()
    }

    /// 设置或更新某条命令的键绑定覆盖。
    pub fn set_binding(
        &mut self,
        command_id: CommandId,
        sequence: impl Into<InputSequence>,
        phase: TriggerPhase,
        context: Option<String>,
    ) {
        let kind = KeymapOverrideKind::Bind {
            sequence: sequence.into(),
            phase,
            context,
        };
        if let Some(entry) = self.entries.iter_mut().find(|e| e.command_id == command_id) {
            entry.kind = kind;
        } else {
            self.entries.push(KeymapOverrideEntry { command_id, kind });
        }
    }

    /// 解绑某条命令。
    pub fn unbind(&mut self, command_id: CommandId) {
        if let Some(entry) = self.entries.iter_mut().find(|e| e.command_id == command_id) {
            entry.kind = KeymapOverrideKind::Unbind;
        } else {
            self.entries.push(KeymapOverrideEntry {
                command_id,
                kind: KeymapOverrideKind::Unbind,
            });
        }
    }

    /// 恢复单条命令至默认绑定。
    pub fn reset_command(&mut self, command_id: &CommandId) {
        self.entries.retain(|e| &e.command_id != command_id);
    }

    /// 清空全部增量覆盖（全局恢复默认）。
    pub fn reset_all(&mut self) {
        self.entries.clear();
    }
}

/// 指针命中目标上下文：用于向快捷键引擎声明当前指针命中的局部上下文与目标节点身份。
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PointerTargetContext {
    /// 语义上下文名称（例如 [`pointer_target_contexts::TAB_ITEM`]）。
    pub context: String,
    /// 命中的目标组件或实体节点 ID（用于在按下时锁定目标身份，并在命令派发时回传给宿主）。
    pub target_node: u64,
}

impl PointerTargetContext {
    /// 构造一条指针命中目标上下文。
    #[must_use]
    pub fn new(context: impl Into<String>, target_node: u64) -> Self {
        Self {
            context: context.into(),
            target_node,
        }
    }

    /// 构造可关闭标签页的指针命中目标上下文。
    #[must_use]
    pub fn tab_item(target_node: u64) -> Self {
        Self::new(pointer_target_contexts::TAB_ITEM, target_node)
    }

    /// 转换为快捷键上下文栈帧。
    #[must_use]
    pub fn to_context_frame(&self) -> ShortcutContextFrame {
        ShortcutContextFrame {
            context: self.context.clone(),
            target_node: Some(self.target_node),
        }
    }
}

/// 快捷键上下文栈单层帧。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutContextFrame {
    /// 语义上下文名称（如 `"Window"`、`"Pane"`、`"TextInput"`）。
    pub context: String,
    /// 该层对应的目标组件实例节点 ID（用于多实例精准路由）。
    pub target_node: Option<u64>,
}

/// 运行时快捷键上下文栈（由外向内存储，求值时由内向外冒泡）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShortcutContextStack {
    frames: Vec<ShortcutContextFrame>,
}

impl ShortcutContextStack {
    /// 创建空上下文栈。
    #[must_use]
    pub fn new() -> Self {
        Self { frames: Vec::new() }
    }

    /// 压入一层上下文与可选目标组件节点 ID。
    pub fn push(&mut self, context: impl Into<String>, target_node: Option<u64>) {
        self.frames.push(ShortcutContextFrame {
            context: context.into(),
            target_node,
        });
    }

    /// 弹出最内层上下文。
    pub fn pop(&mut self) -> Option<ShortcutContextFrame> {
        self.frames.pop()
    }

    /// 清空上下文栈。
    pub fn clear(&mut self) {
        self.frames.clear();
    }

    /// 返回当前上下文帧切片（由外到内）。
    #[must_use]
    pub fn frames(&self) -> &[ShortcutContextFrame] {
        &self.frames
    }

    /// 提取上下文名称切片供 [`ShortcutEngine::process`] 使用。
    #[must_use]
    pub fn context_names(&self) -> Vec<&str> {
        self.frames.iter().map(|f| f.context.as_str()).collect()
    }

    /// 当前焦点是否处于文本编辑上下文（用于裸字符隔离护栏）。
    #[must_use]
    pub fn is_text_input_active(&self) -> bool {
        self.frames.iter().rev().any(|f| {
            matches!(
                f.context.as_str(),
                "TextInput" | "TextArea" | "CodeEditor" | "RichEditBox"
            )
        })
    }

    /// 返回附加指针命中目标上下文后的临时上下文栈（指针目标位于最内层，优先于焦点栈匹配）。
    #[must_use]
    pub fn with_pointer_target(&self, pointer_target: Option<&PointerTargetContext>) -> Self {
        let mut merged = self.clone();
        if let Some(target) = pointer_target {
            merged.push(target.context.clone(), Some(target.target_node));
        }
        merged
    }

    /// 根据命中的上下文名称由内向外解析目标组件实例 ID。
    #[must_use]
    pub fn resolve_target_for_context(&self, matched_ctx: Option<&str>) -> Option<u64> {
        match matched_ctx {
            Some(ctx) => self
                .frames
                .iter()
                .rev()
                .find(|f| f.context == ctx)
                .and_then(|f| f.target_node),
            None => self.frames.iter().rev().find_map(|f| f.target_node),
        }
    }

    /// 仅当目标可用且可见时压入一层上下文；禁用或不可见目标直接过滤跳过。
    pub fn push_if_interactive(
        &mut self,
        context: impl Into<String>,
        target_node: Option<u64>,
        enabled: bool,
        visible: bool,
    ) -> bool {
        if !enabled || !visible {
            return false;
        }
        self.push(context, target_node);
        true
    }

    /// 过滤掉指向禁用/不可见节点的上下文帧，保持剩余帧严格的由外到内确定性顺序。
    ///
    /// `target_node` 为 `None` 的纯语义容器帧默认保留。
    #[must_use]
    pub fn filtered_by_target<F>(&self, is_interactive: F) -> Self
    where
        F: Fn(u64) -> bool,
    {
        let frames = self
            .frames
            .iter()
            .filter(|f| f.target_node.is_none_or(&is_interactive))
            .cloned()
            .collect();
        Self { frames }
    }

    /// 仅当指针命中目标可用且可见时附加指针目标上下文；否则返回原上下文栈副本。
    #[must_use]
    pub fn with_pointer_target_if(
        &self,
        pointer_target: Option<&PointerTargetContext>,
        enabled: bool,
        visible: bool,
    ) -> Self {
        if enabled && visible {
            self.with_pointer_target(pointer_target)
        } else {
            self.clone()
        }
    }

    /// 按交互性过滤回调由内向外解析目标组件实例 ID，自动跳过禁用或不可见目标。
    #[must_use]
    pub fn resolve_target_for_context_filtered<F>(
        &self,
        matched_ctx: Option<&str>,
        is_interactive: F,
    ) -> Option<u64>
    where
        F: Fn(u64) -> bool,
    {
        match matched_ctx {
            Some(ctx) => self
                .frames
                .iter()
                .rev()
                .filter(|f| f.context == ctx)
                .filter_map(|f| f.target_node)
                .find(|&node| is_interactive(node)),
            None => self
                .frames
                .iter()
                .rev()
                .filter_map(|f| f.target_node)
                .find(|&node| is_interactive(node)),
        }
    }

    /// 结合可选指针命中目标上下文解析命令目标组件实例 ID（命中指针目标上下文或全局匹配时优先返回指针目标）。
    #[must_use]
    pub fn resolve_target_with_pointer(
        &self,
        matched_ctx: Option<&str>,
        pointer_target: Option<&PointerTargetContext>,
    ) -> Option<u64> {
        if let Some(pt) = pointer_target {
            match matched_ctx {
                Some(ctx) if ctx == pt.context => return Some(pt.target_node),
                None => return Some(pt.target_node),
                Some(_) => {}
            }
        }
        self.resolve_target_for_context(matched_ctx)
    }
}

/// 分级冲突严重程度。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ConflictSeverity {
    /// 硬冲突：同（或冒泡重叠）上下文下序列相同且触发时机互斥（如 `Press` vs `Press`）。
    Hard,
    /// 可共存提示：互补触发时机共存（如 `Click` + `Hold`），或存在序列前缀关系（存在延时/竞争）。
    CoexistHint,
}

/// 单条冲突检测结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutConflict {
    /// 发生冲突或共存的既有命令 ID。
    pub other_command_id: CommandId,
    /// 既有命令标题。
    pub other_title: String,
    /// 冲突分级。
    pub severity: ConflictSeverity,
    /// 冲突原因摘要（英文）。
    pub reason: String,
}

/// 两个上下文是否存在冒泡重叠关系（任一为全局 `None`，或两者相等）。
#[must_use]
pub fn contexts_overlap(a: Option<&str>, b: Option<&str>) -> bool {
    match (a, b) {
        (None, _) | (_, None) => true,
        (Some(ca), Some(cb)) => ca == cb,
    }
}

/// 检测候选绑定与现有生效绑定集合之间的分级冲突。
#[must_use]
pub fn detect_conflicts(
    candidate_id: &CommandId,
    candidate_seq: &InputSequence,
    candidate_phase: TriggerPhase,
    candidate_ctx: Option<&str>,
    existing: &[EffectiveBinding],
) -> Vec<ShortcutConflict> {
    let mut conflicts = Vec::new();
    if candidate_seq.is_empty() {
        return conflicts;
    }
    let norm_candidate = candidate_seq.normalized();

    if let Err(err) = check_reserved_focus_key(&norm_candidate, None) {
        conflicts.push(ShortcutConflict {
            other_command_id: CommandId::new("focus.reserved_key"),
            other_title: "Focus Navigation".to_owned(),
            severity: ConflictSeverity::Hard,
            reason: err.reason().to_owned(),
        });
    }

    for other in existing {
        if &other.command_id == candidate_id {
            continue;
        }
        let Some(other_seq) = &other.sequence else {
            continue;
        };
        if !contexts_overlap(candidate_ctx, other.context.as_deref()) {
            continue;
        }

        let norm_other = other_seq.normalized();
        if norm_candidate == norm_other {
            if candidate_phase.conflicts_mutually_with(other.phase) {
                conflicts.push(ShortcutConflict {
                    other_command_id: other.command_id.clone(),
                    other_title: other.title.clone(),
                    severity: ConflictSeverity::Hard,
                    reason: format!(
                        "Mutually exclusive phase {} conflicts with {}",
                        candidate_phase.label(),
                        other.phase.label()
                    ),
                });
            } else {
                conflicts.push(ShortcutConflict {
                    other_command_id: other.command_id.clone(),
                    other_title: other.title.clone(),
                    severity: ConflictSeverity::CoexistHint,
                    reason: format!(
                        "Coexists with {} phase on the same chord",
                        other.phase.label()
                    ),
                });
            }
        } else if is_strict_prefix(&norm_candidate, &norm_other)
            || is_strict_prefix(&norm_other, &norm_candidate)
        {
            conflicts.push(ShortcutConflict {
                other_command_id: other.command_id.clone(),
                other_title: other.title.clone(),
                severity: ConflictSeverity::CoexistHint,
                reason: "Shares sequence prefix; triggers with sequence window".to_owned(),
            });
        }
    }

    conflicts
}

fn is_strict_prefix(prefix: &InputSequence, full: &InputSequence) -> bool {
    prefix.len() < full.len() && full.steps()[..prefix.len()] == prefix.steps()[..]
}

/// 裸 `Tab` / `Shift+Tab` 快捷键绑定的显式豁免条件。
///
/// 仅当舞台显式捕获 `Tab`（如 `KeyCapturePolicy::CAPTURE_TAB`）且存在可逃出的 `F6` 地标时允许放行。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct FocusKeyExemption {
    /// 当前上下文是否显式捕获 `Tab`。
    pub captures_tab: bool,
    /// 是否存在可逃出的 `F6` 地标。
    pub has_escapable_f6_landmark: bool,
}

impl FocusKeyExemption {
    /// 判断是否同时满足豁免裸 `Tab` / `Shift+Tab` 护栏的全部条件。
    #[must_use]
    pub const fn allows_tab(self) -> bool {
        self.captures_tab && self.has_escapable_f6_landmark
    }
}

/// 违反焦点保留键护栏的硬拦截错误。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ReservedFocusKeyError {
    /// 裸 `F6` / `Shift+F6` 一律禁止注册为普通快捷键（无豁免）。
    BareF6Forbidden,
    /// 裸 `Tab` / `Shift+Tab` 默认禁止注册，除非显式提供完整 [`FocusKeyExemption`]。
    BareTabForbidden,
}

impl ReservedFocusKeyError {
    /// 返回英文诊断原因说明。
    #[must_use]
    pub const fn reason(self) -> &'static str {
        match self {
            Self::BareF6Forbidden => {
                "Bare F6/Shift+F6 is reserved for landmark focus navigation and cannot be bound"
            }
            Self::BareTabForbidden => {
                "Bare Tab/Shift+Tab is reserved for focus traversal unless exempted with captures_tab and has_escapable_f6_landmark"
            }
        }
    }
}

/// 安全护栏：校验输入序列是否违反焦点保留键契约（无 `Ctrl`/`Alt`/`Meta` 修饰的裸单键
/// `Tab`/`Shift+Tab`/`F6`/`Shift+F6`）。
///
/// - 裸 `F6` / `Shift+F6`：一律返回 `Err(ReservedFocusKeyError::BareF6Forbidden)`（无豁免）。
/// - 裸 `Tab` / `Shift+Tab`：默认返回 `Err(ReservedFocusKeyError::BareTabForbidden)`；
///   仅在 `exemption` 为 `Some(FocusKeyExemption { captures_tab: true, has_escapable_f6_landmark: true })` 时放行。
/// - 含 `Ctrl`/`Alt`/`Meta` 修饰键或长度不为 `1` 的多步序列：一律放行。
pub fn check_reserved_focus_key(
    sequence: &InputSequence,
    exemption: Option<FocusKeyExemption>,
) -> Result<(), ReservedFocusKeyError> {
    if sequence.len() != 1 {
        return Ok(());
    }
    let Some(first) = sequence.first() else {
        return Ok(());
    };
    if !first.is_plain_or_shift_only() {
        return Ok(());
    }
    match first.key {
        InputKey::Function(6) => Err(ReservedFocusKeyError::BareF6Forbidden),
        InputKey::Named("Tab") => {
            if exemption.is_some_and(FocusKeyExemption::allows_tab) {
                Ok(())
            } else {
                Err(ReservedFocusKeyError::BareTabForbidden)
            }
        }
        _ => Ok(()),
    }
}

/// 安全护栏：判断是否禁止将指定序列注册为普通快捷键。
#[must_use]
pub fn is_forbidden_reserved_focus_key(
    sequence: &InputSequence,
    exemption: Option<FocusKeyExemption>,
) -> bool {
    check_reserved_focus_key(sequence, exemption).is_err()
}

/// 安全护栏：禁止在全局上下文绑定无修饰键的鼠标左键按下/单击/连发，防止锁死界面。
#[must_use]
pub fn is_forbidden_global_left_click(
    sequence: &InputSequence,
    phase: TriggerPhase,
    context: Option<&str>,
) -> bool {
    if context.is_some() {
        return false;
    }
    let Some(first) = sequence.first() else {
        return false;
    };
    sequence.len() == 1
        && first.key == InputKey::Mouse(MouseButton::Left)
        && first.has_no_modifiers()
        && matches!(
            phase,
            TriggerPhase::Press | TriggerPhase::Click | TriggerPhase::PressRepeat
        )
}

/// 安全护栏：判断当前输入和弦在文本编辑上下文中是否应隔离放行给文本输入。
#[must_use]
pub fn should_isolate_for_text_input(
    chord: InputChord,
    ime_preedit_active: bool,
    context_stack: &ShortcutContextStack,
) -> bool {
    if ime_preedit_active {
        return true;
    }
    if context_stack.is_text_input_active() {
        if let InputKey::Char(_) = chord.key {
            return chord.is_plain_or_shift_only();
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_registry_and_overrides_round_trip() {
        let registry = CommandRegistry::with_builtin_defaults();
        let mut overrides = KeymapOverrides::new();
        let copy_id = CommandId::new(builtin_commands::TEXT_COPY);

        let new_seq = InputSequence::from([
            InputChord::character('k').with_ctrl(),
            InputChord::character('c').with_ctrl(),
        ]);
        overrides.set_binding(copy_id.clone(), new_seq.clone(), TriggerPhase::Press, None);

        let bytes = postcard::to_allocvec(&overrides).expect("serialize overrides");
        let decoded: KeymapOverrides = postcard::from_bytes(&bytes).expect("deserialize overrides");
        assert_eq!(decoded, overrides);

        let label = registry.shortcut_label_for(&copy_id, &decoded);
        assert_eq!(label.as_deref(), Some("Ctrl+K, Ctrl+C"));

        overrides.reset_command(&copy_id);
        assert_eq!(
            registry.shortcut_label_for(&copy_id, &overrides).as_deref(),
            Some("Ctrl+C")
        );
    }

    #[test]
    fn graded_conflict_detection_distinguishes_hard_and_coexist() {
        let registry = CommandRegistry::with_builtin_defaults();
        let overrides = KeymapOverrides::new();
        let existing = registry.resolve_effective_bindings(&overrides);

        // 1. 与全局 Toggle Command Palette 同键同阶段 -> Hard 冲突
        let hard = detect_conflicts(
            &CommandId::new("host.custom"),
            &InputSequence::single(InputChord::character('p').with_ctrl().with_shift()),
            TriggerPhase::Press,
            None,
            &existing,
        );
        assert_eq!(hard.len(), 1);
        assert_eq!(hard[0].severity, ConflictSeverity::Hard);

        // 2. 与 Ctrl+K, Ctrl+S 共享前缀 Ctrl+K -> CoexistHint
        let prefix_hint = detect_conflicts(
            &CommandId::new("host.prefix"),
            &InputSequence::single(InputChord::character('k').with_ctrl()),
            TriggerPhase::Press,
            None,
            &existing,
        );
        assert_eq!(prefix_hint.len(), 1);
        assert_eq!(prefix_hint[0].severity, ConflictSeverity::CoexistHint);
    }

    #[test]
    fn context_stack_routes_to_focused_instance_and_protects_text_and_left_click() {
        let mut stack = ShortcutContextStack::new();
        stack.push("Window", Some(1));
        stack.push("Pane", Some(10));
        stack.push("TextInput", Some(42));

        assert_eq!(
            stack.resolve_target_for_context(Some("TextInput")),
            Some(42)
        );
        assert_eq!(stack.resolve_target_for_context(Some("Pane")), Some(10));
        assert_eq!(stack.resolve_target_for_context(None), Some(42));

        assert!(should_isolate_for_text_input(
            InputChord::character('a'),
            false,
            &stack
        ));
        assert!(should_isolate_for_text_input(
            InputChord::character('A').with_shift(),
            false,
            &stack
        ));
        assert!(!should_isolate_for_text_input(
            InputChord::character('c').with_ctrl(),
            false,
            &stack
        ));
        assert!(should_isolate_for_text_input(
            InputChord::character('c').with_ctrl(),
            true,
            &stack
        ));

        assert!(is_forbidden_global_left_click(
            &InputSequence::single(InputChord::mouse(MouseButton::Left)),
            TriggerPhase::Click,
            None
        ));
        assert!(!is_forbidden_global_left_click(
            &InputSequence::single(InputChord::mouse(MouseButton::Left).with_ctrl()),
            TriggerPhase::Click,
            None
        ));
        assert!(!is_forbidden_global_left_click(
            &InputSequence::single(InputChord::mouse(MouseButton::Left)),
            TriggerPhase::Click,
            Some("Canvas")
        ));
    }

    #[test]
    fn tab_search_command_is_registered_with_ctrl_shift_a() {
        let registry = CommandRegistry::with_builtin_defaults();
        let overrides = KeymapOverrides::new();
        let id = CommandId::new(builtin_commands::TAB_SEARCH);
        let meta = registry.get(&id).expect("TAB_SEARCH must be registered");
        assert_eq!(meta.title, "Search Tabs");
        assert_eq!(
            registry.shortcut_label_for(&id, &overrides).as_deref(),
            Some("Ctrl+Shift+A")
        );
    }

    #[test]
    fn tab_close_target_command_defaults_overrides_and_no_conflict_with_tab_close() {
        let registry = CommandRegistry::with_builtin_defaults();
        let mut overrides = KeymapOverrides::new();
        let target_id = CommandId::new(builtin_commands::TAB_CLOSE_TARGET);
        let active_id = CommandId::new(builtin_commands::TAB_CLOSE);

        let meta = registry
            .get(&target_id)
            .expect("TAB_CLOSE_TARGET must be registered");
        assert_eq!(meta.title, "Close Target Tab");
        assert_eq!(meta.group, "Tabs");
        assert_eq!(
            meta.context.as_deref(),
            Some(pointer_target_contexts::TAB_ITEM)
        );

        let eff = registry
            .effective_binding_for(&target_id, &overrides)
            .expect("effective binding must exist");
        assert_eq!(
            eff.sequence,
            Some(InputSequence::single(InputChord::mouse(
                MouseButton::Middle
            )))
        );
        assert_eq!(eff.phase, TriggerPhase::Click);
        assert_ne!(target_id, active_id);

        // 与内置目录（含 TAB_CLOSE）零冲突
        let existing = registry.resolve_effective_bindings(&overrides);
        let conflicts = detect_conflicts(
            &target_id,
            &InputSequence::single(InputChord::mouse(MouseButton::Middle)),
            TriggerPhase::Click,
            Some(pointer_target_contexts::TAB_ITEM),
            &existing,
        );
        assert!(conflicts.is_empty());

        // 改键为 Ctrl+Middle Click
        let rebound = InputChord::mouse(MouseButton::Middle).with_ctrl();
        overrides.set_binding(target_id.clone(), rebound, TriggerPhase::Click, None);
        let mut engine = registry.build_engine(&overrides);
        let ctxs = [pointer_target_contexts::TAB_ITEM];
        // 原裸中键不再触发
        engine.process(
            crate::shortcut::ShortcutInputEvent::Press {
                chord: InputChord::mouse(MouseButton::Middle),
                position: unbound_math::Vec2::ZERO,
                now: 0.0,
            },
            &ctxs,
        );
        let old_up = engine.process(
            crate::shortcut::ShortcutInputEvent::Release {
                chord: InputChord::mouse(MouseButton::Middle),
                position: unbound_math::Vec2::ZERO,
                now: 0.05,
            },
            &ctxs,
        );
        assert!(old_up.is_empty());
        // 改键后的 Ctrl+Middle 触发
        engine.process(
            crate::shortcut::ShortcutInputEvent::Press {
                chord: rebound,
                position: unbound_math::Vec2::ZERO,
                now: 0.1,
            },
            &ctxs,
        );
        let new_up = engine.process(
            crate::shortcut::ShortcutInputEvent::Release {
                chord: rebound,
                position: unbound_math::Vec2::ZERO,
                now: 0.15,
            },
            &ctxs,
        );
        assert_eq!(new_up.len(), 1);
        assert_eq!(new_up[0].action, target_id);
        assert_eq!(new_up[0].phase, TriggerPhase::Click);

        // 解绑后不再触发
        overrides.unbind(target_id.clone());
        assert!(
            registry
                .effective_binding_for(&target_id, &overrides)
                .and_then(|b| b.sequence)
                .is_none()
        );
        let mut unbound_engine = registry.build_engine(&overrides);
        unbound_engine.process(
            crate::shortcut::ShortcutInputEvent::Press {
                chord: InputChord::mouse(MouseButton::Middle),
                position: unbound_math::Vec2::ZERO,
                now: 0.2,
            },
            &ctxs,
        );
        let unbound_up = unbound_engine.process(
            crate::shortcut::ShortcutInputEvent::Release {
                chord: InputChord::mouse(MouseButton::Middle),
                position: unbound_math::Vec2::ZERO,
                now: 0.25,
            },
            &ctxs,
        );
        assert!(unbound_up.is_empty());
    }

    #[test]
    fn pointer_target_context_merges_and_resolves_target_tab_identity() {
        let registry = CommandRegistry::with_builtin_defaults();
        let overrides = KeymapOverrides::new();
        let mut engine = registry.build_engine(&overrides);

        let mut focus_stack = ShortcutContextStack::new();
        focus_stack.push("Window", Some(1));
        focus_stack.push("TabView", Some(10));

        // 1. 无指针目标上下文时，中键点击仅处于 TabView 焦点下不会误触发 TAB_CLOSE_TARGET
        engine.process(
            crate::shortcut::ShortcutInputEvent::Press {
                chord: InputChord::mouse(MouseButton::Middle),
                position: unbound_math::Vec2::ZERO,
                now: 0.0,
            },
            &focus_stack.context_names(),
        );
        let no_target_up = engine.process(
            crate::shortcut::ShortcutInputEvent::Release {
                chord: InputChord::mouse(MouseButton::Middle),
                position: unbound_math::Vec2::ZERO,
                now: 0.05,
            },
            &focus_stack.context_names(),
        );
        assert!(no_target_up.is_empty());

        // 2. 附加指针命中目标上下文（非激活标签 99）后，中键点击精准解析目标为 99
        let pointer_target = PointerTargetContext::tab_item(99);
        let merged = focus_stack.with_pointer_target(Some(&pointer_target));
        let merged_names = merged.context_names();
        engine.process(
            crate::shortcut::ShortcutInputEvent::Press {
                chord: InputChord::mouse(MouseButton::Middle),
                position: unbound_math::Vec2::new(12.0, 8.0),
                now: 0.2,
            },
            &merged_names,
        );
        let target_up = engine.process(
            crate::shortcut::ShortcutInputEvent::Release {
                chord: InputChord::mouse(MouseButton::Middle),
                position: unbound_math::Vec2::new(12.0, 8.0),
                now: 0.25,
            },
            &merged_names,
        );
        assert_eq!(target_up.len(), 1);
        assert_eq!(
            target_up[0].action,
            CommandId::new(builtin_commands::TAB_CLOSE_TARGET)
        );
        assert_eq!(
            merged.resolve_target_for_context(target_up[0].context.as_deref()),
            Some(99)
        );
        assert_eq!(
            focus_stack.resolve_target_with_pointer(
                target_up[0].context.as_deref(),
                Some(&pointer_target),
            ),
            Some(99)
        );

        // 3. Ctrl+W 关闭当前激活标签（10），与指针悬停的非激活标签（99）语义解耦
        let ctrl_w = engine.process(
            crate::shortcut::ShortcutInputEvent::Press {
                chord: InputChord::character('w').with_ctrl(),
                position: unbound_math::Vec2::ZERO,
                now: 0.4,
            },
            &merged_names,
        );
        assert_eq!(ctrl_w.len(), 1);
        assert_eq!(
            ctrl_w[0].action,
            CommandId::new(builtin_commands::TAB_CLOSE)
        );
        assert_eq!(
            focus_stack
                .resolve_target_with_pointer(ctrl_w[0].context.as_deref(), Some(&pointer_target),),
            Some(10)
        );
    }

    #[test]
    fn all_builtin_commands_registered_without_hard_conflicts() {
        let registry = CommandRegistry::with_builtin_defaults();
        let overrides = KeymapOverrides::new();
        let effective = registry.resolve_effective_bindings(&overrides);

        let expected_ids = [
            builtin_commands::TEXT_COPY,
            builtin_commands::TEXT_CUT,
            builtin_commands::TEXT_PASTE,
            builtin_commands::TEXT_SELECT_ALL,
            builtin_commands::TEXT_UNDO,
            builtin_commands::TEXT_REDO,
            builtin_commands::TEXT_SUBMIT,
            builtin_commands::NAV_UP,
            builtin_commands::NAV_DOWN,
            builtin_commands::NAV_LEFT,
            builtin_commands::NAV_RIGHT,
            builtin_commands::NAV_HOME,
            builtin_commands::NAV_END,
            builtin_commands::NAV_PAGE_UP,
            builtin_commands::NAV_PAGE_DOWN,
            builtin_commands::NAV_CONFIRM,
            builtin_commands::NAV_CANCEL,
            builtin_commands::TAB_CLOSE,
            builtin_commands::TAB_CLOSE_TARGET,
            builtin_commands::TAB_DUPLICATE,
            builtin_commands::TAB_REOPEN_CLOSED,
            builtin_commands::TAB_TOGGLE_VERTICAL,
            builtin_commands::TAB_SEARCH,
            builtin_commands::TAB_NEXT,
            builtin_commands::TAB_PREV,
            builtin_commands::TREE_EXPAND,
            builtin_commands::TREE_COLLAPSE,
            builtin_commands::MEDIA_PLAY_PAUSE,
            builtin_commands::MEDIA_SEEK_BACKWARD,
            builtin_commands::MEDIA_SEEK_FORWARD,
            builtin_commands::MEDIA_SEEK_START,
            builtin_commands::MEDIA_SEEK_END,
            builtin_commands::ADDRESS_BAR_FOCUS,
            builtin_commands::ADDRESS_BAR_DELETE_HISTORY,
            builtin_commands::ADDRESS_BAR_NEXT_CANDIDATE,
            builtin_commands::ADDRESS_BAR_PREV_CANDIDATE,
            builtin_commands::FIND_OPEN,
            builtin_commands::FIND_NEXT,
            builtin_commands::FIND_PREV,
            builtin_commands::INLINE_RENAME,
            builtin_commands::PASSWORD_TOGGLE_REVEAL,
            builtin_commands::DROPDOWN_OPEN,
            builtin_commands::DROPDOWN_CLOSE,
            builtin_commands::REORDER_MOVE_UP,
            builtin_commands::REORDER_MOVE_DOWN,
            builtin_commands::REORDER_MOVE_TOP,
            builtin_commands::REORDER_MOVE_BOTTOM,
            builtin_commands::VIEW_ZOOM_IN,
            builtin_commands::VIEW_ZOOM_OUT,
            builtin_commands::VIEW_ZOOM_RESET,
            builtin_commands::DEVTOOLS_TOGGLE,
            builtin_commands::DEVTOOLS_PICK_NODE,
            builtin_commands::DEVTOOLS_CLEAR_CONSOLE,
            builtin_commands::PERF_MONITOR_TOGGLE,
            builtin_commands::EXPLODED_VIEW_TOGGLE,
            builtin_commands::EXPLODED_VIEW_RESET_CAMERA,
            builtin_commands::PALETTE_TOGGLE,
            builtin_commands::SHORTCUT_MANAGER_TOGGLE,
        ];

        assert_eq!(registry.all().len(), expected_ids.len());
        for raw_id in expected_ids {
            let id = CommandId::new(raw_id);
            let meta = registry
                .get(&id)
                .unwrap_or_else(|| panic!("builtin command {raw_id} must be registered"));
            if raw_id == builtin_commands::EXPLODED_VIEW_TOGGLE {
                assert!(
                    meta.default_binding.is_none(),
                    "EXPLODED_VIEW_TOGGLE must have no default binding"
                );
            } else {
                assert!(
                    meta.default_binding.is_some(),
                    "builtin command {raw_id} must have a default binding"
                );
            }
        }

        // 校验全部有出厂默认绑定的命令之间零 Hard 冲突。
        for binding in &effective {
            let Some(seq) = binding.sequence.as_ref() else {
                assert_eq!(
                    binding.command_id.as_str(),
                    builtin_commands::EXPLODED_VIEW_TOGGLE,
                    "only EXPLODED_VIEW_TOGGLE may be unbound by default"
                );
                continue;
            };
            let conflicts = detect_conflicts(
                &binding.command_id,
                seq,
                binding.phase,
                binding.context.as_deref(),
                &effective,
            );
            let hard: Vec<_> = conflicts
                .into_iter()
                .filter(|c| c.severity == ConflictSeverity::Hard)
                .collect();
            assert!(
                hard.is_empty(),
                "builtin command {} has hard conflicts: {:?}",
                binding.command_id,
                hard
            );
        }
    }

    #[test]
    fn builtin_command_groups_split_widget_context_and_desktop_shell_cleanly() {
        let widget_only = CommandRegistry::with_builtin_widget_context();
        let desktop_only =
            CommandRegistry::with_builtin_groups(&[BuiltinCommandGroup::DesktopShell]);
        let full = CommandRegistry::with_builtin_defaults();

        // 1. 控件上下文组全部带显式上下文（零全局常驻抢键），且不包含桌面外壳全局命令。
        assert!(!widget_only.all().is_empty());
        for meta in widget_only.all() {
            assert!(
                meta.context.is_some(),
                "widget-context builtin {} must declare an explicit context",
                meta.id
            );
            assert_eq!(
                CommandRegistry::builtin_group_of(meta.id.as_str()),
                Some(BuiltinCommandGroup::WidgetContext),
                "builtin_group_of mismatch for {}",
                meta.id
            );
        }
        for shell_id in [
            builtin_commands::VIEW_ZOOM_IN,
            builtin_commands::VIEW_ZOOM_OUT,
            builtin_commands::VIEW_ZOOM_RESET,
            builtin_commands::PALETTE_TOGGLE,
            builtin_commands::SHORTCUT_MANAGER_TOGGLE,
            builtin_commands::FIND_OPEN,
            builtin_commands::TAB_CLOSE,
            builtin_commands::ADDRESS_BAR_FOCUS,
            builtin_commands::INLINE_RENAME,
            builtin_commands::DEVTOOLS_TOGGLE,
            builtin_commands::PERF_MONITOR_TOGGLE,
            builtin_commands::EXPLODED_VIEW_TOGGLE,
        ] {
            assert!(
                widget_only.get(&CommandId::new(shell_id)).is_none(),
                "widget-context registry must not include desktop shell command {shell_id}"
            );
        }

        // 2. 桌面外壳全局组与控件上下文组互斥，二者合并严格等于全量默认目录。
        assert!(!desktop_only.all().is_empty());
        for meta in desktop_only.all() {
            assert_eq!(
                CommandRegistry::builtin_group_of(meta.id.as_str()),
                Some(BuiltinCommandGroup::DesktopShell),
                "builtin_group_of mismatch for {}",
                meta.id
            );
            assert!(
                widget_only.get(&meta.id).is_none(),
                "command {} must not belong to both groups",
                meta.id
            );
        }
        assert_eq!(
            widget_only.all().len() + desktop_only.all().len(),
            full.all().len()
        );

        let mut composed = CommandRegistry::new();
        composed.register_builtin_group(BuiltinCommandGroup::WidgetContext);
        composed.register_builtin_group(BuiltinCommandGroup::DesktopShell);
        assert_eq!(composed.all().len(), full.all().len());
        for meta in full.all() {
            assert_eq!(composed.get(&meta.id), Some(meta));
        }
    }

    #[test]
    fn perf_monitor_hotkey_migrated_to_ctrl_shift_o_and_exploded_view_is_unbound_but_rebindable() {
        let registry = CommandRegistry::with_builtin_defaults();
        let overrides = KeymapOverrides::new();
        let effective = registry.resolve_effective_bindings(&overrides);

        // 1. PERF_MONITOR_TOGGLE 默认热键为 Ctrl+Shift+O，不再占用 F9，且无 Hard 冲突。
        let perf_id = CommandId::new(builtin_commands::PERF_MONITOR_TOGGLE);
        let perf_meta = registry
            .get(&perf_id)
            .expect("PERF_MONITOR_TOGGLE must be registered");
        let perf_seq = InputSequence::single(InputChord::character('o').with_ctrl().with_shift());
        assert_eq!(
            perf_meta.default_binding.as_ref().map(|b| &b.sequence),
            Some(&perf_seq)
        );
        let f9_seq = InputSequence::single(InputChord::function(9));
        assert!(
            !effective
                .iter()
                .any(|b| b.sequence.as_ref() == Some(&f9_seq)),
            "no builtin default binding may occupy F9"
        );
        let perf_conflicts =
            detect_conflicts(&perf_id, &perf_seq, TriggerPhase::Press, None, &effective);
        assert!(
            perf_conflicts
                .iter()
                .all(|c| c.severity != ConflictSeverity::Hard),
            "Ctrl+Shift+O must have zero hard conflicts: {perf_conflicts:?}"
        );

        // 2. EXPLODED_VIEW_TOGGLE 默认无快捷键绑定，但保留在命令目录中并支持用户自定义重绑。
        let exploded_id = CommandId::new(builtin_commands::EXPLODED_VIEW_TOGGLE);
        let exploded_meta = registry.get(&exploded_id).expect(
            "EXPLODED_VIEW_TOGGLE must remain registered for command palette / UI triggers",
        );
        assert!(exploded_meta.default_binding.is_none());
        assert!(exploded_meta.secondary_default_bindings.is_empty());

        let ctrl_shift_e =
            InputSequence::single(InputChord::character('e').with_ctrl().with_shift());
        assert!(
            !effective
                .iter()
                .any(|b| b.sequence.as_ref() == Some(&ctrl_shift_e)),
            "Ctrl+Shift+E must no longer be bound by default"
        );

        let mut custom_overrides = KeymapOverrides::new();
        let custom_seq = InputSequence::single(InputChord::function(10).with_alt());
        custom_overrides.set_binding(
            exploded_id.clone(),
            custom_seq.clone(),
            TriggerPhase::Press,
            None,
        );
        let rebound_effective = registry.resolve_effective_bindings(&custom_overrides);
        let rebound_entry = rebound_effective
            .iter()
            .find(|b| b.command_id == exploded_id)
            .expect("rebound EXPLODED_VIEW_TOGGLE must resolve");
        assert_eq!(rebound_entry.sequence.as_ref(), Some(&custom_seq));
        assert!(rebound_entry.overridden);
    }

    #[test]
    fn reserved_focus_key_guardrail_and_conflict_detection() {
        let bare_f6 = InputSequence::single(InputChord::function(6));
        let shift_f6 = InputSequence::single(InputChord::function(6).with_shift());
        let bare_tab = InputSequence::single(InputChord::named("Tab"));
        let shift_tab = InputSequence::single(InputChord::named("Tab").with_shift());

        let full_exemption = FocusKeyExemption {
            captures_tab: true,
            has_escapable_f6_landmark: true,
        };
        let only_capture = FocusKeyExemption {
            captures_tab: true,
            has_escapable_f6_landmark: false,
        };
        let only_landmark = FocusKeyExemption {
            captures_tab: false,
            has_escapable_f6_landmark: true,
        };

        // 裸 F6 / Shift+F6 一律硬阻断（无豁免）。
        for seq in [&bare_f6, &shift_f6] {
            assert_eq!(
                check_reserved_focus_key(seq, None),
                Err(ReservedFocusKeyError::BareF6Forbidden)
            );
            assert_eq!(
                check_reserved_focus_key(seq, Some(full_exemption)),
                Err(ReservedFocusKeyError::BareF6Forbidden)
            );
            assert!(is_forbidden_reserved_focus_key(seq, Some(full_exemption)));
        }

        // 裸 Tab / Shift+Tab 默认硬阻断，仅在完整豁免条件满足时放行。
        for seq in [&bare_tab, &shift_tab] {
            assert_eq!(
                check_reserved_focus_key(seq, None),
                Err(ReservedFocusKeyError::BareTabForbidden)
            );
            assert_eq!(
                check_reserved_focus_key(seq, Some(only_capture)),
                Err(ReservedFocusKeyError::BareTabForbidden)
            );
            assert_eq!(
                check_reserved_focus_key(seq, Some(only_landmark)),
                Err(ReservedFocusKeyError::BareTabForbidden)
            );
            assert_eq!(check_reserved_focus_key(seq, Some(full_exemption)), Ok(()));
            assert!(!is_forbidden_reserved_focus_key(seq, Some(full_exemption)));
        }

        // 带 Ctrl/Alt/Meta 修饰的组合键及多步序列不受保留键护栏限制。
        let allowed_sequences = [
            InputSequence::single(InputChord::named("Tab").with_ctrl()),
            InputSequence::single(InputChord::named("Tab").with_ctrl().with_shift()),
            InputSequence::single(InputChord::named("Tab").with_alt()),
            InputSequence::single(InputChord::function(6).with_ctrl()),
            InputSequence::single(InputChord::function(6).with_meta()),
            InputSequence::from([
                InputChord::character('k').with_ctrl(),
                InputChord::named("Tab"),
            ]),
            InputSequence::from([
                InputChord::character('k').with_ctrl(),
                InputChord::function(6),
            ]),
            InputSequence::from([InputChord::named("Tab"), InputChord::function(6)]),
        ];
        for seq in &allowed_sequences {
            assert_eq!(check_reserved_focus_key(seq, None), Ok(()));
            assert!(!is_forbidden_reserved_focus_key(seq, None));
        }

        // detect_conflicts 将裸 F6/Shift+F6/Tab/Shift+Tab 报告为 Hard 冲突。
        let candidate_id = CommandId::new("custom.reserved_test");
        for seq in [&bare_f6, &shift_f6, &bare_tab, &shift_tab] {
            let conflicts = detect_conflicts(&candidate_id, seq, TriggerPhase::Press, None, &[]);
            assert!(
                conflicts
                    .iter()
                    .any(|c| c.severity == ConflictSeverity::Hard),
                "expected Hard conflict for reserved key sequence {seq:?}"
            );
        }
        assert!(
            detect_conflicts(
                &candidate_id,
                &allowed_sequences[0],
                TriggerPhase::Press,
                None,
                &[],
            )
            .is_empty()
        );
    }
}
