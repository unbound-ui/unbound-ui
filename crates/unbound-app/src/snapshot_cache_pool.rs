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

pub const DEFAULT_SNAPSHOT_POOL_MAX_BYTES: usize = 16 * 1024 * 1024;

pub const MAX_SNAPSHOT_POOL_SLOTS: usize = 48;

pub const DEFAULT_ACTIVE_STABLE_DELAY_MS: f64 = 0.0;

pub const DEFAULT_DIRTY_CAPTURE_MIN_INTERVAL_MS: f64 = 100.0;

pub const DEFAULT_ACTIVE_HOVER_OR_PLAYBACK_MIN_INTERVAL_MS: f64 = 33.0;

pub const SNAPSHOT_BYTES_PER_PIXEL: usize = 4;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct SnapshotCacheKey(pub u64);

impl SnapshotCacheKey {
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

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

#[must_use]
pub fn dpi_scale_to_bucket(dpi_scale: f32) -> u32 {
    if !dpi_scale.is_finite() || dpi_scale <= 0.0 {
        return 100;
    }
    (dpi_scale.clamp(0.5, 4.0) * 100.0).round() as u32
}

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

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct SnapshotEnvironment {
    pub theme_generation: u64,
    pub dpi_bucket: u32,
    pub viewport_bucket: (u32, u32),
    pub device_epoch: u64,
}

impl SnapshotEnvironment {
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

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SnapshotEntryStatus {
    Fresh,
    Stale,
}

pub trait PreviewCaptureGate: Send + Sync {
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

pub trait MemoryPressureBudgetCallback: Send + Sync {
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

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct SnapshotCachePoolConfig {
    pub max_bytes: usize,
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

    #[must_use]
    pub const fn clamped_max_slots(self) -> usize {
        if self.max_slots > MAX_SNAPSHOT_POOL_SLOTS {
            MAX_SNAPSHOT_POOL_SLOTS
        } else {
            self.max_slots
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub struct SnapshotCachePoolStats {
    pub used_bytes: usize,
    pub used_slots: usize,
    pub max_bytes: usize,
    pub effective_max_bytes: usize,
    pub max_slots: usize,
    pub fresh_entries: usize,
    pub stale_entries: usize,
    pub pending_retired_textures: usize,
    pub purge_epoch: u64,
    pub device_epoch: u64,
    pub recovering_from_device_lost: bool,
    pub total_inserts: u64,
    pub total_in_place_overwrites: u64,
    pub total_lru_evictions: u64,
    pub total_gate_denials: u64,
    pub total_purges: u64,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SnapshotInsertOutcome {
    Inserted {
        generation: u64,
        evicted_count: usize,
    },
    OverwrittenInPlace {
        generation: u64,
        evicted_count: usize,
    },
    DeniedByGate,
    RejectedOverBudget,
    RejectedStaleDevice,
}

#[derive(Clone, Debug)]
pub struct SnapshotCacheHit {
    pub key: SnapshotCacheKey,
    pub texture: Arc<SharedSnapshotTexture>,
    pub generation: u64,
    pub content_revision: u64,
    pub physical_size: (u32, u32),
    pub logical_size: [f32; 2],
    pub dpi_scale: f32,
    pub byte_size: usize,
    pub status: SnapshotEntryStatus,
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
    pressure_override_bytes: Option<usize>,
    pressure_callback: Option<Arc<dyn MemoryPressureBudgetCallback>>,
    capture_gate: Option<Arc<dyn PreviewCaptureGate>>,
    entries: FxHashMap<SnapshotCacheKey, PoolEntry>,
    lru_order: VecDeque<SnapshotCacheKey>,
    used_bytes: usize,
    next_generation: u64,
    purge_epoch: u64,
    device_epoch: u64,
    recovering_from_device_lost: bool,
    current_env: SnapshotEnvironment,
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
    #[must_use]
    pub fn new(config: SnapshotCachePoolConfig) -> Self {
        Self {
            inner: Arc::new(Mutex::new(SnapshotCachePoolInner::new(config))),
        }
    }

    #[must_use]
    pub fn with_defaults() -> Self {
        Self::new(SnapshotCachePoolConfig::default())
    }

    pub fn set_capture_gate(&self, gate: Arc<dyn PreviewCaptureGate>) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.capture_gate = Some(gate);
    }

    pub fn clear_capture_gate(&self) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.capture_gate = None;
    }

    #[must_use]
    pub fn is_capture_allowed(&self, key: SnapshotCacheKey) -> bool {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner
            .capture_gate
            .as_ref()
            .is_none_or(|gate| gate.allow_capture(key))
    }

    pub fn set_memory_pressure_budget_callback(
        &self,
        callback: Arc<dyn MemoryPressureBudgetCallback>,
    ) -> usize {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.pressure_callback = Some(callback);
        let limit = inner.effective_max_bytes();
        inner.enforce_dual_caps(limit)
    }

    pub fn clear_memory_pressure_budget_callback(&self) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.pressure_callback = None;
    }

    pub fn apply_memory_pressure_budget(&self, max_bytes: usize) -> usize {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.pressure_override_bytes = Some(max_bytes);
        let limit = inner.effective_max_bytes();
        inner.enforce_dual_caps(limit)
    }

    pub fn clear_memory_pressure_budget(&self) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.pressure_override_bytes = None;
    }

    pub fn refresh_memory_budget(&self) -> usize {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let limit = inner.effective_max_bytes();
        inner.enforce_dual_caps(limit)
    }

    pub fn insert_or_overwrite(
        &self,
        key: SnapshotCacheKey,
        texture: SharedSnapshotTexture,
        content_revision: u64,
        env: SnapshotEnvironment,
    ) -> SnapshotInsertOutcome {
        self.insert_or_overwrite_arc(key, Arc::new(texture), content_revision, env)
    }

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

    pub fn invalidate(&self, key: SnapshotCacheKey) -> bool {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.remove_entry_and_retire(key)
    }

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

    pub fn on_device_recovered(&self) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.recovering_from_device_lost = false;
    }

    #[must_use]
    pub fn drain_retired_textures(&self) -> Vec<Arc<SharedSnapshotTexture>> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        core::mem::take(&mut inner.retired_textures)
            .into_iter()
            .map(|item| item.texture)
            .collect()
    }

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

    pub fn flush_retired_to_renderer(&self, renderer: &mut unbound_gpu::Renderer) {
        let drained = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            core::mem::take(&mut inner.retired_textures)
        };
        for item in drained {
            Self::retire_arc_to_renderer_with_recycle(renderer, item.texture, item.recyclable);
        }
    }

    #[must_use]
    pub fn used_bytes(&self) -> usize {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.used_bytes
    }

    #[must_use]
    pub fn used_slots(&self) -> usize {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.entries.len()
    }

    #[must_use]
    pub fn effective_max_bytes(&self) -> usize {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.effective_max_bytes()
    }

    #[must_use]
    pub fn max_slots(&self) -> usize {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.max_slots()
    }

    #[must_use]
    pub fn purge_epoch(&self) -> u64 {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.purge_epoch
    }

    #[must_use]
    pub fn device_epoch(&self) -> u64 {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.device_epoch
    }

    #[must_use]
    pub fn is_recovering_from_device_lost(&self) -> bool {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.recovering_from_device_lost
    }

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

#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub struct WindowSnapshotSyncReport {
    pub overwritten_in_place: usize,
    pub released_handles: usize,
    pub reset_for_device_lost: bool,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ResolvedSnapshotHandle {
    pub handle: ExternalTextureHandle,
    pub status: SnapshotEntryStatus,
    pub physical_size: (u32, u32),
    pub logical_size: [f32; 2],
    pub dpi_scale: f32,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum ResolvedPreviewTexture {
    L1WarmSnapshot(ResolvedSnapshotHandle),
    L2StaticSdrExternal(StaticSdrPreviewSlot),
    L3MetadataFallback,
}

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

pub struct WindowSnapshotPoolBinding {
    pool: SnapshotCachePool,
    bound_handles: FxHashMap<SnapshotCacheKey, BoundWindowEntry>,
    last_device_epoch: u64,
}

impl WindowSnapshotPoolBinding {
    #[must_use]
    pub fn new(pool: SnapshotCachePool) -> Self {
        let last_device_epoch = pool.device_epoch();
        Self {
            pool,
            bound_handles: FxHashMap::default(),
            last_device_epoch,
        }
    }

    #[must_use]
    pub const fn pool(&self) -> &SnapshotCachePool {
        &self.pool
    }

    #[must_use]
    pub fn bound_slot_count(&self) -> usize {
        self.bound_handles.len()
    }

    #[must_use]
    pub fn has_bound_key(&self, key: SnapshotCacheKey) -> bool {
        self.bound_handles.contains_key(&key)
    }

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

    pub fn on_device_lost(&mut self) {
        self.bound_handles.clear();
        let _ = self.pool.on_device_lost();
        self.last_device_epoch = self.pool.device_epoch();
    }

    pub fn release_all(&mut self, asset_hub: &mut AssetHub) {
        for (_, entry) in self.bound_handles.drain() {
            let _ = asset_hub.release_external_texture(entry.handle);
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ActivePreviewCaptureConfig {
    pub stable_delay_ms: f64,
    pub dirty_min_interval_ms: f64,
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
    #[must_use]
    pub const fn realtime() -> Self {
        Self {
            stable_delay_ms: 0.0,
            dirty_min_interval_ms: 0.0,
            active_hover_or_playback_min_interval_ms: 0.0,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ActivePreviewCaptureTarget {
    pub active_key: SnapshotCacheKey,
    pub roi_logical: [f32; 4],
    pub content_revision: Option<u64>,
    pub hovering_active_tab: bool,
    pub active_playback: bool,
    pub max_target_size: Option<(u32, u32)>,
    pub max_z_cutoff: Option<u16>,
}

impl ActivePreviewCaptureTarget {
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

    #[must_use]
    pub const fn with_content_revision(mut self, revision: u64) -> Self {
        self.content_revision = Some(revision);
        self
    }

    #[must_use]
    pub const fn with_hovering_active_tab(mut self, hovering: bool) -> Self {
        self.hovering_active_tab = hovering;
        self
    }

    #[must_use]
    pub const fn with_active_playback(mut self, active_playback: bool) -> Self {
        self.active_playback = active_playback;
        self
    }

    #[must_use]
    pub const fn with_max_target_size(mut self, width: u32, height: u32) -> Self {
        self.max_target_size = Some((width, height));
        self
    }

    #[must_use]
    pub const fn with_max_z_cutoff(mut self, max_z_cutoff: Option<u16>) -> Self {
        self.max_z_cutoff = max_z_cutoff;
        self
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ActiveCaptureInput {
    pub active_key: SnapshotCacheKey,
    pub content_revision: u64,
    pub roi_logical: [f32; 4],
    pub viewport_logical: [f32; 2],
    pub dpi_scale: f32,
    pub theme_generation: u64,
    pub hovering_active_tab: bool,
    pub active_playback: bool,
    pub now_ms: f64,
    pub max_target_size: Option<(u32, u32)>,
    pub max_z_cutoff: Option<u16>,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PostFrameRoiCaptureTicket {
    pub key: SnapshotCacheKey,
    pub content_revision: u64,
    pub request: PostFrameRoiCaptureRequest,
    pub env: SnapshotEnvironment,
    pub purge_epoch: u64,
    pub scheduled_at_ms: f64,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CaptureSkipReason {
    GateDenied,
    BudgetZero,
    RecoveringFromDeviceLost,
    InvalidRoi,
    NotStabilized,
    UpToDate,
    Throttled,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum CaptureScheduleDecision {
    Capture(PostFrameRoiCaptureTicket),
    Skip(CaptureSkipReason),
}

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

const BUDGET_CONCURRENT_SLOT_DIVISOR: usize = 7;

pub(crate) const SNAPSHOT_RGBA8_BYTES_PER_PIXEL: usize = 4;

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
    #[must_use]
    pub fn new(config: ActivePreviewCaptureConfig) -> Self {
        Self {
            config,
            key_states: FxHashMap::default(),
            last_capture_ms_by_key: FxHashMap::default(),
        }
    }

    #[must_use]
    pub const fn config(&self) -> ActivePreviewCaptureConfig {
        self.config
    }

    pub fn set_config(&mut self, config: ActivePreviewCaptureConfig) {
        self.config = config;
    }

    #[must_use]
    pub fn pending_trailing_capture(&self) -> bool {
        self.key_states.values().any(|state| state.pending_trailing)
    }

    #[must_use]
    pub fn pending_trailing_capture_for_key(&self, key: SnapshotCacheKey) -> bool {
        self.key_states
            .get(&key)
            .is_some_and(|state| state.pending_trailing)
    }

    #[must_use]
    pub fn next_deadline_ms(&self) -> Option<f64> {
        self.key_states
            .values()
            .filter_map(|state| state.trailing_deadline_ms)
            .reduce(f64::min)
    }

    #[must_use]
    pub fn next_deadline_ms_for_key(&self, key: SnapshotCacheKey) -> Option<f64> {
        self.key_states
            .get(&key)
            .and_then(|state| state.trailing_deadline_ms)
    }

    #[must_use]
    pub fn next_wake_in(&self, now_ms: f64) -> Option<Duration> {
        let deadline = self.next_deadline_ms()?;
        let remaining_ms = (deadline - now_ms).max(0.0).ceil() as u64;
        Some(Duration::from_millis(remaining_ms))
    }

    pub fn clear_pending_trailing(&mut self) {
        for state in self.key_states.values_mut() {
            state.clear_pending_trailing();
        }
    }

    pub fn clear_pending_trailing_for_key(&mut self, key: SnapshotCacheKey) {
        if let Some(state) = self.key_states.get_mut(&key) {
            state.clear_pending_trailing();
        }
    }

    pub fn retain_active_keys(&mut self, active_keys: &[SnapshotCacheKey]) {
        self.key_states.retain(|key, _| active_keys.contains(key));
    }

    pub fn reset(&mut self) {
        self.key_states.clear();
        self.last_capture_ms_by_key.clear();
    }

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

    pub fn evaluate_many(
        &mut self,
        pool: &SnapshotCachePool,
        inputs: &[ActiveCaptureInput],
    ) -> Option<PostFrameRoiCaptureTicket> {
        if inputs.is_empty() {
            self.key_states.clear();
            return None;
        }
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

        let mut best_idx = 0usize;
        let mut best_priority = ready_candidates[0].0;
        for (idx, (priority, _, _)) in ready_candidates.iter().enumerate().skip(1) {
            if *priority > best_priority {
                best_idx = idx;
                best_priority = *priority;
            }
        }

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

    pub fn commit_capture(
        &mut self,
        pool: &SnapshotCachePool,
        ticket: PostFrameRoiCaptureTicket,
        result: PostFrameRoiCaptureResult,
        now_ms: f64,
    ) -> SnapshotInsertOutcome {
        if ticket.env.device_epoch != pool.device_epoch() {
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
        assert!(pool.touch_for_test(SnapshotCacheKey(1)));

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

        let slot_pool = SnapshotCachePool::new(SnapshotCachePoolConfig::new(
            DEFAULT_SNAPSHOT_POOL_MAX_BYTES,
            128,
        ));
        assert_eq!(slot_pool.max_slots(), MAX_SNAPSHOT_POOL_SLOTS);
        for i in 0..60u64 {
            let _ = slot_pool.insert_virtual_for_test(SnapshotCacheKey(i), 64, 64, 1, env);
        }
        assert_eq!(slot_pool.used_slots(), MAX_SNAPSHOT_POOL_SLOTS);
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

        assert_eq!(
            pool.insert_virtual_for_test(SnapshotCacheKey(2), 256, 160, 1, env),
            SnapshotInsertOutcome::DeniedByGate
        );
        assert_eq!(pool.used_slots(), 0);
        assert_eq!(pool.stats().total_gate_denials, 1);

        let one = 256 * 160 * 4;
        for k in [1u64, 3, 4] {
            assert!(matches!(
                pool.insert_virtual_for_test(SnapshotCacheKey(k), 256, 160, 1, env),
                SnapshotInsertOutcome::Inserted { .. }
            ));
        }
        assert_eq!(pool.used_slots(), 3);
        assert_eq!(pool.used_bytes(), one * 3);

        let pressure_limit = Arc::new(AtomicUsize::new(one * 2));
        let cb_limit = Arc::clone(&pressure_limit);
        let evicted = pool.set_memory_pressure_budget_callback(Arc::new(move || {
            cb_limit.load(Ordering::Relaxed)
        }));
        assert_eq!(evicted, 1);
        assert_eq!(pool.used_slots(), 2);
        assert!(!pool.contains_for_test(SnapshotCacheKey(1)));

        assert!(pool.invalidate(SnapshotCacheKey(3)));
        assert_eq!(pool.used_slots(), 1);
        assert_eq!(pool.used_bytes(), one);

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

        assert_eq!(pool.on_theme_changed(2), 1);
        assert_eq!(
            pool.entry_status_and_revision(SnapshotCacheKey(10)),
            Some((SnapshotEntryStatus::Stale, 1))
        );

        let env2 = make_env(2, 1.0, [1280.0, 720.0], 0);
        assert!(matches!(
            pool.insert_virtual_for_test(SnapshotCacheKey(10), 256, 160, 2, env2),
            SnapshotInsertOutcome::OverwrittenInPlace { .. }
        ));
        assert_eq!(
            pool.entry_status_and_revision(SnapshotCacheKey(10)),
            Some((SnapshotEntryStatus::Fresh, 2))
        );

        assert_eq!(pool.on_dpi_changed(1.5), 1);
        assert_eq!(
            pool.entry_status_and_revision(SnapshotCacheKey(10)),
            Some((SnapshotEntryStatus::Stale, 2))
        );

        let env3 = make_env(2, 1.5, [1280.0, 720.0], 0);
        let _ = pool.insert_virtual_for_test(SnapshotCacheKey(10), 256, 160, 3, env3);
        assert_eq!(pool.on_viewport_resized([1600.0, 900.0]), 1);
        assert_eq!(
            pool.entry_status_and_revision(SnapshotCacheKey(10)),
            Some((SnapshotEntryStatus::Stale, 3))
        );

        assert_eq!(pool.on_device_lost(), 1);
        assert!(pool.is_recovering_from_device_lost());
        assert_eq!(pool.used_bytes(), 0);
        assert_eq!(pool.used_slots(), 0);
        assert_eq!(pool.entry_status_and_revision(SnapshotCacheKey(10)), None);
        assert_eq!(
            pool.insert_virtual_for_test(SnapshotCacheKey(10), 256, 160, 4, env3),
            SnapshotInsertOutcome::RejectedStaleDevice
        );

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

        let _ = pool.insert_virtual_for_test(SnapshotCacheKey(7), 512, 304, 1, ticket0.env);
        sched
            .last_capture_ms_by_key
            .insert(SnapshotCacheKey(7), 0.0);

        assert_eq!(
            sched.evaluate(&pool, base_input(50.0, 1, true, false)),
            CaptureScheduleDecision::Skip(CaptureSkipReason::UpToDate)
        );
        assert!(!sched.pending_trailing_capture());
        assert_eq!(sched.next_deadline_ms(), None);

        let CaptureScheduleDecision::Capture(ticket1) =
            sched.evaluate(&pool, base_input(120.0, 2, false, false))
        else {
            panic!("expected 0ms immediate capture for discrete change after idle");
        };
        let _ = pool.insert_virtual_for_test(SnapshotCacheKey(7), 512, 304, 2, ticket1.env);
        sched
            .last_capture_ms_by_key
            .insert(SnapshotCacheKey(7), 120.0);

        assert_eq!(
            sched.evaluate(&pool, base_input(130.0, 3, true, false)),
            CaptureScheduleDecision::Skip(CaptureSkipReason::Throttled)
        );
        assert!(sched.pending_trailing_capture());
        assert_eq!(sched.next_deadline_ms(), Some(153.0));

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

        assert_eq!(
            sched.evaluate(&pool, base_input(180.0, 4, false, false)),
            CaptureScheduleDecision::Skip(CaptureSkipReason::Throttled)
        );
        assert!(sched.pending_trailing_capture());
        assert_eq!(sched.next_deadline_ms(), Some(253.0));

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
        assert!(hub.query_static_sdr_preview_slot(sdr_handle).is_none());

        hub.commit_external_texture_slot(sdr_handle, Ok(17));
        let l2 = hub
            .query_static_sdr_preview_slot(sdr_handle)
            .expect("ready SDR Rgba8Unorm must resolve L2 slot");
        assert_eq!(l2.handle, sdr_handle);
        assert_eq!(l2.slot, 17);
        assert_eq!((l2.width, l2.height), (4, 4));
        assert!(l2.srgb);
        assert!(!l2.hardware_srgb);

        let hdr_desc = ManagedExternalTextureDesc::new(4, 4, false)
            .with_format(ExternalTextureFormat::Rgba16Float);
        let hdr_handle = hub.upload_external_texture(hdr_desc, vec![0u8; 4 * 4 * 8]);
        hub.commit_external_texture_slot(hdr_handle, Ok(18));
        assert!(hub.query_static_sdr_preview_slot(hdr_handle).is_none());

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
        assert!(sched.pending_trailing_capture_for_key(key_dirty));
        assert!(sched.pending_trailing_capture_for_key(key_missing));
        assert!(sched.pending_trailing_capture_for_key(key_playback));
        assert_eq!(sched.next_deadline_ms(), Some(500.0));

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

        sched.retain_active_keys(&[key_keep]);
        assert!(!sched.pending_trailing_capture());
        assert_eq!(sched.next_deadline_ms(), None);
        assert_eq!(sched.next_wake_in(120.0), None);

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

        let CaptureScheduleDecision::Capture(t_16m) = sched.evaluate(&pool, make_input(1)) else {
            panic!("expected capture under 16 MiB default budget");
        };
        assert_eq!(t_16m.request.max_target_size, (768, 768));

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

        let _ = pool.apply_memory_pressure_budget(3);
        assert_eq!(
            sched.evaluate(&pool, make_input(100)),
            CaptureScheduleDecision::Skip(CaptureSkipReason::BudgetZero)
        );
    }
}
