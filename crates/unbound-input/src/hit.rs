//! 双层命中测试。
//!
//! 管线刻意分为两阶段：
//!
//! 1. **粗筛阶段（broad phase）**——针对区域包围盒及所有生效裁剪框的 AABB 测试；
//!    
//! 2. **精测阶段（narrow phase）**——真实几何求交：圆角矩形 SDF（支持四角独立半径，
//!    因此 GPU 的双槽位圆角掩码是其严格子集）、奇偶规则多边形测试，
//!    或二次贝塞尔曲线解析距离。
//!
//! 命中区域是纯值类型而非 trait 对象：调用方可从 Taffy 树、画布四叉树
//! 或 Portal 浮层构建它们，而本 crate 无需感知这些上层结构。排序键为
//! `(layer, z, order, index)`：同 `(layer, z)` 下按显式 `order` 与注册/绘制先后
//! 决定胜负（后注册/后绘制者优先），绝不以 64 位哈希 `node` ID 抽签。
//!

#![forbid(unsafe_op_in_unsafe_fn)]

use smallvec::SmallVec;
use unbound_math::{
    Affine2, CORNER_N_ROUND, Rect, Vec2, canonicalize_corner_n, sd_superellipse_box,
};
use unbound_vector::{QuadSegment, hit_quad};

use unbound_abi::{DEVTOOLS_Z_BASE, LayerTier};

use crate::cursor::CursorKind;

/// 与 [`LayerTier`] 8 档分层模型单向严格对齐的命中层编码（`#[repr(u8)]`）。
///
/// - `0`：[`HitLayer::Canvas`]（画布底板，低于常规流）
/// - `1..=8`：[`LayerTier::Flow`]..=[`LayerTier::TopMost`]（`1 + tier as u8`）
/// - `255`：[`HitLayer::Debug`]（DevTools 调试层，压制所有业务层）
#[repr(u8)]
#[derive(
    Copy,
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Serialize,
    serde::Deserialize,
)]
pub enum HitLayer {
    /// 画布底板层（`0`，低于常规 UI 流）。
    Canvas = 0,
    /// 常规流内容层（`1`，对应 [`LayerTier::Flow`]）。
    #[default]
    Flow = 1,
    /// 页面内悬浮工具与铬边层（`2`，对应 [`LayerTier::PageChrome`]；默认非阻塞）。
    PageChrome = 2,
    /// 沉浸预览舞台与附着控件层（`3`，对应 [`LayerTier::ImmersiveStage`]）。
    ImmersiveStage = 3,
    /// 全局常驻浮岛层（`4`，对应 [`LayerTier::GlobalIsland`]）。
    GlobalIsland = 4,
    /// 瞬态锚定弹出层（`5`，对应 [`LayerTier::TransientPopup`]）。
    TransientPopup = 5,
    /// 全局通知宿主层（`6`，对应 [`LayerTier::GlobalNotice`]）。
    GlobalNotice = 6,
    /// 嵌套模态栈层（`7`，对应 [`LayerTier::ModalStack`]）。
    ModalStack = 7,
    /// 全局顶层非阻断代理与无宿主全局提示层（`8`，对应 [`LayerTier::TopMost`]）。
    TopMost = 8,
    /// 最高调试层（`255`，用于 DevTools 面板与覆盖层热区，压制所有业务层）。
    Debug = 255,
}

impl HitLayer {
    /// 由 [`LayerTier`] 单向纯投影得到对应的 [`HitLayer`]。
    #[inline]
    #[must_use]
    pub const fn from_tier(tier: LayerTier) -> Self {
        match tier {
            LayerTier::Flow => Self::Flow,
            LayerTier::PageChrome => Self::PageChrome,
            LayerTier::ImmersiveStage => Self::ImmersiveStage,
            LayerTier::GlobalIsland => Self::GlobalIsland,
            LayerTier::TransientPopup => Self::TransientPopup,
            LayerTier::GlobalNotice => Self::GlobalNotice,
            LayerTier::ModalStack => Self::ModalStack,
            LayerTier::TopMost => Self::TopMost,
        }
    }

    /// 由绘制深度 `z16` 单向纯投影得到对应的 [`HitLayer`]。
    ///
    /// - `z >= DEVTOOLS_Z_BASE` -> [`HitLayer::Debug`]
    /// - 其余 -> [`HitLayer::from_tier`]`(`[`LayerTier::classify`]`(z))`
    #[inline]
    #[must_use]
    pub const fn from_z(z: u16) -> Self {
        if z >= DEVTOOLS_Z_BASE {
            Self::Debug
        } else {
            Self::from_tier(LayerTier::classify(z))
        }
    }

    /// 反向映射回业务 [`LayerTier`]；[`HitLayer::Canvas`] 与 [`HitLayer::Debug`] 返回 `None`。
    #[inline]
    #[must_use]
    pub const fn to_tier(self) -> Option<LayerTier> {
        match self {
            Self::Canvas | Self::Debug => None,
            Self::Flow => Some(LayerTier::Flow),
            Self::PageChrome => Some(LayerTier::PageChrome),
            Self::ImmersiveStage => Some(LayerTier::ImmersiveStage),
            Self::GlobalIsland => Some(LayerTier::GlobalIsland),
            Self::TransientPopup => Some(LayerTier::TransientPopup),
            Self::GlobalNotice => Some(LayerTier::GlobalNotice),
            Self::ModalStack => Some(LayerTier::ModalStack),
            Self::TopMost => Some(LayerTier::TopMost),
        }
    }

    /// 返回底层 `u8` 编码值（`0 = Canvas`、`1..=8 = Flow..=TopMost`、`255 = Debug`）。
    #[inline]
    #[must_use]
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    /// 是否严格高于常规流（[`HitLayer::PageChrome`]..=[`HitLayer::TopMost`] 及 [`HitLayer::Debug`]）。
    ///
    /// 用于光标优先级压制画布工具光标与跨层命中判定。
    #[inline]
    #[must_use]
    pub const fn is_above_flow(self) -> bool {
        (self as u8) > (Self::Flow as u8)
    }

    /// 是否默认构成 Portal/浮层滚轮阻塞层。
    ///
    /// - [`HitLayer::PageChrome`] **默认非阻塞**（仅在节点显式携带 `NodeFlags::PORTAL_ROOT`
    ///   或归属 `OverlayStack` 时升级为阻塞边界）。
    /// - [`HitLayer::ImmersiveStage`]..=[`HitLayer::TopMost`] 默认阻塞下层滚动。
    /// - [`HitLayer::Canvas`]、[`HitLayer::Flow`] 与 [`HitLayer::Debug`] 返回 `false`。
    #[inline]
    #[must_use]
    pub const fn is_portal_blocking(self) -> bool {
        matches!(
            self,
            Self::ImmersiveStage
                | Self::GlobalIsland
                | Self::TransientPopup
                | Self::GlobalNotice
                | Self::ModalStack
                | Self::TopMost
        )
    }

    /// 是否为 DevTools 调试层。
    #[inline]
    #[must_use]
    pub const fn is_debug(self) -> bool {
        matches!(self, Self::Debug)
    }
}

/// UI 常规流主层层级（等价于 [`HitLayer::Flow`]）。
pub const UI_LAYER: HitLayer = HitLayer::Flow;

/// 最高调试层层级（等价于 [`HitLayer::Debug`]）。用于 DevTools 面板与覆盖层热区，始终压制所有画布、UI 与浮层。
pub const DEBUG_LAYER: HitLayer = HitLayer::Debug;

/// 圆角矩形裁剪框，`GpuClipNode` 的 CPU 侧镜像。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ClipRect {
    pub rect: Rect,
    /// 四角圆角半径，顺序为 `TL, TR, BR, BL`（左上、右上、右下、左下）。
    pub radii: [f32; 4],
    /// 超椭圆圆角指数（默认 `2.0` 标准圆弧）。
    pub corner_n: f32,
}

impl ClipRect {
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            radii: [0.0; 4],
            corner_n: CORNER_N_ROUND,
        }
    }

    #[must_use]
    pub fn rounded(rect: Rect, radius: f32) -> Self {
        Self {
            rect,
            radii: [radius; 4],
            corner_n: CORNER_N_ROUND,
        }
    }

    /// 链式设置超椭圆圆角指数（经 6-bit 量化归一，与 GPU 严格一致）。
    #[must_use]
    pub fn with_corner_n(mut self, corner_n: f32) -> Self {
        self.corner_n = canonicalize_corner_n(corner_n);
        self
    }

    /// 当 `point` 通过该裁剪测试时返回 `true`。
    #[must_use]
    pub fn contains(&self, point: Vec2) -> bool {
        if !point.is_finite() || !self.rect.is_finite() || self.rect.is_empty() {
            return false;
        }
        if !self.rect.contains_point(point) {
            return false;
        }
        if self.radii.iter().any(|r| !r.is_finite()) {
            return false;
        }
        if self.radii.iter().all(|r| *r <= 0.0) {
            return true;
        }
        superellipse_rect_sdf(self.rect, self.radii, self.corner_n, point) <= 0.0
    }
}

/// 命中区域的精测几何形状。
///
/// 所有变体均在与**区域包围盒相同的空间**（父节点坐标系）中求值，
/// 因此多边形顶点、贝塞尔控制点与待测点可直接在同一空间内比较。
///
///
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// 普通矩形。
    Rect,
    /// 带四角独立圆角半径（`TL, TR, BR, BL`）与超椭圆指数 `corner_n` 的矩形。
    Rounded { radii: [f32; 4], corner_n: f32 },
    /// 有向包围盒（OBB / 带仿射变换的矩形）。
    ///
    /// 精测阶段通过 `transform` 的逆矩阵将待测点映射回 `local_rect` 局部空间进行精确判定，
    /// 确保旋转后的外接膨胀 AABB 角落不会被误命中，同时原生兼容缩放与单轴/双轴镜像。
    ///
    /// 配合 [`HitRegion`] 使用时，`HitRegion::bounds` 应设置为变换后的外接 AABB
    /// （`transform.transform_rect_bounds(&local_rect)`），推荐直接通过
    /// [`HitRegion::with_obb`] 或 [`HitRegion::with_rotated_rect`] 构造以保持二者同步。
    Obb {
        local_rect: Rect,
        transform: Affine2,
    },
    /// 闭合多边形，采用奇偶填充规则。
    ///
    /// 顶点坐标与区域的 `bounds` 处于同一坐标系。
    Polygon(Vec<Vec2>),
    /// 二次贝塞尔描边：当距离小于线宽一半时判定命中。
    ///
    /// 控制点与区域的 `bounds` 处于同一坐标系。
    Bezier { quad: QuadSegment, half_width: f32 },
}

impl Shape {
    /// 构造标准 $L_2$ 圆角矩形命中形状（`corner_n = 2.0`）。
    #[must_use]
    pub const fn rounded(radii: [f32; 4]) -> Self {
        Self::Rounded {
            radii,
            corner_n: CORNER_N_ROUND,
        }
    }

    /// 构造带自定义超椭圆指数 `corner_n` 的圆角矩形命中形状（经 6-bit 量化归一）。
    #[must_use]
    pub fn superellipse(radii: [f32; 4], corner_n: f32) -> Self {
        Self::Rounded {
            radii,
            corner_n: canonicalize_corner_n(corner_n),
        }
    }

    /// 构造由局部矩形与 2D 仿射变换定义的原生 OBB 命中形状。
    #[must_use]
    pub const fn obb(local_rect: Rect, transform: Affine2) -> Self {
        Self::Obb {
            local_rect,
            transform,
        }
    }

    /// 构造绕 `local_rect.center()` 顺时针旋转 `rotation` 弧度的 OBB 命中形状。
    #[must_use]
    pub fn rotated_rect(local_rect: Rect, rotation: f32) -> Self {
        let angle = if rotation.is_finite() { rotation } else { 0.0 };
        Self::Obb {
            local_rect,
            transform: Affine2::around(local_rect.center(), Vec2::ONE, angle, Vec2::ZERO),
        }
    }

    /// 构造以 `center` 为中心、`half_extents` 为半长并顺时针旋转 `rotation` 弧度的 OBB 命中形状。
    #[must_use]
    pub fn obb_from_center(center: Vec2, half_extents: Vec2, rotation: f32) -> Self {
        let local_rect = Rect::new(
            center.x - half_extents.x,
            center.y - half_extents.y,
            half_extents.x * 2.0,
            half_extents.y * 2.0,
        );
        Self::rotated_rect(local_rect, rotation)
    }

    #[must_use]
    pub fn contains(&self, bounds: Rect, point: Vec2) -> bool {
        if !point.is_finite() || !bounds.is_finite() {
            return false;
        }
        match self {
            Self::Rect => !bounds.is_empty() && bounds.contains_point(point),
            Self::Rounded { radii, corner_n } => {
                superellipse_rect_sdf(bounds, *radii, *corner_n, point) <= 0.0
            }
            Self::Obb {
                local_rect,
                transform,
            } => point_in_obb(*local_rect, *transform, point),
            Self::Polygon(points) => point_in_polygon(points, point),
            Self::Bezier { quad, half_width } => {
                bounds.size.x >= 0.0
                    && bounds.size.y >= 0.0
                    && half_width.is_finite()
                    && *half_width > 0.0
                    && quad.p0.is_finite()
                    && quad.p1.is_finite()
                    && quad.p2.is_finite()
                    && bounds.inflate(*half_width).contains_point(point)
                    && hit_quad(quad, point, *half_width)
            }
        }
    }
}

/// 命中区域的输入路由策略位，随 [`HitRegion`] 内聚存储以消除旁路策略哈希查表。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct HitPolicyFlags(u8);

impl HitPolicyFlags {
    /// 空策略（默认行为）。
    pub const NONE: Self = Self(0);
    /// 滚轮命中该区域时直接消费滚轮，阻止继续向父级滚动容器冒泡。
    pub const CONSUME_WHEEL: Self = Self(1 << 0);
    /// 中键按下命中该区域时抑制默认的中键自动滚动。
    pub const SUPPRESS_MIDDLE_AUTO_SCROLL: Self = Self(1 << 1);
    /// 滚轮命中该区域时优先向该节点派发 `Wheel` 事件，支持应用层编程式停止冒泡或消费滚轮。
    pub const PRE_DISPATCH_WHEEL: Self = Self(1 << 2);

    /// 返回底层位掩码。
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// 是否包含指定策略位组合。
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// 返回按 `enabled` 开启或清除指定策略位后的新值。
    #[must_use]
    pub const fn with(self, other: Self, enabled: bool) -> Self {
        if enabled {
            Self(self.0 | other.0)
        } else {
            Self(self.0 & !other.0)
        }
    }

    /// 返回两个策略位集合的并集。
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// 单个可拾取表面区域。
#[derive(Clone, Debug, PartialEq)]
pub struct HitRegion {
    /// 节点唯一标识。
    pub node: u64,
    /// 覆盖层级：[`HitLayer`]（`0` 画布、`1..=8` 业务 8 档、`255` 调试层）。
    pub layer: HitLayer,
    /// 层内拓扑顺序；数值越大越靠上。
    pub z: u32,
    /// 同 `(layer, z)` 下的显式注册/绘制次序；数值越大越靠上（默认 `0`，相等时按切片注册先后决定，后者优先）。
    pub order: u32,
    pub bounds: Rect,
    pub shape: Shape,
    /// 从祖先继承的裁剪框，由调用方预先求交。
    pub clip: Option<ClipRect>,
    /// 为 `false` 时该区域正常绘制但对输入透明（`pointer-events: none`），
    /// 从而允许按钮内部的文本标签实现点击穿透。
    pub receive_events: bool,
    /// 指针悬停在该区域上时请求的光标类型（若有）。
    pub cursor: Option<CursorKind>,
    /// 为 `true` 时声明该区域接收同层同 `LayerTier` 子控件的祖先悬停冒泡（默认 `false`）。
    ///
    /// 适用于可点击设置卡片与可折叠卡片头：指针悬停在内部子控件上时同步保持父卡片悬停态，
    /// 但点击归属仍由最顶层子控件独占，且被高层浮层/弹窗/遮罩拦截时绝不穿透。
    pub receive_ancestor_hover: bool,
    /// 为 `true` 时声明该区域为同层祖先悬停冒泡阻断屏障（默认 `false`）。
    ///
    /// 用于同层不透明浮岛背板、遮罩层或弹窗表面，防止祖先悬停向下穿透误亮被遮挡的底层卡片。
    pub block_ancestor_hover: bool,
    /// 爆炸视图中的压实逻辑层级编号（常规 2D 模式下保持默认 `0`）。
    pub exploded_layer: u16,
    /// 滚轮消费与中键自动滚动抑制等输入路由策略位（默认 [`HitPolicyFlags::NONE`]）。
    pub policy: HitPolicyFlags,
}

impl HitRegion {
    /// 接收事件的矩形区域。
    #[must_use]
    pub fn new(node: u64, layer: HitLayer, z: u32, bounds: Rect) -> Self {
        Self {
            node,
            layer,
            z,
            order: 0,
            bounds,
            shape: Shape::Rect,
            clip: None,
            receive_events: true,
            cursor: None,
            receive_ancestor_hover: false,
            block_ancestor_hover: false,
            exploded_layer: 0,
            policy: HitPolicyFlags::NONE,
        }
    }

    /// 标准 UI 主层的可拾取矩形区域。
    ///
    /// `z` 取控件自身的绘制深度即可；当控件位于浮层内，运行时会按该节点的
    /// `z_base` 统一改写 `layer` 与 `z`，控件无需感知具体浮层编码或基准值。
    #[must_use]
    pub fn ui(node: u64, z: u32, bounds: Rect) -> Self {
        Self::new(node, UI_LAYER, z, bounds)
    }

    /// 设置同 `(layer, z)` 下的显式绘制/注册次序（数值越大越靠上）。
    #[must_use]
    pub fn with_order(mut self, order: u32) -> Self {
        self.order = order;
        self
    }

    /// 设置指针悬停在该区域上时请求的光标。
    #[must_use]
    pub fn with_cursor(mut self, cursor: CursorKind) -> Self {
        self.cursor = Some(cursor);
        self
    }

    #[must_use]
    pub fn with_shape(mut self, shape: Shape) -> Self {
        self.shape = shape;
        self
    }

    /// 将命中形状设为原生 OBB，并同步更新粗筛 `bounds` 为变换后的紧致外接 AABB。
    #[must_use]
    pub fn with_obb(mut self, local_rect: Rect, transform: Affine2) -> Self {
        self.bounds = transform.transform_rect_bounds(&local_rect);
        self.shape = Shape::Obb {
            local_rect,
            transform,
        };
        self
    }

    /// 将命中形状设为绕 `local_rect.center()` 顺时针旋转 `rotation` 弧度的 OBB，
    /// 并同步更新粗筛 `bounds` 为旋转后的紧致外接 AABB。
    #[must_use]
    pub fn with_rotated_rect(self, local_rect: Rect, rotation: f32) -> Self {
        let angle = if rotation.is_finite() { rotation } else { 0.0 };
        let transform = Affine2::around(local_rect.center(), Vec2::ONE, angle, Vec2::ZERO);
        self.with_obb(local_rect, transform)
    }

    #[must_use]
    pub fn with_clip(mut self, clip: ClipRect) -> Self {
        self.clip = Some(clip);
        self
    }

    #[must_use]
    pub fn pass_through(mut self) -> Self {
        self.receive_events = false;
        self
    }

    /// 声明该区域是否接收同层同 `LayerTier` 子控件的祖先悬停冒泡。
    #[must_use]
    pub fn with_ancestor_hover(mut self, enabled: bool) -> Self {
        self.receive_ancestor_hover = enabled;
        self
    }

    /// 声明该区域是否阻断同层祖先悬停继续向下冒泡（用于浮层/遮罩/浮岛背板）。
    #[must_use]
    pub fn with_block_ancestor_hover(mut self, blocked: bool) -> Self {
        self.block_ancestor_hover = blocked;
        self
    }

    /// 设置该区域在爆炸视图中的压实逻辑层级编号（默认 `0`）。
    #[must_use]
    pub fn with_exploded_layer(mut self, layer: u16) -> Self {
        self.exploded_layer = layer;
        self
    }

    /// 整体设置输入路由策略位。
    #[must_use]
    pub const fn with_policy(mut self, policy: HitPolicyFlags) -> Self {
        self.policy = policy;
        self
    }

    /// 声明滚轮命中该区域时是否直接消费滚轮并阻止继续冒泡。
    #[must_use]
    pub const fn with_consume_wheel(mut self, enabled: bool) -> Self {
        self.policy = self.policy.with(HitPolicyFlags::CONSUME_WHEEL, enabled);
        self
    }

    /// 声明中键按下命中该区域时是否抑制默认中键自动滚动。
    #[must_use]
    pub const fn with_suppress_middle_auto_scroll(mut self, enabled: bool) -> Self {
        self.policy = self
            .policy
            .with(HitPolicyFlags::SUPPRESS_MIDDLE_AUTO_SCROLL, enabled);
        self
    }

    /// 声明滚轮命中该区域时是否优先向该节点派发 `Wheel` 事件。
    #[must_use]
    pub const fn with_pre_dispatch_wheel(mut self, enabled: bool) -> Self {
        self.policy = self
            .policy
            .with(HitPolicyFlags::PRE_DISPATCH_WHEEL, enabled);
        self
    }

    /// 滚轮命中该区域时是否直接消费滚轮。
    #[must_use]
    pub const fn consumes_wheel(&self) -> bool {
        self.policy.contains(HitPolicyFlags::CONSUME_WHEEL)
    }

    /// 中键按下命中该区域时是否抑制默认中键自动滚动。
    #[must_use]
    pub const fn suppresses_middle_auto_scroll(&self) -> bool {
        self.policy
            .contains(HitPolicyFlags::SUPPRESS_MIDDLE_AUTO_SCROLL)
    }

    /// 滚轮命中该区域时是否优先向该节点派发 `Wheel` 事件。
    #[must_use]
    pub const fn pre_dispatches_wheel(&self) -> bool {
        self.policy.contains(HitPolicyFlags::PRE_DISPATCH_WHEEL)
    }

    /// 对单个点执行粗筛 + 精测。
    #[must_use]
    pub fn hit(&self, point: Vec2) -> bool {
        if !self.receive_events || !point.is_finite() || !self.bounds.is_finite() {
            return false;
        }
        if !matches!(self.shape, Shape::Bezier { .. }) {
            // 贝塞尔曲线情形会在 `Shape` 内部按半线宽向外膨胀；
            // 其余形状的零宽高/空矩形或包围盒外点均可在此直接剔除。
            if self.bounds.is_empty() || !self.bounds.contains_point(point) {
                return false;
            }
        }
        if let Some(clip) = &self.clip {
            if !clip.contains(point) {
                return false;
            }
        }
        self.shape.contains(self.bounds, point)
    }

    /// 排序键：数值越大越优先。同 `(layer, z)` 下按显式 `order` 与切片注册次序 `index` 后发先至，
    /// 绝不比较 64 位哈希 `node` ID。
    pub(crate) fn rank(&self, index: usize) -> HitRank {
        (self.layer, self.z, self.order, index)
    }
}

/// 到超椭圆圆角矩形的有向距离；内部为负值。
///
/// 委托 [`unbound_math::sd_superellipse_box`] 求值，与 GPU `uber.frag` 及 `backdrop.frag`
/// 保持像素级一致。
#[must_use]
pub fn superellipse_rect_sdf(bounds: Rect, radii: [f32; 4], corner_n: f32, point: Vec2) -> f32 {
    let half = Vec2::new(bounds.size.x * 0.5, bounds.size.y * 0.5);
    if half.x <= 0.0
        || half.y <= 0.0
        || !bounds.is_finite()
        || !point.is_finite()
        || !corner_n.is_finite()
        || radii.iter().any(|r| !r.is_finite())
    {
        return f32::INFINITY;
    }
    let local = point - bounds.center();
    sd_superellipse_box([local.x, local.y], [half.x, half.y], radii, corner_n)
}

/// 到标准 $L_2$ 圆角矩形的有向距离；内部为负值。
///
/// 底层调用 [`unbound_math::sd_superellipse_box`]（`corner_n = 2.0`）。
#[must_use]
pub fn rounded_rect_sdf(bounds: Rect, radii: [f32; 4], point: Vec2) -> f32 {
    superellipse_rect_sdf(bounds, radii, CORNER_N_ROUND, point)
}

/// 精确判定 `point` 是否落在由 `(local_rect, transform)` 定义的有向包围盒（OBB）内。
///
/// 通过求取 `transform` 的逆矩阵将待测点映射回 `local_rect` 局部坐标系：
/// 旋转后的外接膨胀 AABB 角落会被精确剔除，且原生支持缩放与单轴/双轴镜像。
/// 若矩形为空、矩阵奇异（不可逆）或存在非有限浮点值，直接返回 `false`。
#[must_use]
pub fn point_in_obb(local_rect: Rect, transform: Affine2, point: Vec2) -> bool {
    if !point.is_finite()
        || !local_rect.is_finite()
        || !transform.is_finite()
        || local_rect.is_empty()
    {
        return false;
    }
    let Some(inv) = transform.inverse() else {
        return false;
    };
    local_rect.contains_point(inv.apply(point))
}

/// 精确判定 `point` 是否落在绕 `local_rect.center()` 顺时针旋转 `rotation` 弧度的矩形内。
#[must_use]
pub fn point_in_rotated_rect(local_rect: Rect, rotation: f32, point: Vec2) -> bool {
    if !point.is_finite()
        || !local_rect.is_finite()
        || !rotation.is_finite()
        || local_rect.is_empty()
    {
        return false;
    }
    let center = local_rect.center();
    let half = local_rect.size * 0.5;
    let delta = point - center;
    let local = if rotation.abs() < 1e-6 {
        delta
    } else {
        let (sin, cos) = (-rotation).sin_cos();
        delta.rotate(cos, sin)
    };
    local.x.abs() <= half.x && local.y.abs() <= half.y
}

/// 奇偶规则点在多边形内判定。
#[must_use]
pub fn point_in_polygon(points: &[Vec2], point: Vec2) -> bool {
    if points.len() < 3 || !point.is_finite() {
        return false;
    }
    let mut inside = false;
    let mut j = points.len() - 1;
    for i in 0..points.len() {
        let a = points[i];
        let b = points[j];
        if !a.is_finite() || !b.is_finite() {
            return false;
        }
        // 向 +X 方向发射射线并统计交点数；半开区间比较可避免顶点被重复计数。
        //
        if (a.y > point.y) != (b.y > point.y) {
            let t = (point.y - a.y) / (b.y - a.y);
            if point.x < a.x + t * (b.x - a.x) {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

/// 命中区域的全序排序键：`(layer, z, order, registration_index)`。
pub(crate) type HitRank = (HitLayer, u32, u32, usize);

/// 按排序键逆序早停剪枝拾取最顶层命中区域：在调用几何 `hit(point)` 前先比较 `(layer, z, order, index)`，
/// 跳过被已命中高层遮挡的候选区域以减少无效 SDF / OBB / 多边形精测。
#[inline]
pub(crate) fn pick_entry_filtered<F>(
    regions: &[HitRegion],
    point: Vec2,
    mut predicate: F,
) -> Option<(usize, &HitRegion)>
where
    F: FnMut(&HitRegion) -> bool,
{
    let mut best: Option<(HitRank, &HitRegion)> = None;
    for (index, region) in regions.iter().enumerate().rev() {
        let rank = region.rank(index);
        if best.is_some_and(|(cur_rank, _)| rank <= cur_rank) {
            continue;
        }
        if predicate(region) && region.hit(point) {
            best = Some((rank, region));
        }
    }
    best.map(|(rank, region)| (rank.3, region))
}

/// 在栈上小缓冲中收集并排序满足过滤条件的全部命中区域，消除中间 `Vec<(usize, &HitRegion)>` 堆分配。
pub(crate) fn pick_stack_filtered<F>(
    regions: &[HitRegion],
    point: Vec2,
    mut predicate: F,
) -> Vec<&HitRegion>
where
    F: FnMut(&HitRegion) -> bool,
{
    let mut hits: SmallVec<[(usize, &HitRegion); 16]> = regions
        .iter()
        .enumerate()
        .filter(|(_, r)| predicate(r) && r.hit(point))
        .collect();
    if hits.is_empty() {
        return Vec::new();
    }
    hits.sort_by_key(|&(index, r)| core::cmp::Reverse(r.rank(index)));
    hits.into_iter().map(|(_, r)| r).collect()
}

/// 返回 `point` 下方最顶层的命中区域，若无则返回 `None`。
#[must_use]
pub fn pick(regions: &[HitRegion], point: Vec2) -> Option<&HitRegion> {
    pick_entry_filtered(regions, point, |_| true).map(|(_, region)| region)
}

/// 返回 `point` 下方最顶层命中区域的索引。
#[must_use]
pub fn pick_index(regions: &[HitRegion], point: Vec2) -> Option<usize> {
    pick_entry_filtered(regions, point, |_| true).map(|(index, _)| index)
}

/// 返回 `point` 下方的所有命中区域，按从顶层到底层排序。
///
/// 即光标栈消费的“拾取路径”：首项决定点击目标，其余项决定当首项为
/// 穿透区域或缩放手柄时指针应呈现的外观。
///
#[must_use]
pub fn pick_stack(regions: &[HitRegion], point: Vec2) -> Vec<&HitRegion> {
    pick_stack_filtered(regions, point, |_| true)
}

/// 触发原生窗口缩放拖拽的窗口边缘或角点。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ResizeEdge {
    /// 上边缘。
    North,
    /// 下边缘。
    South,
    /// 左边缘。
    West,
    /// 右边缘。
    East,
    /// 左上角。
    NorthWest,
    /// 右上角。
    NorthEast,
    /// 左下角。
    SouthWest,
    /// 右下角。
    SouthEast,
}

impl ResizeEdge {
    /// 指示该边缘方向的光标类型。
    #[must_use]
    pub fn cursor(self) -> CursorKind {
        match self {
            Self::North | Self::South => CursorKind::ResizeNorthSouth,
            Self::West | Self::East => CursorKind::ResizeEastWest,
            Self::NorthWest | Self::SouthEast => CursorKind::ResizeNorthWestSouthEast,
            Self::NorthEast | Self::SouthWest => CursorKind::ResizeNorthEastSouthWest,
        }
    }
}

/// 返回 `point` 下方的缩放边界带（若有）。
///
/// `border` 为直边带宽，`corner` 为四个对角手柄的正方形触发范围；
/// 先检测角点，使同时落入两处边界带的点获得双向对角光标。
///
#[must_use]
pub fn resize_edge(point: Vec2, size: Vec2, border: f32, corner: f32) -> Option<ResizeEdge> {
    if !point.is_finite()
        || !size.is_finite()
        || !border.is_finite()
        || !corner.is_finite()
        || size.x <= 0.0
        || size.y <= 0.0
        || point.x < 0.0
        || point.y < 0.0
        || point.x > size.x
        || point.y > size.y
    {
        return None;
    }
    let border = border.max(0.0).min(size.x * 0.5).min(size.y * 0.5);
    let corner = corner.max(border).min(size.x * 0.5).min(size.y * 0.5);
    let left = point.x <= border;
    let right = point.x >= size.x - border;
    let top = point.y <= border;
    let bottom = point.y >= size.y - border;
    let corner_left = point.x <= corner;
    let corner_right = point.x >= size.x - corner;
    let corner_top = point.y <= corner;
    let corner_bottom = point.y >= size.y - corner;
    if corner_left && corner_top {
        return Some(ResizeEdge::NorthWest);
    }
    if corner_right && corner_top {
        return Some(ResizeEdge::NorthEast);
    }
    if corner_left && corner_bottom {
        return Some(ResizeEdge::SouthWest);
    }
    if corner_right && corner_bottom {
        return Some(ResizeEdge::SouthEast);
    }
    if top {
        return Some(ResizeEdge::North);
    }
    if bottom {
        return Some(ResizeEdge::South);
    }
    if left {
        return Some(ResizeEdge::West);
    }
    if right {
        return Some(ResizeEdge::East);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::new(x, y, w, h)
    }

    #[test]
    fn a_plain_rect_hits_inside_only() {
        let region = HitRegion::new(1, HitLayer::Flow, 0, rect(0.0, 0.0, 100.0, 50.0));
        assert!(region.hit(Vec2::new(50.0, 25.0)));
        assert!(region.hit(Vec2::new(0.0, 0.0)));
        assert!(!region.hit(Vec2::new(-1.0, 25.0)));
        assert!(!region.hit(Vec2::new(50.0, 51.0)));
    }

    #[test]
    fn rounded_corners_reject_the_corner_pixel() {
        let bounds = rect(0.0, 0.0, 100.0, 100.0);
        let region = HitRegion::new(1, HitLayer::Flow, 0, bounds).with_shape(Shape::Rounded {
            radii: [20.0; 4],
            corner_n: CORNER_N_ROUND,
        });
        assert!(region.hit(Vec2::new(50.0, 50.0)));
        assert!(!region.hit(Vec2::new(1.0, 1.0)), "corner must be cut away");
        assert!(region.hit(Vec2::new(20.0, 20.0)), "inside the arc");
        assert!(rounded_rect_sdf(bounds, [20.0; 4], Vec2::new(50.0, 50.0)) < 0.0);
        assert!(rounded_rect_sdf(bounds, [20.0; 4], Vec2::new(0.0, 0.0)) > 0.0);
    }

    #[test]
    fn an_asymmetric_radius_cuts_only_its_own_corner() {
        let bounds = rect(0.0, 0.0, 100.0, 100.0);
        // 仅左上角为圆角。
        let radii = [30.0, 0.0, 0.0, 0.0];
        assert!(rounded_rect_sdf(bounds, radii, Vec2::new(2.0, 2.0)) > 0.0);
        assert!(rounded_rect_sdf(bounds, radii, Vec2::new(98.0, 2.0)) < 0.0);
    }

    #[test]
    fn a_clip_rejects_points_outside_it() {
        let region = HitRegion::new(1, HitLayer::Flow, 0, rect(0.0, 0.0, 100.0, 100.0))
            .with_clip(ClipRect::new(rect(0.0, 0.0, 50.0, 100.0)));
        assert!(region.hit(Vec2::new(25.0, 50.0)));
        assert!(!region.hit(Vec2::new(75.0, 50.0)));
    }

    #[test]
    fn a_rounded_clip_respects_its_arc() {
        let clip = ClipRect::rounded(rect(0.0, 0.0, 100.0, 100.0), 40.0);
        assert!(clip.contains(Vec2::new(50.0, 50.0)));
        assert!(!clip.contains(Vec2::new(3.0, 3.0)));
        assert!(!clip.contains(Vec2::new(-5.0, 50.0)));
    }

    #[test]
    fn higher_layers_win_regardless_of_z() {
        let regions = vec![
            HitRegion::new(1, HitLayer::Flow, 999, rect(0.0, 0.0, 100.0, 100.0)),
            HitRegion::new(2, HitLayer::PageChrome, 0, rect(0.0, 0.0, 100.0, 100.0)),
        ];
        assert_eq!(pick(&regions, Vec2::new(50.0, 50.0)).unwrap().node, 2);
    }

    #[test]
    fn z_orders_within_a_layer() {
        let regions = vec![
            HitRegion::new(1, HitLayer::Flow, 1, rect(0.0, 0.0, 100.0, 100.0)),
            HitRegion::new(2, HitLayer::Flow, 2, rect(0.0, 0.0, 100.0, 100.0)),
        ];
        assert_eq!(pick(&regions, Vec2::new(50.0, 50.0)).unwrap().node, 2);
    }

    #[test]
    fn equal_layer_and_z_prefers_later_registration_over_node_hash() {
        let high_hash = HitRegion::new(u64::MAX - 1, HitLayer::Flow, 5, rect(0.0, 0.0, 10.0, 10.0));
        let low_hash = HitRegion::new(1, HitLayer::Flow, 5, rect(0.0, 0.0, 10.0, 10.0));

        let forward = vec![high_hash.clone(), low_hash.clone()];
        assert_eq!(pick(&forward, Vec2::new(1.0, 1.0)).unwrap().node, 1);
        assert_eq!(pick_index(&forward, Vec2::new(1.0, 1.0)), Some(1));
        assert_eq!(
            pick_stack(&forward, Vec2::new(1.0, 1.0))
                .iter()
                .map(|r| r.node)
                .collect::<Vec<_>>(),
            vec![1, u64::MAX - 1]
        );

        let backward = vec![low_hash, high_hash];
        assert_eq!(
            pick(&backward, Vec2::new(1.0, 1.0)).unwrap().node,
            u64::MAX - 1
        );
    }

    #[test]
    fn explicit_order_overrides_registration_position_within_same_layer_and_z() {
        let higher_order =
            HitRegion::new(1, HitLayer::Flow, 5, rect(0.0, 0.0, 10.0, 10.0)).with_order(20);
        let lower_order =
            HitRegion::new(u64::MAX, HitLayer::Flow, 5, rect(0.0, 0.0, 10.0, 10.0)).with_order(10);

        let forward = vec![higher_order.clone(), lower_order.clone()];
        let backward = vec![lower_order, higher_order];
        assert_eq!(pick(&forward, Vec2::new(1.0, 1.0)).unwrap().node, 1);
        assert_eq!(pick(&backward, Vec2::new(1.0, 1.0)).unwrap().node, 1);
    }

    #[test]
    fn pass_through_regions_are_skipped() {
        let regions = vec![
            HitRegion::new(1, HitLayer::Flow, 9, rect(0.0, 0.0, 100.0, 100.0)).pass_through(),
            HitRegion::new(2, HitLayer::Flow, 1, rect(0.0, 0.0, 100.0, 100.0)),
        ];
        assert_eq!(pick(&regions, Vec2::new(50.0, 50.0)).unwrap().node, 2);
    }

    #[test]
    fn window_edges_start_the_matching_resize() {
        let size = Vec2::new(1000.0, 700.0);
        assert_eq!(
            resize_edge(Vec2::new(2.0, 350.0), size, 6.0, 14.0),
            Some(ResizeEdge::West)
        );
        assert_eq!(
            resize_edge(Vec2::new(500.0, 698.0), size, 6.0, 14.0),
            Some(ResizeEdge::South)
        );
        assert_eq!(
            resize_edge(Vec2::new(997.0, 3.0), size, 6.0, 14.0),
            Some(ResizeEdge::NorthEast)
        );
        assert_eq!(
            resize_edge(Vec2::new(3.0, 697.0), size, 6.0, 14.0),
            Some(ResizeEdge::SouthWest)
        );
    }

    #[test]
    fn the_window_middle_is_not_a_resize() {
        let size = Vec2::new(1000.0, 700.0);
        assert_eq!(resize_edge(Vec2::new(500.0, 350.0), size, 6.0, 14.0), None);
        assert_eq!(resize_edge(Vec2::new(-1.0, 350.0), size, 6.0, 14.0), None);
    }

    #[test]
    fn polygons_use_even_odd_fill() {
        let tri = vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(100.0, 0.0),
            Vec2::new(0.0, 100.0),
        ];
        assert!(point_in_polygon(&tri, Vec2::new(10.0, 10.0)));
        assert!(!point_in_polygon(&tri, Vec2::new(90.0, 90.0)));
        assert!(!point_in_polygon(&tri, Vec2::new(-1.0, 10.0)));
    }

    #[test]
    fn a_bezier_stroke_hits_near_the_curve_only() {
        let quad = QuadSegment {
            p0: Vec2::new(0.0, 0.0),
            p1: Vec2::new(50.0, 100.0),
            p2: Vec2::new(100.0, 0.0),
        };
        let bounds = rect(0.0, 0.0, 100.0, 100.0);
        let region = HitRegion::new(1, HitLayer::Canvas, 0, bounds).with_shape(Shape::Bezier {
            quad,
            half_width: 4.0,
        });
        // 曲线中点位于 (50, 50)。
        assert!(region.hit(Vec2::new(50.0, 50.0)));
        assert!(!region.hit(Vec2::new(10.0, 90.0)));
    }

    #[test]
    fn the_pick_stack_is_ordered_topmost_first() {
        let regions = vec![
            HitRegion::new(1, HitLayer::Flow, 1, rect(0.0, 0.0, 100.0, 100.0)),
            HitRegion::new(2, HitLayer::Flow, 2, rect(0.0, 0.0, 100.0, 100.0)),
            HitRegion::new(3, HitLayer::ImmersiveStage, 0, rect(0.0, 0.0, 100.0, 100.0)),
        ];
        let stack = pick_stack(&regions, Vec2::new(50.0, 50.0));
        assert_eq!(
            stack.iter().map(|r| r.node).collect::<Vec<_>>(),
            vec![3, 2, 1]
        );
    }

    #[test]
    fn a_degenerate_rect_is_never_hit() {
        let region = HitRegion::new(1, HitLayer::Flow, 0, rect(0.0, 0.0, f32::NAN, 10.0));
        assert!(!region.hit(Vec2::new(0.0, 0.0)));
        assert_eq!(
            rounded_rect_sdf(rect(0.0, 0.0, f32::NAN, 1.0), [0.0; 4], Vec2::ZERO),
            f32::INFINITY
        );
    }

    #[test]
    fn rotated_obb_rejects_inflated_aabb_corners() {
        let local = rect(0.0, 0.0, 100.0, 100.0);
        let angle = core::f32::consts::FRAC_PI_4;
        let region = HitRegion::new(1, HitLayer::Canvas, 0, local).with_rotated_rect(local, angle);

        // 旋转 45° 后外接 AABB 约为 [-20.71, 120.71]^2，其四角 (-15, -15) 位于 AABB 内但 OBB 外。
        let aabb_corner = Vec2::new(-15.0, -15.0);
        assert!(region.bounds.contains_point(aabb_corner));
        assert!(!region.hit(aabb_corner));
        assert!(!point_in_rotated_rect(local, angle, aabb_corner));

        // 中心与旋转后伸出的顶角内侧必须准确命中。
        assert!(region.hit(Vec2::new(50.0, 50.0)));
        assert!(region.hit(Vec2::new(50.0, -18.0)));
        assert!(point_in_rotated_rect(local, angle, Vec2::new(50.0, -18.0)));
        assert!(!region.hit(Vec2::new(50.0, -25.0)));
    }

    #[test]
    fn obb_supports_mirrored_affine_and_rejects_singular_transform() {
        let local = rect(0.0, 0.0, 100.0, 40.0);
        let mirrored = Affine2::around(
            local.center(),
            Vec2::new(-1.0, 1.0),
            core::f32::consts::FRAC_PI_2,
            Vec2::ZERO,
        );
        let region = HitRegion::new(1, HitLayer::Canvas, 0, local).with_obb(local, mirrored);
        // 旋转 90° + 镜像后变为以 (50, 20) 为中心的 40x100 竖条：覆盖 x in [30, 70], y in [-30, 70]。
        assert!(region.hit(Vec2::new(50.0, -25.0)));
        assert!(!region.hit(Vec2::new(5.0, 20.0)));

        // 奇异变换（零缩放）与空矩形永不命中。
        let singular = Affine2::scale(Vec2::new(0.0, 1.0));
        assert!(!point_in_obb(local, singular, Vec2::new(0.0, 10.0)));
        assert!(!point_in_obb(
            rect(0.0, 0.0, 0.0, 10.0),
            Affine2::IDENTITY,
            Vec2::ZERO
        ));
    }

    #[test]
    fn debug_layer_always_wins_over_ui_and_portal_layers() {
        assert_eq!(DEBUG_LAYER.as_u8(), 255);
        let regions = vec![
            HitRegion::new(1, UI_LAYER, u32::MAX, rect(0.0, 0.0, 100.0, 100.0)),
            HitRegion::new(
                2,
                HitLayer::TransientPopup,
                u32::MAX,
                rect(0.0, 0.0, 100.0, 100.0),
            ),
            HitRegion::new(3, DEBUG_LAYER, 0, rect(0.0, 0.0, 100.0, 100.0)),
        ];
        assert_eq!(pick(&regions, Vec2::new(50.0, 50.0)).unwrap().node, 3);
    }

    #[test]
    fn superellipse_hit_testing_distinguishes_sharp_bevel_round_xiaomi_and_ios() {
        use unbound_math::{CORNER_N_BEVEL, CORNER_N_IOS_SQUIRCLE, CORNER_N_XIAOMI};

        let bounds = rect(0.0, 0.0, 100.0, 100.0);
        let r = 40.0;

        // 对角线 `(x, x)` 上左上角的理论边界位置为 `x = r * (1 - 2^(-1/n))`：
        // Sharp(r=0) -> 0.00, iOS(4.5) -> 5.71, Xiaomi(3.0) -> 8.25,
        // Round(2.0) -> 11.72, Bevel(1.0) -> 20.00。
        let sharp = HitRegion::new(1, HitLayer::Flow, 0, bounds).with_shape(Shape::Rounded {
            radii: [0.0; 4],
            corner_n: CORNER_N_ROUND,
        });
        let ios = HitRegion::new(2, HitLayer::Flow, 0, bounds)
            .with_shape(Shape::superellipse([r; 4], CORNER_N_IOS_SQUIRCLE));
        let xiaomi = HitRegion::new(3, HitLayer::Flow, 0, bounds)
            .with_shape(Shape::superellipse([r; 4], CORNER_N_XIAOMI));
        let round = HitRegion::new(4, HitLayer::Flow, 0, bounds).with_shape(Shape::rounded([r; 4]));
        let bevel = HitRegion::new(5, HitLayer::Flow, 0, bounds)
            .with_shape(Shape::superellipse([r; 4], CORNER_N_BEVEL));

        // (2, 2)：仅 Sharp 命中。
        let p_sharp_only = Vec2::new(2.0, 2.0);
        assert!(sharp.hit(p_sharp_only));
        assert!(!ios.hit(p_sharp_only));
        assert!(!xiaomi.hit(p_sharp_only));
        assert!(!round.hit(p_sharp_only));
        assert!(!bevel.hit(p_sharp_only));

        // (7, 7)：Sharp 与 iOS (n=4.5) 命中；Xiaomi/Round/Bevel 未命中。
        let p_ios = Vec2::new(7.0, 7.0);
        assert!(sharp.hit(p_ios));
        assert!(ios.hit(p_ios));
        assert!(!xiaomi.hit(p_ios));
        assert!(!round.hit(p_ios));
        assert!(!bevel.hit(p_ios));

        // (10, 10)：Sharp、iOS 与 Xiaomi (n=3.0) 命中；Round/Bevel 未命中。
        let p_xiaomi = Vec2::new(10.0, 10.0);
        assert!(sharp.hit(p_xiaomi));
        assert!(ios.hit(p_xiaomi));
        assert!(xiaomi.hit(p_xiaomi));
        assert!(!round.hit(p_xiaomi));
        assert!(!bevel.hit(p_xiaomi));

        // (15, 15)：Sharp、iOS、Xiaomi 与 Round (n=2.0) 命中；Bevel (n=1.0) 未命中。
        let p_round = Vec2::new(15.0, 15.0);
        assert!(sharp.hit(p_round));
        assert!(ios.hit(p_round));
        assert!(xiaomi.hit(p_round));
        assert!(round.hit(p_round));
        assert!(!bevel.hit(p_round));

        // (22, 22)：全部五种形态均命中。
        let p_all = Vec2::new(22.0, 22.0);
        assert!(sharp.hit(p_all));
        assert!(ios.hit(p_all));
        assert!(xiaomi.hit(p_all));
        assert!(round.hit(p_all));
        assert!(bevel.hit(p_all));

        // ClipRect 同样严格区分不同超椭圆指数。
        let clip_bevel = ClipRect::rounded(bounds, r).with_corner_n(CORNER_N_BEVEL);
        let clip_round = ClipRect::rounded(bounds, r);
        let clip_xiaomi = ClipRect::rounded(bounds, r).with_corner_n(CORNER_N_XIAOMI);
        let clip_ios = ClipRect::rounded(bounds, r).with_corner_n(CORNER_N_IOS_SQUIRCLE);
        assert!(!clip_bevel.contains(p_round));
        assert!(clip_round.contains(p_round));
        assert!(!clip_round.contains(p_xiaomi));
        assert!(clip_xiaomi.contains(p_xiaomi));
        assert!(!clip_xiaomi.contains(p_ios));
        assert!(clip_ios.contains(p_ios));
    }

    #[test]
    fn hit_layer_projects_layer_tier_and_splits_semantics() {
        assert_eq!(HitLayer::Canvas.as_u8(), 0);
        assert_eq!(HitLayer::Debug.as_u8(), 255);
        assert_eq!(HitLayer::Canvas.to_tier(), None);
        assert_eq!(HitLayer::Debug.to_tier(), None);
        assert!(!HitLayer::Canvas.is_above_flow());
        assert!(!HitLayer::Flow.is_above_flow());
        assert!(!HitLayer::Canvas.is_portal_blocking());
        assert!(!HitLayer::Flow.is_portal_blocking());
        assert!(!HitLayer::Debug.is_portal_blocking());
        assert!(HitLayer::Debug.is_above_flow());
        assert!(HitLayer::Debug.is_debug());

        // PageChrome 高于常规流但默认非阻塞，除非带 PORTAL_ROOT 或归属 OverlayStack。
        assert!(HitLayer::PageChrome.is_above_flow());
        assert!(!HitLayer::PageChrome.is_portal_blocking());

        for tier in LayerTier::ALL {
            let hit_layer = HitLayer::from_tier(tier);
            assert_eq!(hit_layer.as_u8(), (tier as u8) + 1);
            assert_eq!(hit_layer.to_tier(), Some(tier));
            assert_eq!(HitLayer::from_z(tier.base()), hit_layer);
            assert_eq!(HitLayer::from_z(tier.max()), hit_layer);
            assert_eq!(hit_layer.is_above_flow(), tier > LayerTier::Flow);
            assert_eq!(
                hit_layer.is_portal_blocking(),
                tier >= LayerTier::ImmersiveStage
            );
        }

        assert_eq!(HitLayer::from_z(DEVTOOLS_Z_BASE), HitLayer::Debug);
        assert_eq!(HitLayer::from_z(u16::MAX), HitLayer::Debug);
    }

    #[test]
    fn hit_policy_flags_default_and_builders() {
        let base = HitRegion::new(42, HitLayer::Flow, 1, rect(0.0, 0.0, 100.0, 100.0));
        assert_eq!(base.policy, HitPolicyFlags::NONE);
        assert!(!base.consumes_wheel());
        assert!(!base.suppresses_middle_auto_scroll());
        assert!(!base.pre_dispatches_wheel());

        let configured = base
            .with_consume_wheel(true)
            .with_suppress_middle_auto_scroll(true)
            .with_pre_dispatch_wheel(true);
        assert!(configured.consumes_wheel());
        assert!(configured.suppresses_middle_auto_scroll());
        assert!(configured.pre_dispatches_wheel());
        assert!(
            configured.policy.contains(
                HitPolicyFlags::CONSUME_WHEEL
                    .union(HitPolicyFlags::SUPPRESS_MIDDLE_AUTO_SCROLL)
                    .union(HitPolicyFlags::PRE_DISPATCH_WHEEL)
            )
        );

        let cleared = configured
            .with_consume_wheel(false)
            .with_suppress_middle_auto_scroll(false);
        assert!(!cleared.consumes_wheel());
        assert!(!cleared.suppresses_middle_auto_scroll());
        assert!(cleared.pre_dispatches_wheel());
    }
    #[test]
    fn pick_and_pick_index_match_pick_stack_top_across_mixed_layers_and_orders() {
        let regions = vec![
            HitRegion::new(1, HitLayer::Flow, 10, rect(0.0, 0.0, 100.0, 100.0)).with_order(5),
            HitRegion::new(
                2,
                HitLayer::TransientPopup,
                1,
                rect(200.0, 200.0, 50.0, 50.0),
            ),
            HitRegion::new(3, HitLayer::Flow, 10, rect(0.0, 0.0, 100.0, 100.0)).with_order(2),
            HitRegion::new(4, HitLayer::Flow, 10, rect(0.0, 0.0, 100.0, 100.0)).with_order(5),
            HitRegion::new(5, HitLayer::Debug, 0, rect(20.0, 20.0, 30.0, 30.0)),
            HitRegion::new(6, HitLayer::Canvas, 99, rect(0.0, 0.0, 100.0, 100.0)),
        ];

        for pt in [
            Vec2::new(10.0, 10.0),
            Vec2::new(25.0, 25.0),
            Vec2::new(210.0, 210.0),
            Vec2::new(400.0, 400.0),
        ] {
            let stack = pick_stack(&regions, pt);
            let picked = pick(&regions, pt);
            let picked_idx = pick_index(&regions, pt);
            assert_eq!(picked.map(|r| r.node), stack.first().map(|r| r.node));
            assert_eq!(
                picked_idx.map(|idx| regions[idx].node),
                stack.first().map(|r| r.node)
            );
        }
    }
}
