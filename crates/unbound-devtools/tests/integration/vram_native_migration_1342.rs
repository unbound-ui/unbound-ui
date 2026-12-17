//! 工单 #1342（T4）VRAM 面板全量原生组件化与热机缺陷清零回归测试。
//!
//! 覆盖：
//! 1. 消费 T1 GPU 格式判定单一真源：
//!    - `R8G8B8A8_UNORM` / `BC7_UNORM_BLOCK`：`linear_source == false`，7 个通道按钮全部可点击；
//!    - `R8_UNORM`：`linear_source == true`，`G/B/A` 通道禁用（不发射热区）；
//!    - `R8G8B8A8_SRGB` / `R16G16B16A16_SFLOAT`：`linear_source == true`。
//! 2. 资源图标优先级：`VramCategory::VideoSurface` 即使 `previewable == true` 也必须返回 `FluentIcon::Video`。
//! 3. 三个 VRAM 下拉菜单（分类 / 排序 / 通道）全部经原生 `Menu` 发射，底板经 `SurfaceChrome::overlay` 实体化，
//!    `output.surfaces.is_empty()`，绝不透底穿字。
//! 4. 导出 PNG Toast 经原生 `Toast` 发射且严格锚定在右侧预览画布内，绝不越界遮挡底部属性面板或左侧资源树。
//! 5. 列表视图 4 列自适应列宽（窄/中/宽视口零重叠、单调递增）且 4 个表头排序热区均落入 `DEBUG_LAYER`。
//! 6. 「复制 MD」中英文全量本地化，中文模式下不含英文标题与英文表头。
//! 7. 属性面板顶部 24px 标题栏与「复制属性」按钮不被裁剪，内容溢出时发射原生垂直滚动条。

use unbound_devtools::{
    DevToolsDockSide, DevToolsLocale, DevToolsPanel, DevToolsPanelOutput, DevToolsSnapshot,
    DevToolsState, DevToolsStrings, VramChannelFilter, VramExportState, VramSelection, VramSortBy,
    VramViewMode, compute_vram_list_columns, devtools_vram_category_dropdown_key,
    devtools_vram_category_option_key, devtools_vram_channel_dropdown_key,
    devtools_vram_channel_key, devtools_vram_props_copy_key, devtools_vram_props_scroll_key,
    devtools_vram_sort_column_key, devtools_vram_sort_dropdown_key, emit_devtools_panel,
    format_vram_summary_markdown, vram_category_label, vram_props_area_rect, vram_props_body_rect,
    vram_resource_icon,
};
use unbound_gpu::{
    GpuMemoryLedger, GpuPrimitiveInstance, GpuVramInventorySnapshot, PrimFlags,
    TransientRingInventoryInfo, VramBudgetAvailability, VramBudgetSummary, VramCategory,
    VramResourceKind, VramResourceSummary, VramStagingBreakdown, vram_format_is_single_channel_r8,
    vram_format_needs_linear_source,
};
use unbound_input::DEBUG_LAYER;
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;
use unbound_widgets::{FluentIcon, ScrollbarAxis, scrollbar_thumb_node};

fn make_resource(
    id: u64,
    category: VramCategory,
    format: &str,
    previewable: bool,
    label: Option<&str>,
    bytes: u64,
) -> VramResourceSummary {
    VramResourceSummary {
        id,
        kind: match category {
            VramCategory::ImageAtlas => VramResourceKind::ImageAtlasPage,
            VramCategory::VideoSurface => VramResourceKind::VideoSurface,
            VramCategory::GlyphAtlas => VramResourceKind::GlyphAtlasPage,
            _ => VramResourceKind::ExternalTexture,
        },
        category,
        debug_label: label.map(ToString::to_string),
        format: format.to_string(),
        width: 1024,
        height: 1024,
        allocation_bytes: bytes,
        estimated_bytes: bytes,
        is_estimated_only: false,
        bindless_slot: if previewable { Some(id as u32) } else { None },
        layer_index: Some(0),
        occupancy_ratio: Some(0.5),
        sub_item_count: 16,
        previewable,
        unsampleable_reason: None,
        generation: 1,
    }
}

fn make_snapshot_with_resources(resources: Vec<VramResourceSummary>) -> DevToolsSnapshot {
    let mut category_bytes = [0_u64; 12];
    let mut tracked = 0_u64;
    for r in &resources {
        category_bytes[r.category.index()] += r.allocation_bytes;
        tracked += r.allocation_bytes;
    }
    DevToolsSnapshot {
        viewport: Vec2::new(1280.0, 800.0),
        vram_inventory: Some(GpuVramInventorySnapshot {
            ledger: GpuMemoryLedger::default(),
            category_bytes,
            pipeline_internal_bytes: 256 * 1024,
            staging_breakdown: VramStagingBreakdown::default(),
            budget: VramBudgetSummary {
                tracked_total_bytes: tracked,
                pipeline_internal_bytes: 256 * 1024,
                driver_usage_bytes: Some(tracked + 1024 * 1024),
                driver_budget_bytes: Some(512 * 1024 * 1024),
                uncategorized_delta_bytes: Some(1024 * 1024),
                is_software_rasterizer: false,
                availability: VramBudgetAvailability::Available,
            },
            transient_ring: TransientRingInventoryInfo::default(),
            resources,
        }),
        ..Default::default()
    }
}

fn has_hit(emitted: &DevToolsPanelOutput, key: u64) -> bool {
    emitted.output.sub_hits.iter().any(|h| h.node == key)
}

fn find_hit(emitted: &DevToolsPanelOutput, key: u64) -> Rect {
    emitted
        .output
        .sub_hits
        .iter()
        .find(|h| h.node == key)
        .map(|h| h.bounds)
        .unwrap_or_else(|| panic!("expected hit region for key {key:#x}"))
}

fn prim_has_direct_rgba(prim: &GpuPrimitiveInstance) -> bool {
    let (_, _, flags) = GpuPrimitiveInstance::unpack_type(prim.prim_type_and_flags);
    PrimFlags(flags).contains(PrimFlags::DIRECT_RGBA_FILL)
}

#[test]
fn gpu_format_single_source_of_truth_controls_linear_source_and_channel_buttons() {
    let rgba = make_resource(
        1,
        VramCategory::ImageAtlas,
        "R8G8B8A8_UNORM",
        true,
        Some("RGBA Atlas"),
        4 * 1024 * 1024,
    );
    let bc7 = make_resource(
        2,
        VramCategory::ExternalTexture,
        "BC7_UNORM_BLOCK",
        true,
        Some("BC7 Tex"),
        2 * 1024 * 1024,
    );
    let r8 = make_resource(
        3,
        VramCategory::GlyphAtlas,
        "R8_UNORM",
        true,
        Some("Glyph R8"),
        1024 * 1024,
    );
    let srgb = make_resource(
        4,
        VramCategory::ExternalTexture,
        "R8G8B8A8_SRGB",
        true,
        Some("SRGB Tex"),
        4 * 1024 * 1024,
    );
    let hdr = make_resource(
        5,
        VramCategory::ExternalTexture,
        "R16G16B16A16_SFLOAT",
        true,
        Some("HDR Tex"),
        8 * 1024 * 1024,
    );

    assert!(!vram_format_is_single_channel_r8(&rgba.format));
    assert!(!vram_format_needs_linear_source(&rgba.format));
    assert!(!vram_format_needs_linear_source(&bc7.format));
    assert!(vram_format_is_single_channel_r8(&r8.format));
    assert!(vram_format_needs_linear_source(&r8.format));
    assert!(vram_format_needs_linear_source(&srgb.format));
    assert!(vram_format_needs_linear_source(&hdr.format));

    let snapshot = make_snapshot_with_resources(vec![rgba, bc7, r8, srgb, hdr]);

    let mut state = DevToolsState::new();
    state.open = true;
    state.active_panel = DevToolsPanel::Vram;
    state.dock = DevToolsDockSide::Undocked;
    state.vram.selection = Some(VramSelection::Resource(1));

    // R8G8B8A8_UNORM：linear_source 必须为 false，且 7 个通道按钮全部可点击。
    let out_rgba = emit_devtools_panel(&snapshot, &state);
    let binding_rgba = out_rgba
        .vram_preview_binding
        .expect("RGBA resource should produce preview binding");
    assert!(
        !binding_rgba.linear_source,
        "R8G8B8A8_UNORM must not skip software srgb_to_linear"
    );
    for ch in VramChannelFilter::ALL {
        assert!(
            has_hit(&out_rgba, devtools_vram_channel_key(ch)),
            "channel {ch:?} must be clickable for R8G8B8A8_UNORM"
        );
    }

    // BC7_UNORM_BLOCK：linear_source 为 false。
    state.vram.selection = Some(VramSelection::Resource(2));
    let out_bc7 = emit_devtools_panel(&snapshot, &state);
    assert!(
        !out_bc7
            .vram_preview_binding
            .expect("BC7 preview binding")
            .linear_source
    );

    // R8_UNORM：linear_source 必须为 true，且 G/B/A 通道按钮禁用（不发射热区）。
    state.vram.selection = Some(VramSelection::Resource(3));
    let out_r8 = emit_devtools_panel(&snapshot, &state);
    assert!(
        out_r8
            .vram_preview_binding
            .expect("R8 preview binding")
            .linear_source,
        "R8_UNORM must set linear_source"
    );
    assert!(has_hit(
        &out_r8,
        devtools_vram_channel_key(VramChannelFilter::Red)
    ));
    for disabled_ch in [
        VramChannelFilter::Green,
        VramChannelFilter::Blue,
        VramChannelFilter::Alpha,
    ] {
        assert!(
            !has_hit(&out_r8, devtools_vram_channel_key(disabled_ch)),
            "single-channel R8_UNORM must disable {disabled_ch:?}"
        );
    }

    // R8G8B8A8_SRGB 与 R16G16B16A16_SFLOAT：linear_source 必须为 true。
    for id in [4_u64, 5_u64] {
        state.vram.selection = Some(VramSelection::Resource(id));
        let out = emit_devtools_panel(&snapshot, &state);
        assert!(
            out.vram_preview_binding
                .expect("SRGB/HDR preview binding")
                .linear_source,
            "resource {id} must set linear_source"
        );
    }
}

#[test]
fn resource_icon_prioritizes_video_surface_over_previewable_image() {
    let video = make_resource(
        10,
        VramCategory::VideoSurface,
        "NV12",
        true,
        Some("Video Decode Surface"),
        3 * 1024 * 1024,
    );
    let image = make_resource(
        11,
        VramCategory::ImageAtlas,
        "R8G8B8A8_UNORM",
        true,
        Some("Image Atlas"),
        4 * 1024 * 1024,
    );
    let buffer = make_resource(
        12,
        VramCategory::Swapchain,
        "BUFFER",
        false,
        Some("Staging Ring"),
        512 * 1024,
    );

    assert_eq!(vram_resource_icon(&video), FluentIcon::Video);
    assert_eq!(vram_resource_icon(&image), FluentIcon::Image);
    assert_eq!(vram_resource_icon(&buffer), FluentIcon::Cpu);
}

#[test]
fn vram_dropdown_menus_are_native_opaque_overlays_with_zero_unmaterialized_surfaces() {
    let snapshot = make_snapshot_with_resources(vec![
        make_resource(
            1,
            VramCategory::ImageAtlas,
            "R8G8B8A8_UNORM",
            true,
            Some("Atlas A"),
            4 * 1024 * 1024,
        ),
        make_resource(
            2,
            VramCategory::GlyphAtlas,
            "R8_UNORM",
            true,
            Some("Glyph A"),
            1024 * 1024,
        ),
    ]);

    // 1. 分类下拉菜单
    let mut state = DevToolsState::new();
    state.open = true;
    state.active_panel = DevToolsPanel::Vram;
    state.dock = DevToolsDockSide::Undocked;
    state.vram.selection = Some(VramSelection::Resource(1));
    state.vram.category_dropdown_open = true;

    let out_cat = emit_devtools_panel(&snapshot, &state);
    assert!(
        out_cat.output.surfaces.is_empty(),
        "category dropdown must materialize native surfaces with zero leftover surfaces"
    );
    assert!(has_hit(&out_cat, devtools_vram_category_dropdown_key()));
    assert!(has_hit(&out_cat, devtools_vram_category_option_key(None)));
    assert!(has_hit(
        &out_cat,
        devtools_vram_category_option_key(Some(VramCategory::ImageAtlas))
    ));
    assert!(
        out_cat
            .output
            .primitives
            .iter()
            .any(|p| p.fill_token_or_uv == u32::from(Token::ACRYLIC_TINT_TRANSIENT.raw())
                && !prim_has_direct_rgba(p)
                && (p.opacity() - 0.38).abs() < 0.01),
        "category dropdown must emit SurfaceChrome::overlay background"
    );

    // 2. 排序下拉菜单
    state.vram.category_dropdown_open = false;
    state.vram.sort_dropdown_open = true;
    let out_sort = emit_devtools_panel(&snapshot, &state);
    assert!(out_sort.output.surfaces.is_empty());
    assert!(has_hit(&out_sort, devtools_vram_sort_dropdown_key()));
    assert!(has_hit(
        &out_sort,
        devtools_vram_sort_column_key(VramSortBy::Bytes)
    ));
    assert!(
        out_sort
            .output
            .primitives
            .iter()
            .any(|p| p.fill_token_or_uv == u32::from(Token::ACRYLIC_TINT_TRANSIENT.raw())
                && !prim_has_direct_rgba(p)
                && (p.opacity() - 0.38).abs() < 0.01),
        "sort dropdown must emit SurfaceChrome::overlay background"
    );

    // 3. 通道下拉菜单（窄视口折叠为下拉）
    let mut narrow_snapshot = snapshot.clone();
    narrow_snapshot.viewport = Vec2::new(720.0, 640.0);
    state.vram.sort_dropdown_open = false;
    state.vram.channel_dropdown_open = true;
    let out_ch = emit_devtools_panel(&narrow_snapshot, &state);
    assert!(out_ch.output.surfaces.is_empty());
    assert!(has_hit(&out_ch, devtools_vram_channel_dropdown_key()));
    assert!(has_hit(
        &out_ch,
        devtools_vram_channel_key(VramChannelFilter::Rgba)
    ));
    assert!(
        out_ch
            .output
            .primitives
            .iter()
            .any(|p| p.fill_token_or_uv == u32::from(Token::ACRYLIC_TINT_TRANSIENT.raw())
                && !prim_has_direct_rgba(p)
                && (p.opacity() - 0.38).abs() < 0.01),
        "channel dropdown must emit SurfaceChrome::overlay background"
    );
}

#[test]
fn export_png_toast_is_native_and_strictly_anchored_inside_right_preview_canvas() {
    let snapshot = make_snapshot_with_resources(vec![make_resource(
        1,
        VramCategory::ImageAtlas,
        "R8G8B8A8_UNORM",
        true,
        Some("Main Atlas"),
        4 * 1024 * 1024,
    )]);

    let mut state = DevToolsState::new();
    state.open = true;
    state.active_panel = DevToolsPanel::Vram;
    state.dock = DevToolsDockSide::Undocked;
    state.vram.selection = Some(VramSelection::Resource(1));
    state.vram.export_state = VramExportState::Completed {
        message: "Exported PNG to /very/long/path/that/must/stay/inside/right/preview/canvas/vram_export_1024x1024.png".to_string(),
        frames_remaining: 60,
    };

    let emitted = emit_devtools_panel(&snapshot, &state);
    assert!(
        emitted.output.surfaces.is_empty(),
        "native Toast must materialize into primitives with zero leftover surfaces"
    );

    let props_area = vram_props_area_rect(&emitted.layout);
    let detail_rect = emitted.layout.detail_rect;
    let tree_rect = emitted.layout.tree_rect;

    // 原生 Toast 背景经由 SurfaceChrome::overlay 解析（兼容 #1532 overlays 通道）
    let toast_bg = emitted
        .output
        .overlays
        .iter()
        .flat_map(|ov| ov.primitives.iter())
        .find(|p| {
            p.fill_token_or_uv == u32::from(Token::ACRYLIC_TINT_TRANSIENT.raw())
                && !prim_has_direct_rgba(p)
                && (p.opacity() - 0.38).abs() < 0.01
                && p.size[0] >= 80.0
                && p.size[1] >= 24.0
        })
        .expect("expected native Toast SurfaceChrome::overlay background primitive");

    let toast_rect = Rect::new(
        toast_bg.local_pos[0],
        toast_bg.local_pos[1],
        toast_bg.size[0],
        toast_bg.size[1],
    );

    // 严格锚定在右侧预览画布内：
    // 1. 不向左越界跨入左侧资源树；
    assert!(
        toast_rect.origin.x >= detail_rect.origin.x - 0.5,
        "toast ({toast_rect:?}) must not cross left of detail pane ({detail_rect:?})"
    );
    assert!(
        toast_rect.origin.x >= tree_rect.max().x - 0.5,
        "toast ({toast_rect:?}) must not overlap left resource tree ({tree_rect:?})"
    );
    // 2. 不向右超出右侧预览区；
    assert!(
        toast_rect.max().x <= detail_rect.max().x + 0.5,
        "toast ({toast_rect:?}) must stay within right edge of detail pane ({detail_rect:?})"
    );
    // 3. 绝不遮挡底部元数据属性面板！
    assert!(
        toast_rect.max().y <= props_area.origin.y + 0.5,
        "toast ({toast_rect:?}) must stay above bottom properties panel ({props_area:?})"
    );
}

#[test]
fn list_view_four_columns_are_adaptive_and_non_overlapping_across_widths() {
    for width in [300.0_f32, 420.0, 640.0, 1280.0] {
        let rect = Rect::new(16.0, 100.0, width, 24.0);
        let cols = compute_vram_list_columns(rect);
        for i in 0..4 {
            assert!(
                cols[i].1 > 0.0,
                "column {i} width must be positive at total width {width}"
            );
            assert!(
                cols[i].0 >= rect.origin.x - 0.1,
                "column {i} x must stay inside left edge at width {width}"
            );
            assert!(
                cols[i].0 + cols[i].1 <= rect.max().x + 0.5,
                "column {i} right edge must stay inside rect at width {width}"
            );
            if i + 1 < 4 {
                assert!(
                    cols[i].0 + cols[i].1 < cols[i + 1].0,
                    "column {i} ({:?}) must have positive gap before column {} ({:?}) at width {width}",
                    cols[i],
                    i + 1,
                    cols[i + 1]
                );
            }
        }
    }

    // 列表模式下 4 个排序表头热区均正确发射在 DEBUG_LAYER 且互不重叠。
    let snapshot = make_snapshot_with_resources(vec![
        make_resource(
            1,
            VramCategory::ImageAtlas,
            "R8G8B8A8_UNORM",
            true,
            Some("Very Long Resource Name For Truncation Check"),
            4 * 1024 * 1024,
        ),
        make_resource(
            2,
            VramCategory::GlyphAtlas,
            "R8_UNORM",
            true,
            Some("Glyph Page 0"),
            1024 * 1024,
        ),
    ]);
    let mut state = DevToolsState::new();
    state.open = true;
    state.active_panel = DevToolsPanel::Vram;
    state.dock = DevToolsDockSide::Undocked;
    state.vram.view_mode = VramViewMode::List;

    let emitted = emit_devtools_panel(&snapshot, &state);
    let col_keys = [
        devtools_vram_sort_column_key(VramSortBy::Name),
        devtools_vram_sort_column_key(VramSortBy::Category),
        devtools_vram_sort_column_key(VramSortBy::Format),
        devtools_vram_sort_column_key(VramSortBy::Bytes),
    ];
    let mut prev_right = f32::NEG_INFINITY;
    for key in col_keys {
        let hit = emitted
            .output
            .sub_hits
            .iter()
            .find(|h| h.node == key)
            .unwrap_or_else(|| panic!("expected list header hit for {key:#x}"));
        assert_eq!(hit.layer, DEBUG_LAYER);
        assert!(
            hit.bounds.origin.x >= prev_right - 0.1,
            "list header hit {:?} overlaps previous column right {prev_right}",
            hit.bounds
        );
        prev_right = hit.bounds.max().x;
    }
}

#[test]
fn markdown_export_is_fully_localized_in_en_and_zh() {
    let snapshot = make_snapshot_with_resources(vec![
        make_resource(
            1,
            VramCategory::ImageAtlas,
            "R8G8B8A8_UNORM",
            true,
            Some("Hero Atlas"),
            4 * 1024 * 1024,
        ),
        make_resource(
            2,
            VramCategory::VideoSurface,
            "NV12",
            true,
            Some("Playback Frame"),
            2 * 1024 * 1024,
        ),
    ]);
    let inv = snapshot.vram_inventory.as_ref().expect("vram inventory");
    let state = DevToolsState::new();

    let en_strings = DevToolsStrings::for_locale(DevToolsLocale::EnUs);
    let md_en = format_vram_summary_markdown(inv, &state.vram, en_strings);
    assert!(md_en.contains("# VRAM Inventory Summary"));
    assert!(md_en.contains("| Category | VRAM Size | Share |"));
    assert!(md_en.contains("Image Atlas"));
    assert!(md_en.contains("Video Surface"));

    let zh_strings = DevToolsStrings::for_locale(DevToolsLocale::ZhCn);
    assert!(!zh_strings.vram_md_title.is_ascii());
    assert!(!zh_strings.vram_col_category.is_ascii());
    let md_zh = format_vram_summary_markdown(inv, &state.vram, zh_strings);
    assert!(md_zh.contains(&format!("# {}", zh_strings.vram_md_title)));
    assert!(md_zh.contains(&format!(
        "| {} | {} | {} |",
        zh_strings.vram_col_category, zh_strings.vram_col_bytes, zh_strings.vram_md_col_share
    )));
    assert!(md_zh.contains(vram_category_label(VramCategory::ImageAtlas, zh_strings)));
    assert!(md_zh.contains(vram_category_label(VramCategory::VideoSurface, zh_strings)));
    // 中文 Markdown 不得残留英文标题与英文表头。
    assert!(!md_zh.contains("# VRAM Inventory Summary"));
    assert!(!md_zh.contains("Tracked Total"));
    assert!(!md_zh.contains("| Category | VRAM Size | Share |"));
    assert!(!md_zh.contains("Image Atlas"));
    assert!(!md_zh.contains("Video Surface"));
}

#[test]
fn properties_panel_header_copy_button_is_unclipped_and_overflow_emits_vertical_scrollbar() {
    let mut snapshot = make_snapshot_with_resources(vec![make_resource(
        1,
        VramCategory::ImageAtlas,
        "R8G8B8A8_UNORM",
        true,
        Some("Main Atlas"),
        4 * 1024 * 1024,
    )]);
    // 较矮视口强制触发属性区内容溢出，验证垂直滚动条发射。
    snapshot.viewport = Vec2::new(1280.0, 540.0);

    let mut state = DevToolsState::new();
    state.open = true;
    state.active_panel = DevToolsPanel::Vram;
    state.dock = DevToolsDockSide::Undocked;
    state.vram.selection = Some(VramSelection::Resource(1));

    let emitted = emit_devtools_panel(&snapshot, &state);
    let props_area = vram_props_area_rect(&emitted.layout);
    let props_body = vram_props_body_rect(&emitted.layout);

    // 顶部 24px 标题栏与「复制属性」按钮位于 props_area 顶部且在 props_body 裁剪区之上。
    assert!(
        (props_body.origin.y - props_area.origin.y - 24.0).abs() < 0.5,
        "properties header height must be 24px (area={props_area:?}, body={props_body:?})"
    );
    let copy_rect = find_hit(&emitted, devtools_vram_props_copy_key());
    assert!(
        copy_rect.origin.y >= props_area.origin.y - 0.5
            && copy_rect.max().y <= props_body.origin.y + 0.5,
        "copy button ({copy_rect:?}) must lie cleanly inside 24px properties header ({props_area:?})"
    );
    assert!(
        copy_rect.max().x <= props_area.max().x + 0.5,
        "copy button ({copy_rect:?}) must not clip past right edge of properties area ({props_area:?})"
    );

    // 属性内容溢出时发射原生垂直滚动条轨道/滑块热区。
    let scroll_hit = emitted
        .output
        .sub_hits
        .iter()
        .find(|h| {
            h.node
                == scrollbar_thumb_node(devtools_vram_props_scroll_key(), ScrollbarAxis::Vertical)
        })
        .expect("overflowing properties panel must emit native vertical scrollbar hit");
    assert_eq!(scroll_hit.layer, DEBUG_LAYER);
    assert!(
        scroll_hit.bounds.origin.y >= props_body.origin.y - 0.5
            && scroll_hit.bounds.max().y <= props_body.max().y + 0.5,
        "properties scrollbar ({:?}) must stay inside props body ({props_body:?})",
        scroll_hit.bounds
    );
}

#[test]
fn console_follow_tail_positions_vertical_scrollbar_thumb_at_bottom() {
    use std::sync::Arc;
    use unbound_devtools::{
        ConsoleLevel, ConsoleSource, DevToolsConsoleEntry, compute_console_content_height,
        devtools_console_scroll_key, emit_console_panel_standalone,
    };

    let make_entry = |seq: u64, text: String| {
        Arc::new(DevToolsConsoleEntry {
            seq,
            timestamp_ms: seq * 10,
            source: ConsoleSource::Tracing,
            level: ConsoleLevel::Info,
            target: "app".to_string(),
            raw_text: text.clone(),
            plain_text: text,
            spans: Vec::new(),
        })
    };

    let mut snapshot = DevToolsSnapshot {
        viewport: Vec2::new(1280.0, 800.0),
        ..DevToolsSnapshot::default()
    };
    snapshot.console_entries = (0..60)
        .map(|i| make_entry(i as u64 + 1, format!("console log entry line #{i}")))
        .collect();

    let mut state = DevToolsState::new();
    state.open = true;
    state.active_panel = DevToolsPanel::Console;
    state.dock = DevToolsDockSide::Undocked;
    state.console_follow_tail = true;
    // 刻意保持 console_scroll.offset().y == 0.0，验证 follow_tail 时滚动条滑块依然锚在底部。
    assert!((state.console_scroll.offset().y - 0.0).abs() < 1e-4);

    let thumb_node = scrollbar_thumb_node(devtools_console_scroll_key(), ScrollbarAxis::Vertical);

    // 1. 嵌入式 DevTools Console 面板
    let embedded = emit_devtools_panel(&snapshot, &state);
    let embedded_thumb = embedded
        .output
        .sub_hits
        .iter()
        .find(|h| h.node == thumb_node)
        .expect("embedded console must emit vertical scrollbar thumb");
    assert!(
        embedded_thumb.bounds.max().y >= embedded.layout.detail_rect.max().y - 12.0,
        "embedded follow_tail thumb ({:?}) must sit at bottom of detail_rect ({:?})",
        embedded_thumb.bounds,
        embedded.layout.detail_rect
    );

    // 2. 独立 Console 抽屉面板
    let panel_rect = Rect::new(0.0, 480.0, 960.0, 320.0);
    let standalone =
        emit_console_panel_standalone(panel_rect, &snapshot, &state, |_, _, _, _, _, _| Vec::new());
    let standalone_thumb = standalone
        .output
        .sub_hits
        .iter()
        .find(|h| h.node == thumb_node)
        .expect("standalone console must emit vertical scrollbar thumb");
    assert!(
        standalone_thumb.bounds.max().y >= standalone.layout.detail_rect.max().y - 12.0,
        "standalone follow_tail thumb ({:?}) must sit at bottom of detail_rect ({:?})",
        standalone_thumb.bounds,
        standalone.layout.detail_rect
    );

    // P2-3：验证 Console 折行高度估算具备 CJK 双宽感知（同字符数下 CJK 折行数多于 ASCII）。
    let mut wrap_state = DevToolsState::new();
    wrap_state.console_wrap_lines = true;
    wrap_state.console_show_timestamps = false;
    let ascii_entry = vec![make_entry(1, "a".repeat(20))];
    let cjk_entry = vec![make_entry(2, "\u{4E2D}".repeat(20))];
    let ascii_h = compute_console_content_height(&ascii_entry, &wrap_state, 240.0);
    let cjk_h = compute_console_content_height(&cjk_entry, &wrap_state, 240.0);
    assert!(
        cjk_h > ascii_h,
        "CJK wrapped height ({cjk_h}) must exceed equal-length ASCII height ({ascii_h})"
    );
}
