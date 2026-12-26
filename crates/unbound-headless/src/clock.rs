use std::time::Instant;

pub const VIRTUAL_FRAME_DT_SECS: f32 = 1.0 / 60.0;

const STEP_EPSILON_SECS: f64 = 1e-6;

#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub enum ClockMode {
    #[default]
    Virtual,
    Wall,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ClockAdvanceReport {
    pub requested_ms: u64,
    pub steps: usize,
    pub frame_dt_secs: f32,
    pub total_secs: f64,
    pub now_ms: u64,
}

#[derive(Clone, Debug)]
pub struct TestClock {
    mode: ClockMode,
    frame_dt_secs: f32,
    time_scale: f32,
    virtual_elapsed_secs: f64,
    wall_origin: Option<Instant>,
    wall_last_sample: Option<Instant>,
}

impl Default for TestClock {
    fn default() -> Self {
        Self::virtual_default()
    }
}

impl TestClock {
    #[must_use]
    pub fn virtual_default() -> Self {
        Self::new(ClockMode::Virtual)
    }

    #[must_use]
    pub fn wall() -> Self {
        Self::new(ClockMode::Wall)
    }

    #[must_use]
    pub fn new(mode: ClockMode) -> Self {
        let (wall_origin, wall_last_sample) = match mode {
            ClockMode::Virtual => (None, None),
            ClockMode::Wall => {
                let now = Instant::now();
                (Some(now), Some(now))
            }
        };
        Self {
            mode,
            frame_dt_secs: VIRTUAL_FRAME_DT_SECS,
            time_scale: 1.0,
            virtual_elapsed_secs: 0.0,
            wall_origin,
            wall_last_sample,
        }
    }

    #[must_use]
    pub fn with_frame_dt(mut self, dt_secs: f32) -> Self {
        if dt_secs.is_finite() && dt_secs > 0.0 {
            self.frame_dt_secs = dt_secs;
        }
        self
    }

    #[must_use]
    pub fn with_time_scale(mut self, scale: f32) -> Self {
        self.set_time_scale(scale);
        self
    }

    pub fn set_time_scale(&mut self, scale: f32) {
        self.time_scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            0.0
        };
    }

    #[must_use]
    pub const fn time_scale(&self) -> f32 {
        self.time_scale
    }

    #[must_use]
    pub const fn mode(&self) -> ClockMode {
        self.mode
    }

    #[must_use]
    pub const fn frame_dt_secs(&self) -> f32 {
        self.frame_dt_secs
    }

    #[must_use]
    pub fn now_secs(&self) -> f64 {
        match self.mode {
            ClockMode::Virtual => self.virtual_elapsed_secs,
            ClockMode::Wall => self
                .wall_origin
                .map_or(0.0, |origin| origin.elapsed().as_secs_f64()),
        }
    }

    #[must_use]
    pub fn now_ms(&self) -> u64 {
        (self.now_secs() * 1000.0).round().max(0.0) as u64
    }

    pub fn advance_secs(&mut self, seconds: f64) {
        if self.mode != ClockMode::Virtual || !seconds.is_finite() || seconds < 0.0 {
            return;
        }
        let next = self.virtual_elapsed_secs + seconds;
        if next.is_finite() {
            self.virtual_elapsed_secs = next;
        }
    }

    pub fn sample_delta_secs(&mut self) -> f32 {
        match self.mode {
            ClockMode::Virtual => {
                let dt = self.frame_dt_secs;
                self.virtual_elapsed_secs += f64::from(dt);
                dt
            }
            ClockMode::Wall => {
                let now = Instant::now();
                let last = self.wall_last_sample.unwrap_or(now);
                let dt = now.saturating_duration_since(last).as_secs_f32();
                self.wall_last_sample = Some(now);
                dt
            }
        }
    }

    pub fn sample_delta_split(&mut self) -> (f32, f32) {
        let unscaled = self.sample_delta_secs();
        (unscaled * self.time_scale, unscaled)
    }

    pub fn advance_ms(&mut self, ms: u64) -> ClockAdvanceReport {
        self.advance_ms_with(ms, |_| {})
    }

    pub fn advance_ms_with<F>(&mut self, ms: u64, mut on_step: F) -> ClockAdvanceReport
    where
        F: FnMut(f32),
    {
        self.advance_ms_split(ms, |_, unscaled_dt| on_step(unscaled_dt))
    }

    pub fn advance_ms_split<F>(&mut self, ms: u64, mut on_step: F) -> ClockAdvanceReport
    where
        F: FnMut(f32, f32),
    {
        if ms == 0 {
            return ClockAdvanceReport {
                requested_ms: 0,
                steps: 0,
                frame_dt_secs: self.frame_dt_secs,
                total_secs: 0.0,
                now_ms: self.now_ms(),
            };
        }

        let target_secs = (ms as f64) / 1000.0;
        let step_secs = f64::from(self.frame_dt_secs);
        let scale = self.time_scale;
        let mut remaining = target_secs;
        let mut steps = 0usize;
        let mut advanced = 0.0f64;

        while remaining > STEP_EPSILON_SECS {
            let dt_f64 = if remaining + STEP_EPSILON_SECS >= step_secs {
                step_secs
            } else {
                remaining
            };
            let unscaled_dt = dt_f64 as f32;
            let scaled_dt = unscaled_dt * scale;
            if self.mode == ClockMode::Virtual {
                self.virtual_elapsed_secs += dt_f64;
            }
            on_step(scaled_dt, unscaled_dt);
            advanced += dt_f64;
            remaining = (remaining - dt_f64).max(0.0);
            steps += 1;
        }

        ClockAdvanceReport {
            requested_ms: ms,
            steps,
            frame_dt_secs: self.frame_dt_secs,
            total_secs: advanced,
            now_ms: self.now_ms(),
        }
    }

    pub fn advance_frames_with<F>(&mut self, count: usize, mut on_step: F) -> ClockAdvanceReport
    where
        F: FnMut(f32),
    {
        self.advance_frames_split(count, |_, unscaled_dt| on_step(unscaled_dt))
    }

    pub fn advance_frames_split<F>(&mut self, count: usize, mut on_step: F) -> ClockAdvanceReport
    where
        F: FnMut(f32, f32),
    {
        let unscaled_dt = self.frame_dt_secs;
        let scaled_dt = unscaled_dt * self.time_scale;
        let dt_f64 = f64::from(unscaled_dt);
        for _ in 0..count {
            if self.mode == ClockMode::Virtual {
                self.virtual_elapsed_secs += dt_f64;
            }
            on_step(scaled_dt, unscaled_dt);
        }
        let total_secs = dt_f64 * (count as f64);
        ClockAdvanceReport {
            requested_ms: (total_secs * 1000.0).round().max(0.0) as u64,
            steps: count,
            frame_dt_secs: unscaled_dt,
            total_secs,
            now_ms: self.now_ms(),
        }
    }

    pub fn advance_until_settled<F>(
        &mut self,
        max_frames: usize,
        mut on_step: F,
    ) -> ClockAdvanceReport
    where
        F: FnMut(f32) -> bool,
    {
        self.advance_until_settled_split(max_frames, |_, unscaled_dt| on_step(unscaled_dt))
    }

    pub fn advance_until_settled_split<F>(
        &mut self,
        max_frames: usize,
        mut on_step: F,
    ) -> ClockAdvanceReport
    where
        F: FnMut(f32, f32) -> bool,
    {
        let unscaled_dt = self.frame_dt_secs;
        let scaled_dt = unscaled_dt * self.time_scale;
        let dt_f64 = f64::from(unscaled_dt);
        let mut steps = 0usize;
        while steps < max_frames {
            if self.mode == ClockMode::Virtual {
                self.virtual_elapsed_secs += dt_f64;
            }
            steps += 1;
            if !on_step(scaled_dt, unscaled_dt) {
                break;
            }
        }
        let total_secs = dt_f64 * (steps as f64);
        ClockAdvanceReport {
            requested_ms: (total_secs * 1000.0).round().max(0.0) as u64,
            steps,
            frame_dt_secs: unscaled_dt,
            total_secs,
            now_ms: self.now_ms(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_clock_advances_deterministically_without_wall_clock() {
        let mut clock = TestClock::virtual_default();
        assert_eq!(clock.mode(), ClockMode::Virtual);
        assert!(clock.wall_origin.is_none());

        let mut steps = Vec::new();
        let report = clock.advance_ms_with(500, |dt| steps.push(dt));
        assert_eq!(report.steps, 30);
        assert_eq!(steps.len(), 30);
        assert_eq!(clock.now_ms(), 500);
        assert_eq!(report.now_ms, 500);
    }

    #[test]
    fn split_advance_respects_zero_time_scale_for_paused_gameplay() {
        let mut clock = TestClock::virtual_default().with_time_scale(0.0);
        let mut scaled_sum = 0.0f32;
        let mut unscaled_sum = 0.0f32;
        let report = clock.advance_ms_split(250, |scaled, unscaled| {
            scaled_sum += scaled;
            unscaled_sum += unscaled;
        });
        assert_eq!(report.steps, 15);
        assert_eq!(scaled_sum, 0.0);
        assert!((unscaled_sum - 0.25).abs() < 1e-4);
    }

    #[test]
    fn advance_until_settled_stops_immediately_on_convergence() {
        let mut clock = TestClock::virtual_default();
        let mut value = 0.0f32;
        let report = clock.advance_until_settled(240, |dt| {
            value = (value + dt * 4.0).min(1.0);
            value < 1.0
        });
        assert_eq!(report.steps, 15);
        assert_eq!(value, 1.0);
        assert_eq!(clock.now_ms(), 250);
    }
}
