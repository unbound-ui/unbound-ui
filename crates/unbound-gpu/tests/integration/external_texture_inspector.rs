//! HDR (`Rgba16Float`) / `R32Float` 外部纹理上传、多级 Mipmap 链、
//! `GpuPayload` 24B 检视器着色参数及 Win32 外部导入错误契约测试。

use unbound_gpu::data::{
    BlendMode, CLIP_NONE, ExternalTextureFilter, GpuPayload, GpuPrimitiveInstance, GpuTransform,
    IMAGE_FLAG_INSPECTOR_PARAMS, IMAGE_FLAG_LINEAR_INPUT, PassLayer, PrimFlags, PrimType,
    SubElement,
};
use unbound_gpu::device::{gpu_test_guard, test_device};
use unbound_gpu::frame::{
    Camera, ExternalTextureFormat, ManagedExternalTextureDesc, Renderer, SceneUpload,
};
use unbound_gpu::inspector::{ChannelMask, TextureInspectorParams};
use unbound_gpu::pipeline::TextureAddressMode;
use unbound_math::Color;
use unbound_theme::Token;

const VIEWPORT_W: u32 = 320;
const VIEWPORT_H: u32 = 240;

fn create_test_renderer() -> Option<Renderer> {
    let gpu = test_device()?;
    let mut renderer =
        Renderer::new(gpu, VIEWPORT_W, VIEWPORT_H).expect("offscreen renderer creation failed");
    let mut lut = vec![[0u16; 4]; 512];
    lut[usize::from(Token::SURFACE.raw())] = Color::from_srgb8(12, 12, 16, 255).to_rgba16f();
    renderer
        .write_theme(&lut)
        .expect("failed to upload test theme LUT");
    Some(renderer)
}

fn image_quad(x: f32, y: f32, w: f32, h: f32, slot: u32, payload_idx: u32) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        chunk_id: [0, 0],
        local_pos: [x, y],
        size: [w, h],
        corner_radii: [0, 0, 0, 0],
        border_width: 0,
        shadow_blur: 0,
        transform_idx: 0,
        clip_idx: CLIP_NONE,
        fill_token_or_uv: u32::from(Token::NONE.raw()),
        border_token_or_tex: slot,
        prim_type_and_flags: GpuPrimitiveInstance::pack_type(
            PrimType::Image,
            BlendMode::Normal,
            PrimFlags::with_sub(SubElement::Content, PrimFlags::EMPTY).bits(),
        ),
        z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(1, 1.0),
        extra_payload_idx: payload_idx,
    }
}

fn render_and_sample_center(
    renderer: &mut Renderer,
    slot: u32,
    payload: GpuPayload,
    generation: u64,
) -> [u8; 4] {
    let prim = image_quad(40.0, 40.0, 240.0, 160.0, slot, 0);
    let scene = SceneUpload {
        primitives: &[prim],
        transforms: &[GpuTransform::IDENTITY],
        clips: &[],
        payloads: &[payload],
        generation,
        camera: Camera::ui((VIEWPORT_W as f32, VIEWPORT_H as f32), 1.0),
        key_prefix: (PassLayer::Ui as u64) << 56,
        dirty_ranges: &[],
        aux_changed: false,
        backdrops: &[],
        canvas_camera: None,
        canvas_primitive_count: 0,
    };
    renderer.render(&scene).expect("render failed");
    let pixels = renderer.read_pixels().expect("pixel readback failed");
    let idx = ((120 * VIEWPORT_W + 160) * 4) as usize;
    // 回读缓冲区为 BGRA8，转换为 RGBA8 便于断言。
    [
        pixels[idx + 2],
        pixels[idx + 1],
        pixels[idx],
        pixels[idx + 3],
    ]
}

#[test]
fn hdr_and_r32f_mip_chain_byte_length_and_pack_validation() {
    let hdr = ManagedExternalTextureDesc::new_with_format(4, 4, ExternalTextureFormat::Rgba16Float)
        .with_mip_levels(3);
    // 4x4*8 (128) + 2x2*8 (32) + 1x1*8 (8) = 168 bytes
    assert_eq!(hdr.expected_byte_len().unwrap(), 168);
    let mip0 = vec![0u8; 128];
    let mip1 = vec![1u8; 32];
    let mip2 = vec![2u8; 8];
    let packed = hdr.pack_mip_slices(&[&mip0, &mip1, &mip2]).unwrap();
    assert_eq!(packed.len(), 168);
    assert!(hdr.validate_bytes(&packed).is_ok());

    let r32f = ManagedExternalTextureDesc::new_with_format(4, 2, ExternalTextureFormat::R32Float)
        .with_mip_levels(2);
    // 4x2*4 (32) + 2x1*4 (8) = 40 bytes
    assert_eq!(r32f.expected_byte_len().unwrap(), 40);
}

#[test]
fn inspector_payload_encoding_preserves_48b_abi_and_params() {
    assert_eq!(size_of::<GpuPayload>(), 48);
    let params = TextureInspectorParams {
        channel_mask: ChannelMask::Luminance,
        exposure: -1.5,
        gamma: 2.2,
        mip_level: 3.0,
        range_min: 0.25,
        range_max: 2.5,
        ..Default::default()
    };
    let payload = params.to_gpu_payload(
        [0.0, 0.0],
        [1.0, 1.0],
        ExternalTextureFilter::Nearest,
        TextureAddressMode::ClampToEdge,
        true,
    );
    assert_ne!(payload.flags & IMAGE_FLAG_LINEAR_INPUT, 0);
    assert_ne!(payload.flags & IMAGE_FLAG_INSPECTOR_PARAMS, 0);
    assert_eq!(payload.image_inspector_range(), (0.25, 2.5));
    assert_eq!(payload.image_inspector_exposure(), -1.5);
    assert_eq!(payload.image_inspector_gamma(), 2.2);
    assert_eq!(payload.image_inspector_mip_level(), 3.0);
}

#[cfg(not(windows))]
#[test]
fn non_windows_import_external_image_win32_returns_unsupported() {
    use unbound_gpu::device::GpuError;
    use unbound_gpu::inspector::{ExternalImageDesc, ExternalMemoryHandleKind};

    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };
    let desc = ExternalImageDesc {
        width: 16,
        height: 16,
        mip_levels: 1,
        array_layers: 1,
        vk_format_raw: 97,
        handle_kind: ExternalMemoryHandleKind::D3D12Resource,
        raw_handle: 0x1234,
        allocation_size: 16 * 16 * 8,
        memory_offset: 0,
        heap_cache_key: None,
        vk_image_flags_raw: 0,
        vk_usage_flags_raw: 0,
        vk_tiling_raw: ash::vk::ImageTiling::OPTIMAL.as_raw(),
        vk_samples_raw: ash::vk::SampleCountFlags::TYPE_1.as_raw(),
        vk_image_type_raw: ash::vk::ImageType::TYPE_2D.as_raw(),
    };
    let err = renderer.import_external_image_win32(desc);
    assert!(matches!(err, Err(GpuError::UnsupportedFeatures(_))));
}

#[test]
fn hdr_rgba16f_inspector_ev_gamma_channel_mask_and_mip_pixel_diff() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    // 构造 4x4 Rgba16Float 纹理（2 级 Mipmap）：
    // - Mip 0：线性偏红 HDR 值 [0.25, 0.05, 0.01, 1.0]
    // - Mip 1：线性偏绿 HDR 值 [0.02, 0.25, 0.01, 1.0]
    let mip0_px = Color::new(0.25, 0.05, 0.01, 1.0).to_rgba16f();
    let mip1_px = Color::new(0.02, 0.25, 0.01, 1.0).to_rgba16f();
    let mip0_u16: Vec<[u16; 4]> = vec![mip0_px; 16];
    let mip1_u16: Vec<[u16; 4]> = vec![mip1_px; 4];
    let mip0_bytes: &[u8] = bytemuck::cast_slice(&mip0_u16);
    let mip1_bytes: &[u8] = bytemuck::cast_slice(&mip1_u16);

    let desc =
        ManagedExternalTextureDesc::new_with_format(4, 4, ExternalTextureFormat::Rgba16Float)
            .with_mip_levels(2)
            .with_filter(ExternalTextureFilter::Nearest);
    let slot = renderer
        .upload_external_texture_mips(desc, &[mip0_bytes, mip1_bytes])
        .expect("upload Rgba16Float with 2 mips failed");

    // 1. 基准帧：EV=0, Gamma=1, Rgba, Mip=0
    let base_params = TextureInspectorParams {
        channel_mask: ChannelMask::Rgba,
        exposure: 0.0,
        gamma: 1.0,
        mip_level: 0.0,
        ..Default::default()
    };
    let base_px = render_and_sample_center(
        &mut renderer,
        slot,
        base_params.to_gpu_payload(
            [0.0, 0.0],
            [1.0, 1.0],
            ExternalTextureFilter::Nearest,
            TextureAddressMode::ClampToEdge,
            true,
        ),
        1,
    );
    assert!(
        base_px[0] > base_px[1] && base_px[0] > 40,
        "Mip 0 should be red-dominant, got {base_px:?}"
    );

    // 2. 曝光切换（EV +2.0，线性亮度 4x）
    let ev_params = TextureInspectorParams {
        exposure: 2.0,
        ..base_params
    };
    let ev_px = render_and_sample_center(
        &mut renderer,
        slot,
        ev_params.to_gpu_payload(
            [0.0, 0.0],
            [1.0, 1.0],
            ExternalTextureFilter::Nearest,
            TextureAddressMode::ClampToEdge,
            true,
        ),
        2,
    );
    assert!(
        ev_px[0] > base_px[0].saturating_add(80),
        "EV +2.0 should brighten red channel: base={base_px:?}, ev={ev_px:?}"
    );

    // 3. Gamma 切换（Gamma = 2.2，pow(0.25, 1/2.2) > 0.25）
    let gamma_params = TextureInspectorParams {
        gamma: 2.2,
        ..base_params
    };
    let gamma_px = render_and_sample_center(
        &mut renderer,
        slot,
        gamma_params.to_gpu_payload(
            [0.0, 0.0],
            [1.0, 1.0],
            ExternalTextureFilter::Nearest,
            TextureAddressMode::ClampToEdge,
            true,
        ),
        3,
    );
    assert!(
        gamma_px[0] > base_px[0].saturating_add(40),
        "Gamma=2.2 should brighten mid-tones: base={base_px:?}, gamma={gamma_px:?}"
    );

    // 4. ChannelMask 切换为 Red（灰度广播 R=G=B）
    let mask_params = TextureInspectorParams {
        channel_mask: ChannelMask::Red,
        ..base_params
    };
    let mask_px = render_and_sample_center(
        &mut renderer,
        slot,
        mask_params.to_gpu_payload(
            [0.0, 0.0],
            [1.0, 1.0],
            ExternalTextureFilter::Nearest,
            TextureAddressMode::ClampToEdge,
            true,
        ),
        4,
    );
    assert!(
        mask_px[0].abs_diff(mask_px[1]) <= 2 && mask_px[1].abs_diff(mask_px[2]) <= 2,
        "ChannelMask::Red should broadcast grayscale to RGB: {mask_px:?}"
    );
    assert!(
        mask_px[1] > base_px[1].saturating_add(30),
        "ChannelMask::Red G should match R and exceed original G: base={base_px:?}, mask={mask_px:?}"
    );

    // 5. Mip 切换至 Mip 1（由偏红切换为偏绿）
    let mip1_params = TextureInspectorParams {
        mip_level: 1.0,
        ..base_params
    };
    let mip1_px = render_and_sample_center(
        &mut renderer,
        slot,
        mip1_params.to_gpu_payload(
            [0.0, 0.0],
            [1.0, 1.0],
            ExternalTextureFilter::Nearest,
            TextureAddressMode::ClampToEdge,
            true,
        ),
        5,
    );
    assert!(
        mip1_px[1] > mip1_px[0].saturating_add(40),
        "Switching to Mip 1 should be green-dominant: base={base_px:?}, mip1={mip1_px:?}"
    );

    // 6. R32Float 上传与 range_min..range_max 重映射校验
    let r32_vals = [15.0f32; 4];
    let r32_bytes: &[u8] = bytemuck::cast_slice(&r32_vals);
    let r32_desc =
        ManagedExternalTextureDesc::new_with_format(2, 2, ExternalTextureFormat::R32Float)
            .with_filter(ExternalTextureFilter::Nearest);
    let r32_slot = renderer
        .upload_external_texture(r32_desc, r32_bytes)
        .expect("upload R32Float failed");
    let r32_params = TextureInspectorParams {
        channel_mask: ChannelMask::Red,
        range_min: 10.0,
        range_max: 20.0,
        ..Default::default()
    };
    let r32_px = render_and_sample_center(
        &mut renderer,
        r32_slot,
        r32_params.to_gpu_payload(
            [0.0, 0.0],
            [1.0, 1.0],
            ExternalTextureFilter::Nearest,
            TextureAddressMode::ClampToEdge,
            true,
        ),
        6,
    );
    // (15 - 10) / (20 - 10) = 0.5 -> sRGB ~188 (或线性 swapchain 下 ~128)
    assert!(
        r32_px[0] > 90 && r32_px[0] < 220,
        "R32Float normalized to 0.5 should be mid-gray: {r32_px:?}"
    );

    renderer.destroy_external_texture(slot).unwrap();
    renderer.destroy_external_texture(r32_slot).unwrap();
    renderer.destroy();
}

#[test]
fn bgra8_external_texture_mounts_to_bindless_slot_and_swizzles_channels() {
    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    // BGRA8 像素字节序为 [B, G, R, A]：此处 [0, 0, 255, 255] 代表纯红色。
    let bgra_red: Vec<u8> = [0u8, 0, 255, 255].repeat(16);
    let desc = ManagedExternalTextureDesc::new_bgra8(4, 4, false)
        .with_filter(ExternalTextureFilter::Nearest);
    let slot = renderer
        .upload_external_bgra8(desc, &bgra_red)
        .expect("upload Bgra8Unorm texture to bindless slot failed");

    let params = TextureInspectorParams::default();
    let red_px = render_and_sample_center(
        &mut renderer,
        slot,
        params.to_gpu_payload(
            [0.0, 0.0],
            [1.0, 1.0],
            ExternalTextureFilter::Nearest,
            TextureAddressMode::ClampToEdge,
            true,
        ),
        1,
    );
    assert!(
        red_px[0] > 200 && red_px[1] < 20 && red_px[2] < 20,
        "Bgra8Unorm [B=0,G=0,R=255,A=255] must sample as pure red in RGBA, got {red_px:?}"
    );

    // 原地更新为 BGRA8 纯蓝 [255, 0, 0, 255]，验证通道映射随原地更新生效。
    let bgra_blue: Vec<u8> = [255u8, 0, 0, 255].repeat(16);
    renderer
        .update_external_bgra8(slot, &bgra_blue)
        .expect("in-place update of Bgra8Unorm texture failed");
    let blue_px = render_and_sample_center(
        &mut renderer,
        slot,
        params.to_gpu_payload(
            [0.0, 0.0],
            [1.0, 1.0],
            ExternalTextureFilter::Nearest,
            TextureAddressMode::ClampToEdge,
            true,
        ),
        2,
    );
    assert!(
        blue_px[2] > 200 && blue_px[0] < 20 && blue_px[1] < 20,
        "Bgra8Unorm [B=255,G=0,R=0,A=255] must sample as pure blue in RGBA, got {blue_px:?}"
    );

    renderer.destroy_external_texture(slot).unwrap();
    renderer.destroy();
}

#[test]
fn device_luid_and_win32_sync_capabilities_probe_and_fallback_errors() {
    use unbound_gpu::device::GpuError;
    use unbound_gpu::inspector::{
        ExternalImageDesc, ExternalMemoryHandleKind, ExternalSemaphoreDesc,
        ExternalSemaphoreHandleKind, Win32ExternalSyncBinding, Win32KeyedMutexSync,
    };

    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    // 查询 deviceLUID 与 Win32 同步扩展能力在任意平台均不得 panic。
    let luid = renderer.device_luid();
    let sync_caps = renderer.win32_external_sync_capabilities();

    #[cfg(not(windows))]
    {
        assert_eq!(
            luid, None,
            "non-Windows platforms must report None deviceLUID"
        );
        assert!(!sync_caps.external_memory_win32);
        assert!(!sync_caps.external_semaphore_win32);
        assert!(!sync_caps.win32_keyed_mutex);
        assert!(!sync_caps.supports_any_sync());
        assert!(!sync_caps.supports_synced_zero_copy());
    }
    #[cfg(windows)]
    {
        // Windows 软光栅可能返回 None，物理 WDDM GPU 返回 Some(non-zero)。
        if let Some(id) = luid {
            assert_ne!(id.as_u64(), 0);
        }
    }

    let bgra_desc = ExternalImageDesc::from_format(
        16,
        16,
        ExternalTextureFormat::Bgra8Unorm,
        ExternalMemoryHandleKind::D3D11Texture,
        0x1234,
        16 * 16 * 4,
    );
    let km_sync = Win32ExternalSyncBinding::KeyedMutex(Win32KeyedMutexSync {
        acquire_key: 0,
        release_key: 1,
        timeout_ms: 1000,
    });
    if !sync_caps.external_memory_win32 || !sync_caps.win32_keyed_mutex {
        let err = renderer.import_external_image_win32_synced(bgra_desc, km_sync);
        assert!(
            matches!(err, Err(GpuError::UnsupportedFeatures(ref list)) if list.contains(&"VK_KHR_win32_keyed_mutex")),
            "missing keyed mutex extension must return structured UnsupportedFeatures, got {err:?}"
        );
    }

    let sem_desc = ExternalSemaphoreDesc {
        handle_kind: ExternalSemaphoreHandleKind::OpaqueWin32,
        raw_handle: 0x5678,
        temporary: true,
    };
    if !sync_caps.external_semaphore_win32 {
        let sem_err = renderer.import_external_semaphore_win32(sem_desc);
        assert!(
            matches!(sem_err, Err(GpuError::UnsupportedFeatures(ref list)) if list.as_slice() == ["VK_KHR_external_semaphore_win32"]),
            "missing external semaphore extension must return structured UnsupportedFeatures, got {sem_err:?}"
        );
        let img_sem_err = renderer.import_external_image_win32_synced(
            bgra_desc,
            Win32ExternalSyncBinding::ExternalSemaphore(sem_desc),
        );
        assert!(
            matches!(img_sem_err, Err(GpuError::UnsupportedFeatures(ref list)) if list.contains(&"VK_KHR_external_semaphore_win32")),
            "missing external semaphore extension during image import must return structured UnsupportedFeatures, got {img_sem_err:?}"
        );
    }

    renderer.destroy();
}

#[test]
fn vram_inventory_exposes_real_vk_format_and_labeled_external_textures() {
    use unbound_gpu::vram_inventory::{
        SwapchainVramMeta, VramCategory, vram_format_is_single_channel_r8,
        vram_format_needs_linear_source,
    };

    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    let rgba_slot = renderer
        .upload_external_texture(
            ManagedExternalTextureDesc::new(4, 4, true),
            &[128u8; 4 * 4 * 4],
        )
        .expect("upload unlabeled Rgba8Unorm failed");

    let bgra_slot = renderer
        .upload_external_texture_labeled(
            ManagedExternalTextureDesc::new_bgra8(4, 4, false),
            &[64u8; 4 * 4 * 4],
            Some("Win32CaptureFrame"),
        )
        .expect("upload labeled Bgra8Unorm failed");

    let hdr_slot = renderer
        .upload_external_texture_labeled(
            ManagedExternalTextureDesc::new_with_format(2, 2, ExternalTextureFormat::Rgba16Float)
                .with_filter(ExternalTextureFilter::Nearest),
            &[0u8; 2 * 2 * 8],
            Some("HdrProbeTarget"),
        )
        .expect("upload labeled Rgba16Float failed");

    let r32f_slot = renderer
        .upload_external_texture_labeled(
            ManagedExternalTextureDesc::new_with_format(2, 2, ExternalTextureFormat::R32Float)
                .with_filter(ExternalTextureFilter::Nearest),
            &[0u8; 2 * 2 * 4],
            Some(""),
        )
        .expect("upload empty-labeled R32Float failed");

    let snap = renderer.vram_inventory_snapshot(SwapchainVramMeta::default());
    let find_slot = |slot: u32| {
        snap.resources
            .iter()
            .find(|r| r.category == VramCategory::ExternalTexture && r.bindless_slot == Some(slot))
            .unwrap_or_else(|| panic!("missing ExternalTexture summary for slot {slot}"))
    };

    let rgba_res = find_slot(rgba_slot);
    assert_eq!(rgba_res.format, "R8G8B8A8_UNORM");
    assert_eq!(rgba_res.debug_label, None);
    assert!(!vram_format_is_single_channel_r8(&rgba_res.format));
    assert!(!vram_format_needs_linear_source(&rgba_res.format));

    let bgra_res = find_slot(bgra_slot);
    assert_eq!(bgra_res.format, "B8G8R8A8_UNORM");
    assert_eq!(bgra_res.debug_label.as_deref(), Some("Win32CaptureFrame"));
    assert!(!vram_format_is_single_channel_r8(&bgra_res.format));
    assert!(!vram_format_needs_linear_source(&bgra_res.format));

    let hdr_res = find_slot(hdr_slot);
    assert_eq!(hdr_res.format, "R16G16B16A16_SFLOAT");
    assert_eq!(hdr_res.debug_label.as_deref(), Some("HdrProbeTarget"));
    assert!(!vram_format_is_single_channel_r8(&hdr_res.format));
    assert!(vram_format_needs_linear_source(&hdr_res.format));

    let r32f_res = find_slot(r32f_slot);
    assert_eq!(r32f_res.format, "R32_SFLOAT");
    assert_eq!(
        r32f_res.debug_label, None,
        "empty debug_label must normalize to None"
    );
    assert!(!vram_format_is_single_channel_r8(&r32f_res.format));
    assert!(vram_format_needs_linear_source(&r32f_res.format));

    renderer.destroy_external_texture(rgba_slot).unwrap();
    renderer.destroy_external_texture(bgra_slot).unwrap();
    renderer.destroy_external_texture(hdr_slot).unwrap();
    renderer.destroy_external_texture(r32f_slot).unwrap();
    renderer.destroy();
}

#[test]
fn video_surface_content_generation_increments_per_frame_at_same_resolution() {
    use std::sync::Arc;
    use unbound_asset::video::{
        VideoColorSpace, VideoFramePayload, VideoFramePlane, VideoFrameStorage, VideoPixelFormat,
    };
    use unbound_gpu::vram_inventory::{ReadbackTextureSource, SwapchainVramMeta, VramCategory};

    let _guard = gpu_test_guard();
    let Some(mut renderer) = create_test_renderer() else {
        return;
    };

    let make_nv12 = |width: u32, height: u32, y_val: u8, pts_us: i64| -> VideoFramePayload {
        let y_len = (width * height) as usize;
        let uv_len = (width * (height / 2)) as usize;
        let mut bytes = vec![y_val; y_len];
        bytes.resize(y_len + uv_len, 128u8);
        VideoFramePayload {
            width,
            height,
            format: VideoPixelFormat::Nv12,
            color_space: VideoColorSpace::bt709_limited(),
            pts_us,
            storage: VideoFrameStorage::CpuPlanes {
                data: Arc::from(bytes.into_boxed_slice()),
                planes: vec![
                    VideoFramePlane {
                        offset_bytes: 0,
                        stride_bytes: width as usize,
                        width,
                        height,
                    },
                    VideoFramePlane {
                        offset_bytes: y_len,
                        stride_bytes: width as usize,
                        width: width / 2,
                        height: height / 2,
                    },
                ],
            },
        }
    };

    // 第 1 帧：4x4 NV12，分配新视频表面槽位。
    let f1 = make_nv12(4, 4, 60, 0);
    let r1 = renderer
        .upload_video_frame(None, &f1)
        .expect("upload video frame 1 failed");
    let slot = r1.slot;
    let source = ReadbackTextureSource::ExternalSlot(slot);

    let snap1 = renderer.vram_inventory_snapshot(SwapchainVramMeta::default());
    let video_res1 = snap1
        .resources
        .iter()
        .find(|r| r.category == VramCategory::VideoSurface && r.bindless_slot == Some(slot))
        .expect("video surface missing in snapshot 1");
    let gen1 = renderer
        .vram_resource_generation(source)
        .expect("video surface generation missing after frame 1");
    assert!(gen1 > 0);
    assert_eq!(video_res1.generation, gen1);

    // 第 2 帧：同分辨率 4x4 连续播放，代次必须严格递增。
    let f2 = make_nv12(4, 4, 140, 16_667);
    let r2 = renderer
        .upload_video_frame(Some(slot), &f2)
        .expect("upload video frame 2 failed");
    assert_eq!(r2.slot, slot);
    let snap2 = renderer.vram_inventory_snapshot(SwapchainVramMeta::default());
    let video_res2 = snap2
        .resources
        .iter()
        .find(|r| r.category == VramCategory::VideoSurface && r.bindless_slot == Some(slot))
        .expect("video surface missing in snapshot 2");
    let gen2 = renderer
        .vram_resource_generation(source)
        .expect("video surface generation missing after frame 2");
    assert!(
        gen2 > gen1,
        "same-resolution video frame update must bump content_generation: gen1={gen1}, gen2={gen2}"
    );
    assert_eq!(video_res2.generation, gen2);

    // 第 3 帧：分辨率变更至 8x4，代次仍保持严格递增。
    let f3 = make_nv12(8, 4, 210, 33_333);
    let r3 = renderer
        .upload_video_frame(Some(slot), &f3)
        .expect("upload video frame 3 failed");
    assert_eq!(r3.slot, slot);
    let snap3 = renderer.vram_inventory_snapshot(SwapchainVramMeta::default());
    let video_res3 = snap3
        .resources
        .iter()
        .find(|r| r.category == VramCategory::VideoSurface && r.bindless_slot == Some(slot))
        .expect("video surface missing in snapshot 3");
    let gen3 = renderer
        .vram_resource_generation(source)
        .expect("video surface generation missing after frame 3");
    assert!(
        gen3 > gen2,
        "resolution-change video frame update must bump content_generation: gen2={gen2}, gen3={gen3}"
    );
    assert_eq!(video_res3.generation, gen3);

    // 非法帧上传失败时不得虚增代次。
    let invalid_frame = VideoFramePayload {
        width: 0,
        height: 4,
        format: VideoPixelFormat::Nv12,
        color_space: VideoColorSpace::bt709_limited(),
        pts_us: 50_000,
        storage: VideoFrameStorage::CpuPlanes {
            data: Arc::from(Vec::<u8>::new().into_boxed_slice()),
            planes: Vec::new(),
        },
    };
    assert!(
        renderer
            .upload_video_frame(Some(slot), &invalid_frame)
            .is_err()
    );
    assert_eq!(renderer.vram_resource_generation(source), Some(gen3));

    // 销毁视频表面后代次查询必须立即返回 None。
    renderer
        .destroy_video_surface(slot)
        .expect("destroy video surface failed");
    assert_eq!(renderer.vram_resource_generation(source), None);

    renderer.destroy();
}
