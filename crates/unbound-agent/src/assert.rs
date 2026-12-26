use unbound_math::Vec2;

use crate::query::{NodePredicate, NodeQuery};

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BoundsExpect {
    pub width: Option<(f32, f32)>,
    pub height: Option<(f32, f32)>,
    pub contains: Option<Vec2>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Assertion {
    Exists {
        query: NodeQuery,
    },
    Absent {
        query: NodeQuery,
    },
    State {
        node: u64,
        predicates: Vec<NodePredicate>,
    },
    Text {
        node: u64,
        expected: String,
    },
    Bounds {
        node: u64,
        expect: BoundsExpect,
    },
    ColorAt {
        pos: Vec2,
        expect: unbound_math::Color,
        tolerance: u8,
    },
}

impl Assertion {
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::Exists { .. } => "exists",
            Self::Absent { .. } => "absent",
            Self::State { .. } => "state",
            Self::Text { .. } => "text",
            Self::Bounds { .. } => "bounds",
            Self::ColorAt { .. } => "color-at",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AssertionFailure {
    pub kind: &'static str,
    pub node: Option<u64>,
    pub node_path: Option<String>,
    pub expected: String,
    pub actual: String,
    pub suggestion: Option<String>,
}

impl AssertionFailure {
    #[must_use]
    pub fn describe(&self) -> String {
        use std::fmt::Write as _;
        let mut out = String::with_capacity(
            48 + self.kind.len()
                + self.expected.len()
                + self.actual.len()
                + self.node_path.as_ref().map_or(0, String::len)
                + self.suggestion.as_ref().map_or(0, String::len),
        );
        let _ = write!(out, "assertion `{}` failed", self.kind);
        if let Some(path) = &self.node_path {
            let _ = write!(out, "; node {path}");
        }
        let _ = write!(out, "; expected {}, actual {}", self.expected, self.actual);
        if let Some(suggestion) = &self.suggestion {
            let _ = write!(out, "; {suggestion}");
        }
        out
    }
}
