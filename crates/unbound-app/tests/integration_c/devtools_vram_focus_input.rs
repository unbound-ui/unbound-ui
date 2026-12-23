//! DevTools 显存视图（VRAM）三地标焦点体系与成体系键鼠交互闭环双态门禁（工单 #1604）。
//!
//! 参数化覆盖 `DevToolsHarnessMode::Docked` 与 `DevToolsHarnessMode::Undocked` 双模式：
//! 1. 3 个 `F6` 地标分区（左栏资源树表、右上纹理预览画布、右下属性卡）与顶部工具栏 `FocusScope.roving`
//!    单停点；纹理预览画布外扩 `FocusVisualMargin` 焦点环绝不遮挡纹理像素；
//! 2. 左栏资源树表严守容器级单 `FocusNode` + `ActiveDescendant` + 布局后 `BringIntoView`，覆盖方向键 /
//!    `Home`/`End`/`PageUp`/`PageDown`、Tree 模式左右键与 `Enter`/`Space` 折展、列表行双击折展、
//!    `Shift` 连续多选与 `PrimaryMod` 离散多选；
//! 3. 纹理预览画布 `ActivationPolicy::Custom`（仅聚焦画布时 `Space` 冻结/解冻，不误伤普通按钮）、中键与
//!    左键拖拽平移、`+`/`-`/`0`/`Alt+1` 缩放复位、`1–5` 通道切换、`B`/`O`/方向键平移与 `PrimaryMod+R` 刷新；
//! 4. 资源行、预览画布与属性卡右键及 `Shift+F10`/`ContextMenu` 上下文菜单接入 `DevToolsOverlaySession`，
//!    且全程零宿主 `UiWorld` 污染。

use unbound_abi::{Edges, NodeFlags, RawNodeDesc};
use unbound_app::testing::{DevToolsHarnessMode, KeyboardA11yHarness};
use unbound_app::{
    AppContext, AppEvent, AppKey, Application, DirtyFlags, EventOutcome, Modifiers, ViewBuilder,
};
use unbound_devtools::{
    DEVTOOLS_PANEL_Z_MAX, DEVTOOLS_VRAM_LIST_FOCUS_ID, DEVTOOLS_VRAM_PREVIEW_CANVAS_FOCUS_ID,
    DEVTOOLS_VRAM_PROPS_FOCUS_ID, DEVTOOLS_VRAM_TOOLBAR_SCOPE_ID, DevToolsContextTarget,
    DevToolsPanel, DevToolsVramCategory, VRAM_PAGE_SOFT_CAP, VRAM_ROW_HEIGHT, VramChannelFilter,
    VramSelection, VramViewMode, VramVisibleRowKind, compute_panel_layout,
    devtools_vram_preview_canvas_key, devtools_vram_row_key, devtools_vram_view_mode_key,
    emit_devtools_panel, resolve_vram_visible_rows, vram_props_area_rect,
};
use unbound_gpu::vram_inventory::{
    GpuVramInventorySnapshot, TransientRingInventoryInfo, VramBudgetSummary, VramResourceKind,
    VramResourceSummary, VramStagingBreakdown, VramSubItem, VramSubItemRect,
};
use unbound_gpu::{GpuMemoryLedger, VramBudgetAvailability};
use unbound_input::{ActivationPolicy, FocusId, PointerButton};
use unbound_math::Vec2;

const ROOT_KEY: u64 = 9601;
const CHILD_KEY: u64 = 9602;
const UNDOCKED_VP: Vec2 = Vec2::new(960.0, 680.0);

#[derive(Default)]
struct VramGateState;

struct VramGateApp;

impl Application for VramGateApp {
    type State = VramGateState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        VramGateState
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let root = RawNodeDesc::container()
            .size(1280.0, 800.0)
            .padding(Edges::all(12.0));
        ui.container(ROOT_KEY, root, |ui| {
            let child = RawNodeDesc::default()
                .size(140.0, 36.0)
                .flags(NodeFlags::INTERACTIVE);
            ui.container(CHILD_KEY, child, |_| {});
        });
    }
}

fn seed_vram_inventory(
    h: &mut KeyboardA11yHarness<VramGateApp>,
    extra_resources: usize,
    sub_item_count: usize,
) {
    let mut category_bytes = [0u64; 12];
    category_bytes[DevToolsVramCategory::ImageAtlas.index()] = 16 * 1024 * 1024;
    category_bytes[DevToolsVramCategory::GlyphAtlas.index()] = 4 * 1024 * 1024;
    category_bytes[DevToolsVramCategory::ExternalTexture.index()] =
        extra_resources as u64 * 1024 * 1024;

    let mut resources = vec![
        VramResourceSummary {
            id: 1,
            kind: VramResourceKind::ImageAtlasPage,
            category: DevToolsVramCategory::ImageAtlas,
            debug_label: Some("Main Image Atlas".to_owned()),
            format: "R8G8B8A8_SRGB".to_owned(),
            width: 2048,
            height: 2048,
            allocation_bytes: 16 * 1024 * 1024,
            estimated_bytes: 16 * 1024 * 1024,
            is_estimated_only: false,
            bindless_slot: Some(48),
            layer_index: Some(0),
            occupancy_ratio: Some(0.75),
            sub_item_count: sub_item_count as u32,
            previewable: true,
            unsampleable_reason: None,
            generation: 1,
        },
        VramResourceSummary {
            id: 2,
            kind: VramResourceKind::GlyphAtlasPage,
            category: DevToolsVramCategory::GlyphAtlas,
            debug_label: Some("Glyph Atlas R8".to_owned()),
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
    ];

    for i in 0..extra_resources {
        let id = 100 + i as u64;
        resources.push(VramResourceSummary {
            id,
            kind: VramResourceKind::ExternalTexture,
            category: DevToolsVramCategory::ExternalTexture,
            debug_label: Some(format!("ExternalTex_{i:02}")),
            format: "R8G8B8A8_UNORM".to_owned(),
            width: 512,
            height: 512,
            allocation_bytes: 1024 * 1024,
            estimated_bytes: 1024 * 1024,
            is_estimated_only: false,
            bindless_slot: Some(60 + i as u32),
            layer_index: None,
            occupancy_ratio: None,
            sub_item_count: 0,
            previewable: true,
            unsampleable_reason: None,
            generation: 1,
        });
    }

    let mut sub_items = Vec::with_capacity(sub_item_count);
    for i in 0..sub_item_count {
        let col = (i % 16) as u32;
        let row = (i / 16) as u32;
        sub_items.push(VramSubItem {
            label: format!("sprite_{i}"),
            pixel_rect: VramSubItemRect {
                x: col * 32,
                y: row * 32,
                width: 32,
                height: 32,
            },
            uv_rect: [
                (col * 32) as f32 / 2048.0,
                (row * 32) as f32 / 2048.0,
                ((col + 1) * 32) as f32 / 2048.0,
                ((row + 1) * 32) as f32 / 2048.0,
            ],
            bytes: 4096,
            meta: "RGBA8".to_owned(),
        });
    }

    let inv = GpuVramInventorySnapshot {
        ledger: GpuMemoryLedger::default(),
        category_bytes,
        pipeline_internal_bytes: 512 * 1024,
        staging_breakdown: VramStagingBreakdown::default(),
        budget: VramBudgetSummary {
            tracked_total_bytes: 20 * 1024 * 1024 + extra_resources as u64 * 1024 * 1024,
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

fn setup_vram_harness(
    mode: DevToolsHarnessMode,
    extra_resources: usize,
    sub_item_count: usize,
) -> KeyboardA11yHarness<VramGateApp> {
    let mut h = KeyboardA11yHarness::new(VramGateApp, 1280, 800);
    h.settle_frame();
    h.open_devtools(mode);
    h.select_devtools_panel(DevToolsPanel::Vram);
    seed_vram_inventory(&mut h, extra_resources, sub_item_count);
    {
        let dt = h.runtime_mut().devtools_state_mut();
        dt.vram
            .expanded_categories
            .insert(DevToolsVramCategory::GlyphAtlas);
        dt.vram
            .expanded_categories
            .insert(DevToolsVramCategory::ImageAtlas);
        dt.vram
            .expanded_categories
            .insert(DevToolsVramCategory::ExternalTexture);
        dt.vram.select_single(VramSelection::Resource(1));
    }
    let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
    h
}

fn send_pointer_click_on_devtools(
    h: &mut KeyboardA11yHarness<VramGateApp>,
    mode: DevToolsHarnessMode,
    pos: Vec2,
    button: PointerButton,
) {
    match mode {
        DevToolsHarnessMode::Docked => {
            let _ = h.runtime_mut().pointer_move(pos);
            let _ = h.runtime_mut().pointer_down(pos, button);
            let _ = h.runtime_mut().pointer_up(pos, button);
        }
        DevToolsHarnessMode::Undocked => {
            let mb = match button {
                PointerButton::Left => unbound_platform::MouseButton::Left,
                PointerButton::Right => unbound_platform::MouseButton::Right,
                PointerButton::Middle => unbound_platform::MouseButton::Middle,
                _ => unbound_platform::MouseButton::Left,
            };
            let mv = unbound_platform::PlatformEvent::CursorMoved {
                x: pos.x as f64,
                y: pos.y as f64,
            };
            let down = unbound_platform::PlatformEvent::MouseInput {
                button: mb,
                state: unbound_platform::ButtonState::Pressed,
            };
            let up = unbound_platform::PlatformEvent::MouseInput {
                button: mb,
                state: unbound_platform::ButtonState::Released,
            };
            let _ = h
                .runtime_mut()
                .handle_undocked_devtools_window_event(&mv, UNDOCKED_VP);
            let _ = h
                .runtime_mut()
                .handle_undocked_devtools_window_event(&down, UNDOCKED_VP);
            let _ = h
                .runtime_mut()
                .handle_undocked_devtools_window_event(&up, UNDOCKED_VP);
        }
    }
}

fn send_pointer_click_with_modifiers_on_devtools(
    h: &mut KeyboardA11yHarness<VramGateApp>,
    mode: DevToolsHarnessMode,
    pos: Vec2,
    button: PointerButton,
    modifiers: Modifiers,
) {
    match mode {
        DevToolsHarnessMode::Docked => {
            h.runtime_mut().set_modifiers(modifiers);
            let _ = h.runtime_mut().pointer_move(pos);
            let _ = h.runtime_mut().pointer_down(pos, button);
            let _ = h.runtime_mut().pointer_up(pos, button);
            h.runtime_mut().set_modifiers(Modifiers::default());
        }
        DevToolsHarnessMode::Undocked => {
            let mods_evt =
                unbound_platform::PlatformEvent::ModifiersChanged(unbound_platform::Modifiers {
                    shift: modifiers.shift,
                    control: modifiers.ctrl,
                    alt: modifiers.alt,
                    meta: modifiers.meta,
                });
            let clear_mods_evt = unbound_platform::PlatformEvent::ModifiersChanged(
                unbound_platform::Modifiers::default(),
            );
            let _ = h
                .runtime_mut()
                .handle_undocked_devtools_window_event(&mods_evt, UNDOCKED_VP);
            send_pointer_click_on_devtools(h, mode, pos, button);
            let _ = h
                .runtime_mut()
                .handle_undocked_devtools_window_event(&clear_mods_evt, UNDOCKED_VP);
        }
    }
}

fn send_pointer_wheel_on_devtools(
    h: &mut KeyboardA11yHarness<VramGateApp>,
    mode: DevToolsHarnessMode,
    pos: Vec2,
    delta: Vec2,
) {
    match mode {
        DevToolsHarnessMode::Docked => {
            let _ = h.runtime_mut().pointer_move(pos);
            let _ = h.runtime_mut().wheel(pos, delta);
        }
        DevToolsHarnessMode::Undocked => {
            let mv = unbound_platform::PlatformEvent::CursorMoved {
                x: pos.x as f64,
                y: pos.y as f64,
            };
            let wheel = unbound_platform::PlatformEvent::MouseWheel {
                delta_x: delta.x as f64,
                delta_y: delta.y as f64,
            };
            let _ = h
                .runtime_mut()
                .handle_undocked_devtools_window_event(&mv, UNDOCKED_VP);
            let _ = h
                .runtime_mut()
                .handle_undocked_devtools_window_event(&wheel, UNDOCKED_VP);
        }
    }
}

fn resolve_preview_canvas_rect(
    h: &KeyboardA11yHarness<VramGateApp>,
    mode: DevToolsHarnessMode,
) -> unbound_math::Rect {
    let vp = match mode {
        DevToolsHarnessMode::Docked => Vec2::new(1280.0, 800.0),
        DevToolsHarnessMode::Undocked => UNDOCKED_VP,
    };
    let mut snap = h
        .runtime()
        .inspector()
        .last_snapshot()
        .cloned()
        .expect("DevTools snapshot must exist");
    snap.viewport = vp;
    let out = emit_devtools_panel(&snap, h.runtime().devtools_state());
    out.output
        .sub_hits
        .iter()
        .find(|hit| hit.node == devtools_vram_preview_canvas_key())
        .map(|hit| hit.bounds)
        .expect("VRAM preview canvas HitRegion must be emitted")
}

fn send_pointer_drag_on_devtools(
    h: &mut KeyboardA11yHarness<VramGateApp>,
    mode: DevToolsHarnessMode,
    start: Vec2,
    end: Vec2,
    button: PointerButton,
) {
    match mode {
        DevToolsHarnessMode::Docked => {
            let _ = h.runtime_mut().pointer_move(start);
            let _ = h.runtime_mut().pointer_down(start, button);
            let _ = h.runtime_mut().pointer_move(end);
            let _ = h.runtime_mut().pointer_up(end, button);
        }
        DevToolsHarnessMode::Undocked => {
            let mb = match button {
                PointerButton::Left => unbound_platform::MouseButton::Left,
                PointerButton::Right => unbound_platform::MouseButton::Right,
                PointerButton::Middle => unbound_platform::MouseButton::Middle,
                _ => unbound_platform::MouseButton::Left,
            };
            let mv1 = unbound_platform::PlatformEvent::CursorMoved {
                x: start.x as f64,
                y: start.y as f64,
            };
            let down = unbound_platform::PlatformEvent::MouseInput {
                button: mb,
                state: unbound_platform::ButtonState::Pressed,
            };
            let mv2 = unbound_platform::PlatformEvent::CursorMoved {
                x: end.x as f64,
                y: end.y as f64,
            };
            let up = unbound_platform::PlatformEvent::MouseInput {
                button: mb,
                state: unbound_platform::ButtonState::Released,
            };
            let _ = h
                .runtime_mut()
                .handle_undocked_devtools_window_event(&mv1, UNDOCKED_VP);
            let _ = h
                .runtime_mut()
                .handle_undocked_devtools_window_event(&down, UNDOCKED_VP);
            let _ = h
                .runtime_mut()
                .handle_undocked_devtools_window_event(&mv2, UNDOCKED_VP);
            let _ = h
                .runtime_mut()
                .handle_undocked_devtools_window_event(&up, UNDOCKED_VP);
        }
    }
}

fn focus_landmark_via_f6(
    h: &mut KeyboardA11yHarness<VramGateApp>,
    mode: DevToolsHarnessMode,
    target: FocusId,
) -> bool {
    for _ in 0..8 {
        if h.runtime().devtools_active_focus_id() == Some(target) {
            return true;
        }
        h.send_devtools_key_tap(mode, AppKey::F(6), Modifiers::default(), UNDOCKED_VP);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
    }
    h.runtime().devtools_active_focus_id() == Some(target)
}

/// 验收 1：三地标 `F6`/`Shift+F6` 循环、工具栏 `FocusScope.roving` 单停点、纹理预览画布外扩 `FocusRing` 零遮挡、零宿主 `UiWorld` 污染。
#[test]
fn vram_landmarks_f6_toolbar_roving_and_outward_preview_focus_ring_both_modes() {
    for mode in [DevToolsHarnessMode::Docked, DevToolsHarnessMode::Undocked] {
        let mut h = setup_vram_harness(mode, 2, 4);
        let baseline_world_len = h.runtime().world().len();

        // 1. F6 必须可顺序循环到达全部 3 个 VRAM 地标。
        let mut visited = Vec::new();
        for _ in 0..6 {
            h.send_devtools_key_tap(mode, AppKey::F(6), Modifiers::default(), UNDOCKED_VP);
            let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
            if let Some(fid) = h.runtime().devtools_active_focus_id() {
                visited.push(fid);
            }
        }
        assert!(
            visited.contains(&DEVTOOLS_VRAM_LIST_FOCUS_ID),
            "{mode:?}: F6 cycle must visit VRAM list landmark, visited={visited:?}"
        );
        assert!(
            visited.contains(&DEVTOOLS_VRAM_PREVIEW_CANVAS_FOCUS_ID),
            "{mode:?}: F6 cycle must visit VRAM preview canvas landmark, visited={visited:?}"
        );
        assert!(
            visited.contains(&DEVTOOLS_VRAM_PROPS_FOCUS_ID),
            "{mode:?}: F6 cycle must visit VRAM properties card landmark, visited={visited:?}"
        );

        // Shift+F6 逆序同样可抵达三个地标。
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        let mut rev_visited = Vec::new();
        for _ in 0..6 {
            h.send_devtools_key_tap(mode, AppKey::F(6), shift, UNDOCKED_VP);
            let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
            if let Some(fid) = h.runtime().devtools_active_focus_id() {
                rev_visited.push(fid);
            }
        }
        assert!(
            rev_visited.contains(&DEVTOOLS_VRAM_LIST_FOCUS_ID)
                && rev_visited.contains(&DEVTOOLS_VRAM_PREVIEW_CANVAS_FOCUS_ID)
                && rev_visited.contains(&DEVTOOLS_VRAM_PROPS_FOCUS_ID),
            "{mode:?}: Shift+F6 must cycle all 3 VRAM landmarks, visited={rev_visited:?}"
        );

        // 2. 顶部工具栏声明为 `FocusScope.roving` 单停点：Tab 跳过同组其余按钮，Right 在组内游走。
        let tree_btn_fid = FocusId::new(devtools_vram_view_mode_key(VramViewMode::Tree));
        assert!(
            h.runtime()
                .devtools_focus_tree()
                .scope(DEVTOOLS_VRAM_TOOLBAR_SCOPE_ID)
                .is_some_and(|s| s.roving.is_some()),
            "{mode:?}: VRAM toolbar scope must declare RovingPolicy"
        );
        // 步进 Tab 直到进入工具栏 roving 组，验证 Right 在组内移动而 Tab 跳出整个工具栏组。
        let mut entered_toolbar = false;
        for _ in 0..24 {
            h.send_devtools_key_tap(mode, AppKey::Tab, Modifiers::default(), UNDOCKED_VP);
            let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
            if let Some(fid) = h.runtime().devtools_active_focus_id()
                && h.runtime().devtools_focus_tree().parent_scope(fid)
                    == Some(DEVTOOLS_VRAM_TOOLBAR_SCOPE_ID)
            {
                entered_toolbar = true;
                break;
            }
        }
        assert!(
            entered_toolbar,
            "{mode:?}: Tab must reach VRAM roving toolbar scope (tree_btn={tree_btn_fid:?})"
        );
        let before_roving = h.runtime().devtools_active_focus_id().unwrap();
        h.send_devtools_key_tap(mode, AppKey::Right, Modifiers::default(), UNDOCKED_VP);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        let after_roving = h.runtime().devtools_active_focus_id().unwrap();
        assert_ne!(
            before_roving, after_roving,
            "{mode:?}: Right arrow must move focus inside VRAM roving toolbar"
        );
        assert_eq!(
            h.runtime().devtools_focus_tree().parent_scope(after_roving),
            Some(DEVTOOLS_VRAM_TOOLBAR_SCOPE_ID),
            "{mode:?}: roving target must stay inside VRAM toolbar scope"
        );
        // 再按一次 Tab 必须离开工具栏 roving 作用域（单停点语义）。
        h.send_devtools_key_tap(mode, AppKey::Tab, Modifiers::default(), UNDOCKED_VP);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        let after_tab_out = h.runtime().devtools_active_focus_id().unwrap();
        assert_ne!(
            h.runtime()
                .devtools_focus_tree()
                .parent_scope(after_tab_out),
            Some(DEVTOOLS_VRAM_TOOLBAR_SCOPE_ID),
            "{mode:?}: Tab must exit VRAM roving toolbar in a single stop"
        );

        // 3. 纹理预览画布键盘聚焦时发射外扩 `FocusVisualMargin::Standard` 焦点环（外框严格包住内框且不遮挡像素）。
        assert!(
            focus_landmark_via_f6(&mut h, mode, DEVTOOLS_VRAM_PREVIEW_CANVAS_FOCUS_ID),
            "{mode:?}: must focus preview canvas via F6"
        );
        let prims = h.render_devtools_primitives(mode, UNDOCKED_VP);
        let rings = KeyboardA11yHarness::<VramGateApp>::filter_focus_ring_primitives(&prims);
        assert!(
            rings.len() >= 2,
            "{mode:?}: keyboard-focused preview canvas must emit outer+inner FocusRing, got {}",
            rings.len()
        );
        let outer = rings
            .iter()
            .find(|p| (p.z_and_opacity >> 16) as u16 == DEVTOOLS_PANEL_Z_MAX)
            .expect("outer focus ring must exist");
        let inner = rings
            .iter()
            .find(|p| (p.z_and_opacity >> 16) as u16 == DEVTOOLS_PANEL_Z_MAX.saturating_sub(1))
            .expect("inner focus ring must exist");
        let preview_canvas_rect = resolve_preview_canvas_rect(&h, mode);
        assert!(
            preview_canvas_rect.size.x > 4.0 && preview_canvas_rect.size.y > 4.0,
            "{mode:?}: preview_canvas_rect must be non-empty, got {preview_canvas_rect:?}"
        );
        assert!(
            outer.size[0] > inner.size[0] && outer.size[1] > inner.size[1],
            "{mode:?}: outward FocusVisualMargin must expand outer ring beyond inner ring: outer={:?} inner={:?}",
            outer.size,
            inner.size
        );
        // 校验外扩焦点环相对实际 preview_canvas_rect 严格向外包络，且内层 1px 衬边内沿不侵入纹理像素区。
        assert!(
            outer.local_pos[0] < preview_canvas_rect.origin.x
                && outer.local_pos[1] < preview_canvas_rect.origin.y
                && outer.local_pos[0] + outer.size[0] > preview_canvas_rect.max().x
                && outer.local_pos[1] + outer.size[1] > preview_canvas_rect.max().y,
            "{mode:?}: outer focus ring must strictly enclose preview_canvas_rect: outer=({:?}, {:?}) canvas={preview_canvas_rect:?}",
            outer.local_pos,
            outer.size
        );
        let inner_w = unbound_theme::ThemeState::default().focus_ring_widths().1;
        assert!(
            inner.local_pos[0] + inner_w <= preview_canvas_rect.origin.x + 1e-3
                && inner.local_pos[1] + inner_w <= preview_canvas_rect.origin.y + 1e-3
                && inner.local_pos[0] + inner.size[0] - inner_w
                    >= preview_canvas_rect.max().x - 1e-3
                && inner.local_pos[1] + inner.size[1] - inner_w
                    >= preview_canvas_rect.max().y - 1e-3,
            "{mode:?}: inner focus ring stroke must stay outside preview_canvas_rect pixels: inner=({:?}, {:?}) canvas={preview_canvas_rect:?}",
            inner.local_pos,
            inner.size
        );
        assert_eq!(
            h.runtime().world().len(),
            baseline_world_len,
            "{mode:?}: VRAM focus & rendering must not mutate host UiWorld"
        );
    }
}

/// 验收 2：左栏容器级单 `FocusNode` + `ActiveDescendant` + `BringIntoView` + 折展 + 双击 + Shift/PrimaryMod 多选。
#[test]
fn vram_list_single_focus_node_active_descendant_navigation_expand_and_multi_select_both_modes() {
    for mode in [DevToolsHarnessMode::Docked, DevToolsHarnessMode::Undocked] {
        let mut h = setup_vram_harness(mode, 36, 4);
        let baseline_world_len = h.runtime().world().len();

        // 1. 严守容器级单 FocusNode：存在列表容器节点，且绝不为每一可见行注册独立 FocusNode。
        assert!(
            h.runtime()
                .devtools_focus_tree()
                .node(DEVTOOLS_VRAM_LIST_FOCUS_ID)
                .is_some(),
            "{mode:?}: VRAM list container FocusNode must be registered"
        );
        for row_idx in 0..8 {
            let row_fid = FocusId::new(devtools_vram_row_key(row_idx));
            assert!(
                h.runtime().devtools_focus_tree().node(row_fid).is_none(),
                "{mode:?}: VRAM list must NOT register per-row FocusNode for row {row_idx}"
            );
        }

        // 2. 通过 F6 聚焦左栏列表容器并校验 ActiveDescendant 同步。
        assert!(focus_landmark_via_f6(
            &mut h,
            mode,
            DEVTOOLS_VRAM_LIST_FOCUS_ID
        ));
        let initial_ad = h.runtime().devtools_active_descendant();
        assert!(
            matches!(initial_ad, Some((host, _)) if host == DEVTOOLS_VRAM_LIST_FOCUS_ID),
            "{mode:?}: focusing VRAM list must publish ActiveDescendant on list container, got {initial_ad:?}"
        );

        // 3. Home / Down / PageDown / End / PageUp 导航与布局后 BringIntoView。
        h.send_devtools_key_tap(mode, AppKey::Home, Modifiers::default(), UNDOCKED_VP);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert_eq!(
            h.runtime().devtools_active_descendant(),
            Some((
                DEVTOOLS_VRAM_LIST_FOCUS_ID,
                FocusId::new(devtools_vram_row_key(0))
            )),
            "{mode:?}: Home must set ActiveDescendant to row 0"
        );

        h.send_devtools_key_tap(mode, AppKey::End, Modifiers::default(), UNDOCKED_VP);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert!(
            h.runtime().devtools_state().vram.list_scroll.offset().y > 0.0,
            "{mode:?}: End on long VRAM list must BringIntoView by advancing list_scroll.y"
        );

        h.send_devtools_key_tap(mode, AppKey::PageUp, Modifiers::default(), UNDOCKED_VP);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        let after_pgup_sel = h.runtime().devtools_state().vram.selection;

        h.send_devtools_key_tap(mode, AppKey::PageDown, Modifiers::default(), UNDOCKED_VP);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert_ne!(
            after_pgup_sel,
            h.runtime().devtools_state().vram.selection,
            "{mode:?}: PageUp/PageDown must move VRAM list selection"
        );

        h.send_devtools_key_tap(mode, AppKey::Home, Modifiers::default(), UNDOCKED_VP);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert!(
            h.runtime().devtools_state().vram.list_scroll.offset().y <= 1.0,
            "{mode:?}: Home must BringIntoView back to top of VRAM list"
        );

        // 4. Tree 模式 Left / Right 与 Enter / Space 折展（按 row 0 实际主分类断言）。
        let rows_before = resolve_vram_visible_rows(
            h.runtime().inspector().last_snapshot().unwrap(),
            h.runtime().devtools_state(),
        );
        let first_cat = match rows_before.first() {
            Some(unbound_devtools::VramVisibleRowKind::Category(c)) => *c,
            other => panic!("{mode:?}: row 0 must be a Category row, got {other:?}"),
        };
        let expanded_initially = h
            .runtime()
            .devtools_state()
            .vram
            .expanded_categories
            .contains(&first_cat);
        assert!(
            expanded_initially,
            "{mode:?}: first category {first_cat:?} starts expanded"
        );

        // Left 折叠分类行。
        h.send_devtools_key_tap(mode, AppKey::Left, Modifiers::default(), UNDOCKED_VP);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert!(
            !h.runtime()
                .devtools_state()
                .vram
                .expanded_categories
                .contains(&first_cat),
            "{mode:?}: Left arrow on expanded category must collapse it"
        );
        let rows_collapsed = resolve_vram_visible_rows(
            h.runtime().inspector().last_snapshot().unwrap(),
            h.runtime().devtools_state(),
        );
        assert!(rows_collapsed.len() < rows_before.len());

        // Right 展开分类行。
        h.send_devtools_key_tap(mode, AppKey::Right, Modifiers::default(), UNDOCKED_VP);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert!(
            h.runtime()
                .devtools_state()
                .vram
                .expanded_categories
                .contains(&first_cat),
            "{mode:?}: Right arrow on collapsed category must expand it"
        );

        // Enter / Space 折展分类行（一次折叠，一次展开恢复）。
        h.send_devtools_key_tap(mode, AppKey::Enter, Modifiers::default(), UNDOCKED_VP);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert!(
            !h.runtime()
                .devtools_state()
                .vram
                .expanded_categories
                .contains(&first_cat),
            "{mode:?}: Enter on category row must toggle collapse"
        );
        h.send_devtools_key_tap(mode, AppKey::Space, Modifiers::default(), UNDOCKED_VP);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert!(
            h.runtime()
                .devtools_state()
                .vram
                .expanded_categories
                .contains(&first_cat),
            "{mode:?}: Space on category row must toggle expand"
        );

        // 5. Shift 连续多选与 PrimaryMod+Space 离散多选。
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        h.send_devtools_key_tap(mode, AppKey::Down, shift, UNDOCKED_VP);
        h.send_devtools_key_tap(mode, AppKey::Down, shift, UNDOCKED_VP);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert!(
            h.runtime().devtools_state().vram.multi_selection.len() >= 3,
            "{mode:?}: Shift+Down twice must select a contiguous range of >=3 rows, got {}",
            h.runtime().devtools_state().vram.multi_selection.len()
        );

        let primary = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        let count_before_toggle = h.runtime().devtools_state().vram.multi_selection.len();
        h.send_devtools_key_tap(mode, AppKey::Space, primary, UNDOCKED_VP);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert_ne!(
            h.runtime().devtools_state().vram.multi_selection.len(),
            count_before_toggle,
            "{mode:?}: PrimaryMod+Space must toggle discrete multi-selection"
        );

        // 5b. 鼠标 Shift+Click 连续多选与 PrimaryMod+Click 离散多选（覆盖停靠态与独立窗修饰键读取）。
        h.send_devtools_key_tap(mode, AppKey::Home, Modifiers::default(), UNDOCKED_VP);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        let list_vp_origin = h
            .runtime()
            .inspector()
            .last_scroll_areas()
            .iter()
            .find(|a| a.id == unbound_devtools::devtools_vram_list_scroll_key())
            .expect("VRAM list scroll area must exist")
            .viewport
            .origin;
        let row_center = |idx: usize| {
            Vec2::new(
                list_vp_origin.x + 60.0,
                list_vp_origin.y + (idx as f32 + 0.5) * VRAM_ROW_HEIGHT,
            )
        };
        // 单击 row 0 确立锚点，再 Shift+Click row 2 选中 0..=2 共 3 行。
        send_pointer_click_with_modifiers_on_devtools(
            &mut h,
            mode,
            row_center(0),
            PointerButton::Left,
            Modifiers::default(),
        );
        send_pointer_click_with_modifiers_on_devtools(
            &mut h,
            mode,
            row_center(2),
            PointerButton::Left,
            shift,
        );
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert_eq!(
            h.runtime().devtools_state().vram.multi_selection.len(),
            3,
            "{mode:?}: mouse Shift+Click from row 0 to row 2 must select 3 contiguous rows, got {:?}",
            h.runtime().devtools_state().vram.multi_selection
        );
        // PrimaryMod+Click row 4 离散追加第 4 项，再次 PrimaryMod+Click row 4 取消选中该项。
        send_pointer_click_with_modifiers_on_devtools(
            &mut h,
            mode,
            row_center(4),
            PointerButton::Left,
            primary,
        );
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert_eq!(
            h.runtime().devtools_state().vram.multi_selection.len(),
            4,
            "{mode:?}: mouse PrimaryMod+Click on row 4 must add 4th discrete selection, got {:?}",
            h.runtime().devtools_state().vram.multi_selection
        );
        send_pointer_click_with_modifiers_on_devtools(
            &mut h,
            mode,
            row_center(4),
            PointerButton::Left,
            primary,
        );
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert_eq!(
            h.runtime().devtools_state().vram.multi_selection.len(),
            3,
            "{mode:?}: second mouse PrimaryMod+Click on row 4 must deselect it, got {:?}",
            h.runtime().devtools_state().vram.multi_selection
        );

        // 6. 列表行双击折展（先释放修饰键并回到 row 0，再连续两次左键点击 row 0 分类行）。
        h.send_devtools_key_tap(mode, AppKey::Home, Modifiers::default(), UNDOCKED_VP);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        let vp = match mode {
            DevToolsHarnessMode::Docked => Vec2::new(1280.0, 800.0),
            DevToolsHarnessMode::Undocked => UNDOCKED_VP,
        };
        let layout = compute_panel_layout(h.runtime().devtools_state(), vp);
        let list_area = h
            .runtime()
            .inspector()
            .last_scroll_areas()
            .iter()
            .find(|a| a.id == unbound_devtools::devtools_vram_list_scroll_key())
            .expect("VRAM list scroll area must exist");
        let row0_pos = Vec2::new(
            list_area.viewport.origin.x + 60.0,
            list_area.viewport.origin.y + 12.0,
        );
        let _ = layout;
        let was_expanded = h
            .runtime()
            .devtools_state()
            .vram
            .expanded_categories
            .contains(&first_cat);
        send_pointer_click_on_devtools(&mut h, mode, row0_pos, PointerButton::Left);
        send_pointer_click_on_devtools(&mut h, mode, row0_pos, PointerButton::Left);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert_ne!(
            h.runtime()
                .devtools_state()
                .vram
                .expanded_categories
                .contains(&first_cat),
            was_expanded,
            "{mode:?}: double-clicking category row must toggle expand/collapse"
        );

        assert_eq!(h.runtime().world().len(), baseline_world_len);
    }
}

/// 验收 3：预览画布 `ActivationPolicy::Custom`（仅聚焦画布时 `Space` 冻结/解冻）、中键/左键拖拽平移、缩放复位、通道与刷新。
#[test]
fn vram_preview_canvas_custom_space_pan_zoom_channels_and_refresh_both_modes() {
    for mode in [DevToolsHarnessMode::Docked, DevToolsHarnessMode::Undocked] {
        let mut h = setup_vram_harness(mode, 2, 4);

        // 1. 确认预览画布声明 `ActivationPolicy::Custom`。
        let canvas_node = h
            .runtime()
            .devtools_focus_tree()
            .node(DEVTOOLS_VRAM_PREVIEW_CANVAS_FOCUS_ID)
            .expect("VRAM preview canvas FocusNode must exist");
        assert_eq!(
            canvas_node.activation,
            ActivationPolicy::Custom,
            "{mode:?}: VRAM preview canvas must declare ActivationPolicy::Custom"
        );

        // 2. 非画布焦点（如工具栏按钮）按 Space 绝不可误触发冻结/解冻。
        assert!(focus_landmark_via_f6(
            &mut h,
            mode,
            DEVTOOLS_VRAM_PROPS_FOCUS_ID
        ));
        assert!(!h.runtime().devtools_state().vram.frozen);
        h.send_devtools_key_tap(mode, AppKey::Space, Modifiers::default(), UNDOCKED_VP);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert!(
            !h.runtime().devtools_state().vram.frozen,
            "{mode:?}: Space outside preview canvas must NOT toggle vram.frozen"
        );

        // 3. 聚焦纹理预览画布后：Space 切换冻结/解冻。
        assert!(focus_landmark_via_f6(
            &mut h,
            mode,
            DEVTOOLS_VRAM_PREVIEW_CANVAS_FOCUS_ID
        ));
        h.send_devtools_key_tap(mode, AppKey::Space, Modifiers::default(), UNDOCKED_VP);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert!(
            h.runtime().devtools_state().vram.frozen,
            "{mode:?}: Space on focused preview canvas must freeze"
        );
        h.send_devtools_key_tap(mode, AppKey::Space, Modifiers::default(), UNDOCKED_VP);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert!(
            !h.runtime().devtools_state().vram.frozen,
            "{mode:?}: second Space on focused preview canvas must unfreeze"
        );

        // 4. `+` / `-` / `Alt+1` / `0` 缩放与复位。
        h.send_devtools_key_tap(
            mode,
            AppKey::Character('+'),
            Modifiers::default(),
            UNDOCKED_VP,
        );
        let zoomed_in = h.runtime().devtools_state().vram.zoom;
        assert!(zoomed_in > 1.0 && !h.runtime().devtools_state().vram.fit_mode);

        h.send_devtools_key_tap(
            mode,
            AppKey::Character('-'),
            Modifiers::default(),
            UNDOCKED_VP,
        );
        let zoomed_out = h.runtime().devtools_state().vram.zoom;
        assert!(zoomed_out < zoomed_in);

        let alt = Modifiers {
            alt: true,
            ..Modifiers::default()
        };
        h.send_devtools_key_tap(mode, AppKey::Character('1'), alt, UNDOCKED_VP);
        assert!(
            (h.runtime().devtools_state().vram.zoom - 1.0).abs() < 1e-4
                && !h.runtime().devtools_state().vram.fit_mode,
            "{mode:?}: Alt+1 must set 1:1 zoom"
        );

        h.send_devtools_key_tap(
            mode,
            AppKey::Character('0'),
            Modifiers::default(),
            UNDOCKED_VP,
        );
        assert!(
            h.runtime().devtools_state().vram.fit_mode
                && h.runtime().devtools_state().vram.pan == Vec2::ZERO,
            "{mode:?}: 0 must reset preview to Fit"
        );

        // 5. `1–5` 通道切换、`B` 棋盘格、`O` 叠加框、方向键平移。
        for (ch, expected) in [
            ('2', VramChannelFilter::Red),
            ('3', VramChannelFilter::Green),
            ('4', VramChannelFilter::Blue),
            ('5', VramChannelFilter::Alpha),
            ('1', VramChannelFilter::Rgba),
        ] {
            h.send_devtools_key_tap(
                mode,
                AppKey::Character(ch),
                Modifiers::default(),
                UNDOCKED_VP,
            );
            assert_eq!(
                h.runtime().devtools_state().vram.channel,
                expected,
                "{mode:?}: key '{ch}' must switch channel to {expected:?}"
            );
        }

        let cb_before = h.runtime().devtools_state().vram.checkerboard;
        h.send_devtools_key_tap(
            mode,
            AppKey::Character('b'),
            Modifiers::default(),
            UNDOCKED_VP,
        );
        assert_ne!(h.runtime().devtools_state().vram.checkerboard, cb_before);

        let ov_before = h.runtime().devtools_state().vram.overlay_bounds;
        h.send_devtools_key_tap(
            mode,
            AppKey::Character('o'),
            Modifiers::default(),
            UNDOCKED_VP,
        );
        assert_ne!(h.runtime().devtools_state().vram.overlay_bounds, ov_before);

        let pan_before = h.runtime().devtools_state().vram.pan;
        h.send_devtools_key_tap(mode, AppKey::Right, Modifiers::default(), UNDOCKED_VP);
        h.send_devtools_key_tap(mode, AppKey::Down, Modifiers::default(), UNDOCKED_VP);
        assert_ne!(
            h.runtime().devtools_state().vram.pan,
            pan_before,
            "{mode:?}: arrow keys on preview canvas must pan"
        );

        // 6. 中键与左键拖拽平移预览画布。
        let vp = match mode {
            DevToolsHarnessMode::Docked => Vec2::new(1280.0, 800.0),
            DevToolsHarnessMode::Undocked => UNDOCKED_VP,
        };
        let layout = compute_panel_layout(h.runtime().devtools_state(), vp);
        let props_rect = vram_props_area_rect(&layout);
        let preview_h = (props_rect.origin.y - layout.detail_rect.origin.y).max(20.0);
        let canvas_center = Vec2::new(
            layout.detail_rect.origin.x + layout.detail_rect.size.x * 0.5,
            layout.detail_rect.origin.y + preview_h * 0.65,
        );
        let pan_before_middle = h.runtime().devtools_state().vram.pan;
        send_pointer_drag_on_devtools(
            &mut h,
            mode,
            canvas_center,
            canvas_center + Vec2::new(30.0, 20.0),
            PointerButton::Middle,
        );
        assert_ne!(
            h.runtime().devtools_state().vram.pan,
            pan_before_middle,
            "{mode:?}: middle-button drag on preview canvas must pan"
        );

        let pan_before_left = h.runtime().devtools_state().vram.pan;
        send_pointer_drag_on_devtools(
            &mut h,
            mode,
            canvas_center,
            canvas_center + Vec2::new(-25.0, 15.0),
            PointerButton::Left,
        );
        assert_ne!(
            h.runtime().devtools_state().vram.pan,
            pan_before_left,
            "{mode:?}: left-button drag on preview canvas must pan"
        );

        // 6b. 鼠标滚轮在纹理预览画布上缩放（向上放大、向下缩小）。
        h.send_devtools_key_tap(
            mode,
            AppKey::Character('0'),
            Modifiers::default(),
            UNDOCKED_VP,
        );
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        let zoom_before_wheel = h.runtime().devtools_state().vram.zoom;
        send_pointer_wheel_on_devtools(&mut h, mode, canvas_center, Vec2::new(0.0, 120.0));
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        let zoom_after_wheel_in = h.runtime().devtools_state().vram.zoom;
        assert!(
            zoom_after_wheel_in > zoom_before_wheel && !h.runtime().devtools_state().vram.fit_mode,
            "{mode:?}: wheel up on preview canvas must zoom in ({zoom_before_wheel} -> {zoom_after_wheel_in})"
        );
        send_pointer_wheel_on_devtools(&mut h, mode, canvas_center, Vec2::new(0.0, -120.0));
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        let zoom_after_wheel_out = h.runtime().devtools_state().vram.zoom;
        assert!(
            zoom_after_wheel_out < zoom_after_wheel_in,
            "{mode:?}: wheel down on preview canvas must zoom out ({zoom_after_wheel_in} -> {zoom_after_wheel_out})"
        );

        // 7. PrimaryMod+R 刷新快照。
        let primary = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        h.send_devtools_key_tap(mode, AppKey::Character('r'), primary, UNDOCKED_VP);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert!(
            h.runtime().inspector().should_sample_vram(1.0),
            "{mode:?}: PrimaryMod+R in VRAM panel must request immediate snapshot refresh"
        );
    }
}

/// 验收 4：资源行、预览画布与属性卡右键及 `Shift+F10`/`ContextMenu` 上下文菜单与 `DevToolsOverlaySession` 闭环。
#[test]
fn vram_context_menus_right_click_and_keyboard_overlay_session_both_modes() {
    for mode in [DevToolsHarnessMode::Docked, DevToolsHarnessMode::Undocked] {
        let mut h = setup_vram_harness(mode, 2, 4);
        let baseline_world_len = h.runtime().world().len();
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };

        // 1. 左栏资源行：Shift+F10 唤起菜单 -> Esc 关闭并归还焦点至列表容器。
        assert!(focus_landmark_via_f6(
            &mut h,
            mode,
            DEVTOOLS_VRAM_LIST_FOCUS_ID
        ));
        h.send_devtools_key_tap(mode, AppKey::F(10), shift, UNDOCKED_VP);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert!(
            h.runtime().devtools_state().context_menu.open
                && matches!(
                    h.runtime().devtools_state().context_menu.target,
                    Some(DevToolsContextTarget::VramRow { .. })
                ),
            "{mode:?}: Shift+F10 on VRAM list must open VramRow context menu"
        );
        h.send_devtools_key_tap(mode, AppKey::Escape, Modifiers::default(), UNDOCKED_VP);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert!(!h.runtime().devtools_state().context_menu.open);
        assert_eq!(
            h.runtime().devtools_active_focus_id(),
            Some(DEVTOOLS_VRAM_LIST_FOCUS_ID),
            "{mode:?}: Esc from VramRow context menu must return focus to VRAM list"
        );

        // 2. 预览画布：AppKey::ContextMenu 唤起菜单 -> Down/Down/Enter 确认执行 VramToggleFreeze -> 菜单关闭。
        assert!(focus_landmark_via_f6(
            &mut h,
            mode,
            DEVTOOLS_VRAM_PREVIEW_CANVAS_FOCUS_ID
        ));
        h.send_devtools_key_tap(mode, AppKey::ContextMenu, Modifiers::default(), UNDOCKED_VP);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert!(
            h.runtime().devtools_state().context_menu.open
                && matches!(
                    h.runtime().devtools_state().context_menu.target,
                    Some(DevToolsContextTarget::VramPreviewCanvas)
                ),
            "{mode:?}: ContextMenu key on preview canvas must open VramPreviewCanvas context menu"
        );
        if mode == DevToolsHarnessMode::Undocked {
            let undocked_layout = compute_panel_layout(h.runtime().devtools_state(), UNDOCKED_VP);
            let expected_anchor = Vec2::new(
                undocked_layout.detail_rect.origin.x + 24.0,
                undocked_layout.detail_rect.origin.y + 48.0,
            );
            let actual_anchor = h.runtime().devtools_state().context_menu.anchor;
            assert!(
                (actual_anchor.x - expected_anchor.x).abs() < 1.0
                    && (actual_anchor.y - expected_anchor.y).abs() < 1.0,
                "Undocked keyboard context menu anchor must use undocked viewport ({UNDOCKED_VP:?}): expected={expected_anchor:?} actual={actual_anchor:?}"
            );
        }
        // 菜单项顺序：0=Fit, 1=1:1, 2=Freeze；从 0 下移两次到 2 后 Enter 确认。
        h.send_devtools_key_tap(mode, AppKey::Down, Modifiers::default(), UNDOCKED_VP);
        h.send_devtools_key_tap(mode, AppKey::Down, Modifiers::default(), UNDOCKED_VP);
        h.send_devtools_key_tap(mode, AppKey::Enter, Modifiers::default(), UNDOCKED_VP);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert!(!h.runtime().devtools_state().context_menu.open);
        assert!(
            h.runtime().devtools_state().vram.frozen,
            "{mode:?}: confirming Freeze in preview context menu via Enter must toggle vram.frozen"
        );

        // 3. 属性卡：Shift+F10 唤起菜单 -> Esc 退栈归还焦点至属性卡。
        assert!(focus_landmark_via_f6(
            &mut h,
            mode,
            DEVTOOLS_VRAM_PROPS_FOCUS_ID
        ));
        h.send_devtools_key_tap(mode, AppKey::F(10), shift, UNDOCKED_VP);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert!(
            h.runtime().devtools_state().context_menu.open
                && matches!(
                    h.runtime().devtools_state().context_menu.target,
                    Some(DevToolsContextTarget::VramPropertiesCard)
                ),
            "{mode:?}: Shift+F10 on properties card must open VramPropertiesCard context menu"
        );
        h.send_devtools_key_tap(mode, AppKey::Escape, Modifiers::default(), UNDOCKED_VP);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert!(!h.runtime().devtools_state().context_menu.open);
        assert_eq!(
            h.runtime().devtools_active_focus_id(),
            Some(DEVTOOLS_VRAM_PROPS_FOCUS_ID),
            "{mode:?}: Esc from props context menu must return focus to props card"
        );

        // 4. 鼠标右键点击预览画布同样可唤起 VramPreviewCanvas 上下文菜单。
        let vp = match mode {
            DevToolsHarnessMode::Docked => Vec2::new(1280.0, 800.0),
            DevToolsHarnessMode::Undocked => UNDOCKED_VP,
        };
        let layout = compute_panel_layout(h.runtime().devtools_state(), vp);
        let props_rect = vram_props_area_rect(&layout);
        let preview_h = (props_rect.origin.y - layout.detail_rect.origin.y).max(20.0);
        let canvas_pos = Vec2::new(
            layout.detail_rect.origin.x + layout.detail_rect.size.x * 0.5,
            layout.detail_rect.origin.y + preview_h * 0.65,
        );
        send_pointer_click_on_devtools(&mut h, mode, canvas_pos, PointerButton::Right);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert!(
            h.runtime().devtools_state().context_menu.open
                && matches!(
                    h.runtime().devtools_state().context_menu.target,
                    Some(DevToolsContextTarget::VramPreviewCanvas)
                ),
            "{mode:?}: right-clicking preview canvas must open VramPreviewCanvas context menu"
        );

        // 全程零宿主 UiWorld 污染。
        assert_eq!(h.runtime().world().len(), baseline_world_len);
        // 收尾清理：关闭菜单。
        h.send_devtools_key_tap(mode, AppKey::Escape, Modifiers::default(), UNDOCKED_VP);
    }
}

/// 验收 5：树表键盘导航遇到 `EmptyCategory` 自动跳过不卡死，且可停靠 `UncapPage` 并经 `Enter`/`Space` 展开全部子项。
#[test]
fn vram_list_keyboard_navigation_skips_empty_category_and_activates_uncap_page_both_modes() {
    for mode in [DevToolsHarnessMode::Docked, DevToolsHarnessMode::Undocked] {
        let total_sub_items = VRAM_PAGE_SOFT_CAP + 8;
        let mut h = setup_vram_harness(mode, 1, total_sub_items);
        {
            let dt = h.runtime_mut().devtools_state_mut();
            // 展开一个无资源的空分类（产生 `EmptyCategory` 占位行）与含超软上限子项的图集页（产生 `UncapPage(1)` 行）。
            dt.vram
                .expanded_categories
                .insert(DevToolsVramCategory::TileAtlas);
            dt.vram.expanded_pages.insert(1);
        }
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert!(focus_landmark_via_f6(
            &mut h,
            mode,
            DEVTOOLS_VRAM_LIST_FOCUS_ID
        ));

        let rows = resolve_vram_visible_rows(
            h.runtime().inspector().last_snapshot().unwrap(),
            h.runtime().devtools_state(),
        );
        let empty_idx = rows
            .iter()
            .position(|r| matches!(r, VramVisibleRowKind::EmptyCategory))
            .expect("expanded empty category must emit EmptyCategory row");
        assert!(
            empty_idx > 0 && empty_idx + 1 < rows.len(),
            "{mode:?}: EmptyCategory row must have selectable neighbors for step-over check, idx={empty_idx}, len={}",
            rows.len()
        );
        let uncap_idx = rows
            .iter()
            .position(|r| matches!(r, VramVisibleRowKind::UncapPage(1)))
            .expect("expanded atlas page with >512 sub-items must emit UncapPage(1) row");

        // 1. 从 EmptyCategory 前一行按 Down 必须跳过 EmptyCategory 到达下一可选行；再按 Up 必须跳过并返回前一行。
        let before_empty = match rows[empty_idx - 1] {
            VramVisibleRowKind::Category(cat) => VramSelection::Category(cat),
            other => {
                panic!("{mode:?}: expected Category right before EmptyCategory, got {other:?}")
            }
        };
        let after_empty_expected = match rows[empty_idx + 1] {
            VramVisibleRowKind::Category(cat) => VramSelection::Category(cat),
            VramVisibleRowKind::Resource(id) => VramSelection::Resource(id),
            VramVisibleRowKind::SubItem {
                resource_id,
                sub_item_index,
            } => VramSelection::SubItem {
                resource_id,
                sub_item_index,
            },
            VramVisibleRowKind::UncapPage(id) => VramSelection::UncapPage(id),
            VramVisibleRowKind::EmptyCategory => {
                panic!("{mode:?}: unexpected adjacent EmptyCategory row")
            }
        };
        h.runtime_mut()
            .devtools_state_mut()
            .vram
            .select_single(before_empty);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);

        h.send_devtools_key_tap(mode, AppKey::Down, Modifiers::default(), UNDOCKED_VP);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert_eq!(
            h.runtime().devtools_state().vram.selection,
            Some(after_empty_expected),
            "{mode:?}: Down across EmptyCategory must skip placeholder row instead of stalling"
        );

        h.send_devtools_key_tap(mode, AppKey::Up, Modifiers::default(), UNDOCKED_VP);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert_eq!(
            h.runtime().devtools_state().vram.selection,
            Some(before_empty),
            "{mode:?}: Up across EmptyCategory must skip placeholder row back to previous category"
        );

        // 2. 停靠到 UncapPage(1) 前一行，按 Down 必须聚焦并选中 UncapPage(1)，同步 ActiveDescendant。
        h.runtime_mut()
            .devtools_state_mut()
            .vram
            .select_single(VramSelection::SubItem {
                resource_id: 1,
                sub_item_index: (VRAM_PAGE_SOFT_CAP - 1) as u32,
            });
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);

        h.send_devtools_key_tap(mode, AppKey::Down, Modifiers::default(), UNDOCKED_VP);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert_eq!(
            h.runtime().devtools_state().vram.selection,
            Some(VramSelection::UncapPage(1)),
            "{mode:?}: Down onto UncapPage row must focus/select UncapPage(1)"
        );
        assert_eq!(
            h.runtime().devtools_active_descendant(),
            Some((
                DEVTOOLS_VRAM_LIST_FOCUS_ID,
                FocusId::new(devtools_vram_row_key(uncap_idx))
            )),
            "{mode:?}: focusing UncapPage(1) must sync ActiveDescendant to row {uncap_idx}"
        );

        // 3. 按 Enter（在 Undocked 下用 Space）触发展开全部子项，并平滑落点到第 512 号新展出的子项。
        let activate_key = match mode {
            DevToolsHarnessMode::Docked => AppKey::Enter,
            DevToolsHarnessMode::Undocked => AppKey::Space,
        };
        h.send_devtools_key_tap(mode, activate_key, Modifiers::default(), UNDOCKED_VP);
        let _ = h.render_devtools_primitives(mode, UNDOCKED_VP);
        assert!(
            h.runtime()
                .devtools_state()
                .vram
                .uncapped_pages
                .contains(&1),
            "{mode:?}: {activate_key:?} on UncapPage(1) must uncap page 1 sub-items"
        );
        let rows_after = resolve_vram_visible_rows(
            h.runtime().inspector().last_snapshot().unwrap(),
            h.runtime().devtools_state(),
        );
        assert!(
            !rows_after
                .iter()
                .any(|r| matches!(r, VramVisibleRowKind::UncapPage(1))),
            "{mode:?}: UncapPage(1) row must disappear after activation"
        );
        assert!(
            rows_after.len() > rows.len(),
            "{mode:?}: uncapping page 1 must reveal remaining sub-items ({} -> {})",
            rows.len(),
            rows_after.len()
        );
        assert_eq!(
            h.runtime().devtools_state().vram.selection,
            Some(VramSelection::SubItem {
                resource_id: 1,
                sub_item_index: VRAM_PAGE_SOFT_CAP as u32,
            }),
            "{mode:?}: after activating UncapPage(1), selection must advance to first newly revealed sub-item"
        );
    }
}
