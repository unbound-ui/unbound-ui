//! 框架统一硬件与渲染资源只读遥测快照、跨平台 RAM/VRAM 账本与节流采样器。
//!
//! 聚合以下观测面，供上层应用与 DevTools 进行内存水位展示、动态缓存预算控制与故障诊断：
//!
//! * 宿主机物理内存、当前进程常驻集（RSS）与逻辑 CPU 核心数（[`HostMemoryTelemetry`]）；
//! * 跨平台零重依赖进程 RAM 账本（[`RamLedger`] + [`sample_process_ram`] + [`AllocatorStatsProvider`]）；
//! * GPU 设备本地显存总量、驱动预算/占用与显存分类账（[`GpuVramTelemetry`] / [`VramLedgerSnapshot`]）；
//! * Bindless 外部纹理槽位使用量与总容量（`external_slots_used / external_slots_capacity`）；
//! * 资产与图集驻留明细：RGBA8 内部图集页数、BC7 缩略图显存与页数，以及瓦片池显存预留字段。

use std::time::{Duration, Instant};

use unbound_gpu::device::{Gpu, GpuVramTelemetry, VramBudgetAvailability};
use unbound_gpu::pipeline::EXTERNAL_TEXTURE_SLOTS;
use unbound_platform::{
    HostMemoryTelemetry, query_host_memory_telemetry, query_process_ram_detailed,
};

pub use unbound_widgets::{
    AllocatorStatsSnapshot, MetricAvailability, RamLedger, VramLedgerSnapshot,
};

use crate::assets::AssetHub;

/// 低频心跳遥测采样的默认节流间隔（`1.5 s`，位于 1~2 秒低频心跳区间内）。
pub const DEFAULT_TELEMETRY_SAMPLE_INTERVAL: Duration = Duration::from_millis(1500);
/// 活跃性能监测态下 RAM/VRAM 水位探测的默认节流间隔（`250 ms`）。
pub const DEFAULT_RAM_SAMPLE_INTERVAL: Duration = Duration::from_millis(250);
/// 活跃性能监测态下 RAM/VRAM 水位探测的默认节流间隔（毫秒）。
pub const DEFAULT_RAM_SAMPLE_INTERVAL_MS: f64 = 250.0;

/// 宿主可选注入的堆分配器统计提供者。
///
/// 框架库严禁声明 `#[global_allocator]` 或强绑 `mimalloc`；仅当宿主二进制自行安装支持统计的
/// 分配器时，通过此 trait 注入只读统计回调。未注入时默认报告 `Unavailable`。
pub trait AllocatorStatsProvider: Send + Sync {
    /// 采集一次堆分配器内部统计快照。
    fn sample_allocator_stats(&self) -> AllocatorStatsSnapshot;
}

/// 框架可控子系统的 CPU 内存估算拆账（字节）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct FrameworkRamBreakdown {
    /// `UiWorld` 节点树估算占用字节数。
    pub ui_world_bytes: u64,
    /// 布局引擎缓存估算占用字节数。
    pub layout_cache_bytes: u64,
    /// 字形图集与排版缓存估算占用字节数。
    pub glyph_cache_bytes: u64,
    /// CPU 侧场景收集与 diff 缓冲估算占用字节数。
    pub scene_buffer_bytes: u64,
    /// 资产中心与资源缓存估算占用字节数。
    pub resource_cache_bytes: u64,
}

/// 零重依赖跨平台进程内存（RAM）单次采样入口。
///
/// * **Windows**：经 `unbound-platform` 调用 `GetProcessMemoryInfo` + `PROCESS_MEMORY_COUNTERS_EX`
///   采集 `working_set_bytes`、`peak_working_set_bytes`、`private_bytes`；
/// * **Linux**：经 `unbound-platform` 读取 `/proc/self/status`（严禁读 `smaps`）解析
///   `VmRSS`、`VmHWM`、`VmSize`、`RssAnon`、`RssFile`；
/// * **其他平台或探测失败**：返回 `MetricAvailability::Unavailable { reason }`，绝不将不可用伪造为 `0`。
#[must_use]
pub fn sample_process_ram() -> RamLedger {
    match query_process_ram_detailed() {
        Ok(sample) => RamLedger {
            process_availability: MetricAvailability::Available,
            working_set_bytes: Some(sample.working_set_bytes),
            peak_working_set_bytes: Some(sample.peak_working_set_bytes),
            private_bytes: sample.private_bytes,
            virtual_bytes: sample.virtual_bytes,
            rss_file_bytes: sample.rss_file_bytes,
            ui_world_bytes: 0,
            layout_cache_bytes: 0,
            glyph_cache_bytes: 0,
            scene_buffer_bytes: 0,
            resource_cache_bytes: 0,
            allocator: AllocatorStatsSnapshot::default(),
        },
        Err(reason) => RamLedger {
            process_availability: MetricAvailability::unavailable(reason),
            working_set_bytes: None,
            peak_working_set_bytes: None,
            private_bytes: None,
            virtual_bytes: None,
            rss_file_bytes: None,
            ui_world_bytes: 0,
            layout_cache_bytes: 0,
            glyph_cache_bytes: 0,
            scene_buffer_bytes: 0,
            resource_cache_bytes: 0,
            allocator: AllocatorStatsSnapshot::default(),
        },
    }
}

/// 组合跨平台进程 RAM 探针、框架可控子系统账本与宿主可选分配器统计，构造完整 [`RamLedger`]。
#[must_use]
pub fn collect_ram_ledger(
    framework: FrameworkRamBreakdown,
    allocator: Option<&dyn AllocatorStatsProvider>,
) -> RamLedger {
    let mut ledger = sample_process_ram();
    ledger.ui_world_bytes = framework.ui_world_bytes;
    ledger.layout_cache_bytes = framework.layout_cache_bytes;
    ledger.glyph_cache_bytes = framework.glyph_cache_bytes;
    ledger.scene_buffer_bytes = framework.scene_buffer_bytes;
    ledger.resource_cache_bytes = framework.resource_cache_bytes;
    if let Some(provider) = allocator {
        ledger.allocator = provider.sample_allocator_stats();
    }
    ledger
}

/// 带默认 `250 ms` 节流窗口的进程 RAM 账本采样器。
#[derive(Clone, Debug)]
pub struct ProcessRamSampler {
    interval: Duration,
    last_sampled_at: Option<Instant>,
    cached: Option<RamLedger>,
}

impl Default for ProcessRamSampler {
    fn default() -> Self {
        Self::new()
    }
}

impl ProcessRamSampler {
    /// 以默认 `250 ms` 节流间隔创建采样器。
    #[must_use]
    pub const fn new() -> Self {
        Self::with_interval(DEFAULT_RAM_SAMPLE_INTERVAL)
    }

    /// 以自定义节流间隔创建采样器。
    #[must_use]
    pub const fn with_interval(interval: Duration) -> Self {
        Self {
            interval,
            last_sampled_at: None,
            cached: None,
        }
    }

    /// 返回当前节流间隔。
    #[must_use]
    pub const fn interval(&self) -> Duration {
        self.interval
    }

    /// 查看最近一次缓存的 [`RamLedger`]。
    #[must_use]
    pub const fn cached(&self) -> Option<&RamLedger> {
        self.cached.as_ref()
    }

    /// 节流采集进程 RAM 与框架子系统账本；在节流窗口内直接复用缓存避免 OS 系统调用。
    #[must_use]
    pub fn sample_throttled(
        &mut self,
        now: Instant,
        framework: FrameworkRamBreakdown,
        allocator: Option<&dyn AllocatorStatsProvider>,
    ) -> RamLedger {
        if let (Some(last), Some(cached)) = (self.last_sampled_at, self.cached.as_ref()) {
            if now.saturating_duration_since(last) < self.interval {
                return cached.clone();
            }
        }
        let ledger = collect_ram_ledger(framework, allocator);
        self.last_sampled_at = Some(now);
        self.cached = Some(ledger.clone());
        ledger
    }
}

/// 框架统一硬件与渲染资源只读遥测快照。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ResourceTelemetrySnapshot {
    /// 宿主机物理内存、当前进程常驻集（RSS）与逻辑 CPU 核心数。
    pub host: HostMemoryTelemetry,
    /// GPU 设备本地显存总量、可用预算、当前占用与单张 2D 纹理最大边长。
    pub gpu: GpuVramTelemetry,
    /// 当前已占用的 Bindless 外部纹理槽位数。
    pub external_slots_used: u32,
    /// Bindless 外部纹理槽位总容量（默认 [`EXTERNAL_TEXTURE_SLOTS`]）。
    pub external_slots_capacity: u32,
    /// 当前已使用的共享 RGBA8 内部图集页数。
    pub rgba_atlas_pages: u32,
    /// 当前已驻留 BC7 缩略图资产占用的真实显存字节数（1 B/px）。
    pub bc7_vram_bytes: u64,
    /// 当前活跃的 BC7 动态图集页数。
    pub bc7_active_pages: u32,
    /// 瓦片图集池驻留显存字节数（预留字段，供后续瓦片池接入后实时填充）。
    pub tile_atlas_vram_bytes: u64,
    /// 渲染器各 Staging 上传环当前持有的宿主可见缓冲总字节数。
    pub staging_buffer_bytes: u64,
    /// 本次快照采集时的单调时钟时间戳。
    pub sampled_at: Instant,
}

impl ResourceTelemetrySnapshot {
    /// 以指定时间戳构造零值快照（常用于尚未完成首次采样或纯无头占位场景）。
    #[must_use]
    pub const fn empty(sampled_at: Instant) -> Self {
        Self {
            host: HostMemoryTelemetry {
                total_physical_bytes: 0,
                available_physical_bytes: 0,
                process_rss_bytes: 0,
                logical_cpu_cores: 0,
            },
            gpu: GpuVramTelemetry {
                device_local_total_bytes: 0,
                budget_bytes: 0,
                usage_bytes: 0,
                supports_memory_budget_ext: false,
                max_image_dimension_2d: 0,
                is_software_rasterizer: false,
                availability: VramBudgetAvailability::ExtensionUnsupported,
            },
            external_slots_used: 0,
            external_slots_capacity: EXTERNAL_TEXTURE_SLOTS,
            rgba_atlas_pages: 0,
            bc7_vram_bytes: 0,
            bc7_active_pages: 0,
            tile_atlas_vram_bytes: 0,
            staging_buffer_bytes: 0,
            sampled_at,
        }
    }

    /// 由宿主机遥测、渲染侧输入与单调时间戳组装不可变快照。
    #[must_use]
    pub const fn from_parts(
        host: HostMemoryTelemetry,
        input: ResourceTelemetryInput,
        sampled_at: Instant,
    ) -> Self {
        let external_slots_capacity = if input.external_slots_capacity == 0 {
            EXTERNAL_TEXTURE_SLOTS
        } else {
            input.external_slots_capacity
        };
        Self {
            host,
            gpu: input.gpu,
            external_slots_used: input.external_slots_used,
            external_slots_capacity,
            rgba_atlas_pages: input.rgba_atlas_pages,
            bc7_vram_bytes: input.bc7_vram_bytes,
            bc7_active_pages: input.bc7_active_pages,
            tile_atlas_vram_bytes: input.tile_atlas_vram_bytes,
            staging_buffer_bytes: input.staging_buffer_bytes,
            sampled_at,
        }
    }
}

/// 构造单次资源遥测快照所需的渲染与资产侧输入上下文。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct ResourceTelemetryInput {
    /// 已采集的 GPU 显存遥测快照（无 GPU / 无头模式时可保持默认值）。
    pub gpu: GpuVramTelemetry,
    /// 当前已占用的 Bindless 外部纹理槽位数。
    pub external_slots_used: u32,
    /// Bindless 外部纹理槽位总容量（为 `0` 时默认回退至 [`EXTERNAL_TEXTURE_SLOTS`]）。
    pub external_slots_capacity: u32,
    /// 当前已使用的共享 RGBA8 内部图集页数。
    pub rgba_atlas_pages: u32,
    /// 当前已驻留 BC7 缩略图资产占用的显存字节数。
    pub bc7_vram_bytes: u64,
    /// 当前活跃的 BC7 动态图集页数。
    pub bc7_active_pages: u32,
    /// 瓦片图集池驻留显存字节数（预留字段，默认 `0`）。
    pub tile_atlas_vram_bytes: u64,
    /// 渲染器各 Staging 上传环当前持有的宿主可见缓冲总字节数（默认 `0`）。
    pub staging_buffer_bytes: u64,
}

impl ResourceTelemetryInput {
    /// 从 [`AssetHub`]、可选 [`Gpu`]、外部 Bindless 槽位占用数与瓦片池显存字节数汇总采集输入。
    ///
    /// * 当 `gpu` 为 `Some` 时，会调用 [`Gpu::query_vram_telemetry`] 并传入追踪显存字节数作为无扩展回退值；
    /// * 当 `gpu` 为 `None`（纯无头模式）时，`gpu` 字段安全回退为全零默认值。
    #[must_use]
    pub fn collect(
        assets: &AssetHub,
        gpu: Option<&Gpu>,
        external_slots_used: u32,
        tile_atlas_vram_bytes: u64,
    ) -> Self {
        let rgba_atlas_pages = assets.rgba_atlas_pages();
        let bc7_vram_bytes = assets.bc7_vram_bytes();
        let bc7_active_pages = u32::try_from(assets.bc7_active_pages()).unwrap_or(u32::MAX);
        let tracked_vram_bytes = assets
            .estimated_tracked_vram_bytes()
            .saturating_add(tile_atlas_vram_bytes);
        let gpu_telemetry = gpu
            .map(|device| device.query_vram_telemetry(tracked_vram_bytes))
            .unwrap_or_default();

        Self {
            gpu: gpu_telemetry,
            external_slots_used,
            external_slots_capacity: EXTERNAL_TEXTURE_SLOTS,
            rgba_atlas_pages,
            bc7_vram_bytes,
            bc7_active_pages,
            tile_atlas_vram_bytes,
            staging_buffer_bytes: 0,
        }
    }

    /// 附加渲染器当前 Staging 缓冲总字节数。
    #[inline]
    #[must_use]
    pub const fn with_staging_buffer_bytes(mut self, staging_buffer_bytes: u64) -> Self {
        self.staging_buffer_bytes = staging_buffer_bytes;
        self
    }
}

/// 框架统一资源遥测采样器。
///
/// 内置低频心跳缓存（默认 [`DEFAULT_TELEMETRY_SAMPLE_INTERVAL`] = `1.5 s`），
/// 避免在渲染循环热路径中高频触发操作系统内存查询与 Vulkan 显存预算查询；
/// 当需要实时观测或即时诊断时，可通过 [`Self::sample_now`] 执行零缓存同步采样。
#[derive(Clone, Debug)]
pub struct ResourceTelemetrySampler {
    interval: Duration,
    cached: Option<ResourceTelemetrySnapshot>,
}

impl Default for ResourceTelemetrySampler {
    fn default() -> Self {
        Self::new()
    }
}

impl ResourceTelemetrySampler {
    /// 使用默认低频心跳间隔（`1.5 s`）创建遥测采样器。
    #[must_use]
    pub const fn new() -> Self {
        Self::with_interval(DEFAULT_TELEMETRY_SAMPLE_INTERVAL)
    }

    /// 使用自定义节流间隔创建遥测采样器。
    #[must_use]
    pub const fn with_interval(interval: Duration) -> Self {
        Self {
            interval,
            cached: None,
        }
    }

    /// 返回当前生效的低频节流间隔。
    #[must_use]
    pub const fn interval(&self) -> Duration {
        self.interval
    }

    /// 更新低频节流间隔。
    pub fn set_interval(&mut self, interval: Duration) {
        self.interval = interval;
    }

    /// 查看最近一次已缓存的快照（尚未采样时返回 `None`）。
    #[must_use]
    pub const fn cached(&self) -> Option<&ResourceTelemetrySnapshot> {
        self.cached.as_ref()
    }

    /// 清空已缓存快照，强制下一次 [`Self::sample_throttled`] 重新采集。
    pub fn invalidate_cache(&mut self) {
        self.cached = None;
    }

    /// 低频节流采样：若距离上次采样尚未超过 [`Self::interval`]，直接返回缓存快照；
    /// 否则执行一次真实同步采样并刷新缓存。
    #[must_use]
    pub fn sample_throttled(
        &mut self,
        assets: &AssetHub,
        gpu: Option<&Gpu>,
        external_slots_used: u32,
        tile_atlas_vram_bytes: u64,
    ) -> ResourceTelemetrySnapshot {
        self.sample_throttled_at(Instant::now(), || {
            (
                query_host_memory_telemetry(),
                ResourceTelemetryInput::collect(
                    assets,
                    gpu,
                    external_slots_used,
                    tile_atlas_vram_bytes,
                ),
            )
        })
    }

    /// 零缓存即时同步采样：绕过节流窗口立即采集最新快照，同时刷新内部缓存。
    #[must_use]
    pub fn sample_now(
        &mut self,
        assets: &AssetHub,
        gpu: Option<&Gpu>,
        external_slots_used: u32,
        tile_atlas_vram_bytes: u64,
    ) -> ResourceTelemetrySnapshot {
        self.sample_now_at(Instant::now(), || {
            (
                query_host_memory_telemetry(),
                ResourceTelemetryInput::collect(
                    assets,
                    gpu,
                    external_slots_used,
                    tile_atlas_vram_bytes,
                ),
            )
        })
    }

    /// 使用显式单调时间戳与自定义采集闭包执行低频节流采样。
    ///
    /// 命中节流缓存时不会调用 `collect` 闭包，适用于确定性时钟测试或自定义外部数据源注入。
    #[must_use]
    pub fn sample_throttled_at<F>(&mut self, now: Instant, collect: F) -> ResourceTelemetrySnapshot
    where
        F: FnOnce() -> (HostMemoryTelemetry, ResourceTelemetryInput),
    {
        if let Some(snapshot) = self.cached {
            if now.saturating_duration_since(snapshot.sampled_at) < self.interval {
                return snapshot;
            }
        }
        self.sample_now_at(now, collect)
    }

    /// 使用显式单调时间戳与自定义采集闭包执行零缓存即时同步采样，并刷新缓存。
    #[must_use]
    pub fn sample_now_at<F>(&mut self, now: Instant, collect: F) -> ResourceTelemetrySnapshot
    where
        F: FnOnce() -> (HostMemoryTelemetry, ResourceTelemetryInput),
    {
        let (host, input) = collect();
        let snapshot = ResourceTelemetrySnapshot::from_parts(host, input, now);
        self.cached = Some(snapshot);
        snapshot
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AllocatorStatsProvider, AllocatorStatsSnapshot, FrameworkRamBreakdown, MetricAvailability,
        collect_ram_ledger, sample_process_ram,
    };

    struct MockAllocatorProvider;

    impl AllocatorStatsProvider for MockAllocatorProvider {
        fn sample_allocator_stats(&self) -> AllocatorStatsSnapshot {
            AllocatorStatsSnapshot {
                availability: MetricAvailability::Available,
                allocator_name: Some("mock_mimalloc".to_owned()),
                allocated_bytes: Some(16 * 1024 * 1024),
                committed_bytes: Some(24 * 1024 * 1024),
                peak_allocated_bytes: Some(32 * 1024 * 1024),
            }
        }
    }

    #[test]
    fn sample_process_ram_reports_valid_availability_on_current_platform() {
        let ledger = sample_process_ram();
        #[cfg(any(windows, target_os = "linux"))]
        {
            assert_eq!(ledger.process_availability, MetricAvailability::Available);
            assert!(ledger.working_set_bytes.is_some_and(|b| b > 0));
            assert!(ledger.peak_working_set_bytes.is_some_and(|b| b > 0));
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            assert!(matches!(
                ledger.process_availability,
                MetricAvailability::Unavailable { .. }
            ));
            assert!(ledger.working_set_bytes.is_none());
        }
        assert!(!ledger.allocator.availability.is_available());
    }

    #[test]
    fn collect_ram_ledger_combines_framework_breakdown_and_optional_allocator() {
        let breakdown = FrameworkRamBreakdown {
            ui_world_bytes: 1024,
            layout_cache_bytes: 2048,
            glyph_cache_bytes: 4096,
            scene_buffer_bytes: 8192,
            resource_cache_bytes: 16_384,
        };
        let without_alloc = collect_ram_ledger(breakdown, None);
        assert_eq!(without_alloc.framework_tracked_total_bytes(), 31_744);
        assert!(!without_alloc.allocator.availability.is_available());

        let provider = MockAllocatorProvider;
        let with_alloc = collect_ram_ledger(breakdown, Some(&provider));
        assert!(with_alloc.allocator.availability.is_available());
        assert_eq!(
            with_alloc.allocator.allocator_name.as_deref(),
            Some("mock_mimalloc")
        );
        assert_eq!(with_alloc.allocator.allocated_bytes, Some(16 * 1024 * 1024));
    }
}
