//! Bindless 512 外部槽位、固定格 RGBA8 瓦片图集池与 GPU 显存预算回退契约回归测试（#642 / #643）。
//!
//! 覆盖以下纯 CPU 可确定性验证的公开契约：
//! 1. 512 外部 Bindless 槽位分配、满槽边界、越界/重复释放防下溢与最低槽位复用；
//! 2. `Standard2080`（4×4=16 格）与 `Large4160`（8×8=64 格）布局几何、自定义边界校验与字节长度校验；
//! 3. `TileAtlasAllocator` 固定格分配、0 预算钳制、满页 LRU 原地覆写、冷页按帧回收与复用重置；
//! 4. Halo 内缩 UV 精度（相邻格严格留出 `2 * halo_px / page_px` 隔离带防渗色）及边缘局部瓦片 UV；
//! 5. `build_gpu_vram_telemetry` 在具备与缺失 `VK_EXT_memory_budget` 扩展时的精确累加与安全回退。

use ash::vk;
use unbound_gpu::data::ExternalTextureFilter;
use unbound_gpu::device::{build_gpu_vram_telemetry, sum_device_local_heap_bytes};
use unbound_gpu::inspector::{EXTENDED_EXTERNAL_SLOTS, ExtendedExternalSlots};
use unbound_gpu::pipeline::{
    EXTERNAL_TEXTURE_BASE, EXTERNAL_TEXTURE_SLOTS, ExternalTextureSlots, MAX_RGBA_BINDLESS_SLOTS,
};
use unbound_gpu::tile_atlas::{
    DEFAULT_CELL_PX, DEFAULT_TILE_HALO_PX, DEFAULT_TILE_PX, MAX_TILE_GRID_DIM, MAX_TILE_PAGE_DIM,
    MIN_LANCZOS3_HALO_PX, RGBA8_BYTES_PER_PIXEL, THUMBNAIL128_CELL_PX, THUMBNAIL128_GRID_DIM,
    THUMBNAIL128_HALO_PX, THUMBNAIL128_TILE_PX, TileAtlasAllocator, TileAtlasLayout,
    TileAtlasPagePreset, compute_tile_cell_uv, tile_atlas_page_image_usage,
    validate_tile_rgba8_bytes, validate_tile_sampling_filter,
};

#[test]
fn external_bindless_slots_512_full_exhaustion_double_free_and_lowest_reuse() {
    assert_eq!(EXTERNAL_TEXTURE_BASE, 48);
    assert_eq!(EXTENDED_EXTERNAL_SLOTS, 512);
    assert_eq!(EXTERNAL_TEXTURE_SLOTS, 512);
    assert_eq!(MAX_RGBA_BINDLESS_SLOTS, 560);

    let mut slots = ExternalTextureSlots::new();
    assert_eq!(slots.used(), 0);
    assert!(!ExternalTextureSlots::owns(0));
    assert!(!ExternalTextureSlots::owns(EXTERNAL_TEXTURE_BASE - 1));
    assert!(ExternalTextureSlots::owns(EXTERNAL_TEXTURE_BASE));
    assert!(ExternalTextureSlots::owns(MAX_RGBA_BINDLESS_SLOTS - 1));
    assert!(!ExternalTextureSlots::owns(MAX_RGBA_BINDLESS_SLOTS));

    // 连续分配全部 512 个槽位，验证严格覆盖 48..560。
    let mut allocated = Vec::with_capacity(512);
    for expected in EXTERNAL_TEXTURE_BASE..MAX_RGBA_BINDLESS_SLOTS {
        let slot = slots.allocate().expect("slot must allocate before full");
        assert_eq!(slot, expected);
        assert!(ExternalTextureSlots::owns(slot));
        allocated.push(slot);
    }
    assert_eq!(allocated.len(), 512);
    assert_eq!(slots.used(), 512);

    // 满槽边界：第 513 次分配必须返回 None，且水位不变。
    assert_eq!(slots.allocate(), None);
    assert_eq!(slots.used(), 512);

    // 越界释放必须返回 false 且不破坏已分配状态。
    assert!(!slots.release(0));
    assert!(!slots.release(EXTERNAL_TEXTURE_BASE - 1));
    assert!(!slots.release(MAX_RGBA_BINDLESS_SLOTS));
    assert!(!slots.release(u32::MAX));
    assert_eq!(slots.used(), 512);

    // 乱序释放 3 个槽位（含首槽、中槽与尾槽），重复释放必须幂等返回 false。
    let s_tail = MAX_RGBA_BINDLESS_SLOTS - 1;
    let s_mid = EXTERNAL_TEXTURE_BASE + 257;
    let s_head = EXTERNAL_TEXTURE_BASE;
    assert!(slots.release(s_tail));
    assert!(!slots.release(s_tail));
    assert!(slots.release(s_mid));
    assert!(!slots.release(s_mid));
    assert!(slots.release(s_head));
    assert!(!slots.release(s_head));
    assert_eq!(slots.used(), 509);

    // 再次分配必须优先复用索引最小的空闲槽位。
    assert_eq!(slots.allocate(), Some(s_head));
    assert_eq!(slots.allocate(), Some(s_mid));
    assert_eq!(slots.allocate(), Some(s_tail));
    assert_eq!(slots.allocate(), None);
    assert_eq!(slots.used(), 512);

    // ExtendedExternalSlots::clear 应完整复位所有 8×u64 位图字。
    let mut raw = ExtendedExternalSlots::new(EXTERNAL_TEXTURE_BASE);
    for _ in 0..512 {
        assert!(raw.allocate().is_some());
    }
    assert_eq!(raw.used(), 512);
    raw.clear();
    assert_eq!(raw.used(), 0);
    assert_eq!(raw.allocate(), Some(EXTERNAL_TEXTURE_BASE));
}

#[test]
fn tile_atlas_presets_2080_4160_and_custom_validation() {
    assert_eq!(DEFAULT_TILE_PX, 512);
    assert_eq!(DEFAULT_TILE_HALO_PX, 4);
    assert_eq!(DEFAULT_CELL_PX, 520);

    let std_layout = TileAtlasLayout::from_preset(TileAtlasPagePreset::Standard2080);
    assert_eq!(std_layout.grid_dim, 4);
    assert_eq!(std_layout.cells_per_page(), 16);
    assert_eq!(std_layout.cell_px(), 520);
    assert_eq!(std_layout.page_px(), 2080);
    assert_eq!(
        std_layout.cell_byte_len(),
        520 * 520 * RGBA8_BYTES_PER_PIXEL
    );
    assert_eq!(std_layout.page_vram_bytes(), 2080 * 2080 * 4);

    let large_layout = TileAtlasLayout::from_preset(TileAtlasPagePreset::Large4160);
    assert_eq!(large_layout.grid_dim, 8);
    assert_eq!(large_layout.cells_per_page(), 64);
    assert_eq!(large_layout.cell_px(), 520);
    assert_eq!(large_layout.page_px(), 4160);
    assert_eq!(large_layout.page_vram_bytes(), 4160 * 4160 * 4);

    // 边界非法参数必须拒绝。
    assert!(TileAtlasLayout::custom(0, 4, 4).is_err());
    assert!(TileAtlasLayout::custom(512, 4, 0).is_err());
    assert!(TileAtlasLayout::custom(512, 4, MAX_TILE_GRID_DIM + 1).is_err());
    assert!(TileAtlasLayout::custom(MAX_TILE_PAGE_DIM, 1, 1).is_err());
    assert!(TileAtlasLayout::custom(512, u32::MAX, 2).is_err());

    // RGBA8 单格字节长度精确校验。
    let exact = vec![0u8; std_layout.cell_byte_len()];
    assert!(validate_tile_rgba8_bytes(std_layout, &exact).is_ok());
    assert!(validate_tile_rgba8_bytes(std_layout, &exact[..exact.len() - 1]).is_err());
    assert!(validate_tile_rgba8_bytes(std_layout, &[]).is_err());
}

#[test]
fn tile_atlas_allocator_2080_and_4160_growth_and_lru_in_place_eviction() {
    // 1. Standard2080：满 16 格后扩容第 2 页，0 预算参数会被钳制为至少 1 页。
    let std_layout = TileAtlasLayout::from_preset(TileAtlasPagePreset::Standard2080);
    let clamped_alloc: TileAtlasAllocator<u64> = TileAtlasAllocator::new(std_layout, 0, 10);
    assert_eq!(clamped_alloc.max_pages(), 1);

    let mut alloc: TileAtlasAllocator<u64> = TileAtlasAllocator::new(std_layout, 2, 10);
    for key in 0..16u64 {
        let out = alloc
            .allocate_or_evict(key)
            .expect("page 0 cell must allocate");
        assert_eq!(out.location.page_id, 0);
        assert_eq!(out.location.cell_index, key as u32);
        assert_eq!(out.created_page, key == 0);
        assert_eq!(out.evicted, None);
    }
    assert_eq!(alloc.page_count(), 1);
    assert_eq!(alloc.resident_count(), 16);

    // 第 17 个瓦片触发创建第 2 页。
    let out16 = alloc.allocate_or_evict(16).expect("page 1 must be created");
    assert!(out16.created_page);
    assert_eq!(out16.location.page_id, 1);
    assert_eq!(out16.location.cell_index, 0);
    assert_eq!(alloc.page_count(), 2);

    // 填满第 2 页（共 32 格）。
    for key in 17..32u64 {
        let out = alloc
            .allocate_or_evict(key)
            .expect("page 1 cell must allocate");
        assert!(!out.created_page);
        assert_eq!(out.location.page_id, 1);
        assert_eq!(out.evicted, None);
    }
    assert_eq!(alloc.resident_count(), 32);
    assert_eq!(alloc.vram_bytes(), std_layout.page_vram_bytes() * 2);

    // 推进帧并 touch key 0，使 key 1 成为最久未使用淘汰目标。
    let _ = alloc.advance_frame();
    let loc0 = alloc.touch(&0).expect("key 0 must be resident");
    assert_eq!(loc0.page_id, 0);
    assert_eq!(loc0.cell_index, 0);
    let expected_victim_loc = alloc.locate(&1).expect("key 1 must be resident");

    // 再次分配已驻留键 0：不创建新页、不淘汰、原地复用。
    let rehit = alloc
        .allocate_or_evict(0)
        .expect("existing key must reuse cell");
    assert_eq!(rehit.location, loc0);
    assert!(!rehit.created_page);
    assert_eq!(rehit.evicted, None);

    // 满页上限触发 LRU 原地覆写：淘汰 key 1 并直接接管其物理格，页数严格保持 2。
    let evicted = alloc
        .allocate_or_evict(999)
        .expect("full pool must evict LRU victim in place");
    assert!(!evicted.created_page);
    assert_eq!(evicted.evicted, Some(1));
    assert_eq!(evicted.location, expected_victim_loc);
    assert_eq!(alloc.page_count(), 2);
    assert_eq!(alloc.resident_count(), 32);
    assert_eq!(alloc.locate(&1), None);
    assert_eq!(alloc.locate(&999), Some(expected_victim_loc));

    // 2. Large4160：单页容纳 64 格，第 65 格直接 LRU 原地淘汰第 0 格。
    let large_layout = TileAtlasLayout::from_preset(TileAtlasPagePreset::Large4160);
    let mut large_alloc: TileAtlasAllocator<u64> = TileAtlasAllocator::new(large_layout, 1, 5);
    for key in 0..64u64 {
        let out = large_alloc
            .allocate_or_evict(key)
            .expect("4160 page cell must allocate");
        assert_eq!(out.location.page_id, 0);
        assert_eq!(out.location.cell_index, key as u32);
        assert_eq!(out.evicted, None);
    }
    assert_eq!(large_alloc.resident_count(), 64);
    assert_eq!(large_alloc.vram_bytes(), large_layout.page_vram_bytes());

    let large_evict = large_alloc
        .allocate_or_evict(64)
        .expect("65th tile must evict key 0 in place");
    assert!(!large_evict.created_page);
    assert_eq!(large_evict.evicted, Some(0));
    assert_eq!(large_evict.location.page_id, 0);
    assert_eq!(large_evict.location.cell_index, 0);
    assert_eq!(large_alloc.page_count(), 1);
}

#[test]
fn tile_atlas_cold_page_reclamation_and_double_release_safety() {
    let layout = TileAtlasLayout::from_preset(TileAtlasPagePreset::Standard2080);
    let retain_frames = 3u64;
    let mut alloc: TileAtlasAllocator<u64> = TileAtlasAllocator::new(layout, 4, retain_frames);

    // 分配 1 个瓦片后释放，测试重复释放幂等性。
    let out = alloc.allocate_or_evict(10).expect("allocate tile 10");
    let page_id = out.location.page_id;
    assert_eq!(alloc.page_occupied_count(page_id), Some(1));

    assert_eq!(alloc.release(&10), Some(out.location));
    assert_eq!(alloc.release(&10), None);
    assert_eq!(alloc.release(&9999), None);
    assert_eq!(alloc.page_occupied_count(page_id), Some(0));
    assert_eq!(alloc.resident_count(), 0);

    // 未满 retain_frames 帧时冷页保持存活。
    for _ in 0..(retain_frames - 1) {
        let _ = alloc.advance_frame();
        assert!(alloc.reclaim_cold_pages().is_empty());
        assert_eq!(alloc.page_count(), 1);
    }

    // 在回收前重新复用该空页，必须清除空置计时，不再被回收。
    let reused = alloc.allocate_or_evict(20).expect("reuse warm empty page");
    assert!(!reused.created_page);
    assert_eq!(reused.location.page_id, page_id);
    let _ = alloc.advance_frame();
    assert!(alloc.reclaim_cold_pages().is_empty());

    // 再次清空并完整等待 retain_frames 帧：精确触发冷页回收。
    assert!(alloc.release(&20).is_some());
    for step in 1..=retain_frames {
        let _ = alloc.advance_frame();
        let reclaimed = alloc.reclaim_cold_pages();
        if step < retain_frames {
            assert!(reclaimed.is_empty());
            assert_eq!(alloc.page_count(), 1);
        } else {
            assert_eq!(reclaimed, vec![page_id]);
            assert_eq!(alloc.page_count(), 0);
            assert_eq!(alloc.vram_bytes(), 0);
        }
    }

    // 阈值为 0 时，空页在当帧即刻可回收。
    alloc.set_cold_page_retain_frames(0);
    let p_zero = alloc.allocate_or_evict(30).expect("alloc").location.page_id;
    assert!(alloc.release(&30).is_some());
    assert_eq!(alloc.reclaim_cold_pages(), vec![p_zero]);
    assert_eq!(alloc.page_count(), 0);
}

#[test]
fn tile_atlas_halo_uv_inset_precision_prevents_neighbor_bleed() {
    for preset in [
        TileAtlasPagePreset::Standard2080,
        TileAtlasPagePreset::Large4160,
    ] {
        let layout = TileAtlasLayout::from_preset(preset);
        let page_f = layout.page_px() as f32;
        let expected_span = layout.tile_px as f32 / page_f;
        let expected_gap = (layout.halo_px * 2) as f32 / page_f;

        for cell in 0..layout.cells_per_page() {
            let uv = compute_tile_cell_uv(layout, cell).expect("in-range cell UV must exist");
            assert_eq!(layout.cell_uv_bounds(cell), Some(uv));
            let [u0, v0, u1, v1] = uv;

            let (ox, oy) = layout.cell_origin(cell).expect("cell origin must exist");
            let exp_u0 = (ox + layout.halo_px) as f32 / page_f;
            let exp_v0 = (oy + layout.halo_px) as f32 / page_f;
            let exp_u1 = (ox + layout.halo_px + layout.tile_px) as f32 / page_f;
            let exp_v1 = (oy + layout.halo_px + layout.tile_px) as f32 / page_f;

            assert!((u0 - exp_u0).abs() < 1e-6);
            assert!((v0 - exp_v0).abs() < 1e-6);
            assert!((u1 - exp_u1).abs() < 1e-6);
            assert!((v1 - exp_v1).abs() < 1e-6);
            assert!(((u1 - u0) - expected_span).abs() < 1e-6);
            assert!(((v1 - v0) - expected_span).abs() < 1e-6);
            assert!(u0 > 0.0 && v0 > 0.0 && u1 < 1.0 && v1 < 1.0);
        }

        // 相邻格之间水平与垂直隔离带严格等于 2 * halo_px / page_px（8px）。
        let uv_00 = layout.cell_uv_bounds(0).expect("cell 0");
        let uv_10 = layout.cell_uv_bounds(1).expect("cell 1");
        let uv_01 = layout
            .cell_uv_bounds(layout.grid_dim)
            .expect("next row cell");
        assert!(((uv_10[0] - uv_00[2]) - expected_gap).abs() < 1e-6);
        assert!(((uv_01[1] - uv_00[3]) - expected_gap).abs() < 1e-6);

        // 越界格索引与超尺寸局部瓦片必须返回 None。
        assert_eq!(layout.cell_uv_bounds(layout.cells_per_page()), None);
        assert_eq!(
            layout.cell_uv_bounds_subrect(0, layout.tile_px + 1, layout.tile_px),
            None
        );
        assert_eq!(
            layout.cell_uv_bounds_subrect(0, layout.tile_px, layout.tile_px + 1),
            None
        );

        // 边缘局部瓦片（256×128）UV 精确缩放且保留起始 Halo 偏移。
        let sub = layout
            .cell_uv_bounds_subrect(0, 256, 128)
            .expect("valid subrect");
        assert!((sub[0] - layout.halo_px as f32 / page_f).abs() < 1e-6);
        assert!((sub[1] - layout.halo_px as f32 / page_f).abs() < 1e-6);
        assert!(((sub[2] - sub[0]) - 256.0 / page_f).abs() < 1e-6);
        assert!(((sub[3] - sub[1]) - 128.0 / page_f).abs() < 1e-6);
    }
}

#[test]
fn gpu_vram_telemetry_sums_device_local_heaps_and_falls_back_without_budget_ext() {
    let mut props = vk::PhysicalDeviceMemoryProperties {
        memory_heap_count: 3,
        ..Default::default()
    };
    // Heap 0: DEVICE_LOCAL 8 GiB
    props.memory_heaps[0] = vk::MemoryHeap {
        size: 8 * 1024 * 1024 * 1024,
        flags: vk::MemoryHeapFlags::DEVICE_LOCAL,
    };
    // Heap 1: Host RAM 32 GiB（非 DEVICE_LOCAL，绝不能混入 VRAM 统计）
    props.memory_heaps[1] = vk::MemoryHeap {
        size: 32 * 1024 * 1024 * 1024,
        flags: vk::MemoryHeapFlags::empty(),
    };
    // Heap 2: DEVICE_LOCAL BAR 256 MiB
    props.memory_heaps[2] = vk::MemoryHeap {
        size: 256 * 1024 * 1024,
        flags: vk::MemoryHeapFlags::DEVICE_LOCAL,
    };

    let expected_total = 8 * 1024 * 1024 * 1024 + 256 * 1024 * 1024;
    assert_eq!(sum_device_local_heap_bytes(&props), expected_total);

    // 路径 A：启用 VK_EXT_memory_budget 扩展，仅汇总 DEVICE_LOCAL 堆的预算与占用。
    let budgets = [
        7 * 1024 * 1024 * 1024,
        24 * 1024 * 1024 * 1024,
        200 * 1024 * 1024,
    ];
    let usages = [512 * 1024 * 1024, 4 * 1024 * 1024 * 1024, 32 * 1024 * 1024];
    let with_ext = build_gpu_vram_telemetry(&props, Some(&budgets), Some(&usages), 999, 16_384);
    assert!(with_ext.supports_memory_budget_ext);
    assert_eq!(with_ext.device_local_total_bytes, expected_total);
    assert_eq!(
        with_ext.budget_bytes,
        7 * 1024 * 1024 * 1024 + 200 * 1024 * 1024
    );
    assert_eq!(with_ext.usage_bytes, 512 * 1024 * 1024 + 32 * 1024 * 1024);
    assert_eq!(with_ext.max_image_dimension_2d, 16_384);

    // 路径 B：无 VK_EXT_memory_budget 扩展，安全回退为 total 与 tracked_vram_bytes。
    let tracked = 128 * 1024 * 1024;
    let fallback = build_gpu_vram_telemetry(&props, None, None, tracked, 8192);
    assert!(!fallback.supports_memory_budget_ext);
    assert_eq!(fallback.device_local_total_bytes, expected_total);
    assert_eq!(fallback.budget_bytes, expected_total);
    assert_eq!(fallback.usage_bytes, tracked);
    assert_eq!(fallback.max_image_dimension_2d, 8192);

    // 路径 C：仅提供半侧数组或 0 堆场景，安全回退且不 panic。
    let partial = build_gpu_vram_telemetry(&props, Some(&budgets), None, tracked, 4096);
    assert!(!partial.supports_memory_budget_ext);
    assert_eq!(partial.budget_bytes, expected_total);
    assert_eq!(partial.usage_bytes, tracked);

    let zero_props = vk::PhysicalDeviceMemoryProperties::default();
    let zero_fallback = build_gpu_vram_telemetry(&zero_props, None, None, 0, 0);
    assert_eq!(zero_fallback.device_local_total_bytes, 0);
    assert_eq!(zero_fallback.budget_bytes, 0);
    assert_eq!(zero_fallback.usage_bytes, 0);
}

#[test]
fn tile_atlas_thumbnail128_preset_geometry_capacity_and_uv_contract() {
    assert_eq!(
        TileAtlasPagePreset::default(),
        TileAtlasPagePreset::Standard2080
    );
    assert_eq!(THUMBNAIL128_TILE_PX, 128);
    assert_eq!(THUMBNAIL128_HALO_PX, 0);
    assert_eq!(THUMBNAIL128_CELL_PX, 128);
    assert_eq!(THUMBNAIL128_GRID_DIM, 16);

    let layout = TileAtlasLayout::from_preset(TileAtlasPagePreset::Thumbnail128);
    assert_eq!(layout.tile_px, 128);
    assert_eq!(layout.halo_px, 0);
    assert_eq!(layout.cell_px(), 128);
    assert_eq!(layout.grid_dim, 16);
    assert_eq!(layout.cells_per_page(), 256);
    assert_eq!(layout.page_px(), 2048);
    assert_eq!(layout.page_vram_bytes(), 2048 * 2048 * 4);
    assert!(!layout.uses_halo_uv());
    assert!(TileAtlasLayout::from_preset(TileAtlasPagePreset::Standard2080).uses_halo_uv());
    assert!(TileAtlasLayout::from_preset(TileAtlasPagePreset::Large4160).uses_halo_uv());

    let page_f = layout.page_px() as f32;
    let expected_span = 128.0 / page_f;

    for cell in 0..layout.cells_per_page() {
        let [u0, v0, u1, v1] = compute_tile_cell_uv(layout, cell).expect("cell UV must exist");
        assert!(((u1 - u0) - expected_span).abs() < 1e-6);
        assert!(((v1 - v0) - expected_span).abs() < 1e-6);
        assert!(u0 >= 0.0 && v0 >= 0.0 && u1 <= 1.0 && v1 <= 1.0);
    }

    let uv_00 = layout.cell_uv_bounds(0).expect("cell 0");
    let uv_10 = layout.cell_uv_bounds(1).expect("cell 1");
    let uv_01 = layout.cell_uv_bounds(16).expect("cell 16");
    let uv_last = layout.cell_uv_bounds(255).expect("cell 255");
    assert!((uv_00[0] - 0.0).abs() < 1e-6);
    assert!((uv_00[1] - 0.0).abs() < 1e-6);
    assert!((uv_10[0] - uv_00[2]).abs() < 1e-6);
    assert!((uv_01[1] - uv_00[3]).abs() < 1e-6);
    assert!((uv_last[2] - 1.0).abs() < 1e-6);
    assert!((uv_last[3] - 1.0).abs() < 1e-6);
}

#[test]
fn tile_atlas_sampling_filter_bleed_guard_contract() {
    assert_eq!(MIN_LANCZOS3_HALO_PX, 3);

    // 禁止 halo_px < 3 与 halo_uv = true + Lanczos3 越界渗色组合。
    for halo_px in [0u32, 1, 2] {
        let layout = TileAtlasLayout::custom(128, halo_px, 4).expect("valid custom layout");
        let err = layout
            .validate_sampling_filter(true, ExternalTextureFilter::Lanczos3)
            .expect_err("narrow halo with halo_uv=true and Lanczos3 must fail");
        assert!(matches!(err, unbound_gpu::GpuError::InvalidArgument(_)));
        assert!(
            validate_tile_sampling_filter(halo_px, true, ExternalTextureFilter::Lanczos3).is_err()
        );

        // halo_uv = false（片元着色器半纹素内缩钳制）与其它滤波组合必须放行。
        assert!(
            layout
                .validate_sampling_filter(false, ExternalTextureFilter::Lanczos3)
                .is_ok()
        );
        for filter in [
            ExternalTextureFilter::Nearest,
            ExternalTextureFilter::Bilinear,
            ExternalTextureFilter::Trilinear,
            ExternalTextureFilter::Bicubic,
            ExternalTextureFilter::Mitchell,
            ExternalTextureFilter::Lanczos2,
        ] {
            assert!(layout.validate_sampling_filter(true, filter).is_ok());
            assert!(layout.validate_sampling_filter(false, filter).is_ok());
        }
    }

    // halo_px >= 3（含 Standard2080/Large4160 的 4px Halo）放行 Lanczos3 + halo_uv = true。
    for halo_px in [3u32, 4] {
        assert!(
            validate_tile_sampling_filter(halo_px, true, ExternalTextureFilter::Lanczos3).is_ok()
        );
    }
    for preset in [
        TileAtlasPagePreset::Standard2080,
        TileAtlasPagePreset::Large4160,
    ] {
        let layout = TileAtlasLayout::from_preset(preset);
        assert!(
            layout
                .validate_sampling_filter(true, ExternalTextureFilter::Lanczos3)
                .is_ok()
        );
    }
    let thumb = TileAtlasLayout::from_preset(TileAtlasPagePreset::Thumbnail128);
    assert!(
        thumb
            .validate_sampling_filter(true, ExternalTextureFilter::Lanczos3)
            .is_err()
    );
    assert!(
        thumb
            .validate_sampling_filter(thumb.uses_halo_uv(), ExternalTextureFilter::Lanczos3)
            .is_ok()
    );
}

#[test]
fn tile_atlas_page_usage_flags_decouple_storage_bit_for_non_blit_pages() {
    let (u_norm, f_norm) = tile_atlas_page_image_usage(false, false);
    assert_eq!(
        u_norm,
        vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST
    );
    assert_eq!(f_norm, vk::ImageCreateFlags::empty());

    let (u_srgb, f_srgb) = tile_atlas_page_image_usage(true, false);
    assert_eq!(
        u_srgb,
        vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST
    );
    assert_eq!(f_srgb, vk::ImageCreateFlags::empty());

    let (u_blit, f_blit) = tile_atlas_page_image_usage(false, true);
    assert_eq!(
        u_blit,
        vk::ImageUsageFlags::SAMPLED
            | vk::ImageUsageFlags::TRANSFER_DST
            | vk::ImageUsageFlags::STORAGE
    );
    assert_eq!(f_blit, vk::ImageCreateFlags::empty());

    let (u_blit_srgb, f_blit_srgb) = tile_atlas_page_image_usage(true, true);
    assert_eq!(
        u_blit_srgb,
        vk::ImageUsageFlags::SAMPLED
            | vk::ImageUsageFlags::TRANSFER_DST
            | vk::ImageUsageFlags::STORAGE
    );
    assert_eq!(
        f_blit_srgb,
        vk::ImageCreateFlags::MUTABLE_FORMAT | vk::ImageCreateFlags::EXTENDED_USAGE
    );
}

#[test]
fn gpu_tile_atlas_dynamic_format_probe_and_headless_external_blit_degradation() {
    let _guard = unbound_gpu::device::gpu_test_guard();
    let Some(gpu) = unbound_gpu::device::test_device() else {
        return;
    };
    let mut renderer =
        unbound_gpu::Renderer::new(gpu, 256, 256).expect("offscreen renderer creation failed");

    // 动态格式探测：RGBA8 / sRGB / Depth 必须被物理设备报告为可采样（或准确反映硬件能力），UNDEFINED 不可采样。
    let rgba = renderer.probe_external_sampled_format(vk::Format::R8G8B8A8_UNORM);
    assert!(rgba.sampled_image);
    assert!(!rgba.is_depth);
    assert!(!rgba.is_srgb);
    assert_eq!(rgba.aspect_mask(), vk::ImageAspectFlags::COLOR);

    let srgb = renderer.probe_external_sampled_format(vk::Format::R8G8B8A8_SRGB);
    assert!(srgb.sampled_image);
    assert!(!srgb.is_depth);
    assert!(srgb.is_srgb);

    let depth = renderer.probe_external_sampled_format(vk::Format::D32_SFLOAT);
    assert!(depth.is_depth);
    assert_eq!(depth.aspect_mask(), vk::ImageAspectFlags::DEPTH);

    let undef = renderer.probe_external_sampled_format(vk::Format::UNDEFINED);
    assert!(!undef.sampled_image);

    // 1. 普通采样页（默认不附加 STORAGE_BIT）：暴露真实驱动 allocation_bytes，向其发起外部 Blit 必须返回 InvalidArgument。
    let layout = TileAtlasLayout::from_preset(TileAtlasPagePreset::Thumbnail128);
    let _slot0 = renderer
        .create_tile_atlas_page(0, layout, false)
        .expect("Thumbnail128 sampled page creation should succeed");
    let info0 = renderer
        .tile_atlas_page_info(0)
        .expect("page 0 info must exist");
    assert!(!info0.storage_enabled);
    assert!(info0.allocation_bytes >= layout.page_vram_bytes());
    assert_eq!(
        renderer.tile_atlas_page_allocation_bytes(0),
        Some(info0.allocation_bytes)
    );

    let dummy_desc = unbound_gpu::ExternalImageDesc::from_format(
        64,
        64,
        unbound_gpu::ExternalTextureFormat::Rgba8Unorm,
        unbound_gpu::ExternalMemoryHandleKind::OpaqueWin32,
        0x1234,
        64 * 64 * 4,
    )
    .with_heap_cache_key(42);
    let non_blit_err = renderer
        .stage_tile_atlas_cell_blit_from_external(0, 0, dummy_desc)
        .expect_err("external blit on non-STORAGE sampled page must return InvalidArgument");
    assert!(
        matches!(non_blit_err, unbound_gpu::GpuError::InvalidArgument(_)),
        "expected GpuError::InvalidArgument for non-blit page, got {non_blit_err:?}"
    );

    // 2. Blit 目标页（按需启用 STORAGE_BIT）：在无头/非 Win32 环境下调用外部句柄 Blit 应安全降级返回结构化错误而非崩溃。
    let _slot1 = renderer
        .create_tile_atlas_page_with_storage(1, layout, false, true)
        .expect("Thumbnail128 blit page creation should succeed");
    assert_eq!(renderer.tile_atlas_active_page_count(), 2);
    let info1 = renderer
        .tile_atlas_page_info(1)
        .expect("page 1 info must exist");
    assert!(info1.storage_enabled);
    assert!(info1.allocation_bytes >= layout.page_vram_bytes());

    let err = renderer
        .stage_tile_atlas_cell_blit_from_external(1, 0, dummy_desc)
        .expect_err("invalid or unsupported external handle must degrade cleanly with GpuError");
    match err {
        unbound_gpu::GpuError::UnsupportedFeatures(_)
        | unbound_gpu::GpuError::Vulkan(_)
        | unbound_gpu::GpuError::InvalidArgument(_)
        | unbound_gpu::GpuError::Allocation(_) => {}
        other => panic!("unexpected error kind on external blit degradation: {other:?}"),
    }

    assert_eq!(renderer.evict_external_heaps(&[42, 43]), 0);
    renderer.destroy();
}

#[test]
fn gpu_tile_atlas_compute_blit_rgba_and_depth_without_consuming_bindless_slots() {
    use unbound_gpu::data::{
        BlendMode, CLIP_NONE, GpuPayload, GpuPrimitiveInstance, GpuTransform, ImageChannelMask,
        PassLayer, PrimFlags, PrimType, SubElement,
    };
    use unbound_gpu::frame::{Camera, SceneUpload};
    use unbound_math::Color;
    use unbound_theme::Token;

    let _guard = unbound_gpu::device::gpu_test_guard();
    let Some(gpu) = unbound_gpu::device::test_device() else {
        return;
    };
    let mut renderer =
        unbound_gpu::Renderer::new(gpu, 256, 256).expect("offscreen renderer creation failed");
    let mut lut = vec![[0u16; 4]; 512];
    lut[usize::from(Token::SURFACE.raw())] = Color::from_srgb8(10, 10, 14, 255).to_rgba16f();
    renderer.write_theme(&lut).expect("upload theme LUT");

    let layout = TileAtlasLayout::from_preset(TileAtlasPagePreset::Thumbnail128);
    let page_slot = renderer
        .create_tile_atlas_page_with_storage(0, layout, false, true)
        .expect("create Thumbnail128 blit target page");
    let _non_blit_slot = renderer
        .create_tile_atlas_page(1, layout, false)
        .expect("create Thumbnail128 non-blit sampled page");

    let shared_gpu = renderer.shared_gpu();
    let device = &shared_gpu.device;

    // 辅助函数：在当前 GPU 上创建 16×16 源图像并用纯色/深度值初始化至 SHADER_READ_ONLY_OPTIMAL。
    let create_and_clear_src = |format: vk::Format,
                                is_depth: bool|
     -> (vk::Image, vk::DeviceMemory, vk::ImageView) {
        let aspect = if is_depth {
            vk::ImageAspectFlags::DEPTH
        } else {
            vk::ImageAspectFlags::COLOR
        };
        let img_info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D {
                width: 16,
                height: 16,
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);
        // SAFETY: 独立测试图像与内存由本测试完整管理并在结尾释放。
        unsafe {
            let image = device
                .create_image(&img_info, None)
                .expect("create src image");
            let req = device.get_image_memory_requirements(image);
            let mem_type = shared_gpu
                .external_memory_type_index_for_bits(req.memory_type_bits)
                .expect("find memory type");
            let alloc_info = vk::MemoryAllocateInfo::default()
                .allocation_size(req.size)
                .memory_type_index(mem_type);
            let memory = device
                .allocate_memory(&alloc_info, None)
                .expect("alloc src mem");
            device
                .bind_image_memory(image, memory, 0)
                .expect("bind src mem");

            let view_info = vk::ImageViewCreateInfo::default()
                .image(image)
                .view_type(vk::ImageViewType::TYPE_2D)
                .format(format)
                .subresource_range(vk::ImageSubresourceRange {
                    aspect_mask: aspect,
                    base_mip_level: 0,
                    level_count: 1,
                    base_array_layer: 0,
                    layer_count: 1,
                });
            let view = device
                .create_image_view(&view_info, None)
                .expect("create src view");

            let pool_info = vk::CommandPoolCreateInfo::default()
                .queue_family_index(shared_gpu.families.graphics)
                .flags(vk::CommandPoolCreateFlags::TRANSIENT);
            let cmd_pool = device
                .create_command_pool(&pool_info, None)
                .expect("create cmd pool");
            let cmd = device
                .allocate_command_buffers(
                    &vk::CommandBufferAllocateInfo::default()
                        .command_pool(cmd_pool)
                        .level(vk::CommandBufferLevel::PRIMARY)
                        .command_buffer_count(1),
                )
                .expect("alloc cmd")[0];
            device
                .begin_command_buffer(
                    cmd,
                    &vk::CommandBufferBeginInfo::default()
                        .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
                )
                .expect("begin cmd");

            let range = vk::ImageSubresourceRange {
                aspect_mask: aspect,
                base_mip_level: 0,
                level_count: 1,
                base_array_layer: 0,
                layer_count: 1,
            };
            let to_dst = vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::TOP_OF_PIPE)
                .src_access_mask(vk::AccessFlags2::NONE)
                .dst_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .image(image)
                .subresource_range(range);
            device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(std::slice::from_ref(&to_dst)),
            );

            if is_depth {
                let clear_depth = vk::ClearDepthStencilValue {
                    depth: 0.5,
                    stencil: 0,
                };
                device.cmd_clear_depth_stencil_image(
                    cmd,
                    image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &clear_depth,
                    &[range],
                );
            } else {
                let clear_color = vk::ClearColorValue {
                    float32: [0.85, 0.25, 0.15, 1.0],
                };
                device.cmd_clear_color_image(
                    cmd,
                    image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &clear_color,
                    &[range],
                );
            }

            let to_read = vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                .image(image)
                .subresource_range(range);
            device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default()
                    .image_memory_barriers(std::slice::from_ref(&to_read)),
            );

            device.end_command_buffer(cmd).expect("end cmd");
            let cmd_info = vk::CommandBufferSubmitInfo::default().command_buffer(cmd);
            let submit =
                vk::SubmitInfo2::default().command_buffer_infos(std::slice::from_ref(&cmd_info));
            shared_gpu
                .submit_graphics_queue2(&[submit], vk::Fence::null())
                .expect("submit clear");
            shared_gpu.wait_graphics_queue_idle();
            device.destroy_command_pool(cmd_pool, None);

            (image, memory, view)
        }
    };

    let (rgba_img, rgba_mem, rgba_view) = create_and_clear_src(vk::Format::R8G8B8A8_UNORM, false);
    let depth_support = renderer.probe_external_sampled_format(vk::Format::D32_SFLOAT);
    let depth_src = if depth_support.sampled_image {
        Some(create_and_clear_src(vk::Format::D32_SFLOAT, true))
    } else {
        None
    };

    // 向非 Blit 普通采样页（page 1）提交 borrowed image Compute Blit 必须返回结构化 InvalidArgument。
    let non_blit_err = renderer
        .stage_tile_atlas_cell_blit_from_borrowed_image(
            1,
            0,
            rgba_img,
            rgba_view,
            vk::Format::R8G8B8A8_UNORM,
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
        )
        .expect_err("borrowed compute blit onto non-STORAGE page must fail");
    assert!(matches!(
        non_blit_err,
        unbound_gpu::GpuError::InvalidArgument(_)
    ));

    // 批量暂存 GPU-to-GPU 采样写入：cell 0 = RGBA8，cell 1 = Depth（若设备支持 D32_SFLOAT 采样）。
    renderer
        .stage_tile_atlas_cell_blit_from_borrowed_image(
            0,
            0,
            rgba_img,
            rgba_view,
            vk::Format::R8G8B8A8_UNORM,
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
        )
        .expect("stage RGBA8 compute blit");
    if let Some((d_img, _, d_view)) = depth_src {
        renderer
            .stage_tile_atlas_cell_blit_from_borrowed_image(
                0,
                1,
                d_img,
                d_view,
                vk::Format::D32_SFLOAT,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            )
            .expect("stage Depth compute blit");
    }

    let sample_cell =
        |renderer: &mut unbound_gpu::Renderer, cell: u32, generation: u64| -> [u8; 4] {
            let [u0, v0, u1, v1] = layout.cell_uv_bounds(cell).expect("cell UV");
            let payload =
                GpuPayload::image_with_channel([u0, v0], [u1, v1], ImageChannelMask::Rgba, true);
            let prim = GpuPrimitiveInstance {
                chunk_id: [0, 0],
                local_pos: [32.0, 32.0],
                size: [192.0, 192.0],
                corner_radii: [0, 0, 0, 0],
                border_width: 0,
                shadow_blur: 0,
                transform_idx: 0,
                clip_idx: CLIP_NONE,
                fill_token_or_uv: u32::from(Token::NONE.raw()),
                border_token_or_tex: page_slot,
                prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                    PrimType::Image,
                    BlendMode::Normal,
                    PrimFlags::with_sub(SubElement::Content, PrimFlags::EMPTY).bits(),
                ),
                z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(1, 1.0),
                extra_payload_idx: 0,
            };
            let scene = SceneUpload {
                primitives: &[prim],
                transforms: &[GpuTransform::IDENTITY],
                clips: &[],
                payloads: &[payload],
                generation,
                camera: Camera::ui((256.0, 256.0), 1.0),
                key_prefix: (PassLayer::Ui as u64) << 56,
                dirty_ranges: &[],
                aux_changed: false,
                backdrops: &[],
                canvas_camera: None,
                canvas_primitive_count: 0,
            };
            renderer
                .render(&scene)
                .expect("render blitted tile atlas cell");
            let pixels = renderer.read_pixels().expect("read pixels");
            let idx = ((128 * 256 + 128) * 4) as usize;
            [
                pixels[idx + 2],
                pixels[idx + 1],
                pixels[idx],
                pixels[idx + 3],
            ]
        };

    let rgba_px = sample_cell(&mut renderer, 0, 1);
    assert!(
        rgba_px[0] > 180 && rgba_px[1] < 110 && rgba_px[2] < 90 && rgba_px[3] == 255,
        "expected warm red-orange from RGBA8 compute blit, got {rgba_px:?}"
    );

    if depth_src.is_some() {
        let depth_px = sample_cell(&mut renderer, 1, 2);
        assert!(
            depth_px[0] > 90
                && depth_px[0] < 170
                && depth_px[0].abs_diff(depth_px[1]) <= 4
                && depth_px[1].abs_diff(depth_px[2]) <= 4
                && depth_px[3] == 255,
            "expected mid-gray from D32_SFLOAT depth=0.5 compute blit, got {depth_px:?}"
        );
    }

    shared_gpu.wait_idle();
    // SAFETY: 设备已空闲，安全销毁测试借用的源图像句柄。
    unsafe {
        device.destroy_image_view(rgba_view, None);
        device.destroy_image(rgba_img, None);
        device.free_memory(rgba_mem, None);
        if let Some((d_img, d_mem, d_view)) = depth_src {
            device.destroy_image_view(d_view, None);
            device.destroy_image(d_img, None);
            device.free_memory(d_mem, None);
        }
    }
    renderer.destroy();
}

#[test]
fn tile_atlas_nonsquare_compute_blit_preserves_subrect_halo_and_srgb() {
    use unbound_gpu::data::{
        BlendMode, CLIP_NONE, GpuPayload, GpuPrimitiveInstance, GpuTransform, ImageChannelMask,
        PassLayer, PrimFlags, PrimType, SubElement,
    };
    use unbound_gpu::frame::{Camera, SceneUpload};
    use unbound_math::Color;
    use unbound_theme::Token;

    let _guard = unbound_gpu::device::gpu_test_guard();
    let Some(gpu) = unbound_gpu::device::test_device() else {
        return;
    };
    let mut renderer =
        unbound_gpu::Renderer::new(gpu, 256, 256).expect("offscreen renderer creation failed");
    let mut lut = vec![[0u16; 4]; 512];
    lut[usize::from(Token::SURFACE.raw())] = Color::from_srgb8(10, 10, 14, 255).to_rgba16f();
    renderer.write_theme(&lut).expect("upload theme LUT");

    let layout = TileAtlasLayout::from_preset(TileAtlasPagePreset::Thumbnail128);
    let unorm_slot = renderer
        .create_tile_atlas_page_with_storage(0, layout, false, true)
        .expect("create UNORM Thumbnail128 blit page");
    let srgb_slot = renderer
        .create_tile_atlas_page_with_storage(1, layout, true, true)
        .expect("create SRGB Thumbnail128 blit page");

    let shared_gpu = renderer.shared_gpu();
    let device = &shared_gpu.device;

    // 辅助函数：创建并上传指定像素的 676×208 源图像至 SHADER_READ_ONLY_OPTIMAL。
    let create_and_upload_src = |width: u32,
                                 height: u32,
                                 format: vk::Format,
                                 pixels: &[u8]|
     -> (vk::Image, vk::DeviceMemory, vk::ImageView) {
        let img_info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D {
                width,
                height,
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);

        // SAFETY: 独立测试图像、暂存缓冲与显存由本测试完整管理并在结尾释放。
        unsafe {
            let image = device
                .create_image(&img_info, None)
                .expect("create src image");
            let img_req = device.get_image_memory_requirements(image);
            let img_mem_type = shared_gpu
                .external_memory_type_index_for_bits(img_req.memory_type_bits)
                .expect("find image memory type");
            let img_mem = device
                .allocate_memory(
                    &vk::MemoryAllocateInfo::default()
                        .allocation_size(img_req.size)
                        .memory_type_index(img_mem_type),
                    None,
                )
                .expect("alloc src image mem");
            device
                .bind_image_memory(image, img_mem, 0)
                .expect("bind src image mem");
            let view = device
                .create_image_view(
                    &vk::ImageViewCreateInfo::default()
                        .image(image)
                        .view_type(vk::ImageViewType::TYPE_2D)
                        .format(format)
                        .subresource_range(vk::ImageSubresourceRange {
                            aspect_mask: vk::ImageAspectFlags::COLOR,
                            base_mip_level: 0,
                            level_count: 1,
                            base_array_layer: 0,
                            layer_count: 1,
                        }),
                    None,
                )
                .expect("create src image view");

            let buf_size = pixels.len() as u64;
            let staging_buf = device
                .create_buffer(
                    &vk::BufferCreateInfo::default()
                        .size(buf_size)
                        .usage(vk::BufferUsageFlags::TRANSFER_SRC)
                        .sharing_mode(vk::SharingMode::EXCLUSIVE),
                    None,
                )
                .expect("create staging buffer");
            let buf_req = device.get_buffer_memory_requirements(staging_buf);
            let buf_mem_type = shared_gpu
                .memory_type_index_for_bits(
                    buf_req.memory_type_bits,
                    unbound_gpu::device::MemoryKind::HostVisible,
                )
                .expect("find host-visible memory type");
            let staging_mem = device
                .allocate_memory(
                    &vk::MemoryAllocateInfo::default()
                        .allocation_size(buf_req.size)
                        .memory_type_index(buf_mem_type),
                    None,
                )
                .expect("alloc staging mem");
            device
                .bind_buffer_memory(staging_buf, staging_mem, 0)
                .expect("bind staging mem");
            let mapped = device
                .map_memory(staging_mem, 0, buf_size, vk::MemoryMapFlags::empty())
                .expect("map staging mem")
                .cast::<u8>();
            std::ptr::copy_nonoverlapping(pixels.as_ptr(), mapped, pixels.len());
            device.unmap_memory(staging_mem);

            let cmd_pool = device
                .create_command_pool(
                    &vk::CommandPoolCreateInfo::default()
                        .queue_family_index(shared_gpu.families.graphics)
                        .flags(vk::CommandPoolCreateFlags::TRANSIENT),
                    None,
                )
                .expect("create cmd pool");
            let cmd = device
                .allocate_command_buffers(
                    &vk::CommandBufferAllocateInfo::default()
                        .command_pool(cmd_pool)
                        .level(vk::CommandBufferLevel::PRIMARY)
                        .command_buffer_count(1),
                )
                .expect("alloc cmd")[0];
            device
                .begin_command_buffer(
                    cmd,
                    &vk::CommandBufferBeginInfo::default()
                        .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
                )
                .expect("begin cmd");

            let range = vk::ImageSubresourceRange {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                base_mip_level: 0,
                level_count: 1,
                base_array_layer: 0,
                layer_count: 1,
            };
            let to_dst = vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::TOP_OF_PIPE)
                .src_access_mask(vk::AccessFlags2::NONE)
                .dst_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .image(image)
                .subresource_range(range);
            device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(std::slice::from_ref(&to_dst)),
            );

            let copy_region = vk::BufferImageCopy::default()
                .image_subresource(vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                })
                .image_extent(vk::Extent3D {
                    width,
                    height,
                    depth: 1,
                });
            device.cmd_copy_buffer_to_image(
                cmd,
                staging_buf,
                image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                std::slice::from_ref(&copy_region),
            );

            let to_read = vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                .image(image)
                .subresource_range(range);
            device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default()
                    .image_memory_barriers(std::slice::from_ref(&to_read)),
            );

            device.end_command_buffer(cmd).expect("end cmd");
            let cmd_info = vk::CommandBufferSubmitInfo::default().command_buffer(cmd);
            let submit =
                vk::SubmitInfo2::default().command_buffer_infos(std::slice::from_ref(&cmd_info));
            shared_gpu
                .submit_graphics_queue2(&[submit], vk::Fence::null())
                .expect("submit upload");
            shared_gpu.wait_graphics_queue_idle();
            device.destroy_command_pool(cmd_pool, None);
            device.destroy_buffer(staging_buf, None);
            device.free_memory(staging_mem, None);

            (image, img_mem, view)
        }
    };

    const SRC_W: u32 = 676;
    const SRC_H: u32 = 208;
    const CONTENT_W: u32 = 128;
    const CONTENT_H: u32 = 39;

    // 四象限色块（红/绿/蓝/黄）：若误拉伸到整格再按 [0..128, 0..39] 裁切，底半蓝/黄将完全丢失。
    let mut quad_pixels = vec![0u8; (SRC_W * SRC_H * 4) as usize];
    for y in 0..SRC_H {
        for x in 0..SRC_W {
            let color = match (x >= SRC_W / 2, y >= SRC_H / 2) {
                (false, false) => [220u8, 40, 40, 255],
                (true, false) => [40, 220, 40, 255],
                (false, true) => [40, 80, 220, 255],
                (true, true) => [220, 220, 40, 255],
            };
            let off = ((y * SRC_W + x) * 4) as usize;
            quad_pixels[off..off + 4].copy_from_slice(&color);
        }
    }
    let srgb_mid_gray = [128u8, 128, 128, 255].repeat((SRC_W * SRC_H) as usize);

    let (quad_img, quad_mem, quad_view) =
        create_and_upload_src(SRC_W, SRC_H, vk::Format::R8G8B8A8_UNORM, &quad_pixels);
    let (srgb_img, srgb_mem, srgb_view) =
        create_and_upload_src(SRC_W, SRC_H, vk::Format::R8G8B8A8_SRGB, &srgb_mid_gray);

    // page 0 (UNORM), cell 0: 四象限非正方形 676×208 -> 128×39。
    renderer
        .stage_tile_atlas_cell_blit_from_borrowed_image_with_content_size(
            0,
            0,
            CONTENT_W,
            CONTENT_H,
            quad_img,
            quad_view,
            vk::Format::R8G8B8A8_UNORM,
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
        )
        .expect("stage non-square quad blit");
    // page 0 (UNORM), cell 1: sRGB 中灰 128 -> UNORM 页。
    renderer
        .stage_tile_atlas_cell_blit_from_borrowed_image_with_content_size(
            0,
            1,
            CONTENT_W,
            CONTENT_H,
            srgb_img,
            srgb_view,
            vk::Format::R8G8B8A8_SRGB,
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
        )
        .expect("stage sRGB->UNORM mid-gray blit");
    // page 1 (SRGB), cell 0: sRGB 中灰 128 -> SRGB 页（UNORM storage_view）。
    renderer
        .stage_tile_atlas_cell_blit_from_borrowed_image_with_content_size(
            1,
            0,
            CONTENT_W,
            CONTENT_H,
            srgb_img,
            srgb_view,
            vk::Format::R8G8B8A8_SRGB,
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
        )
        .expect("stage sRGB->SRGB mid-gray blit");

    let render_uv_quad = |renderer: &mut unbound_gpu::Renderer,
                          slot: u32,
                          uv_bounds: [f32; 4],
                          quad_size: [f32; 2],
                          linear_source: bool,
                          generation: u64|
     -> Vec<u8> {
        let [u0, v0, u1, v1] = uv_bounds;
        let payload =
            GpuPayload::image_with_channel([u0, v0], [u1, v1], ImageChannelMask::Rgba, true)
                .with_image_linear_source(linear_source);
        let prim = GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [0.0, 0.0],
            size: quad_size,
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
            extra_payload_idx: 0,
        };
        let scene = SceneUpload {
            primitives: &[prim],
            transforms: &[GpuTransform::IDENTITY],
            clips: &[],
            payloads: &[payload],
            generation,
            camera: Camera::ui((256.0, 256.0), 1.0),
            key_prefix: (PassLayer::Ui as u64) << 56,
            dirty_ranges: &[],
            aux_changed: false,
            backdrops: &[],
            canvas_camera: None,
            canvas_primitive_count: 0,
        };
        renderer
            .render(&scene)
            .expect("render non-square blitted tile cell");
        renderer.read_pixels().expect("read pixels")
    };
    let read_rgb = |pixels: &[u8], x: u32, y: u32| -> [u8; 4] {
        let idx = ((y * 256 + x) * 4) as usize;
        [
            pixels[idx + 2],
            pixels[idx + 1],
            pixels[idx],
            pixels[idx + 3],
        ]
    };

    // 1. 断言子矩形 [0..128, 0..39] 完整包含四象限（无上半裁剪 / 无比例失真）。
    let subrect_uv = layout
        .cell_uv_bounds_subrect(0, CONTENT_W, CONTENT_H)
        .expect("subrect UV");
    let quad_px = render_uv_quad(
        &mut renderer,
        unorm_slot,
        subrect_uv,
        [256.0, 78.0],
        false,
        1,
    );
    let tl = read_rgb(&quad_px, 64, 20);
    let tr = read_rgb(&quad_px, 192, 20);
    let bl = read_rgb(&quad_px, 64, 58);
    let br = read_rgb(&quad_px, 192, 58);
    assert!(
        tl[0] > 180 && tl[1] < 100 && tl[2] < 100,
        "expected red top-left quadrant, got {tl:?}"
    );
    assert!(
        tr[1] > 180 && tr[0] < 100 && tr[2] < 100,
        "expected green top-right quadrant, got {tr:?}"
    );
    assert!(
        bl[2] > 180 && bl[0] < 100 && bl[1] < 130,
        "expected blue bottom-left quadrant (no bottom crop), got {bl:?}"
    );
    assert!(
        br[0] > 180 && br[1] > 180 && br[2] < 100,
        "expected yellow bottom-right quadrant (no bottom crop), got {br:?}"
    );

    // 2. 断言整格 [0..128, 39..128] 底部空白区域均钳边复制末行（蓝/黄），防渗色 Halo 生效。
    let full_uv = layout.cell_uv_bounds(0).expect("full cell UV");
    let halo_px = render_uv_quad(&mut renderer, unorm_slot, full_uv, [256.0, 256.0], false, 2);
    let pad_bl = read_rgb(&halo_px, 64, 200);
    let pad_br = read_rgb(&halo_px, 192, 200);
    assert!(
        pad_bl[2] > 180 && pad_bl[0] < 100 && pad_bl[1] < 130,
        "expected bottom-left padding/halo clamped to blue, got {pad_bl:?}"
    );
    assert!(
        pad_br[0] > 180 && pad_br[1] > 180 && pad_br[2] < 100,
        "expected bottom-right padding/halo clamped to yellow, got {pad_br:?}"
    );

    // 3. 断言 sRGB 中灰 128 经 UNORM 页与 SRGB 页 Blit 后均无双重编码或欠编码。
    let unorm_srgb_uv = layout
        .cell_uv_bounds_subrect(1, CONTENT_W, CONTENT_H)
        .expect("UNORM cell 1 subrect UV");
    let unorm_srgb_px = render_uv_quad(
        &mut renderer,
        unorm_slot,
        unorm_srgb_uv,
        [128.0, 39.0],
        false,
        3,
    );
    let unorm_gray = read_rgb(&unorm_srgb_px, 64, 20);
    assert!(
        (110..=146).contains(&unorm_gray[0])
            && (110..=146).contains(&unorm_gray[1])
            && (110..=146).contains(&unorm_gray[2])
            && unorm_gray[3] == 255,
        "expected sRGB->UNORM mid-gray ~128 without double encoding, got {unorm_gray:?}"
    );

    let srgb_page_uv = layout
        .cell_uv_bounds_subrect(0, CONTENT_W, CONTENT_H)
        .expect("SRGB cell 0 subrect UV");
    let srgb_page_px = render_uv_quad(
        &mut renderer,
        srgb_slot,
        srgb_page_uv,
        [128.0, 39.0],
        true,
        4,
    );
    let srgb_gray = read_rgb(&srgb_page_px, 64, 20);
    assert!(
        (110..=146).contains(&srgb_gray[0])
            && (110..=146).contains(&srgb_gray[1])
            && (110..=146).contains(&srgb_gray[2])
            && srgb_gray[3] == 255,
        "expected sRGB->SRGB mid-gray ~128 without double encoding, got {srgb_gray:?}"
    );

    shared_gpu.wait_idle();
    // SAFETY: 设备已空闲，安全销毁测试借用的源图像句柄。
    unsafe {
        device.destroy_image_view(quad_view, None);
        device.destroy_image(quad_img, None);
        device.free_memory(quad_mem, None);
        device.destroy_image_view(srgb_view, None);
        device.destroy_image(srgb_img, None);
        device.free_memory(srgb_mem, None);
    }
    renderer.destroy();
}
