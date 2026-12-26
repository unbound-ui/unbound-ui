
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::Rect;
use unbound_theme::Token;

use crate::primitive::{outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};
use unbound_math::Vec2;
use crate::ergonomics::{TextCtx, UiWidget, WidgetInputEvent, WidgetReduceCtx, WidgetReduceOutcome};

pub const SWATCH_SIZE: f32 = unbound_theme::typography::geometry::COLOR_SWATCH_SIZE;

pub const SWATCH_GAP: f32 = unbound_theme::typography::geometry::COLOR_SWATCH_GAP;

pub const SWATCH_RADIUS: f32 = 4.0;

const RING_GAP: f32 = 3.0;

#[derive(Clone, Debug, PartialEq)]
pub struct ColorSwatchDesc {
    pub rect: Rect,
    pub fill: Token,
    pub selected: bool,
    pub label: String,
    pub z: u16,
}

impl ColorSwatchDesc {
    #[must_use]
    pub fn new(rect: Rect, fill: Token, label: impl Into<String>) -> Self {
        Self {
            rect,
            fill,
            selected: false,
            label: label.into(),
            z: 702,
        }
    }

    #[must_use]
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    #[must_use]
    pub fn ring_rect(&self) -> Rect {
        self.rect.inflate(RING_GAP)
    }
}

#[must_use]
pub fn emit_color_swatch(node: u64, desc: &ColorSwatchDesc, control: ControlState) -> WidgetOutput {
    let z = desc.z;
    let radius = SWATCH_RADIUS;
    let mut primitives = Vec::with_capacity(4);

    primitives.push(surface(desc.rect, radius, desc.fill, z));

    let hover_opacity = if control.phase == PointerPhase::Hovered && !control.disabled {
        1.0
    } else {
        0.0
    };
    let mut hover = outlined(
        desc.rect,
        radius,
        Token::NONE,
        Token::OUTLINE_STRONG,
        1.0,
        0.0,
        z + 1,
    );
    hover.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 1, hover_opacity);
    primitives.push(hover);

    let ring = desc.ring_rect();
    let mut selection = outlined(
        ring,
        radius + RING_GAP,
        Token::NONE,
        Token::PRIMARY,
        2.0,
        0.0,
        z + 2,
    );
    selection.z_and_opacity =
        GpuPrimitiveInstance::pack_z_opacity(z + 2, if desc.selected { 1.0 } else { 0.0 });
    primitives.push(selection);

    let focus_visual = (control.focus_visible)
        .then(|| crate::FocusVisualSpec::standard(ring, radius + RING_GAP));

    let hit = (!control.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(z), desc.rect)
            .with_shape(Shape::Rounded { radii: [radius; 4], corner_n: 2.0 })
            .with_cursor(CursorKind::Pointer)
    });
    let mut a11y = A11yNode::new(Role::Button, desc.label.clone(), desc.rect)
        .clickable()
        .disabled(control.disabled);
    a11y.selected = desc.selected;

    WidgetOutput {
        primitives,
        payloads: Vec::new(),
        hit,
        a11y: Some(a11y),
        focusable: !control.disabled,
        focus_visual,
        ..Default::default()
    }
}

impl ColorSwatchDesc {
    #[must_use]
    pub fn swatch(fill: unbound_theme::Token, label: impl Into<String>) -> Self {
        Self::new(Rect::ZERO, fill, label)
    }
}

impl UiWidget for ColorSwatchDesc {
    type State = ();

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::LeafAction { activation: unbound_input::ActivationPolicy::Button };

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(
            self.rect.width().max(crate::color_swatch::SWATCH_SIZE),
            self.rect.height().max(crate::color_swatch::SWATCH_SIZE),
        )
    }

    fn reduce(
        &self,
        _state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        WidgetReduceOutcome::from_consumed(matches!(event, WidgetInputEvent::PointerDown { .. }))
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        crate::color_swatch::emit_color_swatch(node, &desc, control)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> ColorSwatchDesc {
        ColorSwatchDesc::new(
            Rect::new(0.0, 0.0, SWATCH_SIZE, SWATCH_SIZE),
            Token::ACCENT_SWATCH_0,
            "Engineering Blue",
        )
    }

    #[test]
    fn the_swatch_paints_its_own_fill() {
        let output = emit_color_swatch(1, &desc(), ControlState::default());
        assert_eq!(
            output.primitives[0].fill_token_or_uv,
            Token::ACCENT_SWATCH_0.raw() as u32
        );
    }

    #[test]
    fn the_primitive_count_is_constant_across_states() {
        let idle = emit_color_swatch(1, &desc(), ControlState::default());
        let hovered = emit_color_swatch(
            1,
            &desc(),
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
        );
        let selected = emit_color_swatch(1, &desc().selected(true), ControlState::default());
        assert_eq!(idle.primitives.len(), 3);
        assert_eq!(hovered.primitives.len(), 3);
        assert_eq!(selected.primitives.len(), 3);
    }

    #[test]
    fn a_disabled_swatch_leaves_the_hit_set() {
        let output = emit_color_swatch(
            1,
            &desc(),
            ControlState {
                disabled: true,
                ..ControlState::default()
            },
        );
        assert!(output.hit.is_none());
        assert!(!output.focusable);
    }
}
