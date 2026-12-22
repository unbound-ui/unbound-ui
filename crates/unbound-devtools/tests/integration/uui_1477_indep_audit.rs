//! lang-allow: 独立测试审计：DevTools 四类面板 6 套双拼全局切换、多词 AND 与边界测试样本
//! Spec #1477 独立测试子 Agent 增补审计套件（覆盖 DOM / 控制台 / 样式 / VRAM 面板公开契约）。

use std::sync::{Arc, Mutex, MutexGuard};

use rustc_hash::FxHashMap;
use unbound_devtools::{
    BoxModelMetrics, ConsoleLevel, ConsoleSource, DevToolsConsoleEntry, DevToolsNodeItem,
    DevToolsPanel, DevToolsSelectedDetail, DevToolsSnapshot, DevToolsState, DevToolsTab,
    StyleProperty, StylePropertyGroup, VramVisibleRowKind, compute_detail_content_height,
    resolve_vram_visible_rows,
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
    PinyinConfig, ShuangpinScheme, global_pinyin_config, global_pinyin_epoch,
    set_global_pinyin_config, set_global_shuangpin_scheme,
};

static DEVTOOLS_GLOBAL_PINYIN_LOCK: Mutex<()> = Mutex::new(());

struct GlobalPinyinGuard {
    previous: PinyinConfig,
    _lock: MutexGuard<'static, ()>,
}

impl GlobalPinyinGuard {
    fn lock() -> Self {
        let lock = DEVTOOLS_GLOBAL_PINYIN_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let previous = global_pinyin_config();
        set_global_pinyin_config(PinyinConfig::new());
        Self {
            previous,
            _lock: lock,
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
            title: "Surface".to_owned(),
            properties: vec![StyleProperty {
                name: "表面材质".to_owned(),
                value: "#38BDF8".to_owned(),
                swatch_rgba: Some([56, 189, 248, 255]),
            }],
        },
        StylePropertyGroup {
            title: "Policy".to_owned(),
            properties: vec![StyleProperty {
                name: "安全策略".to_owned(),
                value: "strict-mode".to_owned(),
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
            primitive_count: 2,
            exploded_layer: 0,
            z_band: unbound_devtools::ExplodedZBand::default(),
        }),
        ..DevToolsSnapshot::default()
    }
}

fn make_vram_snapshot() -> DevToolsSnapshot {
    let mut category_bytes = [0u64; 12];
    category_bytes[VramCategory::ImageAtlas.index()] = 4 * 1024 * 1024;
    category_bytes[VramCategory::GlyphAtlas.index()] = 2 * 1024 * 1024;

    let resources = vec![
        VramResourceSummary {
            id: 301,
            kind: VramResourceKind::ImageAtlasPage,
            category: VramCategory::ImageAtlas,
            debug_label: Some("表面材质图集".to_owned()),
            format: "R8G8B8A8_SRGB".to_owned(),
            width: 1024,
            height: 1024,
            allocation_bytes: 4 * 1024 * 1024,
            estimated_bytes: 4 * 1024 * 1024,
            is_estimated_only: false,
            bindless_slot: Some(12),
            layer_index: Some(0),
            occupancy_ratio: Some(0.5),
            sub_item_count: 1,
            previewable: true,
            unsampleable_reason: None,
            generation: 1,
        },
        VramResourceSummary {
            id: 302,
            kind: VramResourceKind::GlyphAtlasPage,
            category: VramCategory::GlyphAtlas,
            debug_label: Some("安全策略缓存".to_owned()),
            format: "R8_UNORM".to_owned(),
            width: 512,
            height: 512,
            allocation_bytes: 2 * 1024 * 1024,
            estimated_bytes: 2 * 1024 * 1024,
            is_estimated_only: false,
            bindless_slot: None,
            layer_index: Some(0),
            occupancy_ratio: Some(0.3),
            sub_item_count: 0,
            previewable: true,
            unsampleable_reason: None,
            generation: 1,
        },
    ];
    let mut vram_sub_items = FxHashMap::default();
    vram_sub_items.insert(
        301,
        Arc::from(vec![VramSubItem {
            label: "高光贴图".to_owned(),
            pixel_rect: VramSubItemRect {
                x: 0,
                y: 0,
                width: 32,
                height: 32,
            },
            uv_rect: [0.0, 0.0, 0.03125, 0.03125],
            bytes: 4096,
            meta: "RGBA8".to_owned(),
        }]),
    );
    DevToolsSnapshot {
        viewport: Vec2::new(1280.0, 800.0),
        vram_inventory: Some(GpuVramInventorySnapshot {
            ledger: GpuMemoryLedger::default(),
            category_bytes,
            pipeline_internal_bytes: 128 * 1024,
            staging_breakdown: VramStagingBreakdown::default(),
            budget: VramBudgetSummary {
                tracked_total_bytes: 6 * 1024 * 1024,
                pipeline_internal_bytes: 128 * 1024,
                suballocator_slack_bytes: 0,
                driver_usage_bytes: Some(8 * 1024 * 1024),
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
fn devtools_four_panels_all_six_shuangpin_schemes_switch_immediately() {
    let _guard = GlobalPinyinGuard::lock();

    let nodes = vec![
        make_dom_node(1, None, "Root", "Root", None, None),
        make_dom_node(2, Some(1), "Panel", "表面材质", None, Some("ui.surface")),
        make_dom_node(3, Some(1), "Panel", "安全策略", None, Some("ui.policy")),
    ];
    let entry_surface = make_console_entry(1, "gpu::surface", "更新表面材质配置");
    let entry_policy = make_console_entry(2, "sec::policy", "加载安全策略规则");
    let style_snapshot = make_style_snapshot();
    let vram_snapshot = make_vram_snapshot();

    let mut base_state = DevToolsState::new();
    base_state.active_tab = DevToolsTab::StylesAndLayout;
    base_state
        .style_filter_edit
        .set_text("zzz_unmatched_999".to_owned());
    let style_empty_h = compute_detail_content_height(&style_snapshot, &base_state);

    let all_six = [
        (ShuangpinScheme::Xiaohe, "bnmmcdvi", "anqrcelt", "bbmfcpui"),
        (ShuangpinScheme::Natural, "bcmmclvi", "anqrcelt", "ojqrcelv"),
        (
            ShuangpinScheme::Microsoft,
            "bcmmclvi",
            "ojqrcelv",
            "anqrcelt",
        ),
        (ShuangpinScheme::Sogou, "bcmmclvi", "ojqrcelv", "bbmfcpui"),
        (ShuangpinScheme::Ziguang, "bbmfcpui", "orqlcelt", "bnmmcdvi"),
        (
            ShuangpinScheme::SmartAbc,
            "bzmwclai",
            "ojqpcelt",
            "bbmfcpui",
        ),
    ];

    let mut prev_epoch = global_pinyin_epoch();
    for (scheme, surface_code, policy_code, stale_code) in all_six {
        set_global_shuangpin_scheme(scheme);
        let cur_epoch = global_pinyin_epoch();
        assert!(cur_epoch >= prev_epoch);
        prev_epoch = cur_epoch;

        let mut state = DevToolsState::new();
        state.locale = Locale::EnUs;

        // 1. DOM 树：新方案立即命中对应节点并拒绝旧方案。
        state.search_edit.set_text(surface_code.to_owned());
        assert_eq!(
            state.matching_node_indices(&nodes),
            vec![1],
            "{scheme:?} DOM surface"
        );
        state.search_edit.set_text(policy_code.to_owned());
        assert_eq!(
            state.matching_node_indices(&nodes),
            vec![2],
            "{scheme:?} DOM policy"
        );
        state.search_edit.set_text(stale_code.to_owned());
        assert!(
            state.matching_node_indices(&nodes).is_empty(),
            "{scheme:?} DOM stale"
        );

        // 2. 控制台：新方案立即命中并拒绝旧方案。
        state.console_search_edit.set_text(surface_code.to_owned());
        assert!(
            state.console_matches_entry(&entry_surface),
            "{scheme:?} console surface"
        );
        assert!(
            !state.console_matches_entry(&entry_policy),
            "{scheme:?} console surface excl"
        );
        state.console_search_edit.set_text(policy_code.to_owned());
        assert!(
            state.console_matches_entry(&entry_policy),
            "{scheme:?} console policy"
        );
        state.console_search_edit.set_text(stale_code.to_owned());
        assert!(
            !state.console_matches_entry(&entry_surface),
            "{scheme:?} console stale"
        );

        // 3. 样式检查器：新方案高度高于空态，旧方案回落至空态高度。
        state.active_panel = DevToolsPanel::Elements;
        state.active_tab = DevToolsTab::StylesAndLayout;
        state.style_filter_edit.set_text(surface_code.to_owned());
        assert!(
            compute_detail_content_height(&style_snapshot, &state) > style_empty_h,
            "{scheme:?} style surface"
        );
        state.style_filter_edit.set_text(policy_code.to_owned());
        assert!(
            compute_detail_content_height(&style_snapshot, &state) > style_empty_h,
            "{scheme:?} style policy"
        );
        state.style_filter_edit.set_text(stale_code.to_owned());
        assert!(
            (compute_detail_content_height(&style_snapshot, &state) - style_empty_h).abs()
                < f32::EPSILON,
            "{scheme:?} style stale"
        );

        // 4. VRAM 面板：新方案精准过滤资源 301 / 302，旧方案不命中。
        state.active_panel = DevToolsPanel::Vram;
        state.vram.search_edit.set_text(surface_code.to_owned());
        let rows_surface = resolve_vram_visible_rows(&vram_snapshot, &state);
        assert!(
            rows_surface.contains(&VramVisibleRowKind::Resource(301)),
            "{scheme:?} vram 301"
        );
        assert!(
            !rows_surface.contains(&VramVisibleRowKind::Resource(302)),
            "{scheme:?} vram !302"
        );

        state.vram.search_edit.set_text(policy_code.to_owned());
        let rows_policy = resolve_vram_visible_rows(&vram_snapshot, &state);
        assert!(
            rows_policy.contains(&VramVisibleRowKind::Resource(302)),
            "{scheme:?} vram 302"
        );
        assert!(
            !rows_policy.contains(&VramVisibleRowKind::Resource(301)),
            "{scheme:?} vram !301"
        );

        state.vram.search_edit.set_text(stale_code.to_owned());
        let rows_stale = resolve_vram_visible_rows(&vram_snapshot, &state);
        assert!(!rows_stale.contains(&VramVisibleRowKind::Resource(301)));
        assert!(!rows_stale.contains(&VramVisibleRowKind::Resource(302)));
    }
}

#[test]
fn devtools_four_panels_multi_term_and_positive_and_negative() {
    let _guard = GlobalPinyinGuard::lock();

    let nodes = vec![
        make_dom_node(1, None, "Root", "Root", None, None),
        make_dom_node(2, Some(1), "Panel", "表面材质", None, Some("ui.surface")),
        make_dom_node(3, Some(1), "Button", "安全策略", None, Some("ui.policy")),
    ];
    let entry = make_console_entry(1, "gpu::surface", "更新表面材质配置");
    let style_snapshot = make_style_snapshot();
    let vram_snapshot = make_vram_snapshot();

    let mut state = DevToolsState::new();
    state.active_tab = DevToolsTab::StylesAndLayout;

    // 1. DOM 树多词 AND：tag + 拼音首字母命中节点 2；跨节点组合词返回空。
    state.search_edit.set_text("Panel bmcz".to_owned());
    assert_eq!(state.matching_node_indices(&nodes), vec![1]);
    state.search_edit.set_text("Panel aqcl".to_owned());
    assert!(state.matching_node_indices(&nodes).is_empty());

    // 2. 控制台多词 AND：target + 正文拼音正向命中；缺词负向淘汰。
    state
        .console_search_edit
        .set_text("surface bmcz".to_owned());
    assert!(state.console_matches_entry(&entry));
    state
        .console_search_edit
        .set_text("surface nonexistent_token".to_owned());
    assert!(!state.console_matches_entry(&entry));

    // 3. 样式检查器多词 AND：属性名拼音 + 属性值正向命中单组；跨组缺词回落空态。
    state
        .style_filter_edit
        .set_text("zzz_unmatched_999".to_owned());
    let empty_h = compute_detail_content_height(&style_snapshot, &state);
    state.style_filter_edit.set_text("");
    let full_h = compute_detail_content_height(&style_snapshot, &state);

    state.style_filter_edit.set_text("bmcz 38bdf8".to_owned());
    let single_h = compute_detail_content_height(&style_snapshot, &state);
    assert!(single_h > empty_h && single_h < full_h);

    state
        .style_filter_edit
        .set_text("bmcz strict-mode".to_owned());
    assert!(
        (compute_detail_content_height(&style_snapshot, &state) - empty_h).abs() < f32::EPSILON
    );

    // 4. VRAM 面板多词 AND：中文首字母 + 格式正向命中 301；跨资源组合词不命中。
    state.active_panel = DevToolsPanel::Vram;
    state.vram.search_edit.set_text("bmcz r8g8b8a8".to_owned());
    let hit_rows = resolve_vram_visible_rows(&vram_snapshot, &state);
    assert!(hit_rows.contains(&VramVisibleRowKind::Resource(301)));
    assert!(!hit_rows.contains(&VramVisibleRowKind::Resource(302)));

    state.vram.search_edit.set_text("bmcz R8_UNORM".to_owned());
    let miss_rows = resolve_vram_visible_rows(&vram_snapshot, &state);
    assert!(!miss_rows.contains(&VramVisibleRowKind::Resource(301)));
    assert!(!miss_rows.contains(&VramVisibleRowKind::Resource(302)));
}

#[test]
fn devtools_four_panels_special_symbols_and_whitespace_boundaries() {
    let _guard = GlobalPinyinGuard::lock();

    let nodes = vec![
        make_dom_node(1, None, "Root", "Root", None, None),
        make_dom_node(2, Some(1), "Panel", "表面材质", None, Some("ui.surface")),
    ];
    let entry = make_console_entry(1, "gpu::surface", "更新表面材质配置");
    let style_snapshot = make_style_snapshot();
    let vram_snapshot = make_vram_snapshot();

    let mut state = DevToolsState::new();
    state.active_tab = DevToolsTab::StylesAndLayout;
    state.style_filter_edit.set_text("");
    let full_style_h = compute_detail_content_height(&style_snapshot, &state);
    state
        .style_filter_edit
        .set_text("zzz_unmatched_999".to_owned());
    let empty_style_h = compute_detail_content_height(&style_snapshot, &state);

    // 1. 纯空白查询在四类面板均等价于未过滤。
    for ws in ["", "   ", "\t\n\r "] {
        state.search_edit.set_text(ws.to_owned());
        assert_eq!(state.visible_tree_row_indices(&nodes), vec![0, 1]);
        assert!(state.matching_node_indices(&nodes).is_empty());

        state.console_search_edit.set_text(ws.to_owned());
        assert!(state.console_matches_entry(&entry));

        state.style_filter_edit.set_text(ws.to_owned());
        assert!(
            (compute_detail_content_height(&style_snapshot, &state) - full_style_h).abs()
                < f32::EPSILON
        );

        state.vram.search_edit.set_text(ws.to_owned());
        let rows = resolve_vram_visible_rows(&vram_snapshot, &state);
        assert!(rows.contains(&VramVisibleRowKind::Resource(301)));
        assert!(rows.contains(&VramVisibleRowKind::Resource(302)));
    }

    // 2. 特殊符号与正则元字符查询不崩溃且在无字面匹配时稳定返回空集。
    for sym in ["!@#$%^&*()[]{}|;:'\"<>?/", "---", "___", "...", "#999999"] {
        state.search_edit.set_text(sym.to_owned());
        assert!(state.matching_node_indices(&nodes).is_empty());

        state.console_search_edit.set_text(sym.to_owned());
        assert!(!state.console_matches_entry(&entry));

        state.style_filter_edit.set_text(sym.to_owned());
        assert!(
            (compute_detail_content_height(&style_snapshot, &state) - empty_style_h).abs()
                < f32::EPSILON
        );

        state.vram.search_edit.set_text(sym.to_owned());
        let rows = resolve_vram_visible_rows(&vram_snapshot, &state);
        assert!(!rows.contains(&VramVisibleRowKind::Resource(301)));
        assert!(!rows.contains(&VramVisibleRowKind::Resource(302)));
    }

    // 3. 合法特殊符号字面量（#HEX 颜色值与 :: 命名空间）保持精确命中。
    state.style_filter_edit.set_text("#38BDF8".to_owned());
    assert!(compute_detail_content_height(&style_snapshot, &state) > empty_style_h);
    state
        .console_search_edit
        .set_text("gpu::surface".to_owned());
    assert!(state.console_matches_entry(&entry));
}
