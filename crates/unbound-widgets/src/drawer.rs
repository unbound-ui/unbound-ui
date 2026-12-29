
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_anim::{MotionCategory, MotionPolicy};
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_input::{HitLayer, HitRegion, ScopeId};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::overlay::{BackdropRequest, OverlayEntry};
use crate::primitive::surface;
use crate::surface_chrome::{OverlayElevationTier, SurfaceChrome, SurfaceOverride};
use crate::{ControlState, WidgetOutput};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DrawerSide {
    Left,
    #[default]
    Right,
    Top,
    Bottom,
}

pub const DRAWER_BLUR: f32 = 12.0;
pub const DRAWER_RADIUS: f32 = 8.0;

#[derive(Clone, Debug, PartialEq)]
pub struct DrawerDesc {
    pub viewport: Rect,
    pub side: DrawerSide,
    pub size: f32,
    pub radius: f32,
    pub backdrop_blur: f32,
    pub dismissible: bool,
    pub z: u16,
    pub surface_override: Option<SurfaceOverride>,
}

impl DrawerDesc {
    #[must_use]
    pub fn new(viewport: Rect, side: DrawerSide, size: f32) -> Self {
        Self {
            viewport,
            side,
            size,
            radius: DRAWER_RADIUS,
            backdrop_blur: DRAWER_BLUR,
            dismissible: true,
            z: 930,
            surface_override: None,
        }
    }

    #[must_use]
    pub fn with_backdrop(mut self, blur: f32) -> Self {
        self.backdrop_blur = blur;
        self
    }

    #[must_use]
    pub fn permanent(mut self) -> Self {
        self.dismissible = false;
        self
    }

    #[must_use]
    pub const fn with_surface_override(mut self, surface_override: SurfaceOverride) -> Self {
        self.surface_override = Some(surface_override);
        self
    }

    #[must_use]
    pub const fn inner_axis(&self) -> bool {
        matches!(self.side, DrawerSide::Left | DrawerSide::Right)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DrawerState {
    openness: f32,
    velocity: f32,
    target: f32,
}

impl DrawerState {
    #[must_use]
    pub fn new(open: bool) -> Self {
        let openness = if open { 1.0 } else { 0.0 };
        Self {
            openness,
            velocity: 0.0,
            target: openness,
        }
    }

    #[must_use]
    pub fn openness(&self) -> f32 {
        self.openness
    }

    #[must_use]
    pub fn is_open(&self) -> bool {
        (self.openness - 1.0).abs() < 0.001
    }

    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.openness < 0.001
    }

    #[must_use]
    pub const fn target(&self) -> f32 {
        self.target
    }

    #[must_use]
    pub fn is_animating(&self) -> bool {
        (self.target - self.openness).abs() > f32::EPSILON || self.velocity.abs() > f32::EPSILON
    }

    pub fn open(&mut self) {
        self.target = 1.0;
    }

    pub fn close(&mut self) {
        self.target = 0.0;
    }

    pub fn set_open(&mut self, open: bool) {
        self.target = if open { 1.0 } else { 0.0 };
    }

    pub fn snap_to(&mut self, open: bool) {
        let target = if open { 1.0 } else { 0.0 };
        self.openness = target;
        self.target = target;
        self.velocity = 0.0;
    }

    pub fn step_with_policy(&mut self, dt: f32, policy: MotionPolicy) -> bool {
        if !self.is_animating() {
            return false;
        }
        if policy.should_snap_for(MotionCategory::Movement, false) {
            self.openness = self.target;
            self.velocity = 0.0;
            return true;
        }
        let scaled_dt = policy.effective_dt_for(MotionCategory::Movement, dt);
        if scaled_dt <= 0.0 {
            return false;
        }
        let before = self.openness;
        let mut remaining = scaled_dt.min(0.5);
        while remaining > 0.0 {
            let sub_dt = remaining.min(0.05);
            remaining -= sub_dt;
            let force = (self.target - self.openness) * 170.0;
            self.velocity = (self.velocity + force * sub_dt) * (-22.0 * sub_dt).exp();
            self.openness = (self.openness + self.velocity * sub_dt).clamp(0.0, 1.0);
            if (self.target - self.openness).abs() < 0.001 && self.velocity.abs() < 0.01 {
                self.openness = self.target;
                self.velocity = 0.0;
                break;
            }
        }
        (self.openness - before).abs() > f32::EPSILON || !self.is_animating()
    }
}

#[must_use]
pub fn drawer_rect(desc: &DrawerDesc, openness: f32) -> Rect {
    let openness = openness.clamp(0.0, 1.0);
    let viewport = desc.viewport;
    let size = desc.size.max(0.0);
    match desc.side {
        DrawerSide::Left => {
            let width = size * openness;
            Rect::new(viewport.origin.x, viewport.origin.y, width, viewport.size.y)
        }
        DrawerSide::Right => {
            let width = size * openness;
            Rect::new(
                viewport.max().x - width,
                viewport.origin.y,
                width,
                viewport.size.y,
            )
        }
        DrawerSide::Top => {
            let height = size * openness;
            Rect::new(
                viewport.origin.x,
                viewport.origin.y,
                viewport.size.x,
                height,
            )
        }
        DrawerSide::Bottom => {
            let height = size * openness;
            Rect::new(
                viewport.origin.x,
                viewport.max().y - height,
                viewport.size.x,
                height,
            )
        }
    }
}

#[derive(Clone, Debug)]
pub struct DrawerOutput {
    pub output: WidgetOutput,
    pub scrim: HitRegion,
    pub entry: OverlayEntry,
    pub backdrop: Option<BackdropRequest>,
    pub rect: Rect,
}

#[must_use]
pub fn emit_drawer(
    node: u64,
    desc: &DrawerDesc,
    state: &DrawerState,
    focus_scope: ScopeId,
    _drawer_glyphs: &[GlyphQuad],
    control: ControlState,
) -> DrawerOutput {
    let rect = drawer_rect(desc, state.openness());
    let radius = desc.radius.max(0.0);
    let primitives: Vec<GpuPrimitiveInstance> =
        vec![surface(desc.viewport, 0.0, Token::SCRIM, desc.z)];
    let panel_chrome = SurfaceChrome::overlay(rect, desc.z)
        .with_node(node)
        .with_radius(radius)
        .with_elevation(OverlayElevationTier::Modal)
        .with_override_opt(desc.surface_override);

    let a11y = A11yNode::new(Role::Dialog, "Drawer", rect)
        .with_modal(true)
        .disabled(control.disabled);

    DrawerOutput {
        output: WidgetOutput {
            primitives,
            payloads: Vec::new(),
            hit: Some(HitRegion::new(node, HitLayer::ModalStack, u32::from(desc.z), rect)),
            a11y: Some(a11y),
            focusable: false,
            ..Default::default()
        }
        .with_surface(panel_chrome),
        scrim: HitRegion::new(node ^ (1 << 63), HitLayer::ModalStack, 0, desc.viewport),
        entry: OverlayEntry::modal(node, rect, focus_scope),
        backdrop: BackdropRequest::new(node, desc.viewport, desc.backdrop_blur),
        rect,
    }
}

#[must_use]
pub const fn escape_closes(desc: &DrawerDesc) -> bool {
    desc.dismissible
}

#[cfg(test)]
mod tests {
    use super::*;

    fn viewport() -> Rect {
        Rect::new(0.0, 0.0, 1280.0, 720.0)
    }

    #[test]
    fn an_open_sheet_hugs_its_edge() {
        let left = DrawerDesc::new(viewport(), DrawerSide::Left, 320.0);
        let rect = drawer_rect(&left, 1.0);
        assert_eq!(rect.origin.x, 0.0);
        assert_eq!(rect.size.x, 320.0);
        assert_eq!(rect.size.y, 720.0);

        let right = DrawerDesc::new(viewport(), DrawerSide::Right, 320.0);
        let rect = drawer_rect(&right, 1.0);
        assert_eq!(rect.max().x, 1280.0);
        assert_eq!(rect.size.x, 320.0);

        let bottom = DrawerDesc::new(viewport(), DrawerSide::Bottom, 240.0);
        let rect = drawer_rect(&bottom, 1.0);
        assert_eq!(rect.max().y, 720.0);
        assert_eq!(rect.size.y, 240.0);

        let top = DrawerDesc::new(viewport(), DrawerSide::Top, 240.0);
        let rect = drawer_rect(&top, 1.0);
        assert_eq!(rect.origin.y, 0.0);
        assert_eq!(rect.size.y, 240.0);
    }

    #[test]
    fn a_closed_sheet_has_no_area() {
        let desc = DrawerDesc::new(viewport(), DrawerSide::Right, 320.0);
        let rect = drawer_rect(&desc, 0.0);
        assert_eq!(rect.size.x, 0.0);
        assert_eq!(rect.max().x, 1280.0);
    }

    #[test]
    fn the_slide_is_monotonic_and_settles() {
        let mut state = DrawerState::new(false);
        state.open();
        let mut previous = state.openness();
        for _ in 0..240 {
            state.step_with_policy(1.0 / 60.0, MotionPolicy::normal());
            assert!(state.openness() + 1e-5 >= previous);
            previous = state.openness();
        }
        assert!(state.is_open());
        assert_eq!(state.openness(), 1.0);
    }

    #[test]
    fn closing_returns_the_sheet_to_its_edge() {
        let mut state = DrawerState::new(true);
        state.close();
        for _ in 0..240 {
            state.step_with_policy(1.0 / 60.0, MotionPolicy::normal());
        }
        assert!(state.is_closed());
    }

    #[test]
    fn the_emitter_reports_scrim_card_entry_and_backdrop() {
        let desc = DrawerDesc::new(viewport(), DrawerSide::Right, 320.0);
        let state = DrawerState::new(true);
        let output = emit_drawer(
            5,
            &desc,
            &state,
            ScopeId::from_raw(5),
            &[],
            ControlState::default(),
        );
        assert_eq!(output.scrim.layer, HitLayer::ModalStack);
        assert_eq!(output.output.hit.as_ref().unwrap().layer, HitLayer::ModalStack);
        assert_eq!(output.entry.focus_scope, Some(ScopeId::from_raw(5)));
        assert_eq!(
            output.backdrop.map(|request| request.blur),
            Some(DRAWER_BLUR)
        );
        assert_eq!(
            output.output.a11y.as_ref().map(|node| node.role),
            Some(Role::Dialog)
        );
        assert_eq!(output.rect.size.x, 320.0);
    }

    #[test]
    fn a_permanent_sheet_ignores_escape_and_the_backdrop_can_be_disabled() {
        let desc = DrawerDesc::new(viewport(), DrawerSide::Bottom, 200.0)
            .permanent()
            .with_backdrop(0.0);
        assert!(!escape_closes(&desc));
        assert!(
            emit_drawer(
                5,
                &desc,
                &DrawerState::new(true),
                ScopeId::from_raw(5),
                &[],
                ControlState::default()
            )
            .backdrop
            .is_none()
        );
    }

    #[test]
    fn drawer_overlay_surface_chrome_requests_transient_blur_in_acrylic_and_degrades_cleanly() {
        let desc = DrawerDesc::new(viewport(), DrawerSide::Right, 320.0);
        let state = DrawerState::new(true);
        let emitted = emit_drawer(
            7,
            &desc,
            &state,
            ScopeId::from_raw(7),
            &[],
            ControlState::default(),
        );
        assert_eq!(emitted.output.surfaces.len(), 1);
        assert_eq!(emitted.output.surfaces[0].role, crate::SurfaceRole::Overlay);
        assert_eq!(
            emitted.output.surfaces[0].elevation_shadow,
            OverlayElevationTier::Modal.shadow_radius()
        );
        assert_eq!(OverlayElevationTier::Modal.shadow_radius(), 40.0);

        let mut acrylic = crate::SceneCollector::new(0);
        acrylic.set_surface_context(crate::SurfaceContext::default().with_supports_backdrop(true));
        acrylic.push(7, emitted.output.clone());
        assert_eq!(acrylic.backdrops.len(), 1);
        assert_eq!(
            acrylic.backdrops[0].preset,
            unbound_theme::AcrylicPreset::Transient
        );

        let mut flat = crate::SceneCollector::new(0);
        flat.set_surface_context(crate::SurfaceContext {
            theme: unbound_theme::ThemeKind::Dark,
            style: crate::SurfaceStyle::Flat,
            system_transparency_enabled: true,
            corner: unbound_theme::CornerContext::default(),
            supports_backdrop: true,
            resolved_surfaces: None,
        });
        flat.push(7, emitted.output.clone());
        assert!(flat.backdrops.is_empty());
        assert_eq!(flat.primitives[0].shadow_blur, 0);
        assert_eq!(flat.primitives[0].opacity(), 1.0);

        let locked_desc =
            desc.with_surface_override(SurfaceOverride::Style(crate::SurfaceStyle::Solid));
        let locked = emit_drawer(
            8,
            &locked_desc,
            &state,
            ScopeId::from_raw(8),
            &[],
            ControlState::default(),
        );
        let mut locked_col = crate::SceneCollector::new(0);
        locked_col.set_surface_context(crate::SurfaceContext::default().with_supports_backdrop(true));
        locked_col.push(8, locked.output);
        assert!(locked_col.backdrops.is_empty());
        assert_eq!(locked_col.primitives[0].opacity(), 1.0);
    }

    #[test]
    fn drawer_state_respects_motion_policy_reduced_motion_and_speed_scale() {
        let mut reduced = DrawerState::new(false);
        reduced.open();
        assert!(reduced.is_animating());
        assert!(reduced.step_with_policy(0.0, MotionPolicy::reduced()));
        assert!(reduced.is_open());
        assert!(!reduced.is_animating());
        assert!(!reduced.step_with_policy(1.0 / 60.0, MotionPolicy::reduced()));

        let no_movement = MotionPolicy::normal().with_category(
            MotionCategory::Movement,
            unbound_anim::CategoryMotionPolicy::new(false, 1.0),
        );
        let mut mov_off = DrawerState::new(true);
        mov_off.close();
        assert!(mov_off.step_with_policy(1.0 / 60.0, no_movement));
        assert!(mov_off.is_closed());
        assert!(!mov_off.is_animating());
        assert!(!mov_off.step_with_policy(1.0 / 60.0, no_movement));

        let mut normal = DrawerState::new(false);
        let mut fast = DrawerState::new(false);
        normal.open();
        fast.open();
        let fast_policy = MotionPolicy::new(false, 2.0);
        for _ in 0..4 {
            normal.step_with_policy(1.0 / 60.0, MotionPolicy::normal());
            fast.step_with_policy(1.0 / 60.0, fast_policy);
        }
        assert!(
            fast.openness() > normal.openness() + 0.05,
            "2.0x speed_scale should advance drawer openness faster: fast={} vs normal={}",
            fast.openness(),
            normal.openness()
        );
    }
}
