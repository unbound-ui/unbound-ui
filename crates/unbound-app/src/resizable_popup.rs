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
use crate::persistence::AxisDesiredSize;
use crate::ui_state_scope::{PopupSizeStore, UiStateScope};

/// 默认边缘拖拽热区厚度（逻辑像素，6–8dp 规范取 6dp）。
pub const DEFAULT_RESIZE_EDGE_THICKNESS_DP: f32 = 6.0;

/// 默认角点拖拽热区边长（逻辑像素，12×12dp）。
pub const DEFAULT_RESIZE_CORNER_SIZE_DP: f32 = 12.0;

/// 默认可缩放弹窗最小逻辑尺寸（dp）。
pub const DEFAULT_RESIZABLE_MIN_SIZE: Vec2 = Vec2::new(200.0, 120.0);

/// 默认可缩放弹窗内容适应上限之外的留白距离（8dp 网格倍数，dp）。
pub const DEFAULT_RESIZABLE_BREATHING_ROOM: Vec2 = Vec2::new(64.0, 48.0);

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

    /// 该手柄拖拽是否调整宽度轴（左右边及四角为 `true`，纯上下边为 `false`）。
    #[must_use]
    pub const fn affects_width(self) -> bool {
        !matches!(self, Self::Top | Self::Bottom)
    }

    /// 该手柄拖拽是否调整高度轴（上下边及四角为 `true`，纯左右边为 `false`）。
    #[must_use]
    pub const fn affects_height(self) -> bool {
        !matches!(self, Self::Left | Self::Right)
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

/// 可缩放弹窗动态最大尺寸上限策略（ADR-0118）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum PopupMaxSizePolicy {
    /// 默认策略：单轴动态上限 = `min(content_fit + breathing_room, safe_area_max)`。
    ///
    /// 当长列表或宽内容超过安全区时，自动退化为 `safe_area_max`。
    ContentFit {
        /// 在内容适应宽高之外允许额外展开的留白距离（逻辑像素）。
        breathing_room: Vec2,
    },
    /// 仅受扣除 `ExclusionZone`（`Flyout`）或视口边距（`StandardModal`）后的安全区上限约束。
    SafeArea,
    /// 显式逻辑像素上限（仍与 `safe_area_max` 取最小值，仅用于极少数硬上限特例）。
    Fixed(Vec2),
}

impl Default for PopupMaxSizePolicy {
    fn default() -> Self {
        Self::ContentFit {
            breathing_room: DEFAULT_RESIZABLE_BREATHING_ROOM,
        }
    }
}

impl PopupMaxSizePolicy {
    /// 按策略与当帧内容适应尺寸、安全区上限求解有效最大尺寸（每轴保底 `1.0`）。
    #[must_use]
    pub fn resolve_max(self, content_fit: Vec2, safe_area_max: Vec2) -> Vec2 {
        let safe_w = sanitize_upper_limit(safe_area_max.x);
        let safe_h = sanitize_upper_limit(safe_area_max.y);
        let policy_max = match self {
            Self::ContentFit { breathing_room } => {
                let bw = if breathing_room.x.is_finite() {
                    breathing_room.x.max(0.0)
                } else {
                    0.0
                };
                let bh = if breathing_room.y.is_finite() {
                    breathing_room.y.max(0.0)
                } else {
                    0.0
                };
                let cw = if content_fit.x.is_finite() && content_fit.x > 0.0 {
                    content_fit.x + bw
                } else {
                    safe_w
                };
                let ch = if content_fit.y.is_finite() && content_fit.y > 0.0 {
                    content_fit.y + bh
                } else {
                    safe_h
                };
                Vec2::new(cw, ch)
            }
            Self::SafeArea => Vec2::new(safe_w, safe_h),
            Self::Fixed(limit) => {
                Vec2::new(sanitize_upper_limit(limit.x), sanitize_upper_limit(limit.y))
            }
        };
        Vec2::new(
            policy_max.x.min(safe_w).max(1.0),
            policy_max.y.min(safe_h).max(1.0),
        )
    }
}

/// 当帧唯一真值的弹窗缩放边界（由待决布局阶段结合安全区、内容适应尺寸与策略统一产出）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ResolvedResizeBounds {
    /// 允许缩小的最小逻辑尺寸（dp）；当默认避让渲染尺寸小于 `spec.min_size` 时向下兼容至默认尺寸。
    pub min: Vec2,
    /// 允许放大的最大逻辑尺寸（dp）；严格受当前安全区与 [`PopupMaxSizePolicy`] 约束。
    pub max: Vec2,
    /// 当帧默认自适应或避让渲染尺寸（dp）。
    pub default_size: Vec2,
}

impl ResolvedResizeBounds {
    /// 结合 [`ResizableSpec`]、内容适应尺寸、默认渲染尺寸与有效安全区上限计算当帧唯一缩放边界。
    ///
    /// - `max = policy_max.min(safe_area_max)`（各轴独立取小且保底 `1.0`）；
    /// - `min = spec.min_size.min(default_rendered_size).min(max)`（消除起手跳变并允许拖回默认尺寸）。
    #[must_use]
    pub fn resolve(
        spec: &ResizableSpec,
        content_fit: Vec2,
        default_rendered_size: Vec2,
        safe_area_max: Vec2,
    ) -> Self {
        let effective_max = spec.max_size_policy.resolve_max(content_fit, safe_area_max);
        let spec_min_w = sanitize_min_extent(spec.min_size.x);
        let spec_min_h = sanitize_min_extent(spec.min_size.y);
        let default_w = if default_rendered_size.x.is_finite() && default_rendered_size.x > 0.0 {
            default_rendered_size.x.max(1.0).min(effective_max.x)
        } else {
            spec_min_w.min(effective_max.x)
        };
        let default_h = if default_rendered_size.y.is_finite() && default_rendered_size.y > 0.0 {
            default_rendered_size.y.max(1.0).min(effective_max.y)
        } else {
            spec_min_h.min(effective_max.y)
        };
        let effective_min = Vec2::new(
            spec_min_w.min(default_w).min(effective_max.x).max(1.0),
            spec_min_h.min(default_h).min(effective_max.y).max(1.0),
        );
        Self {
            min: effective_min,
            max: effective_max,
            default_size: Vec2::new(default_w, default_h),
        }
    }

    /// 便捷构造：以 `viewport_size - 2 * safe_margin` 为安全区上限、`default_size` 同时作为内容适应基准求解边界。
    #[must_use]
    pub fn from_viewport(
        spec: &ResizableSpec,
        default_size: Vec2,
        viewport_size: Vec2,
        safe_margin: f32,
    ) -> Self {
        let margin = if safe_margin.is_finite() {
            safe_margin.max(0.0)
        } else {
            0.0
        };
        let safe_w = if viewport_size.x.is_finite() && viewport_size.x > 0.0 {
            (viewport_size.x - margin * 2.0).max(1.0)
        } else {
            f32::INFINITY
        };
        let safe_h = if viewport_size.y.is_finite() && viewport_size.y > 0.0 {
            (viewport_size.y - margin * 2.0).max(1.0)
        } else {
            f32::INFINITY
        };
        Self::resolve(spec, default_size, default_size, Vec2::new(safe_w, safe_h))
    }

    /// 将二维逻辑尺寸安全钳制到 `[self.min, self.max]`。
    #[must_use]
    pub fn clamp_size(&self, size: Vec2) -> Vec2 {
        let min_w = sanitize_min_extent(self.min.x);
        let min_h = sanitize_min_extent(self.min.y);
        let max_w = sanitize_max_extent(self.max.x, min_w);
        let max_h = sanitize_max_extent(self.max.y, min_h);
        let w = if size.x.is_finite() {
            size.x.clamp(min_w, max_w)
        } else {
            self.default_size.x.clamp(min_w, max_w)
        };
        let h = if size.y.is_finite() {
            size.y.clamp(min_h, max_h)
        } else {
            self.default_size.y.clamp(min_h, max_h)
        };
        Vec2::new(w, h)
    }

    /// 对逐轴期望尺寸中的已锁定轴按 `[self.min, self.max]` 钳制，未锁定轴保持 `None`。
    #[must_use]
    pub fn clamp_axis_desired(&self, desired: AxisDesiredSize) -> AxisDesiredSize {
        let min_w = sanitize_min_extent(self.min.x);
        let min_h = sanitize_min_extent(self.min.y);
        let max_w = sanitize_max_extent(self.max.x, min_w);
        let max_h = sanitize_max_extent(self.max.y, min_h);
        AxisDesiredSize {
            width: desired
                .width
                .filter(|w| w.is_finite() && *w > 0.0)
                .map(|w| w.clamp(min_w, max_w)),
            height: desired
                .height
                .filter(|h| h.is_finite() && *h > 0.0)
                .map(|h| h.clamp(min_h, max_h)),
        }
    }

    /// 结合 `self.default_size` 解析逐轴期望尺寸为当帧有效二维渲染尺寸（不污染持久化存储）。
    #[must_use]
    pub fn resolve_effective_size(&self, desired: AxisDesiredSize) -> Vec2 {
        let merged = desired.resolve_with_fallback(self.default_size);
        self.clamp_size(merged)
    }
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
    /// 动态最大尺寸上限策略（默认 [`PopupMaxSizePolicy::ContentFit`] 叠加 [`DEFAULT_RESIZABLE_BREATHING_ROOM`]）。
    pub max_size_policy: PopupMaxSizePolicy,
    /// 是否允许双击可拖拽边缘或角点复位为默认尺寸（默认 `true`）。
    pub double_click_reset: bool,
}

impl ResizableSpec {
    /// 使用显式 [`UiStateScope`] 构造可缩放规格（默认 `AutoFromPlacement`、`ContentFit` 留白策略、`double_click_reset = true`）。
    #[must_use]
    pub const fn new(scope: UiStateScope) -> Self {
        Self {
            scope,
            edges: ResizeEdges::AutoFromPlacement,
            min_size: DEFAULT_RESIZABLE_MIN_SIZE,
            max_size_policy: PopupMaxSizePolicy::ContentFit {
                breathing_room: DEFAULT_RESIZABLE_BREATHING_ROOM,
            },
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

    /// 配置动态最大尺寸上限策略。
    #[must_use]
    pub const fn with_max_size_policy(mut self, policy: PopupMaxSizePolicy) -> Self {
        self.max_size_policy = policy;
        self
    }

    /// 配置 `ContentFit` 策略下内容适应宽高之外的留白距离（逻辑像素）。
    #[must_use]
    pub const fn with_breathing_room(mut self, breathing_room: Vec2) -> Self {
        self.max_size_policy = PopupMaxSizePolicy::ContentFit { breathing_room };
        self
    }

    /// 配置是否启用双击边缘/角点复位默认尺寸。
    #[must_use]
    pub const fn with_double_click_reset(mut self, enabled: bool) -> Self {
        self.double_click_reset = enabled;
        self
    }

    /// 结合内容适应尺寸、默认渲染尺寸与有效安全区上限解析当帧唯一 [`ResolvedResizeBounds`]。
    #[must_use]
    pub fn resolve_bounds(
        &self,
        content_fit: Vec2,
        default_rendered_size: Vec2,
        safe_area_max: Vec2,
    ) -> ResolvedResizeBounds {
        ResolvedResizeBounds::resolve(self, content_fit, default_rendered_size, safe_area_max)
    }

    /// 基于当帧 [`ResolvedResizeBounds`] 钳制逐轴期望尺寸（纯计算，绝不回写或污染已保存的 `desired_size`）。
    #[must_use]
    pub fn resolve_effective_size(
        &self,
        desired: AxisDesiredSize,
        bounds: ResolvedResizeBounds,
    ) -> AxisDesiredSize {
        bounds.clamp_axis_desired(desired)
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
    /// 按下拖拽起始时的弹窗真实渲染尺寸（逻辑像素，起手零跳变保留）。
    pub start_size: Vec2,
    /// 拖拽过程中实时更新的预览尺寸（仅 Preview，未提交至作用域存储）。
    pub preview_size: Vec2,
    /// 本次拖拽当帧唯一真值缩放边界。
    pub bounds: ResolvedResizeBounds,
}

impl ActivePopupResizeDrag {
    /// 返回本次拖拽所涉及轴的预览期望尺寸（单边拖拽仅填充目标轴，另一轴为 `None`；角点填充双轴）。
    #[must_use]
    pub const fn preview_axes(&self) -> AxisDesiredSize {
        AxisDesiredSize {
            width: if self.handle.affects_width() {
                Some(self.preview_size.x)
            } else {
                None
            },
            height: if self.handle.affects_height() {
                Some(self.preview_size.y)
            } else {
                None
            },
        }
    }
}

/// 拖拽缩放提交结果（指针释放时一次性返回）。
#[derive(Clone, Debug, PartialEq)]
pub struct PopupResizeCommit {
    /// 已提交缩放的弹窗节点键。
    pub popup_key: u64,
    /// 目标生命周期作用域。
    pub scope: UiStateScope,
    /// 最终提交的逐轴逻辑像素期望尺寸（单边拖拽保留未触及轴原状）。
    pub committed_size: AxisDesiredSize,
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

/// 共享弹窗拖拽缩放会话引擎（Preview vs Commit 隔离、逐轴独立期望尺寸、光标锁定与原生弹出窗切换抑制）。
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

    /// 查询指定弹窗当前正在进行的预览二维尺寸（仅当该弹窗正处于拖拽态时返回 `Some`）。
    #[must_use]
    pub const fn preview_size_for(&self, popup_key: u64) -> Option<Vec2> {
        match &self.active {
            Some(drag) if drag.popup_key == popup_key => Some(drag.preview_size),
            _ => None,
        }
    }

    /// 查询指定弹窗当前拖拽所涉及轴的预览期望尺寸（未触及轴为 `None`）。
    #[must_use]
    pub const fn preview_axes_for(&self, popup_key: u64) -> Option<AxisDesiredSize> {
        match &self.active {
            Some(drag) if drag.popup_key == popup_key => Some(drag.preview_axes()),
            _ => None,
        }
    }

    /// 拖拽期间动态刷新当帧 [`ResolvedResizeBounds`]（例如视口或安全区发生变化时）。
    pub fn update_bounds(&mut self, popup_key: u64, bounds: ResolvedResizeBounds) {
        if let Some(drag) = self.active.as_mut()
            && drag.popup_key == popup_key
        {
            drag.bounds = bounds;
        }
    }

    /// 启动一次弹窗拖拽缩放会话，零跳变保留 `start_size` 并返回应立即锁定的缩放光标形态。
    #[expect(clippy::too_many_arguments)]
    pub fn begin_drag(
        &mut self,
        popup_key: u64,
        spec: &ResizableSpec,
        handle: ResizeHandle,
        mode: ResizeBehaviorMode,
        start_pointer: Vec2,
        start_size: Vec2,
        bounds: ResolvedResizeBounds,
    ) -> CursorKind {
        let safe_start = Vec2::new(
            if start_size.x.is_finite() && start_size.x > 0.0 {
                start_size.x.max(1.0)
            } else {
                sanitize_min_extent(bounds.default_size.x)
            },
            if start_size.y.is_finite() && start_size.y > 0.0 {
                start_size.y.max(1.0)
            } else {
                sanitize_min_extent(bounds.default_size.y)
            },
        );
        // 保证有效下限不高于起手真实渲染尺寸，确保起手零跳变且放大后可平滑拖回原尺寸。
        let min_w = sanitize_min_extent(bounds.min.x).min(safe_start.x);
        let min_h = sanitize_min_extent(bounds.min.y).min(safe_start.y);
        let max_w = sanitize_max_extent(bounds.max.x, min_w);
        let max_h = sanitize_max_extent(bounds.max.y, min_h);
        let effective_bounds = ResolvedResizeBounds {
            min: Vec2::new(min_w, min_h),
            max: Vec2::new(max_w, max_h),
            default_size: bounds.default_size,
        };
        let cursor = handle.cursor();
        self.active = Some(ActivePopupResizeDrag {
            popup_key,
            scope: spec.scope.clone(),
            handle,
            mode,
            start_pointer,
            start_size: safe_start,
            preview_size: safe_start,
            bounds: effective_bounds,
        });
        cursor
    }

    /// 拖拽移动中更新预览尺寸（实时按 `ResolvedResizeBounds` 钳制，仅修改 Preview 态，绝不写入 [`PopupSizeStore`] 或置位持久化脏标）。
    pub fn drag_to_preview(&mut self, current_pointer: Vec2) -> Option<Vec2> {
        let drag = self.active.as_mut()?;
        let delta = current_pointer - drag.start_pointer;
        let resized = compute_resized_size(
            drag.start_size,
            drag.handle,
            delta,
            drag.mode,
            drag.bounds.min,
            drag.bounds.max,
        );
        let next_size = Vec2::new(
            if drag.handle.affects_width() {
                resized.x
            } else {
                drag.start_size.x
            },
            if drag.handle.affects_height() {
                resized.y
            } else {
                drag.start_size.y
            },
        );
        drag.preview_size = next_size;
        Some(next_size)
    }

    /// 指针释放时一次性将预览尺寸按轴合并并提交至目标 [`UiStateScope`] 存储。
    ///
    /// - 仅拖拽水平边时写入 `width`，保留 `height` 原状；
    /// - 仅拖拽垂直边时写入 `height`，保留 `width` 原状；
    /// - 拖拽角点时同时写入双轴；
    /// - 仅当作用域为 [`UiStateScope::Persistent`] 且值发生变更时触发持久化脏标。
    pub fn commit_drag(&mut self, store: &mut PopupSizeStore) -> Option<PopupResizeCommit> {
        let drag = self.active.take()?;
        let existing = store
            .get(drag.popup_key, &drag.scope)
            .unwrap_or(AxisDesiredSize::NONE);
        let clamped_preview = drag.bounds.clamp_axis_desired(drag.preview_axes());
        let committed_size = existing.merge_with(clamped_preview);
        let rev_before = store.persistent_revision();
        let _ = store.set(drag.popup_key, &drag.scope, committed_size);
        let marked_persistent_dirty =
            drag.scope.is_persistent() && store.persistent_revision() > rev_before;
        Some(PopupResizeCommit {
            popup_key: drag.popup_key,
            scope: drag.scope,
            committed_size,
            marked_persistent_dirty,
        })
    }

    /// 取消当前拖拽会话（丢弃预览尺寸，不写入存储、不置位脏标）。
    pub fn cancel_drag(&mut self) -> Option<ActivePopupResizeDrag> {
        self.active.take()
    }

    /// 双击边缘/角点时复位弹窗默认尺寸（一键清空双轴；若 `spec.double_click_reset` 为 `false` 则忽略）。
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

    /// 解析指定弹窗当帧应采用的逐轴期望尺寸（Preview 优先并按轴叠加，拖拽期间屏蔽外部受控覆盖）。
    #[must_use]
    pub fn resolve_desired_size(
        &self,
        popup_key: u64,
        spec: &ResizableSpec,
        store: &PopupSizeStore,
    ) -> Option<AxisDesiredSize> {
        let stored = store.get(popup_key, &spec.scope);
        if let Some(preview_axes) = self.preview_axes_for(popup_key) {
            return stored
                .unwrap_or(AxisDesiredSize::NONE)
                .merge_with(preview_axes)
                .validated();
        }
        stored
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

/// 清洗安全区可用边界或策略显式上限，有限值保底 `1.0`，`+Inf`/`NaN` 视为无额外限制。
#[inline]
#[must_use]
fn sanitize_upper_limit(value: f32) -> f32 {
    if value.is_nan() {
        f32::INFINITY
    } else if value.is_infinite() {
        if value.is_sign_positive() {
            f32::INFINITY
        } else {
            1.0
        }
    } else {
        value.max(1.0)
    }
}
