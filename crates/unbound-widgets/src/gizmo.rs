
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_canvas::{Handle, SnapGuide};
use unbound_gpu::data::{GpuPrimitiveInstance, PrimType, SubElement};
use unbound_input::{CursorKind, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{curve_stroke, glyphs, instance, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, WidgetOutput};

pub const GRIP_SIZE: f32 = 8.0;
pub const ROTATE_GRIP: f32 = 10.0;
pub const ROTATE_OFFSET: f32 = 22.0;
pub const SIZE_BUBBLE: f32 = 20.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GizmoDesc {
    pub bounds: Rect,
    pub zoom: f32,
    pub rotate_offset: f32,
    pub rotation: f32,
    pub show_size: bool,
    pub z: u16,
}

impl GizmoDesc {
    #[must_use]
    pub fn new(bounds: Rect, zoom: f32) -> Self {
        Self {
            bounds,
            zoom: if zoom > 0.0 { zoom } else { 1.0 },
            rotate_offset: ROTATE_OFFSET,
            rotation: 0.0,
            show_size: true,
            z: 900,
        }
    }

    #[must_use]
    pub fn with_rotation(mut self, radians: f32) -> Self {
        self.rotation = if radians.is_finite() { radians } else { 0.0 };
        self
    }

    #[must_use]
    pub fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn without_size(mut self) -> Self {
        self.show_size = false;
        self
    }

    #[must_use]
    pub fn line_width(&self) -> f32 {
        (1.0 / self.zoom).clamp(0.5, 2.0)
    }

    #[must_use]
    pub fn grip_rect(&self, handle: Handle) -> Rect {
        grip_rect_rotated(self.bounds, self.rotation, self.rotate_offset, handle)
    }

    #[must_use]
    pub fn grip_at(&self, point: Vec2, radius: f32) -> Option<Handle> {
        Handle::hit_rotated(
            self.bounds,
            self.rotation,
            point,
            radius,
            self.rotate_offset,
        )
    }

    #[must_use]
    pub fn size_bubble_rect(&self, width: f32) -> Rect {
        let max_y = if self.rotation.abs() > 1e-6 {
            Handle::obb_corners(self.bounds, self.rotation)
                .into_iter()
                .map(|c| c.y)
                .fold(self.bounds.max().y, f32::max)
        } else {
            self.bounds.max().y
        };
        Rect::new(
            self.bounds.center().x - width * 0.5,
            max_y + 12.0,
            width,
            SIZE_BUBBLE,
        )
    }
}

#[must_use]
pub fn grip_rect_for(bounds: Rect, rotate_offset: f32, handle: Handle) -> Rect {
    grip_rect_rotated(bounds, 0.0, rotate_offset, handle)
}

#[must_use]
pub fn grip_rect_rotated(bounds: Rect, rotation: f32, rotate_offset: f32, handle: Handle) -> Rect {
    let centre = handle.position_rotated(bounds, rotation, rotate_offset);
    let size = if handle == Handle::Rotate {
        ROTATE_GRIP
    } else {
        GRIP_SIZE
    };
    Rect::new(centre.x - size * 0.5, centre.y - size * 0.5, size, size)
}

#[derive(Clone, Debug)]
pub struct GizmoOutput {
    pub output: WidgetOutput,
    pub hits: Vec<(Handle, HitRegion)>,
    pub bubble: Option<Rect>,
}

#[must_use]
pub fn emit_gizmo(
    node: u64,
    desc: &GizmoDesc,
    preview: Option<(Handle, Rect)>,
    guides: &[SnapGuide],
    size_glyphs: &[GlyphQuad],
    control: ControlState,
) -> GizmoOutput {
    let width = desc.line_width();
    let bounds = preview.map_or(desc.bounds, |(_, bounds)| bounds);
    let mut primitives: Vec<GpuPrimitiveInstance> = Vec::new();
    let mut payloads = Vec::new();
    let is_rotated = desc.rotation.abs() > 1e-6 && desc.rotation.is_finite();
    if is_rotated {
        let corners = Handle::obb_corners(bounds, desc.rotation);
        for edge in 0..4 {
            let start = corners[edge];
            let end = corners[(edge + 1) % 4];
            curve_stroke(
                [start.x, start.y],
                [end.x, end.y],
                width,
                Token::PRIMARY,
                desc.z,
                &mut primitives,
                &mut payloads,
            );
        }
        let north = Handle::North.position_rotated(bounds, desc.rotation, desc.rotate_offset);
        let rotate_pos = Handle::Rotate.position_rotated(bounds, desc.rotation, desc.rotate_offset);
        curve_stroke(
            [north.x, north.y],
            [rotate_pos.x, rotate_pos.y],
            width,
            Token::PRIMARY,
            desc.z,
            &mut primitives,
            &mut payloads,
        );
    } else {
        primitives.push(instance(
            bounds,
            [0.0; 4],
            Token::NONE,
            Token::PRIMARY,
            width,
            0.0,
            PrimType::Stroke,
            SubElement::Border,
            desc.z,
        ));
    }

    for guide in guides {
        let rect = match guide.axis {
            unbound_canvas::Axis::X => Rect::new(
                guide.coordinate - 0.5,
                guide.start,
                1.0,
                (guide.end - guide.start).max(1.0),
            ),
            unbound_canvas::Axis::Y => Rect::new(
                guide.start,
                guide.coordinate - 0.5,
                (guide.end - guide.start).max(1.0),
                1.0,
            ),
        };
        primitives.push(surface(rect, 0.0, Token::SNAP_GUIDE, desc.z + 1));
    }

    let mut hits = Vec::with_capacity(Handle::ALL.len());
    let mut focus_visual = None;
    for handle in Handle::ALL {
        let grip = grip_rect_rotated(bounds, desc.rotation, desc.rotate_offset, handle);
        let radius = grip.size.x * 0.5;
        primitives.push(surface(grip, radius, Token::SURFACE_RAISED, desc.z + 1));
        let ink = if preview.is_some_and(|(active, _)| active == handle) {
            Token::PRIMARY
        } else {
            Token::OUTLINE_STRONG
        };
        primitives.push(surface(grip.inflate(width), radius + width, ink, desc.z));
        if handle == Handle::SouthEast {
            focus_visual = control
                .focus_visible
                .then(|| crate::FocusVisualSpec::standard(grip, 3.0));
        }
        hits.push((
            handle,
            HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), grip.inflate(2.0))
                .with_cursor(CursorKind::for_handle(handle)),
        ));
    }

    let bubble = desc.show_size.then(|| {
        let rect = desc.size_bubble_rect(96.0);
        primitives.push(surface(rect, 6.0, Token::HUD_BG, desc.z + 2));
        glyphs(
            size_glyphs,
            Token::HUD_TEXT,
            desc.z + 3,
            &mut primitives,
            &mut payloads,
        );
        rect
    });

    let mut a11y = A11yNode::new(Role::Group, "Transform gizmo", bounds).clickable();
    a11y.value = format!("{:.0} × {:.0}", bounds.size.x, bounds.size.y);

    GizmoOutput {
        output: WidgetOutput {
            primitives,
            payloads,
            hit: None,
            a11y: Some(a11y),
            focusable: false,
            focus_visual,
            ..Default::default()
        },
        hits,
        bubble,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_canvas::{Axis, HandleDrag, Modifiers, SnapKind};

    fn desc() -> GizmoDesc {
        GizmoDesc::new(Rect::new(100.0, 100.0, 200.0, 100.0), 2.0)
    }

    #[test]
    fn grips_sit_on_the_eight_edges_and_the_rotation_grip_above() {
        let desc = desc();
        assert_eq!(
            desc.grip_rect(Handle::NorthWest).origin,
            Vec2::new(96.0, 96.0)
        );
        assert_eq!(
            desc.grip_rect(Handle::SouthEast).origin,
            Vec2::new(296.0, 196.0)
        );
        let rotate = desc.grip_rect(Handle::Rotate);
        assert!(rotate.center().y < desc.bounds.origin.y);
        assert_eq!(rotate.center().x, desc.bounds.center().x);
    }

    #[test]
    fn the_hairline_is_screen_constant() {
        assert_eq!(desc().line_width(), 0.5);
        assert_eq!(
            GizmoDesc::new(Rect::new(0.0, 0.0, 1.0, 1.0), 1.0).line_width(),
            1.0
        );
    }

    #[test]
    fn a_grip_is_hit_within_its_radius() {
        let desc = desc();
        let centre = Handle::East.position(desc.bounds, desc.rotate_offset);
        assert_eq!(
            desc.grip_at(centre + Vec2::new(2.0, 0.0), 8.0),
            Some(Handle::East)
        );
        assert!(desc.grip_at(centre + Vec2::new(40.0, 40.0), 8.0).is_none());
    }

    #[test]
    fn a_drag_preview_moves_the_outline_and_the_bubble() {
        let desc = desc();
        let drag = HandleDrag::new(Handle::SouthEast, desc.bounds, desc.bounds.max(), 0.0);
        let preview = drag.preview(desc.bounds.max() + Vec2::new(20.0, 10.0), Modifiers::NONE);
        let guides = [SnapGuide {
            axis: Axis::X,
            coordinate: 320.0,
            start: 0.0,
            end: 500.0,
            kind: SnapKind::Right,
        }];
        let output = emit_gizmo(
            4,
            &desc,
            Some((Handle::SouthEast, preview)),
            &guides,
            &[],
            ControlState::default(),
        );
        assert_eq!(output.hits.len(), Handle::ALL.len());
        assert!(output.bubble.is_some());
        let outline = &output.output.primitives[0];
        assert_eq!(outline.size, [preview.size.x, preview.size.y]);
    }

    #[test]
    fn every_grip_carries_the_right_cursor() {
        let output = emit_gizmo(4, &desc(), None, &[], &[], ControlState::default());
        for (handle, hit) in &output.hits {
            assert_eq!(hit.cursor, Some(CursorKind::for_handle(*handle)));
        }
    }

    #[test]
    fn the_gizmo_announces_the_selection_size() {
        let output = emit_gizmo(4, &desc(), None, &[], &[], ControlState::default());
        let a11y = output.output.a11y.expect("gizmo");
        assert_eq!(a11y.role, Role::Group);
        assert_eq!(a11y.value, "200 × 100");
    }

    #[test]
    fn stable_shape_across_states() {
        let desc = desc();
        let mut counts = Vec::new();
        for phase in [
            crate::PointerPhase::Idle,
            crate::PointerPhase::Hovered,
            crate::PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let control = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        let output = emit_gizmo(4, &desc, None, &[], &[], control);
                        counts.push(output.output.primitives.len());
                    }
                }
            }
        }
        assert!(
            counts.windows(2).all(|pair| pair[0] == pair[1]),
            "{counts:?}"
        );
    }

    #[test]
    fn rotated_obb_gizmo_places_grips_hits_and_edges_at_rotated_coords() {
        let angle = core::f32::consts::FRAC_PI_2;
        let desc = desc().with_rotation(angle);
        let center = desc.bounds.center();

        let rot_grip = desc.grip_rect(Handle::Rotate);
        assert!((rot_grip.center().x - (center.x + 50.0 + desc.rotate_offset)).abs() < 1e-4);
        assert!((rot_grip.center().y - center.y).abs() < 1e-4);
        assert_eq!(
            desc.grip_at(rot_grip.center() + Vec2::new(1.0, -1.0), 8.0),
            Some(Handle::Rotate)
        );

        let output = emit_gizmo(7, &desc, None, &[], &[], ControlState::default());
        assert_eq!(output.hits.len(), Handle::ALL.len());
        let rot_hit = output
            .hits
            .iter()
            .find(|(h, _)| *h == Handle::Rotate)
            .expect("rotate hit");
        assert!((rot_hit.1.bounds.center().x - rot_grip.center().x).abs() < 1e-4);
        assert!((rot_hit.1.bounds.center().y - rot_grip.center().y).abs() < 1e-4);
        let curve_count = output
            .output
            .primitives
            .iter()
            .filter(|prim| prim.prim_type() == PrimType::Curve)
            .count();
        assert_eq!(curve_count, 5);
    }
}
