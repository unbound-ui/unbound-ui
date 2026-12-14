//! 硬件与渲染资源遥测快照契约回归测试（#642）。
//!
//! 覆盖以下公开契约与边界路径：
//! 1. 宿主机物理内存、当前进程常驻集（RSS）与逻辑 CPU 核心数探针及 `/proc` 解析回退；
//! 2. `VK_EXT_memory_budget` 可选设备扩展注册与无 GPU 时的安全零值回退；
//! 3. `ResourceTelemetrySampler` 低频心跳节流缓存 vs `sample_now_at` 零缓存即时采样、缓存失效与零间隔边界；
//! 4. Bindless 外部纹理槽位水位增减、越界/重复释放零下溢，以及 `AssetHub` + `TileAtlasPool` 显存汇总。

use std::cell::Cell;
use std::time::{Duration, Instant};

use unbound_app::{
    AssetHub, DEFAULT_TELEMETRY_SAMPLE_INTERVAL, GpuVramTelemetry, HostMemoryTelemetry,
    ResourceTelemetryInput, ResourceTelemetrySampler, ResourceTelemetrySnapshot, TileAtlasPool,
};
use unbound_gpu::device::is_optional_device_extension;
use unbound_gpu::pipeline::{
    EXTERNAL_TEXTURE_BASE, EXTERNAL_TEXTURE_SLOTS, ExternalTextureSlots, MAX_RGBA_BINDLESS_SLOTS,
};
use unbound_gpu::tile_atlas::TileAtlasPagePreset;
use unbound_platform::{parse_proc_meminfo, parse_proc_status_vm_rss, query_host_memory_telemetry};

#[test]
fn host_memory_telemetry_probe_reports_sane_values_without_panic() {
    let probe_a = query_host_memory_telemetry();
    let probe_b = HostMemoryTelemetry::sample();

    assert!(
        probe_a.logical_cpu_cores >= 1,
        "logical CPU core count must be at least 1"
    );
    assert_eq!(probe_a.logical_cpu_cores, probe_b.logical_cpu_cores);

    #[cfg(any(target_os = "linux", windows))]
    {
        assert!(
            probe_a.total_physical_bytes > 0,
            "total physical memory must be positive on Linux/Windows"
        );
        assert!(
            probe_a.available_physical_bytes <= probe_a.total_physical_bytes,
            "available memory ({}) must not exceed total physical memory ({})",
            probe_a.available_physical_bytes,
            probe_a.total_physical_bytes
        );
        assert!(
            probe_a.process_rss_bytes > 0,
            "current process RSS must be positive on Linux/Windows"
        );
    }
}

#[test]
fn proc_meminfo_parser_handles_available_fallback_units_and_malformed_inputs() {
    // 正常输入：优先取 MemAvailable 而非 MemFree。
    let normal = "\
MemTotal:       16384000 kB
MemFree:         2000000 kB
MemAvailable:    8192000 kB
Buffers:          512000 kB
";
    assert_eq!(
        parse_proc_meminfo(normal),
        (16_384_000 * 1024, 8_192_000 * 1024)
    );

    // 旧内核回退：缺少 MemAvailable 时退回 MemFree。
    let legacy = "\
MemTotal:       8192 MB
MemFree:        1024 MiB
";
    assert_eq!(
        parse_proc_meminfo(legacy),
        (8192 * 1024 * 1024, 1024 * 1024 * 1024)
    );

    // 单位换算与防溢出饱和：B / GiB / 极大值。
    let units = "\
MemTotal:       16 GiB
MemAvailable:   4096 B
";
    assert_eq!(parse_proc_meminfo(units), (16 * 1024 * 1024 * 1024, 4096));

    let overflow = "\
MemTotal:       18446744073709551615 GiB
MemAvailable:   18446744073709551615 kB
";
    assert_eq!(parse_proc_meminfo(overflow), (u64::MAX, u64::MAX));

    // 空输入与损坏格式：安全回退为 0，绝不 panic。
    assert_eq!(parse_proc_meminfo(""), (0, 0));
    assert_eq!(
        parse_proc_meminfo("MemTotal: not_a_number kB\nMemAvailable:\n"),
        (0, 0)
    );
}

#[test]
fn proc_status_vm_rss_parser_handles_valid_missing_and_malformed_inputs() {
    let status = "\
Name:\tunbound-test
State:\tR (running)
VmPeak:\t  500000 kB
VmRSS:\t  123456 kB
Threads:\t4
";
    assert_eq!(parse_proc_status_vm_rss(status), 123_456 * 1024);

    assert_eq!(
        parse_proc_status_vm_rss("VmRSS: 256 MiB\n"),
        256 * 1024 * 1024
    );
    assert_eq!(parse_proc_status_vm_rss("Name: only_header\n"), 0);
    assert_eq!(parse_proc_status_vm_rss("VmRSS: invalid kB\n"), 0);
    assert_eq!(parse_proc_status_vm_rss(""), 0);
}

#[test]
fn memory_budget_extension_is_registered_as_optional_device_extension() {
    assert!(
        is_optional_device_extension("VK_EXT_memory_budget"),
        "VK_EXT_memory_budget must be optional so unsupported drivers degrade safely"
    );
}

#[test]
fn snapshot_empty_and_from_parts_enforce_default_bindless_capacity() {
    let t0 = Instant::now();
    let empty = ResourceTelemetrySnapshot::empty(t0);
    assert_eq!(empty.host, HostMemoryTelemetry::default());
    assert_eq!(empty.gpu, GpuVramTelemetry::default());
    assert_eq!(empty.external_slots_used, 0);
    assert_eq!(empty.external_slots_capacity, EXTERNAL_TEXTURE_SLOTS);
    assert_eq!(empty.external_slots_capacity, 512);
    assert_eq!(empty.rgba_atlas_pages, 0);
    assert_eq!(empty.bc7_vram_bytes, 0);
    assert_eq!(empty.bc7_active_pages, 0);
    assert_eq!(empty.tile_atlas_vram_bytes, 0);
    assert_eq!(empty.staging_buffer_bytes, 0);
    assert_eq!(empty.sampled_at, t0);

    // external_slots_capacity == 0 时自动回退为默认 512。
    let input_zero_cap = ResourceTelemetryInput {
        external_slots_used: 17,
        external_slots_capacity: 0,
        rgba_atlas_pages: 3,
        bc7_vram_bytes: 4 * 1024 * 1024,
        bc7_active_pages: 2,
        tile_atlas_vram_bytes: 16 * 1024 * 1024,
        ..Default::default()
    };
    let snap_default =
        ResourceTelemetrySnapshot::from_parts(HostMemoryTelemetry::default(), input_zero_cap, t0);
    assert_eq!(snap_default.external_slots_capacity, EXTERNAL_TEXTURE_SLOTS);
    assert_eq!(snap_default.external_slots_used, 17);
    assert_eq!(snap_default.rgba_atlas_pages, 3);
    assert_eq!(snap_default.bc7_vram_bytes, 4 * 1024 * 1024);
    assert_eq!(snap_default.bc7_active_pages, 2);
    assert_eq!(snap_default.tile_atlas_vram_bytes, 16 * 1024 * 1024);

    // 非零容量原样保留。
    let input_custom_cap = ResourceTelemetryInput {
        external_slots_capacity: 1024,
        ..input_zero_cap
    };
    let snap_custom =
        ResourceTelemetrySnapshot::from_parts(HostMemoryTelemetry::default(), input_custom_cap, t0);
    assert_eq!(snap_custom.external_slots_capacity, 1024);
}

#[test]
fn sampler_throttled_heartbeat_cache_vs_immediate_sample_is_deterministic() {
    let mut sampler = ResourceTelemetrySampler::new();
    assert_eq!(sampler.interval(), DEFAULT_TELEMETRY_SAMPLE_INTERVAL);
    assert!(
        sampler.interval() >= Duration::from_secs(1)
            && sampler.interval() <= Duration::from_secs(2),
        "default telemetry interval must lie in 1..=2 seconds"
    );
    assert!(sampler.cached().is_none());

    let t0 = Instant::now();
    let calls = Cell::new(0u32);

    let make_sample = |slots_used: u32, tile_vram: u64| {
        calls.set(calls.get() + 1);
        (
            HostMemoryTelemetry {
                total_physical_bytes: 32 * 1024 * 1024 * 1024,
                available_physical_bytes: 16 * 1024 * 1024 * 1024,
                process_rss_bytes: 256 * 1024 * 1024,
                logical_cpu_cores: 16,
            },
            ResourceTelemetryInput {
                gpu: GpuVramTelemetry {
                    device_local_total_bytes: 8 * 1024 * 1024 * 1024,
                    budget_bytes: 7 * 1024 * 1024 * 1024,
                    usage_bytes: 512 * 1024 * 1024,
                    supports_memory_budget_ext: true,
                    max_image_dimension_2d: 16_384,
                    is_software_rasterizer: false,
                    availability: unbound_gpu::VramBudgetAvailability::Available,
                },
                external_slots_used: slots_used,
                external_slots_capacity: EXTERNAL_TEXTURE_SLOTS,
                rgba_atlas_pages: 2,
                bc7_vram_bytes: 8 * 1024 * 1024,
                bc7_active_pages: 1,
                tile_atlas_vram_bytes: tile_vram,
                staging_buffer_bytes: 12 * 1024 * 1024,
            },
        )
    };

    // 首次采样：执行闭包并写入缓存。
    let s1 = sampler.sample_throttled_at(t0, || make_sample(10, 100));
    assert_eq!(calls.get(), 1);
    assert_eq!(s1.external_slots_used, 10);
    assert_eq!(s1.tile_atlas_vram_bytes, 100);
    assert_eq!(sampler.cached(), Some(&s1));

    // 窗口内（1499ms < 1500ms）：命中缓存，不调用闭包。
    let s2 = sampler.sample_throttled_at(t0 + Duration::from_millis(1499), || make_sample(99, 999));
    assert_eq!(calls.get(), 1);
    assert_eq!(s2, s1);

    // 精确达到窗口边界（1500ms）：触发重新采样并更新缓存。
    let t_boundary = t0 + DEFAULT_TELEMETRY_SAMPLE_INTERVAL;
    let s3 = sampler.sample_throttled_at(t_boundary, || make_sample(24, 2048));
    assert_eq!(calls.get(), 2);
    assert_eq!(s3.external_slots_used, 24);
    assert_eq!(s3.tile_atlas_vram_bytes, 2048);
    assert_eq!(s3.sampled_at, t_boundary);

    // 零缓存即时采样：无视节流窗口立即采样并刷新缓存。
    let t_now = t_boundary + Duration::from_millis(1);
    let s4 = sampler.sample_now_at(t_now, || make_sample(42, 4096));
    assert_eq!(calls.get(), 3);
    assert_eq!(s4.external_slots_used, 42);
    assert_eq!(s4.tile_atlas_vram_bytes, 4096);
    assert_eq!(sampler.cached(), Some(&s4));

    // 手动清空缓存：窗口内下一次 sample_throttled_at 也必须重新采样。
    sampler.invalidate_cache();
    assert!(sampler.cached().is_none());
    let s5 =
        sampler.sample_throttled_at(t_now + Duration::from_millis(5), || make_sample(55, 8192));
    assert_eq!(calls.get(), 4);
    assert_eq!(s5.external_slots_used, 55);

    // 节流间隔设为 0：每次节流采样都退化为即时采样。
    sampler.set_interval(Duration::ZERO);
    let s6 =
        sampler.sample_throttled_at(t_now + Duration::from_millis(5), || make_sample(56, 8192));
    assert_eq!(calls.get(), 5);
    assert_eq!(s6.external_slots_used, 56);
}

#[test]
fn bindless_slot_watermark_never_underflows_and_integrates_with_headless_collect() {
    let mut slots = ExternalTextureSlots::new();
    assert_eq!(slots.used(), 0);

    // 空池上释放越界槽位与未分配槽位，水位严格保持为 0（无下溢）。
    assert!(!slots.release(0));
    assert!(!slots.release(EXTERNAL_TEXTURE_BASE - 1));
    assert!(!slots.release(EXTERNAL_TEXTURE_BASE));
    assert!(!slots.release(MAX_RGBA_BINDLESS_SLOTS));
    assert!(!slots.release(u32::MAX));
    assert_eq!(slots.used(), 0);

    let s0 = slots.allocate().expect("first slot must succeed");
    let s1 = slots.allocate().expect("second slot must succeed");
    assert_eq!(slots.used(), 2);

    assert!(slots.release(s0));
    assert_eq!(slots.used(), 1);
    // 重复释放同一槽位返回 false，不得二次扣减。
    assert!(!slots.release(s0));
    assert_eq!(slots.used(), 1);

    // 联动 AssetHub 与 TileAtlasPool 的无头采样路径。
    let assets = AssetHub::new();
    let mut tile_pool = TileAtlasPool::new(TileAtlasPagePreset::Standard2080);
    let cell_bytes = vec![0xAAu8; tile_pool.layout().cell_byte_len()];
    let _tile = tile_pool
        .upload_tile(cell_bytes)
        .expect("headless tile upload must succeed");
    assert_eq!(tile_pool.page_count(), 1);
    assert_eq!(tile_pool.vram_bytes(), tile_pool.layout().page_vram_bytes());

    let input =
        ResourceTelemetryInput::collect(&assets, None, slots.used(), tile_pool.vram_bytes());
    assert_eq!(input.gpu, GpuVramTelemetry::default());
    assert_eq!(input.external_slots_used, 1);
    assert_eq!(input.external_slots_capacity, EXTERNAL_TEXTURE_SLOTS);
    assert_eq!(input.tile_atlas_vram_bytes, tile_pool.vram_bytes());

    let mut sampler = ResourceTelemetrySampler::new();
    let snap = sampler.sample_now(&assets, None, slots.used(), tile_pool.vram_bytes());
    assert_eq!(snap.external_slots_used, 1);
    assert_eq!(snap.external_slots_capacity, 512);
    assert_eq!(snap.tile_atlas_vram_bytes, tile_pool.vram_bytes());

    assert!(slots.release(s1));
    assert!(!slots.release(s1));
    assert_eq!(slots.used(), 0);
}

#[test]
fn tile_atlas_telemetry_tracks_driver_allocation_bytes_and_falls_back_when_uncommitted() {
    let assets = AssetHub::new();
    let mut tile_pool = TileAtlasPool::new(TileAtlasPagePreset::Thumbnail128);
    tile_pool.set_gpu_backed(true);
    let logical_bytes = tile_pool.layout().page_vram_bytes();
    assert_eq!(logical_bytes, 2048 * 2048 * 4);

    let cell_bytes = vec![0xBBu8; tile_pool.layout().cell_byte_len()];
    let _tile = tile_pool
        .upload_tile(cell_bytes)
        .expect("thumbnail tile upload must succeed");
    // 未回写驱动真实分配字节前，遥测汇总安全回退为逻辑页字节。
    assert_eq!(tile_pool.vram_bytes(), logical_bytes);

    // 模拟驱动硬件对齐实际分配字节大于逻辑公式字节，遥测快照必须如实反映真实显存。
    let driver_bytes = logical_bytes + 1_572_864;
    tile_pool.commit_page_slot_with_allocation(0, Ok(EXTERNAL_TEXTURE_BASE), Some(driver_bytes));
    assert_eq!(tile_pool.vram_bytes(), driver_bytes);

    let mut sampler = ResourceTelemetrySampler::new();
    let snap = sampler.sample_now(&assets, None, 1, tile_pool.vram_bytes());
    assert_eq!(snap.tile_atlas_vram_bytes, driver_bytes);
}
