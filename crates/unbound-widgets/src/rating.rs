
use accesskit::Role;
use unbound_a11y::{A11yAction, A11yNode};
use unbound_anim::{IconMotionSlot, IconMotionTier, SemanticIconMotion};
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};
use unbound_input::{CursorKind, HitRegion};
use unbound_math::Rect;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, IconDrawCommand, IconMotionBinding, PointerPhase, TextCtx, WidgetOutput};

const MAX_STARS: usize = 5;
pub const RATING_STAR_FILLED_GLYPH: &str = "\u{E735}";
pub const RATING_STAR_OUTLINE_GLYPH: &str = "\u{E734}";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RatingState {
    pub value: f32,
    pub hover_value: Option<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RatingDesc {
    pub rect: Rect,
    pub value: f32,
    pub allow_half: bool,
    pub read_only: bool,
    pub label: String,
    pub z: u16,
}

impl RatingDesc {
    #[must_use]
    pub fn new(rect: Rect, value: f32) -> Self {
        Self {
            rect,
            value: value.clamp(0.0, MAX_STARS as f32),
            allow_half: true,
            read_only: false,
            label: "Rating".to_owned(),
            z: 600,
        }
    }
}

#[must_use]
pub fn emit_rating(node: u64, desc: &RatingDesc, state: ControlState) -> WidgetOutput {
    emit_rating_inner(node, desc, state, None)
}

#[must_use]
pub fn render_rating_with_text(
    node: u64,
    desc: &RatingDesc,
    state: ControlState,
    text_ctx: &mut TextCtx<'_>,
) -> WidgetOutput {
    emit_rating_inner(node, desc, state, Some(text_ctx))
}

fn emit_rating_inner(
    node: u64,
    desc: &RatingDesc,
    state: ControlState,
    mut text_ctx: Option<&mut TextCtx<'_>>,
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(64);
    let mut payloads = Vec::with_capacity(64);
    let mut icons = Vec::with_capacity(MAX_STARS);

    let hovered = state.phase == PointerPhase::Hovered;
    primitives.push(outlined(
        desc.rect,
        4.0,
        if hovered {
            Token::HOVER
        } else {
            Token::CARD_BG
        },
        if state.focused {
            Token::FOCUS_RING
        } else {
            Token::CARD_BORDER
        },
        1.0,
        0.0,
        desc.z,
    ));

    let gap = 8.0;
    let sz = ((desc.rect.width() - gap * (MAX_STARS + 1) as f32) / MAX_STARS as f32)
        .min(desc.rect.height() - 8.0)
        .clamp(12.0, 16.0);
    let y = desc.rect.origin.y + (desc.rect.height() - sz) * 0.5;
    for i in 0..MAX_STARS {
        let r = Rect::new(desc.rect.origin.x + gap + i as f32 * (sz + gap), y, sz, sz);
        let filled = desc.value >= i as f32 + 1.0
            || (desc.allow_half && desc.value >= i as f32 + 0.5);
        let star_tok = if state.disabled {
            if desc.value >= i as f32 + 0.5 {
                Token::TEXT_DISABLED
            } else {
                Token::DISABLED
            }
        } else if desc.value >= i as f32 + 1.0 {
            Token::PRIMARY
        } else if desc.allow_half && desc.value >= i as f32 + 0.5 {
            Token::PRIMARY_SOFT
        } else {
            Token::TEXT_SECONDARY
        };
        let glyph = if filled {
            RATING_STAR_FILLED_GLYPH
        } else {
            RATING_STAR_OUTLINE_GLYPH
        };
        let shaped = text_ctx
            .as_deref_mut()
            .and_then(|ctx| ctx.shape_symbol_glyph(glyph, r, sz));
        if let Some(quads) = shaped {
            emit_glyphs(&quads, star_tok, desc.z + 1, &mut primitives, &mut payloads);
        } else {
            let icon = if filled {
                FluentIcon::StarFilled
            } else {
                FluentIcon::Star
            };
            let suppressed = state.disabled || desc.read_only;
            let star_slot = if suppressed {
                IconMotionSlot::new(IconMotionTier::M0)
            } else {
                IconMotionSlot::new(IconMotionTier::M3)
            };
            let star_binding = IconMotionBinding::new(
                i as u16,
                star_slot,
                SemanticIconMotion::SemanticRig.default_spec(),
            )
                .with_state_target(if filled { 1.0 } else { 0.0 });
            icons.push(
                IconDrawCommand::centered(
                    IconSource::fluent(icon),
                    r,
                    sz,
                    IconRenderOptions::new(star_tok)
                        .with_disabled(state.disabled)
                        .with_z(desc.z + 1),
                )
                .with_motion_slot(star_binding),
            );
        }
    }

    let focus_visual = (state.focus_visible)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, 4.0));

    let interactive = !state.disabled && !desc.read_only;
    let hit = interactive.then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
            .with_cursor(CursorKind::Pointer)
    });
    let a11y_label = if desc.label.is_empty() {
        "Rating".to_owned()
    } else {
        desc.label.clone()
    };
    let step = if desc.allow_half { 0.5 } else { 1.0 };
    let mut a11y = A11yNode::new(Role::Slider, a11y_label, desc.rect)
        .disabled(state.disabled)
        .read_only(desc.read_only)
        .with_value(format!("{:.1}", desc.value))
        .with_numeric_value(f64::from(desc.value))
        .with_numeric_range(0.0, 5.0, Some(step));
    if interactive {
        a11y = a11y.clickable();
        a11y.actions.insert(A11yAction::Increment);
        a11y.actions.insert(A11yAction::Decrement);
        a11y.actions.insert(A11yAction::SetValue);
    }

    WidgetOutput {
        primitives,
        payloads,
        icons,
        hit,
        a11y: Some(a11y),
        focusable: interactive,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::icon_renderer::IconEmitContext;
    use unbound_gpu::data::GpuTransform;
    use unbound_icons::{AnimatedIconPreset, AnimatedIconSource, IconAtlas, IconMotionRig};

    #[test]
    fn rating_stars_bind_m3_star_pop_and_suppress_when_disabled_or_read_only() {
        let desc = RatingDesc::new(Rect::new(0.0, 0.0, 140.0, 32.0), 3.0);

        let normal = emit_rating(1, &desc, ControlState::default());
        assert_eq!(normal.icons.len(), MAX_STARS);
        assert!(IconMotionTier::M3.limits().max_overshoot <= 0.08 + 1e-6);
        assert_eq!(
            FluentIcon::Star.motion_rig(),
            Some(IconMotionRig::Analytic(AnimatedIconPreset::StarPop))
        );
        assert_eq!(
            FluentIcon::StarFilled.motion_rig(),
            Some(IconMotionRig::Analytic(AnimatedIconPreset::StarPop))
        );
        for (i, cmd) in normal.icons.iter().enumerate() {
            let binding = cmd.motion_slot.expect("rating star must bind motion slot");
            assert_eq!(binding.slot_id, i as u16);
            assert_eq!(binding.max_tier(), IconMotionTier::M3);
            assert_eq!(binding.state_target, Some(if i < 3 { 1.0 } else { 0.0 }));
        }

        let disabled = emit_rating(
            1,
            &desc,
            ControlState {
                disabled: true,
                ..ControlState::default()
            },
        );
        for cmd in &disabled.icons {
            let binding = cmd.motion_slot.expect("disabled star keeps slot");
            assert!(binding.slot.is_silent());
            assert_eq!(binding.max_tier(), IconMotionTier::M0);
        }

        let mut ro_desc = desc.clone();
        ro_desc.read_only = true;
        let read_only = emit_rating(1, &ro_desc, ControlState::default());
        for cmd in &read_only.icons {
            let binding = cmd.motion_slot.expect("read_only star keeps slot");
            assert!(binding.slot.is_silent());
            assert_eq!(binding.max_tier(), IconMotionTier::M0);
        }

        assert_eq!(
            AnimatedIconSource::new(AnimatedIconPreset::StarPop, 0.5).effective_progress(true),
            0.0
        );
        let mut atlas = IconAtlas::new();
        let mut out_normal = normal;
        let mut out_disabled = disabled;
        let mut out_ro = read_only;
        IconEmitContext::new(&mut atlas, 1.0)
            .resolve_widget_output(&mut out_normal, &mut vec![GpuTransform::IDENTITY]);
        IconEmitContext::new(&mut atlas, 1.0)
            .resolve_widget_output(&mut out_disabled, &mut vec![GpuTransform::IDENTITY]);
        IconEmitContext::new(&mut atlas, 1.0)
            .resolve_widget_output(&mut out_ro, &mut vec![GpuTransform::IDENTITY]);
        assert_eq!(out_normal.primitives.len(), out_disabled.primitives.len());
        assert_eq!(out_normal.primitives.len(), out_ro.primitives.len());
    }
}
