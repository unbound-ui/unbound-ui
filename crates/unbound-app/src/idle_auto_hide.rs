//! 视口指针空闲自动隐藏控制器（ADR-0063）。
//!
//! 职责边界：
//! - 跟踪视口内的指针移动（带防抖阈值）、点击、外部抑制标志（悬停在浮动 UI 上、弹窗展开、
//!   拖拽中、文本输入聚焦、媒体暂停等）与显式重置倒计时请求；
//! - 在指针静止超过设定时长后平滑淡出（尊重 `reduced_motion` 瞬切），进入完全隐藏态后通知调用方
//!   关闭悬浮 UI 命中热区并可同步切换为 [`unbound_input::CursorKind::Hidden`]；
//! - 提供 [`IdleAutoHideController::next_wake_in`]，使宿主事件循环在倒计时期间零空转休眠、
//!   仅在到达隐藏时间点或淡入淡出过渡期唤醒重绘。

use std::time::Duration;

use unbound_anim::{MotionCategory, MotionPolicy};
use unbound_math::Vec2;

/// 默认鼠标静止自动隐藏延迟（毫秒）。
pub const DEFAULT_IDLE_AUTO_HIDE_DELAY_MS: u32 = 2500;

/// 默认淡出过渡时长（毫秒）。
pub const DEFAULT_IDLE_FADE_OUT_MS: u32 = 250;

/// 默认唤醒淡入过渡时长（毫秒）。
pub const DEFAULT_IDLE_FADE_IN_MS: u32 = 120;

/// 默认鼠标防抖位移阈值（逻辑像素）。
pub const DEFAULT_IDLE_MOVE_DEADZONE_DP: f32 = 4.0;

/// 空闲自动隐藏配置参数。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IdleAutoHideConfig {
    /// 是否启用空闲自动隐藏。
    pub enabled: bool,
    /// 指针静止多久后开始淡出（毫秒）。
    pub idle_delay_ms: u32,
    /// 淡出过渡时长（毫秒）。
    pub fade_out_ms: u32,
    /// 唤醒淡入过渡时长（毫秒）。
    pub fade_in_ms: u32,
    /// 触发唤醒的最小指针位移阈值（逻辑像素，防止桌面微震误唤醒）。
    pub move_deadzone_dp: f32,
    /// 进入完全隐藏态时是否同步请求隐藏视口鼠标光标。
    pub hide_cursor: bool,
}

impl Default for IdleAutoHideConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            idle_delay_ms: DEFAULT_IDLE_AUTO_HIDE_DELAY_MS,
            fade_out_ms: DEFAULT_IDLE_FADE_OUT_MS,
            fade_in_ms: DEFAULT_IDLE_FADE_IN_MS,
            move_deadzone_dp: DEFAULT_IDLE_MOVE_DEADZONE_DP,
            hide_cursor: true,
        }
    }
}

/// 空闲自动隐藏状态机阶段。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum IdleAutoHidePhase {
    /// 完全可见并处于静止倒计时（或被外部条件抑制）。
    #[default]
    Visible,
    /// 正在从可见平滑淡出至隐藏。
    FadingOut,
    /// 完全隐藏（不透明度为 `0.0`，命中穿透，可同步隐藏光标）。
    Hidden,
    /// 收到唤醒信号，正在平滑淡入至可见。
    FadingIn,
}

/// 阻止自动隐藏倒计时的外部交互抑制条件集合。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IdleAutoHideSuppressors {
    /// 指针当前正悬停在任意浮动 UI 控件上。
    pub hovering_chrome: bool,
    /// 存在展开的弹窗、浮层或上下文菜单。
    pub popup_open: bool,
    /// 正在执行面板拖拽、滑块拖动或手势操作。
    pub dragging: bool,
    /// 存在活跃文本输入焦点。
    pub text_focused: bool,
    /// 调用方自定义的抑制条件（例如媒体处于暂停态时保持播控条常显）。
    pub custom_suppressed: bool,
}

impl IdleAutoHideSuppressors {
    /// 是否命中任一抑制条件。
    #[must_use]
    pub const fn any(self) -> bool {
        self.hovering_chrome
            || self.popup_open
            || self.dragging
            || self.text_focused
            || self.custom_suppressed
    }

    /// 是否命中可压过强制隐藏的交互阻断抑制条件（弹窗或文本输入聚焦）。
    #[must_use]
    pub const fn is_blocking(self) -> bool {
        self.popup_open || self.text_focused
    }
}

/// 视口指针空闲自动隐藏纯状态机控制器。
#[derive(Clone, Debug, PartialEq)]
pub struct IdleAutoHideController {
    config: IdleAutoHideConfig,
    phase: IdleAutoHidePhase,
    opacity: f32,
    idle_elapsed_sec: f32,
    last_wake_pos: Option<Vec2>,
    suppressors: IdleAutoHideSuppressors,
    /// 与外部抑制条件正交的声明式强制隐藏状态。
    force_hidden: bool,
}

impl Default for IdleAutoHideController {
    fn default() -> Self {
        Self::new(IdleAutoHideConfig::default())
    }
}

impl IdleAutoHideController {
    /// 按指定配置构造空闲自动隐藏控制器（初始处于完全可见态）。
    #[must_use]
    pub fn new(config: IdleAutoHideConfig) -> Self {
        Self {
            config: sanitize_config(config),
            phase: IdleAutoHidePhase::Visible,
            opacity: 1.0,
            idle_elapsed_sec: 0.0,
            last_wake_pos: None,
            suppressors: IdleAutoHideSuppressors::default(),
            force_hidden: false,
        }
    }

    /// 读取当前生效配置。
    #[must_use]
    pub const fn config(&self) -> IdleAutoHideConfig {
        self.config
    }

    /// 更新配置；若禁用自动隐藏且未处于有效强制隐藏态，则立即恢复完全可见并清零倒计时。
    pub fn set_config(&mut self, config: IdleAutoHideConfig, policy: MotionPolicy) {
        self.config = sanitize_config(config);
        if self.effective_force_hidden() {
            self.enter_force_hidden(policy);
            return;
        }
        if !self.config.enabled {
            self.force_visible();
        } else if policy.should_snap_for(MotionCategory::SurfaceFade, false) {
            match self.phase {
                IdleAutoHidePhase::FadingOut => {
                    self.phase = IdleAutoHidePhase::Hidden;
                    self.opacity = 0.0;
                }
                IdleAutoHidePhase::FadingIn => {
                    self.force_visible();
                }
                IdleAutoHidePhase::Visible | IdleAutoHidePhase::Hidden => {}
            }
        }
    }

    /// 更新外部抑制条件；交互阻断抑制优先于强制隐藏，一般保活抑制不压制强制隐藏。
    pub fn set_suppressors(&mut self, suppressors: IdleAutoHideSuppressors, policy: MotionPolicy) {
        self.suppressors = suppressors;
        if self.suppressors.is_blocking() {
            self.idle_elapsed_sec = 0.0;
            self.wake(policy);
        } else if self.force_hidden {
            self.enter_force_hidden(policy);
        } else if self.suppressors.any() {
            self.idle_elapsed_sec = 0.0;
            self.wake(policy);
        }
    }

    /// 读取当前外部抑制条件。
    #[must_use]
    pub const fn suppressors(&self) -> IdleAutoHideSuppressors {
        self.suppressors
    }

    /// 声明式设置强制隐藏状态（与 [`IdleAutoHideSuppressors`] 正交）。
    ///
    /// - 优先级：`popup_open || text_focused` > `force_hidden` > 一般保活抑制 > 静止倒计时；
    /// - 即使 `config.enabled == false`，有效强制隐藏仍驱动浮层淡出/瞬切至并保持 `Hidden`；
    /// - 退出强制隐藏时：若 `config.enabled == false` 立即恢复 `Visible`；若启用且命中任一抑制
    ///   条件则按常规 `wake(policy)` 恢复可见；否则保持当前阶段等待下一次有效输入唤醒。
    pub fn set_force_hidden(&mut self, force_hidden: bool, policy: MotionPolicy) {
        self.force_hidden = force_hidden;
        if self.force_hidden {
            if self.suppressors.is_blocking() {
                self.idle_elapsed_sec = 0.0;
                self.wake(policy);
            } else {
                self.enter_force_hidden(policy);
            }
            return;
        }

        if !self.config.enabled {
            self.force_visible();
        } else if self.suppressors.any() {
            self.idle_elapsed_sec = 0.0;
            self.wake(policy);
        }
    }

    /// 读取当前声明式强制隐藏状态。
    #[must_use]
    pub const fn is_force_hidden(&self) -> bool {
        self.force_hidden
    }

    /// 汇报视口内指针移动事件；仅当位移超过防抖阈值时唤醒并重置倒计时。
    ///
    /// 在有效强制隐藏期间仅更新 `last_wake_pos` 锚点并返回 `false`，防止退出后误唤醒。
    /// 返回 `true` 表示本次移动被视为有效活跃并重置了状态。
    pub fn on_pointer_move(&mut self, pos: Vec2, policy: MotionPolicy) -> bool {
        if !pos.x.is_finite() || !pos.y.is_finite() {
            return false;
        }
        if self.effective_force_hidden() {
            self.last_wake_pos = Some(pos);
            return false;
        }
        let deadzone = self.config.move_deadzone_dp;
        if let Some(anchor) = self.last_wake_pos {
            let delta = pos - anchor;
            if delta.x * delta.x + delta.y * delta.y < deadzone * deadzone {
                return false;
            }
        }
        self.last_wake_pos = Some(pos);
        self.idle_elapsed_sec = 0.0;
        self.wake(policy);
        true
    }

    /// 汇报视口内指针点击事件（无视防抖阈值，立即唤醒并重置倒计时）。
    ///
    /// 在有效强制隐藏期间仅更新 `last_wake_pos` 锚点，不触发唤醒。
    pub fn on_pointer_click(&mut self, pos: Vec2, policy: MotionPolicy) {
        if pos.x.is_finite() && pos.y.is_finite() {
            self.last_wake_pos = Some(pos);
        }
        if self.effective_force_hidden() {
            return;
        }
        self.idle_elapsed_sec = 0.0;
        self.wake(policy);
    }

    /// 显式重置空闲倒计时并唤醒界面（如用户按快捷键主动呼出悬浮信息面板或鸟瞰卡）。
    ///
    /// 在有效强制隐藏期间忽略唤醒请求。
    pub fn reset_idle_timer(&mut self, policy: MotionPolicy) {
        if self.effective_force_hidden() {
            return;
        }
        self.idle_elapsed_sec = 0.0;
        self.wake(policy);
    }

    /// 推进状态机时间步进（`dt_sec` 为距上一帧的秒数）。
    ///
    /// 返回 `true` 表示本帧不透明度或阶段发生了变化，需要请求重绘。
    pub fn tick(&mut self, dt_sec: f32, policy: MotionPolicy) -> bool {
        let dt = if dt_sec.is_finite() && dt_sec > 0.0 {
            dt_sec
        } else {
            0.0
        };
        let snap_fade = policy.should_snap_for(MotionCategory::SurfaceFade, false);
        let fade_dt = policy.effective_dt_for(MotionCategory::SurfaceFade, dt);

        if self.effective_force_hidden() {
            let prev_phase = self.phase;
            let prev_opacity = self.opacity;
            self.idle_elapsed_sec = 0.0;
            match self.phase {
                IdleAutoHidePhase::Hidden => {
                    self.opacity = 0.0;
                }
                IdleAutoHidePhase::Visible
                | IdleAutoHidePhase::FadingIn
                | IdleAutoHidePhase::FadingOut => {
                    if snap_fade || self.config.fade_out_ms == 0 {
                        self.phase = IdleAutoHidePhase::Hidden;
                        self.opacity = 0.0;
                    } else {
                        self.phase = IdleAutoHidePhase::FadingOut;
                        self.advance_fade_out(fade_dt);
                    }
                }
            }
            return self.phase != prev_phase || (self.opacity - prev_opacity).abs() > 1e-4;
        }

        if !self.config.enabled {
            let changed = self.phase != IdleAutoHidePhase::Visible || self.opacity < 1.0;
            self.force_visible();
            return changed;
        }

        if self.suppressors.any() {
            self.idle_elapsed_sec = 0.0;
            if self.phase == IdleAutoHidePhase::Hidden || self.phase == IdleAutoHidePhase::FadingOut
            {
                self.wake(policy);
                return true;
            }
        }

        let prev_phase = self.phase;
        let prev_opacity = self.opacity;

        match self.phase {
            IdleAutoHidePhase::Visible => {
                if !self.suppressors.any() {
                    self.idle_elapsed_sec += dt;
                    let delay_sec = (self.config.idle_delay_ms as f32) * 0.001;
                    if self.idle_elapsed_sec >= delay_sec {
                        if snap_fade || self.config.fade_out_ms == 0 {
                            self.phase = IdleAutoHidePhase::Hidden;
                            self.opacity = 0.0;
                        } else {
                            let overflow = policy.effective_dt_for(
                                MotionCategory::SurfaceFade,
                                self.idle_elapsed_sec - delay_sec,
                            );
                            self.phase = IdleAutoHidePhase::FadingOut;
                            self.advance_fade_out(overflow);
                        }
                    }
                }
            }
            IdleAutoHidePhase::FadingOut => {
                if snap_fade || self.config.fade_out_ms == 0 {
                    self.phase = IdleAutoHidePhase::Hidden;
                    self.opacity = 0.0;
                } else {
                    self.advance_fade_out(fade_dt);
                }
            }
            IdleAutoHidePhase::Hidden => {
                self.opacity = 0.0;
            }
            IdleAutoHidePhase::FadingIn => {
                if snap_fade || self.config.fade_in_ms == 0 {
                    self.phase = IdleAutoHidePhase::Visible;
                    self.opacity = 1.0;
                    self.idle_elapsed_sec = 0.0;
                } else {
                    let dur_sec = (self.config.fade_in_ms as f32) * 0.001;
                    self.opacity = (self.opacity + fade_dt / dur_sec).min(1.0);
                    if self.opacity >= 0.999 {
                        self.opacity = 1.0;
                        self.phase = IdleAutoHidePhase::Visible;
                        self.idle_elapsed_sec = 0.0;
                    }
                }
            }
        }

        self.phase != prev_phase || (self.opacity - prev_opacity).abs() > 1e-4
    }

    /// 当前浮动 UI 应使用的不透明度（`0.0..=1.0`）。
    #[must_use]
    pub const fn opacity(&self) -> f32 {
        self.opacity
    }

    /// 当前状态机阶段。
    #[must_use]
    pub const fn phase(&self) -> IdleAutoHidePhase {
        self.phase
    }

    /// 浮动 UI 当前是否应接受指针命中测试（完全隐藏态返回 `false` 以实现命中穿透）。
    #[must_use]
    pub fn is_hit_testable(&self) -> bool {
        self.phase != IdleAutoHidePhase::Hidden && self.opacity > 0.05
    }

    /// 当前是否处于淡入或淡出动画中。
    #[must_use]
    pub const fn is_animating(&self) -> bool {
        matches!(
            self.phase,
            IdleAutoHidePhase::FadingOut | IdleAutoHidePhase::FadingIn
        )
    }

    /// 视口画面区当前是否应隐藏鼠标光标（搭配 `CursorKind::Hidden` 使用）。
    #[must_use]
    pub const fn should_hide_cursor(&self) -> bool {
        self.config.enabled
            && self.config.hide_cursor
            && matches!(self.phase, IdleAutoHidePhase::Hidden)
    }

    /// 返回距离下一次状态变化所需等待的时长，供事件循环 `next_wake` 精准定时唤醒。
    ///
    /// - 淡入/淡出中或有效强制隐藏尚未完成淡出时返回 `Some(Duration::ZERO)`（持续帧驱动）；
    /// - 可见倒计时中返回剩余倒计时时长（事件循环零空转休眠至该时刻）；
    /// - 已禁用（且无有效强制隐藏）、被抑制或已完全隐藏时返回 `None`。
    #[must_use]
    pub fn next_wake_in(&self) -> Option<Duration> {
        if self.effective_force_hidden() {
            return match self.phase {
                IdleAutoHidePhase::Hidden => None,
                IdleAutoHidePhase::Visible
                | IdleAutoHidePhase::FadingIn
                | IdleAutoHidePhase::FadingOut => Some(Duration::ZERO),
            };
        }
        if !self.config.enabled {
            return None;
        }
        match self.phase {
            IdleAutoHidePhase::FadingOut | IdleAutoHidePhase::FadingIn => Some(Duration::ZERO),
            IdleAutoHidePhase::Hidden => None,
            IdleAutoHidePhase::Visible => {
                if self.suppressors.any() {
                    None
                } else {
                    let delay_sec = (self.config.idle_delay_ms as f32) * 0.001;
                    let remaining = (delay_sec - self.idle_elapsed_sec).max(0.0);
                    Some(Duration::from_secs_f32(remaining))
                }
            }
        }
    }

    const fn effective_force_hidden(&self) -> bool {
        self.force_hidden && !self.suppressors.is_blocking()
    }

    fn enter_force_hidden(&mut self, policy: MotionPolicy) {
        self.idle_elapsed_sec = 0.0;
        if self.phase == IdleAutoHidePhase::Hidden {
            self.opacity = 0.0;
            return;
        }
        if policy.should_snap_for(MotionCategory::SurfaceFade, false)
            || self.config.fade_out_ms == 0
        {
            self.phase = IdleAutoHidePhase::Hidden;
            self.opacity = 0.0;
        } else {
            self.phase = IdleAutoHidePhase::FadingOut;
        }
    }

    fn force_visible(&mut self) {
        self.phase = IdleAutoHidePhase::Visible;
        self.opacity = 1.0;
        self.idle_elapsed_sec = 0.0;
    }

    fn wake(&mut self, policy: MotionPolicy) {
        match self.phase {
            IdleAutoHidePhase::Visible => {
                self.opacity = 1.0;
            }
            IdleAutoHidePhase::FadingOut | IdleAutoHidePhase::Hidden => {
                if policy.should_snap_for(MotionCategory::SurfaceFade, false)
                    || self.config.fade_in_ms == 0
                {
                    self.phase = IdleAutoHidePhase::Visible;
                    self.opacity = 1.0;
                } else {
                    self.phase = IdleAutoHidePhase::FadingIn;
                }
            }
            IdleAutoHidePhase::FadingIn => {}
        }
    }

    fn advance_fade_out(&mut self, dt_sec: f32) {
        let dur_sec = (self.config.fade_out_ms as f32) * 0.001;
        self.opacity = (self.opacity - dt_sec / dur_sec).max(0.0);
        if self.opacity <= 0.001 {
            self.opacity = 0.0;
            self.phase = IdleAutoHidePhase::Hidden;
        }
    }
}

fn sanitize_config(mut config: IdleAutoHideConfig) -> IdleAutoHideConfig {
    if !config.move_deadzone_dp.is_finite() || config.move_deadzone_dp < 0.0 {
        config.move_deadzone_dp = DEFAULT_IDLE_MOVE_DEADZONE_DP;
    }
    config
}

#[cfg(test)]
mod tests {
    use super::{
        IdleAutoHideConfig, IdleAutoHideController, IdleAutoHidePhase, IdleAutoHideSuppressors,
    };
    use std::time::Duration;
    use unbound_anim::MotionPolicy;
    use unbound_math::Vec2;

    #[test]
    fn transitions_visible_to_fading_out_to_hidden_and_wakes_on_move() {
        let mut ctrl = IdleAutoHideController::default();
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Visible);
        assert!((ctrl.opacity() - 1.0).abs() < 1e-4);
        assert!(ctrl.is_hit_testable());
        assert!(!ctrl.should_hide_cursor());

        // Advance 2.0s: still visible, next wake ~0.5s.
        assert!(!ctrl.tick(2.0, MotionPolicy::normal()));
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Visible);
        let wake = ctrl.next_wake_in().expect("scheduled wake");
        assert!(wake >= Duration::from_millis(450) && wake <= Duration::from_millis(550));

        // Advance 0.6s -> crosses 2.5s delay and enters FadingOut (0.1s into 0.25s fade).
        assert!(ctrl.tick(0.6, MotionPolicy::normal()));
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::FadingOut);
        assert!(ctrl.opacity() > 0.4 && ctrl.opacity() < 0.8);
        assert_eq!(ctrl.next_wake_in(), Some(Duration::ZERO));

        // Finish fade-out -> Hidden, cursor hidden, hit-test disabled, no wake needed.
        assert!(ctrl.tick(0.3, MotionPolicy::normal()));
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);
        assert_eq!(ctrl.opacity(), 0.0);
        assert!(!ctrl.is_hit_testable());
        assert!(ctrl.should_hide_cursor());
        assert_eq!(ctrl.next_wake_in(), None);

        // Initial pointer position records anchor & wakes.
        assert!(ctrl.on_pointer_move(Vec2::new(100.0, 100.0), MotionPolicy::normal()));
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::FadingIn);
        assert!(!ctrl.should_hide_cursor());

        // Complete fade-in (120ms).
        assert!(ctrl.tick(0.15, MotionPolicy::normal()));
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Visible);
        assert_eq!(ctrl.opacity(), 1.0);
    }

    #[test]
    fn move_deadzone_filters_micro_jitter_while_hidden() {
        let mut ctrl = IdleAutoHideController::default();
        ctrl.on_pointer_move(Vec2::new(200.0, 200.0), MotionPolicy::normal());
        ctrl.tick(3.0, MotionPolicy::normal());
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);

        // 2dp jitter is below 4dp deadzone -> remains hidden.
        assert!(!ctrl.on_pointer_move(Vec2::new(202.0, 201.0), MotionPolicy::normal()));
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);

        // 5dp movement exceeds 4dp deadzone -> wakes immediately.
        assert!(ctrl.on_pointer_move(Vec2::new(205.0, 200.0), MotionPolicy::normal()));
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::FadingIn);
    }

    #[test]
    fn suppressors_pause_countdown_and_wake_hidden_chrome() {
        let mut ctrl = IdleAutoHideController::default();
        ctrl.tick(3.0, MotionPolicy::reduced());
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);

        ctrl.set_suppressors(
            IdleAutoHideSuppressors {
                popup_open: true,
                ..IdleAutoHideSuppressors::default()
            },
            MotionPolicy::reduced(),
        );
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Visible);
        assert_eq!(ctrl.next_wake_in(), None);

        // Even after long elapsed time, stays visible while popup is open.
        ctrl.tick(10.0, MotionPolicy::reduced());
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Visible);

        // Clearing suppressors resumes countdown.
        ctrl.set_suppressors(IdleAutoHideSuppressors::default(), MotionPolicy::reduced());
        assert!(ctrl.next_wake_in().is_some());
        ctrl.tick(2.6, MotionPolicy::reduced());
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);
    }

    #[test]
    fn reduced_motion_snaps_instantly_without_intermediate_fade() {
        let mut ctrl = IdleAutoHideController::default();
        assert!(ctrl.tick(2.5, MotionPolicy::reduced()));
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);
        assert_eq!(ctrl.opacity(), 0.0);

        ctrl.on_pointer_click(Vec2::new(50.0, 50.0), MotionPolicy::reduced());
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Visible);
        assert_eq!(ctrl.opacity(), 1.0);
    }

    #[test]
    fn disabled_config_keeps_chrome_permanently_visible() {
        let mut ctrl = IdleAutoHideController::new(IdleAutoHideConfig {
            enabled: false,
            ..IdleAutoHideConfig::default()
        });
        assert!(!ctrl.tick(10.0, MotionPolicy::normal()));
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Visible);
        assert_eq!(ctrl.opacity(), 1.0);
        assert_eq!(ctrl.next_wake_in(), None);
        assert!(!ctrl.should_hide_cursor());
    }

    #[test]
    fn force_hidden_fades_out_and_reduced_motion_snaps_instantly() {
        let mut ctrl = IdleAutoHideController::default();
        assert!(!ctrl.is_force_hidden());

        // 正常动效下进入强制隐藏，平滑淡出至 Hidden。
        ctrl.set_force_hidden(true, MotionPolicy::normal());
        assert!(ctrl.is_force_hidden());
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::FadingOut);
        assert_eq!(ctrl.next_wake_in(), Some(Duration::ZERO));

        assert!(ctrl.tick(0.1, MotionPolicy::normal()));
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::FadingOut);
        assert!(ctrl.opacity() > 0.4 && ctrl.opacity() < 0.8);
        assert_eq!(ctrl.next_wake_in(), Some(Duration::ZERO));

        assert!(ctrl.tick(0.2, MotionPolicy::normal()));
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);
        assert_eq!(ctrl.opacity(), 0.0);
        assert!(!ctrl.is_hit_testable());
        assert_eq!(ctrl.next_wake_in(), None);
        assert!(!ctrl.tick(1.0, MotionPolicy::normal()));

        // 减少动效下瞬切至 Hidden。
        let mut reduced = IdleAutoHideController::default();
        reduced.set_force_hidden(true, MotionPolicy::reduced());
        assert_eq!(reduced.phase(), IdleAutoHidePhase::Hidden);
        assert_eq!(reduced.opacity(), 0.0);
        assert!(!reduced.is_hit_testable());
        assert_eq!(reduced.next_wake_in(), None);
    }

    #[test]
    fn force_hidden_blocks_wake_inputs_and_refreshes_move_anchor() {
        let mut ctrl = IdleAutoHideController::default();
        // 先记录初始锚点。
        assert!(ctrl.on_pointer_move(Vec2::new(100.0, 100.0), MotionPolicy::normal()));
        ctrl.set_force_hidden(true, MotionPolicy::reduced());
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);

        // 有效强制隐藏期间，大幅移动、点击与显式重置均不得唤醒。
        assert!(!ctrl.on_pointer_move(Vec2::new(500.0, 500.0), MotionPolicy::normal()));
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);
        assert_eq!(ctrl.opacity(), 0.0);

        ctrl.on_pointer_click(Vec2::new(600.0, 600.0), MotionPolicy::normal());
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);

        ctrl.reset_idle_timer(MotionPolicy::normal());
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);

        // 退出强制隐藏（启用态且无抑制）后保持 Hidden，且锚点已刷新至 (600, 600)。
        ctrl.set_force_hidden(false, MotionPolicy::normal());
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);
        assert_eq!(ctrl.next_wake_in(), None);

        // 相对新锚点的小幅位移（< 4dp）不会误唤醒。
        assert!(!ctrl.on_pointer_move(Vec2::new(602.0, 601.0), MotionPolicy::normal()));
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);

        // 超过防抖阈值的位移正常唤醒。
        assert!(ctrl.on_pointer_move(Vec2::new(605.0, 600.0), MotionPolicy::normal()));
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::FadingIn);
    }

    #[test]
    fn blocking_suppressors_override_force_hidden_and_resume_on_clear() {
        for blocking in [
            IdleAutoHideSuppressors {
                popup_open: true,
                ..IdleAutoHideSuppressors::default()
            },
            IdleAutoHideSuppressors {
                text_focused: true,
                ..IdleAutoHideSuppressors::default()
            },
        ] {
            let mut ctrl = IdleAutoHideController::default();
            ctrl.set_force_hidden(true, MotionPolicy::reduced());
            assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);

            // 交互阻断抑制压过 force_hidden 并恢复可见。
            ctrl.set_suppressors(blocking, MotionPolicy::reduced());
            assert_eq!(ctrl.phase(), IdleAutoHidePhase::Visible);
            assert_eq!(ctrl.opacity(), 1.0);
            assert!(ctrl.is_hit_testable());

            // 保持阻断抑制期间，时间推进也不会重新隐藏。
            assert!(!ctrl.tick(5.0, MotionPolicy::reduced()));
            assert_eq!(ctrl.phase(), IdleAutoHidePhase::Visible);

            // 阻断抑制解除且 force_hidden 仍为 true 时，重新进入 Hidden。
            ctrl.set_suppressors(IdleAutoHideSuppressors::default(), MotionPolicy::reduced());
            assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);
            assert_eq!(ctrl.opacity(), 0.0);
            assert_eq!(ctrl.next_wake_in(), None);
        }
    }

    #[test]
    fn general_suppressors_yield_to_force_hidden() {
        for general in [
            IdleAutoHideSuppressors {
                hovering_chrome: true,
                ..IdleAutoHideSuppressors::default()
            },
            IdleAutoHideSuppressors {
                dragging: true,
                ..IdleAutoHideSuppressors::default()
            },
            IdleAutoHideSuppressors {
                custom_suppressed: true,
                ..IdleAutoHideSuppressors::default()
            },
        ] {
            let mut ctrl = IdleAutoHideController::default();
            ctrl.set_suppressors(general, MotionPolicy::reduced());
            assert_eq!(ctrl.phase(), IdleAutoHidePhase::Visible);

            // 一般保活抑制不得阻挡强制隐藏。
            ctrl.set_force_hidden(true, MotionPolicy::reduced());
            assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);
            assert_eq!(ctrl.opacity(), 0.0);
            assert_eq!(ctrl.next_wake_in(), None);

            // 时间推进期间依然维持隐藏。
            assert!(!ctrl.tick(5.0, MotionPolicy::reduced()));
            assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);

            // 退出强制隐藏时若仍命中一般抑制，按常规唤醒恢复可见。
            ctrl.set_force_hidden(false, MotionPolicy::reduced());
            assert_eq!(ctrl.phase(), IdleAutoHidePhase::Visible);
            assert_eq!(ctrl.opacity(), 1.0);
        }
    }

    #[test]
    fn disabled_config_still_hides_under_force_hidden_and_restores_on_exit() {
        let disabled = IdleAutoHideConfig {
            enabled: false,
            hide_cursor: true,
            ..IdleAutoHideConfig::default()
        };
        let mut ctrl = IdleAutoHideController::new(disabled);

        ctrl.set_force_hidden(true, MotionPolicy::normal());
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::FadingOut);
        assert_eq!(ctrl.next_wake_in(), Some(Duration::ZERO));
        assert!(ctrl.tick(0.3, MotionPolicy::normal()));
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);
        assert_eq!(ctrl.opacity(), 0.0);
        assert!(!ctrl.is_hit_testable());
        assert_eq!(ctrl.next_wake_in(), None);
        // 禁用空闲自动隐藏时，强制隐藏不得强行隐藏鼠标光标。
        assert!(!ctrl.should_hide_cursor());

        // 退出强制隐藏后立即恢复完全可见，防止卡死。
        ctrl.set_force_hidden(false, MotionPolicy::normal());
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Visible);
        assert_eq!(ctrl.opacity(), 1.0);
        assert_eq!(ctrl.next_wake_in(), None);

        // 启用态进入强制隐藏后通过 set_config 切到禁用态，也不得绕过有效强制隐藏。
        let mut dynamic = IdleAutoHideController::default();
        dynamic.set_force_hidden(true, MotionPolicy::reduced());
        assert_eq!(dynamic.phase(), IdleAutoHidePhase::Hidden);
        dynamic.set_config(disabled, MotionPolicy::normal());
        assert_eq!(dynamic.phase(), IdleAutoHidePhase::Hidden);
        assert!(!dynamic.should_hide_cursor());
        dynamic.set_force_hidden(false, MotionPolicy::normal());
        assert_eq!(dynamic.phase(), IdleAutoHidePhase::Visible);
        assert_eq!(dynamic.opacity(), 1.0);
    }

    #[test]
    fn enabled_config_stays_hidden_after_exiting_force_hidden_without_suppressors() {
        let mut ctrl = IdleAutoHideController::default();
        ctrl.on_pointer_move(Vec2::new(10.0, 10.0), MotionPolicy::reduced());
        ctrl.set_force_hidden(true, MotionPolicy::reduced());
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);
        assert!(ctrl.should_hide_cursor());

        ctrl.set_force_hidden(false, MotionPolicy::reduced());
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);
        assert_eq!(ctrl.opacity(), 0.0);
        assert!(!ctrl.is_hit_testable());
        assert_eq!(ctrl.next_wake_in(), None);

        // 需要下一次有效输入才会唤醒。
        assert!(ctrl.on_pointer_move(Vec2::new(40.0, 40.0), MotionPolicy::reduced()));
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Visible);
        assert_eq!(ctrl.opacity(), 1.0);
    }
}
