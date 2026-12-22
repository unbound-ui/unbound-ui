//! 进程级跨窗共享托管快照缓存池、激活态 ROI Blit 捕获调度与 L2 静态 SDR 零拷贝查询（ADR-0133）。
//!
//! 设计要点：
//! 1. **跨窗零拷贝共享**：[`SnapshotCachePool`] 以 `Arc<Mutex<...>>` 封装，克隆句柄即在同
//!    `Arc<Gpu>` 的多个窗口间共享同一组 [`unbound_gpu::SharedSnapshotTexture`]，无需重复捕获；
//! 2. **双硬顶严格 LRU 淘汰**：同时受字节硬顶（默认 `16 MiB`）与 Bindless 槽位硬顶（`<= 48` 槽）
//!    双重约束；淘汰、覆写与清空后的旧纹理统一经 `DeferredDestroyQueue` 按 `frames_in_flight` 延迟销毁；
//! 3. **原位覆写纯 `PAINT` 快路径**：[`WindowSnapshotPoolBinding`] 将池中更新映射到各窗 `AssetHub` 的
//!    `overwrite_shared_snapshot_texture_arc`，维持 `Tier1ZeroLayout` 与 GPU `PartialRedraw`；
//! 4. **激活态实时与尾帧保底主帧 ROI Blit 调度**：[`ActivePreviewCaptureScheduler`] 在切页首帧
//!    与离散内容变更时以 `0 ms` 零延迟立即捕获；连续高频变更默认按悬停/活跃播放 `33 ms`（`<= 30 Hz`）
//!    与后台激活页 `100 ms`（`<= 10 Hz`）节流（支持配置 `0 ms` 逐帧 1:1 实时捕获），并通过
//!    `pending_trailing_capture` 与 `next_deadline_ms()` 保证尾帧必达且静止即停表；
//! 5. **通用生命周期治理**：提供 [`PreviewCaptureGate`] 准入回调、`invalidate(key)`、单帧归零
//!    `purge_all()`、外部显存压力动态收紧回调，以及主题、DPI、Resize 与 `DeviceLost` 自动失效。

use std::collections::VecDeque;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rustc_hash::FxHashMap;
use unbound_gpu::{
    DEFAULT_PRE_OVERLAY_Z_CUTOFF, MAX_PREVIEW_SNAPSHOT_HEIGHT, MAX_PREVIEW_SNAPSHOT_WIDTH,
    PostFrameRoiCaptureRequest, PostFrameRoiCaptureResult, SharedSnapshotTexture,
};

use crate::assets::{AssetHub, ExternalTextureHandle, StaticSdrPreviewSlot};

/// 托管快照缓存池默认显存字节硬顶（`16 MiB`）。
pub const DEFAULT_SNAPSHOT_POOL_MAX_BYTES: usize = 16 * 1024 * 1024;

/// 托管快照缓存池 Bindless 槽位绝对硬顶（`<= 48` 槽，占全局 512 槽 `< 10%`）。
pub const MAX_SNAPSHOT_POOL_SLOTS: usize = 48;

/// 切入新激活页后触发首帧捕获的默认延迟（`0 ms`：首帧与离散变化零延迟即捕）。
pub const DEFAULT_ACTIVE_STABLE_DELAY_MS: f64 = 0.0;

/// 后台非悬停激活页连续内容脏变更的最小重捕间隔（`100 ms` 对应 `<= 10 Hz`）。
pub const DEFAULT_DIRTY_CAPTURE_MIN_INTERVAL_MS: f64 = 100.0;

/// 悬停当前激活页或活跃播放态连续内容脏变更的最小重捕间隔（`33 ms` 对应 `<= 30 Hz`）。
pub const DEFAULT_ACTIVE_HOVER_OR_PLAYBACK_MIN_INTERVAL_MS: f64 = 33.0;

/// `SharedSnapshotTexture`（`B8G8R8A8_SRGB`）每像素显存字节数。
pub const SNAPSHOT_BYTES_PER_PIXEL: usize = 4;

/// 托管快照缓存键（框架层通用无语义 64 位键）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct SnapshotCacheKey(pub u64);

impl SnapshotCacheKey {
    /// 以原始 `u64` 构造快照缓存键。
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// 返回底层原始 `u64` 键值。
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

impl From<u64> for SnapshotCacheKey {
    fn from(value: u64) -> Self {
        Self(value)
    }
}

impl From<SnapshotCacheKey> for u64 {
    fn from(value: SnapshotCacheKey) -> Self {
        value.0
    }
}

/// 将 DPI 缩放倍率量化为百分之一整数分桶（例如 `1.5 -> 150`），屏蔽浮点微小抖动。
#[must_use]
pub fn dpi_scale_to_bucket(dpi_scale: f32) -> u32 {
    if !dpi_scale.is_finite() || dpi_scale <= 0.0 {
        return 100;
    }
    (dpi_scale.clamp(0.5, 4.0) * 100.0).round() as u32
}

/// 将逻辑视口尺寸量化为整数分桶 `(w, h)`，用于 Resize 自动失效比对。
#[must_use]
pub fn viewport_to_bucket(viewport_logical: [f32; 2]) -> (u32, u32) {
    let w = if viewport_logical[0].is_finite() {
        viewport_logical[0].max(0.0).round() as u32
    } else {
        0
    };
    let h = if viewport_logical[1].is_finite() {
        viewport_logical[1].max(0.0).round() as u32
    } else {
        0
    };
    (w, h)
}

/// 快照捕获时的渲染环境指纹（用于主题、DPI、Resize 与 `DeviceLost` 自动失效判定）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct SnapshotEnvironment {
    /// 主题世代号（亮暗切换或主题变更时递增）。
    pub theme_generation: u64,
    /// DPI 缩放分桶（百分之一整数）。
    pub dpi_bucket: u32,
    /// 窗口逻辑视口尺寸分桶 `(width, height)`。
    pub viewport_bucket: (u32, u32),
    /// GPU 设备世代号（`DeviceLost` 发生时递增）。
    pub device_epoch: u64,
}

impl SnapshotEnvironment {
    /// 从窗口主题世代、DPI 缩放倍率、逻辑视口与设备世代构建环境指纹。
    #[must_use]
    pub fn from_window_metrics(
        theme_generation: u64,
        dpi_scale: f32,
        viewport_logical: [f32; 2],
        device_epoch: u64,
    ) -> Self {
        Self {
            theme_generation,
            dpi_bucket: dpi_scale_to_bucket(dpi_scale),
            viewport_bucket: viewport_to_bucket(viewport_logical),
            device_epoch,
        }
    }
}

/// 缓存池中单条快照的时效状态。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SnapshotEntryStatus {
    /// 与当前主题、DPI、视口尺寸及设备世代完全匹配的新鲜热快照。
    Fresh,
    /// 主题、DPI 或视口尺寸已变化；旧纹理仍位于当前有效 GPU 设备世代内，
    /// 可平滑退化或等待后台重捕，避免闪黑。
    Stale,
}

/// 通用预览捕获准入拦截回调接口（严守框架中立与零业务耦合）。
///
/// 返回 `true` 允许捕获并入池；返回 `false` 立即拒捕短路，绝不触发主帧 ROI Blit 或入池。
pub trait PreviewCaptureGate: Send + Sync {
    /// 判断指定缓存键当前是否允许执行捕获与缓存读写。
    fn allow_capture(&self, key: SnapshotCacheKey) -> bool;
}

impl<F> PreviewCaptureGate for F
where
    F: Fn(SnapshotCacheKey) -> bool + Send + Sync,
{
    fn allow_capture(&self, key: SnapshotCacheKey) -> bool {
        (self)(key)
    }
}

/// 外部显存压力动态字节预算回调接口。
///
/// 返回当前允许的最大快照缓存池显存字节数（如 `16 MiB → 8 MiB → 4 MiB → 0 B`）。
pub trait MemoryPressureBudgetCallback: Send + Sync {
    /// 查询当前动态字节上限。
    fn current_max_bytes(&self) -> usize;
}

impl<F> MemoryPressureBudgetCallback for F
where
    F: Fn() -> usize + Send + Sync,
{
    fn current_max_bytes(&self) -> usize {
        (self)()
    }
}

/// [`SnapshotCachePool`] 双硬顶配置。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct SnapshotCachePoolConfig {
    /// 显存字节硬顶（默认 `16 MiB`）。
    pub max_bytes: usize,
    /// Bindless 槽位硬顶（自动硬夹紧 `<= 48` 槽）。
    pub max_slots: usize,
}

impl Default for SnapshotCachePoolConfig {
    fn default() -> Self {
        Self {
            max_bytes: DEFAULT_SNAPSHOT_POOL_MAX_BYTES,
            max_slots: MAX_SNAPSHOT_POOL_SLOTS,
        }
    }
}

impl SnapshotCachePoolConfig {
    /// 构造带双硬顶约束的缓存池配置（`max_slots` 自动夹紧不超过 [`MAX_SNAPSHOT_POOL_SLOTS`]）。
    #[must_use]
    pub const fn new(max_bytes: usize, max_slots: usize) -> Self {
        let clamped_slots = if max_slots > MAX_SNAPSHOT_POOL_SLOTS {
            MAX_SNAPSHOT_POOL_SLOTS
        } else {
            max_slots
        };
        Self {
            max_bytes,
            max_slots: clamped_slots,
        }
    }

    /// 返回经硬顶夹紧后的最大 Bindless 槽位数（保证 `<= 48`）。
    #[must_use]
    pub const fn clamped_max_slots(self) -> usize {
        if self.max_slots > MAX_SNAPSHOT_POOL_SLOTS {
            MAX_SNAPSHOT_POOL_SLOTS
        } else {
            self.max_slots
        }
    }
}

/// [`SnapshotCachePool`] 运行时统计与水位观测快照。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub struct SnapshotCachePoolStats {
    /// 当前驻留池内的估算显存字节数。
    pub used_bytes: usize,
    /// 当前占用的 Bindless 槽位计数。
    pub used_slots: usize,
    /// 配置的基础显存字节硬顶。
    pub max_bytes: usize,
    /// 结合外部显存压力收紧后的实际生效字节硬顶。
    pub effective_max_bytes: usize,
    /// 生效的 Bindless 槽位硬顶（`<= 48`）。
    pub max_slots: usize,
    /// 处于 [`SnapshotEntryStatus::Fresh`] 状态的条目数。
    pub fresh_entries: usize,
    /// 处于 [`SnapshotEntryStatus::Stale`] 状态的条目数。
    pub stale_entries: usize,
    /// 等待渲染宿主经 `DeferredDestroyQueue` 延迟销毁的旧纹理数量。
    pub pending_retired_textures: usize,
    /// `purge_all` 累计世代号（用于拦截在途过期捕获回灌）。
    pub purge_epoch: u64,
    /// GPU 设备世代号（`DeviceLost` 时递增）。
    pub device_epoch: u64,
    /// 当前是否处于 `DeviceLost` 恢复窗口。
    pub recovering_from_device_lost: bool,
    /// 累计新插入次数。
    pub total_inserts: u64,
    /// 累计同键原位覆写次数。
    pub total_in_place_overwrites: u64,
    /// 累计 LRU 淘汰次数。
    pub total_lru_evictions: u64,
    /// 累计准入回调拒捕短路次数。
    pub total_gate_denials: u64,
    /// 累计 `purge_all` 调用次数。
    pub total_purges: u64,
}

/// 向 [`SnapshotCachePool`] 写入快照的返回结果。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SnapshotInsertOutcome {
    /// 新建条目入池。
    Inserted {
        /// 新条目世代号。
        generation: u64,
        /// 本次入池因双硬顶触发的 LRU 淘汰条目数。
        evicted_count: usize,
    },
    /// 同键原位覆写（供窗口侧维持同一 Bindless 槽位与纯 `PAINT` 脏区）。
    OverwrittenInPlace {
        /// 递增后的条目世代号。
        generation: u64,
        /// 本次覆写因双硬顶触发的 LRU 淘汰条目数。
        evicted_count: usize,
    },
    /// 被 [`PreviewCaptureGate`] 拒绝，纹理已安全退役且未入池。
    DeniedByGate,
    /// 单张纹理超过当前有效字节硬顶或槽位硬顶为 `0`，纹理已安全退役且未入池。
    RejectedOverBudget,
    /// 纹理所属设备世代已因 `DeviceLost` 过期或池正处于恢复期，已丢弃。
    RejectedStaleDevice,
}

/// 缓存池命中结果（携带跨窗零拷贝共享的 `Arc<SharedSnapshotTexture>`）。
#[derive(Clone, Debug)]
pub struct SnapshotCacheHit {
    /// 命中的缓存键。
    pub key: SnapshotCacheKey,
    /// 跨窗零拷贝共享 GPU 快照纹理。
    pub texture: Arc<SharedSnapshotTexture>,
    /// 单条目内容世代号（原位覆写时递增）。
    pub generation: u64,
    /// 上层内容修订号。
    pub content_revision: u64,
    /// 物理像素尺寸 `(width, height)`。
    pub physical_size: (u32, u32),
    /// 逻辑尺寸 `[width, height]`（dp）。
    pub logical_size: [f32; 2],
    /// 捕获时 DPI 缩放倍率。
    pub dpi_scale: f32,
    /// 估算显存字节数。
    pub byte_size: usize,
    /// 当前条目时效状态（`Fresh` 或 `Stale`）。
    pub status: SnapshotEntryStatus,
    /// 捕获时的环境指纹。
    pub env: SnapshotEnvironment,
}

#[derive(Clone, Debug)]
enum StoredPayload {
    Gpu(Arc<SharedSnapshotTexture>),
    #[cfg(test)]
    Virtual {
        width: u32,
        height: u32,
        logical_size: [f32; 2],
        dpi_scale: f32,
    },
}

impl StoredPayload {
    fn physical_size(&self) -> (u32, u32) {
        match self {
            Self::Gpu(tex) => tex.physical_size(),
            #[cfg(test)]
            Self::Virtual { width, height, .. } => (*width, *height),
        }
    }

    fn logical_size(&self) -> [f32; 2] {
        match self {
            Self::Gpu(tex) => tex.logical_size(),
            #[cfg(test)]
            Self::Virtual { logical_size, .. } => *logical_size,
        }
    }

    fn dpi_scale(&self) -> f32 {
        match self {
            Self::Gpu(tex) => tex.dpi_scale(),
            #[cfg(test)]
            Self::Virtual { dpi_scale, .. } => *dpi_scale,
        }
    }

    fn byte_size(&self) -> usize {
        let (w, h) = self.physical_size();
        (w as usize)
            .saturating_mul(h as usize)
            .saturating_mul(SNAPSHOT_BYTES_PER_PIXEL)
    }

    fn as_gpu(&self) -> Option<Arc<SharedSnapshotTexture>> {
        match self {
            Self::Gpu(tex) => Some(Arc::clone(tex)),
            #[cfg(test)]
            Self::Virtual { .. } => None,
        }
    }
}

#[derive(Clone, Debug)]
struct PoolEntry {
    payload: StoredPayload,
    generation: u64,
    content_revision: u64,
    byte_size: usize,
    status: SnapshotEntryStatus,
    env: SnapshotEnvironment,
}

struct RetiredSnapshotPayload {
    texture: Arc<SharedSnapshotTexture>,
    recyclable: bool,
}

struct SnapshotCachePoolInner {
    config: SnapshotCachePoolConfig,
    /// 主动设置的显存压力字节上限覆盖（`None` 表示不收紧）。
    pressure_override_bytes: Option<usize>,
    /// 外部显存压力动态字节预算回调。
    pressure_callback: Option<Arc<dyn MemoryPressureBudgetCallback>>,
    /// 通用捕获准入拦截回调。
    capture_gate: Option<Arc<dyn PreviewCaptureGate>>,
    /// 当前活跃条目表。
    entries: FxHashMap<SnapshotCacheKey, PoolEntry>,
    /// 严格 LRU 队列：队头为最久未使用（优先淘汰），队尾为最新使用（MRU）。
    lru_order: VecDeque<SnapshotCacheKey>,
    /// 当前总显存字节计数。
    used_bytes: usize,
    /// 下一个条目世代号。
    next_generation: u64,
    /// `purge_all` 累计世代号。
    purge_epoch: u64,
    /// GPU 设备世代号（`DeviceLost` 时递增）。
    device_epoch: u64,
    /// 是否正处于 `DeviceLost` 恢复窗口。
    recovering_from_device_lost: bool,
    /// 当前环境基线。
    current_env: SnapshotEnvironment,
    /// 待渲染宿主经 `DeferredDestroyQueue` 延迟销毁的旧 GPU 纹理队列。
    retired_textures: Vec<RetiredSnapshotPayload>,
    total_inserts: u64,
    total_in_place_overwrites: u64,
    total_lru_evictions: u64,
    total_gate_denials: u64,
    total_purges: u64,
}

impl SnapshotCachePoolInner {
    fn new(config: SnapshotCachePoolConfig) -> Self {
        let config = SnapshotCachePoolConfig::new(config.max_bytes, config.max_slots);
        Self {
            config,
            pressure_override_bytes: None,
            pressure_callback: None,
            capture_gate: None,
            entries: FxHashMap::default(),
            lru_order: VecDeque::new(),
            used_bytes: 0,
            next_generation: 1,
            purge_epoch: 0,
            device_epoch: 0,
            recovering_from_device_lost: false,
            current_env: SnapshotEnvironment::default(),
            retired_textures: Vec::new(),
            total_inserts: 0,
            total_in_place_overwrites: 0,
            total_lru_evictions: 0,
            total_gate_denials: 0,
            total_purges: 0,
        }
    }

    fn effective_max_bytes(&self) -> usize {
        let mut limit = self.config.max_bytes;
        if let Some(override_bytes) = self.pressure_override_bytes {
            limit = limit.min(override_bytes);
        }
        if let Some(cb) = self.pressure_callback.as_ref() {
            limit = limit.min(cb.current_max_bytes());
        }
        limit
    }

    fn max_slots(&self) -> usize {
        self.config.clamped_max_slots()
    }

    fn alloc_generation(&mut self) -> u64 {
        let generation = self.next_generation;
        self.next_generation = self.next_generation.wrapping_add(1).max(1);
        generation
    }

    fn retire_payload(&mut self, payload: StoredPayload) {
        self.retire_payload_with_recycle(payload, true);
    }

    fn retire_payload_with_recycle(&mut self, payload: StoredPayload, recyclable: bool) {
        if let Some(texture) = payload.as_gpu() {
            self.retired_textures.push(RetiredSnapshotPayload {
                texture,
                recyclable,
            });
        }
    }

    fn touch_lru(&mut self, key: SnapshotCacheKey) {
        if let Some(pos) = self.lru_order.iter().position(|k| *k == key) {
            self.lru_order.remove(pos);
        }
        self.lru_order.push_back(key);
    }

    fn remove_entry_and_retire(&mut self, key: SnapshotCacheKey) -> bool {
        let Some(entry) = self.entries.remove(&key) else {
            return false;
        };
        if let Some(pos) = self.lru_order.iter().position(|k| *k == key) {
            self.lru_order.remove(pos);
        }
        self.used_bytes = self.used_bytes.saturating_sub(entry.byte_size);
        self.retire_payload(entry.payload);
        true
    }

    fn enforce_dual_caps(&mut self, effective_max_bytes: usize) -> usize {
        let max_slots = self.max_slots();
        let mut evicted = 0usize;
        while self.used_bytes > effective_max_bytes || self.entries.len() > max_slots {
            let Some(oldest_key) = self.lru_order.pop_front() else {
                break;
            };
            if let Some(entry) = self.entries.remove(&oldest_key) {
                self.used_bytes = self.used_bytes.saturating_sub(entry.byte_size);
                self.retire_payload(entry.payload);
                evicted += 1;
                self.total_lru_evictions += 1;
            }
        }
        evicted
    }

    fn insert_payload(
        &mut self,
        key: SnapshotCacheKey,
        payload: StoredPayload,
        content_revision: u64,
        env: SnapshotEnvironment,
    ) -> SnapshotInsertOutcome {
        if self.recovering_from_device_lost || env.device_epoch != self.device_epoch {
            self.retire_payload(payload);
            return SnapshotInsertOutcome::RejectedStaleDevice;
        }
        if let Some(gate) = self.capture_gate.as_ref()
            && !gate.allow_capture(key)
        {
            self.total_gate_denials += 1;
            self.retire_payload(payload);
            return SnapshotInsertOutcome::DeniedByGate;
        }

        let effective_max_bytes = self.effective_max_bytes();
        let byte_size = payload.byte_size();
        if byte_size > effective_max_bytes || self.max_slots() == 0 {
            let _ = self.remove_entry_and_retire(key);
            let _ = self.enforce_dual_caps(effective_max_bytes);
            self.retire_payload(payload);
            return SnapshotInsertOutcome::RejectedOverBudget;
        }

        let status = if (self.current_env.theme_generation != 0
            && env.theme_generation != self.current_env.theme_generation)
            || (self.current_env.dpi_bucket != 0 && env.dpi_bucket != self.current_env.dpi_bucket)
            || (self.current_env.viewport_bucket != (0, 0)
                && env.viewport_bucket != self.current_env.viewport_bucket)
        {
            SnapshotEntryStatus::Stale
        } else {
            SnapshotEntryStatus::Fresh
        };

        let generation = self.alloc_generation();
        if let Some(old_entry) = self.entries.insert(
            key,
            PoolEntry {
                payload,
                generation,
                content_revision,
                byte_size,
                status,
                env,
            },
        ) {
            self.used_bytes = self
                .used_bytes
                .saturating_sub(old_entry.byte_size)
                .saturating_add(byte_size);
            self.retire_payload(old_entry.payload);
            self.touch_lru(key);
            self.total_in_place_overwrites += 1;
            let evicted_count = self.enforce_dual_caps(effective_max_bytes);
            SnapshotInsertOutcome::OverwrittenInPlace {
                generation,
                evicted_count,
            }
        } else {
            self.used_bytes = self.used_bytes.saturating_add(byte_size);
            self.touch_lru(key);
            self.total_inserts += 1;
            let evicted_count = self.enforce_dual_caps(effective_max_bytes);
            SnapshotInsertOutcome::Inserted {
                generation,
                evicted_count,
            }
        }
    }
}

/// 进程级跨窗共享托管快照缓存池（ADR-0133）。
///
/// 轻量可克隆句柄，多个窗口（共享同 `Arc<Gpu>`）持有同一池的克隆即可实现零拷贝采样、
/// 统一双硬顶 LRU 淘汰与跨窗联动清零。
#[derive(Clone)]
pub struct SnapshotCachePool {
    inner: Arc<Mutex<SnapshotCachePoolInner>>,
}

impl fmt::Debug for SnapshotCachePool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let stats = self.stats();
        f.debug_struct("SnapshotCachePool")
            .field("used_bytes", &stats.used_bytes)
            .field("used_slots", &stats.used_slots)
            .field("effective_max_bytes", &stats.effective_max_bytes)
            .field("max_slots", &stats.max_slots)
            .field("purge_epoch", &stats.purge_epoch)
            .field("device_epoch", &stats.device_epoch)
            .finish()
    }
}

impl Default for SnapshotCachePool {
    fn default() -> Self {
        Self::with_defaults()
    }
}

impl SnapshotCachePool {
    /// 以指定双硬顶配置创建进程级跨窗共享快照缓存池。
    #[must_use]
    pub fn new(config: SnapshotCachePoolConfig) -> Self {
        Self {
            inner: Arc::new(Mutex::new(SnapshotCachePoolInner::new(config))),
        }
    }

    /// 以默认配置（`16 MiB` 字节硬顶 + `48` Bindless 槽位硬顶）创建缓存池。
    #[must_use]
    pub fn with_defaults() -> Self {
        Self::new(SnapshotCachePoolConfig::default())
    }

    /// 注册或替换通用捕获准入拦截回调 [`PreviewCaptureGate`]。
    pub fn set_capture_gate(&self, gate: Arc<dyn PreviewCaptureGate>) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.capture_gate = Some(gate);
    }

    /// 清除已注册的捕获准入拦截回调（恢复默认全放行）。
    pub fn clear_capture_gate(&self) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.capture_gate = None;
    }

    /// 检查指定缓存键当前是否通过准入拦截回调。
    #[must_use]
    pub fn is_capture_allowed(&self, key: SnapshotCacheKey) -> bool {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner
            .capture_gate
            .as_ref()
            .is_none_or(|gate| gate.allow_capture(key))
    }

    /// 注册外部显存压力动态字节预算回调，并立即按最新上限执行一次 LRU 收紧。
    pub fn set_memory_pressure_budget_callback(
        &self,
        callback: Arc<dyn MemoryPressureBudgetCallback>,
    ) -> usize {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.pressure_callback = Some(callback);
        let limit = inner.effective_max_bytes();
        inner.enforce_dual_caps(limit)
    }

    /// 清除外部显存压力动态字节预算回调。
    pub fn clear_memory_pressure_budget_callback(&self) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.pressure_callback = None;
    }

    /// 主动下发外部显存压力字节上限（推模式），并立即按严格 LRU 淘汰超出预算的条目。
    ///
    /// 返回本次被淘汰的条目数量；传入 `0` 时立即将池内驻留快照清空归零。
    pub fn apply_memory_pressure_budget(&self, max_bytes: usize) -> usize {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.pressure_override_bytes = Some(max_bytes);
        let limit = inner.effective_max_bytes();
        inner.enforce_dual_caps(limit)
    }

    /// 解除主动设置的显存压力上限覆盖（恢复至基础配置与动态回调的较小值）。
    pub fn clear_memory_pressure_budget(&self) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.pressure_override_bytes = None;
    }

    /// 立即轮询动态显存压力回调并收紧缓存池，返回本次被淘汰的条目数。
    pub fn refresh_memory_budget(&self) -> usize {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let limit = inner.effective_max_bytes();
        inner.enforce_dual_caps(limit)
    }

    /// 将新捕获的 [`SharedSnapshotTexture`] 插入或原位覆写入池。
    pub fn insert_or_overwrite(
        &self,
        key: SnapshotCacheKey,
        texture: SharedSnapshotTexture,
        content_revision: u64,
        env: SnapshotEnvironment,
    ) -> SnapshotInsertOutcome {
        self.insert_or_overwrite_arc(key, Arc::new(texture), content_revision, env)
    }

    /// 将跨窗共享 `Arc<SharedSnapshotTexture>` 插入或原位覆写入池。
    pub fn insert_or_overwrite_arc(
        &self,
        key: SnapshotCacheKey,
        texture: Arc<SharedSnapshotTexture>,
        content_revision: u64,
        env: SnapshotEnvironment,
    ) -> SnapshotInsertOutcome {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.insert_payload(key, StoredPayload::Gpu(texture), content_revision, env)
    }

    /// 查询并触碰 LRU（将命中键提升至 MRU），返回跨窗零拷贝共享快照命中信息。
    ///
    /// 若池正处于 `DeviceLost` 恢复期、条目不存在或未通过准入回调，返回 `None`。
    #[must_use]
    pub fn get(&self, key: SnapshotCacheKey) -> Option<SnapshotCacheHit> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if inner.recovering_from_device_lost {
            return None;
        }
        if let Some(gate) = inner.capture_gate.as_ref()
            && !gate.allow_capture(key)
        {
            return None;
        }
        let device_epoch = inner.device_epoch;
        let entry = inner.entries.get(&key)?.clone();
        if entry.env.device_epoch != device_epoch {
            return None;
        }
        let texture = entry.payload.as_gpu()?;
        inner.touch_lru(key);
        Some(SnapshotCacheHit {
            key,
            texture,
            generation: entry.generation,
            content_revision: entry.content_revision,
            physical_size: entry.payload.physical_size(),
            logical_size: entry.payload.logical_size(),
            dpi_scale: entry.payload.dpi_scale(),
            byte_size: entry.byte_size,
            status: entry.status,
            env: entry.env,
        })
    }

    /// 只读窥视条目（不改变 LRU 顺序），供窗口槽位同步与调度状态查询使用。
    #[must_use]
    pub fn peek(&self, key: SnapshotCacheKey) -> Option<SnapshotCacheHit> {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if inner.recovering_from_device_lost {
            return None;
        }
        let entry = inner.entries.get(&key)?;
        if entry.env.device_epoch != inner.device_epoch {
            return None;
        }
        let texture = entry.payload.as_gpu()?;
        Some(SnapshotCacheHit {
            key,
            texture,
            generation: entry.generation,
            content_revision: entry.content_revision,
            physical_size: entry.payload.physical_size(),
            logical_size: entry.payload.logical_size(),
            dpi_scale: entry.payload.dpi_scale(),
            byte_size: entry.byte_size,
            status: entry.status,
            env: entry.env,
        })
    }

    /// 查询指定键当前是否驻留于池中及其时效状态与内容修订号（不触碰 LRU）。
    #[must_use]
    pub fn entry_status_and_revision(
        &self,
        key: SnapshotCacheKey,
    ) -> Option<(SnapshotEntryStatus, u64)> {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if inner.recovering_from_device_lost {
            return None;
        }
        let entry = inner.entries.get(&key)?;
        if entry.env.device_epoch != inner.device_epoch {
            return None;
        }
        Some((entry.status, entry.content_revision))
    }

    /// 精确失效并移除指定缓存键，立即扣减显存与槽位计数，并将旧纹理排入延迟销毁队列。
    pub fn invalidate(&self, key: SnapshotCacheKey) -> bool {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.remove_entry_and_retire(key)
    }

    /// 立即清空池中全部快照条目，1 帧内将显存字节计数与槽位计数双双归零。
    ///
    /// 同时递增 `purge_epoch` 以拦截任何在途未提交捕获回灌，并将旧纹理排入延迟销毁队列。
    pub fn purge_all(&self) -> usize {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let purged = inner.entries.len();
        let drained: Vec<_> = inner.entries.drain().map(|(_, e)| e.payload).collect();
        for payload in drained {
            inner.retire_payload_with_recycle(payload, false);
        }
        inner.lru_order.clear();
        inner.used_bytes = 0;
        inner.purge_epoch = inner.purge_epoch.wrapping_add(1);
        inner.total_purges += 1;
        purged
    }

    /// 主题切换通知：将所有主题世代不匹配的条目标记为 [`SnapshotEntryStatus::Stale`]（平滑过渡不闪黑）。
    pub fn on_theme_changed(&self, new_theme_generation: u64) -> usize {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.current_env.theme_generation = new_theme_generation;
        let mut staled = 0usize;
        for entry in inner.entries.values_mut() {
            if entry.env.theme_generation != new_theme_generation
                && entry.status == SnapshotEntryStatus::Fresh
            {
                entry.status = SnapshotEntryStatus::Stale;
                staled += 1;
            }
        }
        staled
    }

    /// DPI 变化通知：将所有 DPI 分桶不匹配的条目标记为 [`SnapshotEntryStatus::Stale`]。
    pub fn on_dpi_changed(&self, new_dpi_scale: f32) -> usize {
        let new_bucket = dpi_scale_to_bucket(new_dpi_scale);
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.current_env.dpi_bucket = new_bucket;
        let mut staled = 0usize;
        for entry in inner.entries.values_mut() {
            if entry.env.dpi_bucket != new_bucket && entry.status == SnapshotEntryStatus::Fresh {
                entry.status = SnapshotEntryStatus::Stale;
                staled += 1;
            }
        }
        staled
    }

    /// 窗口 Resize 通知：将所有视口分桶不匹配的条目标记为 [`SnapshotEntryStatus::Stale`]。
    pub fn on_viewport_resized(&self, viewport_logical: [f32; 2]) -> usize {
        let new_bucket = viewport_to_bucket(viewport_logical);
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.current_env.viewport_bucket = new_bucket;
        let mut staled = 0usize;
        for entry in inner.entries.values_mut() {
            if entry.env.viewport_bucket != new_bucket && entry.status == SnapshotEntryStatus::Fresh
            {
                entry.status = SnapshotEntryStatus::Stale;
                staled += 1;
            }
        }
        staled
    }

    /// 一次性同步窗口主题世代、DPI 与逻辑视口，返回新标记为 `Stale` 的条目数。
    pub fn sync_environment(
        &self,
        theme_generation: u64,
        dpi_scale: f32,
        viewport_logical: [f32; 2],
    ) -> usize {
        let dpi_bucket = dpi_scale_to_bucket(dpi_scale);
        let viewport_bucket = viewport_to_bucket(viewport_logical);
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.current_env.theme_generation = theme_generation;
        inner.current_env.dpi_bucket = dpi_bucket;
        inner.current_env.viewport_bucket = viewport_bucket;
        let mut staled = 0usize;
        for entry in inner.entries.values_mut() {
            let mismatch = entry.env.theme_generation != theme_generation
                || entry.env.dpi_bucket != dpi_bucket
                || entry.env.viewport_bucket != viewport_bucket;
            if mismatch && entry.status == SnapshotEntryStatus::Fresh {
                entry.status = SnapshotEntryStatus::Stale;
                staled += 1;
            }
        }
        staled
    }

    /// GPU `DeviceLost` 失效通知：递增设备世代号、立即清空所有旧设备纹理并进入恢复期，
    /// 恢复期间查询统一返回 `None` 以便预览卡片平滑退化至 L3 元数据卡而不闪黑。
    pub fn on_device_lost(&self) -> usize {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let cleared = inner.entries.len();
        inner.entries.clear();
        inner.lru_order.clear();
        inner.used_bytes = 0;
        inner.retired_textures.clear();
        inner.device_epoch = inner.device_epoch.wrapping_add(1);
        inner.purge_epoch = inner.purge_epoch.wrapping_add(1);
        inner.current_env.device_epoch = inner.device_epoch;
        inner.recovering_from_device_lost = true;
        cleared
    }

    /// GPU `DeviceLost` 恢复完成通知：退出恢复窗口，允许新设备捕获的热快照重新入池。
    pub fn on_device_recovered(&self) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.recovering_from_device_lost = false;
    }

    /// 取出待延迟销毁的旧 GPU 纹理队列，由渲染宿主送入 `DeferredDestroyQueue`。
    #[must_use]
    pub fn drain_retired_textures(&self) -> Vec<Arc<SharedSnapshotTexture>> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        core::mem::take(&mut inner.retired_textures)
            .into_iter()
            .map(|item| item.texture)
            .collect()
    }

    /// 将一个 `Arc<SharedSnapshotTexture>` 安全退役到渲染器 `DeferredDestroyQueue`。
    ///
    /// 若当前为最后一个强引用，解包后交由 `renderer.retire_shared_snapshot_texture` 按
    /// `frames_in_flight` 延迟销毁；若仍有其他窗口持有共享引用，则仅释放本方引用，
    /// 由最终持有方在解绑时送入 `DeferredDestroyQueue`。
    pub fn retire_arc_to_renderer(
        renderer: &mut unbound_gpu::Renderer,
        snapshot: Arc<SharedSnapshotTexture>,
    ) {
        Self::retire_arc_to_renderer_with_recycle(renderer, snapshot, true);
    }

    fn retire_arc_to_renderer_with_recycle(
        renderer: &mut unbound_gpu::Renderer,
        snapshot: Arc<SharedSnapshotTexture>,
        recyclable: bool,
    ) {
        if let Ok(owned) = Arc::try_unwrap(snapshot) {
            if recyclable {
                renderer.retire_shared_snapshot_texture(owned);
            } else {
                renderer.retire_shared_snapshot_texture_non_recyclable(owned);
            }
        }
    }

    /// 将当前池中已排队的退役纹理全部送入渲染器 `DeferredDestroyQueue`。
    ///
    /// 由 [`Self::purge_all`] 退役的纹理会通过不可回池路径延迟销毁，确保多窗延迟解包
    /// 也不会在清空后重新回流至渲染器回收池。
    pub fn flush_retired_to_renderer(&self, renderer: &mut unbound_gpu::Renderer) {
        let drained = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            core::mem::take(&mut inner.retired_textures)
        };
        for item in drained {
            Self::retire_arc_to_renderer_with_recycle(renderer, item.texture, item.recyclable);
        }
    }

    /// 返回当前显存字节占用。
    #[must_use]
    pub fn used_bytes(&self) -> usize {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.used_bytes
    }

    /// 返回当前 Bindless 槽位占用数。
    #[must_use]
    pub fn used_slots(&self) -> usize {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.entries.len()
    }

    /// 返回当前生效的字节硬顶（已计入外部显存压力收紧）。
    #[must_use]
    pub fn effective_max_bytes(&self) -> usize {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.effective_max_bytes()
    }

    /// 返回生效的 Bindless 槽位硬顶（`<= 48`）。
    #[must_use]
    pub fn max_slots(&self) -> usize {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.max_slots()
    }

    /// 返回当前 `purge_epoch` 世代号。
    #[must_use]
    pub fn purge_epoch(&self) -> u64 {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.purge_epoch
    }

    /// 返回当前 GPU 设备世代号。
    #[must_use]
    pub fn device_epoch(&self) -> u64 {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.device_epoch
    }

    /// 返回当前是否处于 `DeviceLost` 恢复窗口。
    #[must_use]
    pub fn is_recovering_from_device_lost(&self) -> bool {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.recovering_from_device_lost
    }

    /// 返回当前池状态统计快照。
    #[must_use]
    pub fn stats(&self) -> SnapshotCachePoolStats {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut fresh_entries = 0usize;
        let mut stale_entries = 0usize;
        for entry in inner.entries.values() {
            match entry.status {
                SnapshotEntryStatus::Fresh => fresh_entries += 1,
                SnapshotEntryStatus::Stale => stale_entries += 1,
            }
        }
        SnapshotCachePoolStats {
            used_bytes: inner.used_bytes,
            used_slots: inner.entries.len(),
            max_bytes: inner.config.max_bytes,
            effective_max_bytes: inner.effective_max_bytes(),
            max_slots: inner.max_slots(),
            fresh_entries,
            stale_entries,
            pending_retired_textures: inner.retired_textures.len(),
            purge_epoch: inner.purge_epoch,
            device_epoch: inner.device_epoch,
            recovering_from_device_lost: inner.recovering_from_device_lost,
            total_inserts: inner.total_inserts,
            total_in_place_overwrites: inner.total_in_place_overwrites,
            total_lru_evictions: inner.total_lru_evictions,
            total_gate_denials: inner.total_gate_denials,
            total_purges: inner.total_purges,
        }
    }

    #[cfg(test)]
    fn insert_virtual_for_test(
        &self,
        key: SnapshotCacheKey,
        width: u32,
        height: u32,
        content_revision: u64,
        env: SnapshotEnvironment,
    ) -> SnapshotInsertOutcome {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.insert_payload(
            key,
            StoredPayload::Virtual {
                width,
                height,
                logical_size: [width as f32, height as f32],
                dpi_scale: 1.0,
            },
            content_revision,
            env,
        )
    }

    #[cfg(test)]
    fn touch_for_test(&self, key: SnapshotCacheKey) -> bool {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if inner.entries.contains_key(&key) {
            inner.touch_lru(key);
            true
        } else {
            false
        }
    }

    #[cfg(test)]
    fn contains_for_test(&self, key: SnapshotCacheKey) -> bool {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.entries.contains_key(&key)
    }
}

/// 单窗口对进程级 [`SnapshotCachePool`] 的本窗槽位同步统计。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub struct WindowSnapshotSyncReport {
    /// 本帧原位覆写的既有句柄数（触发纯 `PAINT` 脏区，保持 `Tier1ZeroLayout`）。
    pub overwritten_in_place: usize,
    /// 本帧因淘汰、`invalidate`、`purge_all` 或门控拦截而释放的 Bindless 槽位数。
    pub released_handles: usize,
    /// 是否因 `DeviceLost` 重置了本窗绑定表。
    pub reset_for_device_lost: bool,
}

/// 单窗口解析出的 L1 托管热快照句柄信息。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ResolvedSnapshotHandle {
    /// 本窗口 `AssetHub` 内的稳定托管外部纹理句柄。
    pub handle: ExternalTextureHandle,
    /// 快照时效状态（`Fresh` 或 `Stale`）。
    pub status: SnapshotEntryStatus,
    /// 物理像素尺寸 `(width, height)`。
    pub physical_size: (u32, u32),
    /// 逻辑尺寸 `[width, height]`（dp）。
    pub logical_size: [f32; 2],
    /// 捕获时 DPI 缩放倍率。
    pub dpi_scale: f32,
}

/// 三层预览来源解析结果（L1 主帧热快照 / L2 静态标准 SDR 外部纹理零拷贝 / L3 元数据兜底）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum ResolvedPreviewTexture {
    /// L1：命中托管 [`SnapshotCachePool`] 主帧 ROI Blit 热快照。
    L1WarmSnapshot(ResolvedSnapshotHandle),
    /// L2：命中已就绪静态标准 SDR 外部纹理，零拷贝复用既有 Bindless 槽位。
    L2StaticSdrExternal(StaticSdrPreviewSlot),
    /// L3：无可用纹理（冷页、恢复期、门控拒捕或未水合），退化为结构化元数据卡（不闪黑）。
    L3MetadataFallback,
}

/// 将 [`ResolvedPreviewTexture`] 结合当前窗口 [`AssetHub`] 实时就绪态解析为声明式
/// [`unbound_widgets::TabPreviewMedia`]。
///
/// 当 L1 热快照句柄仍处于 `Pending` 或尚未完成 Bindless 槽位绑定（`external_texture_slot` 返回 `None`）时，
/// 自动安全退化至 [`unbound_widgets::TabPreviewMedia::MetadataFallback`]（L3 结构化元数据卡），
/// 结构性杜绝首帧黑块。
#[must_use]
pub fn resolve_tab_preview_media(
    resolved: ResolvedPreviewTexture,
    assets: &AssetHub,
) -> unbound_widgets::TabPreviewMedia {
    match resolved {
        ResolvedPreviewTexture::L1WarmSnapshot(hit) => {
            match assets.external_texture_slot(hit.handle) {
                Some((slot, w, h)) if slot > 0 && w > 0 && h > 0 => {
                    let linear_source = assets.external_texture_is_hardware_srgb(hit.handle);
                    unbound_widgets::TabPreviewMedia::warm_snapshot(
                        slot,
                        [w, h],
                        linear_source,
                        hit.status == SnapshotEntryStatus::Stale,
                    )
                }
                _ => unbound_widgets::TabPreviewMedia::MetadataFallback,
            }
        }
        ResolvedPreviewTexture::L2StaticSdrExternal(sdr) => {
            unbound_widgets::TabPreviewMedia::static_sdr(
                sdr.slot,
                [sdr.width, sdr.height],
                sdr.hardware_srgb,
            )
        }
        ResolvedPreviewTexture::L3MetadataFallback => {
            unbound_widgets::TabPreviewMedia::MetadataFallback
        }
    }
}

#[derive(Copy, Clone, Debug)]
struct BoundWindowEntry {
    handle: ExternalTextureHandle,
    generation: u64,
}

/// 单窗口与共享 [`SnapshotCachePool`] 之间的 Bindless 槽位绑定器。
///
/// 负责将共享池中的跨窗零拷贝 `Arc<SharedSnapshotTexture>` 映射至本窗 [`AssetHub`]：
/// - 首次采样时绑定新槽位；
/// - 池内同键更新时调用 `overwrite_shared_snapshot_texture_arc` 原位覆写，保持槽位号不变、
///   命中 `Tier1ZeroLayout` 与 GPU `PartialRedraw` 纯 `PAINT` 脏区；
/// - 池内淘汰、`invalidate`、`purge_all` 或门控拒捕时，1 帧内释放本窗 Bindless 槽位。
pub struct WindowSnapshotPoolBinding {
    pool: SnapshotCachePool,
    bound_handles: FxHashMap<SnapshotCacheKey, BoundWindowEntry>,
    last_device_epoch: u64,
}

impl WindowSnapshotPoolBinding {
    /// 为当前窗口创建绑定至共享 [`SnapshotCachePool`] 的槽位同步器。
    #[must_use]
    pub fn new(pool: SnapshotCachePool) -> Self {
        let last_device_epoch = pool.device_epoch();
        Self {
            pool,
            bound_handles: FxHashMap::default(),
            last_device_epoch,
        }
    }

    /// 只读访问底层进程级共享 [`SnapshotCachePool`]。
    #[must_use]
    pub const fn pool(&self) -> &SnapshotCachePool {
        &self.pool
    }

    /// 返回本窗口当前已绑定的快照槽位数量。
    #[must_use]
    pub fn bound_slot_count(&self) -> usize {
        self.bound_handles.len()
    }

    /// 查询本窗口是否已绑定指定快照键。
    #[must_use]
    pub fn has_bound_key(&self, key: SnapshotCacheKey) -> bool {
        self.bound_handles.contains_key(&key)
    }

    /// 将本窗口所有已绑定快照句柄与共享 [`SnapshotCachePool`] 同步。
    ///
    /// 应在每帧 `AssetHub` 提交前调用，以确保 `purge_all()` / LRU 淘汰在 1 帧内释放槽位，
    /// 且跨窗原位更新在本窗仅触发纯 `PAINT` 局部脏区。
    pub fn sync_with_asset_hub(&mut self, asset_hub: &mut AssetHub) -> WindowSnapshotSyncReport {
        let mut report = WindowSnapshotSyncReport::default();
        let current_epoch = self.pool.device_epoch();
        if current_epoch != self.last_device_epoch {
            self.bound_handles.clear();
            self.last_device_epoch = current_epoch;
            report.reset_for_device_lost = true;
            return report;
        }
        if self.pool.is_recovering_from_device_lost() {
            for (_, entry) in self.bound_handles.drain() {
                let _ = asset_hub.release_external_texture(entry.handle);
                report.released_handles += 1;
            }
            return report;
        }

        let keys: Vec<SnapshotCacheKey> = self.bound_handles.keys().copied().collect();
        for key in keys {
            let Some(bound) = self.bound_handles.get(&key).copied() else {
                continue;
            };
            if !self.pool.is_capture_allowed(key) {
                let _ = asset_hub.release_external_texture(bound.handle);
                self.bound_handles.remove(&key);
                report.released_handles += 1;
                continue;
            }
            match self.pool.peek(key) {
                Some(hit) => {
                    if hit.generation != bound.generation {
                        if asset_hub
                            .overwrite_shared_snapshot_texture_arc(bound.handle, hit.texture)
                        {
                            if let Some(entry) = self.bound_handles.get_mut(&key) {
                                entry.generation = hit.generation;
                            }
                            report.overwritten_in_place += 1;
                        } else {
                            let _ = asset_hub.release_external_texture(bound.handle);
                            self.bound_handles.remove(&key);
                            report.released_handles += 1;
                        }
                    }
                }
                None => {
                    let _ = asset_hub.release_external_texture(bound.handle);
                    self.bound_handles.remove(&key);
                    report.released_handles += 1;
                }
            }
        }
        report
    }

    /// 解析并绑定指定键在本窗口的托管快照句柄（自动触碰 LRU 与原位覆写）。
    pub fn resolve_handle(
        &mut self,
        key: SnapshotCacheKey,
        asset_hub: &mut AssetHub,
    ) -> Option<ResolvedSnapshotHandle> {
        let current_epoch = self.pool.device_epoch();
        if current_epoch != self.last_device_epoch {
            self.bound_handles.clear();
            self.last_device_epoch = current_epoch;
        }
        let Some(hit) = self.pool.get(key) else {
            if let Some(bound) = self.bound_handles.remove(&key) {
                let _ = asset_hub.release_external_texture(bound.handle);
            }
            return None;
        };

        if let Some(bound) = self.bound_handles.get_mut(&key) {
            if bound.generation != hit.generation {
                if asset_hub.overwrite_shared_snapshot_texture_arc(bound.handle, hit.texture) {
                    bound.generation = hit.generation;
                } else {
                    let old_handle = bound.handle;
                    let _ = asset_hub.release_external_texture(old_handle);
                    let new_handle =
                        asset_hub.bind_shared_snapshot_texture_arc(self.pool.peek(key)?.texture);
                    bound.handle = new_handle;
                    bound.generation = hit.generation;
                }
            }
            return Some(ResolvedSnapshotHandle {
                handle: bound.handle,
                status: hit.status,
                physical_size: hit.physical_size,
                logical_size: hit.logical_size,
                dpi_scale: hit.dpi_scale,
            });
        }

        let handle = asset_hub.bind_shared_snapshot_texture_arc(hit.texture);
        self.bound_handles.insert(
            key,
            BoundWindowEntry {
                handle,
                generation: hit.generation,
            },
        );
        Some(ResolvedSnapshotHandle {
            handle,
            status: hit.status,
            physical_size: hit.physical_size,
            logical_size: hit.logical_size,
            dpi_scale: hit.dpi_scale,
        })
    }

    /// 统一解析三层预览纹理来源：优先 L1 托管热快照，其次 L2 静态标准 SDR 外部纹理零拷贝，
    /// 否则平滑退化至 L3 元数据兜底（门控拒绝时直接短路返回 L3）。
    pub fn resolve_preview_source(
        &mut self,
        key: SnapshotCacheKey,
        l2_candidate: Option<ExternalTextureHandle>,
        asset_hub: &mut AssetHub,
    ) -> ResolvedPreviewTexture {
        if !self.pool.is_capture_allowed(key) {
            if let Some(bound) = self.bound_handles.remove(&key) {
                let _ = asset_hub.release_external_texture(bound.handle);
            }
            return ResolvedPreviewTexture::L3MetadataFallback;
        }
        if let Some(l1) = self.resolve_handle(key, asset_hub) {
            return ResolvedPreviewTexture::L1WarmSnapshot(l1);
        }
        if let Some(ext_handle) = l2_candidate
            && let Some(slot) = asset_hub.query_static_sdr_preview_slot(ext_handle)
        {
            return ResolvedPreviewTexture::L2StaticSdrExternal(slot);
        }
        ResolvedPreviewTexture::L3MetadataFallback
    }

    /// 窗口响应 `DeviceLost` 时清空本窗绑定表并同步通知共享池。
    pub fn on_device_lost(&mut self) {
        self.bound_handles.clear();
        let _ = self.pool.on_device_lost();
        self.last_device_epoch = self.pool.device_epoch();
    }

    /// 释放本窗口当前绑定的全部快照句柄（窗口关闭或主动分离池时调用）。
    pub fn release_all(&mut self, asset_hub: &mut AssetHub) {
        for (_, entry) in self.bound_handles.drain() {
            let _ = asset_hub.release_external_texture(entry.handle);
        }
    }
}

/// 激活态主帧后 ROI Blit 捕获调度配置。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ActivePreviewCaptureConfig {
    /// 切入新激活页后触发首帧捕获的延迟（毫秒，默认 `0 ms` 即捕）。
    pub stable_delay_ms: f64,
    /// 后台非悬停激活页连续脏变更节流最小间隔（毫秒，默认 `100 ms` 即 `<= 10 Hz`；设为 `0.0` 启用逐帧实时）。
    pub dirty_min_interval_ms: f64,
    /// 悬停当前激活页或活跃播放态连续脏变更节流最小间隔（毫秒，默认 `33 ms` 即 `<= 30 Hz`；设为 `0.0` 启用逐帧实时）。
    pub active_hover_or_playback_min_interval_ms: f64,
}

impl Default for ActivePreviewCaptureConfig {
    fn default() -> Self {
        Self {
            stable_delay_ms: DEFAULT_ACTIVE_STABLE_DELAY_MS,
            dirty_min_interval_ms: DEFAULT_DIRTY_CAPTURE_MIN_INTERVAL_MS,
            active_hover_or_playback_min_interval_ms:
                DEFAULT_ACTIVE_HOVER_OR_PLAYBACK_MIN_INTERVAL_MS,
        }
    }
}

impl ActivePreviewCaptureConfig {
    /// 构造 `0 ms` 逐帧 1:1 实时捕获配置（仍严格受静止零捕获与内容层脏检测门控）。
    #[must_use]
    pub const fn realtime() -> Self {
        Self {
            stable_delay_ms: 0.0,
            dirty_min_interval_ms: 0.0,
            active_hover_or_playback_min_interval_ms: 0.0,
        }
    }
}

/// 供 [`crate::AppRuntime`] 托管实时悬停预览闭环使用的声明式捕获目标描述（ADR-0133）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ActivePreviewCaptureTarget {
    /// 当前激活页对应的快照缓存键。
    pub active_key: SnapshotCacheKey,
    /// 目标内容区逻辑矩形 `[x, y, width, height]`（dp）。
    pub roi_logical: [f32; 4],
    /// 可选显式内容修订号（与运行时自动计算的内容层修订指纹合并为统一内容代次）。
    pub content_revision: Option<u64>,
    /// 指针是否正悬停在当前激活页标签上（放宽连续变化节流至默认 `33 ms`）。
    pub hovering_active_tab: bool,
    /// 当前激活页是否处于活跃播放态（放宽连续变化节流至默认 `33 ms` 并允许持续跟进）。
    pub active_playback: bool,
    /// 可选自定义目标最大物理尺寸（自动封顶 `<= 768×768`）。
    pub max_target_size: Option<(u32, u32)>,
    /// 预浮层深度截断阈值（默认 `Some(DEFAULT_PRE_OVERLAY_Z_CUTOFF)` 即 `1000`；`None` 仅用于显式全帧截屏）。
    pub max_z_cutoff: Option<u16>,
}

impl ActivePreviewCaptureTarget {
    /// 以缓存键和内容区逻辑矩形构造声明式捕获目标（默认启用 `1000` 预浮层截断）。
    #[must_use]
    pub const fn new(active_key: SnapshotCacheKey, roi_logical: [f32; 4]) -> Self {
        Self {
            active_key,
            roi_logical,
            content_revision: None,
            hovering_active_tab: false,
            active_playback: false,
            max_target_size: None,
            max_z_cutoff: Some(DEFAULT_PRE_OVERLAY_Z_CUTOFF),
        }
    }

    /// 附加可选显式内容修订号（将与运行时自动内容层指纹合并）。
    #[must_use]
    pub const fn with_content_revision(mut self, revision: u64) -> Self {
        self.content_revision = Some(revision);
        self
    }

    /// 标记指针当前是否悬停在激活页标签上。
    #[must_use]
    pub const fn with_hovering_active_tab(mut self, hovering: bool) -> Self {
        self.hovering_active_tab = hovering;
        self
    }

    /// 标记当前激活页是否处于活跃播放态。
    #[must_use]
    pub const fn with_active_playback(mut self, active_playback: bool) -> Self {
        self.active_playback = active_playback;
        self
    }

    /// 设置自定义目标最大物理尺寸（自动封顶 `<= 768×768`）。
    #[must_use]
    pub const fn with_max_target_size(mut self, width: u32, height: u32) -> Self {
        self.max_target_size = Some((width, height));
        self
    }

    /// 覆写预浮层截断深度（默认 `Some(DEFAULT_PRE_OVERLAY_Z_CUTOFF)`，`None` 表示全帧截屏）。
    #[must_use]
    pub const fn with_max_z_cutoff(mut self, max_z_cutoff: Option<u16>) -> Self {
        self.max_z_cutoff = max_z_cutoff;
        self
    }
}

/// 单帧主帧 ROI Blit 捕获调度输入。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ActiveCaptureInput {
    /// 当前激活页对应的缓存键。
    pub active_key: SnapshotCacheKey,
    /// 当前激活页的内容修订号（内容脏变更时变化）。
    pub content_revision: u64,
    /// 目标内容区逻辑矩形 `[x, y, width, height]`（dp）。
    pub roi_logical: [f32; 4],
    /// 当前窗口逻辑视口 `[width, height]`（dp）。
    pub viewport_logical: [f32; 2],
    /// 当前窗口有效 DPI 缩放倍率。
    pub dpi_scale: f32,
    /// 当前主题世代号。
    pub theme_generation: u64,
    /// 指针是否正悬停在当前激活页标签上（放宽连续变化节流至 `<= 30 Hz`）。
    pub hovering_active_tab: bool,
    /// 当前激活页是否处于活跃播放态（放宽连续变化节流至 `<= 30 Hz` 并允许持续跟进）。
    pub active_playback: bool,
    /// 当前单调时间戳（毫秒）。
    pub now_ms: f64,
    /// 可选自定义目标最大物理尺寸（仍自动封顶 `<= 768×768`）。
    pub max_target_size: Option<(u32, u32)>,
    /// 预浮层深度截断阈值（默认 `Some(DEFAULT_PRE_OVERLAY_Z_CUTOFF)`）。
    pub max_z_cutoff: Option<u16>,
}

/// 排入主帧渲染末端的 ROI Blit 捕获票据。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PostFrameRoiCaptureTicket {
    /// 捕获完成后写入缓存池的目标键。
    pub key: SnapshotCacheKey,
    /// 捕获时记录的内容修订号。
    pub content_revision: u64,
    /// 底层 GPU 主帧后 ROI Blit 捕获请求。
    pub request: PostFrameRoiCaptureRequest,
    /// 捕获发起时的环境指纹。
    pub env: SnapshotEnvironment,
    /// 捕获发起时的 `purge_epoch`（用于拦截 `purge_all` 后的在途结果回灌）。
    pub purge_epoch: u64,
    /// 捕获发起时间戳（毫秒）。
    pub scheduled_at_ms: f64,
}

/// 本帧跳过主帧 ROI Blit 捕获的原因。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CaptureSkipReason {
    /// 被 [`PreviewCaptureGate`] 准入回调拒绝。
    GateDenied,
    /// 池显存字节硬顶或槽位硬顶为 `0`。
    BudgetZero,
    /// GPU 正处于 `DeviceLost` 恢复窗口。
    RecoveringFromDeviceLost,
    /// ROI 矩形尺寸非法（宽或高 `<= 0` 或非有限值）。
    InvalidRoi,
    /// 刚切入新激活页，尚未达到稳定延迟。
    NotStabilized,
    /// 池中已有同修订号的新鲜热快照，无需重复捕获。
    UpToDate,
    /// 处于连续变化节流窗内，已登记尾帧补捕截止时刻。
    Throttled,
}

/// 主帧 ROI Blit 捕获调度决策结果。
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum CaptureScheduleDecision {
    /// 本帧应向渲染器排入主帧后 ROI Blit 捕获。
    Capture(PostFrameRoiCaptureTicket),
    /// 本帧跳过捕获。
    Skip(CaptureSkipReason),
}

/// 激活态主帧后 ROI Blit 捕获调度器（ADR-0133）。
///
/// 实现「切页首帧与离散变化 `0 ms` 即捕 + 连续高频变化 `33 ms`/`100 ms`（可配 `0 ms`）稳态节流
/// + `pending_trailing_capture` / `next_deadline_ms()` 尾帧保底与静止停表」，
///
/// 使切离与悬停始终呈现最新真实画面，静止零唤醒零开销。
/// 单个活跃缓存键在调度器中的独立尾帧与稳定状态。
#[derive(Copy, Clone, Debug)]
struct KeyCaptureState {
    active_since_ms: f64,
    pending_trailing: bool,
    trailing_deadline_ms: Option<f64>,
    pending_trailing_revision: Option<u64>,
}

impl KeyCaptureState {
    const fn new(now_ms: f64) -> Self {
        Self {
            active_since_ms: now_ms,
            pending_trailing: false,
            trailing_deadline_ms: None,
            pending_trailing_revision: None,
        }
    }

    fn clear_pending_trailing(&mut self) {
        self.pending_trailing = false;
        self.trailing_deadline_ms = None;
        self.pending_trailing_revision = None;
    }
}

/// 单张预览快照的目标并发槽位除数：
/// - 在默认 `16 MiB` 硬顶下，`16 MiB / 7 = 2.286 MiB > 768×768×4 (2.25 MiB)`，保持满额 `768×768` 零回退；
/// - 在低常驻稳态 `4 MiB` 硬顶下，单张封顶 `~585 KiB`，保证同窗可稳定并发驻留 `7` 个标签页热快照且
///   在压力收紧至 `1 MiB` 前台预警档时单张快照仍可存活，彻底消除 `RejectedOverBudget` 死循环与 L3 退化。
const BUDGET_CONCURRENT_SLOT_DIVISOR: usize = 7;

/// 预览快照纹理（`COLOR_FORMAT` RGBA8/BGRA8）单像素显存字节数。
pub(crate) const SNAPSHOT_RGBA8_BYTES_PER_PIXEL: usize = 4;

/// 按当前快照池有效字节预算与槽位上限，对单张主帧后 ROI Blit 捕获的目标最大物理尺寸做等比封顶。
///
/// 保证在任意 `effective_max_bytes >= 4` 预算下，GPU 实际产出的快照字节数严格不超过单槽预算份额与
/// `effective_max_bytes` 总上限，从而在 `4 MiB` 低常驻稳态与 `2 MiB` / `1 MiB` 内存压力档位下
/// 均能并发保留多标签热快照，且杜绝 `PostFrameRoiBlit -> RejectedOverBudget` 无限空转。
#[must_use]
fn compute_budget_clamped_target_size(
    roi_physical: (u32, u32),
    requested_max: (u32, u32),
    effective_max_bytes: usize,
    max_slots: usize,
) -> (u32, u32) {
    let cap_w = requested_max.0.clamp(1, MAX_PREVIEW_SNAPSHOT_WIDTH);
    let cap_h = requested_max.1.clamp(1, MAX_PREVIEW_SNAPSHOT_HEIGHT);
    let (dst_w, dst_h) = unbound_gpu::compute_roi_blit_target_size(roi_physical, (cap_w, cap_h));

    let divisor = max_slots.clamp(1, BUDGET_CONCURRENT_SLOT_DIVISOR);
    let per_slot_budget = (effective_max_bytes / divisor).clamp(
        SNAPSHOT_RGBA8_BYTES_PER_PIXEL.min(effective_max_bytes),
        effective_max_bytes,
    );

    let dst_bytes = u64::from(dst_w)
        .saturating_mul(u64::from(dst_h))
        .saturating_mul(SNAPSHOT_RGBA8_BYTES_PER_PIXEL as u64);
    if dst_bytes <= per_slot_budget as u64 {
        return (cap_w, cap_h);
    }

    let max_pixels = (per_slot_budget / SNAPSHOT_RGBA8_BYTES_PER_PIXEL).max(1) as f64;
    let dst_pixels = (f64::from(dst_w) * f64::from(dst_h)).max(1.0);
    let scale = (max_pixels / dst_pixels).sqrt();
    let mut bw = (f64::from(dst_w) * scale)
        .floor()
        .clamp(1.0, f64::from(cap_w)) as u32;
    let mut bh = (f64::from(dst_h) * scale)
        .floor()
        .clamp(1.0, f64::from(cap_h)) as u32;
    while u64::from(bw)
        .saturating_mul(u64::from(bh))
        .saturating_mul(SNAPSHOT_RGBA8_BYTES_PER_PIXEL as u64)
        > effective_max_bytes as u64
    {
        if bw >= bh && bw > 1 {
            bw -= 1;
        } else if bh > 1 {
            bh -= 1;
        } else {
            break;
        }
    }
    (bw, bh)
}

#[derive(Clone, Debug)]
pub struct ActivePreviewCaptureScheduler {
    config: ActivePreviewCaptureConfig,
    key_states: FxHashMap<SnapshotCacheKey, KeyCaptureState>,
    last_capture_ms_by_key: FxHashMap<SnapshotCacheKey, f64>,
}

impl Default for ActivePreviewCaptureScheduler {
    fn default() -> Self {
        Self::new(ActivePreviewCaptureConfig::default())
    }
}

impl ActivePreviewCaptureScheduler {
    /// 以指定配置构造主帧 ROI Blit 捕获调度器。
    #[must_use]
    pub fn new(config: ActivePreviewCaptureConfig) -> Self {
        Self {
            config,
            key_states: FxHashMap::default(),
            last_capture_ms_by_key: FxHashMap::default(),
        }
    }

    /// 返回当前调度配置。
    #[must_use]
    pub const fn config(&self) -> ActivePreviewCaptureConfig {
        self.config
    }

    /// 更新调度配置。
    pub fn set_config(&mut self, config: ActivePreviewCaptureConfig) {
        self.config = config;
    }

    /// 当前是否存在任意键因节流或单帧预算上限跳过而登记的待补捕尾帧。
    #[must_use]
    pub fn pending_trailing_capture(&self) -> bool {
        self.key_states.values().any(|state| state.pending_trailing)
    }

    /// 查询指定缓存键当前是否存在待补捕尾帧。
    #[must_use]
    pub fn pending_trailing_capture_for_key(&self, key: SnapshotCacheKey) -> bool {
        self.key_states
            .get(&key)
            .is_some_and(|state| state.pending_trailing)
    }

    /// 返回所有活跃键中最早的下一次尾帧补捕（或稳定延迟到期）绝对单调时间戳（毫秒）；静止停表时为 `None`。
    #[must_use]
    pub fn next_deadline_ms(&self) -> Option<f64> {
        self.key_states
            .values()
            .filter_map(|state| state.trailing_deadline_ms)
            .reduce(f64::min)
    }

    /// 返回指定缓存键的下一次尾帧补捕（或稳定延迟到期）绝对单调时间戳（毫秒）；无待补捕时为 `None`。
    #[must_use]
    pub fn next_deadline_ms_for_key(&self, key: SnapshotCacheKey) -> Option<f64> {
        self.key_states
            .get(&key)
            .and_then(|state| state.trailing_deadline_ms)
    }

    /// 返回距离下一次尾帧定时唤醒的最小剩余时长（供 `AppRuntime::next_wake_in` 使用）；静止时为 `None`。
    #[must_use]
    pub fn next_wake_in(&self, now_ms: f64) -> Option<Duration> {
        let deadline = self.next_deadline_ms()?;
        let remaining_ms = (deadline - now_ms).max(0.0).ceil() as u64;
        Some(Duration::from_millis(remaining_ms))
    }

    /// 清除所有活跃键的待补捕尾帧标记与定时器截止时刻（立即停表）。
    pub fn clear_pending_trailing(&mut self) {
        for state in self.key_states.values_mut() {
            state.clear_pending_trailing();
        }
    }

    /// 仅清除指定缓存键的待补捕尾帧标记与定时器截止时刻，不影响其余分屏键。
    pub fn clear_pending_trailing_for_key(&mut self, key: SnapshotCacheKey) {
        if let Some(state) = self.key_states.get_mut(&key) {
            state.clear_pending_trailing();
        }
    }

    /// 仅保留仍处于活跃目标集合中的缓存键状态，自动清理已移出的旧键，杜绝尾帧定时器泄漏。
    pub fn retain_active_keys(&mut self, active_keys: &[SnapshotCacheKey]) {
        self.key_states.retain(|key, _| active_keys.contains(key));
    }

    /// 重置内部跟踪状态（如窗口隐藏、`DeviceLost` 或重置后）。
    pub fn reset(&mut self) {
        self.key_states.clear();
        self.last_capture_ms_by_key.clear();
    }

    /// 评估单个激活目标在当前帧是否应当排入主帧后 ROI Blit 捕获。
    ///
    /// 仅更新 `input.active_key` 自身的独立状态条目，不会覆盖同窗口其他分屏键的尾帧状态。
    pub fn evaluate(
        &mut self,
        pool: &SnapshotCachePool,
        input: ActiveCaptureInput,
    ) -> CaptureScheduleDecision {
        if pool.is_recovering_from_device_lost() {
            self.clear_pending_trailing();
            return CaptureScheduleDecision::Skip(CaptureSkipReason::RecoveringFromDeviceLost);
        }
        if !pool.is_capture_allowed(input.active_key) {
            self.clear_pending_trailing_for_key(input.active_key);
            return CaptureScheduleDecision::Skip(CaptureSkipReason::GateDenied);
        }
        if pool.effective_max_bytes() < SNAPSHOT_RGBA8_BYTES_PER_PIXEL || pool.max_slots() == 0 {
            self.clear_pending_trailing();
            return CaptureScheduleDecision::Skip(CaptureSkipReason::BudgetZero);
        }
        if !input.roi_logical.iter().all(|v| v.is_finite())
            || input.roi_logical[2] < 1.0
            || input.roi_logical[3] < 1.0
        {
            self.clear_pending_trailing_for_key(input.active_key);
            return CaptureScheduleDecision::Skip(CaptureSkipReason::InvalidRoi);
        }

        // 跟踪该缓存键进入活跃集合的时刻：默认 stable_delay_ms = 0ms，切页首帧立即捕获；
        // 若调用方显式配置了正延迟，则登记该键独立的精确唤醒截止时刻。
        let active_since_ms = self
            .key_states
            .entry(input.active_key)
            .or_insert_with(|| KeyCaptureState::new(input.now_ms))
            .active_since_ms;
        let stable_delay_ms = self.config.stable_delay_ms.max(0.0);
        let elapsed_since_active = (input.now_ms - active_since_ms).max(0.0);
        if stable_delay_ms > 0.0 && elapsed_since_active < stable_delay_ms {
            if let Some(state) = self.key_states.get_mut(&input.active_key) {
                state.pending_trailing = false;
                state.trailing_deadline_ms = Some(active_since_ms + stable_delay_ms);
                state.pending_trailing_revision = Some(input.content_revision);
            }
            return CaptureScheduleDecision::Skip(CaptureSkipReason::NotStabilized);
        }

        let existing = pool.entry_status_and_revision(input.active_key);
        let min_interval_ms = if input.hovering_active_tab || input.active_playback {
            self.config
                .active_hover_or_playback_min_interval_ms
                .max(0.0)
        } else {
            self.config.dirty_min_interval_ms.max(0.0)
        };
        let last_capture_ms = self.last_capture_ms_by_key.get(&input.active_key).copied();

        match existing {
            // 池中尚无该页热快照，或因主题/DPI/Resize 已标记 Stale：零延迟立即捕获。
            None | Some((SnapshotEntryStatus::Stale, _)) => {
                self.clear_pending_trailing_for_key(input.active_key);
            }
            Some((SnapshotEntryStatus::Fresh, cached_rev)) => {
                let dirty_changed = cached_rev != input.content_revision;
                if !dirty_changed && !input.active_playback {
                    self.clear_pending_trailing_for_key(input.active_key);
                    return CaptureScheduleDecision::Skip(CaptureSkipReason::UpToDate);
                }
                if min_interval_ms > 0.0
                    && let Some(last_ms) = last_capture_ms
                    && (input.now_ms - last_ms) < min_interval_ms
                {
                    if let Some(state) = self.key_states.get_mut(&input.active_key) {
                        state.pending_trailing = true;
                        state.trailing_deadline_ms = Some(last_ms + min_interval_ms);
                        state.pending_trailing_revision = Some(input.content_revision);
                    }
                    return CaptureScheduleDecision::Skip(CaptureSkipReason::Throttled);
                }
                self.clear_pending_trailing_for_key(input.active_key);
            }
        }

        let mut request =
            PostFrameRoiCaptureRequest::from_logical_rect(input.roi_logical, input.dpi_scale)
                .with_max_z_cutoff(input.max_z_cutoff);
        let (cap_w, cap_h) = input
            .max_target_size
            .unwrap_or((MAX_PREVIEW_SNAPSHOT_WIDTH, MAX_PREVIEW_SNAPSHOT_HEIGHT));
        let (clamped_w, clamped_h) = compute_budget_clamped_target_size(
            (request.roi_physical[2], request.roi_physical[3]),
            (cap_w, cap_h),
            pool.effective_max_bytes(),
            pool.max_slots(),
        );
        request = request.with_max_target_size(clamped_w, clamped_h);

        let env = SnapshotEnvironment::from_window_metrics(
            input.theme_generation,
            input.dpi_scale,
            input.viewport_logical,
            pool.device_epoch(),
        );
        CaptureScheduleDecision::Capture(PostFrameRoiCaptureTicket {
            key: input.active_key,
            content_revision: input.content_revision,
            request,
            env,
            purge_epoch: pool.purge_epoch(),
            scheduled_at_ms: input.now_ms,
        })
    }

    /// 对同窗口多个活跃捕获目标执行单帧优先级仲裁（ADR-0133）。
    ///
    /// - 自动清理不再位于 `inputs` 中的旧键状态，防止已关闭或切离分屏残留唤醒；
    /// - 严格按 `hovering > active_playback > missing/Stale > dirty` 优先级每帧至多排入 **1** 个
    ///   主帧 ROI Blit 票据；
    /// - 同帧其余已就绪但受单帧预算上限延后的变更键，各自登记独立 `trailing_deadline_ms`
    ///   以便下一帧立即收敛，静止后自动停表。
    pub fn evaluate_many(
        &mut self,
        pool: &SnapshotCachePool,
        inputs: &[ActiveCaptureInput],
    ) -> Option<PostFrameRoiCaptureTicket> {
        if inputs.is_empty() {
            self.key_states.clear();
            return None;
        }
        // 按 active_key 去重（重复键以后者为准），防止直接调用方传入重复键导致同键重复评估或互相挂起尾帧。
        let mut deduped: Vec<ActiveCaptureInput> = Vec::with_capacity(inputs.len());
        for input in inputs {
            if let Some(existing) = deduped
                .iter_mut()
                .find(|item| item.active_key == input.active_key)
            {
                *existing = *input;
            } else {
                deduped.push(*input);
            }
        }
        self.key_states
            .retain(|key, _| deduped.iter().any(|input| input.active_key == *key));

        if pool.is_recovering_from_device_lost()
            || pool.effective_max_bytes() < SNAPSHOT_RGBA8_BYTES_PER_PIXEL
            || pool.max_slots() == 0
        {
            self.clear_pending_trailing();
            return None;
        }

        // 记录所有本帧就绪的候选票据及其四档优先级元组：
        // `(hovering, active_playback, missing_or_stale)`（字典序满足 hovering > active_playback > missing/Stale > dirty）。
        let mut ready_candidates: Vec<(
            (bool, bool, bool),
            ActiveCaptureInput,
            PostFrameRoiCaptureTicket,
        )> = Vec::new();

        for input in &deduped {
            let is_missing_or_stale = matches!(
                pool.entry_status_and_revision(input.active_key),
                None | Some((SnapshotEntryStatus::Stale, _))
            );
            if let CaptureScheduleDecision::Capture(ticket) = self.evaluate(pool, *input) {
                let priority = (
                    input.hovering_active_tab,
                    input.active_playback,
                    is_missing_or_stale,
                );
                ready_candidates.push((priority, *input, ticket));
            }
        }

        if ready_candidates.is_empty() {
            return None;
        }

        // 选取最高优先级候选项（同优先级保留先出现的顺序）。
        let mut best_idx = 0usize;
        let mut best_priority = ready_candidates[0].0;
        for (idx, (priority, _, _)) in ready_candidates.iter().enumerate().skip(1) {
            if *priority > best_priority {
                best_idx = idx;
                best_priority = *priority;
            }
        }

        // 未中选的其余就绪候选键保留独立尾帧截止时刻，确保后续帧按序补捕收敛。
        for (idx, (_, input, _)) in ready_candidates.iter().enumerate() {
            if idx == best_idx {
                continue;
            }
            if let Some(state) = self.key_states.get_mut(&input.active_key) {
                state.pending_trailing = true;
                state.trailing_deadline_ms = Some(input.now_ms);
                state.pending_trailing_revision = Some(input.content_revision);
            }
        }

        Some(ready_candidates[best_idx].2)
    }

    /// 将主帧末产出的 [`PostFrameRoiCaptureResult`] 提交入池并更新节流时间戳与尾帧状态。
    ///
    /// 若捕获期间发生过 `purge_all()` 或 `DeviceLost`，自动丢弃在途结果避免脏回灌。
    pub fn commit_capture(
        &mut self,
        pool: &SnapshotCachePool,
        ticket: PostFrameRoiCaptureTicket,
        result: PostFrameRoiCaptureResult,
        now_ms: f64,
    ) -> SnapshotInsertOutcome {
        if ticket.env.device_epoch != pool.device_epoch() {
            // 旧设备已销毁，严禁将旧设备纹理送入新设备延迟销毁队列。
            return SnapshotInsertOutcome::RejectedStaleDevice;
        }
        if ticket.purge_epoch != pool.purge_epoch() {
            let mut inner = pool.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.retire_payload(StoredPayload::Gpu(Arc::new(result.texture)));
            return SnapshotInsertOutcome::RejectedStaleDevice;
        }
        let outcome = pool.insert_or_overwrite(
            ticket.key,
            result.texture,
            ticket.content_revision,
            ticket.env,
        );
        if matches!(
            outcome,
            SnapshotInsertOutcome::Inserted { .. }
                | SnapshotInsertOutcome::OverwrittenInPlace { .. }
        ) {
            self.last_capture_ms_by_key.insert(ticket.key, now_ms);
            if let Some(state) = self.key_states.get_mut(&ticket.key)
                && state
                    .pending_trailing_revision
                    .is_none_or(|rev| rev == ticket.content_revision)
            {
                state.clear_pending_trailing();
            }
        }
        outcome
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use super::{
        ActiveCaptureInput, ActivePreviewCaptureConfig, ActivePreviewCaptureScheduler,
        CaptureScheduleDecision, CaptureSkipReason, DEFAULT_SNAPSHOT_POOL_MAX_BYTES,
        MAX_SNAPSHOT_POOL_SLOTS, SnapshotCacheKey, SnapshotCachePool, SnapshotCachePoolConfig,
        SnapshotEntryStatus, SnapshotEnvironment, SnapshotInsertOutcome,
    };

    fn make_env(theme: u64, dpi: f32, vp: [f32; 2], device: u64) -> SnapshotEnvironment {
        SnapshotEnvironment::from_window_metrics(theme, dpi, vp, device)
    }

    #[test]
    fn dual_hard_caps_enforce_strict_lru_for_bytes_and_slots() {
        // 1. 字节硬顶：单张 512x320x4 = 655_360 B，上限设为 2 张（1_310_720 B）。
        let one_snap = 512 * 320 * 4;
        let pool = SnapshotCachePool::new(SnapshotCachePoolConfig::new(one_snap * 2, 48));
        let env = make_env(1, 1.0, [1280.0, 800.0], 0);

        assert!(matches!(
            pool.insert_virtual_for_test(SnapshotCacheKey(1), 512, 320, 1, env),
            SnapshotInsertOutcome::Inserted {
                evicted_count: 0,
                ..
            }
        ));
        assert!(matches!(
            pool.insert_virtual_for_test(SnapshotCacheKey(2), 512, 320, 1, env),
            SnapshotInsertOutcome::Inserted {
                evicted_count: 0,
                ..
            }
        ));
        // 触碰 key=1，使其成为 MRU；key=2 变为最久未使用。
        assert!(pool.touch_for_test(SnapshotCacheKey(1)));

        // 插入 key=3：必须按严格 LRU 淘汰 key=2，保留 key=1 与 key=3。
        assert!(matches!(
            pool.insert_virtual_for_test(SnapshotCacheKey(3), 512, 320, 1, env),
            SnapshotInsertOutcome::Inserted {
                evicted_count: 1,
                ..
            }
        ));
        assert!(pool.contains_for_test(SnapshotCacheKey(1)));
        assert!(!pool.contains_for_test(SnapshotCacheKey(2)));
        assert!(pool.contains_for_test(SnapshotCacheKey(3)));
        assert_eq!(pool.used_bytes(), one_snap * 2);
        assert_eq!(pool.used_slots(), 2);

        // 2. Bindless 槽位硬顶：即使传入 128 槽，配置也硬夹紧 <= 48 槽。
        let slot_pool = SnapshotCachePool::new(SnapshotCachePoolConfig::new(
            DEFAULT_SNAPSHOT_POOL_MAX_BYTES,
            128,
        ));
        assert_eq!(slot_pool.max_slots(), MAX_SNAPSHOT_POOL_SLOTS);
        for i in 0..60u64 {
            let _ = slot_pool.insert_virtual_for_test(SnapshotCacheKey(i), 64, 64, 1, env);
        }
        assert_eq!(slot_pool.used_slots(), MAX_SNAPSHOT_POOL_SLOTS);
        // 最早的 0..12 必须已淘汰，12..60 仍在池中。
        assert!(!slot_pool.contains_for_test(SnapshotCacheKey(0)));
        assert!(!slot_pool.contains_for_test(SnapshotCacheKey(11)));
        assert!(slot_pool.contains_for_test(SnapshotCacheKey(12)));
        assert!(slot_pool.contains_for_test(SnapshotCacheKey(59)));
    }

    #[test]
    fn capture_gate_invalidate_purge_all_and_memory_pressure_work_deterministically() {
        let pool = SnapshotCachePool::with_defaults();
        let env = make_env(1, 1.5, [1440.0, 900.0], 0);
        let allow_key2 = Arc::new(AtomicBool::new(false));
        let gate_flag = Arc::clone(&allow_key2);
        pool.set_capture_gate(Arc::new(move |key: SnapshotCacheKey| {
            if key == SnapshotCacheKey(2) {
                gate_flag.load(Ordering::Relaxed)
            } else {
                true
            }
        }));

        // key=2 被门控拒捕短路。
        assert_eq!(
            pool.insert_virtual_for_test(SnapshotCacheKey(2), 256, 160, 1, env),
            SnapshotInsertOutcome::DeniedByGate
        );
        assert_eq!(pool.used_slots(), 0);
        assert_eq!(pool.stats().total_gate_denials, 1);

        // key=1, 3, 4 入池（每张 256x160x4 = 163_840 B）。
        let one = 256 * 160 * 4;
        for k in [1u64, 3, 4] {
            assert!(matches!(
                pool.insert_virtual_for_test(SnapshotCacheKey(k), 256, 160, 1, env),
                SnapshotInsertOutcome::Inserted { .. }
            ));
        }
        assert_eq!(pool.used_slots(), 3);
        assert_eq!(pool.used_bytes(), one * 3);

        // 外部显存压力动态收紧回调：16 MiB -> 仅允许 2 张。
        let pressure_limit = Arc::new(AtomicUsize::new(one * 2));
        let cb_limit = Arc::clone(&pressure_limit);
        let evicted = pool.set_memory_pressure_budget_callback(Arc::new(move || {
            cb_limit.load(Ordering::Relaxed)
        }));
        assert_eq!(evicted, 1);
        assert_eq!(pool.used_slots(), 2);
        assert!(!pool.contains_for_test(SnapshotCacheKey(1)));

        // invalidate(key=3) 精准失效。
        assert!(pool.invalidate(SnapshotCacheKey(3)));
        assert_eq!(pool.used_slots(), 1);
        assert_eq!(pool.used_bytes(), one);

        // purge_all() 立即归零显存与槽位计数并递增 purge_epoch。
        let epoch_before = pool.purge_epoch();
        let purged = pool.purge_all();
        assert_eq!(purged, 1);
        assert_eq!(pool.used_slots(), 0);
        assert_eq!(pool.used_bytes(), 0);
        assert_eq!(pool.purge_epoch(), epoch_before + 1);
    }

    #[test]
    fn theme_dpi_resize_and_device_lost_auto_invalidation_behave_smoothly() {
        let pool = SnapshotCachePool::with_defaults();
        let env = make_env(1, 1.0, [1280.0, 720.0], 0);
        let _ = pool.insert_virtual_for_test(SnapshotCacheKey(10), 256, 160, 1, env);
        assert_eq!(
            pool.entry_status_and_revision(SnapshotCacheKey(10)),
            Some((SnapshotEntryStatus::Fresh, 1))
        );

        // 主题切换标记为 Stale（不立即丢弃，平滑过渡不闪黑）。
        assert_eq!(pool.on_theme_changed(2), 1);
        assert_eq!(
            pool.entry_status_and_revision(SnapshotCacheKey(10)),
            Some((SnapshotEntryStatus::Stale, 1))
        );

        // 新主题快照原位覆写恢复 Fresh。
        let env2 = make_env(2, 1.0, [1280.0, 720.0], 0);
        assert!(matches!(
            pool.insert_virtual_for_test(SnapshotCacheKey(10), 256, 160, 2, env2),
            SnapshotInsertOutcome::OverwrittenInPlace { .. }
        ));
        assert_eq!(
            pool.entry_status_and_revision(SnapshotCacheKey(10)),
            Some((SnapshotEntryStatus::Fresh, 2))
        );

        // DPI 变化 -> Stale。
        assert_eq!(pool.on_dpi_changed(1.5), 1);
        assert_eq!(
            pool.entry_status_and_revision(SnapshotCacheKey(10)),
            Some((SnapshotEntryStatus::Stale, 2))
        );

        // 新 DPI 覆盖后 Resize -> Stale。
        let env3 = make_env(2, 1.5, [1280.0, 720.0], 0);
        let _ = pool.insert_virtual_for_test(SnapshotCacheKey(10), 256, 160, 3, env3);
        assert_eq!(pool.on_viewport_resized([1600.0, 900.0]), 1);
        assert_eq!(
            pool.entry_status_and_revision(SnapshotCacheKey(10)),
            Some((SnapshotEntryStatus::Stale, 3))
        );

        // DeviceLost：立即清空旧设备纹理并进入恢复期，拒绝旧设备世代写入，查询返回 None。
        assert_eq!(pool.on_device_lost(), 1);
        assert!(pool.is_recovering_from_device_lost());
        assert_eq!(pool.used_bytes(), 0);
        assert_eq!(pool.used_slots(), 0);
        assert_eq!(pool.entry_status_and_revision(SnapshotCacheKey(10)), None);
        assert_eq!(
            pool.insert_virtual_for_test(SnapshotCacheKey(10), 256, 160, 4, env3),
            SnapshotInsertOutcome::RejectedStaleDevice
        );

        // 恢复完成后允许新设备世代入池。
        pool.on_device_recovered();
        let env_recovered = make_env(2, 1.5, [1600.0, 900.0], pool.device_epoch());
        assert!(matches!(
            pool.insert_virtual_for_test(SnapshotCacheKey(10), 256, 160, 4, env_recovered),
            SnapshotInsertOutcome::Inserted { .. }
        ));
    }

    #[test]
    fn active_capture_scheduler_supports_zero_ms_discrete_trailing_edge_and_realtime_mode() {
        let pool = SnapshotCachePool::with_defaults();
        let mut sched = ActivePreviewCaptureScheduler::default();
        assert_eq!(sched.config().stable_delay_ms, 0.0);
        assert_eq!(sched.config().dirty_min_interval_ms, 100.0);
        assert_eq!(
            sched.config().active_hover_or_playback_min_interval_ms,
            33.0
        );

        let base_input =
            |now_ms: f64, rev: u64, hovering: bool, playback: bool| ActiveCaptureInput {
                active_key: SnapshotCacheKey(7),
                content_revision: rev,
                roi_logical: [0.0, 40.0, 1280.0, 760.0],
                viewport_logical: [1280.0, 800.0],
                dpi_scale: 1.5,
                theme_generation: 1,
                hovering_active_tab: hovering,
                active_playback: playback,
                now_ms,
                max_target_size: None,
                max_z_cutoff: Some(unbound_gpu::DEFAULT_PRE_OVERLAY_Z_CUTOFF),
            };

        // 1. 切页首帧 0ms 零延迟立即捕获。
        let CaptureScheduleDecision::Capture(ticket0) =
            sched.evaluate(&pool, base_input(0.0, 1, false, false))
        else {
            panic!("expected immediate 0ms capture on first frame");
        };
        assert_eq!(ticket0.key, SnapshotCacheKey(7));
        assert_eq!(ticket0.request.max_target_size, (768, 768));
        assert_eq!(
            ticket0.request.max_z_cutoff,
            Some(unbound_gpu::DEFAULT_PRE_OVERLAY_Z_CUTOFF)
        );
        assert!(!sched.pending_trailing_capture());
        assert_eq!(sched.next_deadline_ms(), None);

        // 模拟首帧入池并记录捕获时刻 t=0ms。
        let _ = pool.insert_virtual_for_test(SnapshotCacheKey(7), 512, 304, 1, ticket0.env);
        sched
            .last_capture_ms_by_key
            .insert(SnapshotCacheKey(7), 0.0);

        // 2. 静止帧（即使正悬停在当前激活页上）：内容未变更必须 UpToDate 且停表（零自激）。
        assert_eq!(
            sched.evaluate(&pool, base_input(50.0, 1, true, false)),
            CaptureScheduleDecision::Skip(CaptureSkipReason::UpToDate)
        );
        assert!(!sched.pending_trailing_capture());
        assert_eq!(sched.next_deadline_ms(), None);

        // 3. 离散内容变化（t=120ms >= 100ms）：0ms 当帧即捕。
        let CaptureScheduleDecision::Capture(ticket1) =
            sched.evaluate(&pool, base_input(120.0, 2, false, false))
        else {
            panic!("expected 0ms immediate capture for discrete change after idle");
        };
        let _ = pool.insert_virtual_for_test(SnapshotCacheKey(7), 512, 304, 2, ticket1.env);
        sched
            .last_capture_ms_by_key
            .insert(SnapshotCacheKey(7), 120.0);

        // 4. 连续变化落入节流窗（悬停 33ms 窗内 t=130ms）：跳过并置位尾帧补捕 + 截止时刻 153ms。
        assert_eq!(
            sched.evaluate(&pool, base_input(130.0, 3, true, false)),
            CaptureScheduleDecision::Skip(CaptureSkipReason::Throttled)
        );
        assert!(sched.pending_trailing_capture());
        assert_eq!(sched.next_deadline_ms(), Some(153.0));

        // 5. 尾帧截止时刻到期（t=153ms）：自动补捕并停表。
        let CaptureScheduleDecision::Capture(ticket2) =
            sched.evaluate(&pool, base_input(153.0, 3, true, false))
        else {
            panic!("expected trailing-edge capture at deadline");
        };
        assert!(!sched.pending_trailing_capture());
        assert_eq!(sched.next_deadline_ms(), None);
        let _ = pool.insert_virtual_for_test(SnapshotCacheKey(7), 512, 304, 3, ticket2.env);
        sched
            .last_capture_ms_by_key
            .insert(SnapshotCacheKey(7), 153.0);

        // 6. 后台非悬停页连续变化受 100ms 节流并登记 253ms 尾帧截止时刻。
        assert_eq!(
            sched.evaluate(&pool, base_input(180.0, 4, false, false)),
            CaptureScheduleDecision::Skip(CaptureSkipReason::Throttled)
        );
        assert!(sched.pending_trailing_capture());
        assert_eq!(sched.next_deadline_ms(), Some(253.0));

        // 7. 0ms 逐帧实时配置：每次内容变化立即捕获，静止后立即停表。
        sched.set_config(ActivePreviewCaptureConfig::realtime());
        let CaptureScheduleDecision::Capture(ticket3) =
            sched.evaluate(&pool, base_input(181.0, 4, false, false))
        else {
            panic!("expected 0ms realtime capture");
        };
        let _ = pool.insert_virtual_for_test(SnapshotCacheKey(7), 512, 304, 4, ticket3.env);
        sched
            .last_capture_ms_by_key
            .insert(SnapshotCacheKey(7), 181.0);
        assert_eq!(
            sched.evaluate(&pool, base_input(182.0, 4, false, false)),
            CaptureScheduleDecision::Skip(CaptureSkipReason::UpToDate)
        );
        assert_eq!(sched.next_deadline_ms(), None);
    }

    #[test]
    fn l2_static_sdr_external_texture_query_accepts_ready_sdr_and_rejects_hdr_or_pending() {
        use crate::assets::AssetHub;
        use unbound_gpu::frame::{ExternalTextureFormat, ManagedExternalTextureDesc};

        let mut hub = AssetHub::new();
        let sdr_handle = hub.upload_external_rgba8(4, 4, true, vec![255u8; 4 * 4 * 4]);
        // Pending 状态不可作为 L2 零拷贝槽位。
        assert!(hub.query_static_sdr_preview_slot(sdr_handle).is_none());

        // 提交就绪槽位 17 后可零拷贝命中 L2。
        hub.commit_external_texture_slot(sdr_handle, Ok(17));
        let l2 = hub
            .query_static_sdr_preview_slot(sdr_handle)
            .expect("ready SDR Rgba8Unorm must resolve L2 slot");
        assert_eq!(l2.handle, sdr_handle);
        assert_eq!(l2.slot, 17);
        assert_eq!((l2.width, l2.height), (4, 4));
        assert!(l2.srgb);
        assert!(!l2.hardware_srgb);

        // HDR Rgba16Float 即使 Ready 也必须拒绝走 L2（统一走 L1 主帧 ROI Blit）。
        let hdr_desc = ManagedExternalTextureDesc::new(4, 4, false)
            .with_format(ExternalTextureFormat::Rgba16Float);
        let hdr_handle = hub.upload_external_texture(hdr_desc, vec![0u8; 4 * 4 * 8]);
        hub.commit_external_texture_slot(hdr_handle, Ok(18));
        assert!(hub.query_static_sdr_preview_slot(hdr_handle).is_none());

        // 释放后不可再命中 L2。
        assert!(hub.release_external_texture(sdr_handle));
        assert!(hub.query_static_sdr_preview_slot(sdr_handle).is_none());
    }

    #[test]
    fn active_preview_multi_target_independent_trailing_and_min_wake() {
        let pool = SnapshotCachePool::with_defaults();
        let mut sched = ActivePreviewCaptureScheduler::default();
        let key_a = SnapshotCacheKey(101);
        let key_b = SnapshotCacheKey(202);
        let env = make_env(1, 1.0, [1280.0, 800.0], 0);

        // 两枚分屏键先建立初始 Fresh 基线并记录各自最近捕获时刻 t=100ms。
        let _ = pool.insert_virtual_for_test(key_a, 320, 200, 1, env);
        let _ = pool.insert_virtual_for_test(key_b, 320, 200, 1, env);
        sched.last_capture_ms_by_key.insert(key_a, 100.0);
        sched.last_capture_ms_by_key.insert(key_b, 100.0);

        let make_input =
            |key: SnapshotCacheKey, now_ms: f64, rev: u64, hovering: bool, playback: bool| {
                ActiveCaptureInput {
                    active_key: key,
                    content_revision: rev,
                    roi_logical: [0.0, 40.0, 640.0, 760.0],
                    viewport_logical: [1280.0, 800.0],
                    dpi_scale: 1.0,
                    theme_generation: 1,
                    hovering_active_tab: hovering,
                    active_playback: playback,
                    now_ms,
                    max_target_size: None,
                    max_z_cutoff: Some(unbound_gpu::DEFAULT_PRE_OVERLAY_Z_CUTOFF),
                }
            };

        // t=110ms：key_a（悬停 33ms 节流 -> 133ms）与 key_b（后台 100ms 节流 -> 200ms）同时变更。
        let ticket = sched.evaluate_many(
            &pool,
            &[
                make_input(key_a, 110.0, 2, true, false),
                make_input(key_b, 110.0, 2, false, false),
            ],
        );
        assert!(ticket.is_none());
        assert!(sched.pending_trailing_capture());
        assert!(sched.pending_trailing_capture_for_key(key_a));
        assert!(sched.pending_trailing_capture_for_key(key_b));
        assert_eq!(sched.next_deadline_ms_for_key(key_a), Some(133.0));
        assert_eq!(sched.next_deadline_ms_for_key(key_b), Some(200.0));
        assert_eq!(sched.next_deadline_ms(), Some(133.0));
        assert_eq!(
            sched.next_wake_in(110.0),
            Some(std::time::Duration::from_millis(23))
        );

        // t=133ms：key_a 到期补捕，key_b 仍保持 200ms 独立尾帧截止时刻。
        let ticket_a = sched
            .evaluate_many(
                &pool,
                &[
                    make_input(key_a, 133.0, 2, true, false),
                    make_input(key_b, 133.0, 2, false, false),
                ],
            )
            .expect("key_a must capture at 133ms deadline");
        assert_eq!(ticket_a.key, key_a);
        let _ = pool.insert_virtual_for_test(key_a, 320, 200, 2, ticket_a.env);
        sched.last_capture_ms_by_key.insert(key_a, 133.0);
        assert!(!sched.pending_trailing_capture_for_key(key_a));
        assert!(sched.pending_trailing_capture_for_key(key_b));
        assert_eq!(sched.next_deadline_ms(), Some(200.0));
        assert_eq!(
            sched.next_wake_in(133.0),
            Some(std::time::Duration::from_millis(67))
        );

        // t=200ms：key_b 到期补捕后全部收敛停表。
        let ticket_b = sched
            .evaluate_many(
                &pool,
                &[
                    make_input(key_a, 200.0, 2, true, false),
                    make_input(key_b, 200.0, 2, false, false),
                ],
            )
            .expect("key_b must capture at 200ms deadline");
        assert_eq!(ticket_b.key, key_b);
        let _ = pool.insert_virtual_for_test(key_b, 320, 200, 2, ticket_b.env);
        sched.last_capture_ms_by_key.insert(key_b, 200.0);
        assert!(!sched.pending_trailing_capture());
        assert_eq!(sched.next_deadline_ms(), None);
        assert_eq!(sched.next_wake_in(200.0), None);
    }

    #[test]
    fn active_preview_multi_target_priority_arbitration_and_budget_cap() {
        let pool = SnapshotCachePool::with_defaults();
        let mut sched = ActivePreviewCaptureScheduler::default();
        let env = make_env(1, 1.0, [1280.0, 800.0], 0);

        let key_dirty = SnapshotCacheKey(1);
        let key_missing = SnapshotCacheKey(2);
        let key_playback = SnapshotCacheKey(3);
        let key_hover = SnapshotCacheKey(4);

        // dirty / playback / hover 均有旧 Fresh 快照，missing 不在池中。
        let _ = pool.insert_virtual_for_test(key_dirty, 256, 160, 1, env);
        let _ = pool.insert_virtual_for_test(key_playback, 256, 160, 1, env);
        let _ = pool.insert_virtual_for_test(key_hover, 256, 160, 1, env);

        let make_input =
            |key: SnapshotCacheKey, now_ms: f64, rev: u64, hovering: bool, playback: bool| {
                ActiveCaptureInput {
                    active_key: key,
                    content_revision: rev,
                    roi_logical: [0.0, 0.0, 320.0, 200.0],
                    viewport_logical: [1280.0, 800.0],
                    dpi_scale: 1.0,
                    theme_generation: 1,
                    hovering_active_tab: hovering,
                    active_playback: playback,
                    now_ms,
                    max_target_size: None,
                    max_z_cutoff: Some(unbound_gpu::DEFAULT_PRE_OVERLAY_Z_CUTOFF),
                }
            };

        // 第 1 帧：四个候选同时就绪，按 hovering > active_playback > missing/Stale > dirty 仅排入 hovering。
        let t1 = sched
            .evaluate_many(
                &pool,
                &[
                    make_input(key_dirty, 500.0, 2, false, false),
                    make_input(key_missing, 500.0, 1, false, false),
                    make_input(key_playback, 500.0, 2, false, true),
                    make_input(key_hover, 500.0, 2, true, false),
                ],
            )
            .expect("hovering target must win frame 1");
        assert_eq!(t1.key, key_hover);
        let _ = pool.insert_virtual_for_test(key_hover, 256, 160, 2, t1.env);
        sched.last_capture_ms_by_key.insert(key_hover, 500.0);
        // 其余 3 键已登记独立尾帧待补捕。
        assert!(sched.pending_trailing_capture_for_key(key_dirty));
        assert!(sched.pending_trailing_capture_for_key(key_missing));
        assert!(sched.pending_trailing_capture_for_key(key_playback));
        assert_eq!(sched.next_deadline_ms(), Some(500.0));

        // 第 2 帧：hovering 已 UpToDate，active_playback 胜出。
        let t2 = sched
            .evaluate_many(
                &pool,
                &[
                    make_input(key_dirty, 516.0, 2, false, false),
                    make_input(key_missing, 516.0, 1, false, false),
                    make_input(key_playback, 516.0, 2, false, true),
                    make_input(key_hover, 516.0, 2, true, false),
                ],
            )
            .expect("active_playback target must win frame 2");
        assert_eq!(t2.key, key_playback);
        let _ = pool.insert_virtual_for_test(key_playback, 256, 160, 2, t2.env);
        sched.last_capture_ms_by_key.insert(key_playback, 516.0);

        // 第 3 帧：playback 落入 33ms 节流窗，missing/Stale 胜出 dirty。
        let t3 = sched
            .evaluate_many(
                &pool,
                &[
                    make_input(key_dirty, 532.0, 2, false, false),
                    make_input(key_missing, 532.0, 1, false, false),
                    make_input(key_playback, 532.0, 2, false, true),
                    make_input(key_hover, 532.0, 2, true, false),
                ],
            )
            .expect("missing/Stale target must win frame 3 over dirty");
        assert_eq!(t3.key, key_missing);
        let _ = pool.insert_virtual_for_test(key_missing, 256, 160, 1, t3.env);
        sched.last_capture_ms_by_key.insert(key_missing, 532.0);

        // 第 4 帧（playback 已停播）：dirty 胜出，随后全部收敛停表。
        let t4 = sched
            .evaluate_many(
                &pool,
                &[
                    make_input(key_dirty, 548.0, 2, false, false),
                    make_input(key_missing, 548.0, 1, false, false),
                    make_input(key_playback, 548.0, 2, false, false),
                    make_input(key_hover, 548.0, 2, true, false),
                ],
            )
            .expect("dirty target must win frame 4");
        assert_eq!(t4.key, key_dirty);
        let _ = pool.insert_virtual_for_test(key_dirty, 256, 160, 2, t4.env);
        sched.last_capture_ms_by_key.insert(key_dirty, 548.0);
        assert!(!sched.pending_trailing_capture());
        assert_eq!(sched.next_deadline_ms(), None);
    }

    #[test]
    fn active_preview_multi_target_removal_cleanup_and_steady_hover_zero_wake() {
        let pool = SnapshotCachePool::with_defaults();
        let mut sched = ActivePreviewCaptureScheduler::default();
        let env = make_env(1, 1.0, [1280.0, 800.0], 0);
        let key_keep = SnapshotCacheKey(11);
        let key_removed = SnapshotCacheKey(22);

        let _ = pool.insert_virtual_for_test(key_keep, 256, 160, 1, env);
        let _ = pool.insert_virtual_for_test(key_removed, 256, 160, 1, env);
        sched.last_capture_ms_by_key.insert(key_keep, 100.0);
        sched.last_capture_ms_by_key.insert(key_removed, 100.0);

        let make_input =
            |key: SnapshotCacheKey, now_ms: f64, rev: u64, hovering: bool| ActiveCaptureInput {
                active_key: key,
                content_revision: rev,
                roi_logical: [0.0, 0.0, 320.0, 200.0],
                viewport_logical: [1280.0, 800.0],
                dpi_scale: 1.0,
                theme_generation: 1,
                hovering_active_tab: hovering,
                active_playback: false,
                now_ms,
                max_target_size: None,
                max_z_cutoff: Some(unbound_gpu::DEFAULT_PRE_OVERLAY_Z_CUTOFF),
            };

        // 仅 key_removed 变更并落入 100ms 节流窗，挂起 200ms 尾帧；key_keep 保持静止悬停。
        assert!(
            sched
                .evaluate_many(
                    &pool,
                    &[
                        make_input(key_keep, 120.0, 1, true),
                        make_input(key_removed, 120.0, 2, false),
                    ],
                )
                .is_none()
        );
        assert!(sched.pending_trailing_capture_for_key(key_removed));
        assert_eq!(sched.next_deadline_ms(), Some(200.0));

        // 移出 key_removed：其尾帧截止时刻必须立即清理，静止悬停的 key_keep 零唤醒。
        sched.retain_active_keys(&[key_keep]);
        assert!(!sched.pending_trailing_capture());
        assert_eq!(sched.next_deadline_ms(), None);
        assert_eq!(sched.next_wake_in(120.0), None);

        // 静止悬停继续评估：必须保持 UpToDate 且零唤醒。
        assert_eq!(
            sched.evaluate(&pool, make_input(key_keep, 150.0, 1, true)),
            CaptureScheduleDecision::Skip(CaptureSkipReason::UpToDate)
        );
        assert!(
            sched
                .evaluate_many(&pool, &[make_input(key_keep, 150.0, 1, true)])
                .is_none()
        );
        assert_eq!(sched.next_deadline_ms(), None);
        assert_eq!(sched.next_wake_in(150.0), None);
    }

    #[test]
    fn active_preview_scheduler_clamps_target_size_under_low_steady_and_pressure_budgets() {
        const MIB: usize = 1024 * 1024;
        let pool = SnapshotCachePool::with_defaults();
        let mut sched = ActivePreviewCaptureScheduler::default();

        let make_input = |key: u64| ActiveCaptureInput {
            active_key: SnapshotCacheKey(key),
            content_revision: 1,
            roi_logical: [0.0, 0.0, 1280.0, 780.0],
            viewport_logical: [1280.0, 800.0],
            dpi_scale: 1.0,
            theme_generation: 1,
            hovering_active_tab: false,
            active_playback: false,
            now_ms: 100.0,
            max_target_size: Some((768, 768)),
            max_z_cutoff: Some(unbound_gpu::DEFAULT_PRE_OVERLAY_Z_CUTOFF),
        };

        // 1. 默认 16 MiB：保持满额 768×768 零回退
        let CaptureScheduleDecision::Capture(t_16m) = sched.evaluate(&pool, make_input(1)) else {
            panic!("expected capture under 16 MiB default budget");
        };
        assert_eq!(t_16m.request.max_target_size, (768, 768));

        // 2. 低常驻稳态 4 MiB：自动按并发槽位份额等比降采样，7 个标签页可同时驻留且不触发 LRU 驱逐
        let _ = pool.apply_memory_pressure_budget(4 * MIB);
        let CaptureScheduleDecision::Capture(t_4m) = sched.evaluate(&pool, make_input(1)) else {
            panic!("expected capture under 4 MiB steady budget");
        };
        let (w4, h4) = unbound_gpu::compute_roi_blit_target_size(
            (t_4m.request.roi_physical[2], t_4m.request.roi_physical[3]),
            t_4m.request.max_target_size,
        );
        let bytes_4m = (w4 as usize) * (h4 as usize) * 4;
        assert!(
            bytes_4m * 7 <= 4 * MIB,
            "4 MiB steady budget must fit at least 7 concurrent tab snapshots, got {w4}x{h4} ({bytes_4m} B)"
        );
        for key in 1..=7u64 {
            let out = pool.insert_virtual_for_test(SnapshotCacheKey(key), w4, h4, 1, t_4m.env);
            assert!(
                matches!(
                    out,
                    SnapshotInsertOutcome::Inserted {
                        evicted_count: 0,
                        ..
                    }
                ),
                "inserting tab {key} under 4 MiB steady budget must not evict, got {out:?}"
            );
        }
        assert_eq!(pool.used_slots(), 7);

        // 3. 压力从 4 MiB 收紧至 2 MiB 再至 1 MiB（前台预警暂停）：单张稳态快照仍可存活，直到 0 B 熔断才被驱逐
        let _ = pool.apply_memory_pressure_budget(2 * MIB);
        assert!(pool.used_slots() >= 3);
        let _ = pool.apply_memory_pressure_budget(MIB);
        assert!(
            pool.used_slots() >= 1,
            "1 MiB foreground warning tier must retain at least 1 steady snapshot"
        );
        let evicted_at_zero = pool.apply_memory_pressure_budget(0);
        assert!(evicted_at_zero >= 1);
        assert_eq!(pool.used_slots(), 0);

        // 4. 在 1 MiB 前台预警暂停档下新捕获的快照也必须严格落入预算内，杜绝 RejectedOverBudget 死循环
        let _ = pool.apply_memory_pressure_budget(MIB);
        let CaptureScheduleDecision::Capture(t_1m) = sched.evaluate(&pool, make_input(99)) else {
            panic!("expected downscaled capture under 1 MiB budget");
        };
        let (w1, h1) = unbound_gpu::compute_roi_blit_target_size(
            (t_1m.request.roi_physical[2], t_1m.request.roi_physical[3]),
            t_1m.request.max_target_size,
        );
        let out_1m = pool.insert_virtual_for_test(SnapshotCacheKey(99), w1, h1, 1, t_1m.env);
        assert!(
            matches!(out_1m, SnapshotInsertOutcome::Inserted { .. }),
            "downscaled capture under 1 MiB budget must fit in pool, got {out_1m:?}"
        );

        // 5. 亚像素预算（< 4 B）：安全短路为 BudgetZero，杜绝空转
        let _ = pool.apply_memory_pressure_budget(3);
        assert_eq!(
            sched.evaluate(&pool, make_input(100)),
            CaptureScheduleDecision::Skip(CaptureSkipReason::BudgetZero)
        );
    }
}
