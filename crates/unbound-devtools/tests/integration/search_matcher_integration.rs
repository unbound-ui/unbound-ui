//! lang-allow: DevTools 四类面板中文全拼与双拼检索回归测试样本
//! Spec #1477：验证 DOM 树、控制台、样式检查器与 VRAM 面板统一接入 `SearchMatcher`
//! 后的英文、中文全拼、双拼、简拼首字母及空查询行为。

use std::sync::{Arc, Mutex, MutexGuard};

use rustc_hash::FxHashMap;
use unbound_devtools::{
    BoxModelMetrics, ConsoleLevel, ConsoleSource, DevToolsConsoleEntry, DevToolsNodeItem,
    DevToolsPanel, DevToolsSelectedDetail, DevToolsSnapshot, DevToolsState, DevToolsStrings,
    DevToolsTab, StyleProperty, StylePropertyGroup, VramVisibleRowKind,
    compute_detail_content_height, format_vram_summary_markdown, resolve_vram_visible_rows,
};
use unbound_gpu::device::VramBudgetAvailability;
use unbound_gpu::frame::GpuMemoryLedger;
use unbound_gpu::{
    GpuVramInventorySnapshot, TransientRingInventoryInfo, VramBudgetSummary, VramCategory,
    VramResourceKind, VramResourceSummary, VramStagingBreakdown, VramSubItem, VramSubItemRect,
};
use unbound_i18n::Locale;
use unbound_math::{Rect, Vec2};
use unbound_text::{
    PinyinConfig, ShuangpinScheme, global_pinyin_config, set_global_pinyin_config,
    set_global_shuangpin_scheme,
};

/// 串行化依赖全局拼音/双拼配置的用例，防止并发测试相互污染全局原子槽位。
static GLOBAL_PINYIN_LOCK: Mutex<()> = Mutex::new(());

/// RAII 守卫：锁定全局拼音测试互斥量，并在退出（含 panic）时恢复原全局配置。
struct GlobalPinyinGuard {
    _lock: MutexGuard<'static, ()>,
    previous: PinyinConfig,
}

impl GlobalPinyinGuard {
    fn with_scheme(scheme: ShuangpinScheme) -> Self {
        let lock = GLOBAL_PINYIN_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let previous = global_pinyin_config();
        set_global_pinyin_config(PinyinConfig::new().with_scheme(scheme));
        Self {
            _lock: lock,
            previous,
        }
    }
}

impl Drop for GlobalPinyinGuard {
    fn drop(&mut self) {
        set_global_pinyin_config(self.previous);
    }
}

fn make_dom_node(
    key: u64,
    parent_key: Option<u64>,
    tag: &str,
    label: &str,
    display_name: Option<&str>,
    semantic_id: Option<&str>,
) -> DevToolsNodeItem {
    DevToolsNodeItem {
        key,
        parent_key,
        depth: u16::from(parent_key.is_some()),
        has_children: parent_key.is_none(),
        tag: tag.to_owned(),
        label: label.to_owned(),
        semantic_id: semantic_id.map(str::to_owned),
        display_name: display_name.map(str::to_owned),
        tree_path: String::new(),
        world_rect: Rect::new(0.0, 0.0, 120.0, 32.0),
        clip_rect: None,
        primitive_count: 1,
        has_violation: false,
        is_hidden: false,
        is_portal: false,
        exploded_layer: 0,
        z_band: unbound_devtools::ExplodedZBand::default(),
    }
}

fn make_console_entry(seq: u64, target: &str, plain_text: &str) -> DevToolsConsoleEntry {
    DevToolsConsoleEntry {
        seq,
        timestamp_ms: seq * 100,
        source: ConsoleSource::Tracing,
        level: ConsoleLevel::Info,
        target: target.to_owned(),
        raw_text: plain_text.to_owned(),
        plain_text: plain_text.to_owned(),
        spans: Vec::new(),
    }
}

fn make_style_snapshot() -> DevToolsSnapshot {
    let style_groups = vec![
        StylePropertyGroup {
            title: "Layout".to_owned(),
            properties: vec![StyleProperty {
                name: "background-color".to_owned(),
                value: "#38BDF8".to_owned(),
                swatch_rgba: Some([56, 189, 248, 255]),
            }],
        },
        StylePropertyGroup {
            title: "着色器管线".to_owned(),
            properties: vec![StyleProperty {
                name: "材质球属性".to_owned(),
                value: "高光反射".to_owned(),
                swatch_rgba: None,
            }],
        },
        StylePropertyGroup {
            title: "重命名文件".to_owned(),
            properties: vec![StyleProperty {
                name: "输出路径".to_owned(),
                value: "默认目录".to_owned(),
                swatch_rgba: None,
            }],
        },
    ];

    DevToolsSnapshot {
        viewport: Vec2::new(1280.0, 800.0),
        selected: Some(DevToolsSelectedDetail {
            key: 1,
            tag: "Box".to_owned(),
            label: "InspectorTarget".to_owned(),
            semantic_id: Some("inspector.target".to_owned()),
            i18n_key: None,
            display_name: None,
            tree_path: "Root > InspectorTarget".to_owned(),
            source_loc: "src/main.rs:1:1".to_owned(),
            box_model: BoxModelMetrics::default(),
            clip_rect: None,
            style_groups,
            a11y: None,
            missing_a11y_reason: None,
            primitive_count: 4,
            exploded_layer: 0,
            z_band: unbound_devtools::ExplodedZBand::default(),
        }),
        ..DevToolsSnapshot::default()
    }
}

fn make_vram_snapshot() -> DevToolsSnapshot {
    let mut category_bytes = [0u64; 12];
    category_bytes[VramCategory::ImageAtlas.index()] = 8 * 1024 * 1024;
    category_bytes[VramCategory::GlyphAtlas.index()] = 2 * 1024 * 1024;

    let resources = vec![
        VramResourceSummary {
            id: 101,
            kind: VramResourceKind::ImageAtlasPage,
            category: VramCategory::ImageAtlas,
            debug_label: Some("着色器管线图集".to_owned()),
            format: "R8G8B8A8_SRGB".to_owned(),
            width: 2048,
            height: 2048,
            allocation_bytes: 8 * 1024 * 1024,
            estimated_bytes: 8 * 1024 * 1024,
            is_estimated_only: false,
            bindless_slot: Some(40),
            layer_index: Some(0),
            occupancy_ratio: Some(0.6),
            sub_item_count: 2,
            previewable: true,
            unsampleable_reason: None,
            generation: 1,
        },
        VramResourceSummary {
            id: 202,
            kind: VramResourceKind::GlyphAtlasPage,
            category: VramCategory::GlyphAtlas,
            debug_label: Some("ShadowMapBuffer".to_owned()),
            format: "R8_UNORM".to_owned(),
            width: 1024,
            height: 1024,
            allocation_bytes: 2 * 1024 * 1024,
            estimated_bytes: 2 * 1024 * 1024,
            is_estimated_only: false,
            bindless_slot: None,
            layer_index: Some(0),
            occupancy_ratio: Some(0.4),
            sub_item_count: 0,
            previewable: true,
            unsampleable_reason: None,
            generation: 1,
        },
    ];

    let sub_items = vec![
        VramSubItem {
            label: "材质球_PBR".to_owned(),
            pixel_rect: VramSubItemRect {
                x: 0,
                y: 0,
                width: 64,
                height: 64,
            },
            uv_rect: [0.0, 0.0, 0.03125, 0.03125],
            bytes: 16_384,
            meta: "RGBA8".to_owned(),
        },
        VramSubItem {
            label: "NoiseTile".to_owned(),
            pixel_rect: VramSubItemRect {
                x: 64,
                y: 0,
                width: 64,
                height: 64,
            },
            uv_rect: [0.03125, 0.0, 0.0625, 0.03125],
            bytes: 16_384,
            meta: "RG8".to_owned(),
        },
    ];
    let mut vram_sub_items = FxHashMap::default();
    vram_sub_items.insert(101, Arc::from(sub_items));

    DevToolsSnapshot {
        viewport: Vec2::new(1280.0, 800.0),
        vram_inventory: Some(GpuVramInventorySnapshot {
            ledger: GpuMemoryLedger::default(),
            category_bytes,
            pipeline_internal_bytes: 256 * 1024,
            staging_breakdown: VramStagingBreakdown::default(),
            budget: VramBudgetSummary {
                tracked_total_bytes: 10 * 1024 * 1024,
                pipeline_internal_bytes: 256 * 1024,
                suballocator_slack_bytes: 0,
                driver_usage_bytes: Some(12 * 1024 * 1024),
                driver_budget_bytes: Some(1024 * 1024 * 1024),
                uncategorized_delta_bytes: Some(2 * 1024 * 1024),
                is_software_rasterizer: false,
                availability: VramBudgetAvailability::Available,
            },
            transient_ring: TransientRingInventoryInfo::default(),
            resources,
        }),
        vram_sub_items,
        ..DevToolsSnapshot::default()
    }
}

#[test]
fn dom_tree_search_supports_english_pinyin_shuangpin_initials_and_empty_query() {
    let _guard = GlobalPinyinGuard::with_scheme(ShuangpinScheme::Xiaohe);

    let nodes = vec![
        make_dom_node(1, None, "WindowRoot", "Root", None, Some("root")),
        make_dom_node(
            2,
            Some(1),
            "Button",
            "着色器管线",
            Some("材质球_PBR"),
            Some("shader.pipeline"),
        ),
        make_dom_node(3, Some(1), "Label", "FrameCounter", None, Some("perf.fps")),
    ];

    let mut state = DevToolsState::new();

    // 空查询或纯空白查询完整展示原树，且直接命中列表为空。
    state.search_edit.set_text("   ".to_owned());
    assert_eq!(state.visible_tree_row_indices(&nodes), vec![0, 1, 2]);
    assert!(state.matching_node_indices(&nodes).is_empty());

    // 英文关键词、语义 ID 与 `#key` 均正常命中并保留祖先链。
    for query in ["FrameCounter", "perf.fps", "#3"] {
        state.search_edit.set_text(query.to_owned());
        assert_eq!(
            state.matching_node_indices(&nodes),
            vec![2],
            "query={query}"
        );
        assert_eq!(
            state.visible_tree_row_indices(&nodes),
            vec![0, 2],
            "query={query}"
        );
    }

    // 中文全拼、简拼首字母与小鹤双拼命中节点 2（同时保留根节点 0 作为祖先）。
    for query in ["zhuoseqi", "zsqgx", "voseqi", "cdviqq"] {
        state.search_edit.set_text(query.to_owned());
        assert_eq!(
            state.matching_node_indices(&nodes),
            vec![1],
            "query={query}"
        );
        assert_eq!(
            state.visible_tree_row_indices(&nodes),
            vec![0, 1],
            "query={query}"
        );
    }

    // 无关查询不命中任何节点。
    state.search_edit.set_text("zzz_unmatched_999".to_owned());
    assert!(state.matching_node_indices(&nodes).is_empty());
    assert!(state.visible_tree_row_indices(&nodes).is_empty());
}

#[test]
fn console_search_supports_english_pinyin_shuangpin_initials_and_empty_query() {
    let _guard = GlobalPinyinGuard::with_scheme(ShuangpinScheme::Xiaohe);

    let entry_zh = make_console_entry(1, "unbound_gpu::pipeline", "初始化着色器管线与材质球_PBR");
    let entry_en = make_console_entry(2, "unbound_app::frame", "Swapchain recreated successfully");

    let mut state = DevToolsState::new();

    // 空查询保留全部条目。
    state.console_search_edit.set_text("");
    assert!(state.console_matches_entry(&entry_zh));
    assert!(state.console_matches_entry(&entry_en));
    assert!(state.console_matches_entry_with_query(&entry_zh, Some("   ")));

    // 英文关键词命中对应条目。
    state.console_search_edit.set_text("swapchain".to_owned());
    assert!(!state.console_matches_entry(&entry_zh));
    assert!(state.console_matches_entry(&entry_en));

    // 中文全拼、首字母、小鹤双拼与跨字段多词 AND 命中中文条目。
    for query in ["zhuoseqi", "zsqgx", "voseqi", "cdviqq", "pipeline zsqgx"] {
        state.console_search_edit.set_text(query.to_owned());
        assert!(state.console_matches_entry(&entry_zh), "query={query}");
        assert!(!state.console_matches_entry(&entry_en), "query={query}");
    }

    // 无关查询不命中。
    state
        .console_search_edit
        .set_text("zzz_unmatched_999".to_owned());
    assert!(!state.console_matches_entry(&entry_zh));
    assert!(!state.console_matches_entry(&entry_en));
}

#[test]
fn style_filter_supports_english_pinyin_shuangpin_initials_and_empty_query() {
    let _guard = GlobalPinyinGuard::with_scheme(ShuangpinScheme::Xiaohe);

    let snapshot = make_style_snapshot();
    let mut state = DevToolsState::new();
    state.active_panel = DevToolsPanel::Elements;
    state.active_tab = DevToolsTab::StylesAndLayout;

    // 空查询与纯空白查询保留全部 3 个分组。
    state.style_filter_edit.set_text("");
    let full_height = compute_detail_content_height(&snapshot, &state);
    state.style_filter_edit.set_text("   ".to_owned());
    assert!((compute_detail_content_height(&snapshot, &state) - full_height).abs() < f32::EPSILON);

    // 无关查询过滤掉全部 3 个分组，仅剩基础高度。
    state
        .style_filter_edit
        .set_text("zzz_unmatched_999".to_owned());
    let empty_height = compute_detail_content_height(&snapshot, &state);
    assert!(
        full_height > empty_height,
        "full_height ({full_height}) must exceed empty_height ({empty_height})"
    );

    // 英文属性名、中文分组全拼、首字母、小鹤双拼及属性值全拼均精确命中 1 个分组。
    for query in [
        "background",
        "zhuoseqi",
        "zsqgx",
        "cdviqq",
        "gaoguang",
        "ismkmk",
    ] {
        state.style_filter_edit.set_text(query.to_owned());
        let h = compute_detail_content_height(&snapshot, &state);
        assert!(
            h > empty_height && h < full_height,
            "query={query} expected single-group height between {empty_height} and {full_height}, got {h}"
        );
    }
}

#[test]
fn vram_search_supports_english_pinyin_shuangpin_initials_subitems_and_empty_query() {
    let _guard = GlobalPinyinGuard::with_scheme(ShuangpinScheme::Xiaohe);

    let snapshot = make_vram_snapshot();
    let inv = snapshot
        .vram_inventory
        .as_ref()
        .expect("mock vram inventory");
    let strings = &DevToolsStrings::for_locale(Locale::EnUs);

    let mut state = DevToolsState::new();
    state.active_panel = DevToolsPanel::Vram;
    state.locale = Locale::EnUs;
    state.vram.expanded_pages.insert(101);

    // 空查询展示全部两个资源。
    state.vram.search_edit.set_text("");
    let all_rows = resolve_vram_visible_rows(&snapshot, &state);
    assert!(all_rows.contains(&VramVisibleRowKind::Resource(101)));
    assert!(all_rows.contains(&VramVisibleRowKind::Resource(202)));

    // 英文名称、格式与 `#id` 精确过滤至资源 202。
    for query in ["ShadowMap", "R8_UNORM", "#202"] {
        state.vram.search_edit.set_text(query.to_owned());
        let rows = resolve_vram_visible_rows(&snapshot, &state);
        assert!(
            rows.contains(&VramVisibleRowKind::Resource(202)),
            "query={query} must match resource 202"
        );
        assert!(
            !rows.contains(&VramVisibleRowKind::Resource(101)),
            "query={query} must not match resource 101"
        );
    }

    // 资源 debug_label 的中文全拼、首字母与小鹤双拼过滤至资源 101。
    for query in ["zhuoseqi", "zsqgx", "voseqi"] {
        state.vram.search_edit.set_text(query.to_owned());
        let rows = resolve_vram_visible_rows(&snapshot, &state);
        assert!(
            rows.contains(&VramVisibleRowKind::Resource(101)),
            "query={query} must match resource 101"
        );
        assert!(
            !rows.contains(&VramVisibleRowKind::Resource(202)),
            "query={query} must not match resource 202"
        );
        let md = format_vram_summary_markdown(inv, &state.vram, strings);
        assert!(
            md.contains("着色器管线图集"),
            "query={query} markdown missing resource 101"
        );
        assert!(
            !md.contains("ShadowMapBuffer"),
            "query={query} markdown should exclude resource 202"
        );
    }

    // 子项小鹤双拼 `cdviqq` 命中 `材质球_PBR`（下标 0），同时保留父资源 101 并过滤掉下标 1。
    state.vram.search_edit.set_text("cdviqq".to_owned());
    let sub_rows = resolve_vram_visible_rows(&snapshot, &state);
    assert!(sub_rows.contains(&VramVisibleRowKind::Resource(101)));
    assert!(sub_rows.contains(&VramVisibleRowKind::SubItem {
        resource_id: 101,
        sub_item_index: 0,
    }));
    assert!(!sub_rows.contains(&VramVisibleRowKind::SubItem {
        resource_id: 101,
        sub_item_index: 1,
    }));
    assert!(!sub_rows.contains(&VramVisibleRowKind::Resource(202)));
}

#[test]
fn devtools_four_panels_follow_global_shuangpin_scheme_changes() {
    let _guard = GlobalPinyinGuard::with_scheme(ShuangpinScheme::Xiaohe);

    // 切换全局双拼方案为紫光双拼（"着色器" -> "uoseqi"）。
    set_global_shuangpin_scheme(ShuangpinScheme::Ziguang);

    // 1. DOM 树
    let nodes = vec![make_dom_node(1, None, "Button", "着色器管线", None, None)];
    let mut state = DevToolsState::new();
    state.search_edit.set_text("uoseqi".to_owned());
    assert_eq!(state.matching_node_indices(&nodes), vec![0]);

    // 2. 控制台
    let entry = make_console_entry(1, "render", "着色器管线就绪");
    state.console_search_edit.set_text("uoseqi".to_owned());
    assert!(state.console_matches_entry(&entry));

    // 3. 样式检查器
    let style_snapshot = make_style_snapshot();
    state.active_tab = DevToolsTab::StylesAndLayout;
    state
        .style_filter_edit
        .set_text("zzz_unmatched_999".to_owned());
    let empty_height = compute_detail_content_height(&style_snapshot, &state);
    state.style_filter_edit.set_text("uoseqi".to_owned());
    assert!(compute_detail_content_height(&style_snapshot, &state) > empty_height);

    // 4. VRAM 面板
    let vram_snapshot = make_vram_snapshot();
    state.active_panel = DevToolsPanel::Vram;
    state.vram.search_edit.set_text("uoseqi".to_owned());
    let rows = resolve_vram_visible_rows(&vram_snapshot, &state);
    assert!(rows.contains(&VramVisibleRowKind::Resource(101)));
    assert!(!rows.contains(&VramVisibleRowKind::Resource(202)));
}
