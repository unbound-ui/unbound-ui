
use core::fmt;
use std::sync::Arc;

use unbound_input::CursorKind;
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;

use crate::ergonomics::{TextCtx, UiWidget, WidgetInputEvent, WidgetReduceCtx, WidgetReduceOutcome};
use crate::primitive::outlined;
use crate::scroll::ScrollAxis;
pub use crate::splitter_bar::{SPLIT_DIVIDER, SPLIT_HANDLE, SplitGripStyle};
use crate::splitter_bar::{
    SplitterBarDesc, SplitterBarState, SplitterBarTokens, SplitterLineAlign, emit_splitter_bar,
    splitter_cursor,
};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, WidgetOutput};

pub const SPLIT_OPEN_PANE: f32 = 320.0;

pub const SPLIT_MIN_PANE: f32 = 48.0;

pub const SPLIT_DEFAULT_MIN_RATIO: f32 = 0.20;

pub const SPLIT_DEFAULT_MAX_RATIO: f32 = 0.80;

pub const SPLIT_DEFAULT_MIN_PANE_EXTENT: f32 = 180.0;

const KEY_STEP: f32 = 0.02;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitSide {
    First,
    Second,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SplitLayout {
    pub first: Rect,
    pub gutter: Rect,
    pub second: Rect,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SplitPaneDesc {
    pub rect: Rect,
    pub axis: ScrollAxis,
    pub min_first: f32,
    pub min_second: f32,
    pub min_ratio: f32,
    pub max_ratio: f32,
    pub handle_size: f32,
    pub divider_size: f32,
    pub snap_to_equal: bool,
    pub top_dead_zone: f32,
    pub show_divider: bool,
    pub idle_visible: bool,
    pub grip_style: SplitGripStyle,
    pub z: u16,
}

impl SplitPaneDesc {
    #[must_use]
    pub fn new(rect: Rect, axis: ScrollAxis) -> Self {
        Self {
            rect,
            axis,
            min_first: SPLIT_MIN_PANE,
            min_second: SPLIT_MIN_PANE,
            min_ratio: 0.0,
            max_ratio: 1.0,
            handle_size: SPLIT_HANDLE,
            divider_size: SPLIT_DIVIDER,
            snap_to_equal: false,
            top_dead_zone: 0.0,
            show_divider: true,
            idle_visible: true,
            grip_style: SplitGripStyle::Dots,
            z: 400,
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
    pub fn with_minimums(mut self, first: f32, second: f32) -> Self {
        self.min_first = first.max(0.0);
        self.min_second = second.max(0.0);
        self
    }

    #[must_use]
    pub fn with_ratio_bounds(mut self, min_ratio: f32, max_ratio: f32) -> Self {
        let low = min_ratio.clamp(0.0, 1.0);
        let high = max_ratio.clamp(0.0, 1.0);
        if low <= high {
            self.min_ratio = low;
            self.max_ratio = high;
        } else {
            let mid = (low + high) * 0.5;
            self.min_ratio = mid;
            self.max_ratio = mid;
        }
        self
    }

    #[must_use]
    pub fn with_min_ratio(self, min_ratio: f32) -> Self {
        let max_r = self.max_ratio.max(min_ratio.clamp(0.0, 1.0));
        self.with_ratio_bounds(min_ratio, max_r)
    }

    #[must_use]
    pub fn with_max_ratio(self, max_ratio: f32) -> Self {
        let min_r = self.min_ratio.min(max_ratio.clamp(0.0, 1.0));
        self.with_ratio_bounds(min_r, max_ratio)
    }

    #[must_use]
    pub fn with_handle(mut self, handle: f32) -> Self {
        self.handle_size = handle.max(1.0);
        self
    }

    #[must_use]
    pub fn with_divider_size(mut self, divider: f32) -> Self {
        self.divider_size = divider.clamp(1.0, 2.0);
        self
    }

    #[must_use]
    pub fn with_snap_to_equal(mut self, enabled: bool) -> Self {
        self.snap_to_equal = enabled;
        self
    }

    #[must_use]
    pub fn with_top_dead_zone(mut self, top_dead_zone: f32) -> Self {
        self.top_dead_zone = top_dead_zone.max(0.0);
        self
    }

    #[must_use]
    pub fn with_divider(mut self, show: bool) -> Self {
        self.show_divider = show;
        self
    }

    #[must_use]
    pub fn with_idle_visible(mut self, visible: bool) -> Self {
        self.idle_visible = visible;
        self
    }

    #[must_use]
    pub fn with_grip_style(mut self, style: SplitGripStyle) -> Self {
        self.grip_style = style;
        self
    }

    #[must_use]
    pub fn is_horizontal(&self) -> bool {
        !matches!(self.axis, ScrollAxis::Vertical)
    }

    #[must_use]
    pub fn cursor(&self) -> CursorKind {
        splitter_cursor(self.axis)
    }

    #[must_use]
    pub fn snap_threshold_px(&self) -> f32 {
        self.handle_size * 2.0
    }

    #[must_use]
    pub fn interactive_gutter(&self, gutter: Rect) -> Rect {
        if !self.is_horizontal() {
            return gutter;
        }
        let dead = self.top_dead_zone.max(0.0).min(gutter.size.y);
        Rect::new(
            gutter.origin.x,
            gutter.origin.y + dead,
            gutter.size.x,
            (gutter.size.y - dead).max(0.0),
        )
    }

    #[must_use]
    pub fn split_length(&self) -> f32 {
        let total = if self.is_horizontal() {
            self.rect.size.x
        } else {
            self.rect.size.y
        };
        (total - self.handle_size).max(0.0)
    }

    #[must_use]
    pub fn ratio_bounds(&self) -> (f32, f32) {
        let r_low = self.min_ratio.clamp(0.0, 1.0);
        let r_high = self.max_ratio.clamp(0.0, 1.0);
        let length = self.split_length();
        if length <= 0.0 {
            return if r_low > r_high {
                let mid = (r_low + r_high) * 0.5;
                (mid, mid)
            } else {
                (r_low, r_high)
            };
        }
        let min_first = self.min_first.max(0.0);
        let min_second = self.min_second.max(0.0);
        let (eff_first, eff_second) = if min_first + min_second > length {
            let half = length * 0.5;
            (half, half)
        } else {
            (min_first, min_second)
        };
        let px_low = (eff_first / length).clamp(0.0, 1.0);
        let px_high = (1.0 - eff_second / length).clamp(0.0, 1.0);
        let low = px_low.max(r_low);
        let high = px_high.min(r_high);
        if low > high {
            let mid = ((low + high) * 0.5).clamp(0.0, 1.0);
            (mid, mid)
        } else {
            (low, high)
        }
    }

    #[must_use]
    pub fn clamp_ratio(&self, ratio: f32) -> f32 {
        let (low, high) = self.ratio_bounds();
        ratio.clamp(low, high)
    }

    #[must_use]
    pub fn ratio_at(&self, pointer: Vec2) -> f32 {
        let length = self.split_length();
        if length <= 0.0 {
            return 0.0;
        }
        let offset = if self.is_horizontal() {
            pointer.x - self.rect.origin.x
        } else {
            pointer.y - self.rect.origin.y
        };
        self.clamp_ratio(offset / length)
    }

    #[must_use]
    pub fn resolve_drag_ratio(&self, pointer: Vec2) -> (f32, bool) {
        let length = self.split_length();
        if length <= 0.0 {
            return (self.clamp_ratio(0.5), false);
        }
        let center_offset = if self.is_horizontal() {
            pointer.x - self.rect.origin.x - self.handle_size * 0.5
        } else {
            pointer.y - self.rect.origin.y - self.handle_size * 0.5
        };
        let clamped = self.clamp_ratio(center_offset / length);
        if self.snap_to_equal {
            let equal_ratio = self.clamp_ratio(0.5);
            let dist_px = (clamped - equal_ratio).abs() * length;
            if dist_px <= self.snap_threshold_px() {
                return (equal_ratio, true);
            }
        }
        (clamped, false)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SplitPaneState {
    pub ratio: f32,
    pub preview_ratio: Option<f32>,
    pub dragging: bool,
    pub snapped: bool,
    pub collapsed: Option<SplitSide>,
    drag_origin: Option<f32>,
}

impl Default for SplitPaneState {
    fn default() -> Self {
        Self::new(0.5)
    }
}

impl SplitPaneState {
    #[must_use]
    pub fn new(ratio: f32) -> Self {
        Self {
            ratio: ratio.clamp(0.0, 1.0),
            preview_ratio: None,
            dragging: false,
            snapped: false,
            collapsed: None,
            drag_origin: None,
        }
    }

    pub fn sync_controlled_ratio(&mut self, desc: &SplitPaneDesc, controlled_ratio: f32) {
        if self.dragging {
            return;
        }
        self.ratio = desc.clamp_ratio(controlled_ratio);
        self.preview_ratio = None;
        self.snapped = false;
    }

    #[must_use]
    pub fn effective_ratio(&self, desc: &SplitPaneDesc) -> f32 {
        if self.dragging {
            return desc.clamp_ratio(self.preview_ratio.unwrap_or(self.ratio));
        }
        match self.collapsed {
            Some(SplitSide::First) => 0.0,
            Some(SplitSide::Second) => 1.0,
            None => desc.clamp_ratio(self.ratio),
        }
    }

    #[must_use]
    pub fn layout(&self, desc: &SplitPaneDesc) -> SplitLayout {
        let length = desc.split_length();
        let first_len = length * self.effective_ratio(desc);
        let handle = desc.handle_size;
        if desc.is_horizontal() {
            let x = desc.rect.origin.x;
            let y = desc.rect.origin.y;
            let h = desc.rect.size.y;
            SplitLayout {
                first: Rect::new(x, y, first_len, h),
                gutter: Rect::new(x + first_len, y, handle, h),
                second: Rect::new(x + first_len + handle, y, (length - first_len).max(0.0), h),
            }
        } else {
            let x = desc.rect.origin.x;
            let y = desc.rect.origin.y;
            let w = desc.rect.size.x;
            SplitLayout {
                first: Rect::new(x, y, w, first_len),
                gutter: Rect::new(x, y + first_len, w, handle),
                second: Rect::new(x, y + first_len + handle, w, (length - first_len).max(0.0)),
            }
        }
    }

    pub fn begin_drag(&mut self, desc: &SplitPaneDesc, pointer: Vec2) {
        self.dragging = true;
        self.snapped = false;
        self.drag_origin = Some(if desc.is_horizontal() {
            pointer.x
        } else {
            pointer.y
        });
        self.collapsed = None;
        self.preview_ratio = Some(desc.clamp_ratio(self.ratio));
    }

    pub fn drag_to_preview(&mut self, desc: &SplitPaneDesc, pointer: Vec2) {
        if !self.dragging {
            return;
        }
        let (next, snapped) = desc.resolve_drag_ratio(pointer);
        self.preview_ratio = Some(next);
        self.snapped = snapped;
    }

    pub fn drag_to(&mut self, desc: &SplitPaneDesc, pointer: Vec2) {
        if !self.dragging {
            return;
        }
        let next = desc.ratio_at(pointer);
        self.ratio = next;
        self.preview_ratio = Some(next);
        self.snapped = false;
    }

    pub fn commit_drag(&mut self, desc: &SplitPaneDesc) -> Option<f32> {
        if !self.dragging {
            return None;
        }
        let before = desc.clamp_ratio(self.ratio);
        let committed = desc.clamp_ratio(self.preview_ratio.unwrap_or(self.ratio));
        self.ratio = committed;
        self.preview_ratio = None;
        self.dragging = false;
        self.snapped = false;
        self.drag_origin = None;
        ((committed - before).abs() > 1e-5).then_some(committed)
    }

    pub fn end_drag(&mut self) {
        if let Some(preview) = self.preview_ratio.take() {
            self.ratio = preview.clamp(0.0, 1.0);
        }
        self.dragging = false;
        self.snapped = false;
        self.drag_origin = None;
    }

    pub fn reset_to_equal(&mut self, desc: &SplitPaneDesc) -> f32 {
        let target = desc.clamp_ratio(0.5);
        self.ratio = target;
        self.preview_ratio = None;
        self.dragging = false;
        self.snapped = false;
        self.collapsed = None;
        self.drag_origin = None;
        target
    }

    pub fn toggle_collapsed(&mut self, side: SplitSide) {
        self.collapsed = if self.collapsed == Some(side) {
            None
        } else {
            Some(side)
        };
        self.dragging = false;
        self.preview_ratio = None;
        self.snapped = false;
        self.drag_origin = None;
    }

    pub fn expand(&mut self) {
        self.collapsed = None;
    }

    pub fn nudge(&mut self, desc: &SplitPaneDesc, pixels: f32) {
        let length = desc.split_length();
        if length <= 0.0 {
            return;
        }
        self.collapsed = None;
        self.preview_ratio = None;
        self.snapped = false;
        self.ratio = desc.clamp_ratio(self.ratio + pixels / length);
    }

    #[must_use]
    pub fn key_step() -> f32 {
        KEY_STEP
    }

    #[must_use]
    pub fn drag_origin(&self) -> Option<f32> {
        self.drag_origin
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitKey {
    Back,
    Forward,
    Collapse,
    Expand,
}

pub fn reduce_split_key(desc: &SplitPaneDesc, state: &mut SplitPaneState, key: SplitKey) -> bool {
    match key {
        SplitKey::Back => {
            let before = (state.ratio, state.collapsed);
            state.nudge(desc, -desc.split_length() * KEY_STEP);
            before != (state.ratio, state.collapsed)
        }
        SplitKey::Forward => {
            let before = (state.ratio, state.collapsed);
            state.nudge(desc, desc.split_length() * KEY_STEP);
            before != (state.ratio, state.collapsed)
        }
        SplitKey::Collapse => {
            if state.collapsed == Some(SplitSide::Second) {
                false
            } else {
                state.toggle_collapsed(SplitSide::Second);
                true
            }
        }
        SplitKey::Expand => {
            if state.collapsed.is_some() {
                state.expand();
                true
            } else {
                false
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SplitPaneTokens {
    pub track: Token,
    pub track_active: Token,
    pub grip: Token,
    pub grip_active: Token,
    pub focus_ring: Token,
}

impl SplitPaneTokens {
    #[must_use]
    pub fn standard() -> Self {
        Self {
            track: Token::DIVIDER,
            track_active: Token::PRIMARY,
            grip: Token::OUTLINE,
            grip_active: Token::PRIMARY,
            focus_ring: Token::FOCUS_RING,
        }
    }
}

impl From<SplitPaneTokens> for SplitterBarTokens {
    fn from(tokens: SplitPaneTokens) -> Self {
        Self {
            track: tokens.track,
            track_active: tokens.track_active,
            grip: tokens.grip,
            grip_active: tokens.grip_active,
            focus_ring: tokens.focus_ring,
        }
    }
}

#[must_use]
pub fn emit_split_pane(
    node: u64,
    desc: &SplitPaneDesc,
    state: &SplitPaneState,
    control: ControlState,
    tokens: SplitPaneTokens,
) -> WidgetOutput {
    draw_split_pane_with_gutter(node, desc, state, control, tokens, None)
}

#[must_use]
pub fn emit_split_pane_with_gutter(
    node: u64,
    desc: &SplitPaneDesc,
    state: &SplitPaneState,
    control: ControlState,
    tokens: SplitPaneTokens,
    gutter_override: Option<Rect>,
) -> WidgetOutput {
    draw_split_pane_with_gutter(node, desc, state, control, tokens, gutter_override)
}

#[must_use]
fn draw_split_pane_with_gutter(
    node: u64,
    desc: &SplitPaneDesc,
    state: &SplitPaneState,
    control: ControlState,
    tokens: SplitPaneTokens,
    gutter_override: Option<Rect>,
) -> WidgetOutput {
    let mut layout = state.layout(desc);
    if let Some(gutter) = gutter_override.filter(|g| g.width() > 0.0 && g.height() > 0.0) {
        layout.gutter = gutter;
    }
    let interactive_gutter = desc.interactive_gutter(layout.gutter);
    let percent = (state.effective_ratio(desc) * 100.0).round();
    let bar_desc = SplitterBarDesc::new(interactive_gutter, desc.axis)
        .with_align(SplitterLineAlign::Center)
        .with_grip_style(desc.grip_style)
        .with_idle_visible(desc.idle_visible)
        .with_show_divider(desc.show_divider)
        .with_divider_size(desc.divider_size)
        .with_hit_layer(CONTROL_LAYER)
        .with_z(desc.z)
        .with_a11y_label("Split pane divider")
        .with_numeric_range(f64::from(percent), 0.0, 100.0, Some(5.0))
        .with_value_text(format!("{percent:.0}%"));
    let bar_state = SplitterBarState {
        dragging: state.dragging,
        snapped: state.dragging && state.snapped,
        drag_origin: state.drag_origin,
    };
    emit_splitter_bar(node, &bar_desc, bar_state, control, tokens.into())
}

#[must_use]
pub fn emit_split_pane_panes(
    desc: &SplitPaneDesc,
    state: &SplitPaneState,
    fill: Token,
    surface_token: Token,
) -> WidgetOutput {
    let layout = state.layout(desc);
    let mut primitives = Vec::with_capacity(2);
    if layout.first.size.x > 0.0 && layout.first.size.y > 0.0 {
        primitives.push(outlined(
            layout.first,
            0.0,
            fill,
            surface_token,
            1.0,
            0.0,
            desc.z,
        ));
    }
    if layout.second.size.x > 0.0 && layout.second.size.y > 0.0 {
        primitives.push(outlined(
            layout.second,
            0.0,
            fill,
            surface_token,
            1.0,
            0.0,
            desc.z,
        ));
    }
    WidgetOutput {
        primitives,
        payloads: Vec::new(),
        hit: None,
        a11y: None,
        focusable: false,
        ..Default::default()
    }
}

#[derive(Clone)]
pub struct SplitPane {
    pub desc: SplitPaneDesc,
    pub initial_ratio: f32,
    pub tokens: SplitPaneTokens,
    pub paint_panes: bool,
    pub pane_fill: Token,
    pub pane_border: Token,
    pub gutter_rect: Option<Rect>,
    pub keyboard_resize: bool,
    on_ratio_change: Option<Arc<dyn Fn(f32) + Send + Sync>>,
    on_ratio_commit: Option<Arc<dyn Fn(f32) + Send + Sync>>,
    on_drag_start: Option<Arc<dyn Fn() + Send + Sync>>,
    on_handle_double_click: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl fmt::Debug for SplitPane {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SplitPane")
            .field("desc", &self.desc)
            .field("initial_ratio", &self.initial_ratio)
            .field("tokens", &self.tokens)
            .field("paint_panes", &self.paint_panes)
            .field("keyboard_resize", &self.keyboard_resize)
            .field("has_on_ratio_change", &self.on_ratio_change.is_some())
            .field("has_on_ratio_commit", &self.on_ratio_commit.is_some())
            .field("has_on_drag_start", &self.on_drag_start.is_some())
            .field(
                "has_on_handle_double_click",
                &self.on_handle_double_click.is_some(),
            )
            .finish()
    }
}

impl SplitPane {
    #[must_use]
    pub fn new(axis: ScrollAxis) -> Self {
        let desc = SplitPaneDesc::new(Rect::ZERO, axis)
            .with_ratio_bounds(SPLIT_DEFAULT_MIN_RATIO, SPLIT_DEFAULT_MAX_RATIO)
            .with_minimums(SPLIT_DEFAULT_MIN_PANE_EXTENT, SPLIT_DEFAULT_MIN_PANE_EXTENT)
            .with_snap_to_equal(true);
        Self {
            desc,
            initial_ratio: 0.5,
            tokens: SplitPaneTokens::standard(),
            paint_panes: false,
            pane_fill: Token::SURFACE_RAISED,
            pane_border: Token::DIVIDER,
            gutter_rect: None,
            keyboard_resize: true,
            on_ratio_change: None,
            on_ratio_commit: None,
            on_drag_start: None,
            on_handle_double_click: None,
        }
    }

    #[must_use]
    pub fn with_gutter_rect(mut self, gutter: Rect) -> Self {
        self.gutter_rect = Some(gutter);
        self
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
    pub fn with_rect(rect: Rect, axis: ScrollAxis) -> Self {
        let mut pane = Self::new(axis);
        pane.desc.rect = rect;
        pane
    }

    #[must_use]
    pub fn with_ratio(mut self, ratio: f32) -> Self {
        self.initial_ratio = ratio.clamp(0.0, 1.0);
        self
    }

    #[must_use]
    pub fn with_ratio_bounds(mut self, min_ratio: f32, max_ratio: f32) -> Self {
        self.desc = self.desc.with_ratio_bounds(min_ratio, max_ratio);
        self
    }

    #[must_use]
    pub fn with_min_ratio(mut self, min_ratio: f32) -> Self {
        self.desc = self.desc.with_min_ratio(min_ratio);
        self
    }

    #[must_use]
    pub fn with_max_ratio(mut self, max_ratio: f32) -> Self {
        self.desc = self.desc.with_max_ratio(max_ratio);
        self
    }

    #[must_use]
    pub fn with_minimums(mut self, first: f32, second: f32) -> Self {
        self.desc = self.desc.with_minimums(first, second);
        self
    }

    #[must_use]
    pub fn with_handle_size(mut self, handle_size: f32) -> Self {
        self.desc = self.desc.with_handle(handle_size);
        self
    }

    #[must_use]
    pub fn with_divider_size(mut self, divider_size: f32) -> Self {
        self.desc = self.desc.with_divider_size(divider_size);
        self
    }

    #[must_use]
    pub fn with_idle_visible(mut self, visible: bool) -> Self {
        self.desc = self.desc.with_idle_visible(visible);
        self
    }

    #[must_use]
    pub fn with_snap_to_equal(mut self, enabled: bool) -> Self {
        self.desc = self.desc.with_snap_to_equal(enabled);
        self
    }

    #[must_use]
    pub fn with_top_dead_zone(mut self, top_dead_zone: f32) -> Self {
        self.desc = self.desc.with_top_dead_zone(top_dead_zone);
        self
    }

    #[must_use]
    pub fn with_tokens(mut self, tokens: SplitPaneTokens) -> Self {
        self.tokens = tokens;
        self
    }

    #[must_use]
    pub fn with_panes_background(mut self, fill: Token, border: Token) -> Self {
        self.paint_panes = true;
        self.pane_fill = fill;
        self.pane_border = border;
        self
    }

    #[must_use]
    pub fn with_z(mut self, z: u16) -> Self {
        self.desc.z = z;
        self
    }

    #[must_use]
    pub fn with_keyboard_resize(mut self, enabled: bool) -> Self {
        self.keyboard_resize = enabled;
        self
    }

    #[must_use]
    pub fn on_ratio_change(mut self, cb: impl Fn(f32) + Send + Sync + 'static) -> Self {
        self.on_ratio_change = Some(Arc::new(cb));
        self
    }

    #[must_use]
    pub fn on_ratio_commit(mut self, cb: impl Fn(f32) + Send + Sync + 'static) -> Self {
        self.on_ratio_commit = Some(Arc::new(cb));
        self
    }

    #[must_use]
    pub fn on_drag_start(mut self, cb: impl Fn() + Send + Sync + 'static) -> Self {
        self.on_drag_start = Some(Arc::new(cb));
        self
    }

    #[must_use]
    pub fn on_handle_double_click(mut self, cb: impl Fn() + Send + Sync + 'static) -> Self {
        self.on_handle_double_click = Some(Arc::new(cb));
        self
    }

    #[must_use]
    pub fn layout_in(&self, state: &SplitPaneState, rect: Rect) -> SplitLayout {
        let mut desc = self.desc.clone();
        desc.rect = rect;
        state.layout(&desc)
    }

    fn notify_if_changed(&self, prev_ratio: f32, new_ratio: f32) {
        if (new_ratio - prev_ratio).abs() > 1e-5 {
            if let Some(cb) = &self.on_ratio_change {
                cb(new_ratio);
            }
        }
    }

    fn notify_commit(&self, committed_ratio: f32) {
        if let Some(cb) = &self.on_ratio_commit {
            cb(committed_ratio);
        }
    }
}

impl UiWidget for SplitPane {
    type State = SplitPaneState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::LeafAction { activation: unbound_input::ActivationPolicy::None };

    fn claims_pointer_drag(&self) -> bool {
        true
    }

    fn initial_state(&self) -> Self::State {
        SplitPaneState::new(self.desc.clamp_ratio(self.initial_ratio))
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(
            self.desc.rect.width().max(240.0),
            self.desc.rect.height().max(160.0),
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
            let mut desc = self.desc.clone();
            desc.rect = rect;
            let prev_ratio = state.effective_ratio(&desc);
            let prev_dragging = state.dragging;
            let prev_collapsed = state.collapsed;
            let prev_snapped = state.snapped;
            let mut committed: Option<f32> = None;
            let mut custom_double_clicked = false;

            match event {
                WidgetInputEvent::PointerDown {
                    pos, click_count, ..
                } => {
                    let base_gutter = self
                        .gutter_rect
                        .unwrap_or_else(|| state.layout(&desc).gutter);
                    let hit_gutter = desc.interactive_gutter(base_gutter);
                    if hit_gutter.contains_point(*pos) {
                        if *click_count >= 2 {
                            if let Some(cb) = &self.on_handle_double_click {
                                state.end_drag();
                                cb();
                                custom_double_clicked = true;
                            } else {
                                let reset_ratio = state.reset_to_equal(&desc);
                                if (reset_ratio - prev_ratio).abs() > 1e-5 {
                                    committed = Some(reset_ratio);
                                }
                            }
                        } else {
                            state.begin_drag(&desc, *pos);
                            if !prev_dragging
                                && state.dragging
                                && let Some(cb) = &self.on_drag_start
                            {
                                cb();
                            }
                        }
                    }
                }
                WidgetInputEvent::PointerDrag { pos } => {
                    if state.dragging {
                        state.drag_to_preview(&desc, *pos);
                    }
                }
                WidgetInputEvent::PointerUp { .. } => {
                    if state.dragging {
                        committed = state.commit_drag(&desc);
                    }
                }
                WidgetInputEvent::PointerCancel => {
                    if state.dragging {
                        state.end_drag();
                    }
                }
                WidgetInputEvent::Command { id, .. } if self.keyboard_resize => {
                    use unbound_input::commands::builtin_commands as bc;
                    let split_key = match (desc.is_horizontal(), id.as_str()) {
                        (true, bc::NAV_LEFT) => Some(SplitKey::Back),
                        (true, bc::NAV_RIGHT) => Some(SplitKey::Forward),
                        (false, bc::NAV_UP) => Some(SplitKey::Back),
                        (false, bc::NAV_DOWN) => Some(SplitKey::Forward),
                        _ => None,
                    };
                    if let Some(k) = split_key {
                        if reduce_split_key(&desc, state, k) {
                            committed = Some(state.effective_ratio(&desc));
                        }
                    }
                }
                _ => {}
            }

            let new_ratio = state.effective_ratio(&desc);
            self.notify_if_changed(prev_ratio, new_ratio);
            if let Some(ratio) = committed {
                self.notify_commit(ratio);
            }
            (new_ratio - prev_ratio).abs() > 1e-5
                || state.dragging != prev_dragging
                || state.collapsed != prev_collapsed
                || state.snapped != prev_snapped
                || committed.is_some()
                || custom_double_clicked
        };
        WidgetReduceOutcome::from_consumed(consumed)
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
        let mut out =
            draw_split_pane_with_gutter(node, &desc, state, control, self.tokens, self.gutter_rect);
        if self.paint_panes {
            let panes = emit_split_pane_panes(&desc, state, self.pane_fill, self.pane_border);
            let mut merged = Vec::with_capacity(panes.primitives.len() + out.primitives.len());
            merged.extend(panes.primitives);
            merged.extend(out.primitives);
            out.primitives = merged;
        }
        out
    }
}

impl SplitPaneDesc {
    #[must_use]
    pub fn horizontal_pane() -> Self {
        Self::horizontal(Rect::ZERO)
    }

    #[must_use]
    pub fn vertical_pane() -> Self {
        Self::vertical(Rect::ZERO)
    }
}

impl UiWidget for SplitPaneDesc {
    type State = crate::split_pane::SplitPaneState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::LeafAction { activation: unbound_input::ActivationPolicy::None };

    fn claims_pointer_drag(&self) -> bool {
        true
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(240.0), self.rect.height().max(160.0))
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            let mut desc = self.clone();
            desc.rect = rect;
            match event {
                WidgetInputEvent::PointerDown { pos, .. } => {
                    state.begin_drag(&desc, *pos);
                    true
                }
                WidgetInputEvent::PointerDrag { pos } => {
                    if state.dragging {
                        state.drag_to(&desc, *pos);
                        return WidgetReduceOutcome::consumed();
                    }
                    false
                }
                WidgetInputEvent::PointerUp { .. } | WidgetInputEvent::PointerCancel => {
                    if state.dragging {
                        state.end_drag();
                        return WidgetReduceOutcome::consumed();
                    }
                    false
                }
                _ => false,
            }
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        crate::split_pane::emit_split_pane(
            node,
            &desc,
            state,
            control,
            crate::split_pane::SplitPaneTokens::standard(),
        )
    }
}

#[cfg(test)]
mod tests {
    use accesskit::Role;

    use super::*;
    use crate::PointerPhase;

    fn desc() -> SplitPaneDesc {
        SplitPaneDesc::horizontal(Rect::new(0.0, 0.0, 500.0, 300.0))
    }

    #[test]
    fn the_gutter_separates_two_disjoint_panes() {
        let desc = desc();
        let layout = SplitPaneState::new(0.5).layout(&desc);
        assert_eq!(layout.first.origin.x, 0.0);
        assert_eq!(layout.first.size.x, 246.0);
        assert_eq!(layout.gutter.origin.x, 246.0);
        assert_eq!(layout.gutter.size.x, 8.0);
        assert_eq!(layout.second.origin.x, 254.0);
        assert_eq!(layout.second.size.x, 246.0);
    }

    #[test]
    fn a_vertical_split_stacks_along_y() {
        let desc = SplitPaneDesc::vertical(Rect::new(0.0, 0.0, 300.0, 500.0));
        let layout = SplitPaneState::new(0.25).layout(&desc);
        assert_eq!(layout.first.size.y, 123.0);
        assert_eq!(layout.gutter.origin.y, 123.0);
        assert_eq!(layout.gutter.size.y, 8.0);
        assert_eq!(layout.second.origin.y, 131.0);
        assert_eq!(layout.second.size.y, 369.0);
    }

    #[test]
    fn the_minimum_sizes_clamp_the_ratio() {
        let desc = desc().with_minimums(100.0, 100.0);
        let mut state = SplitPaneState::new(0.5);
        assert_eq!(state.effective_ratio(&desc), 0.5);

        state.drag_to(&desc, Vec2::new(0.0, 0.0));
        assert_eq!(state.effective_ratio(&desc), 0.5, "drag_to needs a begin");

        state.begin_drag(&desc, Vec2::new(250.0, 150.0));
        state.drag_to(&desc, Vec2::new(0.0, 150.0));
        assert!((state.effective_ratio(&desc) - 100.0 / 492.0).abs() < 1e-4);

        state.drag_to(&desc, Vec2::new(500.0, 150.0));
        assert!((state.effective_ratio(&desc) - (1.0 - 100.0 / 492.0)).abs() < 1e-4);
    }

    #[test]
    fn dragging_follows_the_pointer_and_ends_on_release() {
        let desc = desc();
        let mut state = SplitPaneState::new(0.5);
        state.begin_drag(&desc, Vec2::new(246.0, 150.0));
        assert!(state.dragging);
        state.drag_to(&desc, Vec2::new(123.0, 150.0));
        assert!((state.ratio - 0.25).abs() < 1e-4);
        assert!((state.layout(&desc).first.size.x - 123.0).abs() < 1e-4);
        state.end_drag();
        assert!(!state.dragging);
        state.drag_to(&desc, Vec2::new(400.0, 150.0));
        assert!((state.ratio - 0.25).abs() < 1e-4, "released drag is inert");
    }

    #[test]
    fn double_click_collapses_and_restores_the_second_pane() {
        let desc = desc();
        let mut state = SplitPaneState::new(0.5);
        state.toggle_collapsed(SplitSide::Second);
        assert_eq!(state.collapsed, Some(SplitSide::Second));
        let layout = state.layout(&desc);
        assert_eq!(layout.second.size.x, 0.0);
        assert_eq!(layout.first.size.x, 492.0);
        assert_eq!(layout.gutter.origin.x, 492.0);

        state.toggle_collapsed(SplitSide::Second);
        assert_eq!(state.collapsed, None);
        assert!((state.layout(&desc).first.size.x - 246.0).abs() < 1e-4);
    }

    #[test]
    fn collapsing_the_first_pane_moves_the_gutter_to_the_origin() {
        let desc = desc();
        let mut state = SplitPaneState::new(0.5);
        state.toggle_collapsed(SplitSide::First);
        let layout = state.layout(&desc);
        assert_eq!(layout.first.size.x, 0.0);
        assert_eq!(layout.gutter.origin.x, 0.0);
        assert_eq!(layout.second.origin.x, 8.0);
        assert_eq!(layout.second.size.x, 492.0);
    }

    #[test]
    fn dragging_a_collapsed_split_expands_it() {
        let desc = desc();
        let mut state = SplitPaneState::new(0.5);
        state.toggle_collapsed(SplitSide::Second);
        state.begin_drag(&desc, Vec2::new(492.0, 150.0));
        assert_eq!(state.collapsed, None);
        assert!(state.dragging);
    }

    #[test]
    fn the_gutter_is_pickable_with_the_resize_cursor() {
        let desc = desc();
        let tokens = SplitPaneTokens::standard();
        let output = emit_split_pane(
            7,
            &desc,
            &SplitPaneState::new(0.5),
            ControlState::default(),
            tokens,
        );
        let hit = output.hit.expect("the gutter is always pickable");
        assert_eq!(hit.node, 7);
        assert_eq!(hit.cursor, Some(CursorKind::ResizeEastWest));
        assert!(output.focusable);
        let a11y = output.a11y.expect("a splitter is reachable");
        assert_eq!(a11y.role, Role::Splitter);
        assert_eq!(a11y.value, "50%");
    }

    #[test]
    fn a_vertical_split_uses_the_north_south_cursor() {
        let desc = SplitPaneDesc::vertical(Rect::new(0.0, 0.0, 200.0, 400.0));
        let output = emit_split_pane(
            1,
            &desc,
            &SplitPaneState::new(0.5),
            ControlState::default(),
            SplitPaneTokens::standard(),
        );
        assert_eq!(
            output.hit.expect("pickable").cursor,
            Some(CursorKind::ResizeNorthSouth)
        );
    }

    #[test]
    fn a_hovered_gutter_paints_the_active_tokens() {
        let desc = desc();
        let tokens = SplitPaneTokens::standard();
        let output = emit_split_pane(
            1,
            &desc,
            &SplitPaneState::new(0.5),
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            tokens,
        );
        assert_eq!(
            output.primitives[0].fill_token_or_uv,
            tokens.track_active.raw() as u32
        );
    }

    #[test]
    fn a_disabled_split_is_not_pickable() {
        let desc = desc();
        let output = emit_split_pane(
            1,
            &desc,
            &SplitPaneState::new(0.5),
            ControlState {
                disabled: true,
                ..ControlState::default()
            },
            SplitPaneTokens::standard(),
        );
        assert!(output.hit.is_none());
        assert!(!output.focusable);
    }

    #[test]
    fn arrow_keys_nudge_and_saturate_at_the_minimums() {
        let desc = desc().with_minimums(50.0, 50.0);
        let mut state = SplitPaneState::new(0.5);
        assert!(reduce_split_key(&desc, &mut state, SplitKey::Forward));
        assert!((state.ratio - 0.52).abs() < 1e-4);
        for _ in 0..200 {
            reduce_split_key(&desc, &mut state, SplitKey::Forward);
        }
        assert!((state.effective_ratio(&desc) - (1.0 - 50.0 / 492.0)).abs() < 1e-4);
    }

    #[test]
    fn collapse_and_expand_keys_are_idempotent() {
        let desc = desc();
        let mut state = SplitPaneState::new(0.5);
        assert!(reduce_split_key(&desc, &mut state, SplitKey::Collapse));
        assert!(!reduce_split_key(&desc, &mut state, SplitKey::Collapse));
        assert!(reduce_split_key(&desc, &mut state, SplitKey::Expand));
        assert!(!reduce_split_key(&desc, &mut state, SplitKey::Expand));
        state.expand();
        assert!(!reduce_split_key(&desc, &mut state, SplitKey::Expand));
    }

    #[test]
    fn impossible_minimums_collapse_to_the_midpoint() {
        let desc =
            SplitPaneDesc::horizontal(Rect::new(0.0, 0.0, 100.0, 50.0)).with_minimums(200.0, 200.0);
        let (low, high) = desc.ratio_bounds();
        assert_eq!(low, high);
        assert_eq!(desc.clamp_ratio(0.1), 0.5);
    }

    #[test]
    fn split_pane_widget_drags_clamps_and_fires_preview_and_commit_callbacks() {
        use std::sync::atomic::{AtomicU32, Ordering};
        let preview_calls = Arc::new(AtomicU32::new(0));
        let commit_calls = Arc::new(AtomicU32::new(0));
        let last_preview = Arc::new(std::sync::Mutex::new(0.0_f32));
        let last_commit = Arc::new(std::sync::Mutex::new(0.0_f32));
        let preview_calls_c = Arc::clone(&preview_calls);
        let commit_calls_c = Arc::clone(&commit_calls);
        let last_preview_c = Arc::clone(&last_preview);
        let last_commit_c = Arc::clone(&last_commit);

        let rect = Rect::new(0.0, 0.0, 1000.0, 200.0);
        let widget = SplitPane::with_rect(rect, ScrollAxis::Horizontal)
            .with_ratio(0.5)
            .with_ratio_bounds(0.2, 0.8)
            .with_handle_size(8.0)
            .with_divider_size(2.0)
            .on_ratio_change(move |r| {
                preview_calls_c.fetch_add(1, Ordering::Relaxed);
                *last_preview_c.lock().expect("lock") = r;
            })
            .on_ratio_commit(move |r| {
                commit_calls_c.fetch_add(1, Ordering::Relaxed);
                *last_commit_c.lock().expect("lock") = r;
            });

        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 0,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        let mut state = widget.initial_state();
        let out = widget.emit_laid_out(1, rect, ControlState::default(), &state, &mut text_ctx);
        let hit = out.hit.expect("split pane gutter hit");
        assert_eq!(hit.cursor, Some(CursorKind::ResizeEastWest));

        let hover_ctrl = ControlState {
            phase: PointerPhase::Hovered,
            ..ControlState::default()
        };
        let hover_out = widget.emit_laid_out(1, rect, hover_ctrl, &state, &mut text_ctx);
        assert_eq!(
            hover_out.primitives[0].fill_token_or_uv,
            SplitPaneTokens::standard().track_active.raw() as u32
        );

        let _ = widget.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerDown {
                button: unbound_input::PointerButton::Left,
                pos: Vec2::new(500.0, 100.0),
                click_count: 1,
                shift: false,
            }, &crate::WidgetReduceCtx::default()
        ).is_consumed();
        assert!(state.dragging);
        let changed = widget.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerDrag {
                pos: Vec2::new(980.0, 100.0),
            }, &crate::WidgetReduceCtx::default()
        ).is_consumed();
        assert!(changed);
        assert!((state.effective_ratio(&widget.desc) - 0.8).abs() < 1e-3);
        assert!(
            (state.ratio - 0.5).abs() < 1e-3,
            "committed ratio stays unchanged during drag"
        );
        assert!(preview_calls.load(Ordering::Relaxed) >= 1);
        assert_eq!(commit_calls.load(Ordering::Relaxed), 0);
        assert!((*last_preview.lock().expect("lock") - 0.8).abs() < 1e-3);

        let _ = widget.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerUp {
                button: unbound_input::PointerButton::Left,
                pos: Vec2::new(980.0, 100.0),
            }, &crate::WidgetReduceCtx::default()
        ).is_consumed();
        assert!(!state.dragging);
        assert!((state.ratio - 0.8).abs() < 1e-3);
        assert_eq!(commit_calls.load(Ordering::Relaxed), 1);
        assert!((*last_commit.lock().expect("lock") - 0.8).abs() < 1e-3);
    }

    #[test]
    fn split_pane_snap_double_click_reset_and_top_dead_zone() {
        let rect = Rect::new(0.0, 0.0, 1000.0, 400.0);
        let widget = SplitPane::with_rect(rect, ScrollAxis::Horizontal)
            .with_ratio(0.35)
            .with_handle_size(6.0)
            .with_top_dead_zone(40.0);
        let mut state = widget.initial_state();
        let gutter_x = state.layout(&widget.desc).gutter.center().x;

        let _ = widget.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerDown {
                button: unbound_input::PointerButton::Left,
                pos: Vec2::new(gutter_x, 20.0),
                click_count: 1,
                shift: false,
            }, &crate::WidgetReduceCtx::default()
        ).is_consumed();
        assert!(!state.dragging);

        let _ = widget.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerDown {
                button: unbound_input::PointerButton::Left,
                pos: Vec2::new(gutter_x, 200.0),
                click_count: 1,
                shift: false,
            }, &crate::WidgetReduceCtx::default()
        ).is_consumed();
        assert!(state.dragging);
        let _ = widget.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerDrag {
                pos: Vec2::new(508.0, 200.0),
            }, &crate::WidgetReduceCtx::default()
        ).is_consumed();
        assert!(state.snapped);
        assert!((state.effective_ratio(&widget.desc) - 0.5).abs() < 1e-4);

        let _ = widget.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerDrag {
                pos: Vec2::new(700.0, 200.0),
            }, &crate::WidgetReduceCtx::default()
        ).is_consumed();
        assert!(!state.snapped);
        let _ = widget.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerUp {
                button: unbound_input::PointerButton::Left,
                pos: Vec2::new(700.0, 200.0),
            }, &crate::WidgetReduceCtx::default()
        ).is_consumed();
        assert!(state.ratio > 0.65);

        let new_gutter_x = state.layout(&widget.desc).gutter.center().x;
        let _ = widget.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerDown {
                button: unbound_input::PointerButton::Left,
                pos: Vec2::new(new_gutter_x, 200.0),
                click_count: 2,
                shift: false,
            }, &crate::WidgetReduceCtx::default()
        ).is_consumed();
        assert!(!state.dragging);
        assert!((state.ratio - 0.5).abs() < 1e-4);
    }

    #[test]
    fn emit_laid_out_aligns_divider_with_outer_rect_and_optional_gutter() {
        let rect = Rect::new(0.0, 0.0, 800.0, 600.0);
        let widget = SplitPane::horizontal().with_ratio(0.5);
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 0,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let state = widget.initial_state();
        let out = widget.emit_laid_out(1, rect, ControlState::default(), &state, &mut text_ctx);
        let divider = out.primitives[0];
        let divider_center_x = divider.local_pos[0] + divider.size[0] * 0.5;
        assert!((divider_center_x - 400.0).abs() < 1e-3);
        assert!((out.hit.expect("hit").bounds.center().x - 400.0).abs() < 1e-3);

        let override_gutter = Rect::new(350.0, 0.0, 8.0, 600.0);
        let overridden = widget.with_gutter_rect(override_gutter).emit_laid_out(
            1,
            rect,
            ControlState::default(),
            &state,
            &mut text_ctx,
        );
        let overridden_div = overridden.primitives[0];
        let overridden_center_x = overridden_div.local_pos[0] + overridden_div.size[0] * 0.5;
        assert!((overridden_center_x - 354.0).abs() < 1e-3);
        assert!((overridden.hit.expect("hit").bounds.center().x - 354.0).abs() < 1e-3);
    }

    #[test]
    fn keyboard_resize_guard_blocks_arrow_keys_when_disabled() {
        let rect = Rect::new(0.0, 0.0, 800.0, 600.0);
        let cmd = WidgetInputEvent::Command {
            id: unbound_input::commands::CommandId::new(
                unbound_input::commands::builtin_commands::NAV_RIGHT,
            ),
            phase: unbound_input::TriggerPhase::Press,
        };

        let enabled = SplitPane::horizontal().with_ratio(0.5);
        assert!(enabled.keyboard_resize);
        let mut enabled_state = enabled.initial_state();
        assert!(enabled.reduce(&mut enabled_state, rect, &cmd, &crate::WidgetReduceCtx::default()).is_consumed());
        assert!(enabled_state.ratio > 0.5);

        let disabled = SplitPane::horizontal()
            .with_ratio(0.5)
            .with_keyboard_resize(false);
        assert!(!disabled.keyboard_resize);
        let mut disabled_state = disabled.initial_state();
        assert!(!disabled.reduce(&mut disabled_state, rect, &cmd, &crate::WidgetReduceCtx::default()).is_consumed());
        assert!((disabled_state.ratio - 0.5).abs() < 1e-6);
    }

    #[test]
    fn on_handle_double_click_overrides_default_reset_while_preserving_drag_and_keyboard() {
        use std::sync::atomic::{AtomicU32, Ordering};

        let rect = Rect::new(0.0, 0.0, 1000.0, 400.0);

        let default_changes = Arc::new(AtomicU32::new(0));
        let default_commits = Arc::new(AtomicU32::new(0));
        let default_changes_c = Arc::clone(&default_changes);
        let default_commits_c = Arc::clone(&default_commits);
        let default_widget = SplitPane::with_rect(rect, ScrollAxis::Horizontal)
            .with_ratio(0.35)
            .with_handle_size(6.0)
            .on_ratio_change(move |_| {
                default_changes_c.fetch_add(1, Ordering::Relaxed);
            })
            .on_ratio_commit(move |_| {
                default_commits_c.fetch_add(1, Ordering::Relaxed);
            });
        assert!(default_widget.on_handle_double_click.is_none());
        let mut default_state = default_widget.initial_state();
        let default_gutter_x = default_state.layout(&default_widget.desc).gutter.center().x;
        let default_outcome = default_widget.reduce(
            &mut default_state,
            rect,
            &WidgetInputEvent::PointerDown {
                button: unbound_input::PointerButton::Left,
                pos: Vec2::new(default_gutter_x, 200.0),
                click_count: 2,
                shift: false,
            },
            &crate::WidgetReduceCtx::default(),
        );
        assert!(default_outcome.is_consumed());
        assert!((default_state.ratio - 0.5).abs() < 1e-4);
        assert_eq!(default_changes.load(Ordering::Relaxed), 1);
        assert_eq!(default_commits.load(Ordering::Relaxed), 1);

        let double_click_calls = Arc::new(AtomicU32::new(0));
        let change_calls = Arc::new(AtomicU32::new(0));
        let commit_calls = Arc::new(AtomicU32::new(0));
        let double_click_calls_c = Arc::clone(&double_click_calls);
        let change_calls_c = Arc::clone(&change_calls);
        let commit_calls_c = Arc::clone(&commit_calls);

        let widget = SplitPane::with_rect(rect, ScrollAxis::Horizontal)
            .with_ratio(0.35)
            .with_handle_size(6.0)
            .with_top_dead_zone(40.0)
            .on_ratio_change(move |_| {
                change_calls_c.fetch_add(1, Ordering::Relaxed);
            })
            .on_ratio_commit(move |_| {
                commit_calls_c.fetch_add(1, Ordering::Relaxed);
            })
            .on_handle_double_click(move || {
                double_click_calls_c.fetch_add(1, Ordering::Relaxed);
            });
        let mut state = widget.initial_state();
        let gutter_x = state.layout(&widget.desc).gutter.center().x;

        let dead_zone_outcome = widget.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerDown {
                button: unbound_input::PointerButton::Left,
                pos: Vec2::new(gutter_x, 20.0),
                click_count: 2,
                shift: false,
            },
            &crate::WidgetReduceCtx::default(),
        );
        assert!(!dead_zone_outcome.is_consumed());
        assert_eq!(double_click_calls.load(Ordering::Relaxed), 0);

        let dbl_outcome = widget.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerDown {
                button: unbound_input::PointerButton::Left,
                pos: Vec2::new(gutter_x, 200.0),
                click_count: 2,
                shift: false,
            },
            &crate::WidgetReduceCtx::default(),
        );
        assert!(dbl_outcome.is_consumed());
        assert!(!state.dragging);
        assert!((state.ratio - 0.35).abs() < 1e-4);
        assert_eq!(double_click_calls.load(Ordering::Relaxed), 1);
        assert_eq!(change_calls.load(Ordering::Relaxed), 0);
        assert_eq!(commit_calls.load(Ordering::Relaxed), 0);

        let down_outcome = widget.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerDown {
                button: unbound_input::PointerButton::Left,
                pos: Vec2::new(gutter_x, 200.0),
                click_count: 1,
                shift: false,
            },
            &crate::WidgetReduceCtx::default(),
        );
        assert!(down_outcome.is_consumed());
        assert!(state.dragging);
        let _ = widget.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerDrag {
                pos: Vec2::new(620.0, 200.0),
            },
            &crate::WidgetReduceCtx::default(),
        );
        let _ = widget.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerUp {
                button: unbound_input::PointerButton::Left,
                pos: Vec2::new(620.0, 200.0),
            },
            &crate::WidgetReduceCtx::default(),
        );
        assert!(!state.dragging);
        assert!(state.ratio > 0.60);
        assert_eq!(double_click_calls.load(Ordering::Relaxed), 1);
        assert_eq!(commit_calls.load(Ordering::Relaxed), 1);

        let ratio_before_key = state.ratio;
        let cmd = WidgetInputEvent::Command {
            id: unbound_input::commands::CommandId::new(
                unbound_input::commands::builtin_commands::NAV_RIGHT,
            ),
            phase: unbound_input::TriggerPhase::Press,
        };
        let key_outcome = widget.reduce(&mut state, rect, &cmd, &crate::WidgetReduceCtx::default());
        assert!(key_outcome.is_consumed());
        assert!(state.ratio > ratio_before_key);
        assert_eq!(double_click_calls.load(Ordering::Relaxed), 1);
        assert_eq!(commit_calls.load(Ordering::Relaxed), 2);
    }
}
