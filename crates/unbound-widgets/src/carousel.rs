
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_input::{CursorKind, HitRegion};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

const MAX_DOTS: usize = 5;

#[must_use]
pub const fn carousel_dot_node(node: u64, index: usize) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0x400 + index as u64)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CarouselState {
    pub active: usize,
    pub offset: f32,
}

impl CarouselState {
    pub fn step(&mut self, delta: isize, count: usize) {
        if count == 0 {
            return;
        }
        self.active = (self.active as isize + delta).rem_euclid(count as isize) as usize;
        self.offset = self.active as f32;
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CarouselDesc {
    pub rect: Rect,
    pub slide_count: usize,
    pub active: usize,
    pub label: String,
    pub z: u16,
}

impl CarouselDesc {
    #[must_use]
    pub fn new(rect: Rect, slide_count: usize, active: usize) -> Self {
        let count = slide_count.max(1);
        Self {
            rect,
            slide_count: count,
            active: active % count,
            label: "Carousel".to_owned(),
            z: 600,
        }
    }
}

#[must_use]
pub fn emit_carousel(
    node: u64,
    desc: &CarouselDesc,
    state: ControlState,
    label_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(7 + label_glyphs.len());
    let mut payloads = Vec::with_capacity(label_glyphs.len());

    let hovered = state.phase == PointerPhase::Hovered;
    primitives.push(outlined(
        desc.rect,
        4.0,
        if hovered {
            Token::HOVER
        } else {
            Token::CARD_BG
        },
        if hovered || state.focused {
            Token::FOCUS_RING
        } else {
            Token::CARD_BORDER
        },
        1.0,
        0.0,
        desc.z,
    ));

    let dots = desc.slide_count.min(MAX_DOTS);
    let dot_sz = 4.0;
    let gap = 8.0;
    let total_w = dots as f32 * dot_sz + (dots.saturating_sub(1)) as f32 * gap;
    let start_x = desc.rect.origin.x + (desc.rect.width() - total_w) * 0.5;
    let dot_y = desc.rect.max().y - dot_sz - 8.0;
    for i in 0..MAX_DOTS {
        let visible = i < dots;
        let is_active = i == desc.active.min(dots.saturating_sub(1));
        let size = if is_active { 6.0 } else { dot_sz };
        let mut dot = surface(
            Rect::new(
                start_x + i as f32 * (dot_sz + gap) + (dot_sz - size) * 0.5,
                dot_y + (dot_sz - size) * 0.5,
                size,
                size,
            ),
            size * 0.5,
            Token::CONTROL_TRACK_STROKE,
            desc.z + 1,
        );
        if !visible {
            dot.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(dot.depth_u16(), 0.0);
        }
        primitives.push(dot);
    }

    let focus_visual = (state.focus_visible)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, 4.0));

    if !label_glyphs.is_empty() {
        glyphs(
            label_glyphs,
            Token::TEXT_PRIMARY,
            desc.z + 3,
            &mut primitives,
            &mut payloads,
        );
    }

    let hit = (!state.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
            .with_cursor(CursorKind::Pointer)
    });
    let a11y = A11yNode::new(Role::Group, desc.label.clone(), desc.rect).disabled(state.disabled);

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !state.disabled,
        focus_visual,
        ..Default::default()
    };

    if !state.disabled {
        for i in 0..dots {
            let cx = start_x + i as f32 * (dot_sz + gap) + dot_sz * 0.5;
            let dot_r = Rect::new(
                cx - 6.0,
                dot_y + dot_sz * 0.5 - 6.0,
                12.0,
                12.0,
            );
            let key = carousel_dot_node(node, i);
            out.with_sub_control(
                key,
                HitRegion::new(key, CONTROL_LAYER, u32::from(desc.z) + 1, dot_r)
                    .with_cursor(CursorKind::Pointer),
                A11yNode::new(Role::Button, format!("Slide {}", i + 1), dot_r).clickable(),
                true,
            );
        }
    }

    out
}
