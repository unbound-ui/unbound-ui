//! 可复用拖拽悬浮面板框架原语（`FloatingPanelFrame`，`#2785`）。
//!
//! 统一封装悬浮工具面板的通用几何、拖拽、防误触、降级与无障碍契约：
//! - **视口边界夹紧（[`clamp_floating_offset`]）**：结合视口尺寸、四边安全区与外边距防越界；
//! - **指针捕获拖拽**：拖拽期间抑制文本选中（[`FloatingPanelFrameState::suppress_text_selection`]）、
//!   自动忽略关闭按钮热区误触，并将亚克力/毛玻璃表面临时降级为不透明纯色（`SurfaceStyle::Solid`）以保帧率；
//! - **宽屏双栏 / 窄屏手风琴单栏自适应折行（[`FloatingPanelLayoutMode`]）**；
//! - **`×` / `Esc` 关闭与焦点回退（`previous_focus`）**。

use accesskit::Role;
use serde::{Deserialize, Serialize};
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_theme::{SurfaceStyle, Token};

use crate::WidgetOutput;
use crate::ergonomics::{AlignX, AlignY, TextCtx};
use crate::primitive::{glyphs, outlined};
use crate::surface_chrome::{OverlayElevationTier, SurfaceChrome, SurfaceOverride};
use crate::switch::CONTROL_LAYER;

/// 默认悬浮面板宽度（逻辑像素）。
pub const DEFAULT_FLOATING_PANEL_WIDTH: f32 = 320.0;
/// 默认悬浮面板高度（逻辑像素）。
pub const DEFAULT_FLOATING_PANEL_HEIGHT: f32 = 420.0;
/// 默认悬浮视口外边距（逻辑像素）。
pub const DEFAULT_FLOATING_MARGIN: f32 = 12.0;
/// 默认标题栏高度（逻辑像素）。
pub const FLOATING_PANEL_HEADER_HEIGHT: f32 = 36.0;
/// 默认关闭按钮边长（逻辑像素）。
pub const FLOATING_PANEL_CLOSE_BUTTON_SIZE: f32 = 24.0;
/// 默认面板圆角（对齐 WinUI `OverlayCornerRadius = 8`）。
pub const FLOATING_PANEL_RADIUS: f32 = 8.0;
/// 默认宽屏双栏与窄屏手风琴单栏切换断点（逻辑像素）。
pub const DEFAULT_FLOATING_TWO_COLUMN_BREAKPOINT: f32 = 560.0;

/// 逻辑像素视口尺寸。
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ViewportSize {
    /// 视口宽度。
    pub width: f32,
    /// 视口高度。
    pub height: f32,
}

impl ViewportSize {
    /// 构造视口尺寸。
    #[must_use]
    pub const fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }
}

/// 视口四边安全区留白（如标题栏、状态栏或系统避让区）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SafeInsets {
    /// 顶部安全区。
    pub top: f32,
    /// 右侧安全区。
    pub right: f32,
    /// 底部安全区。
    pub bottom: f32,
    /// 左侧安全区。
    pub left: f32,
}

impl SafeInsets {
    /// 零安全区常量。
    pub const ZERO: Self = Self {
        top: 0.0,
        right: 0.0,
        bottom: 0.0,
        left: 0.0,
    };

    /// 构造四边等宽安全区。
    #[must_use]
    pub const fn uniform(value: f32) -> Self {
        Self {
            top: value,
            right: value,
            bottom: value,
            left: value,
        }
    }
}

/// 悬浮面板相对视口左上角的拖拽偏移。
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FloatingOffset {
    /// 水平偏移（逻辑像素）。
    pub x: f32,
    /// 垂直偏移（逻辑像素）。
    pub y: f32,
}

impl FloatingOffset {
    /// 构造悬浮偏移。
    #[must_use]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

/// 悬浮面板位置钳制参数。
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FloatingPlacementConfig {
    /// 悬浮面板期望宽度。
    pub panel_width: f32,
    /// 悬浮面板期望高度。
    pub panel_height: f32,
    /// 视口安全区留白。
    pub safe_insets: SafeInsets,
    /// 安全区内的额外视觉边距。
    pub margin: f32,
}

impl Default for FloatingPlacementConfig {
    fn default() -> Self {
        Self {
            panel_width: DEFAULT_FLOATING_PANEL_WIDTH,
            panel_height: DEFAULT_FLOATING_PANEL_HEIGHT,
            safe_insets: SafeInsets::ZERO,
            margin: DEFAULT_FLOATING_MARGIN,
        }
    }
}

/// 将非有限或负值安全归一化为非负有限值。
#[must_use]
fn sanitize_non_negative(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

/// 按视口尺寸、安全区与面板尺寸钳制悬浮面板拖拽偏移。
///
/// 当视口小于「面板尺寸 + 安全区 + 边距」时，安全回退到左/上安全起点而不产生 `clamp` panic。
#[must_use]
pub fn clamp_floating_offset(
    offset: FloatingOffset,
    viewport: ViewportSize,
    config: &FloatingPlacementConfig,
) -> FloatingOffset {
    let vp_w = sanitize_non_negative(viewport.width);
    let vp_h = sanitize_non_negative(viewport.height);
    let panel_w = sanitize_non_negative(config.panel_width);
    let panel_h = sanitize_non_negative(config.panel_height);
    let margin = sanitize_non_negative(config.margin);

    let min_x = sanitize_non_negative(config.safe_insets.left) + margin;
    let min_y = sanitize_non_negative(config.safe_insets.top) + margin;
    let right_limit = vp_w - sanitize_non_negative(config.safe_insets.right) - margin - panel_w;
    let bottom_limit = vp_h - sanitize_non_negative(config.safe_insets.bottom) - margin - panel_h;

    let max_x = right_limit.max(min_x);
    let max_y = bottom_limit.max(min_y);

    let raw_x = if offset.x.is_finite() {
        offset.x
    } else {
        min_x
    };
    let raw_y = if offset.y.is_finite() {
        offset.y
    } else {
        min_y
    };

    FloatingOffset::new(raw_x.clamp(min_x, max_x), raw_y.clamp(min_y, max_y))
}

/// 悬浮面板内容区响应式布局模式（宽屏双栏 vs 窄屏手风琴单栏）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FloatingPanelLayoutMode {
    /// 宽屏双栏并排布局。
    WideTwoColumn,
    /// 窄屏手风琴单栏垂直折叠布局。
    NarrowAccordion,
}

/// 悬浮面板内容区计算结果（区分宽屏双栏与窄屏手风琴单栏）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct FloatingPanelContentLayout {
    /// 当前生效的布局模式。
    pub mode: FloatingPanelLayoutMode,
    /// 主内容区矩形（宽屏左栏 / 窄屏主区段）。
    pub primary: Rect,
    /// 次内容区矩形（宽屏右栏 / 窄屏次区段）。
    pub secondary: Rect,
}

/// 推导悬浮面板标题栏拖拽句柄的稳定子控件节点键。
#[must_use]
pub const fn floating_panel_drag_handle_node(panel_key: u64) -> u64 {
    panel_key.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x4650_4452_4147
}

/// 推导悬浮面板关闭按钮的稳定子控件节点键。
#[must_use]
pub const fn floating_panel_close_button_node(panel_key: u64) -> u64 {
    panel_key.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x4650_434C_4F53
}

/// 悬浮面板向外发出的语义事件。
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum FloatingPanelEvent {
    /// 开始拖拽标题栏（进入指针捕获、禁止选字与实心表面降级）。
    DragStarted {
        /// 捕获指针标识。
        pointer_id: u64,
    },
    /// 拖拽移动产生新的已夹紧偏移。
    Moved {
        /// 夹紧后的面板偏移。
        offset: FloatingOffset,
    },
    /// 拖拽结束（释放指针捕获并恢复毛玻璃表面）。
    DragEnded {
        /// 最终夹紧偏移。
        offset: FloatingOffset,
    },
    /// 通过 `×` 或 `Esc` 关闭面板，携带打开前待归还的焦点标识。
    Closed {
        /// 打开面板前保存的焦点目标键。
        restore_focus: Option<u64>,
    },
}

/// 悬浮面板框架纯描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct FloatingPanelFrameDesc {
    /// 面板标题文本。
    pub title: String,
    /// 可选模式徽标文本（如「悬浮」/「Floating」）。
    pub badge: Option<String>,
    /// 关闭按钮无障碍名称。
    pub close_label: String,
    /// 标题栏拖拽句柄无障碍名称。
    pub drag_handle_label: String,
    /// 标题栏高度（逻辑像素）。
    pub header_height: f32,
    /// 宽屏双栏与窄屏手风琴单栏的切换断点（逻辑像素）。
    pub two_column_breakpoint: f32,
    /// 宽屏双栏时主栏占比（默认 `0.55`）。
    pub primary_column_ratio: f32,
    /// 双栏或区段间距（逻辑像素）。
    pub section_gap: f32,
    /// 面板基础绘制深度键。
    pub z: u16,
    /// 可选静止态表面覆写；拖拽期间无论此项为何，均自动降级为不透明纯色 `SurfaceStyle::Solid` 以保帧率。
    pub surface_override: Option<SurfaceOverride>,
}

impl FloatingPanelFrameDesc {
    /// 构造带标题的默认悬浮面板框架描述符。
    #[must_use]
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            badge: None,
            close_label: "Close".to_owned(),
            drag_handle_label: "Drag panel".to_owned(),
            header_height: FLOATING_PANEL_HEADER_HEIGHT,
            two_column_breakpoint: DEFAULT_FLOATING_TWO_COLUMN_BREAKPOINT,
            primary_column_ratio: 0.55,
            section_gap: 8.0,
            z: 820,
            surface_override: None,
        }
    }

    /// 设置可选模式徽标。
    #[must_use]
    pub fn with_badge(mut self, badge: impl Into<String>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    /// 设置关闭按钮本地化无障碍标签。
    #[must_use]
    pub fn with_close_label(mut self, label: impl Into<String>) -> Self {
        self.close_label = label.into();
        self
    }

    /// 设置拖拽句柄本地化无障碍标签。
    #[must_use]
    pub fn with_drag_handle_label(mut self, label: impl Into<String>) -> Self {
        self.drag_handle_label = label.into();
        self
    }

    /// 覆写宽屏双栏与窄屏手风琴单栏的切换断点。
    #[must_use]
    pub const fn with_two_column_breakpoint(mut self, breakpoint: f32) -> Self {
        self.two_column_breakpoint = breakpoint;
        self
    }

    /// 覆写静止态局部表面材质。
    #[must_use]
    pub const fn with_surface_override(mut self, surface_override: SurfaceOverride) -> Self {
        self.surface_override = Some(surface_override);
        self
    }

    /// 根据可用宽度判定当前处于宽屏双栏还是窄屏手风琴单栏模式。
    #[must_use]
    pub fn resolve_layout_mode(&self, available_width: f32) -> FloatingPanelLayoutMode {
        let bp = if self.two_column_breakpoint.is_finite() {
            self.two_column_breakpoint.max(1.0)
        } else {
            DEFAULT_FLOATING_TWO_COLUMN_BREAKPOINT
        };
        if available_width.is_finite() && available_width >= bp {
            FloatingPanelLayoutMode::WideTwoColumn
        } else {
            FloatingPanelLayoutMode::NarrowAccordion
        }
    }

    /// 计算标题栏矩形。
    #[must_use]
    pub fn header_rect(&self, panel_rect: Rect) -> Rect {
        Rect::new(
            panel_rect.origin.x,
            panel_rect.origin.y,
            panel_rect.size.x,
            self.header_height.clamp(24.0, panel_rect.size.y.max(0.0)),
        )
    }

    /// 计算关闭按钮热区矩形（位于标题栏右侧，严格独立于拖拽热区）。
    #[must_use]
    pub fn close_button_rect(&self, panel_rect: Rect) -> Rect {
        let header = self.header_rect(panel_rect);
        let btn_size = FLOATING_PANEL_CLOSE_BUTTON_SIZE
            .min(header.size.y)
            .min(header.size.x);
        Rect::new(
            (header.max().x - btn_size - 6.0).max(header.origin.x),
            header.origin.y + (header.size.y - btn_size) * 0.5,
            btn_size,
            btn_size,
        )
    }

    /// 计算标题栏可拖拽热区矩形（显式排除关闭按钮区域以防误触）。
    #[must_use]
    pub fn drag_handle_rect(&self, panel_rect: Rect) -> Rect {
        let header = self.header_rect(panel_rect);
        let close = self.close_button_rect(panel_rect);
        let width = (close.origin.x - header.origin.x - 4.0).max(0.0);
        Rect::new(header.origin.x, header.origin.y, width, header.size.y)
    }

    /// 计算标题栏下方的内容区矩形。
    #[must_use]
    pub fn content_rect(&self, panel_rect: Rect) -> Rect {
        let header = self.header_rect(panel_rect);
        Rect::new(
            panel_rect.origin.x,
            header.max().y,
            panel_rect.size.x,
            (panel_rect.size.y - header.size.y).max(0.0),
        )
    }

    /// 计算宽屏双栏 / 窄屏手风琴单栏的内容子区矩形。
    #[must_use]
    pub fn resolve_content_layout(
        &self,
        panel_rect: Rect,
        active_accordion_section: usize,
    ) -> FloatingPanelContentLayout {
        let content = self.content_rect(panel_rect);
        let gap = self.section_gap.max(0.0);
        match self.resolve_layout_mode(content.size.x) {
            FloatingPanelLayoutMode::WideTwoColumn => {
                let ratio = self.primary_column_ratio.clamp(0.25, 0.75);
                let avail_w = (content.size.x - gap).max(0.0);
                let primary_w = avail_w * ratio;
                let secondary_w = (avail_w - primary_w).max(0.0);
                FloatingPanelContentLayout {
                    mode: FloatingPanelLayoutMode::WideTwoColumn,
                    primary: Rect::new(
                        content.origin.x,
                        content.origin.y,
                        primary_w,
                        content.size.y,
                    ),
                    secondary: Rect::new(
                        content.origin.x + primary_w + gap,
                        content.origin.y,
                        secondary_w,
                        content.size.y,
                    ),
                }
            }
            FloatingPanelLayoutMode::NarrowAccordion => {
                let header_strip = 32.0_f32.min(content.size.y * 0.35);
                let expanded_h = (content.size.y - header_strip - gap).max(0.0);
                let (primary, secondary) = if active_accordion_section == 0 {
                    (
                        Rect::new(
                            content.origin.x,
                            content.origin.y,
                            content.size.x,
                            expanded_h,
                        ),
                        Rect::new(
                            content.origin.x,
                            content.origin.y + expanded_h + gap,
                            content.size.x,
                            header_strip,
                        ),
                    )
                } else {
                    (
                        Rect::new(
                            content.origin.x,
                            content.origin.y,
                            content.size.x,
                            header_strip,
                        ),
                        Rect::new(
                            content.origin.x,
                            content.origin.y + header_strip + gap,
                            content.size.x,
                            expanded_h,
                        ),
                    )
                };
                FloatingPanelContentLayout {
                    mode: FloatingPanelLayoutMode::NarrowAccordion,
                    primary,
                    secondary,
                }
            }
        }
    }
}

/// 拖拽期间的瞬态指针捕获上下文。
#[derive(Copy, Clone, Debug, PartialEq)]
struct DragSession {
    pointer_id: u64,
    start_pointer: Vec2,
    start_offset: FloatingOffset,
}

/// 悬浮面板框架实时交互状态（含拖拽捕获、防选字、降级门控、手风琴折行与焦点回退）。
#[derive(Clone, Debug, PartialEq)]
pub struct FloatingPanelFrameState {
    /// 面板当前是否打开。
    pub open: bool,
    /// 当前悬浮偏移。
    pub offset: FloatingOffset,
    /// 窄屏手风琴单栏下当前展开的区段下标（`0` 主区段 / `1` 次区段）。
    pub active_accordion_section: usize,
    /// 打开面板前保存的待归还焦点键。
    previous_focus: Option<u64>,
    /// 当前活跃的指针捕获拖拽会话（非 `None` 时启用防选字与不透明纯色降级）。
    drag: Option<DragSession>,
}

impl Default for FloatingPanelFrameState {
    fn default() -> Self {
        Self::new()
    }
}

impl FloatingPanelFrameState {
    /// 创建默认关闭态的悬浮面板状态。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            open: false,
            offset: FloatingOffset::new(DEFAULT_FLOATING_MARGIN, DEFAULT_FLOATING_MARGIN),
            active_accordion_section: 0,
            previous_focus: None,
            drag: None,
        }
    }

    /// 打开悬浮面板并保存待归还焦点目标。
    pub fn open(&mut self, previous_focus: Option<u64>) {
        if !self.open || self.previous_focus.is_none() {
            self.previous_focus = previous_focus;
        }
        self.open = true;
    }

    /// 关闭悬浮面板、清理拖拽捕获，并取出待归还焦点目标。
    pub fn close(&mut self) -> Option<FloatingPanelEvent> {
        if !self.open {
            return None;
        }
        self.open = false;
        self.drag = None;
        Some(FloatingPanelEvent::Closed {
            restore_focus: self.previous_focus.take(),
        })
    }

    /// 处理 `Esc` 键关闭（先中止进行中的拖拽，再关闭面板并归还焦点）。
    pub fn handle_escape(&mut self) -> Option<FloatingPanelEvent> {
        if !self.open {
            return None;
        }
        self.close()
    }

    /// 处理关闭按钮点击并归还焦点。
    pub fn handle_close_click(&mut self) -> Option<FloatingPanelEvent> {
        self.close()
    }

    /// 返回当前是否正在指针捕获拖拽中。
    #[must_use]
    pub const fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// 拖拽期间是否应抑制页面与面板内部文本选择（防选字契约）。
    #[must_use]
    pub const fn suppress_text_selection(&self) -> bool {
        self.drag.is_some()
    }

    /// 返回当前生效的表面材质覆写：拖拽期间强制降级为不透明纯色 `SurfaceStyle::Solid` 以保帧率。
    #[must_use]
    pub const fn effective_surface_override(
        &self,
        desc: &FloatingPanelFrameDesc,
    ) -> Option<SurfaceOverride> {
        if self.drag.is_some() {
            Some(SurfaceOverride::Style(SurfaceStyle::Solid))
        } else {
            desc.surface_override
        }
    }

    /// 返回当前已保存的待归还焦点目标。
    #[must_use]
    pub const fn previous_focus(&self) -> Option<u64> {
        self.previous_focus
    }

    /// 切换窄屏手风琴单栏当前激活区段。
    pub fn set_active_accordion_section(&mut self, section: usize) {
        self.active_accordion_section = section.min(1);
    }

    /// 计算当前悬浮偏移与配置对应的面板屏幕矩形。
    #[must_use]
    pub fn panel_rect(&self, config: &FloatingPlacementConfig) -> Rect {
        Rect::new(
            self.offset.x,
            self.offset.y,
            sanitize_non_negative(config.panel_width),
            sanitize_non_negative(config.panel_height),
        )
    }

    /// 在视口变化后立即重新夹紧悬浮偏移。
    pub fn clamp_to_viewport(
        &mut self,
        viewport: ViewportSize,
        config: &FloatingPlacementConfig,
    ) -> FloatingOffset {
        self.offset = clamp_floating_offset(self.offset, viewport, config);
        self.offset
    }

    /// 处理指针按下：仅在命中标题栏拖拽热区且未命中关闭按钮时启动指针捕获拖拽。
    pub fn on_pointer_down(
        &mut self,
        pointer_id: u64,
        pos: Vec2,
        desc: &FloatingPanelFrameDesc,
        config: &FloatingPlacementConfig,
    ) -> Option<FloatingPanelEvent> {
        if !self.open {
            return None;
        }
        let panel_rect = self.panel_rect(config);
        let close_rect = desc.close_button_rect(panel_rect);
        if close_rect.contains_point(pos) {
            return None;
        }
        let drag_rect = desc.drag_handle_rect(panel_rect);
        if !drag_rect.contains_point(pos) {
            return None;
        }
        self.drag = Some(DragSession {
            pointer_id,
            start_pointer: pos,
            start_offset: self.offset,
        });
        Some(FloatingPanelEvent::DragStarted { pointer_id })
    }

    /// 处理拖拽移动：按当前指针增量实时更新偏移并经 [`clamp_floating_offset`] 夹紧在视口安全区内。
    pub fn on_pointer_move(
        &mut self,
        pointer_id: u64,
        pos: Vec2,
        viewport: ViewportSize,
        config: &FloatingPlacementConfig,
    ) -> Option<FloatingPanelEvent> {
        let session = self.drag?;
        if session.pointer_id != pointer_id {
            return None;
        }
        let raw = FloatingOffset::new(
            session.start_offset.x + (pos.x - session.start_pointer.x),
            session.start_offset.y + (pos.y - session.start_pointer.y),
        );
        self.offset = clamp_floating_offset(raw, viewport, config);
        Some(FloatingPanelEvent::Moved {
            offset: self.offset,
        })
    }

    /// 处理指针抬起/取消：释放捕获并恢复正常表面材质。
    pub fn on_pointer_up(&mut self, pointer_id: u64) -> Option<FloatingPanelEvent> {
        let session = self.drag?;
        if session.pointer_id != pointer_id {
            return None;
        }
        self.drag = None;
        Some(FloatingPanelEvent::DragEnded {
            offset: self.offset,
        })
    }
}

/// 发射悬浮面板框架外壳、标题栏拖拽热区与独立关闭按钮（拖拽期间自动降级为不透明纯色表面）。
#[must_use]
pub fn emit_floating_panel_frame(
    panel_key: u64,
    panel_rect: Rect,
    desc: &FloatingPanelFrameDesc,
    state: &FloatingPanelFrameState,
    text_ctx: &mut TextCtx<'_>,
) -> WidgetOutput {
    if !state.open || panel_rect.size.x <= 0.0 || panel_rect.size.y <= 0.0 {
        return WidgetOutput::default();
    }
    let mut primitives = Vec::with_capacity(20);
    let mut payloads = Vec::with_capacity(16);
    let mut sub_hits = Vec::with_capacity(2);
    let mut sub_a11y = Vec::with_capacity(2);

    let panel_chrome = SurfaceChrome::overlay(panel_rect, desc.z)
        .with_radius(FLOATING_PANEL_RADIUS)
        .with_elevation(OverlayElevationTier::Flyout)
        .with_override_opt(state.effective_surface_override(desc));

    let header_rect = desc.header_rect(panel_rect);
    let close_rect = desc.close_button_rect(panel_rect);
    let drag_rect = desc.drag_handle_rect(panel_rect);
    let content_z = desc.z.saturating_add(1);

    // 标题栏底部分割线。
    primitives.push(outlined(
        Rect::new(
            header_rect.origin.x,
            (header_rect.max().y - 1.0).max(header_rect.origin.y),
            header_rect.size.x,
            1.0,
        ),
        0.0,
        Token::OUTLINE,
        Token::NONE,
        0.0,
        0.0,
        content_z,
    ));

    // 标题文本与可选徽标。
    let title_left = drag_rect.origin.x + 12.0;
    let title_max_w = (drag_rect.max().x - title_left - 6.0).max(0.0);
    if title_max_w > 0.0 && !desc.title.is_empty() {
        let fitted = text_ctx.ellipsize_line(&desc.title, 13.0, 600, title_max_w);
        if !fitted.is_empty() {
            let quads = text_ctx.shape_line(
                &fitted,
                Rect::new(
                    title_left,
                    header_rect.origin.y,
                    title_max_w,
                    header_rect.size.y,
                ),
                13.0,
                600,
                AlignX::Left,
                AlignY::Middle,
            );
            glyphs(
                &quads,
                Token::TEXT_PRIMARY,
                content_z,
                &mut primitives,
                &mut payloads,
            );
        }
    }

    // 标题栏拖拽热区（拖拽中显示 Grabbing 光标，闲置显示 Grab 光标；严格排除关闭按钮区域）。
    let drag_node = floating_panel_drag_handle_node(panel_key);
    if drag_rect.size.x > 0.0 && drag_rect.size.y > 0.0 {
        sub_hits.push(
            HitRegion::new(drag_node, CONTROL_LAYER, u32::from(content_z), drag_rect).with_cursor(
                if state.is_dragging() {
                    CursorKind::Grabbing
                } else {
                    CursorKind::Grab
                },
            ),
        );
        sub_a11y.push((
            drag_node,
            A11yNode::new(Role::Group, desc.drag_handle_label.clone(), drag_rect)
                .with_focusable(false),
        ));
    }

    // 独立关闭按钮（×）。
    let close_node = floating_panel_close_button_node(panel_key);
    let close_z = content_z.saturating_add(1);
    primitives.push(outlined(
        close_rect,
        4.0,
        Token::CONTROL_FILL,
        Token::NONE,
        0.0,
        0.0,
        close_z,
    ));
    let close_quads =
        text_ctx.shape_line("×", close_rect, 14.0, 500, AlignX::Center, AlignY::Middle);
    glyphs(
        &close_quads,
        Token::TEXT_PRIMARY,
        close_z,
        &mut primitives,
        &mut payloads,
    );
    sub_hits.push(
        HitRegion::new(close_node, CONTROL_LAYER, u32::from(close_z), close_rect)
            .with_shape(Shape::Rounded {
                radii: [4.0; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer),
    );
    sub_a11y.push((
        close_node,
        A11yNode::new(Role::Button, desc.close_label.clone(), close_rect)
            .clickable()
            .with_focusable(true),
    ));

    WidgetOutput {
        primitives,
        payloads,
        hit: None,
        a11y: Some(A11yNode::new(Role::Dialog, desc.title.clone(), panel_rect)),
        focusable: false,
        sub_hits: sub_hits.into(),
        sub_a11y: sub_a11y.into(),
        ..Default::default()
    }
    .with_surface(panel_chrome)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_floating_offset_respects_safe_insets_and_small_viewports() {
        let cfg = FloatingPlacementConfig {
            panel_width: 320.0,
            panel_height: 420.0,
            safe_insets: SafeInsets {
                top: 40.0,
                right: 16.0,
                bottom: 24.0,
                left: 8.0,
            },
            margin: 12.0,
        };
        let vp = ViewportSize::new(1280.0, 720.0);
        let clamped_neg = clamp_floating_offset(FloatingOffset::new(-50.0, -10.0), vp, &cfg);
        assert_eq!(clamped_neg, FloatingOffset::new(20.0, 52.0));

        let clamped_far = clamp_floating_offset(FloatingOffset::new(2000.0, 1500.0), vp, &cfg);
        assert_eq!(clamped_far, FloatingOffset::new(932.0, 264.0));

        // 视口小于面板尺寸时不 panic，回退至安全起点。
        let tiny = clamp_floating_offset(
            FloatingOffset::new(100.0, 100.0),
            ViewportSize::new(200.0, 200.0),
            &cfg,
        );
        assert_eq!(tiny, FloatingOffset::new(20.0, 52.0));
    }

    #[test]
    fn pointer_drag_ignores_close_button_suppresses_selection_and_degrades_surface_to_solid() {
        let desc = FloatingPanelFrameDesc::new("History");
        let cfg = FloatingPlacementConfig::default();
        let vp = ViewportSize::new(1280.0, 720.0);
        let mut st = FloatingPanelFrameState::new();
        st.open(Some(42));
        let panel_rect = st.panel_rect(&cfg);

        // 点击关闭按钮区域不触发拖拽。
        let close_center = desc.close_button_rect(panel_rect).center();
        assert_eq!(st.on_pointer_down(1, close_center, &desc, &cfg), None);
        assert!(!st.is_dragging());
        assert!(!st.suppress_text_selection());
        assert_eq!(st.effective_surface_override(&desc), None);

        // 点击标题栏拖拽热区进入捕获拖拽，防选字开启，毛玻璃降级为不透明纯色。
        let drag_center = desc.drag_handle_rect(panel_rect).center();
        assert_eq!(
            st.on_pointer_down(1, drag_center, &desc, &cfg),
            Some(FloatingPanelEvent::DragStarted { pointer_id: 1 })
        );
        assert!(st.is_dragging());
        assert!(st.suppress_text_selection());
        assert_eq!(
            st.effective_surface_override(&desc),
            Some(SurfaceOverride::Style(SurfaceStyle::Solid))
        );

        // 拖拽移动自动夹紧到视口边界。
        let moved = st.on_pointer_move(
            1,
            Vec2::new(drag_center.x + 2000.0, drag_center.y + 100.0),
            vp,
            &cfg,
        );
        assert!(matches!(moved, Some(FloatingPanelEvent::Moved { .. })));
        assert!(st.offset.x <= vp.width - cfg.panel_width - cfg.margin + 0.01);

        // 释放捕获恢复表面材质。
        assert!(matches!(
            st.on_pointer_up(1),
            Some(FloatingPanelEvent::DragEnded { .. })
        ));
        assert!(!st.is_dragging());
        assert!(!st.suppress_text_selection());
        assert_eq!(st.effective_surface_override(&desc), None);

        // Esc 关闭并归还焦点。
        assert_eq!(
            st.handle_escape(),
            Some(FloatingPanelEvent::Closed {
                restore_focus: Some(42),
            })
        );
        assert!(!st.open);
    }

    #[test]
    fn adaptive_layout_switches_between_wide_two_column_and_narrow_accordion() {
        let desc = FloatingPanelFrameDesc::new("Inspector").with_two_column_breakpoint(560.0);
        let wide = desc.resolve_content_layout(Rect::new(0.0, 0.0, 720.0, 480.0), 0);
        assert_eq!(wide.mode, FloatingPanelLayoutMode::WideTwoColumn);
        assert!(wide.secondary.origin.x > wide.primary.origin.x);
        assert_eq!(wide.primary.origin.y, wide.secondary.origin.y);

        let narrow = desc.resolve_content_layout(Rect::new(0.0, 0.0, 360.0, 480.0), 1);
        assert_eq!(narrow.mode, FloatingPanelLayoutMode::NarrowAccordion);
        assert_eq!(narrow.primary.origin.x, narrow.secondary.origin.x);
        assert!(narrow.secondary.size.y > narrow.primary.size.y);
    }

    #[test]
    fn emit_floating_panel_frame_emits_dialog_drag_handle_and_close_button() {
        let desc = FloatingPanelFrameDesc::new("History")
            .with_close_label("Close History")
            .with_drag_handle_label("Move History");
        let cfg = FloatingPlacementConfig::default();
        let mut st = FloatingPanelFrameState::new();
        st.open(Some(7));
        let panel_rect = st.panel_rect(&cfg);
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        let out = emit_floating_panel_frame(0x1234, panel_rect, &desc, &st, &mut text_ctx);
        assert_eq!(out.a11y.expect("dialog a11y").role, Role::Dialog);
        assert_eq!(out.sub_hits.len(), 2);
        assert!(
            out.sub_hits
                .iter()
                .any(|h| h.cursor == Some(CursorKind::Grab))
        );
        assert!(
            out.sub_hits
                .iter()
                .any(|h| h.cursor == Some(CursorKind::Pointer))
        );
        assert!(
            out.sub_a11y
                .iter()
                .any(|(_, node)| node.role == Role::Button && node.label == "Close History")
        );
    }
}
