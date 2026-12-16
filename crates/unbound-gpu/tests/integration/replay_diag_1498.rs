//! `#1498` 离屏重放、2×2 Scissor 像素历史与 6 种懒加载诊断视图 Lavapipe 集成测试。

use unbound_gpu::capture::{
    CaptureMode, DiagnosticViewMode, FrozenExternalResourceRef, PixelHistoryKind,
};
use unbound_gpu::custom_pass::{
    CustomViewportPass, ViewportDepthMode, ViewportId, ViewportMsaa, ViewportPassContext,
    ViewportPrePassContext, ViewportRenderPassDesc,
};
use unbound_gpu::data::{CLIP_NONE, GpuClipNode, GpuPrimitiveInstance, GpuTransform, PrimType};
use unbound_gpu::frame::{BackdropRequest, Camera, Renderer, SceneUpload};
use unbound_gpu::pixel_history::{CustomViewportPlacement, NodePrimitiveSpan, PixelHistoryQuery};
use unbound_gpu::replay::{ReplayRequest, ReplayTarget};
use unbound_gpu::try_headless_gpu;

fn f32_to_f16(v: f32) -> u16 {
    unbound_math::f16::f32_to_f16(v)
}

fn rgba_f16(r: f32, g: f32, b: f32, a: f32) -> [u16; 4] {
    [f32_to_f16(r), f32_to_f16(g), f32_to_f16(b), f32_to_f16(a)]
}

/// 构造测试主题 LUT：严禁修改槽位 `2`（`Token::SURFACE` 清屏色），保持背景为纯黑 `(0,0,0,1)`。
fn build_test_theme() -> Vec<[u16; 4]> {
    let mut theme = vec![rgba_f16(0.0, 0.0, 0.0, 1.0); 32];
    theme[10] = rgba_f16(1.0, 0.0, 0.0, 1.0); // 纯红
    theme[11] = rgba_f16(0.0, 1.0, 0.0, 1.0); // 纯绿
    theme[12] = rgba_f16(0.0, 0.0, 1.0, 1.0); // 纯蓝
    theme[13] = rgba_f16(1.0, 1.0, 0.0, 1.0); // 纯黄
    theme
}

fn make_rect(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    z: u16,
    fill_token: u32,
    clip_idx: u32,
) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        local_pos: [x, y],
        size: [w, h],
        corner_radii: [0; 4],
        z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z, 1.0),
        prim_type_and_flags: PrimType::RoundedRect as u32,
        fill_token_or_uv: fill_token,
        border_token_or_tex: 0,
        clip_idx,
        transform_idx: 0,
        ..GpuPrimitiveInstance::default()
    }
}

fn pixel_bgra(bytes: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let idx = ((y * width + x) * 4) as usize;
    [bytes[idx], bytes[idx + 1], bytes[idx + 2], bytes[idx + 3]]
}

#[derive(Debug)]
struct SolidColorViewportPass {
    id: ViewportId,
    label: &'static str,
}

impl CustomViewportPass for SolidColorViewportPass {
    fn viewport_id(&self) -> ViewportId {
        self.id
    }

    fn debug_label(&self) -> Option<&str> {
        Some(self.label)
    }

    fn pre_render(&mut self, _ctx: &ViewportPrePassContext<'_>) {}

    fn record_pass(&mut self, _ctx: &ViewportPassContext<'_>) {}
}

#[test]
fn diagnostic_views_lazy_compile_and_six_modes_offscreen_and_live() {
    let Some(gpu) = try_headless_gpu(4 * 1024 * 1024, 1024 * 1024) else {
        eprintln!("skip: no Vulkan GPU/Lavapipe available");
        return;
    };
    let (w, h) = (128u32, 128u32);
    let mut renderer = Renderer::new(gpu, w, h).expect("create renderer");
    renderer
        .write_theme(&build_test_theme())
        .expect("write theme");

    // 1. 常态启动与 Normal / PassIsolation 模式严禁触发诊断管线编译。
    assert!(!renderer.is_diagnostic_pipelines_compiled());

    let clips = [GpuClipNode {
        aabb_clip: [16.0, 16.0, 80.0, 80.0],
        rounded_clip_0: [0.0; 4],
        rounded_clip_1: [0.0; 4],
        radii_0: [0; 4],
        radii_1: [0; 4],
        corner_n: [2.0, 2.0],
        _pad: [0; 2],
    }];
    let transforms = [GpuTransform::default()];
    let prims = [
        // 底层大红矩形 [10..90, 10..90]
        make_rect(10.0, 10.0, 80.0, 80.0, 10, 10, 0),
        // 上层重叠绿矩形 [40..100, 40..100]（在 [40..80, 40..80] 与底层形成 2 层 Overdraw）
        make_rect(40.0, 40.0, 68.0, 68.0, 20, 11, CLIP_NONE),
    ];
    let scene = SceneUpload {
        primitives: &prims,
        transforms: &transforms,
        clips: &clips,
        payloads: &[],
        backdrops: &[],
        generation: 1,
        camera: Camera::ui((w as f32, h as f32), 1.0),
        key_prefix: 0,
        dirty_ranges: &[],
        aux_changed: true,
        canvas_camera: None,
        canvas_primitive_count: 0,
    };

    renderer
        .arm_one_shot_capture(CaptureMode::Inspect)
        .expect("arm one-shot capture");
    renderer.render(&scene).expect("render inspect frame");
    // 驱动槽位退役拿到抓帧交付物。
    for _ in 0..3 {
        renderer.render(&scene).expect("pump retirement");
    }
    assert!(
        !renderer.is_diagnostic_pipelines_compiled(),
        "Normal rendering must not compile diagnostic pipelines"
    );

    let capture = renderer
        .take_completed_capture()
        .expect("completed inspect capture");
    let frozen = capture.capture.frozen_scene.as_ref().expect("frozen scene");

    // PassIsolation 也不触发 4 条诊断片元管线编译。
    let iso_out = renderer
        .replay_frozen_scene(
            frozen,
            ReplayRequest {
                target: ReplayTarget::FullFrame,
                diagnostic_mode: DiagnosticViewMode::PassIsolation { pass_index: 99 },
                extent_override: None,
            },
        )
        .expect("replay pass isolation miss");
    assert!(
        !renderer.is_diagnostic_pipelines_compiled(),
        "PassIsolation must not compile diagnostic pipelines"
    );
    let iso_bytes = iso_out
        .texture
        .readback_color_bytes(&renderer.gpu)
        .expect("readback iso");
    assert_eq!(pixel_bgra(&iso_bytes, w, 50, 50)[0..3], [0, 0, 0]);
    unsafe { iso_out.texture.destroy(&renderer.gpu) };

    // 2. 触发 Overdraw 懒编译并校验 2 层重叠区亮度 > 1 层区亮度。
    let overdraw_out = renderer
        .replay_frozen_scene(
            frozen,
            ReplayRequest {
                target: ReplayTarget::FullFrame,
                diagnostic_mode: DiagnosticViewMode::Overdraw,
                extent_override: None,
            },
        )
        .expect("replay overdraw");
    assert!(renderer.is_diagnostic_pipelines_compiled());
    let od_bytes = overdraw_out
        .texture
        .readback_color_bytes(&renderer.gpu)
        .expect("readback overdraw");
    let single_px = pixel_bgra(&od_bytes, w, 25, 25);
    let overlap_px = pixel_bgra(&od_bytes, w, 55, 55);
    let single_sum = u32::from(single_px[0]) + u32::from(single_px[1]) + u32::from(single_px[2]);
    let overlap_sum =
        u32::from(overlap_px[0]) + u32::from(overlap_px[1]) + u32::from(overlap_px[2]);
    assert!(
        overlap_sum > single_sum && single_sum > 0,
        "Overdraw overlap ({overlap_sum}) must be brighter than single layer ({single_sum})"
    );
    unsafe { overdraw_out.texture.destroy(&renderer.gpu) };

    // 3. 校验 Wireframe / ClipBounds / OpaqueCore 均能正常离屏产出非空像素。
    for mode in [
        DiagnosticViewMode::Wireframe,
        DiagnosticViewMode::ClipBounds,
        DiagnosticViewMode::OpaqueCore,
    ] {
        let out = renderer
            .replay_frozen_scene(
                frozen,
                ReplayRequest {
                    target: ReplayTarget::FullFrame,
                    diagnostic_mode: mode,
                    extent_override: None,
                },
            )
            .expect("replay diagnostic mode");
        let bytes = out
            .texture
            .readback_color_bytes(&renderer.gpu)
            .expect("readback diag");
        let non_black = bytes
            .chunks_exact(4)
            .any(|px| px[0] > 0 || px[1] > 0 || px[2] > 0);
        assert!(non_black, "mode {mode:?} must draw visible pixels");
        unsafe { out.texture.destroy(&renderer.gpu) };
    }

    // 4. 实时主视口热切双作用面验证：切至 Overdraw -> read_pixels -> 恢复 Normal。
    renderer.set_live_diagnostic_mode(DiagnosticViewMode::Overdraw);
    assert_eq!(
        renderer.live_diagnostic_mode(),
        DiagnosticViewMode::Overdraw
    );
    renderer.render(&scene).expect("render live overdraw");
    let live_od = renderer.read_pixels().expect("read live overdraw");
    let live_overlap = pixel_bgra(&live_od, w, 55, 55);
    assert!(
        u32::from(live_overlap[0]) + u32::from(live_overlap[1]) + u32::from(live_overlap[2]) > 0
    );
    renderer.set_live_diagnostic_mode(DiagnosticViewMode::Normal);
    assert_eq!(renderer.live_diagnostic_mode(), DiagnosticViewMode::Normal);

    let mut cap = capture;
    unsafe { cap.destroy_textures(&renderer.gpu) };
    renderer.destroy();
}

#[test]
fn frozen_scene_replay_segments_step_and_stale_resource_reconciliation() {
    let Some(gpu) = try_headless_gpu(4 * 1024 * 1024, 1024 * 1024) else {
        eprintln!("skip: no Vulkan GPU/Lavapipe available");
        return;
    };
    let (w, h) = (128u32, 128u32);
    let mut renderer = Renderer::new(gpu, w, h).expect("create renderer");
    renderer
        .write_theme(&build_test_theme())
        .expect("write theme");

    let transforms = [GpuTransform::default()];
    let prims = [
        // prim 0: z=10 纯红
        make_rect(10.0, 10.0, 80.0, 80.0, 10, 10, CLIP_NONE),
        // prim 1: z=50 纯蓝覆盖同一区域
        make_rect(10.0, 10.0, 80.0, 80.0, 50, 12, CLIP_NONE),
    ];
    let scene = SceneUpload {
        primitives: &prims,
        transforms: &transforms,
        clips: &[],
        payloads: &[],
        backdrops: &[],
        generation: 1,
        camera: Camera::ui((w as f32, h as f32), 1.0),
        key_prefix: 0,
        dirty_ranges: &[],
        aux_changed: true,
        canvas_camera: None,
        canvas_primitive_count: 0,
    };

    renderer
        .arm_one_shot_capture(CaptureMode::Inspect)
        .expect("arm one-shot capture");
    renderer.render(&scene).expect("render inspect");
    for _ in 0..3 {
        renderer.render(&scene).expect("pump");
    }
    let mut capture = renderer
        .take_completed_capture()
        .expect("completed capture");
    let mut frozen = capture.capture.frozen_scene.clone().expect("frozen scene");

    // 1. PrimitiveStep { up_to_index: 0 } 仅绘制底层纯红图元。
    let step0 = renderer
        .replay_frozen_scene(
            &frozen,
            ReplayRequest {
                target: ReplayTarget::PrimitiveStep { up_to_index: 0 },
                diagnostic_mode: DiagnosticViewMode::Normal,
                extent_override: None,
            },
        )
        .expect("replay step 0");
    let step0_bytes = step0
        .texture
        .readback_color_bytes(&renderer.gpu)
        .expect("readback step0");
    let px0 = pixel_bgra(&step0_bytes, w, 40, 40);
    assert!(
        px0[2] > 200 && px0[0] < 20,
        "step 0 should be red, got {px0:?}"
    );
    unsafe { step0.texture.destroy(&renderer.gpu) };

    // 2. UiSegment { min_z: 40, max_z: 60 } 仅绘制上层纯蓝图元（via LRU 缓存）。
    let cached = renderer
        .replay_frozen_scene_cached(
            1,
            &frozen,
            ReplayRequest {
                target: ReplayTarget::UiSegment {
                    min_z: 40,
                    max_z: 60,
                },
                diagnostic_mode: DiagnosticViewMode::Normal,
                extent_override: None,
            },
        )
        .expect("replay cached segment");
    assert_eq!(cached.drawn_primitives, 1);
    let seg_key = cached.key;
    let seg_bytes = renderer
        .peek_replay_cache(&seg_key)
        .expect("cached entry present")
        .texture
        .readback_color_bytes(&renderer.gpu)
        .expect("readback seg");
    let px_seg = pixel_bgra(&seg_bytes, w, 40, 40);
    assert!(
        px_seg[0] > 200 && px_seg[2] < 20,
        "segment should be blue, got {px_seg:?}"
    );

    // 3. 弱代次对账：注入已释放的外部资源快照应明确产出 stale_resources 告警。
    frozen.external_resources.push(FrozenExternalResourceRef {
        slot: 55,
        label: "released-external-tex".to_string(),
        generation: 3,
        content_generation: 3,
    });
    let stale = renderer.reconcile_frozen_resources(&frozen);
    assert_eq!(stale.len(), 1);
    assert_eq!(stale[0].resource_label, "released-external-tex");
    assert_eq!(stale[0].current_generation, None);

    renderer.clear_replay_cache();
    unsafe { capture.destroy_textures(&renderer.gpu) };
    renderer.destroy();
}

#[test]
fn pixel_history_unified_three_kinds_and_2x2_scissor_determinism() {
    let Some(gpu) = try_headless_gpu(4 * 1024 * 1024, 1024 * 1024) else {
        eprintln!("skip: no Vulkan GPU/Lavapipe available");
        return;
    };
    let (w, h) = (128u32, 128u32);
    let mut renderer = Renderer::new(gpu, w, h).expect("create renderer");
    renderer
        .write_theme(&build_test_theme())
        .expect("write theme");

    // 注册外部自定义 3D 视口，验证 CustomViewportOpaque 黑盒采样条目。
    let vp_id = ViewportId(77);
    let mut desc = ViewportRenderPassDesc::new(vp_id);
    desc.sample_count = ViewportMsaa::X1;
    desc.depth_mode = ViewportDepthMode::ReverseZ;
    desc.clear_color = [0.2, 0.4, 0.8, 1.0];
    renderer
        .register_viewport_pass(Box::new(SolidColorViewportPass {
            id: vp_id,
            label: "test-3d-vp",
        }))
        .expect("register viewport pass");
    let _slot = renderer
        .sync_viewport_target(vp_id, desc, Some((64, 64)))
        .expect("sync viewport target");

    let transforms = [GpuTransform::default()];
    let prims = [
        // prim 0: z=10 红矩形覆盖 (33, 33)
        make_rect(10.0, 10.0, 60.0, 60.0, 10, 10, CLIP_NONE),
        // prim 1: z=20 绿矩形覆盖 (33, 33)
        make_rect(20.0, 20.0, 50.0, 50.0, 20, 11, CLIP_NONE),
    ];
    let backdrops = [BackdropRequest {
        rect: [10.0, 10.0, 60.0, 60.0],
        radius: 6.0,
        corner_radii: [0.0; 4],
        layer_key_prefix: 0,
        split_z: 30,
        tint_color: [0.1, 0.1, 0.1, 0.5],
        luminosity_opacity: 0.0,
        noise_opacity: 0.0,
        saturation: 1.0,
        corner_n: 2.0,
        fade_opacity: 1.0,
    }];
    let scene = SceneUpload {
        primitives: &prims,
        transforms: &transforms,
        clips: &[],
        payloads: &[],
        backdrops: &backdrops,
        generation: 1,
        camera: Camera::ui((w as f32, h as f32), 1.0),
        key_prefix: 0,
        dirty_ranges: &[],
        aux_changed: true,
        canvas_camera: None,
        canvas_primitive_count: 0,
    };

    renderer
        .arm_one_shot_capture(CaptureMode::Inspect)
        .expect("arm one-shot capture");
    renderer.render(&scene).expect("render inspect");
    for _ in 0..3 {
        renderer.render(&scene).expect("pump");
    }
    let mut capture = renderer
        .take_completed_capture()
        .expect("completed capture");

    let query = PixelHistoryQuery {
        x: 33,
        y: 33,
        node_spans: vec![
            NodePrimitiveSpan {
                node_id: 1001,
                start_primitive: 0,
                end_primitive: 1,
            },
            NodePrimitiveSpan {
                node_id: 1002,
                start_primitive: 1,
                end_primitive: 2,
            },
        ],
        custom_viewports: vec![CustomViewportPlacement {
            event_id: 10,
            viewport_id: vp_id,
            debug_label: "test-3d-vp".to_string(),
            screen_rect: [0.0, 0.0, 64.0, 64.0],
        }],
    };

    let history = renderer
        .query_pixel_history(&capture, &query)
        .expect("query pixel history");

    // 校验偶对齐 2×2 Scissor（33, 33 -> offset 32, 32, extent 2×2）。
    assert_eq!(history.scissor_rect, (32, 32, 2, 2));

    let mut saw_vp = false;
    let mut ui_events = Vec::new();
    let mut bd_events = Vec::new();
    for entry in &history.entries {
        match &entry.kind {
            PixelHistoryKind::CustomViewportOpaque {
                viewport_id,
                debug_label,
                ..
            } => {
                assert_eq!(*viewport_id, vp_id);
                assert_eq!(debug_label, "test-3d-vp");
                saw_vp = true;
            }
            PixelHistoryKind::UiPrimitive {
                primitive_index,
                node_id,
                passed,
                ..
            } => {
                assert!(node_id.is_some());
                assert!(*passed);
                ui_events.push((*primitive_index, entry.event_id));
            }
            PixelHistoryKind::BackdropComposite { split_z, .. } => {
                assert_eq!(*split_z, 30);
                bd_events.push(entry.event_id);
            }
        }
    }
    assert!(saw_vp, "missing CustomViewportOpaque entry");
    assert_eq!(ui_events.len(), 2, "expected 2 UiPrimitive entries");
    assert_eq!(bd_events.len(), 1, "expected 1 BackdropComposite entry");

    // 校验返回的是捕获事件树中的真实 PassEventNode::event_id（非硬编码 1/2）。
    let lower_ui_ev = capture
        .capture
        .events
        .iter()
        .find(|e| {
            matches!(
                e.kind,
                unbound_gpu::capture::PassEventKind::UiPass {
                    min_z: 0,
                    max_z: 30,
                    ..
                }
            )
        })
        .map(|e| e.event_id)
        .expect("lower UiPass event");
    let upper_ui_ev = capture
        .capture
        .events
        .iter()
        .find(|e| {
            matches!(
                e.kind,
                unbound_gpu::capture::PassEventKind::UiPass {
                    min_z: 30,
                    max_z: 0,
                    ..
                }
            )
        })
        .map(|e| e.event_id)
        .expect("upper UiPass event");
    let bd_ev = capture
        .capture
        .events
        .iter()
        .find(|e| {
            matches!(
                e.kind,
                unbound_gpu::capture::PassEventKind::BackdropComposite { split_z: 30 }
            )
        })
        .map(|e| e.event_id)
        .expect("BackdropComposite event");
    assert_ne!(lower_ui_ev, upper_ui_ev);
    assert_ne!(lower_ui_ev, bd_ev);
    assert_eq!(ui_events[0], (0, lower_ui_ev));
    assert_eq!(ui_events[1], (1, lower_ui_ev));
    assert_eq!(bd_events[0], bd_ev);

    // 验证连续查询确定性（二次查询结果逐字段一致）。
    let history2 = renderer
        .query_pixel_history(&capture, &query)
        .expect("query pixel history second time");
    assert_eq!(history.entries, history2.entries);

    unsafe { capture.destroy_textures(&renderer.gpu) };
    renderer.destroy();
}

#[test]
fn pixel_history_distinguishes_early_z_clipped_culled_zero_alpha_and_scissor() {
    let Some(gpu) = try_headless_gpu(4 * 1024 * 1024, 1024 * 1024) else {
        eprintln!("skip: no Vulkan GPU/Lavapipe available");
        return;
    };
    let (w, h) = (128u32, 128u32);
    let mut renderer = Renderer::new(gpu, w, h).expect("create renderer");
    renderer
        .write_theme(&build_test_theme())
        .expect("write theme");

    let clips = [GpuClipNode {
        aabb_clip: [0.0, 0.0, 20.0, 20.0],
        rounded_clip_0: [0.0; 4],
        rounded_clip_1: [0.0; 4],
        radii_0: [0; 4],
        radii_1: [0; 4],
        corner_n: [2.0, 2.0],
        _pad: [0; 2],
    }];
    let transforms = [GpuTransform::default()];
    let mut zero_alpha = make_rect(10.0, 10.0, 80.0, 80.0, 10, 10, CLIP_NONE);
    zero_alpha.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(10, 0.0);
    let subpixel_culled = make_rect(40.0, 40.0, 0.4, 0.4, 12, 10, CLIP_NONE);
    let clipped = make_rect(10.0, 10.0, 80.0, 80.0, 15, 11, 0);
    let early_z_occluded = make_rect(10.0, 10.0, 80.0, 80.0, 20, 12, CLIP_NONE);
    let opaque_core_occluder = make_rect(10.0, 10.0, 80.0, 80.0, 30, 10, CLIP_NONE);

    let prims = [
        zero_alpha,
        subpixel_culled,
        clipped,
        early_z_occluded,
        opaque_core_occluder,
    ];
    let scene = SceneUpload {
        primitives: &prims,
        transforms: &transforms,
        clips: &clips,
        payloads: &[],
        backdrops: &[],
        generation: 1,
        camera: Camera::ui((w as f32, h as f32), 1.0),
        key_prefix: 0,
        dirty_ranges: &[],
        aux_changed: true,
        canvas_camera: None,
        canvas_primitive_count: 0,
    };

    renderer
        .arm_one_shot_capture(CaptureMode::Inspect)
        .expect("arm one-shot capture");
    renderer.render(&scene).expect("render inspect");
    for _ in 0..3 {
        renderer.render(&scene).expect("pump");
    }
    let mut capture = renderer
        .take_completed_capture()
        .expect("completed capture");

    let history = renderer
        .query_pixel_history(
            &capture,
            &PixelHistoryQuery {
                x: 40,
                y: 40,
                node_spans: Vec::new(),
                custom_viewports: Vec::new(),
            },
        )
        .expect("query pixel history");
    assert_eq!(history.entries.len(), 5);
    let reasons: Vec<(u32, bool, Option<unbound_gpu::capture::PixelRejectReason>)> = history
        .entries
        .iter()
        .filter_map(|e| match e.kind {
            PixelHistoryKind::UiPrimitive {
                primitive_index,
                passed,
                reject_reason,
                ..
            } => Some((primitive_index, passed, reject_reason)),
            _ => None,
        })
        .collect();
    assert_eq!(
        reasons,
        vec![
            (
                0,
                false,
                Some(unbound_gpu::capture::PixelRejectReason::ZeroAlpha)
            ),
            (
                1,
                false,
                Some(unbound_gpu::capture::PixelRejectReason::Culled)
            ),
            (
                2,
                false,
                Some(unbound_gpu::capture::PixelRejectReason::Clipped)
            ),
            (
                3,
                false,
                Some(unbound_gpu::capture::PixelRejectReason::EarlyZ)
            ),
            (4, true, None),
        ]
    );

    // 视口外查询命中 Scissor 拒绝。
    let out_of_bounds = renderer
        .query_pixel_history(
            &capture,
            &PixelHistoryQuery {
                x: 200,
                y: 200,
                node_spans: Vec::new(),
                custom_viewports: Vec::new(),
            },
        )
        .expect("query out of bounds");
    for e in &out_of_bounds.entries {
        if let PixelHistoryKind::UiPrimitive {
            passed,
            reject_reason,
            ..
        } = e.kind
        {
            assert!(!passed);
            assert_eq!(
                reject_reason,
                Some(unbound_gpu::capture::PixelRejectReason::Scissor)
            );
        }
    }

    unsafe { capture.destroy_textures(&renderer.gpu) };
    renderer.destroy();
}
