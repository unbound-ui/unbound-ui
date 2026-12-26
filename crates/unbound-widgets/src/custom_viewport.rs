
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

pub const CUSTOM_VIEWPORT_RADIUS: f32 = 8.0;

pub const CUSTOM_VIEWPORT_DEFAULT_Z: u16 = 690;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum HitTest {
    #[default]
    Hit,
    Ignore,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewportOverlayRegion {
    pub node_id: u64,
    pub rect: Rect,
    pub z: u32,
    pub hit_test: HitTest,
}

impl ViewportOverlayRegion {
    #[must_use]
    pub const fn new(node_id: u64, rect: Rect, z: u32) -> Self {
        Self {
            node_id,
            rect,
            z,
            hit_test: HitTest::Hit,
        }
    }

    #[must_use]
    pub const fn with_hit_test(mut self, hit_test: HitTest) -> Self {
        self.hit_test = hit_test;
        self
    }

    #[must_use]
    pub const fn ignore(node_id: u64, rect: Rect, z: u32) -> Self {
        Self::new(node_id, rect, z).with_hit_test(HitTest::Ignore)
    }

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ViewportPointerAction {
    Press,
    Move,
    Release,
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ViewportPointerOutcome {
    DeliveredToViewport,
    SwallowedByOverlay {
        overlay_node: u64,
    },
    Ignored,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ViewportWheelOutcome {
    DeliveredToViewport {
        consumed: bool,
    },
    SwallowedByOverlay {
        overlay_node: u64,
    },
    Ignored,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ViewportInputArbiter {
    swallowed_until_released: Option<u64>,
    viewport_captured: bool,
}

impl ViewportInputArbiter {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            swallowed_until_released: None,
            viewport_captured: false,
        }
    }

    #[must_use]
    pub const fn is_swallowed_until_released(&self) -> bool {
        self.swallowed_until_released.is_some()
    }

    #[must_use]
    pub const fn swallowed_overlay_node(&self) -> Option<u64> {
        self.swallowed_until_released
    }

    #[must_use]
    pub const fn is_viewport_captured(&self) -> bool {
        self.viewport_captured
    }

    pub fn reset(&mut self) {
        self.swallowed_until_released = None;
        self.viewport_captured = false;
    }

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

#[derive(Debug, Clone, PartialEq)]
pub struct CustomViewportDesc<'a> {
    pub viewport_id: ViewportId,
    pub size: Vec2,
    pub radius: [f32; 4],
    pub border_width: f32,
    pub border_color: Token,
    pub tint: Token,
    pub opacity: f32,
    pub render_scale: f32,
    pub placeholder_color: Token,
    pub fallback_external_texture: Option<u64>,
    pub texture_slot: Option<u32>,
    pub interactive: bool,
    pub suppress_middle_auto_scroll: bool,
    pub consume_wheel: bool,
    pub cursor: CursorKind,
    pub alt: &'a str,
    pub z: u16,
}

impl Default for CustomViewportDesc<'_> {
    fn default() -> Self {
        Self::new(ViewportId::new(1))
    }
}

impl<'a> CustomViewportDesc<'a> {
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

    #[must_use]
    pub const fn with_size(mut self, size: Vec2) -> Self {
        self.size = size;
        self
    }

    #[must_use]
    pub const fn with_radius(mut self, radius: [f32; 4]) -> Self {
        self.radius = radius;
        self
    }

    #[must_use]
    pub const fn with_border(mut self, width: f32, color: Token) -> Self {
        self.border_width = width;
        self.border_color = color;
        self
    }

    #[must_use]
    pub const fn with_tint(mut self, tint: Token) -> Self {
        self.tint = tint;
        self
    }

    #[must_use]
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self
    }

    #[must_use]
    pub fn with_render_scale(mut self, render_scale: f32) -> Self {
        self.render_scale = clamp_render_scale(render_scale);
        self
    }

    #[must_use]
    pub const fn with_placeholder_color(mut self, color: Token) -> Self {
        self.placeholder_color = color;
        self
    }

    #[must_use]
    pub const fn with_fallback_external_texture(mut self, texture: Option<u64>) -> Self {
        self.fallback_external_texture = texture;
        self
    }

    #[must_use]
    pub const fn with_texture_slot(mut self, slot: Option<u32>) -> Self {
        self.texture_slot = slot;
        self
    }

    #[must_use]
    pub const fn with_interactive(mut self, interactive: bool) -> Self {
        self.interactive = interactive;
        self
    }

    #[must_use]
    pub const fn hit_test(&self) -> HitTest {
        if self.interactive {
            HitTest::Hit
        } else {
            HitTest::Ignore
        }
    }

    #[must_use]
    pub const fn with_hit_test(mut self, hit_test: HitTest) -> Self {
        self.interactive = matches!(hit_test, HitTest::Hit);
        self
    }

    #[must_use]
    pub const fn with_suppress_middle_auto_scroll(mut self, suppress: bool) -> Self {
        self.suppress_middle_auto_scroll = suppress;
        self
    }

    #[must_use]
    pub const fn with_consume_wheel(mut self, consume: bool) -> Self {
        self.consume_wheel = consume;
        self
    }

    #[must_use]
    pub const fn with_cursor(mut self, cursor: CursorKind) -> Self {
        self.cursor = cursor;
        self
    }

    #[must_use]
    pub const fn with_alt(mut self, alt: &'a str) -> Self {
        self.alt = alt;
        self
    }

    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }
}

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
            ViewportOverlayRegion::ignore(100, viewport_rect, 10),
            ViewportOverlayRegion::new(201, Rect::new(16.0, 16.0, 96.0, 32.0), 20),
        ];

        let mut arbiter = ViewportInputArbiter::new();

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
