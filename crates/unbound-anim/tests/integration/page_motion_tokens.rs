//! Win11 页面转场与展开器动效令牌（`MotionToken` / `MotionPolicy`）的契约与边界测试。

use unbound_anim::{
    DurationToken, EasingToken, MAX_SPEED_SCALE, MIN_SPEED_SCALE, MotionCategory, MotionPolicy,
    MotionToken,
};

/// 全部新增的 Win11 页面与展开器语义动效令牌及其规范期望（毫秒、秒、缓动档位）。
const WIN11_MOTION_CASES: [(MotionToken, DurationToken, u32, f32, EasingToken); 4] = [
    (
        MotionToken::PageSlide,
        DurationToken::PageSlide,
        200,
        0.20,
        EasingToken::Decelerate,
    ),
    (
        MotionToken::PageDrillIn,
        DurationToken::PageDrillIn,
        250,
        0.25,
        EasingToken::Decelerate,
    ),
    (
        MotionToken::PageEntrance,
        DurationToken::PageEntrance,
        220,
        0.22,
        EasingToken::Decelerate,
    ),
    (
        MotionToken::ExpanderExpand,
        DurationToken::Medium,
        180,
        0.18,
        EasingToken::FastOutSlowIn,
    ),
];

#[test]
fn win11_page_and_expander_tokens_match_duration_and_easing_spec() {
    let normal = MotionPolicy::normal();

    for (token, expected_dur, expected_ms, expected_secs, expected_easing) in WIN11_MOTION_CASES {
        assert_eq!(
            token.duration(),
            expected_dur,
            "{token:?} must map to {expected_dur:?}"
        );
        assert_eq!(
            token.duration_ms(),
            expected_ms,
            "{token:?} duration_ms must equal {expected_ms}"
        );
        assert!(
            (token.duration().secs() - expected_secs).abs() < 1e-6,
            "{token:?} secs must equal {expected_secs}, got {}",
            token.duration().secs()
        );
        assert_eq!(
            token.easing(),
            expected_easing,
            "{token:?} easing must equal {expected_easing:?}"
        );
        assert!(
            (token.effective_secs(normal) - expected_secs).abs() < 1e-6,
            "{token:?} normal effective_secs must equal {expected_secs}"
        );
    }
}

#[test]
fn reduced_motion_snaps_page_and_expander_tokens_to_zero_duration() {
    let reduced = MotionPolicy::reduced();
    let reduced_slow = MotionPolicy::new(true, 0.5);

    assert!(reduced.reduced_motion);
    assert!(reduced.should_snap_for(MotionCategory::Movement, false));
    assert!(!reduced.should_snap_for(MotionCategory::SurfaceFade, true));

    for (token, duration, _, expected_secs, _) in WIN11_MOTION_CASES {
        assert!(
            token.effective_secs(reduced).abs() < f32::EPSILON,
            "{token:?} must collapse to 0.0s under MotionPolicy::reduced()"
        );
        assert!(
            token.effective_secs(reduced_slow).abs() < f32::EPSILON,
            "{token:?} must collapse to 0.0s under reduced_motion regardless of speed_scale"
        );
        // 显式声明 essential 时仍允许保留非空间淡变时长。
        assert!(
            (reduced.effective_duration_for_with_essential(token.category(), duration, true)
                - expected_secs)
                .abs()
                < 1e-6,
            "{token:?} essential duration must be preserved under reduced_motion"
        );

        // Tween 在 reduced_motion 下一步瞬切至目标值且返回 false。
        let mut tween = token.tween(0.0, 100.0);
        let still_running = tween.step(0.016, reduced);
        assert!(
            !still_running,
            "{token:?} tween must finish immediately under reduced_motion"
        );
        assert!(tween.is_settled());
        assert!((tween.value() - 100.0).abs() < f32::EPSILON);
    }
}

#[test]
fn speed_scale_scales_durations_and_clamps_boundaries_and_non_finite_inputs() {
    let fast = MotionPolicy::new(false, 2.0);
    let slow = MotionPolicy::new(false, 0.5);

    for (token, _, _, expected_secs, _) in WIN11_MOTION_CASES {
        assert!(
            (token.effective_secs(fast) - expected_secs / 2.0).abs() < 1e-6,
            "{token:?} at 2x speed_scale must halve effective duration"
        );
        assert!(
            (token.effective_secs(slow) - expected_secs * 2.0).abs() < 1e-6,
            "{token:?} at 0.5x speed_scale must double effective duration"
        );
    }

    // 下界钳制：负值、零值与低于 MIN_SPEED_SCALE 均钳制到 MIN_SPEED_SCALE。
    for low in [-10.0_f32, -0.1, 0.0, 0.001, MIN_SPEED_SCALE * 0.5] {
        let policy = MotionPolicy::new(false, low);
        assert!(
            (policy.clamped_speed_scale() - MIN_SPEED_SCALE).abs() < f32::EPSILON,
            "low speed_scale {low} must clamp to {MIN_SPEED_SCALE}"
        );
        let expected = MotionToken::PageSlide.duration().secs() / MIN_SPEED_SCALE;
        assert!(
            (MotionToken::PageSlide.effective_secs(policy) - expected).abs() < 1e-5,
            "PageSlide effective_secs must use clamped MIN_SPEED_SCALE"
        );
    }

    // 上界钳制：超过 MAX_SPEED_SCALE 均钳制到 MAX_SPEED_SCALE。
    for high in [MAX_SPEED_SCALE + 0.1, 5.0, 100.0] {
        let policy = MotionPolicy::new(false, high);
        assert!(
            (policy.clamped_speed_scale() - MAX_SPEED_SCALE).abs() < f32::EPSILON,
            "high speed_scale {high} must clamp to {MAX_SPEED_SCALE}"
        );
    }

    // 非有限值（NaN / ±Inf）安全回退为 1.0，不污染时长与步长计算。
    for non_finite in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let policy = MotionPolicy::new(false, non_finite);
        assert!(
            (policy.clamped_speed_scale() - 1.0).abs() < f32::EPSILON,
            "non-finite speed_scale {non_finite:?} must fall back to 1.0"
        );
        let raw_policy = MotionPolicy {
            enabled: true,
            reduced_motion: false,
            speed_scale: non_finite,
            categories: MotionPolicy::normal().categories,
        };
        assert!(
            (raw_policy.clamped_speed_scale() - 1.0).abs() < f32::EPSILON,
            "direct struct non-finite speed_scale must fall back to 1.0"
        );
    }

    // 异常 dt（零、负值、非有限）在 effective_dt_for 下必须安全归零。
    let normal = MotionPolicy::normal();
    for bad_dt in [0.0_f32, -0.016, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        for category in MotionCategory::ALL {
            assert!(
                normal.effective_dt_for(category, bad_dt).abs() < f32::EPSILON,
                "effective_dt_for({category:?}, {bad_dt:?}) must return 0.0"
            );
        }
    }
}

#[test]
fn page_motion_tweens_advance_monotonically_and_settle_deterministically() {
    let normal = MotionPolicy::normal();
    let dt = 1.0 / 60.0;

    for (token, _, _, _, _) in WIN11_MOTION_CASES {
        let mut tween = token.tween(0.0, 100.0);
        assert!(!tween.is_settled());
        assert!((tween.value() - 0.0).abs() < f32::EPSILON);

        let mut prev = tween.value();
        let mut steps = 0_u32;
        while tween.step(dt, normal) {
            let current = tween.value();
            assert!(
                current >= prev - 1e-5 && current <= 100.0 + 1e-5,
                "{token:?} tween value must stay monotonic within [0, 100]: prev={prev}, current={current}"
            );
            prev = current;
            steps += 1;
            assert!(
                steps < 120,
                "{token:?} tween failed to settle within 120 frames"
            );
        }

        assert!(tween.is_settled(), "{token:?} tween must report settled");
        assert!(
            (tween.value() - 100.0).abs() < f32::EPSILON,
            "{token:?} tween must land exactly on target 100.0"
        );
    }
}
