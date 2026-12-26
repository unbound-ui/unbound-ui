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

#[test]
fn exploded_layer_compaction_covers_surfaces_outlines_zband_gap_and_2d_zero_regression() {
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
    assert_eq!(compacted.active_layers, vec![0, 1, 3, 5]);
    assert_eq!(compacted.zband_boundary_layers, vec![3, 5]);
    assert_eq!(compacted.layer_count, 4);

    let compacted_band =
        compact_exploded_layers(&raw_prims, &[], &[], ExplodedGroupingMode::ZBandOnly);
    assert_eq!(compacted_band.active_layers, vec![0, 2, 4]);
    assert_eq!(compacted_band.zband_boundary_layers, vec![2, 4]);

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

#[test]
fn exploded_lock_free_gestures_undocked_hud_and_non_invasive_keyboard() {
    let mut rt = make_runtime();
    rt.set_exploded_view_enabled(true);
    rt.inspector_mut().devtools_mut().dock = DevToolsDockSide::Undocked;
    let _ = rt.frame(0.016);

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

    let top_hud_center = rt.exploded_view().last_hud_layout.top_capsule_rect.center();
    let clicks_before = rt.state().left_clicks;
    let _ = rt.pointer_down(top_hud_center, PointerButton::Left);
    let _ = rt.pointer_up(top_hud_center, PointerButton::Left);
    assert_eq!(
        rt.state().left_clicks,
        clicks_before,
        "Undocked HUD click must not leak to host"
    );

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
    for _ in 0..3 {
        if !rt.is_exploded_view_active() {
            break;
        }
        let _ = rt.key(AppKey::Escape, true, Modifiers::default());
        let _ = rt.key(AppKey::Escape, false, Modifiers::default());
    }
    assert!(!rt.is_exploded_view_active());
}

#[test]
fn exploded_capture_plane_locking_cleanup_and_grazing_protection() {
    let mut rt = make_runtime();
    rt.set_exploded_view_enabled(true);
    let _ = rt.frame(0.016);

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

    let _ = rt.cancel_pointer();
    assert_eq!(rt.exploded_view().captured_exploded_layer, None);
    assert_eq!(rt.exploded_view().last_valid_locked_host_pos, None);

    rt.exploded_view_mut().captured_exploded_layer = Some(2);
    let _ = rt.handoff_pointer_to_outbound_drag();
    assert_eq!(rt.exploded_view().captured_exploded_layer, None);

    rt.finish_outbound_drag_handoff();
    rt.exploded_view_mut().captured_exploded_layer = Some(2);
    let _ = rt.set_window_focused(false);
    assert_eq!(rt.exploded_view().captured_exploded_layer, None);
}

#[test]
fn exploded_tree_sync_freeze_frame_and_solo_layer_filter() {
    let mut rt = make_runtime();
    rt.set_exploded_view_enabled(true);
    let _ = rt.frame(0.016);

    let pan_before = rt.exploded_view().camera.pan_offset;
    rt.inspector_mut().devtools_mut().selected_key = Some(BTN_LEFT_KEY);
    assert_eq!(rt.exploded_view().camera.pan_offset, pan_before);
    assert!(rt.focus_exploded_node(BTN_LEFT_KEY));
    assert_ne!(
        rt.exploded_view().camera.pan_offset,
        pan_before,
        "focus_exploded_node must pan camera toward target node"
    );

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

    rt.exploded_view_mut().toggle_solo(None);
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

#[test]
fn exploded_reduced_motion_adr0103_idle_and_fractional_dpi_invariance() {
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

    rt.set_reduced_motion(true);
    rt.exploded_view_mut()
        .apply_hud_control(ExplodedHudControl::PresetSide, None, true);
    assert!(!rt.exploded_view().is_animating());
    assert!((rt.exploded_view().camera.yaw_deg - 75.0).abs() < 1e-3);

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

#[test]
fn exploded_non_viewbuilder_z16_fallback_and_hit_region_sync() {
    let mut rt = AppRuntime::new(DirectSceneProbeApp, Vec2::new(1280.0, 720.0));
    rt.set_reduced_motion(true);
    let _ = rt.frame(0.016);
    assert!(rt.exploded_view_gpu_config().is_none());

    rt.set_exploded_view_enabled(true);
    let _ = rt.frame(0.016);

    let compaction = &rt.exploded_view().compaction;
    assert_eq!(compaction.layer_count, 3);
    assert_eq!(compaction.active_layers, vec![0, 1, 3]);
    assert_eq!(compaction.zband_boundary_layers, vec![3]);
    assert_eq!(rt.exploded_view().hud.layer_count, 3);
    assert!(
        rt.exploded_view().camera.z_spacing > 0.0,
        "multi-layer non-ViewBuilder scene must have non-zero adaptive z_spacing"
    );

    let gpu_cfg = rt.exploded_view_gpu_config().expect("gpu config");
    assert!(gpu_cfg.layer_table.len() >= 3);
    assert_eq!(gpu_cfg.layer_table[0] & 0xFFFF, 0);
    assert_eq!(gpu_cfg.layer_table[1] & 0xFFFF, 1);
    assert_eq!(gpu_cfg.layer_table[2] & 0xFFFF, 3);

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

    rt.exploded_view_mut().grouping = ExplodedGroupingMode::ZBandOnly;
    rt.invalidate();
    let _ = rt.frame(0.016);
    assert_eq!(rt.exploded_view().compaction.active_layers, vec![0, 2]);
    assert_eq!(rt.exploded_view().compaction.zband_boundary_layers, vec![2]);
    assert_eq!(region_layer_of(&rt, DIRECT_BG_KEY), Some(0));
    assert_eq!(region_layer_of(&rt, DIRECT_CARD_KEY), Some(0));
    assert_eq!(region_layer_of(&rt, DIRECT_POPUP_KEY), Some(2));
}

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

#[test]
fn exploded_3d_tilted_click_double_click_drag_and_2d_host_coords() {
    let mut rt = AppRuntime::new(DirectSceneProbeApp, Vec2::new(1280.0, 720.0));
    rt.set_reduced_motion(true);
    let _ = rt.frame(0.016);

    rt.set_exploded_view_enabled(true);
    let _ = rt.frame(0.016);

    assert!(rt.exploded_view().camera.yaw_deg.abs() > 5.0);
    assert!(rt.exploded_view().camera.z_spacing > 0.0);

    let target_host = Vec2::new(360.0, 240.0);
    let screen_pos = project_host_point_to_screen(&rt, target_host, 3);
    assert!(
        (screen_pos - target_host).length() > 10.0,
        "projected 3D screen pos {:?} should differ noticeably from 2D host pos {:?}",
        screen_pos,
        target_host
    );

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

    let _ = rt.tick(0.05);
    let _ = rt.pointer_down(screen_pos, PointerButton::Left);
    let _ = rt.pointer_up(screen_pos, PointerButton::Left);
    assert_eq!(
        rt.state().double_clicks.len(),
        1,
        "3D tilted double-click must fire DoubleClick"
    );
    assert_eq!(rt.state().double_clicks[0].0, DIRECT_POPUP_KEY);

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

#[test]
fn exploded_devtools_topbar_button_and_context_menu_entry_sync() {
    let mut rt = make_runtime();
    let _ = rt.toggle_devtools();
    let _ = rt.frame(0.016);

    assert!(!rt.is_exploded_view_active());
    assert!(!rt.devtools_state().exploded_view_active);

    let btn_key = unbound_devtools::devtools_exploded_view_button_key();
    let btn_center =
        find_region_center(&rt, btn_key).expect("DevTools topbar 3D button region must exist");
    let _ = rt.pointer_down(btn_center, PointerButton::Left);
    let _ = rt.pointer_up(btn_center, PointerButton::Left);
    let _ = rt.frame(0.016);
    assert!(rt.is_exploded_view_active());
    assert!(rt.devtools_state().exploded_view_active);

    let btn_center =
        find_region_center(&rt, btn_key).expect("DevTools topbar 3D button region must exist");
    let _ = rt.pointer_down(btn_center, PointerButton::Left);
    let _ = rt.pointer_up(btn_center, PointerButton::Left);
    let _ = rt.frame(0.016);
    assert!(!rt.is_exploded_view_active());
    assert!(!rt.devtools_state().exploded_view_active);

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

#[test]
fn exploded_3d_pick_mode_hud_auto_open_and_no_uiworld_hitregion_fallback() {
    let mut rt = AppRuntime::new(DirectSceneProbeApp, Vec2::new(1280.0, 720.0));
    rt.set_reduced_motion(true);
    let _ = rt.frame(0.016);

    rt.set_exploded_view_enabled(true);
    let _ = rt.frame(0.016);
    assert!(rt.exploded_view().active_node_layers().is_empty());

    let _ = rt.toggle_devtools();
    let _ = rt.frame(0.016);
    assert!(!rt.inspector().enabled());
    assert!(rt.is_exploded_view_active());

    let pick_btn_center = find_region_center(&rt, ExplodedHudControl::TogglePick.key())
        .expect("HUD Pick button region must exist");
    let _ = rt.pointer_down(pick_btn_center, PointerButton::Left);
    let _ = rt.pointer_up(pick_btn_center, PointerButton::Left);
    let _ = rt.frame(0.016);
    assert!(rt.devtools_state().pick_mode.is_element());
    assert!(rt.inspector().enabled());

    let popup_screen = project_host_point_to_screen(&rt, Vec2::new(360.0, 240.0), 3);
    let _ = rt.pointer_move(popup_screen);
    assert_eq!(
        rt.exploded_view().hovered_3d_node_key,
        Some(DIRECT_POPUP_KEY)
    );
    assert_eq!(rt.exploded_view().hovered_3d_layer, Some(3));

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
