//! 声明式常驻/半常驻非阻断悬浮面原语（[`FloatingSurfaceDesc`] 与 [`ViewBuilder::floating_surface`]）。
//!
//! 面向画布浮岛、悬浮工具条、媒体播控条与常驻状态 HUD，统一收敛以下能力（ADR-0126）：
//! 1. **非阻断浮层通道（[`OverlayKind::FloatingChrome`]）**：显式注册至 [`crate::OverlayManager`]，
//!    保证不抑制宿主窗口及浮岛内部控件的托管 Tooltip、不抢占焦点、不触发外部点击轻关闭、
//!    不消费默认 `Escape`，亦不拦截兄弟或底层常规滚动区滚轮；
//! 2. **统一表面材质（[`SurfaceChrome::overlay`]）**：自动响应全局 `SurfaceStyle`（Acrylic /
//!    Translucent / Solid / Flat）与高对比/无透明降级，彻底消除手写底板与非 Portal Z 序补丁；
//! 3. **Z 域硬分区（[`LayerTier`]）**：默认落入 [`LayerTier::GlobalIsland`]（`12_288..=16_383`），
//!    严格高于常规流与 `ImmersiveStage`、低于 `TransientPopup`/`GlobalNotice`/`ModalStack`，并支持按需切至 [`LayerTier::TopMost`]；
//! 4. **可选分层避让与空闲自动隐藏**：按需组合 [`FlyoutAvoidanceConfig`]（接入视口级
//!    [`crate::avoidance_session::AvoidanceSession`]）与 [`IdleAutoHideController`]（空闲淡出与
//!    隐藏态零命中穿透），以及三档语义内边距 [`OverlayPaddingPreset`] 与动效契约 [`OverlayMotionKind`]。
//! 5. **36dp 单行紧凑浮岛预设（[`FloatingSurfaceDesc::compact_toolbar`]）**：统一收敛
//!    `36dp` 高度、`OverlayPaddingPreset::Compact`、`28×28` 幽灵图标按钮（[`CompactToolbarButtonDesc`]）、
//!    `1px×16dp` 竖分割线（[`ViewBuilder::compact_toolbar_divider`]）与柔底 + `2px` 底部 Accent 激活态。
//! 6. **全圆角胶囊预设（[`FloatingSurfaceDesc::pill`]）**：构造时自动锁定 `radius = height * 0.5`，
//!    继续经 [`SurfaceChrome::overlay`] 统一叠加材质，且保持 `radius` 私有。

use unbound_a11y::A11yNode;
use unbound_abi::{Align, Dim, Edges, FlexDirection, Justify, LayerTier, NodeFlags, RawNodeDesc};
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_input::{CursorKind, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_theme::{OverlayElevationTier, SurfaceOverride, SurfaceStyle, Token};
use unbound_widgets::ergonomics::{
    UiWidget, WidgetInputEvent, WidgetReduceCtx, WidgetReduceOutcome,
};
use unbound_widgets::overlay::{
    OverlayEntry, OverlayKind, OverlayMotionKind, OverlayPaddingPreset, ResolvedOverlayMotion,
};
use unbound_widgets::primitive::surface;
use unbound_widgets::shell::push_widget_icon_command;
use unbound_widgets::{
    ACRYLIC_OVERLAY_RADIUS, CONTROL_LAYER, ControlState, FocusVisualSpec, PointerPhase,
    SurfaceChrome, TextCtx, WidgetIcon, WidgetOutput,
};
use unbound_world::{NodeDebugMeta, NodeId};

use crate::flyout::{
    DEFAULT_FLYOUT_SAFE_MARGIN, FlyoutAvoidanceConfig, FlyoutExtent, FlyoutPlacement, FlyoutSizing,
    PendingFlyoutPlacement,
};
use crate::idle_auto_hide::{IdleAutoHideController, IdleAutoHidePhase};
use crate::{PendingWidget, ViewBuilder, WidgetSpec};

/// 默认常驻悬浮面子项间距（逻辑像素）。
pub const DEFAULT_FLOATING_SURFACE_GAP: f32 = 6.0;
/// 36dp 单行紧凑悬浮工具岛固定高度（逻辑像素）。
pub const COMPACT_TOOLBAR_HEIGHT: f32 = 36.0;
/// 36dp 紧凑浮岛内置幽灵图标按钮边长（`28×28dp`）。
pub const COMPACT_TOOLBAR_BUTTON_SIZE: f32 = 28.0;
/// 36dp 紧凑浮岛内置幽灵图标按钮圆角（`4dp`）。
pub const COMPACT_TOOLBAR_BUTTON_RADIUS: f32 = 4.0;
/// 36dp 紧凑浮岛子项间距（`4dp`）。
pub const COMPACT_TOOLBAR_GAP: f32 = 4.0;
/// 36dp 紧凑浮岛内置竖分割线高度（`1px×16dp`）。
pub const COMPACT_TOOLBAR_DIVIDER_HEIGHT: f32 = 16.0;
/// 36dp 紧凑浮岛激活态底部 Accent 指示条高度（`2px`）。
pub const COMPACT_TOOLBAR_ACTIVE_INDICATOR_HEIGHT: f32 = 2.0;
/// 36dp 紧凑浮岛激活态底部 Accent 指示条水平内缩（逻辑像素）。
const COMPACT_TOOLBAR_ACTIVE_INDICATOR_INSET_X: f32 = 6.0;

/// 36dp 紧凑悬浮工具岛内置 `28×28` 幽灵图标按钮描述符。
///
/// - 非激活态保持 `Token::NONE` 透明幽灵底，仅在悬停/按压时显现微柔底；
/// - 激活态采用 `Token::PRIMARY_SOFT` 柔底 + 底部 `2px` `Token::PRIMARY` Accent 指示条，
///   严禁实心蓝底，确保工具岛内多工具切换保持轻量克制且图元序列在各状态间恒定。
#[derive(Clone, Debug, PartialEq)]
pub struct CompactToolbarButtonDesc {
    /// 图标源（支持单色 `FluentIcon` 或主题感知 `DuotonePreset`）。
    pub icon: WidgetIcon,
    /// 无障碍标签与提示文本。
    pub label: String,
    /// 是否处于激活/选中态（渲染 `Token::PRIMARY_SOFT` 柔底 + `2px` 底部 Accent 指示条）。
    pub active: bool,
    /// 是否禁用交互。
    pub disabled: bool,
    /// 按钮方形边长（固定默认 `28.0dp`）。
    pub size: f32,
    /// 按钮圆角（固定默认 `4.0dp`）。
    pub radius: f32,
    /// 基础绘制深度。
    pub z: u16,
}

impl CompactToolbarButtonDesc {
    /// 创建 `28×28` 紧凑工具岛幽灵图标按钮描述符。
    #[must_use]
    pub fn new(icon: impl Into<WidgetIcon>, label: impl Into<String>) -> Self {
        Self {
            icon: icon.into(),
            label: label.into(),
            active: false,
            disabled: false,
            size: COMPACT_TOOLBAR_BUTTON_SIZE,
            radius: COMPACT_TOOLBAR_BUTTON_RADIUS,
            z: 702,
        }
    }

    /// 设置激活态（启用柔底 `Token::PRIMARY_SOFT` + `2px` 底部 `Token::PRIMARY` 指示条）。
    #[must_use]
    pub const fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// 设置禁用状态。
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl UiWidget for CompactToolbarButtonDesc {
    type State = ();

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::LeafAction {
            activation: unbound_input::ActivationPolicy::Button,
        };

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let s = self.size.max(COMPACT_TOOLBAR_BUTTON_SIZE);
        Vec2::new(s, s)
    }

    fn reduce(
        &self,
        _state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = !self.disabled && matches!(event, WidgetInputEvent::PointerDown { .. });
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let disabled = self.disabled || control.disabled;
        let active = !disabled && (self.active || control.selected);

        // 恒定 2 图元序列（底板 + 2px 底部 Accent 指示条），保证各状态间零拓扑重排。
        let mut primitives = Vec::with_capacity(2);
        let fill = if disabled {
            Token::NONE
        } else if active {
            Token::PRIMARY_SOFT
        } else {
            match control.phase {
                PointerPhase::Hovered => Token::CONTROL_HOVER,
                PointerPhase::Pressed => Token::NAV_SELECTED,
                PointerPhase::Idle => Token::NONE,
            }
        };
        primitives.push(surface(rect, self.radius, fill, self.z));

        let bar_w = (rect.width() - COMPACT_TOOLBAR_ACTIVE_INDICATOR_INSET_X * 2.0).max(4.0);
        let bar_rect = Rect::new(
            rect.origin.x + (rect.width() - bar_w) * 0.5,
            rect.max().y - COMPACT_TOOLBAR_ACTIVE_INDICATOR_HEIGHT,
            bar_w,
            COMPACT_TOOLBAR_ACTIVE_INDICATOR_HEIGHT,
        );
        let mut indicator = surface(
            bar_rect,
            COMPACT_TOOLBAR_ACTIVE_INDICATOR_HEIGHT * 0.5,
            Token::PRIMARY,
            self.z.saturating_add(1),
        );
        indicator.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(
            indicator.depth_u16(),
            if active { 1.0 } else { 0.0 },
        );
        primitives.push(indicator);

        let fg = if disabled {
            Token::TEXT_DISABLED
        } else if active {
            Token::PRIMARY
        } else {
            Token::TEXT_PRIMARY
        };
        let optical_size = 16.0_f32.min(rect.width().min(rect.height())).max(10.0);
        let mut icons = Vec::with_capacity(1);
        push_widget_icon_command(
            &self.icon,
            rect,
            optical_size,
            fg,
            disabled,
            self.z.saturating_add(1),
            &mut icons,
        );

        let focus_visual = (!disabled && control.focus_visible)
            .then(|| FocusVisualSpec::standard(rect, self.radius));
        let mut a11y = A11yNode::new(accesskit::Role::Button, self.label.clone(), rect)
            .clickable()
            .disabled(disabled);
        if active {
            a11y = a11y.with_toggled(accesskit::Toggled::True);
        }

        let hit = (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(self.z), rect)
                .with_cursor(CursorKind::Pointer)
        });

        WidgetOutput {
            primitives,
            icons,
            hit,
            focus_visual,
            a11y: Some(a11y),
            ..WidgetOutput::default()
        }
    }
}

/// 声明式常驻/半常驻非阻断悬浮面描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct FloatingSurfaceDesc {
    /// 视口坐标下的期望左上角位置（配置 `avoidance` 时作为避让求解的期望位置）。
    pub origin: Vec2,
    /// 容器主轴排布方向（默认横向 [`FlexDirection::Row`]，适用于悬浮工具条与浮岛）。
    pub direction: FlexDirection,
    /// 宽、高独立尺寸策略（默认自适应内容尺寸）。
    pub sizing: FlyoutSizing,
    /// 三档语义内边距（默认 [`OverlayPaddingPreset::Compact`]）。
    pub padding: OverlayPaddingPreset,
    /// 子控件间距（逻辑像素，默认 `6.0dp`）。
    pub gap: f32,
    /// 锁定浮层圆角半径（常规预设固定 `8.0dp`，[`Self::pill`] 预设锁定 `height * 0.5`；私有字段禁止外部裸覆写）。
    radius: f32,
    /// 锁定浮层阴影档位（固定 [`OverlayElevationTier::Island`] = `20.0dp`，私有字段禁止外部裸覆写）。
    elevation: OverlayElevationTier,
    /// 目标 Z 域分区（默认 [`LayerTier::GlobalIsland`]；支持 [`LayerTier::TopMost`] 顶层状态反馈）。
    pub z_band: LayerTier,
    /// 可选显式表面材质覆写（未设置时遵循全局 `SurfaceStyle`）。
    pub surface_override: Option<SurfaceOverride>,
    /// 可选视口级分层避让配置（接入 [`crate::avoidance_session::AvoidanceSession`]）。
    pub avoidance: Option<FlyoutAvoidanceConfig>,
    /// 相对视口安全区的边缘留白（逻辑像素，默认 `8.0dp`）。
    pub safe_margin: f32,
    /// 入退场语义动效类型（默认 [`OverlayMotionKind::Fade`]）。
    pub motion: OverlayMotionKind,
    /// 交叉轴对齐方式。
    pub align: Align,
    /// 主轴对齐方式。
    pub justify: Justify,
    /// 当前可见不透明度（`0.0..=1.0`；由 [`Self::with_idle_auto_hide`] 同步或默认 `1.0`）。
    pub idle_opacity: f32,
    /// 是否处于空闲自动隐藏后的完全隐藏态（为 `true` 时不挂载视觉与命中区，实现完全穿透）。
    pub idle_hidden: bool,
    /// 是否处于拖拽或缩放过渡帧（为 `true` 时自动经 `SurfaceOverride` 跳过模糊 Pass）。
    pub is_dragging_or_resizing: bool,
}

impl FloatingSurfaceDesc {
    /// 创建默认横向非阻断悬浮面描述符（默认 `Compact` 内边距、`LayerTier::GlobalIsland`、`Fade` 动效）。
    #[must_use]
    pub fn new(origin: Vec2) -> Self {
        Self::row(origin)
    }

    /// 创建横向悬浮工具条/浮岛描述符。
    #[must_use]
    pub fn row(origin: Vec2) -> Self {
        Self {
            origin,
            direction: FlexDirection::Row,
            sizing: FlyoutSizing {
                width: FlyoutExtent::auto(1.0),
                height: FlyoutExtent::auto(1.0),
            },
            padding: OverlayPaddingPreset::Compact,
            gap: DEFAULT_FLOATING_SURFACE_GAP,
            radius: ACRYLIC_OVERLAY_RADIUS,
            elevation: OverlayElevationTier::Island,
            z_band: LayerTier::GlobalIsland,
            surface_override: None,
            avoidance: None,
            safe_margin: DEFAULT_FLYOUT_SAFE_MARGIN,
            motion: OverlayMotionKind::Fade,
            align: Align::Center,
            justify: Justify::default(),
            idle_opacity: 1.0,
            idle_hidden: false,
            is_dragging_or_resizing: false,
        }
    }

    /// 创建 `36dp` 单行紧凑悬浮工具岛预设。
    ///
    /// 固定 `36.0dp` 高度、`OverlayPaddingPreset::Compact`（四周 `4dp`）、`4.0dp` 子项间距、
    /// `8.0dp` 圆角与 [`OverlayElevationTier::Island`]（`20.0dp`）阴影；
    /// 配合 [`ViewBuilder::compact_toolbar_button`]（`28×28` 幽灵图标按钮 + 柔底/`2px` Accent 激活态）
    /// 与 [`ViewBuilder::compact_toolbar_divider`]（`1px×16dp` 竖分割线）开箱即用。
    #[must_use]
    pub fn compact_toolbar(origin: Vec2) -> Self {
        Self {
            origin,
            direction: FlexDirection::Row,
            sizing: FlyoutSizing {
                width: FlyoutExtent::auto(1.0),
                height: FlyoutExtent::Fixed(COMPACT_TOOLBAR_HEIGHT),
            },
            padding: OverlayPaddingPreset::Compact,
            gap: COMPACT_TOOLBAR_GAP,
            radius: ACRYLIC_OVERLAY_RADIUS,
            elevation: OverlayElevationTier::Island,
            z_band: LayerTier::GlobalIsland,
            surface_override: None,
            avoidance: None,
            safe_margin: DEFAULT_FLYOUT_SAFE_MARGIN,
            motion: OverlayMotionKind::Fade,
            align: Align::Center,
            justify: Justify::default(),
            idle_opacity: 1.0,
            idle_hidden: false,
            is_dragging_or_resizing: false,
        }
    }

    /// 创建全圆角胶囊横向悬浮面预设。
    ///
    /// 构造时固定高度 `height`（非正数或非有限值回退为 [`COMPACT_TOOLBAR_HEIGHT`]），
    /// 并自动将私有 `radius` 字段锁定为 `height * 0.5`，继续经 [`SurfaceChrome::overlay`]
    /// 统一叠加材质与 [`OverlayElevationTier::Island`] 阴影，不暴露任意魔法圆角 setter。
    #[must_use]
    pub fn pill(origin: Vec2, height: f32) -> Self {
        let h = if height.is_finite() && height > 0.0 {
            height.max(1.0)
        } else {
            COMPACT_TOOLBAR_HEIGHT
        };
        let mut desc = Self::row(origin);
        desc.sizing.height = FlyoutExtent::Fixed(h);
        desc.radius = h * 0.5;
        desc
    }

    /// 创建纵向悬浮面板/浮岛描述符。
    #[must_use]
    pub fn column(origin: Vec2) -> Self {
        let mut desc = Self::row(origin);
        desc.direction = FlexDirection::Column;
        desc.align = Align::Stretch;
        desc
    }

    /// 只读返回锁定的浮层圆角半径（常规预设固定 `8.0dp`，[`Self::pill`] 预设为 `height * 0.5`）。
    #[must_use]
    pub const fn radius(&self) -> f32 {
        self.radius
    }

    /// 只读返回锁定的五档阴影语义层级（固定 [`OverlayElevationTier::Island`]）。
    #[must_use]
    pub const fn elevation(&self) -> OverlayElevationTier {
        self.elevation
    }

    /// 只读返回由 [`OverlayElevationTier::Island`] 推导的海拔阴影模糊半径（`20.0dp`）。
    #[must_use]
    pub const fn elevation_shadow(&self) -> f32 {
        self.elevation.shadow_radius()
    }

    /// 设置主轴排布方向。
    #[must_use]
    pub const fn with_direction(mut self, direction: FlexDirection) -> Self {
        self.direction = direction;
        self
    }

    /// 设置宽、高独立尺寸策略。
    #[must_use]
    pub const fn with_sizing(mut self, sizing: FlyoutSizing) -> Self {
        self.sizing = sizing;
        self
    }

    /// 设置宽度尺寸策略。
    #[must_use]
    pub const fn with_width(mut self, width: FlyoutExtent) -> Self {
        self.sizing.width = width;
        self
    }

    /// 设置高度尺寸策略。
    #[must_use]
    pub const fn with_height(mut self, height: FlyoutExtent) -> Self {
        self.sizing.height = height;
        self
    }

    /// 设置三档语义内边距预设。
    #[must_use]
    pub const fn with_padding_preset(mut self, preset: OverlayPaddingPreset) -> Self {
        self.padding = preset;
        self
    }

    /// 设置子控件间距（逻辑像素）。
    #[must_use]
    pub const fn with_gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    /// 设置目标 Z 域（仅允许非模态悬浮带 `GlobalIsland` 或 `TopMost`，其余自动归位至 `GlobalIsland`）。
    #[must_use]
    pub const fn with_z_band(mut self, band: LayerTier) -> Self {
        self.z_band = match band {
            LayerTier::TopMost => LayerTier::TopMost,
            _ => LayerTier::GlobalIsland,
        };
        self
    }

    /// 设置显式表面材质覆写。
    #[must_use]
    pub const fn with_surface_override(mut self, surface_override: SurfaceOverride) -> Self {
        self.surface_override = Some(surface_override);
        self
    }

    /// 绑定视口级 [`crate::avoidance_session::AvoidanceSession`] 分层避让配置。
    #[must_use]
    pub fn with_avoidance(mut self, avoidance: FlyoutAvoidanceConfig) -> Self {
        self.avoidance = Some(avoidance);
        self
    }

    /// 设置相对视口安全区的边缘留白（逻辑像素）。
    #[must_use]
    pub const fn with_safe_margin(mut self, margin: f32) -> Self {
        self.safe_margin = margin;
        self
    }

    /// 设置入退场语义动效类型。
    #[must_use]
    pub const fn with_motion(mut self, motion: OverlayMotionKind) -> Self {
        self.motion = motion;
        self
    }

    /// 设置交叉轴对齐方式。
    #[must_use]
    pub const fn with_align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }

    /// 设置主轴对齐方式。
    #[must_use]
    pub const fn with_justify(mut self, justify: Justify) -> Self {
        self.justify = justify;
        self
    }

    /// 标记当前处于拖拽或缩放过渡帧（自动经 `SurfaceOverride` 跳过模糊 Pass）。
    #[must_use]
    pub const fn with_dragging_or_resizing(mut self, active: bool) -> Self {
        self.is_dragging_or_resizing = active;
        self
    }

    /// 组合 [`IdleAutoHideController`] 状态，同步不透明度与隐藏态穿透语义。
    #[must_use]
    pub fn with_idle_auto_hide(mut self, controller: &IdleAutoHideController) -> Self {
        self.idle_opacity = controller.opacity().clamp(0.0, 1.0);
        self.idle_hidden =
            controller.phase() == IdleAutoHidePhase::Hidden || !controller.is_hit_testable();
        self
    }

    /// 在给定全局 `reduced_motion` 偏好下解析生效动效契约。
    #[must_use]
    pub const fn resolved_motion(&self, reduced_motion: bool) -> ResolvedOverlayMotion {
        self.motion.resolve(reduced_motion)
    }

    /// 当前悬浮面是否可见且应参与渲染与命中测试。
    #[must_use]
    pub fn is_visible(&self) -> bool {
        !self.idle_hidden && self.idle_opacity.is_finite() && self.idle_opacity > 0.01
    }

    /// 解析悬浮面底板基准绘制深度（严格落入目标 [`LayerTier`]）。
    #[must_use]
    pub const fn effective_z_base(&self) -> u16 {
        match self.z_band {
            LayerTier::TopMost => LayerTier::TOP_MOST_BASE,
            _ => LayerTier::GLOBAL_ISLAND_BASE,
        }
    }

    fn resolve_initial_surface_override(&self) -> Option<SurfaceOverride> {
        if let Some(explicit) = self.surface_override {
            return Some(explicit);
        }
        if self.is_dragging_or_resizing {
            return Some(SurfaceOverride::Style(SurfaceStyle::Translucent));
        }
        None
    }
}

impl ViewBuilder<'_> {
    /// 在 `36dp` 紧凑悬浮工具岛内放置 `28×28` 幽灵图标按钮（支持柔底 + `2px` 底部 Accent 激活态）。
    #[track_caller]
    pub fn compact_toolbar_button(&mut self, key: u64, desc: CompactToolbarButtonDesc) -> NodeId {
        let node = self.add(key, desc);
        self.world.set_debug_meta_if_absent(
            node,
            NodeDebugMeta::new("CompactToolbarButton").with_role_name("Button"),
        );
        node
    }

    /// 在 `36dp` 紧凑悬浮工具岛内插入 `1px×16dp` 竖向微分割线（`Token::DIVIDER`）。
    #[track_caller]
    pub fn compact_toolbar_divider(&mut self, key: u64) -> NodeId {
        let mut div_desc = RawNodeDesc::container()
            .width(Dim::px(1.0))
            .height(Dim::px(COMPACT_TOOLBAR_DIVIDER_HEIGHT))
            .fill_token(u32::from(Token::DIVIDER.raw()));
        div_desc.flex_shrink = 0.0;
        let node = self.container(key, div_desc, |_| {});
        self.world.set_debug_meta_if_absent(
            node,
            NodeDebugMeta::new("CompactToolbarDivider").with_role_name("Separator"),
        );
        node
    }

    /// 声明式挂载非阻断常驻/半常驻悬浮面（[`OverlayKind::FloatingChrome`]）。
    ///
    /// - 当关联的 [`IdleAutoHideController`] 处于完全隐藏态时，不挂载浮层条目、底板与命中热区并返回 `None`；
    /// - 挂载时统一经 [`SurfaceChrome::overlay`] 渲染底板，并自动接入 `AvoidanceSession` 与 `split_z` 合批；
    /// - 保证不抑制宿主与浮岛内部控件的托管 Tooltip、不抢占焦点、不触发轻关闭且不拦截兄弟滚动区滚轮；
    /// - 内部自由子树自动启用单 `Token::PRIMARY` 主 CTA 运行时守卫（第 2 个起降级为 `Secondary`）。
    #[track_caller]
    pub fn floating_surface(
        &mut self,
        key: u64,
        desc: FloatingSurfaceDesc,
        build: impl FnOnce(&mut Self),
    ) -> Option<NodeId> {
        if !desc.is_visible() {
            return None;
        }

        let effective_key = self.scoped_key(key);
        self.declared_overlays.insert(effective_key);
        let initial_bounds = Rect::new(desc.origin.x, desc.origin.y, 1.0, 1.0);
        let entry = OverlayEntry::floating_chrome(effective_key, initial_bounds);
        let _ = self
            .overlays
            .open_declared_with_escape(entry, false, self.focus);

        let mut initial_z = desc.effective_z_base();
        if desc.z_band == LayerTier::GlobalIsland
            && let Some(active) = self.window_content_overlay.active()
        {
            let floor_z = active
                .z_index
                .saturating_add(crate::flyout::WINDOW_OVERLAY_LAYER_STRIDE);
            initial_z = initial_z
                .max(floor_z)
                .min(crate::flyout::WINDOW_OVERLAY_SUBBAND_MAX.max(floor_z));
        }
        let margin = if desc.safe_margin.is_finite() && desc.safe_margin >= 0.0 {
            desc.safe_margin
        } else {
            DEFAULT_FLYOUT_SAFE_MARGIN
        };
        let safe_size = Vec2::new(
            (self.ctx.viewport.x - margin * 2.0).max(1.0),
            (self.ctx.viewport.y - margin * 2.0).max(1.0),
        );

        let opacity = desc.idle_opacity.clamp(0.0, 1.0);
        let mut container_desc = RawNodeDesc::container()
            .absolute()
            .radius(desc.radius)
            .padding(desc.padding.to_edges())
            .gap(desc.gap.max(0.0))
            .align(desc.align)
            .justify(desc.justify)
            .opacity(opacity)
            .flags(NodeFlags::CLIP)
            .z_index(unbound_abi::LayerDepth::from_packed(unbound_abi::PackedZ(
                initial_z,
            )))
            .portal_root();
        container_desc.direction = desc.direction as u8;
        container_desc.flex_shrink = 0.0;
        container_desc.inset = Edges::trbl(desc.origin.x, desc.origin.y, 0.0, 0.0);

        match desc.sizing.width {
            FlyoutExtent::Fixed(w) => {
                container_desc = container_desc.width(Dim::px(w.max(1.0).min(safe_size.x)));
            }
            FlyoutExtent::Auto { .. } | FlyoutExtent::Capped { .. } => {
                container_desc = container_desc.width(Dim::AUTO);
                container_desc.min_width = Dim::px(desc.sizing.width.resolved_min(safe_size.x));
                container_desc.max_width = Dim::px(desc.sizing.width.resolved_max(safe_size.x));
            }
        }
        match desc.sizing.height {
            FlyoutExtent::Fixed(h) => {
                container_desc = container_desc.height(Dim::px(h.max(1.0).min(safe_size.y)));
            }
            FlyoutExtent::Auto { .. } | FlyoutExtent::Capped { .. } => {
                container_desc = container_desc.height(Dim::AUTO);
                container_desc.min_height = Dim::px(desc.sizing.height.resolved_min(safe_size.y));
                container_desc.max_height = Dim::px(desc.sizing.height.resolved_max(safe_size.y));
            }
        }

        let parent_saved = core::mem::replace(&mut self.parent, self.world.root());
        let z_saved = core::mem::replace(&mut self.z_base, initial_z);
        let depth_saved = self.depth;
        self.depth = self.depth.saturating_add(1);

        let (_, overlay_node) =
            self.reconcile_node(key, container_desc, core::panic::Location::caller());
        self.world.set_debug_meta_if_absent(
            overlay_node,
            NodeDebugMeta::new("FloatingSurface").with_role_name("FloatingSurface"),
        );

        let pending_start = self.pending.len();
        let initial_override = desc.resolve_initial_surface_override();
        let chrome = SurfaceChrome::overlay(Rect::ZERO, initial_z)
            .with_node(effective_key)
            .with_radius(desc.radius)
            .with_elevation(desc.elevation)
            .with_opacity(opacity)
            .with_override_opt(initial_override);
        self.pending.push(PendingWidget {
            key: effective_key,
            node: overlay_node,
            spec: WidgetSpec::SurfaceChrome(chrome),
            z_base: initial_z,
            depth_z: crate::container_depth_z_offset(initial_z, self.depth.saturating_sub(1)),
        });

        self.parent = overlay_node;
        let cta_scope_saved = self
            .overlay_primary_cta_scope
            .replace((effective_key, false));
        let apply_child_opacity = opacity < 0.9999;
        if apply_child_opacity {
            self.pending.push(PendingWidget {
                key: 0,
                node: overlay_node,
                spec: WidgetSpec::OpacityScopeBegin { opacity },
                z_base: initial_z,
                depth_z: crate::container_depth_z_offset(initial_z, self.depth.saturating_sub(1)),
            });
        }
        self.with_owner_scope(effective_key, build);
        if apply_child_opacity {
            self.pending.push(PendingWidget {
                key: 0,
                node: overlay_node,
                spec: WidgetSpec::OpacityScopeEnd,
                z_base: initial_z,
                depth_z: crate::container_depth_z_offset(initial_z, self.depth.saturating_sub(1)),
            });
        }
        self.overlay_primary_cta_scope = cta_scope_saved;
        let pending_end = self.pending.len();

        self.depth = depth_saved;
        self.z_base = z_saved;
        self.parent = parent_saved;

        self.overlay_pending_ranges
            .push((effective_key, overlay_node, pending_start, pending_end));
        self.pending_flyout_placements.push(PendingFlyoutPlacement {
            overlay_key: effective_key,
            overlay_node,
            placement: FlyoutPlacement::Floating {
                origin: desc.origin,
            },
            sizing: desc.sizing,
            safe_margin: margin,
            kind: OverlayKind::FloatingChrome,
            parent_overlay: None,
            explicit_surface_override: desc.surface_override,
            is_dragging_or_resizing: desc.is_dragging_or_resizing,
            avoidance: desc.avoidance,
            auto_focus_scope: None,
            resizable: None,
            z_band_override: (desc.z_band == LayerTier::TopMost).then_some(LayerTier::TopMost),
            motion: unbound_widgets::OverlayMotionKind::None,
            pending_range: (pending_start, pending_end),
            virtual_content_height: None,
            virtual_body_node: None,
        });

        Some(overlay_node)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pill_preset_locks_radius_to_half_height_and_sanitizes_invalid_heights() {
        let pill_32 = FloatingSurfaceDesc::pill(Vec2::new(12.0, 24.0), 32.0);
        assert_eq!(pill_32.direction, FlexDirection::Row);
        assert_eq!(pill_32.sizing.height, FlyoutExtent::Fixed(32.0));
        assert_eq!(pill_32.radius(), 16.0);
        assert_eq!(pill_32.elevation(), OverlayElevationTier::Island);
        assert_eq!(pill_32.z_band, LayerTier::GlobalIsland);

        let pill_44 = FloatingSurfaceDesc::pill(Vec2::ZERO, 44.0);
        assert_eq!(pill_44.sizing.height, FlyoutExtent::Fixed(44.0));
        assert_eq!(pill_44.radius(), 22.0);

        for invalid in [0.0, -8.0, f32::NAN, f32::INFINITY] {
            let fallback = FloatingSurfaceDesc::pill(Vec2::ZERO, invalid);
            assert_eq!(
                fallback.sizing.height,
                FlyoutExtent::Fixed(COMPACT_TOOLBAR_HEIGHT)
            );
            assert_eq!(fallback.radius(), COMPACT_TOOLBAR_HEIGHT * 0.5);
        }
    }
}
