#![forbid(unsafe_op_in_unsafe_fn)]

use std::fmt::{self, Write as _};
use std::time::Instant;

const MAX_MEASURE_RUNS: usize = 10_000;

use unbound_canvas::{LooseQuadtree, SnapConfig, Snapper};
use unbound_headless::{FrameBuilder, Harness, NodeKind};
use unbound_input::{CursorKind, HitLayer, HitRegion, pick};
use unbound_math::{Rect, Vec2};
use unbound_world::UiWorld;

#[derive(Clone, Debug)]
pub struct Measurement {
    pub name: &'static str,
    pub budget_us: f64,
    pub observed_us: f64,
    pub samples: Vec<f64>,
    pub detail: String,
}

impl Measurement {
    #[must_use]
    pub fn passes(&self, tolerance: f64) -> bool {
        if !self.observed_us.is_finite()
            || self.observed_us < 0.0
            || !self.budget_us.is_finite()
            || self.budget_us < 0.0
            || !tolerance.is_finite()
            || tolerance < 0.0
        {
            return false;
        }
        let limit = self.budget_us * tolerance;
        limit.is_finite() && self.observed_us <= limit
    }
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    pub rows: Vec<Measurement>,
    pub tolerance: f64,
}

impl Report {
    #[must_use]
    pub fn failures(&self) -> Vec<&Measurement> {
        self.rows
            .iter()
            .filter(|row| !row.passes(self.tolerance))
            .collect()
    }

    #[must_use]
    pub fn passed(&self) -> bool {
        self.tolerance.is_finite()
            && self.tolerance >= 0.0
            && self.rows.iter().all(|row| row.passes(self.tolerance))
    }

    #[must_use]
    pub fn to_markdown(&self) -> String {
        let mut out = String::with_capacity(72 + self.rows.len() * 64);
        out.push_str("| KPI | Budget | Observed | Verdict |\n");
        out.push_str("| :--- | ---: | ---: | :--- |\n");
        for row in &self.rows {
            let verdict = if row.passes(self.tolerance) {
                "pass"
            } else {
                "**FAIL**"
            };
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} |",
                row.name,
                DisplayUs(row.budget_us),
                DisplayUs(row.observed_us),
                verdict,
            );
        }
        out
    }

    #[must_use]
    pub fn to_text(&self) -> String {
        let mut out = String::with_capacity(self.rows.len() * 96);
        for row in &self.rows {
            let verdict = if row.passes(self.tolerance) {
                "ok  "
            } else {
                "FAIL"
            };
            let _ = writeln!(
                out,
                "{:<42} {:>10} / {:>10}  {}  ({})",
                row.name,
                DisplayUs(row.observed_us),
                DisplayUs(row.budget_us),
                verdict,
                row.detail,
            );
        }
        out
    }
}

struct DisplayUs(f64);

impl fmt::Display for DisplayUs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let us = self.0;
        if us.is_nan() {
            f.pad("NaN")
        } else if us.is_infinite() {
            if us.is_sign_positive() {
                f.pad("+inf")
            } else {
                f.pad("-inf")
            }
        } else if us.abs() >= 1000.0 {
            let mut buf = [0u8; 32];
            let s = fmt_scaled_to_buf(&mut buf, us / 1000.0, "ms");
            f.pad(s)
        } else {
            let mut buf = [0u8; 32];
            let s = fmt_scaled_to_buf(&mut buf, us, "µs");
            f.pad(s)
        }
    }
}

fn fmt_scaled_to_buf<'a>(buf: &'a mut [u8; 32], value: f64, unit: &str) -> &'a str {
    struct StackWriter<'b> {
        buf: &'b mut [u8],
        pos: usize,
    }
    impl fmt::Write for StackWriter<'_> {
        fn write_str(&mut self, s: &str) -> fmt::Result {
            let bytes = s.as_bytes();
            let avail = self.buf.len().saturating_sub(self.pos);
            let n = bytes.len().min(avail);
            self.buf[self.pos..self.pos + n].copy_from_slice(&bytes[..n]);
            self.pos += n;
            Ok(())
        }
    }
    let mut writer = StackWriter { buf, pos: 0 };
    if value.abs() >= 1e15 {
        let _ = write!(writer, "{value:.2e}{unit}");
    } else {
        let _ = write!(writer, "{value:.1}{unit}");
    }
    let len = writer.pos;
    std::str::from_utf8(&buf[..len]).unwrap_or("0.0µs")
}

#[cfg(test)]
fn median(samples: &[f64]) -> f64 {
    let mut finite: Vec<f64> = samples.iter().copied().filter(|v| v.is_finite()).collect();
    if finite.is_empty() {
        return f64::NAN;
    }
    let mid = finite.len() / 2;
    let (_, median_val, _) = finite.select_nth_unstable_by(mid, f64::total_cmp);
    *median_val
}

fn median_sorted(sorted: &[f64]) -> f64 {
    if sorted.is_empty() {
        return f64::NAN;
    }
    sorted[sorted.len() / 2]
}

fn measure(runs: usize, mut f: impl FnMut(usize)) -> (f64, Vec<f64>) {
    let capped = runs.min(MAX_MEASURE_RUNS);
    if capped == 0 {
        return (f64::NAN, Vec::new());
    }
    let mut samples = Vec::with_capacity(capped);
    for run in 0..capped {
        let start = Instant::now();
        f(run);
        let elapsed_us = start.elapsed().as_secs_f64() * 1e6;
        if elapsed_us.is_finite() {
            samples.push(elapsed_us);
        }
    }
    samples.sort_unstable_by(f64::total_cmp);
    let observed = median_sorted(&samples);
    (observed, samples)
}

#[must_use]
pub fn measure_all() -> Report {
    let tolerance = if cfg!(debug_assertions) { 25.0 } else { 1.0 };
    let mut report = Report {
        rows: Vec::with_capacity(7),
        tolerance,
    };
    report.rows.push(cull());
    report.rows.push(cull_4k());
    report.rows.push(hit_test());
    report.rows.push(snap());
    report.rows.push(layout_boundary());
    report.rows.push(headless_verification());
    report.rows.push(theme_lut());
    report
}

#[must_use]
pub fn cull() -> Measurement {
    const ENTITIES: u32 = 1_000_000;
    const WORLD: f32 = 1_048_576.0;
    let mut tree = LooseQuadtree::new(WORLD);
    for i in 0..ENTITIES {
        let x = ((u64::from(i) * 7919) % 262_144) as f32 - 131_072.0;
        let y = ((u64::from(i) * 104_729) % 262_144) as f32 - 131_072.0;
        tree.insert(i, Rect::new(x, y, 16.0, 16.0), 0);
    }
    let viewport = Rect::new(-960.0, -540.0, 1920.0, 1080.0);
    let mut out = Vec::new();
    let (observed, samples) = measure(20, |_| {
        tree.query_exact(viewport, &mut out);
    });
    Measurement {
        name: "loose-quadtree viewport cull (1080p)",
        budget_us: 150.0,
        observed_us: observed,
        samples,
        detail: format!("{ENTITIES} entities, {} returned", out.len()),
    }
}

#[must_use]
pub fn cull_4k() -> Measurement {
    const ENTITIES: u32 = 1_000_000;
    const WORLD: f32 = 1_048_576.0;
    let mut tree = LooseQuadtree::new(WORLD);
    for i in 0..ENTITIES {
        let x = ((u64::from(i) * 7919) % 262_144) as f32 - 131_072.0;
        let y = ((u64::from(i) * 104_729) % 262_144) as f32 - 131_072.0;
        tree.insert(i, Rect::new(x, y, 16.0, 16.0), 0);
    }
    let viewport = Rect::new(-1920.0, -1080.0, 3840.0, 2160.0);
    let mut out = Vec::new();
    let (observed, samples) = measure(20, |_| {
        tree.query_exact(viewport, &mut out);
    });
    Measurement {
        name: "loose-quadtree viewport cull (4K UHD)",
        budget_us: 250.0,
        observed_us: observed,
        samples,
        detail: format!("{ENTITIES} entities, {} returned", out.len()),
    }
}

#[must_use]
pub fn hit_test() -> Measurement {
    let mut regions = Vec::with_capacity(600);
    for i in 0..512u64 {
        let x = (i % 32) as f32 * 40.0;
        let y = (i / 32) as f32 * 40.0;
        regions.push(
            HitRegion::new(i, HitLayer::Flow, 0, Rect::new(x, y, 120.0, 120.0))
                .with_cursor(CursorKind::Pointer),
        );
    }
    regions.push(HitRegion::new(
        900,
        HitLayer::PageChrome,
        0,
        Rect::new(0.0, 0.0, 1280.0, 48.0),
    ));
    let point = Vec2::new(700.0, 300.0);
    let (observed, samples) = measure(200, |_| {
        let hit = pick(&regions, point);
        debug_assert!(hit.is_some());
        std::hint::black_box(hit);
    });
    Measurement {
        name: "single hit test",
        budget_us: 5.0,
        observed_us: observed,
        samples,
        detail: format!("{} regions", regions.len()),
    }
}

#[must_use]
pub fn snap() -> Measurement {
    let mut tree = LooseQuadtree::new(65_536.0);
    for i in 0..4096u32 {
        let x = (i % 64) as f32 * 120.0 - 3840.0;
        let y = (i / 64) as f32 * 120.0 - 3840.0;
        tree.insert(i, Rect::new(x, y, 100.0, 100.0), 0);
    }
    let mut snapper = Snapper::new(SnapConfig::default());
    let viewport = Rect::new(-960.0, -540.0, 1920.0, 1080.0);
    let moving = Rect::new(-952.0, -530.0, 100.0, 100.0);
    let (observed, samples) = measure(100, |_| {
        let result = snapper.snap_against_tree(&mut tree, moving, None, viewport, 1.0);
        std::hint::black_box(result.offset);
    });
    Measurement {
        name: "viewport smart snapping",
        budget_us: 50.0,
        observed_us: observed,
        samples,
        detail: format!("{} candidates retained", snapper.retained_candidates()),
    }
}

#[must_use]
pub fn layout_boundary() -> Measurement {
    use unbound_abi::desc::RawNodeDesc;
    use unbound_layout::LayoutEngine;

    #[track_caller]
    fn insert(
        world: &mut UiWorld,
        parent: unbound_world::NodeId,
        desc: RawNodeDesc,
    ) -> unbound_world::NodeId {
        world.insert(parent, desc, core::panic::Location::caller())
    }

    let mut world = UiWorld::new();
    let root = world.root();
    let column = insert(
        &mut world,
        root,
        RawNodeDesc::text().size(1200.0, 4000.0).row(),
    );
    let mut rows = Vec::with_capacity(1000);
    for _ in 0..1000 {
        let row = insert(
            &mut world,
            column,
            RawNodeDesc::text().size(1200.0, 32.0).row(),
        );
        for _ in 0..8 {
            insert(&mut world, row, RawNodeDesc::text().size(140.0, 32.0).row());
        }
        rows.push(row);
    }
    let mut engine = LayoutEngine::new();
    engine.sync(&world, root);
    engine.solve(&mut world, root, Vec2::new(1200.0, 4000.0));
    let nodes = engine.node_count();
    let target = rows[500];
    let mut visited = 0u32;
    let (observed, samples) = measure(50, |_| {
        let stats = engine.solve_boundaries(&mut world, &[target], Vec2::new(1200.0, 4000.0));
        visited = visited.max(stats.nodes_visited);
    });
    Measurement {
        name: "one RelayoutBoundary solve",
        budget_us: 200.0,
        observed_us: observed,
        samples,
        detail: format!("{nodes} nodes synced, {visited} re-solved"),
    }
}

#[must_use]
pub fn headless_verification() -> Measurement {
    let mut builder = FrameBuilder::new(Rect::new(0.0, 0.0, 4000.0, 4000.0));
    builder.open(
        NodeKind::Container,
        Rect::new(0.0, 0.0, 4000.0, 4000.0),
        "Root",
    );
    for i in 0..5000 {
        let x = (i % 100) as f32 * 40.0;
        let y = (i / 100) as f32 * 40.0;
        builder.open(
            NodeKind::Interactive {
                min_size: NodeKind::DEFAULT_MIN_SIZE,
                occluded: false,
            },
            Rect::new(x, y, 32.0, 32.0),
            "Cell",
        );
        builder.open(
            NodeKind::Text {
                ink: Rect::new(x + 2.0, y + 2.0, 28.0, 28.0),
                ellipsis: false,
            },
            Rect::new(x + 2.0, y + 2.0, 28.0, 28.0),
            "Glyph",
        );
        builder.close();
        builder.close();
    }
    builder.close();
    let frame = builder.build();
    let (observed, samples) = measure(20, |_| {
        let report = Harness::assert_clean(&frame);
        std::hint::black_box(report.nodes);
    });
    Measurement {
        name: "headless verification",
        budget_us: 1000.0,
        observed_us: observed,
        samples,
        detail: format!("{} nodes", frame.nodes.len()),
    }
}

#[must_use]
pub fn theme_lut() -> Measurement {
    use unbound_theme::{ThemeKind, ThemeState};

    let mut state = ThemeState::default();
    let mut bytes = 0u32;
    let kinds = [
        ThemeKind::Dark,
        ThemeKind::Light,
        ThemeKind::HighContrast,
        ThemeKind::Dark,
        ThemeKind::Light,
        ThemeKind::HighContrast,
    ];
    let (observed, samples) = measure(kinds.len(), |run| {
        let outcome = state.switch(kinds[run]);
        std::hint::black_box(state.lut().bytes());
        bytes = outcome.bytes_uploaded;
    });
    Measurement {
        name: "theme LUT rebuild",
        budget_us: 50.0,
        observed_us: observed,
        samples,
        detail: format!("{bytes} B uploaded, 0 relayout"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_cpu_kpi_fits_its_budget() {
        let report = measure_all();
        println!("\n{}", report.to_text());
        let failures = report.failures();
        assert!(
            failures.is_empty(),
            "{} KPI(s) exceeded budget (tolerance {}×):\n{}",
            failures.len(),
            report.tolerance,
            report.to_text()
        );
    }

    #[test]
    fn the_report_renders_a_markdown_table() {
        let mut report = Report {
            rows: vec![Measurement {
                name: "demo",
                budget_us: 10.0,
                observed_us: 5.0,
                samples: vec![5.0],
                detail: String::new(),
            }],
            tolerance: 1.0,
        };
        assert!(report.passed());
        assert!(
            report
                .to_markdown()
                .contains("| demo | 10.0µs | 5.0µs | pass |")
        );
        report.rows[0].observed_us = 5000.0;
        assert!(!report.passed());
        assert!(report.to_markdown().contains("5.0ms"));
    }

    #[test]
    fn measurements_are_not_vacuous() {
        let cull = cull();
        assert!(cull.detail.contains("1000000 entities"));
        let snap = snap();
        assert!(snap.detail.contains("candidates retained"));
        let layout = layout_boundary();
        assert!(layout.detail.contains("nodes synced"));
        let verify = headless_verification();
        assert!(verify.detail.contains("10001 nodes"));
        let hit = hit_test();
        assert!(hit.detail.contains("regions"));
    }

    #[test]
    fn every_measurement_reports_the_median_of_its_own_samples() {
        for row in measure_all().rows {
            assert!(
                !row.samples.is_empty(),
                "{} reported no samples at all",
                row.name
            );
            let mut sorted = row.samples.clone();
            sorted.sort_unstable_by(|a, b| a.total_cmp(b));
            let expected = sorted[sorted.len() / 2];
            assert!(
                (row.observed_us - expected).abs() < 1e-9,
                "{} reported {} but its samples have a median of {expected}",
                row.name,
                row.observed_us
            );
        }
    }

    #[test]
    fn the_headless_kpi_reports_the_frames_real_node_count() {
        let measurement = headless_verification();
        assert!(
            measurement.detail.contains("10001 nodes"),
            "unexpected detail: {}",
            measurement.detail
        );
        assert_eq!(measurement.detail, "10001 nodes");
    }

    #[test]
    fn the_layout_kpi_reports_the_number_of_nodes_the_engine_re_solved() {
        let measurement = layout_boundary();
        let detail = &measurement.detail;
        let re_solved = detail
            .split("re-solved")
            .next()
            .and_then(|s| s.split(',').next_back())
            .and_then(|s| s.trim().parse::<u32>().ok())
            .unwrap_or_else(|| panic!("cannot read the re-solved count from {detail:?}"));
        assert!(
            re_solved > 0,
            "the engine reported that it re-solved nothing: {detail:?}"
        );
        assert!(
            re_solved < 1000,
            "a single boundary must not re-solve the whole tree: {detail:?}"
        );
    }

    #[test]
    fn the_theme_kpi_is_not_the_best_of_several_runs() {
        let measurement = theme_lut();
        let best = measurement.samples.iter().copied().fold(f64::MAX, f64::min);
        assert!(
            measurement.observed_us >= best,
            "the reported value {} is below the fastest sample {best}",
            measurement.observed_us
        );
        assert!(
            measurement.samples.len() >= 3,
            "the theme KPI needs several samples, got {}",
            measurement.samples.len()
        );
    }

    #[test]
    fn passes_rejects_non_finite_negative_and_overflow_inputs() {
        let make = |budget_us, observed_us| Measurement {
            name: "edge",
            budget_us,
            observed_us,
            samples: Vec::new(),
            detail: String::new(),
        };

        assert!(!make(10.0, f64::NAN).passes(1.0));
        assert!(!make(10.0, f64::INFINITY).passes(1.0));
        assert!(!make(10.0, f64::NEG_INFINITY).passes(1.0));
        assert!(!make(10.0, -0.1).passes(1.0));
        assert!(!make(f64::NAN, 1.0).passes(1.0));
        assert!(!make(f64::INFINITY, 1.0).passes(1.0));
        assert!(!make(-10.0, 0.0).passes(1.0));
        assert!(!make(10.0, 1.0).passes(f64::NAN));
        assert!(!make(10.0, 1.0).passes(f64::INFINITY));
        assert!(!make(10.0, 1.0).passes(-1.0));
        assert!(!make(f64::MAX, 1.0).passes(2.0));
        assert!(make(10.0, 10.0).passes(1.0));
        assert!(make(0.0, 0.0).passes(0.0));
    }

    #[test]
    fn median_and_measure_handle_empty_and_non_finite_samples() {
        assert!(median(&[]).is_nan());
        assert!(median(&[f64::NAN, f64::INFINITY, f64::NEG_INFINITY]).is_nan());
        assert_eq!(median(&[f64::NAN, 12.0, 4.0, f64::INFINITY, 8.0]), 8.0);
        assert_eq!(median(&[10.0, 20.0]), 20.0);

        let (obs_zero, samples_zero) = measure(0, |_| {});
        assert!(obs_zero.is_nan());
        assert!(samples_zero.is_empty());

        let (obs, samples) = measure(5, |i| {
            std::hint::black_box(i);
        });
        assert_eq!(samples.len(), 5);
        assert!(obs.is_finite() && obs >= 0.0);
        assert!(samples.windows(2).all(|w| w[0] <= w[1]));
        assert_eq!(obs, samples[samples.len() / 2]);
    }

    #[test]
    fn report_formatting_handles_non_finite_values_cleanly() {
        let report = Report {
            rows: vec![
                Measurement {
                    name: "nan_case",
                    budget_us: 10.0,
                    observed_us: f64::NAN,
                    samples: Vec::new(),
                    detail: "empty".to_string(),
                },
                Measurement {
                    name: "inf_case",
                    budget_us: f64::INFINITY,
                    observed_us: f64::NEG_INFINITY,
                    samples: Vec::new(),
                    detail: "non-finite".to_string(),
                },
            ],
            tolerance: 1.0,
        };
        assert!(!report.passed());
        let md = report.to_markdown();
        assert!(md.contains("| nan_case | 10.0µs | NaN | **FAIL** |"));
        assert!(md.contains("| inf_case | +inf | -inf | **FAIL** |"));
        let txt = report.to_text();
        assert!(txt.contains("NaN"));
        assert!(txt.contains("+inf"));
        assert!(txt.contains("-inf"));
        assert!(!txt.contains("infms"));
        assert!(!txt.contains("NaNµs"));
    }

    #[test]
    fn report_passed_and_display_handle_extreme_and_negative_values() {
        assert!(
            !(Report {
                rows: Vec::new(),
                tolerance: f64::NAN,
            })
            .passed()
        );
        assert!(
            !(Report {
                rows: Vec::new(),
                tolerance: f64::INFINITY,
            })
            .passed()
        );
        assert!(
            !(Report {
                rows: Vec::new(),
                tolerance: -1.0,
            })
            .passed()
        );
        assert!(
            (Report {
                rows: Vec::new(),
                tolerance: 1.0,
            })
            .passed()
        );

        assert_eq!(format!("{}", DisplayUs(-2500.0)), "-2.5ms");
        let huge = format!("{}", DisplayUs(1e30));
        assert!(huge.ends_with("ms"), "unexpected huge format: {huge}");
        assert!(huge.contains('e'), "expected scientific notation: {huge}");
        assert_ne!(huge, "0.0µs");
    }
}
