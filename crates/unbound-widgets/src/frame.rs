//! 页面导航容器（`Frame`）。
//!
//! 对齐 WinUI 3 `Frame`：提供页面标题栏（含返回导航槽位与页面标题）及内容承载区，
//! 并在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_anim::{CubicBezier, DurationToken, EasingToken, MotionCategory, MotionPolicy, MotionToken};
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{curve_stroke, glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 框架外框圆角半径（对齐 WinUI `OverlayCornerRadius = 8.0`）。
const FRAME_RADIUS: f32 = 8.0;
/// 内部按钮与内容槽圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const INNER_RADIUS: f32 = 4.0;
/// 标题栏与分隔线直角圆角半径（`0.0`）。
const SHARP_RADIUS: f32 = 0.0;
/// 顶部页面标题栏高度（逻辑像素）。
const HEADER_HEIGHT: f32 = 34.0;
/// 内部边距（逻辑像素）。
const FRAME_PADDING: f32 = 8.0;
/// 返回按钮槽位尺寸（逻辑像素）。
const BACK_BUTTON_SIZE: f32 = 22.0;
/// 页面标题字号（逻辑像素）。
const TITLE_FONT_SIZE: f32 = 14.0;
/// 页面正文字号（逻辑像素）。
const BODY_FONT_SIZE: f32 = 13.0;

/// 页面导航容器描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct FrameDesc {
    /// 容器外框矩形。
    pub rect: Rect,
    /// 当前页面标题。
    pub page_title: String,
    /// 当前页面正文内容。
    pub page_body: String,
    /// 是否允许返回上一页。
    pub can_go_back: bool,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl FrameDesc {
    /// 创建页面导航容器描述符。
    #[must_use]
    pub fn new(rect: Rect, page_title: impl Into<String>, page_body: impl Into<String>) -> Self {
        Self {
            rect,
            page_title: page_title.into(),
            page_body: page_body.into(),
            can_go_back: false,
            z: 100.0,
        }
    }

    /// 设置是否允许返回上一页。
    #[must_use]
    pub fn with_can_go_back(mut self, can_go_back: bool) -> Self {
        self.can_go_back = can_go_back;
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（`"Home Page"` / `"Navigation Frame Content"`，可返回）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "Home Page", "Navigation Frame Content").with_can_go_back(true)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射页面导航容器图元（不含文本字形塑形）。
#[must_use]
pub fn emit_frame(node: u64, desc: &FrameDesc, state: ControlState) -> WidgetOutput {
    emit_frame_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射页面导航容器图元，并通过外部字形塑形回调绘制页面标题与内容文本。
#[must_use]
pub fn emit_frame_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &FrameDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;
    let back_enabled = desc.can_go_back && !disabled;

    let panel_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::CARD_BG
    };
    let panel_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CARD_BORDER
    };
    let header_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::SURFACE_RAISED
    };
    let divider_color = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::DIVIDER
    };
    let back_bg = if !back_enabled {
        Token::CONTROL_DISABLED_BG
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CONTROL_FILL
    };
    let back_border = if !back_enabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::CONTROL_STROKE
    };
    let back_icon = if !back_enabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let content_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::NAV_CONTENT_BG
    };
    let content_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::NAV_CONTENT_STROKE
    };
    let title_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let body_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };

    let mut primitives = Vec::with_capacity(8);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        FRAME_RADIUS,
        panel_bg,
        panel_border,
        1.0,
        0.0,
        base_z,
    ));

    let header_h = HEADER_HEIGHT.min(desc.rect.height());
    let header_rect = Rect::new(
        desc.rect.origin.x + 1.0,
        desc.rect.origin.y + 1.0,
        (desc.rect.width() - 2.0).max(0.0),
        (header_h - 1.0).max(0.0),
    );
    let layer_z = base_z.saturating_add(1);
    let glyph_z = base_z.saturating_add(2);

    primitives.push(surface(header_rect, SHARP_RADIUS, header_bg, layer_z));
    primitives.push(surface(
        Rect::new(
            desc.rect.origin.x + 1.0,
            desc.rect.origin.y + header_h,
            (desc.rect.width() - 2.0).max(0.0),
            1.0,
        ),
        SHARP_RADIUS,
        divider_color,
        layer_z,
    ));

    let back_rect = Rect::new(
        desc.rect.origin.x + FRAME_PADDING,
        desc.rect.origin.y + (header_h - BACK_BUTTON_SIZE).max(0.0) * 0.5,
        BACK_BUTTON_SIZE,
        BACK_BUTTON_SIZE,
    );
    primitives.push(outlined(
        back_rect,
        INNER_RADIUS,
        back_bg,
        back_border,
        1.0,
        0.0,
        layer_z,
    ));

    let cx = back_rect.origin.x + back_rect.width() * 0.5;
    let cy = back_rect.origin.y + back_rect.height() * 0.5;
    curve_stroke(
        [cx + 2.0, cy - 4.0],
        [cx - 2.0, cy],
        1.5,
        back_icon,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        [cx - 2.0, cy],
        [cx + 2.0, cy + 4.0],
        1.5,
        back_icon,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );

    let title_origin = Vec2::new(
        back_rect.origin.x + BACK_BUTTON_SIZE + 8.0,
        desc.rect.origin.y + (header_h - TITLE_FONT_SIZE).max(0.0) * 0.5,
    );
    let title_quads = shape(&desc.page_title, title_origin, TITLE_FONT_SIZE);
    emit_glyphs(
        &title_quads,
        title_color,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );

    let content_y = desc.rect.origin.y + header_h + FRAME_PADDING;
    let content_rect = Rect::new(
        desc.rect.origin.x + FRAME_PADDING,
        content_y,
        (desc.rect.width() - FRAME_PADDING * 2.0).max(0.0),
        (desc.rect.height() - header_h - FRAME_PADDING * 2.0).max(0.0),
    );
    primitives.push(outlined(
        content_rect,
        INNER_RADIUS,
        content_bg,
        content_border,
        1.0,
        0.0,
        layer_z,
    ));

    let body_origin = Vec2::new(content_rect.origin.x + 10.0, content_rect.origin.y + 10.0);
    let body_quads = shape(&desc.page_body, body_origin, BODY_FONT_SIZE);
    emit_glyphs(
        &body_quads,
        body_color,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, FRAME_RADIUS));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(
                Shape::Rounded {
                    radii: [FRAME_RADIUS; 4],
                    corner_n: 2.0,
                },
            )
        }),
        a11y: Some(
            A11yNode::new(Role::Region, desc.page_title.clone(), desc.rect).disabled(disabled),
        ),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}


/// 左右滑动转场的默认入场水平位移（逻辑像素）。
const SLIDE_OFFSET_DP: f32 = 56.0;
/// 双轨左右滑动转场的退场反方向水平微移（逻辑像素）。
const EXIT_SLIDE_OFFSET_DP: f32 = 28.0;
/// 上下滑动转场的默认入场垂直位移（逻辑像素，与 `ENTRANCE_OFFSET_Y_DP` 收紧对齐为 `20.0`）。
const VERTICAL_SLIDE_OFFSET_DP: f32 = 20.0;
/// 双轨上下滑动转场的退场反方向垂直微移（逻辑像素）。
const EXIT_VERTICAL_OFFSET_DP: f32 = 14.0;
/// 钻入/钻出转场的默认水平微移量（逻辑像素）。
const DRILL_OFFSET_DP: f32 = 24.0;
/// 双轨钻入/钻出转场的退场水平微移量（逻辑像素）。
const EXIT_DRILL_OFFSET_DP: f32 = 12.0;
/// 钻入转场的起始缩放比例（`0.95 -> 1.0`）。
const DRILL_IN_START_SCALE: f32 = 0.95;
/// 双轨钻入转场退场页的结束缩放比例（`1.0 -> 1.03`）。
const DRILL_IN_EXIT_END_SCALE: f32 = 1.03;
/// 钻出转场的起始缩放比例（`1.04 -> 1.0`）。
const DRILL_OUT_START_SCALE: f32 = 1.04;
/// 双轨钻出转场退场页的结束缩放比例（`1.0 -> 0.96`）。
const DRILL_OUT_EXIT_END_SCALE: f32 = 0.96;
/// 侧栏切换一级分类或首次呈现上浮入场的默认垂直位移（逻辑像素）。
const ENTRANCE_OFFSET_Y_DP: f32 = 20.0;
/// 双轨微升转场退场页的轻微上移量（逻辑像素）。
const EXIT_ENTRANCE_OFFSET_Y_DP: f32 = 10.0;
/// 入场透明度在前 65% 转场时长内完成淡入至 `1.0`，避免后半段发虚。
const OPACITY_FADE_PORTION: f32 = 0.65;
/// 页面/标签平滑减速入场曲线（`CubicBezier(0.0, 0.0, 0.2, 1.0)`）：
/// 在 200ms 转场首帧（16ms，`t = 0.08`）推进约 `25.6%`，避免陡峭悬崖跳变与末段爬行。
const SMOOTH_PAGE_DECELERATE: CubicBezier = CubicBezier {
    x1: 0.0,
    y1: 0.0,
    x2: 0.2,
    y2: 1.0,
};

/// 页面内容切换的转场模式（默认 [`TransitionMode::SingleEnter`]）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TransitionMode {
    /// 单页入场（默认）：仅构建与渲染当前激活页并执行方向入场，无退场页叠影并守住帧预算。
    #[default]
    SingleEnter,
    /// 双页同框滑出翻页（显式 opt-in）：退场旧页向反方向微移并快速淡出，入场新页从目标方向滑入。
    DualSlide,
    /// 纯交叉淡入淡出（显式 opt-in）：旧页原地淡出、新页原地淡入，适用于纯淡变与加载态到真实内容衔接。
    CrossFade,
}

/// 导航内容排列方向，用于自动推导页面转场方向。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NavigationAxis {
    /// 水平导航（水平标签页、顶部 `NavigationView` 等）：按索引差推导左右滑动。
    #[default]
    Horizontal,
    /// 垂直导航（垂直标签栏、侧边 `NavigationView` 等）：按索引差推导上下滑动。
    Vertical,
    /// 层级或一级分类切换：统一采用微升入场（[`NavigationTransitionInfo::Entrance`]）。
    Hierarchical,
}

/// 页面导航转场类型（对齐 WinUI 3 `NavigationTransitionInfo` 语义）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NavigationTransitionInfo {
    /// 向右翻页或父页进入子页：新页从右侧滑入并淡入。
    #[default]
    SlideFromRight,
    /// 向左翻页或子页返回父页：新页从左侧滑入并淡入。
    SlideFromLeft,
    /// 垂直向下切换：新页从下方微移滑入并淡入。
    SlideFromBottom,
    /// 垂直向上切换：新页从上方微移滑入并淡入。
    SlideFromTop,
    /// 深层钻入：轻微放大（`0.95 -> 1.0`）+ 轻微左移 + 淡入。
    DrillIn,
    /// 返回上级：轻微收缩（`1.04 -> 1.0`）+ 轻微右移 + 淡入。
    DrillOut,
    /// 一级分类切换或首次/就绪呈现：轻微上浮 + 淡入。
    Entrance,
    /// 抑制动效并立即瞬切（[`DurationToken::Instant`]）。
    Suppress,
}

impl NavigationTransitionInfo {
    /// 返回该转场类型对应的语义动效令牌（`Suppress` 无令牌）。
    #[must_use]
    pub const fn motion_token(self) -> Option<MotionToken> {
        match self {
            Self::SlideFromRight
            | Self::SlideFromLeft
            | Self::SlideFromBottom
            | Self::SlideFromTop => Some(MotionToken::PageSlide),
            Self::DrillIn | Self::DrillOut => Some(MotionToken::PageDrillIn),
            Self::Entrance => Some(MotionToken::PageEntrance),
            Self::Suppress => None,
        }
    }

    /// 返回该转场类型对应的基础时长令牌。
    #[must_use]
    pub const fn duration_token(self) -> DurationToken {
        match self.motion_token() {
            Some(token) => token.duration(),
            None => DurationToken::Instant,
        }
    }

    /// 返回该转场类型对应的入场缓动曲线令牌。
    #[must_use]
    pub const fn easing_token(self) -> EasingToken {
        match self.motion_token() {
            Some(token) => token.easing(),
            None => EasingToken::Linear,
        }
    }

    /// 返回该转场类型的默认时长（秒，源自 [`DurationToken`]）。
    #[must_use]
    pub const fn default_duration_s(self) -> f32 {
        self.duration_token().secs()
    }

    /// 返回在给定 [`MotionPolicy`] 下生效的转场时长（秒）。
    #[must_use]
    pub fn effective_duration_s(self, policy: MotionPolicy) -> f32 {
        self.duration_token()
            .effective_secs_for(policy, MotionCategory::Movement)
    }
}

/// 根据导航轴向与新旧索引自动推导页面转场方向。
///
/// - `previous_index` 为 `None`（首次出现或加载就绪呈现）时返回 [`NavigationTransitionInfo::Entrance`]；
/// - 索引未变化时返回 [`NavigationTransitionInfo::Suppress`]；
/// - [`NavigationAxis::Horizontal`]：`next_index > prev` 返回 `SlideFromRight`，否则 `SlideFromLeft`；
/// - [`NavigationAxis::Vertical`]：`next_index > prev` 返回 `SlideFromBottom`，否则 `SlideFromTop`；
/// - [`NavigationAxis::Hierarchical`]：返回 `Entrance`。
#[must_use]
pub const fn infer_navigation_transition(
    axis: NavigationAxis,
    previous_index: Option<usize>,
    next_index: usize,
) -> NavigationTransitionInfo {
    let Some(prev) = previous_index else {
        return NavigationTransitionInfo::Entrance;
    };
    if prev == next_index {
        return NavigationTransitionInfo::Suppress;
    }
    match axis {
        NavigationAxis::Horizontal => {
            if next_index > prev {
                NavigationTransitionInfo::SlideFromRight
            } else {
                NavigationTransitionInfo::SlideFromLeft
            }
        }
        NavigationAxis::Vertical => {
            if next_index > prev {
                NavigationTransitionInfo::SlideFromBottom
            } else {
                NavigationTransitionInfo::SlideFromTop
            }
        }
        NavigationAxis::Hierarchical => NavigationTransitionInfo::Entrance,
    }
}

/// 根据水平导航索引差自动推导转场方向（首次出现返回 `Entrance`，右切 `SlideFromRight`，左切 `SlideFromLeft`）。
#[must_use]
pub const fn infer_horizontal_transition(
    previous_index: Option<usize>,
    next_index: usize,
) -> NavigationTransitionInfo {
    infer_navigation_transition(NavigationAxis::Horizontal, previous_index, next_index)
}

/// 根据垂直导航索引差自动推导转场方向（首次出现返回 `Entrance`，下切 `SlideFromBottom`，上切 `SlideFromTop`）。
#[must_use]
pub const fn infer_vertical_transition(
    previous_index: Option<usize>,
    next_index: usize,
) -> NavigationTransitionInfo {
    infer_navigation_transition(NavigationAxis::Vertical, previous_index, next_index)
}

/// 当前帧页面转场变换快照，用于驱动容器 GPU 变换与不透明度作用域。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageTransitionTransform {
    /// 水平平移量（逻辑像素）。
    pub offset_x: f32,
    /// 垂直平移量（逻辑像素）。
    pub offset_y: f32,
    /// 等比缩放系数（静止时为 `1.0`）。
    pub scale: f32,
    /// 不透明度（`0.0..=1.0`，静止时为 `1.0`）。
    pub opacity: f32,
    /// 当前是否处于活跃转场阶段。
    pub active: bool,
}

impl PageTransitionTransform {
    /// 返回无偏移、无缩放、完全不透明的静止单位变换。
    #[must_use]
    pub const fn identity() -> Self {
        Self {
            offset_x: 0.0,
            offset_y: 0.0,
            scale: 1.0,
            opacity: 1.0,
            active: false,
        }
    }
}

impl Default for PageTransitionTransform {
    fn default() -> Self {
        Self::identity()
    }
}

/// 当前帧双轨页面转场快照，同时输出入场新页与可选退场旧页的变换参数。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageTransitionFrame {
    /// 当前实际生效的转场模式（当 `DualSlide` 的退场页不可渲染时自动降级为 `SingleEnter`）。
    pub effective_mode: TransitionMode,
    /// 当前激活的入场路由标识。
    pub incoming_route_id: u64,
    /// 入场新页变换参数。
    pub incoming: PageTransitionTransform,
    /// 退场旧页路由标识（仅在双轨或交叉淡变且退场页可渲染期间为 `Some`）。
    pub outgoing_route_id: Option<u64>,
    /// 退场旧页变换参数（静止、`SingleEnter` 或退场页不可渲染时为 `None`）。
    pub outgoing: Option<PageTransitionTransform>,
}

/// Win11 双轨页面转场状态机：追踪入场/退场路由、转场模式与全局 [`MotionPolicy`]，静止时零重绘开销。
#[derive(Debug, Clone, PartialEq)]
pub struct PageTransitionState {
    active_route_id: u64,
    outgoing_route_id: Option<u64>,
    outgoing_renderable: bool,
    mode: TransitionMode,
    transition: NavigationTransitionInfo,
    elapsed_s: f32,
    duration_s: f32,
    policy: MotionPolicy,
}

impl PageTransitionState {
    /// 以初始路由标识创建静止状态的页面转场控制器（默认 [`TransitionMode::SingleEnter`] 与常速 [`MotionPolicy`]）。
    #[must_use]
    pub const fn new(initial_route_id: u64) -> Self {
        Self {
            active_route_id: initial_route_id,
            outgoing_route_id: None,
            outgoing_renderable: false,
            mode: TransitionMode::SingleEnter,
            transition: NavigationTransitionInfo::Suppress,
            elapsed_s: 0.0,
            duration_s: 0.0,
            policy: MotionPolicy::normal(),
        }
    }

    /// 以链式方式指定默认转场模式。
    #[must_use]
    pub const fn with_mode(mut self, mode: TransitionMode) -> Self {
        self.mode = mode;
        self
    }

    /// 以链式方式注入初始 [`MotionPolicy`]。
    #[must_use]
    pub fn with_policy(mut self, policy: MotionPolicy) -> Self {
        self.policy = policy;
        self
    }

    /// 设置后续切换默认使用的 [`TransitionMode`]。
    pub fn set_mode(&mut self, mode: TransitionMode) {
        self.mode = mode;
        if mode == TransitionMode::SingleEnter {
            self.outgoing_route_id = None;
            self.outgoing_renderable = false;
        }
    }

    /// 返回配置的期望转场模式。
    #[must_use]
    pub const fn mode(&self) -> TransitionMode {
        self.mode
    }

    /// 返回当前实际生效的转场模式。
    ///
    /// 当配置为 [`TransitionMode::DualSlide`] 且退场页不可渲染或缺失时，安全降级为 [`TransitionMode::SingleEnter`]。
    #[must_use]
    pub const fn effective_mode(&self) -> TransitionMode {
        match self.mode {
            TransitionMode::DualSlide => {
                if self.outgoing_renderable && self.outgoing_route_id.is_some() {
                    TransitionMode::DualSlide
                } else {
                    TransitionMode::SingleEnter
                }
            }
            other => other,
        }
    }

    /// 更新当前退场页是否可渲染；若在 `DualSlide` 中途变为不可渲染则立即安全降级为 `SingleEnter`。
    pub fn set_outgoing_renderable(&mut self, renderable: bool) {
        self.outgoing_renderable = renderable;
        if !renderable {
            self.outgoing_route_id = None;
        }
    }

    /// 切换至目标路由并按当前默认转场模式启动动画（假设旧页可渲染）。
    ///
    /// 若目标路由与当前路由相同则保持原状避免重复闪烁；
    /// 若已启用减弱动效（`policy.reduced_motion`）或转场为 [`NavigationTransitionInfo::Suppress`]，
    /// 则直接完成切换且不产生动画帧。
    pub fn navigate(&mut self, next_route_id: u64, info: NavigationTransitionInfo) {
        self.navigate_with_mode(next_route_id, info, self.mode, true);
    }

    /// 切换至目标路由，并显式指定转场模式与退场旧页可渲染状态。
    ///
    /// - 当 `mode == TransitionMode::DualSlide` 且 `outgoing_renderable == false` 时，
    ///   状态机自动清除退场槽位并降级为 [`TransitionMode::SingleEnter`]；
    /// - 当 `policy.reduced_motion == true` 或 `info == NavigationTransitionInfo::Suppress` 时，
    ///   直接瞬切至终态且不产生动画帧。
    pub fn navigate_with_mode(
        &mut self,
        next_route_id: u64,
        info: NavigationTransitionInfo,
        mode: TransitionMode,
        outgoing_renderable: bool,
    ) {
        if next_route_id == self.active_route_id {
            return;
        }
        let previous_route_id = self.active_route_id;
        self.active_route_id = next_route_id;
        self.mode = mode;

        if self.policy.should_snap_for(MotionCategory::Movement, false)
            || info == NavigationTransitionInfo::Suppress
        {
            self.outgoing_route_id = None;
            self.outgoing_renderable = false;
            self.transition = NavigationTransitionInfo::Suppress;
            self.elapsed_s = 0.0;
            self.duration_s = 0.0;
            return;
        }

        let keep_outgoing = outgoing_renderable
            && matches!(mode, TransitionMode::DualSlide | TransitionMode::CrossFade);
        self.outgoing_route_id = keep_outgoing.then_some(previous_route_id);
        self.outgoing_renderable = keep_outgoing;
        self.transition = info;
        self.elapsed_s = 0.0;
        self.duration_s = info.default_duration_s();
    }

    /// 推进转场时钟 `dt_s` 秒（使用内部已同步的 [`MotionPolicy`]）；
    /// 动画进行中返回 `true` 驱动持续重绘，结束后返回 `false`。
    pub fn tick(&mut self, dt_s: f32) -> bool {
        self.tick_with_policy(dt_s, self.policy)
    }

    /// 在显式传入的 [`MotionPolicy`] 约束下推进转场时钟 `dt_s` 秒。
    ///
    /// - `policy.reduced_motion == true` 时单步瞬切至终态、清理退场页并返回 `false`；
    /// - `policy.speed_scale` 按比例缩放步进时长；
    /// - 收敛后自动清理退场路由并返回 `false`，通知调用方无需继续请求连续帧。
    pub fn tick_with_policy(&mut self, dt_s: f32, policy: MotionPolicy) -> bool {
        if policy.should_snap_for(MotionCategory::Movement, false) {
            self.elapsed_s = self.duration_s;
            self.outgoing_route_id = None;
            self.outgoing_renderable = false;
            return false;
        }
        if !self.is_animating() {
            self.outgoing_route_id = None;
            self.outgoing_renderable = false;
            return false;
        }
        let scaled_dt = policy.effective_dt_for(MotionCategory::Movement, dt_s);
        if scaled_dt > 0.0 {
            self.elapsed_s = (self.elapsed_s + scaled_dt).min(self.duration_s);
        }
        let still_animating = self.is_animating();
        if !still_animating {
            self.outgoing_route_id = None;
            self.outgoing_renderable = false;
        }
        still_animating
    }

    /// 采样当前帧对应的入场新页变换参数。
    #[must_use]
    pub fn current_transform(&self) -> PageTransitionTransform {
        if !self.is_animating() {
            return PageTransitionTransform::identity();
        }
        let t = self.progress();
        let easing = self.transition.easing_token();
        let eased = match self.transition {
            NavigationTransitionInfo::SlideFromRight
            | NavigationTransitionInfo::SlideFromLeft
            | NavigationTransitionInfo::SlideFromBottom
            | NavigationTransitionInfo::SlideFromTop
            | NavigationTransitionInfo::Entrance => SMOOTH_PAGE_DECELERATE.sample(t).clamp(0.0, 1.0),
            _ => easing.sample(t).clamp(0.0, 1.0),
        };

        if self.effective_mode() == TransitionMode::CrossFade {
            return PageTransitionTransform {
                offset_x: 0.0,
                offset_y: 0.0,
                scale: 1.0,
                opacity: eased,
                active: true,
            };
        }

        let remaining = 1.0 - eased;
        let alpha_t = (t / OPACITY_FADE_PORTION).clamp(0.0, 1.0);
        let opacity = match self.transition {
            NavigationTransitionInfo::SlideFromRight
            | NavigationTransitionInfo::SlideFromLeft
            | NavigationTransitionInfo::SlideFromBottom
            | NavigationTransitionInfo::SlideFromTop
            | NavigationTransitionInfo::Entrance => {
                SMOOTH_PAGE_DECELERATE.sample(alpha_t).clamp(0.0, 1.0)
            }
            _ => easing.sample(alpha_t).clamp(0.0, 1.0),
        };

        let (offset_x, offset_y, scale) = match self.transition {
            NavigationTransitionInfo::SlideFromRight => (SLIDE_OFFSET_DP * remaining, 0.0, 1.0),
            NavigationTransitionInfo::SlideFromLeft => (-SLIDE_OFFSET_DP * remaining, 0.0, 1.0),
            NavigationTransitionInfo::SlideFromBottom => {
                (0.0, VERTICAL_SLIDE_OFFSET_DP * remaining, 1.0)
            }
            NavigationTransitionInfo::SlideFromTop => {
                (0.0, -VERTICAL_SLIDE_OFFSET_DP * remaining, 1.0)
            }
            NavigationTransitionInfo::DrillIn => (
                DRILL_OFFSET_DP * remaining,
                0.0,
                DRILL_IN_START_SCALE + (1.0 - DRILL_IN_START_SCALE) * eased,
            ),
            NavigationTransitionInfo::DrillOut => (
                -DRILL_OFFSET_DP * remaining,
                0.0,
                DRILL_OUT_START_SCALE - (DRILL_OUT_START_SCALE - 1.0) * eased,
            ),
            NavigationTransitionInfo::Entrance => (0.0, ENTRANCE_OFFSET_Y_DP * remaining, 1.0),
            NavigationTransitionInfo::Suppress => return PageTransitionTransform::identity(),
        };

        PageTransitionTransform {
            offset_x,
            offset_y,
            scale,
            opacity,
            active: true,
        }
    }

    /// 采样当前帧对应的退场旧页变换参数。
    ///
    /// 仅在动画活跃、退场路由存在且可渲染，且生效模式为 [`TransitionMode::DualSlide`] 或
    /// [`TransitionMode::CrossFade`] 时返回 `Some`；其余情况返回 `None`。
    #[must_use]
    pub fn outgoing_transform(&self) -> Option<PageTransitionTransform> {
        if !self.is_animating() || !self.outgoing_renderable || self.outgoing_route_id.is_none() {
            return None;
        }
        let effective_mode = self.effective_mode();
        if effective_mode == TransitionMode::SingleEnter {
            return None;
        }

        let t = self.progress();
        let exit_easing = MotionToken::OverlayExit.easing();
        if effective_mode == TransitionMode::CrossFade {
            let exit_eased = exit_easing.sample(t).clamp(0.0, 1.0);
            return Some(PageTransitionTransform {
                offset_x: 0.0,
                offset_y: 0.0,
                scale: 1.0,
                opacity: (1.0 - exit_eased).clamp(0.0, 1.0),
                active: true,
            });
        }

        // 双轨退场：以 `MotionToken::OverlayExit` 快速加速淡出，并沿入场反方向轻微滑离。
        let exit_portion = if self.duration_s > 0.0 {
            (MotionToken::OverlayExit.duration().secs() / self.duration_s).clamp(0.1, 1.0)
        } else {
            1.0
        };
        let exit_alpha_t = (t / exit_portion).clamp(0.0, 1.0);
        let opacity = (1.0 - exit_easing.sample(exit_alpha_t)).clamp(0.0, 1.0);
        let move_eased = exit_easing.sample(t).clamp(0.0, 1.0);

        let (offset_x, offset_y, scale) = match self.transition {
            NavigationTransitionInfo::SlideFromRight => (-EXIT_SLIDE_OFFSET_DP * move_eased, 0.0, 1.0),
            NavigationTransitionInfo::SlideFromLeft => (EXIT_SLIDE_OFFSET_DP * move_eased, 0.0, 1.0),
            NavigationTransitionInfo::SlideFromBottom => {
                (0.0, -EXIT_VERTICAL_OFFSET_DP * move_eased, 1.0)
            }
            NavigationTransitionInfo::SlideFromTop => {
                (0.0, EXIT_VERTICAL_OFFSET_DP * move_eased, 1.0)
            }
            NavigationTransitionInfo::DrillIn => (
                -EXIT_DRILL_OFFSET_DP * move_eased,
                0.0,
                1.0 + (DRILL_IN_EXIT_END_SCALE - 1.0) * move_eased,
            ),
            NavigationTransitionInfo::DrillOut => (
                EXIT_DRILL_OFFSET_DP * move_eased,
                0.0,
                1.0 - (1.0 - DRILL_OUT_EXIT_END_SCALE) * move_eased,
            ),
            NavigationTransitionInfo::Entrance => {
                (0.0, -EXIT_ENTRANCE_OFFSET_Y_DP * move_eased, 1.0)
            }
            NavigationTransitionInfo::Suppress => return None,
        };

        Some(PageTransitionTransform {
            offset_x,
            offset_y,
            scale,
            opacity,
            active: true,
        })
    }

    /// 一次性返回当前帧的入场与退场双轨变换快照。
    #[must_use]
    pub fn current_frame(&self) -> PageTransitionFrame {
        let outgoing = self.outgoing_transform();
        PageTransitionFrame {
            effective_mode: self.effective_mode(),
            incoming_route_id: self.active_route_id,
            incoming: self.current_transform(),
            outgoing_route_id: outgoing.and(self.outgoing_route_id),
            outgoing,
        }
    }

    /// 返回当前是否仍有未完成的页面转场动画。
    #[must_use]
    pub fn is_animating(&self) -> bool {
        !self.policy.should_snap_for(MotionCategory::Movement, false)
            && self.duration_s > 0.0
            && self.elapsed_s < self.duration_s
    }

    /// 返回归一化线性进度（`0.0..=1.0`）；静止或瞬切时返回 `1.0`。
    #[must_use]
    pub fn progress(&self) -> f32 {
        if self.policy.should_snap_for(MotionCategory::Movement, false) || self.duration_s <= 0.0 {
            return 1.0;
        }
        (self.elapsed_s / self.duration_s).clamp(0.0, 1.0)
    }

    /// 返回当前激活的路由标识。
    #[must_use]
    pub const fn active_route_id(&self) -> u64 {
        self.active_route_id
    }

    /// 返回当前仍在退场中的旧路由标识（动画结束、单页模式或不可渲染时为 `None`）。
    #[must_use]
    pub fn outgoing_route_id(&self) -> Option<u64> {
        if self.is_animating() && self.outgoing_renderable {
            self.outgoing_route_id
        } else {
            None
        }
    }

    /// 返回当前转场类型。
    #[must_use]
    pub const fn transition(&self) -> NavigationTransitionInfo {
        self.transition
    }

    /// 返回当前生效的 [`MotionPolicy`]。
    #[must_use]
    pub const fn policy(&self) -> MotionPolicy {
        self.policy
    }

    /// 更新全局 [`MotionPolicy`]；当 `Movement` 分类需要瞬切时立即收口当前转场并清理退场槽位。
    pub fn set_policy(&mut self, policy: MotionPolicy) {
        self.policy = policy;
        if self.policy.should_snap_for(MotionCategory::Movement, false) {
            self.elapsed_s = self.duration_s;
            self.outgoing_route_id = None;
            self.outgoing_renderable = false;
        }
    }

    /// 设置系统减弱动效偏好；开启时立即收口当前转场动画。
    pub fn set_reduced_motion(&mut self, enabled: bool) {
        let mut policy = self.policy;
        policy.reduced_motion = enabled;
        self.set_policy(policy);
    }
}

#[cfg(test)]
mod tests {
    use unbound_anim::{DurationToken, EasingToken, MotionPolicy, MotionToken};
    use unbound_math::Rect;

    use crate::frame::{
        FrameDesc, NavigationAxis, NavigationTransitionInfo, PageTransitionState,
        PageTransitionTransform, TransitionMode, emit_frame, infer_horizontal_transition,
        infer_navigation_transition, infer_vertical_transition,
    };
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_enables_back_navigation() {
        let desc = FrameDesc::default_parity(Rect::new(0.0, 0.0, 260.0, 140.0));
        assert_eq!(desc.page_title, "Home Page");
        assert_eq!(desc.page_body, "Navigation Frame Content");
        assert!(desc.can_go_back);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = FrameDesc::default_parity(Rect::new(0.0, 0.0, 260.0, 140.0));
        let mut counts = Vec::with_capacity(24);
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let state = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        counts.push(emit_frame(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");

        let no_back = desc.with_can_go_back(false);
        let output = emit_frame(1, &no_back, ControlState::default());
        assert_eq!(output.primitives.len(), counts[0]);
    }

    #[test]
    fn transition_info_consumes_unbound_anim_tokens() {
        assert_eq!(
            NavigationTransitionInfo::SlideFromRight.motion_token(),
            Some(MotionToken::PageSlide)
        );
        assert_eq!(
            NavigationTransitionInfo::SlideFromBottom.duration_token(),
            DurationToken::PageSlide
        );
        assert_eq!(
            NavigationTransitionInfo::DrillIn.duration_token(),
            DurationToken::PageDrillIn
        );
        assert_eq!(
            NavigationTransitionInfo::Entrance.duration_token(),
            DurationToken::PageEntrance
        );
        assert_eq!(
            NavigationTransitionInfo::Entrance.easing_token(),
            EasingToken::Decelerate
        );
        assert_eq!(
            NavigationTransitionInfo::Suppress.duration_token(),
            DurationToken::Instant
        );
    }

    #[test]
    fn direction_inference_covers_horizontal_vertical_and_hierarchical() {
        assert_eq!(
            infer_horizontal_transition(None, 0),
            NavigationTransitionInfo::Entrance
        );
        assert_eq!(
            infer_horizontal_transition(Some(1), 1),
            NavigationTransitionInfo::Suppress
        );
        assert_eq!(
            infer_horizontal_transition(Some(0), 2),
            NavigationTransitionInfo::SlideFromRight
        );
        assert_eq!(
            infer_horizontal_transition(Some(2), 0),
            NavigationTransitionInfo::SlideFromLeft
        );

        assert_eq!(
            infer_vertical_transition(None, 0),
            NavigationTransitionInfo::Entrance
        );
        assert_eq!(
            infer_vertical_transition(Some(0), 3),
            NavigationTransitionInfo::SlideFromBottom
        );
        assert_eq!(
            infer_vertical_transition(Some(3), 1),
            NavigationTransitionInfo::SlideFromTop
        );
        assert_eq!(
            infer_navigation_transition(NavigationAxis::Hierarchical, Some(0), 1),
            NavigationTransitionInfo::Entrance
        );
    }

    #[test]
    fn dual_slide_emits_opposing_outgoing_and_degrades_when_unrenderable() {
        let mut state = PageTransitionState::new(10).with_mode(TransitionMode::DualSlide);
        state.navigate_with_mode(20, NavigationTransitionInfo::SlideFromRight, TransitionMode::DualSlide, true);
        assert_eq!(state.effective_mode(), TransitionMode::DualSlide);
        assert_eq!(state.outgoing_route_id(), Some(10));

        assert!(state.tick(DurationToken::PageSlide.secs() * 0.25));
        let frame = state.current_frame();
        assert_eq!(frame.effective_mode, TransitionMode::DualSlide);
        assert_eq!(frame.incoming_route_id, 20);
        assert_eq!(frame.outgoing_route_id, Some(10));
        assert!(frame.incoming.offset_x > 0.0);
        let Some(outgoing) = frame.outgoing else {
            panic!("DualSlide must produce outgoing transform while active");
        };
        assert!(outgoing.active);
        assert!(outgoing.offset_x < 0.0, "outgoing must slide in opposite direction");
        assert!(outgoing.opacity < 1.0);

        // 退场页不可渲染时必须安全降级为 SingleEnter。
        state.navigate_with_mode(
            30,
            NavigationTransitionInfo::SlideFromLeft,
            TransitionMode::DualSlide,
            false,
        );
        assert_eq!(state.effective_mode(), TransitionMode::SingleEnter);
        assert_eq!(state.outgoing_route_id(), None);
        let degraded = state.current_frame();
        assert_eq!(degraded.effective_mode, TransitionMode::SingleEnter);
        assert!(degraded.outgoing.is_none());
        assert!(degraded.incoming.offset_x < 0.0);

        // 收敛后清理退场状态并返回 false。
        assert!(!state.tick(DurationToken::PageSlide.secs() * 2.0));
        assert!(!state.is_animating());
        assert_eq!(state.current_transform(), PageTransitionTransform::identity());
        assert!(state.outgoing_transform().is_none());
    }

    #[test]
    fn single_enter_and_cross_fade_produce_expected_transforms() {
        assert_eq!(TransitionMode::default(), TransitionMode::SingleEnter);
        let mut state = PageTransitionState::new(1);
        assert_eq!(state.mode(), TransitionMode::SingleEnter);
        state.navigate(2, NavigationTransitionInfo::SlideFromBottom);
        assert_eq!(state.effective_mode(), TransitionMode::SingleEnter);
        assert_eq!(state.outgoing_route_id(), None);
        assert!(state.outgoing_transform().is_none());
        assert!((state.current_transform().offset_y - 20.0).abs() < 1e-4);

        state.navigate_with_mode(
            3,
            NavigationTransitionInfo::Entrance,
            TransitionMode::CrossFade,
            true,
        );
        assert_eq!(state.effective_mode(), TransitionMode::CrossFade);
        assert!(state.tick(DurationToken::PageEntrance.secs() * 0.5));
        let frame = state.current_frame();
        assert!(frame.incoming.offset_x.abs() < f32::EPSILON);
        assert!(frame.incoming.offset_y.abs() < f32::EPSILON);
        assert!((frame.incoming.scale - 1.0).abs() < f32::EPSILON);
        assert!(frame.incoming.opacity > 0.0 && frame.incoming.opacity < 1.0);
        let Some(outgoing) = frame.outgoing else {
            panic!("CrossFade with renderable outgoing must emit outgoing transform");
        };
        assert!(outgoing.offset_x.abs() < f32::EPSILON);
        assert!(outgoing.offset_y.abs() < f32::EPSILON);
        assert!(outgoing.opacity > 0.0 && outgoing.opacity < 1.0);
    }

    #[test]
    fn motion_policy_scales_speed_and_snaps_on_reduced_motion() {
        let fast_policy = MotionPolicy::new(false, 2.0);
        let mut fast = PageTransitionState::new(1).with_policy(fast_policy);
        fast.navigate(2, NavigationTransitionInfo::SlideFromRight);
        // 2x 速率下仅需半数基准时长即可收敛。
        let half_duration = DurationToken::PageSlide.secs() * 0.5;
        assert!(!fast.tick(half_duration));
        assert!(!fast.is_animating());
        assert_eq!(fast.current_transform(), PageTransitionTransform::identity());

        let slow_policy = MotionPolicy::new(false, 0.5);
        let mut slow = PageTransitionState::new(1).with_policy(slow_policy);
        slow.navigate(2, NavigationTransitionInfo::SlideFromRight);
        // 0.5x 速率下推进一个基准时长仍未完成。
        assert!(slow.tick(DurationToken::PageSlide.secs()));
        assert!(slow.is_animating());
        assert!((slow.progress() - 0.5).abs() < 1e-4);

        // 传入 reduced_motion 策略必须单步瞬切并停止推进。
        assert!(!slow.tick_with_policy(0.001, MotionPolicy::reduced()));
        assert!(!slow.is_animating());
        assert!(slow.outgoing_route_id().is_none());
        assert_eq!(slow.current_transform(), PageTransitionTransform::identity());
    }

    #[test]
    fn slide_and_entrance_curve_avoids_first_frame_cliff_jump() {
        let mut state = PageTransitionState::new(1);
        state.navigate(2, NavigationTransitionInfo::SlideFromRight);
        let initial_offset = state.current_transform().offset_x;
        // 推进约 1 帧（16ms / 200ms = 0.08）：平滑减速曲线进度应落在 20%..=30% 区间。
        assert!(state.tick(DurationToken::PageSlide.secs() * 0.08));
        let after_one_frame = state.current_transform().offset_x;
        let moved_ratio = 1.0 - (after_one_frame / initial_offset);
        assert!(
            (0.20..=0.30).contains(&moved_ratio),
            "expected smooth first-frame progress in 0.20..=0.30, got {moved_ratio:.4}"
        );
    }
}
