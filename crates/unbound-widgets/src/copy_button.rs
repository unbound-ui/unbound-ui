
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_anim::{IconMotionSlot, IconMotionTier, SemanticIconMotion};
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::elided_text::{ElideMode, ElideResult, elide_text_with_measure};
use crate::ergonomics::{
    AlignX, AlignY, TextCtx, UiWidget, WidgetInputEvent, WidgetIntent, WidgetReduceCtx,
    WidgetReduceOutcome, WidgetTickOutcome,
};
use crate::icon_renderer::{IconDrawCommand, IconMotionBinding};
use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use crate::selectable_text::ReadOnlyTextSelection;
use crate::switch::CONTROL_LAYER;
use crate::text_input::{TEXT_INPUT_RADIUS, TextEditState};
use crate::tooltip::TooltipDesc;
use crate::{ControlState, PointerPhase, WidgetOutput};
use unbound_input::KeyName;
use crate::text_input::TextInputEvent;

pub const COPY_FEEDBACK_DURATION_MS: u32 = 1500;

pub const NOTICE_COPY_BUTTON_SIZE: f32 = 24.0;

pub const COPY_BUTTON_GUTTER_WIDTH: f32 = 40.0;

pub const COPY_BUTTON_VISUAL_SIZE: f32 = 24.0;

pub const COPY_BUTTON_ICON_SIZE: f32 = 16.0;

pub const COPY_BUTTON_HIT_SIZE: f32 = 32.0;

pub const COPY_BUTTON_LABEL_GAP: f32 = 6.0;

pub const COPY_BUTTON_TEXT_INSET: f32 = 48.0;

pub const COPY_BUTTON_TEXT_INSET_WITH_CLOSE: f32 = 76.0;

pub const READ_ONLY_INPUT_DEFAULT_WIDTH: f32 = 220.0;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum CopyButtonEmphasis {
    #[default]
    Rest,
    HostHover,
    HostFocus,
}

#[must_use]
pub fn copy_gutter_rect(card_rect: Rect) -> Rect {
    let width = COPY_BUTTON_GUTTER_WIDTH.min(card_rect.width().max(0.0));
    Rect::new(
        card_rect.max().x - width,
        card_rect.origin.y,
        width,
        card_rect.height(),
    )
}

#[must_use]
pub fn copy_text_column_rect(card_rect: Rect, with_close: bool) -> Rect {
    let inset = if with_close {
        COPY_BUTTON_TEXT_INSET_WITH_CLOSE
    } else {
        COPY_BUTTON_TEXT_INSET
    };
    Rect::new(
        card_rect.origin.x,
        card_rect.origin.y,
        (card_rect.width() - inset).max(0.0),
        card_rect.height(),
    )
}

#[must_use]
pub fn copy_visual_rect(card_rect: Rect, with_close: bool, first_line_top: f32) -> Rect {
    let close_reserve = if with_close {
        COPY_BUTTON_VISUAL_SIZE + 4.0
    } else {
        0.0
    };
    let x = card_rect.max().x - 8.0 - close_reserve - COPY_BUTTON_VISUAL_SIZE;
    Rect::new(
        x.max(card_rect.origin.x),
        card_rect.origin.y + first_line_top,
        COPY_BUTTON_VISUAL_SIZE,
        COPY_BUTTON_VISUAL_SIZE,
    )
}

#[must_use]
pub fn copy_hit_rect(visual_rect: Rect) -> Rect {
    let width = COPY_BUTTON_HIT_SIZE.max(visual_rect.width());
    let height = COPY_BUTTON_HIT_SIZE.max(visual_rect.height());
    Rect::new(
        visual_rect.origin.x + (visual_rect.width() - width) * 0.5,
        visual_rect.origin.y + (visual_rect.height() - height) * 0.5,
        width,
        height,
    )
}

#[must_use]
pub fn format_copyable_notice_text(title: &str, message: &str) -> String {
    match (title.is_empty(), message.is_empty()) {
        (false, false) => format!("{title}\n{message}"),
        (false, true) => title.to_owned(),
        (true, false) => message.to_owned(),
        (true, true) => String::new(),
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NoticeCopyState {
    copy_button: CopyButtonState,
    pending_clipboard_copy: Option<String>,
    selection: ReadOnlyTextSelection,
    body_scroll_y: Option<f32>,
}

impl NoticeCopyState {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            copy_button: CopyButtonState::new(),
            pending_clipboard_copy: None,
            selection: ReadOnlyTextSelection::new(),
            body_scroll_y: None,
        }
    }

    #[must_use]
    pub const fn notice_body_scroll_y(&self) -> Option<f32> {
        self.body_scroll_y
    }

    pub fn scroll_notice_body_by(&mut self, delta: f32, base: f32, max: f32) -> bool {
        if max <= 0.5 {
            return false;
        }
        let current = self.body_scroll_y.unwrap_or(base).clamp(0.0, max);
        self.body_scroll_y = Some(crate::toast::clamped_body_scroll(current, delta, max));
        true
    }

    #[must_use]
    pub const fn copy_button(&self) -> &CopyButtonState {
        &self.copy_button
    }

    #[must_use]
    pub const fn selection(&self) -> &ReadOnlyTextSelection {
        &self.selection
    }

    pub fn selection_mut(&mut self) -> &mut ReadOnlyTextSelection {
        &mut self.selection
    }

    #[must_use]
    pub const fn has_selection(&self) -> bool {
        self.selection.has_selection()
    }

    #[must_use]
    pub fn selected_text<'a>(&self, full_text: &'a str) -> Option<&'a str> {
        self.selection.selected_text(full_text)
    }

    pub fn select_all(&mut self, full_text: &str) -> bool {
        self.selection.select_all(full_text)
    }

    pub fn clear_selection(&mut self) -> bool {
        self.selection.clear()
    }

    pub fn queue_copy_selection(&mut self, full_text: &str) -> Option<String> {
        let selected = self.selection.selected_text(full_text)?.to_owned();
        self.pending_clipboard_copy = Some(selected.clone());
        Some(selected)
    }

    #[must_use]
    pub const fn is_copied(&self) -> bool {
        self.copy_button.is_copied()
    }

    pub fn queue_copy(&mut self, payload: impl Into<String>) -> String {
        let text = payload.into();
        self.pending_clipboard_copy = Some(text.clone());
        self.copy_button.mark_copied();
        text
    }

    pub fn take_pending_clipboard_copy(&mut self) -> Option<String> {
        self.pending_clipboard_copy.take()
    }

    pub fn tick(&mut self, dt_ms: u32) -> bool {
        self.copy_button.tick(dt_ms)
    }

    pub fn reset(&mut self) {
        self.copy_button.reset();
        self.pending_clipboard_copy = None;
        let _ = self.selection.clear();
        self.body_scroll_y = None;
    }
}

const COMPACT_COPY_ICON_SIZE: f32 = 14.0;

pub(crate) fn emit_compact_copy_button(
    rect: Rect,
    z: u16,
    copied: bool,
    control: ControlState,
    opacity: f32,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    icons: &mut Vec<IconDrawCommand>,
) {
    let (fill, border, icon_color) = if control.disabled {
        (Token::NONE, Token::NONE, Token::TEXT_DISABLED)
    } else if copied {
        (Token::SUCCESS_SOFT, Token::SUCCESS, Token::SUCCESS)
    } else if control.phase == PointerPhase::Pressed {
        (Token::PRESSED, Token::NONE, Token::TEXT_PRIMARY)
    } else if control.phase == PointerPhase::Hovered {
        (Token::HOVER, Token::NONE, Token::TEXT_PRIMARY)
    } else {
        (Token::NONE, Token::NONE, Token::TEXT_SECONDARY)
    };

    let clamped_opacity = opacity.clamp(0.0, 1.0);
    let mut bg = outlined(rect, COPY_CONTROL_RADIUS, fill, border, 1.0, 0.0, z);
    if clamped_opacity < 1.0 {
        bg.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(bg.depth_u16(), clamped_opacity);
    }
    primitives.push(bg);

    let icon = if copied {
        FluentIcon::Check
    } else {
        FluentIcon::Copy
    };
    icons.push(
        IconDrawCommand::centered(
            IconSource::fluent(icon),
            rect,
            COMPACT_COPY_ICON_SIZE,
            IconRenderOptions::new(icon_color)
                .with_opacity(clamped_opacity)
                .with_disabled(control.disabled)
                .with_z(z.saturating_add(1)),
        )
        .with_motion_slot(copy_check_motion_binding(0, None, copied, control.disabled)),
    );
}

#[must_use]
const fn copy_check_motion_binding(
    slot_id: u16,
    trigger_node: Option<u64>,
    copied: bool,
    disabled: bool,
) -> IconMotionBinding {
    let slot = if disabled {
        IconMotionSlot::new(IconMotionTier::M0)
    } else {
        IconMotionSlot::new(IconMotionTier::M3)
    };
    let binding =
        IconMotionBinding::new(slot_id, slot, SemanticIconMotion::CopyCheck.default_spec())
            .with_spring_profile(SemanticIconMotion::CopyCheck.spring_profile())
            .with_state_target(if copied { 1.0 } else { 0.0 });
    match trigger_node {
        Some(node_key) => binding.with_trigger_node(node_key),
        None => binding,
    }
}

const COPY_CONTROL_RADIUS: f32 = 4.0;

#[must_use]
pub const fn read_only_copy_node(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xA201
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopyButtonState {
    copied: bool,
    remaining_ms: u32,
    feedback_duration_ms: u32,
    copy_count: u64,
}

impl Default for CopyButtonState {
    fn default() -> Self {
        Self::new()
    }
}

impl CopyButtonState {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            copied: false,
            remaining_ms: 0,
            feedback_duration_ms: COPY_FEEDBACK_DURATION_MS,
            copy_count: 0,
        }
    }

    #[must_use]
    pub fn with_feedback_duration_ms(mut self, duration_ms: u32) -> Self {
        self.feedback_duration_ms = duration_ms.max(100);
        self
    }

    #[must_use]
    pub const fn is_copied(&self) -> bool {
        self.copied
    }

    #[must_use]
    pub const fn remaining_ms(&self) -> u32 {
        self.remaining_ms
    }

    #[must_use]
    pub const fn copy_count(&self) -> u64 {
        self.copy_count
    }

    pub fn trigger_copy<F>(&mut self, payload: &str, on_copy: F)
    where
        F: FnOnce(&str),
    {
        on_copy(payload);
        self.mark_copied();
    }

    pub fn mark_copied(&mut self) {
        self.copied = true;
        self.remaining_ms = self.feedback_duration_ms;
        self.copy_count += 1;
    }

    pub fn tick(&mut self, dt_ms: u32) -> bool {
        if !self.copied {
            return false;
        }
        self.remaining_ms = self.remaining_ms.saturating_sub(dt_ms);
        if self.remaining_ms == 0 {
            self.copied = false;
            return true;
        }
        false
    }

    pub fn reset(&mut self) {
        self.copied = false;
        self.remaining_ms = 0;
    }

    #[must_use]
    pub const fn status_label(&self) -> &'static str {
        if self.copied { "Copied" } else { "Copy" }
    }

    #[must_use]
    pub const fn status_label_for_locale(&self, locale: crate::Locale) -> &'static str {
        let labels = crate::BuiltinWidgetLabels::for_locale(locale);
        if self.copied {
            labels.copied
        } else {
            labels.copy
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CopyButtonDesc {
    pub rect: Rect,
    pub copied: bool,
    pub label: String,
    pub copied_label: String,
    pub show_label: bool,
    pub emphasis: CopyButtonEmphasis,
    pub z: u16,
}

impl CopyButtonDesc {
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            copied: false,
            label: "Copy".to_owned(),
            copied_label: "Copied".to_owned(),
            show_label: false,
            emphasis: CopyButtonEmphasis::Rest,
            z: 20,
        }
    }

    #[must_use]
    pub fn from_state(rect: Rect, state: &CopyButtonState) -> Self {
        Self::new(rect).with_copied(state.is_copied())
    }

    #[must_use]
    pub const fn with_copied(mut self, copied: bool) -> Self {
        self.copied = copied;
        self
    }

    #[must_use]
    pub fn with_labels(
        mut self,
        label: impl Into<String>,
        copied_label: impl Into<String>,
    ) -> Self {
        self.label = label.into();
        self.copied_label = copied_label.into();
        self
    }

    #[must_use]
    pub fn with_locale(self, locale: crate::Locale) -> Self {
        let labels = crate::BuiltinWidgetLabels::for_locale(locale);
        self.with_labels(labels.copy, labels.copied)
    }

    #[must_use]
    pub fn has_custom_labels(&self) -> bool {
        self.label != "Copy" || self.copied_label != "Copied"
    }

    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self.show_label = true;
        self
    }

    #[must_use]
    pub const fn with_visible_label(mut self, show_label: bool) -> Self {
        self.show_label = show_label;
        self
    }

    #[must_use]
    pub const fn with_emphasis(mut self, emphasis: CopyButtonEmphasis) -> Self {
        self.emphasis = emphasis;
        self
    }

    #[must_use]
    pub fn icon_size(&self) -> f32 {
        if self.show_label && !self.label.is_empty() {
            COPY_BUTTON_ICON_SIZE
        } else {
            COPY_BUTTON_VISUAL_SIZE * (2.0 / 3.0)
        }
    }

    #[must_use]
    pub fn label_rect(&self) -> Rect {
        let left = self.rect.origin.x + 8.0 + self.icon_size() + COPY_BUTTON_LABEL_GAP;
        Rect::new(
            left,
            self.rect.origin.y,
            (self.rect.max().x - 8.0 - left).max(0.0),
            self.rect.height(),
        )
    }

    #[must_use]
    pub fn is_emphasized(&self, state: ControlState) -> bool {
        self.emphasis != CopyButtonEmphasis::Rest
            || state.focused
            || state.phase != PointerPhase::Idle
    }
}

#[must_use]
pub fn emit_copy_button(
    node: u64,
    desc: &CopyButtonDesc,
    state: ControlState,
    label_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let r = desc.rect;
    let z = desc.z;
    let mut primitives = Vec::with_capacity(2 + label_glyphs.len());
    let mut payloads = Vec::with_capacity(label_glyphs.len());
    let mut icons = Vec::with_capacity(1);

    let (fill, border, icon_color) = if state.disabled {
        (
            Token::CONTROL_DISABLED_BG,
            Token::CONTROL_DISABLED_BORDER,
            Token::TEXT_DISABLED,
        )
    } else if desc.copied {
        (Token::SUCCESS_SOFT, Token::SUCCESS, Token::SUCCESS)
    } else if state.phase == PointerPhase::Pressed {
        (
            Token::CONTROL_PRESSED,
            Token::CONTROL_STROKE,
            Token::TEXT_PRIMARY,
        )
    } else if state.phase == PointerPhase::Hovered {
        (
            Token::CONTROL_HOVER,
            Token::INPUT_BORDER_HOVER,
            Token::TEXT_PRIMARY,
        )
    } else {
        (
            if desc.is_emphasized(state) {
                Token::CONTROL_HOVER
            } else {
                Token::CONTROL_FILL
            },
            Token::CONTROL_STROKE,
            if desc.is_emphasized(state) {
                Token::TEXT_PRIMARY
            } else {
                Token::TEXT_SECONDARY
            },
        )
    };

    primitives.push(outlined(r, COPY_CONTROL_RADIUS, fill, border, 1.0, 0.0, z));

    let icon_rect = if label_glyphs.is_empty() {
        r
    } else {
        Rect::new(
            r.origin.x + 8.0,
            r.origin.y + (r.height() - COPY_BUTTON_ICON_SIZE) * 0.5,
            COPY_BUTTON_ICON_SIZE,
            COPY_BUTTON_ICON_SIZE,
        )
    };
    let icon = if desc.copied {
        FluentIcon::Check
    } else {
        FluentIcon::Copy
    };
    icons.push(
        IconDrawCommand::centered(
            IconSource::fluent(icon),
            icon_rect,
            COPY_BUTTON_ICON_SIZE,
            IconRenderOptions::new(icon_color)
                .with_disabled(state.disabled)
                .with_z(z + 1),
        )
        .with_motion_slot(copy_check_motion_binding(
            0,
            None,
            desc.copied,
            state.disabled,
        )),
    );

    let hit_rect = copy_hit_rect(r);
    let focus_visual = (state.focus_visible && !state.disabled)
        .then(|| crate::FocusVisualSpec::standard(hit_rect, COPY_CONTROL_RADIUS));

    if !label_glyphs.is_empty() {
        emit_glyphs(
            label_glyphs,
            icon_color,
            z + 3,
            &mut primitives,
            &mut payloads,
        );
    }

    let active_label = if desc.copied {
        desc.copied_label.clone()
    } else {
        desc.label.clone()
    };
    let a11y = A11yNode::new(Role::Button, active_label, hit_rect)
        .clickable()
        .disabled(state.disabled);
    let hit = (!state.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(z), hit_rect)
            .with_shape(Shape::Rounded {
                radii: [COPY_CONTROL_RADIUS; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer)
    });

    let mut out = WidgetOutput {
        primitives,
        payloads,
        icons,
        hit,
        a11y: Some(a11y),
        focusable: !state.disabled,
        focus_visual,
        ..Default::default()
    };
    if !state.disabled {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_activation(unbound_input::ActivationPolicy::Button),
        );
    }
    out
}

impl UiWidget for CopyButtonDesc {
    type State = CopyButtonState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::LeafAction { activation: unbound_input::ActivationPolicy::Button };

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let label_width = if self.show_label && !self.label.is_empty() {
            text_ctx.measure_line(&self.label, 12.0, 400).x
        } else {
            0.0
        };
        let natural_width = if label_width > 0.0 {
            8.0 + COPY_BUTTON_ICON_SIZE + COPY_BUTTON_LABEL_GAP + label_width + 8.0
        } else {
            COPY_BUTTON_VISUAL_SIZE
        };
        Vec2::new(
            self.rect.width().max(natural_width),
            self.rect.height().max(COPY_BUTTON_VISUAL_SIZE),
        )
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        match event {
            WidgetInputEvent::PointerDown { .. } => WidgetReduceOutcome::consumed(),
            WidgetInputEvent::PointerUp { .. } => {
                state.mark_copied();
                WidgetReduceOutcome::with_intent(WidgetIntent::Activate { sub_key: None })
            }
            _ => WidgetReduceOutcome::ignored(),
        }
    }

    fn tick(
        &self,
        state: &mut Self::State,
        dt: f32,
        _policy: unbound_anim::MotionPolicy,
    ) -> WidgetTickOutcome {
        if !state.is_copied() {
            return WidgetTickOutcome::IDLE;
        }
        if !dt.is_finite() || dt <= 0.0 {
            return WidgetTickOutcome {
                repaint: false,
                relayout: false,
                keep_animating: true,
            };
        }
        let dt_ms = ((dt * 1000.0).round().max(1.0)).min(u32::MAX as f32) as u32;
        if state.tick(dt_ms) {
            WidgetTickOutcome::repaint_once()
        } else {
            WidgetTickOutcome {
                repaint: false,
                relayout: false,
                keep_animating: true,
            }
        }
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        desc.copied = self.copied || state.is_copied();
        let label_glyphs = if desc.show_label && !desc.label.is_empty() {
            text_ctx.shape_line_ellipsized(
                &desc.label,
                desc.label_rect(),
                12.0,
                400,
                AlignX::Left,
                AlignY::Middle,
            )
        } else {
            Vec::new()
        };
        emit_copy_button(node, &desc, control, &label_glyphs)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReadOnlyInputState {
    edit: TextEditState,
    copy_button: CopyButtonState,
    dragging: bool,
    pending_clipboard_copy: Option<String>,
}

impl ReadOnlyInputState {
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self {
            edit: TextEditState::with_text(value),
            copy_button: CopyButtonState::new(),
            dragging: false,
            pending_clipboard_copy: None,
        }
    }

    pub fn sync_external_value(&mut self, value: &str) {
        if self.edit.text() != value {
            self.edit.set_text(value);
        }
    }

    #[must_use]
    pub const fn edit(&self) -> &TextEditState {
        &self.edit
    }

    pub fn edit_mut(&mut self) -> &mut TextEditState {
        &mut self.edit
    }

    #[must_use]
    pub const fn is_dragging(&self) -> bool {
        self.dragging
    }

    pub fn set_dragging(&mut self, dragging: bool) {
        self.dragging = dragging;
    }

    pub fn queue_copy_selection_or_all(&mut self) -> String {
        let payload = self
            .edit
            .selected_text()
            .unwrap_or_else(|| self.edit.text())
            .to_owned();
        self.pending_clipboard_copy = Some(payload.clone());
        self.copy_button.mark_copied();
        payload
    }

    pub fn take_pending_clipboard_copy(&mut self) -> Option<String> {
        self.pending_clipboard_copy.take()
    }

    #[must_use]
    pub fn value(&self) -> &str {
        self.edit.text()
    }

    pub fn set_value(&mut self, value: impl Into<String>) {
        self.edit.set_text(value);
    }

    pub fn select_all(&mut self) {
        self.edit.select_all();
    }

    pub fn set_selection(&mut self, start: usize, end: usize) {
        self.edit.set_cursor(start, false);
        self.edit.set_cursor(end, true);
    }

    #[must_use]
    pub fn selected_text(&self) -> Option<&str> {
        self.edit.selected_text()
    }

    pub fn copy_selection_or_all<F>(&mut self, on_copy: F) -> String
    where
        F: FnOnce(&str),
    {
        let payload = self
            .edit
            .selected_text()
            .unwrap_or_else(|| self.edit.text())
            .to_owned();
        self.copy_button.trigger_copy(&payload, on_copy);
        payload
    }

    #[must_use]
    pub const fn copy_button(&self) -> &CopyButtonState {
        &self.copy_button
    }

    pub fn tick(&mut self, dt_ms: u32) -> bool {
        self.copy_button.tick(dt_ms)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReadOnlyInputDesc {
    pub rect: Rect,
    pub value: String,
    pub label: String,
    pub monospace: bool,
    pub show_copy_button: bool,
    pub copied: bool,
    pub elide_mode: Option<ElideMode>,
    pub z: u16,
}

impl ReadOnlyInputDesc {
    #[must_use]
    pub fn value_only(value: impl Into<String>) -> Self {
        Self::new(Rect::ZERO, value)
    }

    #[must_use]
    pub fn new(rect: Rect, value: impl Into<String>) -> Self {
        Self {
            rect,
            value: value.into(),
            label: "Read-only Value".to_owned(),
            monospace: false,
            show_copy_button: true,
            copied: false,
            elide_mode: None,
            z: 20,
        }
    }

    #[must_use]
    pub fn from_state(rect: Rect, state: &ReadOnlyInputState) -> Self {
        Self::new(rect, state.value()).with_copied(state.copy_button().is_copied())
    }

    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    #[must_use]
    pub const fn with_monospace(mut self, monospace: bool) -> Self {
        self.monospace = monospace;
        self
    }

    #[must_use]
    pub const fn with_copy_button(mut self, show: bool) -> Self {
        self.show_copy_button = show;
        self
    }

    #[must_use]
    pub const fn with_copied(mut self, copied: bool) -> Self {
        self.copied = copied;
        self
    }

    #[must_use]
    pub const fn with_elide_mode(mut self, mode: Option<ElideMode>) -> Self {
        self.elide_mode = mode;
        self
    }

    #[must_use]
    pub fn resolved_display_text<F>(&self, measure: F) -> ElideResult
    where
        F: FnMut(&str) -> f32,
    {
        match self.elide_mode {
            Some(mode) => {
                elide_text_with_measure(&self.value, self.text_rect().width(), mode, measure)
            }
            None => ElideResult {
                display: self.value.clone(),
                was_elided: false,
            },
        }
    }

    #[must_use]
    pub fn overflow_tooltip(&self, viewport: Rect, was_elided: bool) -> Option<TooltipDesc> {
        if !was_elided || self.value.is_empty() {
            return None;
        }
        Some(TooltipDesc::labeled(
            self.rect,
            viewport,
            self.value.clone(),
        ))
    }

    #[must_use]
    pub fn copy_button_rect(&self) -> Rect {
        let size = (self.rect.height() - 6.0).clamp(20.0, 28.0);
        Rect::new(
            self.rect.max().x - size - 3.0,
            self.rect.origin.y + (self.rect.height() - size) * 0.5,
            size,
            size,
        )
    }

    #[must_use]
    pub fn text_rect(&self) -> Rect {
        let right_pad = if self.show_copy_button {
            self.copy_button_rect().width() + 10.0
        } else {
            10.0
        };
        Rect::new(
            self.rect.origin.x + 10.0,
            self.rect.origin.y + 4.0,
            (self.rect.width() - 10.0 - right_pad).max(16.0),
            (self.rect.height() - 8.0).max(14.0),
        )
    }
}

#[must_use]
pub fn emit_read_only_input(
    node: u64,
    desc: &ReadOnlyInputDesc,
    state: ControlState,
    text_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let r = desc.rect;
    let z = desc.z;
    let mut primitives = Vec::with_capacity(6 + text_glyphs.len());
    let mut payloads = Vec::with_capacity(2 + text_glyphs.len());

    let (bg_fill, border) = if state.disabled {
        (Token::CONTROL_DISABLED_BG, Token::CONTROL_DISABLED_BORDER)
    } else {
        let fill = if desc.monospace {
            Token::CODE_BG
        } else {
            Token::SURFACE_SUNKEN
        };
        let bdr = if state.focused {
            Token::PRIMARY
        } else if state.phase == PointerPhase::Hovered {
            Token::INPUT_BORDER_HOVER
        } else {
            Token::CONTROL_STROKE
        };
        (fill, bdr)
    };
    primitives.push(outlined(r, TEXT_INPUT_RADIUS, bg_fill, border, 1.0, 0.0, z));

    let copy_r = desc.copy_button_rect();
    let copy_fill = if state.disabled {
        Token::CONTROL_DISABLED_BG
    } else if desc.copied {
        Token::SUCCESS_SOFT
    } else if state.phase == PointerPhase::Pressed {
        Token::CONTROL_PRESSED
    } else if state.phase == PointerPhase::Hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CONTROL_FILL
    };
    let copy_border = if desc.copied {
        Token::SUCCESS
    } else {
        Token::CONTROL_STROKE
    };
    let mut copy_prim = outlined(
        copy_r,
        COPY_CONTROL_RADIUS,
        copy_fill,
        copy_border,
        1.0,
        0.0,
        z + 1,
    );
    let copy_alpha = if desc.show_copy_button { 1.0 } else { 0.0 };
    copy_prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 1, copy_alpha);
    primitives.push(copy_prim);

    let copy_icon_tok = if state.disabled {
        Token::TEXT_DISABLED
    } else if desc.copied {
        Token::SUCCESS
    } else {
        Token::TEXT_PRIMARY
    };
    let copy_icon = if desc.copied {
        FluentIcon::Check
    } else {
        FluentIcon::Copy
    };
    let copy_id = read_only_copy_node(node);
    let icons = vec![
        IconDrawCommand::centered(
            IconSource::fluent(copy_icon),
            copy_r,
            COMPACT_COPY_ICON_SIZE,
            IconRenderOptions::new(copy_icon_tok)
                .with_opacity(copy_alpha)
                .with_disabled(state.disabled)
                .with_z(z + 2),
        )
        .with_motion_slot(copy_check_motion_binding(
            0,
            Some(copy_id),
            desc.copied,
            state.disabled || !desc.show_copy_button,
        )),
    ];

    let mut underline = surface(
        Rect::new(
            r.origin.x + 1.0,
            r.max().y - 2.0,
            (r.width() - 2.0).max(0.0),
            2.0,
        ),
        0.0,
        Token::PRIMARY,
        z + 1,
    );
    underline.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(
        z + 1,
        if state.focused && !state.disabled {
            1.0
        } else {
            0.0
        },
    );
    primitives.push(underline);

    let focus_visual = (state.focus_visible && !state.disabled)
        .then(|| crate::FocusVisualSpec::standard(r, TEXT_INPUT_RADIUS));

    if !text_glyphs.is_empty() {
        let text_tok = if state.disabled {
            Token::TEXT_DISABLED
        } else if desc.monospace {
            Token::CODE_TEXT
        } else {
            Token::TEXT_PRIMARY
        };
        emit_glyphs(text_glyphs, text_tok, z + 3, &mut primitives, &mut payloads);
    }

    let hit = (!state.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(z), r)
            .with_shape(Shape::Rounded {
                radii: [TEXT_INPUT_RADIUS; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Text)
    });

    let a11y = A11yNode::new(Role::TextInput, desc.label.clone(), r)
        .with_value(desc.value.clone())
        .read_only(true)
        .disabled(state.disabled);

    let mut out = WidgetOutput {
        primitives,
        payloads,
        icons,
        hit,
        a11y: Some(a11y),
        focusable: !state.disabled,
        focus_visual,
        ..Default::default()
    };
    if out.focusable {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_shortcut_context(unbound_input::commands::builtin_contexts::TEXT_INPUT),
        );
    }

    if desc.show_copy_button && !state.disabled {
        let builtin = crate::BuiltinWidgetLabels::current();
        let btn_label = if desc.copied {
            builtin.copied
        } else {
            builtin.copy
        };
        out.with_sub_control(
            copy_id,
            HitRegion::new(copy_id, CONTROL_LAYER, u32::from(z) + 1, copy_r)
                .with_cursor(CursorKind::Pointer),
            A11yNode::new(Role::Button, btn_label, copy_r).clickable(),
            true,
        );
    }

    out
}

impl UiWidget for ReadOnlyInputDesc {
    type State = crate::copy_button::ReadOnlyInputState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::TextInput { ime_allowed: false };

    fn claims_pointer_drag(&self) -> bool {
        true
    }

    fn initial_state(&self) -> Self::State {
        crate::copy_button::ReadOnlyInputState::new(self.value.clone())
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let width = if self.rect.width() > 0.0 {
            self.rect.width()
        } else {
            crate::copy_button::READ_ONLY_INPUT_DEFAULT_WIDTH
        };
        Vec2::new(
            width,
            self.rect
                .height()
                .max(unbound_theme::typography::geometry::INPUT_HEIGHT),
        )
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            state.sync_external_value(&self.value);
            let mut desc = self.clone();
            desc.rect = rect;
            let font_size = crate::text_input::TEXT_INPUT_FONT_SIZE;
            let byte_index_at = |x: f32, text: &str| -> usize {
                let text_start_x = desc.text_rect().origin.x;
                let approx_char_w = (font_size * 0.56).max(6.0);
                let rel_x = (x - text_start_x).max(0.0);
                let target_chars = (rel_x / approx_char_w).round() as usize;
                text.char_indices()
                    .nth(target_chars)
                    .map_or(text.len(), |(idx, _)| idx)
            };
            match event {
                WidgetInputEvent::PointerDown {
                    pos,
                    click_count,
                    shift,
                    ..
                } => {
                    if desc.show_copy_button && desc.copy_button_rect().contains_point(*pos) {
                        let _ = state.queue_copy_selection_or_all();
                        state.set_dragging(false);
                        return WidgetReduceOutcome::absorbed();
                    }
                    if !rect.contains_point(*pos) {
                        return WidgetReduceOutcome::ignored();
                    }
                    if *click_count >= 2 {
                        state.select_all();
                        state.set_dragging(false);
                    } else {
                        let idx = byte_index_at(pos.x, state.value());
                        state.edit_mut().set_cursor(idx, *shift);
                        state.set_dragging(true);
                    }
                    true
                }
                WidgetInputEvent::PointerDrag { pos } => {
                    if !state.is_dragging() {
                        return WidgetReduceOutcome::ignored();
                    }
                    let idx = byte_index_at(pos.x, state.value());
                    state.edit_mut().set_cursor(idx, true);
                    true
                }
                WidgetInputEvent::PointerUp { .. } | WidgetInputEvent::PointerCancel => {
                    if state.is_dragging() {
                        state.set_dragging(false);
                        return WidgetReduceOutcome::consumed();
                    }
                    false
                }
                WidgetInputEvent::Command { id, .. } => match id.as_str() {
                    unbound_input::commands::builtin_commands::TEXT_SELECT_ALL => {
                        state.select_all();
                        true
                    }
                    unbound_input::commands::builtin_commands::TEXT_COPY => {
                        let copied = state.queue_copy_selection_or_all();
                        if !copied.is_empty() {
                            return WidgetReduceOutcome::with_intent(WidgetIntent::ClipboardCopy(
                                copied,
                            ));
                        }
                        true
                    }
                    _ => false,
                },
                WidgetInputEvent::KeyDown(chord) => match chord.key {
                    KeyName::Named("ArrowLeft") => {
                        let ev = if chord.ctrl {
                            TextInputEvent::MoveWordLeft {
                                extend: chord.shift,
                            }
                        } else {
                            TextInputEvent::MoveLeft {
                                extend: chord.shift,
                            }
                        };
                        let ti_desc = crate::text_input::TextInputDesc::new(rect).read_only(true);
                        let _ =
                            crate::text_input::reduce_text_input(&ti_desc, state.edit_mut(), &ev);
                        true
                    }
                    KeyName::Named("ArrowRight") => {
                        let ev = if chord.ctrl {
                            TextInputEvent::MoveWordRight {
                                extend: chord.shift,
                            }
                        } else {
                            TextInputEvent::MoveRight {
                                extend: chord.shift,
                            }
                        };
                        let ti_desc = crate::text_input::TextInputDesc::new(rect).read_only(true);
                        let _ =
                            crate::text_input::reduce_text_input(&ti_desc, state.edit_mut(), &ev);
                        true
                    }
                    KeyName::Named("Home") => {
                        let ev = TextInputEvent::Home {
                            extend: chord.shift,
                        };
                        let ti_desc = crate::text_input::TextInputDesc::new(rect).read_only(true);
                        let _ =
                            crate::text_input::reduce_text_input(&ti_desc, state.edit_mut(), &ev);
                        true
                    }
                    KeyName::Named("End") => {
                        let ev = TextInputEvent::End {
                            extend: chord.shift,
                        };
                        let ti_desc = crate::text_input::TextInputDesc::new(rect).read_only(true);
                        let _ =
                            crate::text_input::reduce_text_input(&ti_desc, state.edit_mut(), &ev);
                        true
                    }
                    _ => false,
                },
                _ => false,
            }
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn tick(
        &self,
        state: &mut Self::State,
        dt: f32,
        _policy: unbound_anim::MotionPolicy,
    ) -> WidgetTickOutcome {
        if !state.copy_button().is_copied() {
            return WidgetTickOutcome::IDLE;
        }
        if !dt.is_finite() || dt <= 0.0 {
            return WidgetTickOutcome {
                repaint: false,
                relayout: false,
                keep_animating: true,
            };
        }
        let dt_ms = ((dt * 1000.0).round().max(1.0)).min(u32::MAX as f32) as u32;
        if state.tick(dt_ms) {
            WidgetTickOutcome::repaint_once()
        } else {
            WidgetTickOutcome {
                repaint: false,
                relayout: false,
                keep_animating: true,
            }
        }
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        desc.copied = self.copied || state.copy_button().is_copied();
        let font_size = crate::text_input::TEXT_INPUT_FONT_SIZE;
        let resolved = desc.resolved_display_text(|s| text_ctx.measure_line(s, font_size, 400).x);
        let text_r = desc.text_rect();
        let glyphs = text_ctx.shape_line(
            &resolved.display,
            text_r,
            font_size,
            400,
            AlignX::Left,
            AlignY::Middle,
        );
        let mut out = crate::copy_button::emit_read_only_input(node, &desc, control, &glyphs);
        if !control.disabled
            && let Some((sel_start, sel_end)) = state.edit().selection()
        {
            let full_len = state.value().len().max(1);
            let display_text = &resolved.display;
            let (sel_x0, sel_x1) = if sel_start == 0 && sel_end >= state.value().len() {
                let w = text_ctx
                    .measure_line(display_text, font_size, 400)
                    .x
                    .min(text_r.width());
                (text_r.origin.x, text_r.origin.x + w)
            } else {
                let start_ratio = (sel_start as f32) / (full_len as f32);
                let end_ratio = (sel_end as f32) / (full_len as f32);
                let total_w = text_ctx
                    .measure_line(display_text, font_size, 400)
                    .x
                    .min(text_r.width());
                (
                    text_r.origin.x + total_w * start_ratio,
                    text_r.origin.x + total_w * end_ratio,
                )
            };
            let sel_w = (sel_x1 - sel_x0).max(2.0).min(text_r.width());
            let sel_rect = Rect::new(
                sel_x0,
                text_r.origin.y + 4.0,
                sel_w,
                (text_r.height() - 8.0).max(8.0),
            );
            out.primitives.push(crate::primitive::surface(
                sel_rect,
                2.0,
                unbound_theme::Token::PRIMARY_SOFT,
                desc.z + 2,
            ));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_headless::{FrameBuilder, Harness, NodeKind};

    #[test]
    fn copy_button_transient_feedback_and_reset() {
        let mut st = CopyButtonState::new();
        assert!(!st.is_copied());
        assert_eq!(st.status_label(), "Copy");

        let mut clipboard = String::new();
        st.trigger_copy("sha256:abcdef", |text| clipboard = text.to_owned());
        assert_eq!(clipboard, "sha256:abcdef");
        assert!(st.is_copied());
        assert_eq!(st.status_label(), "Copied");
        assert_eq!(st.copy_count(), 1);

        assert!(!st.tick(1000));
        assert!(st.is_copied());
        assert!(st.tick(500));
        assert!(!st.is_copied());
        assert_eq!(st.status_label(), "Copy");
    }

    #[test]
    fn format_copyable_notice_text_joins_title_and_message_cleanly() {
        assert_eq!(
            format_copyable_notice_text("Warning", "Disk almost full"),
            "Warning\nDisk almost full"
        );
        assert_eq!(format_copyable_notice_text("Only title", ""), "Only title");
        assert_eq!(
            format_copyable_notice_text("", "Only message"),
            "Only message"
        );
        assert_eq!(format_copyable_notice_text("", ""), "");
    }

    #[test]
    fn notice_copy_state_queues_payload_and_resets_after_1500ms() {
        let mut st = NoticeCopyState::new();
        assert!(!st.is_copied());
        assert_eq!(st.take_pending_clipboard_copy(), None);

        let queued = st.queue_copy("Title\nBody");
        assert_eq!(queued, "Title\nBody");
        assert!(st.is_copied());
        assert_eq!(
            st.take_pending_clipboard_copy().as_deref(),
            Some("Title\nBody")
        );
        assert_eq!(st.take_pending_clipboard_copy(), None);

        assert!(!st.tick(1499));
        assert!(st.is_copied());
        assert!(st.tick(1));
        assert!(!st.is_copied());
    }

    #[test]
    fn read_only_input_selection_copy_and_a11y_distinction() {
        let mut st = ReadOnlyInputState::new("vulkan-capture --frame=42");
        st.set_selection(0, 14);
        assert_eq!(st.selected_text(), Some("vulkan-capture"));

        let mut copied = String::new();
        let res = st.copy_selection_or_all(|s| copied = s.to_owned());
        assert_eq!(res, "vulkan-capture");
        assert_eq!(copied, "vulkan-capture");
        assert!(st.copy_button().is_copied());

        let rect = Rect::new(24.0, 24.0, 320.0, 32.0);
        let desc = ReadOnlyInputDesc::from_state(rect, &st).with_monospace(true);
        let out = emit_read_only_input(10, &desc, ControlState::default(), &[]);
        assert!(out.focusable);
        let a11y = out.a11y.as_ref().expect("ReadOnlyInput must emit A11yNode");
        assert!(a11y.read_only);
        assert!(!a11y.disabled);
        assert!(a11y.to_accesskit(&[]).is_read_only());

        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let mut frame = FrameBuilder::new(viewport);
        frame.open(NodeKind::Container, viewport, "Root");
        frame.open(
            NodeKind::Interactive {
                min_size: NodeKind::DEFAULT_MIN_SIZE,
                occluded: false,
            },
            rect,
            "ReadOnlyInput",
        );
        frame.close();
        frame.close();
        assert!(Harness::assert_clean(&frame.build()).is_clean());
    }

    #[test]
    fn copy_button_and_read_only_input_stable_shape() {
        let btn_desc = CopyButtonDesc::new(Rect::new(10.0, 10.0, 80.0, 32.0));
        let btn_base = emit_copy_button(1, &btn_desc, ControlState::default(), &[])
            .primitives
            .len();
        let btn_copied = emit_copy_button(
            1,
            &btn_desc.clone().with_copied(true),
            ControlState::default(),
            &[],
        )
        .primitives
        .len();
        assert_eq!(btn_base, btn_copied);

        let ro_desc = ReadOnlyInputDesc::new(Rect::new(10.0, 50.0, 280.0, 32.0), "0xdeadbeef");
        let ro_base = emit_read_only_input(2, &ro_desc, ControlState::default(), &[])
            .primitives
            .len();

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
                        assert_eq!(
                            emit_copy_button(1, &btn_desc, st, &[]).primitives.len(),
                            btn_base
                        );
                        assert_eq!(
                            emit_read_only_input(2, &ro_desc, st, &[]).primitives.len(),
                            ro_base
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn compact_copy_button_emits_standard_fluent_icons_with_stable_shape() {
        use crate::icon_renderer::IconEmitContext;
        use unbound_gpu::data::PrimType;
        use unbound_icons::IconAtlas;

        let rect = Rect::new(20.0, 16.0, NOTICE_COPY_BUTTON_SIZE, NOTICE_COPY_BUTTON_SIZE);
        let mut atlas = IconAtlas::new();
        let mut resolved_counts = Vec::new();

        for copied in [false, true] {
            for phase in [
                PointerPhase::Idle,
                PointerPhase::Hovered,
                PointerPhase::Pressed,
            ] {
                for focused in [false, true] {
                    for disabled in [false, true] {
                        for selected in [false, true] {
                            let control = ControlState {
                                phase,
                                focused,
                                focus_visible: focused,
                                disabled,
                                selected,
                            };
                            let mut primitives = Vec::new();
                            let mut icons = Vec::new();
                            emit_compact_copy_button(
                                rect,
                                10,
                                copied,
                                control,
                                0.5,
                                &mut primitives,
                                &mut icons,
                            );

                            assert_eq!(primitives.len(), 1);
                            assert_ne!(primitives[0].prim_type(), PrimType::Curve);
                            assert!(primitives[0].opacity() <= 0.501);
                            assert_eq!(icons.len(), 1);
                            let expected_icon = if copied {
                                FluentIcon::Check
                            } else {
                                FluentIcon::Copy
                            };
                            assert_eq!(icons[0].source, IconSource::fluent(expected_icon));
                            assert_eq!(icons[0].rect, rect);
                            assert_eq!(icons[0].options.size, Some(COMPACT_COPY_ICON_SIZE));
                            assert_eq!(icons[0].options.disabled, disabled);
                            assert!((icons[0].options.opacity - 0.5).abs() < 1e-6);

                            let mut out = WidgetOutput {
                                primitives,
                                icons,
                                ..Default::default()
                            };
                            IconEmitContext::new(&mut atlas, 1.0).resolve_widget_output(
                                &mut out,
                                &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
                            );
                            assert_eq!(out.primitives.len(), 2);
                            assert_eq!(out.primitives[1].prim_type(), PrimType::Glyph);
                            resolved_counts.push(out.primitives.len());
                        }
                    }
                }
            }
        }
        assert_eq!(resolved_counts.len(), 48);
        assert!(resolved_counts.windows(2).all(|w| w[0] == w[1]));
    }

    #[test]
    fn card_gutter_contract_keeps_the_text_column_out_of_the_copy_slot() {
        let card = Rect::new(100.0, 40.0, 360.0, 96.0);
        let gutter = copy_gutter_rect(card);
        assert_eq!(gutter.width(), COPY_BUTTON_GUTTER_WIDTH);
        assert_eq!(gutter.max().x, card.max().x);

        let with_copy = copy_text_column_rect(card, false);
        assert_eq!(with_copy.max().x, card.max().x - COPY_BUTTON_TEXT_INSET);
        assert!(
            with_copy.max().x <= gutter.origin.x,
            "text column must stop before the gutter"
        );

        let with_close = copy_text_column_rect(card, true);
        assert_eq!(
            with_close.max().x,
            card.max().x - COPY_BUTTON_TEXT_INSET_WITH_CLOSE
        );

        let visual = copy_visual_rect(card, false, 12.0);
        assert_eq!(visual.size.x, COPY_BUTTON_VISUAL_SIZE);
        assert!(gutter.contains_point(visual.origin));
        let hit = copy_hit_rect(visual);
        assert!(hit.width() >= COPY_BUTTON_HIT_SIZE);
        assert!(hit.height() >= COPY_BUTTON_HIT_SIZE);
    }

    #[test]
    fn labelled_copy_button_reports_icon_gap_text_as_intrinsic_width() {
        let desc = CopyButtonDesc::new(Rect::new(0.0, 0.0, 24.0, 24.0)).with_label("Copy");
        assert!(desc.show_label);
        let label_rect = desc.label_rect();
        assert!(label_rect.origin.x >= 8.0 + COPY_BUTTON_ICON_SIZE + COPY_BUTTON_LABEL_GAP);
        assert_eq!(desc.label, "Copy");
        assert!(!desc.copied);
    }

    #[test]
    fn card_emphasis_raises_icon_contrast_without_adding_primitives() {
        let rect = Rect::new(0.0, 0.0, 24.0, 24.0);
        let rest = CopyButtonDesc::new(rect);
        let emphasized = CopyButtonDesc::new(rect).with_emphasis(CopyButtonEmphasis::HostHover);
        let rest_out = emit_copy_button(1, &rest, ControlState::default(), &[]);
        let emph_out = emit_copy_button(2, &emphasized, ControlState::default(), &[]);
        assert_eq!(rest_out.primitives.len(), emph_out.primitives.len());
        assert_ne!(
            rest_out.primitives[0].fill_token_or_uv,
            emph_out.primitives[0].fill_token_or_uv
        );
        assert_eq!(rest_out.icons.len(), 1);
        assert_eq!(emph_out.icons.len(), 1);
        assert_ne!(
            rest_out.icons[0].options.color,
            emph_out.icons[0].options.color
        );
        assert!(rest_out.hit.is_some());
        assert!(emph_out.hit.is_some());
    }

    #[test]
    fn copy_button_binds_m3_checkmark_draw_and_read_only_stays_animated() {
        use std::time::Instant;
        use unbound_anim::{
            IconMotionEvent, IconMotionState, IconSpringProfile, MotionCategory, MotionPolicy,
        };
        use unbound_icons::{AnimatedIconPreset, IconMotionRig};

        assert_eq!(FluentIcon::Copy.motion_rig(), None);
        assert_eq!(
            FluentIcon::Check.motion_rig(),
            Some(IconMotionRig::Analytic(AnimatedIconPreset::CheckmarkDraw))
        );

        let rect = Rect::new(0.0, 0.0, 32.0, 32.0);
        let normal = emit_copy_button(1, &CopyButtonDesc::new(rect), ControlState::default(), &[]);
        let copied = emit_copy_button(
            1,
            &CopyButtonDesc::new(rect).with_copied(true),
            ControlState::default(),
            &[],
        );
        let disabled = emit_copy_button(
            1,
            &CopyButtonDesc::new(rect),
            ControlState {
                disabled: true,
                ..ControlState::default()
            },
            &[],
        );

        let b_normal = normal.icons[0].motion_slot.expect("copy binding");
        let b_copied = copied.icons[0].motion_slot.expect("copied binding");
        let b_disabled = disabled.icons[0].motion_slot.expect("disabled binding");
        assert_eq!(b_normal.max_tier(), IconMotionTier::M3);
        assert_eq!(
            b_normal.spring_profile,
            Some(IconSpringProfile::SpatialExpressive)
        );
        assert_eq!(b_normal.state_target, Some(0.0));
        assert_eq!(b_copied.state_target, Some(1.0));
        assert!(b_disabled.slot.is_silent());

        let ro_desc = ReadOnlyInputDesc::new(Rect::new(0.0, 0.0, 280.0, 32.0), "token-123");
        let ro_active = emit_read_only_input(20, &ro_desc, ControlState::default(), &[]);
        let ro_disabled = emit_read_only_input(
            20,
            &ro_desc,
            ControlState {
                disabled: true,
                ..ControlState::default()
            },
            &[],
        );
        let ro_b = ro_active.icons[0].motion_slot.expect("read_only copy slot");
        assert_eq!(ro_b.trigger_node, Some(read_only_copy_node(20)));
        assert_eq!(ro_b.max_tier(), IconMotionTier::M3);
        assert!(
            ro_disabled.icons[0]
                .motion_slot
                .expect("disabled ro slot")
                .slot
                .is_silent()
        );

        let mut morph = IconMotionState::new(b_normal.spec);
        let outcome = morph.handle_event(
            IconMotionEvent::StateChange { target: 1.0 },
            Instant::now(),
            MotionPolicy::reduced(),
            MotionCategory::Movement,
        );
        assert!(!outcome.is_animating);
        assert!((outcome.progress - 1.0).abs() < 1e-6);
    }

    #[test]
    fn copy_button_uses_control_hover_and_control_pressed_tokens() {
        let desc = CopyButtonDesc::new(Rect::new(0.0, 0.0, 96.0, 32.0));
        let hovered = emit_copy_button(
            1,
            &desc,
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &[],
        );
        let pressed = emit_copy_button(
            1,
            &desc,
            ControlState {
                phase: PointerPhase::Pressed,
                ..ControlState::default()
            },
            &[],
        );
        assert_eq!(
            hovered.primitives[0].fill_token_or_uv,
            u32::from(Token::CONTROL_HOVER.raw())
        );
        assert_eq!(
            pressed.primitives[0].fill_token_or_uv,
            u32::from(Token::CONTROL_PRESSED.raw())
        );
    }

    #[test]
    fn copy_button_widget_reduce_marks_copied_and_tick_resets_after_1500ms() {
        use unbound_anim::MotionPolicy;
        use unbound_input::PointerButton;

        let rect = Rect::new(0.0, 0.0, 32.0, 32.0);
        let desc = CopyButtonDesc::new(rect);
        let mut state = CopyButtonState::new();
        let ctx = WidgetReduceCtx {
            host_key: 42,
            ..WidgetReduceCtx::default()
        };

        assert_eq!(
            desc.tick(&mut state, 0.016, MotionPolicy::normal()),
            WidgetTickOutcome::IDLE
        );

        let down = desc.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerDown {
                pos: Vec2::new(16.0, 16.0),
                button: PointerButton::Left,
                click_count: 1,
                shift: false,
            },
            &ctx,
        );
        assert_eq!(down, WidgetReduceOutcome::consumed());
        assert!(!down.absorbs_gesture());
        assert!(!state.is_copied());

        let up = desc.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerUp {
                pos: Vec2::new(16.0, 16.0),
                button: PointerButton::Left,
            },
            &ctx,
        );
        assert_eq!(
            up,
            WidgetReduceOutcome::with_intent(WidgetIntent::Activate { sub_key: None })
        );
        assert!(state.is_copied());
        assert_eq!(state.remaining_ms(), COPY_FEEDBACK_DURATION_MS);

        let probe = desc.tick(&mut state, 0.0, MotionPolicy::normal());
        assert!(probe.keep_animating);
        assert!(!probe.repaint);
        assert_eq!(state.remaining_ms(), COPY_FEEDBACK_DURATION_MS);

        let mid = desc.tick(&mut state, 1.0, MotionPolicy::normal());
        assert!(mid.keep_animating);
        assert!(!mid.repaint);
        assert!(state.is_copied());
        assert_eq!(state.remaining_ms(), 500);

        let done = desc.tick(&mut state, 0.5, MotionPolicy::normal());
        assert_eq!(done, WidgetTickOutcome::repaint_once());
        assert!(!state.is_copied());
        assert_eq!(state.remaining_ms(), 0);
    }

    #[test]
    fn copy_button_emit_laid_out_preserves_external_copied_flag() {
        let rect = Rect::new(0.0, 0.0, 32.0, 32.0);
        let desc = CopyButtonDesc::new(rect).with_copied(true);
        let state = CopyButtonState::new();
        assert!(!state.is_copied());

        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 0,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let out = desc.emit_laid_out(77, rect, ControlState::default(), &state, &mut text_ctx);
        assert_eq!(out.icons.len(), 1);
        assert_eq!(out.icons[0].source, IconSource::fluent(FluentIcon::Check));
        assert_eq!(
            out.primitives[0].fill_token_or_uv,
            u32::from(Token::SUCCESS_SOFT.raw())
        );
    }

    fn assert_timed_feedback_ui_widget_contract<W: UiWidget>(
        label: &str,
        widget: &W,
        rect: Rect,
        trigger_events: &[WidgetInputEvent],
        is_feedback_active: impl Fn(&W::State) -> bool,
        timeout_secs: f32,
    ) {
        let mut state = widget.initial_state();
        assert!(
            !is_feedback_active(&state),
            "[{label}] initial feedback state must be idle"
        );
        let idle_tick = widget.tick(&mut state, 1.0 / 60.0, unbound_anim::MotionPolicy::normal());
        assert_eq!(
            idle_tick,
            WidgetTickOutcome::IDLE,
            "[{label}] idle widget must return WidgetTickOutcome::IDLE on tick"
        );

        let ctx = WidgetReduceCtx::default();
        for event in trigger_events {
            let _ = widget.reduce(&mut state, rect, event, &ctx);
        }
        assert!(
            is_feedback_active(&state),
            "[{label}] primary interaction must activate timed feedback state"
        );

        let probe_tick = widget.tick(&mut state, 0.0, unbound_anim::MotionPolicy::normal());
        assert!(
            probe_tick.keep_animating && !probe_tick.repaint,
            "[{label}] zero-dt probe while active must keep_animating without repaint, got {probe_tick:?}"
        );
        assert!(
            is_feedback_active(&state),
            "[{label}] zero-dt probe must not expire active feedback"
        );

        let mid_tick = widget.tick(
            &mut state,
            timeout_secs * 0.4,
            unbound_anim::MotionPolicy::normal(),
        );
        assert!(
            mid_tick.keep_animating,
            "[{label}] mid-duration tick must keep_animating, got {mid_tick:?}"
        );
        assert!(
            is_feedback_active(&state),
            "[{label}] feedback must remain active before timeout elapses"
        );

        let expire_tick = widget.tick(
            &mut state,
            timeout_secs + 0.1,
            unbound_anim::MotionPolicy::normal(),
        );
        assert!(
            !is_feedback_active(&state),
            "[{label}] ticking past timeout must reset feedback back to idle"
        );
        assert!(
            expire_tick.repaint && !expire_tick.keep_animating,
            "[{label}] expiration tick must repaint once and stop animating, got {expire_tick:?}"
        );

        let post_idle_tick =
            widget.tick(&mut state, 1.0 / 60.0, unbound_anim::MotionPolicy::normal());
        assert_eq!(
            post_idle_tick,
            WidgetTickOutcome::IDLE,
            "[{label}] post-expiration tick must settle to WidgetTickOutcome::IDLE"
        );
    }

    #[test]
    fn timed_feedback_ui_widgets_activate_and_reset_via_tick_contract() {
        let timeout_secs = (COPY_FEEDBACK_DURATION_MS as f32) / 1000.0;

        let copy_rect = Rect::new(0.0, 0.0, 96.0, 32.0);
        let copy_center = Vec2::new(48.0, 16.0);
        let copy_desc = CopyButtonDesc::new(copy_rect).with_label("Copy");
        assert_timed_feedback_ui_widget_contract(
            "CopyButtonDesc(click)",
            &copy_desc,
            copy_rect,
            &[
                WidgetInputEvent::PointerDown {
                    pos: copy_center,
                    button: unbound_input::PointerButton::Left,
                    click_count: 1,
                    shift: false,
                },
                WidgetInputEvent::PointerUp {
                    pos: copy_center,
                    button: unbound_input::PointerButton::Left,
                },
            ],
            CopyButtonState::is_copied,
            timeout_secs,
        );

        let ro_rect = Rect::new(0.0, 0.0, 260.0, 32.0);
        let ro_desc = ReadOnlyInputDesc::new(ro_rect, "https://example.invalid/token");
        let ro_btn = ro_desc.copy_button_rect();
        let ro_btn_center = Vec2::new(
            ro_btn.origin.x + ro_btn.width() * 0.5,
            ro_btn.origin.y + ro_btn.height() * 0.5,
        );
        assert_timed_feedback_ui_widget_contract(
            "ReadOnlyInputDesc(copy_button_click)",
            &ro_desc,
            ro_rect,
            &[WidgetInputEvent::PointerDown {
                pos: ro_btn_center,
                button: unbound_input::PointerButton::Left,
                click_count: 1,
                shift: false,
            }],
            |state| state.copy_button().is_copied(),
            timeout_secs,
        );

        assert_timed_feedback_ui_widget_contract(
            "ReadOnlyInputDesc(TEXT_COPY)",
            &ro_desc,
            ro_rect,
            &[WidgetInputEvent::Command {
                id: unbound_input::CommandId(
                    unbound_input::commands::builtin_commands::TEXT_COPY.to_owned(),
                ),
                phase: unbound_input::TriggerPhase::Press,
            }],
            |state| state.copy_button().is_copied(),
            timeout_secs,
        );
    }
}
