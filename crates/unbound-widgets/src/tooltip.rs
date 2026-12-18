//! 带延迟、鼠标穿透与窗口边界防溢出自动定位的悬停工具提示（Tooltip）。
//!
//! 工具提示是唯一**绝不能**接收输入的浮层：它出现在指针下方，
//! 若设置命中区域反而会窃取维持其显示的悬停事件。因此 [`emit_tooltip`] 返回的
//! `WidgetOutput` 中 `hit: None` 且 `focusable: false`，而 [`TooltipState`] 持有延迟计时，
//! 使指针扫过工具栏时不会为每个按钮都闪烁气泡。
//!
//! 默认视觉对齐 Win11 Fluent ToolTip 与 `parity` 基线：
//! - `4.0px` 圆角（[`TOOLTIP_RADIUS`]）
//! - [`crate::surface_chrome::SurfaceChrome::overlay`] 统一浮层材质与 `1.0px` 微描边（[`TOOLTIP_BORDER_WIDTH`]），一致响应全局 `SurfaceStyle` 与高对比降级
//! - 轻量阴影（[`TOOLTIP_SHADOW`]）
//! - `12.0px` 左对齐自动换行（[`TOOLTIP_FONT_SIZE`] / [`TOOLTIP_MAX_WIDTH`]）
//! - WinUI 3 非对称内边距 `9, 6, 9, 8`（左/上/右/下，[`TOOLTIP_PADDING`]）
//!
//! 除 [`TooltipDesc::new`] / [`TooltipDesc::labeled`] 纯文本构造外，
//! 本模块遵循 ADR-0030 提供纯展示富内容容器排版（[`TooltipDesc::rich`]、
//! [`TooltipDesc::layout`]）与组合发射（[`TooltipDesc::render_with_content`]），
//! 便于在气泡内自由组合图标、标题、正文、`Kbd` 快捷键徽章等任意展示元素。
//!
//! 位置求解统一经由 [`place_tooltip_in_window`]：
//! - 优先采用 `placement` 指定方向；
//! - 当靠近窗口边缘导致主轴空间不足时，自动翻转至对向（`Top <-> Bottom`、`Left <-> Right`）或正交轴；
//! - 最终严格钳制在窗口视口（扣除 `viewport_margin` 安全边距）之内，确保工具提示在任意角落触发时均不出窗口。

use accesskit::Role;
use unbound_input::{KeyDisplayDialect, ShortcutDisplaySpec, ShortcutParseError};
use unbound_math::{Rect, Vec2, clamp_safe};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::ergonomics::{AlignX, AlignY, TextCtx};
use crate::kbd::{KbdSize, KbdVariant};
use crate::overlay::{place_tooltip_in_window, OverlayEntry, PlacedPopup, Placement, POPUP_GAP};
use crate::primitive::glyphs as emit_glyphs;
use crate::surface_chrome::{OverlayElevationTier, SurfaceChrome};
use crate::shortcut_hint::{
    emit_shortcut_hint, emit_shortcut_hint_with_shaper, OverflowPolicy, ShortcutHintDesc,
    ShortcutHintLayout,
};
use crate::{ControlState, OverlaySurface, WidgetDesc, WidgetOutput};

/// 工具提示出现前指针必须停留的时长（毫秒）。
pub const TOOLTIP_DELAY_MS: f32 = 400.0;
/// 上一个工具提示关闭后的悬停预热窗口（毫秒，ADR-0035）。
/// 在此窗口内移至相邻触发器时跳过常规延迟立即显示。
pub const TOOLTIP_WARMUP_MS: f32 = 300.0;
/// 自动换行后工具提示的最大宽度。对齐 WinUI `ToolTipMaxWidth = 320`。
pub const TOOLTIP_MAX_WIDTH: f32 = 320.0;
/// 工具提示轻量阴影模糊半径（逻辑像素），轻于 `Popover`（24px）与 `HoverCard`（22px）。
pub const TOOLTIP_SHADOW: f32 = OverlayElevationTier::Tooltip.shadow_radius();
/// 气泡圆角半径。对齐 WinUI `ControlCornerRadius = 4` 与 `parity` 基线。
pub const TOOLTIP_RADIUS: f32 = 4.0;
/// 气泡外描边宽度（逻辑像素）。对齐 WinUI 3 `SurfaceStroke`（1px 微描边）。
pub const TOOLTIP_BORDER_WIDTH: f32 = 1.0;
/// 工具提示默认字号（逻辑像素）。对齐 WinUI 3 `ToolTip` 12px 正文基线。
pub const TOOLTIP_FONT_SIZE: f32 = 12.0;
/// 工具提示默认单行行高（逻辑像素）。对齐 `parity` 基线的 16px 行框。
pub const TOOLTIP_LINE_HEIGHT: f32 = 16.0;
/// WinUI 3 默认非对称内边距（左 9、上 6、右 9、下 8）。
pub const TOOLTIP_PADDING: TooltipPadding = TooltipPadding::WINUI_DEFAULT;
/// 工具提示正文与右侧快捷键提示之间的水平间距（逻辑像素）。
pub const TOOLTIP_SHORTCUT_GAP: f32 = 8.0;
/// 工具提示换行正文与下方快捷键提示之间的垂直间距（逻辑像素）。
pub const TOOLTIP_SHORTCUT_ROW_GAP: f32 = 4.0;
/// 同行共享布局时左侧文案保留的最小可读宽度（逻辑像素）。
pub const TOOLTIP_SHORTCUT_MIN_TEXT_WIDTH: f32 = 48.0;

/// 工具提示四边内边距（逻辑像素，顺序为左/上/右/下）。
///
/// 对齐 WinUI 3 `ToolTipBorderPadding = 9, 6, 9, 8` 非对称基线，
/// 同时实现 `From<Vec2>` 以兼容既有对称内边距调用方。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TooltipPadding {
    /// 左内边距（逻辑像素）。
    pub left: f32,
    /// 上内边距（逻辑像素）。
    pub top: f32,
    /// 右内边距（逻辑像素）。
    pub right: f32,
    /// 下内边距（逻辑像素）。
    pub bottom: f32,
}

impl TooltipPadding {
    /// WinUI 3 官方默认内边距：`9, 6, 9, 8`（左/上/右/下）。
    pub const WINUI_DEFAULT: Self = Self {
        left: 9.0,
        top: 6.0,
        right: 9.0,
        bottom: 8.0,
    };

    /// 按左/上/右/下四边构造内边距。
    #[must_use]
    pub const fn new(left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    /// 构造水平/垂直对称内边距。
    #[must_use]
    pub const fn symmetric(horizontal: f32, vertical: f32) -> Self {
        Self {
            left: horizontal,
            top: vertical,
            right: horizontal,
            bottom: vertical,
        }
    }

    /// 水平方向总内边距（`left + right`）。
    #[must_use]
    pub fn horizontal(self) -> f32 {
        self.left + self.right
    }

    /// 垂直方向总内边距（`top + bottom`）。
    #[must_use]
    pub fn vertical(self) -> f32 {
        self.top + self.bottom
    }

    /// 将四边负值钳制为 `0.0`。
    #[must_use]
    pub fn sanitized(self) -> Self {
        Self {
            left: self.left.max(0.0),
            top: self.top.max(0.0),
            right: self.right.max(0.0),
            bottom: self.bottom.max(0.0),
        }
    }
}

impl Default for TooltipPadding {
    fn default() -> Self {
        Self::WINUI_DEFAULT
    }
}

impl From<Vec2> for TooltipPadding {
    fn from(v: Vec2) -> Self {
        Self::symmetric(v.x, v.y).sanitized()
    }
}

impl From<[f32; 4]> for TooltipPadding {
    fn from(edges: [f32; 4]) -> Self {
        Self::new(edges[0], edges[1], edges[2], edges[3]).sanitized()
    }
}

/// 工具提示内正文与一等快捷键提示的互斥排版结果（零重叠）。
#[derive(Clone, Debug, PartialEq)]
pub struct TooltipShortcutLayout {
    /// 正文文本绘制区域（与快捷键区严格互斥）。
    pub text_rect: Rect,
    /// 已定位的快捷键提示描述符（默认 `Outline` / `Xs`）。
    pub hint: ShortcutHintDesc,
    /// 快捷键提示的测宽与降级布局结果。
    pub hint_layout: ShortcutHintLayout,
    /// 是否折行放置于正文下方（`false` 表示右侧同行，`true` 表示下方）。
    pub stacked_below: bool,
}

/// 富内容工具提示气泡的完整布局结果（供 `Canvas` 或自定义绘制使用）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TooltipLayout {
    /// 气泡外框的最终窗口矩形（已自动翻转并钳制在视口安全区内）。
    pub outer_rect: Rect,
    /// 扣除四边内边距后的内容区域矩形（供内部组合图标、标题、正文、`Kbd` 等元素）。
    pub content_rect: Rect,
    /// 实际选定的放置方向（发生防溢出翻转后可能与首选方向不同）。
    pub chosen_placement: Placement,
    /// 气泡朝向锚点的箭头尖端坐标。
    pub arrow_tip: Vec2,
}

/// 绝对悬停截止时间戳（毫秒）。
///
/// 本 crate 尚无定时器队列，因此延迟以调用方注册（`TooltipState::schedule`）
/// 并用帧时钟轮询（`TooltipState::poll`）的截止时间表示。待 `TimerQueue` 落地后，
/// 本结构体即可直接存入其中：它携带调度器所需的一切，且不依赖任何控件树。
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct TooltipDelay {
    /// 悬停开始时的时钟值。
    pub started_ms: f32,
    /// 指针需要停留的时长。
    pub delay_ms: f32,
}

impl TooltipDelay {
    /// 注册自 `now_ms` 起延迟 `delay_ms` 的截止时间。
    #[must_use]
    pub fn start(now_ms: f32, delay_ms: f32) -> Self {
        Self {
            started_ms: now_ms,
            delay_ms: delay_ms.max(0.0),
        }
    }

    /// 工具提示到期显示的时钟值。
    #[must_use]
    pub fn deadline_ms(&self) -> f32 {
        self.started_ms + self.delay_ms
    }

    /// 在 `now_ms` 时刻截止时间是否已过。
    #[must_use]
    pub fn is_due(&self, now_ms: f32) -> bool {
        now_ms >= self.deadline_ms()
    }

    /// 距离截止时间还剩多久（永不为负）。
    #[must_use]
    pub fn remaining(&self, now_ms: f32) -> f32 {
        (self.deadline_ms() - now_ms).max(0.0)
    }
}

/// 按 `max_width` 与每字符估算步进进行贪心自动换行。
///
/// 超过单行宽度的单词会被硬拆，确保返回行不超过 `max_chars = floor(max_width / char_width)`。
/// 这是一个测量辅助函数：调用方传入其文本引擎的平均步进，使控件 crate 独立于具体字体栈。
#[must_use]
pub fn wrap_text(text: &str, max_width: f32, char_width: f32) -> Vec<String> {
    let max_width = if max_width > 0.0 {
        max_width
    } else {
        TOOLTIP_MAX_WIDTH
    };
    let char_width = if char_width > 0.0 { char_width } else { 1.0 };
    let max_chars = (max_width / char_width).floor().max(1.0) as usize;

    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let mut remaining = word;
        while remaining.chars().count() > max_chars {
            if !current.is_empty() {
                lines.push(std::mem::take(&mut current));
            }
            let chunk: String = remaining.chars().take(max_chars).collect();
            remaining = remaining.get(chunk.len()..).unwrap_or("");
            lines.push(chunk);
        }
        if remaining.is_empty() {
            continue;
        }
        let used = current.chars().count();
        let candidate = if used == 0 {
            remaining.chars().count()
        } else {
            used + 1 + remaining.chars().count()
        };
        if candidate > max_chars && used > 0 {
            lines.push(std::mem::take(&mut current));
        }
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(remaining);
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

/// 工具提示描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct TooltipDesc {
    /// 触发器矩形。
    pub anchor: Rect,
    /// 气泡必须保持在内的窗口视口矩形。
    pub viewport: Rect,
    /// 已测量的气泡外框尺寸。
    pub size: Vec2,
    /// 气泡的首选放置位置。
    pub placement: Placement,
    /// 显示前的延迟时长（毫秒）。
    pub delay_ms: f32,
    /// [`Self::with_wrapped_text`] 与自动换行排版使用的最大气泡宽度。
    pub max_width: f32,
    /// 圆角半径。
    pub radius: f32,
    /// 绘制顺序键。
    pub z: u16,
    /// 工具提示文本内容（同步用于无障碍语义标签与声明式排版）。
    pub label: String,
    /// 气泡与触发器之间的间距（逻辑像素）。
    pub gap: f32,
    /// 气泡与窗口边缘保持的最小安全内边距（逻辑像素）。
    pub viewport_margin: f32,
    /// 气泡内部四边非对称内边距（逻辑像素，默认 WinUI 3 `9, 6, 9, 8`）。
    pub padding: TooltipPadding,
    /// 可选一等快捷键展示规格（`None` 或空规格时退化为纯文本工具提示）。
    pub shortcut: Option<ShortcutDisplaySpec>,
    /// 快捷键展示方言（默认 [`KeyDisplayDialect::host_default()`]）。
    pub shortcut_dialect: KeyDisplayDialect,
    /// 快捷键键帽尺寸（默认 [`KbdSize::Xs`]）。
    pub shortcut_size: KbdSize,
    /// 快捷键键帽视觉变体（默认 [`KbdVariant::Outline`]）。
    pub shortcut_variant: KbdVariant,
}

impl TooltipDesc {
    #[must_use]
    pub fn new(anchor: Rect, viewport: Rect, size: Vec2) -> Self {
        Self {
            anchor,
            viewport,
            size,
            placement: Placement::TopStart,
            delay_ms: TOOLTIP_DELAY_MS,
            max_width: TOOLTIP_MAX_WIDTH,
            radius: TOOLTIP_RADIUS,
            z: 940,
            label: String::new(),
            gap: POPUP_GAP,
            viewport_margin: 0.0,
            padding: TOOLTIP_PADDING,
            shortcut: None,
            shortcut_dialect: KeyDisplayDialect::host_default(),
            shortcut_size: KbdSize::Xs,
            shortcut_variant: KbdVariant::Outline,
        }
    }

    /// 创建带文本标签的工具提示描述符，并自动估算气泡尺寸与启用窗口边缘安全间距。
    #[must_use]
    pub fn labeled(anchor: Rect, viewport: Rect, label: impl Into<String>) -> Self {
        let label = label.into();
        let padding = TOOLTIP_PADDING;
        let max_content_w = (TOOLTIP_MAX_WIDTH - padding.horizontal()).max(1.0);
        let lines = wrap_text(&label, max_content_w, 7.2);
        let line_count = lines.len().max(1) as f32;
        let widest = lines
            .iter()
            .map(|l| l.chars().count() as f32 * 7.2)
            .fold(40.0_f32, f32::max);
        let size = Vec2::new(
            (widest + padding.horizontal()).min(TOOLTIP_MAX_WIDTH),
            line_count * TOOLTIP_LINE_HEIGHT + padding.vertical(),
        );
        Self {
            anchor,
            viewport,
            size,
            placement: Placement::Top,
            delay_ms: TOOLTIP_DELAY_MS,
            max_width: TOOLTIP_MAX_WIDTH,
            radius: TOOLTIP_RADIUS,
            z: 940,
            label,
            gap: 6.0,
            viewport_margin: crate::overlay::TOOLTIP_VIEWPORT_MARGIN,
            padding,
            shortcut: None,
            shortcut_dialect: KeyDisplayDialect::host_default(),
            shortcut_size: KbdSize::Xs,
            shortcut_variant: KbdVariant::Outline,
        }
    }

    /// 按自定义富内容区域尺寸 `content_size` 创建工具提示描述符（ADR-0030）。
    ///
    /// 自动叠加 WinUI 3 非对称内边距（[`TOOLTIP_PADDING`]）并按 [`TOOLTIP_MAX_WIDTH`] 限制外框宽度，
    /// 同时启用默认安全边距与窗口内自动翻转。若需超过 `320px` 的自定义宽度，
    /// 可继续链式调用 [`Self::with_max_width`] 与 [`Self::with_content_size`]。
    #[must_use]
    pub fn rich(anchor: Rect, viewport: Rect, content_size: Vec2) -> Self {
        let mut desc = Self {
            anchor,
            viewport,
            size: Vec2::ZERO,
            placement: Placement::Top,
            delay_ms: TOOLTIP_DELAY_MS,
            max_width: TOOLTIP_MAX_WIDTH,
            radius: TOOLTIP_RADIUS,
            z: 940,
            label: String::new(),
            gap: 6.0,
            viewport_margin: crate::overlay::TOOLTIP_VIEWPORT_MARGIN,
            padding: TOOLTIP_PADDING,
            shortcut: None,
            shortcut_dialect: KeyDisplayDialect::host_default(),
            shortcut_size: KbdSize::Xs,
            shortcut_variant: KbdVariant::Outline,
        };
        desc.size = desc.outer_size_for_content(content_size);
        desc
    }

    /// 设置工具提示文本标签（纯文本场景下用于绘制，富内容场景下用于无障碍语义名称）。
    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// 绑定一等快捷键展示规格（空规格自动退化为 `None`），并按需扩展气泡测宽。
    #[must_use]
    pub fn with_shortcut(mut self, shortcut: ShortcutDisplaySpec) -> Self {
        self.shortcut = (!shortcut.is_empty()).then_some(shortcut);
        self.expand_size_for_shortcut(None);
        self
    }

    /// 绑定可选一等快捷键展示规格（用于命令解绑时传入 `None` 自动退化为纯文本）。
    #[must_use]
    pub fn with_shortcut_opt(mut self, shortcut: Option<ShortcutDisplaySpec>) -> Self {
        self.shortcut = shortcut.filter(|spec| !spec.is_empty());
        self.expand_size_for_shortcut(None);
        self
    }

    /// 通过安全字符串解析器绑定一等快捷键（空串或解析失败时静默退化为纯文本）。
    #[must_use]
    pub fn with_shortcut_str(self, raw: &str) -> Self {
        let parsed = unbound_input::parse_shortcut_str(raw).ok();
        self.with_shortcut_opt(parsed)
    }

    /// 通过安全字符串解析器绑定一等快捷键（解析失败时返回 [`ShortcutParseError`]）。
    ///
    /// # Errors
    ///
    /// 当快捷键字符串语法无效时返回 [`ShortcutParseError`]。
    pub fn try_with_shortcut_str(self, raw: &str) -> Result<Self, ShortcutParseError> {
        let parsed = unbound_input::parse_shortcut_str(raw)?;
        Ok(self.with_shortcut(parsed))
    }

    /// 设置快捷键显示方言。
    #[must_use]
    pub const fn with_shortcut_dialect(mut self, dialect: KeyDisplayDialect) -> Self {
        self.shortcut_dialect = dialect;
        self
    }

    /// 设置快捷键键帽尺寸（默认 [`KbdSize::Xs`]）。
    #[must_use]
    pub const fn with_shortcut_size(mut self, size: KbdSize) -> Self {
        self.shortcut_size = size;
        self
    }

    /// 设置快捷键键帽视觉变体（默认 [`KbdVariant::Outline`]）。
    #[must_use]
    pub const fn with_shortcut_variant(mut self, variant: KbdVariant) -> Self {
        self.shortcut_variant = variant;
        self
    }

    /// 设置首选放置方向。
    #[must_use]
    pub fn with_placement(mut self, placement: Placement) -> Self {
        self.placement = placement;
        self
    }

    /// 设置悬停延迟时长（毫秒）。
    #[must_use]
    pub fn with_delay_ms(mut self, delay_ms: f32) -> Self {
        self.delay_ms = delay_ms.max(0.0);
        self
    }

    /// 设置最大换行与容器宽度。
    #[must_use]
    pub fn with_max_width(mut self, max_width: f32) -> Self {
        self.max_width = max_width.max(40.0);
        self
    }

    /// 设置气泡与触发器之间的间距。
    #[must_use]
    pub fn with_gap(mut self, gap: f32) -> Self {
        self.gap = gap.max(0.0);
        self
    }

    /// 设置距离窗口视口四边的安全内边距。
    #[must_use]
    pub fn with_viewport_margin(mut self, margin: f32) -> Self {
        self.viewport_margin = margin.max(0.0);
        self
    }

    /// 设置气泡内边距（支持 [`TooltipPadding`]、`Vec2` 对称值或 `[left, top, right, bottom]`）。
    #[must_use]
    pub fn with_padding(mut self, padding: impl Into<TooltipPadding>) -> Self {
        self.padding = padding.into().sanitized();
        self
    }

    /// 显式设置左/上/右/下四边非对称内边距。
    #[must_use]
    pub fn with_asymmetric_padding(mut self, left: f32, top: f32, right: f32, bottom: f32) -> Self {
        self.padding = TooltipPadding::new(left, top, right, bottom).sanitized();
        self
    }

    /// 按给定的内部富内容尺寸 `content_size` 重新计算气泡外框尺寸。
    ///
    /// 宽度会在叠加水平内边距后受 [`Self::max_width`] 约束，高度等于内容高度叠加垂直内边距。
    #[must_use]
    pub fn with_content_size(mut self, content_size: Vec2) -> Self {
        self.size = self.outer_size_for_content(content_size);
        self
    }

    /// 在当前 `padding` 与 `max_width` 约束下，由内容区域尺寸推导气泡外框尺寸。
    #[must_use]
    pub fn outer_size_for_content(&self, content_size: Vec2) -> Vec2 {
        let min_outer_w = self.padding.horizontal();
        let max_outer_w = self.max_width.max(min_outer_w);
        Vec2::new(
            (content_size.x.max(0.0) + self.padding.horizontal()).min(max_outer_w),
            content_size.y.max(0.0) + self.padding.vertical(),
        )
    }

    /// 当前气泡扣除水平内边距后的最大内容宽度。
    #[must_use]
    pub fn max_content_width(&self) -> f32 {
        (self.max_width - self.padding.horizontal()).max(1.0)
    }

    /// 测量自动换行的多行工具提示。
    ///
    /// `char_width` 为调用方文本引擎报告的平均步进，`line_height` 为行框高度。
    /// 生成的气泡宽度绝不会超过 [`Self::max_width`]。
    #[must_use]
    pub fn with_wrapped_text(mut self, text: &str, char_width: f32, line_height: f32) -> Self {
        self.label = text.to_string();
        let lines = wrap_text(text, self.max_width, char_width);
        let widest = lines
            .iter()
            .map(|line| line.chars().count() as f32 * char_width)
            .fold(0.0, f32::max);
        self.size = Vec2::new(widest.min(self.max_width), lines.len() as f32 * line_height);
        self
    }

    /// 按该气泡最大宽度换行后的 `text` 文本行列表。
    #[must_use]
    pub fn wrapped_lines(&self, text: &str, char_width: f32) -> Vec<String> {
        wrap_text(text, self.max_width, char_width)
    }

    /// 计算在窗口内的完整定位结果（包含最终矩形、实际采用的放置方向与箭头尖端坐标）。
    #[must_use]
    pub fn placed(&self) -> PlacedPopup {
        place_tooltip_in_window(
            self.anchor,
            self.size,
            self.viewport,
            self.placement,
            self.gap,
            self.viewport_margin,
        )
    }

    /// 一次求解气泡外框、扣除内边距后的内容矩形、实际方向与箭头尖端（供富内容绘制复用）。
    #[must_use]
    pub fn layout(&self) -> TooltipLayout {
        let placed = self.placed();
        let r = placed.rect;
        let content_rect = Rect::new(
            r.origin.x + self.padding.left,
            r.origin.y + self.padding.top,
            (r.width() - self.padding.horizontal()).max(0.0),
            (r.height() - self.padding.vertical()).max(0.0),
        );
        TooltipLayout {
            outer_rect: r,
            content_rect,
            chosen_placement: placed.chosen_placement,
            arrow_tip: placed.arrow_tip,
        }
    }

    /// 已放置的气泡矩形（始终位于 `viewport` 内部）。
    #[must_use]
    pub fn rect(&self) -> Rect {
        self.placed().rect
    }

    /// 实际选定的放置方向（发生防溢出翻转后可能与 `self.placement` 不同）。
    #[must_use]
    pub fn chosen_placement(&self) -> Placement {
        self.placed().chosen_placement
    }

    /// 气泡朝向锚点的箭头尖端坐标。
    #[must_use]
    pub fn arrow_tip(&self) -> Vec2 {
        self.placed().arrow_tip
    }

    /// 气泡内部扣除 `padding` 后的内容排版矩形。
    #[must_use]
    pub fn content_rect(&self) -> Rect {
        self.layout().content_rect
    }

    /// 发射包含已整形文本字形的工具提示气泡。
    #[must_use]
    pub fn render_with_glyphs(
        &self,
        node: u64,
        anchor_node: u64,
        state: ControlState,
        glyphs: &[GlyphQuad],
    ) -> (WidgetOutput, OverlayEntry) {
        let (mut output, entry) = emit_tooltip(node, anchor_node, self, state);
        crate::primitive::glyphs(
            glyphs,
            Token::TEXT_PRIMARY,
            self.z.saturating_add(1),
            &mut output.primitives,
            &mut output.payloads,
        );
        (output, entry)
    }

    /// 发射工具提示气泡外壳并合并调用方在 `content_rect` 内生成的纯展示富内容（ADR-0030）。
    ///
    /// 闭包接收扣除内边距后的 `content_rect` 与内容层起始 `z`（`self.z + 1`），
    /// 返回的子内容图元与载荷会自动拼接至气泡外壳之后并重定位载荷索引；
    /// 最终输出强制保持 `hit: None`、`sub_hits` 为空与 `focusable: false`，
    /// 严格守住 `OverlayKind::Tooltip` 的鼠标穿透、不抢焦点、纯展示契约。
    #[must_use]
    pub fn render_with_content(
        &self,
        node: u64,
        anchor_node: u64,
        state: ControlState,
        build_content: impl FnOnce(Rect, u16) -> WidgetOutput,
    ) -> (WidgetOutput, OverlayEntry) {
        let layout = self.layout();
        let (mut output, entry) = emit_tooltip(node, anchor_node, self, state);
        let content_z = self.z.saturating_add(1);
        let child = build_content(layout.content_rect, content_z);
        output.append_child_primitives(child);
        // 守住纯展示契约：即使子内容携带交互图元也绝不产出命中区或焦点能力。
        output.hit = None;
        output.sub_hits.clear();
        output.focusable = false;
        (output, entry)
    }

    /// 返回包含可选快捷键的无障碍语义标签。
    #[must_use]
    pub fn a11y_label(&self) -> String {
        let Some(spec) = self.shortcut.as_ref().filter(|s| !s.is_empty()) else {
            return self.label.clone();
        };
        if self.label.is_empty() {
            spec.a11y_label(self.shortcut_dialect)
        } else {
            format!(
                "{} ({})",
                self.label,
                spec.plain_text(self.shortcut_dialect)
            )
        }
    }

    fn expand_size_for_shortcut(&mut self, text_ctx: Option<&mut TextCtx<'_>>) {
        let Some(spec) = self.shortcut.as_ref().filter(|s| !s.is_empty()) else {
            return;
        };
        if self.label.is_empty() {
            return;
        }
        let max_content_w = self.max_content_width();
        let mut text_ctx = text_ctx;
        let hint_probe = ShortcutHintDesc::from_spec(Rect::ZERO, spec.clone())
            .with_dialect(self.shortcut_dialect)
            .with_size(self.shortcut_size)
            .with_variant(self.shortcut_variant)
            .with_available_width(Some(max_content_w))
            .with_overflow_policy(OverflowPolicy::Hide);
        let hint_layout = hint_probe.compute_layout(text_ctx.as_deref_mut());
        let hint_w = hint_layout.bounds.width();
        let hint_h = if hint_layout.is_hidden() {
            0.0
        } else {
            hint_layout.bounds.height()
        };

        let char_w = 7.2;
        let single_w = if let Some(ctx) = text_ctx {
            ctx.measure_line(&self.label, TOOLTIP_FONT_SIZE, 400).x
        } else {
            self.label.chars().count() as f32 * char_w
        };

        let (content_w, content_h) = if hint_layout.is_hidden() {
            let lines = wrap_text(&self.label, max_content_w, char_w);
            let widest = lines
                .iter()
                .map(|l| l.chars().count() as f32 * char_w)
                .fold(40.0_f32, f32::max);
            (
                widest.min(max_content_w),
                lines.len().max(1) as f32 * TOOLTIP_LINE_HEIGHT,
            )
        } else if !self.label.contains('\n')
            && single_w + TOOLTIP_SHORTCUT_GAP + hint_w <= max_content_w
        {
            (
                (single_w + TOOLTIP_SHORTCUT_GAP + hint_w).min(max_content_w),
                TOOLTIP_LINE_HEIGHT.max(hint_h),
            )
        } else {
            let lines = wrap_text(&self.label, max_content_w, char_w);
            let widest = lines
                .iter()
                .map(|l| l.chars().count() as f32 * char_w)
                .fold(40.0_f32, f32::max);
            (
                widest.max(hint_w).min(max_content_w),
                lines.len().max(1) as f32 * TOOLTIP_LINE_HEIGHT + TOOLTIP_SHORTCUT_ROW_GAP + hint_h,
            )
        };

        let min_outer_w = self.padding.horizontal();
        let max_outer_w = self.max_width.max(min_outer_w);
        self.size = Vec2::new(
            self.size
                .x
                .max(content_w + self.padding.horizontal())
                .min(max_outer_w),
            self.size.y.max(content_h + self.padding.vertical()),
        );
    }

    /// 使用 [`TextCtx`] 精确测宽并更新气泡尺寸（保证 `TOOLTIP_MAX_WIDTH` 内文案与快捷键零重叠）。
    #[must_use]
    pub fn measured_with_text_ctx(&self, text_ctx: &mut TextCtx<'_>) -> Self {
        let mut out = self.clone();
        if out.label.is_empty()
            && out
                .shortcut
                .as_ref()
                .is_none_or(ShortcutDisplaySpec::is_empty)
        {
            return out;
        }
        let max_content_w = out.max_content_width();
        let scale = text_ctx.effective_raster_scale();
        let mut style = unbound_text::TextStyle::sized(TOOLTIP_FONT_SIZE * scale);
        style.weight = 400;

        let single_w = if out.label.is_empty() {
            0.0
        } else {
            text_ctx.measure_line(&out.label, TOOLTIP_FONT_SIZE, 400).x
        };

        let Some(spec) = out.shortcut.as_ref().filter(|s| !s.is_empty()) else {
            let wrapped = text_ctx
                .engine
                .wrap(&out.label, &style, max_content_w * scale);
            let line_h = (wrapped.line_height / scale).max(TOOLTIP_LINE_HEIGHT);
            let line_count = wrapped.lines.len().max(1) as f32;
            let content_w = clamp_safe((wrapped.width / scale).ceil(), 16.0, max_content_w);
            let content_h = (wrapped.height / scale).max(line_count * line_h);
            out.size = out.outer_size_for_content(Vec2::new(content_w, content_h));
            return out;
        };

        let hint_probe = ShortcutHintDesc::from_spec(Rect::ZERO, spec.clone())
            .with_dialect(out.shortcut_dialect)
            .with_size(out.shortcut_size)
            .with_variant(out.shortcut_variant)
            .with_available_width(Some(max_content_w))
            .with_overflow_policy(OverflowPolicy::Hide);
        let hint_layout = hint_probe.compute_layout(Some(text_ctx));
        let hint_w = hint_layout.bounds.width();
        let hint_h = if hint_layout.is_hidden() {
            0.0
        } else {
            hint_layout.bounds.height()
        };

        let content_size = if out.label.is_empty() {
            Vec2::new(hint_w.max(16.0), hint_h.max(TOOLTIP_LINE_HEIGHT))
        } else if hint_layout.is_hidden() {
            let wrapped = text_ctx
                .engine
                .wrap(&out.label, &style, max_content_w * scale);
            let line_h = (wrapped.line_height / scale).max(TOOLTIP_LINE_HEIGHT);
            let line_count = wrapped.lines.len().max(1) as f32;
            Vec2::new(
                clamp_safe((wrapped.width / scale).ceil(), 16.0, max_content_w),
                (wrapped.height / scale).max(line_count * line_h),
            )
        } else if !out.label.contains('\n')
            && single_w.ceil() + TOOLTIP_SHORTCUT_GAP + hint_w <= max_content_w
        {
            Vec2::new(
                clamp_safe(single_w.ceil() + TOOLTIP_SHORTCUT_GAP + hint_w, 16.0, max_content_w),
                TOOLTIP_LINE_HEIGHT.max(hint_h),
            )
        } else {
            let wrapped = text_ctx
                .engine
                .wrap(&out.label, &style, max_content_w * scale);
            let line_h = (wrapped.line_height / scale).max(TOOLTIP_LINE_HEIGHT);
            let line_count = wrapped.lines.len().max(1) as f32;
            let text_w = (wrapped.width / scale).ceil().min(max_content_w);
            let text_h = (wrapped.height / scale).max(line_count * line_h);
            Vec2::new(
                clamp_safe(text_w.max(hint_w), 16.0, max_content_w),
                text_h + TOOLTIP_SHORTCUT_ROW_GAP + hint_h,
            )
        };
        out.size = out.outer_size_for_content(content_size);
        out
    }

    /// 使用外部单行测宽回调精确测宽并更新气泡尺寸（供 `Canvas` 等无 `TextCtx` 调用方使用）。
    #[must_use]
    pub fn measured_with_shaper<M: FnMut(&str, f32) -> Vec2>(&self, mut measure_line: M) -> Self {
        let mut out = self.clone();
        let max_content_w = out.max_content_width();
        let single_w = if out.label.is_empty() {
            0.0
        } else {
            measure_line(&out.label, TOOLTIP_FONT_SIZE).x
        };
        let Some(spec) = out.shortcut.as_ref().filter(|s| !s.is_empty()) else {
            let lines = wrap_text(&out.label, max_content_w, 7.2);
            let widest = lines
                .iter()
                .map(|l| measure_line(l, TOOLTIP_FONT_SIZE).x)
                .fold(16.0_f32, f32::max)
                .min(max_content_w);
            let text_h = lines.len().max(1) as f32 * TOOLTIP_LINE_HEIGHT;
            out.size = out.outer_size_for_content(Vec2::new(widest, text_h));
            return out;
        };

        let hint_probe = ShortcutHintDesc::from_spec(Rect::ZERO, spec.clone())
            .with_dialect(out.shortcut_dialect)
            .with_size(out.shortcut_size)
            .with_variant(out.shortcut_variant)
            .with_available_width(Some(max_content_w))
            .with_overflow_policy(OverflowPolicy::Hide);
        let hint_layout = hint_probe.compute_layout(None);
        let hint_w = hint_layout.bounds.width();
        let hint_h = if hint_layout.is_hidden() {
            0.0
        } else {
            hint_layout.bounds.height()
        };

        let content_size = if out.label.is_empty() {
            Vec2::new(hint_w.max(16.0), hint_h.max(TOOLTIP_LINE_HEIGHT))
        } else if hint_layout.is_hidden() {
            let lines = wrap_text(&out.label, max_content_w, 7.2);
            let widest = lines
                .iter()
                .map(|l| measure_line(l, TOOLTIP_FONT_SIZE).x)
                .fold(16.0_f32, f32::max)
                .min(max_content_w);
            Vec2::new(widest, lines.len().max(1) as f32 * TOOLTIP_LINE_HEIGHT)
        } else if !out.label.contains('\n')
            && single_w.ceil() + TOOLTIP_SHORTCUT_GAP + hint_w <= max_content_w
        {
            Vec2::new(
                clamp_safe(single_w.ceil() + TOOLTIP_SHORTCUT_GAP + hint_w, 16.0, max_content_w),
                TOOLTIP_LINE_HEIGHT.max(hint_h),
            )
        } else {
            let lines = wrap_text(&out.label, max_content_w, 7.2);
            let widest = lines
                .iter()
                .map(|l| measure_line(l, TOOLTIP_FONT_SIZE).x)
                .fold(16.0_f32, f32::max)
                .min(max_content_w);
            let text_h = lines.len().max(1) as f32 * TOOLTIP_LINE_HEIGHT;
            Vec2::new(
                clamp_safe(widest.max(hint_w), 16.0, max_content_w),
                text_h + TOOLTIP_SHORTCUT_ROW_GAP + hint_h,
            )
        };
        out.size = out.outer_size_for_content(content_size);
        out
    }

    /// 计算当前气泡内部正文与一等快捷键的零重叠排版布局（无快捷键或空规格时返回 `None`）。
    #[must_use]
    pub fn shortcut_layout(
        &self,
        mut text_ctx: Option<&mut TextCtx<'_>>,
    ) -> Option<TooltipShortcutLayout> {
        let spec = self.shortcut.as_ref().filter(|s| !s.is_empty())?;
        let content_rect = self.content_rect();
        let content_z = self.z.saturating_add(1);
        let probe = ShortcutHintDesc::from_spec(Rect::ZERO, spec.clone())
            .with_dialect(self.shortcut_dialect)
            .with_size(self.shortcut_size)
            .with_variant(self.shortcut_variant)
            .with_available_width(Some(content_rect.width().max(0.0)))
            .with_overflow_policy(OverflowPolicy::Hide)
            .with_z(content_z);
        let probe_layout = probe.compute_layout(text_ctx.as_deref_mut());
        let hint_w = probe_layout.bounds.width();
        let hint_h = probe_layout.bounds.height();

        let text_w = if self.label.is_empty() {
            0.0
        } else if let Some(ctx) = text_ctx.as_deref_mut() {
            ctx.measure_line(&self.label, TOOLTIP_FONT_SIZE, 400).x
        } else {
            self.label.chars().count() as f32 * 7.2
        };

        let same_row = !self.label.contains('\n')
            && (self.label.is_empty()
                || (!probe_layout.is_hidden()
                    && text_w + TOOLTIP_SHORTCUT_GAP + hint_w <= content_rect.width() + 0.5));

        if same_row {
            let hint_x = (content_rect.max().x - hint_w).max(content_rect.origin.x);
            let hint_y = content_rect.origin.y + (content_rect.height() - hint_h) * 0.5;
            let text_w_avail = if self.label.is_empty() {
                0.0
            } else {
                (hint_x - content_rect.origin.x - TOOLTIP_SHORTCUT_GAP).max(0.0)
            };
            let text_rect = Rect::new(
                content_rect.origin.x,
                content_rect.origin.y,
                text_w_avail,
                content_rect.height(),
            );
            let hint = ShortcutHintDesc::from_spec(
                Rect::new(hint_x, hint_y, hint_w, hint_h),
                spec.clone(),
            )
            .with_dialect(self.shortcut_dialect)
            .with_size(self.shortcut_size)
            .with_variant(self.shortcut_variant)
            .with_available_width(Some((content_rect.max().x - hint_x).max(0.0)))
            .with_overflow_policy(OverflowPolicy::Hide)
            .with_z(content_z);
            let hint_layout = hint.compute_layout(text_ctx);
            Some(TooltipShortcutLayout {
                text_rect,
                hint,
                hint_layout,
                stacked_below: false,
            })
        } else {
            let reserve_h = if probe_layout.is_hidden() {
                0.0
            } else {
                hint_h + TOOLTIP_SHORTCUT_ROW_GAP
            };
            let text_h = (content_rect.height() - reserve_h).max(TOOLTIP_LINE_HEIGHT);
            let text_rect = Rect::new(
                content_rect.origin.x,
                content_rect.origin.y,
                content_rect.width(),
                text_h.min(content_rect.height()),
            );
            let hint_y = content_rect.origin.y + text_rect.height() + TOOLTIP_SHORTCUT_ROW_GAP;
            let hint = ShortcutHintDesc::from_spec(
                Rect::new(content_rect.origin.x, hint_y, content_rect.width(), hint_h),
                spec.clone(),
            )
            .with_dialect(self.shortcut_dialect)
            .with_size(self.shortcut_size)
            .with_variant(self.shortcut_variant)
            .with_available_width(Some(content_rect.width().max(0.0)))
            .with_overflow_policy(OverflowPolicy::Hide)
            .with_z(content_z);
            let hint_layout = hint.compute_layout(text_ctx);
            Some(TooltipShortcutLayout {
                text_rect,
                hint,
                hint_layout,
                stacked_below: true,
            })
        }
    }

    /// 使用 [`TextCtx`] 完整发射包含正文与一等快捷键的工具提示（严格保持鼠标穿透与不可聚焦）。
    #[must_use]
    pub fn render_with_text_ctx(
        &self,
        node: u64,
        anchor_node: u64,
        state: ControlState,
        text_ctx: &mut TextCtx<'_>,
    ) -> (WidgetOutput, OverlayEntry) {
        let measured = self.measured_with_text_ctx(text_ctx);
        let (mut output, entry) = emit_tooltip_shell_only(node, anchor_node, &measured, state);
        let content_z = measured.z.saturating_add(1);
        let shortcut_layout = measured.shortcut_layout(Some(text_ctx));
        let text_rect = shortcut_layout
            .as_ref()
            .map_or_else(|| measured.content_rect(), |sc| sc.text_rect);

        if !measured.label.is_empty() && text_rect.width() > 0.0 {
            let inline_single_line = shortcut_layout.as_ref().is_some_and(|sc| !sc.stacked_below)
                && !measured.label.contains('\n');
            let scale = text_ctx.effective_raster_scale();
            let mut style = unbound_text::TextStyle::sized(TOOLTIP_FONT_SIZE * scale);
            style.weight = 400;
            let wrapped = text_ctx.engine.wrap(
                &measured.label,
                &style,
                (text_rect.width().max(1.0) + 0.5) * scale,
            );
            let line_h = (wrapped.line_height / scale).max(TOOLTIP_LINE_HEIGHT);
            let mut text_quads = Vec::new();
            if inline_single_line || wrapped.lines.len() <= 1 {
                text_quads.extend(text_ctx.shape_line(
                    &measured.label,
                    text_rect,
                    TOOLTIP_FONT_SIZE,
                    400,
                    AlignX::Left,
                    AlignY::Middle,
                ));
            } else {
                for (idx, line) in wrapped.lines.iter().enumerate() {
                    let start = (line.start as usize).min(measured.label.len());
                    let end = (line.end as usize).min(measured.label.len()).max(start);
                    let Some(slice) = measured.label.get(start..end) else {
                        continue;
                    };
                    let trimmed = slice.trim_end_matches(['\n', '\r']);
                    if trimmed.is_empty() {
                        continue;
                    }
                    let line_r = Rect::new(
                        text_rect.origin.x,
                        text_rect.origin.y + idx as f32 * line_h,
                        text_rect.width(),
                        line_h,
                    );
                    text_quads.extend(text_ctx.shape_line(
                        trimmed,
                        line_r,
                        TOOLTIP_FONT_SIZE,
                        400,
                        AlignX::Left,
                        AlignY::Middle,
                    ));
                }
            }
            emit_glyphs(
                &text_quads,
                Token::TEXT_PRIMARY,
                content_z,
                &mut output.primitives,
                &mut output.payloads,
            );
        }

        if let Some(sc) = shortcut_layout {
            let hint_out = emit_shortcut_hint(node, &sc.hint, state, Some(text_ctx));
            output.append_child_primitives(hint_out);
        }

        output.hit = None;
        output.sub_hits.clear();
        output.focusable = false;
        (output, entry)
    }

    /// 使用外部测宽与字形塑形回调完整发射包含正文与一等快捷键的工具提示（供 `Canvas` 使用）。
    #[must_use]
    pub fn render_with_shaper<M, S>(
        &self,
        node: u64,
        anchor_node: u64,
        state: ControlState,
        mut measure_line: M,
        mut shape: S,
    ) -> (WidgetOutput, OverlayEntry)
    where
        M: FnMut(&str, f32) -> Vec2,
        S: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>,
    {
        let measured = self.measured_with_shaper(&mut measure_line);
        let (mut output, entry) = emit_tooltip_shell_only(node, anchor_node, &measured, state);
        let content_z = measured.z.saturating_add(1);
        let shortcut_layout = measured.shortcut_layout(None);
        let text_rect = shortcut_layout
            .as_ref()
            .map_or_else(|| measured.content_rect(), |sc| sc.text_rect);

        if !measured.label.is_empty() && text_rect.width() > 0.0 {
            let lines = wrap_text(&measured.label, text_rect.width().max(1.0), 7.2);
            let mut text_quads = Vec::new();
            if lines.len() <= 1 {
                let y = text_rect.origin.y + (text_rect.height() - TOOLTIP_FONT_SIZE) * 0.5;
                text_quads.extend(shape(
                    &measured.label,
                    Vec2::new(text_rect.origin.x, y),
                    TOOLTIP_FONT_SIZE,
                ));
            } else {
                for (idx, line) in lines.iter().enumerate() {
                    let y = text_rect.origin.y
                        + idx as f32 * TOOLTIP_LINE_HEIGHT
                        + (TOOLTIP_LINE_HEIGHT - TOOLTIP_FONT_SIZE) * 0.5;
                    text_quads.extend(shape(
                        line,
                        Vec2::new(text_rect.origin.x, y),
                        TOOLTIP_FONT_SIZE,
                    ));
                }
            }
            emit_glyphs(
                &text_quads,
                Token::TEXT_PRIMARY,
                content_z,
                &mut output.primitives,
                &mut output.payloads,
            );
        }

        if let Some(sc) = shortcut_layout {
            let hint_out = emit_shortcut_hint_with_shaper(node, &sc.hint, state, &mut shape);
            output.append_child_primitives(hint_out);
        }

        output.hit = None;
        output.sub_hits.clear();
        output.focusable = false;
        (output, entry)
    }
}

/// 单个工具提示的延迟状态。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TooltipState {
    hovered_ms: f32,
    visible: bool,
    hovered_anchor: Option<u64>,
    now_ms: f32,
    deadline: Option<TooltipDelay>,
    /// 悬停预热窗口时长（毫秒）；大于 0 时支持相邻触发器连续浏览免延迟（ADR-0035）。
    warmup_ms: f32,
    /// 最近一次已显示工具提示关闭的时钟值（毫秒）。
    last_hidden_ms: Option<f32>,
}

impl TooltipState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 启用悬停预热窗口（ADR-0035）：上一个工具提示关闭后 `warmup_ms` 毫秒内
    /// 移至相邻触发器时跳过常规延迟立即显示。
    #[must_use]
    pub fn with_warmup_ms(mut self, warmup_ms: f32) -> Self {
        self.warmup_ms = warmup_ms.max(0.0);
        self
    }

    /// 气泡当前是否处于显示状态。
    #[must_use]
    pub const fn visible(&self) -> bool {
        self.visible
    }

    /// 指针已停留的时长（毫秒）。
    #[must_use]
    pub const fn hovered_ms(&self) -> f32 {
        self.hovered_ms
    }

    /// 当前追踪的悬停锚点节点。
    #[must_use]
    pub const fn hovered_anchor(&self) -> Option<u64> {
        self.hovered_anchor
    }

    /// 若指针正停留在触发器上，返回已注册的截止时间。
    #[must_use]
    pub const fn delay(&self) -> Option<TooltipDelay> {
        self.deadline
    }

    /// 若气泡正处于等待延迟状态，返回距离显示的剩余毫秒数。
    #[must_use]
    pub fn remaining_delay_ms(&self) -> Option<f32> {
        if self.visible {
            return None;
        }
        self.deadline.map(|d| d.remaining(self.now_ms))
    }

    /// 判断 `now_ms` 时刻是否处于悬停预热窗口内。
    fn in_warmup(&self, now_ms: f32) -> bool {
        if self.warmup_ms <= 0.0 {
            return false;
        }
        if self.visible {
            return true;
        }
        self.last_hidden_ms
            .is_some_and(|hidden_at| now_ms >= hidden_at && (now_ms - hidden_at) <= self.warmup_ms)
    }

    /// 在调用方时钟下为 `hovered` 注册悬停延迟。
    ///
    /// 这是定时器队列风格的入口：仅当悬停节点变化时才创建新截止时间，
    /// 因此每帧调用也不会重置计时器。调用方随后使用帧时钟调用 [`Self::poll`]。
    pub fn schedule(&mut self, desc: &TooltipDesc, hovered: Option<u64>, now_ms: f32) {
        self.now_ms = now_ms;
        match hovered {
            Some(node) => {
                if self.hovered_anchor != Some(node) {
                    let warm = self.in_warmup(now_ms);
                    if self.visible {
                        self.last_hidden_ms = Some(now_ms);
                    }
                    self.hovered_anchor = Some(node);
                    self.hovered_ms = 0.0;
                    let delay = if warm { 0.0 } else { desc.delay_ms };
                    self.visible = delay <= 0.0;
                    self.deadline = Some(TooltipDelay::start(now_ms, delay));
                }
            }
            None => {
                if self.visible {
                    self.last_hidden_ms = Some(now_ms);
                }
                self.hovered_anchor = None;
                self.hovered_ms = 0.0;
                self.deadline = None;
                self.visible = false;
            }
        }
    }

    /// 推进时钟并返回可见性是否发生变化。
    ///
    /// 这是 [`Self::schedule`] 的轮询半边：注册截止时间是 `TimerQueue` 风格操作，
    /// 而每帧读取一次时钟仅是一次廉价的数值比较。
    pub fn poll(&mut self, now_ms: f32) -> bool {
        self.now_ms = now_ms;
        let was = self.visible;
        if let Some(deadline) = self.deadline {
            self.hovered_ms = (now_ms - deadline.started_ms).max(0.0);
            self.visible = deadline.is_due(now_ms);
        } else {
            self.hovered_ms = 0.0;
            self.visible = false;
        }
        self.visible != was
    }

    /// 按帧增量推进延迟。
    ///
    /// 为仅有增量而非帧时钟的调用方保留；内部驱动与定时器队列风格 API 相同的截止时间。
    ///
    /// `hovered` 为指针下的节点（未悬停任何节点时为 `None`）。移动到不同节点会重启计时器，
    /// 从而防止扫过一排按钮时每个按钮都弹出气泡；启用悬停预热窗口且刚关闭/切换时立即显示。
    /// 返回可见性是否发生变化。
    pub fn update(&mut self, desc: &TooltipDesc, hovered: Option<u64>, dt_ms: f32) -> bool {
        let dt = dt_ms.max(0.0);
        let now = self.now_ms + dt;
        let was = self.visible;
        match hovered {
            Some(node) if self.hovered_anchor == Some(node) => {}
            Some(node) => {
                let warm = self.in_warmup(now);
                if self.visible {
                    self.last_hidden_ms = Some(now);
                }
                self.hovered_anchor = Some(node);
                self.hovered_ms = 0.0;
                let delay = if warm { 0.0 } else { desc.delay_ms };
                // 指针在本次 tick 前已停留了 `dt`，因此截止时间从过去一个增量处开始。
                self.deadline = Some(TooltipDelay::start(now - dt, delay));
            }
            None => {
                if self.visible {
                    self.last_hidden_ms = Some(now);
                }
                self.hovered_anchor = None;
                self.hovered_ms = 0.0;
                self.deadline = None;
                self.visible = false;
                self.now_ms = now;
                return self.visible != was;
            }
        }
        self.poll(now)
    }

    /// 立即隐藏气泡（例如发生按下、滚轮或按键事件时）。
    pub fn hide(&mut self) {
        if self.visible {
            self.last_hidden_ms = Some(self.now_ms);
        }
        self.visible = false;
        self.hovered_ms = 0.0;
        self.deadline = None;
    }
}

/// 绑定了节点标识的工具提示描述符。
#[derive(Clone, Debug)]
pub struct TooltipWidget {
    /// 气泡节点。
    pub node: u64,
    /// 触发器节点。
    pub anchor_node: u64,
    /// 描述符。
    pub desc: TooltipDesc,
}

impl WidgetDesc for TooltipWidget {
    fn rect(&self) -> Rect {
        self.desc.rect()
    }

    fn key(&self) -> u64 {
        self.node
    }

    fn emit(&self, state: ControlState, glyphs: &mut [unbound_text::GlyphQuad]) -> WidgetOutput {
        self.desc
            .render_with_glyphs(self.node, self.anchor_node, state, glyphs)
            .0
    }
}

fn emit_tooltip_shell_only(
    node: u64,
    anchor_node: u64,
    desc: &TooltipDesc,
    state: ControlState,
) -> (WidgetOutput, OverlayEntry) {
    let rect = desc.rect();
    // 气泡底板、1px 微描边与轻量阴影统一经由 `SurfaceChrome::overlay` 解析。
    let chrome = SurfaceChrome::overlay(rect, desc.z)
        .with_node(node)
        .with_radius(desc.radius)
        .with_elevation(OverlayElevationTier::Tooltip)
        .with_border_width(TOOLTIP_BORDER_WIDTH);

    let a11y = unbound_a11y::A11yNode::new(Role::Tooltip, desc.a11y_label(), rect)
        .disabled(state.disabled);

    (
        WidgetOutput {
            primitives: Vec::new(),
            payloads: Vec::new(),
            // 鼠标穿透：工具提示绝不能窃取维持其打开状态的悬停事件。
            hit: None,
            a11y: Some(a11y),
            focusable: false,
            ..Default::default()
        }
        .with_surface(chrome),
        OverlayEntry::tooltip(node, anchor_node, rect),
    )
}

/// 输出工具提示气泡外壳及可选一等快捷键提示。输出结果永不包含命中区域且不可聚焦。
#[must_use]
pub fn emit_tooltip(
    node: u64,
    anchor_node: u64,
    desc: &TooltipDesc,
    state: ControlState,
) -> (WidgetOutput, OverlayEntry) {
    let (mut output, entry) = emit_tooltip_shell_only(node, anchor_node, desc, state);
    if let Some(sc) = desc.shortcut_layout(None) {
        let hint_out = emit_shortcut_hint(node, &sc.hint, state, None);
        output.append_child_primitives(hint_out);
        output.hit = None;
        output.sub_hits.clear();
        output.focusable = false;
    }
    (output, entry)
}

/// 将工具提示封装为标准 [`OverlaySurface`]（`OverlayKind::Tooltip` / `ZBand::TopMost`），
/// 携带 `SurfaceChrome::overlay` 且严格保持零命中区与不可聚焦。
#[must_use]
pub fn emit_tooltip_overlay(
    node: u64,
    anchor_node: u64,
    desc: &TooltipDesc,
    state: ControlState,
) -> (WidgetOutput, OverlayEntry) {
    let mut local_desc = desc.clone();
    local_desc.z = 0;
    let (mut inner, entry) = emit_tooltip(node, anchor_node, &local_desc, state);
    let chrome = inner.surfaces.pop();
    let a11y = inner.a11y.take();
    let mut overlay = OverlaySurface::tooltip(node, entry.bounds);
    if let Some(chrome) = chrome {
        overlay = overlay.with_surface_chrome(chrome.with_node(node));
    }
    if let Some(a11y) = a11y {
        overlay.a11y.push((node, a11y));
    }
    overlay.append_child_primitives(inner);
    let mut out = WidgetOutput::default();
    out.overlays.push(overlay);
    (out, entry)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::OverlayKind;
    use unbound_input::HitRegion;

    fn desc() -> TooltipDesc {
        TooltipDesc::new(
            Rect::new(100.0, 100.0, 80.0, 32.0),
            Rect::new(0.0, 0.0, 1280.0, 720.0),
            Vec2::new(120.0, 28.0),
        )
    }

    #[test]
    fn the_bubble_waits_for_the_delay() {
        let desc = desc();
        let mut state = TooltipState::new();
        assert!(!state.visible());
        assert!(!state.update(&desc, Some(7), 399.0));
        assert!(!state.visible());
        assert!(state.update(&desc, Some(7), 2.0));
        assert!(state.visible());
    }

    #[test]
    fn moving_to_another_trigger_restarts_the_timer() {
        let desc = desc();
        let mut state = TooltipState::new();
        state.update(&desc, Some(7), 399.0);
        assert!(!state.update(&desc, Some(8), 16.0));
        assert!(!state.visible());
        assert_eq!(state.hovered_ms(), 16.0);
    }

    #[test]
    fn leaving_the_trigger_hides_it_immediately() {
        let desc = desc();
        let mut state = TooltipState::new();
        state.update(&desc, Some(7), 500.0);
        assert!(state.visible());
        assert!(state.update(&desc, None, 16.0));
        assert!(!state.visible());
        assert_eq!(state.hovered_ms(), 0.0);
    }

    #[test]
    fn a_tooltip_never_receives_pointer_events() {
        let desc = desc();
        let (output, entry) = emit_tooltip(3, 2, &desc, ControlState::default());
        assert!(output.hit.is_none());
        assert!(!output.focusable);
        assert_eq!(entry.kind, OverlayKind::Tooltip);
        assert!(desc.viewport.contains_rect(&entry.bounds));
        assert!(output.primitives.is_empty());
        assert_eq!(output.surfaces.len(), 1);
    }

    #[test]
    fn win11_fluent_default_tokens_radius_shadow_and_asymmetric_padding() {
        use crate::surface_chrome::{SurfaceContext, SurfaceRole, SurfaceStyle};
        use crate::SceneCollector;
        use unbound_theme::ThemeKind;

        let d = desc();
        assert_eq!(d.radius, 4.0);
        assert_eq!(d.max_width, 320.0);
        assert_eq!(d.padding, TooltipPadding::new(9.0, 6.0, 9.0, 8.0));
        assert_eq!(d.padding.horizontal(), 18.0);
        assert_eq!(d.padding.vertical(), 14.0);

        let (output, entry) = emit_tooltip(10, 1, &d, ControlState::default());
        assert_eq!(entry.kind, OverlayKind::Tooltip);
        assert!(output.primitives.is_empty());
        assert_eq!(output.surfaces.len(), 1);

        let chrome = output.surfaces[0];
        assert_eq!(chrome.role, SurfaceRole::Overlay);
        assert_eq!(chrome.corner_radii, [TOOLTIP_RADIUS; 4]);
        assert_eq!(chrome.elevation_shadow, TOOLTIP_SHADOW);
        assert_eq!(chrome.border_width_override, Some(TOOLTIP_BORDER_WIDTH));
        assert!(chrome.fill_override.is_none());

        // 通过 SceneCollector 校验四种 SurfaceStyle 与高对比/关闭透明降级的一致响应。
        let mut acrylic = SceneCollector::default();
        acrylic.set_surface_context(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: true,
            supports_backdrop: true,
            ..SurfaceContext::default()
        });
        acrylic.push(10, emit_tooltip(10, 1, &d, ControlState::default()).0);
        assert_eq!(acrylic.backdrops.len(), 1);
        assert!(acrylic.primitives[0].opacity() < 1.0);
        assert_eq!(acrylic.primitives[0].border_width(), TOOLTIP_BORDER_WIDTH);

        let mut translucent = SceneCollector::default();
        translucent.set_surface_context(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Translucent,
            system_transparency_enabled: true,
            ..SurfaceContext::default()
        });
        translucent.push(10, emit_tooltip(10, 1, &d, ControlState::default()).0);
        assert!(translucent.backdrops.is_empty());
        assert!(translucent.primitives[0].opacity() < 1.0);

        let mut solid = SceneCollector::default();
        solid.set_surface_context(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Solid,
            system_transparency_enabled: true,
            ..SurfaceContext::default()
        });
        solid.push(10, emit_tooltip(10, 1, &d, ControlState::default()).0);
        assert!(solid.backdrops.is_empty());
        assert_eq!(solid.primitives[0].opacity(), 1.0);
        assert_ne!(solid.primitives[0].shadow_blur, 0);

        let mut flat = SceneCollector::default();
        flat.set_surface_context(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Flat,
            system_transparency_enabled: true,
            ..SurfaceContext::default()
        });
        flat.push(10, emit_tooltip(10, 1, &d, ControlState::default()).0);
        assert!(flat.backdrops.is_empty());
        assert_eq!(flat.primitives[0].opacity(), 1.0);
        assert_eq!(flat.primitives[0].shadow_blur, 0);

        for ctx in [
            SurfaceContext {
                theme: ThemeKind::HighContrast,
                style: SurfaceStyle::Acrylic,
                system_transparency_enabled: true,
                ..SurfaceContext::default()
            },
            SurfaceContext {
                theme: ThemeKind::Dark,
                style: SurfaceStyle::Acrylic,
                system_transparency_enabled: false,
                ..SurfaceContext::default()
            },
        ] {
            let mut degraded = SceneCollector::default();
            degraded.set_surface_context(ctx);
            degraded.push(10, emit_tooltip(10, 1, &d, ControlState::default()).0);
            assert!(degraded.backdrops.is_empty());
            assert_eq!(degraded.primitives[0].opacity(), 1.0);
        }

        // 标准 OverlaySurface 封装通道验证。
        let (ov_out, ov_entry) = emit_tooltip_overlay(10, 1, &d, ControlState::default());
        assert_eq!(ov_entry.kind, OverlayKind::Tooltip);
        assert_eq!(ov_out.overlays.len(), 1);
        assert_eq!(ov_out.overlays[0].kind, OverlayKind::Tooltip);
        assert!(ov_out.overlays[0].surface_chrome.is_some());
        assert!(ov_out.overlays[0].hits.is_empty());
    }

    #[test]
    fn rich_tooltip_layout_applies_asymmetric_padding_and_strips_child_hits() {
        let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
        let anchor = Rect::new(300.0, 200.0, 80.0, 32.0);
        let content_size = Vec2::new(180.0, 44.0);
        let d = TooltipDesc::rich(anchor, viewport, content_size).with_label("Shortcut hint");

        assert_eq!(d.size, Vec2::new(180.0 + 18.0, 44.0 + 14.0));
        let layout = d.layout();
        assert_eq!(
            layout.content_rect.origin.x,
            layout.outer_rect.origin.x + 9.0
        );
        assert_eq!(
            layout.content_rect.origin.y,
            layout.outer_rect.origin.y + 6.0
        );
        assert_eq!(layout.content_rect.width(), 180.0);
        assert_eq!(layout.content_rect.height(), 44.0);

        let (output, entry) =
            d.render_with_content(42, 7, ControlState::default(), |content_r, z| {
                let mut child = WidgetOutput::default();
                child
                    .primitives
                    .push(crate::primitive::surface(content_r, 2.0, Token::CARD_BG, z));
                // 故意塞入命中区与可聚焦标记，验证纯展示契约会将其剥离。
                child.hit = Some(HitRegion::ui(99, u32::from(z), content_r));
                child
                    .sub_hits
                    .push(HitRegion::ui(100, u32::from(z), content_r));
                child.focusable = true;
                child
            });
        assert_eq!(entry.kind, OverlayKind::Tooltip);
        assert_eq!(output.surfaces.len(), 1, "1 SurfaceChrome::overlay shell");
        assert_eq!(
            output.primitives.len(),
            1,
            "1 rich child primitive"
        );
        assert!(output.hit.is_none());
        assert!(output.sub_hits.is_empty());
        assert!(!output.focusable);
    }

    #[test]
    fn the_bubble_flips_above_a_trigger_near_the_top() {
        let mut desc = desc();
        desc.anchor = Rect::new(100.0, 0.0, 80.0, 30.0);
        desc.placement = Placement::TopStart;
        let rect = desc.rect();
        assert!(rect.origin.y >= desc.viewport.origin.y);
        assert!(desc.viewport.contains_rect(&rect));
        assert_eq!(desc.chosen_placement(), Placement::BottomStart);
    }

    #[test]
    fn labeled_tooltip_never_overflows_any_window_corner() {
        let viewport = Rect::new(0.0, 0.0, 640.0, 480.0);
        let corners = [
            Rect::new(2.0, 2.0, 72.0, 28.0),
            Rect::new(566.0, 2.0, 72.0, 28.0),
            Rect::new(2.0, 450.0, 72.0, 28.0),
            Rect::new(566.0, 450.0, 72.0, 28.0),
        ];
        for anchor in corners {
            for placement in [
                Placement::Top,
                Placement::Bottom,
                Placement::Left,
                Placement::Right,
            ] {
                let t = TooltipDesc::labeled(anchor, viewport, "Auto-adjusted in-window tooltip")
                    .with_placement(placement);
                let r = t.rect();
                assert!(
                    viewport.contains_rect(&r),
                    "tooltip {r:?} overflowed viewport {viewport:?} at anchor {anchor:?}"
                );
            }
        }
    }

    #[test]
    fn warmup_window_skips_delay_for_adjacent_trigger_and_expires() {
        let desc = desc();
        let mut state = TooltipState::new().with_warmup_ms(TOOLTIP_WARMUP_MS);
        // 首次悬停需等待完整 400ms。
        assert!(!state.update(&desc, Some(7), 200.0));
        assert!(!state.visible());
        assert_eq!(state.remaining_delay_ms(), Some(200.0));
        assert!(state.update(&desc, Some(7), 200.0));
        assert!(state.visible());
        assert_eq!(state.remaining_delay_ms(), None);

        // 离开触发器后 150ms 内移至相邻触发器：命中 300ms 预热窗口，立即显示。
        assert!(state.update(&desc, None, 16.0));
        assert!(!state.visible());
        assert!(state.update(&desc, Some(8), 150.0));
        assert!(state.visible());

        // 离开触发器并超过 300ms 后移至新触发器：预热窗口失效，恢复 400ms 延迟。
        assert!(state.update(&desc, None, 16.0));
        assert!(!state.visible());
        assert!(!state.update(&desc, None, 350.0));
        assert!(!state.update(&desc, Some(9), 16.0));
        assert!(!state.visible());
        assert!(state.update(&desc, Some(9), 390.0));
        assert!(state.visible());
    }

    #[test]
    fn shortcut_slot_reserves_non_overlapping_space_and_keeps_passthrough() {
        let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
        let anchor = Rect::new(100.0, 100.0, 40.0, 32.0);
        let d = TooltipDesc::labeled(anchor, viewport, "Command Palette")
            .with_shortcut_dialect(KeyDisplayDialect::Windows)
            .with_shortcut_str("Ctrl+Shift+P");

        assert_eq!(d.shortcut_variant, KbdVariant::Outline);
        assert_eq!(d.shortcut_size, KbdSize::Xs);
        assert!(d.size.x <= TOOLTIP_MAX_WIDTH);

        let sc = d.shortcut_layout(None).expect("shortcut layout present");
        assert!(!sc.stacked_below);
        assert!(sc.text_rect.max().x <= sc.hint_layout.bounds.origin.x + 0.5);

        let (output, entry) = emit_tooltip(50, 1, &d, ControlState::default());
        assert_eq!(entry.kind, OverlayKind::Tooltip);
        assert!(output.hit.is_none());
        assert!(output.sub_hits.is_empty());
        assert!(!output.focusable);
        assert_eq!(output.surfaces.len(), 1);
        assert!(!output.primitives.is_empty());
        let a11y_name = output.a11y.expect("a11y").label;
        assert!(a11y_name.contains("Command Palette"));
        assert!(a11y_name.contains("Ctrl+Shift+P"));
    }

    #[test]
    fn long_label_with_shortcut_stacks_below_within_max_width() {
        let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
        let anchor = Rect::new(100.0, 100.0, 40.0, 32.0);
        let long_text = "Toggle high-precision pixel grid snapping across all canvas layers";
        let d = TooltipDesc::labeled(anchor, viewport, long_text)
            .with_shortcut_dialect(KeyDisplayDialect::Windows)
            .with_shortcut_str("Ctrl+Alt+Shift+G");

        assert!(d.size.x <= TOOLTIP_MAX_WIDTH);
        let sc = d.shortcut_layout(None).expect("shortcut layout present");
        assert!(sc.stacked_below);
        assert!(sc.text_rect.max().y <= sc.hint_layout.bounds.origin.y + 0.5);
    }

    #[test]
    fn unbound_or_empty_shortcut_degrades_to_plain_tooltip() {
        let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
        let anchor = Rect::new(100.0, 100.0, 40.0, 32.0);
        let plain = TooltipDesc::labeled(anchor, viewport, "Save");
        let degraded = TooltipDesc::labeled(anchor, viewport, "Save").with_shortcut_opt(None);
        assert_eq!(plain.size, degraded.size);
        assert!(degraded.shortcut_layout(None).is_none());
        let (out, _) = emit_tooltip(51, 1, &degraded, ControlState::default());
        assert_eq!(out.surfaces.len(), 1);
        assert!(out.primitives.is_empty());
    }
}
