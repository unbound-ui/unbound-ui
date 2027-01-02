use crate::ScrollViewConfig;
use accesskit::Role;
use unbound_a11y::{A11yAction, A11yActions, A11yNode, SemanticIntent};
use unbound_abi::{
    Align, Dim, DimUnit, Edges, Justify, LayerTier, NodeCursorIcon, NodeFlags, RawNodeDesc,
};
use unbound_icons::FluentIcon;
use unbound_input::{DefaultActionPolicy, EscapePolicy, FocusCause};
use unbound_math::{Rect, Vec2};
use unbound_text::TextStyle;
use unbound_theme::{OverlayElevationTier, Token};
use unbound_widgets::SurfaceRole;
use unbound_widgets::alert_dialog::{
    DIALOG_BORDER_WIDTH, DIALOG_ICON, DIALOG_PADDING, DIALOG_RADIUS, alert_cancel_node,
    alert_confirm_node,
};
use unbound_widgets::button::{ButtonDesc, ButtonTokens, ButtonVariant};
use unbound_widgets::checkbox::{CheckState, CheckboxDesc};
use unbound_widgets::modal::{MODAL_ACTION_GAP, MODAL_BORDER_WIDTH, MODAL_RADIUS};
use unbound_widgets::overlay::{OverlayEntry, OverlayPaddingPreset};
use unbound_widgets::primitive::{glyphs as emit_glyphs, surface};
use unbound_widgets::shell::IconButtonDesc;
use unbound_widgets::{
    AlignX, AlignY, ControlState, TextCtx, UiWidget, WidgetInputEvent, WidgetOutput,
    WidgetReduceCtx, WidgetReduceOutcome,
};
use unbound_world::NodeId;

pub use unbound_widgets::alert_dialog::{AlertDialogDesc, AlertFocus, ConfirmTone};
pub use unbound_widgets::modal::{ModalDesc, ModalSizePreset};

use crate::i18n::Locale;
use crate::prompt_decisions::{
    PromptDescriptor, PromptSuppressionScope, window_close_dialog_copy,
    window_close_prompt_descriptor,
};
use crate::resizable_popup::{
    DEFAULT_RESIZE_CORNER_SIZE_DP, DEFAULT_RESIZE_EDGE_THICKNESS_DP, ResizableSpec,
    ResizeBehaviorMode, ResizeEdges, ResizeHandle, ResolvedResizeBounds, compute_handle_rects,
};
use crate::{ViewBuilder, mix_key};

pub const DEFAULT_ALERT_DIALOG_WIDTH: f32 = 440.0;
pub const DIALOG_VIEWPORT_INSET: f32 = 32.0;

fn scaled_text_style(style: &TextStyle, scale: f32) -> TextStyle {
    let mut scaled = style.clone();
    scaled.font_size = style.font_size.max(1.0) * scale;
    if scaled.line_height > 0.0 {
        scaled.line_height *= scale;
    }
    scaled.letter_spacing *= scale;
    scaled
}

fn measure_styled_width(text_ctx: &mut TextCtx<'_>, text: &str, style: &TextStyle) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let scale = text_ctx.effective_raster_scale();
    let scaled = scaled_text_style(style, scale);
    let shape_w = text_ctx.engine.shape(text, &scaled).width;
    let laid_out_w = text_ctx
        .engine
        .shape_laid_out(text, &scaled)
        .map_or(0.0, |shaped| shaped.width);
    shape_w.max(laid_out_w) / scale
}

#[must_use]
fn effective_line_height(style: &TextStyle) -> f32 {
    let base = style.font_size.max(1.0);
    if style.line_height > 0.0 {
        style.line_height.max(base)
    } else {
        (base * 1.35).ceil()
    }
}

fn hard_break_segment(
    text_ctx: &mut TextCtx<'_>,
    segment: &str,
    style: &TextStyle,
    max_width: f32,
    out: &mut Vec<String>,
) {
    let mut rest = segment;
    while !rest.is_empty() {
        if measure_styled_width(text_ctx, rest, style) <= max_width {
            out.push(rest.to_owned());
            break;
        }
        let mut boundaries: Vec<usize> = rest
            .char_indices()
            .skip(1)
            .map(|(byte_idx, _)| byte_idx)
            .collect();
        boundaries.push(rest.len());

        let mut low = 0usize;
        let mut high = boundaries.len();
        let mut best = 1usize;
        while low < high {
            let mid = low + (high - low) / 2;
            let count = mid + 1;
            let end_byte = boundaries[mid];
            let candidate = rest.get(..end_byte).unwrap_or(rest);
            if measure_styled_width(text_ctx, candidate, style) <= max_width {
                best = count;
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        let cut_byte = boundaries[best - 1];
        out.push(rest.get(..cut_byte).unwrap_or(rest).to_owned());
        rest = rest.get(cut_byte..).unwrap_or("");
    }
}

#[must_use]
pub fn wrap_text_lines(
    text_ctx: &mut TextCtx<'_>,
    text: &str,
    style: &TextStyle,
    max_width: f32,
) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let limit = if max_width.is_finite() && max_width > 1.0 {
        max_width
    } else {
        1.0
    };
    let scale = text_ctx.effective_raster_scale();
    let scaled = scaled_text_style(style, scale);
    let physical_limit = (limit * scale).max(1.0);
    let mut result = Vec::new();

    for paragraph in text.split('\n') {
        let paragraph = paragraph.strip_suffix('\r').unwrap_or(paragraph);
        if paragraph.is_empty() {
            result.push(String::new());
            continue;
        }
        let wrapped = text_ctx.engine.wrap(paragraph, &scaled, physical_limit);
        if wrapped.lines.is_empty() {
            hard_break_segment(text_ctx, paragraph, style, limit, &mut result);
            continue;
        }
        for line in &wrapped.lines {
            let start = (line.start as usize).min(paragraph.len());
            let end = (line.end as usize).min(paragraph.len()).max(start);
            let slice = paragraph
                .get(start..end)
                .unwrap_or("")
                .trim_end_matches(['\r', '\n']);
            if slice.is_empty() {
                result.push(String::new());
                continue;
            }
            if measure_styled_width(text_ctx, slice, style) <= limit {
                result.push(slice.to_owned());
            } else {
                hard_break_segment(text_ctx, slice, style, limit, &mut result);
            }
        }
    }

    result
}

#[derive(Clone, Debug, PartialEq)]
pub struct WrappedTextDesc {
    pub text: String,
    pub style: TextStyle,
    pub color: Token,
    pub max_width_hint: f32,
    pub z: u16,
}

impl WrappedTextDesc {
    #[must_use]
    pub fn new(
        text: impl Into<String>,
        style: TextStyle,
        color: Token,
        max_width_hint: f32,
    ) -> Self {
        Self {
            text: text.into(),
            style,
            color,
            max_width_hint: max_width_hint.max(1.0),
            z: 705,
        }
    }
}

impl UiWidget for WrappedTextDesc {
    type State = ();

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::Decorative;

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let line_h = effective_line_height(&self.style);
        if self.text.is_empty() {
            return Vec2::new(0.0, line_h);
        }
        let max_w = self.max_width_hint.max(1.0);
        let lines = wrap_text_lines(text_ctx, &self.text, &self.style, max_w);
        let line_count = lines.len().max(1);
        let measured_w = lines
            .iter()
            .map(|line| measure_styled_width(text_ctx, line, &self.style))
            .fold(0.0_f32, f32::max)
            .min(max_w);
        Vec2::new(measured_w.ceil(), (line_count as f32 * line_h).ceil())
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        _control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        if self.text.is_empty() || rect.width() <= 0.0 || rect.height() <= 0.0 {
            return WidgetOutput::default();
        }
        let wrap_w = rect.width().max(1.0);
        let line_h = effective_line_height(&self.style);
        let lines = wrap_text_lines(text_ctx, &self.text, &self.style, wrap_w);
        let mut primitives = Vec::new();
        let mut payloads = Vec::new();
        for (idx, line) in lines.iter().enumerate() {
            if line.is_empty() {
                continue;
            }
            let line_r = Rect::new(
                rect.origin.x,
                rect.origin.y + idx as f32 * line_h,
                wrap_w,
                line_h,
            );
            let quads = text_ctx.shape_line_styled(
                line,
                line_r,
                self.style.font_size.max(1.0),
                self.style.weight,
                self.style.family.as_deref(),
                AlignX::Left,
                AlignY::Middle,
            );
            emit_glyphs(&quads, self.color, self.z, &mut primitives, &mut payloads);
        }
        WidgetOutput {
            primitives,
            payloads,
            a11y: Some(A11yNode::static_text(self.text.clone(), rect)),
            ..Default::default()
        }
    }
}

#[derive(Clone, Debug)]
struct DisabledAwareWidget<W> {
    inner: W,
    disabled: bool,
}

impl<W: UiWidget> UiWidget for DisabledAwareWidget<W> {
    type State = W::State;

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract = W::FOCUS_CONTRACT;

    fn initial_state(&self) -> Self::State {
        self.inner.initial_state()
    }

    fn sync_state(&self, state: &mut Self::State) {
        self.inner.sync_state(state);
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        self.inner.intrinsic_size(text_ctx)
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        if self.disabled {
            return WidgetReduceOutcome::ignored();
        }
        self.inner.reduce(state, rect, event, ctx)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let effective = ControlState {
            disabled: control.disabled || self.disabled,
            ..control
        };
        self.inner
            .emit_laid_out(node, rect, effective, state, text_ctx)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct AlertSeverityBadge {
    severity: AlertDialogSeverity,
    size: f32,
    z: u16,
}

impl UiWidget for AlertSeverityBadge {
    type State = ();

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::Decorative;

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let s = self.size.max(16.0);
        Vec2::new(s, s)
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        _control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let accent = self.severity.accent_token();
        let fg = match self.severity {
            AlertDialogSeverity::Destructive => Token::ON_ERROR,
            AlertDialogSeverity::Info | AlertDialogSeverity::Warning => Token::ON_PRIMARY,
        };
        let cx = rect.origin.x + rect.width() * 0.5;
        let bar_w = 2.0_f32;
        let mut primitives = Vec::with_capacity(3);
        primitives.push(surface(rect, rect.width() * 0.5, accent, self.z));

        match self.severity {
            AlertDialogSeverity::Info => {
                primitives.push(surface(
                    Rect::new(cx - bar_w * 0.5, rect.origin.y + 5.0, bar_w, 2.0),
                    1.0,
                    fg,
                    self.z.saturating_add(1),
                ));
                primitives.push(surface(
                    Rect::new(cx - bar_w * 0.5, rect.origin.y + 9.0, bar_w, 8.0),
                    1.0,
                    fg,
                    self.z.saturating_add(1),
                ));
            }
            AlertDialogSeverity::Warning | AlertDialogSeverity::Destructive => {
                primitives.push(surface(
                    Rect::new(cx - bar_w * 0.5, rect.origin.y + 5.0, bar_w, 8.0),
                    1.0,
                    fg,
                    self.z.saturating_add(1),
                ));
                primitives.push(surface(
                    Rect::new(cx - bar_w * 0.5, rect.max().y - 7.0, bar_w, 2.0),
                    1.0,
                    fg,
                    self.z.saturating_add(1),
                ));
            }
        }

        WidgetOutput {
            primitives,
            ..Default::default()
        }
    }
}

#[must_use]
fn destructive_button_tokens() -> ButtonTokens {
    ButtonTokens {
        fill: Token::ERROR,
        fill_hover: Token::ERROR,
        fill_pressed: Token::ERROR,
        fill_disabled: Token::DISABLED,
        border: Token::ERROR,
        label: Token::ON_ERROR,
        label_disabled: Token::ON_DISABLED,
        focus_ring: Token::FOCUS_RING,
    }
}

fn resolve_single_primary_variant(
    overlay_key: u64,
    action_key: u64,
    requested: ButtonVariant,
    primary_seen: &mut bool,
) -> ButtonVariant {
    if matches!(requested, ButtonVariant::Primary) {
        if *primary_seen {
            tracing::debug!(
                overlay_key,
                action_key,
                "demoted extra Primary CTA to Secondary to enforce single-primary-CTA contract"
            );
            return ButtonVariant::Secondary;
        }
        *primary_seen = true;
    }
    requested
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AlertDialogSeverity {
    #[default]
    Info,
    Warning,
    Destructive,
}

impl AlertDialogSeverity {
    #[must_use]
    pub const fn accent_token(self) -> Token {
        match self {
            Self::Info => Token::PRIMARY,
            Self::Warning => Token::WARNING,
            Self::Destructive => Token::ERROR,
        }
    }

    #[must_use]
    pub const fn confirm_tone(self) -> ConfirmTone {
        match self {
            Self::Destructive => ConfirmTone::Destructive,
            Self::Info | Self::Warning => ConfirmTone::Primary,
        }
    }

    #[must_use]
    pub const fn from_confirm_tone(tone: ConfirmTone) -> Self {
        match tone {
            ConfirmTone::Primary => Self::Info,
            ConfirmTone::Destructive => Self::Destructive,
        }
    }

    #[must_use]
    pub const fn is_destructive(self) -> bool {
        matches!(self, Self::Destructive)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlertDialogAction {
    pub key: u64,
    pub label: String,
    pub disabled: bool,
    pub variant: Option<ButtonVariant>,
}

impl AlertDialogAction {
    #[must_use]
    pub fn new(key: u64, label: impl Into<String>) -> Self {
        Self {
            key,
            label: label.into(),
            disabled: false,
            variant: None,
        }
    }

    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    #[must_use]
    pub const fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = Some(variant);
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlertDialogCheckbox {
    pub key: u64,
    pub label: String,
    pub checked: bool,
    pub disabled: bool,
}

impl AlertDialogCheckbox {
    #[must_use]
    pub fn new(key: u64, label: impl Into<String>, checked: bool) -> Self {
        Self {
            key,
            label: label.into(),
            checked,
            disabled: false,
        }
    }

    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowCloseDialogKeys {
    pub dialog: u64,
    pub cancel: u64,
    pub minimize_to_tray: u64,
    pub exit: u64,
    pub remember_checkbox: Option<u64>,
}

impl WindowCloseDialogKeys {
    #[must_use]
    pub const fn derived(dialog: u64, with_remember_checkbox: bool) -> Self {
        Self {
            dialog,
            cancel: alert_cancel_node(dialog),
            minimize_to_tray: mix_key(dialog, 0x5743_4C53_5F54_5241),
            exit: alert_confirm_node(dialog),
            remember_checkbox: if with_remember_checkbox {
                Some(mix_key(dialog, 0x5743_4C53_5F52_454D))
            } else {
                None
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StandardAlertDialog {
    pub key: u64,
    pub scrim_key: Option<u64>,
    pub card_key: Option<u64>,
    pub title: String,
    pub message: String,
    pub severity: AlertDialogSeverity,
    pub tone: ConfirmTone,
    pub cancel: AlertDialogAction,
    pub secondary: Option<AlertDialogAction>,
    pub confirm: AlertDialogAction,
    pub checkbox: Option<AlertDialogCheckbox>,
    pub suppression_scope: Option<PromptSuppressionScope>,
    pub escape_dismissible: bool,
    pub scrim_dismissible: bool,
    pub max_width: f32,
    pub initial_focus: Option<AlertFocus>,
    pub default_action: Option<DefaultActionPolicy>,
    pub escape_policy: Option<EscapePolicy>,
    pub show_severity_badge: bool,
}

impl StandardAlertDialog {
    #[must_use]
    pub fn new(key: u64, title: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            key,
            scrim_key: None,
            card_key: None,
            title: title.into(),
            message: message.into(),
            severity: AlertDialogSeverity::Info,
            tone: ConfirmTone::Primary,
            cancel: AlertDialogAction::new(alert_cancel_node(key), "Cancel"),
            secondary: None,
            confirm: AlertDialogAction::new(alert_confirm_node(key), "Confirm"),
            checkbox: None,
            suppression_scope: None,
            escape_dismissible: true,
            scrim_dismissible: false,
            max_width: DEFAULT_ALERT_DIALOG_WIDTH,
            initial_focus: None,
            default_action: None,
            escape_policy: None,
            show_severity_badge: true,
        }
    }

    #[must_use]
    pub fn from_desc(key: u64, desc: &AlertDialogDesc) -> Self {
        let mut out = Self::new(key, desc.title.clone(), desc.message.clone())
            .tone(desc.tone)
            .cancel_action(alert_cancel_node(key), desc.cancel_label.clone())
            .confirm_action(alert_confirm_node(key), desc.confirm_label.clone());
        if desc.rect.width() > 0.0 && desc.rect.width().is_finite() {
            out.max_width = desc.rect.width();
        }
        out
    }

    #[must_use]
    pub fn severity(mut self, severity: AlertDialogSeverity) -> Self {
        self.severity = severity;
        self.tone = severity.confirm_tone();
        self
    }

    #[must_use]
    pub fn tone(mut self, tone: ConfirmTone) -> Self {
        self.tone = tone;
        if matches!(tone, ConfirmTone::Destructive) {
            self.severity = AlertDialogSeverity::Destructive;
        } else if matches!(self.severity, AlertDialogSeverity::Destructive) {
            self.severity = AlertDialogSeverity::Info;
        }
        self
    }

    #[must_use]
    pub fn info(self) -> Self {
        self.severity(AlertDialogSeverity::Info)
    }

    #[must_use]
    pub fn warning(self) -> Self {
        self.severity(AlertDialogSeverity::Warning)
    }

    #[must_use]
    pub fn destructive(self) -> Self {
        self.severity(AlertDialogSeverity::Destructive)
    }

    #[must_use]
    pub const fn show_severity_badge(mut self, show: bool) -> Self {
        self.show_severity_badge = show;
        self
    }

    #[must_use]
    pub fn cancel_action(mut self, key: u64, label: impl Into<String>) -> Self {
        self.cancel = AlertDialogAction::new(key, label);
        self
    }

    #[must_use]
    pub fn confirm_action(mut self, key: u64, label: impl Into<String>) -> Self {
        self.confirm = AlertDialogAction::new(key, label);
        self
    }

    #[must_use]
    pub fn secondary_action(mut self, key: u64, label: impl Into<String>) -> Self {
        self.secondary = Some(AlertDialogAction::new(key, label));
        self
    }

    #[must_use]
    pub fn with_actions(mut self, cancel: AlertDialogAction, confirm: AlertDialogAction) -> Self {
        self.cancel = cancel;
        self.confirm = confirm;
        self
    }

    #[must_use]
    pub fn with_secondary_action(mut self, action: AlertDialogAction) -> Self {
        self.secondary = Some(action);
        self
    }

    #[must_use]
    pub fn with_checkbox(mut self, checkbox: AlertDialogCheckbox) -> Self {
        if matches!(
            self.suppression_scope,
            Some(PromptSuppressionScope::NeverSuppress)
        ) {
            self.checkbox = None;
        } else {
            self.checkbox = Some(checkbox);
        }
        self
    }

    #[must_use]
    pub fn checkbox(self, key: u64, label: impl Into<String>, checked: bool) -> Self {
        self.with_checkbox(AlertDialogCheckbox::new(key, label, checked))
    }

    #[must_use]
    pub fn suppression_scope(mut self, scope: PromptSuppressionScope) -> Self {
        self.suppression_scope = Some(scope);
        if scope.is_never_suppress() {
            self.checkbox = None;
        }
        self
    }

    #[must_use]
    pub fn with_prompt_descriptor(self, descriptor: &PromptDescriptor) -> Self {
        self.suppression_scope(descriptor.scope)
    }

    #[must_use]
    pub fn with_suppression_checkbox(
        mut self,
        scope: PromptSuppressionScope,
        key: u64,
        label: impl Into<String>,
        checked: bool,
    ) -> Self {
        self.suppression_scope = Some(scope);
        if scope.allows_suppression() {
            self.checkbox = Some(AlertDialogCheckbox::new(key, label, checked));
        } else {
            self.checkbox = None;
        }
        self
    }

    #[must_use]
    pub fn with_descriptor_checkbox(
        self,
        descriptor: &PromptDescriptor,
        key: u64,
        label: impl Into<String>,
        checked: bool,
    ) -> Self {
        self.with_suppression_checkbox(descriptor.scope, key, label, checked)
    }

    #[must_use]
    pub fn effective_checkbox(&self) -> Option<&AlertDialogCheckbox> {
        if matches!(
            self.suppression_scope,
            Some(PromptSuppressionScope::NeverSuppress)
        ) {
            None
        } else {
            self.checkbox.as_ref()
        }
    }

    #[must_use]
    pub fn window_close_confirm(
        keys: WindowCloseDialogKeys,
        locale: Locale,
        remember_checked: bool,
    ) -> Self {
        let copy = window_close_dialog_copy(locale);
        let desc = window_close_prompt_descriptor();
        let mut dialog = Self::new(keys.dialog, copy.title, copy.message)
            .info()
            .cancel_action(keys.cancel, copy.cancel)
            .secondary_action(keys.minimize_to_tray, copy.minimize_to_tray)
            .confirm_action(keys.exit, copy.exit)
            .initial_focus(AlertFocus::Cancel)
            .escape_dismissible(true)
            .scrim_dismissible(false)
            .with_prompt_descriptor(&desc);
        if let Some(cb_key) = keys.remember_checkbox {
            dialog = dialog.with_descriptor_checkbox(
                &desc,
                cb_key,
                copy.remember_choice,
                remember_checked,
            );
        }
        dialog
    }

    #[must_use]
    pub fn escape_dismissible(mut self, enabled: bool) -> Self {
        self.escape_dismissible = enabled;
        self
    }

    #[must_use]
    pub fn scrim_dismissible(mut self, enabled: bool) -> Self {
        self.scrim_dismissible = enabled;
        self
    }

    #[must_use]
    pub fn scrim_key(mut self, key: u64) -> Self {
        self.scrim_key = Some(key);
        self
    }

    #[must_use]
    pub fn card_key(mut self, key: u64) -> Self {
        self.card_key = Some(key);
        self
    }

    #[must_use]
    pub fn max_width(mut self, width: f32) -> Self {
        self.max_width = width;
        self
    }

    #[must_use]
    pub fn initial_focus(mut self, focus: AlertFocus) -> Self {
        self.initial_focus = Some(focus);
        self
    }

    #[must_use]
    pub fn default_action(mut self, policy: DefaultActionPolicy) -> Self {
        self.default_action = Some(policy);
        self
    }

    #[must_use]
    pub fn escape_policy(mut self, policy: EscapePolicy) -> Self {
        self.escape_policy = Some(policy);
        self.escape_dismissible = matches!(policy, EscapePolicy::Dismiss);
        self
    }

    #[must_use]
    pub const fn resolved_default_action(&self) -> DefaultActionPolicy {
        if self.is_destructive() {
            match self.default_action {
                Some(DefaultActionPolicy::None) => DefaultActionPolicy::None,
                Some(DefaultActionPolicy::CancelSafe(target)) => {
                    DefaultActionPolicy::CancelSafe(target)
                }
                _ => DefaultActionPolicy::CancelSafe(self.cancel.key),
            }
        } else {
            match self.default_action {
                Some(policy) => policy,
                None => DefaultActionPolicy::Confirm(self.confirm.key),
            }
        }
    }

    #[must_use]
    pub const fn resolved_escape_policy(&self) -> EscapePolicy {
        match self.escape_policy {
            Some(policy) => policy,
            None if self.escape_dismissible => EscapePolicy::Dismiss,
            None => EscapePolicy::StrongModal,
        }
    }

    #[must_use]
    pub const fn is_destructive(&self) -> bool {
        self.severity.is_destructive() || matches!(self.tone, ConfirmTone::Destructive)
    }

    #[must_use]
    pub const fn resolved_scrim_key(&self) -> u64 {
        match self.scrim_key {
            Some(k) => k,
            None => mix_key(self.key, 0x414C_5254_5F53_4352),
        }
    }

    #[must_use]
    pub const fn resolved_card_key(&self) -> u64 {
        match self.card_key {
            Some(k) => k,
            None => mix_key(self.key, 0x414C_5254_5F43_4152),
        }
    }

    #[must_use]
    pub const fn resolved_initial_focus(&self) -> AlertFocus {
        if self.is_destructive() {
            AlertFocus::Cancel
        } else if let Some(explicit) = self.initial_focus {
            explicit
        } else {
            AlertFocus::Confirm
        }
    }

    #[must_use]
    pub fn resolved_initial_focus_key(&self) -> Option<u64> {
        if self.is_destructive() {
            if !self.cancel.disabled {
                return Some(self.cancel.key);
            }
            if let Some(sec) = &self.secondary {
                if !sec.disabled {
                    return Some(sec.key);
                }
            }
            return None;
        }
        match self.resolved_initial_focus() {
            AlertFocus::Confirm => {
                if !self.confirm.disabled {
                    Some(self.confirm.key)
                } else if !self.cancel.disabled {
                    Some(self.cancel.key)
                } else {
                    self.secondary
                        .as_ref()
                        .filter(|a| !a.disabled)
                        .map(|a| a.key)
                }
            }
            AlertFocus::Cancel => {
                if !self.cancel.disabled {
                    Some(self.cancel.key)
                } else if let Some(sec) = &self.secondary {
                    if !sec.disabled {
                        Some(sec.key)
                    } else if !self.confirm.disabled {
                        Some(self.confirm.key)
                    } else {
                        None
                    }
                } else if !self.confirm.disabled {
                    Some(self.confirm.key)
                } else {
                    None
                }
            }
        }
    }

    #[must_use]
    pub fn focus_scope(&self) -> Vec<u64> {
        let mut scope = Vec::with_capacity(4);
        if let Some(cb) = self.effective_checkbox() {
            if !cb.disabled {
                scope.push(cb.key);
            }
        }
        if let Some(sec) = &self.secondary {
            if !sec.disabled {
                scope.push(sec.key);
            }
        }
        if !self.cancel.disabled {
            scope.push(self.cancel.key);
        }
        if !self.confirm.disabled {
            scope.push(self.confirm.key);
        }
        scope
    }

    #[must_use]
    pub fn resolve_card_rect(&self, viewport: Vec2) -> Rect {
        let vp_w = viewport.x.max(0.0);
        let vp_h = viewport.y.max(0.0);
        let max_w = (vp_w - DIALOG_VIEWPORT_INSET).max(200.0).min(vp_w.max(0.0));
        let max_h = (vp_h - DIALOG_VIEWPORT_INSET).max(160.0).min(vp_h.max(0.0));
        let w = self.max_width.max(240.0).min(max_w);
        let h = max_h;
        Rect::new((vp_w - w) * 0.5, (vp_h - h) * 0.5, w, h)
    }

    #[must_use]
    pub fn estimate_first_frame_rect(&self, viewport: Vec2) -> Rect {
        let bounds = self.resolve_card_rect(viewport);
        let content_w = (bounds.width() - DIALOG_PADDING * 2.0).max(80.0);
        let title_cpl = ((content_w - DIALOG_ICON - 12.0).max(60.0) / 10.0)
            .floor()
            .max(1.0) as usize;
        let title_lines = self.title.chars().count().max(1).div_ceil(title_cpl);
        let header_h = (title_lines as f32 * 24.0).max(DIALOG_ICON);
        let msg_cpl = (content_w / 8.0).floor().max(1.0) as usize;
        let msg_lines: usize = self
            .message
            .split('\n')
            .map(|line| line.chars().count().max(1).div_ceil(msg_cpl))
            .sum::<usize>()
            .max(1);
        let msg_h = msg_lines as f32 * 20.0;
        let checkbox_h = if self.effective_checkbox().is_some() {
            28.0 + 14.0
        } else {
            0.0
        };
        let estimated_h =
            DIALOG_PADDING * 2.0 + header_h + 14.0 + msg_h + checkbox_h + 14.0 + 1.0 + 14.0 + 36.0;
        let min_h = 140.0_f32.min(bounds.height());
        let h = estimated_h.clamp(min_h, bounds.height());
        Rect::new(
            bounds.origin.x,
            (viewport.y.max(0.0) - h) * 0.5,
            bounds.width(),
            h,
        )
    }
}

const MODAL_ANCHOR_GAP: f32 = 8.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum ModalPlacement {
    #[default]
    Center,
    DockedRight {
        margin: f32,
    },
    DockedLeft {
        margin: f32,
    },
    DockedBottom {
        margin: f32,
    },
    Anchored(Rect),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModalAction {
    pub key: u64,
    pub label: String,
    pub variant: ButtonVariant,
    pub disabled: bool,
    pub destructive: bool,
}

impl ModalAction {
    #[must_use]
    pub fn new(key: u64, label: impl Into<String>) -> Self {
        Self {
            key,
            label: label.into(),
            variant: ButtonVariant::Secondary,
            disabled: false,
            destructive: false,
        }
    }

    #[must_use]
    pub fn primary(key: u64, label: impl Into<String>) -> Self {
        Self::new(key, label).variant(ButtonVariant::Primary)
    }

    #[must_use]
    pub fn secondary(key: u64, label: impl Into<String>) -> Self {
        Self::new(key, label).variant(ButtonVariant::Secondary)
    }

    #[must_use]
    pub fn subtle(key: u64, label: impl Into<String>) -> Self {
        Self::new(key, label).variant(ButtonVariant::Subtle)
    }

    #[must_use]
    pub fn destructive(key: u64, label: impl Into<String>) -> Self {
        Self::primary(key, label).with_destructive(true)
    }

    #[must_use]
    pub const fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    #[must_use]
    pub const fn with_destructive(mut self, destructive: bool) -> Self {
        self.destructive = destructive;
        self
    }
}

type ModalFooterBuilder<'f> = Box<dyn for<'v> FnOnce(&mut ViewBuilder<'v>) + 'f>;

pub struct StandardModalWithFooter<'f> {
    modal: StandardModal,
    footer: ModalFooterBuilder<'f>,
}

pub struct StandardModalSpec<'f> {
    modal: StandardModal,
    footer: Option<ModalFooterBuilder<'f>>,
}

impl From<StandardModal> for StandardModalSpec<'_> {
    fn from(modal: StandardModal) -> Self {
        Self {
            modal,
            footer: None,
        }
    }
}

impl<'f> From<StandardModalWithFooter<'f>> for StandardModalSpec<'f> {
    fn from(value: StandardModalWithFooter<'f>) -> Self {
        Self {
            modal: value.modal,
            footer: Some(value.footer),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StandardModal {
    pub key: u64,
    pub scrim_key: Option<u64>,
    pub card_key: Option<u64>,
    pub close_key: Option<u64>,
    pub size: ModalSizePreset,
    pub custom_width: Option<f32>,
    pub fixed_size: Option<Vec2>,
    pub title: Option<String>,
    pub label: String,
    pub show_close_button: bool,
    pub escape_dismissible: bool,
    pub scrim_dismissible: bool,
    pub content_padding_preset: Option<OverlayPaddingPreset>,
    pub content_gap: f32,
    pub title_bar_height: f32,
    pub focus_scope: Vec<u64>,
    pub placement: ModalPlacement,
    pub default_action: Option<DefaultActionPolicy>,
    pub escape_policy: Option<EscapePolicy>,
    pub resizable: Option<ResizableSpec>,
    pub is_dragging_or_resizing: bool,
    pub actions: Vec<ModalAction>,
    pub surface_role: SurfaceRole,
    pub top_inset: f32,
}

#[derive(Clone, Debug)]
pub(crate) struct PendingResizableModal {
    pub(crate) overlay_key: u64,
    pub(crate) card_node: NodeId,
    pub(crate) placement: ModalPlacement,
    pub(crate) uses_adaptive_height: bool,
    pub(crate) default_min_adaptive_h: f32,
    pub(crate) default_card_bounds: Rect,
    pub(crate) pending_range: (usize, usize),
    pub(crate) mode: ResizeBehaviorMode,
    pub(crate) resize_edges_mask: u8,
    pub(crate) spec: ResizableSpec,
    pub(crate) handles: Vec<(ResizeHandle, u64, NodeId)>,
}

#[derive(Clone, Debug)]
pub(crate) struct RegisteredResizableModal {
    pub(crate) overlay_key: u64,
    pub(crate) mode: ResizeBehaviorMode,
    pub(crate) card_rect: Rect,
    pub(crate) bounds: ResolvedResizeBounds,
    pub(crate) spec: ResizableSpec,
    pub(crate) handles: Vec<(ResizeHandle, u64)>,
}

impl StandardModal {
    #[must_use]
    pub fn new(key: u64, size: ModalSizePreset) -> Self {
        Self {
            key,
            scrim_key: None,
            card_key: None,
            close_key: None,
            size,
            custom_width: None,
            fixed_size: None,
            title: None,
            label: String::new(),
            show_close_button: true,
            escape_dismissible: true,
            scrim_dismissible: true,
            content_padding_preset: None,
            content_gap: 12.0,
            title_bar_height: 44.0,
            focus_scope: Vec::new(),
            placement: ModalPlacement::Center,
            default_action: None,
            escape_policy: None,
            resizable: None,
            is_dragging_or_resizing: false,
            actions: Vec::new(),
            surface_role: SurfaceRole::Dialog,
            top_inset: 0.0,
        }
    }

    #[must_use]
    pub fn from_desc(key: u64, desc: &ModalDesc) -> Self {
        let mut out = Self::new(key, ModalSizePreset::Md).close_button(desc.close_button);
        out.title_bar_height = desc.title_bar_height;
        if !desc.label.is_empty() {
            out.label = desc.label.clone();
            out.title = Some(desc.label.clone());
        }
        if desc.rect.width() > 0.0
            && desc.rect.height() > 0.0
            && desc.rect.width().is_finite()
            && desc.rect.height().is_finite()
        {
            out.fixed_size = Some(Vec2::new(desc.rect.width(), desc.rect.height()));
        }
        out
    }

    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        let title = title.into();
        if self.label.is_empty() {
            self.label = title.clone();
        }
        self.title = Some(title);
        self
    }

    #[must_use]
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    #[must_use]
    pub fn size(mut self, size: ModalSizePreset) -> Self {
        self.size = size;
        self.custom_width = None;
        self.fixed_size = None;
        self
    }

    #[must_use]
    pub fn with_width(mut self, width: f32) -> Self {
        self.custom_width = Some(width);
        self.fixed_size = None;
        self
    }

    #[must_use]
    pub fn fixed_size(mut self, width: f32, height: f32) -> Self {
        self.fixed_size = Some(Vec2::new(width, height));
        self.custom_width = None;
        self
    }

    #[must_use]
    pub const fn uses_adaptive_height(&self) -> bool {
        if self.fixed_size.is_some() {
            return false;
        }
        if !matches!(self.placement, ModalPlacement::Center) {
            return false;
        }
        self.custom_width.is_some() || self.size.is_adaptive_height()
    }

    #[must_use]
    pub fn close_button(mut self, show: bool) -> Self {
        self.show_close_button = show;
        self
    }

    #[must_use]
    pub fn close_key(mut self, key: u64) -> Self {
        self.close_key = Some(key);
        self
    }

    #[must_use]
    pub fn scrim_key(mut self, key: u64) -> Self {
        self.scrim_key = Some(key);
        self
    }

    #[must_use]
    pub fn card_key(mut self, key: u64) -> Self {
        self.card_key = Some(key);
        self
    }

    #[must_use]
    pub fn escape_dismissible(mut self, enabled: bool) -> Self {
        self.escape_dismissible = enabled;
        self
    }

    #[must_use]
    pub fn scrim_dismissible(mut self, enabled: bool) -> Self {
        self.scrim_dismissible = enabled;
        self
    }

    #[must_use]
    pub fn top_inset(mut self, inset: f32) -> Self {
        self.top_inset = if inset.is_finite() {
            inset.max(0.0)
        } else {
            0.0
        };
        self
    }

    #[must_use]
    pub const fn content_padding_preset(mut self, preset: OverlayPaddingPreset) -> Self {
        self.content_padding_preset = Some(preset);
        self
    }

    #[must_use]
    pub const fn resolved_content_padding(&self) -> Edges {
        match self.content_padding_preset {
            Some(preset) => preset.to_edges(),
            None => OverlayPaddingPreset::Comfortable.to_edges(),
        }
    }

    #[must_use]
    pub fn content_gap(mut self, gap: f32) -> Self {
        self.content_gap = gap;
        self
    }

    #[must_use]
    pub fn actions(mut self, actions: impl Into<Vec<ModalAction>>) -> Self {
        self.actions = actions.into();
        self
    }

    #[must_use]
    pub fn action(mut self, action: ModalAction) -> Self {
        self.actions.push(action);
        self
    }

    #[must_use]
    pub fn footer<'f>(
        self,
        build_footer: impl for<'v> FnOnce(&mut ViewBuilder<'v>) + 'f,
    ) -> StandardModalWithFooter<'f> {
        StandardModalWithFooter {
            modal: self,
            footer: Box::new(build_footer),
        }
    }

    #[must_use]
    pub fn focus_scope(mut self, scope: Vec<u64>) -> Self {
        self.focus_scope = scope;
        self
    }

    #[must_use]
    pub fn placement(mut self, placement: ModalPlacement) -> Self {
        self.placement = placement;
        self
    }

    #[must_use]
    pub fn docked_left(mut self, margin: f32) -> Self {
        self.placement = ModalPlacement::DockedLeft { margin };
        self
    }

    #[must_use]
    pub fn docked_right(mut self, margin: f32) -> Self {
        self.placement = ModalPlacement::DockedRight { margin };
        self
    }

    #[must_use]
    pub fn drawer_left(scrim_key: u64, drawer_key: u64, width: f32) -> Self {
        Self::drawer_on_side(
            scrim_key,
            drawer_key,
            width,
            ModalPlacement::DockedLeft { margin: 0.0 },
        )
    }

    #[must_use]
    pub fn drawer_right(scrim_key: u64, drawer_key: u64, width: f32) -> Self {
        Self::drawer_on_side(
            scrim_key,
            drawer_key,
            width,
            ModalPlacement::DockedRight { margin: 0.0 },
        )
    }

    fn drawer_on_side(
        scrim_key: u64,
        drawer_key: u64,
        width: f32,
        placement: ModalPlacement,
    ) -> Self {
        let mut cfg = Self::new(scrim_key, ModalSizePreset::Sm)
            .scrim_key(scrim_key)
            .card_key(drawer_key)
            .with_width(width)
            .placement(placement)
            .close_button(false)
            .scrim_dismissible(true)
            .escape_policy(EscapePolicy::Dismiss)
            .default_action(DefaultActionPolicy::None)
            .content_padding_preset(OverlayPaddingPreset::Comfortable)
            .label("Drawer");
        cfg.surface_role = SurfaceRole::Panel;
        cfg
    }

    #[must_use]
    pub fn anchored(mut self, anchor: Rect) -> Self {
        self.placement = ModalPlacement::Anchored(anchor);
        self
    }

    #[must_use]
    pub const fn resolved_scrim_key(&self) -> u64 {
        match self.scrim_key {
            Some(k) => k,
            None => mix_key(self.key, 0x4D4F_4441_4C5F_5343),
        }
    }

    #[must_use]
    pub fn default_action(mut self, policy: DefaultActionPolicy) -> Self {
        self.default_action = Some(policy);
        self
    }

    #[must_use]
    pub fn escape_policy(mut self, policy: EscapePolicy) -> Self {
        self.escape_policy = Some(policy);
        self.escape_dismissible = matches!(policy, EscapePolicy::Dismiss);
        self
    }

    #[must_use]
    pub const fn resolved_default_action(&self) -> DefaultActionPolicy {
        match self.default_action {
            Some(policy) => policy,
            None => DefaultActionPolicy::None,
        }
    }

    #[must_use]
    pub const fn resolved_escape_policy(&self) -> EscapePolicy {
        match self.escape_policy {
            Some(policy) => policy,
            None if self.escape_dismissible => EscapePolicy::Dismiss,
            None => EscapePolicy::StrongModal,
        }
    }

    #[must_use]
    pub const fn resolved_card_key(&self) -> u64 {
        match self.card_key {
            Some(k) => k,
            None => mix_key(self.key, 0x4D4F_4441_4C5F_4344),
        }
    }

    #[must_use]
    pub const fn resolved_close_key(&self) -> u64 {
        match self.close_key {
            Some(k) => k,
            None => mix_key(self.key, 0x4D4F_4441_4C5F_434C),
        }
    }

    #[must_use]
    pub fn with_resizable(mut self, spec: ResizableSpec) -> Self {
        self.resizable = Some(spec);
        self
    }

    #[must_use]
    pub fn dragging_or_resizing(mut self, active: bool) -> Self {
        self.is_dragging_or_resizing = active;
        self
    }

    #[must_use]
    pub const fn resize_behavior_mode(&self) -> ResizeBehaviorMode {
        match self.placement {
            ModalPlacement::Center => ResizeBehaviorMode::SymmetricCenter,
            ModalPlacement::DockedRight { .. }
            | ModalPlacement::DockedLeft { .. }
            | ModalPlacement::DockedBottom { .. }
            | ModalPlacement::Anchored(_) => ResizeBehaviorMode::SingleEdge,
        }
    }

    #[must_use]
    pub const fn resolve_resize_edges_mask(&self) -> u8 {
        let Some(spec) = &self.resizable else {
            return 0;
        };
        match spec.edges {
            ResizeEdges::Mask(bits) => bits,
            ResizeEdges::AutoFromPlacement => match self.placement {
                ModalPlacement::Center => 0xFF,
                ModalPlacement::DockedRight { .. } => {
                    ResizeHandle::Left.bit()
                        | ResizeHandle::Top.bit()
                        | ResizeHandle::Bottom.bit()
                        | ResizeHandle::TopLeft.bit()
                        | ResizeHandle::BottomLeft.bit()
                }
                ModalPlacement::DockedLeft { .. } => {
                    ResizeHandle::Right.bit()
                        | ResizeHandle::Top.bit()
                        | ResizeHandle::Bottom.bit()
                        | ResizeHandle::TopRight.bit()
                        | ResizeHandle::BottomRight.bit()
                }
                ModalPlacement::DockedBottom { .. } => {
                    ResizeHandle::Top.bit()
                        | ResizeHandle::Left.bit()
                        | ResizeHandle::Right.bit()
                        | ResizeHandle::TopLeft.bit()
                        | ResizeHandle::TopRight.bit()
                }
                ModalPlacement::Anchored(_) => 0xFF,
            },
        }
    }

    #[must_use]
    pub fn estimate_first_frame_rect(&self, viewport: Vec2) -> Rect {
        let bounds = self.resolve_card_rect(viewport);
        if !self.uses_adaptive_height() {
            return bounds;
        }
        let est_h = (bounds.width() * 0.75)
            .clamp(240.0, 560.0)
            .min(bounds.height());
        let vp_h = viewport.y.max(0.0);
        Rect::new(
            bounds.origin.x,
            ((vp_h - est_h) * 0.5).max(0.0),
            bounds.width(),
            est_h,
        )
    }

    #[must_use]
    pub fn resolve_card_rect(&self, viewport: Vec2) -> Rect {
        self.resolve_card_rect_with_desired_size(viewport, None)
    }

    #[must_use]
    pub fn resolve_card_rect_with_desired_size(
        &self,
        viewport: Vec2,
        desired_size: Option<crate::persistence::AxisDesiredSize>,
    ) -> Rect {
        let vp_w = viewport.x.max(0.0);
        let vp_h = viewport.y.max(0.0);
        let vp_rect = Rect::new(0.0, 0.0, vp_w, vp_h);
        let safe_max_w = (vp_w - DIALOG_VIEWPORT_INSET).max(200.0).min(vp_w.max(0.0));
        let safe_max_h = (vp_h - DIALOG_VIEWPORT_INSET).max(160.0).min(vp_h.max(0.0));
        let default_centered = if let Some(fixed) = self.fixed_size {
            let w = fixed.x.max(200.0).min(safe_max_w);
            let h = fixed.y.max(160.0).min(safe_max_h);
            Rect::new((vp_w - w) * 0.5, (vp_h - h) * 0.5, w, h)
        } else if let Some(custom_w) = self.custom_width {
            let w = custom_w.max(200.0).min(safe_max_w);
            let h = safe_max_h;
            Rect::new((vp_w - w) * 0.5, (vp_h - h) * 0.5, w, h)
        } else {
            self.size.resolve_centered_rect(vp_rect)
        };
        let centered = if let (Some(desired), Some(spec)) = (desired_size, &self.resizable) {
            let bounds = crate::resizable_popup::ResolvedResizeBounds::from_viewport(
                spec,
                default_centered.size,
                viewport,
                DIALOG_VIEWPORT_INSET * 0.5,
            );
            let clamped = spec.resolve_effective_size(desired, bounds);
            let w = clamped.width.unwrap_or(default_centered.width());
            let h = clamped.height.unwrap_or(default_centered.height());
            Rect::new((vp_w - w) * 0.5, (vp_h - h) * 0.5, w, h)
        } else {
            default_centered
        };
        let w = centered.width();
        let h = centered.height();

        match self.placement {
            ModalPlacement::Center => centered,
            ModalPlacement::DockedRight { margin } => {
                let safe_margin = if margin.is_finite() {
                    margin.max(0.0)
                } else {
                    0.0
                };
                let safe_top = if self.top_inset.is_finite() {
                    self.top_inset.max(0.0)
                } else {
                    0.0
                };
                let x = (vp_w - w - safe_margin).max(0.0);
                let avail_h = (vp_h - safe_top).max(120.0);
                let eff_h = h.min(avail_h);
                let y = safe_top + ((avail_h - eff_h) * 0.5).max(0.0);
                Rect::new(x, y, w, eff_h)
            }
            ModalPlacement::DockedLeft { margin } => {
                let safe_margin = if margin.is_finite() {
                    margin.max(0.0)
                } else {
                    0.0
                };
                let safe_top = if self.top_inset.is_finite() {
                    self.top_inset.max(0.0)
                } else {
                    0.0
                };
                let max_x = (vp_w - w).max(0.0);
                let x = safe_margin.min(max_x);
                let avail_h = (vp_h - safe_top).max(120.0);
                let eff_h = h.min(avail_h);
                let y = safe_top + ((avail_h - eff_h) * 0.5).max(0.0);
                Rect::new(x, y, w, eff_h)
            }
            ModalPlacement::DockedBottom { margin } => {
                let safe_margin = if margin.is_finite() {
                    margin.max(0.0)
                } else {
                    0.0
                };
                let x = ((vp_w - w) * 0.5).max(0.0);
                let y = (vp_h - h - safe_margin).max(0.0);
                Rect::new(x, y, w, h)
            }
            ModalPlacement::Anchored(anchor) => {
                let inset = DIALOG_VIEWPORT_INSET * 0.5;
                let min_x = inset.min((vp_w - w).max(0.0));
                let max_x = (vp_w - inset - w).max(min_x);
                let anchor_x = if anchor.origin.x.is_finite() {
                    anchor.origin.x
                } else {
                    min_x
                };
                let x = anchor_x.clamp(min_x, max_x);

                let min_y = inset.min((vp_h - h).max(0.0));
                let max_y = (vp_h - inset - h).max(min_y);
                let anchor_top = if anchor.origin.y.is_finite() {
                    anchor.origin.y
                } else {
                    min_y
                };
                let anchor_bottom = {
                    let b = anchor.max().y;
                    if b.is_finite() { b } else { anchor_top }
                };
                let below_y = anchor_bottom + MODAL_ANCHOR_GAP;
                let raw_y = if below_y + h <= vp_h - inset {
                    below_y
                } else {
                    anchor_top - MODAL_ANCHOR_GAP - h
                };
                let y = if raw_y.is_finite() {
                    raw_y.clamp(min_y, max_y)
                } else {
                    min_y
                };
                Rect::new(x, y, w, h)
            }
        }
    }

    #[must_use]
    pub fn to_modal_desc(&self, viewport: Vec2) -> ModalDesc {
        let mut desc = ModalDesc::new(self.resolve_card_rect(viewport));
        let a11y_label = if !self.label.is_empty() {
            self.label.clone()
        } else {
            self.title.clone().unwrap_or_default()
        };
        desc.label = a11y_label;
        desc.radius = MODAL_RADIUS;
        desc.backdrop_blur = 0.0;
        desc.close_button = self.show_close_button;
        desc.title_bar_height = self.title_bar_height;
        desc
    }
}

struct ModalScrimSpec {
    overlay_key: u64,
    scrim_key: u64,
    card_rect: Rect,
    scoped_focus: Vec<u64>,
    initial_focus_key: Option<u64>,
    escape_dismissible: bool,
    escape_policy: EscapePolicy,
    default_action: DefaultActionPolicy,
    scrim_dismissible: bool,
    center_children: bool,
}

impl<'a> ViewBuilder<'a> {
    fn open_modal_scrim_layer(
        &mut self,
        spec: ModalScrimSpec,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        let effective_key = self.scoped_key(spec.overlay_key);
        self.declared_overlays.insert(effective_key);
        if self.overlays.is_dismissed(effective_key) {
            return self.world.root();
        }

        let was_open = self.overlays.stack().contains(effective_key);
        let modal_scope_id = unbound_input::ScopeId::from_raw(effective_key);
        let scoped_default_action = match spec.default_action {
            DefaultActionPolicy::Confirm(target) => {
                DefaultActionPolicy::Confirm(self.scoped_key(target))
            }
            DefaultActionPolicy::CancelSafe(target) => {
                DefaultActionPolicy::CancelSafe(self.scoped_key(target))
            }
            DefaultActionPolicy::None => DefaultActionPolicy::None,
        };
        let entry = OverlayEntry::modal(effective_key, spec.card_rect, modal_scope_id)
            .with_default_action(scoped_default_action)
            .with_escape_policy(spec.escape_policy);
        let _ = self.overlays.open_declared_with_escape_policy(
            entry,
            spec.escape_dismissible,
            spec.escape_policy,
            self.focus,
        );

        if let Some(init_key) = spec.initial_focus_key {
            let current_in_scope = self.focus.focused().is_some_and(|focused| {
                spec.scoped_focus.contains(&focused.raw())
                    || self
                        .focus
                        .is_focus_within(self.collector.focus_tree(), modal_scope_id)
            });
            if !was_open || !current_in_scope {
                let scoped_init = self.scoped_key(init_key);
                self.focus.request_focus(
                    unbound_input::FocusId::new(scoped_init),
                    FocusCause::Programmatic,
                );
            }
        }

        let vp = self.ctx.viewport;
        let modal_z = self.resolve_modal_z_index(effective_key);
        let mut scrim_desc = RawNodeDesc::container()
            .absolute()
            .size(vp.x, vp.y)
            .z_index(unbound_abi::LayerDepth::from_packed(unbound_abi::PackedZ(
                modal_z,
            )))
            .portal_root()
            .fill_token(u32::from(Token::SCRIM.raw()));
        if spec.center_children {
            scrim_desc = scrim_desc.align(Align::Center).justify(Justify::Center);
        }
        if spec.scrim_dismissible {
            scrim_desc = scrim_desc
                .flags(NodeFlags::INTERACTIVE)
                .cursor_icon(NodeCursorIcon::Default);
        }

        let scoped_scrim_key = self.scoped_key(spec.scrim_key);
        if scoped_scrim_key != effective_key {
            self.collector
                .hit_owners
                .push((scoped_scrim_key, effective_key));
        }
        let scope = unbound_input::FocusScope::new(modal_scope_id)
            .with_navigation(unbound_input::TabNavigationMode::Cycle);
        self.focus_scope_unscoped(scope, |vb| {
            if spec.scrim_dismissible {
                let scrim_intent = SemanticIntent::new(Role::Button, "Dismiss dialog")
                    .with_actions(A11yActions::single(A11yAction::Click));
                vb.container_semantic(spec.scrim_key, scrim_desc, scrim_intent, build);
            } else {
                vb.container(spec.scrim_key, scrim_desc, build);
            }
        });
        self.node_keys
            .get(&self.scoped_key(spec.scrim_key))
            .copied()
            .unwrap_or_else(|| self.world.root())
    }

    #[expect(clippy::too_many_arguments)]
    pub(crate) fn insert_modal_card_surface_chrome(
        &mut self,
        surface_insert_idx: usize,
        card_node: NodeId,
        effective_card_key: u64,
        role: SurfaceRole,
        radius: f32,
        elevation: OverlayElevationTier,
        border_width: f32,
        surface_override: Option<unbound_widgets::SurfaceOverride>,
    ) -> u16 {
        let card_z = self.z_base.saturating_add(2);
        let chrome = unbound_widgets::SurfaceChrome::new(role, Rect::ZERO, card_z)
            .with_node(effective_card_key)
            .with_radius(radius)
            .with_elevation(elevation)
            .with_border_width(border_width)
            .with_override_opt(surface_override);
        let mut insert_at = surface_insert_idx.min(self.pending.len());
        while insert_at < self.pending.len()
            && self.pending[insert_at].key == effective_card_key
            && matches!(
                self.pending[insert_at].spec,
                crate::WidgetSpec::InteractiveHit { .. }
            )
        {
            insert_at += 1;
        }
        self.pending.insert(
            insert_at,
            crate::PendingWidget {
                key: effective_card_key,
                node: card_node,
                spec: crate::WidgetSpec::SurfaceChrome(chrome),
                z_base: card_z,
                depth_z: crate::container_depth_z_offset(card_z, 0),
            },
        );
        card_z
    }

    fn resolve_wrapped_max_width(&self, key: u64) -> f32 {
        let mut pad_x = 0.0_f32;
        let mut scale_x = 1.0_f32;
        let mut ancestor_limit: Option<f32> = None;
        let mut cur = self.parent;
        let mut hops = 0usize;

        while hops < 64 {
            let Some(node) = self.world.get(cur) else {
                break;
            };
            pad_x += node.desc.padding.left.max(0.0)
                + node.desc.padding.right.max(0.0)
                + node.desc.border_width.max(0.0) * 2.0;

            let unit = DimUnit::from_u8(node.desc.width.unit);
            if unit == DimUnit::Px
                && node.desc.width.value.is_finite()
                && node.desc.width.value > 0.0
            {
                let inner = (node.desc.width.value * scale_x - pad_x).max(1.0);
                ancestor_limit = Some(ancestor_limit.map_or(inner, |prev| prev.min(inner)));
                break;
            }
            if unit == DimUnit::Percent
                && node.desc.width.value.is_finite()
                && node.desc.width.value > 0.0
            {
                scale_x *= (node.desc.width.value / 100.0).clamp(0.0, 1.0);
            }

            let max_unit = DimUnit::from_u8(node.desc.max_width.unit);
            if max_unit == DimUnit::Px
                && node.desc.max_width.value.is_finite()
                && node.desc.max_width.value > 0.0
            {
                let inner = (node.desc.max_width.value * scale_x - pad_x).max(1.0);
                ancestor_limit = Some(ancestor_limit.map_or(inner, |prev| prev.min(inner)));
            }

            if node.parent == cur {
                break;
            }
            cur = node.parent;
            hops += 1;
        }

        let fallback =
            ancestor_limit.unwrap_or_else(|| (self.ctx.viewport.x * scale_x - pad_x).max(1.0));
        let prev_w = self
            .widget_rect(key)
            .map(|r| r.width())
            .filter(|w| w.is_finite() && *w > 1.0);

        match (prev_w, ancestor_limit) {
            (Some(pw), Some(al)) => pw.min(al).max(1.0),
            (Some(pw), None) => pw.max(1.0),
            (None, _) => fallback.max(1.0),
        }
    }

    pub fn text_wrapped_with(
        &mut self,
        key: u64,
        text: impl Into<String>,
        style: TextStyle,
        color: Token,
    ) -> NodeId {
        let text = text.into();
        let max_width_hint = self.resolve_wrapped_max_width(key);
        let mut desc = RawNodeDesc::container()
            .key(key)
            .width(Dim::percent(100.0))
            .flags(NodeFlags::WRAP);
        desc.min_width = Dim::px(0.0);
        desc.flex_shrink = 0.0;
        let widget = WrappedTextDesc::new(text.clone(), style, color, max_width_hint);
        let node = self.add_with_layout(key, desc, widget);
        self.world.set_text(node, text);
        node
    }

    pub fn text_wrapped(
        &mut self,
        key: u64,
        text: impl Into<String>,
        size: f32,
        weight: u16,
    ) -> NodeId {
        let mut style = TextStyle::sized(size);
        style.weight = weight;
        self.text_wrapped_with(key, text, style, Token::TEXT_PRIMARY)
    }

    pub fn text_wrapped_muted(&mut self, key: u64, text: impl Into<String>, size: f32) -> NodeId {
        let style = TextStyle::sized(size);
        self.text_wrapped_with(key, text, style, Token::TEXT_SECONDARY)
    }

    pub fn alert_dialog(&mut self, mut dialog: StandardAlertDialog) -> NodeId {
        let builtin = unbound_widgets::BuiltinWidgetLabels::for_locale(self.ctx.locale);
        if dialog.cancel.label == "Cancel" {
            dialog.cancel.label = builtin.cancel.to_owned();
        }
        if dialog.confirm.label == "Confirm" {
            dialog.confirm.label = builtin.confirm.to_owned();
        }
        let card_bounds = dialog.resolve_card_rect(self.ctx.viewport);
        let raw_scope = dialog.focus_scope();
        let scoped_focus: Vec<u64> = raw_scope.iter().map(|&k| self.scoped_key(k)).collect();
        let card_key = dialog.resolved_card_key();
        let effective_card_rect = self
            .widget_rect(card_key)
            .filter(|r| {
                r.width() > 0.0
                    && r.height() > 0.0
                    && r.max().x <= self.ctx.viewport.x + 0.5
                    && r.max().y <= self.ctx.viewport.y + 0.5
            })
            .unwrap_or_else(|| dialog.estimate_first_frame_rect(self.ctx.viewport));
        let is_destructive = dialog.is_destructive();
        let spec = ModalScrimSpec {
            overlay_key: dialog.key,
            scrim_key: dialog.resolved_scrim_key(),
            card_rect: effective_card_rect,
            scoped_focus,
            initial_focus_key: dialog.resolved_initial_focus_key(),
            escape_dismissible: dialog.escape_dismissible,
            escape_policy: dialog.resolved_escape_policy(),
            default_action: dialog.resolved_default_action(),
            scrim_dismissible: dialog.scrim_dismissible,
            center_children: true,
        };

        self.open_modal_scrim_layer(spec, |overlay| {
            let mut card_desc = RawNodeDesc::container()
                .column()
                .width(Dim::px(card_bounds.width()))
                .height(Dim::AUTO)
                .padding(Edges::ZERO)
                .gap(0.0)
                .radius(DIALOG_RADIUS)
                .flags(NodeFlags::CLIP | NodeFlags::INTERACTIVE)
                .stop_pointer_bubble()
                .cursor_icon(NodeCursorIcon::Default);
            card_desc.min_height = Dim::px(140.0_f32.min(card_bounds.height()));
            card_desc.max_height = Dim::px(card_bounds.height());
            let surface_insert_idx = overlay.pending.len();
            let effective_card_key = overlay.scoped_key(card_key);

            let card_node = overlay.container(card_key, card_desc, |card| {
                let mut content_desc = RawNodeDesc::container()
                    .column()
                    .width(Dim::percent(100.0))
                    .padding(Edges::all(DIALOG_PADDING))
                    .gap(14.0)
                    .flags(NodeFlags::CLIP);
                content_desc.flex_shrink = 1.0;
                content_desc.min_height = Dim::px(0.0);
                card.container(mix_key(dialog.key, 9), content_desc, |content| {
                    let mut header_desc = RawNodeDesc::container()
                        .row()
                        .width(Dim::percent(100.0))
                        .align(Align::Center)
                        .gap(12.0);
                    header_desc.flex_shrink = 0.0;
                    content.container(mix_key(dialog.key, 1), header_desc, |hdr| {
                        if dialog.show_severity_badge {
                            hdr.add(
                                mix_key(dialog.key, 2),
                                AlertSeverityBadge {
                                    severity: dialog.severity,
                                    size: DIALOG_ICON,
                                    z: 706,
                                },
                            );
                        }
                        hdr.col_grow(mix_key(dialog.key, 3), 0.0, |title_col| {
                            title_col.text_wrapped(
                                mix_key(dialog.key, 4),
                                dialog.title.as_str(),
                                17.0,
                                600,
                            );
                        });
                    });

                    let body_scroll_desc =
                        RawNodeDesc::container().column().width(Dim::percent(100.0));
                    content.scroll_view(
                        mix_key(dialog.key, 5),
                        ScrollViewConfig::vertical()
                            .layout(body_scroll_desc)
                            .adaptive(true)
                            .persistence(unbound_widgets::ScrollPersistence::Ephemeral),
                        |body| {
                            body.text_wrapped_muted(
                                mix_key(dialog.key, 6),
                                dialog.message.as_str(),
                                14.0,
                            );
                        },
                    );

                    if let Some(cb) = dialog.effective_checkbox() {
                        let cb_desc = CheckboxDesc::new(Rect::ZERO, cb.label.as_str()).with_state(
                            if cb.checked {
                                CheckState::Checked
                            } else {
                                CheckState::Unchecked
                            },
                        );
                        if cb.disabled {
                            content.add(
                                cb.key,
                                DisabledAwareWidget {
                                    inner: cb_desc,
                                    disabled: true,
                                },
                            );
                        } else {
                            content.checkbox(cb.key, cb_desc);
                        }
                    }
                });

                let mut div_desc = RawNodeDesc::container()
                    .width(Dim::percent(100.0))
                    .height(Dim::px(1.0))
                    .fill_token(u32::from(Token::DIVIDER.raw()));
                div_desc.flex_shrink = 0.0;
                card.container(mix_key(dialog.key, 7), div_desc, |_| {});

                let mut footer_desc = RawNodeDesc::container()
                    .row()
                    .width(Dim::percent(100.0))
                    .padding(Edges::ltrb(DIALOG_PADDING, 14.0, DIALOG_PADDING, 14.0))
                    .align(Align::Center)
                    .justify(Justify::FlexEnd)
                    .gap(MODAL_ACTION_GAP)
                    .fill_token(u32::from(Token::SURFACE_SUNKEN.raw()))
                    .flags(NodeFlags::WRAP);
                footer_desc.min_width = Dim::px(0.0);
                footer_desc.flex_shrink = 0.0;
                card.container(mix_key(dialog.key, 8), footer_desc, |footer| {
                    let mut primary_seen = false;
                    if let Some(sec) = &dialog.secondary {
                        let sec_variant = resolve_single_primary_variant(
                            dialog.key,
                            sec.key,
                            sec.variant.unwrap_or(ButtonVariant::Secondary),
                            &mut primary_seen,
                        );
                        let sec_desc = ButtonDesc::label(sec.label.as_str()).variant(sec_variant);
                        if sec.disabled {
                            footer.add(
                                sec.key,
                                DisabledAwareWidget {
                                    inner: sec_desc,
                                    disabled: true,
                                },
                            );
                        } else {
                            footer.button(sec.key, sec_desc);
                        }
                    }

                    let cancel_variant = resolve_single_primary_variant(
                        dialog.key,
                        dialog.cancel.key,
                        dialog.cancel.variant.unwrap_or(ButtonVariant::Secondary),
                        &mut primary_seen,
                    );
                    let cancel_desc =
                        ButtonDesc::label(dialog.cancel.label.as_str()).variant(cancel_variant);
                    if dialog.cancel.disabled {
                        footer.add(
                            dialog.cancel.key,
                            DisabledAwareWidget {
                                inner: cancel_desc,
                                disabled: true,
                            },
                        );
                    } else {
                        footer.button(dialog.cancel.key, cancel_desc);
                    }

                    let confirm_variant = resolve_single_primary_variant(
                        dialog.key,
                        dialog.confirm.key,
                        dialog.confirm.variant.unwrap_or(ButtonVariant::Primary),
                        &mut primary_seen,
                    );
                    let mut confirm_desc =
                        ButtonDesc::label(dialog.confirm.label.as_str()).variant(confirm_variant);
                    if is_destructive && matches!(confirm_variant, ButtonVariant::Primary) {
                        confirm_desc = confirm_desc.with_tokens(destructive_button_tokens());
                    }
                    if dialog.confirm.disabled {
                        footer.add(
                            dialog.confirm.key,
                            DisabledAwareWidget {
                                inner: confirm_desc,
                                disabled: true,
                            },
                        );
                    } else {
                        footer.button(dialog.confirm.key, confirm_desc);
                    }
                });
            });

            overlay.insert_modal_card_surface_chrome(
                surface_insert_idx,
                card_node,
                effective_card_key,
                SurfaceRole::Dialog,
                DIALOG_RADIUS,
                OverlayElevationTier::Modal,
                DIALOG_BORDER_WIDTH,
                None,
            );

            let scoped_card = overlay.scoped_key(card_key);
            let mut a11y =
                A11yNode::new(Role::AlertDialog, dialog.title.clone(), effective_card_rect);
            a11y.description = dialog.message.clone();
            overlay.push(
                mix_key(scoped_card, 0x4131_3159),
                WidgetOutput {
                    a11y: Some(a11y),
                    ..Default::default()
                },
            );
            let _ = card_node;
        })
    }

    pub fn modal_with_footer(
        &mut self,
        modal: StandardModal,
        build_body: impl FnOnce(&mut Self),
        build_footer: impl for<'v> FnOnce(&mut ViewBuilder<'v>),
    ) -> NodeId {
        self.modal(modal.footer(build_footer), build_body)
    }

    pub fn modal<'f>(
        &mut self,
        modal: impl Into<StandardModalSpec<'f>>,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        let StandardModalSpec {
            modal,
            footer: custom_footer,
        } = modal.into();
        let effective_key = self.scoped_key(modal.key);
        let card_bounds = modal.resolve_card_rect(self.ctx.viewport);
        let card_key = modal.resolved_card_key();
        let close_key = modal.resolved_close_key();
        let is_centered = matches!(modal.placement, ModalPlacement::Center);
        let adaptive_height = modal.uses_adaptive_height();
        let default_min_adaptive_h = modal
            .resizable
            .as_ref()
            .map_or(120.0_f32, |s| s.min_size.y.max(120.0));
        let effective_card_rect = if adaptive_height {
            self.widget_rect(card_key)
                .filter(|r| {
                    r.width() > 0.0
                        && r.height() > 0.0
                        && r.max().x <= self.ctx.viewport.x + 0.5
                        && r.max().y <= self.ctx.viewport.y + 0.5
                })
                .unwrap_or_else(|| modal.estimate_first_frame_rect(self.ctx.viewport))
        } else {
            card_bounds
        };
        let resize_edges_mask = modal.resolve_resize_edges_mask();
        let resize_mode = modal.resize_behavior_mode();

        let mut scoped_focus: Vec<u64> = modal
            .focus_scope
            .iter()
            .map(|&k| self.scoped_key(k))
            .collect();
        if modal.show_close_button {
            let scoped_close = self.scoped_key(close_key);
            if !scoped_focus.contains(&scoped_close) {
                scoped_focus.push(scoped_close);
            }
        }
        for action in &modal.actions {
            if !action.disabled {
                let scoped_action = self.scoped_key(action.key);
                if !scoped_focus.contains(&scoped_action) {
                    scoped_focus.push(scoped_action);
                }
            }
        }

        let show_header = modal.title.is_some() || modal.show_close_button;
        let a11y_label = if !modal.label.is_empty() {
            modal.label.clone()
        } else {
            modal.title.clone().unwrap_or_default()
        };

        let spec = ModalScrimSpec {
            overlay_key: modal.key,
            scrim_key: modal.resolved_scrim_key(),
            card_rect: effective_card_rect,
            scoped_focus,
            initial_focus_key: None,
            escape_dismissible: modal.escape_dismissible,
            escape_policy: modal.resolved_escape_policy(),
            default_action: modal.resolved_default_action(),
            scrim_dismissible: modal.scrim_dismissible,
            center_children: is_centered,
        };

        self.open_modal_scrim_layer(spec, |overlay| {
            let mut card_desc = RawNodeDesc::container()
                .column()
                .padding(Edges::ZERO)
                .gap(0.0)
                .radius(MODAL_RADIUS)
                .flags(NodeFlags::CLIP | NodeFlags::INTERACTIVE)
                .stop_pointer_bubble()
                .cursor_icon(NodeCursorIcon::Default);
            if is_centered {
                if adaptive_height {
                    card_desc = card_desc
                        .width(Dim::px(card_bounds.width()))
                        .height(Dim::AUTO);
                    card_desc.min_height =
                        Dim::px(default_min_adaptive_h.min(card_bounds.height()));
                    card_desc.max_height = Dim::px(card_bounds.height());
                } else {
                    card_desc = card_desc
                        .width(Dim::px(card_bounds.width()))
                        .height(Dim::px(card_bounds.height()));
                }
            } else {
                card_desc = card_desc.absolute().bounds(
                    card_bounds.origin.x,
                    card_bounds.origin.y,
                    card_bounds.width(),
                    card_bounds.height(),
                );
            }
            let surface_insert_idx = overlay.pending.len();
            let effective_card_key = overlay.scoped_key(card_key);

            let card_label = if a11y_label.is_empty() {
                "Dialog".to_owned()
            } else {
                a11y_label.clone()
            };
            let card_intent = SemanticIntent::new(Role::Dialog, card_label).with_modal(true);
            let card_pending_start = overlay.pending.len();
            let mut pending_handles: Vec<(ResizeHandle, u64, NodeId)> = Vec::new();
            let card_node = overlay.container_semantic(card_key, card_desc, card_intent, |card| {
                if show_header {
                    let mut header_desc = RawNodeDesc::container()
                        .row()
                        .width(Dim::percent(100.0))
                        .padding(Edges::ltrb(20.0, 8.0, 12.0, 8.0))
                        .align(Align::Center)
                        .justify(Justify::SpaceBetween)
                        .gap(12.0);
                    header_desc.min_height = Dim::px(modal.title_bar_height.max(36.0));
                    header_desc.flex_shrink = 0.0;

                    card.container(mix_key(modal.key, 1), header_desc, |hdr| {
                        if let Some(title) = &modal.title {
                            hdr.col_grow(mix_key(modal.key, 2), 0.0, |title_col| {
                                title_col.text_wrapped(
                                    mix_key(modal.key, 3),
                                    title.as_str(),
                                    16.0,
                                    600,
                                );
                            });
                        } else {
                            hdr.spacer(mix_key(modal.key, 4));
                        }
                        if modal.show_close_button {
                            let close_label =
                                unbound_widgets::BuiltinWidgetLabels::for_locale(hdr.ctx.locale)
                                    .close;
                            let mut close_btn = IconButtonDesc::new(FluentIcon::Close, close_label)
                                .size(28.0)
                                .radius(4.0);
                            close_btn.background = Token::NONE;
                            hdr.icon_button(close_key, close_btn);
                        }
                    });

                    let mut div_desc = RawNodeDesc::container()
                        .width(Dim::percent(100.0))
                        .height(Dim::px(1.0))
                        .fill_token(u32::from(Token::DIVIDER.raw()));
                    div_desc.flex_shrink = 0.0;
                    card.container(mix_key(modal.key, 5), div_desc, |_| {});
                }

                let cta_scope_saved = card
                    .overlay_primary_cta_scope
                    .replace((effective_key, false));
                let mut body_desc = RawNodeDesc::container()
                    .column()
                    .width(Dim::percent(100.0))
                    .padding(modal.resolved_content_padding())
                    .gap(modal.content_gap.max(0.0))
                    .flags(NodeFlags::CLIP);
                if adaptive_height {
                    card.scroll_view(
                        mix_key(modal.key, 6),
                        ScrollViewConfig::vertical()
                            .layout(body_desc)
                            .adaptive(true)
                            .persistence(unbound_widgets::ScrollPersistence::Ephemeral),
                        build,
                    );
                } else {
                    body_desc.flex_grow = 1.0;
                    body_desc.flex_shrink = 1.0;
                    body_desc.flex_basis = Dim::px(0.0);
                    body_desc.min_width = Dim::px(0.0);
                    body_desc.min_height = Dim::px(0.0);
                    card.container(mix_key(modal.key, 6), body_desc, build);
                }

                let has_actions = !modal.actions.is_empty();
                let has_custom_footer = custom_footer.is_some();
                if has_actions || has_custom_footer {
                    let mut footer_div_desc = RawNodeDesc::container()
                        .width(Dim::percent(100.0))
                        .height(Dim::px(1.0))
                        .fill_token(u32::from(Token::DIVIDER.raw()));
                    footer_div_desc.flex_shrink = 0.0;
                    card.container(mix_key(modal.key, 7), footer_div_desc, |_| {});

                    let mut tray_desc = RawNodeDesc::container()
                        .row()
                        .width(Dim::percent(100.0))
                        .padding(Edges::ltrb(20.0, 12.0, 20.0, 12.0))
                        .align(Align::Center)
                        .justify(if has_actions && has_custom_footer {
                            Justify::SpaceBetween
                        } else {
                            Justify::FlexEnd
                        })
                        .gap(MODAL_ACTION_GAP)
                        .fill_token(u32::from(Token::SURFACE_SUNKEN.raw()))
                        .flags(NodeFlags::WRAP);
                    tray_desc.min_width = Dim::px(0.0);
                    tray_desc.flex_shrink = 0.0;

                    let modal_key = modal.key;
                    let actions = modal.actions.clone();
                    card.container(mix_key(modal.key, 8), tray_desc, |tray| {
                        let emit_actions = |row: &mut ViewBuilder<'_>| {
                            let mut primary_seen = row
                                .overlay_primary_cta_scope
                                .as_ref()
                                .is_some_and(|(_, seen)| *seen);
                            for action in &actions {
                                let resolved_variant = resolve_single_primary_variant(
                                    modal_key,
                                    action.key,
                                    action.variant,
                                    &mut primary_seen,
                                );
                                let mut btn_desc = ButtonDesc::label(action.label.as_str())
                                    .variant(resolved_variant);
                                if action.destructive
                                    && matches!(resolved_variant, ButtonVariant::Primary)
                                {
                                    btn_desc = btn_desc.with_tokens(destructive_button_tokens());
                                }
                                if action.disabled {
                                    if let Some((_, seen)) = row.overlay_primary_cta_scope.as_mut()
                                    {
                                        *seen = primary_seen;
                                    }
                                    row.add(
                                        action.key,
                                        DisabledAwareWidget {
                                            inner: btn_desc,
                                            disabled: true,
                                        },
                                    );
                                } else {
                                    row.button(action.key, btn_desc);
                                }
                            }
                        };

                        match (custom_footer, has_actions) {
                            (Some(build_footer), true) => {
                                let mut left_desc = RawNodeDesc::container()
                                    .row()
                                    .align(Align::Center)
                                    .gap(MODAL_ACTION_GAP)
                                    .flags(NodeFlags::WRAP);
                                left_desc.flex_shrink = 1.0;
                                left_desc.min_width = Dim::px(0.0);
                                tray.container(mix_key(modal_key, 9), left_desc, build_footer);

                                let mut right_desc = RawNodeDesc::container()
                                    .row()
                                    .align(Align::Center)
                                    .justify(Justify::FlexEnd)
                                    .gap(MODAL_ACTION_GAP)
                                    .flags(NodeFlags::WRAP);
                                right_desc.flex_shrink = 0.0;
                                right_desc.min_width = Dim::px(0.0);
                                tray.container(mix_key(modal_key, 10), right_desc, emit_actions);
                            }
                            (Some(build_footer), false) => {
                                build_footer(tray);
                            }
                            (None, true) => {
                                emit_actions(tray);
                            }
                            (None, false) => {}
                        }
                    });
                }
                card.overlay_primary_cta_scope = cta_scope_saved;

                if resize_edges_mask != 0 {
                    let local_card_rect = Rect::new(
                        0.0,
                        0.0,
                        effective_card_rect.width(),
                        effective_card_rect.height(),
                    );
                    let handle_rects = compute_handle_rects(
                        local_card_rect,
                        resize_edges_mask,
                        DEFAULT_RESIZE_EDGE_THICKNESS_DP,
                        DEFAULT_RESIZE_CORNER_SIZE_DP,
                    );
                    for (handle, local_rect) in handle_rects {
                        let raw_handle_key = handle.handle_node_key(modal.key);
                        let scoped_handle_key = card.scoped_key(raw_handle_key);
                        let handle_z = i32::from(LayerTier::FLOW_MAX);
                        let handle_desc = RawNodeDesc::container()
                            .absolute()
                            .bounds(
                                local_rect.origin.x,
                                local_rect.origin.y,
                                local_rect.width(),
                                local_rect.height(),
                            )
                            .z_index(unbound_abi::LayerDepth::from_packed(unbound_abi::PackedZ(
                                handle_z as u16,
                            )))
                            .flags(NodeFlags::INTERACTIVE)
                            .cursor_icon(handle.node_cursor());
                        let handle_node = card.container(raw_handle_key, handle_desc, |_| {});
                        card.collector
                            .hit_owners
                            .push((scoped_handle_key, effective_key));
                        pending_handles.push((handle, scoped_handle_key, handle_node));
                    }
                }
            });
            let card_pending_end = overlay.pending.len();
            if resize_edges_mask != 0
                && let Some(resize_spec) = modal.resizable.clone()
            {
                overlay
                    .widget_state
                    .borrow_mut()
                    .use_state_or_init::<()>(effective_key, || ());
                overlay
                    .pending_resizable_modals
                    .push(PendingResizableModal {
                        overlay_key: effective_key,
                        card_node,
                        placement: modal.placement,
                        uses_adaptive_height: adaptive_height,
                        default_min_adaptive_h,
                        default_card_bounds: card_bounds,
                        pending_range: (card_pending_start, card_pending_end),
                        mode: resize_mode,
                        resize_edges_mask,
                        spec: resize_spec,
                        handles: pending_handles,
                    });
            }

            let is_dragging_or_resizing = modal.is_dragging_or_resizing
                || overlay
                    .popup_resize_session
                    .is_dragging_popup(effective_key);
            let surface_override = is_dragging_or_resizing.then_some(
                unbound_widgets::SurfaceOverride::Style(unbound_widgets::SurfaceStyle::Translucent),
            );
            overlay.insert_modal_card_surface_chrome(
                surface_insert_idx,
                card_node,
                effective_card_key,
                modal.surface_role,
                MODAL_RADIUS,
                OverlayElevationTier::Modal,
                MODAL_BORDER_WIDTH,
                surface_override,
            );

            let scoped_card = overlay.scoped_key(card_key);
            overlay.push(
                mix_key(scoped_card, 0x4131_315A),
                WidgetOutput {
                    a11y: Some(A11yNode::new(Role::Dialog, a11y_label, effective_card_rect)),
                    ..Default::default()
                },
            );
        })
    }
}

#[must_use]
pub const fn command_palette_input_key(overlay_key: u64) -> u64 {
    mix_key(overlay_key, 0x434D_4450)
}

#[must_use]
pub const fn tour_widget_key(overlay_key: u64) -> u64 {
    mix_key(overlay_key, 0x544F_5552)
}

impl ViewBuilder<'_> {
    #[track_caller]
    pub fn tour(
        &mut self,
        key: u64,
        desc: unbound_widgets::TourDesc,
        state: &unbound_widgets::TourState,
    ) -> Option<NodeId> {
        self.tour_inner(key, desc, state, false)
    }

    fn tour_inner(
        &mut self,
        key: u64,
        mut desc: unbound_widgets::TourDesc,
        state: &unbound_widgets::TourState,
        allow_cutout_passthrough: bool,
    ) -> Option<NodeId> {
        if !state.active {
            return None;
        }

        let effective_key = self.scoped_key(key);
        let was_open = self.overlays.stack().contains(effective_key);
        if desc.rect.width() <= 0.0 || desc.rect.height() <= 0.0 {
            desc.rect = self.viewport_rect();
        }
        let scope_id = unbound_input::ScopeId::from_raw(effective_key);
        let has_target = desc.target.width() > 0.0 && desc.target.height() > 0.0;
        let entry = if allow_cutout_passthrough && has_target {
            OverlayEntry::window_overlay(effective_key, desc.rect)
                .with_escape_policy(EscapePolicy::Dismiss)
        } else {
            OverlayEntry::modal(effective_key, desc.rect, scope_id)
                .with_escape_policy(EscapePolicy::Dismiss)
        };
        let widget_key = tour_widget_key(key);
        let widget_rect = desc.rect;

        let overlay_node = self.overlay_layer(key, entry, |ov| {
            let layout = RawNodeDesc::container().absolute().bounds(
                0.0,
                0.0,
                widget_rect.width().max(1.0),
                widget_rect.height().max(1.0),
            );
            ov.add_with_layout(widget_key, layout, desc);
        });

        if self.overlays.is_dismissed(effective_key) {
            return None;
        }

        let scoped_widget = self.scoped_key(widget_key);
        let initial_focus_target = unbound_widgets::tour::tour_next_node(scoped_widget);
        let focus_inside = self.focus.focused().is_some_and(|focused| {
            focused.raw() == scoped_widget
                || focused.raw() == initial_focus_target
                || self
                    .focus
                    .is_focus_within(self.collector.focus_tree(), scope_id)
        });
        if !was_open || !focus_inside {
            self.focus.request_focus(
                unbound_input::FocusId::new(initial_focus_target),
                FocusCause::Programmatic,
            );
        }

        Some(overlay_node)
    }

    #[track_caller]
    pub fn tour_with_anchors(
        &mut self,
        key: u64,
        desc: unbound_widgets::TourDesc,
        registry: &unbound_widgets::TargetAnchorRegistry,
        state: &unbound_widgets::TourState,
    ) -> Option<NodeId> {
        let resolved = desc.with_resolved_target(registry);
        self.tour_inner(key, resolved, state, true)
    }

    pub fn focus_pulse(
        &mut self,
        key: u64,
        registry: &unbound_widgets::TargetAnchorRegistry,
        state: &mut unbound_widgets::FocusPulseState,
        config: &unbound_widgets::FocusPulseConfig,
    ) -> bool {
        let Some(rect) = state.start_if_ready(registry) else {
            return false;
        };
        self.focus_pulse_rect(key, rect, state, config)
    }

    pub fn focus_pulse_rect(
        &mut self,
        key: u64,
        target_rect: Rect,
        state: &unbound_widgets::FocusPulseState,
        config: &unbound_widgets::FocusPulseConfig,
    ) -> bool {
        let out = unbound_widgets::emit_focus_pulse(target_rect, state, config);
        if out.primitives.is_empty() {
            return false;
        }
        let widget_key = self.scoped_key(focus_pulse_widget_key(key));
        self.collector.push(widget_key, out);
        true
    }
}

#[must_use]
pub const fn focus_pulse_widget_key(key: u64) -> u64 {
    mix_key(key, 0x5055_4C53_4531)
}

pub fn handle_tour_click(
    overlay_key: u64,
    clicked_node: u64,
    pos: Vec2,
    desc: &unbound_widgets::TourDesc,
    state: &mut unbound_widgets::TourState,
) -> Option<unbound_widgets::TourAction> {
    if !state.active {
        return None;
    }
    let widget_key = tour_widget_key(overlay_key);
    let action = unbound_widgets::classify_tour_click(widget_key, clicked_node, pos, desc)?;
    match action {
        unbound_widgets::TourAction::Skip => state.skip(),
        unbound_widgets::TourAction::Prev => state.prev(),
        unbound_widgets::TourAction::Next => state.next(desc.total_steps),
        unbound_widgets::TourAction::TargetClicked => {
            let _ = state.handle_target_click(desc.total_steps);
        }
    }
    Some(action)
}

#[cfg(test)]
mod guidance_pulse_tests {
    use super::*;

    #[test]
    fn focus_pulse_widget_key_differs_from_tour_widget_key() {
        assert_ne!(focus_pulse_widget_key(42), tour_widget_key(42));
        assert_eq!(focus_pulse_widget_key(42), focus_pulse_widget_key(42));
    }
}
