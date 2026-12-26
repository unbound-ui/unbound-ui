use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;

use crate::types::{
    DEFAULT_PALETTE_SLOTS, DagEdgeSegment, DagInputNode, DagLayoutResult, DagNodeId, DagOpenTail,
    DagRowLayout, EdgeStyle, LaneColorSlot, LaneIndex,
};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct ActiveLane {
    expected_node: DagNodeId,
    color: LaneColorSlot,
    style: EdgeStyle,
}

#[derive(Clone, Debug)]
pub struct DagLayoutEngine {
    lanes: Vec<Option<ActiveLane>>,
    next_lanes_scratch: Vec<Option<ActiveLane>>,
    matching_lanes_scratch: Vec<usize>,
    continuing_scratch: Vec<(usize, ActiveLane)>,
    unique_parents_scratch: Vec<DagNodeId>,
    seen_parents_scratch: FxHashSet<DagNodeId>,
    expected_lane_scratch: FxHashMap<DagNodeId, usize>,
    rows: Vec<DagRowLayout>,
    row_by_id: FxHashMap<DagNodeId, usize>,
    max_lanes: u16,
    palette_slots: u8,
    next_color: u8,
}

impl Default for DagLayoutEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl DagLayoutEngine {
    #[must_use]
    pub fn new() -> Self {
        Self::with_palette_slots(DEFAULT_PALETTE_SLOTS)
    }

    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        let mut row_by_id = FxHashMap::default();
        row_by_id.reserve(capacity);
        Self {
            lanes: Vec::new(),
            next_lanes_scratch: Vec::new(),
            matching_lanes_scratch: Vec::new(),
            continuing_scratch: Vec::new(),
            unique_parents_scratch: Vec::new(),
            seen_parents_scratch: FxHashSet::default(),
            expected_lane_scratch: FxHashMap::default(),
            rows: Vec::with_capacity(capacity),
            row_by_id,
            max_lanes: 0,
            palette_slots: DEFAULT_PALETTE_SLOTS,
            next_color: 0,
        }
    }

    #[must_use]
    pub fn with_palette_slots(palette_slots: u8) -> Self {
        Self {
            lanes: Vec::new(),
            next_lanes_scratch: Vec::new(),
            matching_lanes_scratch: Vec::new(),
            continuing_scratch: Vec::new(),
            unique_parents_scratch: Vec::new(),
            seen_parents_scratch: FxHashSet::default(),
            expected_lane_scratch: FxHashMap::default(),
            rows: Vec::new(),
            row_by_id: FxHashMap::default(),
            max_lanes: 0,
            palette_slots: palette_slots.max(1),
            next_color: 0,
        }
    }

    #[must_use]
    pub fn layout_all(nodes: &[DagInputNode<'_>]) -> DagLayoutResult {
        let mut engine = Self::with_capacity(nodes.len());
        engine.push_batch(nodes);
        engine.into_result()
    }

    pub fn push_batch(&mut self, nodes: &[DagInputNode<'_>]) {
        self.rows.reserve(nodes.len());
        self.row_by_id.reserve(nodes.len());
        for node in nodes {
            self.push_node(node);
        }
    }

    pub fn push_node(&mut self, input: &DagInputNode<'_>) -> usize {
        let row_index = self.rows.len();
        let pre_len = self.lanes.len();
        let mut segments: SmallVec<[DagEdgeSegment; 8]> = SmallVec::new();

        self.matching_lanes_scratch.clear();
        for (idx, slot) in self.lanes.iter().enumerate() {
            if let Some(active) = slot
                && active.expected_node == input.id
            {
                self.matching_lanes_scratch.push(idx);
            }
        }

        let (node_lane_idx, node_color) =
            if let Some(&first_idx) = self.matching_lanes_scratch.first() {
                let primary = self.lanes[first_idx].unwrap_or(ActiveLane {
                    expected_node: input.id,
                    color: LaneColorSlot(0),
                    style: input.edge_style,
                });
                segments.push(DagEdgeSegment::IncomingTop {
                    lane: to_lane_index(first_idx),
                    color: primary.color,
                    style: primary.style,
                });
                for &extra_idx in self.matching_lanes_scratch.iter().skip(1) {
                    if let Some(extra) = self.lanes[extra_idx] {
                        segments.push(DagEdgeSegment::MergeIn {
                            from_lane: to_lane_index(extra_idx),
                            to_lane: to_lane_index(first_idx),
                            color: extra.color,
                            style: extra.style,
                        });
                    }
                }
                for &idx in &self.matching_lanes_scratch {
                    self.lanes[idx] = None;
                }
                let color = input.preferred_color.unwrap_or(primary.color);
                (first_idx, color)
            } else {
                let idx = first_free_slot(&self.lanes).unwrap_or_else(|| {
                    self.lanes.push(None);
                    self.lanes.len() - 1
                });
                let color = input.preferred_color.unwrap_or_else(|| self.alloc_color());
                (idx, color)
            };

        self.continuing_scratch.clear();
        for (idx, slot) in self.lanes.iter().enumerate() {
            if let Some(active) = *slot {
                self.continuing_scratch.push((idx, active));
            }
        }

        deduplicate_parents_into(
            input.id,
            input.parents,
            &mut self.unique_parents_scratch,
            &mut self.seen_parents_scratch,
        );

        let next_len = self.lanes.len().max(node_lane_idx + 1);
        self.next_lanes_scratch.clear();
        self.next_lanes_scratch.resize(next_len, None);
        let mut first_parent_inherited = false;
        if let Some(&first_parent) = self.unique_parents_scratch.first() {
            let already_continuing = self
                .continuing_scratch
                .iter()
                .any(|(_, active)| active.expected_node == first_parent);
            if !already_continuing {
                self.next_lanes_scratch[node_lane_idx] = Some(ActiveLane {
                    expected_node: first_parent,
                    color: node_color,
                    style: input.edge_style,
                });
                segments.push(DagEdgeSegment::OutgoingBottom {
                    lane: to_lane_index(node_lane_idx),
                    color: node_color,
                    style: input.edge_style,
                });
                first_parent_inherited = true;
            }
        }

        let mut next_free = 0usize;
        for &(old_idx, active) in &self.continuing_scratch {
            while next_free < old_idx && self.next_lanes_scratch[next_free].is_some() {
                next_free += 1;
            }
            let target_idx = next_free;
            self.next_lanes_scratch[target_idx] = Some(active);
            next_free = target_idx + 1;
            if target_idx == old_idx {
                segments.push(DagEdgeSegment::PassThrough {
                    lane: to_lane_index(old_idx),
                    color: active.color,
                    style: active.style,
                });
            } else {
                segments.push(DagEdgeSegment::LaneShift {
                    from_lane: to_lane_index(old_idx),
                    to_lane: to_lane_index(target_idx),
                    color: active.color,
                    style: active.style,
                });
            }
        }

        let start_parent_idx = usize::from(first_parent_inherited);
        let parent_count = self.unique_parents_scratch.len();
        let remaining_parents = parent_count.saturating_sub(start_parent_idx);
        let use_lane_index_map = self.next_lanes_scratch.len() > 16 && remaining_parents > 2;
        if use_lane_index_map {
            self.expected_lane_scratch.clear();
            self.expected_lane_scratch.reserve(
                self.next_lanes_scratch
                    .len()
                    .saturating_add(remaining_parents),
            );
            for (idx, slot) in self.next_lanes_scratch.iter().enumerate() {
                if let Some(active) = *slot {
                    self.expected_lane_scratch
                        .entry(active.expected_node)
                        .or_insert(idx);
                }
            }
        }
        for p_idx in start_parent_idx..parent_count {
            let parent_id = self.unique_parents_scratch[p_idx];
            let is_primary_parent = !first_parent_inherited && p_idx == start_parent_idx;
            let existing = if use_lane_index_map {
                self.expected_lane_scratch.get(&parent_id).copied()
            } else {
                self.next_lanes_scratch
                    .iter()
                    .position(|slot| slot.is_some_and(|active| active.expected_node == parent_id))
            };
            if let Some(existing_idx) = existing {
                let existing_color =
                    self.next_lanes_scratch[existing_idx].map_or(node_color, |active| active.color);
                let edge_color = if is_primary_parent {
                    node_color
                } else {
                    existing_color
                };
                if existing_idx == node_lane_idx {
                    segments.push(DagEdgeSegment::OutgoingBottom {
                        lane: to_lane_index(node_lane_idx),
                        color: edge_color,
                        style: input.edge_style,
                    });
                } else {
                    segments.push(DagEdgeSegment::ForkOut {
                        from_lane: to_lane_index(node_lane_idx),
                        to_lane: to_lane_index(existing_idx),
                        color: edge_color,
                        style: input.edge_style,
                    });
                }
            } else {
                while next_free < self.next_lanes_scratch.len()
                    && self.next_lanes_scratch[next_free].is_some()
                {
                    next_free += 1;
                }
                let target_idx = if next_free < self.next_lanes_scratch.len() {
                    next_free
                } else {
                    self.next_lanes_scratch.push(None);
                    self.next_lanes_scratch.len() - 1
                };
                let fork_color = self.alloc_color();
                self.next_lanes_scratch[target_idx] = Some(ActiveLane {
                    expected_node: parent_id,
                    color: fork_color,
                    style: input.edge_style,
                });
                if use_lane_index_map {
                    self.expected_lane_scratch
                        .entry(parent_id)
                        .or_insert(target_idx);
                }
                next_free = target_idx + 1;
                if target_idx == node_lane_idx {
                    segments.push(DagEdgeSegment::OutgoingBottom {
                        lane: to_lane_index(node_lane_idx),
                        color: fork_color,
                        style: input.edge_style,
                    });
                } else {
                    segments.push(DagEdgeSegment::ForkOut {
                        from_lane: to_lane_index(node_lane_idx),
                        to_lane: to_lane_index(target_idx),
                        color: fork_color,
                        style: input.edge_style,
                    });
                }
            }
        }

        while matches!(self.next_lanes_scratch.last(), Some(None)) {
            self.next_lanes_scratch.pop();
        }
        let post_len = self.next_lanes_scratch.len();
        let active_lanes_usize = pre_len.max(post_len).max(node_lane_idx + 1);
        let active_lanes = u16::try_from(active_lanes_usize).unwrap_or(u16::MAX);
        self.max_lanes = self.max_lanes.max(active_lanes);
        std::mem::swap(&mut self.lanes, &mut self.next_lanes_scratch);

        segments.sort_by_key(|seg| seg.z_order());

        self.row_by_id.entry(input.id).or_insert(row_index);
        self.rows.push(DagRowLayout {
            id: input.id,
            lane: to_lane_index(node_lane_idx),
            color: node_color,
            glyph: input.glyph,
            segments,
            active_lanes,
        });

        row_index
    }

    #[must_use]
    pub fn rows(&self) -> &[DagRowLayout] {
        &self.rows
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    #[must_use]
    pub fn max_lanes(&self) -> u16 {
        self.max_lanes
    }

    #[must_use]
    pub fn row_index(&self, id: DagNodeId) -> Option<usize> {
        self.row_by_id.get(&id).copied()
    }

    #[must_use]
    pub fn open_tails(&self) -> Vec<DagOpenTail> {
        let active_count = self.lanes.iter().filter(|slot| slot.is_some()).count();
        let mut tails = Vec::with_capacity(active_count);
        for (idx, slot) in self.lanes.iter().enumerate() {
            if let Some(active) = *slot {
                tails.push(DagOpenTail {
                    expected_parent: active.expected_node,
                    lane: to_lane_index(idx),
                    color: active.color,
                    style: active.style,
                });
            }
        }
        tails
    }

    #[must_use]
    pub fn has_open_tails(&self) -> bool {
        self.lanes.iter().any(Option::is_some)
    }

    #[must_use]
    pub fn into_result(self) -> DagLayoutResult {
        let open_tails = self.open_tails();
        DagLayoutResult {
            rows: self.rows,
            max_lanes: self.max_lanes,
            open_tails,
        }
    }

    pub fn clear(&mut self) {
        self.lanes.clear();
        self.next_lanes_scratch.clear();
        self.matching_lanes_scratch.clear();
        self.continuing_scratch.clear();
        self.unique_parents_scratch.clear();
        self.seen_parents_scratch.clear();
        self.expected_lane_scratch.clear();
        self.rows.clear();
        self.row_by_id.clear();
        self.max_lanes = 0;
        self.next_color = 0;
    }

    #[inline]
    fn alloc_color(&mut self) -> LaneColorSlot {
        let slot = LaneColorSlot(self.next_color);
        let next = self.next_color.wrapping_add(1);
        self.next_color = if next >= self.palette_slots { 0 } else { next };
        slot
    }
}

#[inline]
fn first_free_slot(lanes: &[Option<ActiveLane>]) -> Option<usize> {
    lanes.iter().position(Option::is_none)
}

#[inline]
fn to_lane_index(idx: usize) -> LaneIndex {
    LaneIndex(u16::try_from(idx).unwrap_or(u16::MAX))
}

fn deduplicate_parents_into(
    self_id: DagNodeId,
    parents: &[DagNodeId],
    out: &mut Vec<DagNodeId>,
    seen: &mut FxHashSet<DagNodeId>,
) {
    out.clear();
    if parents.is_empty() {
        return;
    }
    if parents.len() <= 8 {
        for &pid in parents {
            if pid != self_id && !out.contains(&pid) {
                out.push(pid);
            }
        }
    } else {
        seen.clear();
        seen.reserve(parents.len().saturating_add(1));
        seen.insert(self_id);
        out.reserve(parents.len());
        for &pid in parents {
            if seen.insert(pid) {
                out.push(pid);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use crate::{
        DagEdgeSegment, DagInputNode, DagLayoutEngine, DagNodeGlyph, DagNodeId, EdgeStyle,
        LaneColorSlot, LaneIndex,
    };

    #[test]
    fn linear_chain_stays_on_single_lane_with_trunk_inheritance() {
        let p2 = [DagNodeId(2)];
        let p3 = [DagNodeId(3)];
        let nodes = [
            DagInputNode::new(DagNodeId(1), &p2),
            DagInputNode::new(DagNodeId(2), &p3),
            DagInputNode::new(DagNodeId(3), &[]),
        ];

        let result = DagLayoutEngine::layout_all(&nodes);
        assert_eq!(result.max_lanes, 1);
        assert!(result.open_tails.is_empty());
        assert_eq!(result.rows.len(), 3);

        for (idx, row) in result.rows.iter().enumerate() {
            assert_eq!(row.lane, LaneIndex(0));
            assert_eq!(row.color, LaneColorSlot(0));
            assert_eq!(row.active_lanes, 1);
            assert_eq!(row.id, DagNodeId((idx + 1) as u64));
        }

        assert_eq!(
            result.rows[0].segments.as_slice(),
            &[DagEdgeSegment::OutgoingBottom {
                lane: LaneIndex(0),
                color: LaneColorSlot(0),
                style: EdgeStyle::Solid,
            }]
        );
        assert_eq!(
            result.rows[1].segments.as_slice(),
            &[
                DagEdgeSegment::IncomingTop {
                    lane: LaneIndex(0),
                    color: LaneColorSlot(0),
                    style: EdgeStyle::Solid,
                },
                DagEdgeSegment::OutgoingBottom {
                    lane: LaneIndex(0),
                    color: LaneColorSlot(0),
                    style: EdgeStyle::Solid,
                },
            ]
        );
        assert_eq!(
            result.rows[2].segments.as_slice(),
            &[DagEdgeSegment::IncomingTop {
                lane: LaneIndex(0),
                color: LaneColorSlot(0),
                style: EdgeStyle::Solid,
            }]
        );
    }

    #[test]
    fn fork_and_merge_diamond_converges_cleanly() {
        let p_merge = [DagNodeId(20), DagNodeId(30)];
        let p_base = [DagNodeId(40)];
        let nodes = [
            DagInputNode::new(DagNodeId(10), &p_merge).with_glyph(DagNodeGlyph::DoubleRing),
            DagInputNode::new(DagNodeId(20), &p_base),
            DagInputNode::new(DagNodeId(30), &p_base),
            DagInputNode::new(DagNodeId(40), &[]),
        ];

        let result = DagLayoutEngine::layout_all(&nodes);
        assert_eq!(result.max_lanes, 2);
        assert!(result.open_tails.is_empty());

        assert_eq!(result.rows[0].lane, LaneIndex(0));
        assert_eq!(result.rows[0].glyph, DagNodeGlyph::DoubleRing);
        assert!(result.rows[0].segments.contains(&DagEdgeSegment::ForkOut {
            from_lane: LaneIndex(0),
            to_lane: LaneIndex(1),
            color: LaneColorSlot(1),
            style: EdgeStyle::Solid,
        }));

        assert_eq!(result.rows[1].lane, LaneIndex(0));
        assert!(
            result.rows[1]
                .segments
                .contains(&DagEdgeSegment::PassThrough {
                    lane: LaneIndex(1),
                    color: LaneColorSlot(1),
                    style: EdgeStyle::Solid,
                })
        );

        assert_eq!(result.rows[2].lane, LaneIndex(1));
        assert!(result.rows[2].segments.contains(&DagEdgeSegment::ForkOut {
            from_lane: LaneIndex(1),
            to_lane: LaneIndex(0),
            color: LaneColorSlot(1),
            style: EdgeStyle::Solid,
        }));

        assert_eq!(result.rows[3].lane, LaneIndex(0));
        assert_eq!(result.rows[3].active_lanes, 1);
    }

    #[test]
    fn multi_parent_merge_allocates_distinct_lanes_and_compacts_leftward() {
        let p_multi = [DagNodeId(2), DagNodeId(3), DagNodeId(4)];
        let nodes = [
            DagInputNode::new(DagNodeId(1), &p_multi),
            DagInputNode::new(DagNodeId(2), &[]),
            DagInputNode::new(DagNodeId(3), &[]),
            DagInputNode::new(DagNodeId(4), &[]),
        ];

        let result = DagLayoutEngine::layout_all(&nodes);
        assert_eq!(result.max_lanes, 3);
        assert!(result.open_tails.is_empty());

        let row1_shifts: Vec<(u16, u16)> = result.rows[1]
            .segments
            .iter()
            .filter_map(|seg| match *seg {
                DagEdgeSegment::LaneShift {
                    from_lane, to_lane, ..
                } => Some((from_lane.raw(), to_lane.raw())),
                _ => None,
            })
            .collect();
        assert_eq!(row1_shifts, vec![(1, 0), (2, 1)]);

        assert_eq!(result.rows[2].lane, LaneIndex(0));
        assert!(
            result.rows[2]
                .segments
                .contains(&DagEdgeSegment::LaneShift {
                    from_lane: LaneIndex(1),
                    to_lane: LaneIndex(0),
                    color: LaneColorSlot(2),
                    style: EdgeStyle::Solid,
                })
        );

        assert_eq!(result.rows[3].lane, LaneIndex(0));
        assert_eq!(result.rows[3].active_lanes, 1);
    }

    #[test]
    fn dashed_edges_and_hollow_ring_glyph_propagate_to_child_segments() {
        let p_next = [DagNodeId(2)];
        let nodes = [
            DagInputNode::new(DagNodeId(1), &p_next)
                .with_glyph(DagNodeGlyph::HollowRing)
                .with_edge_style(EdgeStyle::Dashed),
            DagInputNode::new(DagNodeId(2), &[]).with_glyph(DagNodeGlyph::Diamond),
        ];

        let result = DagLayoutEngine::layout_all(&nodes);
        assert_eq!(result.rows[0].glyph, DagNodeGlyph::HollowRing);
        assert_eq!(result.rows[1].glyph, DagNodeGlyph::Diamond);
        assert!(
            result.rows[0]
                .segments
                .contains(&DagEdgeSegment::OutgoingBottom {
                    lane: LaneIndex(0),
                    color: LaneColorSlot(0),
                    style: EdgeStyle::Dashed,
                })
        );
        assert!(
            result.rows[1]
                .segments
                .contains(&DagEdgeSegment::IncomingTop {
                    lane: LaneIndex(0),
                    color: LaneColorSlot(0),
                    style: EdgeStyle::Dashed,
                })
        );
    }

    #[test]
    fn missing_parent_degrades_gracefully_to_open_tail() {
        let p1 = [DagNodeId(2), DagNodeId(999)];
        let p2 = [DagNodeId(888)];
        let nodes = [
            DagInputNode::new(DagNodeId(1), &p1),
            DagInputNode::new(DagNodeId(2), &p2),
        ];

        let mut engine = DagLayoutEngine::new();
        engine.push_batch(&nodes);

        assert!(engine.has_open_tails());
        let tails = engine.open_tails();
        assert_eq!(tails.len(), 2);
        assert_eq!(tails[0].expected_parent, DagNodeId(888));
        assert_eq!(tails[0].lane, LaneIndex(0));
        assert_eq!(tails[1].expected_parent, DagNodeId(999));
        assert_eq!(tails[1].lane, LaneIndex(1));

        let tail_page = [
            DagInputNode::new(DagNodeId(888), &[]),
            DagInputNode::new(DagNodeId(999), &[]),
        ];
        engine.push_batch(&tail_page);
        assert!(!engine.has_open_tails());
        assert_eq!(engine.row_index(DagNodeId(999)), Some(3));
    }

    #[test]
    fn incremental_push_batch_matches_one_shot_layout_identically() {
        let parents_store: Vec<Vec<DagNodeId>> = vec![
            vec![DagNodeId(2), DagNodeId(3)],
            vec![DagNodeId(4)],
            vec![DagNodeId(4), DagNodeId(5)],
            vec![DagNodeId(6)],
            vec![DagNodeId(6), DagNodeId(7)],
            vec![DagNodeId(8)],
            vec![DagNodeId(8)],
            vec![DagNodeId(9), DagNodeId(10)],
            vec![DagNodeId(11)],
            vec![DagNodeId(11)],
            vec![DagNodeId(9999)],
        ];
        let nodes: Vec<DagInputNode<'_>> = parents_store
            .iter()
            .enumerate()
            .map(|(i, ps)| {
                let mut n = DagInputNode::new(DagNodeId((i + 1) as u64), ps.as_slice());
                if i == 0 {
                    n = n.with_edge_style(EdgeStyle::Dashed);
                }
                n
            })
            .collect();

        let expected = DagLayoutEngine::layout_all(&nodes);

        for chunk_size in [1usize, 2, 3, 5, 7] {
            let mut inc = DagLayoutEngine::new();
            for chunk in nodes.chunks(chunk_size) {
                inc.push_batch(chunk);
            }
            let actual = inc.into_result();
            assert_eq!(
                actual, expected,
                "push_batch(chunk_size={chunk_size}) must match layout_all identically"
            );
        }
    }

    #[test]
    fn reserved_truncated_jump_variant_preserves_topmost_z_order() {
        let jump = DagEdgeSegment::TruncatedJump {
            lane: LaneIndex(2),
            color: LaneColorSlot(3),
            span_rows: 42,
            style: EdgeStyle::Dashed,
        };
        let pass = DagEdgeSegment::PassThrough {
            lane: LaneIndex(0),
            color: LaneColorSlot(0),
            style: EdgeStyle::Solid,
        };
        assert!(jump.z_order() > pass.z_order());
    }

    #[test]
    fn hundred_thousand_nodes_layout_is_linear_and_deterministic() {
        const COUNT: usize = 100_000;
        let mut parents_buf: Vec<[DagNodeId; 2]> = Vec::with_capacity(COUNT);
        let mut parent_lens: Vec<usize> = Vec::with_capacity(COUNT);

        for i in 0..COUNT {
            let id = i as u64;
            if i + 1 == COUNT {
                parents_buf.push([DagNodeId(0), DagNodeId(0)]);
                parent_lens.push(0);
            } else if i % 16 == 0 && i + 4 < COUNT {
                parents_buf.push([DagNodeId(id + 1), DagNodeId(id + 4)]);
                parent_lens.push(2);
            } else {
                parents_buf.push([DagNodeId(id + 1), DagNodeId(0)]);
                parent_lens.push(1);
            }
        }

        let nodes: Vec<DagInputNode<'_>> = (0..COUNT)
            .map(|i| DagInputNode::new(DagNodeId(i as u64), &parents_buf[i][..parent_lens[i]]))
            .collect();

        let started = Instant::now();
        let res_a = DagLayoutEngine::layout_all(&nodes);
        let elapsed = started.elapsed();

        assert_eq!(res_a.rows.len(), COUNT);
        assert!(res_a.open_tails.is_empty());
        assert!(
            res_a.max_lanes <= 4,
            "bounded fork/merge topology should keep lane width compact, got {}",
            res_a.max_lanes
        );
        assert!(
            elapsed.as_secs() < 5,
            "100k node layout should finish quickly in linear time, took {elapsed:?}"
        );

        let mut eng_b = DagLayoutEngine::with_capacity(COUNT);
        for chunk in nodes.chunks(4096) {
            eng_b.push_batch(chunk);
        }
        let res_b = eng_b.into_result();
        assert_eq!(res_a.max_lanes, res_b.max_lanes);
        assert_eq!(res_a.rows[0], res_b.rows[0]);
        assert_eq!(res_a.rows[COUNT / 2], res_b.rows[COUNT / 2]);
        assert_eq!(res_a.rows[COUNT - 1], res_b.rows[COUNT - 1]);
    }

    #[test]
    fn self_loops_cycles_isolated_nodes_and_duplicate_parents_are_guarded() {
        let p_self_and_dup = [DagNodeId(1), DagNodeId(2), DagNodeId(2), DagNodeId(1)];
        let p_back_edge = [DagNodeId(1)];
        let nodes = [
            DagInputNode::new(DagNodeId(1), &p_self_and_dup),
            DagInputNode::new(DagNodeId(100), &[]),
            DagInputNode::new(DagNodeId(2), &p_back_edge),
            DagInputNode::new(DagNodeId(200), &[]),
        ];

        let result = DagLayoutEngine::layout_all(&nodes);
        assert_eq!(result.rows.len(), 4);
        assert_eq!(result.rows[1].lane, LaneIndex(1));
        assert_eq!(result.rows[1].segments.len(), 1);
        assert!(matches!(
            result.rows[1].segments[0],
            DagEdgeSegment::PassThrough {
                lane: LaneIndex(0),
                ..
            }
        ));
        assert_eq!(result.rows[3].lane, LaneIndex(1));
        assert_eq!(result.rows[3].segments.len(), 1);
        assert!(matches!(
            result.rows[3].segments[0],
            DagEdgeSegment::PassThrough {
                lane: LaneIndex(0),
                ..
            }
        ));

        let solo = DagLayoutEngine::layout_all(&[DagInputNode::new(DagNodeId(42), &[])]);
        assert_eq!(solo.rows.len(), 1);
        assert!(solo.rows[0].segments.is_empty());
        assert!(solo.open_tails.is_empty());
        assert_eq!(result.open_tails.len(), 1);
        assert_eq!(result.open_tails[0].expected_parent, DagNodeId(1));
    }

    #[test]
    fn wide_fan_out_and_clear_reuse_preserve_determinism_and_compaction() {
        let fan_out: Vec<DagNodeId> = (2..=19)
            .map(DagNodeId)
            .chain([DagNodeId(1), DagNodeId(5), DagNodeId(19)])
            .collect();
        let mut nodes = Vec::with_capacity(19);
        nodes.push(DagInputNode::new(DagNodeId(1), &fan_out));
        for id in 2..=19 {
            nodes.push(DagInputNode::new(DagNodeId(id), &[]));
        }

        let mut engine = DagLayoutEngine::with_capacity(nodes.len());
        engine.push_batch(&nodes);
        let first_rows = engine.rows().to_vec();
        let first_max_lanes = engine.max_lanes();
        assert_eq!(first_max_lanes, 18);
        assert!(!engine.has_open_tails());
        assert_eq!(first_rows.last().unwrap().lane, LaneIndex(0));
        assert_eq!(first_rows.last().unwrap().active_lanes, 1);

        engine.clear();
        assert!(engine.is_empty());
        assert_eq!(engine.max_lanes(), 0);
        engine.push_batch(&nodes);
        assert_eq!(engine.rows(), first_rows.as_slice());
        assert_eq!(engine.max_lanes(), first_max_lanes);
    }

    #[test]
    fn palette_slots_zero_and_u8_max_wrap_without_panic() {
        let mut zero_pal = DagLayoutEngine::with_palette_slots(0);
        zero_pal.push_node(&DagInputNode::new(DagNodeId(1), &[]));
        zero_pal.push_node(&DagInputNode::new(DagNodeId(2), &[]));
        assert_eq!(zero_pal.rows()[0].color, LaneColorSlot(0));
        assert_eq!(zero_pal.rows()[1].color, LaneColorSlot(0));

        let mut max_pal = DagLayoutEngine::with_palette_slots(u8::MAX);
        for i in 0..260u64 {
            max_pal.push_node(&DagInputNode::new(DagNodeId(i), &[]));
        }
        assert_eq!(max_pal.rows()[254].color, LaneColorSlot(254));
        assert_eq!(max_pal.rows()[255].color, LaneColorSlot(0));
        assert_eq!(max_pal.rows()[256].color, LaneColorSlot(1));
    }

    #[test]
    fn wide_fan_out_and_merge_above_index_map_threshold_converges() {
        const WIDTH: u64 = 64;
        let fan_out_parents: Vec<DagNodeId> = (2..=WIDTH + 1).map(DagNodeId).collect();
        let merge_target = [DagNodeId(WIDTH + 2)];
        let mut nodes = Vec::with_capacity(WIDTH as usize + 2);
        nodes.push(DagInputNode::new(DagNodeId(1), &fan_out_parents));
        for id in 2..=WIDTH + 1 {
            nodes.push(DagInputNode::new(DagNodeId(id), &merge_target));
        }
        nodes.push(DagInputNode::new(DagNodeId(WIDTH + 2), &[]));

        let mut engine = DagLayoutEngine::with_capacity(nodes.len());
        engine.push_batch(&nodes);
        let first = engine.rows().to_vec();
        assert_eq!(engine.max_lanes(), WIDTH as u16);
        assert!(!engine.has_open_tails());
        assert_eq!(first.last().map(|r| r.lane), Some(LaneIndex(0)));
        assert_eq!(first.last().map(|r| r.active_lanes), Some(1));

        engine.clear();
        engine.push_batch(&nodes);
        assert_eq!(engine.rows(), first.as_slice());
        assert_eq!(engine.max_lanes(), WIDTH as u16);
    }
}
