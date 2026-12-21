//! lang-allow: 中文注释与文档
//! 核心应用基础类型、事件枚举、键派生原语与共享滚动/纹理配置。

use crate::AppContext;
use crate::key_scope::KeyScope;
use crate::scheduler::AppWaker;
use crate::scheduler::TimerToken;
use crate::state_store::WidgetStateStore;
use crate::ui_state_scope::UiStateScope;
use crossbeam_channel::Sender;
use std::any::Any;
use std::sync::Arc;
use std::sync::PoisonError;
use std::sync::RwLock;
use std::time::Duration;
use std::time::Instant;
use unbound_a11y::A11yAction;
use unbound_abi::Dim;
use unbound_abi::DimUnit;
use unbound_abi::LayerTier;
use unbound_abi::NodeCursorIcon;
use unbound_abi::RawNodeDesc;
use unbound_anim::MotionPolicy;
use unbound_input::CommandId;
use unbound_input::CursorKind;
use unbound_input::KeyChord;
use unbound_input::KeyName;
use unbound_input::PointerButton;
use unbound_input::TriggerPhase;
use unbound_math::Rect;
use unbound_math::Vec2;
use unbound_text::TextEngine;
use unbound_text::TextStyle;
use unbound_theme::ThemeKind;
use unbound_widgets::ControlState;
use unbound_widgets::PersistedReorderLayout;
use unbound_widgets::WidgetOutput;
use unbound_widgets::alert::AlertDesc;
use unbound_widgets::button::ButtonDesc;
use unbound_widgets::slider::SliderDesc;
use unbound_workspace::DragPayloadSummary;
use unbound_workspace::DropEffect;

/// 解析节点根 `z_base` 对应的 `LayerTier` 上界守卫。
#[must_use]
pub(crate) const fn z_band_for_base(z_base: u16) -> unbound_abi::LayerTier {
    unbound_abi::LayerTier::classify(z_base)
}

/// 将节点描述符声明的 [`NodeCursorIcon`] 映射为输入层 [`CursorKind`]。
///
/// 未声明（[`NodeCursorIcon::Inherit`]）时返回 `None`，由命中测试沿用默认光标策略。
#[must_use]
pub const fn cursor_kind_from_node_icon(icon: NodeCursorIcon) -> Option<CursorKind> {
    match icon {
        NodeCursorIcon::Inherit => None,
        NodeCursorIcon::Default => Some(CursorKind::Default),
        NodeCursorIcon::Pointer => Some(CursorKind::Pointer),
        NodeCursorIcon::Text => Some(CursorKind::Text),
        NodeCursorIcon::Grab => Some(CursorKind::Grab),
        NodeCursorIcon::Grabbing => Some(CursorKind::Grabbing),
        NodeCursorIcon::Crosshair => Some(CursorKind::Crosshair),
        NodeCursorIcon::Move => Some(CursorKind::Move),
        NodeCursorIcon::NsResize => Some(CursorKind::ResizeNorthSouth),
        NodeCursorIcon::EwResize => Some(CursorKind::ResizeEastWest),
        NodeCursorIcon::NwseResize => Some(CursorKind::ResizeNorthWestSouthEast),
        NodeCursorIcon::NeswResize => Some(CursorKind::ResizeNorthEastSouthWest),
        NodeCursorIcon::NotAllowed => Some(CursorKind::NotAllowed),
        NodeCursorIcon::Hidden => Some(CursorKind::Hidden),
    }
}

/// 将输入层 [`CursorKind`] 映射为平台层 [`unbound_platform::CursorIcon`]。
#[must_use]
pub const fn cursor_icon_from_kind(kind: CursorKind) -> unbound_platform::CursorIcon {
    use unbound_platform::CursorIcon as Icon;
    match kind {
        CursorKind::Default => Icon::Default,
        CursorKind::Pointer => Icon::Pointer,
        CursorKind::Text => Icon::Text,
        CursorKind::Grab => Icon::Grab,
        CursorKind::Grabbing => Icon::Grabbing,
        CursorKind::Crosshair => Icon::Crosshair,
        CursorKind::Move => Icon::Move,
        CursorKind::ResizeNorthSouth => Icon::NsResize,
        CursorKind::ResizeEastWest => Icon::EwResize,
        CursorKind::ResizeNorthWestSouthEast => Icon::NwseResize,
        CursorKind::ResizeNorthEastSouthWest => Icon::NeswResize,
        CursorKind::NotAllowed => Icon::NotAllowed,
        CursorKind::Hidden => Icon::Hidden,
        CursorKind::Custom(id) => Icon::Custom(id),
    }
}

pub use unbound_asset::{
    AtlasPageId, CompressedPixelFormat, CompressedTextureError, CompressedTexturePayload,
    UploadPacingBudget,
};
pub use unbound_gpu::PresentSyncMode;
pub use unbound_gpu::device::{
    CompressedTextureBackend, CompressedTextureCapabilities, GpuVramTelemetry,
    VramBudgetAvailability,
};
pub use unbound_gpu::{
    CompareColorMap, CompareDiffOp, CompareDiffParams, CompareMode, ExternalTextureAddressMode,
    ExternalTextureFilter, ExternalTextureFormat, GpuCompareDiffParams, HdrAlphaMode,
    HdrChannelMode, HdrDiagnosticsConfig, HdrInspectorParams, HdrNormalMode, HdrToneMapOp,
    IMAGE_FLAG_COMPARE_DIFF, ImageChannelMask, ManagedExternalTextureDesc, TextureAddressMode,
    VideoUploadTier, evaluate_compare_texels,
};
pub use unbound_input::commands::builtin_contexts;
pub use unbound_input::{
    F6Result, FocusCause, FocusChanged, FocusId, FocusNode, FocusScope, FocusTrapLevel,
    FocusVisualPolicy, FocusVisualState, RovingKey, RovingPolicy, ScopeId, TabNavigationMode,
    TextInputMode, builtin_commands,
};
pub use unbound_platform::{
    FrameBottleneck, FrameHeadroomConfig, FrameHeadroomMonitor, FrameHeadroomSample,
    FrameHeadroomSnapshot, FramePacingConfig, FramePacingTelemetry, FramePressureLevel,
    FrameRateCap, HostMemoryTelemetry, InteractiveFrameRateCap, MainLoopGpuRecoveryGuard,
    MainLoopHeartbeat, MainLoopHeartbeatSnapshot, MainLoopPhase, SystemSessionEvent,
    WindowBackdropMaterial, WindowCornerPreference,
};
pub use unbound_theme::typography::geometry::READABLE_FORM_MAX_WIDTH;
pub use unbound_widgets::ergonomics::{
    UiWidget, WidgetEventHandling, WidgetIntent, WidgetReduceCtx, WidgetReduceOutcome,
};
pub use unbound_widgets::slider::{Orientation, SliderOrientation};
pub use unbound_widgets::{
    MEDIA_DEFAULT_FPS, MEDIA_DEFAULT_PLAYBACK_RATES, MEDIA_DEFAULT_STEP_SECONDS, MEDIA_PREVIEW_GAP,
    MEDIA_PROGRESS_THUMB_DIAMETER, MEDIA_PROGRESS_TRACK_ACTIVE_HEIGHT, MEDIA_PROGRESS_TRACK_HEIGHT,
    MEDIA_TRANSPORT_COMPACT_HEIGHT, MEDIA_TRANSPORT_FULL_HEIGHT, MediaProgressBarDesc,
    MediaProgressBarState, MediaRepeatMode, MediaTransportControlsDesc,
    MediaTransportControlsLayout, MediaTransportControlsState, MediaTransportLayout,
    MediaTransportMode, MediaTransportPart, TimeDisplayFormat, TimeDisplayMode,
    compute_contain_preview_size, compute_thumbnail_preview_rect, emit_media_progress_bar,
    emit_media_transport_controls, format_media_time, media_ratio_from_x,
    media_transport_part_node,
};
pub use unbound_widgets::{
    PlacedPopup, Placement, PopupPlacement, ProceduralGridDesc, emit_procedural_grid,
    place_adaptive_popup,
};
pub use unbound_workspace::{
    DEFAULT_TAB_REATTACH_MARGIN_DP, LiveDockIndicator, LiveTabDragAction, LiveTabDragError,
    LiveTabDragPhase, LiveTabDragSession, LiveTabDragStartParams, LiveTabDragStep, LiveWindowEntry,
};
pub use video::{
    DEFAULT_VIDEO_VRAM_BUDGET_BYTES, VideoSurfaceDesc, VideoSurfaceHandle, VideoSurfaceMetrics,
    VideoSurfaceOp, VideoSurfaceState,
};
pub use window_runner::{
    SingleWindowBeforeRenderContextHook, ViewportPassFactory, WindowedRunner, run_windowed,
    run_windowed_with_before_render_context, run_windowed_with_frame_callback,
    run_windowed_with_hooks, run_windowed_with_hwnd,
};
pub use workspace_delegate::{
    DelegateCloneProvider, DelegateCloseHook, DragHudCustomizeContext,
    STANDARD_TAB_CONTENT_INSET_X, STANDARD_TAB_CONTENT_INSET_Y, TabAddMenuContext, TabContentInset,
    TabContextMenuContext, WorkspaceContentRenderContext, WorkspaceContentSnapshot,
    WorkspaceDelegate, WorkspaceMenuAction, WorkspaceTabMeta,
};
pub use workspace_drag::{
    DEFAULT_WATCHDOG_INTERVAL_MS, DragCancelReason, DragDpiConverter, DragWatchdog,
    FocusSwitchTarget, GhostWindowDirective, MonitorDpiMapping, TearOutFrameSnapshot,
    TitleBarDragAction, WatchdogTickInput, WatchdogVerdict, WorkspaceDragCoordinator,
    WorkspaceDragModifiers, WorkspaceDragStartError, WorkspaceWindowDescriptor,
};
pub use workspace_shell::{
    MAXIMIZED_DRAG_RESTORE_THRESHOLD_DP, MaximizedDragRestoreBounds, MultiWindowTitleBarDragMode,
    NewWindowMenuRequest, ShellTabDragSession, WORKSPACE_CONTENT_OVERLAY_NODE_KEY,
    WORKSPACE_SHELL_BASE_KEY, WorkspaceShellConfig, WorkspaceShellEventOutcome,
    WorkspaceWindowShell, compute_maximized_drag_restore, resolve_title_bar_drag_mode,
};

/// [`ui_key!`] 使用的编译期 64 位 FNV-1a 哈希。
pub const fn const_fnv1a_hash(file: &str, line: u32, column: u32) -> u64 {
    const FNV_OFFSET_BASIS: u64 = 0xcbf29ce484222325;
    const FNV_PRIME: u64 = 0x100000001b3;

    let mut hash = FNV_OFFSET_BASIS;
    let bytes = file.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        hash ^= bytes[i] as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
        i += 1;
    }
    hash ^= line as u64;
    hash = hash.wrapping_mul(FNV_PRIME);
    hash ^= column as u64;
    hash = hash.wrapping_mul(FNV_PRIME);
    hash
}

/// 将基础键与运行时判别值或循环索引混合。
/// 按全局文字缩放倍率推导有效 [`TextStyle`]（保留原有字体族与字重）。
#[inline]
pub(crate) fn scale_text_style(style: &TextStyle, font_scale: f32) -> TextStyle {
    let mut scaled = style.clone();
    if (font_scale - 1.0).abs() > 1e-4 {
        scaled.font_size = (style.font_size * font_scale).max(1.0);
        if style.line_height > 0.0 {
            scaled.line_height = style.line_height * font_scale;
        }
    }
    scaled
}

/// 将控件局部缩放倍率 `local_zoom` 与全局字体缩放倍率 `font_scale` 按乘积叠加并应用安全钳制（`0.5..=4.0`）。
#[inline]
#[must_use]
pub fn combine_widget_zoom(local_zoom: f32, font_scale: f32) -> f32 {
    let local = unbound_widgets::sanitize_widget_zoom(local_zoom);
    let global = if font_scale.is_finite() && font_scale > 0.0 {
        font_scale
    } else {
        1.0
    };
    (local * global).clamp(0.5, 4.0)
}

/// 将七类文本/代码/富文本控件的局部 `zoom` 与全局 `font_scale` 按乘积叠加，返回归一化后的有效缩放倍率。
/// 在设置卡片右侧控件槽位作用域内，为未显式指定宽度的控件注入设置槽位语义标准宽（ADR-0142）。
///
/// 仅当外部布局未显式指定宽度（`desc.width == Auto && desc.flex_grow <= 0.0`）且描述符自身
/// 未指定宽度（`rect.width() <= 0.0`）时生效；严禁覆盖外部显式宽或描述符显式宽。
pub(crate) fn apply_settings_trailing_slot_width(widget: &mut dyn Any, desc: &mut RawNodeDesc) {
    use unbound_theme::typography::geometry as geo;

    if let Some(select) = widget.downcast_mut::<unbound_widgets::SelectDesc>() {
        if select.rect.width() <= 0.0 {
            select.rect.size.x = geo::SETTINGS_SELECT_WIDTH;
        }
    } else if let Some(combo) = widget.downcast_mut::<unbound_widgets::ComboboxDesc>() {
        if combo.rect.width() <= 0.0 {
            combo.rect.size.x = geo::SETTINGS_SELECT_WIDTH;
        }
    } else if let Some(input) = widget.downcast_mut::<unbound_widgets::TextInputDesc>() {
        if input.rect.width() <= 0.0 {
            input.rect.size.x = geo::SETTINGS_INPUT_WIDTH;
        }
    } else if let Some(slider) = widget.downcast_mut::<unbound_widgets::SliderDesc>() {
        if slider.orientation == unbound_widgets::Orientation::Horizontal
            && slider.rect.width() <= 0.0
        {
            slider.rect.size.x = geo::SETTINGS_SLIDER_WIDTH;
        }
    } else if let Some(btn) = widget.downcast_mut::<unbound_widgets::ButtonDesc>()
        && !btn.label.is_empty()
        && btn.rect.width() <= 0.0
        && desc.min_width.unit == unbound_abi::DimUnit::Auto as u8
    {
        desc.min_width = Dim::px(geo::SETTINGS_BUTTON_MIN_WIDTH);
    }
}

pub(crate) fn apply_global_font_scale_to_widget(any: &mut dyn Any, font_scale: f32) -> Option<f32> {
    let scale_active = font_scale.is_finite() && (font_scale - 1.0).abs() > 1e-4;
    if let Some(d) = any.downcast_mut::<unbound_widgets::CodeEditorDesc>() {
        if scale_active {
            d.zoom = unbound_widgets::sanitize_widget_zoom(combine_widget_zoom(d.zoom, font_scale));
        }
        return Some(d.effective_zoom());
    }
    if let Some(d) = any.downcast_mut::<unbound_widgets::CodeBlockDesc>() {
        if scale_active {
            d.zoom = unbound_widgets::sanitize_widget_zoom(combine_widget_zoom(d.zoom, font_scale));
        }
        return Some(d.effective_zoom());
    }
    if let Some(d) = any.downcast_mut::<unbound_widgets::TerminalViewDesc>() {
        if scale_active {
            d.zoom = unbound_widgets::sanitize_widget_zoom(combine_widget_zoom(d.zoom, font_scale));
        }
        return Some(d.effective_zoom());
    }
    if let Some(d) = any.downcast_mut::<unbound_widgets::HexViewDesc>() {
        if scale_active {
            d.zoom = unbound_widgets::sanitize_widget_zoom(combine_widget_zoom(d.zoom, font_scale));
        }
        return Some(d.effective_zoom());
    }
    if let Some(d) = any.downcast_mut::<unbound_widgets::TextAreaDesc>() {
        if scale_active {
            d.zoom = unbound_widgets::sanitize_widget_zoom(combine_widget_zoom(d.zoom, font_scale));
        }
        return Some(d.effective_zoom());
    }
    if let Some(d) = any.downcast_mut::<unbound_widgets::MarkdownTextBlockDesc>() {
        if scale_active {
            d.zoom = unbound_widgets::sanitize_widget_zoom(combine_widget_zoom(d.zoom, font_scale));
        }
        return Some(d.effective_zoom());
    }
    if let Some(d) = any.downcast_mut::<unbound_widgets::RichTextDesc>() {
        if scale_active {
            d.zoom = unbound_widgets::sanitize_widget_zoom(combine_widget_zoom(d.zoom, font_scale));
        }
        return Some(d.effective_zoom());
    }
    None
}

/// 若擦除后的 [`ErasedUiWidget`] 属于支持局部缩放的文本/代码控件，按 `local_zoom * font_scale` 叠加并返回有效缩放倍率。
pub(crate) fn scale_erased_ui_widget_for_font_scale(
    widget: Arc<dyn ErasedUiWidget>,
    font_scale: f32,
) -> (Arc<dyn ErasedUiWidget>, Option<f32>) {
    let scale_active = font_scale.is_finite() && (font_scale - 1.0).abs() > 1e-4;
    let any = widget.as_any();
    if let Some(d) = any.downcast_ref::<unbound_widgets::CodeEditorDesc>() {
        if scale_active {
            let scaled = d.clone().with_zoom(combine_widget_zoom(d.zoom, font_scale));
            let zoom = scaled.effective_zoom();
            return (Arc::new(scaled), Some(zoom));
        }
        let zoom = d.effective_zoom();
        return (widget, Some(zoom));
    }
    if let Some(d) = any.downcast_ref::<unbound_widgets::CodeBlockDesc>() {
        if scale_active {
            let scaled = d.clone().with_zoom(combine_widget_zoom(d.zoom, font_scale));
            let zoom = scaled.effective_zoom();
            return (Arc::new(scaled), Some(zoom));
        }
        let zoom = d.effective_zoom();
        return (widget, Some(zoom));
    }
    if let Some(d) = any.downcast_ref::<unbound_widgets::TerminalViewDesc>() {
        if scale_active {
            let scaled = d.clone().with_zoom(combine_widget_zoom(d.zoom, font_scale));
            let zoom = scaled.effective_zoom();
            return (Arc::new(scaled), Some(zoom));
        }
        let zoom = d.effective_zoom();
        return (widget, Some(zoom));
    }
    if let Some(d) = any.downcast_ref::<unbound_widgets::HexViewDesc>() {
        if scale_active {
            let scaled = d.clone().with_zoom(combine_widget_zoom(d.zoom, font_scale));
            let zoom = scaled.effective_zoom();
            return (Arc::new(scaled), Some(zoom));
        }
        let zoom = d.effective_zoom();
        return (widget, Some(zoom));
    }
    (widget, None)
}

/// 将单个 [`TextStyle`] 的全部排版测量参数写入确定性哈希器。
pub(crate) fn hash_text_style_for_measure(style: &TextStyle, hasher: &mut rustc_hash::FxHasher) {
    use core::hash::Hash as _;
    style.font_size.to_bits().hash(hasher);
    style.line_height.to_bits().hash(hasher);
    style.letter_spacing.to_bits().hash(hasher);
    style.weight.hash(hasher);
    style.italic.hash(hasher);
    style.family.as_deref().hash(hasher);
}

/// 计算纯文本或行内文本节点的确定性测量指纹（覆盖样式、折行开关与全局缩放倍率）。
#[must_use]
pub(crate) fn compute_text_measure_fingerprint(style: &TextStyle, word_wrap: bool, font_scale: f32) -> u64 {
    use core::hash::{Hash as _, Hasher as _};
    let mut hasher = rustc_hash::FxHasher::default();
    0x5458_5431_u32.hash(&mut hasher);
    hash_text_style_for_measure(style, &mut hasher);
    word_wrap.hash(&mut hasher);
    font_scale.to_bits().hash(&mut hasher);
    let fp = hasher.finish();
    if fp == 0 { 1 } else { fp }
}

/// 计算富文本行节点的确定性测量指纹（覆盖基础样式、等宽标志、全部 spans 样式与范围、折行策略、`max_width` 与全局缩放倍率）。
#[must_use]
pub(crate) fn compute_rich_text_line_measure_fingerprint(
    desc: &unbound_widgets::RichTextLineDesc,
    font_scale: f32,
) -> u64 {
    use core::hash::{Hash as _, Hasher as _};
    let mut hasher = rustc_hash::FxHasher::default();
    0x5254_4C31_u32.hash(&mut hasher);
    hash_text_style_for_measure(&desc.base_style, &mut hasher);
    desc.monospace.hash(&mut hasher);
    desc.word_wrap.hash(&mut hasher);
    desc.max_width.map(f32::to_bits).hash(&mut hasher);
    font_scale.to_bits().hash(&mut hasher);
    desc.spans.len().hash(&mut hasher);
    for span in &desc.spans {
        span.range.start.hash(&mut hasher);
        span.range.end.hash(&mut hasher);
        hash_text_style_for_measure(&span.style, &mut hasher);
    }
    let fp = hasher.finish();
    if fp == 0 { 1 } else { fp }
}

/// 计算 [`AlertDesc`] 自动换行测量指纹（覆盖标题、正文、按钮配置与显式尺寸，确保文案或按钮变化时触发重排）。
#[must_use]
pub(crate) fn compute_alert_measure_fingerprint(desc: &unbound_widgets::AlertDesc) -> u64 {
    use core::hash::{Hash as _, Hasher as _};
    let mut hasher = rustc_hash::FxHasher::default();
    0x414C_5254_u32.hash(&mut hasher);
    desc.title.hash(&mut hasher);
    desc.message.hash(&mut hasher);
    desc.copyable.hash(&mut hasher);
    desc.dismissible.hash(&mut hasher);
    desc.rect.width().to_bits().hash(&mut hasher);
    desc.rect.height().to_bits().hash(&mut hasher);
    let fp = hasher.finish();
    if fp == 0 { 1 } else { fp }
}

/// 计算支持局部缩放控件的确定性测量指纹（纳入有效缩放倍率）。
#[must_use]
pub(crate) fn compute_zoom_measure_fingerprint(effective_zoom: f32) -> u64 {
    use core::hash::{Hash as _, Hasher as _};
    let mut hasher = rustc_hash::FxHasher::default();
    0x5A4F_4F4D_u32.hash(&mut hasher);
    effective_zoom.to_bits().hash(&mut hasher);
    let fp = hasher.finish();
    if fp == 0 { 1 } else { fp }
}

/// 将全局界面字体族与等宽字体族覆写同步至 [`TextEngine`] 底层字体数据库，并在变更后清空塑形缓存。
pub(crate) fn apply_font_families_to_engine(
    engine: &mut TextEngine,
    ui_font_family: Option<&str>,
    mono_font_family: Option<&str>,
) {
    let db = engine.font_system_mut().db_mut();
    if let Some(ui_family) = ui_font_family {
        db.set_sans_serif_family(ui_family);
    } else {
        #[cfg(windows)]
        {
            let has_variable_ui_font = db.faces().any(|face| {
                face.families
                    .iter()
                    .any(|(family, _)| family == "Segoe UI Variable")
            });
            db.set_sans_serif_family(if has_variable_ui_font {
                "Segoe UI Variable"
            } else {
                "Segoe UI"
            });
        }
        #[cfg(not(windows))]
        {
            let sans = unbound_text::shaping::select_linux_sans_family(|candidate| {
                db.faces()
                    .any(|face| face.families.iter().any(|(family, _)| family == candidate))
            });
            db.set_sans_serif_family(sans);
        }
    }
    if let Some(mono_family) = mono_font_family {
        db.set_monospace_family(mono_family);
    } else {
        #[cfg(windows)]
        {
            let mono = unbound_text::shaping::select_windows_mono_family(|candidate| {
                db.faces()
                    .any(|face| face.families.iter().any(|(family, _)| family == candidate))
            });
            db.set_monospace_family(mono);
        }
        #[cfg(not(windows))]
        {
            let mono = unbound_text::shaping::select_linux_mono_family(|candidate| {
                db.faces()
                    .any(|face| face.families.iter().any(|(family, _)| family == candidate))
            });
            db.set_monospace_family(mono);
        }
    }
    engine.clear_caches();
}

pub const fn mix_key(base: u64, discriminator: u64) -> u64 {
    const FNV_PRIME: u64 = 0x100000001b3;
    let mut hash = base ^ discriminator;
    hash = hash.wrapping_mul(FNV_PRIME);
    hash
}

/// 将各类判别类型转换为用于 [`ui_key!`] 的 u64 的 trait。
pub trait KeyDiscriminator {
    /// 将自身转换为 u64 哈希/值。
    fn into_u64(self) -> u64;
}

impl KeyDiscriminator for u64 {
    #[inline]
    fn into_u64(self) -> u64 {
        self
    }
}

impl KeyDiscriminator for usize {
    #[inline]
    fn into_u64(self) -> u64 {
        self as u64
    }
}

impl KeyDiscriminator for u32 {
    #[inline]
    fn into_u64(self) -> u64 {
        self as u64
    }
}

impl KeyDiscriminator for i32 {
    #[inline]
    fn into_u64(self) -> u64 {
        self as u64
    }
}

impl KeyDiscriminator for &str {
    #[inline]
    fn into_u64(self) -> u64 {
        const_fnv1a_hash(self, 0, 0)
    }
}

impl KeyDiscriminator for &String {
    #[inline]
    fn into_u64(self) -> u64 {
        const_fnv1a_hash(self.as_str(), 0, 0)
    }
}

impl KeyDiscriminator for String {
    #[inline]
    fn into_u64(self) -> u64 {
        const_fnv1a_hash(self.as_str(), 0, 0)
    }
}

impl KeyDiscriminator for u16 {
    #[inline]
    fn into_u64(self) -> u64 {
        self as u64
    }
}

impl KeyDiscriminator for u8 {
    #[inline]
    fn into_u64(self) -> u64 {
        self as u64
    }
}

impl KeyDiscriminator for i64 {
    #[inline]
    fn into_u64(self) -> u64 {
        self as u64
    }
}

impl KeyDiscriminator for i16 {
    #[inline]
    fn into_u64(self) -> u64 {
        self as u64
    }
}

impl KeyDiscriminator for i8 {
    #[inline]
    fn into_u64(self) -> u64 {
        self as u64
    }
}

impl KeyDiscriminator for char {
    #[inline]
    fn into_u64(self) -> u64 {
        self as u64
    }
}

impl KeyDiscriminator for KeyScope {
    #[inline]
    fn into_u64(self) -> u64 {
        self.raw()
    }
}

/// 基于源码位置生成稳定编译期控件标识符的宏。
///
/// 若未传入区分符，则基于当前源码文件、行号与列号生成唯一的匿名容器键；
/// 若传入了区分符（如字符串字面量标识或基于索引的数值），则直接转换为确定性的 64 位键，
/// 确保声明处（view）与事件比对处（reduce）能够稳定匹配同一控件标识。
#[macro_export]
macro_rules! ui_key {
    () => {{
        const KEY: u64 = $crate::const_fnv1a_hash(file!(), line!(), column!());
        KEY
    }};
    ($discriminator:expr) => {{ $crate::KeyDiscriminator::into_u64($discriminator) }};
}

/// 受控地址栏描述符包装器：将外部传入的 [`unbound_widgets::AddressBarState`] 快照收口至统一 [`unbound_widgets::UiWidget`] 挂载管线。
#[derive(Clone, Debug)]
pub(crate) struct ControlledAddressBarWidget {
    pub(crate) desc: unbound_widgets::AddressBarDesc,
    pub(crate) external_state: Box<unbound_widgets::AddressBarState>,
}

impl unbound_widgets::UiWidget for ControlledAddressBarWidget {
    type State = unbound_widgets::AddressBarState;

    fn initial_state(&self) -> Self::State {
        (*self.external_state).clone()
    }

    fn sync_state(&self, state: &mut Self::State) {
        *state = (*self.external_state).clone();
    }

    fn intrinsic_size(&self, text_ctx: &mut unbound_widgets::TextCtx<'_>) -> Vec2 {
        self.desc.intrinsic_size(text_ctx)
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &unbound_widgets::WidgetInputEvent,
        ctx: &unbound_widgets::WidgetReduceCtx,
    ) -> unbound_widgets::WidgetReduceOutcome {
        self.desc.reduce(state, rect, event, ctx)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut unbound_widgets::TextCtx<'_>,
    ) -> WidgetOutput {
        self.desc
            .emit_laid_out(node, rect, control, state, text_ctx)
    }
}

/// [`unbound_widgets::UiWidget`] 的类型擦除 trait 对象适配器。
pub trait ErasedUiWidget: Send + Sync + core::fmt::Debug {
    /// 返回底层具体控件类型的动态引用（供运行时执行外部纹理句柄解析等桥接操作）。
    fn as_any(&self) -> &dyn core::any::Any;
    /// 使用真实文本整形计算控件的固有尺寸。
    fn intrinsic_size_erased(&self, text_ctx: &mut unbound_widgets::TextCtx<'_>) -> Vec2;
    /// 声明该控件是否接受指定鼠标按键的指针按下/释放/拖拽输入（默认仅 `PointerButton::Left`）。
    fn accepts_pointer_button_erased(&self, button: PointerButton) -> bool;
    /// 声明该控件在指针按下捕获期间是否属于直接操纵/拖拽型交互控件。
    fn claims_pointer_drag_erased(&self) -> bool;
    /// 将输入事件直接 reduce 到局部控件状态，返回消费状态与可选语义意图。
    fn reduce_erased(
        &self,
        key: u64,
        rect: Rect,
        event: &unbound_widgets::WidgetInputEvent,
        ctx: &unbound_widgets::WidgetReduceCtx,
        store: &mut WidgetStateStore,
    ) -> unbound_widgets::WidgetReduceOutcome;
    /// 确保控件状态已在状态池中挂载/初始化。
    fn ensure_state_erased(&self, key: u64, store: &mut WidgetStateStore);
    /// 按时间增量与全局动效策略步进控件持久化状态（ADR-0107）。
    fn tick_erased(
        &self,
        key: u64,
        dt: f32,
        policy: unbound_anim::MotionPolicy,
        store: &mut WidgetStateStore,
    ) -> unbound_widgets::WidgetTickOutcome;
    /// 声明该控件在当前配置下是否满足 CPU Tier 2 原语直写契约（ADR-0107）。
    fn supports_tier2_direct_patch_erased(&self) -> bool;
    /// 返回内置集合/表格/树/搜索控件的声明式 FLIP 布局过渡快照（普通控件返回 `None`）。
    fn layout_transition_snapshot_erased(
        &self,
        key: u64,
        rect: Rect,
        store: &WidgetStateStore,
    ) -> Option<unbound_widgets::layout_transition::WidgetLayoutTransitionSnapshot>;
    /// 使用已解析的布局矩形与类型化状态发出图元。
    fn emit_laid_out_erased(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        store: &WidgetStateStore,
        text_ctx: &mut unbound_widgets::TextCtx<'_>,
    ) -> WidgetOutput;
}

impl<W: unbound_widgets::UiWidget> ErasedUiWidget for W {
    fn as_any(&self) -> &dyn core::any::Any {
        self
    }

    fn intrinsic_size_erased(&self, text_ctx: &mut unbound_widgets::TextCtx<'_>) -> Vec2 {
        self.intrinsic_size(text_ctx)
    }

    fn ensure_state_erased(&self, key: u64, store: &mut WidgetStateStore) {
        // 命中既有状态时也必须把本帧标记为「已访问」，否则状态池的帧末回收会把仍在渲染的
        // 控件误判为已卸载并丢弃其状态（表现为隔帧重置）。此处统一走 `use_state_or_init`。
        let state = store.use_state_or_init::<W::State>(key, || self.initial_state());
        self.sync_state(state);
    }

    fn accepts_pointer_button_erased(&self, button: PointerButton) -> bool {
        self.accepts_pointer_button(button)
    }

    fn claims_pointer_drag_erased(&self) -> bool {
        self.claims_pointer_drag()
    }

    fn reduce_erased(
        &self,
        key: u64,
        rect: Rect,
        event: &unbound_widgets::WidgetInputEvent,
        ctx: &unbound_widgets::WidgetReduceCtx,
        store: &mut WidgetStateStore,
    ) -> unbound_widgets::WidgetReduceOutcome {
        let outcome = {
            let state = store.use_state_or_init::<W::State>(key, || self.initial_state());
            self.reduce(state, rect, event, ctx)
        };
        if outcome.is_consumed()
            && let Some(nav_desc) = self
                .as_any()
                .downcast_ref::<unbound_widgets::NavigationViewDesc>()
        {
            sync_navigation_view_reorder_to_store(key, nav_desc, store);
        }
        outcome
    }

    fn tick_erased(
        &self,
        key: u64,
        dt: f32,
        policy: unbound_anim::MotionPolicy,
        store: &mut WidgetStateStore,
    ) -> unbound_widgets::WidgetTickOutcome {
        let state = store.use_state_or_init::<W::State>(key, || self.initial_state());
        self.tick(state, dt, policy)
    }

    fn supports_tier2_direct_patch_erased(&self) -> bool {
        self.supports_tier2_direct_patch()
    }

    fn layout_transition_snapshot_erased(
        &self,
        key: u64,
        rect: Rect,
        store: &WidgetStateStore,
    ) -> Option<unbound_widgets::layout_transition::WidgetLayoutTransitionSnapshot> {
        if let Some(state) = store.get::<W::State>(key) {
            self.layout_transition_snapshot(rect, state)
        } else {
            let init = self.initial_state();
            self.layout_transition_snapshot(rect, &init)
        }
    }

    fn emit_laid_out_erased(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        store: &WidgetStateStore,
        text_ctx: &mut unbound_widgets::TextCtx<'_>,
    ) -> WidgetOutput {
        if let Some(state) = store.get::<W::State>(node) {
            self.emit_laid_out(node, rect, control, state, text_ctx)
        } else {
            let default_state = self.initial_state();
            self.emit_laid_out(node, rect, control, &default_state, text_ctx)
        }
    }
}

/// 将 `NavigationViewState` 已提交的排序布局自动回写至 `WidgetStateStore::reorder_layouts`（ADR-0125）。
pub(crate) fn sync_navigation_view_reorder_to_store(
    widget_key: u64,
    nav_desc: &unbound_widgets::NavigationViewDesc,
    store: &mut WidgetStateStore,
) {
    if !nav_desc.allow_reorder || !nav_desc.reorder_persistence.is_persistent() {
        return;
    }
    let committed = {
        let Some(nav_state) = store.get_mut::<unbound_widgets::NavigationViewState>(widget_key)
        else {
            return;
        };
        if !nav_state.take_reorder_dirty() {
            return;
        }
        (
            nav_state.export_reorder_overlay(nav_desc),
            nav_state.export_footer_reorder_overlay(nav_desc),
        )
    };
    let config = nav_desc.reorder_sanitize_config();
    if let Some(main_key) = nav_desc.reorder_persist_key() {
        let scope = UiStateScope::Persistent(main_key.clone());
        if let Some(overlay) = committed.0 {
            let _ = store.reorder_layouts_mut().set_with_config(
                widget_key,
                &scope,
                unbound_widgets::PersistedReorderLayout::Hierarchical(overlay),
                &config,
            );
        } else {
            let _ = store.reorder_layouts_mut().remove(widget_key, &scope);
        }
    }
    if let Some(footer_key) = nav_desc.footer_reorder_persist_key() {
        let scope = UiStateScope::Persistent(footer_key);
        if let Some(overlay) = committed.1 {
            let _ = store.reorder_layouts_mut().set_with_config(
                widget_key,
                &scope,
                unbound_widgets::PersistedReorderLayout::Linear(overlay),
                &config,
            );
        } else {
            let _ = store.reorder_layouts_mut().remove(widget_key, &scope);
        }
    }
}

/// 在 `AppRuntime` 挂载/布局 `NavigationViewDesc` 时，自动完成与 `WidgetStateStore::reorder_layouts` 的双向零配置同步（ADR-0125）。
pub(crate) fn sync_navigation_view_reorder_on_mount(
    widget_key: u64,
    nav_desc: &unbound_widgets::NavigationViewDesc,
    store: &mut WidgetStateStore,
) {
    if !nav_desc.allow_reorder || !nav_desc.reorder_persistence.is_persistent() {
        return;
    }
    let has_dirty = store
        .get::<unbound_widgets::NavigationViewState>(widget_key)
        .is_some_and(unbound_widgets::NavigationViewState::is_reorder_dirty);
    if has_dirty {
        sync_navigation_view_reorder_to_store(widget_key, nav_desc, store);
        return;
    }
    let (need_main, need_footer) =
        match store.get::<unbound_widgets::NavigationViewState>(widget_key) {
            Some(nav_state) if nav_state.reorder_revision() == 0 => (
                nav_state.reorder_overlay.is_none(),
                nav_state.footer_reorder_overlay.is_none(),
            ),
            _ => return,
        };
    let stored_main = if need_main {
        nav_desc.reorder_persist_key().and_then(|key| {
            let scope = UiStateScope::Persistent(key.clone());
            match store.reorder_layouts().get(widget_key, &scope) {
                Some(unbound_widgets::PersistedReorderLayout::Hierarchical(overlay)) => {
                    Some(overlay.clone())
                }
                _ => None,
            }
        })
    } else {
        None
    };
    let stored_footer = if need_footer {
        nav_desc.footer_reorder_persist_key().and_then(|key| {
            let scope = UiStateScope::Persistent(key);
            match store.reorder_layouts().get(widget_key, &scope) {
                Some(unbound_widgets::PersistedReorderLayout::Linear(overlay)) => {
                    Some(overlay.clone())
                }
                _ => None,
            }
        })
    } else {
        None
    };
    if (stored_main.is_some() || stored_footer.is_some())
        && let Some(nav_state) = store.get_mut::<unbound_widgets::NavigationViewState>(widget_key)
    {
        if let Some(overlay) = stored_main {
            nav_state.hydrate_reorder_overlay(nav_desc, &overlay);
        }
        if let Some(overlay) = stored_footer {
            nav_state.hydrate_footer_reorder_overlay(&overlay);
        }
    }
}

/// 语义根节点标识。
///
/// 这是**保留键**：控件键空间不得占用它。语义根本身占据语义树里的这个键，
/// 若某个控件恰好用同一个键，层级重建时语义根会被挂到它自己的子节点列表里，
/// 任何树遍历都会陷入死循环。运行时会把撞车的控件改派到派生键上。
pub const ROOT: u64 = 1;

/// 应用声明一次归约（reduction）所失效的范围。
///
/// 运行时据此跳过不必要的重建并告知窗口是否需要新的无障碍快照；
/// 渲染器本身始终只看到 [`SceneDiff`]。
///
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct DirtyFlags {
    pub(crate) bits: u8,
}

impl DirtyFlags {
    /// 无任何变更。
    pub const NONE: Self = Self { bits: 0 };
    /// 仅像素内容变更。
    pub const PAINT: Self = Self { bits: 1 };
    /// 几何变更；必须重建。
    pub const LAYOUT: Self = Self { bits: 1 << 1 };
    /// 无障碍树变更。
    pub const A11Y: Self = Self { bits: 1 << 2 };
    /// 文本 / IME 布局变更。
    pub const TEXT: Self = Self { bits: 1 << 3 };
    /// 全部失效，包括新的场景根节点。
    pub const ALL: Self = Self { bits: 0b1111 };

    /// 原始位标志。
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.bits
    }

    /// 从原始位标志构建，丢弃未知位。
    #[must_use]
    pub const fn from_bits_truncate(bits: u8) -> Self {
        Self {
            bits: bits & Self::ALL.bits,
        }
    }

    /// 是否已设置 `other` 的所有位。
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.bits & other.bits == other.bits
    }

    /// 合并两个结果。
    #[must_use]
    pub const fn merge(self, other: Self) -> Self {
        Self {
            bits: self.bits | other.bits,
        }
    }

    /// 是否需要重建。
    #[must_use]
    pub const fn needs_rebuild(self) -> bool {
        self.contains(Self::LAYOUT) || self.contains(Self::ALL)
    }

    /// 是否必须重新发布无障碍树。
    #[must_use]
    pub const fn needs_a11y(self) -> bool {
        self.contains(Self::A11Y) || self.needs_rebuild()
    }
}

impl core::ops::BitOr for DirtyFlags {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        self.merge(rhs)
    }
}

impl core::ops::BitOrAssign for DirtyFlags {
    fn bitor_assign(&mut self, rhs: Self) {
        *self = self.merge(rhs);
    }
}

/// 帧级声明式动画驱动需求（ADR-0107）。
///
/// 由应用视图构建期、自驱动画控件或运行时过渡统一上报，聚合为连续节拍保活或单次离散唤醒。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AnimationDemand {
    /// 随显示器刷新率持续保活推进。
    Continuous,
    /// 以目标帧率上限持续保活推进（例如 `30` / `60` FPS）。
    AtFps(u32),
    /// 在指定延迟后单次唤醒（离散定时，不置位连续动画节拍）。
    After(Duration),
}

/// 帧级动画需求聚合器（内部使用）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AnimationDemandTracker {
    pub(crate) continuous: bool,
    pub(crate) target_fps: Option<u32>,
    pub(crate) discrete_after: Option<Duration>,
}

impl AnimationDemandTracker {
    fn clear(&mut self) {
        self.continuous = false;
        self.target_fps = None;
        self.discrete_after = None;
    }

    fn request(&mut self, demand: AnimationDemand) {
        match demand {
            AnimationDemand::Continuous => {
                self.continuous = true;
            }
            AnimationDemand::AtFps(fps) => {
                let clamped = fps.max(1);
                self.target_fps = Some(self.target_fps.map_or(clamped, |prev| prev.max(clamped)));
            }
            AnimationDemand::After(delay) => {
                self.discrete_after =
                    Some(self.discrete_after.map_or(delay, |prev| prev.min(delay)));
            }
        }
    }

    const fn has_continuous(&self) -> bool {
        self.continuous || self.target_fps.is_some()
    }

    const fn target_fps(&self) -> Option<u32> {
        if self.continuous {
            None
        } else {
            self.target_fps
        }
    }

    const fn discrete_wake_in(&self) -> Option<Duration> {
        self.discrete_after
    }

    const fn has_any(&self) -> bool {
        self.continuous || self.target_fps.is_some() || self.discrete_after.is_some()
    }

    fn merge_from(&mut self, other: &Self) {
        if other.continuous {
            self.continuous = true;
        }
        if let Some(fps) = other.target_fps {
            self.target_fps = Some(self.target_fps.map_or(fps, |prev| prev.max(fps)));
        }
        if let Some(delay) = other.discrete_after {
            self.discrete_after = Some(self.discrete_after.map_or(delay, |prev| prev.min(delay)));
        }
    }
}

/// 应用词汇表中的键盘按键。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum AppKey {
    Tab,
    Escape,
    Enter,
    Space,
    Backspace,
    Delete,
    Insert,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    ContextMenu,
    CapsLock,
    /// `F1`..`F24` 功能键。
    F(u8),
    Copy,
    Cut,
    Paste,
    Undo,
    Redo,
    /// 其他按键，以其字符标识。
    Character(char),
}

impl AppKey {
    /// [`KeyChord`] 绑定使用的稳定名称。
    #[must_use]
    pub const fn chord_name(self) -> Option<&'static str> {
        Some(match self {
            Self::Tab => "Tab",
            Self::Escape => "Escape",
            Self::Enter => "Enter",
            Self::Space => "Space",
            Self::Backspace => "Backspace",
            Self::Delete => "Delete",
            Self::Insert => "Insert",
            Self::Left => "ArrowLeft",
            Self::Right => "ArrowRight",
            Self::Up => "ArrowUp",
            Self::Down => "ArrowDown",
            Self::Home => "Home",
            Self::End => "End",
            Self::PageUp => "PageUp",
            Self::PageDown => "PageDown",
            Self::ContextMenu => "ContextMenu",
            Self::CapsLock => "CapsLock",
            Self::Copy => "Copy",
            Self::Cut => "Cut",
            Self::Paste => "Paste",
            Self::Undo => "Undo",
            Self::Redo => "Redo",
            Self::F(_) | Self::Character(_) => return None,
        })
    }

    /// 该按键与 `modifiers` 构成的组合键。
    ///
    /// 字符会折叠为小写：按住 Shift 时键盘上报 `P`，
    /// 但写作 `Ctrl+Shift+P` 的绑定必须能匹配它。
    #[must_use]
    pub fn chord(self, modifiers: Modifiers) -> KeyChord {
        let key = match self {
            Self::Character(character) => KeyName::Char(character.to_ascii_lowercase()),
            Self::F(number) => KeyName::Function(number),
            other => KeyName::Named(other.chord_name().unwrap_or("Unidentified")),
        };
        KeyChord {
            key,
            ctrl: modifiers.ctrl,
            shift: modifiers.shift,
            alt: modifiers.alt,
            meta: modifiers.meta,
        }
    }
}

/// 当前按下的修饰键。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub meta: bool,
}

/// IME 组合输入更新。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImeUpdate {
    /// 当前输入法是否启用。
    pub enabled: bool,
    /// 正在组合的文本；组合结束时为空。
    pub preedit: String,
    /// 预编辑文本内当前光标 / 选区字节范围。
    pub cursor_range: Option<(usize, usize)>,
    /// 若本次完成组合输入，则为已提交的字符串。
    pub commit: Option<String>,
    /// 组合被取消（失焦或输入法关闭）。
    pub cancelled: bool,
}

/// **已解析**的应用事件。
///
/// 指针目标已根据上一帧的命中区域拾取完毕；应用无需关心控件位于何处。
///
#[derive(Clone, Debug, PartialEq)]
pub enum AppEvent {
    /// 焦点或焦点作用域进出发生变化（由 `AppRuntime::emit_focus_changed` 统一派发）。
    ///
    /// 复用 [`unbound_input::FocusChanged`]：`left_scopes` 由内向外，`entered_scopes` 由外向内。
    /// 仅在 `from != to` 时发射；默认不强制触发重排，由宿主按需返回 [`DirtyFlags`]。
    FocusChanged(FocusChanged),
    /// 指针移动；`hovered` 为其下方的节点。
    ///
    /// 契约说明：一旦路由器进入拖拽态并发射 [`AppEvent::DragStart`] / [`AppEvent::Drag`]，
    /// 拖拽期间不会伴随发射 `PointerMove`；物理指针移动由 `AppRuntime::pointer_move`
    /// 在路由拆分前先行喂入 `ShortcutEngine`。
    PointerMove { pos: Vec2, hovered: Option<u64> },
    /// 指针进入指定命中节点，携带相对该节点左上角的局部逻辑坐标。
    NodePointerEnter { node: u64, local_pos: Vec2 },
    /// 指针在当前悬停节点内部移动，携带相对该节点左上角的局部逻辑坐标。
    NodePointerMove { node: u64, local_pos: Vec2 },
    /// 指针离开先前悬停的命中节点。
    NodePointerLeave { node: u64 },
    /// 鼠标按键在 `target` 上按下。
    PointerDown {
        pos: Vec2,
        target: Option<u64>,
        button: PointerButton,
        click_count: u8,
    },
    /// 鼠标按键在 `target` 上释放。
    PointerUp {
        pos: Vec2,
        target: Option<u64>,
        button: PointerButton,
    },
    /// 完成一次单击。
    Click { node: u64, pos: Vec2, count: u8 },
    /// 完成一次双击。
    DoubleClick { node: u64, pos: Vec2 },
    /// 在 `node` 上开始拖拽。
    ///
    /// 契约说明：`DragStart` 与后续 [`AppEvent::Drag`] 期间不会伴随发射 [`AppEvent::PointerMove`]；
    /// 需要在拖拽过程中响应物理指针移动的快捷键手势由 `AppRuntime::pointer_move` 在路由拆分前
    /// 直接喂入 `ShortcutEngine`。
    DragStart {
        node: u64,
        pos: Vec2,
        button: PointerButton,
    },
    /// 拖拽移动了 `delta`（`DragStart`/`Drag` 期间不伴随发射 [`AppEvent::PointerMove`]）。
    Drag { node: u64, pos: Vec2, delta: Vec2 },
    /// Emitted when a pointer drag gesture ends on button release.
    DragEnd {
        node: u64,
        pos: Vec2,
        button: PointerButton,
    },
    /// 当前指针捕获或拖拽交互被中止（如系统发送 `WM_CAPTURECHANGED`、窗口失焦或主动取消捕获）。
    PointerCancel {
        /// 失去捕获或被中止拖拽的原目标节点（若当时无显式节点捕获则为 `None`）。
        target: Option<u64>,
    },
    /// 滚轮在 `target` 上滚动。
    Wheel {
        pos: Vec2,
        delta: Vec2,
        target: Option<u64>,
    },
    /// 滚动容器（`ScrollView` / `VirtualList` / `VirtualMasonry`）的物理偏移因用户交互发生变化。
    ScrollChanged { target: u64, offset: Vec2 },
    /// 虚拟视口（`virtual_viewport`）的 `f64` 逻辑滚动比例发生变化。
    LogicalScrollRatioChanged {
        target: u64,
        axis: unbound_widgets::ScrollbarAxis,
        ratio: f64,
        source: LogicalScrollSource,
    },
    /// 虚拟视口（`virtual_viewport`）收到未经逻辑总尺寸缩放的原始滚轮像素增量。
    LogicalScrollWheel {
        target: u64,
        pos: Vec2,
        delta_px: Vec2,
    },
    /// 在 `node` 上完成一次右键/辅助点击。
    ContextMenu { node: u64, pos: Vec2 },
    /// 键盘快捷键匹配了快捷键绑定（兼容历史动作事件）。
    Shortcut { action: u64 },
    /// 统一命令目录快捷键触发。
    Command {
        id: CommandId,
        target: Option<u64>,
        phase: TriggerPhase,
    },
    /// 按键被按下或释放。
    Key {
        key: AppKey,
        pressed: bool,
        modifiers: Modifiers,
    },
    /// 键盘修饰键（`Shift`/`Ctrl`/`Alt`/`Meta`）状态发生实际变化。
    /// 仅在拖拽或悬停协商态下由运行时主动派发，供应用即时刷新 HUD 与拖放协商状态。
    ModifiersChanged { modifiers: Modifiers },
    /// 已键入文本（已经过 IME 提交）。
    Text { text: String },
    /// IME 组合输入状态变更。
    Ime { update: ImeUpdate },
    /// 窗口尺寸变更。
    Resize { size: Vec2 },
    /// 窗口外框位置变更（屏幕物理像素坐标）。
    Moved { x: i32, y: i32 },
    /// 原生窗口关闭请求（如 `Alt+F4` 或任务栏关窗）；应用可选择拦截或显式调用关窗命令。
    CloseRequested,
    /// 窗口遮挡状态变更（`true` 表示窗口完全不可见/被遮挡，可跳过高耗渲染与后台动画）。
    WindowOccluded(bool),
    /// 窗口最小化状态变更（`true` 表示已最小化，后台动画/视频背景应自动暂停）。
    WindowMinimized(bool),
    /// 窗口可见性变更（`false` 表示隐藏或缩入托盘）。
    WindowVisibilityChanged(bool),
    /// 原生窗口激活聚焦状态变更（`false` 表示窗口失去 OS 焦点，如 `Alt+Tab` 切窗）。
    WindowFocused(bool),
    /// 主题变更。
    Theme { kind: ThemeKind },
    /// 操作系统主题强调色变更（由 OS 事件推送，无需轮询注册表）。
    SystemAccentChanged { color: unbound_math::Color },
    /// 操作系统透明效果开关变更（如 Windows `EnableTransparency`）。
    SystemTransparencyChanged { enabled: bool },
    /// 操作系统桌面壁纸变更（如 `SPI_SETDESKWALLPAPER` 或注册表事件）。
    SystemWallpaperChanged,
    /// 显示器拓扑、分辨率或旋转方向变更（如 Win32 `WM_DISPLAYCHANGE`）。
    DisplayTopologyChanged,
    /// 窗口所在显示器变更（携带平台显示器句柄标识，如 Win32 `HMONITOR`）。
    MonitorChanged { monitor_id: isize },
    /// 操作系统虚拟桌面切换或当前虚拟桌面壁纸变更。
    VirtualDesktopChanged,
    /// 操作系统会话状态（锁屏/解锁/会话切换）或电源状态（休眠/恢复）变更。
    SystemSession(SystemSessionEvent),
    /// 辅助技术请求执行动作。
    A11y {
        target: u64,
        action: A11yAction,
        value: Option<String>,
    },
    /// 帧时钟 tick。
    Tick { dt: f32 },
    /// 通过 [`AppContext::set_timeout`] 调度的定时器触发。
    Timer { token: TimerToken },
    /// 系统文件正在窗口上方悬停或移动。
    FileHover {
        /// 当前悬停的文件路径列表（部分平台悬停阶段可能尚未解析路径，允许为空）。
        paths: Vec<std::path::PathBuf>,
        /// 相对窗口客户区的逻辑坐标（DPI 缩放后）；无法获取时为 `None`。
        pos: Option<Vec2>,
        /// 悬停时的键盘修饰键状态。
        modifiers: Modifiers,
    },
    /// 系统文件已拖放至窗口。
    FileDrop {
        /// 原子批量投递的完整文件路径列表。
        paths: Vec<std::path::PathBuf>,
        /// 相对窗口客户区的逻辑坐标（DPI 缩放后）；无法获取时为 `None`。
        pos: Option<Vec2>,
        /// 放下时的键盘修饰键状态。
        modifiers: Modifiers,
    },
    /// 系统文件拖拽离开窗口且未放下。
    FileHoverCancelled,
    /// 收到跨程序拖入的单一权威事件（携带完整 OS 协议上下文与多形态载荷）。
    InboundDragPayload {
        /// 结构化跨程序拖拽载荷（`files` / `virtual_files` / `image` / `text` / `url`）。
        payload: unbound_platform::PlatformDragPayload,
        /// `false` 表示悬停或离开，`true` 表示释放投递（以 `phase` 为权威区分）。
        dropped: bool,
        /// 当前入站拖放生命周期阶段（悬停 / 投放 / 离开取消）。
        phase: unbound_platform::InboundDragPhase,
        /// 相对窗口客户区的逻辑坐标（DPI 缩放后）；无法获取或离开阶段为 `None`。
        pos: Option<Vec2>,
        /// 悬停或投放时的实时键盘修饰键状态。
        modifiers: Modifiers,
        /// 拖拽源声明的允许效果掩码（Windows `dwOKEffects` / Wayland `source_actions`）。
        allowed_effects: unbound_platform::DropEffectMask,
        /// 拖拽源声明的首选默认效果（Windows `CFSTR_PREFERREDDROPEFFECT`）。
        preferred_effect: Option<unbound_platform::DropEffect>,
        /// 是否为右键拖拽（在 `DragEnter` / `DragOver` 捕获 `MK_RBUTTON` 并保留至 `Drop`）。
        is_right_drag: bool,
        /// 平台层同期与宿主协商出的生效效果。
        negotiated_effect: unbound_platform::DropEffect,
        /// 若本次投放包含虚拟文件流，提供异步或有界流式落盘句柄。
        virtual_file_drop: Option<unbound_platform::VirtualFileDropHandle>,
        /// 若非异步虚拟文件源超出 `64 MiB` 上限被显式拒收，携带结构化原因。
        virtual_files_rejected_reason: Option<String>,
    },
    /// 管理员降级模式下 30ms 非侵入式悬停轮询上报的外部拖拽悬停状态。
    ElevatedDragHover {
        /// 当前光标是否正按住左键悬停在本窗口上方。
        hovering: bool,
        /// 换算后的窗口客户区逻辑坐标；无法换算时为 `None`。
        pos: Option<Vec2>,
        /// 原始屏幕物理像素坐标。
        cursor_screen: (i32, i32),
    },
    /// 原生外拖期间 30ms 节流采样回传的外部目标反馈（目标进程名、`IDC_NO` 与 UIPI 禁止原因）。
    ExternalDragFeedback(unbound_platform::ExternalDragFeedback),
    /// 请求创建的浮窗/幽灵窗已完成原生创建并分配真实 [`unbound_platform::WindowId`]。
    FloatingWindowCreated {
        tag: u64,
        id: unbound_platform::WindowId,
    },
    /// 此前创建的浮窗/幽灵窗已关闭销毁。
    FloatingWindowClosed { id: unbound_platform::WindowId },
    /// 全局 UI 逻辑缩放比变更（对齐 `CANONICAL_SCALE_STEPS` 七档缩放）。
    UiScaleChanged { scale: f32 },
    /// 界面语言区域变更（默认 `"en-US"`，支持 `"zh-CN"` 等）。
    LocaleChanged { locale: String },
    /// 宿主后台线程或 Tokio 异步任务投递的自定义事件。
    Custom { id: u64, payload: String },
    /// 原生 Win32 OLE 向外文件拖出操作结束回执。
    ExternalFileDragFinished(unbound_platform::OutboundFileDragOutcome),
    /// 越界原生弹出窗已被平台宿主关闭（如失焦、宿主最小化或级联回收）。
    NativePopupDismissed {
        /// 被关闭的原生弹出窗标识（对应浮层节点键）。
        id: u64,
    },
    /// 覆盖层已被运行时关闭（如按下 `Escape` 或点击浮层外部），
    /// 供应用侧同步清理业务打开态，避免残留幽灵状态。
    OverlayDismissed {
        /// 被关闭的浮层节点键。
        node: u64,
    },
    /// 上下文菜单（含级联子菜单）叶子项被点击激活。
    ContextMenuAction {
        /// 调用 `ViewBuilder::context_menu` 时传入的有效菜单键。
        menu: u64,
        /// 从根菜单到被激活叶子项的索引路径（顶层项长度为 1，子菜单项长度 >= 2）。
        path: Vec<usize>,
    },
    /// 上下文菜单嵌入式滑块值变化（拖拽期间 `committed = false`，松手或键盘步进 `committed = true`）。
    ContextMenuSliderChanged {
        /// 调用 `ViewBuilder::context_menu` 时传入的有效菜单键。
        menu: u64,
        /// 从根菜单到目标滑块项的索引路径（顶层项长度为 1，子菜单项长度 >= 2）。
        path: Vec<usize>,
        /// 步进量化并钳制至 `[min, max]` 后的当前数值。
        value: f32,
        /// 是否为已提交值（指针释放或键盘步进为 `true`，指针按下与拖拽过程为 `false`）。
        committed: bool,
    },
    /// 上下文菜单顶部横向快捷操作按钮被点击激活。
    ContextMenuQuickAction {
        /// 调用 `ViewBuilder::context_menu` 时传入的有效菜单键。
        menu: u64,
        /// 被点击快捷操作按钮的稳定语义标识。
        item_id: unbound_widgets::MenuItemId,
    },
    /// 级联懒加载子菜单首次展开，请求宿主异步填充子菜单项（每会话每项去重触发）。
    ContextMenuSubmenuOpening {
        /// 当前上下文菜单会话令牌（用于回填 [`unbound_widgets::ContextMenuService::patch_submenu`]）。
        session: unbound_widgets::SessionToken,
        /// 正在展开的父级菜单项语义标识。
        item_id: unbound_widgets::MenuItemId,
    },
    /// 托管系统托盘交互与生命周期事件。
    Tray(unbound_platform::TrayEvent),
    /// 托管路径选择器的原生文件/目录对话框已完成（`path == None` 表示用户取消）。
    PathPickerDialogCompleted {
        /// 路径选择器的生效根键（与 `ViewBuilder::path_picker_managed` 的作用域解析根键一致）。
        key: u64,
        /// 用户选中的本地路径；取消对话框时为 `None`。
        path: Option<std::path::PathBuf>,
    },
    /// 异步路径补全器完成一次目录枚举并回推候选结果（由 `async_sender` + `SharedAppWaker` 投递）。
    PathCompletionReady {
        /// 目标路径选择器或地址栏的生效根键。
        key: u64,
        /// 查询单调序号，用于丢弃过期/乱序响应。
        query_seq: u64,
        /// 发起该批补全时的输入文本。
        query: String,
        /// 已按模式与扩展名过滤并排序的候选项列表。
        suggestions: Vec<String>,
    },
}

impl AppEvent {
    /// 返回产生本事件的目标控件键（若事件类型包含目标节点）。
    #[must_use]
    pub fn target_node(&self) -> Option<u64> {
        match self {
            AppEvent::Click { node, .. }
            | AppEvent::DoubleClick { node, .. }
            | AppEvent::ContextMenu { node, .. }
            | AppEvent::DragStart { node, .. }
            | AppEvent::Drag { node, .. }
            | AppEvent::DragEnd { node, .. } => Some(*node),
            AppEvent::PathPickerDialogCompleted { key, .. }
            | AppEvent::PathCompletionReady { key, .. } => Some(*key),
            AppEvent::PointerDown { target, .. }
            | AppEvent::PointerUp { target, .. }
            | AppEvent::Wheel { target, .. } => *target,
            AppEvent::A11y { target, .. }
            | AppEvent::ScrollChanged { target, .. }
            | AppEvent::LogicalScrollRatioChanged { target, .. }
            | AppEvent::LogicalScrollWheel { target, .. } => Some(*target),
            AppEvent::OverlayDismissed { node }
            | AppEvent::NodePointerEnter { node, .. }
            | AppEvent::NodePointerMove { node, .. }
            | AppEvent::NodePointerLeave { node } => Some(*node),
            AppEvent::ContextMenuAction { menu, .. }
            | AppEvent::ContextMenuQuickAction { menu, .. }
            | AppEvent::ContextMenuSliderChanged { menu, .. } => Some(*menu),
            _ => None,
        }
    }

    /// 若本事件包含交互目标节点，从上下文局部状态池中提取绑定的强类型 Action。
    #[must_use]
    pub fn action<A: Clone + Send + Sync + 'static>(&self, ctx: &AppContext) -> Option<A> {
        self.target_node().and_then(|node| ctx.action::<A>(node))
    }
}

/// 虚拟视口 `f64` 逻辑滚动比例变更的来源类型。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum LogicalScrollSource {
    /// 用户拖拽逻辑滚动条滑块产生的新比例。
    ThumbDrag,
    /// 用户点击逻辑滚动条空白轨道产生的居中跳转比例。
    TrackClick,
    /// ADR-0062 持久化延迟恢复票据在内容就绪后落位派发的比例。
    PersistenceRestore,
}

/// 声明式滚动视图配置对象（统一取代 `scroll_view*` 与 `adaptive_scroll_view*` 系列重载）。
#[derive(Clone, Debug)]
pub struct ScrollViewConfig {
    /// 可选自定义外层布局描述符（为 `None` 时按 `axes` 与 `adaptive` 生成默认布局）。
    pub desc: Option<RawNodeDesc>,
    /// 滚动轴向（默认纵向 [`unbound_widgets::ScrollAxis::Vertical`]）。
    pub axes: unbound_widgets::ScrollAxis,
    /// 滚动条显隐策略（默认 [`unbound_widgets::ScrollBarVisibility::Auto`]）。
    pub visibility: unbound_widgets::ScrollBarVisibility,
    /// 滚动条外观样式（默认 [`unbound_widgets::ScrollBarStyle::DEFAULT`]）。
    pub style: unbound_widgets::ScrollBarStyle,
    /// ADR-0062 滚动位置持久化策略（默认 [`unbound_widgets::ScrollPersistence::Ephemeral`]）。
    pub persistence: unbound_widgets::ScrollPersistence,
    /// 是否启用两趟自适应布局（默认 `false`；启用时语义与 `FlyoutScrollBody::Scrollable` 同构）。
    pub adaptive: bool,
}

impl Default for ScrollViewConfig {
    fn default() -> Self {
        Self {
            desc: None,
            axes: unbound_widgets::ScrollAxis::Vertical,
            visibility: unbound_widgets::ScrollBarVisibility::Auto,
            style: unbound_widgets::ScrollBarStyle::DEFAULT,
            persistence: unbound_widgets::ScrollPersistence::Ephemeral,
            adaptive: false,
        }
    }
}

impl ScrollViewConfig {
    /// 创建纵向滚动默认配置。
    #[must_use]
    pub fn vertical() -> Self {
        Self::default().axes(unbound_widgets::ScrollAxis::Vertical)
    }

    /// 创建横向滚动配置。
    #[must_use]
    pub fn horizontal() -> Self {
        Self::default().axes(unbound_widgets::ScrollAxis::Horizontal)
    }

    /// 创建双轴滚动配置。
    #[must_use]
    pub fn both() -> Self {
        Self::default().axes(unbound_widgets::ScrollAxis::Both)
    }

    /// 设置自定义外层布局描述符。
    #[must_use]
    pub fn layout(mut self, desc: RawNodeDesc) -> Self {
        self.desc = Some(desc);
        self
    }

    /// 设置滚动轴向。
    #[must_use]
    pub const fn axes(mut self, axes: unbound_widgets::ScrollAxis) -> Self {
        self.axes = axes;
        self
    }

    /// 设置滚动条显隐策略。
    #[must_use]
    pub const fn visibility(mut self, visibility: unbound_widgets::ScrollBarVisibility) -> Self {
        self.visibility = visibility;
        self
    }

    /// 设置滚动条外观样式。
    #[must_use]
    pub const fn style(mut self, style: unbound_widgets::ScrollBarStyle) -> Self {
        self.style = style;
        self
    }

    /// 设置 ADR-0062 滚动位置持久化策略。
    #[must_use]
    pub fn persistence(mut self, persistence: unbound_widgets::ScrollPersistence) -> Self {
        self.persistence = persistence;
        self
    }

    /// 设置是否启用自适应高度两趟布局。
    #[must_use]
    pub const fn adaptive(mut self, adaptive: bool) -> Self {
        self.adaptive = adaptive;
        self
    }
}

/// 声明式虚拟视口 / `f64` 逻辑滚动容器配置（ADR-0062）。
///
/// 不实现 `Default`，强制调用方显式指定 [`unbound_widgets::ScrollPersistence`] 策略，
/// 防止未声明持久化键或误跳过恢复逻辑。
#[derive(Clone, Debug, PartialEq)]
pub struct VirtualViewportConfig {
    /// 当前归一化逻辑滚动比例（`[0.0, 1.0]`）。
    pub scroll_ratio: f64,
    /// 当前视口占逻辑总空间的比例（`[0.0, 1.0]`；`>= 1.0` 表示未溢出）。
    pub viewport_fraction: f64,
    /// 逻辑滚动条滑块最小长度下限（逻辑像素，默认 [`unbound_widgets::scroll::MIN_THUMB`] = 30.0）。
    pub min_thumb_px: f64,
    /// 逻辑滚动轴方向（垂直或水平）。
    pub axis: unbound_widgets::ScrollbarAxis,
    /// 逻辑滚动条可见性策略（默认 [`unbound_widgets::ScrollBarVisibility::Auto`]）。
    pub scrollbar_visibility: unbound_widgets::ScrollBarVisibility,
    /// 逻辑滚动条视觉与命中带宽配置。
    pub scrollbar_style: unbound_widgets::ScrollBarStyle,
    /// 滚轮越界冒泡策略（默认 [`unbound_widgets::OverscrollBehavior::Auto`]）。
    pub overscroll_behavior: unbound_widgets::OverscrollBehavior,
    /// ADR-0062 持久化策略（调用方必须显式声明）。
    pub persistence: unbound_widgets::ScrollPersistence,
    /// 宿主当前异步内容是否已就绪（为 `false` 时延迟恢复票据保持挂起而不覆写为 `0.0`）。
    pub content_ready: bool,
}

impl VirtualViewportConfig {
    /// 构造指定坐标轴的虚拟视口配置（必须显式传入 `persistence` 策略）。
    #[must_use]
    pub fn new(
        scroll_ratio: f64,
        viewport_fraction: f64,
        axis: unbound_widgets::ScrollbarAxis,
        persistence: unbound_widgets::ScrollPersistence,
    ) -> Self {
        Self {
            scroll_ratio: if scroll_ratio.is_finite() {
                scroll_ratio.clamp(0.0, 1.0)
            } else {
                0.0
            },
            viewport_fraction: if viewport_fraction.is_finite() {
                viewport_fraction.clamp(0.0, 1.0)
            } else {
                1.0
            },
            min_thumb_px: f64::from(unbound_widgets::scroll::MIN_THUMB),
            axis,
            scrollbar_visibility: unbound_widgets::ScrollBarVisibility::Auto,
            scrollbar_style: unbound_widgets::ScrollBarStyle::DEFAULT,
            overscroll_behavior: unbound_widgets::OverscrollBehavior::Auto,
            persistence,
            content_ready: true,
        }
    }

    /// 构造垂直轴虚拟视口配置。
    #[must_use]
    pub fn vertical(
        scroll_ratio: f64,
        viewport_fraction: f64,
        persistence: unbound_widgets::ScrollPersistence,
    ) -> Self {
        Self::new(
            scroll_ratio,
            viewport_fraction,
            unbound_widgets::ScrollbarAxis::Vertical,
            persistence,
        )
    }

    /// 构造水平轴虚拟视口配置。
    #[must_use]
    pub fn horizontal(
        scroll_ratio: f64,
        viewport_fraction: f64,
        persistence: unbound_widgets::ScrollPersistence,
    ) -> Self {
        Self::new(
            scroll_ratio,
            viewport_fraction,
            unbound_widgets::ScrollbarAxis::Horizontal,
            persistence,
        )
    }

    /// 设置滑块最小长度下限（逻辑像素）。
    #[must_use]
    pub fn with_min_thumb_px(mut self, min_thumb_px: f64) -> Self {
        self.min_thumb_px = if min_thumb_px.is_finite() && min_thumb_px > 0.0 {
            min_thumb_px
        } else {
            f64::from(unbound_widgets::scroll::MIN_THUMB)
        };
        self
    }

    /// 设置逻辑滚动条可见性策略。
    #[must_use]
    pub fn with_visibility(mut self, visibility: unbound_widgets::ScrollBarVisibility) -> Self {
        self.scrollbar_visibility = visibility;
        self
    }

    /// 设置逻辑滚动条样式。
    #[must_use]
    pub fn with_scrollbar_style(mut self, style: unbound_widgets::ScrollBarStyle) -> Self {
        self.scrollbar_style = style;
        self
    }

    /// 设置滚轮越界冒泡策略。
    #[must_use]
    pub fn with_overscroll_behavior(
        mut self,
        behavior: unbound_widgets::OverscrollBehavior,
    ) -> Self {
        self.overscroll_behavior = behavior;
        self
    }

    /// 显式标记宿主异步内容当前是否已就绪（冷启动数据加载期间传 `false` 挂起延迟恢复票据）。
    #[must_use]
    pub fn with_content_ready(mut self, ready: bool) -> Self {
        self.content_ready = ready;
        self
    }
}

/// 运行时每帧登记的活跃虚拟视口逻辑滚动区域快照。
#[derive(Clone, Debug, PartialEq)]
pub struct LogicalViewportArea {
    /// 虚拟视口唯一控件键。
    pub id: u64,
    /// 视口屏幕裁剪矩形（逻辑像素）。
    pub viewport: Rect,
    /// 当前归一化逻辑滚动比例（`[0.0, 1.0]`）。
    pub scroll_ratio: f64,
    /// 当前视口占逻辑总空间的比例（`[0.0, 1.0]`）。
    pub viewport_fraction: f64,
    /// 滑块最小长度下限（逻辑像素）。
    pub min_thumb_px: f64,
    /// 滚动轴方向。
    pub axis: unbound_widgets::ScrollbarAxis,
    /// 逻辑滚动条可见性策略。
    pub scrollbar_visibility: unbound_widgets::ScrollBarVisibility,
    /// 逻辑滚动条样式配置。
    pub scrollbar_style: unbound_widgets::ScrollBarStyle,
    /// 滚轮越界冒泡策略。
    pub overscroll_behavior: unbound_widgets::OverscrollBehavior,
    /// ADR-0062 持久化策略。
    pub persistence: unbound_widgets::ScrollPersistence,
    /// 本帧宿主内容是否就绪。
    pub content_ready: bool,
    /// 滚动条绘制顺序键。
    pub z: u16,
    /// 滚动条命中层。
    pub layer: u8,
    /// 所属裁剪节点索引（可选）。
    pub clip_idx: Option<u32>,
    /// 是否由运行时自动合成叠加逻辑滚动条。
    pub synthesize_scrollbar: bool,
}

impl LogicalViewportArea {
    /// 基于本帧布局矩形与 `f64` 逻辑滚动指标构造 [`unbound_widgets::LogicalScrollBarDesc`]。
    #[must_use]
    pub fn scrollbar_desc(&self) -> unbound_widgets::LogicalScrollBarDesc {
        let mut desc = unbound_widgets::LogicalScrollBarDesc::new(
            self.viewport,
            self.scroll_ratio,
            self.viewport_fraction,
            self.axis,
        )
        .with_min_thumb_px(self.min_thumb_px)
        .with_visibility(self.scrollbar_visibility);
        desc.z = self.z;
        desc.layer = self.layer;
        desc.width = self.scrollbar_style.hit_width.max(1.0);
        desc.idle_thumb_thickness = self.scrollbar_style.idle_thumb_thickness;
        desc.expanded_thumb_thickness = self.scrollbar_style.expanded_thumb_thickness;
        desc.intercept_track_click = self.scrollbar_style.intercept_track_click;
        desc
    }
}

/// 跨线程共享的延迟绑定唤醒器槽位。
///
/// 允许在 [`Application::init`] 阶段提前克隆并缓存 [`AppEventSender`]，
/// 待宿主事件循环就绪后通过 [`AppRuntime::set_waker`] 统一回填或替换底层 [`AppWaker`]。
#[derive(Clone, Default)]
pub(crate) struct SharedAppWaker {
    pub(crate) inner: Arc<RwLock<Option<Arc<dyn AppWaker>>>>,
}

impl SharedAppWaker {
    /// 创建尚未绑定唤醒器的共享槽位。
    fn new() -> Self {
        Self::default()
    }

    /// 写入或替换当前生效的底层唤醒器。
    fn set(&self, waker: Arc<dyn AppWaker>) {
        let mut guard = self.inner.write().unwrap_or_else(PoisonError::into_inner);
        *guard = Some(waker);
    }

    /// 若已绑定唤醒器，则先释放读锁再触发唤醒，避免回调重入持锁。
    fn wake(&self) {
        let waker = self
            .inner
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

/// 跨线程事件投递句柄：供 Tokio 异步运行时、IPC 监听线程或后台作业随时向 UI 线程推送 [`AppEvent`] 并立即唤醒消息循环。
#[derive(Clone)]
pub struct AppEventSender {
    pub(crate) sender: Sender<AppEvent>,
    pub(crate) waker: SharedAppWaker,
}

impl core::fmt::Debug for AppEventSender {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("AppEventSender").finish_non_exhaustive()
    }
}

impl AppEventSender {
    /// 发送任意 [`AppEvent`] 并唤醒窗口事件循环。
    pub fn send(&self, event: AppEvent) -> bool {
        let ok = self.sender.send(event).is_ok();
        if ok {
            self.waker.wake();
        }
        ok
    }

    /// 发送带数字标识与负载字符串的 [`AppEvent::Custom`] 事件。
    pub fn send_custom(&self, id: u64, payload: impl Into<String>) -> bool {
        self.send(AppEvent::Custom {
            id,
            payload: payload.into(),
        })
    }
}

/// 复用 `unbound-platform` 统一的跨平台剪贴板接口与内存实现（消除重复定义）。
pub use unbound_platform::{ClipboardError, ClipboardProvider, MemoryClipboard};

/// 标签页命中目标（同时携带逻辑索引与稳定 `TabItem::id`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TabHitTarget {
    /// 标签页在 `TabsDesc::items` 中的逻辑索引。
    pub index: usize,
    /// 标签页的稳定标识（对应 `TabItem::id`）。
    pub id: u64,
}

/// 标签栏子热区命中解析结果（运行时内部路由使用）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TabSubHit {
    /// 标签页主体（附带该标签当前是否允许关闭）。
    Item {
        target: TabHitTarget,
        closable: bool,
    },
    /// 标签页关闭按钮 `×`。
    Close(TabHitTarget),
    /// 标签栏末尾 `+` 新建按钮。
    Add,
    /// 标签栏末尾 `+ | v` 组合按钮右侧下拉菜单按钮。
    AddDropdown,
    /// 标签栏前后自定义 [`unbound_widgets::TabStripAction::IconButton`] 操作按钮（携带稳定动作 ID）。
    Action(u64),
}

/// 运行时在 `reduce` 期间提供的读写世界视图。
/// 由应用或控件提交、由运行时统一在 `ScrollableArea` 上执行的程序化滚动指令（ADR-0056）。
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ScrollCommand {
    /// 滚动至指定绝对偏移（`immediate = true` 为无动画立即跳转）。
    ScrollTo {
        id: u64,
        offset: Vec2,
        immediate: bool,
    },
    /// 按相对增量滚动。
    ScrollBy {
        id: u64,
        delta: Vec2,
        immediate: bool,
    },
    /// 以最小位移将内容空间内的目标矩形滚入视口。
    ScrollIntoView {
        id: u64,
        target: Rect,
        immediate: bool,
    },
    /// 将指定区域的滚动偏移立即重置为零。
    Reset { id: u64 },
    /// 通知指定持久化滚动区的内容已加载完成，允许延迟票据立即落位。
    MarkContentReady { key: unbound_widgets::PersistKey },
    /// 覆写指定持久化滚动区待恢复票据的目标偏移（用于业务锚点校准）。
    OverridePendingTarget {
        key: unbound_widgets::PersistKey,
        offset: Vec2,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CaptureRequest {
    Grab(u64),
    Release,
}

/// 运行时边缘自动滚动租约（ADR-0061）。
///
/// 由框选、拖拽等需要在指针靠近或越过滚动视口边缘时持续滚屏的交互会话经
/// [`AppContext::set_edge_autoscroll`] 注册；当速度非零且未触及内容边界时，
/// [`AppRuntime::next_wake_in`] 返回 `Some(Duration::from_millis(8))` 防止 `WaitUntil` 休眠，
/// 并在帧推进前先更新目标 `ScrollableArea` 的 [`unbound_widgets::ScrollState`] 单一真源
/// 且派发 [`AppEvent::ScrollChanged`]。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EdgeAutoScrollLease {
    /// 目标 `ScrollableArea` 稳定键（对应运行时 `ScrollState` 单一真源）。
    pub scroll_area_id: u64,
    /// 当前可滚动视口矩形（窗口逻辑坐标系）。
    pub viewport: Rect,
    /// 当前指针位置（窗口逻辑坐标系）。
    pub pointer_viewport: Vec2,
    /// 允许自动滚动的坐标轴掩码（运行时会与目标 `ScrollableArea` 的实际溢出轴求交）。
    pub axes: unbound_widgets::EdgeScrollAxes,
    /// 四向缓入加速曲线参数。
    pub config: unbound_widgets::EdgeAutoScrollConfig,
}

impl EdgeAutoScrollLease {
    /// 使用默认四向缓入曲线配置创建边缘自动滚动租约。
    #[must_use]
    pub fn new(
        scroll_area_id: u64,
        viewport: Rect,
        pointer_viewport: Vec2,
        axes: unbound_widgets::EdgeScrollAxes,
    ) -> Self {
        Self {
            scroll_area_id,
            viewport,
            pointer_viewport,
            axes,
            config: unbound_widgets::EdgeAutoScrollConfig::default(),
        }
    }

    /// 覆写四向边缘自动滚动曲线参数。
    #[must_use]
    pub const fn with_config(mut self, config: unbound_widgets::EdgeAutoScrollConfig) -> Self {
        self.config = config;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MarqueeDragRequest {
    Begin(u64),
    Finish(u64),
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ItemReorderDragRequest {
    Begin { list_id: u64, item_id: u64 },
    Finish { list_id: u64, item_id: u64 },
    Cancel,
}

#[derive(Clone, Debug)]
pub(crate) enum DataDragRequest {
    Begin {
        summary: DragPayloadSummary,
        cursor: Option<Vec2>,
        effect: DropEffect,
    },
    Update {
        summary: Option<DragPayloadSummary>,
        cursor: Option<Vec2>,
        effect: Option<DropEffect>,
    },
    End,
    Cancel,
}

/// `SceneDiff::Identical` 短路跳过 GPU 呈现的判定输入（供单窗、多窗与门面运行器共用）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct PresentShortCircuitInput {
    /// 本帧场景 Diff 是否与上一帧完全一致。
    pub diff_identical: bool,
    /// 首帧是否已经成功提交上屏。
    pub first_frame_presented: bool,
    /// 本帧是否刚重建过 Swapchain 或 Swapchain 仍处于脏态。
    pub swapchain_recreated_or_dirty: bool,
    /// 上一帧是否因丢帧/异常未能上屏。
    pub frame_dropped: bool,
    /// 本帧是否发生辅助缓冲/变换/裁剪/负载/检查器参数变更。
    pub aux_changed: bool,
    /// 本帧是否上传了新的主题 LUT。
    pub theme_changed: bool,
    /// 本帧是否发生了纹理模糊回填。
    pub blur_backfilled: bool,
    /// 本帧是否存在待上传图集、自定义视口、视频表面等 GPU 资源操作。
    pub has_gpu_resource_or_atlas_ops: bool,
    /// 当前是否处于延迟显窗/延迟隐窗或启动画面覆盖态。
    pub has_pending_window_transition_or_splash: bool,
    /// 当前是否存在待执行的 GPU 渲染帧捕获或主帧后 ROI 捕获请求。
    pub has_pending_render_capture: bool,
}

/// 判定本帧是否可以安全短路跳过 `swapchain.acquire_outcome -> render -> present`。
///
/// 仅当 `SceneDiff::Identical` 且无首帧待显、Swapchain 重建、丢帧补绘、辅助数据/主题变更、
/// 纹理模糊回填、GPU 资源/图集上传、延迟显隐/启动画面或渲染帧捕获请求时返回 `true`。
#[must_use]
pub const fn should_short_circuit_identical_present(input: PresentShortCircuitInput) -> bool {
    input.diff_identical
        && input.first_frame_presented
        && !input.swapchain_recreated_or_dirty
        && !input.frame_dropped
        && !input.aux_changed
        && !input.theme_changed
        && !input.blur_backfilled
        && !input.has_gpu_resource_or_atlas_ops
        && !input.has_pending_window_transition_or_splash
        && !input.has_pending_render_capture
}

/// 根据单次 `pointer_move()` 产出的脏标决定是否自动升级至主动交互加速窗口。
///
/// - `dirty != DirtyFlags::NONE`：无按键悬停移动实际引发命中目标、悬停态、光标或悬停光效变化，
///   自动调用 `FramePacer::note_interaction(now)` 刷新低延迟交互短尾窗口并标记待渲染帧；
/// - `dirty == DirtyFlags::NONE`：鼠标在无交互空白区空晃零脏标，仅调用 `FramePacer::note_activity(now)`
///   维持节流活跃态，不标脏、不重绘、不开启交互加速窗口。
pub fn apply_pointer_move_frame_pacing(
    pacer: &mut unbound_platform::FramePacer,
    dirty: DirtyFlags,
    now: Instant,
) -> bool {
    if dirty != DirtyFlags::NONE {
        pacer.note_interaction(now);
        true
    } else {
        pacer.note_activity(now);
        false
    }
}

#[inline]
pub(crate) const fn default_frame_pacing_telemetry() -> unbound_platform::FramePacingTelemetry {
    unbound_platform::FramePacingTelemetry {
        display_refresh_hz: unbound_platform::DEFAULT_DISPLAY_REFRESH_HZ,
        effective_cap_hz: Some(unbound_platform::DEFAULT_DISPLAY_REFRESH_HZ),
        throttle_state: unbound_platform::RenderThrottleState::Active,
        present_sync_mode: unbound_gpu::PresentSyncMode::Auto,
        actual_present_mode: None,
        interactive_boost_active: false,
        measured_present_fps: 0.0,
        gpu_frame_ms: None,
        gpu_blur_pass_ms: None,
        gpu_timestamp_supported: false,
        gpu_sample_seq: 0,
        cpu_frame_ms: 0.0,
    }
}

#[derive(Clone)]
