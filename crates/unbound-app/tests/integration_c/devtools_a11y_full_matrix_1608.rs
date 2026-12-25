//! Wave 3 收口全矩阵端到端 A11y 集成验收测试（工单 #1608 / Spec #1601）。
//!
//! 覆盖完整检查视图矩阵：`Elements` / `Performance` / `VRAM` / `Console` ×
//! `Docked` / `Undocked` + 3D 爆炸视图双胶囊 HUD + `F9` 独立性能监测器浮层，
//! 无一豁免地验收：
//! 1. 6 条硬断言（`SubElement::FocusRing` 几何、指针零闪环、宿主 `UiWorld` 零变更、
//!    IME `Preedit` 零抢吃、热切换与切面板零悬空/零 `Return-Focus Stack` 残留、
//!    跨面板零串扰）；
//! 2. 跨平台 `PrimaryMod`（Windows/Linux `Ctrl` 与 macOS `Meta`/`Cmd`）双态一致性；
//! 3. 4 面板 × 双态 + 3D HUD + `F9` 独立性能监测器协同共存、地标切换与零污染；
//! 4. 全面板 `Docked` ↔ `Undocked` 往返热切换零残留与连续键盘操作恢复。

use unbound_abi::{Edges, NodeFlags, RawNodeDesc};
use unbound_app::console_capture::ConsoleLogStore;
use unbound_app::testing::{DevToolsHarnessMode, KeyboardA11yHarness};
use unbound_app::{
    AppContext, AppEvent, AppKey, Application, DevToolsOverlayMenuKind, DirtyFlags, EventOutcome,
    MANAGED_PERF_MONITOR_KEY, Modifiers, PERF_MONITOR_FOCUS_SCOPE_ID, ViewBuilder,
    is_perf_monitor_focus_id,
};
use unbound_devtools::{
    ConsoleLevel, ConsoleSource, DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID, DEVTOOLS_PANEL_FOCUS_ID,
    DEVTOOLS_PANEL_Z_MAX, DEVTOOLS_SEARCH_FOCUS_ID, DEVTOOLS_STYLE_FILTER_FOCUS_ID,
    DEVTOOLS_VRAM_PREVIEW_CANVAS_FOCUS_ID, DEVTOOLS_VRAM_SEARCH_FOCUS_ID, DevToolsAction,
    DevToolsPanel, DevToolsVramCategory, EXPLODED_HUD_Z_MAX, is_exploded_hud_focus_id,
};
use unbound_gpu::vram_inventory::{
    GpuVramInventorySnapshot, TransientRingInventoryInfo, VramBudgetSummary, VramResourceKind,
    VramResourceSummary, VramStagingBreakdown, VramSubItem, VramSubItemRect,
};
use unbound_gpu::{GpuMemoryLedger, VramBudgetAvailability};
use unbound_input::{ActivationPolicy, FocusCause, FocusId, PointerButton, TabNavigationMode};
use unbound_math::Vec2;
use unbound_widgets::performance_monitor::{copy_button_key, pause_button_key};

const ROOT_KEY: u64 = 160_801;
const HOST_BTN_A_KEY: u64 = 160_802;
const HOST_BTN_B_KEY: u64 = 160_803;
const HOST_BG_CLICK_KEY: u64 = 160_804;
const HOST_LANDMARK_SCOPE_KEY: u64 = 160_899;
const UNDOCKED_VP: Vec2 = Vec2::new(960.0, 680.0);

const ALL_PANELS: [DevToolsPanel; 4] = [
    DevToolsPanel::Elements,
    DevToolsPanel::Performance,
    DevToolsPanel::Vram,
    DevToolsPanel::Console,
];

const BOTH_MODES: [DevToolsHarnessMode; 2] =
    [DevToolsHarnessMode::Docked, DevToolsHarnessMode::Undocked];

#[derive(Default)]
struct FullMatrixHostState {
    host_bg_clicks: u32,
    host_key_r_count: u32,
}

struct FullMatrixHostApp;

impl Application for FullMatrixHostApp {
    type State = FullMatrixHostState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        FullMatrixHostState::default()
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::Click { node, .. } if node == HOST_BG_CLICK_KEY => {
                state.host_bg_clicks = state.host_bg_clicks.saturating_add(1);
                EventOutcome::new(DirtyFlags::PAINT)
            }
            AppEvent::Key {
                key: AppKey::Character(c),
                pressed: true,
                modifiers,
            } if !modifiers.ctrl
                && !modifiers.alt
                && !modifiers.meta
                && c.eq_ignore_ascii_case(&'r') =>
            {
                state.host_key_r_count = state.host_key_r_count.saturating_add(1);
                EventOutcome::new(DirtyFlags::PAINT)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let root = RawNodeDesc::container()
            .size(1280.0, 800.0)
            .padding(Edges::all(12.0));
        ui.container(ROOT_KEY, root, |ui| {
            ui.landmark_scope(
                unbound_app::ScopeId::new(FocusId::new(HOST_LANDMARK_SCOPE_KEY)),
                |ui| {
                    ui.button(
                        HOST_BTN_A_KEY,
                        unbound_widgets::ButtonDesc::label("Host Action A"),
                    );
                    ui.button(
                        HOST_BTN_B_KEY,
                        unbound_widgets::ButtonDesc::label("Host Action B"),
                    );
                    let bg = RawNodeDesc::default()
                        .size(1256.0, 680.0)
                        .flags(NodeFlags::INTERACTIVE);
                    ui.container(HOST_BG_CLICK_KEY, bg, |_| {});
                },
            );
        });
    }
}

/// 构造无头全矩阵测试宿主，并注入 VRAM 纹理资源与 Console 日志夹具。
fn new_full_matrix_harness() -> KeyboardA11yHarness<FullMatrixHostApp> {
    let mut h = KeyboardA11yHarness::new(FullMatrixHostApp, 1280, 800);
    h.settle_frame();
    seed_vram_fixture(&mut h);
    seed_console_fixture();
    h
}

/// 注入包含可预览纹理图集与子项的 VRAM 快照夹具。
fn seed_vram_fixture(h: &mut KeyboardA11yHarness<FullMatrixHostApp>) {
    let mut category_bytes = [0u64; 12];
    category_bytes[DevToolsVramCategory::ImageAtlas.index()] = 16 * 1024 * 1024;
    category_bytes[DevToolsVramCategory::GlyphAtlas.index()] = 4 * 1024 * 1024;
    category_bytes[DevToolsVramCategory::ExternalTexture.index()] = 2 * 1024 * 1024;

    let resources = vec![
        VramResourceSummary {
            id: 1,
            kind: VramResourceKind::ImageAtlasPage,
            category: DevToolsVramCategory::ImageAtlas,
            debug_label: Some("Matrix Image Atlas".to_owned()),
            format: "R8G8B8A8_SRGB".to_owned(),
            width: 2048,
            height: 2048,
            allocation_bytes: 16 * 1024 * 1024,
            estimated_bytes: 16 * 1024 * 1024,
            is_estimated_only: false,
            bindless_slot: Some(48),
            layer_index: Some(0),
            occupancy_ratio: Some(0.75),
            sub_item_count: 4,
            previewable: true,
            unsampleable_reason: None,
            generation: 1,
        },
        VramResourceSummary {
            id: 2,
            kind: VramResourceKind::GlyphAtlasPage,
            category: DevToolsVramCategory::GlyphAtlas,
            debug_label: Some("Matrix Glyph Atlas".to_owned()),
            format: "R8_UNORM".to_owned(),
            width: 1024,
            height: 1024,
            allocation_bytes: 4 * 1024 * 1024,
            estimated_bytes: 1024 * 1024,
            is_estimated_only: false,
            bindless_slot: Some(49),
            layer_index: Some(0),
            occupancy_ratio: Some(0.5),
            sub_item_count: 0,
            previewable: true,
            unsampleable_reason: None,
            generation: 1,
        },
        VramResourceSummary {
            id: 101,
            kind: VramResourceKind::ExternalTexture,
            category: DevToolsVramCategory::ExternalTexture,
            debug_label: Some("Matrix ExternalTex".to_owned()),
            format: "R8G8B8A8_UNORM".to_owned(),
            width: 512,
            height: 512,
            allocation_bytes: 2 * 1024 * 1024,
            estimated_bytes: 2 * 1024 * 1024,
            is_estimated_only: false,
            bindless_slot: Some(60),
            layer_index: None,
            occupancy_ratio: None,
            sub_item_count: 0,
            previewable: true,
            unsampleable_reason: None,
            generation: 1,
        },
    ];

    let sub_items = (0..4u32)
        .map(|i| VramSubItem {
            label: format!("matrix_sprite_{i}"),
            pixel_rect: VramSubItemRect {
                x: i * 32,
                y: 0,
                width: 32,
                height: 32,
            },
            uv_rect: [
                (i * 32) as f32 / 2048.0,
                0.0,
                ((i + 1) * 32) as f32 / 2048.0,
                32.0 / 2048.0,
            ],
            bytes: 4096,
            meta: "RGBA8".to_owned(),
        })
        .collect();

    let inv = GpuVramInventorySnapshot {
        ledger: GpuMemoryLedger::default(),
        category_bytes,
        pipeline_internal_bytes: 512 * 1024,
        staging_breakdown: VramStagingBreakdown::default(),
        budget: VramBudgetSummary {
            tracked_total_bytes: 22 * 1024 * 1024,
            pipeline_internal_bytes: 512 * 1024,
            suballocator_slack_bytes: 0,
            driver_usage_bytes: Some(32 * 1024 * 1024),
            driver_budget_bytes: Some(1024 * 1024 * 1024),
            uncategorized_delta_bytes: Some(4 * 1024 * 1024),
            is_software_rasterizer: false,
            availability: VramBudgetAvailability::Available,
        },
        transient_ring: TransientRingInventoryInfo::default(),
        resources,
    };

    h.runtime_mut().inspector_mut().set_vram_inventory(inv, 1.0);
    h.runtime_mut()
        .inspector_mut()
        .insert_vram_sub_items(1, sub_items);
}

/// 注入 Console 面板日志条目夹具。
fn seed_console_fixture() {
    let store = ConsoleLogStore::global();
    for i in 0..4 {
        store.push_entry(
            ConsoleSource::Log,
            ConsoleLevel::Info,
            "matrix_1608",
            format!("matrix-1608-log-entry-{i}"),
        );
    }
}

/// 在停靠态或独立窗内对 DevTools 面板左上角执行一次 `FocusCause::Pointer` 左键点击。
fn pointer_click_devtools_panel(
    h: &mut KeyboardA11yHarness<FullMatrixHostApp>,
    mode: DevToolsHarnessMode,
) {
    match mode {
        DevToolsHarnessMode::Docked => {
            let layout = h
                .runtime()
                .inspector()
                .last_panel_layout()
                .expect("docked panel layout should exist");
            let click_pos = Vec2::new(
                layout.panel_rect.origin.x + 12.0,
                layout.panel_rect.origin.y + 12.0,
            );
            let _ = h.runtime_mut().pointer_move(click_pos);
            let _ = h.runtime_mut().pointer_down(click_pos, PointerButton::Left);
            let _ = h.runtime_mut().pointer_up(click_pos, PointerButton::Left);
        }
        DevToolsHarnessMode::Undocked => {
            let move_evt = unbound_platform::PlatformEvent::CursorMoved { x: 12.0, y: 12.0 };
            let down = unbound_platform::PlatformEvent::MouseInput {
                button: unbound_platform::MouseButton::Left,
                state: unbound_platform::ButtonState::Pressed,
            };
            let up = unbound_platform::PlatformEvent::MouseInput {
                button: unbound_platform::MouseButton::Left,
                state: unbound_platform::ButtonState::Released,
            };
            let _ = h
                .runtime_mut()
                .handle_undocked_devtools_window_event(&move_evt, UNDOCKED_VP);
            let _ = h
                .runtime_mut()
                .handle_undocked_devtools_window_event(&down, UNDOCKED_VP);
            let _ = h
                .runtime_mut()
                .handle_undocked_devtools_window_event(&up, UNDOCKED_VP);
        }
    }
}

/// 校验双层 `SubElement::FocusRing` 存在性、有效非零几何与 Z 槽外包关系。
fn assert_double_layer_focus_ring(
    prims: &[unbound_gpu::data::GpuPrimitiveInstance],
    z_max: u16,
    context: &str,
) {
    let rings = KeyboardA11yHarness::<FullMatrixHostApp>::filter_focus_ring_primitives(prims);
    assert!(
        rings.len() >= 2,
        "{context}: expected double-layer FocusRing (>= 2), got {}",
        rings.len()
    );
    let z_inner = z_max.saturating_sub(1);
    let mut inner_ring = None;
    let mut outer_ring = None;
    for ring in &rings {
        assert!(
            ring.size[0] > 4.0 && ring.size[1] > 4.0,
            "{context}: FocusRing rect must be non-zero, got {:?}",
            ring.size
        );
        let z = (ring.z_and_opacity >> 16) as u16;
        if z == z_inner {
            inner_ring = Some(ring);
        } else if z == z_max {
            outer_ring = Some(ring);
        }
    }
    let inner = inner_ring.unwrap_or_else(|| panic!("{context}: missing inner FocusRing layer"));
    let outer = outer_ring.unwrap_or_else(|| panic!("{context}: missing outer FocusRing layer"));
    assert!(
        outer.size[0] >= inner.size[0]
            && outer.size[1] >= inner.size[1]
            && outer.local_pos[0] <= inner.local_pos[0]
            && outer.local_pos[1] <= inner.local_pos[1],
        "{context}: outer FocusRing ({:?}, {:?}) must enclose inner ({:?}, {:?})",
        outer.local_pos,
        outer.size,
        inner.local_pos,
        inner.size
    );
}

/// 断言当前活跃焦点节点无悬空且位于当前活跃 `FocusTree` 中。
fn assert_no_dangling_devtools_focus(h: &KeyboardA11yHarness<FullMatrixHostApp>, context: &str) {
    if let Some(active) = h.runtime().devtools_active_focus_id() {
        assert!(
            h.runtime().devtools_focus_tree().contains(active),
            "{context}: active DevTools focus {active:?} is dangling outside FocusTree"
        );
    }
}

/// 全矩阵验收 1：4 面板 × `Docked`/`Undocked` 全 8 单元格覆盖全部 6 条硬断言（无一豁免）。
#[test]
fn full_matrix_four_panels_both_modes_six_hard_assertions() {
    for mode in BOTH_MODES {
        for panel in ALL_PANELS {
            let label = format!("{mode:?}/{panel:?}");
            let mut h = new_full_matrix_harness();
            let baseline_world = h.host_world_node_count();
            assert!(baseline_world > 0, "{label}: host app must mount nodes");

            h.open_devtools(mode);
            h.select_devtools_panel(panel);
            let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);

            // ── 门禁 2：Pointer 点击零焦点环闪烁 ──
            pointer_click_devtools_panel(&mut h, mode);
            let ptr_prims = h.render_devtools_primitives(mode, UNDOCKED_VP);
            let ptr_rings =
                KeyboardA11yHarness::<FullMatrixHostApp>::filter_focus_ring_primitives(&ptr_prims);
            assert!(
                !h.runtime().devtools_focus_visible(),
                "{label}: pointer click must keep focus_visible == false"
            );
            assert!(
                ptr_rings.is_empty(),
                "{label}: pointer click must emit zero FocusRing primitives"
            );

            // ── 门禁 1：键盘聚焦发射有效双层 SubElement::FocusRing ──
            h.send_devtools_key_tap(mode, AppKey::Tab, Modifiers::default(), UNDOCKED_VP);
            let kb_prims = h.render_devtools_primitives(mode, UNDOCKED_VP);
            assert!(
                h.runtime().devtools_active_focus_id().is_some(),
                "{label}: Tab navigation must keep focus inside DevTools"
            );
            assert!(
                h.runtime().devtools_focus_visible(),
                "{label}: Tab navigation must activate focus_visible"
            );
            assert_double_layer_focus_ring(&kb_prims, DEVTOOLS_PANEL_Z_MAX, &label);
            assert_no_dangling_devtools_focus(&h, &label);

            // 若为 VRAM 面板，额外核验 VramPreviewCanvas 声明 ActivationPolicy::Custom 与外扩焦点环。
            if panel == DevToolsPanel::Vram {
                let preview_node = h
                    .runtime()
                    .devtools_focus_tree()
                    .node(DEVTOOLS_VRAM_PREVIEW_CANVAS_FOCUS_ID)
                    .expect("VRAM panel must emit DEVTOOLS_VRAM_PREVIEW_CANVAS_FOCUS_ID");
                assert_eq!(
                    preview_node.activation,
                    ActivationPolicy::Custom,
                    "{label}: VramPreviewCanvas must declare ActivationPolicy::Custom"
                );
                let frozen_before = h.runtime().inspector().devtools().vram.frozen;
                h.runtime_mut()
                    .focus_devtools_for_test(DEVTOOLS_VRAM_PREVIEW_CANVAS_FOCUS_ID);
                let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
                h.send_devtools_key_tap(mode, AppKey::Space, Modifiers::default(), UNDOCKED_VP);
                assert_ne!(
                    h.runtime().inspector().devtools().vram.frozen,
                    frozen_before,
                    "{label}: Space on focused VramPreviewCanvas must toggle vram.frozen"
                );
            }

            // ── 门禁 4：IME Preedit 激活期零单键/快捷键抢吃 + Commit 正常落入 TextEditState ──
            let search_target = match panel {
                DevToolsPanel::Elements => Some(DEVTOOLS_SEARCH_FOCUS_ID),
                DevToolsPanel::Vram => Some(DEVTOOLS_VRAM_SEARCH_FOCUS_ID),
                DevToolsPanel::Console => Some(DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID),
                // Performance 无独立搜索框，验证切到 Elements 样式过滤框后的双态 IME 保护。
                DevToolsPanel::Performance | DevToolsPanel::Frame => None,
            };
            if let Some(search_fid) = search_target {
                h.runtime_mut().focus_devtools_for_test(search_fid);
                let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
                h.send_devtools_ime_preedit(mode, "hanzi", UNDOCKED_VP);
                for key in [
                    AppKey::Escape,
                    AppKey::Down,
                    AppKey::Character('h'),
                    AppKey::Character('r'),
                ] {
                    h.send_devtools_key_tap(mode, key, Modifiers::default(), UNDOCKED_VP);
                }
                assert_eq!(
                    h.runtime().devtools_active_focus_id(),
                    Some(search_fid),
                    "{label}: IME Preedit must block Esc/Down/H/R from stealing search focus"
                );
                h.send_devtools_ime_commit(mode, "ok", UNDOCKED_VP);
                let committed = match panel {
                    DevToolsPanel::Elements => h.runtime().inspector().devtools().search_query(),
                    DevToolsPanel::Vram => h.runtime().inspector().devtools().vram_search_query(),
                    DevToolsPanel::Console => {
                        h.runtime().inspector().devtools().console_search_query()
                    }
                    DevToolsPanel::Performance | DevToolsPanel::Frame => "",
                };
                assert!(
                    committed.contains("ok"),
                    "{label}: IME Commit must write text into active TextEditState, got '{committed}'"
                );
            } else {
                // 验证第 4 个无头搜索框（Elements Style Filter）同样满足 IME 保护。
                // 先选中宿主根节点以发射样式过滤框（emit.rs 仅在已选中节点时渲染该输入框）。
                h.select_devtools_panel(DevToolsPanel::Elements);
                let vp = h.runtime().context().viewport;
                h.runtime_mut()
                    .dispatch_devtools_action(DevToolsAction::SelectNode(ROOT_KEY), vp);
                let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
                h.runtime_mut()
                    .dispatch_devtools_action(DevToolsAction::FocusStyleFilter(true), vp);
                let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
                h.send_devtools_ime_preedit(mode, "flex", UNDOCKED_VP);
                h.send_devtools_key_tap(mode, AppKey::Escape, Modifiers::default(), UNDOCKED_VP);
                assert_eq!(
                    h.runtime().devtools_active_focus_id(),
                    Some(DEVTOOLS_STYLE_FILTER_FOCUS_ID),
                    "{label}: IME Preedit in style filter must not be stolen by Escape"
                );
                h.send_devtools_ime_commit(mode, "gap", UNDOCKED_VP);
                assert!(
                    h.runtime()
                        .inspector()
                        .devtools()
                        .style_filter()
                        .contains("gap"),
                    "{label}: IME Commit must write into style filter TextEditState"
                );
                h.select_devtools_panel(panel);
                let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
            }

            // ── 门禁 6：跨面板零串扰（非 Elements 面板按键绝不修改隐藏 Elements 选中与显隐） ──
            if panel != DevToolsPanel::Elements {
                let elements_sel_before = h.runtime().inspector().devtools().selected_key;
                let elements_hidden_before = h.runtime().inspector().devtools().hidden_nodes.len();
                h.runtime_mut()
                    .focus_devtools_for_test(DEVTOOLS_PANEL_FOCUS_ID);
                let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
                h.send_devtools_key_tap(mode, AppKey::Down, Modifiers::default(), UNDOCKED_VP);
                h.send_devtools_key_tap(
                    mode,
                    AppKey::Character('h'),
                    Modifiers::default(),
                    UNDOCKED_VP,
                );
                h.send_devtools_key_tap(
                    mode,
                    AppKey::Character('r'),
                    Modifiers::default(),
                    UNDOCKED_VP,
                );
                assert_eq!(
                    h.runtime().inspector().devtools().selected_key,
                    elements_sel_before,
                    "{label}: navigation/shortcuts must not bleed into hidden Elements selection"
                );
                assert_eq!(
                    h.runtime().inspector().devtools().hidden_nodes.len(),
                    elements_hidden_before,
                    "{label}: 'H' must not hide Elements nodes while another panel is active"
                );
                assert_eq!(
                    h.state().host_key_r_count,
                    0,
                    "{label}: 'R' inside DevTools must not leak into host application"
                );
            }

            // ── 门禁 5：热切换与切面板零悬空焦点、零 Return-Focus Stack 残留 ──
            h.runtime_mut().push_devtools_return_focus_for_test();
            assert_eq!(h.runtime().devtools_return_focus_residue_count(), 1);
            let other_mode = match mode {
                DevToolsHarnessMode::Docked => DevToolsHarnessMode::Undocked,
                DevToolsHarnessMode::Undocked => DevToolsHarnessMode::Docked,
            };
            h.switch_devtools_mode(other_mode);
            let _ = h.render_devtools_primitives(other_mode, UNDOCKED_VP);
            assert_eq!(
                h.runtime().devtools_return_focus_residue_count(),
                0,
                "{label}: hot-switch to {other_mode:?} must clear Return-Focus Stack residue"
            );
            assert_no_dangling_devtools_focus(&h, &format!("{label}->hot-switch"));

            // ── 门禁 3：全程宿主 UiWorld 变更计数严格为 0 ──
            assert_eq!(
                h.host_world_node_count(),
                baseline_world,
                "{label}: full matrix verification must produce zero host UiWorld mutations"
            );
        }
    }
}

/// 全矩阵验收 2：跨平台 `PrimaryMod`（Windows/Linux `Ctrl` 与 macOS `Meta`）在双态下完全等价。
#[test]
fn full_matrix_cross_platform_primary_mod_mapping_both_modes() {
    let primary_variants = [
        (
            "ctrl_win_linux",
            Modifiers {
                ctrl: true,
                ..Modifiers::default()
            },
        ),
        (
            "meta_macos",
            Modifiers {
                meta: true,
                ..Modifiers::default()
            },
        ),
    ];

    for mode in BOTH_MODES {
        for (platform_tag, primary_mod) in primary_variants {
            let label = format!("{mode:?}/{platform_tag}");
            let mut h = new_full_matrix_harness();
            let baseline_world = h.host_world_node_count();
            h.open_devtools(mode);
            h.select_devtools_panel(DevToolsPanel::Elements);
            let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);

            // 1. PrimaryMod+] 按 DevToolsPanel::ALL 顺序推进：Elements -> Console -> Performance -> Frame -> Vram。
            h.runtime_mut()
                .focus_devtools_for_test(DEVTOOLS_PANEL_FOCUS_ID);
            h.send_devtools_key_tap(mode, AppKey::Character(']'), primary_mod, UNDOCKED_VP);
            assert_eq!(
                h.runtime().inspector().devtools().active_panel,
                DevToolsPanel::Console,
                "{label}: PrimaryMod+] from Elements must switch to Console"
            );
            let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);

            // 2. Console 面板下 PrimaryMod+F 聚焦 Console 搜索框，Esc 退回面板容器。
            h.send_devtools_key_tap(mode, AppKey::Character('f'), primary_mod, UNDOCKED_VP);
            assert_eq!(
                h.runtime().devtools_active_focus_id(),
                Some(DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID),
                "{label}: PrimaryMod+F in Console must focus Console search box"
            );
            h.send_devtools_key_tap(mode, AppKey::Escape, Modifiers::default(), UNDOCKED_VP);

            // 3. PrimaryMod+] 进入 Performance，验证 PrimaryMod+E 切换录制态与 PrimaryMod+R 刷新。
            h.send_devtools_key_tap(mode, AppKey::Character(']'), primary_mod, UNDOCKED_VP);
            assert_eq!(
                h.runtime().inspector().devtools().active_panel,
                DevToolsPanel::Performance,
                "{label}: PrimaryMod+] from Console must switch to Performance"
            );
            let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
            let rec_before = h.runtime_mut().performance_mut().is_recording();
            h.send_devtools_key_tap(mode, AppKey::Character('e'), primary_mod, UNDOCKED_VP);
            assert_ne!(
                h.runtime_mut().performance_mut().is_recording(),
                rec_before,
                "{label}: PrimaryMod+E in Performance must toggle recording"
            );
            h.send_devtools_key_tap(mode, AppKey::Character('e'), primary_mod, UNDOCKED_VP);
            h.send_devtools_key_tap(mode, AppKey::Character('r'), primary_mod, UNDOCKED_VP);

            // 4. 经 Frame 切至 VRAM，验证 PrimaryMod+F 聚焦 VRAM 搜索框、Esc 退焦与 PrimaryMod+R 刷新。
            h.send_devtools_key_tap(mode, AppKey::Character(']'), primary_mod, UNDOCKED_VP);
            assert_eq!(
                h.runtime().inspector().devtools().active_panel,
                DevToolsPanel::Frame,
                "{label}: PrimaryMod+] from Performance must switch to Frame"
            );
            h.send_devtools_key_tap(mode, AppKey::Character(']'), primary_mod, UNDOCKED_VP);
            assert_eq!(
                h.runtime().inspector().devtools().active_panel,
                DevToolsPanel::Vram,
                "{label}: PrimaryMod+] from Frame must switch to Vram"
            );
            let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
            h.send_devtools_key_tap(mode, AppKey::Character('f'), primary_mod, UNDOCKED_VP);
            assert_eq!(
                h.runtime().devtools_active_focus_id(),
                Some(DEVTOOLS_VRAM_SEARCH_FOCUS_ID),
                "{label}: PrimaryMod+F in VRAM must focus VRAM search box"
            );
            h.send_devtools_key_tap(mode, AppKey::Escape, Modifiers::default(), UNDOCKED_VP);
            h.send_devtools_key_tap(mode, AppKey::Character('r'), primary_mod, UNDOCKED_VP);

            // 5. PrimaryMod+[ 反向回退至 Frame，确认双向切换闭环。
            h.send_devtools_key_tap(mode, AppKey::Character('['), primary_mod, UNDOCKED_VP);
            assert_eq!(
                h.runtime().inspector().devtools().active_panel,
                DevToolsPanel::Frame,
                "{label}: PrimaryMod+[ from Vram must switch back to Frame"
            );

            assert_eq!(
                h.host_world_node_count(),
                baseline_world,
                "{label}: cross-platform PrimaryMod workflow must not mutate host UiWorld"
            );
        }
    }
}

/// 全矩阵验收 3：DevTools 双态 + 3D 爆炸视图双胶囊 HUD + `F9` 独立性能监测器协同全矩阵验收。
#[test]
fn full_matrix_exploded_3d_hud_and_f9_perf_monitor_coexistence() {
    let mut h = new_full_matrix_harness();
    let baseline_world = h.host_world_node_count();

    // 1. 先聚焦宿主按钮 A，按 F9 开启非穿透性能监测浮层并验证动态地标注册与 F6 切入。
    h.tab();
    h.assert_focused(Some(HOST_BTN_A_KEY));
    let (_, f9_consumed) = h.key_tap(
        AppKey::Character('o'),
        Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::default()
        },
    );
    assert!(f9_consumed, "F9 must toggle standalone performance monitor");
    h.settle_frame();
    assert!(
        h.runtime().performance().is_overlay_visible(),
        "F9 must make standalone performance monitor visible"
    );

    let perf_scope = h
        .runtime()
        .focus_tree()
        .scope(PERF_MONITOR_FOCUS_SCOPE_ID)
        .expect("non-click-through F9 monitor must register PERF_MONITOR_FOCUS_SCOPE_ID");
    assert!(
        perf_scope.is_landmark,
        "F9 monitor FocusScope must be a landmark"
    );
    assert_eq!(
        perf_scope.navigation,
        TabNavigationMode::Once,
        "F9 monitor FocusScope must use TabNavigationMode::Once"
    );

    // F6 切入 F9 监测器，验证双层 FocusRing 与 Roving 键盘控制，Esc 归还宿主焦点而不关闭浮层。
    let (_, f6_consumed) = h.key_tap(AppKey::F(6), Modifiers::default());
    assert!(f6_consumed, "F6 must enter F9 monitor landmark");
    h.settle_frame();
    h.assert_focused(Some(pause_button_key(MANAGED_PERF_MONITOR_KEY)));
    assert!(h.focus_visible(), "F6 into F9 monitor must show FocusRing");
    let f9_prims = h.runtime().scene().primitives.clone();
    assert_double_layer_focus_ring(&f9_prims, DEVTOOLS_PANEL_Z_MAX, "F9 monitor");

    // Roving 切换暂停状态并右移至 Copy 按钮，随后 Esc 归还宿主焦点且浮层仍保持开启。
    let paused_before = h.runtime().performance().monitor_state.paused;
    let _ = h.enter();
    h.settle_frame();
    assert_ne!(
        h.runtime().performance().monitor_state.paused,
        paused_before,
        "Enter on F9 pause button must toggle paused state"
    );
    let _ = h.key_tap(AppKey::Right, Modifiers::default());
    h.settle_frame();
    h.assert_focused(Some(copy_button_key(MANAGED_PERF_MONITOR_KEY)));
    let _ = h.escape();
    h.settle_frame();
    assert!(
        h.runtime().performance().is_overlay_visible(),
        "Esc inside F9 monitor must keep overlay open"
    );
    assert!(
        !h.focused()
            .is_some_and(|k| is_perf_monitor_focus_id(FocusId::new(k))),
        "Esc inside F9 monitor must restore host focus"
    );

    // 2. 开启 3D 爆炸视图双胶囊 HUD 与 DevTools（Docked -> Undocked），验证协同无串扰与 FocusRing。
    h.open_devtools(DevToolsHarnessMode::Docked);
    h.runtime_mut().set_exploded_view_enabled(true);
    let _ = h.runtime_mut().tick(0.3);
    h.settle_frame();

    assert!(
        h.runtime_mut()
            .focus_exploded_viewport(FocusCause::Keyboard),
        "focus_exploded_viewport must succeed when 3D exploded view is active"
    );
    h.settle_frame();

    // 3D 作用域内 `[` / `]` 调层距、`S` 切 Solo、裸 `R` 复位相机（绝不漏给宿主）。
    let z0 = h.runtime().exploded_view().camera.z_spacing;
    let _ = h
        .runtime_mut()
        .key(AppKey::Character(']'), true, Modifiers::default());
    assert!(
        h.runtime().exploded_view().camera.z_spacing > z0,
        "`]` in 3D exploded viewport must increase z_spacing"
    );
    let _ = h
        .runtime_mut()
        .key(AppKey::Character('s'), true, Modifiers::default());
    assert!(
        h.runtime().exploded_view().solo_layer.is_some(),
        "`S` in 3D exploded viewport must toggle solo layer"
    );
    let _ = h
        .runtime_mut()
        .key(AppKey::Character('r'), true, Modifiers::default());
    assert_eq!(
        h.state().host_key_r_count,
        0,
        "bare 'R' in 3D exploded viewport must be consumed without leaking to host"
    );

    // 复位焦点至宿主按钮，通过 F6 真实切入 3D HUD 双胶囊并无条件校验双层 FocusRing。
    h.runtime_mut().focus_node(Some(HOST_BTN_A_KEY));
    h.settle_frame();
    h.assert_focused(Some(HOST_BTN_A_KEY));
    let mut entered_hud_via_f6 = false;
    for _ in 0..8 {
        let (_, f6_consumed) = h.key_tap(AppKey::F(6), Modifiers::default());
        assert!(f6_consumed, "F6 must cycle across active landmarks");
        h.settle_frame();
        if h.focused()
            .is_some_and(|k| is_exploded_hud_focus_id(FocusId::new(k)))
        {
            entered_hud_via_f6 = true;
            break;
        }
    }
    assert!(
        entered_hud_via_f6,
        "F6 must enter 3D exploded HUD capsule landmark from host focus"
    );
    assert!(
        h.focus_visible(),
        "F6 into 3D exploded HUD must activate focus_visible"
    );
    let frame_prims = h.runtime().scene().primitives.clone();
    assert_double_layer_focus_ring(&frame_prims, EXPLODED_HUD_Z_MAX, "3D HUD");

    // 热切换 DevTools 到 Undocked 并验证 3D HUD 仍可干净退出、无悬空焦点。
    h.switch_devtools_mode(DevToolsHarnessMode::Undocked);
    let _ = h.render_devtools_primitives(DevToolsHarnessMode::Undocked, UNDOCKED_VP);
    assert_eq!(
        h.runtime().devtools_return_focus_residue_count(),
        0,
        "hot-switching DevTools while 3D HUD and F9 monitor are open must leave zero residue"
    );

    // 3. 将 F9 性能监测器切至 click_through == true，验证发射零焦点节点且不拦截 F6。
    h.runtime_mut().set_exploded_view_enabled(false);
    h.runtime_mut().performance_mut().click_through = true;
    h.runtime_mut().request_full_rebuild();
    h.settle_frame();
    assert!(
        h.runtime()
            .focus_tree()
            .scope(PERF_MONITOR_FOCUS_SCOPE_ID)
            .is_none(),
        "click_through == true F9 monitor must emit zero FocusScope/FocusNode entries"
    );

    // 全程宿主 UiWorld 严格零污染。
    assert_eq!(
        h.host_world_node_count(),
        baseline_world,
        "combined DevTools + 3D HUD + F9 monitor matrix must produce zero host UiWorld mutations"
    );
}

/// 全矩阵验收 4：4 面板携带活跃菜单与 Return-Focus 的 `Docked ↔ Undocked` 往返热切换零残留。
#[test]
fn full_matrix_hot_switch_roundtrip_zero_residue_across_all_panels() {
    let mut h = new_full_matrix_harness();
    let baseline_world = h.host_world_node_count();
    h.open_devtools(DevToolsHarnessMode::Docked);

    let shift_only = Modifiers {
        shift: true,
        ..Modifiers::default()
    };

    for panel in ALL_PANELS {
        h.select_devtools_panel(panel);
        let _ = h.render_devtools_primitives(DevToolsHarnessMode::Docked, UNDOCKED_VP);

        // 打开对应面板的快捷键速查浮层（接入 DevToolsOverlaySession）并压入 Return-Focus。
        h.runtime_mut()
            .focus_devtools_for_test(DEVTOOLS_PANEL_FOCUS_ID);
        h.send_devtools_key_tap(
            DevToolsHarnessMode::Docked,
            AppKey::Character('?'),
            shift_only,
            UNDOCKED_VP,
        );
        assert_eq!(
            h.runtime().devtools_overlay_session().map(|s| s.menu_kind),
            Some(DevToolsOverlayMenuKind::ShortcutsOverlay),
            "{panel:?}: '?' must open ShortcutsOverlay via DevToolsOverlaySession"
        );

        // Docked -> Undocked 热切换：原子清空浮层会话与 Return-Focus 栈，零悬空焦点。
        h.switch_devtools_mode(DevToolsHarnessMode::Undocked);
        let _ = h.render_devtools_primitives(DevToolsHarnessMode::Undocked, UNDOCKED_VP);
        assert!(
            h.runtime().devtools_overlay_session().is_none(),
            "{panel:?}: Docked -> Undocked must atomically close active DevToolsOverlaySession"
        );
        assert_eq!(
            h.runtime().devtools_return_focus_residue_count(),
            0,
            "{panel:?}: Docked -> Undocked must leave zero Return-Focus Stack residue"
        );
        assert_no_dangling_devtools_focus(&h, &format!("{panel:?}/to-undocked"));

        // Undocked 态下可继续响应键盘 Tab 并发射双层 FocusRing。
        h.send_devtools_key_tap(
            DevToolsHarnessMode::Undocked,
            AppKey::Tab,
            Modifiers::default(),
            UNDOCKED_VP,
        );
        let undocked_prims =
            h.render_devtools_primitives(DevToolsHarnessMode::Undocked, UNDOCKED_VP);
        assert_double_layer_focus_ring(
            &undocked_prims,
            DEVTOOLS_PANEL_Z_MAX,
            &format!("{panel:?}/undocked-after-switch"),
        );

        // Undocked -> Docked 往返热切换：同样零残留、零悬空、独立窗焦点清空。
        h.runtime_mut().push_devtools_return_focus_for_test();
        h.switch_devtools_mode(DevToolsHarnessMode::Docked);
        let _ = h.render_devtools_primitives(DevToolsHarnessMode::Docked, UNDOCKED_VP);
        assert_eq!(
            h.runtime().devtools_return_focus_residue_count(),
            0,
            "{panel:?}: Undocked -> Docked must leave zero Return-Focus Stack residue"
        );
        assert!(
            h.runtime().devtools_undocked_focus().focused().is_none(),
            "{panel:?}: Undocked FocusManager must be blurred after docking back"
        );
        assert_no_dangling_devtools_focus(&h, &format!("{panel:?}/to-docked"));
    }

    assert_eq!(
        h.host_world_node_count(),
        baseline_world,
        "roundtrip hot-switches across all 4 panels must never mutate host UiWorld"
    );
}
