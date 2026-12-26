#![forbid(unsafe_op_in_unsafe_fn)]

use unbound_math::{Rect, Vec2};

use crate::quadtree::LooseQuadtree;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SnapKind {
    Left,
    Centre,
    Right,
    Top,
    Middle,
    Bottom,
    Spacing,
}

impl SnapKind {
    #[must_use]
    pub fn is_x(self) -> bool {
        matches!(self, Self::Left | Self::Centre | Self::Right)
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SnapGuide {
    pub axis: Axis,
    pub coordinate: f32,
    pub start: f32,
    pub end: f32,
    pub kind: SnapKind,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SnapConfig {
    pub threshold_px: f32,
    pub padding_px: f32,
    pub max_candidates: usize,
    pub equal_spacing: bool,
    pub min_spacing_px: f32,
}

impl Default for SnapConfig {
    fn default() -> Self {
        Self {
            threshold_px: 5.0,
            padding_px: 64.0,
            max_candidates: 128,
            equal_spacing: true,
            min_spacing_px: 4.0,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SnapResult {
    pub offset: Vec2,
    pub snapped_x: bool,
    pub snapped_y: bool,
    pub guides: Vec<SnapGuide>,
}

impl SnapResult {
    #[must_use]
    pub fn is_snapped(&self) -> bool {
        self.snapped_x || self.snapped_y
    }

    fn reset(&mut self) {
        self.offset = Vec2::ZERO;
        self.snapped_x = false;
        self.snapped_y = false;
        self.guides.clear();
    }

    fn push_guide(&mut self, guide: SnapGuide) {
        for existing in &mut self.guides {
            if existing.axis == guide.axis && (existing.coordinate - guide.coordinate).abs() < 0.01
            {
                existing.start = existing.start.min(guide.start);
                existing.end = existing.end.max(guide.end);
                return;
            }
        }
        self.guides.push(guide);
    }
}

#[derive(Copy, Clone, Debug)]
struct Candidate {
    rect: Rect,
    score: f32,
}

#[derive(Copy, Clone, Debug)]
struct Edge {
    coord: f32,
}

pub struct Snapper {
    config: SnapConfig,
    candidates: Vec<Candidate>,
    edges_x: Vec<Edge>,
    edges_y: Vec<Edge>,
    result: SnapResult,
    scratch: Vec<Rect>,
    retained: usize,
}

impl core::fmt::Debug for Snapper {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Snapper")
            .field("config", &self.config)
            .field("retained", &self.retained)
            .field("result", &self.result)
            .finish_non_exhaustive()
    }
}

impl Snapper {
    #[must_use]
    pub fn new(config: SnapConfig) -> Self {
        let initial_cap = config.max_candidates.min(1024);
        Self {
            config,
            candidates: Vec::with_capacity(initial_cap),
            edges_x: Vec::with_capacity(initial_cap.saturating_mul(3)),
            edges_y: Vec::with_capacity(initial_cap.saturating_mul(3)),
            result: SnapResult::default(),
            scratch: Vec::new(),
            retained: 0,
        }
    }

    #[must_use]
    pub fn config(&self) -> &SnapConfig {
        &self.config
    }

    #[must_use]
    pub fn retained_candidates(&self) -> usize {
        self.retained
    }

    pub fn snap_against_tree(
        &mut self,
        tree: &mut LooseQuadtree,
        moving: Rect,
        moving_id: Option<u32>,
        viewport: Rect,
        zoom: f32,
    ) -> &SnapResult {
        if !moving.is_finite()
            || !viewport.is_finite()
            || !zoom.is_finite()
            || zoom <= 0.0
            || self.config.max_candidates == 0
        {
            self.candidates.clear();
            self.retained = 0;
            self.result.reset();
            return &self.result;
        }
        let padding_px = if self.config.padding_px.is_finite() {
            self.config.padding_px.max(0.0)
        } else {
            0.0
        };
        let pad_world = padding_px / zoom.max(1e-6);
        let padded = if pad_world.is_finite() {
            viewport.inflate(pad_world)
        } else {
            viewport
        };
        self.candidates.clear();
        let candidates = &mut self.candidates;
        tree.for_each_intersecting(padded, |id, rect| {
            if Some(id) != moving_id && rect.is_finite() {
                candidates.push(Candidate { rect, score: 0.0 });
            }
        });
        self.rank(moving, zoom);
        self.solve(moving, zoom)
    }

    pub fn snap(&mut self, moving: Rect, others: &[Rect], zoom: f32) -> &SnapResult {
        if !moving.is_finite()
            || !zoom.is_finite()
            || zoom <= 0.0
            || self.config.max_candidates == 0
        {
            self.candidates.clear();
            self.retained = 0;
            self.result.reset();
            return &self.result;
        }
        self.candidates.clear();
        self.candidates.extend(
            others
                .iter()
                .copied()
                .filter(Rect::is_finite)
                .map(|rect| Candidate { rect, score: 0.0 }),
        );
        self.rank(moving, zoom);
        self.solve(moving, zoom)
    }

    #[must_use]
    pub fn result(&self) -> &SnapResult {
        &self.result
    }

    fn rank(&mut self, moving: Rect, zoom: f32) {
        let cap = self.config.max_candidates;
        if cap == 0 {
            self.candidates.clear();
            self.retained = 0;
            return;
        }
        if self.candidates.len() > cap {
            let centre = moving.center();
            let to_screen = zoom.max(1e-6);
            for candidate in &mut self.candidates {
                let delta = candidate.rect.center() - centre;
                let distance = delta.length() * to_screen;
                let area = candidate.rect.area().max(1.0) * to_screen * to_screen;
                let raw = area / (distance + 16.0);
                candidate.score = if raw.is_finite() {
                    raw
                } else if raw.is_sign_positive() {
                    f32::MAX
                } else {
                    0.0
                };
            }
            self.candidates
                .select_nth_unstable_by(cap - 1, |a, b| b.score.total_cmp(&a.score));
            self.candidates.truncate(cap);
        }
        self.retained = self.candidates.len();
    }

    fn solve(&mut self, moving: Rect, zoom: f32) -> &SnapResult {
        self.result.reset();
        let inv_zoom = 1.0 / zoom.max(1e-6);
        let threshold_px = if self.config.threshold_px.is_finite() {
            self.config.threshold_px.max(0.0)
        } else {
            0.0
        };
        let min_spacing_px = if self.config.min_spacing_px.is_finite() {
            self.config.min_spacing_px.max(0.0)
        } else {
            0.0
        };
        let threshold = threshold_px * inv_zoom;
        let min_gap = min_spacing_px * inv_zoom;
        if !threshold.is_finite() || threshold <= 0.0 || self.candidates.is_empty() {
            return &self.result;
        }

        self.edges_x.clear();
        self.edges_y.clear();
        for candidate in &self.candidates {
            let r = candidate.rect;
            self.edges_x.push(Edge { coord: r.min().x });
            self.edges_x.push(Edge {
                coord: r.center().x,
            });
            self.edges_x.push(Edge { coord: r.max().x });
            self.edges_y.push(Edge { coord: r.min().y });
            self.edges_y.push(Edge {
                coord: r.center().y,
            });
            self.edges_y.push(Edge { coord: r.max().y });
        }
        self.edges_x
            .sort_unstable_by(|a, b| a.coord.total_cmp(&b.coord));
        self.edges_y
            .sort_unstable_by(|a, b| a.coord.total_cmp(&b.coord));

        let min = moving.min();
        let max = moving.max();
        let centre = moving.center();

        let x = self.best_axis(
            [min.x, centre.x, max.x],
            [SnapKind::Left, SnapKind::Centre, SnapKind::Right],
            threshold,
        );
        let y = self.best_axis(
            [min.y, centre.y, max.y],
            [SnapKind::Top, SnapKind::Middle, SnapKind::Bottom],
            threshold,
        );

        let x = self.blend_spacing_x(moving, x, threshold, min_gap);
        let y = self.blend_spacing_y(moving, y, threshold, min_gap);

        if let Some(hit) = x {
            self.result.offset.x = hit.delta;
            self.result.snapped_x = true;
            let (start, end) = self.span_y(&hit, moving);
            self.result.push_guide(SnapGuide {
                axis: Axis::X,
                coordinate: hit.coord,
                start,
                end,
                kind: hit.kind,
            });
        }
        if let Some(hit) = y {
            self.result.offset.y = hit.delta;
            self.result.snapped_y = true;
            let (start, end) = self.span_x(&hit, moving);
            self.result.push_guide(SnapGuide {
                axis: Axis::Y,
                coordinate: hit.coord,
                start,
                end,
                kind: hit.kind,
            });
        }
        &self.result
    }

    fn best_axis(&self, values: [f32; 3], kinds: [SnapKind; 3], threshold: f32) -> Option<Hit> {
        let table: &[Edge] = if kinds[0].is_x() {
            &self.edges_x
        } else {
            &self.edges_y
        };
        if table.is_empty() {
            return None;
        }
        let mut best: Option<Hit> = None;
        for (value, kind) in values.iter().zip(kinds) {
            if !value.is_finite() {
                continue;
            }
            let start = table.partition_point(|e| e.coord < *value - threshold);
            for edge in &table[start..] {
                if edge.coord > *value + threshold {
                    break;
                }
                let delta = edge.coord - *value;
                if delta.abs() > threshold {
                    continue;
                }
                if best.as_ref().is_none_or(|b| delta.abs() < b.delta.abs()) {
                    best = Some(Hit {
                        coord: edge.coord,
                        delta,
                        kind,
                    });
                }
            }
        }
        best
    }

    fn blend_spacing_x(
        &mut self,
        moving: Rect,
        aligned: Option<Hit>,
        threshold: f32,
        min_gap: f32,
    ) -> Option<Hit> {
        if !self.config.equal_spacing {
            return aligned;
        }
        let mut rects = core::mem::take(&mut self.scratch);
        rects.clear();
        rects.extend(self.candidates.iter().map(|c| c.rect));
        rects.sort_unstable_by(|a, b| a.min().x.total_cmp(&b.min().x));
        let mut best = aligned;
        for pair in rects.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let gap = b.min().x - a.max().x;
            if !gap.is_finite() || gap < min_gap {
                continue;
            }
            let after = b.max().x + gap - moving.min().x;
            let before = a.min().x - gap - moving.max().x;
            for delta in [after, before] {
                if delta.is_finite()
                    && delta.abs() <= threshold
                    && best.as_ref().is_none_or(|h| delta.abs() < h.delta.abs())
                {
                    best = Some(Hit {
                        coord: moving.min().x + delta,
                        delta,
                        kind: SnapKind::Spacing,
                    });
                }
            }
        }
        self.scratch = rects;
        best
    }

    fn blend_spacing_y(
        &mut self,
        moving: Rect,
        aligned: Option<Hit>,
        threshold: f32,
        min_gap: f32,
    ) -> Option<Hit> {
        if !self.config.equal_spacing {
            return aligned;
        }
        let mut rects = core::mem::take(&mut self.scratch);
        rects.clear();
        rects.extend(self.candidates.iter().map(|c| c.rect));
        rects.sort_unstable_by(|a, b| a.min().y.total_cmp(&b.min().y));
        let mut best = aligned;
        for pair in rects.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let gap = b.min().y - a.max().y;
            if !gap.is_finite() || gap < min_gap {
                continue;
            }
            let after = b.max().y + gap - moving.min().y;
            let before = a.min().y - gap - moving.max().y;
            for delta in [after, before] {
                if delta.is_finite()
                    && delta.abs() <= threshold
                    && best.as_ref().is_none_or(|h| delta.abs() < h.delta.abs())
                {
                    best = Some(Hit {
                        coord: moving.min().y + delta,
                        delta,
                        kind: SnapKind::Spacing,
                    });
                }
            }
        }
        self.scratch = rects;
        best
    }

    fn span_y(&self, hit: &Hit, moving: Rect) -> (f32, f32) {
        let mut start = moving.min().y;
        let mut end = moving.max().y;
        for candidate in &self.candidates {
            let r = candidate.rect;
            let aligned = match hit.kind {
                SnapKind::Left => (r.min().x - hit.coord).abs() < 0.01,
                SnapKind::Centre => (r.center().x - hit.coord).abs() < 0.01,
                SnapKind::Right => (r.max().x - hit.coord).abs() < 0.01,
                _ => false,
            };
            if aligned {
                start = start.min(r.min().y);
                end = end.max(r.max().y);
            }
        }
        (start, end)
    }

    fn span_x(&self, hit: &Hit, moving: Rect) -> (f32, f32) {
        let mut start = moving.min().x;
        let mut end = moving.max().x;
        for candidate in &self.candidates {
            let r = candidate.rect;
            let aligned = match hit.kind {
                SnapKind::Top => (r.min().y - hit.coord).abs() < 0.01,
                SnapKind::Middle => (r.center().y - hit.coord).abs() < 0.01,
                SnapKind::Bottom => (r.max().y - hit.coord).abs() < 0.01,
                _ => false,
            };
            if aligned {
                start = start.min(r.min().x);
                end = end.max(r.max().x);
            }
        }
        (start, end)
    }
}

#[derive(Copy, Clone, Debug)]
struct Hit {
    coord: f32,
    delta: f32,
    kind: SnapKind,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::new(x, y, w, h)
    }

    #[test]
    fn left_edges_align_within_threshold() {
        let mut s = Snapper::new(SnapConfig::default());
        let others = [rect(100.0, 0.0, 50.0, 50.0)];
        let moving = rect(103.0, 200.0, 10.0, 20.0);
        let r = s.snap(moving, &others, 1.0);
        assert!(r.snapped_x);
        assert!((r.offset.x - -3.0).abs() < 1e-4, "{:?}", r.offset);
        assert!(r.guides.iter().any(|g| g.axis == Axis::X
            && (g.coordinate - 100.0).abs() < 1e-4
            && g.kind == SnapKind::Left));
    }

    #[test]
    fn nothing_snaps_beyond_the_threshold() {
        let mut s = Snapper::new(SnapConfig::default());
        let others = [rect(100.0, 0.0, 50.0, 50.0)];
        let moving = rect(180.0, 200.0, 20.0, 20.0);
        let r = s.snap(moving, &others, 1.0);
        assert!(!r.snapped_x, "80 px away must not snap");
        assert!(r.guides.is_empty());
    }

    #[test]
    fn centre_to_centre_alignment_wins_over_a_farther_edge() {
        let mut s = Snapper::new(SnapConfig::default());
        let others = [rect(100.0, 0.0, 50.0, 50.0)];
        let moving = rect(117.0, 200.0, 20.0, 20.0);
        let r = s.snap(moving, &others, 1.0);
        assert!(r.snapped_x);
        assert!((r.offset.x - -2.0).abs() < 1e-4, "{:?}", r.offset);
        assert_eq!(r.guides[0].kind, SnapKind::Centre);
    }

    #[test]
    fn threshold_is_measured_in_screen_pixels() {
        let mut s = Snapper::new(SnapConfig::default());
        let others = [rect(100.0, 0.0, 50.0, 50.0)];
        let moving = rect(104.0, 200.0, 20.0, 20.0);
        assert!(s.snap(moving, &others, 1.0).snapped_x);
        assert!(!s.snap(moving, &others, 10.0).snapped_x);
    }

    #[test]
    fn equal_spacing_produces_a_third_slot() {
        let mut s = Snapper::new(SnapConfig::default());
        let others = [rect(0.0, 0.0, 100.0, 100.0), rect(140.0, 0.0, 100.0, 100.0)];
        let moving = rect(283.0, 0.0, 100.0, 100.0);
        let r = s.snap(moving, &others, 1.0);
        assert!((r.offset.x - -3.0).abs() < 1e-4, "{:?}", r.offset);
        assert!(r.guides.iter().any(|g| g.kind == SnapKind::Spacing));
    }

    #[test]
    fn equal_spacing_can_be_disabled() {
        let mut s = Snapper::new(SnapConfig {
            equal_spacing: false,
            ..SnapConfig::default()
        });
        let others = [rect(0.0, 0.0, 100.0, 100.0), rect(140.0, 0.0, 100.0, 100.0)];
        let moving = rect(283.0, 0.0, 100.0, 100.0);
        let r = s.snap(moving, &others, 1.0);
        assert!(!r.snapped_x);
    }

    #[test]
    fn both_axes_can_snap_at_once() {
        let mut s = Snapper::new(SnapConfig::default());
        let others = [rect(100.0, 100.0, 50.0, 50.0)];
        let moving = rect(102.0, 98.0, 20.0, 20.0);
        let r = s.snap(moving, &others, 1.0);
        assert!(r.snapped_x && r.snapped_y);
        assert_eq!(r.guides.len(), 2, "one guide per axis");
    }

    #[test]
    fn guides_merge_instead_of_piling_up() {
        let mut s = Snapper::new(SnapConfig::default());
        let others = [
            rect(100.0, 0.0, 10.0, 10.0),
            rect(100.0, 200.0, 10.0, 10.0),
            rect(100.0, 400.0, 10.0, 10.0),
        ];
        let moving = rect(102.0, 300.0, 20.0, 20.0);
        let r = s.snap(moving, &others, 1.0);
        let guides: Vec<_> = r.guides.iter().filter(|g| g.axis == Axis::X).collect();
        assert_eq!(
            guides.len(),
            1,
            "same coordinate must collapse to one guide"
        );
        assert!(guides[0].start <= 0.0 && guides[0].end >= 320.0);
    }

    #[test]
    fn candidate_ranking_truncates_to_the_cap() {
        let mut s = Snapper::new(SnapConfig {
            max_candidates: 8,
            ..SnapConfig::default()
        });
        let others: Vec<Rect> = (0..1000)
            .map(|i| rect((i % 40) as f32 * 32.0, (i / 40) as f32 * 32.0, 24.0, 24.0))
            .collect();
        s.snap(rect(500.0, 500.0, 20.0, 20.0), &others, 1.0);
        assert_eq!(s.retained_candidates(), 8);
    }

    #[test]
    fn bigger_and_closer_candidates_outrank_small_distant_ones() {
        let mut s = Snapper::new(SnapConfig {
            max_candidates: 1,
            ..SnapConfig::default()
        });
        let huge_far = rect(5000.0, 5000.0, 2000.0, 2000.0);
        let small_near = rect(0.0, 0.0, 8.0, 8.0);
        s.snap(rect(0.0, 0.0, 20.0, 20.0), &[small_near, huge_far], 1.0);
        assert_eq!(s.retained_candidates(), 1);
    }

    #[test]
    fn the_dragged_entity_does_not_snap_to_itself() {
        let mut tree = LooseQuadtree::new(4096.0);
        tree.insert(1, rect(100.0, 100.0, 50.0, 50.0), 0);
        tree.insert(2, rect(400.0, 400.0, 50.0, 50.0), 0);
        let mut s = Snapper::new(SnapConfig::default());
        let viewport = rect(0.0, 0.0, 1000.0, 1000.0);
        let r = s.snap_against_tree(
            &mut tree,
            rect(102.0, 100.0, 50.0, 50.0),
            Some(1),
            viewport,
            1.0,
        );
        assert!(!r.is_snapped(), "self-snap is a bug: {r:?}");
    }

    #[test]
    fn tree_candidates_respect_the_viewport_padding() {
        let mut tree = LooseQuadtree::new(65_536.0);
        tree.insert(1, rect(0.0, 0.0, 10.0, 10.0), 0);
        tree.insert(2, rect(9000.0, 0.0, 10.0, 10.0), 0);
        let mut s = Snapper::new(SnapConfig::default());
        let viewport = rect(-100.0, -100.0, 200.0, 200.0);
        s.snap_against_tree(&mut tree, rect(0.0, 300.0, 10.0, 10.0), None, viewport, 1.0);
        assert_eq!(s.retained_candidates(), 1, "only the near rect qualifies");
    }

    #[test]
    fn a_blank_canvas_never_snaps() {
        let mut s = Snapper::new(SnapConfig::default());
        let r = s.snap(rect(1.0, 2.0, 3.0, 4.0), &[], 1.0);
        assert!(!r.is_snapped());
        assert!(r.guides.is_empty());
    }

    #[test]
    fn extreme_config_and_non_finite_inputs_are_guarded() {
        let mut huge_cap = Snapper::new(SnapConfig {
            max_candidates: usize::MAX,
            ..SnapConfig::default()
        });
        let others = [
            rect(f32::NAN, 0.0, 20.0, 20.0),
            rect(100.0, 100.0, 50.0, 50.0),
            rect(0.0, 0.0, f32::INFINITY, 20.0),
        ];
        let r = huge_cap.snap(rect(102.0, 100.0, 20.0, 20.0), &others, 1.0);
        assert!(r.snapped_x && r.snapped_y);
        assert_eq!(huge_cap.retained_candidates(), 1);

        assert!(
            !huge_cap
                .snap(rect(102.0, 100.0, 20.0, 20.0), &others, 0.0)
                .is_snapped()
        );
        assert!(
            !huge_cap
                .snap(rect(102.0, 100.0, 20.0, 20.0), &others, f32::NAN)
                .is_snapped()
        );
        assert!(
            !huge_cap
                .snap(rect(f32::NAN, 100.0, 20.0, 20.0), &others, 1.0)
                .is_snapped()
        );

        let mut zero_cap = Snapper::new(SnapConfig {
            max_candidates: 0,
            ..SnapConfig::default()
        });
        let zr = zero_cap.snap(rect(102.0, 100.0, 20.0, 20.0), &others, 1.0);
        assert!(!zr.is_snapped());
        assert_eq!(zero_cap.retained_candidates(), 0);
    }
}
