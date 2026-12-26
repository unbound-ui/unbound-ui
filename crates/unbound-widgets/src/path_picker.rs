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

pub const PATH_PICKER_BROWSE_BUTTON_WIDTH: f32 = 32.0;

pub const PATH_PICKER_GAP: f32 = 6.0;

pub const PATH_PICKER_COMPACT_BREAKPOINT: f32 = 340.0;

pub const PATH_PICKER_EXPANDED_BREAKPOINT: f32 = 360.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PathPickerMode {
    #[default]
    Directory,
    File,
    SaveFile,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathValidationError {
    Empty,
    ControlCharacter,
    InvalidCharacter(char),
    TrailingDotOrSpace,
    ReservedDeviceName(String),
    IncompleteDrivePath,
    IncompleteUncPath,
    NotAbsolute,
    TrailingSeparatorForFile,
    UnsupportedExtension(Vec<String>),
}

impl PathValidationError {
    #[must_use]
    pub fn message(&self) -> String {
        PathPickerLabels::default().format_validation_error(self)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathPickerDropRejection {
    MultipleItems,
    RequiresDirectory,
    RequiresFile,
    UnsupportedExtension(Vec<String>),
    NonLocalPayload,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum PathPickerDropVisualState {
    #[default]
    Normal,
    Standby,
    HoverAccept,
    HoverReject(PathPickerDropRejection),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathPickerLabels {
    pub placeholder_directory: String,
    pub placeholder_file: String,
    pub placeholder_save_file: String,
    pub browse_label: String,
    pub browse_tooltip: String,
    pub error_empty: String,
    pub error_control_character: String,
    pub error_invalid_character: String,
    pub error_trailing_dot_or_space: String,
    pub error_reserved_device_name: String,
    pub error_incomplete_drive_path: String,
    pub error_incomplete_unc_path: String,
    pub error_not_absolute: String,
    pub error_trailing_separator_for_file: String,
    pub error_unsupported_extension: String,
    pub drop_standby_directory: String,
    pub drop_standby_file: String,
    pub drop_standby_save_file: String,
    pub drop_release_directory: String,
    pub drop_release_file: String,
    pub drop_release_save_file: String,
    pub drop_reject_multiple_directory: String,
    pub drop_reject_multiple_file: String,
    pub drop_reject_requires_directory: String,
    pub drop_reject_requires_file: String,
    pub drop_reject_unsupported_extension: String,
    pub drop_reject_non_local: String,
    pub history_remove_item: String,
    pub history_clear_all: String,
    pub history_undo: String,
    pub history_removed_notice: String,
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
    #[must_use]
    pub fn default_placeholder(&self, mode: PathPickerMode) -> &str {
        match mode {
            PathPickerMode::Directory => &self.placeholder_directory,
            PathPickerMode::File => &self.placeholder_file,
            PathPickerMode::SaveFile => &self.placeholder_save_file,
        }
    }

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

    #[must_use]
    pub fn drop_standby_hint(&self, mode: PathPickerMode) -> &str {
        match mode {
            PathPickerMode::Directory => &self.drop_standby_directory,
            PathPickerMode::File => &self.drop_standby_file,
            PathPickerMode::SaveFile => &self.drop_standby_save_file,
        }
    }

    #[must_use]
    pub fn drop_release_hint(&self, mode: PathPickerMode) -> &str {
        match mode {
            PathPickerMode::Directory => &self.drop_release_directory,
            PathPickerMode::File => &self.drop_release_file,
            PathPickerMode::SaveFile => &self.drop_release_save_file,
        }
    }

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

    fn matches_any_default_placeholder(&self, text: &str) -> bool {
        text.is_empty()
            || text == self.placeholder_directory
            || text == self.placeholder_file
            || text == self.placeholder_save_file
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathValidationStatus {
    Valid,
    Empty,
    Invalid(PathValidationError),
}

impl PathValidationStatus {
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        matches!(self, Self::Valid)
    }

    #[must_use]
    pub const fn validation_state(&self) -> ValidationState {
        match self {
            Self::Valid => ValidationState::None,
            Self::Empty | Self::Invalid(_) => ValidationState::Error,
        }
    }

    #[must_use]
    pub fn error_message(&self) -> Option<String> {
        self.error_message_with_labels(&PathPickerLabels::default())
    }

    #[must_use]
    pub fn error_message_with_labels(&self, labels: &PathPickerLabels) -> Option<String> {
        match self {
            Self::Valid => None,
            Self::Empty => Some(labels.format_validation_error(&PathValidationError::Empty)),
            Self::Invalid(err) => Some(labels.format_validation_error(err)),
        }
    }
}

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

fn has_windows_drive_prefix(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PathValidationOptions<'a> {
    pub mode: PathPickerMode,
    pub require_absolute: bool,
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
    #[must_use]
    pub const fn syntax_only() -> Self {
        Self {
            mode: PathPickerMode::Directory,
            require_absolute: false,
            accept_extensions: &[],
        }
    }
}

fn has_absolute_path_structure(trimmed: &str) -> bool {
    (has_windows_drive_prefix(trimmed) && matches!(trimmed.as_bytes().get(2), Some(b'\\' | b'/')))
        || trimmed.starts_with(r"\\")
        || trimmed.starts_with('/')
        || trimmed.starts_with("~/")
        || trimmed.starts_with(r"~\")
}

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

pub fn validate_path(path: &str) -> Result<(), PathValidationError> {
    validate_path_with_options(path, &PathValidationOptions::syntax_only())
}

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

#[must_use]
pub fn evaluate_path_status(path: &str) -> PathValidationStatus {
    evaluate_path_status_with_options(path, &PathValidationOptions::syntax_only())
}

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

#[derive(Clone, Debug, PartialEq)]
pub struct PathPickerDesc {
    pub rect: Rect,
    pub value: String,
    pub placeholder: String,
    pub mode: PathPickerMode,
    pub disabled: bool,
    pub read_only: bool,
    pub auto_validate: bool,
    pub allow_empty: bool,
    pub require_absolute: bool,
    pub reserve_helper_height: bool,
    pub validation: ValidationState,
    pub error_text: Option<String>,
    pub helper_text: Option<String>,
    pub browse_tooltip: String,
    pub browse_button_width: f32,
    pub gap: f32,
    pub radius: f32,
    pub z: u16,
    pub labels: PathPickerLabels,
    pub description: Option<String>,
    pub accept_extensions: Vec<String>,
    pub drop_enabled: bool,
    pub completion_suggestions: Vec<String>,
    pub completion_hint: Option<String>,
    pub history_paths: Vec<String>,
    pub record_history: bool,
    pub max_history_entries: usize,
}

impl Default for PathPickerDesc {
    fn default() -> Self {
        Self::new("")
    }
}

impl PathPickerDesc {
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

    #[must_use]
    pub fn directory(value: impl Into<String>) -> Self {
        Self::new(value)
            .with_mode(PathPickerMode::Directory)
            .with_placeholder("Select a folder...")
    }

    #[must_use]
    pub fn file(value: impl Into<String>) -> Self {
        Self::new(value)
            .with_mode(PathPickerMode::File)
            .with_placeholder("Select a file...")
    }

    #[must_use]
    pub fn save_file(value: impl Into<String>) -> Self {
        Self::new(value)
            .with_mode(PathPickerMode::SaveFile)
            .with_placeholder("Save file as...")
    }

    #[must_use]
    pub const fn with_rect(mut self, rect: Rect) -> Self {
        self.rect = rect;
        self
    }

    #[must_use]
    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    #[must_use]
    pub const fn with_mode(mut self, mode: PathPickerMode) -> Self {
        self.mode = mode;
        self
    }

    #[must_use]
    pub const fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    #[must_use]
    pub const fn with_read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }

    #[must_use]
    pub const fn with_auto_validate(mut self, enabled: bool) -> Self {
        self.auto_validate = enabled;
        self
    }

    #[must_use]
    pub const fn with_allow_empty(mut self, allow_empty: bool) -> Self {
        self.allow_empty = allow_empty;
        self
    }

    #[must_use]
    pub const fn with_allow_relative(mut self, allow_relative: bool) -> Self {
        self.require_absolute = !allow_relative;
        self
    }

    #[must_use]
    pub const fn with_require_absolute(mut self, require_absolute: bool) -> Self {
        self.require_absolute = require_absolute;
        self
    }

    #[must_use]
    pub const fn with_reserve_helper_height(mut self, reserve: bool) -> Self {
        self.reserve_helper_height = reserve;
        self
    }

    #[must_use]
    pub const fn with_validation(mut self, validation: ValidationState) -> Self {
        self.validation = validation;
        self
    }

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

    #[must_use]
    pub fn with_helper_text(mut self, helper: impl Into<String>) -> Self {
        let text = helper.into();
        self.helper_text = (!text.is_empty()).then_some(text);
        self
    }

    #[must_use]
    pub fn with_browse_tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.browse_tooltip = tooltip.into();
        self
    }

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

    #[must_use]
    pub fn with_locale(self, locale: crate::Locale) -> Self {
        self.with_labels(PathPickerLabels::for_locale(locale))
    }

    #[must_use]
    pub fn has_custom_labels(&self) -> bool {
        self.labels != PathPickerLabels::default()
    }

    #[must_use]
    pub fn with_browse_button_width(mut self, width: f32) -> Self {
        self.browse_button_width = width.max(24.0);
        self
    }

    #[must_use]
    pub fn with_gap(mut self, gap: f32) -> Self {
        self.gap = gap.max(0.0);
        self
    }

    #[must_use]
    pub fn with_radius(mut self, radius: f32) -> Self {
        self.radius = radius.max(0.0);
        self
    }

    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        let text = description.into();
        let trimmed = text.trim();
        self.description = (!trimmed.is_empty()).then(|| trimmed.to_owned());
        self
    }

    #[must_use]
    pub fn with_accept_extensions<I, S>(mut self, extensions: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.accept_extensions = normalize_accept_extensions(extensions);
        self
    }

    #[must_use]
    pub const fn with_drop_enabled(mut self, enabled: bool) -> Self {
        self.drop_enabled = enabled;
        self
    }

    #[must_use]
    pub const fn with_accept_drop(self, enabled: bool) -> Self {
        self.with_drop_enabled(enabled)
    }

    #[must_use]
    pub fn with_drop_description(self, description: impl Into<String>) -> Self {
        self.with_description(description)
    }

    #[must_use]
    pub const fn accepts_external_drop(&self) -> bool {
        self.drop_enabled && !self.disabled && !self.read_only
    }

    #[must_use]
    pub fn matches_extension(&self, path: &Path) -> bool {
        path_matches_accept_extensions(path, &self.accept_extensions)
    }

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

    #[must_use]
    pub const fn drop_zone_key(root_key: u64) -> u64 {
        root_key ^ 0x5041_5448_445A
    }

    #[must_use]
    pub const fn drop_hint_key(root_key: u64) -> u64 {
        root_key ^ 0x5041_5448_4448
    }

    #[must_use]
    pub fn standby_outline_desc(&self) -> PathPickerStandbyOutlineDesc {
        PathPickerStandbyOutlineDesc {
            rect: Rect::new(0.0, 0.0, self.rect.width().max(240.0), INPUT_HEIGHT),
            radius: self.radius,
            z: self.z.saturating_add(1),
        }
    }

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

    #[must_use]
    pub const fn input_key(root_key: u64) -> u64 {
        root_key ^ 0x5041_5448_494E
    }

    #[must_use]
    pub const fn browse_key(root_key: u64) -> u64 {
        root_key ^ 0x5041_5448_4252
    }

    #[must_use]
    pub const fn helper_key(root_key: u64) -> u64 {
        root_key ^ 0x5041_5448_484C
    }

    #[must_use]
    pub const fn validation_tooltip_key(root_key: u64) -> u64 {
        root_key ^ 0x5041_5448_5654
    }

    #[must_use]
    pub const fn dropdown_key(root_key: u64) -> u64 {
        root_key ^ 0x5041_5448_4444
    }

    #[must_use]
    pub const fn dropdown_overlay_key(root_key: u64) -> u64 {
        Self::dropdown_key(root_key) ^ 0x4C41_5952
    }

    #[must_use]
    pub fn with_completion_suggestions(mut self, suggestions: Vec<String>) -> Self {
        self.completion_suggestions = suggestions;
        self
    }

    #[must_use]
    pub fn with_completion_hint(mut self, hint: impl Into<String>) -> Self {
        let h = hint.into();
        self.completion_hint = (!h.is_empty()).then_some(h);
        self
    }

    #[must_use]
    pub fn with_history_paths(mut self, history_paths: Vec<String>) -> Self {
        self.history_paths = history_paths;
        self
    }

    #[must_use]
    pub const fn with_record_history(mut self, enabled: bool) -> Self {
        self.record_history = enabled;
        self
    }

    #[must_use]
    pub fn with_max_history_entries(mut self, cap: usize) -> Self {
        self.max_history_entries = cap.max(1);
        self
    }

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

    #[must_use]
    pub fn effective_browse_tooltip(&self) -> &str {
        if self.browse_tooltip.is_empty() {
            &self.labels.browse_tooltip
        } else {
            &self.browse_tooltip
        }
    }

    #[must_use]
    pub fn effective_browse_label(&self) -> &str {
        if self.labels.browse_label.is_empty() {
            self.effective_browse_tooltip()
        } else {
            &self.labels.browse_label
        }
    }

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

    #[must_use]
    pub fn browse_button_desc_for_compact(&self, compact: bool) -> ButtonDesc {
        if compact {
            self.browse_button_desc()
        } else {
            self.expanded_browse_button_desc()
        }
    }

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

pub const PATH_PICKER_DROP_SUMMARY_MIN_WIDTH: f32 = 240.0;

pub const PATH_PICKER_DROP_TWO_LINE_MIN_HEIGHT: f32 = 48.0;

const PATH_PICKER_DROP_DASH_LEN: f32 = 6.0;

const PATH_PICKER_DROP_GAP_LEN: f32 = 4.0;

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathPickerPayloadCompatibility<'a> {
    Compatible(&'a Path),
    Optimistic(&'a Path),
    Incompatible(PathPickerDropRejection),
}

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

#[must_use]
pub fn path_matches_accept_extensions(path: &Path, accept_extensions: &[String]) -> bool {
    if accept_extensions.is_empty() {
        return true;
    }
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

#[derive(Clone, Debug, PartialEq)]
pub struct PathPickerDropZoneDesc {
    pub rect: Rect,
    pub mode: PathPickerMode,
    pub visual_state: PathPickerDropVisualState,
    pub description: Option<String>,
    pub placeholder: String,
    pub labels: PathPickerLabels,
    pub radius: f32,
    pub z: u16,
}

impl PathPickerDropZoneDesc {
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

    let radius = desc.radius.clamp(0.0, CornerRole::Overlay.base_radius());
    primitives.push(surface(rect, radius, fill, desc.z));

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

#[derive(Clone, Debug, PartialEq)]
pub struct PathPickerStandbyOutlineDesc {
    pub rect: Rect,
    pub radius: f32,
    pub z: u16,
}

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathPickerDropdownMode {
    History,
    Completion,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathPickerCompletionEvent {
    DropdownToggled(bool),
    TextUpdated(String),
    Committed(String),
    HistoryDeleted(String),
    HistoryCleared(usize),
    HistoryRestored(usize),
    FocusBrowseButton,
    EscapePassthrough,
    RequestCompletion(String),
}

#[must_use]
fn is_directory_candidate(path: &str) -> bool {
    path.ends_with('/') || path.ends_with('\\')
}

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

#[derive(Clone, Debug, PartialEq)]
pub struct PathPickerCompletionState {
    pub search: SearchBoxState,
    pub dropdown_open: bool,
    pub user_selected_suggestion: bool,
    pub hovered_index: Option<usize>,
    last_desc_history: Vec<String>,
    suppressed_auto_open: bool,
    undo_snapshot: Option<Vec<crate::search_box::SearchHistoryEntry>>,
    undo_is_clear_all: bool,
    pending_events: Vec<PathPickerCompletionEvent>,
}

impl Default for PathPickerCompletionState {
    fn default() -> Self {
        Self::new()
    }
}

impl PathPickerCompletionState {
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

    pub fn drain_events(&mut self) -> Vec<PathPickerCompletionEvent> {
        std::mem::take(&mut self.pending_events)
    }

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

    #[must_use]
    pub const fn has_history_undo(&self) -> bool {
        self.undo_snapshot.is_some()
    }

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

    #[must_use]
    pub fn inline_ghost_suffix<'a>(&self, desc: &'a PathPickerDesc) -> Option<&'a str> {
        desc.inline_completion_suffix(self.search.edit.text())
    }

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

    pub fn on_focus_lost(&mut self) {
        self.search.focused = false;
        self.suppressed_auto_open = false;
        self.hovered_index = None;
        self.undo_snapshot = None;
        self.undo_is_clear_all = false;
        self.close_dropdown_internal(true);
    }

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

    #[must_use]
    pub fn has_acceptable_completion(&self, desc: &PathPickerDesc) -> bool {
        if self.inline_ghost_suffix(desc).is_some() {
            return true;
        }
        self.dropdown_open
            && self.search.highlighted_index.is_some()
            && self.active_dropdown_mode(desc).is_some()
    }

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
        assert_eq!(
            normalize_path_input(r"C:\Users\O'Brien\My Docs\file.txt"),
            r"C:\Users\O'Brien\My Docs\file.txt"
        );
        assert_eq!(normalize_path_input("\""), "\"");
        assert_eq!(normalize_path_input("'"), "'");
        assert_eq!(normalize_path_input(r#""C:\unclosed"#), r#""C:\unclosed"#);
        assert_eq!(normalize_path_input("\"\""), "");
        assert_eq!(normalize_path_input("''"), "");
        assert_eq!(normalize_path_input("  \r\n\t  "), "");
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

        assert!(!picker.clone().with_disabled(true).accepts_external_drop());
        assert!(!picker.clone().with_read_only(true).accepts_external_drop());
        assert!(
            !picker
                .clone()
                .with_drop_enabled(false)
                .accepts_external_drop()
        );

        let wide = picker.format_drop_zone_label(&PathPickerDropVisualState::Standby, 320.0);
        assert_eq!(wide, "Custom tool · Drop a file here");
        let narrow = picker.format_drop_zone_label(&PathPickerDropVisualState::Standby, 180.0);
        assert_eq!(narrow, "Drop a file here");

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

        let (mode, items) = state.dropdown_items(&desc);
        assert_eq!(mode, Some(PathPickerDropdownMode::History));
        assert_eq!(items.len(), 3);
        assert!(items.iter().all(|item| item.removable));
        let footer = state.dropdown_footer(&desc).expect("clear all footer");
        assert_eq!(
            footer.action_label.as_deref(),
            Some(desc.labels.history_clear_all.as_str())
        );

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

        assert!(state.undo_history_delete(&desc));
        assert_eq!(state.search.history.len(), 3);
        assert!(!state.has_history_undo());
    }
}
