#![forbid(unsafe_op_in_unsafe_fn)]

use std::path::PathBuf;

use unbound_abi::action::{ActionKind, RawAction};
use unbound_abi::desc::RawNodeId;
use unbound_math::Vec2;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DragPayload {
    pub paths: Vec<PathBuf>,
    pub text: Option<String>,
}

impl DragPayload {
    #[must_use]
    pub fn files(paths: Vec<PathBuf>) -> Self {
        Self { paths, text: None }
    }

    #[must_use]
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            paths: Vec::new(),
            text: Some(text.into()),
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty() && self.text.is_none()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.paths.len()
    }
}

const MAX_PAYLOAD_ARENA_SLOTS: usize = 4_096;

#[derive(Clone, Debug, Default)]
pub struct PayloadArena {
    entries: Vec<Option<DragPayload>>,
    free_slots: Vec<usize>,
    live_count: usize,
}

impl PayloadArena {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, payload: DragPayload) -> u64 {
        if let Some(index) = self.free_slots.pop() {
            self.entries[index] = Some(payload);
            self.live_count += 1;
            return index as u64 + 1;
        }
        if self.entries.len() >= MAX_PAYLOAD_ARENA_SLOTS {
            return 0;
        }
        self.entries.push(Some(payload));
        self.live_count += 1;
        self.entries.len() as u64
    }

    #[must_use]
    pub fn get(&self, id: u64) -> Option<&DragPayload> {
        let index = usize::try_from(id).ok()?.checked_sub(1)?;
        self.entries.get(index)?.as_ref()
    }

    pub fn remove(&mut self, id: u64) -> Option<DragPayload> {
        let index = usize::try_from(id).ok()?.checked_sub(1)?;
        let removed = self.entries.get_mut(index)?.take()?;
        self.live_count -= 1;
        self.free_slots.push(index);
        Some(removed)
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.free_slots.clear();
        self.live_count = 0;
    }

    #[must_use]
    pub const fn len(&self) -> usize {
        self.live_count
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.live_count == 0
    }
}

#[derive(Clone, Debug)]
pub struct DragOver {
    pub position: Vec2,
    pub target: Option<RawNodeId>,
    pub payload_id: u64,
}

impl DragOver {
    #[must_use]
    pub fn to_action(&self, kind: ActionKind) -> RawAction {
        let mut action = RawAction::new(
            kind,
            self.target.map_or(RawNodeId::ROOT.0, |target| target.0),
        );
        action.payload[0] = self.payload_id;
        action.payload[1] = u64::from(self.position.x.to_bits());
        action.payload[2] = u64::from(self.position.y.to_bits());
        action
    }

    #[must_use]
    pub fn position_from(action: &RawAction) -> Vec2 {
        Vec2::new(
            f32::from_bits(action.payload[1] as u32),
            f32::from_bits(action.payload[2] as u32),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payloads_round_trip_through_the_arena() {
        let mut arena = PayloadArena::new();
        let first = arena.insert(DragPayload::files(vec![PathBuf::from("a.png")]));
        let second = arena.insert(DragPayload::text("hello"));
        assert_eq!(arena.get(first).unwrap().paths.len(), 1);
        assert_eq!(arena.get(second).unwrap().text.as_deref(), Some("hello"));
        assert_eq!(arena.len(), 2);
    }

    #[test]
    fn removed_slots_are_recycled() {
        let mut arena = PayloadArena::new();
        let first = arena.insert(DragPayload::text("a"));
        arena.insert(DragPayload::text("b"));
        arena.remove(first);
        let reused = arena.insert(DragPayload::text("c"));
        assert_eq!(reused, first, "the freed slot must be reused");
        assert_eq!(arena.len(), 2);
    }

    #[test]
    fn an_unknown_id_is_none() {
        let arena = PayloadArena::new();
        assert!(arena.get(0).is_none());
        assert!(arena.get(99).is_none());
    }

    #[test]
    fn the_action_carries_target_id_and_position() {
        let drag = DragOver {
            position: Vec2::new(12.5, -3.25),
            target: Some(RawNodeId(7)),
            payload_id: 42,
        };
        let action = drag.to_action(ActionKind::DragOver);
        assert_eq!(action.kind(), ActionKind::DragOver);
        assert_eq!(action.target, 7);
        assert_eq!(action.payload[0], 42);
        assert_eq!(DragOver::position_from(&action), drag.position);
    }

    #[test]
    fn a_drag_outside_any_target_targets_the_root() {
        let drag = DragOver {
            position: Vec2::ZERO,
            target: None,
            payload_id: 1,
        };
        let action = drag.to_action(ActionKind::Drop);
        assert_eq!(action.kind(), ActionKind::Drop);
        assert_eq!(action.target, RawNodeId::ROOT.0);
    }

    #[test]
    fn clearing_drops_everything() {
        let mut arena = PayloadArena::new();
        arena.insert(DragPayload::text("x"));
        arena.clear();
        assert!(arena.is_empty());
    }

    #[test]
    fn an_empty_payload_is_recognised() {
        assert!(DragPayload::default().is_empty());
        assert!(!DragPayload::text("x").is_empty());
        assert!(!DragPayload::files(vec![PathBuf::from("a")]).is_empty());
        assert_eq!(DragPayload::files(vec![PathBuf::from("a")]).len(), 1);
    }

    #[test]
    fn payload_arena_enforces_capacity_and_tracks_live_count_across_double_remove() {
        let mut arena = PayloadArena::new();
        for _ in 0..MAX_PAYLOAD_ARENA_SLOTS {
            let id = arena.insert(DragPayload::text("item"));
            assert_ne!(id, 0);
        }
        assert_eq!(arena.len(), MAX_PAYLOAD_ARENA_SLOTS);
        assert_eq!(arena.insert(DragPayload::text("overflow")), 0);
        assert_eq!(arena.len(), MAX_PAYLOAD_ARENA_SLOTS);

        assert!(arena.remove(1).is_some());
        assert!(arena.remove(1).is_none());
        assert_eq!(arena.len(), MAX_PAYLOAD_ARENA_SLOTS - 1);
        assert_eq!(arena.insert(DragPayload::text("reused")), 1);
        assert_eq!(arena.len(), MAX_PAYLOAD_ARENA_SLOTS);
    }
}
