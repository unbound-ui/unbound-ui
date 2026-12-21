//! 动效、无障碍、遥测与设置。
//! lang-allow: pinyin/Shuangpin demo page; Chinese queries and IME labels are the subject

use crate::demo_i18n::DemoLocaleExt as _;
use accesskit::Role;
use unbound_app::{CollapsibleSplitConfig, compute_collapsible_split_geometry};
use unbound_icons::FluentIcon;
use unbound_input::{HitLayer, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;
use unbound_widgets::WidgetCatalogId;
use unbound_widgets::chart::{ChartDesc, ChartSeries, ChartState, emit_chart};
use unbound_widgets::curve_editor::{CurveEditorDesc, emit_curve_editor};
use unbound_widgets::split_pane::{
    SplitPaneDesc, SplitPaneState, SplitPaneTokens, emit_split_pane_with_gutter,
};
use unbound_widgets::tree_view::{
    TreeRowIcon, TreeViewDensity, TreeViewDesc, TreeViewRow, TreeViewTokens, emit_tree_background,
    emit_tree_row_with_options,
};

use super::{DemoCtx, DemoKind, ExampleDef, KnobSpec, PageInfo};
use crate::canvas::{AlignX, AlignY};
use crate::state::{FRAME_HISTORY_CAP, FrameSample};
use crate::widgets::{self, ButtonVariant, Icon};

pub const SPRINGS_INFO: PageInfo = PageInfo {
    title: "Animation & springs",
    short: "Springs",
    description: "Physical springs with stiffness, damping and mass, plus cubic-bezier easing for one-shot transitions. Tune them live.",
    crates: &["unbound-anim"],
    keywords: "animation spring physics easing cubic bezier motion",
};

pub const A11Y_INFO: PageInfo = PageInfo {
    title: "Accessibility tree",
    short: "Accessibility",
    description: "Every control publishes a role, name, state and focus order. The panel renders the exact tree exported to the platform adapter.",
    crates: &["unbound-a11y"],
    keywords: "accessibility a11y focus ring tree roles keyboard screen reader",
};

pub const TELEMETRY_INFO: PageInfo = PageInfo {
    title: "GPU & KPI inspector",
    short: "Telemetry",
    description: "Frame timing, primitive counts, draw calls, uploads and pool watermarks. The same meters feed the HUD in the title bar.",
    crates: &["unbound-kpi", "unbound-gpu/src/timing.rs"],
    keywords: "telemetry kpi gpu frame time draw calls uploads tlsf memory hud",
};

pub const SPRING_EXAMPLES: &[ExampleDef] = &[
    ExampleDef::new(
        "Spring lab",
        "Toggle the target and watch the chip settle. Stiffness and damping are uniforms on the animator, not hard-coded durations.",
        &["unbound-anim"],
        r#"let mut spring = Spring::new(SpringPreset::Snappy, 0.0);
spring.stiffness = 260.0;
spring.damping = 24.0;
spring.set_target(1.0);"#,
        "A toggle and a replay button; the chip reports overshoot and velocity.",
        &[
            KnobSpec::slider("Stiffness", 80.0, 800.0, 10.0, 280.0, ""),
            KnobSpec::slider("Damping", 5.0, 60.0, 1.0, 24.0, ""),
            KnobSpec::toggle("Show velocity", true),
        ],
        DemoKind::Springs { easing: false },
    )
    .with_height(280.0),
    ExampleDef::new(
        "Cubic easing",
        "An interactive cubic-bezier editor: drag the two control points to reshape the curve. Presets load the engine's ease, ease-out and linear curves; springs are for direct manipulation.",
        &["unbound-widgets", "unbound-anim"],
        r#"let mut curve = CurveEditorState::new();
curve.begin(CurveHandle::P1);
curve.drag_to(desc.from_screen(pointer));
emit_curve_editor(node, &desc, &curve, control);"#,
        "A curve editor whose control points are draggable; its cubic-bezier value is announced.",
        &[
            KnobSpec::segmented("Curve", &["Ease", "Ease out", "Linear"], 1),
            KnobSpec::slider("Duration", 100.0, 1000.0, 25.0, 320.0, "ms"),
        ],
        DemoKind::Springs { easing: true },
    )
    .with_height(280.0),
    ExampleDef::new(
        "Collapsible pane & tree chevron",
        "Push-mode collapsible split pane with fixed inner target width, GPU axial offset, divider drag preemption, and smooth 0-90 deg TreeView chevron rotation.",
        &["unbound-anim", "unbound-widgets", "unbound-app"],
        r#"let mut animator = CollapsiblePaneAnimator::settled(0.0);
animator.appear();
let geom = compute_collapsible_split_geometry(&desc, ratio, &animator, CollapsibleSplitConfig::default());
tree.step_chevron_animations(dt, motion_policy);"#,
        "Interactive collapsible split pane hosting a TreeView; trigger Appear, Expand, Collapse, mid-flight Toggle, or click tree folders.",
        &[
            KnobSpec::slider("Speed scale", 0.2, 2.0, 0.1, 1.0, "x"),
            KnobSpec::toggle("Reduced motion", false),
        ],
        DemoKind::CollapsiblePane,
    )
    .with_height(340.0),
    ExampleDef::new(
        "Icon Motion (Interactive Micro-Animations)",
        "Dedicated Icon Motion showcase on the Icons page: restraint matrix, core animated icon rigs with 1.0x/0.25x/0.05x slow-motion, 50-row virtual table concurrency preview, reduced-motion switches, and redraw overlay.",
        &["unbound-anim", "unbound-icons", "unbound-widgets", "unbound-app"],
        r#"// Jump to PageId::Icons -> Section 11 (Icon Motion)
// Or launch directly: cargo run -p showcase -- --page Icons --section icon-motion"#,
        "Direct entry card navigating to the Icons page Icon Motion showcase section.",
        &[],
        DemoKind::IconMotionLink,
    )
    .with_height(200.0),
    ExampleDef::new(
        "Presence, overlay exit & dynamic splits",
        "Demonstrates bidirectional PopupSlide exit with mid-flight reversal, modal-nested dropdown atomic Z envelope, horizontal/vertical split cross-fade, dynamic_split_panes add/remove/reorder, external texture GhostPolicy comparison, and five-category MotionPolicy / suppression toggles.",
        &["unbound-anim", "unbound-widgets", "unbound-app"],
        r#"// PopupSlideMotion bidirectional exit & reversal
motion.reverse_to_exit(MotionCategory::Movement, policy);
motion.reverse_to_enter(MotionCategory::Movement, policy);
// GhostPolicy::ShellPlaceholder vs GhostPolicy::Suppress
// dynamic_split_panes(&desc, panes, opts)"#,
        "Interactive controls for popup exit/reopen, modal Z-order, axis switch, dynamic panes, GhostPolicy, and suppression switches.",
        &[],
        DemoKind::PresenceAndDynamicSplit,
    )
    .with_height(360.0),
];

pub const A11Y_EXAMPLES: &[ExampleDef] = &[
    ExampleDef::new(
        "Semantic tree",
        "Tab through the controls on the left; the right panel mirrors the semantic tree with roles, names and focus state.",
        &["unbound-a11y"],
        r#"semantics.upsert(node, A11yNode::new(Role::Button, "Save").clickable());
semantics.set_focus(node);"#,
        "A focus-order demo whose exported tree is visible beside it.",
        &[
            KnobSpec::toggle("Focus visible", true),
            KnobSpec::segmented("Traversal", &["Visual", "DOM"], 0),
        ],
        DemoKind::A11y { focus_rings: false },
    )
    .with_height(300.0),
    ExampleDef::new(
        "Focus rings",
        "Ring thickness and contrast are theme tokens. The ring is painted as a stroked rounded rect and never shifts layout.",
        &["unbound-a11y", "unbound-theme"],
        r#"scene.stroke(focus_rect.inflate(2.0), 10.0, Token::FOCUS_RING, width);"#,
        "Three focusable surfaces with ring width and contrast knobs.",
        &[
            KnobSpec::slider("Ring width", 1.0, 4.0, 0.5, 2.0, "px"),
            KnobSpec::toggle("High contrast", false),
        ],
        DemoKind::A11y { focus_rings: true },
    )
    .with_height(240.0),
];

pub const TELEMETRY_EXAMPLES: &[ExampleDef] = &[
    ExampleDef::new(
        "Runtime KPIs",
        "Live counters from the current frame: primitives, glyphs, draw calls, upload bytes and the frame budget.",
        &["unbound-kpi", "unbound-gpu/src/timing.rs"],
        r#"let stats = FrameStats { primitives, glyphs, draw_calls, upload_bytes };
kpi.record(FrameSample::new(stats, frame_ms));"#,
        "Five status cards announced as a live region while the gallery animates.",
        &[
            KnobSpec::toggle("GPU timing", true),
            KnobSpec::segmented("Window", &["1 s", "5 s", "10 s"], 1),
        ],
        DemoKind::Telemetry { graph: false },
    )
    .with_height(270.0),
    ExampleDef::new(
        "Frame graph",
        "A rolling frame-time chart with a 16.7 ms budget line. The series is the real frame buffer, plotted by the same chart emitter as the component gallery.",
        &["unbound-widgets", "unbound-kpi"],
        r#"let series = ChartSeries::line(history.points(), Token::PRIMARY);
let desc = ChartDesc::new(rect).with_series(vec![series]);
emit_chart(node, &desc, &ChartState::new(), &[], control);"#,
        "A chart described as an image with its current, minimum and p95 frame time.",
        &[
            KnobSpec::segmented("Metric", &["Frame", "Uploads", "Draw calls"], 0),
            KnobSpec::toggle("Budget line", true),
        ],
        DemoKind::Telemetry { graph: true },
    )
    .with_height(280.0),
];

/// 弹簧实验室或缓动曲线图。
pub fn springs(ctx: &mut DemoCtx<'_, '_>, easing: bool) {
    if easing {
        easing_page(ctx);
        return;
    }
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let show_velocity = ctx.knob_on(2);
    let spring = &ctx.state.demo.spring;
    let track = Rect::new(
        rect.origin.x + 24.0,
        rect.origin.y + 40.0,
        rect.size.x - 48.0,
        6.0,
    );
    ctx.canvas
        .rect(track, 3.0, palette.control_track, 0, 0.0, 0.0);
    ctx.canvas.rect(
        Rect::new(
            track.origin.x,
            track.origin.y,
            track.size.x * spring.value.clamp(0.0, 1.0),
            track.size.y,
        ),
        3.0,
        palette.primary,
        0,
        0.0,
        0.0,
    );
    let chip_travel = track.size.x - 44.0;
    let chip_x = track.origin.x + chip_travel * spring.value.clamp(-0.15, 1.2);
    let chip = Rect::new(chip_x + 2.0, track.origin.y - 19.0, 44.0, 44.0);
    if show_velocity {
        for index in 1..4 {
            let x = chip.origin.x - spring.velocity * 0.004 * index as f32;
            ctx.canvas.rect(
                Rect::new(x + 6.0, chip.origin.y + 8.0, 32.0, 28.0),
                8.0,
                palette.primary_soft,
                0,
                0.0,
                0.0,
            );
        }
    }
    ctx.canvas.rect(chip, 8.0, palette.primary, 0, 0.0, 12.0);
    ctx.canvas.text(
        if ctx.state.demo.spring_high { "B" } else { "A" },
        chip,
        14.0,
        palette.on_primary,
        AlignX::Center,
        AlignY::Center,
    );
    let toggle = Rect::new(rect.origin.x + 24.0, rect.max().y - 52.0, 150.0, 34.0);
    let replay = Rect::new(toggle.max().x + 10.0, toggle.origin.y, 108.0, 34.0);
    let locale = ctx.state.locale;
    widgets::button(
        ctx.canvas,
        ctx.part(1),
        toggle,
        if ctx.state.demo.spring_high {
            locale.demo_pick("Target A", "切换至目标 A")
        } else {
            locale.demo_pick("Target B", "切换至目标 B")
        },
        ButtonVariant::Secondary,
        true,
    );
    widgets::button(
        ctx.canvas,
        ctx.part(2),
        replay,
        locale.demo_pick("Replay", "重播"),
        ButtonVariant::Subtle,
        true,
    );
    ctx.canvas.text(
        &if locale.is_zh() {
            format!(
                "位置 {:.3} · 速度 {:.2} · 过冲 {:.2}",
                spring.value,
                spring.velocity,
                spring.overshoot(0.0)
            )
        } else {
            format!(
                "value {:.3} · velocity {:.2} · overshoot {:.2}",
                spring.value,
                spring.velocity,
                spring.overshoot(0.0)
            )
        },
        Rect::new(
            replay.max().x + 12.0,
            replay.origin.y,
            rect.max().x - replay.max().x - 36.0,
            34.0,
        ),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );
}

fn easing_page(ctx: &mut DemoCtx<'_, '_>) {
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let plot = Rect::new(
        rect.origin.x + 24.0,
        rect.origin.y + 18.0,
        (rect.size.x - 48.0).min(rect.size.y * 1.6),
        rect.size.y - 52.0,
    );
    // 该曲线是真实的交互式编辑器：其两个控制点存储在演示状态中并由外壳拖拽，
    // 因此绘制出的贝塞尔曲线与报告的 cubic-bezier(...) 绝不会不一致。
    //
    let node = ctx.part(1);
    let control = ctx.canvas.control_state(node, false, false);
    let mut desc = CurveEditorDesc::new(plot);
    desc.label = ctx
        .state
        .locale
        .demo_pick("Easing curve", "缓动曲线")
        .to_owned();
    let output = emit_curve_editor(node, &desc, &ctx.state.demo.curve_editor, control);
    ctx.canvas
        .widget_output(WidgetCatalogId::CurveEditor, node, &output);
    ctx.canvas.text(
        &ctx.state.demo.curve_editor.css(),
        Rect::new(plot.origin.x, plot.origin.y + 8.0, plot.size.x, 18.0),
        12.0,
        palette.text,
        AlignX::Center,
        AlignY::Top,
    );
    ctx.canvas.text(
        &format!("{} ms", ctx.knob(1)),
        Rect::new(plot.origin.x, plot.max().y + 6.0, plot.size.x, 16.0),
        12.0,
        palette.text_muted,
        AlignX::Center,
        AlignY::Top,
    );
}

/// 语义树或焦点环实验室。
pub fn a11y(ctx: &mut DemoCtx<'_, '_>, focus_rings: bool) {
    if focus_rings {
        focus_ring_page(ctx);
        return;
    }
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let focus_visible = ctx.knob_on(0);
    let locale = ctx.state.locale;
    let labels = [
        locale.demo_pick("Save", "保存"),
        locale.demo_pick("Cancel", "取消"),
        locale.demo_pick("Delete", "删除"),
    ];
    let left = Rect::new(
        rect.origin.x + 16.0,
        rect.origin.y + 16.0,
        rect.size.x * 0.48 - 24.0,
        rect.size.y - 32.0,
    );
    for (index, label) in labels.iter().enumerate() {
        let button = Rect::new(
            left.origin.x + 8.0,
            left.origin.y + 12.0 + index as f32 * 48.0,
            left.size.x - 16.0,
            36.0,
        );
        let selected = ctx.state.demo.a11y_focus == index;
        let hover = ctx.canvas.visual(ctx.part(10 + index as u16), false);
        ctx.canvas.rect(
            button,
            8.0,
            if selected {
                palette.primary_soft
            } else if hover.is_hovered() {
                palette.control_hover
            } else {
                palette.card_bg
            },
            palette.card_border,
            1.0,
            0.0,
        );
        ctx.canvas.text(
            label,
            button,
            12.0,
            if selected {
                palette.primary
            } else {
                palette.text
            },
            AlignX::Center,
            AlignY::Center,
        );
        if focus_visible && selected {
            ctx.canvas
                .stroke(button.inflate(2.0), 10.0, palette.focus_ring, 2.0);
        }
        ctx.control(10 + index as u16, button, Role::Button, label, selected);
    }
    ctx.canvas.text(
        locale.demo_pick(
            "Tab / Shift+Tab moves focus · Enter activates",
            "Tab / Shift+Tab 移动焦点 · Enter 触发激活",
        ),
        Rect::new(left.origin.x, left.max().y - 22.0, left.size.x, 16.0),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );

    let tree = Rect::new(
        rect.origin.x + rect.size.x * 0.52,
        rect.origin.y + 16.0,
        rect.size.x * 0.48 - 18.0,
        rect.size.y - 32.0,
    );
    ctx.canvas
        .rect(tree, 8.0, palette.stage_bg, palette.card_border, 1.0, 0.0);
    ctx.canvas.text(
        locale.demo_pick("Semantics tree", "无障碍语义树"),
        Rect::new(
            tree.origin.x + 12.0,
            tree.origin.y + 8.0,
            tree.size.x - 24.0,
            16.0,
        ),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Top,
    );
    let sem = ctx.canvas.semantics();
    let focus_id = sem.focus();
    let mut rows: Vec<(String, String, usize, bool)> = Vec::new();
    let root_id = sem.root();
    if let Some(root_node) = sem.get(root_id) {
        rows.push((
            format!("{:?}", root_node.role),
            root_node.label.clone(),
            0,
            focus_id == root_id,
        ));
    } else {
        rows.push((
            "Window".to_string(),
            format!("Unbound UI Gallery ({} nodes)", sem.len()),
            0,
            false,
        ));
    }
    rows.push((
        "Group".to_string(),
        format!("Demo card ({} live)", sem.len()),
        1,
        false,
    ));
    for index in 0..labels.len() {
        let id = ctx.part(10 + index as u16);
        if let Some(node) = sem.get(id) {
            let focused = focus_id == id || ctx.state.demo.a11y_focus == index;
            rows.push((format!("{:?}", node.role), node.label.clone(), 2, focused));
        }
    }
    for (index, (role, name, indent, focused)) in rows.iter().enumerate() {
        let y = tree.origin.y + 32.0 + index as f32 * 24.0;
        if *focused {
            ctx.canvas.rect(
                Rect::new(tree.origin.x + 6.0, y - 2.0, tree.size.x - 12.0, 22.0),
                4.0,
                palette.primary_soft,
                0,
                0.0,
                0.0,
            );
        }
        ctx.canvas.text(
            &format!("{}{}", "· ".repeat(*indent), role),
            Rect::new(tree.origin.x + 12.0, y, tree.size.x * 0.4, 18.0),
            12.0,
            if *focused {
                palette.primary
            } else {
                palette.text_muted
            },
            AlignX::Start,
            AlignY::Center,
        );
        ctx.canvas.text(
            name,
            Rect::new(
                tree.origin.x + tree.size.x * 0.4,
                y,
                tree.size.x * 0.56 - 12.0,
                18.0,
            ),
            12.0,
            if *focused {
                palette.text
            } else {
                palette.text_muted
            },
            AlignX::Start,
            AlignY::Center,
        );
    }
    ctx.canvas.text(
        "accesskit",
        Rect::new(tree.origin.x + 12.0, tree.max().y - 30.0, 92.0, 20.0),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );
}

fn focus_ring_page(ctx: &mut DemoCtx<'_, '_>) {
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let width = ctx.knob(0);
    let contrast = ctx.knob_on(1);
    let ring = if contrast {
        palette.text
    } else {
        palette.focus_ring
    };
    for index in 0..3 {
        let cell = Rect::new(
            rect.origin.x + 30.0 + index as f32 * (rect.size.x - 60.0) / 3.0,
            rect.origin.y + rect.size.y * 0.5 - 34.0,
            (rect.size.x - 96.0) / 3.0,
            68.0,
        );
        ctx.canvas.rect(
            cell,
            8.0,
            if index == 1 {
                palette.primary_soft
            } else {
                palette.card_bg
            },
            palette.card_border,
            1.0,
            0.0,
        );
        if index == 1 {
            ctx.canvas.stroke(cell.inflate(3.0), 15.0, ring, width);
        }
        widgets::icon(
            ctx.canvas,
            [Icon::Search, Icon::Grid, Icon::Chart][index],
            cell,
            palette.text,
            palette.card_bg,
        );
    }
    ctx.canvas.text(
        ctx.state.locale.demo_pick(
            "focus ring · 2 px offset · never shifts layout",
            "焦点环 · 2 px 外扩偏移 · 绝不引起布局抖动",
        ),
        Rect::new(rect.origin.x, rect.max().y - 24.0, rect.size.x, 16.0),
        12.0,
        palette.text_muted,
        AlignX::Center,
        AlignY::Center,
    );
}

/// 嵌入式性能监测面板（复用 `PerformanceMonitor` 独立组件，ADR-0071）或滚动帧图表。
pub fn telemetry(ctx: &mut DemoCtx<'_, '_>, graph: bool) {
    if graph {
        frame_graph(ctx);
        return;
    }
    let rect = ctx.rect;
    let metric = match ctx.knob(1).min(2.0) as usize {
        1 => unbound_widgets::PerformanceChartMetric::UploadBytes,
        2 => unbound_widgets::PerformanceChartMetric::DrawCalls,
        _ => unbound_widgets::PerformanceChartMetric::FrameTimeMs,
    };
    let mut snapshot = ctx.state.perf.snapshot().clone();
    if snapshot.history.is_empty() && !ctx.state.demo.frame_history.is_empty() {
        snapshot.history = ctx
            .state
            .demo
            .frame_history
            .iter()
            .map(|s| unbound_widgets::PerformanceFrameSample {
                work_ms: s.ms,
                interval_ms: s.ms,
                gpu_ms: None,
                upload_bytes: s.upload as u32,
                draw_calls: s.draws as u32,
                primitives: ctx.state.demo.primitive_count,
                is_idle_wake: false,
            })
            .collect();
    }
    if snapshot.frame_ms <= 0.0 {
        snapshot.frame_ms = ctx.state.demo.frame_ms;
        snapshot.fps = ctx.state.demo.fps;
        snapshot.submitted_primitives = ctx.state.demo.primitive_count;
        snapshot.visible_primitives = ctx.state.demo.primitive_count;
        snapshot.draw_calls = ctx.state.demo.draw_calls;
        snapshot.upload_bytes = ctx.state.demo.upload_bytes;
        snapshot.is_idle = false;
    }
    snapshot.fps_limit = ctx.state.fps_limit;

    // 帧率上限栏保持与只读性能监测组件解耦，占用舞台底部 34 px。
    let panel_rect = Rect::new(
        rect.origin.x,
        rect.origin.y,
        rect.size.x,
        (rect.size.y - 38.0).max(160.0),
    );
    let desc = unbound_widgets::PerformanceMonitorDesc::embedded(panel_rect, snapshot)
        .with_metric(metric)
        .with_budget_line(ctx.knob_on(0));
    let node = ctx.part(1);
    let control = ctx.canvas.control_state(node, false, false);
    let output = unbound_widgets::emit_performance_monitor_with_shaper(
        node,
        &desc,
        control,
        |text, r, size, _weight, ax, ay| {
            let align_x = match ax {
                unbound_widgets::AlignX::Left => AlignX::Start,
                unbound_widgets::AlignX::Center => AlignX::Center,
                unbound_widgets::AlignX::Right => AlignX::End,
            };
            let align_y = match ay {
                unbound_widgets::AlignY::Top => AlignY::Top,
                unbound_widgets::AlignY::Middle => AlignY::Center,
                unbound_widgets::AlignY::Bottom => AlignY::Bottom,
            };
            ctx.canvas.layout_text(text, r, size, align_x, align_y).0
        },
    );
    ctx.canvas.widget_output(
        unbound_widgets::WidgetCatalogId::PerformanceMonitor,
        node,
        &output,
    );
    ctx.canvas.scroll_zone(rect, 4);
    fps_limit_bar(ctx);
}

/// 帧率上限控件：五个预设加上一个自定义输入框。
///
/// `0` 表示无限制；其他值会被引擎钳制到 60 FPS 下限。
pub fn fps_limit_bar(ctx: &mut DemoCtx<'_, '_>) {
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let state = ctx.state;
    let bar = Rect::new(rect.origin.x, rect.max().y - 30.0, rect.size.x, 26.0);
    let presets = [
        ("60", 60u32),
        ("120", 120),
        ("144", 144),
        ("240", 240),
        ("0", 0),
    ];
    let active_preset = state.fps_preset();
    let mut x = bar.origin.x;
    for (index, (label, _)) in presets.iter().enumerate() {
        let chip = Rect::new(x, bar.origin.y, 46.0, bar.size.y);
        let active = active_preset == Some(index as u8);
        let hover = matches!(
            ctx.canvas.visual(ctx.part(20 + index as u16), active),
            crate::canvas::Visual::Hover
        );
        ctx.canvas.rect(
            chip,
            4.0,
            if active {
                palette.primary
            } else if hover {
                palette.control_hover
            } else {
                palette.stage_bg
            },
            if active { 0 } else { palette.card_border },
            1.0,
            0.0,
        );
        ctx.canvas.text(
            if *label == "0" { "0 ∞" } else { label },
            chip,
            12.0,
            if active {
                palette.on_primary
            } else {
                palette.text
            },
            AlignX::Center,
            AlignY::Center,
        );
        ctx.control(
            20 + index as u16,
            chip,
            accesskit::Role::Button,
            if *label == "0" {
                state.locale.demo_pick("Unlimited frame rate", "无限制帧率")
            } else {
                label
            },
            active,
        );
        x += 52.0;
    }
    let field = Rect::new(
        x + 4.0,
        bar.origin.y,
        (bar.max().x - x - 4.0).max(70.0),
        bar.size.y,
    );
    if field.size.x >= 70.0 {
        let focused = state.fps_input.focused;
        ctx.canvas.rect(
            field,
            4.0,
            palette.card_bg,
            if focused {
                palette.primary
            } else {
                palette.card_border
            },
            if focused { 2.0 } else { 1.0 },
            0.0,
        );
        let edit = &state.fps_input.edit;
        let buffer = edit.text();
        let text = if focused {
            buffer
        } else if state.fps_limit == 0 {
            state.locale.demo_pick("uncapped", "无限制")
        } else {
            ""
        };
        let display = if text.is_empty() {
            state.locale.demo_pick(
                "Custom FPS (min 60, 0 = ∞)",
                "自定义 FPS（最低 60，0 = 无限制）",
            )
        } else {
            text
        };
        let scroll = edit.scroll_x();
        let view_width = (field.size.x - 16.0).max(24.0);
        state.set_editor_view(crate::state::EditorId::Fps, view_width);
        let line = Rect::new(
            field.origin.x + 8.0,
            field.origin.y + 6.0,
            view_width,
            (field.size.y - 12.0).max(8.0),
        );
        if focused {
            if let Some((from, to)) = crate::editor::selection_span(ctx.canvas.labels, edit, 10.0) {
                ctx.canvas.rect(
                    Rect::new(
                        line.origin.x + from - scroll,
                        line.origin.y,
                        (to - from).max(1.0),
                        line.size.y,
                    ),
                    0.0,
                    palette.selection_fill,
                    0,
                    0.0,
                    0.0,
                );
            }
        }
        ctx.canvas.begin_clip(Rect::new(
            line.origin.x,
            field.origin.y,
            view_width,
            field.size.y,
        ));
        let text_width = ctx.canvas.labels.measure(display, 12.0).x.max(view_width);
        let text_rect_used = Rect::new(
            line.origin.x - scroll,
            field.origin.y,
            text_width,
            field.size.y,
        );
        let (quads, _) =
            ctx.canvas
                .layout_text(display, text_rect_used, 10.0, AlignX::Start, AlignY::Center);
        ctx.canvas.glyphs(
            &quads,
            if text.is_empty() {
                palette.text_muted
            } else {
                palette.text
            },
        );
        if let Some(underline) =
            crate::editor::preedit_underline(ctx.canvas.labels, edit, 10.0, text_rect_used)
        {
            ctx.canvas
                .rect(underline, 0.0, palette.primary, 0, 0.0, 0.0);
        }
        if focused {
            let caret = line.origin.x - scroll
                + crate::editor::caret_x(ctx.canvas.labels, buffer, edit.cursor(), 10.0);
            if state.fps_input.caret_visible() {
                ctx.canvas.rect(
                    Rect::new(caret, line.origin.y, 1.0, line.size.y),
                    0.0,
                    palette.primary,
                    0,
                    0.0,
                    0.0,
                );
            }
            state.set_ime_anchor(Vec2::new(caret, field.max().y));
        }
        ctx.canvas.end_clip();
        ctx.control(
            30,
            field,
            accesskit::Role::TextInput,
            state.locale.demo_pick(
                "Custom FPS limit, minimum 60, 0 is unlimited",
                "自定义帧率上限，最低 60，0 表示无限制",
            ),
            focused,
        );
    }
}

fn frame_graph(ctx: &mut DemoCtx<'_, '_>) {
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let metric = ctx.knob(0) as usize;
    let budget = ctx.knob_on(1);
    let plot = rect.inflate(-8.0);

    // 该序列是真实的滚动帧缓冲区，而非合成曲线。
    let value = |sample: &FrameSample| match metric {
        1 => sample.upload,
        2 => sample.draws,
        _ => sample.ms,
    };
    let points: Vec<Vec2> = ctx
        .state
        .demo
        .frame_history
        .iter()
        .enumerate()
        .map(|(index, sample)| Vec2::new(index as f32, value(sample)))
        .collect();
    // 帧耗时保持固定的两倍预算上限，使 16.7 ms 参考线位于图表中央；
    // 其他指标按各自观测到的峰值进行缩放。
    let y_max = match metric {
        0 => 33.4,
        _ => points.iter().map(|point| point.y).fold(1.0, f32::max) * 1.25,
    };
    let mut desc =
        ChartDesc::new(plot).with_series(vec![ChartSeries::line(points, Token::PRIMARY)]);
    desc.x_range = (0.0, (FRAME_HISTORY_CAP - 1) as f32);
    desc.y_range = (0.0, y_max);

    let node = ctx.part(1);
    let control = ctx.canvas.control_state(node, false, false);
    let output = emit_chart(node, &desc, &ChartState::new(), &[], control);
    ctx.canvas
        .widget_output(WidgetCatalogId::Chart, node, &output.output);

    // 预算参考线与指标标题是图表发射器未建模的标注；
    // 参考线使用图表自身的映射，因此绝不会与绘制数据不一致。
    //
    let inner = desc.plot_rect();
    if budget && metric == 0 {
        let y = desc.map_point(Vec2::new(0.0, 16.7)).y;
        ctx.canvas.rect(
            Rect::new(inner.origin.x, y, inner.size.x, 1.0),
            0.0,
            palette.warning,
            0,
            0.0,
            0.0,
        );
        ctx.canvas.text(
            "16.7 ms",
            Rect::new(inner.max().x - 56.0, y - 14.0, 56.0, 12.0),
            12.0,
            palette.warning,
            AlignX::End,
            AlignY::Top,
        );
    }
    let locale = ctx.state.locale;
    ctx.canvas.text(
        match metric {
            1 => locale.demo_pick("upload bytes / frame", "每帧上传字节数"),
            2 => locale.demo_pick("draw calls / frame", "每帧绘制调用数"),
            _ => locale.demo_pick("frame time · rolling window", "帧耗时 · 滚动窗口"),
        },
        Rect::new(
            plot.origin.x + 12.0,
            plot.origin.y + 8.0,
            plot.size.x - 24.0,
            14.0,
        ),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Top,
    );
    ctx.canvas.scroll_zone(rect, 4);
}

/// 设置 / 关于。
pub fn about(ctx: &mut DemoCtx<'_, '_>) {
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    ctx.canvas.rect(
        Rect::new(rect.origin.x, rect.origin.y, 64.0, 64.0),
        8.0,
        palette.primary,
        0,
        0.0,
        10.0,
    );
    ctx.canvas.text(
        "U",
        Rect::new(rect.origin.x, rect.origin.y, 64.0, 64.0),
        30.0,
        palette.on_primary,
        AlignX::Center,
        AlignY::Center,
    );
    ctx.canvas.text(
        "Unbound UI",
        Rect::new(
            rect.origin.x + 80.0,
            rect.origin.y + 2.0,
            rect.size.x - 80.0,
            26.0,
        ),
        22.0,
        palette.text,
        AlignX::Start,
        AlignY::Top,
    );
    ctx.canvas.text(
        "0.1.0 · gallery build · win64",
        Rect::new(
            rect.origin.x + 80.0,
            rect.origin.y + 28.0,
            rect.size.x - 80.0,
            16.0,
        ),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Top,
    );
    ctx.canvas
        .divider(rect.origin.x, rect.origin.y + 78.0, rect.size.x);
    let locale = ctx.state.locale;
    let facts = [
        (
            locale.demo_pick("Renderer", "渲染器"),
            locale.demo_pick(
                "Vulkan 1.3 · uber shader · 4 draw calls",
                "Vulkan 1.3 · 统一超级着色器 · 4 次绘制调用",
            ),
        ),
        (
            locale.demo_pick("Text", "文本管线"),
            locale.demo_pick(
                "MTSDF 512² atlas · CJK fallback",
                "MTSDF 512² 字形图集 · 中日韩字体回退",
            ),
        ),
        (
            locale.demo_pick("Layout", "布局引擎"),
            locale.demo_pick(
                "Taffy flex + grid · measure cache",
                "Taffy 弹性 + 网格布局 · 测量缓存",
            ),
        ),
        (
            locale.demo_pick("World", "世界与虚拟化"),
            locale.demo_pick(
                "DOD archetypes · quadtree virtualization",
                "DOD 数据原型 · 四叉树空间虚拟化",
            ),
        ),
        (
            locale.demo_pick("Platform", "平台层"),
            locale.demo_pick(
                "Windows 11 · custom title bar · DPI aware",
                "Windows 11 · 自定义标题栏 · DPI 感知",
            ),
        ),
        (
            locale.demo_pick("Verifier", "无头校验器"),
            locale.demo_pick(
                "unbound-headless · rules + golden screenshots",
                "unbound-headless · 几何规则 + 基准截图",
            ),
        ),
    ];
    for (index, (label, value)) in facts.iter().enumerate() {
        let y = rect.origin.y + 92.0 + index as f32 * 25.0;
        ctx.canvas.text(
            label,
            Rect::new(rect.origin.x, y, 110.0, 18.0),
            12.0,
            palette.text_muted,
            AlignX::Start,
            AlignY::Center,
        );
        ctx.canvas.text(
            value,
            Rect::new(rect.origin.x + 116.0, y, rect.size.x - 116.0, 18.0),
            12.0,
            palette.text,
            AlignX::Start,
            AlignY::Center,
        );
    }
    ctx.canvas.text(
        "MIT OR Apache-2.0",
        Rect::new(rect.origin.x, rect.max().y - 62.0, 140.0, 20.0),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );
    fps_limit_bar(ctx);
}

/// 拼音与多方案双拼（默认小鹤双拼）运行时配置与实时编码检视台。
pub fn pinyin_engine(ctx: &mut DemoCtx<'_, '_>) {
    use unbound_text::{PinyinConfig, PinyinMatcher, ShuangpinScheme, set_global_pinyin_config};

    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let scheme_idx = (ctx.knob(0).round().max(0.0) as usize).min(ShuangpinScheme::ALL.len() - 1);
    let enable_sp = ctx.knob_on(1);
    let enable_init = ctx.knob_on(2);
    let scheme = ShuangpinScheme::from_index(scheme_idx);

    // 同步至全局原子拼音配置，使全局搜索框与数据表格实时响应切换
    let cfg = PinyinConfig::new()
        .with_scheme(scheme)
        .with_shuangpin(enable_sp)
        .with_full_initials(enable_init)
        .with_shuangpin_initials(enable_init);
    set_global_pinyin_config(cfg);
    let matcher = PinyinMatcher::with_config(cfg);

    let locale = ctx.state.locale;
    ctx.canvas.text(
        &if locale.is_zh() {
            format!(
                "当前生效双拼方案：{}  ·  20,992 常用汉字 + 6,592 扩展 A 区 + 多音字",
                scheme.label()
            )
        } else {
            format!(
                "Active Runtime Scheme: {}  ·  20,992 CJK + 6,592 Ext-A + Polyphones",
                scheme.label()
            )
        },
        Rect::new(
            rect.origin.x + 16.0,
            rect.origin.y + 10.0,
            rect.size.x - 32.0,
            20.0,
        ),
        12.5,
        palette.text,
        AlignX::Start,
        AlignY::Center,
    );

    let rule_summary = match scheme {
        ShuangpinScheme::Xiaohe => {
            "zh=v  ch=i  sh=u  |  zero initial: first letter + final key (ang=ah, eng=eg)  |  default scheme"
        }
        ShuangpinScheme::Natural => {
            "zh=v  ch=i  sh=u  |  zero initial: first letter + final key (ang=ah, eng=eg)  |  Ziranma"
        }
        ShuangpinScheme::Microsoft => {
            "zh=v  ch=i  sh=u  |  zero initial: o + final key (a=oa, an=oj)  |  üe=v"
        }
        ShuangpinScheme::Sogou => {
            "zh=v  ch=i  sh=u  |  zero initial: o + final key (a=oa, an=oj)  |  üe=v"
        }
        ShuangpinScheme::Ziguang => {
            "zh=u  ch=a  sh=i  |  zero initial: o + final key (a=oa, an=or)  |  Ziguang"
        }
        ShuangpinScheme::SmartAbc => {
            "zh=a  ch=e  sh=v  |  zero initial: o + final key (a=oa, ei=oq)  |  Intelligent ABC"
        }
    };
    ctx.canvas.text(
        rule_summary,
        Rect::new(
            rect.origin.x + 16.0,
            rect.origin.y + 32.0,
            rect.size.x - 32.0,
            18.0,
        ),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );

    let samples = [
        ("着色器", "zhuoseqi"),          // lang-ok: Pinyin & Shuangpin demo sample
        ("材质球", "caizhiqiu"),         // lang-ok: Pinyin & Shuangpin demo sample
        ("重命名", "chongmingming"),     // lang-ok: Pinyin & Shuangpin demo sample
        ("魑魅魍魉", "chimeiwangliang"), // lang-ok: Pinyin & Shuangpin demo sample
    ];

    for (i, (term, full_py)) in samples.iter().enumerate() {
        let y = rect.origin.y + 62.0 + i as f32 * 44.0;
        let row_r = Rect::new(rect.origin.x + 16.0, y, rect.size.x - 32.0, 38.0);
        ctx.canvas
            .rect(row_r, 4.0, palette.stage_bg, palette.border, 1.0, 0.0);

        let sp_code = scheme.encode_text(term);
        let init_char = scheme
            .initial_key(full_py)
            .unwrap_or_else(|| full_py.chars().next().unwrap_or('z'));
        let hit = matcher.match_text(term, unbound_text::truncate_utf8_bytes(&sp_code, 6));
        let score = hit.as_ref().map_or(0, |m| m.score);

        ctx.canvas.text(
            term,
            Rect::new(row_r.origin.x + 12.0, y + 4.0, 160.0, 30.0),
            12.5,
            palette.text,
            AlignX::Start,
            AlignY::Center,
        );
        ctx.canvas.text(
            &if locale.is_zh() {
                format!("全拼：{full_py}   双拼：{sp_code}   双拼首字母：'{init_char}'")
            } else {
                format!("Full: {full_py}   Shuangpin: {sp_code}   Shuangpin initial: '{init_char}'")
            },
            Rect::new(row_r.origin.x + 176.0, y + 4.0, row_r.size.x - 276.0, 30.0),
            12.0,
            palette.text_muted,
            AlignX::Start,
            AlignY::Center,
        );
        ctx.canvas.text(
            &format!("{} {score}", locale.demo_pick("Score", "得分")),
            Rect::new(row_r.max().x - 92.0, y + 9.0, 80.0, 20.0),
            12.0,
            palette.text_muted,
            AlignX::End,
            AlignY::Center,
        );
    }
}

/// 可折叠分栏平滑过渡与 `TreeView` 箭头旋转联合演练卡片。
pub fn collapsible_pane(ctx: &mut DemoCtx<'_, '_>) {
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let locale = ctx.state.locale;

    // 顶部交互按钮区：Toggle（中途反相）、Appear（220ms 入场）、Expand（180ms）、Collapse（160ms）。
    let toolbar_y = rect.origin.y + 12.0;
    let btn_h = 32.0;
    let mut bx = rect.origin.x + 16.0;
    let buttons = [
        (
            1u16,
            locale.demo_pick("Toggle", "切换反相"),
            ButtonVariant::Primary,
            96.0,
        ),
        (
            2u16,
            locale.demo_pick("Appear", "入场"),
            ButtonVariant::Secondary,
            88.0,
        ),
        (
            3u16,
            locale.demo_pick("Expand", "展开"),
            ButtonVariant::Secondary,
            88.0,
        ),
        (
            4u16,
            locale.demo_pick("Collapse", "折叠"),
            ButtonVariant::Secondary,
            92.0,
        ),
    ];
    for (part, label, variant, width) in buttons {
        let btn_rect = Rect::new(bx, toolbar_y, width, btn_h);
        widgets::button(ctx.canvas, ctx.part(part), btn_rect, label, variant, true);
        bx += width + 8.0;
    }

    let stage_rect = Rect::new(
        rect.origin.x + 16.0,
        toolbar_y + btn_h + 12.0,
        (rect.size.x - 32.0).max(200.0),
        (rect.size.y - (btn_h + 40.0)).max(160.0),
    );
    ctx.canvas.rect(
        stage_rect,
        8.0,
        palette.stage_bg,
        palette.card_border,
        1.0,
        0.0,
    );

    let split_desc = SplitPaneDesc::horizontal(stage_rect)
        .with_minimums(160.0, 180.0)
        .with_ratio_bounds(0.20, 0.70)
        .with_handle(6.0);
    let animator = &ctx.state.demo.collapsible_pane;
    let geom = compute_collapsible_split_geometry(
        &split_desc,
        ctx.state.demo.collapsible_ratio,
        animator,
        CollapsibleSplitConfig::default(),
    );

    // 左侧可折叠面板：外层裁切槽位 + 内层定宽目标宽度 + GPU 轴向位移。
    if geom.mount_first && geom.first_slot_rect.width() > 0.5 {
        ctx.canvas.begin_clip(geom.first_slot_rect);
        let inner_rect = Rect::new(
            geom.first_slot_rect.origin.x + geom.inner_axial_offset,
            geom.first_slot_rect.origin.y,
            geom.target_extent.max(1.0),
            geom.first_slot_rect.height(),
        );
        let tree_desc = TreeViewDesc::new(inner_rect).with_density(TreeViewDensity::Standard);
        let tokens = TreeViewTokens::navigation_pane();
        let mut tree_out = emit_tree_background(&tree_desc, tokens);
        let tree = &ctx.state.demo.collapsible_tree;
        let rh = tree_desc.row_height;
        let max_rows = ((inner_rect.height() / rh).floor().max(0.0)) as usize;
        for (item, &row) in tree.visible_order().iter().take(max_rows).enumerate() {
            let id = row.id;
            let row_rect = Rect::new(
                inner_rect.origin.x,
                inner_rect.origin.y + item as f32 * rh,
                inner_rect.size.x,
                rh,
            );
            let tv_row = TreeViewRow {
                row,
                item,
                rect: row_rect,
            };
            let row_node = ctx.part(100 + (id as u16));
            let row_state = ctx.canvas.control_state(row_node, false, false);
            let text_x = row_rect.origin.x + 32.0 + f32::from(row.depth) * tree_desc.indent;
            let label = tree.row_label(id).unwrap_or("Node");
            let (glyphs, _) = ctx.canvas.layout_text(
                label,
                Rect::new(
                    text_x,
                    row_rect.origin.y,
                    (row_rect.max().x - text_x - 12.0).max(20.0),
                    rh,
                ),
                13.0,
                AlignX::Start,
                AlignY::Center,
            );
            let icon = if row.has_children {
                if row.expanded {
                    TreeRowIcon::fluent(FluentIcon::FolderOpen)
                } else {
                    TreeRowIcon::fluent(FluentIcon::Folder)
                }
            } else {
                TreeRowIcon::fluent(FluentIcon::Documents)
            };
            let row_out = emit_tree_row_with_options(
                &tree_desc,
                &tv_row,
                icon,
                tree.row_options(id),
                false,
                row_state,
                &glyphs,
                tokens,
            );
            if geom.first_slot_rect.width() > 24.0 {
                let clipped_hit = Rect::new(
                    geom.first_slot_rect.origin.x,
                    row_rect.origin.y,
                    geom.first_slot_rect.width(),
                    row_rect.height(),
                );
                tree_out.sub_hits.push(HitRegion::new(
                    row_node,
                    HitLayer::Flow,
                    u32::from(tree_desc.z) + 5,
                    clipped_hit,
                ));
            }
            tree_out.append_child_primitives(row_out);
        }
        ctx.canvas
            .widget_output(WidgetCatalogId::TreeView, ctx.part(90), &tree_out);
        ctx.canvas.end_clip();

        // 分隔条紧贴外层槽位边缘移动；点击分隔条立即吸附至 1.0。
        let divider_node = ctx.part(5);
        let divider_state = ctx.canvas.control_state(divider_node, false, false);
        let split_state = SplitPaneState::new(ctx.state.demo.collapsible_ratio);
        let mut gutter_desc = split_desc.clone();
        gutter_desc.rect = stage_rect;
        let divider_out = emit_split_pane_with_gutter(
            divider_node,
            &gutter_desc,
            &split_state,
            divider_state,
            SplitPaneTokens::standard(),
            Some(geom.gutter_rect),
        );
        ctx.canvas
            .widget_output(WidgetCatalogId::SplitPane, divider_node, &divider_out);
    }

    // 右侧主内容区（Push 推挤模式）：展示实时进度、槽位宽度与树箭头活跃数。
    let main_rect = geom.second_rect.inset(12.0);
    if main_rect.width() > 40.0 && main_rect.height() > 40.0 {
        ctx.canvas.rect(
            main_rect,
            4.0,
            palette.card_bg,
            palette.card_border,
            1.0,
            0.0,
        );
        let phase_label = if !geom.mount_first {
            "Collapsed (Unmounted)"
        } else if geom.transitioning {
            "Transitioning (Push + Clip + Offset)"
        } else {
            "Expanded (Static SplitPane)"
        };
        let header_r = Rect::new(
            main_rect.origin.x + 14.0,
            main_rect.origin.y + 14.0,
            main_rect.width() - 28.0,
            22.0,
        );
        ctx.canvas.text(
            "Main Content (Push Mode)",
            header_r,
            14.0,
            palette.text,
            AlignX::Start,
            AlignY::Center,
        );
        let status_lines = [
            format!("Phase: {phase_label}"),
            format!("Progress: {:.0}%", geom.progress * 100.0),
            format!(
                "Slot / Target width: {:.1} px / {:.1} px",
                geom.slot_extent, geom.target_extent
            ),
            format!(
                "Active tree chevrons: {}",
                ctx.state
                    .demo
                    .collapsible_tree
                    .active_chevron_animation_count()
            ),
            "Click folders on the left to animate chevron rotation.".to_string(),
        ];
        for (i, line) in status_lines.iter().enumerate() {
            let lr = Rect::new(
                main_rect.origin.x + 14.0,
                main_rect.origin.y + 44.0 + i as f32 * 22.0,
                (main_rect.width() - 28.0).max(10.0),
                20.0,
            );
            ctx.canvas.text(
                line,
                lr,
                12.0,
                palette.text_muted,
                AlignX::Start,
                AlignY::Center,
            );
        }
    }
}

/// `Motion`（`PageId::Springs`）页直达 `PageId::Icons`「Icon Motion」专题区的跳转入口卡片（ADR-0134）。
pub fn icon_motion_link(ctx: &mut DemoCtx<'_, '_>) {
    let pal = ctx.canvas.palette;
    let rect = ctx.rect.inset(12.0);
    ctx.canvas
        .rect(rect, 8.0, pal.card_bg, pal.card_border, 1.0, 0.0);
    let icon_r = Rect::new(
        rect.origin.x + 18.0,
        rect.origin.y + (rect.size.y - 32.0) * 0.5,
        32.0,
        32.0,
    );
    ctx.canvas.icon(
        icon_r,
        &unbound_icons::IconSource::fluent(FluentIcon::Sparkles),
        unbound_icons::IconRenderOptions::new(Token::ACCENT).with_size(28.0),
    );
    let text_x = icon_r.max().x + 16.0;
    let text_w = (rect.size.x - 280.0).max(120.0);
    ctx.canvas.text(
        ctx.state.locale.demo_pick(
            "Icon Motion Showcase (Restraint Levels · Animated Rigs · 50-Row List · Redraw Overlay)",
            "图标交互微动效专题区（动效层级对照 · 8 款专属动画图标 · 50 行列表演示 · 重绘提示）",
        ),
        Rect::new(text_x, rect.origin.y + 24.0, text_w, 22.0),
        13.0,
        pal.text,
        AlignX::Start,
        AlignY::Center,
    );
    ctx.canvas.text(
        ctx.state.locale.demo_pick(
            "Explore 1.0x/0.25x/0.05x slow-motion, PasswordBox & ColumnHeaderBar benchmarks, and reduced_motion switches on the Icons page.",
            "前往 Icons 页体验 1.0x/0.25x/0.05x 实时慢放、PasswordBox 与列头排序标杆、及无障碍策略即时切换。",
        ),
        Rect::new(text_x, rect.origin.y + 52.0, text_w, 20.0),
        12.0,
        pal.text_muted,
        AlignX::Start,
        AlignY::Center,
    );
    let btn_r = Rect::new(
        rect.max().x - 216.0,
        rect.origin.y + (rect.size.y - 34.0) * 0.5,
        198.0,
        34.0,
    );
    widgets::button(
        ctx.canvas,
        ctx.part(1),
        btn_r,
        ctx.state
            .locale
            .demo_pick("Open Icons -> Icon Motion", "前往 Icons 图标动效区"),
        ButtonVariant::Primary,
        true,
    );
}

/// 自动显隐 Presence、Overlay 双向退场/原子 Z 序与动态分栏演示场景（ADR-0161）。
pub fn presence_and_dynamic_split(ctx: &mut DemoCtx<'_, '_>) {
    use unbound_anim::{GhostPolicy, SlideEdge};

    let rect = ctx.rect;
    let pal = *ctx.canvas.palette;
    let locale = ctx.state.locale;
    let demo = &ctx.state.demo.presence_split;

    // 第一行操作栏：浮层退场/同键重开、模态内下拉 Z 序、方向切换、动态分栏增删重排。
    let row1_y = rect.origin.y + 10.0;
    let btn_h = 28.0;
    let mut bx = rect.origin.x + 14.0;
    let row1_btns = [
        (
            1u16,
            if demo.popup_open {
                locale.demo_pick("Close Popup", "关闭浮层")
            } else {
                locale.demo_pick("Reopen Popup", "重开浮层")
            },
            ButtonVariant::Primary,
            106.0,
        ),
        (
            2u16,
            if demo.modal_dropdown_open {
                locale.demo_pick("Modal Menu: ON", "模态下拉: 开")
            } else {
                locale.demo_pick("Modal Menu: OFF", "模态下拉: 关")
            },
            ButtonVariant::Secondary,
            116.0,
        ),
        (
            3u16,
            if demo.split_vertical {
                locale.demo_pick("Axis: Vertical", "方向: 垂直")
            } else {
                locale.demo_pick("Axis: Horizontal", "方向: 水平")
            },
            ButtonVariant::Secondary,
            112.0,
        ),
        (
            4u16,
            locale.demo_pick("+ Pane", "+ 分栏"),
            ButtonVariant::Secondary,
            74.0,
        ),
        (
            5u16,
            locale.demo_pick("- Pane", "- 分栏"),
            ButtonVariant::Secondary,
            74.0,
        ),
        (
            6u16,
            locale.demo_pick("Reorder", "重排"),
            ButtonVariant::Secondary,
            78.0,
        ),
    ];
    for (part, label, variant, width) in row1_btns {
        widgets::button(
            ctx.canvas,
            ctx.part(part),
            Rect::new(bx, row1_y, width, btn_h),
            label,
            variant,
            true,
        );
        bx += width + 6.0;
    }

    // 第二行策略栏：GhostPolicy 轮换、五分类开关（Movement / SurfaceFade / Reduced）与抑制位。
    let row2_y = row1_y + btn_h + 6.0;
    let mut bx2 = rect.origin.x + 14.0;
    let ghost_label = match demo.ghost_policy {
        GhostPolicy::Snapshot => locale.demo_pick("Ghost: Snapshot", "Ghost: 快照"),
        GhostPolicy::ShellPlaceholder => locale.demo_pick("Ghost: ShellFade", "Ghost: 壳层占位"),
        GhostPolicy::Suppress => locale.demo_pick("Ghost: Suppress", "Ghost: 抑制瞬切"),
    };
    let row2_btns = [
        (7u16, ghost_label, 128.0, true),
        (
            8u16,
            if demo.disable_movement {
                locale.demo_pick("Move: OFF", "位移: 关")
            } else {
                locale.demo_pick("Move: ON", "位移: 开")
            },
            86.0,
            !demo.disable_movement,
        ),
        (
            9u16,
            if demo.disable_fade {
                locale.demo_pick("Fade: OFF", "淡变: 关")
            } else {
                locale.demo_pick("Fade: ON", "淡变: 开")
            },
            84.0,
            !demo.disable_fade,
        ),
        (
            10u16,
            if demo.reduced_motion {
                locale.demo_pick("Reduced: ON", "减弱: 开")
            } else {
                locale.demo_pick("Reduced: OFF", "减弱: 关")
            },
            102.0,
            demo.reduced_motion,
        ),
        (
            11u16,
            if demo.suppression.is_empty() {
                locale.demo_pick("Suppress: NONE", "抑制: 无")
            } else {
                locale.demo_pick("Suppress: PARENT", "抑制: 父过渡")
            },
            122.0,
            !demo.suppression.is_empty(),
        ),
    ];
    for (part, label, width, active) in row2_btns {
        let variant = if active {
            ButtonVariant::Secondary
        } else {
            ButtonVariant::Subtle
        };
        widgets::button(
            ctx.canvas,
            ctx.part(part),
            Rect::new(bx2, row2_y, width, btn_h),
            label,
            variant,
            true,
        );
        bx2 += width + 6.0;
    }

    // 舞台区域：左侧浮层退场/模态 Z 序预览；右侧动态分栏与方向交叉淡出预览。
    let stage_top = row2_y + btn_h + 10.0;
    let stage_h = (rect.max().y - stage_top - 12.0).max(160.0);
    let stage_w = (rect.size.x - 28.0).max(320.0);
    let left_w = (stage_w * 0.42).max(160.0);
    let right_x = rect.origin.x + 14.0 + left_w + 10.0;
    let right_w = (stage_w - left_w - 10.0).max(160.0);

    // 左侧卡片：PopupSlide 双向退场 + 模态内下拉原子 Z 序包络（[z_base, z_base + 63]）。
    let left_rect = Rect::new(rect.origin.x + 14.0, stage_top, left_w, stage_h);
    ctx.canvas
        .rect(left_rect, 8.0, pal.stage_bg, pal.card_border, 1.0, 0.0);
    ctx.canvas.text(
        locale.demo_pick(
            "Overlay Exit & Modal Z-Envelope",
            "浮层双向退场与模态原子 Z 序",
        ),
        Rect::new(
            left_rect.origin.x + 10.0,
            left_rect.origin.y + 8.0,
            left_w - 20.0,
            18.0,
        ),
        12.0,
        pal.text_muted,
        AlignX::Start,
        AlignY::Center,
    );

    let panel_base = Rect::new(
        left_rect.origin.x + 16.0,
        left_rect.origin.y + 38.0,
        (left_w - 32.0).max(100.0),
        (stage_h - 62.0).max(90.0),
    );
    let _edge = SlideEdge::FromTop;
    let opacity = demo.popup_motion.opacity().clamp(0.0, 1.0);
    let offset = demo.popup_motion.offset(panel_base.height());
    let modal_rect = Rect::new(
        panel_base.origin.x,
        panel_base.origin.y + 6.0,
        panel_base.width(),
        (panel_base.height() - 12.0).max(60.0),
    );
    // 模态底板（示意 z_base）
    ctx.canvas
        .rect(modal_rect, 6.0, pal.card_bg, pal.card_border, 1.0, 0.0);
    if opacity > 0.01 {
        let popup_rect = Rect::new(
            modal_rect.origin.x + 12.0 + offset.x,
            modal_rect.origin.y + 12.0 + offset.y,
            (modal_rect.width() - 24.0).max(60.0),
            56.0,
        );
        let fill = if matches!(demo.ghost_policy, GhostPolicy::ShellPlaceholder) {
            pal.surface
        } else {
            pal.accent_soft
        };
        ctx.canvas
            .rect(popup_rect, 6.0, fill, pal.primary, 1.5, 0.0);
        let popup_status = format!("Popup {:.0}% | {:?}", opacity * 100.0, demo.ghost_policy);
        ctx.canvas.text(
            &popup_status,
            popup_rect,
            11.0,
            pal.text,
            AlignX::Center,
            AlignY::Center,
        );
    }
    if demo.modal_dropdown_open {
        let dd_rect = Rect::new(
            modal_rect.origin.x + 24.0,
            modal_rect.origin.y + 76.0,
            (modal_rect.width() - 48.0).max(60.0),
            44.0,
        );
        ctx.canvas
            .rect(dd_rect, 6.0, pal.card_bg, pal.primary, 1.5, 0.0);
        ctx.canvas.text(
            locale.demo_pick(
                "Dropdown inside Modal [z_base+1..+63]",
                "模态内下拉 [z_base+1..+63]",
            ),
            dd_rect,
            11.0,
            pal.text,
            AlignX::Center,
            AlignY::Center,
        );
    }

    // 右侧卡片：dynamic_split_panes 动态增删重排 + 方向切换交叉淡出。
    let right_rect = Rect::new(right_x, stage_top, right_w, stage_h);
    ctx.canvas
        .rect(right_rect, 8.0, pal.stage_bg, pal.card_border, 1.0, 0.0);
    let split_hdr = format!(
        "{} ({} panes | crossfade {:.0}%)",
        locale.demo_pick("Dynamic Split Panes", "动态多栏"),
        demo.dynamic_panes.len(),
        demo.split_crossfade * 100.0
    );
    ctx.canvas.text(
        &split_hdr,
        Rect::new(
            right_rect.origin.x + 10.0,
            right_rect.origin.y + 8.0,
            right_w - 20.0,
            18.0,
        ),
        12.0,
        pal.text_muted,
        AlignX::Start,
        AlignY::Center,
    );

    let area = Rect::new(
        right_rect.origin.x + 12.0,
        right_rect.origin.y + 34.0,
        (right_w - 24.0).max(80.0),
        (stage_h - 46.0).max(80.0),
    );
    let count = demo.dynamic_panes.len().max(1);
    let gap = 6.0;
    for (idx, label) in demo.dynamic_panes.iter().enumerate() {
        let pane_rect = if demo.split_vertical {
            let h = ((area.height() - gap * (count - 1) as f32) / count as f32).max(16.0);
            Rect::new(
                area.origin.x,
                area.origin.y + idx as f32 * (h + gap),
                area.width(),
                h,
            )
        } else {
            let w = ((area.width() - gap * (count - 1) as f32) / count as f32).max(20.0);
            Rect::new(
                area.origin.x + idx as f32 * (w + gap),
                area.origin.y,
                w,
                area.height(),
            )
        };
        ctx.canvas
            .rect(pane_rect, 6.0, pal.card_bg, pal.card_border, 1.0, 0.0);
        let text = format!("pane_key={label}");
        ctx.canvas.text(
            &text,
            pane_rect,
            11.0,
            pal.text,
            AlignX::Center,
            AlignY::Center,
        );
    }
}
