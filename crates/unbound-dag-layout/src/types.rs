//! DAG 泳道布局的核心数据结构定义（严格领域无关，零 UI/GPU/文本依赖）。

use smallvec::SmallVec;

/// 默认泳道调色板槽位数（与主题层 8 槽泳道色板对齐）。
pub const DEFAULT_PALETTE_SLOTS: u8 = 8;

/// 跨帧稳定的逻辑节点标识（由调用方提供，如自增编号或 64 位摘要）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DagNodeId(pub u64);

impl DagNodeId {
    /// 返回底层 64 位无符号标识值。
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// 泳道列索引（`0` 为最左侧主泳道）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LaneIndex(pub u16);

impl LaneIndex {
    /// 返回底层 16 位泳道序号。
    #[must_use]
    pub const fn raw(self) -> u16 {
        self.0
    }

    /// 转为 `usize` 供切片与坐标系索引使用。
    #[must_use]
    pub const fn as_usize(self) -> usize {
        self.0 as usize
    }
}

/// 泳道调色板槽位索引（供上层映射到主题泳道令牌，支持按槽位数循环取模）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct LaneColorSlot(pub u8);

impl LaneColorSlot {
    /// 返回底层 8 位颜色槽位编号。
    #[must_use]
    pub const fn raw(self) -> u8 {
        self.0
    }

    /// 转为 `usize` 供主题层取模索引使用。
    #[must_use]
    pub const fn as_usize(self) -> usize {
        self.0 as usize
    }
}

/// 节点几何形态（用于视觉角色区分与高对比度双编码，不绑定任何垂直业务语义）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DagNodeGlyph {
    /// 实心圆点（常规节点）。
    #[default]
    SolidDot,
    /// 空心圆环（虚拟/占位/未定稿节点）。
    HollowRing,
    /// 双环圆点（汇聚/关键节点）。
    DoubleRing,
    /// 菱形标记（可选高对比度几何双编码形态）。
    Diamond,
}

/// 拓扑连线线型样式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum EdgeStyle {
    /// 常规实线。
    #[default]
    Solid,
    /// 虚线（如虚拟占位节点或软依赖连线）。
    Dashed,
}

/// 单行带内的一条泳道连线几何片段（在局部行高 `[0.0, row_height]` 坐标系内描述）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DagEdgeSegment {
    /// 贯穿整行的直通竖线（`y = 0 -> y = row_h`）。
    PassThrough {
        lane: LaneIndex,
        color: LaneColorSlot,
        style: EdgeStyle,
    },
    /// 跨行泳道左缩平移曲线（无本行节点参与，上行 `from_lane` -> 下行 `to_lane`）。
    LaneShift {
        from_lane: LaneIndex,
        to_lane: LaneIndex,
        color: LaneColorSlot,
        style: EdgeStyle,
    },
    /// 从行顶进入当前节点中心（`y = 0 -> y = mid`）。
    IncomingTop {
        lane: LaneIndex,
        color: LaneColorSlot,
        style: EdgeStyle,
    },
    /// 从当前节点中心向下延伸至行底（`y = mid -> y = row_h`）。
    OutgoingBottom {
        lane: LaneIndex,
        color: LaneColorSlot,
        style: EdgeStyle,
    },
    /// 从其他泳道顶边汇聚到当前节点中心（来源泳道顶边 -> 节点中心）。
    MergeIn {
        from_lane: LaneIndex,
        to_lane: LaneIndex,
        color: LaneColorSlot,
        style: EdgeStyle,
    },
    /// 从当前节点中心分叉/汇出到其他泳道底边（节点中心 -> 目标泳道底边）。
    ForkOut {
        from_lane: LaneIndex,
        to_lane: LaneIndex,
        color: LaneColorSlot,
        style: EdgeStyle,
    },
    /// 预留扩展变体：超长跨度边截断与跳转指示（首版引擎不自动生成）。
    TruncatedJump {
        lane: LaneIndex,
        color: LaneColorSlot,
        span_rows: u32,
        style: EdgeStyle,
    },
}

impl DagEdgeSegment {
    /// 返回用于稳定绘制顺序的 z-order 层级键（直通线 < 平移线 < 节点竖线 < 弯道 < 跳转标记）。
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

/// 拓扑布局输入节点（按展示行序排列，通常为子在上、父在下的逆拓扑序）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DagInputNode<'a> {
    /// 跨帧稳定的逻辑节点标识。
    pub id: DagNodeId,
    /// 有序父节点列表（首项为主干优先父边，其余为附加汇出父边）。
    pub parents: &'a [DagNodeId],
    /// 可选外部颜色槽位提示；`None` 时沿主干继承或由布局器循环分配。
    pub preferred_color: Option<LaneColorSlot>,
    /// 节点几何形态（默认 [`DagNodeGlyph::SolidDot`]）。
    pub glyph: DagNodeGlyph,
    /// 从该节点向下连出边的默认线型（默认 [`EdgeStyle::Solid`]）。
    pub edge_style: EdgeStyle,
}

impl<'a> DagInputNode<'a> {
    /// 使用默认实心圆点与实线样式构造一个输入节点。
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

    /// 指定外部颜色槽位提示。
    #[must_use]
    pub const fn with_color(mut self, color: LaneColorSlot) -> Self {
        self.preferred_color = Some(color);
        self
    }

    /// 指定节点几何形态。
    #[must_use]
    pub const fn with_glyph(mut self, glyph: DagNodeGlyph) -> Self {
        self.glyph = glyph;
        self
    }

    /// 指定本节点向下连出边的线型样式。
    #[must_use]
    pub const fn with_edge_style(mut self, edge_style: EdgeStyle) -> Self {
        self.edge_style = edge_style;
        self
    }
}

/// 单行预计算完成的紧凑泳道布局切片（供虚拟滚动窗口 O(1) 随机访问）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DagRowLayout {
    /// 当前行对应的逻辑节点标识。
    pub id: DagNodeId,
    /// 当前节点所在的泳道列索引。
    pub lane: LaneIndex,
    /// 当前节点采用的泳道颜色槽位。
    pub color: LaneColorSlot,
    /// 当前节点的几何形态。
    pub glyph: DagNodeGlyph,
    /// 本行内全部连线片段（已按 z-order 排序，内联 8 槽避免常规宽度下的堆分配）。
    pub segments: SmallVec<[DagEdgeSegment; 8]>,
    /// 本行活跃最大泳道数（覆盖行顶、节点与行底所需列宽）。
    pub active_lanes: u16,
}

/// 底部边界尚未被后续输入闭合的开放尾边描述（缺父节点或分页截断降级结果）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct DagOpenTail {
    /// 仍在等待的缺失父节点标识。
    pub expected_parent: DagNodeId,
    /// 该开放尾边在当前流底部所处的泳道列。
    pub lane: LaneIndex,
    /// 该开放尾边继承的泳道颜色槽位。
    pub color: LaneColorSlot,
    /// 该开放尾边的线型样式。
    pub style: EdgeStyle,
}

/// 一次性布局输出快照。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DagLayoutResult {
    /// 逐行布局结果（与输入行序一一对应）。
    pub rows: Vec<DagRowLayout>,
    /// 全表峰值活跃泳道数。
    pub max_lanes: u16,
    /// 末尾仍未闭合的开放尾边列表（按泳道列升序排列）。
    pub open_tails: Vec<DagOpenTail>,
}
