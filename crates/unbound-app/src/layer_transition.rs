//! 声明式图层 `opacity` 交叉过渡原语。
//!
//! 本模块提供无头可测的多图层交叉淡入淡出状态机，适用于图像/媒体切换、背景氛围层渐变
//! 以及任意声明式子树平滑过渡：
//!
//! * [`OpacityTransitionConfig`]：可配置过渡时长（如 100ms / 150ms）、缓动曲线与 `reduced_motion`；
//! * [`LayerCrossFadeState`]：支持多图层同框交叉淡入淡出、快速连切接力不硬切闪烁，以及完成态自动清理；
//! * 配合 [`crate::ViewBuilder::opacity`] 与 [`crate::ViewBuilder::cross_fade_layers`] 透传至图元不透明度。

use std::time::Duration;

use unbound_anim::{MotionCategory, MotionPolicy};

/// 默认交叉淡入淡出过渡时长（150ms）。
pub const DEFAULT_CROSS_FADE_DURATION: Duration = Duration::from_millis(150);

/// 默认可见不透明度下限阈值：淡出图层低于该值时自动回收。
pub const DEFAULT_MIN_VISIBLE_OPACITY: f32 = 0.001;

/// 图层不透明度过渡缓动曲线。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum OpacityEasing {
    /// 线性插值。
    Linear,
    /// 三次缓出（起步迅速、收尾柔和，适合前景切图淡入）。
    #[default]
    EaseOutCubic,
    /// 三次缓入缓出（两端平滑，适合背景氛围层渐变）。
    EaseInOutCubic,
    /// 经典 Hermite 平滑阶跃（`3t^2 - 2t^3`）。
    SmoothStep,
}

impl OpacityEasing {
    /// 在归一化时间 `t ∈ [0.0, 1.0]` 上采样缓动输出值。
    #[must_use]
    pub fn sample(self, t: f32) -> f32 {
        let x = if t.is_finite() {
            t.clamp(0.0, 1.0)
        } else {
            1.0
        };
        match self {
            Self::Linear => x,
            Self::EaseOutCubic => {
                let inv = 1.0 - x;
                1.0 - inv * inv * inv
            }
            Self::EaseInOutCubic => {
                if x < 0.5 {
                    4.0 * x * x * x
                } else {
                    let inv = -2.0 * x + 2.0;
                    1.0 - (inv * inv * inv) * 0.5
                }
            }
            Self::SmoothStep => x * x * (3.0 - 2.0 * x),
        }
    }
}

/// 声明式图层 `opacity` 交叉过渡配置。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct OpacityTransitionConfig {
    /// 单次交叉过渡时长（支持自定义如 `100ms` / `150ms`；为 `Duration::ZERO` 时直接瞬切）。
    pub duration: Duration,
    /// 过渡缓动曲线。
    pub easing: OpacityEasing,
    /// 是否遵循系统减弱动态效果偏好；为 `true` 时跳过插值立即瞬切。
    pub reduced_motion: bool,
    /// 四分类动效策略（消费 [`MotionCategory::SurfaceFade`] 开关与速率倍率）。
    pub motion_policy: MotionPolicy,
    /// 淡出图层自动清理的最小可见不透明度阈值。
    pub min_visible_opacity: f32,
}

impl Default for OpacityTransitionConfig {
    fn default() -> Self {
        Self {
            duration: DEFAULT_CROSS_FADE_DURATION,
            easing: OpacityEasing::EaseOutCubic,
            reduced_motion: false,
            motion_policy: MotionPolicy::normal(),
            min_visible_opacity: DEFAULT_MIN_VISIBLE_OPACITY,
        }
    }
}

impl OpacityTransitionConfig {
    /// 以指定 [`Duration`] 构造过渡配置。
    #[must_use]
    pub fn new(duration: Duration) -> Self {
        Self {
            duration,
            ..Self::default()
        }
    }

    /// 以毫秒数构造过渡配置（例如 `OpacityTransitionConfig::from_millis(100)`）。
    #[must_use]
    pub fn from_millis(millis: u64) -> Self {
        Self::new(Duration::from_millis(millis))
    }

    /// 设置缓动曲线。
    #[must_use]
    pub const fn with_easing(mut self, easing: OpacityEasing) -> Self {
        self.easing = easing;
        self
    }

    /// 设置 `reduced_motion` 瞬切开关。
    #[must_use]
    pub const fn with_reduced_motion(mut self, reduced_motion: bool) -> Self {
        self.reduced_motion = reduced_motion;
        self.motion_policy.reduced_motion = reduced_motion;
        self
    }

    /// 绑定四分类 [`MotionPolicy`]（消费 `MotionCategory::SurfaceFade`）。
    #[must_use]
    pub const fn with_motion_policy(mut self, policy: MotionPolicy) -> Self {
        self.motion_policy = policy;
        self.reduced_motion = policy.should_snap_for(MotionCategory::SurfaceFade, false);
        self
    }

    /// 设置完成态清理的最小可见不透明度阈值。
    #[must_use]
    pub fn with_min_visible_opacity(mut self, threshold: f32) -> Self {
        self.min_visible_opacity = if threshold.is_finite() {
            threshold.clamp(0.0, 0.25)
        } else {
            DEFAULT_MIN_VISIBLE_OPACITY
        };
        self
    }

    /// 判断当前配置是否应当执行零时长瞬切。
    #[must_use]
    pub fn is_instant(self) -> bool {
        self.reduced_motion
            || self
                .motion_policy
                .should_snap_for(MotionCategory::SurfaceFade, false)
            || self.duration.is_zero()
    }
}

/// 参与交叉淡入淡出合成的单个图层快照。
#[derive(Clone, Debug, PartialEq)]
pub struct CrossFadeLayer<K> {
    /// 图层业务标识键（如外部纹理句柄、视频表面句柄或内容 ID）。
    pub key: K,
    /// 当前帧归一化不透明度（`0.0..=1.0`）。
    pub opacity: f32,
    /// 是否为当前目标活跃图层（`false` 表示正在淡出的旧图层）。
    pub is_active: bool,
    /// 图层相对叠放顺序（值越大越靠前，确保新图层覆盖在旧图层上方平滑淡入）。
    pub z_order: u16,
}

#[derive(Clone, Debug)]
struct LayerTrack<K> {
    key: K,
    start_opacity: f32,
    target_opacity: f32,
    current_opacity: f32,
    elapsed: Duration,
    is_active: bool,
    z_order: u16,
}

/// 多图层同框交叉淡入淡出状态机。
///
/// 切换目标图层时，旧图层不会立即消失，而是从当前不透明度平滑淡出至 `0.0`，
/// 同时新图层在其上方从 `0.0`（或若仍在淡出中则从当前不透明度无缝接力）淡入至 `1.0`，
/// 避免切图瞬间的黑屏或硬切闪烁。过渡结束后自动清理已完全淡出的旧图层。
#[derive(Clone, Debug)]
pub struct LayerCrossFadeState<K> {
    config: OpacityTransitionConfig,
    tracks: Vec<LayerTrack<K>>,
    snapshot: Vec<CrossFadeLayer<K>>,
    next_z_order: u16,
}

impl<K: Clone + PartialEq> Default for LayerCrossFadeState<K> {
    fn default() -> Self {
        Self::new(OpacityTransitionConfig::default())
    }
}

impl<K: Clone + PartialEq> LayerCrossFadeState<K> {
    /// 创建不含初始图层的交叉淡入淡出状态机。
    #[must_use]
    pub fn new(config: OpacityTransitionConfig) -> Self {
        Self {
            config,
            tracks: Vec::new(),
            snapshot: Vec::new(),
            next_z_order: 0,
        }
    }

    /// 创建并立即显示初始图层（初始图层直接以 `opacity = 1.0` 就绪，不播放首帧淡入）。
    #[must_use]
    pub fn with_initial(initial_key: K, config: OpacityTransitionConfig) -> Self {
        let mut state = Self::new(config);
        state.tracks.push(LayerTrack {
            key: initial_key,
            start_opacity: 1.0,
            target_opacity: 1.0,
            current_opacity: 1.0,
            elapsed: config.duration,
            is_active: true,
            z_order: 0,
        });
        state.next_z_order = 1;
        state.rebuild_snapshot();
        state
    }

    /// 读取当前过渡配置。
    #[must_use]
    pub const fn config(&self) -> OpacityTransitionConfig {
        self.config
    }

    /// 更新过渡配置；若新配置启用了瞬切且当前存在活跃过渡，将立即收敛到目标图层。
    pub fn set_config(&mut self, config: OpacityTransitionConfig) {
        self.config = config;
        if self.config.is_instant() {
            self.finish_immediately();
        }
    }

    /// 动态切换 `reduced_motion` 开关；开启时立即收敛当前活跃过渡并清理旧图层。
    pub fn set_reduced_motion(&mut self, reduced_motion: bool) {
        self.config.reduced_motion = reduced_motion;
        self.config.motion_policy.reduced_motion = reduced_motion;
        if self.config.is_instant() {
            self.finish_immediately();
        }
    }

    /// 动态同步四分类 [`MotionPolicy`]（消费 `MotionCategory::SurfaceFade`）；瞬切态立即收敛并清理旧图层。
    pub fn set_motion_policy(&mut self, policy: MotionPolicy) {
        self.config.motion_policy = policy;
        self.config.reduced_motion = policy.should_snap_for(MotionCategory::SurfaceFade, false);
        if self.config.is_instant() {
            self.finish_immediately();
        }
    }

    /// 切换目标活跃图层。
    ///
    /// 返回 `true` 表示图层状态发生变化并需要触发重绘；若目标键已是当前活跃目标图层
    /// （无论过渡正在进行还是已收敛就绪），保持幂等且不重置 `elapsed` 直接返回 `false`
    /// （瞬切配置且尚有未收敛过渡轨道时立即收敛并返回 `true`）。
    pub fn transition_to(&mut self, key: K) -> bool {
        if self.active_key() == Some(&key) {
            if self.config.is_instant() && self.is_transitioning() {
                self.finish_immediately();
                return true;
            }
            return false;
        }

        if self.config.is_instant() {
            self.tracks.clear();
            self.tracks.push(LayerTrack {
                key,
                start_opacity: 1.0,
                target_opacity: 1.0,
                current_opacity: 1.0,
                elapsed: self.config.duration,
                is_active: true,
                z_order: 0,
            });
            self.next_z_order = 1;
            self.rebuild_snapshot();
            return true;
        }

        // 首次进入且此前为空时，直接以满不透明度展示首图，避免首帧空白闪烁。
        if self.tracks.is_empty() {
            self.tracks.push(LayerTrack {
                key,
                start_opacity: 1.0,
                target_opacity: 1.0,
                current_opacity: 1.0,
                elapsed: self.config.duration,
                is_active: true,
                z_order: 0,
            });
            self.next_z_order = 1;
            self.rebuild_snapshot();
            return true;
        }

        // 将所有现有非目标图层切换为淡出状态（从各自当前不透明度无缝接力）。
        let mut reused_start = None;
        let mut retained = Vec::with_capacity(self.tracks.len() + 1);
        for mut track in self.tracks.drain(..) {
            if track.key == key {
                reused_start = Some(track.current_opacity);
                continue;
            }
            if track.current_opacity <= self.config.min_visible_opacity {
                continue;
            }
            track.is_active = false;
            track.start_opacity = track.current_opacity;
            track.target_opacity = 0.0;
            track.elapsed = Duration::ZERO;
            retained.push(track);
        }

        let start_opacity = reused_start.unwrap_or(0.0);
        let z_order = self.allocate_z_order();
        retained.push(LayerTrack {
            key,
            start_opacity,
            target_opacity: 1.0,
            current_opacity: start_opacity,
            elapsed: Duration::ZERO,
            is_active: true,
            z_order,
        });

        self.tracks = retained;
        self.rebuild_snapshot();
        true
    }

    /// 清空全部图层并重置状态。
    pub fn clear(&mut self) {
        self.tracks.clear();
        self.snapshot.clear();
        self.next_z_order = 0;
    }

    /// 按帧步长 [`Duration`] 推进交叉过渡，并在完成后自动清理淡出图层。
    ///
    /// 返回 `true` 表示仍有活跃过渡动画需要继续调度下一帧。
    pub fn tick(&mut self, dt: Duration) -> bool {
        if self.tracks.is_empty() {
            return false;
        }
        if self.config.is_instant() {
            self.finish_immediately();
            return false;
        }

        let effective_dt_secs = self
            .config
            .motion_policy
            .effective_dt_for(MotionCategory::SurfaceFade, dt.as_secs_f32());
        let scaled_dt = Duration::from_secs_f32(effective_dt_secs);
        let duration_secs = self.config.duration.as_secs_f32().max(f32::EPSILON);
        let threshold = self.config.min_visible_opacity;
        let mut any_running = false;

        for track in &mut self.tracks {
            if (track.current_opacity - track.target_opacity).abs() <= 1e-6 {
                track.current_opacity = track.target_opacity;
                continue;
            }
            track.elapsed = track.elapsed.saturating_add(scaled_dt);
            let progress = (track.elapsed.as_secs_f32() / duration_secs).clamp(0.0, 1.0);
            let eased = self.config.easing.sample(progress);
            track.current_opacity = (track.start_opacity
                + (track.target_opacity - track.start_opacity) * eased)
                .clamp(0.0, 1.0);
            if progress >= 1.0 {
                track.current_opacity = track.target_opacity;
            } else {
                any_running = true;
            }
        }

        // 清理已完全淡出或低于可见阈值的旧图层。
        self.tracks
            .retain(|track| track.is_active || track.current_opacity > threshold);

        // 若所有旧图层已清理且目标图层已达到满不透明度，归一化 `z_order` 防止长期运行递增溢出。
        if !any_running && self.tracks.len() == 1 && self.tracks[0].is_active {
            self.tracks[0].z_order = 0;
            self.next_z_order = 1;
        }

        self.rebuild_snapshot();
        any_running
    }

    /// 按秒数步长（`f32`）推进交叉过渡，便于直接与 `AppRuntime::frame(dt)` 对接。
    pub fn tick_secs(&mut self, dt_secs: f32) -> bool {
        if !dt_secs.is_finite() || dt_secs <= 0.0 {
            return self.is_transitioning();
        }
        self.tick(Duration::from_secs_f32(dt_secs))
    }

    /// 当前是否正处于过渡动画进行中。
    #[must_use]
    pub fn is_transitioning(&self) -> bool {
        self.tracks
            .iter()
            .any(|track| (track.current_opacity - track.target_opacity).abs() > 1e-6)
            || self.tracks.iter().any(|track| !track.is_active)
    }

    /// 返回当前目标活跃图层的业务键。
    #[must_use]
    pub fn active_key(&self) -> Option<&K> {
        self.tracks
            .iter()
            .find(|track| track.is_active)
            .map(|track| &track.key)
    }

    /// 返回按从底到顶绘制顺序排列的活跃图层快照切片。
    #[must_use]
    pub fn layers(&self) -> &[CrossFadeLayer<K>] {
        &self.snapshot
    }

    /// 查询指定键对应的当前不透明度；若该图层已清理则返回 `None`。
    #[must_use]
    pub fn opacity_of(&self, key: &K) -> Option<f32> {
        self.tracks
            .iter()
            .find(|track| &track.key == key)
            .map(|track| track.current_opacity)
    }

    fn allocate_z_order(&mut self) -> u16 {
        let z = self.next_z_order;
        self.next_z_order = self.next_z_order.saturating_add(1);
        z
    }

    fn finish_immediately(&mut self) {
        if let Some(active) = self.tracks.iter().find(|track| track.is_active).cloned() {
            self.tracks.clear();
            self.tracks.push(LayerTrack {
                key: active.key,
                start_opacity: 1.0,
                target_opacity: 1.0,
                current_opacity: 1.0,
                elapsed: self.config.duration,
                is_active: true,
                z_order: 0,
            });
            self.next_z_order = 1;
        } else {
            self.tracks.clear();
            self.next_z_order = 0;
        }
        self.rebuild_snapshot();
    }

    fn rebuild_snapshot(&mut self) {
        self.snapshot.clear();
        self.snapshot
            .extend(self.tracks.iter().map(|track| CrossFadeLayer {
                key: track.key.clone(),
                opacity: track.current_opacity,
                is_active: track.is_active,
                z_order: track.z_order,
            }));
        self.snapshot.sort_by_key(|layer| layer.z_order);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cross_fade_curve_blends_both_layers_and_cleans_up_on_completion() {
        let config = OpacityTransitionConfig::from_millis(100).with_easing(OpacityEasing::Linear);
        let mut state = LayerCrossFadeState::with_initial("frame_a", config);
        assert!(!state.is_transitioning());
        assert_eq!(state.layers().len(), 1);
        assert_eq!(state.opacity_of(&"frame_a"), Some(1.0));

        assert!(state.transition_to("frame_b"));
        assert!(state.is_transitioning());
        assert_eq!(state.active_key(), Some(&"frame_b"));
        assert_eq!(state.layers().len(), 2);
        // 新图层 z_order 高于旧图层，确保平滑叠画无硬切闪烁。
        assert_eq!(state.layers()[0].key, "frame_a");
        assert_eq!(state.layers()[1].key, "frame_b");
        assert!(state.layers()[1].z_order > state.layers()[0].z_order);

        // 推进至 50ms（中点）：双图层同时可见，不透明度互补平滑过渡。
        assert!(state.tick(Duration::from_millis(50)));
        assert!((state.opacity_of(&"frame_a").unwrap_or(-1.0) - 0.5).abs() < 1e-4);
        assert!((state.opacity_of(&"frame_b").unwrap_or(-1.0) - 0.5).abs() < 1e-4);

        // 再推进 50ms 到达完成态：旧图层自动清理，仅保留目标图层满不透明度。
        assert!(!state.tick(Duration::from_millis(50)));
        assert!(!state.is_transitioning());
        assert_eq!(state.layers().len(), 1);
        assert_eq!(state.layers()[0].key, "frame_b");
        assert_eq!(state.opacity_of(&"frame_a"), None);
        assert_eq!(state.opacity_of(&"frame_b"), Some(1.0));
    }

    #[test]
    fn rapid_transitions_keep_multiple_fading_layers_without_flicker() {
        let config =
            OpacityTransitionConfig::from_millis(150).with_easing(OpacityEasing::EaseOutCubic);
        let mut state = LayerCrossFadeState::with_initial(1u32, config);

        assert!(state.transition_to(2));
        assert!(state.tick(Duration::from_millis(50)));
        let op_2_mid = state.opacity_of(&2).unwrap_or(0.0);
        assert!(op_2_mid > 0.0 && op_2_mid < 1.0);

        // 在过渡中途快速切换到图层 3：图层 1 与图层 2 均从当前不透明度平滑淡出。
        assert!(state.transition_to(3));
        assert_eq!(state.layers().len(), 3);
        assert_eq!(state.active_key(), Some(&3));
        assert!((state.opacity_of(&2).unwrap_or(-1.0) - op_2_mid).abs() < 1e-5);
        assert_eq!(state.opacity_of(&3), Some(0.0));

        // 推进完 150ms 后全部旧图层清理完毕，仅剩图层 3。
        assert!(!state.tick(Duration::from_millis(150)));
        assert_eq!(state.layers().len(), 1);
        assert_eq!(state.active_key(), Some(&3));
        assert_eq!(state.opacity_of(&3), Some(1.0));
    }

    #[test]
    fn reduced_motion_snaps_immediately_and_clears_exiting_layers() {
        let reduced = OpacityTransitionConfig::from_millis(150).with_reduced_motion(true);
        let mut state = LayerCrossFadeState::with_initial("img_1", reduced);

        assert!(state.transition_to("img_2"));
        assert!(!state.is_transitioning());
        assert_eq!(state.layers().len(), 1);
        assert_eq!(state.active_key(), Some(&"img_2"));
        assert_eq!(state.opacity_of(&"img_1"), None);
        assert_eq!(state.opacity_of(&"img_2"), Some(1.0));

        // 动态在过渡中途开启 reduced_motion 也会立即收敛清理旧图层。
        let mut animated =
            LayerCrossFadeState::with_initial("img_a", OpacityTransitionConfig::from_millis(150));
        assert!(animated.transition_to("img_b"));
        assert!(animated.tick(Duration::from_millis(30)));
        assert_eq!(animated.layers().len(), 2);

        animated.set_reduced_motion(true);
        assert!(!animated.is_transitioning());
        assert_eq!(animated.layers().len(), 1);
        assert_eq!(animated.active_key(), Some(&"img_b"));
        assert_eq!(animated.opacity_of(&"img_b"), Some(1.0));
    }

    #[test]
    fn easing_curves_are_bounded_and_monotonic() {
        for easing in [
            OpacityEasing::Linear,
            OpacityEasing::EaseOutCubic,
            OpacityEasing::EaseInOutCubic,
            OpacityEasing::SmoothStep,
        ] {
            assert_eq!(easing.sample(0.0), 0.0);
            assert_eq!(easing.sample(1.0), 1.0);
            let mut prev = 0.0f32;
            for step in 1..=10 {
                let v = easing.sample(step as f32 / 10.0);
                assert!(v >= prev - 1e-6);
                assert!((0.0..=1.0).contains(&v));
                prev = v;
            }
        }
    }

    #[test]
    fn reentrant_transition_to_active_target_is_idempotent_and_converges_at_60hz_and_144hz() {
        for (hz, max_frames) in [(60.0_f64, 12usize), (144.0_f64, 26usize)] {
            let config = OpacityTransitionConfig::from_millis(150)
                .with_easing(OpacityEasing::EaseInOutCubic);
            let mut state = LayerCrossFadeState::with_initial("frame_a", config);
            assert!(state.transition_to("frame_b"));
            assert!(state.is_transitioning());
            let initial_z_b = state
                .layers()
                .iter()
                .find(|layer| layer.key == "frame_b")
                .map(|layer| layer.z_order);

            let dt = Duration::from_secs_f64(1.0 / hz);
            let mut frames = 0usize;
            while state.is_transitioning() && frames < max_frames {
                // 模拟声明式视图每帧重入调用 transition_to(active_key)：必须保持幂等。
                assert!(
                    !state.transition_to("frame_b"),
                    "reentrant transition_to on active target must return false at {hz}Hz frame {frames}"
                );
                let cur_z_b = state
                    .layers()
                    .iter()
                    .find(|layer| layer.key == "frame_b")
                    .map(|layer| layer.z_order);
                assert_eq!(cur_z_b, initial_z_b);
                let _ = state.tick(dt);
                frames += 1;
            }

            assert!(
                !state.is_transitioning(),
                "transition stalled under per-frame reentrant transition_to at {hz}Hz after {frames} frames"
            );
            assert_eq!(state.layers().len(), 1);
            assert_eq!(state.active_key(), Some(&"frame_b"));
            assert_eq!(state.opacity_of(&"frame_a"), None);
            assert_eq!(state.opacity_of(&"frame_b"), Some(1.0));
            // 收敛后继续调用 transition_to("frame_b") 同样幂等返回 false。
            assert!(!state.transition_to("frame_b"));
        }
    }
}
