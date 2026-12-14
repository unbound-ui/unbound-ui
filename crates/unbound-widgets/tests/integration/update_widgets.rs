//! `UpdateBanner` 与 `UpdateStatusBadge` 纯视图组件无头集成测试。
//!
//! 覆盖：
//! - `UpdateBanner` 四态（`Available` / `Downloading` / `ReadyToRestart` / `Failed`）渲染与进度几何；
//! - 多部件命中区域（主动作、次动作、关闭）与 `update_banner_action_for_hit` 动作派发；
//! - `UpdateStatusBadge` 隐藏态、克制强调色圆点、解析圆弧进度态与就绪/失败态；
//! - `unbound-widgets` 严守零 I/O 与零 `unbound-updater` 反向依赖契约。

use std::path::PathBuf;

use accesskit::Role;
use unbound_gpu::data::PrimType;
use unbound_math::Rect;
use unbound_theme::Token;
use unbound_widgets::{
    ControlState, PointerPhase, Severity, UPDATE_BANNER_DEFAULT_HEIGHT,
    UPDATE_STATUS_BADGE_DEFAULT_SIZE, UpdateBannerAction, UpdateBannerDesc, UpdateBannerPartStates,
    UpdateBannerState, UpdateStatusBadgeDesc, UpdateStatusBadgeState, emit_update_banner,
    emit_update_banner_with_shaper, emit_update_status_badge, update_banner_action_for_hit,
    update_banner_dismiss_node, update_banner_primary_node, update_banner_secondary_node,
};

#[test]
fn update_banner_renders_all_four_states_with_expected_semantics_and_progress() {
    let rect = Rect::new(0.0, 0.0, 640.0, UPDATE_BANNER_DEFAULT_HEIGHT);
    let states = UpdateBannerPartStates::default();

    let available = UpdateBannerDesc::new(
        rect,
        UpdateBannerState::Available {
            version: "v2.1.0".to_owned(),
            summary: Some("Delta patches ready".to_owned()),
        },
    );
    assert_eq!(available.severity(), Severity::Info);
    assert_eq!(available.primary_label(), "Update");
    assert_eq!(available.secondary_label(), Some("Later"));
    assert!(available.headline_text().contains("v2.1.0"));
    let out_avail = emit_update_banner(100, &available, states, &[], &[], &[]);
    assert!(!out_avail.primitives.is_empty());
    assert_eq!(out_avail.a11y.as_ref().map(|a| a.role), Some(Role::Alert));
    assert!(available.layout().progress_track_rect.is_none());

    let dl_low = UpdateBannerDesc::new(
        rect,
        UpdateBannerState::Downloading {
            version: "v2.1.0".to_owned(),
            progress: Some(0.25),
            detail: Some("4.0 / 16.0 MB".to_owned()),
        },
    );
    let dl_high = UpdateBannerDesc::new(
        rect,
        UpdateBannerState::Downloading {
            version: "v2.1.0".to_owned(),
            progress: Some(0.75),
            detail: Some("12.0 / 16.0 MB".to_owned()),
        },
    );
    assert_eq!(dl_low.severity(), Severity::Info);
    assert_eq!(dl_low.primary_label(), "Cancel");
    assert_eq!(dl_low.secondary_label(), None);
    let low_fill = dl_low
        .layout()
        .progress_fill_rect
        .expect("downloading state must include progress fill rect");
    let high_fill = dl_high
        .layout()
        .progress_fill_rect
        .expect("downloading state must include progress fill rect");
    assert!(
        high_fill.width() > low_fill.width(),
        "75% progress width ({}) should exceed 25% width ({})",
        high_fill.width(),
        low_fill.width()
    );
    let out_dl = emit_update_banner(101, &dl_high, states, &[], &[], &[]);
    assert!(!out_dl.primitives.is_empty());

    let ready = UpdateBannerDesc::new(
        rect,
        UpdateBannerState::ReadyToRestart {
            version: "v2.1.0".to_owned(),
        },
    );
    assert_eq!(ready.severity(), Severity::Success);
    assert_eq!(ready.primary_label(), "Restart now");
    assert_eq!(ready.secondary_label(), Some("Later"));
    let out_ready = emit_update_banner_with_shaper(102, &ready, states, |_, _, _| Vec::new());
    assert!(!out_ready.primitives.is_empty());
    assert_eq!(out_ready.a11y.as_ref().map(|a| a.role), Some(Role::Alert));

    let failed = UpdateBannerDesc::new(
        rect,
        UpdateBannerState::Failed {
            reason: "Checksum mismatch".to_owned(),
        },
    );
    assert_eq!(failed.severity(), Severity::Error);
    assert_eq!(failed.primary_label(), "Retry");
    assert_eq!(failed.secondary_label(), None);
    assert!(failed.headline_text().contains("Checksum mismatch"));
    let out_failed = emit_update_banner(103, &failed, states, &[], &[], &[]);
    assert!(!out_failed.primitives.is_empty());
}

#[test]
fn update_banner_dispatches_sub_hit_actions_and_respects_disabled_or_non_dismissible() {
    let base = 4200_u64;
    let rect = Rect::new(16.0, 12.0, 620.0, UPDATE_BANNER_DEFAULT_HEIGHT);
    let desc = UpdateBannerDesc::new(
        rect,
        UpdateBannerState::Available {
            version: "v3.0.0".to_owned(),
            summary: None,
        },
    );

    let active_states = UpdateBannerPartStates {
        primary: ControlState {
            phase: PointerPhase::Hovered,
            ..ControlState::default()
        },
        ..UpdateBannerPartStates::default()
    };
    let out = emit_update_banner(base, &desc, active_states, &[], &[], &[]);
    assert!(out.hit.is_some());
    assert_eq!(
        out.sub_hits.len(),
        3,
        "Available state should register primary, secondary, and dismiss sub-hits by default"
    );

    let actions: Vec<UpdateBannerAction> = out
        .sub_hits
        .iter()
        .filter_map(|h| update_banner_action_for_hit(base, h.node))
        .collect();
    assert!(actions.contains(&UpdateBannerAction::Primary));
    assert!(actions.contains(&UpdateBannerAction::Secondary));
    assert!(actions.contains(&UpdateBannerAction::Dismiss));
    assert_eq!(
        update_banner_action_for_hit(base, update_banner_primary_node(base)),
        Some(UpdateBannerAction::Primary)
    );
    assert_eq!(
        update_banner_action_for_hit(base, update_banner_secondary_node(base)),
        Some(UpdateBannerAction::Secondary)
    );
    assert_eq!(
        update_banner_action_for_hit(base, update_banner_dismiss_node(base)),
        Some(UpdateBannerAction::Dismiss)
    );
    assert_eq!(update_banner_action_for_hit(base, base), None);

    // 关闭 dismissible 与 secondary 后，仅保留主动作命中区
    let minimal = desc.clone().with_dismissible(false).with_secondary(false);
    let out_min = emit_update_banner(
        base,
        &minimal,
        UpdateBannerPartStates::default(),
        &[],
        &[],
        &[],
    );
    assert_eq!(out_min.sub_hits.len(), 1);
    assert_eq!(
        update_banner_action_for_hit(base, out_min.sub_hits[0].node),
        Some(UpdateBannerAction::Primary)
    );

    // 整体禁用态不注册任何命中区且不可聚焦
    let disabled_states = UpdateBannerPartStates {
        container: ControlState {
            disabled: true,
            ..ControlState::default()
        },
        ..UpdateBannerPartStates::default()
    };
    let out_disabled = emit_update_banner(base, &desc, disabled_states, &[], &[], &[]);
    assert!(out_disabled.hit.is_none());
    assert!(out_disabled.sub_hits.is_empty());
    assert!(!out_disabled.focusable);
}

#[test]
fn update_status_badge_switches_between_hidden_dot_and_analytic_progress_arc() {
    let rect = Rect::new(
        8.0,
        8.0,
        UPDATE_STATUS_BADGE_DEFAULT_SIZE,
        UPDATE_STATUS_BADGE_DEFAULT_SIZE,
    );
    let state = ControlState::default();

    // Hidden 态不发射可见图元与语义节点
    let hidden = UpdateStatusBadgeDesc::new(rect, UpdateStatusBadgeState::Hidden);
    assert!(!hidden.is_visible());
    let out_hidden = emit_update_status_badge(200, &hidden, state, &[]);
    assert!(out_hidden.primitives.is_empty());
    assert!(out_hidden.hit.is_none());
    assert!(out_hidden.a11y.is_none());

    // AvailableDot 克制态：强调色小圆点 + 强调色光环，严禁错误红（ADR-0121）
    let dot = UpdateStatusBadgeDesc::new(rect, UpdateStatusBadgeState::AvailableDot)
        .with_compact_dot(true);
    let out_dot = emit_update_status_badge(201, &dot, state, &[]);
    assert_eq!(out_dot.primitives.len(), 2);
    assert_eq!(out_dot.a11y.as_ref().map(|a| a.role), Some(Role::Status));
    assert!(out_dot.hit.is_some());
    let fills: Vec<u16> = out_dot
        .primitives
        .iter()
        .map(|p| p.fill_token_or_uv as u16)
        .collect();
    assert!(
        fills.contains(&Token::ACCENT.raw()) && fills.contains(&Token::ACCENT_SOFT.raw()),
        "available dot must use calm accent tokens, got {fills:?}"
    );
    assert!(
        !fills
            .iter()
            .any(|f| *f == Token::ERROR.raw() || *f == Token::ERROR_SOFT.raw()),
        "available dot must never use error tokens, got {fills:?}"
    );

    // 悬停只让光环每侧外扩 3dp，不改变图元数量与命中区域，保持「安静但可发现」的克制提示
    let hovered = ControlState {
        phase: PointerPhase::Hovered,
        ..ControlState::default()
    };
    let out_hover = emit_update_status_badge(201, &dot, hovered, &[]);
    assert_eq!(out_hover.primitives.len(), out_dot.primitives.len());
    let halo_growth = out_hover.primitives[0].size[0] - out_dot.primitives[0].size[0];
    assert!(
        (halo_growth - 6.0).abs() < 1e-4,
        "hover must inflate the halo by exactly 3dp per side, got {halo_growth}"
    );
    assert!(out_hover.primitives[0].size[0] <= rect.width() + 1e-4);
    assert!(out_hover.hit.is_some());

    // Downloading 态必须使用解析圆弧 PrimType::Arc（遵守解析矢量描边红线）
    let dl = UpdateStatusBadgeDesc::new(
        rect,
        UpdateStatusBadgeState::Downloading {
            progress: Some(0.60),
            phase: 0.0,
        },
    );
    let out_dl = emit_update_status_badge(202, &dl, state, &[]);
    let arc_count = out_dl
        .primitives
        .iter()
        .filter(|p| p.prim_type() == PrimType::Arc)
        .count();
    assert_eq!(
        arc_count, 2,
        "Downloading progress ring should emit both track and progress analytic Arc primitives"
    );
    assert!(dl.a11y_label().contains("60%"));

    // ReadyToRestart 与 Failed 态
    let ready = UpdateStatusBadgeDesc::new(rect, UpdateStatusBadgeState::ReadyToRestart);
    let out_ready = emit_update_status_badge(203, &ready, state, &[]);
    assert!(!out_ready.primitives.is_empty());
    assert!(ready.a11y_label().contains("ready"));

    let failed = UpdateStatusBadgeDesc::new(rect, UpdateStatusBadgeState::Failed);
    let out_failed = emit_update_status_badge(204, &failed, state, &[]);
    assert!(!out_failed.primitives.is_empty());
    assert!(failed.a11y_label().contains("failed"));
}

#[test]
fn unbound_widgets_preserves_zero_io_and_no_updater_dependency_boundary() {
    let cargo_toml = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let content = std::fs::read_to_string(&cargo_toml)
        .unwrap_or_else(|err| panic!("failed to read {}: {err}", cargo_toml.display()));
    for forbidden in ["unbound-updater", "pengj-updater", "reqwest", "tokio"] {
        assert!(
            !content.contains(forbidden),
            "unbound-widgets must not depend on `{forbidden}` to preserve the pure-view zero-I/O boundary"
        );
    }
}
