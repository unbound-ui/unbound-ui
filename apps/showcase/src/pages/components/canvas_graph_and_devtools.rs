//! `canvas_graph_and_devtools` 分类组件的真实交互示例、专属旋钮与 API 代码片段。
//! lang-allow: bilingual showcase labels and widget API snippets

use std::sync::Arc;
use unbound_input::HitRegion;
use unbound_math::{Color, Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;
use unbound_widgets::canvas_toolbar::{
    CanvasTool, CanvasToolbarDesc, CanvasToolbarState, emit_canvas_toolbar,
};
use unbound_widgets::code_block::{
    CODE_LINE_HEIGHT, CodeBlockDesc, CodeBlockState, emit_code_block_colored,
};
use unbound_widgets::code_editor::{CodeEditorState, emit_code_editor};
use unbound_widgets::curve_editor::{
    CurveEditorDesc, CurveEditorState, GradientEditorState, GradientStop, emit_curve_editor,
    emit_gradient_editor,
};
use unbound_widgets::gizmo::{GizmoDesc, emit_gizmo};
use unbound_widgets::ink_canvas::{InkCanvasDesc, emit_ink_canvas_with_shaper};
use unbound_widgets::ink_presenter::{InkPresenterDesc, emit_ink_presenter};
use unbound_widgets::magnifier::{MagnifierDesc, emit_magnifier_with_shaper};
use unbound_widgets::metadata_control::{MetadataControlDesc, emit_metadata_control_with_shaper};
use unbound_widgets::minimap::{MinimapDesc, MinimapItem, MinimapState, emit_minimap};
use unbound_widgets::node_graph::{
    GraphNodeDesc, GraphWire, NODE_HEADER, NodeGraphState, PinSpec, emit_node_graph,
};
use unbound_widgets::pipeline_visual::{
    PipelineStage, PipelineVisualDesc, emit_pipeline_visual_with_shaper,
};
use unbound_widgets::primitive::{glyphs as push_glyphs, surface as push_surface};
use unbound_widgets::ruler::{GuideAxis, RulerDesc, RulerState, emit_rulers};
use unbound_widgets::swap_chain_panel::{SwapChainPanelDesc, emit_swap_chain_panel_with_shaper};

use unbound_widgets::UiWidget;
use unbound_widgets::light_direction_pad_3d::{
    LightDirectionPad3DDesc, emit_light_direction_pad_3d_with_shaper,
};
use unbound_widgets::orientation_gizmo_3d::{
    GizmoCorner, ORIENTATION_GIZMO_DEFAULT_Z, OrientationGizmo3DDesc, emit_orientation_gizmo_3d,
};
use unbound_widgets::terminal_view::{
    ConsoleBuffer, LogLevel, LogStream, TERMINAL_LINE_HEIGHT, TerminalViewDesc,
};
use unbound_widgets::timeline_track::{Keyframe, TimelineTrackDesc, emit_timeline_track};
use unbound_widgets::viewport_3d::{VIEWPORT_3D_DEFAULT_Z, Viewport3DDesc, emit_viewport_3d};
use unbound_widgets::viewport_3d_camera_inspector::{
    Viewport3DCameraInspectorDesc, emit_viewport_3d_camera_inspector_with_shaper,
};
use unbound_widgets::{PointerPhase, WidgetCatalogId};

use crate::canvas::{AlignX, AlignY};
use crate::pages::{DemoCtx, KnobSpec};
use crate::state::ComponentSandboxState;

const KNOBS_NODE_GRAPH: &[KnobSpec] = &[
    KnobSpec::segmented("Selection", &["None", "Input", "Output", "Both"], 1),
    KnobSpec::toggle("Active Wire", false),
    KnobSpec::toggle("Flow Pin", false),
];

const KNOBS_CANVAS_TOOLBAR: &[KnobSpec] = &[
    KnobSpec::segmented(
        "Tool",
        &["Select", "Hand", "Frame", "Pen", "Connect", "Text"],
        0,
    ),
    KnobSpec::slider("Zoom", 25.0, 400.0, 25.0, 100.0, "%"),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_MINIMAP: &[KnobSpec] = &[
    KnobSpec::slider("Camera X", 0.0, 620.0, 20.0, 240.0, "px"),
    KnobSpec::slider("Camera Y", 0.0, 720.0, 20.0, 180.0, "px"),
    KnobSpec::toggle("Dragging", false),
];

const KNOBS_GIZMO: &[KnobSpec] = &[
    KnobSpec::slider("Rotation", -180.0, 180.0, 15.0, 0.0, "deg"),
    KnobSpec::toggle("Show Size", true),
    KnobSpec::slider("Zoom", 0.5, 2.0, 0.25, 1.0, "x"),
];

const KNOBS_RULER: &[KnobSpec] = &[
    KnobSpec::slider("Zoom", 0.5, 4.0, 0.25, 1.0, "x"),
    KnobSpec::slider("Guide X", 20.0, 320.0, 10.0, 120.0, "px"),
    KnobSpec::toggle("Horizontal Guide", true),
];

const KNOBS_CURVE_EDITOR: &[KnobSpec] = &[
    KnobSpec::segmented(
        "Preset",
        &["Custom", "Ease", "Linear", "EaseIn", "Spring"],
        0,
    ),
    KnobSpec::slider("P1 X", 0.0, 1.0, 0.05, 0.25, ""),
    KnobSpec::slider("P2 Y", 0.0, 1.5, 0.05, 1.0, ""),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_GRADIENT_EDITOR: &[KnobSpec] = &[
    KnobSpec::slider("Stops", 2.0, 4.0, 1.0, 3.0, ""),
    KnobSpec::slider("Mid Offset", 0.15, 0.85, 0.05, 0.5, ""),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_TIMELINE_TRACK: &[KnobSpec] = &[
    KnobSpec::slider("Playhead", 0.0, 4.0, 0.1, 1.6, "s"),
    KnobSpec::slider("Keyframes", 1.0, 6.0, 1.0, 3.0, ""),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_CODE_BLOCK: &[KnobSpec] = &[
    KnobSpec::segmented("Language", &["Rust", "HLSL", "GLSL"], 0),
    KnobSpec::toggle("Line Numbers", true),
    KnobSpec::toggle("Copyable", true),
    KnobSpec::slider("Highlight Line", 0.0, 6.0, 1.0, 2.0, ""),
];

const KNOBS_CODE_EDITOR: &[KnobSpec] = &[
    KnobSpec::slider("Cursor Line", 0.0, 5.0, 1.0, 1.0, ""),
    KnobSpec::toggle("Selection", true),
    KnobSpec::toggle("ReadOnly", false),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_TERMINAL_VIEW: &[KnobSpec] = &[
    KnobSpec::slider("Cursor Line", 0.0, 5.0, 1.0, 4.0, ""),
    KnobSpec::toggle("Follow Tail", true),
    KnobSpec::slider("Radius", 0.0, 12.0, 2.0, 4.0, "px"),
    KnobSpec::toggle("Disabled", false),
];

/// `Viewport3D` 旋钮索引：程序化几何体预设。
pub const VP3D_KNOB_MESH: usize = 0;
/// `Viewport3D` 旋钮索引：着色与图元模式（6 档）。
pub const VP3D_KNOB_SHADING: usize = 1;
/// `Viewport3D` 旋钮索引：透视 / 正交投影模式。
pub const VP3D_KNOB_PROJECTION: usize = 2;
/// `Viewport3D` 旋钮索引：抗锯齿多重采样档位（4x / 1x）。
pub const VP3D_KNOB_MSAA: usize = 3;
/// `Viewport3D` 旋钮索引：离屏渲染分辨率倍率。
pub const VP3D_KNOB_RENDER_SCALE: usize = 4;
/// `Viewport3D` 旋钮索引：地面参考网格开关。
pub const VP3D_KNOB_GRID: usize = 5;
/// `Viewport3D` 旋钮索引：AABB 包围盒线框开关。
pub const VP3D_KNOB_AABB: usize = 6;
/// `Viewport3D` 旋钮索引：自动旋转开关（默认关闭以保持 0 FPS 休眠基线）。
pub const VP3D_KNOB_AUTO_ROTATE: usize = 7;
/// `Viewport3D` 旋钮索引：透明清屏合成开关。
pub const VP3D_KNOB_TRANSPARENT_BG: usize = 8;
/// `Viewport3D` 旋钮索引：指针交互开关。
pub const VP3D_KNOB_INTERACTIVE: usize = 9;
/// `Viewport3D` 旋钮索引：禁用态开关。
pub const VP3D_KNOB_DISABLED: usize = 10;
/// `Viewport3D` 旋钮索引：视口不透明度。
pub const VP3D_KNOB_OPACITY: usize = 11;
/// `Viewport3D` 旋钮索引：视口边框宽度。
pub const VP3D_KNOB_BORDER_WIDTH: usize = 12;

/// `Viewport3D` 旋钮索引：DCC 导航键位预设（Standard / Blender / Maya）。
pub const VP3D_KNOB_NAV_PRESET: usize = 13;
/// `Viewport3D` 旋钮索引：世界坐标系上轴方向（YUp / ZUp）。
pub const VP3D_KNOB_UP_AXIS: usize = 14;
/// `Viewport3D` 旋钮索引：单槽表面纹理模式（None / Albedo / MatCap）。
pub const VP3D_KNOB_SURFACE_TEX: usize = 15;
/// `Viewport3D` 旋钮索引：GGX 表面粗糙度。
pub const VP3D_KNOB_ROUGHNESS: usize = 16;
/// `Viewport3D` 旋钮索引：GGX 表面金属度。
pub const VP3D_KNOB_METALLIC: usize = 17;
/// `Viewport3D` 旋钮索引：线框叠加不透明度。
pub const VP3D_KNOB_WIRE_OPACITY: usize = 18;
/// `Viewport3D` 旋钮索引：反转 Y 轴轨道俯仰。
pub const VP3D_KNOB_INVERT_Y: usize = 19;

/// `Viewport3D` 侧边独立 `Viewport3DCameraInspector` 子节点基址。
pub const VP3D_CAM_INSPECTOR_BASE: u16 = 100;
/// `Viewport3D` 侧边独立 `LightDirectionPad3D` 子节点基址。
pub const VP3D_LIGHT_PAD_BASE: u16 = 200;

/// 独立 `OrientationGizmo3D` 展区旋钮索引：停靠角落。
pub const GIZMO3D_KNOB_CORNER: usize = 0;
/// 独立 `OrientationGizmo3D` 展区旋钮索引：指示器尺寸。
pub const GIZMO3D_KNOB_SIZE: usize = 1;
/// 独立 `OrientationGizmo3D` 展区旋钮索引：指针交互开关。
pub const GIZMO3D_KNOB_INTERACTIVE: usize = 2;

const KNOBS_VIEWPORT_3D: &[KnobSpec] = &[
    KnobSpec::segmented("Mesh", &["Torus Knot", "UV Sphere", "Beveled Cube"], 0),
    KnobSpec::segmented(
        "Shading",
        &[
            "Solid Lit",
            "Faceted",
            "Normals",
            "Wireframe",
            "Solid + Wire",
            "Point Cloud",
        ],
        0,
    ),
    KnobSpec::segmented("Projection", &["Perspective", "Orthographic"], 0),
    KnobSpec::segmented("MSAA", &["4x", "1x"], 0),
    KnobSpec::slider("Render Scale", 0.25, 1.0, 0.25, 1.0, "x"),
    KnobSpec::toggle("Grid", true),
    KnobSpec::toggle("AABB", false),
    KnobSpec::toggle("Auto Rotate", false),
    KnobSpec::toggle("Transparent Bg", false),
    KnobSpec::toggle("Interactive", true),
    KnobSpec::toggle("Disabled", false),
    KnobSpec::slider("Opacity", 0.2, 1.0, 0.1, 1.0, ""),
    KnobSpec::slider("Border Width", 0.0, 4.0, 0.5, 1.0, "px"),
    KnobSpec::segmented("Nav Preset", &["Standard", "Blender", "Maya"], 0),
    KnobSpec::segmented("Up Axis", &["Y-Up", "Z-Up"], 0),
    KnobSpec::segmented("Surface Tex", &["None", "Albedo", "MatCap"], 0),
    KnobSpec::slider("Roughness", 0.04, 1.0, 0.04, 0.45, ""),
    KnobSpec::slider("Metallic", 0.0, 1.0, 0.05, 0.10, ""),
    KnobSpec::slider("Wire Opacity", 0.0, 1.0, 0.05, 0.85, ""),
    KnobSpec::toggle("Invert Y", false),
];

const KNOBS_ORIENTATION_GIZMO_3D: &[KnobSpec] = &[
    KnobSpec::segmented(
        "Corner",
        &["TopRight", "TopLeft", "BottomRight", "BottomLeft"],
        0,
    ),
    KnobSpec::slider("Size", 64.0, 128.0, 8.0, 96.0, "px"),
    KnobSpec::toggle("Interactive", true),
];

const KNOBS_SWAP_CHAIN_PANEL: &[KnobSpec] = &[
    KnobSpec::segmented("Backend", &["Vulkan 1.3", "DirectX 12", "Metal"], 0),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_INK_CANVAS: &[KnobSpec] = &[
    KnobSpec::segmented("Tool", &["Ink Pen", "Highlighter", "Eraser"], 0),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_INK_PRESENTER: &[KnobSpec] = &[
    KnobSpec::slider("Stroke Width", 1.0, 8.0, 0.5, 2.5, "px"),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_METADATA_CONTROL: &[KnobSpec] = &[
    KnobSpec::segmented("Separator", &[" • ", " | ", " / "], 0),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_PIPELINE_VISUAL: &[KnobSpec] = &[
    KnobSpec::slider("Stages", 2.0, 5.0, 1.0, 3.0, ""),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_MAGNIFIER: &[KnobSpec] = &[
    KnobSpec::slider("Zoom Factor", 1.0, 16.0, 1.0, 4.0, "x"),
    KnobSpec::slider("Grid Cells", 3.0, 9.0, 2.0, 5.0, ""),
    KnobSpec::toggle("Disabled", false),
];

/// 将字节偏移安全折算为 `(0-based 行号, 当前行光标前的文本切片)`。
fn cursor_line_and_prefix(text: &str, byte_offset: usize) -> (usize, &str) {
    let mut clamped = byte_offset.min(text.len());
    while clamped > 0 && !text.is_char_boundary(clamped) {
        clamped -= 1;
    }
    let before = &text[..clamped];
    let line_idx = before.bytes().filter(|&b| b == b'\n').count();
    let line_start = before.rfind('\n').map_or(0, |pos| pos + 1);
    (line_idx, &before[line_start..])
}

/// 返回该分类下各组件的专属属性旋钮；未覆盖时返回 `None` 走默认回退。
#[must_use]
pub const fn knobs_for(id: WidgetCatalogId) -> Option<&'static [KnobSpec]> {
    match id {
        WidgetCatalogId::NodeGraph => Some(KNOBS_NODE_GRAPH),
        WidgetCatalogId::CanvasToolbar => Some(KNOBS_CANVAS_TOOLBAR),
        WidgetCatalogId::Minimap => Some(KNOBS_MINIMAP),
        WidgetCatalogId::Gizmo => Some(KNOBS_GIZMO),
        WidgetCatalogId::Ruler => Some(KNOBS_RULER),
        WidgetCatalogId::CurveEditor => Some(KNOBS_CURVE_EDITOR),
        WidgetCatalogId::GradientEditor => Some(KNOBS_GRADIENT_EDITOR),
        WidgetCatalogId::TimelineTrack => Some(KNOBS_TIMELINE_TRACK),
        WidgetCatalogId::CodeBlock => Some(KNOBS_CODE_BLOCK),
        WidgetCatalogId::CodeEditor => Some(KNOBS_CODE_EDITOR),
        WidgetCatalogId::TerminalView => Some(KNOBS_TERMINAL_VIEW),
        WidgetCatalogId::OrientationGizmo3D => Some(KNOBS_ORIENTATION_GIZMO_3D),
        WidgetCatalogId::Viewport3D => Some(KNOBS_VIEWPORT_3D),
        WidgetCatalogId::SwapChainPanel => Some(KNOBS_SWAP_CHAIN_PANEL),
        WidgetCatalogId::InkCanvas => Some(KNOBS_INK_CANVAS),
        WidgetCatalogId::InkPresenter => Some(KNOBS_INK_PRESENTER),
        WidgetCatalogId::MetadataControl => Some(KNOBS_METADATA_CONTROL),
        WidgetCatalogId::PipelineVisual => Some(KNOBS_PIPELINE_VISUAL),
        WidgetCatalogId::Magnifier => Some(KNOBS_MAGNIFIER),
        _ => None,
    }
}

/// 返回该分类下各组件的真实 API 示例代码；未覆盖时返回 `None` 走默认回退。
#[must_use]
pub const fn code_for(id: WidgetCatalogId) -> Option<&'static str> {
    match id {
        WidgetCatalogId::NodeGraph => Some(
            r#"let nodes = vec![
    GraphNodeDesc::new(1, pos_a, Vec2::new(180.0, 128.0), "Input")
        .with_ports(
            vec![PinSpec::new("uv"), PinSpec::new("time")],
            vec![PinSpec::new("color"), PinSpec::new("mask")],
        ),
    GraphNodeDesc::new(2, pos_b, Vec2::new(180.0, 128.0), "Output")
        .with_ports(
            vec![PinSpec::new("color"), PinSpec::new("alpha")],
            vec![PinSpec::new("frame")],
        ),
];
let wires = [GraphWire { from_node: 1, from_pin: 0, to_node: 2, to_pin: 0 }];
let mut ng_state = NodeGraphState::new();
ng_state.select(1);
let out = emit_node_graph(node, &nodes, &wires, &ng_state, &node_glyphs);"#,
        ),
        WidgetCatalogId::CanvasToolbar => Some(
            r#"let desc = CanvasToolbarDesc::new(viewport);
let mut toolbar = CanvasToolbarState::new(1.0);
toolbar.set_tool(CanvasTool::Pen);
let out = emit_canvas_toolbar(node, &desc, &toolbar, &glyphs, state);"#,
        ),
        WidgetCatalogId::Minimap => Some(
            r#"let desc = MinimapDesc::new(rect, world_bounds, camera_viewport);
let mut mm_state = MinimapState::new();
mm_state.begin();
let (out, hit) = emit_minimap(node, &desc, &items, &mm_state, state);"#,
        ),
        WidgetCatalogId::Gizmo => Some(
            r#"let desc = GizmoDesc::new(bounds, 1.0).with_rotation(0.25);
let out = emit_gizmo(node, &desc, None, &[], &size_glyphs, state);"#,
        ),
        WidgetCatalogId::Ruler => Some(
            r#"let desc = RulerDesc::new(viewport, 1.0, Vec2::ZERO);
let mut ruler_state = RulerState::new();
ruler_state.begin(GuideAxis::X, 120.0);
ruler_state.end();
let out = emit_rulers(node, &desc, &ruler_state, state).output;"#,
        ),
        WidgetCatalogId::CurveEditor => Some(
            r#"let mut desc = CurveEditorDesc::new(rect);
desc.padding = 26.0;
let curve = CurveEditorState::with_points(Vec2::new(0.25, 0.1), Vec2::new(0.25, 1.0));
let out = emit_curve_editor(node, &desc, &curve, state);"#,
        ),
        WidgetCatalogId::GradientEditor => Some(
            r#"let mut grad = GradientEditorState::new();
grad.add_stop(GradientStop {
    offset: 0.5,
    color: Color::from_srgb8(56, 189, 248, 255),
});
let out = emit_gradient_editor(node, rect, &grad, state, 100);"#,
        ),
        WidgetCatalogId::TimelineTrack => Some(
            r#"let desc = TimelineTrackDesc::new(
    rect,
    1.6,
    4.0,
    vec![Keyframe { track: 0, time: 0.6 }, Keyframe { track: 1, time: 1.4 }],
);
let out = emit_timeline_track(node, &desc, state, &glyphs);"#,
        ),
        WidgetCatalogId::CodeBlock => Some(
            r#"let mut desc = CodeBlockDesc::new(rect, code, "rust");
desc.show_numbers = true;
desc.copyable = true;
desc.highlight_lines = vec![2];
let out = emit_code_block(node, &desc, &CodeBlockState::new(), &glyphs, state);"#,
        ),
        WidgetCatalogId::CodeEditor => Some(
            r#"let mut editor = CodeEditorState::new("fn greet(name: &str) -> String {\n    format!(\"Hello, {name}!\")\n}");
editor.cursor_line = 1;
editor.set_read_only(false);
let desc = editor.to_desc(rect);
let out = emit_code_editor(node, &desc, state, &glyphs);"#,
        ),
        WidgetCatalogId::TerminalView => Some(
            r#"let mut desc = TerminalViewDesc::new(rect).with_lines(lines);
desc.follow_tail = true;
let mut term_state = TerminalViewState::new();
term_state.cursor_line = 4;
let out = emit_terminal_view_with_glyphs(node, &desc, &term_state, state, &glyphs);"#,
        ),
        WidgetCatalogId::OrientationGizmo3D => Some(
            r#"let gizmo_desc = OrientationGizmo3DDesc::new(camera)
    .with_corner(GizmoCorner::TopRight)
    .with_size(84.0)
    .with_hovered_axis(hovered_axis)
    .with_interactive(true);
let out = emit_orientation_gizmo_3d(node, viewport_rect, &gizmo_desc, state);
if let Some(axis) = hit_test_gizmo_axis(gizmo_desc.gizmo_rect(viewport_rect), &camera, pos) {
    transition.start(axis.view_preset());
}"#,
        ),
        WidgetCatalogId::Viewport3D => Some(
            r#"let mut vp_state = Viewport3DState::new(viewport_id)
    .with_camera(camera)
    .with_bounds(aabb_min, aabb_max);
// In Application::reduce:
vp_state.managed_update(&event, ctx);

let vp_desc = Viewport3DDesc::new(viewport_id)
    .with_size(rect.size)
    .with_gizmo(vp_state.camera)
    .with_toolbar(Viewport3DToolbarDesc::new())
    .with_stats_overlay(Viewport3DStatsOverlayDesc::new(stats))
    .with_scale_bar(Viewport3DScaleBarDesc::new(vp_state.camera));
view.viewport_3d(ui_key!("vp3d"), vp_desc);"#,
        ),
        WidgetCatalogId::SwapChainPanel => Some(
            r#"let desc = SwapChainPanelDesc::new(rect, "Vulkan 1.3 SwapChain");
let out = emit_swap_chain_panel_with_shaper(node, &desc, state, shaper);"#,
        ),
        WidgetCatalogId::InkCanvas => Some(
            r#"let desc = InkCanvasDesc::new(rect, "Ink Pen").with_active_tool(0);
let out = emit_ink_canvas_with_shaper(node, &desc, state, shaper);"#,
        ),
        WidgetCatalogId::InkPresenter => Some(
            r#"let desc = InkPresenterDesc::new(rect).with_stroke_width(2.5);
let out = emit_ink_presenter(node, &desc, state);"#,
        ),
        WidgetCatalogId::MetadataControl => Some(
            r#"let desc = MetadataControlDesc::new(
    rect,
    vec![
        MetadataItem::new("WinUI 3"),
        MetadataItem::new("WCT 8.2"),
        MetadataItem::new("MIT"),
    ],
)
.with_separator(" • ");
let out = emit_metadata_control_with_shaper(node, &desc, state, shaper);"#,
        ),
        WidgetCatalogId::PipelineVisual => Some(
            r#"let desc = PipelineVisualDesc::new(
    rect,
    vec![
        PipelineStage::new("Source"),
        PipelineStage::new("Blur"),
        PipelineStage::new("Blend"),
    ],
);
let out = emit_pipeline_visual_with_shaper(node, &desc, state, shaper);"#,
        ),
        WidgetCatalogId::Magnifier => Some(
            r#"let desc = MagnifierDesc::new(rect)
    .with_zoom_factor(4.0)
    .with_grid_cells(5)
    .with_label("4.0x");
let out = emit_magnifier_with_shaper(node, &desc, state, shaper);"#,
        ),
        _ => None,
    }
}

/// 渲染该分类下组件的真实交互舞台；已处理返回 `true`，否则返回 `false` 走默认回退。
pub fn render(ctx: &mut DemoCtx<'_, '_>, id: WidgetCatalogId) -> bool {
    if !matches!(
        id,
        WidgetCatalogId::NodeGraph
            | WidgetCatalogId::CanvasToolbar
            | WidgetCatalogId::Minimap
            | WidgetCatalogId::Gizmo
            | WidgetCatalogId::Ruler
            | WidgetCatalogId::CurveEditor
            | WidgetCatalogId::GradientEditor
            | WidgetCatalogId::TimelineTrack
            | WidgetCatalogId::CodeBlock
            | WidgetCatalogId::CodeEditor
            | WidgetCatalogId::TerminalView
            | WidgetCatalogId::HexView
            | WidgetCatalogId::OrientationGizmo3D
            | WidgetCatalogId::PixelInspector
            | WidgetCatalogId::Viewport2D
            | WidgetCatalogId::Viewport3D
            | WidgetCatalogId::SwapChainPanel
            | WidgetCatalogId::InkCanvas
            | WidgetCatalogId::InkPresenter
            | WidgetCatalogId::MetadataControl
            | WidgetCatalogId::PipelineVisual
            | WidgetCatalogId::Magnifier
    ) {
        return false;
    }

    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let is_editing = matches!(
        id,
        WidgetCatalogId::CodeEditor | WidgetCatalogId::TerminalView
    ) && ctx.state.sandbox.is_text_focused(id);
    let title_text = if is_editing {
        format!(
            "{} • {}",
            id.module_name(),
            ctx.state.locale.pick("Editing", "编辑中")
        )
    } else {
        id.module_name().to_owned()
    };
    ctx.canvas.text(
        &title_text,
        Rect::new(
            rect.origin.x + 16.0,
            rect.origin.y + 12.0,
            rect.size.x - 32.0,
            18.0,
        ),
        11.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Top,
    );

    let pad_x = 24.0_f32;
    let stage = Rect::new(
        rect.origin.x + pad_x,
        rect.origin.y + 42.0,
        (rect.size.x - pad_x * 2.0).max(40.0),
        (rect.size.y - 66.0).max(40.0),
    );
    ctx.state.sandbox.set_stage_rect(id, stage);

    let node = ctx.part(1);
    let selected = ctx.state.sandbox.get_toggle(id) || ctx.state.sandbox.get_selected(id) > 0;

    match id {
        WidgetCatalogId::NodeGraph => {
            let sel_mode = ctx
                .state
                .sandbox
                .selected_indices
                .get(&(id as u8))
                .copied()
                .unwrap_or_else(|| ctx.knob(0).round().max(0.0) as usize);
            let active_wire = ctx
                .state
                .sandbox
                .toggles
                .get(&(id as u8))
                .copied()
                .unwrap_or_else(|| ctx.knob_on(1));
            let flow_pin = ctx.knob_on(2);

            let node_w = ((stage.size.x - 110.0) * 0.5).clamp(132.0, 200.0);
            let node_h = (stage.size.y * 0.45).clamp(108.0, 148.0);
            let gap = (stage.size.x - node_w * 2.0 - 24.0).clamp(56.0, 160.0);
            let total_w = node_w * 2.0 + gap;
            let start_x = stage.origin.x + ((stage.size.x - total_w) * 0.5).max(8.0);
            let center_y = stage.origin.y + ((stage.size.y - node_h) * 0.5).max(12.0);
            let offset_y = ((stage.size.y - node_h) * 0.14).clamp(0.0, 28.0);

            let out_pin_a = if flow_pin {
                PinSpec::new("next").flow()
            } else {
                PinSpec::new("color")
            };
            let in_pin_b = if flow_pin {
                PinSpec::new("exec").flow()
            } else {
                PinSpec::new("color")
            };
            let nodes = vec![
                GraphNodeDesc::new(
                    1,
                    Vec2::new(start_x, (center_y - offset_y).max(stage.origin.y + 8.0)),
                    Vec2::new(node_w, node_h),
                    "Input",
                )
                .with_ports(
                    vec![PinSpec::new("uv"), PinSpec::new("time")],
                    vec![out_pin_a, PinSpec::new("mask")],
                ),
                GraphNodeDesc::new(
                    2,
                    Vec2::new(
                        start_x + node_w + gap,
                        (center_y + offset_y).min(stage.max().y - node_h - 8.0),
                    ),
                    Vec2::new(node_w, node_h),
                    "Output",
                )
                .with_ports(
                    vec![in_pin_b, PinSpec::new("alpha")],
                    vec![PinSpec::new("frame")],
                ),
            ];
            let wires = [
                GraphWire {
                    from_node: 1,
                    from_pin: 0,
                    to_node: 2,
                    to_pin: 0,
                },
                GraphWire {
                    from_node: 1,
                    from_pin: 1,
                    to_node: 2,
                    to_pin: 1,
                },
            ];
            let mut ng_state = NodeGraphState::new();
            match sel_mode {
                1 => ng_state.select(1),
                2 => ng_state.select(2),
                3 => {
                    ng_state.select(1);
                    ng_state.toggle(2);
                }
                _ => {}
            }
            if active_wire {
                let cursor = Vec2::new(start_x + node_w + gap * 0.52, center_y + node_h * 0.72);
                ng_state.begin_wire(1, 0, cursor);
                ng_state.drag_wire(cursor, &nodes);
            }
            let node_glyphs: Vec<Vec<GlyphQuad>> = nodes
                .iter()
                .map(|n| {
                    let (mut g, _) = ctx.canvas.layout_text(
                        &n.title,
                        Rect::new(n.pos.x + 12.0, n.pos.y, n.size.x - 24.0, NODE_HEADER),
                        12.0,
                        AlignX::Start,
                        AlignY::Center,
                    );
                    for (idx, pin) in n.inputs.iter().enumerate() {
                        let c = n.input_center(idx);
                        let (q, _) = ctx.canvas.layout_text(
                            &pin.label,
                            Rect::new(n.pos.x + 12.0, c.y - 8.0, n.size.x * 0.45, 16.0),
                            11.0,
                            AlignX::Start,
                            AlignY::Center,
                        );
                        g.extend(q);
                    }
                    for (idx, pin) in n.outputs.iter().enumerate() {
                        let c = n.output_center(idx);
                        let (q, _) = ctx.canvas.layout_text(
                            &pin.label,
                            Rect::new(
                                n.pos.x + n.size.x * 0.5,
                                c.y - 8.0,
                                n.size.x * 0.5 - 12.0,
                                16.0,
                            ),
                            11.0,
                            AlignX::End,
                            AlignY::Center,
                        );
                        g.extend(q);
                    }
                    g
                })
                .collect();
            let mut out = emit_node_graph(node, &nodes, &wires, &ng_state, &node_glyphs).output;
            if out.hit.is_none() {
                out.hit = Some(HitRegion::new(node, 0, 0, stage));
            }
            ctx.canvas.widget_output(id, node, &out);
        }

        WidgetCatalogId::CanvasToolbar => {
            let disabled = ctx.knob_on(2);
            let mut state = ctx.canvas.control_state(node, disabled, false);
            if disabled {
                state.phase = PointerPhase::Idle;
            }
            let tools = CanvasTool::ALL;
            let knob_tool = (ctx.knob(0).round().max(0.0) as usize).min(tools.len() - 1);
            let tool_idx = ctx
                .state
                .sandbox
                .selected_indices
                .get(&(id as u8))
                .copied()
                .map_or(knob_tool, |idx| idx % tools.len());
            let zoom = (ctx.knob(1) / 100.0).clamp(0.25, 4.0);

            let tb_h = (stage.size.y * 0.65).clamp(84.0, 140.0);
            let tb_vp = Rect::new(
                stage.origin.x,
                stage.origin.y + (stage.size.y - tb_h) * 0.5,
                stage.size.x,
                tb_h,
            );
            let desc = CanvasToolbarDesc::new(tb_vp);
            let mut toolbar = CanvasToolbarState::new(zoom);
            toolbar.set_tool(tools[tool_idx]);

            let zoom_pct = toolbar.zoom_label();
            let (mut glyphs, _) = ctx.canvas.layout_text(
                &zoom_pct,
                desc.zoom_rect(),
                11.5,
                AlignX::Center,
                AlignY::Center,
            );
            for &tool in &tools {
                let (q, _) = ctx.canvas.layout_text(
                    tool.shortcut(),
                    desc.tool_rect(tool),
                    12.0,
                    AlignX::Center,
                    AlignY::Center,
                );
                glyphs.extend(q);
            }
            let tb_out = emit_canvas_toolbar(node, &desc, &toolbar, &glyphs, state);
            let mut out = tb_out.output;
            for (idx, (_, mut hit)) in tb_out.tools.into_iter().enumerate() {
                hit.node = ctx.part(10 + idx as u16);
                out.sub_hits.push(hit);
            }
            if out.hit.is_none() {
                out.hit = Some(HitRegion::new(node, 0, 0, tb_out.rect));
            }
            ctx.canvas.widget_output(id, node, &out);
        }

        WidgetCatalogId::Minimap => {
            let state = ctx.canvas.control_state(node, false, selected);
            let (cam_x, cam_y) = match ctx.state.sandbox.selected_indices.get(&(id as u8)).copied()
            {
                Some(anchor_idx) => match anchor_idx % 5 {
                    1 => (560.0_f32, 60.0_f32),
                    2 => (560.0_f32, 660.0_f32),
                    3 => (60.0_f32, 660.0_f32),
                    4 => (310.0_f32, 360.0_f32),
                    _ => (60.0_f32, 60.0_f32),
                },
                None => (ctx.knob(0).clamp(0.0, 620.0), ctx.knob(1).clamp(0.0, 720.0)),
            };
            let mm_w = stage.size.x.min(340.0);
            let mm_h = stage.size.y.min(220.0);
            let mm_rect = Rect::new(
                stage.origin.x + (stage.size.x - mm_w) * 0.5,
                stage.origin.y + (stage.size.y - mm_h) * 0.5,
                mm_w,
                mm_h,
            );
            let desc = MinimapDesc::new(
                mm_rect,
                Rect::new(0.0, 0.0, 1000.0, 1000.0),
                Rect::new(cam_x, cam_y, 380.0, 280.0),
            );
            let items = [
                MinimapItem {
                    bounds: Rect::new(80.0, 90.0, 220.0, 140.0),
                    token: Token::PRIMARY,
                },
                MinimapItem {
                    bounds: Rect::new(370.0, 150.0, 260.0, 160.0),
                    token: Token::SUCCESS,
                },
                MinimapItem {
                    bounds: Rect::new(200.0, 430.0, 280.0, 180.0),
                    token: Token::WARNING,
                },
                MinimapItem {
                    bounds: Rect::new(610.0, 510.0, 250.0, 170.0),
                    token: Token::SECONDARY,
                },
                MinimapItem {
                    bounds: Rect::new(710.0, 110.0, 180.0, 150.0),
                    token: Token::ACCENT,
                },
            ];
            let mut mm_state = MinimapState::new();
            if ctx.knob_on(2) || ctx.state.sandbox.selected_indices.contains_key(&(id as u8)) {
                mm_state.begin();
            }
            let (mut out, hit) = emit_minimap(node, &desc, &items, &mm_state, state);
            if out.hit.is_none() {
                out.hit = Some(hit);
            }
            ctx.canvas.widget_output(id, node, &out);
        }

        WidgetCatalogId::Gizmo => {
            let state = ctx.canvas.control_state(node, false, selected);
            let gizmo_mode = ctx.state.sandbox.get_selected(id) % 3;
            let mode_label = match gizmo_mode {
                1 => "Rotate",
                2 => "Scale",
                _ => "Translate",
            };
            let base_rot = ctx.knob(0);
            let rot_deg = if gizmo_mode == 1 && base_rot.abs() < 1.0 {
                15.0
            } else {
                base_rot
            };
            let show_size = ctx.knob_on(1);
            let zoom = ctx.knob(2).max(0.5);
            let scale_mul = if gizmo_mode == 2 { 1.12 } else { 1.0 };
            let gizmo_bounds = if stage.size.x > 160.0 && stage.size.y > 140.0 {
                let box_w = ((stage.size.x - 140.0).clamp(110.0, 176.0) * scale_mul)
                    .min(stage.size.x - 48.0);
                let box_h = ((stage.size.y - 120.0).clamp(64.0, 108.0) * scale_mul)
                    .min(stage.size.y - 48.0);
                Rect::new(
                    stage.center().x - box_w * 0.5,
                    stage.center().y - box_h * 0.5 - 6.0,
                    box_w,
                    box_h,
                )
            } else {
                stage
            };
            let mut desc = GizmoDesc::new(gizmo_bounds, zoom).with_rotation(rot_deg.to_radians());
            if !show_size {
                desc = desc.without_size();
            }
            let bubble_text = format!(
                "{mode_label} · {:.0} x {:.0}",
                gizmo_bounds.width(),
                gizmo_bounds.height()
            );
            let bubble_r = desc.size_bubble_rect(144.0);
            let (glyphs, _) = ctx.canvas.layout_text(
                &bubble_text,
                bubble_r,
                11.5,
                AlignX::Center,
                AlignY::Center,
            );
            let gizmo_out = emit_gizmo(node, &desc, None, &[], &glyphs, state);
            let mut out = gizmo_out.output;
            for (idx, (_, mut hit)) in gizmo_out.hits.into_iter().enumerate() {
                hit.node = ctx.part(10 + idx as u16);
                out.sub_hits.push(hit);
            }
            if out.hit.is_none() {
                out.hit = Some(HitRegion::new(node, 0, 0, stage));
            }
            ctx.canvas.widget_output(id, node, &out);
        }

        WidgetCatalogId::Ruler => {
            let state = ctx.canvas.control_state(node, false, selected);
            let zoom = ctx.knob(0).max(0.25);
            let guide_x = ctx.knob(1);
            let show_h_guide = ctx.knob_on(2);
            let band = unbound_widgets::ruler::RULER_BAND;
            let inner_vp = if stage.size.x > band * 2.0 && stage.size.y > band * 2.0 {
                Rect::new(
                    stage.origin.x + band,
                    stage.origin.y + band,
                    stage.size.x - band,
                    stage.size.y - band,
                )
            } else {
                stage
            };
            let desc = RulerDesc::new(inner_vp, zoom, Vec2::ZERO);
            let mut ruler_state = RulerState::new();
            ruler_state.begin(GuideAxis::X, guide_x);
            ruler_state.end();
            if show_h_guide {
                ruler_state.begin(GuideAxis::Y, 80.0);
                ruler_state.end();
            }
            let mut out = emit_rulers(node, &desc, &ruler_state, state).output;
            for (world, major) in desc.ticks(GuideAxis::X) {
                if !major {
                    continue;
                }
                let sx = desc.screen(GuideAxis::X, world);
                if sx >= inner_vp.origin.x && sx <= inner_vp.max().x - 24.0 {
                    let lbl = desc.label(world);
                    let g = ctx.canvas.shape(
                        &lbl,
                        Vec2::new(sx + 3.0, inner_vp.origin.y - band + 3.0),
                        10.0,
                    );
                    push_glyphs(
                        &g,
                        Token::TEXT_SECONDARY,
                        desc.z + 2,
                        &mut out.primitives,
                        &mut out.payloads,
                    );
                }
            }
            for (world, major) in desc.ticks(GuideAxis::Y) {
                if !major {
                    continue;
                }
                let sy = desc.screen(GuideAxis::Y, world);
                if sy >= inner_vp.origin.y && sy <= inner_vp.max().y - 16.0 {
                    let lbl = desc.label(world);
                    let g = ctx.canvas.shape(
                        &lbl,
                        Vec2::new(inner_vp.origin.x - band + 2.0, sy + 2.0),
                        9.0,
                    );
                    push_glyphs(
                        &g,
                        Token::TEXT_SECONDARY,
                        desc.z + 2,
                        &mut out.primitives,
                        &mut out.payloads,
                    );
                }
            }
            if out.hit.is_none() {
                out.hit = Some(HitRegion::new(node, 0, 0, stage));
            }
            ctx.canvas.widget_output(id, node, &out);
        }

        WidgetCatalogId::CurveEditor => {
            let disabled = ctx.knob_on(3);
            let mut state = ctx.canvas.control_state(node, disabled, selected);
            if disabled {
                state.phase = PointerPhase::Idle;
            }
            let preset = ctx.knob(0).round().max(0.0) as usize;
            let (p1, p2) = match preset {
                1 => (Vec2::new(0.25, 0.1), Vec2::new(0.25, 1.0)),
                2 => (Vec2::new(0.0, 0.0), Vec2::new(1.0, 1.0)),
                3 => (Vec2::new(0.42, 0.0), Vec2::new(1.0, 1.0)),
                4 => (Vec2::new(0.34, 1.28), Vec2::new(0.64, 1.0)),
                _ => (Vec2::new(ctx.knob(1), 0.15), Vec2::new(0.25, ctx.knob(2))),
            };
            let ce_w = stage.size.x.min(440.0);
            let ce_h = (stage.size.y - 16.0).clamp(160.0, 248.0);
            let ce_rect = Rect::new(
                stage.origin.x + (stage.size.x - ce_w) * 0.5,
                stage.origin.y + (stage.size.y - ce_h) * 0.5,
                ce_w,
                ce_h,
            );
            let mut desc = CurveEditorDesc::new(ce_rect);
            desc.padding = 26.0;
            let curve = CurveEditorState::with_points(p1, p2);
            let mut out = emit_curve_editor(node, &desc, &curve, state);
            let css = curve.css();
            let g = ctx.canvas.shape(
                &css,
                Vec2::new(ce_rect.origin.x + 12.0, ce_rect.origin.y + 6.0),
                11.0,
            );
            push_glyphs(
                &g,
                Token::TEXT_SECONDARY,
                desc.z + 3,
                &mut out.primitives,
                &mut out.payloads,
            );
            ctx.canvas.widget_output(id, node, &out);
        }

        WidgetCatalogId::GradientEditor => {
            let disabled = ctx.knob_on(2);
            let mut state = ctx.canvas.control_state(node, disabled, selected);
            if disabled {
                state.phase = PointerPhase::Idle;
            }
            let stop_count = (ctx.knob(0).round() as usize).clamp(2, 4);
            let mid_offset = ctx.knob(1).clamp(0.15, 0.85);

            let mut grad = GradientEditorState::new();
            if stop_count >= 3 {
                grad.add_stop(GradientStop {
                    offset: mid_offset,
                    color: Color::from_srgb8(56, 189, 248, 255),
                });
            }
            if stop_count >= 4 {
                grad.add_stop(GradientStop {
                    offset: (mid_offset + 0.25).min(0.95),
                    color: Color::from_srgb8(168, 85, 247, 255),
                });
            }
            let grad_w = stage.size.x.min(480.0);
            let grad_h = stage.size.y.clamp(84.0, 112.0);
            let grad_rect = Rect::new(
                stage.origin.x + (stage.size.x - grad_w) * 0.5,
                stage.origin.y + (stage.size.y - grad_h) * 0.5 - 10.0,
                grad_w,
                grad_h,
            );
            let mut out = emit_gradient_editor(node, grad_rect, &grad, state, 100);
            let offsets: Vec<String> = grad
                .stops()
                .iter()
                .map(|s| format!("{:.0}%", s.offset * 100.0))
                .collect();
            let summary = format!(
                "OKLCH Gradient · {} stops ({})",
                grad.stops().len(),
                offsets.join(", ")
            );
            let g = ctx.canvas.shape(
                &summary,
                Vec2::new(grad_rect.origin.x + 8.0, grad_rect.max().y + 10.0),
                11.5,
            );
            push_glyphs(
                &g,
                Token::TEXT_SECONDARY,
                104,
                &mut out.primitives,
                &mut out.payloads,
            );
            ctx.canvas.widget_output(id, node, &out);
        }

        WidgetCatalogId::TimelineTrack => {
            let disabled = ctx.knob_on(2);
            let mut state = ctx.canvas.control_state(node, disabled, selected);
            if disabled {
                state.phase = PointerPhase::Idle;
            }
            let playhead = ctx.knob(0).clamp(0.0, 4.0);
            let kf_count = (ctx.knob(1).round() as usize).clamp(1, 6);
            let sample_kfs = [
                Keyframe {
                    track: 0,
                    time: 0.6,
                },
                Keyframe {
                    track: 1,
                    time: 1.4,
                },
                Keyframe {
                    track: 2,
                    time: 2.2,
                },
                Keyframe {
                    track: 0,
                    time: 2.8,
                },
                Keyframe {
                    track: 1,
                    time: 3.3,
                },
                Keyframe {
                    track: 2,
                    time: 3.7,
                },
            ];
            let keyframes = sample_kfs[..kf_count].to_vec();
            let tt_h = (stage.size.y - 32.0).clamp(132.0, 210.0);
            let tt_rect = Rect::new(
                stage.origin.x,
                stage.origin.y + (stage.size.y - tt_h - 22.0).max(0.0) * 0.5,
                stage.size.x,
                tt_h,
            );
            let desc = TimelineTrackDesc::new(tt_rect, playhead, 4.0, keyframes);
            let pad = 6.0;
            let lane_h = ((tt_rect.height() - pad * 4.0) / 3.0).max(14.0);
            let mut glyphs = Vec::new();
            for (i, name) in ["Transform", "Opacity", "Camera"].iter().enumerate() {
                let lane_rect = Rect::new(
                    tt_rect.origin.x + 12.0,
                    tt_rect.origin.y + pad + i as f32 * (lane_h + pad),
                    120.0,
                    lane_h,
                );
                let (q, _) =
                    ctx.canvas
                        .layout_text(name, lane_rect, 11.5, AlignX::Start, AlignY::Center);
                glyphs.extend(q);
            }
            let mut out = emit_timeline_track(node, &desc, state, &glyphs);
            let status = format!("Playhead: {playhead:.1}s / 4.0s · {kf_count} keyframes");
            let status_g = ctx.canvas.shape(
                &status,
                Vec2::new(tt_rect.origin.x + 6.0, tt_rect.max().y + 8.0),
                11.0,
            );
            push_glyphs(
                &status_g,
                Token::TEXT_SECONDARY,
                desc.z + 5,
                &mut out.primitives,
                &mut out.payloads,
            );
            ctx.canvas.widget_output(id, node, &out);
        }

        WidgetCatalogId::CodeBlock => {
            let state = ctx.canvas.control_state(node, false, selected);
            let lang_idx = ctx.knob(0).round().max(0.0) as usize;
            let show_numbers = ctx.knob_on(1);
            let copyable = ctx.knob_on(2);
            let hl_line = ctx.knob(3).round().max(0.0) as usize;

            let (lang, code) = match lang_idx {
                1 => (
                    "hlsl",
                    "cbuffer FrameData : register(b0) {\n    float4x4 viewProj;\n};\nfloat4 main(float2 uv : TEXCOORD0) : SV_Target {\n    return float4(uv, 0.5, 1.0);\n}",
                ),
                2 => (
                    "glsl",
                    "layout(location = 0) in vec2 vUv;\nlayout(location = 0) out vec4 fragColor;\nvoid main() {\n    float glow = clamp(vUv.x + vUv.y, 0.0, 1.0);\n    fragColor = vec4(vUv, glow, 1.0);\n}",
                ),
                _ => (
                    "rust",
                    "pub fn render_frame(pass: &mut RenderPass) {\n    let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);\n    pass.set_viewport(viewport);\n    pass.draw_indexed(0..6, 0, 0..1);\n    // Submit command buffer\n}",
                ),
            };

            let cb_rect = Rect::new(
                stage.origin.x,
                stage.origin.y,
                stage.size.x,
                stage.size.y.clamp(140.0, 236.0),
            );
            let mut desc = CodeBlockDesc::new(cb_rect, code, lang);
            desc.show_numbers = show_numbers;
            desc.copyable = copyable;
            if hl_line > 0 {
                desc.highlight_lines = vec![hl_line];
            }
            let mut cb_state = CodeBlockState::new();
            let syntax_lang = desc.syntax_language();
            cb_state.set_language(syntax_lang);
            let lines: Vec<&str> = code.lines().collect();
            let visible = desc.visible_line_range(cb_state.scroll_y);
            let base_style = unbound_text::TextStyle::monospace(12.5);
            let mut colored_glyphs: Vec<unbound_widgets::rich_text_line::ColoredGlyphQuad> =
                Vec::new();
            let mut decorations: Vec<unbound_widgets::rich_text_line::SpanDecoration> = Vec::new();
            let mut syntax_spans = Vec::new();
            {
                let mut text_ctx = ctx.canvas.text_ctx(1);
                for i in visible {
                    let Some(&line) = lines.get(i) else {
                        continue;
                    };
                    let line_r = desc.line_rect(i);
                    if line_r.origin.y >= cb_rect.max().y {
                        break;
                    }
                    if desc.show_numbers {
                        let num_r = Rect::new(
                            desc.gutter_rect().origin.x + 4.0,
                            line_r.origin.y,
                            (desc.gutter_rect().width() - 12.0).max(12.0),
                            CODE_LINE_HEIGHT,
                        );
                        for quad in text_ctx.shape_line(
                            &format!("{}", i + 1),
                            num_r,
                            11.5,
                            400,
                            unbound_widgets::ergonomics::AlignX::Right,
                            unbound_widgets::ergonomics::AlignY::Middle,
                        ) {
                            colored_glyphs.push(
                                unbound_widgets::rich_text_line::ColoredGlyphQuad {
                                    quad,
                                    color: unbound_text::SpanColor::Token(Token::TEXT_SECONDARY),
                                    opacity: 1.0,
                                },
                            );
                        }
                    }
                    cb_state.highlight_visible_line(&lines, i, &mut syntax_spans);
                    let text_spans =
                        unbound_text::syntax::spans_to_text_spans(&syntax_spans, &base_style);
                    let code_r = Rect::new(
                        desc.code_rect().origin.x + 12.0,
                        line_r.origin.y,
                        (desc.code_rect().width() - 20.0).max(16.0),
                        CODE_LINE_HEIGHT,
                    );
                    let rich_desc = unbound_widgets::rich_text_line::RichTextLineDesc::new(
                        code_r, line, text_spans,
                    )
                    .with_base_style(base_style.clone())
                    .with_default_color(Token::CODE_TEXT)
                    .with_monospace(true)
                    .with_align(
                        unbound_widgets::ergonomics::AlignX::Left,
                        unbound_widgets::ergonomics::AlignY::Middle,
                    );
                    let (line_glyphs, line_decs) = text_ctx.shape_rich_line(&rich_desc);
                    colored_glyphs.extend(line_glyphs);
                    decorations.extend(line_decs);
                }
            }
            let out = emit_code_block_colored(
                node,
                &desc,
                &cb_state,
                &colored_glyphs,
                &decorations,
                state,
            );
            ctx.canvas.widget_output(id, node, &out);
        }

        WidgetCatalogId::CodeEditor => {
            let disabled = ctx.knob_on(3);
            let show_sel = ctx.knob_on(1);
            let read_only = ctx.knob_on(2);
            let text_focused = !disabled && ctx.state.sandbox.is_text_focused(id);
            let mut state = ctx.canvas.control_state(node, disabled, false);
            if disabled {
                state.phase = PointerPhase::Idle;
            }
            state.focused = !disabled && (state.focused || text_focused);

            let default_src = ComponentSandboxState::default_text_for(id);
            let source = ctx.state.sandbox.get_text(id, default_src);
            let line_count = source.split('\n').count().max(1);

            let mut ed_state = CodeEditorState::new(source);
            ed_state.set_read_only(read_only);
            if text_focused {
                let byte_pos = ctx
                    .state
                    .sandbox
                    .text_edit(id)
                    .map_or(source.len(), |e| e.cursor());
                let (line_idx, prefix) = cursor_line_and_prefix(source, byte_pos);
                ed_state.cursor_line = line_idx.min(line_count - 1);
                let prefix_w = ctx.canvas.labels.metrics(prefix, 12.5).width;
                ed_state.cursor_col = (prefix_w / 8.0).round() as usize;
            } else {
                let cursor_line = (ctx.knob(0).round().max(0.0) as usize).min(line_count - 1);
                ed_state.cursor_line = cursor_line;
                ed_state.cursor_col = 4;
                if show_sel {
                    ed_state.selection = Some(((cursor_line, 4), (cursor_line, 18)));
                }
            }

            let ce_rect = Rect::new(
                stage.origin.x,
                stage.origin.y,
                stage.size.x,
                stage.size.y.clamp(160.0, 320.0),
            );
            let max_lines = ((ce_rect.height() - 12.0) / CODE_LINE_HEIGHT)
                .floor()
                .max(1.0) as usize;
            let first_visible = if ed_state.cursor_line >= max_lines {
                ed_state.cursor_line + 1 - max_lines
            } else {
                0
            };

            let mut desc = ed_state.to_desc(ce_rect);
            desc.scroll.y = first_visible as f32 * CODE_LINE_HEIGHT;

            let gutter_w = 34.0_f32.min(ce_rect.width() * 0.25);
            let mut glyphs = Vec::new();
            for (idx, line) in desc
                .lines
                .iter()
                .enumerate()
                .skip(first_visible)
                .take(max_lines)
            {
                let vis_idx = idx - first_visible;
                let row_y = ce_rect.origin.y + 6.0 + vis_idx as f32 * CODE_LINE_HEIGHT;
                let (num_q, _) = ctx.canvas.layout_text(
                    &format!("{}", idx + 1),
                    Rect::new(
                        ce_rect.origin.x + 2.0,
                        row_y,
                        (gutter_w - 6.0).max(12.0),
                        CODE_LINE_HEIGHT,
                    ),
                    11.5,
                    AlignX::End,
                    AlignY::Center,
                );
                glyphs.extend(num_q);
                glyphs.extend(ctx.canvas.shape(
                    line,
                    Vec2::new(
                        ce_rect.origin.x + gutter_w + 10.0,
                        row_y + (CODE_LINE_HEIGHT - 12.5) * 0.5,
                    ),
                    12.5,
                ));
            }
            let out = emit_code_editor(node, &desc, state, &glyphs);
            ctx.canvas.widget_output(id, node, &out);
        }

        WidgetCatalogId::TerminalView => {
            let disabled = ctx.knob_on(3);
            let text_focused = !disabled && ctx.state.sandbox.is_text_focused(id);
            let mut state = ctx.canvas.control_state(node, disabled, false);
            if disabled {
                state.phase = PointerPhase::Idle;
            }
            state.focused = !disabled && (state.focused || text_focused);

            let follow_tail = ctx.knob_on(1);
            let radius = ctx.knob(2);
            let default_cmd = ComponentSandboxState::default_text_for(id);
            let input_text = ctx.state.sandbox.get_text(id, default_cmd);

            let mut buffer = ConsoleBuffer::new();
            buffer.push_line(
                LogStream::System,
                LogLevel::Info,
                "\x1b[1;36m$\x1b[0m cargo nextest run --workspace \x1b[2m(ANSI 16 / 256 / TrueColor)\x1b[0m",
            );
            buffer.push_line(
                LogStream::Stdout,
                LogLevel::Info,
                "\x1b[1;32mPASS\x1b[0m \x1b[2m[0.14s]\x1b[0m unbound-widgets::\x1b[4mterminal_view\x1b[0m",
            );
            buffer.push_line(
                LogStream::Stdout,
                LogLevel::Info,
                "\x1b[38;5;208m256-color\x1b[0m \x1b[38;5;81mxterm\x1b[0m \x1b[38;2;96;205;255mTrueColor\x1b[0m \x1b[38;2;255;140;105mRGB(255,140,105)\x1b[0m",
            );
            buffer.push_chunk(
                LogStream::Stdout,
                LogLevel::Info,
                "\x1b[36mCompiling\x1b[0m [###   ]  50%\r\x1b[1;32mCompiled \x1b[0m [######] 100% (\x1b[2m0.42s\x1b[0m)\n",
            );
            buffer.push_line(
                LogStream::Stderr,
                LogLevel::Warn,
                "\x1b[33mWARN\x1b[0m: isolated stderr line untouched by stdout CR overwrite",
            );
            buffer.push_line(
                LogStream::Stdout,
                LogLevel::Info,
                "\x1b[1;32mSummary\x1b[0m: 142 passed, 0 failed",
            );
            let prompt_base = buffer.len();
            for (i, cmd_line) in input_text.split('\n').enumerate() {
                if i == 0 {
                    buffer.push_line(
                        LogStream::Stdout,
                        LogLevel::Info,
                        &format!("\x1b[1;36m$\x1b[0m {cmd_line}"),
                    );
                } else {
                    buffer.push_line(
                        LogStream::Stdout,
                        LogLevel::Info,
                        &format!("\x1b[2m>\x1b[0m {cmd_line}"),
                    );
                }
            }

            let total_rows = buffer.len();
            let (cursor_line, caret_prefix) = if text_focused {
                let byte_pos = ctx
                    .state
                    .sandbox
                    .text_edit(id)
                    .map_or(input_text.len(), |e| e.cursor());
                let (rel_line, prefix) = cursor_line_and_prefix(input_text, byte_pos);
                let prompt_mark = if rel_line == 0 { "$ " } else { "> " };
                (
                    (prompt_base + rel_line).min(total_rows.saturating_sub(1)),
                    Some(format!("{prompt_mark}{prefix}")),
                )
            } else {
                (
                    (ctx.knob(0).round().max(0.0) as usize).min(total_rows.saturating_sub(1)),
                    None,
                )
            };

            let tv_rect = Rect::new(
                stage.origin.x,
                stage.origin.y,
                stage.size.x,
                stage.size.y.clamp(160.0, 320.0),
            );
            let max_lines = ((tv_rect.height() - 16.0) / TERMINAL_LINE_HEIGHT)
                .floor()
                .max(1.0) as usize;
            let first_visible = if cursor_line >= max_lines {
                cursor_line + 1 - max_lines
            } else if follow_tail && total_rows > max_lines {
                total_rows - max_lines
            } else {
                0
            };

            let mut desc = TerminalViewDesc::new(tv_rect)
                .with_buffer(Arc::new(buffer))
                .with_follow_tail(follow_tail);
            desc.radius = radius;

            let tv_state_snapshot = {
                let mut tv_state = ctx.state.sandbox.terminal_view_state.borrow_mut();
                tv_state.cursor_line = cursor_line;
                tv_state.follow_tail_active = follow_tail;
                tv_state.scroll_y = f64::from(first_visible as f32 * TERMINAL_LINE_HEIGHT);
                tv_state.refresh_cache(&desc);
                tv_state.clone()
            };

            let mut out = {
                let mut text_ctx = ctx.canvas.text_ctx(1);
                desc.emit_laid_out(node, tv_rect, state, &tv_state_snapshot, &mut text_ctx)
            };
            if let Some(prefix) = caret_prefix {
                let gutter_w = desc.effective_gutter_width(tv_rect);
                let vis_line = cursor_line.saturating_sub(first_visible);
                let caret_y =
                    (tv_rect.origin.y + 8.0 + vis_line as f32 * TERMINAL_LINE_HEIGHT + 2.0)
                        .min(tv_rect.max().y - 18.0);
                let caret_x = (tv_rect.origin.x
                    + gutter_w
                    + 8.0
                    + ctx.canvas.labels.metrics(&prefix, 12.5).width)
                    .clamp(tv_rect.origin.x + gutter_w + 8.0, tv_rect.max().x - 8.0);
                out.primitives.push(push_surface(
                    Rect::new(caret_x, caret_y, 2.0, 15.0),
                    1.0,
                    Token::PRIMARY,
                    704,
                ));
            }
            ctx.canvas.widget_output(id, node, &out);
        }

        WidgetCatalogId::HexView => {
            let state_c = ctx.canvas.control_state(node, false, selected);
            let bytes = [
                0x44u8, 0x58, 0x42, 0x43, 0x01, 0x02, 0x03, 0x04, 0x41, 0x42, 0x43, 0x44, 0x00,
                0x10, 0x20, 0x30,
            ];
            let desc = unbound_widgets::hex_view::HexViewDesc::from_bytes(stage, &bytes[..])
                .with_field_spans(vec![unbound_widgets::hex_view::HexFieldSpan::new(
                    0,
                    4,
                    "Magic",
                    Token::PRIMARY,
                )]);
            let out = unbound_widgets::hex_view::emit_hex_view(node, &desc, state_c, &[]);
            ctx.canvas.widget_output(id, node, &out);
        }

        WidgetCatalogId::OrientationGizmo3D => {
            let corner_idx = ctx.knob(GIZMO3D_KNOB_CORNER).round().max(0.0) as usize;
            let corner = match corner_idx {
                1 => GizmoCorner::TopLeft,
                2 => GizmoCorner::BottomRight,
                3 => GizmoCorner::BottomLeft,
                _ => GizmoCorner::TopRight,
            };
            let size = ctx.knob(GIZMO3D_KNOB_SIZE).clamp(64.0, 128.0);
            let interactive = ctx.knob_on(GIZMO3D_KNOB_INTERACTIVE);

            let stage_area = Rect::new(
                stage.origin.x + 8.0,
                stage.origin.y + 8.0,
                (stage.size.x - 16.0).max(160.0),
                (stage.size.y - 40.0).max(140.0),
            );
            let camera = ctx.state.viewport_3d.gizmo_demo_camera;
            let state_c = ctx.canvas.control_state(node, !interactive, selected);
            let desc = OrientationGizmo3DDesc::new(camera)
                .with_corner(corner)
                .with_size(size)
                .with_margin(16.0)
                .with_hovered_axis(ctx.state.viewport_3d.gizmo_demo_hovered_axis)
                .with_interactive(interactive);
            let gizmo_rect = desc.gizmo_rect(stage_area);
            ctx.state.viewport_3d.gizmo_demo_rect.set(Some(gizmo_rect));

            let mut out = emit_orientation_gizmo_3d(node, stage_area, &desc, state_c);
            // 绘制舞台参考底板与实时 Yaw / Pitch 读数，指示拖拽旋转与点击轴端吸附。
            out.primitives.insert(
                0,
                push_surface(
                    stage_area,
                    8.0,
                    Token::SURFACE_SUNKEN,
                    desc.z.saturating_sub(2),
                ),
            );
            let yaw_deg = camera.orbit_yaw.to_degrees().rem_euclid(360.0);
            let pitch_deg = camera.orbit_pitch.to_degrees();
            let readout = format!(
                "Yaw {yaw_deg:.1} deg | Pitch {pitch_deg:.1} deg | Drag to orbit | Click axis to snap"
            );
            let footer_rect = Rect::new(
                stage.origin.x + 12.0,
                stage_area.max().y + 6.0,
                (stage.size.x - 24.0).max(120.0),
                24.0,
            );
            let (glyphs, _) =
                ctx.canvas
                    .layout_text(&readout, footer_rect, 11.5, AlignX::Center, AlignY::Center);
            push_glyphs(
                &glyphs,
                Token::TEXT_SECONDARY,
                desc.z.saturating_add(4),
                &mut out.primitives,
                &mut out.payloads,
            );
            ctx.canvas.widget_output(id, node, &out);
        }

        WidgetCatalogId::PixelInspector => {
            let state_c = ctx.canvas.control_state(node, false, selected);
            let desc = unbound_widgets::pixel_inspector::PixelInspectorDesc::new(stage);
            let out = unbound_widgets::pixel_inspector::emit_pixel_inspector(node, &desc, state_c);
            ctx.canvas.widget_output(id, node, &out);
        }

        WidgetCatalogId::Viewport2D => {
            let state_c = ctx.canvas.control_state(node, false, selected);
            let desc = unbound_widgets::viewport_2d::Viewport2DDesc::new(stage);
            let (mut out, hit) =
                unbound_widgets::viewport_2d::emit_viewport_2d(node, &desc, false, state_c);
            if out.hit.is_none() {
                out.hit = Some(hit);
            }
            ctx.canvas.widget_output(id, node, &out);
        }

        WidgetCatalogId::Viewport3D => {
            let knobs = ctx.state.viewport_3d_knobs();
            let mut state = ctx.canvas.control_state(node, knobs.disabled, selected);
            if knobs.disabled {
                state.phase = PointerPhase::Idle;
            }

            let gap = 10.0;
            let cam_w = 216.0;
            let light_w = 204.0;
            let inspectors_w = cam_w + gap + light_w;
            let stage_h = (stage.size.y - 8.0).clamp(240.0, 420.0);
            let top_y = stage.origin.y + (stage.size.y - stage_h) * 0.5;
            let wide_layout = stage.size.x >= 700.0;

            let (vp_rect, cam_rect, light_rect) = if wide_layout {
                let vp_w = (stage.size.x - inspectors_w - gap).max(260.0);
                let vp_rect = Rect::new(stage.origin.x, top_y, vp_w, stage_h);
                let cam_x = vp_rect.max().x + gap;
                let cam_h = Viewport3DCameraInspectorDesc::preferred_height().min(stage_h);
                let cam_rect = Rect::new(cam_x, top_y, cam_w, cam_h);
                let light_x = cam_rect.max().x + gap;
                let light_rect = Rect::new(light_x, top_y, light_w, stage_h);
                (vp_rect, cam_rect, light_rect)
            } else {
                let vp_w = stage.size.x.clamp(240.0, 560.0);
                let vp_h = (stage_h * 0.56).max(200.0);
                let vp_rect = Rect::new(
                    stage.origin.x + (stage.size.x - vp_w) * 0.5,
                    top_y,
                    vp_w,
                    vp_h,
                );
                let row_y = vp_rect.max().y + gap;
                let row_h = (stage_h - vp_h - gap).max(120.0);
                let half_w = ((stage.size.x - gap) * 0.5).max(150.0);
                let cam_rect = Rect::new(stage.origin.x, row_y, half_w, row_h);
                let light_rect = Rect::new(cam_rect.max().x + gap, row_y, half_w, row_h);
                (vp_rect, cam_rect, light_rect)
            };

            ctx.state.viewport_3d.last_viewport_rect.set(Some(vp_rect));
            ctx.state
                .viewport_3d
                .camera_inspector_rect
                .set(Some(cam_rect));
            ctx.state.viewport_3d.light_pad_rect.set(Some(light_rect));

            // Emit a background placeholder via `emit_viewport_3d` so `Canvas::emitted_widgets`
            // keeps 100% catalog coverage; the live 3D surface + built-in HUDs are mounted by
            // `runtime_app.rs` via `ViewBuilder::viewport_3d_with_layout` at `VIEWPORT_3D_DEFAULT_Z + 1`.
            let placeholder_tok = if knobs.transparent_bg {
                Token::NONE
            } else {
                Token::SURFACE_SUNKEN
            };
            let desc = Viewport3DDesc::new(ctx.state.viewport_3d.state.viewport_id)
                .with_size(vp_rect.size)
                .with_opacity(knobs.opacity)
                .with_render_scale(ctx.state.viewport_3d.state.active_render_scale)
                .with_border(knobs.border_width, Token::OUTLINE)
                .with_placeholder_color(placeholder_tok)
                .with_interactive(false)
                .with_z(VIEWPORT_3D_DEFAULT_Z)
                .with_alt("Interactive 3D mesh viewport");
            let out = emit_viewport_3d(node, vp_rect, &desc, state);
            ctx.canvas.widget_output(id, node, &out);

            // Side inspector 1: standalone `Viewport3DCameraInspector`.
            let cam_base = ctx.part(VP3D_CAM_INSPECTOR_BASE);
            let cam_state = ctx.canvas.control_state(cam_base, knobs.disabled, false);
            let cam_desc = Viewport3DCameraInspectorDesc::new(ctx.state.viewport_3d.state.camera)
                .with_labels(super::viewport_3d_camera_inspector_labels(ctx.state.locale))
                .with_hovered_part(ctx.state.viewport_3d.camera_inspector_hovered)
                .with_active_part(ctx.state.viewport_3d.camera_inspector_active)
                .with_interactive(knobs.interactive && !knobs.disabled)
                .with_width(cam_rect.size.x)
                .with_z(ORIENTATION_GIZMO_DEFAULT_Z);
            let cam_out = emit_viewport_3d_camera_inspector_with_shaper(
                cam_base,
                cam_rect,
                &cam_desc,
                cam_state,
                |text, origin, font_size| ctx.canvas.shape(text, origin, font_size),
            );
            ctx.canvas.control_output(cam_base, &cam_out);

            // Side inspector 2: standalone `LightDirectionPad3D` + GGX & surface texture controls.
            let light_base = ctx.part(VP3D_LIGHT_PAD_BASE);
            let light_state = ctx.canvas.control_state(light_base, knobs.disabled, false);
            let mut light_desc =
                LightDirectionPad3DDesc::from_params(&ctx.state.viewport_3d.state.params)
                    .with_labels(super::viewport_3d_light_pad_labels(ctx.state.locale))
                    .with_hovered_part(ctx.state.viewport_3d.light_pad_hovered)
                    .with_active_part(ctx.state.viewport_3d.light_pad_active)
                    .with_interactive(knobs.interactive && !knobs.disabled)
                    .with_pad_size(104.0)
                    .with_z(ORIENTATION_GIZMO_DEFAULT_Z);
            if let Some(slot) = ctx.state.viewport_3d.albedo_slot {
                light_desc = light_desc.with_albedo_slot(slot);
            }
            if let Some(slot) = ctx.state.viewport_3d.matcap_slot {
                light_desc = light_desc.with_matcap_slot(slot);
            }
            let light_out = emit_light_direction_pad_3d_with_shaper(
                light_base,
                light_rect,
                &light_desc,
                light_state,
                |text, origin, font_size| ctx.canvas.shape(text, origin, font_size),
            );
            ctx.canvas.control_output(light_base, &light_out);
        }

        WidgetCatalogId::SwapChainPanel => {
            let disabled = ctx.knob_on(1);
            let mut state = ctx.canvas.control_state(node, disabled, selected);
            if disabled {
                state.phase = PointerPhase::Idle;
            }
            let backend_idx = ctx.knob(0).round().max(0.0) as usize;
            let backend_label = match backend_idx {
                1 => "DX12 SwapChain",
                2 => "Metal SwapChain",
                _ => "Vulkan 1.3 SwapChain",
            };
            let panel_w = stage.size.x.min(500.0);
            let panel_h = stage.size.y.clamp(130.0, 196.0);
            let panel_rect = Rect::new(
                stage.origin.x + (stage.size.x - panel_w) * 0.5,
                stage.origin.y + (stage.size.y - panel_h) * 0.5,
                panel_w,
                panel_h,
            );
            let desc = SwapChainPanelDesc::new(panel_rect, backend_label);
            let out = emit_swap_chain_panel_with_shaper(node, &desc, state, |txt, org, sz| {
                ctx.canvas.shape(txt, org, sz)
            });
            ctx.canvas.widget_output(id, node, &out);
        }

        WidgetCatalogId::InkCanvas => {
            let disabled = ctx.knob_on(1);
            let mut state = ctx.canvas.control_state(node, disabled, selected);
            if disabled {
                state.phase = PointerPhase::Idle;
            }
            let tool_idx = ctx
                .state
                .sandbox
                .selected_indices
                .get(&(id as u8))
                .copied()
                .map_or_else(|| (ctx.knob(0).round().max(0.0) as usize).min(2), |i| i % 3);
            let strokes = ctx.state.sandbox.get_clicks(id);
            let tool_name = match tool_idx {
                1 => "Highlighter",
                2 => "Eraser",
                _ => "Ink Pen",
            };
            let label = if strokes > 0 {
                format!("{tool_name} · {strokes} strokes")
            } else {
                tool_name.to_owned()
            };
            let ink_w = stage.size.x.min(520.0);
            let ink_h = stage.size.y.clamp(160.0, 248.0);
            let ink_rect = Rect::new(
                stage.origin.x + (stage.size.x - ink_w) * 0.5,
                stage.origin.y + (stage.size.y - ink_h) * 0.5,
                ink_w,
                ink_h,
            );
            let desc = InkCanvasDesc::new(ink_rect, label).with_active_tool(tool_idx);
            let mut out = emit_ink_canvas_with_shaper(node, &desc, state, |txt, org, sz| {
                ctx.canvas.shape(txt, org, sz)
            });
            if out.hit.is_none() {
                out.hit = Some(HitRegion::new(node, 0, 0, ink_rect));
            }
            ctx.canvas.widget_output(id, node, &out);
        }

        WidgetCatalogId::InkPresenter => {
            let disabled = ctx.knob_on(1);
            let mut state = ctx.canvas.control_state(node, disabled, selected);
            if disabled {
                state.phase = PointerPhase::Idle;
            }
            let stroke_w = ctx.knob(0).clamp(1.0, 8.0);
            let ink_w = stage.size.x.min(520.0);
            let ink_h = stage.size.y.clamp(160.0, 248.0);
            let ink_rect = Rect::new(
                stage.origin.x + (stage.size.x - ink_w) * 0.5,
                stage.origin.y + (stage.size.y - ink_h) * 0.5,
                ink_w,
                ink_h,
            );
            let desc = InkPresenterDesc::new(ink_rect).with_stroke_width(stroke_w);
            let out = emit_ink_presenter(node, &desc, state);
            ctx.canvas.widget_output(id, node, &out);
        }

        WidgetCatalogId::MetadataControl => {
            let disabled = ctx.knob_on(1);
            let mut state = ctx.canvas.control_state(node, disabled, selected);
            if disabled {
                state.phase = PointerPhase::Idle;
            }
            let sep_idx = ctx.knob(0).round().max(0.0) as usize;
            let sep = match sep_idx {
                1 => " | ",
                2 => " / ",
                _ => " • ",
            };
            let meta_w = stage.size.x.min(400.0);
            let meta_h = 36.0_f32.min(stage.size.y);
            let meta_rect = Rect::new(
                stage.origin.x + (stage.size.x - meta_w) * 0.5,
                stage.origin.y + (stage.size.y - meta_h) * 0.5,
                meta_w,
                meta_h,
            );
            let desc = MetadataControlDesc::default_parity(meta_rect).with_separator(sep);
            let out = emit_metadata_control_with_shaper(node, &desc, state, |txt, org, sz| {
                ctx.canvas.shape(txt, org, sz)
            });
            ctx.canvas.widget_output(id, node, &out);
        }

        WidgetCatalogId::PipelineVisual => {
            let disabled = ctx.knob_on(1);
            let mut state = ctx.canvas.control_state(node, disabled, selected);
            if disabled {
                state.phase = PointerPhase::Idle;
            }
            let count = (ctx.knob(0).round() as usize).clamp(2, 5);
            let names = ["Source", "Blur", "Blend", "ToneMap", "Present"];
            let stages: Vec<PipelineStage> = names[..count]
                .iter()
                .map(|&n| PipelineStage::new(n))
                .collect();
            let pipe_w = stage.size.x.min(560.0);
            let pipe_h = 72.0_f32.min(stage.size.y);
            let pipe_rect = Rect::new(
                stage.origin.x + (stage.size.x - pipe_w) * 0.5,
                stage.origin.y + (stage.size.y - pipe_h) * 0.5,
                pipe_w,
                pipe_h,
            );
            let desc = PipelineVisualDesc::new(pipe_rect, stages);
            let out = emit_pipeline_visual_with_shaper(node, &desc, state, |txt, org, sz| {
                ctx.canvas.shape(txt, org, sz)
            });
            ctx.canvas.widget_output(id, node, &out);
        }

        WidgetCatalogId::Magnifier => {
            let disabled = ctx.knob_on(2);
            let mut state = ctx.canvas.control_state(node, disabled, selected);
            if disabled {
                state.phase = PointerPhase::Idle;
            }
            let zoom = ctx.knob(0).clamp(1.0, 16.0);
            let cells = (ctx.knob(1).round() as usize).clamp(3, 9);
            let side = stage.size.x.min(stage.size.y).clamp(140.0, 236.0);
            let mag_rect = Rect::new(
                stage.origin.x + (stage.size.x - side) * 0.5,
                stage.origin.y + (stage.size.y - side) * 0.5,
                side,
                side,
            );
            let desc = MagnifierDesc::new(mag_rect)
                .with_zoom_factor(zoom)
                .with_grid_cells(cells)
                .with_label(format!("{zoom:.1}x"));
            let out = emit_magnifier_with_shaper(node, &desc, state, |txt, org, sz| {
                ctx.canvas.shape(txt, org, sz)
            });
            ctx.canvas.widget_output(id, node, &out);
        }

        _ => return false,
    }

    true
}
