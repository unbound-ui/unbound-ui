//! 唯一分割条底层原语与声明式控件（Single Source of Truth）。
//!
//! 统一收口全仓所有分栏与面板调宽分割条的视觉、命中热区、光标、焦点环与无障碍语义：
//! - 热区厚度默认 [`SPLIT_HANDLE`]（`8.0px`），细线静态厚度 [`SPLIT_DIVIDER`]（`1.0px`）；
//! - 语义令牌与厚度阶梯：空闲 `1px Token::DIVIDER` → 悬停/按压/拖拽 `2px Token::PRIMARY` →
//!   磁吸 `3px Token::PRIMARY`；禁用态采用 `Token::CONTROL_DISABLED_BG` / `Token::CONTROL_DISABLED_BORDER`；
//! - 严格遵守 ADR-0132 恒定图元数：`idle_visible = false` 空闲态以 `Token::NONE` 占位，
//!   绝不随交互状态增删图元；
//! - 严格遵守 ADR-0113 无障碍契约：始终发射 `Role::Splitter`（含 `clickable`、数值范围、
//!   `Increment`/`Decrement` 动作）与焦点环；
//! - 声明式控件 [`SplitterBar`] 遵守 ADR-0140 `DirectManipulation` 0ms 豁免，按下即刻进入拖拽。

use core::fmt;
use std::sync::Arc;

use accesskit::Role;
use unbound_a11y::{A11yAction, A11yNode};
use unbound_gpu::data::{GpuPayload, GpuPrimitiveInstance, PrimType, SubElement};
use unbound_input::{CursorKind, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;

use crate::ergonomics::{
    TextCtx, UiWidget, WidgetInputEvent, WidgetReduceCtx, WidgetReduceOutcome,
};
use crate::primitive::{instance, surface};
use crate::scroll::ScrollAxis;
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 分隔条的可交互命中热区厚度（逻辑像素）。
///
/// 视觉上仅绘制 1px–3px 细线，其余宽度让给指针命中（8px），兼顾精致视觉与易拖拽性。
pub const SPLIT_HANDLE: f32 = 8.0;

/// 分隔细线静态视觉厚度（逻辑像素）。
pub const SPLIT_DIVIDER: f32 = 1.0;

/// 键盘方向键单次微调默认步长（逻辑像素）。
const DEFAULT_KEYBOARD_STEP: f32 = 16.0;

/// 默认无障碍标签。
const DEFAULT_A11Y_LABEL: &str = "Split pane divider";

/// 分隔条中央抓手视觉样式。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SplitGripStyle {
    /// 传统三圆点抓手（默认）。
    #[default]
    Dots,
    /// WinUI 3 / Community Toolkit `GridSplitter` 单一圆角胶囊抓手（4×24px）。
    Pill,
    /// 无抓手，仅保留细线（适合边缘调宽或紧凑面板）。
    None,
}

/// 分隔细线在热区矩形内的对齐方式。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SplitterLineAlign {
    /// 细线沿热区中心居中（适用于面板之间分栏）。
    #[default]
    Center,
    /// 细线贴紧热区起始边（水平分栏/竖直条贴左边，垂直分栏/水平条贴顶边）。
    StartEdge,
    /// 细线贴紧热区末尾边（水平分栏/竖直条贴右边，垂直分栏/水平条贴底边）。
    EndEdge,
}

/// 根据面板排列轴向返回对应的分割条缩放光标。
///
/// `ScrollAxis::Horizontal`（及 `Both` 回退）表示面板左右并排，分割条为竖直方向，
/// 返回 `CursorKind::ResizeEastWest`；`ScrollAxis::Vertical` 返回 `CursorKind::ResizeNorthSouth`。
#[must_use]
pub const fn splitter_cursor(axis: ScrollAxis) -> CursorKind {
    if matches!(axis, ScrollAxis::Vertical) {
        CursorKind::ResizeNorthSouth
    } else {
        CursorKind::ResizeEastWest
    }
}

/// 分割条绘制所用的语义颜色令牌。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SplitterBarTokens {
    /// 空闲态细线令牌（默认 `Token::DIVIDER`）。
    pub track: Token,
    /// 悬停、按压、拖拽或磁吸态细线令牌（默认 `Token::PRIMARY`）。
    pub track_active: Token,
    /// 空闲态抓手令牌（默认 `Token::OUTLINE`）。
    pub grip: Token,
    /// 悬停、按压、拖拽或磁吸态抓手令牌（默认 `Token::PRIMARY`）。
    pub grip_active: Token,
    /// 键盘焦点环令牌（默认 `Token::FOCUS_RING`）。
    pub focus_ring: Token,
}

impl SplitterBarTokens {
    /// 标准语义配色集。
    #[must_use]
    pub const fn standard() -> Self {
        Self {
            track: Token::DIVIDER,
            track_active: Token::PRIMARY,
            grip: Token::OUTLINE,
            grip_active: Token::PRIMARY,
            focus_ring: Token::FOCUS_RING,
        }
    }
}

impl Default for SplitterBarTokens {
    fn default() -> Self {
        Self::standard()
    }
}

/// 分割条实时交互状态。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SplitterBarState {
    /// 当前是否正在拖拽该分割条。
    pub dragging: bool,
    /// 当前是否处于等分或目标磁吸状态（触发 `3px Token::PRIMARY` 高亮）。
    pub snapped: bool,
    /// 拖拽起始点沿缩放轴的逻辑坐标（像素）。
    pub drag_origin: Option<f32>,
}

/// 唯一分割条原语的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct SplitterBarDesc {
    /// 分割条有效命中热区矩形（推荐沿缩放轴厚度为 [`SPLIT_HANDLE`] = `8.0px`）。
    pub rect: Rect,
    /// 面板排列轴向：`Horizontal` 表示左右分栏（竖直分割条），`Vertical` 表示上下分栏（水平分割条）；
    /// `Both` 回退为 `Horizontal`。
    pub axis: ScrollAxis,
    /// 细线在热区矩形内的对齐方式（默认 [`SplitterLineAlign::Center`]）。
    pub align: SplitterLineAlign,
    /// 中央抓手样式（默认 [`SplitGripStyle::Dots`]）。
    pub grip_style: SplitGripStyle,
    /// 空闲态是否显示细线与抓手（`false` 时空闲态以 `Token::NONE` 占位以维持恒定图元数）。
    pub idle_visible: bool,
    /// 是否发射贯穿全长的分隔细线（默认 `true`；WinUI `GridSplitter` 设为 `false` 仅保留胶囊抓手）。
    pub show_divider: bool,
    /// 分隔细线静态视觉厚度（逻辑像素，默认 [`SPLIT_DIVIDER`] = `1.0`，钳制在 `1.0..=2.0`）。
    pub divider_size: f32,
    /// 命中热区图层编号（默认 [`CONTROL_LAYER`]）。
    pub hit_layer: unbound_input::HitLayer,
    /// 图元绘制顺序键（默认 `400`）。
    pub z: u16,
    /// 可选独立命中顺序键（`None` 时默认等于 `u32::from(self.z)`）。
    pub hit_z: Option<u32>,
    /// 无障碍节点标签（空串将回退为 `"Split pane divider"`）。
    pub a11y_label: String,
    /// 无障碍当前数值（百分比或像素值，默认 `50.0`）。
    pub value_now: f64,
    /// 无障碍允许最小值（默认 `0.0`）。
    pub value_min: f64,
    /// 无障碍允许最大值（默认 `100.0`）。
    pub value_max: f64,
    /// 无障碍步进增量（默认 `Some(5.0)`）。
    pub value_step: Option<f64>,
    /// 可选可读数值文本（`None` 时按 `"{value_now:.0}%"` 格式化）。
    pub value_text: Option<String>,
    /// 键盘焦点环圆角半径（默认 `2.0`）。
    pub focus_radius: f32,
}

impl SplitterBarDesc {
    /// 以指定热区矩形与面板排列轴向创建分割条描述符。
    #[must_use]
    pub fn new(rect: Rect, axis: ScrollAxis) -> Self {
        Self {
            rect,
            axis,
            align: SplitterLineAlign::Center,
            grip_style: SplitGripStyle::Dots,
            idle_visible: true,
            show_divider: true,
            divider_size: SPLIT_DIVIDER,
            hit_layer: CONTROL_LAYER,
            z: 400,
            hit_z: None,
            a11y_label: DEFAULT_A11Y_LABEL.to_owned(),
            value_now: 50.0,
            value_min: 0.0,
            value_max: 100.0,
            value_step: Some(5.0),
            value_text: None,
            focus_radius: 2.0,
        }
    }

    /// 创建左右分栏用的竖直分割条描述符（光标 `ResizeEastWest`）。
    #[must_use]
    pub fn horizontal(rect: Rect) -> Self {
        Self::new(rect, ScrollAxis::Horizontal)
    }

    /// 创建上下分栏用的水平分割条描述符（光标 `ResizeNorthSouth`）。
    #[must_use]
    pub fn vertical(rect: Rect) -> Self {
        Self::new(rect, ScrollAxis::Vertical)
    }

    /// 设置细线在热区内的对齐方式。
    #[must_use]
    pub const fn with_align(mut self, align: SplitterLineAlign) -> Self {
        self.align = align;
        self
    }

    /// 设置中央抓手样式。
    #[must_use]
    pub const fn with_grip_style(mut self, grip_style: SplitGripStyle) -> Self {
        self.grip_style = grip_style;
        self
    }

    /// 设置空闲态是否可见（`false` 时以 `Token::NONE` 占位）。
    #[must_use]
    pub const fn with_idle_visible(mut self, idle_visible: bool) -> Self {
        self.idle_visible = idle_visible;
        self
    }

    /// 设置是否绘制贯穿全长的分隔细线。
    #[must_use]
    pub const fn with_show_divider(mut self, show_divider: bool) -> Self {
        self.show_divider = show_divider;
        self
    }

    /// 设置分隔细线静态视觉厚度（钳制在 `1.0..=2.0`）。
    #[must_use]
    pub fn with_divider_size(mut self, divider_size: f32) -> Self {
        self.divider_size = divider_size.clamp(1.0, 2.0);
        self
    }

    /// 设置命中热区图层编号。
    #[must_use]
    pub const fn with_hit_layer(mut self, hit_layer: unbound_input::HitLayer) -> Self {
        self.hit_layer = hit_layer;
        self
    }

    /// 设置图元绘制顺序键。
    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    /// 设置独立的命中测试顺序键。
    #[must_use]
    pub const fn with_hit_z(mut self, hit_z: u32) -> Self {
        self.hit_z = Some(hit_z);
        self
    }

    /// 设置无障碍节点标签。
    #[must_use]
    pub fn with_a11y_label(mut self, label: impl Into<String>) -> Self {
        self.a11y_label = label.into();
        self
    }

    /// 设置无障碍数值与范围元数据（百分比或像素区间）。
    #[must_use]
    pub const fn with_numeric_range(
        mut self,
        value_now: f64,
        value_min: f64,
        value_max: f64,
        value_step: Option<f64>,
    ) -> Self {
        self.value_now = value_now;
        self.value_min = value_min;
        self.value_max = value_max;
        self.value_step = value_step;
        self
    }

    /// 设置无障碍可读数值文本（例如 `"320 px"` 或 `"50%"`）。
    #[must_use]
    pub fn with_value_text(mut self, text: impl Into<String>) -> Self {
        self.value_text = Some(text.into());
        self
    }

    /// 设置键盘焦点环圆角半径。
    #[must_use]
    pub fn with_focus_radius(mut self, radius: f32) -> Self {
        self.focus_radius = radius.max(0.0);
        self
    }

    /// 面板是否按水平方向（左右）排列，即分割条自身为竖直条。
    #[must_use]
    pub const fn is_horizontal(&self) -> bool {
        !matches!(self.axis, ScrollAxis::Vertical)
    }

    /// 返回该分割条对应的缩放光标。
    #[must_use]
    pub const fn cursor(&self) -> CursorKind {
        splitter_cursor(self.axis)
    }

    /// 返回生效的命中顺序键。
    #[must_use]
    pub const fn effective_hit_z(&self) -> u32 {
        match self.hit_z {
            Some(z) => z,
            None => self.z as u32,
        }
    }

    /// 返回热区沿缩放轴方向的厚度（水平分栏取宽，垂直分栏取高）。
    #[must_use]
    pub const fn handle_extent(&self) -> f32 {
        if self.is_horizontal() {
            self.rect.size.x
        } else {
            self.rect.size.y
        }
    }
}

/// 发射唯一分割条原语的图元、命中热区、无障碍节点与焦点规格。
///
/// 满足 ADR-0132 恒定图元数：无论处于空闲、悬停、按压、拖拽、磁吸或禁用态，
/// 也不论 `idle_visible` 为 `true` 或 `false`，输出图元数量在给定几何与样式下严格恒定。
#[must_use]
pub fn emit_splitter_bar(
    node: u64,
    desc: &SplitterBarDesc,
    state: SplitterBarState,
    control: ControlState,
    tokens: SplitterBarTokens,
) -> WidgetOutput {
    let rect = desc.rect;
    let disabled = control.disabled;
    let active = !disabled
        && (matches!(control.phase, PointerPhase::Hovered | PointerPhase::Pressed)
            || state.dragging
            || state.snapped);
    let visible = desc.idle_visible || active;

    let track = if !visible {
        Token::NONE
    } else if disabled {
        Token::CONTROL_DISABLED_BG
    } else if active {
        tokens.track_active
    } else {
        tokens.track
    };
    let grip_color = if !visible {
        Token::NONE
    } else if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if active {
        tokens.grip_active
    } else {
        tokens.grip
    };

    let handle_extent = desc.handle_extent();
    let max_thickness = handle_extent.max(0.0);
    let base_divider = desc.divider_size.clamp(1.0, 2.0).min(max_thickness);
    let divider_thickness = if disabled {
        base_divider
    } else if state.snapped {
        3.0_f32.min(max_thickness).max(base_divider)
    } else if active {
        base_divider.max(2.0).min(max_thickness)
    } else {
        base_divider
    };

    let divider = if desc.is_horizontal() {
        let x = match desc.align {
            SplitterLineAlign::Center => rect.origin.x + (rect.size.x - divider_thickness) * 0.5,
            SplitterLineAlign::StartEdge => rect.origin.x,
            SplitterLineAlign::EndEdge => {
                rect.origin.x + (rect.size.x - divider_thickness).max(0.0)
            }
        };
        Rect::new(x, rect.origin.y, divider_thickness, rect.size.y)
    } else {
        let y = match desc.align {
            SplitterLineAlign::Center => rect.origin.y + (rect.size.y - divider_thickness) * 0.5,
            SplitterLineAlign::StartEdge => rect.origin.y,
            SplitterLineAlign::EndEdge => {
                rect.origin.y + (rect.size.y - divider_thickness).max(0.0)
            }
        };
        Rect::new(rect.origin.x, y, rect.size.x, divider_thickness)
    };

    let mut primitives = Vec::with_capacity(4);
    if desc.show_divider && divider.width() > 0.0 && divider.height() > 0.0 {
        primitives.push(surface(divider, 0.0, track, desc.z));
    }

    let (cx, cy) = match desc.align {
        SplitterLineAlign::Center => (
            rect.origin.x + rect.size.x * 0.5,
            rect.origin.y + rect.size.y * 0.5,
        ),
        SplitterLineAlign::StartEdge | SplitterLineAlign::EndEdge => (
            divider.origin.x + divider.size.x * 0.5,
            divider.origin.y + divider.size.y * 0.5,
        ),
    };
    match desc.grip_style {
        SplitGripStyle::Pill => {
            let (pw, ph) = if desc.is_horizontal() {
                (4.0, 24.0_f32.min(rect.size.y))
            } else {
                (24.0_f32.min(rect.size.x), 4.0)
            };
            if pw > 0.0 && ph > 0.0 {
                let pill_r = Rect::new(cx - pw * 0.5, cy - ph * 0.5, pw, ph);
                primitives.push(surface(pill_r, 2.0, grip_color, desc.z));
            }
        }
        SplitGripStyle::Dots => {
            // 沿分隔条中心排列的三个圆点，无需字形即可提供直观拖拽提示。
            let dot = (handle_extent * 0.22).clamp(1.0, 2.5);
            for offset in [-1.0f32, 0.0, 1.0] {
                let centre = if desc.is_horizontal() {
                    Vec2::new(cx, cy + offset * dot * 3.0)
                } else {
                    Vec2::new(cx + offset * dot * 3.0, cy)
                };
                if desc.is_horizontal() && rect.size.y < dot * 9.0 {
                    continue;
                }
                if !desc.is_horizontal() && rect.size.x < dot * 9.0 {
                    continue;
                }
                primitives.push(dot_primitive(centre, dot, grip_color, desc.z));
            }
        }
        SplitGripStyle::None => {}
    }

    let focus_visual = (control.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(rect, desc.focus_radius));

    let hit = (!disabled && rect.width() > 0.0 && rect.height() > 0.0).then(|| {
        HitRegion::new(node, desc.hit_layer, desc.effective_hit_z(), rect)
            .with_cursor(desc.cursor())
    });

    let label = if desc.a11y_label.is_empty() {
        DEFAULT_A11Y_LABEL
    } else {
        desc.a11y_label.as_str()
    };
    let mut a11y = A11yNode::new(Role::Splitter, label, rect)
        .clickable()
        .disabled(disabled)
        .with_numeric_value(desc.value_now)
        .with_numeric_range(desc.value_min, desc.value_max, desc.value_step);
    if !disabled {
        a11y.actions.insert(A11yAction::Increment);
        a11y.actions.insert(A11yAction::Decrement);
    }
    a11y.value = desc
        .value_text
        .clone()
        .unwrap_or_else(|| format!("{:.0}%", desc.value_now.round()));

    let mut out = WidgetOutput {
        primitives,
        payloads: Vec::<GpuPayload>::new(),
        hit,
        a11y: Some(a11y),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    };
    if out.focusable {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
        );
    }
    out
}

/// 小型圆形抓手圆点图元。
fn dot_primitive(centre: Vec2, radius: f32, color: Token, z: u16) -> GpuPrimitiveInstance {
    let dot = Rect::new(
        centre.x - radius,
        centre.y - radius,
        radius * 2.0,
        radius * 2.0,
    );
    let mut primitive = instance(
        dot,
        [radius; 4],
        color,
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Content,
        z,
    );
    primitive.border_token_or_tex = Token::NONE.raw() as u32;
    primitive
}

/// 独立可复用的声明式分割条控件（实现 [`UiWidget`]）。
///
/// 内置悬停/拖拽/双击复位/键盘微调/无障碍行为，遵守 ADR-0140 `DirectManipulation` 0ms 豁免：
/// 左键命中后立即进入拖拽态，无启动延迟或防误触遮罩。
#[derive(Clone)]
pub struct SplitterBar {
    /// 底层分割条描述符。
    pub desc: SplitterBarDesc,
    /// 语义配色令牌。
    pub tokens: SplitterBarTokens,
    /// 是否禁用交互（例如遮罩期阻塞指针命中）。
    pub disabled: bool,
    /// 外部宿主驱动的激活/拖拽高亮覆盖。
    pub active_override: bool,
    /// 外部宿主驱动的磁吸 `3px` 高亮覆盖。
    pub snapped_override: bool,
    /// 是否允许聚焦后通过方向键微调（默认 `true`）。
    pub keyboard_resize: bool,
    /// 单次键盘方向键触发的微调步长（默认 `16.0` 逻辑像素）。
    pub keyboard_step: f32,
    /// 拖拽开始回调（左键按下命中即刻触发，0ms DirectManipulation）。
    on_drag_start: Option<Arc<dyn Fn(Vec2) + Send + Sync>>,
    /// 拖拽移动回调（每帧指针坐标）。
    on_drag: Option<Arc<dyn Fn(Vec2) + Send + Sync>>,
    /// 拖拽结束回调（左键抬起坐标）。
    on_drag_end: Option<Arc<dyn Fn(Vec2) + Send + Sync>>,
    /// 双击回调（通常用于复位默认比例或宽度）。
    on_double_click: Option<Arc<dyn Fn() + Send + Sync>>,
    /// 键盘方向键微调回调（负值向起始侧，正值向末尾侧）。
    on_nudge: Option<Arc<dyn Fn(f32) + Send + Sync>>,
}

impl fmt::Debug for SplitterBar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SplitterBar")
            .field("desc", &self.desc)
            .field("tokens", &self.tokens)
            .field("disabled", &self.disabled)
            .field("active_override", &self.active_override)
            .field("snapped_override", &self.snapped_override)
            .field("keyboard_resize", &self.keyboard_resize)
            .field("keyboard_step", &self.keyboard_step)
            .field("has_on_drag_start", &self.on_drag_start.is_some())
            .field("has_on_drag", &self.on_drag.is_some())
            .field("has_on_drag_end", &self.on_drag_end.is_some())
            .field("has_on_double_click", &self.on_double_click.is_some())
            .field("has_on_nudge", &self.on_nudge.is_some())
            .finish()
    }
}

impl SplitterBar {
    /// 创建指定轴向的独立分割条控件。
    #[must_use]
    pub fn new(axis: ScrollAxis) -> Self {
        Self {
            desc: SplitterBarDesc::new(Rect::ZERO, axis),
            tokens: SplitterBarTokens::standard(),
            disabled: false,
            active_override: false,
            snapped_override: false,
            keyboard_resize: true,
            keyboard_step: DEFAULT_KEYBOARD_STEP,
            on_drag_start: None,
            on_drag: None,
            on_drag_end: None,
            on_double_click: None,
            on_nudge: None,
        }
    }

    /// 创建左右分栏用的竖直分割条控件。
    #[must_use]
    pub fn horizontal() -> Self {
        Self::new(ScrollAxis::Horizontal)
    }

    /// 创建上下分栏用的水平分割条控件。
    #[must_use]
    pub fn vertical() -> Self {
        Self::new(ScrollAxis::Vertical)
    }

    /// 由已有 [`SplitterBarDesc`] 构造分割条控件。
    #[must_use]
    pub fn from_desc(desc: SplitterBarDesc) -> Self {
        Self {
            desc,
            tokens: SplitterBarTokens::standard(),
            disabled: false,
            active_override: false,
            snapped_override: false,
            keyboard_resize: true,
            keyboard_step: DEFAULT_KEYBOARD_STEP,
            on_drag_start: None,
            on_drag: None,
            on_drag_end: None,
            on_double_click: None,
            on_nudge: None,
        }
    }

    /// 设置细线在热区内的对齐方式。
    #[must_use]
    pub const fn with_align(mut self, align: SplitterLineAlign) -> Self {
        self.desc.align = align;
        self
    }

    /// 设置中央抓手样式。
    #[must_use]
    pub const fn with_grip_style(mut self, grip_style: SplitGripStyle) -> Self {
        self.desc.grip_style = grip_style;
        self
    }

    /// 设置空闲态是否可见。
    #[must_use]
    pub const fn with_idle_visible(mut self, idle_visible: bool) -> Self {
        self.desc.idle_visible = idle_visible;
        self
    }

    /// 设置命中热区图层。
    #[must_use]
    pub const fn with_hit_layer(mut self, hit_layer: unbound_input::HitLayer) -> Self {
        self.desc.hit_layer = hit_layer;
        self
    }

    /// 设置图元绘制顺序键。
    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.desc.z = z;
        self
    }

    /// 设置独立命中顺序键。
    #[must_use]
    pub const fn with_hit_z(mut self, hit_z: u32) -> Self {
        self.desc.hit_z = Some(hit_z);
        self
    }

    /// 设置无障碍标签。
    #[must_use]
    pub fn with_a11y_label(mut self, label: impl Into<String>) -> Self {
        self.desc.a11y_label = label.into();
        self
    }

    /// 设置无障碍数值与范围元数据。
    #[must_use]
    pub const fn with_numeric_range(
        mut self,
        value_now: f64,
        value_min: f64,
        value_max: f64,
        value_step: Option<f64>,
    ) -> Self {
        self.desc.value_now = value_now;
        self.desc.value_min = value_min;
        self.desc.value_max = value_max;
        self.desc.value_step = value_step;
        self
    }

    /// 设置无障碍可读数值文本。
    #[must_use]
    pub fn with_value_text(mut self, text: impl Into<String>) -> Self {
        self.desc.value_text = Some(text.into());
        self
    }

    /// 替换语义配色令牌。
    #[must_use]
    pub const fn with_tokens(mut self, tokens: SplitterBarTokens) -> Self {
        self.tokens = tokens;
        self
    }

    /// 设置禁用状态。
    #[must_use]
    pub const fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 设置外部宿主驱动的激活高亮覆盖。
    #[must_use]
    pub const fn with_active(mut self, active: bool) -> Self {
        self.active_override = active;
        self
    }

    /// 设置外部宿主驱动的磁吸 `3px` 高亮覆盖。
    #[must_use]
    pub const fn with_snapped(mut self, snapped: bool) -> Self {
        self.snapped_override = snapped;
        self
    }

    /// 开启或关闭键盘方向键微调。
    #[must_use]
    pub const fn with_keyboard_resize(mut self, enabled: bool) -> Self {
        self.keyboard_resize = enabled;
        self
    }

    /// 设置键盘方向键单次微调步长（正数）。
    #[must_use]
    pub fn with_keyboard_step(mut self, step: f32) -> Self {
        self.keyboard_step = step.max(1.0);
        self
    }

    /// 注册拖拽开始回调。
    #[must_use]
    pub fn on_drag_start(mut self, cb: impl Fn(Vec2) + Send + Sync + 'static) -> Self {
        self.on_drag_start = Some(Arc::new(cb));
        self
    }

    /// 注册拖拽移动回调。
    #[must_use]
    pub fn on_drag(mut self, cb: impl Fn(Vec2) + Send + Sync + 'static) -> Self {
        self.on_drag = Some(Arc::new(cb));
        self
    }

    /// 注册拖拽结束回调。
    #[must_use]
    pub fn on_drag_end(mut self, cb: impl Fn(Vec2) + Send + Sync + 'static) -> Self {
        self.on_drag_end = Some(Arc::new(cb));
        self
    }

    /// 注册双击回调。
    #[must_use]
    pub fn on_double_click(mut self, cb: impl Fn() + Send + Sync + 'static) -> Self {
        self.on_double_click = Some(Arc::new(cb));
        self
    }

    /// 注册键盘方向键微调回调。
    #[must_use]
    pub fn on_nudge(mut self, cb: impl Fn(f32) + Send + Sync + 'static) -> Self {
        self.on_nudge = Some(Arc::new(cb));
        self
    }
}

impl UiWidget for SplitterBar {
    type State = SplitterBarState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::LeafAction {
            activation: unbound_input::ActivationPolicy::None,
        };

    fn claims_pointer_drag(&self) -> bool {
        true
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        if self.desc.is_horizontal() {
            Vec2::new(
                self.desc.rect.width().max(SPLIT_HANDLE),
                self.desc.rect.height().max(16.0),
            )
        } else {
            Vec2::new(
                self.desc.rect.width().max(16.0),
                self.desc.rect.height().max(SPLIT_HANDLE),
            )
        }
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        if self.disabled {
            return WidgetReduceOutcome::ignored();
        }
        match event {
            WidgetInputEvent::PointerDown {
                pos, click_count, ..
            } => {
                if !rect.contains_point(*pos) {
                    return WidgetReduceOutcome::ignored();
                }
                if *click_count >= 2 {
                    state.dragging = false;
                    state.snapped = false;
                    state.drag_origin = None;
                    if let Some(cb) = &self.on_double_click {
                        cb();
                    }
                    WidgetReduceOutcome::consumed()
                } else {
                    // ADR-0140 DirectManipulation：0ms 豁免延迟，按下即刻进入拖拽态。
                    state.dragging = true;
                    state.snapped = false;
                    state.drag_origin = Some(if self.desc.is_horizontal() {
                        pos.x
                    } else {
                        pos.y
                    });
                    if let Some(cb) = &self.on_drag_start {
                        cb(*pos);
                    }
                    let owns_drag_callbacks = self.on_drag_start.is_some()
                        || self.on_drag.is_some()
                        || self.on_drag_end.is_some();
                    if owns_drag_callbacks {
                        WidgetReduceOutcome::absorbed()
                    } else {
                        WidgetReduceOutcome::consumed()
                    }
                }
            }
            WidgetInputEvent::PointerDrag { pos } => {
                if !state.dragging {
                    return WidgetReduceOutcome::ignored();
                }
                if let Some(cb) = &self.on_drag {
                    cb(*pos);
                }
                WidgetReduceOutcome::consumed()
            }
            WidgetInputEvent::PointerUp { pos, .. } => {
                if !state.dragging {
                    return WidgetReduceOutcome::ignored();
                }
                state.dragging = false;
                state.snapped = false;
                state.drag_origin = None;
                if let Some(cb) = &self.on_drag_end {
                    cb(*pos);
                }
                WidgetReduceOutcome::consumed()
            }
            WidgetInputEvent::PointerCancel => {
                if !state.dragging {
                    return WidgetReduceOutcome::ignored();
                }
                state.dragging = false;
                state.snapped = false;
                state.drag_origin = None;
                WidgetReduceOutcome::consumed()
            }
            WidgetInputEvent::Command { id, .. } if self.keyboard_resize => {
                use unbound_input::commands::builtin_commands as bc;
                let delta = match (self.desc.is_horizontal(), id.as_str()) {
                    (true, bc::NAV_LEFT) | (false, bc::NAV_UP) => Some(-self.keyboard_step),
                    (true, bc::NAV_RIGHT) | (false, bc::NAV_DOWN) => Some(self.keyboard_step),
                    _ => None,
                };
                if let Some(step) = delta {
                    if let Some(cb) = &self.on_nudge {
                        cb(step);
                    }
                    WidgetReduceOutcome::consumed()
                } else {
                    WidgetReduceOutcome::ignored()
                }
            }
            _ => WidgetReduceOutcome::ignored(),
        }
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.desc.clone();
        desc.rect = rect;
        let effective_control = ControlState {
            disabled: control.disabled || self.disabled,
            ..control
        };
        let effective_state = SplitterBarState {
            dragging: state.dragging || self.active_override,
            snapped: state.snapped || self.snapped_override,
            drag_origin: state.drag_origin,
        };
        emit_splitter_bar(node, &desc, effective_state, effective_control, self.tokens)
    }
}
