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
                        .z_index(unbound_abi::LayerDepth::from_packed(unbound_abi::PackedZ(
                            10_000,
                        )))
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
    // 步骤 3 点击了 HUD 胶囊（会按 Pointer 语义聚焦 HUD），此处先失焦回归宿主域再验证宿主态透传。
    rt.focus_node(None);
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

    // 5. EXPLODED_VIEW_TOGGLE 默认无热键绑定（Ctrl+Shift+E 不应误退出），通过 Escape 安全退出爆炸视图
    let _ = rt.key(
        AppKey::Character('e'),
        true,
        Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::default()
        },
    );
    assert!(
        rt.is_exploded_view_active(),
        "EXPLODED_VIEW_TOGGLE must be unbound by default so Ctrl+Shift+E does not exit"
    );
    // 步骤 3 点击顶部 HUD 胶囊中心可能触发下拉菜单或拾取模式，连续 Escape 逐层退栈至退出爆炸视图
    for _ in 0..3 {
        if !rt.is_exploded_view_active() {
            break;
        }
        let _ = rt.key(AppKey::Escape, true, Modifiers::default());
        let _ = rt.key(AppKey::Escape, false, Modifiers::default());
    }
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

// ─────────────────────────────────────────────────────────────────────────────
// 工单 #1598 回归测试：z16 回退压实、fit_to_stack、3D 指针坐标、HUD 优先级、
// DevTools 顶栏/右键入口与无 UiWorld 3D Pick 回退
// ─────────────────────────────────────────────────────────────────────────────

const DIRECT_BG_KEY: u64 = 60_001;
const DIRECT_CARD_KEY: u64 = 60_002;
const DIRECT_POPUP_KEY: u64 = 60_003;

#[derive(Default)]
struct DirectSceneProbeState {
    clicks: Vec<(u64, Vec2)>,
    double_clicks: Vec<(u64, Vec2)>,
    downs: Vec<(u64, Vec2, Vec2)>,
    drag_moves: Vec<(u64, Vec2)>,
    ups: Vec<(Option<u64>, Vec2, Vec2)>,
}

#[derive(Default)]
struct DirectSceneProbeApp;

fn make_direct_rect_prim(rect: unbound_math::Rect, z16: u16) -> unbound_gpu::GpuPrimitiveInstance {
    let fill_rgba = unbound_gpu::pack_rgba8([60, 80, 110, 255]);
    let flags = unbound_gpu::PrimFlags::with_sub(
        unbound_gpu::SubElement::Background,
        unbound_gpu::PrimFlags::DIRECT_RGBA_FILL,
    )
    .bits();
    unbound_gpu::GpuPrimitiveInstance {
        chunk_id: [0, 0],
        local_pos: [rect.origin.x, rect.origin.y],
        size: [rect.size.x, rect.size.y],
        corner_radii: [0; 4],
        border_width: 0,
        shadow_blur: 0,
        transform_idx: 0,
        clip_idx: unbound_gpu::CLIP_NONE,
        fill_token_or_uv: fill_rgba,
        border_token_or_tex: 0,
        prim_type_and_flags: unbound_gpu::GpuPrimitiveInstance::pack_type(
            unbound_gpu::PrimType::RoundedRect,
            unbound_gpu::BlendMode::Normal,
            flags,
        ),
        z_and_opacity: unbound_gpu::GpuPrimitiveInstance::pack_z_opacity(z16, 1.0),
        extra_payload_idx: 0,
    }
}

impl Application for DirectSceneProbeApp {
    type State = DirectSceneProbeState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        DirectSceneProbeState::default()
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::PointerDown {
                target: Some(node),
                pos,
                ..
            } => {
                state.downs.push((node, pos, ctx.pointer));
                EventOutcome::new(DirtyFlags::PAINT)
            }
            AppEvent::PointerUp { target, pos, .. } => {
                state.ups.push((target, pos, ctx.pointer));
                EventOutcome::new(DirtyFlags::PAINT)
            }
            AppEvent::Click { node, pos, .. } => {
                state.clicks.push((node, pos));
                EventOutcome::new(DirtyFlags::PAINT)
            }
            AppEvent::DoubleClick { node, pos } => {
                state.double_clicks.push((node, pos));
                EventOutcome::new(DirtyFlags::PAINT)
            }
            AppEvent::Drag { node, pos, .. } => {
                state.drag_moves.push((node, pos));
                EventOutcome::new(DirtyFlags::PAINT)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
        // 故意绕过 ViewBuilder / UiWorld，直接向 SceneCollector 追加图元与热区（镜像 apps/showcase）。
        let bg_rect = unbound_math::Rect::new(40.0, 40.0, 600.0, 400.0);
        let card_rect = unbound_math::Rect::new(120.0, 120.0, 260.0, 160.0);
        let popup_rect = unbound_math::Rect::new(260.0, 180.0, 200.0, 120.0);

        let collector = view.collector();
        collector
            .primitives
            .push(make_direct_rect_prim(bg_rect, 10));
        collector
            .primitives
            .push(make_direct_rect_prim(card_rect, 50));
        collector
            .primitives
            .push(make_direct_rect_prim(popup_rect, 10_200));

        let r_bg = unbound_input::HitRegion::new(
            DIRECT_BG_KEY,
            unbound_input::HitLayer::Canvas,
            10,
            bg_rect,
        );
        let r_card = unbound_input::HitRegion::new(
            DIRECT_CARD_KEY,
            unbound_input::HitLayer::Canvas,
            50,
            card_rect,
        );
        let r_popup = unbound_input::HitRegion::new(
            DIRECT_POPUP_KEY,
            unbound_input::HitLayer::Canvas,
            10_200,
            popup_rect,
        );

        collector.regions.push(r_bg);
        collector.regions.push(r_card);
        collector.regions.push(r_popup);
    }
}

/// 将宿主 2D 逻辑点 `(host_pos, layer)` 通过当前爆炸相机投影至窗口 2D 屏幕坐标。
fn project_host_point_to_screen<A: Application>(
    rt: &AppRuntime<A>,
    host_pos: Vec2,
    layer: u16,
) -> Vec2 {
    let vp = rt.exploded_view().last_host_content_vp;
    let cam = rt.exploded_view().camera;
    let mat = cam.view_proj_matrix(vp.size);
    let z = f32::from(layer) * cam.z_spacing;
    let cx = mat[0][0] * host_pos.x + mat[1][0] * host_pos.y + mat[2][0] * z + mat[3][0];
    let cy = mat[0][1] * host_pos.x + mat[1][1] * host_pos.y + mat[2][1] * z + mat[3][1];
    let cw = mat[0][3] * host_pos.x + mat[1][3] * host_pos.y + mat[2][3] * z + mat[3][3];
    let ndc_x = cx / cw;
    let ndc_y = cy / cw;
    Vec2::new(
        vp.origin.x + (ndc_x * 0.5 + 0.5) * vp.size.x,
        vp.origin.y + (ndc_y * 0.5 + 0.5) * vp.size.y,
    )
}

fn find_region_center<A: Application>(rt: &AppRuntime<A>, key: u64) -> Option<Vec2> {
    rt.router()
        .regions()
        .iter()
        .find(|r| r.node == key)
        .map(|r| r.bounds.center())
}

/// #1598 AC1: 非 ViewBuilder 直接提交场景的 CPU 侧 z16 回退压实、GPU/HUD/HitRegion 100% 同源与非零层间距。
#[test]
fn exploded_non_viewbuilder_z16_fallback_and_hit_region_sync() {
    let mut rt = AppRuntime::new(DirectSceneProbeApp, Vec2::new(1280.0, 720.0));
    rt.set_reduced_motion(true);
    let _ = rt.frame(0.016);
    assert!(rt.exploded_view_gpu_config().is_none());

    rt.set_exploded_view_enabled(true);
    let _ = rt.frame(0.016);

    // 3 个不同 z16（Flow: 10, 50; Popup: 10200）=> active_layers = [0, 1, 3]，ZBand 切换插入 +1 空档
    let compaction = &rt.exploded_view().compaction;
    assert_eq!(compaction.layer_count, 3);
    assert_eq!(compaction.active_layers, vec![0, 1, 3]);
    assert_eq!(compaction.zband_boundary_layers, vec![3]);
    assert_eq!(rt.exploded_view().hud.layer_count, 3);
    assert!(
        rt.exploded_view().camera.z_spacing > 0.0,
        "multi-layer non-ViewBuilder scene must have non-zero adaptive z_spacing"
    );

    // GPU layer_table 必须与压实结果 100% 同源（绝不被 0 覆盖）
    let gpu_cfg = rt.exploded_view_gpu_config().expect("gpu config");
    assert!(gpu_cfg.layer_table.len() >= 3);
    assert_eq!(gpu_cfg.layer_table[0] & 0xFFFF, 0);
    assert_eq!(gpu_cfg.layer_table[1] & 0xFFFF, 1);
    assert_eq!(gpu_cfg.layer_table[2] & 0xFFFF, 3);

    // 非 DEBUG_LAYER HitRegion::exploded_layer 同步映射至同一压实层表
    let region_layer_of = |rt: &AppRuntime<DirectSceneProbeApp>, key: u64| {
        rt.router()
            .regions()
            .iter()
            .find(|r| r.layer != unbound_input::DEBUG_LAYER && r.node == key)
            .map(|r| r.exploded_layer)
    };
    assert_eq!(region_layer_of(&rt, DIRECT_BG_KEY), Some(0));
    assert_eq!(region_layer_of(&rt, DIRECT_CARD_KEY), Some(1));
    assert_eq!(region_layer_of(&rt, DIRECT_POPUP_KEY), Some(3));

    // ZBandOnly 模式：Flow 合并为 0，Popup 跨越 ZBand 空档为 2
    rt.exploded_view_mut().grouping = ExplodedGroupingMode::ZBandOnly;
    rt.invalidate();
    let _ = rt.frame(0.016);
    assert_eq!(rt.exploded_view().compaction.active_layers, vec![0, 2]);
    assert_eq!(rt.exploded_view().compaction.zband_boundary_layers, vec![2]);
    assert_eq!(region_layer_of(&rt, DIRECT_BG_KEY), Some(0));
    assert_eq!(region_layer_of(&rt, DIRECT_CARD_KEY), Some(0));
    assert_eq!(region_layer_of(&rt, DIRECT_POPUP_KEY), Some(2));
}

/// #1598 AC2: 首次进入与 Reset / Alt+R 自动调用 fit_to_stack 居中展示全貌，用户手动缩放/平移后不强行覆盖。
#[test]
fn exploded_fit_to_stack_on_enter_reset_and_preserves_manual_camera() {
    let mut rt = AppRuntime::new(DirectSceneProbeApp, Vec2::new(1280.0, 720.0));
    rt.set_reduced_motion(true);
    let _ = rt.frame(0.016);

    rt.set_exploded_view_enabled(true);
    let _ = rt.frame(0.016);

    let cam_initial = rt.exploded_view().camera;
    let max_layer = rt.exploded_view().max_active_layer();
    let expected_target_z = 0.5 * f32::from(max_layer) * cam_initial.z_spacing;
    assert!(
        (cam_initial.target_z - expected_target_z).abs() < 1e-2,
        "target_z ({}) should be anchored to 0.5 * max_z ({})",
        cam_initial.target_z,
        expected_target_z
    );
    assert!(
        cam_initial.zoom < 1.0 && cam_initial.zoom >= 0.25,
        "Iso multi-layer stack should fit into HUD safe area with zoom in [0.25, 1.0), got {}",
        cam_initial.zoom
    );

    // 用户手动缩放 + 平移后，后续帧绝不强行覆盖
    let host_center = rt.exploded_view().last_host_content_vp.center();
    rt.set_modifiers(Modifiers {
        ctrl: true,
        ..Modifiers::default()
    });
    let _ = rt.wheel(host_center, Vec2::new(0.0, 2.0));
    rt.set_modifiers(Modifiers::default());
    let _ = rt.pointer_down(host_center, PointerButton::Middle);
    let _ = rt.pointer_move(host_center + Vec2::new(40.0, 25.0));
    let _ = rt.pointer_up(host_center + Vec2::new(40.0, 25.0), PointerButton::Middle);
    let manual_cam = rt.exploded_view().camera;
    assert_ne!(manual_cam.zoom, cam_initial.zoom);
    assert_ne!(manual_cam.pan_offset, Vec2::ZERO);

    let _ = rt.frame(0.016);
    assert_eq!(rt.exploded_view().camera.zoom, manual_cam.zoom);
    assert_eq!(rt.exploded_view().camera.pan_offset, manual_cam.pan_offset);

    // Alt+R 复位重新调用 fit_to_stack 居中
    let _ = rt.key(
        AppKey::Character('r'),
        true,
        Modifiers {
            alt: true,
            ..Modifiers::default()
        },
    );
    let _ = rt.frame(0.016);
    let reset_cam = rt.exploded_view().camera;
    assert_eq!(reset_cam.pan_offset, Vec2::ZERO);
    assert!((reset_cam.zoom - cam_initial.zoom).abs() < 1e-3);
    assert!((reset_cam.target_z - expected_target_z).abs() < 1e-2);
}

/// #1598 AC3: 3D 倾斜视角下左键点击、双击、拖拽正常触发（零二次投影吞噬），且宿主收到准确 2D 宿主逻辑坐标。
#[test]
fn exploded_3d_tilted_click_double_click_drag_and_2d_host_coords() {
    let mut rt = AppRuntime::new(DirectSceneProbeApp, Vec2::new(1280.0, 720.0));
    rt.set_reduced_motion(true);
    let _ = rt.frame(0.016);

    rt.set_exploded_view_enabled(true);
    let _ = rt.frame(0.016);

    // 确认处于 3D 倾斜视角且层间距非零
    assert!(rt.exploded_view().camera.yaw_deg.abs() > 5.0);
    assert!(rt.exploded_view().camera.z_spacing > 0.0);

    // 目标为第 3 层的 Popup 区域中心 (360, 240)
    let target_host = Vec2::new(360.0, 240.0);
    let screen_pos = project_host_point_to_screen(&rt, target_host, 3);
    // 确认 3D 倾斜投影后的屏幕坐标显著不同于 2D 宿主坐标（杜绝同义反复）
    assert!(
        (screen_pos - target_host).length() > 10.0,
        "projected 3D screen pos {:?} should differ noticeably from 2D host pos {:?}",
        screen_pos,
        target_host
    );

    // 1. 左键单击：必须触发 Click，且事件与 ctx.pointer 坐标均为 2D 宿主逻辑坐标
    let _ = rt.pointer_move(screen_pos);
    let _ = rt.pointer_down(screen_pos, PointerButton::Left);
    let _ = rt.pointer_up(screen_pos, PointerButton::Left);
    assert_eq!(
        rt.state().clicks.len(),
        1,
        "3D tilted left-click must fire Click without double-projection drop"
    );
    let (clicked_node, clicked_pos) = rt.state().clicks[0];
    assert_eq!(clicked_node, DIRECT_POPUP_KEY);
    assert!(
        (clicked_pos - target_host).length() < 2.0,
        "Click position {:?} must match 2D host coord {:?}",
        clicked_pos,
        target_host
    );
    let (_, down_pos, down_ctx_ptr) = rt.state().downs[0];
    assert!((down_pos - target_host).length() < 2.0);
    assert!((down_ctx_ptr - target_host).length() < 2.0);

    // 2. 紧接第二次点击：触发 DoubleClick
    let _ = rt.tick(0.05);
    let _ = rt.pointer_down(screen_pos, PointerButton::Left);
    let _ = rt.pointer_up(screen_pos, PointerButton::Left);
    assert_eq!(
        rt.state().double_clicks.len(),
        1,
        "3D tilted double-click must fire DoubleClick"
    );
    assert_eq!(rt.state().double_clicks[0].0, DIRECT_POPUP_KEY);

    // 3. 在锁定层平面拖拽：首步越阈触发 DragStart，续步触发 Drag 并携带 2D 宿主逻辑坐标
    let drag_mid_host = Vec2::new(380.0, 248.0);
    let drag_mid_screen = project_host_point_to_screen(&rt, drag_mid_host, 3);
    let drag_end_host = Vec2::new(400.0, 255.0);
    let drag_end_screen = project_host_point_to_screen(&rt, drag_end_host, 3);
    let _ = rt.tick(0.5);
    let _ = rt.pointer_down(screen_pos, PointerButton::Left);
    let _ = rt.pointer_move(drag_mid_screen);
    let _ = rt.pointer_move(drag_end_screen);
    let _ = rt.pointer_up(drag_end_screen, PointerButton::Left);
    assert!(
        !rt.state().drag_moves.is_empty(),
        "3D tilted drag must emit DragMove events"
    );
    let (drag_node, drag_pos) = *rt.state().drag_moves.last().unwrap();
    assert_eq!(drag_node, DIRECT_POPUP_KEY);
    assert!(
        (drag_pos - drag_end_host).length() < 2.5,
        "DragMove position {:?} must match 2D host coord {:?}",
        drag_pos,
        drag_end_host
    );
}

/// #1598 AC4: pick_mode 开启时，拖动顶栏 Z-Spacing 滑块必须正常更新 z_spacing（绝不被 DevTools 吞噬）。
#[test]
fn exploded_hud_z_slider_drag_not_swallowed_by_pick_mode() {
    let mut rt = make_runtime();
    rt.set_exploded_view_enabled(true);
    let _ = rt.frame(0.016);

    rt.inspector_mut().devtools_mut().pick_mode = unbound_devtools::DevToolsPickMode::Element;
    let _ = rt.frame(0.016);

    let track = rt.exploded_view().last_hud_layout.z_slider_track_rect;
    assert!(track.size.x > 10.0, "z_slider_track_rect must be valid");
    let start = Vec2::new(track.origin.x + 2.0, track.center().y);
    let end = Vec2::new(track.origin.x + track.size.x - 2.0, track.center().y);

    let _ = rt.pointer_down(start, PointerButton::Left);
    let spacing_at_start = rt.exploded_view().camera.z_spacing;
    let _ = rt.pointer_move(end);
    let spacing_at_end = rt.exploded_view().camera.z_spacing;
    let _ = rt.pointer_up(end, PointerButton::Left);

    assert!(
        spacing_at_end > spacing_at_start + 20.0,
        "dragging Z-Spacing slider under pick_mode must update z_spacing ({} -> {})",
        spacing_at_start,
        spacing_at_end
    );
}

/// #1598 AC5: DevTools 顶栏 3D 按钮与右键菜单可切换爆炸视图，且 exploded_view_active 每帧同步。
#[test]
fn exploded_devtools_topbar_button_and_context_menu_entry_sync() {
    let mut rt = make_runtime();
    let _ = rt.toggle_devtools();
    let _ = rt.frame(0.016);

    assert!(!rt.is_exploded_view_active());
    assert!(!rt.devtools_state().exploded_view_active);

    // 1. 点击 DevTools 顶栏 3D 爆炸视图按钮开启
    let btn_key = unbound_devtools::devtools_exploded_view_button_key();
    let btn_center =
        find_region_center(&rt, btn_key).expect("DevTools topbar 3D button region must exist");
    let _ = rt.pointer_down(btn_center, PointerButton::Left);
    let _ = rt.pointer_up(btn_center, PointerButton::Left);
    let _ = rt.frame(0.016);
    assert!(rt.is_exploded_view_active());
    assert!(rt.devtools_state().exploded_view_active);

    // 2. 再次点击顶栏按钮关闭
    let btn_center =
        find_region_center(&rt, btn_key).expect("DevTools topbar 3D button region must exist");
    let _ = rt.pointer_down(btn_center, PointerButton::Left);
    let _ = rt.pointer_up(btn_center, PointerButton::Left);
    let _ = rt.frame(0.016);
    assert!(!rt.is_exploded_view_active());
    assert!(!rt.devtools_state().exploded_view_active);

    // 3. 通过 DevTools Elements 树右键菜单 ToggleExplodedView 切换开启
    let snapshot = rt
        .inspector()
        .last_snapshot()
        .expect("devtools snapshot")
        .clone();
    assert!(!snapshot.nodes.is_empty());
    rt.inspector_mut()
        .devtools_mut()
        .open_tree_context_menu_with_source(&snapshot, 0, Vec2::new(980.0, 200.0), false);
    let item_idx = rt
        .devtools_state()
        .context_menu
        .items
        .iter()
        .position(|i| i.action == unbound_devtools::DevToolsContextAction::ToggleExplodedView)
        .expect("context menu must contain ToggleExplodedView");
    let _ = rt.frame(0.016);
    let item_key = unbound_devtools::devtools_context_menu_item_key(item_idx);
    let item_center =
        find_region_center(&rt, item_key).expect("context menu ToggleExplodedView item region");
    let _ = rt.pointer_down(item_center, PointerButton::Left);
    let _ = rt.pointer_up(item_center, PointerButton::Left);
    let _ = rt.frame(0.016);
    assert!(rt.is_exploded_view_active());
    assert!(rt.devtools_state().exploded_view_active);
}

/// #1598 AC6: DevTools 关闭态点击 HUD Pick 自动启用 3D 悬停高亮并在选中后展开 DevTools；
/// 无 UiWorld 场景回退使用 HitRegion 发射 3D 悬停/选中高亮框。
#[test]
fn exploded_3d_pick_mode_hud_auto_open_and_no_uiworld_hitregion_fallback() {
    let mut rt = AppRuntime::new(DirectSceneProbeApp, Vec2::new(1280.0, 720.0));
    rt.set_reduced_motion(true);
    let _ = rt.frame(0.016);

    rt.set_exploded_view_enabled(true);
    let _ = rt.frame(0.016);
    assert!(rt.exploded_view().active_node_layers().is_empty());

    // 先关闭 DevTools（保持爆炸视图激活）
    let _ = rt.toggle_devtools();
    let _ = rt.frame(0.016);
    assert!(!rt.inspector().enabled());
    assert!(rt.is_exploded_view_active());

    // 点击底部 HUD Pick 按钮：自动启用 inspector 并开启 pick_mode
    let pick_btn_center = find_region_center(&rt, ExplodedHudControl::TogglePick.key())
        .expect("HUD Pick button region must exist");
    let _ = rt.pointer_down(pick_btn_center, PointerButton::Left);
    let _ = rt.pointer_up(pick_btn_center, PointerButton::Left);
    let _ = rt.frame(0.016);
    assert!(rt.devtools_state().pick_mode.is_element());
    assert!(rt.inspector().enabled());

    // 在 3D 视角下悬停到 Popup HitRegion（第 3 层）：必须走 3D 射线并命中 DIRECT_POPUP_KEY
    let popup_screen = project_host_point_to_screen(&rt, Vec2::new(360.0, 240.0), 3);
    let _ = rt.pointer_move(popup_screen);
    assert_eq!(
        rt.exploded_view().hovered_3d_node_key,
        Some(DIRECT_POPUP_KEY)
    );
    assert_eq!(rt.exploded_view().hovered_3d_layer, Some(3));

    // 渲染帧后快照中必须包含合成的 HitRegion 节点与 3D 悬停键
    let _ = rt.frame(0.016);
    let snap_hover = rt.inspector().last_snapshot().expect("hover snapshot");
    assert_eq!(snap_hover.hovered_node_key, Some(DIRECT_POPUP_KEY));
    assert!(
        snap_hover
            .nodes
            .iter()
            .any(|n| n.key == DIRECT_POPUP_KEY && n.exploded_layer == 3),
        "no-UiWorld fallback must inject hovered HitRegion into snapshot for 3D highlight"
    );

    // 左键点击拾取该 HitRegion：选中、退出 pick_mode 并保持 DevTools 开启
    let _ = rt.pointer_down(popup_screen, PointerButton::Left);
    let _ = rt.pointer_up(popup_screen, PointerButton::Left);
    assert_eq!(rt.devtools_state().selected_key, Some(DIRECT_POPUP_KEY));
    assert!(!rt.devtools_state().pick_mode.is_active());
    assert!(rt.inspector().enabled());

    let _ = rt.frame(0.016);
    let snap_sel = rt.inspector().last_snapshot().expect("selected snapshot");
    let sel = snap_sel
        .selected
        .as_ref()
        .expect("no-UiWorld fallback must synthesize selected HitRegion detail");
    assert_eq!(sel.key, DIRECT_POPUP_KEY);
    assert_eq!(sel.exploded_layer, 3);
}

#[test]
fn exploded_mixed_scene_unified_compaction_keeps_gpu_hud_raycast_in_sync() {
    use unbound_app::exploded_view::{RawLayerTag, compact_exploded_layers_unified};
    use unbound_devtools::{ExplodedGroupingMode, ExplodedZBand};
    use unbound_gpu::{CLIP_NONE, GpuPrimitiveInstance};
    use unbound_input::HitRegion;
    use unbound_math::Rect;
    use unbound_world::NodeId;

    let make_prim = |z: u16| GpuPrimitiveInstance {
        chunk_id: [0, 0],
        local_pos: [0.0, 0.0],
        size: [100.0, 100.0],
        corner_radii: [0; 4],
        border_width: 0,
        shadow_blur: 0,
        transform_idx: 0,
        clip_idx: CLIP_NONE,
        fill_token_or_uv: 0,
        border_token_or_tex: 0,
        prim_type_and_flags: 0,
        z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z, 1.0),
        extra_payload_idx: 0,
    };

    let tagged_prim = make_prim(10);
    let untagged_tail_prim = make_prim(55_000);
    let raw_prim_tags = vec![RawLayerTag {
        z_band: ExplodedZBand::Flow,
        z_base: 10,
        depth: 0,
        node: NodeId::default(),
    }];
    let regions = vec![
        HitRegion::ui(1, 10, Rect::new(0.0, 0.0, 100.0, 100.0)),
        HitRegion::ui(2, 55_000, Rect::new(20.0, 20.0, 80.0, 80.0)),
    ];

    let res = compact_exploded_layers_unified(
        &raw_prim_tags,
        &[],
        &[],
        &[tagged_prim, untagged_tail_prim],
        &[],
        &regions,
        ExplodedGroupingMode::TreeDepth,
    );
    assert_eq!(res.layer_count, 2);
    assert_eq!(res.prim_layers.len(), 2);
    assert_eq!(res.region_layers.len(), 2);
    let l0 = (res.prim_layers[0] & 0xFFFF) as u16;
    let l1 = (res.prim_layers[1] & 0xFFFF) as u16;
    assert!(
        l1 > l0,
        "tail untagged popup primitive must sit above flow layer"
    );
    assert_eq!(res.active_layers, vec![l0, l1]);
    assert_eq!(res.region_layers, vec![l0, l1]);
}
