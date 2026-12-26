use unbound_gpu::data::{
    BlendMode, GpuClipNode, GpuPrimitiveInstance, PrimFlags, PrimType, SubElement, pack_rgba8,
};
use unbound_math::color::linear_to_srgb;
use unbound_math::{Color, Rect, Vec2};
use unbound_theme::Token;

use crate::WidgetOutput;
use crate::primitive;

pub use crate::scroll::{
    DEFAULT_EDGE_AUTOSCROLL_INNER_MAX_SPEED_DP_S, DEFAULT_EDGE_AUTOSCROLL_MARGIN_DP,
    DEFAULT_EDGE_AUTOSCROLL_MIN_SPEED_DP_S, DEFAULT_EDGE_AUTOSCROLL_OUTER_MAX_SPEED_DP_S,
    EdgeAutoScrollConfig, EdgeScrollAxes, compute_edge_autoscroll_2d,
    compute_edge_autoscroll_velocity_2d,
};

pub const DEFAULT_MARQUEE_THRESHOLD_DP: f32 = 5.0;

pub const FLUENT_MARQUEE_FILL_ALPHA: f32 = 0.17;

pub const FLUENT_MARQUEE_BORDER_WIDTH_DP: f32 = 1.0;

pub const FLUENT_MARQUEE_CORNER_RADIUS_DP: f32 = 2.0;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum MarqueeMode {
    #[default]
    Replace,
    Add,
    Toggle,
    Subtract,
}

impl MarqueeMode {
    #[inline]
    #[must_use]
    pub const fn from_modifiers(alt: bool, ctrl: bool, shift: bool) -> Self {
        if alt {
            Self::Subtract
        } else if ctrl {
            Self::Toggle
        } else if shift {
            Self::Add
        } else {
            Self::Replace
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub enum MarqueePhase {
    #[default]
    Idle,
    Pending {
        press_viewport: Vec2,
        press_content: Vec2,
    },
    Active {
        anchor_content: Vec2,
        current_content: Vec2,
        mode: MarqueeMode,
    },
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct MarqueeSession {
    phase: MarqueePhase,
    threshold_dp: f32,
    pending_mode: MarqueeMode,
}

impl Default for MarqueeSession {
    fn default() -> Self {
        Self::new()
    }
}

impl MarqueeSession {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            phase: MarqueePhase::Idle,
            threshold_dp: DEFAULT_MARQUEE_THRESHOLD_DP,
            pending_mode: MarqueeMode::Replace,
        }
    }

    #[must_use]
    pub fn with_threshold(threshold_dp: f32) -> Self {
        Self {
            phase: MarqueePhase::Idle,
            threshold_dp: threshold_dp.max(0.0),
            pending_mode: MarqueeMode::Replace,
        }
    }

    #[inline]
    #[must_use]
    pub const fn threshold_dp(&self) -> f32 {
        self.threshold_dp
    }

    pub fn set_threshold_dp(&mut self, threshold_dp: f32) {
        self.threshold_dp = threshold_dp.max(0.0);
    }

    #[inline]
    #[must_use]
    pub const fn phase(&self) -> MarqueePhase {
        self.phase
    }

    #[inline]
    #[must_use]
    pub const fn is_idle(&self) -> bool {
        matches!(self.phase, MarqueePhase::Idle)
    }

    #[inline]
    #[must_use]
    pub const fn is_pending(&self) -> bool {
        matches!(self.phase, MarqueePhase::Pending { .. })
    }

    #[inline]
    #[must_use]
    pub const fn is_active(&self) -> bool {
        matches!(self.phase, MarqueePhase::Active { .. })
    }

    #[inline]
    #[must_use]
    pub const fn mode(&self) -> Option<MarqueeMode> {
        match self.phase {
            MarqueePhase::Idle => None,
            MarqueePhase::Pending { .. } => Some(self.pending_mode),
            MarqueePhase::Active { mode, .. } => Some(mode),
        }
    }

    pub fn begin_pending(&mut self, press_viewport: Vec2, press_content: Vec2, mode: MarqueeMode) {
        self.phase = MarqueePhase::Pending {
            press_viewport,
            press_content,
        };
        self.pending_mode = mode;
    }

    pub fn update_pointer(
        &mut self,
        pointer_viewport: Vec2,
        pointer_content: Vec2,
        mode: MarqueeMode,
    ) -> bool {
        match self.phase {
            MarqueePhase::Idle => false,
            MarqueePhase::Pending {
                press_viewport,
                press_content,
            } => {
                self.pending_mode = mode;
                let dist = (pointer_viewport - press_viewport).length();
                if dist >= self.threshold_dp {
                    self.phase = MarqueePhase::Active {
                        anchor_content: press_content,
                        current_content: pointer_content,
                        mode,
                    };
                    true
                } else {
                    false
                }
            }
            MarqueePhase::Active {
                anchor_content,
                current_content,
                mode: prev_mode,
            } => {
                let changed = current_content != pointer_content || prev_mode != mode;
                self.phase = MarqueePhase::Active {
                    anchor_content,
                    current_content: pointer_content,
                    mode,
                };
                changed
            }
        }
    }

    pub fn update_modifiers(&mut self, mode: MarqueeMode) -> bool {
        match &mut self.phase {
            MarqueePhase::Idle => false,
            MarqueePhase::Pending { .. } => {
                if self.pending_mode != mode {
                    self.pending_mode = mode;
                    true
                } else {
                    false
                }
            }
            MarqueePhase::Active {
                mode: active_mode, ..
            } => {
                if *active_mode != mode {
                    *active_mode = mode;
                    true
                } else {
                    false
                }
            }
        }
    }

    pub fn update_content_point(&mut self, content_point: Vec2) -> bool {
        if let MarqueePhase::Active {
            current_content, ..
        } = &mut self.phase
        {
            if *current_content != content_point {
                *current_content = content_point;
                return true;
            }
        }
        false
    }

    pub fn commit(&mut self) -> Option<Rect> {
        let rect = self.content_rect();
        self.phase = MarqueePhase::Idle;
        self.pending_mode = MarqueeMode::Replace;
        rect
    }

    pub fn cancel(&mut self) {
        self.phase = MarqueePhase::Idle;
        self.pending_mode = MarqueeMode::Replace;
    }

    #[must_use]
    pub fn content_rect(&self) -> Option<Rect> {
        let MarqueePhase::Active {
            anchor_content,
            current_content,
            ..
        } = self.phase
        else {
            return None;
        };
        let min_x = anchor_content.x.min(current_content.x);
        let min_y = anchor_content.y.min(current_content.y);
        let max_x = anchor_content.x.max(current_content.x);
        let max_y = anchor_content.y.max(current_content.y);
        Some(Rect::new(min_x, min_y, max_x - min_x, max_y - min_y))
    }

    #[must_use]
    pub fn viewport_rect(&self, viewport: Rect, scroll_offset: Vec2) -> Option<Rect> {
        if viewport.size.x <= 0.0 || viewport.size.y <= 0.0 {
            return None;
        }
        let r = self.content_rect()?;
        let vp_min = viewport.origin;
        let vp_max = viewport.max();

        let raw_x0 = vp_min.x + r.origin.x - scroll_offset.x;
        let raw_y0 = vp_min.y + r.origin.y - scroll_offset.y;
        let raw_x1 = vp_min.x + r.max().x - scroll_offset.x;
        let raw_y1 = vp_min.y + r.max().y - scroll_offset.y;

        if raw_x1 <= vp_min.x || raw_x0 >= vp_max.x || raw_y1 <= vp_min.y || raw_y0 >= vp_max.y {
            return None;
        }

        let x0 = raw_x0.clamp(vp_min.x, vp_max.x);
        let y0 = raw_y0.clamp(vp_min.y, vp_max.y);
        let x1 = raw_x1.clamp(vp_min.x, vp_max.x);
        let y1 = raw_y1.clamp(vp_min.y, vp_max.y);
        let w = (x1 - x0).max(0.0);
        let h = (y1 - y0).max(0.0);
        (w > 0.0 || h > 0.0).then_some(Rect::new(x0, y0, w, h))
    }
}

#[inline]
#[must_use]
pub fn rects_strictly_intersect(a: Rect, b: Rect) -> bool {
    if a.size.x <= 0.0 || a.size.y <= 0.0 || b.size.x <= 0.0 || b.size.y <= 0.0 {
        return false;
    }
    let overlap_w = a.max().x.min(b.max().x) - a.origin.x.max(b.origin.x);
    let overlap_h = a.max().y.min(b.max().y) - a.origin.y.max(b.origin.y);
    overlap_w > 0.0 && overlap_h > 0.0
}

#[must_use]
pub fn hit_items_strict(marquee: Rect, items: &[Rect]) -> Vec<usize> {
    if marquee.size.x <= 0.0 || marquee.size.y <= 0.0 {
        return Vec::new();
    }
    items
        .iter()
        .enumerate()
        .filter_map(|(idx, &item)| rects_strictly_intersect(marquee, item).then_some(idx))
        .collect()
}

#[inline]
fn linear_color_to_srgb8(color: Color, alpha_scale: f32) -> [u8; 4] {
    let to_u8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    [
        to_u8(linear_to_srgb(color.r.clamp(0.0, 1.0))),
        to_u8(linear_to_srgb(color.g.clamp(0.0, 1.0))),
        to_u8(linear_to_srgb(color.b.clamp(0.0, 1.0))),
        to_u8((color.a * alpha_scale).clamp(0.0, 1.0)),
    ]
}

#[must_use]
pub fn emit_marquee_overlay(
    marquee_viewport_rect: Rect,
    viewport_clip: Rect,
    accent: Color,
    z: f32,
) -> WidgetOutput {
    let mut out = WidgetOutput::default();
    if viewport_clip.size.x <= 0.0 || viewport_clip.size.y <= 0.0 {
        return out;
    }
    if marquee_viewport_rect.size.x <= 0.0 && marquee_viewport_rect.size.y <= 0.0 {
        return out;
    }
    if marquee_viewport_rect.max().x <= viewport_clip.origin.x
        || marquee_viewport_rect.origin.x >= viewport_clip.max().x
        || marquee_viewport_rect.max().y <= viewport_clip.origin.y
        || marquee_viewport_rect.origin.y >= viewport_clip.max().y
    {
        return out;
    }

    let z_u16 = z.clamp(0.0, f32::from(u16::MAX)).round() as u16;
    let clip_idx = out.push_clip(GpuClipNode::from_aabb(viewport_clip.to_min_max_array()));

    let fill_rgba = linear_color_to_srgb8(accent, FLUENT_MARQUEE_FILL_ALPHA);
    let border_rgba = linear_color_to_srgb8(accent, 1.0);

    let mut rect_prim = primitive::instance(
        marquee_viewport_rect,
        [FLUENT_MARQUEE_CORNER_RADIUS_DP; 4],
        Token::NONE,
        Token::NONE,
        FLUENT_MARQUEE_BORDER_WIDTH_DP,
        0.0,
        PrimType::RoundedRect,
        SubElement::Background,
        z_u16,
    );
    rect_prim.fill_token_or_uv = pack_rgba8(fill_rgba);
    rect_prim.border_token_or_tex = pack_rgba8(border_rgba);
    rect_prim.border_width = unbound_math::f16::f32_to_f16(FLUENT_MARQUEE_BORDER_WIDTH_DP);
    rect_prim.clip_idx = clip_idx;
    let flags = PrimFlags::with_sub(
        SubElement::Background,
        PrimFlags(PrimFlags::DIRECT_RGBA_FILL.bits() | PrimFlags::DIRECT_RGBA_BORDER.bits()),
    );
    rect_prim.prim_type_and_flags =
        GpuPrimitiveInstance::pack_type(PrimType::RoundedRect, BlendMode::Normal, flags.bits());
    out.primitives.push(rect_prim);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_gpu::data::{CLIP_NONE, unpack_rgba8};

    #[test]
    fn marquee_mode_follows_strict_modifier_priority() {
        assert_eq!(
            MarqueeMode::from_modifiers(false, false, false),
            MarqueeMode::Replace
        );
        assert_eq!(
            MarqueeMode::from_modifiers(false, false, true),
            MarqueeMode::Add
        );
        assert_eq!(
            MarqueeMode::from_modifiers(false, true, false),
            MarqueeMode::Toggle
        );
        assert_eq!(
            MarqueeMode::from_modifiers(false, true, true),
            MarqueeMode::Toggle
        );
        assert_eq!(
            MarqueeMode::from_modifiers(true, false, false),
            MarqueeMode::Subtract
        );
        assert_eq!(
            MarqueeMode::from_modifiers(true, false, true),
            MarqueeMode::Subtract
        );
        assert_eq!(
            MarqueeMode::from_modifiers(true, true, false),
            MarqueeMode::Subtract
        );
        assert_eq!(
            MarqueeMode::from_modifiers(true, true, true),
            MarqueeMode::Subtract
        );
    }

    #[test]
    fn marquee_session_threshold_promotion_locks_press_anchor_and_supports_live_updates() {
        let mut session = MarqueeSession::new();
        assert!(session.is_idle());
        assert_eq!(session.threshold_dp(), DEFAULT_MARQUEE_THRESHOLD_DP);

        let press_vp = Vec2::new(100.0, 100.0);
        let press_content = Vec2::new(150.0, 300.0);
        session.begin_pending(press_vp, press_content, MarqueeMode::Replace);
        assert!(session.is_pending());
        assert_eq!(session.content_rect(), None);

        assert!(!session.update_pointer(
            Vec2::new(103.0, 103.8),
            Vec2::new(153.0, 303.8),
            MarqueeMode::Replace,
        ));
        assert!(session.is_pending());

        assert!(session.update_pointer(
            Vec2::new(103.0, 104.0),
            Vec2::new(153.0, 304.0),
            MarqueeMode::Add,
        ));
        assert!(session.is_active());
        assert_eq!(
            session.phase(),
            MarqueePhase::Active {
                anchor_content: press_content,
                current_content: Vec2::new(153.0, 304.0),
                mode: MarqueeMode::Add,
            }
        );
        assert_eq!(
            session.content_rect(),
            Some(Rect::new(150.0, 300.0, 3.0, 4.0))
        );

        assert!(session.update_modifiers(MarqueeMode::Subtract));
        assert!(!session.update_modifiers(MarqueeMode::Subtract));
        assert_eq!(session.mode(), Some(MarqueeMode::Subtract));

        assert!(session.update_content_point(Vec2::new(50.0, 100.0)));
        assert_eq!(
            session.content_rect(),
            Some(Rect::new(50.0, 100.0, 100.0, 200.0))
        );

        let committed = session.commit();
        assert_eq!(committed, Some(Rect::new(50.0, 100.0, 100.0, 200.0)));
        assert!(session.is_idle());
    }

    #[test]
    fn marquee_session_cancel_resets_without_commit_and_viewport_rect_clips_2d() {
        let mut session = MarqueeSession::with_threshold(0.0);
        session.begin_pending(
            Vec2::new(20.0, 20.0),
            Vec2::new(100.0, 200.0),
            MarqueeMode::Replace,
        );
        assert!(session.update_pointer(
            Vec2::new(20.0, 20.0),
            Vec2::new(500.0, 700.0),
            MarqueeMode::Replace,
        ));

        let viewport = Rect::new(10.0, 20.0, 300.0, 200.0);
        let projected = session
            .viewport_rect(viewport, Vec2::new(150.0, 250.0))
            .expect("clipped viewport rect");
        assert_eq!(projected, viewport);

        assert_eq!(
            session.viewport_rect(viewport, Vec2::new(1000.0, 0.0)),
            None
        );

        session.cancel();
        assert!(session.is_idle());
        assert_eq!(session.commit(), None);
    }

    #[test]
    fn strict_intersection_rejects_touching_edges_and_degenerate_rects() {
        let base = Rect::new(10.0, 10.0, 100.0, 100.0);
        assert!(!rects_strictly_intersect(
            base,
            Rect::new(110.0, 10.0, 50.0, 100.0)
        ));
        assert!(!rects_strictly_intersect(
            base,
            Rect::new(10.0, 110.0, 100.0, 50.0)
        ));
        assert!(!rects_strictly_intersect(
            base,
            Rect::new(50.0, 50.0, 0.0, 20.0)
        ));
        assert!(!rects_strictly_intersect(
            Rect::new(50.0, 50.0, 20.0, 0.0),
            base
        ));
        assert!(rects_strictly_intersect(
            base,
            Rect::new(109.5, 109.5, 10.0, 10.0)
        ));

        let items = [
            Rect::new(0.0, 0.0, 10.0, 10.0),
            Rect::new(10.0, 10.0, 0.0, 50.0),
            Rect::new(50.0, 50.0, 20.0, 20.0),
            Rect::new(109.0, 50.0, 5.0, 5.0),
        ];
        assert_eq!(hit_items_strict(base, &items), vec![2, 3]);
    }

    #[test]
    fn edge_autoscroll_2d_curve_respects_zones_axes_and_progressive_outer_ramp() {
        let vp = Rect::new(100.0, 50.0, 400.0, 300.0);
        let cfg = EdgeAutoScrollConfig::default();

        assert_eq!(
            compute_edge_autoscroll_2d(
                vp,
                Vec2::new(300.0, 200.0),
                EdgeScrollAxes::BOTH,
                &cfg,
                0.1
            ),
            Vec2::ZERO
        );

        let mid_right = compute_edge_autoscroll_2d(
            vp,
            Vec2::new(500.0 - 18.0, 200.0),
            EdgeScrollAxes::BOTH,
            &cfg,
            1.0,
        );
        assert!((mid_right.x - 490.0).abs() < 1e-3);
        assert_eq!(mid_right.y, 0.0);

        let top_edge =
            compute_edge_autoscroll_2d(vp, Vec2::new(300.0, 50.0), EdgeScrollAxes::BOTH, &cfg, 0.5);
        assert_eq!(top_edge.x, 0.0);
        assert!((top_edge.y - (-800.0)).abs() < 1e-3);

        let outer = compute_edge_autoscroll_2d(
            vp,
            Vec2::new(100.0 - 36.0, 350.0 + 72.0),
            EdgeScrollAxes::BOTH,
            &cfg,
            0.25,
        );
        assert!((outer.x - (-800.0)).abs() < 1e-3);
        assert!((outer.y - 800.0).abs() < 1e-3);

        let vertical_only = compute_edge_autoscroll_2d(
            vp,
            Vec2::new(100.0 - 36.0, 350.0 + 36.0),
            EdgeScrollAxes::VERTICAL,
            &cfg,
            0.5,
        );
        assert_eq!(vertical_only.x, 0.0);
        assert!((vertical_only.y - 1600.0).abs() < 1e-3);
    }

    #[test]
    fn emit_marquee_overlay_uses_fluent_accent_fill_border_radius_and_clip() {
        let clip = Rect::new(10.0, 20.0, 300.0, 200.0);
        let marquee = Rect::new(40.0, 50.0, 120.0, 80.0);
        let accent = Color::from_srgb8(0, 120, 212, 255);
        let out = emit_marquee_overlay(marquee, clip, accent, 950.0);

        assert_eq!(out.clips.len(), 1);
        assert_eq!(out.clips[0].aabb_clip, clip.to_min_max_array());
        assert_eq!(out.primitives.len(), 1);

        let prim = &out.primitives[0];
        assert_ne!(prim.clip_idx, CLIP_NONE);
        assert_eq!(prim.clip_idx, 0);
        assert_eq!(prim.depth_u16(), 950);

        let fill = unpack_rgba8(prim.fill_token_or_uv);
        let border = unpack_rgba8(prim.border_token_or_tex);
        assert_eq!([fill[0], fill[1], fill[2]], [0, 120, 212]);
        assert!(
            (41..=46).contains(&fill[3]),
            "fill alpha={} (~17%)",
            fill[3]
        );
        assert_eq!(border, [0, 120, 212, 255]);

        let flags = (prim.prim_type_and_flags >> 16) as u16;
        assert_ne!(flags & PrimFlags::DIRECT_RGBA_FILL.bits(), 0);
        assert_ne!(flags & PrimFlags::DIRECT_RGBA_BORDER.bits(), 0);

        let outside = emit_marquee_overlay(Rect::new(400.0, 50.0, 40.0, 40.0), clip, accent, 950.0);
        assert!(outside.primitives.is_empty());
    }
}
