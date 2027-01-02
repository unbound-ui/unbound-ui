use unbound_a11y::A11yNode;
use unbound_abi::{Align, Dim, Edges, FlexDirection, Justify, LayerTier, NodeFlags, RawNodeDesc};
use unbound_input::{CursorKind, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_theme::{
    OverlayElevationTier, ResolvedFloatingSurface, SurfaceOverride, SurfaceStyle, TabActiveStyle,
    Token,
};
use unbound_widgets::ergonomics::{
    UiWidget, WidgetInputEvent, WidgetReduceCtx, WidgetReduceOutcome,
};
use unbound_widgets::overlay::{
    OverlayEntry, OverlayKind, OverlayMotionKind, OverlayPaddingPreset, ResolvedOverlayMotion,
};
use unbound_widgets::primitive::{outlined, surface};
use unbound_widgets::shell::push_widget_icon_command;
use unbound_widgets::{
    ACRYLIC_OVERLAY_RADIUS, CONTROL_LAYER, ControlState, FloatingSurfaceSpec, FocusVisualSpec,
    PointerPhase, SurfaceChrome, TextCtx, WidgetIcon, WidgetOutput,
};
use unbound_world::{NodeDebugMeta, NodeId};

use crate::flyout::{
    DEFAULT_FLYOUT_SAFE_MARGIN, FlyoutAvoidanceConfig, FlyoutExtent, FlyoutPlacement, FlyoutSizing,
    PendingFlyoutPlacement,
};
use crate::idle_auto_hide::{IdleAutoHideController, IdleAutoHidePhase};
use crate::{PendingWidget, ViewBuilder, WidgetSpec};

pub const DEFAULT_FLOATING_SURFACE_GAP: f32 = 6.0;
pub const COMPACT_TOOLBAR_HEIGHT: f32 = 36.0;
pub const COMPACT_TOOLBAR_BUTTON_SIZE: f32 = 28.0;
pub const COMPACT_TOOLBAR_BUTTON_RADIUS: f32 = 4.0;
pub const COMPACT_TOOLBAR_GAP: f32 = 4.0;
pub const COMPACT_TOOLBAR_DIVIDER_HEIGHT: f32 = 16.0;
pub const COMPACT_TOOLBAR_ACTIVE_INDICATOR_HEIGHT: f32 = 2.0;

#[derive(Clone, Debug, PartialEq)]
pub struct CompactToolbarButtonDesc {
    pub icon: WidgetIcon,
    pub label: String,
    pub active: bool,
    pub disabled: bool,
    pub size: f32,
    pub radius: f32,
    pub active_style: Option<TabActiveStyle>,
    pub z: u16,
}

impl CompactToolbarButtonDesc {
    #[must_use]
    pub fn new(icon: impl Into<WidgetIcon>, label: impl Into<String>) -> Self {
        Self {
            icon: icon.into(),
            label: label.into(),
            active: false,
            disabled: false,
            size: COMPACT_TOOLBAR_BUTTON_SIZE,
            radius: COMPACT_TOOLBAR_BUTTON_RADIUS,
            active_style: None,
            z: 702,
        }
    }

    #[must_use]
    pub const fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    #[must_use]
    pub const fn with_active_style(mut self, active_style: TabActiveStyle) -> Self {
        self.active_style = Some(active_style);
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
        let active_tokens = self.active_style.unwrap_or_default().tokens();

        let mut primitives = Vec::with_capacity(1);
        if active {
            let border_w = if active_tokens.border_token == Token::NONE {
                0.0
            } else {
                1.0
            };
            primitives.push(outlined(
                rect,
                self.radius,
                active_tokens.fill_token,
                active_tokens.border_token,
                border_w,
                0.0,
                self.z,
            ));
        } else {
            let fill = if disabled {
                Token::NONE
            } else {
                match control.phase {
                    PointerPhase::Hovered => Token::CONTROL_HOVER,
                    PointerPhase::Pressed => Token::NAV_SELECTED,
                    PointerPhase::Idle => Token::NONE,
                }
            };
            primitives.push(surface(rect, self.radius, fill, self.z));
        }

        let fg = if disabled {
            Token::TEXT_DISABLED
        } else if active {
            active_tokens.text_token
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

#[derive(Clone, Debug, PartialEq)]
pub struct FloatingSurfaceDesc {
    pub origin: Vec2,
    pub direction: FlexDirection,
    pub sizing: FlyoutSizing,
    pub padding: OverlayPaddingPreset,
    pub gap: f32,
    radius: f32,
    radius_locked: bool,
    elevation: OverlayElevationTier,
    pub z_band: LayerTier,
    pub surface_override: Option<SurfaceOverride>,
    pub floating_surface: Option<FloatingSurfaceSpec>,
    pub avoidance: Option<FlyoutAvoidanceConfig>,
    pub constrain_to_rect: Option<Rect>,
    pub safe_margin: f32,
    pub motion: OverlayMotionKind,
    pub align: Align,
    pub justify: Justify,
    pub idle_opacity: f32,
    pub idle_hidden: bool,
    pub is_dragging_or_resizing: bool,
}

impl FloatingSurfaceDesc {
    #[must_use]
    pub fn new(origin: Vec2) -> Self {
        Self::row(origin)
    }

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
            radius_locked: false,
            elevation: OverlayElevationTier::Island,
            z_band: LayerTier::GlobalIsland,
            surface_override: None,
            floating_surface: None,
            avoidance: None,
            constrain_to_rect: None,
            safe_margin: DEFAULT_FLYOUT_SAFE_MARGIN,
            motion: OverlayMotionKind::Fade,
            align: Align::Center,
            justify: Justify::default(),
            idle_opacity: 1.0,
            idle_hidden: false,
            is_dragging_or_resizing: false,
        }
    }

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
            radius_locked: false,
            elevation: OverlayElevationTier::Island,
            z_band: LayerTier::GlobalIsland,
            surface_override: None,
            floating_surface: None,
            avoidance: None,
            constrain_to_rect: None,
            safe_margin: DEFAULT_FLYOUT_SAFE_MARGIN,
            motion: OverlayMotionKind::Fade,
            align: Align::Center,
            justify: Justify::default(),
            idle_opacity: 1.0,
            idle_hidden: false,
            is_dragging_or_resizing: false,
        }
    }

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
        desc.radius_locked = true;
        desc
    }

    #[must_use]
    pub fn column(origin: Vec2) -> Self {
        let mut desc = Self::row(origin);
        desc.direction = FlexDirection::Column;
        desc.align = Align::Stretch;
        desc
    }

    #[must_use]
    pub const fn radius(&self) -> f32 {
        self.radius
    }

    #[must_use]
    pub const fn elevation(&self) -> OverlayElevationTier {
        self.elevation
    }

    #[must_use]
    pub const fn elevation_shadow(&self) -> f32 {
        self.elevation.shadow_radius()
    }

    #[must_use]
    pub const fn with_direction(mut self, direction: FlexDirection) -> Self {
        self.direction = direction;
        self
    }

    #[must_use]
    pub const fn with_sizing(mut self, sizing: FlyoutSizing) -> Self {
        self.sizing = sizing;
        self
    }

    #[must_use]
    pub const fn with_width(mut self, width: FlyoutExtent) -> Self {
        self.sizing.width = width;
        self
    }

    #[must_use]
    pub const fn with_height(mut self, height: FlyoutExtent) -> Self {
        self.sizing.height = height;
        self
    }

    #[must_use]
    pub const fn with_padding_preset(mut self, preset: OverlayPaddingPreset) -> Self {
        self.padding = preset;
        self
    }

    #[must_use]
    pub const fn with_gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    #[must_use]
    pub const fn with_z_band(mut self, band: LayerTier) -> Self {
        self.z_band = match band {
            LayerTier::TopMost => LayerTier::TopMost,
            _ => LayerTier::GlobalIsland,
        };
        self
    }

    #[must_use]
    pub const fn with_surface_override(mut self, surface_override: SurfaceOverride) -> Self {
        self.surface_override = Some(surface_override);
        self
    }

    #[must_use]
    pub const fn with_floating_surface(mut self, surface: ResolvedFloatingSurface) -> Self {
        self.floating_surface = Some(FloatingSurfaceSpec::Resolved(surface));
        self
    }

    #[must_use]
    pub const fn with_floating_spec(mut self, spec: FloatingSurfaceSpec) -> Self {
        self.floating_surface = Some(spec);
        self
    }

    #[must_use]
    pub fn with_avoidance(mut self, avoidance: FlyoutAvoidanceConfig) -> Self {
        self.avoidance = Some(avoidance);
        self
    }

    #[must_use]
    pub const fn with_constrain_to_rect(mut self, rect: Rect) -> Self {
        self.constrain_to_rect = Some(rect);
        self
    }

    #[must_use]
    pub const fn with_safe_margin(mut self, margin: f32) -> Self {
        self.safe_margin = margin;
        self
    }

    #[must_use]
    pub const fn with_motion(mut self, motion: OverlayMotionKind) -> Self {
        self.motion = motion;
        self
    }

    #[must_use]
    pub const fn with_align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }

    #[must_use]
    pub const fn with_justify(mut self, justify: Justify) -> Self {
        self.justify = justify;
        self
    }

    #[must_use]
    pub const fn with_dragging_or_resizing(mut self, active: bool) -> Self {
        self.is_dragging_or_resizing = active;
        self
    }

    #[must_use]
    pub fn with_idle_auto_hide(mut self, controller: &IdleAutoHideController) -> Self {
        self.idle_opacity = controller.opacity().clamp(0.0, 1.0);
        self.idle_hidden =
            controller.phase() == IdleAutoHidePhase::Hidden || !controller.is_hit_testable();
        self
    }

    #[must_use]
    pub const fn resolved_motion(&self, reduced_motion: bool) -> ResolvedOverlayMotion {
        self.motion.resolve(reduced_motion)
    }

    #[must_use]
    pub fn is_visible(&self) -> bool {
        !self.idle_hidden && self.idle_opacity.is_finite() && self.idle_opacity > 0.01
    }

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
    #[track_caller]
    pub fn compact_toolbar_button(
        &mut self,
        key: u64,
        mut desc: CompactToolbarButtonDesc,
    ) -> NodeId {
        if desc.active_style.is_none() {
            desc.active_style = Some(self.ctx.tab_active_style);
        }
        if self.ctx.has_resolved_theme
            && (desc.radius - COMPACT_TOOLBAR_BUTTON_RADIUS).abs() < f32::EPSILON
        {
            desc.radius = self.ctx.floating_metrics.cluster_radius;
        }
        let node = self.add(key, desc);
        self.world.set_debug_meta_if_absent(
            node,
            NodeDebugMeta::new("CompactToolbarButton").with_role_name("Button"),
        );
        node
    }

    #[track_caller]
    pub fn compact_toolbar_divider(&mut self, key: u64) -> NodeId {
        let divider_token = if self.ctx.has_resolved_theme {
            Token::FLOATING_GLASS_SUBTLE_DIVIDER
        } else {
            Token::DIVIDER
        };
        let mut div_desc = RawNodeDesc::container()
            .width(Dim::px(1.0))
            .height(Dim::px(COMPACT_TOOLBAR_DIVIDER_HEIGHT))
            .fill_token(u32::from(divider_token.raw()));
        div_desc.flex_shrink = 0.0;
        let node = self.container(key, div_desc, |_| {});
        self.world.set_debug_meta_if_absent(
            node,
            NodeDebugMeta::new("CompactToolbarDivider").with_role_name("Separator"),
        );
        node
    }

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
        let constraint_bounds =
            crate::flyout::resolve_constraint_bounds(self.viewport_rect(), desc.constrain_to_rect);
        let safe_size = Vec2::new(
            (constraint_bounds.size.x - margin * 2.0).max(1.0),
            (constraint_bounds.size.y - margin * 2.0).max(1.0),
        );

        let opacity = desc.idle_opacity.clamp(0.0, 1.0);
        let style_patch = self.ctx.canvas_toolbar_style;
        let effective_radius = if desc.radius_locked {
            desc.radius
        } else if self.ctx.has_resolved_theme {
            style_patch
                .radius
                .unwrap_or(self.ctx.floating_metrics.bar_outer_radius)
        } else {
            desc.radius
        };
        let mut container_desc = RawNodeDesc::container()
            .absolute()
            .radius(effective_radius)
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
        let floating_spec = desc.floating_surface.or(Some(FloatingSurfaceSpec::Resolved(
            self.ctx.floating_surface,
        )));
        let mut chrome = SurfaceChrome::overlay(Rect::ZERO, initial_z)
            .with_node(effective_key)
            .with_radius(effective_radius)
            .with_elevation(desc.elevation)
            .with_opacity(opacity)
            .with_override_opt(initial_override)
            .with_floating_spec(floating_spec);
        if let Some(border_width) = style_patch.border_width {
            chrome = chrome.with_border_width(border_width);
        }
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
            constrain_to_rect: desc.constrain_to_rect,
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

    #[test]
    fn compact_toolbar_button_respects_all_tab_active_styles_without_bottom_bar() {
        let rect = Rect::new(
            10.0,
            10.0,
            COMPACT_TOOLBAR_BUTTON_SIZE,
            COMPACT_TOOLBAR_BUTTON_SIZE,
        );
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        for style in TabActiveStyle::ALL {
            let desc = CompactToolbarButtonDesc::new(unbound_icons::FluentIcon::Edit, "Edit")
                .active(true)
                .with_active_style(style);
            let out = desc.emit_laid_out(1, rect, ControlState::default(), &(), &mut text_ctx);
            let expected = style.tokens();

            assert_eq!(out.primitives.len(), 1);
            assert_eq!(
                out.primitives[0].fill_token_or_uv,
                u32::from(expected.fill_token.raw())
            );
            assert_eq!(
                out.primitives[0].border_token_or_tex,
                u32::from(expected.border_token.raw())
            );
            assert_eq!(out.icons.len(), 1);
            assert_eq!(out.icons[0].options.color, expected.text_token);
        }
    }
}
