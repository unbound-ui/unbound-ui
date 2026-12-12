//! 性能采集、跨平台 RAM/VRAM 账本、单帧渲染解剖与录制对比的纯值数据模型。
//!
//! 本模块仅包含零运行时依赖的纯值结构体（全部实现 `Serialize` / `Deserialize`），
//! 供 `unbound-widgets`（DevTools UI）与 `unbound-app`（采集器、Control Plane、`unbound-agent`）
//! 无循环依赖地共享消费。

use serde::{Deserialize, Serialize};
use unbound_gpu::{GpuMemoryLedger, GpuVramTelemetry, VramBudgetAvailability};

/// 过度绘制热力图默认网格列数。
pub const DEFAULT_OVERDRAW_GRID_COLS: u32 = 32;
/// 过度绘制热力图默认网格行数。
pub const DEFAULT_OVERDRAW_GRID_ROWS: u32 = 18;
/// 单帧渲染解剖默认图元明细截断上限（防止大场景 OOM）。
pub const DEFAULT_MAX_CAPTURED_PRIMITIVES: usize = 2048;

/// 指标采集的显式可用性契约（绝不把不可用静默伪造为 `0`）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum MetricAvailability {
    /// 指标由真实探针或驱动成功采集。
    Available,
    /// 指标当前不可用，并附带稳定的机器可读原因码。
    Unavailable {
        /// 不可用原因码（例如 `"unsupported_platform"`、`"extension_unsupported"`）。
        reason: String,
    },
}

impl Default for MetricAvailability {
    fn default() -> Self {
        Self::Unavailable {
            reason: "not_sampled".to_owned(),
        }
    }
}

impl MetricAvailability {
    /// 构造带原因码的不可用状态。
    #[must_use]
    pub fn unavailable(reason: impl Into<String>) -> Self {
        Self::Unavailable {
            reason: reason.into(),
        }
    }

    /// 返回指标是否可用。
    #[must_use]
    pub const fn is_available(&self) -> bool {
        matches!(self, Self::Available)
    }
}

/// 性能采集器的三档按需采集模式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TelemetryMode {
    /// 无任何活跃消费者且未在录制：关闭 GPU 时间戳、跳过每帧深拷贝与 OS 探测。
    #[default]
    Off,
    /// 任一消费者活跃（F9 浮层 / DevTools 性能视图 / Control Plane）：开启非阻塞 GPU 时间戳与节流内存探测。
    Live,
    /// 显式录制会话激活：在 `Live` 基础上记录录制区间样本、掉帧尖峰及按需拓扑/单帧解剖快照。
    Recording,
}

/// 宿主可选注入的堆分配器统计快照（如 `mimalloc`）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AllocatorStatsSnapshot {
    /// 分配器统计可用性（未注入时为 `Unavailable { reason: "allocator_not_instrumented" }`）。
    pub availability: MetricAvailability,
    /// 分配器名称（如 `"mimalloc"`）。
    pub allocator_name: Option<String>,
    /// 当前活跃已分配字节数。
    pub allocated_bytes: Option<u64>,
    /// 当前向操作系统提交的字节数。
    pub committed_bytes: Option<u64>,
    /// 历史峰值已分配字节数。
    pub peak_allocated_bytes: Option<u64>,
}

impl Default for AllocatorStatsSnapshot {
    fn default() -> Self {
        Self {
            availability: MetricAvailability::unavailable("allocator_not_instrumented"),
            allocator_name: None,
            allocated_bytes: None,
            committed_bytes: None,
            peak_allocated_bytes: None,
        }
    }
}

/// 跨平台进程内存（RAM）与框架可控子系统账本快照。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RamLedger {
    /// 进程级内存探针可用性状态。
    pub process_availability: MetricAvailability,
    /// 进程工作集 / 常驻集字节数（Windows `WorkingSetSize`，Linux `VmRSS`）。
    pub working_set_bytes: Option<u64>,
    /// 进程峰值工作集 / 峰值常驻集字节数（Windows `PeakWorkingSetSize`，Linux `VmHWM`）。
    pub peak_working_set_bytes: Option<u64>,
    /// 进程私有内存字节数（Windows `PrivateUsage`，Linux `RssAnon`）。
    pub private_bytes: Option<u64>,
    /// 进程虚拟地址空间字节数（Linux `VmSize`，Windows 为 `None`）。
    pub virtual_bytes: Option<u64>,
    /// 进程文件映射常驻集字节数（Linux `RssFile`，Windows 为 `None`）。
    pub rss_file_bytes: Option<u64>,
    /// 框架可控子系统：`UiWorld` 节点树估算占用字节数。
    pub ui_world_bytes: u64,
    /// 框架可控子系统：布局引擎缓存估算占用字节数。
    pub layout_cache_bytes: u64,
    /// 框架可控子系统：字形图集与排版缓存估算占用字节数。
    pub glyph_cache_bytes: u64,
    /// 框架可控子系统：CPU 侧场景缓冲与 diff 副本估算占用字节数。
    pub scene_buffer_bytes: u64,
    /// 框架可控子系统：资产中心与资源缓存估算占用字节数。
    pub resource_cache_bytes: u64,
    /// 宿主可选分配器统计快照（未注入时显式 `Unavailable`）。
    pub allocator: AllocatorStatsSnapshot,
}

impl RamLedger {
    /// 计算框架可控子系统估算内存总字节数（饱和相加）。
    #[must_use]
    pub const fn framework_tracked_total_bytes(&self) -> u64 {
        self.ui_world_bytes
            .saturating_add(self.layout_cache_bytes)
            .saturating_add(self.glyph_cache_bytes)
            .saturating_add(self.scene_buffer_bytes)
            .saturating_add(self.resource_cache_bytes)
    }
}

/// GPU 显存分类账与驱动预算快照。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VramLedgerSnapshot {
    /// 渲染器按子系统分类统计的显存与 Staging 账本。
    #[serde(with = "gpu_memory_ledger_serde")]
    pub ledger: GpuMemoryLedger,
    /// 驱动级 `VK_EXT_memory_budget` 显存预算与占用遥测。
    #[serde(with = "gpu_vram_telemetry_serde")]
    pub vram: GpuVramTelemetry,
    /// 驱动显存预算可用性状态（绝不将不可用静默伪造为 `0`）。
    pub availability: MetricAvailability,
    /// 当前 GPU 是否为 CPU 软光栅实现（如 Lavapipe / SwiftShader）。
    pub is_software_rasterizer: bool,
}

impl Default for VramLedgerSnapshot {
    fn default() -> Self {
        Self::unavailable("not_sampled")
    }
}

impl VramLedgerSnapshot {
    /// 构造不可用状态的 VRAM 账本快照。
    #[must_use]
    pub fn unavailable(reason: impl Into<String>) -> Self {
        Self {
            ledger: GpuMemoryLedger::default(),
            vram: GpuVramTelemetry::default(),
            availability: MetricAvailability::unavailable(reason),
            is_software_rasterizer: false,
        }
    }

    /// 由 `unbound-gpu` 的分类账与驱动显存遥测构造 [`VramLedgerSnapshot`]。
    #[must_use]
    pub fn from_gpu(ledger: GpuMemoryLedger, vram: GpuVramTelemetry) -> Self {
        let availability = match vram.availability {
            VramBudgetAvailability::Available => MetricAvailability::Available,
            VramBudgetAvailability::SoftwareRasterizer => {
                MetricAvailability::unavailable("software_rasterizer")
            }
            VramBudgetAvailability::ExtensionUnsupported => {
                MetricAvailability::unavailable("extension_unsupported")
            }
        };
        Self {
            ledger,
            vram,
            availability,
            is_software_rasterizer: vram.is_software_rasterizer,
        }
    }

    /// 返回渲染器分类账追踪的互不重叠显存总字节数。
    #[must_use]
    pub const fn tracked_total_bytes(&self) -> u64 {
        self.ledger.total_tracked_bytes()
    }
}

/// 单帧渲染解剖中的单条 Pass 摘要。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CapturedPass {
    /// Pass 名称（如 `"Canvas"`、`"Ui"`、`"Overlay"`、`"Modal"`）。
    pub name: String,
    /// 对应渲染图层名称。
    pub layer: String,
    /// 归属该 Pass 的宿主图元数。
    pub primitive_count: u32,
    /// 归属该 Pass 的绘制调用估算数。
    pub draw_calls: u32,
    /// 可选 GPU 阶段耗时（毫秒）。
    pub gpu_ms: Option<f32>,
}

/// 单帧渲染解剖中的单个宿主图元条目。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CapturedPrimitive {
    /// 在宿主图元切片中的顺序索引。
    pub index: u32,
    /// 图元类型名称（如 `"RoundedRect"`、`"Glyph"`、`"Image"`）。
    pub prim_type: String,
    /// 所属渲染图层名称（如 `"Canvas"`、`"Ui"`、`"Overlay"`）。
    pub layer: String,
    /// 屏幕逻辑包围盒 `[x, y, width, height]`。
    pub bounds: [f32; 4],
    /// 可选归属控件节点键。
    pub node_key: Option<u64>,
    /// 可选声明源码位置（`"file:line:col"`）。
    pub source_location: Option<String>,
    /// 是否被视口裁剪或零面积剔除。
    pub culled: bool,
}

/// CPU 侧零 GPU 读回的过度绘制（Overdraw）瓦片热力图摘要。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OverdrawSummary {
    /// 瓦片网格列数（默认 `32`）。
    pub grid_cols: u32,
    /// 瓦片网格行数（默认 `18`）。
    pub grid_rows: u32,
    /// 全视口瓦片平均重绘层数。
    pub avg_overdraw: f32,
    /// 单瓦片峰值重绘层数。
    pub max_overdraw: u32,
    /// 峰值热点瓦片坐标 `[col, row]`。
    pub hotspot_cell: [u32; 2],
    /// 按行优先展开的瓦片重绘计数（长度 `grid_cols * grid_rows`）。
    pub cells: Vec<u16>,
}

impl Default for OverdrawSummary {
    fn default() -> Self {
        Self {
            grid_cols: DEFAULT_OVERDRAW_GRID_COLS,
            grid_rows: DEFAULT_OVERDRAW_GRID_ROWS,
            avg_overdraw: 0.0,
            max_overdraw: 0,
            hotspot_cell: [0, 0],
            cells: Vec::new(),
        }
    }
}

/// 单帧渲染解剖中的显存资源分类预览条目。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapturedResourcePreview {
    /// 资源名称。
    pub name: String,
    /// 资源分类（如 `"pool"`、`"atlas"`、`"surface"`、`"staging"`）。
    pub category: String,
    /// 逻辑或物理宽度（非二维纹理资源为 `0`）。
    pub width: u32,
    /// 逻辑或物理高度（非二维纹理资源为 `0`）。
    pub height: u32,
    /// 占用字节数。
    pub bytes: u64,
}

/// 内嵌单帧渲染解剖完整快照（纯 CPU 构建，零 GPU 读回）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FrameCaptureSnapshot {
    /// 捕获时的帧序号。
    pub frame_id: u64,
    /// 捕获时的逻辑视口尺寸 `[width, height]`。
    pub viewport: [f32; 2],
    /// 本帧 CPU 总工作耗时（毫秒）。
    pub cpu_total_ms: f32,
    /// 本帧可选 GPU 总耗时（毫秒）。
    pub gpu_total_ms: Option<f32>,
    /// 本帧是否走增量补丁上传路径。
    pub incremental_upload: bool,
    /// 宿主图元总数（已排除 F9/DevTools 等诊断覆盖层）。
    pub total_primitives: u32,
    /// 未被剔除的可见图元数。
    pub visible_primitives: u32,
    /// 被视口或零面积剔除的图元数。
    pub culled_primitives: u32,
    /// 本帧录制的图形绘制调用数。
    pub recorded_draw_calls: u32,
    /// 本帧间接绘制运行批次数。
    pub indirect_draw_runs: u32,
    /// 按图层汇总的 Pass 列表。
    pub passes: Vec<CapturedPass>,
    /// 图元明细列表（受上限截断防 OOM）。
    pub primitives: Vec<CapturedPrimitive>,
    /// `primitives` 列表是否因超过上限而被截断。
    pub truncated: bool,
    /// CPU 瓦片过度绘制热力图摘要。
    pub overdraw: OverdrawSummary,
    /// 显存资源分类预览列表。
    pub resources: Vec<CapturedResourcePreview>,
}

/// 录制会话期间捕获的单次掉帧/超时尖峰事件。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DroppedFrameSpike {
    /// 在当前录制会话内的帧序号（从 `0` 开始）。
    pub frame_index: u32,
    /// 发生时的单调时钟时间戳（毫秒）。
    pub timestamp_ms: f64,
    /// 本帧实际 CPU/渲染工作耗时（毫秒）。
    pub work_ms: f32,
    /// 本帧可选 GPU 总耗时（毫秒）。
    pub gpu_ms: Option<f32>,
    /// 本帧提交图元数。
    pub primitives: u32,
    /// 本帧绘制调用数。
    pub draw_calls: u32,
}

/// 性能录制会话结束时产出的结构化汇总报告。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PerformanceRecordingSummary {
    /// 可选录制标签名称。
    pub label: Option<String>,
    /// 录制开始时的单调时钟时间戳（毫秒）。
    pub started_at_ms: f64,
    /// 录制结束时的单调时钟时间戳（毫秒）。
    pub ended_at_ms: f64,
    /// 录制总时长（毫秒）。
    pub duration_ms: f64,
    /// 录制区间内采集到的总帧数。
    pub frame_count: u32,
    /// 排除空闲唤醒后的活跃帧数。
    pub active_frame_count: u32,
    /// 工作耗时超过预算的掉帧/超时帧数。
    pub dropped_frame_count: u32,
    /// 录制时的单帧目标预算（毫秒）。
    pub budget_ms: f32,
    /// 活跃帧平均帧率（FPS）。
    pub avg_fps: f32,
    /// 活跃帧 1% Low 帧率（FPS）。
    pub fps_1_percent_low: f32,
    /// 活跃帧平均工作耗时（毫秒）。
    pub avg_work_ms: f32,
    /// 活跃帧 P95 工作耗时（毫秒）。
    pub p95_work_ms: f32,
    /// 录制区间内单帧峰值工作耗时（毫秒）。
    pub max_work_ms: f32,
    /// 录制区间内平均 GPU 耗时（毫秒）；无有效 GPU 样本时为 `None`。
    pub avg_gpu_ms: Option<f32>,
    /// 录制区间内峰值 GPU 耗时（毫秒）；无有效 GPU 样本时为 `None`。
    pub max_gpu_ms: Option<f32>,
    /// 录制区间内峰值图元数。
    pub peak_primitives: u32,
    /// 录制区间内峰值绘制调用数。
    pub peak_draw_calls: u32,
    /// 录制区间内累计上传字节数。
    pub total_upload_bytes: u64,
    /// 录制区间内捕获的掉帧尖峰列表（有界截断）。
    pub spikes: Vec<DroppedFrameSpike>,
    /// 录制区间内观测到的进程工作集峰值（字节）。
    pub peak_ram_working_set_bytes: Option<u64>,
    /// 录制区间内观测到的显存追踪占用峰值（字节）。
    pub peak_vram_used_bytes: Option<u64>,
    /// 是否已关联捕获单帧渲染解剖快照。
    pub has_frame_capture: bool,
    /// 是否已关联捕获 TLSF 拓扑快照。
    pub has_tlsf_topology: bool,
}

/// 命名的性能基线样本，用于回归对比与 A/B 差异分析。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PerformanceBaselineSample {
    /// 基线名称。
    pub name: String,
    /// 基线保存时的单调时钟时间戳（毫秒）。
    pub captured_at_ms: f64,
    /// 平滑帧率（FPS）。
    pub fps: f32,
    /// 1% Low 帧率（FPS）。
    pub fps_1_percent_low: f32,
    /// 滑动窗口平均工作耗时（毫秒）。
    pub frame_ms_avg: f32,
    /// 滑动窗口 P95 工作耗时（毫秒）。
    pub frame_ms_p95: f32,
    /// 可选 GPU 总耗时（毫秒）。
    pub gpu_ms: Option<f32>,
    /// 提交图元数。
    pub submitted_primitives: u32,
    /// 可见图元数。
    pub visible_primitives: u32,
    /// 绘制调用数。
    pub draw_calls: u32,
    /// 单帧上传字节数。
    pub upload_bytes: u32,
    /// 字形实例数。
    pub glyph_count: u32,
    /// 可选进程工作集字节数。
    pub ram_working_set_bytes: Option<u64>,
    /// 渲染器已追踪显存总字节数。
    pub vram_tracked_bytes: u64,
}

/// 单项指标的确定性增量对比结果。
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PerformanceMetricDelta {
    /// 对比前基线值。
    pub before: f64,
    /// 对比后当前值。
    pub after: f64,
    /// 绝对变化量（`after - before`）。
    pub delta: f64,
    /// 相对变化百分比（`delta / before * 100.0`）；当 `before == 0.0` 时为 `None`。
    pub delta_percent: Option<f64>,
}

impl PerformanceMetricDelta {
    /// 由前后数值确定性计算增量与变化百分比；非有限输入安全回退为零值。
    #[must_use]
    pub fn compute(before: f64, after: f64) -> Self {
        if !before.is_finite() || !after.is_finite() {
            return Self {
                before: 0.0,
                after: 0.0,
                delta: 0.0,
                delta_percent: None,
            };
        }
        let raw_delta = after - before;
        let delta = if raw_delta.is_finite() {
            raw_delta
        } else {
            0.0
        };
        let delta_percent = if before.abs() > 1e-9 {
            let pct = (delta / before) * 100.0;
            pct.is_finite().then_some(pct)
        } else {
            None
        };
        Self {
            before,
            after,
            delta,
            delta_percent,
        }
    }
}

/// 两次性能基线之间的确定性全量增量对比报告。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PerformanceDiffReport {
    /// 所对照的基线名称。
    pub baseline_name: String,
    /// 平滑 FPS 增量。
    pub fps: PerformanceMetricDelta,
    /// 1% Low FPS 增量。
    pub fps_1_percent_low: PerformanceMetricDelta,
    /// 平均帧耗时增量（毫秒）。
    pub frame_ms_avg: PerformanceMetricDelta,
    /// P95 帧耗时增量（毫秒）。
    pub frame_ms_p95: PerformanceMetricDelta,
    /// GPU 耗时增量（毫秒，任一侧不可用时为 `None`）。
    pub gpu_ms: Option<PerformanceMetricDelta>,
    /// 提交图元数增量。
    pub submitted_primitives: PerformanceMetricDelta,
    /// 可见图元数增量。
    pub visible_primitives: PerformanceMetricDelta,
    /// 绘制调用数增量。
    pub draw_calls: PerformanceMetricDelta,
    /// 单帧上传字节数增量。
    pub upload_bytes: PerformanceMetricDelta,
    /// 字形实例数增量。
    pub glyph_count: PerformanceMetricDelta,
    /// 进程工作集内存增量（字节，任一侧不可用时为 `None`）。
    pub ram_working_set_bytes: Option<PerformanceMetricDelta>,
    /// 渲染器已追踪显存增量（字节）。
    pub vram_tracked_bytes: PerformanceMetricDelta,
}

mod gpu_memory_ledger_serde {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use unbound_gpu::GpuMemoryLedger;

    #[derive(Serialize, Deserialize)]
    struct GpuMemoryLedgerRepr {
        persistent_pool_bytes: u64,
        persistent_pool_used_bytes: u64,
        quarantined_bytes: u64,
        transient_ring_bytes: u64,
        transient_ring_used_bytes: u64,
        staging_bytes: u64,
        glyph_atlas_bytes: u64,
        image_atlas_bytes: u64,
        tile_atlas_bytes: u64,
        bc7_atlas_bytes: u64,
        external_texture_bytes: u64,
        custom_viewport_bytes: u64,
        backdrop_blur_bytes: u64,
        video_surface_bytes: u64,
        swapchain_bytes: u64,
    }

    pub fn serialize<S>(ledger: &GpuMemoryLedger, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let repr = GpuMemoryLedgerRepr {
            persistent_pool_bytes: ledger.persistent_pool_bytes,
            persistent_pool_used_bytes: ledger.persistent_pool_used_bytes,
            quarantined_bytes: ledger.quarantined_bytes,
            transient_ring_bytes: ledger.transient_ring_bytes,
            transient_ring_used_bytes: ledger.transient_ring_used_bytes,
            staging_bytes: ledger.staging_bytes,
            glyph_atlas_bytes: ledger.glyph_atlas_bytes,
            image_atlas_bytes: ledger.image_atlas_bytes,
            tile_atlas_bytes: ledger.tile_atlas_bytes,
            bc7_atlas_bytes: ledger.bc7_atlas_bytes,
            external_texture_bytes: ledger.external_texture_bytes,
            custom_viewport_bytes: ledger.custom_viewport_bytes,
            backdrop_blur_bytes: ledger.backdrop_blur_bytes,
            video_surface_bytes: ledger.video_surface_bytes,
            swapchain_bytes: ledger.swapchain_bytes,
        };
        repr.serialize(serializer)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<GpuMemoryLedger, D::Error>
    where
        D: Deserializer<'de>,
    {
        let repr = GpuMemoryLedgerRepr::deserialize(deserializer)?;
        Ok(GpuMemoryLedger {
            persistent_pool_bytes: repr.persistent_pool_bytes,
            persistent_pool_used_bytes: repr.persistent_pool_used_bytes,
            quarantined_bytes: repr.quarantined_bytes,
            transient_ring_bytes: repr.transient_ring_bytes,
            transient_ring_used_bytes: repr.transient_ring_used_bytes,
            staging_bytes: repr.staging_bytes,
            glyph_atlas_bytes: repr.glyph_atlas_bytes,
            image_atlas_bytes: repr.image_atlas_bytes,
            tile_atlas_bytes: repr.tile_atlas_bytes,
            bc7_atlas_bytes: repr.bc7_atlas_bytes,
            external_texture_bytes: repr.external_texture_bytes,
            custom_viewport_bytes: repr.custom_viewport_bytes,
            backdrop_blur_bytes: repr.backdrop_blur_bytes,
            video_surface_bytes: repr.video_surface_bytes,
            swapchain_bytes: repr.swapchain_bytes,
        })
    }
}

mod gpu_vram_telemetry_serde {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use unbound_gpu::{GpuVramTelemetry, VramBudgetAvailability};

    #[derive(Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum VramBudgetAvailabilityRepr {
        Available,
        ExtensionUnsupported,
        SoftwareRasterizer,
    }

    #[derive(Serialize, Deserialize)]
    struct GpuVramTelemetryRepr {
        device_local_total_bytes: u64,
        budget_bytes: u64,
        usage_bytes: u64,
        supports_memory_budget_ext: bool,
        max_image_dimension_2d: u32,
        is_software_rasterizer: bool,
        availability: VramBudgetAvailabilityRepr,
    }

    pub fn serialize<S>(vram: &GpuVramTelemetry, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let availability = match vram.availability {
            VramBudgetAvailability::Available => VramBudgetAvailabilityRepr::Available,
            VramBudgetAvailability::ExtensionUnsupported => {
                VramBudgetAvailabilityRepr::ExtensionUnsupported
            }
            VramBudgetAvailability::SoftwareRasterizer => {
                VramBudgetAvailabilityRepr::SoftwareRasterizer
            }
        };
        let repr = GpuVramTelemetryRepr {
            device_local_total_bytes: vram.device_local_total_bytes,
            budget_bytes: vram.budget_bytes,
            usage_bytes: vram.usage_bytes,
            supports_memory_budget_ext: vram.supports_memory_budget_ext,
            max_image_dimension_2d: vram.max_image_dimension_2d,
            is_software_rasterizer: vram.is_software_rasterizer,
            availability,
        };
        repr.serialize(serializer)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<GpuVramTelemetry, D::Error>
    where
        D: Deserializer<'de>,
    {
        let repr = GpuVramTelemetryRepr::deserialize(deserializer)?;
        let availability = match repr.availability {
            VramBudgetAvailabilityRepr::Available => VramBudgetAvailability::Available,
            VramBudgetAvailabilityRepr::ExtensionUnsupported => {
                VramBudgetAvailability::ExtensionUnsupported
            }
            VramBudgetAvailabilityRepr::SoftwareRasterizer => {
                VramBudgetAvailability::SoftwareRasterizer
            }
        };
        Ok(GpuVramTelemetry {
            device_local_total_bytes: repr.device_local_total_bytes,
            budget_bytes: repr.budget_bytes,
            usage_bytes: repr.usage_bytes,
            supports_memory_budget_ext: repr.supports_memory_budget_ext,
            max_image_dimension_2d: repr.max_image_dimension_2d,
            is_software_rasterizer: repr.is_software_rasterizer,
            availability,
        })
    }
}
