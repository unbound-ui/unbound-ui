//! Disposable prototype benchmark for Issue #2478:
//! Quantifies tiered Presence exit strategies:
//!   (a) Read-only `GhostPrimitiveSnapshot` capture, normalize, replay & memory (100/500/2000 prims)
//!   (b) Heavy dual-pane (dual high-density card grids) transition CPU frame time:
//!       baseline `ViewBuilder::collapsible_split_pane` (`force_rebuild` + Taffy relayout)
//!       vs. prototype local clip-slot + GPU translate (Tier 1 ZeroLayout, no relayout)
//!   (c) 30%–50% mid-transition reverse interrupt continuity (First & Second sides)
//!
//! Run on remote Linux warm machine:
//!   cargo run --release -p unbound-app --example proto_presence_bench

use core::hint::black_box;
use std::time::Instant;

use unbound_anim::{CollapsiblePaneAnimator, MotionPolicy};
use unbound_app::prelude::*;
use unbound_app::{CollapsiblePaneOptions, CollapsibleSplitConfig, compute_collapsible_split_geometry};
use unbound_gpu::data::{CLIP_NONE, GpuClipNode, GpuPrimitiveInstance, GpuTransform};
use unbound_math::{Affine2, Rect, Vec2};
use unbound_widgets::{BadgeDesc, CardDesc, SplitPane, SplitPaneDesc, SplitSide};

const SPLIT_KEY: u64 = 0x2478_0001;
const VIEWPORT: Vec2 = Vec2::new(1920.0, 1080.0);
const CARDS_PER_PANE: usize = 48;
const FRAME_DT: f32 = 1.0 / 60.0;

fn percentile_us(samples: &mut [u64], p: f64) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    samples.sort_unstable();
    let idx = ((samples.len() - 1) as f64 * p).round() as usize;
    samples[idx] as f64 / 1000.0
}

fn percentile_ms(samples: &mut [u64], p: f64) -> f64 {
    percentile_us(samples, p) / 1000.0
}

fn make_synth_primitives(count: usize) -> Vec<GpuPrimitiveInstance> {
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let col = (i % 10) as f32;
        let row = (i / 10) as f32;
        let z = (100 + (i % 4096)) as u16;
        let prim = GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [col * 96.0, row * 72.0],
            size: [88.0, 64.0],
            corner_radii: [0; 4],
            border_width: 0,
            shadow_blur: 0,
            transform_idx: 3,
            clip_idx: 2,
            fill_token_or_uv: 0x0010_0001,
            border_token_or_tex: 0,
            prim_type_and_flags: 1,
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z, 0.85),
            extra_payload_idx: 0,
        };
        out.push(prim);
    }
    out
}

/// Mirrors `LayoutTransitionRuntime::capture_item_snapshot` normalization loop
/// (`crates/unbound-app/src/layout_transition.rs:744-758`).
fn normalize_ghost_into(
    slice: &[GpuPrimitiveInstance],
    out: &mut Vec<GpuPrimitiveInstance>,
    pushed_opacity: f32,
) {
    let restore_opacity = pushed_opacity.is_finite()
        && pushed_opacity > 0.01
        && (pushed_opacity - 1.0).abs() > 1e-4;
    out.clear();
    out.reserve(slice.len());
    for &raw in slice {
        let mut p = raw;
        p.transform_idx = 0;
        p.clip_idx = CLIP_NONE;
        if restore_opacity {
            let base_op = (p.opacity() / pushed_opacity).clamp(0.0, 1.0);
            p.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(p.depth_u16(), base_op);
        }
        out.push(p);
    }
}

/// Mirrors `emit_overlay_exiting_ghosts` replay loop
/// (`crates/unbound-app/src/layout_transition.rs:1048-1059`).
fn replay_ghost_into(
    ghost: &[GpuPrimitiveInstance],
    out_prims: &mut Vec<GpuPrimitiveInstance>,
    transforms: &mut Vec<GpuTransform>,
    clips: &mut Vec<GpuClipNode>,
    clip_rect: Rect,
    offset: Vec2,
    ghost_opacity: f32,
) {
    let clip_idx = clips.len() as u32;
    clips.push(GpuClipNode::from_aabb(clip_rect.to_min_max_array()));
    let tx_idx = transforms.len() as u32;
    transforms.push(GpuTransform::from_affine(Affine2::translation(offset)));
    for &raw in ghost {
        let mut p = raw;
        p.transform_idx = tx_idx;
        p.clip_idx = clip_idx;
        let op = (p.opacity() * ghost_opacity).clamp(0.0, 1.0);
        p.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(p.depth_u16(), op);
        out_prims.push(p);
    }
}

fn bench_ghost_snapshots() {
    println!("=== (A) GhostPrimitiveSnapshot Benchmark (size_of = {} bytes) ===", std::mem::size_of::<GpuPrimitiveInstance>());
    println!("{:>6} | {:>12} | {:>12} | {:>12} | {:>12} | {:>10}", "Prims", "Cap p50(us)", "Cap p95(us)", "Rep p50(us)", "Rep p95(us)", "Mem(KiB)");
    println!("{}", "-".repeat(78));

    let iters = 600;
    for &n in &[100usize, 500, 2000] {
        let src = make_synth_primitives(n);
        let mut ghost_buf: Vec<GpuPrimitiveInstance> = Vec::with_capacity(n);
        let mut out_prims: Vec<GpuPrimitiveInstance> = Vec::with_capacity(n);
        let mut transforms: Vec<GpuTransform> = Vec::with_capacity(4);
        let mut clips: Vec<GpuClipNode> = Vec::with_capacity(4);
        let clip_rect = Rect::new(0.0, 0.0, 960.0, 1080.0);

        let mut cap_ns = Vec::with_capacity(iters);
        let mut rep_ns = Vec::with_capacity(iters);

        // Warmup
        normalize_ghost_into(&src, &mut ghost_buf, 0.85);
        for _ in 0..iters {
            let t0 = Instant::now();
            normalize_ghost_into(black_box(&src), &mut ghost_buf, 0.85);
            cap_ns.push(t0.elapsed().as_nanos() as u64);

            out_prims.clear();
            transforms.clear();
            clips.clear();
            transforms.push(GpuTransform::IDENTITY);
            let t1 = Instant::now();
            replay_ghost_into(
                black_box(&ghost_buf),
                &mut out_prims,
                &mut transforms,
                &mut clips,
                clip_rect,
                Vec2::new(24.0, 0.0),
                0.65,
            );
            rep_ns.push(t1.elapsed().as_nanos() as u64);
            black_box(out_prims.len());
        }

        let mem_bytes = ghost_buf.capacity() * std::mem::size_of::<GpuPrimitiveInstance>();
        let mem_kib = mem_bytes as f64 / 1024.0;
        println!(
            "{:>6} | {:>12.2} | {:>12.2} | {:>12.2} | {:>12.2} | {:>10.2}",
            n,
            percentile_us(&mut cap_ns, 0.50),
            percentile_us(&mut cap_ns, 0.95),
            percentile_us(&mut rep_ns, 0.50),
            percentile_us(&mut rep_ns, 0.95),
            mem_kib
        );
    }
    println!("Zero residue: GhostPrimitiveSnapshot stores only Vec<GpuPrimitiveInstance> (0 UiWorld nodes, 0 HitRegions, 0 WidgetStateStore entries).\n");
}

struct DualGridApp;

struct DualGridState {
    split_open: bool,
    cards_per_pane: usize,
}

fn render_dense_grid(ui: &mut ViewBuilder, base_key: u64, count: usize, prefix: &str) {
    ui.column(base_key, |col| {
        let cols = 4;
        let rows = (count + cols - 1) / cols;
        for r in 0..rows {
            let row_key = base_key ^ ((r as u64 + 1) << 16);
            col.row(row_key, |row| {
                for c in 0..cols {
                    let idx = r * cols + c;
                    if idx >= count {
                        break;
                    }
                    let card_key = row_key ^ ((c as u64 + 1) << 8);
                    row.card(card_key, CardDesc::default(), |card| {
                        card.badge(
                            card_key ^ 0xA1,
                            BadgeDesc::label(format!("{prefix}_{idx:03}")),
                        );
                        card.badge(
                            card_key ^ 0xA2,
                            BadgeDesc::label(format!("{} KB · 4K", 120 + idx * 7)),
                        );
                    });
                }
            });
        }
    });
}

impl Application for DualGridApp {
    type State = DualGridState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        DualGridState {
            split_open: false,
            cards_per_pane: CARDS_PER_PANE,
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder) {
        let split = SplitPane::horizontal().with_ratio(0.5);
        let opts = CollapsiblePaneOptions::new();
        let n = state.cards_per_pane;
        view.collapsible_split_pane(
            SPLIT_KEY,
            split,
            SplitSide::Second,
            state.split_open,
            opts,
            |first| render_dense_grid(first, 0x1000_0000, n, "L"),
            |second| render_dense_grid(second, 0x2000_0000, n, "R"),
        );
    }
}

fn bench_dual_pane_transition() {
    println!("=== (B) Heavy Dual-Pane Transition Frame Budget ({} cards/pane = {} total cards) ===", CARDS_PER_PANE, CARDS_PER_PANE * 2);

    let mut runtime = AppRuntime::new(DualGridApp, VIEWPORT);
    runtime.set_motion_policy(MotionPolicy::normal());

    // Initial closed frame
    let r_closed = runtime.frame(0.0);
    println!(
        "Closed idle: prims={}, bytes={}, tier={:?}",
        r_closed.primitives, r_closed.bytes, r_closed.cpu_redraw_tier
    );

    // Trigger Expand and measure transition frames
    let mut expand_ns = Vec::new();
    let mut expand_tiers = Vec::new();
    let mut last_prims = 0usize;
    let mut last_bytes = 0u32;

    runtime.state_mut().split_open = true;
    runtime.invalidate();
    for _ in 0..20 {
        let t0 = Instant::now();
        let rep = runtime.frame(FRAME_DT);
        let elapsed = t0.elapsed().as_nanos() as u64;
        expand_ns.push(elapsed);
        expand_tiers.push(format!("{:?}", rep.cpu_redraw_tier));
        last_prims = rep.primitives;
        last_bytes = rep.bytes;
        if !runtime.is_pane_transitioning(SPLIT_KEY) {
            break;
        }
    }

    // Trigger Collapse and measure transition frames
    let mut collapse_ns = Vec::new();
    runtime.state_mut().split_open = false;
    runtime.invalidate();
    for _ in 0..20 {
        let t0 = Instant::now();
        let _rep = runtime.frame(FRAME_DT);
        collapse_ns.push(t0.elapsed().as_nanos() as u64);
        if !runtime.is_pane_transitioning(SPLIT_KEY) {
            break;
        }
    }

    let mut all_baseline = expand_ns.clone();
    all_baseline.extend_from_slice(&collapse_ns);

    println!(
        "Baseline collapsible_split_pane (force_rebuild + Taffy): frames={} (expand={}, collapse={}), last_prims={}, last_bytes={}",
        all_baseline.len(),
        expand_ns.len(),
        collapse_ns.len(),
        last_prims,
        last_bytes
    );
    println!(
        "  Baseline CPU frame: p50={:.3} ms | p95={:.3} ms | max={:.3} ms | tier_sample={}",
        percentile_ms(&mut all_baseline.clone(), 0.50),
        percentile_ms(&mut all_baseline.clone(), 0.95),
        percentile_ms(&mut all_baseline.clone(), 1.0),
        expand_tiers.first().map_or("?", String::as_str)
    );

    // Prototype: Local clip-slot + GPU translate (Tier 1 ZeroLayout, no rebuild / no Taffy)
    let pane_prim_count = last_prims.max(400) / 2;
    let mut prims = make_synth_primitives(pane_prim_count);
    let mut transforms = vec![GpuTransform::IDENTITY; 4];
    let mut clips = vec![GpuClipNode::from_aabb([0.0, 0.0, 1920.0, 1080.0]); 4];
    let desc = SplitPaneDesc::horizontal(Rect::new(0.0, 0.0, VIEWPORT.x, VIEWPORT.y));
    let mut animator = CollapsiblePaneAnimator::settled(0.0);
    animator.set_expanded(true);
    let policy = MotionPolicy::normal();
    let cfg = CollapsibleSplitConfig::new(SplitSide::Second);

    let mut proto_ns = Vec::with_capacity(400);
    for _ in 0..400 {
        let t0 = Instant::now();
        let _ = animator.step(FRAME_DT, policy);
        let geom = compute_collapsible_split_geometry(&desc, 0.5, &animator, cfg);
        // Update ONLY slot clip rect, inner translation matrix & opacity pack
        clips[2] = GpuClipNode::from_aabb(geom.collapsible_slot_rect().to_min_max_array());
        clips[1] = GpuClipNode::from_aabb(geom.main_rect().to_min_max_array());
        transforms[3] = GpuTransform::from_affine(Affine2::translation(Vec2::new(
            geom.inner_axial_offset,
            0.0,
        )));
        for p in &mut prims {
            let op = geom.pane_opacity.clamp(0.0, 1.0);
            p.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(p.depth_u16(), op);
        }
        black_box(&prims);
        black_box(&clips);
        black_box(&transforms);
        proto_ns.push(t0.elapsed().as_nanos() as u64);
        if !animator.is_animating() {
            animator.set_expanded(geom.progress < 0.5);
        }
    }

    let base_p50 = percentile_ms(&mut all_baseline.clone(), 0.50);
    let proto_p50 = percentile_ms(&mut proto_ns.clone(), 0.50);
    let proto_p95 = percentile_ms(&mut proto_ns.clone(), 0.95);
    let proto_max = percentile_ms(&mut proto_ns.clone(), 1.0);
    println!(
        "Prototype local clip-slot + GPU translate (Tier1ZeroLayout, {} pane prims):",
        pane_prim_count
    );
    println!(
        "  Proto CPU frame:    p50={:.4} ms | p95={:.4} ms | max={:.4} ms | speedup_vs_baseline={:.1}x\n",
        proto_p50,
        proto_p95,
        proto_max,
        if proto_p50 > 0.0 { base_p50 / proto_p50 } else { 0.0 }
    );
}

fn verify_reverse_interrupt() {
    println!("=== (C) 30%-50% Mid-Transition Reverse Interrupt Continuity ===");
    let policy = MotionPolicy::normal();
    let desc = SplitPaneDesc::horizontal(Rect::new(0.0, 0.0, VIEWPORT.x, VIEWPORT.y));

    for side in [SplitSide::First, SplitSide::Second] {
        let mut anim = CollapsiblePaneAnimator::settled(0.0);
        let cfg = CollapsibleSplitConfig::new(side);
        anim.set_expanded(true);
        // Step ~4 frames (~66.7ms out of 180ms -> ~37%-45% progress)
        for _ in 0..4 {
            assert!(anim.step(FRAME_DT, policy));
        }
        let p_before = anim.progress();
        let g_before = compute_collapsible_split_geometry(&desc, 0.5, &anim, cfg);

        // Reverse mid-flight!
        anim.set_expanded(false);
        let p_after = anim.progress();
        let g_after = compute_collapsible_split_geometry(&desc, 0.5, &anim, cfg);
        let jump = (p_after - p_before).abs();
        assert!(jump < 1e-6, "progress jumped on reverse interrupt: {jump}");

        // Step to exact convergence
        let mut frames_to_settle = 0usize;
        while anim.is_animating() {
            let changed = anim.step(FRAME_DT, policy);
            frames_to_settle += 1;
            assert!(changed || !anim.is_animating());
            assert!(frames_to_settle < 30, "deadlock detected!");
        }
        let idle_step = anim.step(FRAME_DT, policy);
        assert!(!idle_step, "idle frame must return false (ADR-0107)");

        println!(
            "  {:?}: reversed at progress={:.3} (slot={:.1}px -> {:.1}px, jump={:.6}), offset_before={:.1}px -> after={:.1}px, settled_in={} frames, idle_changed={}",
            side,
            p_before,
            g_before.slot_extent,
            g_after.slot_extent,
            jump,
            g_before.inner_axial_offset,
            g_after.inner_axial_offset,
            frames_to_settle,
            idle_step
        );
    }
    println!();
}

fn main() {
    println!("unbound-ui #2478 Tiered Presence Prototype Benchmark");
    println!("Viewport: {}x{}, Frame dt: {:.2}ms\n", VIEWPORT.x, VIEWPORT.y, FRAME_DT * 1000.0);
    bench_ghost_snapshots();
    bench_dual_pane_transition();
    verify_reverse_interrupt();
    println!("ALL CHECKS PASSED");
}
