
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

pub const PAGINATION_MAX_PAGE_SLOTS: usize = 7;
pub const PAGINATION_SLOT_GAP: f32 = 5.0;
pub const PAGINATION_SLOT_PAD: f32 = 4.0;
pub const PAGINATION_TOTAL_SLOTS: usize = PAGINATION_MAX_PAGE_SLOTS + 2;
const MAX_PAGE_SLOTS: usize = PAGINATION_MAX_PAGE_SLOTS;
const MAX_PIPS: usize = 7;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PaginationStyle {
    #[default]
    Numbers,
    Dots,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PaginationDesc {
    pub rect: Rect,
    pub total_pages: usize,
    pub current_page: usize,
    pub page_size: usize,
    pub label: String,
    pub style: PaginationStyle,
    pub z: u16,
}

impl PaginationDesc {
    #[must_use]
    pub fn new(rect: Rect, total_pages: usize, current_page: usize) -> Self {
        let total = total_pages.max(1);
        Self {
            rect,
            total_pages: total,
            current_page: current_page.clamp(1, total),
            page_size: 20,
            label: "Pagination".to_owned(),
            style: PaginationStyle::Numbers,
            z: 600,
        }
    }

    #[must_use]
    pub fn with_page_size(mut self, page_size: usize) -> Self {
        self.page_size = page_size.max(1);
        self
    }

    #[must_use]
    pub fn with_style(mut self, style: PaginationStyle) -> Self {
        self.style = style;
        self
    }

    #[must_use]
    pub fn dots(self) -> Self {
        self.with_style(PaginationStyle::Dots)
    }

    #[must_use]
    pub fn visible_slots(&self) -> [Option<usize>; MAX_PAGE_SLOTS] {
        let total = self.total_pages.max(1);
        let cur = self.current_page.clamp(1, total);
        let mut out = [None; MAX_PAGE_SLOTS];
        if total <= MAX_PAGE_SLOTS {
            for (i, slot) in out.iter_mut().take(total).enumerate() {
                *slot = Some(i + 1);
            }
            return out;
        }
        out[0] = Some(1);
        out[MAX_PAGE_SLOTS - 1] = Some(total);
        if cur <= 4 {
            out[1] = Some(2);
            out[2] = Some(3);
            out[3] = Some(4);
            out[4] = Some(5);
            out[5] = None;
        } else if cur >= total - 3 {
            out[1] = None;
            out[2] = Some(total - 4);
            out[3] = Some(total - 3);
            out[4] = Some(total - 2);
            out[5] = Some(total - 1);
        } else {
            out[1] = None;
            out[2] = Some(cur - 1);
            out[3] = Some(cur);
            out[4] = Some(cur + 1);
            out[5] = None;
        }
        out
    }

    #[must_use]
    pub fn slot_rect(&self, idx: usize) -> Rect {
        let slot_w = ((self.rect.width()
            - PAGINATION_SLOT_PAD * 2.0
            - PAGINATION_SLOT_GAP * (PAGINATION_TOTAL_SLOTS - 1) as f32)
            / PAGINATION_TOTAL_SLOTS as f32)
            .max(18.0);
        let slot_h = (self.rect.height() - PAGINATION_SLOT_PAD * 2.0).max(18.0);
        let x =
            self.rect.origin.x + PAGINATION_SLOT_PAD + idx as f32 * (slot_w + PAGINATION_SLOT_GAP);
        Rect::new(x, self.rect.origin.y + PAGINATION_SLOT_PAD, slot_w, slot_h)
    }

    #[must_use]
    pub const fn is_slot_visible(&self, idx: usize) -> bool {
        if idx == 0 || idx + 1 == PAGINATION_TOTAL_SLOTS {
            true
        } else if idx < PAGINATION_TOTAL_SLOTS {
            idx - 1 < self.total_pages || self.total_pages > MAX_PAGE_SLOTS
        } else {
            false
        }
    }
}

#[must_use]
pub const fn pagination_prev_node(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x200
}

#[must_use]
pub const fn pagination_next_node(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x201
}

#[must_use]
pub const fn pagination_page_node(node: u64, page: usize) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0x300 + page as u64)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PaginationState {
    pub page: usize,
}

impl PaginationState {
    #[must_use]
    pub fn new(page: usize) -> Self {
        Self { page: page.max(1) }
    }

    pub fn go_to(&mut self, page: usize, total_pages: usize) -> bool {
        let next = page.clamp(1, total_pages.max(1));
        if next != self.page {
            self.page = next;
            true
        } else {
            false
        }
    }

    pub fn next(&mut self, total_pages: usize) -> bool {
        self.go_to(self.page.saturating_add(1), total_pages)
    }

    pub fn prev(&mut self, total_pages: usize) -> bool {
        self.go_to(self.page.saturating_sub(1), total_pages)
    }
}

#[must_use]
pub fn emit_pagination(
    node: u64,
    desc: &PaginationDesc,
    state: ControlState,
    label_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    match desc.style {
        PaginationStyle::Numbers => emit_number_pager(node, desc, state, label_glyphs),
        PaginationStyle::Dots => emit_dot_pager(node, desc, state),
    }
}

fn emit_number_pager(
    node: u64,
    desc: &PaginationDesc,
    state: ControlState,
    label_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(20 + label_glyphs.len());
    let mut payloads = Vec::with_capacity(label_glyphs.len());

    let hovered = state.phase == PointerPhase::Hovered;
    let border = if state.disabled {
        Token::DISABLED
    } else if hovered || state.focused {
        Token::FOCUS_RING
    } else {
        Token::CARD_BORDER
    };
    primitives.push(outlined(
        desc.rect,
        4.0,
        Token::SURFACE_SUNKEN,
        border,
        1.0,
        0.0,
        desc.z,
    ));

    let total_slots = PAGINATION_TOTAL_SLOTS;
    let slots = desc.visible_slots();

    for idx in 0..total_slots {
        let r = desc.slot_rect(idx);
        let visible = desc.is_slot_visible(idx);
        let active = if idx == 0 || idx == total_slots - 1 {
            false
        } else {
            slots[idx - 1] == Some(desc.current_page)
        };
        let fill = if hovered {
            Token::SURFACE_RAISED
        } else {
            Token::SURFACE
        };
        let mut inst = outlined(
            r,
            4.0,
            fill,
            Token::CARD_BORDER,
            if visible { 1.0 } else { 0.0 },
            0.0,
            desc.z + 1,
        );
        if !visible {
            inst.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(inst.depth_u16(), 0.0);
        }
        primitives.push(inst);

        let underline = Rect::new(r.origin.x, r.max().y - 2.0, r.width(), 2.0);
        let mut indicator = surface(underline, 1.0, Token::PRIMARY, desc.z + 2);
        if !(active && visible) {
            indicator.z_and_opacity =
                GpuPrimitiveInstance::pack_z_opacity(indicator.depth_u16(), 0.0);
        }
        primitives.push(indicator);
    }

    let focus_visual = (state.focus_visible)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, 4.0));

    if !label_glyphs.is_empty() {
        glyphs(
            label_glyphs,
            Token::TEXT_PRIMARY,
            desc.z + 4,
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
        for idx in 0..total_slots {
            let r = desc.slot_rect(idx);
            if idx == 0 {
                let key = pagination_prev_node(node);
                out.with_sub_control(
                    key,
                    HitRegion::new(key, CONTROL_LAYER, u32::from(desc.z) + 1, r)
                        .with_cursor(CursorKind::Pointer),
                    A11yNode::new(Role::Button, "Previous Page", r).clickable(),
                    true,
                );
            } else if idx == total_slots - 1 {
                let key = pagination_next_node(node);
                out.with_sub_control(
                    key,
                    HitRegion::new(key, CONTROL_LAYER, u32::from(desc.z) + 1, r)
                        .with_cursor(CursorKind::Pointer),
                    A11yNode::new(Role::Button, "Next Page", r).clickable(),
                    true,
                );
            } else if let Some(page) = slots[idx - 1] {
                if desc.is_slot_visible(idx) {
                    let key = pagination_page_node(node, page);
                    out.with_sub_control(
                        key,
                        HitRegion::new(key, CONTROL_LAYER, u32::from(desc.z) + 1, r)
                            .with_cursor(CursorKind::Pointer),
                        A11yNode::new(Role::Button, format!("Page {page}"), r).clickable(),
                        true,
                    );
                }
            }
        }
    }

    out
}

fn emit_dot_pager(node: u64, desc: &PaginationDesc, state: ControlState) -> WidgetOutput {
    let total_pages = desc.total_pages.max(1);
    let visible = total_pages.min(MAX_PIPS);
    let current = desc.current_page.clamp(1, total_pages);
    let start = if total_pages <= MAX_PIPS {
        0
    } else {
        (current - 1)
            .saturating_sub(visible / 2)
            .min(total_pages - visible)
    };

    let border = if state.disabled {
        Token::DISABLED
    } else if state.phase == PointerPhase::Hovered || state.focused {
        Token::FOCUS_RING
    } else {
        Token::CARD_BORDER
    };

    let mut primitives = Vec::with_capacity(visible + 2);
    primitives.push(outlined(
        desc.rect,
        4.0,
        Token::NONE,
        border,
        1.0,
        0.0,
        desc.z,
    ));

    let step = desc.rect.width() / visible as f32;
    let cy = desc.rect.center().y;
    for index in 0..visible {
        let page = start + index + 1;
        let is_current = page == current;
        let size = if is_current { 10.0 } else { 6.0 };
        let cx = desc.rect.origin.x + step * (index as f32 + 0.5);
        let dot = Rect::new(cx - size * 0.5, cy - size * 0.5, size, size);
        let fill = if state.disabled {
            Token::CONTROL_DISABLED_THUMB
        } else if is_current {
            Token::PRIMARY
        } else {
            Token::CONTROL_TRACK
        };
        primitives.push(surface(dot, size * 0.5, fill, desc.z + 1));
    }

    let focus_visual = (state.focus_visible && !state.disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, 4.0));

    WidgetOutput {
        primitives,
        hit: (!state.disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
                .with_cursor(CursorKind::Pointer)
        }),
        a11y: Some(
            A11yNode::new(Role::Group, desc.label.clone(), desc.rect).disabled(state.disabled),
        ),
        focusable: !state.disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_slots_fold_middle_with_ellipsis() {
        let desc = PaginationDesc::new(Rect::new(0.0, 0.0, 320.0, 36.0), 20, 10);
        let slots = desc.visible_slots();
        assert_eq!(slots[0], Some(1));
        assert_eq!(slots[1], None);
        assert_eq!(slots[3], Some(10));
        assert_eq!(slots[5], None);
        assert_eq!(slots[6], Some(20));
    }

    #[test]
    fn pagination_state_navigates_within_bounds() {
        let mut st = PaginationState::new(1);
        assert!(!st.prev(5));
        assert!(st.next(5));
        assert_eq!(st.page, 2);
        assert!(st.go_to(99, 5));
        assert_eq!(st.page, 5);
    }

    #[test]
    fn the_dots_style_draws_one_pip_per_visible_page() {
        let desc = PaginationDesc::new(Rect::new(0.0, 0.0, 140.0, 24.0), 5, 3).dots();
        assert_eq!(desc.style, PaginationStyle::Dots);
        let output = emit_pagination(1, &desc, ControlState::default(), &[]);
        assert_eq!(output.primitives.len(), 6);
    }

    #[test]
    fn the_selected_pip_is_larger_and_primary() {
        let desc = PaginationDesc::new(Rect::new(0.0, 0.0, 140.0, 24.0), 5, 3).dots();
        let output = emit_pagination(1, &desc, ControlState::default(), &[]);
        let selected = &output.primitives[3];
        let neighbour = &output.primitives[2];
        assert!(selected.size[0] > neighbour.size[0]);
        assert_eq!(selected.fill_token_or_uv as u16, Token::PRIMARY.raw());
        assert_eq!(
            neighbour.fill_token_or_uv as u16,
            Token::CONTROL_TRACK.raw()
        );
    }

    #[test]
    fn the_dots_style_keeps_a_constant_primitive_count() {
        let desc = PaginationDesc::new(Rect::new(0.0, 0.0, 140.0, 24.0), 20, 10).dots();
        let mut counts = Vec::new();
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let state = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        counts.push(emit_pagination(1, &desc, state, &[]).primitives.len());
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
    fn slot_geometry_uses_unified_gap_and_hides_unused_slots_when_total_under_seven() {
        let desc = PaginationDesc::new(Rect::new(0.0, 0.0, 320.0, 36.0), 3, 2);
        let r0 = desc.slot_rect(0);
        let r1 = desc.slot_rect(1);
        assert!(((r1.origin.x - r0.max().x) - PAGINATION_SLOT_GAP).abs() < 1e-4);
        assert!(desc.is_slot_visible(0));
        assert!(desc.is_slot_visible(1));
        assert!(desc.is_slot_visible(3));
        assert!(!desc.is_slot_visible(4));
        assert!(!desc.is_slot_visible(7));
        assert!(desc.is_slot_visible(PAGINATION_TOTAL_SLOTS - 1));
    }
}
