//! 唯一分割条原语 `SplitterBar` / `emit_splitter_bar` 及 `SplitPane`、`MultiSplit` 迁移契约测试。

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use accesskit::Role;
use unbound_a11y::A11yAction;
use unbound_input::commands::{CommandId, builtin_commands};
use unbound_input::{CursorKind, PointerButton, TriggerPhase};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;
use unbound_widgets::button::BUTTON_LAYER;
use unbound_widgets::ergonomics::{TextCtx, UiWidget, WidgetInputEvent, WidgetReduceCtx};
use unbound_widgets::scroll::ScrollAxis;
use unbound_widgets::{
    CONTROL_LAYER, ControlState, MultiSplitDesc, MultiSplitState, PointerPhase, SPLIT_DIVIDER,
    SPLIT_HANDLE, SplitGripStyle, SplitPaneDesc, SplitPaneState, SplitPaneTokens, SplitterBar,
    SplitterBarDesc, SplitterBarState, SplitterBarTokens, SplitterLineAlign, emit_multi_split,
    emit_split_pane, emit_splitter_bar, multi_split_gutter_node,
};

fn all_control_states() -> Vec<ControlState> {
    let mut out = Vec::new();
    for phase in [
        PointerPhase::Idle,
        PointerPhase::Hovered,
        PointerPhase::Pressed,
    ] {
        for focused in [false, true] {
            for disabled in [false, true] {
                for selected in [false, true] {
                    out.push(ControlState {
                        phase,
                        focused,
                        focus_visible: focused,
                        disabled,
                        selected,
                    });
                }
            }
        }
    }
    out
}

#[test]
fn line_alignment_positions_divider_at_center_start_and_end_edges() {
    let v_rect = Rect::new(100.0, 20.0, SPLIT_HANDLE, 300.0);
    let state = SplitterBarState::default();
    let idle = ControlState::default();
    let hovered = ControlState {
        phase: PointerPhase::Hovered,
        ..ControlState::default()
    };

    // 水平分栏（竖直分割条）：8px 热区内 1px 细线在 Center / StartEdge / EndEdge 位置。
    let center = emit_splitter_bar(
        1,
        &SplitterBarDesc::horizontal(v_rect)
            .with_align(SplitterLineAlign::Center)
            .with_grip_style(SplitGripStyle::None),
        state,
        idle,
        SplitterBarTokens::standard(),
    );
    assert_eq!(center.primitives.len(), 1);
    assert!((center.primitives[0].local_pos[0] - 103.5).abs() < 1e-4);
    assert!((center.primitives[0].size[0] - SPLIT_DIVIDER).abs() < 1e-4);

    let start = emit_splitter_bar(
        2,
        &SplitterBarDesc::horizontal(v_rect)
            .with_align(SplitterLineAlign::StartEdge)
            .with_grip_style(SplitGripStyle::None),
        state,
        idle,
        SplitterBarTokens::standard(),
    );
    assert!((start.primitives[0].local_pos[0] - 100.0).abs() < 1e-4);

    let end_idle = emit_splitter_bar(
        3,
        &SplitterBarDesc::horizontal(v_rect)
            .with_align(SplitterLineAlign::EndEdge)
            .with_grip_style(SplitGripStyle::None),
        state,
        idle,
        SplitterBarTokens::standard(),
    );
    assert!((end_idle.primitives[0].local_pos[0] - 107.0).abs() < 1e-4);

    // 悬停变为 2px 时 EndEdge 依然紧贴热区右边界（100 + 8 - 2 = 106）。
    let end_hover = emit_splitter_bar(
        3,
        &SplitterBarDesc::horizontal(v_rect)
            .with_align(SplitterLineAlign::EndEdge)
            .with_grip_style(SplitGripStyle::None),
        state,
        hovered,
        SplitterBarTokens::standard(),
    );
    assert!((end_hover.primitives[0].local_pos[0] - 106.0).abs() < 1e-4);
    assert!((end_hover.primitives[0].size[0] - 2.0).abs() < 1e-4);

    // 垂直分栏（水平分割条）：StartEdge / EndEdge 贴顶/贴底。
    let h_rect = Rect::new(10.0, 50.0, 400.0, SPLIT_HANDLE);
    let top = emit_splitter_bar(
        4,
        &SplitterBarDesc::vertical(h_rect)
            .with_align(SplitterLineAlign::StartEdge)
            .with_grip_style(SplitGripStyle::None),
        state,
        idle,
        SplitterBarTokens::standard(),
    );
    assert!((top.primitives[0].local_pos[1] - 50.0).abs() < 1e-4);
    assert_eq!(
        top.hit.expect("vertical hit").cursor,
        Some(CursorKind::ResizeNorthSouth)
    );

    let bottom = emit_splitter_bar(
        5,
        &SplitterBarDesc::vertical(h_rect)
            .with_align(SplitterLineAlign::EndEdge)
            .with_grip_style(SplitGripStyle::None),
        state,
        idle,
        SplitterBarTokens::standard(),
    );
    assert!((bottom.primitives[0].local_pos[1] - 57.0).abs() < 1e-4);
}

#[test]
fn idle_visible_false_keeps_constant_primitive_count_with_token_none() {
    let rect = Rect::new(200.0, 0.0, SPLIT_HANDLE, 400.0);
    for grip in [
        SplitGripStyle::Dots,
        SplitGripStyle::Pill,
        SplitGripStyle::None,
    ] {
        let desc = SplitterBarDesc::horizontal(rect)
            .with_align(SplitterLineAlign::EndEdge)
            .with_grip_style(grip)
            .with_idle_visible(false);

        let baseline = emit_splitter_bar(
            10,
            &desc,
            SplitterBarState::default(),
            ControlState::default(),
            SplitterBarTokens::standard(),
        );
        let expected_count = match grip {
            SplitGripStyle::Dots => 4,
            SplitGripStyle::Pill => 2,
            SplitGripStyle::None => 1,
        };
        assert_eq!(baseline.primitives.len(), expected_count);
        for prim in &baseline.primitives {
            assert_eq!(prim.fill_token_or_uv, Token::NONE.raw() as u32);
        }

        // ADR-0132：所有交互状态组合与拖拽/磁吸状态下图元数量必须严格恒定。
        for control in all_control_states() {
            for bar_state in [
                SplitterBarState::default(),
                SplitterBarState {
                    dragging: true,
                    snapped: false,
                    drag_origin: Some(204.0),
                },
                SplitterBarState {
                    dragging: true,
                    snapped: true,
                    drag_origin: Some(204.0),
                },
            ] {
                let out =
                    emit_splitter_bar(10, &desc, bar_state, control, SplitterBarTokens::standard());
                assert_eq!(
                    out.primitives.len(),
                    expected_count,
                    "primitive count drifted for grip={grip:?}, state={bar_state:?}, control={control:?}"
                );
            }
        }

        // 悬停时应显露 2px PRIMARY 细线。
        let hovered = emit_splitter_bar(
            10,
            &desc,
            SplitterBarState::default(),
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            SplitterBarTokens::standard(),
        );
        assert_eq!(
            hovered.primitives[0].fill_token_or_uv,
            Token::PRIMARY.raw() as u32
        );
        assert!((hovered.primitives[0].size[0] - 2.0).abs() < 1e-4);
    }
}

#[test]
fn thickness_tokens_a11y_and_focus_ring_follow_unified_spec() {
    let rect = Rect::new(300.0, 0.0, SPLIT_HANDLE, 500.0);
    let desc = SplitterBarDesc::horizontal(rect)
        .with_hit_layer(CONTROL_LAYER)
        .with_a11y_label("Sidebar resize splitter")
        .with_numeric_range(240.0, 160.0, 480.0, Some(16.0))
        .with_value_text("240 px");

    // 空闲态：1px DIVIDER + Role::Splitter + clickable + Increment/Decrement + 焦点环。
    let idle = emit_splitter_bar(
        42,
        &desc,
        SplitterBarState::default(),
        ControlState {
            focused: true,
            focus_visible: true,
            ..ControlState::default()
        },
        SplitterBarTokens::standard(),
    );
    assert!((idle.primitives[0].size[0] - 1.0).abs() < 1e-4);
    assert_eq!(
        idle.primitives[0].fill_token_or_uv,
        Token::DIVIDER.raw() as u32
    );
    assert!(idle.focus_visual.is_some());
    assert!(idle.focusable);
    assert_eq!(idle.focus_emits.len(), 1);
    let hit = idle.hit.expect("enabled hit");
    assert_eq!(hit.layer, CONTROL_LAYER);
    assert_eq!(hit.cursor, Some(CursorKind::ResizeEastWest));
    assert_eq!(hit.bounds, rect);
    let a11y = idle.a11y.expect("splitter a11y");
    assert_eq!(a11y.role, Role::Splitter);
    assert_eq!(a11y.label, "Sidebar resize splitter");
    assert_eq!(a11y.value, "240 px");
    assert_eq!(a11y.numeric_value, Some(240.0));
    assert_eq!(a11y.min_numeric_value, Some(160.0));
    assert_eq!(a11y.max_numeric_value, Some(480.0));
    assert!(a11y.actions.contains(A11yAction::Click));
    assert!(a11y.actions.contains(A11yAction::Increment));
    assert!(a11y.actions.contains(A11yAction::Decrement));

    // 拖拽磁吸态：3px PRIMARY。
    let snapped = emit_splitter_bar(
        42,
        &desc,
        SplitterBarState {
            dragging: true,
            snapped: true,
            drag_origin: Some(304.0),
        },
        ControlState::default(),
        SplitterBarTokens::standard(),
    );
    assert!((snapped.primitives[0].size[0] - 3.0).abs() < 1e-4);
    assert_eq!(
        snapped.primitives[0].fill_token_or_uv,
        Token::PRIMARY.raw() as u32
    );

    // 禁用态：CONTROL_DISABLED_BG / CONTROL_DISABLED_BORDER，无命中热区、无增减动作、无焦点环。
    let disabled = emit_splitter_bar(
        42,
        &desc,
        SplitterBarState::default(),
        ControlState {
            disabled: true,
            focused: true,
            focus_visible: true,
            ..ControlState::default()
        },
        SplitterBarTokens::standard(),
    );
    assert_eq!(
        disabled.primitives[0].fill_token_or_uv,
        Token::CONTROL_DISABLED_BG.raw() as u32
    );
    assert_eq!(
        disabled.primitives[1].fill_token_or_uv,
        Token::CONTROL_DISABLED_BORDER.raw() as u32
    );
    assert!(disabled.hit.is_none());
    assert!(!disabled.focusable);
    assert!(disabled.focus_visual.is_none());
    let disabled_a11y = disabled.a11y.expect("disabled a11y still emitted");
    assert!(disabled_a11y.disabled);
    assert!(!disabled_a11y.actions.contains(A11yAction::Increment));
    assert!(!disabled_a11y.actions.contains(A11yAction::Decrement));
}

#[test]
fn splitter_bar_widget_direct_manipulation_double_click_and_keyboard() {
    let starts = Arc::new(AtomicU32::new(0));
    let drags = Arc::new(AtomicU32::new(0));
    let ends = Arc::new(AtomicU32::new(0));
    let double_clicks = Arc::new(AtomicU32::new(0));
    let last_nudge = Arc::new(Mutex::new(0.0_f32));

    let starts_c = Arc::clone(&starts);
    let drags_c = Arc::clone(&drags);
    let ends_c = Arc::clone(&ends);
    let dbl_c = Arc::clone(&double_clicks);
    let nudge_c = Arc::clone(&last_nudge);

    let bar = SplitterBar::horizontal()
        .with_hit_layer(unbound_input::HitLayer::Canvas)
        .with_z(120)
        .with_keyboard_step(12.0)
        .on_drag_start(move |_| {
            starts_c.fetch_add(1, Ordering::Relaxed);
        })
        .on_drag(move |_| {
            drags_c.fetch_add(1, Ordering::Relaxed);
        })
        .on_drag_end(move |_| {
            ends_c.fetch_add(1, Ordering::Relaxed);
        })
        .on_double_click(move || {
            dbl_c.fetch_add(1, Ordering::Relaxed);
        })
        .on_nudge(move |delta| {
            *nudge_c.lock().expect("lock") = delta;
        });

    let rect = Rect::new(400.0, 0.0, SPLIT_HANDLE, 300.0);
    let mut state = bar.initial_state();
    let ctx = WidgetReduceCtx::default();

    // ADR-0140 DirectManipulation：按下命中即刻进入拖拽态（0ms 无延迟）。
    let down = bar.reduce(
        &mut state,
        rect,
        &WidgetInputEvent::PointerDown {
            button: PointerButton::Left,
            pos: Vec2::new(404.0, 150.0),
            click_count: 1,
            shift: false,
        },
        &ctx,
    );
    assert!(down.is_consumed());
    assert!(down.absorbs_gesture());
    assert!(state.dragging);
    assert_eq!(starts.load(Ordering::Relaxed), 1);

    let drag = bar.reduce(
        &mut state,
        rect,
        &WidgetInputEvent::PointerDrag {
            pos: Vec2::new(430.0, 150.0),
        },
        &ctx,
    );
    assert!(drag.is_consumed());
    assert_eq!(drags.load(Ordering::Relaxed), 1);

    let up = bar.reduce(
        &mut state,
        rect,
        &WidgetInputEvent::PointerUp {
            button: PointerButton::Left,
            pos: Vec2::new(430.0, 150.0),
        },
        &ctx,
    );
    assert!(up.is_consumed());
    assert!(!state.dragging);
    assert_eq!(ends.load(Ordering::Relaxed), 1);

    // 再次进入拖拽后接收 PointerCancel：应清理 dragging、snapped 与 drag_origin。
    let down_cancel = bar.reduce(
        &mut state,
        rect,
        &WidgetInputEvent::PointerDown {
            button: PointerButton::Left,
            pos: Vec2::new(404.0, 150.0),
            click_count: 1,
            shift: false,
        },
        &ctx,
    );
    assert!(down_cancel.absorbs_gesture());
    state.snapped = true;
    let cancel = bar.reduce(&mut state, rect, &WidgetInputEvent::PointerCancel, &ctx);
    assert!(cancel.is_consumed());
    assert!(!state.dragging);
    assert!(!state.snapped);
    assert_eq!(state.drag_origin, None);

    // 双击触发 on_double_click，不进入拖拽态，且不强吸收手势。
    let dbl = bar.reduce(
        &mut state,
        rect,
        &WidgetInputEvent::PointerDown {
            button: PointerButton::Left,
            pos: Vec2::new(404.0, 150.0),
            click_count: 2,
            shift: false,
        },
        &ctx,
    );
    assert!(dbl.is_consumed());
    assert!(!dbl.absorbs_gesture());
    assert!(!state.dragging);
    assert_eq!(double_clicks.load(Ordering::Relaxed), 1);

    // 无拖拽回调的事件驱动 SplitterBar（如 WorkspaceShell N 路分屏）：单击按下仅返回 consumed()，不强吸收手势。
    let event_driven_bar = SplitterBar::horizontal();
    let mut ed_state = event_driven_bar.initial_state();
    let ed_down = event_driven_bar.reduce(
        &mut ed_state,
        rect,
        &WidgetInputEvent::PointerDown {
            button: PointerButton::Left,
            pos: Vec2::new(404.0, 150.0),
            click_count: 1,
            shift: false,
        },
        &ctx,
    );
    assert!(ed_down.is_consumed());
    assert!(!ed_down.absorbs_gesture());
    assert!(ed_state.dragging);

    // 键盘微调。
    let key_right = bar.reduce(
        &mut state,
        rect,
        &WidgetInputEvent::Command {
            id: CommandId::new(builtin_commands::NAV_RIGHT),
            phase: TriggerPhase::Press,
        },
        &ctx,
    );
    assert!(key_right.is_consumed());
    assert!((*last_nudge.lock().expect("lock") - 12.0).abs() < 1e-4);

    // 验证 emit_laid_out 尊重外部 snapped_override 与图层设置。
    let mut engine = unbound_text::TextEngine::new();
    let mut cache = unbound_text::GlyphCache::new();
    let mut text_ctx = TextCtx {
        engine: &mut engine,
        cache: &mut cache,
        atlas_clock: 0,
        raster_scale: 1.0,
        caret_blink_visible: true,
    };
    let out = bar.with_snapped(true).emit_laid_out(
        99,
        rect,
        ControlState::default(),
        &state,
        &mut text_ctx,
    );
    assert!((out.primitives[0].size[0] - 3.0).abs() < 1e-4);
    assert_eq!(out.hit.expect("hit").layer, unbound_input::HitLayer::Canvas);
}

#[test]
fn multi_split_emits_per_gutter_sub_hits_sub_a11y_and_dots() {
    let desc =
        MultiSplitDesc::new(Rect::new(0.0, 0.0, 1200.0, 400.0), 4).axis(ScrollAxis::Horizontal);
    let mut state = MultiSplitState::new(4);
    state.hovered_gutter = Some(1);

    let out = emit_multi_split(77, &desc, &state, ControlState::default());
    // 1 容器背景 + 3 根分割条 × (1 细线 + 3 圆点) + 1 容器轮廓 = 14。
    assert_eq!(out.primitives.len(), 14);
    assert_eq!(out.sub_hits.len(), 3);
    assert_eq!(out.sub_a11y.len(), 3);

    for idx in 0..3 {
        let expected_key = multi_split_gutter_node(77, idx);
        assert_eq!(out.sub_hits[idx].node, expected_key);
        assert_eq!(out.sub_hits[idx].layer, BUTTON_LAYER);
        assert_eq!(out.sub_hits[idx].cursor, Some(CursorKind::ResizeEastWest));
        assert!((out.sub_hits[idx].bounds.width() - SPLIT_HANDLE).abs() < 1e-4);

        let (a11y_key, ref node) = out.sub_a11y[idx];
        assert_eq!(a11y_key, expected_key);
        assert_eq!(node.role, Role::Splitter);
        assert!(node.actions.contains(A11yAction::Click));
        assert!(node.actions.contains(A11yAction::Increment));
        assert!(node.actions.contains(A11yAction::Decrement));
    }

    // 仅第 1 根分隔条悬停高亮为 2px PRIMARY，第 0 与第 2 根保持 1px DIVIDER。
    // 背景在 [0]，第 0 根细线在 [1]，第 1 根细线在 [5]，第 2 根细线在 [9]。
    assert_eq!(
        out.primitives[1].fill_token_or_uv,
        Token::DIVIDER.raw() as u32
    );
    assert!((out.primitives[1].size[0] - 1.0).abs() < 1e-4);
    assert_eq!(
        out.primitives[5].fill_token_or_uv,
        Token::PRIMARY.raw() as u32
    );
    assert!((out.primitives[5].size[0] - 2.0).abs() < 1e-4);
    assert_eq!(
        out.primitives[9].fill_token_or_uv,
        Token::DIVIDER.raw() as u32
    );
    assert!((out.primitives[9].size[0] - 1.0).abs() < 1e-4);
}

#[test]
fn split_pane_and_grid_splitter_preserve_parity_primitive_indices() {
    let rect = Rect::new(0.0, 0.0, 240.0, 120.0);
    let state = SplitPaneState::new(0.5);

    // 标准 SplitPane：索引 0 为细线，索引 1..4 为三圆点抓手。
    let std_desc = SplitPaneDesc::horizontal(rect);
    let std_out = emit_split_pane(
        1,
        &std_desc,
        &state,
        ControlState::default(),
        SplitPaneTokens::standard(),
    );
    assert_eq!(std_out.primitives.len(), 4);
    assert!((std_out.primitives[0].size[0] - 1.0).abs() < 1e-4);

    // WinUI GridSplitter 契约：show_divider = false + Pill 抓手 -> 仅 1 个 4×24 胶囊图元。
    let grid_desc = SplitPaneDesc::horizontal(rect)
        .with_handle(12.0)
        .with_divider(false)
        .with_grip_style(SplitGripStyle::Pill);
    let grid_out = emit_split_pane(
        2,
        &grid_desc,
        &state,
        ControlState::default(),
        SplitPaneTokens::standard(),
    );
    assert_eq!(grid_out.primitives.len(), 1);
    assert!((grid_out.primitives[0].size[0] - 4.0).abs() < 1e-4);
    assert!((grid_out.primitives[0].size[1] - 24.0).abs() < 1e-4);
}

#[test]
fn vertical_tab_strip_resize_edge_uses_emit_splitter_bar_contract() {
    use unbound_widgets::{
        VERTICAL_STRIP_DEFAULT_WIDTH, VERTICAL_STRIP_MAX_WIDTH, VERTICAL_STRIP_MIN_WIDTH,
        VerticalTabStripLayout, VerticalTabStripWidget, WorkspaceTabVisualItem,
        vertical_tab_resize_edge_node,
    };

    let group_key = 0x5654_0099;
    let mut alpha = WorkspaceTabVisualItem::new(1, "Alpha");
    alpha.active = true;
    let items = vec![alpha, WorkspaceTabVisualItem::new(2, "Beta")];
    let rect = Rect::new(0.0, 0.0, VERTICAL_STRIP_DEFAULT_WIDTH, 600.0);
    let layout =
        VerticalTabStripLayout::compute(rect, &items, 0.0, true, false, false, true, true, true);
    let edge_rect = layout
        .resize_edge_rect
        .expect("expanded vertical tab strip must have resize_edge_rect");
    assert!((edge_rect.width() - SPLIT_HANDLE).abs() < 1e-4);
    assert!((edge_rect.max().x - rect.max().x).abs() < 1e-4);

    let resize_key = vertical_tab_resize_edge_node(group_key);

    let mut engine = unbound_text::TextEngine::new();
    let mut cache = unbound_text::GlyphCache::new();
    let mut text_ctx = TextCtx {
        engine: &mut engine,
        cache: &mut cache,
        atlas_clock: 0,
        raster_scale: 1.0,
        caret_blink_visible: true,
    };

    // 空闲态：`idle_visible = false` 以 `Token::NONE` 占位，且发射 `Role::Splitter` 与 `ResizeEastWest`。
    let idle_widget = VerticalTabStripWidget::new(group_key, items.clone());
    let idle_out =
        idle_widget.emit_laid_out(group_key, rect, ControlState::default(), &(), &mut text_ctx);
    let idle_hit = idle_out
        .sub_hits
        .iter()
        .find(|h| h.node == resize_key)
        .expect("vertical strip resize handle must emit sub_hit");
    assert_eq!(idle_hit.cursor, Some(CursorKind::ResizeEastWest));
    assert!((idle_hit.bounds.width() - SPLIT_HANDLE).abs() < 1e-4);

    let (_, idle_a11y) = idle_out
        .sub_a11y
        .iter()
        .find(|(k, _)| *k == resize_key)
        .expect("vertical strip resize handle must emit Role::Splitter a11y");
    assert_eq!(idle_a11y.role, Role::Splitter);
    assert!(idle_a11y.actions.contains(A11yAction::Click));
    assert_eq!(
        idle_a11y.numeric_value,
        Some(f64::from(VERTICAL_STRIP_DEFAULT_WIDTH))
    );
    assert_eq!(
        idle_a11y.min_numeric_value,
        Some(f64::from(VERTICAL_STRIP_MIN_WIDTH))
    );
    assert_eq!(
        idle_a11y.max_numeric_value,
        Some(f64::from(VERTICAL_STRIP_MAX_WIDTH))
    );
    assert!(idle_a11y.actions.contains(A11yAction::Increment));
    assert!(idle_a11y.actions.contains(A11yAction::Decrement));

    let idle_edge_prim = idle_out
        .primitives
        .iter()
        .find(|p| {
            (p.local_pos[0] + p.size[0] - rect.max().x).abs() < 1e-3
                && p.fill_token_or_uv == Token::NONE.raw() as u32
        })
        .expect("idle vertical strip resize splitter must emit Token::NONE placeholder at EndEdge");
    assert!((idle_edge_prim.size[0] - SPLIT_DIVIDER).abs() < 1e-4);

    // 悬停态与拖拽态：图元数严格恒定（ADR-0132），细线变为 `2px Token::PRIMARY` 贴右边界。
    let mut hover_widget = VerticalTabStripWidget::new(group_key, items.clone());
    hover_widget.hovered_resize_edge = true;
    let hover_out =
        hover_widget.emit_laid_out(group_key, rect, ControlState::default(), &(), &mut text_ctx);
    assert_eq!(
        hover_out.primitives.len(),
        idle_out.primitives.len(),
        "hover state must preserve constant primitive count (ADR-0132)"
    );
    let hover_edge_prim = hover_out
        .primitives
        .iter()
        .find(|p| {
            p.fill_token_or_uv == Token::PRIMARY.raw() as u32 && (p.size[0] - 2.0).abs() < 1e-4
        })
        .expect("hovered vertical strip resize splitter must draw 2px Token::PRIMARY");
    assert!((hover_edge_prim.local_pos[0] - (rect.max().x - 2.0)).abs() < 1e-3);

    let mut drag_widget = VerticalTabStripWidget::new(group_key, items);
    drag_widget.dragging_resize_edge = true;
    let drag_out =
        drag_widget.emit_laid_out(group_key, rect, ControlState::default(), &(), &mut text_ctx);
    assert_eq!(
        drag_out.primitives.len(),
        idle_out.primitives.len(),
        "drag state must preserve constant primitive count (ADR-0132)"
    );
    assert!(
        drag_out.primitives.iter().any(|p| {
            p.fill_token_or_uv == Token::PRIMARY.raw() as u32 && (p.size[0] - 2.0).abs() < 1e-4
        }),
        "dragging vertical strip resize splitter must draw 2px Token::PRIMARY"
    );
}
