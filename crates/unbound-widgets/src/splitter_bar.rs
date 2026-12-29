use core::fmt;
use std::sync::Arc;

use accesskit::Role;
use unbound_a11y::{A11yAction, A11yNode};
use unbound_gpu::data::{GpuPayload, GpuPrimitiveInstance, PrimType, SubElement};
use unbound_input::{CursorKind, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;

use crate::ergonomics::{
    TextCtx, UiWidget, WidgetInputEvent, WidgetReduceCtx, WidgetReduceOutcome,
};
use crate::primitive::{instance, surface};
use crate::scroll::ScrollAxis;
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

pub const SPLIT_HANDLE: f32 = 8.0;

pub const SPLIT_DIVIDER: f32 = 1.0;

const DEFAULT_KEYBOARD_STEP: f32 = 16.0;

const DEFAULT_A11Y_LABEL: &str = "Split pane divider";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SplitGripStyle {
    #[default]
    Dots,
    Pill,
    None,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SplitterLineAlign {
    #[default]
    Center,
    StartEdge,
    EndEdge,
}

#[must_use]
pub const fn splitter_cursor(axis: ScrollAxis) -> CursorKind {
    if matches!(axis, ScrollAxis::Vertical) {
        CursorKind::ResizeNorthSouth
    } else {
        CursorKind::ResizeEastWest
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SplitterBarTokens {
    pub track: Token,
    pub track_active: Token,
    pub grip: Token,
    pub grip_active: Token,
    pub focus_ring: Token,
}

impl SplitterBarTokens {
    #[must_use]
    pub const fn standard() -> Self {
        Self {
            track: Token::DIVIDER,
            track_active: Token::PRIMARY,
            grip: Token::OUTLINE,
            grip_active: Token::PRIMARY,
            focus_ring: Token::FOCUS_RING,
        }
    }
}

impl Default for SplitterBarTokens {
    fn default() -> Self {
        Self::standard()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SplitterBarState {
    pub dragging: bool,
    pub snapped: bool,
    pub drag_origin: Option<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SplitterBarDesc {
    pub rect: Rect,
    pub axis: ScrollAxis,
    pub align: SplitterLineAlign,
    pub grip_style: SplitGripStyle,
    pub idle_visible: bool,
    pub show_divider: bool,
    pub divider_size: f32,
    pub hit_layer: unbound_input::HitLayer,
    pub z: u16,
    pub hit_z: Option<u32>,
    pub a11y_label: String,
    pub value_now: f64,
    pub value_min: f64,
    pub value_max: f64,
    pub value_step: Option<f64>,
    pub value_text: Option<String>,
    pub focus_radius: f32,
}

impl SplitterBarDesc {
    #[must_use]
    pub fn new(rect: Rect, axis: ScrollAxis) -> Self {
        Self {
            rect,
            axis,
            align: SplitterLineAlign::Center,
            grip_style: SplitGripStyle::Dots,
            idle_visible: true,
            show_divider: true,
            divider_size: SPLIT_DIVIDER,
            hit_layer: CONTROL_LAYER,
            z: 400,
            hit_z: None,
            a11y_label: DEFAULT_A11Y_LABEL.to_owned(),
            value_now: 50.0,
            value_min: 0.0,
            value_max: 100.0,
            value_step: Some(5.0),
            value_text: None,
            focus_radius: 2.0,
        }
    }

    #[must_use]
    pub fn horizontal(rect: Rect) -> Self {
        Self::new(rect, ScrollAxis::Horizontal)
    }

    #[must_use]
    pub fn vertical(rect: Rect) -> Self {
        Self::new(rect, ScrollAxis::Vertical)
    }

    #[must_use]
    pub const fn with_align(mut self, align: SplitterLineAlign) -> Self {
        self.align = align;
        self
    }

    #[must_use]
    pub const fn with_grip_style(mut self, grip_style: SplitGripStyle) -> Self {
        self.grip_style = grip_style;
        self
    }

    #[must_use]
    pub const fn with_idle_visible(mut self, idle_visible: bool) -> Self {
        self.idle_visible = idle_visible;
        self
    }

    #[must_use]
    pub const fn with_show_divider(mut self, show_divider: bool) -> Self {
        self.show_divider = show_divider;
        self
    }

    #[must_use]
    pub fn with_divider_size(mut self, divider_size: f32) -> Self {
        self.divider_size = divider_size.clamp(1.0, 2.0);
        self
    }

    #[must_use]
    pub const fn with_hit_layer(mut self, hit_layer: unbound_input::HitLayer) -> Self {
        self.hit_layer = hit_layer;
        self
    }

    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub const fn with_hit_z(mut self, hit_z: u32) -> Self {
        self.hit_z = Some(hit_z);
        self
    }

    #[must_use]
    pub fn with_a11y_label(mut self, label: impl Into<String>) -> Self {
        self.a11y_label = label.into();
        self
    }

    #[must_use]
    pub const fn with_numeric_range(
        mut self,
        value_now: f64,
        value_min: f64,
        value_max: f64,
        value_step: Option<f64>,
    ) -> Self {
        self.value_now = value_now;
        self.value_min = value_min;
        self.value_max = value_max;
        self.value_step = value_step;
        self
    }

    #[must_use]
    pub fn with_value_text(mut self, text: impl Into<String>) -> Self {
        self.value_text = Some(text.into());
        self
    }

    #[must_use]
    pub fn with_focus_radius(mut self, radius: f32) -> Self {
        self.focus_radius = radius.max(0.0);
        self
    }

    #[must_use]
    pub const fn is_horizontal(&self) -> bool {
        !matches!(self.axis, ScrollAxis::Vertical)
    }

    #[must_use]
    pub const fn cursor(&self) -> CursorKind {
        splitter_cursor(self.axis)
    }

    #[must_use]
    pub const fn effective_hit_z(&self) -> u32 {
        match self.hit_z {
            Some(z) => z,
            None => self.z as u32,
        }
    }

    #[must_use]
    pub const fn handle_extent(&self) -> f32 {
        if self.is_horizontal() {
            self.rect.size.x
        } else {
            self.rect.size.y
        }
    }
}

#[must_use]
pub fn emit_splitter_bar(
    node: u64,
    desc: &SplitterBarDesc,
    state: SplitterBarState,
    control: ControlState,
    tokens: SplitterBarTokens,
) -> WidgetOutput {
    let rect = desc.rect;
    let disabled = control.disabled;
    let active = !disabled
        && (matches!(control.phase, PointerPhase::Hovered | PointerPhase::Pressed)
            || state.dragging
            || state.snapped);
    let visible = desc.idle_visible || active;

    let track = if !visible {
        Token::NONE
    } else if disabled {
        Token::CONTROL_DISABLED_BG
    } else if active {
        tokens.track_active
    } else {
        tokens.track
    };
    let grip_color = if !visible {
        Token::NONE
    } else if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if active {
        tokens.grip_active
    } else {
        tokens.grip
    };

    let handle_extent = desc.handle_extent();
    let max_thickness = handle_extent.max(0.0);
    let base_divider = desc.divider_size.clamp(1.0, 2.0).min(max_thickness);
    let divider_thickness = if disabled {
        base_divider
    } else if state.snapped {
        3.0_f32.min(max_thickness).max(base_divider)
    } else if active {
        base_divider.max(2.0).min(max_thickness)
    } else {
        base_divider
    };

    let divider = if desc.is_horizontal() {
        let x = match desc.align {
            SplitterLineAlign::Center => rect.origin.x + (rect.size.x - divider_thickness) * 0.5,
            SplitterLineAlign::StartEdge => rect.origin.x,
            SplitterLineAlign::EndEdge => {
                rect.origin.x + (rect.size.x - divider_thickness).max(0.0)
            }
        };
        Rect::new(x, rect.origin.y, divider_thickness, rect.size.y)
    } else {
        let y = match desc.align {
            SplitterLineAlign::Center => rect.origin.y + (rect.size.y - divider_thickness) * 0.5,
            SplitterLineAlign::StartEdge => rect.origin.y,
            SplitterLineAlign::EndEdge => {
                rect.origin.y + (rect.size.y - divider_thickness).max(0.0)
            }
        };
        Rect::new(rect.origin.x, y, rect.size.x, divider_thickness)
    };

    let mut primitives = Vec::with_capacity(4);
    if (desc.show_divider || (!desc.idle_visible && active))
        && divider.width() > 0.0
        && divider.height() > 0.0
    {
        primitives.push(surface(divider, 0.0, track, desc.z));
    }

    let (cx, cy) = match desc.align {
        SplitterLineAlign::Center => (
            rect.origin.x + rect.size.x * 0.5,
            rect.origin.y + rect.size.y * 0.5,
        ),
        SplitterLineAlign::StartEdge | SplitterLineAlign::EndEdge => (
            divider.origin.x + divider.size.x * 0.5,
            divider.origin.y + divider.size.y * 0.5,
        ),
    };
    match desc.grip_style {
        SplitGripStyle::Pill => {
            let (pw, ph) = if desc.is_horizontal() {
                (4.0, 24.0_f32.min(rect.size.y))
            } else {
                (24.0_f32.min(rect.size.x), 4.0)
            };
            if pw > 0.0 && ph > 0.0 {
                let pill_r = Rect::new(cx - pw * 0.5, cy - ph * 0.5, pw, ph);
                primitives.push(surface(pill_r, 2.0, grip_color, desc.z));
            }
        }
        SplitGripStyle::Dots => {
            let dot = (handle_extent * 0.22).clamp(1.0, 2.5);
            for offset in [-1.0f32, 0.0, 1.0] {
                let centre = if desc.is_horizontal() {
                    Vec2::new(cx, cy + offset * dot * 3.0)
                } else {
                    Vec2::new(cx + offset * dot * 3.0, cy)
                };
                if desc.is_horizontal() && rect.size.y < dot * 9.0 {
                    continue;
                }
                if !desc.is_horizontal() && rect.size.x < dot * 9.0 {
                    continue;
                }
                primitives.push(dot_primitive(centre, dot, grip_color, desc.z));
            }
        }
        SplitGripStyle::None => {}
    }

    let focus_visual = (control.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(rect, desc.focus_radius));

    let hit = (!disabled && rect.width() > 0.0 && rect.height() > 0.0).then(|| {
        HitRegion::new(node, desc.hit_layer, desc.effective_hit_z(), rect)
            .with_cursor(desc.cursor())
    });

    let label = if desc.a11y_label.is_empty() {
        DEFAULT_A11Y_LABEL
    } else {
        desc.a11y_label.as_str()
    };
    let mut a11y = A11yNode::new(Role::Splitter, label, rect)
        .clickable()
        .disabled(disabled)
        .with_numeric_value(desc.value_now)
        .with_numeric_range(desc.value_min, desc.value_max, desc.value_step);
    if !disabled {
        a11y.actions.insert(A11yAction::Increment);
        a11y.actions.insert(A11yAction::Decrement);
    }
    a11y.value = desc
        .value_text
        .clone()
        .unwrap_or_else(|| format!("{:.0}%", desc.value_now.round()));

    let mut out = WidgetOutput {
        primitives,
        payloads: Vec::<GpuPayload>::new(),
        hit,
        a11y: Some(a11y),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    };
    if out.focusable {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
        );
    }
    out
}

fn dot_primitive(centre: Vec2, radius: f32, color: Token, z: u16) -> GpuPrimitiveInstance {
    let dot = Rect::new(
        centre.x - radius,
        centre.y - radius,
        radius * 2.0,
        radius * 2.0,
    );
    let mut primitive = instance(
        dot,
        [radius; 4],
        color,
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Content,
        z,
    );
    primitive.border_token_or_tex = Token::NONE.raw() as u32;
    primitive
}

#[derive(Clone)]
pub struct SplitterBar {
    pub desc: SplitterBarDesc,
    pub tokens: SplitterBarTokens,
    pub disabled: bool,
    pub active_override: bool,
    pub snapped_override: bool,
    pub keyboard_resize: bool,
    pub keyboard_step: f32,
    on_drag_start: Option<Arc<dyn Fn(Vec2) + Send + Sync>>,
    on_drag: Option<Arc<dyn Fn(Vec2) + Send + Sync>>,
    on_drag_end: Option<Arc<dyn Fn(Vec2) + Send + Sync>>,
    on_double_click: Option<Arc<dyn Fn() + Send + Sync>>,
    on_nudge: Option<Arc<dyn Fn(f32) + Send + Sync>>,
}

impl fmt::Debug for SplitterBar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SplitterBar")
            .field("desc", &self.desc)
            .field("tokens", &self.tokens)
            .field("disabled", &self.disabled)
            .field("active_override", &self.active_override)
            .field("snapped_override", &self.snapped_override)
            .field("keyboard_resize", &self.keyboard_resize)
            .field("keyboard_step", &self.keyboard_step)
            .field("has_on_drag_start", &self.on_drag_start.is_some())
            .field("has_on_drag", &self.on_drag.is_some())
            .field("has_on_drag_end", &self.on_drag_end.is_some())
            .field("has_on_double_click", &self.on_double_click.is_some())
            .field("has_on_nudge", &self.on_nudge.is_some())
            .finish()
    }
}

impl SplitterBar {
    #[must_use]
    pub fn new(axis: ScrollAxis) -> Self {
        Self {
            desc: SplitterBarDesc::new(Rect::ZERO, axis),
            tokens: SplitterBarTokens::standard(),
            disabled: false,
            active_override: false,
            snapped_override: false,
            keyboard_resize: true,
            keyboard_step: DEFAULT_KEYBOARD_STEP,
            on_drag_start: None,
            on_drag: None,
            on_drag_end: None,
            on_double_click: None,
            on_nudge: None,
        }
    }

    #[must_use]
    pub fn horizontal() -> Self {
        Self::new(ScrollAxis::Horizontal)
    }

    #[must_use]
    pub fn vertical() -> Self {
        Self::new(ScrollAxis::Vertical)
    }

    #[must_use]
    pub fn from_desc(desc: SplitterBarDesc) -> Self {
        Self {
            desc,
            tokens: SplitterBarTokens::standard(),
            disabled: false,
            active_override: false,
            snapped_override: false,
            keyboard_resize: true,
            keyboard_step: DEFAULT_KEYBOARD_STEP,
            on_drag_start: None,
            on_drag: None,
            on_drag_end: None,
            on_double_click: None,
            on_nudge: None,
        }
    }

    #[must_use]
    pub const fn with_align(mut self, align: SplitterLineAlign) -> Self {
        self.desc.align = align;
        self
    }

    #[must_use]
    pub const fn with_grip_style(mut self, grip_style: SplitGripStyle) -> Self {
        self.desc.grip_style = grip_style;
        self
    }

    #[must_use]
    pub const fn with_idle_visible(mut self, idle_visible: bool) -> Self {
        self.desc.idle_visible = idle_visible;
        self
    }

    #[must_use]
    pub const fn with_show_divider(mut self, show_divider: bool) -> Self {
        self.desc.show_divider = show_divider;
        self
    }

    #[must_use]
    pub const fn with_hit_layer(mut self, hit_layer: unbound_input::HitLayer) -> Self {
        self.desc.hit_layer = hit_layer;
        self
    }

    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.desc.z = z;
        self
    }

    #[must_use]
    pub const fn with_hit_z(mut self, hit_z: u32) -> Self {
        self.desc.hit_z = Some(hit_z);
        self
    }

    #[must_use]
    pub fn with_a11y_label(mut self, label: impl Into<String>) -> Self {
        self.desc.a11y_label = label.into();
        self
    }

    #[must_use]
    pub const fn with_numeric_range(
        mut self,
        value_now: f64,
        value_min: f64,
        value_max: f64,
        value_step: Option<f64>,
    ) -> Self {
        self.desc.value_now = value_now;
        self.desc.value_min = value_min;
        self.desc.value_max = value_max;
        self.desc.value_step = value_step;
        self
    }

    #[must_use]
    pub fn with_value_text(mut self, text: impl Into<String>) -> Self {
        self.desc.value_text = Some(text.into());
        self
    }

    #[must_use]
    pub const fn with_tokens(mut self, tokens: SplitterBarTokens) -> Self {
        self.tokens = tokens;
        self
    }

    #[must_use]
    pub const fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    #[must_use]
    pub const fn with_active(mut self, active: bool) -> Self {
        self.active_override = active;
        self
    }

    #[must_use]
    pub const fn with_snapped(mut self, snapped: bool) -> Self {
        self.snapped_override = snapped;
        self
    }

    #[must_use]
    pub const fn with_keyboard_resize(mut self, enabled: bool) -> Self {
        self.keyboard_resize = enabled;
        self
    }

    #[must_use]
    pub fn with_keyboard_step(mut self, step: f32) -> Self {
        self.keyboard_step = step.max(1.0);
        self
    }

    #[must_use]
    pub fn on_drag_start(mut self, cb: impl Fn(Vec2) + Send + Sync + 'static) -> Self {
        self.on_drag_start = Some(Arc::new(cb));
        self
    }

    #[must_use]
    pub fn on_drag(mut self, cb: impl Fn(Vec2) + Send + Sync + 'static) -> Self {
        self.on_drag = Some(Arc::new(cb));
        self
    }

    #[must_use]
    pub fn on_drag_end(mut self, cb: impl Fn(Vec2) + Send + Sync + 'static) -> Self {
        self.on_drag_end = Some(Arc::new(cb));
        self
    }

    #[must_use]
    pub fn on_double_click(mut self, cb: impl Fn() + Send + Sync + 'static) -> Self {
        self.on_double_click = Some(Arc::new(cb));
        self
    }

    #[must_use]
    pub fn on_nudge(mut self, cb: impl Fn(f32) + Send + Sync + 'static) -> Self {
        self.on_nudge = Some(Arc::new(cb));
        self
    }
}

impl UiWidget for SplitterBar {
    type State = SplitterBarState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::LeafAction {
            activation: unbound_input::ActivationPolicy::None,
        };

    fn claims_pointer_drag(&self) -> bool {
        true
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        if self.desc.is_horizontal() {
            Vec2::new(
                self.desc.rect.width().max(SPLIT_HANDLE),
                self.desc.rect.height().max(16.0),
            )
        } else {
            Vec2::new(
                self.desc.rect.width().max(16.0),
                self.desc.rect.height().max(SPLIT_HANDLE),
            )
        }
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        if self.disabled {
            return WidgetReduceOutcome::ignored();
        }
        match event {
            WidgetInputEvent::PointerDown {
                pos, click_count, ..
            } => {
                if !rect.contains_point(*pos) {
                    return WidgetReduceOutcome::ignored();
                }
                if *click_count >= 2 {
                    state.dragging = false;
                    state.snapped = false;
                    state.drag_origin = None;
                    if let Some(cb) = &self.on_double_click {
                        cb();
                    }
                    WidgetReduceOutcome::consumed()
                } else {
                    state.dragging = true;
                    state.snapped = false;
                    state.drag_origin = Some(if self.desc.is_horizontal() {
                        pos.x
                    } else {
                        pos.y
                    });
                    if let Some(cb) = &self.on_drag_start {
                        cb(*pos);
                    }
                    let owns_drag_callbacks = self.on_drag_start.is_some()
                        || self.on_drag.is_some()
                        || self.on_drag_end.is_some();
                    if owns_drag_callbacks {
                        WidgetReduceOutcome::absorbed()
                    } else {
                        WidgetReduceOutcome::consumed()
                    }
                }
            }
            WidgetInputEvent::PointerDrag { pos } => {
                if !state.dragging {
                    return WidgetReduceOutcome::ignored();
                }
                if let Some(cb) = &self.on_drag {
                    cb(*pos);
                }
                WidgetReduceOutcome::consumed()
            }
            WidgetInputEvent::PointerUp { pos, .. } => {
                if !state.dragging {
                    return WidgetReduceOutcome::ignored();
                }
                state.dragging = false;
                state.snapped = false;
                state.drag_origin = None;
                if let Some(cb) = &self.on_drag_end {
                    cb(*pos);
                }
                WidgetReduceOutcome::consumed()
            }
            WidgetInputEvent::PointerCancel => {
                if !state.dragging {
                    return WidgetReduceOutcome::ignored();
                }
                state.dragging = false;
                state.snapped = false;
                state.drag_origin = None;
                WidgetReduceOutcome::consumed()
            }
            WidgetInputEvent::Command { id, .. } if self.keyboard_resize => {
                use unbound_input::commands::builtin_commands as bc;
                let delta = match (self.desc.is_horizontal(), id.as_str()) {
                    (true, bc::NAV_LEFT) | (false, bc::NAV_UP) => Some(-self.keyboard_step),
                    (true, bc::NAV_RIGHT) | (false, bc::NAV_DOWN) => Some(self.keyboard_step),
                    _ => None,
                };
                if let Some(step) = delta {
                    if let Some(cb) = &self.on_nudge {
                        cb(step);
                    }
                    WidgetReduceOutcome::consumed()
                } else {
                    WidgetReduceOutcome::ignored()
                }
            }
            _ => WidgetReduceOutcome::ignored(),
        }
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.desc.clone();
        desc.rect = rect;
        let effective_control = ControlState {
            disabled: control.disabled || self.disabled,
            ..control
        };
        let effective_state = SplitterBarState {
            dragging: state.dragging || self.active_override,
            snapped: state.snapped || self.snapped_override,
            drag_origin: state.drag_origin,
        };
        emit_splitter_bar(node, &desc, effective_state, effective_control, self.tokens)
    }
}
