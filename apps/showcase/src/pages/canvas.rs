use crate::demo_i18n::DemoLocaleExt as _;
use accesskit::Role;
use unbound_canvas::{Axis, LooseQuadtree, SnapConfig, Snapper};
use unbound_math::{Rect, Vec2};
use unbound_ui::app::{
    DEFAULT_PRIMARY_SYNC_GROUP, MultiSyncGroupRouter, StageCameraInput, SyncFilterMask,
    SyncGroupConfig, SyncScaleSpace, SyncedViewportState,
};
use unbound_ui::gpu::{
    SpatialClipParams, build_parallel_stripe_clips, build_radial_pie_clips,
    evaluate_spatial_clip_params,
};
use unbound_ui::widgets::{
    ActivePairSubMode, AttributeScope, AttributeScopePolicy, CanvasSceneId, CanvasSceneSpec,
    CanvasSourceId, SceneMirrorState, SceneViewportSpec, StageLayout, StagePaneId, StagePreset,
    ViewportFilterMode, ViewportTilingMode, WipeGeometryMode, paint_multi_layer_wipe_overlay,
};

use super::{DemoCtx, DemoKind, ExampleDef, KnobSpec, PageInfo};
use crate::canvas::{AlignX, AlignY};
use crate::widgets::{self, ButtonVariant, Icon};

pub const VIEWPORT_INFO: PageInfo = PageInfo {
    title: "Viewport & quadtree",
    short: "Viewport",
    description: "An unbounded world with a quadtree spatial index. Wheel to zoom, drag to pan; only intersecting chunks are submitted to the renderer.",
    crates: &["unbound-canvas", "unbound-canvas/src/quadtree.rs"],
    keywords: "canvas viewport pan zoom quadtree cull infinite spatial index",
};

pub const MARQUEE_INFO: PageInfo = PageInfo {
    title: "Marquee & snapping",
    short: "Marquee",
    description: "Drag on the stage to box-select. Smart guides snap to node edges and centres while the marquee is live.",
    crates: &["unbound-canvas/src/select.rs", "unbound-canvas/src/snap.rs"],
    keywords: "marquee box selection snap guides align canvas",
};

pub const UNDO_INFO: PageInfo = PageInfo {
    title: "Undo / redo",
    short: "History",
    description: "Every operation lands on a bounded history stack. The timeline shows the applied cursor and the labels attached to each command.",
    crates: &["unbound-canvas/src/undo.rs"],
    keywords: "undo redo history stack timeline command",
};

pub const MULTI_VIEWPORT_INFO: PageInfo = PageInfo {
    title: "Multi-viewport & N-image clip",
    short: "Multi-viewport",
    description: "Single-source multi-viewport layouts, multi-sync-group camera routing, and N-image arbitrary-angle spatial clipping with minimalist hairline chrome.",
    crates: &["unbound-widgets", "unbound-app", "unbound-gpu"],
    keywords: "multi viewport split sync group arbitrary angle wipe radial pie spatial clip",
};

const WORLD_NODES: [(&str, f32, f32, f32, f32); 12] = [
    ("Frame", -180.0, -120.0, 150.0, 92.0),
    ("Hero", 20.0, -150.0, 120.0, 70.0),
    ("Card", -210.0, 20.0, 108.0, 64.0),
    ("Grid", -60.0, 10.0, 140.0, 90.0),
    ("Badge", 120.0, -44.0, 70.0, 34.0),
    ("List", 110.0, 42.0, 120.0, 96.0),
    ("Node", -250.0, 128.0, 80.0, 54.0),
    ("Curve", -120.0, 140.0, 110.0, 58.0),
    ("Portal", 10.0, 152.0, 92.0, 52.0),
    ("Canvas", 160.0, 160.0, 130.0, 74.0),
    ("Text", -90.0, -220.0, 110.0, 40.0),
    ("Icon", 240.0, -120.0, 44.0, 44.0),
];

pub const VIEWPORT_EXAMPLES: &[ExampleDef] = &[
    ExampleDef::new(
        "Pan, zoom & cull",
        "Wheel over the stage to zoom around the pointer and drag to pan. The badge reports the visible node count after quadtree culling.",
        &["unbound-canvas", "cull.comp"],
        r#"let view = Viewport::new(pan, zoom);
let chunks = quadtree.query(view.visible_world());
renderer.submit(chunks.iter().filter(|c| view.intersects(c)));"#,
        "A spatial canvas with a live zoom status; nodes expose their world coordinates.",
        &[
            KnobSpec::check("Grid", true),
            KnobSpec::toggle("Cull off-screen", true),
            KnobSpec::slider("Grid step", 16.0, 48.0, 4.0, 24.0, "px"),
        ],
        DemoKind::Viewport { quadtree: false },
    )
    .with_height(300.0),
    ExampleDef::new(
        "Quadtree overlay",
        "The index is visualised directly: each level splits a chunk into four until the depth budget is exhausted.",
        &["unbound-canvas/src/quadtree.rs"],
        r#"let tree = Quadtree::new(world_bounds, max_depth);
tree.insert_all(nodes.iter().map(|n| n.bounds()));"#,
        "The quadtree overlay is described as a group of depth levels.",
        &[
            KnobSpec::slider("Depth", 1.0, 4.0, 1.0, 2.0, ""),
            KnobSpec::toggle("Show chunk labels", true),
        ],
        DemoKind::Viewport { quadtree: true },
    )
    .with_height(290.0),
];

pub const MARQUEE_EXAMPLES: &[ExampleDef] = &[
    ExampleDef::new(
        "Box selection",
        "Drag anywhere on the stage. Nodes whose centres fall inside the marquee become selected on release.",
        &["unbound-canvas/src/select.rs"],
        r#"let marquee = Rect::from_points(start, current);
selected = nodes.filter(|n| marquee.contains(n.center())).collect();"#,
        "A selection surface with twelve selectable nodes; the status line reports the count.",
        &[
            KnobSpec::slider("Snap threshold", 0.0, 24.0, 1.0, 8.0, "px"),
            KnobSpec::toggle("Smart guides", true),
        ],
        DemoKind::Marquee { snapping: false },
    )
    .with_height(300.0),
    ExampleDef::new(
        "Smart guides",
        "While dragging, edges and centres within the threshold emit alignment guides. The same solver powers node-to-node snapping.",
        &["unbound-canvas/src/snap.rs"],
        r#"for guide in snap_engine.candidates(node.bounds(), threshold) {
    overlay.line(guide.axis, guide.position, Token::WARNING);
}"#,
        "A selected node being dragged, with horizontal and vertical guide announcements.",
        &[
            KnobSpec::slider("Threshold", 0.0, 24.0, 1.0, 8.0, "px"),
            KnobSpec::check("Show guides", true),
        ],
        DemoKind::Marquee { snapping: true },
    )
    .with_height(300.0),
];

pub const UNDO_EXAMPLES: &[ExampleDef] = &[ExampleDef::new(
    "History timeline",
    "Move the node, then undo and redo. Redo is truncated as soon as a new command is pushed — the classic bounded history contract.",
    &["unbound-canvas/src/undo.rs"],
    r#"history.push(Command::Move { node, delta });
history.undo(); // applied cursor moves back
history.redo(); // ...until a new command truncates the redo tail"#,
    "Undo and redo buttons report their availability; the timeline exposes the applied command.",
    &[
        KnobSpec::toggle("Show labels", true),
        KnobSpec::segmented("Limit", &["32", "128", "∞"], 1),
    ],
    DemoKind::Undo,
)
.with_height(280.0)];

pub const MULTI_VIEWPORT_EXAMPLES: &[ExampleDef] = &[
    ExampleDef::new(
        "Single-source multi-viewport",
        "One shared canvas source viewed through multiple independent panes. Scene-scoped tiling and mirroring propagate together while viewport-scoped rotation and zoom remain local.",
        &["unbound-widgets", "unbound-ui"],
        r#"let scene = CanvasSceneSpec::single(CanvasSceneId(1), CanvasSourceId(1));
let policy = AttributeScopePolicy::default_policy();
let effective = viewport.resolve_presentation(&scene, &policy);"#,
        "Multi-pane canvas stage separated by 1px neutral hairlines with live scope resolution.",
        &[
            KnobSpec::segmented("Layout", &["1x2", "2x2", "Main+2"], 1),
            KnobSpec::toggle("Scene mirror X", false),
            KnobSpec::slider("Detail zoom", 1.0, 4.0, 0.25, 2.0, "x"),
            KnobSpec::slider("Detail angle", 0.0, 315.0, 45.0, 45.0, "°"),
        ],
        DemoKind::MultiViewportStage {
            multi_source: false,
        },
    )
    .with_height(300.0),
    ExampleDef::new(
        "Multi-source sync groups",
        "Four panes bound to distinct sources across two sync groups. Group A follows the active scale space and filter mask while Group B stays isolated.",
        &["unbound-app", "unbound-widgets"],
        r#"let mut router = MultiSyncGroupRouter::new();
router.set_group_config(1, SyncGroupConfig::new(scale_space, mask));
router.apply_camera_input(1, StageCameraInput::ZoomBy { factor }, false, &mut viewports);"#,
        "Four-pane comparison stage showing synchronized Group A panes alongside isolated Group B panes.",
        &[
            KnobSpec::segmented("Scale space", &["NormalizedFit", "1:1"], 0),
            KnobSpec::segmented("Sync mask", &["Default", "CameraOnly", "All"], 0),
            KnobSpec::slider("Group A zoom", 0.5, 3.0, 0.1, 1.4, "x"),
            KnobSpec::slider("Group A pan X", -40.0, 40.0, 4.0, 12.0, "px"),
        ],
        DemoKind::MultiViewportStage { multi_source: true },
    )
    .with_height(300.0),
    ExampleDef::new(
        "N-image arbitrary-angle clip",
        "Hover near a hairline to fade in handles and the rotation ring, then drag to reposition splits, rays, hub, or angle. Resting state shows only 1px neutral hairlines.",
        &["unbound-gpu", "unbound-widgets"],
        r#"let clips = build_parallel_stripe_clips(rect, theta_rad, &splits);
let out = paint_multi_layer_wipe_overlay(node, &controller, stage_rect);"#,
        "Interactive multi-layer comparison stage with parallel stripes, radial pie, and active-pair modes.",
        &[
            KnobSpec::segmented("Geometry", &["Stripes", "RadialPie", "ActivePair"], 0),
            KnobSpec::segmented("Layers", &["2", "3", "4"], 1),
            KnobSpec::segmented("Pair mode", &["Split", "Onion", "Blink"], 0),
            KnobSpec::slider("Angle", 0.0, 180.0, 15.0, 15.0, "°"),
        ],
        DemoKind::MultiLayerWipe,
    )
    .with_height(320.0),
];

const fn node_color(index: usize) -> usize {
    index % 4
}

pub fn viewport(ctx: &mut DemoCtx<'_, '_>, quadtree: bool) {
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let show_grid = if quadtree { true } else { ctx.knob_on(0) };
    let cull = ctx.knob_on(1);
    let step = if quadtree {
        24.0
    } else {
        ctx.knob(2).max(16.0)
    };
    let depth = if quadtree {
        ctx.knob(0).clamp(1.0, 4.0) as usize
    } else {
        2
    };

    ctx.canvas
        .rect(rect, 8.0, palette.stage_bg, palette.card_border, 1.0, 0.0);
    ctx.canvas.begin_clip(rect);
    if show_grid {
        let mut x = rect.origin.x + step;
        while x < rect.max().x {
            let mut y = rect.origin.y + step;
            while y < rect.max().y {
                ctx.canvas.rect(
                    Rect::new(x, y, 1.5, 1.5),
                    0.0,
                    palette.grid_dot,
                    0,
                    0.0,
                    0.0,
                );
                y += step;
            }
            x += step;
        }
    }

    let center = rect.center();
    let zoom = ctx.state.demo.canvas_zoom.clamp(0.4, 2.5);
    let pan = ctx.state.demo.canvas_pan;
    let world_to_screen = |world: Vec2| {
        Vec2::new(
            center.x + (world.x - pan.x) * zoom,
            center.y + (world.y - pan.y) * zoom,
        )
    };
    if quadtree {
        let mut cells = vec![rect];
        for _ in 0..depth {
            let mut next = Vec::with_capacity(cells.len() * 4);
            for cell in cells {
                let half = cell.size * 0.5;
                for (x, y) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                    next.push(Rect::new(
                        cell.origin.x + half.x * x,
                        cell.origin.y + half.y * y,
                        half.x,
                        half.y,
                    ));
                }
            }
            cells = next;
        }
        for (index, cell) in cells.iter().enumerate() {
            ctx.canvas.stroke(*cell, 0.0, palette.grid_dot, 1.0);
            if ctx.knob_on(1) && index % 5 == 0 && cell.size.x > 46.0 {
                ctx.canvas.text(
                    &format!("L{}·{}", index % (depth + 1), index),
                    Rect::new(
                        cell.origin.x + 4.0,
                        cell.origin.y + 2.0,
                        cell.size.x - 8.0,
                        12.0,
                    ),
                    12.0,
                    palette.text_muted,
                    AlignX::Start,
                    AlignY::Top,
                );
            }
        }
    }

    const WORLD_HALF: f32 = 2048.0;
    let mut tree = LooseQuadtree::new(WORLD_HALF * 2.0);
    for (index, (_, wx, wy, ww, wh)) in WORLD_NODES.iter().enumerate() {
        tree.insert(
            index as u32,
            Rect::new(wx + WORLD_HALF, wy + WORLD_HALF, *ww, *wh),
            0,
        );
    }
    let world_min = Vec2::new(
        (rect.origin.x - center.x) / zoom + pan.x + WORLD_HALF,
        (rect.origin.y - center.y) / zoom + pan.y + WORLD_HALF,
    );
    let world_query = Rect::new(
        world_min.x,
        world_min.y,
        rect.size.x / zoom,
        rect.size.y / zoom,
    );
    let mut visible_ids = Vec::with_capacity(WORLD_NODES.len());
    tree.query(world_query, &mut visible_ids);
    let qt_stats = tree.stats();

    let mut visible = 0;
    for (index, (label, wx, wy, ww, wh)) in WORLD_NODES.iter().enumerate() {
        let origin = world_to_screen(Vec2::new(*wx, *wy));
        let node = Rect::new(origin.x, origin.y, ww * zoom, wh * zoom);
        let in_tree = visible_ids.contains(&(index as u32));
        let inside = in_tree
            && node.max().x > rect.origin.x
            && node.origin.x < rect.max().x
            && node.max().y > rect.origin.y
            && node.origin.y < rect.max().y;
        if !inside {
            if cull {
                continue;
            }
            ctx.canvas.stroke(node, 6.0, palette.danger_soft, 1.0);
            continue;
        }
        visible += 1;
        let tints = [
            palette.primary_soft,
            palette.success_soft,
            palette.warning_soft,
            palette.secondary_soft,
        ];
        ctx.canvas
            .rect(node, 4.0, tints[node_color(index)], 0, 0.0, 4.0);
        ctx.canvas.text(
            label,
            Rect::new(
                node.origin.x + 6.0,
                node.origin.y,
                node.size.x - 12.0,
                node.size.y,
            ),
            12.0,
            palette.text,
            AlignX::Start,
            AlignY::Center,
        );
    }
    let locale = ctx.state.locale;
    ctx.canvas.text(
        &if locale.is_zh() {
            format!(
                "{:.0}% · 平移 {:.0},{:.0} · 可见 {visible}/{} · 四叉树节点 {} 访问 {}",
                zoom * 100.0,
                pan.x,
                pan.y,
                WORLD_NODES.len(),
                tree.occupied_nodes(),
                qt_stats.nodes_visited
            )
        } else {
            format!(
                "{:.0}% · pan {:.0},{:.0} · vis {visible}/{} · qtree nodes {} visited {}",
                zoom * 100.0,
                pan.x,
                pan.y,
                WORLD_NODES.len(),
                tree.occupied_nodes(),
                qt_stats.nodes_visited
            )
        },
        Rect::new(
            rect.origin.x + 12.0,
            rect.max().y - 24.0,
            rect.size.x - 24.0,
            18.0,
        ),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );
    ctx.canvas.end_clip();
    ctx.canvas.scroll_zone(rect, 2);
    ctx.control(
        1,
        rect,
        Role::Group,
        locale.demo_pick("Canvas viewport", "无限画布视口"),
        false,
    );
    ctx.canvas.text(
        if quadtree { "quadtree" } else { "cull.comp" },
        Rect::new(rect.max().x - 96.0, rect.origin.y + 10.0, 86.0, 20.0),
        12.0,
        palette.text_muted,
        AlignX::End,
        AlignY::Center,
    );
}

pub fn marquee(ctx: &mut DemoCtx<'_, '_>, snapping: bool) {
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let threshold = ctx.knob(0);
    let show_guides = ctx.knob_on(1);
    let inner = rect.inflate(-12.0);
    ctx.canvas
        .rect(rect, 8.0, palette.stage_bg, palette.card_border, 1.0, 0.0);
    ctx.canvas.begin_clip(rect);
    let cols = 4;
    let rows = 3;
    let gap = 14.0;
    let cell_w = (inner.size.x - gap * (cols - 1) as f32) / cols as f32;
    let cell_h = (inner.size.y - gap * (rows - 1) as f32) / rows as f32;
    let mut selected_count = 0;
    for index in 0..12 {
        let col = index % cols;
        let row = index / cols;
        let node = Rect::new(
            inner.origin.x + col as f32 * (cell_w + gap),
            inner.origin.y + row as f32 * (cell_h + gap),
            cell_w.min(96.0),
            cell_h.min(58.0),
        );
        let center = node.center();
        let marquee_selected = ctx.state.demo.marquee.is_some_and(|(a, b)| {
            let m = Rect::from_points(a, b);
            m.contains_point(center)
        });
        let selected = ctx.state.demo.selected_nodes[index] || marquee_selected;
        if selected {
            selected_count += 1;
        }
        ctx.canvas.rect(
            node,
            8.0,
            if selected {
                palette.primary_soft
            } else {
                palette.card_bg
            },
            if selected {
                palette.primary
            } else {
                palette.card_border
            },
            if selected { 2.0 } else { 1.0 },
            if selected { 4.0 } else { 0.0 },
        );
        ctx.canvas.text(
            &format!("N{}", index + 1),
            node,
            12.0,
            if selected {
                palette.primary
            } else {
                palette.text_muted
            },
            AlignX::Center,
            AlignY::Center,
        );
        ctx.control(
            10 + index as u16,
            node,
            Role::ListItem,
            &format!(
                "{} {}",
                ctx.state.locale.demo_pick("Node", "节点"),
                index + 1
            ),
            selected,
        );
    }
    if let Some((start, current)) = ctx.state.demo.marquee {
        let marquee = Rect::from_points(start, current);
        ctx.canvas.rect(
            marquee,
            0.0,
            palette.selection_fill,
            palette.primary,
            1.0,
            0.0,
        );
        if show_guides {
            let mut others = Vec::with_capacity(12);
            for node_index in 0..12 {
                let col = node_index % cols;
                let row = node_index / cols;
                others.push(Rect::new(
                    inner.origin.x + col as f32 * (cell_w + gap),
                    inner.origin.y + row as f32 * (cell_h + gap),
                    cell_w.min(96.0),
                    cell_h.min(58.0),
                ));
            }
            let mut snapper = Snapper::new(SnapConfig {
                threshold_px: threshold.max(2.0),
                ..SnapConfig::default()
            });
            let moving = Rect::new(current.x, current.y, 1.0, 1.0);
            let result = snapper.snap(moving, &others, 1.0);
            for guide in &result.guides {
                let line = match guide.axis {
                    Axis::X => Rect::new(
                        guide.coordinate,
                        guide.start.max(rect.origin.y + 8.0),
                        1.0,
                        (guide.end - guide.start).max(rect.size.y - 16.0),
                    ),
                    Axis::Y => Rect::new(
                        guide.start.max(rect.origin.x + 8.0),
                        guide.coordinate,
                        (guide.end - guide.start).max(rect.size.x - 16.0),
                        1.0,
                    ),
                };
                ctx.canvas.rect(line, 0.0, palette.warning, 0, 0.0, 0.0);
            }
        }
        ctx.canvas.text(
            &format!("{:.0} × {:.0}", marquee.size.x, marquee.size.y),
            Rect::new(marquee.origin.x, marquee.origin.y - 16.0, 96.0, 14.0),
            12.0,
            palette.primary,
            AlignX::Start,
            AlignY::Top,
        );
    }
    let locale = ctx.state.locale;
    ctx.canvas.text(
        &if locale.is_zh() {
            format!(
                "已选 {selected_count} 项 · {} · 拖拽框选",
                if snapping {
                    "吸附引擎"
                } else {
                    "矩形框选"
                }
            )
        } else {
            format!(
                "{selected_count} selected · {} · drag to select",
                if snapping { "snap engine" } else { "marquee" }
            )
        },
        Rect::new(
            rect.origin.x + 12.0,
            rect.max().y - 22.0,
            rect.size.x - 24.0,
            16.0,
        ),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );
    ctx.canvas.end_clip();
    ctx.control(
        1,
        inner,
        Role::Group,
        locale.demo_pick("Selection surface", "框选操作表面"),
        false,
    );
    ctx.canvas.scroll_zone(rect, 3);
}

pub fn undo(ctx: &mut DemoCtx<'_, '_>) {
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let show_labels = ctx.knob_on(0);
    let applied = ctx.state.demo.history_index;
    let total = ctx.state.demo.history.len();

    let stage = Rect::new(
        rect.origin.x,
        rect.origin.y,
        rect.size.x * 0.56 - 8.0,
        rect.size.y,
    );
    ctx.canvas
        .rect(stage, 8.0, palette.stage_bg, palette.card_border, 1.0, 0.0);
    let progress = applied as f32 / total.max(1) as f32;
    let node = Rect::new(
        stage.origin.x + 24.0 + (stage.size.x - 172.0) * progress,
        stage.origin.y + stage.size.y * 0.5 - 30.0,
        124.0,
        60.0,
    );
    ctx.canvas.rect(node, 8.0, palette.primary, 0, 0.0, 12.0);
    let locale = ctx.state.locale;
    ctx.canvas.text(
        locale.demo_pick("node", "节点"),
        node,
        12.0,
        palette.on_primary,
        AlignX::Center,
        AlignY::Center,
    );
    let stack = &ctx.state.demo.undo_stack;
    ctx.canvas.text(
        &if locale.is_zh() {
            format!(
                "已应用 {applied} / {total} · 事务栈 {}/{} ({} B)",
                stack.depth(),
                stack.depth() + stack.redo_depth(),
                stack.bytes()
            )
        } else {
            format!(
                "applied {applied} / {total} · stack {}/{} ({} B)",
                stack.depth(),
                stack.depth() + stack.redo_depth(),
                stack.bytes()
            )
        },
        Rect::new(
            stage.origin.x + 14.0,
            stage.origin.y + 10.0,
            stage.size.x - 28.0,
            16.0,
        ),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Top,
    );

    let panel = Rect::new(
        rect.max().x - rect.size.x * 0.42,
        rect.origin.y,
        rect.size.x * 0.42 - 8.0,
        rect.size.y,
    );
    ctx.canvas
        .rect(panel, 8.0, palette.card_bg, palette.card_border, 1.0, 0.0);
    let undo = Rect::new(panel.origin.x + 12.0, panel.origin.y + 12.0, 38.0, 30.0);
    let redo = Rect::new(undo.max().x + 6.0, undo.origin.y, 38.0, 30.0);
    widgets::icon_button(
        ctx.canvas,
        ctx.part(1),
        undo,
        Icon::Undo,
        locale.demo_pick("Undo", "撤销"),
        false,
    );
    widgets::icon_button(
        ctx.canvas,
        ctx.part(2),
        redo,
        Icon::Redo,
        locale.demo_pick("Redo", "重做"),
        false,
    );
    ctx.canvas.text(
        &if locale.is_zh() {
            format!("{total} 条命令")
        } else {
            format!("{total} command(s)")
        },
        Rect::new(
            redo.max().x + 8.0,
            undo.origin.y,
            panel.max().x - redo.max().x - 18.0,
            30.0,
        ),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );
    let timeline_top = panel.origin.y + 54.0;
    for (index, label) in ctx.state.demo.history.iter().enumerate() {
        let y = timeline_top + index as f32 * 28.0;
        if y + 24.0 > panel.max().y {
            break;
        }
        let active = index < applied;
        ctx.canvas.rect(
            Rect::new(panel.origin.x + 12.0, y + 8.0, 8.0, 8.0),
            4.0,
            if active {
                palette.primary
            } else {
                palette.control_track
            },
            0,
            0.0,
            0.0,
        );
        if index > 0 {
            ctx.canvas.rect(
                Rect::new(panel.origin.x + 15.5, y + 14.0, 1.0, 14.0),
                0.0,
                palette.divider,
                0,
                0.0,
                0.0,
            );
        }
        if show_labels {
            let localized_label = if locale.is_zh() {
                match *label {
                    "Open canvas" => "打开画布",
                    "Add node" => "新增节点",
                    "Move node" => "移动节点",
                    other => other,
                }
            } else {
                label
            };
            ctx.canvas.text(
                localized_label,
                Rect::new(panel.origin.x + 28.0, y, panel.size.x - 40.0, 24.0),
                12.0,
                if active {
                    palette.text
                } else {
                    palette.text_muted
                },
                AlignX::Start,
                AlignY::Center,
            );
        }
        ctx.canvas.text(
            &format!("{:02}", index + 1),
            Rect::new(panel.max().x - 34.0, y, 22.0, 24.0),
            12.0,
            palette.text_muted,
            AlignX::End,
            AlignY::Center,
        );
    }
    let add = Rect::new(
        panel.origin.x + 12.0,
        panel.max().y - 40.0,
        panel.size.x - 24.0,
        28.0,
    );
    widgets::button(
        ctx.canvas,
        ctx.part(3),
        add,
        locale.demo_pick("Push “Move node”", "推入「移动节点」"),
        ButtonVariant::Secondary,
        true,
    );
}

#[derive(Copy, Clone)]
struct ProceduralSubjectParams {
    accent: u16,
    zoom: f32,
    pan: Vec2,
    rotation_deg: f32,
    mirror_x: bool,
    source_variant: usize,
}

fn paint_procedural_subject(
    ctx: &mut DemoCtx<'_, '_>,
    pane_rect: Rect,
    params: ProceduralSubjectParams,
) {
    let palette = *ctx.canvas.palette;
    ctx.canvas.begin_clip(pane_rect);
    let center = pane_rect.center() + params.pan;
    let step = (20.0 * params.zoom).clamp(10.0, 44.0);
    let mut x = pane_rect.origin.x + (center.x - pane_rect.origin.x).rem_euclid(step);
    while x < pane_rect.max().x {
        let mut y = pane_rect.origin.y + (center.y - pane_rect.origin.y).rem_euclid(step);
        while y < pane_rect.max().y {
            ctx.canvas.rect(
                Rect::new(x, y, 1.5, 1.5),
                0.0,
                palette.grid_dot,
                0,
                0.0,
                0.0,
            );
            y += step;
        }
        x += step;
    }

    let rad = params.rotation_deg.to_radians();
    let cos_r = rad.cos();
    let sin_r = rad.sin();
    let flip = if params.mirror_x { -1.0 } else { 1.0 };
    let base_w = (58.0 * params.zoom).clamp(24.0, pane_rect.size.x * 0.72);
    let base_h = (36.0 * params.zoom).clamp(16.0, pane_rect.size.y * 0.62);
    let offset_x = (14.0 * flip * cos_r - 8.0 * sin_r) * params.zoom.min(2.0);
    let offset_y = (14.0 * flip * sin_r + 8.0 * cos_r) * params.zoom.min(2.0);

    let main_card = Rect::new(
        center.x - base_w * 0.5,
        center.y - base_h * 0.5,
        base_w,
        base_h,
    );
    ctx.canvas
        .rect(main_card, 4.0, params.accent, palette.card_border, 1.0, 0.0);

    let marker_size = (12.0 * params.zoom).clamp(8.0, 26.0);
    let marker_rect = Rect::new(
        center.x + offset_x - marker_size * 0.5,
        center.y + offset_y - marker_size * 0.5,
        marker_size,
        marker_size,
    );
    let marker_fill = match params.source_variant % 4 {
        0 => palette.primary,
        1 => palette.success,
        2 => palette.warning,
        _ => palette.secondary,
    };
    ctx.canvas.rect(marker_rect, 2.0, marker_fill, 0, 0.0, 0.0);

    ctx.canvas.rect(
        Rect::new(center.x - 10.0, center.y, 20.0, 1.0),
        0.0,
        palette.text_muted,
        0,
        0.0,
        0.0,
    );
    ctx.canvas.rect(
        Rect::new(center.x, center.y - 10.0, 1.0, 20.0),
        0.0,
        palette.text_muted,
        0,
        0.0,
        0.0,
    );
    ctx.canvas.end_clip();
}

pub fn multi_viewport_stage(ctx: &mut DemoCtx<'_, '_>, multi_source: bool) {
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let locale = ctx.state.locale;

    ctx.canvas
        .rect(rect, 8.0, palette.stage_bg, palette.card_border, 1.0, 0.0);
    let stage_rect = Rect::new(
        rect.origin.x + 1.0,
        rect.origin.y + 1.0,
        (rect.size.x - 2.0).max(1.0),
        (rect.size.y - 28.0).max(1.0),
    );
    let footer_rect = Rect::new(
        rect.origin.x + 12.0,
        rect.max().y - 24.0,
        (rect.size.x - 24.0).max(1.0),
        18.0,
    );

    if !multi_source {
        let layout_idx = ctx.knob(0).round() as usize;
        let mirror_x = ctx.knob_on(1);
        let detail_zoom = ctx.knob(2).clamp(1.0, 4.0);
        let detail_angle = ctx.knob(3);

        let (preset, pane_ids): (StagePreset, Vec<StagePaneId>) = match layout_idx {
            0 => (
                StagePreset::SideBySide,
                vec![StagePaneId(1), StagePaneId(2)],
            ),
            2 => (
                StagePreset::MainWithSideStack,
                vec![StagePaneId(1), StagePaneId(2), StagePaneId(3)],
            ),
            _ => (
                StagePreset::Grid2x2,
                vec![
                    StagePaneId(1),
                    StagePaneId(2),
                    StagePaneId(3),
                    StagePaneId(4),
                ],
            ),
        };
        let layout = StageLayout::from_preset(preset, &pane_ids);
        let solved = layout.solve(stage_rect, 1.0);

        let mut scene = CanvasSceneSpec::single(CanvasSceneId(1), CanvasSourceId(1));
        scene.scene_mirror = SceneMirrorState::new(mirror_x, false);
        scene.scene_effect.tiling = ViewportTilingMode::Off;
        let policy = AttributeScopePolicy::default_policy();

        let tints = [
            palette.primary_soft,
            palette.secondary_soft,
            palette.success_soft,
            palette.warning_soft,
        ];

        for (idx, solved_pane) in solved.panes.iter().enumerate() {
            let mut vp = SceneViewportSpec::new(solved_pane.pane_id, scene.scene_id);
            let zoom = match idx {
                0 => 1.0,
                1 => detail_zoom,
                2 => (detail_zoom * 0.75).max(1.0),
                _ => (detail_zoom * 1.25).min(4.0),
            };
            vp.camera.zoom = zoom;
            vp.viewport_rotation_deg = if idx == 0 { 0.0 } else { detail_angle };
            vp.viewport_effect.filter = if idx == 1 {
                ViewportFilterMode::Nearest
            } else {
                ViewportFilterMode::Auto
            };
            let effective = vp.resolve_presentation(&scene, &policy);
            paint_procedural_subject(
                ctx,
                solved_pane.rect,
                ProceduralSubjectParams {
                    accent: tints[idx % tints.len()],
                    zoom: vp.camera.zoom,
                    pan: Vec2::ZERO,
                    rotation_deg: effective.rotation_deg,
                    mirror_x: effective.mirror.flip_x,
                    source_variant: 0,
                },
            );

            let caption = format!(
                "V{} · {:.0}% · {:.0}°",
                idx + 1,
                vp.camera.zoom * 100.0,
                effective.rotation_deg
            );
            ctx.canvas.text(
                &caption,
                Rect::new(
                    solved_pane.rect.origin.x + 8.0,
                    solved_pane.rect.max().y - 20.0,
                    (solved_pane.rect.size.x - 16.0).max(1.0),
                    16.0,
                ),
                12.0,
                palette.text_muted,
                AlignX::Start,
                AlignY::Center,
            );
        }

        for divider in &solved.dividers {
            let hairline = if divider.is_vertical {
                Rect::new(
                    divider.rect.origin.x + (divider.rect.size.x - 1.0) * 0.5,
                    divider.rect.origin.y,
                    1.0,
                    divider.rect.size.y,
                )
            } else {
                Rect::new(
                    divider.rect.origin.x,
                    divider.rect.origin.y + (divider.rect.size.y - 1.0) * 0.5,
                    divider.rect.size.x,
                    1.0,
                )
            };
            ctx.canvas
                .rect(hairline, 0.0, palette.card_border, 0, 0.0, 0.0);
        }

        let scope_summary = if locale.is_zh() {
            format!(
                "单源共享 {} 视口 · 镜像({}) · 旋转({})",
                solved.panes.len(),
                if matches!(policy.mirror, AttributeScope::Scene) {
                    "场景级"
                } else {
                    "视口级"
                },
                if matches!(policy.rotation, AttributeScope::Viewport) {
                    "视口级"
                } else {
                    "场景级"
                }
            )
        } else {
            format!(
                "1 source · {} panes · mirror(Scene) · rotation(Viewport)",
                solved.panes.len()
            )
        };
        ctx.canvas.text(
            &scope_summary,
            footer_rect,
            12.0,
            palette.text_muted,
            AlignX::Start,
            AlignY::Center,
        );
    } else {
        let scale_space = if ctx.knob(0).round() as usize == 1 {
            SyncScaleSpace::PhysicalOneToOne
        } else {
            SyncScaleSpace::NormalizedFit
        };
        let mask = match ctx.knob(1).round() as usize {
            1 => SyncFilterMask::camera_only(),
            2 => SyncFilterMask::all(),
            _ => SyncFilterMask::default_mask(),
        };
        let group_a_zoom = ctx.knob(2).clamp(0.5, 3.0);
        let group_a_pan_x = ctx.knob(3);

        let pane_ids = [
            StagePaneId(1),
            StagePaneId(2),
            StagePaneId(3),
            StagePaneId(4),
        ];
        let layout = StageLayout::from_preset(StagePreset::Grid2x2, &pane_ids);
        let solved = layout.solve(stage_rect, 1.0);

        let mut router = MultiSyncGroupRouter::new();
        router.set_group_config(
            DEFAULT_PRIMARY_SYNC_GROUP,
            SyncGroupConfig::new(scale_space, mask),
        );
        router.set_group_config(
            2,
            SyncGroupConfig::new(
                SyncScaleSpace::NormalizedFit,
                SyncFilterMask::default_mask(),
            ),
        );

        let content_sizes = [
            [1024.0, 1024.0],
            [2048.0, 2048.0],
            [1024.0, 1024.0],
            [1600.0, 900.0],
        ];
        let groups = [
            Some(DEFAULT_PRIMARY_SYNC_GROUP),
            Some(DEFAULT_PRIMARY_SYNC_GROUP),
            Some(2),
            None,
        ];
        let mut viewports: Vec<SyncedViewportState> = solved
            .panes
            .iter()
            .enumerate()
            .map(|(i, p)| {
                SyncedViewportState::new(
                    p.pane_id.as_u64(),
                    CanvasSceneId(i as u64 + 1),
                    groups[i],
                    [p.rect.size.x, p.rect.size.y],
                    content_sizes[i],
                )
            })
            .collect();

        let _ = router.apply_camera_input(
            1,
            StageCameraInput::SetZoom { zoom: group_a_zoom },
            false,
            &mut viewports,
        );
        let _ = router.apply_camera_input(
            1,
            StageCameraInput::PanBy {
                delta: Vec2::new(group_a_pan_x, 0.0),
            },
            false,
            &mut viewports,
        );

        let tints = [
            palette.primary_soft,
            palette.success_soft,
            palette.warning_soft,
            palette.secondary_soft,
        ];

        for (idx, solved_pane) in solved.panes.iter().enumerate() {
            let vp = viewports[idx];
            paint_procedural_subject(
                ctx,
                solved_pane.rect,
                ProceduralSubjectParams {
                    accent: tints[idx % tints.len()],
                    zoom: vp.camera.zoom,
                    pan: vp.camera.center,
                    rotation_deg: vp.camera.rotation_deg,
                    mirror_x: false,
                    source_variant: idx,
                },
            );
            let group_tag = match vp.sync_group {
                Some(1) => "G1",
                Some(2) => "G2",
                Some(_) => "G*",
                None => "Free",
            };
            let caption = format!(
                "S{} · {} · {:.0}%",
                idx + 1,
                group_tag,
                vp.camera.zoom * 100.0
            );
            ctx.canvas.text(
                &caption,
                Rect::new(
                    solved_pane.rect.origin.x + 8.0,
                    solved_pane.rect.max().y - 20.0,
                    (solved_pane.rect.size.x - 16.0).max(1.0),
                    16.0,
                ),
                12.0,
                palette.text_muted,
                AlignX::Start,
                AlignY::Center,
            );
        }

        for divider in &solved.dividers {
            let hairline = if divider.is_vertical {
                Rect::new(
                    divider.rect.origin.x + (divider.rect.size.x - 1.0) * 0.5,
                    divider.rect.origin.y,
                    1.0,
                    divider.rect.size.y,
                )
            } else {
                Rect::new(
                    divider.rect.origin.x,
                    divider.rect.origin.y + (divider.rect.size.y - 1.0) * 0.5,
                    divider.rect.size.x,
                    1.0,
                )
            };
            ctx.canvas
                .rect(hairline, 0.0, palette.card_border, 0, 0.0, 0.0);
        }

        let summary = if locale.is_zh() {
            format!(
                "G1 联动(S1/S2) · G2 独立(S3) · 自由(S4) · 掩码({} 位开启)",
                [
                    mask.pan,
                    mask.zoom,
                    mask.rotation,
                    mask.mirror,
                    mask.tiling,
                    mask.channel_mode,
                    mask.filter,
                    mask.pixel_grid,
                    mask.backdrop,
                ]
                .into_iter()
                .filter(|b| *b)
                .count()
            )
        } else {
            format!(
                "G1 synced (S1/S2) · G2 (S3) · Free (S4) · mask {}/9",
                [
                    mask.pan,
                    mask.zoom,
                    mask.rotation,
                    mask.mirror,
                    mask.tiling,
                    mask.channel_mode,
                    mask.filter,
                    mask.pixel_grid,
                    mask.backdrop,
                ]
                .into_iter()
                .filter(|b| *b)
                .count()
            )
        };
        ctx.canvas.text(
            &summary,
            footer_rect,
            12.0,
            palette.text_muted,
            AlignX::Start,
            AlignY::Center,
        );
    }

    ctx.control(
        1,
        stage_rect,
        Role::Group,
        locale.demo_pick("Multi-viewport stage", "多视口舞台"),
        false,
    );
}

pub fn multi_layer_wipe(ctx: &mut DemoCtx<'_, '_>) {
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let locale = ctx.state.locale;

    let mode_idx = ctx.knob(0).round() as usize;
    let layer_count = match ctx.knob(1).round() as usize {
        0 => 2,
        2 => 4,
        _ => 3,
    };
    let sub_mode_idx = ctx.knob(2).round() as usize;
    let angle_deg_i = ctx.knob(3).round() as i32;

    let desired_knobs = (mode_idx, layer_count, sub_mode_idx, angle_deg_i);
    if ctx.state.demo.multi_wipe.synced_knobs.get() != desired_knobs {
        ctx.state.demo.multi_wipe.synced_knobs.set(desired_knobs);
        let mut ctrl = ctx.state.demo.multi_wipe.controller.borrow_mut();
        let mode = match mode_idx {
            1 => WipeGeometryMode::RadialPie,
            2 => WipeGeometryMode::ActivePair,
            _ => WipeGeometryMode::ParallelStripes,
        };
        let _ = ctrl.set_layer_count(layer_count);
        let _ = ctrl.set_mode(mode);
        let sub_mode = match sub_mode_idx {
            1 => ActivePairSubMode::onion_skin(0.5),
            2 => ActivePairSubMode::blink(0.65),
            _ => ActivePairSubMode::SplitLine,
        };
        let _ = ctrl.set_active_pair_sub_mode(sub_mode);
        let _ = ctrl
            .state_mut()
            .set_theta_rad((angle_deg_i as f32).to_radians());
    }

    ctx.canvas
        .rect(rect, 8.0, palette.stage_bg, palette.card_border, 1.0, 0.0);
    let stage_rect = Rect::new(
        rect.origin.x + 1.0,
        rect.origin.y + 1.0,
        (rect.size.x - 2.0).max(1.0),
        (rect.size.y - 28.0).max(1.0),
    );
    ctx.state.demo.multi_wipe.stage_rect.set(stage_rect);

    let ctrl_snapshot = ctx.state.demo.multi_wipe.controller.borrow().clone();
    let wipe_state = ctrl_snapshot.state();
    let raw_rect = [
        stage_rect.origin.x,
        stage_rect.origin.y,
        stage_rect.size.x,
        stage_rect.size.y,
    ];
    let layer_clips: Vec<SpatialClipParams> = match wipe_state.mode {
        WipeGeometryMode::ParallelStripes => {
            build_parallel_stripe_clips(raw_rect, wipe_state.theta_rad, &wipe_state.splits)
        }
        WipeGeometryMode::RadialPie => {
            build_radial_pie_clips(raw_rect, wipe_state.center_norm, &wipe_state.ray_angles_rad)
        }
        WipeGeometryMode::ActivePair => match wipe_state.active_pair_sub_mode {
            ActivePairSubMode::SplitLine => build_parallel_stripe_clips(
                raw_rect,
                wipe_state.theta_rad,
                &[wipe_state.active_split],
            ),
            ActivePairSubMode::OnionSkin { .. } | ActivePairSubMode::Blink { .. } => {
                vec![SpatialClipParams::none(); 2]
            }
        },
    };

    let layer_fills = [
        palette.primary_soft,
        palette.success_soft,
        palette.warning_soft,
        palette.secondary_soft,
    ];
    let cols = 28usize;
    let rows = 16usize;
    let cell_w = stage_rect.size.x / cols as f32;
    let cell_h = stage_rect.size.y / rows as f32;

    ctx.canvas.begin_clip(stage_rect);
    for r in 0..rows {
        for c in 0..cols {
            let cx = stage_rect.origin.x + (c as f32 + 0.5) * cell_w;
            let cy = stage_rect.origin.y + (r as f32 + 0.5) * cell_h;
            let cell_rect = Rect::new(
                stage_rect.origin.x + c as f32 * cell_w,
                stage_rect.origin.y + r as f32 * cell_h,
                cell_w + 0.5,
                cell_h + 0.5,
            );

            let (chosen_layer, opacity) = match wipe_state.mode {
                WipeGeometryMode::ActivePair => match wipe_state.active_pair_sub_mode {
                    ActivePairSubMode::OnionSkin { opacity } => {
                        let use_target = (r + c) % 2 == 0;
                        if use_target {
                            (wipe_state.target_layer, opacity.max(0.35))
                        } else {
                            (wipe_state.base_layer, 0.85)
                        }
                    }
                    ActivePairSubMode::Blink { show_target, .. } => {
                        let idx = if show_target {
                            wipe_state.target_layer
                        } else {
                            wipe_state.base_layer
                        };
                        (idx, 0.9)
                    }
                    ActivePairSubMode::SplitLine => {
                        let cov0 = layer_clips
                            .first()
                            .map_or(1.0, |p| evaluate_spatial_clip_params([cx, cy], 1.0, p));
                        if cov0 >= 0.5 {
                            (wipe_state.base_layer, 0.9)
                        } else {
                            (wipe_state.target_layer, 0.9)
                        }
                    }
                },
                WipeGeometryMode::ParallelStripes | WipeGeometryMode::RadialPie => {
                    let mut best = 0usize;
                    let mut best_cov = -1.0_f32;
                    for (idx, params) in layer_clips.iter().enumerate() {
                        let cov = evaluate_spatial_clip_params([cx, cy], 1.0, params);
                        if cov > best_cov {
                            best_cov = cov;
                            best = idx;
                        }
                    }
                    (best, 0.9)
                }
            };

            let checker = if (r + c) % 2 == 0 {
                opacity
            } else {
                opacity * 0.78
            };
            ctx.canvas
                .rect_faded(cell_rect, 0.0, layer_fills[chosen_layer % 4], checker);
        }
    }

    let overlay_node = ctx.part(1);
    let overlay_out = paint_multi_layer_wipe_overlay(overlay_node, &ctrl_snapshot, stage_rect);
    ctx.canvas.control_output(overlay_node, &overlay_out);
    ctx.canvas.end_clip();

    ctx.control(
        1,
        stage_rect,
        Role::Group,
        locale.demo_pick("N-image arbitrary-angle clip stage", "N 图任意角度裁剪舞台"),
        false,
    );

    let mode_label = match wipe_state.mode {
        WipeGeometryMode::ParallelStripes => locale.demo_pick("ParallelStripes", "平行条带"),
        WipeGeometryMode::RadialPie => locale.demo_pick("RadialPie", "径向扇形"),
        WipeGeometryMode::ActivePair => locale.demo_pick("ActivePair", "基准/目标比对"),
    };
    let chrome_state = if ctrl_snapshot.is_resting() {
        locale.demo_pick("Resting (1px hairline only)", "静止态（仅 1px 发丝线）")
    } else if ctrl_snapshot.is_dragging() {
        locale.demo_pick("Dragging", "拖拽中")
    } else {
        locale.demo_pick("Proximity hover", "邻近悬停淡入")
    };
    let footer = format!(
        "{} · {}L · {:.0}° · {}",
        mode_label,
        wipe_state.layer_count,
        wipe_state.theta_rad.to_degrees(),
        chrome_state
    );
    ctx.canvas.text(
        &footer,
        Rect::new(
            rect.origin.x + 12.0,
            rect.max().y - 24.0,
            (rect.size.x - 24.0).max(1.0),
            18.0,
        ),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );
}
