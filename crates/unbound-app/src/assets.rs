//! 资产中心：将 `unbound-asset` 接入图集（atlas）与字体系统。
//!
//! 异步管线在渲染线程之外完成解码；本模块是主线程一侧。
//! 每帧 [`AssetHub::poll`] 会排空已完成的任务，将解码后的图像打包进共享
//! RGBA8 图集页，将字体注入文本引擎，并返回重建所需的脏标志。
//! 仍在解码中的图像由 [`unbound_widgets::emit_image_with_assets`] 绘制为占位符，
//! 因此解码绝不会阻塞帧渲染，纹理到达时布局也不会跳动。
//!
//!

use std::sync::Arc;

use rustc_hash::FxHashMap;

use unbound_asset::{
    AssetError, AssetId, AssetKind, AssetPipeline, AtlasPageId, Completed,
    CompressedTexturePayload, PipelineConfig, UploadPacingBudget, VideoFrameError,
    VideoFramePayload, VideoPixelFormat,
};
use unbound_gpu::atlas::{AtlasKind, AtlasUpload, PAGE_SIZE};
use unbound_gpu::device::{CompressedTextureCapabilities, GpuError};
use unbound_gpu::frame::{ExternalTextureFormat, ManagedExternalTextureDesc};
use unbound_gpu::pipeline::EXTERNAL_TEXTURE_BASE;
use unbound_gpu::{
    ExternalImageDesc, ExternalTextureFilter, MAX_SUB_REGION_BLUR_SLOTS, TextureAddressMode,
    TextureBlurParams, TextureBlurSourceKey, TileAtlasPagePreset, VideoUploadTier,
};
use unbound_math::{Rect, Vec2};
use unbound_text::TextEngine;
use unbound_widgets::{ImageAssetResolver, ResolvedImage};

use crate::DirtyFlags;
use crate::bc7_assets::{Bc7AssetPool, Bc7GpuOp, CompressedAssetState};
use crate::tile_assets::{TileAtlasHandle, TileAtlasOp, TileAtlasPool};
use crate::video::{
    VideoSurfaceHandle, VideoSurfaceManager, VideoSurfaceMetrics, VideoSurfaceOp, VideoSurfaceState,
};

/// 外部托管 RGBA8 纹理的逻辑句柄。
///
/// 由 [`AssetHub::upload_external_rgba8`] 分配，在纹理上传完成前即可用于视图声明；
/// 窗口运行器在每帧渲染前自动向 GPU 渲染器执行上传/更新/释放并回写实际 Bindless 槽位。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ExternalTextureHandle(pub u64);

/// 外部托管 RGBA8 纹理的生命周期状态。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ExternalTextureState {
    /// 上传请求已入队，尚未完成 GPU 槽位分配。
    Pending,
    /// 已绑定到有效 GPU 外部 Bindless 纹理槽。
    Ready {
        /// 外部 Bindless 纹理槽位索引（`EXTERNAL_TEXTURE_BASE..`）。
        slot: u32,
        /// 纹理宽度（像素）。
        width: u32,
        /// 纹理高度（像素）。
        height: u32,
    },
    /// 上传、更新或设备恢复导致纹理不可用。
    Failed,
    /// 句柄已主动释放。
    Released,
}

/// 供窗口运行器在渲染前消费的外部纹理 GPU 操作队列项。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExternalTextureOp {
    /// 分配新的外部纹理槽并上传 RGBA8 像素数据。
    Upload {
        /// 逻辑句柄。
        handle: ExternalTextureHandle,
        /// 纹理宽度（像素）。
        width: u32,
        /// 纹理高度（像素）。
        height: u32,
        /// 为 `true` 时按 sRGB 采样，否则按线性 UNORM 采样。
        srgb: bool,
        /// 纹理采样过滤模式（默认线性过滤）。
        filter: ExternalTextureFilter,
        /// 纹理 UV 寻址模式（默认边缘钳制）。
        address_mode: TextureAddressMode,
        /// 紧凑 RGBA8 像素字节（长度等于 `width * height * 4`）。
        rgba: Vec<u8>,
    },
    /// 对已存在的外部纹理执行像素更新。
    Update {
        /// 逻辑句柄。
        handle: ExternalTextureHandle,
        /// 目标宽度（像素）。
        width: u32,
        /// 目标高度（像素）。
        height: u32,
        /// 紧凑 RGBA8 像素字节（长度等于 `width * height * 4`）。
        rgba: Vec<u8>,
    },
    /// 动态切换已存在外部纹理的采样过滤与 UV 寻址模式（零像素重传）。
    SetSampler {
        /// 逻辑句柄。
        handle: ExternalTextureHandle,
        /// 目标采样过滤模式。
        filter: ExternalTextureFilter,
        /// 目标 UV 寻址模式。
        address_mode: TextureAddressMode,
    },
    /// 销毁外部纹理并归还其 GPU Bindless 槽位。
    Release {
        /// 逻辑句柄。
        handle: ExternalTextureHandle,
    },
}

/// 供渲染宿主消费的通用外部纹理与零拷贝句柄 GPU 操作队列项（支持 HDR/R32F、多级 Mipmap、Win32 导入与外部视图注册）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ManagedExternalTextureOp {
    /// 分配外部纹理槽并上传通用格式像素数据（含完整 Mipmap 链）。
    Upload {
        /// 逻辑句柄。
        handle: ExternalTextureHandle,
        /// 纹理格式、尺寸、Mip 层数与采样器描述。
        desc: ManagedExternalTextureDesc,
        /// 紧凑像素数据（含完整 Mipmap 链）。
        data: Vec<u8>,
    },
    /// 对已存在的外部纹理执行同描述原地像素更新。
    Update {
        /// 逻辑句柄。
        handle: ExternalTextureHandle,
        /// 纹理格式、尺寸与 Mip 层数描述。
        desc: ManagedExternalTextureDesc,
        /// 紧凑像素数据（含完整 Mipmap 链）。
        data: Vec<u8>,
    },
    /// 通过 `VK_KHR_external_memory_win32` 零拷贝导入共享 Win32 句柄并绑定至外部槽位。
    ImportWin32 {
        /// 逻辑句柄。
        handle: ExternalTextureHandle,
        /// Win32 外部图像导入描述符。
        desc: ExternalImageDesc,
    },
    /// 将外部已创建的 `VkImageView` 与 `VkSampler`（原始 `u64` 句柄）零拷贝注册至外部槽位。
    RegisterView {
        /// 逻辑句柄。
        handle: ExternalTextureHandle,
        /// 外部 `VkImageView` 原始句柄值（`ash::vk::Handle::as_raw`）。
        raw_image_view: u64,
        /// 外部 `VkSampler` 原始句柄值（`ash::vk::Handle::as_raw`）。
        raw_sampler: u64,
        /// 纹理宽度（像素）。
        width: u32,
        /// 纹理高度（像素）。
        height: u32,
    },
    /// 销毁或解绑外部纹理并归还其 GPU Bindless 槽位。
    Release {
        /// 逻辑句柄。
        handle: ExternalTextureHandle,
    },
}

/// 单帧中请求对外部纹理、视频表面或图集子区域执行零拷贝 GPU 高斯模糊的任务条目。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TextureBlurRequest {
    /// 源纹理 Bindless 槽位（托管外部纹理槽位、视频表面槽位或 BC7 图集页槽位）。
    pub source_slot: u32,
    /// 源纹理归一化裁剪区域 `[u, v, w, h]`（全幅纹理为 `[0.0, 0.0, 1.0, 1.0]`）。
    pub source_uv_rect: [f32; 4],
    /// 源纹理或子区域逻辑像素宽度。
    pub width: u32,
    /// 源纹理或子区域逻辑像素高度。
    pub height: u32,
    /// 可选子区域逻辑像素尺寸（供 GPU 按子区域尺寸规划模糊输出分辨率；全幅纹理为 `None`）。
    pub logical_size: Option<(u32, u32)>,
    /// 源纹理内容代次（像素更新或新视频帧提交时递增，驱动模糊缓存原地刷新）。
    pub source_generation: u64,
    /// 归一化后的模糊参数（保证 `!params.is_passthrough()`）。
    pub params: TextureBlurParams,
}

impl TextureBlurRequest {
    /// 返回该模糊请求对应的归一化源缓存键（含源槽位、归一化 UV 子区域与量化半径）。
    #[must_use]
    pub fn source_key(&self) -> TextureBlurSourceKey {
        TextureBlurSourceKey::sub_rect_with_radius(
            self.source_slot,
            self.source_uv_rect,
            self.params.radius,
        )
    }
}

#[derive(Copy, Clone, Debug)]
struct ExternalTextureRecord {
    state: ExternalTextureState,
    width: u32,
    height: u32,
    format: ExternalTextureFormat,
    mip_levels: u32,
    filter: ExternalTextureFilter,
    address_mode: TextureAddressMode,
    managed_pipeline: bool,
}

impl ExternalTextureRecord {
    /// 按记录的像素格式与完整 Mipmap 层级计算该外部纹理的估算显存字节数。
    #[must_use]
    const fn total_bytes(&self) -> u64 {
        ManagedExternalTextureDesc::new_with_format(self.width, self.height, self.format)
            .with_mip_levels(self.mip_levels)
            .total_bytes()
    }
}

fn validate_rgba8_len(width: u32, height: u32, len: usize) -> bool {
    if width == 0 || height == 0 {
        return false;
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4));
    expected == Some(len)
}

/// 资产在其生命周期中所处的阶段。
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum AssetResidency {
    /// 解码工作线程仍在处理中。
    Loading,
    /// 已解码并打包到 `layer` 的 `uv` 区域，附带其原始尺寸。
    Ready {
        /// 无绑定（bindless）图集数组层索引。
        layer: u32,
        /// 层内归一化至 `0..1` 的区域。
        uv: Rect,
        /// 图像的原始像素尺寸。
        size: Vec2,
    },
    /// 解码或图集分配失败。
    Failed,
}

/// 共享图像图集中的单个已放置矩形。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Allocation {
    layer: u32,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

impl Allocation {
    fn uv(self) -> Rect {
        let page = PAGE_SIZE as f32;
        Rect::new(
            self.x as f32 / page,
            self.y as f32 / page,
            self.width as f32 / page,
            self.height as f32 / page,
        )
    }
}

/// 基于 RGBA8 图集页的货架式打包器（shelf packer）。
///
/// 图像按从左到右、从上到下的顺序排入货架；当前页满时开启下一数组层。
/// 打包器永不释放空间：图像在会话期间常驻，符合无绑定图集的预期。
///
#[derive(Debug, Default)]
struct ShelfAtlas {
    layer: u32,
    shelf_y: u32,
    shelf_height: u32,
    cursor_x: u32,
}

impl ShelfAtlas {
    /// 1 纹素的内边距可防止双线性采样在相邻图像间发生渗色。
    ///
    const PADDING: u32 = 1;

    fn allocate(&mut self, width: u32, height: u32) -> Option<Allocation> {
        if width == 0 || height == 0 || width > PAGE_SIZE || height > PAGE_SIZE {
            return None;
        }
        if self.cursor_x + width > PAGE_SIZE {
            self.shelf_y = self.shelf_y.saturating_add(self.shelf_height);
            self.shelf_height = 0;
            self.cursor_x = 0;
        }
        if self.shelf_y + height > PAGE_SIZE {
            self.layer += 1;
            self.shelf_y = 0;
            self.shelf_height = 0;
            self.cursor_x = 0;
        }
        // `AtlasKind::Rgba8` 在 GPU 上分配了 `EXTERNAL_TEXTURE_BASE`（48）层，
        // 48..64 预留给外部注册的独立 Vulkan 纹理。
        if self.layer >= EXTERNAL_TEXTURE_BASE {
            return None;
        }
        let allocation = Allocation {
            layer: self.layer,
            x: self.cursor_x,
            y: self.shelf_y,
            width,
            height,
        };
        self.cursor_x = self.cursor_x.saturating_add(width + Self::PADDING);
        self.shelf_height = self.shelf_height.max(height + Self::PADDING);
        Some(allocation)
    }

    const fn active_pages(&self) -> u32 {
        if self.layer == 0 && self.shelf_y == 0 && self.shelf_height == 0 && self.cursor_x == 0 {
            0
        } else {
            self.layer.saturating_add(1)
        }
    }
}

/// BC7 动态图集页内的只读 L2 装箱子项描述。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Bc7PagePackingItem<'a> {
    /// 压缩纹理资产编号。
    pub asset_id: AssetId,
    /// 可选调试标签。
    pub label: Option<&'a str>,
    /// 页内左上角 X（像素）。
    pub x: u32,
    /// 页内左上角 Y（像素）。
    pub y: u32,
    /// 占用宽度（像素）。
    pub width: u32,
    /// 占用高度（像素）。
    pub height: u32,
    /// 归一化 UV 边界 `[u0, v0, u1, v1]`。
    pub uv_bounds: [f32; 4],
    /// 显存占用字节数。
    pub vram_bytes: u64,
}

/// 主线程侧的资产前端。
///
/// 持有解码管线与驻留表；帧循环仅需调用 [`AssetHub::poll`]。
///
pub struct AssetHub {
    pipeline: AssetPipeline,
    residency: FxHashMap<AssetId, AssetResidency>,
    atlas: ShelfAtlas,
    uploads: Vec<AtlasUpload>,
    next_id: u32,
    external_textures: FxHashMap<ExternalTextureHandle, ExternalTextureRecord>,
    external_texture_labels: FxHashMap<ExternalTextureHandle, Arc<str>>,
    video_surface_labels: FxHashMap<VideoSurfaceHandle, Arc<str>>,
    asset_labels: FxHashMap<AssetId, Arc<str>>,
    external_ops: Vec<ExternalTextureOp>,
    managed_external_ops: Vec<ManagedExternalTextureOp>,
    next_external_id: u64,
    external_dirty: bool,
    blurred_slots: FxHashMap<TextureBlurSourceKey, u32>,
    blurred_region_lru: Vec<TextureBlurSourceKey>,
    slot_generations: FxHashMap<u32, u64>,
    video_surfaces: VideoSurfaceManager,
    bc7: Bc7AssetPool,
    tile_atlas: TileAtlasPool,
    /// 当前绑定 GPU 物理设备的 8 字节 LUID（用于跨 API 外部显存同设备准入判定）。
    gpu_device_luid: Option<[u8; 8]>,
    staging_trim_requested: bool,
}

impl std::fmt::Debug for AssetHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AssetHub")
            .field("residency_len", &self.residency.len())
            .field("next_id", &self.next_id)
            .finish_non_exhaustive()
    }
}

impl Default for AssetHub {
    fn default() -> Self {
        Self::new()
    }
}

impl AssetHub {
    /// 使用默认解码线程池启动资产中心。
    #[must_use]
    pub fn new() -> Self {
        Self::with_config(PipelineConfig::default())
    }

    /// 使用显式管线配置启动资产中心。
    #[must_use]
    pub fn with_config(config: PipelineConfig) -> Self {
        Self {
            pipeline: AssetPipeline::new(config),
            residency: FxHashMap::default(),
            atlas: ShelfAtlas::default(),
            uploads: Vec::new(),
            next_id: 1,
            external_textures: FxHashMap::default(),
            external_texture_labels: FxHashMap::default(),
            video_surface_labels: FxHashMap::default(),
            asset_labels: FxHashMap::default(),
            external_ops: Vec::new(),
            managed_external_ops: Vec::new(),
            next_external_id: 1,
            external_dirty: false,
            blurred_slots: FxHashMap::default(),
            blurred_region_lru: Vec::new(),
            slot_generations: FxHashMap::default(),
            video_surfaces: VideoSurfaceManager::new(),
            bc7: Bc7AssetPool::new(),
            tile_atlas: TileAtlasPool::default(),
            gpu_device_luid: None,
            staging_trim_requested: false,
        }
    }

    /// 为指定 [`AssetId`] 设置或清除可读调试标签（供 VRAM 盘点视图展示）。
    pub fn set_asset_label(&mut self, id: AssetId, label: impl Into<Arc<str>>) {
        let label: Arc<str> = label.into();
        if label.is_empty() {
            self.asset_labels.remove(&id);
        } else {
            self.asset_labels.insert(id, label);
        }
    }

    /// 查询指定 [`AssetId`] 的可读调试标签。
    #[must_use]
    pub fn asset_label(&self, id: AssetId) -> Option<&str> {
        self.asset_labels.get(&id).map(AsRef::as_ref)
    }

    /// 提交已编码的 PNG 进行后台解码。
    pub fn request_png(&mut self, bytes: Vec<u8>) -> AssetId {
        self.request(AssetKind::Image, bytes)
    }

    /// 提交已编码的 PNG 进行后台解码并附加可读调试标签。
    pub fn request_png_labeled(&mut self, label: impl Into<Arc<str>>, bytes: Vec<u8>) -> AssetId {
        let id = self.request_png(bytes);
        self.set_asset_label(id, label);
        id
    }

    /// 提交字体文件进行后台解析。
    pub fn request_font(&mut self, bytes: Vec<u8>) -> AssetId {
        self.request(AssetKind::Font, bytes)
    }

    /// 提交字体文件进行后台解析并附加可读调试标签。
    pub fn request_font_labeled(&mut self, label: impl Into<Arc<str>>, bytes: Vec<u8>) -> AssetId {
        let id = self.request_font(bytes);
        self.set_asset_label(id, label);
        id
    }

    fn request(&mut self, kind: AssetKind, bytes: Vec<u8>) -> AssetId {
        let id = AssetId(self.next_id);
        self.next_id += 1;
        let state = match self.pipeline.request(id, kind, bytes) {
            Ok(()) => AssetResidency::Loading,
            Err(_) => AssetResidency::Failed,
        };
        self.residency.insert(id, state);
        id
    }

    /// 排空已完成的解码任务，上传图像并注入字体。
    ///
    /// 返回重建所需的脏标志：新纹理对应 `PAINT`，新字体对应 `LAYOUT | TEXT`。
    ///
    pub fn poll(&mut self, text: &mut TextEngine) -> DirtyFlags {
        self.pipeline.begin_frame();
        let completed = match self.pipeline.poll() {
            Ok(completed) => completed,
            Err(_) => {
                // 所有工作线程均已退出；飞行中的任务永远不会完成。
                for state in self.residency.values_mut() {
                    if *state == AssetResidency::Loading {
                        *state = AssetResidency::Failed;
                    }
                }
                return DirtyFlags::PAINT;
            }
        };
        let mut dirty = DirtyFlags::NONE;
        for completed in completed {
            dirty = dirty.merge(self.accept(completed, text));
        }
        if core::mem::take(&mut self.external_dirty) {
            dirty = dirty.merge(DirtyFlags::PAINT);
        }
        if self.video_surfaces.take_dirty() {
            dirty = dirty.merge(DirtyFlags::PAINT);
        }
        dirty = dirty.merge(self.bc7.poll_frame());
        let _ = self.tile_atlas.advance_frame();
        if self.tile_atlas.take_dirty() {
            dirty = dirty.merge(DirtyFlags::PAINT);
        }
        dirty
    }

    fn accept(&mut self, completed: Completed, text: &mut TextEngine) -> DirtyFlags {
        let Some(asset) = completed.asset else {
            self.residency.insert(completed.id, AssetResidency::Failed);
            return DirtyFlags::PAINT;
        };
        match asset.kind {
            AssetKind::Font => {
                if text.load_font_bytes(asset.bytes) == 0 {
                    self.residency.insert(completed.id, AssetResidency::Failed);
                    return DirtyFlags::NONE;
                }
                self.residency.insert(
                    completed.id,
                    AssetResidency::Ready {
                        layer: 0,
                        uv: Rect::ZERO,
                        size: Vec2::ZERO,
                    },
                );
                DirtyFlags::LAYOUT.merge(DirtyFlags::TEXT)
            }
            _ => {
                if asset.width == 0 || asset.height == 0 {
                    self.residency.insert(completed.id, AssetResidency::Failed);
                    return DirtyFlags::PAINT;
                }
                let Some(allocation) = self.atlas.allocate(asset.width, asset.height) else {
                    self.residency.insert(completed.id, AssetResidency::Failed);
                    return DirtyFlags::PAINT;
                };
                let expected = allocation.width as usize * allocation.height as usize * 4;
                if asset.bytes.len() < expected {
                    self.residency.insert(completed.id, AssetResidency::Failed);
                    return DirtyFlags::PAINT;
                }
                self.uploads.push(AtlasUpload {
                    kind: AtlasKind::Rgba8,
                    layer: allocation.layer,
                    x: allocation.x,
                    y: allocation.y,
                    width: allocation.width,
                    height: allocation.height,
                    data: asset.bytes[..expected].to_vec(),
                });
                self.residency.insert(
                    completed.id,
                    AssetResidency::Ready {
                        layer: allocation.layer,
                        uv: allocation.uv(),
                        size: Vec2::new(allocation.width as f32, allocation.height as f32),
                    },
                );
                DirtyFlags::PAINT
            }
        }
    }

    /// 取出自上次调用以来累积的图集上传任务。
    pub fn take_uploads(&mut self) -> Vec<AtlasUpload> {
        core::mem::take(&mut self.uploads)
    }

    /// 单个资产的状态。
    #[must_use]
    pub fn residency(&self, id: AssetId) -> Option<AssetResidency> {
        self.residency
            .get(&id)
            .copied()
            .or_else(|| self.bc7.residency(id))
    }

    /// 仍在解码中的任务数量。
    #[must_use]
    pub const fn inflight(&self) -> usize {
        self.pipeline.inflight()
    }

    /// 解码失败记录及其原因。
    #[must_use]
    pub fn failures(&self) -> &[(AssetId, String)] {
        self.pipeline.failures()
    }

    /// 提交原始 RGBA8 像素上传至独立外部纹理槽，返回逻辑句柄。
    ///
    /// 若宽高为 0 或像素字节长度不等于 `width * height * 4`，则直接将该句柄标记为
    /// [`ExternalTextureState::Failed`] 且不入队 GPU 上传操作。
    /// 为指定外部纹理逻辑句柄设置或清除可读调试标签（不破坏 [`unbound_gpu::ManagedExternalTextureDesc`] 的 `Copy` 约束）。
    pub fn set_external_texture_label(
        &mut self,
        handle: ExternalTextureHandle,
        label: impl Into<Arc<str>>,
    ) {
        let label: Arc<str> = label.into();
        if label.is_empty() {
            self.external_texture_labels.remove(&handle);
        } else {
            self.external_texture_labels.insert(handle, label);
        }
    }

    /// 查询指定外部纹理逻辑句柄的可读调试标签。
    #[must_use]
    pub fn external_texture_label(&self, handle: ExternalTextureHandle) -> Option<&str> {
        self.external_texture_labels.get(&handle).map(AsRef::as_ref)
    }

    /// 提交原始 RGBA8 像素上传至独立外部纹理槽，返回逻辑句柄。
    ///
    /// 若宽高为 0 或像素字节长度不等于 `width * height * 4`，则直接将该句柄标记为
    /// [`ExternalTextureState::Failed`] 且不入队 GPU 上传操作。
    pub fn upload_external_rgba8(
        &mut self,
        width: u32,
        height: u32,
        srgb: bool,
        rgba: Vec<u8>,
    ) -> ExternalTextureHandle {
        self.upload_external_rgba8_with_sampler(
            width,
            height,
            srgb,
            ExternalTextureFilter::Linear,
            TextureAddressMode::ClampToEdge,
            rgba,
        )
    }

    /// 提交原始 RGBA8 像素并附加可读调试标签。
    pub fn upload_external_rgba8_labeled(
        &mut self,
        label: impl Into<Arc<str>>,
        width: u32,
        height: u32,
        srgb: bool,
        rgba: Vec<u8>,
    ) -> ExternalTextureHandle {
        let handle = self.upload_external_rgba8(width, height, srgb, rgba);
        self.set_external_texture_label(handle, label);
        handle
    }

    /// 提交原始 RGBA8 像素、显式采样参数并附加可读调试标签。
    #[expect(
        clippy::too_many_arguments,
        reason = "convenience wrapper forwarding full sampler and extent parameters"
    )]
    pub fn upload_external_rgba8_with_sampler_labeled(
        &mut self,
        label: impl Into<Arc<str>>,
        width: u32,
        height: u32,
        srgb: bool,
        filter: ExternalTextureFilter,
        address_mode: TextureAddressMode,
        rgba: Vec<u8>,
    ) -> ExternalTextureHandle {
        let handle = self.upload_external_rgba8_with_sampler(
            width,
            height,
            srgb,
            filter,
            address_mode,
            rgba,
        );
        self.set_external_texture_label(handle, label);
        handle
    }

    /// 提交原始 RGBA8 像素并显式指定采样过滤模式与 UV 寻址模式（支持 `Nearest` 与 `Repeat`）。
    pub fn upload_external_rgba8_with_sampler(
        &mut self,
        width: u32,
        height: u32,
        srgb: bool,
        filter: ExternalTextureFilter,
        address_mode: TextureAddressMode,
        rgba: Vec<u8>,
    ) -> ExternalTextureHandle {
        let handle = ExternalTextureHandle(self.next_external_id);
        self.next_external_id = self.next_external_id.wrapping_add(1).max(1);
        if !validate_rgba8_len(width, height, rgba.len()) {
            self.external_textures.insert(
                handle,
                ExternalTextureRecord {
                    state: ExternalTextureState::Failed,
                    width,
                    height,
                    format: ExternalTextureFormat::Rgba8Unorm,
                    mip_levels: 1,
                    filter,
                    address_mode,
                    managed_pipeline: false,
                },
            );
            self.external_dirty = true;
            return handle;
        }
        self.external_textures.insert(
            handle,
            ExternalTextureRecord {
                state: ExternalTextureState::Pending,
                width,
                height,
                format: ExternalTextureFormat::Rgba8Unorm,
                mip_levels: 1,
                filter,
                address_mode,
                managed_pipeline: false,
            },
        );
        self.external_ops.push(ExternalTextureOp::Upload {
            handle,
            width,
            height,
            srgb,
            filter,
            address_mode,
            rgba,
        });
        self.external_dirty = true;
        handle
    }

    /// 请求动态切换已注册外部纹理的采样过滤与 UV 寻址模式（零像素重传）。
    pub fn set_external_texture_sampler(
        &mut self,
        handle: ExternalTextureHandle,
        filter: ExternalTextureFilter,
        address_mode: TextureAddressMode,
    ) -> bool {
        let Some(record) = self.external_textures.get_mut(&handle) else {
            return false;
        };
        match record.state {
            ExternalTextureState::Pending | ExternalTextureState::Ready { .. } => {
                record.filter = filter;
                record.address_mode = address_mode;
                self.external_ops.push(ExternalTextureOp::SetSampler {
                    handle,
                    filter,
                    address_mode,
                });
                self.external_dirty = true;
                true
            }
            ExternalTextureState::Failed | ExternalTextureState::Released => false,
        }
    }

    /// 若已注册外部纹理当前采样过滤或 UV 寻址模式与目标不一致，则入队 `SetSampler` 切换操作。
    ///
    /// 返回 `true` 表示本次入队了新的采样器切换操作；若已匹配或句柄不可用则返回 `false`。
    pub fn ensure_external_texture_sampler(
        &mut self,
        handle: ExternalTextureHandle,
        filter: ExternalTextureFilter,
        address_mode: TextureAddressMode,
    ) -> bool {
        let Some(record) = self.external_textures.get(&handle) else {
            return false;
        };
        if record.filter == filter && record.address_mode == address_mode {
            return false;
        }
        self.set_external_texture_sampler(handle, filter, address_mode)
    }

    /// 查询已注册外部纹理当前记录的采样过滤与 UV 寻址模式。
    #[must_use]
    pub fn external_texture_sampler(
        &self,
        handle: ExternalTextureHandle,
    ) -> Option<(ExternalTextureFilter, TextureAddressMode)> {
        let record = self.external_textures.get(&handle)?;
        Some((record.filter, record.address_mode))
    }

    /// 提交通用格式外部纹理像素并原子附带调试语义标签（VRAM 检查器 L1 列表直接展示）。
    pub fn upload_external_texture_labeled(
        &mut self,
        label: impl Into<Arc<str>>,
        desc: ManagedExternalTextureDesc,
        data: Vec<u8>,
    ) -> ExternalTextureHandle {
        let handle = self.upload_external_texture(desc, data);
        self.set_external_texture_label(handle, label);
        handle
    }

    /// 提交通用格式外部纹理像素（支持 `Rgba8Unorm`、`Rgba16Float`、`R32Float` 与多级 Mipmap 链）。
    ///
    /// 若宽高、Mip 层数或字节长度非法，则直接将该句柄标记为 [`ExternalTextureState::Failed`]。
    /// 对于单级 `Rgba8Unorm` 纹理会自动复用既有 [`ExternalTextureOp::Upload`] 通道；
    /// HDR/R32F 或多 Mip 纹理则入队 [`ManagedExternalTextureOp::Upload`]。
    pub fn upload_external_texture(
        &mut self,
        desc: ManagedExternalTextureDesc,
        data: Vec<u8>,
    ) -> ExternalTextureHandle {
        if desc.format == ExternalTextureFormat::Rgba8Unorm && desc.mip_levels == 1 {
            return self.upload_external_rgba8_with_sampler(
                desc.width,
                desc.height,
                desc.srgb,
                desc.filter,
                desc.address_mode,
                data,
            );
        }
        let handle = ExternalTextureHandle(self.next_external_id);
        self.next_external_id = self.next_external_id.wrapping_add(1).max(1);
        if desc.validate_bytes(&data).is_err() {
            self.external_textures.insert(
                handle,
                ExternalTextureRecord {
                    state: ExternalTextureState::Failed,
                    width: desc.width,
                    height: desc.height,
                    format: desc.format,
                    mip_levels: desc.mip_levels,
                    filter: desc.filter,
                    address_mode: desc.address_mode,
                    managed_pipeline: true,
                },
            );
            self.external_dirty = true;
            return handle;
        }
        self.external_textures.insert(
            handle,
            ExternalTextureRecord {
                state: ExternalTextureState::Pending,
                width: desc.width,
                height: desc.height,
                format: desc.format,
                mip_levels: desc.mip_levels,
                filter: desc.filter,
                address_mode: desc.address_mode,
                managed_pipeline: true,
            },
        );
        self.managed_external_ops
            .push(ManagedExternalTextureOp::Upload { handle, desc, data });
        self.external_dirty = true;
        handle
    }

    /// 按逐级 Mipmap 切片组提交通用格式外部纹理上传。
    pub fn upload_external_texture_mips(
        &mut self,
        desc: ManagedExternalTextureDesc,
        mips: &[&[u8]],
    ) -> ExternalTextureHandle {
        let Ok(packed) = desc.pack_mip_slices(mips) else {
            let handle = ExternalTextureHandle(self.next_external_id);
            self.next_external_id = self.next_external_id.wrapping_add(1).max(1);
            self.external_textures.insert(
                handle,
                ExternalTextureRecord {
                    state: ExternalTextureState::Failed,
                    width: desc.width,
                    height: desc.height,
                    format: desc.format,
                    mip_levels: desc.mip_levels,
                    filter: desc.filter,
                    address_mode: desc.address_mode,
                    managed_pipeline: true,
                },
            );
            self.external_dirty = true;
            return handle;
        };
        self.upload_external_texture(desc, packed)
    }

    /// 请求原地更新已注册通用外部纹理的像素（支持 `Rgba8Unorm`/`Rgba16Float`/`R32Float` 与多级 Mipmap）。
    pub fn update_external_texture(
        &mut self,
        handle: ExternalTextureHandle,
        desc: ManagedExternalTextureDesc,
        data: Vec<u8>,
    ) -> bool {
        if desc.validate_bytes(&data).is_err() {
            return false;
        }
        let Some(record) = self.external_textures.get_mut(&handle) else {
            return false;
        };
        if !record.managed_pipeline
            && desc.format == ExternalTextureFormat::Rgba8Unorm
            && desc.mip_levels == 1
        {
            return self.update_external_rgba8(handle, desc.width, desc.height, data);
        }
        match record.state {
            ExternalTextureState::Pending | ExternalTextureState::Ready { .. } => {
                record.width = desc.width;
                record.height = desc.height;
                record.format = desc.format;
                record.mip_levels = desc.mip_levels;
                if let ExternalTextureState::Ready { slot, .. } = record.state {
                    record.state = ExternalTextureState::Ready {
                        slot,
                        width: desc.width,
                        height: desc.height,
                    };
                    let generation = self.slot_generations.entry(slot).or_insert(0);
                    *generation = generation.saturating_add(1).max(1);
                }
                self.managed_external_ops
                    .push(ManagedExternalTextureOp::Update { handle, desc, data });
                self.external_dirty = true;
                true
            }
            ExternalTextureState::Failed | ExternalTextureState::Released => false,
        }
    }

    /// 按逐级 Mipmap 切片组原地更新已注册通用外部纹理。
    pub fn update_external_texture_mips(
        &mut self,
        handle: ExternalTextureHandle,
        desc: ManagedExternalTextureDesc,
        mips: &[&[u8]],
    ) -> bool {
        let Ok(packed) = desc.pack_mip_slices(mips) else {
            return false;
        };
        self.update_external_texture(handle, desc, packed)
    }

    /// 入队 Win32 外部共享显存句柄零拷贝导入操作，返回逻辑句柄。
    pub fn import_external_image_win32(
        &mut self,
        desc: ExternalImageDesc,
    ) -> ExternalTextureHandle {
        let handle = ExternalTextureHandle(self.next_external_id);
        self.next_external_id = self.next_external_id.wrapping_add(1).max(1);
        if desc.validate().is_err() {
            self.external_textures.insert(
                handle,
                ExternalTextureRecord {
                    state: ExternalTextureState::Failed,
                    width: desc.width,
                    height: desc.height,
                    format: ExternalTextureFormat::Rgba8Unorm,
                    mip_levels: desc.mip_levels,
                    filter: ExternalTextureFilter::Linear,
                    address_mode: TextureAddressMode::ClampToEdge,
                    managed_pipeline: true,
                },
            );
            self.external_dirty = true;
            return handle;
        }
        self.external_textures.insert(
            handle,
            ExternalTextureRecord {
                state: ExternalTextureState::Pending,
                width: desc.width,
                height: desc.height,
                format: ExternalTextureFormat::Rgba8Unorm,
                mip_levels: desc.mip_levels,
                filter: ExternalTextureFilter::Linear,
                address_mode: TextureAddressMode::ClampToEdge,
                managed_pipeline: true,
            },
        );
        self.managed_external_ops
            .push(ManagedExternalTextureOp::ImportWin32 { handle, desc });
        self.external_dirty = true;
        handle
    }

    /// 入队外部原始 `VkImageView` 与 `VkSampler`（`u64` 句柄）零拷贝注册操作，返回逻辑句柄。
    pub fn register_external_image_view(
        &mut self,
        raw_image_view: u64,
        raw_sampler: u64,
        width: u32,
        height: u32,
    ) -> ExternalTextureHandle {
        let handle = ExternalTextureHandle(self.next_external_id);
        self.next_external_id = self.next_external_id.wrapping_add(1).max(1);
        if raw_image_view == 0 || raw_sampler == 0 || width == 0 || height == 0 {
            self.external_textures.insert(
                handle,
                ExternalTextureRecord {
                    state: ExternalTextureState::Failed,
                    width,
                    height,
                    format: ExternalTextureFormat::Rgba8Unorm,
                    mip_levels: 1,
                    filter: ExternalTextureFilter::Linear,
                    address_mode: TextureAddressMode::ClampToEdge,
                    managed_pipeline: true,
                },
            );
            self.external_dirty = true;
            return handle;
        }
        self.external_textures.insert(
            handle,
            ExternalTextureRecord {
                state: ExternalTextureState::Pending,
                width,
                height,
                format: ExternalTextureFormat::Rgba8Unorm,
                mip_levels: 1,
                filter: ExternalTextureFilter::Linear,
                address_mode: TextureAddressMode::ClampToEdge,
                managed_pipeline: true,
            },
        );
        self.managed_external_ops
            .push(ManagedExternalTextureOp::RegisterView {
                handle,
                raw_image_view,
                raw_sampler,
                width,
                height,
            });
        self.external_dirty = true;
        handle
    }

    /// 取出并清空本帧待执行的通用外部纹理与零拷贝句柄 GPU 操作队列。
    pub fn take_managed_external_texture_ops(&mut self) -> Vec<ManagedExternalTextureOp> {
        core::mem::take(&mut self.managed_external_ops)
    }

    /// 请求原地更新已注册外部纹理的 RGBA8 像素。
    ///
    /// 对不存在、已释放、已失败的句柄或非法像素缓冲区返回 `false`。
    pub fn update_external_rgba8(
        &mut self,
        handle: ExternalTextureHandle,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    ) -> bool {
        if !validate_rgba8_len(width, height, rgba.len()) {
            return false;
        }
        let Some(record) = self.external_textures.get_mut(&handle) else {
            return false;
        };
        match record.state {
            ExternalTextureState::Pending | ExternalTextureState::Ready { .. } => {
                record.width = width;
                record.height = height;
                if let ExternalTextureState::Ready { slot, .. } = record.state {
                    record.state = ExternalTextureState::Ready {
                        slot,
                        width,
                        height,
                    };
                    let generation = self.slot_generations.entry(slot).or_insert(0);
                    *generation = generation.saturating_add(1).max(1);
                }
                self.external_ops.push(ExternalTextureOp::Update {
                    handle,
                    width,
                    height,
                    rgba,
                });
                self.external_dirty = true;
                true
            }
            ExternalTextureState::Failed | ExternalTextureState::Released => false,
        }
    }

    /// 释放外部纹理逻辑句柄并入队 GPU 槽位回收操作。
    ///
    /// 若同一帧内该句柄的 [`ExternalTextureOp::Upload`] 尚未出队，则自动合并抵消其全部
    /// 未消费操作，不向 GPU 提交冗余的上传与释放指令。
    pub fn release_external_texture(&mut self, handle: ExternalTextureHandle) -> bool {
        let Some(record) = self.external_textures.get_mut(&handle) else {
            return false;
        };
        if record.state == ExternalTextureState::Released {
            return false;
        }
        let is_managed_pipeline = record.managed_pipeline;
        let had_pending_upload = if is_managed_pipeline {
            self.managed_external_ops.iter().any(|op| {
                matches!(
                    op,
                    ManagedExternalTextureOp::Upload { handle: h, .. }
                        | ManagedExternalTextureOp::ImportWin32 { handle: h, .. }
                        | ManagedExternalTextureOp::RegisterView { handle: h, .. }
                        if *h == handle
                )
            })
        } else {
            self.external_ops.iter().any(|op| {
                matches!(
                    op,
                    ExternalTextureOp::Upload { handle: h, .. } if *h == handle
                )
            })
        };
        // 丢弃该句柄尚未出队的上传或更新操作。
        self.external_ops.retain(|op| match op {
            ExternalTextureOp::Upload { handle: h, .. }
            | ExternalTextureOp::Update { handle: h, .. }
            | ExternalTextureOp::SetSampler { handle: h, .. } => *h != handle,
            ExternalTextureOp::Release { .. } => true,
        });
        self.managed_external_ops.retain(|op| match op {
            ManagedExternalTextureOp::Upload { handle: h, .. }
            | ManagedExternalTextureOp::Update { handle: h, .. }
            | ManagedExternalTextureOp::ImportWin32 { handle: h, .. }
            | ManagedExternalTextureOp::RegisterView { handle: h, .. } => *h != handle,
            ManagedExternalTextureOp::Release { .. } => true,
        });
        let prev_slot = match record.state {
            ExternalTextureState::Ready { slot, .. } => Some(slot),
            _ => None,
        };
        let was_failed = record.state == ExternalTextureState::Failed;
        record.state = ExternalTextureState::Released;
        self.external_texture_labels.remove(&handle);
        if let Some(slot) = prev_slot {
            self.remove_blurred_slots_for_source(slot);
            self.slot_generations.remove(&slot);
        }
        if !had_pending_upload && !was_failed {
            if is_managed_pipeline {
                self.managed_external_ops
                    .push(ManagedExternalTextureOp::Release { handle });
            } else {
                self.external_ops
                    .push(ExternalTextureOp::Release { handle });
            }
        }
        self.external_dirty = true;
        true
    }

    /// 查询外部纹理当前绑定的 GPU 槽位与尺寸，返回 `Some((slot, width, height))`。
    #[must_use]
    pub fn external_texture_slot(&self, handle: ExternalTextureHandle) -> Option<(u32, u32, u32)> {
        match self.external_textures.get(&handle)?.state {
            ExternalTextureState::Ready {
                slot,
                width,
                height,
            } => Some((slot, width, height)),
            ExternalTextureState::Pending
            | ExternalTextureState::Failed
            | ExternalTextureState::Released => None,
        }
    }

    /// 查询外部纹理逻辑句柄当前的完整状态。
    #[must_use]
    pub fn external_texture_state(
        &self,
        handle: ExternalTextureHandle,
    ) -> Option<ExternalTextureState> {
        self.external_textures.get(&handle).map(|r| r.state)
    }

    /// 查询外部纹理逻辑句柄对应的像素格式（未找到返回 `None`）。
    #[must_use]
    pub fn external_texture_format(
        &self,
        handle: ExternalTextureHandle,
    ) -> Option<ExternalTextureFormat> {
        self.external_textures.get(&handle).map(|r| r.format)
    }

    /// 判断外部纹理是否为线性浮点格式（`Rgba16Float` 或 `R32Float`）。
    #[must_use]
    pub fn external_texture_is_linear_float(&self, handle: ExternalTextureHandle) -> bool {
        matches!(
            self.external_texture_format(handle),
            Some(ExternalTextureFormat::Rgba16Float | ExternalTextureFormat::R32Float)
        )
    }

    /// 取出并清空本帧待由窗口运行器执行的外部纹理 GPU 操作队列。
    pub fn take_external_texture_ops(&mut self) -> Vec<ExternalTextureOp> {
        core::mem::take(&mut self.external_ops)
    }

    /// 由窗口运行器在执行 GPU 上传/更新后回写槽位分配结果。
    pub fn commit_external_texture_slot(
        &mut self,
        handle: ExternalTextureHandle,
        slot: Result<u32, String>,
    ) {
        let Some(record) = self.external_textures.get_mut(&handle) else {
            return;
        };
        if record.state == ExternalTextureState::Released {
            return;
        }
        match slot {
            Ok(slot) => {
                record.state = ExternalTextureState::Ready {
                    slot,
                    width: record.width,
                    height: record.height,
                };
                let generation = self.slot_generations.entry(slot).or_insert(0);
                *generation = generation.saturating_add(1).max(1);
            }
            Err(_) => {
                record.state = ExternalTextureState::Failed;
            }
        }
        self.external_dirty = true;
    }

    /// 在 GPU 设备丢失恢复或销毁 Vulkan 上下文时清空全部外部纹理槽位绑定。
    ///
    /// 所有原 `Pending` / `Ready` 句柄均转为 [`ExternalTextureState::Failed`]，
    /// 防止渲染阶段继续采样失效的外部槽位索引。
    pub fn invalidate_all_external_textures(&mut self) {
        self.external_ops.clear();
        self.managed_external_ops.clear();
        self.blurred_slots.clear();
        self.blurred_region_lru.clear();
        self.slot_generations.clear();
        for record in self.external_textures.values_mut() {
            match record.state {
                ExternalTextureState::Pending | ExternalTextureState::Ready { .. } => {
                    record.state = ExternalTextureState::Failed;
                }
                ExternalTextureState::Failed | ExternalTextureState::Released => {}
            }
        }
        self.external_dirty = true;
    }

    /// 为指定视频表面逻辑句柄设置或清除可读调试标签。
    pub fn set_video_surface_label(
        &mut self,
        handle: VideoSurfaceHandle,
        label: impl Into<Arc<str>>,
    ) {
        let label: Arc<str> = label.into();
        if label.is_empty() {
            self.video_surface_labels.remove(&handle);
        } else {
            self.video_surface_labels.insert(handle, label);
        }
    }

    /// 查询指定视频表面逻辑句柄的可读调试标签。
    #[must_use]
    pub fn video_surface_label(&self, handle: VideoSurfaceHandle) -> Option<&str> {
        self.video_surface_labels.get(&handle).map(AsRef::as_ref)
    }

    /// 创建一个新的视频表面逻辑句柄，初始状态为 [`VideoSurfaceState::PendingFirstFrame`]。
    pub fn create_video_surface(&mut self) -> VideoSurfaceHandle {
        self.video_surfaces.create_surface()
    }

    /// 创建一个新的视频表面逻辑句柄并附加可读调试标签。
    pub fn create_video_surface_labeled(
        &mut self,
        label: impl Into<Arc<str>>,
    ) -> VideoSurfaceHandle {
        let handle = self.create_video_surface();
        self.set_video_surface_label(handle, label);
        handle
    }

    /// 向指定视频表面提交一帧载荷，采用 Latest-Wins 覆盖策略并累计丢帧数。
    ///
    /// 同尺寸新帧提交至已 `Ready` 的表面时仅标记轻量绘制脏标志，绝不触发 `DirtyFlags::LAYOUT`。
    pub fn submit_video_frame(
        &mut self,
        handle: VideoSurfaceHandle,
        frame: VideoFramePayload,
    ) -> Result<(), VideoFrameError> {
        self.video_surfaces.submit_frame(handle, frame)
    }

    /// 主动释放指定视频表面，并入队对应的 GPU 槽位回收操作。
    pub fn release_video_surface(&mut self, handle: VideoSurfaceHandle) {
        self.video_surfaces.release_surface(handle);
        self.video_surface_labels.remove(&handle);
    }

    /// 查询指定视频表面当前的生命周期状态。
    #[must_use]
    pub fn video_surface_state(&self, handle: VideoSurfaceHandle) -> Option<&VideoSurfaceState> {
        self.video_surfaces.state(handle)
    }

    /// 查询指定视频表面当前可采样的 GPU 槽位与分辨率 `(slot, width, height)`。
    ///
    /// `Resizing` 阶段继续返回旧槽位实现零闪烁保帧；未就绪、已驱逐或已释放时返回 `None`。
    #[must_use]
    pub fn video_surface_slot(&self, handle: VideoSurfaceHandle) -> Option<(u32, u32, u32)> {
        self.video_surfaces.slot(handle)
    }

    /// 标记指定视频表面在当前帧索引 `frame_index` 下位于视口中可见。
    pub fn mark_video_surface_visible(&mut self, handle: VideoSurfaceHandle, frame_index: u64) {
        self.video_surfaces.mark_visible(handle, frame_index);
    }

    /// 设置多路视频表面的 VRAM 显存预算上限（字节）。
    pub fn set_video_vram_budget_bytes(&mut self, budget: u64) {
        self.video_surfaces.set_vram_budget_bytes(budget);
    }

    /// 查询当前多路视频表面的 VRAM 显存预算上限（字节）。
    #[must_use]
    pub const fn video_vram_budget_bytes(&self) -> u64 {
        self.video_surfaces.vram_budget_bytes()
    }

    /// 同步底层 GPU 渲染器协商激活的视频上传档位。
    pub fn set_video_upload_tier(&mut self, tier: VideoUploadTier) {
        self.video_surfaces.set_upload_tier(tier);
    }

    /// 排空本帧待执行的视频表面上传、离屏 LRU 驱逐与释放操作队列。
    pub fn drain_video_surface_ops(&mut self, frame_index: u64) -> Vec<VideoSurfaceOp> {
        self.video_surfaces.drain_ops(frame_index)
    }

    /// 在 GPU 上传完成后原子提交新纹理槽位与显存占用，若替换了旧槽位则返回旧槽位供延迟销毁。
    pub fn commit_video_surface_slot(
        &mut self,
        handle: VideoSurfaceHandle,
        slot: u32,
        width: u32,
        height: u32,
        format: VideoPixelFormat,
        vram_bytes: u64,
    ) -> Option<u32> {
        let old = self
            .video_surfaces
            .commit_slot(handle, slot, width, height, format, vram_bytes);
        if let Some(stale) = old {
            self.remove_blurred_slots_for_source(stale);
            self.slot_generations.remove(&stale);
        }
        let generation = self.slot_generations.entry(slot).or_insert(0);
        *generation = generation.saturating_add(1).max(1);
        old
    }

    /// 由 GPU 渲染运行器在视频帧上传失败后标记表面状态并返回待销毁旧槽位。
    pub fn mark_video_surface_upload_failed(
        &mut self,
        handle: VideoSurfaceHandle,
        width: u32,
        height: u32,
        format: VideoPixelFormat,
    ) -> Option<u32> {
        let stale = self
            .video_surfaces
            .mark_upload_failed(handle, width, height, format);
        if let Some(slot) = stale {
            self.remove_blurred_slots_for_source(slot);
            self.slot_generations.remove(&slot);
        }
        stale
    }

    fn remove_blurred_slots_for_source(&mut self, source_slot: u32) {
        self.blurred_slots
            .retain(|key, _| key.source_slot != source_slot);
        self.blurred_region_lru
            .retain(|key| key.source_slot != source_slot);
    }

    /// 清除指定源纹理槽位下全部（含多半径与子区域）零拷贝模糊输出槽位映射。
    pub fn clear_blurred_texture_slots_for_source(&mut self, source_slot: u32) {
        self.remove_blurred_slots_for_source(source_slot);
    }

    /// 查询源纹理槽位（外部纹理或视频表面）当前绑定的默认零拷贝模糊输出槽位。
    #[must_use]
    pub fn blurred_texture_slot(&self, source_slot: u32) -> Option<u32> {
        self.blurred_texture_region_slot(source_slot, TextureBlurSourceKey::FULL_UV_RECT)
    }

    /// 按指定模糊半径查询全幅源纹理槽位当前绑定的零拷贝模糊输出槽位。
    #[must_use]
    pub fn blurred_texture_slot_with_radius(&self, source_slot: u32, radius: f32) -> Option<u32> {
        self.blurred_texture_slot_for_key(TextureBlurSourceKey::full_with_radius(
            source_slot,
            radius,
        ))
    }

    /// 查询指定源纹理槽位及归一化子区域当前绑定的默认零拷贝模糊输出槽位。
    #[must_use]
    pub fn blurred_texture_region_slot(
        &self,
        source_slot: u32,
        source_uv_rect: [f32; 4],
    ) -> Option<u32> {
        let key = TextureBlurSourceKey::sub_rect(source_slot, source_uv_rect);
        self.blurred_slots.get(&key).copied()
    }

    /// 按指定模糊半径查询源纹理槽位及归一化子区域当前绑定的零拷贝模糊输出槽位。
    #[must_use]
    pub fn blurred_texture_region_slot_with_radius(
        &self,
        source_slot: u32,
        source_uv_rect: [f32; 4],
        radius: f32,
    ) -> Option<u32> {
        self.blurred_texture_slot_for_key(TextureBlurSourceKey::sub_rect_with_radius(
            source_slot,
            source_uv_rect,
            radius,
        ))
    }

    /// 按完整 [`TextureBlurSourceKey`] 查询当前绑定的零拷贝模糊输出槽位。
    #[must_use]
    pub fn blurred_texture_slot_for_key(&self, key: TextureBlurSourceKey) -> Option<u32> {
        self.blurred_slots.get(&key).copied()
    }

    /// 由 GPU 渲染运行器回写或清除源纹理槽位对应的默认模糊输出槽位。
    pub fn commit_blurred_texture_slot(&mut self, source_slot: u32, output_slot: Option<u32>) {
        let _ = self.commit_blurred_texture_region_slot(
            source_slot,
            TextureBlurSourceKey::FULL_UV_RECT,
            output_slot,
        );
    }

    /// 由 GPU 渲染运行器回写或清除指定源纹理子区域对应的默认模糊输出槽位。
    ///
    /// 当子区域缓存超过 [`MAX_SUB_REGION_BLUR_SLOTS`] 时按 LRU 淘汰最久未使用条目，
    /// 并返回被淘汰的输出槽位供调用方释放。
    pub fn commit_blurred_texture_region_slot(
        &mut self,
        source_slot: u32,
        source_uv_rect: [f32; 4],
        output_slot: Option<u32>,
    ) -> Option<u32> {
        self.commit_blurred_texture_slot_for_key(
            TextureBlurSourceKey::sub_rect(source_slot, source_uv_rect),
            output_slot,
        )
    }

    /// 按完整 [`TextureBlurSourceKey`]（含源槽位、UV 子区域与量化半径）回写或清除模糊输出槽位。
    ///
    /// 当子区域缓存超过 [`MAX_SUB_REGION_BLUR_SLOTS`] 时按 LRU 淘汰最久未使用条目，
    /// 并返回被淘汰的输出槽位供调用方释放。
    pub fn commit_blurred_texture_slot_for_key(
        &mut self,
        key: TextureBlurSourceKey,
        output_slot: Option<u32>,
    ) -> Option<u32> {
        match output_slot {
            Some(out) => {
                self.blurred_slots.insert(key, out);
                if !key.is_full() {
                    if let Some(pos) = self.blurred_region_lru.iter().position(|k| *k == key) {
                        self.blurred_region_lru.remove(pos);
                    }
                    self.blurred_region_lru.push(key);
                    if self.blurred_region_lru.len() > MAX_SUB_REGION_BLUR_SLOTS {
                        let evicted_key = self.blurred_region_lru.remove(0);
                        return self.blurred_slots.remove(&evicted_key);
                    }
                }
                None
            }
            None => {
                if !key.is_full() {
                    self.blurred_region_lru.retain(|k| *k != key);
                }
                self.blurred_slots.remove(&key)
            }
        }
    }

    /// 查询指定源纹理槽位的内容代次（用于判断零拷贝模糊缓存是否需要原地刷新）。
    #[must_use]
    pub fn source_slot_generation(&self, source_slot: u32) -> u64 {
        self.slot_generations
            .get(&source_slot)
            .copied()
            .unwrap_or(1)
    }

    /// 手动递增源纹理槽位的内容代次（例如原地像素覆写后通知模糊管线刷新）。
    pub fn bump_slot_generation(&mut self, source_slot: u32) -> u64 {
        let generation = self.slot_generations.entry(source_slot).or_insert(0);
        *generation = generation.saturating_add(1).max(1);
        *generation
    }

    /// 查询当前视频表面子系统的帧级观测指标快照。
    #[must_use]
    pub fn video_surface_metrics(&self) -> VideoSurfaceMetrics {
        self.video_surfaces.metrics()
    }

    /// 在 GPU 设备丢失或重建上下文时清空所有视频表面的活跃槽位绑定。
    pub fn invalidate_all_video_surfaces(&mut self) {
        self.video_surfaces.invalidate_all();
        self.blurred_slots.clear();
        self.blurred_region_lru.clear();
        self.slot_generations.clear();
    }

    /// 同步当前 GPU 的 BC7 压缩纹理硬件能力快照。
    pub fn set_bc7_capabilities(&mut self, caps: CompressedTextureCapabilities) {
        self.bc7.set_capabilities(caps);
    }

    /// 标记 BC7 压缩资产池是否已挂载真实 GPU 渲染器。
    pub fn set_bc7_gpu_backed(&mut self, gpu_backed: bool) {
        self.bc7.set_gpu_backed(gpu_backed);
    }

    /// 查询当前生效的 BC7 压缩纹理能力快照。
    #[must_use]
    pub const fn bc7_capabilities(&self) -> CompressedTextureCapabilities {
        self.bc7.capabilities()
    }

    /// 设置 BC7 压缩资产池的显存预算上限（字节，按真实 1 B/px 记账）。
    pub fn set_vram_budget_bytes(&mut self, budget_bytes: u64) {
        self.bc7.set_vram_budget_bytes(budget_bytes);
    }

    /// 查询当前 BC7 压缩资产池的显存预算上限（字节）。
    #[must_use]
    pub const fn vram_budget_bytes(&self) -> u64 {
        self.bc7.vram_budget_bytes()
    }

    /// 设置单帧 BC7 上传节拍预算（条数与字节数双重封顶）。
    pub fn set_bc7_upload_pacing(&mut self, budget: UploadPacingBudget) {
        self.bc7.set_upload_pacing(budget);
    }

    /// 查询当前单帧 BC7 上传节拍预算。
    #[must_use]
    pub const fn bc7_upload_pacing(&self) -> UploadPacingBudget {
        self.bc7.upload_pacing()
    }

    /// 设置 BC7 多页图集与独立外部槽的尺寸分流阈值（默认 `512` 像素）。
    pub fn set_bc7_atlas_threshold(&mut self, threshold_px: u32) {
        self.bc7.set_atlas_threshold(threshold_px);
    }

    /// 提交 BC7 压缩纹理载荷并分配新的 [`AssetId`]，排入帧级节拍上传队列。
    ///
    /// # Errors
    /// 当待传队列达到容量上限时返回 [`AssetError::QueueFull`]。
    pub fn submit_compressed_bc7(
        &mut self,
        payload: CompressedTexturePayload,
    ) -> Result<AssetId, AssetError> {
        let id = AssetId(self.next_id);
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let label = payload.debug_label().map(str::to_owned);
        let res = self.bc7.submit_for(id, payload)?;
        if let Some(label) = label {
            self.set_asset_label(res, label);
        }
        Ok(res)
    }

    /// 为指定 [`AssetId`] 提交 BC7 压缩纹理载荷（用于同 ID 去重覆写或在驱逐 / `recover_gpu` 失效后无缝恢复）。
    ///
    /// # Errors
    /// 当该 ID 不在队列中且待传队列达到容量上限时返回 [`AssetError::QueueFull`]。
    pub fn submit_compressed_bc7_for(
        &mut self,
        id: AssetId,
        payload: CompressedTexturePayload,
    ) -> Result<AssetId, AssetError> {
        if id.raw() >= self.next_id {
            self.next_id = id.raw().saturating_add(1).max(1);
        }
        let label = payload.debug_label().map(str::to_owned);
        let res = self.bc7.submit_for(id, payload)?;
        if let Some(label) = label {
            self.set_asset_label(res, label);
        }
        Ok(res)
    }

    /// 立即取消待传队列中尚未上传的 BC7 压缩纹理任务。
    pub fn cancel_compressed_upload(&mut self, id: AssetId) -> bool {
        self.bc7.cancel_upload(id)
    }

    /// 显式标记指定资产在本帧活跃，保护其不被帧末 LRU 驱逐。
    pub fn touch(&self, id: AssetId) {
        self.bc7.touch_explicit(id);
    }

    /// 取出并清空本帧待由窗口运行器执行的 BC7 GPU 操作队列。
    pub fn take_bc7_ops(&mut self) -> Vec<Bc7GpuOp> {
        self.bc7.take_ops()
    }

    /// 由窗口运行器回写动态 BC7 图集页的 Bindless 槽位分配结果。
    pub fn commit_bc7_page_slot(&mut self, page_id: AtlasPageId, slot: Result<u32, String>) {
        self.bc7.commit_page_slot(page_id, slot);
    }

    /// 由窗口运行器回写独立 BC7 外部纹理的 Bindless 槽位分配结果。
    pub fn commit_bc7_standalone_slot(&mut self, asset_id: AssetId, slot: Result<u32, String>) {
        self.bc7.commit_standalone_slot(asset_id, slot);
    }

    /// 在设备丢失恢复（`recover_gpu`）或销毁 Vulkan 上下文时失效清空全部 BC7 页与独立槽。
    pub fn invalidate_all_bc7_pages(&mut self) {
        self.bc7.invalidate_all_pages();
        self.blurred_slots.clear();
        self.blurred_region_lru.clear();
    }

    /// 只读访问内置固定格 RGBA8 瓦片图集池。
    #[must_use]
    pub const fn tile_atlas(&self) -> &TileAtlasPool {
        &self.tile_atlas
    }

    /// 可变访问内置固定格 RGBA8 瓦片图集池。
    pub fn tile_atlas_mut(&mut self) -> &mut TileAtlasPool {
        &mut self.tile_atlas
    }

    /// 标记固定格 RGBA8 瓦片图集池是否已挂载真实 GPU 渲染器。
    pub fn set_tile_atlas_gpu_backed(&mut self, gpu_backed: bool) {
        self.tile_atlas.set_gpu_backed(gpu_backed);
    }

    /// 返回当前挂载 GPU 物理设备的 8 字节 LUID（未挂载 GPU 或驱动未上报 LUID 时返回 `None`）。
    ///
    /// 调用方可在外部显存零拷贝导入或 GPU-to-GPU 图集写入前比对 LUID，判定同设备准入。
    #[must_use]
    pub const fn gpu_device_luid(&self) -> Option<[u8; 8]> {
        self.gpu_device_luid
    }

    /// 更新当前挂载 GPU 物理设备的 8 字节 LUID（由窗口运行器或离屏测试器在初始化/销毁时同步）。
    pub fn set_gpu_device_luid(&mut self, luid: Option<[u8; 8]>) {
        self.gpu_device_luid = luid;
    }

    /// 按指定页预设配置内置瓦片图集池规格（例如 [`TileAtlasPagePreset::Thumbnail128`]）。
    pub fn configure_tile_atlas_preset(&mut self, preset: TileAtlasPagePreset) {
        self.tile_atlas.reconfigure_preset(preset);
    }

    /// 配置内置瓦片图集池的单帧 CPU 字节上传预算上限。
    pub fn set_tile_atlas_upload_budget_per_frame(&mut self, budget: usize) {
        self.tile_atlas.set_upload_budget_per_frame(budget);
    }

    /// 配置内置瓦片图集池的单帧 GPU-to-GPU 外部采样写入预算上限。
    pub fn set_tile_atlas_gpu_blit_budget_per_frame(&mut self, budget: usize) {
        self.tile_atlas.set_gpu_blit_budget_per_frame(budget);
    }

    /// 分配瓦片句柄并入队外部显存纹理到图集格的 GPU-to-GPU 统一采样写入任务（零 CPU 回读）。
    ///
    /// # Errors
    /// 当外部图像描述非法或图集分配失败时返回 [`GpuError`]。
    pub fn blit_tile_from_external(
        &mut self,
        source: ExternalImageDesc,
    ) -> Result<TileAtlasHandle, GpuError> {
        self.tile_atlas.blit_tile_from_external(source)
    }

    /// 分配瓦片句柄并入队外部显存纹理到指定内容尺寸图集格的 GPU-to-GPU 采样写入任务。
    ///
    /// # Errors
    /// 当内容尺寸越界、外部图像描述非法或图集分配失败时返回 [`GpuError`]。
    pub fn blit_tile_from_external_with_content_size(
        &mut self,
        content_width: u32,
        content_height: u32,
        source: ExternalImageDesc,
    ) -> Result<TileAtlasHandle, GpuError> {
        self.tile_atlas.blit_tile_from_external_with_content_size(
            content_width,
            content_height,
            source,
        )
    }

    /// 使用外部显存纹理 GPU-to-GPU 原地覆写已有瓦片句柄。
    ///
    /// # Errors
    /// 当句柄无效、外部图像描述非法或图集分配失败时返回 [`GpuError`]。
    pub fn update_tile_from_external(
        &mut self,
        handle: TileAtlasHandle,
        source: ExternalImageDesc,
    ) -> Result<(), GpuError> {
        self.tile_atlas.update_tile_from_external(handle, source)
    }

    /// 入队显式驱逐外部共享显存缓存键的操作，由渲染器在下一帧初释放未被引用的共享堆。
    pub fn evict_external_heaps(&mut self, keys: Vec<u64>) {
        self.tile_atlas.evict_external_heaps(keys);
    }

    /// 取出并清空本帧待由窗口运行器执行的固定格 RGBA8 瓦片图集 GPU 操作队列。
    pub fn take_tile_atlas_ops(&mut self) -> Vec<TileAtlasOp> {
        self.tile_atlas.take_ops()
    }

    /// 由窗口运行器回写固定格 RGBA8 瓦片图集页的 GPU Bindless 槽位绑定结果。
    pub fn commit_tile_atlas_page_slot(&mut self, page_id: u32, slot: Result<u32, String>) {
        self.tile_atlas.commit_page_slot(page_id, slot);
    }

    /// 在设备丢失恢复或销毁 Vulkan 上下文时清空全部固定格 RGBA8 瓦片图集页与槽位绑定。
    pub fn invalidate_all_tile_atlas(&mut self) {
        self.tile_atlas.invalidate_all();
    }

    /// 在 GPU 设备丢失恢复或销毁 Vulkan 上下文时清空共享 RGBA8 内部图集页缓存。
    ///
    /// 重置货架打包器与待上传队列，并将已驻留于图集页的图像资产（`size != Vec2::ZERO`）
    /// 转为 [`AssetResidency::Failed`]，防止渲染阶段继续采样已被销毁的空图集槽位；
    /// 已加载至 CPU 侧 `TextEngine` 的字体资产（`size == Vec2::ZERO`）保持 [`AssetResidency::Ready`]。
    pub fn invalidate_all_rgba_atlas(&mut self) {
        self.uploads.clear();
        self.atlas = ShelfAtlas::default();
        for state in self.residency.values_mut() {
            if matches!(state, AssetResidency::Ready { size, .. } if *size != Vec2::ZERO) {
                *state = AssetResidency::Failed;
            }
        }
    }

    /// 设置 BC7 空图集页冷页保留帧数阈值（默认 60 帧；`0` 表示变空当帧立即回收）。
    pub fn set_bc7_cold_page_retain_frames(&mut self, frames: u64) {
        self.bc7.set_cold_page_retain_frames(frames);
    }

    /// 查询当前 BC7 空图集页冷页保留帧数阈值。
    #[must_use]
    pub const fn bc7_cold_page_retain_frames(&self) -> u64 {
        self.bc7.cold_page_retain_frames()
    }

    /// 请求窗口运行器在下一帧前主动裁剪各 GPU Staging 缓冲区至保底水位。
    pub fn request_trim_staging(&mut self) {
        self.staging_trim_requested = true;
    }

    /// 取出并清除待执行的 GPU Staging 缓冲区主动裁剪请求标记。
    pub fn take_staging_trim_requested(&mut self) -> bool {
        core::mem::take(&mut self.staging_trim_requested)
    }

    /// 当前已使用的共享 RGBA8 内部图集页数量（`0..=EXTERNAL_TEXTURE_BASE`）。
    #[must_use]
    pub const fn rgba_atlas_pages(&self) -> u32 {
        self.atlas.active_pages()
    }

    /// 当前已绑定就绪的外部托管 RGBA8 纹理数量。
    #[must_use]
    pub fn ready_external_texture_count(&self) -> u32 {
        self.external_textures
            .values()
            .filter(|record| matches!(record.state, ExternalTextureState::Ready { .. }))
            .count() as u32
    }

    /// 估算当前资产中心追踪的 GPU 纹理显存总字节数（RGBA8 图集页 + BC7 + 视频表面 + 已就绪外部纹理）。
    #[must_use]
    pub fn estimated_tracked_vram_bytes(&self) -> u64 {
        let rgba_page_bytes = (PAGE_SIZE as u64)
            .saturating_mul(PAGE_SIZE as u64)
            .saturating_mul(4);
        let rgba_atlas_bytes = (self.atlas.active_pages() as u64).saturating_mul(rgba_page_bytes);
        let external_bytes = self
            .external_textures
            .values()
            .fold(0u64, |acc, record| match record.state {
                ExternalTextureState::Ready { .. } => acc.saturating_add(record.total_bytes()),
                ExternalTextureState::Pending
                | ExternalTextureState::Failed
                | ExternalTextureState::Released => acc,
            });
        rgba_atlas_bytes
            .saturating_add(self.bc7.vram_bytes())
            .saturating_add(self.tile_atlas.vram_bytes())
            .saturating_add(self.video_surfaces.metrics().vram_bytes)
            .saturating_add(external_bytes)
    }

    /// 当前活跃的 BC7 动态图集页数量。
    #[must_use]
    pub fn bc7_active_pages(&self) -> usize {
        self.bc7.active_pages()
    }

    /// 当前已驻留 BC7 资产占用的真实显存字节数（1 B/px）。
    #[must_use]
    pub const fn bc7_vram_bytes(&self) -> u64 {
        self.bc7.vram_bytes()
    }

    /// 本帧从节拍队列出队上传的 BC7 纹理数量。
    #[must_use]
    pub const fn bc7_uploads_this_frame(&self) -> usize {
        self.bc7.uploads_this_frame()
    }

    /// 当前待传队列中剩余的 BC7 纹理数量。
    #[must_use]
    pub fn bc7_pending_uploads(&self) -> usize {
        self.bc7.pending_uploads()
    }

    /// 累计因显存预算超限触发的 BC7 离屏 LRU 驱逐次数。
    #[must_use]
    pub const fn bc7_eviction_count(&self) -> u64 {
        self.bc7.eviction_count()
    }

    /// 当前是否处于非原生 BC7 透明降级模式。
    #[must_use]
    pub const fn bc7_fallback_active(&self) -> bool {
        self.bc7.fallback_active()
    }

    /// 查询指定 BC7 压缩纹理资产的真实 GPU 可采样就绪态。
    #[must_use]
    pub fn bc7_asset_state(&self, id: AssetId) -> CompressedAssetState {
        self.bc7.asset_state(id)
    }

    /// 判断指定 BC7 压缩纹理资产是否已达到 GPU 可采样就绪态。
    #[must_use]
    pub fn is_bc7_ready(&self, id: AssetId) -> bool {
        self.bc7.is_ready(id)
    }

    /// 取出并清空最近新进入 [`CompressedAssetState::Ready`] 状态的 BC7 资产列表。
    pub fn take_newly_ready_bc7_assets(&mut self) -> Vec<AssetId> {
        self.bc7.take_newly_ready()
    }

    /// 判断指定 [`AssetId`] 当前是否驻留在独立 Bindless 外部槽（而非多页图集）。
    #[must_use]
    pub fn is_bc7_standalone(&self, id: AssetId) -> bool {
        self.bc7.is_standalone(id)
    }

    /// 在视图构建开始前清空上一帧由 `resolve` 采集的 BC7 可见保护集。
    pub(crate) fn begin_bc7_view_pass(&mut self) {
        self.bc7.begin_view_pass();
    }

    /// 按 Bindless 槽位号反查外部纹理、视频表面或独立 BC7 资产的可读调试标签。
    #[must_use]
    pub fn slot_debug_label(&self, slot: u32) -> Option<&str> {
        for (handle, record) in &self.external_textures {
            if matches!(record.state, ExternalTextureState::Ready { slot: s, .. } if s == slot) {
                if let Some(label) = self.external_texture_label(*handle) {
                    return Some(label);
                }
            }
        }
        for (handle, label) in &self.video_surface_labels {
            if matches!(self.video_surfaces.slot(*handle), Some((s, _, _)) if s == slot) {
                return Some(label.as_ref());
            }
        }
        if let Some(asset_id) = self.bc7.standalone_asset_by_slot(slot) {
            return self.asset_label(asset_id);
        }
        None
    }

    /// 导出共享 RGBA8 内部图集指定物理层的只读装箱子项列表：
    /// `(asset_id, label, uv, size)`。
    #[must_use]
    pub fn rgba_atlas_items_on_layer(
        &self,
        layer: u32,
    ) -> Vec<(AssetId, Option<&str>, Rect, Vec2)> {
        let mut items: Vec<_> = self
            .residency
            .iter()
            .filter_map(|(&id, state)| match *state {
                AssetResidency::Ready {
                    layer: item_layer,
                    uv,
                    size,
                } if item_layer == layer && size != Vec2::ZERO => {
                    Some((id, self.asset_label(id), uv, size))
                }
                _ => None,
            })
            .collect();
        items.sort_by_key(|item| item.0.raw());
        items
    }

    /// 导出指定 Bindless 槽位所属 BC7 动态图集页的只读装箱子项列表。
    #[must_use]
    pub fn bc7_page_items_by_slot(&self, slot: u32) -> Vec<Bc7PagePackingItem<'_>> {
        self.bc7
            .page_items_by_slot(slot)
            .into_iter()
            .map(|item| Bc7PagePackingItem {
                asset_id: item.asset_id,
                label: self.asset_label(item.asset_id),
                x: item.x,
                y: item.y,
                width: item.width,
                height: item.height,
                uv_bounds: item.uv_bounds,
                vram_bytes: item.vram_bytes,
            })
            .collect()
    }

    /// 在帧末执行 BC7 显存预算检查与离屏 LRU 驱逐，返回是否发生了驱逐。
    pub(crate) fn finish_bc7_frame_lru(&mut self) -> bool {
        self.bc7.finish_frame_lru()
    }
}

impl ImageAssetResolver for AssetHub {
    fn resolve(&self, id: AssetId) -> Option<ResolvedImage> {
        if let Some(residency) = self.residency.get(&id) {
            return match residency {
                AssetResidency::Ready { layer, uv, size } => Some(ResolvedImage {
                    layer: *layer,
                    uv: *uv,
                    size: *size,
                    rotate_ccw90: false,
                }),
                AssetResidency::Loading | AssetResidency::Failed => None,
            };
        }
        self.bc7.resolve(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny_png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut bytes, width, height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer
                .write_image_data(&vec![128u8; (width * height * 4) as usize])
                .unwrap();
        }
        bytes
    }

    #[test]
    fn the_shelf_packer_advances_shelves_and_pages_without_overlapping() {
        let mut atlas = ShelfAtlas::default();
        let first = atlas.allocate(2000, 10).expect("first shelf");
        assert_eq!((first.layer, first.x, first.y), (0, 0, 0));
        // 2000 + 1 + 2000 超出页宽：开启新货架。
        let second = atlas.allocate(2000, 10).expect("second shelf");
        assert_eq!((second.layer, second.x, second.y), (0, 0, 11));
        // 2040 像素高的图像无法放入两层货架下方。
        let third = atlas.allocate(4, 2040).expect("next page");
        assert_eq!(third.layer, 1);
        assert_eq!((third.x, third.y), (0, 0));
    }

    #[test]
    fn an_oversized_image_is_refused() {
        let mut atlas = ShelfAtlas::default();
        assert!(atlas.allocate(PAGE_SIZE + 1, 1).is_none());
        assert!(atlas.allocate(1, 0).is_none());
    }

    #[test]
    fn a_png_becomes_ready_with_an_atlas_rect_and_an_upload() {
        let mut hub = AssetHub::new();
        let mut text = TextEngine::new();
        let id = hub.request_png(tiny_png(4, 3));
        assert_eq!(hub.residency(id), Some(AssetResidency::Loading));
        let mut dirty = DirtyFlags::NONE;
        for _ in 0..200 {
            dirty = dirty.merge(hub.poll(&mut text));
            if hub.residency(id) != Some(AssetResidency::Loading) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(dirty.contains(DirtyFlags::PAINT));
        let Some(AssetResidency::Ready { layer, uv, size }) = hub.residency(id) else {
            panic!("the asset never became ready: {:?}", hub.failures());
        };
        assert_eq!(layer, 0);
        assert_eq!(size, Vec2::new(4.0, 3.0));
        assert_eq!(uv, Rect::new(0.0, 0.0, 4.0 / 2048.0, 3.0 / 2048.0));
        let uploads = hub.take_uploads();
        assert_eq!(uploads.len(), 1);
        assert_eq!(uploads[0].data.len(), 4 * 3 * 4);
        let resolved = hub.resolve(id).expect("a ready asset resolves");
        assert_eq!(resolved.layer, layer);
    }

    #[test]
    fn a_malformed_png_fails_without_retrying() {
        let mut hub = AssetHub::new();
        let mut text = TextEngine::new();
        let id = hub.request_png(b"not a png".to_vec());
        for _ in 0..200 {
            hub.poll(&mut text);
            if hub.residency(id) != Some(AssetResidency::Loading) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(hub.residency(id), Some(AssetResidency::Failed));
        assert_eq!(hub.inflight(), 0);
    }

    #[test]
    fn shelf_atlas_never_spills_into_external_texture_slots() {
        let mut atlas = ShelfAtlas::default();
        for expected_layer in 0..EXTERNAL_TEXTURE_BASE {
            let slot = atlas
                .allocate(PAGE_SIZE, PAGE_SIZE)
                .expect("layer fits in RGBA8 pool");
            assert_eq!(slot.layer, expected_layer);
        }
        assert!(
            atlas.allocate(16, 16).is_none(),
            "layer >= EXTERNAL_TEXTURE_BASE must be refused"
        );
    }

    #[test]
    fn external_texture_upload_update_release_lifecycle() {
        let mut hub = AssetHub::new();
        let rgba = vec![255u8; 4 * 4 * 4];
        let handle = hub.upload_external_rgba8(4, 4, true, rgba.clone());
        assert_eq!(
            hub.external_texture_state(handle),
            Some(ExternalTextureState::Pending)
        );
        assert_eq!(hub.external_texture_slot(handle), None);

        let ops = hub.take_external_texture_ops();
        assert_eq!(ops.len(), 1);
        assert!(matches!(
            &ops[0],
            ExternalTextureOp::Upload {
                handle: h,
                width: 4,
                height: 4,
                srgb: true,
                filter: ExternalTextureFilter::Linear,
                address_mode: TextureAddressMode::ClampToEdge,
                rgba: data,
            } if *h == handle && data.len() == 64
        ));

        hub.commit_external_texture_slot(handle, Ok(48));
        assert_eq!(hub.external_texture_slot(handle), Some((48, 4, 4)));

        let updated = vec![128u8; 4 * 4 * 4];
        assert!(hub.update_external_rgba8(handle, 4, 4, updated));
        let ops = hub.take_external_texture_ops();
        assert_eq!(ops.len(), 1);
        assert!(matches!(
            &ops[0],
            ExternalTextureOp::Update {
                handle: h,
                width: 4,
                height: 4,
                ..
            } if *h == handle
        ));

        assert!(hub.release_external_texture(handle));
        assert_eq!(
            hub.external_texture_state(handle),
            Some(ExternalTextureState::Released)
        );
        assert_eq!(hub.external_texture_slot(handle), None);
        assert!(!hub.update_external_rgba8(handle, 4, 4, rgba));

        let ops = hub.take_external_texture_ops();
        assert_eq!(ops, vec![ExternalTextureOp::Release { handle }]);
    }

    #[test]
    fn same_frame_upload_and_release_coalesces_to_noop() {
        let mut hub = AssetHub::new();
        let rgba = vec![42u8; 2 * 2 * 4];
        let handle = hub.upload_external_rgba8(2, 2, false, rgba.clone());
        assert!(hub.update_external_rgba8(handle, 2, 2, rgba.clone()));
        assert!(hub.release_external_texture(handle));
        assert_eq!(
            hub.external_texture_state(handle),
            Some(ExternalTextureState::Released)
        );
        assert!(
            hub.take_external_texture_ops().is_empty(),
            "same-frame upload + release must coalesce without GPU ops"
        );
        assert!(!hub.update_external_rgba8(handle, 2, 2, rgba));
    }

    #[test]
    fn invalidate_all_external_textures_clears_stale_slots() {
        let mut hub = AssetHub::new();
        let h1 = hub.upload_external_rgba8(2, 2, true, vec![1u8; 16]);
        let _ = hub.take_external_texture_ops();
        hub.commit_external_texture_slot(h1, Ok(49));
        let h2 = hub.upload_external_rgba8(2, 2, true, vec![2u8; 16]);
        assert_eq!(hub.external_texture_slot(h1), Some((49, 2, 2)));

        hub.invalidate_all_external_textures();
        assert_eq!(hub.external_texture_slot(h1), None);
        assert_eq!(
            hub.external_texture_state(h1),
            Some(ExternalTextureState::Failed)
        );
        assert_eq!(
            hub.external_texture_state(h2),
            Some(ExternalTextureState::Failed)
        );
        assert!(hub.take_external_texture_ops().is_empty());
    }

    #[test]
    fn external_texture_sampler_filter_and_repeat_mode_propagate_through_ops() {
        let mut hub = AssetHub::new();
        let h = hub.upload_external_rgba8_with_sampler(
            2,
            2,
            true,
            ExternalTextureFilter::Nearest,
            TextureAddressMode::Repeat,
            vec![255u8; 16],
        );
        let ops = hub.take_external_texture_ops();
        assert_eq!(ops.len(), 1);
        assert!(matches!(
            &ops[0],
            ExternalTextureOp::Upload {
                handle,
                filter: ExternalTextureFilter::Nearest,
                address_mode: TextureAddressMode::Repeat,
                ..
            } if *handle == h
        ));

        hub.commit_external_texture_slot(h, Ok(50));
        assert!(hub.set_external_texture_sampler(
            h,
            ExternalTextureFilter::Linear,
            TextureAddressMode::ClampToEdge,
        ));
        let ops2 = hub.take_external_texture_ops();
        assert_eq!(
            ops2,
            vec![ExternalTextureOp::SetSampler {
                handle: h,
                filter: ExternalTextureFilter::Linear,
                address_mode: TextureAddressMode::ClampToEdge,
            }]
        );
    }

    #[test]
    fn tile_atlas_ops_commit_and_invalidate_flow_through_asset_hub() {
        use crate::tile_assets::TileAtlasEntryState;

        let mut hub = AssetHub::new();
        hub.set_tile_atlas_gpu_backed(true);

        let cell_bytes = hub.tile_atlas().layout().cell_byte_len();
        let handle = hub
            .tile_atlas_mut()
            .upload_tile(vec![0x55u8; cell_bytes])
            .expect("upload tile into asset hub pool");
        assert!(matches!(
            hub.tile_atlas().state(handle),
            Some(TileAtlasEntryState::PendingPage {
                page_id: 0,
                cell_index: 0
            })
        ));
        assert!(hub.tile_atlas().resolve(handle).is_none());

        let ops = hub.take_tile_atlas_ops();
        assert_eq!(ops.len(), 2);
        assert!(matches!(
            ops[0],
            TileAtlasOp::CreatePage {
                page_id: 0,
                srgb: false,
                ..
            }
        ));
        assert!(matches!(
            ops[1],
            TileAtlasOp::UploadCell {
                page_id: 0,
                cell_index: 0,
                ..
            }
        ));
        assert!(hub.take_tile_atlas_ops().is_empty());

        hub.commit_tile_atlas_page_slot(0, Ok(72));
        let resolved = hub
            .tile_atlas()
            .resolve(handle)
            .expect("tile resolves after slot commit");
        assert_eq!(resolved.bindless_slot, 72);
        assert_eq!(resolved.page_id, 0);

        // 验证 LUID 同步、Thumbnail128 切换、预算配置与外部 Blit/驱逐操作转发。
        assert_eq!(hub.gpu_device_luid(), None);
        hub.set_gpu_device_luid(Some([1, 2, 3, 4, 5, 6, 7, 8]));
        assert_eq!(hub.gpu_device_luid(), Some([1, 2, 3, 4, 5, 6, 7, 8]));
        hub.configure_tile_atlas_preset(TileAtlasPagePreset::Thumbnail128);
        assert_eq!(hub.tile_atlas().layout().tile_px, 128);
        assert_eq!(hub.tile_atlas().layout().cells_per_page(), 225);
        hub.set_tile_atlas_upload_budget_per_frame(16);
        hub.set_tile_atlas_gpu_blit_budget_per_frame(56);
        assert_eq!(hub.tile_atlas().upload_budget().budget_per_frame(), 16);
        assert_eq!(hub.tile_atlas().gpu_blit_budget().budget_per_frame(), 56);
        let ext_desc = ExternalImageDesc::from_format(
            128,
            128,
            ExternalTextureFormat::Rgba8Unorm,
            unbound_gpu::ExternalMemoryHandleKind::OpaqueWin32,
            0x9999,
            128 * 128 * 4,
        )
        .with_heap_cache_key(77);
        let _ext_handle = hub
            .blit_tile_from_external(ext_desc)
            .expect("blit tile from external through AssetHub");
        hub.evict_external_heaps(vec![77]);
        let ext_ops = hub.take_tile_atlas_ops();
        assert!(
            ext_ops
                .iter()
                .any(|op| matches!(op, TileAtlasOp::BlitCellFromExternal { source, .. } if *source == ext_desc))
        );
        assert!(
            ext_ops.iter().any(
                |op| matches!(op, TileAtlasOp::EvictExternalHeaps { keys } if keys == &vec![77])
            )
        );
        assert_eq!(resolved.cell_index, 0);

        hub.invalidate_all_tile_atlas();
        assert!(hub.tile_atlas().resolve(handle).is_none());
        assert_eq!(
            hub.tile_atlas().state(handle),
            Some(TileAtlasEntryState::Evicted)
        );
        assert!(hub.take_tile_atlas_ops().is_empty());
    }

    #[test]
    fn invalidate_all_rgba_atlas_invalidates_images_resets_packer_and_preserves_fonts() {
        let mut hub = AssetHub::new();
        let mut text = TextEngine::new();

        // 1. 加载一张真实 PNG 图像，使其进入 Ready 且保留待上传队列未消费。
        let image_id = hub.request_png(tiny_png(4, 3));
        for _ in 0..200 {
            let _ = hub.poll(&mut text);
            if hub.residency(image_id) != Some(AssetResidency::Loading) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(matches!(
            hub.residency(image_id),
            Some(AssetResidency::Ready { layer: 0, size, .. }) if size == Vec2::new(4.0, 3.0)
        ));
        assert_eq!(hub.uploads.len(), 1);
        assert_eq!(hub.rgba_atlas_pages(), 1);
        assert!(hub.resolve(image_id).is_some());

        // 2. 插入已加载字体（size == Vec2::ZERO）、加载中与已失败条目。
        let font_id = AssetId(90_001);
        let loading_id = AssetId(90_002);
        let failed_id = AssetId(90_003);
        let font_residency = AssetResidency::Ready {
            layer: 0,
            uv: Rect::ZERO,
            size: Vec2::ZERO,
        };
        hub.residency.insert(font_id, font_residency);
        hub.residency.insert(loading_id, AssetResidency::Loading);
        hub.residency.insert(failed_id, AssetResidency::Failed);

        // 3. 设备丢失失效：RGBA 图像转 Failed、待上传清空、打包器归零；字体与 Loading/Failed 语义不变。
        hub.invalidate_all_rgba_atlas();
        assert_eq!(hub.residency(image_id), Some(AssetResidency::Failed));
        assert!(hub.resolve(image_id).is_none());
        assert!(hub.take_uploads().is_empty());
        assert_eq!(hub.rgba_atlas_pages(), 0);
        assert_eq!(hub.residency(font_id), Some(font_residency));
        assert_eq!(hub.residency(loading_id), Some(AssetResidency::Loading));
        assert_eq!(hub.residency(failed_id), Some(AssetResidency::Failed));

        // 4. 重复调用保持幂等。
        hub.invalidate_all_rgba_atlas();
        assert_eq!(hub.residency(image_id), Some(AssetResidency::Failed));
        assert_eq!(hub.residency(font_id), Some(font_residency));
        assert_eq!(hub.residency(loading_id), Some(AssetResidency::Loading));
        assert_eq!(hub.residency(failed_id), Some(AssetResidency::Failed));
        assert!(hub.take_uploads().is_empty());
        assert_eq!(hub.rgba_atlas_pages(), 0);

        // 5. 打包器重置后重新解码图像应从第 0 页原点重新分配并产出新上传任务。
        let reloaded_id = hub.request_png(tiny_png(4, 3));
        for _ in 0..200 {
            let _ = hub.poll(&mut text);
            if hub.residency(reloaded_id) != Some(AssetResidency::Loading) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(
            hub.residency(reloaded_id),
            Some(AssetResidency::Ready {
                layer: 0,
                uv: Rect::new(0.0, 0.0, 4.0 / PAGE_SIZE as f32, 3.0 / PAGE_SIZE as f32),
                size: Vec2::new(4.0, 3.0),
            })
        );
        assert_eq!(hub.rgba_atlas_pages(), 1);
        assert_eq!(hub.take_uploads().len(), 1);
    }

    #[test]
    fn managed_external_texture_hdr_mip_and_import_ops_round_trip() {
        let mut hub = AssetHub::new();
        let hdr_desc =
            ManagedExternalTextureDesc::new_with_format(2, 2, ExternalTextureFormat::Rgba16Float)
                .with_mip_levels(2);
        let mip0 = vec![0u8; 2 * 2 * 8];
        let mip1 = vec![1u8; 8];
        let hdr_handle = hub.upload_external_texture_mips(hdr_desc, &[&mip0, &mip1]);
        assert_eq!(
            hub.external_texture_state(hdr_handle),
            Some(ExternalTextureState::Pending)
        );
        let ops = hub.take_managed_external_texture_ops();
        assert_eq!(ops.len(), 1);
        assert!(matches!(
            &ops[0],
            ManagedExternalTextureOp::Upload { handle, desc, data }
            if *handle == hdr_handle && *desc == hdr_desc && data.len() == 40
        ));

        hub.commit_external_texture_slot(hdr_handle, Ok(52));
        assert!(hub.update_external_texture_mips(hdr_handle, hdr_desc, &[&mip0, &mip1]));
        let update_ops = hub.take_managed_external_texture_ops();
        assert!(matches!(
            &update_ops[0],
            ManagedExternalTextureOp::Update { handle, .. } if *handle == hdr_handle
        ));
        assert!(hub.release_external_texture(hdr_handle));
        let rel_ops = hub.take_managed_external_texture_ops();
        assert_eq!(
            rel_ops,
            vec![ManagedExternalTextureOp::Release { handle: hdr_handle }]
        );

        let view_handle = hub.register_external_image_view(0x100, 0x200, 64, 64);
        assert_eq!(
            hub.external_texture_state(view_handle),
            Some(ExternalTextureState::Pending)
        );
        let invalid_view = hub.register_external_image_view(0, 0x200, 64, 64);
        assert_eq!(
            hub.external_texture_state(invalid_view),
            Some(ExternalTextureState::Failed)
        );

        let win32_desc = ExternalImageDesc {
            width: 32,
            height: 32,
            mip_levels: 1,
            array_layers: 1,
            vk_format_raw: 97,
            handle_kind: unbound_gpu::ExternalMemoryHandleKind::D3D12Resource,
            raw_handle: 0x1234,
            allocation_size: 32 * 32 * 8,
            memory_offset: 0,
            heap_cache_key: None,
        };
        let win32_handle = hub.import_external_image_win32(win32_desc);
        assert_eq!(
            hub.external_texture_state(win32_handle),
            Some(ExternalTextureState::Pending)
        );
        let reg_ops = hub.take_managed_external_texture_ops();
        assert_eq!(reg_ops.len(), 2);
        assert!(matches!(
            reg_ops[0],
            ManagedExternalTextureOp::RegisterView {
                handle,
                raw_image_view: 0x100,
                raw_sampler: 0x200,
                width: 64,
                height: 64,
            } if handle == view_handle
        ));
        assert!(matches!(
            reg_ops[1],
            ManagedExternalTextureOp::ImportWin32 { handle, .. } if handle == win32_handle
        ));
    }

    #[test]
    fn debug_label_side_tables_and_slot_lookup_work() {
        let mut hub = AssetHub::new();

        let ext =
            hub.upload_external_rgba8_labeled("preview://photo-1", 2, 2, true, vec![255u8; 16]);
        assert_eq!(hub.external_texture_label(ext), Some("preview://photo-1"));
        hub.commit_external_texture_slot(ext, Ok(52));
        assert_eq!(hub.slot_debug_label(52), Some("preview://photo-1"));
        hub.set_external_texture_label(ext, "preview://photo-1-updated");
        assert_eq!(hub.slot_debug_label(52), Some("preview://photo-1-updated"));
        assert!(hub.release_external_texture(ext));
        assert_eq!(hub.external_texture_label(ext), None);
        assert_eq!(hub.slot_debug_label(52), None);

        let video = hub.create_video_surface_labeled("video://player-main");
        assert_eq!(hub.video_surface_label(video), Some("video://player-main"));
        hub.release_video_surface(video);
        assert_eq!(hub.video_surface_label(video), None);

        let payload =
            unbound_asset::CompressedTexturePayload::bc7_unorm(1024, 1024, vec![0u8; 1024 * 1024])
                .expect("valid bc7 payload")
                .with_debug_label("bc7://hero-banner");
        let bc7_id = hub.submit_compressed_bc7(payload).expect("submit bc7");
        assert_eq!(hub.asset_label(bc7_id), Some("bc7://hero-banner"));
    }

    #[test]
    fn estimated_tracked_vram_bytes_accounts_for_external_formats_and_mipmaps() {
        let mut hub = AssetHub::new();
        assert_eq!(hub.estimated_tracked_vram_bytes(), 0);

        // 1. Rgba8Unorm 单层纹理（4x3 * 4 = 48 字节），未 Ready 前不计入。
        let rgba8_handle = hub.upload_external_rgba8(4, 3, false, vec![0u8; 48]);
        assert_eq!(hub.estimated_tracked_vram_bytes(), 0);
        hub.commit_external_texture_slot(rgba8_handle, Ok(48));
        assert_eq!(hub.estimated_tracked_vram_bytes(), 48);

        // 2. Rgba16Float 多级 Mipmap（4x4, 3 mips: 128 + 32 + 8 = 168 字节）。
        let hdr_desc =
            ManagedExternalTextureDesc::new_with_format(4, 4, ExternalTextureFormat::Rgba16Float)
                .with_mip_levels(3);
        let hdr_handle =
            hub.upload_external_texture_mips(hdr_desc, &[&[0u8; 128], &[0u8; 32], &[0u8; 8]]);
        hub.commit_external_texture_slot(hdr_handle, Ok(49));
        assert_eq!(hub.estimated_tracked_vram_bytes(), 48 + 168);

        // 3. R32Float 多级 Mipmap（4x2, 3 mips: 32 + 8 + 4 = 44 字节）。
        let r32f_desc =
            ManagedExternalTextureDesc::new_with_format(4, 2, ExternalTextureFormat::R32Float)
                .with_mip_levels(3);
        let r32f_handle =
            hub.upload_external_texture_mips(r32f_desc, &[&[0u8; 32], &[0u8; 8], &[0u8; 4]]);
        hub.commit_external_texture_slot(r32f_handle, Ok(50));
        assert_eq!(hub.estimated_tracked_vram_bytes(), 48 + 168 + 44);

        // 释放后应准确扣减。
        assert!(hub.release_external_texture(rgba8_handle));
        assert!(hub.release_external_texture(hdr_handle));
        assert!(hub.release_external_texture(r32f_handle));
        assert_eq!(hub.estimated_tracked_vram_bytes(), 0);

        // 4. 8K Rgba16Float 单层应精确为 7680 * 4320 * 8 = 265_420_800 字节。
        let hdr_8k_handle = ExternalTextureHandle(9001);
        hub.external_textures.insert(
            hdr_8k_handle,
            ExternalTextureRecord {
                state: ExternalTextureState::Ready {
                    slot: 51,
                    width: 7680,
                    height: 4320,
                },
                width: 7680,
                height: 4320,
                format: ExternalTextureFormat::Rgba16Float,
                mip_levels: 1,
                filter: ExternalTextureFilter::Linear,
                address_mode: TextureAddressMode::ClampToEdge,
                managed_pipeline: true,
            },
        );
        assert_eq!(hub.estimated_tracked_vram_bytes(), 265_420_800);

        // 升级为 2 级 Mipmap 后应计入全部层级（265_420_800 + 3840 * 2160 * 8 = 331_776_000）。
        if let Some(record) = hub.external_textures.get_mut(&hdr_8k_handle) {
            record.mip_levels = 2;
        }
        assert_eq!(hub.estimated_tracked_vram_bytes(), 331_776_000);
    }
}
