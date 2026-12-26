
use unbound_gpu::data::{GpuClipNode, GpuPayload, GpuPrimitiveInstance, PrimType, SubElement};
use unbound_input::{HitLayer, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;

use crate::overlay::{OverlayEntry, PlacedPopup, Placement};
use crate::primitive::instance;
use crate::surface_chrome::{OverlayElevationTier, SurfaceChrome, SurfaceOverride, SurfaceStyle};
use crate::{ControlState, SceneCollector, WidgetDesc, WidgetOutput};

pub const POPOVER_SHADOW: f32 = OverlayElevationTier::Flyout.shadow_radius();
pub const POPOVER_RADIUS: f32 = 8.0;
pub const POPOVER_BORDER_WIDTH: f32 = 1.0;
const ARROW_SIZE: f32 = 8.0;
const ARROW_STROKE: f32 = 1.0;

#[derive(Clone, Debug, PartialEq)]
pub struct PopoverDesc {
    pub anchor: Rect,
    pub viewport: Rect,
    pub size: Vec2,
    pub placement: Placement,
    pub radius: f32,
    pub z: u16,
    pub backdrop_blur: f32,
    pub show_arrow: bool,
    pub surface_override: Option<SurfaceOverride>,
}

impl PopoverDesc {
    #[must_use]
    pub fn new(anchor: Rect, viewport: Rect, size: Vec2) -> Self {
        Self {
            anchor,
            viewport,
            size,
            placement: Placement::BottomStart,
            radius: 8.0,
            z: 900,
            backdrop_blur: crate::overlay::AcrylicPreset::Transient.default_blur(),
            show_arrow: false,
            surface_override: None,
        }
    }

    #[must_use]
    pub const fn with_surface_override(mut self, surface_override: SurfaceOverride) -> Self {
        self.surface_override = Some(surface_override);
        self
    }

    #[must_use]
    pub fn placed(&self) -> PlacedPopup {
        let min_size = Vec2::new(self.size.x.min(120.0), self.size.y.min(64.0));
        crate::overlay::place_adaptive_popup(
            self.anchor,
            self.size,
            min_size,
            self.viewport,
            self.placement,
            crate::overlay::TOOLTIP_VIEWPORT_MARGIN,
        )
    }

    #[must_use]
    pub fn rect(&self) -> Rect {
        self.placed().rect
    }
}

#[derive(Clone, Debug)]
pub struct PopoverWidget {
    pub node: u64,
    pub anchor_node: u64,
    pub desc: PopoverDesc,
}

impl WidgetDesc for PopoverWidget {
    fn rect(&self) -> Rect {
        self.desc.rect()
    }

    fn key(&self) -> u64 {
        self.node
    }

    fn emit(&self, state: ControlState, _glyphs: &mut [unbound_text::GlyphQuad]) -> WidgetOutput {
        emit_popover(self.node, self.anchor_node, &self.desc, state).output
    }
}

#[derive(Clone, Debug)]
pub struct PopoverOutput {
    pub output: WidgetOutput,
    pub entry: OverlayEntry,
    pub backdrop: Option<crate::overlay::BackdropRequest>,
}

#[must_use]
pub fn emit_popover(
    node: u64,
    anchor_node: u64,
    desc: &PopoverDesc,
    state: ControlState,
) -> PopoverOutput {
    let placed = desc.placed();
    let rect = placed.rect;
    let radii = [desc.radius; 4];
    let effective_override = desc.surface_override.or_else(|| {
        (desc.backdrop_blur <= 0.0).then_some(SurfaceOverride::Style(SurfaceStyle::Solid))
    });
    let chrome = SurfaceChrome::overlay(rect, desc.z)
        .with_node(node)
        .with_radius(desc.radius)
        .with_elevation(OverlayElevationTier::Flyout)
        .with_border_width(POPOVER_BORDER_WIDTH)
        .with_opacity(if state.disabled {
            crate::WINUI_DISABLED_OPACITY
        } else {
            1.0
        })
        .with_override_opt(effective_override);

    let mut primitives: Vec<GpuPrimitiveInstance> = Vec::new();
    let mut payloads = Vec::new();
    if desc.show_arrow {
        arrow_edges(
            placed.chosen_placement,
            placed.arrow_tip,
            desc.z,
            &mut primitives,
            &mut payloads,
        );
    }

    let hit = (!state.disabled).then(|| {
        HitRegion::new(node, HitLayer::TransientPopup, u32::from(desc.z), rect).with_shape(
            unbound_input::Shape::Rounded {
                radii,
                corner_n: 2.0,
            },
        )
    });
    let a11y = unbound_a11y::A11yNode::new(accesskit::Role::Dialog, "Popover", rect)
        .with_modal(false)
        .disabled(state.disabled);

    PopoverOutput {
        output: WidgetOutput {
            primitives,
            payloads,
            hit,
            a11y: Some(a11y),
            focusable: false,
            ..Default::default()
        }
        .with_surface(chrome),
        entry: OverlayEntry::popover(
            node,
            crate::overlay::OverlayAnchor::Mounted(crate::overlay::MountedKey::from_raw(
                anchor_node,
            )),
            rect,
        ),
        backdrop: None,
    }
}

pub fn emit_popover_scope<I>(
    collector: &mut SceneCollector,
    node: u64,
    anchor_node: u64,
    desc: &PopoverDesc,
    state: ControlState,
    children: I,
) -> PopoverOutput
where
    I: IntoIterator<Item = (u64, WidgetOutput)>,
{
    let output = emit_popover(node, anchor_node, desc, state);
    if let Some(backdrop) = output.backdrop {
        collector.backdrops.push(backdrop);
    }
    let rect = output.entry.bounds;
    collector.push(node, output.output.clone());

    let clip = GpuClipNode::from_aabb([rect.min().x, rect.min().y, rect.max().x, rect.max().y]);
    collector.push_clip(clip, rect);
    for (key, mut child) in children {
        if let Some(hit) = child.hit.as_mut() {
            hit.layer = HitLayer::TransientPopup;
        }
        collector.push(key, child);
    }
    collector.pop_clip();
    output
}

fn arrow_edges(
    placement: Placement,
    tip: Vec2,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let inward = match placement {
        Placement::BottomStart | Placement::BottomEnd | Placement::Bottom => Vec2::new(0.0, 1.0),
        Placement::TopStart | Placement::TopEnd | Placement::Top => Vec2::new(0.0, -1.0),
        Placement::RightStart | Placement::RightEnd | Placement::Right => Vec2::new(1.0, 0.0),
        Placement::LeftStart | Placement::LeftEnd | Placement::Left => Vec2::new(-1.0, 0.0),
    };
    let base = tip + inward * ARROW_SIZE;
    let half = Vec2::new(-inward.y, inward.x) * ARROW_SIZE;
    for corner in [base + half, base - half] {
        curve_stroke(
            [tip, (tip + corner) * 0.5, corner],
            ARROW_STROKE,
            Token::CARD_BORDER,
            z,
            primitives,
            payloads,
        );
    }
}

fn curve_stroke(
    points: [Vec2; 3],
    width: f32,
    color: Token,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let pad = (width * 0.5 + 1.5).ceil();
    let min_x = points
        .iter()
        .map(|point| point.x)
        .fold(f32::INFINITY, f32::min)
        - pad;
    let min_y = points
        .iter()
        .map(|point| point.y)
        .fold(f32::INFINITY, f32::min)
        - pad;
    let max_x = points
        .iter()
        .map(|point| point.x)
        .fold(f32::NEG_INFINITY, f32::max)
        + pad;
    let max_y = points
        .iter()
        .map(|point| point.y)
        .fold(f32::NEG_INFINITY, f32::max)
        + pad;
    let local = points.map(|point| [point.x - min_x, point.y - min_y]);
    let payload_idx = payloads.len() as u32;
    payloads.push(GpuPayload::curve(local[0], local[1], local[2], width));
    let mut primitive = instance(
        Rect::new(
            min_x,
            min_y,
            (max_x - min_x).max(0.5),
            (max_y - min_y).max(0.5),
        ),
        [0.0; 4],
        color,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Curve,
        SubElement::Content,
        z,
    );
    primitive.extra_payload_idx = payload_idx;
    primitives.push(primitive);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_popover_stays_on_screen_and_layers_above_the_ui() {
        let desc = PopoverDesc::new(
            Rect::new(1200.0, 680.0, 40.0, 30.0),
            Rect::new(0.0, 0.0, 1280.0, 720.0),
            Vec2::new(240.0, 200.0),
        );
        let output = emit_popover(1, 2, &desc, ControlState::default());
        assert!(desc.viewport.contains_rect(&output.entry.bounds));
        assert_eq!(output.output.hit.as_ref().unwrap().layer, HitLayer::TransientPopup);
        assert_eq!(output.output.surfaces.len(), 1);
        assert!(output.backdrop.is_none());

        let mut collector = SceneCollector::new(0);
        collector.push(1, output.output);
        assert_eq!(collector.primitives.len(), 1);
        assert_eq!(collector.backdrops.len(), 1);
    }
}
