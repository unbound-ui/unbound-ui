//! 图形与计算管线。
//!
//! 两条图形管线覆盖引擎中的所有图元：
//!
//! | 管线 | 深度 | 混合模式 | 用途 |
//! | :--- | :--- | :--- | :--- |
//! | `uber_normal` | 测试不写入 | src-alpha / one-minus-src-alpha | 99% 的常规 UI |
//! | `uber_additive` | 测试不写入 | one / one | 高亮、光标拖尾 |
//!
//! 此外还包括 `opaque_core`（仅写深度的预 Pass，使硬件 Early-Z 剔除大型面板后方
//! 被遮挡的所有图元），以及各 GPU 驱动阶段的
//! 计算管线（cull、scatter、3 趟 radix 排序、indirect 压缩）。
//!
//! 与 [`crate::device`] 类似，本模块是对 Vulkan C API 的薄封装，
//! 因此关闭了 crate 级的 `unsafe_op_in_unsafe_fn` 拒绝检查。

#![allow(unsafe_op_in_unsafe_fn)]

use ash::vk;

use crate::device::{Gpu, GpuError};
use crate::shader;

/// 管线编译所针对的颜色附件格式。
pub const COLOR_FORMAT: vk::Format = vk::Format::B8G8R8A8_SRGB;
/// 预 Pass 与 uber Pass 使用的深度格式（反向 Z）。
pub const DEPTH_FORMAT: vk::Format = vk::Format::D32_SFLOAT;

/// 内部 Bindless 图集图层上限（`0..48` 为 RGBA 图集页，`0..64` 为 R8 字形图集页）。
pub const MAX_ATLAS_LAYERS: u32 = 64;

/// 供外部纹理使用的首个 Bindless RGBA 槽位索引。
///
/// `0..EXTERNAL_TEXTURE_BASE` 为内部图集页；`48..560` 共 512 个扩展外部槽位在运行时通过
/// [`crate::frame::Renderer::register_external_texture`] 或 [`crate::inspector::ExtendedExternalSlots`] 注册。
pub use crate::data::ExternalTextureFilter;

impl ExternalTextureFilter {
    /// 映射为对应的 Vulkan 过滤枚举（高阶片元重建模式底层复用线性采样器句柄）。
    #[inline]
    #[must_use]
    pub const fn vk_filter(self) -> vk::Filter {
        match self {
            Self::Nearest => vk::Filter::NEAREST,
            Self::Bilinear
            | Self::Trilinear
            | Self::Bicubic
            | Self::Mitchell
            | Self::Lanczos2
            | Self::Lanczos3 => vk::Filter::LINEAR,
        }
    }

    /// 映射为对应的 Vulkan Mipmap 过滤枚举。
    #[inline]
    #[must_use]
    pub const fn vk_mipmap_mode(self) -> vk::SamplerMipmapMode {
        match self {
            Self::Nearest => vk::SamplerMipmapMode::NEAREST,
            Self::Bilinear
            | Self::Trilinear
            | Self::Bicubic
            | Self::Mitchell
            | Self::Lanczos2
            | Self::Lanczos3 => vk::SamplerMipmapMode::LINEAR,
        }
    }
}

/// 外部纹理 UV 寻址模式。
#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextureAddressMode {
    /// 超出 `[0, 1]` 的 UV 钳制到边缘纹素（默认）。
    #[default]
    ClampToEdge = 0,
    /// 超出 `[0, 1]` 的 UV 周期性重复平铺（零缝隙无限平铺）。
    Repeat = 1,
    /// 超出 `[0, 1]` 的 UV 周期性镜像重复平铺（相邻周期交替翻转，零缝隙镜像平铺）。
    MirroredRepeat = 2,
}

impl TextureAddressMode {
    /// 映射为对应的 Vulkan 采样器寻址模式。
    #[inline]
    #[must_use]
    pub const fn vk_address_mode(self) -> vk::SamplerAddressMode {
        match self {
            Self::ClampToEdge => vk::SamplerAddressMode::CLAMP_TO_EDGE,
            Self::Repeat => vk::SamplerAddressMode::REPEAT,
            Self::MirroredRepeat => vk::SamplerAddressMode::MIRRORED_REPEAT,
        }
    }

    /// 返回对应的 2 位编码值（`0 = ClampToEdge`, `1 = Repeat`, `2 = MirroredRepeat`）。
    #[inline]
    #[must_use]
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    /// 从 2 位编码还原寻址模式（未知值回退至 [`Self::ClampToEdge`]）。
    #[inline]
    #[must_use]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Repeat,
            2 => Self::MirroredRepeat,
            _ => Self::ClampToEdge,
        }
    }
}

pub const EXTERNAL_TEXTURE_BASE: u32 = 48;
/// 为外部纹理预留的扩展 Bindless 槽位数量（512 槽，对齐 `inspector::EXTENDED_EXTERNAL_SLOTS`）。
pub const EXTERNAL_TEXTURE_SLOTS: u32 = crate::inspector::EXTENDED_EXTERNAL_SLOTS;
/// RGBA Bindless 描述符数组总容量（48 内部图集层 + 512 外部共享纹理槽 = 560）。
pub const MAX_RGBA_BINDLESS_SLOTS: u32 = EXTERNAL_TEXTURE_BASE + EXTERNAL_TEXTURE_SLOTS;

/// 外部 Bindless 槽位分配器。
///
/// 与设备对象解耦，使槽位簿记逻辑无需 GPU 即可进行单元测试。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ExternalTextureSlots {
    inner: crate::inspector::ExtendedExternalSlots,
}

impl Default for ExternalTextureSlots {
    fn default() -> Self {
        Self::new()
    }
}

impl ExternalTextureSlots {
    /// 创建管理 `48..560` 共 512 个外部纹理槽位的分配器。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            inner: crate::inspector::ExtendedExternalSlots::new(EXTERNAL_TEXTURE_BASE),
        }
    }

    /// 分配索引最小的空闲槽位；若 512 个槽位已满则返回 `None`。
    pub fn allocate(&mut self) -> Option<u32> {
        self.inner.allocate()
    }

    /// 判断指定槽位当前是否处于已分配状态。
    #[must_use]
    pub const fn is_allocated(&self, slot: u32) -> bool {
        self.inner.is_allocated(slot)
    }

    /// 释放由 [`Self::allocate`] 返回的槽位。若槽位越界或本就空闲则返回 `false`。
    pub fn release(&mut self, slot: u32) -> bool {
        self.inner.release(slot)
    }

    /// 判断 `slot` 是否属于外部纹理槽位范围（`48..560`）。
    #[must_use]
    pub const fn owns(slot: u32) -> bool {
        slot >= EXTERNAL_TEXTURE_BASE && slot < MAX_RGBA_BINDLESS_SLOTS
    }

    /// 当前已预留的外部槽位数量。
    #[must_use]
    pub const fn used(self) -> u32 {
        self.inner.used()
    }
}

/// GPU 驱动管线的各个计算阶段。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ComputeStage {
    Cull = 0,
    Scatter = 1,
    SortHist = 2,
    SortScan = 3,
    SortScatter = 4,
    Indirect = 5,
    /// MTSDF 打包 Pass；独立使用单独着色器，避免承担 1D 变换所需的共享内存开销。
    MtsdfPack = 6,
}

impl ComputeStage {
    const COUNT: usize = 7;

    #[must_use]
    pub const fn all() -> [Self; Self::COUNT] {
        [
            Self::Cull,
            Self::Scatter,
            Self::SortHist,
            Self::SortScan,
            Self::SortScatter,
            Self::Indirect,
            Self::MtsdfPack,
        ]
    }

    /// 首帧 2D UI 渲染必需的最小 Tier 0 计算阶段集合（不含按需懒编译的 `MtsdfPack`）。
    #[must_use]
    pub const fn tier0() -> [Self; 6] {
        [
            Self::Cull,
            Self::Scatter,
            Self::SortHist,
            Self::SortScan,
            Self::SortScatter,
            Self::Indirect,
        ]
    }

    #[must_use]
    pub fn module(self) -> shader::ShaderModule {
        match self {
            Self::Cull => shader::cull(),
            Self::Scatter => shader::scatter(),
            Self::SortHist => shader::sort_hist(),
            Self::SortScan => shader::sort_scan(),
            Self::SortScatter => shader::sort_scatter(),
            Self::Indirect => shader::indirect(),
            Self::MtsdfPack => shader::mtsdf_pack(),
        }
    }

    /// 着色器中声明的工作组大小（`local_size_x`）。
    #[must_use]
    pub const fn workgroup_size(self) -> u32 {
        match self {
            Self::Scatter => 64,
            Self::Indirect => 1,
            Self::MtsdfPack => 64,
            _ => 256,
        }
    }
}

/// 用于保持 Bindless 槽位状态合法的 1×1 占位纹理。
#[derive(Debug)]
pub struct DummyTexture {
    pub image: vk::Image,
    pub memory: vk::DeviceMemory,
    pub view: vk::ImageView,
}

/// 透明预乘 Resolve 路径的 `R8_UNORM` 字形权重 MRT 附件格式（ADR-0128）。
pub(crate) const GLYPH_WEIGHT_FORMAT: vk::Format = vk::Format::R8_UNORM;

/// 爆炸视图按需懒编译的 3D 渲染管线集合（关闭爆炸视图时永不编译）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ExplodedPipelineSet {
    /// 3D 透视 Uber 图形管线（`depth_test = false, depth_write = false`，复用 `graphics_layout`）。
    pub exploded_uber: vk::Pipeline,
    /// 3D 视锥剔除与 64 位距离+层内序排序键计算管线。
    pub cull_exploded: vk::Pipeline,
    /// 单 Run 间接绘制命令压缩计算管线（绕开 `MAX_RUNS = 16` 截断）。
    pub indirect_single: vk::Pipeline,
}

/// 爆炸视图懒编译管线缓存（独立于 Tier 0 与 Tier 1 后台预热，仅在激活爆炸视图时编译）。
#[derive(Debug, Default)]
struct ExplodedPipelineCache {
    cull_exploded: vk::Pipeline,
    indirect_single: vk::Pipeline,
    exploded_vert: vk::ShaderModule,
    exploded_frag: vk::ShaderModule,
    by_format: Vec<((vk::Format, bool), vk::Pipeline)>,
}

impl ExplodedPipelineCache {
    fn is_compiled(&self) -> bool {
        self.cull_exploded != vk::Pipeline::null()
            || self.indirect_single != vk::Pipeline::null()
            || !self.by_format.is_empty()
    }

    unsafe fn destroy(&mut self, device: &ash::Device) {
        for &(_, pipe) in &self.by_format {
            if pipe != vk::Pipeline::null() {
                // SAFETY: 调用方保证设备已空闲，管线句柄归本缓存独占。
                unsafe {
                    device.destroy_pipeline(pipe, None);
                }
            }
        }
        self.by_format.clear();
        if self.cull_exploded != vk::Pipeline::null() {
            // SAFETY: 同上。
            unsafe {
                device.destroy_pipeline(self.cull_exploded, None);
            }
            self.cull_exploded = vk::Pipeline::null();
        }
        if self.indirect_single != vk::Pipeline::null() {
            // SAFETY: 同上。
            unsafe {
                device.destroy_pipeline(self.indirect_single, None);
            }
            self.indirect_single = vk::Pipeline::null();
        }
        if self.exploded_vert != vk::ShaderModule::null() {
            // SAFETY: 同上。
            unsafe {
                device.destroy_shader_module(self.exploded_vert, None);
            }
            self.exploded_vert = vk::ShaderModule::null();
        }
        if self.exploded_frag != vk::ShaderModule::null() {
            // SAFETY: 同上。
            unsafe {
                device.destroy_shader_module(self.exploded_frag, None);
            }
            self.exploded_frag = vk::ShaderModule::null();
        }
    }
}

/// 绑定到特定颜色附件格式的 4 条窗口图形管线集合。
///
/// 离屏渲染目标固定使用 [`COLOR_FORMAT`]（`B8G8R8A8_SRGB`）；当窗口交换链仅暴露
/// `R8G8B8A8_SRGB` 等替代格式时，[`Pipelines`] 复用共享布局与着色器模块按格式懒缓存该集合。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct GraphicsPipelineSet {
    pub uber_normal: vk::Pipeline,
    pub uber_additive: vk::Pipeline,
    pub uber_alpha_erase: vk::Pipeline,
    pub opaque_core: vk::Pipeline,
    /// 后景合成 Pass 1：按圆角覆盖率 `cov` 擦除目标为 `dst * (1 - cov)`。
    pub backdrop_erase: vk::Pipeline,
    /// 后景合成 Pass 2：按 `ONE / ONE` 叠加预乘模糊与亚克力输出。
    pub backdrop: vk::Pipeline,
    /// 透明预乘合成窗口最终 sRGB-Premul Resolve 全屏管线（仅 `clear_alpha < 1.0 && PreMultiplied` 时启用）。
    pub srgb_premul_resolve: vk::Pipeline,
}

/// 按颜色附件格式懒缓存图形管线变体的纯逻辑容器。
///
/// 与 Vulkan 设备对象解耦，便于在无 GPU 环境下测试格式命中与去重语义。
#[derive(Clone, Debug, Default)]
pub(crate) struct FormatPipelineCache<T: Copy> {
    default_format: vk::Format,
    default_set: Option<T>,
    variants: Vec<(vk::Format, T)>,
}

impl<T: Copy> FormatPipelineCache<T> {
    pub(crate) const fn new(default_format: vk::Format, default_set: T) -> Self {
        Self {
            default_format,
            default_set: Some(default_set),
            variants: Vec::new(),
        }
    }

    pub(crate) const fn empty() -> Self {
        Self {
            default_format: vk::Format::UNDEFINED,
            default_set: None,
            variants: Vec::new(),
        }
    }

    /// 查找或按需构建指定颜色附件格式对应的管线集合。
    pub(crate) fn get_or_try_insert_with<E>(
        &mut self,
        format: vk::Format,
        build: impl FnOnce(vk::Format) -> Result<T, E>,
    ) -> Result<T, E> {
        if let Some(default_set) = self.default_set {
            if format == self.default_format {
                return Ok(default_set);
            }
        } else {
            let created = build(format)?;
            self.default_format = format;
            self.default_set = Some(created);
            return Ok(created);
        }
        if let Some((_, cached)) = self.variants.iter().find(|(f, _)| *f == format) {
            return Ok(*cached);
        }
        let created = build(format)?;
        self.variants.push((format, created));
        Ok(created)
    }

    #[must_use]
    pub(crate) const fn default_format(&self) -> vk::Format {
        self.default_format
    }

    #[must_use]
    pub(crate) const fn default_set(&self) -> Option<T> {
        self.default_set
    }

    /// 已懒缓存的非默认格式变体数量。
    #[must_use]
    pub(crate) fn variant_count(&self) -> usize {
        self.variants.len()
    }

    /// 遍历全部非默认格式变体（用于销毁清理）。
    pub(crate) fn variants(&self) -> &[(vk::Format, T)] {
        &self.variants
    }
}

/// 首帧必需的最小 Tier 0 图形管线集合（仅 2 条：`uber_normal` + `opaque_core`）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Tier0GraphicsPipelines {
    uber_normal: vk::Pipeline,
    opaque_core: vk::Pipeline,
}

/// Tier 1 图形管线独立懒编译槽位位掩码（加色混合 / 边缘擦除 / 后景成对合成 / sRGB 预乘解析）。
pub(crate) const TIER1_SLOT_UBER_ADDITIVE: u8 = 1 << 0;
pub(crate) const TIER1_SLOT_UBER_ALPHA_ERASE: u8 = 1 << 1;
pub(crate) const TIER1_SLOT_BACKDROP_PAIR: u8 = 1 << 2;
pub(crate) const TIER1_SLOT_SRGB_PREMUL_RESOLVE: u8 = 1 << 3;
pub(crate) const TIER1_SLOT_ALL: u8 = TIER1_SLOT_UBER_ADDITIVE
    | TIER1_SLOT_UBER_ALPHA_ERASE
    | TIER1_SLOT_BACKDROP_PAIR
    | TIER1_SLOT_SRGB_PREMUL_RESOLVE;

/// 按需懒编译的 Tier 1 图形管线集合（非首帧混合模式与后景双 Pass 合成）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Tier1GraphicsPipelines {
    uber_additive: vk::Pipeline,
    uber_alpha_erase: vk::Pipeline,
    backdrop_erase: vk::Pipeline,
    backdrop: vk::Pipeline,
    srgb_premul_resolve: vk::Pipeline,
}

impl Tier1GraphicsPipelines {
    const fn empty() -> Self {
        Self {
            uber_additive: vk::Pipeline::null(),
            uber_alpha_erase: vk::Pipeline::null(),
            backdrop_erase: vk::Pipeline::null(),
            backdrop: vk::Pipeline::null(),
            srgb_premul_resolve: vk::Pipeline::null(),
        }
    }

    /// 返回已完成编译且句柄非空的槽位位掩码。
    fn compiled_mask(self) -> u8 {
        let mut mask = 0u8;
        if self.uber_additive != vk::Pipeline::null() {
            mask |= TIER1_SLOT_UBER_ADDITIVE;
        }
        if self.uber_alpha_erase != vk::Pipeline::null() {
            mask |= TIER1_SLOT_UBER_ALPHA_ERASE;
        }
        if self.backdrop_erase != vk::Pipeline::null() && self.backdrop != vk::Pipeline::null() {
            mask |= TIER1_SLOT_BACKDROP_PAIR;
        }
        if self.srgb_premul_resolve != vk::Pipeline::null() {
            mask |= TIER1_SLOT_SRGB_PREMUL_RESOLVE;
        }
        mask
    }

    /// 计算请求掩码中尚未编译的缺失槽位掩码。
    fn missing_mask(self, requested: u8) -> u8 {
        requested & !self.compiled_mask()
    }

    /// 将新构建的槽位句柄按掩码合并进当前记录。
    fn merge_from(&mut self, built: Self, mask: u8) {
        if mask & TIER1_SLOT_UBER_ADDITIVE != 0 {
            self.uber_additive = built.uber_additive;
        }
        if mask & TIER1_SLOT_UBER_ALPHA_ERASE != 0 {
            self.uber_alpha_erase = built.uber_alpha_erase;
        }
        if mask & TIER1_SLOT_BACKDROP_PAIR != 0 {
            self.backdrop_erase = built.backdrop_erase;
            self.backdrop = built.backdrop;
        }
        if mask & TIER1_SLOT_SRGB_PREMUL_RESOLVE != 0 {
            self.srgb_premul_resolve = built.srgb_premul_resolve;
        }
    }
}

/// 供按格式懒构建图形管线变体复用的 6 个图形着色器模块。
#[derive(Copy, Clone)]
struct GraphicsShaderModules {
    uber_vert: vk::ShaderModule,
    uber_frag: vk::ShaderModule,
    opaque_core_vert: vk::ShaderModule,
    opaque_core_frag: vk::ShaderModule,
    backdrop_vert: vk::ShaderModule,
    backdrop_frag: vk::ShaderModule,
    srgb_premul_resolve_frag: vk::ShaderModule,
}

struct Tier1Slot<T> {
    destroyed: bool,
    value: Option<T>,
}

impl<T> Default for Tier1Slot<T> {
    fn default() -> Self {
        Self {
            destroyed: false,
            value: None,
        }
    }
}

#[derive(Default)]
struct Tier1GraphicsMap {
    destroyed: bool,
    by_format: std::collections::HashMap<(vk::Format, bool), Tier1GraphicsPipelines>,
}

/// 线程安全的 Tier 1 管线懒编译注册表。
///
/// 按功能组拆分独立互斥锁：主线程按需懒编译与后台 `warmup_tier1_pipelines` 预热
/// 共享同一 `VkPipelineCache` 与注册表，确保绝不重复编译且销毁期零竞态。
struct Tier1PipelineRegistry {
    graphics_layout: vk::PipelineLayout,
    compute_layout: vk::PipelineLayout,
    blur_layout: vk::PipelineLayout,
    video_layout: vk::PipelineLayout,
    graphics_shaders: GraphicsShaderModules,
    blur: std::sync::Mutex<Tier1Slot<[vk::Pipeline; 4]>>,
    video_convert: std::sync::Mutex<Tier1Slot<vk::Pipeline>>,
    mtsdf_pack: std::sync::Mutex<Tier1Slot<vk::Pipeline>>,
    graphics: std::sync::Mutex<Tier1GraphicsMap>,
    compile_count: std::sync::atomic::AtomicU32,
}

// SAFETY: 内部仅持有不可变 Vulkan 句柄（`u64`）与受 `Mutex`/`AtomicU32` 保护的管线槽位，
// 且 Vulkan 规范保证 `vkCreate*Pipelines` 在不同线程共享 `VkDevice` 与 `VkPipelineCache` 时线程安全。
unsafe impl Send for Tier1PipelineRegistry {}
unsafe impl Sync for Tier1PipelineRegistry {}

impl Tier1PipelineRegistry {
    fn new(
        graphics_layout: vk::PipelineLayout,
        compute_layout: vk::PipelineLayout,
        blur_layout: vk::PipelineLayout,
        video_layout: vk::PipelineLayout,
        graphics_shaders: GraphicsShaderModules,
    ) -> Self {
        Self {
            graphics_layout,
            compute_layout,
            blur_layout,
            video_layout,
            graphics_shaders,
            blur: std::sync::Mutex::new(Tier1Slot::default()),
            video_convert: std::sync::Mutex::new(Tier1Slot::default()),
            mtsdf_pack: std::sync::Mutex::new(Tier1Slot::default()),
            graphics: std::sync::Mutex::new(Tier1GraphicsMap::default()),
            compile_count: std::sync::atomic::AtomicU32::new(0),
        }
    }

    fn ensure_blur(&self, gpu: &Gpu) -> Result<[vk::Pipeline; 4], GpuError> {
        let mut guard = self.blur.lock().unwrap_or_else(|e| e.into_inner());
        if guard.destroyed {
            return Ok([vk::Pipeline::null(); 4]);
        }
        if let Some(cached) = guard.value {
            return Ok(cached);
        }
        let modules = [
            shader_module(gpu, shader::blur_down())?,
            shader_module(gpu, shader::blur_up())?,
            shader_module(gpu, shader::backdrop_blur_down())?,
            shader_module(gpu, shader::backdrop_blur_up())?,
        ];
        let infos = [
            vk::ComputePipelineCreateInfo::default()
                .stage(
                    vk::PipelineShaderStageCreateInfo::default()
                        .stage(vk::ShaderStageFlags::COMPUTE)
                        .module(modules[0])
                        .name(c"main"),
                )
                .layout(self.blur_layout),
            vk::ComputePipelineCreateInfo::default()
                .stage(
                    vk::PipelineShaderStageCreateInfo::default()
                        .stage(vk::ShaderStageFlags::COMPUTE)
                        .module(modules[1])
                        .name(c"main"),
                )
                .layout(self.blur_layout),
            vk::ComputePipelineCreateInfo::default()
                .stage(
                    vk::PipelineShaderStageCreateInfo::default()
                        .stage(vk::ShaderStageFlags::COMPUTE)
                        .module(modules[2])
                        .name(c"main"),
                )
                .layout(self.blur_layout),
            vk::ComputePipelineCreateInfo::default()
                .stage(
                    vk::PipelineShaderStageCreateInfo::default()
                        .stage(vk::ShaderStageFlags::COMPUTE)
                        .module(modules[3])
                        .name(c"main"),
                )
                .layout(self.blur_layout),
        ];
        // SAFETY: 着色器模块、布局与管线缓存均存活，且持锁期间未销毁。
        let res = unsafe {
            let built = gpu
                .device
                .create_compute_pipelines(gpu.pipeline_cache(), &infos, None)
                .map_err(|(_, e)| GpuError::from(e));
            for m in modules {
                gpu.device.destroy_shader_module(m, None);
            }
            built
        }?;
        let arr = [res[0], res[1], res[2], res[3]];
        guard.value = Some(arr);
        self.compile_count
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        Ok(arr)
    }

    fn ensure_video_convert(&self, gpu: &Gpu) -> Result<vk::Pipeline, GpuError> {
        let mut guard = self.video_convert.lock().unwrap_or_else(|e| e.into_inner());
        if guard.destroyed {
            return Ok(vk::Pipeline::null());
        }
        if let Some(cached) = guard.value {
            return Ok(cached);
        }
        let module = shader_module(gpu, shader::VIDEO_CONVERT_COMP)?;
        let stage_info = vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::COMPUTE)
            .module(module)
            .name(c"main");
        // SAFETY: 着色器模块、布局与管线缓存均存活，且持锁期间未销毁。
        let res = unsafe {
            let built = gpu
                .device
                .create_compute_pipelines(
                    gpu.pipeline_cache(),
                    &[vk::ComputePipelineCreateInfo::default()
                        .stage(stage_info)
                        .layout(self.video_layout)],
                    None,
                )
                .map_err(|(_, e)| GpuError::from(e));
            gpu.device.destroy_shader_module(module, None);
            built
        }?;
        let pipeline = res[0];
        guard.value = Some(pipeline);
        self.compile_count
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        Ok(pipeline)
    }

    fn ensure_mtsdf_pack(&self, gpu: &Gpu) -> Result<vk::Pipeline, GpuError> {
        let mut guard = self.mtsdf_pack.lock().unwrap_or_else(|e| e.into_inner());
        if guard.destroyed {
            return Ok(vk::Pipeline::null());
        }
        if let Some(cached) = guard.value {
            return Ok(cached);
        }
        let module = shader_module(gpu, ComputeStage::MtsdfPack.module())?;
        let stage_info = vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::COMPUTE)
            .module(module)
            .name(c"main");
        // SAFETY: 着色器模块、布局与管线缓存均存活，且持锁期间未销毁。
        let res = unsafe {
            let built = gpu
                .device
                .create_compute_pipelines(
                    gpu.pipeline_cache(),
                    &[vk::ComputePipelineCreateInfo::default()
                        .stage(stage_info)
                        .layout(self.compute_layout)],
                    None,
                )
                .map_err(|(_, e)| GpuError::from(e));
            gpu.device.destroy_shader_module(module, None);
            built
        }?;
        let pipeline = res[0];
        guard.value = Some(pipeline);
        self.compile_count
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        Ok(pipeline)
    }

    fn get_tier1_graphics(
        &self,
        format: vk::Format,
        has_glyph_weight: bool,
    ) -> Option<Tier1GraphicsPipelines> {
        let guard = self.graphics.lock().unwrap_or_else(|e| e.into_inner());
        if guard.destroyed {
            return None;
        }
        guard.by_format.get(&(format, has_glyph_weight)).copied()
    }

    fn ensure_tier1_graphics_slots(
        &self,
        gpu: &Gpu,
        format: vk::Format,
        has_glyph_weight: bool,
        slot_mask: u8,
    ) -> Result<Tier1GraphicsPipelines, GpuError> {
        let mut guard = self.graphics.lock().unwrap_or_else(|e| e.into_inner());
        if guard.destroyed {
            return Ok(Tier1GraphicsPipelines::empty());
        }
        let key = (format, has_glyph_weight);
        let mut current = guard
            .by_format
            .get(&key)
            .copied()
            .unwrap_or_else(Tier1GraphicsPipelines::empty);
        let missing = current.missing_mask(slot_mask);
        if missing == 0 {
            return Ok(current);
        }
        // SAFETY: 布局、着色器模块与管线缓存均存活，且持锁期间未销毁。
        let built = unsafe {
            build_tier1_graphics_pipelines(
                &gpu.device,
                gpu.pipeline_cache(),
                self.graphics_layout,
                self.blur_layout,
                &self.graphics_shaders,
                format,
                has_glyph_weight,
                missing,
            )?
        };
        current.merge_from(built, missing);
        guard.by_format.insert(key, current);
        self.compile_count
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        Ok(current)
    }

    fn ensure_tier1_graphics(
        &self,
        gpu: &Gpu,
        format: vk::Format,
        has_glyph_weight: bool,
    ) -> Result<Tier1GraphicsPipelines, GpuError> {
        self.ensure_tier1_graphics_slots(gpu, format, has_glyph_weight, TIER1_SLOT_ALL)
    }

    fn warmup_all(&self, gpu: &Gpu, color_format: vk::Format) -> Result<(), GpuError> {
        let _ = self.ensure_blur(gpu)?;
        let _ = self.ensure_video_convert(gpu)?;
        let _ = self.ensure_mtsdf_pack(gpu)?;
        if color_format != vk::Format::UNDEFINED {
            let _ = self.ensure_tier1_graphics(gpu, color_format, false)?;
        }
        let _ = gpu.flush_pipeline_cache();
        Ok(())
    }

    unsafe fn destroy(&self, device: &ash::Device) {
        {
            let mut guard = self.blur.lock().unwrap_or_else(|e| e.into_inner());
            guard.destroyed = true;
            if let Some(pipes) = guard.value.take() {
                for pipe in pipes {
                    if pipe != vk::Pipeline::null() {
                        device.destroy_pipeline(pipe, None);
                    }
                }
            }
        }
        {
            let mut guard = self.video_convert.lock().unwrap_or_else(|e| e.into_inner());
            guard.destroyed = true;
            if let Some(pipe) = guard.value.take()
                && pipe != vk::Pipeline::null()
            {
                device.destroy_pipeline(pipe, None);
            }
        }
        {
            let mut guard = self.mtsdf_pack.lock().unwrap_or_else(|e| e.into_inner());
            guard.destroyed = true;
            if let Some(pipe) = guard.value.take()
                && pipe != vk::Pipeline::null()
            {
                device.destroy_pipeline(pipe, None);
            }
        }
        {
            let mut guard = self.graphics.lock().unwrap_or_else(|e| e.into_inner());
            guard.destroyed = true;
            for (_, set) in guard.by_format.drain() {
                for pipe in [
                    set.uber_additive,
                    set.uber_alpha_erase,
                    set.backdrop_erase,
                    set.backdrop,
                    set.srgb_premul_resolve,
                ] {
                    if pipe != vk::Pipeline::null() {
                        device.destroy_pipeline(pipe, None);
                    }
                }
            }
        }
    }
}

/// 可跨线程发送的 Tier 1 管线后台空闲预热句柄。
///
/// 供首帧呈现（First Present）完成后在后台低优先级线程中调用 [`Self::run`]，
/// 与主线程按需懒编译共享同一 [`vk::PipelineCache`] 且保证零重复编译。
#[derive(Clone)]
pub struct Tier1WarmupHandle {
    gpu: std::sync::Arc<Gpu>,
    registry: std::sync::Arc<Tier1PipelineRegistry>,
    color_format: vk::Format,
}

impl core::fmt::Debug for Tier1WarmupHandle {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Tier1WarmupHandle")
            .field("color_format", &self.color_format)
            .finish_non_exhaustive()
    }
}

impl Tier1WarmupHandle {
    /// 在当前线程执行 Tier 1 管线预热并持久化更新后的管线缓存。
    ///
    /// # Errors
    /// 透传 Vulkan 管线编译错误。
    pub fn run(self) -> Result<(), GpuError> {
        self.registry.warmup_all(&self.gpu, self.color_format)
    }
}

/// 所有图形/计算管线以及按在飞帧槽位分配的 Bindless 描述符集。
pub struct Pipelines {
    pub graphics_layout: vk::PipelineLayout,
    pub compute_layout: vk::PipelineLayout,
    pub set_layout: vk::DescriptorSetLayout,
    pub descriptor_pool: vk::DescriptorPool,
    /// 按在飞帧槽位预分配的主描述符集列表，每帧槽位绑定各自的已排序索引缓冲切片。
    pub sets: Vec<vk::DescriptorSet>,
    pub uber_normal: vk::Pipeline,
    pub uber_additive: vk::Pipeline,
    pub uber_alpha_erase: vk::Pipeline,
    pub opaque_core: vk::Pipeline,
    pub compute: [vk::Pipeline; ComputeStage::COUNT],
    /// 背景模糊描述符集布局：源采样器 + 存储图像。
    pub blur_set_layout: vk::DescriptorSetLayout,
    /// 两个模糊计算管线与背景合成管线共用的管线布局。
    pub blur_layout: vk::PipelineLayout,
    /// 分配模糊描述符集的主描述符池。
    pub blur_pool: vk::DescriptorPool,
    /// 超出主池容量时按需追加的模糊描述符池，确保同帧多任务不覆写已绑定集。
    pub extra_blur_pools: Vec<vk::DescriptorPool>,
    /// 按在飞帧槽位隔离的模糊描述符集列表。
    pub blur_sets: Vec<Vec<vk::DescriptorSet>>,
    /// 当前可继续分配模糊描述符集的活跃池索引（`None` 表示使用 `blur_pool`）。
    active_blur_pool: Option<usize>,
    pub blur_down: vk::Pipeline,
    pub blur_up: vk::Pipeline,
    pub backdrop_blur_down: vk::Pipeline,
    pub backdrop_blur_up: vk::Pipeline,
    /// 全屏背景虚化 Pass 1 擦除图形管线（`ZERO / ONE_MINUS_SRC_ALPHA`）。
    pub backdrop_erase: vk::Pipeline,
    /// 全屏背景虚化 Pass 2 预乘合成图形管线（`ONE / ONE`）。
    pub backdrop: vk::Pipeline,
    /// 透明预乘合成窗口最终 sRGB-Premul Resolve 全屏图形管线。
    pub srgb_premul_resolve: vk::Pipeline,
    /// 视频 YUV/HDR 转 RGBA8 计算着色器的描述符集布局（3 个采样平面 + 1 个输出存储图像）。
    pub video_set_layout: vk::DescriptorSetLayout,
    /// 视频转换计算管线布局（携带 32 字节 [`crate::video::VideoConvertPush`]）。
    pub video_layout: vk::PipelineLayout,
    /// 视频 YUV/HDR 转换计算管线（`video_convert.comp`）。
    pub video_convert: vk::Pipeline,
    /// 供按窗口表面格式懒编译图形管线变体复用的着色器模块。
    graphics_shaders: GraphicsShaderModules,
    /// 按颜色附件格式懒缓存的 Tier 0 窗口图形管线变体（仅 2 条：`uber_normal` + `opaque_core`）。
    format_cache: FormatPipelineCache<Tier0GraphicsPipelines>,
    /// 透明预乘 Resolve MRT 路径（`[color_format, R8_UNORM]`）懒缓存的 Tier 0 图形管线。
    tier0_mrt_cache: std::collections::HashMap<vk::Format, Tier0GraphicsPipelines>,
    /// 线程安全的 Tier 1 管线懒编译与后台预热注册表。
    tier1: std::sync::Arc<Tier1PipelineRegistry>,
    /// 默认线性过滤 + 边缘钳制采样器（`LINEAR` + `CLAMP_TO_EDGE`）。
    pub sampler: vk::Sampler,
    /// 最近邻过滤 + 边缘钳制采样器（`NEAREST` + `CLAMP_TO_EDGE`，高倍像素检视用）。
    pub sampler_nearest: vk::Sampler,
    /// 线性过滤 + 无限重复采样器（`LINEAR` + `REPEAT`，无缝平铺用）。
    pub sampler_linear_repeat: vk::Sampler,
    /// 最近邻过滤 + 无限重复采样器（`NEAREST` + `REPEAT`，高倍平铺检视用）。
    pub sampler_nearest_repeat: vk::Sampler,
    /// 线性过滤 + 镜像重复采样器（`LINEAR` + `MIRRORED_REPEAT`，无缝镜像平铺用）。
    pub sampler_linear_mirrored_repeat: vk::Sampler,
    /// 最近邻过滤 + 镜像重复采样器（`NEAREST` + `MIRRORED_REPEAT`，高倍镜像平铺检视用）。
    pub sampler_nearest_mirrored_repeat: vk::Sampler,
    pub dummy_r8: DummyTexture,
    pub dummy_rgba: DummyTexture,
    /// 真实的 Bindless 图集；在渲染器安装前为 `None`。
    pub atlases: Option<std::sync::Arc<crate::atlas::AtlasSet>>,
    /// 最近一次同步到主描述符集的图集页分配代次。
    synced_atlas_generation: u64,
    /// 懒编译的 4 条独立诊断视图管线（常态/Normal 模式保持 `None`，零编译零显存开销）。
    diagnostic: std::sync::Mutex<Option<crate::diagnostic_pipelines::DiagnosticPipelines>>,
    /// 按需懒编译的爆炸视图 3D 管线缓存（关闭爆炸视图时零编译）。
    exploded: std::sync::Mutex<ExplodedPipelineCache>,
}

impl core::fmt::Debug for Pipelines {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Pipelines")
            .field("normal", &self.uber_normal)
            .field("additive", &self.uber_additive)
            .field("opaque_core", &self.opaque_core)
            .finish_non_exhaustive()
    }
}

fn shader_module(gpu: &Gpu, module: shader::ShaderModule) -> Result<vk::ShaderModule, GpuError> {
    let words = module
        .words()
        .map_err(|e| GpuError::Allocation(format!("{}: {e}", module.name)))?;
    // SAFETY: `words` 为格式正确的 SPIR-V 模块（已在构建期校验）。
    unsafe {
        gpu.device
            .create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&words), None)
            .map_err(GpuError::from)
    }
}

impl Pipelines {
    /// 针对默认颜色附件格式（[`COLOR_FORMAT`]）仅构建首帧必需的 Tier 0 最小管线集。
    ///
    /// # Errors
    /// 透传 Vulkan 调用错误。
    pub fn new(gpu: &Gpu) -> Result<Self, GpuError> {
        Self::new_for_format(gpu, Some(COLOR_FORMAT))
    }

    /// 按实际交换链表面格式构建首帧必需的 Tier 0 最小管线集。
    ///
    /// 传入 `None` 时跳过构造期图形管线编译，留待首帧依据真实交换链格式按需编译 Tier 0，
    /// 避免为未使用的默认格式多编冗余管线。
    ///
    /// # Errors
    /// 透传 Vulkan 调用错误。
    pub fn new_for_format(gpu: &Gpu, initial_format: Option<vk::Format>) -> Result<Self, GpuError> {
        // SAFETY: 仅创建资源；所有对象均归返回的结构体所有，并由 `destroy` 统一销毁。
        unsafe { Self::new_inner(gpu, initial_format, None) }
    }

    /// 按指定格式构建 Tier 0 管线集，并将占位纹理初始化录制到外部启动合并批次中（零额外 `queue_wait_idle`）。
    ///
    /// # Errors
    /// 透传 Vulkan 调用错误。
    pub fn new_for_format_with_batch(
        gpu: &Gpu,
        initial_format: Option<vk::Format>,
        batch: &mut crate::device::StartupUploadBatch<'_>,
    ) -> Result<Self, GpuError> {
        // SAFETY: 仅创建资源；所有对象均归返回的结构体所有，并由 `destroy` 统一销毁。
        unsafe { Self::new_inner(gpu, initial_format, Some(batch)) }
    }

    unsafe fn new_inner(
        gpu: &Gpu,
        initial_format: Option<vk::Format>,
        batch: Option<&mut crate::device::StartupUploadBatch<'_>>,
    ) -> Result<Self, GpuError> {
        let device = &gpu.device;
        let empty = vk::DescriptorSetLayoutBinding::default();

        // 描述符集布局
        // binding 0/1：Bindless 图集图层（R8 与 RGBA8）；binding 2：供顶点着色器读取的已排序图元索引。
        // 采用非动态 STORAGE_BUFFER，避免与 UPDATE_AFTER_BIND 混用触发 VUID-03001 验证错误。
        let bindings = [
            vk::DescriptorSetLayoutBinding::default()
                .binding(0)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(MAX_ATLAS_LAYERS)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default()
                .binding(1)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(MAX_RGBA_BINDLESS_SLOTS)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default()
                .binding(2)
                .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::VERTEX),
        ];
        let _ = empty;

        let binding_flags = [
            vk::DescriptorBindingFlags::PARTIALLY_BOUND
                | vk::DescriptorBindingFlags::UPDATE_AFTER_BIND,
            vk::DescriptorBindingFlags::PARTIALLY_BOUND
                | vk::DescriptorBindingFlags::UPDATE_AFTER_BIND,
            vk::DescriptorBindingFlags::empty(),
        ];
        let mut flags_info =
            vk::DescriptorSetLayoutBindingFlagsCreateInfo::default().binding_flags(&binding_flags);
        let set_layout = device
            .create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default()
                    .bindings(&bindings)
                    .flags(vk::DescriptorSetLayoutCreateFlags::UPDATE_AFTER_BIND_POOL)
                    .push_next(&mut flags_info),
                None,
            )
            .map_err(GpuError::from)?;

        // 管线布局
        let set_layouts = [set_layout];
        let pc_range = vk::PushConstantRange::default()
            .stage_flags(vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT)
            .offset(0)
            .size(crate::data::PushConstants::SIZE);
        let graphics_layout = device
            .create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&set_layouts)
                    .push_constant_ranges(&[pc_range]),
                None,
            )
            .map_err(GpuError::from)?;

        let compute_pc = vk::PushConstantRange::default()
            .stage_flags(vk::ShaderStageFlags::COMPUTE)
            .offset(0)
            .size(crate::data::PushConstants::SIZE);
        let compute_layout = device
            .create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&set_layouts)
                    .push_constant_ranges(&[compute_pc]),
                None,
            )
            .map_err(GpuError::from)?;

        // 保留 6 个图形着色器模块，供默认格式与后续按表面格式懒构建的窗口管线变体共享。
        let graphics_shaders = GraphicsShaderModules {
            uber_vert: shader_module(gpu, shader::uber_vert())?,
            uber_frag: shader_module(gpu, shader::uber_frag())?,
            opaque_core_vert: shader_module(gpu, shader::opaque_core_vert())?,
            opaque_core_frag: shader_module(gpu, shader::opaque_core_frag())?,
            backdrop_vert: shader_module(gpu, shader::backdrop_vert())?,
            backdrop_frag: shader_module(gpu, shader::backdrop_frag())?,
            srgb_premul_resolve_frag: shader_module(gpu, shader::srgb_premul_resolve_frag())?,
        };

        // Tier 0 计算管线：单次批量编译首帧必需的 6 条 2D 驱动管线（`MtsdfPack` 延后至 Tier 1）。
        let mut compute = [vk::Pipeline::null(); ComputeStage::COUNT];
        let tier0_stages = ComputeStage::tier0();
        let mut tier0_modules = [vk::ShaderModule::null(); 6];
        for (idx, stage) in tier0_stages.iter().enumerate() {
            tier0_modules[idx] = shader_module(gpu, stage.module())?;
        }
        let tier0_infos: Vec<vk::ComputePipelineCreateInfo> = tier0_modules
            .iter()
            .map(|&module| {
                vk::ComputePipelineCreateInfo::default()
                    .stage(
                        vk::PipelineShaderStageCreateInfo::default()
                            .stage(vk::ShaderStageFlags::COMPUTE)
                            .module(module)
                            .name(c"main"),
                    )
                    .layout(compute_layout)
            })
            .collect();
        let tier0_compute_res = device
            .create_compute_pipelines(gpu.pipeline_cache(), &tier0_infos, None)
            .map_err(|(_, e)| GpuError::from(e));
        for module in tier0_modules {
            device.destroy_shader_module(module, None);
        }
        let tier0_compute_pipes = tier0_compute_res?;
        for (stage, pipe) in tier0_stages.iter().zip(tier0_compute_pipes) {
            compute[*stage as usize] = pipe;
        }

        // 背景模糊布局（Tier 1 模糊计算管线与后景合成管线均延迟至首次使用或空闲预热再编译）。
        let blur_bindings = [
            vk::DescriptorSetLayoutBinding::default()
                .binding(0)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE | vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default()
                .binding(1)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE),
            // 透明预乘 Resolve Pass 采样 `R8_UNORM` 字形权重附件（binding 2）。
            vk::DescriptorSetLayoutBinding::default()
                .binding(2)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
        ];
        let blur_set_layout = device
            .create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&blur_bindings),
                None,
            )
            .map_err(GpuError::from)?;

        let blur_set_layouts = [blur_set_layout];
        let blur_pc_range = vk::PushConstantRange::default()
            .stage_flags(
                vk::ShaderStageFlags::COMPUTE
                    | vk::ShaderStageFlags::VERTEX
                    | vk::ShaderStageFlags::FRAGMENT,
            )
            .offset(0)
            .size(crate::data::BlurPush::SIZE.max(crate::data::BackdropCompositePush::SIZE));
        let blur_layout = device
            .create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&blur_set_layouts)
                    .push_constant_ranges(&[blur_pc_range]),
                None,
            )
            .map_err(GpuError::from)?;

        // 视频 YUV/HDR 至 RGBA8 计算转换布局（管线本体延后至 Tier 1 按需编译）。
        let video_bindings = [
            vk::DescriptorSetLayoutBinding::default()
                .binding(0)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE),
            vk::DescriptorSetLayoutBinding::default()
                .binding(1)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE),
            vk::DescriptorSetLayoutBinding::default()
                .binding(2)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE),
            vk::DescriptorSetLayoutBinding::default()
                .binding(3)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE),
        ];
        let video_set_layout = device
            .create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&video_bindings),
                None,
            )
            .map_err(GpuError::from)?;
        let video_set_layouts = [video_set_layout];
        let video_pc_range = vk::PushConstantRange::default()
            .stage_flags(vk::ShaderStageFlags::COMPUTE)
            .offset(0)
            .size(crate::video::VideoConvertPush::SIZE);
        let video_layout = device
            .create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&video_set_layouts)
                    .push_constant_ranges(&[video_pc_range]),
                None,
            )
            .map_err(GpuError::from)?;

        // Tier 0 图形管线：仅按实际颜色附件格式批量编译首帧必需的 2 条管线（`uber_normal` + `opaque_core`）。
        let (uber_normal, opaque_core, format_cache) = if let Some(fmt) = initial_format {
            let tier0 = build_tier0_graphics_pipelines(
                device,
                gpu.pipeline_cache(),
                graphics_layout,
                &graphics_shaders,
                fmt,
                false,
            )?;
            (
                tier0.uber_normal,
                tier0.opaque_core,
                FormatPipelineCache::new(fmt, tier0),
            )
        } else {
            (
                vk::Pipeline::null(),
                vk::Pipeline::null(),
                FormatPipelineCache::empty(),
            )
        };
        let tier1 = std::sync::Arc::new(Tier1PipelineRegistry::new(
            graphics_layout,
            compute_layout,
            blur_layout,
            video_layout,
            graphics_shaders,
        ));
        let uber_additive = vk::Pipeline::null();
        let uber_alpha_erase = vk::Pipeline::null();
        let backdrop_erase = vk::Pipeline::null();
        let backdrop = vk::Pipeline::null();
        let srgb_premul_resolve = vk::Pipeline::null();
        let blur_down = vk::Pipeline::null();
        let blur_up = vk::Pipeline::null();
        let backdrop_blur_down = vk::Pipeline::null();
        let backdrop_blur_up = vk::Pipeline::null();
        let video_convert = vk::Pipeline::null();

        let frame_count_for_blur = gpu.frames_in_flight().max(1);
        let initial_blur_sets_per_slot = 16usize;
        let blur_pool_capacity =
            (initial_blur_sets_per_slot * frame_count_for_blur as usize).max(128) as u32;
        let blur_pool_sizes = [
            vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(blur_pool_capacity * 2),
            vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::STORAGE_IMAGE)
                .descriptor_count(blur_pool_capacity),
        ];
        let blur_pool = device
            .create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default()
                    .max_sets(blur_pool_capacity)
                    .pool_sizes(&blur_pool_sizes),
                None,
            )
            .map_err(GpuError::from)?;
        // 按在飞帧槽位隔离模糊描述符集，且同帧内按 Pass 游标递增分配，
        // 避免在飞帧之间或同帧多模糊任务之间覆写已录制的描述符集。
        let mut blur_sets = Vec::with_capacity(frame_count_for_blur as usize);
        for _ in 0..frame_count_for_blur {
            let blur_layouts = vec![blur_set_layout; initial_blur_sets_per_slot];
            let slot_sets = device
                .allocate_descriptor_sets(
                    &vk::DescriptorSetAllocateInfo::default()
                        .descriptor_pool(blur_pool)
                        .set_layouts(&blur_layouts),
                )
                .map_err(GpuError::from)?;
            blur_sets.push(slot_sets);
        }

        // 描述符池与按在飞帧槽位分配的主描述符集
        let frame_count = gpu.frames_in_flight().max(1);
        let pool_sizes = [
            vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count((MAX_ATLAS_LAYERS + MAX_RGBA_BINDLESS_SLOTS) * frame_count),
            vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::STORAGE_BUFFER)
                .descriptor_count(frame_count),
        ];
        let descriptor_pool = device
            .create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default()
                    .flags(vk::DescriptorPoolCreateFlags::UPDATE_AFTER_BIND)
                    .max_sets(frame_count)
                    .pool_sizes(&pool_sizes),
                None,
            )
            .map_err(GpuError::from)?;
        let layouts = vec![set_layout; frame_count as usize];
        let sets = device
            .allocate_descriptor_sets(
                &vk::DescriptorSetAllocateInfo::default()
                    .descriptor_pool(descriptor_pool)
                    .set_layouts(&layouts),
            )
            .map_err(GpuError::from)?;

        // 采样器矩阵（Linear/Nearest × ClampToEdge/Repeat/MirroredRepeat）与占位纹理
        let create_tex_sampler = |filter: ExternalTextureFilter,
                                  address: TextureAddressMode|
         -> Result<vk::Sampler, GpuError> {
            let vk_f = filter.vk_filter();
            let vk_m = filter.vk_mipmap_mode();
            let vk_a = address.vk_address_mode();
            device
                .create_sampler(
                    &vk::SamplerCreateInfo::default()
                        .mag_filter(vk_f)
                        .min_filter(vk_f)
                        .mipmap_mode(vk_m)
                        .address_mode_u(vk_a)
                        .address_mode_v(vk_a)
                        .address_mode_w(vk_a)
                        .max_lod(16.0),
                    None,
                )
                .map_err(GpuError::from)
        };
        let sampler = create_tex_sampler(
            ExternalTextureFilter::Linear,
            TextureAddressMode::ClampToEdge,
        )?;
        let sampler_nearest = create_tex_sampler(
            ExternalTextureFilter::Nearest,
            TextureAddressMode::ClampToEdge,
        )?;
        let sampler_linear_repeat =
            create_tex_sampler(ExternalTextureFilter::Linear, TextureAddressMode::Repeat)?;
        let sampler_nearest_repeat =
            create_tex_sampler(ExternalTextureFilter::Nearest, TextureAddressMode::Repeat)?;
        let sampler_linear_mirrored_repeat = create_tex_sampler(
            ExternalTextureFilter::Linear,
            TextureAddressMode::MirroredRepeat,
        )?;
        let sampler_nearest_mirrored_repeat = create_tex_sampler(
            ExternalTextureFilter::Nearest,
            TextureAddressMode::MirroredRepeat,
        )?;

        let (dummy_r8, dummy_rgba) = create_dummy_textures_batched(gpu, batch)?;

        let pipelines = Self {
            graphics_layout,
            compute_layout,
            set_layout,
            descriptor_pool,
            sets,
            uber_normal,
            uber_additive,
            uber_alpha_erase,
            opaque_core,
            compute,
            blur_set_layout,
            blur_layout,
            blur_pool,
            extra_blur_pools: Vec::new(),
            blur_sets,
            active_blur_pool: None,
            blur_down,
            blur_up,
            backdrop_blur_down,
            backdrop_blur_up,
            backdrop_erase,
            backdrop,
            srgb_premul_resolve,
            video_set_layout,
            video_layout,
            video_convert,
            graphics_shaders,
            format_cache,
            tier0_mrt_cache: std::collections::HashMap::new(),
            tier1,
            sampler,
            sampler_nearest,
            sampler_linear_repeat,
            sampler_nearest_repeat,
            sampler_linear_mirrored_repeat,
            sampler_nearest_mirrored_repeat,
            dummy_r8,
            dummy_rgba,
            atlases: None,
            synced_atlas_generation: 0,
            diagnostic: std::sync::Mutex::new(None),
            exploded: std::sync::Mutex::new(ExplodedPipelineCache::default()),
        };
        pipelines.bind_dummy_atlases(gpu)?;

        Ok(pipelines)
    }

    fn bind_dummy_atlases(&self, gpu: &Gpu) -> Result<(), GpuError> {
        let image_infos: Vec<vk::DescriptorImageInfo> = (0..MAX_ATLAS_LAYERS)
            .map(|_| {
                vk::DescriptorImageInfo::default()
                    .sampler(self.sampler)
                    .image_view(self.dummy_r8.view)
                    .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
            })
            .collect();
        let rgba_infos: Vec<vk::DescriptorImageInfo> = (0..MAX_RGBA_BINDLESS_SLOTS)
            .map(|_| {
                vk::DescriptorImageInfo::default()
                    .sampler(self.sampler)
                    .image_view(self.dummy_rgba.view)
                    .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
            })
            .collect();
        let mut writes = Vec::with_capacity(self.sets.len() * 2);
        for &set in &self.sets {
            writes.push(
                vk::WriteDescriptorSet::default()
                    .dst_set(set)
                    .dst_binding(0)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(&image_infos),
            );
            writes.push(
                vk::WriteDescriptorSet::default()
                    .dst_set(set)
                    .dst_binding(1)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(&rgba_infos),
            );
        }
        // SAFETY: 所有描述符均属于 `self.sets` 且占位图像均处于存活状态。
        unsafe { gpu.device.update_descriptor_sets(&writes, &[]) };
        Ok(())
    }

    /// 返回指定在飞帧槽位对应的主描述符集（按槽位总数回环）。
    #[must_use]
    pub fn set_for_frame(&self, frame_slot: usize) -> vk::DescriptorSet {
        self.sets[frame_slot % self.sets.len()]
    }

    /// 将 `atlases` 中当前已分配的 R8/RGBA8 页写入所有主描述符集的 binding 0/1，
    /// 未分配页槽位保持指向 1×1 占位纹理。
    fn write_atlas_descriptors(&self, gpu: &Gpu, atlases: &crate::atlas::AtlasSet) {
        let r8: Vec<vk::DescriptorImageInfo> = (0..MAX_ATLAS_LAYERS)
            .map(|layer| {
                vk::DescriptorImageInfo::default()
                    .sampler(self.sampler)
                    .image_view(atlases.r8.layer_view(layer).unwrap_or(self.dummy_r8.view))
                    .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
            })
            .collect();
        // 仅重写内部图集页对应的槽位：`EXTERNAL_TEXTURE_BASE` 及以上槽位归调用方所有，
        // 可能已指向已注册的外部纹理。
        debug_assert!(
            atlases.rgba.layers() <= EXTERNAL_TEXTURE_BASE,
            "the RGBA atlas grew past its {} bindless pages",
            EXTERNAL_TEXTURE_BASE
        );
        let rgba: Vec<vk::DescriptorImageInfo> = (0..EXTERNAL_TEXTURE_BASE)
            .map(|layer| {
                vk::DescriptorImageInfo::default()
                    .sampler(self.sampler)
                    .image_view(
                        atlases
                            .rgba
                            .layer_view(layer)
                            .unwrap_or(self.dummy_rgba.view),
                    )
                    .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
            })
            .collect();
        let mut writes = Vec::with_capacity(self.sets.len() * 2);
        for &set in &self.sets {
            writes.push(
                vk::WriteDescriptorSet::default()
                    .dst_set(set)
                    .dst_binding(0)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(&r8),
            );
            writes.push(
                vk::WriteDescriptorSet::default()
                    .dst_set(set)
                    .dst_binding(1)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(&rgba),
            );
        }
        // SAFETY: 所有描述符均属于 `self.sets`，且 binding 0/1 已启用 `UPDATE_AFTER_BIND`；
        // 只要持有 `Arc<AtlasSet>`，对应已分配页的图像视图即保持存活。
        unsafe { gpu.device.update_descriptor_sets(&writes, &[]) };
    }

    /// 安装真实图集并重绑 Bindless 描述符槽位。
    ///
    /// 调用此方法前，所有槽位均指向 1x1 占位纹理；调用后，binding 0/1 的第 `n` 个
    /// 槽位分别指向 `R8`/`RGBA8` 图集的第 `n` 层（尚未按需分配的层继续指向占位纹理）。
    ///
    /// # Errors
    /// 透传 Vulkan 调用错误。
    pub fn install_atlases(
        &mut self,
        gpu: &Gpu,
        atlases: std::sync::Arc<crate::atlas::AtlasSet>,
    ) -> Result<(), GpuError> {
        let generation = atlases.binding_generation();
        self.write_atlas_descriptors(gpu, &atlases);
        self.synced_atlas_generation = generation;
        self.atlases = Some(atlases);
        Ok(())
    }

    /// 若已安装图集按需新分配了页，则刷新主描述符集的 binding 0/1 绑定。
    ///
    /// 返回本次调用是否实际触发了描述符刷新。
    pub fn sync_atlas_bindings(&mut self, gpu: &Gpu) -> bool {
        let Some(atlases) = self.atlases.as_ref() else {
            return false;
        };
        let generation = atlases.binding_generation();
        if generation == self.synced_atlas_generation {
            return false;
        }
        self.write_atlas_descriptors(gpu, atlases);
        self.synced_atlas_generation = generation;
        true
    }

    /// 返回主描述符集当前已同步的图集绑定代次（仅限单元测试断言）。
    #[cfg(test)]
    pub(crate) const fn synced_atlas_generation(&self) -> u64 {
        self.synced_atlas_generation
    }

    /// 将指定外部 Bindless 槽位指向调用方持有的纹理。
    ///
    /// `slot` 必须来自 [`ExternalTextureSlots::allocate`]。调用方保留句柄所有权，
    /// 并须在槽位释放前保证纹理视图与采样器存活。
    ///
    /// # Errors
    /// 当 `slot` 不属于外部槽位范围时返回 [`GpuError::InvalidArgument`]。
    /// 按过滤模式与 UV 寻址模式选取对应的预创建 Vulkan 采样器句柄。
    #[inline]
    #[must_use]
    pub const fn sampler_for(
        &self,
        filter: ExternalTextureFilter,
        address_mode: TextureAddressMode,
    ) -> vk::Sampler {
        match (filter, address_mode) {
            (ExternalTextureFilter::Nearest, TextureAddressMode::ClampToEdge) => {
                self.sampler_nearest
            }
            (ExternalTextureFilter::Nearest, TextureAddressMode::Repeat) => {
                self.sampler_nearest_repeat
            }
            (ExternalTextureFilter::Nearest, TextureAddressMode::MirroredRepeat) => {
                self.sampler_nearest_mirrored_repeat
            }
            (_, TextureAddressMode::ClampToEdge) => self.sampler,
            (_, TextureAddressMode::Repeat) => self.sampler_linear_repeat,
            (_, TextureAddressMode::MirroredRepeat) => self.sampler_linear_mirrored_repeat,
        }
    }

    pub fn bind_external_texture(
        &self,
        gpu: &Gpu,
        slot: u32,
        view: vk::ImageView,
        sampler: vk::Sampler,
    ) -> Result<(), GpuError> {
        if !ExternalTextureSlots::owns(slot) {
            return Err(GpuError::InvalidArgument(format!(
                "bindless slot {slot} is not an external texture slot \
                 ({EXTERNAL_TEXTURE_BASE}..{MAX_RGBA_BINDLESS_SLOTS})"
            )));
        }
        let info = [vk::DescriptorImageInfo::default()
            .sampler(sampler)
            .image_view(view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let writes: Vec<vk::WriteDescriptorSet> = self
            .sets
            .iter()
            .map(|&set| {
                vk::WriteDescriptorSet::default()
                    .dst_set(set)
                    .dst_binding(1)
                    .dst_array_element(slot)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(&info)
            })
            .collect();
        // SAFETY: 所有描述符均属于 `self.sets`；调用方保证视图与采样器的生命周期长于槽位。
        unsafe { gpu.device.update_descriptor_sets(&writes, &[]) };
        Ok(())
    }

    /// 将已释放的外部槽位恢复为 1×1 占位纹理。
    ///
    /// # Errors
    /// 当 `slot` 不属于外部槽位范围时返回 [`GpuError::InvalidArgument`]。
    pub fn unbind_external_texture(&self, gpu: &Gpu, slot: u32) -> Result<(), GpuError> {
        if !ExternalTextureSlots::owns(slot) {
            return Err(GpuError::InvalidArgument(format!(
                "bindless slot {slot} is not an external texture slot"
            )));
        }
        self.bind_external_texture(gpu, slot, self.dummy_rgba.view, self.sampler)
    }

    /// 将所有帧槽位描述符集的已排序索引绑定指向整个缓冲区。
    ///
    /// # Safety
    /// 在任何引用该缓冲区的帧处于在飞状态期间，`buffer` 必须保持存活。
    pub unsafe fn bind_sorted_indices(&self, gpu: &Gpu, buffer: &crate::device::Buffer) {
        for slot in 0..self.sets.len() {
            self.bind_sorted_indices_range(gpu, slot, buffer, 0, vk::WHOLE_SIZE);
        }
    }

    /// 将指定帧槽位描述符集的已排序索引绑定指向缓冲区中的对齐切片 `(offset, range)`。
    ///
    /// 各在飞帧绑定各自独立的描述符集，无需动态偏移即可严格隔离跨帧切片访问。
    ///
    /// # Safety
    /// 在任何引用该缓冲区的帧处于在飞状态期间，`buffer` 必须保持存活；
    /// `offset` 必须满足设备的 `minStorageBufferOffsetAlignment` 对齐要求。
    pub unsafe fn bind_sorted_indices_range(
        &self,
        gpu: &Gpu,
        slot: usize,
        buffer: &crate::device::Buffer,
        offset: u64,
        range: u64,
    ) {
        let info = [vk::DescriptorBufferInfo::default()
            .buffer(buffer.raw)
            .offset(offset)
            .range(range)];
        let write = vk::WriteDescriptorSet::default()
            .dst_set(self.set_for_frame(slot))
            .dst_binding(2)
            .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
            .buffer_info(&info);
        gpu.device.update_descriptor_sets(&[write], &[]);
    }

    /// 确保指定帧槽位的第 `index` 个模糊描述符集已分配并返回其句柄。
    pub fn ensure_blur_set(
        &mut self,
        gpu: &Gpu,
        frame_slot: usize,
        index: usize,
    ) -> Result<vk::DescriptorSet, GpuError> {
        let slot = frame_slot % self.blur_sets.len().max(1);
        while self.blur_sets[slot].len() <= index {
            let pool = match self.active_blur_pool {
                Some(idx) => self.extra_blur_pools[idx],
                None => self.blur_pool,
            };
            let alloc = unsafe {
                gpu.device.allocate_descriptor_sets(
                    &vk::DescriptorSetAllocateInfo::default()
                        .descriptor_pool(pool)
                        .set_layouts(core::slice::from_ref(&self.blur_set_layout)),
                )
            };
            match alloc {
                Ok(sets) => {
                    self.blur_sets[slot].push(sets[0]);
                }
                Err(vk::Result::ERROR_OUT_OF_POOL_MEMORY | vk::Result::ERROR_FRAGMENTED_POOL) => {
                    let cap = 256u32;
                    let sizes = [
                        vk::DescriptorPoolSize::default()
                            .ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                            .descriptor_count(cap * 2),
                        vk::DescriptorPoolSize::default()
                            .ty(vk::DescriptorType::STORAGE_IMAGE)
                            .descriptor_count(cap),
                    ];
                    let extra = unsafe {
                        gpu.device.create_descriptor_pool(
                            &vk::DescriptorPoolCreateInfo::default()
                                .max_sets(cap)
                                .pool_sizes(&sizes),
                            None,
                        )
                    }
                    .map_err(GpuError::from)?;
                    let extra_idx = self.extra_blur_pools.len();
                    self.extra_blur_pools.push(extra);
                    self.active_blur_pool = Some(extra_idx);
                    let sets = unsafe {
                        gpu.device.allocate_descriptor_sets(
                            &vk::DescriptorSetAllocateInfo::default()
                                .descriptor_pool(extra)
                                .set_layouts(core::slice::from_ref(&self.blur_set_layout)),
                        )
                    }
                    .map_err(GpuError::from)?;
                    self.blur_sets[slot].push(sets[0]);
                }
                Err(err) => return Err(GpuError::from(err)),
            }
        }
        Ok(self.blur_sets[slot][index])
    }

    /// 将一个预分配的模糊描述符集绑定到指定源/目标图像对。
    ///
    /// 渲染器仅在任一图像视图变化时调用此方法，因此稳态帧完全不执行描述符写入。
    ///
    /// # Safety
    /// 该描述符集当前不得被任何在飞帧使用。
    pub unsafe fn update_blur_set(
        &self,
        gpu: &Gpu,
        frame_slot: usize,
        index: usize,
        source_view: vk::ImageView,
        source_layout: vk::ImageLayout,
        dest_view: vk::ImageView,
    ) {
        let source = vk::DescriptorImageInfo::default()
            .sampler(self.sampler)
            .image_view(source_view)
            .image_layout(source_layout);
        let dest = vk::DescriptorImageInfo::default()
            .image_view(dest_view)
            .image_layout(vk::ImageLayout::GENERAL);
        let slot = frame_slot % self.blur_sets.len().max(1);
        let set = self.blur_sets[slot][index];
        let writes = [
            vk::WriteDescriptorSet::default()
                .dst_set(set)
                .dst_binding(0)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .image_info(core::slice::from_ref(&source)),
            vk::WriteDescriptorSet::default()
                .dst_set(set)
                .dst_binding(1)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(core::slice::from_ref(&dest)),
        ];
        gpu.device.update_descriptor_sets(&writes, &[]);
    }

    /// 仅更新模糊描述符集的 binding 0 采样器图像，供全屏只读片元 Pass（如 sRGB-Premul Resolve）使用。
    ///
    /// # Safety
    /// 该描述符集当前不得被任何在飞帧使用。
    pub unsafe fn update_blur_source_only(
        &self,
        gpu: &Gpu,
        frame_slot: usize,
        index: usize,
        source_view: vk::ImageView,
        source_layout: vk::ImageLayout,
    ) {
        let source = vk::DescriptorImageInfo::default()
            .sampler(self.sampler_nearest)
            .image_view(source_view)
            .image_layout(source_layout);
        let slot = frame_slot % self.blur_sets.len().max(1);
        let set = self.blur_sets[slot][index];
        let write = vk::WriteDescriptorSet::default()
            .dst_set(set)
            .dst_binding(0)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .image_info(core::slice::from_ref(&source));
        gpu.device
            .update_descriptor_sets(core::slice::from_ref(&write), &[]);
    }

    /// 更新透明预乘 Resolve Pass 的双采样器描述符集（binding 0 颜色缓冲 + binding 2 `R8_UNORM` 字形权重缓冲）。
    ///
    /// # Safety
    /// 该描述符集当前不得被任何在飞帧使用。
    pub unsafe fn update_srgb_premul_resolve_set(
        &self,
        gpu: &Gpu,
        frame_slot: usize,
        index: usize,
        source_view: vk::ImageView,
        glyph_weight_view: vk::ImageView,
    ) {
        let source = vk::DescriptorImageInfo::default()
            .sampler(self.sampler_nearest)
            .image_view(source_view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
        let glyph_w = vk::DescriptorImageInfo::default()
            .sampler(self.sampler_nearest)
            .image_view(glyph_weight_view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
        let slot = frame_slot % self.blur_sets.len().max(1);
        let set = self.blur_sets[slot][index];
        let writes = [
            vk::WriteDescriptorSet::default()
                .dst_set(set)
                .dst_binding(0)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .image_info(core::slice::from_ref(&source)),
            vk::WriteDescriptorSet::default()
                .dst_set(set)
                .dst_binding(2)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .image_info(core::slice::from_ref(&glyph_w)),
        ];
        gpu.device.update_descriptor_sets(&writes, &[]);
    }

    /// 按需懒编译 4 条模糊计算管线（`blur_down`、`blur_up`、`backdrop_blur_down`、`backdrop_blur_up`）
    /// 并同步更新对应公开字段句柄。
    ///
    /// # Errors
    /// 透传 Vulkan 管线编译错误。
    pub fn ensure_blur_pipelines(&mut self, gpu: &Gpu) -> Result<[vk::Pipeline; 4], GpuError> {
        let pipes = self.tier1.ensure_blur(gpu)?;
        self.blur_down = pipes[0];
        self.blur_up = pipes[1];
        self.backdrop_blur_down = pipes[2];
        self.backdrop_blur_up = pipes[3];
        Ok(pipes)
    }

    /// 按需懒编译视频转换计算管线（`video_convert.comp`）并同步更新公开字段句柄。
    ///
    /// # Errors
    /// 透传 Vulkan 管线编译错误。
    pub fn ensure_video_pipeline(&mut self, gpu: &Gpu) -> Result<vk::Pipeline, GpuError> {
        let pipe = self.tier1.ensure_video_convert(gpu)?;
        self.video_convert = pipe;
        Ok(pipe)
    }

    /// 线程安全按需懒编译 `MtsdfPack` 计算管线（供 [`crate::sdf::SdfPipeline`] 复用）。
    ///
    /// # Errors
    /// 透传 Vulkan 管线编译错误。
    pub fn ensure_mtsdf_pack_pipeline(&self, gpu: &Gpu) -> Result<vk::Pipeline, GpuError> {
        self.tier1.ensure_mtsdf_pack(gpu)
    }

    /// 仅确保指定颜色附件格式的 Tier 0 最小图形管线集（`uber_normal` + `opaque_core`）已编译。
    ///
    /// 若该格式的 Tier 1 管线此前已预热，则一并填入返回结构；否则 Tier 1 字段保持 `vk::Pipeline::null()`，
    /// 避免首帧为未使用的混合模式或后景合成付出编译开销。
    ///
    /// # Errors
    /// 透传 Vulkan 管线编译错误。
    pub fn graphics_tier0_for_format(
        &mut self,
        gpu: &Gpu,
        format: vk::Format,
    ) -> Result<GraphicsPipelineSet, GpuError> {
        self.graphics_tier0_for_target(gpu, format, false)
    }

    /// 按颜色附件格式与 MRT 字形权重状态确保 Tier 0 图形管线集（`uber_normal` + `opaque_core`）已编译。
    ///
    /// # Errors
    /// 透传 Vulkan 管线编译错误。
    pub(crate) fn graphics_tier0_for_target(
        &mut self,
        gpu: &Gpu,
        format: vk::Format,
        has_glyph_weight: bool,
    ) -> Result<GraphicsPipelineSet, GpuError> {
        let graphics_layout = self.graphics_layout;
        let shaders = &self.graphics_shaders;
        let cache = gpu.pipeline_cache();
        let tier0 = if has_glyph_weight {
            if let Some(&cached) = self.tier0_mrt_cache.get(&format) {
                cached
            } else {
                // SAFETY: 布局、着色器模块与管线缓存均存活且在 `destroy` 前有效。
                let built = unsafe {
                    build_tier0_graphics_pipelines(
                        &gpu.device,
                        cache,
                        graphics_layout,
                        shaders,
                        format,
                        true,
                    )?
                };
                self.tier0_mrt_cache.insert(format, built);
                built
            }
        } else {
            let was_empty = self.format_cache.default_set().is_none();
            let built = self.format_cache.get_or_try_insert_with(format, |fmt| {
                // SAFETY: 布局、着色器模块与管线缓存均存活且在 `destroy` 前有效。
                unsafe {
                    build_tier0_graphics_pipelines(
                        &gpu.device,
                        cache,
                        graphics_layout,
                        shaders,
                        fmt,
                        false,
                    )
                }
            })?;
            if was_empty {
                self.uber_normal = built.uber_normal;
                self.opaque_core = built.opaque_core;
            }
            built
        };
        let tier1 = self.tier1.get_tier1_graphics(format, has_glyph_weight);
        Ok(GraphicsPipelineSet {
            uber_normal: tier0.uber_normal,
            uber_additive: tier1.map_or(vk::Pipeline::null(), |t| t.uber_additive),
            uber_alpha_erase: tier1.map_or(vk::Pipeline::null(), |t| t.uber_alpha_erase),
            opaque_core: tier0.opaque_core,
            backdrop_erase: tier1.map_or(vk::Pipeline::null(), |t| t.backdrop_erase),
            backdrop: tier1.map_or(vk::Pipeline::null(), |t| t.backdrop),
            srgb_premul_resolve: tier1.map_or(vk::Pipeline::null(), |t| t.srgb_premul_resolve),
        })
    }

    /// 确保指定颜色附件格式的完整 6 条图形管线（Tier 0 + Tier 1）均已编译。
    ///
    /// # Errors
    /// 透传 Vulkan 管线编译错误。
    pub fn ensure_tier1_graphics_for_format(
        &mut self,
        gpu: &Gpu,
        format: vk::Format,
    ) -> Result<GraphicsPipelineSet, GpuError> {
        self.ensure_tier1_graphics_for_target(gpu, format, false)
    }

    /// 按颜色附件格式、MRT 字形权重状态与槽位掩码懒编译指定的 Tier 1 图形管线。
    ///
    /// # Errors
    /// 透传 Vulkan 管线编译错误。
    pub(crate) fn ensure_tier1_graphics_slots_for_target(
        &mut self,
        gpu: &Gpu,
        format: vk::Format,
        has_glyph_weight: bool,
        slot_mask: u8,
    ) -> Result<GraphicsPipelineSet, GpuError> {
        let mut set = self.graphics_tier0_for_target(gpu, format, has_glyph_weight)?;
        let tier1 =
            self.tier1
                .ensure_tier1_graphics_slots(gpu, format, has_glyph_weight, slot_mask)?;
        set.uber_additive = tier1.uber_additive;
        set.uber_alpha_erase = tier1.uber_alpha_erase;
        set.backdrop_erase = tier1.backdrop_erase;
        set.backdrop = tier1.backdrop;
        set.srgb_premul_resolve = tier1.srgb_premul_resolve;
        if !has_glyph_weight && format == self.format_cache.default_format() {
            self.uber_additive = tier1.uber_additive;
            self.uber_alpha_erase = tier1.uber_alpha_erase;
            self.backdrop_erase = tier1.backdrop_erase;
            self.backdrop = tier1.backdrop;
            self.srgb_premul_resolve = tier1.srgb_premul_resolve;
        }
        Ok(set)
    }

    /// 仅确保指定目标的 `srgb_premul_resolve` Tier 1 图形管线已编译并返回其句柄。
    ///
    /// # Errors
    /// 透传 Vulkan 管线编译错误。
    pub(crate) fn ensure_srgb_premul_resolve_for_target(
        &mut self,
        gpu: &Gpu,
        format: vk::Format,
        has_glyph_weight: bool,
    ) -> Result<vk::Pipeline, GpuError> {
        let tier1 = self.tier1.ensure_tier1_graphics_slots(
            gpu,
            format,
            has_glyph_weight,
            TIER1_SLOT_SRGB_PREMUL_RESOLVE,
        )?;
        if !has_glyph_weight && format == self.format_cache.default_format() {
            self.srgb_premul_resolve = tier1.srgb_premul_resolve;
        }
        Ok(tier1.srgb_premul_resolve)
    }

    /// 按颜色附件格式与 MRT 字形权重状态确保完整图形管线（Tier 0 + Tier 1）均已编译。
    ///
    /// # Errors
    /// 透传 Vulkan 管线编译错误。
    pub(crate) fn ensure_tier1_graphics_for_target(
        &mut self,
        gpu: &Gpu,
        format: vk::Format,
        has_glyph_weight: bool,
    ) -> Result<GraphicsPipelineSet, GpuError> {
        self.ensure_tier1_graphics_slots_for_target(gpu, format, has_glyph_weight, TIER1_SLOT_ALL)
    }

    /// 返回指定颜色附件格式对应的完整 6 条图形管线集合（Tier 0 + Tier 1）。
    ///
    /// 首帧常规渲染请优先调用 [`Self::graphics_tier0_for_format`] 以跳过未使用的 Tier 1 编译；
    /// 本方法保留完整契约以兼容外部调用方与后景/边缘擦除路径。
    ///
    /// # Errors
    /// 透传 Vulkan 管线编译错误。
    pub fn graphics_for_format(
        &mut self,
        gpu: &Gpu,
        format: vk::Format,
    ) -> Result<GraphicsPipelineSet, GpuError> {
        self.ensure_tier1_graphics_for_format(gpu, format)
    }

    /// 线程安全的 Tier 1 管线空闲预热入口（供 First Present 之后触发）。
    ///
    /// 使用共享 `VkPipelineCache` 预热模糊（4 条）、视频转换、`MtsdfPack` 与指定格式的
    /// 非首帧图形管线，与主线程按需编译并发执行时绝不重复编译，并在完成后原子持久化管线缓存。
    ///
    /// # Errors
    /// 透传 Vulkan 管线编译错误。
    pub fn warmup_tier1_pipelines(
        &self,
        gpu: &Gpu,
        color_format: vk::Format,
    ) -> Result<(), GpuError> {
        self.tier1.warmup_all(gpu, color_format)
    }

    /// 构造可跨线程发送到后台空闲线程执行的 [`Tier1WarmupHandle`]。
    #[must_use]
    pub fn tier1_warmup_handle(
        &self,
        gpu: std::sync::Arc<Gpu>,
        color_format: vk::Format,
    ) -> Tier1WarmupHandle {
        Tier1WarmupHandle {
            gpu,
            registry: std::sync::Arc::clone(&self.tier1),
            color_format,
        }
    }

    /// 返回 4 条模糊计算管线是否已编译。
    #[must_use]
    pub fn is_tier1_blur_compiled(&self) -> bool {
        self.tier1
            .blur
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .value
            .is_some()
    }

    /// 返回视频转换计算管线是否已编译。
    #[must_use]
    pub fn is_tier1_video_compiled(&self) -> bool {
        self.tier1
            .video_convert
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .value
            .is_some()
    }

    /// 返回 `MtsdfPack` 计算管线是否已编译。
    #[must_use]
    pub fn is_tier1_mtsdf_pack_compiled(&self) -> bool {
        self.tier1
            .mtsdf_pack
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .value
            .is_some()
    }

    /// 返回指定格式的 Tier 1 图形管线组是否已全部编译。
    #[must_use]
    pub fn is_tier1_graphics_compiled(&self, format: vk::Format) -> bool {
        self.tier1
            .get_tier1_graphics(format, false)
            .is_some_and(|t| t.missing_mask(TIER1_SLOT_ALL) == 0)
    }

    /// 返回累计执行的 Tier 1 管线组实际编译次数（用于并发去重测试断言）。
    #[must_use]
    pub fn tier1_compile_count(&self) -> u32 {
        self.tier1
            .compile_count
            .load(std::sync::atomic::Ordering::Acquire)
    }

    /// 诊断视图管线是否已触发过懒编译（常规启动与 `Normal` 模式应始终为 `false`）。
    #[must_use]
    pub fn is_diagnostic_compiled(&self) -> bool {
        let guard = self.diagnostic.lock().unwrap_or_else(|e| e.into_inner());
        guard.is_some()
    }

    /// 懒编译并获取指定颜色附件格式的 4 条诊断图形管线（`Overdraw`/`Wireframe`/`ClipBounds`/`OpaqueCore`）。
    ///
    /// # Errors
    /// 透传 Vulkan 着色器模块或管线编译错误。
    pub fn ensure_diagnostic_pipelines(
        &self,
        gpu: &Gpu,
        format: vk::Format,
    ) -> Result<crate::diagnostic_pipelines::DiagnosticPipelineSet, GpuError> {
        self.ensure_diagnostic_pipelines_for_target(gpu, format, false)
    }

    /// 懒编译并获取指定颜色附件格式与 MRT 字形权重状态的 4 条诊断图形管线。
    ///
    /// # Errors
    /// 透传 Vulkan 着色器模块或管线编译错误。
    pub(crate) fn ensure_diagnostic_pipelines_for_target(
        &self,
        gpu: &Gpu,
        format: vk::Format,
        has_glyph_weight: bool,
    ) -> Result<crate::diagnostic_pipelines::DiagnosticPipelineSet, GpuError> {
        let mut guard = self.diagnostic.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(diag) = guard.as_mut() {
            return diag.ensure_for_target(gpu, self.graphics_layout, format, has_glyph_weight);
        }
        let mut diag = crate::diagnostic_pipelines::DiagnosticPipelines::new(
            gpu,
            self.graphics_layout,
            if has_glyph_weight { None } else { Some(format) },
        )?;
        let set = diag.ensure_for_target(gpu, self.graphics_layout, format, has_glyph_weight)?;
        *guard = Some(diag);
        Ok(set)
    }

    /// 已懒缓存的非默认颜色格式管线变体数量。
    #[must_use]
    pub fn cached_format_variant_count(&self) -> usize {
        self.format_cache.variant_count()
    }

    /// 按需懒编译并返回指定颜色附件格式的爆炸视图 3D 管线集。
    ///
    /// 关闭爆炸视图时绝不调用本方法，从而在常规 2D 热路径保持零编译开销。
    ///
    /// # Errors
    /// 透传着色器解码或 Vulkan 管线编译错误。
    pub fn ensure_exploded_pipelines(
        &self,
        gpu: &Gpu,
        color_format: vk::Format,
    ) -> Result<ExplodedPipelineSet, GpuError> {
        self.ensure_exploded_pipelines_for_target(gpu, color_format, false)
    }

    /// 按颜色附件格式与 MRT 字形权重状态按需懒编译爆炸视图 3D 管线集。
    ///
    /// # Errors
    /// 透传着色器解码或 Vulkan 管线编译错误。
    pub(crate) fn ensure_exploded_pipelines_for_target(
        &self,
        gpu: &Gpu,
        color_format: vk::Format,
        has_glyph_weight: bool,
    ) -> Result<ExplodedPipelineSet, GpuError> {
        let mut guard = self.exploded.lock().unwrap_or_else(|e| e.into_inner());
        let device = &gpu.device;
        let cache = gpu.pipeline_cache();

        if guard.cull_exploded == vk::Pipeline::null() {
            let cull_mod = shader_module(gpu, shader::cull_exploded())?;
            let indirect_mod = shader_module(gpu, shader::indirect_single())?;
            let infos = [
                vk::ComputePipelineCreateInfo::default()
                    .stage(
                        vk::PipelineShaderStageCreateInfo::default()
                            .stage(vk::ShaderStageFlags::COMPUTE)
                            .module(cull_mod)
                            .name(c"main"),
                    )
                    .layout(self.compute_layout),
                vk::ComputePipelineCreateInfo::default()
                    .stage(
                        vk::PipelineShaderStageCreateInfo::default()
                            .stage(vk::ShaderStageFlags::COMPUTE)
                            .module(indirect_mod)
                            .name(c"main"),
                    )
                    .layout(self.compute_layout),
            ];
            // SAFETY: 着色器模块、计算布局与管线缓存均有效，编译完成后立即销毁临时着色器模块。
            let built = unsafe {
                let res = device
                    .create_compute_pipelines(cache, &infos, None)
                    .map_err(|(_, e)| GpuError::from(e));
                device.destroy_shader_module(cull_mod, None);
                device.destroy_shader_module(indirect_mod, None);
                res
            }?;
            guard.cull_exploded = built[0];
            guard.indirect_single = built[1];
        }

        let key = (color_format, has_glyph_weight);
        if let Some(&(_, pipe)) = guard.by_format.iter().find(|(k, _)| *k == key) {
            return Ok(ExplodedPipelineSet {
                exploded_uber: pipe,
                cull_exploded: guard.cull_exploded,
                indirect_single: guard.indirect_single,
            });
        }

        if guard.exploded_vert == vk::ShaderModule::null() {
            guard.exploded_vert = shader_module(gpu, shader::exploded_uber_vert())?;
        }
        if guard.exploded_frag == vk::ShaderModule::null() {
            guard.exploded_frag = shader_module(gpu, shader::exploded_uber_frag())?;
        }

        // SAFETY: 着色器模块、图形布局与管线缓存均有效。
        let exploded_uber = unsafe {
            build_exploded_graphics_pipeline(
                device,
                cache,
                self.graphics_layout,
                guard.exploded_vert,
                guard.exploded_frag,
                color_format,
                has_glyph_weight,
            )?
        };
        guard.by_format.push((key, exploded_uber));
        Ok(ExplodedPipelineSet {
            exploded_uber,
            cull_exploded: guard.cull_exploded,
            indirect_single: guard.indirect_single,
        })
    }

    /// 返回爆炸视图 3D 懒编译管线是否已触发编译（用于关闭态零编译契约验证）。
    #[must_use]
    pub fn is_exploded_pipelines_compiled(&self) -> bool {
        self.exploded
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_compiled()
    }

    /// # Safety
    /// 设备必须处于空闲状态。
    pub unsafe fn destroy(&self, gpu: &Gpu) {
        let device = &gpu.device;
        // 先持锁关闭并销毁所有 Tier 1 管线与懒编译诊断管线，保证销毁顺序安全。
        self.tier1.destroy(device);
        {
            let mut guard = self.diagnostic.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(mut diag) = guard.take() {
                diag.destroy(device);
            }
        }
        self.exploded
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .destroy(device);
        if let Some(default_set) = self.format_cache.default_set() {
            if default_set.uber_normal != vk::Pipeline::null() {
                device.destroy_pipeline(default_set.uber_normal, None);
            }
            if default_set.opaque_core != vk::Pipeline::null() {
                device.destroy_pipeline(default_set.opaque_core, None);
            }
        }
        for (_, variant) in self.format_cache.variants() {
            if variant.uber_normal != vk::Pipeline::null() {
                device.destroy_pipeline(variant.uber_normal, None);
            }
            if variant.opaque_core != vk::Pipeline::null() {
                device.destroy_pipeline(variant.opaque_core, None);
            }
        }
        for variant in self.tier0_mrt_cache.values() {
            if variant.uber_normal != vk::Pipeline::null() {
                device.destroy_pipeline(variant.uber_normal, None);
            }
            if variant.opaque_core != vk::Pipeline::null() {
                device.destroy_pipeline(variant.opaque_core, None);
            }
        }
        for p in self.compute {
            if p != vk::Pipeline::null() {
                device.destroy_pipeline(p, None);
            }
        }
        device.destroy_pipeline_layout(self.video_layout, None);
        device.destroy_descriptor_set_layout(self.video_set_layout, None);
        device.destroy_shader_module(self.graphics_shaders.uber_vert, None);
        device.destroy_shader_module(self.graphics_shaders.uber_frag, None);
        device.destroy_shader_module(self.graphics_shaders.opaque_core_vert, None);
        device.destroy_shader_module(self.graphics_shaders.opaque_core_frag, None);
        device.destroy_shader_module(self.graphics_shaders.backdrop_vert, None);
        device.destroy_shader_module(self.graphics_shaders.backdrop_frag, None);
        device.destroy_shader_module(self.graphics_shaders.srgb_premul_resolve_frag, None);
        for &pool in &self.extra_blur_pools {
            device.destroy_descriptor_pool(pool, None);
        }
        device.destroy_descriptor_pool(self.blur_pool, None);
        device.destroy_pipeline_layout(self.blur_layout, None);
        device.destroy_descriptor_set_layout(self.blur_set_layout, None);
        device.destroy_sampler(self.sampler, None);
        device.destroy_sampler(self.sampler_nearest, None);
        device.destroy_sampler(self.sampler_linear_repeat, None);
        device.destroy_sampler(self.sampler_nearest_repeat, None);
        device.destroy_sampler(self.sampler_linear_mirrored_repeat, None);
        device.destroy_sampler(self.sampler_nearest_mirrored_repeat, None);
        for tex in [&self.dummy_r8, &self.dummy_rgba] {
            device.destroy_image_view(tex.view, None);
            device.destroy_image(tex.image, None);
            device.free_memory(tex.memory, None);
        }
        device.destroy_descriptor_pool(self.descriptor_pool, None);
        device.destroy_pipeline_layout(self.graphics_layout, None);
        device.destroy_pipeline_layout(self.compute_layout, None);
        device.destroy_descriptor_set_layout(self.set_layout, None);
    }
}

/// 构造字形权重 MRT 附件（location = 1，`R8_UNORM`）的标准混合状态：
/// `dst_w = src_w + dst_w * (1 - src_a)`，仅写入 R 通道。
fn glyph_weight_blend_state() -> vk::PipelineColorBlendAttachmentState {
    vk::PipelineColorBlendAttachmentState::default()
        .blend_enable(true)
        .src_color_blend_factor(vk::BlendFactor::ONE)
        .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
        .color_blend_op(vk::BlendOp::ADD)
        .src_alpha_blend_factor(vk::BlendFactor::ONE)
        .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
        .alpha_blend_op(vk::BlendOp::ADD)
        .color_write_mask(vk::ColorComponentFlags::R)
}

/// 构造字形权重 MRT 附件的纯衰减混合状态（用于 `backdrop_erase` 与 `uber_alpha_erase`）：
/// `dst_w = dst_w * (1 - src_a)`，仅写入 R 通道。
fn glyph_weight_erase_blend_state() -> vk::PipelineColorBlendAttachmentState {
    vk::PipelineColorBlendAttachmentState::default()
        .blend_enable(true)
        .src_color_blend_factor(vk::BlendFactor::ZERO)
        .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
        .color_blend_op(vk::BlendOp::ADD)
        .src_alpha_blend_factor(vk::BlendFactor::ZERO)
        .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
        .alpha_blend_op(vk::BlendOp::ADD)
        .color_write_mask(vk::ColorComponentFlags::R)
}

/// 构建爆炸视图真 3D 透视 `exploded_uber` 图形管线。
///
/// 关键配置：关闭硬件深度测试与写入（`depth_test_enable = false, depth_write_enable = false`），
/// 由 64 位距离+层内序 GPU 基数排序保证 360° 正反视角严格 Painter's Order 混合。
unsafe fn build_exploded_graphics_pipeline(
    device: &ash::Device,
    cache: vk::PipelineCache,
    graphics_layout: vk::PipelineLayout,
    vert: vk::ShaderModule,
    frag: vk::ShaderModule,
    color_format: vk::Format,
    has_glyph_weight: bool,
) -> Result<vk::Pipeline, GpuError> {
    let stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(vert)
            .name(c"main"),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(frag)
            .name(c"main"),
    ];
    let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
    let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::TRIANGLE_STRIP)
        .primitive_restart_enable(false);
    let viewport_state = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);
    let raster = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(vk::CullModeFlags::NONE)
        .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
        .depth_bias_enable(false)
        .line_width(1.0);
    let multisample = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(vk::SampleCountFlags::TYPE_1);
    let depth_disabled = vk::PipelineDepthStencilStateCreateInfo::default()
        .depth_test_enable(false)
        .depth_write_enable(false)
        .depth_compare_op(vk::CompareOp::ALWAYS)
        .depth_bounds_test_enable(false)
        .stencil_test_enable(false);
    let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);
    let attachment_count = if has_glyph_weight { 2 } else { 1 };
    let color_formats = [color_format, GLYPH_WEIGHT_FORMAT];
    let mut rendering = vk::PipelineRenderingCreateInfo::default()
        .color_attachment_formats(&color_formats[..attachment_count])
        .depth_attachment_format(DEPTH_FORMAT);
    let alpha_blend = [
        vk::PipelineColorBlendAttachmentState::default()
            .blend_enable(true)
            .src_color_blend_factor(vk::BlendFactor::SRC_ALPHA)
            .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .color_blend_op(vk::BlendOp::ADD)
            .src_alpha_blend_factor(vk::BlendFactor::ONE)
            .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .alpha_blend_op(vk::BlendOp::ADD)
            .color_write_mask(vk::ColorComponentFlags::RGBA),
        glyph_weight_blend_state(),
    ];
    let color_blend = vk::PipelineColorBlendStateCreateInfo::default()
        .logic_op_enable(false)
        .attachments(&alpha_blend[..attachment_count]);

    // SAFETY: 着色器模块、布局与管线缓存均有效。
    let pipelines = unsafe {
        device.create_graphics_pipelines(
            cache,
            &[vk::GraphicsPipelineCreateInfo::default()
                .stages(&stages)
                .vertex_input_state(&vertex_input)
                .input_assembly_state(&input_assembly)
                .viewport_state(&viewport_state)
                .rasterization_state(&raster)
                .multisample_state(&multisample)
                .depth_stencil_state(&depth_disabled)
                .color_blend_state(&color_blend)
                .dynamic_state(&dynamic)
                .layout(graphics_layout)
                .push_next(&mut rendering)],
            None,
        )
    }
    .map_err(|(_, e)| GpuError::from(e))?;
    Ok(pipelines[0])
}

/// 针对指定颜色附件格式，单次批量构建首帧必需的 2 条 Tier 0 图形管线（`uber_normal` + `opaque_core`）。
unsafe fn build_tier0_graphics_pipelines(
    device: &ash::Device,
    cache: vk::PipelineCache,
    graphics_layout: vk::PipelineLayout,
    shaders: &GraphicsShaderModules,
    color_format: vk::Format,
    has_glyph_weight: bool,
) -> Result<Tier0GraphicsPipelines, GpuError> {
    let uber_stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(shaders.uber_vert)
            .name(c"main"),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(shaders.uber_frag)
            .name(c"main"),
    ];
    let opaque_stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(shaders.opaque_core_vert)
            .name(c"main"),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(shaders.opaque_core_frag)
            .name(c"main"),
    ];

    let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
    let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::TRIANGLE_STRIP)
        .primitive_restart_enable(false);
    let viewport_state = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);
    let raster = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(vk::CullModeFlags::NONE)
        .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
        .depth_bias_enable(false)
        .line_width(1.0);
    let multisample = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(vk::SampleCountFlags::TYPE_1);

    // 反向 Z：最近为 1.0，因此“大于等于”通过测试的片元更近。
    // 不透明预 Pass 写入深度，uber Pass 仅执行深度测试。
    let depth_test_no_write = vk::PipelineDepthStencilStateCreateInfo::default()
        .depth_test_enable(true)
        .depth_write_enable(false)
        .depth_compare_op(vk::CompareOp::GREATER_OR_EQUAL)
        .depth_bounds_test_enable(false)
        .stencil_test_enable(false);
    let depth_write = vk::PipelineDepthStencilStateCreateInfo::default()
        .depth_test_enable(true)
        .depth_write_enable(true)
        .depth_compare_op(vk::CompareOp::GREATER_OR_EQUAL)
        .depth_bounds_test_enable(false)
        .stencil_test_enable(false);

    let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);

    let attachment_count = if has_glyph_weight { 2 } else { 1 };
    let color_formats = [color_format, GLYPH_WEIGHT_FORMAT];
    let mut uber_rendering = vk::PipelineRenderingCreateInfo::default()
        .color_attachment_formats(&color_formats[..attachment_count])
        .depth_attachment_format(DEPTH_FORMAT);
    let mut depth_only_rendering = vk::PipelineRenderingCreateInfo::default()
        .color_attachment_formats(&color_formats[..attachment_count])
        .depth_attachment_format(DEPTH_FORMAT);

    let alpha_blend = [
        vk::PipelineColorBlendAttachmentState::default()
            .blend_enable(true)
            .src_color_blend_factor(vk::BlendFactor::SRC_ALPHA)
            .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .color_blend_op(vk::BlendOp::ADD)
            .src_alpha_blend_factor(vk::BlendFactor::ONE)
            .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .alpha_blend_op(vk::BlendOp::ADD)
            .color_write_mask(vk::ColorComponentFlags::RGBA),
        glyph_weight_blend_state(),
    ];
    let color_blend = vk::PipelineColorBlendStateCreateInfo::default()
        .logic_op_enable(false)
        .attachments(&alpha_blend[..attachment_count]);

    // 不透明预 Pass 仍须声明与所属动态渲染 Pass 相同的附件格式，屏蔽所有颜色/权重写入掩码以纯深度写入。
    let masked_attachments = [
        vk::PipelineColorBlendAttachmentState::default()
            .blend_enable(false)
            .color_write_mask(vk::ColorComponentFlags::empty()),
        vk::PipelineColorBlendAttachmentState::default()
            .blend_enable(false)
            .color_write_mask(vk::ColorComponentFlags::empty()),
    ];
    let no_blend = vk::PipelineColorBlendStateCreateInfo::default()
        .logic_op_enable(false)
        .attachments(&masked_attachments[..attachment_count]);

    let pipelines = device
        .create_graphics_pipelines(
            cache,
            &[
                vk::GraphicsPipelineCreateInfo::default()
                    .stages(&uber_stages)
                    .vertex_input_state(&vertex_input)
                    .input_assembly_state(&input_assembly)
                    .viewport_state(&viewport_state)
                    .rasterization_state(&raster)
                    .multisample_state(&multisample)
                    .depth_stencil_state(&depth_test_no_write)
                    .color_blend_state(&color_blend)
                    .dynamic_state(&dynamic)
                    .layout(graphics_layout)
                    .push_next(&mut uber_rendering),
                vk::GraphicsPipelineCreateInfo::default()
                    .stages(&opaque_stages)
                    .vertex_input_state(&vertex_input)
                    .input_assembly_state(&input_assembly)
                    .viewport_state(&viewport_state)
                    .rasterization_state(&raster)
                    .multisample_state(&multisample)
                    .depth_stencil_state(&depth_write)
                    .color_blend_state(&no_blend)
                    .dynamic_state(&dynamic)
                    .layout(graphics_layout)
                    .push_next(&mut depth_only_rendering),
            ],
            None,
        )
        .map_err(|(_, e)| GpuError::from(e))?;

    Ok(Tier0GraphicsPipelines {
        uber_normal: pipelines[0],
        opaque_core: pipelines[1],
    })
}

/// 针对指定颜色附件格式，按 `slot_mask` 单次批量构建缺失的 Tier 1 图形管线槽位。
#[expect(
    clippy::too_many_arguments,
    reason = "Tier 1 pipeline builder passes shader modules, layouts, format, and slot mask explicitly"
)]
unsafe fn build_tier1_graphics_pipelines(
    device: &ash::Device,
    cache: vk::PipelineCache,
    graphics_layout: vk::PipelineLayout,
    blur_layout: vk::PipelineLayout,
    shaders: &GraphicsShaderModules,
    color_format: vk::Format,
    has_glyph_weight: bool,
    slot_mask: u8,
) -> Result<Tier1GraphicsPipelines, GpuError> {
    if slot_mask & TIER1_SLOT_ALL == 0 {
        return Ok(Tier1GraphicsPipelines::empty());
    }
    let uber_stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(shaders.uber_vert)
            .name(c"main"),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(shaders.uber_frag)
            .name(c"main"),
    ];

    let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
    let strip_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::TRIANGLE_STRIP)
        .primitive_restart_enable(false);
    let tri_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
    let viewport_state = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);
    let raster = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(vk::CullModeFlags::NONE)
        .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
        .depth_bias_enable(false)
        .line_width(1.0);
    let multisample = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(vk::SampleCountFlags::TYPE_1);
    let depth_test_no_write = vk::PipelineDepthStencilStateCreateInfo::default()
        .depth_test_enable(true)
        .depth_write_enable(false)
        .depth_compare_op(vk::CompareOp::GREATER_OR_EQUAL)
        .depth_bounds_test_enable(false)
        .stencil_test_enable(false);
    let no_depth = vk::PipelineDepthStencilStateCreateInfo::default();
    let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);

    let attachment_count = if has_glyph_weight { 2 } else { 1 };
    let color_formats = [color_format, GLYPH_WEIGHT_FORMAT];
    let resolve_formats = [color_format];
    let mut additive_rendering = vk::PipelineRenderingCreateInfo::default()
        .color_attachment_formats(&color_formats[..attachment_count])
        .depth_attachment_format(DEPTH_FORMAT);
    let mut alpha_erase_rendering = vk::PipelineRenderingCreateInfo::default()
        .color_attachment_formats(&color_formats[..attachment_count])
        .depth_attachment_format(DEPTH_FORMAT);
    let mut backdrop_erase_rendering = vk::PipelineRenderingCreateInfo::default()
        .color_attachment_formats(&color_formats[..attachment_count]);
    let mut backdrop_composite_rendering = vk::PipelineRenderingCreateInfo::default()
        .color_attachment_formats(&color_formats[..attachment_count]);
    // sRGB-Premul Resolve 始终绘制至单附件外部交换链图像。
    let mut srgb_premul_resolve_rendering =
        vk::PipelineRenderingCreateInfo::default().color_attachment_formats(&resolve_formats);

    let additive_blends = [
        vk::PipelineColorBlendAttachmentState::default()
            .blend_enable(true)
            .src_color_blend_factor(vk::BlendFactor::ONE)
            .dst_color_blend_factor(vk::BlendFactor::ONE)
            .color_blend_op(vk::BlendOp::ADD)
            .src_alpha_blend_factor(vk::BlendFactor::ONE)
            .dst_alpha_blend_factor(vk::BlendFactor::ONE)
            .alpha_blend_op(vk::BlendOp::ADD)
            .color_write_mask(vk::ColorComponentFlags::RGBA),
        glyph_weight_blend_state(),
    ];
    let color_blend_additive = vk::PipelineColorBlendStateCreateInfo::default()
        .logic_op_enable(false)
        .attachments(&additive_blends[..attachment_count]);

    // 后景合成 Pass 2（`backdrop_composite`）：Pass 1 已将底层字形权重衰减/清零，
    // Pass 2 仅叠加亚克力自身非字形色彩，因此附件 1 屏蔽写掩码不污染字形权重。
    let backdrop_composite_blends = [
        additive_blends[0],
        vk::PipelineColorBlendAttachmentState::default()
            .blend_enable(false)
            .color_write_mask(vk::ColorComponentFlags::empty()),
    ];
    let color_blend_backdrop_composite = vk::PipelineColorBlendStateCreateInfo::default()
        .logic_op_enable(false)
        .attachments(&backdrop_composite_blends[..attachment_count]);

    // 边缘羽化擦除混合：保留目标 RGB，仅将目标 Alpha 与字形权重乘以 (1 - src_alpha)。
    let alpha_erase_blends = [
        vk::PipelineColorBlendAttachmentState::default()
            .blend_enable(true)
            .src_color_blend_factor(vk::BlendFactor::ZERO)
            .dst_color_blend_factor(vk::BlendFactor::ONE)
            .color_blend_op(vk::BlendOp::ADD)
            .src_alpha_blend_factor(vk::BlendFactor::ZERO)
            .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .alpha_blend_op(vk::BlendOp::ADD)
            .color_write_mask(vk::ColorComponentFlags::A),
        glyph_weight_erase_blend_state(),
    ];
    let color_blend_alpha_erase = vk::PipelineColorBlendStateCreateInfo::default()
        .logic_op_enable(false)
        .attachments(&alpha_erase_blends[..attachment_count]);

    const BACKDROP_PASS_COMPOSITE: u32 = 0;
    const BACKDROP_PASS_ERASE: u32 = 1;
    let backdrop_spec_entries = [vk::SpecializationMapEntry {
        constant_id: 0,
        offset: 0,
        size: core::mem::size_of::<u32>(),
    }];
    let erase_spec_data = BACKDROP_PASS_ERASE.to_ne_bytes();
    let composite_spec_data = BACKDROP_PASS_COMPOSITE.to_ne_bytes();
    let erase_spec_info = vk::SpecializationInfo::default()
        .map_entries(&backdrop_spec_entries)
        .data(&erase_spec_data);
    let composite_spec_info = vk::SpecializationInfo::default()
        .map_entries(&backdrop_spec_entries)
        .data(&composite_spec_data);

    let backdrop_erase_blends = [
        vk::PipelineColorBlendAttachmentState::default()
            .blend_enable(true)
            .src_color_blend_factor(vk::BlendFactor::ZERO)
            .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .color_blend_op(vk::BlendOp::ADD)
            .src_alpha_blend_factor(vk::BlendFactor::ZERO)
            .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .alpha_blend_op(vk::BlendOp::ADD)
            .color_write_mask(vk::ColorComponentFlags::RGBA),
        glyph_weight_erase_blend_state(),
    ];
    let color_blend_backdrop_erase = vk::PipelineColorBlendStateCreateInfo::default()
        .logic_op_enable(false)
        .attachments(&backdrop_erase_blends[..attachment_count]);

    let backdrop_erase_stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(shaders.backdrop_vert)
            .name(c"main"),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(shaders.backdrop_frag)
            .name(c"main")
            .specialization_info(&erase_spec_info),
    ];
    let backdrop_composite_stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(shaders.backdrop_vert)
            .name(c"main"),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(shaders.backdrop_frag)
            .name(c"main")
            .specialization_info(&composite_spec_info),
    ];
    let resolve_blends = [vk::PipelineColorBlendAttachmentState::default()
        .blend_enable(false)
        .color_write_mask(vk::ColorComponentFlags::RGBA)];
    let color_blend_resolve = vk::PipelineColorBlendStateCreateInfo::default()
        .logic_op_enable(false)
        .attachments(&resolve_blends);
    let srgb_premul_resolve_stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(shaders.backdrop_vert)
            .name(c"main"),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(shaders.srgb_premul_resolve_frag)
            .name(c"main"),
    ];

    let mut create_infos = Vec::with_capacity(5);
    let idx_additive = if slot_mask & TIER1_SLOT_UBER_ADDITIVE != 0 {
        let idx = create_infos.len();
        create_infos.push(
            vk::GraphicsPipelineCreateInfo::default()
                .stages(&uber_stages)
                .vertex_input_state(&vertex_input)
                .input_assembly_state(&strip_assembly)
                .viewport_state(&viewport_state)
                .rasterization_state(&raster)
                .multisample_state(&multisample)
                .depth_stencil_state(&depth_test_no_write)
                .color_blend_state(&color_blend_additive)
                .dynamic_state(&dynamic)
                .layout(graphics_layout)
                .push_next(&mut additive_rendering),
        );
        Some(idx)
    } else {
        None
    };
    let idx_alpha_erase = if slot_mask & TIER1_SLOT_UBER_ALPHA_ERASE != 0 {
        let idx = create_infos.len();
        create_infos.push(
            vk::GraphicsPipelineCreateInfo::default()
                .stages(&uber_stages)
                .vertex_input_state(&vertex_input)
                .input_assembly_state(&strip_assembly)
                .viewport_state(&viewport_state)
                .rasterization_state(&raster)
                .multisample_state(&multisample)
                .depth_stencil_state(&depth_test_no_write)
                .color_blend_state(&color_blend_alpha_erase)
                .dynamic_state(&dynamic)
                .layout(graphics_layout)
                .push_next(&mut alpha_erase_rendering),
        );
        Some(idx)
    } else {
        None
    };
    let idx_backdrop_pair = if slot_mask & TIER1_SLOT_BACKDROP_PAIR != 0 {
        let erase_idx = create_infos.len();
        create_infos.push(
            vk::GraphicsPipelineCreateInfo::default()
                .stages(&backdrop_erase_stages)
                .vertex_input_state(&vertex_input)
                .input_assembly_state(&tri_assembly)
                .viewport_state(&viewport_state)
                .rasterization_state(&raster)
                .multisample_state(&multisample)
                .depth_stencil_state(&no_depth)
                .color_blend_state(&color_blend_backdrop_erase)
                .dynamic_state(&dynamic)
                .layout(blur_layout)
                .push_next(&mut backdrop_erase_rendering),
        );
        let composite_idx = create_infos.len();
        create_infos.push(
            vk::GraphicsPipelineCreateInfo::default()
                .stages(&backdrop_composite_stages)
                .vertex_input_state(&vertex_input)
                .input_assembly_state(&tri_assembly)
                .viewport_state(&viewport_state)
                .rasterization_state(&raster)
                .multisample_state(&multisample)
                .depth_stencil_state(&no_depth)
                .color_blend_state(&color_blend_backdrop_composite)
                .dynamic_state(&dynamic)
                .layout(blur_layout)
                .push_next(&mut backdrop_composite_rendering),
        );
        Some((erase_idx, composite_idx))
    } else {
        None
    };
    let idx_srgb_premul_resolve = if slot_mask & TIER1_SLOT_SRGB_PREMUL_RESOLVE != 0 {
        let idx = create_infos.len();
        create_infos.push(
            vk::GraphicsPipelineCreateInfo::default()
                .stages(&srgb_premul_resolve_stages)
                .vertex_input_state(&vertex_input)
                .input_assembly_state(&tri_assembly)
                .viewport_state(&viewport_state)
                .rasterization_state(&raster)
                .multisample_state(&multisample)
                .depth_stencil_state(&no_depth)
                .color_blend_state(&color_blend_resolve)
                .dynamic_state(&dynamic)
                .layout(blur_layout)
                .push_next(&mut srgb_premul_resolve_rendering),
        );
        Some(idx)
    } else {
        None
    };

    let pipelines = device
        .create_graphics_pipelines(cache, &create_infos, None)
        .map_err(|(_, e)| GpuError::from(e))?;

    let mut out = Tier1GraphicsPipelines::empty();
    if let Some(idx) = idx_additive {
        out.uber_additive = pipelines[idx];
    }
    if let Some(idx) = idx_alpha_erase {
        out.uber_alpha_erase = pipelines[idx];
    }
    if let Some((erase_idx, composite_idx)) = idx_backdrop_pair {
        out.backdrop_erase = pipelines[erase_idx];
        out.backdrop = pipelines[composite_idx];
    }
    if let Some(idx) = idx_srgb_premul_resolve {
        out.srgb_premul_resolve = pipelines[idx];
    }
    Ok(out)
}

unsafe fn allocate_dummy_image(gpu: &Gpu, format: vk::Format) -> Result<DummyTexture, GpuError> {
    let device = &gpu.device;
    let image = device.create_image(
        &vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D {
                width: 1,
                height: 1,
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST)
            .initial_layout(vk::ImageLayout::UNDEFINED),
        None,
    )?;
    let requirements = device.get_image_memory_requirements(image);
    let type_index = gpu
        .memory_type_index_for_bits(
            requirements.memory_type_bits,
            crate::device::MemoryKind::DeviceLocal,
        )
        .ok_or_else(|| GpuError::Allocation("no device-local memory type".into()))?;
    let memory = device.allocate_memory(
        &vk::MemoryAllocateInfo::default()
            .allocation_size(requirements.size)
            .memory_type_index(type_index),
        None,
    )?;
    device.bind_image_memory(image, memory, 0)?;
    let view = device.create_image_view(
        &vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(format)
            .subresource_range(
                vk::ImageSubresourceRange::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .level_count(1)
                    .layer_count(1),
            ),
        None,
    )?;
    Ok(DummyTexture {
        image,
        memory,
        view,
    })
}

unsafe fn record_dummy_clears(
    device: &ash::Device,
    cmd: vk::CommandBuffer,
    images: [vk::Image; 2],
) {
    let subresource = vk::ImageSubresourceRange::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .level_count(1)
        .layer_count(1);
    let to_clear = images.map(|image| {
        vk::ImageMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::NONE)
            .src_access_mask(vk::AccessFlags2::NONE)
            .dst_stage_mask(vk::PipelineStageFlags2::CLEAR)
            .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .old_layout(vk::ImageLayout::UNDEFINED)
            .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .image(image)
            .subresource_range(subresource)
    });
    device.cmd_pipeline_barrier2(
        cmd,
        &vk::DependencyInfo::default().image_memory_barriers(&to_clear),
    );
    for image in images {
        device.cmd_clear_color_image(
            cmd,
            image,
            vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            &vk::ClearColorValue {
                float32: [1.0, 1.0, 1.0, 1.0],
            },
            &[subresource],
        );
    }
    let to_read = images.map(|image| {
        vk::ImageMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::CLEAR)
            .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
            .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
            .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
            .image(image)
            .subresource_range(subresource)
    });
    device.cmd_pipeline_barrier2(
        cmd,
        &vk::DependencyInfo::default().image_memory_barriers(&to_read),
    );
}

/// 合并初始化 `dummy_r8` 与 `dummy_rgba`：单次命令缓冲提交或直接录制进外部启动合并批次。
unsafe fn create_dummy_textures_batched(
    gpu: &Gpu,
    batch: Option<&mut crate::device::StartupUploadBatch<'_>>,
) -> Result<(DummyTexture, DummyTexture), GpuError> {
    let dummy_r8 = allocate_dummy_image(gpu, vk::Format::R8_UNORM)?;
    let dummy_rgba = allocate_dummy_image(gpu, vk::Format::R8G8B8A8_UNORM)?;
    let images = [dummy_r8.image, dummy_rgba.image];
    if let Some(batch) = batch {
        record_dummy_clears(&gpu.device, batch.cmd(), images);
        batch.mark_recorded();
    } else {
        let cmd = gpu.begin_single_time()?;
        record_dummy_clears(&gpu.device, *cmd, images);
        gpu.end_single_time(cmd)?;
    }
    Ok((dummy_r8, dummy_rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_stages_cover_every_shader() {
        let stages = ComputeStage::all();
        assert_eq!(stages.len(), ComputeStage::COUNT);
        for s in stages {
            assert!(s.module().magic_ok(), "{:?}", s);
            assert!(s.workgroup_size() > 0);
        }
    }

    #[test]
    fn external_slots_never_touch_the_atlas_pages() {
        assert_eq!(
            EXTERNAL_TEXTURE_SLOTS,
            crate::inspector::EXTENDED_EXTERNAL_SLOTS
        );
        assert_eq!(
            EXTERNAL_TEXTURE_BASE + EXTERNAL_TEXTURE_SLOTS,
            MAX_RGBA_BINDLESS_SLOTS
        );
        let mut slots = ExternalTextureSlots::default();
        let mut allocated = Vec::new();
        while let Some(slot) = slots.allocate() {
            assert!(slot >= EXTERNAL_TEXTURE_BASE);
            assert!(slot < MAX_RGBA_BINDLESS_SLOTS);
            allocated.push(slot);
        }
        assert_eq!(allocated.len(), EXTERNAL_TEXTURE_SLOTS as usize);
        assert_eq!(slots.allocate(), None);
        assert_eq!(slots.used(), EXTERNAL_TEXTURE_SLOTS);

        assert!(slots.release(allocated[3]));
        assert_eq!(slots.used(), EXTERNAL_TEXTURE_SLOTS - 1);
        assert_eq!(slots.allocate(), Some(allocated[3]));
        assert!(!slots.release(EXTERNAL_TEXTURE_BASE - 1));
        assert!(!slots.release(MAX_RGBA_BINDLESS_SLOTS));
    }

    #[test]
    fn pipelines_build_on_a_real_device() {
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };
        let pipelines = Pipelines::new(&gpu).expect("pipelines");
        assert_eq!(pipelines.sets.len(), gpu.frames_in_flight().max(1) as usize);
        assert_ne!(pipelines.uber_normal, vk::Pipeline::null());
        assert_ne!(pipelines.opaque_core, vk::Pipeline::null());
        // 验证默认格式零开销命中，替代格式 `R8G8B8A8_SRGB` 首次懒构建、再次查询直接命中缓存。
        let mut pipelines = pipelines;
        let default_set = pipelines
            .graphics_for_format(&gpu, COLOR_FORMAT)
            .expect("default format pipelines");
        assert_eq!(default_set.uber_normal, pipelines.uber_normal);
        assert_eq!(pipelines.cached_format_variant_count(), 0);

        let rgba_first = pipelines
            .graphics_for_format(&gpu, vk::Format::R8G8B8A8_SRGB)
            .expect("rgba8 srgb variant");
        assert_ne!(rgba_first.uber_normal, vk::Pipeline::null());
        assert_ne!(rgba_first.uber_normal, pipelines.uber_normal);
        assert_ne!(pipelines.backdrop_erase, vk::Pipeline::null());
        assert_ne!(rgba_first.backdrop_erase, vk::Pipeline::null());
        assert_ne!(rgba_first.backdrop, vk::Pipeline::null());
        assert_eq!(pipelines.cached_format_variant_count(), 1);

        let rgba_second = pipelines
            .graphics_for_format(&gpu, vk::Format::R8G8B8A8_SRGB)
            .expect("cached rgba8 srgb variant");
        assert_eq!(rgba_first, rgba_second);
        assert_eq!(pipelines.cached_format_variant_count(), 1);

        // SAFETY: 无在飞任务。
        unsafe { pipelines.destroy(&gpu) };
        gpu.destroy();
    }

    #[test]
    fn format_pipeline_cache_reuses_default_and_deduplicates_fallback_variants() {
        let mut cache = FormatPipelineCache::new(COLOR_FORMAT, 10u32);
        let mut build_calls = 0usize;

        // 默认格式直接命中，不触发构建回调。
        let got_default = cache
            .get_or_try_insert_with(COLOR_FORMAT, |_| -> Result<u32, ()> {
                build_calls += 1;
                Ok(99)
            })
            .expect("default hit");
        assert_eq!(got_default, 10);
        assert_eq!(build_calls, 0);
        assert_eq!(cache.variant_count(), 0);

        // 首次请求 `R8G8B8A8_SRGB` 触发一次懒构建。
        let got_rgba = cache
            .get_or_try_insert_with(vk::Format::R8G8B8A8_SRGB, |_| -> Result<u32, ()> {
                build_calls += 1;
                Ok(20)
            })
            .expect("first rgba build");
        assert_eq!(got_rgba, 20);
        assert_eq!(build_calls, 1);
        assert_eq!(cache.variant_count(), 1);

        // 第二次请求同一格式直接命中缓存。
        let got_rgba_again = cache
            .get_or_try_insert_with(vk::Format::R8G8B8A8_SRGB, |_| -> Result<u32, ()> {
                build_calls += 1;
                Ok(30)
            })
            .expect("cached rgba hit");
        assert_eq!(got_rgba_again, 20);
        assert_eq!(build_calls, 1);
        assert_eq!(cache.variant_count(), 1);
    }

    #[test]
    fn external_texture_filter_and_address_mode_map_to_vulkan_enums() {
        assert_eq!(
            ExternalTextureFilter::default(),
            ExternalTextureFilter::Linear
        );
        assert_eq!(
            ExternalTextureFilter::Linear.vk_filter(),
            vk::Filter::LINEAR
        );
        assert_eq!(
            ExternalTextureFilter::Nearest.vk_filter(),
            vk::Filter::NEAREST
        );
        assert_eq!(
            ExternalTextureFilter::Linear.vk_mipmap_mode(),
            vk::SamplerMipmapMode::LINEAR
        );
        assert_eq!(
            ExternalTextureFilter::Nearest.vk_mipmap_mode(),
            vk::SamplerMipmapMode::NEAREST
        );
        for filter in [
            ExternalTextureFilter::Bilinear,
            ExternalTextureFilter::Trilinear,
            ExternalTextureFilter::Bicubic,
            ExternalTextureFilter::Mitchell,
            ExternalTextureFilter::Lanczos2,
            ExternalTextureFilter::Lanczos3,
        ] {
            assert_eq!(filter.vk_filter(), vk::Filter::LINEAR);
            assert_eq!(filter.vk_mipmap_mode(), vk::SamplerMipmapMode::LINEAR);
        }

        assert_eq!(
            TextureAddressMode::default(),
            TextureAddressMode::ClampToEdge
        );
        assert_eq!(
            TextureAddressMode::ClampToEdge.vk_address_mode(),
            vk::SamplerAddressMode::CLAMP_TO_EDGE
        );
        assert_eq!(
            TextureAddressMode::Repeat.vk_address_mode(),
            vk::SamplerAddressMode::REPEAT
        );
        assert_eq!(
            TextureAddressMode::MirroredRepeat.vk_address_mode(),
            vk::SamplerAddressMode::MIRRORED_REPEAT
        );
    }

    #[test]
    fn tier1_graphics_slot_mask_tracks_independent_slots_and_backdrop_pair() {
        use vk::Handle as _;

        let mut slots = Tier1GraphicsPipelines::empty();
        assert_eq!(slots.compiled_mask(), 0);
        assert_eq!(slots.missing_mask(TIER1_SLOT_ALL), TIER1_SLOT_ALL);

        // 单独编译 srgb_premul_resolve，不应影响其余槽位。
        let resolve_built = Tier1GraphicsPipelines {
            srgb_premul_resolve: vk::Pipeline::from_raw(5),
            ..Tier1GraphicsPipelines::empty()
        };
        slots.merge_from(resolve_built, TIER1_SLOT_SRGB_PREMUL_RESOLVE);
        assert_eq!(slots.compiled_mask(), TIER1_SLOT_SRGB_PREMUL_RESOLVE);
        assert_eq!(slots.missing_mask(TIER1_SLOT_SRGB_PREMUL_RESOLVE), 0);
        assert_eq!(
            slots.missing_mask(TIER1_SLOT_BACKDROP_PAIR | TIER1_SLOT_SRGB_PREMUL_RESOLVE),
            TIER1_SLOT_BACKDROP_PAIR
        );
        assert_eq!(slots.uber_additive, vk::Pipeline::null());
        assert_eq!(slots.uber_alpha_erase, vk::Pipeline::null());
        assert_eq!(slots.backdrop_erase, vk::Pipeline::null());
        assert_eq!(slots.backdrop, vk::Pipeline::null());
        assert_eq!(slots.srgb_premul_resolve, vk::Pipeline::from_raw(5));

        // 后景槽位要求成对句柄均为非空才算已编译。
        let half_backdrop = Tier1GraphicsPipelines {
            backdrop_erase: vk::Pipeline::from_raw(3),
            ..Tier1GraphicsPipelines::empty()
        };
        assert_eq!(half_backdrop.compiled_mask(), 0);
        assert_eq!(
            half_backdrop.missing_mask(TIER1_SLOT_BACKDROP_PAIR),
            TIER1_SLOT_BACKDROP_PAIR
        );

        let backdrop_built = Tier1GraphicsPipelines {
            backdrop_erase: vk::Pipeline::from_raw(3),
            backdrop: vk::Pipeline::from_raw(4),
            ..Tier1GraphicsPipelines::empty()
        };
        slots.merge_from(backdrop_built, TIER1_SLOT_BACKDROP_PAIR);
        assert_eq!(
            slots.compiled_mask(),
            TIER1_SLOT_SRGB_PREMUL_RESOLVE | TIER1_SLOT_BACKDROP_PAIR
        );
        assert_eq!(slots.srgb_premul_resolve, vk::Pipeline::from_raw(5));

        // 合并剩余两个槽位后完整覆盖 TIER1_SLOT_ALL。
        let rest_built = Tier1GraphicsPipelines {
            uber_additive: vk::Pipeline::from_raw(1),
            uber_alpha_erase: vk::Pipeline::from_raw(2),
            ..Tier1GraphicsPipelines::empty()
        };
        slots.merge_from(
            rest_built,
            TIER1_SLOT_UBER_ADDITIVE | TIER1_SLOT_UBER_ALPHA_ERASE,
        );
        assert_eq!(slots.compiled_mask(), TIER1_SLOT_ALL);
        assert_eq!(slots.missing_mask(TIER1_SLOT_ALL), 0);
        assert_eq!(slots.uber_additive, vk::Pipeline::from_raw(1));
        assert_eq!(slots.uber_alpha_erase, vk::Pipeline::from_raw(2));
        assert_eq!(slots.backdrop_erase, vk::Pipeline::from_raw(3));
        assert_eq!(slots.backdrop, vk::Pipeline::from_raw(4));
        assert_eq!(slots.srgb_premul_resolve, vk::Pipeline::from_raw(5));
    }
}
