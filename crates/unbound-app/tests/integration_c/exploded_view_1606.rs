//! `#1606` 3D 爆炸视图双胶囊 HUD 焦点与键鼠交互端到端集成测试。
//!
//! 覆盖全部验收标准：
//! 1. 顶/底双胶囊 24 个 HUD 控件复用无头 `FocusPayload` 与 `DEBUG_LAYER` Focus Adorner Pass，
//!    接入 `FocusScope.roving` 单停点与 `F6` 地标环，发射正确 `SubElement::FocusRing` 且零 `UiWorld` 污染；
//! 2. Filter / Overflow 弹出菜单接入 `DevToolsOverlaySession`，支持键盘导航（`Down`/`Up`/`Home`/`End`/`Enter`/`Space`）
//!    与 `Esc` 退栈并恢复 `Return-Focus`（停靠态与独立窗模式均可用）；
//! 3. 仅在 3D 爆炸视口或其 HUD `FocusScope` 聚焦时支持 `[`/`]` 微调层间距、`S` 切换 `Solo`、裸 `R` 复位相机
//!    （全局保留 `Alt+R`）、`1`/`2`/`3` 视角预设与相机键盘旋转/平移/缩放；严格限制裸 `R` 不在文本输入、宿主普通焦点、
//!    DevTools 面板或 `F9` 性能监测器作用域抢键；
//! 4. 3D 视口右键交互 4px 拖动阈值：位移 `< 4px` 释放弹出上下文菜单，`>= 4px` 无缝进入无锁旋转并吞噬配对 `pointer_up`，
//!    不影响既有中键平移、`Shift+右键` 平移与滚轮缩放。

use unbound_abi::{Edges, NodeFlags, RawNodeDesc};
use unbound_app::DevToolsOverlayMenuKind;
use unbound_app::testing::KeyboardA11yHarness;
use unbound_app::{
    AppContext, AppEvent, AppKey, Application, DirtyFlags, EventOutcome, MANAGED_PERF_MONITOR_KEY,
    Modifiers, ViewBuilder, is_perf_monitor_focus_id,
};
use unbound_devtools::{
    DEVTOOLS_PANEL_FOCUS_ID, DEVTOOLS_SEARCH_FOCUS_ID, DevToolsAction, DevToolsDockSide,
    EXPLODED_HUD_Z_MAX, ExplodedHudControl, is_exploded_hud_focus_id,
};
use unbound_input::{ExplodedCameraPreset, FocusCause, FocusId, PointerButton};
use unbound_math::{Rect, Vec2};
use unbound_widgets::TextInputDesc;
use unbound_widgets::performance_monitor::pause_button_key;

const ROOT_KEY: u64 = 160_601;
const HOST_BTN_KEY: u64 = 160_602;
const HOST_INPUT_KEY: u64 = 160_603;

#[derive(Default)]
struct Exploded1606State {
    key_r_count: u32,
    right_clicks: u32,
    left_clicks: u32,
}

struct Exploded1606App;

impl Application for Exploded1606App {
    type State = Exploded1606State;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        Exploded1606State::default()
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::PointerDown {
                button: PointerButton::Right,
                ..
            } => {
                state.right_clicks += 1;
                EventOutcome::new(DirtyFlags::PAINT)
            }
            AppEvent::Click { .. } => {
                state.left_clicks += 1;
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
                state.key_r_count += 1;
                EventOutcome::new(DirtyFlags::PAINT)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let root = RawNodeDesc::container()
            .size(1280.0, 800.0)
            .padding(Edges::all(24.0))
            .gap(16.0);
        ui.container(ROOT_KEY, root, |ui| {
            let btn = RawNodeDesc::default()
                .size(220.0, 44.0)
                .flags(NodeFlags::INTERACTIVE | NodeFlags::FOCUSABLE);
            ui.container(HOST_BTN_KEY, btn, |_| {});

            let input_desc = TextInputDesc::new(Rect::new(0.0, 0.0, 260.0, 36.0));
            ui.text_input(HOST_INPUT_KEY, input_desc);
        });
    }
}

fn new_exploded_harness() -> KeyboardA11yHarness<Exploded1606App> {
    let mut h = KeyboardA11yHarness::new(Exploded1606App, 1280, 800);
    h.settle_frame();
    h
}

/// 验收 1：双胶囊 HUD 无头 `FocusPayload`、`FocusScope.roving` 单停点、`F6` 地标环、
/// `SubElement::FocusRing` 几何发射、指针零闪环与 `UiWorld` 零污染。
#[test]
fn hud_dual_capsule_focus_roving_f6_adorner_and_zero_world_mutation() {
    let mut h = new_exploded_harness();
    let world_nodes_before = h.runtime().world().len();

    // 开启 3D 爆炸视图并设为 Undocked，验证零 UiWorld 节点污染。
    h.runtime_mut().set_exploded_view_enabled(true);
    let vp = h.runtime().context().viewport;
    h.runtime_mut()
        .dispatch_devtools_action(DevToolsAction::SetDockSide(DevToolsDockSide::Undocked), vp);
    let _ = h.runtime_mut().tick(0.3);
    h.settle_frame();

    assert_eq!(
        h.runtime().world().len(),
        world_nodes_before,
        "enabling 3D exploded view HUD must not mutate host UiWorld"
    );

    // 1. F6 切入 3D 爆炸 HUD 地标作用域（焦点进入顶栏第一个交互按钮）。
    let _ = h
        .runtime_mut()
        .key(AppKey::F(6), true, Modifiers::default());
    h.settle_frame();
    let f6_focused = h
        .runtime()
        .focus()
        .focused()
        .expect("F6 must enter exploded HUD landmark scope");
    assert!(
        is_exploded_hud_focus_id(f6_focused),
        "F6 target must belong to exploded HUD focus domain, got {f6_focused:?}"
    );
    assert!(
        h.runtime().focus().visual_active(),
        "F6 keyboard navigation must activate focus_visible"
    );

    // 验证发射了双层 SubElement::FocusRing 且 Z 位于 EXPLODED_HUD_Z_MAX-1..=EXPLODED_HUD_Z_MAX。
    let prims = h.runtime().scene().primitives.clone();
    let rings = KeyboardA11yHarness::<Exploded1606App>::filter_focus_ring_primitives(&prims);
    assert!(
        rings.len() >= 2,
        "keyboard-focused exploded HUD control must emit double-layer FocusRing, got {}",
        rings.len()
    );
    let z_inner = EXPLODED_HUD_Z_MAX.saturating_sub(1);
    let z_outer = EXPLODED_HUD_Z_MAX;
    for ring in &rings {
        assert!(ring.size[0] > 4.0 && ring.size[1] > 4.0);
        let z = (ring.z_and_opacity >> 16) as u16;
        assert!(
            (z_inner..=z_outer).contains(&z),
            "HUD FocusRing z must be in {z_inner}..={z_outer}, got {z}"
        );
    }

    // 2. 顶栏胶囊内 `Right` / `Left` 水平 Roving 漫游；`Tab` 单停点离开顶栏进入底栏胶囊。
    let first_top_focus = f6_focused;
    let _ = h
        .runtime_mut()
        .key(AppKey::Right, true, Modifiers::default());
    h.settle_frame();
    let second_top_focus = h.runtime().focus().focused().unwrap();
    assert_ne!(
        second_top_focus, first_top_focus,
        "Right arrow must rove to next control inside top HUD capsule"
    );
    assert!(is_exploded_hud_focus_id(second_top_focus));

    // 按一次 Tab：顶栏胶囊为 Roving 单停点，必须直接跳出顶栏并落入底栏胶囊首个控件（TogglePick），而非逐个遍历顶栏剩余按钮。
    let _ = h.runtime_mut().key(AppKey::Tab, true, Modifiers::default());
    h.settle_frame();
    let after_first_tab = h.runtime().focus().focused().unwrap();
    assert_ne!(after_first_tab, second_top_focus);
    assert_eq!(
        after_first_tab,
        FocusId::new(ExplodedHudControl::TogglePick.key()),
        "Tab from top roving capsule must jump directly to bottom capsule first control (TogglePick)"
    );

    // 3. Space 键盘激活聚焦的 HUD 开关按钮（ToggleProjection，遵循 ADR-0109 ActivationPolicy::Toggle）。
    let proj_fid = FocusId::new(ExplodedHudControl::ToggleProjection.key());
    h.runtime_mut().focus_node(Some(proj_fid.raw()));
    h.settle_frame();
    let proj_before = h.runtime().exploded_view().camera.projection;
    let _ = h
        .runtime_mut()
        .key(AppKey::Space, true, Modifiers::default());
    let _ = h
        .runtime_mut()
        .key(AppKey::Space, false, Modifiers::default());
    h.settle_frame();
    assert_ne!(
        h.runtime().exploded_view().camera.projection,
        proj_before,
        "Space on focused ToggleProjection HUD toggle must toggle projection"
    );

    // 4. 鼠标指针点击 HUD 按钮（FocusCause::Pointer）绝不闪出 FocusRing。
    let top_center = h
        .runtime()
        .exploded_view()
        .last_hud_layout
        .top_capsule_rect
        .center();
    let _ = h
        .runtime_mut()
        .pointer_down(top_center, PointerButton::Left);
    let _ = h.runtime_mut().pointer_up(top_center, PointerButton::Left);
    h.settle_frame();
    let pointer_prims = h.runtime().scene().primitives.clone();
    let pointer_rings =
        KeyboardA11yHarness::<Exploded1606App>::filter_focus_ring_primitives(&pointer_prims);
    assert!(
        pointer_rings.is_empty(),
        "pointer click on exploded HUD must not flash FocusRing, got {}",
        pointer_rings.len()
    );
    assert_eq!(
        h.runtime().world().len(),
        world_nodes_before,
        "exploded HUD interactions must keep host UiWorld untouched"
    );
}

/// 验收 2：Filter / Overflow 弹出菜单接入 `DevToolsOverlaySession`，支持键盘导航与 `Esc` 退栈并归还 `Return-Focus`。
#[test]
fn hud_filter_and_overflow_menus_overlay_session_keyboard_and_esc() {
    let mut h = new_exploded_harness();
    h.runtime_mut().set_exploded_view_enabled(true);
    let vp = h.runtime().context().viewport;
    h.runtime_mut()
        .dispatch_devtools_action(DevToolsAction::SetDockSide(DevToolsDockSide::Undocked), vp);
    let _ = h.runtime_mut().tick(0.3);
    h.settle_frame();

    // 1. 键盘聚焦并打开 Filter 弹出菜单。
    let filter_btn_fid = FocusId::new(ExplodedHudControl::ToggleFilterMenu.key());
    h.runtime_mut().focus_node(Some(filter_btn_fid.raw()));
    h.settle_frame();
    let _ = h
        .runtime_mut()
        .key(AppKey::Enter, true, Modifiers::default());
    let _ = h
        .runtime_mut()
        .key(AppKey::Enter, false, Modifiers::default());
    h.settle_frame();

    assert!(h.runtime().exploded_view().hud.filter_menu_open);
    let session = h
        .runtime()
        .devtools_overlay_session()
        .expect("Filter menu must register DevToolsOverlaySession");
    assert_eq!(
        session.menu_kind,
        DevToolsOverlayMenuKind::ExplodedFilterMenu
    );
    assert_eq!(session.return_focus, Some(filter_btn_fid));

    // Down 移动菜单高亮游标。
    let idx_before = session.highlighted_index;
    let _ = h
        .runtime_mut()
        .key(AppKey::Down, true, Modifiers::default());
    h.settle_frame();
    let idx_after = h
        .runtime()
        .devtools_overlay_session()
        .and_then(|s| s.highlighted_index);
    assert_ne!(
        idx_after, idx_before,
        "Down must advance Filter menu highlight"
    );

    // 推进帧以越过首帧惯性抑制，Home 回到首项（ToggleSolo）并按 Enter 切换 Solo。
    h.settle_frame();
    let _ = h
        .runtime_mut()
        .key(AppKey::Home, true, Modifiers::default());
    h.settle_frame();
    let solo_before = h.runtime().exploded_view().solo_layer;
    let _ = h
        .runtime_mut()
        .key(AppKey::Enter, true, Modifiers::default());
    let _ = h
        .runtime_mut()
        .key(AppKey::Enter, false, Modifiers::default());
    h.settle_frame();
    assert_ne!(
        h.runtime().exploded_view().solo_layer,
        solo_before,
        "Enter on highlighted Filter menu item must execute ToggleSolo action"
    );

    // 按 Esc 关闭 Filter 菜单：绝不退出 3D 爆炸视图，并归还 Return-Focus 至 ToggleFilterMenu。
    let _ = h
        .runtime_mut()
        .key(AppKey::Escape, true, Modifiers::default());
    h.settle_frame();
    assert!(
        !h.runtime().exploded_view().hud.filter_menu_open,
        "Esc must dismiss Filter popup menu"
    );
    assert!(
        h.runtime().is_exploded_view_active(),
        "Esc dismissing Filter menu must not exit 3D exploded view"
    );
    assert_eq!(
        h.runtime().focus().focused(),
        Some(filter_btn_fid),
        "Esc must restore Return-Focus to ToggleFilterMenu button"
    );

    // 2. 窄屏（< 720px）下同样验证 Overflow 弹出菜单（在 Undocked 模式下也通过 Step 2.5 正常工作）。
    let _ = h.runtime_mut().resize(Vec2::new(640.0, 800.0));
    h.settle_frame();
    let overflow_btn_fid = FocusId::new(ExplodedHudControl::ToggleOverflowMenu.key());
    h.runtime_mut().focus_node(Some(overflow_btn_fid.raw()));
    h.settle_frame();
    let _ = h
        .runtime_mut()
        .key(AppKey::Enter, true, Modifiers::default());
    let _ = h
        .runtime_mut()
        .key(AppKey::Enter, false, Modifiers::default());
    h.settle_frame();

    assert!(h.runtime().exploded_view().hud.overflow_menu_open);
    assert_eq!(
        h.runtime().devtools_overlay_session().map(|s| s.menu_kind),
        Some(DevToolsOverlayMenuKind::ExplodedOverflowMenu)
    );
    h.settle_frame();
    let _ = h
        .runtime_mut()
        .key(AppKey::Home, true, Modifiers::default());
    h.settle_frame();
    let proj_before = h.runtime().exploded_view().camera.projection;
    let _ = h
        .runtime_mut()
        .key(AppKey::Enter, true, Modifiers::default());
    let _ = h
        .runtime_mut()
        .key(AppKey::Enter, false, Modifiers::default());
    h.settle_frame();
    assert_ne!(
        h.runtime().exploded_view().camera.projection,
        proj_before,
        "Enter on first Overflow menu item must toggle projection"
    );
    let _ = h
        .runtime_mut()
        .key(AppKey::Escape, true, Modifiers::default());
    h.settle_frame();
    assert!(!h.runtime().exploded_view().hud.overflow_menu_open);
    assert!(h.runtime().is_exploded_view_active());
    assert_eq!(h.runtime().focus().focused(), Some(overflow_btn_fid));

    // 3. 窄屏打开 Overflow 菜单后视口放大至 >= 720px：自动清零 overflow_menu_open 与 DevToolsOverlaySession，不吞没全窗键盘。
    let _ = h
        .runtime_mut()
        .key(AppKey::Enter, true, Modifiers::default());
    let _ = h
        .runtime_mut()
        .key(AppKey::Enter, false, Modifiers::default());
    h.settle_frame();
    assert!(h.runtime().exploded_view().hud.overflow_menu_open);
    assert_eq!(
        h.runtime().devtools_overlay_session().map(|s| s.menu_kind),
        Some(DevToolsOverlayMenuKind::ExplodedOverflowMenu)
    );

    let _ = h.runtime_mut().resize(Vec2::new(1280.0, 800.0));
    h.settle_frame();
    assert!(
        !h.runtime().exploded_view().hud.overflow_menu_open,
        "resizing viewport >= 720px must automatically clear overflow_menu_open"
    );
    assert!(
        h.runtime().devtools_overlay_session().is_none(),
        "resizing viewport >= 720px must clear ExplodedOverflowMenu DevToolsOverlaySession"
    );
    h.runtime_mut().focus_node(Some(HOST_BTN_KEY));
    h.settle_frame();
    let r_before_wide = h.runtime().state().key_r_count;
    let _ = h
        .runtime_mut()
        .key(AppKey::Character('r'), true, Modifiers::default());
    assert!(
        h.runtime().state().key_r_count > r_before_wide,
        "host keyboard must remain responsive after overflow menu auto-closes on wide viewport"
    );
}

/// 验收 3：3D 视口/HUD 聚焦作用域键位（`[`/`]`/`S`/裸 `R`/`1`/`2`/`3`/旋转/平移/缩放）
/// 以及裸 `R` 在文本输入、宿主普通焦点、DevTools 面板、`F9` 性能监测器下的严格零抢键隔离。
#[test]
fn scoped_3d_viewport_and_hud_keys_and_bare_r_isolation() {
    let mut h = new_exploded_harness();
    h.runtime_mut().set_exploded_view_enabled(true);
    let _ = h.runtime_mut().tick(0.3);
    h.settle_frame();

    // 聚焦 3D 爆炸视口节点。
    assert!(
        h.runtime_mut()
            .focus_exploded_viewport(FocusCause::Keyboard)
    );
    h.settle_frame();

    // 1. `[` / `]` 微调层间距。
    let z0 = h.runtime().exploded_view().camera.z_spacing;
    let _ = h
        .runtime_mut()
        .key(AppKey::Character(']'), true, Modifiers::default());
    let z1 = h.runtime().exploded_view().camera.z_spacing;
    assert!(z1 > z0, "`]` must increase z_spacing ({z0} -> {z1})");
    let _ = h
        .runtime_mut()
        .key(AppKey::Character('['), true, Modifiers::default());
    let z2 = h.runtime().exploded_view().camera.z_spacing;
    assert!((z2 - z0).abs() < 1e-3, "`[` must decrease z_spacing back");

    // 1b. `Shift + ]` / `Shift + [`（含真实键盘字符 `}` / `{`）精细步进 1px。
    let _ = h.runtime_mut().key(
        AppKey::Character('}'),
        true,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    let z_fine_up = h.runtime().exploded_view().camera.z_spacing;
    assert!(
        (z_fine_up - (z2 + 1.0)).abs() < 1e-3,
        "Shift+`}}` must fine-increase z_spacing by 1px ({z2} -> {z_fine_up})"
    );
    let _ = h.runtime_mut().key(
        AppKey::Character('{'),
        true,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    let z_fine_down = h.runtime().exploded_view().camera.z_spacing;
    assert!(
        (z_fine_down - z2).abs() < 1e-3,
        "Shift+`{{` must fine-decrease z_spacing back by 1px ({z_fine_up} -> {z_fine_down})"
    );

    // 2. `S` 切换 Solo。
    assert!(h.runtime().exploded_view().solo_layer.is_none());
    let _ = h
        .runtime_mut()
        .key(AppKey::Character('s'), true, Modifiers::default());
    assert!(
        h.runtime().exploded_view().solo_layer.is_some(),
        "`S` must toggle Solo mode on when 3D viewport is focused"
    );
    let _ = h
        .runtime_mut()
        .key(AppKey::Character('s'), true, Modifiers::default());
    assert!(h.runtime().exploded_view().solo_layer.is_none());

    // 3. 方向键旋转、Shift+方向键平移、`+`/`-` 缩放、`2`/`3` 视角预设。
    let yaw0 = h.runtime().exploded_view().camera.yaw_deg;
    let _ = h
        .runtime_mut()
        .key(AppKey::Right, true, Modifiers::default());
    assert!(
        (h.runtime().exploded_view().camera.yaw_deg - yaw0).abs() > 1.0,
        "Right arrow in 3D viewport must orbit camera yaw"
    );
    let pan0 = h.runtime().exploded_view().camera.pan_offset;
    let _ = h.runtime_mut().key(
        AppKey::Right,
        true,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    assert!(
        (h.runtime().exploded_view().camera.pan_offset - pan0).length() > 1.0,
        "Shift+Right in 3D viewport must pan camera"
    );
    let zoom0 = h.runtime().exploded_view().camera.zoom;
    let _ = h
        .runtime_mut()
        .key(AppKey::Character('+'), true, Modifiers::default());
    assert!(
        h.runtime().exploded_view().camera.zoom > zoom0,
        "`+` in 3D viewport must zoom in"
    );
    let _ = h
        .runtime_mut()
        .key(AppKey::Character('2'), true, Modifiers::default());
    let _ = h.runtime_mut().tick(0.3);
    let (top_yaw, top_pitch) = ExplodedCameraPreset::Top.yaw_pitch_deg();
    assert!((h.runtime().exploded_view().camera.yaw_deg - top_yaw).abs() < 1e-2);
    assert!((h.runtime().exploded_view().camera.pitch_deg - top_pitch).abs() < 1e-2);

    // 4. 3D 视口聚焦时，裸 `R` 复位相机回 Iso 且绝不泄露给宿主 `key_r_count`。
    let r_count_before = h.runtime().state().key_r_count;
    let _ = h
        .runtime_mut()
        .key(AppKey::Character('r'), true, Modifiers::default());
    let _ = h.runtime_mut().tick(0.3);
    let (iso_yaw, iso_pitch) = ExplodedCameraPreset::Iso.yaw_pitch_deg();
    assert!((h.runtime().exploded_view().camera.yaw_deg - iso_yaw).abs() < 1e-2);
    assert!((h.runtime().exploded_view().camera.pitch_deg - iso_pitch).abs() < 1e-2);
    assert_eq!(h.runtime().state().key_r_count, r_count_before);

    // 5. 严格隔离：宿主普通按钮聚焦时，裸 `R` 绝不复位相机且透传给宿主；全局 `Alt+R` 仍复位相机。
    h.runtime_mut()
        .exploded_view_mut()
        .camera
        .orbit_by(35.0, 12.0);
    let drifted_yaw = h.runtime().exploded_view().camera.yaw_deg;
    h.runtime_mut().focus_node(Some(HOST_BTN_KEY));
    h.settle_frame();
    let r_before_host = h.runtime().state().key_r_count;
    let _ = h
        .runtime_mut()
        .key(AppKey::Character('r'), true, Modifiers::default());
    assert!(
        h.runtime().state().key_r_count > r_before_host,
        "bare R must pass through to host when host button is focused"
    );
    assert!(
        (h.runtime().exploded_view().camera.yaw_deg - drifted_yaw).abs() < 1e-3,
        "bare R must not reset 3D camera when host button is focused"
    );

    // 6. 严格隔离：宿主 TextInput 聚焦时，裸 `R` / `[` / `S` 绝不触发 3D 操作。
    h.runtime_mut().focus_node(Some(HOST_INPUT_KEY));
    h.settle_frame();
    let z_before_input = h.runtime().exploded_view().camera.z_spacing;
    let _ = h
        .runtime_mut()
        .key(AppKey::Character('r'), true, Modifiers::default());
    let _ = h
        .runtime_mut()
        .key(AppKey::Character(']'), true, Modifiers::default());
    let _ = h
        .runtime_mut()
        .key(AppKey::Character('s'), true, Modifiers::default());
    assert!((h.runtime().exploded_view().camera.yaw_deg - drifted_yaw).abs() < 1e-3);
    assert!((h.runtime().exploded_view().camera.z_spacing - z_before_input).abs() < 1e-3);
    assert!(h.runtime().exploded_view().solo_layer.is_none());

    // 7. 严格隔离：DevTools 面板或搜索框聚焦时，裸 `R` 绝不复位 3D 相机。
    h.runtime_mut()
        .focus_devtools_for_test(DEVTOOLS_PANEL_FOCUS_ID);
    h.settle_frame();
    let _ = h
        .runtime_mut()
        .key(AppKey::Character('r'), true, Modifiers::default());
    assert!(
        (h.runtime().exploded_view().camera.yaw_deg - drifted_yaw).abs() < 1e-3,
        "bare R in DevTools panel must not reset 3D camera"
    );
    h.runtime_mut()
        .focus_devtools_for_test(DEVTOOLS_SEARCH_FOCUS_ID);
    h.settle_frame();
    let _ = h
        .runtime_mut()
        .key(AppKey::Character('r'), true, Modifiers::default());
    assert!(
        (h.runtime().exploded_view().camera.yaw_deg - drifted_yaw).abs() < 1e-3,
        "bare R in DevTools search box must not reset 3D camera"
    );

    // 7b. 严格隔离：F9 性能监测器浮层聚焦时，裸 `R` / `]` / `S` 绝不触发 3D 操作。
    let _ = h.runtime_mut().key(
        AppKey::Character('o'),
        true,
        Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::default()
        },
    );
    h.settle_frame();
    let perf_pause_key = pause_button_key(MANAGED_PERF_MONITOR_KEY);
    h.runtime_mut().focus_node(Some(perf_pause_key));
    h.settle_frame();
    assert!(
        h.runtime()
            .focus()
            .focused()
            .is_some_and(is_perf_monitor_focus_id),
        "F9 performance monitor control must hold focus for isolation check"
    );
    let z_before_perf = h.runtime().exploded_view().camera.z_spacing;
    let _ = h
        .runtime_mut()
        .key(AppKey::Character('r'), true, Modifiers::default());
    let _ = h
        .runtime_mut()
        .key(AppKey::Character(']'), true, Modifiers::default());
    let _ = h
        .runtime_mut()
        .key(AppKey::Character('s'), true, Modifiers::default());
    assert!(
        (h.runtime().exploded_view().camera.yaw_deg - drifted_yaw).abs() < 1e-3,
        "bare R in F9 performance monitor must not reset 3D camera"
    );
    assert!(
        (h.runtime().exploded_view().camera.z_spacing - z_before_perf).abs() < 1e-3,
        "bare `]` in F9 performance monitor must not alter 3D z_spacing"
    );
    assert!(
        h.runtime().exploded_view().solo_layer.is_none(),
        "bare S in F9 performance monitor must not toggle 3D Solo"
    );
    let _ = h.runtime_mut().key(
        AppKey::Character('o'),
        true,
        Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::default()
        },
    );
    h.settle_frame();

    // 8. 全局 `Alt+R` 在宿主按钮聚焦时仍可正常复位相机。
    h.runtime_mut().focus_node(Some(HOST_BTN_KEY));
    h.settle_frame();
    let _ = h.runtime_mut().key(
        AppKey::Character('r'),
        true,
        Modifiers {
            alt: true,
            ..Modifiers::default()
        },
    );
    let _ = h.runtime_mut().tick(0.3);
    assert!((h.runtime().exploded_view().camera.yaw_deg - iso_yaw).abs() < 1e-2);
}

/// 验收 4：3D 视口右键 4px 拖动阈值（`< 4px` 放行上下文菜单、`>= 4px` 无缝无锁旋转并吞噬 `pointer_up`）
/// 以及中键平移、`Shift+右键` 平移、滚轮缩放零回归。
#[test]
fn right_click_4px_drag_threshold_and_middle_shift_wheel_no_regression() {
    let mut h = new_exploded_harness();
    h.runtime_mut().set_exploded_view_enabled(true);
    let vp = h.runtime().context().viewport;
    h.runtime_mut()
        .dispatch_devtools_action(DevToolsAction::SetDockSide(DevToolsDockSide::Undocked), vp);
    let _ = h.runtime_mut().tick(0.3);
    h.settle_frame();

    let start = Vec2::new(400.0, 400.0);

    // 1. 右键位移 3.5px（< 4.0px）：不进入旋转，释放时向宿主派发右键上下文菜单事件。
    let yaw_before_short = h.runtime().exploded_view().camera.yaw_deg;
    let right_clicks_before = h.runtime().state().right_clicks;
    let _ = h.runtime_mut().pointer_down(start, PointerButton::Right);
    let _ = h.runtime_mut().pointer_move(start + Vec2::new(3.5, 0.0));
    let _ = h
        .runtime_mut()
        .pointer_up(start + Vec2::new(3.5, 0.0), PointerButton::Right);
    assert!(
        (h.runtime().exploded_view().camera.yaw_deg - yaw_before_short).abs() < 1e-4,
        "right drag < 4px must not orbit camera"
    );
    assert_eq!(
        h.runtime().state().right_clicks,
        right_clicks_before + 1,
        "right release < 4px must dispatch context menu / right-click to host"
    );

    // 2. 右键位移恰好 4.0px（>= 4.0px）：无缝进入无锁旋转并严格吞噬配对 pointer_up。
    let yaw_before_exact = h.runtime().exploded_view().camera.yaw_deg;
    let right_clicks_before_drag = h.runtime().state().right_clicks;
    let _ = h.runtime_mut().pointer_down(start, PointerButton::Right);
    let _ = h.runtime_mut().pointer_move(start + Vec2::new(4.0, 0.0));
    let _ = h.runtime_mut().pointer_move(start + Vec2::new(28.0, 0.0));
    let _ = h
        .runtime_mut()
        .pointer_up(start + Vec2::new(28.0, 0.0), PointerButton::Right);
    assert!(
        (h.runtime().exploded_view().camera.yaw_deg - yaw_before_exact).abs() > 1.0,
        "right drag >= 4px must seamlessly enter unlocked orbit"
    );
    assert_eq!(
        h.runtime().state().right_clicks,
        right_clicks_before_drag,
        "right drag >= 4px must swallow paired pointer_up"
    );

    // 3. 中键拖拽平移零回归。
    let pan_before_mid = h.runtime().exploded_view().camera.pan_offset;
    let _ = h.runtime_mut().pointer_down(start, PointerButton::Middle);
    let _ = h.runtime_mut().pointer_move(start + Vec2::new(30.0, 20.0));
    let _ = h
        .runtime_mut()
        .pointer_up(start + Vec2::new(30.0, 20.0), PointerButton::Middle);
    assert!(
        (h.runtime().exploded_view().camera.pan_offset - pan_before_mid).length() > 1.0,
        "middle button drag must keep panning camera"
    );

    // 4. Shift+右键拖拽 >= 4px 平移零回归。
    let pan_before_shift = h.runtime().exploded_view().camera.pan_offset;
    h.runtime_mut().set_modifiers(Modifiers {
        shift: true,
        ..Modifiers::default()
    });
    let _ = h.runtime_mut().pointer_down(start, PointerButton::Right);
    let _ = h.runtime_mut().pointer_move(start + Vec2::new(24.0, 12.0));
    let _ = h
        .runtime_mut()
        .pointer_up(start + Vec2::new(24.0, 12.0), PointerButton::Right);
    h.runtime_mut().set_modifiers(Modifiers::default());
    assert!(
        (h.runtime().exploded_view().camera.pan_offset - pan_before_shift).length() > 1.0,
        "Shift+Right drag >= 4px must keep panning camera"
    );

    // 5. Ctrl+滚轮缩放零回归。
    let zoom_before_wheel = h.runtime().exploded_view().camera.zoom;
    h.runtime_mut().set_modifiers(Modifiers {
        ctrl: true,
        ..Modifiers::default()
    });
    let _ = h.runtime_mut().wheel(start, Vec2::new(0.0, 2.0));
    h.runtime_mut().set_modifiers(Modifiers::default());
    assert!(
        h.runtime().exploded_view().camera.zoom > zoom_before_wheel,
        "Ctrl+Wheel must keep zooming 3D camera"
    );

    // 6. PendingRight 期间触发 cancel_pointer()：手势状态清零，后续配对 pointer_up 不误触右键菜单或旋转。
    let yaw_before_cancel = h.runtime().exploded_view().camera.yaw_deg;
    let right_clicks_before_cancel = h.runtime().state().right_clicks;
    let _ = h.runtime_mut().pointer_down(start, PointerButton::Right);
    let _ = h.runtime_mut().pointer_move(start + Vec2::new(2.0, 0.0));
    let _ = h.runtime_mut().cancel_pointer();
    let _ = h
        .runtime_mut()
        .pointer_up(start + Vec2::new(2.0, 0.0), PointerButton::Right);
    assert!(
        (h.runtime().exploded_view().camera.yaw_deg - yaw_before_cancel).abs() < 1e-4,
        "cancel_pointer during PendingRight must not orbit camera"
    );
    assert_eq!(
        h.runtime().state().right_clicks,
        right_clicks_before_cancel,
        "cancel_pointer during PendingRight must clear gesture so paired pointer_up does not trigger context menu"
    );

    // 7. PendingRight 期间触发窗口失焦 set_window_focused(false)：手势状态清零，后续配对 pointer_up 不误触右键菜单或旋转。
    let yaw_before_blur = h.runtime().exploded_view().camera.yaw_deg;
    let right_clicks_before_blur = h.runtime().state().right_clicks;
    let _ = h.runtime_mut().pointer_down(start, PointerButton::Right);
    let _ = h.runtime_mut().pointer_move(start + Vec2::new(2.0, 0.0));
    let _ = h.runtime_mut().set_window_focused(false);
    let _ = h.runtime_mut().set_window_focused(true);
    let _ = h
        .runtime_mut()
        .pointer_up(start + Vec2::new(2.0, 0.0), PointerButton::Right);
    assert!(
        (h.runtime().exploded_view().camera.yaw_deg - yaw_before_blur).abs() < 1e-4,
        "window blur during PendingRight must not orbit camera"
    );
    assert_eq!(
        h.runtime().state().right_clicks,
        right_clicks_before_blur,
        "window blur during PendingRight must clear gesture so paired pointer_up does not trigger context menu"
    );
}
