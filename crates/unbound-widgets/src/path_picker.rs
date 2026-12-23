//! 通用路径/文件夹选择输入组件（[`PathPickerDesc`]）与跨平台路径校验辅助函数。
//!
//! 适用于任何需要选择本地文件、保存目标或目录的表单场景（安装目录、导出路径、工作区根目录等）：
//! - 左侧为支持手动编辑的 [`TextInputDesc`]，内置零 I/O 路径有效性校验状态与可本地化错误/提示文案；
//! - 右侧浏览按钮支持按容器宽度在宽形态（文件夹图标 + 本地化浏览文案）与窄形态（`32×32px` 图标按钮 + 悬停提示/无障碍名称）间切换；
//! - 提供零 I/O 纯函数 [`validate_path`]（跨平台路径合法性检查）、[`normalize_path_input`]（粘贴/提交路径规范化）、
//!   [`resolve_path_picker_compact`]（带滞回区间的宽窄态判定）与
//!   [`append_subdir_if_missing`]（选中目录末尾缺省子目录名时自动补全）。

use std::path::Path;

use accesskit::Role;
use unbound_a11y::{A11yAction, A11yActions, A11yNode};
use unbound_gpu::{CLIP_NONE, GpuClipNode};
use unbound_icons::FluentIcon;
use unbound_input::{CursorKind, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::typography::geometry::INPUT_HEIGHT;
use unbound_theme::{CornerRole, Token};

use crate::button::{ButtonDesc, ButtonSize, ButtonVariant};
use crate::icon_renderer::IconDrawCommand;
use crate::input_dropdown::{InputDropdownDensity, InputDropdownDesc, InputDropdownItem};
use crate::primitive::{dashed_line_stroke, surface};
use crate::search_box::{SEARCH_BOX_DEFAULT_HISTORY_CAP, SearchBoxState};
use crate::shell::{WidgetIcon, push_widget_icon_command_with_motion, widget_icon_motion_action};
use crate::switch::CONTROL_LAYER;
use crate::text_input::{TextInputDesc, ValidationState};
use crate::{
    AlignX, AlignY, ControlState, TextCtx, UiWidget, WidgetInputEvent, WidgetOutput,
    WidgetReduceCtx, WidgetReduceOutcome,
};
use unbound_anim::{EnterDelayToken, IconMotionOverride};
use unbound_workspace::{DragEntryKind, DragPayloadSummary, DropAcceptance, GlobalDragState};

/// 紧凑浏览按钮（`...`）的默认宽度（逻辑像素）。
pub const PATH_PICKER_BROWSE_BUTTON_WIDTH: f32 = 32.0;

/// 路径输入框与右侧浏览按钮之间的默认水平间距（逻辑像素）。
pub const PATH_PICKER_GAP: f32 = 6.0;

/// 容器宽度低于该阈值时切换为窄形态（仅图标浏览按钮，逻辑像素）。
pub const PATH_PICKER_COMPACT_BREAKPOINT: f32 = 340.0;

/// 容器宽度达到或超过该阈值时切换为宽形态（图标 + 文案浏览按钮，逻辑像素）。
///
/// 与 [`PATH_PICKER_COMPACT_BREAKPOINT`] 之间形成 `20px` 滞回区间，防止临界宽度震荡。
pub const PATH_PICKER_EXPANDED_BREAKPOINT: f32 = 360.0;

/// 路径选择模式：选择目录、打开文件或保存文件。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PathPickerMode {
    /// 选择文件夹/目录路径。
    #[default]
    Directory,
    /// 选择单个已有文件路径。
    File,
    /// 选择或输入要保存的目标文件路径。
    SaveFile,
}

/// 跨平台路径静态校验错误分类（纯字符串检查，不执行任何磁盘 I/O）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathValidationError {
    /// 路径为空或仅包含空白字符。
    Empty,
    /// 包含控制字符或空字节（`< 0x20`）。
    ControlCharacter,
    /// 包含跨平台非法文件名字符（如 `<`, `>`, `"`, `|`, `?`, `*` 或非法位置 `:`）。
    InvalidCharacter(char),
    /// 路径分段以空格或点号结尾（在 Windows 上不合法）。
    TrailingDotOrSpace,
    /// 路径分段命中 Windows 保留设备名（如 `CON`、`PRN`、`AUX`、`NUL`、`COM1`..`LPT9`）。
    ReservedDeviceName(String),
    /// Windows 盘符路径缺少根分隔符（如 `Z:`、`Z:foo`）。
    IncompleteDrivePath,
    /// UNC 网络路径缺少服务器名或共享名（如 `\\`、`\\server`）。
    IncompleteUncPath,
    /// 当前要求绝对路径，但输入为相对路径或裸字符串（如 `"asdfgh"`、`./rel`）。
    NotAbsolute,
    /// 文件/保存文件模式下路径以路径分隔符（`/` 或 `\`）结尾。
    TrailingSeparatorForFile,
    /// 文件/保存文件模式下扩展名不在 `accept_extensions` 白名单内。
    UnsupportedExtension(Vec<String>),
}

impl PathValidationError {
    /// 返回面向用户的默认英文错误提示文案。
    #[must_use]
    pub fn message(&self) -> String {
        PathPickerLabels::default().format_validation_error(self)
    }
}

/// `PathPicker` 外部拖入拒绝原因分类（零磁盘 I/O，用于错误态视觉与多语言文案格式化）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathPickerDropRejection {
    /// 拖入了多个本地条目（严禁静默截断，明确拒绝多选）。
    MultipleItems,
    /// 目标为目录模式但拖入了非目录项（绝不隐式取父目录）。
    RequiresDirectory,
    /// 目标为文件/保存文件模式但拖入了目录或非常规文件。
    RequiresFile,
    /// 拖入文件的扩展名不在 `accept_extensions` 白名单内。
    UnsupportedExtension(Vec<String>),
    /// 拖入载荷非本地 `CF_HDROP` 路径（如虚拟文件、文本、URL、图片或提权通用导入）。
    NonLocalPayload,
}

/// `PathPicker` 双阶段 Fluent 拖放区视觉态。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum PathPickerDropVisualState {
    /// 常规形态（输入框 + 浏览按钮）。
    #[default]
    Normal,
    /// 阶段 1：窗口级 `DragEnter` 待命接收区（虚线轮廓 + 语义图标 + 摘要与引导文案）。
    Standby,
    /// 阶段 2a：光标悬停命中当前矩形且载荷合法（Accent 高亮激活态）。
    HoverAccept,
    /// 阶段 2b：光标悬停命中当前矩形但载荷不合法（Error 红色拒绝态 + 本地化原因）。
    HoverReject(PathPickerDropRejection),
}

/// 路径选择器的可本地化文案集合（零 I/O，默认英文）。
///
/// 上层应用（如 `unbound-app`）可依据当前区域设置注入对应语言的文案，
/// 同时允许调用方覆盖单个占位符或提示文案。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathPickerLabels {
    /// 目录模式默认占位文本（默认 `"Select a folder..."`）。
    pub placeholder_directory: String,
    /// 打开文件模式默认占位文本（默认 `"Select a file..."`）。
    pub placeholder_file: String,
    /// 保存文件模式默认占位文本（默认 `"Save file as..."`）。
    pub placeholder_save_file: String,
    /// 宽形态浏览按钮文案（默认 `"Browse..."`）。
    pub browse_label: String,
    /// 窄形态图标浏览按钮的悬停提示与无障碍名称（默认 `"Browse..."`）。
    pub browse_tooltip: String,
    /// 校验错误：路径为空（默认 `"Path cannot be empty"`）。
    pub error_empty: String,
    /// 校验错误：包含控制字符（默认 `"Path contains control characters"`）。
    pub error_control_character: String,
    /// 校验错误：包含非法字符，支持 `{ch}` 占位符（默认 `"Path contains invalid character '{ch}'"`）。
    pub error_invalid_character: String,
    /// 校验错误：分段以空格或点号结尾（默认 `"Path segment cannot end with a space or period"`）。
    pub error_trailing_dot_or_space: String,
    /// 校验错误：命中保留设备名，支持 `{name}` 占位符（默认 `"Path contains reserved device name '{name}'"`）。
    pub error_reserved_device_name: String,
    /// 校验错误：Windows 盘符缺少根分隔符（默认 `"Drive path must include a root separator (e.g. C:\\)"`）。
    pub error_incomplete_drive_path: String,
    /// 校验错误：UNC 网络路径缺少服务器或共享名（默认 `"Network path must include server and share name (e.g. \\\\server\\share)"`）。
    pub error_incomplete_unc_path: String,
    /// 校验错误：要求绝对路径但输入为相对路径或裸字符串（默认 `"Please enter a full path (e.g. C:\\folder or /path)"`）。
    pub error_not_absolute: String,
    /// 校验错误：文件模式路径以分隔符结尾（默认 `"File path cannot end with a path separator"`）。
    pub error_trailing_separator_for_file: String,
    /// 校验错误：文件扩展名不在白名单内，支持 `{extensions}` 占位符（默认 `"Unsupported file extension ({extensions})"`）。
    pub error_unsupported_extension: String,
    /// 拖放待命引导：目录模式（默认 `"Drop a folder here"`）。
    pub drop_standby_directory: String,
    /// 拖放待命引导：文件模式（默认 `"Drop a file here"`）。
    pub drop_standby_file: String,
    /// 拖放待命引导：保存文件模式（默认 `"Drop a file here"`）。
    pub drop_standby_save_file: String,
    /// 拖放悬停激活提示：目录模式（默认 `"Release to fill folder path"`）。
    pub drop_release_directory: String,
    /// 拖放悬停激活提示：文件模式（默认 `"Release to fill file path"`）。
    pub drop_release_file: String,
    /// 拖放悬停激活提示：保存文件模式（默认 `"Release to fill target path"`）。
    pub drop_release_save_file: String,
    /// 拖放拒绝原因：目录模式多选（默认 `"Only a single folder is supported"`）。
    pub drop_reject_multiple_directory: String,
    /// 拖放拒绝原因：文件模式多选（默认 `"Only a single file is supported"`）。
    pub drop_reject_multiple_file: String,
    /// 拖放拒绝原因：需要文件夹（默认 `"Please drop a folder"`）。
    pub drop_reject_requires_directory: String,
    /// 拖放拒绝原因：需要文件（默认 `"Please drop a file"`）。
    pub drop_reject_requires_file: String,
    /// 拖放拒绝原因：不支持的扩展名，支持 `{extensions}` 占位符（默认 `"Unsupported file type ({extensions})"`）。
    pub drop_reject_unsupported_extension: String,
    /// 拖放拒绝原因：不支持虚拟文件或非本地路径（默认 `"Only local files or folders are supported"`）。
    pub drop_reject_non_local: String,
    /// 历史下拉单条移除按钮无障碍文案（默认 `"Remove from history"`）。
    pub history_remove_item: String,
    /// 历史下拉底部清空全部按钮文案（默认 `"Clear all"`）。
    pub history_clear_all: String,
    /// 历史删除/清空后的撤销按钮文案（默认 `"Undo"`）。
    pub history_undo: String,
    /// 删除单条历史记录后的撤销提示文案（默认 `"Removed 1 history item"`）。
    pub history_removed_notice: String,
    /// 清空全部历史记录后的撤销提示文案（默认 `"History cleared"`）。
    pub history_cleared_notice: String,
}

impl Default for PathPickerLabels {
    fn default() -> Self {
        Self {
            placeholder_directory: "Select a folder...".to_owned(),
            placeholder_file: "Select a file...".to_owned(),
            placeholder_save_file: "Save file as...".to_owned(),
            browse_label: "Browse...".to_owned(),
            browse_tooltip: "Browse...".to_owned(),
            error_empty: "Path cannot be empty".to_owned(),
            error_control_character: "Path contains control characters".to_owned(),
            error_invalid_character: "Path contains invalid character '{ch}'".to_owned(),
            error_trailing_dot_or_space: "Path segment cannot end with a space or period"
                .to_owned(),
            error_reserved_device_name: "Path contains reserved device name '{name}'".to_owned(),
            error_incomplete_drive_path: "Drive path must include a root separator (e.g. C:\\)"
                .to_owned(),
            error_incomplete_unc_path:
                "Network path must include server and share name (e.g. \\\\server\\share)"
                    .to_owned(),
            error_not_absolute: "Please enter a full path (e.g. C:\\folder or /path)".to_owned(),
            error_trailing_separator_for_file: "File path cannot end with a path separator"
                .to_owned(),
            error_unsupported_extension: "Unsupported file extension ({extensions})".to_owned(),
            drop_standby_directory: "Drop a folder here".to_owned(),
            drop_standby_file: "Drop a file here".to_owned(),
            drop_standby_save_file: "Drop a file here".to_owned(),
            drop_release_directory: "Release to fill folder path".to_owned(),
            drop_release_file: "Release to fill file path".to_owned(),
            drop_release_save_file: "Release to fill target path".to_owned(),
            drop_reject_multiple_directory: "Only a single folder is supported".to_owned(),
            drop_reject_multiple_file: "Only a single file is supported".to_owned(),
            drop_reject_requires_directory: "Please drop a folder".to_owned(),
            drop_reject_requires_file: "Please drop a file".to_owned(),
            drop_reject_unsupported_extension: "Unsupported file type ({extensions})".to_owned(),
            drop_reject_non_local: "Only local files or folders are supported".to_owned(),
            history_remove_item: "Remove from history".to_owned(),
            history_clear_all: "Clear all".to_owned(),
            history_undo: "Undo".to_owned(),
            history_removed_notice: "Removed 1 history item".to_owned(),
            history_cleared_notice: "History cleared".to_owned(),
        }
    }
}

impl PathPickerLabels {
    /// 返回指定 [`PathPickerMode`] 对应的默认占位文本。
    #[must_use]
    pub fn default_placeholder(&self, mode: PathPickerMode) -> &str {
        match mode {
            PathPickerMode::Directory => &self.placeholder_directory,
            PathPickerMode::File => &self.placeholder_file,
            PathPickerMode::SaveFile => &self.placeholder_save_file,
        }
    }

    /// 将静态路径校验错误格式化为本地化提示文案（零磁盘 I/O）。
    #[must_use]
    pub fn format_validation_error(&self, error: &PathValidationError) -> String {
        match error {
            PathValidationError::Empty => self.error_empty.clone(),
            PathValidationError::ControlCharacter => self.error_control_character.clone(),
            PathValidationError::InvalidCharacter(ch) => self.fmt_error_invalid_character(*ch),
            PathValidationError::TrailingDotOrSpace => self.error_trailing_dot_or_space.clone(),
            PathValidationError::ReservedDeviceName(name) => {
                self.fmt_error_reserved_device_name(name)
            }
            PathValidationError::IncompleteDrivePath => self.error_incomplete_drive_path.clone(),
            PathValidationError::IncompleteUncPath => self.error_incomplete_unc_path.clone(),
            PathValidationError::NotAbsolute => self.error_not_absolute.clone(),
            PathValidationError::TrailingSeparatorForFile => {
                self.error_trailing_separator_for_file.clone()
            }
            PathValidationError::UnsupportedExtension(exts) => {
                let formatted = format_extension_list(exts);
                self.fmt_error_unsupported_extension(&formatted)
            }
        }
    }

    /// 返回指定 [`PathPickerMode`] 在窗口级 `DragEnter` 待命态下的本地化引导文案。
    #[must_use]
    pub fn drop_standby_hint(&self, mode: PathPickerMode) -> &str {
        match mode {
            PathPickerMode::Directory => &self.drop_standby_directory,
            PathPickerMode::File => &self.drop_standby_file,
            PathPickerMode::SaveFile => &self.drop_standby_save_file,
        }
    }

    /// 返回指定 [`PathPickerMode`] 在悬停激活态下的本地化松开填入文案。
    #[must_use]
    pub fn drop_release_hint(&self, mode: PathPickerMode) -> &str {
        match mode {
            PathPickerMode::Directory => &self.drop_release_directory,
            PathPickerMode::File => &self.drop_release_file,
            PathPickerMode::SaveFile => &self.drop_release_save_file,
        }
    }

    /// 将外部拖入拒绝原因格式化为本地化提示文案。
    #[must_use]
    pub fn format_drop_rejection(
        &self,
        mode: PathPickerMode,
        rejection: &PathPickerDropRejection,
    ) -> String {
        match rejection {
            PathPickerDropRejection::MultipleItems => match mode {
                PathPickerMode::Directory => self.drop_reject_multiple_directory.clone(),
                PathPickerMode::File | PathPickerMode::SaveFile => {
                    self.drop_reject_multiple_file.clone()
                }
            },
            PathPickerDropRejection::RequiresDirectory => {
                self.drop_reject_requires_directory.clone()
            }
            PathPickerDropRejection::RequiresFile => self.drop_reject_requires_file.clone(),
            PathPickerDropRejection::UnsupportedExtension(exts) => {
                let formatted = format_extension_list(exts);
                self.fmt_drop_reject_unsupported_extension(&formatted)
            }
            PathPickerDropRejection::NonLocalPayload => self.drop_reject_non_local.clone(),
        }
    }

    /// 判断给定占位符文本是否等于本文案集合中任意模式的默认占位符。
    fn matches_any_default_placeholder(&self, text: &str) -> bool {
        text.is_empty()
            || text == self.placeholder_directory
            || text == self.placeholder_file
            || text == self.placeholder_save_file
    }
}

/// 路径校验状态快照，便于表单层直接映射到视觉校验态与提示文本。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathValidationStatus {
    /// 路径格式有效。
    Valid,
    /// 路径为空（常用于区分初始未填与格式错误）。
    Empty,
    /// 路径格式不合法。
    Invalid(PathValidationError),
}

impl PathValidationStatus {
    /// 当前路径是否有效。
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        matches!(self, Self::Valid)
    }

    /// 映射为 [`TextInputDesc`] 使用的 [`ValidationState`]。
    #[must_use]
    pub const fn validation_state(&self) -> ValidationState {
        match self {
            Self::Valid => ValidationState::None,
            Self::Empty | Self::Invalid(_) => ValidationState::Error,
        }
    }

    /// 返回当前校验错误文案（默认英文）；有效时返回 `None`。
    #[must_use]
    pub fn error_message(&self) -> Option<String> {
        self.error_message_with_labels(&PathPickerLabels::default())
    }

    /// 使用指定 [`PathPickerLabels`] 返回本地化校验错误文案；有效时返回 `None`。
    #[must_use]
    pub fn error_message_with_labels(&self, labels: &PathPickerLabels) -> Option<String> {
        match self {
            Self::Valid => None,
            Self::Empty => Some(labels.format_validation_error(&PathValidationError::Empty)),
            Self::Invalid(err) => Some(labels.format_validation_error(err)),
        }
    }
}

/// 判断分段名是否为 Windows 保留设备名（不区分大小写，兼容带扩展名形式如 `CON.txt`）。
fn is_windows_reserved_device_name(segment: &str) -> bool {
    let stem = segment.split('.').next().unwrap_or(segment);
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// 判断路径是否带有 Windows 盘符前缀（如 `C:`、`D:\`、`c:/`）。
fn has_windows_drive_prefix(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// 静态路径校验规则配置（零磁盘 I/O）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PathValidationOptions<'a> {
    /// 目标选择模式（`File` / `SaveFile` 会拒绝末尾路径分隔符并校验 `accept_extensions`）。
    pub mode: PathPickerMode,
    /// 是否要求绝对路径前缀（`X:\`、`X:/`、`/`、`~/` 或 `\\server\share`，默认 `true`）。
    pub require_absolute: bool,
    /// 允许的文件扩展名白名单（归一化小写无前导点，空切片表示不限）。
    pub accept_extensions: &'a [String],
}

impl Default for PathValidationOptions<'static> {
    fn default() -> Self {
        Self {
            mode: PathPickerMode::Directory,
            require_absolute: true,
            accept_extensions: &[],
        }
    }
}

impl PathValidationOptions<'static> {
    /// 构造仅执行通用语法与结构校验（不强制绝对路径、不限扩展名）的配置。
    #[must_use]
    pub const fn syntax_only() -> Self {
        Self {
            mode: PathPickerMode::Directory,
            require_absolute: false,
            accept_extensions: &[],
        }
    }
}

/// 判断已去除首尾空白的路径是否具备合法绝对路径前缀（`X:\`、`X:/`、`/`、`~/`、`~\` 或 `\\server\share`）。
fn has_absolute_path_structure(trimmed: &str) -> bool {
    (has_windows_drive_prefix(trimmed) && matches!(trimmed.as_bytes().get(2), Some(b'\\' | b'/')))
        || trimmed.starts_with(r"\\")
        || trimmed.starts_with('/')
        || trimmed.starts_with("~/")
        || trimmed.starts_with(r"~\")
}

/// 跨平台静态路径合法性校验（零磁盘 I/O，按 [`PathValidationOptions`] 执行模式与结构规则）。
///
/// 校验规则涵盖：
/// 1. 拒绝空路径与纯空白路径；
/// 2. 拒绝 ASCII 控制字符与 NUL 字节（`< 0x20`）；
/// 3. 拒绝跨平台非法字符（`<`, `>`, `"`, `|`, `?`, `*`）以及非盘符位置的冒号 `:`；
/// 4. 拒绝不完整 Windows 盘符（如 `Z:`、`Z:foo` 缺少根分隔符）与不完整 UNC（如 `\\`、`\\server` 缺少共享名）；
/// 5. 开启 `require_absolute` 时要求绝对路径前缀（`X:\`、`X:/`、`/`、`~/`、`\\server\share`）；
/// 6. 拒绝分段末尾带空格或点号（保留 `.` 与 `..` 相对导航分段）与 Windows 保留设备名；
/// 7. `File` / `SaveFile` 模式拒绝末尾路径分隔符（`/`、`\`）并校验 `accept_extensions` 白名单。
pub fn validate_path_with_options(
    path: &str,
    options: &PathValidationOptions<'_>,
) -> Result<(), PathValidationError> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err(PathValidationError::Empty);
    }

    let has_drive = has_windows_drive_prefix(trimmed);
    let rest = if has_drive {
        trimmed.get(2..).unwrap_or(trimmed)
    } else {
        trimmed
    };

    for ch in rest.chars() {
        if (ch as u32) < 0x20 {
            return Err(PathValidationError::ControlCharacter);
        }
        if matches!(ch, '<' | '>' | '"' | '|' | '?' | '*' | ':') {
            return Err(PathValidationError::InvalidCharacter(ch));
        }
    }

    if has_drive && !matches!(trimmed.as_bytes().get(2), Some(b'\\' | b'/')) {
        return Err(PathValidationError::IncompleteDrivePath);
    }

    if let Some(unc_rest) = trimmed.strip_prefix(r"\\") {
        let mut parts = unc_rest.split(['\\', '/']);
        let server = parts.next().unwrap_or("");
        let share = parts.next().unwrap_or("");
        if server.is_empty() || share.is_empty() {
            return Err(PathValidationError::IncompleteUncPath);
        }
    }

    if options.require_absolute && !has_absolute_path_structure(trimmed) {
        return Err(PathValidationError::NotAbsolute);
    }

    for segment in rest.split(['/', '\\']) {
        if segment.is_empty() || segment == "." || segment == ".." {
            continue;
        }
        if segment.ends_with(' ') || segment.ends_with('.') {
            return Err(PathValidationError::TrailingDotOrSpace);
        }
        if is_windows_reserved_device_name(segment) {
            let stem = segment.split('.').next().unwrap_or(segment);
            return Err(PathValidationError::ReservedDeviceName(
                stem.to_ascii_uppercase(),
            ));
        }
    }

    if matches!(
        options.mode,
        PathPickerMode::File | PathPickerMode::SaveFile
    ) {
        if trimmed.ends_with('/') || trimmed.ends_with('\\') {
            return Err(PathValidationError::TrailingSeparatorForFile);
        }
        if !options.accept_extensions.is_empty()
            && !path_matches_accept_extensions(Path::new(trimmed), options.accept_extensions)
        {
            return Err(PathValidationError::UnsupportedExtension(
                options.accept_extensions.to_vec(),
            ));
        }
    }

    Ok(())
}

/// 跨平台静态路径合法性校验（零磁盘 I/O，通用语法与不完整盘符/UNC 校验）。
pub fn validate_path(path: &str) -> Result<(), PathValidationError> {
    validate_path_with_options(path, &PathValidationOptions::syntax_only())
}

/// 结合 [`PathValidationOptions`] 校验路径并返回结构化 [`PathValidationStatus`]。
#[must_use]
pub fn evaluate_path_status_with_options(
    path: &str,
    options: &PathValidationOptions<'_>,
) -> PathValidationStatus {
    match validate_path_with_options(path, options) {
        Ok(()) => PathValidationStatus::Valid,
        Err(PathValidationError::Empty) => PathValidationStatus::Empty,
        Err(err) => PathValidationStatus::Invalid(err),
    }
}

/// 校验路径并返回结构化 [`PathValidationStatus`]。
#[must_use]
pub fn evaluate_path_status(path: &str) -> PathValidationStatus {
    evaluate_path_status_with_options(path, &PathValidationOptions::syntax_only())
}

/// 规范化粘贴或提交的路径文本（零磁盘 I/O）。
///
/// 移除 `\r` 与 `\n`，剥离首尾空白以及成对的首尾双引号（`"..."`）或单引号（`'...'`），
/// 兼容 Windows「复制文件地址」与 Shell 引用路径格式，同时完整保留路径内部空格与合法字符（如 `O'Brien`）。
/// 不成对的单/双引号会原样保留，交由 [`validate_path`] 报错，避免误改用户输入。
#[must_use]
pub fn normalize_path_input(raw: &str) -> String {
    let cleaned = if raw.contains(['\r', '\n']) {
        raw.replace(['\r', '\n'], "")
    } else {
        raw.to_owned()
    };
    let trimmed = cleaned.trim();
    let unquoted = if trimmed.len() >= 2
        && ((trimmed.starts_with('"') && trimmed.ends_with('"'))
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'')))
    {
        trimmed.get(1..trimmed.len() - 1).unwrap_or(trimmed)
    } else {
        trimmed
    };
    unquoted.trim().to_owned()
}

/// 按容器实测宽度与上一帧状态计算是否应采用窄形态（带 `20px` 滞回区间）。
///
/// - `container_width < PATH_PICKER_COMPACT_BREAKPOINT`（`340px`）：返回 `true`（窄形态）；
/// - `container_width >= PATH_PICKER_EXPANDED_BREAKPOINT`（`360px`）：返回 `false`（宽形态）；
/// - 处于 `340px..360px` 滞回区间或宽度未测量（`<= 0` / 非有限数）时保持 `was_compact`。
#[must_use]
pub fn resolve_path_picker_compact(container_width: f32, was_compact: bool) -> bool {
    if !container_width.is_finite() || container_width <= 0.0 {
        return was_compact;
    }
    if container_width < PATH_PICKER_COMPACT_BREAKPOINT {
        true
    } else if container_width >= PATH_PICKER_EXPANDED_BREAKPOINT {
        false
    } else {
        was_compact
    }
}

/// 若 `selected_dir` 末尾目录名不是 `subdir_name`（不区分大小写），则自动追加子目录名。
///
/// 典型场景：用户在目录选择对话框中选中 `C:\Program Files` 后，自动补全为
/// `C:\Program Files\MyApp`；若用户直接选中了 `C:\Program Files\MyApp`（或末尾带斜杠），
/// 则保持原样不重复追加。分隔符优先沿用输入路径风格（含 `\` 或 Windows 盘符时用 `\`，
/// 否则使用 `/`）。
#[must_use]
pub fn append_subdir_if_missing(selected_dir: &str, subdir_name: &str) -> String {
    let dir = selected_dir.trim();
    let subdir = subdir_name.trim().trim_matches(['/', '\\']);
    if dir.is_empty() {
        return String::new();
    }
    if subdir.is_empty() {
        return dir.to_owned();
    }

    let sep = if dir.contains('\\') || has_windows_drive_prefix(dir) {
        '\\'
    } else {
        '/'
    };

    // 保留根路径特征（如 `/` 或 `C:\`），同时去掉其余路径尾部的多余分隔符。
    let trimmed_end = dir.trim_end_matches(['/', '\\']);
    if trimmed_end.is_empty() {
        return format!("{sep}{subdir}");
    }
    if has_windows_drive_prefix(trimmed_end) && trimmed_end.len() == 2 {
        return format!("{trimmed_end}{sep}{subdir}");
    }

    let last_segment = trimmed_end
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(trimmed_end);
    if last_segment.eq_ignore_ascii_case(subdir) {
        return trimmed_end.to_owned();
    }

    format!("{trimmed_end}{sep}{subdir}")
}

/// 通用路径/文件夹选择输入组件描述符。
///
/// 组合了可手动编辑的路径 [`TextInputDesc`]、内置路径校验提示文案与自适应浏览按钮。
/// 宿主可通过 `ViewBuilder::path_picker` / `path_picker_bound` / `path_picker_action` 直接声明。
#[derive(Clone, Debug, PartialEq)]
pub struct PathPickerDesc {
    /// 组件矩形（在 Taffy 声明式布局中可保持 `Rect::ZERO`）。
    pub rect: Rect,
    /// 当前路径文本值。
    pub value: String,
    /// 路径为空时显示的占位提示文本。
    pub placeholder: String,
    /// 选择模式（目录、打开文件或保存文件）。
    pub mode: PathPickerMode,
    /// 是否禁用整个路径选择器。
    pub disabled: bool,
    /// 是否禁止手动键盘输入（仍允许通过浏览按钮更新）。
    pub read_only: bool,
    /// 是否启用内置跨平台路径有效性自动校验（默认 `true`）。
    pub auto_validate: bool,
    /// 是否允许空路径通过静态校验（默认 `false`，适用于可选路径字段）。
    pub allow_empty: bool,
    /// 是否要求输入具备绝对路径结构前缀（默认 `true`，拦截 `"asdfgh"` 等裸乱码；可通过 `.with_allow_relative(true)` 放行相对路径）。
    pub require_absolute: bool,
    /// 是否始终为底部辅助/校验文案保留单行占位高度（默认 `false`）。
    pub reserve_helper_height: bool,
    /// 外部显式指定的校验视觉态（为 [`ValidationState::None`] 且开启 `auto_validate` 时自动推导）。
    pub validation: ValidationState,
    /// 外部显式指定的错误提示文本（优先级高于内置校验错误文案）。
    pub error_text: Option<String>,
    /// 路径合法时展示的可选辅助说明文本。
    pub helper_text: Option<String>,
    /// 浏览按钮的无障碍名称与悬停提示文案（默认 `"Browse..."`）。
    pub browse_tooltip: String,
    /// 右侧紧凑 `...` 浏览按钮的宽度（逻辑像素，默认 `32.0`）。
    pub browse_button_width: f32,
    /// 输入框与浏览按钮之间的间距（逻辑像素，默认 `6.0`）。
    pub gap: f32,
    /// 圆角半径（逻辑像素，默认 `4.0`）。
    pub radius: f32,
    /// 绘制深度键。
    pub z: u16,
    /// 本地化文案集合（默认英文）。
    pub labels: PathPickerLabels,
    /// 可选简介摘要文案（在拖放待命态宽宽度下与框架引导文案拼接展示）。
    pub description: Option<String>,
    /// 允许拖入的文件扩展名白名单（归一化小写无前导点；为空表示不限扩展名，仅对文件模式生效）。
    pub accept_extensions: Vec<String>,
    /// 是否启用外部拖放接收与双阶段变形（默认 `true`；禁用或只读态下始终不生效）。
    pub drop_enabled: bool,
    /// 纯内存路径补全候选列表（零磁盘 I/O，可由 `unbound-app` 异步补全器或调用方注入）。
    pub completion_suggestions: Vec<String>,
    /// 可选内联幽灵补全提示（优先于 `completion_suggestions` 首项）。
    pub completion_hint: Option<String>,
    /// 外部注入的历史路径列表（零磁盘 I/O；默认空时使用纯内存 MRU 历史）。
    pub history_paths: Vec<String>,
    /// 是否在提交或对话框回填时记录至纯内存 MRU 历史（默认 `true`）。
    pub record_history: bool,
    /// 纯内存 MRU 历史最大保留条数（默认 [`SEARCH_BOX_DEFAULT_HISTORY_CAP`]）。
    pub max_history_entries: usize,
}

impl Default for PathPickerDesc {
    fn default() -> Self {
        Self::new("")
    }
}

impl PathPickerDesc {
    /// 以默认目录选择模式构造路径选择器描述符。
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        let labels = PathPickerLabels::default();
        Self {
            rect: Rect::ZERO,
            value: value.into(),
            placeholder: labels.placeholder_directory.clone(),
            mode: PathPickerMode::Directory,
            disabled: false,
            read_only: false,
            auto_validate: true,
            allow_empty: false,
            require_absolute: true,
            reserve_helper_height: false,
            validation: ValidationState::None,
            error_text: None,
            helper_text: None,
            browse_tooltip: labels.browse_tooltip.clone(),
            browse_button_width: PATH_PICKER_BROWSE_BUTTON_WIDTH,
            gap: PATH_PICKER_GAP,
            radius: CornerRole::Control.base_radius(),
            z: 700,
            labels,
            description: None,
            accept_extensions: Vec::new(),
            drop_enabled: true,
            completion_suggestions: Vec::new(),
            completion_hint: None,
            history_paths: Vec::new(),
            record_history: true,
            max_history_entries: SEARCH_BOX_DEFAULT_HISTORY_CAP,
        }
    }

    /// 构造目录选择器快捷预设。
    #[must_use]
    pub fn directory(value: impl Into<String>) -> Self {
        Self::new(value)
            .with_mode(PathPickerMode::Directory)
            .with_placeholder("Select a folder...")
    }

    /// 构造打开文件选择器快捷预设。
    #[must_use]
    pub fn file(value: impl Into<String>) -> Self {
        Self::new(value)
            .with_mode(PathPickerMode::File)
            .with_placeholder("Select a file...")
    }

    /// 构造保存文件选择器快捷预设。
    #[must_use]
    pub fn save_file(value: impl Into<String>) -> Self {
        Self::new(value)
            .with_mode(PathPickerMode::SaveFile)
            .with_placeholder("Save file as...")
    }

    /// 设置显式布局矩形。
    #[must_use]
    pub const fn with_rect(mut self, rect: Rect) -> Self {
        self.rect = rect;
        self
    }

    /// 设置占位提示文本。
    #[must_use]
    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// 设置路径选择模式（目录、打开文件或保存文件）。
    #[must_use]
    pub const fn with_mode(mut self, mode: PathPickerMode) -> Self {
        self.mode = mode;
        self
    }

    /// 设置是否禁用组件。
    #[must_use]
    pub const fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 设置输入框是否只读。
    #[must_use]
    pub const fn with_read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }

    /// 开关内置跨平台路径有效性自动校验。
    #[must_use]
    pub const fn with_auto_validate(mut self, enabled: bool) -> Self {
        self.auto_validate = enabled;
        self
    }

    /// 设置是否允许空路径通过静态校验（默认 `false`）。
    #[must_use]
    pub const fn with_allow_empty(mut self, allow_empty: bool) -> Self {
        self.allow_empty = allow_empty;
        self
    }

    /// 设置是否显式放行相对路径（默认 `false`，即默认要求绝对路径结构以拦截裸乱码字符串）。
    #[must_use]
    pub const fn with_allow_relative(mut self, allow_relative: bool) -> Self {
        self.require_absolute = !allow_relative;
        self
    }

    /// 设置是否要求绝对路径结构（默认 `true`）。
    #[must_use]
    pub const fn with_require_absolute(mut self, require_absolute: bool) -> Self {
        self.require_absolute = require_absolute;
        self
    }

    /// 设置是否始终保留底部辅助/校验文案单行占位高度（默认 `false`）。
    #[must_use]
    pub const fn with_reserve_helper_height(mut self, reserve: bool) -> Self {
        self.reserve_helper_height = reserve;
        self
    }

    /// 显式覆盖校验视觉态。
    #[must_use]
    pub const fn with_validation(mut self, validation: ValidationState) -> Self {
        self.validation = validation;
        self
    }

    /// 显式设置错误提示文案（同时在 `validation` 为 `None` 时自动切换到错误视觉态）。
    #[must_use]
    pub fn with_error_text(mut self, error: impl Into<String>) -> Self {
        let text = error.into();
        if text.is_empty() {
            self.error_text = None;
        } else {
            self.error_text = Some(text);
            if self.validation == ValidationState::None {
                self.validation = ValidationState::Error;
            }
        }
        self
    }

    /// 设置路径有效时展示的辅助说明文本。
    #[must_use]
    pub fn with_helper_text(mut self, helper: impl Into<String>) -> Self {
        let text = helper.into();
        self.helper_text = (!text.is_empty()).then_some(text);
        self
    }

    /// 设置浏览按钮的无障碍名称与提示文案。
    #[must_use]
    pub fn with_browse_tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.browse_tooltip = tooltip.into();
        self
    }

    /// 注入本地化文案集合。
    ///
    /// 若 `placeholder` 或 `browse_tooltip` 仍保持旧文案集合的默认值（或为空），
    /// 会同步切换为新文案集合中的对应值；调用方显式覆写的自定义文案会原样保留。
    #[must_use]
    pub fn with_labels(mut self, labels: PathPickerLabels) -> Self {
        if self
            .labels
            .matches_any_default_placeholder(&self.placeholder)
        {
            self.placeholder = labels.default_placeholder(self.mode).to_owned();
        }
        if self.browse_tooltip.is_empty() || self.browse_tooltip == self.labels.browse_tooltip {
            self.browse_tooltip = labels.browse_tooltip.clone();
        }
        self.labels = labels;
        self
    }

    /// 按指定 [`crate::Locale`] 注入内置本地化文案集合。
    #[must_use]
    pub fn with_locale(self, locale: crate::Locale) -> Self {
        self.with_labels(PathPickerLabels::for_locale(locale))
    }

    /// 判断当前描述符是否已注入非默认的自定义 [`PathPickerLabels`]。
    #[must_use]
    pub fn has_custom_labels(&self) -> bool {
        self.labels != PathPickerLabels::default()
    }

    /// 自定义右侧紧凑 `...` 浏览按钮宽度（最小钳制至 `24.0`）。
    #[must_use]
    pub fn with_browse_button_width(mut self, width: f32) -> Self {
        self.browse_button_width = width.max(24.0);
        self
    }

    /// 自定义输入框与浏览按钮之间的间距。
    #[must_use]
    pub fn with_gap(mut self, gap: f32) -> Self {
        self.gap = gap.max(0.0);
        self
    }

    /// 自定义圆角半径。
    #[must_use]
    pub fn with_radius(mut self, radius: f32) -> Self {
        self.radius = radius.max(0.0);
        self
    }

    /// 自定义绘制深度键。
    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    /// 设置可选简介摘要文案（空串视为清除）。
    #[must_use]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        let text = description.into();
        let trimmed = text.trim();
        self.description = (!trimmed.is_empty()).then(|| trimmed.to_owned());
        self
    }

    /// 设置允许拖入的文件扩展名白名单（自动去除前导 `.`、空白并转小写，空列表表示不限）。
    #[must_use]
    pub fn with_accept_extensions<I, S>(mut self, extensions: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.accept_extensions = normalize_accept_extensions(extensions);
        self
    }

    /// 控制是否启用外部拖放接收与双阶段 Fluent 变形（默认 `true`）。
    #[must_use]
    pub const fn with_drop_enabled(mut self, enabled: bool) -> Self {
        self.drop_enabled = enabled;
        self
    }

    /// [`Self::with_drop_enabled`] 的语义别名（对应 ADR-0095 `accept_drop` 契约）。
    #[must_use]
    pub const fn with_accept_drop(self, enabled: bool) -> Self {
        self.with_drop_enabled(enabled)
    }

    /// [`Self::with_description`] 的语义别名（对应 ADR-0095 `drop_description` 契约）。
    #[must_use]
    pub fn with_drop_description(self, description: impl Into<String>) -> Self {
        self.with_description(description)
    }

    /// 当前控件是否允许参与外部拖放变形与投放接收（必须启用拖放、非禁用且非只读）。
    #[must_use]
    pub const fn accepts_external_drop(&self) -> bool {
        self.drop_enabled && !self.disabled && !self.read_only
    }

    /// 判断本地路径的文件扩展名是否命中当前白名单（白名单为空时始终返回 `true`）。
    #[must_use]
    pub fn matches_extension(&self, path: &Path) -> bool {
        path_matches_accept_extensions(path, &self.accept_extensions)
    }

    /// 基于统一只读 [`DragPayloadSummary`] 判定当前 `PathPicker` 对拖拽载荷的语义兼容性（零磁盘 I/O）。
    ///
    /// - `Compatible`：明确满足单选、本地路径、目录/文件类型与扩展名白名单约束；
    /// - `Optimistic`：OS 外部异步探盘尚未完成（`probe_pending == true`），阶段 1 先行亮起引导态；
    /// - `Incompatible(reason)`：已知不兼容（多选、非本地载荷、类型不符、扩展名不符或控件禁放），
    ///   阶段 1 保持静默，仅光标悬停其上时再显式展示拒绝原因。
    #[must_use]
    pub fn evaluate_drag_acceptance(&self, summary: &DragPayloadSummary) -> DropAcceptance {
        if !self.accepts_external_drop() {
            return DropAcceptance::Incompatible("Drop is disabled".to_owned());
        }
        match evaluate_path_picker_payload_compatibility(
            self.mode,
            &self.accept_extensions,
            summary,
        ) {
            PathPickerPayloadCompatibility::Optimistic(_) => DropAcceptance::Optimistic,
            PathPickerPayloadCompatibility::Compatible(_) => DropAcceptance::Compatible,
            PathPickerPayloadCompatibility::Incompatible(rejection) => {
                DropAcceptance::Incompatible(
                    self.labels.format_drop_rejection(self.mode, &rejection),
                )
            }
        }
    }

    /// 基于全局拖拽状态快照解析当前 `PathPicker` 应呈现的双阶段拖放视觉态（零磁盘 I/O）。
    ///
    /// - 仅在 `ActiveDragKind::DataDrag`（含 `DragGuardPhase::Arming` 起拖即亮）且未被模态阻断时响应；
    /// - 阶段 1：`Compatible` / `Optimistic` 切换至 [`PathPickerDropVisualState::Standby`]，
    ///   已知不兼容保持静默 [`PathPickerDropVisualState::Normal`]；
    /// - 阶段 2（光标悬停命中）：兼容/乐观切换 [`PathPickerDropVisualState::HoverAccept`]，
    ///   不兼容切换 [`PathPickerDropVisualState::HoverReject`] 明确告知拒绝原因；
    /// - 非 `DataDrag`（标签/窗口/分屏/框选/重排）绝对静默。
    #[must_use]
    pub fn resolve_drop_visual_state(
        &self,
        global_drag: &GlobalDragState,
        is_hovered_target: bool,
        blocked_by_modal: bool,
    ) -> PathPickerDropVisualState {
        if !self.accepts_external_drop()
            || blocked_by_modal
            || !global_drag.allows_data_drop_guidance()
        {
            return PathPickerDropVisualState::Normal;
        }
        let Some(summary) = global_drag.payload() else {
            return PathPickerDropVisualState::Normal;
        };
        match evaluate_path_picker_payload_compatibility(
            self.mode,
            &self.accept_extensions,
            summary,
        ) {
            PathPickerPayloadCompatibility::Compatible(_)
            | PathPickerPayloadCompatibility::Optimistic(_) => {
                if is_hovered_target {
                    PathPickerDropVisualState::HoverAccept
                } else {
                    PathPickerDropVisualState::Standby
                }
            }
            PathPickerPayloadCompatibility::Incompatible(reason) => {
                if is_hovered_target {
                    PathPickerDropVisualState::HoverReject(reason)
                } else {
                    PathPickerDropVisualState::Normal
                }
            }
        }
    }

    /// 派生拖放区变形分支的确定性子节点键。
    #[must_use]
    pub const fn drop_zone_key(root_key: u64) -> u64 {
        root_key ^ 0x5041_5448_445A
    }

    /// 派生阶段 1 温和可投放虚线外框提示层的确定性子节点键。
    #[must_use]
    pub const fn drop_hint_key(root_key: u64) -> u64 {
        root_key ^ 0x5041_5448_4448
    }

    /// 构造阶段 1 入窗温和可投放提示态的浅主色虚线外框描述符（不隐藏原输入框与浏览按钮）。
    #[must_use]
    pub fn standby_outline_desc(&self) -> PathPickerStandbyOutlineDesc {
        PathPickerStandbyOutlineDesc {
            rect: Rect::new(0.0, 0.0, self.rect.width().max(240.0), INPUT_HEIGHT),
            radius: self.radius,
            z: self.z.saturating_add(1),
        }
    }

    /// 按当前拖放视觉态与可用内容宽度组合待命/激活/拒绝文案（窄宽度优先保引导文案）。
    #[must_use]
    pub fn format_drop_zone_label(
        &self,
        state: &PathPickerDropVisualState,
        available_width: f32,
    ) -> String {
        format_drop_zone_label_parts(
            self.mode,
            &self.labels,
            self.description.as_deref(),
            &self.placeholder,
            state,
            available_width,
        )
    }

    /// 构造与当前 `PathPickerDesc` 严格等高（`INPUT_HEIGHT = 32px`）的 Fluent 虚线拖放区描述符。
    #[must_use]
    pub fn drop_zone_desc(
        &self,
        visual_state: PathPickerDropVisualState,
    ) -> PathPickerDropZoneDesc {
        PathPickerDropZoneDesc {
            rect: Rect::new(0.0, 0.0, self.rect.width().max(240.0), INPUT_HEIGHT),
            mode: self.mode,
            visual_state,
            description: self.description.clone(),
            placeholder: self.placeholder.clone(),
            labels: self.labels.clone(),
            radius: self.radius,
            z: self.z,
        }
    }

    /// 派生内部路径输入框的确定性子节点键。
    #[must_use]
    pub const fn input_key(root_key: u64) -> u64 {
        root_key ^ 0x5041_5448_494E
    }

    /// 派生右侧浏览按钮的确定性子节点键。
    #[must_use]
    pub const fn browse_key(root_key: u64) -> u64 {
        root_key ^ 0x5041_5448_4252
    }

    /// 派生底部校验/提示文案的确定性子节点键。
    #[must_use]
    pub const fn helper_key(root_key: u64) -> u64 {
        root_key ^ 0x5041_5448_484C
    }

    /// 派生无辅助槽模式下聚焦/悬停自动锚定校验错误气泡的确定性子节点键。
    #[must_use]
    pub const fn validation_tooltip_key(root_key: u64) -> u64 {
        root_key ^ 0x5041_5448_5654
    }

    /// 派生补全/历史下拉浮层的确定性子节点键。
    #[must_use]
    pub const fn dropdown_key(root_key: u64) -> u64 {
        root_key ^ 0x5041_5448_4444
    }

    /// 派生补全/历史下拉浮层在 `OverlayManager` 中的确定性层键。
    #[must_use]
    pub const fn dropdown_overlay_key(root_key: u64) -> u64 {
        Self::dropdown_key(root_key) ^ 0x4C41_5952
    }

    /// 设置纯内存路径补全候选列表（零磁盘 I/O）。
    #[must_use]
    pub fn with_completion_suggestions(mut self, suggestions: Vec<String>) -> Self {
        self.completion_suggestions = suggestions;
        self
    }

    /// 设置可选内联幽灵补全提示（优先于 `completion_suggestions` 首项）。
    #[must_use]
    pub fn with_completion_hint(mut self, hint: impl Into<String>) -> Self {
        let h = hint.into();
        self.completion_hint = (!h.is_empty()).then_some(h);
        self
    }

    /// 注入外部历史路径列表（零磁盘 I/O）。
    #[must_use]
    pub fn with_history_paths(mut self, history_paths: Vec<String>) -> Self {
        self.history_paths = history_paths;
        self
    }

    /// 控制是否在提交或对话框回填时记录至纯内存 MRU 历史（默认 `true`）。
    #[must_use]
    pub const fn with_record_history(mut self, enabled: bool) -> Self {
        self.record_history = enabled;
        self
    }

    /// 设置纯内存 MRU 历史最大保留条数（最小钳制至 `1`）。
    #[must_use]
    pub fn with_max_history_entries(mut self, cap: usize) -> Self {
        self.max_history_entries = cap.max(1);
        self
    }

    /// 计算可紧接当前输入展示的内联幽灵补全后缀（大小写不敏感前缀匹配；优先取 `completion_hint`，其次取 `completion_suggestions` 首项）。
    #[must_use]
    pub fn inline_completion_suffix<'a>(&'a self, current_text: &str) -> Option<&'a str> {
        if current_text.is_empty() {
            return None;
        }
        let candidate = self
            .completion_hint
            .as_deref()
            .or_else(|| self.completion_suggestions.first().map(String::as_str))?;
        let query_chars = current_text.chars().count();
        let mut char_indices = candidate.char_indices();
        let split_byte = if query_chars == 0 {
            0
        } else {
            char_indices
                .nth(query_chars)
                .map_or(candidate.len(), |(idx, _)| idx)
        };
        let prefix = candidate.get(..split_byte)?;
        if !prefix.eq_ignore_ascii_case(current_text) {
            return None;
        }
        let suffix = candidate.get(split_byte..)?;
        (!suffix.is_empty()).then_some(suffix)
    }

    /// 构造复用 [`InputDropdownDesc`]（`Compact` 紧凑密度，`32px` 行高，ADR-0149）的补全/历史下拉描述符。
    #[must_use]
    #[expect(
        clippy::too_many_arguments,
        reason = "描述符构建需要显式透传浮层几何与状态字段"
    )]
    pub fn dropdown_desc(
        &self,
        anchor_rect: Rect,
        viewport_rect: Rect,
        items: Vec<InputDropdownItem>,
        selected_index: Option<usize>,
        hovered_index: Option<usize>,
        highlight_query: Option<String>,
        max_visible_rows: usize,
    ) -> InputDropdownDesc {
        let mut dd = InputDropdownDesc::new(anchor_rect, viewport_rect)
            .with_density(InputDropdownDensity::Compact)
            .with_items(items)
            .with_show_leading_icons(true)
            .with_selected_index(selected_index)
            .with_hovered_index(hovered_index)
            .with_max_visible_rows(max_visible_rows.max(1));
        if let Some(q) = highlight_query.filter(|s| !s.is_empty()) {
            dd = dd.with_highlight_query(q);
        }
        dd
    }

    /// 判定是否应展示下方 `POINTER_THROUGH` 错误气泡（ADR-0143 互斥契约）。
    ///
    /// 当补全/历史下拉浮层展开时自动暂隐错误气泡，但 [`Self::text_input_desc`] 始终保留尾部单色错误图标与底部 `2px` 错误强调条；
    /// 下拉收起且输入框仍处于聚焦报错态时恢复气泡，全程维持纵向 `0×0px` 零布局偏移。
    #[must_use]
    pub fn should_show_validation_tooltip(
        &self,
        current_text: &str,
        input_focused: bool,
        dropdown_open: bool,
    ) -> bool {
        if dropdown_open || !input_focused || self.disabled {
            return false;
        }
        matches!(
            self.effective_validation(current_text),
            (ValidationState::Error, Some(msg)) if !msg.is_empty()
        )
    }

    /// 返回当前生效的浏览按钮悬停提示与无障碍名称。
    #[must_use]
    pub fn effective_browse_tooltip(&self) -> &str {
        if self.browse_tooltip.is_empty() {
            &self.labels.browse_tooltip
        } else {
            &self.browse_tooltip
        }
    }

    /// 返回当前生效的宽形态浏览按钮文案。
    #[must_use]
    pub fn effective_browse_label(&self) -> &str {
        if self.labels.browse_label.is_empty() {
            self.effective_browse_tooltip()
        } else {
            &self.labels.browse_label
        }
    }

    /// 结合当前文本与显式覆盖规则，解析最终生效的校验视觉态与本地化提示文本。
    #[must_use]
    pub fn effective_validation(&self, current_text: &str) -> (ValidationState, Option<String>) {
        if let Some(err) = self.error_text.as_ref().filter(|s| !s.is_empty()) {
            let state = match self.validation {
                ValidationState::None => ValidationState::Error,
                other => other,
            };
            return (state, Some(err.clone()));
        }

        if self.validation != ValidationState::None {
            return (self.validation, self.helper_text.clone());
        }

        if self.auto_validate {
            let options = PathValidationOptions {
                mode: self.mode,
                require_absolute: self.require_absolute,
                accept_extensions: &self.accept_extensions,
            };
            let status = evaluate_path_status_with_options(current_text, &options);
            if matches!(status, PathValidationStatus::Empty) && self.allow_empty {
                return (ValidationState::None, self.helper_text.clone());
            }
            if !status.is_valid() {
                return (
                    status.validation_state(),
                    status.error_message_with_labels(&self.labels),
                );
            }
        }

        (ValidationState::None, self.helper_text.clone())
    }

    /// 构造内部路径编辑框的 [`TextInputDesc`]。
    #[must_use]
    pub fn text_input_desc(&self, current_text: &str) -> TextInputDesc {
        let (validation, _) = self.effective_validation(current_text);
        let mut input = TextInputDesc::text(current_text)
            .with_placeholder(self.placeholder.clone())
            .with_validation(validation)
            .with_validation_icon(true);
        input.rect = Rect::new(0.0, 0.0, 240.0, INPUT_HEIGHT);
        input.disabled = self.disabled;
        input.read_only = self.read_only;
        input.radius = self.radius;
        input.z = self.z;
        input
    }

    /// 构造窄形态紧凑 `32×32px` 图标浏览按钮的 [`ButtonDesc`]，并透传可访问名称。
    #[must_use]
    pub fn browse_button_desc(&self) -> ButtonDesc {
        let mut btn = ButtonDesc::new(
            Rect::new(0.0, 0.0, self.browse_button_width, INPUT_HEIGHT),
            "",
        )
        .with_variant(ButtonVariant::Secondary)
        .with_size(ButtonSize::Md)
        .with_shell_icon(FluentIcon::MoreHorizontal)
        .with_accessible_name(self.effective_browse_tooltip())
        .with_radius(self.radius)
        .with_shadow(0.0);
        btn.z = self.z;
        btn
    }

    /// 构造宽形态展开浏览按钮的 [`ButtonDesc`]（文件夹图标 + 本地化浏览文案）。
    #[must_use]
    pub fn expanded_browse_button_desc(&self) -> ButtonDesc {
        let mut btn = ButtonDesc::new(
            Rect::new(0.0, 0.0, 0.0, INPUT_HEIGHT),
            self.effective_browse_label(),
        )
        .with_variant(ButtonVariant::Secondary)
        .with_size(ButtonSize::Md)
        .with_shell_icon(FluentIcon::FolderOpen)
        .with_accessible_name(self.effective_browse_tooltip())
        .with_radius(self.radius)
        .with_shadow(0.0);
        btn.z = self.z;
        btn
    }

    /// 按当前宽/窄展示形态构造对应的浏览按钮 [`ButtonDesc`]。
    #[must_use]
    pub fn browse_button_desc_for_compact(&self, compact: bool) -> ButtonDesc {
        if compact {
            self.browse_button_desc()
        } else {
            self.expanded_browse_button_desc()
        }
    }

    /// 构造路径选择器组合容器的无障碍语义节点。
    #[must_use]
    pub fn a11y_node(&self, root_key: u64, bounds: Rect, current_text: &str) -> A11yNode {
        let label = if self.placeholder.trim().is_empty() {
            "Path picker".to_owned()
        } else {
            self.placeholder.clone()
        };
        let (_, helper) = self.effective_validation(current_text);
        let mut node = A11yNode::new(Role::Group, label, bounds)
            .with_value(current_text)
            .read_only(self.read_only)
            .disabled(self.disabled)
            .with_focusable(!self.disabled)
            .with_active_descendant(Self::input_key(root_key));
        if let Some(desc_text) = helper.filter(|s| !s.trim().is_empty()) {
            node = node.with_description(desc_text);
        }
        node
    }

    /// 构造路径选择器内部输入框与浏览按钮的子语义节点列表。
    #[must_use]
    pub fn sub_a11y_nodes(
        &self,
        root_key: u64,
        bounds: Rect,
        current_text: &str,
    ) -> Vec<(u64, A11yNode)> {
        let btn_w = self.browse_button_width.min(bounds.size.x * 0.4).max(0.0);
        let input_w = (bounds.size.x - btn_w - self.gap).max(0.0);
        let input_rect = Rect::new(bounds.origin.x, bounds.origin.y, input_w, bounds.size.y);
        let btn_rect = Rect::new(
            bounds.origin.x + input_w + self.gap,
            bounds.origin.y,
            btn_w,
            bounds.size.y,
        );

        let input_label = if self.placeholder.trim().is_empty() {
            "Path".to_owned()
        } else {
            self.placeholder.clone()
        };
        let mut input_actions = A11yActions::NONE;
        if !self.disabled {
            input_actions.insert(A11yAction::Click);
            input_actions.insert(A11yAction::Focus);
            if !self.read_only {
                input_actions.insert(A11yAction::SetValue);
            }
        }
        let input_node = A11yNode::new(Role::TextInput, input_label, input_rect)
            .with_value(current_text)
            .with_placeholder(self.placeholder.clone())
            .read_only(self.read_only)
            .disabled(self.disabled)
            .with_focusable(!self.disabled)
            .with_actions(input_actions);

        let browse_label = if self.effective_browse_tooltip().trim().is_empty() {
            "Browse".to_owned()
        } else {
            self.effective_browse_tooltip().to_owned()
        };
        let browse_node = A11yNode::new(Role::Button, browse_label, btn_rect)
            .clickable()
            .disabled(self.disabled);

        vec![
            (Self::input_key(root_key), input_node),
            (Self::browse_key(root_key), browse_node),
        ]
    }
}

/// 拖放区展示「摘要 · 引导文案」拼接格式所需的最小可用宽度（逻辑像素）；窄于该值仅保引导文案。
pub const PATH_PICKER_DROP_SUMMARY_MIN_WIDTH: f32 = 240.0;

/// 拖放区切换为「上行原介绍 + 下行拖拽引导」双行垂直居中排布的高度阈值（逻辑像素）。
///
/// 高度 `< 48px` 时采用单行水平紧凑排布，高度 `>= 48px` 时采用双行垂直居中排布，均严格保持 `0×0px` 零抖动。
pub const PATH_PICKER_DROP_TWO_LINE_MIN_HEIGHT: f32 = 48.0;

/// 拖放区虚线单段长度（逻辑像素）。
const PATH_PICKER_DROP_DASH_LEN: f32 = 6.0;

/// 拖放区虚线间隔长度（逻辑像素）。
const PATH_PICKER_DROP_GAP_LEN: f32 = 4.0;

/// 归一化允许的扩展名白名单：去空白、去前导 `.`、转 ASCII 小写并去重。
#[must_use]
pub fn normalize_accept_extensions<I, S>(extensions: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let mut out = Vec::new();
    for raw in extensions {
        let owned = raw.into();
        let trimmed = owned.trim().trim_start_matches('.').to_ascii_lowercase();
        if !trimmed.is_empty() && !out.contains(&trimmed) {
            out.push(trimmed);
        }
    }
    out
}

/// 格式化扩展名白名单列表用于拒绝提示（例如 `".png, .jpg"`）。
#[must_use]
pub fn format_extension_list(extensions: &[String]) -> String {
    let mut parts = Vec::with_capacity(extensions.len());
    for ext in extensions {
        let clean = ext.trim().trim_start_matches('.');
        if !clean.is_empty() {
            parts.push(format!(".{clean}"));
        }
    }
    if parts.is_empty() {
        "*".to_owned()
    } else {
        parts.join(", ")
    }
}

/// 单一事实源的 `PathPicker` 拖拽载荷兼容性评估结果（零磁盘 I/O）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathPickerPayloadCompatibility<'a> {
    /// 确认兼容，携带唯一合法本地路径引用。
    Compatible(&'a Path),
    /// OS 后台异步探盘尚未完成（`probe_pending == true`），乐观放行并携带唯一本地路径引用。
    Optimistic(&'a Path),
    /// 明确不兼容，携带结构化拒绝原因。
    Incompatible(PathPickerDropRejection),
}

/// 基于统一 [`DragPayloadSummary`] 评估载荷是否兼容指定 `PathPickerMode` 与扩展名白名单（零磁盘 I/O）。
///
/// 统一服务阶段 1/2 视觉引导（[`PathPickerDesc::evaluate_drag_acceptance`] /
/// [`PathPickerDesc::resolve_drop_visual_state`]）与运行时投放裁决，消除双份逻辑漂移。
#[must_use]
pub fn evaluate_path_picker_payload_compatibility<'a>(
    mode: PathPickerMode,
    accept_extensions: &[String],
    summary: &'a DragPayloadSummary,
) -> PathPickerPayloadCompatibility<'a> {
    if summary.elevated_mode || summary.files.is_empty() {
        return PathPickerPayloadCompatibility::Incompatible(
            PathPickerDropRejection::NonLocalPayload,
        );
    }
    if summary.files.len() > 1 || summary.total_count > 1 {
        return PathPickerPayloadCompatibility::Incompatible(
            PathPickerDropRejection::MultipleItems,
        );
    }
    let entry = &summary.files[0];
    if summary.probe_pending {
        return PathPickerPayloadCompatibility::Optimistic(entry.path.as_path());
    }
    match mode {
        PathPickerMode::Directory => match entry.kind {
            DragEntryKind::Directory => {
                PathPickerPayloadCompatibility::Compatible(entry.path.as_path())
            }
            DragEntryKind::File | DragEntryKind::Symlink | DragEntryKind::Unknown => {
                PathPickerPayloadCompatibility::Incompatible(
                    PathPickerDropRejection::RequiresDirectory,
                )
            }
        },
        PathPickerMode::File | PathPickerMode::SaveFile => match entry.kind {
            DragEntryKind::File => {
                if path_matches_accept_extensions(&entry.path, accept_extensions) {
                    PathPickerPayloadCompatibility::Compatible(entry.path.as_path())
                } else {
                    PathPickerPayloadCompatibility::Incompatible(
                        PathPickerDropRejection::UnsupportedExtension(accept_extensions.to_vec()),
                    )
                }
            }
            DragEntryKind::Directory | DragEntryKind::Symlink | DragEntryKind::Unknown => {
                PathPickerPayloadCompatibility::Incompatible(PathPickerDropRejection::RequiresFile)
            }
        },
    }
}

/// 判断本地路径是否满足扩展名白名单（零磁盘 I/O，不区分大小写，支持 `.tar.gz` 等复合后缀）。
#[must_use]
pub fn path_matches_accept_extensions(path: &Path, accept_extensions: &[String]) -> bool {
    if accept_extensions.is_empty() {
        return true;
    }
    // 跨平台提取末段文件名（兼容 Linux 上校验 Windows `\` 路径）。
    let raw_name = path
        .to_str()
        .and_then(|s| s.rsplit(['/', '\\']).next())
        .or_else(|| path.file_name().and_then(|n| n.to_str()))
        .unwrap_or_default();
    let file_name = raw_name.to_ascii_lowercase();
    let single_ext = Path::new(raw_name)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);

    for raw in accept_extensions {
        let ext = raw.trim().trim_start_matches('.').to_ascii_lowercase();
        if ext.is_empty() {
            continue;
        }
        if ext.contains('.') {
            let suffix = format!(".{ext}");
            if file_name.ends_with(&suffix) && file_name.len() > suffix.len() {
                return true;
            }
        } else if single_ext.as_deref() == Some(ext.as_str()) {
            return true;
        }
    }
    false
}

/// `PathPicker` 外部拖入双阶段变形后的 Fluent 2 风格虚线接收区描述符。
///
/// 严格锁定单行高度 `INPUT_HEIGHT`（`32px`），与常规「输入框 + 浏览按钮」行实现 `0×0px` 零高度跳动；
/// 仅使用主题令牌与 `0/4/8` 圆角阶梯，且 24 种 `ControlState` 组合下图元数严格恒定。
#[derive(Clone, Debug, PartialEq)]
pub struct PathPickerDropZoneDesc {
    /// 组件布局矩形。
    pub rect: Rect,
    /// 目标路径选择模式（用于决定语义图标与引导文案）。
    pub mode: PathPickerMode,
    /// 当前双阶段拖放视觉态（待命 / 悬停接受 / 悬停拒绝）。
    pub visual_state: PathPickerDropVisualState,
    /// 可选简介摘要文案。
    pub description: Option<String>,
    /// 原始占位文本（宽宽度待命态下作为无 `description` 时的回退摘要）。
    pub placeholder: String,
    /// 本地化文案集合。
    pub labels: PathPickerLabels,
    /// 圆角半径（默认 `4.0`，与标准输入框对齐）。
    pub radius: f32,
    /// 绘制深度键。
    pub z: u16,
}

impl PathPickerDropZoneDesc {
    /// 返回当前视觉态对应的语义单色图标。
    #[must_use]
    pub const fn semantic_icon(&self) -> FluentIcon {
        match self.visual_state {
            PathPickerDropVisualState::HoverReject(_) => FluentIcon::Error,
            PathPickerDropVisualState::Normal
            | PathPickerDropVisualState::Standby
            | PathPickerDropVisualState::HoverAccept => match self.mode {
                PathPickerMode::Directory => FluentIcon::FolderOpen,
                PathPickerMode::File | PathPickerMode::SaveFile => FluentIcon::FileText,
            },
        }
    }

    /// 解析当前视觉态的主题色彩令牌 `(背景填充, 虚线描边, 图标色, 文本色, 虚线线宽)`。
    #[must_use]
    pub const fn visual_tokens(&self) -> (Token, Token, Token, Token, f32) {
        match self.visual_state {
            PathPickerDropVisualState::Normal | PathPickerDropVisualState::Standby => (
                Token::SURFACE_SUNKEN,
                Token::OUTLINE_STRONG,
                Token::TEXT_SECONDARY,
                Token::TEXT_SECONDARY,
                1.0,
            ),
            PathPickerDropVisualState::HoverAccept => (
                Token::PRIMARY_SOFT,
                Token::PRIMARY,
                Token::PRIMARY,
                Token::TEXT_PRIMARY,
                1.5,
            ),
            PathPickerDropVisualState::HoverReject(_) => (
                Token::ERROR_SOFT,
                Token::ERROR,
                Token::ERROR,
                Token::ERROR,
                1.5,
            ),
        }
    }

    /// 按可用宽度零分配组合拖放区展示文案（`< 48px` 单行模式）。
    #[must_use]
    pub fn resolved_label(&self, available_width: f32) -> String {
        format_drop_zone_label_parts(
            self.mode,
            &self.labels,
            self.description.as_deref(),
            &self.placeholder,
            &self.visual_state,
            available_width,
        )
    }

    /// 解析 `>= 48px` 双行排布的上行原介绍与下行拖拽引导/拒绝文案。
    #[must_use]
    pub fn resolved_two_line_labels(&self) -> (Option<String>, String) {
        let top = self
            .description
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                let ph = self.placeholder.trim();
                (!ph.is_empty() && !self.labels.matches_any_default_placeholder(ph)).then_some(ph)
            })
            .map(str::to_owned);
        let bottom = match &self.visual_state {
            PathPickerDropVisualState::Normal => String::new(),
            PathPickerDropVisualState::Standby => {
                self.labels.drop_standby_hint(self.mode).to_owned()
            }
            PathPickerDropVisualState::HoverAccept => {
                self.labels.drop_release_hint(self.mode).to_owned()
            }
            PathPickerDropVisualState::HoverReject(reason) => {
                self.labels.format_drop_rejection(self.mode, reason)
            }
        };
        let top = top.filter(|line| line != &bottom);
        (top, bottom)
    }
}

/// 零分配组合 `PathPicker` 拖放区展示文案，供 [`PathPickerDesc`] 与 [`PathPickerDropZoneDesc`] 共享。
fn format_drop_zone_label_parts(
    mode: PathPickerMode,
    labels: &PathPickerLabels,
    description: Option<&str>,
    placeholder: &str,
    state: &PathPickerDropVisualState,
    available_width: f32,
) -> String {
    match state {
        PathPickerDropVisualState::Normal => String::new(),
        PathPickerDropVisualState::Standby => {
            let guidance = labels.drop_standby_hint(mode);
            compose_drop_zone_summary_with_guidance(
                labels,
                description,
                placeholder,
                guidance,
                available_width,
            )
        }
        PathPickerDropVisualState::HoverAccept => {
            let guidance = labels.drop_release_hint(mode);
            if available_width >= PATH_PICKER_DROP_SUMMARY_MIN_WIDTH
                && let Some(desc) = description
                && !desc.is_empty()
                && desc != guidance
            {
                format!("{desc} · {guidance}")
            } else {
                guidance.to_owned()
            }
        }
        PathPickerDropVisualState::HoverReject(reason) => {
            labels.format_drop_rejection(mode, reason)
        }
    }
}

fn compose_drop_zone_summary_with_guidance(
    labels: &PathPickerLabels,
    description: Option<&str>,
    placeholder: &str,
    guidance: &str,
    available_width: f32,
) -> String {
    if available_width < PATH_PICKER_DROP_SUMMARY_MIN_WIDTH {
        return guidance.to_owned();
    }
    let summary = description.filter(|s| !s.trim().is_empty()).or_else(|| {
        let ph = placeholder.trim();
        (!ph.is_empty() && !labels.matches_any_default_placeholder(ph)).then_some(ph)
    });
    match summary {
        Some(text) if text != guidance => format!("{text} · {guidance}"),
        _ => guidance.to_owned(),
    }
}

/// 发射 `PathPicker` 变形态 Fluent 虚线拖放区图元（零硬编码色、解析虚线描边、24-state 图元数恒定）。
#[must_use]
pub fn emit_path_picker_drop_zone(
    node: u64,
    desc: &PathPickerDropZoneDesc,
    control: ControlState,
    glyphs: &mut [GlyphQuad],
) -> WidgetOutput {
    let label = desc.resolved_label(desc.rect.width());
    emit_path_picker_drop_zone_with_label(node, desc, desc.rect, control, glyphs, label)
}

fn emit_path_picker_drop_zone_with_label(
    node: u64,
    desc: &PathPickerDropZoneDesc,
    rect: Rect,
    control: ControlState,
    glyphs: &mut [GlyphQuad],
    label: String,
) -> WidgetOutput {
    emit_path_picker_drop_zone_with_lines(node, desc, rect, control, &mut [], glyphs, label)
}

fn emit_path_picker_drop_zone_with_lines(
    node: u64,
    desc: &PathPickerDropZoneDesc,
    rect: Rect,
    control: ControlState,
    top_glyphs: &mut [GlyphQuad],
    bottom_glyphs: &mut [GlyphQuad],
    label: String,
) -> WidgetOutput {
    let mut primitives = Vec::new();
    let mut payloads = Vec::with_capacity(top_glyphs.len() + bottom_glyphs.len() + 16);
    let mut icons: Vec<IconDrawCommand> = Vec::with_capacity(1);

    let (fill_tok, border_tok, icon_tok, text_tok, stroke_w) = desc.visual_tokens();
    let fill = if control.disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        fill_tok
    };
    let border = if control.disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        border_tok
    };
    let icon_color = if control.disabled {
        Token::TEXT_DISABLED
    } else {
        icon_tok
    };
    let text_color = if control.disabled {
        Token::TEXT_DISABLED
    } else {
        text_tok
    };

    // 1. 圆角底板（仅允许 0/4/8 圆角阶梯，默认 4px 与输入框完全一致）。
    let radius = desc.radius.clamp(0.0, CornerRole::Overlay.base_radius());
    primitives.push(surface(rect, radius, fill, desc.z));

    // 2. 四边解析虚线描边（基于 `dashed_line_stroke` 解析原语，绝不使用点阵贴点）。
    let inset = (stroke_w * 0.5).max(0.5);
    let corner_inset = radius.max(2.0);
    let left = rect.origin.x + inset;
    let right = (rect.max().x - inset).max(left);
    let top = rect.origin.y + inset;
    let bottom = (rect.max().y - inset).max(top);

    let h_start = (left + corner_inset).min(right);
    let h_end = (right - corner_inset).max(h_start);
    let v_start = (top + corner_inset).min(bottom);
    let v_end = (bottom - corner_inset).max(v_start);

    if h_end > h_start {
        dashed_line_stroke(
            [h_start, top],
            [h_end, top],
            stroke_w,
            PATH_PICKER_DROP_DASH_LEN,
            PATH_PICKER_DROP_GAP_LEN,
            border,
            1.0,
            desc.z,
            &mut primitives,
            &mut payloads,
        );
        dashed_line_stroke(
            [h_start, bottom],
            [h_end, bottom],
            stroke_w,
            PATH_PICKER_DROP_DASH_LEN,
            PATH_PICKER_DROP_GAP_LEN,
            border,
            1.0,
            desc.z,
            &mut primitives,
            &mut payloads,
        );
    }
    if v_end > v_start {
        dashed_line_stroke(
            [left, v_start],
            [left, v_end],
            stroke_w,
            PATH_PICKER_DROP_DASH_LEN,
            PATH_PICKER_DROP_GAP_LEN,
            border,
            1.0,
            desc.z,
            &mut primitives,
            &mut payloads,
        );
        dashed_line_stroke(
            [right, v_start],
            [right, v_end],
            stroke_w,
            PATH_PICKER_DROP_DASH_LEN,
            PATH_PICKER_DROP_GAP_LEN,
            border,
            1.0,
            desc.z,
            &mut primitives,
            &mut payloads,
        );
    }

    // 3. 左侧语义单色图标（14×14px，垂直居中）。
    let pad_x = 10.0;
    let icon_side = 14.0;
    let icon_gap = 8.0;
    let icon_x = rect.origin.x + pad_x;
    let icon_rect = Rect::new(
        icon_x,
        rect.center().y - icon_side * 0.5,
        icon_side,
        icon_side,
    );
    let semantic = WidgetIcon::fluent(desc.semantic_icon());
    let suppressed = control.disabled;
    let motion = widget_icon_motion_action(
        &semantic,
        0,
        None,
        EnterDelayToken::Micro,
        suppressed,
        false,
        IconMotionOverride::Default,
    );
    push_widget_icon_command_with_motion(
        &semantic,
        icon_rect,
        icon_side,
        icon_color,
        control.disabled,
        desc.z,
        motion,
        &mut icons,
    );

    // 4. 文本字形裁剪区，确保窄宽度下绝不溢出右缘。
    let text_left = icon_x + icon_side + icon_gap;
    let text_right = (rect.max().x - pad_x).max(text_left);
    let clips = vec![GpuClipNode::from_aabb([
        text_left,
        rect.origin.y,
        text_right,
        rect.max().y,
    ])];

    let top_text_color = if control.disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };
    let glyph_start = primitives.len();
    if !top_glyphs.is_empty() {
        crate::primitive::glyphs(
            top_glyphs,
            top_text_color,
            desc.z,
            &mut primitives,
            &mut payloads,
        );
    }
    crate::primitive::glyphs(
        bottom_glyphs,
        text_color,
        desc.z,
        &mut primitives,
        &mut payloads,
    );
    for prim in &mut primitives[glyph_start..] {
        prim.clip_idx = 0;
    }

    let mut out = WidgetOutput {
        primitives,
        payloads,
        clips,
        icons,
        hit: Some(
            HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), rect)
                .with_cursor(CursorKind::Default),
        ),
        a11y: Some(
            A11yNode::new(Role::Group, label, rect)
                .disabled(control.disabled)
                .with_focusable(false),
        ),
        focusable: false,
        ..Default::default()
    };
    if let Some(bg) = out.primitives.first_mut() {
        bg.clip_idx = CLIP_NONE;
    }
    out
}

impl UiWidget for PathPickerDropZoneDesc {
    type State = ();

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::LeafAction {
            activation: unbound_input::ActivationPolicy::Button,
        };

    fn reduce(
        &self,
        _state: &mut Self::State,
        _rect: Rect,
        _event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        WidgetReduceOutcome::default()
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(120.0), INPUT_HEIGHT)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let pad_x = 10.0;
        let icon_side = 14.0;
        let icon_gap = 8.0;
        let text_left = rect.origin.x + pad_x + icon_side + icon_gap;
        let text_w = (rect.max().x - pad_x - text_left).max(0.0);
        if rect.height() >= PATH_PICKER_DROP_TWO_LINE_MIN_HEIGHT {
            let (top_opt, bottom) = self.resolved_two_line_labels();
            if let Some(top) = top_opt {
                let line_h = 16.0;
                let line_gap = 2.0;
                let total_h = line_h * 2.0 + line_gap;
                let top_y = rect.center().y - total_h * 0.5;
                let top_rect = Rect::new(text_left, top_y, text_w, line_h);
                let bottom_rect = Rect::new(text_left, top_y + line_h + line_gap, text_w, line_h);
                let mut top_glyphs = text_ctx.shape_line_ellipsized(
                    &top,
                    top_rect,
                    12.0,
                    500,
                    AlignX::Left,
                    AlignY::Middle,
                );
                let mut bottom_glyphs = text_ctx.shape_line_ellipsized(
                    &bottom,
                    bottom_rect,
                    12.0,
                    400,
                    AlignX::Left,
                    AlignY::Middle,
                );
                let a11y_label = format!("{top} · {bottom}");
                return emit_path_picker_drop_zone_with_lines(
                    node,
                    self,
                    rect,
                    control,
                    &mut top_glyphs,
                    &mut bottom_glyphs,
                    a11y_label,
                );
            }
            let text_rect = Rect::new(text_left, rect.origin.y, text_w, rect.height());
            let mut bottom_glyphs = text_ctx.shape_line_ellipsized(
                &bottom,
                text_rect,
                12.0,
                400,
                AlignX::Left,
                AlignY::Middle,
            );
            return emit_path_picker_drop_zone_with_lines(
                node,
                self,
                rect,
                control,
                &mut [],
                &mut bottom_glyphs,
                bottom,
            );
        }
        let text_rect = Rect::new(text_left, rect.origin.y, text_w, rect.height());
        let label = self.resolved_label(rect.width());
        let mut glyphs = text_ctx.shape_line_ellipsized(
            &label,
            text_rect,
            12.0,
            400,
            AlignX::Left,
            AlignY::Middle,
        );
        emit_path_picker_drop_zone_with_lines(
            node,
            self,
            rect,
            control,
            &mut [],
            &mut glyphs,
            label,
        )
    }
}

/// `PathPicker` 阶段 1（窗口级 `DragEnter` 温和可投放提示态）的浅主色虚线外框描述符。
///
/// 叠加于原输入框 + 浏览按钮外盒之上（不隐藏原值、不拦截指针、`0×0px` 零布局抖动），
/// 严格仅使用主题令牌与 `0/4/8` 圆角阶梯，且 24 种 `ControlState` 组合下图元数恒定。
#[derive(Clone, Debug, PartialEq)]
pub struct PathPickerStandbyOutlineDesc {
    /// 外框布局矩形。
    pub rect: Rect,
    /// 圆角半径（默认 `4.0`，与标准输入框对齐）。
    pub radius: f32,
    /// 绘制深度键。
    pub z: u16,
}

/// 发射 `PathPicker` 阶段 1 浅主色虚线外框图元（解析虚线描边、24-state 图元数恒定、零指针拦截）。
#[must_use]
pub fn emit_path_picker_standby_outline(
    desc: &PathPickerStandbyOutlineDesc,
    control: ControlState,
) -> WidgetOutput {
    emit_path_picker_standby_outline_rect(desc, desc.rect, control)
}

fn emit_path_picker_standby_outline_rect(
    desc: &PathPickerStandbyOutlineDesc,
    rect: Rect,
    control: ControlState,
) -> WidgetOutput {
    let mut primitives = Vec::new();
    let mut payloads = Vec::with_capacity(16);
    let border = if control.disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::PRIMARY
    };
    let alpha = if control.disabled { 0.35 } else { 0.65 };
    let stroke_w = 1.0;
    let radius = desc.radius.clamp(0.0, CornerRole::Overlay.base_radius());
    let inset = 0.5;
    let corner_inset = radius.max(2.0);
    let left = rect.origin.x + inset;
    let right = (rect.max().x - inset).max(left);
    let top = rect.origin.y + inset;
    let bottom = (rect.max().y - inset).max(top);

    let h_start = (left + corner_inset).min(right);
    let h_end = (right - corner_inset).max(h_start);
    let v_start = (top + corner_inset).min(bottom);
    let v_end = (bottom - corner_inset).max(v_start);

    if h_end > h_start {
        dashed_line_stroke(
            [h_start, top],
            [h_end, top],
            stroke_w,
            PATH_PICKER_DROP_DASH_LEN,
            PATH_PICKER_DROP_GAP_LEN,
            border,
            alpha,
            desc.z,
            &mut primitives,
            &mut payloads,
        );
        dashed_line_stroke(
            [h_start, bottom],
            [h_end, bottom],
            stroke_w,
            PATH_PICKER_DROP_DASH_LEN,
            PATH_PICKER_DROP_GAP_LEN,
            border,
            alpha,
            desc.z,
            &mut primitives,
            &mut payloads,
        );
    }
    if v_end > v_start {
        dashed_line_stroke(
            [left, v_start],
            [left, v_end],
            stroke_w,
            PATH_PICKER_DROP_DASH_LEN,
            PATH_PICKER_DROP_GAP_LEN,
            border,
            alpha,
            desc.z,
            &mut primitives,
            &mut payloads,
        );
        dashed_line_stroke(
            [right, v_start],
            [right, v_end],
            stroke_w,
            PATH_PICKER_DROP_DASH_LEN,
            PATH_PICKER_DROP_GAP_LEN,
            border,
            alpha,
            desc.z,
            &mut primitives,
            &mut payloads,
        );
    }

    WidgetOutput {
        primitives,
        payloads,
        hit: None,
        focusable: false,
        ..Default::default()
    }
}

impl UiWidget for PathPickerStandbyOutlineDesc {
    type State = ();

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::Decorative;

    fn reduce(
        &self,
        _state: &mut Self::State,
        _rect: Rect,
        _event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        WidgetReduceOutcome::default()
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(120.0), INPUT_HEIGHT)
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        emit_path_picker_standby_outline_rect(self, rect, control)
    }
}

/// 路径选择器下拉浮层当前展示模式。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathPickerDropdownMode {
    /// 纯内存 MRU 历史记录列表。
    History,
    /// 路径补全候选列表。
    Completion,
}

/// 路径选择器纯内存补全与历史交互事件。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathPickerCompletionEvent {
    /// 下拉浮层展开或收起状态变化。
    DropdownToggled(bool),
    /// 输入文本通过补全或历史选中更新（不必然触发提交，例如目录补全继续下钻）。
    TextUpdated(String),
    /// 用户显式提交路径（回车提交、选中历史、`Directory` 模式选目录、或文件模式选文件）。
    Committed(String),
    /// 用户删除了单条历史路径（`Shift+Delete` 或行内移除按钮）。
    HistoryDeleted(String),
    /// 用户清空了全部历史路径（携带被清空条数）。
    HistoryCleared(usize),
    /// 用户撤销了最近一次单条删除或全部清空（携带恢复后的历史条数）。
    HistoryRestored(usize),
    /// 下拉关闭且无幽灵补全时按 `Tab`，按 ADR-0095 将焦点移交至右侧浏览按钮。
    FocusBrowseButton,
    /// 下拉已关闭时按 `Esc`，透传给外层（例如关闭所在弹窗）。
    EscapePassthrough,
    /// 目录或输入变化后请求异步下级补全（携带当前文本）。
    RequestCompletion(String),
}

/// 判断候选路径是否为目录条目（以 `/` 或 `\` 结尾）。
#[must_use]
fn is_directory_candidate(path: &str) -> bool {
    path.ends_with('/') || path.ends_with('\\')
}

/// 为目录路径追加缺失的末尾分隔符（优先沿用输入风格：含 `\` 或 Windows 盘符用 `\`，否则用 `/`）。
#[must_use]
fn ensure_trailing_separator(path: &str) -> String {
    if path.is_empty() || path.ends_with('/') || path.ends_with('\\') {
        return path.to_owned();
    }
    let sep = if path.contains('\\') || has_windows_drive_prefix(path) {
        '\\'
    } else {
        '/'
    };
    format!("{path}{sep}")
}

/// 路径选择器纯内存补全与历史下拉状态机（复用 [`SearchBoxState`]，严守 ADR-0062 零磁盘 I/O）。
#[derive(Clone, Debug, PartialEq)]
pub struct PathPickerCompletionState {
    /// 底层复用的搜索框状态机（承载 MRU 历史、高亮索引、查询序列号与防乱序）。
    pub search: SearchBoxState,
    /// 下拉浮层是否展开。
    pub dropdown_open: bool,
    /// 是否由用户通过方向键显式高亮了下拉项（用于智能 `Enter` 判据）。
    pub user_selected_suggestion: bool,
    /// 当前指针悬停的历史/候选行索引。
    pub hovered_index: Option<usize>,
    /// 最近一次从描述符同步的外部历史快照（避免重复覆写内存删除结果）。
    last_desc_history: Vec<String>,
    /// 是否在空输入历史自动弹出后被用户按下 `Esc` 主动收起（避免同次聚焦内反复重开）。
    suppressed_auto_open: bool,
    /// 最近一次单条删除或清空全部前的历史快照（供一键撤销恢复）。
    undo_snapshot: Option<Vec<crate::search_box::SearchHistoryEntry>>,
    /// 当前撤销缓冲是否来自清空全部操作（用于区分提示文案）。
    undo_is_clear_all: bool,
    /// 暂存的待消费事件列表。
    pending_events: Vec<PathPickerCompletionEvent>,
}

impl Default for PathPickerCompletionState {
    fn default() -> Self {
        Self::new()
    }
}

impl PathPickerCompletionState {
    /// 创建初始路径选择器补全/历史状态。
    #[must_use]
    pub fn new() -> Self {
        Self {
            search: SearchBoxState::new(),
            dropdown_open: false,
            user_selected_suggestion: false,
            hovered_index: None,
            last_desc_history: Vec::new(),
            suppressed_auto_open: false,
            undo_snapshot: None,
            undo_is_clear_all: false,
            pending_events: Vec::new(),
        }
    }

    /// 排空并返还暂存的补全/历史交互事件。
    pub fn drain_events(&mut self) -> Vec<PathPickerCompletionEvent> {
        std::mem::take(&mut self.pending_events)
    }

    /// 同步描述符中的外部 `history_paths` 到内存 MRU（仅在外部列表实际变化时覆写，保留内存删除结果）。
    pub fn sync_history_from_desc(&mut self, desc: &PathPickerDesc) {
        self.search.history_cap = desc.max_history_entries.max(1);
        if self.last_desc_history != desc.history_paths {
            self.last_desc_history = desc.history_paths.clone();
            self.search.history.clear();
            for path in desc.history_paths.iter().take(self.search.history_cap) {
                let trimmed = path.trim();
                if !trimmed.is_empty() {
                    let id = format!("history:{trimmed}");
                    if !self.search.history.iter().any(|e| e.query == trimmed) {
                        self.search
                            .history
                            .push(crate::search_box::SearchHistoryEntry::new(
                                id,
                                trimmed.to_owned(),
                                trimmed.to_owned(),
                            ));
                    }
                }
            }
        }
    }

    /// 将路径写入纯内存 MRU 历史（去重并置顶，遵循 `desc.record_history` 与 `desc.max_history_entries`）。
    pub fn push_history(&mut self, desc: &PathPickerDesc, path: impl Into<String>) {
        if !desc.record_history {
            return;
        }
        self.search.history_cap = desc.max_history_entries.max(1);
        let p = path.into();
        let trimmed = p.trim();
        if trimmed.is_empty() {
            return;
        }
        self.undo_snapshot = None;
        self.undo_is_clear_all = false;
        self.search
            .push_history(trimmed.to_owned(), trimmed.to_owned());
    }

    /// 删除指定索引的历史记录并写入可撤销快照（供 `Shift+Delete` 与行内移除按钮共用）。
    pub fn delete_history_at(&mut self, desc: &PathPickerDesc, index: usize) -> bool {
        self.sync_history_from_desc(desc);
        if index >= self.search.history.len() {
            return false;
        }
        self.undo_snapshot = Some(self.search.history.clone());
        self.undo_is_clear_all = false;
        let removed = self.search.history.remove(index).query;
        self.last_desc_history = desc.history_paths.clone();
        self.pending_events
            .push(PathPickerCompletionEvent::HistoryDeleted(removed));

        if self.search.history.is_empty() {
            self.hovered_index = None;
            self.search.highlighted_index = None;
            self.user_selected_suggestion = false;
        } else {
            if let Some(hi) = self.search.highlighted_index {
                self.search.highlighted_index = Some(hi.min(self.search.history.len() - 1));
            }
            if let Some(hov) = self.hovered_index {
                self.hovered_index = Some(hov.min(self.search.history.len() - 1));
            }
        }
        true
    }

    /// 清空全部历史记录并保留可撤销快照。
    pub fn clear_history(&mut self, desc: &PathPickerDesc) -> bool {
        self.sync_history_from_desc(desc);
        if self.search.history.is_empty() {
            return false;
        }
        let count = self.search.history.len();
        self.undo_snapshot = Some(self.search.history.clone());
        self.undo_is_clear_all = true;
        self.search.history.clear();
        self.last_desc_history = desc.history_paths.clone();
        self.hovered_index = None;
        self.search.highlighted_index = None;
        self.user_selected_suggestion = false;
        self.pending_events
            .push(PathPickerCompletionEvent::HistoryCleared(count));
        true
    }

    /// 撤销最近一次单条删除或全部清空并恢复历史列表。
    pub fn undo_history_delete(&mut self, desc: &PathPickerDesc) -> bool {
        let Some(snapshot) = self.undo_snapshot.take() else {
            return false;
        };
        self.undo_is_clear_all = false;
        let restored = snapshot.len();
        self.search.history = snapshot;
        self.last_desc_history = desc.history_paths.clone();
        self.hovered_index = None;
        self.search.highlighted_index = None;
        self.user_selected_suggestion = false;
        self.pending_events
            .push(PathPickerCompletionEvent::HistoryRestored(restored));
        true
    }

    /// 当前是否存在可撤销的历史删除/清空缓冲。
    #[must_use]
    pub const fn has_history_undo(&self) -> bool {
        self.undo_snapshot.is_some()
    }

    /// 构建历史下拉底栏（常规态展示「清空全部」，删除/清空后展示撤销缓冲条）。
    #[must_use]
    pub fn dropdown_footer(&self, desc: &PathPickerDesc) -> Option<crate::InputDropdownFooter> {
        if self.active_dropdown_mode(desc) != Some(PathPickerDropdownMode::History) {
            return None;
        }
        if self.undo_snapshot.is_some() {
            let notice = if self.undo_is_clear_all {
                desc.labels.history_cleared_notice.clone()
            } else {
                desc.labels.history_removed_notice.clone()
            };
            Some(
                crate::InputDropdownFooter::new()
                    .with_caption(notice)
                    .with_action_label(desc.labels.history_undo.clone())
                    .with_action_accessible_name(desc.labels.history_undo.clone()),
            )
        } else if !self.search.history.is_empty() {
            Some(
                crate::InputDropdownFooter::new()
                    .with_action_label(desc.labels.history_clear_all.clone())
                    .with_action_accessible_name(desc.labels.history_clear_all.clone()),
            )
        } else {
            None
        }
    }

    /// 返回当前生效的下拉模式（无条目且无撤销缓冲时返回 `None`）。
    #[must_use]
    pub fn active_dropdown_mode(&self, desc: &PathPickerDesc) -> Option<PathPickerDropdownMode> {
        let text_empty = self.search.edit.text().trim().is_empty();
        if !text_empty && !desc.completion_suggestions.is_empty() {
            Some(PathPickerDropdownMode::Completion)
        } else if !self.search.history.is_empty()
            || !desc.history_paths.is_empty()
            || self.undo_snapshot.is_some()
        {
            Some(PathPickerDropdownMode::History)
        } else {
            None
        }
    }

    /// 构建供 [`PathPickerDesc::dropdown_desc`]（`Compact` 紧凑密度）消费的条目列表。
    pub fn dropdown_items(
        &mut self,
        desc: &PathPickerDesc,
    ) -> (Option<PathPickerDropdownMode>, Vec<InputDropdownItem>) {
        self.sync_history_from_desc(desc);
        let mode = self.active_dropdown_mode(desc);
        let items = match mode {
            Some(PathPickerDropdownMode::Completion) => desc
                .completion_suggestions
                .iter()
                .map(|path| {
                    let icon =
                        if is_directory_candidate(path) || desc.mode == PathPickerMode::Directory {
                            FluentIcon::Folder
                        } else {
                            FluentIcon::FileText
                        };
                    InputDropdownItem::new(format!("completion:{path}"), path.clone())
                        .with_leading_icon(icon)
                })
                .collect(),
            Some(PathPickerDropdownMode::History) => self
                .search
                .history
                .iter()
                .map(|entry| {
                    InputDropdownItem::new(entry.id.clone(), entry.title.clone())
                        .with_leading_icon(FluentIcon::History)
                        .with_removable(true)
                        .with_remove_accessible_name(desc.labels.history_remove_item.clone())
                })
                .collect(),
            None => Vec::new(),
        };
        (mode, items)
    }

    /// 返回当前可紧接输入文本展示的幽灵补全后缀。
    #[must_use]
    pub fn inline_ghost_suffix<'a>(&self, desc: &'a PathPickerDesc) -> Option<&'a str> {
        desc.inline_completion_suffix(self.search.edit.text())
    }

    /// 输入框获得焦点时调用：
    /// - 若内容为空且存在历史记录（且未被 `Esc` 抑制），自动展开历史下拉并返回 `false`；
    /// - 若已有初始路径值，默认全选文本、**不自动弹出**下拉，并返回 `true`。
    pub fn on_focus_gained(&mut self, desc: &PathPickerDesc, current_text: &str) -> bool {
        self.sync_history_from_desc(desc);
        self.search.focused = true;
        self.search.edit.set_text(current_text);
        self.hovered_index = None;
        self.user_selected_suggestion = false;
        self.search.highlighted_index = None;

        if current_text.trim().is_empty() {
            if !self.search.history.is_empty() && !self.suppressed_auto_open {
                self.open_dropdown_internal(true);
            }
            false
        } else {
            self.search.edit.select_all();
            self.close_dropdown_internal(false);
            true
        }
    }

    /// 输入框失去焦点时调用：收起下拉浮层并清除聚焦/抑制态与撤销缓冲。
    pub fn on_focus_lost(&mut self) {
        self.search.focused = false;
        self.suppressed_auto_open = false;
        self.hovered_index = None;
        self.undo_snapshot = None;
        self.undo_is_clear_all = false;
        self.close_dropdown_internal(true);
    }

    /// 输入文本变化时调用：
    /// - 清空文本后自动切换回历史下拉（若有历史）；
    /// - 非空文本时发射 [`PathPickerCompletionEvent::RequestCompletion`] 并依据候选非空与否展开/收起下拉。
    pub fn on_text_changed(&mut self, desc: &PathPickerDesc, new_text: &str) {
        self.sync_history_from_desc(desc);
        self.search.edit.set_text(new_text);
        self.search.query_seq = self.search.query_seq.saturating_add(1);
        self.suppressed_auto_open = false;
        self.user_selected_suggestion = false;
        self.search.highlighted_index = None;
        self.hovered_index = None;

        if new_text.trim().is_empty() {
            if !self.search.history.is_empty() {
                self.open_dropdown_internal(true);
            } else {
                self.close_dropdown_internal(true);
            }
        } else {
            self.pending_events
                .push(PathPickerCompletionEvent::RequestCompletion(
                    new_text.to_owned(),
                ));
            if !desc.completion_suggestions.is_empty() {
                self.open_dropdown_internal(true);
            } else {
                self.close_dropdown_internal(true);
            }
        }
    }

    /// 异步补全候选刷新到达时调用（更新下拉可见性）。
    pub fn on_completions_updated(&mut self, desc: &PathPickerDesc) {
        if !self.search.focused || self.suppressed_auto_open {
            return;
        }
        let text_empty = self.search.edit.text().trim().is_empty();
        if text_empty {
            if !self.search.history.is_empty() {
                self.open_dropdown_internal(true);
            }
        } else if !desc.completion_suggestions.is_empty() {
            self.open_dropdown_internal(true);
        } else {
            self.close_dropdown_internal(true);
        }
    }

    /// 判断当前是否存在可接受的补全（幽灵后缀或高亮候选项）。
    #[must_use]
    pub fn has_acceptable_completion(&self, desc: &PathPickerDesc) -> bool {
        if self.inline_ghost_suffix(desc).is_some() {
            return true;
        }
        self.dropdown_open
            && self.search.highlighted_index.is_some()
            && self.active_dropdown_mode(desc).is_some()
    }

    /// 接受当前幽灵后缀或高亮候选项（目录补全自动追加分隔符并继续请求下级，不提交）。
    pub fn accept_completion(&mut self, desc: &PathPickerDesc) -> bool {
        self.sync_history_from_desc(desc);
        let selected_item = if self.dropdown_open {
            self.search
                .highlighted_index
                .and_then(|idx| match self.active_dropdown_mode(desc)? {
                    PathPickerDropdownMode::Completion => {
                        desc.completion_suggestions.get(idx).cloned()
                    }
                    PathPickerDropdownMode::History => {
                        self.search.history.get(idx).map(|e| e.query.clone())
                    }
                })
        } else {
            None
        };

        let raw_path = if let Some(item) = selected_item {
            item
        } else if let Some(suffix) = self.inline_ghost_suffix(desc) {
            format!("{}{suffix}", self.search.edit.text())
        } else {
            return false;
        };

        let is_dir = is_directory_candidate(&raw_path) || desc.mode == PathPickerMode::Directory;
        let next_path = if is_dir {
            ensure_trailing_separator(&raw_path)
        } else {
            raw_path
        };

        self.search.edit.set_text(&next_path);
        self.user_selected_suggestion = false;
        self.search.highlighted_index = None;
        self.hovered_index = None;
        self.pending_events
            .push(PathPickerCompletionEvent::TextUpdated(next_path.clone()));
        if is_dir {
            self.pending_events
                .push(PathPickerCompletionEvent::RequestCompletion(next_path));
        }
        true
    }

    /// 确认指定索引的下拉条目（供智能 `Enter` 与指针单击共用）。
    pub fn confirm_item_at(&mut self, desc: &PathPickerDesc, index: usize) -> bool {
        self.sync_history_from_desc(desc);
        let Some(mode) = self.active_dropdown_mode(desc) else {
            return false;
        };
        match mode {
            PathPickerDropdownMode::History => {
                let Some(path) = self.search.history.get(index).map(|e| e.query.clone()) else {
                    return false;
                };
                self.search.edit.set_text(&path);
                self.close_dropdown_internal(true);
                self.push_history(desc, path.clone());
                self.pending_events
                    .push(PathPickerCompletionEvent::TextUpdated(path.clone()));
                self.pending_events
                    .push(PathPickerCompletionEvent::Committed(path));
                true
            }
            PathPickerDropdownMode::Completion => {
                let Some(raw_path) = desc.completion_suggestions.get(index).cloned() else {
                    return false;
                };
                let is_dir = is_directory_candidate(&raw_path);
                if desc.mode == PathPickerMode::Directory || !is_dir {
                    self.search.edit.set_text(&raw_path);
                    self.close_dropdown_internal(true);
                    self.push_history(desc, raw_path.clone());
                    self.pending_events
                        .push(PathPickerCompletionEvent::TextUpdated(raw_path.clone()));
                    self.pending_events
                        .push(PathPickerCompletionEvent::Committed(raw_path));
                } else {
                    // File / SaveFile 模式选中目录候选：填入目录并继续下钻，不提交。
                    let dir_path = ensure_trailing_separator(&raw_path);
                    self.search.edit.set_text(&dir_path);
                    self.user_selected_suggestion = false;
                    self.search.highlighted_index = None;
                    self.hovered_index = None;
                    self.pending_events
                        .push(PathPickerCompletionEvent::TextUpdated(dir_path.clone()));
                    self.pending_events
                        .push(PathPickerCompletionEvent::RequestCompletion(dir_path));
                }
                true
            }
        }
    }

    /// 处理路径选择器补全/历史相关的键盘按键事件，返回是否已消费。
    #[expect(
        clippy::too_many_arguments,
        reason = "按键调度接口直接对齐无头事件字段"
    )]
    pub fn handle_key(
        &mut self,
        desc: &PathPickerDesc,
        key_name: &str,
        shift: bool,
        ctrl: bool,
        alt: bool,
        meta: bool,
        cursor_at_end: bool,
    ) -> bool {
        self.sync_history_from_desc(desc);
        match key_name {
            "Escape" => {
                // 两段式 Esc 退栈（对齐 ADR-0064 SearchBox）：
                // 1) 下拉展开时仅收起下拉并抑制自动重开；
                // 2) 下拉已关闭时透传给外层（例如关闭所在弹窗）。
                if self.dropdown_open && self.active_dropdown_mode(desc).is_some() {
                    self.suppressed_auto_open = true;
                    self.close_dropdown_internal(true);
                    return true;
                }
                self.pending_events
                    .push(PathPickerCompletionEvent::EscapePassthrough);
                false
            }
            "ArrowDown" if !ctrl && !alt && !meta => {
                self.suppressed_auto_open = false;
                self.move_highlight(desc, 1)
            }
            "ArrowUp" if !ctrl && !alt && !meta => {
                self.suppressed_auto_open = false;
                self.move_highlight(desc, -1)
            }
            "Tab" if !ctrl && !alt && !meta && !shift => {
                if self.has_acceptable_completion(desc) {
                    return self.accept_completion(desc);
                }
                if !self.dropdown_open && self.inline_ghost_suffix(desc).is_none() {
                    self.pending_events
                        .push(PathPickerCompletionEvent::FocusBrowseButton);
                    return true;
                }
                false
            }
            "ArrowRight" if !ctrl && !alt && !meta && !shift => {
                if cursor_at_end
                    && (self.inline_ghost_suffix(desc).is_some()
                        || (self.dropdown_open && self.user_selected_suggestion))
                {
                    return self.accept_completion(desc);
                }
                false
            }
            "Delete" if shift && !ctrl && !alt && !meta => {
                if self.dropdown_open
                    && self.active_dropdown_mode(desc) == Some(PathPickerDropdownMode::History)
                    && let Some(idx) = self.search.highlighted_index
                {
                    return self.delete_history_at(desc, idx);
                }
                false
            }
            "Enter" if !ctrl && !alt && !meta => {
                if self.dropdown_open
                    && self.user_selected_suggestion
                    && let Some(idx) = self.search.highlighted_index
                {
                    return self.confirm_item_at(desc, idx);
                }
                let current = self.search.edit.text().to_owned();
                self.close_dropdown_internal(true);
                self.push_history(desc, current.clone());
                self.pending_events
                    .push(PathPickerCompletionEvent::Committed(current));
                true
            }
            _ => false,
        }
    }

    fn move_highlight(&mut self, desc: &PathPickerDesc, delta: isize) -> bool {
        let len = match self.active_dropdown_mode(desc) {
            Some(PathPickerDropdownMode::Completion) => desc.completion_suggestions.len(),
            Some(PathPickerDropdownMode::History) => self.search.history.len(),
            None => 0,
        };
        if len == 0 {
            return false;
        }
        if !self.dropdown_open {
            self.open_dropdown_internal(true);
            let idx = if delta >= 0 { 0 } else { len - 1 };
            self.search.highlighted_index = Some(idx);
            self.user_selected_suggestion = true;
            return true;
        }
        let next = match self.search.highlighted_index {
            None => {
                if delta >= 0 {
                    0
                } else {
                    len - 1
                }
            }
            Some(cur) => {
                if delta >= 0 {
                    (cur + 1) % len
                } else if cur == 0 {
                    len - 1
                } else {
                    cur - 1
                }
            }
        };
        self.search.highlighted_index = Some(next);
        self.user_selected_suggestion = true;
        true
    }

    fn open_dropdown_internal(&mut self, emit_event: bool) {
        let changed = !self.dropdown_open;
        self.dropdown_open = true;
        self.search.open = true;
        if changed && emit_event {
            self.pending_events
                .push(PathPickerCompletionEvent::DropdownToggled(true));
        }
    }

    fn close_dropdown_internal(&mut self, emit_event: bool) {
        let changed = self.dropdown_open;
        self.dropdown_open = false;
        self.search.open = false;
        self.search.highlighted_index = None;
        self.user_selected_suggestion = false;
        self.hovered_index = None;
        if changed && emit_event {
            self.pending_events
                .push(PathPickerCompletionEvent::DropdownToggled(false));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ControlState;
    use crate::button::emit_button;

    #[test]
    fn validate_path_accepts_valid_windows_and_posix_paths() {
        assert_eq!(validate_path(r"C:\Program Files\MyApp"), Ok(()));
        assert_eq!(validate_path(r"D:/Games/Sandbox"), Ok(()));
        assert_eq!(validate_path("/usr/local/share/myapp"), Ok(()));
        assert_eq!(validate_path("./relative/path"), Ok(()));
        assert_eq!(validate_path("../parent/dir"), Ok(()));
        assert_eq!(validate_path(r"\\server\share\folder"), Ok(()));
    }

    #[test]
    fn validate_path_rejects_empty_illegal_chars_and_reserved_names() {
        assert_eq!(validate_path(""), Err(PathValidationError::Empty));
        assert_eq!(validate_path("   \t  "), Err(PathValidationError::Empty));
        assert_eq!(
            validate_path("C:\\bad\0path"),
            Err(PathValidationError::ControlCharacter)
        );
        assert_eq!(
            validate_path("C:\\foo<bar>"),
            Err(PathValidationError::InvalidCharacter('<'))
        );
        assert_eq!(
            validate_path("C:\\foo:bar"),
            Err(PathValidationError::InvalidCharacter(':'))
        );
        assert_eq!(
            validate_path("C:\\folder \\sub"),
            Err(PathValidationError::TrailingDotOrSpace)
        );
        assert_eq!(
            validate_path("C:\\folder.\\sub"),
            Err(PathValidationError::TrailingDotOrSpace)
        );
        assert_eq!(
            validate_path(r"C:\Users\CON\app"),
            Err(PathValidationError::ReservedDeviceName("CON".to_owned()))
        );
        assert_eq!(
            validate_path("/tmp/nul.txt"),
            Err(PathValidationError::ReservedDeviceName("NUL".to_owned()))
        );
        assert_eq!(
            validate_path(r"D:\com1\data"),
            Err(PathValidationError::ReservedDeviceName("COM1".to_owned()))
        );
    }

    #[test]
    fn append_subdir_if_missing_handles_windows_posix_and_deduplication() {
        assert_eq!(
            append_subdir_if_missing(r"C:\Program Files", "MyApp"),
            r"C:\Program Files\MyApp"
        );
        assert_eq!(
            append_subdir_if_missing(r"C:\Program Files\", "MyApp"),
            r"C:\Program Files\MyApp"
        );
        assert_eq!(
            append_subdir_if_missing(r"C:\Program Files\MyApp", "MyApp"),
            r"C:\Program Files\MyApp"
        );
        assert_eq!(
            append_subdir_if_missing(r"C:\Program Files\myapp\", "MyApp"),
            r"C:\Program Files\myapp"
        );
        assert_eq!(append_subdir_if_missing(r"C:\", "MyApp"), r"C:\MyApp");
        assert_eq!(
            append_subdir_if_missing("/opt/apps", "MyApp"),
            "/opt/apps/MyApp"
        );
        assert_eq!(
            append_subdir_if_missing("/opt/apps/MyApp/", "MyApp"),
            "/opt/apps/MyApp"
        );
        assert_eq!(append_subdir_if_missing("/", "MyApp"), "/MyApp");
        assert_eq!(append_subdir_if_missing("", "MyApp"), "");
    }

    #[test]
    fn desc_effective_validation_and_compact_browse_button() {
        let picker =
            PathPickerDesc::directory(r"C:\Apps\Demo").with_helper_text("Install destination");
        assert_eq!(
            picker.effective_validation(r"C:\Apps\Demo"),
            (
                ValidationState::None,
                Some("Install destination".to_owned())
            )
        );
        let (state, msg) = picker.effective_validation(r"C:\Bad*Dir");
        assert_eq!(state, ValidationState::Error);
        assert!(msg.as_deref().is_some_and(|m| m.contains("'*'")));

        let overridden = picker.clone().with_error_text("Directory is not writable");
        assert_eq!(
            overridden.effective_validation(r"C:\Apps\Demo"),
            (
                ValidationState::Error,
                Some("Directory is not writable".to_owned())
            )
        );

        let btn = picker.browse_button_desc();
        assert_eq!(btn.shadow, 0.0);
        assert_eq!(btn.rect.width(), PATH_PICKER_BROWSE_BUTTON_WIDTH);
        assert_eq!(btn.rect.height(), INPUT_HEIGHT);
        assert_eq!(btn.shell_icon, Some(FluentIcon::MoreHorizontal));
        assert!(btn.label.is_empty());
        assert_eq!(btn.effective_accessible_name(), "Browse...");
    }

    #[test]
    fn save_file_mode_allow_empty_and_reserve_helper_height_defaults_and_builders() {
        let picker = PathPickerDesc::save_file("");
        assert_eq!(picker.mode, PathPickerMode::SaveFile);
        assert_eq!(picker.placeholder, "Save file as...");
        assert!(!picker.allow_empty);
        assert!(!picker.reserve_helper_height);
        assert_eq!(
            picker.effective_validation(""),
            (
                ValidationState::Error,
                Some("Path cannot be empty".to_owned())
            )
        );

        let optional = picker
            .with_allow_empty(true)
            .with_reserve_helper_height(true)
            .with_helper_text("Optional export file");
        assert!(optional.allow_empty);
        assert!(optional.reserve_helper_height);
        assert_eq!(
            optional.effective_validation(""),
            (
                ValidationState::None,
                Some("Optional export file".to_owned())
            )
        );
        assert_eq!(
            optional.effective_validation("   \t "),
            (
                ValidationState::None,
                Some("Optional export file".to_owned())
            )
        );
        // 即使允许空路径，非空但非法字符的路径仍应报错。
        let (state, msg) = optional.effective_validation(r"C:\out<bad>.zip");
        assert_eq!(state, ValidationState::Error);
        assert_eq!(msg.as_deref(), Some("Path contains invalid character '<'"));
    }

    #[test]
    fn labels_format_all_five_validation_errors_and_preserve_custom_overrides() {
        let custom = PathPickerLabels {
            placeholder_directory: "Choose directory".to_owned(),
            placeholder_file: "Choose file".to_owned(),
            placeholder_save_file: "Choose save target".to_owned(),
            browse_label: "Locate...".to_owned(),
            browse_tooltip: "Locate path".to_owned(),
            error_empty: "Empty path".to_owned(),
            error_control_character: "Control char found".to_owned(),
            error_invalid_character: "Bad char [{ch}]".to_owned(),
            error_trailing_dot_or_space: "Trailing dot/space".to_owned(),
            error_reserved_device_name: "Reserved [{name}]".to_owned(),
            ..PathPickerLabels::default()
        };

        assert_eq!(
            custom.format_validation_error(&PathValidationError::Empty),
            "Empty path"
        );
        assert_eq!(
            custom.format_validation_error(&PathValidationError::ControlCharacter),
            "Control char found"
        );
        assert_eq!(
            custom.format_validation_error(&PathValidationError::InvalidCharacter('?')),
            "Bad char [?]"
        );
        assert_eq!(
            custom.format_validation_error(&PathValidationError::TrailingDotOrSpace),
            "Trailing dot/space"
        );
        assert_eq!(
            custom.format_validation_error(&PathValidationError::ReservedDeviceName(
                "NUL".to_owned()
            )),
            "Reserved [NUL]"
        );

        // 未显式覆写占位符与 tooltip 时，注入 labels 应同步更新。
        let localized = PathPickerDesc::save_file("").with_labels(custom.clone());
        assert!(localized.has_custom_labels());
        assert_eq!(localized.placeholder, "Choose save target");
        assert_eq!(localized.browse_tooltip, "Locate path");
        assert_eq!(
            localized.effective_validation(""),
            (ValidationState::Error, Some("Empty path".to_owned()))
        );
        assert_eq!(
            localized.effective_validation(r"C:\Users\NUL\out.txt"),
            (ValidationState::Error, Some("Reserved [NUL]".to_owned()))
        );

        // 显式覆写的占位符与 tooltip 应在注入 labels 后保持原样。
        let kept = PathPickerDesc::file("")
            .with_placeholder("Custom package path")
            .with_browse_tooltip("Pick package")
            .with_labels(custom);
        assert_eq!(kept.placeholder, "Custom package path");
        assert_eq!(kept.browse_tooltip, "Pick package");
    }

    #[test]
    fn normalize_path_input_strips_quotes_whitespace_and_newlines_safely() {
        assert_eq!(
            normalize_path_input("  \"C:\\Program Files\\My App\\demo.exe\"  \r\n"),
            r"C:\Program Files\My App\demo.exe"
        );
        assert_eq!(
            normalize_path_input("  '/Users/alice/My Docs/report.pdf'\n"),
            "/Users/alice/My Docs/report.pdf"
        );
        // 保留路径内部单引号与空格。
        assert_eq!(
            normalize_path_input(r"C:\Users\O'Brien\My Docs\file.txt"),
            r"C:\Users\O'Brien\My Docs\file.txt"
        );
        // 不成对引号不剥离也不 panic。
        assert_eq!(normalize_path_input("\""), "\"");
        assert_eq!(normalize_path_input("'"), "'");
        assert_eq!(normalize_path_input(r#""C:\unclosed"#), r#""C:\unclosed"#);
        // 空引号与纯空白折叠为空串。
        assert_eq!(normalize_path_input("\"\""), "");
        assert_eq!(normalize_path_input("''"), "");
        assert_eq!(normalize_path_input("  \r\n\t  "), "");
        // 剥离引号内首尾空白。
        assert_eq!(
            normalize_path_input("  '  /opt/my app  ' \r\n"),
            "/opt/my app"
        );
    }

    #[test]
    fn browse_button_compact_and_expanded_variants_and_hysteresis() {
        let picker =
            PathPickerDesc::directory(r"C:\Apps").with_browse_tooltip("Choose destination folder");

        let compact = picker.browse_button_desc_for_compact(true);
        assert_eq!(compact.rect.width(), PATH_PICKER_BROWSE_BUTTON_WIDTH);
        assert_eq!(compact.rect.height(), INPUT_HEIGHT);
        assert!(compact.label.is_empty());
        assert_eq!(compact.shell_icon, Some(FluentIcon::MoreHorizontal));
        assert_eq!(
            compact.effective_accessible_name(),
            "Choose destination folder"
        );
        let out = emit_button(1, &compact, ControlState::default(), &mut []);
        assert_eq!(
            out.a11y.as_ref().map(|node| node.label.as_str()),
            Some("Choose destination folder")
        );

        let expanded = picker.browse_button_desc_for_compact(false);
        assert_eq!(expanded.label, "Browse...");
        assert_eq!(expanded.shell_icon, Some(FluentIcon::FolderOpen));
        assert_eq!(expanded.rect.height(), INPUT_HEIGHT);
        assert_eq!(
            expanded.effective_accessible_name(),
            "Choose destination folder"
        );

        // 宽窄滞回区间（340px..360px）保持上一态，防临界震荡。
        assert!(resolve_path_picker_compact(339.0, false));
        assert!(!resolve_path_picker_compact(360.0, true));
        assert!(resolve_path_picker_compact(350.0, true));
        assert!(!resolve_path_picker_compact(350.0, false));
        assert!(resolve_path_picker_compact(0.0, true));
        assert!(!resolve_path_picker_compact(f32::NAN, false));
    }

    #[test]
    fn path_picker_exposes_container_and_child_a11y_nodes() {
        let desc = PathPickerDesc::directory("/tmp/demo")
            .with_placeholder("Workspace root")
            .with_browse_tooltip("Choose folder");
        let rect = Rect::new(0.0, 0.0, 320.0, 32.0);
        let root_key = 42;
        let container = desc.a11y_node(root_key, rect, "/tmp/demo");
        assert_eq!(container.role, Role::Group);
        assert_eq!(container.label, "Workspace root");
        assert_eq!(container.value, "/tmp/demo");
        assert_eq!(
            container.active_descendant,
            Some(PathPickerDesc::input_key(root_key))
        );
        assert!(container.focusable);

        let children = desc.sub_a11y_nodes(root_key, rect, "/tmp/demo");
        assert_eq!(children.len(), 2);
        assert_eq!(children[0].1.role, Role::TextInput);
        assert!(children[0].1.actions.contains(A11yAction::SetValue));
        assert!(children[0].1.actions.contains(A11yAction::Focus));
        assert_eq!(children[1].1.role, Role::Button);
        assert_eq!(children[1].1.label, "Choose folder");
        assert!(children[1].1.actions.contains(A11yAction::Click));
    }

    #[test]
    fn drop_zone_builders_extension_matching_and_narrow_label_priority() {
        let picker = PathPickerDesc::file("")
            .with_description("Custom tool")
            .with_accept_extensions([".EXE", "  bat ", "tar.gz", "exe"]);
        assert_eq!(picker.description.as_deref(), Some("Custom tool"));
        assert_eq!(picker.accept_extensions, vec!["exe", "bat", "tar.gz"]);
        assert!(picker.drop_enabled);
        assert!(picker.accepts_external_drop());

        assert!(picker.matches_extension(Path::new(r"C:\Tools\app.exe")));
        assert!(picker.matches_extension(Path::new("/usr/bin/run.BAT")));
        assert!(picker.matches_extension(Path::new("/tmp/archive.tar.gz")));
        assert!(!picker.matches_extension(Path::new("/tmp/archive.zip")));
        assert!(!picker.matches_extension(Path::new("/tmp/no_ext")));

        // 禁用、只读或显式关闭拖放均不得接收外部拖入。
        assert!(!picker.clone().with_disabled(true).accepts_external_drop());
        assert!(!picker.clone().with_read_only(true).accepts_external_drop());
        assert!(
            !picker
                .clone()
                .with_drop_enabled(false)
                .accepts_external_drop()
        );

        // 宽宽度待命态展示「摘要 · 引导文案」，窄宽度优先保引导文案。
        let wide = picker.format_drop_zone_label(&PathPickerDropVisualState::Standby, 320.0);
        assert_eq!(wide, "Custom tool · Drop a file here");
        let narrow = picker.format_drop_zone_label(&PathPickerDropVisualState::Standby, 180.0);
        assert_eq!(narrow, "Drop a file here");

        // 拒绝态展示本地化原因。
        let reject_ext = picker.format_drop_zone_label(
            &PathPickerDropVisualState::HoverReject(PathPickerDropRejection::UnsupportedExtension(
                vec!["exe".to_owned(), "bat".to_owned()],
            )),
            320.0,
        );
        assert_eq!(reject_ext, "Unsupported file type (.exe, .bat)");
    }

    #[test]
    fn drop_zone_keeps_24_state_primitive_count_constant_and_exact_input_height() {
        use crate::PointerPhase;

        let picker = PathPickerDesc::directory("").with_description("Workspace");
        for state in [
            PathPickerDropVisualState::Standby,
            PathPickerDropVisualState::HoverAccept,
            PathPickerDropVisualState::HoverReject(PathPickerDropRejection::RequiresDirectory),
        ] {
            let mut dz = picker.drop_zone_desc(state);
            dz.rect = Rect::new(0.0, 0.0, 320.0, INPUT_HEIGHT);
            assert_eq!(dz.rect.height(), 32.0);
            let mut counts = Vec::new();
            for phase in [
                PointerPhase::Idle,
                PointerPhase::Hovered,
                PointerPhase::Pressed,
            ] {
                for focused in [false, true] {
                    for disabled in [false, true] {
                        for selected in [false, true] {
                            let control = ControlState {
                                phase,
                                focused,
                                focus_visible: focused,
                                disabled,
                                selected,
                            };
                            let out = emit_path_picker_drop_zone(1, &dz, control, &mut []);
                            counts.push(out.primitives.len());
                        }
                    }
                }
            }
            assert_eq!(counts.len(), 24);
            let first = counts[0];
            assert!(
                first > 1,
                "drop zone should emit background + dashed border"
            );
            assert!(
                counts.iter().all(|&c| c == first),
                "drop zone 24-state primitive count must stay constant: {counts:?}"
            );
        }

        // 双行高度（>= 48px）与阶段 1 虚线外框均保持 24-state 图元数恒定。
        let mut dz_tall = picker.drop_zone_desc(PathPickerDropVisualState::HoverAccept);
        dz_tall.rect = Rect::new(0.0, 0.0, 320.0, 52.0);
        let (top, bottom) = dz_tall.resolved_two_line_labels();
        assert_eq!(top.as_deref(), Some("Workspace"));
        assert_eq!(bottom, "Release to fill folder path");

        let mut outline = picker.standby_outline_desc();
        outline.rect = Rect::new(0.0, 0.0, 320.0, INPUT_HEIGHT);
        let mut outline_counts = Vec::new();
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let control = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        let out = emit_path_picker_standby_outline(&outline, control);
                        assert!(out.hit.is_none());
                        outline_counts.push(out.primitives.len());
                    }
                }
            }
        }
        assert_eq!(outline_counts.len(), 24);
        assert!(outline_counts[0] > 0);
        assert!(outline_counts.iter().all(|&c| c == outline_counts[0]));

        // 别名构建器与主构建器保持等价。
        let alias = PathPickerDesc::directory("")
            .with_drop_description("Output folder")
            .with_accept_drop(false);
        assert_eq!(alias.description.as_deref(), Some("Output folder"));
        assert!(!alias.drop_enabled);
        assert!(!alias.accepts_external_drop());
    }

    #[test]
    fn path_picker_prefilters_standby_by_payload_acceptance_and_silences_non_data_drags() {
        use unbound_workspace::{
            ActiveDragKind, DragGuardPhase, DragPathEntry, NodeId, SlotId, WindowId,
        };

        let dir_picker = PathPickerDesc::directory(r"C:\Work");
        let png_picker = PathPickerDesc::file(r"C:\Work\a.png").with_accept_extensions(["png"]);

        let make_drag =
            |payload: DragPayloadSummary, guard_phase: DragGuardPhase| GlobalDragState {
                kind: ActiveDragKind::DataDrag {
                    source_window: Some(WindowId::new(0)),
                    is_external: false,
                },
                generation: 1,
                payload: Some(payload),
                guard_phase,
                ..GlobalDragState::new()
            };

        // 1. Arming 态起拖即亮：目录载荷令目录框立即进入 Standby，文件框保持 Normal，悬停时才 HoverReject。
        let dir_drag = make_drag(
            DragPayloadSummary::from_directory(r"Z:\Assets\refs"),
            DragGuardPhase::Arming,
        );
        assert_eq!(
            dir_picker.evaluate_drag_acceptance(dir_drag.payload().unwrap()),
            DropAcceptance::Compatible
        );
        assert_eq!(
            dir_picker.resolve_drop_visual_state(&dir_drag, false, false),
            PathPickerDropVisualState::Standby
        );
        assert_eq!(
            dir_picker.resolve_drop_visual_state(&dir_drag, true, false),
            PathPickerDropVisualState::HoverAccept
        );
        assert!(
            png_picker
                .evaluate_drag_acceptance(dir_drag.payload().unwrap())
                .is_incompatible()
        );
        assert_eq!(
            png_picker.resolve_drop_visual_state(&dir_drag, false, false),
            PathPickerDropVisualState::Normal
        );
        assert_eq!(
            png_picker.resolve_drop_visual_state(&dir_drag, true, false),
            PathPickerDropVisualState::HoverReject(PathPickerDropRejection::RequiresFile)
        );

        // 2. OS 异步探盘未完成前返回 Optimistic，阶段 1 乐观进入 Standby。
        let pending_drag = make_drag(
            DragPayloadSummary::from_files([DragPathEntry::unknown(r"Z:\pending_item")])
                .with_probe_pending(true),
            DragGuardPhase::Armed,
        );
        assert_eq!(
            dir_picker.evaluate_drag_acceptance(pending_drag.payload().unwrap()),
            DropAcceptance::Optimistic
        );
        assert_eq!(
            dir_picker.resolve_drop_visual_state(&pending_drag, false, false),
            PathPickerDropVisualState::Standby
        );

        // 3. 多选、非文件载荷与扩展名不符：阶段 1 全部保持 Normal，悬停返回对应 HoverReject。
        let multi_drag = make_drag(
            DragPayloadSummary::from_files([
                DragPathEntry::file(r"Z:\a.png"),
                DragPathEntry::file(r"Z:\b.png"),
            ]),
            DragGuardPhase::Armed,
        );
        assert_eq!(
            png_picker.resolve_drop_visual_state(&multi_drag, false, false),
            PathPickerDropVisualState::Normal
        );
        assert_eq!(
            png_picker.resolve_drop_visual_state(&multi_drag, true, false),
            PathPickerDropVisualState::HoverReject(PathPickerDropRejection::MultipleItems)
        );

        let wrong_ext_drag = make_drag(
            DragPayloadSummary::from_files([DragPathEntry::file(r"Z:\notes.txt")]),
            DragGuardPhase::Armed,
        );
        assert_eq!(
            png_picker.resolve_drop_visual_state(&wrong_ext_drag, false, false),
            PathPickerDropVisualState::Normal
        );
        assert_eq!(
            png_picker.resolve_drop_visual_state(&wrong_ext_drag, true, false),
            PathPickerDropVisualState::HoverReject(PathPickerDropRejection::UnsupportedExtension(
                vec!["png".to_owned()]
            ))
        );

        let non_file_drag = make_drag(
            DragPayloadSummary::new().with_custom_namespace("app.asset/tag"),
            DragGuardPhase::Armed,
        );
        assert_eq!(
            dir_picker.resolve_drop_visual_state(&non_file_drag, false, false),
            PathPickerDropVisualState::Normal
        );
        assert_eq!(
            dir_picker.resolve_drop_visual_state(&non_file_drag, true, false),
            PathPickerDropVisualState::HoverReject(PathPickerDropRejection::NonLocalPayload)
        );

        // 4. 模态阻断与 5 类非 DataDrag 拖拽一律绝对静默。
        assert_eq!(
            dir_picker.resolve_drop_visual_state(&dir_drag, true, true),
            PathPickerDropVisualState::Normal
        );
        for non_data_kind in [
            ActiveDragKind::TabDrag {
                source_window: WindowId::new(0),
                slot_id: SlotId::new(1),
                duplicate: false,
            },
            ActiveDragKind::WindowDrag {
                source_window: WindowId::new(0),
                dockable: true,
            },
            ActiveDragKind::SplitResizeDrag {
                window_id: WindowId::new(0),
                split_id: NodeId::new(1),
                divider_index: 0,
            },
            ActiveDragKind::MarqueeSelect {
                window_id: WindowId::new(0),
                region_id: 1,
            },
            ActiveDragKind::ItemReorder {
                window_id: WindowId::new(0),
                list_id: 1,
                item_id: 2,
            },
        ] {
            let state = GlobalDragState {
                kind: non_data_kind,
                payload: Some(DragPayloadSummary::from_directory(r"Z:\Assets\refs")),
                ..GlobalDragState::new()
            };
            assert_eq!(
                dir_picker.resolve_drop_visual_state(&state, false, false),
                PathPickerDropVisualState::Normal
            );
            assert_eq!(
                dir_picker.resolve_drop_visual_state(&state, true, false),
                PathPickerDropVisualState::Normal
            );
        }
    }

    #[test]
    fn enhanced_static_validation_rejects_incomplete_drive_unc_bare_text_and_file_constraints() {
        // 1. 不完整 Windows 盘符与不完整 UNC（即使在 syntax_only 下也拒绝）。
        assert_eq!(
            validate_path("Z:"),
            Err(PathValidationError::IncompleteDrivePath)
        );
        assert_eq!(
            validate_path("Z:foo"),
            Err(PathValidationError::IncompleteDrivePath)
        );
        assert_eq!(
            validate_path(r"\\"),
            Err(PathValidationError::IncompleteUncPath)
        );
        assert_eq!(
            validate_path(r"\\server"),
            Err(PathValidationError::IncompleteUncPath)
        );
        assert_eq!(
            validate_path(r"\\server\"),
            Err(PathValidationError::IncompleteUncPath)
        );
        assert_eq!(validate_path(r"\\server\share"), Ok(()));
        assert_eq!(validate_path(r"Z:\"), Ok(()));
        assert_eq!(validate_path("Z:/"), Ok(()));

        // 2. PathPickerDesc 默认 require_absolute: true，拦截裸乱码与相对路径。
        let dir_picker = PathPickerDesc::directory("");
        assert!(dir_picker.require_absolute);
        for bad in [
            "asdfgh",
            "12345",
            "./relative/path",
            "../parent/dir",
            "foo/bar",
        ] {
            let (state, msg) = dir_picker.effective_validation(bad);
            assert_eq!(state, ValidationState::Error, "expected error for {bad:?}");
            assert!(msg.is_some());
        }
        for good in [
            r"C:\",
            "D:/Games/Sandbox",
            "/usr/local/share",
            "~/Documents",
            r"~\Documents",
            r"\\server\share\folder",
        ] {
            let (state, _) = dir_picker.effective_validation(good);
            assert_eq!(state, ValidationState::None, "expected valid for {good:?}");
        }

        // 3. `.with_allow_relative(true)` 显式放行相对路径，但仍拦截不完整盘符与不完整 UNC。
        let rel_picker = PathPickerDesc::directory("").with_allow_relative(true);
        assert!(!rel_picker.require_absolute);
        assert_eq!(
            rel_picker.effective_validation("./relative/path").0,
            ValidationState::None
        );
        assert_eq!(
            rel_picker.effective_validation("../parent/dir").0,
            ValidationState::None
        );
        assert_eq!(
            rel_picker.effective_validation("Z:").0,
            ValidationState::Error
        );
        assert_eq!(
            rel_picker.effective_validation(r"\\server").0,
            ValidationState::Error
        );

        // 4. File / SaveFile 模式拒绝末尾分隔符并校验 accept_extensions 白名单。
        for mode in [PathPickerMode::File, PathPickerMode::SaveFile] {
            let file_picker = PathPickerDesc::new("")
                .with_mode(mode)
                .with_accept_extensions(["png", ".tar.gz"]);
            assert_eq!(
                file_picker.effective_validation(r"C:\Images\").0,
                ValidationState::Error
            );
            assert_eq!(
                file_picker.effective_validation("/tmp/dir/").0,
                ValidationState::Error
            );
            let (ext_state, ext_msg) = file_picker.effective_validation(r"C:\Images\photo.jpg");
            assert_eq!(ext_state, ValidationState::Error);
            assert!(
                ext_msg
                    .as_deref()
                    .is_some_and(|m| m.contains(".png") && m.contains(".tar.gz"))
            );
            assert_eq!(
                file_picker.effective_validation(r"C:\Images\photo.PNG").0,
                ValidationState::None
            );
            assert_eq!(
                file_picker.effective_validation("/tmp/release.tar.gz").0,
                ValidationState::None
            );
        }

        // 5. PathPickerDesc 生成的 TextInputDesc 默认启用尾部单色校验状态图标。
        let input_desc = dir_picker.text_input_desc("asdfgh");
        assert!(input_desc.show_validation_icon);
        assert_eq!(input_desc.validation, ValidationState::Error);
    }

    #[test]
    fn history_inline_delete_clear_all_and_undo_buffer_roundtrip() {
        let desc = PathPickerDesc::directory("").with_max_history_entries(8);
        let mut state = PathPickerCompletionState::new();
        state.push_history(&desc, "/gamma");
        state.push_history(&desc, "/beta");
        state.push_history(&desc, "/alpha");
        state.on_focus_gained(&desc, "");

        // 历史列表每项带显式单条删除标记，底栏提供清空全部按钮。
        let (mode, items) = state.dropdown_items(&desc);
        assert_eq!(mode, Some(PathPickerDropdownMode::History));
        assert_eq!(items.len(), 3);
        assert!(items.iter().all(|item| item.removable));
        let footer = state.dropdown_footer(&desc).expect("clear all footer");
        assert_eq!(
            footer.action_label.as_deref(),
            Some(desc.labels.history_clear_all.as_str())
        );

        // 单条删除进入撤销缓冲并保持历史项有序。
        assert!(state.delete_history_at(&desc, 1));
        assert_eq!(
            state
                .search
                .history
                .iter()
                .map(|e| e.query.as_str())
                .collect::<Vec<_>>(),
            vec!["/alpha", "/gamma"]
        );
        assert!(state.has_history_undo());
        let undo_footer = state.dropdown_footer(&desc).expect("undo footer");
        assert_eq!(
            undo_footer.action_label.as_deref(),
            Some(desc.labels.history_undo.as_str())
        );
        assert_eq!(
            undo_footer.caption.as_deref(),
            Some(desc.labels.history_removed_notice.as_str())
        );

        // 撤销恢复被删条目并清空撤销缓冲。
        assert!(state.undo_history_delete(&desc));
        assert_eq!(
            state
                .search
                .history
                .iter()
                .map(|e| e.query.as_str())
                .collect::<Vec<_>>(),
            vec!["/alpha", "/beta", "/gamma"]
        );
        assert!(!state.has_history_undo());

        // 清空全部后历史为空，但下拉保持展开以展示撤销缓冲条。
        assert!(state.clear_history(&desc));
        assert!(state.search.history.is_empty());
        assert!(state.has_history_undo());
        assert_eq!(
            state.active_dropdown_mode(&desc),
            Some(PathPickerDropdownMode::History)
        );
        let cleared_footer = state.dropdown_footer(&desc).expect("cleared undo footer");
        assert_eq!(
            cleared_footer.caption.as_deref(),
            Some(desc.labels.history_cleared_notice.as_str())
        );
        assert_eq!(
            cleared_footer.action_label.as_deref(),
            Some(desc.labels.history_undo.as_str())
        );

        // 再次撤销完整恢复历史。
        assert!(state.undo_history_delete(&desc));
        assert_eq!(state.search.history.len(), 3);
        assert!(!state.has_history_undo());
    }
}
