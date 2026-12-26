use std::collections::HashMap;

use unbound_math::{Affine2, Rect, Vec2};

use crate::tokens::{EasingToken, MotionCategory, MotionPolicy, MotionToken};

pub const MAX_ANIMATED_ITEMS: usize = 96;

pub const MAX_STAGGER_SECS: f32 = 0.030;

pub const ENTER_INITIAL_SCALE: f32 = 0.94;

pub const EXIT_TARGET_SCALE: f32 = 0.94;

pub const OFFSCREEN_SLIDE_DISTANCE_DP: f32 = 28.0;

const GEOMETRY_EPSILON_DP: f32 = 0.5;

const SCALE_EPSILON: f32 = 1e-3;

const VELOCITY_EPSILON: f32 = 1e-3;

const MAX_CHANNEL_VELOCITY: f32 = 12_000.0;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum LayoutTransitionAxis {
    #[default]
    Vertical,
    Horizontal,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum LayoutEnterHint {
    #[default]
    Auto,
    New,
    OffscreenFromStart,
    OffscreenFromEnd,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct LayoutTransitionOptions {
    pub axis: LayoutTransitionAxis,
    pub max_animated_items: usize,
    pub stagger_step_secs: f32,
    pub max_stagger_secs: f32,
    pub offscreen_slide_dp: f32,
    pub enable_enter: bool,
    pub enable_exit: bool,
    pub enable_size_interpolation: bool,
}

impl Default for LayoutTransitionOptions {
    fn default() -> Self {
        Self {
            axis: LayoutTransitionAxis::Vertical,
            max_animated_items: MAX_ANIMATED_ITEMS,
            stagger_step_secs: 0.0,
            max_stagger_secs: 0.0,
            offscreen_slide_dp: OFFSCREEN_SLIDE_DISTANCE_DP,
            enable_enter: true,
            enable_exit: true,
            enable_size_interpolation: false,
        }
    }
}

impl LayoutTransitionOptions {
    #[must_use]
    pub const fn effective_max_items(self) -> usize {
        if self.max_animated_items > MAX_ANIMATED_ITEMS {
            MAX_ANIMATED_ITEMS
        } else {
            self.max_animated_items
        }
    }

    #[must_use]
    pub fn effective_max_stagger_secs(self) -> f32 {
        if self.max_stagger_secs.is_finite() {
            self.max_stagger_secs.clamp(0.0, MAX_STAGGER_SECS)
        } else {
            0.0
        }
    }

    #[must_use]
    pub fn effective_stagger_step_secs(self) -> f32 {
        if self.stagger_step_secs.is_finite() && self.stagger_step_secs > 0.0 {
            self.stagger_step_secs
        } else {
            0.0
        }
    }

    #[must_use]
    pub fn effective_offscreen_slide_dp(self) -> f32 {
        if self.offscreen_slide_dp.is_finite() && self.offscreen_slide_dp > 0.0 {
            self.offscreen_slide_dp
        } else {
            0.0
        }
    }

    #[must_use]
    pub fn stagger_delay_for_rank(self, rank: usize) -> f32 {
        let step = self.effective_stagger_step_secs();
        let max_stagger = self.effective_max_stagger_secs();
        if step <= 0.0 || max_stagger <= 0.0 {
            return 0.0;
        }
        (rank as f32 * step).min(max_stagger)
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct LayoutItemSnapshot {
    pub key: u64,
    pub rect: Rect,
    pub visible: bool,
    pub enter_hint: LayoutEnterHint,
}

impl LayoutItemSnapshot {
    #[must_use]
    pub const fn new(key: u64, rect: Rect, visible: bool) -> Self {
        Self {
            key,
            rect,
            visible,
            enter_hint: LayoutEnterHint::Auto,
        }
    }

    #[must_use]
    pub const fn with_enter_hint(mut self, enter_hint: LayoutEnterHint) -> Self {
        self.enter_hint = enter_hint;
        self
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum LayoutTransitionKind {
    Reorder,
    EnterNew,
    EnterOffscreen,
    Exit,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct LayoutItemTransform {
    pub offset_x: f32,
    pub offset_y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub opacity: f32,
}

impl Default for LayoutItemTransform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl LayoutItemTransform {
    pub const IDENTITY: Self = Self {
        offset_x: 0.0,
        offset_y: 0.0,
        scale_x: 1.0,
        scale_y: 1.0,
        opacity: 1.0,
    };

    #[must_use]
    pub fn is_identity(self) -> bool {
        self.offset_x.abs() <= 1e-3
            && self.offset_y.abs() <= 1e-3
            && (self.scale_x - 1.0).abs() <= 1e-4
            && (self.scale_y - 1.0).abs() <= 1e-4
            && (self.opacity - 1.0).abs() <= 1e-4
    }

    #[must_use]
    pub fn is_spatial_identity(self) -> bool {
        self.offset_x.abs() <= 1e-3
            && self.offset_y.abs() <= 1e-3
            && (self.scale_x - 1.0).abs() <= 1e-4
            && (self.scale_y - 1.0).abs() <= 1e-4
    }

    #[must_use]
    pub fn to_affine_around_rect(self, target_rect: Rect) -> Affine2 {
        Affine2::around(
            target_rect.origin,
            Vec2::new(self.scale_x, self.scale_y),
            0.0,
            Vec2::new(self.offset_x, self.offset_y),
        )
    }

    #[must_use]
    pub fn visual_rect(self, target_rect: Rect) -> Rect {
        Rect::new(
            target_rect.origin.x + self.offset_x,
            target_rect.origin.y + self.offset_y,
            (target_rect.size.x * self.scale_x).max(0.0),
            (target_rect.size.y * self.scale_y).max(0.0),
        )
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ExitingLayoutItem {
    pub key: u64,
    pub local_rect: Rect,
    pub transform: LayoutItemTransform,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct LayoutTransitionStepResult {
    pub active: bool,
    pub converged_this_frame: bool,
    pub any_changed: bool,
}

#[derive(Copy, Clone, Debug, PartialEq)]
struct ScalarChannel {
    start: f32,
    start_vel: f32,
}

#[inline]
fn is_finite_rect(rect: Rect) -> bool {
    rect.origin.x.is_finite()
        && rect.origin.y.is_finite()
        && rect.size.x.is_finite()
        && rect.size.y.is_finite()
}

impl ScalarChannel {
    #[inline]
    fn needs_easing_derivative(self) -> bool {
        self.start.is_finite()
            && self.start_vel.is_finite()
            && self.start != 0.0
            && self.start_vel.abs() <= VELOCITY_EPSILON
    }

    #[inline]
    fn sample_with_cached_easing(
        self,
        s: f32,
        duration: f32,
        eased: f32,
        de_ds: f32,
    ) -> (f32, f32) {
        if !self.start.is_finite()
            || !self.start_vel.is_finite()
            || !duration.is_finite()
            || duration <= 1e-6
            || (self.start == 0.0 && self.start_vel == 0.0)
        {
            return (0.0, 0.0);
        }
        if self.start_vel.abs() <= VELOCITY_EPSILON {
            let value = self.start * (1.0 - eased);
            let vel =
                (-self.start * de_ds / duration).clamp(-MAX_CHANNEL_VELOCITY, MAX_CHANNEL_VELOCITY);
            (value, vel)
        } else {
            let s2 = s * s;
            let s3 = s2 * s;
            let h00 = 2.0 * s3 - 3.0 * s2 + 1.0;
            let h10 = s3 - 2.0 * s2 + s;
            let value = h00 * self.start + h10 * (self.start_vel * duration);
            let dh00_ds = 6.0 * s2 - 6.0 * s;
            let dh10_ds = 3.0 * s2 - 4.0 * s + 1.0;
            let vel = ((dh00_ds * self.start) / duration + dh10_ds * self.start_vel)
                .clamp(-MAX_CHANNEL_VELOCITY, MAX_CHANNEL_VELOCITY);
            (value, vel)
        }
    }
}

#[derive(Copy, Clone, Debug)]
struct ActiveItemAnim {
    key: u64,
    kind: LayoutTransitionKind,
    target_rect: Rect,
    dx: ScalarChannel,
    dy: ScalarChannel,
    dsx: ScalarChannel,
    dsy: ScalarChannel,
    target_scale: f32,
    start_opacity: f32,
    target_opacity: f32,
    easing: EasingToken,
    delay: f32,
    duration: f32,
    elapsed: f32,
    current: LayoutItemTransform,
    vel_x: f32,
    vel_y: f32,
    vel_sx: f32,
    vel_sy: f32,
}

impl ActiveItemAnim {
    fn sample_at(&mut self) {
        let local_t = self.elapsed - self.delay;
        if local_t <= 0.0 {
            let sx = (self.target_scale + self.dsx.start).clamp(0.05, 8.0);
            let sy = (self.target_scale + self.dsy.start).clamp(0.05, 8.0);
            self.current = LayoutItemTransform {
                offset_x: self.dx.start,
                offset_y: self.dy.start,
                scale_x: sx,
                scale_y: sy,
                opacity: self.start_opacity.clamp(0.0, 1.0),
            };
            self.vel_x = self.dx.start_vel;
            self.vel_y = self.dy.start_vel;
            self.vel_sx = self.dsx.start_vel;
            self.vel_sy = self.dsy.start_vel;
            return;
        }
        if self.duration <= 1e-6 || local_t >= self.duration {
            let final_offset_x = if self.kind == LayoutTransitionKind::Exit {
                self.target_rect.size.x * (1.0 - self.target_scale) * 0.5
            } else {
                0.0
            };
            let final_offset_y = if self.kind == LayoutTransitionKind::Exit {
                self.target_rect.size.y * (1.0 - self.target_scale) * 0.5
            } else {
                0.0
            };
            self.current = LayoutItemTransform {
                offset_x: final_offset_x,
                offset_y: final_offset_y,
                scale_x: self.target_scale,
                scale_y: self.target_scale,
                opacity: self.target_opacity.clamp(0.0, 1.0),
            };
            self.vel_x = 0.0;
            self.vel_y = 0.0;
            self.vel_sx = 0.0;
            self.vel_sy = 0.0;
            return;
        }

        let u = (local_t / self.duration).clamp(0.0, 1.0);
        let e = self.easing.sample(u);
        let opacity =
            (self.start_opacity + (self.target_opacity - self.start_opacity) * e).clamp(0.0, 1.0);

        if self.kind == LayoutTransitionKind::Exit {
            let s = (1.0 + (self.target_scale - 1.0) * e).clamp(0.05, 8.0);
            let ox = self.target_rect.size.x * (1.0 - s) * 0.5;
            let oy = self.target_rect.size.y * (1.0 - s) * 0.5;
            self.current = LayoutItemTransform {
                offset_x: ox,
                offset_y: oy,
                scale_x: s,
                scale_y: s,
                opacity,
            };
            self.vel_x = 0.0;
            self.vel_y = 0.0;
            self.vel_sx = 0.0;
            self.vel_sy = 0.0;
            return;
        }

        let de_ds = if self.dx.needs_easing_derivative()
            || self.dy.needs_easing_derivative()
            || self.dsx.needs_easing_derivative()
            || self.dsy.needs_easing_derivative()
        {
            let du = 0.001_f32;
            let u0 = (u - du).max(0.0);
            let u1 = (u + du).min(1.0);
            (self.easing.sample(u1) - self.easing.sample(u0)) / (u1 - u0).max(1e-5)
        } else {
            0.0
        };
        let (ox, vx) = self
            .dx
            .sample_with_cached_easing(u, self.duration, e, de_ds);
        let (oy, vy) = self
            .dy
            .sample_with_cached_easing(u, self.duration, e, de_ds);
        let (dsx, vsx) = self
            .dsx
            .sample_with_cached_easing(u, self.duration, e, de_ds);
        let (dsy, vsy) = self
            .dsy
            .sample_with_cached_easing(u, self.duration, e, de_ds);
        self.current = LayoutItemTransform {
            offset_x: ox,
            offset_y: oy,
            scale_x: (self.target_scale + dsx).clamp(0.05, 8.0),
            scale_y: (self.target_scale + dsy).clamp(0.05, 8.0),
            opacity,
        };
        self.vel_x = vx;
        self.vel_y = vy;
        self.vel_sx = vsx;
        self.vel_sy = vsy;
    }

    #[inline]
    fn is_finished(&self) -> bool {
        self.duration <= 1e-6 || self.elapsed >= self.delay + self.duration
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
struct BaselineEntry {
    rect: Rect,
    visible: bool,
}

#[derive(Copy, Clone, Debug)]
struct CandidateTransition {
    key: u64,
    visible: bool,
    kind: LayoutTransitionKind,
    target_rect: Rect,
    start_dx: f32,
    start_dy: f32,
    start_dsx: f32,
    start_dsy: f32,
    vel_x: f32,
    vel_y: f32,
    vel_sx: f32,
    vel_sy: f32,
    start_opacity: f32,
    target_opacity: f32,
    target_scale: f32,
    token: MotionToken,
}

#[derive(Clone, Debug, Default)]
pub struct LayoutTransitionState {
    initialized: bool,
    baselines: HashMap<u64, BaselineEntry>,
    active_items: Vec<ActiveItemAnim>,
    exiting_items: Vec<ActiveItemAnim>,
    seen_scratch: HashMap<u64, usize>,
    candidates_scratch: Vec<CandidateTransition>,
}

impl LayoutTransitionState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn is_animating(&self) -> bool {
        !self.active_items.is_empty() || !self.exiting_items.is_empty()
    }

    #[must_use]
    pub fn active_item_count(&self) -> usize {
        self.active_items.len()
    }

    #[must_use]
    pub fn exiting_item_count(&self) -> usize {
        self.exiting_items.len()
    }

    #[must_use]
    pub fn total_animated_count(&self) -> usize {
        self.active_items.len() + self.exiting_items.len()
    }

    #[must_use]
    pub fn item_transform(&self, key: u64) -> Option<LayoutItemTransform> {
        self.active_items
            .iter()
            .find(|anim| anim.key == key)
            .map(|anim| anim.current)
    }

    #[must_use]
    pub fn item_transition_kind(&self, key: u64) -> Option<LayoutTransitionKind> {
        self.active_items
            .iter()
            .find(|anim| anim.key == key)
            .map(|anim| anim.kind)
    }

    #[must_use]
    pub fn item_velocity(&self, key: u64) -> Option<Vec2> {
        self.active_items
            .iter()
            .find(|anim| anim.key == key)
            .map(|anim| Vec2::new(anim.vel_x, anim.vel_y))
    }

    #[must_use]
    pub fn item_delay(&self, key: u64) -> Option<f32> {
        self.active_items
            .iter()
            .find(|anim| anim.key == key)
            .map(|anim| anim.delay)
    }

    #[must_use]
    pub fn contains_baseline_key(&self, key: u64) -> bool {
        self.baselines.contains_key(&key)
    }

    #[must_use]
    pub fn is_exiting_key(&self, key: u64) -> bool {
        self.exiting_items.iter().any(|anim| anim.key == key)
    }

    pub fn exiting_items(&self) -> impl Iterator<Item = ExitingLayoutItem> + '_ {
        self.exiting_items.iter().map(|anim| ExitingLayoutItem {
            key: anim.key,
            local_rect: anim.target_rect,
            transform: anim.current,
        })
    }

    pub fn snap_baseline(&mut self, items: &[LayoutItemSnapshot]) {
        self.initialized = true;
        self.active_items.clear();
        self.exiting_items.clear();
        self.baselines.clear();
        self.baselines.reserve(items.len());
        for item in items {
            self.baselines.insert(
                item.key,
                BaselineEntry {
                    rect: item.rect,
                    visible: item.visible,
                },
            );
        }
    }

    pub fn clear_active(&mut self) {
        self.active_items.clear();
        self.exiting_items.clear();
    }

    pub fn reconcile(
        &mut self,
        items: &[LayoutItemSnapshot],
        options: LayoutTransitionOptions,
        policy: MotionPolicy,
    ) {
        if !self.initialized || !policy.effective_enabled(MotionCategory::LayoutTransition) {
            self.snap_baseline(items);
            return;
        }

        let max_items = options.effective_max_items();
        if max_items == 0 {
            self.snap_baseline(items);
            return;
        }

        let reorder_secs = MotionToken::LayoutReorder.effective_secs(policy);
        let enter_secs = MotionToken::LayoutEnter.effective_secs(policy);
        let exit_secs = MotionToken::LayoutExit.effective_secs(policy);
        if reorder_secs <= 1e-6 && enter_secs <= 1e-6 && exit_secs <= 1e-6 {
            self.snap_baseline(items);
            return;
        }

        self.seen_scratch.clear();
        self.seen_scratch.reserve(items.len());
        for (idx, item) in items.iter().enumerate() {
            self.seen_scratch.insert(item.key, idx);
        }

        self.candidates_scratch.clear();
        let mut any_reconcile_change = false;

        for item in items {
            if !is_finite_rect(item.rect) {
                any_reconcile_change = true;
                continue;
            }
            if let Some(&prev) = self.baselines.get(&item.key) {
                if !is_finite_rect(prev.rect) {
                    any_reconcile_change = true;
                    continue;
                }
                let dx_base = prev.rect.origin.x - item.rect.origin.x;
                let dy_base = prev.rect.origin.y - item.rect.origin.y;
                let dw_base = (prev.rect.size.x - item.rect.size.x).abs();
                let dh_base = (prev.rect.size.y - item.rect.size.y).abs();
                let geom_changed = dx_base.abs() > GEOMETRY_EPSILON_DP
                    || dy_base.abs() > GEOMETRY_EPSILON_DP
                    || (options.enable_size_interpolation
                        && (dw_base > GEOMETRY_EPSILON_DP || dh_base > GEOMETRY_EPSILON_DP));

                if !prev.visible && item.visible && geom_changed && options.enable_enter {
                    any_reconcile_change = true;
                    let slide = options.effective_offscreen_slide_dp();
                    let (start_dx, start_dy) = match options.axis {
                        LayoutTransitionAxis::Vertical => {
                            let dir = if prev.rect.origin.y >= item.rect.origin.y {
                                1.0
                            } else {
                                -1.0
                            };
                            (0.0, dir * slide)
                        }
                        LayoutTransitionAxis::Horizontal => {
                            let dir = if prev.rect.origin.x >= item.rect.origin.x {
                                1.0
                            } else {
                                -1.0
                            };
                            (dir * slide, 0.0)
                        }
                    };
                    self.candidates_scratch.push(CandidateTransition {
                        key: item.key,
                        visible: true,
                        kind: LayoutTransitionKind::EnterOffscreen,
                        target_rect: item.rect,
                        start_dx,
                        start_dy,
                        start_dsx: 0.0,
                        start_dsy: 0.0,
                        vel_x: 0.0,
                        vel_y: 0.0,
                        vel_sx: 0.0,
                        vel_sy: 0.0,
                        start_opacity: 0.0,
                        target_opacity: 1.0,
                        target_scale: 1.0,
                        token: MotionToken::LayoutEnter,
                    });
                    continue;
                }

                if geom_changed && reorder_secs > 1e-6 {
                    any_reconcile_change = true;
                    let (visual_rect, vx, vy, vsx, vsy, cur_opacity) = if let Some(existing) =
                        self.active_items.iter().find(|a| a.key == item.key)
                    {
                        (
                            existing.current.visual_rect(existing.target_rect),
                            existing.vel_x,
                            existing.vel_y,
                            existing.vel_sx,
                            existing.vel_sy,
                            existing.current.opacity,
                        )
                    } else {
                        (prev.rect, 0.0, 0.0, 0.0, 0.0, 1.0)
                    };

                    let start_dx = visual_rect.origin.x - item.rect.origin.x;
                    let start_dy = visual_rect.origin.y - item.rect.origin.y;
                    let (start_dsx, start_dsy) = if options.enable_size_interpolation {
                        let sx = if item.rect.size.x > 1e-3 && visual_rect.size.x > 1e-3 {
                            (visual_rect.size.x / item.rect.size.x).clamp(0.1, 8.0)
                        } else {
                            1.0
                        };
                        let sy = if item.rect.size.y > 1e-3 && visual_rect.size.y > 1e-3 {
                            (visual_rect.size.y / item.rect.size.y).clamp(0.1, 8.0)
                        } else {
                            1.0
                        };
                        (
                            if (sx - 1.0).abs() > SCALE_EPSILON {
                                sx - 1.0
                            } else {
                                0.0
                            },
                            if (sy - 1.0).abs() > SCALE_EPSILON {
                                sy - 1.0
                            } else {
                                0.0
                            },
                        )
                    } else {
                        (0.0, 0.0)
                    };

                    self.candidates_scratch.push(CandidateTransition {
                        key: item.key,
                        visible: item.visible || prev.visible,
                        kind: LayoutTransitionKind::Reorder,
                        target_rect: item.rect,
                        start_dx,
                        start_dy,
                        start_dsx,
                        start_dsy,
                        vel_x: vx,
                        vel_y: vy,
                        vel_sx: vsx,
                        vel_sy: vsy,
                        start_opacity: cur_opacity,
                        target_opacity: 1.0,
                        target_scale: 1.0,
                        token: MotionToken::LayoutReorder,
                    });
                }
            } else {
                any_reconcile_change = true;
                if let Some(exit_pos) = self.exiting_items.iter().position(|e| e.key == item.key) {
                    let exiting = self.exiting_items.swap_remove(exit_pos);
                    if reorder_secs > 1e-6 {
                        let vis = exiting.current.visual_rect(exiting.target_rect);
                        let sx = if options.enable_size_interpolation
                            && item.rect.size.x > 1e-3
                            && vis.size.x > 1e-3
                        {
                            (vis.size.x / item.rect.size.x).clamp(0.1, 8.0)
                        } else {
                            1.0
                        };
                        let sy = if options.enable_size_interpolation
                            && item.rect.size.y > 1e-3
                            && vis.size.y > 1e-3
                        {
                            (vis.size.y / item.rect.size.y).clamp(0.1, 8.0)
                        } else {
                            1.0
                        };
                        self.candidates_scratch.push(CandidateTransition {
                            key: item.key,
                            visible: item.visible,
                            kind: LayoutTransitionKind::Reorder,
                            target_rect: item.rect,
                            start_dx: vis.origin.x - item.rect.origin.x,
                            start_dy: vis.origin.y - item.rect.origin.y,
                            start_dsx: sx - 1.0,
                            start_dsy: sy - 1.0,
                            vel_x: 0.0,
                            vel_y: 0.0,
                            vel_sx: 0.0,
                            vel_sy: 0.0,
                            start_opacity: exiting.current.opacity,
                            target_opacity: 1.0,
                            target_scale: 1.0,
                            token: MotionToken::LayoutReorder,
                        });
                    }
                } else if options.enable_enter && enter_secs > 1e-6 {
                    let slide = options.effective_offscreen_slide_dp();
                    let (kind, start_dx, start_dy, start_ds) = match item.enter_hint {
                        LayoutEnterHint::OffscreenFromStart => {
                            let (dx, dy) = match options.axis {
                                LayoutTransitionAxis::Vertical => (0.0, -slide),
                                LayoutTransitionAxis::Horizontal => (-slide, 0.0),
                            };
                            (LayoutTransitionKind::EnterOffscreen, dx, dy, 0.0)
                        }
                        LayoutEnterHint::OffscreenFromEnd => {
                            let (dx, dy) = match options.axis {
                                LayoutTransitionAxis::Vertical => (0.0, slide),
                                LayoutTransitionAxis::Horizontal => (slide, 0.0),
                            };
                            (LayoutTransitionKind::EnterOffscreen, dx, dy, 0.0)
                        }
                        LayoutEnterHint::Auto | LayoutEnterHint::New => {
                            let ds = ENTER_INITIAL_SCALE - 1.0;
                            let ox = item.rect.size.x * (1.0 - ENTER_INITIAL_SCALE) * 0.5;
                            let oy = item.rect.size.y * (1.0 - ENTER_INITIAL_SCALE) * 0.5;
                            (LayoutTransitionKind::EnterNew, ox, oy, ds)
                        }
                    };
                    self.candidates_scratch.push(CandidateTransition {
                        key: item.key,
                        visible: item.visible,
                        kind,
                        target_rect: item.rect,
                        start_dx,
                        start_dy,
                        start_dsx: start_ds,
                        start_dsy: start_ds,
                        vel_x: 0.0,
                        vel_y: 0.0,
                        vel_sx: 0.0,
                        vel_sy: 0.0,
                        start_opacity: 0.0,
                        target_opacity: 1.0,
                        target_scale: 1.0,
                        token: MotionToken::LayoutEnter,
                    });
                }
            }
        }

        for (&old_key, &old_entry) in &self.baselines {
            if !self.seen_scratch.contains_key(&old_key) {
                any_reconcile_change = true;
                if let Some(pos) = self.active_items.iter().position(|a| a.key == old_key) {
                    self.active_items.swap_remove(pos);
                }
                if options.enable_exit
                    && exit_secs > 1e-6
                    && old_entry.visible
                    && !self.exiting_items.iter().any(|e| e.key == old_key)
                {
                    self.candidates_scratch.push(CandidateTransition {
                        key: old_key,
                        visible: true,
                        kind: LayoutTransitionKind::Exit,
                        target_rect: old_entry.rect,
                        start_dx: 0.0,
                        start_dy: 0.0,
                        start_dsx: 1.0 - EXIT_TARGET_SCALE,
                        start_dsy: 1.0 - EXIT_TARGET_SCALE,
                        vel_x: 0.0,
                        vel_y: 0.0,
                        vel_sx: 0.0,
                        vel_sy: 0.0,
                        start_opacity: 1.0,
                        target_opacity: 0.0,
                        target_scale: EXIT_TARGET_SCALE,
                        token: MotionToken::LayoutExit,
                    });
                }
            }
        }

        if any_reconcile_change {
            self.baselines.clear();
            for item in items {
                self.baselines.insert(
                    item.key,
                    BaselineEntry {
                        rect: item.rect,
                        visible: item.visible,
                    },
                );
            }
        } else {
            for item in items {
                if let Some(entry) = self.baselines.get_mut(&item.key) {
                    entry.visible = item.visible;
                }
            }
            return;
        }

        if self.candidates_scratch.is_empty() {
            return;
        }

        self.candidates_scratch
            .sort_by_key(|c| if c.visible { 0u8 } else { 1u8 });

        if !self.active_items.is_empty() {
            for cand in &self.candidates_scratch {
                if let Some(pos) = self.active_items.iter().position(|a| a.key == cand.key) {
                    self.active_items.swap_remove(pos);
                }
            }
        }

        let remaining_budget = max_items.saturating_sub(self.total_animated_count());
        let batch_count = self.candidates_scratch.len().min(remaining_budget);

        for (rank, cand) in self.candidates_scratch.iter().take(batch_count).enumerate() {
            let duration = cand.token.effective_secs(policy);
            if duration <= 1e-6 {
                continue;
            }
            let delay = if cand.kind == LayoutTransitionKind::Exit {
                0.0
            } else {
                options.stagger_delay_for_rank(rank)
            };
            let mut anim = ActiveItemAnim {
                key: cand.key,
                kind: cand.kind,
                target_rect: cand.target_rect,
                dx: ScalarChannel {
                    start: cand.start_dx,
                    start_vel: cand.vel_x,
                },
                dy: ScalarChannel {
                    start: cand.start_dy,
                    start_vel: cand.vel_y,
                },
                dsx: ScalarChannel {
                    start: cand.start_dsx,
                    start_vel: cand.vel_sx,
                },
                dsy: ScalarChannel {
                    start: cand.start_dsy,
                    start_vel: cand.vel_sy,
                },
                target_scale: cand.target_scale,
                start_opacity: cand.start_opacity,
                target_opacity: cand.target_opacity,
                easing: cand.token.easing(),
                delay,
                duration,
                elapsed: 0.0,
                current: LayoutItemTransform::IDENTITY,
                vel_x: cand.vel_x,
                vel_y: cand.vel_y,
                vel_sx: cand.vel_sx,
                vel_sy: cand.vel_sy,
            };
            anim.sample_at();
            if cand.kind == LayoutTransitionKind::Exit {
                self.exiting_items.push(anim);
            } else {
                self.active_items.push(anim);
            }
        }
    }

    pub fn step(&mut self, dt_secs: f32, policy: MotionPolicy) -> LayoutTransitionStepResult {
        let was_active = self.is_animating();
        if !was_active {
            return LayoutTransitionStepResult::default();
        }

        if !policy.effective_enabled(MotionCategory::LayoutTransition) {
            self.active_items.clear();
            self.exiting_items.clear();
            return LayoutTransitionStepResult {
                active: false,
                converged_this_frame: true,
                any_changed: true,
            };
        }

        let dt = if dt_secs.is_finite() && dt_secs > 0.0 {
            dt_secs
        } else {
            return LayoutTransitionStepResult {
                active: true,
                converged_this_frame: false,
                any_changed: false,
            };
        };

        let mut i = 0;
        while i < self.active_items.len() {
            let anim = &mut self.active_items[i];
            anim.elapsed += dt;
            anim.sample_at();
            if anim.is_finished() {
                self.active_items.swap_remove(i);
            } else {
                i += 1;
            }
        }

        let mut j = 0;
        while j < self.exiting_items.len() {
            let anim = &mut self.exiting_items[j];
            anim.elapsed += dt;
            anim.sample_at();
            if anim.is_finished() {
                self.exiting_items.swap_remove(j);
            } else {
                j += 1;
            }
        }

        let still_active = self.is_animating();
        LayoutTransitionStepResult {
            active: still_active,
            converged_this_frame: !still_active,
            any_changed: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens::CategoryMotionPolicy;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::new(x, y, w, h)
    }

    #[test]
    fn first_mount_snaps_without_animating() {
        let mut st = LayoutTransitionState::new();
        let items = [
            LayoutItemSnapshot::new(1, rect(0.0, 0.0, 100.0, 40.0), true),
            LayoutItemSnapshot::new(2, rect(0.0, 48.0, 100.0, 40.0), true),
        ];
        st.reconcile(
            &items,
            LayoutTransitionOptions::default(),
            MotionPolicy::normal(),
        );
        assert!(!st.is_animating());
        assert_eq!(st.active_item_count(), 0);
        assert_eq!(st.exiting_item_count(), 0);
    }

    #[test]
    fn default_options_disable_size_interpolation_and_avoid_scale_distortion() {
        let default_opts = LayoutTransitionOptions::default();
        assert!(
            !default_opts.enable_size_interpolation,
            "LayoutTransitionOptions::default() must disable non-uniform size interpolation by default"
        );

        let mut st = LayoutTransitionState::new();
        let policy = MotionPolicy::normal();

        st.reconcile(
            &[LayoutItemSnapshot::new(
                1,
                rect(0.0, 0.0, 320.0, 64.0),
                true,
            )],
            default_opts,
            policy,
        );
        st.reconcile(
            &[LayoutItemSnapshot::new(
                1,
                rect(0.0, 0.0, 320.0, 220.0),
                true,
            )],
            default_opts,
            policy,
        );
        assert!(
            !st.is_animating(),
            "pure size growth must not trigger FLIP scale distortion under default options"
        );

        st.reconcile(
            &[LayoutItemSnapshot::new(
                1,
                rect(0.0, 120.0, 320.0, 96.0),
                true,
            )],
            default_opts,
            policy,
        );
        assert!(st.is_animating());
        let t0 = st
            .item_transform(1)
            .expect("position change should animate");
        assert!((t0.offset_y - (-120.0)).abs() < 1e-3);
        assert!((t0.scale_x - 1.0).abs() < 1e-4);
        assert!((t0.scale_y - 1.0).abs() < 1e-4);
    }

    #[test]
    fn position_and_non_uniform_size_flip_interpolates_and_settles() {
        let mut st = LayoutTransitionState::new();
        let policy = MotionPolicy::normal();
        let opts = LayoutTransitionOptions {
            enable_size_interpolation: true,
            ..LayoutTransitionOptions::default()
        };

        st.reconcile(
            &[LayoutItemSnapshot::new(
                1,
                rect(0.0, 0.0, 100.0, 40.0),
                true,
            )],
            opts,
            policy,
        );
        let last = rect(120.0, 80.0, 200.0, 80.0);
        st.reconcile(&[LayoutItemSnapshot::new(1, last, true)], opts, policy);
        assert!(st.is_animating());
        assert_eq!(
            st.item_transition_kind(1),
            Some(LayoutTransitionKind::Reorder)
        );

        let t0 = st.item_transform(1).expect("item 1 should animate");
        assert!((t0.offset_x - (-120.0)).abs() < 1e-3);
        assert!((t0.offset_y - (-80.0)).abs() < 1e-3);
        assert!((t0.scale_x - 0.5).abs() < 1e-3);
        assert!((t0.scale_y - 0.5).abs() < 1e-3);
        let vis0 = t0.visual_rect(last);
        assert!((vis0.origin.x - 0.0).abs() < 1e-3);
        assert!((vis0.origin.y - 0.0).abs() < 1e-3);
        assert!((vis0.size.x - 100.0).abs() < 1e-3);
        assert!((vis0.size.y - 40.0).abs() < 1e-3);

        let affine0 = t0.to_affine_around_rect(last);
        let mapped_tl = affine0.apply(last.origin);
        let mapped_br = affine0.apply(last.origin + last.size);
        assert!((mapped_tl.x - 0.0).abs() < 1e-3);
        assert!((mapped_tl.y - 0.0).abs() < 1e-3);
        assert!((mapped_br.x - 100.0).abs() < 1e-3);
        assert!((mapped_br.y - 40.0).abs() < 1e-3);

        let mid = st.step(0.09, policy);
        assert!(mid.active);
        assert!(!mid.converged_this_frame);
        assert!(mid.any_changed);
        let tm = st.item_transform(1).expect("mid-flight");
        assert!(tm.offset_x > -120.0 && tm.offset_x < 0.0);
        assert!(tm.scale_x > 0.5 && tm.scale_x < 1.0);

        let done = st.step(0.10, policy);
        assert!(!done.active);
        assert!(done.converged_this_frame);
        assert!(done.any_changed);
        assert!(!st.is_animating());

        let idle = st.step(0.016, policy);
        assert!(!idle.active);
        assert!(!idle.converged_this_frame);
        assert!(!idle.any_changed);
    }

    #[test]
    fn mid_flight_retarget_preserves_velocity_and_converges() {
        let mut st = LayoutTransitionState::new();
        let policy = MotionPolicy::normal();
        let opts = LayoutTransitionOptions::default();

        st.reconcile(
            &[LayoutItemSnapshot::new(
                7,
                rect(0.0, 0.0, 100.0, 40.0),
                true,
            )],
            opts,
            policy,
        );
        st.reconcile(
            &[LayoutItemSnapshot::new(
                7,
                rect(0.0, 200.0, 100.0, 40.0),
                true,
            )],
            opts,
            policy,
        );
        let _ = st.step(0.06, policy);
        let vis_before = st
            .item_transform(7)
            .expect("active")
            .visual_rect(rect(0.0, 200.0, 100.0, 40.0));
        let vel_before = st.item_velocity(7).expect("velocity");
        assert!(
            vel_before.y > 50.0,
            "expected positive downward velocity, got {}",
            vel_before.y
        );

        st.reconcile(
            &[LayoutItemSnapshot::new(
                7,
                rect(0.0, 0.0, 100.0, 40.0),
                true,
            )],
            opts,
            policy,
        );
        let t_retarget = st.item_transform(7).expect("retargeted");
        let vel_after = st.item_velocity(7).expect("retargeted velocity");
        assert!(
            (t_retarget.offset_y - vis_before.origin.y).abs() < 1e-2,
            "visual position jumped on retarget: {} vs {}",
            t_retarget.offset_y,
            vis_before.origin.y
        );
        assert!(
            (vel_after.y - vel_before.y).abs() < 1e-2,
            "velocity was not preserved on retarget: {} vs {}",
            vel_after.y,
            vel_before.y
        );

        let mut converged = false;
        for _ in 0..20 {
            let res = st.step(0.016, policy);
            if res.converged_this_frame {
                converged = true;
                break;
            }
        }
        assert!(converged, "retargeted animation must converge cleanly");
        assert!(!st.is_animating());
    }

    #[test]
    fn enter_new_offscreen_and_exit_ghost_curves_match_contract() {
        let mut st = LayoutTransitionState::new();
        let policy = MotionPolicy::normal();
        let opts = LayoutTransitionOptions::default();

        st.reconcile(
            &[
                LayoutItemSnapshot::new(1, rect(0.0, 0.0, 100.0, 40.0), true),
                LayoutItemSnapshot::new(2, rect(0.0, 400.0, 100.0, 40.0), false),
            ],
            opts,
            policy,
        );

        st.reconcile(
            &[
                LayoutItemSnapshot::new(2, rect(0.0, 0.0, 100.0, 40.0), true),
                LayoutItemSnapshot::new(3, rect(0.0, 48.0, 100.0, 40.0), true),
            ],
            opts,
            policy,
        );

        assert_eq!(
            st.item_transition_kind(2),
            Some(LayoutTransitionKind::EnterOffscreen)
        );
        let t2 = st.item_transform(2).expect("offscreen enter");
        assert!((t2.offset_y - OFFSCREEN_SLIDE_DISTANCE_DP).abs() < 1e-3);
        assert!((t2.opacity - 0.0).abs() < 1e-3);

        assert_eq!(
            st.item_transition_kind(3),
            Some(LayoutTransitionKind::EnterNew)
        );
        let t3 = st.item_transform(3).expect("new enter");
        assert!((t3.scale_x - ENTER_INITIAL_SCALE).abs() < 1e-3);
        assert!((t3.scale_y - ENTER_INITIAL_SCALE).abs() < 1e-3);
        assert!((t3.opacity - 0.0).abs() < 1e-3);

        let ghosts: Vec<_> = st.exiting_items().collect();
        assert_eq!(ghosts.len(), 1);
        assert_eq!(ghosts[0].key, 1);
        assert!((ghosts[0].transform.opacity - 1.0).abs() < 1e-3);
        assert!((ghosts[0].transform.scale_x - 1.0).abs() < 1e-3);

        let _ = st.step(0.06, policy);
        let ghosts_mid: Vec<_> = st.exiting_items().collect();
        assert_eq!(ghosts_mid.len(), 1);
        assert!(
            ghosts_mid[0].transform.scale_x < 1.0
                && ghosts_mid[0].transform.scale_x > EXIT_TARGET_SCALE
        );
        assert!(ghosts_mid[0].transform.opacity < 1.0 && ghosts_mid[0].transform.opacity > 0.0);

        let _ = st.step(0.07, policy);
        assert_eq!(st.exiting_item_count(), 0);
        assert!(st.is_animating());

        let done = st.step(0.06, policy);
        assert!(!done.active);
        assert!(done.converged_this_frame);
    }

    #[test]
    fn stagger_is_capped_at_30ms_and_defaults_to_zero() {
        let default_opts = LayoutTransitionOptions::default();
        assert_eq!(default_opts.stagger_delay_for_rank(0), 0.0);
        assert_eq!(default_opts.stagger_delay_for_rank(50), 0.0);

        let capped_opts = LayoutTransitionOptions {
            stagger_step_secs: 0.010,
            max_stagger_secs: 0.200,
            ..LayoutTransitionOptions::default()
        };
        assert!((capped_opts.effective_max_stagger_secs() - MAX_STAGGER_SECS).abs() < 1e-6);
        assert!((capped_opts.stagger_delay_for_rank(0) - 0.0).abs() < 1e-6);
        assert!((capped_opts.stagger_delay_for_rank(1) - 0.010).abs() < 1e-6);
        assert!((capped_opts.stagger_delay_for_rank(2) - 0.020).abs() < 1e-6);
        assert!((capped_opts.stagger_delay_for_rank(10) - MAX_STAGGER_SECS).abs() < 1e-6);
    }

    #[test]
    fn max_animated_items_96_prioritizes_viewport_visible_and_snaps_excess() {
        let mut st = LayoutTransitionState::new();
        let policy = MotionPolicy::normal();
        let opts = LayoutTransitionOptions::default();

        let first: Vec<_> = (0u64..140)
            .map(|i| LayoutItemSnapshot::new(i, rect(0.0, i as f32 * 40.0, 200.0, 36.0), i >= 60))
            .collect();
        st.reconcile(&first, opts, policy);

        let second: Vec<_> = (0u64..140)
            .map(|i| {
                LayoutItemSnapshot::new(i, rect(0.0, (139 - i) as f32 * 40.0, 200.0, 36.0), i >= 60)
            })
            .collect();
        st.reconcile(&second, opts, policy);

        assert_eq!(st.total_animated_count(), MAX_ANIMATED_ITEMS);
        for k in 60u64..140 {
            assert!(
                st.item_transform(k).is_some(),
                "visible item {k} must be prioritized within 96 budget"
            );
        }
        let animated_offscreen = (0u64..60)
            .filter(|&k| st.item_transform(k).is_some())
            .count();
        assert_eq!(animated_offscreen, MAX_ANIMATED_ITEMS - 80);
    }

    #[test]
    fn reduced_motion_and_disabled_category_snap_in_0ms() {
        let opts = LayoutTransitionOptions::default();
        let first = [LayoutItemSnapshot::new(
            1,
            rect(0.0, 0.0, 100.0, 40.0),
            true,
        )];
        let second = [LayoutItemSnapshot::new(
            1,
            rect(0.0, 100.0, 100.0, 40.0),
            true,
        )];

        let mut st_reduced = LayoutTransitionState::new();
        st_reduced.reconcile(&first, opts, MotionPolicy::reduced());
        st_reduced.reconcile(&second, opts, MotionPolicy::reduced());
        assert!(!st_reduced.is_animating());

        let mut cats = [CategoryMotionPolicy::normal(); 5];
        cats[MotionCategory::LayoutTransition.index()].enabled = false;
        let cat_disabled = MotionPolicy::with_categories(true, false, 1.0, cats);
        let mut st_cat = LayoutTransitionState::new();
        st_cat.reconcile(&first, opts, cat_disabled);
        st_cat.reconcile(&second, opts, cat_disabled);
        assert!(!st_cat.is_animating());

        let mut st_mid = LayoutTransitionState::new();
        st_mid.reconcile(&first, opts, MotionPolicy::normal());
        st_mid.reconcile(&second, opts, MotionPolicy::normal());
        assert!(st_mid.is_animating());
        let res = st_mid.step(0.016, cat_disabled);
        assert!(!res.active);
        assert!(res.converged_this_frame);
        assert!(!st_mid.is_animating());
    }

    #[test]
    fn snap_baseline_clears_active_and_ghosts() {
        let mut st = LayoutTransitionState::new();
        let policy = MotionPolicy::normal();
        let opts = LayoutTransitionOptions::default();

        st.reconcile(
            &[
                LayoutItemSnapshot::new(1, rect(0.0, 0.0, 100.0, 40.0), true),
                LayoutItemSnapshot::new(2, rect(0.0, 48.0, 100.0, 40.0), true),
            ],
            opts,
            policy,
        );
        st.reconcile(
            &[LayoutItemSnapshot::new(
                1,
                rect(0.0, 80.0, 100.0, 40.0),
                true,
            )],
            opts,
            policy,
        );
        assert!(st.is_animating());
        assert_eq!(st.exiting_item_count(), 1);

        st.snap_baseline(&[LayoutItemSnapshot::new(
            1,
            rect(0.0, 80.0, 100.0, 40.0),
            true,
        )]);
        assert!(!st.is_animating());
        assert_eq!(st.active_item_count(), 0);
        assert_eq!(st.exiting_item_count(), 0);
    }

    #[test]
    fn non_finite_rects_and_invalid_dt_do_not_corrupt_layout_transition() {
        let mut st = LayoutTransitionState::new();
        let opts = LayoutTransitionOptions::default();
        let policy = MotionPolicy::normal();

        st.reconcile(
            &[LayoutItemSnapshot::new(
                1,
                rect(0.0, 0.0, 100.0, 40.0),
                true,
            )],
            opts,
            policy,
        );
        st.reconcile(
            &[
                LayoutItemSnapshot::new(1, rect(0.0, 80.0, 100.0, 40.0), true),
                LayoutItemSnapshot::new(2, rect(f32::NAN, 0.0, 100.0, 40.0), true),
                LayoutItemSnapshot::new(3, rect(0.0, f32::INFINITY, 100.0, 40.0), true),
            ],
            opts,
            policy,
        );
        assert!(st.item_transform(1).is_some());
        assert!(st.item_transform(2).is_none());
        assert!(st.item_transform(3).is_none());

        for bad_dt in [-0.016_f32, 0.0, f32::NAN, f32::INFINITY] {
            let res = st.step(bad_dt, policy);
            assert!(res.active);
            assert!(!res.any_changed);
        }
        let tf = st.item_transform(1).expect("item 1 still active");
        assert!(tf.offset_x.is_finite() && tf.offset_y.is_finite());
    }
}
