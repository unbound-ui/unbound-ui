//! 声明式常驻/半常驻非阻断悬浮面原语（[`FloatingSurfaceDesc`] 与 [`ViewBuilder::floating_surface`]）。
//!
//! 面向画布浮岛、悬浮工具条、媒体播控条与常驻状态 HUD，统一收敛以下能力（ADR-0126）：
//! 1. **非阻断浮层通道（[`OverlayKind::FloatingChrome`]）**：显式注册至 [`crate::OverlayManager`]，
//!    保证不抑制宿主窗口及浮岛内部控件的托管 Tooltip、不抢占焦点、不触发外部点击轻关闭、
//!    不消费默认 `Escape`，亦不拦截兄弟或底层常规滚动区滚轮；
//! 2. **统一表面材质（[`SurfaceChrome::overlay`]）**：自动响应全局 `SurfaceStyle`（Acrylic /
//!    Translucent / Solid / Flat）与高对比/无透明降级，彻底消除手写底板与非 Portal Z 序补丁；
//! 3. **Z 域硬分区（[`ZBand`]）**：默认落入 [`ZBand::WindowOverlay`]（`1_000..=9_999`），
//!    严格高于常规流与画布选框、低于 `Popup`/`Modal`，并支持按需切至 [`ZBand::TopMost`]；
//! 4. **可选分层避让与空闲自动隐藏**：按需组合 [`FlyoutAvoidanceConfig`]（接入视口级
//!    [`crate::avoidance_session::AvoidanceSession`]）与 [`IdleAutoHideController`]（空闲淡出与
//!    隐藏态零命中穿透），以及三档语义内边距 [`OverlayPaddingPreset`] 与动效契约 [`OverlayMotionKind`]。

use unbound_abi::{Align, Dim, Edges, FlexDirection, Justify, NodeFlags, RawNodeDesc, ZBand};
use unbound_math::{Rect, Vec2};
use unbound_theme::{SurfaceOverride, SurfaceStyle};
use unbound_widgets::overlay::{
    OverlayEntry, OverlayKind, OverlayMotionKind, OverlayPaddingPreset, ResolvedOverlayMotion,
};
use unbound_widgets::{ACRYLIC_OVERLAY_RADIUS, ACRYLIC_OVERLAY_SHADOW, SurfaceChrome};
use unbound_world::{NodeDebugMeta, NodeId};

use crate::flyout::{
    DEFAULT_FLYOUT_SAFE_MARGIN, FlyoutAvoidanceConfig, FlyoutExtent, FlyoutPlacement, FlyoutSizing,
    PendingFlyoutPlacement,
};
use crate::idle_auto_hide::{IdleAutoHideController, IdleAutoHidePhase};
use crate::{PendingWidget, ViewBuilder, WidgetSpec};

/// 默认常驻悬浮面子项间距（逻辑像素）。
pub const DEFAULT_FLOATING_SURFACE_GAP: f32 = 6.0;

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
    /// 圆角半径（默认 [`ACRYLIC_OVERLAY_RADIUS`] = `8.0dp`）。
    pub radius: f32,
    /// 海拔阴影模糊半径（默认 [`ACRYLIC_OVERLAY_SHADOW`]）。
    pub elevation_shadow: f32,
    /// 目标 Z 域分区（默认 [`ZBand::WindowOverlay`]；支持 [`ZBand::TopMost`] 顶层状态反馈）。
    pub z_band: ZBand,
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
    /// 创建默认横向非阻断悬浮面描述符（默认 `Compact` 内边距、`ZBand::WindowOverlay`、`Fade` 动效）。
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
            elevation_shadow: ACRYLIC_OVERLAY_SHADOW,
            z_band: ZBand::WindowOverlay,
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

    /// 创建纵向悬浮面板/浮岛描述符。
    #[must_use]
    pub fn column(origin: Vec2) -> Self {
        let mut desc = Self::row(origin);
        desc.direction = FlexDirection::Column;
        desc.align = Align::Stretch;
        desc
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

    /// 设置圆角半径（逻辑像素）。
    #[must_use]
    pub const fn with_radius(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }

    /// 设置海拔阴影模糊半径。
    #[must_use]
    pub const fn with_elevation_shadow(mut self, shadow: f32) -> Self {
        self.elevation_shadow = shadow;
        self
    }

    /// 设置目标 Z 域（仅允许非模态悬浮带 `WindowOverlay` 或 `TopMost`，其余自动归位至 `WindowOverlay`）。
    #[must_use]
    pub const fn with_z_band(mut self, band: ZBand) -> Self {
        self.z_band = match band {
            ZBand::TopMost => ZBand::TopMost,
            ZBand::Flow | ZBand::WindowOverlay | ZBand::Popup | ZBand::Modal => {
                ZBand::WindowOverlay
            }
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

    /// 解析悬浮面底板基准绘制深度（严格落入目标 [`ZBand`]）。
    #[must_use]
    pub const fn effective_z_base(&self) -> u16 {
        match self.z_band {
            ZBand::TopMost => ZBand::TOP_MOST_BASE,
            ZBand::Flow | ZBand::WindowOverlay | ZBand::Popup | ZBand::Modal => {
                ZBand::WINDOW_OVERLAY_BASE
            }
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
    /// 声明式挂载非阻断常驻/半常驻悬浮面（[`OverlayKind::FloatingChrome`]）。
    ///
    /// - 当关联的 [`IdleAutoHideController`] 处于完全隐藏态时，不挂载浮层条目、底板与命中热区并返回 `None`；
    /// - 挂载时统一经 [`SurfaceChrome::overlay`] 渲染底板，并自动接入 `AvoidanceSession` 与 `split_z` 合批；
    /// - 保证不抑制宿主与浮岛内部控件的托管 Tooltip、不抢占焦点、不触发轻关闭且不拦截兄弟滚动区滚轮。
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

        let initial_z = desc.effective_z_base();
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
            .z_index(i32::from(initial_z))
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
            .with_shadow(desc.elevation_shadow)
            .with_opacity(opacity)
            .with_override_opt(initial_override);
        self.pending.push(PendingWidget {
            key: effective_key,
            node: overlay_node,
            spec: WidgetSpec::SurfaceChrome(chrome),
            z_base: initial_z,
        });

        self.parent = overlay_node;
        let apply_child_opacity = opacity < 0.9999;
        if apply_child_opacity {
            self.pending.push(PendingWidget {
                key: 0,
                node: overlay_node,
                spec: WidgetSpec::OpacityScopeBegin { opacity },
                z_base: initial_z,
            });
        }
        build(self);
        if apply_child_opacity {
            self.pending.push(PendingWidget {
                key: 0,
                node: overlay_node,
                spec: WidgetSpec::OpacityScopeEnd,
                z_base: initial_z,
            });
        }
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
            z_band_override: (desc.z_band == ZBand::TopMost).then_some(ZBand::TopMost),
            motion: unbound_widgets::OverlayMotionKind::None,
        });

        Some(overlay_node)
    }
}
