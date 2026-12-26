use serde::{Deserialize, Serialize};

use crate::id::{NodeId, SlotId, WindowId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SingletonLocation {
    pub window_id: WindowId,
    pub group_id: NodeId,
    pub slot_id: SlotId,
    pub is_active_in_group: bool,
}

impl SingletonLocation {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SingletonMigrationDecision {
    OpenDirectly,
    AlreadyFocused,
    ActivateInGroup {
        group_id: NodeId,
        slot_id: SlotId,
    },
    MigrateWithinWindow {
        from_group: NodeId,
        to_group: NodeId,
        slot_id: SlotId,
    },
    MigrateAcrossWindows {
        from_window: WindowId,
        from_group: NodeId,
        to_window: WindowId,
        to_group: NodeId,
        slot_id: SlotId,
    },
}

impl SingletonMigrationDecision {
    #[must_use]
    pub const fn is_no_op(self) -> bool {
        matches!(self, Self::AlreadyFocused)
    }

    #[must_use]
    pub const fn requires_cross_window_migration(self) -> bool {
        matches!(self, Self::MigrateAcrossWindows { .. })
    }
}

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
