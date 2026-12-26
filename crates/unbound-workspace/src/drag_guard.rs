use serde::{Deserialize, Serialize};

use crate::drag::{
    ActiveDragKind, DEFAULT_DOUBLE_CLICK_GUARD_MS, DEFAULT_HOLD_GATE_CHAIN_WINDOW_MS,
    DragSessionArbitrator, DropEffect, DropResponse, DropSafetyClass, resolve_effective_safety,
};

pub const DEFAULT_GUARD_DRAG_START_DP: f64 = 8.0;

pub const DEFAULT_GUARD_REORDER_DRAG_START_DP: f64 = 6.0;

pub const DEFAULT_GUARD_DOUBLE_CLICK_EARLY_UNLOCK_DP: f64 = 18.0;

pub const DEFAULT_GUARD_INTENT_MS: u64 = 280;

pub const DEFAULT_GUARD_REORDER_INTENT_MS: u64 = 120;

pub const DEFAULT_GUARD_INTENT_DISTANCE_DP: f64 = 16.0;

pub const DEFAULT_GUARD_ORIGIN_CANCEL_RADIUS_DP: f64 = 14.0;

pub const DEFAULT_GUARD_DESTRUCTIVE_HOLD_MS: u64 = 500;

pub const DEFAULT_GUARD_DESTRUCTIVE_CHAIN_HOLD_MS: u64 = 200;

pub const DEFAULT_GUARD_MUTATING_DWELL_MS: u64 = 220;

pub const DEFAULT_GUARD_MUTATING_CHAIN_DWELL_MS: u64 = 140;

pub const DEFAULT_GUARD_REVERSIBLE_DWELL_MS: u64 = 60;

pub const DEFAULT_GUARD_REVERSIBLE_CHAIN_DWELL_MS: u64 = 40;

pub const DEFAULT_GUARD_EXTERNAL_MUTATING_DWELL_MS: u64 = 80;

pub const DEFAULT_GUARD_EXTERNAL_REVERSIBLE_DWELL_MS: u64 = 40;

pub const DEFAULT_GUARD_CHAIN_WINDOW_MS: u64 = DEFAULT_HOLD_GATE_CHAIN_WINDOW_MS;

pub const MIN_GUARD_DRAG_START_DP: f64 = 5.0;

pub const MIN_GUARD_INTENT_MS: u64 = 120;

pub const MIN_GUARD_INTENT_DISTANCE_DP: f64 = 10.0;

pub const MIN_GUARD_TARGET_DWELL_MS: u64 = 40;

pub const MIN_GUARD_DESTRUCTIVE_HOLD_MS: u64 = 250;

pub const MIN_GUARD_DESTRUCTIVE_CHAIN_HOLD_MS: u64 = 100;

pub const MIN_GUARD_ORIGIN_CANCEL_RADIUS_DP: f64 = 8.0;

pub const MIN_GUARD_DOUBLE_CLICK_EARLY_UNLOCK_DP: f64 = 12.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DropTargetId(pub u64);

impl DropTargetId {
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum DragGuardProfile {
    DirectManipulation,
    WorkspaceTopology,
    LayoutReorder,
    #[default]
    DataPayload,
    ExternalInbound,
    InteractiveMenu,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum DragGuardPreset {
    #[default]
    Standard,
    Strict,
    Relaxed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum DragGuardPhase {
    #[default]
    Idle,
    Pending,
    Arming,
    Armed,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum DragGuardVisualState {
    Arming { progress: f32 },
    Armed,
    DwellConfirming { progress: f32, destructive: bool },
    OriginCancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DragGuardCancelReason {
    NotDragging,
    AccidentalQuickRelease,
    TargetDwellNotMet,
    ReturnedToOrigin,
    SelfDrop,
    TargetRejected,
    ExplicitCancel,
}

const fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(default)]
struct DragGuardConfigRaw {
    #[serde(default = "default_true")]
    enabled: bool,
    drag_start_dp: f64,
    reorder_drag_start_dp: f64,
    double_click_guard_ms: u64,
    double_click_early_unlock_dp: f64,
    min_intent_ms: u64,
    reorder_min_intent_ms: u64,
    min_intent_distance_dp: f64,
    origin_cancel_radius_dp: f64,
    chain_window_ms: u64,
    destructive_hold_ms: u64,
    destructive_chain_hold_ms: u64,
    mutating_dwell_ms: u64,
    mutating_chain_dwell_ms: u64,
    reversible_dwell_ms: u64,
    reversible_chain_dwell_ms: u64,
    external_mutating_dwell_ms: u64,
    external_reversible_dwell_ms: u64,
}

impl Default for DragGuardConfigRaw {
    fn default() -> Self {
        let std_cfg = DragGuardConfig::from_preset(DragGuardPreset::Standard);
        Self {
            enabled: std_cfg.enabled,
            drag_start_dp: std_cfg.drag_start_dp,
            reorder_drag_start_dp: std_cfg.reorder_drag_start_dp,
            double_click_guard_ms: std_cfg.double_click_guard_ms,
            double_click_early_unlock_dp: std_cfg.double_click_early_unlock_dp,
            min_intent_ms: std_cfg.min_intent_ms,
            reorder_min_intent_ms: std_cfg.reorder_min_intent_ms,
            min_intent_distance_dp: std_cfg.min_intent_distance_dp,
            origin_cancel_radius_dp: std_cfg.origin_cancel_radius_dp,
            chain_window_ms: std_cfg.chain_window_ms,
            destructive_hold_ms: std_cfg.destructive_hold_ms,
            destructive_chain_hold_ms: std_cfg.destructive_chain_hold_ms,
            mutating_dwell_ms: std_cfg.mutating_dwell_ms,
            mutating_chain_dwell_ms: std_cfg.mutating_chain_dwell_ms,
            reversible_dwell_ms: std_cfg.reversible_dwell_ms,
            reversible_chain_dwell_ms: std_cfg.reversible_chain_dwell_ms,
            external_mutating_dwell_ms: std_cfg.external_mutating_dwell_ms,
            external_reversible_dwell_ms: std_cfg.external_reversible_dwell_ms,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(from = "DragGuardConfigRaw")]
pub struct DragGuardConfig {
    #[serde(default = "default_true")]
    enabled: bool,
    drag_start_dp: f64,
    reorder_drag_start_dp: f64,
    double_click_guard_ms: u64,
    double_click_early_unlock_dp: f64,
    min_intent_ms: u64,
    reorder_min_intent_ms: u64,
    min_intent_distance_dp: f64,
    origin_cancel_radius_dp: f64,
    chain_window_ms: u64,
    destructive_hold_ms: u64,
    destructive_chain_hold_ms: u64,
    mutating_dwell_ms: u64,
    mutating_chain_dwell_ms: u64,
    reversible_dwell_ms: u64,
    reversible_chain_dwell_ms: u64,
    external_mutating_dwell_ms: u64,
    external_reversible_dwell_ms: u64,
}

impl Default for DragGuardConfig {
    fn default() -> Self {
        Self::from_preset(DragGuardPreset::Standard)
    }
}

impl From<DragGuardConfigRaw> for DragGuardConfig {
    fn from(raw: DragGuardConfigRaw) -> Self {
        Self {
            enabled: raw.enabled,
            drag_start_dp: raw.drag_start_dp,
            reorder_drag_start_dp: raw.reorder_drag_start_dp,
            double_click_guard_ms: raw.double_click_guard_ms,
            double_click_early_unlock_dp: raw.double_click_early_unlock_dp,
            min_intent_ms: raw.min_intent_ms,
            reorder_min_intent_ms: raw.reorder_min_intent_ms,
            min_intent_distance_dp: raw.min_intent_distance_dp,
            origin_cancel_radius_dp: raw.origin_cancel_radius_dp,
            chain_window_ms: raw.chain_window_ms,
            destructive_hold_ms: raw.destructive_hold_ms,
            destructive_chain_hold_ms: raw.destructive_chain_hold_ms,
            mutating_dwell_ms: raw.mutating_dwell_ms,
            mutating_chain_dwell_ms: raw.mutating_chain_dwell_ms,
            reversible_dwell_ms: raw.reversible_dwell_ms,
            reversible_chain_dwell_ms: raw.reversible_chain_dwell_ms,
            external_mutating_dwell_ms: raw.external_mutating_dwell_ms,
            external_reversible_dwell_ms: raw.external_reversible_dwell_ms,
        }
        .sanitized()
    }
}

#[must_use]
fn clamp_dp_floor(value: f64, floor: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value.max(floor)
    } else {
        fallback.max(floor)
    }
}

impl DragGuardConfig {
    #[must_use]
    pub const fn from_preset(preset: DragGuardPreset) -> Self {
        match preset {
            DragGuardPreset::Standard => Self {
                enabled: true,
                drag_start_dp: DEFAULT_GUARD_DRAG_START_DP,
                reorder_drag_start_dp: DEFAULT_GUARD_REORDER_DRAG_START_DP,
                double_click_guard_ms: DEFAULT_DOUBLE_CLICK_GUARD_MS,
                double_click_early_unlock_dp: DEFAULT_GUARD_DOUBLE_CLICK_EARLY_UNLOCK_DP,
                min_intent_ms: DEFAULT_GUARD_INTENT_MS,
                reorder_min_intent_ms: DEFAULT_GUARD_REORDER_INTENT_MS,
                min_intent_distance_dp: DEFAULT_GUARD_INTENT_DISTANCE_DP,
                origin_cancel_radius_dp: DEFAULT_GUARD_ORIGIN_CANCEL_RADIUS_DP,
                chain_window_ms: DEFAULT_GUARD_CHAIN_WINDOW_MS,
                destructive_hold_ms: DEFAULT_GUARD_DESTRUCTIVE_HOLD_MS,
                destructive_chain_hold_ms: DEFAULT_GUARD_DESTRUCTIVE_CHAIN_HOLD_MS,
                mutating_dwell_ms: DEFAULT_GUARD_MUTATING_DWELL_MS,
                mutating_chain_dwell_ms: DEFAULT_GUARD_MUTATING_CHAIN_DWELL_MS,
                reversible_dwell_ms: DEFAULT_GUARD_REVERSIBLE_DWELL_MS,
                reversible_chain_dwell_ms: DEFAULT_GUARD_REVERSIBLE_CHAIN_DWELL_MS,
                external_mutating_dwell_ms: DEFAULT_GUARD_EXTERNAL_MUTATING_DWELL_MS,
                external_reversible_dwell_ms: DEFAULT_GUARD_EXTERNAL_REVERSIBLE_DWELL_MS,
            },
            DragGuardPreset::Strict => Self {
                enabled: true,
                drag_start_dp: 10.0,
                reorder_drag_start_dp: 8.0,
                double_click_guard_ms: 320,
                double_click_early_unlock_dp: 22.0,
                min_intent_ms: 360,
                reorder_min_intent_ms: 180,
                min_intent_distance_dp: 22.0,
                origin_cancel_radius_dp: 18.0,
                chain_window_ms: 2500,
                destructive_hold_ms: 700,
                destructive_chain_hold_ms: 350,
                mutating_dwell_ms: 300,
                mutating_chain_dwell_ms: 180,
                reversible_dwell_ms: 100,
                reversible_chain_dwell_ms: 60,
                external_mutating_dwell_ms: 120,
                external_reversible_dwell_ms: 60,
            },
            DragGuardPreset::Relaxed => Self {
                enabled: true,
                drag_start_dp: 6.0,
                reorder_drag_start_dp: 5.0,
                double_click_guard_ms: 220,
                double_click_early_unlock_dp: 14.0,
                min_intent_ms: 140,
                reorder_min_intent_ms: 120,
                min_intent_distance_dp: 12.0,
                origin_cancel_radius_dp: 10.0,
                chain_window_ms: 4500,
                destructive_hold_ms: 350,
                destructive_chain_hold_ms: 150,
                mutating_dwell_ms: 80,
                mutating_chain_dwell_ms: 50,
                reversible_dwell_ms: 40,
                reversible_chain_dwell_ms: 40,
                external_mutating_dwell_ms: 60,
                external_reversible_dwell_ms: 40,
            },
        }
    }

    #[must_use]
    pub const fn disabled() -> Self {
        Self::from_preset(DragGuardPreset::Standard).with_enabled(false)
    }

    #[must_use]
    pub const fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    #[must_use]
    pub const fn enabled(&self) -> bool {
        self.enabled
    }

    #[must_use]
    pub fn sanitized(mut self) -> Self {
        self.drag_start_dp = clamp_dp_floor(
            self.drag_start_dp,
            MIN_GUARD_DRAG_START_DP,
            DEFAULT_GUARD_DRAG_START_DP,
        );
        self.reorder_drag_start_dp = clamp_dp_floor(
            self.reorder_drag_start_dp,
            MIN_GUARD_DRAG_START_DP,
            DEFAULT_GUARD_REORDER_DRAG_START_DP,
        );
        self.double_click_early_unlock_dp = clamp_dp_floor(
            self.double_click_early_unlock_dp,
            MIN_GUARD_DOUBLE_CLICK_EARLY_UNLOCK_DP.max(self.drag_start_dp),
            DEFAULT_GUARD_DOUBLE_CLICK_EARLY_UNLOCK_DP,
        );
        self.min_intent_ms = self.min_intent_ms.max(MIN_GUARD_INTENT_MS);
        self.reorder_min_intent_ms = self.reorder_min_intent_ms.max(MIN_GUARD_INTENT_MS);
        self.min_intent_distance_dp = clamp_dp_floor(
            self.min_intent_distance_dp,
            MIN_GUARD_INTENT_DISTANCE_DP.max(self.drag_start_dp),
            DEFAULT_GUARD_INTENT_DISTANCE_DP,
        );
        self.origin_cancel_radius_dp = clamp_dp_floor(
            self.origin_cancel_radius_dp,
            MIN_GUARD_ORIGIN_CANCEL_RADIUS_DP,
            DEFAULT_GUARD_ORIGIN_CANCEL_RADIUS_DP,
        );
        self.destructive_hold_ms = self.destructive_hold_ms.max(MIN_GUARD_DESTRUCTIVE_HOLD_MS);
        self.destructive_chain_hold_ms = self
            .destructive_chain_hold_ms
            .max(MIN_GUARD_DESTRUCTIVE_CHAIN_HOLD_MS)
            .min(self.destructive_hold_ms);
        self.mutating_dwell_ms = self.mutating_dwell_ms.max(MIN_GUARD_TARGET_DWELL_MS);
        self.mutating_chain_dwell_ms = self
            .mutating_chain_dwell_ms
            .max(MIN_GUARD_TARGET_DWELL_MS)
            .min(self.mutating_dwell_ms);
        self.reversible_dwell_ms = self.reversible_dwell_ms.max(MIN_GUARD_TARGET_DWELL_MS);
        self.reversible_chain_dwell_ms = self
            .reversible_chain_dwell_ms
            .max(MIN_GUARD_TARGET_DWELL_MS)
            .min(self.reversible_dwell_ms);
        self.external_mutating_dwell_ms = self
            .external_mutating_dwell_ms
            .max(MIN_GUARD_TARGET_DWELL_MS);
        self.external_reversible_dwell_ms = self
            .external_reversible_dwell_ms
            .max(MIN_GUARD_TARGET_DWELL_MS)
            .min(self.external_mutating_dwell_ms);
        self
    }

    #[must_use]
    pub fn with_drag_start_dp(mut self, dp: f64) -> Self {
        self.drag_start_dp = dp;
        self.sanitized()
    }

    #[must_use]
    pub fn with_reorder_drag_start_dp(mut self, dp: f64) -> Self {
        self.reorder_drag_start_dp = dp;
        self.sanitized()
    }

    #[must_use]
    pub fn with_double_click_guard(mut self, guard_ms: u64, early_unlock_dp: f64) -> Self {
        self.double_click_guard_ms = guard_ms;
        self.double_click_early_unlock_dp = early_unlock_dp;
        self.sanitized()
    }

    #[must_use]
    pub fn with_intent_guard(mut self, min_intent_ms: u64, min_intent_distance_dp: f64) -> Self {
        self.min_intent_ms = min_intent_ms;
        self.min_intent_distance_dp = min_intent_distance_dp;
        self.sanitized()
    }

    #[must_use]
    pub fn with_origin_cancel_radius_dp(mut self, radius_dp: f64) -> Self {
        self.origin_cancel_radius_dp = radius_dp;
        self.sanitized()
    }

    #[must_use]
    pub fn with_destructive_hold_ms(mut self, initial_ms: u64, chain_ms: u64) -> Self {
        self.destructive_hold_ms = initial_ms;
        self.destructive_chain_hold_ms = chain_ms;
        self.sanitized()
    }

    #[must_use]
    pub fn with_mutating_dwell_ms(mut self, initial_ms: u64, chain_ms: u64) -> Self {
        self.mutating_dwell_ms = initial_ms;
        self.mutating_chain_dwell_ms = chain_ms;
        self.sanitized()
    }

    #[must_use]
    pub fn with_reversible_dwell_ms(mut self, initial_ms: u64, chain_ms: u64) -> Self {
        self.reversible_dwell_ms = initial_ms;
        self.reversible_chain_dwell_ms = chain_ms;
        self.sanitized()
    }

    #[must_use]
    pub fn with_chain_window_ms(mut self, window_ms: u64) -> Self {
        self.chain_window_ms = window_ms;
        self.sanitized()
    }

    #[must_use]
    pub const fn drag_start_dp(&self) -> f64 {
        self.drag_start_dp
    }

    #[must_use]
    pub const fn reorder_drag_start_dp(&self) -> f64 {
        self.reorder_drag_start_dp
    }

    #[must_use]
    pub const fn double_click_guard_ms(&self) -> u64 {
        self.double_click_guard_ms
    }

    #[must_use]
    pub const fn double_click_early_unlock_dp(&self) -> f64 {
        self.double_click_early_unlock_dp
    }

    #[must_use]
    pub const fn min_intent_ms(&self) -> u64 {
        self.min_intent_ms
    }

    #[must_use]
    pub const fn reorder_min_intent_ms(&self) -> u64 {
        self.reorder_min_intent_ms
    }

    #[must_use]
    pub const fn min_intent_distance_dp(&self) -> f64 {
        self.min_intent_distance_dp
    }

    #[must_use]
    pub const fn origin_cancel_radius_dp(&self) -> f64 {
        self.origin_cancel_radius_dp
    }

    #[must_use]
    pub const fn chain_window_ms(&self) -> u64 {
        self.chain_window_ms
    }

    #[must_use]
    pub const fn destructive_hold_ms(&self) -> u64 {
        self.destructive_hold_ms
    }

    #[must_use]
    pub const fn destructive_chain_hold_ms(&self) -> u64 {
        self.destructive_chain_hold_ms
    }

    #[must_use]
    pub const fn mutating_dwell_ms(&self) -> u64 {
        self.mutating_dwell_ms
    }

    #[must_use]
    pub const fn mutating_chain_dwell_ms(&self) -> u64 {
        self.mutating_chain_dwell_ms
    }

    #[must_use]
    pub const fn reversible_dwell_ms(&self) -> u64 {
        self.reversible_dwell_ms
    }

    #[must_use]
    pub const fn reversible_chain_dwell_ms(&self) -> u64 {
        self.reversible_chain_dwell_ms
    }

    #[must_use]
    pub const fn external_mutating_dwell_ms(&self) -> u64 {
        self.external_mutating_dwell_ms
    }

    #[must_use]
    pub const fn external_reversible_dwell_ms(&self) -> u64 {
        self.external_reversible_dwell_ms
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DropCommitGrant {
    target_id: DropTargetId,
    effect: DropEffect,
    declared_safety: DropSafetyClass,
    effective_safety: DropSafetyClass,
    profile: DragGuardProfile,
    issued_at_ms: u64,
    session_generation: u64,
    _private: (),
}

impl DropCommitGrant {
    #[must_use]
    pub const fn target_id(&self) -> DropTargetId {
        self.target_id
    }

    #[must_use]
    pub const fn effect(&self) -> DropEffect {
        self.effect
    }

    #[must_use]
    pub const fn declared_safety(&self) -> DropSafetyClass {
        self.declared_safety
    }

    #[must_use]
    pub const fn effective_safety(&self) -> DropSafetyClass {
        self.effective_safety
    }

    #[must_use]
    pub const fn profile(&self) -> DragGuardProfile {
        self.profile
    }

    #[must_use]
    pub const fn issued_at_ms(&self) -> u64 {
        self.issued_at_ms
    }

    #[must_use]
    pub const fn session_generation(&self) -> u64 {
        self.session_generation
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DropCommitVerdict {
    Commit(DropCommitGrant),
    Cancel(DragGuardCancelReason),
}

impl DropCommitVerdict {
    #[must_use]
    pub const fn is_commit(&self) -> bool {
        matches!(self, Self::Commit(_))
    }

    #[must_use]
    pub fn into_grant(self) -> Option<DropCommitGrant> {
        match self {
            Self::Commit(grant) => Some(grant),
            Self::Cancel(_) => None,
        }
    }

    #[must_use]
    pub const fn cancel_reason(&self) -> Option<DragGuardCancelReason> {
        match self {
            Self::Commit(_) => None,
            Self::Cancel(reason) => Some(*reason),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct HoveredDropTarget {
    target_id: DropTargetId,
    entered_at_ms: u64,
    effect: DropEffect,
    declared_safety: DropSafetyClass,
    effective_safety: DropSafetyClass,
    required_dwell_ms: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DragGuardSession {
    config: DragGuardConfig,
    profile: DragGuardProfile,
    phase: DragGuardPhase,
    session_generation: u64,
    origin: [f64; 2],
    current: [f64; 2],
    max_distance_dp: f64,
    pressed_at_ms: u64,
    drag_started_at_ms: u64,
    click_count: u8,
    source_item_id: Option<DropTargetId>,
    source_container_id: Option<DropTargetId>,
    hovered_target: Option<HoveredDropTarget>,
    last_commit_at_ms: Option<u64>,
    outbound_window_exited: bool,
}

impl Default for DragGuardSession {
    fn default() -> Self {
        Self::new()
    }
}

impl DragGuardSession {
    #[must_use]
    pub const fn new() -> Self {
        Self::with_config(DragGuardConfig::from_preset(DragGuardPreset::Standard))
    }

    #[must_use]
    pub const fn with_preset(preset: DragGuardPreset) -> Self {
        Self::with_config(DragGuardConfig::from_preset(preset))
    }

    #[must_use]
    pub const fn with_config(config: DragGuardConfig) -> Self {
        Self {
            config,
            profile: DragGuardProfile::DataPayload,
            phase: DragGuardPhase::Idle,
            session_generation: 0,
            origin: [0.0, 0.0],
            current: [0.0, 0.0],
            max_distance_dp: 0.0,
            pressed_at_ms: 0,
            drag_started_at_ms: 0,
            click_count: 1,
            source_item_id: None,
            source_container_id: None,
            hovered_target: None,
            last_commit_at_ms: None,
            outbound_window_exited: false,
        }
    }

    #[must_use]
    pub const fn config(&self) -> &DragGuardConfig {
        &self.config
    }

    pub fn set_config(&mut self, config: DragGuardConfig) {
        self.config = config.sanitized();
        if !self.config.enabled
            && matches!(self.phase, DragGuardPhase::Pending | DragGuardPhase::Arming)
        {
            self.phase = DragGuardPhase::Armed;
        }
    }

    #[must_use]
    pub const fn profile(&self) -> DragGuardProfile {
        self.profile
    }

    #[must_use]
    pub const fn phase(&self) -> DragGuardPhase {
        self.phase
    }

    #[must_use]
    pub const fn is_dragging(&self) -> bool {
        matches!(self.phase, DragGuardPhase::Arming | DragGuardPhase::Armed)
    }

    #[must_use]
    pub const fn is_armed(&self) -> bool {
        matches!(self.phase, DragGuardPhase::Armed)
    }

    #[must_use]
    pub const fn session_generation(&self) -> u64 {
        self.session_generation
    }

    #[must_use]
    pub fn current_distance_dp(&self) -> f64 {
        let dx = self.current[0] - self.origin[0];
        let dy = self.current[1] - self.origin[1];
        dx.hypot(dy)
    }

    #[must_use]
    pub const fn in_fast_chain_window(&self, now_ms: u64) -> bool {
        match self.last_commit_at_ms {
            Some(last) => now_ms.saturating_sub(last) <= self.config.chain_window_ms,
            None => false,
        }
    }

    #[must_use]
    pub const fn hovered_target_id(&self) -> Option<DropTargetId> {
        match self.hovered_target {
            Some(h) => Some(h.target_id),
            None => None,
        }
    }

    pub fn begin_pointer_down(
        &mut self,
        profile: DragGuardProfile,
        origin: [f64; 2],
        now_ms: u64,
        click_count: u8,
        source_item_id: Option<DropTargetId>,
        source_container_id: Option<DropTargetId>,
    ) -> DragGuardPhase {
        self.clear_active_session_fields();
        self.session_generation = self.session_generation.saturating_add(1);
        self.profile = profile;
        self.origin = origin;
        self.current = origin;
        self.pressed_at_ms = now_ms;
        self.drag_started_at_ms = now_ms;
        self.click_count = click_count.max(1);
        self.source_item_id = source_item_id;
        self.source_container_id = source_container_id;

        self.phase = if !self.config.enabled {
            DragGuardPhase::Armed
        } else {
            match profile {
                DragGuardProfile::DirectManipulation
                | DragGuardProfile::WorkspaceTopology
                | DragGuardProfile::ExternalInbound => DragGuardPhase::Armed,
                DragGuardProfile::LayoutReorder
                | DragGuardProfile::DataPayload
                | DragGuardProfile::InteractiveMenu => DragGuardPhase::Pending,
            }
        };
        self.phase
    }

    pub fn begin_external_inbound(&mut self, pointer: [f64; 2], now_ms: u64) -> DragGuardPhase {
        self.begin_pointer_down(
            DragGuardProfile::ExternalInbound,
            pointer,
            now_ms,
            1,
            None,
            None,
        )
    }

    pub fn on_pointer_move(&mut self, pos: [f64; 2], now_ms: u64) -> DragGuardPhase {
        if self.phase == DragGuardPhase::Idle {
            return DragGuardPhase::Idle;
        }
        self.current = pos;
        let distance = self.current_distance_dp();
        if distance > self.max_distance_dp {
            self.max_distance_dp = distance;
        }

        if self.phase == DragGuardPhase::Pending {
            let start_threshold = match self.profile {
                DragGuardProfile::LayoutReorder => self.config.reorder_drag_start_dp,
                DragGuardProfile::DataPayload | DragGuardProfile::InteractiveMenu => {
                    self.config.drag_start_dp
                }
                DragGuardProfile::DirectManipulation
                | DragGuardProfile::WorkspaceTopology
                | DragGuardProfile::ExternalInbound => 0.0,
            };

            let in_double_click_guard = self.click_count >= 2
                && now_ms.saturating_sub(self.pressed_at_ms) < self.config.double_click_guard_ms;
            if in_double_click_guard && distance < self.config.double_click_early_unlock_dp {
                return DragGuardPhase::Pending;
            }

            if distance < start_threshold {
                return DragGuardPhase::Pending;
            }

            self.drag_started_at_ms = now_ms;
            self.phase = match self.profile {
                DragGuardProfile::InteractiveMenu
                | DragGuardProfile::DirectManipulation
                | DragGuardProfile::WorkspaceTopology
                | DragGuardProfile::ExternalInbound => DragGuardPhase::Armed,
                DragGuardProfile::DataPayload | DragGuardProfile::LayoutReorder => {
                    DragGuardPhase::Arming
                }
            };
        }

        self.maybe_promote_to_armed(now_ms);
        self.phase
    }

    pub fn tick(&mut self, now_ms: u64) -> DragGuardPhase {
        self.maybe_promote_to_armed(now_ms);
        self.phase
    }

    pub fn notify_window_transition(&mut self, inside_own_window: bool) {
        self.outbound_window_exited = !inside_own_window;
    }

    #[must_use]
    pub const fn can_start_outbound_external_drag(&self, exited_source_window: bool) -> bool {
        match self.phase {
            DragGuardPhase::Armed => true,
            DragGuardPhase::Arming => exited_source_window || self.outbound_window_exited,
            DragGuardPhase::Idle | DragGuardPhase::Pending => false,
        }
    }

    pub fn update_hover(
        &mut self,
        target_id: Option<DropTargetId>,
        response: &DropResponse,
        now_ms: u64,
    ) {
        self.maybe_promote_to_armed(now_ms);
        if !self.is_dragging() {
            self.hovered_target = None;
            return;
        }
        let (Some(tid), DropResponse::Accept { effect, safety, .. }) = (target_id, response) else {
            self.hovered_target = None;
            return;
        };

        let effective_safety = resolve_effective_safety(*safety, *effect);
        let required_dwell_ms = self.required_dwell_ms_for(effective_safety, now_ms);

        match self.hovered_target {
            Some(prev) if prev.target_id == tid => {
                self.hovered_target = Some(HoveredDropTarget {
                    target_id: tid,
                    entered_at_ms: prev.entered_at_ms,
                    effect: *effect,
                    declared_safety: *safety,
                    effective_safety,
                    required_dwell_ms,
                });
            }
            _ => {
                self.hovered_target = Some(HoveredDropTarget {
                    target_id: tid,
                    entered_at_ms: now_ms,
                    effect: *effect,
                    declared_safety: *safety,
                    effective_safety,
                    required_dwell_ms,
                });
            }
        }
    }

    pub fn evaluate_release(
        &mut self,
        release_pos: [f64; 2],
        target_id: Option<DropTargetId>,
        response: &DropResponse,
        now_ms: u64,
    ) -> DropCommitVerdict {
        if matches!(self.phase, DragGuardPhase::Idle | DragGuardPhase::Pending) {
            self.clear_active_session_fields();
            return DropCommitVerdict::Cancel(DragGuardCancelReason::NotDragging);
        }

        self.current = release_pos;
        let distance = self.current_distance_dp();
        if distance > self.max_distance_dp {
            self.max_distance_dp = distance;
        }
        self.maybe_promote_to_armed(now_ms);

        if self.uses_origin_cancel() && self.is_in_origin_cancel_zone() {
            self.clear_active_session_fields();
            return DropCommitVerdict::Cancel(DragGuardCancelReason::ReturnedToOrigin);
        }

        if self.phase == DragGuardPhase::Arming {
            self.clear_active_session_fields();
            return DropCommitVerdict::Cancel(DragGuardCancelReason::AccidentalQuickRelease);
        }

        let (Some(tid), DropResponse::Accept { effect, safety, .. }) = (target_id, response) else {
            self.clear_active_session_fields();
            return DropCommitVerdict::Cancel(DragGuardCancelReason::TargetRejected);
        };

        if self.uses_self_drop_guard()
            && (self.source_item_id == Some(tid) || self.source_container_id == Some(tid))
        {
            self.clear_active_session_fields();
            return DropCommitVerdict::Cancel(DragGuardCancelReason::SelfDrop);
        }

        let effective_safety = resolve_effective_safety(*safety, *effect);
        let required_dwell_ms = self.required_dwell_ms_for(effective_safety, now_ms);
        if required_dwell_ms > 0 {
            let dwell_satisfied = match self.hovered_target {
                Some(hovered) if hovered.target_id == tid => {
                    now_ms.saturating_sub(hovered.entered_at_ms) >= required_dwell_ms
                }
                _ => false,
            };
            if !dwell_satisfied {
                self.clear_active_session_fields();
                return DropCommitVerdict::Cancel(DragGuardCancelReason::TargetDwellNotMet);
            }
        }

        let grant = DropCommitGrant {
            target_id: tid,
            effect: *effect,
            declared_safety: *safety,
            effective_safety,
            profile: self.profile,
            issued_at_ms: now_ms,
            session_generation: self.session_generation,
            _private: (),
        };
        self.last_commit_at_ms = Some(now_ms);
        self.clear_active_session_fields();
        DropCommitVerdict::Commit(grant)
    }

    #[must_use]
    pub fn visual_state(&self, now_ms: u64) -> Option<DragGuardVisualState> {
        if !self.is_dragging() {
            return None;
        }
        if matches!(
            self.profile,
            DragGuardProfile::DirectManipulation | DragGuardProfile::WorkspaceTopology
        ) {
            return None;
        }

        if self.uses_origin_cancel() && self.is_in_origin_cancel_zone() {
            return Some(DragGuardVisualState::OriginCancel);
        }

        if self.phase == DragGuardPhase::Arming {
            let required_ms = self.required_intent_ms();
            let elapsed = now_ms.saturating_sub(self.drag_started_at_ms);
            let time_progress = if required_ms == 0 {
                1.0
            } else {
                (elapsed as f32 / required_ms as f32).clamp(0.0, 1.0)
            };
            let progress = match self.profile {
                DragGuardProfile::DataPayload => {
                    let dist_progress = (self.current_distance_dp() as f32
                        / self.config.min_intent_distance_dp as f32)
                        .clamp(0.0, 1.0);
                    time_progress.min(dist_progress)
                }
                _ => time_progress,
            };
            return Some(DragGuardVisualState::Arming { progress });
        }

        if let Some(hovered) = self.hovered_target {
            if hovered.required_dwell_ms > 0 {
                let dwell_elapsed = now_ms.saturating_sub(hovered.entered_at_ms);
                if dwell_elapsed < hovered.required_dwell_ms {
                    let progress =
                        (dwell_elapsed as f32 / hovered.required_dwell_ms as f32).clamp(0.0, 1.0);
                    return Some(DragGuardVisualState::DwellConfirming {
                        progress,
                        destructive: hovered.effective_safety == DropSafetyClass::Destructive,
                    });
                }
            }
        }

        Some(DragGuardVisualState::Armed)
    }

    #[must_use]
    pub const fn current_required_dwell_ms(&self) -> Option<u64> {
        match self.hovered_target {
            Some(h) => Some(h.required_dwell_ms),
            None => None,
        }
    }

    pub fn cancel(&mut self) -> DragGuardCancelReason {
        self.clear_active_session_fields();
        DragGuardCancelReason::ExplicitCancel
    }

    pub fn cancel_with_arbitrator(
        &mut self,
        arbitrator: &mut DragSessionArbitrator,
    ) -> ActiveDragKind {
        self.clear_active_session_fields();
        arbitrator.force_cancel()
    }

    pub fn reset_all(&mut self) {
        self.clear_active_session_fields();
        self.last_commit_at_ms = None;
    }

    fn maybe_promote_to_armed(&mut self, now_ms: u64) {
        if self.phase != DragGuardPhase::Arming {
            return;
        }
        if !self.config.enabled {
            self.phase = DragGuardPhase::Armed;
            return;
        }
        let elapsed = now_ms.saturating_sub(self.drag_started_at_ms);
        let ready = match self.profile {
            DragGuardProfile::DataPayload => {
                elapsed >= self.config.min_intent_ms
                    && self.current_distance_dp() >= self.config.min_intent_distance_dp
            }
            DragGuardProfile::LayoutReorder => elapsed >= self.config.reorder_min_intent_ms,
            DragGuardProfile::DirectManipulation
            | DragGuardProfile::WorkspaceTopology
            | DragGuardProfile::ExternalInbound
            | DragGuardProfile::InteractiveMenu => true,
        };
        if ready {
            self.phase = DragGuardPhase::Armed;
        }
    }

    #[must_use]
    const fn required_intent_ms(&self) -> u64 {
        if !self.config.enabled {
            return 0;
        }
        match self.profile {
            DragGuardProfile::DataPayload => self.config.min_intent_ms,
            DragGuardProfile::LayoutReorder => self.config.reorder_min_intent_ms,
            DragGuardProfile::DirectManipulation
            | DragGuardProfile::WorkspaceTopology
            | DragGuardProfile::ExternalInbound
            | DragGuardProfile::InteractiveMenu => 0,
        }
    }

    #[must_use]
    const fn required_dwell_ms_for(&self, effective_safety: DropSafetyClass, now_ms: u64) -> u64 {
        if !self.config.enabled {
            return 0;
        }
        let in_chain = self.in_fast_chain_window(now_ms);
        match self.profile {
            DragGuardProfile::DirectManipulation
            | DragGuardProfile::WorkspaceTopology
            | DragGuardProfile::LayoutReorder
            | DragGuardProfile::InteractiveMenu => 0,
            DragGuardProfile::DataPayload => match effective_safety {
                DropSafetyClass::Destructive => {
                    if in_chain {
                        self.config.destructive_chain_hold_ms
                    } else {
                        self.config.destructive_hold_ms
                    }
                }
                DropSafetyClass::Mutating => {
                    if in_chain {
                        self.config.mutating_chain_dwell_ms
                    } else {
                        self.config.mutating_dwell_ms
                    }
                }
                DropSafetyClass::Reversible => {
                    if in_chain {
                        self.config.reversible_chain_dwell_ms
                    } else {
                        self.config.reversible_dwell_ms
                    }
                }
                DropSafetyClass::InteractiveMenu => 0,
            },
            DragGuardProfile::ExternalInbound => match effective_safety {
                DropSafetyClass::Destructive => {
                    if in_chain {
                        self.config.destructive_chain_hold_ms
                    } else {
                        self.config.destructive_hold_ms
                    }
                }
                DropSafetyClass::Mutating => {
                    if in_chain {
                        self.config.external_reversible_dwell_ms
                    } else {
                        self.config.external_mutating_dwell_ms
                    }
                }
                DropSafetyClass::Reversible => self.config.external_reversible_dwell_ms,
                DropSafetyClass::InteractiveMenu => 0,
            },
        }
    }

    #[must_use]
    const fn uses_origin_cancel(&self) -> bool {
        self.config.enabled
            && matches!(
                self.profile,
                DragGuardProfile::DataPayload | DragGuardProfile::LayoutReorder
            )
    }

    #[must_use]
    const fn uses_self_drop_guard(&self) -> bool {
        matches!(
            self.profile,
            DragGuardProfile::DataPayload
                | DragGuardProfile::LayoutReorder
                | DragGuardProfile::ExternalInbound
        )
    }

    #[must_use]
    fn is_in_origin_cancel_zone(&self) -> bool {
        let within_radius = self.current_distance_dp() <= self.config.origin_cancel_radius_dp;
        within_radius
            && (self.phase == DragGuardPhase::Armed
                || self.max_distance_dp > self.config.origin_cancel_radius_dp)
    }

    fn clear_active_session_fields(&mut self) {
        self.phase = DragGuardPhase::Idle;
        self.origin = [0.0, 0.0];
        self.current = [0.0, 0.0];
        self.max_distance_dp = 0.0;
        self.pressed_at_ms = 0;
        self.drag_started_at_ms = 0;
        self.click_count = 1;
        self.source_item_id = None;
        self.source_container_id = None;
        self.hovered_target = None;
        self.outbound_window_exited = false;
    }
}

#[cfg(test)]
mod tests {
    use crate::drag::{
        ActiveDragKind, DragSessionArbitrator, DropEffect, DropResponse, DropSafetyClass,
    };
    use crate::drag_guard::{
        DragGuardCancelReason, DragGuardConfig, DragGuardPhase, DragGuardPreset, DragGuardProfile,
        DragGuardSession, DragGuardVisualState, DropCommitVerdict, DropTargetId,
        MIN_GUARD_DESTRUCTIVE_CHAIN_HOLD_MS, MIN_GUARD_DESTRUCTIVE_HOLD_MS,
        MIN_GUARD_DOUBLE_CLICK_EARLY_UNLOCK_DP, MIN_GUARD_DRAG_START_DP,
        MIN_GUARD_INTENT_DISTANCE_DP, MIN_GUARD_INTENT_MS, MIN_GUARD_ORIGIN_CANCEL_RADIUS_DP,
        MIN_GUARD_TARGET_DWELL_MS,
    };
    use crate::id::WindowId;

    fn accept(effect: DropEffect, safety: DropSafetyClass) -> DropResponse {
        DropResponse::Accept {
            effect,
            target_label: "Target".to_owned(),
            highlight_rect: None,
            safety,
        }
    }

    #[test]
    fn quick_flick_release_is_blocked_before_intent_arming_threshold() {
        let mut guard = DragGuardSession::new();
        let target = DropTargetId::new(100);
        let resp = accept(DropEffect::Move, DropSafetyClass::Mutating);

        assert_eq!(
            guard.begin_pointer_down(
                DragGuardProfile::DataPayload,
                [0.0, 0.0],
                1_000,
                1,
                None,
                None,
            ),
            DragGuardPhase::Pending
        );
        assert_eq!(
            guard.on_pointer_move([7.9, 0.0], 1_050),
            DragGuardPhase::Pending
        );
        assert_eq!(
            guard.evaluate_release([7.9, 0.0], Some(target), &resp, 1_060),
            DropCommitVerdict::Cancel(DragGuardCancelReason::NotDragging)
        );

        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [0.0, 0.0],
            2_000,
            1,
            None,
            None,
        );
        assert_eq!(
            guard.on_pointer_move([8.0, 0.0], 2_010),
            DragGuardPhase::Arming
        );
        assert_eq!(
            guard.on_pointer_move([40.0, 0.0], 2_100),
            DragGuardPhase::Arming
        );
        guard.update_hover(Some(target), &resp, 2_100);
        assert_eq!(
            guard.evaluate_release([40.0, 0.0], Some(target), &resp, 2_289),
            DropCommitVerdict::Cancel(DragGuardCancelReason::AccidentalQuickRelease)
        );

        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [0.0, 0.0],
            3_000,
            1,
            None,
            None,
        );
        assert_eq!(
            guard.on_pointer_move([15.9, 0.0], 3_010),
            DragGuardPhase::Arming
        );
        assert_eq!(guard.tick(3_400), DragGuardPhase::Arming);
        assert_eq!(
            guard.evaluate_release([15.9, 0.0], Some(target), &resp, 3_400),
            DropCommitVerdict::Cancel(DragGuardCancelReason::AccidentalQuickRelease)
        );
    }

    #[test]
    fn intent_arming_promotes_at_280ms_and_16dp_and_projects_visual_state() {
        let mut guard = DragGuardSession::new();
        let target = DropTargetId::new(200);
        let resp = accept(DropEffect::Move, DropSafetyClass::Mutating);

        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [0.0, 0.0],
            1_000,
            1,
            None,
            None,
        );
        assert_eq!(guard.visual_state(1_000), None);

        assert_eq!(
            guard.on_pointer_move([8.0, 0.0], 1_010),
            DragGuardPhase::Arming
        );
        assert_eq!(
            guard.visual_state(1_150),
            Some(DragGuardVisualState::Arming { progress: 0.5 })
        );

        assert_eq!(
            guard.on_pointer_move([16.0, 0.0], 1_289),
            DragGuardPhase::Arming
        );
        assert_eq!(guard.tick(1_290), DragGuardPhase::Armed);
        assert_eq!(guard.visual_state(1_290), Some(DragGuardVisualState::Armed));

        guard.update_hover(Some(target), &resp, 1_290);
        assert_eq!(
            guard.visual_state(1_400),
            Some(DragGuardVisualState::DwellConfirming {
                progress: 0.5,
                destructive: false,
            })
        );
        assert_eq!(guard.visual_state(1_510), Some(DragGuardVisualState::Armed));
        let verdict = guard.evaluate_release([24.0, 0.0], Some(target), &resp, 1_510);
        let grant = verdict.into_grant().expect("must issue DropCommitGrant");
        assert_eq!(grant.target_id(), target);
        assert_eq!(grant.effect(), DropEffect::Move);
        assert_eq!(grant.declared_safety(), DropSafetyClass::Mutating);
        assert_eq!(grant.effective_safety(), DropSafetyClass::Mutating);
        assert_eq!(grant.issued_at_ms(), 1_510);
    }

    #[test]
    fn target_switch_resets_dwell_and_blocks_last_frame_edge_graze() {
        let mut guard = DragGuardSession::new();
        let folder_a = DropTargetId::new(1);
        let trash = DropTargetId::new(99);
        let resp_a = accept(DropEffect::Move, DropSafetyClass::Mutating);
        let resp_trash = accept(DropEffect::Move, DropSafetyClass::Destructive);

        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [0.0, 0.0],
            1_000,
            1,
            None,
            None,
        );
        guard.on_pointer_move([30.0, 0.0], 1_010);
        assert_eq!(guard.tick(1_290), DragGuardPhase::Armed);

        guard.update_hover(Some(folder_a), &resp_a, 1_290);
        assert_eq!(guard.visual_state(1_510), Some(DragGuardVisualState::Armed));

        guard.update_hover(Some(trash), &resp_trash, 1_510);
        assert_eq!(
            guard.visual_state(1_526),
            Some(DragGuardVisualState::DwellConfirming {
                progress: 16.0 / 500.0,
                destructive: true,
            })
        );
        assert_eq!(
            guard.evaluate_release([80.0, 0.0], Some(trash), &resp_trash, 1_526),
            DropCommitVerdict::Cancel(DragGuardCancelReason::TargetDwellNotMet)
        );
    }

    #[test]
    fn safety_classes_chain_window_and_copy_downgrade_behave_accurately() {
        let mut guard = DragGuardSession::new();
        let target = DropTargetId::new(10);

        let destructive = accept(DropEffect::Move, DropSafetyClass::Destructive);
        guard.begin_pointer_down(DragGuardProfile::DataPayload, [0.0, 0.0], 0, 1, None, None);
        guard.on_pointer_move([20.0, 0.0], 10);
        guard.tick(290);
        guard.update_hover(Some(target), &destructive, 290);
        assert_eq!(
            guard.evaluate_release([20.0, 0.0], Some(target), &destructive, 789),
            DropCommitVerdict::Cancel(DragGuardCancelReason::TargetDwellNotMet)
        );

        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [0.0, 0.0],
            1_000,
            1,
            None,
            None,
        );
        guard.on_pointer_move([20.0, 0.0], 1_010);
        guard.tick(1_290);
        guard.update_hover(Some(target), &destructive, 1_290);
        assert!(
            guard
                .evaluate_release([20.0, 0.0], Some(target), &destructive, 1_790)
                .is_commit()
        );

        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [0.0, 0.0],
            2_000,
            1,
            None,
            None,
        );
        guard.on_pointer_move([20.0, 0.0], 2_010);
        guard.tick(2_290);
        guard.update_hover(Some(target), &destructive, 2_290);
        assert_eq!(
            guard.evaluate_release([20.0, 0.0], Some(target), &destructive, 2_489),
            DropCommitVerdict::Cancel(DragGuardCancelReason::TargetDwellNotMet)
        );

        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [0.0, 0.0],
            2_500,
            1,
            None,
            None,
        );
        guard.on_pointer_move([20.0, 0.0], 2_510);
        guard.tick(2_790);
        guard.update_hover(Some(target), &destructive, 2_790);
        assert!(
            guard
                .evaluate_release([20.0, 0.0], Some(target), &destructive, 2_990)
                .is_commit()
        );

        let mutating_move = accept(DropEffect::Move, DropSafetyClass::Mutating);
        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [0.0, 0.0],
            3_100,
            1,
            None,
            None,
        );
        guard.on_pointer_move([20.0, 0.0], 3_110);
        guard.tick(3_390);
        guard.update_hover(Some(target), &mutating_move, 3_390);
        assert_eq!(
            guard.evaluate_release([20.0, 0.0], Some(target), &mutating_move, 3_529),
            DropCommitVerdict::Cancel(DragGuardCancelReason::TargetDwellNotMet)
        );

        let mutating_copy = accept(DropEffect::Copy, DropSafetyClass::Mutating);
        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [0.0, 0.0],
            3_500,
            1,
            None,
            None,
        );
        guard.on_pointer_move([20.0, 0.0], 3_510);
        guard.tick(3_790);
        guard.update_hover(Some(target), &mutating_copy, 3_790);
        let grant = guard
            .evaluate_release([20.0, 0.0], Some(target), &mutating_copy, 3_830)
            .into_grant()
            .expect("Copy downgrade must satisfy 40ms chain dwell");
        assert_eq!(grant.declared_safety(), DropSafetyClass::Mutating);
        assert_eq!(grant.effective_safety(), DropSafetyClass::Reversible);

        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [0.0, 0.0],
            9_000,
            1,
            None,
            None,
        );
        guard.on_pointer_move([20.0, 0.0], 9_010);
        guard.tick(9_290);
        guard.update_hover(Some(target), &mutating_copy, 9_290);
        assert_eq!(
            guard.evaluate_release([20.0, 0.0], Some(target), &mutating_copy, 9_349),
            DropCommitVerdict::Cancel(DragGuardCancelReason::TargetDwellNotMet)
        );

        let destructive_copy = accept(DropEffect::Copy, DropSafetyClass::Destructive);
        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [0.0, 0.0],
            10_000,
            1,
            None,
            None,
        );
        guard.on_pointer_move([20.0, 0.0], 10_010);
        guard.tick(10_290);
        guard.update_hover(Some(target), &destructive_copy, 10_290);
        assert_eq!(guard.current_required_dwell_ms(), Some(500));
        assert_eq!(
            guard.evaluate_release([20.0, 0.0], Some(target), &destructive_copy, 10_789),
            DropCommitVerdict::Cancel(DragGuardCancelReason::TargetDwellNotMet)
        );

        let menu_resp = accept(DropEffect::Move, DropSafetyClass::InteractiveMenu);
        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [0.0, 0.0],
            12_000,
            1,
            None,
            None,
        );
        guard.on_pointer_move([20.0, 0.0], 12_010);
        guard.tick(12_290);
        assert!(
            guard
                .evaluate_release([20.0, 0.0], Some(target), &menu_resp, 12_290)
                .is_commit()
        );
    }

    #[test]
    fn origin_cancel_zone_and_self_drop_guard_cancel_cleanly() {
        let mut guard = DragGuardSession::new();
        let src_item = DropTargetId::new(11);
        let src_container = DropTargetId::new(12);
        let other = DropTargetId::new(13);
        let resp = accept(DropEffect::Move, DropSafetyClass::Reversible);

        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [100.0, 100.0],
            1_000,
            1,
            Some(src_item),
            Some(src_container),
        );
        guard.on_pointer_move([140.0, 100.0], 1_010);
        assert_eq!(guard.tick(1_290), DragGuardPhase::Armed);
        guard.update_hover(Some(other), &resp, 1_290);
        guard.on_pointer_move([114.0, 100.0], 1_360);
        assert_eq!(
            guard.visual_state(1_360),
            Some(DragGuardVisualState::OriginCancel)
        );
        assert_eq!(
            guard.evaluate_release([114.0, 100.0], Some(other), &resp, 1_360),
            DropCommitVerdict::Cancel(DragGuardCancelReason::ReturnedToOrigin)
        );

        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [100.0, 100.0],
            2_000,
            1,
            Some(src_item),
            Some(src_container),
        );
        guard.on_pointer_move([140.0, 100.0], 2_010);
        guard.tick(2_290);
        guard.update_hover(Some(src_item), &resp, 2_290);
        assert_eq!(
            guard.evaluate_release([140.0, 100.0], Some(src_item), &resp, 2_410),
            DropCommitVerdict::Cancel(DragGuardCancelReason::SelfDrop)
        );

        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [100.0, 100.0],
            3_000,
            1,
            Some(src_item),
            Some(src_container),
        );
        guard.on_pointer_move([140.0, 100.0], 3_010);
        guard.tick(3_290);
        guard.update_hover(Some(src_container), &resp, 3_290);
        assert_eq!(
            guard.evaluate_release([140.0, 100.0], Some(src_container), &resp, 3_410),
            DropCommitVerdict::Cancel(DragGuardCancelReason::SelfDrop)
        );
    }

    #[test]
    fn double_click_guard_unlocks_early_at_18dp_or_after_280ms() {
        let mut guard = DragGuardSession::new();

        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [0.0, 0.0],
            1_000,
            2,
            None,
            None,
        );
        assert_eq!(
            guard.on_pointer_move([10.0, 0.0], 1_100),
            DragGuardPhase::Pending
        );
        assert_eq!(
            guard.on_pointer_move([18.0, 0.0], 1_120),
            DragGuardPhase::Arming
        );
        guard.cancel();

        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [0.0, 0.0],
            2_000,
            2,
            None,
            None,
        );
        assert_eq!(
            guard.on_pointer_move([10.0, 0.0], 2_279),
            DragGuardPhase::Pending
        );
        assert_eq!(
            guard.on_pointer_move([10.0, 0.0], 2_280),
            DragGuardPhase::Arming
        );
    }

    #[test]
    fn cross_window_continuity_outbound_handoff_and_atomic_arbitrator_cancel() {
        let mut guard = DragGuardSession::new();
        let mut arb = DragSessionArbitrator::new();
        let data_drag = ActiveDragKind::DataDrag {
            source_window: Some(WindowId::new(1)),
            is_external: false,
        };
        assert_eq!(arb.try_begin(data_drag), Ok(()));

        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [0.0, 0.0],
            1_000,
            1,
            None,
            None,
        );
        assert!(!guard.can_start_outbound_external_drag(false));
        assert!(!guard.can_start_outbound_external_drag(true));

        assert_eq!(
            guard.on_pointer_move([20.0, 0.0], 1_010),
            DragGuardPhase::Arming
        );
        assert!(!guard.can_start_outbound_external_drag(false));
        assert!(guard.can_start_outbound_external_drag(true));

        assert_eq!(guard.tick(1_290), DragGuardPhase::Armed);
        guard.notify_window_transition(false);
        assert_eq!(guard.phase(), DragGuardPhase::Armed);
        assert!(guard.can_start_outbound_external_drag(false));
        guard.notify_window_transition(true);
        assert_eq!(guard.phase(), DragGuardPhase::Armed);

        assert_eq!(guard.cancel_with_arbitrator(&mut arb), data_drag);
        assert_eq!(guard.phase(), DragGuardPhase::Idle);
        assert_eq!(arb.active(), ActiveDragKind::None);
    }

    #[test]
    fn all_six_profiles_enforce_orthogonal_guard_policies() {
        let mut guard = DragGuardSession::new();
        let target = DropTargetId::new(50);

        assert_eq!(
            guard.begin_pointer_down(
                DragGuardProfile::DirectManipulation,
                [0.0, 0.0],
                100,
                1,
                None,
                None,
            ),
            DragGuardPhase::Armed
        );
        assert_eq!(guard.visual_state(100), None);
        assert!(
            guard
                .evaluate_release(
                    [1.0, 0.0],
                    Some(target),
                    &accept(DropEffect::Move, DropSafetyClass::Mutating),
                    100,
                )
                .is_commit()
        );

        assert_eq!(
            guard.begin_pointer_down(
                DragGuardProfile::WorkspaceTopology,
                [0.0, 0.0],
                200,
                1,
                None,
                None,
            ),
            DragGuardPhase::Armed
        );
        assert_eq!(guard.visual_state(200), None);
        guard.cancel();

        guard.begin_pointer_down(
            DragGuardProfile::LayoutReorder,
            [0.0, 0.0],
            1_000,
            1,
            None,
            None,
        );
        assert_eq!(
            guard.on_pointer_move([5.9, 0.0], 1_010),
            DragGuardPhase::Pending
        );
        assert_eq!(
            guard.on_pointer_move([6.0, 0.0], 1_020),
            DragGuardPhase::Arming
        );
        assert_eq!(guard.tick(1_139), DragGuardPhase::Arming);
        assert_eq!(guard.tick(1_140), DragGuardPhase::Armed);
        assert!(
            guard
                .evaluate_release(
                    [20.0, 0.0],
                    Some(target),
                    &accept(DropEffect::Move, DropSafetyClass::Mutating),
                    1_140,
                )
                .is_commit()
        );

        guard.reset_all();
        assert_eq!(
            guard.begin_external_inbound([0.0, 0.0], 5_000),
            DragGuardPhase::Armed
        );
        let ext_mut = accept(DropEffect::Move, DropSafetyClass::Mutating);
        guard.update_hover(Some(target), &ext_mut, 5_000);
        assert_eq!(
            guard.evaluate_release([10.0, 0.0], Some(target), &ext_mut, 5_079),
            DropCommitVerdict::Cancel(DragGuardCancelReason::TargetDwellNotMet)
        );
        guard.begin_external_inbound([0.0, 0.0], 6_000);
        let ext_dest = accept(DropEffect::Move, DropSafetyClass::Destructive);
        guard.update_hover(Some(target), &ext_dest, 6_000);
        assert_eq!(
            guard.evaluate_release([10.0, 0.0], Some(target), &ext_dest, 6_499),
            DropCommitVerdict::Cancel(DragGuardCancelReason::TargetDwellNotMet)
        );
        guard.begin_external_inbound([0.0, 0.0], 7_000);
        guard.update_hover(Some(target), &ext_dest, 7_000);
        assert!(
            guard
                .evaluate_release([10.0, 0.0], Some(target), &ext_dest, 7_500)
                .is_commit()
        );

        guard.begin_pointer_down(
            DragGuardProfile::InteractiveMenu,
            [0.0, 0.0],
            8_000,
            1,
            None,
            None,
        );
        assert_eq!(
            guard.on_pointer_move([7.9, 0.0], 8_010),
            DragGuardPhase::Pending
        );
        assert_eq!(
            guard.on_pointer_move([8.0, 0.0], 8_012),
            DragGuardPhase::Armed
        );
        assert!(
            guard
                .evaluate_release(
                    [8.0, 0.0],
                    Some(target),
                    &accept(DropEffect::Move, DropSafetyClass::Destructive),
                    8_012,
                )
                .is_commit()
        );
    }

    #[test]
    fn config_clamps_security_floors_on_builders_and_serde_deserialization() {
        let clamped = DragGuardConfig::from_preset(DragGuardPreset::Relaxed)
            .with_drag_start_dp(0.0)
            .with_reorder_drag_start_dp(-10.0)
            .with_double_click_guard(0, f64::NAN)
            .with_intent_guard(0, 1.0)
            .with_origin_cancel_radius_dp(0.0)
            .with_destructive_hold_ms(10, 0)
            .with_mutating_dwell_ms(0, 0)
            .with_reversible_dwell_ms(0, 0);

        assert_eq!(clamped.drag_start_dp(), MIN_GUARD_DRAG_START_DP);
        assert_eq!(clamped.reorder_drag_start_dp(), MIN_GUARD_DRAG_START_DP);
        assert!(clamped.double_click_early_unlock_dp() >= MIN_GUARD_DOUBLE_CLICK_EARLY_UNLOCK_DP);
        assert_eq!(clamped.min_intent_ms(), MIN_GUARD_INTENT_MS);
        assert_eq!(
            clamped.min_intent_distance_dp(),
            MIN_GUARD_INTENT_DISTANCE_DP
        );
        assert_eq!(
            clamped.origin_cancel_radius_dp(),
            MIN_GUARD_ORIGIN_CANCEL_RADIUS_DP
        );
        assert_eq!(clamped.destructive_hold_ms(), MIN_GUARD_DESTRUCTIVE_HOLD_MS);
        assert_eq!(
            clamped.destructive_chain_hold_ms(),
            MIN_GUARD_DESTRUCTIVE_CHAIN_HOLD_MS
        );
        assert_eq!(clamped.mutating_dwell_ms(), MIN_GUARD_TARGET_DWELL_MS);
        assert_eq!(clamped.mutating_chain_dwell_ms(), MIN_GUARD_TARGET_DWELL_MS);
        assert_eq!(clamped.reversible_dwell_ms(), MIN_GUARD_TARGET_DWELL_MS);
        assert_eq!(
            clamped.reversible_chain_dwell_ms(),
            MIN_GUARD_TARGET_DWELL_MS
        );

        let tampered_json = r#"{
            "drag_start_dp": 0.0,
            "reorder_drag_start_dp": 0.0,
            "double_click_guard_ms": 0,
            "double_click_early_unlock_dp": 0.0,
            "min_intent_ms": 0,
            "reorder_min_intent_ms": 0,
            "min_intent_distance_dp": 0.0,
            "origin_cancel_radius_dp": 0.0,
            "chain_window_ms": 0,
            "destructive_hold_ms": 0,
            "destructive_chain_hold_ms": 0,
            "mutating_dwell_ms": 0,
            "mutating_chain_dwell_ms": 0,
            "reversible_dwell_ms": 0,
            "reversible_chain_dwell_ms": 0,
            "external_mutating_dwell_ms": 0,
            "external_reversible_dwell_ms": 0
        }"#;
        let deserialized: DragGuardConfig =
            serde_json::from_str(tampered_json).expect("must deserialize tampered config");
        assert_eq!(deserialized.drag_start_dp(), MIN_GUARD_DRAG_START_DP);
        assert_eq!(deserialized.min_intent_ms(), MIN_GUARD_INTENT_MS);
        assert_eq!(deserialized.reorder_min_intent_ms(), MIN_GUARD_INTENT_MS);
        assert_eq!(
            deserialized.destructive_hold_ms(),
            MIN_GUARD_DESTRUCTIVE_HOLD_MS
        );
        assert_eq!(deserialized.mutating_dwell_ms(), MIN_GUARD_TARGET_DWELL_MS);
        assert_eq!(
            deserialized.reversible_dwell_ms(),
            MIN_GUARD_TARGET_DWELL_MS
        );

        let strict = DragGuardConfig::from_preset(DragGuardPreset::Strict);
        let standard = DragGuardConfig::from_preset(DragGuardPreset::Standard);
        let relaxed = DragGuardConfig::from_preset(DragGuardPreset::Relaxed);
        assert!(strict.enabled());
        assert!(standard.enabled());
        assert!(relaxed.enabled());
        assert_eq!(relaxed.min_intent_ms(), 140);
        assert_eq!(relaxed.mutating_dwell_ms(), 80);
        assert_eq!(relaxed.mutating_chain_dwell_ms(), 50);
        assert_eq!(standard.min_intent_ms(), 280);
        assert_eq!(standard.mutating_dwell_ms(), 220);
        assert_eq!(standard.mutating_chain_dwell_ms(), 140);
        assert_eq!(strict.min_intent_ms(), 360);
        assert_eq!(strict.mutating_dwell_ms(), 300);
        assert_eq!(strict.mutating_chain_dwell_ms(), 180);
        assert!(strict.min_intent_ms() > standard.min_intent_ms());
        assert!(standard.min_intent_ms() > relaxed.min_intent_ms());
        assert!(strict.mutating_dwell_ms() > standard.mutating_dwell_ms());
        assert!(standard.mutating_dwell_ms() > relaxed.mutating_dwell_ms());
        assert!(strict.mutating_chain_dwell_ms() > standard.mutating_chain_dwell_ms());
        assert!(standard.mutating_chain_dwell_ms() > relaxed.mutating_chain_dwell_ms());
        let roundtrip: DragGuardConfig =
            serde_json::from_str(&serde_json::to_string(&standard).expect("serialize"))
                .expect("deserialize");
        assert_eq!(roundtrip, standard);
    }

    #[test]
    fn disabled_config_skips_timing_and_distance_gates_but_preserves_safety_invariants() {
        let mut guard = DragGuardSession::with_config(DragGuardConfig::disabled());
        let src_item = DropTargetId::new(11);
        let src_container = DropTargetId::new(12);
        let other = DropTargetId::new(13);
        let accept_destructive = accept(DropEffect::Move, DropSafetyClass::Destructive);

        assert_eq!(
            guard.begin_pointer_down(
                DragGuardProfile::DataPayload,
                [100.0, 100.0],
                1_000,
                1,
                Some(src_item),
                Some(src_container),
            ),
            DragGuardPhase::Armed
        );
        assert_eq!(guard.visual_state(1_000), Some(DragGuardVisualState::Armed));
        guard.update_hover(Some(other), &accept_destructive, 1_000);
        assert_eq!(guard.current_required_dwell_ms(), Some(0));
        let grant = guard
            .evaluate_release([101.0, 100.0], Some(other), &accept_destructive, 1_001)
            .into_grant()
            .expect("disabled guard must still issue DropCommitGrant");
        assert_eq!(grant.target_id(), other);
        assert_eq!(grant.effective_safety(), DropSafetyClass::Destructive);

        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [100.0, 100.0],
            2_000,
            1,
            Some(src_item),
            Some(src_container),
        );
        assert_eq!(
            guard.evaluate_release([120.0, 100.0], Some(src_item), &accept_destructive, 2_001),
            DropCommitVerdict::Cancel(DragGuardCancelReason::SelfDrop)
        );

        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [100.0, 100.0],
            3_000,
            1,
            Some(src_item),
            Some(src_container),
        );
        assert_eq!(
            guard.evaluate_release(
                [120.0, 100.0],
                Some(src_container),
                &accept_destructive,
                3_001
            ),
            DropCommitVerdict::Cancel(DragGuardCancelReason::SelfDrop)
        );

        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [100.0, 100.0],
            4_000,
            1,
            Some(src_item),
            Some(src_container),
        );
        assert_eq!(
            guard.evaluate_release([120.0, 100.0], None, &accept_destructive, 4_001),
            DropCommitVerdict::Cancel(DragGuardCancelReason::TargetRejected)
        );

        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [100.0, 100.0],
            5_000,
            1,
            Some(src_item),
            Some(src_container),
        );
        assert_eq!(
            guard.evaluate_release(
                [120.0, 100.0],
                Some(other),
                &DropResponse::Reject {
                    reason: "unsupported".to_owned()
                },
                5_001
            ),
            DropCommitVerdict::Cancel(DragGuardCancelReason::TargetRejected)
        );

        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [100.0, 100.0],
            6_000,
            1,
            Some(src_item),
            Some(src_container),
        );
        assert_eq!(guard.cancel(), DragGuardCancelReason::ExplicitCancel);
        assert_eq!(guard.phase(), DragGuardPhase::Idle);
        assert_eq!(
            guard.evaluate_release([120.0, 100.0], Some(other), &accept_destructive, 6_001),
            DropCommitVerdict::Cancel(DragGuardCancelReason::NotDragging)
        );

        let mut mid = DragGuardSession::new();
        assert_eq!(
            mid.begin_pointer_down(
                DragGuardProfile::DataPayload,
                [0.0, 0.0],
                7_000,
                1,
                None,
                None,
            ),
            DragGuardPhase::Pending
        );
        mid.set_config(DragGuardConfig::disabled());
        assert_eq!(mid.phase(), DragGuardPhase::Armed);
        assert!(
            mid.evaluate_release([1.0, 0.0], Some(other), &accept_destructive, 7_001)
                .is_commit()
        );
    }

    #[test]
    fn enabled_roundtrip_preserves_preset_and_custom_tuning_losslessly() {
        let custom = DragGuardConfig::from_preset(DragGuardPreset::Strict)
            .with_drag_start_dp(12.5)
            .with_intent_guard(420, 26.0)
            .with_mutating_dwell_ms(340, 210);
        let disabled = custom.with_enabled(false);
        assert!(!disabled.enabled());
        assert_eq!(disabled.drag_start_dp(), 12.5);
        assert_eq!(disabled.min_intent_ms(), 420);
        assert_eq!(disabled.mutating_dwell_ms(), 340);
        assert_eq!(disabled.mutating_chain_dwell_ms(), 210);

        let reenabled = disabled.with_enabled(true);
        assert_eq!(reenabled, custom);
        assert!(reenabled.enabled());
    }

    #[test]
    fn legacy_json_without_enabled_defaults_to_true_and_clamps_invalid_values() {
        let legacy_json = r#"{
            "drag_start_dp": 2.0,
            "min_intent_ms": 50,
            "mutating_dwell_ms": 10
        }"#;
        let parsed: DragGuardConfig =
            serde_json::from_str(legacy_json).expect("must deserialize legacy json");
        assert!(parsed.enabled());
        assert_eq!(parsed.drag_start_dp(), MIN_GUARD_DRAG_START_DP);
        assert_eq!(parsed.min_intent_ms(), MIN_GUARD_INTENT_MS);
        assert_eq!(parsed.mutating_dwell_ms(), MIN_GUARD_TARGET_DWELL_MS);

        let explicit_false_json = r#"{
            "enabled": false,
            "drag_start_dp": 0.0,
            "min_intent_ms": 0,
            "mutating_dwell_ms": 0
        }"#;
        let parsed_disabled: DragGuardConfig =
            serde_json::from_str(explicit_false_json).expect("must deserialize disabled json");
        assert!(!parsed_disabled.enabled());
        assert_eq!(parsed_disabled.drag_start_dp(), MIN_GUARD_DRAG_START_DP);
        assert_eq!(parsed_disabled.min_intent_ms(), MIN_GUARD_INTENT_MS);
        assert_eq!(
            parsed_disabled.mutating_dwell_ms(),
            MIN_GUARD_TARGET_DWELL_MS
        );

        let inf_nan = DragGuardConfig::default()
            .with_drag_start_dp(f64::INFINITY)
            .with_origin_cancel_radius_dp(f64::NEG_INFINITY)
            .with_double_click_guard(100, f64::NAN);
        assert!(inf_nan.drag_start_dp().is_finite());
        assert!(inf_nan.origin_cancel_radius_dp().is_finite());
        assert!(inf_nan.double_click_early_unlock_dp().is_finite());
        assert!(inf_nan.drag_start_dp() >= MIN_GUARD_DRAG_START_DP);
        assert!(inf_nan.origin_cancel_radius_dp() >= MIN_GUARD_ORIGIN_CANCEL_RADIUS_DP);
        assert!(inf_nan.double_click_early_unlock_dp() >= MIN_GUARD_DOUBLE_CLICK_EARLY_UNLOCK_DP);
    }
}
