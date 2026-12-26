use std::any::Any;
use std::sync::Arc;

use unbound_a11y::A11yNode;
use unbound_math::Vec2;

#[derive(Clone, Debug, PartialEq)]
pub struct SemanticsEntry {
    pub id: u64,
    pub node: A11yNode,
    pub children: Vec<u64>,
}

#[derive(Clone)]
pub struct SessionSnapshot {
    pub app_state: Option<Arc<dyn Any>>,
    pub focus: Option<u64>,
    pub semantics: Vec<SemanticsEntry>,
    pub pointer: Vec2,
}

impl SessionSnapshot {
    #[must_use]
    pub fn is_restorable(&self) -> bool {
        self.app_state.is_some()
    }

    #[must_use]
    pub fn semantics_len(&self) -> usize {
        self.semantics.len()
    }
}

impl std::fmt::Debug for SessionSnapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionSnapshot")
            .field("restorable", &self.is_restorable())
            .field("focus", &self.focus)
            .field("semantics", &self.semantics.len())
            .field("pointer", &self.pointer)
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SnapshotError {
    StateUnavailable,
    Rejected { reason: String },
}

impl SnapshotError {
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::StateUnavailable => "the application does not provide state snapshots".to_owned(),
            Self::Rejected { reason } => format!("the application rejected the restore: {reason}"),
        }
    }
}
