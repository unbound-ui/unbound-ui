//! 领域无关的通用外部 GPU 视口容器控件。
//!
//! 本模块不感知任何 3D 相机、网格、光照或着色模式，仅提供：
//! - [`CustomViewportDesc`]：声明外部 GPU 视口尺寸、圆角、边框、渲染缩放、绑定纹理槽位与声明式输入仲裁标志；
//! - [`emit_custom_viewport`]：在全部 24 种 [`ControlState`] 组合下发射恒定 2 个图元
//!   （内容纹理/占位表面、边框描边），按 `focus_visible` 声明式上报 [`FocusVisualSpec`]，同时输出命中区域与无障碍节点。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::{GpuPayload, GpuPrimitiveInstance, PrimType, SubElement};
pub use unbound_gpu::{ViewportId, clamp_render_scale, compute_viewport_physical_extent};
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;

use crate::primitive::instance;
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, FocusVisualSpec, PointerPhase, WidgetOutput};

/// 通用外部 GPU 视口默认圆角半径（对齐 WinUI `OverlayCornerRadius = 8px`）。
pub const CUSTOM_VIEWPORT_RADIUS: f32 = 8.0;

/// 通用外部 GPU 视口默认绘制顺序键（与 [`crate::image::ImageDesc`] 对齐）。
pub const CUSTOM_VIEWPORT_DEFAULT_Z: u16 = 690;

/// 视口与覆盖层节点的命中测试穿透策略。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum HitTest {
    /// 正常参与命中测试并拦截落入热区的输入事件。
    #[default]
    Hit,
    /// 透明穿透，不拦截落入热区的输入事件，直接放行给下层视口或控件。
    Ignore,
}

/// 叠加在 [`CustomViewportDesc`] 上方的 HUD / 编辑器覆盖层命中区域描述。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewportOverlayRegion {
    /// 覆盖层控件节点唯一标识。
    pub node_id: u64,
    /// 覆盖层命中矩形（逻辑像素）。
    pub rect: Rect,
    /// 绘制与命中排序深度（越大越靠前）。
    pub z: u32,
    /// 命中测试策略（[`HitTest::Ignore`] 表示透明穿透）。
    pub hit_test: HitTest,
}

impl ViewportOverlayRegion {
    /// 构造默认参与拦截的覆盖层区域。
    #[must_use]
    pub const fn new(node_id: u64, rect: Rect, z: u32) -> Self {
        Self {
            node_id,
            rect,
            z,
            hit_test: HitTest::Hit,
        }
    }

    /// 指定该覆盖层区域的命中测试策略。
    #[must_use]
    pub const fn with_hit_test(mut self, hit_test: HitTest) -> Self {
        self.hit_test = hit_test;
        self
    }

    /// 构造透明穿透的覆盖层区域（[`HitTest::Ignore`]）。
    #[must_use]
    pub const fn ignore(node_id: u64, rect: Rect, z: u32) -> Self {
        Self::new(node_id, rect, z).with_hit_test(HitTest::Ignore)
    }

    /// 判断逻辑坐标是否落在该覆盖层矩形内。
    #[must_use]
    pub fn contains(&self, pos: Vec2) -> bool {
        pos.x.is_finite()
            && pos.y.is_finite()
            && self.rect.size.x > 0.0
            && self.rect.size.y > 0.0
            && pos.x >= self.rect.origin.x
            && pos.x <= self.rect.max().x
            && pos.y >= self.rect.origin.y
            && pos.y <= self.rect.max().y
    }
}

/// 视口指针输入动作阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ViewportPointerAction {
    /// 指针按下。
    Press,
    /// 指针移动或拖拽。
    Move,
    /// 指针释放。
    Release,
    /// 指针会话被外部中断取消（如失焦或系统弹框）。
    Cancel,
}

/// 覆盖层与底层外部 GPU 视口之间的指针仲裁结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ViewportPointerOutcome {
    /// 事件放行并送达底层外部 GPU 视口。
    DeliveredToViewport,
    /// 事件被指定覆盖层节点吞噬，不得泄漏给底层视口。
    SwallowedByOverlay {
        /// 吞噬该事件的覆盖层节点 ID。
        overlay_node: u64,
    },
    /// 未命中任何可交互覆盖层或视口。
    Ignored,
}

/// 覆盖层与底层外部 GPU 视口之间的滚轮仲裁结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ViewportWheelOutcome {
    /// 滚轮事件穿透覆盖层送达视口，并携带是否阻止继续向父级滚动容器冒泡的标记。
    DeliveredToViewport {
        /// 是否由视口消费滚轮（对齐 [`CustomViewportDesc::consume_wheel`]）。
        consumed: bool,
    },
    /// 滚轮事件被覆盖层拦截。
    SwallowedByOverlay {
        /// 拦截该滚轮事件的覆盖层节点 ID。
        overlay_node: u64,
    },
    /// 未命中任何可交互区域。
    Ignored,
}

/// 视口输入穿透与按下归属锁定仲裁器。
///
/// 当指针在 `HitTest::Hit` 覆盖层（如 HUD 按钮、工具栏）上按下时，
/// 立即锁定 `swallowed_until_released`；即使后续拖拽滑出覆盖层进入 3D 视口区域并释放，
/// 整个按下-拖出-释放链路均继续归属该覆盖层，严禁向底层 3D 视口泄漏任何事件。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ViewportInputArbiter {
    /// 当前因覆盖层按下而被锁定的覆盖层节点 ID，直到对应释放或取消才解除。
    swallowed_until_released: Option<u64>,
    /// 当前是否由底层视口持有活跃按下捕获。
    viewport_captured: bool,
}

impl ViewportInputArbiter {
    /// 创建空闲态视口输入仲裁器。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            swallowed_until_released: None,
            viewport_captured: false,
        }
    }

    /// 当前是否处于覆盖层按下归属锁定态（`swallowed_until_released`）。
    #[must_use]
    pub const fn is_swallowed_until_released(&self) -> bool {
        self.swallowed_until_released.is_some()
    }

    /// 返回当前锁定指针会话的覆盖层节点 ID。
    #[must_use]
    pub const fn swallowed_overlay_node(&self) -> Option<u64> {
        self.swallowed_until_released
    }

    /// 返回当前底层视口是否持有活跃指针捕获。
    #[must_use]
    pub const fn is_viewport_captured(&self) -> bool {
        self.viewport_captured
    }

    /// 重置全部锁定与捕获状态。
    pub fn reset(&mut self) {
        self.swallowed_until_released = None;
        self.viewport_captured = false;
    }

    /// 执行覆盖层与底层视口之间的指针输入仲裁。
    pub fn route_pointer(
        &mut self,
        pos: Vec2,
        action: ViewportPointerAction,
        viewport_rect: Rect,
        viewport_desc: &CustomViewportDesc<'_>,
        overlays: &[ViewportOverlayRegion],
    ) -> ViewportPointerOutcome {
        match action {
            ViewportPointerAction::Press => {
                self.viewport_captured = false;
                if let Some(overlay_node) = topmost_blocking_overlay(pos, overlays) {
                    self.swallowed_until_released = Some(overlay_node);
                    return ViewportPointerOutcome::SwallowedByOverlay { overlay_node };
                }
                self.swallowed_until_released = None;
                if viewport_accepts_point(pos, viewport_rect, viewport_desc) {
                    self.viewport_captured = true;
                    ViewportPointerOutcome::DeliveredToViewport
                } else {
                    ViewportPointerOutcome::Ignored
                }
            }
            ViewportPointerAction::Move => {
                if let Some(overlay_node) = self.swallowed_until_released {
                    return ViewportPointerOutcome::SwallowedByOverlay { overlay_node };
                }
                if self.viewport_captured {
                    return ViewportPointerOutcome::DeliveredToViewport;
                }
                if let Some(overlay_node) = topmost_blocking_overlay(pos, overlays) {
                    return ViewportPointerOutcome::SwallowedByOverlay { overlay_node };
                }
                if viewport_accepts_point(pos, viewport_rect, viewport_desc) {
                    ViewportPointerOutcome::DeliveredToViewport
                } else {
                    ViewportPointerOutcome::Ignored
                }
            }
            ViewportPointerAction::Release | ViewportPointerAction::Cancel => {
                if let Some(overlay_node) = self.swallowed_until_released.take() {
                    self.viewport_captured = false;
                    return ViewportPointerOutcome::SwallowedByOverlay { overlay_node };
                }
                if self.viewport_captured {
                    self.viewport_captured = false;
                    return ViewportPointerOutcome::DeliveredToViewport;
                }
                if let Some(overlay_node) = topmost_blocking_overlay(pos, overlays) {
                    return ViewportPointerOutcome::SwallowedByOverlay { overlay_node };
                }
                if viewport_accepts_point(pos, viewport_rect, viewport_desc) {
                    ViewportPointerOutcome::DeliveredToViewport
                } else {
                    ViewportPointerOutcome::Ignored
                }
            }
        }
    }

    /// 执行覆盖层与底层视口之间的滚轮输入仲裁。
    #[must_use]
    pub fn route_wheel(
        &self,
        pos: Vec2,
        viewport_rect: Rect,
        viewport_desc: &CustomViewportDesc<'_>,
        overlays: &[ViewportOverlayRegion],
    ) -> ViewportWheelOutcome {
        if let Some(overlay_node) = self.swallowed_until_released {
            return ViewportWheelOutcome::SwallowedByOverlay { overlay_node };
        }
        if let Some(overlay_node) = topmost_blocking_overlay(pos, overlays) {
            return ViewportWheelOutcome::SwallowedByOverlay { overlay_node };
        }
        if viewport_accepts_point(pos, viewport_rect, viewport_desc) {
            ViewportWheelOutcome::DeliveredToViewport {
                consumed: viewport_desc.consume_wheel,
            }
        } else {
            ViewportWheelOutcome::Ignored
        }
    }
}

fn topmost_blocking_overlay(pos: Vec2, overlays: &[ViewportOverlayRegion]) -> Option<u64> {
    let mut best: Option<(u32, usize, u64)> = None;
    for (idx, region) in overlays.iter().enumerate() {
        if region.hit_test == HitTest::Ignore || !region.contains(pos) {
            continue;
        }
        let candidate = (region.z, idx, region.node_id);
        let is_higher = match best {
            None => true,
            Some((best_z, best_idx, _)) => {
                candidate.0 > best_z || (candidate.0 == best_z && candidate.1 >= best_idx)
            }
        };
        if is_higher {
            best = Some(candidate);
        }
    }
    best.map(|(_, _, node_id)| node_id)
}

fn viewport_accepts_point(
    pos: Vec2,
    viewport_rect: Rect,
    viewport_desc: &CustomViewportDesc<'_>,
) -> bool {
    viewport_desc.interactive
        && pos.x.is_finite()
        && pos.y.is_finite()
        && viewport_rect.size.x > 0.0
        && viewport_rect.size.y > 0.0
        && pos.x >= viewport_rect.origin.x
        && pos.x <= viewport_rect.max().x
        && pos.y >= viewport_rect.origin.y
        && pos.y <= viewport_rect.max().y
}

/// 领域无关的外部 GPU 视口容器描述符。
#[derive(Debug, Clone, PartialEq)]
pub struct CustomViewportDesc<'a> {
    /// 关联离屏渲染目标的唯一视口标识。
    pub viewport_id: ViewportId,
    /// 期望布局尺寸（逻辑像素）。
    pub size: Vec2,
    /// 四角圆角半径（顺序：左上、右上、右下、左下）。
    pub radius: [f32; 4],
    /// 外边框描边宽度（逻辑像素）。
    pub border_width: f32,
    /// 静息态边框颜色令牌。
    pub border_color: Token,
    /// 纹理着色令牌；[`Token::NONE`] 保持原始纹素颜色。
    pub tint: Token,
    /// 整体不透明度（`0.0..=1.0`）。
    pub opacity: f32,
    /// 离屏渲染分辨率缩放倍率。
    pub render_scale: f32,
    /// 未绑定纹理槽位时的占位背景填充令牌。
    pub placeholder_color: Token,
    /// 可选外部纹理句柄（用于无 GPU 离屏目标时的静态回退帧）。
    pub fallback_external_texture: Option<u64>,
    /// 已绑定的 Bindless 纹理槽位索引；为 `None` 时渲染占位表面。
    pub texture_slot: Option<u32>,
    /// 是否启用指针命中、键盘聚焦与悬停边框反馈。
    pub interactive: bool,
    /// 是否在中键按下时声明式抑制父级 `ScrollArea` 的中键自动滚动。
    pub suppress_middle_auto_scroll: bool,
    /// 是否在滚轮滚动时声明式消费滚轮事件并阻止向父级 `ScrollArea` 或全局缩放冒泡。
    pub consume_wheel: bool,
    /// 悬停在可交互视口上时显示的鼠标指针样式。
    pub cursor: CursorKind,
    /// 无障碍替代描述文本。
    pub alt: &'a str,
    /// 基础绘制顺序键。
    pub z: u16,
}

impl Default for CustomViewportDesc<'_> {
    fn default() -> Self {
        Self::new(ViewportId::new(1))
    }
}

impl<'a> CustomViewportDesc<'a> {
    /// 使用默认视觉参数创建指定 [`ViewportId`] 的通用外部 GPU 视口描述符。
    #[must_use]
    pub const fn new(viewport_id: ViewportId) -> Self {
        Self {
            viewport_id,
            size: Vec2::new(320.0, 200.0),
            radius: [CUSTOM_VIEWPORT_RADIUS; 4],
            border_width: 1.0,
            border_color: Token::OUTLINE,
            tint: Token::NONE,
            opacity: 1.0,
            render_scale: 1.0,
            placeholder_color: Token::SURFACE_SUNKEN,
            fallback_external_texture: None,
            texture_slot: None,
            interactive: true,
            suppress_middle_auto_scroll: false,
            consume_wheel: false,
            cursor: CursorKind::Default,
            alt: "",
            z: CUSTOM_VIEWPORT_DEFAULT_Z,
        }
    }

    /// 设置期望布局尺寸（逻辑像素）。
    #[must_use]
    pub const fn with_size(mut self, size: Vec2) -> Self {
        self.size = size;
        self
    }

    /// 设置四角圆角半径。
    #[must_use]
    pub const fn with_radius(mut self, radius: [f32; 4]) -> Self {
        self.radius = radius;
        self
    }

    /// 设置外边框宽度与颜色令牌。
    #[must_use]
    pub const fn with_border(mut self, width: f32, color: Token) -> Self {
        self.border_width = width;
        self.border_color = color;
        self
    }

    /// 设置纹理着色令牌。
    #[must_use]
    pub const fn with_tint(mut self, tint: Token) -> Self {
        self.tint = tint;
        self
    }

    /// 设置整体不透明度（钳制到 `0.0..=1.0`，非有限值回退为 `1.0`）。
    #[must_use]
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self
    }

    /// 设置离屏渲染分辨率缩放倍率（经 [`clamp_render_scale`] 钳制）。
    #[must_use]
    pub fn with_render_scale(mut self, render_scale: f32) -> Self {
        self.render_scale = clamp_render_scale(render_scale);
        self
    }

    /// 设置未绑定纹理槽位时的占位背景填充令牌。
    #[must_use]
    pub const fn with_placeholder_color(mut self, color: Token) -> Self {
        self.placeholder_color = color;
        self
    }

    /// 设置可选外部纹理句柄回退值。
    #[must_use]
    pub const fn with_fallback_external_texture(mut self, texture: Option<u64>) -> Self {
        self.fallback_external_texture = texture;
        self
    }

    /// 绑定 Bindless 纹理槽位索引。
    #[must_use]
    pub const fn with_texture_slot(mut self, slot: Option<u32>) -> Self {
        self.texture_slot = slot;
        self
    }

    /// 设置是否启用指针交互与悬停反馈。
    #[must_use]
    pub const fn with_interactive(mut self, interactive: bool) -> Self {
        self.interactive = interactive;
        self
    }

    /// 查询该视口当前的命中测试穿透策略。
    #[must_use]
    pub const fn hit_test(&self) -> HitTest {
        if self.interactive {
            HitTest::Hit
        } else {
            HitTest::Ignore
        }
    }

    /// 按 [`HitTest`] 语义配置视口是否参与命中拦截（[`HitTest::Ignore`] 等价于透明穿透）。
    #[must_use]
    pub const fn with_hit_test(mut self, hit_test: HitTest) -> Self {
        self.interactive = matches!(hit_test, HitTest::Hit);
        self
    }

    /// 设置是否在中键按下时声明式抑制父级中键自动滚动。
    #[must_use]
    pub const fn with_suppress_middle_auto_scroll(mut self, suppress: bool) -> Self {
        self.suppress_middle_auto_scroll = suppress;
        self
    }

    /// 设置是否在滚轮滚动时声明式消费滚轮并阻断向父级滚动容器冒泡。
    #[must_use]
    pub const fn with_consume_wheel(mut self, consume: bool) -> Self {
        self.consume_wheel = consume;
        self
    }

    /// 设置悬停在可交互视口上时显示的指针光标样式。
    #[must_use]
    pub const fn with_cursor(mut self, cursor: CursorKind) -> Self {
        self.cursor = cursor;
        self
    }

    /// 设置无障碍替代描述文本。
    #[must_use]
    pub const fn with_alt(mut self, alt: &'a str) -> Self {
        self.alt = alt;
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }
}

/// 发射领域无关通用外部 GPU 视口容器的图元、命中区域与无障碍节点。
///
/// 退化矩形（宽高 `<= 0.0` 或包含非有限值）直接返回空输出；
/// 其余情形在全部 24 种 [`ControlState`] 组合下恒定输出 2 个图元：
/// 1. 绑定纹理图像或占位圆角背景；
/// 2. 响应悬停/按下/禁用状态的边框描边。
///
/// 键盘焦点框通过 `focus_visual`（[`FocusVisualSpec`]）声明式交由 Focus Adorner Pass 绘制。
#[must_use]
pub fn emit_custom_viewport(
    node: u64,
    rect: Rect,
    desc: &CustomViewportDesc<'_>,
    state: ControlState,
) -> WidgetOutput {
    let valid_rect = rect.origin.x.is_finite()
        && rect.origin.y.is_finite()
        && rect.size.x.is_finite()
        && rect.size.y.is_finite()
        && rect.size.x > 0.0
        && rect.size.y > 0.0;
    if !valid_rect {
        return WidgetOutput::default();
    }

    let opacity = if desc.opacity.is_finite() {
        desc.opacity.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let z_content = desc.z;
    let z_border = desc.z.saturating_add(1);

    let mut primitives = Vec::with_capacity(2);
    let mut payloads = Vec::with_capacity(1);

    // 1. 内容层：已绑定纹理槽位时发射 `PrimType::Image`，否则发射占位圆角表面。
    if let Some(slot) = desc.texture_slot {
        let mut content = instance(
            rect,
            desc.radius,
            desc.tint,
            Token::NONE,
            0.0,
            0.0,
            PrimType::Image,
            SubElement::Content,
            z_content,
        );
        content.border_token_or_tex = slot;
        content.extra_payload_idx = 0;
        content.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z_content, opacity);
        primitives.push(content);
        payloads.push(GpuPayload {
            p0: [0.0, 0.0],
            p1: [1.0, 1.0],
            p2: [0.0, 0.0],
            line_width: 0.0,
            extra: 0,
            flags: 0,
            _reserved: [0; 3],
        });
    } else {
        let mut placeholder = instance(
            rect,
            desc.radius,
            desc.placeholder_color,
            Token::NONE,
            0.0,
            0.0,
            PrimType::RoundedRect,
            SubElement::Background,
            z_content,
        );
        placeholder.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z_content, opacity);
        primitives.push(placeholder);
        payloads.push(GpuPayload {
            p0: [0.0; 2],
            p1: [0.0; 2],
            p2: [0.0, 0.0],
            line_width: 0.0,
            extra: 0,
            flags: 0,
            _reserved: [0; 3],
        });
    }

    // 2. 边框层：交互启用时根据指针阶段切换令牌，保证悬停态可观测且图元数恒定。
    let border_token = if state.disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if desc.interactive {
        match state.phase {
            PointerPhase::Hovered => Token::OUTLINE_STRONG,
            PointerPhase::Pressed => Token::ACCENT,
            PointerPhase::Idle => desc.border_color,
        }
    } else {
        desc.border_color
    };
    let mut border = instance(
        rect,
        desc.radius,
        Token::NONE,
        border_token,
        desc.border_width.max(0.0),
        0.0,
        PrimType::RoundedRect,
        SubElement::Border,
        z_border,
    );
    border.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z_border, opacity);
    primitives.push(border);

    let hit = (desc.interactive && !state.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), rect)
            .with_shape(Shape::Rounded {
                radii: desc.radius,
                corner_n: 2.0,
            })
            .with_cursor(desc.cursor)
            .with_pre_dispatch_wheel(true)
            .with_consume_wheel(desc.consume_wheel)
            .with_suppress_middle_auto_scroll(desc.suppress_middle_auto_scroll)
    });

    let mut a11y = A11yNode::new(Role::Image, desc.alt.to_owned(), rect).disabled(state.disabled);
    if desc.interactive {
        a11y = a11y.clickable();
    }

    let focus_visual = (desc.interactive && state.focus_visible && !state.disabled)
        .then(|| FocusVisualSpec::standard(rect, desc.radius[0]));

    WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: desc.interactive && !state.disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CONTROL_LAYER as PUBLIC_CONTROL_LAYER, WidgetCatalogId};

    #[test]
    fn custom_viewport_desc_defaults_and_arbitration_builders() {
        let desc = CustomViewportDesc::new(ViewportId::new(9))
            .with_size(Vec2::new(640.0, 360.0))
            .with_suppress_middle_auto_scroll(true)
            .with_consume_wheel(true)
            .with_cursor(CursorKind::Grab)
            .with_render_scale(0.5)
            .with_alt("Custom GPU viewport");

        assert_eq!(desc.viewport_id, ViewportId::new(9));
        assert_eq!(desc.size, Vec2::new(640.0, 360.0));
        assert!(desc.suppress_middle_auto_scroll);
        assert!(desc.consume_wheel);
        assert_eq!(desc.cursor, CursorKind::Grab);
        assert!((desc.render_scale - 0.5).abs() < 1e-6);
        assert_eq!(desc.alt, "Custom GPU viewport");
        assert_eq!(PUBLIC_CONTROL_LAYER, CONTROL_LAYER);
    }

    #[test]
    fn emit_custom_viewport_writes_hit_policy_flags() {
        let rect = Rect::new(0.0, 0.0, 320.0, 200.0);
        let default_desc = CustomViewportDesc::new(ViewportId::new(10));
        let default_hit = emit_custom_viewport(1, rect, &default_desc, ControlState::default())
            .hit
            .expect("interactive viewport must emit hit region");
        assert!(default_hit.pre_dispatches_wheel());
        assert!(!default_hit.consumes_wheel());
        assert!(!default_hit.suppresses_middle_auto_scroll());

        let policy_desc = CustomViewportDesc::new(ViewportId::new(11))
            .with_consume_wheel(true)
            .with_suppress_middle_auto_scroll(true);
        let policy_hit = emit_custom_viewport(2, rect, &policy_desc, ControlState::default())
            .hit
            .expect("interactive viewport with policy flags must emit hit region");
        assert!(policy_hit.pre_dispatches_wheel());
        assert!(policy_hit.consumes_wheel());
        assert!(policy_hit.suppresses_middle_auto_scroll());

        let non_interactive = CustomViewportDesc::new(ViewportId::new(12))
            .with_interactive(false)
            .with_consume_wheel(true)
            .with_suppress_middle_auto_scroll(true);
        assert!(
            emit_custom_viewport(3, rect, &non_interactive, ControlState::default())
                .hit
                .is_none()
        );
    }

    #[test]
    fn emit_custom_viewport_emits_constant_two_primitives_and_focus_visual_across_states() {
        let rect = Rect::new(10.0, 20.0, 320.0, 200.0);
        let desc = CustomViewportDesc::new(ViewportId::new(3))
            .with_texture_slot(Some(42))
            .with_alt("GPU Surface");

        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    let state = ControlState {
                        phase,
                        focused,
                        focus_visible: focused,
                        disabled,
                        ..ControlState::default()
                    };
                    let out = emit_custom_viewport(77, rect, &desc, state);
                    assert_eq!(out.primitives.len(), 2);
                    assert_eq!(out.primitives[0].prim_type(), PrimType::Image);
                    assert_eq!(out.primitives[0].border_token_or_tex, 42);
                    assert_eq!(out.hit.is_some(), !disabled);
                    if let Some(hit) = &out.hit {
                        assert_eq!(hit.layer, PUBLIC_CONTROL_LAYER);
                    }
                    assert_eq!(out.focusable, !disabled);
                    assert_eq!(out.focus_visual.is_some(), focused && !disabled);
                }
            }
        }
    }

    #[test]
    fn emit_custom_viewport_renders_placeholder_and_skips_degenerate_rect() {
        let desc = CustomViewportDesc::new(ViewportId::new(5));
        let empty = emit_custom_viewport(1, Rect::new(0.0, 0.0, 0.0, 100.0), &desc, ControlState::default());
        assert!(empty.primitives.is_empty());
        assert!(empty.hit.is_none());

        let placeholder = emit_custom_viewport(
            2,
            Rect::new(0.0, 0.0, 200.0, 120.0),
            &desc,
            ControlState::default(),
        );
        assert_eq!(placeholder.primitives.len(), 2);
        assert_eq!(placeholder.primitives[0].prim_type(), PrimType::RoundedRect);
    }

    #[test]
    fn widget_catalog_contains_custom_viewport_entry() {
        assert!(WidgetCatalogId::ALL.contains(&WidgetCatalogId::CustomViewport));
        assert_eq!(
            WidgetCatalogId::CustomViewport.winui3_name(),
            "CustomViewport"
        );
    }

    #[test]
    fn hit_test_ignore_overlay_passes_pointer_and_wheel_through_to_viewport() {
        let viewport_rect = Rect::new(0.0, 0.0, 800.0, 600.0);
        let desc = CustomViewportDesc::new(ViewportId::new(21))
            .with_hit_test(HitTest::Hit)
            .with_consume_wheel(true);
        assert_eq!(desc.hit_test(), HitTest::Hit);

        let hud_passthrough =
            ViewportOverlayRegion::ignore(100, Rect::new(0.0, 0.0, 800.0, 600.0), 10);
        let overlays = [hud_passthrough];
        let mut arbiter = ViewportInputArbiter::new();

        let p = Vec2::new(400.0, 300.0);
        assert_eq!(
            arbiter.route_pointer(p, ViewportPointerAction::Press, viewport_rect, &desc, &overlays),
            ViewportPointerOutcome::DeliveredToViewport
        );
        assert!(!arbiter.is_swallowed_until_released());
        assert!(arbiter.is_viewport_captured());
        assert_eq!(
            arbiter.route_pointer(
                Vec2::new(420.0, 310.0),
                ViewportPointerAction::Move,
                viewport_rect,
                &desc,
                &overlays
            ),
            ViewportPointerOutcome::DeliveredToViewport
        );
        assert_eq!(
            arbiter.route_wheel(p, viewport_rect, &desc, &overlays),
            ViewportWheelOutcome::DeliveredToViewport { consumed: true }
        );
        assert_eq!(
            arbiter.route_pointer(
                Vec2::new(420.0, 310.0),
                ViewportPointerAction::Release,
                viewport_rect,
                &desc,
                &overlays
            ),
            ViewportPointerOutcome::DeliveredToViewport
        );
        assert!(!arbiter.is_viewport_captured());
    }

    #[test]
    fn overlay_press_drag_out_release_swallows_entire_sequence_without_leaking_to_viewport() {
        let viewport_rect = Rect::new(0.0, 0.0, 800.0, 600.0);
        let desc = CustomViewportDesc::new(ViewportId::new(22)).with_consume_wheel(true);
        let overlays = [
            // 全屏透明 HUD 覆层放行穿透
            ViewportOverlayRegion::ignore(100, viewport_rect, 10),
            // 左上角可交互编辑器按钮拦截输入
            ViewportOverlayRegion::new(201, Rect::new(16.0, 16.0, 96.0, 32.0), 20),
        ];

        let mut arbiter = ViewportInputArbiter::new();

        // 1. 在按钮热区内按下 -> 触发 swallowed_until_released 归属锁定
        assert_eq!(
            arbiter.route_pointer(
                Vec2::new(40.0, 28.0),
                ViewportPointerAction::Press,
                viewport_rect,
                &desc,
                &overlays
            ),
            ViewportPointerOutcome::SwallowedByOverlay { overlay_node: 201 }
        );
        assert!(arbiter.is_swallowed_until_released());
        assert_eq!(arbiter.swallowed_overlay_node(), Some(201));

        // 2. 按住拖出按钮进入 3D 视口空白区域 -> 仍由按钮吞噬，绝不泄漏给 3D 视口
        assert_eq!(
            arbiter.route_pointer(
                Vec2::new(500.0, 400.0),
                ViewportPointerAction::Move,
                viewport_rect,
                &desc,
                &overlays
            ),
            ViewportPointerOutcome::SwallowedByOverlay { overlay_node: 201 }
        );
        assert_eq!(
            arbiter.route_wheel(Vec2::new(500.0, 400.0), viewport_rect, &desc, &overlays),
            ViewportWheelOutcome::SwallowedByOverlay { overlay_node: 201 }
        );

        // 3. 在 3D 视口区域内释放 -> 释放事件仍被覆盖层吞噬并解除锁定
        assert_eq!(
            arbiter.route_pointer(
                Vec2::new(500.0, 400.0),
                ViewportPointerAction::Release,
                viewport_rect,
                &desc,
                &overlays
            ),
            ViewportPointerOutcome::SwallowedByOverlay { overlay_node: 201 }
        );
        assert!(!arbiter.is_swallowed_until_released());
        assert_eq!(arbiter.swallowed_overlay_node(), None);

        // 4. 锁定解除后，下一次在 3D 视口区域按下正常穿透送达视口
        assert_eq!(
            arbiter.route_pointer(
                Vec2::new(500.0, 400.0),
                ViewportPointerAction::Press,
                viewport_rect,
                &desc,
                &overlays
            ),
            ViewportPointerOutcome::DeliveredToViewport
        );
    }

    #[test]
    fn non_interactive_viewport_ignores_pointer_via_hit_test_ignore() {
        let viewport_rect = Rect::new(0.0, 0.0, 400.0, 300.0);
        let desc = CustomViewportDesc::new(ViewportId::new(23)).with_hit_test(HitTest::Ignore);
        assert_eq!(desc.hit_test(), HitTest::Ignore);
        assert!(!desc.interactive);

        let mut arbiter = ViewportInputArbiter::new();
        assert_eq!(
            arbiter.route_pointer(
                Vec2::new(100.0, 100.0),
                ViewportPointerAction::Press,
                viewport_rect,
                &desc,
                &[]
            ),
            ViewportPointerOutcome::Ignored
        );
    }
}
