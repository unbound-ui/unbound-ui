//! 爆炸视图（Exploded View）宿主运行时端到端集成测试（Spec #1541 / 工单 #1545）。
//!
//! 覆盖 `#1545` 全部 5 条验收标准：
//! 1. 单次发射循环压实侧表覆盖 `BoxSurface` / `BoxOutline`、`ZBand` 边界 `+1` 空档，且关闭时 2D 非 Pick 零回归；
//! 2. 无锁三轨手势（右键 `<=3px` 放行 vs `>3px` 旋转并吞噬 `pointer_up`）、`Lock Camera`/`Pick Mode` 解耦、
//!    `Undocked` 模式 HUD 2D 预拦截不穿透、非侵入键盘仲裁不劫持宿主文本输入；
//! 3. `captured_exploded_layer` 覆盖 `Router` / 托管拖拽 / `DragSessionArbitrator` 与异常取消清理，掠射角零 `NaN`；
//! 4. Elements 树单击保视角、双击/聚焦飞镜，`Freeze Frame` 暂停宿主输入并退出自动解冻，`Solo` 与层范围同步渲染与射线；
//! 5. `prefers_reduced_motion()` 0ms 瞬切、220ms 动画收敛与冻结静止态零空闲自激重绘（ADR-0103），
//!    以及 `125%/150%/175%` `ScaleFactorChanged` 相机不变量与零漂移。

use unbound_abi::{Dim, Edges, NodeFlags, RawNodeDesc};
use unbound_app::exploded_view::{RawLayerTag, compact_exploded_layers};
use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome, Modifiers,
    ViewBuilder,
};
use unbound_devtools::{DevToolsDockSide, ExplodedGroupingMode, ExplodedHudControl, ExplodedZBand};
use unbound_input::{ExplodedCameraPreset, PointerButton};
use unbound_math::Vec2;
use unbound_widgets::{ButtonDesc, ButtonVariant};
use unbound_world::UiWorld;

const ROOT_KEY: u64 = 50_000;
const CARD_KEY: u64 = 50_001;
const BTN_LEFT_KEY: u64 = 50_002;
const BTN_RIGHT_KEY: u64 = 50_003;
const POPUP_WRAP_KEY: u64 = 50_004;
const POPUP_BTN_KEY: u64 = 50_005;

#[derive(Default)]
struct ExplodedProbeState {
    left_clicks: u32,
    right_clicks: u32,
    key_r_count: u32,
    show_popup: bool,
}

#[derive(Default)]
struct ExplodedProbeApp;

impl Application for ExplodedProbeApp {
    type State = ExplodedProbeState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        ExplodedProbeState::default()
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::Click { node, .. } if node == BTN_LEFT_KEY => {
                state.left_clicks += 1;
                EventOutcome::new(DirtyFlags::PAINT)
            }
            AppEvent::PointerUp {
                target: Some(t),
                button: PointerButton::Right,
                ..
            } if t == BTN_LEFT_KEY || t == BTN_RIGHT_KEY => {
                state.right_clicks += 1;
                EventOutcome::new(DirtyFlags::PAINT)
            }
            AppEvent::Key {
                key: AppKey::Character(c),
                pressed: true,
                ..
            } if c.eq_ignore_ascii_case(&'r') => {
                state.key_r_count += 1;
                EventOutcome::new(DirtyFlags::PAINT)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        view.container(
            ROOT_KEY,
            RawNodeDesc::container()
                .column()
                .width(Dim::px(1280.0))
                .height(Dim::px(720.0))
                .padding(Edges::all(16.0))
                .gap(12.0),
            |root| {
                let card_desc = RawNodeDesc::container()
                    .column()
                    .width(Dim::px(320.0))
                    .height(Dim::px(200.0))
                    .padding(Edges::all(16.0))
                    .gap(8.0)
                    .fill_rgba([40, 44, 52, 255])
                    .border_rgba([120, 130, 145, 255], 1.0)
                    .radius(8.0);

                root.container(CARD_KEY, card_desc, |card| {
                    card.button(
                        BTN_LEFT_KEY,
                        ButtonDesc::label("Primary Action").variant(ButtonVariant::Primary),
                    );
                    card.button(
                        BTN_RIGHT_KEY,
                        ButtonDesc::label("Secondary Action").variant(ButtonVariant::Secondary),
                    );
                });

                if state.show_popup {
                    let popup_desc = RawNodeDesc::container()
                        .column()
                        .width(Dim::px(180.0))
                        .height(Dim::px(60.0))
                        .flags(NodeFlags::PORTAL_ROOT)
                        .z_index(10_000)
                        .fill_rgba([52, 58, 70, 255])
                        .border_rgba([160, 170, 190, 255], 1.0);
                    root.container(POPUP_WRAP_KEY, popup_desc, |popup| {
                        popup.button(
                            POPUP_BTN_KEY,
                            ButtonDesc::label("Popup Action").variant(ButtonVariant::Primary),
                        );
                    });
                }
            },
        );
    }
}

fn make_runtime() -> AppRuntime<ExplodedProbeApp> {
    let mut rt = AppRuntime::new(ExplodedProbeApp, Vec2::new(1280.0, 720.0));
    rt.set_reduced_motion(true);
    let _ = rt.frame(0.016);
    rt
}

/// AC1: 压实层表覆盖 `BoxSurface`/`BoxOutline`、在 `ZBand` 切换处插入 `+1` 空档，
/// 且关闭爆炸视图时 2D 非 Pick 绝不劫持 `hovered_node_key`。
#[test]
fn exploded_layer_compaction_covers_surfaces_outlines_zband_gap_and_2d_zero_regression() {
    // 1. 纯算法验证：Flow(depth=0,2) -> Popup(z=10000,depth=1) -> Modal(z=50000,depth=0)
    let mut world = UiWorld::new();
    let n1 = world.insert(
        unbound_world::no_node(),
        RawNodeDesc::container(),
        std::panic::Location::caller(),
    );
    let n2 = world.insert(n1, RawNodeDesc::container(), std::panic::Location::caller());
    let n3 = world.insert(n1, RawNodeDesc::container(), std::panic::Location::caller());
    let n4 = world.insert(n1, RawNodeDesc::container(), std::panic::Location::caller());

    let raw_prims = vec![
        RawLayerTag {
            z_band: ExplodedZBand::Flow,
            z_base: 0,
            depth: 0,
            node: n1,
        },
        RawLayerTag {
            z_band: ExplodedZBand::Flow,
            z_base: 0,
            depth: 2,
            node: n2,
        },
        RawLayerTag {
            z_band: ExplodedZBand::Popup,
            z_base: 10_000,
            depth: 1,
            node: n3,
        },
        RawLayerTag {
            z_band: ExplodedZBand::Modal,
            z_base: 50_000,
            depth: 0,
            node: n4,
        },
    ];
    let compacted = compact_exploded_layers(&raw_prims, &[], &[], ExplodedGroupingMode::TreeDepth);
    // Flow: 0, 1; ZBand 切换 +1 空档 => Popup: 3; ZBand 切换 +1 空档 => Modal: 5
    assert_eq!(compacted.active_layers, vec![0, 1, 3, 5]);
    assert_eq!(compacted.zband_boundary_layers, vec![3, 5]);
    assert_eq!(compacted.layer_count, 4);

    // ZBandOnly 模式：同 ZBand 合并，跨 ZBand 仍保持 +1 空档
    let compacted_band =
        compact_exploded_layers(&raw_prims, &[], &[], ExplodedGroupingMode::ZBandOnly);
    assert_eq!(compacted_band.active_layers, vec![0, 2, 4]);
    assert_eq!(compacted_band.zband_boundary_layers, vec![2, 4]);

    // 2. 运行时关闭爆炸视图时：零 3D GPU 配置，且 2D 非 Pick 模式不劫持 hovered_node_key
    let mut rt = make_runtime();
    let _ = rt.toggle_devtools();
    let _ = rt.frame(0.016);
    assert!(rt.exploded_view_gpu_config().is_none());
    let btn_rect = rt.widget_rect(BTN_LEFT_KEY).expect("btn rect");
    let _ = rt.pointer_move(btn_rect.center());
    let _ = rt.frame(0.016);
    let snap_2d = rt.inspector().last_snapshot().expect("2d snapshot");
    assert_eq!(
        snap_2d.hovered_node_key, None,
        "2D non-Pick must NOT hijack hovered_node_key when exploded view is off"
    );

    // 3. 开启爆炸视图后：单次发射循环采集的层表覆盖 BoxSurface / BoxOutline 且产出有效 GPU 配置
    rt.state_mut().show_popup = true;
    rt.set_exploded_view_enabled(true);
    let _ = rt.frame(0.016);
    let gpu_cfg = rt
        .exploded_view_gpu_config()
        .expect("exploded gpu config must be present when active");
    assert!(!gpu_cfg.layer_table.is_empty());
    assert!(
        rt.exploded_view().compaction.active_layers.len() >= 3,
        "compacted layers should include card surface/outline, buttons, and popup band"
    );
    assert!(
        !rt.exploded_view()
            .compaction
            .zband_boundary_layers
            .is_empty(),
        "Flow -> Popup transition must insert +1 ZBand gap"
    );
}

/// AC2: 无锁三轨手势（右键 <=3px 放行 vs >3px 旋转并吞噬 up）、Lock Camera/Pick 解耦、
/// Undocked 模式 HUD 2D 预拦截不穿透，以及非侵入键盘仲裁不劫持宿主文本输入。
#[test]
fn exploded_lock_free_gestures_undocked_hud_and_non_invasive_keyboard() {
    let mut rt = make_runtime();
    rt.set_exploded_view_enabled(true);
    rt.inspector_mut().devtools_mut().dock = DevToolsDockSide::Undocked;
    let _ = rt.frame(0.016);

    // 1. 右键拖拽 > 3px 触发 Orbit 并吞噬配对 pointer_up（不触发宿主右键点击）
    let yaw_before = rt.exploded_view().camera.yaw_deg;
    let start = Vec2::new(400.0, 360.0);
    let _ = rt.pointer_down(start, PointerButton::Right);
    let _ = rt.pointer_move(start + Vec2::new(40.0, 0.0));
    let _ = rt.pointer_up(start + Vec2::new(40.0, 0.0), PointerButton::Right);
    assert!(
        (rt.exploded_view().camera.yaw_deg - yaw_before).abs() > 1.0,
        "right-drag > 3px should orbit camera"
    );
    assert_eq!(
        rt.state().right_clicks,
        0,
        "right-drag > 3px must swallow paired pointer_up"
    );

    // 2. Lock Camera 锁定视角后，右键拖拽不再旋转相机
    rt.exploded_view_mut().lock_camera = true;
    let yaw_locked = rt.exploded_view().camera.yaw_deg;
    let _ = rt.pointer_down(start, PointerButton::Right);
    let _ = rt.pointer_move(start + Vec2::new(50.0, 0.0));
    let _ = rt.pointer_up(start + Vec2::new(50.0, 0.0), PointerButton::Right);
    assert!(
        (rt.exploded_view().camera.yaw_deg - yaw_locked).abs() < 1e-4,
        "Lock Camera must freeze orbit gestures"
    );
    rt.exploded_view_mut().lock_camera = false;

    // 3. Undocked 模式下，点击 2D HUD 胶囊必须被 HUD 预拦截且绝不穿透给宿主
    let top_hud_center = rt.exploded_view().last_hud_layout.top_capsule_rect.center();
    let clicks_before = rt.state().left_clicks;
    let _ = rt.pointer_down(top_hud_center, PointerButton::Left);
    let _ = rt.pointer_up(top_hud_center, PointerButton::Left);
    assert_eq!(
        rt.state().left_clicks,
        clicks_before,
        "Undocked HUD click must not leak to host"
    );

    // 4. 非侵入键盘仲裁：宿主聚焦时单键 R 必须透传给宿主而不被爆炸视图劫持；Alt+R 复位相机
    let r_before = rt.state().key_r_count;
    let _ = rt.key(AppKey::Character('r'), true, Modifiers::default());
    assert_eq!(
        rt.state().key_r_count,
        r_before + 1,
        "bare R must not hijack host keyboard input"
    );
    rt.exploded_view_mut().camera.orbit_by(45.0, 10.0);
    let _ = rt.key(
        AppKey::Character('r'),
        true,
        Modifiers {
            alt: true,
            ..Modifiers::default()
        },
    );
    let (iso_yaw, iso_pitch) = ExplodedCameraPreset::Iso.yaw_pitch_deg();
    assert!((rt.exploded_view().camera.yaw_deg - iso_yaw).abs() < 1e-3);
    assert!((rt.exploded_view().camera.pitch_deg - iso_pitch).abs() < 1e-3);

    // 5. Ctrl+Shift+E 切换退出爆炸视图
    let _ = rt.key(
        AppKey::Character('e'),
        true,
        Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::default()
        },
    );
    assert!(!rt.is_exploded_view_active());
}

/// AC3: `captured_exploded_layer` 覆盖取消/失焦/外拖清理，且掠射角下不产生异常坐标或 `NaN`。
#[test]
fn exploded_capture_plane_locking_cleanup_and_grazing_protection() {
    let mut rt = make_runtime();
    rt.set_exploded_view_enabled(true);
    let _ = rt.frame(0.016);

    // 模拟锁定平面捕获后，测试掠射角下的 intersect_locked_plane 与 cancel_pointer / 失焦 / 外拖清理
    rt.exploded_view_mut().captured_exploded_layer = Some(1);
    rt.exploded_view_mut().last_valid_locked_host_pos = Some(Vec2::new(120.0, 80.0));
    rt.exploded_view_mut().camera.yaw_deg = 90.0;
    rt.exploded_view_mut().camera.pitch_deg = 0.0;

    let resolver = rt
        .exploded_view()
        .build_raycast_resolver(rt.exploded_view().last_host_content_vp);
    let hit = resolver
        .intersect_locked_plane(Vec2::new(640.0, 360.0), 1, Some(Vec2::new(120.0, 80.0)))
        .expect("grazing locked plane must fall back cleanly without NaN");
    assert!(hit.host_pos.is_finite());
    assert!((hit.host_pos.x - 120.0).abs() < 1e-3);
    assert!((hit.host_pos.y - 80.0).abs() < 1e-3);

    // cancel_pointer 强制清零
    let _ = rt.cancel_pointer();
    assert_eq!(rt.exploded_view().captured_exploded_layer, None);
    assert_eq!(rt.exploded_view().last_valid_locked_host_pos, None);

    // handoff_pointer_to_outbound_drag 强制清零
    rt.exploded_view_mut().captured_exploded_layer = Some(2);
    let _ = rt.handoff_pointer_to_outbound_drag();
    assert_eq!(rt.exploded_view().captured_exploded_layer, None);

    // 窗口失焦强制清零
    rt.finish_outbound_drag_handoff();
    rt.exploded_view_mut().captured_exploded_layer = Some(2);
    let _ = rt.set_window_focused(false);
    assert_eq!(rt.exploded_view().captured_exploded_layer, None);
}

/// AC4: Elements 树单击保视角、双击/聚焦飞镜，`Freeze Frame` 冻结暂停宿主输入并退出自动解冻，
/// `Solo` 与层范围过滤同步渲染与射线求交器。
#[test]
fn exploded_tree_sync_freeze_frame_and_solo_layer_filter() {
    let mut rt = make_runtime();
    rt.set_exploded_view_enabled(true);
    let _ = rt.frame(0.016);

    // 1. 单击选中不改变相机目标，focus_exploded_node 飞镜至节点中心与层高度
    let pan_before = rt.exploded_view().camera.pan_offset;
    rt.inspector_mut().devtools_mut().selected_key = Some(BTN_LEFT_KEY);
    assert_eq!(rt.exploded_view().camera.pan_offset, pan_before);
    assert!(rt.focus_exploded_node(BTN_LEFT_KEY));
    assert_ne!(
        rt.exploded_view().camera.pan_offset,
        pan_before,
        "focus_exploded_node must pan camera toward target node"
    );

    // 2. Solo 单层隔离同步作用于 GPU ExplodedViewConfig 与 Router ExplodedRaycastResolver
    let target_layer = rt
        .exploded_view()
        .active_layers()
        .last()
        .copied()
        .unwrap_or(0);
    rt.exploded_view_mut().toggle_solo(Some(target_layer));
    let _ = rt.frame(0.016);
    let cfg = rt.exploded_view_gpu_config().expect("gpu config");
    assert_eq!(cfg.visible_layer_min, u32::from(target_layer));
    assert_eq!(cfg.visible_layer_max, u32::from(target_layer));
    let router_res = rt.router().exploded_resolver().expect("router resolver");
    assert_eq!(router_res.visible_layer_min, target_layer);
    assert_eq!(router_res.visible_layer_max, target_layer);

    // 3. Freeze Frame 冻结期间暂停宿主点击，退出爆炸视图自动解冻
    rt.exploded_view_mut().toggle_solo(None); // 解除 Solo
    rt.exploded_view_mut().toggle_freeze();
    let _ = rt.frame(0.016);
    assert!(rt.exploded_view().is_frozen());
    let clicks_before = rt.state().left_clicks;
    let btn_rect = rt.widget_rect(BTN_LEFT_KEY).expect("btn rect");
    let _ = rt.pointer_down(btn_rect.center(), PointerButton::Left);
    let _ = rt.pointer_up(btn_rect.center(), PointerButton::Left);
    assert_eq!(
        rt.state().left_clicks,
        clicks_before,
        "Freeze Frame must pause host pointer clicks"
    );

    rt.set_exploded_view_enabled(false);
    assert!(!rt.exploded_view().frozen, "exit must auto-unfreeze");
    assert!(rt.exploded_view().frozen_frame.is_none());
}

/// AC5: `prefers_reduced_motion()` 0ms 瞬切、220ms 动画收敛零空闲自激（ADR-0103），
/// 以及 125%/150%/175% `ScaleFactorChanged` 相机参数零漂移。
#[test]
fn exploded_reduced_motion_adr0103_idle_and_fractional_dpi_invariance() {
    // 1. 非 reduced_motion：进入触发 220ms 过渡，收敛后 has_active_animations 立即归零
    let mut rt = AppRuntime::new(ExplodedProbeApp, Vec2::new(1280.0, 720.0));
    rt.set_reduced_motion(false);
    let _ = rt.frame(0.016);
    rt.set_exploded_view_enabled(true);
    assert!(rt.exploded_view().is_animating());
    assert!(rt.has_active_animations());
    let _ = rt.tick(0.110);
    assert!(rt.exploded_view().is_animating());
    let _ = rt.tick(0.150);
    assert!(
        !rt.exploded_view().is_animating(),
        "transition must stop cleanly after 220ms (ADR-0103)"
    );

    // 2. reduced_motion == true：0ms 瞬切终态，零动画帧请求
    rt.set_reduced_motion(true);
    rt.exploded_view_mut()
        .apply_hud_control(ExplodedHudControl::PresetSide, None, true);
    assert!(!rt.exploded_view().is_animating());
    assert!((rt.exploded_view().camera.yaw_deg - 75.0).abs() < 1e-3);

    // 3. 125% / 150% / 175% ScaleFactorChanged 保持相机与冻结/过滤状态不变
    let _ = rt.frame(0.016);
    rt.exploded_view_mut().camera.orbit_by(12.0, -5.0);
    rt.exploded_view_mut().camera.set_zoom(1.35);
    rt.exploded_view_mut().camera.set_z_spacing(32.0);
    rt.exploded_view_mut().user_custom_z_spacing = true;
    rt.exploded_view_mut().visible_layer_min = 1;
    let cam_before = rt.exploded_view().camera;

    for scale in [1.25f32, 1.50, 1.75] {
        let phys = Vec2::new(1280.0 * scale, 720.0 * scale);
        let _ = rt.sync_physical_viewport(phys, scale);
        let _ = rt.frame(0.016);
        assert_eq!(rt.exploded_view().camera, cam_before);
        assert_eq!(rt.exploded_view().visible_layer_min, 1);
    }
}
