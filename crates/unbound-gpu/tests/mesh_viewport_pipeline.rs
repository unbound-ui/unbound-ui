//! 内置持久化 VBO/IBO 三维网格渲染管线像素差分集成测试。
//!
//! 在 `UNBOUND_TEST_GPU=cpu`（Mesa Lavapipe）或本机 Vulkan 1.3 设备下验证：
//! - 真实网格 VBO/IBO 上传、4x MSAA + `D32_SFLOAT` Dynamic Rendering 与 `readback_viewport_rgba8`；
//! - `SolidLit` 与 `Wireframe` 着色模式之间的显著像素差分；
//! - `Orbit` 旋转相机后的像素差分；
//! - `Faceted`、`Normals`、`SolidWithWireframe`、`PointCloud`、地面参考网格、AABB 线框与正交投影。

use unbound_gpu::custom_pass::{
    ProjectionMode, ViewportCamera3D, ViewportDepthMode, ViewportId, ViewportMsaa,
    ViewportRenderPassDesc,
};
use unbound_gpu::data::PassLayer;
use unbound_gpu::device::{gpu_test_guard, test_device};
use unbound_gpu::frame::{Camera, Renderer, SceneUpload};
use unbound_gpu::mesh_viewport::{MeshShadingMode, MeshVertex3D, MeshViewportParams};
use unbound_math::Vec2;

fn empty_scene(generation: u64) -> SceneUpload<'static> {
    SceneUpload {
        primitives: &[],
        transforms: &[],
        clips: &[],
        payloads: &[],
        generation,
        camera: Camera::ui((128.0, 128.0), 1.0),
        key_prefix: (PassLayer::Ui as u64) << 56,
        dirty_ranges: &[],
        aux_changed: false,
        backdrops: &[],
        canvas_camera: None,
        canvas_primitive_count: 0,
    }
}

/// 构造带法线与顶点色的 3D 立方体（24 顶点、36 索引）。
fn cube_mesh() -> (Vec<MeshVertex3D>, Vec<u32>) {
    type CubeFaceDesc = ([f32; 3], [[f32; 3]; 4], [f32; 4]);
    let faces: [CubeFaceDesc; 6] = [
        // +Z
        (
            [0.0, 0.0, 1.0],
            [
                [-0.8, -0.8, 0.8],
                [0.8, -0.8, 0.8],
                [0.8, 0.8, 0.8],
                [-0.8, 0.8, 0.8],
            ],
            [0.90, 0.35, 0.30, 1.0],
        ),
        // -Z
        (
            [0.0, 0.0, -1.0],
            [
                [0.8, -0.8, -0.8],
                [-0.8, -0.8, -0.8],
                [-0.8, 0.8, -0.8],
                [0.8, 0.8, -0.8],
            ],
            [0.30, 0.75, 0.90, 1.0],
        ),
        // +X
        (
            [1.0, 0.0, 0.0],
            [
                [0.8, -0.8, 0.8],
                [0.8, -0.8, -0.8],
                [0.8, 0.8, -0.8],
                [0.8, 0.8, 0.8],
            ],
            [0.35, 0.85, 0.45, 1.0],
        ),
        // -X
        (
            [-1.0, 0.0, 0.0],
            [
                [-0.8, -0.8, -0.8],
                [-0.8, -0.8, 0.8],
                [-0.8, 0.8, 0.8],
                [-0.8, 0.8, -0.8],
            ],
            [0.90, 0.75, 0.25, 1.0],
        ),
        // +Y
        (
            [0.0, 1.0, 0.0],
            [
                [-0.8, 0.8, 0.8],
                [0.8, 0.8, 0.8],
                [0.8, 0.8, -0.8],
                [-0.8, 0.8, -0.8],
            ],
            [0.75, 0.55, 0.95, 1.0],
        ),
        // -Y
        (
            [0.0, -1.0, 0.0],
            [
                [-0.8, -0.8, -0.8],
                [0.8, -0.8, -0.8],
                [0.8, -0.8, 0.8],
                [-0.8, -0.8, 0.8],
            ],
            [0.50, 0.55, 0.60, 1.0],
        ),
    ];

    let mut vertices = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);
    for (face_idx, (normal, corners, color)) in faces.into_iter().enumerate() {
        let base = (face_idx * 4) as u32;
        let uvs = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        for (corner, uv) in corners.into_iter().zip(uvs) {
            vertices.push(
                MeshVertex3D::new(corner, normal)
                    .with_color(color)
                    .with_uv(uv),
            );
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    (vertices, indices)
}

fn count_diff_pixels(a: &[u8], b: &[u8], threshold: u8) -> usize {
    a.chunks_exact(4)
        .zip(b.chunks_exact(4))
        .filter(|(pa, pb)| {
            pa[0].abs_diff(pb[0]) > threshold
                || pa[1].abs_diff(pb[1]) > threshold
                || pa[2].abs_diff(pb[2]) > threshold
        })
        .count()
}

fn count_non_bg_pixels(rgba: &[u8], bg: [u8; 3], threshold: u8) -> usize {
    rgba.chunks_exact(4)
        .filter(|p| {
            p[0].abs_diff(bg[0]) > threshold
                || p[1].abs_diff(bg[1]) > threshold
                || p[2].abs_diff(bg[2]) > threshold
        })
        .count()
}

#[test]
fn mesh_viewport_solid_vs_wireframe_and_orbit_pixel_diff() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };

    let mut renderer = Renderer::new(gpu, 128, 128).expect("renderer");
    let id = ViewportId::new(993);

    let mut cam = ViewportCamera3D::default();
    cam.focus_bounds([-0.8, -0.8, -0.8], [0.8, 0.8, 0.8]);

    let mut desc = ViewportRenderPassDesc::new(id);
    desc.sample_count = ViewportMsaa::X4;
    desc.depth_mode = ViewportDepthMode::Standard;
    desc.clear_color = [0.05, 0.06, 0.08, 1.0];
    desc.camera = cam;

    let params_solid = MeshViewportParams::default()
        .with_shading_mode(MeshShadingMode::SolidLit)
        .with_grid(false)
        .with_aabb(false);

    let slot = renderer
        .register_mesh_viewport(id, desc, params_solid)
        .expect("register mesh viewport");
    assert!(slot >= 48);

    let (vertices, indices) = cube_mesh();
    renderer
        .upload_viewport_mesh(id, &vertices, Some(&indices))
        .expect("upload cube mesh");
    assert!(renderer.viewport_mesh_vram_bytes() > 0);

    renderer
        .sync_viewport_target(id, desc, Some((96, 96)))
        .expect("sync viewport target");
    renderer.render(&empty_scene(1)).expect("render solid");

    let rb_solid = renderer
        .readback_viewport_rgba8(id)
        .expect("readback solid");
    assert_eq!((rb_solid.width, rb_solid.height), (96, 96));
    let bg_approx = [13, 15, 20];
    let solid_fg = count_non_bg_pixels(&rb_solid.rgba8, bg_approx, 8);
    assert!(
        solid_fg > 400,
        "SolidLit cube must cover substantial viewport pixels, got {solid_fg}"
    );

    // 切换为纯线框模式并校验与 SolidLit 存在显著像素差异。
    let params_wire = params_solid.with_shading_mode(MeshShadingMode::Wireframe);
    renderer
        .update_viewport_mesh_params(id, params_wire)
        .expect("switch to wireframe");
    renderer.render(&empty_scene(2)).expect("render wireframe");

    let rb_wire = renderer
        .readback_viewport_rgba8(id)
        .expect("readback wireframe");
    let wire_fg = count_non_bg_pixels(&rb_wire.rgba8, bg_approx, 8);
    assert!(
        wire_fg > 40,
        "Wireframe must draw visible edges, got {wire_fg}"
    );
    assert!(
        wire_fg < solid_fg,
        "Wireframe ({wire_fg}) should cover fewer pixels than SolidLit ({solid_fg})"
    );
    let diff_solid_wire = count_diff_pixels(&rb_solid.rgba8, &rb_wire.rgba8, 10);
    assert!(
        diff_solid_wire > 200,
        "SolidLit vs Wireframe pixel diff too small: {diff_solid_wire}"
    );

    // 恢复 SolidLit 并执行 Orbit 旋转，校验旋转前后像素差异。
    renderer
        .update_viewport_mesh_params(id, params_solid)
        .expect("restore solid");
    cam.orbit(Vec2::new(85.0, 30.0), 0.01);
    renderer
        .update_viewport_camera(id, cam)
        .expect("update orbit camera");
    renderer.render(&empty_scene(3)).expect("render orbited");

    let rb_orbit = renderer
        .readback_viewport_rgba8(id)
        .expect("readback orbited");
    let diff_orbit = count_diff_pixels(&rb_solid.rgba8, &rb_orbit.rgba8, 10);
    assert!(
        diff_orbit > 100,
        "Orbit rotation must produce visible pixel difference, got {diff_orbit}"
    );

    // 验证其余着色模式、地面网格、AABB 线框与正交投影均可无错录制与回读。
    for (idx, mode) in [
        MeshShadingMode::Faceted,
        MeshShadingMode::Normals,
        MeshShadingMode::SolidWithWireframe,
        MeshShadingMode::PointCloud,
    ]
    .into_iter()
    .enumerate()
    {
        cam.set_projection(if idx % 2 == 0 {
            ProjectionMode::Perspective
        } else {
            ProjectionMode::Orthographic
        });
        renderer
            .update_viewport_camera(id, cam)
            .expect("update camera mode");
        renderer
            .update_viewport_mesh_params(
                id,
                params_solid
                    .with_shading_mode(mode)
                    .with_grid(true)
                    .with_aabb(true),
            )
            .expect("update mode params");
        renderer
            .render(&empty_scene(10 + idx as u64))
            .expect("render extra mode");
        let rb = renderer
            .readback_viewport_rgba8(id)
            .expect("readback extra mode");
        assert!(count_non_bg_pixels(&rb.rgba8, bg_approx, 8) > 20);
    }

    // 复传更小网格应复用容量，清空与注销后清理资源。
    renderer
        .upload_viewport_mesh(id, &vertices[..12], Some(&indices[..18]))
        .expect("reuse capacity upload");
    renderer.clear_viewport_mesh(id).expect("clear mesh");
    renderer
        .unregister_viewport_pass(id)
        .expect("unregister mesh viewport");
    renderer.destroy();
}
