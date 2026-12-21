//! 骨架屏占位符、通用结构化骨架预设与防闪烁加载门控状态机。
//!
//! 骨架屏故意*不是*加载转圈：它镜像即将到达内容的形状，使数据加载完成时布局不会跳动。
//! 单个骨架块本身纯属装饰性——不输出独立语义节点；外围加载占位容器统一通过
//! `Role::Status` + `Live::Polite` + `busy` 语义向辅助技术播报加载状态。
//! 未指定骨架预设时，外围加载占位容器自动回退为解析矢量 `primitive::arc_stroke` 实现的 [`SpinnerDesc`]。

use accesskit::{Live, Role};
use unbound_a11y::A11yNode;
use unbound_anim::{MotionCategory, MotionPolicy, MotionToken, Tween};
use unbound_gpu::data::{
    BlendMode, GpuPayload, GpuPrimitiveInstance, PrimFlags, PrimType, SubElement,
};
use unbound_math::Rect;
use unbound_theme::Token;

use crate::primitive::surface;
use crate::spinner::{SpinnerDesc, SpinnerState};
use crate::{ControlState, WidgetOutput};

/// 扫光宽度占骨架宽度的比例（保留供 [`SkeletonDesc::shimmer_rect`] 向后兼容）。
pub const SKELETON_SHIMMER: f32 = 0.32;
/// 骨架屏物理像素扫光带宽（逻辑像素，对齐 Fluent 2 统一波前）。
pub const SKELETON_SHIMMER_BAND_PX: f32 = 220.0;
/// 骨架屏默认物理波前参考跨度（逻辑像素）。
pub const SKELETON_DEFAULT_WAVE_SPAN_PX: f32 = 960.0;
/// 默认速度下的扫光周期（秒，含尾部约 16% 静息缓冲）。
pub const SKELETON_PERIOD: f32 = 1.8;
/// 单周期内有效扫光占空比（`t ∈ (0.84, 1.0)` 处于纯 `SKELETON_BASE` 尾部静息态）。
pub const SKELETON_ACTIVE_DUTY: f32 = 0.84;
/// 骨架屏对称钟形包络指数（柔和收窄高光芯部、拉宽羽化过渡翼）。
pub const SKELETON_SHIMMER_EXPONENT: f32 = 1.25;
/// 加载门控默认延迟显现阈值（毫秒）：短于该时长的加载不显示占位符以防瞬闪。
pub const DEFAULT_LOADING_DELAY_MS: u32 = 250;
/// 加载门控默认最短停留时长（毫秒）：占位符显现后至少保留该时长以防瞬闪。
pub const DEFAULT_LOADING_MIN_VISIBLE_MS: u32 = 200;
/// 就绪 `Entrance` 微升入场的起始垂直位移（逻辑像素）。
pub const LOADING_ENTRANCE_OFFSET_Y: f32 = 12.0;

/// 单个骨架块描述符。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkeletonDesc {
    /// 骨架块矩形。
    pub rect: Rect,
    /// 圆角半径；默认使用较小的块级圆角。
    pub radius: f32,
    /// 是否启用扫光动画。
    pub animated: bool,
    /// 可选外部注入的全局同步扫光相位 `[0.0, 1.0)`；为 `None` 时回退消费 [`SkeletonState::phase`]。
    pub shared_phase: Option<f32>,
    /// 可选外部注入的物理波前跨度（逻辑像素）；为 `None` 时默认使用 [`SKELETON_DEFAULT_WAVE_SPAN_PX`]。
    pub wave_span_px: Option<f32>,
    /// 可选外部注入的物理波前起点 X 坐标（逻辑像素）；为 `None` 时默认以 `0.0` 为全局起点。
    pub wave_origin_x: Option<f32>,
    /// 绘制顺序键。
    pub z: u16,
}

impl SkeletonDesc {
    /// 创建静态骨架块。
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            // 块级圆角对齐 WinUI `ControlCornerRadius = 4`。
            radius: 4.0,
            animated: false,
            shared_phase: None,
            wave_span_px: None,
            wave_origin_x: None,
            z: 400,
        }
    }

    /// 启用扫光动画。
    #[must_use]
    pub fn animated(mut self) -> Self {
        self.animated = true;
        self
    }

    /// 注入外部统一全局扫光相位（如 `ShimmerClock`），使同屏多块骨架保持同相扫光。
    #[must_use]
    pub fn with_shared_phase(mut self, phase: Option<f32>) -> Self {
        self.shared_phase = phase.map(|p| if p.is_finite() { p.rem_euclid(1.0) } else { 0.0 });
        self
    }

    /// 注入物理统一波前跨度（逻辑像素，自动钳制不小于 [`SKELETON_SHIMMER_BAND_PX`]）。
    #[must_use]
    pub fn with_wave_span(mut self, span_px: Option<f32>) -> Self {
        self.wave_span_px = span_px
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|v| v.max(SKELETON_SHIMMER_BAND_PX));
        self
    }

    /// 注入容器对齐的物理统一波前起点与跨度（逻辑像素，跨度自动钳制不小于 [`SKELETON_SHIMMER_BAND_PX`]）。
    #[must_use]
    pub fn with_wave_bounds(mut self, origin_x: f32, span_px: f32) -> Self {
        self.wave_origin_x = origin_x.is_finite().then_some(origin_x);
        self.wave_span_px = (span_px.is_finite() && span_px > 0.0)
            .then(|| span_px.max(SKELETON_SHIMMER_BAND_PX));
        self
    }

    /// 指定圆角半径。
    #[must_use]
    pub fn with_radius(mut self, radius: f32) -> Self {
        self.radius = if radius.is_finite() {
            radius.max(0.0)
        } else {
            0.0
        };
        self
    }

    /// 指定绘制顺序键。
    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    /// 计算在 `phase` 相位下往返于两端之间的扫光带矩形。
    #[must_use]
    pub fn shimmer_rect(&self, phase: f32) -> Rect {
        let width = (self.rect.size.x * SKELETON_SHIMMER)
            .min(self.rect.size.x)
            .max(0.0);
        let travel = (self.rect.size.x - width).max(0.0);
        let t = if phase.is_finite() {
            phase.rem_euclid(1.0)
        } else {
            0.0
        };
        let t = if t < 0.5 { t * 2.0 } else { 2.0 - t * 2.0 };
        Rect::new(
            self.rect.origin.x + travel * t,
            self.rect.origin.y,
            width,
            self.rect.size.y,
        )
    }

    /// 在给定 [`MotionPolicy`] 下输出骨架块。
    ///
    /// - 动效启用时发射单个带 [`PrimFlags::GRADIENT_LINEAR`] 与对称钟形包络
    ///   （`GRADIENT_FLAG_MIRRORED`）的圆角矩形图元与 1 条渐变载荷，跨帧图元数与载荷数恒定，
    ///   兼容 Tier 2 直接补丁通道且天然沿圆角精确裁切；
    /// - 当 `policy.reduced_motion == true` 或 `self.animated == false` 时，回退为 1 个静态底色块。
    #[must_use]
    pub fn render_with_policy(&self, state: &SkeletonState, policy: MotionPolicy) -> WidgetOutput {
        let show_shimmer = self.animated && !policy.should_snap_for(MotionCategory::Decorative, false);
        if !show_shimmer {
            return WidgetOutput {
                primitives: vec![surface(
                    self.rect,
                    self.radius,
                    Token::SKELETON_BASE,
                    self.z,
                )],
                payloads: Vec::new(),
                hit: None,
                // 装饰性控件：由外围实时区域（live region）负责播报。
                a11y: None,
                focusable: false,
                ..Default::default()
            };
        }

        let effective_phase = self.shared_phase.unwrap_or_else(|| state.phase());
        let t = if effective_phase.is_finite() {
            effective_phase.rem_euclid(1.0)
        } else {
            0.0
        };
        // Fluent 2 纯水平 0° 物理像素统一波前：跨任意宽高比保持恒定逻辑像素带宽与等速移动，
        // 尾部约 16% 处于静息缓冲（光带完全位于跨度右侧外，呈现纯 SKELETON_BASE 避免循环突跳）。
        let band_px = SKELETON_SHIMMER_BAND_PX;
        let span_px = self
            .wave_span_px
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(SKELETON_DEFAULT_WAVE_SPAN_PX)
            .max(band_px);
        let origin_x = if let Some(explicit_origin) = self.wave_origin_x.filter(|v| v.is_finite()) {
            explicit_origin
        } else if self.wave_span_px.is_none()
            && self.rect.origin.x.is_finite()
            && self.rect.origin.x >= span_px
        {
            // 超宽屏独立骨架块超出默认跨度时按跨度平移对齐，确保右侧区域仍可见等速扫光。
            (self.rect.origin.x / span_px).floor() * span_px
        } else {
            0.0
        };
        let u = (t / SKELETON_ACTIVE_DUTY).min(1.0);
        let wave_start_px = origin_x - band_px + u * (span_px + band_px);
        let wave_end_px = wave_start_px + band_px;
        let rect_w = self.rect.width().max(1e-3);
        let start_x = (wave_start_px - self.rect.origin.x) / rect_w;
        let end_x = (wave_end_px - self.rect.origin.x) / rect_w;

        let payload = GpuPayload::gradient_linear_mirrored(
            [start_x, 0.0],
            [end_x, 0.0],
            u32::from(Token::SKELETON_BASE.raw()),
            u32::from(Token::SKELETON_SHIMMER.raw()),
            SKELETON_SHIMMER_EXPONENT,
        );

        let mut prim = surface(self.rect, self.radius, Token::SKELETON_BASE, self.z);
        prim.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
            PrimType::RoundedRect,
            BlendMode::Normal,
            PrimFlags::with_sub(SubElement::Background, PrimFlags::GRADIENT_LINEAR).bits(),
        );
        prim.extra_payload_idx = 0;

        WidgetOutput {
            primitives: vec![prim],
            payloads: vec![payload],
            hit: None,
            // 装饰性控件：由外围实时区域（live region）负责播报。
            a11y: None,
            focusable: false,
            ..Default::default()
        }
    }
}

/// 单个骨架块的动画时钟，统一消费 [`MotionPolicy`]。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SkeletonState {
    phase: f32,
}

impl SkeletonState {
    /// 创建初始相位为 `0.0` 的骨架动画状态。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 当前扫光相位。
    #[must_use]
    pub fn phase(&self) -> f32 {
        self.phase
    }

    /// 直接设置相位（用于恢复或捕获帧）。
    pub fn set_phase(&mut self, phase: f32) {
        self.phase = if phase.is_finite() {
            phase.rem_euclid(1.0)
        } else {
            0.0
        };
    }

    /// 在给定 [`MotionPolicy`] 下按 `MotionCategory::Decorative` 推进扫光相位；禁用装饰动画或减弱动效时返回 `false` 停止 Tier 2 连续保活。
    pub fn tick_with_policy(&mut self, dt: f32, animated: bool, policy: MotionPolicy) -> bool {
        if !animated || policy.should_snap_for(MotionCategory::Decorative, false) {
            return false;
        }
        let scaled_dt = policy.effective_dt_for(MotionCategory::Decorative, dt);
        if scaled_dt <= 0.0 {
            return false;
        }
        self.phase = (self.phase + scaled_dt / SKELETON_PERIOD).rem_euclid(1.0);
        true
    }
}

/// 单个自定义骨架块规范（坐标相对于外围容器左上角原点）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkeletonBlockSpec {
    /// 相对容器原点的矩形。
    pub rect: Rect,
    /// 圆角半径。
    pub radius: f32,
}

impl SkeletonBlockSpec {
    /// 创建自定义骨架块规范（默认圆角 `4.0`）。
    #[must_use]
    pub const fn new(rect: Rect) -> Self {
        Self { rect, radius: 4.0 }
    }

    /// 指定圆角半径。
    #[must_use]
    pub fn with_radius(mut self, radius: f32) -> Self {
        self.radius = if radius.is_finite() {
            radius.max(0.0)
        } else {
            0.0
        };
        self
    }
}

/// 控件在骨架屏投影作用域中的契约声明。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SkeletonContract {
    /// 默认自动红框投影（适用于叶子原子控件与常规组件，零机械补写成本）。
    AutoRedact,
    /// 跳过骨架投影，保持原样渲染（如固定表头或静态装饰框）。
    Skip,
    /// 仅按控件自身包围盒生成单个骨架占位块。
    RedactBounds,
    /// 递归红框投影子元素。
    RedactChildren,
    /// 结构化数据容器（应同步实现 [`SkeletonDerivable`] 提供 O(Viewport) 几何骨架）。
    Structured,
    /// 自定义骨架行为（须显式附带理由说明）。
    Custom {
        /// 自定义骨架行为的原因说明。
        reason: &'static str,
    },
}

/// 几何骨架推导时传入的视口上下文。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkeletonViewport {
    /// 视口宽度（逻辑像素）。
    pub width: f32,
    /// 视口高度（逻辑像素）。
    pub height: f32,
    /// 可选单行高度覆写（逻辑像素）。
    pub row_height_override: Option<f32>,
    /// 可选预估行数提示。
    pub estimated_rows: Option<usize>,
    /// 可选是否渲染表头占位覆写（保留真实表头栏时传 `Some(false)`）。
    pub show_header: Option<bool>,
}

impl SkeletonViewport {
    /// 使用给定视口宽高构造默认上下文。
    #[must_use]
    pub const fn new(width: f32, height: f32) -> Self {
        Self {
            width,
            height,
            row_height_override: None,
            estimated_rows: None,
            show_header: None,
        }
    }

    /// 覆写行高（逻辑像素）。
    #[must_use]
    pub const fn with_row_height_override(mut self, row_height: f32) -> Self {
        self.row_height_override = Some(row_height);
        self
    }

    /// 设置预估行数提示。
    #[must_use]
    pub const fn with_estimated_rows(mut self, rows: usize) -> Self {
        self.estimated_rows = Some(rows);
        self
    }

    /// 覆写是否显示表头占位。
    #[must_use]
    pub const fn with_show_header(mut self, show_header: bool) -> Self {
        self.show_header = Some(show_header);
        self
    }
}

/// 从控件几何描述符自动推导视口级结构化骨架预设的统一契约。
pub trait SkeletonDerivable {
    /// 根据当前视口上下文推导对应的 [`SkeletonPreset`]。
    fn derive_skeleton(&self, viewport: SkeletonViewport) -> SkeletonPreset;
}

/// 表格单列在骨架屏行体中的占位形态提示。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ColumnSkeletonHint {
    /// 图标占位加左对齐文本条（常用于名称/文件列）。
    IconAndLabel,
    /// 左对齐文本条（常用于类型、路径等常规列）。
    #[default]
    TextLeft,
    /// 右对齐文本条（常用于数值、大小等右对齐列）。
    TextRight,
    /// 紧凑圆角徽章占位（常用于状态、标签列）。
    Badge,
    /// 隐藏列：不在骨架屏中渲染占位块且不占用列宽偏移。
    Hidden,
}

/// 结构化表格骨架屏的单列宽度与占位形态规范。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkeletonColumnSpec {
    /// 列宽（逻辑像素；非正或非有限值将被忽略）。
    pub width: f32,
    /// 该列在行体中的占位形态提示。
    pub hint: ColumnSkeletonHint,
}

impl SkeletonColumnSpec {
    /// 构造指定宽度与占位形态的列规范。
    #[must_use]
    pub const fn new(width: f32, hint: ColumnSkeletonHint) -> Self {
        Self { width, hint }
    }

    /// 构造带图标与左侧文本的列规范。
    #[must_use]
    pub const fn icon_and_label(width: f32) -> Self {
        Self::new(width, ColumnSkeletonHint::IconAndLabel)
    }

    /// 构造左对齐文本列规范。
    #[must_use]
    pub const fn text_left(width: f32) -> Self {
        Self::new(width, ColumnSkeletonHint::TextLeft)
    }

    /// 构造右对齐文本列规范。
    #[must_use]
    pub const fn text_right(width: f32) -> Self {
        Self::new(width, ColumnSkeletonHint::TextRight)
    }

    /// 构造徽章列规范。
    #[must_use]
    pub const fn badge(width: f32) -> Self {
        Self::new(width, ColumnSkeletonHint::Badge)
    }

    /// 构造隐藏列规范。
    #[must_use]
    pub const fn hidden() -> Self {
        Self::new(0.0, ColumnSkeletonHint::Hidden)
    }
}

/// 100% 通用的结构化骨架屏布局预设（不含任何下游宿主业务概念）。
#[derive(Clone, Debug, PartialEq)]
pub enum SkeletonPreset {
    /// 通用列表骨架：行首可选圆形图标占位 + 主副两行文本占位。
    List {
        /// 列表行数；为 `0` 时按容器高度自动估算（至少 1 行）。
        rows: usize,
        /// 单行高度（逻辑像素，默认 `48.0`）。
        row_height: f32,
        /// 行间距（逻辑像素，默认 `8.0`）。
        gap: f32,
        /// 是否显示行首图标占位。
        show_leading: bool,
    },
    /// 通用卡片网格骨架：多列等宽卡片（媒体区 + 两行标题占位）。
    CardGrid {
        /// 网格列数（至少 1）。
        columns: usize,
        /// 卡片总数；为 `0` 时按容器高度与列数自动估算。
        count: usize,
        /// 单张卡片高度（逻辑像素，默认 `168.0`）。
        card_height: f32,
        /// 网格横纵间距（逻辑像素，默认 `12.0`）。
        gap: f32,
    },
    /// 通用横向紧凑磁贴网格骨架：多列等宽磁贴（左侧方形图标占位 + 右侧主/副两行文本占位）。
    TileGrid {
        /// 网格列数（至少 1）。
        columns: usize,
        /// 磁贴总数；为 `0` 时按容器高度与列数自动估算。
        count: usize,
        /// 单张磁贴高度（逻辑像素，默认 `56.0`）。
        tile_height: f32,
        /// 网格横纵间距（逻辑像素，默认 `10.0`）。
        gap: f32,
        /// 左侧方形图标占位尺寸（逻辑像素，默认 `32.0`）。
        leading_size: f32,
    },
    /// 通用设置卡片堆栈骨架：默认 69px 卡片高度 + 3px 卡片间距，对齐 Win11 设置卡片几何。
    SettingsCards {
        /// 卡片数量；为 `0` 时按容器高度自动估算（至少 1 张）。
        count: usize,
        /// 单张卡片高度（逻辑像素，默认 `69.0`）。
        card_height: f32,
        /// 卡片垂直间距（逻辑像素，默认 `3.0`）。
        gap: f32,
    },
    /// 通用主从分栏详情骨架：左侧列表栏 + 右侧标题/内容详情区。
    DetailSplit {
        /// 左侧分栏宽度占比（钳制在 `[0.2, 0.55]`，默认 `0.34`）。
        left_ratio: f32,
        /// 左右分栏间距（逻辑像素，默认 `16.0`）。
        gap: f32,
        /// 左侧列表行数（默认 `5`）。
        list_rows: usize,
        /// 右侧正文行数（默认 `4`）。
        detail_lines: usize,
    },
    /// 通用段落文本块骨架：多行自然递减宽度的文本行占位。
    TextBlock {
        /// 文本行数（至少 1，默认 `4`）。
        lines: usize,
        /// 单行高度（逻辑像素，默认 `14.0`）。
        line_height: f32,
        /// 行间距（逻辑像素，默认 `10.0`）。
        gap: f32,
    },
    /// 结构化表格骨架：支持列宽对齐、可选前置复选框槽位与真实表头保留（`show_header: false`）。
    Table {
        /// 有序列规范列表（按顺序累加列宽并对齐渲染占位块）。
        columns: Vec<SkeletonColumnSpec>,
        /// 表头占位高度（逻辑像素，默认 `32.0`）。
        header_height: f32,
        /// 单行数据高度（逻辑像素，默认 `32.0`）。
        row_height: f32,
        /// 前置复选框列宽（逻辑像素；为 `0.0` 时不预留）。
        leading_checkbox_width: f32,
        /// 是否渲染表头占位行（保留真实 `ColumnHeaderBar` 时应设为 `false`）。
        show_header: bool,
        /// 行垂直间距（逻辑像素，默认 `0.0`）。
        gap: f32,
    },
    /// 结构化树形视图骨架：按视口高度与层级缩进生成确定性树行占位。
    Tree {
        /// 树行数；为 `0` 时按容器高度自动估算（至少 1 行）。
        rows: usize,
        /// 单行高度（逻辑像素，默认 `28.0`）。
        row_height: f32,
        /// 每层缩进宽度（逻辑像素，默认 `16.0`）。
        indent_px: f32,
        /// 行垂直间距（逻辑像素，默认 `4.0`）。
        gap: f32,
    },
    /// 结构化属性网格骨架：左侧固定标签列 + 右侧值列。
    PropertyGrid {
        /// 属性行数；为 `0` 时按容器高度自动估算（至少 1 行）。
        rows: usize,
        /// 左侧标签列宽度（逻辑像素）。
        label_width: f32,
        /// 单行高度（逻辑像素，默认 `28.0`）。
        row_height: f32,
        /// 行垂直间距（逻辑像素，默认 `6.0`）。
        gap: f32,
    },
    /// 自定义结构化骨架块集合。
    Custom(Vec<SkeletonBlockSpec>),
}

impl SkeletonPreset {
    /// 构造默认参数的列表骨架预设。
    #[must_use]
    pub const fn list(rows: usize) -> Self {
        Self::List {
            rows,
            row_height: 48.0,
            gap: 8.0,
            show_leading: true,
        }
    }

    /// 构造默认参数的卡片网格骨架预设。
    #[must_use]
    pub const fn card_grid(columns: usize, count: usize) -> Self {
        Self::CardGrid {
            columns,
            count,
            card_height: 168.0,
            gap: 12.0,
        }
    }

    /// 构造默认参数的横向紧凑磁贴网格骨架预设。
    #[must_use]
    pub const fn tile_grid(columns: usize, count: usize) -> Self {
        Self::TileGrid {
            columns,
            count,
            tile_height: 56.0,
            gap: 10.0,
            leading_size: 32.0,
        }
    }

    /// 构造默认参数的设置卡片骨架预设（69px 卡高 + 3px 间距）。
    #[must_use]
    pub const fn settings_cards(count: usize) -> Self {
        Self::SettingsCards {
            count,
            card_height: 69.0,
            gap: 3.0,
        }
    }

    /// 构造默认参数的主从分栏详情骨架预设。
    #[must_use]
    pub const fn detail_split() -> Self {
        Self::DetailSplit {
            left_ratio: 0.34,
            gap: 16.0,
            list_rows: 5,
            detail_lines: 4,
        }
    }

    /// 构造默认参数的段落文本骨架预设。
    #[must_use]
    pub const fn text_block(lines: usize) -> Self {
        Self::TextBlock {
            lines,
            line_height: 14.0,
            gap: 10.0,
        }
    }

    /// 构造默认参数的结构化表格骨架预设（含表头占位，无前置复选框）。
    #[must_use]
    pub const fn table(columns: Vec<SkeletonColumnSpec>) -> Self {
        Self::Table {
            columns,
            header_height: 32.0,
            row_height: 32.0,
            leading_checkbox_width: 0.0,
            show_header: true,
            gap: 0.0,
        }
    }

    /// 构造默认参数的结构化树形视图骨架预设。
    #[must_use]
    pub const fn tree(rows: usize) -> Self {
        Self::Tree {
            rows,
            row_height: 28.0,
            indent_px: 16.0,
            gap: 4.0,
        }
    }

    /// 构造默认参数的结构化属性网格骨架预设。
    #[must_use]
    pub const fn property_grid(rows: usize, label_width: f32) -> Self {
        Self::PropertyGrid {
            rows,
            label_width,
            row_height: 28.0,
            gap: 6.0,
        }
    }

    /// 构造自定义骨架块预设。
    #[must_use]
    pub const fn custom(blocks: Vec<SkeletonBlockSpec>) -> Self {
        Self::Custom(blocks)
    }

    /// 将骨架预设在给定 `bounds` 内展开为具体装饰性 [`SkeletonDesc`] 列表。
    ///
    /// 所有输出的骨架块均严格裁剪在 `bounds` 内；若容器宽高非正或非有限值则返回空列表。
    #[must_use]
    pub fn layout(&self, bounds: Rect, animated: bool, z: u16) -> Vec<SkeletonDesc> {
        if !bounds.origin.x.is_finite()
            || !bounds.origin.y.is_finite()
            || !bounds.size.x.is_finite()
            || !bounds.size.y.is_finite()
            || bounds.width() <= 0.0
            || bounds.height() <= 0.0
        {
            return Vec::new();
        }

        let mut blocks = Vec::new();
        match self {
            Self::List {
                rows,
                row_height,
                gap,
                show_leading,
            } => layout_list(
                bounds,
                *rows,
                *row_height,
                *gap,
                *show_leading,
                animated,
                z,
                &mut blocks,
            ),
            Self::CardGrid {
                columns,
                count,
                card_height,
                gap,
            } => layout_card_grid(
                bounds,
                *columns,
                *count,
                *card_height,
                *gap,
                animated,
                z,
                &mut blocks,
            ),
            Self::TileGrid {
                columns,
                count,
                tile_height,
                gap,
                leading_size,
            } => layout_tile_grid(
                bounds,
                *columns,
                *count,
                *tile_height,
                *gap,
                *leading_size,
                animated,
                z,
                &mut blocks,
            ),
            Self::SettingsCards {
                count,
                card_height,
                gap,
            } => layout_settings_cards(
                bounds,
                *count,
                *card_height,
                *gap,
                animated,
                z,
                &mut blocks,
            ),
            Self::DetailSplit {
                left_ratio,
                gap,
                list_rows,
                detail_lines,
            } => layout_detail_split(
                bounds,
                *left_ratio,
                *gap,
                *list_rows,
                *detail_lines,
                animated,
                z,
                &mut blocks,
            ),
            Self::TextBlock {
                lines,
                line_height,
                gap,
            } => layout_text_block(bounds, *lines, *line_height, *gap, animated, z, &mut blocks),
            Self::Table {
                columns,
                header_height,
                row_height,
                leading_checkbox_width,
                show_header,
                gap,
            } => layout_table(
                bounds,
                columns,
                *header_height,
                *row_height,
                *leading_checkbox_width,
                *show_header,
                *gap,
                animated,
                z,
                &mut blocks,
            ),
            Self::Tree {
                rows,
                row_height,
                indent_px,
                gap,
            } => layout_tree(
                bounds,
                *rows,
                *row_height,
                *indent_px,
                *gap,
                animated,
                z,
                &mut blocks,
            ),
            Self::PropertyGrid {
                rows,
                label_width,
                row_height,
                gap,
            } => layout_property_grid(
                bounds,
                *rows,
                *label_width,
                *row_height,
                *gap,
                animated,
                z,
                &mut blocks,
            ),
            Self::Custom(specs) => {
                for spec in specs {
                    let translated = Rect::new(
                        bounds.origin.x + spec.rect.origin.x,
                        bounds.origin.y + spec.rect.origin.y,
                        spec.rect.width(),
                        spec.rect.height(),
                    );
                    push_clipped_block(bounds, translated, spec.radius, animated, z, &mut blocks);
                }
            }
        }
        // 为容器内所有骨架块统一注入容器级物理波前原点与跨度，保证跨块等速同相扫过。
        let wave_span = bounds.width().max(SKELETON_SHIMMER_BAND_PX);
        for block in &mut blocks {
            *block = block.with_wave_bounds(bounds.origin.x, wave_span);
        }
        blocks
    }
}

/// 将候选块裁剪至容器边界内并推入列表。
fn push_clipped_block(
    bounds: Rect,
    candidate: Rect,
    radius: f32,
    animated: bool,
    z: u16,
    out: &mut Vec<SkeletonDesc>,
) {
    let x0 = candidate.origin.x.max(bounds.origin.x);
    let y0 = candidate.origin.y.max(bounds.origin.y);
    let x1 = (candidate.origin.x + candidate.width()).min(bounds.origin.x + bounds.width());
    let y1 = (candidate.origin.y + candidate.height()).min(bounds.origin.y + bounds.height());
    let w = x1 - x0;
    let h = y1 - y0;
    if !w.is_finite() || !h.is_finite() || w < 1.0 || h < 1.0 {
        return;
    }
    let mut desc = SkeletonDesc::new(Rect::new(x0, y0, w, h))
        .with_radius(radius.min(w * 0.5).min(h * 0.5))
        .with_z(z);
    if animated {
        desc = desc.animated();
    }
    out.push(desc);
}

#[expect(clippy::too_many_arguments)]
fn layout_list(
    bounds: Rect,
    rows: usize,
    row_height: f32,
    gap: f32,
    show_leading: bool,
    animated: bool,
    z: u16,
    out: &mut Vec<SkeletonDesc>,
) {
    let rh = sanitize_positive(row_height, 48.0).max(20.0);
    let g = sanitize_non_negative(gap, 8.0);
    let stride = rh + g;
    let auto_rows = ((bounds.height() + g) / stride).floor().max(1.0) as usize;
    let row_count = if rows == 0 { auto_rows } else { rows };

    for idx in 0..row_count {
        let y = bounds.origin.y + (idx as f32) * stride;
        if y >= bounds.origin.y + bounds.height() {
            break;
        }
        let avail_h = (bounds.origin.y + bounds.height() - y).min(rh);
        if avail_h < 12.0 {
            break;
        }

        let mut text_x = bounds.origin.x;
        if show_leading && bounds.width() >= 64.0 {
            let icon_sz = (avail_h * 0.68).clamp(16.0, 36.0);
            let icon_y = y + (avail_h - icon_sz) * 0.5;
            push_clipped_block(
                bounds,
                Rect::new(bounds.origin.x, icon_y, icon_sz, icon_sz),
                icon_sz * 0.5,
                animated,
                z,
                out,
            );
            text_x = bounds.origin.x + icon_sz + 12.0;
        }

        let text_w = (bounds.origin.x + bounds.width() - text_x).max(0.0);
        if text_w < 8.0 {
            continue;
        }

        let title_h = (avail_h * 0.28).clamp(8.0, 14.0);
        let subtitle_h = (avail_h * 0.22).clamp(6.0, 11.0);
        let title_ratio = if idx % 2 == 0 { 0.58 } else { 0.48 };
        let sub_ratio = if idx % 3 == 0 { 0.82 } else { 0.68 };

        let title_y = y + (avail_h - title_h - subtitle_h - 6.0).max(0.0) * 0.5;
        push_clipped_block(
            bounds,
            Rect::new(text_x, title_y, text_w * title_ratio, title_h),
            4.0,
            animated,
            z,
            out,
        );
        let sub_y = title_y + title_h + 6.0;
        if sub_y + subtitle_h <= y + avail_h {
            push_clipped_block(
                bounds,
                Rect::new(text_x, sub_y, text_w * sub_ratio, subtitle_h),
                4.0,
                animated,
                z,
                out,
            );
        }
    }
}

#[expect(clippy::too_many_arguments)]
fn layout_card_grid(
    bounds: Rect,
    columns: usize,
    count: usize,
    card_height: f32,
    gap: f32,
    animated: bool,
    z: u16,
    out: &mut Vec<SkeletonDesc>,
) {
    let cols = columns.max(1);
    let g = sanitize_non_negative(gap, 12.0);
    let ch = sanitize_positive(card_height, 168.0).max(48.0);
    let total_gap_x = g * (cols.saturating_sub(1) as f32);
    let card_w = (bounds.width() - total_gap_x) / (cols as f32);
    if card_w < 24.0 {
        return;
    }

    let stride_y = ch + g;
    let visible_rows = ((bounds.height() + g) / stride_y).floor().max(1.0) as usize;
    let total = if count == 0 {
        visible_rows.saturating_mul(cols)
    } else {
        count
    };

    for idx in 0..total {
        let col = idx % cols;
        let row = idx / cols;
        let x = bounds.origin.x + (col as f32) * (card_w + g);
        let y = bounds.origin.y + (row as f32) * stride_y;
        if y >= bounds.origin.y + bounds.height() {
            break;
        }
        let avail_h = (bounds.origin.y + bounds.height() - y).min(ch);
        if avail_h < 28.0 {
            break;
        }

        let media_h = (avail_h * 0.58).max(16.0);
        push_clipped_block(
            bounds,
            Rect::new(x, y, card_w, media_h),
            8.0,
            animated,
            z,
            out,
        );

        let title_y = y + media_h + 10.0;
        let title_h = 12.0_f32.min((y + avail_h - title_y).max(0.0));
        if title_h >= 6.0 {
            push_clipped_block(
                bounds,
                Rect::new(x, title_y, card_w * 0.72, title_h),
                4.0,
                animated,
                z,
                out,
            );
        }

        let sub_y = title_y + title_h + 8.0;
        let sub_h = 10.0_f32.min((y + avail_h - sub_y).max(0.0));
        if sub_h >= 6.0 {
            push_clipped_block(
                bounds,
                Rect::new(x, sub_y, card_w * 0.46, sub_h),
                4.0,
                animated,
                z,
                out,
            );
        }
    }
}

#[expect(clippy::too_many_arguments)]
fn layout_tile_grid(
    bounds: Rect,
    columns: usize,
    count: usize,
    tile_height: f32,
    gap: f32,
    leading_size: f32,
    animated: bool,
    z: u16,
    out: &mut Vec<SkeletonDesc>,
) {
    let cols = columns.max(1);
    let g = sanitize_non_negative(gap, 10.0);
    let th = sanitize_positive(tile_height, 56.0).max(28.0);
    let total_gap_x = g * (cols.saturating_sub(1) as f32);
    let tile_w = (bounds.width() - total_gap_x) / (cols as f32);
    if tile_w < 36.0 {
        return;
    }

    let stride_y = th + g;
    let visible_rows = ((bounds.height() + g) / stride_y).floor().max(1.0) as usize;
    let total = if count == 0 {
        visible_rows.saturating_mul(cols)
    } else {
        count
    };

    for idx in 0..total {
        let col = idx % cols;
        let row = idx / cols;
        let x = bounds.origin.x + (col as f32) * (tile_w + g);
        let y = bounds.origin.y + (row as f32) * stride_y;
        if y >= bounds.origin.y + bounds.height() {
            break;
        }
        let avail_h = (bounds.origin.y + bounds.height() - y).min(th);
        if avail_h < 20.0 {
            break;
        }

        let lead_sz = sanitize_positive(leading_size, 32.0)
            .min((avail_h - 4.0).max(12.0))
            .min(tile_w * 0.38)
            .max(12.0);
        let icon_y = y + (avail_h - lead_sz) * 0.5;
        push_clipped_block(
            bounds,
            Rect::new(x, icon_y, lead_sz, lead_sz),
            4.0,
            animated,
            z,
            out,
        );

        let text_x = x + lead_sz + 10.0;
        let text_w = (x + tile_w - text_x).max(0.0);
        if text_w < 12.0 {
            continue;
        }

        let title_h = (avail_h * 0.24).clamp(8.0, 13.0);
        let sub_h = (avail_h * 0.18).clamp(6.0, 10.0);
        let line_gap = 6.0;
        let block_h = title_h + sub_h + line_gap;
        let title_y = y + (avail_h - block_h).max(0.0) * 0.5;
        let title_ratio = if idx % 2 == 0 { 0.72 } else { 0.62 };
        let sub_ratio = if idx % 3 == 0 { 0.88 } else { 0.76 };

        push_clipped_block(
            bounds,
            Rect::new(text_x, title_y, text_w * title_ratio, title_h),
            4.0,
            animated,
            z,
            out,
        );
        let sub_y = title_y + title_h + line_gap;
        if sub_y + sub_h <= y + avail_h {
            push_clipped_block(
                bounds,
                Rect::new(text_x, sub_y, text_w * sub_ratio, sub_h),
                4.0,
                animated,
                z,
                out,
            );
        }
    }
}

fn layout_settings_cards(
    bounds: Rect,
    count: usize,
    card_height: f32,
    gap: f32,
    animated: bool,
    z: u16,
    out: &mut Vec<SkeletonDesc>,
) {
    let ch = sanitize_positive(card_height, 69.0).max(36.0);
    let g = sanitize_non_negative(gap, 3.0);
    let stride = ch + g;
    let auto_count = ((bounds.height() + g) / stride).floor().max(1.0) as usize;
    let card_count = if count == 0 { auto_count } else { count };

    for idx in 0..card_count {
        let y = bounds.origin.y + (idx as f32) * stride;
        if y >= bounds.origin.y + bounds.height() {
            break;
        }
        let avail_h = (bounds.origin.y + bounds.height() - y).min(ch);
        if avail_h < 24.0 {
            break;
        }

        let pad_x = 16.0_f32.min(bounds.width() * 0.1);
        let icon_sz = 20.0_f32.min(avail_h * 0.5);
        let icon_x = bounds.origin.x + pad_x;
        let icon_y = y + (avail_h - icon_sz) * 0.5;
        push_clipped_block(
            bounds,
            Rect::new(icon_x, icon_y, icon_sz, icon_sz),
            4.0,
            animated,
            z,
            out,
        );

        let control_w = 44.0_f32.min(bounds.width() * 0.2);
        let control_h = 20.0_f32.min(avail_h * 0.45);
        let control_x = bounds.origin.x + bounds.width() - pad_x - control_w;
        let control_y = y + (avail_h - control_h) * 0.5;

        let text_x = icon_x + icon_sz + 14.0;
        let text_max_w = (control_x - text_x - 16.0).max(0.0);
        if text_max_w >= 16.0 {
            let title_h = 13.0_f32.min(avail_h * 0.25);
            let sub_h = 10.0_f32.min(avail_h * 0.20);
            let block_h = title_h + sub_h + 6.0;
            let title_y = y + (avail_h - block_h).max(0.0) * 0.5;
            let title_ratio = if idx % 2 == 0 { 0.42 } else { 0.34 };
            let sub_ratio = if idx % 2 == 0 { 0.66 } else { 0.54 };
            push_clipped_block(
                bounds,
                Rect::new(text_x, title_y, text_max_w * title_ratio, title_h),
                4.0,
                animated,
                z,
                out,
            );
            push_clipped_block(
                bounds,
                Rect::new(
                    text_x,
                    title_y + title_h + 6.0,
                    text_max_w * sub_ratio,
                    sub_h,
                ),
                4.0,
                animated,
                z,
                out,
            );
        }

        if control_x > text_x {
            push_clipped_block(
                bounds,
                Rect::new(control_x, control_y, control_w, control_h),
                control_h * 0.5,
                animated,
                z,
                out,
            );
        }
    }
}

#[expect(clippy::too_many_arguments)]
fn layout_detail_split(
    bounds: Rect,
    left_ratio: f32,
    gap: f32,
    list_rows: usize,
    detail_lines: usize,
    animated: bool,
    z: u16,
    out: &mut Vec<SkeletonDesc>,
) {
    let ratio = if left_ratio.is_finite() {
        left_ratio.clamp(0.2, 0.55)
    } else {
        0.34
    };
    let g = sanitize_non_negative(gap, 16.0).min(bounds.width() * 0.25);
    let left_w = ((bounds.width() - g) * ratio).max(0.0);
    let right_x = bounds.origin.x + left_w + g;
    let right_w = (bounds.origin.x + bounds.width() - right_x).max(0.0);

    if left_w >= 24.0 {
        let left_bounds = Rect::new(bounds.origin.x, bounds.origin.y, left_w, bounds.height());
        layout_list(
            left_bounds,
            list_rows.max(1),
            44.0,
            8.0,
            true,
            animated,
            z,
            out,
        );
    }

    if right_w >= 32.0 {
        // 右侧主标题 + 详情摘要块 + 正文多行占位。
        let title_h = 20.0_f32.min(bounds.height() * 0.16);
        push_clipped_block(
            bounds,
            Rect::new(right_x, bounds.origin.y, right_w * 0.54, title_h),
            4.0,
            animated,
            z,
            out,
        );

        let hero_y = bounds.origin.y + title_h + 12.0;
        let hero_h = (bounds.height() * 0.28).clamp(36.0, 120.0);
        if hero_y + 16.0 < bounds.origin.y + bounds.height() {
            push_clipped_block(
                bounds,
                Rect::new(
                    right_x,
                    hero_y,
                    right_w,
                    hero_h.min(bounds.origin.y + bounds.height() - hero_y),
                ),
                8.0,
                animated,
                z,
                out,
            );
        }

        let body_y = hero_y + hero_h + 16.0;
        let body_h = bounds.origin.y + bounds.height() - body_y;
        if body_h >= 14.0 {
            let body_bounds = Rect::new(right_x, body_y, right_w, body_h);
            layout_text_block(
                body_bounds,
                detail_lines.max(1),
                14.0,
                10.0,
                animated,
                z,
                out,
            );
        }
    }
}

fn layout_text_block(
    bounds: Rect,
    lines: usize,
    line_height: f32,
    gap: f32,
    animated: bool,
    z: u16,
    out: &mut Vec<SkeletonDesc>,
) {
    const LINE_RATIOS: [f32; 4] = [0.94, 1.0, 0.88, 0.76];
    let lh = sanitize_positive(line_height, 14.0).max(6.0);
    let g = sanitize_non_negative(gap, 10.0);
    let stride = lh + g;
    let count = lines.max(1);

    for idx in 0..count {
        let y = bounds.origin.y + (idx as f32) * stride;
        if y >= bounds.origin.y + bounds.height() {
            break;
        }
        let avail_h = (bounds.origin.y + bounds.height() - y).min(lh);
        if avail_h < 4.0 {
            break;
        }
        let ratio = if count > 1 && idx + 1 == count {
            0.58
        } else {
            LINE_RATIOS[idx % LINE_RATIOS.len()]
        };
        push_clipped_block(
            bounds,
            Rect::new(bounds.origin.x, y, bounds.width() * ratio, avail_h),
            4.0,
            animated,
            z,
            out,
        );
    }
}

#[expect(clippy::too_many_arguments)]
fn layout_table(
    bounds: Rect,
    columns: &[SkeletonColumnSpec],
    header_height: f32,
    row_height: f32,
    leading_checkbox_width: f32,
    show_header: bool,
    gap: f32,
    animated: bool,
    z: u16,
    out: &mut Vec<SkeletonDesc>,
) {
    if columns.is_empty() {
        return;
    }
    let hh = sanitize_positive(header_height, 32.0).max(16.0);
    let rh = sanitize_positive(row_height, 32.0).max(16.0);
    let g = sanitize_non_negative(gap, 0.0);
    let cbw = sanitize_non_negative(leading_checkbox_width, 0.0).min(bounds.width());
    let bounds_right = bounds.origin.x + bounds.width();
    let bounds_bottom = bounds.origin.y + bounds.height();

    let mut body_y = bounds.origin.y;
    if show_header {
        let avail_hh = (bounds_bottom - bounds.origin.y).min(hh);
        if avail_hh >= 10.0 {
            let bar_h = (avail_hh * 0.38).clamp(6.0, 12.0);
            let bar_y = bounds.origin.y + (avail_hh - bar_h) * 0.5;
            if cbw >= 14.0 {
                let cb_sz = (avail_hh * 0.48).clamp(10.0, 16.0).min(cbw - 4.0);
                let cb_x = bounds.origin.x + (cbw - cb_sz) * 0.5;
                let cb_y = bounds.origin.y + (avail_hh - cb_sz) * 0.5;
                push_clipped_block(
                    bounds,
                    Rect::new(cb_x, cb_y, cb_sz, cb_sz),
                    4.0,
                    animated,
                    z,
                    out,
                );
            }
            let mut col_x = bounds.origin.x + cbw;
            for col in columns {
                if col_x >= bounds_right {
                    break;
                }
                if col.hint == ColumnSkeletonHint::Hidden {
                    continue;
                }
                let col_w = sanitize_non_negative(col.width, 0.0);
                if col_w < 4.0 {
                    continue;
                }
                let pad_x = 8.0_f32.min(col_w * 0.15);
                let inner_w = (col_w - pad_x * 2.0).max(0.0);
                if inner_w >= 8.0 {
                    let bar_w = (inner_w * 0.52).max(8.0);
                    let bar_x = if col.hint == ColumnSkeletonHint::TextRight {
                        col_x + col_w - pad_x - bar_w
                    } else {
                        col_x + pad_x
                    };
                    push_clipped_block(
                        bounds,
                        Rect::new(bar_x, bar_y, bar_w, bar_h),
                        4.0,
                        animated,
                        z,
                        out,
                    );
                }
                col_x += col_w;
            }
        }
        body_y = bounds.origin.y + hh + g;
    }

    let stride = rh + g;
    if body_y >= bounds_bottom || stride <= 0.0 {
        return;
    }
    let body_h = bounds_bottom - body_y;
    let visible_rows = ((body_h + g) / stride).ceil().max(0.0) as usize;
    const TEXT_RATIOS: [f32; 3] = [0.72, 0.56, 0.64];
    const RIGHT_RATIOS: [f32; 2] = [0.55, 0.42];

    for row_idx in 0..visible_rows {
        let y = body_y + (row_idx as f32) * stride;
        if y >= bounds_bottom {
            break;
        }
        let avail_h = (bounds_bottom - y).min(rh);
        if avail_h < 10.0 {
            break;
        }
        let bar_h = (avail_h * 0.44).clamp(6.0, 14.0);
        let bar_y = y + (avail_h - bar_h) * 0.5;

        if cbw >= 14.0 {
            let cb_sz = (avail_h * 0.48).clamp(10.0, 16.0).min(cbw - 4.0);
            let cb_x = bounds.origin.x + (cbw - cb_sz) * 0.5;
            let cb_y = y + (avail_h - cb_sz) * 0.5;
            push_clipped_block(
                bounds,
                Rect::new(cb_x, cb_y, cb_sz, cb_sz),
                4.0,
                animated,
                z,
                out,
            );
        }

        let mut col_x = bounds.origin.x + cbw;
        for col in columns {
            if col_x >= bounds_right {
                break;
            }
            if col.hint == ColumnSkeletonHint::Hidden {
                continue;
            }
            let col_w = sanitize_non_negative(col.width, 0.0);
            if col_w < 4.0 {
                continue;
            }
            let pad_x = 8.0_f32.min(col_w * 0.15);
            let inner_w = (col_w - pad_x * 2.0).max(0.0);
            if inner_w >= 8.0 {
                match col.hint {
                    ColumnSkeletonHint::IconAndLabel => {
                        let icon_sz = (avail_h * 0.52).clamp(12.0, 18.0).min(inner_w * 0.35);
                        let icon_y = y + (avail_h - icon_sz) * 0.5;
                        let icon_x = col_x + pad_x;
                        push_clipped_block(
                            bounds,
                            Rect::new(icon_x, icon_y, icon_sz, icon_sz),
                            4.0,
                            animated,
                            z,
                            out,
                        );
                        let label_x = icon_x + icon_sz + 8.0;
                        let label_avail = (col_x + col_w - pad_x - label_x).max(0.0);
                        if label_avail >= 8.0 {
                            let ratio = TEXT_RATIOS[row_idx % TEXT_RATIOS.len()];
                            push_clipped_block(
                                bounds,
                                Rect::new(label_x, bar_y, label_avail * ratio, bar_h),
                                4.0,
                                animated,
                                z,
                                out,
                            );
                        }
                    }
                    ColumnSkeletonHint::TextLeft => {
                        let ratio = TEXT_RATIOS[row_idx % TEXT_RATIOS.len()];
                        push_clipped_block(
                            bounds,
                            Rect::new(col_x + pad_x, bar_y, inner_w * ratio, bar_h),
                            4.0,
                            animated,
                            z,
                            out,
                        );
                    }
                    ColumnSkeletonHint::TextRight => {
                        let ratio = RIGHT_RATIOS[row_idx % RIGHT_RATIOS.len()];
                        let bar_w = inner_w * ratio;
                        let bar_x = col_x + col_w - pad_x - bar_w;
                        push_clipped_block(
                            bounds,
                            Rect::new(bar_x, bar_y, bar_w, bar_h),
                            4.0,
                            animated,
                            z,
                            out,
                        );
                    }
                    ColumnSkeletonHint::Badge => {
                        let badge_w = (inner_w * 0.58).clamp(24.0, 64.0).min(inner_w);
                        push_clipped_block(
                            bounds,
                            Rect::new(col_x + pad_x, bar_y, badge_w, bar_h),
                            bar_h * 0.5,
                            animated,
                            z,
                            out,
                        );
                    }
                    ColumnSkeletonHint::Hidden => {}
                }
            }
            col_x += col_w;
        }
    }
}

#[expect(clippy::too_many_arguments)]
fn layout_tree(
    bounds: Rect,
    rows: usize,
    row_height: f32,
    indent_px: f32,
    gap: f32,
    animated: bool,
    z: u16,
    out: &mut Vec<SkeletonDesc>,
) {
    const DEPTH_PATTERN: [usize; 8] = [0, 1, 2, 1, 2, 2, 0, 1];
    const WIDTH_RATIOS: [f32; 4] = [0.58, 0.44, 0.66, 0.50];

    let rh = sanitize_positive(row_height, 28.0).max(16.0);
    let g = sanitize_non_negative(gap, 4.0);
    let ind = sanitize_non_negative(indent_px, 16.0).clamp(0.0, bounds.width() * 0.25);
    let stride = rh + g;
    let auto_rows = ((bounds.height() + g) / stride).floor().max(1.0) as usize;
    let row_count = if rows == 0 { auto_rows } else { rows };
    let bounds_right = bounds.origin.x + bounds.width();
    let bounds_bottom = bounds.origin.y + bounds.height();

    for idx in 0..row_count {
        let y = bounds.origin.y + (idx as f32) * stride;
        if y >= bounds_bottom {
            break;
        }
        let avail_h = (bounds_bottom - y).min(rh);
        if avail_h < 10.0 {
            break;
        }
        let depth = DEPTH_PATTERN[idx % DEPTH_PATTERN.len()];
        let row_x = (bounds.origin.x + (depth as f32) * ind).min(bounds_right - 16.0);
        let row_w = (bounds_right - row_x).max(0.0);
        if row_w < 16.0 {
            continue;
        }

        let icon_sz = (avail_h * 0.52).clamp(12.0, 16.0).min(row_w * 0.35);
        let icon_y = y + (avail_h - icon_sz) * 0.5;
        push_clipped_block(
            bounds,
            Rect::new(row_x, icon_y, icon_sz, icon_sz),
            4.0,
            animated,
            z,
            out,
        );

        let text_x = row_x + icon_sz + 8.0;
        let text_avail = (bounds_right - text_x).max(0.0);
        if text_avail >= 8.0 {
            let bar_h = (avail_h * 0.44).clamp(6.0, 13.0);
            let bar_y = y + (avail_h - bar_h) * 0.5;
            let ratio = WIDTH_RATIOS[idx % WIDTH_RATIOS.len()];
            push_clipped_block(
                bounds,
                Rect::new(text_x, bar_y, text_avail * ratio, bar_h),
                4.0,
                animated,
                z,
                out,
            );
        }
    }
}

#[expect(clippy::too_many_arguments)]
fn layout_property_grid(
    bounds: Rect,
    rows: usize,
    label_width: f32,
    row_height: f32,
    gap: f32,
    animated: bool,
    z: u16,
    out: &mut Vec<SkeletonDesc>,
) {
    const LABEL_RATIOS: [f32; 3] = [0.76, 0.62, 0.84];
    const VALUE_RATIOS: [f32; 3] = [0.72, 0.54, 0.86];

    let rh = sanitize_positive(row_height, 28.0).max(16.0);
    let g = sanitize_non_negative(gap, 6.0);
    let stride = rh + g;
    let auto_rows = ((bounds.height() + g) / stride).floor().max(1.0) as usize;
    let row_count = if rows == 0 { auto_rows } else { rows };
    let bounds_bottom = bounds.origin.y + bounds.height();

    let col_gap = 12.0_f32.min(bounds.width() * 0.1);
    let lw = sanitize_positive(label_width, bounds.width() * 0.36)
        .min((bounds.width() - col_gap).max(0.0) * 0.65)
        .max(0.0);
    let val_x = bounds.origin.x + lw + col_gap;
    let val_w = (bounds.origin.x + bounds.width() - val_x).max(0.0);

    for idx in 0..row_count {
        let y = bounds.origin.y + (idx as f32) * stride;
        if y >= bounds_bottom {
            break;
        }
        let avail_h = (bounds_bottom - y).min(rh);
        if avail_h < 10.0 {
            break;
        }
        let bar_h = (avail_h * 0.44).clamp(6.0, 13.0);
        let bar_y = y + (avail_h - bar_h) * 0.5;

        if lw >= 8.0 {
            let lr = LABEL_RATIOS[idx % LABEL_RATIOS.len()];
            push_clipped_block(
                bounds,
                Rect::new(bounds.origin.x, bar_y, lw * lr, bar_h),
                4.0,
                animated,
                z,
                out,
            );
        }
        if val_w >= 8.0 {
            let vr = VALUE_RATIOS[idx % VALUE_RATIOS.len()];
            push_clipped_block(
                bounds,
                Rect::new(val_x, bar_y, val_w * vr, bar_h),
                4.0,
                animated,
                z,
                out,
            );
        }
    }
}

fn sanitize_positive(value: f32, fallback: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        fallback
    }
}

fn sanitize_non_negative(value: f32, fallback: f32) -> f32 {
    if value.is_finite() && value >= 0.0 {
        value
    } else {
        fallback
    }
}

/// 加载就绪后从占位符衔接至真实内容的过渡方式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum LoadingRevealMode {
    /// 微升入场加淡入（消费 `MotionToken::PageEntrance`）。
    #[default]
    Entrance,
    /// 纯交叉淡入淡出（消费 `MotionToken::OverlayEnter`）。
    CrossFade,
}

impl LoadingRevealMode {
    /// 返回该过渡方式对应的 [`MotionToken`]。
    #[must_use]
    pub const fn motion_token(self) -> MotionToken {
        match self {
            Self::Entrance => MotionToken::PageEntrance,
            Self::CrossFade => MotionToken::OverlayEnter,
        }
    }
}

/// 分级加载门控当前所处的视觉层级（T1 初始占位 vs T2 慢加载升级占位）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum LoadingTier {
    /// 第一级可见占位（T1）。
    #[default]
    Initial,
    /// 第二级慢加载升级占位（T2）。
    Escalated,
}

/// 加载占位视觉策略（声明加载期应展示的占位形态）。
#[derive(Clone, Debug, PartialEq)]
pub enum LoadingVisualStrategy {
    /// 解析矢量加载环（[`SpinnerDesc`]）。
    Spinner,
    /// 结构化骨架屏预设（[`SkeletonPreset`]）。
    Skeleton(SkeletonPreset),
    /// 宿主自定义占位视图（由调用方自行绘制）。
    Custom,
    /// 分级升级策略：T1 展示 `initial`，自 T1 显现后超过 `escalate_after_ms`（到达 T2）自动升级为 `slow`。
    Escalating {
        /// T1 阶段初始视觉策略。
        initial: Box<LoadingVisualStrategy>,
        /// T2 阶段慢加载升级视觉策略。
        slow: Box<LoadingVisualStrategy>,
        /// 自 T1 显现起算升级至 T2 的等待时长（毫秒）。
        escalate_after_ms: u32,
    },
}

impl LoadingVisualStrategy {
    /// 构造由 T1 初始形态升级至 T2 慢加载形态的策略。
    #[must_use]
    pub fn escalating(initial: Self, slow: Self, escalate_after_ms: u32) -> Self {
        Self::Escalating {
            initial: Box::new(initial),
            slow: Box::new(slow),
            escalate_after_ms,
        }
    }

    /// 返回该视觉策略内建的 T1 -> T2 升级等待时长（毫秒）；非升级策略返回 `None`。
    #[must_use]
    pub const fn escalate_after_ms(&self) -> Option<u32> {
        match self {
            Self::Escalating {
                escalate_after_ms, ..
            } => Some(*escalate_after_ms),
            Self::Spinner | Self::Skeleton(_) | Self::Custom => None,
        }
    }

    /// 按当前 [`LoadingTier`] 解析实际应呈现的叶子视觉策略。
    #[must_use]
    pub fn active_for_tier(&self, tier: LoadingTier) -> &Self {
        match self {
            Self::Escalating { initial, slow, .. } => match tier {
                LoadingTier::Initial => initial.active_for_tier(tier),
                LoadingTier::Escalated => slow.active_for_tier(tier),
            },
            other => other,
        }
    }
}

/// 分级加载策略：统一声明静默防闪烁延迟（T1）、慢加载升级窗（T2）、共享最短停留预算与视觉策略。
#[derive(Clone, Debug, PartialEq)]
pub struct LoadingTierPolicy {
    /// T1 延迟显现阈值（毫秒）；`0` 表示立即进入第一级可见态。
    pub delay_ms: u32,
    /// T1 与 T2 共享的单次最短停留时长（毫秒），自首次显现（T1）起算。
    pub min_visible_ms: u32,
    /// 可选 T2 升级等待时长（毫秒，自 T1 首次显现起算）；`None` 表示单级不升级。
    pub escalate_after_ms: Option<u32>,
    /// 就绪后从占位符衔接至真实内容的过渡方式。
    pub reveal_mode: LoadingRevealMode,
    /// 视觉呈现策略。
    pub visual: LoadingVisualStrategy,
}

impl LoadingTierPolicy {
    /// 静默等待 `delay_ms` 后展示解析矢量 `Spinner`（单级不升级）。
    #[must_use]
    pub fn silent_then_spinner(delay_ms: u32) -> Self {
        Self {
            delay_ms,
            min_visible_ms: DEFAULT_LOADING_MIN_VISIBLE_MS,
            escalate_after_ms: None,
            reveal_mode: LoadingRevealMode::Entrance,
            visual: LoadingVisualStrategy::Spinner,
        }
    }

    /// 静默等待 `delay_ms` 后展示结构化骨架屏（单级不升级）。
    #[must_use]
    pub fn silent_then_skeleton(delay_ms: u32, preset: SkeletonPreset) -> Self {
        Self {
            delay_ms,
            min_visible_ms: DEFAULT_LOADING_MIN_VISIBLE_MS,
            escalate_after_ms: None,
            reveal_mode: LoadingRevealMode::Entrance,
            visual: LoadingVisualStrategy::Skeleton(preset),
        }
    }

    /// 三段分级加载：静默至 `t1_ms` 显示 `Spinner`，持续至 `t2_ms`（自加载起点计）升级为结构化骨架屏。
    ///
    /// 若 `t2_ms <= t1_ms`，则 T1 显现瞬间即处于 T2 骨架屏层级（`escalate_after_ms = 0`）。
    #[must_use]
    pub fn tiered_spinner_to_skeleton(t1_ms: u32, t2_ms: u32, preset: SkeletonPreset) -> Self {
        let escalate_after_ms = t2_ms.saturating_sub(t1_ms);
        Self {
            delay_ms: t1_ms,
            min_visible_ms: DEFAULT_LOADING_MIN_VISIBLE_MS,
            escalate_after_ms: Some(escalate_after_ms),
            reveal_mode: LoadingRevealMode::Entrance,
            visual: LoadingVisualStrategy::escalating(
                LoadingVisualStrategy::Spinner,
                LoadingVisualStrategy::Skeleton(preset),
                escalate_after_ms,
            ),
        }
    }

    /// 零延迟立即展示 `Spinner`。
    #[must_use]
    pub fn immediate_spinner() -> Self {
        Self::silent_then_spinner(0)
    }

    /// 零延迟立即展示结构化骨架屏。
    #[must_use]
    pub fn immediate_skeleton(preset: SkeletonPreset) -> Self {
        Self::silent_then_skeleton(0, preset)
    }

    /// 继承全局 [`unbound_theme::LoadingFeedbackPolicy`] 静默等待后展示解析矢量 `Spinner`。
    #[must_use]
    pub fn from_policy_spinner(policy: unbound_theme::LoadingFeedbackPolicy) -> Self {
        let normalized = policy.normalized();
        Self::silent_then_spinner(normalized.delay_ms)
            .with_min_visible_ms(normalized.min_visible_ms)
    }

    /// 继承全局 [`unbound_theme::LoadingFeedbackPolicy`] 静默等待后展示结构化骨架屏。
    #[must_use]
    pub fn from_policy_skeleton(
        policy: unbound_theme::LoadingFeedbackPolicy,
        preset: SkeletonPreset,
    ) -> Self {
        let normalized = policy.normalized();
        Self::silent_then_skeleton(normalized.delay_ms, preset)
            .with_min_visible_ms(normalized.min_visible_ms)
    }

    /// 将当前分级策略的静默延迟与最短停留时间同步为指定 [`unbound_theme::LoadingFeedbackPolicy`]。
    #[must_use]
    pub const fn with_feedback_policy(
        mut self,
        policy: unbound_theme::LoadingFeedbackPolicy,
    ) -> Self {
        let normalized = policy.normalized();
        self.delay_ms = normalized.delay_ms;
        self.min_visible_ms = normalized.min_visible_ms;
        self
    }

    /// 设置 T1 与 T2 共享的单次最短停留时长（毫秒）。
    #[must_use]
    pub const fn with_min_visible_ms(mut self, min_visible_ms: u32) -> Self {
        self.min_visible_ms = min_visible_ms;
        self
    }

    /// 设置就绪后的衔接过渡模式。
    #[must_use]
    pub const fn with_reveal_mode(mut self, reveal_mode: LoadingRevealMode) -> Self {
        self.reveal_mode = reveal_mode;
        self
    }

    /// 导出对应的纯值 [`LoadingGateConfig`]（供 [`LoadingGateState`] 消费）。
    #[must_use]
    pub fn gate_config(&self) -> LoadingGateConfig {
        let escalate = self.escalate_after_ms.or_else(|| self.visual.escalate_after_ms());
        LoadingGateConfig {
            delay_ms: self.delay_ms,
            min_visible_ms: self.min_visible_ms,
            escalate_after_ms: escalate,
            reveal_mode: self.reveal_mode,
        }
    }

    /// 解析给定 [`LoadingTier`] 下应呈现的视觉策略。
    #[must_use]
    pub fn active_visual(&self, tier: LoadingTier) -> &LoadingVisualStrategy {
        self.visual.active_for_tier(tier)
    }
}

/// 防闪烁加载门控配置。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct LoadingGateConfig {
    /// 延迟显现阈值（毫秒）；`0` 表示立即显示占位符。
    pub delay_ms: u32,
    /// 占位符显现后的最短停留时长（毫秒）；`0` 表示不强制最短停留。
    /// 在 T1 与 T2 之间共享单次预算（自首次显现即 T1 起算）。
    pub min_visible_ms: u32,
    /// 可选 T2 慢加载升级等待时长（毫秒，自 T1 首次显现起算）；`None` 表示不启用分级升级。
    pub escalate_after_ms: Option<u32>,
    /// 就绪后从占位符衔接至真实内容的过渡方式。
    pub reveal_mode: LoadingRevealMode,
}

impl Default for LoadingGateConfig {
    fn default() -> Self {
        Self {
            delay_ms: DEFAULT_LOADING_DELAY_MS,
            min_visible_ms: DEFAULT_LOADING_MIN_VISIBLE_MS,
            escalate_after_ms: None,
            reveal_mode: LoadingRevealMode::Entrance,
        }
    }
}

impl LoadingGateConfig {
    /// 创建立即显示占位符（`delay_ms = 0`）的门控配置。
    #[must_use]
    pub const fn immediate() -> Self {
        Self {
            delay_ms: 0,
            min_visible_ms: DEFAULT_LOADING_MIN_VISIBLE_MS,
            escalate_after_ms: None,
            reveal_mode: LoadingRevealMode::Entrance,
        }
    }

    /// 从运行时全局 [`unbound_theme::LoadingFeedbackPolicy`] 构建防闪烁加载门控配置。
    #[must_use]
    pub const fn from_policy(policy: unbound_theme::LoadingFeedbackPolicy) -> Self {
        let normalized = policy.normalized();
        Self {
            delay_ms: normalized.delay_ms,
            min_visible_ms: normalized.min_visible_ms,
            escalate_after_ms: None,
            reveal_mode: LoadingRevealMode::Entrance,
        }
    }

    /// 从 [`LoadingTierPolicy`] 提取对应的门控时间窗配置。
    #[must_use]
    pub fn from_tier_policy(policy: &LoadingTierPolicy) -> Self {
        policy.gate_config()
    }

    /// 设置延迟显现阈值（毫秒）。
    #[must_use]
    pub const fn with_delay_ms(mut self, delay_ms: u32) -> Self {
        self.delay_ms = delay_ms;
        self
    }

    /// 设置占位符最短停留时长（毫秒，T1 与 T2 共享单次预算）。
    #[must_use]
    pub const fn with_min_visible_ms(mut self, min_visible_ms: u32) -> Self {
        self.min_visible_ms = min_visible_ms;
        self
    }

    /// 设置 T1 -> T2 升级等待时长（毫秒，自 T1 首次显现起算）。
    #[must_use]
    pub const fn with_escalate_after_ms(mut self, escalate_after_ms: Option<u32>) -> Self {
        self.escalate_after_ms = escalate_after_ms;
        self
    }

    /// 设置就绪后的衔接过渡模式。
    #[must_use]
    pub const fn with_reveal_mode(mut self, reveal_mode: LoadingRevealMode) -> Self {
        self.reveal_mode = reveal_mode;
        self
    }

    fn delay_secs(self) -> f32 {
        (self.delay_ms as f32) * 0.001
    }

    fn min_visible_secs(self) -> f32 {
        (self.min_visible_ms as f32) * 0.001
    }

    fn escalate_secs(self) -> Option<f32> {
        self.escalate_after_ms.map(|ms| (ms as f32) * 0.001)
    }
}

/// 防闪烁加载门控状态机所处的生命周期阶段。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum LoadingGatePhase {
    /// 非加载态或就绪过渡已完全收敛，真实内容完全可见。
    Ready,
    /// 加载中但尚未达到 `delay_ms` 阈值，暂不展示占位符以避免瞬闪。
    PendingDelay,
    /// 占位符已显现，并受 `min_visible_ms` 最短停留保护。
    Visible,
    /// 数据已就绪，正在执行从占位符到真实内容的平滑衔接过渡。
    Revealing,
}

/// 内置防闪烁加载门控状态机。
///
/// 统一治理静默延迟显现（T1，默认 `250ms`，支持 `0ms` 立即显现）、慢加载分级升级（T2）、
/// 跨 T1/T2 共享单次最短停留防闪烁（默认 `200ms`）、
/// 离散 0-FPS 精确单次唤醒（[`Self::next_discrete_wake_ms`]）与连续动效分离
/// （[`Self::needs_continuous_animation`]），以及就绪后消费 `unbound-anim`
/// [`MotionToken`] / [`MotionPolicy`] 的平滑衔接过渡。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoadingGateState {
    config: LoadingGateConfig,
    loading: bool,
    phase: LoadingGatePhase,
    tier: LoadingTier,
    delay_elapsed: f32,
    visible_elapsed: f32,
    reveal_tween: Tween,
    skeleton: SkeletonState,
    spinner: SpinnerState,
}

impl Default for LoadingGateState {
    fn default() -> Self {
        Self::new()
    }
}

impl LoadingGateState {
    /// 创建默认配置、初始处于 [`LoadingGatePhase::Ready`] 的加载门控状态机。
    #[must_use]
    pub fn new() -> Self {
        Self::with_config(LoadingGateConfig::default())
    }

    /// 使用指定配置创建初始处于 [`LoadingGatePhase::Ready`] 的加载门控状态机。
    #[must_use]
    pub fn with_config(config: LoadingGateConfig) -> Self {
        Self {
            config,
            loading: false,
            phase: LoadingGatePhase::Ready,
            tier: LoadingTier::Initial,
            delay_elapsed: 0.0,
            visible_elapsed: 0.0,
            reveal_tween: Tween::settled(1.0, config.reveal_mode.motion_token()),
            skeleton: SkeletonState::new(),
            spinner: SpinnerState::new(),
        }
    }

    /// 基于 [`LoadingTierPolicy`] 创建初始处于 [`LoadingGatePhase::Ready`] 的加载门控状态机。
    #[must_use]
    pub fn from_tier_policy(policy: &LoadingTierPolicy) -> Self {
        Self::with_config(policy.gate_config())
    }

    /// 创建初始即处于加载中的门控状态机（当 `delay_ms == 0` 时立即进入 `Visible`）。
    #[must_use]
    pub fn loading(config: LoadingGateConfig) -> Self {
        let mut state = Self::with_config(config);
        state.loading = true;
        state.reveal_tween = Tween::settled(0.0, state.config.reveal_mode.motion_token());
        if state.config.delay_ms == 0 {
            state.phase = LoadingGatePhase::Visible;
            state.update_escalation();
        } else {
            state.phase = LoadingGatePhase::PendingDelay;
        }
        state
    }

    /// 基于 [`LoadingTierPolicy`] 创建初始即处于加载中的门控状态机。
    #[must_use]
    pub fn loading_with_tier_policy(policy: &LoadingTierPolicy) -> Self {
        Self::loading(policy.gate_config())
    }

    /// 返回当前门控配置。
    #[must_use]
    pub const fn config(&self) -> LoadingGateConfig {
        self.config
    }

    /// 更新门控配置。
    pub fn set_config(&mut self, config: LoadingGateConfig) {
        self.config = config;
        if self.phase == LoadingGatePhase::PendingDelay && self.config.delay_ms == 0 {
            self.phase = LoadingGatePhase::Visible;
            self.tier = LoadingTier::Initial;
            self.visible_elapsed = 0.0;
            self.reveal_tween = Tween::settled(0.0, self.config.reveal_mode.motion_token());
            self.update_escalation();
        } else if self.phase == LoadingGatePhase::Visible {
            self.update_escalation();
        }
    }

    /// 更新加载信号并在 [`MotionPolicy`] 下立即处理揭示过渡瞬切。
    pub fn set_loading_with_policy(&mut self, loading: bool, policy: MotionPolicy) {
        if self.loading == loading {
            return;
        }
        self.loading = loading;
        if loading {
            self.delay_elapsed = 0.0;
            self.visible_elapsed = 0.0;
            self.tier = LoadingTier::Initial;
            self.reveal_tween = Tween::settled(0.0, self.config.reveal_mode.motion_token());
            if self.config.delay_ms == 0 {
                self.phase = LoadingGatePhase::Visible;
                self.update_escalation();
            } else {
                self.phase = LoadingGatePhase::PendingDelay;
            }
            return;
        }

        // 加载结束：若仍在延迟期内（从未展示占位符），直接就绪避免无谓闪烁。
        match self.phase {
            LoadingGatePhase::PendingDelay => {
                self.phase = LoadingGatePhase::Ready;
                self.tier = LoadingTier::Initial;
                self.delay_elapsed = 0.0;
                self.visible_elapsed = 0.0;
                self.reveal_tween.snap_to(1.0);
            }
            LoadingGatePhase::Visible => {
                if self.visible_elapsed >= self.config.min_visible_secs() {
                    self.begin_reveal(policy);
                }
            }
            LoadingGatePhase::Revealing | LoadingGatePhase::Ready => {}
        }
    }

    /// 原始加载输入信号是否为 `true`。
    #[must_use]
    pub const fn is_loading(&self) -> bool {
        self.loading
    }

    /// 当前门控生命周期阶段。
    #[must_use]
    pub const fn phase(&self) -> LoadingGatePhase {
        self.phase
    }

    /// 当前可见占位所处的分级层级（T1 [`LoadingTier::Initial`] 或 T2 [`LoadingTier::Escalated`]）。
    #[must_use]
    pub const fn tier(&self) -> LoadingTier {
        self.tier
    }

    /// 是否已升级至 T2 慢加载层级。
    #[must_use]
    pub const fn is_escalated(&self) -> bool {
        matches!(self.tier, LoadingTier::Escalated)
    }

    /// 外围无障碍容器是否应播报 `busy` 状态（`PendingDelay` 与 `Visible` 阶段为 `true`）。
    #[must_use]
    pub const fn is_busy(&self) -> bool {
        matches!(
            self.phase,
            LoadingGatePhase::PendingDelay | LoadingGatePhase::Visible
        )
    }

    /// 当前帧是否应绘制加载占位符（骨架屏或 Spinner 回退）。
    #[must_use]
    pub fn show_placeholder(&self) -> bool {
        match self.phase {
            LoadingGatePhase::Visible => true,
            LoadingGatePhase::Revealing => self.placeholder_opacity() > 0.0,
            LoadingGatePhase::Ready | LoadingGatePhase::PendingDelay => false,
        }
    }

    /// 真实内容是否已就绪可挂载与恢复持久化滚动偏移（`Revealing` 与 `Ready` 阶段为 `true`）。
    #[must_use]
    pub const fn content_ready(&self) -> bool {
        matches!(
            self.phase,
            LoadingGatePhase::Revealing | LoadingGatePhase::Ready
        )
    }

    /// 真实内容当前不透明度 `[0.0, 1.0]`。
    #[must_use]
    pub fn content_opacity(&self) -> f32 {
        match self.phase {
            LoadingGatePhase::Ready => 1.0,
            LoadingGatePhase::PendingDelay | LoadingGatePhase::Visible => 0.0,
            LoadingGatePhase::Revealing => self.reveal_tween.value().clamp(0.0, 1.0),
        }
    }

    /// 占位符当前不透明度 `[0.0, 1.0]`。
    #[must_use]
    pub fn placeholder_opacity(&self) -> f32 {
        match self.phase {
            LoadingGatePhase::Visible => 1.0,
            LoadingGatePhase::Revealing => (1.0 - self.reveal_tween.value()).clamp(0.0, 1.0),
            LoadingGatePhase::Ready | LoadingGatePhase::PendingDelay => 0.0,
        }
    }

    /// 真实内容在 `Entrance` 衔接过渡期的垂直位移偏移（逻辑像素）；`CrossFade` 或禁用 `Movement` 下恒为 `0.0`。
    #[must_use]
    pub fn content_offset_y(&self, policy: MotionPolicy) -> f32 {
        if policy.should_snap_for(MotionCategory::Movement, false)
            || self.phase != LoadingGatePhase::Revealing
            || self.config.reveal_mode != LoadingRevealMode::Entrance
        {
            return 0.0;
        }
        (1.0 - self.reveal_tween.value()).clamp(0.0, 1.0) * LOADING_ENTRANCE_OFFSET_Y
    }

    /// 内部骨架扫光动画状态。
    #[must_use]
    pub const fn skeleton_state(&self) -> &SkeletonState {
        &self.skeleton
    }

    /// 内部回退加载环动画状态。
    #[must_use]
    pub const fn spinner_state(&self) -> &SpinnerState {
        &self.spinner
    }

    /// 返回下一次离散时间阈值的精确剩余等待毫秒数（供运行时以 `AnimationDemand::After` 实现 0-FPS 单次唤醒）。
    ///
    /// - `PendingDelay` 阶段：返回距离 T1 显现的精确剩余毫秒数；
    /// - `Visible` 阶段：返回距离 T1 -> T2 升级或（数据已就绪时）距离 `min_visible_ms` 满期的最近剩余毫秒数；
    /// - `Ready`、`Revealing` 或无待触发离散阈值时返回 `None`。
    #[must_use]
    pub fn next_discrete_wake_ms(&self) -> Option<u32> {
        const EPS_SECS: f32 = 1e-6;
        let to_wake_ms = |rem: f32| -> Option<u32> {
            (rem > EPS_SECS).then(|| ((rem * 1000.0) - 1e-3).ceil().max(1.0) as u32)
        };
        match self.phase {
            LoadingGatePhase::Ready | LoadingGatePhase::Revealing => None,
            LoadingGatePhase::PendingDelay => {
                to_wake_ms(self.config.delay_secs() - self.delay_elapsed)
            }
            LoadingGatePhase::Visible => {
                let esc_rem = if self.tier == LoadingTier::Initial {
                    self.config
                        .escalate_secs()
                        .and_then(|esc_secs| to_wake_ms(esc_secs - self.visible_elapsed))
                } else {
                    None
                };
                let min_rem = if !self.loading {
                    to_wake_ms(self.config.min_visible_secs() - self.visible_elapsed)
                } else {
                    None
                };
                match (esc_rem, min_rem) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (Some(a), None) => Some(a),
                    (None, Some(b)) => Some(b),
                    (None, None) => None,
                }
            }
        }
    }

    /// 判断当前门控是否需要连续 60fps 帧循环动画。
    ///
    /// 仅在 `Visible` 且允许装饰动效，或未收敛 `Revealing` 且允许对应揭示分类动效时为 `true`；
    /// `PendingDelay`、`Ready` 与分类被抑制时恒为 `false`（绝不空转）。
    #[must_use]
    pub fn needs_continuous_animation(&self, policy: MotionPolicy) -> bool {
        match self.phase {
            LoadingGatePhase::Ready | LoadingGatePhase::PendingDelay => false,
            LoadingGatePhase::Visible => !policy.should_snap_for(MotionCategory::Decorative, false),
            LoadingGatePhase::Revealing => {
                let reveal_cat = self.config.reveal_mode.motion_token().category();
                !policy.should_snap_for(reveal_cat, false) && !self.reveal_tween.is_settled()
            }
        }
    }

    /// 判断当前门控在给定 [`MotionPolicy`] 下是否仍存在活跃动画或待触发离散计时。
    #[must_use]
    pub fn is_animating(&self, policy: MotionPolicy) -> bool {
        self.needs_continuous_animation(policy) || self.next_discrete_wake_ms().is_some()
    }

    /// 在给定 [`MotionPolicy`] 下推进 `dt` 秒；若仍存在活跃动画或待触发计时则返回 `true`，收敛或休眠后返回 `false`。
    pub fn tick(&mut self, dt: f32, policy: MotionPolicy) -> bool {
        let clean_dt = if dt.is_finite() && dt > 0.0 { dt } else { 0.0 };

        const THRESHOLD_EPS_SECS: f32 = 1e-6;
        match self.phase {
            LoadingGatePhase::Ready => false,
            LoadingGatePhase::PendingDelay => {
                self.delay_elapsed += clean_dt;
                let delay_secs = self.config.delay_secs();
                if self.delay_elapsed + THRESHOLD_EPS_SECS >= delay_secs {
                    let overflow = (self.delay_elapsed - delay_secs).max(0.0);
                    self.phase = LoadingGatePhase::Visible;
                    self.tier = LoadingTier::Initial;
                    self.visible_elapsed = overflow;
                    self.reveal_tween = Tween::settled(0.0, self.config.reveal_mode.motion_token());
                    self.update_escalation();
                    self.advance_placeholder_anim(overflow, policy);
                    if !self.loading
                        && self.visible_elapsed + THRESHOLD_EPS_SECS
                            >= self.config.min_visible_secs()
                    {
                        self.begin_reveal(policy);
                    }
                }
                self.is_animating(policy)
            }
            LoadingGatePhase::Visible => {
                self.visible_elapsed += clean_dt;
                self.update_escalation();
                self.advance_placeholder_anim(clean_dt, policy);
                let min_visible_secs = self.config.min_visible_secs();
                if !self.loading && self.visible_elapsed + THRESHOLD_EPS_SECS >= min_visible_secs {
                    let overflow = (self.visible_elapsed - min_visible_secs).max(0.0);
                    self.begin_reveal(policy);
                    if self.phase == LoadingGatePhase::Revealing
                        && overflow > 0.0
                        && !self.reveal_tween.step(overflow, policy)
                    {
                        self.finish_ready();
                    }
                }
                self.is_animating(policy)
            }
            LoadingGatePhase::Revealing => {
                let reveal_cat = self.config.reveal_mode.motion_token().category();
                if policy.should_snap_for(reveal_cat, false) {
                    self.finish_ready();
                    return false;
                }
                self.advance_placeholder_anim(clean_dt, policy);
                if !self.reveal_tween.step(clean_dt, policy) {
                    self.finish_ready();
                    return false;
                }
                true
            }
        }
    }

    fn update_escalation(&mut self) {
        const THRESHOLD_EPS_SECS: f32 = 1e-6;
        if self.tier == LoadingTier::Initial
            && self
                .config
                .escalate_secs()
                .is_some_and(|esc_secs| self.visible_elapsed + THRESHOLD_EPS_SECS >= esc_secs)
        {
            self.tier = LoadingTier::Escalated;
        }
    }

    fn advance_placeholder_anim(&mut self, dt: f32, policy: MotionPolicy) {
        if dt <= 0.0 {
            return;
        }
        let _ = self.skeleton.tick_with_policy(dt, true, policy);
        let _ = self.spinner.tick_with_policy(dt, true, policy);
    }

    fn begin_reveal(&mut self, policy: MotionPolicy) {
        let reveal_cat = self.config.reveal_mode.motion_token().category();
        if policy.should_snap_for(reveal_cat, false) {
            self.finish_ready();
            return;
        }
        self.phase = LoadingGatePhase::Revealing;
        self.reveal_tween = Tween::new(0.0, 1.0, self.config.reveal_mode.motion_token());
        if self.reveal_tween.is_settled() {
            self.finish_ready();
        }
    }

    fn finish_ready(&mut self) {
        self.phase = LoadingGatePhase::Ready;
        self.reveal_tween.snap_to(1.0);
    }
}

/// 外围加载占位容器配置与发射入口。
///
/// - 当 `preset` 为 `Some(...)` 时发射结构化骨架块，且仅在外围容器输出 `Role::Status` + `Live::Polite`
///   （以及忙时 `busy` 语义），绝不将单个装饰矩形暴露为独立无障碍节点；
/// - 当 `preset` 为 `None` 时自动回退为居中解析矢量 `primitive::arc_stroke` 实现的 [`SpinnerDesc`]，
///   严格保持恒定 2 图元输出。
#[derive(Clone, Debug, PartialEq)]
pub struct LoadingPlaceholder {
    /// 容器边界矩形。
    pub rect: Rect,
    /// 可选结构化骨架预设；为 `None` 时默认回退为解析矢量 `Spinner`。
    pub preset: Option<SkeletonPreset>,
    /// 是否启用扫光/旋转动画（受 `MotionPolicy::reduced_motion` 约束）。
    pub animated: bool,
    /// 可选外部注入的全局同步扫光相位 `[0.0, 1.0)`。
    pub shared_phase: Option<f32>,
    /// 容器附加不透明度乘子 `[0.0, 1.0]`。
    pub opacity: f32,
    /// 外围实时区域无障碍标签（默认 `"Loading"`）。
    pub label: String,
    /// 基础绘制顺序键。
    pub z: u16,
}

impl LoadingPlaceholder {
    /// 创建默认回退为 `Spinner` 的加载占位容器配置。
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            preset: None,
            animated: true,
            shared_phase: None,
            opacity: 1.0,
            label: "Loading".to_owned(),
            z: 400,
        }
    }

    /// 指定结构化骨架预设。
    #[must_use]
    pub fn with_preset(mut self, preset: SkeletonPreset) -> Self {
        self.preset = Some(preset);
        self
    }

    /// 指定可选骨架预设（`None` 时回退为解析矢量 `Spinner`）。
    #[must_use]
    pub fn with_optional_preset(mut self, preset: Option<SkeletonPreset>) -> Self {
        self.preset = preset;
        self
    }

    /// 设置是否启用占位动画。
    #[must_use]
    pub const fn with_animated(mut self, animated: bool) -> Self {
        self.animated = animated;
        self
    }

    /// 注入外部统一全局扫光相位（如 `ShimmerClock`）。
    #[must_use]
    pub fn with_shared_phase(mut self, phase: Option<f32>) -> Self {
        self.shared_phase = phase.map(|p| if p.is_finite() { p.rem_euclid(1.0) } else { 0.0 });
        self
    }

    /// 设置整体不透明度乘子。
    #[must_use]
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self
    }

    /// 设置外围实时区域无障碍播报标签。
    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    /// 基于 [`LoadingGateState`] 发射外围加载占位容器（骨架预设或 `Spinner` 回退）。
    #[must_use]
    pub fn render_for_gate(&self, gate: &LoadingGateState, policy: MotionPolicy) -> WidgetOutput {
        let effective_opacity = self.opacity.clamp(0.0, 1.0) * gate.placeholder_opacity();
        let scaled = self.clone().with_opacity(effective_opacity);
        scaled.render(
            gate.skeleton_state(),
            gate.spinner_state(),
            gate.is_busy(),
            policy,
        )
    }

    /// 按 [`LoadingTierPolicy`] 与 [`LoadingGateState`] 当前层级（T1/T2）发射对应的占位形态。
    #[must_use]
    pub fn render_for_tier_policy(
        &self,
        tier_policy: &LoadingTierPolicy,
        gate: &LoadingGateState,
        motion: MotionPolicy,
    ) -> WidgetOutput {
        match tier_policy.active_visual(gate.tier()) {
            LoadingVisualStrategy::Spinner => {
                let scaled = self.clone().with_optional_preset(None);
                scaled.render_for_gate(gate, motion)
            }
            LoadingVisualStrategy::Skeleton(preset) => {
                let scaled = self.clone().with_preset(preset.clone());
                scaled.render_for_gate(gate, motion)
            }
            LoadingVisualStrategy::Custom => {
                let mut a11y = A11yNode::new(Role::Status, self.label.clone(), self.rect)
                    .with_live(Live::Polite);
                if gate.is_busy() {
                    a11y = a11y.with_value("busy").with_tag("busy");
                }
                WidgetOutput {
                    primitives: Vec::new(),
                    payloads: Vec::new(),
                    hit: None,
                    a11y: Some(a11y),
                    focusable: false,
                    ..Default::default()
                }
            }
            LoadingVisualStrategy::Escalating { .. } => self.render_for_gate(gate, motion),
        }
    }

    /// 发射结构化骨架预设或解析矢量 `Spinner` 默认回退，并附着外围 `Live::Polite` / `busy` 无障碍节点。
    #[must_use]
    pub fn render(
        &self,
        skeleton_state: &SkeletonState,
        spinner_state: &SpinnerState,
        busy: bool,
        policy: MotionPolicy,
    ) -> WidgetOutput {
        let alpha = if self.opacity.is_finite() {
            self.opacity.clamp(0.0, 1.0)
        } else {
            0.0
        };

        let mut a11y = A11yNode::new(Role::Status, self.label.clone(), self.rect)
            .with_live(Live::Polite);
        if busy {
            a11y = a11y.with_value("busy").with_tag("busy");
        }

        let Some(preset) = &self.preset else {
            // 未指定骨架预设时，回退至解析矢量 `primitive::arc_stroke` 实现的居中 Spinner（恒定 2 图元）。
            let spin_sz = self.rect.width().min(self.rect.height()).clamp(16.0, 32.0);
            let spin_rect = Rect::new(
                self.rect.origin.x + (self.rect.width() - spin_sz) * 0.5,
                self.rect.origin.y + (self.rect.height() - spin_sz) * 0.5,
                spin_sz,
                spin_sz,
            );
            let spin = SpinnerDesc::new(spin_rect, spinner_state.phase())
                .with_label(self.label.clone())
                .with_z(self.z)
                .render_with_opacity(ControlState::default(), alpha);
            return WidgetOutput {
                primitives: spin.primitives,
                payloads: spin.payloads,
                hit: None,
                a11y: Some(a11y),
                focusable: false,
                ..Default::default()
            };
        };

        let animate = self.animated && !policy.should_snap_for(MotionCategory::Decorative, false);
        let blocks = preset.layout(self.rect, animate, self.z);
        let mut primitives = Vec::with_capacity(blocks.len());
        let mut payloads = Vec::with_capacity(if animate { blocks.len() } else { 0 });

        if alpha > 0.0 {
            for block in &blocks {
                let block_with_phase = block.with_shared_phase(self.shared_phase);
                let block_out = block_with_phase.render_with_policy(skeleton_state, policy);
                let payload_base = payloads.len() as u32;
                let has_payloads = !block_out.payloads.is_empty();
                payloads.extend(block_out.payloads);
                for mut prim in block_out.primitives {
                    if has_payloads {
                        prim.extra_payload_idx = prim.extra_payload_idx.saturating_add(payload_base);
                    }
                    let scaled = prim.opacity() * alpha;
                    prim.z_and_opacity =
                        GpuPrimitiveInstance::pack_z_opacity(prim.depth_u16(), scaled);
                    primitives.push(prim);
                }
            }
        }

        WidgetOutput {
            primitives,
            payloads,
            hit: None,
            a11y: Some(a11y),
            focusable: false,
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use accesskit::{Live, Role};
    use unbound_anim::{CategoryMotionPolicy, MotionCategory, MotionPolicy};
    use unbound_gpu::data::{PrimFlags, PrimType};
    use unbound_math::Rect;
    use unbound_theme::Token;

    use crate::skeleton::{
        DEFAULT_LOADING_DELAY_MS, DEFAULT_LOADING_MIN_VISIBLE_MS, LoadingGateConfig,
        LoadingGatePhase, LoadingGateState, LoadingPlaceholder, LoadingRevealMode, LoadingTier,
        LoadingTierPolicy, LoadingVisualStrategy, SKELETON_ACTIVE_DUTY,
        SKELETON_DEFAULT_WAVE_SPAN_PX, SKELETON_PERIOD, SKELETON_SHIMMER_BAND_PX,
        SKELETON_SHIMMER_EXPONENT, SkeletonBlockSpec, SkeletonDesc, SkeletonPreset, SkeletonState,
    };
    use crate::spinner::SpinnerState;

    fn desc() -> SkeletonDesc {
        SkeletonDesc::new(Rect::new(10.0, 20.0, 200.0, 16.0))
    }

    #[test]
    fn a_static_block_paints_one_surface() {
        let output = desc().render_with_policy(&SkeletonState::new(), MotionPolicy::normal());
        assert_eq!(output.primitives.len(), 1);
        assert_eq!(
            output.primitives[0].fill_token_or_uv,
            u32::from(Token::SKELETON_BASE.raw())
        );
        assert!(output.a11y.is_none());
        assert!(output.hit.is_none());
    }

    #[test]
    fn an_animated_block_uses_mirrored_linear_gradient_with_constant_prim_and_payload_count() {
        let mut state = SkeletonState::new();
        let output0 = desc()
            .animated()
            .render_with_policy(&state, MotionPolicy::normal());
        assert_eq!(output0.primitives.len(), 1);
        assert_eq!(output0.payloads.len(), 1);
        let (_, _, flags) =
            unbound_gpu::data::GpuPrimitiveInstance::unpack_type(output0.primitives[0].prim_type_and_flags);
        assert_ne!(flags & PrimFlags::GRADIENT_LINEAR.bits(), 0);
        assert!(output0.payloads[0].is_mirrored_gradient());
        assert_eq!(
            output0.payloads[0].gradient_tokens(),
            (
                u32::from(Token::SKELETON_BASE.raw()),
                u32::from(Token::SKELETON_SHIMMER.raw()),
            )
        );
        assert_eq!(output0.payloads[0].p0[1], 0.0);
        assert_eq!(output0.payloads[0].p1[1], 0.0);
        assert_eq!(output0.payloads[0].p2[1], SKELETON_SHIMMER_EXPONENT);

        // 推进相位后图元与载荷数量保持恒定（兼容 Tier 2），仅扫光坐标平移。
        assert!(state.tick_with_policy(SKELETON_PERIOD * 0.4, true, MotionPolicy::normal()));
        let output1 = desc()
            .animated()
            .render_with_policy(&state, MotionPolicy::normal());
        assert_eq!(output1.primitives.len(), 1);
        assert_eq!(output1.payloads.len(), 1);
        assert!(output1.payloads[0].p0[0] > output0.payloads[0].p0[0]);

        // 外部注入 shared_phase 应覆盖内部 SkeletonState::phase。
        let shared = desc()
            .animated()
            .with_shared_phase(Some(0.75))
            .render_with_policy(&SkeletonState::new(), MotionPolicy::normal());
        let mut ref_state = SkeletonState::new();
        ref_state.set_phase(0.75);
        let expected = desc()
            .animated()
            .render_with_policy(&ref_state, MotionPolicy::normal());
        assert_eq!(shared.payloads[0].p0, expected.payloads[0].p0);
        assert_eq!(shared.payloads[0].p1, expected.payloads[0].p1);
    }

    #[test]
    fn reduced_motion_degrades_skeleton_shimmer_to_static_placeholder() {
        let output = desc()
            .animated()
            .render_with_policy(&SkeletonState::new(), MotionPolicy::reduced());
        assert_eq!(output.primitives.len(), 1);
        assert_eq!(
            output.primitives[0].fill_token_or_uv,
            u32::from(Token::SKELETON_BASE.raw())
        );

        let mut state = SkeletonState::new();
        assert!(!state.tick_with_policy(0.5, true, MotionPolicy::reduced()));
        assert_eq!(state.phase(), 0.0);
    }

    #[test]
    fn the_shimmer_bounces_between_the_edges() {
        let desc = desc();
        let start = desc.shimmer_rect(0.0);
        let end = desc.shimmer_rect(0.5);
        let back = desc.shimmer_rect(1.0);
        assert_eq!(start.origin.x, desc.rect.origin.x);
        assert!((end.max().x - desc.rect.max().x).abs() < 0.001);
        assert_eq!(back.origin.x, start.origin.x);
        let middle = desc.shimmer_rect(0.25);
        assert!(middle.origin.x > start.origin.x);
        assert!(middle.origin.x < end.origin.x);
    }

    #[test]
    fn the_shimmer_never_escapes_the_block() {
        let desc = desc();
        for phase in [0.0, 0.1, 0.33, 0.5, 0.75, 0.99, 7.4] {
            let shimmer = desc.shimmer_rect(phase);
            assert!(desc.rect.inflate(0.01).contains_rect(&shimmer));
        }
    }

    #[test]
    fn only_an_animated_block_advances_its_clock() {
        let mut state = SkeletonState::new();
        assert!(!state.tick_with_policy(0.5, false, MotionPolicy::normal()));
        assert_eq!(state.phase(), 0.0);
        assert!(state.tick_with_policy(SKELETON_PERIOD * 0.5, true, MotionPolicy::normal()));
        assert!((state.phase() - 0.5).abs() < 0.001);
    }

    #[test]
    fn a_zero_radius_block_is_a_plain_rectangle() {
        let desc = desc().with_radius(-4.0);
        assert_eq!(desc.radius, 0.0);
    }

    #[test]
    fn all_six_skeleton_presets_produce_in_bounds_blocks_and_outer_live_busy_a11y() {
        let bounds = Rect::new(16.0, 24.0, 640.0, 360.0);
        let presets = [
            SkeletonPreset::list(4),
            SkeletonPreset::card_grid(3, 6),
            SkeletonPreset::tile_grid(3, 6),
            SkeletonPreset::settings_cards(4),
            SkeletonPreset::detail_split(),
            SkeletonPreset::text_block(5),
            SkeletonPreset::custom(vec![
                SkeletonBlockSpec::new(Rect::new(0.0, 0.0, 120.0, 24.0)).with_radius(8.0),
                SkeletonBlockSpec::new(Rect::new(0.0, 32.0, 300.0, 80.0)),
            ]),
        ];

        let sk_state = SkeletonState::new();
        let sp_state = SpinnerState::new();
        for preset in &presets {
            let blocks = preset.layout(bounds, true, 400);
            assert!(!blocks.is_empty(), "preset {preset:?} must emit blocks");
            for block in &blocks {
                assert!(
                    bounds.inflate(0.01).contains_rect(&block.rect),
                    "block {:?} escaped bounds {:?}",
                    block.rect,
                    bounds
                );
                // 单个装饰矩形不暴露独立无障碍节点。
                let single = block.render_with_policy(&sk_state, MotionPolicy::normal());
                assert!(single.a11y.is_none());
            }

            let container = LoadingPlaceholder::new(bounds)
                .with_preset(preset.clone())
                .with_label("Loading content");
            let out = container.render(&sk_state, &sp_state, true, MotionPolicy::normal());
            assert_eq!(out.primitives.len(), blocks.len());
            assert_eq!(out.payloads.len(), blocks.len());
            for (idx, prim) in out.primitives.iter().enumerate() {
                assert_eq!(prim.extra_payload_idx, idx as u32);
                assert!(out.payloads[idx].is_mirrored_gradient());
            }
            let Some(a11y) = out.a11y else {
                panic!("loading container must emit outer live region accessibility node");
            };
            assert_eq!(a11y.role, Role::Status);
            assert_eq!(a11y.live, Some(Live::Polite));
            assert_eq!(a11y.value, "busy");
            assert!(a11y.tags.iter().any(|tag| tag == "busy"));

            // 减弱动效下扫光降级为静态占位块（每块 1 图元、0 载荷）。
            let reduced_out = container.render(&sk_state, &sp_state, true, MotionPolicy::reduced());
            assert_eq!(reduced_out.primitives.len(), blocks.len());
            assert!(reduced_out.payloads.is_empty());
        }
    }

    #[test]
    fn settings_cards_preset_uses_69px_height_and_3px_gap_by_default() {
        let preset = SkeletonPreset::settings_cards(2);
        assert_eq!(
            preset,
            SkeletonPreset::SettingsCards {
                count: 2,
                card_height: 69.0,
                gap: 3.0,
            }
        );
    }

    #[test]
    fn placeholder_without_preset_falls_back_to_analytic_arc_spinner() {
        let bounds = Rect::new(0.0, 0.0, 320.0, 200.0);
        let placeholder = LoadingPlaceholder::new(bounds);
        let gate = LoadingGateState::loading(LoadingGateConfig::immediate());
        let out = placeholder.render_for_gate(&gate, MotionPolicy::normal());

        // 未指定骨架预设时回退至恒定 2 个解析 `PRIM_ARC` 图元的 Spinner。
        assert_eq!(out.primitives.len(), 2);
        assert_eq!(out.payloads.len(), 2);
        for prim in &out.primitives {
            assert_eq!(prim.prim_type(), PrimType::Arc);
        }
        let Some(a11y) = out.a11y else {
            panic!("fallback spinner placeholder must emit outer accessibility node");
        };
        assert_eq!(a11y.role, Role::Status);
        assert_eq!(a11y.live, Some(Live::Polite));
        assert_eq!(a11y.value, "busy");
    }

    #[test]
    fn loading_gate_fast_completion_before_delay_never_flashes_placeholder() {
        let mut gate = LoadingGateState::new();
        assert_eq!(gate.config().delay_ms, DEFAULT_LOADING_DELAY_MS);
        assert_eq!(gate.config().min_visible_ms, DEFAULT_LOADING_MIN_VISIBLE_MS);
        assert!(gate.content_ready());
        assert!(!gate.tick(0.016, MotionPolicy::normal()));

        gate.set_loading_with_policy(true, MotionPolicy::normal());
        assert_eq!(gate.phase(), LoadingGatePhase::PendingDelay);
        assert!(!gate.show_placeholder());
        assert!(!gate.content_ready());
        assert!(gate.is_busy());

        // 150ms < 250ms 延迟阈值：占位符仍未显现。
        assert!(gate.tick(0.15, MotionPolicy::normal()));
        assert_eq!(gate.phase(), LoadingGatePhase::PendingDelay);
        assert!(!gate.show_placeholder());

        // 在延迟期内完成加载：直接回到 Ready，绝不闪现占位符，且停止请求连续帧。
        gate.set_loading_with_policy(false, MotionPolicy::normal());
        assert_eq!(gate.phase(), LoadingGatePhase::Ready);
        assert!(!gate.show_placeholder());
        assert!(gate.content_ready());
        assert!(!gate.is_busy());
        assert_eq!(gate.content_opacity(), 1.0);
        assert_eq!(gate.placeholder_opacity(), 0.0);
        assert!(!gate.tick(0.016, MotionPolicy::normal()));
    }

    #[test]
    fn loading_gate_zero_delay_shows_placeholder_immediately() {
        let gate = LoadingGateState::loading(LoadingGateConfig::default().with_delay_ms(0));
        assert_eq!(gate.phase(), LoadingGatePhase::Visible);
        assert!(gate.show_placeholder());
        assert!(!gate.content_ready());
        assert_eq!(gate.placeholder_opacity(), 1.0);
        assert_eq!(gate.content_opacity(), 0.0);
    }

    #[test]
    fn loading_gate_enforces_min_visible_dwell_and_smooth_reveal_then_settles_to_idle() {
        let policy = MotionPolicy::normal();
        let mut gate = LoadingGateState::loading(
            LoadingGateConfig::default()
                .with_delay_ms(250)
                .with_min_visible_ms(200)
                .with_reveal_mode(LoadingRevealMode::Entrance),
        );

        // 跨越 250ms 延迟阈值进入 Visible。
        assert!(gate.tick(0.25, policy));
        assert_eq!(gate.phase(), LoadingGatePhase::Visible);
        assert!(gate.show_placeholder());
        assert!(!gate.content_ready());

        // 仅展示 50ms 时数据就绪，必须受 200ms 最短停留保护继续停留在 Visible。
        assert!(gate.tick(0.05, policy));
        gate.set_loading_with_policy(false, MotionPolicy::normal());
        assert_eq!(gate.phase(), LoadingGatePhase::Visible);
        assert!(!gate.content_ready());

        // 再推进 100ms（累计 150ms < 200ms），仍保持 Visible。
        assert!(gate.tick(0.10, policy));
        assert_eq!(gate.phase(), LoadingGatePhase::Visible);
        assert!(!gate.content_ready());

        // 再推进 50ms（达到 200ms），进入 Revealing 并拉高 content_ready。
        assert!(gate.tick(0.05, policy));
        assert_eq!(gate.phase(), LoadingGatePhase::Revealing);
        assert!(gate.content_ready());
        assert!(!gate.is_busy());

        // 过渡中途应存在平滑不透明度与微升位移。
        assert!(gate.tick(0.10, policy));
        assert_eq!(gate.phase(), LoadingGatePhase::Revealing);
        assert!(gate.content_opacity() > 0.0 && gate.content_opacity() < 1.0);
        assert!(gate.placeholder_opacity() > 0.0 && gate.placeholder_opacity() < 1.0);
        assert!(gate.content_offset_y(policy) > 0.0);

        // 推进至超过 PageEntrance (220ms) 后收敛至 Ready 并停止连续帧。
        assert!(!gate.tick(0.20, policy));
        assert_eq!(gate.phase(), LoadingGatePhase::Ready);
        assert!(gate.content_ready());
        assert!(!gate.show_placeholder());
        assert_eq!(gate.content_opacity(), 1.0);
        assert_eq!(gate.placeholder_opacity(), 0.0);
        assert_eq!(gate.content_offset_y(policy), 0.0);
        assert!(!gate.tick(0.016, policy));
    }

    #[test]
    fn loading_gate_snaps_reveal_and_idles_under_reduced_motion() {
        let reduced = MotionPolicy::reduced();
        let mut gate = LoadingGateState::loading(
            LoadingGateConfig::default()
                .with_delay_ms(0)
                .with_min_visible_ms(200),
        );
        assert_eq!(gate.phase(), LoadingGatePhase::Visible);

        // 在减弱动效下，一旦满足最短停留且仍在加载中，静态占位符停止请求连续帧。
        assert!(!gate.tick(0.20, reduced));
        assert_eq!(gate.phase(), LoadingGatePhase::Visible);
        assert_eq!(gate.skeleton_state().phase(), 0.0);
        assert_eq!(gate.spinner_state().phase(), 0.0);

        // 数据就绪时 0ms 瞬切至 Ready，无位移与过渡帧。
        gate.set_loading_with_policy(false, reduced);
        assert_eq!(gate.phase(), LoadingGatePhase::Ready);
        assert!(gate.content_ready());
        assert_eq!(gate.content_opacity(), 1.0);
        assert_eq!(gate.placeholder_opacity(), 0.0);
        assert_eq!(gate.content_offset_y(reduced), 0.0);
        assert!(!gate.tick(0.016, reduced));
    }

    #[test]
    fn tiered_loading_policy_escalates_t1_to_t2_with_shared_min_visible_budget() {
        let policy = MotionPolicy::normal();
        let tier_policy =
            LoadingTierPolicy::tiered_spinner_to_skeleton(200, 700, SkeletonPreset::list(3))
                .with_min_visible_ms(400);
        let mut gate = LoadingGateState::loading_with_tier_policy(&tier_policy);

        // 静默延迟期：不请求连续 60fps 动画，但精确报告 200ms 离散唤醒。
        assert_eq!(gate.phase(), LoadingGatePhase::PendingDelay);
        assert_eq!(gate.tier(), LoadingTier::Initial);
        assert!(!gate.needs_continuous_animation(policy));
        assert_eq!(gate.next_discrete_wake_ms(), Some(200));

        // 推进 80ms：仍处静默期，剩余 120ms。
        assert!(gate.tick(0.08, policy));
        assert_eq!(gate.phase(), LoadingGatePhase::PendingDelay);
        assert!(!gate.needs_continuous_animation(policy));
        assert_eq!(gate.next_discrete_wake_ms(), Some(120));

        // 再推进 120ms：进入 T1（Spinner），剩余 T2 升级等待 500ms（700 - 200）。
        assert!(gate.tick(0.12, policy));
        assert_eq!(gate.phase(), LoadingGatePhase::Visible);
        assert_eq!(gate.tier(), LoadingTier::Initial);
        assert!(!gate.is_escalated());
        assert!(gate.needs_continuous_animation(policy));
        assert_eq!(gate.next_discrete_wake_ms(), Some(500));
        assert_eq!(
            tier_policy.active_visual(gate.tier()),
            &LoadingVisualStrategy::Spinner
        );

        // 推进 500ms 到达 T2（累计可见 500ms >= 400ms 共享 min_visible_ms）：升级为骨架屏。
        assert!(gate.tick(0.50, policy));
        assert_eq!(gate.phase(), LoadingGatePhase::Visible);
        assert_eq!(gate.tier(), LoadingTier::Escalated);
        assert!(gate.is_escalated());
        assert_eq!(gate.next_discrete_wake_ms(), None);
        assert!(matches!(
            tier_policy.active_visual(gate.tier()),
            LoadingVisualStrategy::Skeleton(_)
        ));

        // 由于 T1 已累计满足 400ms 共享 min_visible_ms 预算，T2 刚升级后数据就绪可直接 Revealing，不再二次罚等。
        gate.set_loading_with_policy(false, MotionPolicy::normal());
        assert_eq!(gate.phase(), LoadingGatePhase::Revealing);
        assert!(gate.content_ready());
        assert!(gate.needs_continuous_animation(policy));

        // 收敛后彻底归零。
        assert!(!gate.tick(1.0, policy));
        assert_eq!(gate.phase(), LoadingGatePhase::Ready);
        assert!(!gate.needs_continuous_animation(policy));
        assert_eq!(gate.next_discrete_wake_ms(), None);
    }

    #[test]
    fn tiered_loading_under_reduced_motion_keeps_discrete_wakes_and_snaps_on_ready() {
        let reduced = MotionPolicy::reduced();
        let tier_policy =
            LoadingTierPolicy::tiered_spinner_to_skeleton(150, 450, SkeletonPreset::text_block(3))
                .with_min_visible_ms(200);
        let mut gate = LoadingGateState::loading_with_tier_policy(&tier_policy);

        // 减弱动效下全程不请求连续帧，但 T1/T2 离散唤醒计时精确有效。
        assert!(!gate.needs_continuous_animation(reduced));
        assert_eq!(gate.next_discrete_wake_ms(), Some(150));

        // 到达 T1：仍为静态帧，离散唤醒指向 T2（300ms 后）。
        assert!(gate.tick(0.15, reduced));
        assert_eq!(gate.phase(), LoadingGatePhase::Visible);
        assert_eq!(gate.tier(), LoadingTier::Initial);
        assert!(!gate.needs_continuous_animation(reduced));
        assert_eq!(gate.next_discrete_wake_ms(), Some(300));

        // 在 T1 显现 50ms 时数据就绪（< 200ms 共享 min_visible_ms），离散唤醒取较早的 min_visible 剩余 150ms。
        assert!(gate.tick(0.05, reduced));
        gate.set_loading_with_policy(false, reduced);
        assert_eq!(gate.phase(), LoadingGatePhase::Visible);
        assert_eq!(gate.next_discrete_wake_ms(), Some(150));

        // 推进 150ms 满 min_visible_ms：减弱动效下 0ms 瞬切至 Ready，无 Revealing 帧。
        assert!(!gate.tick(0.15, reduced));
        assert_eq!(gate.phase(), LoadingGatePhase::Ready);
        assert!(gate.content_ready());
        assert!(!gate.needs_continuous_animation(reduced));
        assert_eq!(gate.next_discrete_wake_ms(), None);
    }

    #[test]
    fn loading_placeholder_renders_spinner_in_t1_and_skeleton_in_t2() {
        let bounds = Rect::new(0.0, 0.0, 320.0, 200.0);
        let policy = MotionPolicy::normal();
        let tier_policy =
            LoadingTierPolicy::tiered_spinner_to_skeleton(0, 300, SkeletonPreset::list(2));
        let mut gate = LoadingGateState::loading_with_tier_policy(&tier_policy);
        let placeholder = LoadingPlaceholder::new(bounds).with_shared_phase(Some(0.25));

        // T1：Spinner（2 个 PrimType::Arc）。
        let t1_out = placeholder.render_for_tier_policy(&tier_policy, &gate, policy);
        assert_eq!(t1_out.primitives.len(), 2);
        assert!(t1_out.primitives.iter().all(|p| p.prim_type() == PrimType::Arc));

        // 推进 300ms 升级至 T2：SkeletonPreset::list(2)（每个块 1 图元 + 1 对称流光载荷）。
        assert!(gate.tick(0.30, policy));
        assert_eq!(gate.tier(), LoadingTier::Escalated);
        let t2_out = placeholder.render_for_tier_policy(&tier_policy, &gate, policy);
        assert!(!t2_out.primitives.is_empty());
        assert_eq!(t2_out.primitives.len(), t2_out.payloads.len());
        assert!(t2_out.primitives.iter().all(|p| p.prim_type() == PrimType::RoundedRect));
        assert!(t2_out.payloads.iter().all(|pl| pl.is_mirrored_gradient()));
    }

    #[test]
    fn loading_gate_config_from_policy_inherits_and_clamps() {
        let policy = unbound_theme::LoadingFeedbackPolicy {
            delay_ms: 400,
            min_visible_ms: 350,
        };
        let cfg = LoadingGateConfig::from_policy(policy);
        assert_eq!(cfg.delay_ms, 400);
        assert_eq!(cfg.min_visible_ms, 350);
        assert_eq!(cfg.escalate_after_ms, None);

        let clamped = LoadingGateConfig::from_policy(unbound_theme::LoadingFeedbackPolicy {
            delay_ms: 9999,
            min_visible_ms: 4096,
        });
        assert_eq!(clamped.delay_ms, unbound_theme::MAX_LOADING_FEEDBACK_MS);
        assert_eq!(
            clamped.min_visible_ms,
            unbound_theme::MAX_LOADING_FEEDBACK_MS
        );

        let tier_spinner = LoadingTierPolicy::from_policy_spinner(policy);
        assert_eq!(tier_spinner.delay_ms, 400);
        assert_eq!(tier_spinner.min_visible_ms, 350);

        let tier_skel = LoadingTierPolicy::from_policy_skeleton(policy, SkeletonPreset::list(3));
        assert_eq!(tier_skel.delay_ms, 400);
        assert_eq!(tier_skel.min_visible_ms, 350);
    }

    #[test]
    fn physical_wavefront_is_pure_horizontal_with_constant_band_width_and_resting_tail() {
        let state = SkeletonState::new();
        let policy = MotionPolicy::normal();
        let blocks = [
            SkeletonDesc::new(Rect::new(20.0, 20.0, 24.0, 24.0))
                .animated()
                .with_shared_phase(Some(0.42))
                .with_wave_bounds(0.0, SKELETON_DEFAULT_WAVE_SPAN_PX),
            SkeletonDesc::new(Rect::new(120.0, 20.0, 160.0, 50.0))
                .animated()
                .with_shared_phase(Some(0.42))
                .with_wave_bounds(0.0, SKELETON_DEFAULT_WAVE_SPAN_PX),
            SkeletonDesc::new(Rect::new(40.0, 100.0, 750.0, 12.0))
                .animated()
                .with_shared_phase(Some(0.42))
                .with_wave_bounds(0.0, SKELETON_DEFAULT_WAVE_SPAN_PX),
        ];

        let mut physical_starts = Vec::new();
        for block in &blocks {
            let out = block.render_with_policy(&state, policy);
            assert_eq!(out.primitives.len(), 1);
            assert_eq!(out.payloads.len(), 1);
            let pl = out.payloads[0];
            assert_eq!(
                pl.p0[1], 0.0,
                "pure horizontal wavefront must have p0.y == 0.0"
            );
            assert_eq!(
                pl.p1[1], 0.0,
                "pure horizontal wavefront must have p1.y == 0.0"
            );
            assert_eq!(pl.p2[1], SKELETON_SHIMMER_EXPONENT);

            let phys_start = block.rect.origin.x + pl.p0[0] * block.rect.width();
            let phys_end = block.rect.origin.x + pl.p1[0] * block.rect.width();
            assert!(
                ((phys_end - phys_start) - SKELETON_SHIMMER_BAND_PX).abs() < 1e-2,
                "physical band width must stay 220dp across aspect ratios, got {}",
                phys_end - phys_start
            );
            physical_starts.push(phys_start);
        }
        assert!((physical_starts[0] - physical_starts[1]).abs() < 1e-2);
        assert!((physical_starts[1] - physical_starts[2]).abs() < 1e-2);

        // 尾部静息缓冲期（t >= SKELETON_ACTIVE_DUTY）：光带完全移出容器右侧，p0.x >= 1.0 呈现纯底色。
        let tail_block = SkeletonDesc::new(Rect::new(100.0, 20.0, 200.0, 16.0))
            .animated()
            .with_shared_phase(Some(SKELETON_ACTIVE_DUTY + 0.08))
            .with_wave_bounds(0.0, 600.0);
        let tail_out = tail_block.render_with_policy(&state, policy);
        assert!(
            tail_out.payloads[0].p0[0] >= 1.0,
            "resting tail must push wavefront past block right edge, got p0.x = {}",
            tail_out.payloads[0].p0[0]
        );
    }

    #[test]
    fn tile_grid_preset_and_card_detail_radii_follow_fluent_0_4_8_contract() {
        let bounds = Rect::new(20.0, 24.0, 640.0, 240.0);
        let tile_preset = SkeletonPreset::tile_grid(3, 6);
        assert_eq!(
            tile_preset,
            SkeletonPreset::TileGrid {
                columns: 3,
                count: 6,
                tile_height: 56.0,
                gap: 10.0,
                leading_size: 32.0,
            }
        );

        let tile_blocks = tile_preset.layout(bounds, true, 400);
        // 6 张磁贴 ×（左侧方形图标 + 右侧主副两行文本）= 18 个骨架块。
        assert_eq!(tile_blocks.len(), 18);
        for block in &tile_blocks {
            assert!(bounds.inflate(0.01).contains_rect(&block.rect));
            assert_eq!(block.wave_origin_x, Some(bounds.origin.x));
            assert_eq!(block.wave_span_px, Some(bounds.width()));
            assert!(
                [0.0, 4.0, 8.0].contains(&block.radius),
                "TileGrid block radius must obey 0/4/8 contract, got {}",
                block.radius
            );
        }

        // CardGrid 媒体块与 DetailSplit 主图块均应使用合规 8.0 圆角（清除历史 6.0）。
        let card_blocks = SkeletonPreset::card_grid(3, 3).layout(bounds, true, 400);
        assert!(card_blocks.iter().any(|b| (b.radius - 8.0).abs() < 1e-3));
        assert!(card_blocks.iter().all(|b| (b.radius - 6.0).abs() > 1e-3));

        let split_blocks = SkeletonPreset::detail_split().layout(bounds, true, 400);
        assert!(split_blocks.iter().any(|b| (b.radius - 8.0).abs() < 1e-3));
        assert!(split_blocks.iter().all(|b| (b.radius - 6.0).abs() > 1e-3));
    }

    #[test]
    fn decorative_category_disabled_degrades_skeleton_to_static_base_without_payloads() {
        let deco_off = MotionPolicy::normal()
            .with_category(MotionCategory::Decorative, CategoryMotionPolicy::new(false, 1.0));
        assert!(!deco_off.reduced_motion);

        let mut state = SkeletonState::new();
        assert!(!state.tick_with_policy(0.1, true, deco_off));
        assert_eq!(state.phase(), 0.0);

        let out = desc().animated().render_with_policy(&state, deco_off);
        assert_eq!(out.primitives.len(), 1);
        assert!(out.payloads.is_empty());
        assert_eq!(
            out.primitives[0].fill_token_or_uv,
            u32::from(Token::SKELETON_BASE.raw())
        );
    }

    #[test]
    fn table_preset_aligns_columns_checkbox_hidden_and_header_toggle() {
        use super::{ColumnSkeletonHint, SkeletonColumnSpec};

        let bounds = Rect::new(10.0, 20.0, 420.0, 140.0);
        let cols = vec![
            SkeletonColumnSpec::icon_and_label(180.0),
            SkeletonColumnSpec::hidden(),
            SkeletonColumnSpec::text_left(100.0),
            SkeletonColumnSpec::badge(80.0),
            SkeletonColumnSpec::text_right(60.0),
        ];
        let with_header = SkeletonPreset::Table {
            columns: cols.clone(),
            header_height: 32.0,
            row_height: 32.0,
            leading_checkbox_width: 32.0,
            show_header: true,
            gap: 0.0,
        };
        let without_header = SkeletonPreset::Table {
            columns: cols,
            header_height: 32.0,
            row_height: 32.0,
            leading_checkbox_width: 32.0,
            show_header: false,
            gap: 0.0,
        };

        let header_blocks = with_header.layout(bounds, true, 400);
        let body_blocks = without_header.layout(bounds, true, 400);
        assert!(!header_blocks.is_empty());
        assert!(!body_blocks.is_empty());

        for block in header_blocks.iter().chain(body_blocks.iter()) {
            assert!(bounds.inflate(0.01).contains_rect(&block.rect));
            assert_eq!(block.wave_origin_x, Some(bounds.origin.x));
            assert_eq!(block.wave_span_px, Some(bounds.width()));
        }

        // First body row without header starts at bounds.origin.y (header row omitted).
        let min_y_no_header = body_blocks
            .iter()
            .map(|b| b.rect.origin.y)
            .fold(f32::INFINITY, f32::min);
        assert!(min_y_no_header < bounds.origin.y + 32.0);

        // First body row with leading checkbox sits inside [bounds.origin.x, bounds.origin.x + 32.0].
        let has_cb = body_blocks
            .iter()
            .any(|b| b.rect.origin.x >= bounds.origin.x && b.rect.origin.x + b.rect.width() <= bounds.origin.x + 32.0);
        assert!(has_cb);

        // Hidden column produces zero gap: IconAndLabel starts right after checkbox width (42.0 + pad).
        let has_first_col_after_cb = body_blocks
            .iter()
            .any(|b| (b.rect.origin.x - (bounds.origin.x + 32.0 + 8.0)).abs() < 0.5);
        assert!(has_first_col_after_cb);

        // NaN / zero / negative dimensions do not panic and stay empty or bounded.
        let nan_preset = SkeletonPreset::Table {
            columns: vec![SkeletonColumnSpec::new(f32::NAN, ColumnSkeletonHint::TextLeft)],
            header_height: f32::INFINITY,
            row_height: -5.0,
            leading_checkbox_width: f32::NAN,
            show_header: true,
            gap: -1.0,
        };
        let nan_blocks = nan_preset.layout(bounds, false, 400);
        assert!(nan_blocks.is_empty());
        assert!(with_header.layout(Rect::new(0.0, 0.0, 0.0, 100.0), false, 400).is_empty());
        assert!(with_header.layout(Rect::new(0.0, 0.0, f32::NAN, 100.0), false, 400).is_empty());
    }

    #[test]
    fn tree_and_property_grid_presets_are_viewport_bounded_and_safe() {
        let bounds = Rect::new(0.0, 0.0, 320.0, 120.0);

        let tree_blocks = SkeletonPreset::tree(10_000).layout(bounds, true, 400);
        assert!(!tree_blocks.is_empty());
        // O(Viewport): 120px tall / (28 + 4) <= 4 rows, at most 2 blocks per row.
        assert!(tree_blocks.len() <= 8);
        for block in &tree_blocks {
            assert!(bounds.inflate(0.01).contains_rect(&block.rect));
        }

        let prop_blocks = SkeletonPreset::property_grid(10_000, 110.0).layout(bounds, false, 400);
        assert!(!prop_blocks.is_empty());
        // O(Viewport): 120px tall / (28 + 6) <= 4 rows, 2 blocks per row.
        assert!(prop_blocks.len() <= 8);
        for block in &prop_blocks {
            assert!(bounds.inflate(0.01).contains_rect(&block.rect));
        }

        let bad_tree = SkeletonPreset::Tree {
            rows: 0,
            row_height: f32::NAN,
            indent_px: f32::INFINITY,
            gap: -2.0,
        };
        assert!(!bad_tree.layout(bounds, false, 400).is_empty());

        let bad_prop = SkeletonPreset::PropertyGrid {
            rows: 0,
            label_width: f32::NAN,
            row_height: 0.0,
            gap: f32::NEG_INFINITY,
        };
        assert!(!bad_prop.layout(bounds, false, 400).is_empty());
    }

    #[test]
    fn skeleton_derivable_and_contract_defaults_behave_as_specified() {
        use super::{SkeletonColumnSpec, SkeletonContract, SkeletonDerivable, SkeletonViewport};

        struct DummyTable;
        impl SkeletonDerivable for DummyTable {
            fn derive_skeleton(&self, viewport: SkeletonViewport) -> SkeletonPreset {
                let row_height = viewport.row_height_override.unwrap_or(32.0);
                let show_header = viewport.show_header.unwrap_or(true);
                SkeletonPreset::Table {
                    columns: vec![SkeletonColumnSpec::icon_and_label(viewport.width * 0.5)],
                    header_height: 32.0,
                    row_height,
                    leading_checkbox_width: 0.0,
                    show_header,
                    gap: 0.0,
                }
            }
        }

        let vp = SkeletonViewport::new(400.0, 200.0)
            .with_row_height_override(24.0)
            .with_show_header(false);
        let derived = DummyTable.derive_skeleton(vp);
        assert!(matches!(
            derived,
            SkeletonPreset::Table {
                row_height,
                show_header: false,
                ..
            } if (row_height - 24.0).abs() < 1e-3
        ));

        let custom = SkeletonContract::Custom {
            reason: "streaming binary hex",
        };
        assert_ne!(custom, SkeletonContract::AutoRedact);
        assert_eq!(SkeletonContract::Structured, SkeletonContract::Structured);
    }
}
