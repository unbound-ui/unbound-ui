// lang-allow: CJK i18n layout regression test fixtures

use unbound_devtools::{
    DEVTOOLS_PANEL_Z_BASE, DEVTOOLS_TOOLBAR_HEIGHT, DevToolsContextAction, DevToolsContextMenuItem,
    DevToolsContextMenuState, DevToolsDockSide, DevToolsPanel, DevToolsPanelOutput,
    DevToolsSnapshot, DevToolsState, DevToolsStrings, DevToolsWidgetAdapter, PerformanceSubView,
    devtools_console_clear_key, devtools_console_copy_all_key, devtools_console_search_box_key,
    devtools_context_menu_item_key, devtools_context_menu_key, devtools_dock_menu_key,
    devtools_panel_tab_key, devtools_perf_capture_frame_key, devtools_perf_record_key,
    devtools_perf_refresh_tlsf_key, devtools_pick_button_key, emit_devtools_panel,
    estimate_headless_text_width,
};
use unbound_gpu::{
    GpuMemoryLedger, GpuPrimitiveInstance, GpuVramInventorySnapshot, PrimFlags,
    TransientRingInventoryInfo, VramBudgetAvailability, VramBudgetSummary, VramStagingBreakdown,
};
use unbound_i18n::Locale;
use unbound_input::DEBUG_LAYER;
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;
use unbound_widgets::WidgetOutput;
use unbound_widgets::performance_monitor::{TelemetryMode, VramLedgerSnapshot};
use unbound_widgets::tooltip::TOOLTIP_LINE_HEIGHT;

fn find_hit_rect(emitted: &DevToolsPanelOutput, key: u64) -> Rect {
    emitted
        .output
        .sub_hits
        .iter()
        .find(|h| h.node == key)
        .map(|h| h.bounds)
        .unwrap_or_else(|| panic!("expected hit region for key {key:#x}"))
}

fn prim_matches_rect(prim: &GpuPrimitiveInstance, rect: Rect) -> bool {
    (prim.local_pos[0] - rect.origin.x).abs() < 1.5
        && (prim.local_pos[1] - rect.origin.y).abs() < 1.5
        && (prim.size[0] - rect.size.x).abs() < 1.5
        && (prim.size[1] - rect.size.y).abs() < 1.5
}

fn prim_has_direct_rgba(prim: &GpuPrimitiveInstance) -> bool {
    let (_, _, flags) = GpuPrimitiveInstance::unpack_type(prim.prim_type_and_flags);
    PrimFlags(flags).contains(PrimFlags::DIRECT_RGBA_FILL)
}

fn make_sw_vram_inventory() -> GpuVramInventorySnapshot {
    GpuVramInventorySnapshot {
        ledger: GpuMemoryLedger::default(),
        category_bytes: [0; 12],
        pipeline_internal_bytes: 512 * 1024,
        staging_breakdown: VramStagingBreakdown::default(),
        budget: VramBudgetSummary {
            tracked_total_bytes: 16 * 1024 * 1024,
            pipeline_internal_bytes: 512 * 1024,
            suballocator_slack_bytes: 0,
            driver_usage_bytes: Some(20 * 1024 * 1024),
            driver_budget_bytes: Some(512 * 1024 * 1024),
            uncategorized_delta_bytes: Some(4 * 1024 * 1024),
            is_software_rasterizer: true,
            availability: VramBudgetAvailability::Available,
        },
        transient_ring: TransientRingInventoryInfo::default(),
        resources: Vec::new(),
    }
}

#[test]
fn toolbar_height_is_constant_36px_across_all_four_panels_docked_and_undocked() {
    let snapshot = DevToolsSnapshot {
        viewport: Vec2::new(1280.0, 800.0),
        vram_inventory: Some(make_sw_vram_inventory()),
        ..Default::default()
    };

    let panels = [
        DevToolsPanel::Elements,
        DevToolsPanel::Console,
        DevToolsPanel::Performance,
        DevToolsPanel::Vram,
    ];
    for dock in DevToolsDockSide::ALL {
        for panel in panels {
            let mut state = DevToolsState::new();
            state.open = true;
            state.locale = Locale::ZhCn;
            state.dock = dock;
            state.active_panel = panel;

            let emitted = emit_devtools_panel(&snapshot, &state);
            assert!(
                (emitted.layout.toolbar_rect.size.y - DEVTOOLS_TOOLBAR_HEIGHT).abs() < 0.01,
                "panel {panel:?} in dock {dock:?} must keep constant toolbar height {DEVTOOLS_TOOLBAR_HEIGHT}px, got {}",
                emitted.layout.toolbar_rect.size.y
            );
            assert!(
                (DEVTOOLS_TOOLBAR_HEIGHT - 36.0).abs() < 0.01,
                "DEVTOOLS_TOOLBAR_HEIGHT must be 36.0"
            );

            let active_tab_rect = find_hit_rect(&emitted, devtools_panel_tab_key(panel));
            assert!(
                active_tab_rect.origin.y >= emitted.layout.toolbar_rect.origin.y - 0.5
                    && active_tab_rect.max().y <= emitted.layout.toolbar_rect.max().y + 0.5,
                "active tab {panel:?} ({active_tab_rect:?}) must lie inside 36px toolbar ({:?}) for dock={dock:?}",
                emitted.layout.toolbar_rect
            );
            let expect_all_visible =
                matches!(dock, DevToolsDockSide::Bottom | DevToolsDockSide::Undocked);
            for tab in panels {
                let maybe_rect = emitted
                    .output
                    .sub_hits
                    .iter()
                    .find(|h| h.node == devtools_panel_tab_key(tab))
                    .map(|h| h.bounds);
                if expect_all_visible {
                    let tab_rect = maybe_rect.unwrap_or_else(|| {
                        panic!(
                            "tab {tab:?} must be visible in wide dock {dock:?} for active={panel:?}"
                        )
                    });
                    assert!(
                        tab_rect.origin.y >= emitted.layout.toolbar_rect.origin.y - 0.5
                            && tab_rect.max().y <= emitted.layout.toolbar_rect.max().y + 0.5,
                        "tab {tab:?} ({tab_rect:?}) must lie inside 36px toolbar ({:?}) for active={panel:?} dock={dock:?}",
                        emitted.layout.toolbar_rect
                    );
                } else if let Some(tab_rect) = maybe_rect {
                    assert!(
                        tab_rect.origin.y >= emitted.layout.toolbar_rect.origin.y - 0.5
                            && tab_rect.max().y <= emitted.layout.toolbar_rect.max().y + 0.5,
                        "visible tab {tab:?} ({tab_rect:?}) must lie inside 36px toolbar ({:?}) for active={panel:?} dock={dock:?}",
                        emitted.layout.toolbar_rect
                    );
                }
            }
        }
    }
}

#[test]
fn console_tab_unread_badge_never_overlaps_cjk_label() {
    let mut snapshot = DevToolsSnapshot {
        viewport: Vec2::new(1280.0, 800.0),
        ..Default::default()
    };
    snapshot.console_stats.error_count = 12;
    snapshot.console_stats.unread_error_count = 12;

    for dock in [DevToolsDockSide::Right, DevToolsDockSide::Undocked] {
        let mut state = DevToolsState::new();
        state.open = true;
        state.locale = Locale::ZhCn;
        state.dock = dock;
        state.panel_size = 640.0;
        state.active_panel = DevToolsPanel::Elements;

        let emitted = emit_devtools_panel(&snapshot, &state);
        let console_tab = find_hit_rect(&emitted, devtools_panel_tab_key(DevToolsPanel::Console));
        let strings = &DevToolsStrings::for_locale(Locale::ZhCn);
        let label_w = estimate_headless_text_width(strings.panel_console, 11.5);
        let badge_w = (estimate_headless_text_width("12", 9.5) + 10.0).max(16.0);

        let badge_prim = emitted.output.primitives.iter().find(|p| {
            p.fill_token_or_uv == u32::from(Token::ERROR_SOFT.raw())
                && p.local_pos[0] >= console_tab.origin.x
                && p.local_pos[0] + p.size[0] <= console_tab.max().x + 0.5
                && p.local_pos[1] >= console_tab.origin.y
                && p.local_pos[1] + p.size[1] <= console_tab.max().y + 0.5
                && p.size[0] >= 14.0
        });

        let label_end_x = console_tab.origin.x + 8.0 + 12.0 + 4.0 + label_w;
        if let Some(badge_prim) = badge_prim {
            assert!(
                label_end_x + 4.0 <= badge_prim.local_pos[0],
                "dock={dock:?}: Console unread badge (x={}) must sit after 「{}」 label end (x={label_end_x}) with >=4px gap; tab={console_tab:?}, badge_w={badge_w}",
                badge_prim.local_pos[0],
                strings.panel_console
            );
        } else {
            assert_ne!(
                dock,
                DevToolsDockSide::Undocked,
                "Undocked wide toolbar must emit full native Badge pill for Console unread errors"
            );
            let has_degraded_dot = emitted.output.icons.iter().any(|cmd| {
                cmd.rect.origin.x >= console_tab.origin.x
                    && cmd.rect.max().x <= console_tab.max().x + 0.5
                    && cmd.rect.origin.y >= console_tab.origin.y
                    && cmd.rect.max().y <= console_tab.max().y + 0.5
                    && cmd.options.color == Token::ERROR
            }) || emitted.output.primitives.iter().any(|p| {
                p.fill_token_or_uv == u32::from(Token::ERROR.raw())
                    && p.local_pos[0] >= console_tab.origin.x
                    && p.local_pos[0] + p.size[0] <= console_tab.max().x + 0.5
            });
            assert!(
                has_degraded_dot,
                "dock={dock:?}: narrow Console tab must degrade unread badge to Token::ERROR dot when pill does not fit; tab={console_tab:?}"
            );
        }
    }
}

#[test]
fn performance_sub_toolbar_buttons_have_gap_no_overlap_no_right_clip_and_vertical_centering() {
    let snapshot = DevToolsSnapshot {
        viewport: Vec2::new(1280.0, 800.0),
        telemetry_mode: TelemetryMode::Live,
        ..Default::default()
    };

    let cases = [
        (DevToolsDockSide::Right, 620.0),
        (DevToolsDockSide::Bottom, 340.0),
        (DevToolsDockSide::Undocked, 900.0),
    ];

    for (dock, panel_size) in cases {
        let mut state = DevToolsState::new();
        state.open = true;
        state.locale = Locale::ZhCn;
        state.dock = dock;
        state.panel_size = panel_size;
        state.active_panel = DevToolsPanel::Performance;

        let emitted = emit_devtools_panel(&snapshot, &state);
        let panel_rect = emitted.layout.panel_rect;
        let bar_top = emitted.layout.toolbar_rect.max().y;
        let bar_bottom = bar_top + 32.0;
        let bar_center_y = (bar_top + bar_bottom) * 0.5;

        let record_rect = find_hit_rect(&emitted, devtools_perf_record_key());
        let capture_rect = find_hit_rect(&emitted, devtools_perf_capture_frame_key());
        let refresh_rect = find_hit_rect(&emitted, devtools_perf_refresh_tlsf_key());

        let mut buttons = [
            ("录制", record_rect),
            ("捕获单帧", capture_rect),
            ("刷新显存", refresh_rect),
        ];
        buttons.sort_by(|a, b| a.1.origin.x.total_cmp(&b.1.origin.x));

        for (name, rect) in &buttons {
            assert!(
                rect.max().x <= panel_rect.max().x - 2.0,
                "dock={dock:?}: Perf button 「{name}」 ({rect:?}) clipped past panel right edge {}",
                panel_rect.max().x
            );
            let btn_center_y = rect.origin.y + rect.size.y * 0.5;
            assert!(
                (btn_center_y - bar_center_y).abs() <= 1.0,
                "dock={dock:?}: Perf button 「{name}」 center_y={btn_center_y} not centered in sub-toolbar center_y={bar_center_y}"
            );
            let min_text_w = estimate_headless_text_width(name, 10.5);
            assert!(
                rect.size.x >= min_text_w + 20.0,
                "dock={dock:?}: Perf button 「{name}」 width {} too narrow for label width {min_text_w}",
                rect.size.x
            );
        }

        for pair in buttons.windows(2) {
            let (left_name, left_rect) = pair[0];
            let (right_name, right_rect) = pair[1];
            let gap = right_rect.origin.x - left_rect.max().x;
            assert!(
                gap >= 4.0,
                "dock={dock:?}: Perf buttons 「{left_name}」 and 「{right_name}」 must have >=4px gap, got {gap} ({left_rect:?} vs {right_rect:?})"
            );
        }
    }
}

#[test]
fn software_rasterizer_badge_has_no_cjk_overflow_in_perf_and_vram_panels() {
    let strings = &DevToolsStrings::for_locale(Locale::ZhCn);

    let vram_snapshot = DevToolsSnapshot {
        viewport: Vec2::new(1280.0, 800.0),
        vram_inventory: Some(make_sw_vram_inventory()),
        ..Default::default()
    };

    let mut vram_state = DevToolsState::new();
    vram_state.open = true;
    vram_state.locale = Locale::ZhCn;
    vram_state.dock = DevToolsDockSide::Undocked;
    vram_state.active_panel = DevToolsPanel::Vram;

    let vram_out = emit_devtools_panel(&vram_snapshot, &vram_state);
    let expected_vram_text_w = estimate_headless_text_width(strings.vram_sw_rasterizer_badge, 10.0);
    let vram_sw_pill = vram_out
        .output
        .primitives
        .iter()
        .find(|p| {
            p.fill_token_or_uv == u32::from(Token::WARNING_SOFT.raw())
                && p.size[0] >= expected_vram_text_w + 12.0
                && p.size[1] >= 14.0
                && p.size[1] <= 24.0
        })
        .expect("VRAM panel must emit native Warning Badge wide enough for 「软件光栅化」");
    assert!(
        vram_sw_pill.size[0] >= expected_vram_text_w + 12.0,
        "VRAM software rasterizer badge width {} must exceed text width {expected_vram_text_w} + padding",
        vram_sw_pill.size[0]
    );

    let perf_snapshot = DevToolsSnapshot {
        viewport: Vec2::new(1280.0, 800.0),
        vram_ledger: Some(VramLedgerSnapshot {
            is_software_rasterizer: true,
            ..VramLedgerSnapshot::default()
        }),
        ..Default::default()
    };

    let mut perf_state = DevToolsState::new();
    perf_state.open = true;
    perf_state.locale = Locale::ZhCn;
    perf_state.dock = DevToolsDockSide::Undocked;
    perf_state.active_panel = DevToolsPanel::Performance;
    perf_state.active_perf_view = PerformanceSubView::MemoryVram;

    let perf_out = emit_devtools_panel(&perf_snapshot, &perf_state);
    let perf_sw_pill = perf_out
        .output
        .primitives
        .iter()
        .find(|p| {
            p.fill_token_or_uv == u32::from(Token::WARNING_SOFT.raw())
                && p.size[0] >= 100.0
                && p.size[1] >= 16.0
                && p.size[1] <= 28.0
        })
        .expect("Performance Memory view must emit native Warning Badge for software rasterizer");
    assert!(
        perf_sw_pill.local_pos[0] + perf_sw_pill.size[0]
            <= perf_out.layout.panel_rect.max().x + 0.5,
        "Performance software rasterizer badge must stay inside panel bounds"
    );
}

#[test]
fn native_tooltip_wraps_long_text_and_stays_within_panel_bounds() {
    let mut target = WidgetOutput::default();
    let bounds = Rect::new(800.0, 0.0, 480.0, 600.0);
    let anchor = Rect::new(1240.0, 6.0, 28.0, 24.0);
    let long_tip =
        "切换几何违规红框叠层显示并高亮所有越界、零尺寸或重叠的布局节点（快捷键 Ctrl+Shift+V）";

    let mut adapter = DevToolsWidgetAdapter::headless(&mut target);
    let (bubble_rect, _entry, _tip_fp) = adapter
        .emit_tooltip_wrapped(
            0xDEAD_7001_0000_00F0,
            devtools_pick_button_key(),
            anchor,
            bounds,
            long_tip,
            DEVTOOLS_PANEL_Z_BASE + 80,
            |_line, _rect, _fs, _w, _ax, _ay| Vec::new(),
        )
        .expect("long tooltip must emit wrapped bubble");

    assert!(
        bubble_rect.origin.x >= bounds.origin.x - 0.5
            && bubble_rect.max().x <= bounds.max().x + 0.5
            && bubble_rect.origin.y >= bounds.origin.y - 0.5
            && bubble_rect.max().y <= bounds.max().y + 0.5,
        "wrapped tooltip ({bubble_rect:?}) must stay strictly inside panel bounds ({bounds:?})"
    );
    assert!(
        bubble_rect.size.y > TOOLTIP_LINE_HEIGHT * 1.8,
        "long CJK tooltip must wrap onto multiple lines; got height {}",
        bubble_rect.size.y
    );
    assert!(
        target.sub_hits.is_empty() && target.hit.is_none(),
        "tooltip must never steal hit regions"
    );
}

#[test]
fn dropdown_and_context_menu_use_opaque_overlay_bg_without_unresolved_surfaces() {
    let snapshot = DevToolsSnapshot {
        viewport: Vec2::new(1280.0, 800.0),
        ..Default::default()
    };

    let mut state = DevToolsState::new();
    state.open = true;
    state.locale = Locale::ZhCn;
    state.dock = DevToolsDockSide::Right;
    state.dock_menu_open = true;

    let emitted = emit_devtools_panel(&snapshot, &state);
    assert!(
        emitted.output.surfaces.is_empty(),
        "all declarative SurfaceChrome must be materialized into opaque primitives"
    );
    let menu_rect = find_hit_rect(&emitted, devtools_dock_menu_key());
    let menu_bg = emitted
        .output
        .primitives
        .iter()
        .find(|p| prim_matches_rect(p, menu_rect))
        .expect("dock dropdown must emit opaque background primitive");
    assert!(!prim_has_direct_rgba(menu_bg));
    assert_eq!(
        menu_bg.fill_token_or_uv,
        u32::from(Token::ACRYLIC_FALLBACK.raw())
    );
    assert!(
        (menu_bg.opacity() - 1.0).abs() < 0.01,
        "dropdown background must degrade to opaque Solid ACRYLIC_FALLBACK when supports_backdrop is false, got {}",
        menu_bg.opacity()
    );

    for panel in [DevToolsPanel::Elements, DevToolsPanel::Console] {
        let mut ctx_state = DevToolsState::new();
        ctx_state.open = true;
        ctx_state.locale = Locale::ZhCn;
        ctx_state.dock = DevToolsDockSide::Right;
        ctx_state.active_panel = panel;
        ctx_state.context_menu = DevToolsContextMenuState {
            open: true,
            anchor: Vec2::new(920.0, 180.0),
            target: None,
            items: vec![
                DevToolsContextMenuItem {
                    action: DevToolsContextAction::CopyNodeKey,
                    label: "复制节点键".to_owned(),
                    enabled: true,
                    separator_before: false,
                    submenu: Vec::new(),
                },
                DevToolsContextMenuItem {
                    action: DevToolsContextAction::CopyTreePath,
                    label: "滚动到可视区".to_owned(),
                    enabled: true,
                    separator_before: true,
                    submenu: Vec::new(),
                },
            ],
            hovered_index: Some(0),
            menu_rect: Rect::ZERO,
            item_rects: Vec::new(),
            ..DevToolsContextMenuState::default()
        };

        let ctx_out = emit_devtools_panel(&snapshot, &ctx_state);
        assert!(
            ctx_out.output.surfaces.is_empty(),
            "panel={panel:?}: context menu must materialize all surfaces"
        );
        let ctx_rect = find_hit_rect(&ctx_out, devtools_context_menu_key());
        let ctx_bg = ctx_out
            .output
            .primitives
            .iter()
            .find(|p| prim_matches_rect(p, ctx_rect))
            .expect("context menu must emit opaque background primitive");
        assert_eq!(
            ctx_bg.fill_token_or_uv,
            u32::from(Token::ACRYLIC_FALLBACK.raw())
        );
        assert!((ctx_bg.opacity() - 1.0).abs() < 0.01);

        let item0 = ctx_out
            .output
            .sub_hits
            .iter()
            .find(|h| h.node == devtools_context_menu_item_key(0))
            .expect("context menu item 0 hit must exist");
        assert_eq!(item0.layer, DEBUG_LAYER);
    }
}

#[test]
fn console_panel_emits_native_controls_in_docked_and_undocked_modes() {
    let snapshot = DevToolsSnapshot {
        viewport: Vec2::new(1280.0, 800.0),
        ..Default::default()
    };

    for dock in [DevToolsDockSide::Bottom, DevToolsDockSide::Undocked] {
        let mut state = DevToolsState::new();
        state.open = true;
        state.locale = Locale::ZhCn;
        state.dock = dock;
        state.active_panel = DevToolsPanel::Console;

        let emitted = emit_devtools_panel(&snapshot, &state);
        assert!(emitted.output.surfaces.is_empty());

        for key in [
            devtools_console_clear_key(),
            devtools_console_copy_all_key(),
            devtools_console_search_box_key(),
        ] {
            let hit = emitted
                .output
                .sub_hits
                .iter()
                .find(|h| h.node == key)
                .unwrap_or_else(|| panic!("dock={dock:?}: missing Console control hit {key:#x}"));
            assert_eq!(hit.layer, DEBUG_LAYER);
        }
    }
}
