
use accesskit::{Live, Role};
use unbound_a11y::A11yNode;
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};
use unbound_input::{CursorKind, HitLayer, HitRegion, Shape};
use unbound_math::{Rect, RectAnchor, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::{CANONICAL_SCALE_STEPS, Token};

use unbound_anim::{EnterDelayToken, IconMotionOverride};
use crate::icon_renderer::IconDrawCommand;
use crate::shell::icon_motion_action;
use crate::overlay::{ACRYLIC_OVERLAY_RADIUS, AcrylicPreset, OverlayEntry, OverlayStack};
use crate::primitive::{glyphs as emit_glyphs, surface};
use crate::surface_chrome::{OverlayElevationTier, SurfaceChrome, SurfaceOverride, SurfaceStyle};
use crate::{ControlState, OverlaySurface, PointerPhase, WidgetOutput};

pub const SCALE_OSD_DEFAULT_TIMEOUT_MS: u32 = 1600;

pub const SCALE_OSD_HOVER_LEAVE_TIMEOUT_MS: u32 = 800;

pub const SCALE_OSD_WIDTH: f32 = 216.0;

pub const SCALE_OSD_HEIGHT: f32 = 52.0;

pub const SCALE_OSD_MARGIN: f32 = 16.0;

pub const SCALE_OSD_BUTTON_DIAMETER: f32 = 36.0;

pub const SCALE_OSD_PADDING: f32 = 8.0;

pub const SCALE_OSD_INNER_GAP: f32 = 4.0;

pub const SCALE_OSD_FONT_SIZE: f32 = 20.0;

pub const SCALE_OSD_ICON_SIZE: f32 = 16.0;

pub const SCALE_OSD_BORDER_WIDTH: f32 = 1.0;

pub const SCALE_OSD_SHADOW_BLUR: f32 = OverlayElevationTier::Island.shadow_radius();

pub const SCALE_OSD_OUTER_CORNER_RADIUS: f32 = ACRYLIC_OVERLAY_RADIUS;

pub const SCALE_OSD_BUTTON_CORNER_RADIUS: f32 = 4.0;

pub const SCALE_OSD_RESET_CORNER_RADIUS: f32 = 4.0;

#[must_use]
pub const fn scale_osd_zoom_out_node(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xA101
}

#[must_use]
pub const fn scale_osd_reset_node(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xA102
}

#[must_use]
pub const fn scale_osd_zoom_in_node(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xA103
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScaleOsdState {
    scale: f32,
    steps: Vec<f32>,
    visible: bool,
    remaining_ms: u32,
    timeout_ms: u32,
    hover_leave_timeout_ms: u32,
    hovered: bool,
    window_focused: bool,
}

impl Default for ScaleOsdState {
    fn default() -> Self {
        Self::new()
    }
}

impl ScaleOsdState {
    #[must_use]
    pub fn new() -> Self {
        Self {
            scale: 1.0,
            steps: CANONICAL_SCALE_STEPS.to_vec(),
            visible: false,
            remaining_ms: 0,
            timeout_ms: SCALE_OSD_DEFAULT_TIMEOUT_MS,
            hover_leave_timeout_ms: SCALE_OSD_HOVER_LEAVE_TIMEOUT_MS,
            hovered: false,
            window_focused: true,
        }
    }

    #[must_use]
    pub fn with_steps(mut self, steps: Vec<f32>) -> Self {
        let mut clean: Vec<f32> = steps
            .into_iter()
            .filter(|v| v.is_finite() && *v > 0.0)
            .collect();
        clean.sort_by(|a, b| a.total_cmp(b));
        clean.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
        if !clean.is_empty() {
            self.steps = clean;
            self.scale = self.snap_to_step(self.scale);
        }
        self
    }

    #[must_use]
    pub fn with_timeout_ms(mut self, timeout_ms: u32) -> Self {
        self.timeout_ms = timeout_ms.max(100);
        self
    }

    #[must_use]
    pub fn with_hover_leave_timeout_ms(mut self, timeout_ms: u32) -> Self {
        self.hover_leave_timeout_ms = timeout_ms.max(100);
        self
    }

    #[must_use]
    pub const fn scale(&self) -> f32 {
        self.scale
    }

    #[must_use]
    pub fn percentage(&self) -> u32 {
        (self.scale * 100.0).round().max(1.0) as u32
    }

    #[must_use]
    pub fn formatted_percentage(&self) -> String {
        format!("{}%", self.percentage())
    }

    #[must_use]
    pub fn steps(&self) -> &[f32] {
        &self.steps
    }

    #[must_use]
    pub const fn is_visible(&self) -> bool {
        self.visible
    }

    #[must_use]
    pub const fn is_hovered(&self) -> bool {
        self.hovered
    }

    #[must_use]
    pub const fn is_window_focused(&self) -> bool {
        self.window_focused
    }

    #[must_use]
    pub const fn remaining_ms(&self) -> u32 {
        self.remaining_ms
    }

    #[must_use]
    pub const fn timeout_ms(&self) -> u32 {
        self.timeout_ms
    }

    #[must_use]
    pub const fn hover_leave_timeout_ms(&self) -> u32 {
        self.hover_leave_timeout_ms
    }

    #[must_use]
    pub fn can_zoom_in(&self) -> bool {
        self.current_step_index() + 1 < self.steps.len()
    }

    #[must_use]
    pub fn can_zoom_out(&self) -> bool {
        self.current_step_index() > 0
    }

    #[must_use]
    pub fn is_at_min_scale(&self) -> bool {
        !self.can_zoom_out()
    }

    #[must_use]
    pub fn is_at_max_scale(&self) -> bool {
        !self.can_zoom_in()
    }

    #[must_use]
    pub fn can_reset(&self) -> bool {
        (self.scale - 1.0).abs() > 1e-4
    }

    #[must_use]
    pub fn is_default_scale(&self) -> bool {
        !self.can_reset()
    }

    pub fn zoom_in(&mut self) -> bool {
        let idx = self.current_step_index();
        let next_idx = (idx + 1).min(self.steps.len().saturating_sub(1));
        let next = self.steps[next_idx];
        let changed = (next - self.scale).abs() > 1e-4;
        self.scale = next;
        self.show();
        changed
    }

    pub fn zoom_out(&mut self) -> bool {
        let idx = self.current_step_index();
        let prev_idx = idx.saturating_sub(1);
        let prev = self.steps[prev_idx];
        let changed = (prev - self.scale).abs() > 1e-4;
        self.scale = prev;
        self.show();
        changed
    }

    pub fn reset(&mut self) -> bool {
        self.set_scale(1.0)
    }

    pub fn set_scale(&mut self, target: f32) -> bool {
        if !target.is_finite() || target <= 0.0 {
            return false;
        }
        let snapped = self.snap_to_step(target);
        let changed = (snapped - self.scale).abs() > 1e-4;
        self.scale = snapped;
        self.show();
        changed
    }

    pub fn set_scale_silent(&mut self, target: f32) -> bool {
        if !target.is_finite() || target <= 0.0 {
            return false;
        }
        let snapped = self.snap_to_step(target);
        let changed = (snapped - self.scale).abs() > 1e-4;
        self.scale = snapped;
        changed
    }

    pub fn handle_wheel(&mut self, delta_y: f32, ctrl: bool) -> bool {
        if !ctrl || delta_y.abs() < f32::EPSILON {
            return false;
        }
        if delta_y > 0.0 {
            self.zoom_in()
        } else {
            self.zoom_out()
        }
    }

    pub fn set_hovered(&mut self, hovered: bool) {
        let was_hovered = self.hovered;
        self.hovered = hovered;
        if was_hovered && !hovered && self.visible {
            self.remaining_ms = self.hover_leave_timeout_ms;
        }
    }

    pub fn on_window_blur(&mut self) {
        self.window_focused = false;
        self.hovered = false;
        if self.visible && self.remaining_ms == 0 {
            self.remaining_ms = self.hover_leave_timeout_ms.min(self.timeout_ms);
        }
    }

    pub fn on_window_focus(&mut self) {
        self.window_focused = true;
    }

    pub fn tick(&mut self, dt_ms: u32) -> bool {
        if !self.visible {
            return false;
        }
        if self.hovered && self.window_focused {
            return false;
        }
        self.remaining_ms = self.remaining_ms.saturating_sub(dt_ms);
        if self.remaining_ms == 0 {
            self.visible = false;
            return true;
        }
        false
    }

    pub fn hide(&mut self) {
        self.visible = false;
        self.remaining_ms = 0;
        self.hovered = false;
    }

    fn show(&mut self) {
        self.visible = true;
        self.remaining_ms = self.timeout_ms;
    }

    fn current_step_index(&self) -> usize {
        self.steps
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| (*a - self.scale).abs().total_cmp(&(*b - self.scale).abs()))
            .map_or(0, |(idx, _)| idx)
    }

    fn snap_to_step(&self, value: f32) -> f32 {
        self.steps
            .iter()
            .copied()
            .min_by(|a, b| (*a - value).abs().total_cmp(&(*b - value).abs()))
            .unwrap_or(1.0)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScaleOsdDesc {
    pub viewport: Rect,
    pub scale: f32,
    pub visible: bool,
    pub opacity: f32,
    pub anchor: RectAnchor,
    pub margin: f32,
    pub width: f32,
    pub height: f32,
    pub ignore_ui_scale: bool,
    pub acrylic_preset: AcrylicPreset,
    pub transparency_enabled: bool,
    pub high_contrast: bool,
    pub can_zoom_out: bool,
    pub can_zoom_in: bool,
    pub zoom_out_state: ControlState,
    pub zoom_in_state: ControlState,
    pub reset_state: ControlState,
    pub surface_override: Option<SurfaceOverride>,
}

impl ScaleOsdDesc {
    #[must_use]
    pub fn new(viewport: Rect, scale: f32) -> Self {
        let min_step = CANONICAL_SCALE_STEPS.first().copied().unwrap_or(1.0);
        let max_step = CANONICAL_SCALE_STEPS.last().copied().unwrap_or(3.5);
        Self {
            viewport,
            scale,
            visible: true,
            opacity: 1.0,
            anchor: RectAnchor::Center,
            margin: SCALE_OSD_MARGIN,
            width: SCALE_OSD_WIDTH,
            height: SCALE_OSD_HEIGHT,
            ignore_ui_scale: true,
            acrylic_preset: AcrylicPreset::Transient,
            transparency_enabled: true,
            high_contrast: false,
            can_zoom_out: scale > min_step + 1e-4,
            can_zoom_in: scale < max_step - 1e-4,
            zoom_out_state: ControlState::default(),
            zoom_in_state: ControlState::default(),
            reset_state: ControlState::default(),
            surface_override: None,
        }
    }

    #[must_use]
    pub const fn with_surface_override(mut self, surface_override: SurfaceOverride) -> Self {
        self.surface_override = Some(surface_override);
        self
    }

    #[must_use]
    pub fn from_state(viewport: Rect, state: &ScaleOsdState) -> Self {
        Self::new(viewport, state.scale())
            .with_visible(state.is_visible())
            .with_can_zoom_out(state.can_zoom_out())
            .with_can_zoom_in(state.can_zoom_in())
    }

    #[must_use]
    pub const fn with_anchor(mut self, anchor: RectAnchor) -> Self {
        self.anchor = anchor;
        self
    }

    #[must_use]
    pub const fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    #[must_use]
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self
    }

    #[must_use]
    pub const fn with_ignore_ui_scale(mut self, ignore: bool) -> Self {
        self.ignore_ui_scale = ignore;
        self
    }

    #[must_use]
    pub const fn with_margin(mut self, margin: f32) -> Self {
        self.margin = margin;
        self
    }

    #[must_use]
    pub const fn with_size(mut self, width: f32, height: f32) -> Self {
        self.width = width;
        self.height = height;
        self
    }

    #[must_use]
    pub const fn with_acrylic_preset(mut self, preset: AcrylicPreset) -> Self {
        self.acrylic_preset = preset;
        self
    }

    #[must_use]
    pub const fn with_transparency_enabled(mut self, enabled: bool) -> Self {
        self.transparency_enabled = enabled;
        self
    }

    #[must_use]
    pub const fn with_high_contrast(mut self, high_contrast: bool) -> Self {
        self.high_contrast = high_contrast;
        self
    }

    #[must_use]
    pub const fn with_can_zoom_out(mut self, can_zoom_out: bool) -> Self {
        self.can_zoom_out = can_zoom_out;
        self
    }

    #[must_use]
    pub const fn with_can_zoom_in(mut self, can_zoom_in: bool) -> Self {
        self.can_zoom_in = can_zoom_in;
        self
    }

    #[must_use]
    pub const fn with_zoom_out_state(mut self, state: ControlState) -> Self {
        self.zoom_out_state = state;
        self
    }

    #[must_use]
    pub const fn with_zoom_in_state(mut self, state: ControlState) -> Self {
        self.zoom_in_state = state;
        self
    }

    #[must_use]
    pub const fn with_reset_state(mut self, state: ControlState) -> Self {
        self.reset_state = state;
        self
    }

    #[must_use]
    pub fn inverse_scale_factor(&self) -> f32 {
        if self.ignore_ui_scale && self.scale.is_finite() && self.scale > 0.0 {
            1.0 / self.scale
        } else {
            1.0
        }
    }

    #[must_use]
    pub fn effective_opacity(&self) -> f32 {
        if !self.visible || !self.opacity.is_finite() {
            0.0
        } else {
            self.opacity.clamp(0.0, 1.0)
        }
    }

    #[must_use]
    pub const fn effective_acrylic_preset(&self) -> AcrylicPreset {
        if !self.transparency_enabled || self.high_contrast {
            AcrylicPreset::Solid
        } else {
            self.acrylic_preset
        }
    }

    #[must_use]
    pub fn can_reset(&self) -> bool {
        (self.scale - 1.0).abs() > 1e-4
    }

    #[must_use]
    pub fn pill_rect(&self) -> Rect {
        let factor = self.inverse_scale_factor();
        let size = Vec2::new(self.width * factor, self.height * factor);
        let margin = self.margin * factor;
        self.anchor.place_in(self.viewport, size, margin)
    }

    #[must_use]
    pub fn pill_corner_radius(&self) -> f32 {
        let r = self.pill_rect();
        let scale_h = self.layout_scale(r);
        (SCALE_OSD_OUTER_CORNER_RADIUS * scale_h).min(r.height() * 0.5)
    }

    #[must_use]
    pub fn button_corner_radius(&self) -> f32 {
        let r = self.pill_rect();
        let scale_h = self.layout_scale(r);
        let btn_r = self.zoom_out_rect();
        (SCALE_OSD_BUTTON_CORNER_RADIUS * scale_h).min(btn_r.height() * 0.5)
    }

    fn layout_scale(&self, pill: Rect) -> f32 {
        if self.height.is_finite() && self.height > 0.0 {
            pill.height() / self.height
        } else {
            self.inverse_scale_factor()
        }
    }

    #[must_use]
    pub fn button_padding(&self) -> f32 {
        let r = self.pill_rect();
        let scale_h = self.layout_scale(r);
        (SCALE_OSD_PADDING * scale_h).min(r.height() * 0.25)
    }

    #[must_use]
    pub fn button_diameter(&self) -> f32 {
        let r = self.pill_rect();
        let scale_h = self.layout_scale(r);
        let pad = (SCALE_OSD_PADDING * scale_h).min(r.height() * 0.25);
        (SCALE_OSD_BUTTON_DIAMETER * scale_h)
            .min((r.height() - pad * 2.0).max(0.0))
            .min(r.width() * 0.35)
    }

    #[must_use]
    pub fn zoom_out_rect(&self) -> Rect {
        let r = self.pill_rect();
        let pad = self.button_padding();
        let btn = self.button_diameter();
        Rect::new(
            r.origin.x + pad,
            r.origin.y + (r.height() - btn) * 0.5,
            btn,
            btn,
        )
    }

    #[must_use]
    pub fn zoom_in_rect(&self) -> Rect {
        let r = self.pill_rect();
        let pad = self.button_padding();
        let btn = self.button_diameter();
        Rect::new(
            r.max().x - pad - btn,
            r.origin.y + (r.height() - btn) * 0.5,
            btn,
            btn,
        )
    }

    #[must_use]
    pub fn reset_rect(&self) -> Rect {
        let r = self.pill_rect();
        let scale_h = self.layout_scale(r);
        let gap = SCALE_OSD_INNER_GAP * scale_h;
        let left = self.zoom_out_rect().max().x + gap;
        let right = self.zoom_in_rect().origin.x - gap;
        let h = self.button_diameter();
        Rect::new(
            left,
            r.origin.y + (r.height() - h) * 0.5,
            (right - left).max(0.0),
            h,
        )
    }

    #[must_use]
    pub fn reset_corner_radius(&self) -> f32 {
        let r = self.pill_rect();
        let scale_h = self.layout_scale(r);
        let reset_r = self.reset_rect();
        (SCALE_OSD_RESET_CORNER_RADIUS * scale_h).min(reset_r.height() * 0.5)
    }

    #[must_use]
    pub fn recommended_font_size(&self) -> f32 {
        SCALE_OSD_FONT_SIZE * self.inverse_scale_factor()
    }

    #[must_use]
    pub fn icon_size(&self) -> f32 {
        SCALE_OSD_ICON_SIZE * self.inverse_scale_factor()
    }

    #[must_use]
    pub fn border_width(&self) -> f32 {
        SCALE_OSD_BORDER_WIDTH * self.inverse_scale_factor()
    }

    #[must_use]
    pub fn shadow_blur(&self) -> f32 {
        SCALE_OSD_SHADOW_BLUR * self.inverse_scale_factor()
    }

    #[must_use]
    pub fn backdrop_blur(&self) -> f32 {
        self.effective_acrylic_preset().default_blur() * self.inverse_scale_factor()
    }

    pub fn mount_in_overlay(
        &self,
        stack: &mut OverlayStack,
        node: u64,
        anchor: u64,
    ) -> Option<u64> {
        if !self.visible {
            stack.close(node);
            return None;
        }
        let entry = OverlayEntry::tooltip(node, anchor, self.pill_rect());
        Some(stack.push(entry))
    }

    pub fn unmount_from_overlay(stack: &mut OverlayStack, node: u64) -> bool {
        stack.close(node)
    }
}

#[inline]
fn subtle_fill(phase: PointerPhase, enabled: bool, opacity: f32) -> (Token, f32) {
    if !enabled || opacity <= 0.0 {
        return (Token::NONE, 0.0);
    }
    match phase {
        PointerPhase::Pressed => (Token::PRESSED, opacity),
        PointerPhase::Hovered => (Token::HOVER, opacity),
        PointerPhase::Idle => (Token::NONE, 0.0),
    }
}

#[must_use]
pub fn emit_scale_osd(
    node: u64,
    desc: &ScaleOsdDesc,
    state: ControlState,
    label_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let rect = desc.pill_rect();
    let opacity = desc.effective_opacity();
    let is_shown = opacity > 0.0;
    let pill_radius = desc.pill_corner_radius();
    let effective_override = desc.surface_override.or_else(|| {
        matches!(desc.effective_acrylic_preset(), AcrylicPreset::Solid)
            .then_some(SurfaceOverride::Style(SurfaceStyle::Solid))
    });

    let mut overlay = OverlaySurface::tooltip(node, rect).with_clip_to_bounds(false);

    if is_shown {
        let chrome = SurfaceChrome::overlay(rect, 0)
            .with_node(node)
            .with_radius(pill_radius)
            .with_shadow(desc.shadow_blur())
            .with_border_width(desc.border_width())
            .with_override_opt(effective_override);
        overlay = overlay.with_surface_chrome(chrome);
    }
    overlay.primitives.reserve(4 + label_glyphs.len());

    let out_disabled = state.disabled || desc.zoom_out_state.disabled || !desc.can_zoom_out;
    let in_disabled = state.disabled || desc.zoom_in_state.disabled || !desc.can_zoom_in;
    let reset_enabled = !state.disabled && !desc.reset_state.disabled && desc.can_reset();

    let out_r = desc.zoom_out_rect();
    let reset_r = desc.reset_rect();
    let in_r = desc.zoom_in_rect();
    let btn_radius = desc.button_corner_radius();
    let reset_radius = desc.reset_corner_radius();

    let (out_token, out_alpha) = subtle_fill(desc.zoom_out_state.phase, !out_disabled, opacity);
    let mut out_bg = surface(out_r, btn_radius, out_token, 1);
    out_bg.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(1, out_alpha);
    overlay.primitives.push(out_bg);

    let (reset_token, reset_alpha) = subtle_fill(desc.reset_state.phase, reset_enabled, opacity);
    let mut reset_bg = surface(reset_r, reset_radius, reset_token, 1);
    reset_bg.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(1, reset_alpha);
    overlay.primitives.push(reset_bg);

    let (in_token, in_alpha) = subtle_fill(desc.zoom_in_state.phase, !in_disabled, opacity);
    let mut in_bg = surface(in_r, btn_radius, in_token, 1);
    in_bg.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(1, in_alpha);
    overlay.primitives.push(in_bg);

    if is_shown {
        let icon_size = desc.icon_size();
        let minus_src = IconSource::fluent(FluentIcon::Minus);
        overlay.icons.push(
            IconDrawCommand::centered(
                minus_src.clone(),
                out_r,
                icon_size,
                IconRenderOptions::new(Token::TEXT_PRIMARY)
                    .with_disabled(out_disabled)
                    .with_opacity(opacity)
                    .with_z(2),
            )
            .with_motion_slot(icon_motion_action(
                0,
                &minus_src,
                Some(scale_osd_zoom_out_node(node)),
                EnterDelayToken::Micro,
                out_disabled,
                false,
                IconMotionOverride::Default,
            )),
        );
        let plus_src = IconSource::fluent(FluentIcon::Plus);
        overlay.icons.push(
            IconDrawCommand::centered(
                plus_src.clone(),
                in_r,
                icon_size,
                IconRenderOptions::new(Token::TEXT_PRIMARY)
                    .with_disabled(in_disabled)
                    .with_opacity(opacity)
                    .with_z(2),
            )
            .with_motion_slot(icon_motion_action(
                1,
                &plus_src,
                Some(scale_osd_zoom_in_node(node)),
                EnterDelayToken::Micro,
                in_disabled,
                false,
                IconMotionOverride::Default,
            )),
        );
    }

    if state.focus_visible && !state.disabled && is_shown {
        overlay.focus_visual = Some(crate::FocusVisualSpec::standard(rect, pill_radius));
    }

    if is_shown && !label_glyphs.is_empty() {
        let text_token = if state.disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_PRIMARY
        };
        let glyph_start = overlay.primitives.len();
        emit_glyphs(
            label_glyphs,
            text_token,
            2,
            &mut overlay.primitives,
            &mut overlay.payloads,
        );
        if opacity < 0.9999 {
            for prim in &mut overlay.primitives[glyph_start..] {
                let scaled = (prim.opacity() * opacity).clamp(0.0, 1.0);
                prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(prim.depth_u16(), scaled);
            }
        }
    }

    let pct_text = format!("{}%", (desc.scale * 100.0).round().max(1.0) as u32);
    let a11y = A11yNode::new(Role::Status, "Interface Scale", rect)
        .with_value(pct_text)
        .with_live(Live::Polite)
        .disabled(state.disabled);

    if is_shown && !state.disabled {
        overlay.hits.push(
            HitRegion::new(node, HitLayer::TopMost, 0, rect)
                .with_shape(Shape::Rounded {
                    radii: [pill_radius; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Default),
        );

        let out_id = scale_osd_zoom_out_node(node);
        let out_a11y = if out_disabled {
            A11yNode::new(Role::Button, "Zoom Out", out_r).disabled(true)
        } else {
            A11yNode::new(Role::Button, "Zoom Out", out_r).clickable()
        };
        if out_disabled {
            overlay.a11y.push((out_id, out_a11y));
        } else {
            overlay.with_sub_control(
                out_id,
                HitRegion::new(out_id, HitLayer::TopMost, 1, out_r)
                    .with_shape(Shape::Rounded {
                        radii: [btn_radius; 4],
                        corner_n: 2.0,
                    })
                    .with_cursor(CursorKind::Pointer),
                out_a11y,
                true,
            );
        }

        let reset_id = scale_osd_reset_node(node);
        let reset_a11y = if reset_enabled {
            A11yNode::new(Role::Button, "Reset Zoom", reset_r).clickable()
        } else {
            A11yNode::new(Role::Button, "Reset Zoom", reset_r).disabled(true)
        };
        if reset_enabled {
            overlay.with_sub_control(
                reset_id,
                HitRegion::new(reset_id, HitLayer::TopMost, 1, reset_r)
                    .with_shape(Shape::Rounded {
                        radii: [reset_radius; 4],
                        corner_n: 2.0,
                    })
                    .with_cursor(CursorKind::Pointer),
                reset_a11y,
                true,
            );
        } else {
            overlay.a11y.push((reset_id, reset_a11y));
        }

        let in_id = scale_osd_zoom_in_node(node);
        let in_a11y = if in_disabled {
            A11yNode::new(Role::Button, "Zoom In", in_r).disabled(true)
        } else {
            A11yNode::new(Role::Button, "Zoom In", in_r).clickable()
        };
        if in_disabled {
            overlay.a11y.push((in_id, in_a11y));
        } else {
            overlay.with_sub_control(
                in_id,
                HitRegion::new(in_id, HitLayer::TopMost, 1, in_r)
                    .with_shape(Shape::Rounded {
                        radii: [btn_radius; 4],
                        corner_n: 2.0,
                    })
                    .with_cursor(CursorKind::Pointer),
                in_a11y,
                true,
            );
        }
    }

    let mut out = WidgetOutput {
        a11y: Some(a11y),
        focusable: is_shown && !state.disabled,
        ..Default::default()
    };
    out.overlays.push(overlay);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SceneCollector;
    use crate::overlay::OverlayKind;
    use unbound_abi::LayerTier;
    use unbound_headless::{FrameBuilder, Harness, NodeKind};

    #[test]
    fn scale_osd_steps_boundaries_reset_and_silent_sync() {
        let mut state = ScaleOsdState::new();
        assert_eq!(state.scale(), 1.0);
        assert_eq!(state.formatted_percentage(), "100%");
        assert!(!state.is_visible());
        assert!(state.is_at_min_scale());
        assert!(!state.is_at_max_scale());
        assert!(!state.can_zoom_out());
        assert!(state.can_zoom_in());
        assert!(!state.can_reset());
        assert!(state.is_default_scale());

        assert!(state.set_scale_silent(1.5));
        assert!((state.scale() - 1.5).abs() < 1e-4);
        assert!(!state.is_visible());
        assert!(state.can_reset());
        assert!(!state.is_default_scale());

        assert!(state.zoom_in());
        assert!((state.scale() - 1.75).abs() < 1e-4);
        assert!(state.is_visible());
        assert_eq!(state.remaining_ms(), SCALE_OSD_DEFAULT_TIMEOUT_MS);

        while state.can_zoom_in() {
            assert!(state.zoom_in());
        }
        assert!((state.scale() - 3.5).abs() < 1e-4);
        assert!(state.is_at_max_scale());
        assert!(!state.zoom_in());
        assert!(state.is_visible());

        while state.can_zoom_out() {
            assert!(state.zoom_out());
        }
        assert!((state.scale() - 1.0).abs() < 1e-4);
        assert!(state.is_at_min_scale());
        assert!(!state.zoom_out());

        assert!(state.zoom_in());
        assert!(state.reset());
        assert!((state.scale() - 1.0).abs() < 1e-4);
        assert!(!state.can_reset());
    }

    #[test]
    fn scale_osd_auto_hide_1600ms_hover_leave_800ms_and_blur_resume() {
        let mut state = ScaleOsdState::new();
        assert_eq!(state.timeout_ms(), 1600);
        assert_eq!(state.hover_leave_timeout_ms(), 800);

        state.zoom_in();
        assert!(state.is_visible());
        assert_eq!(state.remaining_ms(), 1600);

        assert!(!state.tick(1000));
        assert!(state.is_visible());
        assert_eq!(state.remaining_ms(), 600);

        state.set_hovered(true);
        assert!(!state.tick(5000));
        assert!(state.is_visible());
        assert_eq!(state.remaining_ms(), 600);

        state.set_hovered(false);
        assert!(!state.is_hovered());
        assert_eq!(state.remaining_ms(), SCALE_OSD_HOVER_LEAVE_TIMEOUT_MS);
        assert!(!state.tick(300));
        assert_eq!(state.remaining_ms(), 500);

        state.set_hovered(true);
        state.on_window_blur();
        assert!(!state.is_hovered());
        assert!(!state.is_window_focused());
        assert!(!state.tick(200));
        assert_eq!(state.remaining_ms(), 300);
        assert!(state.tick(300));
        assert!(!state.is_visible());
    }

    #[test]
    fn scale_osd_default_center_and_all_nine_rect_anchors() {
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let desc = ScaleOsdDesc::new(viewport, 1.0);
        assert_eq!(desc.anchor, RectAnchor::Center);
        let center_pill = desc.pill_rect();
        assert_eq!(center_pill, Rect::new(532.0, 334.0, 216.0, 52.0));
        assert!((desc.pill_corner_radius() - 8.0).abs() < 1e-4);
        assert!((desc.button_corner_radius() - 4.0).abs() < 1e-4);
        assert!((desc.reset_corner_radius() - 4.0).abs() < 1e-4);

        let mut rects = Vec::with_capacity(9);
        for anchor in RectAnchor::ALL {
            let anchored = desc.clone().with_anchor(anchor);
            let r = anchored.pill_rect();
            assert!(
                viewport.contains_rect(&r),
                "anchor={anchor:?} out of bounds"
            );
            assert!((r.width() - SCALE_OSD_WIDTH).abs() < 1e-4);
            assert!((r.height() - SCALE_OSD_HEIGHT).abs() < 1e-4);
            rects.push(r);
        }
        for i in 0..rects.len() {
            for j in (i + 1)..rects.len() {
                assert_ne!(rects[i], rects[j]);
            }
        }
    }

    #[test]
    fn scale_osd_full_inverse_scaling_keeps_constant_physical_dimensions() {
        for ui_scale in [1.0_f32, 1.5, 2.5, 3.5] {
            let viewport = Rect::new(0.0, 0.0, 1280.0 / ui_scale, 720.0 / ui_scale);
            let desc = ScaleOsdDesc::new(viewport, ui_scale);
            let pill = desc.pill_rect();
            let out_r = desc.zoom_out_rect();
            let in_r = desc.zoom_in_rect();
            let reset_r = desc.reset_rect();

            assert!((pill.width() * ui_scale - SCALE_OSD_WIDTH).abs() < 1e-3);
            assert!((pill.height() * ui_scale - SCALE_OSD_HEIGHT).abs() < 1e-3);
            assert!((desc.pill_corner_radius() * ui_scale - 8.0).abs() < 1e-3);
            assert!((desc.button_corner_radius() * ui_scale - 4.0).abs() < 1e-3);
            assert!((desc.reset_corner_radius() * ui_scale - 4.0).abs() < 1e-3);
            assert!((out_r.width() * ui_scale - SCALE_OSD_BUTTON_DIAMETER).abs() < 1e-3);
            assert!((out_r.height() * ui_scale - SCALE_OSD_BUTTON_DIAMETER).abs() < 1e-3);
            assert!((in_r.width() * ui_scale - SCALE_OSD_BUTTON_DIAMETER).abs() < 1e-3);
            assert!((desc.button_padding() * ui_scale - SCALE_OSD_PADDING).abs() < 1e-3);
            assert!((desc.recommended_font_size() * ui_scale - SCALE_OSD_FONT_SIZE).abs() < 1e-3);
            assert!((desc.icon_size() * ui_scale - SCALE_OSD_ICON_SIZE).abs() < 1e-3);
            assert!((desc.border_width() * ui_scale - SCALE_OSD_BORDER_WIDTH).abs() < 1e-3);
            assert!((desc.shadow_blur() * ui_scale - SCALE_OSD_SHADOW_BLUR).abs() < 1e-3);
            assert!(reset_r.width() * ui_scale > 100.0);

            let out = emit_scale_osd(10, &desc, ControlState::default(), &[]);
            let ov = &out.overlays[0];
            let chrome = ov
                .surface_chrome
                .expect("visible ScaleOsd must declare SurfaceChrome");
            assert!((chrome.elevation_shadow * ui_scale - SCALE_OSD_SHADOW_BLUR).abs() < 0.05);
            assert!(
                (chrome.border_width_override.unwrap_or(0.0) * ui_scale - SCALE_OSD_BORDER_WIDTH)
                    .abs()
                    < 0.02
            );
            assert_eq!(ov.icons.len(), 2);
            for cmd in &ov.icons {
                let sz = cmd.options.size.expect("icon must have explicit size");
                assert!((sz * ui_scale - SCALE_OSD_ICON_SIZE).abs() < 1e-3);
            }
        }
    }

    #[test]
    fn scale_osd_overlay_surface_topmost_acrylic_and_solid_fallback() {
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let desc = ScaleOsdDesc::new(viewport, 1.25);
        assert_eq!(desc.acrylic_preset, AcrylicPreset::Transient);

        let out = emit_scale_osd(42, &desc, ControlState::default(), &[]);
        assert!(out.primitives.is_empty());
        assert_eq!(out.overlays.len(), 1);
        let ov = &out.overlays[0];
        assert_eq!(ov.kind, OverlayKind::Tooltip);
        assert!(!ov.clip_to_bounds);
        let chrome = ov
            .surface_chrome
            .expect("visible ScaleOsd must declare SurfaceChrome");
        assert_eq!(chrome.corner_radii, [desc.pill_corner_radius(); 4]);

        let mut collector = SceneCollector::new(0);
        collector.push(42, out);
        assert!(!collector.primitives.is_empty());
        assert_eq!(
            collector.primitives[0].fill_token_or_uv,
            u32::from(Token::ACRYLIC_TINT_TRANSIENT.raw())
        );
        assert_eq!(
            collector.primitives[0].border_token_or_tex,
            u32::from(Token::FLYOUT_STROKE.raw())
        );
        for prim in &collector.primitives {
            assert!(prim.depth_u16() >= LayerTier::TOP_MOST_TOOLTIP_BASE);
        }
        assert_eq!(collector.backdrops.len(), 1);
        assert_eq!(collector.backdrops[0].preset, AcrylicPreset::Transient);
        assert_eq!(
            collector.backdrops[0].corner_radii,
            [desc.pill_corner_radius(); 4]
        );
        assert!(collector.backdrops[0].z >= LayerTier::TOP_MOST_TOOLTIP_BASE);
        for hit in collector.regions {
            assert_eq!(hit.layer, HitLayer::TopMost);
            assert!(hit.z >= u32::from(LayerTier::TOP_MOST_TOOLTIP_BASE));
        }

        for fallback_desc in [
            desc.clone().with_transparency_enabled(false),
            desc.clone().with_high_contrast(true),
            desc.clone().with_acrylic_preset(AcrylicPreset::Solid),
        ] {
            assert_eq!(
                fallback_desc.effective_acrylic_preset(),
                AcrylicPreset::Solid
            );
            let fb_out = emit_scale_osd(42, &fallback_desc, ControlState::default(), &[]);
            let mut fb_collector = SceneCollector::new(0);
            fb_collector.push(42, fb_out);
            assert!(fb_collector.backdrops.is_empty());
            assert_eq!(
                fb_collector.primitives[0].fill_token_or_uv,
                u32::from(Token::ACRYLIC_FALLBACK.raw())
            );
            assert_eq!(fb_collector.primitives[0].opacity(), 1.0);
        }
    }

    #[test]
    fn scale_osd_ghost_buttons_boundary_disable_and_center_reset_interaction() {
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let hovered = ControlState {
            phase: PointerPhase::Hovered,
            ..ControlState::default()
        };
        let pressed = ControlState {
            phase: PointerPhase::Pressed,
            ..ControlState::default()
        };

        let at_min = ScaleOsdDesc::new(viewport, 1.0)
            .with_zoom_out_state(hovered)
            .with_reset_state(hovered)
            .with_zoom_in_state(hovered);
        assert!(!at_min.can_zoom_out);
        assert!(at_min.can_zoom_in);
        assert!(!at_min.can_reset());
        let min_out = emit_scale_osd(7, &at_min, ControlState::default(), &[]);
        let min_ov = &min_out.overlays[0];
        assert_eq!(
            min_ov.primitives[0].fill_token_or_uv,
            u32::from(Token::NONE.raw())
        );
        assert_eq!(min_ov.primitives[0].opacity(), 0.0);
        assert_eq!(
            min_ov.primitives[1].fill_token_or_uv,
            u32::from(Token::NONE.raw())
        );
        assert_eq!(min_ov.primitives[1].opacity(), 0.0);
        assert_eq!(
            min_ov.primitives[2].fill_token_or_uv,
            u32::from(Token::HOVER.raw())
        );
        assert!(min_ov.primitives[2].opacity() > 0.99);
        assert_eq!(
            min_ov.icons[0].source,
            IconSource::fluent(FluentIcon::Minus)
        );
        assert!(min_ov.icons[0].options.disabled);
        assert_eq!(min_ov.icons[1].source, IconSource::fluent(FluentIcon::Plus));
        assert!(!min_ov.icons[1].options.disabled);
        assert!(
            !min_ov
                .hits
                .iter()
                .any(|h| h.node == scale_osd_zoom_out_node(7))
        );
        assert!(
            !min_ov
                .hits
                .iter()
                .any(|h| h.node == scale_osd_reset_node(7))
        );
        assert!(
            min_ov
                .hits
                .iter()
                .any(|h| h.node == scale_osd_zoom_in_node(7))
        );

        let mid_idle = ScaleOsdDesc::new(viewport, 1.5);
        let mid_idle_ov = &emit_scale_osd(7, &mid_idle, ControlState::default(), &[]).overlays[0];
        assert_eq!(mid_idle_ov.primitives[0].opacity(), 0.0);
        assert_eq!(mid_idle_ov.primitives[1].opacity(), 0.0);
        assert_eq!(mid_idle_ov.primitives[2].opacity(), 0.0);

        let mid_hover = mid_idle
            .with_zoom_out_state(pressed)
            .with_reset_state(hovered);
        let mid_ov = &emit_scale_osd(7, &mid_hover, ControlState::default(), &[]).overlays[0];
        assert_eq!(
            mid_ov.primitives[0].fill_token_or_uv,
            u32::from(Token::PRESSED.raw())
        );
        assert_eq!(
            mid_ov.primitives[1].fill_token_or_uv,
            u32::from(Token::HOVER.raw())
        );
        assert!(
            mid_ov
                .hits
                .iter()
                .any(|h| h.node == scale_osd_zoom_out_node(7))
        );
        assert!(
            mid_ov
                .hits
                .iter()
                .any(|h| h.node == scale_osd_reset_node(7))
        );
        assert!(
            mid_ov
                .hits
                .iter()
                .any(|h| h.node == scale_osd_zoom_in_node(7))
        );

        let at_max = ScaleOsdDesc::new(viewport, 3.5).with_zoom_in_state(hovered);
        assert!(!at_max.can_zoom_in);
        let max_ov = &emit_scale_osd(7, &at_max, ControlState::default(), &[]).overlays[0];
        assert!(max_ov.icons[1].options.disabled);
        assert_eq!(max_ov.primitives[2].opacity(), 0.0);
        assert!(
            !max_ov
                .hits
                .iter()
                .any(|h| h.node == scale_osd_zoom_in_node(7))
        );
    }

    #[test]
    fn scale_osd_overlay_mount_opacity_and_a11y_live_polite() {
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let mut state = ScaleOsdState::new();
        state.set_scale(1.25);

        let desc = ScaleOsdDesc::from_state(viewport, &state)
            .with_anchor(RectAnchor::TopRight)
            .with_opacity(0.5);
        let mut stack = OverlayStack::new();
        assert!(desc.mount_in_overlay(&mut stack, 42, 1).is_some());
        assert!(stack.contains(42));

        let out = emit_scale_osd(42, &desc, ControlState::default(), &[]);
        let ov = &out.overlays[0];
        assert!(ov.surface_chrome.is_some());
        assert!((ov.icons[0].options.opacity - 0.5).abs() < 1e-4);

        let a11y = out.a11y.as_ref().expect("ScaleOsd must emit A11yNode");
        assert_eq!(a11y.role, Role::Status);
        assert_eq!(a11y.value, "125%");
        assert_eq!(a11y.live, Some(Live::Polite));
        let ak_node = a11y.to_accesskit(&[]);
        assert_eq!(ak_node.live(), Some(Live::Polite));

        let hidden = desc.with_visible(false);
        let hidden_out = emit_scale_osd(42, &hidden, ControlState::default(), &[]);
        assert!(hidden_out.overlays[0].surface_chrome.is_none());
        assert!(hidden_out.overlays[0].backdrop.is_none());
        assert!(hidden_out.overlays[0].icons.is_empty());
        assert!(hidden_out.overlays[0].hits.is_empty());

        assert!(ScaleOsdDesc::unmount_from_overlay(&mut stack, 42));
        assert!(!stack.contains(42));
    }

    #[test]
    fn scale_osd_stable_shape_and_headless_geometry() {
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let desc = ScaleOsdDesc::new(viewport, 1.5);
        let base = emit_scale_osd(1, &desc, ControlState::default(), &[]);
        let base_main_len = base.primitives.len();
        let base_overlay_len = base.overlays[0].primitives.len();
        assert_eq!(base_main_len, 0);
        assert_eq!(base_overlay_len, 3);

        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let st = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        let out = emit_scale_osd(1, &desc, st, &[]);
                        assert_eq!(out.primitives.len(), base_main_len);
                        assert_eq!(out.overlays[0].primitives.len(), base_overlay_len);
                    }
                }
            }
        }

        let desc = ScaleOsdDesc::new(viewport, 1.0);
        let pill = desc.pill_rect();
        let mut frame = FrameBuilder::new(viewport);
        frame.open(NodeKind::Container, viewport, "Root");
        frame.open(NodeKind::Container, pill, "ScaleOsd");
        frame.open(
            NodeKind::Interactive {
                min_size: NodeKind::DEFAULT_MIN_SIZE,
                occluded: false,
            },
            desc.zoom_out_rect(),
            "ZoomOut",
        );
        frame.close();
        frame.open(
            NodeKind::Interactive {
                min_size: NodeKind::DEFAULT_MIN_SIZE,
                occluded: false,
            },
            desc.reset_rect(),
            "ResetZoom",
        );
        frame.close();
        frame.open(
            NodeKind::Interactive {
                min_size: NodeKind::DEFAULT_MIN_SIZE,
                occluded: false,
            },
            desc.zoom_in_rect(),
            "ZoomIn",
        );
        frame.close();
        frame.close();
        frame.close();
        let report = Harness::assert_clean(&frame.build());
        assert!(
            report.is_clean(),
            "ScaleOsd must pass headless geometry checks"
        );
    }
}
