
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_input::{CursorKind, HitRegion};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs, outlined, surface};
use crate::surface_chrome::{OverlayElevationTier, SurfaceChrome};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

const POPCONFIRM_RADIUS: f32 = 8.0;
const POPCONFIRM_BUTTON_RADIUS: f32 = 4.0;
const POPCONFIRM_BUTTON_HEIGHT: f32 = 32.0;
const POPCONFIRM_BUTTON_GAP: f32 = 8.0;

#[derive(Clone, Debug, PartialEq)]
pub struct PopconfirmDesc {
    pub rect: Rect,
    pub title: String,
    pub confirm_label: String,
    pub cancel_label: String,
    pub z: u16,
}

impl PopconfirmDesc {
    #[must_use]
    pub fn new(rect: Rect, title: impl Into<String>) -> Self {
        Self {
            rect,
            title: title.into(),
            confirm_label: "Confirm".to_owned(),
            cancel_label: "Cancel".to_owned(),
            z: 800,
        }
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
}

#[must_use]
pub const fn popconfirm_cancel_node(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x101
}

#[must_use]
pub const fn popconfirm_confirm_node(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x102
}

#[must_use]
pub fn emit_popconfirm(
    node: u64,
    desc: &PopconfirmDesc,
    state: ControlState,
    label_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(4 + label_glyphs.len());
    let mut payloads = Vec::with_capacity(label_glyphs.len());

    let hovered = state.phase == PointerPhase::Hovered;
    let mut chrome = SurfaceChrome::overlay(desc.rect, desc.z)
        .with_node(node)
        .with_radius(POPCONFIRM_RADIUS)
        .with_elevation(OverlayElevationTier::Flyout)
        .with_border_width(1.0);
    if state.disabled {
        chrome = chrome.with_opacity(crate::WINUI_DISABLED_OPACITY);
    }

    let mut hover_layer = surface(desc.rect, POPCONFIRM_RADIUS, Token::HOVER, desc.z);
    if !hovered {
        hover_layer.z_and_opacity =
            GpuPrimitiveInstance::pack_z_opacity(hover_layer.depth_u16(), 0.0);
    }
    primitives.push(hover_layer);

    let btn_w = 56.0_f32.min((desc.rect.width() - 24.0) * 0.45);
    let btn_h = POPCONFIRM_BUTTON_HEIGHT.min(desc.rect.height() * 0.4);
    let btn_y = desc.rect.max().y - btn_h - 8.0;
    let confirm_r = Rect::new(desc.rect.max().x - btn_w - 8.0, btn_y, btn_w, btn_h);
    let cancel_r = Rect::new(
        confirm_r.origin.x - btn_w - POPCONFIRM_BUTTON_GAP,
        btn_y,
        btn_w,
        btn_h,
    );

    primitives.push(outlined(
        cancel_r,
        POPCONFIRM_BUTTON_RADIUS,
        Token::CONTROL_FILL,
        Token::CONTROL_STROKE,
        1.0,
        0.0,
        desc.z + 1,
    ));
    primitives.push(outlined(
        confirm_r,
        POPCONFIRM_BUTTON_RADIUS,
        Token::ERROR,
        Token::ERROR,
        1.0,
        0.0,
        desc.z + 1,
    ));

    let focus_visual = (state.focus_visible)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, POPCONFIRM_RADIUS));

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
    let a11y = A11yNode::new(Role::Dialog, desc.title.clone(), desc.rect).disabled(state.disabled);

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !state.disabled,
        focus_visual,
        ..Default::default()
    }
    .with_surface(chrome);

    if !state.disabled {
        let cancel_key = popconfirm_cancel_node(node);
        out.with_sub_control(
            cancel_key,
            HitRegion::new(cancel_key, CONTROL_LAYER, u32::from(desc.z) + 1, cancel_r)
                .with_cursor(CursorKind::Pointer),
            A11yNode::new(Role::Button, desc.cancel_label.clone(), cancel_r).clickable(),
            true,
        );
        let confirm_key = popconfirm_confirm_node(node);
        out.with_sub_control(
            confirm_key,
            HitRegion::new(confirm_key, CONTROL_LAYER, u32::from(desc.z) + 1, confirm_r)
                .with_cursor(CursorKind::Pointer),
            A11yNode::new(Role::Button, desc.confirm_label.clone(), confirm_r).clickable(),
            true,
        );
    }

    out
}
