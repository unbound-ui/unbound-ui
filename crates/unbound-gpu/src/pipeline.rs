#![allow(unsafe_op_in_unsafe_fn)]

use ash::vk;

use crate::device::{Gpu, GpuError};
use crate::shader;

pub const COLOR_FORMAT: vk::Format = vk::Format::B8G8R8A8_SRGB;
pub const DEPTH_FORMAT: vk::Format = vk::Format::D32_SFLOAT;

pub const MAX_ATLAS_LAYERS: u32 = 64;

pub use crate::data::ExternalTextureFilter;

impl ExternalTextureFilter {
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

#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextureAddressMode {
    #[default]
    ClampToEdge = 0,
    Repeat = 1,
    MirroredRepeat = 2,
}

impl TextureAddressMode {
    #[inline]
    #[must_use]
    pub const fn vk_address_mode(self) -> vk::SamplerAddressMode {
        match self {
            Self::ClampToEdge => vk::SamplerAddressMode::CLAMP_TO_EDGE,
            Self::Repeat => vk::SamplerAddressMode::REPEAT,
            Self::MirroredRepeat => vk::SamplerAddressMode::MIRRORED_REPEAT,
        }
    }

    #[inline]
    #[must_use]
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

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
pub const EXTERNAL_TEXTURE_SLOTS: u32 = crate::inspector::EXTENDED_EXTERNAL_SLOTS;
pub const MAX_RGBA_BINDLESS_SLOTS: u32 = EXTERNAL_TEXTURE_BASE + EXTERNAL_TEXTURE_SLOTS;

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
    #[must_use]
    pub const fn new() -> Self {
        Self {
            inner: crate::inspector::ExtendedExternalSlots::new(EXTERNAL_TEXTURE_BASE),
        }
    }

    pub fn allocate(&mut self) -> Option<u32> {
        self.inner.allocate()
    }

    #[must_use]
    pub const fn is_allocated(&self, slot: u32) -> bool {
        self.inner.is_allocated(slot)
    }

    pub fn release(&mut self, slot: u32) -> bool {
        self.inner.release(slot)
    }

    #[must_use]
    pub const fn owns(slot: u32) -> bool {
        slot >= EXTERNAL_TEXTURE_BASE && slot < MAX_RGBA_BINDLESS_SLOTS
    }

    #[must_use]
    pub const fn used(self) -> u32 {
        self.inner.used()
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ComputeStage {
    Cull = 0,
    Scatter = 1,
    SortHist = 2,
    SortScan = 3,
    SortScatter = 4,
    Indirect = 5,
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

#[derive(Debug)]
pub struct DummyTexture {
    pub image: vk::Image,
    pub memory: vk::DeviceMemory,
    pub view: vk::ImageView,
}

pub(crate) const GLYPH_WEIGHT_FORMAT: vk::Format = vk::Format::R8_UNORM;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ExplodedPipelineSet {
    pub exploded_uber: vk::Pipeline,
    pub cull_exploded: vk::Pipeline,
    pub indirect_single: vk::Pipeline,
}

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

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct GraphicsPipelineSet {
    pub uber_normal: vk::Pipeline,
    pub uber_additive: vk::Pipeline,
    pub uber_alpha_erase: vk::Pipeline,
    pub opaque_core: vk::Pipeline,
    pub backdrop_erase: vk::Pipeline,
    pub backdrop: vk::Pipeline,
    pub srgb_premul_resolve: vk::Pipeline,
}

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

    #[must_use]
    pub(crate) fn variant_count(&self) -> usize {
        self.variants.len()
    }

    pub(crate) fn variants(&self) -> &[(vk::Format, T)] {
        &self.variants
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Tier0GraphicsPipelines {
    uber_normal: vk::Pipeline,
    opaque_core: vk::Pipeline,
}

pub(crate) const TIER1_SLOT_UBER_ADDITIVE: u8 = 1 << 0;
pub(crate) const TIER1_SLOT_UBER_ALPHA_ERASE: u8 = 1 << 1;
pub(crate) const TIER1_SLOT_BACKDROP_PAIR: u8 = 1 << 2;
pub(crate) const TIER1_SLOT_SRGB_PREMUL_RESOLVE: u8 = 1 << 3;
pub(crate) const TIER1_SLOT_ALL: u8 = TIER1_SLOT_UBER_ADDITIVE
    | TIER1_SLOT_UBER_ALPHA_ERASE
    | TIER1_SLOT_BACKDROP_PAIR
    | TIER1_SLOT_SRGB_PREMUL_RESOLVE;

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

    fn missing_mask(self, requested: u8) -> u8 {
        requested & !self.compiled_mask()
    }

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
    pub fn run(self) -> Result<(), GpuError> {
        self.registry.warmup_all(&self.gpu, self.color_format)
    }
}

pub struct Pipelines {
    pub graphics_layout: vk::PipelineLayout,
    pub compute_layout: vk::PipelineLayout,
    pub set_layout: vk::DescriptorSetLayout,
    pub descriptor_pool: vk::DescriptorPool,
    pub sets: Vec<vk::DescriptorSet>,
    pub uber_normal: vk::Pipeline,
    pub uber_additive: vk::Pipeline,
    pub uber_alpha_erase: vk::Pipeline,
    pub opaque_core: vk::Pipeline,
    pub compute: [vk::Pipeline; ComputeStage::COUNT],
    pub blur_set_layout: vk::DescriptorSetLayout,
    pub blur_layout: vk::PipelineLayout,
    pub blur_pool: vk::DescriptorPool,
    pub extra_blur_pools: Vec<vk::DescriptorPool>,
    pub blur_sets: Vec<Vec<vk::DescriptorSet>>,
    active_blur_pool: Option<usize>,
    pub blur_down: vk::Pipeline,
    pub blur_up: vk::Pipeline,
    pub backdrop_blur_down: vk::Pipeline,
    pub backdrop_blur_up: vk::Pipeline,
    pub backdrop_erase: vk::Pipeline,
    pub backdrop: vk::Pipeline,
    pub srgb_premul_resolve: vk::Pipeline,
    pub video_set_layout: vk::DescriptorSetLayout,
    pub video_layout: vk::PipelineLayout,
    pub video_convert: vk::Pipeline,
    graphics_shaders: GraphicsShaderModules,
    format_cache: FormatPipelineCache<Tier0GraphicsPipelines>,
    tier0_mrt_cache: std::collections::HashMap<vk::Format, Tier0GraphicsPipelines>,
    tier1: std::sync::Arc<Tier1PipelineRegistry>,
    pub sampler: vk::Sampler,
    pub sampler_nearest: vk::Sampler,
    pub sampler_linear_repeat: vk::Sampler,
    pub sampler_nearest_repeat: vk::Sampler,
    pub sampler_linear_mirrored_repeat: vk::Sampler,
    pub sampler_nearest_mirrored_repeat: vk::Sampler,
    pub dummy_r8: DummyTexture,
    pub dummy_rgba: DummyTexture,
    pub atlases: Option<std::sync::Arc<crate::atlas::AtlasSet>>,
    synced_atlas_generation: u64,
    diagnostic: std::sync::Mutex<Option<crate::diagnostic_pipelines::DiagnosticPipelines>>,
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
    pub fn new(gpu: &Gpu) -> Result<Self, GpuError> {
        Self::new_for_format(gpu, Some(COLOR_FORMAT))
    }

    pub fn new_for_format(gpu: &Gpu, initial_format: Option<vk::Format>) -> Result<Self, GpuError> {
        // SAFETY: 仅创建资源；所有对象均归返回的结构体所有，并由 `destroy` 统一销毁。
        unsafe { Self::new_inner(gpu, initial_format, None) }
    }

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

        let graphics_shaders = GraphicsShaderModules {
            uber_vert: shader_module(gpu, shader::uber_vert())?,
            uber_frag: shader_module(gpu, shader::uber_frag())?,
            opaque_core_vert: shader_module(gpu, shader::opaque_core_vert())?,
            opaque_core_frag: shader_module(gpu, shader::opaque_core_frag())?,
            backdrop_vert: shader_module(gpu, shader::backdrop_vert())?,
            backdrop_frag: shader_module(gpu, shader::backdrop_frag())?,
            srgb_premul_resolve_frag: shader_module(gpu, shader::srgb_premul_resolve_frag())?,
        };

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

    #[must_use]
    pub fn set_for_frame(&self, frame_slot: usize) -> vk::DescriptorSet {
        self.sets[frame_slot % self.sets.len()]
    }

    fn write_atlas_descriptors(&self, gpu: &Gpu, atlases: &crate::atlas::AtlasSet) {
        let r8: Vec<vk::DescriptorImageInfo> = (0..MAX_ATLAS_LAYERS)
            .map(|layer| {
                vk::DescriptorImageInfo::default()
                    .sampler(self.sampler)
                    .image_view(atlases.r8.layer_view(layer).unwrap_or(self.dummy_r8.view))
                    .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
            })
            .collect();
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

    #[cfg(test)]
    pub(crate) const fn synced_atlas_generation(&self) -> u64 {
        self.synced_atlas_generation
    }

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

    pub fn unbind_external_texture(&self, gpu: &Gpu, slot: u32) -> Result<(), GpuError> {
        if !ExternalTextureSlots::owns(slot) {
            return Err(GpuError::InvalidArgument(format!(
                "bindless slot {slot} is not an external texture slot"
            )));
        }
        self.bind_external_texture(gpu, slot, self.dummy_rgba.view, self.sampler)
    }

    pub unsafe fn bind_sorted_indices(&self, gpu: &Gpu, buffer: &crate::device::Buffer) {
        for slot in 0..self.sets.len() {
            self.bind_sorted_indices_range(gpu, slot, buffer, 0, vk::WHOLE_SIZE);
        }
    }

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

    pub fn ensure_blur_pipelines(&mut self, gpu: &Gpu) -> Result<[vk::Pipeline; 4], GpuError> {
        let pipes = self.tier1.ensure_blur(gpu)?;
        self.blur_down = pipes[0];
        self.blur_up = pipes[1];
        self.backdrop_blur_down = pipes[2];
        self.backdrop_blur_up = pipes[3];
        Ok(pipes)
    }

    pub fn ensure_video_pipeline(&mut self, gpu: &Gpu) -> Result<vk::Pipeline, GpuError> {
        let pipe = self.tier1.ensure_video_convert(gpu)?;
        self.video_convert = pipe;
        Ok(pipe)
    }

    pub fn ensure_mtsdf_pack_pipeline(&self, gpu: &Gpu) -> Result<vk::Pipeline, GpuError> {
        self.tier1.ensure_mtsdf_pack(gpu)
    }

    pub fn graphics_tier0_for_format(
        &mut self,
        gpu: &Gpu,
        format: vk::Format,
    ) -> Result<GraphicsPipelineSet, GpuError> {
        self.graphics_tier0_for_target(gpu, format, false)
    }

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

    pub fn ensure_tier1_graphics_for_format(
        &mut self,
        gpu: &Gpu,
        format: vk::Format,
    ) -> Result<GraphicsPipelineSet, GpuError> {
        self.ensure_tier1_graphics_for_target(gpu, format, false)
    }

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

    pub(crate) fn ensure_tier1_graphics_for_target(
        &mut self,
        gpu: &Gpu,
        format: vk::Format,
        has_glyph_weight: bool,
    ) -> Result<GraphicsPipelineSet, GpuError> {
        self.ensure_tier1_graphics_slots_for_target(gpu, format, has_glyph_weight, TIER1_SLOT_ALL)
    }

    pub fn graphics_for_format(
        &mut self,
        gpu: &Gpu,
        format: vk::Format,
    ) -> Result<GraphicsPipelineSet, GpuError> {
        self.ensure_tier1_graphics_for_format(gpu, format)
    }

    pub fn warmup_tier1_pipelines(
        &self,
        gpu: &Gpu,
        color_format: vk::Format,
    ) -> Result<(), GpuError> {
        self.tier1.warmup_all(gpu, color_format)
    }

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

    #[must_use]
    pub fn is_tier1_blur_compiled(&self) -> bool {
        self.tier1
            .blur
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .value
            .is_some()
    }

    #[must_use]
    pub fn is_tier1_video_compiled(&self) -> bool {
        self.tier1
            .video_convert
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .value
            .is_some()
    }

    #[must_use]
    pub fn is_tier1_mtsdf_pack_compiled(&self) -> bool {
        self.tier1
            .mtsdf_pack
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .value
            .is_some()
    }

    #[must_use]
    pub fn is_tier1_graphics_compiled(&self, format: vk::Format) -> bool {
        self.tier1
            .get_tier1_graphics(format, false)
            .is_some_and(|t| t.missing_mask(TIER1_SLOT_ALL) == 0)
    }

    #[must_use]
    pub fn tier1_compile_count(&self) -> u32 {
        self.tier1
            .compile_count
            .load(std::sync::atomic::Ordering::Acquire)
    }

    #[must_use]
    pub fn is_diagnostic_compiled(&self) -> bool {
        let guard = self.diagnostic.lock().unwrap_or_else(|e| e.into_inner());
        guard.is_some()
    }

    pub fn ensure_diagnostic_pipelines(
        &self,
        gpu: &Gpu,
        format: vk::Format,
    ) -> Result<crate::diagnostic_pipelines::DiagnosticPipelineSet, GpuError> {
        self.ensure_diagnostic_pipelines_for_target(gpu, format, false)
    }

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

    #[must_use]
    pub fn cached_format_variant_count(&self) -> usize {
        self.format_cache.variant_count()
    }

    pub fn ensure_exploded_pipelines(
        &self,
        gpu: &Gpu,
        color_format: vk::Format,
    ) -> Result<ExplodedPipelineSet, GpuError> {
        self.ensure_exploded_pipelines_for_target(gpu, color_format, false)
    }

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

    #[must_use]
    pub fn is_exploded_pipelines_compiled(&self) -> bool {
        self.exploded
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_compiled()
    }

    pub unsafe fn destroy(&self, gpu: &Gpu) {
        let device = &gpu.device;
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

    let backdrop_composite_blends = [
        additive_blends[0],
        vk::PipelineColorBlendAttachmentState::default()
            .blend_enable(false)
            .color_write_mask(vk::ColorComponentFlags::empty()),
    ];
    let color_blend_backdrop_composite = vk::PipelineColorBlendStateCreateInfo::default()
        .logic_op_enable(false)
        .attachments(&backdrop_composite_blends[..attachment_count]);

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

        let got_default = cache
            .get_or_try_insert_with(COLOR_FORMAT, |_| -> Result<u32, ()> {
                build_calls += 1;
                Ok(99)
            })
            .expect("default hit");
        assert_eq!(got_default, 10);
        assert_eq!(build_calls, 0);
        assert_eq!(cache.variant_count(), 0);

        let got_rgba = cache
            .get_or_try_insert_with(vk::Format::R8G8B8A8_SRGB, |_| -> Result<u32, ()> {
                build_calls += 1;
                Ok(20)
            })
            .expect("first rgba build");
        assert_eq!(got_rgba, 20);
        assert_eq!(build_calls, 1);
        assert_eq!(cache.variant_count(), 1);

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
