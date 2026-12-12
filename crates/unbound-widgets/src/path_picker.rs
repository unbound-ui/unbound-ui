//! 通用路径/文件夹选择输入组件（[`PathPickerDesc`]）与跨平台路径校验辅助函数。
//!
//! 适用于任何需要选择本地文件或目录的表单场景（安装目录、导出路径、工作区根目录等）：
//! - 左侧为支持手动编辑的 [`TextInputDesc`]，内置路径有效性校验状态与错误/提示文案；
//! - 右侧为紧凑的省略号（`...` / [`FluentIcon::MoreHorizontal`]）触发按钮，占用空间极小；
//! - 提供零 I/O 纯函数 [`validate_path`]（跨平台路径合法性检查）与
//!   [`append_subdir_if_missing`]（选中目录末尾缺省子目录名时自动补全）。

use unbound_icons::FluentIcon;
use unbound_math::Rect;
use unbound_theme::CornerRole;
use unbound_theme::typography::geometry::INPUT_HEIGHT;

use crate::button::{ButtonDesc, ButtonSize, ButtonVariant};
use crate::text_input::{TextInputDesc, ValidationState};

/// 紧凑浏览按钮（`...`）的默认宽度（逻辑像素）。
pub const PATH_PICKER_BROWSE_BUTTON_WIDTH: f32 = 32.0;

/// 路径输入框与右侧 `...` 浏览按钮之间的默认水平间距（逻辑像素）。
pub const PATH_PICKER_GAP: f32 = 6.0;

/// 路径选择模式：选择目录或选择文件。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PathPickerMode {
    /// 选择文件夹/目录路径。
    #[default]
    Directory,
    /// 选择单个文件路径。
    File,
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
}

impl PathValidationError {
    /// 返回面向用户的英文错误提示文案。
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::Empty => "Path cannot be empty".to_owned(),
            Self::ControlCharacter => "Path contains control characters".to_owned(),
            Self::InvalidCharacter(ch) => format!("Path contains invalid character '{ch}'"),
            Self::TrailingDotOrSpace => "Path segment cannot end with a space or period".to_owned(),
            Self::ReservedDeviceName(name) => {
                format!("Path contains reserved device name '{name}'")
            }
        }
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

    /// 返回当前校验错误文案；有效时返回 `None`。
    #[must_use]
    pub fn error_message(&self) -> Option<String> {
        match self {
            Self::Valid => None,
            Self::Empty => Some(PathValidationError::Empty.message()),
            Self::Invalid(err) => Some(err.message()),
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

/// 跨平台静态路径合法性校验（零磁盘 I/O）。
///
/// 校验规则涵盖：
/// 1. 拒绝空路径与纯空白路径；
/// 2. 拒绝 ASCII 控制字符与 NUL 字节（`< 0x20`）；
/// 3. 拒绝跨平台非法字符（`<`, `>`, `"`, `|`, `?`, `*`）以及非盘符位置的冒号 `:`；
/// 4. 拒绝分段末尾带空格或点号（保留 `.` 与 `..` 相对导航分段）；
/// 5. 拒绝 Windows 保留设备名（`CON`/`PRN`/`AUX`/`NUL`/`COM1..9`/`LPT1..9`）。
pub fn validate_path(path: &str) -> Result<(), PathValidationError> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err(PathValidationError::Empty);
    }

    let rest = if has_windows_drive_prefix(trimmed) {
        &trimmed[2..]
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

    Ok(())
}

/// 校验路径并返回结构化 [`PathValidationStatus`]。
#[must_use]
pub fn evaluate_path_status(path: &str) -> PathValidationStatus {
    match validate_path(path) {
        Ok(()) => PathValidationStatus::Valid,
        Err(PathValidationError::Empty) => PathValidationStatus::Empty,
        Err(err) => PathValidationStatus::Invalid(err),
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
/// 组合了可手动编辑的路径 [`TextInputDesc`]、内置路径校验提示文案与右侧紧凑 `...` 浏览按钮。
/// 宿主可通过 `ViewBuilder::path_picker` / `path_picker_bound` / `path_picker_action` 直接声明。
#[derive(Clone, Debug, PartialEq)]
pub struct PathPickerDesc {
    /// 组件矩形（在 Taffy 声明式布局中可保持 `Rect::ZERO`）。
    pub rect: Rect,
    /// 当前路径文本值。
    pub value: String,
    /// 路径为空时显示的占位提示文本。
    pub placeholder: String,
    /// 选择模式（目录或文件）。
    pub mode: PathPickerMode,
    /// 是否禁用整个路径选择器。
    pub disabled: bool,
    /// 是否禁止手动键盘输入（仍允许通过浏览按钮更新）。
    pub read_only: bool,
    /// 是否启用内置跨平台路径有效性自动校验（默认 `true`）。
    pub auto_validate: bool,
    /// 外部显式指定的校验视觉态（为 [`ValidationState::None`] 且开启 `auto_validate` 时自动推导）。
    pub validation: ValidationState,
    /// 外部显式指定的错误提示文本（优先级高于内置校验错误文案）。
    pub error_text: Option<String>,
    /// 路径合法时展示的可选辅助说明文本。
    pub helper_text: Option<String>,
    /// 浏览按钮的无障碍/提示文案（默认 `"Browse..."`）。
    pub browse_tooltip: String,
    /// 右侧紧凑 `...` 浏览按钮的宽度（逻辑像素，默认 `32.0`）。
    pub browse_button_width: f32,
    /// 输入框与浏览按钮之间的间距（逻辑像素，默认 `6.0`）。
    pub gap: f32,
    /// 圆角半径（逻辑像素，默认 `4.0`）。
    pub radius: f32,
    /// 绘制深度键。
    pub z: u16,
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
        Self {
            rect: Rect::ZERO,
            value: value.into(),
            placeholder: "Select a folder...".to_owned(),
            mode: PathPickerMode::Directory,
            disabled: false,
            read_only: false,
            auto_validate: true,
            validation: ValidationState::None,
            error_text: None,
            helper_text: None,
            browse_tooltip: "Browse...".to_owned(),
            browse_button_width: PATH_PICKER_BROWSE_BUTTON_WIDTH,
            gap: PATH_PICKER_GAP,
            radius: CornerRole::Control.base_radius(),
            z: 700,
        }
    }

    /// 构造目录选择器快捷预设。
    #[must_use]
    pub fn directory(value: impl Into<String>) -> Self {
        Self::new(value)
            .with_mode(PathPickerMode::Directory)
            .with_placeholder("Select a folder...")
    }

    /// 构造文件选择器快捷预设。
    #[must_use]
    pub fn file(value: impl Into<String>) -> Self {
        Self::new(value)
            .with_mode(PathPickerMode::File)
            .with_placeholder("Select a file...")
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

    /// 设置路径选择模式（目录或文件）。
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

    /// 设置浏览按钮提示文案。
    #[must_use]
    pub fn with_browse_tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.browse_tooltip = tooltip.into();
        self
    }

    /// 自定义右侧 `...` 浏览按钮宽度（最小钳制至 `24.0`）。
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

    /// 派生内部路径输入框的确定性子节点键。
    #[must_use]
    pub const fn input_key(root_key: u64) -> u64 {
        root_key ^ 0x5041_5448_494E
    }

    /// 派生右侧 `...` 浏览按钮的确定性子节点键。
    #[must_use]
    pub const fn browse_key(root_key: u64) -> u64 {
        root_key ^ 0x5041_5448_4252
    }

    /// 派生底部校验/提示文案的确定性子节点键。
    #[must_use]
    pub const fn helper_key(root_key: u64) -> u64 {
        root_key ^ 0x5041_5448_484C
    }

    /// 结合当前文本与显式覆盖规则，解析最终生效的校验视觉态与提示文本。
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
            let status = evaluate_path_status(current_text);
            if !status.is_valid() {
                return (status.validation_state(), status.error_message());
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
            .with_validation(validation);
        input.rect = Rect::new(0.0, 0.0, 240.0, INPUT_HEIGHT);
        input.disabled = self.disabled;
        input.read_only = self.read_only;
        input.radius = self.radius;
        input.z = self.z;
        input
    }

    /// 构造右侧紧凑 `...` 省略号图标浏览按钮的 [`ButtonDesc`]。
    #[must_use]
    pub fn browse_button_desc(&self) -> ButtonDesc {
        let mut btn = ButtonDesc::new(
            Rect::new(0.0, 0.0, self.browse_button_width, INPUT_HEIGHT),
            "",
        )
        .with_variant(ButtonVariant::Secondary)
        .with_size(ButtonSize::Md)
        .with_shell_icon(FluentIcon::MoreHorizontal)
        .with_radius(self.radius)
        .with_shadow(0.0);
        btn.z = self.z;
        btn
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(btn.shell_icon, Some(FluentIcon::MoreHorizontal));
        assert!(btn.label.is_empty());
    }
}
