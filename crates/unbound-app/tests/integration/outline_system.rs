//! L2 headless integration tests for ADR-0084 layout-independent outline system (#1037).

use unbound_abi::PORTAL_Z_BASE;
use unbound_app::prelude::*;
use unbound_gpu::{CLIP_NONE, GpuPrimitiveInstance, PrimFlags, PrimType, pack_rgba8};

fn approx_eq(a: f32, b: f32, eps: f32) -> bool {
    (a - b).abs() <= eps
}

fn find_stroke_by_rgba<'a>(
    primitives: &'a [GpuPrimitiveInstance],
    rgba: [u8; 4],
) -> Option<&'a GpuPrimitiveInstance> {
    let packed = pack_rgba8(rgba);
    primitives.iter().find(|p| {
        let (ty, _, flags) = GpuPrimitiveInstance::unpack_type(p.prim_type_and_flags);
        ty == PrimType::Stroke
            && (flags & PrimFlags::DIRECT_RGBA_BORDER.bits()) != 0
            && p.border_token_or_tex == packed
    })
}

fn find_stroke_by_token<'a>(
    primitives: &'a [GpuPrimitiveInstance],
    token: Token,
) -> Option<&'a GpuPrimitiveInstance> {
    let raw = u32::from(token.raw());
    primitives.iter().find(|p| {
        let (ty, _, flags) = GpuPrimitiveInstance::unpack_type(p.prim_type_and_flags);
        ty == PrimType::Stroke
            && (flags & PrimFlags::DIRECT_RGBA_BORDER.bits()) == 0
            && p.border_token_or_tex == raw
    })
}

fn find_fill_by_rgba<'a>(
    primitives: &'a [GpuPrimitiveInstance],
    rgba: [u8; 4],
) -> Option<&'a GpuPrimitiveInstance> {
    let packed = pack_rgba8(rgba);
    primitives.iter().find(|p| {
        let (ty, _, flags) = GpuPrimitiveInstance::unpack_type(p.prim_type_and_flags);
        ty == PrimType::RoundedRect
            && (flags & PrimFlags::DIRECT_RGBA_FILL.bits()) != 0
            && p.fill_token_or_uv == packed
    })
}

// ---------------------------------------------------------------------------
// 1. Layout invariance: toggling outline produces 0px change in layout rects.
// ---------------------------------------------------------------------------

#[derive(Default)]
struct LayoutInvarianceState {
    show_outline: bool,
}

struct LayoutInvarianceApp;

const ROW_KEY: u64 = 100;
const ITEM_A_KEY: u64 = 101;
const CHILD_A_KEY: u64 = 102;
const ITEM_B_KEY: u64 = 103;
const CHILD_B_KEY: u64 = 104;

impl Application for LayoutInvarianceApp {
    type State = LayoutInvarianceState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        LayoutInvarianceState::default()
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        ui.container(
            ROW_KEY,
            RawNodeDesc::container().size(400.0, 120.0).row().gap(0.0),
            |ui| {
                let mut item_a = RawNodeDesc::container()
                    .size(100.0, 80.0)
                    .fill_rgba([30, 40, 50, 255]);
                if state.show_outline {
                    item_a = item_a
                        .outline_rgba([0, 120, 212, 255], 3.0)
                        .outline_offset(2.0)
                        .outline_elevated(true);
                }
                ui.container(ITEM_A_KEY, item_a, |ui| {
                    ui.container(
                        CHILD_A_KEY,
                        RawNodeDesc::container()
                            .size(60.0, 40.0)
                            .fill_rgba([80, 90, 100, 255]),
                        |_| {},
                    );
                });

                ui.container(
                    ITEM_B_KEY,
                    RawNodeDesc::container()
                        .size(100.0, 80.0)
                        .fill_rgba([60, 70, 80, 255]),
                    |ui| {
                        ui.container(
                            CHILD_B_KEY,
                            RawNodeDesc::container()
                                .size(50.0, 30.0)
                                .fill_rgba([110, 120, 130, 255]),
                            |_| {},
                        );
                    },
                );
            },
        );
    }
}

#[test]
fn outline_toggling_preserves_node_and_child_layout_rects() {
    let mut harness = HeadlessTestHarness::new(LayoutInvarianceApp, 640, 480);
    let _ = harness.step_frame(1.0 / 60.0);

    let keys = [ROW_KEY, ITEM_A_KEY, CHILD_A_KEY, ITEM_B_KEY, CHILD_B_KEY];
    let rects_before: Vec<Rect> = keys
        .iter()
        .map(|&k| {
            let world = harness.runtime().world();
            let id = world.find_key(k).expect("node key must exist before toggle");
            world.node(id).world_rect
        })
        .collect();
    assert!(
        find_stroke_by_rgba(&harness.runtime().scene().primitives, [0, 120, 212, 255]).is_none(),
        "outline must not be emitted when disabled"
    );

    harness.runtime_mut().state_mut().show_outline = true;
    harness.runtime_mut().invalidate();
    let _ = harness.step_frame(1.0 / 60.0);

    let rects_after: Vec<Rect> = keys
        .iter()
        .map(|&k| {
            let world = harness.runtime().world();
            let id = world.find_key(k).expect("node key must exist after toggle");
            world.node(id).world_rect
        })
        .collect();
    assert_eq!(
        rects_before, rects_after,
        "toggling outline must cause 0px layout shift on node, siblings, and children"
    );
    assert!(
        find_stroke_by_rgba(&harness.runtime().scene().primitives, [0, 120, 212, 255]).is_some(),
        "outline stroke primitive must be emitted when enabled"
    );
}

// ---------------------------------------------------------------------------
// 2. Outset geometry & concentric radii (rounded + sharp corners + offset).
// ---------------------------------------------------------------------------

struct GeometryApp;

const ROUNDED_KEY: u64 = 201;
const SHARP_KEY: u64 = 202;

impl Application for GeometryApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        ui.container(200, RawNodeDesc::container().size(400.0, 300.0), |ui| {
                ui.container(
                    ROUNDED_KEY,
                    RawNodeDesc::container()
                        .absolute()
                        .bounds(20.0, 30.0, 100.0, 60.0)
                        .radii([8.0, 4.0, 0.0, 12.0])
                        .outline_rgba([255, 100, 20, 255], 2.0)
                        .outline_offset(1.5),
                    |_| {},
                );
                ui.container(
                    SHARP_KEY,
                    RawNodeDesc::container()
                        .absolute()
                        .bounds(180.0, 40.0, 80.0, 50.0)
                        .radius(0.0)
                        .outline(Token::ACCENT.raw(), 2.0)
                        .outline_offset(0.0),
                    |_| {},
                );
            },
        );
    }
}

#[test]
fn outline_emits_pure_outset_geometry_and_concentric_radii() {
    let mut harness = HeadlessTestHarness::new(GeometryApp, 400, 300);
    let _ = harness.step_frame(1.0 / 60.0);

    let scene = harness.runtime().scene();

    // Rounded node: expand = offset (1.5) + width (2.0) = 3.5.
    let rounded = find_stroke_by_rgba(&scene.primitives, [255, 100, 20, 255])
        .expect("rounded RGBA outline stroke must be emitted");
    assert!(approx_eq(rounded.local_pos[0], 16.5, 0.01));
    assert!(approx_eq(rounded.local_pos[1], 26.5, 0.01));
    assert!(approx_eq(rounded.size[0], 107.0, 0.01));
    assert!(approx_eq(rounded.size[1], 67.0, 0.01));
    assert!(approx_eq(rounded.border_width(), 2.0, 0.05));
    let radii = rounded.radii();
    assert!(approx_eq(radii[0], 11.5, 0.05), "TL radius={}", radii[0]);
    assert!(approx_eq(radii[1], 7.5, 0.05), "TR radius={}", radii[1]);
    assert!(approx_eq(radii[2], 0.0, 0.01), "BR sharp corner must stay 0");
    assert!(approx_eq(radii[3], 15.5, 0.05), "BL radius={}", radii[3]);

    // Sharp-corner node: expand = 0.0 + 2.0 = 2.0, all radii remain 0.0.
    let sharp = find_stroke_by_token(&scene.primitives, Token::ACCENT)
        .expect("sharp token outline stroke must be emitted");
    assert!(approx_eq(sharp.local_pos[0], 178.0, 0.01));
    assert!(approx_eq(sharp.local_pos[1], 38.0, 0.01));
    assert!(approx_eq(sharp.size[0], 84.0, 0.01));
    assert!(approx_eq(sharp.size[1], 54.0, 0.01));
    assert!(approx_eq(sharp.border_width(), 2.0, 0.05));
    assert_eq!(sharp.radii(), [0.0; 4]);
}

// ---------------------------------------------------------------------------
// 3. Z-order contract & Portal z_base inheritance.
// ---------------------------------------------------------------------------

struct ZOrderApp;

const HOVER_OUTLINE_RGBA: [u8; 4] = [80, 160, 240, 255];
const SELECTED_OUTLINE_RGBA: [u8; 4] = [0, 120, 212, 255];
const CHILD_FILL_RGBA: [u8; 4] = [90, 95, 100, 255];
const PORTAL_OUTLINE_RGBA: [u8; 4] = [240, 60, 120, 255];

impl Application for ZOrderApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        ui.container(300, RawNodeDesc::container().size(640.0, 480.0), |ui| {
                // Normal hover outline with a nested child box.
                ui.container(
                    301,
                    RawNodeDesc::container()
                        .size(120.0, 60.0)
                        .outline_rgba(HOVER_OUTLINE_RGBA, 2.0),
                    |ui| {
                        ui.container(
                            302,
                            RawNodeDesc::container()
                                .size(80.0, 40.0)
                                .fill_rgba(CHILD_FILL_RGBA),
                            |_| {},
                        );
                    },
                );

                // Elevated selected outline.
                ui.container(
                    303,
                    RawNodeDesc::container()
                        .size(120.0, 60.0)
                        .outline_rgba(SELECTED_OUTLINE_RGBA, 2.0)
                        .outline_elevated(true),
                    |_| {},
                );

                // Interactive control (Button z = 703).
                ui.button(304, ButtonDesc::new(Rect::new(0.0, 0.0, 100.0, 32.0), "OK"));

                // Portal inheriting z_base = PORTAL_Z_BASE (1000).
                ui.container(
                    305,
                    RawNodeDesc::container()
                        .absolute()
                        .bounds(200.0, 40.0, 160.0, 100.0)
                        .z_index(PORTAL_Z_BASE)
                        .portal_root(),
                    |ui| {
                        ui.container(
                            306,
                            RawNodeDesc::container()
                                .size(120.0, 60.0)
                                .outline_rgba(PORTAL_OUTLINE_RGBA, 2.0)
                                .outline_elevated(true),
                            |_| {},
                        );
                    },
                );
            },
        );
    }
}

#[test]
fn outline_z_order_respects_flow_subband_and_portal_z_base() {
    let mut harness = HeadlessTestHarness::new(ZOrderApp, 640, 480);
    let _ = harness.step_frame(1.0 / 60.0);

    let scene = harness.runtime().scene();
    let child_fill = find_fill_by_rgba(&scene.primitives, CHILD_FILL_RGBA)
        .expect("child fill primitive must exist");
    let hover_outline = find_stroke_by_rgba(&scene.primitives, HOVER_OUTLINE_RGBA)
        .expect("hover outline primitive must exist");
    let selected_outline = find_stroke_by_rgba(&scene.primitives, SELECTED_OUTLINE_RGBA)
        .expect("selected outline primitive must exist");
    let portal_outline = find_stroke_by_rgba(&scene.primitives, PORTAL_OUTLINE_RGBA)
        .expect("portal outline primitive must exist");

    // Control (Button) emits at z >= 700 in Flow band.
    let min_control_z = scene
        .primitives
        .iter()
        .map(GpuPrimitiveInstance::depth_u16)
        .filter(|&z| (700..1000).contains(&z))
        .min()
        .expect("button control must emit primitives in 700..1000 Flow control band");

    assert_eq!(hover_outline.depth_u16(), OUTLINE_Z_NORMAL);
    assert_eq!(selected_outline.depth_u16(), OUTLINE_Z_ELEVATED);
    assert!(
        hover_outline.depth_u16() > child_fill.depth_u16(),
        "normal outline Z ({}) must be above child Z ({})",
        hover_outline.depth_u16(),
        child_fill.depth_u16()
    );
    assert!(
        selected_outline.depth_u16() > hover_outline.depth_u16(),
        "elevated outline Z ({}) must be above normal outline Z ({})",
        selected_outline.depth_u16(),
        hover_outline.depth_u16()
    );
    assert!(
        selected_outline.depth_u16() < min_control_z,
        "elevated outline Z ({}) must stay strictly below controls ({})",
        selected_outline.depth_u16(),
        min_control_z
    );
    assert_eq!(
        portal_outline.depth_u16(),
        u16::try_from(PORTAL_Z_BASE).expect("PORTAL_Z_BASE fits u16") + OUTLINE_Z_ELEVATED,
        "outline inside Portal must inherit Portal z_base"
    );
}

// ---------------------------------------------------------------------------
// 4. Clip boundary: escapes own NodeFlags::CLIP, clipped by ancestor ScrollView.
// ---------------------------------------------------------------------------

struct ClipBoundaryApp;

const SCROLL_KEY: u64 = 400;
const SELF_CLIP_OUTLINE_RGBA: [u8; 4] = [255, 0, 128, 255];
const SELF_CLIP_CHILD_RGBA: [u8; 4] = [10, 20, 30, 255];
const SCROLL_ITEM_OUTLINE_RGBA: [u8; 4] = [0, 220, 180, 255];
const SCROLL_ITEM_CHILD_RGBA: [u8; 4] = [40, 50, 60, 255];

impl Application for ClipBoundaryApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        ui.container(399, RawNodeDesc::container().size(640.0, 480.0), |ui| {
                // Node with its own NodeFlags::CLIP outside any scroll view.
                ui.container(
                    401,
                    RawNodeDesc::container()
                        .size(120.0, 80.0)
                        .radius(8.0)
                        .flags(NodeFlags::CLIP)
                        .outline_rgba(SELF_CLIP_OUTLINE_RGBA, 2.0),
                    |ui| {
                        ui.container(
                            402,
                            RawNodeDesc::container()
                                .size(60.0, 40.0)
                                .fill_rgba(SELF_CLIP_CHILD_RGBA),
                            |_| {},
                        );
                    },
                );

                // Ancestor ScrollView clipping a child node that also has NodeFlags::CLIP.
                ui.scroll_view_with(
                    SCROLL_KEY,
                    RawNodeDesc::container().size(200.0, 120.0),
                    true,
                    |sc| {
                        sc.container(
                            403,
                            RawNodeDesc::container()
                                .size(100.0, 60.0)
                                .radius(6.0)
                                .flags(NodeFlags::CLIP)
                                .outline_rgba(SCROLL_ITEM_OUTLINE_RGBA, 2.0),
                            |ui| {
                                ui.container(
                                    404,
                                    RawNodeDesc::container()
                                        .size(50.0, 30.0)
                                        .fill_rgba(SCROLL_ITEM_CHILD_RGBA),
                                    |_| {},
                                );
                            },
                        );
                    },
                );
            },
        );
    }
}

#[test]
fn outline_escapes_own_clip_but_respects_ancestor_scroll_view_clip() {
    let mut harness = HeadlessTestHarness::new(ClipBoundaryApp, 640, 480);
    let _ = harness.step_frame(1.0 / 60.0);

    let world = harness.runtime().world();
    let scroll_node = world.find_key(SCROLL_KEY).expect("scroll view node must exist");
    let scroll_aabb = world.node(scroll_node).world_rect.to_min_max_array();

    let scene = harness.runtime().scene();

    // Case A: Node's own NodeFlags::CLIP clips its child, NOT its own outline.
    let self_child = find_fill_by_rgba(&scene.primitives, SELF_CLIP_CHILD_RGBA)
        .expect("self-clipped child fill must exist");
    let self_outline = find_stroke_by_rgba(&scene.primitives, SELF_CLIP_OUTLINE_RGBA)
        .expect("self-clipped node outline must exist");
    assert_ne!(
        self_child.clip_idx, CLIP_NONE,
        "child inside NodeFlags::CLIP container must be clipped"
    );
    assert_eq!(
        self_outline.clip_idx, CLIP_NONE,
        "outline must escape its own NodeFlags::CLIP scope"
    );

    // Case B: Outline inside ancestor ScrollView IS clipped by ScrollView, not by item's own clip.
    let scroll_child = find_fill_by_rgba(&scene.primitives, SCROLL_ITEM_CHILD_RGBA)
        .expect("scroll item child fill must exist");
    let scroll_outline = find_stroke_by_rgba(&scene.primitives, SCROLL_ITEM_OUTLINE_RGBA)
        .expect("scroll item outline must exist");
    assert_ne!(
        scroll_outline.clip_idx, CLIP_NONE,
        "outline inside ancestor ScrollView must be clipped by ScrollView"
    );
    assert_ne!(
        scroll_outline.clip_idx, scroll_child.clip_idx,
        "outline must not inherit item's own inner ClipScope"
    );
    let outline_clip = scene.clips[scroll_outline.clip_idx as usize];
    for (idx, (&actual, &expected)) in outline_clip
        .aabb_clip
        .iter()
        .zip(scroll_aabb.iter())
        .enumerate()
    {
        assert!(
            approx_eq(actual, expected, 0.5),
            "outline clip AABB[{idx}] ({actual}) should match ancestor ScrollView ({expected})"
        );
    }
}
