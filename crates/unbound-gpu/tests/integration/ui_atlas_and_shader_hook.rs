//! 游戏 UI 图集子区域绑定、9-slice 批发射与自定义 UI Shader 钩子离屏集成测试。
//!
//! 在 `UNBOUND_TEST_GPU=cpu`（Mesa Lavapipe）或原生 Vulkan 1.3 设备下验证：
//! - `UiAtlasBinder::flush_to_atlas_set` 与 `AtlasSet` 协同完成按需分页上传、
//!   `512 -> 1024` 扩容后 UV 重映射一致性以及同句柄热更新；
//! - `UiAtlasBinder::with_layer_range` 在共享 `AtlasSet::rgba` 场景下与已有图层物理隔离，
//!   并在发生未隔离层碰撞时拒绝覆写；
//! - `NineSlice::emit_gpu_primitives` 消费 `UiSpriteRegion` 产出合法 64B `Image` 图元；
//! - `CustomUiShaderPass` 通过 `Renderer::register_viewport_pass` 完成 SPIR-V 管线挂载、
//!   Push Constants / 多帧环形 UBO / 固定 `set = 1` Bindless 绑定、离屏绘制回读与确定性资源销毁。

use bytemuck::{Pod, Zeroable};
use unbound_gpu::atlas::{AtlasKind, AtlasSet, AtlasUpload};
use unbound_gpu::custom_pass::{ViewportId, ViewportRenderPassDesc};
use unbound_gpu::data::{PassLayer, PrimType};
use unbound_gpu::device::{GpuError, gpu_test_guard, test_device};
use unbound_gpu::frame::{Camera, Renderer, SceneUpload};
use unbound_gpu::nine_slice::{NineSlice, NineSliceEmitParams, NineSliceInsets};
use unbound_gpu::shader;
use unbound_gpu::ui_atlas::UiAtlasBinder;
use unbound_gpu::ui_shader::{
    CustomUiShaderPass, UiShaderBlendMode, UiShaderDesc, UiShaderParamBlock, UiShaderSpirv,
};
use unbound_math::Rect;

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, Pod, Zeroable)]
struct TestLiveMotionPush {
    resolution: [f32; 2],
    phase: f32,
    opacity: f32,
    scrim: f32,
    preset_id: u32,
    density: f32,
    reserved: u32,
    accent_rgb: [f32; 3],
    flags: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, Pod, Zeroable)]
struct TestDummyUniform {
    values: [f32; 4],
}

fn empty_scene(generation: u64) -> SceneUpload<'static> {
    SceneUpload {
        primitives: &[],
        transforms: &[],
        clips: &[],
        payloads: &[],
        generation,
        camera: Camera::ui((64.0, 64.0), 1.0),
        key_prefix: (PassLayer::Ui as u64) << 56,
        dirty_ranges: &[],
        aux_changed: false,
        backdrops: &[],
        canvas_camera: None,
        canvas_primitive_count: 0,
    }
}

#[test]
fn ui_atlas_binder_flushes_to_atlas_set_and_remaps_uv_across_page_growth() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };

    let atlas = AtlasSet::new(&gpu, 4).expect("atlas set");
    let mut binder = UiAtlasBinder::with_config(4, 1);

    // 1. 首次在 512×512 页注册 HUD 边框纹理并冲刷至 GPU `AtlasSet`。
    let border_px = vec![0xCCu8; 64 * 64 * 4];
    let border_handle = binder
        .register_rgba8(64, 64, &border_px)
        .expect("register border sprite");
    let flushed_first = binder
        .flush_to_atlas_set(&gpu, &atlas)
        .expect("flush initial sprite");
    assert_eq!(flushed_first, 1);
    assert_eq!(atlas.page_size(AtlasKind::Rgba8, 0), Some(512));

    let r_512 = binder.resolve(border_handle).expect("resolve at 512");
    let expected_512 = atlas.page_uv_rect(AtlasKind::Rgba8, 0, r_512.x, r_512.y, 64, 64);
    for i in 0..4 {
        assert!((r_512.uv[i] - expected_512[i]).abs() <= 1e-6);
    }

    // 2. 注册 512×512 大图触发第 0 页 512 -> 1024 扩容，冲刷后校验 CPU 与 GPU 页尺寸及 UV 完全一致。
    let big_px = vec![0x88u8; 512 * 512 * 4];
    let _big_handle = binder
        .register_rgba8(512, 512, &big_px)
        .expect("register large sprite");
    let flushed_second = binder
        .flush_to_atlas_set(&gpu, &atlas)
        .expect("flush grown page");
    assert_eq!(flushed_second, 1);
    assert_eq!(atlas.page_size(AtlasKind::Rgba8, 0), Some(1024));

    let r_1024 = binder.resolve(border_handle).expect("resolve at 1024");
    assert_eq!(r_1024.page_size, 1024);
    let expected_1024 = atlas.page_uv_rect(AtlasKind::Rgba8, 0, r_1024.x, r_1024.y, 64, 64);
    for i in 0..4 {
        assert!((r_1024.uv[i] - expected_1024[i]).abs() <= 1e-6);
    }

    // 3. 将重映射后的图集子区域 UV 直接交给 9-slice 发射器生成 GPU 图元。
    let ns = NineSlice::new([64.0, 64.0], NineSliceInsets::uniform(8.0)).with_source_uv(r_1024.uv);
    let (prims, payloads) = ns.emit_gpu_primitives(
        Rect::new(0.0, 0.0, 160.0, 96.0),
        NineSliceEmitParams::new(r_1024.layer, 0),
    );
    assert_eq!(prims.len(), 9);
    assert_eq!(payloads.len(), 9);
    assert!(prims.iter().all(|p| p.prim_type() == PrimType::Image));
    assert!(prims.iter().all(|p| p.border_token_or_tex == r_1024.layer));

    // 4. 原地热更新同尺寸精灵并再次冲刷至 GPU。
    let updated_px = vec![0x44u8; 64 * 64 * 4];
    let r_hot = binder
        .update_rgba8(border_handle, 64, 64, &updated_px)
        .expect("hot update");
    assert_eq!(r_hot.revision, r_1024.revision + 1);
    assert_eq!(
        binder
            .flush_to_atlas_set(&gpu, &atlas)
            .expect("flush hot update"),
        1
    );
}

#[test]
fn ui_atlas_binder_isolates_layer_range_and_detects_foreign_layer_collision() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };

    let atlas = AtlasSet::new(&gpu, 4).expect("atlas set");

    // 模拟 `unbound-text` / `unbound-app` 已预先占用 `AtlasKind::Rgba8` 第 0 层。
    atlas
        .upload_batch(
            &gpu,
            &[AtlasUpload {
                kind: AtlasKind::Rgba8,
                layer: 0,
                x: 0,
                y: 0,
                width: 8,
                height: 8,
                data: vec![0xAAu8; 8 * 8 * 4],
            }],
        )
        .expect("foreign owner occupies layer 0");
    assert_eq!(atlas.page_size(AtlasKind::Rgba8, 0), Some(512));

    // 1. 未隔离的默认绑定器首次向已被外部占用的 layer 0 冲刷时，必须显式报错且保留队列。
    let mut colliding = UiAtlasBinder::with_config(2, 1);
    let _ = colliding
        .register_rgba8(16, 16, &vec![0x11u8; 16 * 16 * 4])
        .expect("register sprite on layer 0");
    let err = colliding
        .flush_to_atlas_set(&gpu, &atlas)
        .expect_err("must reject colliding foreign layer 0");
    assert!(matches!(err, GpuError::InvalidArgument(_)));
    assert_eq!(colliding.pending_uploads().len(), 1);

    // 2. 配置独立图层区间 `2..4` 的绑定器可与 layer 0 安全共存。
    let mut isolated = UiAtlasBinder::with_layer_range(2, 2, 1).expect("isolated range 2..4");
    let handle = isolated
        .register_rgba8(32, 32, &vec![0x55u8; 32 * 32 * 4])
        .expect("register sprite on layer 2");
    let reg = isolated.resolve(handle).expect("resolve");
    assert_eq!(reg.layer, 2);
    assert_eq!(
        isolated
            .flush_to_atlas_set(&gpu, &atlas)
            .expect("flush isolated layer 2"),
        1
    );
    assert_eq!(atlas.page_size(AtlasKind::Rgba8, 2), Some(512));
}

#[test]
fn custom_ui_shader_pass_attaches_renders_offscreen_and_detaches_cleanly() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };

    let mut renderer = Renderer::new(gpu, 64, 64).expect("renderer");
    let id = ViewportId::new(2886);
    let frag = UiShaderSpirv::from_bytes(shader::live_motion_frag().spirv).expect("valid SPIR-V");
    let shader_desc = UiShaderDesc::new("hud_custom_effect", frag)
        .with_blend_mode(UiShaderBlendMode::PremultipliedAlpha)
        .with_push_constants(core::mem::size_of::<TestLiveMotionPush>() as u32)
        .with_uniform_buffer(core::mem::size_of::<TestDummyUniform>() as u32)
        .with_host_bindless_atlas(true);
    let push = TestLiveMotionPush {
        resolution: [32.0, 32.0],
        phase: 0.5,
        opacity: 1.0,
        scrim: 0.25,
        preset_id: 0,
        density: 1.0,
        reserved: 0,
        accent_rgb: [0.2, 0.6, 1.0],
        flags: 1,
    };
    let mut params = UiShaderParamBlock::from_push_constants_pod(&push);
    params.set_uniform_pod(&TestDummyUniform {
        values: [1.0, 0.5, 0.25, 1.0],
    });
    let pass = CustomUiShaderPass::new(id, shader_desc, params);

    let slot = renderer
        .register_viewport_pass(Box::new(pass))
        .expect("register custom UI shader pass");

    let mut vp_desc = ViewportRenderPassDesc::new(id);
    vp_desc.clear_color = [0.0, 0.0, 0.0, 1.0];
    renderer
        .sync_viewport_target(id, vp_desc, Some((32, 32)))
        .expect("sync target");

    // 连续渲染多帧以覆盖多在飞帧 UBO 环形槽位轮转。
    for gen_id in 1..=4 {
        renderer
            .render(&empty_scene(gen_id))
            .expect("render offscreen frame");
    }
    assert_eq!(renderer.viewport_bindless_slot(id), Some(slot));

    let rb = renderer.readback_viewport_rgba8(id).expect("readback");
    assert_eq!((rb.width, rb.height), (32, 32));
    assert_eq!(rb.rgba8.len(), 32 * 32 * 4);

    renderer.destroy();
}
