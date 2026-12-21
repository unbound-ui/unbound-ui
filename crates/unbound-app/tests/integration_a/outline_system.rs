//! L2 headless integration tests for ADR-0084 layout-independent outline system (#1037).

use unbound_abi::PORTAL_Z_BASE;
use unbound_app::prelude::*;
use unbound_gpu::{CLIP_NONE, GpuPrimitiveInstance, PrimFlags, PrimType, pack_rgba8};

fn approx_eq(a: f32, b: f32, eps: f32) -> bool {
    (a - b).abs() <= eps
}

fn find_stroke_by_rgba(
    primitives: &[GpuPrimitiveInstance],
    rgba: [u8; 4],
) -> Option<&GpuPrimitiveInstance> {
    let packed = pack_rgba8(rgba);
    primitives.iter().find(|p| {
        let (ty, _, flags) = GpuPrimitiveInstance::unpack_type(p.prim_type_and_flags);
        ty == PrimType::Stroke
            && (flags & PrimFlags::DIRECT_RGBA_BORDER.bits()) != 0
            && p.border_token_or_tex == packed
    })
}

fn find_stroke_by_token(
    primitives: &[GpuPrimitiveInstance],
    token: Token,
) -> Option<&GpuPrimitiveInstance> {
    let raw = u32::from(token.raw());
    primitives.iter().find(|p| {
        let (ty, _, flags) = GpuPrimitiveInstance::unpack_type(p.prim_type_and_flags);
        ty == PrimType::Stroke
            && (flags & PrimFlags::DIRECT_RGBA_BORDER.bits()) == 0
            && p.border_token_or_tex == raw
    })
}

fn find_fill_by_rgba(
    primitives: &[GpuPrimitiveInstance],
    rgba: [u8; 4],
) -> Option<&GpuPrimitiveInstance> {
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
            let id = world
                .find_key(k)
                .expect("node key must exist before toggle");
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
        });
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
    assert!(
        approx_eq(radii[2], 0.0, 0.01),
        "BR sharp corner must stay 0"
    );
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
                    .z_index(unbound_abi::LayerDepth::from_packed(unbound_abi::PackedZ(
                        PORTAL_Z_BASE as u16,
                    )))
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
        });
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

    assert_eq!(hover_outline.depth_u16(), OUTLINE_Z_NORMAL.as_u16_clamped());
    assert_eq!(
        selected_outline.depth_u16(),
        OUTLINE_Z_ELEVATED.as_u16_clamped()
    );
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
    let portal_base = u16::try_from(PORTAL_Z_BASE).expect("PORTAL_Z_BASE fits u16");
    assert!(
        portal_outline.depth_u16() > portal_base && portal_outline.depth_u16() <= portal_base + 63,
        "outline inside Portal must inherit Portal z_base within atomic +63 envelope, got {}",
        portal_outline.depth_u16()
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
            ui.scroll_view(
                SCROLL_KEY,
                ScrollViewConfig::vertical().layout(RawNodeDesc::container().size(200.0, 120.0)),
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
        });
    }
}

#[test]
fn outline_escapes_own_clip_but_respects_ancestor_scroll_view_clip() {
    let mut harness = HeadlessTestHarness::new(ClipBoundaryApp, 640, 480);
    let _ = harness.step_frame(1.0 / 60.0);

    let world = harness.runtime().world();
    let scroll_node = world
        .find_key(SCROLL_KEY)
        .expect("scroll view node must exist");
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

// ---------------------------------------------------------------------------
// 4b. 声明式叶子控件（add_with_layout / widget）与 Pill 包装器的 BoxOutline 发射与零布局契约。
// ---------------------------------------------------------------------------

struct LeafOutlineApp;

const LEAF_ADD_RGBA: [u8; 4] = [255, 110, 30, 255];
const LEAF_WIDGET_RGBA: [u8; 4] = [20, 150, 240, 255];
const LEAF_PORTAL_RGBA: [u8; 4] = [190, 50, 220, 255];
const LEAF_SCROLL_RGBA: [u8; 4] = [30, 200, 120, 255];
const LEAF_SCROLL_KEY: u64 = 460;

impl Application for LeafOutlineApp {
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
        ui.container(450, RawNodeDesc::container().size(640.0, 480.0), |ui| {
            // 1. add_with_layout：纯外扩 + 同心圆角 + 普通层级（OUTLINE_Z_NORMAL = 692）。
            ui.add_with_layout(
                451,
                RawNodeDesc::container()
                    .absolute()
                    .bounds(24.0, 32.0, 120.0, 36.0)
                    .radii([8.0, 4.0, 0.0, 12.0])
                    .outline_rgba(LEAF_ADD_RGBA, 2.0)
                    .outline_offset(1.5),
                ButtonDesc::new(Rect::new(0.0, 0.0, 120.0, 36.0), "Apply"),
            );

            // 2. widget：纯外扩 + 锐利直角 + 抬升层级（OUTLINE_Z_ELEVATED = 696）。
            ui.widget(
                452,
                RawNodeDesc::container()
                    .absolute()
                    .bounds(180.0, 32.0, 96.0, 28.0)
                    .radius(0.0)
                    .outline_rgba(LEAF_WIDGET_RGBA, 2.0)
                    .outline_elevated(true),
                WidgetSpec::Badge(BadgeDesc::new(Rect::new(0.0, 0.0, 96.0, 28.0), "Tag")),
            );

            // 3. Portal 容器内的叶子控件继承 PORTAL_Z_BASE。
            ui.container(
                453,
                RawNodeDesc::container()
                    .absolute()
                    .bounds(320.0, 32.0, 160.0, 80.0)
                    .z_index(unbound_abi::LayerDepth::from_packed(unbound_abi::PackedZ(
                        PORTAL_Z_BASE as u16,
                    )))
                    .portal_root(),
                |ui| {
                    ui.add_with_layout(
                        454,
                        RawNodeDesc::container()
                            .size(100.0, 32.0)
                            .radius(6.0)
                            .outline_rgba(LEAF_PORTAL_RGBA, 2.0)
                            .outline_elevated(true),
                        ButtonDesc::new(Rect::new(0.0, 0.0, 100.0, 32.0), "Portal"),
                    );
                },
            );

            // 4. 祖先 ScrollView 内的叶子控件外框受祖先视口裁剪。
            ui.scroll_view(
                LEAF_SCROLL_KEY,
                ScrollViewConfig::vertical().layout(
                    RawNodeDesc::container()
                        .absolute()
                        .bounds(24.0, 140.0, 220.0, 120.0),
                ),
                |sc| {
                    sc.add_with_layout(
                        455,
                        RawNodeDesc::container()
                            .size(110.0, 32.0)
                            .radius(4.0)
                            .outline_rgba(LEAF_SCROLL_RGBA, 2.0),
                        ButtonDesc::new(Rect::new(0.0, 0.0, 110.0, 32.0), "Scroll"),
                    );
                },
            );
        });
    }
}

#[test]
fn leaf_add_with_layout_and_widget_emit_outset_outline_and_z_order() {
    let mut harness = HeadlessTestHarness::new(LeafOutlineApp, 640, 480);
    let _ = harness.step_frame(1.0 / 60.0);

    let world = harness.runtime().world();
    let Some(scroll_node) = world.find_key(LEAF_SCROLL_KEY) else {
        panic!("leaf scroll view node must exist");
    };
    let scroll_aabb = world.node(scroll_node).world_rect.to_min_max_array();

    let scene = harness.runtime().scene();

    // 校验 add_with_layout 发射的纯外扩同心圆角与 OUTLINE_Z_NORMAL（692）。
    let Some(add_outline) = find_stroke_by_rgba(&scene.primitives, LEAF_ADD_RGBA) else {
        panic!("add_with_layout must emit BoxOutline stroke");
    };
    // expand = offset (1.5) + width (2.0) = 3.5。
    assert!(approx_eq(add_outline.local_pos[0], 20.5, 0.01));
    assert!(approx_eq(add_outline.local_pos[1], 28.5, 0.01));
    assert!(approx_eq(add_outline.size[0], 127.0, 0.01));
    assert!(approx_eq(add_outline.size[1], 43.0, 0.01));
    assert!(approx_eq(add_outline.border_width(), 2.0, 0.05));
    assert_eq!(add_outline.depth_u16(), OUTLINE_Z_NORMAL.as_u16_clamped());
    let add_radii = add_outline.radii();
    assert!(approx_eq(add_radii[0], 11.5, 0.05));
    assert!(approx_eq(add_radii[1], 7.5, 0.05));
    assert!(approx_eq(add_radii[2], 0.0, 0.01));
    assert!(approx_eq(add_radii[3], 15.5, 0.05));

    // 校验 widget 发射的纯外扩锐利直角与 OUTLINE_Z_ELEVATED（696）。
    let Some(widget_outline) = find_stroke_by_rgba(&scene.primitives, LEAF_WIDGET_RGBA) else {
        panic!("widget must emit BoxOutline stroke");
    };
    assert!(approx_eq(widget_outline.local_pos[0], 178.0, 0.01));
    assert!(approx_eq(widget_outline.local_pos[1], 30.0, 0.01));
    assert!(approx_eq(widget_outline.size[0], 100.0, 0.01));
    assert!(approx_eq(widget_outline.size[1], 32.0, 0.01));
    assert!(approx_eq(widget_outline.border_width(), 2.0, 0.05));
    assert_eq!(widget_outline.radii(), [0.0; 4]);
    assert_eq!(
        widget_outline.depth_u16(),
        OUTLINE_Z_ELEVATED.as_u16_clamped()
    );

    // 校验 Portal 内叶子控件继承 PORTAL_Z_BASE。
    let Some(portal_outline) = find_stroke_by_rgba(&scene.primitives, LEAF_PORTAL_RGBA) else {
        panic!("leaf inside Portal must emit BoxOutline stroke");
    };
    let Ok(portal_base) = u16::try_from(PORTAL_Z_BASE) else {
        panic!("PORTAL_Z_BASE must fit u16");
    };
    assert!(
        portal_outline.depth_u16() > portal_base && portal_outline.depth_u16() <= portal_base + 63,
        "leaf outline inside Portal must inherit Portal z_base within atomic +63 envelope, got {}",
        portal_outline.depth_u16()
    );

    // 校验祖先 ScrollView 裁剪叶子控件的 BoxOutline。
    let Some(scroll_outline) = find_stroke_by_rgba(&scene.primitives, LEAF_SCROLL_RGBA) else {
        panic!("leaf inside ScrollView must emit BoxOutline stroke");
    };
    assert_ne!(
        scroll_outline.clip_idx, CLIP_NONE,
        "leaf outline inside ScrollView must be clipped by ancestor ScrollView"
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
            "leaf outline clip AABB[{idx}] ({actual}) should match ancestor ScrollView ({expected})"
        );
    }
}

#[derive(Default)]
struct PerfPillOutlineState {
    bordered: bool,
}

struct PerfPillOutlineApp;

const PERF_PILL_KEY: u64 = 471;

impl Application for PerfPillOutlineApp {
    type State = PerfPillOutlineState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        PerfPillOutlineState::default()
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
        ui.container(470, RawNodeDesc::container().size(400.0, 80.0), |ui| {
            let style = PerfStatusBarStyle {
                normal_border: if state.bordered {
                    Token::ACCENT
                } else {
                    Token::NONE
                },
                ..Default::default()
            };
            let desc = PerfStatusBarItemDesc::new(PerformanceSnapshot::default()).with_style(style);
            ui.perf_status_bar_item(PERF_PILL_KEY, desc);
        });
    }
}

#[test]
fn perf_status_bar_item_uses_outline_without_touching_layout_border() {
    let mut harness = HeadlessTestHarness::new(PerfPillOutlineApp, 400, 80);
    let _ = harness.step_frame(1.0 / 60.0);

    let (rect_before, border_before, outline_before) = {
        let world = harness.runtime().world();
        let Some(id) = world.find_key(PERF_PILL_KEY) else {
            panic!("perf status bar item node must exist");
        };
        let node = world.node(id);
        (
            node.world_rect,
            node.desc.border_width,
            node.desc.outline_width,
        )
    };
    assert!(approx_eq(border_before, 0.0, 1e-6));
    assert!(approx_eq(outline_before, 0.0, 1e-6));

    harness.runtime_mut().state_mut().bordered = true;
    harness.runtime_mut().invalidate();
    let _ = harness.step_frame(1.0 / 60.0);

    let (rect_after, border_after, outline_after) = {
        let world = harness.runtime().world();
        let Some(id) = world.find_key(PERF_PILL_KEY) else {
            panic!("perf status bar item node must exist after toggle");
        };
        let node = world.node(id);
        (
            node.world_rect,
            node.desc.border_width,
            node.desc.outline_width,
        )
    };
    assert_eq!(
        rect_before, rect_after,
        "toggling perf pill border token must not shift layout rect"
    );
    assert!(
        approx_eq(border_after, 0.0, 1e-6),
        "perf pill wrapper must never set layout border_width"
    );
    assert!(
        approx_eq(outline_after, 1.0, 1e-6),
        "perf pill wrapper must express border token via layout-independent outline_width"
    );
    assert!(
        find_stroke_by_token(&harness.runtime().scene().primitives, Token::ACCENT).is_some(),
        "perf pill wrapper must emit BoxOutline stroke for non-NONE border token"
    );
}

// ---------------------------------------------------------------------------
// 4c. 设置行（含带图标变体）、SettingsUpdateHero 与设置列表项卡片高亮切换零布局回归。
// ---------------------------------------------------------------------------

#[derive(Default)]
struct SettingsHighlightState {
    highlighted: bool,
}

struct SettingsHighlightApp;

const SETTINGS_PLAIN_ROW_KEY: u64 = 481;
const SETTINGS_ICON_ROW_KEY: u64 = 482;
const SETTINGS_HERO_KEY: u64 = 483;
const SETTINGS_LIST_ITEM_KEY: u64 = 484;

impl Application for SettingsHighlightApp {
    type State = SettingsHighlightState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        SettingsHighlightState::default()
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
        let hl = state.highlighted;
        ui.container(
            480,
            RawNodeDesc::container()
                .column()
                .size(720.0, 640.0)
                .gap(8.0),
            |col| {
                col.settings_card(485_u64, |card| {
                    card.row_highlighted(
                        SETTINGS_PLAIN_ROW_KEY,
                        "Startup",
                        "Launch automatically",
                        hl,
                        |right, key| {
                            right.switch(
                                mix_key(key, 0x1),
                                SwitchDesc::new(Rect::new(0.0, 0.0, 40.0, 20.0), "Startup"),
                            );
                        },
                    );
                    card.row_with_icon_highlighted(
                        SETTINGS_ICON_ROW_KEY,
                        FluentIcon::Settings,
                        "Notifications",
                        "Show toast alerts",
                        hl,
                        |right, key| {
                            right.switch(
                                mix_key(key, 0x1),
                                SwitchDesc::new(Rect::new(0.0, 0.0, 40.0, 20.0), "Alerts"),
                            );
                        },
                    );
                });

                col.settings_update_hero(
                    SETTINGS_HERO_KEY,
                    SettingsUpdateHero::new(
                        SettingsIconSlot::status_ok(WidgetIcon::fluent(FluentIcon::Sync)),
                        "Up to date",
                        "Last checked: Today",
                        486,
                        "Check now",
                    )
                    .with_highlighted(hl),
                );

                col.settings_list_item_card(
                    SETTINGS_LIST_ITEM_KEY,
                    SettingsListItemCard::new(
                        SettingsIconSlot::fluent(FluentIcon::Info),
                        "Runtime Package",
                        ["v1.0.0", "12 MB"],
                    )
                    .with_highlighted(hl),
                    |_| {},
                );
            },
        );
    }
}

#[test]
fn settings_containers_highlight_toggle_uses_outline_with_zero_relayout() {
    let mut harness = HeadlessTestHarness::new(SettingsHighlightApp, 720, 640);
    let _ = harness.step_frame(1.0 / 60.0);

    let targets = [
        (SETTINGS_PLAIN_ROW_KEY, 0.0_f32),
        (SETTINGS_ICON_ROW_KEY, 0.0_f32),
        (SETTINGS_HERO_KEY, 0.0_f32),
        (SETTINGS_LIST_ITEM_KEY, 1.0_f32),
    ];

    let rects_before: Vec<Rect> = targets
        .iter()
        .map(|&(key, expected_border)| {
            let world = harness.runtime().world();
            let Some(id) = world.find_key(key) else {
                panic!("settings container key {key} must exist before highlight");
            };
            let node = world.node(id);
            assert!(
                approx_eq(node.desc.border_width, expected_border, 1e-4),
                "container {key} initial border_width mismatch"
            );
            assert!(
                approx_eq(node.desc.outline_width, 0.0, 1e-4),
                "container {key} must have no outline before highlight"
            );
            node.world_rect
        })
        .collect();

    harness.runtime_mut().state_mut().highlighted = true;
    harness.runtime_mut().invalidate_paint();
    let _ = harness.step_frame(1.0 / 60.0);

    let layout_stats = harness.runtime().last_layout_stats();
    assert_eq!(
        layout_stats.boundaries_solved, 0,
        "toggling settings highlight must solve zero layout boundaries"
    );
    assert_eq!(
        layout_stats.nodes_visited, 0,
        "toggling settings highlight must visit zero layout nodes"
    );

    for (idx, &(key, expected_border)) in targets.iter().enumerate() {
        let world = harness.runtime().world();
        let Some(id) = world.find_key(key) else {
            panic!("settings container key {key} must exist after highlight");
        };
        let node = world.node(id);
        assert_eq!(
            node.world_rect, rects_before[idx],
            "container {key} rect must not shift when highlighted"
        );
        assert!(
            approx_eq(node.desc.border_width, expected_border, 1e-4),
            "container {key} border_width must remain constant when highlighted"
        );
        assert!(
            approx_eq(node.desc.outline_width, 1.5, 1e-4),
            "container {key} must express highlight via 1.5px outline"
        );
        assert_eq!(node.desc.outline_color, u32::from(Token::PRIMARY.raw()));
        assert_eq!(
            node.desc.resolved_outline_z_offset(),
            OUTLINE_Z_ELEVATED.as_u16_clamped()
        );
    }

    let primary_raw = u32::from(Token::PRIMARY.raw());
    let elevated_primary_strokes = harness
        .runtime()
        .scene()
        .primitives
        .iter()
        .filter(|p| {
            let (ty, _, flags) = GpuPrimitiveInstance::unpack_type(p.prim_type_and_flags);
            ty == PrimType::Stroke
                && (flags & PrimFlags::DIRECT_RGBA_BORDER.bits()) == 0
                && p.border_token_or_tex == primary_raw
                && p.depth_u16() == OUTLINE_Z_ELEVATED.as_u16_clamped()
        })
        .count();
    assert_eq!(
        elevated_primary_strokes, 4,
        "all 4 highlighted settings containers must emit elevated PRIMARY BoxOutline strokes"
    );
}

// ---------------------------------------------------------------------------
// 5. L3 Offscreen GPU pixel-level verification gates (#1038).
// ---------------------------------------------------------------------------

#[cfg(feature = "offscreen-test")]
mod offscreen_pixel_gates {
    use unbound_abi::PORTAL_Z_BASE;
    use unbound_app::prelude::*;
    use unbound_app::testing::{OffscreenInitError, OffscreenTestHarness};

    const BG_DARK: [u8; 4] = [16, 18, 24, 255];
    const CARD_LIGHT: [u8; 4] = [220, 220, 220, 255];
    const CHILD_BLUE: [u8; 4] = [30, 80, 220, 255];
    const ADJACENT_GREEN: [u8; 4] = [40, 180, 70, 255];
    const SELECTED_RED: [u8; 4] = [240, 40, 40, 255];
    const HOVER_CYAN: [u8; 4] = [30, 210, 230, 255];
    const PORTAL_GREEN: [u8; 4] = [30, 210, 90, 255];

    fn pixel_near(actual: [u8; 4], expected: [u8; 4], tol: u8) -> bool {
        actual[0].abs_diff(expected[0]) <= tol
            && actual[1].abs_diff(expected[1]) <= tol
            && actual[2].abs_diff(expected[2]) <= tol
    }

    // 5a. Zero-gap adjacent cards have zero background leak at the shared seam.

    struct ZeroGapSeamApp;

    impl Application for ZeroGapSeamApp {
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
            ui.container(
                500,
                RawNodeDesc::container()
                    .size(320.0, 200.0)
                    .fill_rgba(BG_DARK),
                |ui| {
                    ui.container(
                        501,
                        RawNodeDesc::container()
                            .absolute()
                            .bounds(20.0, 40.0, 200.0, 80.0)
                            .row()
                            .gap(0.0),
                        |ui| {
                            ui.container(
                                502,
                                RawNodeDesc::container()
                                    .size(100.0, 80.0)
                                    .radius(0.0)
                                    .fill_rgba(CARD_LIGHT),
                                |_| {},
                            );
                            ui.container(
                                503,
                                RawNodeDesc::container()
                                    .size(100.0, 80.0)
                                    .radius(0.0)
                                    .fill_rgba(CARD_LIGHT),
                                |_| {},
                            );
                        },
                    );
                },
            );
        }
    }

    #[test]
    fn offscreen_zero_gap_adjacent_cards_have_no_background_seam_leak() {
        let mut harness = match OffscreenTestHarness::try_new(ZeroGapSeamApp, 320, 200) {
            Ok(h) => h,
            Err(OffscreenInitError::NoVulkanDevice(reason)) => {
                eprintln!("skipping offscreen zero-gap seam test: {reason}");
                return;
            }
            Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
        };

        let img = harness
            .render_frame(1.0 / 60.0)
            .expect("render zero-gap seam frame");

        for x in 115..=125 {
            let px = img.pixel(x, 80);
            assert!(
                pixel_near(px, CARD_LIGHT, 8),
                "seam pixel ({x}, 80) leaked background: got {px:?}, expected ~{CARD_LIGHT:?}"
            );
        }
    }

    // 5b. Selected outset outline renders all 4 sides over child content and adjacent card.

    struct SelectedOverAdjacentApp;

    impl Application for SelectedOverAdjacentApp {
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
            ui.container(
                510,
                RawNodeDesc::container()
                    .size(320.0, 200.0)
                    .fill_rgba(BG_DARK),
                |ui| {
                    ui.container(
                        511,
                        RawNodeDesc::container()
                            .absolute()
                            .bounds(20.0, 40.0, 200.0, 80.0)
                            .row()
                            .gap(0.0),
                        |ui| {
                            ui.container(
                                512,
                                RawNodeDesc::container()
                                    .size(100.0, 80.0)
                                    .radius(0.0)
                                    .outline_rgba(SELECTED_RED, 4.0)
                                    .outline_elevated(true),
                                |ui| {
                                    ui.container(
                                        513,
                                        RawNodeDesc::container()
                                            .size(100.0, 80.0)
                                            .radius(0.0)
                                            .fill_rgba(CHILD_BLUE),
                                        |_| {},
                                    );
                                },
                            );
                            ui.container(
                                514,
                                RawNodeDesc::container()
                                    .size(100.0, 80.0)
                                    .radius(0.0)
                                    .fill_rgba(ADJACENT_GREEN),
                                |_| {},
                            );
                        },
                    );
                },
            );
        }
    }

    #[test]
    fn offscreen_selected_outline_renders_all_four_sides_over_child_and_adjacent_card() {
        let mut harness = match OffscreenTestHarness::try_new(SelectedOverAdjacentApp, 320, 200) {
            Ok(h) => h,
            Err(OffscreenInitError::NoVulkanDevice(reason)) => {
                eprintln!("skipping offscreen selected outline test: {reason}");
                return;
            }
            Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
        };

        let _ = harness
            .render_frame(1.0 / 60.0)
            .expect("render selected outline frame");

        // Card A interior stays pure child blue (outset outline does not encroach on content).
        harness.assert_pixel_near(70, 80, CHILD_BLUE, 8, "selected card interior");
        // All 4 sides of the 4px outset outline around (20..120, 40..120).
        harness.assert_pixel_near(70, 38, SELECTED_RED, 8, "outline top edge");
        harness.assert_pixel_near(70, 122, SELECTED_RED, 8, "outline bottom edge");
        harness.assert_pixel_near(18, 80, SELECTED_RED, 8, "outline left edge");
        harness.assert_pixel_near(
            122,
            80,
            SELECTED_RED,
            8,
            "outline right edge over adjacent card",
        );
        // Adjacent card interior remains untouched green.
        harness.assert_pixel_near(170, 80, ADJACENT_GREEN, 8, "adjacent card interior");
    }

    // 5c. Elevated selected outline (+696) paints above adjacent normal hover outline (+692).

    struct ElevatedOverHoverApp;

    impl Application for ElevatedOverHoverApp {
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
            ui.container(
                520,
                RawNodeDesc::container()
                    .size(320.0, 200.0)
                    .fill_rgba(BG_DARK),
                |ui| {
                    ui.container(
                        521,
                        RawNodeDesc::container()
                            .absolute()
                            .bounds(20.0, 40.0, 200.0, 80.0)
                            .row()
                            .gap(0.0),
                        |ui| {
                            // Card A emitted FIRST with elevated selected outline (+696).
                            // Top outset band: y = 34..38, x = 14..126.
                            ui.container(
                                522,
                                RawNodeDesc::container()
                                    .size(100.0, 80.0)
                                    .radius(0.0)
                                    .fill_rgba(CHILD_BLUE)
                                    .outline_rgba(SELECTED_RED, 4.0)
                                    .outline_offset(2.0)
                                    .outline_elevated(true),
                                |_| {},
                            );
                            // Card B emitted SECOND with normal hover outline (+692).
                            // Top outset band: y = 34..38, x = 114..226 (overlaps Card A at x = 114..126).
                            ui.container(
                                523,
                                RawNodeDesc::container()
                                    .size(100.0, 80.0)
                                    .radius(0.0)
                                    .fill_rgba(ADJACENT_GREEN)
                                    .outline_rgba(HOVER_CYAN, 4.0)
                                    .outline_offset(2.0)
                                    .outline_elevated(false),
                                |_| {},
                            );
                        },
                    );
                },
            );
        }
    }

    #[test]
    fn offscreen_elevated_selected_outline_paints_above_adjacent_normal_hover_outline() {
        let mut harness = match OffscreenTestHarness::try_new(ElevatedOverHoverApp, 320, 200) {
            Ok(h) => h,
            Err(OffscreenInitError::NoVulkanDevice(reason)) => {
                eprintln!("skipping offscreen elevated-vs-hover test: {reason}");
                return;
            }
            Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
        };

        let _ = harness
            .render_frame(1.0 / 60.0)
            .expect("render elevated vs hover frame");

        // Shared overlapping top-outline pixel (120, 36): Card A (+696) wins over Card B (+692)
        // even though Card B is emitted later in tree order.
        harness.assert_pixel_near(
            120,
            36,
            SELECTED_RED,
            8,
            "elevated selected outline wins overlap over hover outline",
        );
        // Non-overlapping hover outline pixel on Card B's top edge stays cyan.
        harness.assert_pixel_near(170, 36, HOVER_CYAN, 8, "hover outline outside overlap");
    }

    // 5d. ScrollView clips outset outline; scrollbar (+740) and Portal overlay (1000+) stay above.

    struct ScrollClipAndLayeringApp;

    const OFFSCREEN_SCROLL_KEY: u64 = 531;

    impl Application for ScrollClipAndLayeringApp {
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
            ui.container(
                530,
                RawNodeDesc::container()
                    .size(360.0, 260.0)
                    .fill_rgba(BG_DARK),
                |ui| {
                    ui.scroll_view(
                        OFFSCREEN_SCROLL_KEY,
                        ScrollViewConfig::vertical()
                            .layout(
                                RawNodeDesc::container()
                                    .absolute()
                                    .bounds(40.0, 60.0, 200.0, 120.0),
                            )
                            .visibility(ScrollBarVisibility::AlwaysExpanded)
                            .style(ScrollBarStyle::DEFAULT),
                        |sc| {
                            sc.container(
                                532,
                                RawNodeDesc::container()
                                    .size(200.0, 80.0)
                                    .radius(0.0)
                                    .fill_rgba([45, 55, 70, 255])
                                    .outline_rgba(SELECTED_RED, 4.0)
                                    .outline_elevated(true),
                                |_| {},
                            );
                            sc.container(
                                533,
                                RawNodeDesc::container()
                                    .size(200.0, 280.0)
                                    .radius(0.0)
                                    .fill_rgba([35, 45, 60, 255]),
                                |_| {},
                            );
                        },
                    );

                    // Higher-layer Portal overlay intersecting the scrolled card and its outline.
                    ui.container(
                        534,
                        RawNodeDesc::container()
                            .absolute()
                            .bounds(110.0, 40.0, 60.0, 120.0)
                            .z_index(unbound_abi::LayerDepth::from_packed(unbound_abi::PackedZ(
                                PORTAL_Z_BASE as u16,
                            )))
                            .portal_root()
                            .fill_rgba(PORTAL_GREEN),
                        |_| {},
                    );
                },
            );
        }
    }

    #[test]
    fn offscreen_scroll_view_clips_outline_and_keeps_scrollbar_and_overlay_above() {
        let mut harness = match OffscreenTestHarness::try_new(ScrollClipAndLayeringApp, 360, 260) {
            Ok(h) => h,
            Err(OffscreenInitError::NoVulkanDevice(reason)) => {
                eprintln!("skipping offscreen scroll clip test: {reason}");
                return;
            }
            Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
        };

        let _ = harness
            .render_frame(1.0 / 60.0)
            .expect("render initial scroll frame");
        let _ = harness.wheel(Vec2::new(100.0, 120.0), Vec2::new(0.0, -1.0));
        let mut img = harness
            .render_frame(1.0 / 60.0)
            .expect("render scrolled frame");
        for _ in 0..20 {
            img = harness
                .render_frame(1.0 / 60.0)
                .expect("settle scrolled frame");
        }

        // 1. Pixels strictly outside the ScrollView (above top y=60 and left of x=40)
        // must remain pure dark background with zero red outline leak.
        harness.assert_pixel_near(70, 56, BG_DARK, 8, "no outline leak above ScrollView");
        harness.assert_pixel_near(37, 90, BG_DARK, 8, "no outline leak left of ScrollView");

        // 2. Verify the selected card's bottom outline IS rendered inside the ScrollView at x=70.
        let outline_y = (62u32..178u32)
            .find(|&y| pixel_near(img.pixel(70, y), SELECTED_RED, 12))
            .expect("selected outline bottom edge must be visible inside ScrollView");

        // 3. Where the Portal overlay (x=110..170, y=40..160) crosses the outline, Portal wins.
        if (42..158).contains(&outline_y) {
            harness.assert_pixel_near(
                140,
                outline_y,
                PORTAL_GREEN,
                8,
                "portal overlay must paint above selected outline",
            );
        }

        // 4. Scrollbar primitives (+740) stay strictly above elevated outline (+696),
        // and the scrollbar thumb center must not be overwritten by the red outline.
        let scrollbar_prim = harness
            .runtime()
            .scene()
            .primitives
            .iter()
            .find(|p| {
                p.depth_u16() == 741
                    && (p.z_and_opacity & 0xffff) > 0
                    && p.size[0] >= 2.0
                    && p.size[1] >= 8.0
            })
            .expect("ScrollView with Always visibility must emit scrollbar thumb at z=741");
        assert!(scrollbar_prim.depth_u16() > OUTLINE_Z_ELEVATED.as_u16_clamped());
        let sb_x = (scrollbar_prim.local_pos[0] + scrollbar_prim.size[0] * 0.5) as u32;
        let sb_y = (scrollbar_prim.local_pos[1] + scrollbar_prim.size[1] * 0.5) as u32;
        let sb_px = img.pixel(sb_x, sb_y);
        assert!(
            !pixel_near(sb_px, SELECTED_RED, 16),
            "scrollbar thumb pixel ({sb_x}, {sb_y}) must not be covered by red outline: {sb_px:?}"
        );
    }
}
