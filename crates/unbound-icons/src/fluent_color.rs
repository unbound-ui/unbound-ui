//! 内置原创 MIT 多色渐变图标目录（`FluentColorIcon`）：覆盖设置全分类与文件/工作区身份（ADR-0078）。
//!
//! 契约要点：
//! - 全量 44 项均为原创精简 MIT `20×20` 多色渐变矢量 SVG（每项 `<= 6` 图形元素、`<= 2` 渐变）；
//! - 浅色与深色常规主题共用同一套兼顾双表面对比度的 SVG，走 `u_atlas_rgba[40..48]` + `PRIM_IMAGE`（零重光栅化）；
//! - 高对比度模式下由编译期穷举的 [`FluentColorIcon::fallback_fluent`] 确定性回退至单色 `FluentIcon`。

use crate::fluent::FluentIcon;

/// 内置多色渐变图标分类（供 Showcase 彩色图标浏览器筛选）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum FluentColorCategory {
    /// 设置侧边栏与系统模块分类（21 项）。
    Settings,
    /// 文件资源管理器与工作区身份分类（23 项）。
    FilesAndWorkspace,
}

impl FluentColorCategory {
    /// 全部分类清单。
    pub const ALL: &'static [Self] = &[Self::Settings, Self::FilesAndWorkspace];

    /// 英文分类标签。
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Settings => "Settings",
            Self::FilesAndWorkspace => "Files & Workspace",
        }
    }
}

/// 内置原创 MIT 多色渐变图标枚举（共 44 项，编译期穷举绑定 `fallback_fluent()`）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum FluentColorIcon {
    // ── Settings（21 项）──
    Home,
    System,
    Appearance,
    Background,
    Display,
    Language,
    Motion,
    Network,
    Updates,
    BluetoothDevices,
    Apps,
    Accounts,
    PrivacySecurity,
    Accessibility,
    Storage,
    Shortcuts,
    Viewer,
    AudioVideo,
    Performance,
    About,
    Advanced,

    // ── Files & Workspace（23 项）──
    Folder,
    FolderOpen,
    FolderDesktop,
    FolderDocuments,
    FolderDownloads,
    FolderPictures,
    FolderMusic,
    FolderVideos,
    Gallery,
    ThisPc,
    Drive,
    NetworkDrive,
    RecycleBin,
    Favorites,
    Tag,
    ImageFile,
    VideoFile,
    AudioFile,
    DocumentFile,
    ArchiveFile,
    Workspace,
    TaskCenter,
    Settings,
}

impl FluentColorIcon {
    /// 全部 44 项内置多色渐变图标清单（供 Showcase 展厅与全覆盖光栅化单测遍历）。
    pub const ALL: &'static [Self] = &[
        Self::Home,
        Self::System,
        Self::Appearance,
        Self::Background,
        Self::Display,
        Self::Language,
        Self::Motion,
        Self::Network,
        Self::Updates,
        Self::BluetoothDevices,
        Self::Apps,
        Self::Accounts,
        Self::PrivacySecurity,
        Self::Accessibility,
        Self::Storage,
        Self::Shortcuts,
        Self::Viewer,
        Self::AudioVideo,
        Self::Performance,
        Self::About,
        Self::Advanced,
        Self::Folder,
        Self::FolderOpen,
        Self::FolderDesktop,
        Self::FolderDocuments,
        Self::FolderDownloads,
        Self::FolderPictures,
        Self::FolderMusic,
        Self::FolderVideos,
        Self::Gallery,
        Self::ThisPc,
        Self::Drive,
        Self::NetworkDrive,
        Self::RecycleBin,
        Self::Favorites,
        Self::Tag,
        Self::ImageFile,
        Self::VideoFile,
        Self::AudioFile,
        Self::DocumentFile,
        Self::ArchiveFile,
        Self::Workspace,
        Self::TaskCenter,
        Self::Settings,
    ];

    /// 返回可读英文图标名。
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Home => "Home",
            Self::System => "System",
            Self::Appearance => "Appearance",
            Self::Background => "Background",
            Self::Display => "Display",
            Self::Language => "Language",
            Self::Motion => "Motion",
            Self::Network => "Network",
            Self::Updates => "Updates",
            Self::BluetoothDevices => "BluetoothDevices",
            Self::Apps => "Apps",
            Self::Accounts => "Accounts",
            Self::PrivacySecurity => "PrivacySecurity",
            Self::Accessibility => "Accessibility",
            Self::Storage => "Storage",
            Self::Shortcuts => "Shortcuts",
            Self::Viewer => "Viewer",
            Self::AudioVideo => "AudioVideo",
            Self::Performance => "Performance",
            Self::About => "About",
            Self::Advanced => "Advanced",
            Self::Folder => "Folder",
            Self::FolderOpen => "FolderOpen",
            Self::FolderDesktop => "FolderDesktop",
            Self::FolderDocuments => "FolderDocuments",
            Self::FolderDownloads => "FolderDownloads",
            Self::FolderPictures => "FolderPictures",
            Self::FolderMusic => "FolderMusic",
            Self::FolderVideos => "FolderVideos",
            Self::Gallery => "Gallery",
            Self::ThisPc => "ThisPc",
            Self::Drive => "Drive",
            Self::NetworkDrive => "NetworkDrive",
            Self::RecycleBin => "RecycleBin",
            Self::Favorites => "Favorites",
            Self::Tag => "Tag",
            Self::ImageFile => "ImageFile",
            Self::VideoFile => "VideoFile",
            Self::AudioFile => "AudioFile",
            Self::DocumentFile => "DocumentFile",
            Self::ArchiveFile => "ArchiveFile",
            Self::Workspace => "Workspace",
            Self::TaskCenter => "TaskCenter",
            Self::Settings => "Settings",
        }
    }

    /// 返回图标所属语义分类。
    #[must_use]
    pub const fn category(self) -> FluentColorCategory {
        match self {
            Self::Home
            | Self::System
            | Self::Appearance
            | Self::Background
            | Self::Display
            | Self::Language
            | Self::Motion
            | Self::Network
            | Self::Updates
            | Self::BluetoothDevices
            | Self::Apps
            | Self::Accounts
            | Self::PrivacySecurity
            | Self::Accessibility
            | Self::Storage
            | Self::Shortcuts
            | Self::Viewer
            | Self::AudioVideo
            | Self::Performance
            | Self::About
            | Self::Advanced => FluentColorCategory::Settings,
            Self::Folder
            | Self::FolderOpen
            | Self::FolderDesktop
            | Self::FolderDocuments
            | Self::FolderDownloads
            | Self::FolderPictures
            | Self::FolderMusic
            | Self::FolderVideos
            | Self::Gallery
            | Self::ThisPc
            | Self::Drive
            | Self::NetworkDrive
            | Self::RecycleBin
            | Self::Favorites
            | Self::Tag
            | Self::ImageFile
            | Self::VideoFile
            | Self::AudioFile
            | Self::DocumentFile
            | Self::ArchiveFile
            | Self::Workspace
            | Self::TaskCenter
            | Self::Settings => FluentColorCategory::FilesAndWorkspace,
        }
    }

    /// 返回高对比度模式下的确定性单色线框回退图标（编译期穷举）。
    #[must_use]
    pub const fn fallback_fluent(self) -> FluentIcon {
        match self {
            Self::Home => FluentIcon::Home,
            Self::System => FluentIcon::Computer,
            Self::Appearance => FluentIcon::Palette,
            Self::Background => FluentIcon::Image,
            Self::Display => FluentIcon::Display,
            Self::Language => FluentIcon::Globe,
            Self::Motion => FluentIcon::Sparkles,
            Self::Network => FluentIcon::Wifi,
            Self::Updates => FluentIcon::Sync,
            Self::BluetoothDevices => FluentIcon::Bluetooth,
            Self::Apps => FluentIcon::AllApps,
            Self::Accounts => FluentIcon::User,
            Self::PrivacySecurity => FluentIcon::Shield,
            Self::Accessibility => FluentIcon::Accessibility,
            Self::Storage => FluentIcon::Drive,
            Self::Shortcuts => FluentIcon::Keyboard,
            Self::Viewer => FluentIcon::Eye,
            Self::AudioVideo => FluentIcon::Volume,
            Self::Performance => FluentIcon::Pulse,
            Self::About => FluentIcon::Info,
            Self::Advanced => FluentIcon::Sliders,
            Self::Folder => FluentIcon::Folder,
            Self::FolderOpen => FluentIcon::FolderOpen,
            Self::FolderDesktop => FluentIcon::Desktop,
            Self::FolderDocuments => FluentIcon::Documents,
            Self::FolderDownloads => FluentIcon::Download,
            Self::FolderPictures => FluentIcon::Pictures,
            Self::FolderMusic => FluentIcon::Music,
            Self::FolderVideos => FluentIcon::Videos,
            Self::Gallery => FluentIcon::Image,
            Self::ThisPc => FluentIcon::Computer,
            Self::Drive => FluentIcon::Drive,
            Self::NetworkDrive => FluentIcon::Cloud,
            Self::RecycleBin => FluentIcon::Trash,
            Self::Favorites => FluentIcon::Star,
            Self::Tag => FluentIcon::Tag,
            Self::ImageFile => FluentIcon::Image,
            Self::VideoFile => FluentIcon::Video,
            Self::AudioFile => FluentIcon::Audio,
            Self::DocumentFile => FluentIcon::FileText,
            Self::ArchiveFile => FluentIcon::Archive,
            Self::Workspace => FluentIcon::Layers,
            Self::TaskCenter => FluentIcon::Dashboard,
            Self::Settings => FluentIcon::Settings,
        }
    }

    /// 返回原创精简 MIT `20×20` 多色渐变 SVG 文档（每项 `<= 6` 路径/图形、`<= 2` 渐变）。
    #[must_use]
    pub const fn svg(self) -> &'static str {
        match self {
            // ── Settings（21 项）──
            Self::Home => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="2" y1="2" x2="18" y2="18" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#38BDF8"/><stop offset="1" stop-color="#2563EB"/></linearGradient><linearGradient id="b" x1="8" y1="10" x2="12" y2="17" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#FDE047"/><stop offset="1" stop-color="#F59E0B"/></linearGradient></defs><path d="M3.5 9.2L10 3.2L16.5 9.2V16A1.5 1.5 0 0 1 15 17.5H5A1.5 1.5 0 0 1 3.5 16V9.2Z" fill="url(#a)"/><path d="M2 9.6L10 2.4L18 9.6" fill="none" stroke="#1D4ED8" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/><rect x="8" y="11.5" width="4" height="6" rx="1" fill="url(#b)"/></svg>"##
            }
            Self::System => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="2" y1="3" x2="18" y2="14" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#38BDF8"/><stop offset="1" stop-color="#1D4ED8"/></linearGradient><linearGradient id="b" x1="6" y1="14" x2="14" y2="17.5" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#94A3B8"/><stop offset="1" stop-color="#64748B"/></linearGradient></defs><rect x="2" y="3" width="16" height="11" rx="2" fill="url(#a)"/><path d="M4.5 6.5H11.5M4.5 9.5H8.5" stroke="#E0F2FE" stroke-width="1.4" stroke-linecap="round"/><path d="M8 14H12L13 17H7L8 14Z" fill="url(#b)"/><rect x="6" y="16.2" width="8" height="1.3" rx="0.65" fill="#475569"/></svg>"##
            }
            Self::Appearance => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="2" y1="2" x2="18" y2="18" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#C084FC"/><stop offset="1" stop-color="#6366F1"/></linearGradient></defs><path d="M10 2.5A7.5 7.5 0 1 0 11.4 17.4A1.6 1.6 0 0 0 12.6 14.8A1.4 1.4 0 0 1 13.7 12.5H15.2A2.3 2.3 0 0 0 17.5 10.2A7.6 7.6 0 0 0 10 2.5Z" fill="url(#a)"/><circle cx="6.8" cy="8.2" r="1.3" fill="#FDE047"/><circle cx="10.2" cy="6.2" r="1.3" fill="#34D399"/><circle cx="13.5" cy="8.2" r="1.3" fill="#FB7185"/><circle cx="6.8" cy="12" r="1.3" fill="#38BDF8"/></svg>"##
            }
            Self::Background => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="2" y1="3" x2="18" y2="17" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#38BDF8"/><stop offset="1" stop-color="#6366F1"/></linearGradient><linearGradient id="b" x1="3" y1="10" x2="17" y2="17" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#34D399"/><stop offset="1" stop-color="#059669"/></linearGradient></defs><rect x="2" y="3" width="16" height="14" rx="2.2" fill="url(#a)"/><circle cx="13.5" cy="7" r="1.8" fill="#FDE047"/><path d="M2 14.5L7.2 9.8L11.2 13.2L14 10.8L18 14.5V14.8A2.2 2.2 0 0 1 15.8 17H4.2A2.2 2.2 0 0 1 2 14.8V14.5Z" fill="url(#b)"/></svg>"##
            }
            Self::Display => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="2" y1="3" x2="18" y2="14" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#22D3EE"/><stop offset="1" stop-color="#0284C7"/></linearGradient><linearGradient id="b" x1="6" y1="5" x2="14" y2="12" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#FDE047"/><stop offset="1" stop-color="#F97316"/></linearGradient></defs><rect x="2" y="3" width="16" height="11" rx="2" fill="url(#a)"/><circle cx="10" cy="8.5" r="2.6" fill="url(#b)"/><rect x="8.8" y="14" width="2.4" height="2.4" fill="#64748B"/><rect x="6" y="16" width="8" height="1.5" rx="0.75" fill="#475569"/></svg>"##
            }
            Self::Language => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="2.5" y1="2.5" x2="17.5" y2="17.5" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#38BDF8"/><stop offset="1" stop-color="#2563EB"/></linearGradient></defs><circle cx="10" cy="10" r="7.5" fill="url(#a)"/><path d="M10 2.8C12 5 12 15 10 17.2C8 15 8 5 10 2.8Z" fill="none" stroke="#E0F2FE" stroke-width="1.3"/><path d="M3.2 7.5H16.8M3.2 12.5H16.8" stroke="#E0F2FE" stroke-width="1.3"/></svg>"##
            }
            Self::Motion => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="3" y1="2" x2="17" y2="18" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#F472B6"/><stop offset="1" stop-color="#8B5CF6"/></linearGradient><linearGradient id="b" x1="2" y1="12" x2="10" y2="18" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#38BDF8"/><stop offset="1" stop-color="#6366F1"/></linearGradient></defs><path d="M12 2.5L13.5 6.8L17.8 8.3L13.5 9.8L12 14.1L10.5 9.8L6.2 8.3L10.5 6.8L12 2.5Z" fill="url(#a)"/><path d="M6 12L6.9 14.3L9.2 15.2L6.9 16.1L6 18.4L5.1 16.1L2.8 15.2L5.1 14.3L6 12Z" fill="url(#b)"/></svg>"##
            }
            Self::Network => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="2" y1="4" x2="18" y2="16" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#22D3EE"/><stop offset="1" stop-color="#2563EB"/></linearGradient></defs><path d="M2.5 7.6C6.8 3.6 13.2 3.6 17.5 7.6" fill="none" stroke="url(#a)" stroke-width="2" stroke-linecap="round"/><path d="M5.2 10.7C8 8.2 12 8.2 14.8 10.7" fill="none" stroke="url(#a)" stroke-width="2" stroke-linecap="round"/><path d="M7.9 13.6C9.1 12.5 10.9 12.5 12.1 13.6" fill="none" stroke="#38BDF8" stroke-width="2" stroke-linecap="round"/><circle cx="10" cy="16.2" r="1.4" fill="#1D4ED8"/></svg>"##
            }
            Self::Updates => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="3" y1="3" x2="17" y2="17" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#34D399"/><stop offset="1" stop-color="#0284C7"/></linearGradient></defs><path d="M16.5 9.5A6.5 6.5 0 0 0 5.4 5.4" fill="none" stroke="url(#a)" stroke-width="2" stroke-linecap="round"/><path d="M3.5 10.5A6.5 6.5 0 0 0 14.6 14.6" fill="none" stroke="#0EA5E9" stroke-width="2" stroke-linecap="round"/><path d="M14.2 3.5H17V6.3Z" fill="#10B981"/><path d="M5.8 16.5H3V13.7Z" fill="#0284C7"/></svg>"##
            }
            Self::BluetoothDevices => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="3" y1="2" x2="17" y2="18" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#38BDF8"/><stop offset="1" stop-color="#2563EB"/></linearGradient></defs><rect x="3" y="2" width="14" height="16" rx="7" fill="url(#a)"/><path d="M7.2 7.2L12.8 12.6L10 15.2V4.8L12.8 7.4L7.2 12.8" fill="none" stroke="#FFFFFF" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/></svg>"##
            }
            Self::Apps => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="2" y1="2" x2="9" y2="9" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#38BDF8"/><stop offset="1" stop-color="#2563EB"/></linearGradient><linearGradient id="b" x1="11" y1="11" x2="18" y2="18" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#C084FC"/><stop offset="1" stop-color="#7C3AED"/></linearGradient></defs><rect x="2.5" y="2.5" width="6.5" height="6.5" rx="1.6" fill="url(#a)"/><rect x="11" y="2.5" width="6.5" height="6.5" rx="1.6" fill="#34D399"/><rect x="2.5" y="11" width="6.5" height="6.5" rx="1.6" fill="#FBBF24"/><rect x="11" y="11" width="6.5" height="6.5" rx="1.6" fill="url(#b)"/></svg>"##
            }
            Self::Accounts => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="6" y1="3" x2="14" y2="10" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#60A5FA"/><stop offset="1" stop-color="#2563EB"/></linearGradient><linearGradient id="b" x1="3" y1="11" x2="17" y2="18" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#38BDF8"/><stop offset="1" stop-color="#1D4ED8"/></linearGradient></defs><circle cx="10" cy="6.5" r="3.4" fill="url(#a)"/><path d="M3.5 16.2C3.5 13.1 6.4 11.2 10 11.2C13.6 11.2 16.5 13.1 16.5 16.2A1.3 1.3 0 0 1 15.2 17.5H4.8A1.3 1.3 0 0 1 3.5 16.2Z" fill="url(#b)"/></svg>"##
            }
            Self::PrivacySecurity => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="3" y1="2" x2="17" y2="18" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#34D399"/><stop offset="1" stop-color="#059669"/></linearGradient></defs><path d="M10 2.2L16.5 4.8V9.8C16.5 13.8 13.7 16.6 10 18C6.3 16.6 3.5 13.8 3.5 9.8V4.8L10 2.2Z" fill="url(#a)"/><path d="M7.2 10.1L9.2 12.1L13.2 8.1" fill="none" stroke="#FFFFFF" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>"##
            }
            Self::Accessibility => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="2.5" y1="2.5" x2="17.5" y2="17.5" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#38BDF8"/><stop offset="1" stop-color="#4F46E5"/></linearGradient></defs><circle cx="10" cy="10" r="7.5" fill="url(#a)"/><circle cx="10" cy="6.2" r="1.3" fill="#FFFFFF"/><path d="M6.2 9H13.8M10 9V12.2M10 12.2L7.8 15.2M10 12.2L12.2 15.2" fill="none" stroke="#FFFFFF" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/></svg>"##
            }
            Self::Storage => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="2" y1="5" x2="18" y2="16" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#94A3B8"/><stop offset="1" stop-color="#475569"/></linearGradient><linearGradient id="b" x1="4" y1="11" x2="12" y2="14" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#38BDF8"/><stop offset="1" stop-color="#2563EB"/></linearGradient></defs><rect x="2.5" y="4.5" width="15" height="11" rx="2" fill="url(#a)"/><rect x="4.5" y="11.8" width="7.5" height="1.8" rx="0.9" fill="url(#b)"/><circle cx="14.8" cy="12.7" r="1" fill="#34D399"/></svg>"##
            }
            Self::Shortcuts => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="2" y1="4.5" x2="18" y2="15.5" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#818CF8"/><stop offset="1" stop-color="#4F46E5"/></linearGradient></defs><rect x="2" y="4.5" width="16" height="11" rx="2.2" fill="url(#a)"/><path d="M5 8H6.5M8.5 8H10M12 8H15M5 10.8H7.5M9.5 10.8H11.5M13.5 10.8H15M6.5 13.2H13.5" stroke="#EEF2FF" stroke-width="1.5" stroke-linecap="round"/></svg>"##
            }
            Self::Viewer => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="2" y1="5" x2="18" y2="15" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#38BDF8"/><stop offset="1" stop-color="#0284C7"/></linearGradient><linearGradient id="b" x1="7.5" y1="7.5" x2="12.5" y2="12.5" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#1E3A8A"/><stop offset="1" stop-color="#4338CA"/></linearGradient></defs><path d="M2 10C4.2 6.2 7 4.8 10 4.8C13 4.8 15.8 6.2 18 10C15.8 13.8 13 15.2 10 15.2C7 15.2 4.2 13.8 2 10Z" fill="url(#a)"/><circle cx="10" cy="10" r="2.8" fill="#FFFFFF"/><circle cx="10" cy="10" r="1.5" fill="url(#b)"/></svg>"##
            }
            Self::AudioVideo => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="2" y1="4" x2="14" y2="16" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#F472B6"/><stop offset="1" stop-color="#DB2777"/></linearGradient><linearGradient id="b" x1="12" y1="5" x2="18" y2="15" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#38BDF8"/><stop offset="1" stop-color="#2563EB"/></linearGradient></defs><path d="M3 8H6.5L11 4.2V15.8L6.5 12H3A1 1 0 0 1 2 11V9A1 1 0 0 1 3 8Z" fill="url(#a)"/><path d="M13.5 7.4C14.8 8.7 14.8 11.3 13.5 12.6M15.8 5.2C18 7.7 18 12.3 15.8 14.8" fill="none" stroke="url(#b)" stroke-width="1.6" stroke-linecap="round"/></svg>"##
            }
            Self::Performance => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="2" y1="4" x2="18" y2="16" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#34D399"/><stop offset="1" stop-color="#0EA5E9"/></linearGradient><linearGradient id="b" x1="9" y1="6" x2="14" y2="13" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#FBBF24"/><stop offset="1" stop-color="#F97316"/></linearGradient></defs><path d="M3 14.5A7.5 7.5 0 1 1 17 14.5" fill="none" stroke="url(#a)" stroke-width="2.4" stroke-linecap="round"/><path d="M10 13L13.8 8.2" stroke="url(#b)" stroke-width="1.8" stroke-linecap="round"/><circle cx="10" cy="13.2" r="1.8" fill="#F97316"/></svg>"##
            }
            Self::About => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="2.5" y1="2.5" x2="17.5" y2="17.5" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#38BDF8"/><stop offset="1" stop-color="#2563EB"/></linearGradient></defs><circle cx="10" cy="10" r="7.5" fill="url(#a)"/><circle cx="10" cy="6.6" r="1.1" fill="#FFFFFF"/><rect x="9.1" y="9" width="1.8" height="5.2" rx="0.9" fill="#FFFFFF"/></svg>"##
            }
            Self::Advanced => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="3" y1="4" x2="17" y2="16" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#818CF8"/><stop offset="1" stop-color="#2563EB"/></linearGradient></defs><path d="M3 6H17M3 10H17M3 14H17" stroke="#94A3B8" stroke-width="1.8" stroke-linecap="round"/><circle cx="7" cy="6" r="2.1" fill="url(#a)"/><circle cx="13" cy="10" r="2.1" fill="#34D399"/><circle cx="8.5" cy="14" r="2.1" fill="#F59E0B"/></svg>"##
            }

            // ── Files & Workspace（23 项）──
            Self::Folder => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="2" y1="4" x2="18" y2="16" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#FDE047"/><stop offset="1" stop-color="#F59E0B"/></linearGradient><linearGradient id="b" x1="2" y1="7" x2="18" y2="16.5" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#FBBF24"/><stop offset="1" stop-color="#D97706"/></linearGradient></defs><path d="M2.5 5.5A1.8 1.8 0 0 1 4.3 3.7H7.8L9.5 5.5H15.7A1.8 1.8 0 0 1 17.5 7.3V14.7A1.8 1.8 0 0 1 15.7 16.5H4.3A1.8 1.8 0 0 1 2.5 14.7V5.5Z" fill="url(#a)"/><rect x="2.5" y="7.5" width="15" height="9" rx="1.6" fill="url(#b)"/></svg>"##
            }
            Self::FolderOpen => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="2" y1="3.5" x2="16" y2="12" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#F59E0B"/><stop offset="1" stop-color="#B45309"/></linearGradient><linearGradient id="b" x1="2" y1="8" x2="18" y2="16.5" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#FDE047"/><stop offset="1" stop-color="#F59E0B"/></linearGradient></defs><path d="M2.5 5.5A1.8 1.8 0 0 1 4.3 3.7H7.8L9.5 5.5H15.5A1.5 1.5 0 0 1 17 7V9H2.5V5.5Z" fill="url(#a)"/><path d="M2 8.5H17.8L16.2 15.2A1.6 1.6 0 0 1 14.6 16.5H4.2A1.6 1.6 0 0 1 2.6 15L2 8.5Z" fill="url(#b)"/></svg>"##
            }
            Self::FolderDesktop => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="2" y1="3.5" x2="18" y2="14" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#38BDF8"/><stop offset="1" stop-color="#2563EB"/></linearGradient></defs><rect x="2" y="3.5" width="16" height="10.5" rx="2" fill="url(#a)"/><rect x="4" y="11" width="12" height="1.5" rx="0.75" fill="#E0F2FE"/><path d="M8.2 14H11.8L12.5 16.5H7.5L8.2 14Z" fill="#64748B"/></svg>"##
            }
            Self::FolderDocuments => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="2" y1="4" x2="18" y2="16.5" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#60A5FA"/><stop offset="1" stop-color="#2563EB"/></linearGradient></defs><path d="M2.5 5.5A1.8 1.8 0 0 1 4.3 3.7H7.8L9.5 5.5H15.7A1.8 1.8 0 0 1 17.5 7.3V14.7A1.8 1.8 0 0 1 15.7 16.5H4.3A1.8 1.8 0 0 1 2.5 14.7V5.5Z" fill="url(#a)"/><path d="M6.5 9.5H13.5M6.5 12.2H11.5" stroke="#EFF6FF" stroke-width="1.5" stroke-linecap="round"/></svg>"##
            }
            Self::FolderDownloads => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="2" y1="4" x2="18" y2="16.5" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#34D399"/><stop offset="1" stop-color="#059669"/></linearGradient></defs><path d="M2.5 5.5A1.8 1.8 0 0 1 4.3 3.7H7.8L9.5 5.5H15.7A1.8 1.8 0 0 1 17.5 7.3V14.7A1.8 1.8 0 0 1 15.7 16.5H4.3A1.8 1.8 0 0 1 2.5 14.7V5.5Z" fill="url(#a)"/><path d="M10 8V13.2M7.6 11L10 13.4L12.4 11" fill="none" stroke="#FFFFFF" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>"##
            }
            Self::FolderPictures => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="2" y1="4" x2="18" y2="16.5" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#22D3EE"/><stop offset="1" stop-color="#0284C7"/></linearGradient></defs><path d="M2.5 5.5A1.8 1.8 0 0 1 4.3 3.7H7.8L9.5 5.5H15.7A1.8 1.8 0 0 1 17.5 7.3V14.7A1.8 1.8 0 0 1 15.7 16.5H4.3A1.8 1.8 0 0 1 2.5 14.7V5.5Z" fill="url(#a)"/><circle cx="13.2" cy="9.2" r="1.2" fill="#FDE047"/><path d="M4.8 14.5L8.2 10.8L10.8 13.2L12.8 11.4L15.2 14.5H4.8Z" fill="#E0F2FE"/></svg>"##
            }
            Self::FolderMusic => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="2" y1="4" x2="18" y2="16.5" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#F472B6"/><stop offset="1" stop-color="#DB2777"/></linearGradient></defs><path d="M2.5 5.5A1.8 1.8 0 0 1 4.3 3.7H7.8L9.5 5.5H15.7A1.8 1.8 0 0 1 17.5 7.3V14.7A1.8 1.8 0 0 1 15.7 16.5H4.3A1.8 1.8 0 0 1 2.5 14.7V5.5Z" fill="url(#a)"/><path d="M9.5 13.4V8.5L13.5 7.8V12.4" fill="none" stroke="#FFFFFF" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/><circle cx="8.3" cy="13.4" r="1.2" fill="#FFFFFF"/><circle cx="12.3" cy="12.4" r="1.2" fill="#FFFFFF"/></svg>"##
            }
            Self::FolderVideos => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="2" y1="4" x2="18" y2="16.5" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#A78BFA"/><stop offset="1" stop-color="#7C3AED"/></linearGradient></defs><path d="M2.5 5.5A1.8 1.8 0 0 1 4.3 3.7H7.8L9.5 5.5H15.7A1.8 1.8 0 0 1 17.5 7.3V14.7A1.8 1.8 0 0 1 15.7 16.5H4.3A1.8 1.8 0 0 1 2.5 14.7V5.5Z" fill="url(#a)"/><path d="M8.5 8.5L13.2 11L8.5 13.5V8.5Z" fill="#FFFFFF"/></svg>"##
            }
            Self::Gallery => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="2" y1="3" x2="15" y2="15" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#C084FC"/><stop offset="1" stop-color="#6366F1"/></linearGradient><linearGradient id="b" x1="5" y1="5" x2="18" y2="17" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#38BDF8"/><stop offset="1" stop-color="#0284C7"/></linearGradient></defs><rect x="2" y="2.8" width="12.5" height="11" rx="2" fill="url(#a)"/><rect x="5.5" y="6.2" width="12.5" height="11" rx="2" fill="url(#b)"/><circle cx="14.5" cy="9.5" r="1.3" fill="#FDE047"/><path d="M6.8 15.2L10.2 11.8L12.8 14L14.8 12.2L16.8 15.2H6.8Z" fill="#E0F2FE"/></svg>"##
            }
            Self::ThisPc => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="2" y1="3" x2="18" y2="13.5" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#60A5FA"/><stop offset="1" stop-color="#1D4ED8"/></linearGradient></defs><rect x="2" y="3" width="16" height="10.5" rx="2" fill="url(#a)"/><rect x="4" y="5" width="12" height="6.5" rx="1" fill="#BAE6FD"/><path d="M8 13.5H12L13 16.5H7L8 13.5Z" fill="#64748B"/><rect x="5.5" y="16" width="9" height="1.4" rx="0.7" fill="#475569"/></svg>"##
            }
            Self::Drive => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="2" y1="5" x2="18" y2="15" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#CBD5E1"/><stop offset="1" stop-color="#64748B"/></linearGradient></defs><path d="M3.8 5.5A1.6 1.6 0 0 1 5.3 4.5H14.7A1.6 1.6 0 0 1 16.2 5.5L17.8 11.2V14A1.5 1.5 0 0 1 16.3 15.5H3.7A1.5 1.5 0 0 1 2.2 14V11.2L3.8 5.5Z" fill="url(#a)"/><rect x="2.2" y="11" width="15.6" height="4.5" rx="1.4" fill="#475569"/><rect x="4.5" y="12.6" width="6.5" height="1.4" rx="0.7" fill="#38BDF8"/><circle cx="14.8" cy="13.3" r="0.9" fill="#34D399"/></svg>"##
            }
            Self::NetworkDrive => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="3" y1="3" x2="17" y2="12" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#38BDF8"/><stop offset="1" stop-color="#2563EB"/></linearGradient></defs><rect x="3" y="3.5" width="14" height="8.5" rx="2" fill="url(#a)"/><circle cx="14.2" cy="9.2" r="1" fill="#A7F3D0"/><path d="M10 12V15.5M5 15.5H15" stroke="#64748B" stroke-width="1.6" stroke-linecap="round"/><rect x="8.2" y="14.2" width="3.6" height="2.6" rx="0.8" fill="#0284C7"/></svg>"##
            }
            Self::RecycleBin => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="4" y1="5" x2="16" y2="17.5" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#94A3B8"/><stop offset="1" stop-color="#475569"/></linearGradient></defs><path d="M7.5 3.5A1 1 0 0 1 8.5 2.5H11.5A1 1 0 0 1 12.5 3.5V4.8H7.5V3.5Z" fill="#64748B"/><rect x="3.5" y="4.5" width="13" height="1.8" rx="0.9" fill="#64748B"/><path d="M4.8 6.5H15.2L14.2 16A1.6 1.6 0 0 1 12.6 17.5H7.4A1.6 1.6 0 0 1 5.8 16L4.8 6.5Z" fill="url(#a)"/><path d="M8 9.2L8.4 14.8M10 9.2V14.8M12 9.2L11.6 14.8" stroke="#E2E8F0" stroke-width="1.3" stroke-linecap="round"/></svg>"##
            }
            Self::Favorites => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="3" y1="2.5" x2="17" y2="17.5" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#FDE047"/><stop offset="1" stop-color="#F59E0B"/></linearGradient></defs><path d="M10 2.5L12.3 7.1L17.4 7.8L13.7 11.4L14.6 16.5L10 14.1L5.4 16.5L6.3 11.4L2.6 7.8L7.7 7.1L10 2.5Z" fill="url(#a)"/></svg>"##
            }
            Self::Tag => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="3" y1="3" x2="17" y2="17" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#FB7185"/><stop offset="1" stop-color="#E11D48"/></linearGradient></defs><path d="M3 4.8A1.8 1.8 0 0 1 4.8 3H9.5A1.8 1.8 0 0 1 10.8 3.5L16.8 9.5A1.8 1.8 0 0 1 16.8 12L12 16.8A1.8 1.8 0 0 1 9.5 16.8L3.5 10.8A1.8 1.8 0 0 1 3 9.5V4.8Z" fill="url(#a)"/><circle cx="7.2" cy="7.2" r="1.4" fill="#FFF1F2"/></svg>"##
            }
            Self::ImageFile => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="4" y1="2.5" x2="16" y2="17.5" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#38BDF8"/><stop offset="1" stop-color="#0284C7"/></linearGradient></defs><path d="M4.5 2.5H12L16 6.5V16A1.5 1.5 0 0 1 14.5 17.5H5.5A1.5 1.5 0 0 1 4 16V4A1.5 1.5 0 0 1 4.5 2.5Z" fill="url(#a)"/><path d="M12 2.5V6.5H16Z" fill="#BAE6FD"/><circle cx="8" cy="9.2" r="1.2" fill="#FDE047"/><path d="M5.5 15.2L9.2 11.5L11.6 13.6L13 12.2L14.8 15.2H5.5Z" fill="#E0F2FE"/></svg>"##
            }
            Self::VideoFile => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="4" y1="2.5" x2="16" y2="17.5" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#A78BFA"/><stop offset="1" stop-color="#6D28D9"/></linearGradient></defs><path d="M4.5 2.5H12L16 6.5V16A1.5 1.5 0 0 1 14.5 17.5H5.5A1.5 1.5 0 0 1 4 16V4A1.5 1.5 0 0 1 4.5 2.5Z" fill="url(#a)"/><path d="M12 2.5V6.5H16Z" fill="#DDD6FE"/><path d="M8.5 9.2L13 11.8L8.5 14.4V9.2Z" fill="#FFFFFF"/></svg>"##
            }
            Self::AudioFile => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="4" y1="2.5" x2="16" y2="17.5" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#F472B6"/><stop offset="1" stop-color="#BE185D"/></linearGradient></defs><path d="M4.5 2.5H12L16 6.5V16A1.5 1.5 0 0 1 14.5 17.5H5.5A1.5 1.5 0 0 1 4 16V4A1.5 1.5 0 0 1 4.5 2.5Z" fill="url(#a)"/><path d="M12 2.5V6.5H16Z" fill="#FBCFE8"/><path d="M9.5 14V9.5L13 8.8V13" fill="none" stroke="#FFFFFF" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/><circle cx="8.4" cy="14" r="1.2" fill="#FFFFFF"/><circle cx="11.9" cy="13" r="1.2" fill="#FFFFFF"/></svg>"##
            }
            Self::DocumentFile => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="4" y1="2.5" x2="16" y2="17.5" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#60A5FA"/><stop offset="1" stop-color="#1D4ED8"/></linearGradient></defs><path d="M4.5 2.5H12L16 6.5V16A1.5 1.5 0 0 1 14.5 17.5H5.5A1.5 1.5 0 0 1 4 16V4A1.5 1.5 0 0 1 4.5 2.5Z" fill="url(#a)"/><path d="M12 2.5V6.5H16Z" fill="#BFDBFE"/><path d="M6.8 9.8H13.2M6.8 12.2H13.2M6.8 14.6H10.8" stroke="#EFF6FF" stroke-width="1.4" stroke-linecap="round"/></svg>"##
            }
            Self::ArchiveFile => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="4" y1="2.5" x2="16" y2="17.5" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#FBBF24"/><stop offset="1" stop-color="#D97706"/></linearGradient></defs><path d="M4.5 2.5H12L16 6.5V16A1.5 1.5 0 0 1 14.5 17.5H5.5A1.5 1.5 0 0 1 4 16V4A1.5 1.5 0 0 1 4.5 2.5Z" fill="url(#a)"/><path d="M12 2.5V6.5H16Z" fill="#FEF08A"/><path d="M9.5 4.8V6.2M9.5 7.6V9M9.5 10.4V11.8" stroke="#78350F" stroke-width="1.8" stroke-linecap="round"/><rect x="8.1" y="12.6" width="2.8" height="2.6" rx="0.7" fill="#78350F"/></svg>"##
            }
            Self::Workspace => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="2" y1="3" x2="18" y2="10" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#38BDF8"/><stop offset="1" stop-color="#2563EB"/></linearGradient><linearGradient id="b" x1="2" y1="10" x2="18" y2="17" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#818CF8"/><stop offset="1" stop-color="#4F46E5"/></linearGradient></defs><path d="M10 3L17.5 6.8L10 10.6L2.5 6.8L10 3Z" fill="url(#a)"/><path d="M2.5 10.2L10 14L17.5 10.2" fill="none" stroke="url(#b)" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/><path d="M2.5 13.5L10 17.2L17.5 13.5" fill="none" stroke="#6366F1" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>"##
            }
            Self::TaskCenter => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="3" y1="3" x2="17" y2="17" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#34D399"/><stop offset="1" stop-color="#0D9488"/></linearGradient></defs><rect x="2.5" y="2.5" width="15" height="15" rx="3" fill="url(#a)"/><path d="M6.2 7.5L7.6 8.9L10.2 6.3M12 7.6H14.5M6.2 12.6L7.6 14L10.2 11.4M12 12.8H14.5" fill="none" stroke="#FFFFFF" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>"##
            }
            Self::Settings => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="a" x1="2.5" y1="2.5" x2="17.5" y2="17.5" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#94A3B8"/><stop offset="1" stop-color="#475569"/></linearGradient><linearGradient id="b" x1="7" y1="7" x2="13" y2="13" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#38BDF8"/><stop offset="1" stop-color="#2563EB"/></linearGradient></defs><path d="M8.6 2.5H11.4L12 4.7C12.6 4.9 13.2 5.2 13.7 5.6L15.8 4.8L17.2 7.2L15.6 8.8C15.7 9.6 15.7 10.4 15.6 11.2L17.2 12.8L15.8 15.2L13.7 14.4C13.2 14.8 12.6 15.1 12 15.3L11.4 17.5H8.6L8 15.3C7.4 15.1 6.8 14.8 6.3 14.4L4.2 15.2L2.8 12.8L4.4 11.2C4.3 10.4 4.3 9.6 4.4 8.8L2.8 7.2L4.2 4.8L6.3 5.6C6.8 5.2 7.4 4.9 8 4.7L8.6 2.5Z" fill="url(#a)"/><circle cx="10" cy="10" r="2.8" fill="url(#b)"/></svg>"##
            }
        }
    }
}
