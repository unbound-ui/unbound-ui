
use accesskit::Role;
use rustc_hash::FxHashSet;
use unbound_a11y::A11yNode;
use unbound_gpu::data::{GpuPrimitiveInstance, PrimType, SubElement};
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_text::search::{SearchField, SearchMatcher};
use unbound_theme::Token;

use crate::primitive::{glyphs, instance, surface};
use crate::selection_indicator::{SelectionIndicatorState, push_selection_indicator};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, WidgetOutput};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PropertyAxis {
    X,
    Y,
    Z,
    W,
}

impl PropertyAxis {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Z",
            Self::W => "W",
        }
    }

    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::X => 0,
            Self::Y => 1,
            Self::Z => 2,
            Self::W => 3,
        }
    }

    #[must_use]
    pub const fn from_index(index: usize) -> Option<Self> {
        match index {
            0 => Some(Self::X),
            1 => Some(Self::Y),
            2 => Some(Self::Z),
            3 => Some(Self::W),
            _ => None,
        }
    }

    #[must_use]
    pub const fn color_token(self) -> Token {
        match self {
            Self::X => Token::ERROR,
            Self::Y => Token::SUCCESS,
            Self::Z => Token::PRIMARY,
            Self::W => Token::WARNING,
        }
    }
}

#[must_use]
pub fn quat_to_euler_deg(q: [f64; 4]) -> [f64; 3] {
    let norm_sq = q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3];
    if !norm_sq.is_finite() || norm_sq <= 1e-18 {
        return [0.0, 0.0, 0.0];
    }
    let inv = norm_sq.sqrt().recip();
    let x = q[0] * inv;
    let y = q[1] * inv;
    let z = q[2] * inv;
    let w = q[3] * inv;

    let sinr_cosp = 2.0 * (w * x + y * z);
    let cosr_cosp = 1.0 - 2.0 * (x * x + y * y);
    let roll = sinr_cosp.atan2(cosr_cosp);

    let sinp = (2.0 * (w * y - z * x)).clamp(-1.0, 1.0);
    let pitch = sinp.asin();

    let siny_cosp = 2.0 * (w * z + x * y);
    let cosy_cosp = 1.0 - 2.0 * (y * y + z * z);
    let yaw = siny_cosp.atan2(cosy_cosp);

    [roll.to_degrees(), pitch.to_degrees(), yaw.to_degrees()]
}

#[must_use]
pub fn euler_deg_to_quat(euler_deg: [f64; 3]) -> [f64; 4] {
    let (sr, cr) = (euler_deg[0].to_radians() * 0.5).sin_cos();
    let (sp, cp) = (euler_deg[1].to_radians() * 0.5).sin_cos();
    let (sy, cy) = (euler_deg[2].to_radians() * 0.5).sin_cos();

    let x = sr * cp * cy - cr * sp * sy;
    let y = cr * sp * cy + sr * cp * sy;
    let z = cr * cp * sy - sr * sp * cy;
    let w = cr * cp * cy + sr * sp * sy;

    let norm_sq = x * x + y * y + z * z + w * w;
    if !norm_sq.is_finite() || norm_sq <= 1e-18 {
        return [0.0, 0.0, 0.0, 1.0];
    }
    let inv = norm_sq.sqrt().recip();
    [x * inv, y * inv, z * inv, w * inv]
}

fn format_compact_number(number: f64) -> String {
    let normalized = if number.abs() < 5e-3 { 0.0 } else { number };
    let text = format!("{normalized:.2}");
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    trimmed.to_owned()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum PropertyKind {
    #[default]
    Text,
    Number {
        unit: String,
    },
    Bool,
    Color,
    Select(Vec<String>),
    Vec2 {
        unit: String,
        step: f64,
    },
    Vec3 {
        unit: String,
        step: f64,
    },
    Vec4 {
        unit: String,
        step: f64,
    },
    Quat {
        step_deg: f64,
    },
}

impl PropertyKind {
    #[must_use]
    pub fn role(&self) -> Role {
        match self {
            Self::Text => Role::TextInput,
            Self::Number { .. } => Role::SpinButton,
            Self::Bool => Role::CheckBox,
            Self::Color => Role::ColorWell,
            Self::Select(_) => Role::ComboBox,
            Self::Vec2 { .. } | Self::Vec3 { .. } | Self::Vec4 { .. } | Self::Quat { .. } => {
                Role::Group
            }
        }
    }

    #[must_use]
    pub fn scrub_step(&self) -> f64 {
        match self {
            Self::Vec2 { step, .. } | Self::Vec3 { step, .. } | Self::Vec4 { step, .. } => {
                if step.is_finite() && *step > 0.0 {
                    *step
                } else {
                    0.1
                }
            }
            Self::Quat { step_deg } => {
                if step_deg.is_finite() && *step_deg > 0.0 {
                    *step_deg
                } else {
                    0.5
                }
            }
            _ => 0.1,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PropertyValue {
    Text(String),
    Number(f64),
    Bool(bool),
    Color(String),
    Vec2([f64; 2]),
    Vec3([f64; 3]),
    Vec4([f64; 4]),
    Quat([f64; 4]),
}

impl PropertyValue {
    #[must_use]
    pub const fn axis_count(&self) -> usize {
        match self {
            Self::Vec2(_) => 2,
            Self::Vec3(_) | Self::Quat(_) => 3,
            Self::Vec4(_) => 4,
            Self::Text(_) | Self::Number(_) | Self::Bool(_) | Self::Color(_) => 0,
        }
    }

    #[must_use]
    pub fn axes(&self) -> Vec<(PropertyAxis, f64)> {
        match *self {
            Self::Vec2([x, y]) => vec![(PropertyAxis::X, x), (PropertyAxis::Y, y)],
            Self::Vec3([x, y, z]) => vec![
                (PropertyAxis::X, x),
                (PropertyAxis::Y, y),
                (PropertyAxis::Z, z),
            ],
            Self::Vec4([x, y, z, w]) => vec![
                (PropertyAxis::X, x),
                (PropertyAxis::Y, y),
                (PropertyAxis::Z, z),
                (PropertyAxis::W, w),
            ],
            Self::Quat(q) => {
                let [ex, ey, ez] = quat_to_euler_deg(q);
                vec![
                    (PropertyAxis::X, ex),
                    (PropertyAxis::Y, ey),
                    (PropertyAxis::Z, ez),
                ]
            }
            Self::Text(_) | Self::Number(_) | Self::Bool(_) | Self::Color(_) => Vec::new(),
        }
    }

    #[must_use]
    pub fn axis_value(&self, axis: PropertyAxis) -> Option<f64> {
        match (self, axis) {
            (Self::Vec2(v), PropertyAxis::X) => Some(v[0]),
            (Self::Vec2(v), PropertyAxis::Y) => Some(v[1]),
            (Self::Vec3(v), PropertyAxis::X) => Some(v[0]),
            (Self::Vec3(v), PropertyAxis::Y) => Some(v[1]),
            (Self::Vec3(v), PropertyAxis::Z) => Some(v[2]),
            (Self::Vec4(v), PropertyAxis::X) => Some(v[0]),
            (Self::Vec4(v), PropertyAxis::Y) => Some(v[1]),
            (Self::Vec4(v), PropertyAxis::Z) => Some(v[2]),
            (Self::Vec4(v), PropertyAxis::W) => Some(v[3]),
            (Self::Quat(q), PropertyAxis::X | PropertyAxis::Y | PropertyAxis::Z) => {
                let euler = quat_to_euler_deg(*q);
                Some(euler[axis.index()])
            }
            _ => None,
        }
    }

    #[must_use]
    pub fn with_axis_value(&self, axis: PropertyAxis, value: f64) -> Option<Self> {
        if !value.is_finite() {
            return None;
        }
        match (self, axis) {
            (Self::Vec2(v), PropertyAxis::X | PropertyAxis::Y) => {
                let mut next = *v;
                next[axis.index()] = value;
                Some(Self::Vec2(next))
            }
            (Self::Vec3(v), PropertyAxis::X | PropertyAxis::Y | PropertyAxis::Z) => {
                let mut next = *v;
                next[axis.index()] = value;
                Some(Self::Vec3(next))
            }
            (Self::Vec4(v), _) => {
                let mut next = *v;
                next[axis.index()] = value;
                Some(Self::Vec4(next))
            }
            (Self::Quat(q), PropertyAxis::X | PropertyAxis::Y | PropertyAxis::Z) => {
                let mut euler = quat_to_euler_deg(*q);
                euler[axis.index()] = value;
                Some(Self::Quat(euler_deg_to_quat(euler)))
            }
            _ => None,
        }
    }

    #[must_use]
    pub fn display(&self) -> String {
        match self {
            Self::Text(text) | Self::Color(text) => text.clone(),
            Self::Number(number) => format_compact_number(*number),
            Self::Bool(value) => {
                if *value {
                    "On".to_owned()
                } else {
                    "Off".to_owned()
                }
            }
            Self::Vec2([x, y]) => format!(
                "{}, {}",
                format_compact_number(*x),
                format_compact_number(*y)
            ),
            Self::Vec3([x, y, z]) => format!(
                "{}, {}, {}",
                format_compact_number(*x),
                format_compact_number(*y),
                format_compact_number(*z)
            ),
            Self::Vec4([x, y, z, w]) => format!(
                "{}, {}, {}, {}",
                format_compact_number(*x),
                format_compact_number(*y),
                format_compact_number(*z),
                format_compact_number(*w)
            ),
            Self::Quat(q) => {
                let [ex, ey, ez] = quat_to_euler_deg(*q);
                format!(
                    "{} deg, {} deg, {} deg",
                    format_compact_number(ex),
                    format_compact_number(ey),
                    format_compact_number(ez)
                )
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PropertyDesc {
    pub label: String,
    pub value: PropertyValue,
    pub default: PropertyValue,
    pub kind: PropertyKind,
    pub description: String,
}

impl PropertyDesc {
    #[must_use]
    pub fn new(label: impl Into<String>, value: PropertyValue) -> Self {
        Self {
            label: label.into(),
            default: value.clone(),
            value,
            kind: PropertyKind::default(),
            description: String::new(),
        }
    }

    #[must_use]
    pub fn with_kind(mut self, kind: PropertyKind) -> Self {
        self.kind = kind;
        self
    }

    #[must_use]
    pub fn with_default(mut self, default: PropertyValue) -> Self {
        self.default = default;
        self
    }

    #[must_use]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    #[must_use]
    pub fn is_modified(&self) -> bool {
        self.value != self.default
    }

    #[must_use]
    pub fn value_text(&self) -> String {
        let mut text = self.value.display();
        let unit = match &self.kind {
            PropertyKind::Number { unit }
            | PropertyKind::Vec2 { unit, .. }
            | PropertyKind::Vec3 { unit, .. }
            | PropertyKind::Vec4 { unit, .. } => Some(unit.as_str()),
            _ => None,
        };
        if let Some(unit) = unit.filter(|u| !u.is_empty()) {
            text.push(' ');
            text.push_str(unit);
        }
        text
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilteredPropertyRow {
    pub row_index: usize,
    pub label_ranges: Vec<(usize, usize)>,
    pub description_ranges: Vec<(usize, usize)>,
    pub score: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilteredPropertySection {
    pub section_index: usize,
    pub title: String,
    pub title_ranges: Vec<(usize, usize)>,
    pub rows: Vec<FilteredPropertyRow>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PropertySection {
    pub title: String,
    pub rows: Vec<PropertyDesc>,
}

impl PropertySection {
    #[must_use]
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            rows: Vec::new(),
        }
    }

    #[must_use]
    pub fn with_row(mut self, property: PropertyDesc) -> Self {
        self.rows.push(property);
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PropertyGridDesc {
    pub rect: Rect,
    pub label: String,
    pub label_width: f32,
    pub row_height: f32,
    pub header_height: f32,
    pub sections: Vec<PropertySection>,
    pub z: u16,
}

impl PropertyGridDesc {
    #[must_use]
    pub fn new(rect: Rect, sections: Vec<PropertySection>) -> Self {
        Self {
            rect,
            label: String::new(),
            label_width: 140.0,
            row_height: 32.0,
            header_height: 32.0,
            sections,
            z: 620,
        }
    }

    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    #[must_use]
    pub fn row_count(&self) -> usize {
        self.sections.iter().map(|section| section.rows.len()).sum()
    }

    #[must_use]
    pub fn filter_sections(
        &self,
        query: &str,
        matcher: &SearchMatcher,
    ) -> Vec<FilteredPropertySection> {
        if query.trim().is_empty() {
            return self
                .sections
                .iter()
                .enumerate()
                .map(|(section_index, sec)| FilteredPropertySection {
                    section_index,
                    title: sec.title.clone(),
                    title_ranges: Vec::new(),
                    rows: (0..sec.rows.len())
                        .map(|row_index| FilteredPropertyRow {
                            row_index,
                            label_ranges: Vec::new(),
                            description_ranges: Vec::new(),
                            score: 0,
                        })
                        .collect(),
                })
                .collect();
        }

        let mut out = Vec::new();
        for (section_index, sec) in self.sections.iter().enumerate() {
            let title_ranges = matcher
                .match_text(&sec.title, query)
                .and_then(|o| o.field_matches.into_iter().next())
                .map(|fm| fm.char_ranges)
                .unwrap_or_default();

            let mut matched_rows = Vec::new();
            for (row_index, row) in sec.rows.iter().enumerate() {
                let fields = [
                    SearchField::new(&row.label, 100),
                    SearchField::new(&sec.title, 70),
                    SearchField::new(&row.description, 50),
                ];
                if let Some(outcome) = matcher.match_fields(&fields, query) {
                    let mut label_ranges = Vec::new();
                    let mut description_ranges = Vec::new();
                    for fm in outcome.field_matches {
                        match fm.field_index {
                            0 => label_ranges = fm.char_ranges,
                            2 => description_ranges = fm.char_ranges,
                            _ => {}
                        }
                    }
                    matched_rows.push(FilteredPropertyRow {
                        row_index,
                        label_ranges,
                        description_ranges,
                        score: outcome.score,
                    });
                }
            }

            if !matched_rows.is_empty() {
                out.push(FilteredPropertySection {
                    section_index,
                    title: sec.title.clone(),
                    title_ranges,
                    rows: matched_rows,
                });
            }
        }
        out
    }

    #[must_use]
    pub fn filtered_desc(&self, query: &str, matcher: &SearchMatcher) -> Self {
        if query.trim().is_empty() {
            return self.clone();
        }
        let filtered = self.filter_sections(query, matcher);
        let sections = filtered
            .into_iter()
            .filter_map(|sec_match| {
                let orig_sec = self.sections.get(sec_match.section_index)?;
                let rows = sec_match
                    .rows
                    .into_iter()
                    .filter_map(|row_match| orig_sec.rows.get(row_match.row_index).cloned())
                    .collect();
                Some(PropertySection {
                    title: orig_sec.title.clone(),
                    rows,
                })
            })
            .collect();
        let mut next = self.clone();
        next.sections = sections;
        next
    }

    #[must_use]
    pub fn reset_rect(&self, row: Rect) -> Rect {
        let size = (self.row_height * 0.5).min(16.0);
        Rect::new(
            row.max().x - size - 6.0,
            row.origin.y + (row.size.y - size) * 0.5,
            size,
            size,
        )
    }

    #[must_use]
    pub fn value_rect(&self, row: Rect) -> Rect {
        Rect::new(
            row.origin.x + self.label_width,
            row.origin.y,
            (row.size.x - self.label_width).max(0.0),
            row.size.y,
        )
    }

    #[must_use]
    pub fn axis_rects(&self, row: Rect, axis_count: usize) -> Vec<PropertyAxisRect> {
        let count = axis_count.min(4);
        if count == 0 {
            return Vec::new();
        }
        let value_r = self.value_rect(row);
        let reset_r = self.reset_rect(row);
        let available_w = (reset_r.origin.x - value_r.origin.x - 8.0).max(0.0);
        let gap = 4.0f32;
        let total_gaps = gap * (count.saturating_sub(1) as f32);
        let slot_w = ((available_w - total_gaps) / (count as f32)).max(0.0);
        let badge_w = 16.0f32.min(slot_w);
        let slot_h = (row.size.y - 6.0).max(0.0);
        let slot_y = row.origin.y + (row.size.y - slot_h) * 0.5;

        let mut out = Vec::with_capacity(count);
        for idx in 0..count {
            let Some(axis) = PropertyAxis::from_index(idx) else {
                break;
            };
            let x = value_r.origin.x + idx as f32 * (slot_w + gap);
            let slot_rect = Rect::new(x, slot_y, slot_w, slot_h);
            let badge_rect = Rect::new(x, slot_y, badge_w, slot_h);
            let field_rect = Rect::new(x + badge_w, slot_y, (slot_w - badge_w).max(0.0), slot_h);
            out.push(PropertyAxisRect {
                axis,
                slot_rect,
                badge_rect,
                field_rect,
            });
        }
        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PropertyAxisRect {
    pub axis: PropertyAxis,
    pub slot_rect: Rect,
    pub badge_rect: Rect,
    pub field_rect: Rect,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PropertyEditEvent {
    DragStarted {
        section: usize,
        row: usize,
        axis: Option<PropertyAxis>,
        initial_value: PropertyValue,
    },
    ValuePreview {
        section: usize,
        row: usize,
        axis: Option<PropertyAxis>,
        value: PropertyValue,
    },
    Committed {
        section: usize,
        row: usize,
        axis: Option<PropertyAxis>,
        initial_value: PropertyValue,
        final_value: PropertyValue,
    },
    Cancelled {
        section: usize,
        row: usize,
        axis: Option<PropertyAxis>,
        restored_value: PropertyValue,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ActivePropertyScrub {
    pub section: usize,
    pub row: usize,
    pub axis: Option<PropertyAxis>,
    pub initial_value: PropertyValue,
    pub current_value: PropertyValue,
    pub initial_scalar: f64,
    pub initial_euler_deg: Option<[f64; 3]>,
    pub start_x: f32,
    pub sensitivity: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PropertyRowLayout {
    pub section: usize,
    pub row: usize,
    pub rect: Rect,
    pub label_rect: Rect,
    pub value_rect: Rect,
    pub reset_rect: Rect,
    pub header: Option<Rect>,
}

#[derive(Clone, Debug, Default)]
pub struct PropertyGridState {
    collapsed: FxHashSet<usize>,
    selected: Option<(usize, usize)>,
    reset: Option<(usize, usize)>,
    hovered: Option<(usize, usize)>,
    active_scrub: Option<ActivePropertyScrub>,
    pending_events: Vec<PropertyEditEvent>,
}

impl PropertyGridState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn toggle_section(&mut self, section: usize) -> bool {
        if !self.collapsed.remove(&section) {
            self.collapsed.insert(section);
            true
        } else {
            false
        }
    }

    #[must_use]
    pub fn is_collapsed(&self, section: usize) -> bool {
        self.collapsed.contains(&section)
    }

    pub fn select(&mut self, section: usize, row: usize) {
        self.selected = Some((section, row));
    }

    #[must_use]
    pub fn selected(&self) -> Option<(usize, usize)> {
        self.selected
    }

    pub fn hover(&mut self, cell: Option<(usize, usize)>) {
        self.hovered = cell;
    }

    #[must_use]
    pub fn hovered(&self) -> Option<(usize, usize)> {
        self.hovered
    }

    pub fn reset_row(&mut self, section: usize, row: usize) {
        self.reset = Some((section, row));
    }

    pub fn take_reset(&mut self) -> Option<(usize, usize)> {
        self.reset.take()
    }

    #[must_use]
    pub const fn is_scrubbing(&self) -> bool {
        self.active_scrub.is_some()
    }

    #[must_use]
    pub const fn active_scrub(&self) -> Option<&ActivePropertyScrub> {
        self.active_scrub.as_ref()
    }

    #[must_use]
    pub fn pending_events(&self) -> &[PropertyEditEvent] {
        &self.pending_events
    }

    pub fn drain_events(&mut self) -> Vec<PropertyEditEvent> {
        std::mem::take(&mut self.pending_events)
    }

    pub fn begin_scrub(
        &mut self,
        section: usize,
        row: usize,
        axis: Option<PropertyAxis>,
        initial_value: PropertyValue,
        start_x: f32,
        sensitivity: f64,
    ) -> bool {
        let step = if sensitivity.is_finite() && sensitivity > 0.0 {
            sensitivity
        } else {
            0.1
        };
        let (initial_scalar, initial_euler_deg) = match (&initial_value, axis) {
            (PropertyValue::Number(n), None) => (*n, None),
            (
                PropertyValue::Quat(q),
                Some(ax @ (PropertyAxis::X | PropertyAxis::Y | PropertyAxis::Z)),
            ) => {
                let euler = quat_to_euler_deg(*q);
                (euler[ax.index()], Some(euler))
            }
            (val, Some(ax)) => {
                let Some(scalar) = val.axis_value(ax) else {
                    return false;
                };
                (scalar, None)
            }
            _ => return false,
        };

        self.selected = Some((section, row));
        self.active_scrub = Some(ActivePropertyScrub {
            section,
            row,
            axis,
            initial_value: initial_value.clone(),
            current_value: initial_value.clone(),
            initial_scalar,
            initial_euler_deg,
            start_x,
            sensitivity: step,
        });
        self.pending_events.push(PropertyEditEvent::DragStarted {
            section,
            row,
            axis,
            initial_value,
        });
        true
    }

    pub fn update_scrub(&mut self, pointer_x: f32) -> Option<PropertyValue> {
        if !pointer_x.is_finite() {
            return None;
        }
        let scrub = self.active_scrub.as_mut()?;
        let delta = f64::from(pointer_x - scrub.start_x) * scrub.sensitivity;
        let next_scalar = scrub.initial_scalar + delta;
        let next_value = match (&scrub.initial_value, scrub.axis) {
            (PropertyValue::Number(_), None) => PropertyValue::Number(next_scalar),
            (PropertyValue::Quat(_), Some(ax)) => {
                let mut euler = scrub.initial_euler_deg.unwrap_or([0.0, 0.0, 0.0]);
                euler[ax.index()] = next_scalar;
                PropertyValue::Quat(euler_deg_to_quat(euler))
            }
            (initial, Some(ax)) => initial.with_axis_value(ax, next_scalar)?,
            _ => return None,
        };
        scrub.current_value = next_value.clone();
        self.pending_events.push(PropertyEditEvent::ValuePreview {
            section: scrub.section,
            row: scrub.row,
            axis: scrub.axis,
            value: next_value.clone(),
        });
        Some(next_value)
    }

    pub fn commit_scrub(&mut self) -> Option<PropertyValue> {
        let scrub = self.active_scrub.take()?;
        let final_value = scrub.current_value.clone();
        self.pending_events.push(PropertyEditEvent::Committed {
            section: scrub.section,
            row: scrub.row,
            axis: scrub.axis,
            initial_value: scrub.initial_value,
            final_value: final_value.clone(),
        });
        Some(final_value)
    }

    pub fn cancel_scrub(&mut self) -> Option<PropertyValue> {
        let scrub = self.active_scrub.take()?;
        let restored_value = scrub.initial_value.clone();
        self.pending_events.push(PropertyEditEvent::Cancelled {
            section: scrub.section,
            row: scrub.row,
            axis: scrub.axis,
            restored_value: restored_value.clone(),
        });
        Some(restored_value)
    }

    pub fn commit_direct_edit(
        &mut self,
        section: usize,
        row: usize,
        axis: Option<PropertyAxis>,
        initial_value: PropertyValue,
        final_value: PropertyValue,
    ) {
        self.selected = Some((section, row));
        self.pending_events.push(PropertyEditEvent::Committed {
            section,
            row,
            axis,
            initial_value,
            final_value,
        });
    }

    pub fn cancel_direct_edit(
        &mut self,
        section: usize,
        row: usize,
        axis: Option<PropertyAxis>,
        restored_value: PropertyValue,
    ) {
        self.pending_events.push(PropertyEditEvent::Cancelled {
            section,
            row,
            axis,
            restored_value,
        });
    }

    #[must_use]
    pub fn layout(&self, desc: &PropertyGridDesc) -> Vec<PropertyRowLayout> {
        let mut out = Vec::new();
        let mut y = desc.rect.origin.y;
        for (section_index, section) in desc.sections.iter().enumerate() {
            if y >= desc.rect.max().y {
                break;
            }
            let header = Rect::new(desc.rect.origin.x, y, desc.rect.size.x, desc.header_height);
            y += desc.header_height;
            if self.is_collapsed(section_index) {
                out.push(PropertyRowLayout {
                    section: section_index,
                    row: usize::MAX,
                    rect: header,
                    label_rect: header,
                    value_rect: header,
                    reset_rect: header,
                    header: Some(header),
                });
                continue;
            }
            for (row_index, _) in section.rows.iter().enumerate() {
                if y >= desc.rect.max().y {
                    break;
                }
                let rect = Rect::new(desc.rect.origin.x, y, desc.rect.size.x, desc.row_height);
                out.push(PropertyRowLayout {
                    section: section_index,
                    row: row_index,
                    rect,
                    label_rect: Rect::new(
                        rect.origin.x,
                        rect.origin.y,
                        desc.label_width,
                        rect.size.y,
                    ),
                    value_rect: desc.value_rect(rect),
                    reset_rect: desc.reset_rect(rect),
                    header: (row_index == 0).then_some(header),
                });
                y += desc.row_height;
            }
        }
        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PropertyGridTokens {
    pub background: Token,
    pub header: Token,
    pub label: Token,
    pub value: Token,
    pub modified: Token,
    pub rule: Token,
    pub selected: Token,
}

impl PropertyGridTokens {
    #[must_use]
    pub fn standard() -> Self {
        Self {
            background: Token::NONE,
            header: Token::HEADER_BG,
            label: Token::TEXT_SECONDARY,
            value: Token::TEXT_PRIMARY,
            modified: Token::PRIMARY,
            rule: Token::DIVIDER,
            selected: Token::NAV_SELECTED,
        }
    }
}

#[must_use]
pub fn emit_property_grid(
    node: u64,
    desc: &PropertyGridDesc,
    state: &PropertyGridState,
    row_glyphs: &[GlyphQuad],
    control: ControlState,
) -> WidgetOutput {
    let tokens = PropertyGridTokens::standard();
    let layout = state.layout(desc);
    let mut primitives = Vec::with_capacity(4 + layout.len() * 5 + row_glyphs.len());
    let mut payloads = Vec::with_capacity(row_glyphs.len());

    primitives.push(surface(desc.rect, 0.0, tokens.background, desc.z));
    for row in &layout {
        if let Some(header) = row.header {
            primitives.push(surface(header, 0.0, tokens.header, desc.z + 1));
        }
        if row.row == usize::MAX {
            primitives.push(line(
                Rect::new(
                    row.rect.origin.x,
                    row.rect.max().y - 1.0,
                    row.rect.size.x,
                    1.0,
                ),
                tokens.rule,
                desc.z + 2,
            ));
            continue;
        }
        let is_selected = state.selected() == Some((row.section, row.row));
        primitives.push(surface(
            row.rect,
            0.0,
            if is_selected {
                tokens.selected
            } else {
                Token::NONE
            },
            desc.z + 1,
        ));
        push_selection_indicator(
            &mut primitives,
            row.rect,
            SelectionIndicatorState::new(is_selected, false, control.disabled, false),
            desc.z + 3,
        );
        primitives.push(line(
            Rect::new(
                row.rect.origin.x,
                row.rect.max().y - 1.0,
                row.rect.size.x,
                1.0,
            ),
            tokens.rule,
            desc.z + 2,
        ));
        if let Some(property) = desc
            .sections
            .get(row.section)
            .and_then(|section| section.rows.get(row.row))
        {
            if property.is_modified() {
                let dot = Rect::new(
                    row.label_rect.origin.x + 8.0,
                    row.label_rect.origin.y + (row.label_rect.size.y - 5.0) * 0.5,
                    5.0,
                    5.0,
                );
                primitives.push(surface(dot, 2.5, tokens.modified, desc.z + 3));
            }
            let mut reset = surface(
                row.reset_rect.inflate(3.0),
                4.0,
                Token::CONTROL_FILL,
                desc.z + 3,
            );
            reset.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(
                reset.depth_u16(),
                if state.hovered() == Some((row.section, row.row)) {
                    1.0
                } else {
                    0.0
                },
            );
            primitives.push(reset);
            let axis_count = property.value.axis_count();
            if axis_count > 0 {
                for axis_slot in desc.axis_rects(row.rect, axis_count) {
                    primitives.push(surface(
                        axis_slot.badge_rect,
                        3.0,
                        axis_slot.axis.color_token(),
                        desc.z + 3,
                    ));
                }
            }
        }
    }

    glyphs(
        row_glyphs,
        tokens.value,
        desc.z + 4,
        &mut primitives,
        &mut payloads,
    );
    let focus_visual =
        (control.focus_visible).then(|| crate::FocusVisualSpec::standard(desc.rect, 0.0));

    let mut a11y = A11yNode::new(Role::Group, desc.label.clone(), desc.rect).clickable();
    a11y.description = format!("{} properties", desc.row_count());
    a11y.disabled = control.disabled;

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit: Some(
            HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
                .with_shape(Shape::Rect)
                .with_cursor(CursorKind::Default),
        ),
        a11y: Some(a11y),
        focusable: !control.disabled,
        focus_visual,
        ..Default::default()
    };

    if !control.disabled {
        for row in &layout {
            if row.row == usize::MAX {
                let sec_key = property_section_node(node, row.section);
                out.with_sub_control(
                    sec_key,
                    HitRegion::new(sec_key, CONTROL_LAYER, u32::from(desc.z) + 1, row.rect)
                        .with_cursor(CursorKind::Pointer),
                    A11yNode::new(
                        Role::Button,
                        format!("Section {}", row.section + 1),
                        row.rect,
                    )
                    .clickable(),
                    false,
                );
            } else {
                let row_key = property_row_node(node, row.section, row.row);
                out.with_sub_control(
                    row_key,
                    HitRegion::new(row_key, CONTROL_LAYER, u32::from(desc.z) + 1, row.rect)
                        .with_cursor(CursorKind::Pointer),
                    A11yNode::new(
                        Role::ListItem,
                        format!("Property {}:{}", row.section, row.row),
                        row.rect,
                    )
                    .clickable(),
                    false,
                );
                let reset_key = property_reset_node(node, row.section, row.row);
                out.with_sub_control(
                    reset_key,
                    HitRegion::new(
                        reset_key,
                        CONTROL_LAYER,
                        u32::from(desc.z) + 3,
                        row.reset_rect.inflate(3.0),
                    )
                    .with_cursor(CursorKind::Pointer),
                    A11yNode::new(
                        Role::Button,
                        crate::BuiltinWidgetLabels::current().reset,
                        row.reset_rect.inflate(3.0),
                    )
                    .clickable(),
                    false,
                );
                if let Some(property) = desc
                    .sections
                    .get(row.section)
                    .and_then(|section| section.rows.get(row.row))
                {
                    let axis_count = property.value.axis_count();
                    if axis_count > 0 {
                        for axis_slot in desc.axis_rects(row.rect, axis_count) {
                            let axis_key = property_axis_node(
                                node,
                                row.section,
                                row.row,
                                axis_slot.axis.index(),
                            );
                            out.with_sub_control(
                                axis_key,
                                HitRegion::new(
                                    axis_key,
                                    CONTROL_LAYER,
                                    u32::from(desc.z) + 2,
                                    axis_slot.slot_rect,
                                )
                                .with_cursor(CursorKind::Grab),
                                A11yNode::new(
                                    Role::SpinButton,
                                    format!("{} {}", property.label, axis_slot.axis.label()),
                                    axis_slot.slot_rect,
                                )
                                .clickable(),
                                false,
                            );
                        }
                    }
                }
            }
        }
    }

    out
}

#[must_use]
pub const fn property_section_node(base: u64, section: usize) -> u64 {
    base ^ (0x5047_5300_u64 | (section as u64 + 1))
}

#[must_use]
pub const fn property_row_node(base: u64, section: usize, row: usize) -> u64 {
    base ^ (((section as u64 + 1) << 20) | (row as u64 + 1))
}

#[must_use]
pub const fn property_reset_node(base: u64, section: usize, row: usize) -> u64 {
    base ^ 0x5047_5200_0000_u64 ^ (((section as u64 + 1) << 20) | (row as u64 + 1))
}

#[must_use]
pub const fn property_axis_node(base: u64, section: usize, row: usize, axis_index: usize) -> u64 {
    base ^ 0x5047_4100_0000_u64
        ^ (((section as u64 + 1) << 24) | ((row as u64 + 1) << 4) | ((axis_index as u64) & 0xF))
}

fn line(rect: Rect, color: Token, z: u16) -> GpuPrimitiveInstance {
    instance(
        rect,
        [0.0; 4],
        color,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Line,
        SubElement::Background,
        z,
    )
}

impl crate::skeleton::SkeletonDerivable for PropertyGridDesc {
    fn derive_skeleton(
        &self,
        viewport: crate::skeleton::SkeletonViewport,
    ) -> crate::skeleton::SkeletonPreset {
        let row_height = viewport
            .row_height_override
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(self.row_height);
        crate::skeleton::SkeletonPreset::PropertyGrid {
            rows: viewport.estimated_rows.unwrap_or(0),
            label_width: self.label_width,
            row_height,
            gap: 6.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> PropertyGridDesc {
        PropertyGridDesc::new(
            Rect::new(0.0, 0.0, 300.0, 200.0),
            vec![
                PropertySection::new("Transform")
                    .with_row(PropertyDesc::new("X", PropertyValue::Number(10.0)))
                    .with_row(
                        PropertyDesc::new("Y", PropertyValue::Number(20.0))
                            .with_default(PropertyValue::Number(0.0)),
                    ),
                PropertySection::new("Appearance")
                    .with_row(PropertyDesc::new("Name", PropertyValue::Text("Box".into()))),
            ],
        )
        .with_label("Inspector")
    }

    #[test]
    fn modification_is_a_comparison_with_the_default() {
        let desc = desc();
        assert!(!desc.sections[0].rows[0].is_modified());
        assert!(desc.sections[0].rows[1].is_modified());
    }

    #[test]
    fn numbers_include_the_unit() {
        let property = PropertyDesc::new("Width", PropertyValue::Number(12.5)).with_kind(
            PropertyKind::Number {
                unit: "px".to_owned(),
            },
        );
        assert_eq!(property.value_text(), "12.5 px");
    }

    #[test]
    fn collapsing_a_section_skips_its_rows() {
        let desc = desc();
        let mut state = PropertyGridState::new();
        let expanded = state.layout(&desc);
        assert_eq!(expanded.len(), 3, "three rows");
        state.toggle_section(0);
        let collapsed = state.layout(&desc);
        assert_eq!(
            collapsed.len(),
            2,
            "collapsed header plus the other section"
        );
        assert_eq!(collapsed[0].row, usize::MAX);
    }

    #[test]
    fn rows_are_stacked_under_their_header() {
        let desc = desc();
        let state = PropertyGridState::new();
        let layout = state.layout(&desc);
        let first = layout[0];
        assert_eq!(first.rect.origin.y, desc.header_height);
        assert_eq!(
            layout[1].rect.origin.y,
            desc.header_height + desc.row_height
        );
        assert_eq!(
            layout[2].header.map(|header| header.origin.y),
            Some(desc.header_height + desc.row_height * 2.0)
        );
    }

    #[test]
    fn reset_requests_are_drained_once() {
        let mut state = PropertyGridState::new();
        state.reset_row(0, 1);
        assert_eq!(state.take_reset(), Some((0, 1)));
        assert_eq!(state.take_reset(), None);
    }

    #[test]
    fn the_value_cell_starts_after_the_label_column() {
        let desc = desc();
        let state = PropertyGridState::new();
        let row = state.layout(&desc)[1];
        assert_eq!(row.label_rect.size.x, 140.0);
        assert_eq!(row.value_rect.origin.x, 140.0);
        assert!(row.reset_rect.max().x <= desc.rect.max().x);
    }

    #[test]
    fn the_emitter_reports_a_group_with_the_row_count() {
        let desc = desc();
        let state = PropertyGridState::new();
        let output = emit_property_grid(9, &desc, &state, &[], ControlState::default());
        let a11y = output.a11y.expect("group");
        assert_eq!(a11y.role, Role::Group);
        assert_eq!(a11y.description, "3 properties");
        assert!(output.hit.is_some());
    }

    #[test]
    fn stable_shape_across_states() {
        let desc = desc();
        let mut counts = Vec::new();
        for hover in [None, Some((0, 1))] {
            let mut state = PropertyGridState::new();
            state.hover(hover);
            for phase in [
                crate::PointerPhase::Idle,
                crate::PointerPhase::Hovered,
                crate::PointerPhase::Pressed,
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
                            let output = emit_property_grid(9, &desc, &state, &[], control);
                            counts.push(output.primitives.len());
                        }
                    }
                }
            }
        }
        assert!(
            counts.windows(2).all(|pair| pair[0] == pair[1]),
            "{counts:?}"
        );
    }

    #[test]
    fn filter_sections_matches_name_group_and_description_preserving_group() {
        let grid = PropertyGridDesc::new(
            Rect::new(0.0, 0.0, 320.0, 240.0),
            vec![
                PropertySection::new("Transform")
                    .with_row(
                        PropertyDesc::new("Opacity", PropertyValue::Number(1.0))
                            .with_description("Layer alpha transparency"),
                    )
                    .with_row(PropertyDesc::new("Rotation", PropertyValue::Number(0.0))),
                PropertySection::new("Appearance").with_row(PropertyDesc::new(
                    "Fill",
                    PropertyValue::Color("#ffffff".into()),
                )),
            ],
        );
        let matcher = SearchMatcher::new();

        let by_desc = grid.filter_sections("alpha", &matcher);
        assert_eq!(by_desc.len(), 1);
        assert_eq!(by_desc[0].title, "Transform");
        assert_eq!(by_desc[0].rows.len(), 1);
        assert_eq!(by_desc[0].rows[0].row_index, 0);

        let by_group = grid.filtered_desc("appear", &matcher);
        assert_eq!(by_group.sections.len(), 1);
        assert_eq!(by_group.sections[0].title, "Appearance");
        assert_eq!(by_group.sections[0].rows.len(), 1);
    }

    #[test]
    fn property_grid_emits_constant_selection_indicator_and_modified_dot_clearance() {
        use crate::selection_indicator::{
            SELECTION_INDICATOR_HEIGHT, SELECTION_INDICATOR_RADIUS, SELECTION_INDICATOR_WIDTH,
        };

        let desc = desc();
        let unselected_state = PropertyGridState::new();
        let mut selected_state = PropertyGridState::new();
        selected_state.select(0, 1);

        let unselected_out =
            emit_property_grid(9, &desc, &unselected_state, &[], ControlState::default());
        let selected_out =
            emit_property_grid(9, &desc, &selected_state, &[], ControlState::default());

        assert_eq!(
            unselected_out.primitives.len(),
            selected_out.primitives.len(),
            "selected row background and indicator must both use constant primitive slots"
        );

        assert!(
            selected_out
                .primitives
                .iter()
                .any(|p| p.fill_token_or_uv == u32::from(Token::NAV_SELECTED.raw()))
        );

        let indicators: Vec<_> = selected_out
            .primitives
            .iter()
            .filter(|p| {
                p.fill_token_or_uv == u32::from(Token::PRIMARY.raw())
                    && (p.size[0] - SELECTION_INDICATOR_WIDTH).abs() < 1e-4
                    && (p.radii()[0] - SELECTION_INDICATOR_RADIUS).abs() < 1e-4
            })
            .collect();
        assert_eq!(
            indicators.len(),
            3,
            "each of the 3 visible property rows must emit 1 constant indicator slot"
        );
        let visible_indicators: Vec<_> = indicators.iter().filter(|p| p.opacity() > 0.5).collect();
        assert_eq!(visible_indicators.len(), 1);
        assert!((visible_indicators[0].size[1] - SELECTION_INDICATOR_HEIGHT).abs() < 1e-4);

        let modified_dot = selected_out
            .primitives
            .iter()
            .find(|p| {
                p.fill_token_or_uv == u32::from(Token::PRIMARY.raw())
                    && (p.size[0] - 5.0).abs() < 1e-4
                    && (p.size[1] - 5.0).abs() < 1e-4
            })
            .expect("modified row dot");
        let pill_right = visible_indicators[0].local_pos[0] + visible_indicators[0].size[0];
        assert!(
            modified_dot.local_pos[0] - pill_right >= 3.0 - 1e-4,
            "modified dot clearance from left indicator is less than 3px: {}",
            modified_dot.local_pos[0] - pill_right
        );
    }

    #[test]
    fn multi_axis_values_axis_colors_and_quat_euler_round_trip() {
        assert_eq!(PropertyAxis::X.color_token(), Token::ERROR);
        assert_eq!(PropertyAxis::Y.color_token(), Token::SUCCESS);
        assert_eq!(PropertyAxis::Z.color_token(), Token::PRIMARY);
        assert_eq!(PropertyAxis::W.color_token(), Token::WARNING);

        let v2 = PropertyValue::Vec2([1.5, -2.25]);
        assert_eq!(v2.axis_count(), 2);
        assert_eq!(v2.display(), "1.5, -2.25");
        assert_eq!(
            v2.with_axis_value(PropertyAxis::Y, 3.0),
            Some(PropertyValue::Vec2([1.5, 3.0]))
        );

        let v3 = PropertyValue::Vec3([1.0, 2.0, 3.0]);
        assert_eq!(v3.axis_count(), 3);
        assert_eq!(
            v3.with_axis_value(PropertyAxis::Z, -4.5),
            Some(PropertyValue::Vec3([1.0, 2.0, -4.5]))
        );

        let v4 = PropertyValue::Vec4([0.2, 0.4, 0.6, 1.0]);
        assert_eq!(v4.axis_count(), 4);
        assert_eq!(
            v4.with_axis_value(PropertyAxis::W, 0.5),
            Some(PropertyValue::Vec4([0.2, 0.4, 0.6, 0.5]))
        );

        let q = euler_deg_to_quat([15.0, 45.0, -30.0]);
        let euler = quat_to_euler_deg(q);
        assert!((euler[0] - 15.0).abs() < 1e-4);
        assert!((euler[1] - 45.0).abs() < 1e-4);
        assert!((euler[2] + 30.0).abs() < 1e-4);

        let q_val = PropertyValue::Quat(q);
        assert_eq!(q_val.axis_count(), 3);
        assert_eq!(q_val.display(), "15 deg, 45 deg, -30 deg");
    }

    #[test]
    fn multi_axis_grid_emits_colored_axis_badges_and_constant_shape() {
        let grid = PropertyGridDesc::new(
            Rect::new(0.0, 0.0, 420.0, 240.0),
            vec![
                PropertySection::new("Transform")
                    .with_row(
                        PropertyDesc::new("Offset", PropertyValue::Vec2([1.0, 2.0])).with_kind(
                            PropertyKind::Vec2 {
                                unit: "m".to_owned(),
                                step: 0.1,
                            },
                        ),
                    )
                    .with_row(
                        PropertyDesc::new("Position", PropertyValue::Vec3([0.0, 1.0, 2.0]))
                            .with_kind(PropertyKind::Vec3 {
                                unit: "m".to_owned(),
                                step: 0.1,
                            }),
                    )
                    .with_row(
                        PropertyDesc::new(
                            "Rotation",
                            PropertyValue::Quat(euler_deg_to_quat([0.0, 90.0, 0.0])),
                        )
                        .with_kind(PropertyKind::Quat { step_deg: 1.0 }),
                    )
                    .with_row(
                        PropertyDesc::new("Tint", PropertyValue::Vec4([1.0, 0.5, 0.25, 1.0]))
                            .with_kind(PropertyKind::Vec4 {
                                unit: String::new(),
                                step: 0.05,
                            }),
                    ),
            ],
        );

        let state = PropertyGridState::new();
        let out_idle = emit_property_grid(42, &grid, &state, &[], ControlState::default());
        let out_pressed = emit_property_grid(
            42,
            &grid,
            &state,
            &[],
            ControlState {
                phase: crate::PointerPhase::Pressed,
                focused: true,
                focus_visible: true,
                ..ControlState::default()
            },
        );
        assert_eq!(out_idle.primitives.len(), out_pressed.primitives.len());

        for token in [Token::ERROR, Token::SUCCESS, Token::PRIMARY, Token::WARNING] {
            assert!(
                out_idle
                    .primitives
                    .iter()
                    .any(|p| p.fill_token_or_uv == u32::from(token.raw())),
                "missing axis color token {token:?}"
            );
        }

        let axis_key = property_axis_node(42, 0, 3, PropertyAxis::W.index());
        assert!(out_idle.sub_hits.iter().any(|sc| sc.node == axis_key));
    }

    #[test]
    fn scrub_transaction_emits_start_preview_commit_and_cancel_for_vec3_and_quat() {
        let mut state = PropertyGridState::new();
        let initial_pos = PropertyValue::Vec3([1.0, 2.0, 3.0]);

        assert!(state.begin_scrub(0, 0, Some(PropertyAxis::Y), initial_pos.clone(), 100.0, 0.5));
        assert!(state.is_scrubbing());
        let preview = state.update_scrub(110.0).expect("preview value");
        assert_eq!(preview, PropertyValue::Vec3([1.0, 7.0, 3.0]));
        let committed = state.commit_scrub().expect("committed value");
        assert_eq!(committed, PropertyValue::Vec3([1.0, 7.0, 3.0]));
        assert!(!state.is_scrubbing());

        let events = state.drain_events();
        assert_eq!(events.len(), 3);
        assert_eq!(
            events[0],
            PropertyEditEvent::DragStarted {
                section: 0,
                row: 0,
                axis: Some(PropertyAxis::Y),
                initial_value: initial_pos.clone(),
            }
        );
        assert_eq!(
            events[1],
            PropertyEditEvent::ValuePreview {
                section: 0,
                row: 0,
                axis: Some(PropertyAxis::Y),
                value: PropertyValue::Vec3([1.0, 7.0, 3.0]),
            }
        );
        assert_eq!(
            events[2],
            PropertyEditEvent::Committed {
                section: 0,
                row: 0,
                axis: Some(PropertyAxis::Y),
                initial_value: initial_pos,
                final_value: PropertyValue::Vec3([1.0, 7.0, 3.0]),
            }
        );

        let initial_q = PropertyValue::Quat(euler_deg_to_quat([0.0, 30.0, 0.0]));
        assert!(state.begin_scrub(0, 1, Some(PropertyAxis::Y), initial_q.clone(), 50.0, 1.0));
        let preview_q = state.update_scrub(95.0).expect("quat preview");
        let PropertyValue::Quat(q_arr) = preview_q else {
            panic!("expected Quat preview");
        };
        let norm = (q_arr[0] * q_arr[0]
            + q_arr[1] * q_arr[1]
            + q_arr[2] * q_arr[2]
            + q_arr[3] * q_arr[3])
            .sqrt();
        assert!((norm - 1.0).abs() < 1e-6);
        assert!((quat_to_euler_deg(q_arr)[1] - 75.0).abs() < 1e-4);

        let restored = state.cancel_scrub().expect("restored quat");
        assert_eq!(restored, initial_q);
        let cancel_events = state.drain_events();
        assert_eq!(cancel_events.len(), 3);
        assert_eq!(
            cancel_events[2],
            PropertyEditEvent::Cancelled {
                section: 0,
                row: 1,
                axis: Some(PropertyAxis::Y),
                restored_value: initial_q,
            }
        );
    }
}
