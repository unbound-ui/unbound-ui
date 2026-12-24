//! 内置语义矢量图标目录（`FluentIcon`）：基于 MIT Fluent UI System Icons 20×20 光学规范（ADR-0078）。
//!
//! 所有图标均采用规范 `20×20` 视口与统一 `1.5px` 光学线宽（或实心填充轮廓），
//! 由 `resvg` + `tiny-skia` 按精确物理像素光栅化至 `u_atlas_r8[56..64]`，彻底根除旧版硬编码固定像素偏移畸变。

use std::fmt::Write as _;
use std::sync::OnceLock;

use rustc_hash::FxHashMap;

use crate::types::IconVariant;

/// 内置语义图标分类（供 Showcase 图标浏览器筛选）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum FluentIconCategory {
    /// 导航与方向。
    Navigation,
    /// 常用操作。
    Actions,
    /// 文件与目录。
    Files,
    /// 媒体与播放。
    Media,
    /// 编辑与排版。
    Editing,
    /// 状态与提示。
    Status,
    /// 系统与开发。
    System,
    /// 布局与视图。
    Layout,
}

impl FluentIconCategory {
    /// 全部分类清单。
    pub const ALL: &'static [Self] = &[
        Self::Navigation,
        Self::Actions,
        Self::Files,
        Self::Media,
        Self::Editing,
        Self::Status,
        Self::System,
        Self::Layout,
    ];

    /// 英文分类标签。
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Navigation => "Navigation",
            Self::Actions => "Actions",
            Self::Files => "Files",
            Self::Media => "Media",
            Self::Editing => "Editing",
            Self::Status => "Status",
            Self::System => "System",
            Self::Layout => "Layout",
        }
    }
}

/// 单个内置图标的规范路径元数据。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct FluentGlyphSpec {
    /// 规范视口边长（标准 20.0）。
    pub view_box: f32,
    /// Regular 变体 SVG `d` 路径。
    pub regular_d: &'static str,
    /// 可选 Filled 变体 SVG `d` 路径（`None` 时自动复用 `regular_d`）。
    pub filled_d: Option<&'static str>,
    /// `true` 表示 `regular_d` 为开放/线性描边路径（1.5px 圆头圆角）；`false` 表示闭合填充路径。
    pub regular_stroke: bool,
    /// `true` 表示 `filled_d` 为描边路径，`false` 表示实心填充。
    pub filled_stroke: bool,
}

impl FluentGlyphSpec {
    /// 定义线性描边为主的 Regular 图标（可选实心 Filled 路径）。
    const fn stroke(regular_d: &'static str, filled_d: Option<&'static str>) -> Self {
        Self {
            view_box: 20.0,
            regular_d,
            filled_d,
            regular_stroke: true,
            filled_stroke: false,
        }
    }

    /// 定义双变体均为实心填充的图标。
    const fn filled(regular_d: &'static str) -> Self {
        Self {
            view_box: 20.0,
            regular_d,
            filled_d: None,
            regular_stroke: false,
            filled_stroke: false,
        }
    }

    /// 按变体组装为最小标准 `<svg>` 字符串供 `resvg` 光栅化。
    #[must_use]
    pub fn to_svg(self, variant: IconVariant) -> String {
        let (d, is_stroke) = match variant {
            IconVariant::Regular => (self.regular_d, self.regular_stroke),
            IconVariant::Filled => match self.filled_d {
                Some(fd) => (fd, self.filled_stroke),
                None => (self.regular_d, self.regular_stroke),
            },
        };
        let vb = if self.view_box.is_finite() && self.view_box > 0.0 {
            self.view_box
        } else {
            20.0
        };
        let suffix = if is_stroke {
            if variant == IconVariant::Filled {
                r##"" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/></svg>"##
            } else {
                r##"" fill="none" stroke="#ffffff" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/></svg>"##
            }
        } else {
            r##"" fill="#ffffff" stroke="none"/></svg>"##
        };
        // 标准 20x20 视口快路径：零浮点格式化开销，仅一次精确预分配拼接。
        if (vb - 20.0).abs() <= f32::EPSILON {
            const PREFIX_20: &str =
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><path d=""#;
            let mut out = String::with_capacity(PREFIX_20.len() + d.len() + suffix.len());
            out.push_str(PREFIX_20);
            out.push_str(d);
            out.push_str(suffix);
            return out;
        }
        let mut out = String::with_capacity(72 + d.len() + suffix.len());
        let _ = write!(
            out,
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {vb} {vb}"><path d=""#
        );
        out.push_str(d);
        out.push_str(suffix);
        out
    }
}

/// 内置语义矢量图标枚举（完整覆盖原 `ShellIcon` 与 `IconId` 并集及扩展语义）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum FluentIcon {
    // ── Navigation ──
    Menu,
    Home,
    Back,
    ArrowLeft,
    ArrowRight,
    ArrowUp,
    ArrowDown,
    ChevronUp,
    ChevronDown,
    ChevronLeft,
    ChevronRight,
    ChevronsLeft,
    AllApps,
    ExternalLink,
    Link,
    Globe,

    // ── Actions ──
    Refresh,
    RotateCw,
    RotateCcw,
    ResetView,
    Search,
    Plus,
    Minus,
    AddCircle,
    Close,
    Check,
    Save,
    SaveAs,
    Download,
    Upload,
    Share,
    Delete,
    Trash,
    Edit,
    Rename,
    Copy,
    Duplicate,
    Cut,
    Paste,
    Undo,
    Redo,
    Pin,
    Unpin,
    Filter,
    Sort,
    SortAsc,
    SortDesc,
    MoreHorizontal,
    MoreVertical,
    Ellipsis,
    ZoomIn,
    ZoomOut,
    Sync,
    SelectAll,
    SelectInvert,

    // ── Files ──
    Folder,
    FolderOpen,
    FolderAdd,
    File,
    FileCode,
    FileText,
    Documents,
    Pictures,
    Image,
    Music,
    Audio,
    Videos,
    Video,
    Archive,
    Extract,
    Drive,
    Computer,
    Desktop,
    Cloud,

    // ── Media ──
    Play,
    Pause,
    Stop,
    SkipBack,
    SkipForward,
    Volume,
    VolumeMute,
    Subtitles,
    Repeat,
    Shuffle,

    // ── Editing ──
    Bold,
    Italic,
    Underline,
    Palette,
    Sparkles,
    Tag,
    Bookmark,
    Heart,
    Star,
    StarFilled,
    FlipHorizontal,
    FlipVertical,

    // ── Status ──
    Info,
    Warning,
    Error,
    Help,
    Bell,
    BellOff,
    Lock,
    Unlock,
    Eye,
    EyeOff,
    Shield,
    Clock,
    Calendar,
    History,
    Dot,
    Pulse,
    Radar,

    // ── System ──
    Settings,
    Sliders,
    Terminal,
    Code,
    Inspect,
    Cpu,
    GpuChip,
    Bolt,
    Rocket,
    EnvVars,
    Keyboard,
    Package,
    Beaker,
    Dashboard,
    Chart,
    Sun,
    Moon,
    User,
    Users,
    Window,
    Maximize,
    Minimize,
    Restore,
    Display,
    Wifi,
    Bluetooth,
    Accessibility,

    // ── Layout ──
    Grid,
    List,
    Layers,
    PanelLeft,
    PanelRight,
    PanelBottom,
    PreviewPane,
    DetailsView,
    LargeIconsView,
    ViewOptions,
    Snap,
    Group,
    Ungroup,
    DragHandle,
    Checkbox,
    Square,
    Fullscreen,
    FullscreenExit,
    AlignLeft,
    AlignCenterH,
    AlignRight,
    AlignTop,
    AlignCenterV,
    AlignBottom,
    DistributeH,
    DistributeV,
    BringToFront,
    SendToBack,
    BringForward,
    SendBackward,
    FitToScreen,
    ActualSize,
    FitWidth,
    FitHeight,
    DotGrid,
    Minimap,
    Masonry,
    LayoutRow,
    LayoutColumn,
    GitBranch,
}

impl FluentIcon {
    /// 全部内置图标清单（供 Showcase 图标浏览器与全覆盖光栅化单测使用）。
    pub const ALL: &'static [Self] = &[
        Self::Menu,
        Self::Home,
        Self::Back,
        Self::ArrowLeft,
        Self::ArrowRight,
        Self::ArrowUp,
        Self::ArrowDown,
        Self::ChevronUp,
        Self::ChevronDown,
        Self::ChevronLeft,
        Self::ChevronRight,
        Self::ChevronsLeft,
        Self::AllApps,
        Self::ExternalLink,
        Self::Link,
        Self::Globe,
        Self::Refresh,
        Self::RotateCw,
        Self::ResetView,
        Self::Search,
        Self::Plus,
        Self::Minus,
        Self::AddCircle,
        Self::Close,
        Self::Check,
        Self::Save,
        Self::Download,
        Self::Upload,
        Self::Share,
        Self::Delete,
        Self::Trash,
        Self::Edit,
        Self::Rename,
        Self::Copy,
        Self::Cut,
        Self::Paste,
        Self::Undo,
        Self::Redo,
        Self::Pin,
        Self::Unpin,
        Self::Filter,
        Self::Sort,
        Self::SortAsc,
        Self::SortDesc,
        Self::MoreHorizontal,
        Self::MoreVertical,
        Self::Ellipsis,
        Self::ZoomIn,
        Self::ZoomOut,
        Self::Sync,
        Self::Folder,
        Self::FolderOpen,
        Self::FolderAdd,
        Self::File,
        Self::FileCode,
        Self::FileText,
        Self::Documents,
        Self::Pictures,
        Self::Image,
        Self::Music,
        Self::Audio,
        Self::Videos,
        Self::Video,
        Self::Archive,
        Self::Drive,
        Self::Computer,
        Self::Desktop,
        Self::Cloud,
        Self::Play,
        Self::Pause,
        Self::Stop,
        Self::SkipBack,
        Self::SkipForward,
        Self::Bold,
        Self::Italic,
        Self::Underline,
        Self::Palette,
        Self::Sparkles,
        Self::Tag,
        Self::Bookmark,
        Self::Heart,
        Self::Star,
        Self::StarFilled,
        Self::Info,
        Self::Warning,
        Self::Error,
        Self::Help,
        Self::Bell,
        Self::BellOff,
        Self::Lock,
        Self::Unlock,
        Self::Eye,
        Self::EyeOff,
        Self::Shield,
        Self::Clock,
        Self::Calendar,
        Self::History,
        Self::Dot,
        Self::Pulse,
        Self::Radar,
        Self::Settings,
        Self::Sliders,
        Self::Terminal,
        Self::Code,
        Self::Inspect,
        Self::Cpu,
        Self::GpuChip,
        Self::Bolt,
        Self::Rocket,
        Self::EnvVars,
        Self::Keyboard,
        Self::Package,
        Self::Beaker,
        Self::Dashboard,
        Self::Chart,
        Self::Sun,
        Self::Moon,
        Self::User,
        Self::Users,
        Self::Window,
        Self::Maximize,
        Self::Minimize,
        Self::Restore,
        Self::Grid,
        Self::List,
        Self::Layers,
        Self::PanelLeft,
        Self::PanelRight,
        Self::PanelBottom,
        Self::PreviewPane,
        Self::DetailsView,
        Self::LargeIconsView,
        Self::ViewOptions,
        Self::Snap,
        Self::Group,
        Self::Ungroup,
        Self::DragHandle,
        Self::Checkbox,
        Self::Square,
        Self::Volume,
        Self::VolumeMute,
        Self::Subtitles,
        Self::Repeat,
        Self::Shuffle,
        Self::Display,
        Self::Wifi,
        Self::Bluetooth,
        Self::Accessibility,
        Self::Fullscreen,
        Self::FullscreenExit,
        Self::RotateCcw,
        Self::SaveAs,
        Self::Duplicate,
        Self::SelectAll,
        Self::SelectInvert,
        Self::Extract,
        Self::FlipHorizontal,
        Self::FlipVertical,
        Self::AlignLeft,
        Self::AlignCenterH,
        Self::AlignRight,
        Self::AlignTop,
        Self::AlignCenterV,
        Self::AlignBottom,
        Self::DistributeH,
        Self::DistributeV,
        Self::BringToFront,
        Self::SendToBack,
        Self::BringForward,
        Self::SendBackward,
        Self::FitToScreen,
        Self::ActualSize,
        Self::FitWidth,
        Self::FitHeight,
        Self::DotGrid,
        Self::Minimap,
        Self::Masonry,
        Self::LayoutRow,
        Self::LayoutColumn,
        Self::GitBranch,
    ];

    /// 返回 Rust 枚举变体名（供 Showcase 搜索与一键复制）。
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Menu => "Menu",
            Self::Home => "Home",
            Self::Back => "Back",
            Self::ArrowLeft => "ArrowLeft",
            Self::ArrowRight => "ArrowRight",
            Self::ArrowUp => "ArrowUp",
            Self::ArrowDown => "ArrowDown",
            Self::ChevronUp => "ChevronUp",
            Self::ChevronDown => "ChevronDown",
            Self::ChevronLeft => "ChevronLeft",
            Self::ChevronRight => "ChevronRight",
            Self::ChevronsLeft => "ChevronsLeft",
            Self::AllApps => "AllApps",
            Self::ExternalLink => "ExternalLink",
            Self::Link => "Link",
            Self::Globe => "Globe",
            Self::Refresh => "Refresh",
            Self::RotateCw => "RotateCw",
            Self::ResetView => "ResetView",
            Self::Search => "Search",
            Self::Plus => "Plus",
            Self::Minus => "Minus",
            Self::AddCircle => "AddCircle",
            Self::Close => "Close",
            Self::Check => "Check",
            Self::Save => "Save",
            Self::Download => "Download",
            Self::Upload => "Upload",
            Self::Share => "Share",
            Self::Delete => "Delete",
            Self::Trash => "Trash",
            Self::Edit => "Edit",
            Self::Rename => "Rename",
            Self::Copy => "Copy",
            Self::Cut => "Cut",
            Self::Paste => "Paste",
            Self::Undo => "Undo",
            Self::Redo => "Redo",
            Self::Pin => "Pin",
            Self::Unpin => "Unpin",
            Self::Filter => "Filter",
            Self::Sort => "Sort",
            Self::SortAsc => "SortAsc",
            Self::SortDesc => "SortDesc",
            Self::MoreHorizontal => "MoreHorizontal",
            Self::MoreVertical => "MoreVertical",
            Self::Ellipsis => "Ellipsis",
            Self::ZoomIn => "ZoomIn",
            Self::ZoomOut => "ZoomOut",
            Self::Sync => "Sync",
            Self::Folder => "Folder",
            Self::FolderOpen => "FolderOpen",
            Self::FolderAdd => "FolderAdd",
            Self::File => "File",
            Self::FileCode => "FileCode",
            Self::FileText => "FileText",
            Self::Documents => "Documents",
            Self::Pictures => "Pictures",
            Self::Image => "Image",
            Self::Music => "Music",
            Self::Audio => "Audio",
            Self::Videos => "Videos",
            Self::Video => "Video",
            Self::Archive => "Archive",
            Self::Drive => "Drive",
            Self::Computer => "Computer",
            Self::Desktop => "Desktop",
            Self::Cloud => "Cloud",
            Self::Play => "Play",
            Self::Pause => "Pause",
            Self::Stop => "Stop",
            Self::SkipBack => "SkipBack",
            Self::SkipForward => "SkipForward",
            Self::Bold => "Bold",
            Self::Italic => "Italic",
            Self::Underline => "Underline",
            Self::Palette => "Palette",
            Self::Sparkles => "Sparkles",
            Self::Tag => "Tag",
            Self::Bookmark => "Bookmark",
            Self::Heart => "Heart",
            Self::Star => "Star",
            Self::StarFilled => "StarFilled",
            Self::Info => "Info",
            Self::Warning => "Warning",
            Self::Error => "Error",
            Self::Help => "Help",
            Self::Bell => "Bell",
            Self::BellOff => "BellOff",
            Self::Lock => "Lock",
            Self::Unlock => "Unlock",
            Self::Eye => "Eye",
            Self::EyeOff => "EyeOff",
            Self::Shield => "Shield",
            Self::Clock => "Clock",
            Self::Calendar => "Calendar",
            Self::History => "History",
            Self::Dot => "Dot",
            Self::Pulse => "Pulse",
            Self::Radar => "Radar",
            Self::Settings => "Settings",
            Self::Sliders => "Sliders",
            Self::Terminal => "Terminal",
            Self::Code => "Code",
            Self::Inspect => "Inspect",
            Self::Cpu => "Cpu",
            Self::GpuChip => "GpuChip",
            Self::Bolt => "Bolt",
            Self::Rocket => "Rocket",
            Self::EnvVars => "EnvVars",
            Self::Keyboard => "Keyboard",
            Self::Package => "Package",
            Self::Beaker => "Beaker",
            Self::Dashboard => "Dashboard",
            Self::Chart => "Chart",
            Self::Sun => "Sun",
            Self::Moon => "Moon",
            Self::User => "User",
            Self::Users => "Users",
            Self::Window => "Window",
            Self::Maximize => "Maximize",
            Self::Minimize => "Minimize",
            Self::Restore => "Restore",
            Self::Grid => "Grid",
            Self::List => "List",
            Self::Layers => "Layers",
            Self::PanelLeft => "PanelLeft",
            Self::PanelRight => "PanelRight",
            Self::PanelBottom => "PanelBottom",
            Self::PreviewPane => "PreviewPane",
            Self::DetailsView => "DetailsView",
            Self::LargeIconsView => "LargeIconsView",
            Self::ViewOptions => "ViewOptions",
            Self::Snap => "Snap",
            Self::Group => "Group",
            Self::Ungroup => "Ungroup",
            Self::DragHandle => "DragHandle",
            Self::Checkbox => "Checkbox",
            Self::Square => "Square",
            Self::Volume => "Volume",
            Self::VolumeMute => "VolumeMute",
            Self::Subtitles => "Subtitles",
            Self::Repeat => "Repeat",
            Self::Shuffle => "Shuffle",
            Self::Display => "Display",
            Self::Wifi => "Wifi",
            Self::Bluetooth => "Bluetooth",
            Self::Accessibility => "Accessibility",
            Self::Fullscreen => "Fullscreen",
            Self::FullscreenExit => "FullscreenExit",
            Self::RotateCcw => "RotateCcw",
            Self::SaveAs => "SaveAs",
            Self::Duplicate => "Duplicate",
            Self::SelectAll => "SelectAll",
            Self::SelectInvert => "SelectInvert",
            Self::Extract => "Extract",
            Self::FlipHorizontal => "FlipHorizontal",
            Self::FlipVertical => "FlipVertical",
            Self::AlignLeft => "AlignLeft",
            Self::AlignCenterH => "AlignCenterH",
            Self::AlignRight => "AlignRight",
            Self::AlignTop => "AlignTop",
            Self::AlignCenterV => "AlignCenterV",
            Self::AlignBottom => "AlignBottom",
            Self::DistributeH => "DistributeH",
            Self::DistributeV => "DistributeV",
            Self::BringToFront => "BringToFront",
            Self::SendToBack => "SendToBack",
            Self::BringForward => "BringForward",
            Self::SendBackward => "SendBackward",
            Self::FitToScreen => "FitToScreen",
            Self::ActualSize => "ActualSize",
            Self::FitWidth => "FitWidth",
            Self::FitHeight => "FitHeight",
            Self::DotGrid => "DotGrid",
            Self::Minimap => "Minimap",
            Self::Masonry => "Masonry",
            Self::LayoutRow => "LayoutRow",
            Self::LayoutColumn => "LayoutColumn",
            Self::GitBranch => "GitBranch",
        }
    }

    /// 按 PascalCase 枚举变体名查找对应的 [`FluentIcon`]（未命中返回 `None`）。
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        let trimmed = name.trim();
        // 快速拦截空串、超长名与含控制字符/非 ASCII 字母数字的畸形输入。
        if trimmed.is_empty()
            || trimmed.len() > 32
            || !trimmed.bytes().all(|b| b.is_ascii_alphanumeric())
        {
            return None;
        }
        static NAME_INDEX: OnceLock<FxHashMap<&'static str, FluentIcon>> = OnceLock::new();
        let index = NAME_INDEX.get_or_init(|| {
            let mut map = FxHashMap::with_capacity_and_hasher(Self::ALL.len(), Default::default());
            for &icon in Self::ALL {
                map.insert(icon.name(), icon);
            }
            map
        });
        index.get(trimmed).copied()
    }

    /// 返回所属分类。
    #[must_use]
    pub const fn category(self) -> FluentIconCategory {
        match self {
            Self::Menu
            | Self::Home
            | Self::Back
            | Self::ArrowLeft
            | Self::ArrowRight
            | Self::ArrowUp
            | Self::ArrowDown
            | Self::ChevronUp
            | Self::ChevronDown
            | Self::ChevronLeft
            | Self::ChevronRight
            | Self::ChevronsLeft
            | Self::AllApps
            | Self::ExternalLink
            | Self::Link
            | Self::Globe => FluentIconCategory::Navigation,

            Self::Refresh
            | Self::RotateCw
            | Self::ResetView
            | Self::Search
            | Self::Plus
            | Self::Minus
            | Self::AddCircle
            | Self::Close
            | Self::Check
            | Self::Save
            | Self::Download
            | Self::Upload
            | Self::Share
            | Self::Delete
            | Self::Trash
            | Self::Edit
            | Self::Rename
            | Self::Copy
            | Self::Cut
            | Self::Paste
            | Self::Undo
            | Self::Redo
            | Self::Pin
            | Self::Unpin
            | Self::Filter
            | Self::Sort
            | Self::SortAsc
            | Self::SortDesc
            | Self::MoreHorizontal
            | Self::MoreVertical
            | Self::Ellipsis
            | Self::ZoomIn
            | Self::ZoomOut
            | Self::Sync
            | Self::RotateCcw
            | Self::SaveAs
            | Self::Duplicate
            | Self::SelectAll
            | Self::SelectInvert => FluentIconCategory::Actions,

            Self::Folder
            | Self::FolderOpen
            | Self::FolderAdd
            | Self::File
            | Self::FileCode
            | Self::FileText
            | Self::Documents
            | Self::Pictures
            | Self::Image
            | Self::Music
            | Self::Audio
            | Self::Videos
            | Self::Video
            | Self::Archive
            | Self::Drive
            | Self::Computer
            | Self::Desktop
            | Self::Cloud
            | Self::Extract => FluentIconCategory::Files,

            Self::Play
            | Self::Pause
            | Self::Stop
            | Self::SkipBack
            | Self::SkipForward
            | Self::Volume
            | Self::VolumeMute
            | Self::Subtitles
            | Self::Repeat
            | Self::Shuffle => FluentIconCategory::Media,

            Self::Bold
            | Self::Italic
            | Self::Underline
            | Self::Palette
            | Self::Sparkles
            | Self::Tag
            | Self::Bookmark
            | Self::Heart
            | Self::Star
            | Self::StarFilled
            | Self::FlipHorizontal
            | Self::FlipVertical => FluentIconCategory::Editing,

            Self::Info
            | Self::Warning
            | Self::Error
            | Self::Help
            | Self::Bell
            | Self::BellOff
            | Self::Lock
            | Self::Unlock
            | Self::Eye
            | Self::EyeOff
            | Self::Shield
            | Self::Clock
            | Self::Calendar
            | Self::History
            | Self::Dot
            | Self::Pulse
            | Self::Radar => FluentIconCategory::Status,

            Self::Settings
            | Self::Sliders
            | Self::Terminal
            | Self::Code
            | Self::Inspect
            | Self::Cpu
            | Self::GpuChip
            | Self::Bolt
            | Self::Rocket
            | Self::EnvVars
            | Self::Keyboard
            | Self::Package
            | Self::Beaker
            | Self::Dashboard
            | Self::Chart
            | Self::Sun
            | Self::Moon
            | Self::User
            | Self::Users
            | Self::Window
            | Self::Maximize
            | Self::Minimize
            | Self::Restore
            | Self::Display
            | Self::Wifi
            | Self::Bluetooth
            | Self::Accessibility
            | Self::GitBranch => FluentIconCategory::System,

            Self::Grid
            | Self::List
            | Self::Layers
            | Self::PanelLeft
            | Self::PanelRight
            | Self::PanelBottom
            | Self::PreviewPane
            | Self::DetailsView
            | Self::LargeIconsView
            | Self::ViewOptions
            | Self::Snap
            | Self::Group
            | Self::Ungroup
            | Self::DragHandle
            | Self::Checkbox
            | Self::Square
            | Self::Fullscreen
            | Self::FullscreenExit
            | Self::AlignLeft
            | Self::AlignCenterH
            | Self::AlignRight
            | Self::AlignTop
            | Self::AlignCenterV
            | Self::AlignBottom
            | Self::DistributeH
            | Self::DistributeV
            | Self::BringToFront
            | Self::SendToBack
            | Self::BringForward
            | Self::SendBackward
            | Self::FitToScreen
            | Self::ActualSize
            | Self::FitWidth
            | Self::FitHeight
            | Self::DotGrid
            | Self::Minimap
            | Self::Masonry
            | Self::LayoutRow
            | Self::LayoutColumn => FluentIconCategory::Layout,
        }
    }

    /// 根据文件扩展名返回确定性内置语义图标（供 `SystemIconSource` 跨平台回退）。
    #[must_use]
    pub fn from_extension(ext: &str) -> Self {
        let trimmed = ext.trim().trim_start_matches('.');
        let bytes = trimmed.as_bytes();
        // 全部已知扩展名均 <= 4 字节且仅含 ASCII 字母数字；栈上小写化，零堆分配。
        if bytes.is_empty() || bytes.len() > 8 {
            return Self::File;
        }
        let mut lower = [0u8; 8];
        for (dst, &b) in lower.iter_mut().zip(bytes.iter()) {
            if !b.is_ascii_alphanumeric() {
                return Self::File;
            }
            *dst = b.to_ascii_lowercase();
        }
        match &lower[..bytes.len()] {
            b"png" | b"jpg" | b"jpeg" | b"webp" | b"gif" | b"bmp" | b"svg" | b"ico" | b"avif"
            | b"tiff" => Self::Image,
            b"mp4" | b"mkv" | b"mov" | b"avi" | b"webm" | b"wmv" => Self::Video,
            b"mp3" | b"wav" | b"flac" | b"ogg" | b"aac" | b"m4a" => Self::Music,
            b"rs" | b"ts" | b"tsx" | b"js" | b"jsx" | b"py" | b"c" | b"cpp" | b"h" | b"hpp"
            | b"go" | b"java" | b"cs" | b"toml" | b"json" | b"yaml" | b"yml" | b"html" | b"css"
            | b"glsl" => Self::FileCode,
            b"zip" | b"7z" | b"rar" | b"tar" | b"gz" | b"xz" | b"zst" => Self::Archive,
            b"txt" | b"md" | b"pdf" | b"doc" | b"docx" | b"rtf" | b"csv" => Self::FileText,
            b"sh" | b"ps1" | b"bat" | b"cmd" => Self::Terminal,
            _ => Self::File,
        }
    }

    /// 返回该图标的 `20×20` 光学路径规格。
    #[must_use]
    pub const fn spec(self) -> FluentGlyphSpec {
        match self {
            // ── Navigation ──
            Self::Menu => FluentGlyphSpec::stroke("M3 5.5H17M3 10H17M3 14.5H17", None),
            Self::Home => FluentGlyphSpec::stroke(
                "M3.5 9.2L10 3.5L16.5 9.2V16A1 1 0 0 1 15.5 17H12V12.2H8V17H4.5A1 1 0 0 1 3.5 16V9.2Z",
                Some(
                    "M10 2.8L2.8 9.1A1 1 0 0 0 3.5 10.8H4V16A1.5 1.5 0 0 0 5.5 17.5H8.5V12.5H11.5V17.5H14.5A1.5 1.5 0 0 0 16 16V10.8H16.5A1 1 0 0 0 17.2 9.1L10 2.8Z",
                ),
            ),
            Self::Back | Self::ArrowLeft => {
                FluentGlyphSpec::stroke("M16.5 10H4M9 5L4 10L9 15", None)
            }
            Self::ArrowRight => FluentGlyphSpec::stroke("M3.5 10H16M11 5L16 10L11 15", None),
            Self::ArrowUp => FluentGlyphSpec::stroke("M10 16.5V4M5 9L10 4L15 9", None),
            Self::ArrowDown => FluentGlyphSpec::stroke("M10 3.5V16M5 11L10 16L15 11", None),
            Self::ChevronUp => FluentGlyphSpec::stroke("M5 12.5L10 7.5L15 12.5", None),
            Self::ChevronDown => FluentGlyphSpec::stroke("M5 7.5L10 12.5L15 7.5", None),
            Self::ChevronLeft => FluentGlyphSpec::stroke("M12.5 5L7.5 10L12.5 15", None),
            Self::ChevronRight => FluentGlyphSpec::stroke("M7.5 5L12.5 10L7.5 15", None),
            Self::ChevronsLeft => {
                FluentGlyphSpec::stroke("M10.5 5.5L6 10L10.5 14.5M15 5.5L10.5 10L15 14.5", None)
            }
            Self::AllApps => FluentGlyphSpec::filled(
                "M3 3H7.5V7.5H3ZM12.5 3H17V7.5H12.5ZM3 12.5H7.5V17H3ZM12.5 12.5H17V17H12.5Z",
            ),
            Self::ExternalLink => FluentGlyphSpec::stroke(
                "M11 4H16V9M16 4L9.5 10.5M14.5 12V15.2A1.3 1.3 0 0 1 13.2 16.5H4.8A1.3 1.3 0 0 1 3.5 15.2V6.8A1.3 1.3 0 0 1 4.8 5.5H8",
                None,
            ),
            Self::Link => FluentGlyphSpec::stroke(
                "M8.5 11.5L11.5 8.5M7 13L5.2 14.8A2.8 2.8 0 0 1 1.2 10.8L3 9M13 7L14.8 5.2A2.8 2.8 0 0 1 18.8 9.2L17 11",
                None,
            ),
            Self::Globe => FluentGlyphSpec::stroke(
                "M10 3A7 7 0 1 0 10.01 3ZM3.2 10H16.8M10 3C12 5 12.8 7.4 12.8 10C12.8 12.6 12 15 10 17C8 15 7.2 12.6 7.2 10C7.2 7.4 8 5 10 3Z",
                None,
            ),

            // ── Actions ──
            // 清晰流畅的 Fluent 20×20 顺时针刷新圆弧 + 锐利单箭头（彻底替代旧 6 曲线重叠畸变）
            Self::Refresh | Self::RotateCw => {
                FluentGlyphSpec::stroke("M15.8 6.2A6.5 6.5 0 1 0 16.4 11.3M16.2 3V6.6H12.6", None)
            }
            Self::ResetView => {
                FluentGlyphSpec::stroke("M4.2 6.2A6.5 6.5 0 1 1 3.6 11.3M3.8 3V6.6H7.4", None)
            }
            Self::Search => {
                FluentGlyphSpec::stroke("M9 3.5A5.5 5.5 0 1 0 9.01 3.5ZM13.2 13.2L17 17", None)
            }
            Self::Plus => FluentGlyphSpec::stroke("M10 4V16M4 10H16", None),
            Self::Minus => FluentGlyphSpec::stroke("M4 10H16", None),
            Self::AddCircle => FluentGlyphSpec::stroke(
                "M10 3A7 7 0 1 0 10.01 3ZM10 6.8V13.2M6.8 10H13.2",
                Some(
                    "M10 2.5A7.5 7.5 0 1 0 10.01 2.5ZM10.75 6.5V9.25H13.5V10.75H10.75V13.5H9.25V10.75H6.5V9.25H9.25V6.5H10.75Z",
                ),
            ),
            Self::Close => FluentGlyphSpec::stroke("M5 5L15 15M15 5L5 15", None),
            Self::Check => FluentGlyphSpec::stroke("M4 10.5L8.2 14.5L16 6", None),
            Self::Save => FluentGlyphSpec::stroke(
                "M4.5 3.5H13.5L16.5 6.5V15.5A1 1 0 0 1 15.5 16.5H4.5A1 1 0 0 1 3.5 15.5V4.5A1 1 0 0 1 4.5 3.5ZM6.5 3.5V7.5H12.5V3.5M6.5 16.5V11.5H13.5V16.5",
                None,
            ),
            Self::Download => {
                FluentGlyphSpec::stroke("M10 3.5V12.5M6.5 9.5L10 13L13.5 9.5M4 16H16", None)
            }
            Self::Upload => {
                FluentGlyphSpec::stroke("M10 13.5V4.5M6.5 7.5L10 4L13.5 7.5M4 16H16", None)
            }
            Self::Share => FluentGlyphSpec::stroke(
                "M10 12.5V3.5M6.5 6.8L10 3.3L13.5 6.8M4.5 10.5V15.5A1 1 0 0 0 5.5 16.5H14.5A1 1 0 0 0 15.5 15.5V10.5",
                None,
            ),
            Self::Delete | Self::Trash => FluentGlyphSpec::stroke(
                "M4 5.5H16M7.5 5.5V4A1 1 0 0 1 8.5 3H11.5A1 1 0 0 1 12.5 4V5.5M5.5 5.5L6.2 15.5A1.2 1.2 0 0 0 7.4 16.7H12.6A1.2 1.2 0 0 0 13.8 15.5L14.5 5.5M8.5 8.8V13.8M11.5 8.8V13.8",
                None,
            ),
            Self::Edit | Self::Rename => FluentGlyphSpec::stroke(
                "M13.2 3.8L16.2 6.8L7.2 15.8L3.5 16.5L4.2 12.8L13.2 3.8Z",
                None,
            ),
            Self::Copy => FluentGlyphSpec::stroke(
                "M7 6.5H14.5A1.5 1.5 0 0 1 16 8V15.5A1.5 1.5 0 0 1 14.5 17H7A1.5 1.5 0 0 1 5.5 15.5V8A1.5 1.5 0 0 1 7 6.5ZM13.5 6.5V4.5A1.5 1.5 0 0 0 12 3H4.5A1.5 1.5 0 0 0 3 4.5V12A1.5 1.5 0 0 0 4.5 13.5H5.5",
                None,
            ),
            Self::Cut => FluentGlyphSpec::stroke(
                "M6 13A2 2 0 1 0 6.01 13ZM14 13A2 2 0 1 0 14.01 13ZM7.2 13.5L14.5 4M12.8 13.5L5.5 4",
                None,
            ),
            Self::Paste => FluentGlyphSpec::stroke(
                "M7.5 3.5H12.5V5.5H7.5ZM6 4.5H5A1.5 1.5 0 0 0 3.5 6V15.5A1.5 1.5 0 0 0 5 17H15A1.5 1.5 0 0 0 16.5 15.5V6A1.5 1.5 0 0 0 15 4.5H14",
                None,
            ),
            Self::Undo => {
                FluentGlyphSpec::stroke("M4.5 8H12.5A4 4 0 1 1 12.5 16H9M7.5 5L4.5 8L7.5 11", None)
            }
            Self::Redo => FluentGlyphSpec::stroke(
                "M15.5 8H7.5A4 4 0 1 0 7.5 16H11M12.5 5L15.5 8L12.5 11",
                None,
            ),
            Self::Pin => FluentGlyphSpec::stroke(
                "M7 4H13L12.2 8.5L14.8 11.2V12.5H5.2V11.2L7.8 8.5L7 4ZM10 12.5V17",
                None,
            ),
            Self::Unpin => FluentGlyphSpec::stroke(
                "M7 4H13L12.2 8.5L14.8 11.2V12.5H5.2V11.2L7.8 8.5L7 4ZM10 12.5V17M3.5 3.5L16.5 16.5",
                None,
            ),
            Self::Filter => FluentGlyphSpec::stroke("M3.5 5H16.5M6 10H14M8.5 15H11.5", None),
            Self::Sort => FluentGlyphSpec::stroke(
                "M6.5 4V16M4 13.5L6.5 16L9 13.5M13.5 16V4M11 6.5L13.5 4L16 6.5",
                None,
            ),
            Self::SortAsc => FluentGlyphSpec::stroke(
                "M6.5 16V4M4 6.5L6.5 4L9 6.5M11.5 7H16.5M11.5 10.5H15M11.5 14H13.5",
                None,
            ),
            Self::SortDesc => FluentGlyphSpec::stroke(
                "M6.5 4V16M4 13.5L6.5 16L9 13.5M11.5 7H16.5M11.5 10.5H15M11.5 14H13.5",
                None,
            ),
            Self::MoreHorizontal | Self::Ellipsis => FluentGlyphSpec::filled(
                "M4.5 8.7A1.3 1.3 0 1 0 4.51 8.7ZM10 8.7A1.3 1.3 0 1 0 10.01 8.7ZM15.5 8.7A1.3 1.3 0 1 0 15.51 8.7Z",
            ),
            Self::MoreVertical => FluentGlyphSpec::filled(
                "M10 3.2A1.3 1.3 0 1 0 10.01 3.2ZM10 8.7A1.3 1.3 0 1 0 10.01 8.7ZM10 14.2A1.3 1.3 0 1 0 10.01 14.2Z",
            ),
            Self::ZoomIn => FluentGlyphSpec::stroke(
                "M9 3.5A5.5 5.5 0 1 0 9.01 3.5ZM13.2 13.2L17 17M9 6.5V11.5M6.5 9H11.5",
                None,
            ),
            Self::ZoomOut => FluentGlyphSpec::stroke(
                "M9 3.5A5.5 5.5 0 1 0 9.01 3.5ZM13.2 13.2L17 17M6.5 9H11.5",
                None,
            ),
            Self::Sync => FluentGlyphSpec::stroke(
                "M15.5 6.5A6 6 0 0 0 5 6.2M4.5 13.5A6 6 0 0 0 15 13.8M15.8 3.5V6.8H12.5M4.2 16.5V13.2H7.5",
                None,
            ),

            // ── Files ──
            Self::Folder => FluentGlyphSpec::stroke(
                "M2.8 5.8A1.6 1.6 0 0 1 4.4 4.2H7.8L9.5 6H15.6A1.6 1.6 0 0 1 17.2 7.6V14.4A1.6 1.6 0 0 1 15.6 16H4.4A1.6 1.6 0 0 1 2.8 14.4V5.8Z",
                Some(
                    "M4.4 3.8A2 2 0 0 0 2.4 5.8V14.4A2 2 0 0 0 4.4 16.4H15.6A2 2 0 0 0 17.6 14.4V7.6A2 2 0 0 0 15.6 5.6H9.8L8.1 3.8H4.4Z",
                ),
            ),
            Self::FolderOpen => FluentGlyphSpec::stroke(
                "M2.8 6A1.5 1.5 0 0 1 4.3 4.5H7.6L9.2 6.2H14.8A1.5 1.5 0 0 1 16.3 7.7V9M2.8 14.8V6M2.8 14.8L4.6 9.2H17.2L15.4 14.8A1.2 1.2 0 0 1 14.2 15.8H3.8A1 1 0 0 1 2.8 14.8Z",
                None,
            ),
            Self::FolderAdd => FluentGlyphSpec::stroke(
                "M2.8 5.8A1.6 1.6 0 0 1 4.4 4.2H7.8L9.5 6H15.6A1.6 1.6 0 0 1 17.2 7.6V14.4A1.6 1.6 0 0 1 15.6 16H4.4A1.6 1.6 0 0 1 2.8 14.4V5.8ZM10 8.8V13.2M7.8 11H12.2",
                None,
            ),
            Self::File => FluentGlyphSpec::stroke(
                "M5.5 3.2H11.5L15.5 7.2V15.5A1.3 1.3 0 0 1 14.2 16.8H5.8A1.3 1.3 0 0 1 4.5 15.5V4.5A1.3 1.3 0 0 1 5.8 3.2ZM11.5 3.2V7.2H15.5",
                None,
            ),
            Self::FileCode => FluentGlyphSpec::stroke(
                "M5.5 3.2H11.5L15.5 7.2V15.5A1.3 1.3 0 0 1 14.2 16.8H5.8A1.3 1.3 0 0 1 4.5 15.5V4.5A1.3 1.3 0 0 1 5.8 3.2ZM8.2 10.5L6.8 12L8.2 13.5M11.8 10.5L13.2 12L11.8 13.5",
                None,
            ),
            Self::FileText | Self::Documents => FluentGlyphSpec::stroke(
                "M5.5 3.2H11.5L15.5 7.2V15.5A1.3 1.3 0 0 1 14.2 16.8H5.8A1.3 1.3 0 0 1 4.5 15.5V4.5A1.3 1.3 0 0 1 5.8 3.2ZM7.5 10H12.5M7.5 13H11",
                None,
            ),
            Self::Pictures | Self::Image => FluentGlyphSpec::stroke(
                "M4.5 4H15.5A1.5 1.5 0 0 1 17 5.5V14.5A1.5 1.5 0 0 1 15.5 16H4.5A1.5 1.5 0 0 1 3 14.5V5.5A1.5 1.5 0 0 1 4.5 4ZM4.5 14.5L8.2 10.5L11.2 13.2L13.5 10.8L16 14M7.5 7.5A1 1 0 1 0 7.51 7.5Z",
                None,
            ),
            Self::Music | Self::Audio => FluentGlyphSpec::stroke(
                "M8 14.5V5.5L16 4V13M6.2 13A1.8 1.8 0 1 0 6.21 13ZM14.2 11.5A1.8 1.8 0 1 0 14.21 11.5Z",
                None,
            ),
            Self::Videos | Self::Video => FluentGlyphSpec::stroke(
                "M3.5 5.5H12.5A1.5 1.5 0 0 1 14 7V13A1.5 1.5 0 0 1 12.5 14.5H3.5A1.5 1.5 0 0 1 2 13V7A1.5 1.5 0 0 1 3.5 5.5ZM14 8.8L17.8 6.5V13.5L14 11.2Z",
                None,
            ),
            Self::Archive => FluentGlyphSpec::stroke(
                "M4 4H16V7.5H4ZM5 7.5V15A1.5 1.5 0 0 0 6.5 16.5H13.5A1.5 1.5 0 0 0 15 15V7.5M8.5 11H11.5",
                None,
            ),
            Self::Drive => FluentGlyphSpec::stroke(
                "M3.5 11H16.5V14.5A1.5 1.5 0 0 1 15 16H5A1.5 1.5 0 0 1 3.5 14.5V11ZM3.5 11L5.2 5.2A1.5 1.5 0 0 1 6.6 4.2H13.4A1.5 1.5 0 0 1 14.8 5.2L16.5 11M13.5 13.5H14",
                None,
            ),
            Self::Computer | Self::Desktop => FluentGlyphSpec::stroke(
                "M3.5 4.2H16.5A1.3 1.3 0 0 1 17.8 5.5V12.5A1.3 1.3 0 0 1 16.5 13.8H3.5A1.3 1.3 0 0 1 2.2 12.5V5.5A1.3 1.3 0 0 1 3.5 4.2ZM7 16.5H13M10 13.8V16.5",
                None,
            ),
            Self::Cloud => FluentGlyphSpec::stroke(
                "M6.2 15H14.2A3.2 3.2 0 0 0 14.5 8.6A4.5 4.5 0 0 0 5.8 7.6A3.2 3.2 0 0 0 6.2 15Z",
                None,
            ),

            // ── Media ──
            Self::Play => FluentGlyphSpec::stroke(
                "M6.2 4.5L15.8 10L6.2 15.5V4.5Z",
                Some(
                    "M5.8 4.2A1 1 0 0 1 7.3 3.3L16.3 9.1A1 1 0 0 1 16.3 10.9L7.3 16.7A1 1 0 0 1 5.8 15.8V4.2Z",
                ),
            ),
            Self::Pause => FluentGlyphSpec::stroke("M7 4.5V15.5M13 4.5V15.5", None),
            Self::Stop => FluentGlyphSpec::stroke(
                "M5.5 5.5H14.5V14.5H5.5Z",
                Some(
                    "M5 5.5A1 1 0 0 1 6 4.5H14A1 1 0 0 1 15 5.5V14.5A1 1 0 0 1 14 15.5H6A1 1 0 0 1 5 14.5V5.5Z",
                ),
            ),
            Self::SkipBack => FluentGlyphSpec::stroke("M5.5 5V15M15 5.5L8.5 10L15 14.5V5.5Z", None),
            Self::SkipForward => {
                FluentGlyphSpec::stroke("M14.5 5V15M5 5.5L11.5 10L5 14.5V5.5Z", None)
            }

            // ── Editing ──
            Self::Bold => FluentGlyphSpec::stroke(
                "M6 4.5H10.8A2.6 2.6 0 0 1 10.8 9.7H6ZM6 9.7H11.5A2.9 2.9 0 0 1 11.5 15.5H6Z",
                None,
            ),
            Self::Italic => {
                FluentGlyphSpec::stroke("M8.5 4.5H14.5M5.5 15.5H11.5M11.5 4.5L8.5 15.5", None)
            }
            Self::Underline => {
                FluentGlyphSpec::stroke("M6 4.5V9.5A4 4 0 0 0 14 9.5V4.5M5 16H15", None)
            }
            Self::Palette => FluentGlyphSpec::stroke(
                "M10 3A7 7 0 1 0 11.2 16.9A1.5 1.5 0 0 0 12.2 14.5C11.7 14 12 13 12.8 13H14.2A2.8 2.8 0 0 0 17 10.2C17 6.2 13.8 3 10 3Z",
                None,
            ),
            Self::Sparkles => FluentGlyphSpec::stroke(
                "M10 2.8L11.5 7.5L16.2 9L11.5 10.5L10 15.2L8.5 10.5L3.8 9L8.5 7.5L10 2.8ZM15.2 13.2L15.9 15.1L17.8 15.8L15.9 16.5L15.2 18.4L14.5 16.5L12.6 15.8L14.5 15.1L15.2 13.2Z",
                None,
            ),
            Self::Tag => FluentGlyphSpec::stroke(
                "M3.5 10.2V4.8A1.3 1.3 0 0 1 4.8 3.5H10.2L16.5 9.8L10.2 16.1L3.5 10.2ZM7.2 7.2A0.8 0.8 0 1 0 7.21 7.2Z",
                None,
            ),
            Self::Bookmark => FluentGlyphSpec::stroke(
                "M5.5 4A1.5 1.5 0 0 1 7 2.5H13A1.5 1.5 0 0 1 14.5 4V16.8L10 13.8L5.5 16.8V4Z",
                Some("M5 4A2 2 0 0 1 7 2H13A2 2 0 0 1 15 4V17.4L10 14.1L5 17.4V4Z"),
            ),
            Self::Heart => FluentGlyphSpec::stroke(
                "M10 16.2L4.2 10.6A3.7 3.7 0 0 1 9.5 5.4L10 6L10.5 5.4A3.7 3.7 0 0 1 15.8 10.6L10 16.2Z",
                Some(
                    "M10 17L3.8 11A4.2 4.2 0 0 1 9.7 5.1L10 5.5L10.3 5.1A4.2 4.2 0 0 1 16.2 11L10 17Z",
                ),
            ),
            Self::Star => FluentGlyphSpec::stroke(
                "M10 3.2L12.1 7.5L16.8 8.2L13.4 11.5L14.2 16.2L10 14L5.8 16.2L6.6 11.5L3.2 8.2L7.9 7.5L10 3.2Z",
                Some(
                    "M10 2.5L12.4 7.3L17.6 8.1L13.8 11.8L14.7 17L10 14.5L5.3 17L6.2 11.8L2.4 8.1L7.6 7.3L10 2.5Z",
                ),
            ),
            Self::StarFilled => FluentGlyphSpec::filled(
                "M10 2.5L12.4 7.3L17.6 8.1L13.8 11.8L14.7 17L10 14.5L5.3 17L6.2 11.8L2.4 8.1L7.6 7.3L10 2.5Z",
            ),

            // ── Status ──
            Self::Info => {
                FluentGlyphSpec::stroke("M10 3A7 7 0 1 0 10.01 3ZM10 9V13.5M10 6.5H10.01", None)
            }
            Self::Warning => {
                FluentGlyphSpec::stroke("M10 3.5L17 16H3L10 3.5ZM10 8.5V11.8M10 13.8H10.01", None)
            }
            Self::Error => FluentGlyphSpec::stroke(
                "M10 3A7 7 0 1 0 10.01 3ZM7.5 7.5L12.5 12.5M12.5 7.5L7.5 12.5",
                None,
            ),
            Self::Help => FluentGlyphSpec::stroke(
                "M10 3A7 7 0 1 0 10.01 3ZM8.2 7.8A2 2 0 1 1 11.2 9.5C10.5 9.9 10 10.3 10 11.2M10 13.6H10.01",
                None,
            ),
            Self::Bell => FluentGlyphSpec::stroke(
                "M10 3.5A4.5 4.5 0 0 0 5.5 8V11.5L4 13.8H16L14.5 11.5V8A4.5 4.5 0 0 0 10 3.5ZM8.5 16A1.7 1.7 0 0 0 11.5 16",
                None,
            ),
            Self::BellOff => FluentGlyphSpec::stroke(
                "M10 3.5A4.5 4.5 0 0 0 5.5 8V11.5L4 13.8H16L14.5 11.5V8A4.5 4.5 0 0 0 10 3.5ZM3.5 3.5L16.5 16.5",
                None,
            ),
            Self::Lock => FluentGlyphSpec::stroke(
                "M5.5 9H14.5A1.5 1.5 0 0 1 16 10.5V15A1.5 1.5 0 0 1 14.5 16.5H5.5A1.5 1.5 0 0 1 4 15V10.5A1.5 1.5 0 0 1 5.5 9ZM7 9V6.5A3 3 0 0 1 13 6.5V9",
                None,
            ),
            Self::Unlock => FluentGlyphSpec::stroke(
                "M5.5 9H14.5A1.5 1.5 0 0 1 16 10.5V15A1.5 1.5 0 0 1 14.5 16.5H5.5A1.5 1.5 0 0 1 4 15V10.5A1.5 1.5 0 0 1 5.5 9ZM7 9V6.5A3 3 0 0 1 12.8 5.5",
                None,
            ),
            Self::Eye => FluentGlyphSpec::stroke(
                "M2.5 10C4.3 6.6 7 5 10 5C13 5 15.7 6.6 17.5 10C15.7 13.4 13 15 10 15C7 15 4.3 13.4 2.5 10ZM10 7.5A2.5 2.5 0 1 0 10.01 7.5Z",
                None,
            ),
            Self::EyeOff => FluentGlyphSpec::stroke(
                "M2.5 10C4.3 6.6 7 5 10 5C13 5 15.7 6.6 17.5 10C15.7 13.4 13 15 10 15C7 15 4.3 13.4 2.5 10ZM3.5 3.5L16.5 16.5",
                None,
            ),
            Self::Shield => FluentGlyphSpec::stroke(
                "M10 3L4.2 5.4V10.2C4.2 13.8 6.8 16.2 10 17.2C13.2 16.2 15.8 13.8 15.8 10.2V5.4L10 3Z",
                Some(
                    "M10 2.5L3.8 5.1V10.2C3.8 14.1 6.6 16.7 10 17.8C13.4 16.7 16.2 14.1 16.2 10.2V5.1L10 2.5Z",
                ),
            ),
            Self::Clock => {
                FluentGlyphSpec::stroke("M10 3A7 7 0 1 0 10.01 3ZM10 6V10L12.8 11.8", None)
            }
            Self::Calendar => FluentGlyphSpec::stroke(
                "M4 5.5H16A1 1 0 0 1 17 6.5V15.5A1 1 0 0 1 16 16.5H4A1 1 0 0 1 3 15.5V6.5A1 1 0 0 1 4 5.5ZM3 9H17M7 3.5V6M13 3.5V6",
                None,
            ),
            Self::History => FluentGlyphSpec::stroke(
                "M4.2 7A6.5 6.5 0 1 1 4.2 13M3.8 3.5V7.2H7.5M10 6.5V10.2L12.5 11.8",
                None,
            ),
            Self::Dot => FluentGlyphSpec::filled("M10 6.5A3.5 3.5 0 1 0 10.01 6.5Z"),
            Self::Pulse => FluentGlyphSpec::stroke("M2.5 10H6L8 5L11.5 15L13.5 10H17.5", None),
            Self::Radar => FluentGlyphSpec::stroke(
                "M10 3A7 7 0 1 0 10.01 3ZM10 6.2A3.8 3.8 0 1 0 10.01 6.2ZM10 10L14.8 5.2",
                None,
            ),

            // ── System ──
            Self::Settings => FluentGlyphSpec::stroke(
                "M8.6 2.5H11.4L12 4.7C12.6 4.9 13.2 5.2 13.7 5.6L15.8 4.8L17.2 7.2L15.6 8.8C15.7 9.6 15.7 10.4 15.6 11.2L17.2 12.8L15.8 15.2L13.7 14.4C13.2 14.8 12.6 15.1 12 15.3L11.4 17.5H8.6L8 15.3C7.4 15.1 6.8 14.8 6.3 14.4L4.2 15.2L2.8 12.8L4.4 11.2C4.3 10.4 4.3 9.6 4.4 8.8L2.8 7.2L4.2 4.8L6.3 5.6C6.8 5.2 7.4 4.9 8 4.7L8.6 2.5ZM10 7.4A2.6 2.6 0 1 0 10 12.6A2.6 2.6 0 1 0 10 7.4Z",
                Some(
                    "M8.5 2H11.5L12.2 4.4C12.8 4.6 13.4 4.9 14 5.3L16.3 4.4L17.8 7L16 8.7C16.1 9.5 16.1 10.5 16 11.3L17.8 13L16.3 15.6L14 14.7C13.4 15.1 12.8 15.4 12.2 15.6L11.5 18H8.5L7.8 15.6C7.2 15.4 6.6 15.1 6 14.7L3.7 15.6L2.2 13L4 11.3C3.9 10.5 3.9 9.5 4 8.7L2.2 7L3.7 4.4L6 5.3C6.6 4.9 7.2 4.6 7.8 4.4L8.5 2ZM10 7.2A2.8 2.8 0 1 0 10 12.8A2.8 2.8 0 1 0 10 7.2Z",
                ),
            ),
            Self::Sliders => FluentGlyphSpec::stroke(
                "M3.5 6H16.5M3.5 10H16.5M3.5 14H16.5M7 4.5V7.5M13 8.5V11.5M8.5 12.5V15.5",
                None,
            ),
            Self::Terminal => FluentGlyphSpec::stroke(
                "M3.5 4.5H16.5A1 1 0 0 1 17.5 5.5V14.5A1 1 0 0 1 16.5 15.5H3.5A1 1 0 0 1 2.5 14.5V5.5A1 1 0 0 1 3.5 4.5ZM6 8.2L8.5 10.2L6 12.2M10.5 12.2H14",
                None,
            ),
            Self::Code => FluentGlyphSpec::stroke(
                "M7 6.5L3.5 10L7 13.5M13 6.5L16.5 10L13 13.5M11.2 4.8L8.8 15.2",
                None,
            ),
            Self::Inspect => FluentGlyphSpec::stroke(
                "M8.5 15.5H4.5A1.5 1.5 0 0 1 3 14V4.5A1.5 1.5 0 0 1 4.5 3H14A1.5 1.5 0 0 1 15.5 4.5V8.5M10.5 10.5L12.5 17L14 14L17 12.5L10.5 10.5Z",
                None,
            ),
            Self::Cpu | Self::GpuChip => FluentGlyphSpec::stroke(
                "M6 6H14V14H6ZM8 3V6M12 3V6M8 14V17M12 14V17M3 8H6M3 12H6M14 8H17M14 12H17",
                None,
            ),
            Self::Bolt => FluentGlyphSpec::stroke(
                "M11.2 2.8L4.8 10.8H9.8L8.8 17.2L15.2 9.2H10.2L11.2 2.8Z",
                Some("M11.5 2.2L4.2 11.2H9.6L8.5 17.8L15.8 8.8H10.4L11.5 2.2Z"),
            ),
            // 45° 斜向 Fluent 20×20 火箭轮廓（箭体、双侧尾翼、圆形舷窗与尾焰）
            Self::Rocket => FluentGlyphSpec::stroke(
                "M5.8 11.4C7.2 7.2 10.8 4 16.5 3.5C16 9.2 12.8 12.8 8.6 14.2ZM8.3 7.6L4.6 8.2L3.2 10.6L5.8 11.4M12.4 11.7L11.8 15.4L9.4 16.8L8.6 14.2M11.6 7.3A1.15 1.15 0 1 0 11.61 7.3ZM5.4 13C4 13.5 3.5 15 3.5 16.5C5 16.5 6.5 16 7 14.6",
                None,
            ),
            Self::EnvVars => {
                FluentGlyphSpec::stroke("M4 5H16M4 10H11M4 15H14M14 9V12M12.5 10.5H15.5", None)
            }
            Self::Keyboard => FluentGlyphSpec::stroke(
                "M3 5.5H17A1 1 0 0 1 18 6.5V13.5A1 1 0 0 1 17 14.5H3A1 1 0 0 1 2 13.5V6.5A1 1 0 0 1 3 5.5ZM5.5 8.5H7M9.2 8.5H10.8M13 8.5H14.5M6.5 11.8H13.5",
                None,
            ),
            Self::Package => FluentGlyphSpec::stroke(
                "M10 3L16.5 6.5V13.5L10 17L3.5 13.5V6.5L10 3ZM3.5 6.5L10 10L16.5 6.5M10 10V17",
                None,
            ),
            Self::Beaker => FluentGlyphSpec::stroke(
                "M7.5 3.5H12.5M8.5 3.5V7.8L4.8 14.8A1.2 1.2 0 0 0 5.8 16.5H14.2A1.2 1.2 0 0 0 15.2 14.8L11.5 7.8V3.5M6.8 12.2H13.2",
                None,
            ),
            Self::Dashboard => FluentGlyphSpec::stroke(
                "M10 4A7 7 0 0 0 3.5 13.8H16.5A7 7 0 0 0 10 4ZM10 11L13 8",
                None,
            ),
            Self::Chart => FluentGlyphSpec::stroke("M4 16H16M6 16V10.5M10 16V6M14 16V8.5", None),
            Self::Sun => FluentGlyphSpec::stroke(
                "M10 6.5A3.5 3.5 0 1 0 10.01 6.5ZM10 2.5V4M10 16V17.5M2.5 10H4M16 10H17.5M4.7 4.7L5.8 5.8M14.2 14.2L15.3 15.3M15.3 4.7L14.2 5.8M5.8 14.2L4.7 15.3",
                None,
            ),
            Self::Moon => FluentGlyphSpec::stroke(
                "M14.8 12.6A6.2 6.2 0 0 1 7.4 5.2A6.5 6.5 0 1 0 14.8 12.6Z",
                Some("M15.2 12.4A6.3 6.3 0 0 1 7.6 4.8A6.8 6.8 0 1 0 15.2 12.4Z"),
            ),
            Self::User => FluentGlyphSpec::stroke(
                "M10 4A3 3 0 1 0 10.01 4ZM4.5 16.2C4.5 13.4 7 11.8 10 11.8C13 11.8 15.5 13.4 15.5 16.2",
                None,
            ),
            Self::Users => FluentGlyphSpec::stroke(
                "M7.8 4.5A2.6 2.6 0 1 0 7.81 4.5ZM3.5 15.8C3.5 13.4 5.4 12 7.8 12C10.2 12 12.1 13.4 12.1 15.8M13.5 5.2A2.2 2.2 0 0 1 13.5 9.4M16.8 15.8C16.8 13.8 15.5 12.5 13.8 12.2",
                None,
            ),
            Self::Window | Self::Maximize => FluentGlyphSpec::stroke(
                "M4 4.5H16A1 1 0 0 1 17 5.5V14.5A1 1 0 0 1 16 15.5H4A1 1 0 0 1 3 14.5V5.5A1 1 0 0 1 4 4.5ZM3 8H17",
                None,
            ),
            Self::Minimize => FluentGlyphSpec::stroke("M4.5 10H15.5", None),
            Self::Restore => {
                FluentGlyphSpec::stroke("M4.5 7H13V15.5H4.5ZM7 7V4.5H15.5V13H13", None)
            }

            // ── Layout ──
            Self::Grid | Self::LargeIconsView => FluentGlyphSpec::stroke(
                "M3.5 3.5H8.5V8.5H3.5ZM11.5 3.5H16.5V8.5H11.5ZM3.5 11.5H8.5V16.5H3.5ZM11.5 11.5H16.5V16.5H11.5Z",
                None,
            ),
            Self::List | Self::DetailsView => {
                FluentGlyphSpec::stroke("M4 5.5H5M8 5.5H16M4 10H5M8 10H16M4 14.5H5M8 14.5H16", None)
            }
            Self::Layers => FluentGlyphSpec::stroke(
                "M10 3.5L17 7L10 10.5L3 7L10 3.5ZM3 10.5L10 14L17 10.5M3 13.8L10 17.3L17 13.8",
                None,
            ),
            Self::PanelLeft => FluentGlyphSpec::stroke(
                "M4 4H16A1.5 1.5 0 0 1 17.5 5.5V14.5A1.5 1.5 0 0 1 16 16H4A1.5 1.5 0 0 1 2.5 14.5V5.5A1.5 1.5 0 0 1 4 4ZM7.5 4V16",
                None,
            ),
            Self::PanelRight | Self::PreviewPane => FluentGlyphSpec::stroke(
                "M4 4H16A1.5 1.5 0 0 1 17.5 5.5V14.5A1.5 1.5 0 0 1 16 16H4A1.5 1.5 0 0 1 2.5 14.5V5.5A1.5 1.5 0 0 1 4 4ZM12.5 4V16",
                None,
            ),
            Self::PanelBottom => FluentGlyphSpec::stroke(
                "M4 4H16A1.5 1.5 0 0 1 17.5 5.5V14.5A1.5 1.5 0 0 1 16 16H4A1.5 1.5 0 0 1 2.5 14.5V5.5A1.5 1.5 0 0 1 4 4ZM2.5 11.5H17.5",
                None,
            ),
            Self::ViewOptions => FluentGlyphSpec::stroke(
                "M3.5 5.5H8.5V10.5H3.5ZM11 6.5H16.5M11 10H16.5M3.5 14.5H16.5",
                None,
            ),
            Self::Snap => FluentGlyphSpec::stroke("M4 4H9V9H4ZM11 4H16V9H11ZM4 11H16V16H4Z", None),
            Self::Group => FluentGlyphSpec::stroke(
                "M3.5 3.5H7M3.5 3.5V7M16.5 3.5H13M16.5 3.5V7M3.5 16.5H7M3.5 16.5V13M16.5 16.5H13M16.5 16.5V13M7 7H13V13H7Z",
                None,
            ),
            Self::Ungroup => FluentGlyphSpec::stroke("M4 4H9.5V9.5H4ZM10.5 10.5H16V16H10.5Z", None),
            Self::DragHandle => FluentGlyphSpec::filled(
                "M7.5 5.2A1.1 1.1 0 1 0 7.51 5.2ZM12.5 5.2A1.1 1.1 0 1 0 12.51 5.2ZM7.5 10A1.1 1.1 0 1 0 7.51 10ZM12.5 10A1.1 1.1 0 1 0 12.51 10ZM7.5 14.8A1.1 1.1 0 1 0 7.51 14.8ZM12.5 14.8A1.1 1.1 0 1 0 12.51 14.8Z",
            ),
            Self::Checkbox => FluentGlyphSpec::stroke(
                "M4.5 4H15.5A1.5 1.5 0 0 1 17 5.5V14.5A1.5 1.5 0 0 1 15.5 16H4.5A1.5 1.5 0 0 1 3 14.5V5.5A1.5 1.5 0 0 1 4.5 4ZM6.8 10.2L9.2 12.5L13.5 7.8",
                None,
            ),
            Self::Square => FluentGlyphSpec::stroke("M4.5 4.5H15.5V15.5H4.5Z", None),
            Self::Volume => FluentGlyphSpec::stroke(
                "M3.5 8H6.5L10.5 4.5V15.5L6.5 12H3.5V8ZM13.5 7.5C14.8 8.7 14.8 11.3 13.5 12.5M15.8 5.5C18 7.8 18 12.2 15.8 14.5",
                None,
            ),
            Self::VolumeMute => FluentGlyphSpec::stroke(
                "M3.5 8H6.5L10.5 4.5V15.5L6.5 12H3.5V8ZM13.5 8L17 12M17 8L13.5 12",
                None,
            ),
            Self::Subtitles => FluentGlyphSpec::stroke(
                "M3.5 5H16.5A1.5 1.5 0 0 1 18 6.5V13.5A1.5 1.5 0 0 1 16.5 15H3.5A1.5 1.5 0 0 1 2 13.5V6.5A1.5 1.5 0 0 1 3.5 5ZM5.5 10H10.5M12.5 10H14.5M5.5 12.5H8.5M10.5 12.5H14.5",
                None,
            ),
            Self::Repeat => FluentGlyphSpec::stroke(
                "M14.5 4.5L17 7L14.5 9.5M17 7H6.5A3 3 0 0 0 3.5 10V10.5M5.5 15.5L3 13L5.5 10.5M3 13H13.5A3 3 0 0 0 16.5 10V9.5",
                None,
            ),
            Self::Shuffle => FluentGlyphSpec::stroke(
                "M3 6H6.2L13.2 14H17M14.8 11.8L17 14L14.8 16.2M3 14H6.2L8.4 11.4M11.6 8.6L13.2 6H17M14.8 3.8L17 6L14.8 8.2",
                None,
            ),
            Self::Display => FluentGlyphSpec::stroke(
                "M3.5 4H16.5A1.5 1.5 0 0 1 18 5.5V12.5A1.5 1.5 0 0 1 16.5 14H3.5A1.5 1.5 0 0 1 2 12.5V5.5A1.5 1.5 0 0 1 3.5 4ZM10 14V16.5M6.5 16.5H13.5",
                None,
            ),
            Self::Wifi => FluentGlyphSpec::stroke(
                "M2.5 7.5C6.8 3.8 13.2 3.8 17.5 7.5M5.2 10.5C8 8.1 12 8.1 14.8 10.5M7.8 13.4C9.1 12.3 10.9 12.3 12.2 13.4M10 15.8A0.5 0.5 0 1 0 10.01 15.8Z",
                None,
            ),
            Self::Bluetooth => {
                FluentGlyphSpec::stroke("M6 6.5L14 13.5L10 17V3L14 6.5L6 13.5", None)
            }
            Self::Accessibility => FluentGlyphSpec::stroke(
                "M10 4.5A1.3 1.3 0 1 0 10.01 4.5ZM4.5 7.5H15.5M10 7.5V11.8M10 11.8L7.2 16.5M10 11.8L12.8 16.5",
                None,
            ),
            Self::Fullscreen => FluentGlyphSpec::stroke(
                "M3.5 7.5V3.5H7.5M12.5 3.5H16.5V7.5M16.5 12.5V16.5H12.5M7.5 16.5H3.5V12.5",
                None,
            ),
            Self::FullscreenExit => FluentGlyphSpec::stroke(
                "M7.5 3.5V7.5H3.5M16.5 7.5H12.5V3.5M12.5 16.5V12.5H16.5M3.5 12.5H7.5V16.5",
                None,
            ),
            Self::RotateCcw => {
                FluentGlyphSpec::stroke("M4.2 6.2A6.5 6.5 0 1 1 3.6 11.3M3.8 3V6.6H7.4", None)
            }
            Self::SaveAs => FluentGlyphSpec::stroke(
                "M10 16.5H4.5A1 1 0 0 1 3.5 15.5V4.5A1 1 0 0 1 4.5 3.5H13.5L16.5 6.5V10M6.5 3.5V7.5H12.5V3.5M6.5 16.5V12H9.5M14.5 12V17M12 14.5H17",
                None,
            ),
            Self::Duplicate => FluentGlyphSpec::stroke(
                "M8 6.5H15A1.5 1.5 0 0 1 16.5 8V15A1.5 1.5 0 0 1 15 16.5H8A1.5 1.5 0 0 1 6.5 15V8A1.5 1.5 0 0 1 8 6.5ZM13.5 6.5V5A1.5 1.5 0 0 0 12 3.5H5A1.5 1.5 0 0 0 3.5 5V12A1.5 1.5 0 0 0 5 13.5H6.5M11.5 9.5V13.5M9.5 11.5H13.5",
                None,
            ),
            Self::SelectAll => FluentGlyphSpec::stroke(
                "M3.5 6V4.5A1 1 0 0 1 4.5 3.5H6M9 3.5H11M14 3.5H15.5A1 1 0 0 1 16.5 4.5V6M16.5 9V11M16.5 14V15.5A1 1 0 0 1 15.5 16.5H14M11 16.5H9M6 16.5H4.5A1 1 0 0 1 3.5 15.5V14M3.5 11V9M7 7H13V13H7Z",
                None,
            ),
            Self::SelectInvert => FluentGlyphSpec::stroke(
                "M4.5 3.5H15.5A1 1 0 0 1 16.5 4.5V15.5A1 1 0 0 1 15.5 16.5H4.5A1 1 0 0 1 3.5 15.5V4.5A1 1 0 0 1 4.5 3.5ZM16 4L4 16M7.5 16L16 7.5M11.5 16L16 11.5",
                None,
            ),
            Self::Extract => FluentGlyphSpec::stroke(
                "M4 10.5V15A1.5 1.5 0 0 0 5.5 16.5H14.5A1.5 1.5 0 0 0 16 15V10.5M10 12.5V3.5M6.8 6.7L10 3.5L13.2 6.7",
                None,
            ),
            Self::FlipHorizontal => {
                FluentGlyphSpec::stroke("M10 3V17M7.5 5.5L3 14.5H7.5ZM12.5 5.5L17 14.5H12.5Z", None)
            }
            Self::FlipVertical => {
                FluentGlyphSpec::stroke("M3 10H17M5.5 7.5L14.5 3V7.5ZM5.5 12.5L14.5 17V12.5Z", None)
            }
            Self::AlignLeft => FluentGlyphSpec::stroke(
                "M3.5 3V17M6.5 5.5H16V8.5H6.5ZM6.5 11.5H12.5V14.5H6.5Z",
                None,
            ),
            Self::AlignCenterH => FluentGlyphSpec::stroke(
                "M10 3V5.5M10 8.5V11.5M10 14.5V17M4.5 5.5H15.5V8.5H4.5ZM6.5 11.5H13.5V14.5H6.5Z",
                None,
            ),
            Self::AlignRight => FluentGlyphSpec::stroke(
                "M16.5 3V17M4 5.5H13.5V8.5H4ZM7.5 11.5H13.5V14.5H7.5Z",
                None,
            ),
            Self::AlignTop => FluentGlyphSpec::stroke(
                "M3 3.5H17M5.5 6.5H8.5V16H5.5ZM11.5 6.5H14.5V12.5H11.5Z",
                None,
            ),
            Self::AlignCenterV => FluentGlyphSpec::stroke(
                "M3 10H5.5M8.5 10H11.5M14.5 10H17M5.5 4.5H8.5V15.5H5.5ZM11.5 6.5H14.5V13.5H11.5Z",
                None,
            ),
            Self::AlignBottom => FluentGlyphSpec::stroke(
                "M3 16.5H17M5.5 4H8.5V13.5H5.5ZM11.5 7.5H14.5V13.5H11.5Z",
                None,
            ),
            Self::DistributeH => {
                FluentGlyphSpec::stroke("M3.5 3.5V16.5M16.5 3.5V16.5M8 6H12V14H8Z", None)
            }
            Self::DistributeV => {
                FluentGlyphSpec::stroke("M3.5 3.5H16.5M3.5 16.5H16.5M6 8H14V12H6Z", None)
            }
            Self::BringToFront => FluentGlyphSpec::stroke(
                "M7 7H13V13H7ZM3.5 9.5V3.5H9.5V7M3.5 9.5H7M10.5 13V16.5H16.5V10.5H13",
                None,
            ),
            Self::SendToBack => FluentGlyphSpec::stroke(
                "M3.5 3.5H9.5V9.5H3.5ZM10.5 10.5H16.5V16.5H10.5ZM9.5 7H13V10.5M7 9.5V13H10.5",
                None,
            ),
            Self::BringForward => {
                FluentGlyphSpec::stroke("M3.5 3.5H12.5V12.5H3.5ZM12.5 7.5H16.5V16.5H7.5V12.5", None)
            }
            Self::SendBackward => {
                FluentGlyphSpec::stroke("M7.5 7.5H16.5V16.5H7.5ZM7.5 12.5H3.5V3.5H12.5V7.5", None)
            }
            Self::FitToScreen => FluentGlyphSpec::stroke(
                "M3.5 7V4.5A1 1 0 0 1 4.5 3.5H7M13 3.5H15.5A1 1 0 0 1 16.5 4.5V7M16.5 13V15.5A1 1 0 0 1 15.5 16.5H13M7 16.5H4.5A1 1 0 0 1 3.5 15.5V13M7.5 7.5H12.5V12.5H7.5Z",
                None,
            ),
            Self::ActualSize => FluentGlyphSpec::stroke(
                "M4.5 7.2L6 6V14M10 8.2H10.01M10 11.8H10.01M13.5 7.2L15 6V14",
                None,
            ),
            Self::FitWidth => FluentGlyphSpec::stroke(
                "M3.5 4V16M16.5 4V16M6.5 10H13.5M8.5 7.8L6.2 10L8.5 12.2M11.5 7.8L13.8 10L11.5 12.2",
                None,
            ),
            Self::FitHeight => FluentGlyphSpec::stroke(
                "M4 3.5H16M4 16.5H16M10 6.5V13.5M7.8 8.5L10 6.2L12.2 8.5M7.8 11.5L10 13.8L12.2 11.5",
                None,
            ),
            Self::DotGrid => FluentGlyphSpec::filled(
                "M5 3.75A1.25 1.25 0 1 0 5.01 3.75ZM10 3.75A1.25 1.25 0 1 0 10.01 3.75ZM15 3.75A1.25 1.25 0 1 0 15.01 3.75ZM5 8.75A1.25 1.25 0 1 0 5.01 8.75ZM10 8.75A1.25 1.25 0 1 0 10.01 8.75ZM15 8.75A1.25 1.25 0 1 0 15.01 8.75ZM5 13.75A1.25 1.25 0 1 0 5.01 13.75ZM10 13.75A1.25 1.25 0 1 0 10.01 13.75ZM15 13.75A1.25 1.25 0 1 0 15.01 13.75Z",
            ),
            Self::Minimap => FluentGlyphSpec::stroke(
                "M4 4H16A1.5 1.5 0 0 1 17.5 5.5V14.5A1.5 1.5 0 0 1 16 16H4A1.5 1.5 0 0 1 2.5 14.5V5.5A1.5 1.5 0 0 1 4 4ZM10.5 10H15V13.5H10.5Z",
                None,
            ),
            Self::Masonry => FluentGlyphSpec::stroke(
                "M3.5 3.5H8.5V11H3.5ZM3.5 13.5H8.5V16.5H3.5ZM11.5 3.5H16.5V6.5H11.5ZM11.5 9H16.5V16.5H11.5Z",
                None,
            ),
            Self::LayoutRow => FluentGlyphSpec::stroke(
                "M3.5 4.5H6.5V15.5H3.5ZM8.5 4.5H11.5V15.5H8.5ZM13.5 4.5H16.5V15.5H13.5Z",
                None,
            ),
            Self::LayoutColumn => FluentGlyphSpec::stroke(
                "M4.5 3.5H15.5V6.5H4.5ZM4.5 8.5H15.5V11.5H4.5ZM4.5 13.5H15.5V16.5H4.5Z",
                None,
            ),
            Self::GitBranch => FluentGlyphSpec::stroke(
                "M6 3A2.25 2.25 0 1 0 6 7.5A2.25 2.25 0 1 0 6 3ZM6 12.5A2.25 2.25 0 1 0 6 17A2.25 2.25 0 1 0 6 12.5ZM14 5A2.25 2.25 0 1 0 14 9.5A2.25 2.25 0 1 0 14 5ZM6 7.5V12.5M14 9.5C14 11.6 11.8 12.5 8.25 12.5H6",
                None,
            ),
        }
    }

    /// 生成指定变体的标准 SVG 文本。
    #[must_use]
    pub fn to_svg(self, variant: IconVariant) -> String {
        self.spec().to_svg(variant)
    }
}
