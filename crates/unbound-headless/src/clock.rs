//! 确定性无头模拟时钟：零 `sleep`、零墙钟依赖，与 `unbound-app` 的 `TestClock` 完全对齐。
//!
//! 在 [`ClockMode::Virtual`] 模式下绝不调用 `Instant::now()` 或线程休眠，
//! 严格按固定帧步长（默认 `1.0 / 60.0` 秒）推进，并支持分离的 `scaled_dt` / `unscaled_dt`
//! 步进以及驱动弹簧/过渡动画直至收敛的确定性循环接口。

use std::time::Instant;

/// 确定性虚拟时钟默认单帧步长（60 Hz，约 16.667ms）。
pub const VIRTUAL_FRAME_DT_SECS: f32 = 1.0 / 60.0;

/// 浮点时间步进收敛容差（秒），用于避免尾差产生极小微步。
const STEP_EPSILON_SECS: f64 = 1e-6;

/// 运行时时钟模式。
#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub enum ClockMode {
    /// 确定性虚拟时钟：无 `sleep`、无墙钟依赖，以固定帧步长精确推进。
    #[default]
    Virtual,
    /// 真实墙钟：基于系统单调时钟采样，用于真机 GUI 交互运行。
    Wall,
}

/// 单次时钟推进的统计回执。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ClockAdvanceReport {
    /// 请求推进的毫秒数。
    pub requested_ms: u64,
    /// 实际拆分的帧步进次数。
    pub steps: usize,
    /// 本次使用的基准帧步长（秒）。
    pub frame_dt_secs: f32,
    /// 本次累计推进的秒数。
    pub total_secs: f64,
    /// 推进完成后的当前时钟时间戳（毫秒）。
    pub now_ms: u64,
}

/// 统一测试与无头模拟时钟。
///
/// 在 [`ClockMode::Virtual`] 下零 `sleep`、零墙钟调用，完全按固定帧步长（默认 `1.0 / 60.0` 秒）
/// 确定性推进虚拟时间，并支持游戏 `time_scale`（`0.0` 表示暂停）以分离输出
/// `(scaled_dt, unscaled_dt)`；在 [`ClockMode::Wall`] 下保留系统单调墙钟读数。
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
    /// 创建默认确定性虚拟时钟（步长 `1.0 / 60.0` 秒，零墙钟依赖）。
    #[must_use]
    pub fn virtual_default() -> Self {
        Self::new(ClockMode::Virtual)
    }

    /// 创建真机墙钟实例。
    #[must_use]
    pub fn wall() -> Self {
        Self::new(ClockMode::Wall)
    }

    /// 按指定模式创建时钟实例。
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

    /// 配置虚拟时钟固定帧步长（秒），非正或非有限值将被忽略并保留原值。
    #[must_use]
    pub fn with_frame_dt(mut self, dt_secs: f32) -> Self {
        if dt_secs.is_finite() && dt_secs > 0.0 {
            self.frame_dt_secs = dt_secs;
        }
        self
    }

    /// 配置游戏时间缩放倍率（`0.0` 表示暂停，负值或非有限值钳制为 `0.0`）。
    #[must_use]
    pub fn with_time_scale(mut self, scale: f32) -> Self {
        self.set_time_scale(scale);
        self
    }

    /// 动态修改游戏时间缩放倍率（`0.0` 表示暂停，负值或非有限值钳制为 `0.0`）。
    pub fn set_time_scale(&mut self, scale: f32) {
        self.time_scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            0.0
        };
    }

    /// 返回当前游戏时间缩放倍率。
    #[must_use]
    pub const fn time_scale(&self) -> f32 {
        self.time_scale
    }

    /// 返回当前时钟模式。
    #[must_use]
    pub const fn mode(&self) -> ClockMode {
        self.mode
    }

    /// 返回当前配置的基准帧步长（秒）。
    #[must_use]
    pub const fn frame_dt_secs(&self) -> f32 {
        self.frame_dt_secs
    }

    /// 返回自时钟创建以来经过的秒数。
    #[must_use]
    pub fn now_secs(&self) -> f64 {
        match self.mode {
            ClockMode::Virtual => self.virtual_elapsed_secs,
            ClockMode::Wall => self
                .wall_origin
                .map_or(0.0, |origin| origin.elapsed().as_secs_f64()),
        }
    }

    /// 返回自时钟创建以来经过的毫秒数（四舍五入取整）。
    #[must_use]
    pub fn now_ms(&self) -> u64 {
        (self.now_secs() * 1000.0).round().max(0.0) as u64
    }

    /// 直接推进虚拟时钟指定秒数（不拆帧、不调用回调，忽略非有限或负值）。
    pub fn advance_secs(&mut self, seconds: f64) {
        if self.mode != ClockMode::Virtual || !seconds.is_finite() || seconds < 0.0 {
            return;
        }
        let next = self.virtual_elapsed_secs + seconds;
        if next.is_finite() {
            self.virtual_elapsed_secs = next;
        }
    }

    /// 采样自上次调用以来经过的增量（秒）。
    ///
    /// 在 [`ClockMode::Virtual`] 下返回固定帧步长 [`Self::frame_dt_secs`] 并推进一帧。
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

    /// 采样单帧分离时间增量 `(scaled_dt, unscaled_dt)`。
    pub fn sample_delta_split(&mut self) -> (f32, f32) {
        let unscaled = self.sample_delta_secs();
        (unscaled * self.time_scale, unscaled)
    }

    /// 以固定帧步长推进 `ms` 毫秒，绝不调用 `sleep`。
    pub fn advance_ms(&mut self, ms: u64) -> ClockAdvanceReport {
        self.advance_ms_with(ms, |_| {})
    }

    /// 以固定帧步长推进 `ms` 毫秒，并在每一帧步进时回调 `on_step(dt_secs)`。
    ///
    /// 若 `ms` 为 `0`，则不执行任何步进；若 `ms` 不是单帧步长的整数倍，
    /// 前若干步严格使用 `frame_dt_secs`，最后一步补齐精确尾差，使累计时间与 `ms` 精确一致。
    pub fn advance_ms_with<F>(&mut self, ms: u64, mut on_step: F) -> ClockAdvanceReport
    where
        F: FnMut(f32),
    {
        self.advance_ms_split(ms, |_, unscaled_dt| on_step(unscaled_dt))
    }

    /// 以固定帧步长推进 `ms` 毫秒，每帧向回调提供 `(scaled_dt, unscaled_dt)`。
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

    /// 连续推进 `count` 个完整固定帧步长，并在每帧回调 `on_step(dt_secs)`。
    pub fn advance_frames_with<F>(&mut self, count: usize, mut on_step: F) -> ClockAdvanceReport
    where
        F: FnMut(f32),
    {
        self.advance_frames_split(count, |_, unscaled_dt| on_step(unscaled_dt))
    }

    /// 连续推进 `count` 个完整固定帧步长，每帧回调 `on_step(scaled_dt, unscaled_dt)`。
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

    /// 以固定帧步长确定性推进，直至 `on_step(dt)` 返回 `false`（已收敛）或达到 `max_frames` 上限。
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

    /// 以固定帧步长确定性推进并传递 `(scaled_dt, unscaled_dt)`，
    /// 直至 `on_step` 返回 `false`（已收敛）或达到 `max_frames` 上限。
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
