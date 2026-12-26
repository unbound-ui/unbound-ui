use std::cmp::Reverse;

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_dag_layout::LaneColorSlot;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::WidgetOutput;
use crate::badge::{
    BADGE_MAX_HEIGHT, BADGE_SUBTLE_RECT_RADIUS, BadgeDesc, BadgeVariant, emit_badge,
};
use crate::elided_text::{ELLIPSIS, ElideMode, elide_text_with_measure};
use crate::primitive::{circle, glyphs, outlined};
use crate::switch::CONTROL_LAYER;

pub const INLINE_BADGE_DEFAULT_MAX_WIDTH: f32 = 140.0;
pub const INLINE_BADGE_DEFAULT_MAX_COLUMN_RATIO: f32 = 0.45;
pub const INLINE_BADGE_DEFAULT_GAP: f32 = 4.0;
pub const INLINE_BADGE_HEIGHT: f32 = BADGE_MAX_HEIGHT;
pub const INLINE_BADGE_HORIZONTAL_PADDING: f32 = 6.0;
pub const INLINE_BADGE_DOT_SIZE: f32 = 6.0;
pub const INLINE_BADGE_DOT_GAP: f32 = 4.0;
pub const INLINE_BADGE_OVERFLOW_HIT_MASK: u64 = 0x51A0_0000_0000_0001;

#[must_use]
pub const fn inline_badge_overflow_node(owner: u64) -> u64 {
    owner ^ INLINE_BADGE_OVERFLOW_HIT_MASK
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineBadgeItem {
    pub text: String,
    pub priority: u16,
    pub variant: BadgeVariant,
    pub dot_token: Option<Token>,
    pub elide_mode: ElideMode,
}

impl InlineBadgeItem {
    #[must_use]
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            priority: 0,
            variant: BadgeVariant::Neutral,
            dot_token: None,
            elide_mode: ElideMode::End,
        }
    }

    #[must_use]
    pub const fn with_priority(mut self, priority: u16) -> Self {
        self.priority = priority;
        self
    }

    #[must_use]
    pub const fn with_variant(mut self, variant: BadgeVariant) -> Self {
        self.variant = variant;
        self
    }

    #[must_use]
    pub const fn with_dot_token(mut self, token: Token) -> Self {
        self.dot_token = Some(token);
        self
    }

    #[must_use]
    pub const fn with_lane_dot(mut self, slot: LaneColorSlot) -> Self {
        self.dot_token = Some(Token::dag_lane(slot.as_usize()));
        self
    }

    #[must_use]
    pub const fn with_elide_mode(mut self, mode: ElideMode) -> Self {
        self.elide_mode = mode;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct InlineBadgeStripDesc {
    pub container_rect: Rect,
    pub items: Vec<InlineBadgeItem>,
    pub max_badge_width: f32,
    pub max_column_ratio: f32,
    pub gap: f32,
    pub badge_height: f32,
    pub z: u16,
}

impl InlineBadgeStripDesc {
    #[must_use]
    pub fn new(container_rect: Rect, items: Vec<InlineBadgeItem>) -> Self {
        Self {
            container_rect,
            items,
            max_badge_width: INLINE_BADGE_DEFAULT_MAX_WIDTH,
            max_column_ratio: INLINE_BADGE_DEFAULT_MAX_COLUMN_RATIO,
            gap: INLINE_BADGE_DEFAULT_GAP,
            badge_height: INLINE_BADGE_HEIGHT,
            z: 560,
        }
    }

    #[must_use]
    pub fn with_max_badge_width(mut self, max_width: f32) -> Self {
        self.max_badge_width = if max_width.is_finite() {
            max_width.max(1.0)
        } else {
            INLINE_BADGE_DEFAULT_MAX_WIDTH
        };
        self
    }

    #[must_use]
    pub fn with_max_column_ratio(mut self, ratio: f32) -> Self {
        self.max_column_ratio = if ratio.is_finite() {
            ratio.clamp(0.0, INLINE_BADGE_DEFAULT_MAX_COLUMN_RATIO)
        } else {
            INLINE_BADGE_DEFAULT_MAX_COLUMN_RATIO
        };
        self
    }

    #[must_use]
    pub fn with_gap(mut self, gap: f32) -> Self {
        self.gap = if gap.is_finite() { gap.max(0.0) } else { 0.0 };
        self
    }

    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn effective_strip_budget(&self) -> f32 {
        if !self.container_rect.size.x.is_finite() || self.container_rect.size.x <= 0.0 {
            return 0.0;
        }
        let ratio = if self.max_column_ratio.is_finite() {
            self.max_column_ratio
                .clamp(0.0, INLINE_BADGE_DEFAULT_MAX_COLUMN_RATIO)
        } else {
            INLINE_BADGE_DEFAULT_MAX_COLUMN_RATIO
        };
        (self.container_rect.size.x * ratio).max(0.0)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct InlineBadgePlaced {
    pub source_index: usize,
    pub display_text: String,
    pub was_elided: bool,
    pub rect: Rect,
    pub dot_rect: Option<Rect>,
    pub dot_token: Option<Token>,
    pub text_origin: Vec2,
    pub badge: BadgeDesc,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InlineBadgeOverflow {
    pub count: usize,
    pub label: String,
    pub rect: Rect,
    pub text_origin: Vec2,
    pub hidden_indices: Vec<usize>,
    pub badge: BadgeDesc,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InlineBadgeStripLayout {
    pub visible: Vec<InlineBadgePlaced>,
    pub overflow: Option<InlineBadgeOverflow>,
    pub strip_budget: f32,
    pub total_width: f32,
    pub remaining_text_x: f32,
}

impl InlineBadgeStripLayout {
    #[must_use]
    pub fn overflow_rect(&self) -> Option<Rect> {
        self.overflow.as_ref().map(|item| item.rect)
    }

    #[must_use]
    pub fn hidden_indices(&self) -> &[usize] {
        self.overflow
            .as_ref()
            .map_or(&[], |item| item.hidden_indices.as_slice())
    }
}

#[inline]
fn badge_chrome_width(has_dot: bool) -> f32 {
    let base = INLINE_BADGE_HORIZONTAL_PADDING * 2.0;
    if has_dot {
        base + INLINE_BADGE_DOT_SIZE + INLINE_BADGE_DOT_GAP
    } else {
        base
    }
}

fn elide_badge_label<F>(
    text: &str,
    max_text_width: f32,
    mode: ElideMode,
    measure: &mut F,
) -> Option<(String, bool, f32)>
where
    F: FnMut(&str) -> f32,
{
    if !max_text_width.is_finite() || max_text_width <= 0.0 {
        return None;
    }
    if text.is_empty() {
        return Some((String::new(), false, 0.0));
    }

    let natural_w = measure(text).max(0.0);
    if natural_w <= max_text_width {
        return Some((text.to_owned(), false, natural_w));
    }

    let normalized_mode = match mode {
        ElideMode::Middle => ElideMode::Middle,
        ElideMode::End | ElideMode::Start => ElideMode::End,
    };
    let elided = elide_text_with_measure(text, max_text_width, normalized_mode, |s| {
        measure(s).max(0.0)
    });

    if elided.display == ELLIPSIS && text != ELLIPSIS {
        return None;
    }

    let measured = measure(&elided.display).max(0.0);
    if measured > max_text_width + 0.01 {
        return None;
    }
    Some((elided.display, elided.was_elided, measured))
}

fn build_tag_badge(rect: Rect, text: &str, variant: BadgeVariant, z: u16) -> BadgeDesc {
    let mut badge = BadgeDesc::tag(text).variant(variant);
    badge.rect = rect;
    badge.radius = BADGE_SUBTLE_RECT_RADIUS.min(rect.size.y * 0.5);
    badge.border = Token::CONTROL_STROKE_SUBTLE;
    badge.z = z;
    badge
}

#[must_use]
pub fn measure_inline_badge_strip<F>(
    desc: &InlineBadgeStripDesc,
    mut measure_text: F,
) -> InlineBadgeStripLayout
where
    F: FnMut(&str) -> f32,
{
    let strip_budget = desc.effective_strip_budget();
    let origin_x = desc.container_rect.origin.x;
    let badge_h = desc
        .badge_height
        .clamp(1.0, INLINE_BADGE_HEIGHT)
        .min(desc.container_rect.size.y.max(1.0));
    let badge_y = desc.container_rect.origin.y + (desc.container_rect.size.y - badge_h) * 0.5;
    let gap = desc.gap.max(0.0);
    let max_badge_w = if desc.max_badge_width.is_finite() {
        desc.max_badge_width.max(1.0)
    } else {
        INLINE_BADGE_DEFAULT_MAX_WIDTH
    };

    if desc.items.is_empty() || strip_budget <= 0.0 {
        return InlineBadgeStripLayout {
            visible: Vec::new(),
            overflow: None,
            strip_budget,
            total_width: 0.0,
            remaining_text_x: origin_x,
        };
    }

    let mut ranked: Vec<usize> = (0..desc.items.len()).collect();
    ranked.sort_by_key(|&idx| (Reverse(desc.items[idx].priority), idx));

    let total_items = ranked.len();
    let mut chosen: Vec<(usize, String, bool, f32)> = Vec::new();
    let mut used_width = 0.0_f32;

    for &idx in &ranked {
        let item = &desc.items[idx];
        let hidden_if_stop = total_items.saturating_sub(chosen.len() + 1);
        let overflow_reserve = if hidden_if_stop > 0 {
            let overflow_label = format!("+{hidden_if_stop}");
            let overflow_w = badge_chrome_width(false) + measure_text(&overflow_label).max(0.0);
            gap + overflow_w
        } else {
            0.0
        };

        let leading_gap = if chosen.is_empty() { 0.0 } else { gap };
        let available = strip_budget - used_width - leading_gap - overflow_reserve;
        if available <= 0.0 {
            break;
        }

        let target_badge_w = max_badge_w.min(available);
        let chrome_w = badge_chrome_width(item.dot_token.is_some());
        let text_budget = target_badge_w - chrome_w;
        let Some((display_text, was_elided, measured_text_w)) =
            elide_badge_label(&item.text, text_budget, item.elide_mode, &mut measure_text)
        else {
            break;
        };

        let badge_w = (chrome_w + measured_text_w).min(target_badge_w);
        used_width += leading_gap + badge_w;
        chosen.push((idx, display_text, was_elided, badge_w));
    }

    let mut is_visible = vec![false; total_items];
    for &(idx, _, _, _) in &chosen {
        is_visible[idx] = true;
    }
    let hidden_indices: Vec<usize> = (0..total_items).filter(|&i| !is_visible[i]).collect();

    let mut visible = Vec::with_capacity(chosen.len());
    let mut cursor_x = origin_x;
    for (pos, (source_index, display_text, was_elided, badge_w)) in chosen.into_iter().enumerate() {
        if pos > 0 {
            cursor_x += gap;
        }
        let item = &desc.items[source_index];
        let rect = Rect::new(cursor_x, badge_y, badge_w, badge_h);
        let dot_rect = item.dot_token.map(|_| {
            let dot_size = INLINE_BADGE_DOT_SIZE.min((badge_h - 4.0).max(2.0));
            Rect::new(
                rect.origin.x + INLINE_BADGE_HORIZONTAL_PADDING,
                rect.origin.y + (rect.size.y - dot_size) * 0.5,
                dot_size,
                dot_size,
            )
        });
        let text_x = match dot_rect {
            Some(dot) => dot.max().x + INLINE_BADGE_DOT_GAP,
            None => rect.origin.x + INLINE_BADGE_HORIZONTAL_PADDING,
        };
        let badge = build_tag_badge(rect, &display_text, item.variant, desc.z);
        visible.push(InlineBadgePlaced {
            source_index,
            display_text,
            was_elided,
            rect,
            dot_rect,
            dot_token: item.dot_token,
            text_origin: Vec2::new(text_x, rect.origin.y),
            badge,
        });
        cursor_x = rect.max().x;
    }

    let overflow = if !hidden_indices.is_empty() {
        let count = hidden_indices.len();
        let label = format!("+{count}");
        let pill_w = badge_chrome_width(false) + measure_text(&label).max(0.0);
        let pill_gap = if visible.is_empty() { 0.0 } else { gap };
        let current_w = (cursor_x - origin_x).max(0.0);
        if current_w + pill_gap + pill_w <= strip_budget + 0.01 {
            let pill_x = cursor_x + pill_gap;
            let rect = Rect::new(pill_x, badge_y, pill_w, badge_h);
            let badge = build_tag_badge(rect, &label, BadgeVariant::Neutral, desc.z);
            cursor_x = rect.max().x;
            Some(InlineBadgeOverflow {
                count,
                label,
                rect,
                text_origin: Vec2::new(
                    rect.origin.x + INLINE_BADGE_HORIZONTAL_PADDING,
                    rect.origin.y,
                ),
                hidden_indices,
                badge,
            })
        } else {
            None
        }
    } else {
        None
    };

    let total_width = (cursor_x - origin_x).max(0.0);
    let remaining_text_x = if total_width > 0.0 {
        origin_x + total_width + gap
    } else {
        origin_x
    };

    InlineBadgeStripLayout {
        visible,
        overflow,
        strip_budget,
        total_width,
        remaining_text_x,
    }
}

#[must_use]
pub fn emit_inline_badge_strip(
    node: u64,
    desc: &InlineBadgeStripDesc,
    layout: &InlineBadgeStripLayout,
    visible_glyphs: &[&[GlyphQuad]],
    overflow_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let mut out = WidgetOutput::default();

    for (idx, placed) in layout.visible.iter().enumerate() {
        let badge_glyphs = visible_glyphs.get(idx).copied().unwrap_or(&[]);
        if let (Some(dot_rect), Some(dot_token)) = (placed.dot_rect, placed.dot_token) {
            out.primitives.push(outlined(
                placed.rect,
                placed.badge.radius,
                placed.badge.variant.fill(),
                placed.badge.border,
                1.0,
                0.0,
                placed.badge.z,
            ));
            out.primitives
                .push(circle(dot_rect, dot_token, placed.badge.z + 1));
            glyphs(
                badge_glyphs,
                placed.badge.variant.text(),
                placed.badge.z + 2,
                &mut out.primitives,
                &mut out.payloads,
            );
        } else {
            let emitted = emit_badge(&placed.badge, badge_glyphs);
            let payload_base = out.payloads.len() as u32;
            for mut prim in emitted.primitives {
                if prim.prim_type() == unbound_gpu::data::PrimType::Glyph
                    || prim.prim_type() == unbound_gpu::data::PrimType::GlyphColor
                {
                    prim.extra_payload_idx = prim.extra_payload_idx.saturating_add(payload_base);
                }
                out.primitives.push(prim);
            }
            out.payloads.extend(emitted.payloads);
        }
    }

    if let Some(overflow) = &layout.overflow {
        let emitted = emit_badge(&overflow.badge, overflow_glyphs);
        let payload_base = out.payloads.len() as u32;
        for mut prim in emitted.primitives {
            if prim.prim_type() == unbound_gpu::data::PrimType::Glyph
                || prim.prim_type() == unbound_gpu::data::PrimType::GlyphColor
            {
                prim.extra_payload_idx = prim.extra_payload_idx.saturating_add(payload_base);
            }
            out.primitives.push(prim);
        }
        out.payloads.extend(emitted.payloads);

        let overflow_key = inline_badge_overflow_node(node);
        let overflow_hit = HitRegion::new(
            overflow_key,
            CONTROL_LAYER,
            u32::from(desc.z) + 3,
            overflow.rect,
        )
        .with_shape(Shape::Rounded {
            radii: [overflow.badge.radius; 4],
            corner_n: 2.0,
        })
        .with_cursor(CursorKind::Pointer);
        let mut overflow_a11y =
            A11yNode::new(Role::Button, overflow.label.clone(), overflow.rect).clickable();
        overflow_a11y.description = format!("{} hidden badges", overflow.count);
        out.with_sub_control(overflow_key, overflow_hit, overflow_a11y, false);
    }

    let strip_rect = Rect::new(
        desc.container_rect.origin.x,
        desc.container_rect.origin.y,
        layout.total_width,
        desc.container_rect.size.y,
    );
    let label = if layout.visible.is_empty() && layout.overflow.is_none() {
        "Empty badge strip".to_owned()
    } else {
        format!(
            "{} visible badges, {} hidden",
            layout.visible.len(),
            layout.hidden_indices().len()
        )
    };
    out.a11y = Some(A11yNode::new(Role::Group, label, strip_rect));
    out
}
