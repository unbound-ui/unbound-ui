
use accesskit::Role;
use unbound_a11y::{A11yAction, A11yNode};
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

pub const SLIDER_TRACK: f32 = 4.0;

pub const SLIDER_THUMB: f32 = 20.0;

pub const SLIDER_THUMB_DOT: f32 = 10.0;

pub const SLIDER_LABEL_AREA_HEIGHT: f32 = 20.0;

pub const SLIDER_LABELED_HEIGHT: f32 = 44.0;

pub const SLIDER_DEFAULT_LENGTH: f32 = 160.0;

const SLIDER_LABELED_MIN_HEIGHT: f32 = 40.0;

const SLIDER_THUMB_BLEED: f32 = 1.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Orientation {
    #[default]
    Horizontal,
    Vertical,
}

pub type SliderOrientation = Orientation;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SliderKey {
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SliderTokens {
    pub track: Token,
    pub fill: Token,
    pub fill_hover: Token,
    pub fill_pressed: Token,
    pub thumb: Token,
    pub thumb_border: Token,
    pub track_disabled: Token,
    pub fill_disabled: Token,
    pub thumb_disabled: Token,
    pub thumb_border_disabled: Token,
    pub label: Token,
    pub label_disabled: Token,
    pub focus_ring: Token,
}

impl SliderTokens {
    #[must_use]
    pub fn standard() -> Self {
        Self {
            track: Token::CONTROL_TRACK,
            fill: Token::PRIMARY,
            fill_hover: Token::PRIMARY_HOVER,
            fill_pressed: Token::PRIMARY_PRESSED,
            thumb: Token::PRIMARY,
            thumb_border: Token::OUTLINE,
            track_disabled: Token::SLIDER_TRACK_DISABLED,
            fill_disabled: Token::SLIDER_FILL_DISABLED,
            thumb_disabled: Token::SLIDER_THUMB_DISABLED,
            thumb_border_disabled: Token::CONTROL_DISABLED_BORDER,
            label: Token::TEXT_SECONDARY,
            label_disabled: Token::TEXT_DISABLED,
            focus_ring: Token::FOCUS_RING,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SliderDesc {
    pub rect: Rect,
    pub label: String,
    pub accessible_name: Option<String>,
    pub value: f32,
    pub min: f32,
    pub max: f32,
    pub step: f32,
    pub track_height: f32,
    pub thumb_size: f32,
    pub orientation: Orientation,
    pub range_start: Option<f32>,
    pub show_ticks: bool,
    pub show_value_tooltip: bool,
    pub snap_points: Vec<f32>,
    pub snap_tolerance: f32,
    pub z: u16,
    pub style_patch: crate::style_patch::StylePatch,
}

impl SliderDesc {
    #[must_use]
    pub fn new(rect: Rect, label: impl Into<String>, value: f32, min: f32, max: f32) -> Self {
        let safe_min = if min.is_finite() { min } else { 0.0 };
        let safe_max = if max.is_finite() { max } else { safe_min };
        let lo = safe_min.min(safe_max);
        let hi = safe_min.max(safe_max);
        let safe_value = if value.is_finite() {
            value.clamp(lo, hi)
        } else {
            lo
        };
        let span = (f64::from(hi) - f64::from(lo)).abs();
        let snap_tolerance = (span * 0.03).min(f64::from(f32::MAX)) as f32;
        Self {
            rect,
            label: label.into(),
            accessible_name: None,
            value: safe_value,
            min: safe_min,
            max: safe_max,
            step: 0.0,
            track_height: SLIDER_TRACK,
            thumb_size: SLIDER_THUMB,
            orientation: Orientation::Horizontal,
            range_start: None,
            show_ticks: false,
            show_value_tooltip: false,
            snap_points: Vec::new(),
            snap_tolerance,
            z: 700,
            style_patch: crate::style_patch::StylePatch::EMPTY,
        }
    }

    #[must_use]
    pub const fn with_style_patch(mut self, patch: crate::style_patch::StylePatch) -> Self {
        self.style_patch = patch;
        self
    }

    #[must_use]
    pub fn vertical(value: f32, min: f32, max: f32) -> Self {
        Self::new(Rect::ZERO, "", value, min, max).with_orientation(Orientation::Vertical)
    }

    #[must_use]
    pub fn horizontal(value: f32, min: f32, max: f32) -> Self {
        Self::new(Rect::ZERO, "", value, min, max).with_orientation(Orientation::Horizontal)
    }

    #[must_use]
    pub fn with_accessible_name(mut self, name: impl Into<String>) -> Self {
        let name = name.into();
        self.accessible_name = (!name.is_empty()).then_some(name);
        self
    }

    #[must_use]
    pub fn effective_accessible_name(&self) -> &str {
        if let Some(name) = self.accessible_name.as_deref()
            && !name.is_empty()
        {
            return name;
        }
        &self.label
    }

    #[must_use]
    pub fn with_step(mut self, step: f32) -> Self {
        self.step = step;
        self
    }

    #[must_use]
    pub fn with_orientation(mut self, orientation: Orientation) -> Self {
        self.orientation = orientation;
        self
    }

    #[must_use]
    pub fn with_range_start(mut self, range_start: f32) -> Self {
        self.range_start = Some(range_start);
        self
    }

    #[must_use]
    pub fn with_ticks(mut self, show_ticks: bool) -> Self {
        self.show_ticks = show_ticks;
        self
    }

    #[must_use]
    pub fn with_value_tooltip(mut self, show_value_tooltip: bool) -> Self {
        self.show_value_tooltip = show_value_tooltip;
        self
    }

    #[must_use]
    pub fn with_snap_points(mut self, snap_points: Vec<f32>) -> Self {
        self.show_ticks = !snap_points.is_empty() || self.show_ticks;
        self.snap_points = snap_points;
        self
    }

    #[must_use]
    pub fn with_snap_tolerance(mut self, tolerance: f32) -> Self {
        self.snap_tolerance = if tolerance.is_finite() {
            tolerance.max(0.0)
        } else {
            0.0
        };
        self
    }

    #[must_use]
    pub fn snap_value(&self, raw: f32) -> f32 {
        let (lo, hi) = self.finite_bounds();
        let clamped = if raw.is_finite() {
            raw.clamp(lo, hi)
        } else {
            lo
        };
        let tol = if self.snap_tolerance.is_finite() {
            self.snap_tolerance.max(0.0)
        } else {
            0.0
        };
        for &pt in &self.snap_points {
            if pt.is_finite() && (clamped - pt).abs() <= tol {
                return pt.clamp(lo, hi);
            }
        }
        clamped
    }

    fn finite_bounds(&self) -> (f32, f32) {
        let a = if self.min.is_finite() { self.min } else { 0.0 };
        let b = if self.max.is_finite() { self.max } else { a };
        (a.min(b), a.max(b))
    }

    #[must_use]
    pub fn ratio_of(&self, value: f32) -> f32 {
        if !value.is_finite() || !self.min.is_finite() || !self.max.is_finite() {
            return 0.0;
        }
        let span = f64::from(self.max) - f64::from(self.min);
        if !span.is_finite() || span.abs() < f64::from(f32::EPSILON) {
            0.0
        } else {
            (((f64::from(value) - f64::from(self.min)) / span).clamp(0.0, 1.0)) as f32
        }
    }

    #[must_use]
    pub fn ratio(&self) -> f32 {
        self.ratio_of(self.value)
    }

    #[must_use]
    pub fn range_start_ratio(&self) -> Option<f32> {
        self.range_start
            .map(|start| self.ratio_of(start.min(self.value)))
    }

    #[must_use]
    pub fn track_rect(&self) -> Rect {
        let end_inset = (self.thumb_size * 0.5 + SLIDER_THUMB_BLEED).max(0.0);
        match self.orientation {
            Orientation::Horizontal => {
                let center_y =
                    if !self.label.is_empty() && self.rect.size.y >= SLIDER_LABELED_MIN_HEIGHT {
                        let raw_center_y = self.rect.origin.y
                            + SLIDER_LABEL_AREA_HEIGHT
                            + (self.rect.size.y - SLIDER_LABEL_AREA_HEIGHT) * 0.5;
                        let max_center_y =
                            self.rect.origin.y + self.rect.size.y - self.thumb_size * 0.5;
                        raw_center_y.min(max_center_y)
                    } else {
                        self.rect.origin.y + self.rect.size.y * 0.5
                    };
                let avail_w = self.rect.size.x.max(0.0);
                let inset_x = end_inset.min(avail_w * 0.5);
                let track_w = (avail_w - end_inset * 2.0).max(0.0);
                Rect::new(
                    self.rect.origin.x + inset_x,
                    center_y - self.track_height * 0.5,
                    track_w,
                    self.track_height,
                )
            }
            Orientation::Vertical => {
                let top_inset =
                    if !self.label.is_empty() && self.rect.size.y > SLIDER_LABEL_AREA_HEIGHT {
                        SLIDER_LABEL_AREA_HEIGHT
                    } else {
                        0.0
                    };
                let avail_h = (self.rect.size.y - top_inset).max(0.0);
                let inset_y = end_inset.min(avail_h * 0.5);
                let track_h = (avail_h - end_inset * 2.0).max(0.0);
                Rect::new(
                    self.rect.origin.x + self.rect.size.x * 0.5 - self.track_height * 0.5,
                    self.rect.origin.y + top_inset + inset_y,
                    self.track_height,
                    track_h,
                )
            }
        }
    }

    #[must_use]
    pub fn fill_rect(&self) -> Rect {
        let track = self.track_rect();
        let high = self.ratio();
        let low = self
            .range_start_ratio()
            .map_or(0.0, |start| start.min(high));
        match self.orientation {
            Orientation::Horizontal => Rect::new(
                track.origin.x + track.size.x * low,
                track.origin.y,
                track.size.x * (high - low),
                track.size.y,
            ),
            Orientation::Vertical => Rect::new(
                track.origin.x,
                track.origin.y + track.size.y * (1.0 - high),
                track.size.x,
                track.size.y * (high - low),
            ),
        }
    }

    #[must_use]
    pub fn thumb_rect_at(&self, ratio: f32) -> Rect {
        let track = self.track_rect();
        let half = self.thumb_size * 0.5;
        match self.orientation {
            Orientation::Horizontal => Rect::new(
                track.origin.x + track.size.x * ratio - half,
                track.origin.y + track.size.y * 0.5 - half,
                self.thumb_size,
                self.thumb_size,
            ),
            Orientation::Vertical => Rect::new(
                track.origin.x + track.size.x * 0.5 - half,
                track.origin.y + track.size.y * (1.0 - ratio) - half,
                self.thumb_size,
                self.thumb_size,
            ),
        }
    }

    #[must_use]
    pub fn thumb_rect(&self) -> Rect {
        self.thumb_rect_at(self.ratio())
    }

    #[must_use]
    pub fn range_start_thumb_rect(&self) -> Option<Rect> {
        self.range_start_ratio()
            .map(|ratio| self.thumb_rect_at(ratio))
    }

    #[must_use]
    pub fn tick_ratios(&self) -> Vec<f32> {
        if !self.min.is_finite() || !self.max.is_finite() {
            return Vec::new();
        }
        let span = (f64::from(self.max) - f64::from(self.min)).abs();
        if !span.is_finite() || span < f64::from(f32::EPSILON) {
            return Vec::new();
        }
        if !self.snap_points.is_empty() {
            return self
                .snap_points
                .iter()
                .filter(|pt| pt.is_finite())
                .map(|&pt| self.ratio_of(pt))
                .collect();
        }
        if self.step.is_finite() && self.step > 0.0 {
            let count_f = (span / f64::from(self.step)).round();
            if count_f.is_finite() && (1.0..=64.0).contains(&count_f) {
                let count = count_f as usize;
                return (0..=count)
                    .map(|index| index as f32 / count as f32)
                    .collect();
            }
        }
        vec![0.25, 0.5, 0.75]
    }

    #[must_use]
    pub fn tick_rect(&self, ratio: f32) -> Rect {
        let track = self.track_rect();
        match self.orientation {
            Orientation::Horizontal => Rect::new(
                track.origin.x + track.size.x * ratio - 1.0,
                track.origin.y + track.size.y * 0.5 - 4.0,
                2.0,
                8.0,
            ),
            Orientation::Vertical => Rect::new(
                track.origin.x + track.size.x * 0.5 - 4.0,
                track.origin.y + track.size.y * (1.0 - ratio) - 1.0,
                8.0,
                2.0,
            ),
        }
    }

    #[must_use]
    pub fn tooltip_rect(&self) -> Rect {
        let thumb = self.thumb_rect();
        match self.orientation {
            Orientation::Horizontal => Rect::new(
                thumb.origin.x + thumb.size.x * 0.5 - 20.0,
                thumb.origin.y - 26.0,
                40.0,
                20.0,
            ),
            Orientation::Vertical => Rect::new(
                thumb.max().x + 8.0,
                thumb.origin.y + thumb.size.y * 0.5 - 10.0,
                40.0,
                20.0,
            ),
        }
    }
}

#[must_use]
pub fn value_from_pointer(pointer: Vec2, desc: &SliderDesc) -> f32 {
    let (lo, hi) = desc.finite_bounds();
    if !desc.min.is_finite() || !desc.max.is_finite() {
        return lo;
    }
    let track = desc.track_rect();
    let ratio = match desc.orientation {
        Orientation::Horizontal => {
            if !pointer.x.is_finite()
                || !track.origin.x.is_finite()
                || !track.size.x.is_finite()
                || track.size.x.abs() < f32::EPSILON
            {
                0.0
            } else {
                ((pointer.x - track.origin.x) / track.size.x).clamp(0.0, 1.0)
            }
        }
        Orientation::Vertical => {
            if !pointer.y.is_finite()
                || !track.origin.y.is_finite()
                || !track.size.y.is_finite()
                || track.size.y.abs() < f32::EPSILON
            {
                0.0
            } else {
                (1.0 - (pointer.y - track.origin.y) / track.size.y).clamp(0.0, 1.0)
            }
        }
    };
    let raw = (f64::from(desc.min) + f64::from(ratio) * (f64::from(desc.max) - f64::from(desc.min)))
        .clamp(f64::from(lo), f64::from(hi)) as f32;
    let stepped = if desc.step.is_finite() && desc.step > 0.0 {
        let step_f = f64::from(desc.step);
        let min_f = f64::from(desc.min);
        (((f64::from(raw) - min_f) / step_f).round() * step_f + min_f)
            .clamp(f64::from(lo), f64::from(hi)) as f32
    } else {
        raw
    };
    desc.snap_value(stepped)
}

#[must_use]
pub fn reduce_slider_key(desc: &SliderDesc, key: SliderKey) -> f32 {
    let (lo, hi) = desc.finite_bounds();
    let current = if desc.value.is_finite() {
        desc.value.clamp(lo, hi)
    } else {
        lo
    };
    let span = (f64::from(hi) - f64::from(lo)).abs();
    let step = if desc.step.is_finite() && desc.step > 0.0 {
        f64::from(desc.step)
    } else {
        span * 0.01
    };
    let value = match key {
        SliderKey::Left | SliderKey::Down => f64::from(current) - step,
        SliderKey::Right | SliderKey::Up => f64::from(current) + step,
        SliderKey::PageDown => f64::from(current) - step * 10.0,
        SliderKey::PageUp => f64::from(current) + step * 10.0,
        SliderKey::Home => f64::from(lo),
        SliderKey::End => f64::from(hi),
    };
    if value.is_finite() {
        value.clamp(f64::from(lo), f64::from(hi)) as f32
    } else {
        current
    }
}

#[must_use]
pub fn is_dragging(router: &unbound_input::Router, node: u64) -> bool {
    router.pointer().pressed() == Some(node)
}

#[must_use]
pub fn emit_slider(
    node: u64,
    desc: &SliderDesc,
    state: ControlState,
    label: &[GlyphQuad],
    tokens: SliderTokens,
) -> WidgetOutput {
    emit_slider_with_defaults(node, desc, state, label, tokens, None)
}

#[must_use]
pub fn emit_slider_with_defaults(
    node: u64,
    desc: &SliderDesc,
    state: ControlState,
    label: &[GlyphQuad],
    tokens: SliderTokens,
    style_defaults: Option<&crate::style_patch::WidgetStyleDefaults>,
) -> WidgetOutput {
    let patch = crate::style_patch::resolve_patch_with_defaults(
        desc.style_patch,
        style_defaults,
        crate::style_patch::WidgetStyleKind::Slider,
    );
    let tokens = SliderTokens {
        track: patch.track.unwrap_or(tokens.track),
        fill: patch.accent.unwrap_or(tokens.fill),
        fill_hover: patch.bg_hover.or(patch.accent).unwrap_or(tokens.fill_hover),
        fill_pressed: patch
            .bg_pressed
            .or(patch.accent)
            .unwrap_or(tokens.fill_pressed),
        thumb: patch.thumb.or(patch.accent).unwrap_or(tokens.thumb),
        thumb_border: patch.border.unwrap_or(tokens.thumb_border),
        track_disabled: patch.bg_disabled.unwrap_or(tokens.track_disabled),
        fill_disabled: patch.bg_disabled.unwrap_or(tokens.fill_disabled),
        thumb_disabled: patch.thumb_disabled.unwrap_or(tokens.thumb_disabled),
        thumb_border_disabled: patch.border_disabled.unwrap_or(tokens.thumb_border_disabled),
        label: patch.fg.unwrap_or(tokens.label),
        label_disabled: patch.fg_disabled.unwrap_or(tokens.label_disabled),
        focus_ring: patch.focus_ring.unwrap_or(tokens.focus_ring),
    };
    let mut primitives = Vec::with_capacity(8 + label.len());
    let mut payloads = Vec::with_capacity(label.len());
    let z = desc.z;

    primitives.push(surface(
        desc.track_rect(),
        desc.track_height * 0.5,
        if state.disabled {
            tokens.track_disabled
        } else {
            tokens.track
        },
        z,
    )
    .with_corner_exempt());
    primitives.push(surface(
        desc.fill_rect(),
        desc.track_height * 0.5,
        fill_slot(state, tokens),
        z,
    )
    .with_corner_exempt());

    if desc.show_ticks {
        for ratio in desc.tick_ratios() {
            primitives.push(surface(
                desc.tick_rect(ratio),
                1.0,
                if state.disabled {
                    tokens.label_disabled
                } else {
                    tokens.label
                },
                z,
            ));
        }
    }

    let thumb_fill = if state.disabled {
        tokens.thumb_disabled
    } else {
        tokens.thumb
    };

    let thumb_border = if state.disabled {
        tokens.thumb_border_disabled
    } else {
        tokens.thumb_border
    };
    let thumb = desc.thumb_rect();
    primitives.push(
        outlined(
            thumb,
            desc.thumb_size * 0.5,
            Token::SLIDER_THUMB_DISK,
            thumb_border,
            1.0,
            0.0,
            z,
        )
        .with_corner_exempt(),
    );
    let dot = Rect::new(
        thumb.origin.x + (thumb.size.x - SLIDER_THUMB_DOT) * 0.5,
        thumb.origin.y + (thumb.size.y - SLIDER_THUMB_DOT) * 0.5,
        SLIDER_THUMB_DOT,
        SLIDER_THUMB_DOT,
    );
    primitives.push(surface(dot, SLIDER_THUMB_DOT * 0.5, thumb_fill, z).with_corner_exempt());

    if let Some(start) = desc.range_start_thumb_rect() {
        primitives.push(
            outlined(
                start,
                desc.thumb_size * 0.5,
                Token::SLIDER_THUMB_DISK,
                thumb_border,
                1.0,
                0.0,
                z,
            )
            .with_corner_exempt(),
        );
        let ring = Rect::new(
            start.origin.x + (start.size.x - SLIDER_THUMB_DOT) * 0.5,
            start.origin.y + (start.size.y - SLIDER_THUMB_DOT) * 0.5,
            SLIDER_THUMB_DOT,
            SLIDER_THUMB_DOT,
        );
        primitives.push(surface(ring, SLIDER_THUMB_DOT * 0.5, thumb_fill, z).with_corner_exempt());
    }

    if desc.show_value_tooltip {
        primitives.push(outlined(
            desc.tooltip_rect(),
            6.0,
            thumb_fill,
            if state.disabled {
                tokens.thumb_border_disabled
            } else {
                tokens.thumb_border
            },
            1.0,
            4.0,
            z,
        ));
    }

    glyphs(
        label,
        if state.disabled {
            tokens.label_disabled
        } else {
            tokens.label
        },
        z,
        &mut primitives,
        &mut payloads,
    );

    let hit = (!state.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(z), desc.rect)
            .with_shape(Shape::Rounded {
                radii: [desc.thumb_size * 0.5; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer)
    });
    let effective = desc.effective_accessible_name();
    let a11y_label = if effective.is_empty() {
        "Slider".to_owned()
    } else {
        effective.to_owned()
    };
    let mut a11y = A11yNode::new(Role::Slider, a11y_label, desc.rect)
        .clickable()
        .disabled(state.disabled)
        .with_value(format!("{}", desc.value))
        .with_numeric_value(f64::from(desc.value))
        .with_numeric_range(
            f64::from(desc.min),
            f64::from(desc.max),
            (desc.step > 0.0).then_some(f64::from(desc.step)),
        );
    a11y.actions.insert(A11yAction::Increment);
    a11y.actions.insert(A11yAction::Decrement);
    a11y.actions.insert(A11yAction::SetValue);

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !state.disabled,
        focus_visual: (state.focus_visible && !state.disabled)
            .then(|| crate::FocusVisualSpec::slider(desc.rect, 4.0)),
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

fn fill_slot(state: ControlState, tokens: SliderTokens) -> Token {
    if state.disabled {
        return tokens.fill_disabled;
    }
    match state.phase {
        PointerPhase::Idle => tokens.fill,
        PointerPhase::Hovered => tokens.fill_hover,
        PointerPhase::Pressed => tokens.fill_pressed,
    }
}

#[must_use]
pub fn pressed_state(dragging: bool) -> ControlState {
    ControlState {
        phase: if dragging {
            PointerPhase::Pressed
        } else {
            PointerPhase::Idle
        },
        ..ControlState::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> SliderDesc {
        SliderDesc::new(
            Rect::new(0.0, 0.0, 200.0, 32.0),
            "Density",
            50.0,
            0.0,
            100.0,
        )
    }

    #[test]
    fn the_thumb_follows_the_value() {
        let mut desc = desc();
        let inset = desc.thumb_size * 0.5 + SLIDER_THUMB_BLEED;
        assert_eq!(inset, 11.0);
        desc.value = 0.0;
        assert_eq!(desc.thumb_rect().origin.x, 1.0);
        assert!(desc.thumb_rect().origin.x - SLIDER_THUMB_BLEED >= desc.rect.origin.x);
        desc.value = 100.0;
        assert_eq!(desc.thumb_rect().origin.x, 179.0);
        assert!(desc.thumb_rect().max().x + SLIDER_THUMB_BLEED <= desc.rect.max().x);
        desc.value = 50.0;
        assert_eq!(desc.thumb_rect().origin.x, 90.0);
    }

    #[test]
    fn the_pointer_maps_onto_the_value_range() {
        let desc = desc();
        let track = desc.track_rect();
        assert_eq!(value_from_pointer(Vec2::new(0.0, 0.0), &desc), 0.0);
        assert_eq!(
            value_from_pointer(Vec2::new(track.origin.x, 0.0), &desc),
            0.0
        );
        assert_eq!(value_from_pointer(Vec2::new(100.0, 0.0), &desc), 50.0);
        assert_eq!(
            value_from_pointer(Vec2::new(track.max().x, 0.0), &desc),
            100.0
        );
        assert_eq!(value_from_pointer(Vec2::new(200.0, 0.0), &desc), 100.0);
    }

    #[test]
    fn the_pointer_is_clamped_to_the_track() {
        let desc = desc();
        assert_eq!(value_from_pointer(Vec2::new(-500.0, 0.0), &desc), 0.0);
        assert_eq!(value_from_pointer(Vec2::new(500.0, 0.0), &desc), 100.0);
    }

    #[test]
    fn a_step_snaps_relative_to_the_minimum() {
        let desc = SliderDesc::new(Rect::new(0.0, 0.0, 200.0, 32.0), "Size", 0.0, 10.0, 20.0)
            .with_step(0.5);
        let track = desc.track_rect();
        let at_ratio = |ratio: f32| Vec2::new(track.origin.x + track.size.x * ratio, 0.0);
        assert_eq!(value_from_pointer(at_ratio(0.25), &desc), 12.5);
        assert_eq!(value_from_pointer(at_ratio(0.26), &desc), 12.5);
        assert_eq!(value_from_pointer(at_ratio(0.28), &desc), 13.0);
    }

    #[test]
    fn a_stepped_slider_never_leaves_the_range() {
        let desc = SliderDesc::new(Rect::new(0.0, 0.0, 200.0, 32.0), "Size", 0.0, 10.0, 20.0)
            .with_step(3.0);
        let value = value_from_pointer(Vec2::new(200.0, 0.0), &desc);
        assert!(value <= 20.0, "{value} exceeds the upper bound");
        assert!(value >= 10.0);
    }

    #[test]
    fn the_fill_grows_with_the_value() {
        let mut desc = desc();
        let track = desc.track_rect();
        desc.value = 25.0;
        assert_eq!(desc.fill_rect().origin.x, track.origin.x);
        assert_eq!(desc.fill_rect().size.x, track.size.x * 0.25);
        desc.value = 75.0;
        assert_eq!(desc.fill_rect().size.x, track.size.x * 0.75);
    }

    #[test]
    fn the_semantic_node_carries_the_value() {
        let tokens = SliderTokens::standard();
        let output = emit_slider(1, &desc(), ControlState::default(), &[], tokens);
        let a11y = output.a11y.expect("a slider is always reachable");
        assert_eq!(a11y.role, Role::Slider);
        assert_eq!(a11y.value, "50");
    }

    #[test]
    fn a_disabled_slider_leaves_the_hit_set() {
        let tokens = SliderTokens::standard();
        let output = emit_slider(
            1,
            &desc(),
            ControlState {
                disabled: true,
                ..ControlState::default()
            },
            &[],
            tokens,
        );
        assert!(output.hit.is_none());
        assert!(!output.focusable);
    }

    #[test]
    fn a_focused_slider_emits_a_focus_ring() {
        let tokens = SliderTokens::standard();
        let output = emit_slider(
            1,
            &desc(),
            ControlState {
                focused: true,
                focus_visible: true,
                ..ControlState::default()
            },
            &[],
            tokens,
        );
        let fv = output
            .focus_visual
            .expect("keyboard-focused slider must emit declarative FocusVisualSpec");
        assert_eq!(fv.margin, crate::FocusVisualMargin::Slider);
        assert_eq!(fv.rect, desc().rect);
    }

    #[test]
    fn labeled_slider_intrinsic_height_and_track_avoid_label_overlap() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = crate::TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        let labeled_zero = SliderDesc::range(0.0, 100.0, 50.0).label("Volume");
        let unlabeled_zero = SliderDesc::range(0.0, 100.0, 50.0).label("");
        assert_eq!(
            crate::UiWidget::intrinsic_size(&labeled_zero, &mut text_ctx).y,
            44.0
        );
        assert_eq!(
            crate::UiWidget::intrinsic_size(&unlabeled_zero, &mut text_ctx).y,
            32.0
        );

        let labeled = SliderDesc::new(
            Rect::new(10.0, 20.0, 200.0, 44.0),
            "Volume",
            50.0,
            0.0,
            100.0,
        );
        let track = labeled.track_rect();
        let thumb = labeled.thumb_rect();
        let expected_center_y = 20.0 + 20.0 + (44.0 - 20.0) * 0.5;
        assert_eq!(track.origin.y + track.size.y * 0.5, expected_center_y);
        assert!(track.origin.y >= 20.0 + 16.0);
        assert!(thumb.origin.y >= 20.0 + 16.0);
        assert!(thumb.max().y <= 20.0 + 44.0);
        assert_eq!(
            value_from_pointer(Vec2::new(110.0, expected_center_y), &labeled),
            50.0
        );

        let unlabeled = SliderDesc::new(Rect::new(10.0, 20.0, 200.0, 32.0), "", 50.0, 0.0, 100.0);
        let u_track = unlabeled.track_rect();
        assert_eq!(u_track.origin.y + u_track.size.y * 0.5, 20.0 + 16.0);
    }

    #[test]
    fn vertical_slider_intrinsic_size_geometry_pointer_and_keyboard() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = crate::TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        let v_unlabeled = SliderDesc::vertical(50.0, 0.0, 100.0);
        let v_labeled = SliderDesc::vertical(50.0, 0.0, 100.0).label("Gain");
        assert_eq!(v_unlabeled.orientation, SliderOrientation::Vertical);
        let u_size = crate::UiWidget::intrinsic_size(&v_unlabeled, &mut text_ctx);
        let l_size = crate::UiWidget::intrinsic_size(&v_labeled, &mut text_ctx);
        assert!(u_size.x >= unbound_theme::typography::geometry::INPUT_HEIGHT);
        assert!(u_size.y >= 160.0);
        assert_eq!(l_size.y, 160.0 + SLIDER_LABEL_AREA_HEIGHT);

        let mut laid_labeled = v_labeled.clone();
        laid_labeled.rect = Rect::new(0.0, 10.0, 32.0, 180.0);
        let labeled_track = laid_labeled.track_rect();
        let inset = laid_labeled.thumb_size * 0.5 + SLIDER_THUMB_BLEED;
        assert_eq!(
            labeled_track.origin.y,
            10.0 + SLIDER_LABEL_AREA_HEIGHT + inset
        );
        assert_eq!(labeled_track.size.y, 160.0 - inset * 2.0);

        let rect = Rect::new(0.0, 0.0, 32.0, 200.0);
        let mut state = crate::UiWidget::initial_state(&v_unlabeled);
        let reduce_ctx = crate::WidgetReduceCtx::default();
        assert!(
            crate::UiWidget::reduce(
                &v_unlabeled,
                &mut state,
                rect,
                &crate::WidgetInputEvent::PointerDown {
                    button: unbound_input::PointerButton::Left,
                    pos: Vec2::new(16.0, 200.0),
                    click_count: 1,
                    shift: false,
                },
                &reduce_ctx,
            )
            .is_consumed()
        );
        assert_eq!(state, 0.0);
        assert!(
            crate::UiWidget::reduce(
                &v_unlabeled,
                &mut state,
                rect,
                &crate::WidgetInputEvent::PointerDrag {
                    pos: Vec2::new(16.0, 0.0),
                },
                &reduce_ctx,
            )
            .is_consumed()
        );
        assert_eq!(state, 100.0);
        assert!(
            crate::UiWidget::reduce(
                &v_unlabeled,
                &mut state,
                rect,
                &crate::WidgetInputEvent::PointerDrag {
                    pos: Vec2::new(16.0, 100.0),
                },
                &reduce_ctx,
            )
            .is_consumed()
        );
        assert_eq!(state, 50.0);

        let stepped = SliderDesc::vertical(50.0, 0.0, 100.0).with_step(5.0);
        let mut kstate = 50.0_f32;
        let send_cmd = |state: &mut f32, cmd_id: &'static str| {
            crate::UiWidget::reduce(
                &stepped,
                state,
                rect,
                &crate::WidgetInputEvent::Command {
                    id: unbound_input::commands::CommandId::new(cmd_id),
                    phase: unbound_input::TriggerPhase::Press,
                },
                &reduce_ctx,
            )
            .is_consumed()
        };
        assert!(send_cmd(&mut kstate, unbound_input::commands::builtin_commands::NAV_UP));
        assert_eq!(kstate, 55.0);
        assert!(send_cmd(&mut kstate, unbound_input::commands::builtin_commands::NAV_DOWN));
        assert_eq!(kstate, 50.0);
        assert!(send_cmd(&mut kstate, unbound_input::commands::builtin_commands::NAV_HOME));
        assert_eq!(kstate, 0.0);
        assert!(send_cmd(&mut kstate, unbound_input::commands::builtin_commands::NAV_END));
        assert_eq!(kstate, 100.0);
    }

    #[test]
    fn narrow_container_produces_non_negative_track_and_no_nan() {
        for width in [0.0_f32, 10.0, 21.0, 22.0] {
            let h = SliderDesc::new(Rect::new(5.0, 0.0, width, 32.0), "", 50.0, 0.0, 100.0);
            let track = h.track_rect();
            assert!(track.size.x >= 0.0, "width={width}: negative track width");
            assert!(track.size.x.is_finite());
            assert!(track.origin.x.is_finite());
            assert!(track.origin.x >= h.rect.origin.x);
            assert!(track.max().x <= h.rect.max().x);

            let v = value_from_pointer(Vec2::new(5.0 + width * 0.5, 16.0), &h);
            assert!(v.is_finite(), "width={width}: value_from_pointer is NaN");
            assert!((0.0..=100.0).contains(&v));
            assert!(h.fill_rect().size.x >= 0.0);
            assert!(h.fill_rect().size.x.is_finite());
        }

        for height in [0.0_f32, 10.0, 21.0, 22.0] {
            let v = SliderDesc::new(Rect::new(0.0, 5.0, 32.0, height), "", 50.0, 0.0, 100.0)
                .with_orientation(Orientation::Vertical);
            let track = v.track_rect();
            assert!(track.size.y >= 0.0, "height={height}: negative track height");
            assert!(track.size.y.is_finite());
            assert!(track.origin.y.is_finite());
            assert!(track.origin.y >= v.rect.origin.y);
            assert!(track.max().y <= v.rect.max().y);

            let val = value_from_pointer(Vec2::new(16.0, 5.0 + height * 0.5), &v);
            assert!(val.is_finite(), "height={height}: value_from_pointer is NaN");
            assert!((0.0..=100.0).contains(&val));
            assert!(v.fill_rect().size.y >= 0.0);
            assert!(v.fill_rect().size.y.is_finite());
        }
    }
}
