//! 可折叠面板动效原语（[`CollapsiblePaneAnimator`]）与面板折叠令牌契约测试。

use unbound_anim::{
    CategoryMotionPolicy, CollapsiblePaneAnimator, CollapsiblePaneTransition, DurationToken,
    EasingToken, MAX_SPEED_SCALE, MIN_SPEED_SCALE, MotionCategory, MotionPolicy, MotionToken,
};

#[test]
fn panel_collapse_token_and_three_state_mapping_match_spec() {
    assert_eq!(DurationToken::PanelCollapse.millis(), 160);
    assert!((DurationToken::PanelCollapse.secs() - 0.16).abs() < 1e-6);

    assert_eq!(
        MotionToken::PanelCollapse.duration(),
        DurationToken::PanelCollapse
    );
    assert_eq!(MotionToken::PanelCollapse.duration_ms(), 160);
    assert_eq!(
        MotionToken::PanelCollapse.easing(),
        EasingToken::FastOutSlowIn
    );

    assert_eq!(
        CollapsiblePaneTransition::Appear.motion_token(),
        MotionToken::PageEntrance
    );
    assert_eq!(CollapsiblePaneTransition::Appear.target_progress(), 1.0);
    assert_eq!(
        CollapsiblePaneTransition::Expand.motion_token(),
        MotionToken::PanelResize
    );
    assert_eq!(CollapsiblePaneTransition::Expand.target_progress(), 1.0);
    assert_eq!(
        CollapsiblePaneTransition::Collapse.motion_token(),
        MotionToken::PanelCollapse
    );
    assert_eq!(CollapsiblePaneTransition::Collapse.target_progress(), 0.0);
}

#[test]
fn settled_initialization_clamps_inputs_and_never_wakes() {
    let normal = MotionPolicy::normal();

    let mut collapsed = CollapsiblePaneAnimator::settled(0.0);
    assert_eq!(collapsed.progress(), 0.0);
    assert!(!collapsed.is_animating());
    assert!(!collapsed.is_expanded_target());
    assert!(!collapsed.should_mount_content());
    assert_eq!(collapsed.active_transition(), None);
    assert!(!collapsed.step(1.0 / 60.0, normal));

    let mut expanded = CollapsiblePaneAnimator::settled(1.0);
    assert_eq!(expanded.progress(), 1.0);
    assert!(!expanded.is_animating());
    assert!(expanded.is_expanded_target());
    assert!(expanded.should_mount_content());
    assert!(!expanded.step(1.0 / 60.0, normal));

    assert_eq!(CollapsiblePaneAnimator::settled(-0.5).progress(), 0.0);
    assert_eq!(CollapsiblePaneAnimator::settled(2.5).progress(), 1.0);
    assert_eq!(CollapsiblePaneAnimator::settled(f32::NAN).progress(), 0.0);
    assert_eq!(
        CollapsiblePaneAnimator::settled(f32::INFINITY).progress(),
        0.0
    );
}

#[test]
fn appear_expand_and_collapse_use_distinct_durations_and_curves() {
    let normal = MotionPolicy::normal();

    // Appear：220 ms / Decelerate
    let mut appear = CollapsiblePaneAnimator::settled(0.0);
    appear.appear();
    assert!(appear.is_animating());
    assert!(appear.is_expanded_target());
    assert!(appear.should_mount_content());
    assert_eq!(
        appear.active_transition(),
        Some(CollapsiblePaneTransition::Appear)
    );
    assert!((appear.duration_secs() - 0.22).abs() < 1e-6);
    assert_eq!(appear.easing(), EasingToken::Decelerate);

    assert!(appear.step(0.11, normal));
    let expected_appear_mid = EasingToken::Decelerate.sample(0.5);
    assert!(
        (appear.progress() - expected_appear_mid).abs() < 1e-4,
        "appear midpoint mismatch: got {}, expected {expected_appear_mid}",
        appear.progress()
    );
    assert!(appear.is_animating());

    // 精确收敛帧返回 true，随后严格返回 false。
    assert!(appear.step(0.11, normal));
    assert!(!appear.is_animating());
    assert_eq!(appear.progress(), 1.0);
    assert!(!appear.step(0.016, normal));

    // Expand：180 ms / FastOutSlowIn
    let mut expand = CollapsiblePaneAnimator::settled(0.0);
    expand.expand();
    assert!((expand.duration_secs() - 0.18).abs() < 1e-6);
    assert_eq!(expand.easing(), EasingToken::FastOutSlowIn);

    assert!(expand.step(0.09, normal));
    let expected_expand_mid = EasingToken::FastOutSlowIn.sample(0.5);
    assert!(
        (expand.progress() - expected_expand_mid).abs() < 1e-4,
        "expand midpoint mismatch: got {}, expected {expected_expand_mid}",
        expand.progress()
    );
    // Decelerate 与 FastOutSlowIn 在中点处的曲线值存在明显差异。
    assert!(
        (expected_appear_mid - expected_expand_mid).abs() > 0.05,
        "Decelerate and FastOutSlowIn must be distinguishable at midpoint"
    );
    assert!(expand.step(0.09, normal));
    assert!(!expand.is_animating());
    assert_eq!(expand.progress(), 1.0);
    assert!(!expand.step(0.016, normal));

    // Collapse：160 ms / FastOutSlowIn
    let mut collapse = CollapsiblePaneAnimator::settled(1.0);
    collapse.collapse();
    assert!(collapse.is_animating());
    assert!(!collapse.is_expanded_target());
    assert!(collapse.should_mount_content());
    assert!((collapse.duration_secs() - 0.16).abs() < 1e-6);
    assert_eq!(collapse.easing(), EasingToken::FastOutSlowIn);

    assert!(collapse.step(0.08, normal));
    let expected_collapse_mid = 1.0 - EasingToken::FastOutSlowIn.sample(0.5);
    assert!(
        (collapse.progress() - expected_collapse_mid).abs() < 1e-4,
        "collapse midpoint mismatch: got {}, expected {expected_collapse_mid}",
        collapse.progress()
    );
    assert!(collapse.should_mount_content());

    // 折叠收敛帧返回 true，此时 progress == 0.0 且允许宿主卸载内容；下一帧严格返回 false。
    assert!(collapse.step(0.08, normal));
    assert!(!collapse.is_animating());
    assert_eq!(collapse.progress(), 0.0);
    assert!(!collapse.should_mount_content());
    assert!(!collapse.step(0.016, normal));
}

#[test]
fn mid_flight_reversal_preserves_progress_and_scales_remaining_duration() {
    let normal = MotionPolicy::normal();

    // Expand 中途反相为 Collapse。
    let mut anim = CollapsiblePaneAnimator::settled(0.0);
    anim.expand();
    assert!(anim.step(0.06, normal));
    let mid_expand = anim.progress();
    assert!(mid_expand > 0.0 && mid_expand < 1.0);

    anim.collapse();
    assert!(
        (anim.progress() - mid_expand).abs() < 1e-6,
        "reversal must start from exact current progress without jumping"
    );
    let expected_collapse_duration = 0.16 * mid_expand;
    assert!(
        (anim.duration_secs() - expected_collapse_duration).abs() < 1e-5,
        "collapse remaining duration mismatch: got {}, expected {expected_collapse_duration}",
        anim.duration_secs()
    );
    assert!(!anim.is_expanded_target());
    assert_eq!(
        anim.active_transition(),
        Some(CollapsiblePaneTransition::Collapse)
    );

    // 推进半程后再次反相为 Expand。
    assert!(anim.step(expected_collapse_duration * 0.5, normal));
    let mid_collapse = anim.progress();
    assert!(mid_collapse > 0.0 && mid_collapse < mid_expand);

    anim.expand();
    assert!(
        (anim.progress() - mid_collapse).abs() < 1e-6,
        "second reversal must preserve progress without jumping"
    );
    let expected_expand_duration = 0.18 * (1.0 - mid_collapse);
    assert!(
        (anim.duration_secs() - expected_expand_duration).abs() < 1e-5,
        "expand remaining duration mismatch: got {}, expected {expected_expand_duration}",
        anim.duration_secs()
    );
    assert!(anim.is_expanded_target());

    // 在缩放后的剩余时长处精确收敛。
    assert!(anim.step(expected_expand_duration * 0.5, normal));
    assert!(anim.is_animating());
    assert!(anim.step(expected_expand_duration * 0.5 + 1e-5, normal));
    assert!(!anim.is_animating());
    assert_eq!(anim.progress(), 1.0);
    assert!(!anim.step(0.016, normal));
}

#[test]
fn reduced_motion_snaps_in_zero_ms_and_idle_frames_return_false() {
    let reduced = MotionPolicy::reduced();

    let mut anim = CollapsiblePaneAnimator::settled(0.0);
    anim.appear();
    assert!(anim.is_animating());

    // 即使 dt == 0.0，减弱动画也必须 0 ms 瞬切至终态并在收敛帧返回 true。
    assert!(anim.step(0.0, reduced));
    assert!(!anim.is_animating());
    assert_eq!(anim.progress(), 1.0);
    assert!(anim.should_mount_content());
    // 收敛帧后继续 step 严格返回 false。
    assert!(!anim.step(0.016, reduced));

    anim.collapse();
    assert!(anim.step(0.016, reduced));
    assert!(!anim.is_animating());
    assert_eq!(anim.progress(), 0.0);
    assert!(!anim.should_mount_content());
    assert!(!anim.step(0.016, reduced));
}

#[test]
fn speed_scale_scales_advancement_and_clamps_bounds() {
    // 2.0x 倍速：160 ms Collapse 仅需 80 ms 收敛。
    let fast = MotionPolicy::new(false, MAX_SPEED_SCALE);
    let mut fast_anim = CollapsiblePaneAnimator::settled(1.0);
    fast_anim.collapse();
    assert!(fast_anim.step(0.04, fast));
    assert!(fast_anim.is_animating());
    assert!(fast_anim.step(0.04, fast));
    assert!(!fast_anim.is_animating());
    assert_eq!(fast_anim.progress(), 0.0);
    assert!(!fast_anim.step(0.016, fast));

    // 0.05x 极慢速（下界钳制）：传入 0.001 会被钳制至 MIN_SPEED_SCALE = 0.05。
    let slow = MotionPolicy::new(false, 0.001);
    assert!((slow.clamped_speed_scale() - MIN_SPEED_SCALE).abs() < f32::EPSILON);
    let mut slow_anim = CollapsiblePaneAnimator::settled(0.0);
    slow_anim.expand();
    // 180 ms / 0.05 = 3.6 s；推进 1.8 s 恰为半程。
    assert!(slow_anim.step(1.8, slow));
    assert!(slow_anim.is_animating());
    let expected_mid = EasingToken::FastOutSlowIn.sample(0.5);
    assert!(
        (slow_anim.progress() - expected_mid).abs() < 1e-4,
        "0.05x slow speed midpoint mismatch: got {}, expected {expected_mid}",
        slow_anim.progress()
    );
    assert!(slow_anim.step(1.8, slow));
    assert!(!slow_anim.is_animating());
    assert_eq!(slow_anim.progress(), 1.0);
    assert!(!slow_anim.step(0.016, slow));

    // 超出上界（10.0）按 MAX_SPEED_SCALE = 2.0 钳制；NaN 回退 1.0。
    let over_fast = MotionPolicy::new(false, 10.0);
    let mut over_anim = CollapsiblePaneAnimator::settled(0.0);
    over_anim.expand();
    // 180 ms / 2.0 = 90 ms；推进 45 ms 恰为半程。
    assert!(over_anim.step(0.045, over_fast));
    assert!(over_anim.is_animating());
    assert!((over_anim.progress() - expected_mid).abs() < 1e-4);

    let nan_policy = MotionPolicy::new(false, f32::NAN);
    let mut nan_anim = CollapsiblePaneAnimator::settled(0.0);
    nan_anim.expand();
    assert!(nan_anim.step(0.09, nan_policy));
    assert!((nan_anim.progress() - expected_mid).abs() < 1e-4);
}

#[test]
fn snap_to_preempts_animation_and_halts_subsequent_steps() {
    let normal = MotionPolicy::normal();
    let mut anim = CollapsiblePaneAnimator::settled(0.0);
    anim.expand();
    assert!(anim.step(0.04, normal));
    assert!(anim.is_animating());

    // 模拟用户按下分隔条拖拽抢占，立即吸附至 1.0。
    anim.snap_to(1.0);
    assert!(!anim.is_animating());
    assert_eq!(anim.progress(), 1.0);
    assert!(anim.is_expanded_target());
    assert!(anim.should_mount_content());
    assert_eq!(anim.active_transition(), None);
    assert!(!anim.step(0.016, normal));

    // 吸附至 0.0 后允许卸载内容且不唤醒。
    anim.snap_to(0.0);
    assert!(!anim.is_animating());
    assert_eq!(anim.progress(), 0.0);
    assert!(!anim.is_expanded_target());
    assert!(!anim.should_mount_content());
    assert!(!anim.step(0.016, normal));

    // 非有限与越界输入安全钳制。
    anim.snap_to(f32::NAN);
    assert_eq!(anim.progress(), 0.0);
    anim.snap_to(5.0);
    assert_eq!(anim.progress(), 1.0);
}

#[test]
fn idempotent_triggers_and_invalid_dt_preserve_state() {
    let normal = MotionPolicy::normal();

    // 已在目标位时重复触发不得启动冗余动画。
    let mut anim = CollapsiblePaneAnimator::settled(1.0);
    anim.set_expanded(true);
    assert!(!anim.is_animating());
    assert!(!anim.step(0.016, normal));

    // 过渡中重复触发同一过渡类型不得重置进度。
    anim.set_expanded(false);
    assert!(anim.step(0.08, normal));
    let before = anim.progress();
    anim.collapse();
    assert!((anim.progress() - before).abs() < 1e-6);
    assert!((anim.duration_secs() - 0.16).abs() < 1e-6);

    // 零值、负值与非有限 dt 不会破坏进度，保持活跃等待有效 dt。
    for bad_dt in [0.0_f32, -0.05, f32::NAN, f32::INFINITY] {
        assert!(anim.step(bad_dt, normal));
        assert!((anim.progress() - before).abs() < 1e-6);
        assert!(anim.is_animating());
    }

    assert!(anim.step(0.08, normal));
    assert!(!anim.is_animating());
    assert_eq!(anim.progress(), 0.0);
    assert!(!anim.step(0.016, normal));
}

#[test]
fn collapsible_pane_follows_movement_category_policy_independently() {
    assert_eq!(
        CollapsiblePaneTransition::Appear.category(),
        MotionCategory::Movement
    );
    assert_eq!(
        CollapsiblePaneTransition::Expand.category(),
        MotionCategory::Movement
    );
    assert_eq!(
        CollapsiblePaneTransition::Collapse.category(),
        MotionCategory::Movement
    );

    // 关闭 Movement 分类时立即瞬切，即使 SurfaceFade / Scrolling 保持开启。
    let no_movement = MotionPolicy::normal().with_category(
        MotionCategory::Movement,
        CategoryMotionPolicy::new(false, 1.0),
    );
    let mut anim = CollapsiblePaneAnimator::settled(0.0);
    anim.expand();
    assert!(anim.step(0.016, no_movement));
    assert!(!anim.is_animating());
    assert_eq!(anim.progress(), 1.0);
    assert!(!anim.step(0.016, no_movement));

    // 仅调节 Movement 分类速度为 2.0x（全局为 1.0x）：180ms Expand 在 90ms 内收敛。
    let fast_movement = MotionPolicy::normal().with_category(
        MotionCategory::Movement,
        CategoryMotionPolicy::new(true, 2.0),
    );
    let mut fast_anim = CollapsiblePaneAnimator::settled(0.0);
    fast_anim.expand();
    assert!(fast_anim.step(0.045, fast_movement));
    assert!(fast_anim.is_animating());
    assert!(fast_anim.step(0.045, fast_movement));
    assert!(!fast_anim.is_animating());
    assert_eq!(fast_anim.progress(), 1.0);
}
