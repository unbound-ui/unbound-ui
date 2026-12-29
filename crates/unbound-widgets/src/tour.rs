
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_input::{CursorKind, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::guidance::TargetAnchorRegistry;
use crate::primitive::{glyphs, outlined, surface};
use crate::surface_chrome::{OverlayElevationTier, SurfaceChrome, SurfaceOverride};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

const TOUR_BUBBLE_RADIUS: f32 = 8.0;
const TOUR_BUBBLE_PADDING: f32 = 16.0;
const TOUR_BUTTON_HEIGHT: f32 = 32.0;
const TOUR_BUTTON_WIDTH: f32 = 56.0;
const TOUR_BUTTON_GAP: f32 = 8.0;
const TOUR_BUTTON_RADIUS: f32 = 4.0;
const TOUR_BUBBLE_HEIGHT: f32 = 72.0;
const TOUR_BUBBLE_MIN_WIDTH: f32 = 240.0;
const TOUR_BUBBLE_GAP: f32 = 8.0;

#[inline]
fn is_valid_tour_rect(rect: Rect) -> bool {
    let x = rect.origin.x;
    let y = rect.origin.y;
    let w = rect.width();
    let h = rect.height();
    x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0
}

#[derive(Clone, Debug, PartialEq)]
pub struct TourStep {
    pub target: Rect,
    pub target_id: Option<String>,
    pub title: String,
    pub body: String,
}

impl TourStep {
    #[must_use]
    pub fn new(target: Rect, title: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            target,
            target_id: None,
            title: title.into(),
            body: body.into(),
        }
    }

    #[must_use]
    pub fn from_anchor(
        target_id: impl Into<String>,
        title: impl Into<String>,
        body: impl Into<String>,
    ) -> Self {
        Self {
            target: Rect::ZERO,
            target_id: Some(target_id.into()),
            title: title.into(),
            body: body.into(),
        }
    }

    #[must_use]
    pub fn with_target_id(mut self, target_id: impl Into<String>) -> Self {
        self.target_id = Some(target_id.into());
        self
    }

    #[must_use]
    pub fn resolve_target(&self, registry: &TargetAnchorRegistry) -> Option<Rect> {
        if let Some(id) = self.target_id.as_deref() {
            if let Some(rect) = registry.resolve(id) {
                return Some(rect);
            }
        }
        is_valid_tour_rect(self.target).then_some(self.target)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TourState {
    pub active: bool,
    pub step: usize,
}

impl TourState {
    pub fn start(&mut self) {
        self.active = true;
        self.step = 0;
    }

    pub fn prev(&mut self) {
        self.step = self.step.saturating_sub(1);
    }

    pub fn next(&mut self, total: usize) {
        if self.step + 1 < total {
            self.step += 1;
        } else {
            self.active = false;
        }
    }

    pub fn skip(&mut self) {
        self.active = false;
    }

    #[must_use]
    pub const fn is_last_step(&self, total: usize) -> bool {
        total == 0 || self.step + 1 >= total
    }

    pub fn handle_target_click(&mut self, total: usize) -> bool {
        if !self.active {
            return false;
        }
        self.next(total);
        true
    }

    pub fn handle_click_at(&mut self, pos: Vec2, target: Rect, total: usize) -> bool {
        if !self.active || !is_valid_tour_rect(target) || !target.contains_point(pos) {
            return false;
        }
        self.next(total);
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TourAction {
    Prev,
    Next,
    Skip,
    TargetClicked,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TourDesc {
    pub rect: Rect,
    pub target: Rect,
    pub target_id: Option<String>,
    pub advance_on_target_click: bool,
    pub title: String,
    pub step: usize,
    pub total_steps: usize,
    pub z: u16,
    pub surface_override: Option<SurfaceOverride>,
}

impl TourDesc {
    #[must_use]
    pub fn new(rect: Rect, target: Rect, title: impl Into<String>) -> Self {
        Self {
            rect,
            target,
            target_id: None,
            advance_on_target_click: true,
            title: title.into(),
            step: 1,
            total_steps: 3,
            z: 900,
            surface_override: None,
        }
    }

    #[must_use]
    pub fn from_anchor(
        rect: Rect,
        target_id: impl Into<String>,
        title: impl Into<String>,
    ) -> Self {
        Self {
            rect,
            target: Rect::ZERO,
            target_id: Some(target_id.into()),
            advance_on_target_click: true,
            title: title.into(),
            step: 1,
            total_steps: 3,
            z: 900,
            surface_override: None,
        }
    }

    #[must_use]
    pub fn from_step(rect: Rect, step: &TourStep, index: usize, total_steps: usize) -> Self {
        Self {
            rect,
            target: step.target,
            target_id: step.target_id.clone(),
            advance_on_target_click: true,
            title: step.title.clone(),
            step: index.saturating_add(1),
            total_steps: total_steps.max(1),
            z: 900,
            surface_override: None,
        }
    }

    #[must_use]
    pub fn with_target_id(mut self, target_id: impl Into<String>) -> Self {
        self.target_id = Some(target_id.into());
        self
    }

    #[must_use]
    pub const fn with_advance_on_target_click(mut self, enabled: bool) -> Self {
        self.advance_on_target_click = enabled;
        self
    }

    #[must_use]
    pub const fn with_surface_override(mut self, surface_override: SurfaceOverride) -> Self {
        self.surface_override = Some(surface_override);
        self
    }

    #[must_use]
    pub fn resolve_target(&self, registry: &TargetAnchorRegistry) -> Option<Rect> {
        if let Some(id) = self.target_id.as_deref() {
            if let Some(rect) = registry.resolve(id) {
                return Some(rect);
            }
        }
        is_valid_tour_rect(self.target).then_some(self.target)
    }

    #[must_use]
    pub fn with_resolved_target(&self, registry: &TargetAnchorRegistry) -> Self {
        let mut resolved = self.clone();
        resolved.target = self.resolve_target(registry).unwrap_or(Rect::ZERO);
        resolved
    }
}

#[must_use]
pub const fn tour_prev_node(base: u64) -> u64 {
    base ^ 0x544F_5552_0001
}

#[must_use]
pub const fn tour_next_node(base: u64) -> u64 {
    base ^ 0x544F_5552_0002
}

#[must_use]
pub const fn tour_skip_node(base: u64) -> u64 {
    base ^ 0x544F_5552_0003
}

#[must_use]
pub fn classify_tour_click(
    base_node: u64,
    clicked_node: u64,
    pos: Vec2,
    desc: &TourDesc,
) -> Option<TourAction> {
    if clicked_node == tour_skip_node(base_node) {
        return Some(TourAction::Skip);
    }
    if clicked_node == tour_prev_node(base_node) {
        return Some(TourAction::Prev);
    }
    if clicked_node == tour_next_node(base_node) {
        return Some(TourAction::Next);
    }
    if desc.advance_on_target_click
        && is_valid_tour_rect(desc.target)
        && desc.target.contains_point(pos)
    {
        return Some(TourAction::TargetClicked);
    }
    None
}

#[must_use]
pub fn tour_bubble_rect(viewport: Rect, target: Rect) -> Rect {
    let bubble_w = TOUR_BUBBLE_MIN_WIDTH
        .min(viewport.width() - TOUR_BUBBLE_GAP * 2.0)
        .max(216.0);
    let bubble_h = TOUR_BUBBLE_HEIGHT.min((viewport.height() - TOUR_BUBBLE_GAP * 2.0).max(48.0));

    if !is_valid_tour_rect(target) {
        let bubble_x = viewport.origin.x + ((viewport.width() - bubble_w) * 0.5).max(0.0);
        let bubble_y = viewport.origin.y + ((viewport.height() - bubble_h) * 0.5).max(0.0);
        return Rect::new(bubble_x, bubble_y, bubble_w, bubble_h);
    }

    let bubble_x = target
        .origin
        .x
        .min(viewport.max().x - bubble_w - TOUR_BUBBLE_GAP)
        .max(viewport.origin.x + TOUR_BUBBLE_GAP);
    let below_y = target.max().y + TOUR_BUBBLE_GAP;
    let above_y = viewport.origin.y + TOUR_BUBBLE_GAP;
    let bubble_y = if below_y + bubble_h <= viewport.max().y - TOUR_BUBBLE_GAP {
        below_y
    } else if above_y + bubble_h <= target.origin.y - TOUR_BUBBLE_GAP {
        above_y
    } else {
        below_y
    };
    Rect::new(bubble_x, bubble_y, bubble_w, bubble_h)
}

#[must_use]
pub fn emit_tour(
    node: u64,
    desc: &TourDesc,
    state: ControlState,
    label_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(10 + label_glyphs.len());
    let mut payloads = Vec::with_capacity(label_glyphs.len());

    let r = desc.rect;
    let t = desc.target;
    let has_target = is_valid_tour_rect(t);
    if has_target {
        let scrim_rects = [
            Rect::new(
                r.origin.x,
                r.origin.y,
                r.width(),
                (t.origin.y - r.origin.y).max(0.0),
            ),
            Rect::new(
                r.origin.x,
                t.max().y,
                r.width(),
                (r.max().y - t.max().y).max(0.0),
            ),
            Rect::new(
                r.origin.x,
                t.origin.y,
                (t.origin.x - r.origin.x).max(0.0),
                t.height(),
            ),
            Rect::new(
                t.max().x,
                t.origin.y,
                (r.max().x - t.max().x).max(0.0),
                t.height(),
            ),
        ];
        for sr in scrim_rects {
            let mut scrim = surface(sr, 0.0, Token::SURFACE_SUNKEN, desc.z);
            scrim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(scrim.depth_u16(), 0.45);
            primitives.push(scrim);
        }

        let hovered = state.phase == PointerPhase::Hovered;
        primitives.push(outlined(
            t,
            4.0,
            Token::NONE,
            if hovered {
                Token::PRIMARY
            } else {
                Token::FOCUS_RING
            },
            2.0,
            0.0,
            desc.z + 1,
        ));
    } else {
        let mut scrim = surface(r, 0.0, Token::SURFACE_SUNKEN, desc.z);
        scrim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(scrim.depth_u16(), 0.45);
        primitives.push(scrim);
    }

    let bubble_r = tour_bubble_rect(desc.rect, desc.target);
    let bubble_chrome = SurfaceChrome::overlay(bubble_r, desc.z + 2)
        .with_node(node)
        .with_radius(TOUR_BUBBLE_RADIUS)
        .with_elevation(OverlayElevationTier::Flyout)
        .with_override_opt(desc.surface_override);

    let button_y = bubble_r.max().y - TOUR_BUBBLE_PADDING - TOUR_BUTTON_HEIGHT;
    let skip_r = Rect::new(
        bubble_r.origin.x + TOUR_BUBBLE_PADDING,
        button_y,
        TOUR_BUTTON_WIDTH,
        TOUR_BUTTON_HEIGHT,
    );
    let next_r = Rect::new(
        bubble_r.max().x - TOUR_BUBBLE_PADDING - TOUR_BUTTON_WIDTH,
        button_y,
        TOUR_BUTTON_WIDTH,
        TOUR_BUTTON_HEIGHT,
    );
    let prev_r = Rect::new(
        next_r.origin.x - TOUR_BUTTON_GAP - TOUR_BUTTON_WIDTH,
        button_y,
        TOUR_BUTTON_WIDTH,
        TOUR_BUTTON_HEIGHT,
    );
    primitives.push(outlined(
        skip_r,
        TOUR_BUTTON_RADIUS,
        Token::CONTROL_FILL,
        Token::CONTROL_STROKE,
        1.0,
        0.0,
        desc.z + 3,
    ));
    primitives.push(outlined(
        prev_r,
        TOUR_BUTTON_RADIUS,
        Token::CONTROL_FILL,
        Token::CONTROL_STROKE,
        1.0,
        0.0,
        desc.z + 3,
    ));
    primitives.push(surface(
        next_r,
        TOUR_BUTTON_RADIUS,
        Token::PRIMARY,
        desc.z + 3,
    ));

    let focus_visual = (state.focus_visible)
        .then(|| crate::FocusVisualSpec::standard(bubble_r, TOUR_BUBBLE_RADIUS));

    if !label_glyphs.is_empty() {
        glyphs(
            label_glyphs,
            Token::TEXT_PRIMARY,
            desc.z + 5,
            &mut primitives,
            &mut payloads,
        );
    }

    let hit = (!state.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z + 2), bubble_r)
            .with_cursor(CursorKind::Pointer)
    });
    let a11y = A11yNode::new(Role::Dialog, desc.title.clone(), bubble_r)
        .with_modal(true)
        .disabled(state.disabled);

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !state.disabled,
        focus_visual,
        ..Default::default()
    }
    .with_surface(bubble_chrome);

    if !state.disabled {
        for (sub_key, r_btn, label_str) in [
            (tour_skip_node(node), skip_r, "Skip"),
            (tour_prev_node(node), prev_r, "Prev"),
            (tour_next_node(node), next_r, "Next"),
        ] {
            out.with_sub_control(
                sub_key,
                HitRegion::new(sub_key, CONTROL_LAYER, u32::from(desc.z) + 3, r_btn)
                    .with_cursor(CursorKind::Pointer),
                A11yNode::new(Role::Button, label_str, r_btn).clickable(),
                true,
            );
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tour_bubble_uses_overlay_surface_chrome_and_responds_to_surface_style() {
        let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
        let target = Rect::new(120.0, 100.0, 120.0, 40.0);
        let desc = TourDesc::new(viewport, target, "Step 1");
        let out = emit_tour(42, &desc, ControlState::default(), &[]);
        assert_eq!(out.surfaces.len(), 1);
        assert_eq!(out.surfaces[0].role, crate::SurfaceRole::Overlay);
        assert!(out.a11y.as_ref().is_some_and(|node| node.modal));

        let mut acrylic = crate::SceneCollector::new(0);
        acrylic.set_surface_context(crate::SurfaceContext::default().with_supports_backdrop(true));
        acrylic.push(42, out.clone());
        assert_eq!(acrylic.backdrops.len(), 1);
        assert_eq!(
            acrylic.backdrops[0].preset,
            unbound_theme::AcrylicPreset::Transient
        );

        let mut solid = crate::SceneCollector::new(0);
        solid.set_surface_context(crate::SurfaceContext {
            theme: unbound_theme::ThemeKind::Dark,
            style: crate::SurfaceStyle::Solid,
            system_transparency_enabled: true,
            corner: unbound_theme::CornerContext::default(),
            supports_backdrop: true,
            resolved_surfaces: None,
        });
        solid.push(42, out.clone());
        assert!(solid.backdrops.is_empty());

        let locked_desc =
            desc.with_surface_override(SurfaceOverride::Style(crate::SurfaceStyle::Solid));
        let locked = emit_tour(43, &locked_desc, ControlState::default(), &[]);
        let mut locked_col = crate::SceneCollector::new(0);
        locked_col.set_surface_context(crate::SurfaceContext::default().with_supports_backdrop(true));
        locked_col.push(43, locked);
        assert!(locked_col.backdrops.is_empty());
    }

    #[test]
    fn tour_step_and_desc_resolve_dynamic_anchor_and_keep_fixed_rect_compat() {
        let viewport = Rect::new(0.0, 0.0, 960.0, 640.0);
        let fixed_rect = Rect::new(50.0, 60.0, 100.0, 32.0);
        let live_rect_1 = Rect::new(120.0, 140.0, 140.0, 40.0);
        let live_rect_2 = Rect::new(300.0, 260.0, 180.0, 44.0);

        let mut registry = TargetAnchorRegistry::new();
        registry.begin_frame();
        assert!(registry.register("settings.save_btn", live_rect_1));

        let step = TourStep::from_anchor("settings.save_btn", "Save", "Click save");
        assert_eq!(step.resolve_target(&registry), Some(live_rect_1));
        let desc = TourDesc::from_step(viewport, &step, 0, 2);
        assert_eq!(desc.step, 1);
        assert_eq!(desc.total_steps, 2);
        assert_eq!(desc.resolve_target(&registry), Some(live_rect_1));

        registry.begin_frame();
        assert!(registry.register("settings.save_btn", live_rect_2));
        assert_eq!(desc.resolve_target(&registry), Some(live_rect_2));
        let resolved = desc.with_resolved_target(&registry);
        assert_eq!(resolved.target, live_rect_2);

        let fixed_desc = TourDesc::new(viewport, fixed_rect, "Fixed step");
        assert_eq!(fixed_desc.resolve_target(&registry), Some(fixed_rect));
        assert_eq!(
            fixed_desc.with_resolved_target(&registry).target,
            fixed_rect
        );
    }

    #[test]
    fn tour_missing_or_stale_anchor_degrades_safely_without_highlight_ring() {
        let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
        let mut registry = TargetAnchorRegistry::new();
        registry.begin_frame();
        assert!(registry.register("ephemeral.btn", Rect::new(100.0, 100.0, 80.0, 32.0)));

        registry.begin_frame();
        let desc = TourDesc::from_anchor(viewport, "ephemeral.btn", "Missing target")
            .with_resolved_target(&registry);
        assert_eq!(desc.target, Rect::ZERO);

        let out = emit_tour(99, &desc, ControlState::default(), &[]);
        assert_eq!(out.primitives.len(), 4);
        let bubble = tour_bubble_rect(viewport, Rect::ZERO);
        assert!(bubble.origin.x > 0.0 && bubble.origin.y > 0.0);
        assert!(bubble.max().x < viewport.max().x && bubble.max().y < viewport.max().y);
    }

    #[test]
    fn tour_state_advances_on_target_click_closes_on_last_and_skips() {
        let target = Rect::new(120.0, 100.0, 120.0, 40.0);
        let mut state = TourState::default();
        assert!(!state.handle_target_click(2));

        state.start();
        assert!(state.active);
        assert_eq!(state.step, 0);
        assert!(!state.is_last_step(2));

        assert!(!state.handle_click_at(Vec2::new(10.0, 10.0), target, 2));
        assert_eq!(state.step, 0);

        assert!(state.handle_click_at(Vec2::new(150.0, 120.0), target, 2));
        assert!(state.active);
        assert_eq!(state.step, 1);
        assert!(state.is_last_step(2));

        assert!(state.handle_click_at(Vec2::new(150.0, 120.0), target, 2));
        assert!(!state.active);

        state.start();
        state.prev();
        assert_eq!(state.step, 0);
        state.next(3);
        assert_eq!(state.step, 1);
        state.skip();
        assert!(!state.active);
    }

    #[test]
    fn classify_tour_click_routes_buttons_and_cutout_target() {
        let base = 77_u64;
        let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
        let target = Rect::new(120.0, 100.0, 120.0, 40.0);
        let desc = TourDesc::new(viewport, target, "Step");

        assert_eq!(
            classify_tour_click(base, tour_skip_node(base), Vec2::ZERO, &desc),
            Some(TourAction::Skip)
        );
        assert_eq!(
            classify_tour_click(base, tour_prev_node(base), Vec2::ZERO, &desc),
            Some(TourAction::Prev)
        );
        assert_eq!(
            classify_tour_click(base, tour_next_node(base), Vec2::ZERO, &desc),
            Some(TourAction::Next)
        );
        assert_eq!(
            classify_tour_click(base, 1234, Vec2::new(150.0, 120.0), &desc),
            Some(TourAction::TargetClicked)
        );
        assert_eq!(
            classify_tour_click(base, 1234, Vec2::new(10.0, 10.0), &desc),
            None
        );

        let manual = desc.with_advance_on_target_click(false);
        assert_eq!(
            classify_tour_click(base, 1234, Vec2::new(150.0, 120.0), &manual),
            None
        );
    }
}
