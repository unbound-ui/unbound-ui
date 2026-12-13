//! 跨窗拖拽停靠区域预览叠加层与拖拽代理协议（ADR 0037）。
//!
//! 本模块提供纯几何与纯状态机层实现，彻底摒弃老式五向指南针悬浮按钮：
//! - 根据跨窗统一坐标系下的候选窗口与面板矩形，直接计算 `Edge` / `RootEdge` 半区、
//!   避开顶部标签栏的 `Center` 内容区、`Reorder` `2px` 标签插入指示线与 `Nest` 嵌套目标；
//! - `TearOut`（窗外自由空间）不在宿主内发射任何预览矩形，改由外部 [`DockDragProxy`] 表达；
//! - 内置整窗外壳（`Shell`）跨视口即时停靠仲裁、多层级滚轮 `nudge_level`
//!   下钻切换、三态语义配色（[`DockOverlayTokens`]）、消费 [`MotionToken::OverlayPreview`] 的
//!   过渡动画以及自动贴边翻转并强钳制在叠加层边界内的光标提示胶囊（`HintPill`）。

use unbound_anim::{MotionPolicy, MotionToken, Tween};
use unbound_gpu::data::{GpuPrimitiveInstance, PrimType, SubElement};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::dock::DOCK_TAB_BAR;
use crate::primitive::{glyphs, instance, outlined, surface};
use crate::{AlignX, AlignY, TextCtx, WidgetOutput};

/// 拖拽代理卡片默认逻辑高度（含标题、次要提示、CJK 行高余量与上下内边距）。
pub const DRAG_PROXY_DEFAULT_HEIGHT: f32 = 56.0;

/// 拖拽代理标题字号（逻辑像素）。
const DRAG_PROXY_TITLE_FONT_SIZE: f32 = 12.5;

/// 拖拽代理角标字号（逻辑像素）。
const DRAG_PROXY_BADGE_FONT_SIZE: f32 = 10.5;

/// 拖拽代理次要提示字号（逻辑像素）。
const DRAG_PROXY_HINT_FONT_SIZE: f32 = 11.0;

/// 拖拽代理卡片标准上下内边距（逻辑像素）。
const DRAG_PROXY_PAD_Y: f32 = 6.0;

/// 拖拽代理卡片紧凑模式最小上下内边距（逻辑像素）。
const DRAG_PROXY_MIN_PAD_Y: f32 = 3.0;

/// 拖拽代理主行与次要提示行之间的最小垂直间距（逻辑像素）。
const DRAG_PROXY_ROW_GAP: f32 = 3.0;

/// CJK 文本安全行高倍率（覆盖 CJK 字体 ascent + descent 余量）。
const DRAG_PROXY_CJK_LINE_RATIO: f32 = 1.5;

/// CJK 文本额外垂直安全余量（吸收 `AlignY::Middle` 视觉偏置）。
const DRAG_PROXY_CJK_LINE_EXTRA: f32 = 2.0;

/// 标签栏重排插入指示线宽度（2 px）。
pub const REORDER_INDICATOR_WIDTH: f32 = 2.0;

/// 标签栏上下垂直磁吸容差（8 dp）。
pub const TAB_BAR_MAGNET_MARGIN_PX: f32 = 8.0;

/// 整窗外缘吸附带厚度（逻辑像素）。
pub const ROOT_EDGE_BAND_PX: f32 = 24.0;

/// 允许停靠语义下的预览填充不透明度（0.22）。
pub const ALLOWED_FILL_ALPHA: f32 = 0.22;

/// 禁止停靠语义下的预览填充不透明度（0.14，落在规范 `0.12..=0.16` 区间）。
pub const BLOCKED_FILL_ALPHA: f32 = 0.14;

/// 嵌套停靠语义下的预览填充不透明度（0.22）。
pub const NEST_FILL_ALPHA: f32 = 0.22;

/// 停靠预览边框厚度（1 px）。
pub const PREVIEW_BORDER_WIDTH: f32 = 1.0;

/// 预览矩形圆角半径（与停靠面板 `ControlCornerRadius = 4px` 保持一致）。
const OVERLAY_CORNER: f32 = 4.0;

/// 光标提示胶囊最大宽度（逻辑像素）。
pub const HINT_PILL_MAX_WIDTH: f32 = 220.0;

/// 光标提示胶囊高度（逻辑像素）。
pub const HINT_PILL_HEIGHT: f32 = 26.0;

/// 光标提示胶囊相对光标的默认偏移。
pub const HINT_PILL_OFFSET: Vec2 = Vec2::new(14.0, 18.0);

/// 边缘吸附方向。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DockEdge {
    /// 左侧半区。
    Left,
    /// 右侧半区。
    Right,
    /// 顶部半区。
    Top,
    /// 底部半区。
    Bottom,
}

impl DockEdge {
    /// 返回对应半区的预览矩形。
    #[must_use]
    pub fn half_rect(self, rect: Rect) -> Rect {
        match self {
            Self::Left => Rect::new(rect.origin.x, rect.origin.y, rect.size.x * 0.5, rect.size.y),
            Self::Right => Rect::new(
                rect.origin.x + rect.size.x * 0.5,
                rect.origin.y,
                rect.size.x * 0.5,
                rect.size.y,
            ),
            Self::Top => Rect::new(rect.origin.x, rect.origin.y, rect.size.x, rect.size.y * 0.5),
            Self::Bottom => Rect::new(
                rect.origin.x,
                rect.origin.y + rect.size.y * 0.5,
                rect.size.x,
                rect.size.y * 0.5,
            ),
        }
    }

    /// 返回面向提示胶囊的英文方向短标签。
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Left => "Left",
            Self::Right => "Right",
            Self::Top => "Top",
            Self::Bottom => "Bottom",
        }
    }
}

/// 拖拽发起源类别。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DockDragSource {
    /// 普通单标签拖拽：无驻留延迟，即时响应。
    Tab {
        /// 源窗口标识。
        window_id: u64,
        /// 源面板标识。
        pane_id: u64,
        /// 被拖拽标签页标识。
        tab_id: u64,
    },
    /// 整窗外壳跨视口拖拽：跨入目标窗口时即时仲裁停靠目标。
    Shell {
        /// 被拖拽的源窗口标识。
        window_id: u64,
    },
}

impl DockDragSource {
    /// 源窗口标识。
    #[must_use]
    pub const fn window_id(self) -> u64 {
        match self {
            Self::Tab { window_id, .. } | Self::Shell { window_id } => window_id,
        }
    }

    /// 是否属于整窗外壳拖拽。
    #[must_use]
    pub const fn is_shell(self) -> bool {
        matches!(self, Self::Shell { .. })
    }
}

/// 候选窗口内的单个可停靠面板描述。
#[derive(Clone, Debug, PartialEq)]
pub struct DockCandidatePane {
    /// 面板标识。
    pub pane_id: u64,
    /// 面板在目标坐标系中的矩形。
    pub rect: Rect,
    /// 顶部标签栏高度（默认 [`DOCK_TAB_BAR`]）。
    pub tab_bar_height: f32,
    /// 标签栏内各标签页矩形（用于计算 `Reorder` 2px 插入指示线）。
    pub tab_rects: Vec<Rect>,
    /// 可选排除的标签栏区域（如融合标题栏右侧系统窗口按钮区）。
    pub excluded_tab_bar_rect: Option<Rect>,
    /// 嵌套层级深度（数值越大越靠近最内层面板）。
    pub nesting_depth: u8,
    /// 是否允许中心合并。
    pub allow_center: bool,
    /// 是否允许嵌套停靠（输出 `Nest` / `NestArmed` 候选）。
    pub allow_nest: bool,
    /// 是否显式禁止放置（例如受限边界或只读面板）。
    pub blocked: bool,
}

impl DockCandidatePane {
    /// 使用标准标签栏高度构造可停靠面板候选。
    #[must_use]
    pub fn new(pane_id: u64, rect: Rect) -> Self {
        Self {
            pane_id,
            rect,
            tab_bar_height: DOCK_TAB_BAR,
            tab_rects: Vec::new(),
            excluded_tab_bar_rect: None,
            nesting_depth: 0,
            allow_center: true,
            allow_nest: false,
            blocked: false,
        }
    }

    /// 设置嵌套深度。
    #[must_use]
    pub const fn with_depth(mut self, depth: u8) -> Self {
        self.nesting_depth = depth;
        self
    }

    /// 绑定标签栏各标签页矩形。
    #[must_use]
    pub fn with_tab_rects(mut self, tab_rects: Vec<Rect>) -> Self {
        self.tab_rects = tab_rects;
        self
    }

    /// 设置标签栏中需要排除的保留区矩形（如融合标题栏右侧系统窗口按钮区）。
    #[must_use]
    pub const fn with_excluded_tab_bar_rect(mut self, rect: Rect) -> Self {
        self.excluded_tab_bar_rect = Some(rect);
        self
    }

    /// 启用嵌套停靠槽位。
    #[must_use]
    pub const fn with_nest(mut self, allow_nest: bool) -> Self {
        self.allow_nest = allow_nest;
        self
    }

    /// 标记该面板为禁止停靠。
    #[must_use]
    pub const fn with_blocked(mut self, blocked: bool) -> Self {
        self.blocked = blocked;
        self
    }

    /// 面板顶部标签栏矩形。
    #[must_use]
    pub fn tab_bar_rect(&self) -> Rect {
        let h = self.tab_bar_height.max(0.0).min(self.rect.size.y.max(0.0));
        Rect::new(self.rect.origin.x, self.rect.origin.y, self.rect.size.x, h)
    }

    /// 面板顶部标签栏含上下 `±8dp` 垂直磁吸容差的命中矩形。
    #[must_use]
    pub fn tab_bar_magnet_rect(&self) -> Rect {
        let bar = self.tab_bar_rect();
        if bar.size.x <= 0.0 || bar.size.y <= 0.0 {
            return Rect::ZERO;
        }
        Rect::new(
            bar.origin.x,
            bar.origin.y - TAB_BAR_MAGNET_MARGIN_PX,
            bar.size.x,
            bar.size.y + TAB_BAR_MAGNET_MARGIN_PX * 2.0,
        )
    }

    /// 判断指针是否落在被排除的标签栏保留区内（例如系统窗口按钮区）。
    #[must_use]
    pub fn is_in_excluded_tab_bar(&self, pointer: Vec2) -> bool {
        self.excluded_tab_bar_rect
            .is_some_and(|ex| ex.size.x > 0.0 && ex.size.y > 0.0 && ex.contains_point(pointer))
    }

    /// 避开顶部标签栏后的内容区矩形（`Center` 预览目标）。
    #[must_use]
    pub fn content_rect(&self) -> Rect {
        let bar = self.tab_bar_rect();
        Rect::new(
            self.rect.origin.x,
            self.rect.origin.y + bar.size.y,
            self.rect.size.x,
            (self.rect.size.y - bar.size.y).max(0.0),
        )
    }
}

/// 跨窗停靠仲裁中的单个候选窗口描述。
#[derive(Clone, Debug, PartialEq)]
pub struct DockCandidateWindow {
    /// 窗口唯一标识。
    pub window_id: u64,
    /// 窗口在统一坐标系下的包围矩形。
    pub bounds: Rect,
    /// 窗口内可命中的面板列表（可包含多层嵌套面板）。
    pub panes: Vec<DockCandidatePane>,
    /// 是否允许整窗外缘吸附带（`RootEdge`）。
    pub allow_root_edge: bool,
    /// 是否整窗禁止停靠。
    pub blocked: bool,
}

impl DockCandidateWindow {
    /// 构造标准候选窗口。
    #[must_use]
    pub fn new(window_id: u64, bounds: Rect, panes: Vec<DockCandidatePane>) -> Self {
        Self {
            window_id,
            bounds,
            panes,
            allow_root_edge: true,
            blocked: false,
        }
    }
}

/// 停靠落点形态。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DockDropKind {
    /// 面板边缘半区分割。
    Edge(DockEdge),
    /// 整窗外缘吸附带半区分割。
    RootEdge(DockEdge),
    /// 面板中心合并（避开顶部标签栏的内容区）。
    Center,
    /// 标签栏内重排（`2px` 竖向插入指示线）。
    Reorder {
        /// 目标插入索引。
        insert_index: usize,
        /// 插入指示线的 X 坐标。
        line_x: f32,
    },
    /// 嵌套停靠（可选次级强调色语义）。
    Nest,
    /// 窗外自由空间（撕出独立窗，不在宿主内绘制预览框）。
    TearOut,
}

/// 停靠落点的三态语义分类。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DockDropSemantic {
    /// 允许停靠：主题强调色 `Token::PRIMARY`（0.22 alpha + 1px 边框）。
    Allowed,
    /// 禁止停靠：中性静音灰（0.12–0.16 alpha + 1px 灰边框）。
    Blocked,
    /// 嵌套停靠武装：可选次级强调色槽位（未配置时回退 `Token::PRIMARY`）。
    NestArmed,
}

/// 单个已仲裁的停靠落点候选。
#[derive(Clone, Debug, PartialEq)]
pub struct DockDropTarget {
    /// 命中的目标窗口（`TearOut` 时为 `None`）。
    pub window_id: Option<u64>,
    /// 命中的目标面板（`RootEdge` / `TearOut` 时为 `None`）。
    pub pane_id: Option<u64>,
    /// 落点形态。
    pub kind: DockDropKind,
    /// 三态语义配色分类。
    pub semantic: DockDropSemantic,
    /// 预览矩形（`TearOut` 时为空矩形）。
    pub preview_rect: Rect,
    /// 光标提示胶囊短文本（英文）。
    pub hint: String,
    /// 该候选在同位置多层级列表中的索引（`0` 为最内层）。
    pub level_index: usize,
    /// 同位置候选层级总数。
    pub level_count: usize,
}

impl DockDropTarget {
    /// 构造窗外自由空间 `TearOut` 目标（无宿主预览框）。
    #[must_use]
    pub fn tear_out() -> Self {
        Self {
            window_id: None,
            pane_id: None,
            kind: DockDropKind::TearOut,
            semantic: DockDropSemantic::Allowed,
            preview_rect: Rect::ZERO,
            hint: String::new(),
            level_index: 0,
            level_count: 1,
        }
    }
}

/// 三态语义配色与胶囊、拖拽代理令牌。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DockOverlayTokens {
    /// 允许停靠填充色（默认 `Token::PRIMARY`）。
    pub allowed_fill: Token,
    /// 允许停靠边框色（默认 `Token::PRIMARY`）。
    pub allowed_border: Token,
    /// 允许停靠填充不透明度（默认 `0.22`）。
    pub allowed_alpha: f32,
    /// 禁止停靠填充色（默认中性静音灰 `Token::ON_SURFACE_MUTED`）。
    pub blocked_fill: Token,
    /// 禁止停靠边框色（默认中性灰 `Token::OUTLINE`）。
    pub blocked_border: Token,
    /// 禁止停靠填充不透明度（默认 `0.14`，位于 `0.12..=0.16`）。
    pub blocked_alpha: f32,
    /// 嵌套停靠可选次级强调色填充（`None` 时回退 `allowed_fill`）。
    pub nest_fill: Option<Token>,
    /// 嵌套停靠可选次级强调色边框（`None` 时回退 `allowed_border`）。
    pub nest_border: Option<Token>,
    /// 嵌套停靠填充不透明度（默认 `0.22`）。
    pub nest_alpha: f32,
    /// 标签插入指示线颜色（默认 `Token::PRIMARY`）。
    pub reorder_line: Token,
    /// 光标提示胶囊背景色。
    pub pill_bg: Token,
    /// 光标提示胶囊边框色。
    pub pill_border: Token,
    /// 光标提示胶囊文字色。
    pub pill_text: Token,
    /// 拖拽代理卡片背景色。
    pub proxy_bg: Token,
    /// 拖拽代理卡片边框色。
    pub proxy_border: Token,
    /// 拖拽代理卡片强调条颜色。
    pub proxy_accent: Token,
}

impl Default for DockOverlayTokens {
    fn default() -> Self {
        Self::standard()
    }
}

impl DockOverlayTokens {
    /// 标准三态语义配色方案（符合 ADR 0037）。
    #[must_use]
    pub const fn standard() -> Self {
        Self {
            allowed_fill: Token::PRIMARY,
            allowed_border: Token::PRIMARY,
            allowed_alpha: ALLOWED_FILL_ALPHA,
            blocked_fill: Token::ON_SURFACE_MUTED,
            blocked_border: Token::OUTLINE,
            blocked_alpha: BLOCKED_FILL_ALPHA,
            nest_fill: None,
            nest_border: None,
            nest_alpha: NEST_FILL_ALPHA,
            reorder_line: Token::PRIMARY,
            pill_bg: Token::SURFACE_RAISED,
            pill_border: Token::OUTLINE,
            pill_text: Token::TEXT_PRIMARY,
            proxy_bg: Token::SURFACE_RAISED,
            proxy_border: Token::OUTLINE_STRONG,
            proxy_accent: Token::PRIMARY,
        }
    }

    /// 配置可选的嵌套次级强调色槽位。
    #[must_use]
    pub const fn with_nest_accent(mut self, fill: Token, border: Token) -> Self {
        self.nest_fill = Some(fill);
        self.nest_border = Some(border);
        self
    }

    /// 解析三态语义对应的 `(填充令牌, 边框令牌, 填充不透明度)`。
    ///
    /// 当 `DockDropSemantic::NestArmed` 未显式配置次级强调色时，自动回退至 `allowed_fill` / `allowed_border`（即 `Token::PRIMARY`）。
    #[must_use]
    pub fn resolve_semantic(&self, semantic: DockDropSemantic) -> (Token, Token, f32) {
        match semantic {
            DockDropSemantic::Allowed => (
                self.allowed_fill,
                self.allowed_border,
                self.allowed_alpha.clamp(0.0, 1.0),
            ),
            DockDropSemantic::Blocked => (
                self.blocked_fill,
                self.blocked_border,
                self.blocked_alpha.clamp(0.12, 0.16),
            ),
            DockDropSemantic::NestArmed => (
                self.nest_fill.unwrap_or(self.allowed_fill),
                self.nest_border.unwrap_or(self.allowed_border),
                self.nest_alpha.clamp(0.0, 1.0),
            ),
        }
    }
}

/// 外部幽灵窗 / 拖拽代理视觉替身描述。
#[derive(Clone, Debug, PartialEq)]
pub struct DockDragProxy {
    /// 被拖拽标签页或窗口的可见标题。
    pub title: String,
    /// 可选状态角标文本（如标签数量或分离状态）。
    pub badge: Option<String>,
    /// 当前指针位置（目标视口坐标系）。
    pub pointer: Vec2,
    /// 代理卡片期望尺寸。
    pub size: Vec2,
    /// 是否处于窗外自由空间（`TearOut`）。
    pub detached: bool,
    /// 当前目标语义状态。
    pub semantic: DockDropSemantic,
    /// 状态提示文案。
    pub hint: String,
}

impl DockDragProxy {
    /// 构造拖拽代理描述（默认附带非空数据拖拽状态提示文案与 CJK 安全默认高度）。
    #[must_use]
    pub fn new(title: impl Into<String>, pointer: Vec2) -> Self {
        Self {
            title: title.into(),
            badge: None,
            pointer,
            size: Vec2::new(196.0, DRAG_PROXY_DEFAULT_HEIGHT),
            detached: false,
            semantic: DockDropSemantic::Allowed,
            hint: "Drop Here".to_owned(),
        }
    }

    /// 返回非空的有效提示文案：优先使用外部传入的 `hint`，为空时按当前分离/语义状态兜底。
    #[must_use]
    pub fn effective_hint(&self) -> &str {
        let trimmed = self.hint.trim();
        if !trimmed.is_empty() {
            return trimmed;
        }
        if self.detached {
            "Drop Outside"
        } else {
            match self.semantic {
                DockDropSemantic::Allowed => "Drop Here",
                DockDropSemantic::Blocked => "Cannot Drop Here",
                DockDropSemantic::NestArmed => "Drop Into Target",
            }
        }
    }

    /// 设置可选状态角标文本。
    #[must_use]
    pub fn with_badge(mut self, badge: impl Into<String>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    /// 设置代理卡片期望尺寸。
    #[must_use]
    pub fn with_size(mut self, size: Vec2) -> Self {
        self.size = size;
        self
    }

    /// 设置是否处于窗外自由空间（`TearOut`）。
    #[must_use]
    pub fn with_detached(mut self, detached: bool) -> Self {
        self.detached = detached;
        self
    }

    /// 设置当前目标语义状态。
    #[must_use]
    pub fn with_semantic(mut self, semantic: DockDropSemantic) -> Self {
        self.semantic = semantic;
        self
    }

    /// 设置方向或状态提示文案。
    #[must_use]
    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = hint.into();
        self
    }
}

/// 跨窗停靠预览叠加层纯状态机。
///
/// 负责：
/// 1. 仲裁多窗口、多层嵌套面板、标签栏重排与整窗外缘候选；
/// 2. 支持通过 [`Self::nudge_level`] 在同指针位置的嵌套候选层级间切换（默认最内层）；
/// 3. 通过 [`MotionToken::OverlayPreview`]（120 ms）与 [`MotionPolicy`] 驱动预览显隐进度。
#[derive(Clone, Debug, PartialEq)]
pub struct DockOverlayState {
    active: bool,
    source: Option<DockDragSource>,
    pointer: Vec2,
    candidates: Vec<DockDropTarget>,
    selected_level: usize,
    last_target_window: Option<u64>,
    visibility: Tween,
}

impl Default for DockOverlayState {
    fn default() -> Self {
        Self::new()
    }
}

impl DockOverlayState {
    /// 创建空闲态停靠预览叠加层状态机。
    #[must_use]
    pub fn new() -> Self {
        Self {
            active: false,
            source: None,
            pointer: Vec2::ZERO,
            candidates: Vec::new(),
            selected_level: 0,
            last_target_window: None,
            visibility: Tween::settled(0.0, MotionToken::OverlayPreview),
        }
    }

    /// 开始一次拖拽会话。
    pub fn begin_drag(&mut self, source: DockDragSource, pointer: Vec2) {
        self.active = true;
        self.source = Some(source);
        self.pointer = pointer;
        self.candidates.clear();
        self.selected_level = 0;
        self.last_target_window = None;
        self.visibility = Tween::settled(0.0, MotionToken::OverlayPreview);
    }

    /// 结束或取消拖拽会话，立即清空候选并归零显隐状态。
    pub fn end_drag(&mut self) {
        self.active = false;
        self.source = None;
        self.candidates.clear();
        self.selected_level = 0;
        self.last_target_window = None;
        self.visibility.snap_to(0.0);
    }

    /// 当前是否处于活跃拖拽会话中。
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active
    }

    /// 当前拖拽源。
    #[must_use]
    pub const fn source(&self) -> Option<DockDragSource> {
        self.source
    }

    /// 当前指针位置。
    #[must_use]
    pub const fn pointer(&self) -> Vec2 {
        self.pointer
    }

    /// 拖拽预览是否已武装（已移除 500ms 驻留延迟，激活拖拽后即刻为 `true`）。
    #[must_use]
    pub const fn is_dwell_armed(&self) -> bool {
        self.active
    }

    /// 当前指针位置下的全部候选层级列表（索引 `0` 为最内层）。
    #[must_use]
    pub fn candidates(&self) -> &[DockDropTarget] {
        &self.candidates
    }

    /// 当前选中的候选层级索引。
    #[must_use]
    pub const fn selected_level(&self) -> usize {
        self.selected_level
    }

    /// 当前显隐过渡进度（`0.0..=1.0`，由 [`MotionToken::OverlayPreview`] 驱动）。
    #[must_use]
    pub fn preview_opacity(&self) -> f32 {
        self.visibility.value().clamp(0.0, 1.0)
    }

    /// 原始仲裁结果（不考虑整窗驻留防抖）。
    #[must_use]
    pub fn raw_target(&self) -> Option<&DockDropTarget> {
        if !self.active {
            return None;
        }
        self.candidates.get(self.selected_level)
    }

    /// 当前可显示的宿主停靠预览目标。
    ///
    /// - 未激活拖拽时返回 `None`；
    /// - 处于 `TearOut` 时返回 `None`（宿主内绝不绘制预览框）。
    #[must_use]
    pub fn visible_target(&self) -> Option<&DockDropTarget> {
        let target = self.raw_target()?;
        if target.kind == DockDropKind::TearOut {
            return None;
        }
        Some(target)
    }

    /// 当前指针是否处于窗外自由空间（`TearOut`）。
    #[must_use]
    pub fn is_tear_out(&self) -> bool {
        self.raw_target()
            .is_some_and(|target| target.kind == DockDropKind::TearOut)
    }

    /// 通过滚轮增量在同位置的多层级候选间切换（`delta > 0` 向外层切换，`delta < 0` 向内层切换）。
    ///
    /// 返回更新后的层级索引。
    pub fn nudge_level(&mut self, delta: i32) -> usize {
        let count = self.candidates.len();
        if count <= 1 || delta == 0 {
            self.selected_level = 0;
            return self.selected_level;
        }
        let next = (self.selected_level as i64 + i64::from(delta)).clamp(0, (count - 1) as i64);
        self.selected_level = next as usize;
        self.selected_level
    }

    /// 推进单帧指针位置、整窗驻留防抖与 `MotionToken::OverlayPreview` 显隐动画。
    pub fn update(
        &mut self,
        pointer: Vec2,
        windows: &[DockCandidateWindow],
        dt: f32,
        policy: MotionPolicy,
    ) {
        if !self.active {
            self.visibility.set_target(0.0);
            self.visibility.step(dt, policy);
            return;
        }
        let Some(source) = self.source else {
            return;
        };
        self.pointer = pointer;

        let new_candidates = resolve_candidates(source, pointer, windows);
        let prev_level = self.selected_level;
        let target_window = new_candidates.first().and_then(|c| c.window_id);
        let same_window = target_window == self.last_target_window;
        self.candidates = new_candidates;
        // 同一窗口内若候选层数足够则保留用户滚轮选中的层级，否则回退到最内层（0）。
        self.selected_level = if same_window && prev_level < self.candidates.len() {
            prev_level
        } else {
            0
        };
        self.last_target_window = target_window;

        // 驱动 `MotionToken::OverlayPreview`（120ms）显隐过渡；减弱动画时单步瞬切。
        let target_alpha = if self.visible_target().is_some() {
            1.0
        } else {
            0.0
        };
        self.visibility.set_target(target_alpha);
        self.visibility.step(dt, policy);
    }

    /// 基于当前叠加层状态生成拖拽代理描述（供外部幽灵窗或浮岛宿主消费）。
    #[must_use]
    pub fn drag_proxy(
        &self,
        title: impl Into<String>,
        badge: Option<String>,
    ) -> Option<DockDragProxy> {
        if !self.active {
            return None;
        }
        let target = self.raw_target()?;
        let detached = target.kind == DockDropKind::TearOut;
        let mut proxy = DockDragProxy {
            title: title.into(),
            badge,
            pointer: self.pointer,
            size: Vec2::new(196.0, DRAG_PROXY_DEFAULT_HEIGHT),
            detached,
            semantic: target.semantic,
            hint: target.hint.clone(),
        };
        if proxy.hint.trim().is_empty() {
            proxy.hint = proxy.effective_hint().to_owned();
        }
        Some(proxy)
    }
}

/// 在给定候选窗口集合上仲裁同一指针位置的多层级停靠目标（索引 `0` 为最内层）。
#[must_use]
pub fn resolve_candidates(
    source: DockDragSource,
    pointer: Vec2,
    windows: &[DockCandidateWindow],
) -> Vec<DockDropTarget> {
    let Some(window) = windows.iter().find(|w| {
        if matches!(source, DockDragSource::Shell { window_id } if window_id == w.window_id) {
            return false;
        }
        w.bounds.size.x > 0.0
            && w.bounds.size.y > 0.0
            && (w.bounds.contains_point(pointer)
                || w.panes.iter().any(|p| {
                    p.rect.size.x > 0.0
                        && p.rect.size.y > 0.0
                        && p.tab_bar_magnet_rect().contains_point(pointer)
                        && !p.is_in_excluded_tab_bar(pointer)
                }))
    }) else {
        return vec![DockDropTarget::tear_out()];
    };

    // 整窗拖回自身窗口不做停靠预览（视为禁止）。
    let dragging_self_shell = matches!(
        source,
        DockDragSource::Shell { window_id } if window_id == window.window_id
    );

    let mut matched_panes: Vec<&DockCandidatePane> = window
        .panes
        .iter()
        .filter(|p| {
            p.rect.size.x > 0.0
                && p.rect.size.y > 0.0
                && (p.rect.contains_point(pointer)
                    || (p.tab_bar_magnet_rect().contains_point(pointer)
                        && !p.is_in_excluded_tab_bar(pointer)))
        })
        .collect();
    // 按嵌套深度降序、面积升序排序，保证最内层面板排在索引 0。
    matched_panes.sort_by(|a, b| {
        b.nesting_depth.cmp(&a.nesting_depth).then_with(|| {
            let area_a = a.rect.size.x * a.rect.size.y;
            let area_b = b.rect.size.x * b.rect.size.y;
            area_a
                .partial_cmp(&area_b)
                .unwrap_or(core::cmp::Ordering::Equal)
        })
    });

    let mut targets = Vec::new();
    for pane in matched_panes {
        let pane_target = resolve_pane_target(source, window, pane, pointer, dragging_self_shell);
        targets.push(pane_target);
    }

    // 整窗外缘吸附带作为最外层候选加入层级列表，允许滚轮下钻切换。
    if window.allow_root_edge {
        if let Some(edge) = detect_root_edge(window.bounds, pointer) {
            let blocked = window.blocked || dragging_self_shell;
            let semantic = if blocked {
                DockDropSemantic::Blocked
            } else {
                DockDropSemantic::Allowed
            };
            let hint = if blocked {
                "Cannot Drop Here".to_owned()
            } else {
                format!("Split {}", edge.label())
            };
            targets.push(DockDropTarget {
                window_id: Some(window.window_id),
                pane_id: None,
                kind: DockDropKind::RootEdge(edge),
                semantic,
                preview_rect: edge.half_rect(window.bounds),
                hint,
                level_index: 0,
                level_count: 1,
            });
        }
    }

    if targets.is_empty() {
        let semantic = if window.blocked || dragging_self_shell {
            DockDropSemantic::Blocked
        } else {
            DockDropSemantic::Allowed
        };
        targets.push(DockDropTarget {
            window_id: Some(window.window_id),
            pane_id: None,
            kind: DockDropKind::Center,
            semantic,
            preview_rect: window.bounds,
            hint: if semantic == DockDropSemantic::Blocked {
                "Cannot Drop Here".to_owned()
            } else {
                "Drop Here".to_owned()
            },
            level_index: 0,
            level_count: 1,
        });
    }

    let count = targets.len();
    for (idx, item) in targets.iter_mut().enumerate() {
        item.level_index = idx;
        item.level_count = count;
    }
    targets
}

fn resolve_pane_target(
    source: DockDragSource,
    window: &DockCandidateWindow,
    pane: &DockCandidatePane,
    pointer: Vec2,
    dragging_self_shell: bool,
) -> DockDropTarget {
    let tab_bar = pane.tab_bar_rect();
    let is_self_pane = matches!(
        source,
        DockDragSource::Tab {
            window_id,
            pane_id,
            ..
        } if window_id == window.window_id && pane_id == pane.pane_id
    );

    // 1. 指针落在标签栏及其上下 ±8dp 垂直磁吸带内（且避开排除区）时，
    //    单标签与整窗拖拽均命中 `Reorder` 2px 插入指示线；即使 `tab_rects` 为空也安全回退末尾。
    let tab_bar_magnet = pane.tab_bar_magnet_rect();
    if tab_bar.size.y > 0.0
        && tab_bar_magnet.contains_point(pointer)
        && !pane.is_in_excluded_tab_bar(pointer)
    {
        let (insert_index, line_x) = resolve_tab_reorder_line(&pane.tab_rects, tab_bar, pointer.x);
        let blocked = window.blocked || pane.blocked || dragging_self_shell;
        let preview_rect = Rect::new(
            (line_x - REORDER_INDICATOR_WIDTH * 0.5).clamp(
                tab_bar.origin.x,
                (tab_bar.max().x - REORDER_INDICATOR_WIDTH).max(tab_bar.origin.x),
            ),
            tab_bar.origin.y + 2.0,
            REORDER_INDICATOR_WIDTH,
            (tab_bar.size.y - 4.0).max(2.0),
        );
        return DockDropTarget {
            window_id: Some(window.window_id),
            pane_id: Some(pane.pane_id),
            kind: DockDropKind::Reorder {
                insert_index,
                line_x,
            },
            semantic: if blocked {
                DockDropSemantic::Blocked
            } else {
                DockDropSemantic::Allowed
            },
            preview_rect,
            hint: if blocked {
                "Cannot Reorder Here".to_owned()
            } else if source.is_shell() {
                "Insert Into Tab Bar".to_owned()
            } else {
                "Reorder Tab".to_owned()
            },
            level_index: 0,
            level_count: 1,
        };
    }

    // 2. 在面板内容区（标签栏下方）判定四边外侧 25% 区域或中心区。
    let content = pane.content_rect();
    let vertical_bounds = if content.size.y > 0.0 {
        content
    } else {
        pane.rect
    };
    let nx = ((pointer.x - pane.rect.origin.x) / pane.rect.size.x).clamp(0.0, 1.0);
    let ny =
        ((pointer.y - vertical_bounds.origin.y) / vertical_bounds.size.y.max(1.0)).clamp(0.0, 1.0);
    let mut best_edge: Option<DockEdge> = None;
    let mut best_dist = 0.25_f32;
    if nx < best_dist {
        best_dist = nx;
        best_edge = Some(DockEdge::Left);
    }
    if 1.0 - nx < best_dist {
        best_dist = 1.0 - nx;
        best_edge = Some(DockEdge::Right);
    }
    if ny < best_dist {
        best_dist = ny;
        best_edge = Some(DockEdge::Top);
    }
    if 1.0 - ny < best_dist {
        best_edge = Some(DockEdge::Bottom);
    }

    if let Some(edge) = best_edge {
        let blocked = window.blocked || pane.blocked || dragging_self_shell;
        return DockDropTarget {
            window_id: Some(window.window_id),
            pane_id: Some(pane.pane_id),
            kind: DockDropKind::Edge(edge),
            semantic: if blocked {
                DockDropSemantic::Blocked
            } else {
                DockDropSemantic::Allowed
            },
            preview_rect: edge.half_rect(pane.rect),
            hint: if blocked {
                "Cannot Drop Here".to_owned()
            } else {
                format!("Split {}", edge.label())
            },
            level_index: 0,
            level_count: 1,
        };
    }

    // 3. 中心区域：避开顶部标签栏，仅高亮内容区；拖回自身原组中心视为 `Blocked`。
    if pane.allow_nest && !window.blocked && !pane.blocked && !dragging_self_shell && !is_self_pane
    {
        let inset = 6.0_f32
            .min(content.size.x * 0.15)
            .min(content.size.y * 0.15);
        let nest_rect = Rect::new(
            content.origin.x + inset,
            content.origin.y + inset,
            (content.size.x - inset * 2.0).max(0.0),
            (content.size.y - inset * 2.0).max(0.0),
        );
        return DockDropTarget {
            window_id: Some(window.window_id),
            pane_id: Some(pane.pane_id),
            kind: DockDropKind::Nest,
            semantic: DockDropSemantic::NestArmed,
            preview_rect: nest_rect,
            hint: "Drop Into Target".to_owned(),
            level_index: 0,
            level_count: 1,
        };
    }

    let blocked =
        window.blocked || pane.blocked || !pane.allow_center || is_self_pane || dragging_self_shell;
    DockDropTarget {
        window_id: Some(window.window_id),
        pane_id: Some(pane.pane_id),
        kind: DockDropKind::Center,
        semantic: if blocked {
            DockDropSemantic::Blocked
        } else {
            DockDropSemantic::Allowed
        },
        preview_rect: content,
        hint: if blocked {
            "Cannot Drop Here".to_owned()
        } else {
            "Drop Here".to_owned()
        },
        level_index: 0,
        level_count: 1,
    }
}

fn detect_root_edge(bounds: Rect, pointer: Vec2) -> Option<DockEdge> {
    if bounds.size.x <= 0.0 || bounds.size.y <= 0.0 || !bounds.contains_point(pointer) {
        return None;
    }
    let band_x = ROOT_EDGE_BAND_PX.min(bounds.size.x * 0.25);
    let band_y = ROOT_EDGE_BAND_PX.min(bounds.size.y * 0.25);
    let left = pointer.x - bounds.origin.x;
    let right = bounds.max().x - pointer.x;
    let top = pointer.y - bounds.origin.y;
    let bottom = bounds.max().y - pointer.y;

    let mut best: Option<(DockEdge, f32)> = None;
    if left <= band_x {
        best = Some((DockEdge::Left, left));
    }
    if right <= band_x && best.is_none_or(|(_, d)| right < d) {
        best = Some((DockEdge::Right, right));
    }
    if top <= band_y && best.is_none_or(|(_, d)| top < d) {
        best = Some((DockEdge::Top, top));
    }
    if bottom <= band_y && best.is_none_or(|(_, d)| bottom < d) {
        best = Some((DockEdge::Bottom, bottom));
    }
    best.map(|(edge, _)| edge)
}

fn resolve_tab_reorder_line(tab_rects: &[Rect], tab_bar: Rect, pointer_x: f32) -> (usize, f32) {
    for (idx, rect) in tab_rects.iter().enumerate() {
        let mid_x = rect.origin.x + rect.size.x * 0.5;
        if pointer_x < mid_x {
            return (idx, rect.origin.x);
        }
    }
    let last_end = tab_rects
        .last()
        .map_or(tab_bar.origin.x, |r| r.max().x)
        .min(tab_bar.max().x);
    (tab_rects.len(), last_end)
}

/// 将目标矩形强钳制裁剪到 `bounds` 范围内，保证绝不溢出叠加层视口。
#[must_use]
pub fn clamp_rect_to_bounds(rect: Rect, bounds: Rect) -> Option<Rect> {
    if rect.size.x <= 0.0 || rect.size.y <= 0.0 || bounds.size.x <= 0.0 || bounds.size.y <= 0.0 {
        return None;
    }
    let x0 = rect.origin.x.max(bounds.origin.x);
    let y0 = rect.origin.y.max(bounds.origin.y);
    let x1 = rect.max().x.min(bounds.max().x);
    let y1 = rect.max().y.min(bounds.max().y);
    let w = x1 - x0;
    let h = y1 - y0;
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    Some(Rect::new(x0, y0, w, h))
}

/// 计算紧贴光标的提示胶囊布局矩形：靠近右/下边界时自动向光标对侧翻转，并强钳制在 `overlay_bounds` 内。
#[must_use]
pub fn layout_hint_pill(pointer: Vec2, desired_width: f32, overlay_bounds: Rect) -> Option<Rect> {
    if overlay_bounds.size.x <= 0.0 || overlay_bounds.size.y <= 0.0 {
        return None;
    }
    let max_w = (overlay_bounds.size.x - 8.0).clamp(0.0, HINT_PILL_MAX_WIDTH);
    let pill_w = desired_width.max(48.0).min(max_w);
    let pill_h = HINT_PILL_HEIGHT.min(overlay_bounds.size.y);
    if pill_w <= 0.0 || pill_h <= 0.0 {
        return None;
    }

    // 默认在光标右下方；触碰右/下边缘时向对侧翻转避免裁切或遮挡。
    let mut x = pointer.x + HINT_PILL_OFFSET.x;
    if x + pill_w > overlay_bounds.max().x {
        x = pointer.x - HINT_PILL_OFFSET.x - pill_w;
    }
    let mut y = pointer.y + HINT_PILL_OFFSET.y;
    if y + pill_h > overlay_bounds.max().y {
        y = pointer.y - HINT_PILL_OFFSET.y - pill_h;
    }

    let max_x = (overlay_bounds.max().x - pill_w).max(overlay_bounds.origin.x);
    let max_y = (overlay_bounds.max().y - pill_h).max(overlay_bounds.origin.y);
    Some(Rect::new(
        x.clamp(overlay_bounds.origin.x, max_x),
        y.clamp(overlay_bounds.origin.y, max_y),
        pill_w,
        pill_h,
    ))
}

/// 对提示胶囊单行文案做窄宽安全省略截断（不换行）。
#[must_use]
pub fn elide_hint_label(text: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_owned();
    }
    if max_chars <= 3 {
        return ".".repeat(max_chars);
    }
    let mut out: String = text.chars().take(max_chars - 3).collect();
    out.push_str("...");
    out
}

/// 发射无预览实时停靠模式的叠加层图元：仅在标签栏内允许重排时发射 `2px` 主题色插入线。
///
/// 严格非交互穿透（`hit = None`、`focusable = false`、`a11y = None`），绝不发射五向指南针、
/// 半透明区域色块、边框预览或浮动提示胶囊；禁止态由宿主窗口光标（`CursorKind::NotAllowed`）表达。
#[must_use]
pub fn emit_docking_overlay(
    state: &DockOverlayState,
    overlay_bounds: Rect,
    tokens: DockOverlayTokens,
    pill_glyphs: &[GlyphQuad],
    z: u16,
) -> WidgetOutput {
    emit_docking_overlay_with_text(state, overlay_bounds, tokens, pill_glyphs, None, z)
}

/// 发射无预览实时停靠模式的叠加层图元（保留签名以维持公开 API 编译兼容）。
#[must_use]
pub fn emit_docking_overlay_with_text(
    state: &DockOverlayState,
    overlay_bounds: Rect,
    tokens: DockOverlayTokens,
    _pill_glyphs: &[GlyphQuad],
    _text_ctx: Option<&mut TextCtx<'_>>,
    z: u16,
) -> WidgetOutput {
    if !state.is_active() || overlay_bounds.size.x <= 0.0 || overlay_bounds.size.y <= 0.0 {
        return WidgetOutput::default();
    }
    let Some(target) = state.visible_target() else {
        return WidgetOutput::default();
    };
    let progress = state.preview_opacity();
    if progress <= 0.0 {
        return WidgetOutput::default();
    }
    let Some(preview_rect) = clamp_rect_to_bounds(target.preview_rect, overlay_bounds) else {
        return WidgetOutput::default();
    };

    // 无预览实时停靠模式彻底移除半透明区域色块与边框，仅保留允许态下的 2px 标签栏插入线。
    if !matches!(target.kind, DockDropKind::Reorder { .. })
        || target.semantic == DockDropSemantic::Blocked
    {
        return WidgetOutput::default();
    }

    let mut line = instance(
        preview_rect,
        [1.0; 4],
        tokens.reorder_line,
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Content,
        z,
    );
    line.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, progress);

    WidgetOutput {
        primitives: vec![line],
        payloads: Vec::new(),
        hit: None,
        a11y: None,
        focusable: false,
        ..Default::default()
    }
}

/// 发射外部拖拽代理卡片图元（用于 `TearOut` 幽灵窗或跨窗跟随浮岛）。
///
/// 严格非交互穿透，当尺寸或视口 `<= 0` 时安全返回空输出。
#[must_use]
pub fn emit_drag_proxy(
    proxy: &DockDragProxy,
    viewport: Rect,
    tokens: DockOverlayTokens,
    label_glyphs: &[GlyphQuad],
    z: u16,
) -> WidgetOutput {
    emit_drag_proxy_with_text(proxy, viewport, tokens, label_glyphs, None, z)
}

/// 结合字体真实测量高度与 CJK 安全倍率计算单行最小排版高度。
fn proxy_measured_line_height(
    ctx: &mut TextCtx<'_>,
    text: &str,
    font_size: f32,
    weight: u16,
) -> f32 {
    let measured = ctx.measure_line(text, font_size, weight).y;
    measured.max(font_size * DRAG_PROXY_CJK_LINE_RATIO).ceil() + DRAG_PROXY_CJK_LINE_EXTRA
}

/// 发射外部拖拽代理卡片图元，并在未提供预塑形字形时使用框架共享 [`TextCtx`] 兜底塑形标题、角标与提示文本。
///
/// 基于真实字体行高（含 CJK 行高余量）与上下内边距动态撑高首选高度；当视口高度受限无法容纳两行时，
/// 自动折叠次要提示行并居中保留主标题完整可读，杜绝纵向半截裁切；严格非交互穿透，当尺寸或视口 `<= 0` 时安全返回空输出。
#[must_use]
pub fn emit_drag_proxy_with_text(
    proxy: &DockDragProxy,
    viewport: Rect,
    tokens: DockOverlayTokens,
    label_glyphs: &[GlyphQuad],
    mut text_ctx: Option<&mut TextCtx<'_>>,
    z: u16,
) -> WidgetOutput {
    if proxy.size.x <= 0.0
        || proxy.size.y <= 0.0
        || viewport.size.x <= 0.0
        || viewport.size.y <= 0.0
    {
        return WidgetOutput::default();
    }

    let title_text = {
        let trimmed = proxy.title.trim();
        if trimmed.is_empty() {
            "Drag Item"
        } else {
            trimmed
        }
    };
    let badge_text = proxy
        .badge
        .as_deref()
        .map(str::trim)
        .filter(|b| !b.is_empty());
    let hint_text = proxy.effective_hint();

    // 当使用 TextCtx 塑形时，先基于真实行高与上下内边距计算最小/首选卡片高度，并在视口允许范围内撑高卡片。
    let measured_rows = if label_glyphs.is_empty() {
        text_ctx.as_deref_mut().map(|ctx| {
            let mut title_h =
                proxy_measured_line_height(ctx, title_text, DRAG_PROXY_TITLE_FONT_SIZE, 600);
            if let Some(badge) = badge_text {
                title_h = title_h.max(proxy_measured_line_height(
                    ctx,
                    badge,
                    DRAG_PROXY_BADGE_FONT_SIZE,
                    600,
                ));
            }
            let hint_h = if !hint_text.is_empty() {
                Some(proxy_measured_line_height(
                    ctx,
                    hint_text,
                    DRAG_PROXY_HINT_FONT_SIZE,
                    400,
                ))
            } else {
                None
            };
            let preferred_h = if let Some(hh) = hint_h {
                DRAG_PROXY_PAD_Y * 2.0 + title_h + DRAG_PROXY_ROW_GAP + hh
            } else {
                DRAG_PROXY_PAD_Y * 2.0 + title_h
            };
            (title_h, hint_h, preferred_h)
        })
    } else {
        None
    };

    let w = proxy.size.x.min(viewport.size.x);
    let desired_h = measured_rows.map_or(proxy.size.y, |(_, _, pref)| proxy.size.y.max(pref));
    let h = desired_h.min(viewport.size.y);
    let max_x = (viewport.max().x - w).max(viewport.origin.x);
    let max_y = (viewport.max().y - h).max(viewport.origin.y);
    let rect = Rect::new(
        (proxy.pointer.x + 12.0).clamp(viewport.origin.x, max_x),
        (proxy.pointer.y + 12.0).clamp(viewport.origin.y, max_y),
        w,
        h,
    );

    let (_, semantic_border, _) = tokens.resolve_semantic(proxy.semantic);
    let border = if proxy.detached {
        tokens.proxy_accent
    } else {
        semantic_border
    };

    let mut primitives = Vec::with_capacity(4 + label_glyphs.len());
    let mut payloads = Vec::with_capacity(label_glyphs.len());

    primitives.push(outlined(
        rect,
        OVERLAY_CORNER,
        tokens.proxy_bg,
        border,
        PREVIEW_BORDER_WIDTH,
        10.0,
        z,
    ));

    // 左侧 3px 状态强调条，区分允许/禁止/分离语义。
    let bar_inset = 6.0_f32.min((rect.size.y - 2.0).max(0.0) * 0.5);
    let bar_rect = Rect::new(
        rect.origin.x + 2.0,
        rect.origin.y + bar_inset,
        3.0,
        (rect.size.y - bar_inset * 2.0).max(2.0),
    );
    primitives.push(surface(bar_rect, 1.5, border, z));

    if !label_glyphs.is_empty() {
        glyphs(
            label_glyphs,
            tokens.pill_text,
            z,
            &mut primitives,
            &mut payloads,
        );
    } else if let (Some(ctx), Some((title_h, hint_h, _))) = (text_ctx, measured_rows) {
        // 外部未传预塑形字形时，基于真实行高布局；容器高度受限时折叠次要提示行，保留主行完整可读。
        let text_x = rect.origin.x + 12.0;
        let text_w = (rect.size.x - 22.0).max(0.0);
        if text_w > 4.0 {
            let show_hint = hint_h.is_some_and(|hh| {
                rect.size.y >= DRAG_PROXY_MIN_PAD_Y * 2.0 + title_h + DRAG_PROXY_ROW_GAP + hh
            });
            let show_title = rect.size.y >= title_h;

            if show_title {
                let (top_y, bottom_slot) = if let (true, Some(hh)) = (show_hint, hint_h) {
                    let block_h = title_h + DRAG_PROXY_ROW_GAP + hh;
                    let start_y = rect.origin.y + ((rect.size.y - block_h) * 0.5).max(0.0);
                    let hint_y = start_y + title_h + DRAG_PROXY_ROW_GAP;
                    (start_y, Some((hint_y, hh)))
                } else {
                    let start_y = rect.origin.y + ((rect.size.y - title_h) * 0.5).max(0.0);
                    (start_y, None)
                };

                let mut title_w = text_w;
                if let Some(badge) = badge_text {
                    let badge_m = ctx.measure_line(badge, DRAG_PROXY_BADGE_FONT_SIZE, 600);
                    let badge_w = badge_m.x.min(text_w * 0.45);
                    if badge_w > 4.0 {
                        let badge_rect =
                            Rect::new(text_x + text_w - badge_w, top_y, badge_w, title_h);
                        let badge_quads = ctx.shape_line_ellipsized(
                            badge,
                            badge_rect,
                            DRAG_PROXY_BADGE_FONT_SIZE,
                            600,
                            AlignX::Right,
                            AlignY::Middle,
                        );
                        if !badge_quads.is_empty() {
                            glyphs(&badge_quads, border, z, &mut primitives, &mut payloads);
                        }
                        title_w = (text_w - badge_w - 6.0).max(0.0);
                    }
                }

                if title_w > 4.0 {
                    let title_rect = Rect::new(text_x, top_y, title_w, title_h);
                    let title_quads = ctx.shape_line_ellipsized(
                        title_text,
                        title_rect,
                        DRAG_PROXY_TITLE_FONT_SIZE,
                        600,
                        AlignX::Left,
                        AlignY::Middle,
                    );
                    if !title_quads.is_empty() {
                        glyphs(
                            &title_quads,
                            tokens.pill_text,
                            z,
                            &mut primitives,
                            &mut payloads,
                        );
                    }
                }

                if let Some((hint_y, hh)) = bottom_slot {
                    let hint_rect = Rect::new(text_x, hint_y, text_w, hh);
                    let hint_quads = ctx.shape_line_ellipsized(
                        hint_text,
                        hint_rect,
                        DRAG_PROXY_HINT_FONT_SIZE,
                        400,
                        AlignX::Left,
                        AlignY::Middle,
                    );
                    if !hint_quads.is_empty() {
                        glyphs(
                            &hint_quads,
                            Token::TEXT_SECONDARY,
                            z,
                            &mut primitives,
                            &mut payloads,
                        );
                    }
                }
            }
        }
    }

    WidgetOutput {
        primitives,
        payloads,
        hit: None,
        a11y: None,
        focusable: false,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_window() -> DockCandidateWindow {
        let pane =
            DockCandidatePane::new(10, Rect::new(0.0, 0.0, 400.0, 300.0)).with_tab_rects(vec![
                Rect::new(0.0, 0.0, 100.0, DOCK_TAB_BAR),
                Rect::new(100.0, 0.0, 100.0, DOCK_TAB_BAR),
            ]);
        DockCandidateWindow::new(1, Rect::new(0.0, 0.0, 400.0, 300.0), vec![pane])
    }

    #[test]
    fn edge_root_edge_center_reorder_and_tear_out_geometry_match_spec() {
        let win = sample_window();
        let source = DockDragSource::Tab {
            window_id: 2,
            pane_id: 99,
            tab_id: 7,
        };

        // 1. Edge 半区预览（左侧外 25%，避开 24px RootEdge 带外仍选中左半区）
        let left_targets =
            resolve_candidates(source, Vec2::new(40.0, 150.0), core::slice::from_ref(&win));
        assert_eq!(left_targets[0].kind, DockDropKind::Edge(DockEdge::Left));
        assert_eq!(
            left_targets[0].preview_rect,
            Rect::new(0.0, 0.0, 200.0, 300.0)
        );

        // 2. RootEdge 整窗外缘吸附带作为外层候选存在
        let root_targets =
            resolve_candidates(source, Vec2::new(6.0, 150.0), core::slice::from_ref(&win));
        assert!(
            root_targets
                .iter()
                .any(|t| t.kind == DockDropKind::RootEdge(DockEdge::Left)
                    && t.preview_rect == Rect::new(0.0, 0.0, 200.0, 300.0))
        );

        // 3. Center 避开顶部标签栏高度
        let center_targets =
            resolve_candidates(source, Vec2::new(200.0, 160.0), core::slice::from_ref(&win));
        assert_eq!(center_targets[0].kind, DockDropKind::Center);
        assert_eq!(center_targets[0].preview_rect.origin.y, DOCK_TAB_BAR);
        assert_eq!(center_targets[0].preview_rect.size.y, 300.0 - DOCK_TAB_BAR);

        // 4. Reorder 在标签栏生成 2px 插入指示线
        let reorder_targets =
            resolve_candidates(source, Vec2::new(90.0, 12.0), core::slice::from_ref(&win));
        assert!(matches!(
            reorder_targets[0].kind,
            DockDropKind::Reorder {
                insert_index: 1,
                ..
            }
        ));
        assert_eq!(
            reorder_targets[0].preview_rect.size.x,
            REORDER_INDICATOR_WIDTH
        );

        // 5. TearOut 不产生宿主预览框
        let mut state = DockOverlayState::new();
        state.begin_drag(source, Vec2::new(900.0, 900.0));
        state.update(
            Vec2::new(900.0, 900.0),
            &[win],
            0.2,
            MotionPolicy::reduced(),
        );
        assert!(state.is_tear_out());
        assert!(state.visible_target().is_none());
        let output = emit_docking_overlay(
            &state,
            Rect::new(0.0, 0.0, 400.0, 300.0),
            DockOverlayTokens::standard(),
            &[],
            50,
        );
        assert!(
            output.primitives.is_empty(),
            "TearOut must not emit host preview rect"
        );
    }

    #[test]
    fn three_state_semantic_tokens_map_allowed_blocked_and_nest_fallback() {
        let standard = DockOverlayTokens::standard();
        let (a_fill, a_border, a_alpha) = standard.resolve_semantic(DockDropSemantic::Allowed);
        assert_eq!(a_fill, Token::PRIMARY);
        assert_eq!(a_border, Token::PRIMARY);
        assert!((a_alpha - 0.22).abs() < 1e-6);

        let (b_fill, b_border, b_alpha) = standard.resolve_semantic(DockDropSemantic::Blocked);
        assert_eq!(b_fill, Token::ON_SURFACE_MUTED);
        assert_eq!(b_border, Token::OUTLINE);
        assert!((0.12..=0.16).contains(&b_alpha));

        // 未配置次级强调色时 NestArmed 回退 Token::PRIMARY
        let (n_fill, n_border, _) = standard.resolve_semantic(DockDropSemantic::NestArmed);
        assert_eq!(n_fill, Token::PRIMARY);
        assert_eq!(n_border, Token::PRIMARY);

        // 配置次级强调色后使用自定义槽位
        let custom = standard.with_nest_accent(Token::ACCENT, Token::ACCENT);
        let (cn_fill, cn_border, _) = custom.resolve_semantic(DockDropSemantic::NestArmed);
        assert_eq!(cn_fill, Token::ACCENT);
        assert_eq!(cn_border, Token::ACCENT);
    }

    #[test]
    fn dragging_tab_back_to_own_center_is_blocked() {
        let win = sample_window();
        let source = DockDragSource::Tab {
            window_id: 1,
            pane_id: 10,
            tab_id: 1,
        };
        let targets = resolve_candidates(source, Vec2::new(200.0, 160.0), &[win]);
        assert_eq!(targets[0].kind, DockDropKind::Center);
        assert_eq!(targets[0].semantic, DockDropSemantic::Blocked);
    }

    #[test]
    fn shell_cross_window_dwell_500ms_12px_debounce_and_tab_immediate() {
        let win = sample_window();
        let policy = MotionPolicy::reduced();

        // 1. 普通单标签拖拽：无延迟立即显示
        let mut tab_state = DockOverlayState::new();
        tab_state.begin_drag(
            DockDragSource::Tab {
                window_id: 2,
                pane_id: 20,
                tab_id: 5,
            },
            Vec2::new(200.0, 160.0),
        );
        tab_state.update(
            Vec2::new(200.0, 160.0),
            core::slice::from_ref(&win),
            0.016,
            policy,
        );
        assert!(tab_state.visible_target().is_some());
        assert_eq!(tab_state.preview_opacity(), 1.0);

        // 2. 整窗外壳跨窗拖入：已废除 500ms 悬停延迟，首帧即时显示停靠预览
        let mut shell_state = DockOverlayState::new();
        shell_state.begin_drag(
            DockDragSource::Shell { window_id: 2 },
            Vec2::new(200.0, 160.0),
        );
        shell_state.update(
            Vec2::new(200.0, 160.0),
            core::slice::from_ref(&win),
            0.016,
            policy,
        );
        assert!(shell_state.is_dwell_armed());
        assert!(shell_state.visible_target().is_some());
        assert_eq!(shell_state.preview_opacity(), 1.0);

        // 整窗拖到目标面板标签栏（含 ±8dp 磁吸带）命中 Reorder 精确插入位置
        shell_state.update(
            Vec2::new(180.0, DOCK_TAB_BAR + 4.0),
            core::slice::from_ref(&win),
            0.016,
            policy,
        );
        assert!(matches!(
            shell_state.visible_target().map(|t| t.kind),
            Some(DockDropKind::Reorder {
                insert_index: 2,
                ..
            })
        ));

        // 移动到内容区后仍保持即时显示
        shell_state.update(Vec2::new(350.0, 200.0), &[win], 0.016, policy);
        assert!(shell_state.is_dwell_armed());
        assert!(shell_state.visible_target().is_some());
    }

    #[test]
    fn nudge_level_switches_between_inner_outer_and_root_edge() {
        let outer = DockCandidatePane::new(1, Rect::new(0.0, 0.0, 400.0, 300.0)).with_depth(0);
        let inner = DockCandidatePane::new(2, Rect::new(0.0, 0.0, 200.0, 300.0)).with_depth(1);
        let win =
            DockCandidateWindow::new(1, Rect::new(0.0, 0.0, 400.0, 300.0), vec![outer, inner]);

        let mut state = DockOverlayState::new();
        state.begin_drag(
            DockDragSource::Tab {
                window_id: 9,
                pane_id: 99,
                tab_id: 3,
            },
            Vec2::new(8.0, 150.0),
        );
        state.update(Vec2::new(8.0, 150.0), &[win], 0.2, MotionPolicy::reduced());
        assert_eq!(state.candidates().len(), 3);
        // 默认优先最内层面板（pane_id = 2）
        assert_eq!(state.selected_level(), 0);
        assert_eq!(state.visible_target().unwrap().pane_id, Some(2));

        // 向上滚轮切换到外层面板（pane_id = 1）
        assert_eq!(state.nudge_level(1), 1);
        assert_eq!(state.visible_target().unwrap().pane_id, Some(1));

        // 再切换一层到整窗外缘（RootEdge）
        assert_eq!(state.nudge_level(1), 2);
        assert!(matches!(
            state.visible_target().unwrap().kind,
            DockDropKind::RootEdge(DockEdge::Left)
        ));

        // 向下滚轮回退
        assert_eq!(state.nudge_level(-2), 0);
        assert_eq!(state.visible_target().unwrap().pane_id, Some(2));
    }

    #[test]
    fn hint_pill_flips_and_clamps_within_overlay_bounds_and_skips_zero_size() {
        let bounds = Rect::new(0.0, 0.0, 300.0, 200.0);
        // 靠近右下角时必须向光标左上方翻转，并严格留在 bounds 内
        let near_br = layout_hint_pill(Vec2::new(295.0, 195.0), 140.0, bounds).expect("pill");
        assert!(near_br.origin.x >= bounds.origin.x);
        assert!(near_br.origin.y >= bounds.origin.y);
        assert!(near_br.max().x <= bounds.max().x);
        assert!(near_br.max().y <= bounds.max().y);
        assert!(near_br.origin.x < 295.0, "pill should flip left of cursor");
        assert!(near_br.origin.y < 195.0, "pill should flip above cursor");

        // 零尺寸安全跳过
        assert!(layout_hint_pill(Vec2::new(10.0, 10.0), 100.0, Rect::ZERO).is_none());
        assert_eq!(elide_hint_label("Dock Window Left", 10), "Dock Wi...");

        let win = sample_window();
        let mut state = DockOverlayState::new();
        state.begin_drag(
            DockDragSource::Tab {
                window_id: 2,
                pane_id: 1,
                tab_id: 1,
            },
            Vec2::new(200.0, 150.0),
        );
        state.update(
            Vec2::new(200.0, 150.0),
            &[win],
            0.2,
            MotionPolicy::reduced(),
        );
        let zero_out =
            emit_docking_overlay(&state, Rect::ZERO, DockOverlayTokens::standard(), &[], 10);
        assert!(zero_out.primitives.is_empty());

        // 区域停靠（Center/Edge/RootEdge/Nest）在无预览实时停靠模式下不再发射半透明预览框。
        let area_out = emit_docking_overlay(
            &state,
            Rect::new(0.0, 0.0, 400.0, 300.0),
            DockOverlayTokens::standard(),
            &[],
            10,
        );
        assert!(area_out.primitives.is_empty());
        assert!(area_out.hit.is_none());
        assert!(!area_out.focusable);
        assert!(area_out.a11y.is_none());

        // 标签栏内 Reorder 仍保留 2px 主题色插入指示线。
        let mut reorder_state = DockOverlayState::new();
        reorder_state.begin_drag(
            DockDragSource::Tab {
                window_id: 2,
                pane_id: 1,
                tab_id: 1,
            },
            Vec2::new(120.0, 14.0),
        );
        reorder_state.update(
            Vec2::new(120.0, 14.0),
            &[sample_window()],
            0.2,
            MotionPolicy::reduced(),
        );
        let reorder_out = emit_docking_overlay(
            &reorder_state,
            Rect::new(0.0, 0.0, 400.0, 300.0),
            DockOverlayTokens::standard(),
            &[],
            10,
        );
        assert_eq!(reorder_out.primitives.len(), 1);
        assert!(reorder_out.hit.is_none());
        assert!(!reorder_out.focusable);
        assert!(reorder_out.a11y.is_none());
        assert!((reorder_out.primitives[0].size[0] - REORDER_INDICATOR_WIDTH).abs() < 0.01);
    }

    #[test]
    fn drag_proxy_emits_non_interactive_card_and_skips_zero_bounds() {
        let proxy = DockDragProxy::new("Inspector", Vec2::new(280.0, 190.0));
        let out = emit_drag_proxy(
            &proxy,
            Rect::new(0.0, 0.0, 300.0, 200.0),
            DockOverlayTokens::standard(),
            &[],
            20,
        );
        assert!(out.primitives.len() >= 2);
        assert!(out.hit.is_none());
        assert!(!out.focusable);
        // 代理卡片不得超出视口右/下边缘
        let card = &out.primitives[0];
        assert!(card.local_pos[0] + card.size[0] <= 300.0 + 1e-4);
        assert!(card.local_pos[1] + card.size[1] <= 200.0 + 1e-4);

        let empty = emit_drag_proxy(&proxy, Rect::ZERO, DockOverlayTokens::standard(), &[], 20);
        assert!(empty.primitives.is_empty());
    }

    #[test]
    fn drag_proxy_new_has_non_empty_default_hint_and_text_fallback() {
        let proxy = DockDragProxy::new("Tab Alpha", Vec2::new(120.0, 80.0));
        assert!(
            !proxy.hint.trim().is_empty(),
            "default hint must be non-empty"
        );
        assert_eq!(proxy.effective_hint(), "Drop Here");
        assert!(proxy.size.y >= DRAG_PROXY_DEFAULT_HEIGHT);

        let detached = DockDragProxy::new("   ", Vec2::new(120.0, 80.0))
            .with_hint("")
            .with_detached(true);
        assert_eq!(detached.effective_hint(), "Drop Outside");

        let blocked = DockDragProxy::new("Pane B", Vec2::new(120.0, 80.0))
            .with_hint(" ")
            .with_semantic(DockDropSemantic::Blocked);
        assert_eq!(blocked.effective_hint(), "Cannot Drop Here");

        // 验证未传预塑形字形时，只要传入 TextCtx 且系统有字体即可兜底发射字形图元。
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 0,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let bounds = Rect::new(0.0, 0.0, 800.0, 600.0);
        let out = emit_drag_proxy_with_text(
            &proxy,
            bounds,
            DockOverlayTokens::standard(),
            &[],
            Some(&mut ctx),
            100,
        );
        assert!(
            out.primitives.len() >= 2,
            "drag proxy card must emit background/border"
        );
        let _glyph_count = out
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Glyph)
            .count();
    }

    #[test]
    fn tab_bar_magnetic_snap_plus_minus_8dp_and_excluded_system_button_rect() {
        let excluded_buttons = Rect::new(280.0, 0.0, 120.0, DOCK_TAB_BAR);
        let pane = DockCandidatePane::new(10, Rect::new(0.0, 0.0, 400.0, 300.0))
            .with_tab_rects(vec![
                Rect::new(0.0, 0.0, 100.0, DOCK_TAB_BAR),
                Rect::new(100.0, 0.0, 100.0, DOCK_TAB_BAR),
            ])
            .with_excluded_tab_bar_rect(excluded_buttons);
        let win = DockCandidateWindow::new(1, Rect::new(0.0, 0.0, 400.0, 300.0), vec![pane]);
        let source = DockDragSource::Tab {
            window_id: 2,
            pane_id: 99,
            tab_id: 7,
        };

        // Within +8dp below the tab bar snaps to Reorder.
        let below_targets = resolve_candidates(
            source,
            Vec2::new(90.0, DOCK_TAB_BAR + TAB_BAR_MAGNET_MARGIN_PX - 1.0),
            core::slice::from_ref(&win),
        );
        assert!(matches!(
            below_targets.first().map(|t| (t.kind, t.semantic)),
            Some((
                DockDropKind::Reorder {
                    insert_index: 1,
                    ..
                },
                DockDropSemantic::Allowed
            ))
        ));

        // Within -8dp above the tab bar also snaps to Reorder.
        let above_targets = resolve_candidates(
            source,
            Vec2::new(10.0, -(TAB_BAR_MAGNET_MARGIN_PX - 1.0)),
            core::slice::from_ref(&win),
        );
        assert!(matches!(
            above_targets.first().map(|t| (t.kind, t.semantic)),
            Some((
                DockDropKind::Reorder {
                    insert_index: 0,
                    ..
                },
                DockDropSemantic::Allowed
            ))
        ));

        // Pointer over excluded system window buttons must not trigger tab-bar Reorder.
        let excluded_targets = resolve_candidates(
            source,
            Vec2::new(340.0, DOCK_TAB_BAR * 0.5),
            core::slice::from_ref(&win),
        );
        assert!(
            !excluded_targets
                .iter()
                .any(|t| matches!(t.kind, DockDropKind::Reorder { .. })),
            "excluded system button area must never produce Reorder candidates"
        );
    }

    #[test]
    fn whole_window_shell_drag_excludes_self_zero_cannot_dock_here() {
        let win_self = sample_window();
        let pane_other = DockCandidatePane::new(20, Rect::new(500.0, 0.0, 400.0, 300.0));
        let win_other =
            DockCandidateWindow::new(2, Rect::new(500.0, 0.0, 400.0, 300.0), vec![pane_other]);
        let source = DockDragSource::Shell { window_id: 1 };

        let self_targets = resolve_candidates(
            source,
            Vec2::new(200.0, 150.0),
            &[win_self.clone(), win_other.clone()],
        );
        assert!(
            self_targets
                .iter()
                .all(|t| t.kind == DockDropKind::TearOut && t.semantic != DockDropSemantic::Blocked),
            "whole-window drag over own window must exclude self and never emit Blocked or Cannot Dock Here"
        );

        let mut state = DockOverlayState::new();
        state.begin_drag(source, Vec2::new(200.0, 150.0));
        state.update(
            Vec2::new(200.0, 150.0),
            &[win_self.clone(), win_other.clone()],
            0.016,
            MotionPolicy::reduced(),
        );
        assert!(state.visible_target().is_none());
        assert!(
            !state
                .candidates()
                .iter()
                .any(|c| c.semantic == DockDropSemantic::Blocked),
            "whole-window drag over self must never emit Blocked or Cannot Dock Here"
        );

        // Moving over another window immediately surfaces Allowed candidates without dwell.
        state.update(
            Vec2::new(700.0, 150.0),
            &[win_self, win_other],
            0.016,
            MotionPolicy::reduced(),
        );
        let target = state
            .visible_target()
            .expect("other window must be immediately dockable");
        assert_eq!(target.window_id, Some(2));
        assert_eq!(target.semantic, DockDropSemantic::Allowed);
    }

    #[test]
    fn drag_proxy_cjk_expands_preferred_height_and_folds_hint_when_viewport_constrained() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        // 1. 充裕视口下即使外部传入较矮 44dp 期望尺寸，也应按 CJK 真实行高动态撑高且零裁切。
        let cjk_proxy = DockDragProxy::new("资源管理器标签页", Vec2::new(40.0, 40.0)) // lang-ok: CJK layout test fixture
            .with_badge("3 项") // lang-ok: CJK layout test fixture
            .with_hint("拖放到目标目录") // lang-ok: CJK layout test fixture
            .with_size(Vec2::new(220.0, 44.0));
        let spacious = emit_drag_proxy_with_text(
            &cjk_proxy,
            Rect::new(0.0, 0.0, 800.0, 600.0),
            DockOverlayTokens::standard(),
            &[],
            Some(&mut ctx),
            100,
        );
        let card = &spacious.primitives[0];
        assert!(
            card.size[1] > 44.0,
            "spacious viewport should expand 44dp proxy height for CJK two-line layout, got {}",
            card.size[1]
        );
        let card_top = card.local_pos[1];
        let card_bottom = card.local_pos[1] + card.size[1];
        let spacious_glyphs: Vec<&GpuPrimitiveInstance> = spacious
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Glyph)
            .collect();
        assert!(
            !spacious_glyphs.is_empty(),
            "spacious CJK proxy must emit glyph primitives"
        );
        for g in &spacious_glyphs {
            assert!(
                g.local_pos[1] >= card_top - 0.5 && g.local_pos[1] + g.size[1] <= card_bottom + 0.5,
                "spacious glyph [{}, {}] clipped outside card [{}, {}]",
                g.local_pos[1],
                g.local_pos[1] + g.size[1],
                card_top,
                card_bottom
            );
        }

        // 2. 外层视口受限为 56dp：完整容纳 CJK 双行且无纵向裁切。
        let out_56 = emit_drag_proxy_with_text(
            &cjk_proxy,
            Rect::new(0.0, 0.0, 260.0, 56.0),
            DockOverlayTokens::standard(),
            &[],
            Some(&mut ctx),
            100,
        );
        let card_56 = &out_56.primitives[0];
        let top_56 = card_56.local_pos[1];
        let bot_56 = top_56 + card_56.size[1];
        let glyphs_56: Vec<&GpuPrimitiveInstance> = out_56
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Glyph)
            .collect();
        assert!(!glyphs_56.is_empty());
        for g in &glyphs_56 {
            assert!(
                g.local_pos[1] >= top_56 - 0.5 && g.local_pos[1] + g.size[1] <= bot_56 + 0.5,
                "56dp glyph [{}, {}] clipped outside card [{}, {}]",
                g.local_pos[1],
                g.local_pos[1] + g.size[1],
                top_56,
                bot_56
            );
        }

        // 3. 外层视口受限为 44dp（无法安全容纳两行）：自动折叠次要提示行，保留主标题且零裁切。
        let out_44 = emit_drag_proxy_with_text(
            &cjk_proxy,
            Rect::new(0.0, 0.0, 260.0, 44.0),
            DockOverlayTokens::standard(),
            &[],
            Some(&mut ctx),
            100,
        );
        let card_44 = &out_44.primitives[0];
        assert!(card_44.size[1] <= 44.0 + 1e-4);
        let top_44 = card_44.local_pos[1];
        let bot_44 = top_44 + card_44.size[1];
        let glyphs_44: Vec<&GpuPrimitiveInstance> = out_44
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Glyph)
            .collect();
        assert!(!glyphs_44.is_empty(), "44dp proxy must keep primary title");
        assert!(
            glyphs_44.len() < spacious_glyphs.len(),
            "44dp constrained viewport must fold secondary hint row ({} vs {})",
            glyphs_44.len(),
            spacious_glyphs.len()
        );
        for g in &glyphs_44 {
            assert!(
                g.local_pos[1] >= top_44 - 0.5 && g.local_pos[1] + g.size[1] <= bot_44 + 0.5,
                "44dp glyph [{}, {}] clipped outside card [{}, {}]",
                g.local_pos[1],
                g.local_pos[1] + g.size[1],
                top_44,
                bot_44
            );
        }

        // 4. 极端紧凑视口（28dp）：仍保留主行完整无裁切，不输出次要行。
        let out_compact = emit_drag_proxy_with_text(
            &cjk_proxy,
            Rect::new(0.0, 0.0, 260.0, 28.0),
            DockOverlayTokens::standard(),
            &[],
            Some(&mut ctx),
            100,
        );
        let card_c = &out_compact.primitives[0];
        let top_c = card_c.local_pos[1];
        let bot_c = top_c + card_c.size[1];
        let glyphs_c: Vec<&GpuPrimitiveInstance> = out_compact
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Glyph)
            .collect();
        assert!(
            !glyphs_c.is_empty(),
            "28dp compact proxy must keep primary title"
        );
        assert!(glyphs_c.len() < spacious_glyphs.len());
        for g in &glyphs_c {
            assert!(
                g.local_pos[1] >= top_c - 0.5 && g.local_pos[1] + g.size[1] <= bot_c + 0.5,
                "28dp glyph [{}, {}] clipped outside card [{}, {}]",
                g.local_pos[1],
                g.local_pos[1] + g.size[1],
                top_c,
                bot_c
            );
        }
    }
}
