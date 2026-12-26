use std::borrow::Cow;

use unbound_math::Rect;
use unbound_theme::Token;

use crate::types::{
    FillRule, IconLayer, IconLayerColor, IconLayerSource, LayeredIconSource, LineCap, LineJoin,
    PathIconSource, PathPaint,
};

const VB_20: Rect = Rect::new(0.0, 0.0, 20.0, 20.0);
const PRIMARY_LAYER: IconLayerColor = IconLayerColor::Token(Token::ICON_PRIMARY);
const ACCENT_LAYER: IconLayerColor = IconLayerColor::Token(Token::ICON_ACCENT);

fn stroke_layer(d: &'static str, width: f32) -> IconLayerSource {
    IconLayerSource::Path(PathIconSource {
        data: Cow::Borrowed(d),
        view_box: VB_20,
        paint: PathPaint::Stroke {
            width,
            cap: LineCap::Round,
            join: LineJoin::Round,
        },
    })
}

fn fill_layer(d: &'static str) -> IconLayerSource {
    IconLayerSource::Path(PathIconSource {
        data: Cow::Borrowed(d),
        view_box: VB_20,
        paint: PathPaint::Fill {
            fill_rule: FillRule::NonZero,
        },
    })
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DuotonePresetCategory {
    LayoutAndPanes,
    CommandBar,
    ViewerAndMedia,
}

impl DuotonePresetCategory {
    pub const ALL: &'static [Self] =
        &[Self::LayoutAndPanes, Self::CommandBar, Self::ViewerAndMedia];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::LayoutAndPanes => "Layout & Panes",
            Self::CommandBar => "Command Bar",
            Self::ViewerAndMedia => "Viewer & Media",
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DuotonePreset {
    NavigationPane,
    PreviewPane,
    DetailsPane,
    CompactView,
    ItemCheckboxes,
    FileNameExtensions,
    HiddenItems,
    FolderAccent,

    NewAdd,
    NewFolder,
    Cut,
    Copy,
    Paste,
    Rename,
    Share,
    Delete,
    Sort,
    ViewOptions,
    Filter,
    Properties,
    Refresh,
    MoreActions,
    CopyPath,
    OpenExternal,
    Restore,
    EmptyTrash,
    InspectorPane,
    SelectAll,

    ZoomIn,
    ZoomOut,
    FitToScreen,
    ActualSize,
    RotateLeft,
    RotateRight,
    FlipHorizontal,
    FlipVertical,
    Fullscreen,
    Slideshow,
    Loupe,
    Minimap,
    PlayPause,
    Pin,
    Tag,
    Search,
    SplitView,
    Info,
    Star,
}

impl DuotonePreset {
    pub const ALL: &'static [Self] = &[
        Self::NavigationPane,
        Self::PreviewPane,
        Self::DetailsPane,
        Self::CompactView,
        Self::ItemCheckboxes,
        Self::FileNameExtensions,
        Self::HiddenItems,
        Self::FolderAccent,
        Self::NewAdd,
        Self::NewFolder,
        Self::Cut,
        Self::Copy,
        Self::Paste,
        Self::Rename,
        Self::Share,
        Self::Delete,
        Self::Sort,
        Self::ViewOptions,
        Self::Filter,
        Self::Properties,
        Self::Refresh,
        Self::MoreActions,
        Self::CopyPath,
        Self::OpenExternal,
        Self::Restore,
        Self::EmptyTrash,
        Self::InspectorPane,
        Self::SelectAll,
        Self::ZoomIn,
        Self::ZoomOut,
        Self::FitToScreen,
        Self::ActualSize,
        Self::RotateLeft,
        Self::RotateRight,
        Self::FlipHorizontal,
        Self::FlipVertical,
        Self::Fullscreen,
        Self::Slideshow,
        Self::Loupe,
        Self::Minimap,
        Self::PlayPause,
        Self::Pin,
        Self::Tag,
        Self::Search,
        Self::SplitView,
        Self::Info,
        Self::Star,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::NavigationPane => "NavigationPane",
            Self::PreviewPane => "PreviewPane",
            Self::DetailsPane => "DetailsPane",
            Self::CompactView => "CompactView",
            Self::ItemCheckboxes => "ItemCheckboxes",
            Self::FileNameExtensions => "FileNameExtensions",
            Self::HiddenItems => "HiddenItems",
            Self::FolderAccent => "FolderAccent",
            Self::NewAdd => "NewAdd",
            Self::NewFolder => "NewFolder",
            Self::Cut => "Cut",
            Self::Copy => "Copy",
            Self::Paste => "Paste",
            Self::Rename => "Rename",
            Self::Share => "Share",
            Self::Delete => "Delete",
            Self::Sort => "Sort",
            Self::ViewOptions => "ViewOptions",
            Self::Filter => "Filter",
            Self::Properties => "Properties",
            Self::Refresh => "Refresh",
            Self::MoreActions => "MoreActions",
            Self::CopyPath => "CopyPath",
            Self::OpenExternal => "OpenExternal",
            Self::Restore => "Restore",
            Self::EmptyTrash => "EmptyTrash",
            Self::InspectorPane => "InspectorPane",
            Self::SelectAll => "SelectAll",
            Self::ZoomIn => "ZoomIn",
            Self::ZoomOut => "ZoomOut",
            Self::FitToScreen => "FitToScreen",
            Self::ActualSize => "ActualSize",
            Self::RotateLeft => "RotateLeft",
            Self::RotateRight => "RotateRight",
            Self::FlipHorizontal => "FlipHorizontal",
            Self::FlipVertical => "FlipVertical",
            Self::Fullscreen => "Fullscreen",
            Self::Slideshow => "Slideshow",
            Self::Loupe => "Loupe",
            Self::Minimap => "Minimap",
            Self::PlayPause => "PlayPause",
            Self::Pin => "Pin",
            Self::Tag => "Tag",
            Self::Search => "Search",
            Self::SplitView => "SplitView",
            Self::Info => "Info",
            Self::Star => "Star",
        }
    }

    #[must_use]
    pub const fn category(self) -> DuotonePresetCategory {
        match self {
            Self::NavigationPane
            | Self::PreviewPane
            | Self::DetailsPane
            | Self::CompactView
            | Self::ItemCheckboxes
            | Self::FileNameExtensions
            | Self::HiddenItems
            | Self::FolderAccent => DuotonePresetCategory::LayoutAndPanes,
            Self::NewAdd
            | Self::NewFolder
            | Self::Cut
            | Self::Copy
            | Self::Paste
            | Self::Rename
            | Self::Share
            | Self::Delete
            | Self::Sort
            | Self::ViewOptions
            | Self::Filter
            | Self::Properties
            | Self::Refresh
            | Self::MoreActions
            | Self::CopyPath
            | Self::OpenExternal
            | Self::Restore
            | Self::EmptyTrash
            | Self::InspectorPane
            | Self::SelectAll => DuotonePresetCategory::CommandBar,
            Self::ZoomIn
            | Self::ZoomOut
            | Self::FitToScreen
            | Self::ActualSize
            | Self::RotateLeft
            | Self::RotateRight
            | Self::FlipHorizontal
            | Self::FlipVertical
            | Self::Fullscreen
            | Self::Slideshow
            | Self::Loupe
            | Self::Minimap
            | Self::PlayPause
            | Self::Pin
            | Self::Tag
            | Self::Search
            | Self::SplitView
            | Self::Info
            | Self::Star => DuotonePresetCategory::ViewerAndMedia,
        }
    }

    #[must_use]
    pub fn to_layered_source(self) -> LayeredIconSource {
        match self {
            Self::NavigationPane => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer("M8 4H15.5A2 2 0 0 1 17.5 6V14A2 2 0 0 1 15.5 16H8", 1.5),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(
                    stroke_layer("M4.5 4H8V16H4.5A2 2 0 0 1 2.5 14V6A2 2 0 0 1 4.5 4Z", 1.5),
                    ACCENT_LAYER,
                ),
            ]),
            Self::PreviewPane => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer("M12 4H4.5A2 2 0 0 0 2.5 6V14A2 2 0 0 0 4.5 16H12", 1.5),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(
                    stroke_layer("M12 4H15.5A2 2 0 0 1 17.5 6V14A2 2 0 0 1 15.5 16H12Z", 1.5),
                    ACCENT_LAYER,
                ),
            ]),
            Self::DetailsPane => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer(
                        "M4.5 4H15.5A2 2 0 0 1 17.5 6V14A2 2 0 0 1 15.5 16H4.5A2 2 0 0 1 2.5 14V6A2 2 0 0 1 4.5 4ZM11.5 4V16",
                        1.5,
                    ),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(
                    stroke_layer("M13.5 7.5H15.5M13.5 10.5H15.5M13.5 13H15", 1.5),
                    ACCENT_LAYER,
                ),
            ]),
            Self::CompactView => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer("M10.5 6.5H17M10.5 10H17M10.5 13.5H17", 1.5),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(
                    stroke_layer(
                        "M5.5 3V8M3.3 5.8L5.5 8L7.7 5.8M5.5 17V12M3.3 14.2L5.5 12L7.7 14.2",
                        1.5,
                    ),
                    ACCENT_LAYER,
                ),
            ]),
            Self::ItemCheckboxes => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer(
                        "M3 6.2A1.7 1.7 0 0 1 4.7 4.5H7.7L9.3 6.3H15.3A1.7 1.7 0 0 1 17 8V9.5M8.5 15.5H4.7A1.7 1.7 0 0 1 3 13.8V6.2",
                        1.5,
                    ),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(
                    fill_layer(
                        "M11.5 10A1.5 1.5 0 0 0 10 11.5V16.5A1.5 1.5 0 0 0 11.5 18H16.5A1.5 1.5 0 0 0 18 16.5V11.5A1.5 1.5 0 0 0 16.5 10H11.5ZM16.3 12.8L13.5 15.6L11.9 14L12.9 13L13.5 13.6L15.3 11.8L16.3 12.8Z",
                    ),
                    ACCENT_LAYER,
                ),
            ]),
            Self::FileNameExtensions => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer(
                        "M5 3.5H11.5L15.5 7.5V15.5A1.5 1.5 0 0 1 14 17H6A1.5 1.5 0 0 1 4.5 15.5V5A1.5 1.5 0 0 1 6 3.5ZM11.5 3.5V7.5H15.5",
                        1.5,
                    ),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(
                    stroke_layer("M7.2 9.5H10.2M8.7 9.5V14.5M7.2 14.5H10.2", 1.4),
                    ACCENT_LAYER,
                ),
            ]),
            Self::HiddenItems => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer(
                        "M2.8 10.5C4.6 6.8 7.2 5.2 10 5.2C12.8 5.2 15.4 6.8 17.2 10.5",
                        1.5,
                    ),
                    IconLayerColor::Secondary,
                ),
                IconLayer::new(
                    stroke_layer("M10 9A2.6 2.6 0 1 0 10.01 9Z", 1.5),
                    ACCENT_LAYER,
                ),
            ]),
            Self::FolderAccent => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer(
                        "M2.8 6A1.8 1.8 0 0 1 4.6 4.2H7.8L9.5 6H15.4A1.8 1.8 0 0 1 17.2 7.8V14.2A1.8 1.8 0 0 1 15.4 16H4.6A1.8 1.8 0 0 1 2.8 14.2V6Z",
                        1.5,
                    ),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(
                    fill_layer(
                        "M3.5 8.5H16.5V14A1.2 1.2 0 0 1 15.3 15.2H4.7A1.2 1.2 0 0 1 3.5 14V8.5Z",
                    ),
                    IconLayerColor::AccentSoft,
                ),
            ]),

            Self::NewAdd => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer("M10 2.8A7.2 7.2 0 1 0 10.01 2.8Z", 1.5),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(stroke_layer("M10 6.5V13.5M6.5 10H13.5", 1.6), ACCENT_LAYER),
            ]),
            Self::NewFolder => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer(
                        "M2.8 6A1.8 1.8 0 0 1 4.6 4.2H7.8L9.5 6H15.4A1.8 1.8 0 0 1 17.2 7.8V10.2M10 16H4.6A1.8 1.8 0 0 1 2.8 14.2V6",
                        1.5,
                    ),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(
                    stroke_layer("M14.5 11.5V17.5M11.5 14.5H17.5", 1.6),
                    ACCENT_LAYER,
                ),
            ]),
            Self::Cut => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer(
                        "M15.8 4.2L8.2 11.8M15.8 15.8L10.8 10.8M8.2 8.2L6.8 6.8",
                        1.5,
                    ),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(
                    stroke_layer(
                        "M5.5 4.2A2.1 2.1 0 1 0 5.51 4.2ZM5.5 11.6A2.1 2.1 0 1 0 5.51 11.6Z",
                        1.5,
                    ),
                    ACCENT_LAYER,
                ),
            ]),
            Self::Copy => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer(
                        "M5 6.5H4.2A1.5 1.5 0 0 0 2.7 8V15.8A1.5 1.5 0 0 0 4.2 17.3H12A1.5 1.5 0 0 0 13.5 15.8V15",
                        1.5,
                    ),
                    IconLayerColor::Secondary,
                ),
                IconLayer::new(
                    stroke_layer(
                        "M7.8 2.8H15.6A1.5 1.5 0 0 1 17.1 4.3V12.1A1.5 1.5 0 0 1 15.6 13.6H7.8A1.5 1.5 0 0 1 6.3 12.1V4.3A1.5 1.5 0 0 1 7.8 2.8Z",
                        1.5,
                    ),
                    ACCENT_LAYER,
                ),
            ]),
            Self::Paste => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer(
                        "M6.5 4.5H5A1.5 1.5 0 0 0 3.5 6V16A1.5 1.5 0 0 0 5 17.5H15A1.5 1.5 0 0 0 16.5 16V6A1.5 1.5 0 0 0 15 4.5H13.5",
                        1.5,
                    ),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(
                    stroke_layer(
                        "M7.5 3H12.5A1 1 0 0 1 13.5 4V5.5A1 1 0 0 1 12.5 6.5H7.5A1 1 0 0 1 6.5 5.5V4A1 1 0 0 1 7.5 3Z",
                        1.5,
                    ),
                    ACCENT_LAYER,
                ),
            ]),
            Self::Rename => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer(
                        "M7.5 6H4.2A1.5 1.5 0 0 0 2.7 7.5V12.5A1.5 1.5 0 0 0 4.2 14H7.5M12.5 6H15.8A1.5 1.5 0 0 1 17.3 7.5V12.5A1.5 1.5 0 0 1 15.8 14H12.5",
                        1.5,
                    ),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(
                    stroke_layer("M8 3.5H12M10 3.5V16.5M8 16.5H12", 1.5),
                    ACCENT_LAYER,
                ),
            ]),
            Self::Share => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer(
                        "M4 11V15.2A1.8 1.8 0 0 0 5.8 17H14.2A1.8 1.8 0 0 0 16 15.2V11",
                        1.5,
                    ),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(
                    stroke_layer("M10 12.5V3.5M6.8 6.7L10 3.5L13.2 6.7", 1.6),
                    ACCENT_LAYER,
                ),
            ]),
            Self::Delete => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer(
                        "M5.2 6.5L6 15.8A1.5 1.5 0 0 0 7.5 17.2H12.5A1.5 1.5 0 0 0 14 15.8L14.8 6.5M8.5 9.5V14.2M11.5 9.5V14.2",
                        1.5,
                    ),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(
                    stroke_layer(
                        "M3.5 5.5H16.5M7.8 5.5V3.8A1 1 0 0 1 8.8 2.8H11.2A1 1 0 0 1 12.2 3.8V5.5",
                        1.5,
                    ),
                    ACCENT_LAYER,
                ),
            ]),
            Self::Sort => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer("M6.5 4V16M3.8 13.2L6.5 16L9.2 13.2", 1.5),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(
                    stroke_layer("M13.5 16V4M10.8 6.8L13.5 4L16.2 6.8", 1.5),
                    ACCENT_LAYER,
                ),
            ]),
            Self::ViewOptions => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer("M3.5 5H8.5V10H3.5ZM3.5 12.5H8.5V16H3.5Z", 1.5),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(
                    stroke_layer("M11.5 5H16.5V10H11.5ZM11.5 12.5H16.5V16H11.5Z", 1.5),
                    ACCENT_LAYER,
                ),
            ]),
            Self::Filter => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer("M3 4.5H17L12 10.5V15.8L8 14V10.5L3 4.5Z", 1.5),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(
                    fill_layer("M5.5 6H14.5L11.2 10H8.8L5.5 6Z"),
                    IconLayerColor::AccentSoft,
                ),
            ]),
            Self::Properties => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer("M3.5 6H16.5M3.5 10H16.5M3.5 14H16.5", 1.5),
                    IconLayerColor::Secondary,
                ),
                IconLayer::new(
                    fill_layer(
                        "M7.5 4.2A1.8 1.8 0 1 0 7.51 4.2ZM13 8.2A1.8 1.8 0 1 0 13.01 8.2ZM8.5 12.2A1.8 1.8 0 1 0 8.51 12.2Z",
                    ),
                    ACCENT_LAYER,
                ),
            ]),
            Self::Refresh => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer("M16.2 10A6.2 6.2 0 1 1 14.3 5.5", 1.5),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(stroke_layer("M12 5.5H15.5V2", 1.6), ACCENT_LAYER),
            ]),
            Self::MoreActions => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer("M10 2.8A7.2 7.2 0 1 0 10.01 2.8Z", 1.5),
                    IconLayerColor::Secondary,
                ),
                IconLayer::new(
                    fill_layer(
                        "M6.5 8.8A1.2 1.2 0 1 0 6.51 8.8ZM10 8.8A1.2 1.2 0 1 0 10.01 8.8ZM13.5 8.8A1.2 1.2 0 1 0 13.51 8.8Z",
                    ),
                    ACCENT_LAYER,
                ),
            ]),
            Self::CopyPath => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer(
                        "M4.5 3.5H15.5A1.5 1.5 0 0 1 17 5V15A1.5 1.5 0 0 1 15.5 16.5H4.5A1.5 1.5 0 0 1 3 15V5A1.5 1.5 0 0 1 4.5 3.5Z",
                        1.5,
                    ),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(stroke_layer("M7.5 13L11 7M11.8 13H14.2", 1.6), ACCENT_LAYER),
            ]),
            Self::OpenExternal => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer(
                        "M10.5 4H5A1.8 1.8 0 0 0 3.2 5.8V15A1.8 1.8 0 0 0 5 16.8H14.2A1.8 1.8 0 0 0 16 15V9.5",
                        1.5,
                    ),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(
                    stroke_layer("M12 3.5H16.5V8M16.5 3.5L9.5 10.5", 1.6),
                    ACCENT_LAYER,
                ),
            ]),
            Self::Restore => LayeredIconSource::new(vec![
                IconLayer::new(stroke_layer("M4 10A6 6 0 1 0 6.2 5.4", 1.5), PRIMARY_LAYER),
                IconLayer::new(stroke_layer("M4 3.5V7.5H8", 1.6), ACCENT_LAYER),
            ]),
            Self::EmptyTrash => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer(
                        "M3.5 5.5H16.5M5.2 5.5L6 15.5A1.5 1.5 0 0 0 7.5 17H12.5A1.5 1.5 0 0 0 14 15.5L14.8 5.5",
                        1.5,
                    ),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(
                    stroke_layer("M8 9.2L12 13.2M12 9.2L8 13.2", 1.6),
                    ACCENT_LAYER,
                ),
            ]),
            Self::InspectorPane => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer("M11.5 4H4.5A2 2 0 0 0 2.5 6V14A2 2 0 0 0 4.5 16H11.5", 1.5),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(
                    stroke_layer(
                        "M11.5 4H15.5A2 2 0 0 1 17.5 6V14A2 2 0 0 1 15.5 16H11.5ZM14.5 8.2V12.8",
                        1.5,
                    ),
                    ACCENT_LAYER,
                ),
            ]),
            Self::SelectAll => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer(
                        "M3 6V4.5A1.5 1.5 0 0 1 4.5 3H6M14 3H15.5A1.5 1.5 0 0 1 17 4.5V6M17 14V15.5A1.5 1.5 0 0 1 15.5 17H14M6 17H4.5A1.5 1.5 0 0 1 3 15.5V14",
                        1.5,
                    ),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(
                    fill_layer("M6.5 6.5H13.5V13.5H6.5Z"),
                    IconLayerColor::AccentSoft,
                ),
            ]),

            Self::ZoomIn => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer("M9 3.5A5.5 5.5 0 1 0 9.01 3.5ZM13.2 13.2L17 17", 1.5),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(stroke_layer("M9 6.5V11.5M6.5 9H11.5", 1.6), ACCENT_LAYER),
            ]),
            Self::ZoomOut => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer("M9 3.5A5.5 5.5 0 1 0 9.01 3.5ZM13.2 13.2L17 17", 1.5),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(stroke_layer("M6.5 9H11.5", 1.6), ACCENT_LAYER),
            ]),
            Self::FitToScreen => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer(
                        "M3 7V4.5A1.5 1.5 0 0 1 4.5 3H7M13 3H15.5A1.5 1.5 0 0 1 17 4.5V7M17 13V15.5A1.5 1.5 0 0 1 15.5 17H13M7 17H4.5A1.5 1.5 0 0 1 3 15.5V13",
                        1.5,
                    ),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(stroke_layer("M6.5 6.5H13.5V13.5H6.5Z", 1.5), ACCENT_LAYER),
            ]),
            Self::ActualSize => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer(
                        "M4 4H16A1.5 1.5 0 0 1 17.5 5.5V14.5A1.5 1.5 0 0 1 16 16H4A1.5 1.5 0 0 1 2.5 14.5V5.5A1.5 1.5 0 0 1 4 4Z",
                        1.5,
                    ),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(
                    stroke_layer("M6.8 7.5V12.5M13.2 7.5V12.5M10 8.8V9.2M10 10.8V11.2", 1.6),
                    ACCENT_LAYER,
                ),
            ]),
            Self::RotateLeft => LayeredIconSource::new(vec![
                IconLayer::new(stroke_layer("M4.5 9.5H13.5V16.5H4.5Z", 1.5), PRIMARY_LAYER),
                IconLayer::new(
                    stroke_layer("M15.5 8.5A5.5 5.5 0 0 0 7.5 4.2M7.5 2.5V5.8H10.8", 1.5),
                    ACCENT_LAYER,
                ),
            ]),
            Self::RotateRight => LayeredIconSource::new(vec![
                IconLayer::new(stroke_layer("M6.5 9.5H15.5V16.5H6.5Z", 1.5), PRIMARY_LAYER),
                IconLayer::new(
                    stroke_layer("M4.5 8.5A5.5 5.5 0 0 1 12.5 4.2M12.5 2.5V5.8H9.2", 1.5),
                    ACCENT_LAYER,
                ),
            ]),
            Self::FlipHorizontal => LayeredIconSource::new(vec![
                IconLayer::new(stroke_layer("M7.5 5.5L3 14.5H7.5V5.5Z", 1.5), PRIMARY_LAYER),
                IconLayer::new(
                    stroke_layer("M10 3V17M12.5 5.5L17 14.5H12.5V5.5Z", 1.5),
                    ACCENT_LAYER,
                ),
            ]),
            Self::FlipVertical => LayeredIconSource::new(vec![
                IconLayer::new(stroke_layer("M5.5 7.5L14.5 3V7.5H5.5Z", 1.5), PRIMARY_LAYER),
                IconLayer::new(
                    stroke_layer("M3 10H17M5.5 12.5L14.5 17V12.5H5.5Z", 1.5),
                    ACCENT_LAYER,
                ),
            ]),
            Self::Fullscreen => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer("M3.5 7.5V3.5H7.5M16.5 12.5V16.5H12.5", 1.6),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(
                    stroke_layer("M12.5 3.5H16.5V7.5M7.5 16.5H3.5V12.5", 1.6),
                    ACCENT_LAYER,
                ),
            ]),
            Self::Slideshow => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer(
                        "M3.5 4.5H16.5A1.5 1.5 0 0 1 18 6V14A1.5 1.5 0 0 1 16.5 15.5H3.5A1.5 1.5 0 0 1 2 14V6A1.5 1.5 0 0 1 3.5 4.5Z",
                        1.5,
                    ),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(fill_layer("M8.2 7.5L13.2 10L8.2 12.5V7.5Z"), ACCENT_LAYER),
            ]),
            Self::Loupe => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer(
                        "M3.5 4.5H14.5A1.5 1.5 0 0 1 16 6V10M8.5 15.5H3.5A1.5 1.5 0 0 1 2 14V6A1.5 1.5 0 0 1 3.5 4.5",
                        1.5,
                    ),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(
                    stroke_layer("M13 10A3 3 0 1 0 13.01 10ZM15.2 15.2L17.5 17.5", 1.5),
                    ACCENT_LAYER,
                ),
            ]),
            Self::Minimap => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer(
                        "M3.5 4H16.5A1.5 1.5 0 0 1 18 5.5V14.5A1.5 1.5 0 0 1 16.5 16H3.5A1.5 1.5 0 0 1 2 14.5V5.5A1.5 1.5 0 0 1 3.5 4Z",
                        1.5,
                    ),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(
                    fill_layer("M10.5 9.5H15.8V14H10.5Z"),
                    IconLayerColor::AccentSoft,
                ),
            ]),
            Self::PlayPause => LayeredIconSource::new(vec![
                IconLayer::new(fill_layer("M3.5 5.5L10.2 10L3.5 14.5V5.5Z"), PRIMARY_LAYER),
                IconLayer::new(
                    stroke_layer("M13 5.8V14.2M16.2 5.8V14.2", 1.8),
                    ACCENT_LAYER,
                ),
            ]),
            Self::Pin => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer("M10 12.5V17.5M5.5 12.5H14.5", 1.5),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(
                    stroke_layer("M7 4H13L12.2 8.5L14 12.5H6L7.8 8.5L7 4Z", 1.5),
                    ACCENT_LAYER,
                ),
            ]),
            Self::Tag => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer(
                        "M3.5 5A1.5 1.5 0 0 1 5 3.5H9.5L16.5 10.5L10.5 16.5L3.5 9.5V5Z",
                        1.5,
                    ),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(fill_layer("M7.2 5.8A1.4 1.4 0 1 0 7.21 5.8Z"), ACCENT_LAYER),
            ]),
            Self::Search => LayeredIconSource::new(vec![
                IconLayer::new(stroke_layer("M13.2 13.2L17 17", 1.7), PRIMARY_LAYER),
                IconLayer::new(
                    stroke_layer("M9 3.5A5.5 5.5 0 1 0 9.01 3.5Z", 1.5),
                    ACCENT_LAYER,
                ),
            ]),
            Self::SplitView => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer("M10 4H4.5A2 2 0 0 0 2.5 6V14A2 2 0 0 0 4.5 16H10", 1.5),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(
                    stroke_layer("M10 4H15.5A2 2 0 0 1 17.5 6V14A2 2 0 0 1 15.5 16H10Z", 1.5),
                    ACCENT_LAYER,
                ),
            ]),
            Self::Info => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer("M10 2.8A7.2 7.2 0 1 0 10.01 2.8Z", 1.5),
                    PRIMARY_LAYER,
                ),
                IconLayer::new(stroke_layer("M10 9.2V13.8M10 6.5V6.8", 1.8), ACCENT_LAYER),
            ]),
            Self::Star => LayeredIconSource::new(vec![
                IconLayer::new(
                    stroke_layer(
                        "M10 3.2L12.1 7.5L16.8 8.2L13.4 11.5L14.2 16.2L10 14L5.8 16.2L6.6 11.5L3.2 8.2L7.9 7.5L10 3.2Z",
                        1.5,
                    ),
                    IconLayerColor::Secondary,
                ),
                IconLayer::new(
                    fill_layer(
                        "M10 6.0L11.2 8.5L13.9 8.9L12.0 10.8L12.4 13.5L10 12.2L7.6 13.5L8.0 10.8L6.1 8.9L8.8 8.5L10 6.0Z",
                    ),
                    ACCENT_LAYER,
                ),
            ]),
        }
    }
}
