//! 工单 #2259：DevTools 全部 5 类面板外边缘拖拽柄与 3 类面板内部分割条统一迁移至
//! `emit_splitter_bar` 的契约集成测试。

use unbound_devtools::{
    DevToolsDockSide, DevToolsPanel, DevToolsSnapshot, DevToolsState, compute_frame_panel_layout,
    devtools_frame_left_splitter_key, devtools_frame_right_splitter_key,
    devtools_resize_handle_key, devtools_splitter_handle_key, emit_devtools_panel,
};
use unbound_gpu::data::{GpuPrimitiveInstance, PrimType};
use unbound_input::{CursorKind, DEBUG_LAYER};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;
use unbound_widgets::SPLIT_HANDLE;

const VIEWPORT: Vec2 = Vec2::new(1400.0, 860.0);

fn approx_eq(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.05
}

fn find_divider_primitives_in_rect(
    primitives: &[GpuPrimitiveInstance],
    bounds: Rect,
) -> Vec<&GpuPrimitiveInstance> {
    primitives
        .iter()
        .filter(|p| {
            let px = p.local_pos[0];
            let py = p.local_pos[1];
            let pw = p.size[0];
            let ph = p.size[1];
            px >= bounds.origin.x - 0.5
                && py >= bounds.origin.y - 0.5
                && px + pw <= bounds.max().x + 0.5
                && py + ph <= bounds.max().y + 0.5
                && (p.fill_token_or_uv == u32::from(Token::DIVIDER.raw())
                    || p.fill_token_or_uv == u32::from(Token::PRIMARY.raw())
                    || p.fill_token_or_uv == u32::from(Token::OUTLINE.raw()))
        })
        .collect()
}

#[test]
fn all_five_panels_emit_unified_8px_edge_resize_splitter_with_alignment_hover_drag_and_a11y() {
    let snap = DevToolsSnapshot {
        viewport: VIEWPORT,
        ..Default::default()
    };
    let resize_key = devtools_resize_handle_key();

    for panel in DevToolsPanel::ALL {
        for dock in [
            DevToolsDockSide::Right,
            DevToolsDockSide::Left,
            DevToolsDockSide::Bottom,
        ] {
            let mut state = DevToolsState::new();
            state.open = true;
            state.active_panel = panel;
            state.dock = dock;
            state.panel_size = 420.0;

            let idle_out = emit_devtools_panel(&snap, &state);
            let handle_rect = idle_out.layout.resize_handle_rect;
            let expected_cursor = match dock {
                DevToolsDockSide::Right | DevToolsDockSide::Left => {
                    assert!(
                        approx_eq(handle_rect.size.x, SPLIT_HANDLE),
                        "panel={panel:?} dock={dock:?}: resize handle width must be SPLIT_HANDLE (8.0), got {}",
                        handle_rect.size.x
                    );
                    CursorKind::ResizeEastWest
                }
                DevToolsDockSide::Bottom => {
                    assert!(
                        approx_eq(handle_rect.size.y, SPLIT_HANDLE),
                        "panel={panel:?} dock={dock:?}: resize handle height must be SPLIT_HANDLE (8.0), got {}",
                        handle_rect.size.y
                    );
                    CursorKind::ResizeNorthSouth
                }
                DevToolsDockSide::Undocked => unreachable!(),
            };

            // 验证热区注册在 DEBUG_LAYER 且光标正确、无重复发射。
            let hits: Vec<_> = idle_out
                .output
                .sub_hits
                .iter()
                .filter(|h| h.node == resize_key)
                .collect();
            assert_eq!(
                hits.len(),
                1,
                "panel={panel:?} dock={dock:?}: expected exactly 1 resize handle hit"
            );
            assert_eq!(hits[0].layer, DEBUG_LAYER);
            assert_eq!(hits[0].cursor, Some(expected_cursor));
            assert_eq!(hits[0].bounds, handle_rect);

            // 验证贴边对齐、无抓手（仅 1 条 1px DIVIDER 细线）。
            let idle_prims =
                find_divider_primitives_in_rect(&idle_out.output.primitives, handle_rect);
            let line = idle_prims
                .iter()
                .find(|p| p.fill_token_or_uv == u32::from(Token::DIVIDER.raw()))
                .unwrap_or_else(|| {
                    panic!("panel={panel:?} dock={dock:?}: missing idle 1px DIVIDER edge line")
                });
            match dock {
                DevToolsDockSide::Right => {
                    assert!(approx_eq(line.size[0], 1.0));
                    assert!(
                        approx_eq(line.local_pos[0], handle_rect.origin.x),
                        "Right dock edge line must align to StartEdge"
                    );
                }
                DevToolsDockSide::Left => {
                    assert!(approx_eq(line.size[0], 1.0));
                    assert!(
                        approx_eq(line.local_pos[0] + line.size[0], handle_rect.max().x),
                        "Left dock edge line must align to EndEdge"
                    );
                }
                DevToolsDockSide::Bottom => {
                    assert!(approx_eq(line.size[1], 1.0));
                    assert!(
                        approx_eq(line.local_pos[1], handle_rect.origin.y),
                        "Bottom dock edge line must align to StartEdge"
                    );
                }
                DevToolsDockSide::Undocked => unreachable!(),
            }
            // 无抓手圆点（SplitGripStyle::None）。
            assert!(
                !idle_prims
                    .iter()
                    .any(|p| p.fill_token_or_uv == u32::from(Token::OUTLINE.raw())),
                "panel={panel:?} dock={dock:?}: edge handle must not draw grip dots"
            );

            // 验证 Role::Splitter 无障碍元数据与 Increment/Decrement 动作。
            let (_, a11y) = idle_out
                .output
                .sub_a11y
                .iter()
                .find(|(k, _)| *k == resize_key)
                .unwrap_or_else(|| {
                    panic!("panel={panel:?} dock={dock:?}: missing Role::Splitter a11y node")
                });
            assert_eq!(format!("{:?}", a11y.role), "Splitter");
            assert!(a11y.numeric_value.is_some());
            assert!(a11y.min_numeric_value.is_some());
            assert!(a11y.max_numeric_value.is_some());
            assert!(a11y.actions.iter().any(|a| format!("{a:?}") == "Increment"));
            assert!(a11y.actions.iter().any(|a| format!("{a:?}") == "Decrement"));

            // 验证 hovered_key 实时触发 2px PRIMARY 高亮，且总图元数恒定（ADR-0132）。
            let mut hovered_state = state.clone();
            hovered_state.hovered_key = Some(resize_key);
            let hovered_out = emit_devtools_panel(&snap, &hovered_state);
            assert_eq!(
                hovered_out.output.primitives.len(),
                idle_out.output.primitives.len(),
                "panel={panel:?} dock={dock:?}: primitive count must stay constant on hover"
            );
            let hover_prims =
                find_divider_primitives_in_rect(&hovered_out.output.primitives, handle_rect);
            let hover_line = hover_prims
                .iter()
                .find(|p| p.fill_token_or_uv == u32::from(Token::PRIMARY.raw()))
                .unwrap_or_else(|| {
                    panic!("panel={panel:?} dock={dock:?}: missing 2px PRIMARY line on hover")
                });
            match dock {
                DevToolsDockSide::Right | DevToolsDockSide::Left => {
                    assert!(approx_eq(hover_line.size[0], 2.0));
                }
                DevToolsDockSide::Bottom => {
                    assert!(approx_eq(hover_line.size[1], 2.0));
                }
                DevToolsDockSide::Undocked => unreachable!(),
            }

            // 验证 resizing 拖拽态同样触发 2px PRIMARY 高亮且恒定图元数。
            let mut drag_state = state;
            drag_state.resizing = true;
            let drag_out = emit_devtools_panel(&snap, &drag_state);
            assert_eq!(
                drag_out.output.primitives.len(),
                idle_out.output.primitives.len(),
                "panel={panel:?} dock={dock:?}: primitive count must stay constant on drag"
            );
            let drag_prims =
                find_divider_primitives_in_rect(&drag_out.output.primitives, handle_rect);
            assert!(
                drag_prims
                    .iter()
                    .any(|p| p.fill_token_or_uv == u32::from(Token::PRIMARY.raw())),
                "panel={panel:?} dock={dock:?}: missing PRIMARY line while resizing"
            );
        }

        // Undocked 模式下不应发射外边缘拖拽柄。
        let mut undocked = DevToolsState::new();
        undocked.open = true;
        undocked.active_panel = panel;
        undocked.dock = DevToolsDockSide::Undocked;
        let undocked_out = emit_devtools_panel(&snap, &undocked);
        assert!(
            !undocked_out
                .output
                .sub_hits
                .iter()
                .any(|h| h.node == resize_key),
            "panel={panel:?}: undocked mode must not emit edge resize handle"
        );
    }
}

#[test]
fn internal_splitters_for_elements_vram_and_frame_use_8px_center_dots_and_a11y() {
    let snap = DevToolsSnapshot {
        viewport: VIEWPORT,
        ..Default::default()
    };

    // 1. Elements（Right 停靠 -> 水平分割条；Bottom 停靠 -> 竖直分割条）
    for dock in [DevToolsDockSide::Right, DevToolsDockSide::Bottom] {
        let mut state = DevToolsState::new();
        state.open = true;
        state.active_panel = DevToolsPanel::Elements;
        state.dock = dock;

        let idle_out = emit_devtools_panel(&snap, &state);
        let rect = idle_out.layout.splitter_rect;
        let key = devtools_splitter_handle_key();
        let expected_cursor = if dock.is_horizontal_split() {
            assert!(approx_eq(rect.size.x, SPLIT_HANDLE));
            CursorKind::ResizeEastWest
        } else {
            assert!(approx_eq(rect.size.y, SPLIT_HANDLE));
            CursorKind::ResizeNorthSouth
        };
        let hit = idle_out
            .output
            .sub_hits
            .iter()
            .find(|h| h.node == key)
            .expect("Elements internal splitter hit missing");
        assert_eq!(hit.layer, DEBUG_LAYER);
        assert_eq!(hit.cursor, Some(expected_cursor));

        let idle_prims = find_divider_primitives_in_rect(&idle_out.output.primitives, rect);
        assert!(
            idle_prims
                .iter()
                .any(|p| p.fill_token_or_uv == u32::from(Token::DIVIDER.raw())),
            "Elements splitter must emit 1px DIVIDER line"
        );
        let dot_count = idle_prims
            .iter()
            .filter(|p| {
                p.fill_token_or_uv == u32::from(Token::OUTLINE.raw())
                    && p.prim_type() == PrimType::RoundedRect
            })
            .count();
        assert_eq!(dot_count, 3, "Elements splitter must emit 3 grip dots");

        let (_, a11y) = idle_out
            .output
            .sub_a11y
            .iter()
            .find(|(k, _)| *k == key)
            .expect("Elements splitter Role::Splitter missing");
        assert_eq!(format!("{:?}", a11y.role), "Splitter");
        assert!(a11y.actions.iter().any(|a| format!("{a:?}") == "Increment"));
        assert!(a11y.actions.iter().any(|a| format!("{a:?}") == "Decrement"));

        let mut hovered = state.clone();
        hovered.hovered_key = Some(key);
        let hover_out = emit_devtools_panel(&snap, &hovered);
        assert_eq!(
            hover_out.output.primitives.len(),
            idle_out.output.primitives.len()
        );
        let hover_prims = find_divider_primitives_in_rect(&hover_out.output.primitives, rect);
        assert!(
            hover_prims
                .iter()
                .filter(|p| p.fill_token_or_uv == u32::from(Token::PRIMARY.raw()))
                .count()
                >= 4,
            "Elements splitter hover must highlight divider + 3 dots with PRIMARY"
        );
    }

    // 2. VRAM（宽屏左右分栏 + 窄屏上下分栏）
    for (panel_size, expect_vertical_bar) in [(900.0_f32, true), (420.0_f32, false)] {
        let mut state = DevToolsState::new();
        state.open = true;
        state.active_panel = DevToolsPanel::Vram;
        state.dock = DevToolsDockSide::Right;
        state.panel_size = panel_size;

        let idle_out = emit_devtools_panel(&snap, &state);
        let rect = idle_out.layout.splitter_rect;
        let key = devtools_splitter_handle_key();
        let hit = idle_out
            .output
            .sub_hits
            .iter()
            .find(|h| h.node == key)
            .expect("VRAM internal splitter hit missing");
        if expect_vertical_bar {
            assert!(approx_eq(rect.size.x, SPLIT_HANDLE));
            assert_eq!(hit.cursor, Some(CursorKind::ResizeEastWest));
        } else {
            assert!(approx_eq(rect.size.y, SPLIT_HANDLE));
            assert_eq!(hit.cursor, Some(CursorKind::ResizeNorthSouth));
        }
        let (_, a11y) = idle_out
            .output
            .sub_a11y
            .iter()
            .find(|(k, _)| *k == key)
            .expect("VRAM splitter Role::Splitter missing");
        assert_eq!(format!("{:?}", a11y.role), "Splitter");
        assert!(a11y.actions.iter().any(|a| format!("{a:?}") == "Increment"));
        assert!(a11y.actions.iter().any(|a| format!("{a:?}") == "Decrement"));
    }

    // 3. Frame（宽屏双分割条：左 Event/Canvas + 右 Canvas/Inspector）
    let mut frame_state = DevToolsState::new();
    frame_state.open = true;
    frame_state.active_panel = DevToolsPanel::Frame;
    frame_state.dock = DevToolsDockSide::Undocked;
    let frame_out = emit_devtools_panel(&snap, &frame_state);
    let fl = compute_frame_panel_layout(&frame_out.layout, &frame_state, false);
    for (key, rect) in [
        (devtools_frame_left_splitter_key(), fl.left_splitter_rect),
        (devtools_frame_right_splitter_key(), fl.right_splitter_rect),
    ] {
        assert!(
            approx_eq(rect.size.x, SPLIT_HANDLE),
            "Frame splitter thickness must be SPLIT_HANDLE (8.0), got {}",
            rect.size.x
        );
        let hit = frame_out
            .output
            .sub_hits
            .iter()
            .find(|h| h.node == key)
            .expect("Frame internal splitter hit missing");
        assert_eq!(hit.layer, DEBUG_LAYER);
        assert_eq!(hit.cursor, Some(CursorKind::ResizeEastWest));
        let (_, a11y) = frame_out
            .output
            .sub_a11y
            .iter()
            .find(|(k, _)| *k == key)
            .expect("Frame splitter Role::Splitter missing");
        assert_eq!(format!("{:?}", a11y.role), "Splitter");
        assert!(a11y.actions.iter().any(|a| format!("{a:?}") == "Increment"));
        assert!(a11y.actions.iter().any(|a| format!("{a:?}") == "Decrement"));
    }
}
