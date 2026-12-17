//! Issue #1499 集成测试：共享 `TextureInspector` + F12 顶层 `Frame` 面板与三档响应式布局。

use unbound_devtools::{
    DEVTOOLS_FRAME_SEARCH_FOCUS_ID, DevToolsAction, DevToolsContextAction, DevToolsDockSide,
    DevToolsHitTarget, DevToolsLocale, DevToolsNodeItem, DevToolsPanel, DevToolsPickMode,
    DevToolsSnapshot, DevToolsState, DevToolsVramCategory, FrameHistorySummary, FrameInspectorTab,
    FrameLayoutTier, FrameNarrowDrawerTab, PerformanceSubView, TextureInspectorCaps,
    TextureInspectorState, VramSelection, decode_devtools_key, devtools_frame_capture_inspect_key,
    devtools_frame_capture_timing_key, devtools_frame_compare_handle_key,
    devtools_frame_compare_toggle_key, devtools_frame_depth_remap_key,
    devtools_frame_diag_mode_key, devtools_frame_event_row_key, devtools_frame_events_scroll_key,
    devtools_frame_hdr_tonemap_key, devtools_frame_inspector_scroll_key,
    devtools_frame_pick_pixel_key, emit_devtools_panel,
};
use unbound_gpu::device::VramBudgetAvailability;
use unbound_gpu::{
    CaptureMode, DiagnosticSurface, DiagnosticViewMode, DualLayerEpoch, GpuMemoryLedger,
    GpuMetricAvailability, GpuVramInventorySnapshot, HdrToneMapOp, PassEventKind, PassEventNode,
    PixelHistoryEntry, PixelHistoryKind, RenderFrameCapture, RtAnchorKind, RtSnapshotMeta,
    StaleResourceWarning, TransientRingInventoryInfo, VramBudgetSummary, VramCategory,
    VramResourceKind, VramResourceSummary, VramStagingBreakdown,
};
use unbound_math::{Rect, Vec2};
use unbound_widgets::ScrollPersistence;

fn make_sample_capture(frame_index: u64) -> RenderFrameCapture {
    let mut cap = RenderFrameCapture::unavailable(
        CaptureMode::Inspect,
        frame_index,
        DualLayerEpoch {
            device_epoch: 1,
            surface_epoch: 1,
        },
        (1920, 1080),
    );
    cap.gpu_timing_availability = GpuMetricAvailability::Available;
    cap.total_gpu_ms = Some(4.2);
    cap.timestamps_truncated = true;
    cap.viewport_resized_since_capture = true;
    cap.rt_budget_truncated = true;
    cap.stale_resources = vec![StaleResourceWarning {
        resource_label: "glyph-atlas-0".to_owned(),
        captured_generation: 1,
        current_generation: Some(2),
    }];
    cap.events = vec![
        PassEventNode {
            event_id: 1,
            parent_id: None,
            name: "Frame Root".to_owned(),
            kind: PassEventKind::FrameRoot,
            start_mark: Some(0),
            end_mark: Some(5),
            gpu_ms: Some(4.2),
            primitive_start: 0,
            primitive_count: 120,
            indirect: None,
            rt_snapshot_indices: vec![],
        },
        PassEventNode {
            event_id: 2,
            parent_id: Some(1),
            name: "UI Pass #0".to_owned(),
            kind: PassEventKind::UiPass {
                pass_index: 0,
                min_z: 0,
                max_z: 100,
            },
            start_mark: Some(1),
            end_mark: Some(2),
            gpu_ms: Some(2.1),
            primitive_start: 0,
            primitive_count: 80,
            indirect: None,
            rt_snapshot_indices: vec![0],
        },
        PassEventNode {
            event_id: 3,
            parent_id: Some(1),
            name: "Backdrop Composite".to_owned(),
            kind: PassEventKind::BackdropComposite { split_z: 50 },
            start_mark: Some(3),
            end_mark: Some(4),
            gpu_ms: Some(1.4),
            primitive_start: 80,
            primitive_count: 40,
            indirect: None,
            rt_snapshot_indices: vec![1],
        },
    ];
    cap.rt_snapshots = vec![
        RtSnapshotMeta {
            anchor: RtAnchorKind::FinalColor,
            event_id: 2,
            width: 1920,
            height: 1080,
            format: unbound_gpu::vk::Format::R8G8B8A8_SRGB,
            is_depth: false,
            allocation_bytes: 1920 * 1080 * 4,
        },
        RtSnapshotMeta {
            anchor: RtAnchorKind::FinalColor,
            event_id: 3,
            width: 1920,
            height: 1080,
            format: unbound_gpu::vk::Format::D32_SFLOAT,
            is_depth: true,
            allocation_bytes: 1920 * 1080 * 4,
        },
    ];
    cap
}

fn make_frame_snapshot(viewport: Vec2) -> DevToolsSnapshot {
    DevToolsSnapshot {
        viewport,
        active_frame_capture: Some(make_sample_capture(42)),
        frame_history: vec![
            FrameHistorySummary {
                capture_id: 1,
                frame_index: 41,
                mode: CaptureMode::TimingOnly,
                viewport_extent: (1920, 1080),
                total_gpu_ms: Some(3.8),
                pinned: false,
            },
            FrameHistorySummary {
                capture_id: 2,
                frame_index: 42,
                mode: CaptureMode::Inspect,
                viewport_extent: (1920, 1080),
                total_gpu_ms: Some(4.2),
                pinned: true,
            },
        ],
        active_pixel_history: vec![PixelHistoryEntry {
            event_id: 2,
            kind: PixelHistoryKind::UiPrimitive {
                primitive_index: 7,
                node_id: Some(9001),
                prim_type: 1,
                blend_mode: 0,
                passed: true,
                reject_reason: None,
            },
            before_rgba: [0.0, 0.0, 0.0, 1.0],
            after_rgba: [0.2, 0.4, 0.8, 1.0],
        }],
        ..DevToolsSnapshot::default()
    }
}

#[test]
fn top_tabs_include_frame_and_perf_drops_frame_capture_subview() {
    assert_eq!(DevToolsPanel::ALL.len(), 5);
    assert_eq!(
        DevToolsPanel::ALL,
        [
            DevToolsPanel::Elements,
            DevToolsPanel::Console,
            DevToolsPanel::Performance,
            DevToolsPanel::Frame,
            DevToolsPanel::Vram,
        ]
    );
    assert_eq!(
        PerformanceSubView::ALL,
        [PerformanceSubView::Timeline, PerformanceSubView::MemoryVram,]
    );
    assert_ne!(DEVTOOLS_FRAME_SEARCH_FOCUS_ID.raw(), 0);
}

#[test]
fn responsive_three_tier_breakpoints_and_ephemeral_scroll_areas() {
    for (panel_w, expected_tier) in [
        (1100.0, FrameLayoutTier::Wide),
        (760.0, FrameLayoutTier::Medium),
        (520.0, FrameLayoutTier::Narrow),
        (380.0, FrameLayoutTier::Narrow),
    ] {
        let viewport = Vec2::new(panel_w, 720.0);
        let snap = make_frame_snapshot(viewport);
        let mut state = DevToolsState::new();
        state.open = true;
        state.dock = DevToolsDockSide::Undocked;
        state.active_panel = DevToolsPanel::Frame;
        state.frame.selected_event_id = Some(2);
        state.frame.selected_rt_snapshot = Some(0);

        let panel_out = emit_devtools_panel(&snap, &state);
        let frame_layout = panel_out
            .frame_layout
            .expect("Frame panel must produce frame_layout");
        assert_eq!(frame_layout.tier, Some(expected_tier));

        // 裁剪全部走 out.clips，且至少注册事件与画布裁剪节点。
        assert!(
            !panel_out.output.clips.is_empty(),
            "Frame panel clips must be populated"
        );

        // ADR-0062：Frame 面板滚动容器显式使用 ScrollPersistence::Ephemeral。
        for area in &panel_out.output.scroll_areas {
            if area.id == devtools_frame_events_scroll_key()
                || area.id == devtools_frame_inspector_scroll_key()
            {
                assert_eq!(area.persistence, ScrollPersistence::Ephemeral);
            }
        }
        assert!(panel_out.frame_events_content_height >= 0.0);
        assert!(panel_out.frame_inspector_content_height >= 0.0);

        // 窄屏下应支持底部 4 抽屉切换且保留顶部步进条与中间画布。
        if expected_tier == FrameLayoutTier::Narrow {
            assert!(frame_layout.stepper_rect.size.y > 0.0);
            assert!(frame_layout.canvas_pane_rect.size.y > 0.0);
            assert!(frame_layout.inspector_tab_bar_rect.size.y > 0.0);
        }
    }
}

#[test]
fn narrow_drawer_tabs_and_channel_dropdown_below_420px() {
    let viewport = Vec2::new(390.0, 720.0);
    let snap = make_frame_snapshot(viewport);
    let mut state = DevToolsState::new();
    state.open = true;
    state.dock = DevToolsDockSide::Undocked;
    state.active_panel = DevToolsPanel::Frame;
    state.frame.selected_event_id = Some(2);
    state.frame.selected_rt_snapshot = Some(0);

    for drawer in FrameNarrowDrawerTab::ALL {
        state.apply_action(DevToolsAction::FrameSelectNarrowTab(drawer), viewport);
        assert_eq!(state.frame.narrow_drawer_tab, drawer);
        let out = emit_devtools_panel(&snap, &state);
        assert_eq!(
            out.frame_layout.unwrap().tier,
            Some(FrameLayoutTier::Narrow)
        );
    }
}

#[test]
fn shared_texture_inspector_caps_vram_zero_regression_and_frame_dual_slot() {
    // 1. 验证能力位边界：VRAM 关闭 Frame 专属能力，Frame 全量开启。
    const {
        assert!(!TextureInspectorCaps::VRAM.depth_remap);
        assert!(!TextureInspectorCaps::VRAM.hdr_tonemap);
        assert!(!TextureInspectorCaps::VRAM.compare_wipe);
        assert!(!TextureInspectorCaps::VRAM.diagnostic_view);
        assert!(!TextureInspectorCaps::VRAM.pixel_crosshair);
        assert!(TextureInspectorCaps::VRAM.overlay_bounds);

        assert!(TextureInspectorCaps::FRAME.depth_remap);
        assert!(TextureInspectorCaps::FRAME.hdr_tonemap);
        assert!(TextureInspectorCaps::FRAME.compare_wipe);
        assert!(TextureInspectorCaps::FRAME.diagnostic_view);
        assert!(TextureInspectorCaps::FRAME.pixel_crosshair);
    }

    // 2. VRAM 面板复用共享检视器后仍可产出单槽预览绑定。
    let viewport = Vec2::new(1080.0, 720.0);
    let mut category_bytes = [0u64; 12];
    category_bytes[VramCategory::ImageAtlas.index()] = 1024 * 1024;
    let vram_snap = DevToolsSnapshot {
        viewport,
        vram_inventory: Some(GpuVramInventorySnapshot {
            ledger: GpuMemoryLedger::default(),
            category_bytes,
            pipeline_internal_bytes: 0,
            staging_breakdown: VramStagingBreakdown::default(),
            budget: VramBudgetSummary {
                tracked_total_bytes: 1024 * 1024,
                pipeline_internal_bytes: 0,
                driver_usage_bytes: None,
                driver_budget_bytes: None,
                uncategorized_delta_bytes: None,
                is_software_rasterizer: false,
                availability: VramBudgetAvailability::Available,
            },
            transient_ring: TransientRingInventoryInfo::default(),
            resources: vec![VramResourceSummary {
                id: 77,
                kind: VramResourceKind::ImageAtlasPage,
                category: VramCategory::ImageAtlas,
                debug_label: Some("Atlas0".to_owned()),
                format: "RGBA8_UNORM".to_owned(),
                width: 512,
                height: 512,
                allocation_bytes: 1024 * 1024,
                estimated_bytes: 1024 * 1024,
                is_estimated_only: false,
                bindless_slot: Some(3),
                layer_index: None,
                occupancy_ratio: Some(0.5),
                sub_item_count: 0,
                previewable: true,
                unsampleable_reason: None,
                generation: 1,
            }],
        }),
        ..DevToolsSnapshot::default()
    };
    let mut vram_state = DevToolsState::new();
    vram_state.open = true;
    vram_state.dock = DevToolsDockSide::Undocked;
    vram_state.active_panel = DevToolsPanel::Vram;
    vram_state.apply_action(DevToolsAction::VramSelectResource(77), viewport);
    let vram_out = emit_devtools_panel(&vram_snap, &vram_state);
    assert!(vram_out.preview_slots[0].is_some());
    assert!(vram_out.preview_slots[1].is_none());

    // 3. Frame 面板开启卷帘对比后，同时输出双预览槽位与双图元索引。
    let frame_snap = make_frame_snapshot(viewport);
    let mut frame_state = DevToolsState::new();
    frame_state.open = true;
    frame_state.dock = DevToolsDockSide::Undocked;
    frame_state.active_panel = DevToolsPanel::Frame;
    frame_state.frame.selected_event_id = Some(2);
    frame_state.frame.selected_rt_snapshot = Some(0);
    frame_state.frame.texture.compare_enabled = true;
    frame_state.frame.texture.compare_wipe = 0.5;
    let frame_out = emit_devtools_panel(&frame_snap, &frame_state);
    assert!(frame_out.preview_slots[0].is_some());
    assert!(frame_out.preview_slots[1].is_some());
    assert!(frame_out.preview_primitive_indices[0].is_some());
    assert!(frame_out.preview_primitive_indices[1].is_some());
}

#[test]
fn pick_mode_mutual_exclusion_and_texture_actions() {
    let viewport = Vec2::new(1280.0, 720.0);
    let mut state = DevToolsState::new();
    assert_eq!(state.pick_mode, DevToolsPickMode::Off);

    state.apply_action(DevToolsAction::TogglePick, viewport);
    assert_eq!(state.pick_mode, DevToolsPickMode::Element);

    state.apply_action(DevToolsAction::TogglePixelPick, viewport);
    assert_eq!(state.pick_mode, DevToolsPickMode::Pixel);
    assert_eq!(state.active_panel, DevToolsPanel::Frame);

    state.apply_action(DevToolsAction::TogglePick, viewport);
    assert_eq!(state.pick_mode, DevToolsPickMode::Element);

    state.apply_action(DevToolsAction::TogglePick, viewport);
    assert_eq!(state.pick_mode, DevToolsPickMode::Off);

    // 深度重映射、HDR ToneMap、6 诊断视图与双作用面切换。
    state.apply_action(DevToolsAction::FrameTexToggleDepthRemap, viewport);
    assert!(state.frame.texture.depth_range_enabled);

    state.apply_action(DevToolsAction::FrameTexCycleHdrToneMap, viewport);
    assert!(state.frame.texture.hdr_enabled);
    assert_eq!(state.frame.texture.tone_map, HdrToneMapOp::AcesFilmic);

    state.apply_action(DevToolsAction::FrameTexCycleDiagnosticMode, viewport);
    assert_eq!(
        state.frame.texture.diagnostic_mode,
        DiagnosticViewMode::Overdraw
    );
    state.apply_action(DevToolsAction::FrameTexToggleDiagnosticSurface, viewport);
    assert_eq!(
        state.frame.texture.diagnostic_surface,
        DiagnosticSurface::LiveViewport
    );

    let params = TextureInspectorState::new().to_gpu_inspector_params(true, false);
    assert_eq!(std::mem::size_of_val(&params), 64);
}

#[test]
fn cross_panel_jump_actions_and_context_menu_locate_in_frame() {
    let viewport = Vec2::new(1280.0, 720.0);
    let mut state = DevToolsState::new();

    // Performance -> Frame 快捷入口。
    state.active_panel = DevToolsPanel::Performance;
    state.apply_action(DevToolsAction::TriggerFrameCapture, viewport);
    assert_eq!(state.active_panel, DevToolsPanel::Frame);

    // Frame -> VRAM 定向资源聚焦。
    state.apply_action(
        DevToolsAction::OpenVramInspector {
            focus_category: Some(DevToolsVramCategory::ImageAtlas),
            focus_resource_id: Some(77),
        },
        viewport,
    );
    assert_eq!(state.active_panel, DevToolsPanel::Vram);
    assert_eq!(
        state.vram.category_filter,
        Some(DevToolsVramCategory::ImageAtlas)
    );
    assert_eq!(state.vram.selection, Some(VramSelection::Resource(77)));

    // Elements 右键菜单 Locate in Frame 跳转。
    let snap = DevToolsSnapshot {
        viewport,
        nodes: vec![DevToolsNodeItem {
            key: 555,
            parent_key: None,
            depth: 0,
            has_children: false,
            tag: "Button".to_owned(),
            label: "OK".to_owned(),
            semantic_id: None,
            display_name: None,
            tree_path: "Root > Button".to_owned(),
            world_rect: Rect::new(10.0, 10.0, 80.0, 30.0),
            clip_rect: None,
            primitive_count: 2,
            has_violation: false,
            is_hidden: false,
            is_portal: false,
            exploded_layer: 0,
            z_band: unbound_devtools::ExplodedZBand::default(),
        }],
        ..DevToolsSnapshot::default()
    };
    state.open_tree_context_menu(&snap, 0, Vec2::new(20.0, 20.0));
    assert!(
        state
            .context_menu
            .items
            .iter()
            .any(|item| item.action == DevToolsContextAction::LocateInFrame)
    );

    state.apply_action(DevToolsAction::LocateNodeInFrame(555), viewport);
    assert_eq!(state.active_panel, DevToolsPanel::Frame);
    assert_eq!(state.frame.active_tab, FrameInspectorTab::Pipeline);
    assert_eq!(state.selected_key, Some(555));
}

#[test]
fn frame_hit_key_encode_decode_roundtrip_and_i18n_locales() {
    assert_eq!(
        decode_devtools_key(devtools_frame_capture_inspect_key()),
        Some(DevToolsHitTarget::FrameCaptureInspectButton)
    );
    assert_eq!(
        decode_devtools_key(devtools_frame_capture_timing_key()),
        Some(DevToolsHitTarget::FrameCaptureTimingButton)
    );
    assert_eq!(
        decode_devtools_key(devtools_frame_pick_pixel_key()),
        Some(DevToolsHitTarget::FramePickPixelButton)
    );
    assert_eq!(
        decode_devtools_key(devtools_frame_event_row_key(19)),
        Some(DevToolsHitTarget::FrameEventRow(19))
    );
    assert_eq!(
        decode_devtools_key(devtools_frame_depth_remap_key()),
        Some(DevToolsHitTarget::FrameTexDepthRemapToggle)
    );
    assert_eq!(
        decode_devtools_key(devtools_frame_hdr_tonemap_key()),
        Some(DevToolsHitTarget::FrameTexHdrToneMapButton)
    );
    assert_eq!(
        decode_devtools_key(devtools_frame_compare_toggle_key()),
        Some(DevToolsHitTarget::FrameTexCompareToggle)
    );
    assert_eq!(
        decode_devtools_key(devtools_frame_compare_handle_key()),
        Some(DevToolsHitTarget::FrameTexCompareHandle)
    );
    assert_eq!(
        decode_devtools_key(devtools_frame_diag_mode_key()),
        Some(DevToolsHitTarget::FrameTexDiagnosticModeButton)
    );

    // 验证 en-US 与 zh-CN 双语发射均无 panic。
    let viewport = Vec2::new(1024.0, 720.0);
    let snap = make_frame_snapshot(viewport);
    for locale in [DevToolsLocale::EnUs, DevToolsLocale::ZhCn] {
        let mut state = DevToolsState::new();
        state.open = true;
        state.locale = locale;
        state.dock = DevToolsDockSide::Undocked;
        state.active_panel = DevToolsPanel::Frame;
        let out = emit_devtools_panel(&snap, &state);
        assert!(out.frame_layout.is_some());
    }
}

#[test]
fn wipe_compare_resolution_mismatch_badge_same_vs_different_rt() {
    let viewport = Vec2::new(1280.0, 720.0);

    // 1. 同分辨率（1920×1080 vs 1920×1080）：开启卷帘对比后不显示角标。
    let same_snap = make_frame_snapshot(viewport);
    let mut state = DevToolsState::new();
    state.open = true;
    state.dock = DevToolsDockSide::Undocked;
    state.active_panel = DevToolsPanel::Frame;
    state.frame.selected_event_id = Some(2);
    state.frame.selected_rt_snapshot = Some(0);
    state.frame.texture.compare_enabled = true;
    state.frame.texture.compare_wipe = 0.5;

    let same_out = emit_devtools_panel(&same_snap, &state);
    let same_layout = same_out.frame_layout.expect("frame_layout expected");
    assert!(same_layout.compare_res_mismatch_badge_rect.is_none());
    assert!(same_layout.compare_res_mismatch_badge_text.is_none());

    // 2. 异分辨率（1440×900 vs 720×450）：在 en-US 与 zh-CN 下均显示对应分辨率差异角标。
    let mut diff_snap = make_frame_snapshot(viewport);
    if let Some(cap) = diff_snap.active_frame_capture.as_mut() {
        cap.rt_snapshots[0].width = 1440;
        cap.rt_snapshots[0].height = 900;
        cap.rt_snapshots[1].width = 720;
        cap.rt_snapshots[1].height = 450;
    }

    for locale in [DevToolsLocale::EnUs, DevToolsLocale::ZhCn] {
        state.locale = locale;
        let diff_out = emit_devtools_panel(&diff_snap, &state);
        let diff_layout = diff_out.frame_layout.expect("frame_layout expected");
        let badge_rect = diff_layout
            .compare_res_mismatch_badge_rect
            .expect("mismatched RT resolutions must display corner badge");
        let badge_text = diff_layout
            .compare_res_mismatch_badge_text
            .as_deref()
            .expect("mismatched RT resolutions must populate badge text");
        assert!(badge_text.contains("1440×900"));
        assert!(badge_text.contains("720×450"));
        assert!(badge_rect.origin.x >= diff_layout.canvas_pane_rect.origin.x);
        assert!(badge_rect.max().x <= diff_layout.canvas_pane_rect.max().x);
        assert!(badge_rect.origin.y >= diff_layout.canvas_pane_rect.origin.y);
        assert!(badge_rect.max().y <= diff_layout.canvas_pane_rect.max().y);
    }
}

#[test]
fn frame_event_replay_routing_and_empty_state_hints_1861() {
    let viewport = Vec2::new(1280.0, 720.0);
    let snap = make_frame_snapshot(viewport);
    let mut state = DevToolsState::new();
    state.open = true;
    state.dock = DevToolsDockSide::Undocked;
    state.active_panel = DevToolsPanel::Frame;
    state.frame.selected_event_id = Some(2);
    state.frame.selected_rt_snapshot = None;

    // 1. 选中事件且未钉选 RT 时优先路由到 ReplayedTarget（支持 Before/After 切换）
    let (src_a, _) = unbound_devtools::resolve_frame_texture_source(&snap, &state);
    assert!(matches!(
        src_a,
        Some(unbound_devtools::TextureInspectorSource::ReplayedTarget { event_id: 2, .. })
    ));
    assert!(!state.frame.replay_before_event);

    state.apply_action(DevToolsAction::FrameToggleReplayStage, viewport);
    assert!(state.frame.replay_before_event);

    // 2. 在 Resources 中显式钉选 RtSnapshot 时路由到 CapturedRt；再次点击事件时解除钉选并恢复 ReplayedTarget
    state.apply_action(DevToolsAction::FrameSelectRtSnapshot(0), viewport);
    let (src_a_pinned, _) = unbound_devtools::resolve_frame_texture_source(&snap, &state);
    assert!(matches!(
        src_a_pinned,
        Some(unbound_devtools::TextureInspectorSource::CapturedRt {
            snapshot_index: 0,
            ..
        })
    ));

    state.apply_action(DevToolsAction::FrameSelectEvent(3), viewport);
    assert_eq!(state.frame.selected_rt_snapshot, None);
    let (src_a_before_ev3, _) = unbound_devtools::resolve_frame_texture_source(&snap, &state);
    assert!(matches!(
        src_a_before_ev3,
        Some(unbound_devtools::TextureInspectorSource::ReplayedTarget { event_id: 2, .. })
    ));
    state.apply_action(DevToolsAction::FrameToggleReplayStage, viewport);
    let (src_a_after_ev3, _) = unbound_devtools::resolve_frame_texture_source(&snap, &state);
    assert!(matches!(
        src_a_after_ev3,
        Some(unbound_devtools::TextureInspectorSource::ReplayedTarget { event_id: 3, .. })
    ));

    // 3. cap.events.is_empty() 时在双语下均渲染明确的空状态提示（禁止留白）
    let mut empty_snap = make_frame_snapshot(viewport);
    if let Some(cap) = empty_snap.active_frame_capture.as_mut() {
        cap.events.clear();
    }
    for locale in [DevToolsLocale::EnUs, DevToolsLocale::ZhCn] {
        state.locale = locale;
        let strings = unbound_devtools::DevToolsStrings::for_locale(locale);
        let out = emit_devtools_panel(&empty_snap, &state);
        let texts: Vec<&str> = out
            .selectable_spans
            .iter()
            .map(|s| s.text.as_str())
            .collect();
        assert!(
            texts
                .iter()
                .any(|t| t.contains(strings.frame_events_empty_hint)),
            "empty events pane must render localized hint for {locale:?}"
        );
    }
}

#[test]
fn frame_compare_slot_b_and_full_tex_rect_1861() {
    let viewport = Vec2::new(1280.0, 720.0);
    let snap = make_frame_snapshot(viewport);
    let mut state = DevToolsState::new();
    state.open = true;
    state.dock = DevToolsDockSide::Undocked;
    state.active_panel = DevToolsPanel::Frame;
    state.frame.selected_event_id = Some(3);
    state.frame.texture.compare_enabled = true;

    let strings = unbound_devtools::DevToolsStrings::for_locale(DevToolsLocale::EnUs);
    let options = unbound_devtools::build_compare_slot_b_options(&snap, &state, strings);
    assert!(options.len() >= 4);

    // 切换至 PreviousEvent / RtSnapshot / HistoryCapture
    state.apply_action(
        DevToolsAction::FrameSetCompareTargetB(unbound_devtools::FrameCompareTarget::PreviousEvent),
        viewport,
    );
    let (_, b_prev) = unbound_devtools::resolve_frame_texture_source(&snap, &state);
    assert!(matches!(
        b_prev,
        Some(unbound_devtools::TextureInspectorSource::ReplayedTarget { event_id: 2, .. })
    ));

    state.apply_action(
        DevToolsAction::FrameSetCompareTargetB(unbound_devtools::FrameCompareTarget::RtSnapshot(1)),
        viewport,
    );
    let (_, b_rt) = unbound_devtools::resolve_frame_texture_source(&snap, &state);
    assert!(matches!(
        b_rt,
        Some(unbound_devtools::TextureInspectorSource::CapturedRt {
            snapshot_index: 1,
            ..
        })
    ));

    state.apply_action(
        DevToolsAction::FrameSetCompareTargetB(
            unbound_devtools::FrameCompareTarget::HistoryCapture(1),
        ),
        viewport,
    );
    let (_, b_hist) = unbound_devtools::resolve_frame_texture_source(&snap, &state);
    assert!(matches!(
        b_hist,
        Some(unbound_devtools::TextureInspectorSource::CapturedRt { capture_id: 1, .. })
    ));

    // full_tex_rect 必须非零并位于 canvas_pane_rect 内，供宿主归一化 compare_wipe
    let out = emit_devtools_panel(&snap, &state);
    let layout = out.frame_layout.expect("frame_layout expected");
    assert!(layout.full_tex_rect.size.x > 10.0);
    assert!(layout.full_tex_rect.size.y > 10.0);
    assert!(layout.full_tex_rect.origin.x >= layout.canvas_pane_rect.origin.x);
    assert!(layout.full_tex_rect.max().x <= layout.canvas_pane_rect.max().x);
}

#[test]
fn frame_narrow_toolbar_overflow_and_param_strips_and_diag_label_1861() {
    // 1. 窄屏下将溢出工具收入更多菜单（严禁静默跳过 diagnostic_mode / export_png）
    let narrow_viewport = Vec2::new(640.0, 720.0);
    let snap = make_frame_snapshot(narrow_viewport);
    let mut state = DevToolsState::new();
    state.open = true;
    state.dock = DevToolsDockSide::Undocked;
    state.active_panel = DevToolsPanel::Frame;
    state.frame.texture.more_menu_open = true;
    state.frame.texture.depth_range_enabled = true;
    state.frame.texture.hdr_enabled = true;
    state.frame.texture.compare_enabled = true;

    let out = emit_devtools_panel(&snap, &state);
    let texts: Vec<&str> = out
        .selectable_spans
        .iter()
        .map(|s| s.text.as_str())
        .collect();
    let en = unbound_devtools::DevToolsStrings::for_locale(DevToolsLocale::EnUs);
    let zh = unbound_devtools::DevToolsStrings::for_locale(DevToolsLocale::ZhCn);

    // 确认诊断表面开关文案已消除“冻结画面”歧义
    assert!(!en.tex_diag_surface_frozen.contains("Frozen"));
    assert_ne!(zh.tex_diag_surface_frozen, zh.tex_diag_surface_live);
    let hit_targets: Vec<DevToolsHitTarget> = out
        .output
        .sub_hits
        .iter()
        .filter_map(|h| decode_devtools_key(h.node))
        .collect();
    assert!(hit_targets.contains(&DevToolsHitTarget::FrameTexDiagnosticModeButton));
    assert!(hit_targets.contains(&DevToolsHitTarget::FrameTexExportPngButton));
    let _ = texts;

    // 2. Depth/HDR 参数条动作生效
    state.apply_action(
        DevToolsAction::FrameTexSetDepthRange { min: 0.1, max: 0.9 },
        narrow_viewport,
    );
    assert!((state.frame.texture.depth_range_min - 0.1).abs() < 1e-5);
    assert!((state.frame.texture.depth_range_max - 0.9).abs() < 1e-5);

    state.apply_action(DevToolsAction::FrameTexSetHdrExposure(1.5), narrow_viewport);
    assert!((state.frame.texture.exposure_ev - 1.5).abs() < 1e-5);

    state.apply_action(DevToolsAction::FrameTexSetHdrGamma(2.4), narrow_viewport);
    assert!((state.frame.texture.gamma - 2.4).abs() < 1e-5);
}

#[test]
fn frame_inspector_three_tabs_density_and_no_raw_node_id_1861() {
    let viewport = Vec2::new(1400.0, 800.0);
    let mut snap = make_frame_snapshot(viewport);
    snap.nodes = vec![DevToolsNodeItem {
        key: 987_654_321,
        parent_key: None,
        depth: 0,
        has_children: false,
        tag: "Button".to_owned(),
        label: "ConfirmBtn".to_owned(),
        semantic_id: Some("confirm-btn".to_owned()),
        display_name: Some("Confirm Order".to_owned()),
        tree_path: "Root > Button".to_owned(),
        world_rect: Rect::new(10.0, 10.0, 120.0, 32.0),
        clip_rect: None,
        primitive_count: 2,
        has_violation: false,
        is_hidden: false,
        is_portal: false,
        exploded_layer: 0,
        z_band: unbound_devtools::ExplodedZBand::default(),
    }];
    snap.active_pixel_history = vec![PixelHistoryEntry {
        event_id: 2,
        kind: PixelHistoryKind::UiPrimitive {
            primitive_index: 7,
            node_id: Some(987_654_321),
            prim_type: 1,
            blend_mode: 0,
            passed: false,
            reject_reason: Some(unbound_gpu::PixelRejectReason::EarlyZ),
        },
        before_rgba: [0.10, 0.20, 0.30, 1.0],
        after_rgba: [0.10, 0.20, 0.30, 1.0],
    }];
    if let Some(cap) = snap.active_frame_capture.as_mut()
        && let Some(ev) = cap.events.iter_mut().find(|e| e.event_id == 2)
    {
        ev.indirect = Some(unbound_gpu::IndirectDrawReadback {
            pass_index: 0,
            draw_count: 3,
            visible_primitives: 80,
            commands: vec![unbound_gpu::DrawIndirectCommand::new(80, 0)],
        });
    }

    let mut state = DevToolsState::new();
    state.open = true;
    state.dock = DevToolsDockSide::Undocked;
    state.active_panel = DevToolsPanel::Frame;
    state.frame.selected_event_id = Some(2);
    state.frame.selected_pixel = Some([100, 200]);

    // 1. Pixel 页签：双色块数值 + reject_reason 徽标 + 人类可读节点名（严禁裸露 u64 node_id）
    state.frame.active_tab = FrameInspectorTab::Pixel;
    let out_pixel = emit_devtools_panel(&snap, &state);
    let pixel_texts: Vec<&str> = out_pixel
        .selectable_spans
        .iter()
        .map(|s| s.text.as_str())
        .collect();
    let a11y_dbg = format!("{:?}", out_pixel.output.sub_a11y);
    assert!(pixel_texts.iter().any(|t| t.contains("Confirm Order")));
    assert!(pixel_texts.iter().any(|t| t.contains("0.10")));
    assert!(
        !pixel_texts.iter().any(|t| t.contains("987654321")) && !a11y_dbg.contains("987654321"),
        "raw u64 node_id must never be exposed in Pixel tab"
    );

    // 2. Pipeline 页签：Blend/Depth/Scissor/Clip/Shader 摘要 + 可折叠 Indirect 明细
    state.frame.active_tab = FrameInspectorTab::Pipeline;
    state.apply_action(DevToolsAction::FrameTogglePipelineIndirect, viewport);
    assert!(state.frame.pipeline_indirect_expanded);
    let out_pipe = emit_devtools_panel(&snap, &state);
    let pipe_texts: Vec<&str> = out_pipe
        .selectable_spans
        .iter()
        .map(|s| s.text.as_str())
        .collect();
    assert!(pipe_texts.iter().any(|t| t.contains("Blend")));
    assert!(pipe_texts.iter().any(|t| t.contains("Indirect")));
    assert!(pipe_texts.iter().any(|t| t.contains("inst=80")));

    // 3. Resources 页签：格式/字节数/代次/stale 告警
    state.frame.active_tab = FrameInspectorTab::Resources;
    let out_res = emit_devtools_panel(&snap, &state);
    let res_texts: Vec<&str> = out_res
        .selectable_spans
        .iter()
        .map(|s| s.text.as_str())
        .collect();
    assert!(res_texts.iter().any(|t| t.contains("glyph-atlas-0")));
    assert!(res_texts.iter().any(|t| t.contains("R8G8B8A8_SRGB")));
}

#[test]
fn frame_focus_emit_and_f6_landmarks_1861() {
    let viewport = Vec2::new(1280.0, 720.0);
    let snap = make_frame_snapshot(viewport);
    let mut state = DevToolsState::new();
    state.open = true;
    state.dock = DevToolsDockSide::Undocked;
    state.active_panel = DevToolsPanel::Frame;

    let out = emit_devtools_panel(&snap, &state);
    let emits = &out.focus_payload.focus_emits;

    let search_count = emits
        .iter()
        .filter(|e| matches!(e, unbound_widgets::FocusEmit::Node(n) if n.id == DEVTOOLS_FRAME_SEARCH_FOCUS_ID))
        .count();
    assert_eq!(
        search_count, 1,
        "DEVTOOLS_FRAME_SEARCH_FOCUS_ID must be emitted exactly once"
    );

    for scope_id in [
        unbound_devtools::DEVTOOLS_FRAME_EVENTS_LANDMARK_SCOPE_ID,
        unbound_devtools::DEVTOOLS_FRAME_CANVAS_LANDMARK_SCOPE_ID,
        unbound_devtools::DEVTOOLS_FRAME_INSPECTOR_LANDMARK_SCOPE_ID,
    ] {
        assert!(
            emits.iter().any(|e| matches!(
                e,
                unbound_widgets::FocusEmit::BeginScope(s) if s.id == scope_id && s.is_landmark
            )),
            "landmark scope {scope_id:?} must be emitted with landmark=true"
        );
    }
}
