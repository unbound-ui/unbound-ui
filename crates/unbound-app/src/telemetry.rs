//! 框架统一硬件与渲染资源只读遥测快照及节流采样器。
//!
//! 聚合以下四类观测面，供上层应用进行内存水位展示、动态缓存预算控制与故障诊断：
//!
//! * 宿主机物理内存、当前进程常驻集（RSS）与逻辑 CPU 核心数（[`HostMemoryTelemetry`]）；
//! * GPU 设备本地显存总量、驱动预算/占用与单张 2D 纹理最大边长（[`GpuVramTelemetry`]）；
//! * Bindless 外部纹理槽位使用量与总容量（`external_slots_used / external_slots_capacity`）；
//! * 资产与图集驻留明细：RGBA8 内部图集页数、BC7 缩略图显存与页数，以及瓦片池显存预留字段。

use std::time::{Duration, Instant};

use unbound_gpu::device::{Gpu, GpuVramTelemetry, VramBudgetAvailability};
use unbound_gpu::pipeline::EXTERNAL_TEXTURE_SLOTS;
use unbound_platform::{HostMemoryTelemetry, query_host_memory_telemetry};

use crate::assets::AssetHub;

/// 低频心跳遥测采样的默认节流间隔（`1.5 s`，位于 1~2 秒低频心跳区间内）。
pub const DEFAULT_TELEMETRY_SAMPLE_INTERVAL: Duration = Duration::from_millis(1500);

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
