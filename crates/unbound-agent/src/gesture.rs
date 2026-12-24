//! 有状态手势协议、语义锚点寻址、拖拽诊断快照与租约纯逻辑导出（零 GPU / 零窗口依赖）。

use unbound_math::{Rect, Vec2};

use crate::session::ActionError;
use crate::view::AgentView;

pub use unbound_app::{
    DEFAULT_GESTURE_LEASE_TIMEOUT_MS, DockCandidateSnapshot, DragDiagnosticsSnapshot,
    DragModifiersSnapshot, DragWindowSummary, DropNegotiationSnapshot, GestureCancelReason,
    GestureLeaseState, GestureLeaseVerdict, GesturePointerButton, SemanticAnchor,
    SemanticAnchorTarget, StagedGestureAction, resolve_anchor_point, resolve_outside_window_point,
};

/// 在只读语义视图 [`AgentView`] 中将 [`SemanticAnchorTarget`] 解析为逻辑坐标点。
///
/// 该函数仅消费语义树与视口矩形，不接触 GPU 或操作系统窗口句柄。
pub fn resolve_target_in_view(
    view: &AgentView<'_>,
    target: &SemanticAnchorTarget,
) -> Result<Vec2, ActionError> {
    let point = match target {
        SemanticAnchorTarget::Node {
            node,
            anchor,
            offset_dp,
            ..
        } => {
            if !offset_dp[0].is_finite() || !offset_dp[1].is_finite() {
                return Err(ActionError::Rejected {
                    action: "resolve_target".to_owned(),
                    reason: "non-finite offset_dp".to_owned(),
                });
            }
            let a11y_node = view
                .node(*node)
                .ok_or(ActionError::NodeMissing { node: *node })?;
            if a11y_node.bounds.is_empty() || !a11y_node.bounds.is_finite() {
                return Err(ActionError::NoBounds { node: *node });
            }
            resolve_anchor_point(a11y_node.bounds, *anchor, *offset_dp)
        }
        SemanticAnchorTarget::OutsideWindow { dx, dy, .. } => {
            if !dx.is_finite() || !dy.is_finite() {
                return Err(ActionError::Rejected {
                    action: "resolve_target".to_owned(),
                    reason: "non-finite outside-window offset".to_owned(),
                });
            }
            let vp = view.viewport();
            let window_rect = Rect::new(0.0, 0.0, vp.x, vp.y);
            resolve_outside_window_point(window_rect, *dx, *dy)
        }
        SemanticAnchorTarget::RawWindowPoint { x, y, .. } => {
            if !x.is_finite() || !y.is_finite() {
                return Err(ActionError::Rejected {
                    action: "resolve_target".to_owned(),
                    reason: "non-finite raw window coordinates".to_owned(),
                });
            }
            Vec2::new(*x, *y)
        }
    };
    if !point.x.is_finite() || !point.y.is_finite() {
        return Err(ActionError::Rejected {
            action: "resolve_target".to_owned(),
            reason: "resolved point is non-finite".to_owned(),
        });
    }
    Ok(point)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_anchor_point_covers_all_seven_anchors_and_offset() {
        let rect = Rect::new(100.0, 200.0, 300.0, 120.0);

        let center = resolve_anchor_point(rect, SemanticAnchor::Center, [0.0, 0.0]);
        assert_eq!(center, Vec2::new(250.0, 260.0));

        let left = resolve_anchor_point(rect, SemanticAnchor::LeftEdge, [0.0, 0.0]);
        assert_eq!(left, Vec2::new(108.0, 260.0));
        assert!(rect.contains_point(left));

        let right = resolve_anchor_point(rect, SemanticAnchor::RightEdge, [0.0, 0.0]);
        assert_eq!(right, Vec2::new(392.0, 260.0));
        assert!(rect.contains_point(right));

        let top = resolve_anchor_point(rect, SemanticAnchor::TopEdge, [0.0, 0.0]);
        assert_eq!(top, Vec2::new(250.0, 208.0));
        assert!(rect.contains_point(top));

        let bottom = resolve_anchor_point(rect, SemanticAnchor::BottomEdge, [0.0, 0.0]);
        assert_eq!(bottom, Vec2::new(250.0, 312.0));
        assert!(rect.contains_point(bottom));

        let tab_bar = resolve_anchor_point(rect, SemanticAnchor::TabBar, [0.0, 0.0]);
        assert_eq!(tab_bar, Vec2::new(250.0, 218.0));
        assert!(rect.contains_point(tab_bar));

        let gutter = resolve_anchor_point(rect, SemanticAnchor::Gutter, [6.0, -4.0]);
        assert_eq!(gutter, Vec2::new(256.0, 256.0));
    }

    #[test]
    fn resolve_anchor_point_scales_inset_for_narrow_rects() {
        let tiny = Rect::new(10.0, 20.0, 20.0, 10.0);
        let left = resolve_anchor_point(tiny, SemanticAnchor::LeftEdge, [0.0, 0.0]);
        let top = resolve_anchor_point(tiny, SemanticAnchor::TopEdge, [0.0, 0.0]);
        assert_eq!(left, Vec2::new(12.0, 25.0));
        assert_eq!(top, Vec2::new(20.0, 21.0));
        assert!(tiny.contains_point(left));
        assert!(tiny.contains_point(top));
    }

    #[test]
    fn resolve_outside_window_point_places_cursor_outside_bounds() {
        let win = Rect::new(0.0, 0.0, 800.0, 600.0);

        let right = resolve_outside_window_point(win, 50.0, 0.0);
        assert_eq!(right, Vec2::new(850.0, 300.0));
        assert!(!win.contains_point(right));

        let left = resolve_outside_window_point(win, -40.0, 0.0);
        assert_eq!(left, Vec2::new(-40.0, 300.0));
        assert!(!win.contains_point(left));

        let bottom_right = resolve_outside_window_point(win, 30.0, 45.0);
        assert_eq!(bottom_right, Vec2::new(830.0, 645.0));
        assert!(!win.contains_point(bottom_right));

        let fallback = resolve_outside_window_point(win, 0.0, 0.0);
        assert_eq!(fallback, Vec2::new(832.0, 300.0));
        assert!(!win.contains_point(fallback));
    }

    #[test]
    fn lease_state_evaluates_active_renew_boundary_and_expiry() {
        let mut lease = GestureLeaseState::with_default_timeout("gesture-1", 1_000);
        assert_eq!(lease.timeout_ms, DEFAULT_GESTURE_LEASE_TIMEOUT_MS);
        assert_eq!(
            lease.evaluate(1_000),
            GestureLeaseVerdict::Active {
                remaining_ms: 30_000
            }
        );
        assert!(!lease.is_expired(30_999));
        assert_eq!(lease.remaining_ms(30_999), 1);

        // 恰好达到 30s 阈值即判定超时。
        assert_eq!(
            lease.evaluate(31_000),
            GestureLeaseVerdict::Expired { overdue_ms: 0 }
        );
        assert!(lease.is_expired(31_000));
        assert_eq!(lease.remaining_ms(31_000), 0);

        // 续租后重新计算剩余有效时间。
        lease.renew(20_000);
        assert_eq!(
            lease.evaluate(49_500),
            GestureLeaseVerdict::Active { remaining_ms: 500 }
        );
        assert_eq!(
            lease.evaluate(50_250),
            GestureLeaseVerdict::Expired { overdue_ms: 250 }
        );
    }

    #[test]
    fn semantic_anchor_parse_accepts_common_casings() {
        assert_eq!(SemanticAnchor::parse("center"), Ok(SemanticAnchor::Center));
        assert_eq!(
            SemanticAnchor::parse("leftEdge"),
            Ok(SemanticAnchor::LeftEdge)
        );
        assert_eq!(
            SemanticAnchor::parse("right-edge"),
            Ok(SemanticAnchor::RightEdge)
        );
        assert_eq!(SemanticAnchor::parse("tab_bar"), Ok(SemanticAnchor::TabBar));
        assert_eq!(SemanticAnchor::parse("gutter"), Ok(SemanticAnchor::Gutter));
        assert!(SemanticAnchor::parse("invalid").is_err());
    }

    #[test]
    fn resolve_target_in_view_rejects_non_finite_coordinates_and_offsets() {
        let semantics = unbound_a11y::Semantics::default();
        let view = AgentView::new(&semantics, &[], 0, Vec2::new(800.0, 600.0));
        assert!(matches!(
            resolve_target_in_view(
                &view,
                &SemanticAnchorTarget::RawWindowPoint {
                    window: 0,
                    x: f32::NAN,
                    y: 10.0,
                }
            ),
            Err(ActionError::Rejected { .. })
        ));
        assert!(matches!(
            resolve_target_in_view(
                &view,
                &SemanticAnchorTarget::OutsideWindow {
                    window: 0,
                    dx: f32::INFINITY,
                    dy: 0.0,
                }
            ),
            Err(ActionError::Rejected { .. })
        ));
        assert!(matches!(
            resolve_target_in_view(
                &view,
                &SemanticAnchorTarget::Node {
                    node: 1,
                    anchor: SemanticAnchor::Center,
                    offset_dp: [f32::NAN, 0.0],
                    window: None,
                }
            ),
            Err(ActionError::Rejected { .. })
        ));
    }
}
