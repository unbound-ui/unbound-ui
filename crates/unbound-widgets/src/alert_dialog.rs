
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::{GpuClipNode, GpuPrimitiveInstance, PrimType, SubElement};
use unbound_input::{CursorKind, HitLayer, HitRegion, ScopeId};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::modal::{MODAL_ACTION_GAP, MODAL_ACTION_WIDTH};
use crate::overlay::{BackdropRequest, OverlayEntry};
use crate::primitive::{instance, surface};
use crate::surface_chrome::{OverlayElevationTier, SurfaceChrome, SurfaceOverride, SurfaceStyle};
use crate::{ControlState, WidgetOutput};

pub const DIALOG_PADDING: f32 = 24.0;
pub const DIALOG_FOOTER: f32 = 56.0;
pub const DIALOG_BUTTON_HEIGHT: f32 = 32.0;
pub const DIALOG_ICON: f32 = 22.0;
pub const DIALOG_RADIUS: f32 = 8.0;
pub const DIALOG_SHADOW: f32 = OverlayElevationTier::Modal.shadow_radius();
pub const DIALOG_BORDER_WIDTH: f32 = 1.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ConfirmTone {
    #[default]
    Primary,
    Destructive,
}

impl ConfirmTone {
    #[must_use]
    pub fn fill(self) -> Token {
        match self {
            Self::Primary => Token::PRIMARY,
            Self::Destructive => Token::ERROR,
        }
    }

    #[must_use]
    pub fn accent(self) -> Token {
        match self {
            Self::Primary => Token::PRIMARY,
            Self::Destructive => Token::ERROR,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AlertFocus {
    Cancel,
    #[default]
    Confirm,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlertDialogKey {
    Escape,
    Enter,
    Tab,
    ShiftTab,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlertDialogOutcome {
    Ignored,
    Cancelled,
    Confirmed,
    FocusChanged(AlertFocus),
}

#[derive(Clone, Debug, PartialEq)]
pub struct AlertDialogDesc {
    pub rect: Rect,
    pub title: String,
    pub message: String,
    pub cancel_label: String,
    pub confirm_label: String,
    pub tone: ConfirmTone,
    pub radius: f32,
    pub backdrop_blur: f32,
    pub z: u16,
    pub surface_override: Option<SurfaceOverride>,
    pub style_patch: crate::style_patch::StylePatch,
}

impl AlertDialogDesc {
    #[must_use]
    pub fn new(rect: Rect, title: impl Into<String>) -> Self {
        Self {
            rect,
            title: title.into(),
            message: String::new(),
            cancel_label: "Cancel".to_owned(),
            confirm_label: "Confirm".to_owned(),
            tone: ConfirmTone::Primary,
            radius: DIALOG_RADIUS,
            backdrop_blur: 8.0,
            z: 960,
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
    pub fn with_message(mut self, message: impl Into<String>) -> Self {
        self.message = message.into();
        self
    }

    #[must_use]
    pub fn with_actions(mut self, cancel: impl Into<String>, confirm: impl Into<String>) -> Self {
        self.cancel_label = cancel.into();
        self.confirm_label = confirm.into();
        self
    }

    #[must_use]
    pub fn with_locale(self, locale: crate::Locale) -> Self {
        let labels = crate::BuiltinWidgetLabels::for_locale(locale);
        self.with_actions(labels.cancel, labels.confirm)
    }

    #[must_use]
    pub fn has_custom_actions(&self) -> bool {
        self.cancel_label != "Cancel" || self.confirm_label != "Confirm"
    }

    #[must_use]
    pub fn destructive(mut self) -> Self {
        self.tone = ConfirmTone::Destructive;
        self
    }

    #[must_use]
    pub fn initial_focus(&self) -> AlertFocus {
        match self.tone {
            ConfirmTone::Destructive => AlertFocus::Cancel,
            ConfirmTone::Primary => AlertFocus::Confirm,
        }
    }

    #[must_use]
    pub fn initial_focus_index(&self) -> usize {
        match self.initial_focus() {
            AlertFocus::Cancel => 0,
            AlertFocus::Confirm => 1,
        }
    }

    #[must_use]
    pub fn layout(&self) -> AlertDialogLayout {
        let pad = DIALOG_PADDING;
        let icon = Rect::new(
            self.rect.origin.x + pad,
            self.rect.origin.y + pad,
            DIALOG_ICON,
            DIALOG_ICON,
        );
        let title_x = icon.max().x + 12.0;
        let title = Rect::new(
            title_x,
            self.rect.origin.y + pad,
            (self.rect.max().x - pad - title_x).max(0.0),
            DIALOG_ICON,
        );
        let message = Rect::new(
            self.rect.origin.x + pad,
            icon.max().y + 14.0,
            (self.rect.size.x - pad * 2.0).max(0.0),
            (self.rect.max().y - DIALOG_FOOTER - icon.max().y - 14.0 - pad).max(0.0),
        );
        let footer = Rect::new(
            self.rect.origin.x,
            self.rect.max().y - DIALOG_FOOTER,
            self.rect.size.x,
            DIALOG_FOOTER,
        );
        let confirm = Rect::new(
            footer.max().x - pad - MODAL_ACTION_WIDTH,
            footer.origin.y + (DIALOG_FOOTER - DIALOG_BUTTON_HEIGHT) * 0.5,
            MODAL_ACTION_WIDTH,
            DIALOG_BUTTON_HEIGHT,
        );
        let cancel = Rect::new(
            confirm.origin.x - MODAL_ACTION_GAP - MODAL_ACTION_WIDTH,
            confirm.origin.y,
            MODAL_ACTION_WIDTH,
            DIALOG_BUTTON_HEIGHT,
        );
        AlertDialogLayout {
            icon,
            title,
            message,
            footer,
            cancel,
            confirm,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AlertDialogLayout {
    pub icon: Rect,
    pub title: Rect,
    pub message: Rect,
    pub footer: Rect,
    pub cancel: Rect,
    pub confirm: Rect,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AlertDialogState {
    focus: AlertFocus,
}

impl AlertDialogState {
    #[must_use]
    pub fn new(desc: &AlertDialogDesc) -> Self {
        Self {
            focus: desc.initial_focus(),
        }
    }

    #[must_use]
    pub fn focus(&self) -> AlertFocus {
        self.focus
    }

    pub fn set_focus(&mut self, focus: AlertFocus) {
        self.focus = focus;
    }

    #[deprecated(
        note = "Unconditional Enter confirmation is unsafe; defer Enter to runtime DefaultActionPolicy."
    )]
    pub fn handle_key(&mut self, key: AlertDialogKey) -> AlertDialogOutcome {
        match key {
            AlertDialogKey::Escape => AlertDialogOutcome::Cancelled,
            AlertDialogKey::Enter => AlertDialogOutcome::Ignored,
            AlertDialogKey::Tab | AlertDialogKey::ShiftTab => {
                self.focus = match self.focus {
                    AlertFocus::Cancel => AlertFocus::Confirm,
                    AlertFocus::Confirm => AlertFocus::Cancel,
                };
                AlertDialogOutcome::FocusChanged(self.focus)
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct AlertDialogOutput {
    pub output: WidgetOutput,
    pub scrim: HitRegion,
    pub actions: [HitRegion; 2],
    pub entry: OverlayEntry,
    pub backdrop: Option<BackdropRequest>,
    pub layout: AlertDialogLayout,
}

#[must_use]
pub const fn alert_cancel_node(node: u64) -> u64 {
    node ^ (1 << 62)
}

#[must_use]
pub const fn alert_confirm_node(node: u64) -> u64 {
    node ^ (1 << 61)
}

#[must_use]
pub fn emit_alert_dialog(
    node: u64,
    viewport: Rect,
    desc: &AlertDialogDesc,
    glyphs: &[GlyphQuad],
    control: ControlState,
) -> AlertDialogOutput {
    emit_alert_dialog_with_defaults(node, viewport, desc, glyphs, control, None)
}

#[must_use]
pub fn emit_alert_dialog_with_defaults(
    node: u64,
    viewport: Rect,
    desc: &AlertDialogDesc,
    glyphs: &[GlyphQuad],
    control: ControlState,
    style_defaults: Option<&crate::style_patch::WidgetStyleDefaults>,
) -> AlertDialogOutput {
    let patch = crate::style_patch::resolve_patch_with_defaults(
        desc.style_patch,
        style_defaults,
        crate::style_patch::WidgetStyleKind::Dialog,
    );
    let layout = desc.layout();
    let accent = patch.accent.unwrap_or_else(|| desc.tone.accent());
    let mut primitives: Vec<GpuPrimitiveInstance> = vec![
        surface(viewport, 0.0, Token::SCRIM, desc.z),
        surface(layout.icon, layout.icon.size.x * 0.5, accent, desc.z + 2),
        surface(
            Rect::new(
                layout.icon.origin.x + layout.icon.size.x * 0.5 - 1.0,
                layout.icon.origin.y + 5.0,
                2.0,
                8.0,
            ),
            1.0,
            Token::ON_PRIMARY,
            desc.z + 3,
        ),
        surface(
            Rect::new(
                layout.icon.origin.x + layout.icon.size.x * 0.5 - 1.0,
                layout.icon.max().y - 7.0,
                2.0,
                2.0,
            ),
            1.0,
            Token::ON_PRIMARY,
            desc.z + 3,
        ),
        surface(
            Rect::new(
                layout.footer.origin.x,
                layout.footer.origin.y,
                layout.footer.size.x,
                1.0,
            ),
            0.0,
            Token::DIVIDER,
            desc.z + 2,
        ),
        instance(
            layout.cancel,
            [4.0; 4],
            Token::SURFACE_RAISED,
            Token::OUTLINE,
            1.0,
            0.0,
            PrimType::RoundedRect,
            SubElement::Background,
            desc.z + 2,
        ),
        surface(layout.confirm, 4.0, desc.tone.fill(), desc.z + 2),
    ];
    let clip_left = (desc.rect.origin.x + 4.0).min(desc.rect.max().x);
    let clip_right = (desc.rect.max().x - 4.0).max(clip_left);
    let clip_top = (desc.rect.origin.y + 4.0).min(desc.rect.max().y);
    let clip_bottom = (desc.rect.max().y - 4.0).max(clip_top);
    let dialog_clip_idx: u32 = 0;
    let clips = vec![GpuClipNode::from_aabb([
        clip_left,
        clip_top,
        clip_right,
        clip_bottom,
    ])];

    let mut payloads = Vec::with_capacity(glyphs.len());
    let glyph_start = primitives.len();
    crate::primitive::glyphs(
        glyphs,
        Token::TEXT_PRIMARY,
        desc.z + 3,
        &mut primitives,
        &mut payloads,
    );
    if let Some(slice) = primitives.get_mut(glyph_start..) {
        for prim in slice {
            prim.clip_idx = dialog_clip_idx;
        }
    }

    let dialog_label = if desc.title.is_empty() {
        "Alert".to_owned()
    } else {
        desc.title.clone()
    };
    let a11y = A11yNode::new(Role::AlertDialog, dialog_label, desc.rect)
        .with_description(desc.message.clone())
        .with_modal(true)
        .disabled(control.disabled);

    let card_hit = HitRegion::new(node, HitLayer::ModalStack, u32::from(desc.z), desc.rect);
    let scrim = HitRegion::new(node ^ (1 << 63), HitLayer::ModalStack, 0, viewport);
    let cancel_key = alert_cancel_node(node);
    let confirm_key = alert_confirm_node(node);
    let actions = [
        HitRegion::new(
            cancel_key,
            HitLayer::ModalStack,
            u32::from(desc.z) + 1,
            layout.cancel,
        )
        .with_cursor(CursorKind::Pointer),
        HitRegion::new(
            confirm_key,
            HitLayer::ModalStack,
            u32::from(desc.z) + 1,
            layout.confirm,
        )
        .with_cursor(CursorKind::Pointer),
    ];

    let mut raw_output = WidgetOutput {
        primitives,
        payloads,
        clips,
        hit: Some(card_hit),
        a11y: Some(a11y),
        focusable: false,
        ..Default::default()
    };
    if !control.disabled {
        raw_output.with_sub_control(
            cancel_key,
            actions[0].clone(),
            A11yNode::new(Role::Button, desc.cancel_label.clone(), layout.cancel).clickable(),
            false,
        );
        raw_output.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(cancel_key))
                .with_activation(unbound_input::ActivationPolicy::Button),
        );
        raw_output.with_sub_control(
            confirm_key,
            actions[1].clone(),
            A11yNode::new(Role::Button, desc.confirm_label.clone(), layout.confirm).clickable(),
            false,
        );
        raw_output.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(confirm_key))
                .with_activation(unbound_input::ActivationPolicy::Button),
        );
    }
    let effective_override = desc.surface_override.or_else(|| {
        (desc.backdrop_blur <= 0.0).then_some(SurfaceOverride::Style(SurfaceStyle::Solid))
    });
    let mut chrome = SurfaceChrome::dialog(desc.rect, 1)
        .with_node(node)
        .with_radius(patch.radius.unwrap_or(desc.radius))
        .with_elevation(OverlayElevationTier::Modal)
        .with_override_opt(effective_override);
    if let Some(bg) = patch.bg {
        chrome = chrome.with_fill_token(bg);
    }
    if let Some(border) = patch.border {
        chrome = chrome.with_border_token(border);
    }
    if let Some(border_width) = patch.border_width {
        chrome = chrome.with_border_width(border_width);
    }
    let overlay = crate::OverlaySurface::from_widget_output(
        node,
        crate::overlay::OverlayKind::Modal,
        viewport,
        raw_output,
    )
    .with_clip_to_bounds(false)
    .with_surface_chrome(chrome);
    let mut output = WidgetOutput::default();
    output.overlays.push(overlay);

    AlertDialogOutput {
        output,
        scrim,
        actions,
        entry: OverlayEntry::modal(node, desc.rect, ScopeId::from_raw(node)),
        backdrop: None,
        layout,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_gpu::data::CLIP_NONE;

    fn desc() -> AlertDialogDesc {
        AlertDialogDesc::new(Rect::new(340.0, 300.0, 420.0, 200.0), "Delete workspace?")
            .with_message("This cannot be undone.")
    }

    #[test]
    fn a_destructive_dialog_opens_on_cancel() {
        let desc = desc().destructive();
        assert_eq!(desc.initial_focus(), AlertFocus::Cancel);
        assert_eq!(desc.initial_focus_index(), 0);
        assert_eq!(AlertDialogState::new(&desc).focus(), AlertFocus::Cancel);
    }

    #[test]
    fn a_neutral_dialog_opens_on_confirm() {
        let desc = desc();
        assert_eq!(desc.initial_focus(), AlertFocus::Confirm);
        assert_eq!(desc.initial_focus_index(), 1);
    }

    #[test]
    #[expect(deprecated)]
    fn enter_is_ignored_for_runtime_default_action_policy_and_escape_cancels() {
        let mut state = AlertDialogState::new(&desc());
        assert_eq!(
            state.handle_key(AlertDialogKey::Escape),
            AlertDialogOutcome::Cancelled
        );
        assert_eq!(
            state.handle_key(AlertDialogKey::Enter),
            AlertDialogOutcome::Ignored
        );
    }

    #[test]
    #[expect(deprecated)]
    fn tab_moves_between_the_two_actions() {
        let mut state = AlertDialogState::new(&desc());
        assert_eq!(
            state.handle_key(AlertDialogKey::Tab),
            AlertDialogOutcome::FocusChanged(AlertFocus::Cancel)
        );
        assert_eq!(
            state.handle_key(AlertDialogKey::Tab),
            AlertDialogOutcome::FocusChanged(AlertFocus::Confirm)
        );
        assert_eq!(
            state.handle_key(AlertDialogKey::ShiftTab),
            AlertDialogOutcome::FocusChanged(AlertFocus::Cancel)
        );
    }

    #[test]
    fn the_actions_sit_right_aligned_inside_the_footer() {
        let layout = desc().layout();
        assert!(desc().rect.contains_rect(&layout.cancel));
        assert!(desc().rect.contains_rect(&layout.confirm));
        assert_eq!(layout.confirm.max().x, desc().rect.max().x - DIALOG_PADDING);
        assert_eq!(layout.confirm.origin.y, layout.cancel.origin.y);
        assert!(layout.cancel.max().x < layout.confirm.origin.x);
        assert_eq!(layout.footer.size.x, desc().rect.size.x);
    }

    #[test]
    fn the_emitter_paints_a_scrim_card_and_two_buttons() {
        let output = emit_alert_dialog(
            7,
            Rect::new(0.0, 0.0, 1280.0, 720.0),
            &desc(),
            &[],
            ControlState::default(),
        );
        assert_eq!(output.scrim.layer, HitLayer::ModalStack);
        assert_eq!(output.output.overlays.len(), 1);
        let ov = &output.output.overlays[0];
        assert_eq!(ov.hits[0].layer, HitLayer::ModalStack);
        assert_eq!(output.actions.len(), 2);
        let a11y = &ov.a11y[0].1;
        assert_eq!(a11y.role, Role::AlertDialog);
        assert_eq!(a11y.label, "Delete workspace?");
        assert!(!ov.primitives.is_empty());
    }

    #[test]
    fn a_destructive_confirm_paints_the_error_fill() {
        let output = emit_alert_dialog(
            7,
            Rect::new(0.0, 0.0, 1280.0, 720.0),
            &desc().destructive(),
            &[],
            ControlState::default(),
        );
        let confirm = output.layout.confirm;
        let primitive = output.output.overlays[0]
            .primitives
            .iter()
            .find(|primitive| {
                primitive.local_pos == [confirm.origin.x, confirm.origin.y]
                    && primitive.size == [confirm.size.x, confirm.size.y]
            })
            .expect("confirm surface");
        assert_eq!(primitive.fill_token_or_uv, u32::from(Token::ERROR.raw()));
    }

    #[test]
    fn alert_dialog_uses_dialog_solid_chrome_with_modal_elevation_and_zero_backdrop() {
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let output = emit_alert_dialog(7, viewport, &desc(), &[], ControlState::default());
        let chrome = output.output.overlays[0]
            .surface_chrome
            .expect("AlertDialog must attach SurfaceChrome::dialog");
        assert_eq!(chrome.role, crate::SurfaceRole::Dialog);
        assert_eq!(
            chrome.elevation_shadow,
            OverlayElevationTier::Modal.shadow_radius()
        );
        let mut collector = crate::SceneCollector::new(0);
        collector.push(7, output.output);
        assert!(
            collector.backdrops.is_empty(),
            "AlertDialog uses SurfaceChrome::dialog (0-blur opaque solid)"
        );

        let sharp = AlertDialogDesc {
            backdrop_blur: 0.0,
            ..desc()
        };
        let output = emit_alert_dialog(7, viewport, &sharp, &[], ControlState::default());
        let mut solid_collector = crate::SceneCollector::new(0);
        solid_collector.push(7, output.output);
        assert!(solid_collector.backdrops.is_empty());
    }

    #[test]
    fn alert_dialog_binds_hardware_clip_for_glyphs() {
        let dialog = desc();
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let glyph = GlyphQuad {
            rect: Rect::new(dialog.rect.origin.x + 28.0, dialog.rect.origin.y + 28.0, 12.0, 12.0),
            uv: [0.0; 4],
            layer: 0,
            color: false,
            msdf: false,
            phase: 0,
        };
        let result = emit_alert_dialog(9, viewport, &dialog, &[glyph], ControlState::default());
        let ov = &result.output.overlays[0];
        assert!(!ov.clips.is_empty());
        let [l, t, r, b] = ov.clips[0].aabb_clip;
        assert!(l >= dialog.rect.origin.x);
        assert!(t >= dialog.rect.origin.y);
        assert!(r <= dialog.rect.max().x);
        assert!(b <= dialog.rect.max().y);
        let glyph_prims: Vec<_> = ov
            .primitives
            .iter()
            .filter(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor))
            .collect();
        assert_eq!(glyph_prims.len(), 1);
        assert_ne!(glyph_prims[0].clip_idx, CLIP_NONE);
        assert!((glyph_prims[0].clip_idx as usize) < ov.clips.len());
    }
}
