//! lang-allow: 中文注释与文档
//! 两帧隔离异步区域截图闭环（`unbound-ui/unbound-ui#2394`）。
//!
//! 本模块实现无闪烁区域截图到系统剪贴板的完整状态机与纯函数辅助层：
//! - 严格复用 `render_capture_store` 的 `include_devtools: false` 隔离异步捕获管线；
//! - 绝不修改 ADR-0133 的零 CPU 回读悬停预览契约（`PostFrameRoiCaptureRequest`）；
//! - 强制执行两帧无菜单入镜时序：Frame N 记录逻辑 ROI 并关闭菜单（不武装捕获）→
//!   Frame N+1 菜单不再发射后才检查并发冲突并武装纯净隔离捕获；
//! - 物理 ROI 在调用 `clamp_roi_physical` 前先拦截越界空矩形，避免静默裁出 1px 边条；
//! - 显式校验 4 bpp 格式与剪贴板尺寸/体积上限，绝不静默缩放、截断或写黑帧。

use std::fmt;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Instant;

use unbound_abi::{NodeFlags, NodeTag};
use unbound_devtools::{DevToolsSnapshot, DevToolsStrings};
use unbound_gpu::capture::DualLayerEpoch;
use unbound_gpu::snapshot::clamp_roi_physical;
use unbound_gpu::vk::Format;
use unbound_math::{Rect, Vec2};
use unbound_platform::{MAX_CLIPBOARD_BYTES, MAX_CLIPBOARD_IMAGE_DIMENSION};
use unbound_world::{NodeId, UiWorld};

use crate::render_capture_store::{RenderCaptureError, RenderCaptureRequest, WindowRenderability};
use crate::{AppRuntime, Application, DirtyFlags, inspector};

/// 宿主右键菜单尾部系统组「复制截图」项注入策略。
///
/// 默认遵循 [`unbound_devtools::DevToolsPolicy`]（`FollowDevTools`），确保不破坏 ADR-0074 默认门控；
/// 下游应用亦可通过 [`AppConfig::with_context_menu_screenshot_policy`] 或
/// [`AppRuntime::set_context_menu_screenshot_policy`] 显式切换为 `Always` 或 `Disabled`。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ContextMenuScreenshotPolicy {
    /// 默认跟随 [`unbound_devtools::DevToolsPolicy`]：仅在 `injects_context_menu_item()` 为 `true`（`Enabled`）时注入。
    #[default]
    FollowDevTools,
    /// 无论 `DevToolsPolicy` 为何值，均在右键菜单尾部系统组注入「复制截图」。
    Always,
    /// 永不向宿主右键菜单注入「复制截图」。
    Disabled,
}

impl ContextMenuScreenshotPolicy {
    /// 结合当前 [`unbound_devtools::DevToolsPolicy`] 判断是否应向宿主右键菜单注入「复制截图」。
    #[must_use]
    pub const fn injects_context_menu_item(
        self,
        devtools_policy: unbound_devtools::DevToolsPolicy,
    ) -> bool {
        match self {
            Self::FollowDevTools => devtools_policy.injects_context_menu_item(),
            Self::Always => true,
            Self::Disabled => false,
        }
    }
}

/// 默认区域截图异步捕获超时时间（毫秒）。
const DEFAULT_CLIPBOARD_SCREENSHOT_TIMEOUT_MS: u64 = 3000;

/// 区域截图闭环错误类型（显式报告，绝不静默截断或写黑帧）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipboardScreenshotError {
    /// 目标矩形为空或已被祖先 `visible_clip` 完全裁空（已滚出视口）。
    EmptyOrClippedOut,
    /// 指定节点在当前帧屏幕几何投影中不存在。
    NodeNotFound(String),
    /// 换算后的物理 ROI 完全越界或宽高为 0（在 `clamp_roi_physical` 前拦截）。
    OutOfBounds { roi: [u32; 4], extent: (u32, u32) },
    /// 目标物理尺寸超出 `MAX_CLIPBOARD_IMAGE_DIMENSION`（8192 px）。
    DimensionExceeded {
        width: u32,
        height: u32,
        max_dimension: u32,
    },
    /// 像素字节长度与图像维度不匹配，或编码载荷超过 `MAX_CLIPBOARD_BYTES`（16 MiB）。
    PayloadTooLarge { bytes: usize, limit: usize },
    /// 不受支持的像素格式（例如非 4 bpp HDR 格式或深度附件）。
    UnsupportedFormat(String),
    /// 窗口尺寸发生变化（`surface_epoch` 递增），在飞截图已中止。
    CaptureAbortedResize,
    /// 图形设备丢失或窗口关闭（`device_epoch` 递增），在飞截图已中止。
    CaptureAbortedDeviceLost,
    /// 异步捕获管线未返回有效的 `FinalColor` 纹理。
    MissingFinalColor,
    /// 捕获结果代次令牌与请求武装时不一致，拒绝使用旧帧。
    EpochMismatch,
    /// 捕获管线返回错误。
    CaptureFailed(String),
    /// 剪贴板写入返回错误。
    ClipboardFailed(String),
}

impl fmt::Display for ClipboardScreenshotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyOrClippedOut => {
                f.write_str("target region is empty or clipped out of viewport")
            }
            Self::NodeNotFound(node_id) => {
                write!(f, "node {node_id} not found in screen geometry")
            }
            Self::OutOfBounds { roi, extent } => {
                write!(
                    f,
                    "physical ROI [{}, {}, {}, {}] is out of bounds for {}x{}",
                    roi[0], roi[1], roi[2], roi[3], extent.0, extent.1
                )
            }
            Self::DimensionExceeded {
                width,
                height,
                max_dimension,
            } => write!(
                f,
                "image dimensions {width}x{height} exceed clipboard limit {max_dimension}px"
            ),
            Self::PayloadTooLarge { bytes, limit } => {
                write!(
                    f,
                    "image payload {bytes} bytes exceeds clipboard limit {limit} bytes"
                )
            }
            Self::UnsupportedFormat(desc) => {
                write!(f, "unsupported pixel format for screenshot copy: {desc}")
            }
            Self::CaptureAbortedResize => {
                f.write_str("screenshot aborted because the window was resized")
            }
            Self::CaptureAbortedDeviceLost => {
                f.write_str("screenshot aborted because the graphics device was lost")
            }
            Self::MissingFinalColor => {
                f.write_str("capture result does not contain a FinalColor texture")
            }
            Self::EpochMismatch => {
                f.write_str("capture epoch does not match armed screenshot request")
            }
            Self::CaptureFailed(err) => write!(f, "capture failed: {err}"),
            Self::ClipboardFailed(err) => write!(f, "clipboard write failed: {err}"),
        }
    }
}

impl std::error::Error for ClipboardScreenshotError {}

/// 待处理剪贴板截图的两帧状态机阶段。
#[derive(Debug)]
pub enum ClipboardScreenshotStage {
    /// Frame N：已解析逻辑 ROI、关闭菜单并请求重绘，本帧绝不武装 GPU 捕获。
    WaitingMenuDismiss,
    /// Frame N+1：菜单已不再发射，可在空闲或兼容态武装 `include_devtools: false` 隔离捕获。
    /// 若当前已武装 `include_devtools: true` 请求，则停留在此态延后至下一空闲帧。
    ReadyToArm,
    /// 已武装单帧纯净隔离异步捕获，等待时间线轮询完成。
    WaitingReadback {
        /// 接收捕获 ID 或中止错误的一次性通道接收端。
        rx: Receiver<Result<u64, RenderCaptureError>>,
    },
}

/// 挂起于 `AppRuntime` 上的区域截图槽位。
#[derive(Debug)]
pub struct PendingClipboardScreenshot {
    /// 逻辑 ROI（宿主内容局部坐标系，已求 `screen_rect ∩ visible_clip`）。
    pub logical_roi: Rect,
    /// 捕获触发时的目标 DPI 缩放倍率。
    pub raster_scale: f32,
    /// 武装前/武装时的窗口双层代次令牌（用于 Resize / DeviceLost 失效校验）。
    pub armed_epoch: DualLayerEpoch,
    /// 当前状态机阶段。
    pub stage: ClipboardScreenshotStage,
}

/// 校验并计算逻辑截图 ROI：`screen_rect ∩ visible_clip`。
///
/// 若 `clipped_out` 为 `true`、任一浮点分量非有限或交集为空矩形，立即快败返回
/// [`ClipboardScreenshotError::EmptyOrClippedOut`]。
pub fn resolve_logical_screenshot_roi(
    screen_rect: Rect,
    visible_clip: Option<Rect>,
    clipped_out: bool,
) -> Result<Rect, ClipboardScreenshotError> {
    if clipped_out {
        return Err(ClipboardScreenshotError::EmptyOrClippedOut);
    }
    let clipped = match visible_clip {
        Some(clip) => screen_rect.intersect(&clip),
        None => screen_rect,
    };
    let finite = clipped.origin.x.is_finite()
        && clipped.origin.y.is_finite()
        && clipped.size.x.is_finite()
        && clipped.size.y.is_finite();
    if !finite || clipped.is_empty() || clipped.size.x <= 0.0 || clipped.size.y <= 0.0 {
        return Err(ClipboardScreenshotError::EmptyOrClippedOut);
    }
    Ok(clipped)
}

/// 按 `raster_scale` 将逻辑 ROI 换算为物理像素 ROI `[x, y, w, h]`。
///
/// 在调用 [`clamp_roi_physical`] **之前**先拦截 `x >= src_w || y >= src_h || w == 0 || h == 0`
/// 的越界或空矩形，防止 `clamp_roi_physical` 将其静默钳制为窗口边缘的 1px 条带；
/// 同时拦截超过 `MAX_CLIPBOARD_IMAGE_DIMENSION`（8192 px）的目标尺寸。
pub fn compute_physical_screenshot_roi(
    logical_roi: Rect,
    raster_scale: f32,
    src_extent: (u32, u32),
) -> Result<[u32; 4], ClipboardScreenshotError> {
    let (src_w, src_h) = src_extent;
    if !raster_scale.is_finite() || raster_scale <= 0.0 {
        return Err(ClipboardScreenshotError::EmptyOrClippedOut);
    }
    let finite = logical_roi.origin.x.is_finite()
        && logical_roi.origin.y.is_finite()
        && logical_roi.size.x.is_finite()
        && logical_roi.size.y.is_finite();
    if !finite || logical_roi.size.x <= 0.0 || logical_roi.size.y <= 0.0 {
        return Err(ClipboardScreenshotError::EmptyOrClippedOut);
    }

    let x0_f = (logical_roi.origin.x * raster_scale).floor().max(0.0);
    let y0_f = (logical_roi.origin.y * raster_scale).floor().max(0.0);
    let x1_f = ((logical_roi.origin.x + logical_roi.size.x) * raster_scale)
        .ceil()
        .max(0.0);
    let y1_f = ((logical_roi.origin.y + logical_roi.size.y) * raster_scale)
        .ceil()
        .max(0.0);

    let x = float_to_u32_saturating(x0_f);
    let y = float_to_u32_saturating(y0_f);
    let x1 = float_to_u32_saturating(x1_f);
    let y1 = float_to_u32_saturating(y1_f);
    let w = x1.saturating_sub(x);
    let h = y1.saturating_sub(y);

    // 必须在 clamp_roi_physical 之前拦截越界空矩形，避免静默裁出 1px 边条。
    if src_w == 0 || src_h == 0 || x >= src_w || y >= src_h || w == 0 || h == 0 {
        return Err(ClipboardScreenshotError::OutOfBounds {
            roi: [x, y, w, h],
            extent: src_extent,
        });
    }

    let clamped = clamp_roi_physical([x, y, w, h], src_extent).ok_or(
        ClipboardScreenshotError::OutOfBounds {
            roi: [x, y, w, h],
            extent: src_extent,
        },
    )?;

    if clamped[2] > MAX_CLIPBOARD_IMAGE_DIMENSION || clamped[3] > MAX_CLIPBOARD_IMAGE_DIMENSION {
        return Err(ClipboardScreenshotError::DimensionExceeded {
            width: clamped[2],
            height: clamped[3],
            max_dimension: MAX_CLIPBOARD_IMAGE_DIMENSION,
        });
    }

    Ok(clamped)
}

/// 将非负有限浮点值饱和转换为 `u32`。
#[inline]
fn float_to_u32_saturating(v: f32) -> u32 {
    if !v.is_finite() || v <= 0.0 {
        0
    } else if v >= u32::MAX as f32 {
        u32::MAX
    } else {
        v as u32
    }
}

/// 校验捕获纹理格式是否为受支持的 4 bpp RGBA/BGRA 颜色格式。
///
/// 返回 `Ok(true)` 表示需要执行 `BGRA -> RGBA` 通道交换，`Ok(false)` 表示已是 `RGBA8`；
/// 深度纹理与非 4 bpp HDR 格式（如 `R16G16B16A16_SFLOAT`）显式拒绝。
pub fn validate_supported_color_format(
    format: Format,
    is_depth: bool,
) -> Result<bool, ClipboardScreenshotError> {
    if is_depth {
        return Err(ClipboardScreenshotError::UnsupportedFormat(
            "depth attachment".to_owned(),
        ));
    }
    match format {
        Format::B8G8R8A8_SRGB | Format::B8G8R8A8_UNORM => Ok(true),
        Format::R8G8B8A8_SRGB | Format::R8G8B8A8_UNORM => Ok(false),
        other => Err(ClipboardScreenshotError::UnsupportedFormat(format!(
            "{other:?}"
        ))),
    }
}

/// 原地将紧密打包的 4 bpp BGRA8 缓冲交换为 RGBA8。
pub fn swap_bgra_to_rgba(bytes: &mut [u8]) -> Result<(), ClipboardScreenshotError> {
    if bytes.len() % 4 != 0 {
        return Err(ClipboardScreenshotError::UnsupportedFormat(format!(
            "buffer length {} is not divisible by 4",
            bytes.len()
        )));
    }
    for px in bytes.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    Ok(())
}

/// 从紧密打包的 RGBA8 全帧字节流中按物理 ROI `[x, y, w, h]` 裁剪出紧密 RGBA8 区域。
pub fn crop_rgba8_roi(
    full_rgba: &[u8],
    src_width: u32,
    src_height: u32,
    roi: [u32; 4],
) -> Result<Vec<u8>, ClipboardScreenshotError> {
    let [roi_x, roi_y, roi_w, roi_h] = roi;
    if src_width == 0
        || src_height == 0
        || roi_x >= src_width
        || roi_y >= src_height
        || roi_w == 0
        || roi_h == 0
        || roi_x.saturating_add(roi_w) > src_width
        || roi_y.saturating_add(roi_h) > src_height
    {
        return Err(ClipboardScreenshotError::OutOfBounds {
            roi,
            extent: (src_width, src_height),
        });
    }

    if roi_w > MAX_CLIPBOARD_IMAGE_DIMENSION || roi_h > MAX_CLIPBOARD_IMAGE_DIMENSION {
        return Err(ClipboardScreenshotError::DimensionExceeded {
            width: roi_w,
            height: roi_h,
            max_dimension: MAX_CLIPBOARD_IMAGE_DIMENSION,
        });
    }

    let expected_src_len = (src_width as usize)
        .checked_mul(src_height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or(ClipboardScreenshotError::PayloadTooLarge {
            bytes: usize::MAX,
            limit: MAX_CLIPBOARD_BYTES,
        })?;
    if full_rgba.len() != expected_src_len {
        return Err(ClipboardScreenshotError::CaptureFailed(format!(
            "source buffer length {} does not match {}x{}x4 ({})",
            full_rgba.len(),
            src_width,
            src_height,
            expected_src_len
        )));
    }

    let src_stride = (src_width as usize).saturating_mul(4);
    let dst_stride = (roi_w as usize).saturating_mul(4);
    let dst_len = dst_stride.checked_mul(roi_h as usize).ok_or(
        ClipboardScreenshotError::PayloadTooLarge {
            bytes: usize::MAX,
            limit: MAX_CLIPBOARD_BYTES,
        },
    )?;

    let mut cropped = Vec::with_capacity(dst_len);
    for row in 0..(roi_h as usize) {
        let start = (roi_y as usize + row)
            .saturating_mul(src_stride)
            .saturating_add((roi_x as usize).saturating_mul(4));
        let end = start.saturating_add(dst_stride);
        let slice = full_rgba
            .get(start..end)
            .ok_or(ClipboardScreenshotError::OutOfBounds {
                roi,
                extent: (src_width, src_height),
            })?;
        cropped.extend_from_slice(slice);
    }

    Ok(cropped)
}

/// 将 `RenderCaptureError` 映射为明确的 [`ClipboardScreenshotError`]。
fn map_capture_error(err: RenderCaptureError) -> ClipboardScreenshotError {
    match err {
        RenderCaptureError::CaptureAbortedResize => ClipboardScreenshotError::CaptureAbortedResize,
        RenderCaptureError::CaptureAbortedDeviceLost => {
            ClipboardScreenshotError::CaptureAbortedDeviceLost
        }
        other => ClipboardScreenshotError::CaptureFailed(other.to_string()),
    }
}

/// 将剪贴板写入错误字符串归类为 [`ClipboardScreenshotError`]，保留真实载荷字节数。
fn map_clipboard_error(err: String, payload_bytes: usize) -> ClipboardScreenshotError {
    let lower = err.to_ascii_lowercase();
    if lower.contains("too large") || lower.contains("exceeds") || lower.contains("limit") {
        ClipboardScreenshotError::PayloadTooLarge {
            bytes: payload_bytes,
            limit: MAX_CLIPBOARD_BYTES,
        }
    } else {
        ClipboardScreenshotError::ClipboardFailed(err)
    }
}

/// 校验双层代次变化并映射为对应的中止错误。
fn epoch_change_error(armed: DualLayerEpoch, current: DualLayerEpoch) -> ClipboardScreenshotError {
    if current.device_epoch != armed.device_epoch {
        ClipboardScreenshotError::CaptureAbortedDeviceLost
    } else {
        ClipboardScreenshotError::CaptureAbortedResize
    }
}

/// 判断节点是否为整页大滚动视图或根滚动容器（严禁作为右键截图回退目标）。
fn is_full_page_scroll_container(world: &UiWorld, id: NodeId, viewport: Vec2) -> bool {
    let data = world.node(id);
    let is_scroll = matches!(data.tag(), NodeTag::Scroll)
        || data.desc.has(NodeFlags::SCROLL_X)
        || data.desc.has(NodeFlags::SCROLL_Y);
    if !is_scroll {
        return false;
    }
    let rect = data.world_rect;
    let vp_area = (viewport.x * viewport.y).max(1.0);
    let node_area = (rect.size.x * rect.size.y).max(0.0);
    if node_area / vp_area >= 0.70
        || (viewport.x > 0.0
            && viewport.y > 0.0
            && rect.size.x >= viewport.x * 0.85
            && rect.size.y >= viewport.y * 0.85)
    {
        return true;
    }
    world.debug_meta(id).is_some_and(|meta| {
        let name = meta
            .role_name
            .as_deref()
            .or(meta.semantic_id.as_deref())
            .unwrap_or("");
        matches!(
            name,
            "PageScroll" | "MainScroll" | "ContentViewport" | "RootScroll"
        )
    })
}

/// 判断节点是否为明确的语义或控件容器边界（如 `Card` / `SettingsCard` / `Notice` / `InfoBar`）。
fn is_semantic_or_control_container(world: &UiWorld, id: NodeId) -> bool {
    let Some(meta) = world.debug_meta(id) else {
        return false;
    };
    meta.role_name
        .as_deref()
        .is_some_and(is_semantic_boundary_label)
        || meta
            .semantic_id
            .as_deref()
            .is_some_and(is_semantic_boundary_label)
}

/// 沿命中节点祖先链向上解析至首个语义/控件容器边界，严禁回退至窗口根容器或整页大滚动视图。
///
/// 若向上未找到合法容器边界（直接遇到窗口根或整页滚动视图），则停留在其下最后一个有效子块或命中节点自身。
#[must_use]
pub(crate) fn resolve_screenshot_target_node(
    world: &UiWorld,
    start_id: NodeId,
    viewport: Vec2,
) -> NodeId {
    let root = world.root();
    if start_id == root {
        return start_id;
    }
    let mut cur = start_id;
    for _ in 0..128 {
        let data = world.node(cur);
        if cur == root || data.parent == cur {
            break;
        }
        if is_full_page_scroll_container(world, cur, viewport) {
            break;
        }
        if is_semantic_or_control_container(world, cur) {
            return cur;
        }
        let parent = data.parent;
        if parent == cur || parent == root {
            break;
        }
        cur = parent;
    }
    // 防全屏溢出不变量：绝不回退至窗口根或整页滚动视图；若无语义容器边界，停留在命中节点自身。
    start_id
}

/// 判断语义标签或控件角色名是否匹配明确的语义/控件容器边界名称。
fn is_semantic_boundary_label(name: &str) -> bool {
    matches!(
        name,
        "Card"
            | "SettingsCard"
            | "SettingsExpander"
            | "Notice"
            | "InfoBar"
            | "Alert"
            | "Banner"
            | "Toast"
            | "Dialog"
            | "Panel"
            | "Section"
            | "Tile"
            | "ListItem"
            | "TreeItem"
            | "Toolbar"
            | "TabBar"
            | "TitleBar"
    )
}

/// 判断语义节点是否为整页大面积容器（严禁作为右键截图回退目标）。
fn is_full_page_semantics_rect(rect: Rect, viewport: Vec2) -> bool {
    let vp_area = (viewport.x * viewport.y).max(1.0);
    let node_area = (rect.size.x * rect.size.y).max(0.0);
    node_area / vp_area >= 0.70
        || (viewport.x > 0.0
            && viewport.y > 0.0
            && rect.size.x >= viewport.x * 0.85
            && rect.size.y >= viewport.y * 0.85)
}

/// 判定逻辑矩形在给定可见裁剪框下是否已完全不可见。
fn is_rect_clipped_out(screen_rect: Rect, visible_clip: Option<Rect>) -> bool {
    visible_clip.is_some_and(|clip| clip.is_empty() || screen_rect.intersect(&clip).is_empty())
}

/// 从 `DevToolsSnapshot` 提取指定 `key` 的 `(visible_clip, clipped_out)` 裁剪状态。
fn snapshot_clip_state_for_key(
    snapshot: Option<&DevToolsSnapshot>,
    key: u64,
    screen_rect: Rect,
) -> (Option<Rect>, bool) {
    let visible_clip = snapshot
        .and_then(|snap| {
            snap.selected
                .as_ref()
                .filter(|sel| sel.key == key)
                .map(|sel| sel.clip_rect)
                .or_else(|| {
                    snap.nodes
                        .iter()
                        .find(|item| item.key == key)
                        .map(|item| item.clip_rect)
                })
        })
        .flatten();
    (visible_clip, is_rect_clipped_out(screen_rect, visible_clip))
}

/// 从 `DevToolsSnapshot` 或 `Semantics` 解析指定 `key` 的投影几何 `(screen_rect, visible_clip, clipped_out)`。
fn resolve_projected_node_geometry_from_sources(
    snapshot: Option<&DevToolsSnapshot>,
    semantics: &unbound_a11y::Semantics,
    key: u64,
) -> Option<(Rect, Option<Rect>, bool)> {
    if let Some(snap) = snapshot {
        if let Some(selected) = snap.selected.as_ref().filter(|sel| sel.key == key) {
            let screen_rect = selected.box_model.border_rect;
            let visible_clip = selected.clip_rect;
            if !screen_rect.is_empty() {
                return Some((
                    screen_rect,
                    visible_clip,
                    is_rect_clipped_out(screen_rect, visible_clip),
                ));
            }
        }
        if let Some(node) = snap.nodes.iter().find(|item| item.key == key) {
            let screen_rect = node.world_rect;
            let visible_clip = node.clip_rect;
            if !screen_rect.is_empty() {
                return Some((
                    screen_rect,
                    visible_clip,
                    is_rect_clipped_out(screen_rect, visible_clip),
                ));
            }
        }
    }
    let sem_node = semantics.get(key)?;
    if sem_node.bounds.is_empty() {
        return None;
    }
    Some((sem_node.bounds, None, false))
}

/// 面向右键菜单「复制截图」的非 `UiWorld` 节点几何解析：
/// - 若 `node_key` 存在于 `Semantics` 中，严守根节点与整页大面积防全屏溢出守卫——
///   被拒绝时**严禁**回退到未检查防溢出的 `DevToolsSnapshot` 几何。
/// - 命中合法语义容器边界 `target_key` 后，优先从 `DevToolsSnapshot` 查找该 `target_key` 的
///   `visible_clip` 与 `clipped_out`（无记录时按 `(None, false)` 兜底）。
/// - 仅当 `node_key` 不在 `Semantics` 中时，才查询 `DevToolsSnapshot` 并同步执行防全屏溢出拦截。
fn resolve_non_world_context_menu_screenshot_geometry(
    semantics: &unbound_a11y::Semantics,
    snapshot: Option<&DevToolsSnapshot>,
    node_key: u64,
    viewport: Vec2,
) -> Option<(Rect, Option<Rect>, bool)> {
    if semantics.get(node_key).is_some() {
        let (target_key, screen_rect) =
            resolve_semantics_screenshot_target(semantics, node_key, viewport)?;
        let (visible_clip, clipped_out) =
            snapshot_clip_state_for_key(snapshot, target_key, screen_rect);
        return Some((screen_rect, visible_clip, clipped_out));
    }
    let (screen_rect, visible_clip, clipped_out) =
        resolve_projected_node_geometry_from_sources(snapshot, semantics, node_key)?;
    if node_key == semantics.root() || is_full_page_semantics_rect(screen_rect, viewport) {
        return None;
    }
    Some((screen_rect, visible_clip, clipped_out))
}

/// 在 `Semantics` 树中沿祖先链解析非 `UiWorld` 节点的截图容器边界 `(target_key, bounds)`（防全屏溢出）。
fn resolve_semantics_screenshot_target(
    semantics: &unbound_a11y::Semantics,
    start_key: u64,
    viewport: Vec2,
) -> Option<(u64, Rect)> {
    let root = semantics.root();
    if start_key == root {
        return None;
    }
    let start_node = semantics.get(start_key)?;
    if start_node.bounds.is_empty() || is_full_page_semantics_rect(start_node.bounds, viewport) {
        return None;
    }
    let mut cur = Some(start_key);
    for _ in 0..128 {
        let Some(id) = cur else {
            break;
        };
        if id == root {
            break;
        }
        let Some(node) = semantics.get(id) else {
            break;
        };
        if node.bounds.is_empty() || is_full_page_semantics_rect(node.bounds, viewport) {
            break;
        }
        if is_semantic_boundary_label(&node.label)
            || node.tags.iter().any(|tag| is_semantic_boundary_label(tag))
        {
            return Some((id, node.bounds));
        }
        cur = semantics.parent_of(id);
    }
    Some((start_key, start_node.bounds))
}

/// 在 `Semantics` 树中按点击坐标寻找最小非空非根非整页节点，并解析至容器边界 `(target_key, bounds)`。
fn resolve_semantics_screenshot_target_at(
    semantics: &unbound_a11y::Semantics,
    pos: Vec2,
    viewport: Vec2,
) -> Option<(u64, Rect)> {
    let root = semantics.root();
    let mut best: Option<(u64, i32, f32)> = None;
    for (id, node) in semantics.iter() {
        if id == root || node.bounds.is_empty() || !node.bounds.contains_point(pos) {
            continue;
        }
        if is_full_page_semantics_rect(node.bounds, viewport) {
            continue;
        }
        let area = node.bounds.size.x * node.bounds.size.y;
        let replace = match best {
            None => true,
            Some((_, prev_z, prev_area)) => {
                node.z_index > prev_z || (node.z_index == prev_z && area < prev_area)
            }
        };
        if replace {
            best = Some((id, node.z_index, area));
        }
    }
    best.and_then(|(id, _, _)| resolve_semantics_screenshot_target(semantics, id, viewport))
}

impl<A: Application> AppRuntime<A> {
    /// 返回当前生效的宿主右键菜单截图策略。
    #[must_use]
    pub const fn context_menu_screenshot_policy(&self) -> ContextMenuScreenshotPolicy {
        self.context_menu_screenshot_policy
    }

    /// 设置宿主右键菜单截图策略（`FollowDevTools` / `Always` / `Disabled`）。
    pub fn set_context_menu_screenshot_policy(&mut self, policy: ContextMenuScreenshotPolicy) {
        let changed = self.context_menu_screenshot_policy != policy;
        self.context_menu_screenshot_policy = policy;
        self.ctx.context_menu_screenshot_policy = policy;
        if changed {
            self.force_rebuild = true;
            self.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
        }
    }

    /// 从当前 `DevToolsSnapshot` / `selected_detail` / `Semantics` 解析非 `UiWorld` 投影树节点的
    /// `(screen_rect, visible_clip, clipped_out)` 几何信息，供组件截图与右键截图回退使用。
    #[must_use]
    pub(crate) fn resolve_projected_node_screenshot_geometry(
        &self,
        key: u64,
    ) -> Option<(Rect, Option<Rect>, bool)> {
        resolve_projected_node_geometry_from_sources(
            self.inspector.last_snapshot(),
            self.semantics(),
            key,
        )
    }

    /// 宿主右键菜单「复制截图」入口：按点击坐标拾取节点，沿祖先链解析至首个语义/控件容器边界后发起两帧纯净捕获。
    pub fn request_context_menu_screenshot_at(
        &mut self,
        pos: Vec2,
    ) -> Result<(), ClipboardScreenshotError> {
        let scroll_offsets = self.collect_scroll_offsets();
        let geometry = inspector::NodeScreenGeometry::compute(&self.world, &scroll_offsets);
        // 菜单打开在右键坐标处时，当前帧热区仍包含菜单面板与菜单项；先剔除活跃上下文菜单热区再穿透拾取底层目标节点。
        let picked_key = if self.active_context_menus.is_empty() {
            self.inspector.pick_page_node_key(
                &self.world,
                self.router.regions(),
                pos,
                self.last_host_offset,
                &geometry,
            )
        } else {
            let filtered_regions: Vec<unbound_input::HitRegion> = self
                .router
                .regions()
                .iter()
                .filter(|region| {
                    let node = region.node;
                    let is_menu_owner = self.overlay_hit_owners.get(&node).is_some_and(|owner| {
                        self.active_context_menus
                            .iter()
                            .any(|m| m.owner_key == *owner)
                    });
                    if is_menu_owner {
                        return false;
                    }
                    !self.active_context_menus.iter().any(|menu| {
                        node == menu.root_panel_key
                            || node == menu.owner_key
                            || menu.levels.iter().any(|lvl| {
                                node == lvl.panel_key
                                    || (0..lvl.items.len()).any(|idx| {
                                        node == unbound_widgets::menu_item_node(lvl.panel_key, idx)
                                    })
                            })
                    })
                })
                .cloned()
                .collect();
            self.inspector.pick_page_node_key(
                &self.world,
                &filtered_regions,
                pos,
                self.last_host_offset,
                &geometry,
            )
        };
        let Some(node_key) = picked_key else {
            if let Some((target_key, screen_rect)) =
                resolve_semantics_screenshot_target_at(self.semantics(), pos, self.ctx.viewport)
            {
                let (visible_clip, clipped_out) = snapshot_clip_state_for_key(
                    self.inspector.last_snapshot(),
                    target_key,
                    screen_rect,
                );
                return self.request_region_screenshot_with_clip_state(
                    screen_rect,
                    visible_clip,
                    clipped_out,
                );
            }
            let err =
                ClipboardScreenshotError::NodeNotFound(format!("({:.1}, {:.1})", pos.x, pos.y));
            self.record_clipboard_screenshot_feedback(Err(err.clone()));
            return Err(err);
        };
        if let Some(hit_id) = self.world.find_key(node_key) {
            let target_id = resolve_screenshot_target_node(&self.world, hit_id, self.ctx.viewport);
            return self.request_node_screenshot(target_id);
        }
        if let Some((screen_rect, visible_clip, clipped_out)) =
            resolve_non_world_context_menu_screenshot_geometry(
                self.semantics(),
                self.inspector.last_snapshot(),
                node_key,
                self.ctx.viewport,
            )
        {
            return self.request_region_screenshot_with_clip_state(
                screen_rect,
                visible_clip,
                clipped_out,
            );
        }
        let err = ClipboardScreenshotError::NodeNotFound(format!("{node_key:#x}"));
        self.record_clipboard_screenshot_feedback(Err(err.clone()));
        Err(err)
    }

    /// 发起基于逻辑矩形与可见裁剪框的两帧隔离异步区域截图。
    ///
    /// Frame N 仅校验裁剪非空、记录待处理槽位、关闭右键菜单并请求重绘，绝不武装 GPU 捕获。
    pub fn request_region_screenshot(
        &mut self,
        screen_rect: Rect,
        visible_clip: Option<Rect>,
    ) -> Result<(), ClipboardScreenshotError> {
        self.request_region_screenshot_with_clip_state(screen_rect, visible_clip, false)
    }

    /// 发起携带 `clipped_out` 标志的区域截图请求。
    pub fn request_region_screenshot_with_clip_state(
        &mut self,
        screen_rect: Rect,
        visible_clip: Option<Rect>,
        clipped_out: bool,
    ) -> Result<(), ClipboardScreenshotError> {
        let logical_roi =
            match resolve_logical_screenshot_roi(screen_rect, visible_clip, clipped_out) {
                Ok(roi) => roi,
                Err(err) => {
                    self.record_clipboard_screenshot_feedback(Err(err.clone()));
                    return Err(err);
                }
            };

        let raster_scale = self.ctx.effective_scale().max(0.0);
        let armed_epoch = self.render_captures.epoch();
        self.pending_clipboard_screenshot = Some(PendingClipboardScreenshot {
            logical_roi,
            raster_scale,
            armed_epoch,
            stage: ClipboardScreenshotStage::WaitingMenuDismiss,
        });
        self.dismiss_menus_for_screenshot();
        self.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
        self.force_rebuild = true;
        Ok(())
    }

    /// 基于当前帧 `NodeScreenGeometry` 对指定 `NodeId` 发起两帧隔离异步节点截图。
    pub fn request_node_screenshot(
        &mut self,
        node_id: NodeId,
    ) -> Result<(), ClipboardScreenshotError> {
        let scroll_offsets = self.collect_scroll_offsets();
        let screen_geometry = inspector::NodeScreenGeometry::compute(&self.world, &scroll_offsets);
        let Some(entry) = screen_geometry.get(node_id) else {
            let err = ClipboardScreenshotError::NodeNotFound(format!("{node_id:?}"));
            self.record_clipboard_screenshot_feedback(Err(err.clone()));
            return Err(err);
        };
        self.request_region_screenshot_with_clip_state(
            entry.screen_rect,
            entry.visible_clip,
            entry.clipped_out,
        )
    }

    /// 当前是否存在待处理的区域截图任务。
    #[must_use]
    pub fn has_pending_clipboard_screenshot(&self) -> bool {
        self.pending_clipboard_screenshot.is_some()
    }

    /// 只读查询当前挂起的区域截图槽位。
    #[must_use]
    pub fn pending_clipboard_screenshot(&self) -> Option<&PendingClipboardScreenshot> {
        self.pending_clipboard_screenshot.as_ref()
    }

    /// 只读查询最近一次区域截图的结果状态（成功时为物理像素 `(width, height)`）。
    #[must_use]
    pub fn last_clipboard_screenshot_feedback(
        &self,
    ) -> Option<&Result<(u32, u32), ClipboardScreenshotError>> {
        self.last_clipboard_screenshot_feedback.as_ref()
    }

    /// 主动取消当前挂起的区域截图槽位。
    pub fn cancel_pending_clipboard_screenshot(&mut self) {
        self.pending_clipboard_screenshot = None;
    }

    /// 推进两帧隔离截图状态机的武装前阶段（可在无头单测中直接调用）。
    ///
    /// 返回 `true` 表示本轮修改了状态或发起了捕获武装/中止。
    pub fn advance_clipboard_screenshot_state(
        &mut self,
        renderability: WindowRenderability,
        now: Instant,
    ) -> bool {
        let Some(mut pending) = self.pending_clipboard_screenshot.take() else {
            return false;
        };

        // 检查双层代次是否已变化（Resize / DeviceLost）。
        let current_epoch = self.render_captures.epoch();
        if current_epoch != pending.armed_epoch {
            let err = epoch_change_error(pending.armed_epoch, current_epoch);
            self.record_clipboard_screenshot_feedback(Err(err));
            return true;
        }

        match pending.stage {
            ClipboardScreenshotStage::WaitingMenuDismiss => {
                // Frame N 收尾仅推进到 ReadyToArm，绝不在本帧武装捕获。
                pending.stage = ClipboardScreenshotStage::ReadyToArm;
                self.pending_clipboard_screenshot = Some(pending);
                self.dirty |= DirtyFlags::PAINT;
                self.force_rebuild = true;
                true
            }
            ClipboardScreenshotStage::ReadyToArm => {
                // 若当前已武装含 DevTools 叠层的捕获请求，绝不合流，延后至下一空闲帧。
                if self.render_captures.is_armed_with_devtools() {
                    self.pending_clipboard_screenshot = Some(pending);
                    self.dirty |= DirtyFlags::PAINT;
                    return false;
                }
                let (tx, rx) = std::sync::mpsc::channel();
                let req = RenderCaptureRequest {
                    mode: unbound_gpu::CaptureMode::Inspect,
                    include_devtools: false,
                    timeout_ms: DEFAULT_CLIPBOARD_SCREENSHOT_TIMEOUT_MS,
                };
                match self
                    .render_captures
                    .request_capture(req, renderability, false, now, Some(tx))
                {
                    Ok(outcome) => {
                        pending.armed_epoch = self.render_captures.epoch();
                        pending.stage = ClipboardScreenshotStage::WaitingReadback { rx };
                        self.pending_clipboard_screenshot = Some(pending);
                        if outcome.needs_redraw {
                            self.dirty |= DirtyFlags::PAINT;
                            self.force_rebuild = true;
                        }
                        true
                    }
                    Err(err) => {
                        self.record_clipboard_screenshot_feedback(Err(map_capture_error(err)));
                        true
                    }
                }
            }
            ClipboardScreenshotStage::WaitingReadback { .. } => {
                self.pending_clipboard_screenshot = Some(pending);
                false
            }
        }
    }

    /// 轮询并收口挂起的区域截图任务（与 `poll_pending_frame_export` 同层调用）。
    pub fn poll_pending_clipboard_screenshot(
        &mut self,
        renderer: &mut unbound_gpu::Renderer,
    ) -> bool {
        if self.pending_clipboard_screenshot.is_none() {
            return false;
        }
        let scale = self.ctx.effective_scale().max(0.0);
        let phys_w = float_to_u32_saturating((self.ctx.viewport.x * scale).round());
        let phys_h = float_to_u32_saturating((self.ctx.viewport.y * scale).round());
        let renderability = WindowRenderability::renderable(phys_w, phys_h);

        let advanced = self.advance_clipboard_screenshot_state(renderability, Instant::now());
        let Some(pending) = self.pending_clipboard_screenshot.take() else {
            return advanced;
        };

        let ClipboardScreenshotStage::WaitingReadback { rx } = pending.stage else {
            self.pending_clipboard_screenshot = Some(pending);
            return advanced;
        };

        match rx.try_recv() {
            Ok(Ok(capture_id)) => {
                let res = self.finalize_clipboard_screenshot(
                    renderer,
                    capture_id,
                    pending.logical_roi,
                    pending.raster_scale,
                    pending.armed_epoch,
                );
                self.record_clipboard_screenshot_feedback(res);
                true
            }
            Ok(Err(err)) => {
                self.record_clipboard_screenshot_feedback(Err(map_capture_error(err)));
                true
            }
            Err(TryRecvError::Empty) => {
                self.pending_clipboard_screenshot = Some(PendingClipboardScreenshot {
                    logical_roi: pending.logical_roi,
                    raster_scale: pending.raster_scale,
                    armed_epoch: pending.armed_epoch,
                    stage: ClipboardScreenshotStage::WaitingReadback { rx },
                });
                advanced
            }
            Err(TryRecvError::Disconnected) => {
                let current_epoch = self.render_captures.epoch();
                let err = if current_epoch != pending.armed_epoch {
                    epoch_change_error(pending.armed_epoch, current_epoch)
                } else {
                    ClipboardScreenshotError::CaptureFailed(
                        "capture channel disconnected".to_owned(),
                    )
                };
                self.record_clipboard_screenshot_feedback(Err(err));
                true
            }
        }
    }

    /// 校验代次与像素格式，裁剪物理 ROI 并写入剪贴板。
    fn finalize_clipboard_screenshot(
        &mut self,
        renderer: &mut unbound_gpu::Renderer,
        capture_id: u64,
        logical_roi: Rect,
        raster_scale: f32,
        armed_epoch: DualLayerEpoch,
    ) -> Result<(u32, u32), ClipboardScreenshotError> {
        let Some(stored) = self.render_captures.peek(capture_id) else {
            return Err(ClipboardScreenshotError::CaptureFailed(format!(
                "capture {capture_id} is no longer available"
            )));
        };
        if stored.result.capture.epoch != armed_epoch {
            return Err(ClipboardScreenshotError::EpochMismatch);
        }
        let Some(tex) = stored.result.rt_textures.first() else {
            return Err(ClipboardScreenshotError::MissingFinalColor);
        };
        // BGRA -> RGBA 通道交换由下方 `readback_captured_texture_to_rgba8` 统一完成。
        validate_supported_color_format(tex.meta.format, tex.meta.is_depth)?;
        let roi = compute_physical_screenshot_roi(
            logical_roi,
            raster_scale,
            (tex.meta.width, tex.meta.height),
        )?;
        let (src_w, src_h, full_rgba) =
            crate::devtools_host::readback_captured_texture_to_rgba8(&renderer.gpu, tex)
                .map_err(ClipboardScreenshotError::CaptureFailed)?;
        let cropped = crop_rgba8_roi(&full_rgba, src_w, src_h, roi)?;
        let width = roi[2];
        let height = roi[3];
        let payload_bytes = cropped.len();
        self.try_clipboard_set_image_rgba(width, height, &cropped)
            .map_err(|err| map_clipboard_error(err, payload_bytes))?;
        Ok((width, height))
    }

    /// 关闭宿主内置文本右键菜单与 DevTools 右键菜单，避免入镜。
    fn dismiss_menus_for_screenshot(&mut self) {
        self.builtin_text_context_menu = None;
        self.active_context_menus.clear();
        self.inspector.devtools_mut().close_context_menu();
    }

    /// 记录截图结果并向 DevTools toast 推送本地化提示。
    pub(crate) fn record_clipboard_screenshot_feedback(
        &mut self,
        result: Result<(u32, u32), ClipboardScreenshotError>,
    ) {
        let strings = DevToolsStrings::for_locale(self.inspector.devtools().locale);
        let msg = match &result {
            Ok((w, h)) => format!("{}: {w}x{h}", strings.copy_screenshot),
            Err(err) => format!("{}: {err}", strings.copy_screenshot),
        };
        self.inspector.devtools_mut().frame.toast = Some((msg, 240));
        let _ = self.mark_devtools_paint();
        self.last_clipboard_screenshot_feedback = Some(result);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AppContext, AppEvent, Application, EventOutcome};
    use unbound_math::Vec2;
    use unbound_platform::{ClipboardError, MemoryClipboard};

    struct DummyApp;

    impl Application for DummyApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, _view: &mut crate::ViewBuilder<'_>) {}
    }

    fn make_runtime() -> AppRuntime<DummyApp> {
        let mut rt = AppRuntime::new(DummyApp, Vec2::new(640.0, 480.0));
        rt.set_clipboard(Box::new(MemoryClipboard::new()));
        rt
    }

    #[test]
    fn context_and_runtime_image_clipboard_round_trip() {
        let rt = make_runtime();
        let rgba: Vec<u8> = vec![
            255, 0, 0, 255, // red
            0, 255, 0, 255, // green
            0, 0, 255, 255, // blue
            255, 255, 255, 128, // white semi
        ];

        assert_eq!(rt.try_clipboard_get_image_rgba(), Ok(None));
        assert_eq!(rt.try_clipboard_set_image_rgba(2, 2, &rgba), Ok(()));
        assert_eq!(
            rt.context().try_clipboard_get_image_rgba(),
            Ok(Some((2, 2, rgba.clone())))
        );
        assert_eq!(rt.try_clipboard_get_image_rgba(), Ok(Some((2, 2, rgba))));

        // 错误维度应显式返回错误。
        assert!(rt.try_clipboard_set_image_rgba(2, 2, &[1, 2, 3]).is_err());
        assert!(
            rt.context()
                .try_clipboard_set_image_rgba(0, 1, &[])
                .is_err()
        );
    }

    #[test]
    fn context_and_runtime_image_clipboard_propagates_unavailable_error() {
        struct UnavailableClipboard;

        impl unbound_platform::ClipboardProvider for UnavailableClipboard {
            fn read_text(&mut self) -> Result<Option<String>, ClipboardError> {
                Err(ClipboardError::Unavailable)
            }
            fn write_text(&mut self, _text: &str) -> Result<(), ClipboardError> {
                Err(ClipboardError::Unavailable)
            }
            fn clear(&mut self) -> Result<(), ClipboardError> {
                Err(ClipboardError::Unavailable)
            }
        }

        let mut rt = make_runtime();
        rt.set_clipboard(Box::new(UnavailableClipboard));
        assert!(rt.try_clipboard_get_image_rgba().is_err());
        assert!(
            rt.try_clipboard_set_image_rgba(1, 1, &[0, 0, 0, 255])
                .is_err()
        );
    }

    #[test]
    fn resolve_logical_roi_fast_fails_when_clipped_out_or_empty() {
        let mut rt = make_runtime();
        let rect = Rect::new(10.0, 20.0, 100.0, 50.0);
        let disjoint_clip = Rect::new(200.0, 200.0, 50.0, 50.0);

        assert_eq!(
            rt.request_region_screenshot_with_clip_state(rect, None, true),
            Err(ClipboardScreenshotError::EmptyOrClippedOut)
        );
        assert!(!rt.has_pending_clipboard_screenshot());

        assert_eq!(
            rt.request_region_screenshot(rect, Some(disjoint_clip)),
            Err(ClipboardScreenshotError::EmptyOrClippedOut)
        );
        assert!(!rt.has_pending_clipboard_screenshot());

        let zero_rect = Rect::new(10.0, 20.0, 0.0, 50.0);
        assert_eq!(
            rt.request_region_screenshot(zero_rect, None),
            Err(ClipboardScreenshotError::EmptyOrClippedOut)
        );
        assert!(!rt.has_pending_clipboard_screenshot());
        assert_eq!(
            rt.last_clipboard_screenshot_feedback(),
            Some(&Err(ClipboardScreenshotError::EmptyOrClippedOut))
        );
    }

    #[test]
    fn compute_physical_roi_intercepts_out_of_bounds_before_clamping() {
        // 完全越界必须报错，严禁被 clamp_roi_physical 静默钳成 1px 边条。
        let out_rect = Rect::new(200.0, 10.0, 40.0, 30.0);
        let err = compute_physical_screenshot_roi(out_rect, 2.0, (320, 240));
        assert_eq!(
            err,
            Err(ClipboardScreenshotError::OutOfBounds {
                roi: [400, 20, 80, 60],
                extent: (320, 240),
            })
        );

        // DPI 缩放下正确向上/向下取整并保留可见子集。
        let partial = Rect::new(10.25, 20.5, 50.0, 40.0);
        let ok = compute_physical_screenshot_roi(partial, 2.0, (320, 240));
        assert_eq!(ok, Ok([20, 41, 101, 80]));

        // 尺寸超过 8192 px 必须显式报错。
        let huge = Rect::new(0.0, 0.0, 4200.0, 100.0);
        let err_dim = compute_physical_screenshot_roi(huge, 2.0, (10000, 10000));
        assert_eq!(
            err_dim,
            Err(ClipboardScreenshotError::DimensionExceeded {
                width: 8400,
                height: 200,
                max_dimension: MAX_CLIPBOARD_IMAGE_DIMENSION,
            })
        );
    }

    #[test]
    fn format_validation_and_bgra_crop() {
        assert_eq!(
            validate_supported_color_format(Format::B8G8R8A8_SRGB, false),
            Ok(true)
        );
        assert_eq!(
            validate_supported_color_format(Format::B8G8R8A8_UNORM, false),
            Ok(true)
        );
        assert_eq!(
            validate_supported_color_format(Format::R8G8B8A8_SRGB, false),
            Ok(false)
        );
        assert_eq!(
            validate_supported_color_format(Format::R8G8B8A8_UNORM, false),
            Ok(false)
        );
        // 显式拒绝 HDR 8 bpp 与深度格式。
        assert!(matches!(
            validate_supported_color_format(Format::R16G16B16A16_SFLOAT, false),
            Err(ClipboardScreenshotError::UnsupportedFormat(_))
        ));
        assert!(matches!(
            validate_supported_color_format(Format::R8G8B8A8_UNORM, true),
            Err(ClipboardScreenshotError::UnsupportedFormat(_))
        ));

        // 3x2 BGRA 图，裁剪 [1, 1, 2, 1]。
        let mut src = vec![
            0, 0, 0, 255, 1, 2, 3, 255, 4, 5, 6, 255, // row 0
            7, 8, 9, 255, 10, 20, 30, 200, 40, 50, 60, 255, // row 1
        ];
        assert_eq!(swap_bgra_to_rgba(&mut src), Ok(()));
        let cropped = crop_rgba8_roi(&src, 3, 2, [1, 1, 2, 1]);
        assert_eq!(cropped, Ok(vec![30, 20, 10, 200, 60, 50, 40, 255]));
    }

    #[test]
    fn two_frame_state_machine_and_devtools_deferral() {
        let mut rt = make_runtime();
        let rect = Rect::new(10.0, 10.0, 80.0, 40.0);
        let renderability = WindowRenderability::renderable(640, 480);
        let now = Instant::now();

        // Frame N：发起请求绝不武装捕获。
        assert_eq!(rt.request_region_screenshot(rect, None), Ok(()));
        assert!(rt.has_pending_clipboard_screenshot());
        assert!(!rt.render_captures().is_armed());
        assert!(matches!(
            rt.pending_clipboard_screenshot().map(|p| &p.stage),
            Some(ClipboardScreenshotStage::WaitingMenuDismiss)
        ));

        // Frame N 结束推进到 ReadyToArm，仍不武装捕获。
        assert!(rt.advance_clipboard_screenshot_state(renderability, now));
        assert!(!rt.render_captures().is_armed());
        assert!(matches!(
            rt.pending_clipboard_screenshot().map(|p| &p.stage),
            Some(ClipboardScreenshotStage::ReadyToArm)
        ));

        // 模拟并发已武装 include_devtools: true 请求：必须延后，绝不合流。
        let dt_req = RenderCaptureRequest {
            mode: unbound_gpu::CaptureMode::Inspect,
            include_devtools: true,
            timeout_ms: 3000,
        };
        assert!(
            rt.render_captures_mut()
                .request_capture(dt_req, renderability, true, now, None)
                .is_ok()
        );
        assert!(rt.render_captures().is_armed_with_devtools());
        assert!(!rt.advance_clipboard_screenshot_state(renderability, now));
        assert!(matches!(
            rt.pending_clipboard_screenshot().map(|p| &p.stage),
            Some(ClipboardScreenshotStage::ReadyToArm)
        ));

        // Resize 递增 surface_epoch，旧槽位必须显式中止。
        let _ = rt.render_captures_mut().on_surface_resized();
        assert!(rt.advance_clipboard_screenshot_state(renderability, now));
        assert!(!rt.has_pending_clipboard_screenshot());
        assert_eq!(
            rt.last_clipboard_screenshot_feedback(),
            Some(&Err(ClipboardScreenshotError::CaptureAbortedResize))
        );

        // 重新发起并在无冲突下完成两帧武装。
        assert_eq!(rt.request_region_screenshot(rect, None), Ok(()));
        assert!(rt.advance_clipboard_screenshot_state(renderability, now));
        assert!(rt.advance_clipboard_screenshot_state(renderability, now));
        assert!(rt.render_captures().is_armed());
        assert!(!rt.render_captures().is_armed_with_devtools());
        assert!(matches!(
            rt.pending_clipboard_screenshot().map(|p| &p.stage),
            Some(ClipboardScreenshotStage::WaitingReadback { .. })
        ));
    }

    #[test]
    fn device_lost_aborts_pending_screenshot() {
        let mut rt = make_runtime();
        let rect = Rect::new(5.0, 5.0, 40.0, 40.0);
        let renderability = WindowRenderability::renderable(640, 480);
        let now = Instant::now();

        assert_eq!(rt.request_region_screenshot(rect, None), Ok(()));
        let _ = rt.render_captures_mut().on_device_lost(None);
        assert!(rt.advance_clipboard_screenshot_state(renderability, now));
        assert!(!rt.has_pending_clipboard_screenshot());
        assert_eq!(
            rt.last_clipboard_screenshot_feedback(),
            Some(&Err(ClipboardScreenshotError::CaptureAbortedDeviceLost))
        );
    }

    #[test]
    fn payload_too_large_error_is_mapped_explicitly() {
        let payload_bytes = MAX_CLIPBOARD_BYTES + 1;
        let mapped = map_clipboard_error(
            ClipboardError::TooLarge {
                bytes: payload_bytes,
                limit: MAX_CLIPBOARD_BYTES,
            }
            .to_string(),
            payload_bytes,
        );
        assert_eq!(
            mapped,
            ClipboardScreenshotError::PayloadTooLarge {
                bytes: payload_bytes,
                limit: MAX_CLIPBOARD_BYTES,
            }
        );
    }

    #[test]
    fn context_menu_screenshot_policy_matrix_matches_devtools_policy() {
        use unbound_devtools::DevToolsPolicy;

        assert_eq!(
            ContextMenuScreenshotPolicy::default(),
            ContextMenuScreenshotPolicy::FollowDevTools
        );
        // FollowDevTools 仅在 DevToolsPolicy::Enabled 时注入，严守 ADR-0074 默认门控。
        assert!(
            ContextMenuScreenshotPolicy::FollowDevTools
                .injects_context_menu_item(DevToolsPolicy::Enabled)
        );
        assert!(
            !ContextMenuScreenshotPolicy::FollowDevTools
                .injects_context_menu_item(DevToolsPolicy::HotkeyOnly)
        );
        assert!(
            !ContextMenuScreenshotPolicy::FollowDevTools
                .injects_context_menu_item(DevToolsPolicy::Disabled)
        );

        // Always 在全部 DevToolsPolicy 态下均注入。
        for policy in [
            DevToolsPolicy::Enabled,
            DevToolsPolicy::HotkeyOnly,
            DevToolsPolicy::Disabled,
        ] {
            assert!(ContextMenuScreenshotPolicy::Always.injects_context_menu_item(policy));
            assert!(!ContextMenuScreenshotPolicy::Disabled.injects_context_menu_item(policy));
        }
    }

    #[test]
    fn resolve_screenshot_target_stops_at_first_semantic_card_boundary() {
        let mut world = UiWorld::new();
        let root = world.root();
        let loc = core::panic::Location::caller();
        let viewport = Vec2::new(1280.0, 720.0);

        let page_scroll = world.insert(
            root,
            unbound_abi::RawNodeDesc::container()
                .size(1280.0, 720.0)
                .flags(NodeFlags::SCROLL_Y | NodeFlags::CLIP),
            loc,
        );
        world.node_mut(page_scroll).world_rect = Rect::new(0.0, 0.0, 1280.0, 720.0);

        let card = world.insert(
            page_scroll,
            unbound_abi::RawNodeDesc::container().size(320.0, 120.0),
            loc,
        );
        world.node_mut(card).world_rect = Rect::new(40.0, 40.0, 320.0, 120.0);
        world.set_debug_meta(card, unbound_world::NodeDebugMeta::new("SettingsCard"));

        let label = world.insert(
            card,
            unbound_abi::RawNodeDesc::text().size(180.0, 20.0),
            loc,
        );
        world.node_mut(label).world_rect = Rect::new(56.0, 60.0, 180.0, 20.0);

        assert_eq!(
            resolve_screenshot_target_node(&world, label, viewport),
            card
        );
        assert_eq!(resolve_screenshot_target_node(&world, card, viewport), card);
    }

    #[test]
    fn resolve_screenshot_target_never_escalates_to_root_or_full_page_scroll() {
        let mut world = UiWorld::new();
        let root = world.root();
        let loc = core::panic::Location::caller();
        let viewport = Vec2::new(1280.0, 720.0);

        let page_scroll = world.insert(
            root,
            unbound_abi::RawNodeDesc::container()
                .size(1280.0, 720.0)
                .flags(NodeFlags::SCROLL_Y | NodeFlags::CLIP),
            loc,
        );
        world.node_mut(page_scroll).world_rect = Rect::new(0.0, 0.0, 1280.0, 720.0);

        let plain_wrapper = world.insert(
            page_scroll,
            unbound_abi::RawNodeDesc::container().size(400.0, 60.0),
            loc,
        );
        world.node_mut(plain_wrapper).world_rect = Rect::new(20.0, 20.0, 400.0, 60.0);

        let leaf_text = world.insert(
            plain_wrapper,
            unbound_abi::RawNodeDesc::text().size(120.0, 20.0),
            loc,
        );
        world.node_mut(leaf_text).world_rect = Rect::new(32.0, 32.0, 120.0, 20.0);

        let resolved = resolve_screenshot_target_node(&world, leaf_text, viewport);
        assert_ne!(resolved, root);
        assert_ne!(resolved, page_scroll);
        assert_eq!(resolved, leaf_text);
    }

    #[test]
    fn semantics_screenshot_fallback_resolves_boundary_and_blocks_root_or_full_page() {
        let mut sem = unbound_a11y::Semantics::new(1);
        let viewport = Vec2::new(1280.0, 720.0);
        let page_rect = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let card_rect = Rect::new(40.0, 40.0, 320.0, 120.0);
        let label_rect = Rect::new(56.0, 60.0, 180.0, 20.0);

        sem.upsert(
            1,
            unbound_a11y::A11yNode::new(accesskit::Role::Window, "Root", page_rect),
        );
        sem.upsert(
            10,
            unbound_a11y::A11yNode::new(accesskit::Role::Group, "SettingsCard", card_rect),
        );
        sem.upsert(
            11,
            unbound_a11y::A11yNode::static_text("Projected label", label_rect),
        );
        sem.set_children(1, &[10]);
        sem.set_children(10, &[11]);

        assert_eq!(
            resolve_semantics_screenshot_target(&sem, 11, viewport),
            Some((10, card_rect))
        );
        assert_eq!(
            resolve_semantics_screenshot_target_at(&sem, Vec2::new(64.0, 70.0), viewport),
            Some((10, card_rect))
        );
        assert_eq!(resolve_semantics_screenshot_target(&sem, 1, viewport), None);
    }

    #[test]
    fn non_world_context_menu_screenshot_blocks_full_page_and_preserves_snapshot_clip() {
        let mut sem = unbound_a11y::Semantics::new(1);
        let viewport = Vec2::new(1280.0, 720.0);
        let page_rect = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let scroll_rect = Rect::new(0.0, 0.0, 1260.0, 700.0);
        let card_rect = Rect::new(40.0, 40.0, 320.0, 120.0);
        let label_rect = Rect::new(56.0, 60.0, 180.0, 20.0);
        let partial_clip = Rect::new(40.0, 40.0, 200.0, 80.0);
        let offscreen_clip = Rect::new(900.0, 500.0, 100.0, 60.0);

        sem.upsert(
            1,
            unbound_a11y::A11yNode::new(accesskit::Role::Window, "Root", page_rect),
        );
        sem.upsert(
            2,
            unbound_a11y::A11yNode::new(accesskit::Role::ScrollView, "PageScroll", scroll_rect),
        );
        sem.upsert(
            10,
            unbound_a11y::A11yNode::new(accesskit::Role::Group, "SettingsCard", card_rect),
        );
        sem.upsert(
            11,
            unbound_a11y::A11yNode::static_text("Projected label", label_rect),
        );
        sem.set_children(1, &[2]);
        sem.set_children(2, &[10]);
        sem.set_children(10, &[11]);

        let make_node =
            |key: u64, rect: Rect, clip_rect: Option<Rect>| unbound_devtools::DevToolsNodeItem {
                key,
                parent_key: None,
                depth: 0,
                has_children: false,
                tag: "Box".to_string(),
                label: String::new(),
                semantic_id: None,
                display_name: None,
                tree_path: String::new(),
                world_rect: rect,
                clip_rect,
                primitive_count: 0,
                has_violation: false,
                is_hidden: false,
                is_portal: false,
                exploded_layer: 0,
                z_band: unbound_devtools::ExplodedZBand::Flow,
            };

        let snapshot = DevToolsSnapshot {
            viewport,
            nodes: vec![
                make_node(1, page_rect, None),
                make_node(2, scroll_rect, None),
                make_node(10, card_rect, Some(partial_clip)),
            ],
            ..DevToolsSnapshot::default()
        };

        // 即使 DevToolsSnapshot 中存在 root 与整页滚动容器，也严禁绕过防全屏溢出守卫。
        assert_eq!(
            resolve_non_world_context_menu_screenshot_geometry(&sem, Some(&snapshot), 1, viewport),
            None
        );
        assert_eq!(
            resolve_non_world_context_menu_screenshot_geometry(&sem, Some(&snapshot), 2, viewport),
            None
        );

        // 命中合法语义容器边界时，必须保留 DevToolsSnapshot 的真实 visible_clip。
        assert_eq!(
            resolve_non_world_context_menu_screenshot_geometry(&sem, Some(&snapshot), 11, viewport),
            Some((card_rect, Some(partial_clip), false))
        );

        // 若目标节点在 DevToolsSnapshot 中已被完全裁剪，clipped_out 必须为 true。
        let clipped_snapshot = DevToolsSnapshot {
            viewport,
            nodes: vec![make_node(10, card_rect, Some(offscreen_clip))],
            ..DevToolsSnapshot::default()
        };
        assert_eq!(
            resolve_non_world_context_menu_screenshot_geometry(
                &sem,
                Some(&clipped_snapshot),
                11,
                viewport
            ),
            Some((card_rect, Some(offscreen_clip), true))
        );

        // 若 DevToolsSnapshot 无该节点记录，按 (None, false) 兜底。
        assert_eq!(
            resolve_non_world_context_menu_screenshot_geometry(&sem, None, 11, viewport),
            Some((card_rect, None, false))
        );
    }
}
