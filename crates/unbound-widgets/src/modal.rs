
use accesskit::Role;
use unbound_gpu::data::{GpuPayload, GpuPrimitiveInstance, PrimType, SubElement};
use unbound_input::{
    FocusId, FocusManager, FocusTrapLevel, FocusTree, HitLayer, HitRegion, ScopeId,
};
use unbound_math::Rect;
use unbound_theme::Token;

use crate::overlay::{BackdropRequest, OverlayEntry};
use crate::primitive::{instance, surface};
use crate::surface_chrome::{OverlayElevationTier, SurfaceChrome, SurfaceOverride};
use crate::{ControlState, WidgetDesc, WidgetOutput};

pub const MODAL_SHADOW: f32 = OverlayElevationTier::Modal.shadow_radius();
pub const MODAL_RADIUS: f32 = 8.0;
pub const MODAL_BORDER_WIDTH: f32 = 1.0;
pub const MODAL_CLOSE_SIZE: f32 = 24.0;
pub const MODAL_ACTION_WIDTH: f32 = 88.0;
pub const MODAL_ACTION_GAP: f32 = 8.0;
pub const MODAL_FOOTER_PADDING: f32 = 24.0;

pub const MODAL_VIEWPORT_INSET: f32 = 32.0;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ModalSizePreset {
    Sm,
    #[default]
    Md,
    Lg,
    Xl,
    Full,
}

impl ModalSizePreset {
    #[must_use]
    pub const fn preset_width(self) -> Option<f32> {
        match self {
            Self::Sm => Some(420.0),
            Self::Md => Some(560.0),
            Self::Lg => Some(760.0),
            Self::Xl => Some(960.0),
            Self::Full => None,
        }
    }

    #[must_use]
    pub const fn is_adaptive_height(self) -> bool {
        !matches!(self, Self::Full)
    }

    #[must_use]
    pub fn resolve_width(self, viewport: Rect) -> f32 {
        let target_w = match self.preset_width() {
            Some(w) => w,
            None => viewport.width() * 0.92,
        };
        let max_w = (viewport.width() - MODAL_VIEWPORT_INSET).max(200.0);
        target_w.min(max_w).min(viewport.width().max(0.0))
    }

    #[must_use]
    pub fn resolve_max_height(self, viewport: Rect) -> f32 {
        let safe_max_h = (viewport.height() - MODAL_VIEWPORT_INSET)
            .max(160.0)
            .min(viewport.height().max(0.0));
        match self {
            Self::Full => (viewport.height() * 0.90).min(safe_max_h),
            Self::Sm | Self::Md | Self::Lg | Self::Xl => safe_max_h,
        }
    }

    #[must_use]
    pub fn resolve_adaptive_rect(self, viewport: Rect, natural_content_height: f32) -> Rect {
        let w = self.resolve_width(viewport);
        let max_h = self.resolve_max_height(viewport);
        let h = match self {
            Self::Full => max_h,
            Self::Sm | Self::Md | Self::Lg | Self::Xl => {
                let desired = if natural_content_height.is_finite() {
                    natural_content_height.max(120.0)
                } else {
                    max_h
                };
                desired.min(max_h)
            }
        };
        Rect::new(
            viewport.origin.x + (viewport.width() - w) * 0.5,
            viewport.origin.y + (viewport.height() - h) * 0.5,
            w,
            h,
        )
    }

    #[must_use]
    pub fn resolve_centered_rect(self, viewport: Rect) -> Rect {
        let w = self.resolve_width(viewport);
        let h = self.resolve_max_height(viewport);
        Rect::new(
            viewport.origin.x + (viewport.width() - w) * 0.5,
            viewport.origin.y + (viewport.height() - h) * 0.5,
            w,
            h,
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModalDesc {
    pub rect: Rect,
    pub label: String,
    pub radius: f32,
    pub z: u16,
    pub backdrop_blur: f32,
    pub close_button: bool,
    pub title_bar_height: f32,
    pub footer_height: f32,
    pub surface_override: Option<SurfaceOverride>,
    pub style_patch: crate::style_patch::StylePatch,
}

impl ModalDesc {
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            label: String::new(),
            radius: 8.0,
            z: 950,
            backdrop_blur: 0.0,
            close_button: false,
            title_bar_height: 44.0,
            footer_height: 0.0,
            surface_override: None,
            style_patch: crate::style_patch::StylePatch::EMPTY,
        }
    }

    #[must_use]
    pub const fn with_style_patch(mut self, patch: crate::style_patch::StylePatch) -> Self {
        self.style_patch = patch;
        self
    }

    #[must_use]
    pub const fn with_surface_override(mut self, surface_override: SurfaceOverride) -> Self {
        self.surface_override = Some(surface_override);
        self
    }

    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    #[must_use]
    pub fn with_close_button(mut self) -> Self {
        self.close_button = true;
        self
    }

    #[must_use]
    pub fn with_footer(mut self, height: f32) -> Self {
        self.footer_height = height;
        self
    }

    #[must_use]
    pub fn title_bar_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x,
            self.rect.origin.y,
            self.rect.width(),
            self.title_bar_height,
        )
    }

    #[must_use]
    pub fn close_button_rect(&self) -> Option<Rect> {
        self.close_button.then(|| {
            Rect::new(
                self.rect.max().x - 12.0 - MODAL_CLOSE_SIZE,
                self.rect.origin.y + (self.title_bar_height - MODAL_CLOSE_SIZE) * 0.5,
                MODAL_CLOSE_SIZE,
                MODAL_CLOSE_SIZE,
            )
        })
    }

    #[must_use]
    pub fn footer_rect(&self) -> Option<Rect> {
        (self.footer_height > 0.0).then(|| {
            Rect::new(
                self.rect.origin.x,
                self.rect.max().y - self.footer_height,
                self.rect.width(),
                self.footer_height,
            )
        })
    }

    #[must_use]
    pub fn footer_actions(&self, count: usize) -> Vec<Rect> {
        let Some(footer) = self.footer_rect() else {
            return Vec::new();
        };
        if count == 0 {
            return Vec::new();
        }
        let total = count as f32 * MODAL_ACTION_WIDTH + (count - 1) as f32 * MODAL_ACTION_GAP;
        let first_x = footer.max().x - MODAL_FOOTER_PADDING - total;
        let y = footer.origin.y + (footer.height() - 32.0) * 0.5;
        (0..count)
            .map(|index| {
                Rect::new(
                    first_x + index as f32 * (MODAL_ACTION_WIDTH + MODAL_ACTION_GAP),
                    y,
                    MODAL_ACTION_WIDTH,
                    32.0,
                )
            })
            .collect()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModalFocus {
    scopes: Vec<ScopeId>,
}

impl ModalFocus {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn open(&mut self, focus: &mut FocusManager, scope: ScopeId) {
        self.scopes.push(scope);
        focus.push_return_focus_for(scope);
        focus.push_trap(scope, FocusTrapLevel::Modal);
    }

    pub fn close(&mut self, focus: &mut FocusManager, tree: &FocusTree) -> Option<FocusId> {
        let scope = self.scopes.pop()?;
        focus.pop_trap(scope);
        focus.restore_return_focus(tree, scope, false);
        focus.focused()
    }

    #[must_use]
    pub fn scopes(&self) -> &[ScopeId] {
        &self.scopes
    }

    #[must_use]
    pub fn depth(&self) -> usize {
        self.scopes.len()
    }
}

#[derive(Clone, Debug)]
pub struct ModalWidget {
    pub node: u64,
    pub viewport: Rect,
    pub desc: ModalDesc,
    pub focus_scope: ScopeId,
}

impl WidgetDesc for ModalWidget {
    fn rect(&self) -> Rect {
        self.desc.rect
    }

    fn key(&self) -> u64 {
        self.node
    }

    fn emit(&self, state: ControlState, _glyphs: &mut [unbound_text::GlyphQuad]) -> WidgetOutput {
        emit_modal(
            self.node,
            self.viewport,
            &self.desc,
            self.focus_scope,
            state,
        )
        .output
    }
}

#[derive(Clone, Debug)]
pub struct ModalOutput {
    pub output: WidgetOutput,
    pub scrim: HitRegion,
    pub entry: OverlayEntry,
    pub backdrop: Option<BackdropRequest>,
}

#[must_use]
pub fn emit_modal(
    node: u64,
    viewport: Rect,
    desc: &ModalDesc,
    focus_scope: ScopeId,
    state: ControlState,
) -> ModalOutput {
    emit_modal_with_defaults(node, viewport, desc, focus_scope, state, None)
}

#[must_use]
pub fn emit_modal_with_defaults(
    node: u64,
    viewport: Rect,
    desc: &ModalDesc,
    focus_scope: ScopeId,
    state: ControlState,
    style_defaults: Option<&crate::style_patch::WidgetStyleDefaults>,
) -> ModalOutput {
    let patch = crate::style_patch::resolve_patch_with_defaults(
        desc.style_patch,
        style_defaults,
        crate::style_patch::WidgetStyleKind::Dialog,
    );
    let rect = desc.rect;
    let card_z = desc.z.saturating_add(1);
    let content_z = desc.z.saturating_add(2);
    let mut chrome = SurfaceChrome::dialog(rect, card_z)
        .with_node(node)
        .with_radius(patch.radius.unwrap_or(desc.radius))
        .with_elevation(OverlayElevationTier::Modal)
        .with_override_opt(desc.surface_override);
    if let Some(bg) = patch.bg {
        chrome = chrome.with_fill_token(bg);
    }
    if let Some(border) = patch.border {
        chrome = chrome.with_border_token(border);
    }
    if let Some(border_width) = patch.border_width {
        chrome = chrome.with_border_width(border_width);
    }
    let mut primitives: Vec<GpuPrimitiveInstance> =
        vec![surface(viewport, 0.0, Token::SCRIM, desc.z)];
    let mut payloads: Vec<GpuPayload> = Vec::new();

    if let Some(button) = desc.close_button_rect() {
        let inset = 6.0;
        let a = (button.origin.x + inset, button.origin.y + inset);
        let b = (button.max().x - inset, button.max().y - inset);
        let c = (button.max().x - inset, button.origin.y + inset);
        let d = (button.origin.x + inset, button.max().y - inset);
        for (from, to) in [(a, b), (c, d)] {
            let (mut primitive, payload) = close_stroke(from, to, Token::TEXT_SECONDARY, content_z);
            primitive.extra_payload_idx = payloads.len() as u32;
            primitives.push(primitive);
            payloads.push(payload);
        }
    }

    let card_hit = HitRegion::new(node, HitLayer::ModalStack, u32::from(desc.z), rect);
    let scrim = HitRegion::new(node ^ (1 << 63), HitLayer::ModalStack, 0, viewport);
    let modal_label = if desc.label.is_empty() {
        "Dialog".to_owned()
    } else {
        desc.label.clone()
    };
    let a11y = unbound_a11y::A11yNode::new(Role::Dialog, modal_label, rect)
        .with_modal(true)
        .disabled(state.disabled);
    let mut sub_a11y = smallvec::SmallVec::new();
    if let Some(button) = desc.close_button_rect() {
        sub_a11y.push((
            node ^ 0x4D4F_444C_434C,
            unbound_a11y::A11yNode::new(
                Role::Button,
                crate::BuiltinWidgetLabels::current().close,
                button,
            )
                .clickable()
                .disabled(state.disabled),
        ));
    }
    let entry = OverlayEntry::modal(node, rect, focus_scope);
    let backdrop = BackdropRequest::new(node, viewport, desc.backdrop_blur);

    ModalOutput {
        output: WidgetOutput {
            primitives,
            payloads,
            hit: Some(card_hit),
            a11y: Some(a11y),
            sub_a11y,
            focusable: false,
            ..Default::default()
        }
        .with_surface(chrome),
        scrim,
        entry,
        backdrop,
    }
}

fn close_stroke(
    from: (f32, f32),
    to: (f32, f32),
    color: Token,
    z: u16,
) -> (GpuPrimitiveInstance, GpuPayload) {
    let pad = 2.5_f32;
    let origin = Rect::new(
        from.0.min(to.0) - pad,
        from.1.min(to.1) - pad,
        (from.0 - to.0).abs() + pad * 2.0,
        (from.1 - to.1).abs() + pad * 2.0,
    );
    let primitive = instance(
        origin,
        [0.0; 4],
        color,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Curve,
        SubElement::Content,
        z,
    );
    let payload = GpuPayload::curve(
        [from.0 - origin.origin.x, from.1 - origin.origin.y],
        [
            (from.0 + to.0) * 0.5 - origin.origin.x,
            (from.1 + to.1) * 0.5 - origin.origin.y,
        ],
        [to.0 - origin.origin.x, to.1 - origin.origin.y],
        1.5,
    );
    (primitive, payload)
}

#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct DraggableModalState {
    pub offset: unbound_math::Vec2,
    drag_anchor: Option<unbound_math::Vec2>,
}

impl DraggableModalState {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            offset: unbound_math::Vec2::ZERO,
            drag_anchor: None,
        }
    }

    pub fn begin_drag(&mut self, pointer: unbound_math::Vec2) {
        self.drag_anchor = Some(pointer - self.offset);
    }

    pub fn drag_to(
        &mut self,
        pointer: unbound_math::Vec2,
        viewport: Rect,
        modal_size: unbound_math::Vec2,
    ) -> Rect {
        if let Some(anchor) = self.drag_anchor {
            self.offset = pointer - anchor;
        }
        let base_x = viewport.center().x - modal_size.x * 0.5 + self.offset.x;
        let base_y = viewport.center().y - modal_size.y * 0.5 + self.offset.y;
        let clamped_x = base_x.clamp(
            viewport.origin.x,
            (viewport.max().x - modal_size.x).max(viewport.origin.x),
        );
        let clamped_y = base_y.clamp(
            viewport.origin.y,
            (viewport.max().y - modal_size.y).max(viewport.origin.y),
        );
        Rect::new(clamped_x, clamped_y, modal_size.x, modal_size.y)
    }

    pub fn end_drag(&mut self) {
        self.drag_anchor = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn viewport() -> Rect {
        Rect::new(0.0, 0.0, 1280.0, 720.0)
    }

    #[test]
    fn a_modal_paints_a_scrim_card_and_border() {
        let desc = ModalDesc::new(Rect::new(340.0, 160.0, 600.0, 400.0)).with_label("Settings");
        let output = emit_modal(
            5,
            viewport(),
            &desc,
            ScopeId::from_raw(5),
            ControlState::default(),
        );
        assert_eq!(output.output.primitives.len(), 1);
        assert_eq!(output.output.surfaces.len(), 1);
        assert_eq!(output.output.surfaces[0].role, crate::SurfaceRole::Dialog);
        assert_eq!(
            output.output.surfaces[0].elevation_shadow,
            OverlayElevationTier::Modal.shadow_radius()
        );
        assert_eq!(output.scrim.bounds, viewport());
        assert_eq!(output.scrim.layer, HitLayer::ModalStack);
        assert_eq!(output.output.hit.as_ref().unwrap().layer, HitLayer::ModalStack);
        assert_eq!(output.entry.focus_scope, Some(ScopeId::from_raw(5)));
        assert_eq!(
            output.output.a11y.as_ref().map(|node| node.role),
            Some(Role::Dialog)
        );
        let mut collector = crate::SceneCollector::new(0);
        collector.push(5, output.output);
        assert_eq!(collector.primitives.len(), 2);
        assert!(
            collector.backdrops.is_empty(),
            "Modal uses SurfaceChrome::dialog (0-blur opaque solid)"
        );
    }

    #[test]
    fn a_blur_request_is_only_emitted_when_asked_for() {
        let desc = ModalDesc::new(Rect::new(0.0, 0.0, 100.0, 100.0));
        assert!(
            emit_modal(
                1,
                viewport(),
                &desc,
                ScopeId::from_raw(1),
                ControlState::default(),
            )
            .backdrop
            .is_none()
        );
        let blurred = ModalDesc {
            backdrop_blur: 12.0,
            ..desc
        };
        let output = emit_modal(
            1,
            viewport(),
            &blurred,
            ScopeId::from_raw(1),
            ControlState::default(),
        );
        assert_eq!(output.backdrop.map(|request| request.blur), Some(12.0));
    }

    #[test]
    fn modal_exposes_dialog_role_and_modal_flag() {
        let desc = ModalDesc::new(Rect::new(100.0, 100.0, 400.0, 240.0));
        let out = emit_modal(
            1,
            viewport(),
            &desc,
            ScopeId::from_raw(1),
            ControlState::default(),
        );
        let a11y = out.output.a11y.expect("modal a11y");
        assert_eq!(a11y.role, Role::Dialog);
        assert!(a11y.modal);
        assert!(!a11y.label.is_empty());
    }
}
