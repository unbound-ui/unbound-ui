//! 页面导航容器（`Frame`）。
//!
//! 对齐 WinUI 3 `Frame`：提供页面标题栏（含返回导航槽位与页面标题）及内容承载区，
//! 并在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_anim::CubicBezier;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{curve_stroke, focus_ring, glyphs as emit_glyphs, outlined, surface};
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

    primitives.push(focus_ring(
        desc.rect,
        FRAME_RADIUS,
        Token::FOCUS_RING,
        2.0,
        base_z.saturating_add(3),
        state.focused && !disabled,
    ));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(
                Shape::Rounded {
                    radii: [FRAME_RADIUS; 4],
                },
            )
        }),
        a11y: Some(
            A11yNode::new(Role::Region, desc.page_title.clone(), desc.rect).disabled(disabled),
        ),
        focusable: !disabled,
        ..Default::default()
    }
}


/// Win11 Fluent 强减速页面转场缓动曲线（起步迅捷、落位利落刹停）。
const WIN11_DECELERATE_CURVE: CubicBezier = CubicBezier {
    x1: 0.1,
    y1: 0.9,
    x2: 0.2,
    y2: 1.0,
};
/// 左右滑动转场的默认水平位移（逻辑像素）。
const SLIDE_OFFSET_DP: f32 = 56.0;
/// 左右滑动转场的默认时长（秒）。
const SLIDE_DURATION_S: f32 = 0.20;
/// 钻入/钻出转场的默认水平微移量（逻辑像素）。
const DRILL_OFFSET_DP: f32 = 24.0;
/// 钻入/钻出转场的默认时长（秒）。
const DRILL_DURATION_S: f32 = 0.24;
/// 钻入转场的起始缩放比例（`0.95 -> 1.0`）。
const DRILL_IN_START_SCALE: f32 = 0.95;
/// 钻出转场的起始缩放比例（`1.04 -> 1.0`）。
const DRILL_OUT_START_SCALE: f32 = 1.04;
/// 侧栏切换一级分类上浮入场的默认垂直位移（逻辑像素）。
const ENTRANCE_OFFSET_Y_DP: f32 = 20.0;
/// 侧栏切换一级分类上浮入场的默认时长（秒）。
const ENTRANCE_DURATION_S: f32 = 0.22;
/// 透明度在前 65% 转场时长内完成淡入至 `1.0`，避免后半段发虚。
const OPACITY_FADE_PORTION: f32 = 0.65;

/// 页面导航转场类型（对齐 WinUI 3 `NavigationTransitionInfo` 语义）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NavigationTransitionInfo {
    /// 父页进入子页：子页从右侧 `+56px` 迅捷左滑入位并淡入（`0.20s`）。
    #[default]
    SlideFromRight,
    /// 子页返回父页：父页从左侧 `-56px` 迅捷右滑入位并淡入（`0.20s`）。
    SlideFromLeft,
    /// 深层钻入：轻微放大（`0.95 -> 1.0`）+ 轻微左移（`+24px -> 0`）+ 淡入（`0.24s`）。
    DrillIn,
    /// 返回上级：轻微收缩（`1.04 -> 1.0`）+ 轻微右移（`-24px -> 0`）+ 淡入（`0.24s`）。
    DrillOut,
    /// 侧栏切换一级分类：轻微上浮（`+20px -> 0`）+ 淡入（`0.22s`）。
    Entrance,
    /// 抑制动效并立即瞬切（`0.0s`）。
    Suppress,
}

impl NavigationTransitionInfo {
    /// 返回该转场类型的默认时长（秒）。
    #[must_use]
    pub const fn default_duration_s(self) -> f32 {
        match self {
            Self::SlideFromRight | Self::SlideFromLeft => SLIDE_DURATION_S,
            Self::DrillIn | Self::DrillOut => DRILL_DURATION_S,
            Self::Entrance => ENTRANCE_DURATION_S,
            Self::Suppress => 0.0,
        }
    }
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

/// Win11 页面转场状态机：追踪当前路由与转场进度，静止时零重绘开销。
#[derive(Debug, Clone)]
pub struct PageTransitionState {
    active_route_id: u64,
    transition: NavigationTransitionInfo,
    elapsed_s: f32,
    duration_s: f32,
    reduced_motion: bool,
}

impl PageTransitionState {
    /// 以初始路由标识创建静止状态的页面转场控制器。
    #[must_use]
    pub const fn new(initial_route_id: u64) -> Self {
        Self {
            active_route_id: initial_route_id,
            transition: NavigationTransitionInfo::Suppress,
            elapsed_s: 0.0,
            duration_s: 0.0,
            reduced_motion: false,
        }
    }

    /// 切换至目标路由并按指定转场策略启动动画。
    ///
    /// 若目标路由与当前路由相同则保持原状避免重复闪烁；
    /// 若已启用减弱动效（`reduced_motion`）或转场为 [`NavigationTransitionInfo::Suppress`]，
    /// 则直接完成切换且不产生动画帧。
    pub fn navigate(&mut self, next_route_id: u64, info: NavigationTransitionInfo) {
        if next_route_id == self.active_route_id {
            return;
        }
        self.active_route_id = next_route_id;
        if self.reduced_motion || info == NavigationTransitionInfo::Suppress {
            self.transition = NavigationTransitionInfo::Suppress;
            self.elapsed_s = 0.0;
            self.duration_s = 0.0;
            return;
        }
        self.transition = info;
        self.elapsed_s = 0.0;
        self.duration_s = info.default_duration_s();
    }

    /// 推进转场时钟 `dt_s` 秒；动画进行中返回 `true` 驱动持续重绘，结束后返回 `false`。
    pub fn tick(&mut self, dt_s: f32) -> bool {
        if !self.is_animating() {
            return false;
        }
        if dt_s.is_finite() && dt_s > 0.0 {
            self.elapsed_s = (self.elapsed_s + dt_s).min(self.duration_s);
        }
        self.is_animating()
    }

    /// 采样当前帧对应的页面变换参数。
    #[must_use]
    pub fn current_transform(&self) -> PageTransitionTransform {
        if !self.is_animating() {
            return PageTransitionTransform::identity();
        }
        let t = self.progress();
        let eased = WIN11_DECELERATE_CURVE.sample(t).clamp(0.0, 1.0);
        let remaining = 1.0 - eased;
        let alpha_t = (t / OPACITY_FADE_PORTION).clamp(0.0, 1.0);
        let opacity = WIN11_DECELERATE_CURVE.sample(alpha_t).clamp(0.0, 1.0);

        let (offset_x, offset_y, scale) = match self.transition {
            NavigationTransitionInfo::SlideFromRight => (SLIDE_OFFSET_DP * remaining, 0.0, 1.0),
            NavigationTransitionInfo::SlideFromLeft => (-SLIDE_OFFSET_DP * remaining, 0.0, 1.0),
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

    /// 返回当前是否仍有未完成的页面转场动画。
    #[must_use]
    pub fn is_animating(&self) -> bool {
        !self.reduced_motion && self.duration_s > 0.0 && self.elapsed_s < self.duration_s
    }

    /// 返回归一化线性进度（`0.0..=1.0`）；静止或瞬切时返回 `1.0`。
    #[must_use]
    pub fn progress(&self) -> f32 {
        if self.reduced_motion || self.duration_s <= 0.0 {
            return 1.0;
        }
        (self.elapsed_s / self.duration_s).clamp(0.0, 1.0)
    }

    /// 返回当前激活的路由标识。
    #[must_use]
    pub const fn active_route_id(&self) -> u64 {
        self.active_route_id
    }

    /// 设置系统减弱动效偏好；开启时立即收口当前转场动画。
    pub fn set_reduced_motion(&mut self, enabled: bool) {
        self.reduced_motion = enabled;
        if enabled {
            self.elapsed_s = self.duration_s;
        }
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::frame::{emit_frame, FrameDesc};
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
}
