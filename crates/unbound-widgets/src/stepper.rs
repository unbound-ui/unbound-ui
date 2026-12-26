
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

const MAX_STEP_SLOTS: usize = 5;
const STEPPER_RADIUS: f32 = 8.0;
const CONNECTOR_THICKNESS: f32 = 2.0;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum StepStatus {
    #[default]
    Pending,
    Active,
    Completed,
    Error,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum StepperOrientation {
    #[default]
    Horizontal,
    Vertical,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepItem {
    pub title: String,
    pub status: StepStatus,
}

impl StepItem {
    #[must_use]
    pub fn new(title: impl Into<String>, status: StepStatus) -> Self {
        Self {
            title: title.into(),
            status,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StepperDesc {
    pub rect: Rect,
    pub steps: Vec<StepItem>,
    pub orientation: StepperOrientation,
    pub label: String,
    pub z: u16,
}

impl StepperDesc {
    #[must_use]
    pub fn new(rect: Rect, steps: Vec<StepItem>) -> Self {
        Self {
            rect,
            steps,
            orientation: StepperOrientation::Horizontal,
            label: "Stepper".to_owned(),
            z: 600,
        }
    }

    #[must_use]
    pub fn with_orientation(mut self, orientation: StepperOrientation) -> Self {
        self.orientation = orientation;
        self
    }

    #[must_use]
    pub fn step_label_max_width(&self) -> f32 {
        let count = self.steps.len().clamp(1, MAX_STEP_SLOTS);
        match self.orientation {
            StepperOrientation::Horizontal => {
                let pad_x = 8.0_f32.min((self.rect.width() * 0.1).max(0.0));
                let usable = (self.rect.width() - pad_x * 2.0).max(0.0);
                (usable / count as f32).max(0.0)
            }
            StepperOrientation::Vertical => {
                let pad_x = 16.0_f32.min((self.rect.width() * 0.25).max(0.0));
                (self.rect.width() - pad_x - 30.0).max(0.0)
            }
        }
    }
}

#[must_use]
pub const fn stepper_step_node(node: u64, index: usize) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0xD00 + index as u64)
}

#[must_use]
pub fn emit_stepper(
    node: u64,
    desc: &StepperDesc,
    state: ControlState,
    label_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(11 + label_glyphs.len());
    let mut payloads = Vec::with_capacity(label_glyphs.len());

    let hovered = state.phase == PointerPhase::Hovered;
    primitives.push(outlined(
        desc.rect,
        STEPPER_RADIUS,
        if hovered {
            Token::CONTROL_HOVER
        } else {
            Token::CONTROL_FILL
        },
        if state.focused {
            Token::PRIMARY
        } else if hovered {
            Token::INPUT_BORDER_HOVER
        } else {
            Token::CONTROL_STROKE
        },
        1.0,
        0.0,
        desc.z,
    ));

    let count = desc.steps.len().clamp(1, MAX_STEP_SLOTS);
    let horizontal = desc.orientation == StepperOrientation::Horizontal;
    let (pad_x, pad_y, badge_sz) = if horizontal {
        let px = 8.0_f32.min((desc.rect.width() * 0.1).max(0.0));
        let max_w = ((desc.rect.width() - px * 2.0) / count as f32).max(0.0);
        let max_h = (desc.rect.height() - 8.0).max(0.0);
        let sz = 22.0_f32
            .min(max_w)
            .min(max_h)
            .max(4.0_f32.min(desc.rect.width().min(desc.rect.height()).max(0.0)));
        (px, 4.0_f32, sz)
    } else {
        let px = 16.0_f32.min((desc.rect.width() * 0.2).max(0.0));
        let py = 8.0_f32.min((desc.rect.height() * 0.1).max(0.0));
        let max_h = ((desc.rect.height() - py * 2.0) / count as f32).max(0.0);
        let max_w = (desc.rect.width() - px).max(0.0);
        let sz = 22.0_f32
            .min(max_w)
            .min(max_h)
            .max(4.0_f32.min(desc.rect.width().min(desc.rect.height()).max(0.0)));
        (px, py, sz)
    };

    let step_center = |idx: usize| -> (f32, f32) {
        let t = if count <= 1 {
            0.0
        } else {
            idx as f32 / (count - 1) as f32
        };
        if horizontal {
            let span = (desc.rect.width() - badge_sz - pad_x * 2.0).max(0.0);
            let cx = (desc.rect.origin.x + pad_x + badge_sz * 0.5 + span * t).clamp(
                desc.rect.origin.x + badge_sz * 0.5,
                (desc.rect.max().x - badge_sz * 0.5).max(desc.rect.origin.x + badge_sz * 0.5),
            );
            (cx, desc.rect.origin.y + desc.rect.height() * 0.5)
        } else {
            let span = (desc.rect.height() - badge_sz - pad_y * 2.0).max(0.0);
            let cx = (desc.rect.origin.x + pad_x + badge_sz * 0.5).clamp(
                desc.rect.origin.x + badge_sz * 0.5,
                (desc.rect.max().x - badge_sz * 0.5).max(desc.rect.origin.x + badge_sz * 0.5),
            );
            let cy = (desc.rect.origin.y + pad_y + badge_sz * 0.5 + span * t).clamp(
                desc.rect.origin.y + badge_sz * 0.5,
                (desc.rect.max().y - badge_sz * 0.5).max(desc.rect.origin.y + badge_sz * 0.5),
            );
            (cx, cy)
        }
    };

    for i in 0..(MAX_STEP_SLOTS - 1) {
        let (cx0, cy0) = step_center(i.min(count - 1));
        let (cx1, cy1) = step_center((i + 1).min(count - 1));
        let (conn_rect, has_span) = if horizontal {
            let x0 = cx0 + badge_sz * 0.5 + 2.0;
            let raw_w = (cx1 - cx0 - badge_sz - 4.0).max(0.0);
            let clamped_w = raw_w.min((desc.rect.max().x - x0).max(0.0));
            (
                Rect::new(
                    x0.min(desc.rect.max().x),
                    cy0 - CONNECTOR_THICKNESS * 0.5,
                    clamped_w,
                    CONNECTOR_THICKNESS,
                ),
                clamped_w > 0.5,
            )
        } else {
            let y0 = cy0 + badge_sz * 0.5 + 2.0;
            let raw_h = (cy1 - cy0 - badge_sz - 4.0).max(0.0);
            let clamped_h = raw_h.min((desc.rect.max().y - y0).max(0.0));
            (
                Rect::new(
                    cx0 - CONNECTOR_THICKNESS * 0.5,
                    y0.min(desc.rect.max().y),
                    CONNECTOR_THICKNESS,
                    clamped_h,
                ),
                clamped_h > 0.5,
            )
        };
        let visible = i + 1 < desc.steps.len() && has_span;
        let completed = desc
            .steps
            .get(i)
            .is_some_and(|s| s.status == StepStatus::Completed);
        let mut inst = surface(
            conn_rect,
            1.0,
            if completed {
                Token::PRIMARY
            } else {
                Token::CONTROL_STROKE
            },
            desc.z + 1,
        );
        if !visible {
            inst.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(inst.depth_u16(), 0.0);
        }
        primitives.push(inst);
    }

    for i in 0..MAX_STEP_SLOTS {
        let step = desc.steps.get(i);
        let (cx, cy) = step_center(i.min(count - 1));
        let r = Rect::new(cx - badge_sz * 0.5, cy - badge_sz * 0.5, badge_sz, badge_sz);
        let status = step.map(|s| s.status).unwrap_or(StepStatus::Pending);
        let (fill, border) = match status {
            StepStatus::Completed | StepStatus::Active => (Token::PRIMARY, Token::PRIMARY),
            StepStatus::Error => (Token::ERROR, Token::ERROR),
            StepStatus::Pending => (Token::CONTROL_FILL, Token::CONTROL_STROKE),
        };
        let mut inst = outlined(r, badge_sz * 0.5, fill, border, 1.0, 0.0, desc.z + 2);
        if step.is_none() {
            inst.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(inst.depth_u16(), 0.0);
        }
        primitives.push(inst);
    }

    let focus_visual = (state.focus_visible)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, STEPPER_RADIUS));

    if !label_glyphs.is_empty() {
        let label_max_w = desc.step_label_max_width();
        let clipped_labels: Vec<GlyphQuad> = label_glyphs
            .iter()
            .copied()
            .filter(|q| {
                q.rect.origin.x >= desc.rect.origin.x
                    && q.rect.max().x <= desc.rect.max().x
                    && (!horizontal || q.rect.width() <= label_max_w.max(1.0))
            })
            .collect();
        if !clipped_labels.is_empty() {
            glyphs(
                &clipped_labels,
                Token::TEXT_PRIMARY,
                desc.z + 4,
                &mut primitives,
                &mut payloads,
            );
        }
    }

    let hit = (!state.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
            .with_cursor(CursorKind::Pointer)
    });
    let a11y = A11yNode::new(Role::List, desc.label.clone(), desc.rect).disabled(state.disabled);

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
        for (i, step) in desc.steps.iter().take(MAX_STEP_SLOTS).enumerate() {
            let (cx, cy) = step_center(i.min(count - 1));
            let r = Rect::new(cx - badge_sz * 0.5, cy - badge_sz * 0.5, badge_sz, badge_sz);
            let key = stepper_step_node(node, i);
            out.with_sub_control(
                key,
                HitRegion::new(key, CONTROL_LAYER, u32::from(desc.z) + 2, r)
                    .with_cursor(CursorKind::Pointer),
                A11yNode::new(Role::Button, step.title.clone(), r).clickable(),
                true,
            );
        }
    }

    out
}
