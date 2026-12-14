//! 共享可拖拽调尺寸弹窗协议与 Preview/Commit 缩放会话引擎（ADR-0118）。
//!
//! 统一服务 `Flyout` 与 `StandardModal` 等可缩放浮层原语：
//! - [`ResizeHandle`] / [`ResizeEdges`]：支持按锚点方位自动推导自由侧边/角，或显式 8 向位掩码；
//! - [`ResizableSpec`]：强制显式声明 [`UiStateScope`]，提供最小/最大尺寸约束与双击复位开关；
//! - [`PopupResizeSession`]：实现 `SplitPane` 风格的 Preview vs Commit 隔离、拖拽态光标锁定
//!   与原生弹出窗切换抑制标志。

#![forbid(unsafe_op_in_unsafe_fn)]

use unbound_abi::NodeCursorIcon;
use unbound_input::CursorKind;
use unbound_math::{Rect, Vec2};
use unbound_widgets::Placement;

use crate::mix_key;
use crate::persistence::clamp_popup_size_to_bounds;
use crate::ui_state_scope::{PopupSizeStore, UiStateScope, is_valid_popup_size};

/// 默认边缘拖拽热区厚度（逻辑像素，6–8dp 规范取 6dp）。
pub const DEFAULT_RESIZE_EDGE_THICKNESS_DP: f32 = 6.0;

/// 默认角点拖拽热区边长（逻辑像素，12×12dp）。
pub const DEFAULT_RESIZE_CORNER_SIZE_DP: f32 = 12.0;

/// 默认可缩放弹窗最小逻辑尺寸（dp）。
pub const DEFAULT_RESIZABLE_MIN_SIZE: Vec2 = Vec2::new(200.0, 120.0);

/// 弹窗手柄节点键派生盐值基址。
const RESIZE_HANDLE_KEY_SALT: u64 = 0x5253_5A48_0000_0000;

/// 弹窗可拖拽缩放的 8 个方向手柄（4 条边 + 4 个角）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ResizeHandle {
    /// 上边。
    Top,
    /// 下边。
    Bottom,
    /// 左边。
    Left,
    /// 右边。
    Right,
    /// 左上角。
    TopLeft,
    /// 右上角。
    TopRight,
    /// 左下角。
    BottomLeft,
    /// 右下角。
    BottomRight,
}

impl ResizeHandle {
    /// 全部 8 个方向手柄的确定性顺序列表（角点优先于边，便于热区命中优先级排列）。
    pub const ALL: [Self; 8] = [
        Self::TopLeft,
        Self::TopRight,
        Self::BottomLeft,
        Self::BottomRight,
        Self::Top,
        Self::Bottom,
        Self::Left,
        Self::Right,
    ];

    /// 返回该手柄在 8 位掩码中的位标志。
    #[must_use]
    pub const fn bit(self) -> u8 {
        match self {
            Self::Top => 1 << 0,
            Self::Bottom => 1 << 1,
            Self::Left => 1 << 2,
            Self::Right => 1 << 3,
            Self::TopLeft => 1 << 4,
            Self::TopRight => 1 << 5,
            Self::BottomLeft => 1 << 6,
            Self::BottomRight => 1 << 7,
        }
    }

    /// 返回该手柄在 [`Self::ALL`] 中的稳定索引。
    #[must_use]
    pub const fn discriminant_u64(self) -> u64 {
        match self {
            Self::Top => 1,
            Self::Bottom => 2,
            Self::Left => 3,
            Self::Right => 4,
            Self::TopLeft => 5,
            Self::TopRight => 6,
            Self::BottomLeft => 7,
            Self::BottomRight => 8,
        }
    }

    /// 是否为角点手柄。
    #[must_use]
    pub const fn is_corner(self) -> bool {
        matches!(
            self,
            Self::TopLeft | Self::TopRight | Self::BottomLeft | Self::BottomRight
        )
    }

    /// 水平方向增量符号（左侧边/角为 `-1.0`，右侧边/角为 `+1.0`，纯垂直边为 `0.0`）。
    #[must_use]
    pub const fn horizontal_sign(self) -> f32 {
        match self {
            Self::Left | Self::TopLeft | Self::BottomLeft => -1.0,
            Self::Right | Self::TopRight | Self::BottomRight => 1.0,
            Self::Top | Self::Bottom => 0.0,
        }
    }

    /// 垂直方向增量符号（顶部边/角为 `-1.0`，底部边/角为 `+1.0`，纯水平边为 `0.0`）。
    #[must_use]
    pub const fn vertical_sign(self) -> f32 {
        match self {
            Self::Top | Self::TopLeft | Self::TopRight => -1.0,
            Self::Bottom | Self::BottomLeft | Self::BottomRight => 1.0,
            Self::Left | Self::Right => 0.0,
        }
    }

    /// 返回该手柄对应的指针缩放光标形态。
    #[must_use]
    pub const fn cursor(self) -> CursorKind {
        match self {
            Self::Top | Self::Bottom => CursorKind::ResizeNorthSouth,
            Self::Left | Self::Right => CursorKind::ResizeEastWest,
            Self::TopLeft | Self::BottomRight => CursorKind::ResizeNorthWestSouthEast,
            Self::TopRight | Self::BottomLeft => CursorKind::ResizeNorthEastSouthWest,
        }
    }

    /// 返回该手柄对应的 ABI 节点光标枚举。
    #[must_use]
    pub const fn node_cursor(self) -> NodeCursorIcon {
        match self {
            Self::Top | Self::Bottom => NodeCursorIcon::NsResize,
            Self::Left | Self::Right => NodeCursorIcon::EwResize,
            Self::TopLeft | Self::BottomRight => NodeCursorIcon::NwseResize,
            Self::TopRight | Self::BottomLeft => NodeCursorIcon::NeswResize,
        }
    }

    /// 为指定弹窗节点键派生确定性的手柄子节点键（用于 Light-Dismiss 子树保护与命中反解）。
    #[must_use]
    pub const fn handle_node_key(self, popup_key: u64) -> u64 {
        mix_key(popup_key, RESIZE_HANDLE_KEY_SALT | self.discriminant_u64())
    }

    /// 尝试从子节点键反解出对应的弹窗缩放手柄方向。
    #[must_use]
    pub const fn decode_handle_node_key(popup_key: u64, node_key: u64) -> Option<Self> {
        let mut idx = 0;
        while idx < Self::ALL.len() {
            let candidate = Self::ALL[idx];
            if candidate.handle_node_key(popup_key) == node_key {
                return Some(candidate);
            }
            idx += 1;
        }
        None
    }
}

/// 可拖拽缩放边/角集合配置。
///
/// 支持按浮层锚定方位自动推导自由侧（[`Self::AutoFromPlacement`]），
/// 也支持通过 8 位掩码（[`Self::Mask`]）显式指定启用的边与角。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ResizeEdges {
    /// 按浮层定位方位自动启用自由侧边/角（锚定浮层锁定锚点不漂移；浮动与居中模态默认 8 向）。
    #[default]
    AutoFromPlacement,
    /// 显式 8 向位掩码集合（位序见 [`ResizeHandle::bit`]）。
    Mask(u8),
}

impl ResizeEdges {
    /// 不启用任何可拖拽边/角。
    pub const NONE: Self = Self::Mask(0);
    /// 仅上边。
    pub const TOP: Self = Self::Mask(ResizeHandle::Top.bit());
    /// 仅下边。
    pub const BOTTOM: Self = Self::Mask(ResizeHandle::Bottom.bit());
    /// 仅左边。
    pub const LEFT: Self = Self::Mask(ResizeHandle::Left.bit());
    /// 仅右边。
    pub const RIGHT: Self = Self::Mask(ResizeHandle::Right.bit());
    /// 仅左上角。
    pub const TOP_LEFT: Self = Self::Mask(ResizeHandle::TopLeft.bit());
    /// 仅右上角。
    pub const TOP_RIGHT: Self = Self::Mask(ResizeHandle::TopRight.bit());
    /// 仅左下角。
    pub const BOTTOM_LEFT: Self = Self::Mask(ResizeHandle::BottomLeft.bit());
    /// 仅右下角。
    pub const BOTTOM_RIGHT: Self = Self::Mask(ResizeHandle::BottomRight.bit());
    /// 全部 8 向边与角。
    pub const ALL: Self = Self::Mask(0xFF);

    /// 从原始 8 位掩码构造。
    #[must_use]
    pub const fn from_mask(bits: u8) -> Self {
        Self::Mask(bits)
    }

    /// 从手柄切片构造显式掩码。
    #[must_use]
    pub fn from_handles(handles: &[ResizeHandle]) -> Self {
        let mut bits = 0u8;
        for &handle in handles {
            bits |= handle.bit();
        }
        Self::Mask(bits)
    }

    /// 合并两个显式掩码（若任一侧为 `AutoFromPlacement`，则保留显式掩码或回退 `AutoFromPlacement`）。
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        match (self, other) {
            (Self::Mask(a), Self::Mask(b)) => Self::Mask(a | b),
            (Self::AutoFromPlacement, Self::Mask(b)) => Self::Mask(b),
            (Self::Mask(a), Self::AutoFromPlacement) => Self::Mask(a),
            (Self::AutoFromPlacement, Self::AutoFromPlacement) => Self::AutoFromPlacement,
        }
    }

    /// 追加单个方向手柄至显式掩码。
    #[must_use]
    pub const fn with_handle(self, handle: ResizeHandle) -> Self {
        match self {
            Self::Mask(bits) => Self::Mask(bits | handle.bit()),
            Self::AutoFromPlacement => Self::Mask(handle.bit()),
        }
    }

    /// 判断显式掩码中是否包含指定手柄（`AutoFromPlacement` 需先按定位解析）。
    #[must_use]
    pub const fn contains(self, handle: ResizeHandle) -> bool {
        match self {
            Self::Mask(bits) => (bits & handle.bit()) != 0,
            Self::AutoFromPlacement => false,
        }
    }

    /// 返回锚定方位在 `AutoFromPlacement` 下对应的自由侧边/角位掩码。
    ///
    /// 锁定贴近锚点与对齐基准的边，仅开放自由扩展侧边与角点（例如 `TopEnd` 锚定右下角上方时，
    /// 仅启用 `Left`、`Top`、`TopLeft` 3 向）。
    #[must_use]
    pub const fn anchored_free_mask(placement: Placement) -> u8 {
        match placement {
            Placement::TopEnd => {
                ResizeHandle::Left.bit() | ResizeHandle::Top.bit() | ResizeHandle::TopLeft.bit()
            }
            Placement::TopStart => {
                ResizeHandle::Right.bit() | ResizeHandle::Top.bit() | ResizeHandle::TopRight.bit()
            }
            Placement::Top => {
                ResizeHandle::Top.bit()
                    | ResizeHandle::Left.bit()
                    | ResizeHandle::Right.bit()
                    | ResizeHandle::TopLeft.bit()
                    | ResizeHandle::TopRight.bit()
            }
            Placement::BottomStart => {
                ResizeHandle::Right.bit()
                    | ResizeHandle::Bottom.bit()
                    | ResizeHandle::BottomRight.bit()
            }
            Placement::BottomEnd => {
                ResizeHandle::Left.bit()
                    | ResizeHandle::Bottom.bit()
                    | ResizeHandle::BottomLeft.bit()
            }
            Placement::Bottom => {
                ResizeHandle::Bottom.bit()
                    | ResizeHandle::Left.bit()
                    | ResizeHandle::Right.bit()
                    | ResizeHandle::BottomLeft.bit()
                    | ResizeHandle::BottomRight.bit()
            }
            Placement::LeftStart => {
                ResizeHandle::Left.bit()
                    | ResizeHandle::Bottom.bit()
                    | ResizeHandle::BottomLeft.bit()
            }
            Placement::LeftEnd => {
                ResizeHandle::Left.bit() | ResizeHandle::Top.bit() | ResizeHandle::TopLeft.bit()
            }
            Placement::Left => {
                ResizeHandle::Left.bit()
                    | ResizeHandle::Top.bit()
                    | ResizeHandle::Bottom.bit()
                    | ResizeHandle::TopLeft.bit()
                    | ResizeHandle::BottomLeft.bit()
            }
            Placement::RightStart => {
                ResizeHandle::Right.bit()
                    | ResizeHandle::Bottom.bit()
                    | ResizeHandle::BottomRight.bit()
            }
            Placement::RightEnd => {
                ResizeHandle::Right.bit() | ResizeHandle::Top.bit() | ResizeHandle::TopRight.bit()
            }
            Placement::Right => {
                ResizeHandle::Right.bit()
                    | ResizeHandle::Top.bit()
                    | ResizeHandle::Bottom.bit()
                    | ResizeHandle::TopRight.bit()
                    | ResizeHandle::BottomRight.bit()
            }
        }
    }

    /// 针对锚定浮层方位解析出实际启用的 8 位手柄掩码。
    #[must_use]
    pub const fn resolve_mask_for_anchored(self, placement: Placement) -> u8 {
        match self {
            Self::AutoFromPlacement => Self::anchored_free_mask(placement),
            Self::Mask(bits) => bits,
        }
    }

    /// 针对自由浮动浮层解析出实际启用的 8 位手柄掩码（`AutoFromPlacement` 默认 8 向全开）。
    #[must_use]
    pub const fn resolve_mask_for_floating(self) -> u8 {
        match self {
            Self::AutoFromPlacement => 0xFF,
            Self::Mask(bits) => bits,
        }
    }

    /// 针对居中模态弹窗解析出实际启用的 8 位手柄掩码（`AutoFromPlacement` 默认 8 向全开）。
    #[must_use]
    pub const fn resolve_mask_for_centered_modal(self) -> u8 {
        match self {
            Self::AutoFromPlacement => 0xFF,
            Self::Mask(bits) => bits,
        }
    }

    /// 将 8 位掩码展开为确定性顺序的手柄列表（角点在前、边在后）。
    #[must_use]
    pub fn handles_from_mask(mask: u8) -> Vec<ResizeHandle> {
        ResizeHandle::ALL
            .into_iter()
            .filter(|handle| (mask & handle.bit()) != 0)
            .collect()
    }
}

/// 拖拽缩放的尺寸增量应用模式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ResizeBehaviorMode {
    /// 单侧扩展（适用于 `FlyoutPlacement::Anchored` 与 `FlyoutPlacement::Floating`）：
    /// 拖拽左/上边时增量符号反转，沿自由侧扩展 `1× delta`。
    #[default]
    SingleEdge,
    /// 八向对称缩放（适用于居中 `StandardModal`）：
    /// 拖拽任意边/角时按 `2× delta` 对称扩展宽高以保持弹窗视觉居中。
    SymmetricCenter,
}

/// 统一声明式弹窗可缩放规格配置（ADR-0118）。
///
/// 刻意不实现 `Default`，强制调用方显式传入 [`UiStateScope`]，
/// 确保每处可缩放弹窗都明确声明其状态生命周期。
#[derive(Clone, Debug, PartialEq)]
pub struct ResizableSpec {
    /// 弹窗期望尺寸的状态生命周期作用域。
    pub scope: UiStateScope,
    /// 启用的可拖拽边/角集合（默认 [`ResizeEdges::AutoFromPlacement`]）。
    pub edges: ResizeEdges,
    /// 允许缩小的最小逻辑尺寸（dp）。
    pub min_size: Vec2,
    /// 允许放大的最大逻辑尺寸（dp）。
    pub max_size: Vec2,
    /// 是否允许双击可拖拽边缘或角点复位为默认尺寸（默认 `true`）。
    pub double_click_reset: bool,
}

impl ResizableSpec {
    /// 使用显式 [`UiStateScope`] 构造可缩放规格（默认 `AutoFromPlacement`、`double_click_reset = true`）。
    #[must_use]
    pub const fn new(scope: UiStateScope) -> Self {
        Self {
            scope,
            edges: ResizeEdges::AutoFromPlacement,
            min_size: DEFAULT_RESIZABLE_MIN_SIZE,
            max_size: Vec2::new(f32::INFINITY, f32::INFINITY),
            double_click_reset: true,
        }
    }

    /// 配置启用的可拖拽边/角集合。
    #[must_use]
    pub const fn with_edges(mut self, edges: ResizeEdges) -> Self {
        self.edges = edges;
        self
    }

    /// 配置最小逻辑尺寸。
    #[must_use]
    pub const fn with_min_size(mut self, min_size: Vec2) -> Self {
        self.min_size = min_size;
        self
    }

    /// 配置最大逻辑尺寸。
    #[must_use]
    pub const fn with_max_size(mut self, max_size: Vec2) -> Self {
        self.max_size = max_size;
        self
    }

    /// 同时配置最小与最大逻辑尺寸约束。
    #[must_use]
    pub const fn with_size_bounds(mut self, min_size: Vec2, max_size: Vec2) -> Self {
        self.min_size = min_size;
        self.max_size = max_size;
        self
    }

    /// 配置是否启用双击边缘/角点复位默认尺寸。
    #[must_use]
    pub const fn with_double_click_reset(mut self, enabled: bool) -> Self {
        self.double_click_reset = enabled;
        self
    }

    /// 将期望尺寸清洗并钳制到 `[min_size, max_size]`（不叠加视口裁切，避免污染持久化偏好）。
    #[must_use]
    pub fn clamp_desired_size(&self, desired_size: Vec2) -> Option<Vec2> {
        if !is_valid_popup_size(desired_size) {
            return None;
        }
        let min_w = sanitize_min_extent(self.min_size.x);
        let min_h = sanitize_min_extent(self.min_size.y);
        let max_w = sanitize_max_extent(self.max_size.x, min_w);
        let max_h = sanitize_max_extent(self.max_size.y, min_h);
        Some(Vec2::new(
            desired_size.x.clamp(min_w, max_w),
            desired_size.y.clamp(min_h, max_h),
        ))
    }

    /// 计算当帧有效渲染尺寸（在 `[min_size, max_size]` 与 `viewport_size - 2 * safe_margin` 之间安全钳制）。
    ///
    /// 该函数纯计算且绝不回写或污染已保存的 `desired_size`。
    #[must_use]
    pub fn resolve_effective_size(
        &self,
        desired_size: Vec2,
        viewport_size: Vec2,
        safe_margin: f32,
    ) -> Option<Vec2> {
        clamp_popup_size_to_bounds(
            desired_size,
            self.min_size,
            self.max_size,
            viewport_size,
            safe_margin,
        )
    }
}

/// 根据拖拽起点尺寸、手柄方向、指针位移与缩放模式计算新的预览尺寸（钳制至 `[min_size, max_size]`）。
#[must_use]
pub fn compute_resized_size(
    start_size: Vec2,
    handle: ResizeHandle,
    pointer_delta: Vec2,
    mode: ResizeBehaviorMode,
    min_size: Vec2,
    max_size: Vec2,
) -> Vec2 {
    let safe_start = Vec2::new(
        if start_size.x.is_finite() {
            start_size.x.max(1.0)
        } else {
            DEFAULT_RESIZABLE_MIN_SIZE.x
        },
        if start_size.y.is_finite() {
            start_size.y.max(1.0)
        } else {
            DEFAULT_RESIZABLE_MIN_SIZE.y
        },
    );
    let dx = if pointer_delta.x.is_finite() {
        pointer_delta.x
    } else {
        0.0
    };
    let dy = if pointer_delta.y.is_finite() {
        pointer_delta.y
    } else {
        0.0
    };
    let factor = match mode {
        ResizeBehaviorMode::SingleEdge => 1.0,
        ResizeBehaviorMode::SymmetricCenter => 2.0,
    };
    let raw_w = safe_start.x + handle.horizontal_sign() * dx * factor;
    let raw_h = safe_start.y + handle.vertical_sign() * dy * factor;

    let min_w = sanitize_min_extent(min_size.x);
    let min_h = sanitize_min_extent(min_size.y);
    let max_w = sanitize_max_extent(max_size.x, min_w);
    let max_h = sanitize_max_extent(max_size.y, min_h);

    Vec2::new(raw_w.clamp(min_w, max_w), raw_h.clamp(min_h, max_h))
}

/// 为弹窗矩形生成完全位于 `popup_rect` 内部的边/角拖拽热区矩形列表。
///
/// 热区严格内嵌于弹窗边界之内（配合作为 `top.node` 子节点挂载），确保点击边缘拖拽绝不误触
/// Light-Dismiss 关闭或被模态外侧指针拦截。
#[must_use]
pub fn compute_handle_rects(
    popup_rect: Rect,
    mask: u8,
    edge_thickness: f32,
    corner_size: f32,
) -> Vec<(ResizeHandle, Rect)> {
    let w = popup_rect.width().max(0.0);
    let h = popup_rect.height().max(0.0);
    if w <= 0.0 || h <= 0.0 || mask == 0 {
        return Vec::new();
    }

    let edge_t = edge_thickness.max(1.0).min(w * 0.5).min(h * 0.5);
    let corner_w = corner_size.max(edge_t).min(w * 0.5);
    let corner_h = corner_size.max(edge_t).min(h * 0.5);
    let x0 = popup_rect.origin.x;
    let y0 = popup_rect.origin.y;
    let x1 = x0 + w;
    let y1 = y0 + h;

    let mut rects = Vec::new();
    for handle in ResizeEdges::handles_from_mask(mask) {
        let rect = match handle {
            ResizeHandle::TopLeft => Rect::new(x0, y0, corner_w, corner_h),
            ResizeHandle::TopRight => Rect::new(x1 - corner_w, y0, corner_w, corner_h),
            ResizeHandle::BottomLeft => Rect::new(x0, y1 - corner_h, corner_w, corner_h),
            ResizeHandle::BottomRight => {
                Rect::new(x1 - corner_w, y1 - corner_h, corner_w, corner_h)
            }
            ResizeHandle::Top => {
                let left_inset = if (mask & ResizeHandle::TopLeft.bit()) != 0 {
                    corner_w
                } else {
                    0.0
                };
                let right_inset = if (mask & ResizeHandle::TopRight.bit()) != 0 {
                    corner_w
                } else {
                    0.0
                };
                Rect::new(
                    x0 + left_inset,
                    y0,
                    (w - left_inset - right_inset).max(0.0),
                    edge_t,
                )
            }
            ResizeHandle::Bottom => {
                let left_inset = if (mask & ResizeHandle::BottomLeft.bit()) != 0 {
                    corner_w
                } else {
                    0.0
                };
                let right_inset = if (mask & ResizeHandle::BottomRight.bit()) != 0 {
                    corner_w
                } else {
                    0.0
                };
                Rect::new(
                    x0 + left_inset,
                    y1 - edge_t,
                    (w - left_inset - right_inset).max(0.0),
                    edge_t,
                )
            }
            ResizeHandle::Left => {
                let top_inset = if (mask & ResizeHandle::TopLeft.bit()) != 0 {
                    corner_h
                } else {
                    0.0
                };
                let bottom_inset = if (mask & ResizeHandle::BottomLeft.bit()) != 0 {
                    corner_h
                } else {
                    0.0
                };
                Rect::new(
                    x0,
                    y0 + top_inset,
                    edge_t,
                    (h - top_inset - bottom_inset).max(0.0),
                )
            }
            ResizeHandle::Right => {
                let top_inset = if (mask & ResizeHandle::TopRight.bit()) != 0 {
                    corner_h
                } else {
                    0.0
                };
                let bottom_inset = if (mask & ResizeHandle::BottomRight.bit()) != 0 {
                    corner_h
                } else {
                    0.0
                };
                Rect::new(
                    x1 - edge_t,
                    y0 + top_inset,
                    edge_t,
                    (h - top_inset - bottom_inset).max(0.0),
                )
            }
        };
        if rect.width() > 0.0 && rect.height() > 0.0 {
            rects.push((handle, rect));
        }
    }
    rects
}

/// 正在进行中的弹窗拖拽缩放会话状态（Preview 态）。
#[derive(Clone, Debug, PartialEq)]
pub struct ActivePopupResizeDrag {
    /// 正在缩放的弹窗节点键。
    pub popup_key: u64,
    /// 关联的状态生命周期作用域。
    pub scope: UiStateScope,
    /// 当前抓取的边/角手柄。
    pub handle: ResizeHandle,
    /// 尺寸增量应用模式（单侧扩展或居中对称）。
    pub mode: ResizeBehaviorMode,
    /// 按下拖拽起始时的指针位置（逻辑像素）。
    pub start_pointer: Vec2,
    /// 按下拖拽起始时的弹窗尺寸（逻辑像素）。
    pub start_size: Vec2,
    /// 拖拽过程中实时更新的预览尺寸（仅 Preview，未提交至作用域存储）。
    pub preview_size: Vec2,
    /// 允许的最小尺寸（逻辑像素）。
    pub min_size: Vec2,
    /// 允许的最大尺寸（逻辑像素）。
    pub max_size: Vec2,
}

/// 拖拽缩放提交结果（指针释放时一次性返回）。
#[derive(Clone, Debug, PartialEq)]
pub struct PopupResizeCommit {
    /// 已提交缩放的弹窗节点键。
    pub popup_key: u64,
    /// 目标生命周期作用域。
    pub scope: UiStateScope,
    /// 最终提交的逻辑像素期望尺寸。
    pub committed_size: Vec2,
    /// 本次提交是否触发了 `Persistent` 持久化脏标。
    pub marked_persistent_dirty: bool,
}

/// 双击边缘/角点复位默认尺寸的结果。
#[derive(Clone, Debug, PartialEq)]
pub struct PopupResizeReset {
    /// 已复位的弹窗节点键。
    pub popup_key: u64,
    /// 目标生命周期作用域。
    pub scope: UiStateScope,
    /// 复位前作用域内是否实际存有用户尺寸。
    pub removed_existing: bool,
    /// 本次复位是否触发了 `Persistent` 持久化脏标。
    pub marked_persistent_dirty: bool,
}

/// 共享弹窗拖拽缩放会话引擎（Preview vs Commit 隔离、光标锁定与原生弹出窗切换抑制）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PopupResizeSession {
    active: Option<ActivePopupResizeDrag>,
}

impl PopupResizeSession {
    /// 创建空闲的缩放会话引擎。
    #[must_use]
    pub const fn new() -> Self {
        Self { active: None }
    }

    /// 当前是否正处于任意弹窗的拖拽缩放会话中。
    #[must_use]
    pub const fn is_dragging(&self) -> bool {
        self.active.is_some()
    }

    /// 当前是否正在拖拽缩放指定弹窗节点（供 `FlyoutDesc::is_dragging_or_resizing` 材质降级联动）。
    #[must_use]
    pub const fn is_dragging_popup(&self, popup_key: u64) -> bool {
        match &self.active {
            Some(drag) => drag.popup_key == popup_key,
            None => false,
        }
    }

    /// 只读访问当前活跃拖拽会话详情。
    #[must_use]
    pub const fn active(&self) -> Option<&ActivePopupResizeDrag> {
        self.active.as_ref()
    }

    /// 返回当前拖拽期需要锁定的缩放光标形态（空闲时为 `None`）。
    #[must_use]
    pub const fn active_cursor(&self) -> Option<CursorKind> {
        match &self.active {
            Some(drag) => Some(drag.handle.cursor()),
            None => None,
        }
    }

    /// 当前是否需要抑制 `SyncNativePopup` 原生弹出窗切换（拖拽期间强制锁死，防止指针捕获丢失）。
    #[must_use]
    pub const fn suppresses_native_popup_sync(&self) -> bool {
        self.active.is_some()
    }

    /// 查询指定弹窗当前正在进行的预览尺寸（仅当该弹窗正处于拖拽态时返回 `Some`）。
    #[must_use]
    pub const fn preview_size_for(&self, popup_key: u64) -> Option<Vec2> {
        match &self.active {
            Some(drag) if drag.popup_key == popup_key => Some(drag.preview_size),
            _ => None,
        }
    }

    /// 启动一次弹窗拖拽缩放会话，返回应立即锁定的缩放光标形态。
    pub fn begin_drag(
        &mut self,
        popup_key: u64,
        spec: &ResizableSpec,
        handle: ResizeHandle,
        mode: ResizeBehaviorMode,
        start_pointer: Vec2,
        start_size: Vec2,
    ) -> CursorKind {
        let clamped_start = spec.clamp_desired_size(start_size).unwrap_or_else(|| {
            Vec2::new(
                sanitize_min_extent(spec.min_size.x),
                sanitize_min_extent(spec.min_size.y),
            )
        });
        let cursor = handle.cursor();
        self.active = Some(ActivePopupResizeDrag {
            popup_key,
            scope: spec.scope.clone(),
            handle,
            mode,
            start_pointer,
            start_size: clamped_start,
            preview_size: clamped_start,
            min_size: spec.min_size,
            max_size: spec.max_size,
        });
        cursor
    }

    /// 拖拽移动中更新预览尺寸（仅修改 Preview 态，绝不写入 [`PopupSizeStore`] 或置位持久化脏标）。
    pub fn drag_to_preview(&mut self, current_pointer: Vec2) -> Option<Vec2> {
        let drag = self.active.as_mut()?;
        let delta = current_pointer - drag.start_pointer;
        let next_size = compute_resized_size(
            drag.start_size,
            drag.handle,
            delta,
            drag.mode,
            drag.min_size,
            drag.max_size,
        );
        drag.preview_size = next_size;
        Some(next_size)
    }

    /// 指针释放时一次性将预览尺寸提交至目标 [`UiStateScope`] 存储。
    ///
    /// 仅当作用域为 [`UiStateScope::Persistent`] 且值发生变更时触发持久化脏标。
    pub fn commit_drag(&mut self, store: &mut PopupSizeStore) -> Option<PopupResizeCommit> {
        let drag = self.active.take()?;
        let rev_before = store.persistent_revision();
        let _ = store.set(drag.popup_key, &drag.scope, drag.preview_size);
        let marked_persistent_dirty =
            drag.scope.is_persistent() && store.persistent_revision() > rev_before;
        Some(PopupResizeCommit {
            popup_key: drag.popup_key,
            scope: drag.scope,
            committed_size: drag.preview_size,
            marked_persistent_dirty,
        })
    }

    /// 取消当前拖拽会话（丢弃预览尺寸，不写入存储、不置位脏标）。
    pub fn cancel_drag(&mut self) -> Option<ActivePopupResizeDrag> {
        self.active.take()
    }

    /// 双击边缘/角点时复位弹窗默认尺寸（若 `spec.double_click_reset` 为 `false` 则忽略）。
    pub fn double_click_reset(
        &mut self,
        popup_key: u64,
        spec: &ResizableSpec,
        store: &mut PopupSizeStore,
    ) -> Option<PopupResizeReset> {
        if !spec.double_click_reset {
            return None;
        }
        if self.is_dragging_popup(popup_key) {
            self.active = None;
        }
        let rev_before = store.persistent_revision();
        let removed_existing = store.remove(popup_key, &spec.scope);
        let marked_persistent_dirty =
            spec.scope.is_persistent() && store.persistent_revision() > rev_before;
        Some(PopupResizeReset {
            popup_key,
            scope: spec.scope.clone(),
            removed_existing,
            marked_persistent_dirty,
        })
    }

    /// 解析指定弹窗当帧应采用的期望尺寸（Preview 优先，拖拽期间屏蔽外部受控覆盖）。
    #[must_use]
    pub fn resolve_desired_size(
        &self,
        popup_key: u64,
        spec: &ResizableSpec,
        store: &PopupSizeStore,
    ) -> Option<Vec2> {
        if let Some(preview) = self.preview_size_for(popup_key) {
            return Some(preview);
        }
        store
            .get(popup_key, &spec.scope)
            .and_then(|stored| spec.clamp_desired_size(stored))
    }
}

/// 清洗最小尺寸下限为有限正数。
#[inline]
#[must_use]
fn sanitize_min_extent(value: f32) -> f32 {
    if value.is_finite() {
        value.max(1.0)
    } else {
        1.0
    }
}

/// 清洗最大尺寸上限，保证不小于 `min_extent`。
#[inline]
#[must_use]
fn sanitize_max_extent(value: f32, min_extent: f32) -> f32 {
    if value.is_nan() {
        f32::INFINITY
    } else if value.is_infinite() {
        if value.is_sign_positive() {
            f32::INFINITY
        } else {
            min_extent
        }
    } else {
        value.max(min_extent)
    }
}
