//! 五态单实例页面迁移路由决策机。
//!
//! 当用户请求在指定窗口与窗格打开一个全局单实例页面（例如设置页、偏好页或唯一工具面板）时，
//! 本模块根据该单例当前是否已存在及其所在窗口/窗格/激活态，以纯函数方式给出确定性的五态迁移决策，
//! 供宿主按需直接打开、原地聚焦、窗内迁移或弹窗确认跨窗迁移。

use serde::{Deserialize, Serialize};

use crate::id::{NodeId, SlotId, WindowId};

/// 单实例页面当前在工作区中的定位信息。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SingletonLocation {
    /// 单实例当前所在的顶层窗口标识。
    pub window_id: WindowId,
    /// 单实例当前所在的标签组（窗格）节点标识。
    pub group_id: NodeId,
    /// 单实例当前占据的标签槽位标识。
    pub slot_id: SlotId,
    /// 该槽位在其所在标签组中是否为当前激活标签。
    pub is_active_in_group: bool,
}

impl SingletonLocation {
    /// 构造单实例定位记录。
    #[must_use]
    pub const fn new(
        window_id: WindowId,
        group_id: NodeId,
        slot_id: SlotId,
        is_active_in_group: bool,
    ) -> Self {
        Self {
            window_id,
            group_id,
            slot_id,
            is_active_in_group,
        }
    }
}

/// 五态单实例页面迁移路由决策结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SingletonMigrationDecision {
    /// 全局尚不存在该单实例，直接在目标窗格打开新标签。
    OpenDirectly,
    /// 单实例已位于目标窗口的目标窗格且为当前激活标签，无需任何迁移。
    AlreadyFocused,
    /// 单实例已位于目标窗口的目标窗格但未激活，仅需在同窗格内切换激活。
    ActivateInGroup {
        /// 目标标签组标识。
        group_id: NodeId,
        /// 需要激活的标签槽位标识。
        slot_id: SlotId,
    },
    /// 单实例位于同一窗口的其他窗格，需在同窗内跨窗格迁移至目标窗格。
    MigrateWithinWindow {
        /// 源标签组标识。
        from_group: NodeId,
        /// 目标标签组标识。
        to_group: NodeId,
        /// 需要迁移的标签槽位标识。
        slot_id: SlotId,
    },
    /// 单实例位于另一窗口，需跨窗口迁移至目标窗口与目标窗格（宿主可据此触发确认弹窗）。
    MigrateAcrossWindows {
        /// 源窗口标识。
        from_window: WindowId,
        /// 源标签组标识。
        from_group: NodeId,
        /// 目标窗口标识。
        to_window: WindowId,
        /// 目标标签组标识。
        to_group: NodeId,
        /// 需要迁移的标签槽位标识。
        slot_id: SlotId,
    },
}

impl SingletonMigrationDecision {
    /// 判断该决策是否无需改变布局与激活状态。
    #[must_use]
    pub const fn is_no_op(self) -> bool {
        matches!(self, Self::AlreadyFocused)
    }

    /// 判断该决策是否涉及跨窗口迁移（常用于决定是否弹出确认对话框）。
    #[must_use]
    pub const fn requires_cross_window_migration(self) -> bool {
        matches!(self, Self::MigrateAcrossWindows { .. })
    }
}

/// 根据单实例当前定位与目标窗口/窗格，解析五态单实例迁移路由决策。
#[must_use]
pub fn resolve_singleton_migration(
    existing: Option<SingletonLocation>,
    target_window: WindowId,
    target_group: NodeId,
) -> SingletonMigrationDecision {
    let Some(location) = existing else {
        return SingletonMigrationDecision::OpenDirectly;
    };

    if location.window_id != target_window {
        return SingletonMigrationDecision::MigrateAcrossWindows {
            from_window: location.window_id,
            from_group: location.group_id,
            to_window: target_window,
            to_group: target_group,
            slot_id: location.slot_id,
        };
    }

    if location.group_id != target_group {
        return SingletonMigrationDecision::MigrateWithinWindow {
            from_group: location.group_id,
            to_group: target_group,
            slot_id: location.slot_id,
        };
    }

    if location.is_active_in_group {
        SingletonMigrationDecision::AlreadyFocused
    } else {
        SingletonMigrationDecision::ActivateInGroup {
            group_id: location.group_id,
            slot_id: location.slot_id,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::id::{NodeId, SlotId, WindowId};
    use crate::singleton::{
        SingletonLocation, SingletonMigrationDecision, resolve_singleton_migration,
    };

    #[test]
    fn opens_directly_when_singleton_does_not_exist() {
        let decision = resolve_singleton_migration(None, WindowId::new(1), NodeId::new(10));
        assert_eq!(decision, SingletonMigrationDecision::OpenDirectly);
        assert!(!decision.is_no_op());
        assert!(!decision.requires_cross_window_migration());
    }

    #[test]
    fn returns_already_focused_when_active_in_target_group() {
        let loc = SingletonLocation::new(WindowId::new(1), NodeId::new(10), SlotId::new(100), true);
        let decision = resolve_singleton_migration(Some(loc), WindowId::new(1), NodeId::new(10));
        assert_eq!(decision, SingletonMigrationDecision::AlreadyFocused);
        assert!(decision.is_no_op());
        assert!(!decision.requires_cross_window_migration());
    }

    #[test]
    fn activates_in_group_when_inactive_in_target_group() {
        let loc =
            SingletonLocation::new(WindowId::new(1), NodeId::new(10), SlotId::new(101), false);
        let decision = resolve_singleton_migration(Some(loc), WindowId::new(1), NodeId::new(10));
        assert_eq!(
            decision,
            SingletonMigrationDecision::ActivateInGroup {
                group_id: NodeId::new(10),
                slot_id: SlotId::new(101),
            }
        );
        assert!(!decision.is_no_op());
        assert!(!decision.requires_cross_window_migration());
    }

    #[test]
    fn migrates_within_window_when_in_different_group_of_same_window() {
        for is_active in [true, false] {
            let loc = SingletonLocation::new(
                WindowId::new(1),
                NodeId::new(10),
                SlotId::new(102),
                is_active,
            );
            let decision =
                resolve_singleton_migration(Some(loc), WindowId::new(1), NodeId::new(20));
            assert_eq!(
                decision,
                SingletonMigrationDecision::MigrateWithinWindow {
                    from_group: NodeId::new(10),
                    to_group: NodeId::new(20),
                    slot_id: SlotId::new(102),
                }
            );
            assert!(!decision.requires_cross_window_migration());
        }
    }

    #[test]
    fn migrates_across_windows_even_when_group_ids_match() {
        for is_active in [true, false] {
            let loc = SingletonLocation::new(
                WindowId::new(1),
                NodeId::new(10),
                SlotId::new(103),
                is_active,
            );
            let decision =
                resolve_singleton_migration(Some(loc), WindowId::new(2), NodeId::new(10));
            assert_eq!(
                decision,
                SingletonMigrationDecision::MigrateAcrossWindows {
                    from_window: WindowId::new(1),
                    from_group: NodeId::new(10),
                    to_window: WindowId::new(2),
                    to_group: NodeId::new(10),
                    slot_id: SlotId::new(103),
                }
            );
            assert!(decision.requires_cross_window_migration());
            assert!(!decision.is_no_op());
        }
    }
}
