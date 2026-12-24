//! 统一时钟抽象：直接复用 [`unbound_headless::clock`] 的确定性虚拟时钟与墙钟实现，
//! 确保 `unbound-headless` 与 `unbound-app` 共享同一 [`TestClock`] 单一真相源。

pub use unbound_headless::clock::{
    ClockAdvanceReport, ClockMode, TestClock, VIRTUAL_FRAME_DT_SECS,
};

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_anim::{
        AnimDelta, Animator, Channel, MotionCategory, MotionToken, Spring, SpringPreset,
    };
    use unbound_headless::driver::TestApp;

    #[test]
    fn virtual_clock_advances_500ms_in_30_fixed_steps() {
        let mut clock = TestClock::virtual_default();
        let mut seen = Vec::new();
        let report = clock.advance_ms_with(500, |dt| seen.push(dt));
        assert_eq!(report.requested_ms, 500);
        assert_eq!(report.steps, 30);
        assert_eq!(seen.len(), 30);
        assert!(
            seen.iter()
                .all(|&dt| (dt - VIRTUAL_FRAME_DT_SECS).abs() < 1e-6)
        );
        assert_eq!(clock.now_ms(), 500);
        assert_eq!(report.now_ms, 500);
    }

    #[test]
    fn virtual_clock_handles_zero_and_fractional_ms() {
        let mut clock = TestClock::virtual_default();
        let zero = clock.advance_ms(0);
        assert_eq!(zero.steps, 0);
        assert_eq!(clock.now_ms(), 0);

        let mut dts = Vec::new();
        let report = clock.advance_ms_with(25, |dt| dts.push(dt));
        assert_eq!(report.steps, 2);
        assert!((dts[0] - VIRTUAL_FRAME_DT_SECS).abs() < 1e-6);
        assert!((dts[1] - (0.025 - VIRTUAL_FRAME_DT_SECS)).abs() < 1e-5);
        assert_eq!(clock.now_ms(), 25);
    }

    #[test]
    fn wall_clock_reports_wall_mode() {
        let clock = TestClock::wall();
        assert_eq!(clock.mode(), ClockMode::Wall);
        assert!((clock.frame_dt_secs() - VIRTUAL_FRAME_DT_SECS).abs() < 1e-6);
    }

    #[test]
    fn headless_test_app_drives_unscaled_spring_and_tween_to_deterministic_convergence() {
        let mut app = TestApp::new((1280.0, 720.0));
        // 模拟游戏暂停（time_scale = 0.0）：暂停菜单弹簧与 HUD 过渡按非缩放时间收敛，游戏内弹簧冻结。
        app.clock_mut().set_time_scale(0.0);

        let mut animator = Animator::new();
        animator.animate_from(
            1,
            Channel::TranslateY,
            MotionCategory::Movement,
            SpringPreset::Snappy,
            0.0,
            80.0,
        );
        animator.animate_from_unscaled(
            2,
            Channel::Opacity,
            MotionCategory::SurfaceFade,
            SpringPreset::Snappy,
            0.0,
            1.0,
        );

        let mut hud_spring = Spring::new(SpringPreset::Gentle, 0.0);
        hud_spring.set_target(1.0);
        let mut pause_tween = MotionToken::PanelResize.tween(0.0, 1.0);

        let report = app.advance_until_settled_split(240, |scaled_dt, unscaled_dt| {
            animator.step_delta(AnimDelta::new(scaled_dt, unscaled_dt));
            let s_active = hud_spring.step_unscaled(unscaled_dt);
            let t_active = pause_tween.step_unscaled(unscaled_dt);
            let pause_menu_active = animator.value(2, Channel::Opacity).is_some();
            s_active || t_active || pause_menu_active
        });

        assert!(report.steps > 0 && report.steps < 240);
        assert!(hud_spring.is_settled());
        assert_eq!(hud_spring.value, 1.0);
        assert!(pause_tween.is_settled());
        assert_eq!(pause_tween.value(), 1.0);
        assert_eq!(animator.value(2, Channel::Opacity), None);
        // 游戏内缩放动画在 time_scale = 0.0 期间保持冻结在初始值。
        assert_eq!(animator.value(1, Channel::TranslateY), Some(0.0));

        // 恢复 time_scale = 1.0 后，游戏内缩放动画在无头时钟驱动下确定性收敛。
        app.clock_mut().set_time_scale(1.0);
        let resume = app.advance_until_settled_split(240, |scaled_dt, unscaled_dt| {
            animator.step_delta(AnimDelta::new(scaled_dt, unscaled_dt));
            animator.active_animations() > 0
        });
        assert!(resume.steps > 0 && resume.steps < 240);
        assert_eq!(animator.active_animations(), 0);
    }
}
