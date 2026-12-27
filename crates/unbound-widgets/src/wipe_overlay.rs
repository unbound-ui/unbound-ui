use core::f32::consts::{PI, TAU};

use accesskit::Role;
use serde::{Deserialize, Serialize};
use unbound_a11y::A11yNode;
use unbound_gpu::data::{
    GpuPayload, GpuPrimitiveInstance, PrimFlags, PrimType, SubElement, pack_rgba8,
};
use unbound_gpu::spatial_clip::{
    SpatialClipParams, build_parallel_stripe_clips, build_radial_pie_clips, wrap_angle_tau,
};
use unbound_input::{CursorKind, HitRegion, UI_LAYER};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;
use unbound_world::DirtyFlags;

use crate::primitive::{arc_stroke, instance};
use crate::splitter_bar::splitter_cursor;
use crate::{ScrollAxis, WidgetOutput};

pub const MULTI_WIPE_DEFAULT_Z: u16 = 742;
pub const DEFAULT_STRIPE_MIN_GAP: f32 = 0.03;
pub const DEFAULT_RADIAL_MIN_ANGLE_GAP_RAD: f32 = 5.0 * PI / 180.0;
pub const DEFAULT_SNAP_THRESHOLD_RAD: f32 = 4.0 * PI / 180.0;
pub const HAIRLINE_THICKNESS_PX: f32 = 1.0;
pub const HAIRLINE_SHADOW_THICKNESS_PX: f32 = 2.0;
pub const PROXIMITY_HOVER_RADIUS_PX: f32 = 20.0;
pub const ROTATION_RING_RADIUS_PX: f32 = 26.0;
pub const ROTATION_RING_HIT_BAND_PX: f32 = 10.0;
pub const DEFAULT_CHROME_FADE_IN_RATE: f32 = 14.0;
pub const DEFAULT_CHROME_FADE_OUT_RATE: f32 = 8.0;
pub const DEFAULT_HINT_DURATION_SECS: f32 = 1.2;
pub const DEFAULT_BLINK_INTERVAL_SECS: f32 = 0.65;

const HAIRLINE_LIGHT_RGBA: [u8; 4] = [255, 255, 255, 168];
const HAIRLINE_DARK_SHADOW_RGBA: [u8; 4] = [0, 0, 0, 96];
const HANDLE_FILL_RGBA: [u8; 4] = [245, 245, 245, 232];
const HANDLE_SHADOW_RGBA: [u8; 4] = [0, 0, 0, 128];
const HANDLE_RADIUS_PX: f32 = 5.0;
const HUB_HANDLE_RADIUS_PX: f32 = 6.0;
const SNAP_ANGLES_RAD: [f32; 8] = [
    0.0,
    PI * 0.25,
    PI * 0.5,
    PI * 0.75,
    PI,
    PI * 1.25,
    PI * 1.5,
    PI * 1.75,
];

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WipeGeometryMode {
    #[default]
    ParallelStripes,
    RadialPie,
    ActivePair,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum ActivePairSubMode {
    #[default]
    SplitLine,
    OnionSkin {
        opacity: f32,
    },
    Blink {
        interval_secs: f32,
        elapsed_secs: f32,
        show_target: bool,
    },
}

impl ActivePairSubMode {
    #[must_use]
    pub fn onion_skin(opacity: f32) -> Self {
        let clamped = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            0.5
        };
        Self::OnionSkin { opacity: clamped }
    }

    #[must_use]
    pub fn blink(interval_secs: f32) -> Self {
        let interval = if interval_secs.is_finite() && interval_secs > 0.05 {
            interval_secs
        } else {
            DEFAULT_BLINK_INTERVAL_SECS
        };
        Self::Blink {
            interval_secs: interval,
            elapsed_secs: 0.0,
            show_target: false,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum WipeHitTarget {
    #[default]
    None,
    SplitLine(usize),
    RadialCenter,
    RadialRay(usize),
    RotationRing,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TransientLayerHint {
    pub mode: WipeGeometryMode,
    pub active_layer: Option<usize>,
    pub secondary_layer: Option<usize>,
    pub angle_deg: f32,
    pub opacity: f32,
    pub remaining_secs: f32,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct WipeOverlayStep {
    pub changed: bool,
    pub dirty: DirtyFlags,
    pub hit: WipeHitTarget,
    pub needs_tick: bool,
}

impl WipeOverlayStep {
    #[must_use]
    pub const fn idle() -> Self {
        Self {
            changed: false,
            dirty: DirtyFlags::from_bits_truncate(0),
            hit: WipeHitTarget::None,
            needs_tick: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MultiLayerWipeState {
    pub layer_count: usize,
    pub mode: WipeGeometryMode,
    pub theta_rad: f32,
    pub splits: Vec<f32>,
    pub min_gap: f32,
    pub snap_angles: bool,
    pub snap_threshold_rad: f32,
    pub center_norm: [f32; 2],
    pub ray_angles_rad: Vec<f32>,
    pub min_angle_gap_rad: f32,
    pub active_split: f32,
    pub base_layer: usize,
    pub target_layer: usize,
    pub active_pair_sub_mode: ActivePairSubMode,
}

impl Default for MultiLayerWipeState {
    fn default() -> Self {
        Self::new(2)
    }
}

impl MultiLayerWipeState {
    #[must_use]
    pub fn new(layer_count: usize) -> Self {
        let count = layer_count.max(1);
        let splits = even_splits(count);
        let ray_angles_rad = even_ray_angles(count);
        let target_layer = if count >= 2 { 1 } else { 0 };
        Self {
            layer_count: count,
            mode: WipeGeometryMode::ParallelStripes,
            theta_rad: 0.0,
            splits,
            min_gap: DEFAULT_STRIPE_MIN_GAP,
            snap_angles: true,
            snap_threshold_rad: DEFAULT_SNAP_THRESHOLD_RAD,
            center_norm: [0.5, 0.5],
            ray_angles_rad,
            min_angle_gap_rad: DEFAULT_RADIAL_MIN_ANGLE_GAP_RAD,
            active_split: 0.5,
            base_layer: 0,
            target_layer,
            active_pair_sub_mode: ActivePairSubMode::SplitLine,
        }
    }

    pub fn set_layer_count(&mut self, layer_count: usize) {
        let count = layer_count.max(1);
        if self.layer_count == count {
            return;
        }
        self.layer_count = count;
        self.splits = even_splits(count);
        self.ray_angles_rad = even_ray_angles(count);
        self.base_layer = self.base_layer.min(count.saturating_sub(1));
        if count >= 2 {
            self.target_layer = self.target_layer.min(count - 1);
            if self.target_layer == self.base_layer {
                self.target_layer = (self.base_layer + 1) % count;
            }
        } else {
            self.target_layer = 0;
        }
    }

    pub fn set_mode(&mut self, mode: WipeGeometryMode) -> bool {
        if self.mode == mode {
            return false;
        }
        self.mode = mode;
        true
    }

    pub fn set_theta_rad(&mut self, theta_rad: f32) -> bool {
        let raw = wrap_angle_tau(sanitize_finite(theta_rad));
        let next = if self.snap_angles {
            snap_angle_rad(raw, self.snap_threshold_rad)
        } else {
            raw
        };
        if angle_diff_abs(self.theta_rad, next) <= 1.0e-6 {
            return false;
        }
        self.theta_rad = next;
        true
    }

    pub fn rotate_by_rad(&mut self, delta_rad: f32) -> bool {
        let delta = sanitize_finite(delta_rad);
        if delta.abs() <= 1.0e-6 {
            return false;
        }
        match self.mode {
            WipeGeometryMode::ParallelStripes | WipeGeometryMode::ActivePair => {
                self.set_theta_rad(self.theta_rad + delta)
            }
            WipeGeometryMode::RadialPie => {
                if self.ray_angles_rad.is_empty() {
                    return false;
                }
                for angle in &mut self.ray_angles_rad {
                    *angle = wrap_angle_tau(*angle + delta);
                }
                true
            }
        }
    }

    pub fn effective_min_gap(&self) -> f32 {
        let count = self.splits.len();
        if count == 0 {
            return DEFAULT_STRIPE_MIN_GAP;
        }
        let requested = if self.min_gap.is_finite() && self.min_gap > 0.0 {
            self.min_gap
        } else {
            DEFAULT_STRIPE_MIN_GAP
        };
        let max_feasible = 1.0 / (count as f32 + 1.0);
        requested.min(max_feasible * 0.99)
    }

    pub fn set_split_with_push(&mut self, index: usize, target: f32) -> bool {
        if index >= self.splits.len() {
            return false;
        }
        let gap = self.effective_min_gap();
        let lower_bound = gap * (index as f32 + 1.0);
        let upper_bound = 1.0 - gap * (self.splits.len() - index) as f32;
        let clamped = sanitize_finite(target).clamp(lower_bound, upper_bound);
        if (self.splits[index] - clamped).abs() <= 1.0e-6 {
            return false;
        }
        self.splits[index] = clamped;

        for i in (0..index).rev() {
            let max_allowed = self.splits[i + 1] - gap;
            if self.splits[i] > max_allowed {
                self.splits[i] = max_allowed;
            }
        }
        for i in (index + 1)..self.splits.len() {
            let min_allowed = self.splits[i - 1] + gap;
            if self.splits[i] < min_allowed {
                self.splits[i] = min_allowed;
            }
        }
        true
    }

    pub fn set_active_split(&mut self, target: f32) -> bool {
        let gap = if self.min_gap.is_finite() && self.min_gap > 0.0 {
            self.min_gap.clamp(0.0, 0.45)
        } else {
            DEFAULT_STRIPE_MIN_GAP
        };
        let clamped = sanitize_finite(target).clamp(gap, 1.0 - gap);
        if (self.active_split - clamped).abs() <= 1.0e-6 {
            return false;
        }
        self.active_split = clamped;
        true
    }

    pub fn set_radial_center(&mut self, center_norm: [f32; 2]) -> bool {
        let next = [
            sanitize_finite(center_norm[0]).clamp(0.0, 1.0),
            sanitize_finite(center_norm[1]).clamp(0.0, 1.0),
        ];
        if (self.center_norm[0] - next[0]).abs() <= 1.0e-6
            && (self.center_norm[1] - next[1]).abs() <= 1.0e-6
        {
            return false;
        }
        self.center_norm = next;
        true
    }

    pub fn effective_min_angle_gap_rad(&self) -> f32 {
        let count = self.ray_angles_rad.len();
        if count < 2 {
            return DEFAULT_RADIAL_MIN_ANGLE_GAP_RAD;
        }
        let requested = if self.min_angle_gap_rad.is_finite() && self.min_angle_gap_rad > 0.0 {
            self.min_angle_gap_rad
        } else {
            DEFAULT_RADIAL_MIN_ANGLE_GAP_RAD
        };
        let max_feasible = TAU / count as f32;
        requested.min(max_feasible * 0.99)
    }

    pub fn set_ray_angle_with_push(&mut self, index: usize, target_rad: f32) -> bool {
        let n = self.ray_angles_rad.len();
        if index >= n {
            return false;
        }
        let next = wrap_angle_tau(sanitize_finite(target_rad));
        let prev = self.ray_angles_rad[index];
        let delta = shortest_signed_angle_rad(prev, next);
        if delta.abs() <= 1.0e-6 {
            return false;
        }
        if n == 1 {
            self.ray_angles_rad[0] = next;
            return true;
        }

        let min_gap = self.effective_min_angle_gap_rad();
        let mut unwrapped = vec![0.0_f32; n];
        unwrapped[0] = self.ray_angles_rad[0];
        for i in 1..n {
            let step = wrap_angle_tau(self.ray_angles_rad[i] - self.ray_angles_rad[i - 1]);
            unwrapped[i] = unwrapped[i - 1] + step;
        }

        let prev_idx = (index + n - 1) % n;
        let next_idx = (index + 1) % n;
        let cw_avail = if n == 2 {
            (TAU - min_gap * 2.0).max(0.0)
        } else {
            (TAU - min_gap * (n as f32)).max(0.0)
        };
        let dist_prev = wrap_angle_tau(self.ray_angles_rad[index] - self.ray_angles_rad[prev_idx]);
        let dist_next = wrap_angle_tau(self.ray_angles_rad[next_idx] - self.ray_angles_rad[index]);

        if delta > 0.0 {
            let push_limit = delta.min(cw_avail + (dist_next - min_gap).max(0.0));
            let moved = unwrapped[index] + push_limit;
            let mut offsets = vec![0.0_f32; n];
            for (i, slot) in offsets.iter_mut().enumerate() {
                let rel = (i + n - index) % n;
                let base_rel = if i >= index {
                    unwrapped[i] - unwrapped[index]
                } else {
                    unwrapped[i] + TAU - unwrapped[index]
                };
                *slot = if rel == 0 {
                    push_limit
                } else {
                    let min_req = push_limit + min_gap * rel as f32;
                    let max_req = TAU + push_limit - min_gap * (n - rel) as f32;
                    base_rel.max(min_req).min(max_req)
                };
            }
            for (i, &off) in offsets.iter().enumerate() {
                self.ray_angles_rad[i] = wrap_angle_tau(unwrapped[index] + off);
            }
            let _ = moved;
        } else {
            let neg = -delta;
            let push_limit = neg.min(cw_avail + (dist_prev - min_gap).max(0.0));
            let mut offsets = vec![0.0_f32; n];
            for (i, slot) in offsets.iter_mut().enumerate() {
                let rel = (index + n - i) % n;
                let base_rel = if i <= index {
                    unwrapped[index] - unwrapped[i]
                } else {
                    unwrapped[index] + TAU - unwrapped[i]
                };
                *slot = if rel == 0 {
                    push_limit
                } else {
                    let min_req = push_limit + min_gap * rel as f32;
                    let max_req = TAU + push_limit - min_gap * (n - rel) as f32;
                    base_rel.max(min_req).min(max_req)
                };
            }
            for (i, &off) in offsets.iter().enumerate() {
                self.ray_angles_rad[i] = wrap_angle_tau(unwrapped[index] - off);
            }
        }
        true
    }

    pub fn set_base_layer(&mut self, index: usize) -> bool {
        if index >= self.layer_count || index == self.base_layer {
            return false;
        }
        self.base_layer = index;
        if self.layer_count >= 2 && self.target_layer == self.base_layer {
            self.target_layer = (self.base_layer + 1) % self.layer_count;
        }
        true
    }

    pub fn set_target_layer(&mut self, index: usize) -> bool {
        if index >= self.layer_count || index == self.target_layer {
            return false;
        }
        if self.layer_count >= 2 && index == self.base_layer {
            return false;
        }
        self.target_layer = index;
        true
    }

    pub fn cycle_target_layer(&mut self) -> bool {
        if self.layer_count < 2 {
            return false;
        }
        let mut next = (self.target_layer + 1) % self.layer_count;
        if next == self.base_layer {
            next = (next + 1) % self.layer_count;
        }
        if next == self.target_layer {
            return false;
        }
        self.target_layer = next;
        true
    }

    pub fn set_active_pair_sub_mode(&mut self, sub_mode: ActivePairSubMode) -> bool {
        if self.active_pair_sub_mode == sub_mode {
            return false;
        }
        self.active_pair_sub_mode = sub_mode;
        true
    }

    pub fn toggle_blink(&mut self) -> bool {
        match &mut self.active_pair_sub_mode {
            ActivePairSubMode::Blink {
                elapsed_secs,
                show_target,
                ..
            } => {
                *show_target = !*show_target;
                *elapsed_secs = 0.0;
                true
            }
            _ => false,
        }
    }

    pub fn reset_geometry(&mut self) {
        self.theta_rad = 0.0;
        self.splits = even_splits(self.layer_count);
        self.center_norm = [0.5, 0.5];
        self.ray_angles_rad = even_ray_angles(self.layer_count);
        self.active_split = 0.5;
    }

    #[must_use]
    pub fn export_spatial_clips(&self, rect: [f32; 4]) -> Vec<SpatialClipParams> {
        if self.layer_count <= 1 {
            return vec![SpatialClipParams::none()];
        }
        match self.mode {
            WipeGeometryMode::ParallelStripes => {
                build_parallel_stripe_clips(rect, self.theta_rad, &self.splits)
            }
            WipeGeometryMode::RadialPie => {
                build_radial_pie_clips(rect, self.center_norm, &self.ray_angles_rad)
            }
            WipeGeometryMode::ActivePair => {
                let mut clips = vec![empty_clip(rect); self.layer_count];
                match self.active_pair_sub_mode {
                    ActivePairSubMode::SplitLine => {
                        if let Some(slot) = clips.get_mut(self.base_layer) {
                            *slot = SpatialClipParams::linear_band(
                                rect,
                                self.theta_rad,
                                None,
                                Some(self.active_split),
                            );
                        }
                        if let Some(slot) = clips.get_mut(self.target_layer) {
                            *slot = SpatialClipParams::linear_band(
                                rect,
                                self.theta_rad,
                                Some(self.active_split),
                                None,
                            );
                        }
                    }
                    ActivePairSubMode::OnionSkin { .. } => {
                        if let Some(slot) = clips.get_mut(self.base_layer) {
                            *slot = SpatialClipParams::none();
                        }
                        if let Some(slot) = clips.get_mut(self.target_layer) {
                            *slot = SpatialClipParams::none();
                        }
                    }
                    ActivePairSubMode::Blink { show_target, .. } => {
                        let visible_idx = if show_target {
                            self.target_layer
                        } else {
                            self.base_layer
                        };
                        if let Some(slot) = clips.get_mut(visible_idx) {
                            *slot = SpatialClipParams::none();
                        }
                    }
                }
                clips
            }
        }
    }

    #[must_use]
    pub fn layer_opacity(&self, layer_index: usize) -> f32 {
        if layer_index >= self.layer_count {
            return 0.0;
        }
        match self.mode {
            WipeGeometryMode::ParallelStripes | WipeGeometryMode::RadialPie => 1.0,
            WipeGeometryMode::ActivePair => match self.active_pair_sub_mode {
                ActivePairSubMode::SplitLine => {
                    if layer_index == self.base_layer || layer_index == self.target_layer {
                        1.0
                    } else {
                        0.0
                    }
                }
                ActivePairSubMode::OnionSkin { opacity } => {
                    if layer_index == self.base_layer {
                        1.0
                    } else if layer_index == self.target_layer {
                        opacity.clamp(0.0, 1.0)
                    } else {
                        0.0
                    }
                }
                ActivePairSubMode::Blink { show_target, .. } => {
                    let visible = if show_target {
                        self.target_layer
                    } else {
                        self.base_layer
                    };
                    if layer_index == visible { 1.0 } else { 0.0 }
                }
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MultiLayerWipeController {
    state: MultiLayerWipeState,
    hovered: WipeHitTarget,
    dragging: WipeHitTarget,
    drag_start_angle_rad: f32,
    drag_base_theta_rad: f32,
    chrome_opacity: f32,
    transient_hint: Option<TransientLayerHint>,
    pub z: u16,
}

impl Default for MultiLayerWipeController {
    fn default() -> Self {
        Self::new(2)
    }
}

impl MultiLayerWipeController {
    #[must_use]
    pub fn new(layer_count: usize) -> Self {
        Self {
            state: MultiLayerWipeState::new(layer_count),
            hovered: WipeHitTarget::None,
            dragging: WipeHitTarget::None,
            drag_start_angle_rad: 0.0,
            drag_base_theta_rad: 0.0,
            chrome_opacity: 0.0,
            transient_hint: None,
            z: MULTI_WIPE_DEFAULT_Z,
        }
    }

    #[must_use]
    pub fn from_state(state: MultiLayerWipeState) -> Self {
        Self {
            state,
            hovered: WipeHitTarget::None,
            dragging: WipeHitTarget::None,
            drag_start_angle_rad: 0.0,
            drag_base_theta_rad: 0.0,
            chrome_opacity: 0.0,
            transient_hint: None,
            z: MULTI_WIPE_DEFAULT_Z,
        }
    }

    #[inline]
    #[must_use]
    pub const fn state(&self) -> &MultiLayerWipeState {
        &self.state
    }

    #[inline]
    pub fn state_mut(&mut self) -> &mut MultiLayerWipeState {
        &mut self.state
    }

    #[inline]
    #[must_use]
    pub const fn chrome_opacity(&self) -> f32 {
        self.chrome_opacity
    }

    #[inline]
    #[must_use]
    pub const fn hovered_target(&self) -> WipeHitTarget {
        self.hovered
    }

    #[inline]
    #[must_use]
    pub const fn dragging_target(&self) -> WipeHitTarget {
        self.dragging
    }

    #[inline]
    #[must_use]
    pub const fn is_dragging(&self) -> bool {
        !matches!(self.dragging, WipeHitTarget::None)
    }

    #[inline]
    #[must_use]
    pub const fn is_hovered(&self) -> bool {
        !matches!(self.hovered, WipeHitTarget::None)
    }

    #[inline]
    #[must_use]
    pub fn is_resting(&self) -> bool {
        !self.is_hovered()
            && !self.is_dragging()
            && self.chrome_opacity <= 1.0e-3
            && self.transient_hint.is_none()
    }

    #[inline]
    #[must_use]
    pub const fn transient_hint(&self) -> Option<&TransientLayerHint> {
        self.transient_hint.as_ref()
    }

    pub fn set_mode(&mut self, mode: WipeGeometryMode) -> WipeOverlayStep {
        let changed = self.state.set_mode(mode);
        if changed {
            self.hovered = WipeHitTarget::None;
            self.dragging = WipeHitTarget::None;
            self.trigger_hint(None, None);
            return WipeOverlayStep {
                changed: true,
                dirty: DirtyFlags::PAINT,
                hit: WipeHitTarget::None,
                needs_tick: true,
            };
        }
        WipeOverlayStep::idle()
    }

    pub fn set_layer_count(&mut self, layer_count: usize) -> WipeOverlayStep {
        let prev = self.state.layer_count;
        self.state.set_layer_count(layer_count);
        if self.state.layer_count != prev {
            self.hovered = WipeHitTarget::None;
            self.dragging = WipeHitTarget::None;
            self.trigger_hint(None, None);
            return WipeOverlayStep {
                changed: true,
                dirty: DirtyFlags::PAINT,
                hit: WipeHitTarget::None,
                needs_tick: true,
            };
        }
        WipeOverlayStep::idle()
    }

    pub fn cycle_target_layer(&mut self) -> WipeOverlayStep {
        let changed = self.state.cycle_target_layer();
        if changed {
            self.trigger_hint(Some(self.state.target_layer), Some(self.state.base_layer));
            return WipeOverlayStep {
                changed: true,
                dirty: DirtyFlags::PAINT,
                hit: WipeHitTarget::None,
                needs_tick: true,
            };
        }
        WipeOverlayStep::idle()
    }

    pub fn set_active_pair_sub_mode(&mut self, sub_mode: ActivePairSubMode) -> WipeOverlayStep {
        let changed = self.state.set_active_pair_sub_mode(sub_mode);
        if changed {
            self.trigger_hint(Some(self.state.target_layer), Some(self.state.base_layer));
            return WipeOverlayStep {
                changed: true,
                dirty: DirtyFlags::PAINT,
                hit: WipeHitTarget::None,
                needs_tick: matches!(sub_mode, ActivePairSubMode::Blink { .. })
                    || self.transient_hint.is_some(),
            };
        }
        WipeOverlayStep::idle()
    }

    pub fn toggle_blink(&mut self) -> WipeOverlayStep {
        if self.state.toggle_blink() {
            self.trigger_hint(Some(self.state.target_layer), Some(self.state.base_layer));
            return WipeOverlayStep {
                changed: true,
                dirty: DirtyFlags::PAINT,
                hit: WipeHitTarget::None,
                needs_tick: true,
            };
        }
        WipeOverlayStep::idle()
    }

    #[must_use]
    pub fn hit_test(&self, stage_rect: Rect, pointer: Vec2) -> WipeHitTarget {
        if !is_valid_rect(stage_rect) || self.state.layer_count < 2 {
            return WipeHitTarget::None;
        }
        let px = [pointer.x, pointer.y];
        match self.state.mode {
            WipeGeometryMode::ParallelStripes => {
                for (i, &t) in self.state.splits.iter().enumerate() {
                    let (anchor, _normal, dir) =
                        linear_split_anchor_and_normal(stage_rect, self.state.theta_rad, t);
                    if i == 0 && (anchor[0] - px[0]).hypot(anchor[1] - px[1])
                        >= ROTATION_RING_RADIUS_PX - ROTATION_RING_HIT_BAND_PX * 0.5
                        && (anchor[0] - px[0]).hypot(anchor[1] - px[1])
                            <= ROTATION_RING_RADIUS_PX + ROTATION_RING_HIT_BAND_PX * 0.5
                    {
                        return WipeHitTarget::RotationRing;
                    }
                    if let Some((a, b)) = clip_line_to_rect(anchor, dir, stage_rect)
                        && point_to_segment_distance(px, a, b) <= PROXIMITY_HOVER_RADIUS_PX
                    {
                        return WipeHitTarget::SplitLine(i);
                    }
                }
                WipeHitTarget::None
            }
            WipeGeometryMode::RadialPie => {
                let hub = radial_center_px(stage_rect, self.state.center_norm);
                let dist_hub = (hub[0] - px[0]).hypot(hub[1] - px[1]);
                if dist_hub <= PROXIMITY_HOVER_RADIUS_PX * 0.8 {
                    return WipeHitTarget::RadialCenter;
                }
                for (i, &angle) in self.state.ray_angles_rad.iter().enumerate() {
                    if let Some((a, b)) = clip_ray_to_rect(hub, angle, stage_rect)
                        && point_to_segment_distance(px, a, b) <= PROXIMITY_HOVER_RADIUS_PX
                    {
                        return WipeHitTarget::RadialRay(i);
                    }
                }
                WipeHitTarget::None
            }
            WipeGeometryMode::ActivePair => {
                if !matches!(self.state.active_pair_sub_mode, ActivePairSubMode::SplitLine) {
                    return WipeHitTarget::None;
                }
                let (anchor, _normal, dir) = linear_split_anchor_and_normal(
                    stage_rect,
                    self.state.theta_rad,
                    self.state.active_split,
                );
                let dist_anchor = (anchor[0] - px[0]).hypot(anchor[1] - px[1]);
                let ring_min = ROTATION_RING_RADIUS_PX - ROTATION_RING_HIT_BAND_PX * 0.5;
                let ring_max = ROTATION_RING_RADIUS_PX + ROTATION_RING_HIT_BAND_PX * 0.5;
                if (ring_min..=ring_max).contains(&dist_anchor) {
                    return WipeHitTarget::RotationRing;
                }
                if let Some((a, b)) = clip_line_to_rect(anchor, dir, stage_rect)
                    && point_to_segment_distance(px, a, b) <= PROXIMITY_HOVER_RADIUS_PX
                {
                    return WipeHitTarget::SplitLine(0);
                }
                WipeHitTarget::None
            }
        }
    }

    pub fn on_pointer_down(&mut self, stage_rect: Rect, pointer: Vec2) -> WipeOverlayStep {
        let hit = self.hit_test(stage_rect, pointer);
        if matches!(hit, WipeHitTarget::None) {
            return WipeOverlayStep::idle();
        }
        self.dragging = hit;
        self.hovered = hit;
        if matches!(hit, WipeHitTarget::RotationRing) {
            let t = match self.state.mode {
                WipeGeometryMode::ParallelStripes => {
                    self.state.splits.first().copied().unwrap_or(0.5)
                }
                WipeGeometryMode::ActivePair => self.state.active_split,
                WipeGeometryMode::RadialPie => 0.5,
            };
            let (anchor, _normal, _dir) =
                linear_split_anchor_and_normal(stage_rect, self.state.theta_rad, t);
            self.drag_start_angle_rad = (pointer.y - anchor[1]).atan2(pointer.x - anchor[0]);
            self.drag_base_theta_rad = self.state.theta_rad;
        }
        self.trigger_hint(active_layer_for_hit(hit), None);
        WipeOverlayStep {
            changed: true,
            dirty: DirtyFlags::PAINT,
            hit,
            needs_tick: true,
        }
    }

    pub fn on_pointer_move(&mut self, stage_rect: Rect, pointer: Vec2) -> WipeOverlayStep {
        if !is_valid_rect(stage_rect) {
            return WipeOverlayStep::idle();
        }
        match self.dragging {
            WipeHitTarget::None => {
                let next_hover = self.hit_test(stage_rect, pointer);
                let changed = next_hover != self.hovered;
                self.hovered = next_hover;
                let needs_tick = !matches!(self.hovered, WipeHitTarget::None)
                    || self.chrome_opacity > 1.0e-3
                    || self.transient_hint.is_some();
                WipeOverlayStep {
                    changed,
                    dirty: if changed {
                        DirtyFlags::PAINT
                    } else {
                        DirtyFlags::from_bits_truncate(0)
                    },
                    hit: self.hovered,
                    needs_tick,
                }
            }
            WipeHitTarget::SplitLine(idx) => {
                let t = project_pointer_to_linear_t(stage_rect, self.state.theta_rad, pointer);
                let changed = match self.state.mode {
                    WipeGeometryMode::ParallelStripes => self.state.set_split_with_push(idx, t),
                    WipeGeometryMode::ActivePair => self.state.set_active_split(t),
                    WipeGeometryMode::RadialPie => false,
                };
                if changed {
                    self.trigger_hint(Some(idx), None);
                }
                WipeOverlayStep {
                    changed,
                    dirty: if changed {
                        DirtyFlags::PAINT
                    } else {
                        DirtyFlags::from_bits_truncate(0)
                    },
                    hit: self.dragging,
                    needs_tick: true,
                }
            }
            WipeHitTarget::RadialCenter => {
                let norm = [
                    (pointer.x - stage_rect.origin.x) / stage_rect.size.x,
                    (pointer.y - stage_rect.origin.y) / stage_rect.size.y,
                ];
                let changed = self.state.set_radial_center(norm);
                if changed {
                    self.trigger_hint(None, None);
                }
                WipeOverlayStep {
                    changed,
                    dirty: if changed {
                        DirtyFlags::PAINT
                    } else {
                        DirtyFlags::from_bits_truncate(0)
                    },
                    hit: self.dragging,
                    needs_tick: true,
                }
            }
            WipeHitTarget::RadialRay(idx) => {
                let hub = radial_center_px(stage_rect, self.state.center_norm);
                let angle = (pointer.y - hub[1]).atan2(pointer.x - hub[0]);
                let changed = self.state.set_ray_angle_with_push(idx, angle);
                if changed {
                    self.trigger_hint(Some(idx), None);
                }
                WipeOverlayStep {
                    changed,
                    dirty: if changed {
                        DirtyFlags::PAINT
                    } else {
                        DirtyFlags::from_bits_truncate(0)
                    },
                    hit: self.dragging,
                    needs_tick: true,
                }
            }
            WipeHitTarget::RotationRing => {
                let t = match self.state.mode {
                    WipeGeometryMode::ParallelStripes => {
                        self.state.splits.first().copied().unwrap_or(0.5)
                    }
                    WipeGeometryMode::ActivePair => self.state.active_split,
                    WipeGeometryMode::RadialPie => 0.5,
                };
                let (anchor, _normal, _dir) =
                    linear_split_anchor_and_normal(stage_rect, self.drag_base_theta_rad, t);
                let cur_angle = (pointer.y - anchor[1]).atan2(pointer.x - anchor[0]);
                let delta = cur_angle - self.drag_start_angle_rad;
                let changed = self.state.set_theta_rad(self.drag_base_theta_rad + delta);
                if changed {
                    self.trigger_hint(None, None);
                }
                WipeOverlayStep {
                    changed,
                    dirty: if changed {
                        DirtyFlags::PAINT
                    } else {
                        DirtyFlags::from_bits_truncate(0)
                    },
                    hit: self.dragging,
                    needs_tick: true,
                }
            }
        }
    }

    pub fn on_pointer_up(&mut self) -> WipeOverlayStep {
        if matches!(self.dragging, WipeHitTarget::None) {
            return WipeOverlayStep::idle();
        }
        let hit = self.dragging;
        self.dragging = WipeHitTarget::None;
        WipeOverlayStep {
            changed: true,
            dirty: DirtyFlags::PAINT,
            hit,
            needs_tick: true,
        }
    }

    pub fn on_pointer_leave(&mut self) -> WipeOverlayStep {
        if matches!(self.hovered, WipeHitTarget::None)
            && matches!(self.dragging, WipeHitTarget::None)
        {
            return WipeOverlayStep::idle();
        }
        self.hovered = WipeHitTarget::None;
        if matches!(self.dragging, WipeHitTarget::None) {
            return WipeOverlayStep {
                changed: true,
                dirty: DirtyFlags::PAINT,
                hit: WipeHitTarget::None,
                needs_tick: self.chrome_opacity > 1.0e-3 || self.transient_hint.is_some(),
            };
        }
        WipeOverlayStep::idle()
    }

    pub fn on_double_click(&mut self) -> WipeOverlayStep {
        self.state.reset_geometry();
        self.trigger_hint(None, None);
        WipeOverlayStep {
            changed: true,
            dirty: DirtyFlags::PAINT,
            hit: WipeHitTarget::None,
            needs_tick: true,
        }
    }

    pub fn tick(&mut self, dt_secs: f32) -> WipeOverlayStep {
        let dt = if dt_secs.is_finite() && dt_secs > 0.0 {
            dt_secs
        } else {
            0.0
        };
        if dt <= 0.0 {
            return WipeOverlayStep::idle();
        }

        let mut changed = false;
        let target_chrome = if self.is_hovered() || self.is_dragging() {
            1.0_f32
        } else {
            0.0_f32
        };
        let rate = if target_chrome > self.chrome_opacity {
            DEFAULT_CHROME_FADE_IN_RATE
        } else {
            DEFAULT_CHROME_FADE_OUT_RATE
        };
        let alpha = 1.0 - (-rate * dt).exp();
        let next_chrome = self.chrome_opacity + (target_chrome - self.chrome_opacity) * alpha;
        let snapped_chrome = if (next_chrome - target_chrome).abs() <= 1.0e-3 {
            target_chrome
        } else {
            next_chrome
        };
        if (snapped_chrome - self.chrome_opacity).abs() > 1.0e-5 {
            self.chrome_opacity = snapped_chrome;
            changed = true;
        }

        if let Some(hint) = &mut self.transient_hint {
            hint.remaining_secs -= dt;
            if hint.remaining_secs <= 0.0 {
                self.transient_hint = None;
                changed = true;
            } else {
                let fade = (hint.remaining_secs / 0.35).clamp(0.0, 1.0);
                if (hint.opacity - fade).abs() > 1.0e-4 {
                    hint.opacity = fade;
                    changed = true;
                }
            }
        }

        let mut blink_active = false;
        if matches!(self.state.mode, WipeGeometryMode::ActivePair)
            && let ActivePairSubMode::Blink {
                interval_secs,
                elapsed_secs,
                show_target,
            } = &mut self.state.active_pair_sub_mode
        {
            blink_active = true;
            let interval = interval_secs.max(0.05);
            *elapsed_secs += dt;
            if *elapsed_secs >= interval {
                *elapsed_secs %= interval;
                *show_target = !*show_target;
                changed = true;
            }
        }

        let needs_tick = (self.chrome_opacity - target_chrome).abs() > 1.0e-3
            || self.transient_hint.is_some()
            || blink_active;

        WipeOverlayStep {
            changed,
            dirty: if changed {
                DirtyFlags::PAINT
            } else {
                DirtyFlags::from_bits_truncate(0)
            },
            hit: self.hovered,
            needs_tick,
        }
    }

    #[must_use]
    pub fn export_spatial_clips(&self, rect: [f32; 4]) -> Vec<SpatialClipParams> {
        self.state.export_spatial_clips(rect)
    }

    fn trigger_hint(&mut self, active_layer: Option<usize>, secondary_layer: Option<usize>) {
        self.transient_hint = Some(TransientLayerHint {
            mode: self.state.mode,
            active_layer,
            secondary_layer,
            angle_deg: self.state.theta_rad.to_degrees(),
            opacity: 1.0,
            remaining_secs: DEFAULT_HINT_DURATION_SECS,
        });
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MultiLayerWipeOverlaySpec {
    pub stage_rect: Rect,
    pub state: MultiLayerWipeState,
    pub chrome_opacity: f32,
    pub hovered: WipeHitTarget,
    pub dragging: WipeHitTarget,
    pub z: u16,
}

#[must_use]
pub fn paint_multi_layer_wipe_overlay(
    node: u64,
    controller: &MultiLayerWipeController,
    stage_rect: Rect,
) -> WidgetOutput {
    let spec = MultiLayerWipeOverlaySpec {
        stage_rect,
        state: controller.state.clone(),
        chrome_opacity: controller.chrome_opacity,
        hovered: controller.hovered,
        dragging: controller.dragging,
        z: controller.z,
    };
    paint_multi_layer_wipe_overlay_spec(node, &spec)
}

#[must_use]
pub fn paint_multi_layer_wipe_overlay_spec(
    node: u64,
    spec: &MultiLayerWipeOverlaySpec,
) -> WidgetOutput {
    let mut out = WidgetOutput::default();
    if !is_valid_rect(spec.stage_rect) || spec.state.layer_count < 2 {
        return out;
    }

    let chrome_alpha = spec.chrome_opacity.clamp(0.0, 1.0);
    let z_shadow = spec.z;
    let z_line = spec.z.saturating_add(1);
    let z_chrome = spec.z.saturating_add(2);

    match spec.state.mode {
        WipeGeometryMode::ParallelStripes => {
            for (i, &t) in spec.state.splits.iter().enumerate() {
                let (anchor, _normal, dir) =
                    linear_split_anchor_and_normal(spec.stage_rect, spec.state.theta_rad, t);
                if let Some((a, b)) = clip_line_to_rect(anchor, dir, spec.stage_rect) {
                    emit_hairline(
                        a,
                        b,
                        z_shadow,
                        z_line,
                        &mut out.primitives,
                        &mut out.payloads,
                    );
                }
                if chrome_alpha > 1.0e-3 {
                    if i == 0 {
                        arc_stroke(
                            anchor,
                            ROTATION_RING_RADIUS_PX,
                            0.0,
                            TAU,
                            1.0,
                            Token::TEXT_PRIMARY,
                            chrome_alpha * 0.55,
                            z_chrome,
                            &mut out.primitives,
                            &mut out.payloads,
                        );
                    }
                    emit_handle_dot(
                        anchor,
                        HANDLE_RADIUS_PX,
                        chrome_alpha,
                        z_chrome,
                        &mut out.primitives,
                    );
                }
            }
            out.hit = Some(
                HitRegion::new(
                    node,
                    UI_LAYER,
                    u32::from(z_chrome),
                    spec.stage_rect,
                )
                .with_cursor(cursor_for_hit(spec.dragging, spec.hovered)),
            );
        }
        WipeGeometryMode::RadialPie => {
            let hub = radial_center_px(spec.stage_rect, spec.state.center_norm);
            for &angle in &spec.state.ray_angles_rad {
                if let Some((a, b)) = clip_ray_to_rect(hub, angle, spec.stage_rect) {
                    emit_hairline(
                        a,
                        b,
                        z_shadow,
                        z_line,
                        &mut out.primitives,
                        &mut out.payloads,
                    );
                }
            }
            if chrome_alpha > 1.0e-3 {
                arc_stroke(
                    hub,
                    ROTATION_RING_RADIUS_PX * 0.55,
                    0.0,
                    TAU,
                    1.0,
                    Token::TEXT_PRIMARY,
                    chrome_alpha * 0.55,
                    z_chrome,
                    &mut out.primitives,
                    &mut out.payloads,
                );
                emit_handle_dot(
                    hub,
                    HUB_HANDLE_RADIUS_PX,
                    chrome_alpha,
                    z_chrome,
                    &mut out.primitives,
                );
            }
            out.hit = Some(
                HitRegion::new(
                    node,
                    UI_LAYER,
                    u32::from(z_chrome),
                    spec.stage_rect,
                )
                .with_cursor(cursor_for_hit(spec.dragging, spec.hovered)),
            );
        }
        WipeGeometryMode::ActivePair => {
            if matches!(spec.state.active_pair_sub_mode, ActivePairSubMode::SplitLine) {
                let (anchor, _normal, dir) = linear_split_anchor_and_normal(
                    spec.stage_rect,
                    spec.state.theta_rad,
                    spec.state.active_split,
                );
                if let Some((a, b)) = clip_line_to_rect(anchor, dir, spec.stage_rect) {
                    emit_hairline(
                        a,
                        b,
                        z_shadow,
                        z_line,
                        &mut out.primitives,
                        &mut out.payloads,
                    );
                }
                if chrome_alpha > 1.0e-3 {
                    arc_stroke(
                        anchor,
                        ROTATION_RING_RADIUS_PX,
                        0.0,
                        TAU,
                        1.0,
                        Token::TEXT_PRIMARY,
                        chrome_alpha * 0.55,
                        z_chrome,
                        &mut out.primitives,
                        &mut out.payloads,
                    );
                    emit_handle_dot(
                        anchor,
                        HANDLE_RADIUS_PX,
                        chrome_alpha,
                        z_chrome,
                        &mut out.primitives,
                    );
                }
                out.hit = Some(
                    HitRegion::new(
                        node,
                        UI_LAYER,
                        u32::from(z_chrome),
                        spec.stage_rect,
                    )
                    .with_cursor(cursor_for_hit(spec.dragging, spec.hovered)),
                );
            }
        }
    }

    let mode_label = match spec.state.mode {
        WipeGeometryMode::ParallelStripes => "Multi-layer parallel stripe wipe overlay",
        WipeGeometryMode::RadialPie => "Multi-layer radial pie wipe overlay",
        WipeGeometryMode::ActivePair => match spec.state.active_pair_sub_mode {
            ActivePairSubMode::SplitLine => "Active-pair split line wipe overlay",
            ActivePairSubMode::OnionSkin { .. } => "Active-pair onion skin overlay",
            ActivePairSubMode::Blink { .. } => "Active-pair blink overlay",
        },
    };
    out.a11y = Some(A11yNode::new(Role::Group, mode_label, spec.stage_rect));

    out
}

#[must_use]
pub fn snap_angle_rad(angle_rad: f32, threshold_rad: f32) -> f32 {
    let wrapped = wrap_angle_tau(sanitize_finite(angle_rad));
    let threshold = if threshold_rad.is_finite() && threshold_rad > 0.0 {
        threshold_rad
    } else {
        return wrapped;
    };
    for &snap in &SNAP_ANGLES_RAD {
        if angle_diff_abs(wrapped, snap) <= threshold {
            return snap;
        }
    }
    wrapped
}

#[must_use]
pub fn linear_split_anchor_and_normal(
    rect: Rect,
    theta_rad: f32,
    t: f32,
) -> ([f32; 2], [f32; 2], [f32; 2]) {
    let (sin_t, cos_t) = sanitize_finite(theta_rad).sin_cos();
    let nx = cos_t;
    let ny = sin_t;
    let span = (nx.abs() * rect.size.x + ny.abs() * rect.size.y).max(1.0e-4);
    let cx = rect.origin.x + rect.size.x * 0.5;
    let cy = rect.origin.y + rect.size.y * 0.5;
    let offset = (sanitize_finite(t) - 0.5) * span;
    let anchor = [cx + nx * offset, cy + ny * offset];
    let dir = [-ny, nx];
    (anchor, [nx, ny], dir)
}

#[must_use]
pub fn project_pointer_to_linear_t(rect: Rect, theta_rad: f32, pointer: Vec2) -> f32 {
    let (sin_t, cos_t) = sanitize_finite(theta_rad).sin_cos();
    let span = (cos_t.abs() * rect.size.x + sin_t.abs() * rect.size.y).max(1.0e-4);
    let cx = rect.origin.x + rect.size.x * 0.5;
    let cy = rect.origin.y + rect.size.y * 0.5;
    let proj = (pointer.x - cx) * cos_t + (pointer.y - cy) * sin_t;
    proj / span + 0.5
}

#[must_use]
pub fn clip_line_to_rect(
    origin: [f32; 2],
    dir: [f32; 2],
    rect: Rect,
) -> Option<([f32; 2], [f32; 2])> {
    let min_x = rect.origin.x;
    let min_y = rect.origin.y;
    let max_x = rect.origin.x + rect.size.x;
    let max_y = rect.origin.y + rect.size.y;

    let mut t0 = f32::NEG_INFINITY;
    let mut t1 = f32::INFINITY;

    if !clip_axis(origin[0], dir[0], min_x, max_x, &mut t0, &mut t1) {
        return None;
    }
    if !clip_axis(origin[1], dir[1], min_y, max_y, &mut t0, &mut t1) {
        return None;
    }
    if !t0.is_finite() || !t1.is_finite() || t0 > t1 {
        return None;
    }
    Some((
        [origin[0] + dir[0] * t0, origin[1] + dir[1] * t0],
        [origin[0] + dir[0] * t1, origin[1] + dir[1] * t1],
    ))
}

#[must_use]
pub fn clip_ray_to_rect(
    origin: [f32; 2],
    angle_rad: f32,
    rect: Rect,
) -> Option<([f32; 2], [f32; 2])> {
    let (sin_a, cos_a) = sanitize_finite(angle_rad).sin_cos();
    let min_x = rect.origin.x;
    let min_y = rect.origin.y;
    let max_x = rect.origin.x + rect.size.x;
    let max_y = rect.origin.y + rect.size.y;

    let mut t0 = 0.0_f32;
    let mut t1 = f32::INFINITY;

    if !clip_axis(origin[0], cos_a, min_x, max_x, &mut t0, &mut t1) {
        return None;
    }
    if !clip_axis(origin[1], sin_a, min_y, max_y, &mut t0, &mut t1) {
        return None;
    }
    if !t0.is_finite() || !t1.is_finite() || t0 > t1 {
        return None;
    }
    Some((
        [origin[0] + cos_a * t0, origin[1] + sin_a * t0],
        [origin[0] + cos_a * t1, origin[1] + sin_a * t1],
    ))
}

#[must_use]
pub fn point_to_segment_distance(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let vx = b[0] - a[0];
    let vy = b[1] - a[1];
    let len_sq = vx * vx + vy * vy;
    if len_sq <= 1.0e-8 {
        return (p[0] - a[0]).hypot(p[1] - a[1]);
    }
    let t = (((p[0] - a[0]) * vx + (p[1] - a[1]) * vy) / len_sq).clamp(0.0, 1.0);
    let proj_x = a[0] + vx * t;
    let proj_y = a[1] + vy * t;
    (p[0] - proj_x).hypot(p[1] - proj_y)
}

fn clip_axis(
    origin: f32,
    dir: f32,
    min_bound: f32,
    max_bound: f32,
    t0: &mut f32,
    t1: &mut f32,
) -> bool {
    if dir.abs() <= 1.0e-8 {
        return origin >= min_bound && origin <= max_bound;
    }
    let inv = 1.0 / dir;
    let mut a = (min_bound - origin) * inv;
    let mut b = (max_bound - origin) * inv;
    if a > b {
        core::mem::swap(&mut a, &mut b);
    }
    *t0 = t0.max(a);
    *t1 = t1.min(b);
    *t0 <= *t1
}

fn even_splits(layer_count: usize) -> Vec<f32> {
    if layer_count <= 1 {
        return Vec::new();
    }
    (1..layer_count)
        .map(|i| i as f32 / layer_count as f32)
        .collect()
}

fn even_ray_angles(layer_count: usize) -> Vec<f32> {
    if layer_count < 2 {
        return Vec::new();
    }
    (0..layer_count)
        .map(|i| TAU * i as f32 / layer_count as f32)
        .collect()
}

fn empty_clip(rect: [f32; 4]) -> SpatialClipParams {
    SpatialClipParams::linear_band(rect, 0.0, Some(0.0), Some(0.0))
}

fn radial_center_px(rect: Rect, center_norm: [f32; 2]) -> [f32; 2] {
    [
        rect.origin.x + center_norm[0].clamp(0.0, 1.0) * rect.size.x,
        rect.origin.y + center_norm[1].clamp(0.0, 1.0) * rect.size.y,
    ]
}

fn emit_hairline(
    start: [f32; 2],
    end: [f32; 2],
    z_shadow: u16,
    z_line: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    emit_curve_rgba(
        start,
        end,
        HAIRLINE_SHADOW_THICKNESS_PX,
        HAIRLINE_DARK_SHADOW_RGBA,
        1.0,
        z_shadow,
        primitives,
        payloads,
    );
    emit_curve_rgba(
        start,
        end,
        HAIRLINE_THICKNESS_PX,
        HAIRLINE_LIGHT_RGBA,
        1.0,
        z_line,
        primitives,
        payloads,
    );
}

#[expect(
    clippy::too_many_arguments,
    reason = "rgba hairline helper mirrors primitive::curve_stroke"
)]
fn emit_curve_rgba(
    start: [f32; 2],
    end: [f32; 2],
    thickness: f32,
    rgba: [u8; 4],
    opacity: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let pad = (thickness * 0.5 + 1.5).ceil();
    let origin_x = start[0].min(end[0]) - pad;
    let origin_y = start[1].min(end[1]) - pad;
    let w = (start[0] - end[0]).abs() + pad * 2.0;
    let h = (start[1] - end[1]).abs() + pad * 2.0;
    let payload_idx = payloads.len() as u32;
    payloads.push(GpuPayload::curve(
        [start[0] - origin_x, start[1] - origin_y],
        [
            (start[0] + end[0]) * 0.5 - origin_x,
            (start[1] + end[1]) * 0.5 - origin_y,
        ],
        [end[0] - origin_x, end[1] - origin_y],
        thickness,
    ));
    let mut prim = instance(
        Rect::new(origin_x, origin_y, w, h),
        [0.0; 4],
        Token::NONE,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Curve,
        SubElement::Content,
        z,
    );
    prim.fill_token_or_uv = pack_rgba8(rgba);
    prim.prim_type_and_flags |= u32::from(PrimFlags::DIRECT_RGBA_FILL.bits()) << 16;
    prim.extra_payload_idx = payload_idx;
    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, opacity.clamp(0.0, 1.0));
    primitives.push(prim);
}

fn emit_handle_dot(
    center: [f32; 2],
    radius: f32,
    opacity: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
) {
    let shadow_r = radius + 1.0;
    let shadow_rect = Rect::new(
        center[0] - shadow_r,
        center[1] - shadow_r,
        shadow_r * 2.0,
        shadow_r * 2.0,
    );
    let mut shadow = instance(
        shadow_rect,
        [shadow_r; 4],
        Token::NONE,
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Content,
        z,
    );
    shadow.fill_token_or_uv = pack_rgba8(HANDLE_SHADOW_RGBA);
    shadow.prim_type_and_flags |= u32::from(PrimFlags::DIRECT_RGBA_FILL.bits()) << 16;
    shadow.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, opacity.clamp(0.0, 1.0));
    primitives.push(shadow);

    let fill_rect = Rect::new(
        center[0] - radius,
        center[1] - radius,
        radius * 2.0,
        radius * 2.0,
    );
    let mut fill = instance(
        fill_rect,
        [radius; 4],
        Token::NONE,
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Content,
        z.saturating_add(1),
    );
    fill.fill_token_or_uv = pack_rgba8(HANDLE_FILL_RGBA);
    fill.prim_type_and_flags |= u32::from(PrimFlags::DIRECT_RGBA_FILL.bits()) << 16;
    fill.z_and_opacity =
        GpuPrimitiveInstance::pack_z_opacity(z.saturating_add(1), opacity.clamp(0.0, 1.0));
    primitives.push(fill);
}

const fn cursor_for_hit(dragging: WipeHitTarget, hovered: WipeHitTarget) -> CursorKind {
    let active = if !matches!(dragging, WipeHitTarget::None) {
        dragging
    } else {
        hovered
    };
    match active {
        WipeHitTarget::None => CursorKind::Default,
        WipeHitTarget::SplitLine(_) => splitter_cursor(ScrollAxis::Horizontal),
        WipeHitTarget::RadialCenter => CursorKind::Move,
        WipeHitTarget::RadialRay(_) | WipeHitTarget::RotationRing => {
            if !matches!(dragging, WipeHitTarget::None) {
                CursorKind::Grabbing
            } else {
                CursorKind::Grab
            }
        }
    }
}

const fn active_layer_for_hit(hit: WipeHitTarget) -> Option<usize> {
    match hit {
        WipeHitTarget::SplitLine(i) | WipeHitTarget::RadialRay(i) => Some(i),
        WipeHitTarget::None | WipeHitTarget::RadialCenter | WipeHitTarget::RotationRing => None,
    }
}

fn angle_diff_abs(a: f32, b: f32) -> f32 {
    shortest_signed_angle_rad(a, b).abs()
}

fn shortest_signed_angle_rad(from: f32, to: f32) -> f32 {
    let mut delta = wrap_angle_tau(to - from);
    if delta > PI {
        delta -= TAU;
    }
    delta
}

fn sanitize_finite(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

fn is_valid_rect(rect: Rect) -> bool {
    rect.origin.x.is_finite()
        && rect.origin.y.is_finite()
        && rect.size.x.is_finite()
        && rect.size.y.is_finite()
        && rect.size.x > 0.0
        && rect.size.y > 0.0
}

#[cfg(test)]
mod tests {
    use unbound_gpu::spatial_clip::{SpatialClipMode, evaluate_spatial_clip_coverage};

    use super::{
        ActivePairSubMode, MultiLayerWipeController, MultiLayerWipeState, WipeGeometryMode,
        WipeHitTarget, clip_line_to_rect, clip_ray_to_rect, linear_split_anchor_and_normal,
        paint_multi_layer_wipe_overlay, project_pointer_to_linear_t, snap_angle_rad,
    };
    use core::f32::consts::{PI, TAU};
    use unbound_gpu::data::PrimType;
    use unbound_math::{Rect, Vec2};
    use unbound_world::DirtyFlags;

    #[test]
    fn parallel_stripes_cover_2_to_8_layers_with_push_clamp() {
        let rect = [0.0, 0.0, 400.0, 300.0];
        for n in 2..=8 {
            let mut state = MultiLayerWipeState::new(n);
            assert_eq!(state.splits.len(), n - 1);
            let clips = state.export_spatial_clips(rect);
            assert_eq!(clips.len(), n);
            for clip in &clips {
                assert_eq!(clip.mode, SpatialClipMode::LinearBand);
            }
            for win in state.splits.windows(2) {
                assert!(win[1] - win[0] >= state.effective_min_gap() - 1.0e-5);
            }
            state.set_split_with_push(0, 0.99);
            for win in state.splits.windows(2) {
                assert!(win[1] - win[0] >= state.effective_min_gap() - 1.0e-5);
            }
            assert!(state.splits[n - 2] <= 1.0 - state.effective_min_gap() + 1.0e-5);

            state.set_split_with_push(n - 2, 0.01);
            for win in state.splits.windows(2) {
                assert!(win[1] - win[0] >= state.effective_min_gap() - 1.0e-5);
            }
            assert!(state.splits[0] >= state.effective_min_gap() - 1.0e-5);
        }
    }

    #[test]
    fn parallel_stripes_angle_snap_and_gpu_partition() {
        let rect = [0.0, 0.0, 200.0, 200.0];
        let mut state = MultiLayerWipeState::new(4);
        state.set_theta_rad((43.0_f32).to_radians());
        assert!((state.theta_rad - PI * 0.25).abs() < 1.0e-5);
        assert!((snap_angle_rad((88.5_f32).to_radians(), (4.0_f32).to_radians()) - PI * 0.5).abs() < 1.0e-5);

        let clips = state.export_spatial_clips(rect);
        let gpu_clips: Vec<_> = clips.iter().map(|c| c.to_gpu_params()).collect();
        for y in [25.0_f32, 100.0, 175.0] {
            for x in [25.0_f32, 100.0, 175.0] {
                let sum: f32 = gpu_clips
                    .iter()
                    .map(|p| evaluate_spatial_clip_coverage([x, y], 1.0, p))
                    .sum();
                assert!((sum - 1.0).abs() < 1.0e-5);
            }
        }
    }

    #[test]
    fn radial_pie_covers_2_to_8_layers_with_angular_push_clamp() {
        let rect = [0.0, 0.0, 320.0, 240.0];
        for n in 2..=8 {
            let mut state = MultiLayerWipeState::new(n);
            state.set_mode(WipeGeometryMode::RadialPie);
            assert_eq!(state.ray_angles_rad.len(), n);
            let clips = state.export_spatial_clips(rect);
            assert_eq!(clips.len(), n);
            for clip in &clips {
                assert_eq!(clip.mode, SpatialClipMode::RadialWedge);
            }

            let target = state.ray_angles_rad[0] + TAU * 0.48;
            state.set_ray_angle_with_push(0, target);
            let min_gap = state.effective_min_angle_gap_rad();
            let mut sorted = state.ray_angles_rad.clone();
            sorted.sort_by(f32::total_cmp);
            for i in 0..n {
                let a = sorted[i];
                let b = sorted[(i + 1) % n];
                let gap = (b - a).rem_euclid(TAU);
                assert!(gap >= min_gap - 1.0e-4, "n={n} i={i} gap={gap} min={min_gap}");
            }
        }
    }

    #[test]
    fn active_pair_split_onion_skin_and_blink_modes() {
        let rect = [0.0, 0.0, 256.0, 256.0];
        let mut ctrl = MultiLayerWipeController::new(5);
        ctrl.set_mode(WipeGeometryMode::ActivePair);
        assert_eq!(ctrl.state().base_layer, 0);
        assert_eq!(ctrl.state().target_layer, 1);

        let split_clips = ctrl.export_spatial_clips(rect);
        assert_eq!(split_clips.len(), 5);
        assert_eq!(ctrl.state().layer_opacity(0), 1.0);
        assert_eq!(ctrl.state().layer_opacity(1), 1.0);
        assert_eq!(ctrl.state().layer_opacity(2), 0.0);

        ctrl.cycle_target_layer();
        assert_eq!(ctrl.state().target_layer, 2);

        ctrl.set_active_pair_sub_mode(ActivePairSubMode::onion_skin(0.35));
        assert!((ctrl.state().layer_opacity(0) - 1.0).abs() < 1.0e-6);
        assert!((ctrl.state().layer_opacity(2) - 0.35).abs() < 1.0e-6);
        assert!((ctrl.state().layer_opacity(1) - 0.0).abs() < 1.0e-6);

        ctrl.set_active_pair_sub_mode(ActivePairSubMode::blink(0.5));
        assert_eq!(ctrl.state().layer_opacity(0), 1.0);
        assert_eq!(ctrl.state().layer_opacity(2), 0.0);
        let step = ctrl.tick(0.55);
        assert!(step.changed);
        assert_eq!(step.dirty, DirtyFlags::PAINT);
        assert_eq!(ctrl.state().layer_opacity(0), 0.0);
        assert_eq!(ctrl.state().layer_opacity(2), 1.0);
        ctrl.toggle_blink();
        assert_eq!(ctrl.state().layer_opacity(0), 1.0);
    }

    #[test]
    fn resting_state_emits_only_hairlines_and_hover_fades_in_arc_ring() {
        let stage = Rect::new(0.0, 0.0, 400.0, 300.0);
        let mut ctrl = MultiLayerWipeController::new(3);
        assert!(ctrl.is_resting());
        let resting_out = paint_multi_layer_wipe_overlay(1, &ctrl, stage);
        assert_eq!(resting_out.primitives.len(), 4);
        assert!(
            resting_out
                .primitives
                .iter()
                .all(|p| p.prim_type() == PrimType::Curve)
        );

        let (anchor, _normal, _dir) = linear_split_anchor_and_normal(stage, 0.0, ctrl.state().splits[0]);
        let hover_step = ctrl.on_pointer_move(stage, Vec2::new(anchor[0], anchor[1]));
        assert!(!hover_step.dirty.contains(DirtyFlags::LAYOUT));
        assert_eq!(hover_step.hit, WipeHitTarget::SplitLine(0));
        let tick_step = ctrl.tick(0.2);
        assert_eq!(tick_step.dirty, DirtyFlags::PAINT);
        assert!(ctrl.chrome_opacity() > 0.5);

        let hovered_out = paint_multi_layer_wipe_overlay(1, &ctrl, stage);
        assert!(
            hovered_out
                .primitives
                .iter()
                .any(|p| p.prim_type() == PrimType::Arc)
        );
        assert!(hovered_out.primitives.len() > resting_out.primitives.len());

        ctrl.on_pointer_leave();
        for _ in 0..20 {
            let s = ctrl.tick(0.1);
            assert!(!s.dirty.contains(DirtyFlags::LAYOUT));
        }
        assert!(ctrl.chrome_opacity() <= 1.0e-3);
        assert!(ctrl.is_resting());
    }

    #[test]
    fn controller_interactions_are_strictly_paint_only_zero_reflow() {
        let stage = Rect::new(10.0, 20.0, 300.0, 200.0);
        let mut ctrl = MultiLayerWipeController::new(4);
        let (anchor, _n, _d) = linear_split_anchor_and_normal(stage, 0.0, ctrl.state().splits[0]);
        let steps = [
            ctrl.on_pointer_move(stage, Vec2::new(anchor[0], anchor[1])),
            ctrl.on_pointer_down(stage, Vec2::new(anchor[0], anchor[1])),
            ctrl.on_pointer_move(stage, Vec2::new(anchor[0] + 40.0, anchor[1])),
            ctrl.on_pointer_up(),
            ctrl.on_double_click(),
            ctrl.on_pointer_leave(),
            ctrl.set_mode(WipeGeometryMode::RadialPie),
            ctrl.set_mode(WipeGeometryMode::ActivePair),
            ctrl.cycle_target_layer(),
            ctrl.tick(0.016),
        ];
        for step in steps {
            assert!(!step.dirty.contains(DirtyFlags::LAYOUT));
            assert!(!step.dirty.contains(DirtyFlags::CHILD));
        }
    }

    #[test]
    fn clip_helpers_and_projection_round_trip() {
        let stage = Rect::new(0.0, 0.0, 400.0, 300.0);
        let (anchor, _n, dir) = linear_split_anchor_and_normal(stage, (35.0_f32).to_radians(), 0.4);
        let clipped = clip_line_to_rect(anchor, dir, stage);
        assert!(clipped.is_some());
        let ray = clip_ray_to_rect([200.0, 150.0], (135.0_f32).to_radians(), stage);
        assert!(ray.is_some());
        let projected = project_pointer_to_linear_t(
            stage,
            (35.0_f32).to_radians(),
            Vec2::new(anchor[0], anchor[1]),
        );
        assert!((projected - 0.4).abs() < 1.0e-5);
    }
}
