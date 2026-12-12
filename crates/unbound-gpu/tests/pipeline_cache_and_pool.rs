//! 工单 #1320 端到端 L1/L3 回归测试：
//! - 磁盘 `VkPipelineCache` 冷启落盘、热启命中与损坏静默重建；
//! - Tier 0 首帧最小管线集出图与 Tier 1 多线程并发预热去重；
//! - `StartupUploadBatch` 合并占位纹理、图集首页与初始像素单次提交；
//! - 显存缓冲池轻量起步、超额图元连续多帧倍增扩容与 `frames_in_flight` 延迟销毁零报错。

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use unbound_gpu::device::{Gpu, GpuConfig, TestGpuMode, gpu_test_guard, is_l3_required_from_env};
use unbound_gpu::pipeline::{COLOR_FORMAT, Pipelines};
use unbound_gpu::{
    AtlasKind, AtlasSet, AtlasUpload, BlendMode, Camera, GpuPrimitiveInstance, PrimFlags, PrimType,
    Renderer, SceneUpload, VALIDATION, default_pipeline_cache_path, pack_rgba8,
};

static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

fn unique_temp_cache_path(tag: &str) -> PathBuf {
    let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir()
        .join(format!(
            "unbound-gpu-1320-{tag}-{}-{seq}",
            std::process::id()
        ))
        .join("pipeline_cache.bin")
}

fn try_gpu_with_config(config: GpuConfig) -> Option<Gpu> {
    match Gpu::new(config) {
        Ok(gpu) => Some(gpu),
        Err(err) => {
            if is_l3_required_from_env() {
                panic!("UNBOUND_L3_REQUIRED=1 is set, but Vulkan device init failed: {err}");
            }
            eprintln!("[pipeline_cache_and_pool] skipping L3 test: {err}");
            None
        }
    }
}

fn make_rect(x: f32, y: f32, w: f32, h: f32, color: [u8; 4], z: u16) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        local_pos: [x, y],
        size: [w, h],
        fill_token_or_uv: pack_rgba8(color),
        prim_type_and_flags: GpuPrimitiveInstance::pack_type(
            PrimType::RoundedRect,
            BlendMode::default(),
            PrimFlags::OPAQUE_CORE.bits(),
        ),
        z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z, 1.0),
        ..GpuPrimitiveInstance::default()
    }
}

#[test]
fn default_gpu_config_uses_lightweight_pool_and_neutral_cache_path() {
    let cfg = GpuConfig::default();
    assert_eq!(cfg.pool_capacity, 8 << 20);
    assert!(cfg.pipeline_cache_path.is_none());

    let default_path = default_pipeline_cache_path().expect("default cache path");
    let text = default_path.to_string_lossy();
    assert!(
        text.contains("unbound-ui"),
        "default pipeline cache path must stay under unbound-ui namespace: {text}"
    );
}

#[test]
fn disk_pipeline_cache_persists_hits_on_restart_and_recovers_from_corruption() {
    let _guard = gpu_test_guard();
    let cache_path = unique_temp_cache_path("disk-cache");
    let cache_dir = cache_path.parent().expect("parent").to_path_buf();
    let _ = fs::remove_dir_all(&cache_dir);

    let mode = TestGpuMode::from_env().unwrap_or(TestGpuMode::Auto);
    let validation = std::env::var("UNBOUND_VALIDATION").is_ok();

    // 1. 首次冷启动：未命中磁盘缓存，编译 Tier 0 后持久化落盘。
    let Some(gpu1) = try_gpu_with_config(GpuConfig {
        validation,
        test_gpu_mode: mode,
        pipeline_cache_path: Some(cache_path.clone()),
        ..GpuConfig::default()
    }) else {
        return;
    };
    assert!(
        !gpu1.pipeline_cache_hit(),
        "first cold start must report cache miss"
    );
    assert_eq!(gpu1.pipeline_cache_path(), Some(cache_path.as_path()));
    let pipelines1 = Pipelines::new(&gpu1).expect("build tier0 pipelines");
    let flushed = gpu1.flush_pipeline_cache().expect("flush pipeline cache");
    // SAFETY: 无在飞渲染任务。
    unsafe { pipelines1.destroy(&gpu1) };
    gpu1.destroy();

    // 少数软光栅驱动可能返回空缓存数据，仅当驱动产出非空缓存时校验磁盘落盘与热启命中。
    if flushed {
        assert!(cache_path.is_file(), "pipeline cache file should exist");

        // 2. 二次热启动：必须命中磁盘缓存。
        let gpu2 = try_gpu_with_config(GpuConfig {
            validation,
            test_gpu_mode: mode,
            pipeline_cache_path: Some(cache_path.clone()),
            ..GpuConfig::default()
        })
        .expect("second gpu");
        assert!(
            gpu2.pipeline_cache_hit(),
            "second warm start must hit persisted disk pipeline cache"
        );
        let pipelines2 = Pipelines::new(&gpu2).expect("warm pipelines");
        // SAFETY: 无在飞渲染任务。
        unsafe { pipelines2.destroy(&gpu2) };
        gpu2.destroy();
    }

    // 3. 损坏缓存文件：静默丢弃并重建空缓存，严禁崩溃或报错。
    fs::create_dir_all(&cache_dir).expect("create cache dir");
    fs::write(&cache_path, b"corrupted-pipeline-cache-bytes-12345").expect("write corrupted");
    let gpu3 = try_gpu_with_config(GpuConfig {
        validation,
        test_gpu_mode: mode,
        pipeline_cache_path: Some(cache_path.clone()),
        ..GpuConfig::default()
    })
    .expect("third gpu after corruption");
    assert!(
        !gpu3.pipeline_cache_hit(),
        "corrupted cache file must be silently invalidated"
    );
    let pipelines3 = Pipelines::new(&gpu3).expect("rebuilt pipelines");
    // SAFETY: 无在飞渲染任务。
    unsafe { pipelines3.destroy(&gpu3) };
    gpu3.destroy();

    let _ = fs::remove_dir_all(&cache_dir);
}

#[test]
fn tier0_renders_first_frame_and_concurrent_tier1_warmup_never_duplicates() {
    let _guard = gpu_test_guard();
    let cache_path = unique_temp_cache_path("tier0-tier1");
    let cache_dir = cache_path.parent().expect("parent").to_path_buf();
    let _ = fs::remove_dir_all(&cache_dir);

    let mode = TestGpuMode::from_env().unwrap_or(TestGpuMode::Auto);
    let validation = std::env::var("UNBOUND_VALIDATION").is_ok();
    let Some(gpu) = try_gpu_with_config(GpuConfig {
        validation,
        test_gpu_mode: mode,
        pipeline_cache_path: Some(cache_path.clone()),
        ..GpuConfig::default()
    }) else {
        return;
    };

    let mut renderer = Renderer::new_shared_with_format(Arc::new(gpu), 64, 64, Some(COLOR_FORMAT))
        .expect("renderer");

    // 首帧前所有 Tier 1 管线均应保持未编译状态。
    assert!(!renderer.pipelines.is_tier1_blur_compiled());
    assert!(!renderer.pipelines.is_tier1_video_compiled());
    assert!(!renderer.pipelines.is_tier1_mtsdf_pack_compiled());
    assert!(!renderer.pipelines.is_tier1_graphics_compiled(COLOR_FORMAT));
    assert_eq!(renderer.pipelines.tier1_compile_count(), 0);

    // 仅使用 Tier 0 最小管线集渲染首帧并验证像素输出。
    let prims = [make_rect(8.0, 8.0, 48.0, 48.0, [255, 64, 32, 255], 1)];
    let scene = SceneUpload {
        primitives: &prims,
        camera: Camera::ui((64.0, 64.0), 1.0),
        generation: 1,
        ..SceneUpload::default()
    };
    renderer.render(&scene).expect("render tier0 first frame");
    let pixels = renderer.read_pixels().expect("read pixels");
    let center = ((32 * 64 + 32) * 4) as usize;
    // BGRA8 布局：R 位于 +2，应接近 255。
    assert!(
        pixels[center + 2] > 200,
        "expected red rect center pixel, got {:?}",
        &pixels[center..center + 4]
    );

    // 首帧纯 2D 渲染后仍不应触发任何 Tier 1 管线编译。
    assert!(!renderer.pipelines.is_tier1_blur_compiled());
    assert!(!renderer.pipelines.is_tier1_video_compiled());
    assert!(!renderer.pipelines.is_tier1_mtsdf_pack_compiled());
    assert!(!renderer.pipelines.is_tier1_graphics_compiled(COLOR_FORMAT));
    assert_eq!(renderer.pipelines.tier1_compile_count(), 0);

    // 4 个后台线程 + 主线程并发触发 Tier 1 预热，验证线程安全且每组仅编译一次（共 4 组）。
    let mut joins = Vec::new();
    for _ in 0..4 {
        joins.push(renderer.spawn_tier1_warmup());
    }
    renderer
        .warmup_tier1_pipelines()
        .expect("main thread warmup");
    for j in joins {
        j.join().expect("join warmup thread").expect("warmup ok");
    }

    assert!(renderer.pipelines.is_tier1_blur_compiled());
    assert!(renderer.pipelines.is_tier1_video_compiled());
    assert!(renderer.pipelines.is_tier1_mtsdf_pack_compiled());
    assert!(renderer.pipelines.is_tier1_graphics_compiled(COLOR_FORMAT));
    assert_eq!(
        renderer.pipelines.tier1_compile_count(),
        4,
        "concurrent tier1 warmup must compile each of the 4 groups exactly once"
    );

    renderer.destroy();
    let _ = fs::remove_dir_all(&cache_dir);
}

#[test]
fn startup_upload_batch_merges_dummies_atlas_first_pages_and_initial_pixels() {
    let _guard = gpu_test_guard();
    let cache_path = unique_temp_cache_path("startup-batch");
    let cache_dir = cache_path.parent().expect("parent").to_path_buf();
    let _ = fs::remove_dir_all(&cache_dir);

    let mode = TestGpuMode::from_env().unwrap_or(TestGpuMode::Auto);
    let validation = std::env::var("UNBOUND_VALIDATION").is_ok();
    let Some(gpu) = try_gpu_with_config(GpuConfig {
        validation,
        test_gpu_mode: mode,
        pipeline_cache_path: Some(cache_path.clone()),
        ..GpuConfig::default()
    }) else {
        return;
    };

    let atlases = AtlasSet::new(&gpu, 2).expect("atlas set");
    let patch: Vec<u8> = [0x11, 0x22, 0x33, 0xFF].repeat(16);

    let mut batch = gpu
        .begin_startup_upload_batch()
        .expect("begin startup upload batch");
    let pipelines = Pipelines::new_for_format_with_batch(&gpu, Some(COLOR_FORMAT), &mut batch)
        .expect("pipelines with batch");
    atlases.record_init_first_pages(&gpu, &mut batch);
    atlases
        .record_upload_batch(
            &gpu,
            &mut batch,
            &[AtlasUpload {
                kind: AtlasKind::Rgba8,
                layer: 0,
                x: 4,
                y: 4,
                width: 4,
                height: 4,
                data: patch.clone(),
            }],
        )
        .expect("record atlas upload");
    let ops = batch.finish().expect("finish single merged startup batch");
    assert_eq!(ops, 3, "expected 3 merged operations in one submission");

    let readback = atlases
        .read_layer(&gpu, AtlasKind::Rgba8, 0, 4, 4, 4, 4)
        .expect("readback atlas patch");
    assert_eq!(readback, patch);

    // SAFETY: 无在飞任务。
    unsafe { pipelines.destroy(&gpu) };
    atlases.free();
    gpu.destroy();
    let _ = fs::remove_dir_all(&cache_dir);
}

#[test]
fn dynamic_buffer_pool_starts_lightweight_and_grows_across_in_flight_frames_without_errors() {
    let _guard = gpu_test_guard();
    let cache_path = unique_temp_cache_path("dynamic-pool");
    let cache_dir = cache_path.parent().expect("parent").to_path_buf();
    let _ = fs::remove_dir_all(&cache_dir);

    let mode = TestGpuMode::from_env().unwrap_or(TestGpuMode::Auto);
    let validation = std::env::var("UNBOUND_VALIDATION").is_ok();
    let Some(gpu) = try_gpu_with_config(GpuConfig {
        validation,
        frames_in_flight: 2,
        pool_capacity: 8 << 20,
        ring_capacity: 4 << 20,
        test_gpu_mode: mode,
        pipeline_cache_path: Some(cache_path.clone()),
        ..GpuConfig::default()
    }) else {
        return;
    };

    let errors_before = VALIDATION.errors();
    let mut renderer = Renderer::new(gpu, 128, 128).expect("renderer");

    // 校验启动期轻量规格（64K 图元与 8 MiB 池）。
    assert_eq!(renderer.capacity_primitives(), 65_536);
    assert_eq!(renderer.pool_capacity_bytes(), 8 << 20);
    assert_eq!(renderer.pending_deferred_buffer_destroys(), 0);

    // 第 1 帧：小场景不触发扩容。
    let small_prims = [make_rect(4.0, 4.0, 32.0, 32.0, [40, 200, 120, 255], 1)];
    renderer
        .render(&SceneUpload {
            primitives: &small_prims,
            camera: Camera::ui((128.0, 128.0), 1.0),
            generation: 1,
            ..SceneUpload::default()
        })
        .expect("render small frame");
    assert_eq!(renderer.capacity_primitives(), 65_536);
    assert_eq!(renderer.pool_capacity_bytes(), 8 << 20);

    // 第 2 帧：提交 70,000 个图元（超出 64K 初始排序缓冲容量，约 4.48 MiB 图元），
    // 触发排序/索引缓冲组倍增扩容至 128K，同时将旧缓冲推入延迟销毁队列。
    let large_count = 70_000usize;
    let large_prims: Vec<GpuPrimitiveInstance> = (0..large_count)
        .map(|i| {
            let x = (i % 128) as f32;
            let y = ((i / 128) % 128) as f32;
            make_rect(x, y, 2.0, 2.0, [200, 80, 40, 255], (i % 16) as u16)
        })
        .collect();
    renderer
        .render(&SceneUpload {
            primitives: &large_prims,
            camera: Camera::ui((128.0, 128.0), 1.0),
            generation: 2,
            ..SceneUpload::default()
        })
        .expect("render grown frame");

    assert!(
        renderer.capacity_primitives() >= 131_072,
        "expected primitive buffers to double to >= 128K, got {}",
        renderer.capacity_primitives()
    );
    assert!(
        renderer.pending_deferred_buffer_destroys() >= 5,
        "retired sort/index buffers must wait for frames_in_flight before destruction"
    );

    // 再提交更大一轮图元（140,000 个，约 8.96 MiB）触发持久化池本身从 8 MiB 倍增扩容至 >= 16 MiB。
    let huge_count = 140_000usize;
    let huge_prims: Vec<GpuPrimitiveInstance> = (0..huge_count)
        .map(|i| {
            let x = (i % 128) as f32;
            let y = ((i / 128) % 128) as f32;
            make_rect(x, y, 2.0, 2.0, [60, 120, 240, 255], (i % 16) as u16)
        })
        .collect();
    renderer
        .render(&SceneUpload {
            primitives: &huge_prims,
            camera: Camera::ui((128.0, 128.0), 1.0),
            generation: 3,
            ..SceneUpload::default()
        })
        .expect("render pool-grown frame");

    assert!(
        renderer.capacity_primitives() >= 262_144,
        "expected primitive buffers to double to >= 256K, got {}",
        renderer.capacity_primitives()
    );
    assert!(
        renderer.pool_capacity_bytes() >= 16 << 20,
        "expected persistent pool to grow to >= 16 MiB, got {}",
        renderer.pool_capacity_bytes()
    );

    // 连续推进 4 帧，确保所有在飞旧缓冲均已退役并安全回收。
    for generation in 4u64..8 {
        renderer
            .render(&SceneUpload {
                primitives: &small_prims,
                camera: Camera::ui((128.0, 128.0), 1.0),
                generation,
                ..SceneUpload::default()
            })
            .expect("render follow-up frame");
    }
    assert_eq!(
        renderer.pending_deferred_buffer_destroys(),
        0,
        "all retired buffers must be reclaimed after frames_in_flight retire"
    );

    // 验证离屏回读正常且零 Vulkan Validation 错误。
    let pixels = renderer.read_pixels().expect("read pixels after growth");
    let px = ((10 * 128 + 10) * 4) as usize;
    assert!(
        pixels[px + 1] > 150,
        "expected green rect after growth, got {:?}",
        &pixels[px..px + 4]
    );
    assert_eq!(
        VALIDATION.errors(),
        errors_before,
        "dynamic buffer pool growth must produce zero Vulkan validation errors"
    );

    renderer.destroy();
    let _ = fs::remove_dir_all(&cache_dir);
}
