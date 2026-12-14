//! 冻结 `SceneUpload` 离屏按需重放引擎与 LRU 缓存（ADR-0116 / `#1498`）。
//!
//! 职责：
//! 1. 定义重放目标（整帧、任意 `split_z` UI 区间、第 `k` 个图元单步、毛玻璃金字塔中间层级）；
//! 2. 实现外部资源（外部纹理、视频表面、R8/RGBA8 图集）弱代次对账，严禁深拷贝图集；
//! 3. 提供有界 LRU 离屏重放纹理缓存，供预览槽位零拷贝复用与切换视图时瞬时命中。

#![allow(unsafe_op_in_unsafe_fn)]

use std::collections::VecDeque;

use ash::vk;

use crate::capture::{
    CapturedRtTexture, DiagnosticViewMode, FrozenExternalResourceRef, RtAnchorKind, RtSnapshotMeta,
    StaleResourceWarning,
};
use crate::data::GpuPrimitiveInstance;
use crate::device::{Gpu, GpuError, MemoryKind};

/// `FrozenExternalResourceRef::slot` 中用于标记 R8 字形图集代次的哨兵槽位号。
pub const ATLAS_R8_SENTINEL_SLOT: u32 = u32::MAX - 1;
/// `FrozenExternalResourceRef::slot` 中用于标记 RGBA8 图集代次的哨兵槽位号。
pub const ATLAS_RGBA_SENTINEL_SLOT: u32 = u32::MAX;

/// 默认离屏重放缓存上限（张数）。
pub const DEFAULT_REPLAY_CACHE_CAPACITY: usize = 16;

/// 离屏重放目标粒度。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ReplayTarget {
    /// 完整重放整个冻结场景（含所有图元与毛玻璃后景）。
    FullFrame,
    /// 仅重放落在 `[min_z, max_z]` 区间内的 UI 图元段（对应 `split_z` 切分验证）。
    UiSegment {
        /// 含下界 Z（`0` 表示最底层）。
        min_z: u16,
        /// 含上界 Z（`u16::MAX` 表示最顶层）。
        max_z: u16,
    },
    /// 单步重放到第 `k` 个图元（含，即 `0..=k`）。
    PrimitiveStep {
        /// 目标图元在 `FrozenSceneData::primitives` 中的索引（含）。
        up_to_index: u32,
    },
    /// 重放指定毛玻璃背景请求的 Dual-Kawase 金字塔中间层级。
    BackdropPyramidLevel {
        /// 在 `FrozenSceneData::backdrops` 中的索引。
        backdrop_index: u32,
        /// 金字塔层级（`0` 为源截帧，`1..=levels` 为降采样/升采样层级）。
        level: u32,
    },
}

/// 离屏按需重放请求参数。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ReplayRequest {
    /// 目标重放粒度。
    pub target: ReplayTarget,
    /// 本次重放采用的 6 种诊断视图模式之一。
    pub diagnostic_mode: DiagnosticViewMode,
    /// 可选输出分辨率覆盖（`None` 时沿用抓帧时刻 `FrozenSceneData::viewport_extent`）。
    pub extent_override: Option<(u32, u32)>,
}

impl Default for ReplayRequest {
    fn default() -> Self {
        Self {
            target: ReplayTarget::FullFrame,
            diagnostic_mode: DiagnosticViewMode::Normal,
            extent_override: None,
        }
    }
}

/// LRU 离屏重放缓存键（`frame_index` + 目标粒度 + 诊断模式 + 输出尺寸）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ReplayCacheKey {
    /// 来源抓帧帧号。
    pub frame_index: u64,
    /// 重放目标粒度。
    pub target: ReplayTarget,
    /// 诊断视图模式。
    pub diagnostic_mode: DiagnosticViewMode,
    /// 实际输出物理尺寸 `(width, height)`。
    pub extent: (u32, u32),
}

/// 单次离屏重放产出：真实 GPU 纹理 + 弱代次对账告警列表 + 实际绘制图元数。
#[derive(Debug)]
pub struct ReplayOutput {
    /// 离屏渲染结果纹理（由调用方或缓存负责生命周期与销毁）。
    pub texture: CapturedRtTexture,
    /// 外部纹理/视频表面/图集跨帧代次漂移告警（不深拷贝图集，仅显式回报）。
    pub stale_resources: Vec<StaleResourceWarning>,
    /// 本次重放实际提交的图元数量。
    pub drawn_primitives: u32,
    /// 本次重放实际应用的诊断模式。
    pub diagnostic_mode: DiagnosticViewMode,
}

/// 缓存条目（归 [`ReplayCache`] 所有）。
#[derive(Debug)]
pub struct CachedReplayEntry {
    pub key: ReplayCacheKey,
    pub texture: CapturedRtTexture,
    pub stale_resources: Vec<StaleResourceWarning>,
    pub drawn_primitives: u32,
}

/// 有界 LRU 离屏重放缓存。
///
/// 队尾为最近访问条目，超出 `capacity` 时淘汰队首条目并销毁其 Vulkan 图像资源。
#[derive(Debug)]
pub struct ReplayCache {
    capacity: usize,
    entries: VecDeque<CachedReplayEntry>,
}

impl Default for ReplayCache {
    fn default() -> Self {
        Self::new(DEFAULT_REPLAY_CACHE_CAPACITY)
    }
}

impl ReplayCache {
    /// 创建容量为 `capacity` 的 LRU 缓存（最小容量钳制为 1）。
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            entries: VecDeque::new(),
        }
    }

    /// 当前缓存条目数。
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// 缓存是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 只读查询缓存键（不修改 LRU 顺序，便于与 `&Gpu` 共享借用共存）。
    #[must_use]
    pub fn peek(&self, key: &ReplayCacheKey) -> Option<&CachedReplayEntry> {
        self.entries.iter().find(|e| &e.key == key)
    }

    /// 查询缓存键；若命中则将其提升至 LRU 队尾并返回不可变引用。
    pub fn get(&mut self, key: &ReplayCacheKey) -> Option<&CachedReplayEntry> {
        let pos = self.entries.iter().position(|e| &e.key == key)?;
        if pos + 1 != self.entries.len() {
            if let Some(entry) = self.entries.remove(pos) {
                self.entries.push_back(entry);
            }
        }
        self.entries.back()
    }

    /// 插入或替换缓存条目，并返回需要调用方销毁的被淘汰纹理列表（便于纯 CPU 单元测试）。
    pub fn insert_returning_evicted(&mut self, entry: CachedReplayEntry) -> Vec<CapturedRtTexture> {
        let mut evicted = Vec::new();
        if let Some(pos) = self.entries.iter().position(|e| e.key == entry.key) {
            if let Some(old) = self.entries.remove(pos) {
                evicted.push(old.texture);
            }
        }
        while self.entries.len() >= self.capacity {
            if let Some(old) = self.entries.pop_front() {
                evicted.push(old.texture);
            }
        }
        self.entries.push_back(entry);
        evicted
    }

    /// 插入缓存条目并在 GPU 侧安全销毁被淘汰纹理。
    ///
    /// # Safety
    /// 调用方须确保被淘汰的旧纹理不再被任何在飞命令缓冲区引用。
    pub unsafe fn insert(&mut self, gpu: &Gpu, entry: CachedReplayEntry) -> &CachedReplayEntry {
        let evicted = self.insert_returning_evicted(entry);
        for tex in evicted {
            tex.destroy(gpu);
        }
        self.entries
            .back()
            .expect("entry was just pushed into non-empty ReplayCache")
    }

    /// 清空全部缓存条目并销毁 GPU 纹理。
    ///
    /// # Safety
    /// 调用方须确保缓存中的所有纹理不再被任何在飞命令缓冲区引用。
    pub unsafe fn clear(&mut self, gpu: &Gpu) {
        while let Some(entry) = self.entries.pop_front() {
            entry.texture.destroy(gpu);
        }
    }
}

/// 外部资源弱代次对账（纯函数，支持纯 CPU 单元测试）。
///
/// 对比抓帧时刻记录的 `captured` 列表与当前渲染器实时观测的 `current` 列表：
/// - 资源已释放（在 `current` 中不存在）：产出 `current_generation: None` 告警；
/// - `generation` 或 `content_generation` 发生变化：产出最新代次告警；
/// - 完全一致：不产生告警。
#[must_use]
pub fn reconcile_external_resources(
    captured: &[FrozenExternalResourceRef],
    current: &[FrozenExternalResourceRef],
) -> Vec<StaleResourceWarning> {
    let mut warnings = Vec::new();
    for cap in captured {
        let matched = current.iter().find(|cur| cur.slot == cap.slot);
        match matched {
            None => {
                warnings.push(StaleResourceWarning {
                    resource_label: cap.label.clone(),
                    captured_generation: cap.generation.max(cap.content_generation),
                    current_generation: None,
                });
            }
            Some(cur) => {
                if cur.generation != cap.generation {
                    warnings.push(StaleResourceWarning {
                        resource_label: cap.label.clone(),
                        captured_generation: cap.generation,
                        current_generation: Some(cur.generation),
                    });
                } else if cur.content_generation != cap.content_generation {
                    warnings.push(StaleResourceWarning {
                        resource_label: cap.label.clone(),
                        captured_generation: cap.content_generation,
                        current_generation: Some(cur.content_generation),
                    });
                }
            }
        }
    }
    warnings
}

/// 按 [`ReplayTarget`] 从冻结图元切片中筛选本次重放应提交的图元子集。
#[must_use]
pub fn select_segment_primitives(
    primitives: &[GpuPrimitiveInstance],
    target: ReplayTarget,
) -> Vec<GpuPrimitiveInstance> {
    match target {
        ReplayTarget::FullFrame => primitives.to_vec(),
        ReplayTarget::UiSegment { min_z, max_z } => primitives
            .iter()
            .copied()
            .filter(|prim| {
                let z = (prim.z_and_opacity >> 16) as u16;
                z >= min_z && z <= max_z
            })
            .collect(),
        ReplayTarget::PrimitiveStep { up_to_index } => {
            let end = (up_to_index as usize)
                .saturating_add(1)
                .min(primitives.len());
            primitives[..end].to_vec()
        }
        ReplayTarget::BackdropPyramidLevel { .. } => Vec::new(),
    }
}

/// 创建用于离屏重放的独立颜色附件纹理（`COLOR_ATTACHMENT | SAMPLED | TRANSFER_SRC | TRANSFER_DST`）。
///
/// # Errors
/// 透传 Vulkan 图像或显存分配错误。
pub fn create_offscreen_replay_texture(
    gpu: &Gpu,
    width: u32,
    height: u32,
    format: vk::Format,
) -> Result<CapturedRtTexture, GpuError> {
    let w = width.max(1);
    let h = height.max(1);
    let info = vk::ImageCreateInfo::default()
        .image_type(vk::ImageType::TYPE_2D)
        .format(format)
        .extent(vk::Extent3D {
            width: w,
            height: h,
            depth: 1,
        })
        .mip_levels(1)
        .array_layers(1)
        .samples(vk::SampleCountFlags::TYPE_1)
        .tiling(vk::ImageTiling::OPTIMAL)
        .usage(
            vk::ImageUsageFlags::COLOR_ATTACHMENT
                | vk::ImageUsageFlags::SAMPLED
                | vk::ImageUsageFlags::TRANSFER_SRC
                | vk::ImageUsageFlags::TRANSFER_DST,
        )
        .sharing_mode(vk::SharingMode::EXCLUSIVE)
        .initial_layout(vk::ImageLayout::UNDEFINED);

    // SAFETY: `gpu.device` 存活，创建信息字段合法。
    let image = unsafe { gpu.device.create_image(&info, None) }.map_err(GpuError::from)?;
    let req = unsafe { gpu.device.get_image_memory_requirements(image) };
    let Some(mem_type) =
        gpu.memory_type_index_for_bits(req.memory_type_bits, MemoryKind::DeviceLocal)
    else {
        unsafe { gpu.device.destroy_image(image, None) };
        return Err(GpuError::Allocation("no device-local memory".into()));
    };
    let alloc = vk::MemoryAllocateInfo::default()
        .allocation_size(req.size)
        .memory_type_index(mem_type);
    let memory = match unsafe { gpu.device.allocate_memory(&alloc, None) } {
        Ok(m) => m,
        Err(e) => {
            unsafe { gpu.device.destroy_image(image, None) };
            return Err(GpuError::from(e));
        }
    };
    if let Err(e) = unsafe { gpu.device.bind_image_memory(image, memory, 0) } {
        unsafe {
            gpu.device.free_memory(memory, None);
            gpu.device.destroy_image(image, None);
        }
        return Err(GpuError::from(e));
    }
    let view_info = vk::ImageViewCreateInfo::default()
        .image(image)
        .view_type(vk::ImageViewType::TYPE_2D)
        .format(format)
        .subresource_range(vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        });
    let view = match unsafe { gpu.device.create_image_view(&view_info, None) } {
        Ok(v) => v,
        Err(e) => {
            unsafe {
                gpu.device.free_memory(memory, None);
                gpu.device.destroy_image(image, None);
            }
            return Err(GpuError::from(e));
        }
    };

    Ok(CapturedRtTexture {
        meta: RtSnapshotMeta {
            anchor: RtAnchorKind::FinalColor,
            event_id: 0,
            width: w,
            height: h,
            format,
            is_depth: false,
            allocation_bytes: req.size,
        },
        image,
        memory,
        view,
        layout: vk::ImageLayout::UNDEFINED,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::PrimType;

    fn make_prim_with_z(z: u16) -> GpuPrimitiveInstance {
        GpuPrimitiveInstance {
            local_pos: [0.0, 0.0],
            size: [10.0, 10.0],
            corner_radii: [0; 4],
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z, 1.0),
            prim_type_and_flags: PrimType::RoundedRect as u32,
            ..GpuPrimitiveInstance::default()
        }
    }

    #[test]
    fn select_segment_primitives_filters_by_z_and_step() {
        let prims = vec![
            make_prim_with_z(10),
            make_prim_with_z(50),
            make_prim_with_z(100),
            make_prim_with_z(200),
        ];

        assert_eq!(
            select_segment_primitives(&prims, ReplayTarget::FullFrame).len(),
            4
        );
        let seg = select_segment_primitives(
            &prims,
            ReplayTarget::UiSegment {
                min_z: 40,
                max_z: 120,
            },
        );
        assert_eq!(seg.len(), 2);
        assert_eq!((seg[0].z_and_opacity >> 16) as u16, 50);
        assert_eq!((seg[1].z_and_opacity >> 16) as u16, 100);

        let step =
            select_segment_primitives(&prims, ReplayTarget::PrimitiveStep { up_to_index: 1 });
        assert_eq!(step.len(), 2);
        assert_eq!((step[1].z_and_opacity >> 16) as u16, 50);
    }

    #[test]
    fn reconcile_external_resources_detects_content_generation_and_release() {
        let captured = vec![
            FrozenExternalResourceRef {
                slot: 48,
                label: "ext_tex_0".into(),
                generation: 1,
                content_generation: 3,
            },
            FrozenExternalResourceRef {
                slot: 49,
                label: "video_0".into(),
                generation: 2,
                content_generation: 7,
            },
            FrozenExternalResourceRef {
                slot: ATLAS_RGBA_SENTINEL_SLOT,
                label: "atlas_rgba".into(),
                generation: 4,
                content_generation: 4,
            },
        ];
        let current = vec![
            FrozenExternalResourceRef {
                slot: 48,
                label: "ext_tex_0".into(),
                generation: 1,
                content_generation: 3,
            },
            // video_0 内容更新（content_generation 7 -> 9）。
            FrozenExternalResourceRef {
                slot: 49,
                label: "video_0".into(),
                generation: 2,
                content_generation: 9,
            },
            // atlas_rgba 缺失（模拟已释放/重建）。
        ];

        let warnings = reconcile_external_resources(&captured, &current);
        assert_eq!(warnings.len(), 2);
        assert_eq!(warnings[0].resource_label, "video_0");
        assert_eq!(warnings[0].captured_generation, 7);
        assert_eq!(warnings[0].current_generation, Some(9));
        assert_eq!(warnings[1].resource_label, "atlas_rgba");
        assert_eq!(warnings[1].current_generation, None);
    }

    #[test]
    fn replay_cache_lru_evicts_least_recently_used() {
        let dummy_tex = |w: u32| CapturedRtTexture {
            meta: RtSnapshotMeta {
                anchor: RtAnchorKind::FinalColor,
                event_id: 0,
                width: w,
                height: 1,
                format: vk::Format::B8G8R8A8_SRGB,
                is_depth: false,
                allocation_bytes: 4,
            },
            image: vk::Image::null(),
            memory: vk::DeviceMemory::null(),
            view: vk::ImageView::null(),
            layout: vk::ImageLayout::UNDEFINED,
        };
        let key = |frame_index: u64| ReplayCacheKey {
            frame_index,
            target: ReplayTarget::FullFrame,
            diagnostic_mode: DiagnosticViewMode::Normal,
            extent: (64, 64),
        };

        let mut cache = ReplayCache::new(2);
        assert!(
            cache
                .insert_returning_evicted(CachedReplayEntry {
                    key: key(1),
                    texture: dummy_tex(1),
                    stale_resources: Vec::new(),
                    drawn_primitives: 1,
                })
                .is_empty()
        );
        assert!(
            cache
                .insert_returning_evicted(CachedReplayEntry {
                    key: key(2),
                    texture: dummy_tex(2),
                    stale_resources: Vec::new(),
                    drawn_primitives: 2,
                })
                .is_empty()
        );
        // 访问 key(1) 使其变为最近使用，接下来插入 key(3) 应淘汰 key(2)。
        assert!(cache.get(&key(1)).is_some());
        let evicted = cache.insert_returning_evicted(CachedReplayEntry {
            key: key(3),
            texture: dummy_tex(3),
            stale_resources: Vec::new(),
            drawn_primitives: 3,
        });
        assert_eq!(evicted.len(), 1);
        assert_eq!(evicted[0].meta.width, 2);
        assert_eq!(cache.len(), 2);
    }
}
