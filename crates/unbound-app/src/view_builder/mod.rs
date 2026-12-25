//! 声明式视图构建器（`ViewBuilder`）核心构树原语与域能力句柄入口。

mod assets;
mod focus;
mod form;
pub mod key_scope;
mod motion;
mod overlay;
mod scroll;
mod tooltip;
mod widgets;

use crate::AnimationDemandTracker;
use crate::AppContext;
use crate::AppEventSender;
use crate::BlurPrimitiveTarget;
use crate::ErasedUiWidget;
use crate::TitleBarBinding;
use crate::VirtualViewportConfig;
use crate::apply_global_font_scale_to_widget;
use crate::apply_settings_trailing_slot_width;
use crate::assets::AssetHub;
use crate::assets::ExternalTextureHandle;
use crate::assets::TextureBlurRequest;
use crate::canvas_camera::CanvasCamera2D;
use crate::combine_widget_zoom;
use crate::compute_alert_measure_fingerprint;
use crate::compute_text_measure_fingerprint;
use crate::compute_title_bar_safe_insets;
use crate::compute_zoom_measure_fingerprint;
use crate::dialogs;
use crate::form::FormBindingStore;
use crate::i18n::I18nBundle;
use crate::i18n::LayoutDirection;
use crate::i18n::Locale;
use crate::key_scope::KeyScope;
use crate::layout_pending;
use crate::layout_transition::LayoutTransitionConfig;
use crate::layout_transition::OverlayFlipOptions;
use crate::memo::ViewMemoCache;
use crate::overlay_manager::OverlayManager;
use crate::presence::TransitionScopeContext;
use crate::push_resolved_widget_output;
use crate::resizable_popup::PopupResizeSession;
use crate::scheduler::TimerQueue;
use crate::scheduler::TimerToken;
use crate::state_store::WidgetStateStore;
use crate::text_copy_fallback;
use crate::video::{VideoSurfaceDesc, VideoSurfaceHandle};
use crate::window_content_overlay::WindowContentOverlayState;
use rustc_hash::FxHashMap;
use rustc_hash::FxHashSet;
use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use unbound_a11y::SemanticIntent;
use unbound_a11y::SemanticRegion;
use unbound_abi::Dim;
use unbound_abi::Edges;
use unbound_abi::NodeFlags;
use unbound_abi::RawNodeDesc;
use unbound_gpu::atlas::AtlasUpload;
use unbound_gpu::data::BlendMode;
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_gpu::data::PrimFlags;
use unbound_gpu::data::PrimType;
use unbound_gpu::data::SubElement;
use unbound_input::CursorKind;
use unbound_input::FocusManager;
use unbound_input::PointerTargetContext;
use unbound_input::{FocusScope, ScopeId};
use unbound_math::Rect;
use unbound_math::Vec2;
use unbound_text::TextStyle;
use unbound_theme::ThemeKind;
use unbound_widgets::CanvasTileDraw;
use unbound_widgets::ControlState;
use unbound_widgets::Draw2dCommand;
use unbound_widgets::SceneCollector;
use unbound_widgets::WidgetOutput;
use unbound_widgets::alert::AlertDesc;
use unbound_widgets::badge::BadgeDesc;
use unbound_widgets::button::ButtonDesc;
use unbound_widgets::checkbox::CheckboxDesc;
use unbound_widgets::divider::DividerDesc;
use unbound_widgets::progress::ProgressDesc;
use unbound_widgets::progress::ProgressState;
use unbound_widgets::slider::SliderDesc;
use unbound_widgets::switch::SwitchDesc;
use unbound_workspace::ActiveDragKind;
use unbound_workspace::GlobalDragState;
use unbound_world::NodeDebugMeta;
use unbound_world::NodeId;
use unbound_world::UiWorld;

/// `view` 构建场景期间可用的不可变上下文。
#[derive(Copy, Clone, Debug)]
pub struct ViewContext {
    /// 视口尺寸。
    pub viewport: Vec2,
    /// 当前激活主题。
    pub theme: ThemeKind,
    /// 全局动效治理策略（与 [`AppContext::motion_policy`] 同步）。
    pub motion_policy: unbound_anim::MotionPolicy,
    /// 全局加载占位防闪烁策略（与 [`AppContext::loading_feedback_policy`] 同步）。
    pub loading_feedback_policy: unbound_theme::LoadingFeedbackPolicy,
    /// 框架级主题过渡配置（与 [`AppContext::theme_transition`] 同步）。
    pub theme_transition: unbound_theme::ThemeTransitionConfig,
    /// 当前进行中的前景主题过渡剩余时长（秒），供自绘后景叠化继承。
    pub theme_transition_remaining_secs: f32,
    /// 指针下方的最顶层直接命中节点。
    pub hovered: Option<u64>,
    /// 因声明式祖先悬停冒泡而同步进入悬停态的同层祖先节点槽位（有效前缀长度为 `hovered_ancestors_len`）。
    pub hovered_ancestors: [u64; 8],
    /// `hovered_ancestors` 中的有效条目数。
    pub hovered_ancestors_len: u8,
    /// 当前按下的节点。
    pub pressed: Option<u64>,
    /// 因声明式祖先交互冒泡而同步进入按下态的同层祖先节点槽位（有效前缀长度为 `pressed_ancestors_len`）。
    pub pressed_ancestors: [u64; 8],
    /// `pressed_ancestors` 中的有效条目数。
    pub pressed_ancestors_len: u8,
    /// 当前聚焦的节点。
    pub focused: Option<u64>,
    /// 是否应绘制焦点环。
    pub focus_visible: bool,
    /// host 是否请求了完整重建。
    ///
    /// 由 [`AppRuntime::invalidate`] 设置：通常在无变更时跳过重建的应用
    /// 必须遵守此标志并执行重建。
    pub force: bool,
    /// 窗口当前是否处于最大化状态（决定标题栏最大化/还原按钮图标）。
    pub window_maximized: bool,
    /// 窗口当前是否处于激活聚焦状态（决定标题栏失焦降对比度视觉）。
    pub window_focused: bool,
    /// Whether the current window is pinned above other windows.
    pub window_always_on_top: bool,
    /// 窗口当前是否处于系统级真全屏状态。
    pub window_fullscreen: bool,
    /// 当前原生窗口的系统后景材质是否实际激活（与 [`AppContext::backdrop_active`] 同步）。
    pub backdrop_active: bool,
    /// 当前生效的主标题栏逻辑高度（与 [`AppContext::active_title_bar_height`] 同步）。
    pub active_title_bar_height: f32,
    /// 当前生效的主标题栏窗口控制按钮组逻辑宽度（与 [`AppContext::active_caption_buttons_width`] 同步）。
    pub active_caption_buttons_width: f32,
    /// 当前激活的标准语言区域。
    pub locale: Locale,
    /// 当前激活区域的阅读布局方向（LTR / RTL）。
    pub direction: LayoutDirection,
    /// 当前生效日期时间格式指纹（ADR-0130，参与 [`MemoContextStamp`] 自动缓存失效）。
    pub date_time_format_fingerprint: u64,
    /// 当前操作系统 DPI 缩放比例。
    pub os_scale: f32,
    /// 自运行时启动以来累计流逝时间（秒），与 [`AppContext::time`] 同步。
    pub elapsed_secs: f64,
    /// 当前全局 UI 缩放比例（`0.75..=2.0`）。
    pub ui_scale: f32,
    /// 当前生效的物理/逻辑总缩放比例（`os_scale * ui_scale`）。
    pub effective_scale: f32,
    /// 缩放 OSD 悬浮提示剩余可见时间（秒）。
    pub scale_osd_remaining: f32,
    /// 当前生效的全局文字字号缩放因子（`0.75..=2.0`）。
    pub font_scale: f32,
    /// 窗口级统一骨架扫光相位 `[0.0, 1.0)`（同屏所有骨架块严格同相）。
    pub shimmer_phase: f32,
    /// 窗口级统一加载环旋转相位 `[0.0, 1.0)`（同屏所有加载环严格同相）。
    pub spinner_phase: f32,
    /// 当前活跃的全局拖拽会话类别（轻量 `Copy` 投影；完整只读载荷摘要经 `ViewBuilder::global_drag_state` 读取）。
    pub active_drag_kind: ActiveDragKind,
    /// 全局拖拽状态单调递增世代号（参与 [`MemoContextStamp`] 自动缓存失效，确保起拖首帧即刻刷新）。
    pub drag_generation: u64,
}

impl ViewContext {
    /// 返回归一化后的全局文字字号缩放因子（非有限值回退 `1.0`，钳制到 `0.75..=2.0`）。
    #[must_use]
    pub fn font_scale(&self) -> f32 {
        if self.font_scale.is_finite() {
            self.font_scale.clamp(0.75, 2.0)
        } else {
            1.0
        }
    }

    /// 将控件局部 `zoom` 与当前全局 `font_scale` 按乘积叠加并应用安全钳制。
    #[must_use]
    pub fn effective_widget_zoom(&self, local_zoom: f32) -> f32 {
        combine_widget_zoom(local_zoom, self.font_scale())
    }

    /// Returns whether the current window is pinned above other windows.
    #[must_use]
    pub const fn is_always_on_top(&self) -> bool {
        self.window_always_on_top
    }

    /// 返回当前生效的主标题栏逻辑高度（未注册标题栏时返回 `0.0`）。
    #[must_use]
    pub const fn title_bar_height(&self) -> f32 {
        self.active_title_bar_height
    }

    /// 返回当前生效的主标题栏窗口控制按钮组逻辑宽度（无自定义标题栏或无可见三键时返回 `0.0`）。
    #[must_use]
    pub const fn caption_buttons_width(&self) -> f32 {
        self.active_caption_buttons_width
    }

    /// 返回当前主标题栏与系统三键的安全区内边距（自动感知 [`Self::direction`]）。
    #[must_use]
    pub fn title_bar_safe_insets(&self) -> Edges {
        compute_title_bar_safe_insets(
            self.active_title_bar_height,
            self.active_caption_buttons_width,
            self.direction,
        )
    }

    /// 返回因声明式祖先悬停冒泡而同步进入悬停态的同层祖先节点切片。
    #[must_use]
    pub fn hovered_ancestors(&self) -> &[u64] {
        let len = usize::from(self.hovered_ancestors_len).min(self.hovered_ancestors.len());
        &self.hovered_ancestors[..len]
    }

    /// 判断 `key` 当前是否处于悬停态（直接命中或通过同层祖先悬停冒泡点亮）。
    #[must_use]
    pub fn is_hovered(&self, key: u64) -> bool {
        self.hovered == Some(key) || self.hovered_ancestors().contains(&key)
    }

    /// 返回因声明式祖先交互冒泡而同步进入按下态的同层祖先节点切片。
    #[must_use]
    pub fn pressed_ancestors(&self) -> &[u64] {
        let len = usize::from(self.pressed_ancestors_len).min(self.pressed_ancestors.len());
        &self.pressed_ancestors[..len]
    }

    /// 判断 `key` 当前是否处于按下态（直接命中或通过同层祖先交互冒泡点亮，尊重 `STOP_POINTER_BUBBLE`）。
    #[must_use]
    pub fn is_pressed(&self, key: u64) -> bool {
        self.pressed == Some(key) || self.pressed_ancestors().contains(&key)
    }

    /// 基于悬停 / 按下 / 聚焦解析出的键控控件状态。
    #[must_use]
    pub fn control_state(&self, key: u64, disabled: bool, selected: bool) -> ControlState {
        let phase = if disabled {
            unbound_widgets::PointerPhase::Idle
        } else if self.pressed == Some(key) {
            unbound_widgets::PointerPhase::Pressed
        } else if self.is_hovered(key) {
            unbound_widgets::PointerPhase::Hovered
        } else {
            unbound_widgets::PointerPhase::Idle
        };
        let focused = self.focused == Some(key);
        ControlState {
            phase,
            focused,
            focus_visible: focused && self.focus_visible,
            disabled,
            selected,
        }
    }
}

/// 虚拟树形视图单行渲染快照。
#[derive(Clone, Debug)]
pub struct TreeViewRowSnapshot {
    /// 扁平化树行元数据。
    pub(crate) row: unbound_world::TreeRow,
    /// 该行在内容空间中的顺序索引。
    pub(crate) item: usize,
    /// 该行在内容空间中的精确纵向起始偏移（已计入上方 `14px` 独立分区分隔行）。
    pub(crate) y_offset: f32,
    /// 是否处于选中态。
    pub(crate) selected: bool,
    /// 是否处于右键上下文目标保活高亮态。
    pub(crate) context_target: bool,
    /// 行前置图标槽配置。
    pub(crate) icon: unbound_widgets::TreeRowIcon,
    /// 可选节点显示标签（未设置时发射阶段回退 `Node <id>`）。
    pub(crate) label: Option<String>,
    /// 是否在该行顶部上方绘制水平分区分隔线。
    pub(crate) divider_before: bool,
    /// 节点级扩展展示选项（右侧尾缀图标与展开箭头显隐覆盖）。
    pub(crate) options: unbound_widgets::TreeRowOptions,
    /// 可选内容空间纵向裁剪区间 `(min_y, max_y)`（子树展开过渡期生效）。
    pub(crate) clip_content_y_range: Option<(f32, f32)>,
}

/// 虚拟树形视图折叠过渡期的快照行渲染数据。
#[derive(Clone, Debug)]
pub struct TreeViewCollapsingRowSnapshot {
    /// 快照内的行元数据。
    pub(crate) row: unbound_world::TreeRow,
    /// 该行在内容空间中的纵向起始偏移。
    pub(crate) y_offset: f32,
    /// 内容空间下的裁剪纵向区间 `(min_y, max_y)`。
    pub(crate) clip_content_y_range: (f32, f32),
    /// 行前置图标槽配置。
    pub(crate) icon: unbound_widgets::TreeRowIcon,
    /// 可选节点显示标签。
    pub(crate) label: Option<String>,
    /// 节点级扩展展示选项。
    pub(crate) options: unbound_widgets::TreeRowOptions,
}

/// 虚拟树形视图慢加载节点注入的单行等高骨架渲染快照。
#[derive(Clone, Copy, Debug)]
pub struct TreeViewSkeletonRowSnapshot {
    /// 所属慢加载父节点出现键。
    pub(crate) parent_id: u64,
    /// 骨架行序号（`0..3`）。
    pub(crate) index: usize,
    /// 骨架行缩进深度（`parent.depth + 1`）。
    pub(crate) depth: u16,
    /// 该骨架行在内容空间中的纵向起始偏移。
    pub(crate) y_offset: f32,
    /// 标签占位块宽度占比（`0.62 / 0.46 / 0.54`）。
    pub(crate) width_ratio: f32,
    /// 骨架行不透明度（`Visible` 为 `1.0`，`Revealing` 交叉淡变期间 `1.0 -> 0.0`）。
    pub(crate) opacity: f32,
    /// 内部骨架扫光动画状态快照。
    pub(crate) skeleton_state: unbound_widgets::SkeletonState,
}

/// 树形视图滚轮同步水位记录。
///
/// 跟踪上次与运行时 [`unbound_widgets::ScrollState`] 对齐的纵向偏移，
/// 仅在滚轮/滚动条相对上次同步发生增量变化时才同步到 [`unbound_widgets::TreeViewState`]，
/// 防止每帧用旧滚轮值覆盖调用方通过 `scroll_by` / `scroll_to_row` 设置的程序化滚动。
#[derive(Clone, Debug, Default)]
pub(crate) struct TreeViewScrollSync {
    /// 上次同步完成时 `ScrollState.offset().x` 的快照值。
    pub(crate) last_wheel_x: f32,
    /// 上次同步完成时 `ScrollState.offset().y` 的快照值。
    pub(crate) last_wheel_y: f32,
    /// 上一帧树形视图可见行中标签被截断（省略或视口裁剪）的行键集合。
    pub(crate) truncated_row_labels: FxHashSet<u64>,
}

/// 单滚动宿主虚拟化 DAG 泳道表格的滚轮同步水位。
///
/// 仅在滚轮/滚动条相对上次同步发生增量变化时才同步到 [`unbound_widgets::DagTableState`]，
/// 防止每帧用旧滚轮值覆盖调用方通过 `scroll_by_f64` / `jump_to_offset_f64` 设置的程序化滚动。
#[derive(Clone, Debug, Default)]
pub(crate) struct DagTableScrollSync {
    /// 上次同步完成时 `ScrollState.offset().y` 的快照值。
    pub(crate) last_wheel_y: f32,
}

/// 声明式视图放置在布局树中的控件。
///
/// 控件在第二遍发射，待布局引擎解析出其矩形后再绘制；
/// 控件本身从不猜测自身几何。
/// 双纹理视觉对比管线的统一副源句柄（ADR-0144）。
///
/// 同时覆盖外部静态/HDR 纹理（[`ExternalTextureHandle`]）与托管视频表面
/// （[`VideoSurfaceHandle`]），在场景发射阶段统一解析为 Bindless `second_texture_slot`。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum CompareSecondarySource {
    /// 外部托管纹理（含 SDR/RGBA8/线性浮点/HDR 纹理）。
    ExternalTexture(ExternalTextureHandle),
    /// 托管实时视频表面（按当前可见帧自动解析活跃 GPU 槽位）。
    VideoSurface(VideoSurfaceHandle),
}

/// 挂载在 [`ExternalTextureDesc`] 与 [`VideoSurfaceDesc`] 上的双纹理对比绑定配置（ADR-0144）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct CompareDiffBinding {
    /// 对比副源（外部纹理或视频表面）。
    pub secondary: CompareSecondarySource,
    /// 双纹理对比与像素差值高层参数。
    pub params: unbound_gpu::CompareDiffParams,
}

impl CompareDiffBinding {
    /// 使用指定副源与对比参数构造双纹理对比绑定。
    #[must_use]
    pub const fn new(
        secondary: CompareSecondarySource,
        params: unbound_gpu::CompareDiffParams,
    ) -> Self {
        Self { secondary, params }
    }
}

/// Descriptor for an externally-managed RGBA8 texture image widget supporting
/// normalized `sample_uv`, pixel-space `crop_rect`, and 2D rotation/flip transforms.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExternalTextureDesc {
    /// Handle to the externally-managed texture.
    pub handle: ExternalTextureHandle,
    /// Target layout size in logical pixels.
    pub size: Vec2,
    /// Object fit mode inside the layout box.
    pub fit: unbound_widgets::ObjectFit,
    /// Optional explicit normalized sampling UV rectangle in `[0, 1]`.
    pub sample_uv: Option<Rect>,
    /// 当 `sample_uv` 超出 `[0, 1]` 时是否保留原始 UV 并开启 GPU 透明边界采样（默认 `false`）。
    pub transparent_border_uv: bool,
    /// Optional local crop rectangle in source texture pixel coordinates.
    pub crop_rect: Option<Rect>,
    /// Clockwise 2D rotation angle in radians around the image center.
    pub rotation: f32,
    /// Whether to mirror horizontally around the image center.
    pub flip_x: bool,
    /// Whether to mirror vertically around the image center.
    pub flip_y: bool,
    /// Corner radii `[top-left, top-right, bottom-right, bottom-left]`.
    pub radius: [f32; 4],
    /// Border stroke width in logical pixels (`0.0` disables border).
    pub border_width: f32,
    /// Border color token.
    pub border_color: unbound_theme::Token,
    /// Optional tint color token (`Token::NONE` preserves texture colors).
    pub tint: unbound_theme::Token,
    /// Local draw order offset.
    pub z: u16,
    /// RGBA 通道隔离掩码（默认 [`ImageChannelMask::Rgba`]）。
    pub channel_mask: unbound_gpu::ImageChannelMask,
    /// 是否启用源纹理 Alpha 混合；为 `false` 时以不透明方式预览（默认 `true`）。
    pub enable_alpha: bool,
    /// 图像是否接受指针点击。
    pub interactive: bool,
    /// 外部纹理采样过滤模式（默认线性过滤）。
    pub filter: unbound_gpu::ExternalTextureFilter,
    /// 外部纹理 UV 寻址模式（默认边缘钳制，可切换 `Repeat` 零缝隙平铺）。
    pub address_mode: unbound_gpu::TextureAddressMode,
    /// 外部纹理无限平铺模式（默认不平铺）。
    pub tiling_mode: unbound_widgets::TilingMode,
    /// 可选显式平铺裁剪视口（为 `None` 时默认使用当前控件布局矩形）。
    pub tiling_viewport: Option<Rect>,
    /// 可选亚像素浮点基准瓦片矩形（相对父容器原点，仅平铺路径生效，避免布局整数像素取整导致的缩放晶格跳变）。
    pub tile_rect: Option<Rect>,
    /// 图元不透明度（范围 `0.0..=1.0`，默认 `1.0`）。
    pub opacity: f32,
    /// 零拷贝 GPU 高斯模糊与暗化层参数（默认 `TextureBlurParams::NONE` 直通）。
    pub blur: unbound_gpu::TextureBlurParams,
    /// 可选 64B 扩展 HDR 检视参数（曝光、色调映射、通道隔离、法线重建与异常诊断，默认 `None`）。
    pub hdr_inspector: Option<unbound_gpu::HdrInspectorParams>,
    /// 可选 64B GPU 双纹理对比差值绑定（ADR-0144，默认 `None`）。
    pub compare_diff: Option<CompareDiffBinding>,
    /// 是否禁用边缘抗锯齿（置位 `PrimFlags::NO_AA`），用于紧贴无缝拼接图元避免背景渗漏。
    pub no_aa: bool,
}

impl ExternalTextureDesc {
    /// 以默认 UV、零旋转、无翻转构造外部纹理描述符。
    #[must_use]
    pub const fn new(
        handle: ExternalTextureHandle,
        size: Vec2,
        fit: unbound_widgets::ObjectFit,
    ) -> Self {
        Self {
            handle,
            size,
            fit,
            sample_uv: None,
            transparent_border_uv: false,
            crop_rect: None,
            rotation: 0.0,
            flip_x: false,
            flip_y: false,
            radius: [4.0; 4],
            border_width: 0.0,
            border_color: unbound_theme::Token::NONE,
            tint: unbound_theme::Token::NONE,
            z: 690,
            channel_mask: unbound_gpu::ImageChannelMask::Rgba,
            enable_alpha: true,
            interactive: false,
            filter: unbound_gpu::ExternalTextureFilter::Linear,
            address_mode: unbound_gpu::TextureAddressMode::ClampToEdge,
            tiling_mode: unbound_widgets::TilingMode::None,
            tiling_viewport: None,
            tile_rect: None,
            opacity: 1.0,
            blur: unbound_gpu::TextureBlurParams::NONE,
            hdr_inspector: None,
            compare_diff: None,
            no_aa: false,
        }
    }

    /// 构造显式零圆角直角铺满的外部纹理描述符（`radius = [0.0; 4]`）。
    #[must_use]
    pub const fn sharp(
        handle: ExternalTextureHandle,
        size: Vec2,
        fit: unbound_widgets::ObjectFit,
    ) -> Self {
        Self::new(handle, size, fit).with_radius(0.0)
    }

    /// Set an explicit normalized sampling UV sub-rectangle.
    #[must_use]
    pub const fn with_sample_uv(mut self, uv: Rect) -> Self {
        self.sample_uv = Some(uv);
        self
    }

    /// 设置 `sample_uv` 越界时是否启用 GPU 透明边界采样（避免 `zoom < 1.0` 边缘涂抹）。
    #[must_use]
    pub const fn with_transparent_border_uv(mut self, enabled: bool) -> Self {
        self.transparent_border_uv = enabled;
        self
    }

    /// Set a local crop rectangle in texture pixel coordinates.
    #[must_use]
    pub const fn with_crop_rect(mut self, crop: Rect) -> Self {
        self.crop_rect = Some(crop);
        self
    }

    /// Set clockwise 2D rotation angle in radians around the image center.
    #[must_use]
    pub fn with_rotation(mut self, radians: f32) -> Self {
        self.rotation = if radians.is_finite() { radians } else { 0.0 };
        self
    }

    /// Set horizontal mirror flag.
    #[must_use]
    pub const fn with_flip_x(mut self, flip: bool) -> Self {
        self.flip_x = flip;
        self
    }

    /// Set vertical mirror flag.
    #[must_use]
    pub const fn with_flip_y(mut self, flip: bool) -> Self {
        self.flip_y = flip;
        self
    }

    /// Set horizontal and vertical mirror flags.
    #[must_use]
    pub const fn with_flip(mut self, flip_x: bool, flip_y: bool) -> Self {
        self.flip_x = flip_x;
        self.flip_y = flip_y;
        self
    }

    /// Set uniform corner radius.
    #[must_use]
    pub const fn with_radius(mut self, radius: f32) -> Self {
        self.radius = [radius; 4];
        self
    }

    /// Set per-corner radii `[top-left, top-right, bottom-right, bottom-left]`.
    #[must_use]
    pub const fn with_radii(mut self, radii: [f32; 4]) -> Self {
        self.radius = radii;
        self
    }

    /// Set border width and color token.
    #[must_use]
    pub const fn with_border(mut self, width: f32, color: unbound_theme::Token) -> Self {
        self.border_width = width;
        self.border_color = color;
        self
    }

    /// Set tint color token.
    #[must_use]
    pub const fn with_tint(mut self, tint: unbound_theme::Token) -> Self {
        self.tint = tint;
        self
    }

    /// Set local draw order offset.
    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    /// 设置 RGBA 通道隔离掩码。
    #[must_use]
    pub const fn with_channel_mask(mut self, mask: unbound_gpu::ImageChannelMask) -> Self {
        self.channel_mask = mask;
        self
    }

    /// 设置 RGBA 通道隔离掩码（无前缀别名）。
    #[must_use]
    pub const fn channel_mask(self, mask: unbound_gpu::ImageChannelMask) -> Self {
        self.with_channel_mask(mask)
    }

    /// 设置是否启用源纹理 Alpha 混合。
    #[must_use]
    pub const fn with_enable_alpha(mut self, enable: bool) -> Self {
        self.enable_alpha = enable;
        self
    }

    /// 设置是否启用源纹理 Alpha 混合（无前缀别名）。
    #[must_use]
    pub const fn enable_alpha(self, enable: bool) -> Self {
        self.with_enable_alpha(enable)
    }

    /// 设置图像是否接受指针点击。
    #[must_use]
    pub const fn with_interactive(mut self, interactive: bool) -> Self {
        self.interactive = interactive;
        self
    }

    /// 将四角圆角半径显式清零，以直角铺满目标区域。
    #[must_use]
    pub const fn with_sharp_corners(self) -> Self {
        self.with_radius(0.0)
    }

    /// 设置外部纹理采样过滤模式。
    #[must_use]
    pub const fn with_filter(mut self, filter: unbound_gpu::ExternalTextureFilter) -> Self {
        self.filter = filter;
        self
    }

    /// 设置外部纹理 UV 寻址模式（`ClampToEdge` 或 `Repeat`）。
    #[must_use]
    pub const fn with_address_mode(mut self, mode: unbound_gpu::TextureAddressMode) -> Self {
        self.address_mode = mode;
        self
    }

    /// 设置外部纹理无限平铺模式。
    #[must_use]
    pub const fn with_tiling_mode(mut self, mode: unbound_widgets::TilingMode) -> Self {
        self.tiling_mode = mode;
        self
    }

    /// 设置外部纹理平铺裁剪视口（不设置时默认取控件自身布局矩形）。
    #[must_use]
    pub const fn with_tiling_viewport(mut self, viewport: Rect) -> Self {
        self.tiling_viewport = Some(viewport);
        self
    }

    /// 设置外部纹理平铺的亚像素浮点基准瓦片矩形（相对父容器原点）。
    ///
    /// 指定后 `emit_tiled_image` 直接使用未取整的浮点坐标与尺寸发射瓦片，
    /// 布局节点仅提供父容器裁剪边界，消除连续缩放时的晶格取整跳变。
    #[must_use]
    pub const fn with_tile_rect(mut self, tile_rect: Rect) -> Self {
        self.tile_rect = Some(tile_rect);
        self
    }

    /// 设置外部纹理图元不透明度（范围 `0.0..=1.0`）。
    #[must_use]
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self
    }

    /// 设置外部纹理图元不透明度（无前缀别名）。
    #[must_use]
    pub fn opacity(self, opacity: f32) -> Self {
        self.with_opacity(opacity)
    }

    /// 设置零拷贝 GPU 高斯模糊与暗化层参数。
    #[must_use]
    pub const fn with_blur(mut self, blur: unbound_gpu::TextureBlurParams) -> Self {
        self.blur = blur;
        self
    }

    /// 设置 64B 扩展 HDR 检视参数。
    #[must_use]
    pub const fn with_hdr_inspector(mut self, params: unbound_gpu::HdrInspectorParams) -> Self {
        self.hdr_inspector = Some(params);
        self
    }

    /// 设置可选 64B 扩展 HDR 检视参数（传入 `None` 关闭扩展检视）。
    #[must_use]
    pub const fn hdr_inspector(mut self, params: Option<unbound_gpu::HdrInspectorParams>) -> Self {
        self.hdr_inspector = params;
        self
    }

    /// 设置是否禁用边缘抗锯齿（置位 `PrimFlags::NO_AA`），用于紧贴无缝拼接图元避免背景渗漏。
    #[must_use]
    pub const fn with_no_aa(mut self, no_aa: bool) -> Self {
        self.no_aa = no_aa;
        self
    }

    /// 绑定 64B GPU 双纹理对比副源与参数（ADR-0144）。
    #[must_use]
    pub const fn with_compare_diff(
        mut self,
        secondary: CompareSecondarySource,
        params: unbound_gpu::CompareDiffParams,
    ) -> Self {
        self.compare_diff = Some(CompareDiffBinding { secondary, params });
        self
    }

    /// 设置可选 64B GPU 双纹理对比绑定（传入 `None` 关闭对比通道）。
    #[must_use]
    pub const fn compare_diff(mut self, binding: Option<CompareDiffBinding>) -> Self {
        self.compare_diff = binding;
        self
    }

    /// 仅设置 GPU 高斯模糊半径（`<= 0.0` 时零拷贝直通原纹理）。
    #[must_use]
    pub const fn with_blur_radius(mut self, radius: f32) -> Self {
        self.blur.radius = radius;
        self
    }

    /// 设置模糊结果之上的暗化层不透明度与 RGBA8 颜色。
    #[must_use]
    pub const fn with_blur_darken(mut self, alpha: f32, color: [u8; 4]) -> Self {
        self.blur.darken_alpha = alpha;
        self.blur.darken_color = color;
        self
    }
}

/// Convert a finite non-identity `RawNodeDesc::transform` array into an `Affine2`.
/// 当纹理或视频表面配置了可见暗化层时，构造与之贴合的直通 RGBA8 暗化遮罩图元。
/// 将外部纹理可选的局部平铺视口（相对父容器原点）转换为窗口绝对坐标系。
pub(crate) fn resolve_tiling_viewport(
    world: &UiWorld,
    node: NodeId,
    draw_rect: Rect,
    tiling_viewport: Option<Rect>,
) -> Rect {
    let Some(local_vp) = tiling_viewport else {
        return draw_rect;
    };
    let container_origin = world
        .get(node)
        .and_then(|data| {
            if data.parent == node {
                None
            } else {
                world
                    .get(data.parent)
                    .map(|parent| parent.world_rect.origin)
            }
        })
        .unwrap_or(Vec2::ZERO);
    local_vp.translate(container_origin)
}

/// 记录或合并本帧对指定全幅源纹理槽位的零拷贝 GPU 高斯模糊请求。
pub(crate) fn record_texture_blur_request(
    requests: &mut Vec<TextureBlurRequest>,
    source_slot: u32,
    width: u32,
    height: u32,
    source_generation: u64,
    params: unbound_gpu::TextureBlurParams,
) {
    record_texture_region_blur_request(
        requests,
        source_slot,
        unbound_gpu::TextureBlurSourceKey::FULL_UV_RECT,
        (width, height),
        None,
        source_generation,
        params,
    );
}

/// 记录或合并本帧对指定源纹理槽位及图集子区域的零拷贝 GPU 高斯模糊请求。
#[allow(clippy::too_many_arguments)]
/// `WidgetSpec::Image` 启用模糊/暗化时的预解析结果。
pub(crate) struct ImageBlurEmissionPlan {
    pub(crate) has_resolved_image: bool,
    pub(crate) darken_bounds: Rect,
    pub(crate) pre_resolved_slot: Option<u32>,
    pub(crate) pending_key: Option<unbound_gpu::TextureBlurSourceKey>,
    pub(crate) full_uv: ([f32; 2], [f32; 2]),
}

#[inline(never)]
pub(crate) fn prepare_image_blur_emission(
    desc: &unbound_widgets::ImageDesc,
    asset_hub: &AssetHub,
    texture_blurs: &mut Vec<TextureBlurRequest>,
) -> ImageBlurEmissionPlan {
    let resolved_image = if !desc.blur.is_passthrough() || desc.blur.has_darken() {
        match desc.source {
            unbound_widgets::ImageSource::AtlasLayer {
                layer,
                natural_size,
            } => Some(unbound_widgets::ResolvedImage {
                layer,
                uv: Rect::new(0.0, 0.0, 1.0, 1.0),
                size: natural_size,
                rotate_ccw90: desc.pre_rotated_cw90,
            }),
            unbound_widgets::ImageSource::Asset(id) => {
                unbound_widgets::ImageAssetResolver::resolve(asset_hub, id)
            }
        }
    } else {
        None
    };

    let mut plan = ImageBlurEmissionPlan {
        has_resolved_image: resolved_image.is_some(),
        darken_bounds: desc.rect,
        pre_resolved_slot: None,
        pending_key: None,
        full_uv: ([0.0, 0.0], [1.0, 1.0]),
    };

    if let Some(image) = resolved_image {
        let rotate_ccw90 = image.rotate_ccw90 || desc.pre_rotated_cw90;
        let fit = unbound_widgets::fit_image(desc.rect, image.size, desc.fit);
        plan.darken_bounds = fit.rect;
        if !desc.blur.is_passthrough() {
            let source_uv_rect = [
                image.uv.origin.x,
                image.uv.origin.y,
                image.uv.size.x,
                image.uv.size.y,
            ];
            let blur_key = unbound_gpu::TextureBlurSourceKey::sub_rect_with_radius(
                image.layer,
                source_uv_rect,
                desc.blur.radius,
            );
            // 预旋转存储时图集内像素宽高与逻辑宽高互换，按存储尺寸规划模糊分辨率以保持长宽比。
            let (stored_w, stored_h) = if rotate_ccw90 {
                (
                    image.size.y.round().max(1.0) as u32,
                    image.size.x.round().max(1.0) as u32,
                )
            } else {
                (
                    image.size.x.round().max(1.0) as u32,
                    image.size.y.round().max(1.0) as u32,
                )
            };
            let generation = asset_hub.source_slot_generation(image.layer);
            let logical_size = (!blur_key.is_full()).then_some((stored_w, stored_h));
            record_texture_region_blur_request(
                texture_blurs,
                image.layer,
                source_uv_rect,
                (stored_w, stored_h),
                logical_size,
                generation,
                desc.blur,
            );
            let sample = desc
                .sample_uv
                .map_or(fit.uv, unbound_widgets::image::clamp_unit_uv);
            let mapped_sample = if rotate_ccw90 {
                Rect::new(
                    1.0 - sample.max().y,
                    sample.origin.x,
                    sample.height(),
                    sample.width(),
                )
            } else {
                sample
            };
            let (uv_flip_u, uv_flip_v) = if rotate_ccw90 {
                (desc.flip_y, desc.flip_x)
            } else {
                (desc.flip_x, desc.flip_y)
            };
            let (u0, u1) = if uv_flip_u {
                (mapped_sample.max().x, mapped_sample.origin.x)
            } else {
                (mapped_sample.origin.x, mapped_sample.max().x)
            };
            let (v0, v1) = if uv_flip_v {
                (mapped_sample.max().y, mapped_sample.origin.y)
            } else {
                (mapped_sample.origin.y, mapped_sample.max().y)
            };
            plan.full_uv = ([u0, v0], [u1, v1]);
            if let Some(blurred_slot) = asset_hub.blurred_texture_slot_for_key(blur_key) {
                plan.pre_resolved_slot = Some(blurred_slot);
            } else {
                plan.pending_key = Some(blur_key);
            }
        }
    }

    plan
}

/// 非平铺 `WidgetSpec::Image` 发射上下文（避免在巨型 `layout_pending` 栈帧内联大局部量）。
pub(crate) struct ImageEmitCtx<'a, 't> {
    pub(crate) collector: &'a mut SceneCollector,
    pub(crate) asset_hub: &'a AssetHub,
    pub(crate) icon_atlas: &'a mut unbound_icons::IconAtlas,
    pub(crate) text_ctx: &'a mut unbound_widgets::TextCtx<'t>,
    pub(crate) icon_motions: &'a mut crate::icon_motion::IconMotionController,
    pub(crate) motion_policy: unbound_anim::MotionPolicy,
    pub(crate) texture_blurs: &'a mut Vec<TextureBlurRequest>,
    pub(crate) blur_targets: &'a mut Vec<BlurPrimitiveTarget>,
    pub(crate) raster_scale: f32,
    pub(crate) high_contrast: bool,
}

#[inline(never)]
pub(crate) fn emit_non_tiled_image_widget(
    ctx: &mut ImageEmitCtx<'_, '_>,
    key: u64,
    desc: &unbound_widgets::ImageDesc,
    state: unbound_widgets::ControlState,
) {
    let blur_plan = prepare_image_blur_emission(desc, ctx.asset_hub, ctx.texture_blurs);
    let has_rotation = desc.rotation.abs() > f32::EPSILON && desc.rotation.is_finite();
    if has_rotation {
        let affine =
            unbound_math::Affine2::around(desc.rect.center(), Vec2::ONE, desc.rotation, Vec2::ZERO);
        ctx.collector
            .push_transform(unbound_gpu::GpuTransform::from_affine(affine));
    }
    let mut out = unbound_widgets::emit_image_with_assets(key, desc, state, ctx.asset_hub);
    apply_image_blur_to_output(&mut out, desc, &blur_plan);
    let prim_start = ctx.collector.primitives.len();
    push_resolved_widget_output(
        ctx.collector,
        key,
        out,
        ctx.icon_atlas,
        ctx.text_ctx,
        ctx.icon_motions,
        ctx.motion_policy,
        ctx.raster_scale,
        ctx.high_contrast,
    );
    if let Some(blur_key) = blur_plan.pending_key {
        for idx in prim_start..ctx.collector.primitives.len() {
            if ctx.collector.primitives[idx].prim_type() == PrimType::Image {
                ctx.blur_targets
                    .push((idx, blur_key, Some(blur_plan.full_uv)));
            }
        }
    }
    if has_rotation {
        ctx.collector.pop_transform();
    }
}

#[inline(never)]
pub(crate) fn apply_image_blur_to_output(
    out: &mut unbound_widgets::WidgetOutput,
    desc: &unbound_widgets::ImageDesc,
    blur_plan: &ImageBlurEmissionPlan,
) {
    if let Some(blurred_slot) = blur_plan.pre_resolved_slot {
        let (p0, p1) = blur_plan.full_uv;
        for primitive in &mut out.primitives {
            if primitive.prim_type() == PrimType::Image {
                primitive.border_token_or_tex = blurred_slot;
                if let Some(payload) = out.payloads.get_mut(primitive.extra_payload_idx as usize) {
                    payload.p0 = p0;
                    payload.p1 = p1;
                }
            }
        }
    }
    if blur_plan.has_resolved_image {
        let img_alpha = if desc.opacity.is_finite() {
            desc.opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        if let Some(darken) = make_blur_darken_primitive(
            blur_plan.darken_bounds,
            desc.radius,
            desc.blur,
            desc.z.saturating_add(1),
            img_alpha,
        ) {
            out.primitives.push(darken);
        }
    }
}

pub(crate) fn record_texture_region_blur_request(
    requests: &mut Vec<TextureBlurRequest>,
    source_slot: u32,
    source_uv_rect: [f32; 4],
    size: (u32, u32),
    logical_size: Option<(u32, u32)>,
    source_generation: u64,
    params: unbound_gpu::TextureBlurParams,
) {
    let (width, height) = size;
    let norm = params.normalized();
    if norm.is_passthrough() || width == 0 || height == 0 {
        return;
    }
    let key = unbound_gpu::TextureBlurSourceKey::sub_rect_with_radius(
        source_slot,
        source_uv_rect,
        norm.radius,
    );
    if let Some(existing) = requests.iter_mut().find(|r| r.source_key() == key) {
        existing.width = width;
        existing.height = height;
        existing.logical_size = logical_size;
        existing.source_generation = existing.source_generation.max(source_generation);
        existing.params = norm;
    } else {
        requests.push(TextureBlurRequest {
            source_slot,
            source_uv_rect: key.uv_rect(),
            width,
            height,
            logical_size,
            source_generation,
            params: norm,
        });
    }
}

/// 在 GPU 渲染前执行本帧零拷贝外部纹理/视频表面/图集子区域模糊 Pass，并缓存复用输出槽位。
///
/// 返回 `true` 表示至少有一个源槽位绑定的模糊输出槽位发生变化（需要重建场景以采样新槽位）。
pub(crate) fn process_texture_blurs(
    renderer: &mut unbound_gpu::Renderer,
    blur_tracker: &mut unbound_gpu::TextureBlurSlotTracker,
    asset_hub: &mut AssetHub,
    requests: &[TextureBlurRequest],
) -> bool {
    let mut slot_changed = false;
    for req in requests {
        if req.params.is_passthrough() {
            continue;
        }
        let key = req.source_key();
        let current_gen = asset_hub
            .source_slot_generation(req.source_slot)
            .max(req.source_generation);
        match blur_tracker.evaluate_region(key, req.width, req.height, current_gen, req.params) {
            unbound_gpu::TextureBlurSyncDecision::Passthrough { .. } => {}
            unbound_gpu::TextureBlurSyncDecision::Cached { output_slot } => {
                blur_tracker.touch_region(key);
                if asset_hub.blurred_texture_slot_for_key(key) != Some(output_slot) {
                    if let Some(evicted) =
                        asset_hub.commit_blurred_texture_slot_for_key(key, Some(output_slot))
                        && evicted != output_slot
                    {
                        let _ = renderer.destroy_external_texture(evicted);
                    }
                    slot_changed = true;
                }
            }
            unbound_gpu::TextureBlurSyncDecision::ReuseAndBlur { output_slot, .. } => {
                match renderer.blur_external_texture_region_zero_copy(
                    req.source_slot,
                    req.source_uv_rect,
                    req.logical_size,
                    Some(output_slot),
                    req.params,
                ) {
                    Ok(actual_slot) => {
                        if actual_slot != output_slot {
                            let _ = renderer.destroy_external_texture(output_slot);
                            slot_changed = true;
                        }
                        let evicted = blur_tracker.commit_region(
                            key,
                            actual_slot,
                            req.width,
                            req.height,
                            current_gen,
                            req.params,
                        );
                        for (evicted_key, evicted_slot) in evicted {
                            let _ =
                                asset_hub.commit_blurred_texture_slot_for_key(evicted_key, None);
                            if evicted_slot != actual_slot {
                                let _ = renderer.destroy_external_texture(evicted_slot);
                            }
                        }
                        if asset_hub.blurred_texture_slot_for_key(key) != Some(actual_slot) {
                            if let Some(evicted_slot) = asset_hub
                                .commit_blurred_texture_slot_for_key(key, Some(actual_slot))
                                && evicted_slot != actual_slot
                            {
                                let _ = renderer.destroy_external_texture(evicted_slot);
                            }
                            slot_changed = true;
                        }
                    }
                    Err(error) => {
                        eprintln!(
                            "[unbound-app] Could not refresh zero-copy blur for slot {}: {error:?}",
                            req.source_slot
                        );
                    }
                }
            }
            unbound_gpu::TextureBlurSyncDecision::AllocateAndBlur {
                stale_output_slot, ..
            } => {
                if let Some(stale) = stale_output_slot {
                    let _ = renderer.destroy_external_texture(stale);
                }
                match renderer.blur_external_texture_region_zero_copy(
                    req.source_slot,
                    req.source_uv_rect,
                    req.logical_size,
                    None,
                    req.params,
                ) {
                    Ok(new_slot) => {
                        let evicted = blur_tracker.commit_region(
                            key,
                            new_slot,
                            req.width,
                            req.height,
                            current_gen,
                            req.params,
                        );
                        for (evicted_key, evicted_slot) in evicted {
                            let _ =
                                asset_hub.commit_blurred_texture_slot_for_key(evicted_key, None);
                            if evicted_slot != new_slot {
                                let _ = renderer.destroy_external_texture(evicted_slot);
                            }
                        }
                        if let Some(evicted_slot) =
                            asset_hub.commit_blurred_texture_slot_for_key(key, Some(new_slot))
                            && evicted_slot != new_slot
                        {
                            let _ = renderer.destroy_external_texture(evicted_slot);
                        }
                        slot_changed = true;
                    }
                    Err(error) => {
                        eprintln!(
                            "[unbound-app] Could not allocate zero-copy blur for slot {}: {error:?}",
                            req.source_slot
                        );
                    }
                }
            }
        }
    }
    slot_changed
}

pub(crate) fn make_blur_darken_primitive(
    rect: Rect,
    radii: [f32; 4],
    blur: unbound_gpu::TextureBlurParams,
    z: u16,
    opacity: f32,
) -> Option<GpuPrimitiveInstance> {
    if !blur.has_darken() || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return None;
    }
    let mut overlay = unbound_widgets::primitive::instance(
        rect,
        radii,
        unbound_theme::Token::NONE,
        unbound_theme::Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Background,
        z,
    );
    overlay.fill_token_or_uv = blur.effective_darken_rgba_u32();
    overlay.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
        PrimType::RoundedRect,
        BlendMode::Normal,
        PrimFlags::with_sub(SubElement::Background, PrimFlags::DIRECT_RGBA_FILL).bits(),
    );
    let clamped_opacity = if opacity.is_finite() {
        opacity.clamp(0.0, 1.0)
    } else {
        1.0
    };
    overlay.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, clamped_opacity);
    Some(overlay)
}

pub(crate) fn raw_transform_to_affine(m: [f32; 6]) -> Option<unbound_math::Affine2> {
    if !m.iter().all(|v| v.is_finite()) {
        return None;
    }
    let affine = unbound_math::Affine2 {
        m00: m[0],
        m10: m[1],
        m01: m[2],
        m11: m[3],
        tx: m[4],
        ty: m[5],
    };
    if affine.is_identity() {
        None
    } else {
        Some(affine)
    }
}

/// 声明式单行文本溢出策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextOverflow {
    /// 保持原始宽度不收缩，由父容器裁剪（默认，兼容存量布局）。
    #[default]
    Clip,
    /// 允许随父容器弹性收缩（`flex_shrink = 1.0`, `min_width = 0`），超出部分以省略号（`…`）截断。
    Ellipsis,
}

/// 通用布局回调控件在 Taffy 求解出最终矩形后传递给外部闭包的只读上下文。
#[derive(Debug, Clone, PartialEq)]
pub struct CustomLayoutEmitContext {
    /// 当前控件在场景树中的唯一节点键。
    pub key: u64,
    /// Taffy 布局求解完成后分配给该控件的逻辑像素矩形。
    pub rect: Rect,
    /// 由输入路由器实时计算的控件交互状态（悬停、按下、聚焦、禁用）。
    pub state: unbound_widgets::ControlState,
    /// 当前激活主题种类。
    pub theme: unbound_theme::ThemeKind,
    /// 当前生效的完整调色板快照（已应用自定义调色板与高对比度回退语义）。
    pub palette: unbound_theme::Palette,
    /// 当前生效的物理光栅化缩放因子（DPI × UI 缩放）。
    pub effective_scale: f32,
    /// 当前控件的基准绘制顺序键（已叠加容器或覆盖层 Z 抬升）。
    pub z_base: u16,
}

impl CustomLayoutEmitContext {
    /// 只读访问当前生效的完整调色板。
    #[must_use]
    pub const fn palette(&self) -> &unbound_theme::Palette {
        &self.palette
    }

    /// 解析指定语义令牌（含 [`unbound_theme::Token::custom`] 自定义槽位）在当前调色板下的线性 RGBA 颜色。
    #[must_use]
    pub fn resolve_token(&self, token: unbound_theme::Token) -> unbound_math::Color {
        self.palette.color(token)
    }
}

pub(crate) type CustomLayoutEmitFn = dyn FnMut(
    &CustomLayoutEmitContext,
    &mut unbound_widgets::TextCtx<'_>,
) -> unbound_widgets::WidgetOutput;

/// 包装外部布局回调闭包的可克隆发射器句柄。
#[derive(Clone)]
pub struct CustomLayoutEmitter(Rc<RefCell<CustomLayoutEmitFn>>);

impl CustomLayoutEmitter {
    pub(crate) fn new(
        emit: impl FnMut(
            &CustomLayoutEmitContext,
            &mut unbound_widgets::TextCtx<'_>,
        ) -> unbound_widgets::WidgetOutput
        + 'static,
    ) -> Self {
        Self(Rc::new(RefCell::new(emit)))
    }

    pub(crate) fn emit(
        &self,
        ctx: &CustomLayoutEmitContext,
        text_ctx: &mut unbound_widgets::TextCtx<'_>,
    ) -> unbound_widgets::WidgetOutput {
        (self.0.borrow_mut())(ctx, text_ctx)
    }
}

impl core::fmt::Debug for CustomLayoutEmitter {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("CustomLayoutEmitter(..)")
    }
}

/// 滚动裁剪与平移作用域的装箱规格载荷（压缩 `WidgetSpec` 枚举体积）。
#[derive(Clone, Debug)]
pub struct ScrollScopeBeginSpec {
    /// 滚动状态键。
    pub scroll_key: u64,
    /// 内部内容容器节点 ID。
    pub content_node: NodeId,
    /// 允许滚动的轴向。
    pub axis: unbound_widgets::ScrollAxis,
    /// 滚动条可见性策略。
    pub scrollbar_visibility: unbound_widgets::ScrollBarVisibility,
    /// 滚动条样式。
    pub scrollbar_style: unbound_widgets::ScrollBarStyle,
    /// 滚动偏移持久化策略。
    pub persistence: unbound_widgets::ScrollPersistence,
    /// 滚动视口基准深度。
    pub viewport_depth_z: u16,
    /// 可选滚动条锚定宿主外框矩形（如 Flyout 外框），使滚动条严格贴紧宿主最右缘。
    pub scrollbar_host_rect: Option<Rect>,
    /// 可选滚动条锚定宿主世界树节点（单帧自适应落位后动态读取其 `world_rect`）。
    pub scrollbar_host_node: Option<NodeId>,
}

/// 虚拟树形视图的装箱规格载荷（压缩 `WidgetSpec` 枚举体积）。
#[derive(Clone, Debug)]
pub struct TreeViewSpec {
    /// 树形视图描述符。
    pub desc: unbound_widgets::TreeViewDesc,
    /// 本帧水平滚动偏移（逻辑像素）。
    pub scroll_x: f32,
    /// 本帧滚动偏移（逻辑像素）。
    pub scroll_y: f32,
    /// 扁平化总内容宽度（逻辑像素；未开启水平滚动时为 `0.0`）。
    pub content_width: f32,
    /// 扁平化总内容高度（逻辑像素）。
    pub content_height: f32,
    /// 当前指针悬停的单行出现键。
    pub hovered_row: Option<u64>,
    /// 本帧可见行快照列表（发射阶段将基于最终布局矩形重算每行世界坐标）。
    pub rows: Vec<TreeViewRowSnapshot>,
    /// 折叠过渡期间的视口封顶快照行（静息态为空，零堆分配）。
    pub collapsing_rows: Vec<TreeViewCollapsingRowSnapshot>,
    /// 慢加载节点虚拟注入的 3 行等高骨架快照（静息态为空，零堆分配）。
    pub skeleton_rows: Vec<TreeViewSkeletonRowSnapshot>,
    /// 当前是否存在活跃的原生稀疏子树展开/折叠过渡（含折叠快照退场期）。
    pub has_active_subtree_transitions: bool,
    /// 原生稀疏子树过渡收敛单调修订号，用于对齐 FLIP 基线并防止收尾帧误触 `Reorder` 弹簧。
    pub subtree_transition_settle_revision: u64,
}

/// [`ViewBuilder::dag_table`] 单行渲染输入（携带预计算拓扑布局、强调级别、文本列与可选行内徽标条）。
#[derive(Clone, Debug, PartialEq)]
pub struct DagTableRowInput {
    /// 列表中的绝对行索引。
    pub index: usize,
    /// 来自 `unbound-dag-layout` 的预计算行级泳道布局。
    pub layout: unbound_widgets::DagRowLayout,
    /// 行级文本视觉强调级别。
    pub emphasis: unbound_widgets::RowEmphasis,
    /// 按 [`unbound_widgets::DagTableDesc::data_columns`] 顺序排列的单元格文本。
    ///
    /// 默认启用 [`TextOverflow::Ellipsis`] 省略裁剪，且 A11y 语义树保留完整原文。
    pub cells: Vec<String>,
    /// 可选行内多徽标条（默认挂载于 `badge_column` 数据列左侧；无溢出时纯装饰穿透不拦断父行交互）。
    pub badges: Vec<unbound_widgets::InlineBadgeItem>,
    /// 挂载 `badges` 的目标数据列索引（默认 `0`）。
    pub badge_column: usize,
    /// 文本列溢出裁剪模式（默认 [`TextOverflow::Ellipsis`]）。
    pub text_overflow: TextOverflow,
}

impl DagTableRowInput {
    /// 构造默认配置的行输入（`Normal` 强调、`Ellipsis` 默认省略、无行内徽标）。
    #[must_use]
    pub fn new(index: usize, layout: unbound_widgets::DagRowLayout, cells: Vec<String>) -> Self {
        Self {
            index,
            layout,
            emphasis: unbound_widgets::RowEmphasis::Normal,
            cells,
            badges: Vec::new(),
            badge_column: 0,
            text_overflow: TextOverflow::Ellipsis,
        }
    }

    /// 设置行级文本强调级别。
    #[must_use]
    pub const fn with_emphasis(mut self, emphasis: unbound_widgets::RowEmphasis) -> Self {
        self.emphasis = emphasis;
        self
    }

    /// 设置挂载于主数据列左侧的行内多徽标条。
    #[must_use]
    pub fn with_badges(mut self, badges: Vec<unbound_widgets::InlineBadgeItem>) -> Self {
        self.badges = badges;
        self
    }

    /// 设置行内徽标条所在的数据列索引（默认为 `0`）。
    #[must_use]
    pub const fn with_badge_column(mut self, column: usize) -> Self {
        self.badge_column = column;
        self
    }

    /// 显式覆盖该行文本列溢出模式（默认为 [`TextOverflow::Ellipsis`]）。
    #[must_use]
    pub const fn with_text_overflow(mut self, overflow: TextOverflow) -> Self {
        self.text_overflow = overflow;
        self
    }
}

/// 单滚动宿主虚拟化 DAG 泳道表格的装箱规格载荷（压缩 `WidgetSpec` 枚举体积）。
#[derive(Clone, Debug)]
pub struct DagTableSpec {
    /// 泳道表格描述符（含显式 `ScrollPersistence`、固定表头、数据列与密度）。
    pub desc: unbound_widgets::DagTableDesc,
    /// 表格当前交互状态快照。
    pub state: unbound_widgets::DagTableState,
    /// 列表总行数。
    pub total_rows: usize,
    /// 活跃最大泳道数。
    pub max_lanes: u16,
    /// 当前帧可见行输入列表。
    pub rows: Vec<DagTableRowInput>,
    /// 数据列文本字号（逻辑像素，默认 `13.0`）。
    pub font_size: f32,
    /// 单元格水平内边距（逻辑像素，默认 `8.0`）。
    pub cell_padding_x: f32,
    /// 行内徽标条占目标数据列宽度的最大比例（默认与上限均为 `0.45`）。
    pub badge_max_column_ratio: f32,
}

/// 行内多徽标溢出折叠条的装箱规格载荷（压缩 `WidgetSpec` 枚举体积）。
#[derive(Clone, Debug, PartialEq)]
pub struct InlineBadgeStripSpec {
    /// 行内多徽标折叠条描述符。
    pub desc: unbound_widgets::InlineBadgeStripDesc,
    /// 徽标字号（逻辑像素，默认 `unbound_widgets::badge::BADGE_FONT_SIZE`）。
    pub font_size: f32,
}

/// 可拖拽调宽与列尾过滤表头的装箱规格载荷（压缩 `WidgetSpec` 枚举体积）。
#[derive(Clone, Debug)]
pub struct ColumnHeaderBarSpec {
    /// 表头描述符。
    pub desc: unbound_widgets::ColumnHeaderBarDesc,
    /// 表头交互状态快照。
    pub state: unbound_widgets::ColumnHeaderBarState,
}

/// 右键上下文菜单的装箱规格载荷（压缩 `WidgetSpec` 枚举体积）。
#[derive(Clone, Debug)]
pub struct ContextMenuSpec {
    /// 调用 `ViewBuilder::context_menu` 时传入的有效菜单键（用于回传点击激活项索引）。
    pub owner_key: u64,
    /// 触发菜单的锚点节点键。
    pub anchor_key: u64,
    /// 当前菜单会话令牌（用于懒加载子菜单事件关联与去重）。
    pub session_token: unbound_widgets::SessionToken,
    /// 菜单描述符。
    pub desc: unbound_widgets::MenuDesc,
    /// 菜单内部高亮与滚动状态。
    pub menu_state: unbound_widgets::MenuState,
}

/// 全局命令面板的装箱规格载荷（压缩 `WidgetSpec` 枚举体积）。
#[derive(Clone, Debug)]
pub struct CommandPaletteSpec {
    /// 命令面板描述符。
    pub desc: unbound_widgets::CommandPaletteDesc,
    /// 命令面板查询与选中状态。
    pub state: unbound_widgets::CommandPaletteState,
}

/// 领域无关通用外部 GPU 视口容器的装箱规格载荷（压缩 `WidgetSpec` 枚举体积）。
#[derive(Clone, Debug)]
pub struct CustomViewportSpec {
    /// 外部视口唯一标识。
    pub viewport_id: unbound_gpu::ViewportId,
    /// 期望逻辑尺寸。
    pub size: Vec2,
    /// 四角圆角半径。
    pub radius: [f32; 4],
    /// 边框线宽。
    pub border_width: f32,
    /// 边框颜色令牌。
    pub border_color: unbound_theme::Token,
    /// 色调叠加令牌。
    pub tint: unbound_theme::Token,
    /// 不透明度。
    pub opacity: f32,
    /// 渲染缩放比。
    pub render_scale: f32,
    /// 占位底色令牌。
    pub placeholder_color: unbound_theme::Token,
    /// 回退外部纹理句柄。
    pub fallback_external_texture: Option<ExternalTextureHandle>,
    /// 外部纹理槽位索引。
    pub texture_slot: Option<u32>,
    /// 是否接收指针交互。
    pub interactive: bool,
    /// 是否抑制中键自动滚动。
    pub suppress_middle_auto_scroll: bool,
    /// 是否消费滚轮事件。
    pub consume_wheel: bool,
    /// 悬停光标样式。
    pub cursor: unbound_input::CursorKind,
    /// 无障碍替代文本。
    pub alt: String,
    /// 局部 Z 深度偏移。
    pub z: u16,
}

pub(crate) fn build_custom_viewport_spec(
    desc: &unbound_widgets::CustomViewportDesc<'_>,
    effective_z: u16,
) -> WidgetSpec {
    WidgetSpec::CustomViewport(Box::new(CustomViewportSpec {
        viewport_id: desc.viewport_id,
        size: desc.size,
        radius: desc.radius,
        border_width: desc.border_width,
        border_color: desc.border_color,
        tint: desc.tint,
        opacity: desc.opacity,
        render_scale: desc.render_scale,
        placeholder_color: desc.placeholder_color,
        fallback_external_texture: desc.fallback_external_texture.map(ExternalTextureHandle),
        texture_slot: desc.texture_slot,
        interactive: desc.interactive,
        suppress_middle_auto_scroll: desc.suppress_middle_auto_scroll,
        consume_wheel: desc.consume_wheel,
        cursor: desc.cursor,
        alt: desc.alt.to_owned(),
        z: effective_z,
    }))
}

#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)]
pub enum WidgetSpec {
    /// 实现自动固有尺寸测量与发射的声明式 [`UiWidget`]。
    UiWidget(Arc<dyn ErasedUiWidget>),
    /// 由文本引擎测量的自动换行段落（支持自定义语义颜色令牌）。
    Text {
        /// 段落文本内容。
        text: String,
        /// 文本整形样式。
        style: TextStyle,
        /// 文本颜色令牌（默认 `Token::TEXT_PRIMARY`）。
        color: unbound_theme::Token,
    },
    /// 单行自适应宽度的行内文本标签（带语义颜色令牌与溢出策略）。
    TextInline {
        /// 文本内容。
        text: String,
        /// 文本整形样式。
        style: TextStyle,
        /// 文本颜色令牌。
        color: unbound_theme::Token,
        /// 单行溢出策略（默认 [`TextOverflow::Clip`]）。
        overflow: TextOverflow,
    },
    /// 标题栏非空紧缩插槽的非拖拽吸收热区（零图元、无无障碍节点、不可聚焦，仅吸收插槽内间隙命中）。
    TitleBarSlotShield,
    /// Single-line colored `TextSpan` rich text widget.
    RichTextLine(unbound_widgets::RichTextLineDesc),
    /// 容器或卡片表面背景、边框与阴影图元（支持主题令牌或任意 RGBA8 填充）。
    BoxSurface {
        fill: unbound_abi::FillColor,
        border: unbound_abi::FillColor,
        border_width: f32,
        radii: [f32; 4],
        shadow_blur: f32,
        opacity: f32,
        local_z_offset: u16,
        hit_scrim: bool,
    },
    /// Layout-independent outset outline primitive emitted after children and node clip scope.
    BoxOutline {
        color: unbound_abi::FillColor,
        width: f32,
        offset: f32,
        radii: [f32; 4],
        opacity: f32,
        local_z_offset: u16,
    },
    /// 四向自定义双色 GPU 渐变表面。
    GradientSurface(unbound_widgets::GradientSurfaceDesc),
    /// 严格像素级正方形程序化棋盘格表面。
    Checkerboard(unbound_widgets::CheckerboardDesc),
    /// 可交互容器的纯命中区域注册（可同步注册 `NodeFlags::FOCUSABLE` 焦点节点与声明式焦点框）。
    InteractiveHit {
        local_z_offset: u16,
        cursor: CursorKind,
        receive_ancestor_hover: bool,
        block_ancestor_hover: bool,
        focusable: bool,
        focus_radius: f32,
    },
    /// 轻量级 2D 批量绘制列表（单个 Taffy 节点承载任意数量 2D 原语，零子节点开销）。
    CanvasDrawList {
        commands: Vec<Draw2dCommand>,
        bounds_hint: Option<Vec2>,
        clip: bool,
        depth_z: u16,
        pass_layer: unbound_gpu::data::PassLayer,
        chunk_id: [i32; 2],
    },
    /// 零 Taffy 节点画布瓦片直通层（ADR-0020 / ADR-0063，直接挂载到父容器并在 `SceneCollector` 批发射）。
    CanvasTileLayer {
        tiles: Vec<CanvasTileDraw>,
        clip: bool,
        depth_z: u16,
        pass_layer: unbound_gpu::data::PassLayer,
        chunk_id: [i32; 2],
    },
    /// 开启容器裁剪作用域（由 `NodeFlags::CLIP` 触发，区分普通布局裁剪与滚动视口裁剪）。
    ClipScopeBegin {
        radii: [f32; 4],
        kind: unbound_widgets::ClipKind,
    },
    /// 关闭容器裁剪作用域。
    ClipScopeEnd,
    /// 开启滚动裁剪与平移作用域（装箱以压缩 `PendingWidget` 体积）。
    ScrollScopeBegin(Box<ScrollScopeBeginSpec>),
    /// 关闭滚动裁剪与平移作用域。
    ScrollScopeEnd,
    /// 开启虚拟视口 `f64` 逻辑滚动裁剪作用域（子元素保持 `[0, viewport]` 局部 `f32` 坐标，无物理占位）。
    VirtualViewportScopeBegin {
        viewport_key: u64,
        config: VirtualViewportConfig,
        viewport_depth_z: u16,
    },
    /// 关闭虚拟视口裁剪作用域。
    VirtualViewportScopeEnd,
    /// 标准 Fluent 橡皮筋框选叠加层（严格裁剪在关联节点视口内）。
    MarqueeOverlay {
        /// 视口坐标系中的选框矩形。
        marquee_rect: Rect,
    },
    /// 声明式表面材质容器底板（绘制期读取容器精确布局矩形并经 [`SurfaceChrome`] 统一解析，ADR-0085）。
    SurfaceChrome(unbound_widgets::SurfaceChrome),
    /// 进度条或环形进度指示器。
    Progress {
        /// 描述符（矩形由布局结果替换）。
        desc: ProgressDesc,
        /// 动画状态。
        state: ProgressState,
    },
    /// 胶囊徽章。
    Badge(BadgeDesc),
    /// 细分割线。
    Divider(DividerDesc),
    /// 图像控件（支持图集层与异步资产解析）。
    Image(unbound_widgets::ImageDesc),
    /// 单图元程序化 SDF 网格控件（次/主两级解析抗锯齿网格线）。
    ProceduralGrid(unbound_widgets::ProceduralGridDesc),
    /// Externally managed RGBA8 texture image widget with optional UV/crop and 2D transform.
    ExternalImage(ExternalTextureDesc),
    /// Transform gizmo widget with optional OBB rotation and drag preview.
    Gizmo {
        desc: unbound_widgets::GizmoDesc,
        preview: Option<(unbound_canvas::Handle, Rect)>,
        guides: Vec<unbound_canvas::SnapGuide>,
    },
    /// Begin a 2D affine transform scope for a container and its descendants.
    TransformScopeBegin {
        transform: [f32; 6],
    },
    /// End the innermost 2D affine transform scope.
    TransformScopeEnd,
    /// 开启嵌套不透明度作用域（累乘至子树全部图元）。
    OpacityScopeBegin {
        opacity: f32,
    },
    /// 结束最内层不透明度作用域。
    OpacityScopeEnd,
    /// 开启可嵌套的不透明表面作用域（ADR-0128）。
    OpaqueSurfaceScopeBegin,
    /// 结束最内层不透明表面作用域。
    OpaqueSurfaceScopeEnd,
    /// 开启红框投影骨架作用域（覆盖延迟 `layout_pending` 发射阶段）。
    RedactionScopeBegin {
        mode: unbound_widgets::RedactionMode,
    },
    /// 结束最内层红框投影骨架作用域。
    RedactionScopeEnd,
    /// 弹层滑出动效作用域起始（由 [`crate::overlay_motion::OverlayMotionRuntime`] 统一采样并注入裁剪/平移/淡入）。
    PopupSlideScopeBegin {
        panel_key: u64,
        panel_rect: Rect,
        edge: unbound_anim::SlideEdge,
    },
    /// 弹层滑出动效作用域结束（逆序弹出透明度/平移/裁剪）。
    PopupSlideScopeEnd,
    /// 开启声明式 FLIP 布局过渡作用域。
    LayoutTransitionScopeBegin {
        scope_key: u64,
        config: LayoutTransitionConfig,
    },
    /// 关闭声明式 FLIP 布局过渡作用域（并在作用域尾发射退场只读 Ghost 图元快照）。
    LayoutTransitionScopeEnd {
        scope_key: u64,
    },
    /// 开启声明式 FLIP 布局过渡条目作用域（以稳定业务键追踪位置/尺寸逆变换与进退场）。
    LayoutTransitionItemBegin {
        item_key: u64,
        enter_hint: unbound_anim::LayoutEnterHint,
    },
    /// 关闭声明式 FLIP 布局过渡条目作用域（捕获只读 Ghost 图元快照）。
    LayoutTransitionItemEnd {
        item_key: u64,
    },
    /// 向当前所有包裹的声明式 FLIP 布局过渡作用域注入内部互斥抑制信号（如 `SettingsExpander` 活跃展开/折叠期，ADR-0129）。
    LayoutTransitionSuppress(unbound_widgets::layout_transition::ReorderSuppressionSignal),
    /// 开启原生 Overlay-aware FLIP 通道作用域（按 `overlay_key` 统一归组多波浮层输出并保留裁切边界）。
    OverlayLayoutTransitionBegin {
        scope_key: u64,
        overlay_key: u64,
        snapshot: Box<unbound_widgets::layout_transition::WidgetLayoutTransitionSnapshot>,
        options: OverlayFlipOptions,
    },
    /// 关闭原生 Overlay-aware FLIP 通道作用域（合成单行 FLIP 变换并重放带浮层裁切的退场 Ghost）。
    OverlayLayoutTransitionEnd {
        scope_key: u64,
        overlay_key: u64,
    },
    /// 声明式视频表面控件（未就绪或被驱逐时绘制受控圆角占位图元，就绪后采样绑定槽位）。
    VideoSurface(VideoSurfaceDesc),
    SettingsPreviewCard(unbound_widgets::SettingsPreviewCardDesc),
    /// 虚拟树形视图（装箱以压缩 `PendingWidget` 体积）。
    TreeView(Box<TreeViewSpec>),
    /// 单滚动宿主虚拟化 DAG 泳道表格（装箱以压缩 `PendingWidget` 体积）。
    DagTable(Box<DagTableSpec>),
    /// 行内多徽标溢出折叠条（装箱以压缩 `PendingWidget` 体积）。
    InlineBadgeStrip(Box<InlineBadgeStripSpec>),
    /// 通用可拖拽调宽与列尾过滤表头控件（装箱以压缩 `PendingWidget` 体积）。
    ColumnHeaderBar(Box<ColumnHeaderBarSpec>),
    /// 缩略导航小地图。
    Minimap {
        /// 小地图描述符。
        desc: unbound_widgets::MinimapDesc,
        /// 小地图色块列表。
        items: Vec<unbound_widgets::MinimapItem>,
    },
    /// 纯展示富内容或托管快捷键工具提示浮层外壳（严格保持鼠标穿透与不抢焦点）。
    TooltipShell {
        /// 锚点节点键。
        anchor_key: u64,
        /// 工具提示描述符。
        desc: unbound_widgets::TooltipDesc,
        /// 是否由外壳直接绘制 `desc.label` 与一等快捷键提示（`tooltip_with` 传 `false`）。
        render_content: bool,
    },
    /// 右键上下文菜单（装箱以压缩 `PendingWidget` 体积）。
    ContextMenu(Box<ContextMenuSpec>),
    /// 全局命令面板（装箱以压缩 `PendingWidget` 体积）。
    CommandPalette(Box<CommandPaletteSpec>),
    /// 声明式焦点作用域开始标记（布局发射时向 [`SceneCollector`] 开启 [`FocusScope`]）。
    FocusScopeBegin(FocusScope),
    /// 声明式焦点作用域结束标记。
    FocusScopeEnd,
    /// 已预布局完成的原始控件输出（按声明顺序在 `layout_pending` 中写入收集器）。
    RawOutput(Box<WidgetOutput>),
    /// 领域无关的通用外部 GPU 视口容器控件（装箱以压缩 `PendingWidget` 体积）。
    CustomViewport(Box<CustomViewportSpec>),
    /// 通用布局回调自定义控件（在 Taffy 求解出矩形后回调外部闭包发射 `WidgetOutput`）。
    CustomLayoutWidget {
        emitter: CustomLayoutEmitter,
        z_offset: u16,
    },
}

/// 单个延迟控件及其由布局引擎求解的节点。
/// 计算容器节点相对所属 `z_base` 的深度偏移：
/// - 浮层域（`z_base >= PORTAL_Z_BASE`）：紧致原子包络 `4 + (depth * 2).min(48)`（区间 `4..=52`）；
/// - 主内容树（`z_base < PORTAL_Z_BASE`）：保持历史 `(80 + depth * 6).min(480)` 体系零扰动。
#[must_use]
pub(crate) const fn container_depth_z_offset(z_base: u16, depth: u16) -> u16 {
    layout_pending::ZResolver::container_depth_offset(z_base, depth)
}

#[derive(Clone, Debug)]
pub struct PendingWidget {
    /// 用于输入与无障碍的控件标识。
    pub key: u64,
    /// 拥有该控件几何信息的布局节点。
    pub node: NodeId,
    /// 第二遍要发射的内容。
    pub spec: WidgetSpec,
    /// 浮层/模态框的基准绘制 Z 偏移（>= `PORTAL_Z_BASE` 时命中区域抬升至 Portal 层）。
    /// 绘制深度不决定事件边界，边界由 `NodeFlags::PORTAL_ROOT` 显式声明。
    pub z_base: u16,
    /// 所属容器在 `z_base` 下的深度偏移（浮层域落在 `4..=52`，用于文本/图标 `depth_z + 1` 紧贴容器）。
    pub depth_z: u16,
}

/// 标题栏插槽的构建闭包：接收插槽容器并在其中声明自定义控件。
pub type TitleBarSlot<'a> = Box<dyn for<'b> FnOnce(&mut ViewBuilder<'b>) + 'a>;

/// 标题栏多段式自定义插槽（`leading` / `left` / `center` / `actions`）。
#[derive(Default)]
pub struct TitleBarSlots<'a> {
    /// 标题栏最左侧前置控件区（位于内建标题之前，如汉堡按钮、返回键或品牌图标）。
    pub leading: Option<TitleBarSlot<'a>>,
    /// 标题栏左侧自定义控件区（位于内建标题之后，如面包屑、工作区切换器）。
    pub left: Option<TitleBarSlot<'a>>,
    /// 标题栏中间自定义控件区（如全局搜索框 / 命令面板入口）。
    pub center: Option<TitleBarSlot<'a>>,
    /// 相对整个窗口/标题栏水平绝对居中的自定义控件区（不受左右内容不等宽推偏）。
    pub center_in_window: Option<TitleBarSlot<'a>>,
    /// 标题栏右侧自定义操作区（位于窗口控制按钮左侧，如主题切换、缩放比、HUD 开关）。
    pub actions: Option<TitleBarSlot<'a>>,
}

impl<'a> TitleBarSlots<'a> {
    /// 设置标题栏最左侧前置插槽（位于内建标题之前）。
    #[must_use]
    pub fn leading(mut self, f: impl FnOnce(&mut ViewBuilder<'_>) + 'a) -> Self {
        self.leading = Some(Box::new(f));
        self
    }

    #[must_use]
    pub fn left(mut self, f: impl FnOnce(&mut ViewBuilder<'_>) + 'a) -> Self {
        self.left = Some(Box::new(f));
        self
    }

    #[must_use]
    pub fn center(mut self, f: impl FnOnce(&mut ViewBuilder<'_>) + 'a) -> Self {
        self.center = Some(Box::new(f));
        self
    }

    /// 设置相对整个窗口/标题栏水平绝对居中的插槽（不受左右内容不等宽影响）。
    ///
    /// 外层全宽透明容器不会挂载点击屏蔽，确保两侧空白区域继续穿透到底层
    /// `TitleBarChrome`（拖拽、双击最大化与系统菜单）；仅在实际紧缩内容容器上挂载 shield。
    #[must_use]
    pub fn center_in_window(mut self, f: impl FnOnce(&mut ViewBuilder<'_>) + 'a) -> Self {
        self.center_in_window = Some(Box::new(f));
        self
    }

    #[must_use]
    pub fn actions(mut self, f: impl FnOnce(&mut ViewBuilder<'_>) + 'a) -> Self {
        self.actions = Some(Box::new(f));
        self
    }
}

/// 活跃展开的下拉选择框弹出浮层元数据。
#[derive(Clone, Debug)]
pub struct ActiveSelectPopup {
    pub select_key: u64,
    pub bounds: Rect,
    pub option_keys: Vec<u64>,
    /// 展开态下拉弹层根节点键（供无头布局不变量检查器精确关联）。
    pub(crate) popup_key: u64,
    /// 展开态下拉弹层根节点句柄（供 `LayerAllocator` 布局后回填 `PackedZ` 与 `SurfaceChrome`）。
    pub(crate) popup_node: NodeId,
    /// 隐式归属父浮层键（来自 `ViewBuilder::owner_scope_stack` 栈顶）。
    pub(crate) owner_key: Option<u64>,
    /// 展开态下拉弹层基准渲染深度（确保弹窗内托管工具提示严格位于弹层上方）。
    pub(crate) popup_z: u16,
    /// 按真实文本塑形宽度计算的防截断最小弹层宽度（含左右内边距）。
    pub(crate) required_min_width: f32,
    /// 禁止选中的选项索引列表。
    pub(crate) disabled_options: Vec<usize>,
    /// 禁用选项的原因说明映射（选项索引 -> 悬停提示文案）。
    pub(crate) disabled_reasons: std::collections::BTreeMap<usize, String>,
}

impl ActiveSelectPopup {
    /// 查询弹窗内指定索引选项是否被禁用。
    #[inline]
    pub(crate) fn is_option_disabled(&self, index: usize) -> bool {
        self.disabled_options.contains(&index) || self.disabled_reasons.contains_key(&index)
    }

    /// 查询弹窗内指定禁用选项的原因提示文案。
    #[inline]
    pub(crate) fn option_disabled_reason(&self, index: usize) -> Option<&str> {
        self.disabled_reasons.get(&index).map(String::as_str)
    }
}

/// 挂起待下帧校验的下拉选择提交记录（用于检测受控 `Select` 静默回弹）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PendingSelectCommit {
    pub(crate) prev_idx: Option<usize>,
    pub(crate) committed_idx: usize,
}

/// 下拉弹窗选项点击处理结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SelectOptionClickOutcome {
    /// 未命中任何活跃下拉弹窗的选项节点。
    NotHandled,
    /// 命中可用选项并完成提交（保持 `widget_consumed = false`，确保事件可达宿主 `reduce`）。
    Committed,
    /// 命中禁用选项并拦截（置 `widget_consumed = true`，不关窗、不改值、不派发宿主 Action）。
    BlockedDisabled,
}

/// 下拉弹窗内禁用选项的只读悬停承载控件：
///
/// 以 `ControlState::disabled = true` 渲染按钮（彻底关闭 hover/pressed 背景高亮与可聚焦态，
/// 并向无障碍树输出 `disabled = true`），同时保留 `CursorKind::Default` 的悬停命中区，
/// 以便指针悬停时驱动弹窗内托管 Tooltip 展示 `disabled_reason`。
#[derive(Clone, Debug)]
pub(crate) struct DisabledSelectOptionWidget(pub(crate) ButtonDesc);

impl unbound_widgets::UiWidget for DisabledSelectOptionWidget {
    type State = unbound_widgets::spinner::SpinnerState;
    const FOCUS_CONTRACT: unbound_widgets::FocusContract =
        unbound_widgets::FocusContract::Decorative;

    fn reduce(
        &self,
        _state: &mut Self::State,
        _rect: Rect,
        _event: &unbound_widgets::WidgetInputEvent,
        _ctx: &unbound_widgets::WidgetReduceCtx,
    ) -> unbound_widgets::WidgetReduceOutcome {
        unbound_widgets::WidgetReduceOutcome::ignored()
    }

    fn intrinsic_size(&self, text_ctx: &mut unbound_widgets::TextCtx<'_>) -> Vec2 {
        self.0.intrinsic_size(text_ctx)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: unbound_widgets::ControlState,
        state: &Self::State,
        text_ctx: &mut unbound_widgets::TextCtx<'_>,
    ) -> unbound_widgets::WidgetOutput {
        let disabled_control = unbound_widgets::ControlState {
            phase: unbound_widgets::PointerPhase::Idle,
            focused: false,
            focus_visible: false,
            disabled: true,
            selected: control.selected,
        };
        let mut out = self
            .0
            .emit_laid_out(node, rect, disabled_control, state, text_ctx);
        // 保留默认光标悬停热区以驱动 `disabled_reason` 托管 Tooltip，同时禁止可点击光标。
        out.hit = Some(
            unbound_input::HitRegion::new(
                node,
                unbound_widgets::button::BUTTON_LAYER,
                u32::from(self.0.z),
                rect,
            )
            .with_shape(unbound_input::Shape::Rounded {
                radii: [self.0.radius; 4],
                corner_n: 2.0,
            })
            .with_cursor(unbound_input::CursorKind::Default),
        );
        out.focusable = false;
        out
    }
}

/// 活跃地址栏及其一级下拉与二级快捷键悬停浮层的运行时追踪元数据。
#[derive(Clone, Debug)]
pub struct ActiveAddressBarOverlay {
    /// 地址栏节点键。
    pub bar_key: u64,
    /// 地址栏本体矩形。
    pub bar_rect: Rect,
    /// 当前是否处于编辑态、搜索聚焦态或任意内置下拉展开态。
    pub active: bool,
    /// 一级历史/补全或面包屑下拉浮层矩形（未展开时为 `Rect::ZERO`）。
    pub dropdown_rect: Rect,
    /// Footer 右侧键盘图标触发的零闪烁二级快捷键悬停浮层状态机。
    pub shortcut_popover: unbound_widgets::NestedHoverPopoverState,
}

/// 活跃搜索框下拉及其二级快捷键悬停浮层的运行时追踪元数据。
#[derive(Clone, Debug)]
pub struct ActiveSearchBoxOverlay {
    /// 搜索框节点键。
    pub box_key: u64,
    /// 搜索框本体矩形。
    pub box_rect: Rect,
    /// 一级下拉浮层矩形。
    pub dropdown_rect: Rect,
    /// Footer 右侧键盘图标触发的零闪烁二级快捷键悬停浮层状态机。
    pub shortcut_popover: unbound_widgets::NestedHoverPopoverState,
}

/// 托管工具提示的触发输入源（ADR-0035）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum TooltipTriggerSource {
    /// 鼠标悬停触发（受 400ms 默认延迟与 300ms 悬停预热窗口约束）。
    Pointer,
    /// 键盘导航聚焦触发（`focus_visible == true` 时 0ms 即时显示）。
    Keyboard,
}

/// 运行时全局唯一的托管工具提示状态机（ADR-0035）。
#[derive(Clone, Debug, Default)]
pub(crate) struct ManagedTooltipState {
    pub(crate) active_anchor: Option<u64>,
    pub(crate) visible: bool,
    pub(crate) source: Option<TooltipTriggerSource>,
    pub(crate) pending_timer: Option<TimerToken>,
    pub(crate) last_hidden_ms: Option<u64>,
    pub(crate) suppressed_focus_anchor: Option<u64>,
    pub(crate) last_pointer_hover: Option<u64>,
    pub(crate) last_focus_anchor: Option<u64>,
    pub(crate) registered_anchors: FxHashMap<u64, u64>,
}

impl ManagedTooltipState {
    const WARMUP_MS: u64 = unbound_widgets::TOOLTIP_WARMUP_MS as u64;

    pub(crate) fn visible_anchor(&self) -> Option<u64> {
        self.visible.then_some(self.active_anchor).flatten()
    }

    pub(crate) fn in_warmup(&self, now_ms: u64) -> bool {
        if self.visible {
            return true;
        }
        self.last_hidden_ms
            .is_some_and(|t| now_ms >= t && now_ms.saturating_sub(t) <= Self::WARMUP_MS)
    }

    pub(crate) fn cancel_timer(&mut self, timers: &mut TimerQueue) {
        if let Some(token) = self.pending_timer.take() {
            timers.cancel(token);
        }
    }

    pub(crate) fn hide(&mut self, timers: &mut TimerQueue, now_ms: u64) -> bool {
        self.cancel_timer(timers);
        let was_visible = self.visible;
        if was_visible {
            self.last_hidden_ms = Some(now_ms);
        }
        self.visible = false;
        self.active_anchor = None;
        self.source = None;
        was_visible
    }

    pub(crate) fn on_timer(&mut self, token: TimerToken) -> bool {
        if self.pending_timer == Some(token) {
            self.pending_timer = None;
            if self.active_anchor.is_some() {
                self.visible = true;
                return true;
            }
        }
        false
    }
}

/// 从 `catch_unwind` 捕获的异常负载提取简洁可读的摘要文本。
pub(crate) fn extract_view_panic_summary(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(msg) = payload.downcast_ref::<&str>() {
        (*msg).to_owned()
    } else if let Some(msg) = payload.downcast_ref::<String>() {
        msg.clone()
    } else {
        "unknown view panic".to_owned()
    }
}

#[derive(Copy, Clone, PartialEq, Eq)]
pub(crate) struct MemoImpureSnapshot {
    pub(crate) declared_overlays_len: usize,
    pub(crate) overlay_pending_ranges_len: usize,
    pub(crate) workspace_pending_ranges_len: usize,
    pub(crate) pending_flyout_placements_len: usize,
    pub(crate) pending_resizable_modals_len: usize,
    pub(crate) avoidance_exclusion_zones_len: usize,
    pub(crate) window_content_overlay_active: Option<u64>,
    pub(crate) title_bar_bindings_len: usize,
    pub(crate) title_bar_binding_seq: u64,
    pub(crate) form_bindings_seq: u64,
    pub(crate) registered_selects_len: usize,
    pub(crate) active_select_popups_len: usize,
    pub(crate) registered_path_pickers_len: usize,
    pub(crate) path_picker_inputs_len: usize,
    pub(crate) managed_path_pickers_len: usize,
    pub(crate) active_settings_expanders_len: usize,
    pub(crate) scroll_areas_len: usize,
    pub(crate) collector_scroll_areas_len: usize,
    pub(crate) collector_primitives_len: usize,
    pub(crate) collector_regions_len: usize,
    pub(crate) collector_backdrops_len: usize,
    pub(crate) extra_atlas_uploads_len: usize,
    pub(crate) ephemeral_nodes_len: usize,
}

/// 运行时单帧收集的内容切换、独立加载作用域、导航栏与标签页活跃动画追踪集合。
#[derive(Debug, Default)]
pub(crate) struct ActiveContentAnimations {
    pub(crate) content_hosts: Vec<u64>,
    pub(crate) loading_scopes: Vec<u64>,
    pub(crate) tabs: Vec<u64>,
    pub(crate) nav_views: Vec<(u64, unbound_widgets::NavigationViewDesc)>,
    pub(crate) collapsible_panes: Vec<u64>,
    pub(crate) drawers: Vec<u64>,
    pub(crate) panel_stacks: Vec<u64>,
    pub(crate) presence_motions: Vec<u64>,
    pub(crate) dynamic_split_panes: Vec<u64>,
    /// 本帧或最近一次步进后是否存在真正需要连续帧保活的内容动画（不含 `PendingDelay` 静默等待）。
    pub(crate) has_continuous: bool,
    /// 活跃加载门控中下一次离散阈值唤醒的精确剩余时长（绝不为 `Duration::ZERO`）。
    pub(crate) loading_discrete_wake: Option<Duration>,
    pub(crate) ready_scroll_keys: Vec<unbound_widgets::PersistKey>,
    /// 本帧挂载的对称可折叠分栏快照元数据：`(effective_key, slot_key, fallback_bounds, z_base)`。
    pub(crate) collapsible_split_snapshots: Vec<(u64, u64, Rect, u16)>,
    /// 本帧挂载的动态多栏快照元数据。
    pub(crate) dynamic_split_snapshots: Vec<DynamicSplitSnapshotEntry>,
}

/// 单帧动态多栏快照采集与退场重放元数据。
#[derive(Debug)]
pub(crate) struct DynamicSplitSnapshotEntry {
    pub(crate) effective_key: u64,
    pub(crate) container_key: u64,
    pub(crate) container_policy: unbound_anim::GhostPolicy,
    pub(crate) pane_meta: Vec<(u64, unbound_anim::GhostPolicy)>,
    pub(crate) z_base: u16,
}

impl ActiveContentAnimations {
    pub(crate) fn clear(&mut self) {
        self.content_hosts.clear();
        self.loading_scopes.clear();
        self.tabs.clear();
        self.nav_views.clear();
        self.collapsible_panes.clear();
        self.drawers.clear();
        self.panel_stacks.clear();
        self.presence_motions.clear();
        self.dynamic_split_panes.clear();
        self.has_continuous = false;
        self.loading_discrete_wake = None;
        self.ready_scroll_keys.clear();
        self.collapsible_split_snapshots.clear();
        self.dynamic_split_snapshots.clear();
    }

    pub(crate) fn record_discrete_wake_ms(&mut self, ms: u32) {
        let wake = Duration::from_millis(u64::from(ms.max(1)));
        self.loading_discrete_wake = Some(
            self.loading_discrete_wake
                .map_or(wake, |prev| prev.min(wake)),
        );
    }
}

pub struct ViewBuilder<'a> {
    pub(crate) collector: &'a mut SceneCollector,
    pub(crate) compare_diff_params: &'a mut Vec<unbound_gpu::GpuCompareDiffParams>,
    /// 不可变帧上下文。
    pub ctx: ViewContext,
    pub(crate) world: &'a mut UiWorld,
    /// 运行时资产中心：应用可在此提交 PNG 字节并绘制已解码的位图。
    pub(crate) assets: &'a mut AssetHub,
    pub(crate) parent: NodeId,
    pub(crate) pending: &'a mut Vec<PendingWidget>,
    pub(crate) widget_state: Rc<RefCell<WidgetStateStore>>,
    pub(crate) scroll_areas: Rc<RefCell<Vec<unbound_widgets::ScrollableArea>>>,
    pub(crate) active_settings_expanders: Rc<RefCell<Vec<u64>>>,
    pub(crate) active_panel_stacks: Rc<RefCell<Vec<u64>>>,
    pub(crate) animation_demand: Rc<RefCell<AnimationDemandTracker>>,
    pub(crate) active_content_animations: Rc<RefCell<ActiveContentAnimations>>,
    pub(crate) pointer: Vec2,
    pub(crate) i18n: Rc<RefCell<I18nBundle>>,
    pub(crate) node_keys: &'a mut FxHashMap<u64, NodeId>,
    pub(crate) sub_widget_rects: &'a FxHashMap<u64, (Rect, u64)>,
    pub(crate) layout_revision: u64,
    pub(crate) seen_keys: &'a mut FxHashSet<u64>,
    pub(crate) declared_children: &'a mut FxHashMap<NodeId, Vec<NodeId>>,
    pub(crate) ephemeral_nodes: &'a mut Vec<NodeId>,
    pub(crate) scope_shortcut_contexts: &'a mut FxHashMap<ScopeId, String>,
    pub(crate) pointer_target_contexts: &'a mut FxHashMap<u64, PointerTargetContext>,
    pub(crate) title_bar_bindings: &'a mut FxHashMap<u64, TitleBarBinding>,
    pub(crate) title_bar_binding_seq: &'a mut u64,
    pub(crate) title_bar_slot_shields: &'a mut FxHashSet<u64>,
    /// 本帧声明的语义标注：控件键 → 标注意图。
    ///
    /// 意图在布局求解之后才被写成语义节点，因此控件的最终矩形已确定。
    pub(crate) semantic_intents: &'a mut FxHashMap<u64, SemanticIntent>,
    /// 本帧通过自绘/批绘通道上报的逻辑语义子区（零 Taffy 节点增量）。
    pub(crate) semantic_regions: &'a mut Vec<(Option<NodeId>, SemanticRegion)>,
    /// 帧间复用容量的连续文本 Arena（供 `UiCanvas` 写回并在右键回退时同步查询）。
    pub(crate) frame_text_arena: &'a mut text_copy_fallback::FrameTextArena,
    /// 跨线程事件投递句柄：后台任务（如图片生成）完成后唤醒 UI 线程。
    pub(crate) event_sender: Option<AppEventSender>,
    pub(crate) depth: u16,
    pub(crate) z_base: u16,
    /// 当前视图所在的分层键作用域（根级为 `KeyScope::root()`）。
    pub(crate) key_scope: KeyScope,
    /// 栈式键作用域帧（支持嵌套 `with_key_scope` 与作用域内顺序计数）。
    pub(crate) key_scope_stack: Vec<key_scope::KeyScopeFrame>,
    /// 根级（无栈帧）顺序子键自增计数。
    pub(crate) root_key_seq: u64,
    /// 隐式弹层归属栈：进入弹层闭包时自动 push/pop，子浮层自动捕获栈顶作为 `owner`。
    pub(crate) owner_scope_stack: Vec<u64>,
    /// 栈式祖先布局过渡抑制上下文：分栏/侧栏/动态多栏过渡期自动向后代子树广播 `ParentTransitionActive`。
    pub(crate) transition_scope: TransitionScopeContext,
    pub(crate) form_bindings: &'a mut FormBindingStore,
    pub(crate) bound_action_keys: &'a mut FxHashSet<u64>,
    pub(crate) registered_selects: &'a mut Vec<(u64, unbound_widgets::SelectDesc)>,
    pub(crate) active_select_popups: &'a mut Vec<ActiveSelectPopup>,
    pub(crate) registered_path_pickers: &'a mut Vec<u64>,
    pub(crate) registered_path_pickers_meta:
        &'a mut Vec<crate::path_picker_drop::RegisteredPathPickerMeta>,
    pub(crate) path_picker_inputs: &'a mut FxHashMap<u64, u64>,
    pub(crate) managed_path_pickers:
        &'a mut FxHashMap<u64, crate::path_picker_dialog::ManagedPathPickerBinding>,
    pub(crate) path_picker_descs: &'a mut FxHashMap<u64, unbound_widgets::PathPickerDesc>,
    pub(crate) path_completion_cache: &'a FxHashMap<u64, (u64, String, Vec<String>)>,
    pub(crate) path_picker_persisted_history:
        &'a std::collections::BTreeMap<unbound_widgets::PersistKey, Vec<String>>,
    pub(crate) global_drag_state: &'a GlobalDragState,
    pub(crate) blocked_path_picker_roots: &'a [u64],
    pub(crate) overlays: &'a mut OverlayManager,
    pub(crate) focus: &'a mut FocusManager,
    pub(crate) declared_overlays: &'a mut FxHashSet<u64>,
    pub(crate) overlay_pending_ranges: &'a mut Vec<(u64, NodeId, usize, usize)>,
    pub(crate) pending_flyout_placements: &'a mut Vec<crate::flyout::PendingFlyoutPlacement>,
    pub(crate) avoidance_exclusion_zones: &'a mut Vec<crate::flyout::FrameExclusionZoneDecl>,
    pub(crate) window_content_overlay: &'a mut WindowContentOverlayState,
    pub(crate) workspace_pending_ranges: &'a mut Vec<(usize, usize)>,
    /// 当前是否处于 `OverlayKind::Tooltip` 构建作用域内（用于强制剥离命中区与焦点）。
    pub(crate) in_tooltip_overlay: bool,
    /// 当前浮层自由子树作用域（`Flyout` / `FloatingSurface` / `StandardModal`）的单主 CTA 守卫状态：
    /// `Some((overlay_key, primary_seen))` 表示正在构建该浮层子树，第 2 个起 `ButtonVariant::Primary`
    /// 将在运行时自动降级为 `ButtonVariant::Secondary` 并输出 debug 诊断日志。
    pub(crate) overlay_primary_cta_scope: Option<(u64, bool)>,
    /// 当前是否处于设置卡片右侧控件槽位作用域内（仅对未设显式宽的控件注入设置槽位语义标准宽）。
    pub(crate) in_settings_trailing_slot: bool,
    /// 本帧通过 `tooltip_for` / `tooltip_for_with` 声明的托管工具提示锚点表：`anchor_key -> delay_ms`。
    pub(crate) managed_tooltip_anchors: &'a mut FxHashMap<u64, u64>,
    /// 本帧处于激活显示态的托管工具提示锚点键（未激活时 `tooltip_for_with` 闭包不求值）。
    pub(crate) active_managed_tooltip_anchor: Option<u64>,
    /// 框架共享文本排版引擎（供 `drag_proxy` / `docking_overlay` 兜底塑形字形）。
    pub(crate) text_engine: &'a mut unbound_text::TextEngine,
    /// 框架共享字形光栅化缓存（遵循 ADR-0044 零私有图集不变式）。
    pub(crate) glyph_cache: &'a mut unbound_text::GlyphCache,
    /// 框架共享每窗图标图集（遵循 ADR-0078 零私有图集不变式）。
    pub(crate) icon_atlas: &'a mut unbound_icons::IconAtlas,
    /// 窗口级稀疏托管图标微动效控制器（Spec `#1918` / `#1922`）。
    pub(crate) icon_motions: &'a mut crate::icon_motion::IconMotionController,
    /// 当前帧图集淘汰时钟。
    pub(crate) atlas_clock: u64,
    pub(crate) canvas_camera_override: Option<Option<CanvasCamera2D>>,
    /// 本帧由自绘标题栏外壳上报的 DevTools 右侧停靠顶部避让高度。
    pub(crate) devtools_top_inset_hint: Option<f32>,
    /// 本帧由应用自持图集缓存（如独立字形/图标/演示资产）追加的上传批次，自动汇入 `FrameReport::atlas_uploads`。
    pub(crate) extra_atlas_uploads: &'a mut Vec<AtlasUpload>,
    /// 子树记忆化缓存与嵌套捕获栈。
    pub(crate) memo_cache: &'a mut ViewMemoCache,
    /// 只读访问共享弹窗缩放会话引擎（供 `StandardModal` 读取 Preview 尺寸与拖拽降级态）。
    pub(crate) popup_resize_session: &'a PopupResizeSession,
    /// 本帧声明的可缩放标准模态框元数据列表（供 `AppRuntime` 指针拖拽与双击复位接线）。
    pub(crate) pending_resizable_modals: &'a mut Vec<dialogs::PendingResizableModal>,
    /// 当前激活的不透明表面作用域嵌套深度（ADR-0128）。
    pub(crate) opaque_surface_depth: u32,
    /// 当前帧唯一运行时 [`AppContext`] 的只读借用。
    pub(crate) app_ctx: &'a AppContext,
}

impl<'a> ViewBuilder<'a> {
    /// 获取当前激活的标准语言区域枚举。
    #[must_use]
    pub fn locale(&self) -> Locale {
        self.ctx.locale
    }

    /// 声明纵向堆叠容器。子节点按顺序布局。
    #[track_caller]
    pub fn column(&mut self, key: u64, build: impl FnOnce(&mut Self)) -> NodeId {
        self.container(key, RawNodeDesc::container().column().gap(8.0), build)
    }

    /// 声明横向堆叠容器。
    #[track_caller]
    pub fn row(&mut self, key: u64, build: impl FnOnce(&mut Self)) -> NodeId {
        self.container(key, RawNodeDesc::container().row().gap(8.0), build)
    }

    /// 使用显式描述符声明布局容器（若配置了背景填充、边框或阴影，将自动按树深度发射表面图元）。
    ///
    /// 若在调用本方法前已为同一有效键调用过 [`Self::bind_action`] 且未显式声明
    /// `NodeFlags::POINTER_THROUGH`，容器会自动提升为可交互命中（显式光标优先，缺省
    /// `CursorKind::Pointer`）。显式 `NodeFlags::POINTER_THROUGH` 优先级高于自动提升。
    #[track_caller]
    #[inline]
    pub fn container(
        &mut self,
        key: u64,
        desc: RawNodeDesc,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        let caller = core::panic::Location::caller();
        let mut build = Some(build);
        self.container_dyn(key, desc, caller, &mut |ui| {
            if let Some(f) = build.take() {
                f(ui);
            }
        })
    }

    /// 添加任意支持自动固有尺寸测量与布局的声明式 [`UiWidget`]。
    #[track_caller]
    pub fn add<W: unbound_widgets::UiWidget + 'static>(&mut self, key: u64, widget: W) -> NodeId {
        let mut desc = RawNodeDesc::container();
        desc.flex_shrink = 0.0;
        self.add_with_layout(key, desc, widget)
    }

    /// 添加任意带自定义布局约束的声明式 [`UiWidget`]。
    #[track_caller]
    pub fn add_with_layout<W: unbound_widgets::UiWidget + 'static>(
        &mut self,
        key: u64,
        mut desc: RawNodeDesc,
        mut widget: W,
    ) -> NodeId {
        desc.key = key;
        let has_external_explicit_width =
            desc.width.unit != unbound_abi::DimUnit::Auto as u8 || desc.flex_grow > 0.0;
        if self.in_settings_trailing_slot && !has_external_explicit_width {
            apply_settings_trailing_slot_width(&mut widget as &mut dyn Any, &mut desc);
        }
        let effective_zoom =
            apply_global_font_scale_to_widget(&mut widget as &mut dyn Any, self.ctx.font_scale());
        if let Some(alert_desc) = (&widget as &dyn Any).downcast_ref::<unbound_widgets::AlertDesc>()
            && alert_desc.rect.height() <= 0.0
            && desc.height.unit == unbound_abi::DimUnit::Auto as u8
        {
            desc = desc.flags(NodeFlags::WRAP);
            if desc.width.unit != unbound_abi::DimUnit::Px as u8 {
                desc.min_width = Dim::px(0.0);
            }
        }
        let (effective_key, node) = self.reconcile_node(key, desc, core::panic::Location::caller());
        if let Some(btn) =
            (&mut widget as &mut dyn Any).downcast_mut::<unbound_widgets::ButtonDesc>()
            && matches!(btn.variant, unbound_widgets::ButtonVariant::Primary)
            && let Some((overlay_key, primary_seen)) = self.overlay_primary_cta_scope.as_mut()
        {
            if *primary_seen {
                tracing::debug!(
                    overlay_key = *overlay_key,
                    action_key = effective_key,
                    "demoted extra Primary CTA in overlay subtree to Secondary to enforce single-primary-CTA contract"
                );
                btn.variant = unbound_widgets::ButtonVariant::Secondary;
            } else {
                *primary_seen = true;
            }
        }
        if let Some(zoom) = effective_zoom {
            self.world
                .set_measure_fingerprint(node, compute_zoom_measure_fingerprint(zoom));
        } else if let Some(alert_desc) =
            (&widget as &dyn Any).downcast_ref::<unbound_widgets::AlertDesc>()
        {
            self.world
                .set_measure_fingerprint(node, compute_alert_measure_fingerprint(alert_desc));
            // 同步写入文本节点，满足 unbound-layout `NodeFlags::WRAP && world.text(id).is_some()` 门控条件，
            // 避免 solve_with_measurer 跳过动态折行测量并回退到空测量尺寸导致 0x0 塌陷。
            self.world.set_text(node, alert_desc.copy_text());
        }
        if let Some(select_desc) =
            (&widget as &dyn Any).downcast_ref::<unbound_widgets::SelectDesc>()
        {
            self.registered_selects
                .push((effective_key, select_desc.clone()));
        }
        // 内置自驱动画控件（ProgressDesc::indeterminate / SpinnerDesc / AnimatedIconDesc /
        // SettingsIconSlotWidget）统一经 `UiWidget::tick` 登记到 `active_tick_widgets` 保活，
        // 不再向 `animation_demand` 注入应用级 `Continuous` 需求，避免强制每帧重跑 `app.view()`
        // 而阻断 CPU Tier 2 原语直写快路径（ADR-0107）。
        let outline_z_base = self.resolved_node_z_base(&desc);
        self.pending.push(PendingWidget {
            key: effective_key,
            node,
            spec: WidgetSpec::UiWidget(Arc::new(widget)),
            z_base: self.z_base,
            depth_z: container_depth_z_offset(self.z_base, self.depth.saturating_sub(1)),
        });
        self.emit_node_outline_if_visible(effective_key, node, &desc, outline_z_base);
        node
    }

    /// 声明式按钮快捷方式。
    #[track_caller]
    pub fn button(&mut self, key: u64, desc: ButtonDesc) -> NodeId {
        self.add(key, desc)
    }

    /// 声明式复选框快捷方式。
    #[track_caller]
    pub fn checkbox(&mut self, key: u64, desc: CheckboxDesc) -> NodeId {
        self.add(key, desc)
    }

    /// 声明式开关快捷方式。
    #[track_caller]
    pub fn switch(&mut self, key: u64, desc: SwitchDesc) -> NodeId {
        self.add(key, desc)
    }

    /// 声明式滑动条快捷方式。
    #[track_caller]
    pub fn slider(&mut self, key: u64, desc: SliderDesc) -> NodeId {
        self.add(key, desc)
    }

    /// 声明式徽章快捷方式（纯装饰性，显式携带 `NodeFlags::POINTER_THROUGH` 以免拦断父行 hover 与点击）。
    #[track_caller]
    pub fn badge(&mut self, key: u64, desc: BadgeDesc) -> NodeId {
        let mut node_desc = RawNodeDesc::container().flags(NodeFlags::POINTER_THROUGH);
        node_desc.flex_shrink = 0.0;
        self.add_with_layout(key, node_desc, desc)
    }

    /// 声明式分割线快捷方式。
    #[track_caller]
    pub fn divider(&mut self, key: u64, desc: DividerDesc) -> NodeId {
        self.add(key, desc)
    }

    /// 声明式提示横幅快捷方式（未指定固定宽度时自动撑满父容器宽度，未指定固定高度时按可用文本宽度动态折行撑高）。
    #[track_caller]
    pub fn alert(&mut self, key: u64, desc: AlertDesc) -> NodeId {
        let mut node_desc = RawNodeDesc::container();
        if desc.rect.width() > 0.0 {
            node_desc = node_desc.width(Dim::px(desc.rect.width()));
        } else {
            node_desc = node_desc.width(Dim::percent(100.0));
            node_desc.min_width = Dim::px(0.0);
        }
        if desc.rect.height() > 0.0 {
            node_desc = node_desc.height(Dim::px(desc.rect.height()));
        } else {
            node_desc = node_desc.flags(NodeFlags::WRAP);
        }
        node_desc.flex_shrink = 0.0;
        self.add_with_layout(key, node_desc, desc)
    }

    /// 声明式进度指示器快捷方式。
    #[track_caller]
    pub fn progress(&mut self, key: u64, desc: ProgressDesc) -> NodeId {
        self.add(key, desc)
    }

    /// 弹性空白占位节点（`flex_grow = 1.0`）。
    pub fn spacer(&mut self, key: u64) -> NodeId {
        let mut desc = RawNodeDesc::container();
        desc.flex_grow = 1.0;
        let node = self
            .reconcile_node(key, desc, core::panic::Location::caller())
            .1;
        self.world
            .set_debug_meta_if_absent(node, NodeDebugMeta::new("Spacer").with_role_name("Spacer"));
        node
    }

    /// 放置自动换行段落。其跨越容器宽度，测量高度来自 [`TextEngine::wrap`]。
    #[track_caller]
    pub fn text(&mut self, key: u64, text: impl Into<String>, style: TextStyle) -> NodeId {
        let text = text.into();
        let is_long_paragraph = text.len() > 64 || text.contains('\n');
        let mut desc = RawNodeDesc::container().key(key);
        if is_long_paragraph {
            desc = desc.width(Dim::percent(100.0)).flags(NodeFlags::WRAP);
        } else {
            desc.flex_shrink = 0.0;
        }
        let (effective_key, node) = self.reconcile_node(key, desc, core::panic::Location::caller());
        self.world.set_text(node, text.clone());
        let fp = compute_text_measure_fingerprint(&style, is_long_paragraph, self.ctx.font_scale());
        self.world.set_measure_fingerprint(node, fp);
        if is_long_paragraph {
            self.pending.push(PendingWidget {
                key: effective_key,
                node,
                spec: WidgetSpec::Text {
                    text,
                    style,
                    color: unbound_theme::Token::TEXT_PRIMARY,
                },
                z_base: self.z_base,
                depth_z: container_depth_z_offset(self.z_base, self.depth.saturating_sub(1)),
            });
        } else {
            self.pending.push(PendingWidget {
                key: effective_key,
                node,
                spec: WidgetSpec::TextInline {
                    text,
                    style,
                    color: unbound_theme::Token::TEXT_PRIMARY,
                    overflow: TextOverflow::Clip,
                },
                z_base: self.z_base,
                depth_z: container_depth_z_offset(self.z_base, self.depth.saturating_sub(1)),
            });
        }
        node
    }
}
