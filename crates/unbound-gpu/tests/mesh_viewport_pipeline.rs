//! Built-in persistent VBO/IBO 3D mesh viewport rendering pipeline integration tests.
//!
//! Verified under `UNBOUND_TEST_GPU=cpu` (Mesa Lavapipe) or native Vulkan 1.3 devices:
//! - Persistent VBO/IBO upload, 4x MSAA + `D32_SFLOAT` Dynamic Rendering, and RGBA8 readback;
//! - `SolidLit` vs `Wireframe` and `Orbit` rotation pixel differences;
//! - Uniform Buffer GGX `roughness`, `metallic`, key light direction/intensity, vertical
//!   gradient background, and wireframe color/opacity visual differences;
//! - Single-slot `MeshSurfaceTextureSlot::{Albedo, MatCap}` Bindless texture sampling;
//! - Adaptive 10x ground grid and `ViewportUpAxis::{YUp, ZUp}` consistency;
//! - Orthographic vs Perspective visual scale consistency without near-plane clipping.

use unbound_gpu::custom_pass::{
    ProjectionMode, ViewPreset, ViewportCamera3D, ViewportDepthMode, ViewportId, ViewportMsaa,
    ViewportRenderPassDesc, ViewportUpAxis,
};
use unbound_gpu::data::PassLayer;
use unbound_gpu::device::{gpu_test_guard, test_device};
use unbound_gpu::frame::{Camera, ManagedExternalTextureDesc, Renderer, SceneUpload};
use unbound_gpu::mesh_viewport::{
    MeshAlphaMode, MeshShadingMode, MeshSubmesh, MeshSurfaceTextureSlot, MeshVertex3D,
    MeshViewportParams,
};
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

/// Builds a 3D cube with per-face normals, colors, and UVs (24 vertices, 36 indices).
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

/// Builds a white UV-mapped sphere for smooth GGX specular and MatCap verification.
fn sphere_mesh(rings: u32, sectors: u32, radius: f32) -> (Vec<MeshVertex3D>, Vec<u32>) {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for r in 0..=rings {
        let v = r as f32 / rings as f32;
        let phi = v * core::f32::consts::PI;
        for s in 0..=sectors {
            let u = s as f32 / sectors as f32;
            let theta = u * core::f32::consts::TAU;
            let nx = phi.sin() * theta.cos();
            let ny = phi.cos();
            let nz = phi.sin() * theta.sin();
            vertices.push(
                MeshVertex3D::new([nx * radius, ny * radius, nz * radius], [nx, ny, nz])
                    .with_color([0.85, 0.85, 0.85, 1.0])
                    .with_uv([u, v]),
            );
        }
    }
    let stride = sectors + 1;
    for r in 0..rings {
        for s in 0..sectors {
            let a = r * stride + s;
            let b = a + 1;
            let c = (r + 1) * stride + s;
            let d = c + 1;
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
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

fn mean_rgb(rgba: &[u8]) -> [f32; 3] {
    let mut sum = [0.0_f64; 3];
    let count = (rgba.len() / 4).max(1) as f64;
    for p in rgba.chunks_exact(4) {
        sum[0] += f64::from(p[0]);
        sum[1] += f64::from(p[1]);
        sum[2] += f64::from(p[2]);
    }
    [
        (sum[0] / count) as f32,
        (sum[1] / count) as f32,
        (sum[2] / count) as f32,
    ]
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
        .upload_viewport_mesh(id, &vertices, Some(&indices), &[])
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

    renderer
        .upload_viewport_mesh(id, &vertices[..12], Some(&indices[..18]), &[])
        .expect("reuse capacity upload");
    renderer.clear_viewport_mesh(id).expect("clear mesh");
    renderer
        .unregister_viewport_pass(id)
        .expect("unregister mesh viewport");
    renderer.destroy();
}

#[test]
fn mesh_viewport_ubo_ggx_lighting_gradient_and_wireframe_opacity_produce_pixel_diffs() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };

    let mut renderer = Renderer::new(gpu, 128, 128).expect("renderer");
    let id = ViewportId::new(11741);

    let mut cam = ViewportCamera3D::default();
    cam.focus_bounds([-1.0, -1.0, -1.0], [1.0, 1.0, 1.0]);

    let mut desc = ViewportRenderPassDesc::new(id);
    desc.sample_count = ViewportMsaa::X1;
    desc.depth_mode = ViewportDepthMode::Standard;
    desc.clear_color = [0.04, 0.05, 0.07, 1.0];
    desc.camera = cam;

    let base_params = MeshViewportParams::default()
        .with_shading_mode(MeshShadingMode::SolidLit)
        .with_grid(false)
        .with_aabb(false)
        .with_roughness(0.25)
        .with_metallic(0.65);

    renderer
        .register_mesh_viewport(id, desc, base_params)
        .expect("register");
    let (verts, indices) = sphere_mesh(16, 24, 1.0);
    renderer
        .upload_viewport_mesh(id, &verts, Some(&indices), &[])
        .expect("upload sphere");
    renderer
        .sync_viewport_target(id, desc, Some((96, 96)))
        .expect("sync");

    // 1. Low roughness vs high roughness.
    renderer.render(&empty_scene(1)).expect("render smooth");
    let rb_smooth = renderer.readback_viewport_rgba8(id).expect("rb smooth");

    renderer
        .update_viewport_mesh_params(id, base_params.with_roughness(0.92))
        .expect("set rough");
    renderer.render(&empty_scene(2)).expect("render rough");
    let rb_rough = renderer.readback_viewport_rgba8(id).expect("rb rough");
    let diff_rough = count_diff_pixels(&rb_smooth.rgba8, &rb_rough.rgba8, 6);
    assert!(
        diff_rough > 50,
        "GGX roughness change must produce visible pixel diff, got {diff_rough}"
    );

    // 2. Dielectric vs metallic.
    renderer
        .update_viewport_mesh_params(id, base_params.with_metallic(0.0))
        .expect("set metallic");
    renderer.render(&empty_scene(3)).expect("render metallic");
    let rb_metal = renderer.readback_viewport_rgba8(id).expect("rb metallic");
    let diff_metal = count_diff_pixels(&rb_smooth.rgba8, &rb_metal.rgba8, 8);
    assert!(
        diff_metal > 100,
        "GGX metallic change must produce visible pixel diff, got {diff_metal}"
    );

    // 3. Key light direction & intensity change.
    renderer
        .update_viewport_mesh_params(
            id,
            base_params.with_key_light([-0.8, -0.5, -0.3], 2.0, [1.0, 0.7, 0.5]),
        )
        .expect("set key light");
    renderer.render(&empty_scene(4)).expect("render light");
    let rb_light = renderer.readback_viewport_rgba8(id).expect("rb light");
    let diff_light = count_diff_pixels(&rb_smooth.rgba8, &rb_light.rgba8, 10);
    assert!(
        diff_light > 200,
        "Key light direction/intensity change must produce visible pixel diff, got {diff_light}"
    );

    // 4. Vertical gradient background: top row should be noticeably bluer/brighter than bottom row.
    renderer
        .update_viewport_mesh_params(
            id,
            base_params.with_background_gradient([0.15, 0.35, 0.85, 1.0], [0.02, 0.03, 0.05, 1.0]),
        )
        .expect("set gradient");
    renderer.render(&empty_scene(5)).expect("render gradient");
    let rb_grad = renderer.readback_viewport_rgba8(id).expect("rb gradient");
    let row_bytes = (rb_grad.width as usize) * 4;
    let top_row = mean_rgb(&rb_grad.rgba8[..row_bytes]);
    let bot_row = mean_rgb(&rb_grad.rgba8[rb_grad.rgba8.len() - row_bytes..]);
    assert!(
        top_row[2] > bot_row[2] + 80.0,
        "Gradient top blue ({}) must exceed bottom blue ({})",
        top_row[2],
        bot_row[2]
    );

    // 5. Wireframe opacity & color.
    let wire_hi = base_params
        .with_shading_mode(MeshShadingMode::Wireframe)
        .with_wireframe_color([0.95, 0.20, 0.20, 1.0])
        .with_wireframe_opacity(1.0);
    renderer
        .update_viewport_mesh_params(id, wire_hi)
        .expect("set wire hi");
    renderer.render(&empty_scene(6)).expect("render wire hi");
    let rb_wire_hi = renderer.readback_viewport_rgba8(id).expect("rb wire hi");

    renderer
        .update_viewport_mesh_params(id, wire_hi.with_wireframe_opacity(0.2))
        .expect("set wire lo");
    renderer.render(&empty_scene(7)).expect("render wire lo");
    let rb_wire_lo = renderer.readback_viewport_rgba8(id).expect("rb wire lo");
    let diff_wire = count_diff_pixels(&rb_wire_hi.rgba8, &rb_wire_lo.rgba8, 10);
    assert!(
        diff_wire > 40,
        "Wireframe opacity change must produce visible pixel diff, got {diff_wire}"
    );

    renderer.unregister_viewport_pass(id).expect("unregister");
    renderer.destroy();
}

#[test]
fn mesh_viewport_single_slot_albedo_and_matcap_textures_sample_bindless_slot() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };

    let mut renderer = Renderer::new(gpu, 128, 128).expect("renderer");
    let id = ViewportId::new(11742);

    // Upload a bright cyan-magenta checkerboard external texture for Albedo, and a bright gold sphere texture for MatCap.
    let mut albedo_rgba = vec![0u8; 16 * 16 * 4];
    for y in 0..16 {
        for x in 0..16 {
            let i = (y * 16 + x) * 4;
            let checker = ((x / 4) + (y / 4)) % 2 == 0;
            if checker {
                albedo_rgba[i..i + 4].copy_from_slice(&[20, 240, 220, 255]);
            } else {
                albedo_rgba[i..i + 4].copy_from_slice(&[240, 30, 180, 255]);
            }
        }
    }
    let albedo_slot = renderer
        .upload_external_texture(ManagedExternalTextureDesc::new(16, 16, false), &albedo_rgba)
        .expect("upload albedo texture");

    let mut matcap_rgba = vec![0u8; 16 * 16 * 4];
    for y in 0..16 {
        for x in 0..16 {
            let i = (y * 16 + x) * 4;
            let r = (180 + x * 4).min(255) as u8;
            let g = (140 + y * 5).min(255) as u8;
            matcap_rgba[i..i + 4].copy_from_slice(&[r, g, 40, 255]);
        }
    }
    let matcap_slot = renderer
        .upload_external_texture(ManagedExternalTextureDesc::new(16, 16, false), &matcap_rgba)
        .expect("upload matcap texture");

    let mut cam = ViewportCamera3D::default();
    cam.focus_bounds([-1.0, -1.0, -1.0], [1.0, 1.0, 1.0]);
    let mut desc = ViewportRenderPassDesc::new(id);
    desc.sample_count = ViewportMsaa::X1;
    desc.clear_color = [0.02, 0.02, 0.03, 1.0];
    desc.camera = cam;

    let base = MeshViewportParams::default()
        .with_shading_mode(MeshShadingMode::SolidLit)
        .with_grid(false)
        .with_surface_texture(MeshSurfaceTextureSlot::None);

    renderer
        .register_mesh_viewport(id, desc, base)
        .expect("register");
    let (verts, indices) = sphere_mesh(16, 24, 1.0);
    renderer
        .upload_viewport_mesh(id, &verts, Some(&indices), &[])
        .expect("upload sphere");
    renderer
        .sync_viewport_target(id, desc, Some((96, 96)))
        .expect("sync");

    renderer.render(&empty_scene(1)).expect("render untextured");
    let rb_none = renderer.readback_viewport_rgba8(id).expect("rb none");

    renderer
        .update_viewport_mesh_params(
            id,
            base.with_surface_texture(MeshSurfaceTextureSlot::Albedo(albedo_slot)),
        )
        .expect("set albedo");
    renderer.render(&empty_scene(2)).expect("render albedo");
    let rb_albedo = renderer.readback_viewport_rgba8(id).expect("rb albedo");
    let diff_albedo = count_diff_pixels(&rb_none.rgba8, &rb_albedo.rgba8, 12);
    assert!(
        diff_albedo > 200,
        "Albedo texture slot must visibly modulate mesh surface, got {diff_albedo}"
    );

    renderer
        .update_viewport_mesh_params(
            id,
            base.with_surface_texture(MeshSurfaceTextureSlot::MatCap(matcap_slot)),
        )
        .expect("set matcap");
    renderer.render(&empty_scene(3)).expect("render matcap");
    let rb_matcap = renderer.readback_viewport_rgba8(id).expect("rb matcap");
    let diff_matcap = count_diff_pixels(&rb_none.rgba8, &rb_matcap.rgba8, 12);
    assert!(
        diff_matcap > 200,
        "MatCap texture slot must visibly shade mesh via view-space normal, got {diff_matcap}"
    );
    let diff_albedo_matcap = count_diff_pixels(&rb_albedo.rgba8, &rb_matcap.rgba8, 12);
    assert!(
        diff_albedo_matcap > 200,
        "Albedo and MatCap modes must produce distinct outputs, got {diff_albedo_matcap}"
    );

    renderer
        .destroy_external_texture(albedo_slot)
        .expect("destroy albedo");
    renderer
        .destroy_external_texture(matcap_slot)
        .expect("destroy matcap");
    renderer.unregister_viewport_pass(id).expect("unregister");
    renderer.destroy();
}

#[test]
fn mesh_viewport_adaptive_grid_up_axis_and_ortho_scale_consistency() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };

    let mut renderer = Renderer::new(gpu, 128, 128).expect("renderer");
    let id = ViewportId::new(11743);

    // 1. Verify adaptive grid renders in both YUp and ZUp when camera looks down at the ground plane.
    let mut cam_yup = ViewportCamera3D::default().with_up_axis(ViewportUpAxis::YUp);
    cam_yup.distance = 5.0;
    cam_yup.orbit_yaw = 0.4;
    cam_yup.orbit_pitch = 0.5;

    let mut desc = ViewportRenderPassDesc::new(id);
    desc.sample_count = ViewportMsaa::X1;
    desc.clear_color = [0.02, 0.02, 0.03, 1.0];
    desc.camera = cam_yup;

    let grid_yup = MeshViewportParams::default()
        .with_grid(true)
        .with_up_axis(ViewportUpAxis::YUp)
        .with_grid_highlight_axes(true);

    renderer
        .register_mesh_viewport(id, desc, grid_yup)
        .expect("register");
    renderer
        .sync_viewport_target(id, desc, Some((96, 96)))
        .expect("sync");
    renderer.render(&empty_scene(1)).expect("render grid yup");
    let rb_grid_yup = renderer.readback_viewport_rgba8(id).expect("rb grid yup");
    let bg = [5, 5, 8];
    let yup_pixels = count_non_bg_pixels(&rb_grid_yup.rgba8, bg, 6);
    assert!(
        yup_pixels > 80,
        "YUp adaptive grid must draw visible lines, got {yup_pixels}"
    );

    // Switch both camera and grid to ZUp: grid should render on Z=0 with green Y axis instead of blue Z axis.
    let mut cam_zup = cam_yup.with_up_axis(ViewportUpAxis::ZUp);
    cam_zup.snap_to_preset(ViewPreset::Top);
    renderer
        .update_viewport_camera(id, cam_zup)
        .expect("set zup cam");
    renderer
        .update_viewport_mesh_params(id, grid_yup.with_up_axis(ViewportUpAxis::ZUp))
        .expect("set zup grid");
    renderer.render(&empty_scene(2)).expect("render grid zup");
    let rb_grid_zup = renderer.readback_viewport_rgba8(id).expect("rb grid zup");
    let zup_pixels = count_non_bg_pixels(&rb_grid_zup.rgba8, bg, 6);
    assert!(
        zup_pixels > 80,
        "ZUp adaptive grid must draw visible lines on Z=0, got {zup_pixels}"
    );

    // 2. Verify Perspective vs Orthographic visual scale consistency for a centered cube.
    let (verts, indices) = cube_mesh();
    renderer
        .upload_viewport_mesh(id, &verts, Some(&indices), &[])
        .expect("upload cube");

    let mut scale_cam = ViewportCamera3D {
        orbit_yaw: 0.0,
        orbit_pitch: 0.0,
        distance: 4.0,
        target: [0.0, 0.0, 0.0],
        ..ViewportCamera3D::default()
    };
    scale_cam.set_projection(ProjectionMode::Perspective);

    let solid_no_grid = MeshViewportParams::default()
        .with_shading_mode(MeshShadingMode::SolidLit)
        .with_grid(false);
    renderer
        .update_viewport_mesh_params(id, solid_no_grid)
        .expect("set solid");
    renderer
        .update_viewport_camera(id, scale_cam)
        .expect("set persp cam");
    renderer.render(&empty_scene(3)).expect("render persp");
    let rb_persp = renderer.readback_viewport_rgba8(id).expect("rb persp");
    let persp_cov = count_non_bg_pixels(&rb_persp.rgba8, bg, 8);

    scale_cam.set_projection(ProjectionMode::Orthographic);
    renderer
        .update_viewport_camera(id, scale_cam)
        .expect("set ortho cam");
    renderer.render(&empty_scene(4)).expect("render ortho");
    let rb_ortho = renderer.readback_viewport_rgba8(id).expect("rb ortho");
    let ortho_cov = count_non_bg_pixels(&rb_ortho.rgba8, bg, 8);

    assert!(persp_cov > 400 && ortho_cov > 400);
    let ratio = ortho_cov as f32 / persp_cov as f32;
    assert!(
        (0.55..=1.45).contains(&ratio),
        "Orthographic coverage ({ortho_cov}) should closely match Perspective ({persp_cov}), ratio={ratio:.2}"
    );

    renderer.unregister_viewport_pass(id).expect("unregister");
    renderer.destroy();
}

#[test]
fn mesh_viewport_submeshes_alpha_modes_and_vbo_ring_hot_update() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };

    let mut renderer = Renderer::new(gpu, 128, 128).expect("renderer");
    let id = ViewportId::new(11749);

    let mut cam = ViewportCamera3D::default();
    cam.focus_bounds([-1.0, -1.0, -1.0], [1.0, 1.0, 1.0]);

    let mut desc = ViewportRenderPassDesc::new(id);
    desc.sample_count = ViewportMsaa::X4;
    desc.depth_mode = ViewportDepthMode::ReverseZ;
    desc.clear_color = [0.04, 0.05, 0.07, 1.0];
    desc.camera = cam;

    let params = MeshViewportParams::default()
        .with_shading_mode(MeshShadingMode::SolidLit)
        .with_grid(false)
        .with_aabb(false);

    let _slot = renderer
        .register_mesh_viewport(id, desc, params)
        .expect("register mesh viewport");

    let (mut vertices, indices) = cube_mesh();
    // 6 faces * 6 indices = 36 indices: split into 3 submeshes (Opaque, Mask, Blend).
    let submeshes = [
        MeshSubmesh::new(0, 12)
            .with_base_color([0.9, 0.25, 0.2, 1.0])
            .with_roughness(0.35)
            .with_metallic(0.1)
            .with_alpha_mode(MeshAlphaMode::Opaque)
            .with_double_sided(false),
        MeshSubmesh::new(12, 12)
            .with_base_color([0.2, 0.85, 0.35, 0.8])
            .with_roughness(0.5)
            .with_alpha_mode(MeshAlphaMode::Mask { cutoff: 0.5 })
            .with_double_sided(true),
        MeshSubmesh::new(24, 12)
            .with_base_color([0.25, 0.45, 0.95, 0.45])
            .with_roughness(0.2)
            .with_alpha_mode(MeshAlphaMode::Blend)
            .with_double_sided(true),
    ];

    renderer
        .upload_viewport_mesh(id, &vertices, Some(&indices), &submeshes)
        .expect("upload multi-submesh cube");
    let static_vram = renderer.viewport_mesh_vram_bytes();
    assert!(static_vram > 0);

    renderer
        .sync_viewport_target(id, desc, Some((96, 96)))
        .expect("sync viewport target");
    renderer
        .render(&empty_scene(1))
        .expect("render initial multi-submesh");
    let rb_initial = renderer
        .readback_viewport_rgba8(id)
        .expect("readback initial multi-submesh");
    let bg_approx = [10, 13, 18];
    assert!(
        count_non_bg_pixels(&rb_initial.rgba8, bg_approx, 8) > 300,
        "multi-submesh cube must cover substantial pixels"
    );

    // Warm up the VBO ring across several frames using update_viewport_mesh_vertices.
    let mut warmed_vram = 0u64;
    for step in 0..6u32 {
        let offset = 0.08 * (step as f32 + 1.0);
        for v in &mut vertices {
            v.position[1] += offset * 0.15;
        }
        renderer
            .update_viewport_mesh_vertices(id, &vertices, step % 2 == 0)
            .expect("hot update vertices");
        renderer
            .render(&empty_scene(2 + u64::from(step)))
            .expect("render animated frame");
        let cur_vram = renderer.viewport_mesh_vram_bytes();
        if step == 2 {
            warmed_vram = cur_vram;
        } else if step > 2 {
            assert_eq!(
                cur_vram, warmed_vram,
                "vbo_ring must reuse buffers in place without growing VRAM after warmup"
            );
        }
    }

    let rb_animated = renderer
        .readback_viewport_rgba8(id)
        .expect("readback animated frame");
    let diff = count_diff_pixels(&rb_initial.rgba8, &rb_animated.rgba8, 8);
    assert!(
        diff > 40,
        "animated vertex hot update must produce visible pixel difference, got {diff}"
    );

    renderer
        .unregister_viewport_pass(id)
        .expect("unregister viewport");
    renderer.destroy();
}

/// Builds a flat front-facing quad on `z = 0` (`+Z` normal) spanning `[-1.5, 1.5]` in X/Y.
fn front_quad_mesh(color: [f32; 4]) -> (Vec<MeshVertex3D>, Vec<u32>) {
    let normal = [0.0, 0.0, 1.0];
    let corners = [
        ([-1.5, -1.5, 0.0], [0.0, 0.0]),
        ([1.5, -1.5, 0.0], [1.0, 0.0]),
        ([1.5, 1.5, 0.0], [1.0, 1.0]),
        ([-1.5, 1.5, 0.0], [0.0, 1.0]),
    ];
    let vertices = corners
        .into_iter()
        .map(|(pos, uv)| MeshVertex3D::new(pos, normal).with_color(color).with_uv(uv))
        .collect();
    (vertices, vec![0, 1, 2, 0, 2, 3])
}

fn center_pixel_rgba(rgba: &[u8], width: u32, height: u32) -> [u8; 4] {
    let cx = (width / 2) as usize;
    let cy = (height / 2) as usize;
    let idx = (cy * width as usize + cx) * 4;
    [rgba[idx], rgba[idx + 1], rgba[idx + 2], rgba[idx + 3]]
}

#[test]
fn mesh_viewport_linear_lighting_aces_tonemap_and_srgb_readback() {
    let _guard = gpu_test_guard();
    let Some(gpu) = test_device() else {
        return;
    };

    let mut renderer = Renderer::new(gpu, 128, 128).expect("renderer");
    let id = ViewportId::new(12680);

    let cam = ViewportCamera3D {
        orbit_yaw: 0.0,
        orbit_pitch: 0.0,
        distance: 3.0,
        target: [0.0, 0.0, 0.0],
        ..ViewportCamera3D::default()
    };

    let mut desc = ViewportRenderPassDesc::new(id);
    desc.sample_count = ViewportMsaa::X1;
    desc.depth_mode = ViewportDepthMode::Standard;
    desc.clear_color = [0.0, 0.0, 0.0, 1.0];
    desc.camera = cam;

    let mid_gray_params = MeshViewportParams::default()
        .with_shading_mode(MeshShadingMode::SolidLit)
        .with_grid(false)
        .with_aabb(false)
        .with_roughness(0.9)
        .with_metallic(0.0)
        .with_key_light([0.0, 0.0, 1.0], 1.0, [1.0, 1.0, 1.0]);

    renderer
        .register_mesh_viewport(id, desc, mid_gray_params)
        .expect("register mesh viewport");
    renderer
        .sync_viewport_target(id, desc, Some((64, 64)))
        .expect("sync viewport target");

    // 1. Mid-gray sRGB vertex albedo: linear lighting + ACES + linear_to_srgb lands in [130, 165]
    //    (without linear_to_srgb it collapsed to ~110, causing double-gamma darkening in uber.frag).
    let mid_gray = 128.0 / 255.0;
    let (mid_verts, mid_indices) = front_quad_mesh([mid_gray, mid_gray, mid_gray, 1.0]);
    renderer
        .upload_viewport_mesh(id, &mid_verts, Some(&mid_indices), &[])
        .expect("upload mid-gray quad");
    renderer.render(&empty_scene(1)).expect("render mid-gray");
    let rb_mid = renderer
        .readback_viewport_rgba8(id)
        .expect("readback mid-gray");
    let px_mid = center_pixel_rgba(&rb_mid.rgba8, rb_mid.width, rb_mid.height);
    for ch in 0..3 {
        assert!(
            (130..=165).contains(&px_mid[ch]),
            "mid-gray sRGB readback channel {ch} expected in [130, 165], got {:?} (px={:?})",
            px_mid[ch],
            px_mid
        );
    }

    // 2. Textured mid-gray Albedo (128/255) on white vertices must match untextured mid-gray
    //    within +/-3 LSB, confirming texture-sampled Albedo also executes srgb_to_linear.
    let mut gray_tex = vec![0u8; 8 * 8 * 4];
    for p in gray_tex.chunks_exact_mut(4) {
        p.copy_from_slice(&[128, 128, 128, 255]);
    }
    let tex_slot = renderer
        .upload_external_texture(ManagedExternalTextureDesc::new(8, 8, false), &gray_tex)
        .expect("upload mid-gray albedo texture");
    let (white_verts, white_indices) = front_quad_mesh([1.0, 1.0, 1.0, 1.0]);
    renderer
        .upload_viewport_mesh(id, &white_verts, Some(&white_indices), &[])
        .expect("upload white quad");
    renderer
        .update_viewport_mesh_params(
            id,
            mid_gray_params.with_surface_texture(MeshSurfaceTextureSlot::Albedo(tex_slot)),
        )
        .expect("bind mid-gray albedo texture");
    renderer
        .render(&empty_scene(2))
        .expect("render textured mid-gray");
    let rb_tex = renderer
        .readback_viewport_rgba8(id)
        .expect("readback textured mid-gray");
    let px_tex = center_pixel_rgba(&rb_tex.rgba8, rb_tex.width, rb_tex.height);
    for ch in 0..3 {
        assert!(
            px_tex[ch].abs_diff(px_mid[ch]) <= 3,
            "textured mid-gray channel {ch} ({}) must match vertex mid-gray ({}) within 3 LSB",
            px_tex[ch],
            px_mid[ch]
        );
    }

    // 3. Highlight scene (linear radiance > 1.0): ACES Filmic smoothly compresses highlights
    //    without hard-clipping to 255 while preserving monotonic headroom across intensities.
    let (bright_verts, bright_indices) = front_quad_mesh([0.85, 0.85, 0.85, 1.0]);
    renderer
        .upload_viewport_mesh(id, &bright_verts, Some(&bright_indices), &[])
        .expect("upload bright quad");
    let hi_params = mid_gray_params
        .with_surface_texture(MeshSurfaceTextureSlot::None)
        .with_roughness(0.5)
        .with_key_light([0.0, 0.0, 1.0], 2.5, [1.0, 1.0, 1.0]);
    renderer
        .update_viewport_mesh_params(id, hi_params)
        .expect("set highlight params");
    renderer.render(&empty_scene(3)).expect("render highlight");
    let rb_hi = renderer
        .readback_viewport_rgba8(id)
        .expect("readback highlight");
    let px_hi = center_pixel_rgba(&rb_hi.rgba8, rb_hi.width, rb_hi.height);
    for ch in 0..3 {
        assert!(
            (220..=248).contains(&px_hi[ch]),
            "ACES highlight channel {ch} expected in [220, 248], got {} (px={:?})",
            px_hi[ch],
            px_hi
        );
    }

    renderer
        .update_viewport_mesh_params(
            id,
            hi_params.with_key_light([0.0, 0.0, 1.0], 5.0, [1.0, 1.0, 1.0]),
        )
        .expect("set stronger highlight params");
    renderer
        .render(&empty_scene(4))
        .expect("render stronger highlight");
    let rb_hi2 = renderer
        .readback_viewport_rgba8(id)
        .expect("readback stronger highlight");
    let px_hi2 = center_pixel_rgba(&rb_hi2.rgba8, rb_hi2.width, rb_hi2.height);
    for ch in 0..3 {
        assert!(
            px_hi2[ch] > px_hi[ch] && px_hi2[ch] <= 254,
            "ACES highlight roll-off must stay monotonic without hard clip: I=2.5 -> {}, I=5.0 -> {}",
            px_hi[ch],
            px_hi2[ch]
        );
    }

    renderer
        .destroy_external_texture(tex_slot)
        .expect("destroy mid-gray texture");
    renderer
        .unregister_viewport_pass(id)
        .expect("unregister mesh viewport");
    renderer.destroy();
}
