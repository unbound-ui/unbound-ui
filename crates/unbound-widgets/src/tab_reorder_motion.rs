use unbound_anim::{MotionCategory, MotionPolicy, Spring};

pub const DEFAULT_TAB_REORDER_STIFFNESS: f32 = 420.0;
pub const DEFAULT_TAB_REORDER_REST_THRESHOLD: f32 = 0.25;
pub const DEFAULT_TAB_REORDER_REST_VELOCITY: f32 = 1.0;
pub const DEFAULT_TAB_REORDER_MAX_OFFSET: f32 = 640.0;
pub const DEFAULT_TAB_REORDER_MIN_TRIGGER_DELTA: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabReorderMotionConfig {
    pub stiffness: f32,
    pub rest_threshold: f32,
    pub rest_velocity: f32,
    pub max_offset: f32,
    pub min_trigger_delta: f32,
}

impl Default for TabReorderMotionConfig {
    fn default() -> Self {
        Self {
            stiffness: DEFAULT_TAB_REORDER_STIFFNESS,
            rest_threshold: DEFAULT_TAB_REORDER_REST_THRESHOLD,
            rest_velocity: DEFAULT_TAB_REORDER_REST_VELOCITY,
            max_offset: DEFAULT_TAB_REORDER_MAX_OFFSET,
            min_trigger_delta: DEFAULT_TAB_REORDER_MIN_TRIGGER_DELTA,
        }
    }
}

impl TabReorderMotionConfig {
    #[must_use]
    pub fn sanitized(self) -> Self {
        Self {
            stiffness: if self.stiffness.is_finite() && self.stiffness > 0.0 {
                self.stiffness.clamp(40.0, 4000.0)
            } else {
                DEFAULT_TAB_REORDER_STIFFNESS
            },
            rest_threshold: if self.rest_threshold.is_finite() && self.rest_threshold > 0.0 {
                self.rest_threshold.clamp(0.01, 4.0)
            } else {
                DEFAULT_TAB_REORDER_REST_THRESHOLD
            },
            rest_velocity: if self.rest_velocity.is_finite() && self.rest_velocity > 0.0 {
                self.rest_velocity.clamp(0.05, 50.0)
            } else {
                DEFAULT_TAB_REORDER_REST_VELOCITY
            },
            max_offset: if self.max_offset.is_finite() && self.max_offset > 0.0 {
                self.max_offset.clamp(32.0, 4096.0)
            } else {
                DEFAULT_TAB_REORDER_MAX_OFFSET
            },
            min_trigger_delta: if self.min_trigger_delta.is_finite()
                && self.min_trigger_delta >= 0.0
            {
                self.min_trigger_delta.clamp(0.0, 16.0)
            } else {
                DEFAULT_TAB_REORDER_MIN_TRIGGER_DELTA
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct TabSlotMotion {
    id: u64,
    last_pos: f32,
    spring: Spring,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TabReorderMotionState {
    config: TabReorderMotionConfig,
    slots: Vec<TabSlotMotion>,
    last_order: Vec<u64>,
    initialized: bool,
}

impl Default for TabReorderMotionState {
    fn default() -> Self {
        Self::new()
    }
}

impl TabReorderMotionState {
    #[must_use]
    pub fn new() -> Self {
        Self::with_config(TabReorderMotionConfig::default())
    }

    #[must_use]
    pub fn with_config(config: TabReorderMotionConfig) -> Self {
        Self {
            config: config.sanitized(),
            slots: Vec::new(),
            last_order: Vec::new(),
            initialized: false,
        }
    }

    #[must_use]
    pub const fn config(&self) -> TabReorderMotionConfig {
        self.config
    }

    fn make_spring(&self) -> Spring {
        let mut spring = Spring::critically_damped(self.config.stiffness, 0.0);
        spring.rest_threshold = self.config.rest_threshold;
        spring.rest_velocity = self.config.rest_velocity;
        spring
    }

    pub fn sync_layout(
        &mut self,
        slots: &[(u64, f32)],
        dragged_id: Option<u64>,
        policy: MotionPolicy,
    ) {
        if slots.is_empty() {
            self.clear();
            return;
        }

        let should_snap = policy.should_snap_for(MotionCategory::Movement, false);
        let order_changed = !self.initialized
            || self.last_order.len() != slots.len()
            || self
                .last_order
                .iter()
                .zip(slots.iter())
                .any(|(&prev_id, &(id, _))| prev_id != id);

        let cfg = self.config;
        let mut next_slots = Vec::with_capacity(slots.len());

        for &(id, new_pos) in slots {
            let clean_pos = if new_pos.is_finite() { new_pos } else { 0.0 };
            if let Some(mut existing) = self.slots.iter().find(|s| s.id == id).cloned() {
                if should_snap || dragged_id == Some(id) {
                    existing.spring.snap_to(0.0);
                } else if order_changed && self.initialized {
                    let delta = existing.last_pos - clean_pos;
                    if delta.is_finite() && delta.abs() >= cfg.min_trigger_delta {
                        let next_offset =
                            (existing.spring.value + delta).clamp(-cfg.max_offset, cfg.max_offset);
                        existing.spring.value = next_offset;
                        existing.spring.set_target(0.0);
                    }
                }
                existing.last_pos = clean_pos;
                next_slots.push(existing);
            } else {
                next_slots.push(TabSlotMotion {
                    id,
                    last_pos: clean_pos,
                    spring: self.make_spring(),
                });
            }
        }

        self.slots = next_slots;
        self.last_order.clear();
        self.last_order.extend(slots.iter().map(|&(id, _)| id));
        self.initialized = true;
    }

    pub fn step(&mut self, dt: f32, policy: MotionPolicy) -> bool {
        let mut any_moving = false;
        for slot in &mut self.slots {
            if !slot.spring.is_settled()
                && slot
                    .spring
                    .step_with_category(dt, policy, MotionCategory::Movement)
            {
                any_moving = true;
            }
        }
        any_moving
    }

    #[must_use]
    pub fn offset_for(&self, id: u64) -> f32 {
        self.slots.iter().find(|s| s.id == id).map_or(0.0, |s| {
            if s.spring.is_settled() || s.spring.value.abs() < 0.01 {
                0.0
            } else {
                s.spring.value
            }
        })
    }

    #[must_use]
    pub fn offsets_for_ids(&self, ids: &[u64]) -> Vec<f32> {
        if !self.is_animating() {
            return Vec::new();
        }
        ids.iter().map(|&id| self.offset_for(id)).collect()
    }

    #[must_use]
    pub fn is_animating(&self) -> bool {
        self.slots.iter().any(|s| !s.spring.is_settled())
    }

    pub fn snap_all(&mut self) {
        for slot in &mut self.slots {
            slot.spring.snap_to(0.0);
        }
    }

    pub fn clear(&mut self) {
        self.slots.clear();
        self.last_order.clear();
        self.initialized = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initial_sync_produces_zero_offsets() {
        let mut motion = TabReorderMotionState::new();
        motion.sync_layout(
            &[(1, 0.0), (2, 120.0), (3, 240.0)],
            None,
            MotionPolicy::normal(),
        );
        assert!(!motion.is_animating());
        assert_eq!(motion.offset_for(1), 0.0);
        assert_eq!(motion.offset_for(2), 0.0);
        assert_eq!(motion.offset_for(3), 0.0);
        assert!(motion.offsets_for_ids(&[1, 2, 3]).is_empty());
    }

    #[test]
    fn reorder_injects_flip_delta_and_converges_without_overshoot() {
        let mut motion = TabReorderMotionState::new();
        let policy = MotionPolicy::normal();
        motion.sync_layout(&[(1, 0.0), (2, 120.0), (3, 240.0)], None, policy);
        motion.sync_layout(&[(1, 0.0), (3, 120.0), (2, 240.0)], None, policy);

        assert!(motion.is_animating());
        assert_eq!(motion.offset_for(1), 0.0);
        assert!((motion.offset_for(3) - 120.0).abs() < 0.01);
        assert!((motion.offset_for(2) + 120.0).abs() < 0.01);

        let mut prev_3 = motion.offset_for(3);
        let mut prev_2 = motion.offset_for(2);
        for _ in 0..120 {
            motion.step(1.0 / 60.0, policy);
            let cur_3 = motion.offset_for(3);
            let cur_2 = motion.offset_for(2);
            assert!(cur_3 >= -0.01 && cur_3 <= prev_3 + 0.01);
            assert!(cur_2 <= 0.01 && cur_2 >= prev_2 - 0.01);
            prev_3 = cur_3;
            prev_2 = cur_2;
        }
        assert!(!motion.is_animating());
        assert_eq!(motion.offset_for(3), 0.0);
        assert_eq!(motion.offset_for(2), 0.0);
    }

    #[test]
    fn mid_flight_retarget_preserves_continuity_on_reversal() {
        let mut motion = TabReorderMotionState::new();
        let policy = MotionPolicy::normal();
        motion.sync_layout(&[(1, 0.0), (2, 100.0)], None, policy);
        motion.sync_layout(&[(2, 0.0), (1, 100.0)], None, policy);

        for _ in 0..4 {
            motion.step(1.0 / 60.0, policy);
        }
        let visual_pos_1_before = 100.0 + motion.offset_for(1);
        assert!(visual_pos_1_before > 0.0 && visual_pos_1_before < 100.0);

        motion.sync_layout(&[(1, 0.0), (2, 100.0)], None, policy);
        let visual_pos_1_after = 0.0 + motion.offset_for(1);
        assert!((visual_pos_1_after - visual_pos_1_before).abs() < 0.05);
    }

    #[test]
    fn reduced_motion_snaps_immediately() {
        let mut motion = TabReorderMotionState::new();
        motion.sync_layout(&[(1, 0.0), (2, 120.0)], None, MotionPolicy::reduced());
        motion.sync_layout(&[(2, 0.0), (1, 120.0)], None, MotionPolicy::reduced());

        assert!(!motion.is_animating());
        assert_eq!(motion.offset_for(1), 0.0);
        assert_eq!(motion.offset_for(2), 0.0);
    }

    #[test]
    fn dragged_tab_snaps_while_siblings_animate() {
        let mut motion = TabReorderMotionState::new();
        let policy = MotionPolicy::normal();
        motion.sync_layout(&[(1, 0.0), (2, 120.0), (3, 240.0)], None, policy);
        motion.sync_layout(&[(1, 0.0), (3, 120.0), (2, 240.0)], Some(3), policy);
        assert_eq!(motion.offset_for(3), 0.0);
        assert!((motion.offset_for(2) + 120.0).abs() < 0.01);
        assert!(motion.is_animating());
    }

    #[test]
    fn resize_without_order_change_does_not_trigger_flip() {
        let mut motion = TabReorderMotionState::new();
        let policy = MotionPolicy::normal();
        motion.sync_layout(&[(1, 0.0), (2, 150.0), (3, 300.0)], None, policy);
        motion.sync_layout(&[(1, 0.0), (2, 120.0), (3, 240.0)], None, policy);
        assert!(!motion.is_animating());
        assert_eq!(motion.offset_for(1), 0.0);
        assert_eq!(motion.offset_for(2), 0.0);
        assert_eq!(motion.offset_for(3), 0.0);
    }

    #[test]
    fn removed_tabs_are_pruned_and_remaining_siblings_glide() {
        let mut motion = TabReorderMotionState::new();
        let policy = MotionPolicy::normal();
        motion.sync_layout(&[(1, 0.0), (2, 100.0), (3, 200.0)], None, policy);
        motion.sync_layout(&[(1, 0.0), (3, 100.0)], None, policy);
        assert_eq!(motion.offset_for(2), 0.0);
        assert!((motion.offset_for(3) - 100.0).abs() < 0.01);
        assert_eq!(motion.offsets_for_ids(&[1, 3]).len(), 2);
    }
}
