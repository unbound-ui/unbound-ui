use crate::query::NodeQuery;

#[derive(Clone, Debug, PartialEq)]
pub enum WaitCondition {
    NodeExists {
        query: NodeQuery,
    },
    NodeGone {
        query: NodeQuery,
    },
    NodeState {
        node: u64,
        predicates: Vec<crate::query::NodePredicate>,
    },
    Settled,
    TextVisible {
        text: String,
    },
}

impl WaitCondition {
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::NodeExists { .. } => "node-exists",
            Self::NodeGone { .. } => "node-gone",
            Self::NodeState { .. } => "node-state",
            Self::Settled => "settled",
            Self::TextVisible { .. } => "text-visible",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WaitTimeout {
    pub condition: WaitCondition,
    pub waited_ms: u64,
    pub observed: usize,
}

impl WaitTimeout {
    #[must_use]
    pub fn describe(&self) -> String {
        format!(
            "wait condition not met within {} ms; observed {} related nodes meanwhile",
            self.waited_ms, self.observed
        )
    }
}
