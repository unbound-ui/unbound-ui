//! BC7 压缩纹理资产池、帧级上传节拍、真实 1 B/px 显存预算与离屏 LRU 驱逐状态机。
//!
//! 本模块独立于现有 RGBA8 `ShelfAtlas`，专为 Issue #246（#268 / #269 / #270 / #271）提供：
//!
//! * 按阈值分流：`<= 512px` 进入 [`HybridMultiPageAtlasAllocator`] 多页动态图集，
//!   `> 512px` 路由至独立 Bindless 外部纹理槽；
//! * 帧级上传节拍闸门：基于 [`CompressedUploadQueue`] 与 [`UploadPacingBudget`] 逐帧排空，
//!   支持按 `AssetId` 去重覆写与离屏即时取消；
//! * 1 B/px 真实显存记账与离屏 LRU 驱逐：通过内部可变性记录当前可见集（`touch`），
//!   防止在屏项被误逐；整页清空后自动移除冷页并发射 [`Bc7GpuOp::DestroyAtlasPage`]；
//! * 设备丢失（`recover_gpu`）全量失效清空与无头 / 非 BC7 硬件透明降级语义。

use std::cell::RefCell;
use std::collections::VecDeque;

use rustc_hash::{FxHashMap, FxHashSet};
use unbound_asset::{
    AssetError, AssetId, AtlasAllocation, AtlasPageId, CompressedTexturePayload,
    CompressedTextureRoute, CompressedUploadQueue, DEFAULT_COMPRESSED_ATLAS_THRESHOLD,
    HybridMultiPageAtlasAllocator, UploadPacingBudget, route_compressed_texture,
};
use unbound_gpu::device::{CompressedTextureBackend, CompressedTextureCapabilities};
use unbound_gpu::pipeline::{EXTERNAL_TEXTURE_BASE, EXTERNAL_TEXTURE_SLOTS};
use unbound_math::{Rect, Vec2};
use unbound_widgets::ResolvedImage;

use crate::DirtyFlags;
use crate::assets::{AssetResidency, ContentHash128, ContentHasher128};

/// 单张 `2048×2048` BC7 动态图集页的物理显存字节数（4 MiB，1 B/px）。
pub(crate) const BC7_ATLAS_PAGE_VRAM_BYTES: u64 = 2048 * 2048;

fn hash_bc7_payload(payload: &CompressedTexturePayload) -> ContentHash128 {
    let (stored_w, stored_h) = payload.stored_content_size();
    let mut h = ContentHasher128::new(b"bc7-unorm-v1");
    h.write_u32(payload.width());
    h.write_u32(payload.height());
    h.write_u32(payload.logical_width());
    h.write_u32(payload.logical_height());
    h.write_u32(stored_w);
    h.write_u32(stored_h);
    h.write_bool(payload.pre_rotated_cw90());
    h.write_bytes(payload.bytes());
    h.finish()
}

/// 默认 BC7 显存预算上限（128 MiB，按真实 1 B/px 记账）。
pub const DEFAULT_BC7_VRAM_BUDGET_BYTES: u64 = 128 * 1024 * 1024;

/// 默认 BC7 空图集页冷页保留帧数阈值（空置满 60 帧后再销毁，避免高频滚动反复建删图集页）。
pub const DEFAULT_BC7_COLD_PAGE_RETAIN_FRAMES: u64 = 60;

/// 无头 / 降级模拟模式下，图集页与独立大纹理在外部 Bindless 槽空间中的分界偏移。
const FALLBACK_PAGE_SLOT_COUNT: u32 = EXTERNAL_TEXTURE_SLOTS / 2;

/// 供窗口运行器在每帧渲染前消费的 BC7 压缩纹理 GPU 操作队列项。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Bc7GpuOp {
    /// 按需创建一张新的 `2048×2048` 动态 BC7 图集页并绑定 Bindless 槽位。
    CreateAtlasPage {
        /// 逻辑图集页标识。
        page_id: AtlasPageId,
    },
    /// 向指定动态 BC7 图集页的子矩形上传 4×4 块对齐的 BC7 压缩数据。
    UploadAtlasRegion {
        /// 目标逻辑图集页标识。
        page_id: AtlasPageId,
        /// 区域左上角 X 坐标（像素，4px 对齐）。
        x: u32,
        /// 区域左上角 Y 坐标（像素，4px 对齐）。
        y: u32,
        /// 区域宽度（像素，4px 对齐）。
        width: u32,
        /// 区域高度（像素，4px 对齐）。
        height: u32,
        /// 紧凑 BC7 压缩块字节（长度精确等于 `width * height`）。
        bytes: Vec<u8>,
    },
    /// 销毁已变空的冷 BC7 图集页并延迟归还其 Bindless 槽位。
    DestroyAtlasPage {
        /// 待销毁的逻辑图集页标识。
        page_id: AtlasPageId,
    },
    /// 为 `> 512px` 大图创建并异步上传独立 BC7 Bindless 外部纹理。
    UploadStandalone {
        /// 资产唯一标识。
        asset_id: AssetId,
        /// 纹理宽度（像素，4px 对齐）。
        width: u32,
        /// 纹理高度（像素，4px 对齐）。
        height: u32,
        /// 紧凑 BC7 压缩块字节（长度精确等于 `width * height`）。
        bytes: Vec<u8>,
    },
    /// 销毁独立 BC7 外部纹理并延迟归还其 Bindless 槽位。
    DestroyStandalone {
        /// 资产唯一标识。
        asset_id: AssetId,
        /// 绑定的外部 Bindless 槽位索引。
        slot: u32,
    },
}

/// 单个逻辑 BC7 图集页的 Bindless 槽位绑定状态。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Bc7PageSlotState {
    /// 等待窗口运行器在 GPU 侧创建并回写 Bindless 槽位。
    Pending,
    /// 已绑定到有效的外部 Bindless 槽位（`48..304`）。
    Ready(u32),
    /// GPU 创建或绑定失败。
    Failed,
}

/// 对外公开的压缩纹理资产 GPU 可采样就绪态。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum CompressedAssetState {
    /// 资产中心不存在该标识。
    Missing,
    /// 已进入应用侧帧级节拍上传队列，尚未分配 GPU 槽位。
    Queued,
    /// 已分配逻辑图集页或独立槽，正在等待窗口运行器完成 GPU 上传与 Bindless 绑定回写。
    PendingGpu,
    /// 已绑定有效 GPU 槽位，可供着色器直接采样。
    Ready,
    /// 已被 LRU 驱逐、主动取消或因设备恢复失效。
    Evicted,
    /// 分配或 GPU 上传失败。
    Failed,
}

/// 单条 BC7 资产当前的驻留形态。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Bc7EntryStorage {
    /// 已进入节拍上传队列，等待后续帧出队上传。
    Queued,
    /// 已分配到多页动态图集的指定子区域。
    Atlas(AtlasAllocation),
    /// 已路由至独立 Bindless 外部槽。
    Standalone {
        /// 绑定的外部 Bindless 槽位（原生模式下由运行器异步回写）。
        slot: Option<u32>,
    },
    /// 已被 LRU 驱逐、主动取消或因 `recover_gpu` 失效（渲染回退为占位符）。
    Evicted,
    /// 分配或 GPU 上传失败。
    Failed,
}

/// 单条 BC7 资产的元数据与 LRU 时间戳。
#[derive(Clone, Debug)]
struct Bc7Entry {
    width: u32,
    height: u32,
    logical_width: u32,
    logical_height: u32,
    stored_content_width: u32,
    stored_content_height: u32,
    pre_rotated_cw90: bool,
    /// 当前逻辑条目的显存字节数（共享物理内容的副句柄为 0 以防重复记账）。
    vram_bytes: u64,
    storage: Bc7EntryStorage,
    content_key: Option<ContentHash128>,
    last_used_frame: u64,
}

/// BC7 内容寻址去重物理存储项（附带引用计数与 0-ref 延迟 LRU 时间戳）。
#[derive(Clone, Debug)]
struct Bc7ContentEntry {
    owner_id: AssetId,
    storage: Bc7EntryStorage,
    vram_bytes: u64,
    ref_count: usize,
    zero_ref_since: Option<u64>,
    holders: Vec<AssetId>,
}

/// BC7 动态图集页内的只读装箱子项信息。
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Bc7PoolPackingItem {
    pub(crate) asset_id: AssetId,
    pub(crate) x: u32,
    pub(crate) y: u32,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) uv_bounds: [f32; 4],
    pub(crate) vram_bytes: u64,
}

/// 嵌入 [`crate::AssetHub`] 内部的 BC7 压缩资产池状态机。
#[derive(Debug)]
pub(crate) struct Bc7AssetPool {
    capabilities: CompressedTextureCapabilities,
    /// 是否已挂载真实 GPU 渲染器（纯无头模式下为 `false`，保持确定性模拟槽位）。
    gpu_backed: bool,
    vram_budget_bytes: u64,
    upload_pacing: UploadPacingBudget,
    atlas_threshold_px: u32,
    allocator: HybridMultiPageAtlasAllocator,
    upload_queue: CompressedUploadQueue,
    entries: FxHashMap<AssetId, Bc7Entry>,
    page_slots: FxHashMap<AtlasPageId, Bc7PageSlotState>,
    cold_page_retain_frames: u64,
    empty_page_since: FxHashMap<AtlasPageId, u64>,
    pending_ops: Vec<Bc7GpuOp>,
    current_frame: u64,
    vram_bytes: u64,
    standalone_vram_bytes: u64,
    zero_ref_retain_frames: u64,
    content_cache: FxHashMap<ContentHash128, Bc7ContentEntry>,
    /// 待窗口运行器异步回写 Bindless 槽位的独立 BC7 上传队列（`owner_id -> FIFO content_key`）。
    pending_standalone_uploads: FxHashMap<AssetId, VecDeque<ContentHash128>>,
    uploads_this_frame: usize,
    eviction_count: u64,
    dirty: bool,
    /// 本帧视图构建过程中通过 `resolve` 实际绘制的资产集合（早退帧沿用上一帧集合）。
    view_touched: RefCell<FxHashSet<AssetId>>,
    /// 外部调用 `AssetHub::touch` 显式声明保护的资产集合（每帧末 LRU 完成后清空）。
    explicit_touched: RefCell<FxHashSet<AssetId>>,
    /// 本帧刚刚从节拍队列出队上传的资产集合（防止同帧刚上传即被驱逐）。
    uploaded_this_frame: FxHashSet<AssetId>,
    /// 无头 / 降级模式下独立大纹理模拟槽位递增游标。
    next_fallback_standalone_offset: u32,
    /// 最近新进入 [`CompressedAssetState::Ready`] 状态的资产队列（供下游驱动进度与淡入）。
    newly_ready: Vec<AssetId>,
}

impl Default for Bc7AssetPool {
    fn default() -> Self {
        Self::new()
    }
}

impl Bc7AssetPool {
    /// 创建默认无头 / 降级配置的 BC7 压缩资产池。
    #[must_use]
    pub(crate) fn new() -> Self {
        Self {
            capabilities: CompressedTextureCapabilities {
                supports_bc7: false,
                active_backend: CompressedTextureBackend::Rgba8Fallback,
            },
            gpu_backed: false,
            vram_budget_bytes: DEFAULT_BC7_VRAM_BUDGET_BYTES,
            upload_pacing: UploadPacingBudget::default(),
            atlas_threshold_px: DEFAULT_COMPRESSED_ATLAS_THRESHOLD,
            allocator: HybridMultiPageAtlasAllocator::new(),
            upload_queue: CompressedUploadQueue::default(),
            entries: FxHashMap::default(),
            page_slots: FxHashMap::default(),
            cold_page_retain_frames: DEFAULT_BC7_COLD_PAGE_RETAIN_FRAMES,
            empty_page_since: FxHashMap::default(),
            pending_ops: Vec::new(),
            current_frame: 0,
            vram_bytes: 0,
            standalone_vram_bytes: 0,
            zero_ref_retain_frames: DEFAULT_BC7_COLD_PAGE_RETAIN_FRAMES,
            content_cache: FxHashMap::default(),
            pending_standalone_uploads: FxHashMap::default(),
            uploads_this_frame: 0,
            eviction_count: 0,
            dirty: false,
            view_touched: RefCell::new(FxHashSet::default()),
            explicit_touched: RefCell::new(FxHashSet::default()),
            uploaded_this_frame: FxHashSet::default(),
            next_fallback_standalone_offset: 0,
            newly_ready: Vec::new(),
        }
    }

    /// 同步当前设备的 BC7 压缩纹理硬件能力。
    pub(crate) fn set_capabilities(&mut self, caps: CompressedTextureCapabilities) {
        self.capabilities = caps;
    }

    /// 标记当前 BC7 资产池是否已挂载真实 GPU 渲染器。
    ///
    /// 挂载真实 GPU 时（含非 BC7 RGBA8 降级路径），新页与独立大图必须等待渲染器回写
    /// 真实 Bindless 槽位前保持未就绪占位态；纯无头模式保持确定性模拟槽位。
    pub(crate) fn set_gpu_backed(&mut self, gpu_backed: bool) {
        self.gpu_backed = gpu_backed;
    }

    /// 查询当前设备的 BC7 压缩纹理能力快照。
    #[must_use]
    pub(crate) const fn capabilities(&self) -> CompressedTextureCapabilities {
        self.capabilities
    }

    /// 设置 BC7 显存预算上限（字节，按物理页总字节 + 独立大纹理计）。
    pub(crate) fn set_vram_budget_bytes(&mut self, budget_bytes: u64) {
        self.vram_budget_bytes = budget_bytes;
        if self.physical_vram_bytes() > budget_bytes || self.vram_bytes > budget_bytes {
            self.dirty = true;
        }
    }

    /// 设置 0-ref 去重内容延迟 LRU 保留帧数阈值（`0` 表示引用归零时立即释放物理存储）。
    pub(crate) fn set_zero_ref_retain_frames(&mut self, frames: u64) {
        self.zero_ref_retain_frames = frames;
        if frames == 0 {
            self.reclaim_expired_zero_ref_entries();
        }
    }

    /// 查询当前 BC7 显存预算上限（字节）。
    #[must_use]
    pub(crate) const fn vram_budget_bytes(&self) -> u64 {
        self.vram_budget_bytes
    }

    /// 设置帧级上传节拍预算。
    pub(crate) fn set_upload_pacing(&mut self, budget: UploadPacingBudget) {
        self.upload_pacing = budget;
    }

    /// 查询当前帧级上传节拍预算。
    #[must_use]
    pub(crate) const fn upload_pacing(&self) -> UploadPacingBudget {
        self.upload_pacing
    }

    /// 设置图集与独立外部槽的尺寸分流阈值（像素）。
    pub(crate) fn set_atlas_threshold(&mut self, threshold_px: u32) {
        self.atlas_threshold_px = threshold_px;
    }

    /// 设置空图集页冷页保留帧数阈值（`0` 表示变空当帧立即销毁）。
    pub(crate) fn set_cold_page_retain_frames(&mut self, frames: u64) {
        self.cold_page_retain_frames = frames;
    }

    /// 查询当前空图集页冷页保留帧数阈值。
    #[must_use]
    pub(crate) const fn cold_page_retain_frames(&self) -> u64 {
        self.cold_page_retain_frames
    }

    /// 为指定 `AssetId` 提交 BC7 压缩载荷并排入节拍上传队列（命中已有内容哈希时零上传复用物理存储）。
    ///
    /// 若该 `AssetId` 已在队列中则就地去重覆写；若曾被驱逐或失效则重新进入排队状态。
    pub(crate) fn submit_for(
        &mut self,
        id: AssetId,
        payload: CompressedTexturePayload,
    ) -> Result<AssetId, AssetError> {
        let width = payload.width();
        let height = payload.height();
        let logical_width = payload.logical_width();
        let logical_height = payload.logical_height();
        let (stored_content_width, stored_content_height) = payload.stored_content_size();
        let pre_rotated_cw90 = payload.pre_rotated_cw90();
        let content_key = hash_bc7_payload(&payload);

        // 内容寻址去重快路径：物理内容已驻留（含 0-ref 延迟 LRU 池）时零入队零上传复用。
        if self.content_cache.contains_key(&content_key) {
            let _ = self.upload_queue.cancel(id);
            let already_same_key = self
                .entries
                .get(&id)
                .is_some_and(|e| e.content_key == Some(content_key));
            if !already_same_key {
                self.detach_entry_from_content(id);
            }
            if let Some(shared) = self.content_cache.get_mut(&content_key) {
                if !shared.holders.contains(&id) {
                    shared.holders.push(id);
                    shared.ref_count = shared.ref_count.saturating_add(1);
                }
                shared.zero_ref_since = None;
                let storage = shared.storage;
                let is_ready = match storage {
                    Bc7EntryStorage::Atlas(alloc) => matches!(
                        self.page_slots.get(&alloc.page),
                        Some(Bc7PageSlotState::Ready(_))
                    ),
                    Bc7EntryStorage::Standalone { slot: Some(_) } => true,
                    _ => false,
                };
                self.entries.insert(
                    id,
                    Bc7Entry {
                        width,
                        height,
                        logical_width,
                        logical_height,
                        stored_content_width,
                        stored_content_height,
                        pre_rotated_cw90,
                        vram_bytes: 0,
                        storage,
                        content_key: Some(content_key),
                        last_used_frame: self.current_frame,
                    },
                );
                if is_ready {
                    self.newly_ready.push(id);
                }
                self.dirty = true;
                return Ok(id);
            }
        }

        self.upload_queue.enqueue(id, payload)?;

        match self.entries.get_mut(&id) {
            Some(entry) => {
                // 若已有活跃驻留存储，保留旧尺寸直至 `poll_frame()` 真正出队替换，
                // 避免排队期间旧 `Standalone` 纹理采样尺寸错配。
                if !matches!(
                    entry.storage,
                    Bc7EntryStorage::Atlas(_) | Bc7EntryStorage::Standalone { .. }
                ) {
                    entry.width = width;
                    entry.height = height;
                    entry.logical_width = logical_width;
                    entry.logical_height = logical_height;
                    entry.stored_content_width = stored_content_width;
                    entry.stored_content_height = stored_content_height;
                    entry.pre_rotated_cw90 = pre_rotated_cw90;
                    entry.storage = Bc7EntryStorage::Queued;
                    entry.content_key = None;
                }
            }
            None => {
                self.entries.insert(
                    id,
                    Bc7Entry {
                        width,
                        height,
                        logical_width,
                        logical_height,
                        stored_content_width,
                        stored_content_height,
                        pre_rotated_cw90,
                        vram_bytes: 0,
                        storage: Bc7EntryStorage::Queued,
                        content_key: None,
                        last_used_frame: self.current_frame,
                    },
                );
            }
        }
        self.dirty = true;
        Ok(id)
    }

    /// 主动释放指定 BC7 资产的逻辑引用；引用计数归零后进入 0-ref 延迟 LRU 回收。
    pub(crate) fn release_asset(&mut self, id: AssetId) -> bool {
        let cancelled_queued = self.upload_queue.cancel(id);
        if !self.entries.contains_key(&id) {
            return cancelled_queued;
        }
        self.detach_entry_from_content(id);
        if let Some(entry) = self.entries.get_mut(&id) {
            entry.storage = Bc7EntryStorage::Evicted;
            entry.vram_bytes = 0;
            entry.content_key = None;
        }
        self.dirty = true;
        true
    }

    /// 立即取消队列中尚未上传的压缩纹理任务。
    pub(crate) fn cancel_upload(&mut self, id: AssetId) -> bool {
        if !self.upload_queue.cancel(id) {
            return false;
        }
        if let Some(entry) = self.entries.get_mut(&id) {
            if entry.storage == Bc7EntryStorage::Queued {
                entry.storage = Bc7EntryStorage::Evicted;
            }
        }
        self.dirty = true;
        true
    }

    /// 显式标记资产在本帧活跃，防止被帧末 LRU 驱逐。
    pub(crate) fn touch_explicit(&self, id: AssetId) {
        self.explicit_touched.borrow_mut().insert(id);
    }

    /// 在视图构建开始前清空上一帧由 `resolve` 采集的可见集合。
    pub(crate) fn begin_view_pass(&mut self) {
        self.view_touched.borrow_mut().clear();
    }

    /// 帧初按上传节拍排空批次、执行图集/独立槽分流分配并生成 [`Bc7GpuOp`]。
    pub(crate) fn poll_frame(&mut self) -> DirtyFlags {
        self.current_frame = self.current_frame.wrapping_add(1).max(1);
        self.uploads_this_frame = 0;
        self.uploaded_this_frame.clear();

        // 先回收已满 0-ref 延迟保留期的去重内容项。
        self.reclaim_expired_zero_ref_entries();

        let batch = self.upload_queue.drain_batch(self.upload_pacing);
        for item in batch.items {
            let id = item.id;
            let payload = item.payload;
            let width = payload.width();
            let height = payload.height();
            let logical_width = payload.logical_width();
            let logical_height = payload.logical_height();
            let (stored_content_width, stored_content_height) = payload.stored_content_size();
            let pre_rotated_cw90 = payload.pre_rotated_cw90();
            let entry_vram = payload.vram_bytes();
            let content_key = hash_bc7_payload(&payload);

            // 若同 AssetId 之前已有驻留记录（覆写更新），先脱离旧引用。
            self.detach_entry_from_content(id);

            // 同帧批次内命中内容去重：直接复用物理存储，不发出重复 GPU 上传操作。
            if let Some(shared) = self.content_cache.get_mut(&content_key) {
                if !shared.holders.contains(&id) {
                    shared.holders.push(id);
                    shared.ref_count = shared.ref_count.saturating_add(1);
                }
                shared.zero_ref_since = None;
                let storage = shared.storage;
                let is_ready = match storage {
                    Bc7EntryStorage::Atlas(alloc) => matches!(
                        self.page_slots.get(&alloc.page),
                        Some(Bc7PageSlotState::Ready(_))
                    ),
                    Bc7EntryStorage::Standalone { slot: Some(_) } => true,
                    _ => false,
                };
                self.entries.insert(
                    id,
                    Bc7Entry {
                        width,
                        height,
                        logical_width,
                        logical_height,
                        stored_content_width,
                        stored_content_height,
                        pre_rotated_cw90,
                        vram_bytes: 0,
                        storage,
                        content_key: Some(content_key),
                        last_used_frame: self.current_frame,
                    },
                );
                self.uploaded_this_frame.insert(id);
                if is_ready {
                    self.newly_ready.push(id);
                }
                self.dirty = true;
                continue;
            }

            match route_compressed_texture(width, height, self.atlas_threshold_px) {
                CompressedTextureRoute::AtlasPage => match self.allocator.allocate(width, height) {
                    Ok((alloc, created_page)) => {
                        self.empty_page_since.remove(&alloc.page);
                        if created_page {
                            self.pending_ops.push(Bc7GpuOp::CreateAtlasPage {
                                page_id: alloc.page,
                            });
                            let initial_state = if self.gpu_backed || self.capabilities.supports_bc7
                            {
                                Bc7PageSlotState::Pending
                            } else {
                                Bc7PageSlotState::Ready(
                                    self.allocate_fallback_page_slot(alloc.page),
                                )
                            };
                            self.page_slots.insert(alloc.page, initial_state);
                        }
                        self.pending_ops.push(Bc7GpuOp::UploadAtlasRegion {
                            page_id: alloc.page,
                            x: alloc.x,
                            y: alloc.y,
                            width,
                            height,
                            bytes: payload.into_bytes(),
                        });
                        let storage = Bc7EntryStorage::Atlas(alloc);
                        self.entries.insert(
                            id,
                            Bc7Entry {
                                width,
                                height,
                                logical_width,
                                logical_height,
                                stored_content_width,
                                stored_content_height,
                                pre_rotated_cw90,
                                vram_bytes: entry_vram,
                                storage,
                                content_key: Some(content_key),
                                last_used_frame: self.current_frame,
                            },
                        );
                        self.content_cache.insert(
                            content_key,
                            Bc7ContentEntry {
                                owner_id: id,
                                storage,
                                vram_bytes: entry_vram,
                                ref_count: 1,
                                zero_ref_since: None,
                                holders: vec![id],
                            },
                        );
                        self.vram_bytes = self.vram_bytes.saturating_add(entry_vram);
                        self.uploaded_this_frame.insert(id);
                        self.uploads_this_frame += 1;
                        if matches!(
                            self.page_slots.get(&alloc.page),
                            Some(Bc7PageSlotState::Ready(_))
                        ) {
                            self.newly_ready.push(id);
                        }
                        self.dirty = true;
                    }
                    Err(_) => {
                        self.entries.insert(
                            id,
                            Bc7Entry {
                                width,
                                height,
                                logical_width,
                                logical_height,
                                stored_content_width,
                                stored_content_height,
                                pre_rotated_cw90,
                                vram_bytes: 0,
                                storage: Bc7EntryStorage::Failed,
                                content_key: None,
                                last_used_frame: self.current_frame,
                            },
                        );
                        self.dirty = true;
                    }
                },
                CompressedTextureRoute::ExternalStandalone => {
                    let initial_slot = if self.gpu_backed || self.capabilities.supports_bc7 {
                        None
                    } else {
                        Some(self.allocate_fallback_standalone_slot())
                    };
                    self.pending_ops.push(Bc7GpuOp::UploadStandalone {
                        asset_id: id,
                        width,
                        height,
                        bytes: payload.into_bytes(),
                    });
                    if initial_slot.is_none() {
                        self.pending_standalone_uploads
                            .entry(id)
                            .or_default()
                            .push_back(content_key);
                    }
                    let storage = Bc7EntryStorage::Standalone { slot: initial_slot };
                    self.entries.insert(
                        id,
                        Bc7Entry {
                            width,
                            height,
                            logical_width,
                            logical_height,
                            stored_content_width,
                            stored_content_height,
                            pre_rotated_cw90,
                            vram_bytes: entry_vram,
                            storage,
                            content_key: Some(content_key),
                            last_used_frame: self.current_frame,
                        },
                    );
                    self.content_cache.insert(
                        content_key,
                        Bc7ContentEntry {
                            owner_id: id,
                            storage,
                            vram_bytes: entry_vram,
                            ref_count: 1,
                            zero_ref_since: None,
                            holders: vec![id],
                        },
                    );
                    self.vram_bytes = self.vram_bytes.saturating_add(entry_vram);
                    self.standalone_vram_bytes =
                        self.standalone_vram_bytes.saturating_add(entry_vram);
                    self.uploaded_this_frame.insert(id);
                    self.uploads_this_frame += 1;
                    if initial_slot.is_some() {
                        self.newly_ready.push(id);
                    }
                    self.dirty = true;
                }
            }
        }

        // 统一回收空置已满冷页保留帧数的空图集页（按 page_id 升序保持确定性）。
        let mut expired_pages: Vec<AtlasPageId> = self
            .empty_page_since
            .iter()
            .filter_map(|(&page_id, &since_frame)| {
                if self.allocator.is_page_empty(page_id)
                    && self.current_frame.saturating_sub(since_frame)
                        >= self.cold_page_retain_frames
                {
                    Some(page_id)
                } else {
                    None
                }
            })
            .collect();
        expired_pages.sort_unstable_by_key(|page_id| page_id.0);
        for page_id in expired_pages {
            self.empty_page_since.remove(&page_id);
            let _ = self.allocator.remove_empty_page(page_id);
            self.page_slots.remove(&page_id);
            self.pending_ops
                .push(Bc7GpuOp::DestroyAtlasPage { page_id });
            self.dirty = true;
        }

        if core::mem::take(&mut self.dirty) {
            DirtyFlags::PAINT
        } else {
            DirtyFlags::NONE
        }
    }

    /// 帧末执行显存预算检查与离屏 LRU 驱逐（按物理页总字节 `active_pages * 4 MiB` + 独立纹理驱动预算）。
    ///
    /// 返回本帧是否发生了驱逐（若发生驱逐则下一帧应重绘以更新占位表现）。
    pub(crate) fn finish_frame_lru(&mut self) -> bool {
        let mut protected = FxHashSet::default();
        protected.extend(self.view_touched.borrow().iter().copied());
        protected.extend(self.explicit_touched.borrow().iter().copied());
        protected.extend(self.uploaded_this_frame.iter().copied());
        self.explicit_touched.borrow_mut().clear();

        // 刷新本帧所有受保护驻留条目的最近使用帧号。
        for &id in &protected {
            if let Some(entry) = self.entries.get_mut(&id) {
                if matches!(
                    entry.storage,
                    Bc7EntryStorage::Atlas(_) | Bc7EntryStorage::Standalone { .. }
                ) {
                    entry.last_used_frame = self.current_frame;
                }
            }
        }

        if self.physical_vram_bytes() <= self.vram_budget_bytes
            && self.vram_bytes <= self.vram_budget_bytes
        {
            return false;
        }

        let mut evicted_any = false;

        // 优先回收 0-ref 延迟 LRU 池中的内容项。
        let mut zero_ref_candidates: Vec<(u64, u128, ContentHash128)> = self
            .content_cache
            .iter()
            .filter_map(|(&key, entry)| {
                (entry.ref_count == 0).then_some((entry.zero_ref_since.unwrap_or(0), key.0, key))
            })
            .collect();
        zero_ref_candidates.sort_unstable();
        for (_, _, key) in zero_ref_candidates {
            if !self.is_over_budget_for_eviction() {
                break;
            }
            if self.destroy_content_entry(key) > 0 {
                evicted_any = true;
            }
        }

        if !self.is_over_budget_for_eviction() {
            return evicted_any;
        }

        // 仅驱逐所有持有句柄均不在受保护集合中的离屏驻留物理项，按最旧使用帧号排序。
        let mut candidates: Vec<(u64, u32, ContentHash128)> = self
            .content_cache
            .iter()
            .filter_map(|(&key, shared)| {
                if shared.ref_count == 0 {
                    return None;
                }
                if shared.holders.iter().any(|h| protected.contains(h)) {
                    return None;
                }
                let latest_used = shared
                    .holders
                    .iter()
                    .filter_map(|h| self.entries.get(h).map(|e| e.last_used_frame))
                    .max()
                    .unwrap_or(0);
                Some((latest_used, shared.owner_id.raw(), key))
            })
            .collect();
        candidates.sort_unstable();

        for (_, _, key) in candidates {
            if !self.is_over_budget_for_eviction() {
                break;
            }
            let evicted_holders = self.destroy_content_entry(key);
            if evicted_holders > 0 {
                self.eviction_count = self.eviction_count.saturating_add(evicted_holders as u64);
                self.dirty = true;
                evicted_any = true;
            }
        }

        evicted_any
    }

    #[inline]
    fn occupied_page_count(&self) -> usize {
        self.allocator
            .active_page_count()
            .saturating_sub(self.empty_page_since.len())
    }

    #[inline]
    fn budget_pressure_vram_bytes(&self) -> u64 {
        (self.occupied_page_count() as u64)
            .saturating_mul(BC7_ATLAS_PAGE_VRAM_BYTES)
            .saturating_add(self.standalone_vram_bytes)
    }

    #[inline]
    fn is_over_budget_for_eviction(&self) -> bool {
        self.budget_pressure_vram_bytes() > self.vram_budget_bytes
            || self.vram_bytes > self.vram_budget_bytes
    }

    fn reclaim_expired_zero_ref_entries(&mut self) {
        let mut expired: Vec<(u64, u128, ContentHash128)> = self
            .content_cache
            .iter()
            .filter_map(|(&key, entry)| {
                if entry.ref_count == 0
                    && entry.zero_ref_since.is_some_and(|since| {
                        self.current_frame.saturating_sub(since) >= self.zero_ref_retain_frames
                    })
                {
                    Some((entry.zero_ref_since.unwrap_or(0), key.0, key))
                } else {
                    None
                }
            })
            .collect();
        expired.sort_unstable();
        for (_, _, key) in expired {
            let _ = self.destroy_content_entry(key);
        }
    }

    /// 将单个逻辑 `AssetId` 从其关联的内容去重项解除绑定；引用归零时立即销毁或进入延迟 LRU。
    fn detach_entry_from_content(&mut self, id: AssetId) {
        let Some(content_key) = self.entries.get_mut(&id).and_then(|e| e.content_key.take()) else {
            return;
        };
        let mut destroy_now = false;
        if let Some(shared) = self.content_cache.get_mut(&content_key) {
            let prev_len = shared.holders.len();
            shared.holders.retain(|h| *h != id);
            if shared.holders.len() != prev_len {
                shared.ref_count = shared.ref_count.saturating_sub(1);
            }
            if shared.ref_count == 0 {
                if self.zero_ref_retain_frames == 0 {
                    destroy_now = true;
                } else {
                    shared.zero_ref_since = Some(self.current_frame);
                }
            }
        }
        if destroy_now {
            let _ = self.destroy_content_entry(content_key);
        }
    }

    /// 彻底销毁一条物理内容项及其底层图集分配/独立外部槽，并将所有关联逻辑句柄置为 `Evicted`。
    fn destroy_content_entry(&mut self, content_key: ContentHash128) -> usize {
        let Some(shared) = self.content_cache.remove(&content_key) else {
            return 0;
        };
        let evicted_holders = shared.holders.len();
        for holder in shared.holders {
            if let Some(entry) = self.entries.get_mut(&holder) {
                entry.storage = Bc7EntryStorage::Evicted;
                entry.vram_bytes = 0;
                entry.content_key = None;
            }
        }
        self.vram_bytes = self.vram_bytes.saturating_sub(shared.vram_bytes);
        match shared.storage {
            Bc7EntryStorage::Atlas(alloc) => {
                let _ = self.allocator.free(alloc);
                if self.allocator.is_page_empty(alloc.page) {
                    if self.cold_page_retain_frames == 0 {
                        let _ = self.allocator.remove_empty_page(alloc.page);
                        self.page_slots.remove(&alloc.page);
                        self.empty_page_since.remove(&alloc.page);
                        self.pending_ops.push(Bc7GpuOp::DestroyAtlasPage {
                            page_id: alloc.page,
                        });
                    } else {
                        self.empty_page_since
                            .entry(alloc.page)
                            .or_insert(self.current_frame);
                    }
                }
            }
            Bc7EntryStorage::Standalone { slot } => {
                self.standalone_vram_bytes =
                    self.standalone_vram_bytes.saturating_sub(shared.vram_bytes);
                if let Some(slot) = slot {
                    self.pending_ops.push(Bc7GpuOp::DestroyStandalone {
                        asset_id: shared.owner_id,
                        slot,
                    });
                }
            }
            Bc7EntryStorage::Queued | Bc7EntryStorage::Evicted | Bc7EntryStorage::Failed => {}
        }
        self.dirty = true;
        evicted_holders
    }

    /// 取出并清空本帧累积的 BC7 GPU 操作列表。
    pub(crate) fn take_ops(&mut self) -> Vec<Bc7GpuOp> {
        core::mem::take(&mut self.pending_ops)
    }

    /// 由窗口运行器回写动态 BC7 图集页的 Bindless 槽位分配结果。
    pub(crate) fn commit_page_slot(&mut self, page_id: AtlasPageId, slot: Result<u32, String>) {
        let Some(state) = self.page_slots.get_mut(&page_id) else {
            return;
        };
        match slot {
            Ok(bound_slot) => {
                let was_ready = matches!(*state, Bc7PageSlotState::Ready(_));
                *state = Bc7PageSlotState::Ready(bound_slot);
                if !was_ready {
                    for (&id, entry) in &self.entries {
                        if matches!(entry.storage, Bc7EntryStorage::Atlas(alloc) if alloc.page == page_id)
                        {
                            self.newly_ready.push(id);
                        }
                    }
                }
            }
            Err(_) => {
                *state = Bc7PageSlotState::Failed;
                self.empty_page_since.remove(&page_id);
                let _ = self.allocator.remove_page(page_id);
                let failed_keys: Vec<ContentHash128> = self
                    .content_cache
                    .iter()
                    .filter_map(|(&key, shared)| {
                        matches!(shared.storage, Bc7EntryStorage::Atlas(alloc) if alloc.page == page_id)
                            .then_some(key)
                    })
                    .collect();
                for key in failed_keys {
                    if let Some(shared) = self.content_cache.remove(&key) {
                        self.vram_bytes = self.vram_bytes.saturating_sub(shared.vram_bytes);
                        for holder in shared.holders {
                            if let Some(entry) = self.entries.get_mut(&holder) {
                                entry.vram_bytes = 0;
                                entry.storage = Bc7EntryStorage::Failed;
                                entry.content_key = None;
                            }
                        }
                    }
                }
            }
        }
        self.dirty = true;
    }

    /// 由窗口运行器回写独立 BC7 外部纹理的 Bindless 槽位分配结果（同步更新全部共享逻辑句柄；
    /// 若原提交句柄在回写前已释放但共享组仍存活则继续回写共享组，若整组已销毁则补发
    /// [`Bc7GpuOp::DestroyStandalone`] 回收槽位与显存）。
    pub(crate) fn commit_standalone_slot(&mut self, asset_id: AssetId, slot: Result<u32, String>) {
        let queued_key = if let Some(queue) = self.pending_standalone_uploads.get_mut(&asset_id) {
            let key = queue.pop_front();
            if queue.is_empty() {
                self.pending_standalone_uploads.remove(&asset_id);
            }
            key
        } else {
            None
        };
        let from_pending_queue = queued_key.is_some();
        let content_key = queued_key.or_else(|| {
            self.entries
                .get(&asset_id)
                .and_then(|entry| entry.content_key)
        });
        let Some(content_key) = content_key else {
            return;
        };
        match slot {
            Ok(bound_slot) => {
                let Some(shared) = self.content_cache.get_mut(&content_key) else {
                    if from_pending_queue {
                        self.pending_ops.push(Bc7GpuOp::DestroyStandalone {
                            asset_id,
                            slot: bound_slot,
                        });
                        self.dirty = true;
                    }
                    return;
                };
                if shared.owner_id != asset_id
                    || !matches!(shared.storage, Bc7EntryStorage::Standalone { .. })
                {
                    if from_pending_queue {
                        self.pending_ops.push(Bc7GpuOp::DestroyStandalone {
                            asset_id,
                            slot: bound_slot,
                        });
                        self.dirty = true;
                    }
                    return;
                }
                let was_ready = matches!(
                    shared.storage,
                    Bc7EntryStorage::Standalone { slot: Some(_) }
                );
                shared.storage = Bc7EntryStorage::Standalone {
                    slot: Some(bound_slot),
                };
                for &holder in &shared.holders {
                    if let Some(entry) = self.entries.get_mut(&holder) {
                        entry.storage = Bc7EntryStorage::Standalone {
                            slot: Some(bound_slot),
                        };
                        if !was_ready {
                            self.newly_ready.push(holder);
                        }
                    }
                }
            }
            Err(_) => {
                let is_matching_owner = self.content_cache.get(&content_key).is_some_and(|s| {
                    s.owner_id == asset_id
                        && matches!(s.storage, Bc7EntryStorage::Standalone { .. })
                });
                if !is_matching_owner {
                    return;
                }
                if let Some(shared) = self.content_cache.remove(&content_key) {
                    self.vram_bytes = self.vram_bytes.saturating_sub(shared.vram_bytes);
                    self.standalone_vram_bytes =
                        self.standalone_vram_bytes.saturating_sub(shared.vram_bytes);
                    for holder in shared.holders {
                        if let Some(entry) = self.entries.get_mut(&holder) {
                            entry.vram_bytes = 0;
                            entry.storage = Bc7EntryStorage::Failed;
                            entry.content_key = None;
                        }
                    }
                }
            }
        }
        self.dirty = true;
    }

    /// 在 `recover_gpu` 或销毁 Vulkan 上下文时清空所有 BC7 图集页、独立槽与队列。
    ///
    /// 所有既有 BC7 条目回退为未就绪占位状态，以便后续帧重新提交时无缝恢复。
    pub(crate) fn invalidate_all_pages(&mut self) {
        self.upload_queue.clear();
        self.pending_ops.clear();
        self.allocator.clear();
        self.page_slots.clear();
        self.empty_page_since.clear();
        self.content_cache.clear();
        self.pending_standalone_uploads.clear();
        self.uploaded_this_frame.clear();
        self.newly_ready.clear();
        self.view_touched.borrow_mut().clear();
        self.explicit_touched.borrow_mut().clear();
        self.vram_bytes = 0;
        self.standalone_vram_bytes = 0;
        self.uploads_this_frame = 0;
        for entry in self.entries.values_mut() {
            entry.storage = Bc7EntryStorage::Evicted;
            entry.vram_bytes = 0;
            entry.content_key = None;
        }
        self.dirty = true;
    }

    /// 解析单个 BC7 资产以供渲染器采样；命中就绪条目时自动记入本帧可见保护集。
    #[must_use]
    pub(crate) fn resolve(&self, id: AssetId) -> Option<ResolvedImage> {
        let entry = self.entries.get(&id)?;
        match entry.storage {
            Bc7EntryStorage::Atlas(alloc) => {
                let Bc7PageSlotState::Ready(layer) = self.page_slots.get(&alloc.page).copied()?
                else {
                    return None;
                };
                self.view_touched.borrow_mut().insert(id);
                let [u0, v0, u1, v1] = alloc.uv_bounds();
                let u_scale = (entry.stored_content_width as f32) / (alloc.width.max(1) as f32);
                let v_scale = (entry.stored_content_height as f32) / (alloc.height.max(1) as f32);
                Some(ResolvedImage {
                    layer,
                    uv: Rect::new(u0, v0, (u1 - u0) * u_scale, (v1 - v0) * v_scale),
                    size: Vec2::new(entry.logical_width as f32, entry.logical_height as f32),
                    rotate_ccw90: entry.pre_rotated_cw90,
                })
            }
            Bc7EntryStorage::Standalone { slot: Some(layer) } => {
                self.view_touched.borrow_mut().insert(id);
                let u_scale = (entry.stored_content_width as f32) / (entry.width.max(1) as f32);
                let v_scale = (entry.stored_content_height as f32) / (entry.height.max(1) as f32);
                Some(ResolvedImage {
                    layer,
                    uv: Rect::new(0.0, 0.0, u_scale, v_scale),
                    size: Vec2::new(entry.logical_width as f32, entry.logical_height as f32),
                    rotate_ccw90: entry.pre_rotated_cw90,
                })
            }
            Bc7EntryStorage::Queued
            | Bc7EntryStorage::Standalone { slot: None }
            | Bc7EntryStorage::Evicted
            | Bc7EntryStorage::Failed => None,
        }
    }

    /// 查询单个 BC7 资产的生命周期状态（供 `AssetHub::residency` 统一查询）。
    #[must_use]
    pub(crate) fn residency(&self, id: AssetId) -> Option<AssetResidency> {
        let entry = self.entries.get(&id)?;
        match entry.storage {
            Bc7EntryStorage::Queued | Bc7EntryStorage::Evicted => Some(AssetResidency::Loading),
            Bc7EntryStorage::Atlas(alloc) => match self.page_slots.get(&alloc.page).copied() {
                Some(Bc7PageSlotState::Ready(layer)) => {
                    let [u0, v0, u1, v1] = alloc.uv_bounds();
                    Some(AssetResidency::Ready {
                        layer,
                        uv: Rect::new(u0, v0, u1 - u0, v1 - v0),
                        size: Vec2::new(alloc.width as f32, alloc.height as f32),
                    })
                }
                Some(Bc7PageSlotState::Pending) | None => Some(AssetResidency::Loading),
                Some(Bc7PageSlotState::Failed) => Some(AssetResidency::Failed),
            },
            Bc7EntryStorage::Standalone { slot: Some(layer) } => Some(AssetResidency::Ready {
                layer,
                uv: Rect::new(0.0, 0.0, 1.0, 1.0),
                size: Vec2::new(entry.width as f32, entry.height as f32),
            }),
            Bc7EntryStorage::Standalone { slot: None } => Some(AssetResidency::Loading),
            Bc7EntryStorage::Failed => Some(AssetResidency::Failed),
        }
    }

    /// 当前活跃的 BC7 动态图集页数量。
    #[must_use]
    pub(crate) fn active_pages(&self) -> usize {
        self.allocator.active_page_count()
    }

    /// 当前已驻留 BC7 资产占用的逻辑内容显存字节数（精确 1 B/px）。
    #[must_use]
    pub(crate) const fn vram_bytes(&self) -> u64 {
        self.vram_bytes
    }

    /// 当前 BC7 压缩资产池按物理页总字节（`active_page_count() * 4 MiB` + 独立大纹理）计入的真实显存字节数。
    #[must_use]
    pub(crate) fn physical_vram_bytes(&self) -> u64 {
        (self.allocator.active_page_count() as u64)
            .saturating_mul(BC7_ATLAS_PAGE_VRAM_BYTES)
            .saturating_add(self.standalone_vram_bytes)
    }

    /// 当前物理驻留的唯一 BC7 内容数量（去重共享句柄仅计 1 次）。
    #[must_use]
    pub(crate) fn unique_resident_count(&self) -> usize {
        self.content_cache.len()
    }

    /// 本帧从节拍队列出队上传的 BC7 纹理数量。
    #[must_use]
    pub(crate) const fn uploads_this_frame(&self) -> usize {
        self.uploads_this_frame
    }

    /// 当前仍在上传队列中等待后续帧排空的 BC7 纹理数量。
    #[must_use]
    pub(crate) fn pending_uploads(&self) -> usize {
        self.upload_queue.len()
    }

    /// 累计因显存预算超限触发的离屏 LRU 驱逐次数。
    #[must_use]
    pub(crate) const fn eviction_count(&self) -> u64 {
        self.eviction_count
    }

    /// 当前是否处于非原生 BC7 透明降级模式。
    #[must_use]
    pub(crate) const fn fallback_active(&self) -> bool {
        !self.capabilities.supports_bc7
            || matches!(
                self.capabilities.active_backend,
                CompressedTextureBackend::Rgba8Fallback
            )
    }

    /// 查询指定 BC7 压缩纹理资产的真实 GPU 可采样就绪态。
    #[must_use]
    pub(crate) fn asset_state(&self, id: AssetId) -> CompressedAssetState {
        let Some(entry) = self.entries.get(&id) else {
            return CompressedAssetState::Missing;
        };
        match entry.storage {
            Bc7EntryStorage::Queued => CompressedAssetState::Queued,
            Bc7EntryStorage::Atlas(alloc) => match self.page_slots.get(&alloc.page).copied() {
                Some(Bc7PageSlotState::Ready(_)) => CompressedAssetState::Ready,
                Some(Bc7PageSlotState::Pending) | None => CompressedAssetState::PendingGpu,
                Some(Bc7PageSlotState::Failed) => CompressedAssetState::Failed,
            },
            Bc7EntryStorage::Standalone { slot: Some(_) } => CompressedAssetState::Ready,
            Bc7EntryStorage::Standalone { slot: None } => CompressedAssetState::PendingGpu,
            Bc7EntryStorage::Evicted => CompressedAssetState::Evicted,
            Bc7EntryStorage::Failed => CompressedAssetState::Failed,
        }
    }

    /// 判断指定 BC7 压缩纹理资产是否已达到 GPU 可采样就绪态。
    #[must_use]
    pub(crate) fn is_ready(&self, id: AssetId) -> bool {
        self.asset_state(id) == CompressedAssetState::Ready
    }

    /// 取出并清空最近新进入 [`CompressedAssetState::Ready`] 状态的 BC7 资产列表。
    pub(crate) fn take_newly_ready(&mut self) -> Vec<AssetId> {
        core::mem::take(&mut self.newly_ready)
    }

    /// 返回指定 Bindless 槽位对应的独立 BC7 资产 ID（若存在）。
    #[must_use]
    pub(crate) fn standalone_asset_by_slot(&self, slot: u32) -> Option<AssetId> {
        self.entries
            .iter()
            .find_map(|(&id, entry)| match entry.storage {
                Bc7EntryStorage::Standalone { slot: Some(s) } if s == slot => Some(id),
                _ => None,
            })
    }

    /// 导出指定 Bindless 槽位所属 BC7 图集页的只读装箱子项列表。
    #[must_use]
    pub(crate) fn page_items_by_slot(&self, slot: u32) -> Vec<Bc7PoolPackingItem> {
        let Some((&page_id, _)) = self
            .page_slots
            .iter()
            .find(|(_, state)| matches!(state, Bc7PageSlotState::Ready(s) if *s == slot))
        else {
            return Vec::new();
        };
        let mut items: Vec<_> = self
            .entries
            .iter()
            .filter_map(|(&id, entry)| match entry.storage {
                Bc7EntryStorage::Atlas(alloc) if alloc.page == page_id => {
                    Some(Bc7PoolPackingItem {
                        asset_id: id,
                        x: alloc.x,
                        y: alloc.y,
                        width: alloc.width,
                        height: alloc.height,
                        uv_bounds: alloc.uv_bounds(),
                        vram_bytes: entry.vram_bytes,
                    })
                }
                _ => None,
            })
            .collect();
        items.sort_by_key(|item| (item.y, item.x, item.asset_id.raw()));
        items
    }

    /// 判断指定 `AssetId` 当前是否驻留在独立 Bindless 外部槽（而非多页图集）。
    #[must_use]
    pub(crate) fn is_standalone(&self, id: AssetId) -> bool {
        matches!(
            self.entries.get(&id).map(|e| e.storage),
            Some(Bc7EntryStorage::Standalone { .. })
        )
    }

    /// 为无头 / 降级模式的图集页分配确定性模拟 Bindless 槽位（`48..176`）。
    fn allocate_fallback_page_slot(&self, page_id: AtlasPageId) -> u32 {
        EXTERNAL_TEXTURE_BASE + (page_id.0 % FALLBACK_PAGE_SLOT_COUNT)
    }

    /// 为无头 / 降级模式的独立大纹理分配确定性模拟 Bindless 槽位（`176..304`），避免与页槽位冲突。
    fn allocate_fallback_standalone_slot(&mut self) -> u32 {
        let base = EXTERNAL_TEXTURE_BASE + FALLBACK_PAGE_SLOT_COUNT;
        let span = EXTERNAL_TEXTURE_SLOTS - FALLBACK_PAGE_SLOT_COUNT;
        let slot = base + (self.next_fallback_standalone_offset % span);
        self.next_fallback_standalone_offset = self.next_fallback_standalone_offset.wrapping_add(1);
        slot
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_gpu::BC7_MODE6_TRANSPARENT_BLACK;

    fn make_bc7_payload(width: u32, height: u32) -> CompressedTexturePayload {
        let blocks = ((width / 4) as usize) * ((height / 4) as usize);
        let mut bytes = Vec::with_capacity(blocks * 16);
        for _ in 0..blocks {
            bytes.extend_from_slice(&BC7_MODE6_TRANSPARENT_BLACK);
        }
        CompressedTexturePayload::bc7_unorm(width, height, bytes).expect("valid BC7 payload")
    }

    #[test]
    fn empty_page_waits_for_60_frame_cooldown_before_destruction() {
        let mut pool = Bc7AssetPool::new();
        assert_eq!(
            pool.cold_page_retain_frames(),
            DEFAULT_BC7_COLD_PAGE_RETAIN_FRAMES
        );
        pool.set_upload_pacing(UploadPacingBudget::unlimited());

        let id = AssetId(1);
        pool.submit_for(id, make_bc7_payload(256, 256))
            .expect("submit bc7");
        let _ = pool.poll_frame();
        let _ = pool.take_ops();
        assert_eq!(pool.active_pages(), 1);

        // 预算降为 0，在帧末驱逐该离屏项使其所在页变空。
        pool.set_vram_budget_bytes(0);
        // 清空本帧刚上传保护集以允许在下一帧驱逐。
        let _ = pool.poll_frame();
        assert!(pool.finish_frame_lru());

        // 0 帧不立即销毁空页。
        assert_eq!(pool.active_pages(), 1);
        assert!(pool.take_ops().is_empty());

        // 推进 59 帧仍处于冷却期内。
        for _ in 0..59 {
            let _ = pool.poll_frame();
            assert_eq!(pool.active_pages(), 1);
            assert!(pool.take_ops().is_empty());
        }

        // 第 60 帧满冷却后统一销毁并发射 DestroyAtlasPage。
        let _ = pool.poll_frame();
        assert_eq!(pool.active_pages(), 0);
        assert_eq!(
            pool.take_ops(),
            vec![Bc7GpuOp::DestroyAtlasPage {
                page_id: AtlasPageId(0)
            }]
        );
    }

    #[test]
    fn reallocating_into_cooling_empty_page_cancels_destruction() {
        let mut pool = Bc7AssetPool::new();
        pool.set_upload_pacing(UploadPacingBudget::unlimited());

        let id1 = AssetId(10);
        pool.submit_for(id1, make_bc7_payload(256, 256))
            .expect("submit 1");
        let _ = pool.poll_frame();
        let _ = pool.take_ops();

        pool.set_vram_budget_bytes(0);
        let _ = pool.poll_frame();
        assert!(pool.finish_frame_lru());
        assert_eq!(pool.active_pages(), 1);

        // 推进 30 帧后放宽预算并重新分配，复用冷却中的空页并取消冷却标记。
        for _ in 0..30 {
            let _ = pool.poll_frame();
        }
        pool.set_vram_budget_bytes(DEFAULT_BC7_VRAM_BUDGET_BYTES);
        let id2 = AssetId(11);
        pool.submit_for(id2, make_bc7_payload(256, 256))
            .expect("submit 2");
        let _ = pool.poll_frame();
        let ops = pool.take_ops();
        assert!(
            !ops.iter()
                .any(|op| matches!(op, Bc7GpuOp::DestroyAtlasPage { .. })),
            "reused page must not be destroyed"
        );

        // 再推进 60 帧，由于页面已重新分配，不应再触发销毁。
        for _ in 0..60 {
            let _ = pool.poll_frame();
        }
        assert_eq!(pool.active_pages(), 1);
        assert!(
            !pool
                .take_ops()
                .iter()
                .any(|op| matches!(op, Bc7GpuOp::DestroyAtlasPage { .. }))
        );
    }

    #[test]
    fn invalidate_all_pages_clears_empty_page_cooldown_map() {
        let mut pool = Bc7AssetPool::new();
        pool.set_upload_pacing(UploadPacingBudget::unlimited());

        let id = AssetId(20);
        pool.submit_for(id, make_bc7_payload(256, 256))
            .expect("submit");
        let _ = pool.poll_frame();
        pool.set_vram_budget_bytes(0);
        let _ = pool.poll_frame();
        assert!(pool.finish_frame_lru());
        assert!(!pool.empty_page_since.is_empty());

        pool.invalidate_all_pages();
        assert!(pool.empty_page_since.is_empty());
        assert_eq!(pool.active_pages(), 0);
    }

    fn make_bc7_payload_filled(width: u32, height: u32, seed: u8) -> CompressedTexturePayload {
        let blocks = ((width / 4) as usize) * ((height / 4) as usize);
        let mut bytes = Vec::with_capacity(blocks * 16);
        let mut block = BC7_MODE6_TRANSPARENT_BLACK;
        block[15] = seed;
        for _ in 0..blocks {
            bytes.extend_from_slice(&block);
        }
        CompressedTexturePayload::bc7_unorm(width, height, bytes).expect("valid BC7 payload")
    }

    #[test]
    fn bc7_content_dedup_shares_single_upload_and_reclaims_after_release() {
        let mut pool = Bc7AssetPool::new();
        pool.set_upload_pacing(UploadPacingBudget::unlimited());
        pool.set_cold_page_retain_frames(0);
        pool.set_zero_ref_retain_frames(0);

        let payload = make_bc7_payload_filled(256, 256, 0x42);
        // 1. 同帧提交 3 份相同 BC7 内容，仅发生 1 次物理分配与 1 次 GPU 上传。
        pool.submit_for(AssetId(1), payload.clone()).expect("s1");
        pool.submit_for(AssetId(2), payload.clone()).expect("s2");
        let _ = pool.poll_frame();
        assert_eq!(pool.uploads_this_frame(), 1);
        assert_eq!(pool.unique_resident_count(), 1);
        let ops = pool.take_ops();
        let upload_ops = ops
            .iter()
            .filter(|op| matches!(op, Bc7GpuOp::UploadAtlasRegion { .. }))
            .count();
        assert_eq!(upload_ops, 1);

        // 2. 已驻留后再次提交相同内容，走快路径零上传且共享相同图集区域。
        pool.submit_for(AssetId(3), payload).expect("s3");
        assert!(pool.take_ops().is_empty());
        assert_eq!(pool.resolve(AssetId(1)), pool.resolve(AssetId(2)));
        assert_eq!(pool.resolve(AssetId(1)), pool.resolve(AssetId(3)));
        assert_eq!(pool.unique_resident_count(), 1);

        // 3. 全部释放后物理驻留与活跃页归零。
        assert!(pool.release_asset(AssetId(1)));
        assert_eq!(pool.unique_resident_count(), 1);
        assert!(pool.release_asset(AssetId(2)));
        assert_eq!(pool.unique_resident_count(), 1);
        assert!(pool.release_asset(AssetId(3)));
        assert_eq!(pool.unique_resident_count(), 0);
        assert_eq!(pool.active_pages(), 0);
        assert_eq!(pool.physical_vram_bytes(), 0);
    }

    #[test]
    fn bc7_fragmented_pages_trigger_lru_eviction_by_physical_page_bytes() {
        let mut pool = Bc7AssetPool::new();
        pool.set_upload_pacing(UploadPacingBudget::unlimited());
        pool.set_cold_page_retain_frames(0);
        pool.set_zero_ref_retain_frames(0);

        // 先填满 Page 0（16 张 512×512），再开辟 Page 1（1 张 512×512），
        // 随后释放 Page 0 的 15 张，制造“2 个物理页各仅驻留 1 张 512×512”的低占用碎片场景。
        for i in 0..16u32 {
            pool.submit_for(AssetId(100 + i), make_bc7_payload_filled(512, 512, i as u8))
                .expect("submit page0");
        }
        let _ = pool.poll_frame();
        pool.submit_for(AssetId(200), make_bc7_payload_filled(512, 512, 0xEE))
            .expect("submit page1");
        let _ = pool.poll_frame();
        assert_eq!(pool.active_pages(), 2);

        for i in 1..16u32 {
            assert!(pool.release_asset(AssetId(100 + i)));
        }
        // 此时逻辑内容仅 2 * 256 KiB = 512 KiB，但实际占用了 2 张物理页 = 8 MiB！
        assert_eq!(pool.active_pages(), 2);
        assert_eq!(pool.vram_bytes(), 2 * 512 * 512);
        assert_eq!(pool.physical_vram_bytes(), 2 * BC7_ATLAS_PAGE_VRAM_BYTES);

        // 将预算设为 6 MiB（远大于逻辑 512 KiB，但小于物理 8 MiB），并保护 Page 1 上的 AssetId(200)。
        pool.set_vram_budget_bytes(6 * 1024 * 1024);
        let _ = pool.poll_frame();
        pool.touch_explicit(AssetId(200));
        assert!(
            pool.finish_frame_lru(),
            "fragmented 2-page pool (8 MiB physical) must trigger LRU eviction under 6 MiB budget"
        );
        assert_eq!(pool.active_pages(), 1);
        assert_eq!(pool.physical_vram_bytes(), BC7_ATLAS_PAGE_VRAM_BYTES);
        assert!(pool.resolve(AssetId(200)).is_some());
        assert!(pool.resolve(AssetId(100)).is_none());
    }

    #[test]
    fn standalone_commit_after_releasing_owner_still_readies_shared_holder() {
        let mut pool = Bc7AssetPool::new();
        pool.set_gpu_backed(true);
        pool.set_upload_pacing(UploadPacingBudget::unlimited());
        pool.set_zero_ref_retain_frames(0);

        let payload = make_bc7_payload_filled(1024, 1024, 0x33);
        let owner = AssetId(1);
        let shared = AssetId(2);

        // 1. 原提交句柄出队，发出 UploadStandalone，此时处于 PendingGpu。
        pool.submit_for(owner, payload.clone())
            .expect("submit owner");
        let _ = pool.poll_frame();
        let ops = pool.take_ops();
        assert_eq!(ops.len(), 1);
        assert!(matches!(
            ops[0],
            Bc7GpuOp::UploadStandalone {
                asset_id: AssetId(1),
                width: 1024,
                height: 1024,
                ..
            }
        ));
        assert_eq!(pool.asset_state(owner), CompressedAssetState::PendingGpu);

        // 2. 另一逻辑句柄以相同像素内容命中去重共享，同样处于 PendingGpu。
        pool.submit_for(shared, payload).expect("submit shared");
        assert!(pool.take_ops().is_empty());
        assert_eq!(pool.asset_state(shared), CompressedAssetState::PendingGpu);

        // 3. 在异步回写到达前释放原提交句柄 owner。
        assert!(pool.release_asset(owner));
        assert_eq!(pool.asset_state(owner), CompressedAssetState::Evicted);
        assert!(pool.take_ops().is_empty());

        // 4. 运行器回写 Bindless 槽位：共享句柄必须正常就绪且可采样，不泄漏槽位。
        pool.commit_standalone_slot(owner, Ok(99));
        assert_eq!(pool.asset_state(shared), CompressedAssetState::Ready);
        let resolved = pool.resolve(shared).expect("shared holder must resolve");
        assert_eq!(resolved.layer, 99);
        assert_eq!(pool.take_newly_ready(), vec![shared]);
        assert!(pool.take_ops().is_empty());

        // 5. 最终释放共享句柄后，准确发出 DestroyStandalone 回收槽位 99。
        assert!(pool.release_asset(shared));
        assert_eq!(pool.unique_resident_count(), 0);
        assert_eq!(pool.physical_vram_bytes(), 0);
        assert_eq!(
            pool.take_ops(),
            vec![Bc7GpuOp::DestroyStandalone {
                asset_id: owner,
                slot: 99,
            }]
        );
    }

    #[test]
    fn standalone_commit_after_full_release_emits_destroy_standalone() {
        let mut pool = Bc7AssetPool::new();
        pool.set_gpu_backed(true);
        pool.set_upload_pacing(UploadPacingBudget::unlimited());
        pool.set_zero_ref_retain_frames(0);

        let payload = make_bc7_payload_filled(1024, 1024, 0x77);
        let id = AssetId(10);
        pool.submit_for(id, payload).expect("submit standalone");
        let _ = pool.poll_frame();
        let _ = pool.take_ops();

        // 在异步回写前整组释放归零（zero_ref_retain_frames = 0 立即销毁内容项，当时尚无槽位号）。
        assert!(pool.release_asset(id));
        assert_eq!(pool.unique_resident_count(), 0);
        assert!(pool.take_ops().is_empty());

        // 迟到的回写到达时，必须立即补发 DestroyStandalone 回收已分配 GPU 槽位与显存。
        pool.commit_standalone_slot(id, Ok(105));
        assert_eq!(pool.unique_resident_count(), 0);
        assert_eq!(pool.physical_vram_bytes(), 0);
        assert_eq!(
            pool.take_ops(),
            vec![Bc7GpuOp::DestroyStandalone {
                asset_id: id,
                slot: 105,
            }]
        );
    }

    #[test]
    fn standalone_commit_during_zero_ref_retention_destroys_slot_on_expiry() {
        let mut pool = Bc7AssetPool::new();
        pool.set_gpu_backed(true);
        pool.set_upload_pacing(UploadPacingBudget::unlimited());
        pool.set_zero_ref_retain_frames(2);

        let payload = make_bc7_payload_filled(1024, 1024, 0x99);
        let id = AssetId(20);
        pool.submit_for(id, payload).expect("submit standalone");
        let _ = pool.poll_frame();
        let _ = pool.take_ops();

        // 释放后进入 2 帧延迟 LRU 池，随后异步回写到达并绑定槽位 112。
        assert!(pool.release_asset(id));
        pool.commit_standalone_slot(id, Ok(112));
        assert!(pool.take_ops().is_empty());

        // 满 2 帧后过期销毁，必须回收槽位 112。
        let _ = pool.poll_frame();
        assert!(pool.take_ops().is_empty());
        let _ = pool.poll_frame();
        assert_eq!(
            pool.take_ops(),
            vec![Bc7GpuOp::DestroyStandalone {
                asset_id: id,
                slot: 112,
            }]
        );
    }
}
