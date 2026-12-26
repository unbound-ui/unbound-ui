use smallvec::SmallVec;

pub const DEFAULT_PALETTE_SLOTS: u8 = 8;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DagNodeId(pub u64);

impl DagNodeId {
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LaneIndex(pub u16);

impl LaneIndex {
    #[must_use]
    pub const fn raw(self) -> u16 {
        self.0
    }

    #[must_use]
    pub const fn as_usize(self) -> usize {
        self.0 as usize
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct LaneColorSlot(pub u8);

impl LaneColorSlot {
    #[must_use]
    pub const fn raw(self) -> u8 {
        self.0
    }

    #[must_use]
    pub const fn as_usize(self) -> usize {
        self.0 as usize
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DagNodeGlyph {
    #[default]
    SolidDot,
    HollowRing,
    DoubleRing,
    Diamond,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum EdgeStyle {
    #[default]
    Solid,
    Dashed,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DagEdgeSegment {
    PassThrough {
        lane: LaneIndex,
        color: LaneColorSlot,
        style: EdgeStyle,
    },
    LaneShift {
        from_lane: LaneIndex,
        to_lane: LaneIndex,
        color: LaneColorSlot,
        style: EdgeStyle,
    },
    IncomingTop {
        lane: LaneIndex,
        color: LaneColorSlot,
        style: EdgeStyle,
    },
    OutgoingBottom {
        lane: LaneIndex,
        color: LaneColorSlot,
        style: EdgeStyle,
    },
    MergeIn {
        from_lane: LaneIndex,
        to_lane: LaneIndex,
        color: LaneColorSlot,
        style: EdgeStyle,
    },
    ForkOut {
        from_lane: LaneIndex,
        to_lane: LaneIndex,
        color: LaneColorSlot,
        style: EdgeStyle,
    },
    TruncatedJump {
        lane: LaneIndex,
        color: LaneColorSlot,
        span_rows: u32,
        style: EdgeStyle,
    },
}

impl DagEdgeSegment {
    #[must_use]
    pub const fn z_order(self) -> u8 {
        match self {
            Self::PassThrough { .. } => 0,
            Self::LaneShift { .. } => 1,
            Self::IncomingTop { .. } | Self::OutgoingBottom { .. } => 2,
            Self::MergeIn { .. } | Self::ForkOut { .. } => 3,
            Self::TruncatedJump { .. } => 4,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DagInputNode<'a> {
    pub id: DagNodeId,
    pub parents: &'a [DagNodeId],
    pub preferred_color: Option<LaneColorSlot>,
    pub glyph: DagNodeGlyph,
    pub edge_style: EdgeStyle,
}

impl<'a> DagInputNode<'a> {
    #[must_use]
    pub const fn new(id: DagNodeId, parents: &'a [DagNodeId]) -> Self {
        Self {
            id,
            parents,
            preferred_color: None,
            glyph: DagNodeGlyph::SolidDot,
            edge_style: EdgeStyle::Solid,
        }
    }

    #[must_use]
    pub const fn with_color(mut self, color: LaneColorSlot) -> Self {
        self.preferred_color = Some(color);
        self
    }

    #[must_use]
    pub const fn with_glyph(mut self, glyph: DagNodeGlyph) -> Self {
        self.glyph = glyph;
        self
    }

    #[must_use]
    pub const fn with_edge_style(mut self, edge_style: EdgeStyle) -> Self {
        self.edge_style = edge_style;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DagRowLayout {
    pub id: DagNodeId,
    pub lane: LaneIndex,
    pub color: LaneColorSlot,
    pub glyph: DagNodeGlyph,
    pub segments: SmallVec<[DagEdgeSegment; 8]>,
    pub active_lanes: u16,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct DagOpenTail {
    pub expected_parent: DagNodeId,
    pub lane: LaneIndex,
    pub color: LaneColorSlot,
    pub style: EdgeStyle,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DagLayoutResult {
    pub rows: Vec<DagRowLayout>,
    pub max_lanes: u16,
    pub open_tails: Vec<DagOpenTail>,
}
