use std::collections::BTreeMap;

use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use unbound_math::Vec2;
use unbound_widgets::{
    LinearOrderOverlay, MAX_USER_NODES_PER_CONTAINER, PersistKey, PersistedReorderLayout,
    SanitizeConfig, ScrollAxis, ScrollPersistence, ScrollState, ScrollViewDesc, ScrollableArea,
    sanitize_linear_overlay, sanitize_reorder_overlay,
};

pub const PERSISTED_UI_STATE_SCHEMA_VERSION: u32 = 1;

pub const DEFAULT_SCROLL_RESTORE_TIMEOUT_MS: u64 = 3_000;

#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PersistedScrollEntry {
    pub x: f32,
    pub y: f32,
}

impl PersistedScrollEntry {
    #[must_use]
    pub const fn from_vec2(offset: Vec2) -> Self {
        Self {
            x: offset.x,
            y: offset.y,
        }
    }

    #[must_use]
    pub fn to_vec2(self) -> Vec2 {
        let x = if self.x.is_finite() {
            self.x.max(0.0)
        } else {
            0.0
        };
        let y = if self.y.is_finite() {
            self.y.max(0.0)
        } else {
            0.0
        };
        Vec2::new(x, y)
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct AxisDesiredSize {
    pub width: Option<f32>,
    pub height: Option<f32>,
}

impl AxisDesiredSize {
    pub const NONE: Self = Self {
        width: None,
        height: None,
    };

    #[must_use]
    pub const fn new(width: Option<f32>, height: Option<f32>) -> Self {
        Self { width, height }
    }

    #[must_use]
    pub const fn both(width: f32, height: f32) -> Self {
        Self {
            width: Some(width),
            height: Some(height),
        }
    }

    #[must_use]
    pub const fn from_vec2(size: Vec2) -> Self {
        Self::both(size.x, size.y)
    }

    #[must_use]
    pub const fn width_only(width: f32) -> Self {
        Self {
            width: Some(width),
            height: None,
        }
    }

    #[must_use]
    pub const fn height_only(height: f32) -> Self {
        Self {
            width: None,
            height: Some(height),
        }
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.width.is_none() && self.height.is_none()
    }

    #[must_use]
    pub fn is_valid(self) -> bool {
        let width_ok = self.width.is_none_or(|w| w.is_finite() && w > 0.0);
        let height_ok = self.height.is_none_or(|h| h.is_finite() && h > 0.0);
        (self.width.is_some() || self.height.is_some()) && width_ok && height_ok
    }

    #[must_use]
    pub fn validated(self) -> Option<Self> {
        self.is_valid().then_some(self)
    }

    #[must_use]
    pub const fn merge_with(self, override_axes: Self) -> Self {
        Self {
            width: match override_axes.width {
                Some(w) => Some(w),
                None => self.width,
            },
            height: match override_axes.height {
                Some(h) => Some(h),
                None => self.height,
            },
        }
    }

    #[must_use]
    pub const fn resolve_with_fallback(self, fallback: Vec2) -> Vec2 {
        Vec2::new(
            match self.width {
                Some(w) => w,
                None => fallback.x,
            },
            match self.height {
                Some(h) => h,
                None => fallback.y,
            },
        )
    }

    #[must_use]
    pub fn to_both_vec2(self) -> Option<Vec2> {
        match (self.width, self.height) {
            (Some(w), Some(h)) if w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0 => {
                Some(Vec2::new(w, h))
            }
            _ => None,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PersistedPopupSize {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
}

impl PersistedPopupSize {
    #[must_use]
    pub const fn new(width: f32, height: f32) -> Self {
        Self {
            width: Some(width),
            height: Some(height),
        }
    }

    #[must_use]
    pub const fn from_axes(width: Option<f32>, height: Option<f32>) -> Self {
        Self { width, height }
    }

    #[must_use]
    pub const fn width_only(width: f32) -> Self {
        Self {
            width: Some(width),
            height: None,
        }
    }

    #[must_use]
    pub const fn height_only(height: f32) -> Self {
        Self {
            width: None,
            height: Some(height),
        }
    }

    #[must_use]
    pub const fn from_axis_desired(size: AxisDesiredSize) -> Self {
        Self {
            width: size.width,
            height: size.height,
        }
    }

    #[must_use]
    pub fn try_from_axis_desired(size: AxisDesiredSize) -> Option<Self> {
        let entry = Self::from_axis_desired(size);
        entry.is_valid().then_some(entry)
    }

    #[must_use]
    pub const fn from_vec2(size: Vec2) -> Self {
        Self::new(size.x, size.y)
    }

    #[must_use]
    pub fn try_from_vec2(size: Vec2) -> Option<Self> {
        let entry = Self::from_vec2(size);
        entry.is_valid().then_some(entry)
    }

    #[must_use]
    pub fn is_valid(self) -> bool {
        AxisDesiredSize::new(self.width, self.height).is_valid()
    }

    #[must_use]
    pub fn to_axis_desired(self) -> Option<AxisDesiredSize> {
        AxisDesiredSize::new(self.width, self.height).validated()
    }

    #[must_use]
    pub fn to_sanitized_vec2(self) -> Option<Vec2> {
        self.to_axis_desired()
            .and_then(AxisDesiredSize::to_both_vec2)
    }

    #[must_use]
    pub fn clamp_to_bounds(
        self,
        min_size: Vec2,
        max_size: Vec2,
        viewport_size: Vec2,
        safe_margin: f32,
    ) -> Option<Vec2> {
        let raw = self.to_sanitized_vec2()?;
        clamp_popup_size_to_bounds(raw, min_size, max_size, viewport_size, safe_margin)
    }
}

#[must_use]
pub fn clamp_popup_size_to_bounds(
    desired_size: Vec2,
    min_size: Vec2,
    max_size: Vec2,
    viewport_size: Vec2,
    safe_margin: f32,
) -> Option<Vec2> {
    if !desired_size.x.is_finite()
        || !desired_size.y.is_finite()
        || desired_size.x <= 0.0
        || desired_size.y <= 0.0
    {
        return None;
    }

    let margin = if safe_margin.is_finite() {
        safe_margin.max(0.0)
    } else {
        0.0
    };
    let avail_w = if viewport_size.x.is_finite() && viewport_size.x > 0.0 {
        (viewport_size.x - margin * 2.0).max(1.0)
    } else {
        f32::INFINITY
    };
    let avail_h = if viewport_size.y.is_finite() && viewport_size.y > 0.0 {
        (viewport_size.y - margin * 2.0).max(1.0)
    } else {
        f32::INFINITY
    };

    let raw_max_w = if max_size.x.is_nan() {
        f32::INFINITY
    } else if max_size.x.is_infinite() {
        if max_size.x.is_sign_positive() {
            f32::INFINITY
        } else {
            1.0
        }
    } else {
        max_size.x.max(1.0)
    };
    let raw_max_h = if max_size.y.is_nan() {
        f32::INFINITY
    } else if max_size.y.is_infinite() {
        if max_size.y.is_sign_positive() {
            f32::INFINITY
        } else {
            1.0
        }
    } else {
        max_size.y.max(1.0)
    };

    let upper_w = raw_max_w.min(avail_w).max(1.0);
    let upper_h = raw_max_h.min(avail_h).max(1.0);
    let lower_w = if min_size.x.is_finite() {
        min_size.x.max(1.0).min(upper_w)
    } else {
        1.0_f32.min(upper_w)
    };
    let lower_h = if min_size.y.is_finite() {
        min_size.y.max(1.0).min(upper_h)
    } else {
        1.0_f32.min(upper_h)
    };

    Some(Vec2::new(
        desired_size.x.clamp(lower_w, upper_w),
        desired_size.y.clamp(lower_h, upper_h),
    ))
}

#[must_use]
pub fn sanitize_persisted_reorder_layout(
    layout: &PersistedReorderLayout,
    config: &SanitizeConfig,
) -> PersistedReorderLayout {
    match layout {
        PersistedReorderLayout::Hierarchical(overlay) => {
            PersistedReorderLayout::Hierarchical(sanitize_reorder_overlay(overlay, config))
        }
        PersistedReorderLayout::Linear(overlay) => {
            PersistedReorderLayout::Linear(sanitize_linear_overlay(overlay, config.max_user_nodes))
        }
    }
}

fn sanitize_persisted_ratio(ratio: f64) -> f64 {
    if ratio.is_nan() {
        0.0
    } else if ratio == f64::INFINITY {
        1.0
    } else if ratio == f64::NEG_INFINITY {
        0.0
    } else {
        ratio.clamp(0.0, 1.0)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PersistedPanelStackState {
    #[serde(default, skip_serializing_if = "LinearOrderOverlay::is_empty")]
    pub order: LinearOrderOverlay,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub expanded: BTreeMap<String, bool>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub flex_weights: BTreeMap<String, f32>,
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub exclusive_mode: bool,
}

impl PersistedPanelStackState {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
            && self.expanded.is_empty()
            && self.flex_weights.is_empty()
            && !self.exclusive_mode
    }
}

#[must_use]
pub fn sanitize_persisted_panel_stack_state(
    state: &PersistedPanelStackState,
) -> PersistedPanelStackState {
    PersistedPanelStackState {
        order: sanitize_linear_overlay(&state.order, MAX_USER_NODES_PER_CONTAINER),
        expanded: state.expanded.clone(),
        flex_weights: unbound_widgets::sanitize_flex_weights(&state.flex_weights),
        exclusive_mode: state.exclusive_mode,
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PersistedUiStateSnapshot {
    pub schema_version: u32,
    pub scroll_offsets: BTreeMap<PersistKey, PersistedScrollEntry>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub logical_scroll_ratios: BTreeMap<PersistKey, f64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub popup_sizes: BTreeMap<PersistKey, PersistedPopupSize>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub reorder_layouts: BTreeMap<PersistKey, PersistedReorderLayout>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub panel_stacks: BTreeMap<PersistKey, PersistedPanelStackState>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extensions: BTreeMap<String, serde_json::Value>,
}

impl Default for PersistedUiStateSnapshot {
    fn default() -> Self {
        Self {
            schema_version: PERSISTED_UI_STATE_SCHEMA_VERSION,
            scroll_offsets: BTreeMap::new(),
            logical_scroll_ratios: BTreeMap::new(),
            popup_sizes: BTreeMap::new(),
            reorder_layouts: BTreeMap::new(),
            panel_stacks: BTreeMap::new(),
            extensions: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScrollRestoreTicket {
    pub key: PersistKey,
    pub target_offset: Vec2,
    pub created_at_ms: u64,
    pub timeout_ms: u64,
    pub content_ready: bool,
}

impl ScrollRestoreTicket {
    #[must_use]
    pub const fn new(key: PersistKey, target_offset: Vec2, created_at_ms: u64) -> Self {
        Self {
            key,
            target_offset,
            created_at_ms,
            timeout_ms: DEFAULT_SCROLL_RESTORE_TIMEOUT_MS,
            content_ready: false,
        }
    }

    #[must_use]
    pub const fn is_expired(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.created_at_ms) >= self.timeout_ms
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LogicalScrollRestoreTicket {
    pub key: PersistKey,
    pub target_ratio: f64,
    pub created_at_ms: u64,
    pub timeout_ms: u64,
    pub content_ready: bool,
}

impl LogicalScrollRestoreTicket {
    #[must_use]
    pub fn new(key: PersistKey, target_ratio: f64, created_at_ms: u64) -> Self {
        Self {
            key,
            target_ratio: sanitize_persisted_ratio(target_ratio),
            created_at_ms,
            timeout_ms: DEFAULT_SCROLL_RESTORE_TIMEOUT_MS,
            content_ready: false,
        }
    }

    #[must_use]
    pub const fn is_expired(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.created_at_ms) >= self.timeout_ms
    }
}

#[derive(Clone, Debug, Default)]
pub struct ScrollPersistenceManager {
    last_known_offsets: BTreeMap<PersistKey, PersistedScrollEntry>,
    pending_tickets: BTreeMap<PersistKey, ScrollRestoreTicket>,
    last_known_logical_ratios: BTreeMap<PersistKey, f64>,
    pending_logical_tickets: BTreeMap<PersistKey, LogicalScrollRestoreTicket>,
    area_id_to_key: FxHashMap<u64, PersistKey>,
    extensions: BTreeMap<String, serde_json::Value>,
    timeout_ms: u64,
}

impl ScrollPersistenceManager {
    #[must_use]
    pub fn new() -> Self {
        Self {
            last_known_offsets: BTreeMap::new(),
            pending_tickets: BTreeMap::new(),
            last_known_logical_ratios: BTreeMap::new(),
            pending_logical_tickets: BTreeMap::new(),
            area_id_to_key: FxHashMap::default(),
            extensions: BTreeMap::new(),
            timeout_ms: DEFAULT_SCROLL_RESTORE_TIMEOUT_MS,
        }
    }

    pub fn set_timeout_ms(&mut self, timeout_ms: u64) {
        self.timeout_ms = timeout_ms;
    }

    pub fn hydrate(&mut self, snapshot: PersistedUiStateSnapshot, now_ms: u64) {
        self.pending_tickets.clear();
        self.pending_logical_tickets.clear();
        self.last_known_offsets = snapshot.scroll_offsets.clone();
        self.last_known_logical_ratios = snapshot
            .logical_scroll_ratios
            .iter()
            .map(|(k, &v)| (k.clone(), sanitize_persisted_ratio(v)))
            .collect();
        self.extensions = snapshot.extensions;
        let timeout_ms = if self.timeout_ms == 0 {
            DEFAULT_SCROLL_RESTORE_TIMEOUT_MS
        } else {
            self.timeout_ms
        };
        for (key, entry) in snapshot.scroll_offsets {
            let target = entry.to_vec2();
            let mut ticket = ScrollRestoreTicket::new(key.clone(), target, now_ms);
            ticket.timeout_ms = timeout_ms;
            self.pending_tickets.insert(key, ticket);
        }
        for (key, ratio) in snapshot.logical_scroll_ratios {
            let mut ticket = LogicalScrollRestoreTicket::new(key.clone(), ratio, now_ms);
            ticket.timeout_ms = timeout_ms;
            self.pending_logical_tickets.insert(key, ticket);
        }
    }

    #[must_use]
    pub fn export(&self) -> PersistedUiStateSnapshot {
        let mut offsets = self.last_known_offsets.clone();
        for (key, ticket) in &self.pending_tickets {
            offsets.insert(
                key.clone(),
                PersistedScrollEntry::from_vec2(ticket.target_offset),
            );
        }
        let mut logical_ratios = self.last_known_logical_ratios.clone();
        for (key, ticket) in &self.pending_logical_tickets {
            logical_ratios.insert(key.clone(), sanitize_persisted_ratio(ticket.target_ratio));
        }
        PersistedUiStateSnapshot {
            schema_version: PERSISTED_UI_STATE_SCHEMA_VERSION,
            scroll_offsets: offsets,
            logical_scroll_ratios: logical_ratios,
            popup_sizes: BTreeMap::new(),
            reorder_layouts: BTreeMap::new(),
            panel_stacks: BTreeMap::new(),
            extensions: self.extensions.clone(),
        }
    }

    #[must_use]
    pub fn has_pending_ticket(&self, key: &PersistKey) -> bool {
        self.pending_tickets.contains_key(key) || self.pending_logical_tickets.contains_key(key)
    }

    pub fn mark_content_ready(&mut self, key: &PersistKey) {
        if let Some(ticket) = self.pending_tickets.get_mut(key) {
            ticket.content_ready = true;
        }
        if let Some(ticket) = self.pending_logical_tickets.get_mut(key) {
            ticket.content_ready = true;
        }
    }

    pub fn override_target(&mut self, key: &PersistKey, target_offset: Vec2) {
        let sanitized = PersistedScrollEntry::from_vec2(target_offset).to_vec2();
        if let Some(ticket) = self.pending_tickets.get_mut(key) {
            ticket.target_offset = sanitized;
            ticket.content_ready = true;
        }
        self.last_known_offsets
            .insert(key.clone(), PersistedScrollEntry::from_vec2(sanitized));
    }

    pub fn override_logical_ratio(&mut self, key: &PersistKey, target_ratio: f64) {
        let sanitized = sanitize_persisted_ratio(target_ratio);
        if let Some(ticket) = self.pending_logical_tickets.get_mut(key) {
            ticket.target_ratio = sanitized;
            ticket.content_ready = true;
        }
        self.last_known_logical_ratios
            .insert(key.clone(), sanitized);
    }

    pub fn cancel_on_user_interrupt(&mut self, area_id: u64) -> bool {
        if let Some(key) = self.area_id_to_key.get(&area_id).cloned() {
            let removed_phys = self.pending_tickets.remove(&key).is_some();
            let removed_logical = self.pending_logical_tickets.remove(&key).is_some();
            return removed_phys || removed_logical;
        }
        false
    }

    pub fn cancel_key(&mut self, key: &PersistKey) -> bool {
        let removed_phys = self.pending_tickets.remove(key).is_some();
        let removed_logical = self.pending_logical_tickets.remove(key).is_some();
        removed_phys || removed_logical
    }

    pub fn record_live_logical_ratio(&mut self, area_id: u64, ratio: f64) {
        if let Some(key) = self.area_id_to_key.get(&area_id).cloned() {
            if !self.pending_logical_tickets.contains_key(&key) {
                self.last_known_logical_ratios
                    .insert(key, sanitize_persisted_ratio(ratio));
            }
        }
    }

    pub fn resolve_frame_logical_viewport(
        &mut self,
        area_id: u64,
        persistence: &ScrollPersistence,
        current_ratio: f64,
        is_overflowing: bool,
        content_ready: bool,
        now_ms: u64,
    ) -> Option<f64> {
        let ScrollPersistence::Persist(key) = persistence else {
            self.area_id_to_key.remove(&area_id);
            return None;
        };

        self.area_id_to_key.insert(area_id, key.clone());

        if let Some(ticket) = self.pending_logical_tickets.get(key) {
            let target = sanitize_persisted_ratio(ticket.target_ratio);
            let zero_target = target <= 1e-12;
            let ready_to_apply = zero_target
                || (content_ready && is_overflowing)
                || ticket.content_ready
                || ticket.is_expired(now_ms);
            if ready_to_apply {
                self.pending_logical_tickets.remove(key);
                self.last_known_logical_ratios.insert(key.clone(), target);
                return Some(target);
            }
            return None;
        }

        self.last_known_logical_ratios
            .insert(key.clone(), sanitize_persisted_ratio(current_ratio));
        None
    }

    pub fn record_live_offset(&mut self, area_id: u64, offset: Vec2) {
        if let Some(key) = self.area_id_to_key.get(&area_id).cloned() {
            if !self.pending_tickets.contains_key(&key) {
                self.last_known_offsets
                    .insert(key, PersistedScrollEntry::from_vec2(offset));
            }
        }
    }

    pub fn resolve_frame_area(
        &mut self,
        area: &ScrollableArea,
        desc: &ScrollViewDesc,
        state: &mut ScrollState,
        now_ms: u64,
    ) -> bool {
        let ScrollPersistence::Persist(ref key) = area.persistence else {
            self.area_id_to_key.remove(&area.id);
            return false;
        };

        self.area_id_to_key.insert(area.id, key.clone());

        if let Some(ticket) = self.pending_tickets.get(key) {
            let max_off = desc.max_offset();
            let target = ticket.target_offset;
            let zero_target = target.x <= 0.5 && target.y <= 0.5;
            let axis_satisfied = match area.axis {
                ScrollAxis::Vertical => max_off.y + 0.5 >= target.y && desc.content_size.y > 0.0,
                ScrollAxis::Horizontal => max_off.x + 0.5 >= target.x && desc.content_size.x > 0.0,
                ScrollAxis::Both => {
                    max_off.x + 0.5 >= target.x
                        && max_off.y + 0.5 >= target.y
                        && (desc.content_size.x > 0.0 || desc.content_size.y > 0.0)
                }
            };
            let ready_to_apply =
                zero_target || axis_satisfied || ticket.content_ready || ticket.is_expired(now_ms);
            if ready_to_apply {
                let clamped = desc.clamp_offset(target);
                state.jump_to(desc, clamped);
                self.pending_tickets.remove(key);
                self.last_known_offsets
                    .insert(key.clone(), PersistedScrollEntry::from_vec2(clamped));
                return true;
            }
            return false;
        }

        self.last_known_offsets
            .insert(key.clone(), PersistedScrollEntry::from_vec2(state.offset()));
        false
    }
}
