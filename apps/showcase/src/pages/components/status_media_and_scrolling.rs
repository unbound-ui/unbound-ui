//! `status_media_and_scrolling` 分类组件的真实交互示例、专属旋钮与 API 代码片段。
//! lang-allow: bilingual showcase labels and widget API snippets

use unbound_anim::MotionPolicy;
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_input::{HitLayer, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;
use unbound_widgets::primitive::{glyphs as push_glyphs, outlined, surface};
use unbound_widgets::{
    AlertDesc, AnimatedIconDesc, AnimatedVisualPlayerDesc, AnnotatedScrollBarDesc, AvatarDesc,
    AvatarGroupDesc, BadgeDesc, BadgeVariant, BannerDesc, BitmapIconDesc, CameraPreviewDesc,
    CaptureElementDesc, ImageCropperDesc, ImageDesc, ImageExDesc, ImageIconDesc, LoadingGateConfig,
    LoadingGatePhase, LoadingGateState, LoadingOverlayDesc, LoadingPlaceholder, LoadingRevealMode,
    LoadingTier, LoadingTierPolicy, LottieVisualSourceDesc, MapControlDesc, MarqueeTextDesc,
    MediaPlayerElementDesc, MediaTransportControlsDesc, MediaTransportControlsState,
    MediaTransportLayout, ObjectFit, ParallaxViewDesc, PathIconDesc, Presence, ProgressDesc,
    ProgressState, RadialGaugeDesc, RadialGradientBrushDesc, RefreshContainerDesc, RivePlayerDesc,
    ScrollBarVisibility, ScrollPresenterDesc, ScrollState, ScrollViewDesc, ScrollViewerDesc,
    Severity, ShieldDesc, SkeletonBlockSpec, SkeletonPreset, SkeletonState, SpinnerDesc,
    SpinnerState, SymbolIconDesc, TaskActivityItem, TaskHudDesc, TaskStatus, TileControlDesc,
    WebView2Desc, WidgetCatalogId, WidgetOutput, emit_alert, emit_animated_icon,
    emit_animated_visual_player_with_shaper, emit_annotated_scroll_bar, emit_avatar,
    emit_avatar_group, emit_badge, emit_banner, emit_bitmap_icon, emit_camera_preview_with_shaper,
    emit_capture_element_with_shaper, emit_image, emit_image_cropper, emit_image_ex_with_shaper,
    emit_image_icon, emit_loading_overlay, emit_lottie_visual_source_with_shaper,
    emit_map_control_with_shaper, emit_marquee_text_with_shaper,
    emit_media_player_element_with_shaper, emit_media_transport_controls,
    emit_parallax_view_with_shaper, emit_path_icon, emit_progress, emit_radial_gauge,
    emit_radial_gradient_brush_with_shaper, emit_refresh_container, emit_rive_player_with_shaper,
    emit_scroll_presenter_with_shaper, emit_scroll_view, emit_scroll_viewer_with_shaper,
    emit_shield_with_shaper, emit_spinner, emit_symbol_icon_with_shaper, emit_task_hud,
    emit_tile_control_with_shaper, emit_web_view_2_with_shaper,
};

use crate::canvas::{AlignX, AlignY};
use crate::pages::{DemoCtx, KnobSpec};

// ---------------------------------------------------------------------------
// 各组件专属属性旋钮定义（每个旋钮均在 `render` 中 100% 接线生效）
// ---------------------------------------------------------------------------

const KNOBS_PROGRESS_BAR: &[KnobSpec] = &[
    KnobSpec::slider("Value", 0.0, 100.0, 5.0, 65.0, "%"),
    KnobSpec::toggle("Indeterminate", false),
];

const KNOBS_PROGRESS_RING: &[KnobSpec] = &[
    KnobSpec::slider("Phase", 0.0, 100.0, 5.0, 25.0, "%"),
    KnobSpec::slider("Size", 20.0, 64.0, 4.0, 40.0, "px"),
    KnobSpec::toggle("Disabled", false),
    KnobSpec::toggle("ReducedMotion", false),
];

const KNOBS_LOADING_OVERLAY: &[KnobSpec] = &[
    KnobSpec::toggle("Active", true),
    KnobSpec::slider("Phase", 0.0, 100.0, 5.0, 35.0, "%"),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_INFO_BAR: &[KnobSpec] = &[
    KnobSpec::segmented("Severity", &["Info", "Success", "Warning", "Error"], 0),
    KnobSpec::toggle("Dismissible", true),
    KnobSpec::toggle("Show Icon", true),
    KnobSpec::toggle("Action Button", true),
];

const KNOBS_BANNER: &[KnobSpec] = &[
    KnobSpec::segmented("Severity", &["Info", "Success", "Warning", "Error"], 0),
    KnobSpec::toggle("Disabled", false),
    KnobSpec::segmented("Mode", &["Standard", "Custom"], 0),
    KnobSpec::segmented("Status", &["Idle", "Loading", "Ready", "Error"], 0),
    KnobSpec::slider("Progress", 0.0, 100.0, 5.0, 65.0, "%"),
];

const KNOBS_INFO_BADGE: &[KnobSpec] = &[
    KnobSpec::segmented(
        "Variant",
        &["Neutral", "Primary", "Success", "Warning", "Error"],
        1,
    ),
    KnobSpec::toggle("Show Dot", true),
    KnobSpec::toggle("Dot Only", false),
    KnobSpec::segmented("Mode", &["Standard", "Custom"], 0),
    KnobSpec::segmented(
        "Status",
        &["Hidden", "Idle", "Loading", "Ready", "Error"],
        2,
    ),
    KnobSpec::slider("Progress", 0.0, 100.0, 5.0, 65.0, "%"),
];

const KNOBS_SKELETON: &[KnobSpec] = &[
    KnobSpec::toggle("Animated", true),
    KnobSpec::slider("Shimmer Phase", 0.0, 100.0, 5.0, 30.0, "%"),
    KnobSpec::segmented(
        "Preset",
        &[
            "List",
            "CardGrid",
            "TileGrid",
            "SettingsCards",
            "DetailSplit",
            "TextBlock",
            "Custom",
            "SpinnerFallback",
        ],
        0,
    ),
    KnobSpec::segmented(
        "GatePhase",
        &["Visible", "PendingDelay", "Revealing", "Ready"],
        0,
    ),
    KnobSpec::toggle("ReducedMotion", false),
    KnobSpec::segmented(
        "TierPolicy",
        &["SinglePreset", "FastSilent", "TieredSpinnerToSkeleton"],
        0,
    ),
];

const KNOBS_RADIAL_GAUGE: &[KnobSpec] = &[
    KnobSpec::slider("Value", 0.0, 100.0, 5.0, 65.0, "%"),
    KnobSpec::slider("Size", 120.0, 220.0, 10.0, 180.0, "px"),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_TASK_HUD: &[KnobSpec] = &[
    KnobSpec::slider("Progress", 0.0, 100.0, 5.0, 60.0, "%"),
    KnobSpec::toggle("Collapsed", false),
    KnobSpec::segmented("Status", &["Running", "Warning", "Completed", "Failed"], 0),
];

const KNOBS_PERSON_PICTURE: &[KnobSpec] = &[
    KnobSpec::segmented(
        "Presence",
        &["None", "Online", "Away", "Busy", "Offline"],
        1,
    ),
    KnobSpec::slider("Size", 32.0, 80.0, 4.0, 56.0, "px"),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_AVATAR_GROUP: &[KnobSpec] = &[
    KnobSpec::slider("Max Visible", 1.0, 5.0, 1.0, 3.0, ""),
    KnobSpec::slider("Overlap", 18.0, 40.0, 2.0, 28.0, "px"),
];

const KNOBS_IMAGE: &[KnobSpec] = &[
    KnobSpec::segmented("ObjectFit", &["Fill", "Contain", "Cover", "None"], 2),
    KnobSpec::slider("Radius", 0.0, 24.0, 2.0, 8.0, "px"),
    KnobSpec::toggle("Border", true),
];

const KNOBS_FONT_ICON: &[KnobSpec] = &[
    KnobSpec::slider("Size", 20.0, 64.0, 4.0, 40.0, "px"),
    KnobSpec::segmented("Tint", &["Primary", "Success", "Warning", "Error"], 0),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_IMAGE_CROPPER: &[KnobSpec] = &[
    KnobSpec::slider("Inset", 8.0, 56.0, 4.0, 28.0, "px"),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_SCROLL_VIEW: &[KnobSpec] = &[
    KnobSpec::slider("Scroll Offset", 0.0, 100.0, 5.0, 25.0, "%"),
    KnobSpec::segmented("Visibility", &["Auto", "Expanded", "Hidden"], 1),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_REFRESH_CONTAINER: &[KnobSpec] = &[
    KnobSpec::slider("Pull", 0.0, 100.0, 5.0, 60.0, "%"),
    KnobSpec::toggle("Refreshing", false),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_ANNOTATED_SCROLL_BAR: &[KnobSpec] = &[
    KnobSpec::slider("Thumb", 0.0, 100.0, 5.0, 45.0, "%"),
    KnobSpec::toggle("Show Preview", true),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_SYMBOL_ICON: &[KnobSpec] = &[
    KnobSpec::segmented("Symbol", &["Settings", "Search", "Home", "Favorite"], 0),
    KnobSpec::slider("Font Size", 16.0, 40.0, 2.0, 24.0, "px"),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_BITMAP_ICON: &[KnobSpec] = &[
    KnobSpec::toggle("Monochrome", true),
    KnobSpec::slider("Size", 20.0, 64.0, 4.0, 36.0, "px"),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_ICON_SELECTABLE: &[KnobSpec] = &[
    KnobSpec::slider("Size", 20.0, 64.0, 4.0, 36.0, "px"),
    KnobSpec::toggle("Selected", false),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_SCROLL_VIEWER: &[KnobSpec] = &[
    KnobSpec::slider("Scroll Ratio", 0.0, 100.0, 5.0, 25.0, "%"),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_SCROLL_PRESENTER: &[KnobSpec] = &[
    KnobSpec::slider("Zoom", 0.5, 2.0, 0.25, 1.0, "x"),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_MEDIA_TRANSPORT: &[KnobSpec] = &[
    KnobSpec::segmented("Layout", &["Full", "Compact"], 0),
    KnobSpec::toggle("Playing", false),
    KnobSpec::slider("Position", 0.0, 100.0, 5.0, 30.0, "%"),
    KnobSpec::slider("Buffered", 0.0, 100.0, 5.0, 65.0, "%"),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_MEDIA_PLAYER: &[KnobSpec] = &[
    KnobSpec::slider("Progress", 0.0, 100.0, 5.0, 30.0, "%"),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_ANIMATED_ICON: &[KnobSpec] = &[
    KnobSpec::slider("Progress", 0.0, 100.0, 5.0, 35.0, "%"),
    KnobSpec::slider("Size", 24.0, 64.0, 4.0, 44.0, "px"),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_ANIMATED_VISUAL_PLAYER: &[KnobSpec] = &[
    KnobSpec::slider("Progress", 0.0, 100.0, 5.0, 25.0, "%"),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_PARALLAX_VIEW: &[KnobSpec] = &[
    KnobSpec::slider("Shift X", 0.0, 24.0, 2.0, 12.0, "px"),
    KnobSpec::slider("Shift Y", 0.0, 24.0, 2.0, 8.0, "px"),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_WEB_VIEW2: &[KnobSpec] = &[
    KnobSpec::segmented("Target", &["Docs", "Localhost", "Offline"], 0),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_CAPTURE_ELEMENT: &[KnobSpec] = &[
    KnobSpec::segmented("Device", &["Front Cam", "USB 4K", "Virtual"], 0),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_MAP_CONTROL: &[KnobSpec] = &[
    KnobSpec::slider("Pin X", 10.0, 90.0, 5.0, 50.0, "%"),
    KnobSpec::slider("Pin Y", 10.0, 90.0, 5.0, 50.0, "%"),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_LOTTIE_VISUAL_SOURCE: &[KnobSpec] = &[
    KnobSpec::segmented(
        "Source",
        &["spinner.json", "check.json", "confetti.json"],
        0,
    ),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_RADIAL_GRADIENT_BRUSH: &[KnobSpec] = &[
    KnobSpec::slider("Center X", 10.0, 90.0, 5.0, 50.0, "%"),
    KnobSpec::slider("Center Y", 10.0, 90.0, 5.0, 50.0, "%"),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_CAMERA_PREVIEW: &[KnobSpec] = &[
    KnobSpec::segmented("Resolution", &["720p", "1080p", "4K"], 1),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_RIVE_PLAYER: &[KnobSpec] = &[
    KnobSpec::toggle("Playing", true),
    KnobSpec::segmented("State Machine", &["Idle", "Hover", "Action"], 0),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_MARQUEE_TEXT: &[KnobSpec] = &[
    KnobSpec::slider("Offset", 0.0, 180.0, 5.0, 0.0, "px"),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_IMAGE_EX: &[KnobSpec] = &[
    KnobSpec::slider("Progress", 0.0, 100.0, 5.0, 65.0, "%"),
    KnobSpec::toggle("Cached", true),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_TILE_CONTROL: &[KnobSpec] = &[
    KnobSpec::slider("Tile Size", 12.0, 48.0, 4.0, 24.0, "px"),
    KnobSpec::slider("Offset X", 0.0, 48.0, 2.0, 0.0, "px"),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_SHIELD: &[KnobSpec] = &[
    KnobSpec::slider("Split Ratio", 30.0, 70.0, 5.0, 45.0, "%"),
    KnobSpec::segmented("Status", &["passing", "warning", "failing"], 0),
    KnobSpec::toggle("Disabled", false),
];

/// 返回该分类下各组件的专属属性旋钮；未覆盖时返回 `None` 走默认回退。
#[must_use]
pub const fn knobs_for(id: WidgetCatalogId) -> Option<&'static [KnobSpec]> {
    match id {
        WidgetCatalogId::ProgressBar => Some(KNOBS_PROGRESS_BAR),
        WidgetCatalogId::ProgressRing => Some(KNOBS_PROGRESS_RING),
        WidgetCatalogId::LoadingOverlay => Some(KNOBS_LOADING_OVERLAY),
        WidgetCatalogId::InfoBar => Some(KNOBS_INFO_BAR),
        WidgetCatalogId::Banner => Some(KNOBS_BANNER),
        WidgetCatalogId::InfoBadge => Some(KNOBS_INFO_BADGE),
        WidgetCatalogId::Skeleton => Some(KNOBS_SKELETON),
        WidgetCatalogId::RadialGauge => Some(KNOBS_RADIAL_GAUGE),
        WidgetCatalogId::TaskHud => Some(KNOBS_TASK_HUD),
        WidgetCatalogId::PersonPicture => Some(KNOBS_PERSON_PICTURE),
        WidgetCatalogId::AvatarGroup => Some(KNOBS_AVATAR_GROUP),
        WidgetCatalogId::Image => Some(KNOBS_IMAGE),
        WidgetCatalogId::FontIcon => Some(KNOBS_FONT_ICON),
        WidgetCatalogId::ImageCropper => Some(KNOBS_IMAGE_CROPPER),
        WidgetCatalogId::ScrollView => Some(KNOBS_SCROLL_VIEW),
        WidgetCatalogId::RefreshContainer => Some(KNOBS_REFRESH_CONTAINER),
        WidgetCatalogId::AnnotatedScrollBar => Some(KNOBS_ANNOTATED_SCROLL_BAR),
        WidgetCatalogId::SymbolIcon => Some(KNOBS_SYMBOL_ICON),
        WidgetCatalogId::BitmapIcon => Some(KNOBS_BITMAP_ICON),
        WidgetCatalogId::PathIcon | WidgetCatalogId::ImageIcon => Some(KNOBS_ICON_SELECTABLE),
        WidgetCatalogId::ScrollViewer => Some(KNOBS_SCROLL_VIEWER),
        WidgetCatalogId::ScrollPresenter => Some(KNOBS_SCROLL_PRESENTER),
        WidgetCatalogId::MediaTransportControls => Some(KNOBS_MEDIA_TRANSPORT),
        WidgetCatalogId::MediaPlayerElement => Some(KNOBS_MEDIA_PLAYER),
        WidgetCatalogId::AnimatedIcon => Some(KNOBS_ANIMATED_ICON),
        WidgetCatalogId::AnimatedVisualPlayer => Some(KNOBS_ANIMATED_VISUAL_PLAYER),
        WidgetCatalogId::ParallaxView => Some(KNOBS_PARALLAX_VIEW),
        WidgetCatalogId::WebView2 => Some(KNOBS_WEB_VIEW2),
        WidgetCatalogId::CaptureElement => Some(KNOBS_CAPTURE_ELEMENT),
        WidgetCatalogId::MapControl => Some(KNOBS_MAP_CONTROL),
        WidgetCatalogId::LottieVisualSource => Some(KNOBS_LOTTIE_VISUAL_SOURCE),
        WidgetCatalogId::RadialGradientBrush => Some(KNOBS_RADIAL_GRADIENT_BRUSH),
        WidgetCatalogId::CameraPreview => Some(KNOBS_CAMERA_PREVIEW),
        WidgetCatalogId::RivePlayer => Some(KNOBS_RIVE_PLAYER),
        WidgetCatalogId::MarqueeText => Some(KNOBS_MARQUEE_TEXT),
        WidgetCatalogId::ImageEx => Some(KNOBS_IMAGE_EX),
        WidgetCatalogId::TileControl => Some(KNOBS_TILE_CONTROL),
        WidgetCatalogId::Shield => Some(KNOBS_SHIELD),
        _ => None,
    }
}

/// 返回该分类下各组件的真实 API 示例代码；未覆盖时返回 `None` 走默认回退。
#[must_use]
pub const fn code_for(id: WidgetCatalogId) -> Option<&'static str> {
    match id {
        WidgetCatalogId::ProgressBar => Some(
            "let desc = ProgressDesc::new(rect).value(0.65).with_label(\"Download\");\n\
             let mut state = ProgressState::new();\n\
             state.jump_to(0.65);\n\
             let output = emit_progress(&desc, &state);",
        ),
        WidgetCatalogId::ProgressRing => Some(
            "let desc = SpinnerDesc::new(rect, 0.25);\n\
             let output = emit_spinner(&desc, state);",
        ),
        WidgetCatalogId::LoadingOverlay => Some(
            "let desc = LoadingOverlayDesc {\n\
             \x20   rect, active: true, phase: 0.35, label: \"Syncing workspace assets...\".into(), z: 100,\n\
             };\n\
             let output = emit_loading_overlay(&desc, state);",
        ),
        WidgetCatalogId::InfoBar => Some(
            "let desc = AlertDesc::new(rect, Severity::Info, \"System update available\")\n\
             \x20   .with_message(\"Version 2.4 includes Vulkan frame pacing fixes.\")\n\
             \x20   .dismissible();\n\
             let output = emit_alert(node, &desc, &glyphs, state);",
        ),
        WidgetCatalogId::Banner => Some(
            "let desc = BannerDesc::new(rect, \"Hot reload ready\", Severity::Info);\n\
             let output = emit_banner(node, &desc, state, &glyphs);",
        ),
        WidgetCatalogId::InfoBadge => Some(
            "let desc = BadgeDesc::new(rect, \"Active\")\n\
             \x20   .variant(BadgeVariant::Primary)\n\
             \x20   .with_dot();\n\
             let output = emit_badge(&desc, &glyphs);",
        ),
        WidgetCatalogId::Skeleton => Some(
            "let mut gate = LoadingGateState::loading(LoadingGateConfig::default());\n\
             gate.tick(0.30, MotionPolicy::normal());\n\
             let placeholder = LoadingPlaceholder::new(rect)\n\
                 .with_preset(SkeletonPreset::settings_cards(3));\n\
             let output = placeholder.render_for_gate(&gate, MotionPolicy::normal());",
        ),
        WidgetCatalogId::RadialGauge => Some(
            "let desc = RadialGaugeDesc::new(rect).value_norm(0.65);\n\
             let output = emit_radial_gauge(node, &desc, state, &mut glyphs);",
        ),
        WidgetCatalogId::TaskHud => Some(
            "let tasks = vec![TaskActivityItem::new(1, \"Baking KTX2 mipmaps\", 0.6)];\n\
             let desc = TaskHudDesc::new(rect, tasks).with_collapsed(false);\n\
             let output = emit_task_hud(node, &desc, state, &glyphs);",
        ),
        WidgetCatalogId::PersonPicture => Some(
            "let desc = AvatarDesc::new(rect, \"Ada Lovelace\").presence(Presence::Online);\n\
             let output = emit_avatar(node, &desc, &glyphs, state);",
        ),
        WidgetCatalogId::AvatarGroup => Some(
            "let mut desc = AvatarGroupDesc::new(rect, avatars);\n\
             desc.max_visible = 3;\n\
             desc.overlap = 28.0;\n\
             let output = emit_avatar_group(&desc, &member_glyphs, &overflow_glyphs);",
        ),
        WidgetCatalogId::Image => Some(
            "let desc = ImageDesc::new(rect, Vec2::new(100.0, 100.0), 7)\n\
             \x20   .with_fit(ObjectFit::Cover)\n\
             \x20   .with_radius(8.0)\n\
             \x20   .with_border(1.5, Token::OUTLINE);\n\
             let output = emit_image(node, &desc, state);",
        ),
        WidgetCatalogId::FontIcon => Some(
            "let desc = ImageIconDesc::from_source(rect, IconSource::external_texture(1));\n\
             let output = emit_image_icon(node, &desc, state);",
        ),
        WidgetCatalogId::ImageCropper => Some(
            "let desc = ImageCropperDesc::new(rect).with_inset(28.0);\n\
             let output = emit_image_cropper(node, &desc, state, &mut glyphs);",
        ),
        WidgetCatalogId::ScrollView => Some(
            "let desc = ScrollViewDesc::new(rect, Vec2::new(rect.size.x, 1200.0))\n\
             \x20   .with_scrollbar_visibility(ScrollBarVisibility::AlwaysExpanded);\n\
             let mut scroll = ScrollState::new();\n\
             scroll.jump_to(&desc, Vec2::new(0.0, 240.0));\n\
             let output = emit_scroll_view(node, &desc, &scroll, state).output;",
        ),
        WidgetCatalogId::RefreshContainer => Some(
            "let desc = RefreshContainerDesc::new(rect).pull(0.6).refreshing(false);\n\
             let output = emit_refresh_container(node, &desc, state, &mut glyphs);",
        ),
        WidgetCatalogId::AnnotatedScrollBar => Some(
            "let desc = AnnotatedScrollBarDesc::new(rect)\n\
             \x20   .with_labels([\"Overview\", \"Layout\", \"Shaders\", \"Input\", \"Export\"])\n\
             \x20   .thumb(0.45)\n\
             \x20   .preview(0.45);\n\
             let output = emit_annotated_scroll_bar(node, &desc, state, &mut glyphs);",
        ),
        WidgetCatalogId::SymbolIcon => Some(
            "let desc = SymbolIconDesc::new(rect, \"\\u{E713}\").with_font_size(24.0);\n\
             let output = emit_symbol_icon_with_shaper(node, &desc, state, shape);",
        ),
        WidgetCatalogId::BitmapIcon => Some(
            "let desc = BitmapIconDesc::new(rect).with_monochrome(true);\n\
             let output = emit_bitmap_icon(node, &desc, state);",
        ),
        WidgetCatalogId::PathIcon => Some(
            "let desc = PathIconDesc::new(rect);\n\
             let output = emit_path_icon(node, &desc, state);",
        ),
        WidgetCatalogId::ImageIcon => Some(
            "let desc = ImageIconDesc::new(rect);\n\
             let output = emit_image_icon(node, &desc, state);",
        ),
        WidgetCatalogId::ScrollViewer => Some(
            "let items = vec![\"01 · Render Pipeline\".into(), \"02 · Glyph Atlas\".into()];\n\
             let desc = ScrollViewerDesc::new(rect, items).with_scroll_ratio(0.25);\n\
             let output = emit_scroll_viewer_with_shaper(node, &desc, state, shape);",
        ),
        WidgetCatalogId::ScrollPresenter => Some(
            "let items = vec![\"Layer 01 · Surface Mesh\".into(), \"Layer 02 · Shadow Pass\".into()];\n\
             let desc = ScrollPresenterDesc::new(rect, items).with_zoom_factor(1.0);\n\
             let output = emit_scroll_presenter_with_shaper(node, &desc, state, shape);",
        ),
        WidgetCatalogId::MediaTransportControls => Some(
            "let desc = MediaTransportControlsDesc::new(rect)\n\
             \x20   .with_layout(MediaTransportLayout::Full)\n\
             \x20   .with_buffered_ratio(0.65);\n\
             let mut mtc_state = MediaTransportControlsState::new(120.0);\n\
             mtc_state.progress.set_position_seconds(36.0);\n\
             let output = emit_media_transport_controls(node, &desc, &mtc_state, state, &glyphs);",
        ),
        WidgetCatalogId::MediaPlayerElement => Some(
            "let desc = MediaPlayerElementDesc::new(rect, \"Big Buck Bunny — 4K HDR\")\n\
             \x20   .with_progress(0.3);\n\
             let output = emit_media_player_element_with_shaper(node, &desc, state, shape);",
        ),
        WidgetCatalogId::AnimatedIcon => Some(
            "let desc = AnimatedIconDesc::new(rect).with_progress(0.35);\n\
             let output = emit_animated_icon(node, &desc, state);",
        ),
        WidgetCatalogId::AnimatedVisualPlayer => Some(
            "let desc = AnimatedVisualPlayerDesc::new(rect, \"Lottie · onboarding_hero.json\")\n\
             \x20   .with_progress(0.25);\n\
             let output = emit_animated_visual_player_with_shaper(node, &desc, state, shape);",
        ),
        WidgetCatalogId::ParallaxView => Some(
            "let desc = ParallaxViewDesc::new(rect, \"Parallax Foreground\").with_shift(12.0, 8.0);\n\
             let output = emit_parallax_view_with_shaper(node, &desc, state, shape);",
        ),
        WidgetCatalogId::WebView2 => Some(
            "let desc = WebView2Desc::new(rect, \"https://docs.unbound-ui.dev/widgets\", \"WebView2 Ready\");\n\
             let output = emit_web_view_2_with_shaper(node, &desc, state, shape);",
        ),
        WidgetCatalogId::CaptureElement => Some(
            "let desc = CaptureElementDesc::new(rect, \"Front Camera · 1080p 60fps\");\n\
             let output = emit_capture_element_with_shaper(node, &desc, state, shape);",
        ),
        WidgetCatalogId::MapControl => Some(
            "let desc = MapControlDesc::new(rect, \"Taipei 101 · (50%, 50%)\").with_pin(0.5, 0.5);\n\
             let output = emit_map_control_with_shaper(node, &desc, state, shape);",
        ),
        WidgetCatalogId::LottieVisualSource => Some(
            "let desc = LottieVisualSourceDesc::new(rect, \"spinner.json · 60 frames\", 60);\n\
             let output = emit_lottie_visual_source_with_shaper(node, &desc, state, shape);",
        ),
        WidgetCatalogId::RadialGradientBrush => Some(
            "let desc = RadialGradientBrushDesc::default_parity(rect).with_center(0.5, 0.5);\n\
             let output = emit_radial_gradient_brush_with_shaper(node, &desc, state, shape);",
        ),
        WidgetCatalogId::CameraPreview => Some(
            "let desc = CameraPreviewDesc::new(rect, \"1080p\");\n\
             let output = emit_camera_preview_with_shaper(node, &desc, state, shape);",
        ),
        WidgetCatalogId::RivePlayer => Some(
            "let desc = RivePlayerDesc::new(rect, \"Idle\").with_playing(true);\n\
             let output = emit_rive_player_with_shaper(node, &desc, state, shape);",
        ),
        WidgetCatalogId::MarqueeText => Some(
            "let desc = MarqueeTextDesc::new(rect, \"Now Playing — Unbound UI GPU-Native Marquee\")\n\
             \x20   .with_offset_px(0.0);\n\
             let output = emit_marquee_text_with_shaper(node, &desc, state, shape);",
        ),
        WidgetCatalogId::ImageEx => Some(
            "let desc = ImageExDesc::new(rect, \"assets/hero_cover_4k.webp\")\n\
             \x20   .with_progress(0.65)\n\
             \x20   .with_cached(true);\n\
             let output = emit_image_ex_with_shaper(node, &desc, state, shape);",
        ),
        WidgetCatalogId::TileControl => Some(
            "let desc = TileControlDesc::new(rect, \"Tiled Surface\")\n\
             \x20   .with_tile_size(24.0)\n\
             \x20   .with_offset(0.0, 0.0);\n\
             let output = emit_tile_control_with_shaper(node, &desc, state, shape);",
        ),
        WidgetCatalogId::Shield => Some(
            "let desc = ShieldDesc::new(rect, \"build\", \"passing\").with_split_ratio(0.45);\n\
             let output = emit_shield_with_shaper(node, &desc, state, shape);",
        ),
        _ => None,
    }
}

/// 在卡片内绘制标准标题并返回主舞台矩形，同时向沙盒同步舞台几何。
fn begin_stage(ctx: &mut DemoCtx<'_, '_>, id: WidgetCatalogId) -> Rect {
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;

    ctx.canvas.text(
        id.module_name(),
        Rect::new(
            rect.origin.x + 16.0,
            rect.origin.y + 12.0,
            rect.size.x - 32.0,
            18.0,
        ),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Top,
    );

    let stage = Rect::new(
        rect.origin.x + 24.0,
        rect.origin.y + 42.0,
        (rect.size.x - 48.0).max(40.0),
        (rect.size.y - 66.0).max(40.0),
    );
    ctx.state.sandbox.set_stage_rect(id, stage);
    stage
}

/// 将滑块旋钮索引解析为整数选项索引。
fn seg_idx(ctx: &DemoCtx<'_, '_>, index: usize) -> usize {
    ctx.knob(index).round().max(0.0) as usize
}

/// 渲染该分类下组件的真实交互舞台；已处理返回 `true`，否则返回 `false` 走默认回退。
#[expect(clippy::too_many_lines)]
pub fn render(ctx: &mut DemoCtx<'_, '_>, id: WidgetCatalogId) -> bool {
    if knobs_for(id).is_none() {
        return false;
    }

    let stage = begin_stage(ctx, id);
    let node = ctx.part(1);
    let o = stage.origin;

    let output: WidgetOutput = match id {
        WidgetCatalogId::ProgressBar => {
            let value_norm = (ctx.knob(0) / 100.0).clamp(0.0, 1.0);
            let indeterminate = ctx.knob_on(1);
            let bar_w = stage.size.x.min(440.0);
            let bar_x = o.x + (stage.size.x - bar_w) * 0.5;
            let bar_y = o.y + (stage.size.y - 10.0) * 0.5;
            let bar_r = Rect::new(bar_x, bar_y, bar_w, 10.0);
            let desc = if indeterminate {
                ProgressDesc::new(bar_r)
                    .indeterminate()
                    .with_label("Downloading shader-cache-v2.4.pak")
            } else {
                ProgressDesc::new(bar_r)
                    .value(value_norm)
                    .with_label("Downloading shader-cache-v2.4.pak")
            };
            let mut progress_state = ProgressState::new();
            if indeterminate {
                progress_state.tick_with_policy(
                    value_norm * 1.5,
                    None,
                    true,
                    MotionPolicy::normal(),
                );
            } else {
                progress_state.jump_to(value_norm);
            }
            let mut out = emit_progress(&desc, &progress_state);
            let title_r = Rect::new(bar_x, bar_y - 26.0, bar_w, 18.0);
            let (title_g, _) = ctx.canvas.layout_text(
                "Downloading shader-cache-v2.4.pak",
                title_r,
                12.5,
                AlignX::Start,
                AlignY::Center,
            );
            push_glyphs(
                &title_g,
                Token::TEXT_PRIMARY,
                desc.z + 1,
                &mut out.primitives,
                &mut out.payloads,
            );
            let status = if indeterminate {
                "Indeterminate — syncing pipeline assets...".to_owned()
            } else {
                format!(
                    "{:.0}%  ·  {:.1} / 128.0 MB",
                    value_norm * 100.0,
                    value_norm * 128.0
                )
            };
            let status_r = Rect::new(bar_x, bar_y + 18.0, bar_w, 18.0);
            let (status_g, _) =
                ctx.canvas
                    .layout_text(&status, status_r, 11.5, AlignX::Start, AlignY::Center);
            push_glyphs(
                &status_g,
                Token::TEXT_SECONDARY,
                desc.z + 1,
                &mut out.primitives,
                &mut out.payloads,
            );
            out
        }
        WidgetCatalogId::ProgressRing => {
            let phase = (ctx.knob(0) / 100.0).clamp(0.0, 1.0);
            let size = ctx
                .knob(1)
                .clamp(20.0, stage.size.x.min(stage.size.y - 36.0).max(20.0));
            let disabled = ctx.knob_on(2);
            let reduced_motion = ctx.knob_on(3);
            let policy = if reduced_motion {
                MotionPolicy::reduced()
            } else {
                MotionPolicy::normal()
            };
            let mut spinner_state = SpinnerState::new();
            spinner_state.set_phase(phase);
            let ticking = spinner_state.tick_with_policy(0.0, !disabled, policy);
            let state = ctx.canvas.control_state(node, disabled, false);
            let ring_r = Rect::new(
                o.x + (stage.size.x - size) * 0.5,
                o.y + (stage.size.y - size - 24.0).max(0.0) * 0.5,
                size,
                size,
            );
            let desc = SpinnerDesc::new(ring_r, spinner_state.phase());
            let mut out = emit_spinner(&desc, state);
            let motion_tag = if reduced_motion {
                "ReducedMotion"
            } else if ticking {
                "Active"
            } else {
                "Arc"
            };
            let caption = format!(
                "Phase {:.0}%  ·  {}px  ·  {motion_tag}",
                phase * 100.0,
                size.round() as u32
            );
            let cap_r = Rect::new(o.x, ring_r.max().y + 12.0, stage.size.x, 18.0);
            let (cap_g, _) =
                ctx.canvas
                    .layout_text(&caption, cap_r, 11.5, AlignX::Center, AlignY::Center);
            push_glyphs(
                &cap_g,
                if disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::TEXT_SECONDARY
                },
                desc.z + 2,
                &mut out.primitives,
                &mut out.payloads,
            );
            out
        }
        WidgetCatalogId::LoadingOverlay => {
            let active = ctx.knob_on(0);
            let phase = (ctx.knob(1) / 100.0).clamp(0.0, 1.0);
            let disabled = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, disabled, false);
            let desc = LoadingOverlayDesc {
                rect: stage,
                active,
                phase,
                label: "Syncing workspace assets...".to_owned(),
                z: 100,
            };
            let mut out = emit_loading_overlay(&desc, state);
            // 在遮罩底层绘制真实内容卡片，确保关闭 Active 时可见被锁定的内容而非空白区域
            let bg_card = Rect::new(
                o.x + 16.0,
                o.y + 16.0,
                (stage.size.x - 32.0).max(40.0),
                (stage.size.y - 32.0).max(40.0),
            );
            out.primitives.push(outlined(
                bg_card,
                8.0,
                Token::CARD_BG,
                Token::CARD_BORDER,
                1.0,
                0.0,
                80,
            ));
            let (hdr_g, _) = ctx.canvas.layout_text(
                "Asset Pipeline · Workspace Cache",
                Rect::new(
                    bg_card.origin.x + 16.0,
                    bg_card.origin.y + 16.0,
                    bg_card.size.x - 32.0,
                    20.0,
                ),
                13.0,
                AlignX::Start,
                AlignY::Center,
            );
            push_glyphs(
                &hdr_g,
                Token::TEXT_PRIMARY,
                82,
                &mut out.primitives,
                &mut out.payloads,
            );
            let (body_g, _) = ctx.canvas.layout_text(
                "248 textures indexed · 14 WGSL modules up to date",
                Rect::new(
                    bg_card.origin.x + 16.0,
                    bg_card.origin.y + 42.0,
                    bg_card.size.x - 32.0,
                    18.0,
                ),
                11.5,
                AlignX::Start,
                AlignY::Center,
            );
            push_glyphs(
                &body_g,
                Token::TEXT_SECONDARY,
                82,
                &mut out.primitives,
                &mut out.payloads,
            );
            let bar_bg = Rect::new(
                bg_card.origin.x + 16.0,
                bg_card.origin.y + 72.0,
                (bg_card.size.x - 32.0).max(20.0),
                10.0,
            );
            out.primitives
                .push(surface(bar_bg, 5.0, Token::SURFACE_SUNKEN, 82));
            out.primitives.push(surface(
                Rect::new(bar_bg.origin.x, bar_bg.origin.y, bar_bg.size.x * 0.72, 10.0),
                5.0,
                Token::PRIMARY_SOFT,
                83,
            ));
            if active {
                let lbl_r = Rect::new(o.x, o.y + stage.size.y * 0.5 + 26.0, stage.size.x, 20.0);
                let (g, _) = ctx.canvas.layout_text(
                    "Syncing workspace assets...",
                    lbl_r,
                    12.5,
                    AlignX::Center,
                    AlignY::Center,
                );
                push_glyphs(
                    &g,
                    Token::TEXT_PRIMARY,
                    desc.z + 2,
                    &mut out.primitives,
                    &mut out.payloads,
                );
            }
            out
        }
        WidgetCatalogId::InfoBar => {
            let (severity, title, msg) = match seg_idx(ctx, 0) % 4 {
                0 => (
                    Severity::Info,
                    "System update available",
                    "Version 2.4 includes Vulkan frame pacing fixes.",
                ),
                1 => (
                    Severity::Success,
                    "Build succeeded",
                    "All 39 status and media widgets compiled with zero warnings.",
                ),
                2 => (
                    Severity::Warning,
                    "Low disk space",
                    "Less than 2 GB remaining on the shader cache volume.",
                ),
                _ => (
                    Severity::Error,
                    "Connection lost",
                    "Unable to reach the remote telemetry endpoint.",
                ),
            };
            let dismissible = ctx.knob_on(1);
            let show_icon = ctx.knob_on(2);
            let show_actions = ctx.knob_on(3);
            let state = ctx.canvas.control_state(node, false, false);
            let bar_w = stage.size.x.min(520.0);
            let bar_h = if show_actions { 96.0_f32 } else { 68.0_f32 }.min(stage.size.y);
            let bar_r = Rect::new(
                o.x + (stage.size.x - bar_w) * 0.5,
                o.y + (stage.size.y - bar_h) * 0.5,
                bar_w,
                bar_h,
            );
            let mut desc = AlertDesc::new(bar_r, severity, title).with_message(msg);
            if dismissible {
                desc = desc.dismissible();
            }
            if show_actions {
                desc = desc
                    .with_action(unbound_widgets::NoticeAction::primary("retry", "Retry"))
                    .with_action(unbound_widgets::NoticeAction::new("details", "Details"));
            }
            let content = desc.content_rect();
            let text_x = if show_icon {
                content.origin.x
            } else {
                desc.rect.origin.x + unbound_widgets::ALERT_PADDING
            };
            let mut alert_glyphs =
                ctx.canvas
                    .shape(title, Vec2::new(text_x, content.origin.y), 13.0);
            alert_glyphs.extend(ctx.canvas.shape(
                msg,
                Vec2::new(text_x, content.origin.y + 20.0),
                11.5,
            ));
            let mut out = emit_alert(node, &desc, &alert_glyphs, state);
            if !show_icon && out.primitives.len() >= 4 {
                for p in out.primitives.iter_mut().skip(1).take(3) {
                    p.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(p.depth_u16(), 0.0);
                }
            }
            out
        }
        WidgetCatalogId::Banner => {
            if seg_idx(ctx, 2) % 2 == 1 {
                let disabled = ctx.knob_on(1);
                let preset =
                    super::update_sandbox::UpdateSandboxPreset::from_segment(seg_idx(ctx, 3));
                let progress = (ctx.knob(4) / 100.0).clamp(0.0, 1.0);
                let output = super::update_sandbox::render_update_banner_sandbox(
                    ctx, node, stage, preset, progress, disabled,
                );
                ctx.canvas.widget_output(id, node, &output);
                return true;
            }
            let (severity, msg) = match seg_idx(ctx, 0) % 4 {
                0 => (
                    Severity::Info,
                    "Hot reload ready — watching 14 shader modules",
                ),
                1 => (
                    Severity::Success,
                    "Connected to local asset daemon (127.0.0.1:8080)",
                ),
                2 => (
                    Severity::Warning,
                    "Shader pipeline cache rebuilding in background",
                ),
                _ => (
                    Severity::Error,
                    "GPU device lost — attempting swapchain recovery",
                ),
            };
            let disabled = ctx.knob_on(1);
            let state = ctx.canvas.control_state(node, disabled, false);
            let bnr_h = 44.0_f32.min(stage.size.y);
            let bnr_r = Rect::new(o.x, o.y + (stage.size.y - bnr_h) * 0.5, stage.size.x, bnr_h);
            let desc = BannerDesc::new(bnr_r, msg, severity);
            let text_r = Rect::new(
                bnr_r.origin.x + 16.0,
                bnr_r.origin.y,
                (bnr_r.size.x - 48.0).max(40.0),
                bnr_r.size.y,
            );
            let (glyphs, _) =
                ctx.canvas
                    .layout_text(msg, text_r, 12.5, AlignX::Start, AlignY::Center);
            emit_banner(node, &desc, state, &glyphs)
        }
        WidgetCatalogId::InfoBadge => {
            if seg_idx(ctx, 3) % 2 == 1 {
                let compact_dot = ctx.knob_on(2);
                let state_idx = seg_idx(ctx, 4);
                let progress = (ctx.knob(5) / 100.0).clamp(0.0, 1.0);
                let output = super::update_sandbox::render_update_status_badge_sandbox(
                    ctx,
                    node,
                    stage,
                    state_idx,
                    progress,
                    compact_dot,
                );
                ctx.canvas.widget_output(id, node, &output);
                return true;
            }
            let (variant, text) = match seg_idx(ctx, 0) % 5 {
                0 => (BadgeVariant::Neutral, "Draft"),
                1 => (BadgeVariant::Primary, "Active"),
                2 => (BadgeVariant::Success, "Ready"),
                3 => (BadgeVariant::Warning, "Pending"),
                _ => (BadgeVariant::Error, "Failed"),
            };
            let show_dot = ctx.knob_on(1);
            let dot_only = ctx.knob_on(2);
            if dot_only {
                let dot_r = Rect::new(
                    o.x + (stage.size.x - 16.0) * 0.5,
                    o.y + (stage.size.y - 36.0) * 0.5,
                    16.0,
                    16.0,
                );
                let desc = BadgeDesc::status_dot(dot_r, variant);
                let mut out = emit_badge(&desc, &[]);
                let cap = format!("Status Dot · {text}");
                let (g, _) = ctx.canvas.layout_text(
                    &cap,
                    Rect::new(o.x, dot_r.max().y + 12.0, stage.size.x, 18.0),
                    11.5,
                    AlignX::Center,
                    AlignY::Center,
                );
                push_glyphs(
                    &g,
                    Token::TEXT_SECONDARY,
                    desc.z + 2,
                    &mut out.primitives,
                    &mut out.payloads,
                );
                out
            } else {
                let badge_w = 116.0_f32.min(stage.size.x);
                let badge_h = 28.0;
                let badge_r = Rect::new(
                    o.x + (stage.size.x - badge_w) * 0.5,
                    o.y + (stage.size.y - badge_h - 24.0).max(0.0) * 0.5,
                    badge_w,
                    badge_h,
                );
                let mut desc = BadgeDesc::new(badge_r, text).variant(variant);
                if show_dot {
                    desc = desc.with_dot();
                }
                let text_r = if show_dot {
                    Rect::new(
                        badge_r.origin.x + 22.0,
                        badge_r.origin.y,
                        (badge_r.size.x - 30.0).max(16.0),
                        badge_r.size.y,
                    )
                } else {
                    badge_r
                };
                let (glyphs, _) = ctx.canvas.layout_text(
                    text,
                    text_r,
                    12.5,
                    if show_dot {
                        AlignX::Start
                    } else {
                        AlignX::Center
                    },
                    AlignY::Center,
                );
                let mut out = emit_badge(&desc, &glyphs);
                let cap = if show_dot {
                    format!("Badge · {text} (with dot)")
                } else {
                    format!("Badge · {text}")
                };
                let (g, _) = ctx.canvas.layout_text(
                    &cap,
                    Rect::new(o.x, badge_r.max().y + 12.0, stage.size.x, 18.0),
                    11.5,
                    AlignX::Center,
                    AlignY::Center,
                );
                push_glyphs(
                    &g,
                    Token::TEXT_SECONDARY,
                    desc.z + 2,
                    &mut out.primitives,
                    &mut out.payloads,
                );
                out
            }
        }
        WidgetCatalogId::Skeleton => {
            let animated = ctx.knob_on(0);
            let phase = (ctx.knob(1) / 100.0).clamp(0.0, 1.0);
            let preset_idx = seg_idx(ctx, 2) % 8;
            let gate_idx = seg_idx(ctx, 3) % 4;
            let reduced_motion = ctx.knob_on(4);
            let tier_policy_idx = seg_idx(ctx, 5) % 3;
            let policy = if reduced_motion {
                MotionPolicy::reduced()
            } else {
                MotionPolicy::normal()
            };

            let preview_w = stage.size.x.min(480.0);
            let preview_h = (stage.size.y - 28.0).clamp(96.0, 224.0);
            let preview_r = Rect::new(
                o.x + (stage.size.x - preview_w) * 0.5,
                o.y + ((stage.size.y - 24.0 - preview_h) * 0.5).max(0.0),
                preview_w,
                preview_h,
            );

            // 覆盖全部 7 种结构化骨架预设与无预设解析矢量 Spinner 默认回退。
            let (preset, preset_label): (Option<SkeletonPreset>, &str) = match preset_idx {
                0 => (Some(SkeletonPreset::list(3)), "List"),
                1 => (Some(SkeletonPreset::card_grid(3, 3)), "CardGrid"),
                2 => (Some(SkeletonPreset::tile_grid(3, 6)), "TileGrid"),
                3 => (Some(SkeletonPreset::settings_cards(3)), "SettingsCards"),
                4 => (Some(SkeletonPreset::detail_split()), "DetailSplit"),
                5 => (Some(SkeletonPreset::text_block(5)), "TextBlock"),
                6 => (
                    Some(SkeletonPreset::custom(vec![
                        SkeletonBlockSpec::new(Rect::new(0.0, 0.0, 44.0, 44.0)).with_radius(22.0),
                        SkeletonBlockSpec::new(Rect::new(
                            56.0,
                            4.0,
                            (preview_w - 56.0).max(40.0) * 0.52,
                            14.0,
                        )),
                        SkeletonBlockSpec::new(Rect::new(
                            56.0,
                            26.0,
                            (preview_w - 56.0).max(40.0) * 0.78,
                            12.0,
                        )),
                        SkeletonBlockSpec::new(Rect::new(0.0, 56.0, preview_w, 72.0))
                            .with_radius(8.0),
                    ])),
                    "Custom",
                ),
                _ => (None, "SpinnerFallback"),
            };

            // 通过真实 LoadingTierPolicy + LoadingGateState 演练零闪烁快加载与 T1 Spinner -> T2 Skeleton 升级。
            let fallback_preset = preset.clone().unwrap_or_else(|| SkeletonPreset::list(3));
            let active_tier_policy = match tier_policy_idx {
                1 => Some(
                    LoadingTierPolicy::silent_then_skeleton(250, fallback_preset)
                        .with_reveal_mode(LoadingRevealMode::Entrance),
                ),
                2 => Some(
                    LoadingTierPolicy::tiered_spinner_to_skeleton(150, 450, fallback_preset)
                        .with_reveal_mode(LoadingRevealMode::Entrance),
                ),
                _ => None,
            };
            let gate_cfg = active_tier_policy.as_ref().map_or_else(
                || LoadingGateConfig::default().with_reveal_mode(LoadingRevealMode::Entrance),
                LoadingTierPolicy::gate_config,
            );
            let mut gate = LoadingGateState::loading(gate_cfg);
            if tier_policy_idx == 1 && gate_idx == 0 {
                // FastSilent：120ms 内快加载完成，不闪出占位符直接进入 Ready。
                let _ = gate.tick(0.12, policy);
                gate.set_loading_with_policy(false, policy);
            } else {
                match gate_idx {
                    1 => {
                        // PendingDelay：仍在延迟窗内，保持 0-FPS 休眠以防瞬闪。
                        let _ = gate.tick(0.10, policy);
                    }
                    2 => {
                        // Revealing：满足最短停留后标记就绪，推进半程衔接过渡。
                        let _ = gate.tick(0.65, policy);
                        gate.set_loading_with_policy(false, policy);
                        let _ = gate.tick(0.08, policy);
                    }
                    3 => {
                        // Ready：加载完成并完全收敛至真实内容。
                        let _ = gate.tick(0.65, policy);
                        gate.set_loading_with_policy(false, policy);
                        let _ = gate.tick(1.0, policy);
                    }
                    _ => {
                        // Visible：在 TieredSpinnerToSkeleton 模式下按相位展示 T1 Spinner (<50%) 或 T2 Skeleton (>=50%)。
                        let sim_dt = if tier_policy_idx == 2 {
                            if phase < 0.5 { 0.25 } else { 0.65 }
                        } else {
                            0.30
                        };
                        let _ = gate.tick(sim_dt, policy);
                    }
                }
            }

            let mut sk_state = SkeletonState::new();
            sk_state.set_phase(phase);
            let mut sp_state = SpinnerState::new();
            sp_state.set_phase(phase);

            let mut out = WidgetOutput::default();
            // 真实内容就绪（Revealing / Ready）时按门控不透明度与微升位移绘制内容卡片。
            if gate.content_ready() {
                let offset_y = gate.content_offset_y(policy);
                let content_alpha = gate.content_opacity();
                let ready_r = Rect::new(
                    preview_r.origin.x,
                    preview_r.origin.y + offset_y,
                    preview_r.width(),
                    (preview_r.height() - offset_y).max(40.0),
                );
                let mut card = outlined(
                    ready_r,
                    8.0,
                    Token::CARD_BG,
                    Token::CARD_BORDER,
                    1.0,
                    0.0,
                    380,
                );
                card.z_and_opacity =
                    GpuPrimitiveInstance::pack_z_opacity(card.depth_u16(), content_alpha);
                out.primitives.push(card);
                let title_r = Rect::new(
                    ready_r.origin.x + 16.0,
                    ready_r.origin.y + 18.0,
                    (ready_r.width() - 32.0).max(40.0),
                    20.0,
                );
                let (title_g, _) = ctx.canvas.layout_text(
                    "Async Content Ready",
                    title_r,
                    14.0,
                    AlignX::Start,
                    AlignY::Center,
                );
                push_glyphs(
                    &title_g,
                    Token::TEXT_PRIMARY,
                    382,
                    &mut out.primitives,
                    &mut out.payloads,
                );
                let body_r = Rect::new(
                    ready_r.origin.x + 16.0,
                    ready_r.origin.y + 44.0,
                    (ready_r.width() - 32.0).max(40.0),
                    20.0,
                );
                let (body_g, _) = ctx.canvas.layout_text(
                    "ScrollPersistence ticket released via LoadingGateState::content_ready()",
                    body_r,
                    11.5,
                    AlignX::Start,
                    AlignY::Center,
                );
                push_glyphs(
                    &body_g,
                    Token::TEXT_SECONDARY,
                    382,
                    &mut out.primitives,
                    &mut out.payloads,
                );
            }

            // 占位符阶段（Visible / Revealing）通过统一 LoadingPlaceholder 发射骨架或 Spinner 回退。
            if gate.show_placeholder() {
                let ph = LoadingPlaceholder::new(preview_r)
                    .with_optional_preset(preset)
                    .with_animated(animated)
                    .with_shared_phase(Some(phase))
                    .with_opacity(gate.placeholder_opacity())
                    .with_label("Loading workspace preview");
                let ph_out = if let Some(ref tier_pol) = active_tier_policy {
                    ph.render_for_tier_policy(tier_pol, &gate, policy)
                } else {
                    ph.render(&sk_state, &sp_state, gate.is_busy(), policy)
                };
                out.primitives.extend(ph_out.primitives);
                out.payloads.extend(ph_out.payloads);
                out.a11y = ph_out.a11y;
            }

            let phase_name = match gate.phase() {
                LoadingGatePhase::PendingDelay => "PendingDelay",
                LoadingGatePhase::Visible => "Visible",
                LoadingGatePhase::Revealing => "Revealing",
                LoadingGatePhase::Ready => "Ready",
            };
            let tier_name = match gate.tier() {
                LoadingTier::Initial => "T1:Initial",
                LoadingTier::Escalated => "T2:Escalated",
            };
            let caption = if active_tier_policy.is_some() {
                format!(
                    "{preset_label}  ·  {phase_name}  ·  {tier_name}  ·  ready={}  ·  ph={:.0}%",
                    gate.content_ready(),
                    gate.placeholder_opacity() * 100.0
                )
            } else {
                format!(
                    "{preset_label}  ·  {phase_name}  ·  ready={}  ·  ph={:.0}%",
                    gate.content_ready(),
                    gate.placeholder_opacity() * 100.0
                )
            };
            let cap_r = Rect::new(o.x, preview_r.max().y + 6.0, stage.size.x, 18.0);
            let (cap_g, _) =
                ctx.canvas
                    .layout_text(&caption, cap_r, 11.0, AlignX::Center, AlignY::Center);
            push_glyphs(
                &cap_g,
                Token::TEXT_SECONDARY,
                420,
                &mut out.primitives,
                &mut out.payloads,
            );
            out
        }
        WidgetCatalogId::RadialGauge => {
            let value_norm = (ctx.knob(0) / 100.0).clamp(0.0, 1.0);
            let max_side = stage.size.x.min(stage.size.y).max(100.0);
            let side = ctx.knob(1).clamp(120.0, max_side);
            let disabled = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, disabled, false);
            let rg_r = Rect::new(
                o.x + (stage.size.x - side) * 0.5,
                o.y + (stage.size.y - side) * 0.5,
                side,
                side,
            );
            let desc = RadialGaugeDesc::new(rg_r)
                .value_norm(value_norm)
                .disabled(disabled);
            let pct = format!("{:.0}%", value_norm * 100.0);
            let (mut glyphs, _) = ctx.canvas.layout_text(
                &pct,
                Rect::new(
                    rg_r.center().x - 40.0,
                    rg_r.center().y + side * 0.14,
                    80.0,
                    20.0,
                ),
                13.5,
                AlignX::Center,
                AlignY::Center,
            );
            emit_radial_gauge(node, &desc, state, &mut glyphs)
        }
        WidgetCatalogId::TaskHud => {
            let progress = (ctx.knob(0) / 100.0).clamp(0.0, 1.0);
            let collapsed = ctx.knob_on(1);
            let status = match seg_idx(ctx, 2) % 4 {
                0 => TaskStatus::Running,
                1 => TaskStatus::Warning,
                2 => TaskStatus::Completed,
                _ => TaskStatus::Failed,
            };
            let state = ctx.canvas.control_state(node, false, false);
            let hud_w = stage.size.x.min(380.0);
            let hud_h = if collapsed {
                52.0
            } else {
                136.0_f32.min(stage.size.y)
            };
            let hud_r = Rect::new(
                o.x + (stage.size.x - hud_w) * 0.5,
                o.y + (stage.size.y - hud_h) * 0.5,
                hud_w,
                hud_h,
            );
            let tasks = if collapsed {
                vec![
                    TaskActivityItem::new(1, "Baking KTX2 mipmaps", progress)
                        .with_status(status, None),
                ]
            } else {
                vec![
                    TaskActivityItem::new(1, "Baking KTX2 mipmaps", progress)
                        .with_status(status, None),
                    TaskActivityItem::new(2, "Compiling WGSL shaders", 0.85)
                        .with_status(TaskStatus::Running, None),
                    TaskActivityItem::new(3, "Indexing CJK Pinyin", 1.0)
                        .with_status(TaskStatus::Completed, None),
                ]
            };
            let desc = TaskHudDesc::new(hud_r, tasks).with_collapsed(collapsed);
            let mut glyphs = Vec::new();
            for (idx, task) in desc.tasks.iter().enumerate() {
                let y = hud_r.origin.y + 10.0 + idx as f32 * 40.0;
                let row_r = Rect::new(
                    hud_r.origin.x + 12.0,
                    y,
                    (hud_r.size.x - 44.0).max(20.0),
                    18.0,
                );
                let txt = format!("{} ({:.0}%)", task.title, task.progress * 100.0);
                let (g, _) =
                    ctx.canvas
                        .layout_text(&txt, row_r, 11.5, AlignX::Start, AlignY::Center);
                glyphs.extend(g);
            }
            emit_task_hud(node, &desc, state, &glyphs)
        }
        WidgetCatalogId::PersonPicture => {
            let (presence, pres_label) = match seg_idx(ctx, 0) % 5 {
                0 => (None, "No presence"),
                1 => (Some(Presence::Online), "Online"),
                2 => (Some(Presence::Away), "Away"),
                3 => (Some(Presence::Busy), "Busy"),
                _ => (Some(Presence::Offline), "Offline"),
            };
            let side = ctx
                .knob(1)
                .clamp(32.0, stage.size.x.min(stage.size.y - 36.0).max(32.0));
            let disabled = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, disabled, false);
            let ava_r = Rect::new(
                o.x + (stage.size.x - side) * 0.5,
                o.y + (stage.size.y - side - 24.0).max(0.0) * 0.5,
                side,
                side,
            );
            let mut desc = AvatarDesc::new(ava_r, "Ada Lovelace");
            if let Some(p) = presence {
                desc = desc.presence(p);
            }
            let initials = desc.initials();
            let (glyphs, _) = ctx.canvas.layout_text(
                &initials,
                desc.image_rect(),
                desc.font_size(),
                AlignX::Center,
                AlignY::Center,
            );
            let mut out = emit_avatar(node, &desc, &glyphs, state);
            let cap = format!("Ada Lovelace · {pres_label}");
            let (cap_g, _) = ctx.canvas.layout_text(
                &cap,
                Rect::new(o.x, ava_r.max().y + 12.0, stage.size.x, 18.0),
                12.0,
                AlignX::Center,
                AlignY::Center,
            );
            push_glyphs(
                &cap_g,
                if disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::TEXT_SECONDARY
                },
                desc.z + 2,
                &mut out.primitives,
                &mut out.payloads,
            );
            out
        }
        WidgetCatalogId::AvatarGroup => {
            let max_visible = (ctx.knob(0).round().clamp(1.0, 5.0)) as usize;
            let overlap = ctx.knob(1).clamp(18.0, 40.0);
            let names = [
                "Ada Lovelace",
                "Grace Hopper",
                "Alan Turing",
                "Margaret Hamilton",
                "Linus Torvalds",
                "Ken Thompson",
            ];
            let avatar_sz = 44.0_f32;
            let avatars: Vec<AvatarDesc> = names
                .iter()
                .map(|name| AvatarDesc::new(Rect::new(o.x, o.y, avatar_sz, avatar_sz), *name))
                .collect();
            let mut probe =
                AvatarGroupDesc::new(Rect::new(o.x, o.y, stage.size.x, avatar_sz), avatars);
            probe.max_visible = max_visible;
            probe.overlap = overlap;
            let group_w = probe.painted_width().min(stage.size.x);
            let group_r = Rect::new(
                o.x + (stage.size.x - group_w) * 0.5,
                o.y + (stage.size.y - avatar_sz - 24.0).max(0.0) * 0.5,
                group_w,
                avatar_sz,
            );
            probe.rect = group_r;
            let desc = probe;
            let mut member_glyphs = Vec::with_capacity(desc.visible_count());
            for i in 0..desc.visible_count() {
                if let (Some(av), Some(r)) = (desc.avatars.get(i), desc.avatar_rect(i)) {
                    let (g, _) = ctx.canvas.layout_text(
                        &av.initials(),
                        r,
                        14.0,
                        AlignX::Center,
                        AlignY::Center,
                    );
                    member_glyphs.push(g);
                }
            }
            let overflow_glyphs =
                if let (Some(ov_r), ov_count) = (desc.overflow_rect(), desc.overflow()) {
                    let ov_label = format!("+{ov_count}");
                    ctx.canvas
                        .layout_text(&ov_label, ov_r, 13.0, AlignX::Center, AlignY::Center)
                        .0
                } else {
                    Vec::new()
                };
            let mut out = emit_avatar_group(&desc, &member_glyphs, &overflow_glyphs);
            let cap = format!(
                "Showing {} of {} members  ·  overlap {}px",
                desc.visible_count(),
                names.len(),
                overlap.round() as u32
            );
            let (cap_g, _) = ctx.canvas.layout_text(
                &cap,
                Rect::new(o.x, group_r.max().y + 14.0, stage.size.x, 18.0),
                11.5,
                AlignX::Center,
                AlignY::Center,
            );
            push_glyphs(
                &cap_g,
                Token::TEXT_SECONDARY,
                desc.z + 4,
                &mut out.primitives,
                &mut out.payloads,
            );
            out
        }
        WidgetCatalogId::Image => {
            let (fit, fit_label) = match seg_idx(ctx, 0) % 4 {
                0 => (ObjectFit::Fill, "Fill"),
                1 => (ObjectFit::Contain, "Contain"),
                2 => (ObjectFit::Cover, "Cover"),
                _ => (ObjectFit::None, "None"),
            };
            let radius = ctx.knob(1).clamp(0.0, 24.0);
            let has_border = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, false, false);
            let img_w = stage.size.x.min(320.0);
            let img_h = stage.size.y.min(180.0);
            let img_r = Rect::new(
                o.x + (stage.size.x - img_w) * 0.5,
                o.y + (stage.size.y - img_h) * 0.5,
                img_w,
                img_h,
            );
            let mut desc = ImageDesc::new(img_r, Vec2::new(100.0, 100.0), 7)
                .with_fit(fit)
                .with_radius(radius)
                .with_alt("Sample image");
            if has_border {
                desc = desc.with_border(1.5, Token::OUTLINE);
            }
            let mut out = emit_image(node, &desc, state);
            // 无外部 GPU 纹理绑定时，绘制随 ObjectFit / Radius / Border 变化的矢量预览
            out.primitives.push(outlined(
                img_r,
                radius,
                Token::SURFACE_SUNKEN,
                if has_border {
                    Token::CARD_BORDER
                } else {
                    Token::NONE
                },
                if has_border { 1.5 } else { 0.0 },
                0.0,
                desc.z,
            ));
            let inner_r = match fit {
                ObjectFit::Fill | ObjectFit::Cover => Rect::new(
                    img_r.origin.x + 8.0,
                    img_r.origin.y + 8.0,
                    (img_r.size.x - 16.0).max(20.0),
                    (img_r.size.y - 16.0).max(20.0),
                ),
                ObjectFit::Contain => {
                    let s = (img_r.size.x.min(img_r.size.y) - 16.0).max(20.0);
                    Rect::new(
                        img_r.origin.x + (img_r.size.x - s) * 0.5,
                        img_r.origin.y + (img_r.size.y - s) * 0.5,
                        s,
                        s,
                    )
                }
                ObjectFit::None => {
                    let s = 92.0_f32
                        .min(img_r.size.x - 16.0)
                        .min(img_r.size.y - 16.0)
                        .max(20.0);
                    Rect::new(
                        img_r.origin.x + (img_r.size.x - s) * 0.5,
                        img_r.origin.y + (img_r.size.y - s) * 0.5,
                        s,
                        s,
                    )
                }
            };
            out.primitives.push(surface(
                inner_r,
                (radius * 0.6).min(12.0),
                Token::PRIMARY_SOFT,
                desc.z + 1,
            ));
            let sun_r = Rect::new(inner_r.origin.x + 14.0, inner_r.origin.y + 12.0, 20.0, 20.0);
            out.primitives
                .push(surface(sun_r, 10.0, Token::WARNING, desc.z + 2));
            let lbl = format!("Image (100×100 · {fit_label} · r={:.0}px)", radius);
            let (g, _) = ctx
                .canvas
                .layout_text(&lbl, img_r, 12.0, AlignX::Center, AlignY::Center);
            push_glyphs(
                &g,
                Token::TEXT_PRIMARY,
                desc.z + 3,
                &mut out.primitives,
                &mut out.payloads,
            );
            out
        }
        WidgetCatalogId::FontIcon => {
            let size = ctx.knob(0).clamp(20.0, 64.0);
            let (tint, tint_name) = match seg_idx(ctx, 1) % 4 {
                0 => (Token::PRIMARY, "Primary"),
                1 => (Token::SUCCESS, "Success"),
                2 => (Token::WARNING, "Warning"),
                _ => (Token::ERROR, "Error"),
            };
            let disabled = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, disabled, false);
            let icon_r = Rect::new(
                o.x + (stage.size.x - size) * 0.5,
                o.y + (stage.size.y - size - 24.0).max(0.0) * 0.5,
                size,
                size,
            );
            let desc = unbound_widgets::FontIconDesc::new(icon_r, "\u{E71D}")
                .with_font_size(size * 0.72)
                .with_fallback(unbound_icons::FluentIcon::AllApps);
            let mut out =
                unbound_widgets::emit_font_icon_with_shaper(node, &desc, state, |t, p, s| {
                    ctx.canvas.shape(t, p, s)
                });
            let opts = unbound_icons::IconRenderOptions::new(tint)
                .with_size(size * 0.72)
                .with_disabled(disabled)
                .with_z(102);
            ctx.canvas.icon(
                icon_r,
                &unbound_icons::IconSource::Font(desc.source.clone()),
                opts,
            );
            let cap = format!("FontIcon · {}px · {tint_name}", size.round() as u32);
            let (cap_g, _) = ctx.canvas.layout_text(
                &cap,
                Rect::new(o.x, icon_r.max().y + 12.0, stage.size.x, 18.0),
                11.5,
                AlignX::Center,
                AlignY::Center,
            );
            push_glyphs(
                &cap_g,
                if disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::TEXT_SECONDARY
                },
                (desc.z as u16) + 2,
                &mut out.primitives,
                &mut out.payloads,
            );
            out
        }
        WidgetCatalogId::ImageCropper => {
            let inset = ctx.knob(0).clamp(8.0, 56.0);
            let disabled = ctx.knob_on(1);
            let state = ctx.canvas.control_state(node, disabled, false);
            let ic_w = stage.size.x.min(420.0);
            let ic_h = stage.size.y.min(240.0);
            let ic_r = Rect::new(
                o.x + (stage.size.x - ic_w) * 0.5,
                o.y + (stage.size.y - ic_h) * 0.5,
                ic_w,
                ic_h,
            );
            let desc = ImageCropperDesc::new(ic_r)
                .with_inset(inset)
                .disabled(disabled);
            let crop = desc.crop_rect();
            let lbl = format!(
                "Crop {} × {}",
                crop.width().round() as u32,
                crop.height().round() as u32
            );
            let (mut glyphs, _) =
                ctx.canvas
                    .layout_text(&lbl, crop, 12.0, AlignX::Center, AlignY::Center);
            emit_image_cropper(node, &desc, state, &mut glyphs)
        }
        WidgetCatalogId::ScrollView => {
            let offset_norm = (ctx.knob(0) / 100.0).clamp(0.0, 1.0);
            let vis = match seg_idx(ctx, 1) % 3 {
                0 => ScrollBarVisibility::Auto,
                1 => ScrollBarVisibility::AlwaysExpanded,
                _ => ScrollBarVisibility::Hidden,
            };
            let disabled = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, disabled, false);
            let desc = ScrollViewDesc::new(stage, Vec2::new(stage.size.x, 1200.0))
                .with_scrollbar_visibility(vis);
            let mut scroll_state = ScrollState::new();
            scroll_state.jump_to(&desc, Vec2::new(0.0, offset_norm * desc.max_offset().y));
            let scroll_y = scroll_state.offset().y;
            let mut out = emit_scroll_view(node, &desc, &scroll_state, state).output;
            // 在视口内渲染随滚动偏移平移的真实示例行
            let row_stride = 30.0_f32;
            let first_row = (scroll_y / row_stride).floor().max(0.0) as usize;
            let visible_rows = (stage.size.y / row_stride).ceil() as usize + 2;
            for idx in first_row..(first_row + visible_rows).min(40) {
                let row_y = o.y + 28.0 + idx as f32 * row_stride - scroll_y;
                if row_y < o.y + 28.0 || row_y + 18.0 > stage.max().y - 6.0 {
                    continue;
                }
                let line = format!(
                    "Item {:02}  ·  Viewport telemetry row  (y = {:.0} px)",
                    idx + 1,
                    idx as f32 * row_stride
                );
                let g = ctx.canvas.shape(&line, Vec2::new(o.x + 14.0, row_y), 11.5);
                push_glyphs(
                    &g,
                    if disabled {
                        Token::TEXT_DISABLED
                    } else {
                        Token::TEXT_PRIMARY
                    },
                    desc.z.saturating_sub(2),
                    &mut out.primitives,
                    &mut out.payloads,
                );
            }
            let txt = format!(
                "ScrollView offset: {:.0} / {:.0} px",
                scroll_y,
                desc.max_offset().y
            );
            let g = ctx
                .canvas
                .shape(&txt, Vec2::new(o.x + 12.0, o.y + 6.0), 12.0);
            push_glyphs(
                &g,
                Token::TEXT_SECONDARY,
                desc.z + 1,
                &mut out.primitives,
                &mut out.payloads,
            );
            out
        }
        WidgetCatalogId::RefreshContainer => {
            let pull = (ctx.knob(0) / 100.0).clamp(0.0, 1.0);
            let refreshing = ctx.knob_on(1);
            let disabled = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, disabled, false);
            let rf_w = stage.size.x.min(400.0);
            let rf_h = stage.size.y.min(240.0);
            let rf_r = Rect::new(
                o.x + (stage.size.x - rf_w) * 0.5,
                o.y + (stage.size.y - rf_h) * 0.5,
                rf_w,
                rf_h,
            );
            let desc = RefreshContainerDesc::new(rf_r)
                .pull(pull)
                .refreshing(refreshing)
                .disabled(disabled);
            let label = if refreshing {
                "Refreshing feed...".to_owned()
            } else if pull >= 1.0 {
                "Release to refresh (100%)".to_owned()
            } else {
                format!("Pull to refresh ({:.0}%)", pull * 100.0)
            };
            let (mut glyphs, _) = ctx.canvas.layout_text(
                &label,
                desc.content_rect(),
                13.0,
                AlignX::Center,
                AlignY::Center,
            );
            emit_refresh_container(node, &desc, state, &mut glyphs)
        }
        WidgetCatalogId::AnnotatedScrollBar => {
            let thumb = ctx
                .state
                .sandbox
                .slider_values
                .get(&(id as u8))
                .copied()
                .map_or_else(
                    || (ctx.knob(0) / 100.0).clamp(0.0, 1.0),
                    |v| (v / 100.0).clamp(0.0, 1.0),
                );
            let show_preview = ctx.knob_on(1);
            let disabled = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, disabled, false);
            let sections = ["Overview", "Layout", "Shaders", "Input", "Export"];
            let bar_x = o.x + (stage.size.x - 16.0).max(0.0) * 0.72;
            let bar_y = o.y + 12.0;
            let bar_h = (stage.size.y - 24.0).max(80.0);
            let as_r = Rect::new(bar_x, bar_y, 16.0, bar_h);
            let mut desc = AnnotatedScrollBarDesc::new(as_r)
                .with_labels(sections)
                .thumb(thumb)
                .disabled(disabled);
            if show_preview {
                desc = desc.preview(thumb);
            }
            let mut glyphs = Vec::new();
            for (index, label) in desc.labels.iter().enumerate() {
                let tick = desc.tick_rect(index);
                glyphs.extend(ctx.canvas.shape(
                    label,
                    Vec2::new(tick.origin.x + 10.0, tick.origin.y - 6.0),
                    10.0,
                ));
            }
            if show_preview {
                let sec_idx = ((thumb * (sections.len() - 1) as f32).round() as usize)
                    .min(sections.len() - 1);
                let preview_txt = format!(
                    "{} {:.0}%",
                    unbound_text::truncate_utf8_bytes(sections[sec_idx], 3),
                    thumb * 100.0
                );
                let (pv, _) = ctx.canvas.layout_text(
                    &preview_txt,
                    desc.preview_rect(),
                    10.0,
                    AlignX::Center,
                    AlignY::Center,
                );
                glyphs.extend(pv);
            }
            let mut out = emit_annotated_scroll_bar(node, &desc, state, &mut glyphs);
            // 左侧辅以文档章节预览卡片，直观反映当前滚动刻度所在区段
            let doc_w = (bar_x - 80.0 - o.x).max(0.0);
            if doc_w >= 120.0 {
                let doc_r = Rect::new(o.x, bar_y, doc_w, bar_h);
                out.primitives.push(outlined(
                    doc_r,
                    6.0,
                    Token::CARD_BG,
                    Token::CARD_BORDER,
                    1.0,
                    0.0,
                    desc.z.saturating_sub(4),
                ));
                let active_idx = ((thumb * (sections.len() - 1) as f32).round() as usize)
                    .min(sections.len() - 1);
                let row_h = ((bar_h - 24.0) / sections.len() as f32).min(38.0);
                for (i, sec) in sections.iter().enumerate() {
                    let row_r = Rect::new(
                        doc_r.origin.x + 12.0,
                        doc_r.origin.y + 12.0 + i as f32 * row_h,
                        (doc_r.size.x - 24.0).max(20.0),
                        (row_h - 6.0).max(16.0),
                    );
                    if i == active_idx {
                        out.primitives.push(surface(
                            row_r,
                            4.0,
                            Token::PRIMARY_SOFT,
                            desc.z.saturating_sub(3),
                        ));
                    }
                    let (rg, _) = ctx.canvas.layout_text(
                        &format!("0{} · {sec}", i + 1),
                        Rect::new(
                            row_r.origin.x + 10.0,
                            row_r.origin.y,
                            row_r.size.x - 20.0,
                            row_r.size.y,
                        ),
                        11.5,
                        AlignX::Start,
                        AlignY::Center,
                    );
                    push_glyphs(
                        &rg,
                        if i == active_idx {
                            Token::PRIMARY
                        } else {
                            Token::TEXT_SECONDARY
                        },
                        desc.z.saturating_sub(2),
                        &mut out.primitives,
                        &mut out.payloads,
                    );
                    out.sub_hits.push(HitRegion::new(
                        ctx.part(10 + i as u16),
                        HitLayer::Flow,
                        0,
                        row_r,
                    ));
                }
            }
            if out.hit.is_none() {
                out.hit = Some(HitRegion::new(node, HitLayer::Flow, 0, as_r));
            }
            out
        }
        WidgetCatalogId::SymbolIcon => {
            let (glyph, name, code) = match seg_idx(ctx, 0) % 4 {
                0 => ("\u{E713}", "Settings", "U+E713"),
                1 => ("\u{E721}", "Search", "U+E721"),
                2 => ("\u{E80F}", "Home", "U+E80F"),
                _ => ("\u{E734}", "Favorite", "U+E734"),
            };
            let font_size = ctx.knob(1).clamp(16.0, 40.0);
            let disabled = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, disabled, false);
            let side = (font_size + 18.0).clamp(36.0, 64.0);
            let icon_r = Rect::new(
                o.x + (stage.size.x - side) * 0.5,
                o.y + (stage.size.y - side - 24.0).max(0.0) * 0.5,
                side,
                side,
            );
            let sym_enum = match seg_idx(ctx, 0) % 4 {
                0 => unbound_icons::Symbol::Settings,
                1 => unbound_icons::Symbol::Search,
                2 => unbound_icons::Symbol::Home,
                _ => unbound_icons::Symbol::Star,
            };
            let desc = SymbolIconDesc::from_symbol(icon_r, sym_enum).with_font_size(font_size);
            let _ = glyph;
            let mut out = emit_symbol_icon_with_shaper(node, &desc, state, |t, p, s| {
                ctx.canvas.shape(t, p, s)
            });
            ctx.canvas.icon(
                icon_r,
                &unbound_icons::IconSource::Symbol(
                    unbound_icons::SymbolIconSource::new(sym_enum).with_font_size(font_size),
                ),
                unbound_icons::IconRenderOptions::new(Token::TEXT_PRIMARY)
                    .with_size(font_size)
                    .with_disabled(disabled)
                    .with_z(102),
            );
            let cap = format!("{name} ({code}) · {}px", font_size.round() as u32);
            let (cap_g, _) = ctx.canvas.layout_text(
                &cap,
                Rect::new(o.x, icon_r.max().y + 12.0, stage.size.x, 18.0),
                11.5,
                AlignX::Center,
                AlignY::Center,
            );
            push_glyphs(
                &cap_g,
                if disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::TEXT_SECONDARY
                },
                104,
                &mut out.primitives,
                &mut out.payloads,
            );
            out
        }
        WidgetCatalogId::BitmapIcon => {
            let monochrome = ctx.knob_on(0);
            let size = ctx.knob(1).clamp(20.0, 64.0);
            let disabled = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, disabled, false);
            let icon_r = Rect::new(
                o.x + (stage.size.x - size) * 0.5,
                o.y + (stage.size.y - size - 24.0).max(0.0) * 0.5,
                size,
                size,
            );
            let desc = BitmapIconDesc::new(icon_r).with_monochrome(monochrome);
            let mut out = emit_bitmap_icon(node, &desc, state);
            let mode = if monochrome {
                "Monochrome"
            } else {
                "Full Color"
            };
            let cap = format!("{mode} · {}px", size.round() as u32);
            let (cap_g, _) = ctx.canvas.layout_text(
                &cap,
                Rect::new(o.x, icon_r.max().y + 12.0, stage.size.x, 18.0),
                11.5,
                AlignX::Center,
                AlignY::Center,
            );
            push_glyphs(
                &cap_g,
                if disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::TEXT_SECONDARY
                },
                104,
                &mut out.primitives,
                &mut out.payloads,
            );
            out
        }
        WidgetCatalogId::PathIcon => {
            let size = ctx.knob(0).clamp(20.0, 64.0);
            let selected = ctx.knob_on(1);
            let disabled = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, disabled, selected);
            let icon_r = Rect::new(
                o.x + (stage.size.x - size) * 0.5,
                o.y + (stage.size.y - size - 24.0).max(0.0) * 0.5,
                size,
                size,
            );
            let desc = PathIconDesc::new(icon_r);
            let mut out = emit_path_icon(node, &desc, state);
            let cap = format!(
                "PathIcon · {}px{}",
                size.round() as u32,
                if selected { " · Selected" } else { "" }
            );
            let (cap_g, _) = ctx.canvas.layout_text(
                &cap,
                Rect::new(o.x, icon_r.max().y + 12.0, stage.size.x, 18.0),
                11.5,
                AlignX::Center,
                AlignY::Center,
            );
            push_glyphs(
                &cap_g,
                if disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::TEXT_SECONDARY
                },
                104,
                &mut out.primitives,
                &mut out.payloads,
            );
            out
        }
        WidgetCatalogId::ImageIcon => {
            let size = ctx.knob(0).clamp(20.0, 64.0);
            let selected = ctx.knob_on(1);
            let disabled = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, disabled, selected);
            let icon_r = Rect::new(
                o.x + (stage.size.x - size) * 0.5,
                o.y + (stage.size.y - size - 24.0).max(0.0) * 0.5,
                size,
                size,
            );
            let desc = ImageIconDesc::new(icon_r);
            let mut out = emit_image_icon(node, &desc, state);
            let cap = format!(
                "ImageIcon · {}px{}",
                size.round() as u32,
                if selected { " · Selected" } else { "" }
            );
            let (cap_g, _) = ctx.canvas.layout_text(
                &cap,
                Rect::new(o.x, icon_r.max().y + 12.0, stage.size.x, 18.0),
                11.5,
                AlignX::Center,
                AlignY::Center,
            );
            push_glyphs(
                &cap_g,
                if disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::TEXT_SECONDARY
                },
                104,
                &mut out.primitives,
                &mut out.payloads,
            );
            out
        }
        WidgetCatalogId::ScrollViewer => {
            let ratio = ctx
                .state
                .sandbox
                .slider_values
                .get(&(id as u8))
                .copied()
                .map_or_else(
                    || (ctx.knob(0) / 100.0).clamp(0.0, 1.0),
                    |v| (v / 100.0).clamp(0.0, 1.0),
                );
            let disabled = ctx.knob_on(1);
            let state = ctx.canvas.control_state(node, disabled, false);
            let items = vec![
                "01 · Vulkan Swapchain & Frame Pacing".to_owned(),
                "02 · Glyph Atlas & Subpixel Cache".to_owned(),
                "03 · Dual-Kawase Acrylic Blur Pass".to_owned(),
                "04 · Retained Layout Tree Solver".to_owned(),
                "05 · Hit-Test Spatial Index".to_owned(),
                "06 · AccessKit Semantic Tree Sync".to_owned(),
                "07 · Pointer & Wheel Gesture Router".to_owned(),
                "08 · Theme Token Hot-Reload Daemon".to_owned(),
            ];
            let desc = ScrollViewerDesc::new(stage, items).with_scroll_ratio(ratio);
            emit_scroll_viewer_with_shaper(node, &desc, state, |t, p, s| ctx.canvas.shape(t, p, s))
        }
        WidgetCatalogId::ScrollPresenter => {
            let zoom = ctx.knob(0).clamp(0.5, 2.0);
            let disabled = ctx.knob_on(1);
            let state = ctx.canvas.control_state(node, disabled, false);
            let items = vec![
                "Layer 01 · Surface Mesh Geometry".to_owned(),
                "Layer 02 · Elevation Shadow Pass".to_owned(),
                "Layer 03 · Acrylic Backdrop Composite".to_owned(),
                "Layer 04 · Vector Glyph & Icon Overlay".to_owned(),
                "Layer 05 · Focus Ring & A11y Bounds".to_owned(),
            ];
            let desc = ScrollPresenterDesc::new(stage, items).with_zoom_factor(zoom);
            emit_scroll_presenter_with_shaper(node, &desc, state, |t, p, s| {
                ctx.canvas.shape(t, p, s)
            })
        }
        WidgetCatalogId::MediaTransportControls => {
            let layout = if seg_idx(ctx, 0) % 2 == 0 {
                MediaTransportLayout::Full
            } else {
                MediaTransportLayout::Compact
            };
            let playing = ctx
                .state
                .sandbox
                .toggles
                .get(&(id as u8))
                .copied()
                .unwrap_or_else(|| ctx.knob_on(1));
            let muted = ctx.state.sandbox.get_selected(id) % 2 == 1;
            let position = ctx
                .state
                .sandbox
                .slider_values
                .get(&(id as u8))
                .copied()
                .map_or_else(
                    || (ctx.knob(2) / 100.0).clamp(0.0, 1.0),
                    |v| (v / 100.0).clamp(0.0, 1.0),
                );
            let buffered = (ctx.knob(3) / 100.0).clamp(0.0, 1.0);
            let disabled = ctx.knob_on(4);
            let state = ctx.canvas.control_state(node, disabled, false);
            let height: f32 = match layout {
                MediaTransportLayout::Full => 88.0,
                MediaTransportLayout::Compact => 48.0,
            };
            let clamped_h = height.min(stage.size.y);
            let mtc_r = Rect::new(
                o.x,
                o.y + (stage.size.y - clamped_h) * 0.5,
                stage.size.x,
                clamped_h,
            );
            let desc = MediaTransportControlsDesc::new(mtc_r)
                .with_layout(layout)
                .with_buffered_ratio(buffered);
            let mut mtc_state = MediaTransportControlsState::new(120.0);
            mtc_state.playing = playing;
            if muted {
                mtc_state.toggle_mute();
            }
            mtc_state
                .progress
                .set_position_seconds(f64::from(120.0 * position));
            let mtc_layout = desc.compute_layout();
            let mut text_glyphs = ctx
                .canvas
                .layout_text(
                    &mtc_state.progress.formatted_time(),
                    mtc_layout.time_label,
                    11.5,
                    AlignX::Center,
                    AlignY::Center,
                )
                .0;
            if let Some(rate_r) = mtc_layout.playback_rate {
                text_glyphs.extend(
                    ctx.canvas
                        .layout_text(
                            &mtc_state.formatted_playback_rate(),
                            rate_r,
                            11.0,
                            AlignX::Center,
                            AlignY::Center,
                        )
                        .0,
                );
            }
            emit_media_transport_controls(node, &desc, &mtc_state, state, &text_glyphs)
        }
        WidgetCatalogId::MediaPlayerElement => {
            let playing = ctx.state.sandbox.get_toggle(id);
            let progress = ctx
                .state
                .sandbox
                .slider_values
                .get(&(id as u8))
                .copied()
                .map_or_else(
                    || (ctx.knob(0) / 100.0).clamp(0.0, 1.0),
                    |v| (v / 100.0).clamp(0.0, 1.0),
                );
            let disabled = ctx.knob_on(1);
            let state = ctx.canvas.control_state(node, disabled, playing);
            let title = if playing {
                "Playing · Big Buck Bunny — 4K HDR"
            } else {
                "Paused · Big Buck Bunny — 4K HDR"
            };
            let desc = MediaPlayerElementDesc::new(stage, title).with_progress(progress);
            let mut out = emit_media_player_element_with_shaper(node, &desc, state, |t, p, s| {
                ctx.canvas.shape(t, p, s)
            });
            // 在画面右上角叠加播放态徽章反馈。
            let badge_r = Rect::new(stage.max().x - 86.0, stage.origin.y + 12.0, 74.0, 22.0);
            if badge_r.origin.x > stage.origin.x + 12.0 && badge_r.max().y < stage.max().y - 12.0 {
                out.primitives.push(outlined(
                    badge_r,
                    11.0,
                    if playing {
                        Token::PRIMARY
                    } else {
                        Token::SURFACE_RAISED
                    },
                    Token::CARD_BORDER,
                    1.0,
                    0.0,
                    24,
                ));
                let badge_label = if playing { "Playing" } else { "Paused" };
                let (bg_g, _) = ctx.canvas.layout_text(
                    badge_label,
                    badge_r,
                    10.5,
                    AlignX::Center,
                    AlignY::Center,
                );
                push_glyphs(
                    &bg_g,
                    if playing {
                        Token::ON_PRIMARY
                    } else {
                        Token::TEXT_PRIMARY
                    },
                    25,
                    &mut out.primitives,
                    &mut out.payloads,
                );
            }
            out
        }
        WidgetCatalogId::AnimatedIcon => {
            let progress = (ctx.knob(0) / 100.0).clamp(0.0, 1.0);
            let size = ctx.knob(1).clamp(24.0, 64.0);
            let disabled = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, disabled, false);
            let icon_r = Rect::new(
                o.x + (stage.size.x - size) * 0.5,
                o.y + (stage.size.y - size - 24.0).max(0.0) * 0.5,
                size,
                size,
            );
            let desc = AnimatedIconDesc::new(icon_r).with_progress(progress);
            let mut out = emit_animated_icon(node, &desc, state);
            let cap = format!("Keyframe progress · {:.0}%", progress * 100.0);
            let (cap_g, _) = ctx.canvas.layout_text(
                &cap,
                Rect::new(o.x, icon_r.max().y + 12.0, stage.size.x, 18.0),
                11.5,
                AlignX::Center,
                AlignY::Center,
            );
            push_glyphs(
                &cap_g,
                if disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::TEXT_SECONDARY
                },
                104,
                &mut out.primitives,
                &mut out.payloads,
            );
            out
        }
        WidgetCatalogId::AnimatedVisualPlayer => {
            let progress = (ctx.knob(0) / 100.0).clamp(0.0, 1.0);
            let disabled = ctx.knob_on(1);
            let state = ctx.canvas.control_state(node, disabled, false);
            let desc =
                AnimatedVisualPlayerDesc::new(stage, "Lottie Composition · onboarding_hero.json")
                    .with_progress(progress);
            emit_animated_visual_player_with_shaper(node, &desc, state, |t, p, s| {
                ctx.canvas.shape(t, p, s)
            })
        }
        WidgetCatalogId::ParallaxView => {
            let shift_x = ctx.knob(0).clamp(0.0, 24.0);
            let shift_y = ctx.knob(1).clamp(0.0, 24.0);
            let disabled = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, disabled, false);
            let label = format!(
                "Parallax Foreground (shift {:.0}px, {:.0}px)",
                shift_x, shift_y
            );
            let desc = ParallaxViewDesc::new(stage, label).with_shift(shift_x, shift_y);
            emit_parallax_view_with_shaper(node, &desc, state, |t, p, s| ctx.canvas.shape(t, p, s))
        }
        WidgetCatalogId::WebView2 => {
            let (url, status) = match seg_idx(ctx, 0) % 3 {
                0 => (
                    "https://docs.unbound-ui.dev/widgets",
                    "WebView2 Host Ready · Chromium 132",
                ),
                1 => (
                    "http://127.0.0.1:8080/preview",
                    "Dev Server Attached · HMR Active",
                ),
                _ => ("about:blank", "Offline Fallback · Sandboxed Surface"),
            };
            let disabled = ctx.knob_on(1);
            let state = ctx.canvas.control_state(node, disabled, false);
            let desc = WebView2Desc::new(stage, url, status);
            emit_web_view_2_with_shaper(node, &desc, state, |t, p, s| ctx.canvas.shape(t, p, s))
        }
        WidgetCatalogId::CaptureElement => {
            let device = match seg_idx(ctx, 0) % 3 {
                0 => "Front Camera · 1080p 60fps",
                1 => "USB 4K Capture · MJPEG",
                _ => "Virtual Feed · Test Pattern",
            };
            let disabled = ctx.knob_on(1);
            let state = ctx.canvas.control_state(node, disabled, false);
            let desc = CaptureElementDesc::new(stage, device);
            emit_capture_element_with_shaper(node, &desc, state, |t, p, s| {
                ctx.canvas.shape(t, p, s)
            })
        }
        WidgetCatalogId::MapControl => {
            let landmarks = [
                ("Taipei 101", 0.52_f32, 0.48_f32),
                ("Tokyo Tower", 0.72_f32, 0.34_f32),
                ("Golden Gate", 0.24_f32, 0.40_f32),
                ("Eiffel Tower", 0.44_f32, 0.28_f32),
            ];
            let zoom_levels = [12_u32, 14, 16, 18];
            let (name, pin_x, pin_y) =
                match ctx.state.sandbox.selected_indices.get(&(id as u8)).copied() {
                    Some(idx) => landmarks[idx % landmarks.len()],
                    None => (
                        "Taipei 101",
                        (ctx.knob(0) / 100.0).clamp(0.0, 1.0),
                        (ctx.knob(1) / 100.0).clamp(0.0, 1.0),
                    ),
                };
            let zoom = zoom_levels[ctx.state.sandbox.get_clicks(id) as usize % zoom_levels.len()];
            let disabled = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, disabled, false);
            let loc = format!(
                "{name} · Zoom {zoom}x · Pin ({:.0}%, {:.0}%)",
                pin_x * 100.0,
                pin_y * 100.0
            );
            let desc = MapControlDesc::new(stage, loc).with_pin(pin_x, pin_y);
            emit_map_control_with_shaper(node, &desc, state, |t, p, s| ctx.canvas.shape(t, p, s))
        }
        WidgetCatalogId::LottieVisualSource => {
            let (name, frames) = match seg_idx(ctx, 0) % 3 {
                0 => ("spinner.json · 60 frames @ 60fps", 60),
                1 => ("check.json · 45 frames @ 60fps", 45),
                _ => ("confetti.json · 90 frames @ 60fps", 90),
            };
            let disabled = ctx.knob_on(1);
            let state = ctx.canvas.control_state(node, disabled, false);
            let desc = LottieVisualSourceDesc::new(stage, name, frames);
            emit_lottie_visual_source_with_shaper(node, &desc, state, |t, p, s| {
                ctx.canvas.shape(t, p, s)
            })
        }
        WidgetCatalogId::RadialGradientBrush => {
            let cx = (ctx.knob(0) / 100.0).clamp(0.0, 1.0);
            let cy = (ctx.knob(1) / 100.0).clamp(0.0, 1.0);
            let disabled = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, disabled, false);
            let desc = RadialGradientBrushDesc::default_parity(stage).with_center(cx, cy);
            emit_radial_gradient_brush_with_shaper(node, &desc, state, |t, p, s| {
                ctx.canvas.shape(t, p, s)
            })
        }
        WidgetCatalogId::CameraPreview => {
            let badge = match seg_idx(ctx, 0) % 3 {
                0 => "720p",
                1 => "1080p",
                _ => "4K",
            };
            let disabled = ctx.knob_on(1);
            let state = ctx.canvas.control_state(node, disabled, false);
            let desc = CameraPreviewDesc::new(stage, badge);
            emit_camera_preview_with_shaper(node, &desc, state, |t, p, s| ctx.canvas.shape(t, p, s))
        }
        WidgetCatalogId::RivePlayer => {
            let is_playing = ctx.knob_on(0);
            let machine = match seg_idx(ctx, 1) % 3 {
                0 => "Idle",
                1 => "Hover",
                _ => "Action",
            };
            let disabled = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, disabled, false);
            let desc = RivePlayerDesc::new(stage, machine).with_playing(is_playing);
            emit_rive_player_with_shaper(node, &desc, state, |t, p, s| ctx.canvas.shape(t, p, s))
        }
        WidgetCatalogId::MarqueeText => {
            let offset_px = ctx.knob(0).max(0.0);
            let disabled = ctx.knob_on(1);
            let state = ctx.canvas.control_state(node, disabled, false);
            let bar_h = 40.0_f32.min(stage.size.y);
            let bar_r = Rect::new(o.x, o.y + (stage.size.y - bar_h) * 0.5, stage.size.x, bar_h);
            let desc = MarqueeTextDesc::new(
                bar_r,
                "Now Playing — Unbound UI GPU-Native Marquee Text · 120 FPS Vulkan Compositor",
            )
            .with_offset_px(offset_px);
            emit_marquee_text_with_shaper(node, &desc, state, |t, p, s| ctx.canvas.shape(t, p, s))
        }
        WidgetCatalogId::ImageEx => {
            let progress = (ctx.knob(0) / 100.0).clamp(0.0, 1.0);
            let cached = ctx.knob_on(1);
            let disabled = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, disabled, false);
            let desc = ImageExDesc::new(stage, "assets/hero_cover_4k.webp")
                .with_progress(progress)
                .with_cached(cached);
            emit_image_ex_with_shaper(node, &desc, state, |t, p, s| ctx.canvas.shape(t, p, s))
        }
        WidgetCatalogId::TileControl => {
            let tile_size = ctx.knob(0).clamp(12.0, 48.0);
            let offset_x = ctx.knob(1);
            let disabled = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, disabled, false);
            let desc = TileControlDesc::new(stage, "Tiled Surface")
                .with_tile_size(tile_size)
                .with_offset(offset_x, 0.0);
            emit_tile_control_with_shaper(node, &desc, state, |t, p, s| ctx.canvas.shape(t, p, s))
        }
        WidgetCatalogId::Shield => {
            let split_ratio = (ctx.knob(0) / 100.0).clamp(0.3, 0.7);
            let status = match seg_idx(ctx, 1) % 3 {
                0 => "passing",
                1 => "warning",
                _ => "failing",
            };
            let disabled = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, disabled, false);
            let sh_w = stage.size.x.min(220.0);
            let sh_h = 30.0_f32.min(stage.size.y);
            let sh_r = Rect::new(
                o.x + (stage.size.x - sh_w) * 0.5,
                o.y + (stage.size.y - sh_h) * 0.5,
                sh_w,
                sh_h,
            );
            let desc = ShieldDesc::new(sh_r, "build", status).with_split_ratio(split_ratio);
            emit_shield_with_shaper(node, &desc, state, |t, p, s| ctx.canvas.shape(t, p, s))
        }
        _ => return false,
    };

    ctx.canvas.widget_output(id, node, &output);
    true
}
