pub use crate::custom_pass::{
    CustomViewportPass, RenderTargetMode, ViewportColorSpace, ViewportDepthMode,
    ViewportDeviceContext, ViewportFrameInfo, ViewportId, ViewportMsaa, ViewportPassContext,
    ViewportPrePassContext, ViewportReadback, ViewportRenderPassDesc,
};

pub const EXTENDED_EXTERNAL_SLOTS: u32 = 512;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ExternalMemoryHandleKind {
    OpaqueWin32,
    OpaqueWin32Kmt,
    D3D11Texture,
    D3D11TextureKmt,
    D3D12Resource,
    D3D12Heap,
}

impl ExternalMemoryHandleKind {
    #[must_use]
    pub const fn requires_dedicated_allocation(self) -> bool {
        matches!(
            self,
            Self::D3D11Texture | Self::D3D11TextureKmt | Self::D3D12Resource
        )
    }

    #[must_use]
    pub const fn required_extension_name(self) -> &'static str {
        "VK_KHR_external_memory_win32"
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ExternalImageDesc {
    pub width: u32,
    pub height: u32,
    pub mip_levels: u32,
    pub array_layers: u32,
    pub vk_format_raw: i32,
    pub handle_kind: ExternalMemoryHandleKind,
    pub raw_handle: isize,
    pub allocation_size: u64,
    pub memory_offset: u64,
    pub heap_cache_key: Option<u64>,
    pub vk_image_flags_raw: u32,
    pub vk_usage_flags_raw: u32,
    pub vk_tiling_raw: i32,
    pub vk_samples_raw: u32,
    pub vk_image_type_raw: i32,
}

impl ExternalImageDesc {
    #[must_use]
    pub const fn from_format(
        width: u32,
        height: u32,
        format: crate::external_texture::ExternalTextureFormat,
        handle_kind: ExternalMemoryHandleKind,
        raw_handle: isize,
        allocation_size: u64,
    ) -> Self {
        Self {
            width,
            height,
            mip_levels: 1,
            array_layers: 1,
            vk_format_raw: format.vk_format().as_raw(),
            handle_kind,
            raw_handle,
            allocation_size,
            memory_offset: 0,
            heap_cache_key: None,
            vk_image_flags_raw: 0,
            vk_usage_flags_raw: 0,
            vk_tiling_raw: ash::vk::ImageTiling::OPTIMAL.as_raw(),
            vk_samples_raw: ash::vk::SampleCountFlags::TYPE_1.as_raw(),
            vk_image_type_raw: ash::vk::ImageType::TYPE_2D.as_raw(),
        }
    }

    #[must_use]
    pub const fn from_vk_format(
        width: u32,
        height: u32,
        vk_format: ash::vk::Format,
        handle_kind: ExternalMemoryHandleKind,
        raw_handle: isize,
        allocation_size: u64,
    ) -> Self {
        Self {
            width,
            height,
            mip_levels: 1,
            array_layers: 1,
            vk_format_raw: vk_format.as_raw(),
            handle_kind,
            raw_handle,
            allocation_size,
            memory_offset: 0,
            heap_cache_key: None,
            vk_image_flags_raw: 0,
            vk_usage_flags_raw: 0,
            vk_tiling_raw: ash::vk::ImageTiling::OPTIMAL.as_raw(),
            vk_samples_raw: ash::vk::SampleCountFlags::TYPE_1.as_raw(),
            vk_image_type_raw: ash::vk::ImageType::TYPE_2D.as_raw(),
        }
    }

    #[must_use]
    pub const fn with_memory_offset(mut self, memory_offset: u64) -> Self {
        self.memory_offset = memory_offset;
        self
    }

    #[must_use]
    pub const fn with_mip_levels(mut self, mip_levels: u32) -> Self {
        self.mip_levels = mip_levels;
        self
    }

    #[must_use]
    pub const fn with_array_layers(mut self, array_layers: u32) -> Self {
        self.array_layers = array_layers;
        self
    }

    #[must_use]
    pub const fn with_heap_cache_key(mut self, heap_cache_key: u64) -> Self {
        self.heap_cache_key = Some(heap_cache_key);
        self
    }

    #[must_use]
    pub const fn with_vk_image_flags(mut self, flags: ash::vk::ImageCreateFlags) -> Self {
        self.vk_image_flags_raw = flags.as_raw();
        self
    }

    #[must_use]
    pub const fn with_mutable_format(mut self, mutable: bool) -> Self {
        let bit = ash::vk::ImageCreateFlags::MUTABLE_FORMAT.as_raw();
        if mutable {
            self.vk_image_flags_raw |= bit;
        } else {
            self.vk_image_flags_raw &= !bit;
        }
        self
    }

    #[must_use]
    pub const fn with_vk_usage_flags(mut self, usage: ash::vk::ImageUsageFlags) -> Self {
        self.vk_usage_flags_raw = usage.as_raw();
        self
    }

    #[must_use]
    pub const fn with_vk_tiling(mut self, tiling: ash::vk::ImageTiling) -> Self {
        self.vk_tiling_raw = tiling.as_raw();
        self
    }

    #[must_use]
    pub const fn with_vk_samples(mut self, samples: ash::vk::SampleCountFlags) -> Self {
        self.vk_samples_raw = samples.as_raw();
        self
    }

    #[must_use]
    pub const fn with_vk_image_type(mut self, image_type: ash::vk::ImageType) -> Self {
        self.vk_image_type_raw = image_type.as_raw();
        self
    }

    #[must_use]
    pub const fn resolved_vk_image_flags(&self) -> ash::vk::ImageCreateFlags {
        ash::vk::ImageCreateFlags::from_raw(self.vk_image_flags_raw)
    }

    #[must_use]
    pub const fn resolved_vk_usage_flags(&self) -> ash::vk::ImageUsageFlags {
        if self.vk_usage_flags_raw == 0 {
            ash::vk::ImageUsageFlags::SAMPLED
        } else {
            ash::vk::ImageUsageFlags::from_raw(self.vk_usage_flags_raw)
        }
    }

    #[must_use]
    pub const fn resolved_vk_tiling(&self) -> ash::vk::ImageTiling {
        ash::vk::ImageTiling::from_raw(self.vk_tiling_raw)
    }

    #[must_use]
    pub const fn resolved_vk_samples(&self) -> ash::vk::SampleCountFlags {
        if self.vk_samples_raw == 0 {
            ash::vk::SampleCountFlags::TYPE_1
        } else {
            ash::vk::SampleCountFlags::from_raw(self.vk_samples_raw)
        }
    }

    #[must_use]
    pub const fn resolved_vk_image_type(&self) -> ash::vk::ImageType {
        ash::vk::ImageType::from_raw(self.vk_image_type_raw)
    }

    #[must_use]
    pub const fn external_format(&self) -> Option<crate::external_texture::ExternalTextureFormat> {
        crate::external_texture::ExternalTextureFormat::from_vk_format(ash::vk::Format::from_raw(
            self.vk_format_raw,
        ))
    }

    #[must_use]
    pub const fn should_use_dedicated_allocation(&self) -> bool {
        self.handle_kind.requires_dedicated_allocation()
            && self.memory_offset == 0
            && self.heap_cache_key.is_none()
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        if self.width == 0 || self.height == 0 {
            return Err("external image dimensions must be non-zero");
        }
        if self.mip_levels == 0 || self.array_layers == 0 {
            return Err("external image mip_levels and array_layers must be >= 1");
        }
        if self.vk_format_raw == ash::vk::Format::UNDEFINED.as_raw() {
            return Err("external image vk_format_raw cannot be VK_FORMAT_UNDEFINED");
        }
        if self.raw_handle == 0 || self.raw_handle == -1 {
            return Err("external memory handle cannot be null or INVALID_HANDLE_VALUE");
        }
        if self.allocation_size == 0 {
            return Err("external memory allocation_size must be > 0");
        }
        if self.memory_offset >= self.allocation_size {
            return Err("external memory_offset must be less than allocation_size");
        }
        if self.vk_samples_raw != 0 && !self.vk_samples_raw.is_power_of_two() {
            return Err(
                "external image vk_samples_raw must be 0 or a single power-of-two sample flag",
            );
        }
        Ok(())
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ExternalSemaphoreHandleKind {
    OpaqueWin32,
    OpaqueWin32Kmt,
    D3D12Fence,
}

impl ExternalSemaphoreHandleKind {
    #[must_use]
    pub const fn vk_handle_type(self) -> ash::vk::ExternalSemaphoreHandleTypeFlags {
        match self {
            Self::OpaqueWin32 => ash::vk::ExternalSemaphoreHandleTypeFlags::OPAQUE_WIN32,
            Self::OpaqueWin32Kmt => ash::vk::ExternalSemaphoreHandleTypeFlags::OPAQUE_WIN32_KMT,
            Self::D3D12Fence => ash::vk::ExternalSemaphoreHandleTypeFlags::D3D12_FENCE,
        }
    }

    #[must_use]
    pub const fn required_extension_name(self) -> &'static str {
        "VK_KHR_external_semaphore_win32"
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ExternalSemaphoreDesc {
    pub handle_kind: ExternalSemaphoreHandleKind,
    pub raw_handle: isize,
    pub temporary: bool,
}

impl ExternalSemaphoreDesc {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.raw_handle == 0 || self.raw_handle == -1 {
            return Err("external semaphore handle cannot be null or INVALID_HANDLE_VALUE");
        }
        Ok(())
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ImportedExternalSemaphore {
    pub semaphore: ash::vk::Semaphore,
    pub handle_kind: ExternalSemaphoreHandleKind,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Win32KeyedMutexSync {
    pub acquire_key: u64,
    pub release_key: u64,
    pub timeout_ms: u32,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Win32ExternalSyncBinding {
    KeyedMutex(Win32KeyedMutexSync),
    ExternalSemaphore(ExternalSemaphoreDesc),
}

impl Win32ExternalSyncBinding {
    #[must_use]
    pub const fn required_extension_name(&self) -> &'static str {
        match self {
            Self::KeyedMutex(_) => "VK_KHR_win32_keyed_mutex",
            Self::ExternalSemaphore(desc) => desc.handle_kind.required_extension_name(),
        }
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        match self {
            Self::KeyedMutex(_) => Ok(()),
            Self::ExternalSemaphore(desc) => desc.validate(),
        }
    }

    pub fn check_supported(
        &self,
        caps: crate::device::Win32ExternalSyncCapabilities,
    ) -> Result<(), crate::device::GpuError> {
        match self {
            Self::KeyedMutex(_) => caps.validate_requirements(true, true, false),
            Self::ExternalSemaphore(_) => caps.validate_requirements(true, false, true),
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct ExtendedExternalSlots {
    words: [u64; 8],
    base_slot: u32,
}

impl ExtendedExternalSlots {
    #[must_use]
    pub const fn new(base_slot: u32) -> Self {
        Self {
            words: [0; 8],
            base_slot,
        }
    }

    #[must_use]
    pub const fn base_slot(&self) -> u32 {
        self.base_slot
    }

    #[must_use]
    pub const fn capacity(&self) -> u32 {
        EXTENDED_EXTERNAL_SLOTS
    }

    #[must_use]
    pub const fn used(&self) -> u32 {
        self.words[0].count_ones()
            + self.words[1].count_ones()
            + self.words[2].count_ones()
            + self.words[3].count_ones()
            + self.words[4].count_ones()
            + self.words[5].count_ones()
            + self.words[6].count_ones()
            + self.words[7].count_ones()
    }

    #[must_use]
    pub const fn owns(&self, slot: u32) -> bool {
        slot >= self.base_slot && slot < self.base_slot + EXTENDED_EXTERNAL_SLOTS
    }

    pub fn allocate(&mut self) -> Option<u32> {
        for (word_idx, word) in self.words.iter_mut().enumerate() {
            if *word != u64::MAX {
                let bit = (!*word).trailing_zeros();
                *word |= 1u64 << bit;
                return Some(self.base_slot + (word_idx as u32) * 64 + bit);
            }
        }
        None
    }

    #[must_use]
    pub const fn is_allocated(&self, slot: u32) -> bool {
        if !self.owns(slot) {
            return false;
        }
        let rel = slot - self.base_slot;
        let word_idx = (rel / 64) as usize;
        let bit = rel % 64;
        (self.words[word_idx] & (1u64 << bit)) != 0
    }

    pub fn release(&mut self, slot: u32) -> bool {
        if !self.owns(slot) {
            return false;
        }
        let rel = slot - self.base_slot;
        let word_idx = (rel / 64) as usize;
        let bit = rel % 64;
        let mask = 1u64 << bit;
        if self.words[word_idx] & mask == 0 {
            return false;
        }
        self.words[word_idx] &= !mask;
        true
    }

    pub fn clear(&mut self) {
        self.words = [0; 8];
    }
}

#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ChannelMask {
    #[default]
    Rgba = 0,
    Rgb = 1,
    Red = 2,
    Green = 3,
    Blue = 4,
    Alpha = 5,
    Luminance = 6,
}

impl From<crate::data::ImageChannelMask> for ChannelMask {
    fn from(mask: crate::data::ImageChannelMask) -> Self {
        match mask {
            crate::data::ImageChannelMask::Rgba => Self::Rgba,
            crate::data::ImageChannelMask::Red => Self::Red,
            crate::data::ImageChannelMask::Green => Self::Green,
            crate::data::ImageChannelMask::Blue => Self::Blue,
            crate::data::ImageChannelMask::Alpha => Self::Alpha,
            crate::data::ImageChannelMask::Luma => Self::Luminance,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TextureInspectorParams {
    pub channel_mask: ChannelMask,
    pub exposure: f32,
    pub gamma: f32,
    pub mip_level: f32,
    pub array_layer: u32,
    pub checkerboard_size: f32,
    pub range_min: f32,
    pub range_max: f32,
}

impl Default for TextureInspectorParams {
    fn default() -> Self {
        Self {
            channel_mask: ChannelMask::Rgba,
            exposure: 0.0,
            gamma: 1.0,
            mip_level: 0.0,
            array_layer: 0,
            checkerboard_size: 8.0,
            range_min: 0.0,
            range_max: 1.0,
        }
    }
}

impl TextureInspectorParams {
    #[must_use]
    pub fn evaluate_texel(&self, rgba: [f32; 4]) -> [f32; 4] {
        let span = (self.range_max - self.range_min).max(1e-6);
        let norm = |v: f32| (v - self.range_min) / span;
        let r = norm(rgba[0]);
        let g = norm(rgba[1]);
        let b = norm(rgba[2]);
        let a = rgba[3].clamp(0.0, 1.0);

        let exp_scale = self.exposure.exp2();
        let inv_gamma = 1.0 / self.gamma.max(0.05);
        let tone = |v: f32| {
            let scaled = (v * exp_scale).max(0.0);
            if (inv_gamma - 1.0).abs() > 1e-4 {
                scaled.powf(inv_gamma).clamp(0.0, 1.0)
            } else {
                scaled.clamp(0.0, 1.0)
            }
        };

        match self.channel_mask {
            ChannelMask::Rgba => [tone(r), tone(g), tone(b), a],
            ChannelMask::Rgb => [tone(r), tone(g), tone(b), 1.0],
            ChannelMask::Red => {
                let v = tone(r);
                [v, v, v, 1.0]
            }
            ChannelMask::Green => {
                let v = tone(g);
                [v, v, v, 1.0]
            }
            ChannelMask::Blue => {
                let v = tone(b);
                [v, v, v, 1.0]
            }
            ChannelMask::Alpha => {
                let v = norm(rgba[3]).clamp(0.0, 1.0);
                [v, v, v, 1.0]
            }
            ChannelMask::Luminance => {
                let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                let v = tone(luma);
                [v, v, v, 1.0]
            }
        }
    }

    #[must_use]
    pub const fn to_image_channel_and_alpha(self) -> (crate::data::ImageChannelMask, bool) {
        match self.channel_mask {
            ChannelMask::Rgba => (crate::data::ImageChannelMask::Rgba, true),
            ChannelMask::Rgb => (crate::data::ImageChannelMask::Rgba, false),
            ChannelMask::Red => (crate::data::ImageChannelMask::Red, false),
            ChannelMask::Green => (crate::data::ImageChannelMask::Green, false),
            ChannelMask::Blue => (crate::data::ImageChannelMask::Blue, false),
            ChannelMask::Alpha => (crate::data::ImageChannelMask::Alpha, false),
            ChannelMask::Luminance => (crate::data::ImageChannelMask::Luma, false),
        }
    }

    #[must_use]
    pub const fn to_gpu_payload(
        self,
        uv_min: [f32; 2],
        uv_max: [f32; 2],
        filter: crate::data::ExternalTextureFilter,
        address_mode: crate::pipeline::TextureAddressMode,
        linear_input: bool,
    ) -> crate::data::GpuPayload {
        let (ch_mask, enable_alpha) = self.to_image_channel_and_alpha();
        crate::data::GpuPayload::image_sampled(uv_min, uv_max, ch_mask, enable_alpha, filter, false)
            .with_image_address_mode(address_mode)
            .with_image_linear_input(linear_input)
            .with_image_inspector_params(
                self.range_min,
                self.range_max,
                self.exposure,
                self.gamma,
                self.mip_level,
            )
    }
}

pub const HDR_EXPOSURE_EV_MIN: f32 = -12.0;

pub const HDR_EXPOSURE_EV_MAX: f32 = 12.0;

#[repr(u32)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum HdrToneMapOp {
    Linear = crate::data::INSPECTOR_TONEMAP_LINEAR,
    #[default]
    AcesFilmic = crate::data::INSPECTOR_TONEMAP_ACES_FILMIC,
    AgX = crate::data::INSPECTOR_TONEMAP_AGX,
    KhronosPbrNeutral = crate::data::INSPECTOR_TONEMAP_KHRONOS_PBR_NEUTRAL,
    ReinhardExtended = crate::data::INSPECTOR_TONEMAP_REINHARD_EXTENDED,
}

#[repr(u32)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum HdrAlphaMode {
    #[default]
    Straight = crate::data::INSPECTOR_ALPHA_STRAIGHT,
    Premultiplied = crate::data::INSPECTOR_ALPHA_PREMULTIPLIED,
    Opaque = crate::data::INSPECTOR_ALPHA_OPAQUE,
}

#[repr(u32)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum HdrNormalMode {
    #[default]
    None = crate::data::INSPECTOR_NORMAL_NONE,
    RgReconstructZ = crate::data::INSPECTOR_NORMAL_RG_RECONSTRUCT_Z,
    Dxt5nm = crate::data::INSPECTOR_NORMAL_DXT5NM,
}

#[repr(u32)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum HdrChannelMode {
    #[default]
    Rgba = crate::data::INSPECTOR_CHANNEL_RGBA,
    Rgb = crate::data::INSPECTOR_CHANNEL_RGB,
    Red = crate::data::INSPECTOR_CHANNEL_RED,
    Green = crate::data::INSPECTOR_CHANNEL_GREEN,
    Blue = crate::data::INSPECTOR_CHANNEL_BLUE,
    Alpha = crate::data::INSPECTOR_CHANNEL_ALPHA,
    Luma = crate::data::INSPECTOR_CHANNEL_LUMA,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct HdrDiagnosticsConfig {
    pub enabled: bool,
    pub highlight_nan: bool,
    pub highlight_inf: bool,
    pub highlight_negative: bool,
    pub highlight_overexposed: bool,
    pub overexposure_threshold: f32,
}

impl Default for HdrDiagnosticsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            highlight_nan: true,
            highlight_inf: true,
            highlight_negative: true,
            highlight_overexposed: true,
            overexposure_threshold: 1.0,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct HdrInspectorParams {
    pub tone_map: HdrToneMapOp,
    pub reinhard_white_point: f32,
    pub exposure_ev: f32,
    pub gamma: f32,
    pub srgb_output: bool,
    pub source_srgb: bool,
    pub range_enabled: bool,
    pub range_min: f32,
    pub range_max: f32,
    pub mip_level: f32,
    pub channel_mode: HdrChannelMode,
    pub alpha_mode: HdrAlphaMode,
    pub snorm_remap: bool,
    pub normal_mode: HdrNormalMode,
    pub flip_normal_green: bool,
    pub diagnostics: HdrDiagnosticsConfig,
}

impl Default for HdrInspectorParams {
    fn default() -> Self {
        Self {
            tone_map: HdrToneMapOp::AcesFilmic,
            reinhard_white_point: 4.0,
            exposure_ev: 0.0,
            gamma: 1.0,
            srgb_output: true,
            source_srgb: false,
            range_enabled: false,
            range_min: 0.0,
            range_max: 1.0,
            mip_level: 0.0,
            channel_mode: HdrChannelMode::Rgba,
            alpha_mode: HdrAlphaMode::Straight,
            snorm_remap: false,
            normal_mode: HdrNormalMode::None,
            flip_normal_green: false,
            diagnostics: HdrDiagnosticsConfig::default(),
        }
    }
}

#[inline]
fn hdr_linear_to_srgb(v: f32) -> f32 {
    if !v.is_finite() || v <= 0.0 {
        return 0.0;
    }
    if v >= 1.0 {
        return 1.0;
    }
    if v <= 0.003_130_8 {
        12.92 * v
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

#[inline]
fn hdr_srgb_to_linear(v: f32) -> f32 {
    if !v.is_finite() || v <= 0.0 {
        return 0.0;
    }
    if v >= 1.0 {
        return 1.0;
    }
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
fn hdr_rec709_luma(rgb: [f32; 3]) -> f32 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}

#[inline]
fn hdr_sanitize_non_negative(v: f32) -> f32 {
    if v.is_nan() || v <= 0.0 {
        0.0
    } else if v.is_infinite() {
        1.0e6
    } else {
        v
    }
}

#[inline]
fn hdr_aces_filmic_channel(x: f32) -> f32 {
    let num = x * (2.51 * x + 0.03);
    let den = x * (2.43 * x + 0.59) + 0.14;
    if den <= 0.0 || !num.is_finite() || !den.is_finite() {
        return 1.0;
    }
    (num / den).clamp(0.0, 1.0)
}

fn hdr_agx_tone_map(rgb: [f32; 3]) -> [f32; 3] {
    const INSET: [[f32; 3]; 3] = [
        [0.842_479_06, 0.078_433_6, 0.079_223_75],
        [0.042_328_24, 0.878_468_63, 0.079_166_13],
        [0.042_375_655, 0.078_433_6, 0.879_143],
    ];
    const OUTSET: [[f32; 3]; 3] = [
        [1.196_879, -0.098_020_88, -0.099_029_74],
        [-0.052_896_85, 1.151_903_1, -0.098_961_18],
        [-0.052_971_636, -0.098_043_45, 1.151_073_7],
    ];
    const MIN_EV: f32 = -12.473_93;
    const MAX_EV: f32 = 4.026_069;

    let mut work = [0.0_f32; 3];
    for (dst, row) in work.iter_mut().zip(INSET.iter()) {
        let v = row[0] * rgb[0] + row[1] * rgb[1] + row[2] * rgb[2];
        let log_v = v.max(1.0e-10).log2().clamp(MIN_EV, MAX_EV);
        let x = (log_v - MIN_EV) / (MAX_EV - MIN_EV);
        let x2 = x * x;
        let x4 = x2 * x2;
        *dst = (15.5 * x4 * x2 - 40.14 * x4 * x + 31.96 * x4 - 6.868 * x2 * x
            + 0.4298 * x2
            + 0.1191 * x
            - 0.002_32)
            .clamp(0.0, 1.0);
    }

    let mut out = [0.0_f32; 3];
    for (dst, row) in out.iter_mut().zip(OUTSET.iter()) {
        let encoded = (row[0] * work[0] + row[1] * work[1] + row[2] * work[2]).clamp(0.0, 1.0);
        *dst = encoded.powf(2.2).clamp(0.0, 1.0);
    }
    out
}

fn hdr_khronos_pbr_neutral(rgb: [f32; 3]) -> [f32; 3] {
    const START_COMPRESSION: f32 = 0.8 - 0.04;
    const DESATURATION: f32 = 0.15;

    let x = rgb[0].min(rgb[1]).min(rgb[2]);
    let offset = if x < 0.08 { x - 6.25 * x * x } else { 0.04 };
    let mut c = [rgb[0] - offset, rgb[1] - offset, rgb[2] - offset];

    let peak = c[0].max(c[1]).max(c[2]);
    if peak < START_COMPRESSION {
        return [
            c[0].clamp(0.0, 1.0),
            c[1].clamp(0.0, 1.0),
            c[2].clamp(0.0, 1.0),
        ];
    }

    let d = 1.0 - START_COMPRESSION;
    let new_peak = 1.0 - d * d / (peak + d - START_COMPRESSION);
    let scale = new_peak / peak;
    c[0] *= scale;
    c[1] *= scale;
    c[2] *= scale;

    let g = 1.0 / (DESATURATION * (peak - new_peak) + 1.0);
    [
        (c[0] * g + new_peak * (1.0 - g)).clamp(0.0, 1.0),
        (c[1] * g + new_peak * (1.0 - g)).clamp(0.0, 1.0),
        (c[2] * g + new_peak * (1.0 - g)).clamp(0.0, 1.0),
    ]
}

fn hdr_reinhard_extended(rgb: [f32; 3], white_point: f32) -> [f32; 3] {
    let luma = hdr_rec709_luma(rgb);
    if luma <= 1.0e-7 {
        return [0.0, 0.0, 0.0];
    }
    let lw = if white_point.is_finite() && white_point > 1.0e-3 {
        white_point
    } else {
        4.0
    };
    let lw2 = lw * lw;
    let luma_out = (luma * (1.0 + luma / lw2)) / (1.0 + luma);
    let scale = luma_out / luma;
    [
        (rgb[0] * scale).clamp(0.0, 1.0),
        (rgb[1] * scale).clamp(0.0, 1.0),
        (rgb[2] * scale).clamp(0.0, 1.0),
    ]
}

fn hdr_apply_tone_map(rgb: [f32; 3], op: HdrToneMapOp, reinhard_white_point: f32) -> [f32; 3] {
    let r = hdr_sanitize_non_negative(rgb[0]);
    let g = hdr_sanitize_non_negative(rgb[1]);
    let b = hdr_sanitize_non_negative(rgb[2]);
    match op {
        HdrToneMapOp::Linear => [r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0)],
        HdrToneMapOp::AcesFilmic => [
            hdr_aces_filmic_channel(r),
            hdr_aces_filmic_channel(g),
            hdr_aces_filmic_channel(b),
        ],
        HdrToneMapOp::AgX => hdr_agx_tone_map([r, g, b]),
        HdrToneMapOp::KhronosPbrNeutral => hdr_khronos_pbr_neutral([r, g, b]),
        HdrToneMapOp::ReinhardExtended => hdr_reinhard_extended([r, g, b], reinhard_white_point),
    }
}

fn hdr_reconstruct_normal_z(x_in: f32, y_in: f32, is_signed: bool, flip_green: bool) -> [f32; 3] {
    let x_raw = if x_in.is_finite() { x_in } else { 0.0 };
    let y_raw = if y_in.is_finite() { y_in } else { 0.0 };
    let nx = if is_signed {
        x_raw.clamp(-1.0, 1.0)
    } else {
        (x_raw * 2.0 - 1.0).clamp(-1.0, 1.0)
    };
    let mut ny = if is_signed {
        y_raw.clamp(-1.0, 1.0)
    } else {
        (y_raw * 2.0 - 1.0).clamp(-1.0, 1.0)
    };
    if flip_green {
        ny = -ny;
    }
    let nz = (1.0 - nx * nx - ny * ny).max(0.0).sqrt();
    let len = (nx * nx + ny * ny + nz * nz).sqrt();
    if len > 1.0e-6 {
        [nx / len, ny / len, nz / len]
    } else {
        [0.0, 0.0, 1.0]
    }
}

#[inline]
fn hdr_encode_display_channel(v: f32, srgb_output: bool, gamma: f32) -> f32 {
    let clamped = if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let has_gamma = gamma.is_finite() && gamma > 1.0e-3 && (gamma - 1.0).abs() > 1.0e-4;
    let adjusted = if has_gamma {
        if clamped <= 0.0 {
            0.0
        } else {
            clamped.powf(1.0 / gamma.max(1.0e-4)).clamp(0.0, 1.0)
        }
    } else {
        clamped
    };
    if srgb_output {
        hdr_linear_to_srgb(adjusted)
    } else {
        adjusted
    }
}

impl HdrInspectorParams {
    #[must_use]
    pub const fn to_gpu_params(&self) -> crate::data::GpuInspectorParams {
        let mut flags = 0u32;
        if self.srgb_output {
            flags |= crate::data::INSPECTOR_FLAG_SRGB_OUTPUT;
        }
        if self.source_srgb {
            flags |= crate::data::INSPECTOR_FLAG_SOURCE_SRGB;
        }
        if self.range_enabled {
            flags |= crate::data::INSPECTOR_FLAG_RANGE_ENABLED;
        }
        if self.snorm_remap {
            flags |= crate::data::INSPECTOR_FLAG_SNORM_REMAP;
        }
        if self.flip_normal_green {
            flags |= crate::data::INSPECTOR_FLAG_FLIP_NORMAL_GREEN;
        }
        if self.diagnostics.enabled {
            flags |= crate::data::INSPECTOR_FLAG_DIAG_ENABLED;
        }
        if self.diagnostics.highlight_nan {
            flags |= crate::data::INSPECTOR_FLAG_DIAG_NAN;
        }
        if self.diagnostics.highlight_inf {
            flags |= crate::data::INSPECTOR_FLAG_DIAG_INF;
        }
        if self.diagnostics.highlight_negative {
            flags |= crate::data::INSPECTOR_FLAG_DIAG_NEGATIVE;
        }
        if self.diagnostics.highlight_overexposed {
            flags |= crate::data::INSPECTOR_FLAG_DIAG_OVEREXPOSED;
        }

        crate::data::GpuInspectorParams {
            tone_map_op: self.tone_map as u32,
            channel_mode: self.channel_mode as u32,
            alpha_mode: self.alpha_mode as u32,
            normal_mode: self.normal_mode as u32,
            exposure_ev: self.exposure_ev,
            gamma: self.gamma,
            reinhard_white_point: self.reinhard_white_point,
            mip_level: self.mip_level,
            range_min: self.range_min,
            range_max: self.range_max,
            overexposure_threshold: self.diagnostics.overexposure_threshold,
            flags,
            _reserved: [0; 4],
        }
    }

    #[must_use]
    pub fn evaluate_texel(&self, raw_rgba: [f32; 4], frag_xy: [f32; 2]) -> [f32; 4] {
        let threshold = if self.diagnostics.overexposure_threshold.is_finite() {
            self.diagnostics.overexposure_threshold
        } else {
            1.0
        };
        let mut is_nan = false;
        let mut is_inf = false;
        let mut is_negative = false;
        let mut is_overexposed = false;
        for (idx, &v) in raw_rgba.iter().enumerate() {
            if v.is_nan() {
                is_nan = true;
            } else if v.is_infinite() {
                is_inf = true;
            } else if idx < 3 {
                if v < 0.0 {
                    is_negative = true;
                }
                if v > threshold {
                    is_overexposed = true;
                }
            }
        }
        if self.diagnostics.enabled {
            if self.diagnostics.highlight_nan && is_nan {
                return [1.0, 0.0, 1.0, 1.0];
            }
            if self.diagnostics.highlight_inf && is_inf {
                return [0.0, 1.0, 1.0, 1.0];
            }
            if self.diagnostics.highlight_negative && is_negative {
                return [72.0 / 255.0, 48.0 / 255.0, 1.0, 1.0];
            }
        }

        if self.normal_mode != HdrNormalMode::None {
            let (x_ch, y_ch) = match self.normal_mode {
                HdrNormalMode::RgReconstructZ => (raw_rgba[0], raw_rgba[1]),
                HdrNormalMode::Dxt5nm => (raw_rgba[3], raw_rgba[1]),
                HdrNormalMode::None => (0.0, 0.0),
            };
            let n = hdr_reconstruct_normal_z(x_ch, y_ch, self.snorm_remap, self.flip_normal_green);
            let disp = [n[0] * 0.5 + 0.5, n[1] * 0.5 + 0.5, n[2] * 0.5 + 0.5];
            return match self.channel_mode {
                HdrChannelMode::Rgba | HdrChannelMode::Rgb => [disp[0], disp[1], disp[2], 1.0],
                HdrChannelMode::Red => [disp[0], disp[0], disp[0], 1.0],
                HdrChannelMode::Green => [disp[1], disp[1], disp[1], 1.0],
                HdrChannelMode::Blue => [disp[2], disp[2], disp[2], 1.0],
                HdrChannelMode::Alpha => [1.0, 1.0, 1.0, 1.0],
                HdrChannelMode::Luma => {
                    let l = hdr_rec709_luma(disp).clamp(0.0, 1.0);
                    [l, l, l, 1.0]
                }
            };
        }

        let mut rgb = if self.source_srgb {
            [
                hdr_srgb_to_linear(raw_rgba[0]),
                hdr_srgb_to_linear(raw_rgba[1]),
                hdr_srgb_to_linear(raw_rgba[2]),
            ]
        } else {
            [raw_rgba[0], raw_rgba[1], raw_rgba[2]]
        };
        let mut alpha = if raw_rgba[3].is_finite() {
            raw_rgba[3].clamp(0.0, 1.0)
        } else {
            1.0
        };

        match self.alpha_mode {
            HdrAlphaMode::Opaque => {
                alpha = 1.0;
            }
            HdrAlphaMode::Premultiplied => {
                if alpha > 1.0e-5 {
                    let inv_a = 1.0 / alpha;
                    rgb[0] *= inv_a;
                    rgb[1] *= inv_a;
                    rgb[2] *= inv_a;
                } else {
                    rgb = [0.0, 0.0, 0.0];
                }
            }
            HdrAlphaMode::Straight => {}
        }

        if self.snorm_remap {
            rgb = [rgb[0] * 0.5 + 0.5, rgb[1] * 0.5 + 0.5, rgb[2] * 0.5 + 0.5];
        }

        if self.range_enabled {
            let span = self.range_max - self.range_min;
            if span.is_finite() && span.abs() > 1.0e-7 {
                let inv_span = 1.0 / span;
                rgb = [
                    (rgb[0] - self.range_min) * inv_span,
                    (rgb[1] - self.range_min) * inv_span,
                    (rgb[2] - self.range_min) * inv_span,
                ];
            }
        }

        let ev = self
            .exposure_ev
            .clamp(HDR_EXPOSURE_EV_MIN, HDR_EXPOSURE_EV_MAX);
        let exposure_scale = if ev.abs() > 1.0e-6 { ev.exp2() } else { 1.0 };
        rgb = [
            rgb[0] * exposure_scale,
            rgb[1] * exposure_scale,
            rgb[2] * exposure_scale,
        ];

        let mut out = match self.channel_mode {
            HdrChannelMode::Alpha => [alpha, alpha, alpha, 1.0],
            HdrChannelMode::Rgba => {
                let tm = hdr_apply_tone_map(rgb, self.tone_map, self.reinhard_white_point);
                [
                    hdr_encode_display_channel(tm[0], self.srgb_output, self.gamma),
                    hdr_encode_display_channel(tm[1], self.srgb_output, self.gamma),
                    hdr_encode_display_channel(tm[2], self.srgb_output, self.gamma),
                    alpha,
                ]
            }
            HdrChannelMode::Rgb => {
                let tm = hdr_apply_tone_map(rgb, self.tone_map, self.reinhard_white_point);
                [
                    hdr_encode_display_channel(tm[0], self.srgb_output, self.gamma),
                    hdr_encode_display_channel(tm[1], self.srgb_output, self.gamma),
                    hdr_encode_display_channel(tm[2], self.srgb_output, self.gamma),
                    1.0,
                ]
            }
            HdrChannelMode::Red => {
                let tm = hdr_apply_tone_map(rgb, self.tone_map, self.reinhard_white_point);
                let v = hdr_encode_display_channel(tm[0], self.srgb_output, self.gamma);
                [v, v, v, 1.0]
            }
            HdrChannelMode::Green => {
                let tm = hdr_apply_tone_map(rgb, self.tone_map, self.reinhard_white_point);
                let v = hdr_encode_display_channel(tm[1], self.srgb_output, self.gamma);
                [v, v, v, 1.0]
            }
            HdrChannelMode::Blue => {
                let tm = hdr_apply_tone_map(rgb, self.tone_map, self.reinhard_white_point);
                let v = hdr_encode_display_channel(tm[2], self.srgb_output, self.gamma);
                [v, v, v, 1.0]
            }
            HdrChannelMode::Luma => {
                let tm = hdr_apply_tone_map(rgb, self.tone_map, self.reinhard_white_point);
                let l = hdr_rec709_luma(tm);
                let v = hdr_encode_display_channel(l, self.srgb_output, self.gamma);
                [v, v, v, 1.0]
            }
        };

        if self.diagnostics.enabled && self.diagnostics.highlight_overexposed && is_overexposed {
            let px = frag_xy[0].floor() as i32;
            let py = frag_xy[1].floor() as i32;
            let stripe = ((px.wrapping_add(py)).div_euclid(4) & 1) == 0;
            if stripe {
                out = [1.0, 72.0 / 255.0, 24.0 / 255.0, 1.0];
            } else {
                out = [out[0] * 0.55, out[1] * 0.55, out[2] * 0.55, 1.0];
            }
        }

        out
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ImportedExternalTexture {
    pub bindless_slot: u32,
    pub image: ash::vk::Image,
    pub memory: ash::vk::DeviceMemory,
    pub view: ash::vk::ImageView,
    pub extent: (u32, u32),
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct SampledFormatSupport {
    pub sampled_image: bool,
    pub linear_filter: bool,
    pub is_depth: bool,
    pub is_srgb: bool,
}

impl SampledFormatSupport {
    #[must_use]
    pub const fn from_vk_properties(
        format: ash::vk::Format,
        props: ash::vk::FormatProperties,
    ) -> Self {
        let optimal = props.optimal_tiling_features;
        let is_depth = is_depth_format(format);
        let sampled_image =
            (optimal.as_raw() & ash::vk::FormatFeatureFlags::SAMPLED_IMAGE.as_raw()) != 0;
        let linear_filter = !is_depth
            && (optimal.as_raw()
                & ash::vk::FormatFeatureFlags::SAMPLED_IMAGE_FILTER_LINEAR.as_raw())
                != 0;
        Self {
            sampled_image,
            linear_filter,
            is_depth,
            is_srgb: is_srgb_format(format),
        }
    }

    #[must_use]
    pub const fn aspect_mask(self) -> ash::vk::ImageAspectFlags {
        if self.is_depth {
            ash::vk::ImageAspectFlags::DEPTH
        } else {
            ash::vk::ImageAspectFlags::COLOR
        }
    }
}

#[must_use]
pub const fn is_depth_format(format: ash::vk::Format) -> bool {
    matches!(
        format,
        ash::vk::Format::D16_UNORM
            | ash::vk::Format::X8_D24_UNORM_PACK32
            | ash::vk::Format::D32_SFLOAT
            | ash::vk::Format::D16_UNORM_S8_UINT
            | ash::vk::Format::D24_UNORM_S8_UINT
            | ash::vk::Format::D32_SFLOAT_S8_UINT
    )
}

#[must_use]
pub const fn is_srgb_format(format: ash::vk::Format) -> bool {
    matches!(
        format,
        ash::vk::Format::R8_SRGB
            | ash::vk::Format::R8G8_SRGB
            | ash::vk::Format::R8G8B8_SRGB
            | ash::vk::Format::B8G8R8_SRGB
            | ash::vk::Format::R8G8B8A8_SRGB
            | ash::vk::Format::B8G8R8A8_SRGB
            | ash::vk::Format::A8B8G8R8_SRGB_PACK32
            | ash::vk::Format::BC1_RGB_SRGB_BLOCK
            | ash::vk::Format::BC1_RGBA_SRGB_BLOCK
            | ash::vk::Format::BC2_SRGB_BLOCK
            | ash::vk::Format::BC3_SRGB_BLOCK
            | ash::vk::Format::BC7_SRGB_BLOCK
            | ash::vk::Format::ETC2_R8G8B8_SRGB_BLOCK
            | ash::vk::Format::ETC2_R8G8B8A1_SRGB_BLOCK
            | ash::vk::Format::ETC2_R8G8B8A8_SRGB_BLOCK
            | ash::vk::Format::ASTC_4X4_SRGB_BLOCK
            | ash::vk::Format::ASTC_5X4_SRGB_BLOCK
            | ash::vk::Format::ASTC_5X5_SRGB_BLOCK
            | ash::vk::Format::ASTC_6X5_SRGB_BLOCK
            | ash::vk::Format::ASTC_6X6_SRGB_BLOCK
            | ash::vk::Format::ASTC_8X5_SRGB_BLOCK
            | ash::vk::Format::ASTC_8X6_SRGB_BLOCK
            | ash::vk::Format::ASTC_8X8_SRGB_BLOCK
            | ash::vk::Format::ASTC_10X5_SRGB_BLOCK
            | ash::vk::Format::ASTC_10X6_SRGB_BLOCK
            | ash::vk::Format::ASTC_10X8_SRGB_BLOCK
            | ash::vk::Format::ASTC_10X10_SRGB_BLOCK
            | ash::vk::Format::ASTC_12X10_SRGB_BLOCK
            | ash::vk::Format::ASTC_12X12_SRGB_BLOCK
    )
}

#[must_use]
pub const fn image_aspect_for_sampled_format(format: ash::vk::Format) -> ash::vk::ImageAspectFlags {
    if is_depth_format(format) {
        ash::vk::ImageAspectFlags::DEPTH
    } else {
        ash::vk::ImageAspectFlags::COLOR
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct HeapLeaseId(pub u64);

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct HeapLeaseEntry<M> {
    key: u64,
    memory: M,
    allocation_size: u64,
    ref_count: usize,
    evicted: bool,
}

#[derive(Debug)]
pub struct ExternalHeapCache<M = ash::vk::DeviceMemory> {
    active_keys: std::collections::HashMap<u64, HeapLeaseId>,
    leases: std::collections::HashMap<HeapLeaseId, HeapLeaseEntry<M>>,
    next_lease_id: u64,
}

impl<M> Default for ExternalHeapCache<M> {
    fn default() -> Self {
        Self::new()
    }
}

impl<M> ExternalHeapCache<M> {
    #[must_use]
    pub fn new() -> Self {
        Self {
            active_keys: std::collections::HashMap::new(),
            leases: std::collections::HashMap::new(),
            next_lease_id: 1,
        }
    }

    #[must_use]
    pub fn active_key_count(&self) -> usize {
        self.active_keys.len()
    }

    #[must_use]
    pub fn live_lease_count(&self) -> usize {
        self.leases.len()
    }

    #[must_use]
    pub fn lease_ref_count(&self, lease_id: HeapLeaseId) -> Option<usize> {
        self.leases.get(&lease_id).map(|e| e.ref_count)
    }

    #[must_use]
    pub fn key_ref_count(&self, key: u64) -> Option<usize> {
        let lease_id = self.active_keys.get(&key).copied()?;
        self.lease_ref_count(lease_id)
    }

    #[must_use]
    pub fn key_allocation_size(&self, key: u64) -> Option<u64> {
        let lease_id = self.active_keys.get(&key).copied()?;
        self.leases.get(&lease_id).map(|e| e.allocation_size)
    }

    #[must_use]
    pub fn cached_bytes(&self) -> u64 {
        self.leases
            .values()
            .fold(0u64, |acc, e| acc.saturating_add(e.allocation_size))
    }

    pub fn acquire_or_insert<E>(
        &mut self,
        key: u64,
        create: impl FnOnce() -> Result<(M, u64), E>,
    ) -> Result<(HeapLeaseId, M), E>
    where
        M: Copy,
    {
        if let Some(&lease_id) = self.active_keys.get(&key)
            && let Some(entry) = self.leases.get_mut(&lease_id)
        {
            entry.ref_count = entry.ref_count.saturating_add(1);
            return Ok((lease_id, entry.memory));
        }

        let (memory, allocation_size) = create()?;
        let lease_id = HeapLeaseId(self.next_lease_id);
        self.next_lease_id = self.next_lease_id.wrapping_add(1).max(1);
        self.leases.insert(
            lease_id,
            HeapLeaseEntry {
                key,
                memory,
                allocation_size,
                ref_count: 1,
                evicted: false,
            },
        );
        self.active_keys.insert(key, lease_id);
        Ok((lease_id, memory))
    }

    pub fn release_lease(&mut self, lease_id: HeapLeaseId) -> Option<M> {
        let should_remove = {
            let entry = self.leases.get_mut(&lease_id)?;
            entry.ref_count = entry.ref_count.saturating_sub(1);
            entry.ref_count == 0 && entry.evicted
        };
        if should_remove {
            self.leases.remove(&lease_id).map(|e| e.memory)
        } else {
            None
        }
    }

    pub fn evict_heaps(&mut self, keys: &[u64]) -> Vec<M> {
        let mut ready_to_free = Vec::new();
        for &key in keys {
            let Some(lease_id) = self.active_keys.remove(&key) else {
                continue;
            };
            let free_now = if let Some(entry) = self.leases.get_mut(&lease_id) {
                entry.evicted = true;
                entry.ref_count == 0
            } else {
                false
            };
            if free_now && let Some(entry) = self.leases.remove(&lease_id) {
                ready_to_free.push(entry.memory);
            }
        }
        ready_to_free
    }

    pub fn drain_all(&mut self) -> Vec<M> {
        self.active_keys.clear();
        self.leases.drain().map(|(_, entry)| entry.memory).collect()
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct ExternalMemoryImporter;

impl ExternalMemoryImporter {
    #[must_use]
    pub const fn vk_handle_type(
        kind: ExternalMemoryHandleKind,
    ) -> ash::vk::ExternalMemoryHandleTypeFlags {
        match kind {
            ExternalMemoryHandleKind::OpaqueWin32 => {
                ash::vk::ExternalMemoryHandleTypeFlags::OPAQUE_WIN32
            }
            ExternalMemoryHandleKind::OpaqueWin32Kmt => {
                ash::vk::ExternalMemoryHandleTypeFlags::OPAQUE_WIN32_KMT
            }
            ExternalMemoryHandleKind::D3D11Texture => {
                ash::vk::ExternalMemoryHandleTypeFlags::D3D11_TEXTURE
            }
            ExternalMemoryHandleKind::D3D11TextureKmt => {
                ash::vk::ExternalMemoryHandleTypeFlags::D3D11_TEXTURE_KMT
            }
            ExternalMemoryHandleKind::D3D12Resource => {
                ash::vk::ExternalMemoryHandleTypeFlags::D3D12_RESOURCE
            }
            ExternalMemoryHandleKind::D3D12Heap => {
                ash::vk::ExternalMemoryHandleTypeFlags::D3D12_HEAP
            }
        }
    }

    #[must_use]
    pub fn probe_sampled_format_support(
        gpu: &crate::device::Gpu,
        format: ash::vk::Format,
    ) -> SampledFormatSupport {
        if format == ash::vk::Format::UNDEFINED {
            return SampledFormatSupport::default();
        }
        // SAFETY: `gpu.physical` 为已初始化的有效物理设备句柄。
        let props = unsafe {
            gpu.instance
                .get_physical_device_format_properties(gpu.physical, format)
        };
        SampledFormatSupport::from_vk_properties(format, props)
    }

    #[must_use]
    pub const fn is_supported_sampled_format(format: ash::vk::Format) -> bool {
        format.as_raw() != ash::vk::Format::UNDEFINED.as_raw()
    }

    pub fn prepare_import(
        desc: &ExternalImageDesc,
    ) -> Result<(ash::vk::Format, ash::vk::ExternalMemoryHandleTypeFlags), &'static str> {
        desc.validate()?;
        let format = ash::vk::Format::from_raw(desc.vk_format_raw);
        let handle_type = Self::vk_handle_type(desc.handle_kind);
        Ok((format, handle_type))
    }

    pub fn prepare_sampled_import(
        desc: &ExternalImageDesc,
    ) -> Result<(ash::vk::Format, ash::vk::ExternalMemoryHandleTypeFlags), &'static str> {
        Self::prepare_import(desc)
    }

    pub fn prepare_sampled_import_for_gpu(
        gpu: &crate::device::Gpu,
        desc: &ExternalImageDesc,
    ) -> Result<
        (
            ash::vk::Format,
            ash::vk::ExternalMemoryHandleTypeFlags,
            SampledFormatSupport,
        ),
        crate::device::GpuError,
    > {
        let (format, handle_type) = Self::prepare_import(desc)
            .map_err(|msg| crate::device::GpuError::InvalidArgument(msg.to_string()))?;
        let support = Self::probe_sampled_format_support(gpu, format);
        if !support.sampled_image {
            return Err(crate::device::GpuError::InvalidArgument(format!(
                "physical device does not support OPTIMAL SAMPLED_IMAGE for external format {format:?}"
            )));
        }
        Ok((format, handle_type, support))
    }

    #[cfg(windows)]
    pub fn import_win32_semaphore(
        gpu: &crate::device::Gpu,
        desc: &ExternalSemaphoreDesc,
    ) -> Result<ImportedExternalSemaphore, crate::device::GpuError> {
        use crate::device::GpuError;
        use ash::vk;

        if !gpu.features.external_semaphore_win32 {
            return Err(GpuError::UnsupportedFeatures(vec![
                "VK_KHR_external_semaphore_win32",
            ]));
        }
        desc.validate()
            .map_err(|msg| GpuError::InvalidArgument(msg.to_string()))?;

        // SAFETY: 已校验 `VK_KHR_external_semaphore_win32` 扩展已启用且句柄非空，
        // 若导入失败立即销毁刚创建的信号量避免泄漏。
        unsafe {
            let semaphore = gpu
                .device
                .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
                .map_err(GpuError::from)?;
            let ext_sem =
                ash::khr::external_semaphore_win32::Device::new(&gpu.instance, &gpu.device);
            let flags = if desc.temporary {
                vk::SemaphoreImportFlags::TEMPORARY
            } else {
                vk::SemaphoreImportFlags::empty()
            };
            let import_info = vk::ImportSemaphoreWin32HandleInfoKHR::default()
                .semaphore(semaphore)
                .flags(flags)
                .handle_type(desc.handle_kind.vk_handle_type())
                .handle(desc.raw_handle as vk::HANDLE);
            if let Err(err) = ext_sem.import_semaphore_win32_handle(&import_info) {
                gpu.device.destroy_semaphore(semaphore, None);
                return Err(GpuError::from(err));
            }
            Ok(ImportedExternalSemaphore {
                semaphore,
                handle_kind: desc.handle_kind,
            })
        }
    }

    #[cfg(not(windows))]
    pub fn import_win32_semaphore(
        _gpu: &crate::device::Gpu,
        _desc: &ExternalSemaphoreDesc,
    ) -> Result<ImportedExternalSemaphore, crate::device::GpuError> {
        Err(crate::device::GpuError::UnsupportedFeatures(vec![
            "VK_KHR_external_semaphore_win32",
        ]))
    }

    #[cfg(windows)]
    pub(crate) fn import_win32_image_and_memory(
        gpu: &crate::device::Gpu,
        desc: &ExternalImageDesc,
        image_flags: ash::vk::ImageCreateFlags,
        usage: ash::vk::ImageUsageFlags,
    ) -> Result<RawImportedWin32Image, crate::device::GpuError> {
        use crate::device::GpuError;
        use ash::vk;

        if !gpu.features.external_memory_win32 {
            return Err(GpuError::UnsupportedFeatures(vec![
                "VK_KHR_external_memory_win32",
            ]));
        }
        let (vk_format, handle_type) =
            Self::prepare_import(desc).map_err(|msg| GpuError::InvalidArgument(msg.to_string()))?;

        // SAFETY: 已校验设备启用 `VK_KHR_external_memory_win32` 且描述符参数合法；
        // 导入前先查询物理设备外部图像格式支持与尺寸上限，失败时完整回滚已创建对象。
        unsafe {
            let merged_flags = image_flags | desc.resolved_vk_image_flags();
            let merged_usage = usage | vk::ImageUsageFlags::from_raw(desc.vk_usage_flags_raw);
            let image_type = desc.resolved_vk_image_type();
            let tiling = desc.resolved_vk_tiling();
            let samples = desc.resolved_vk_samples();
            let mut ext_fmt_info =
                vk::PhysicalDeviceExternalImageFormatInfo::default().handle_type(handle_type);
            let fmt_info = vk::PhysicalDeviceImageFormatInfo2::default()
                .format(vk_format)
                .ty(image_type)
                .tiling(tiling)
                .usage(merged_usage)
                .flags(merged_flags)
                .push_next(&mut ext_fmt_info);
            let mut ext_fmt_props = vk::ExternalImageFormatProperties::default();
            let mut fmt_props = vk::ImageFormatProperties2::default().push_next(&mut ext_fmt_props);
            if let Err(err) = gpu.instance.get_physical_device_image_format_properties2(
                gpu.physical,
                &fmt_info,
                &mut fmt_props,
            ) {
                return Err(GpuError::InvalidArgument(format!(
                    "physical device does not support importing external format {vk_format:?} ({handle_type:?}): {err:?}"
                )));
            }
            let max_extent = fmt_props.image_format_properties.max_extent;
            let max_mips = fmt_props.image_format_properties.max_mip_levels;
            let max_layers = fmt_props.image_format_properties.max_array_layers;
            let ext_features = ext_fmt_props
                .external_memory_properties
                .external_memory_features;
            if !ext_features.contains(vk::ExternalMemoryFeatureFlags::IMPORTABLE) {
                return Err(GpuError::InvalidArgument(format!(
                    "external format {vk_format:?} ({handle_type:?}) lacks IMPORTABLE feature"
                )));
            }
            if desc.width > max_extent.width || desc.height > max_extent.height {
                return Err(GpuError::InvalidArgument(format!(
                    "external image extent {}x{} exceeds driver limit {}x{}",
                    desc.width, desc.height, max_extent.width, max_extent.height
                )));
            }
            if desc.mip_levels > max_mips {
                return Err(GpuError::InvalidArgument(format!(
                    "external image mip_levels {} exceeds driver limit {max_mips}",
                    desc.mip_levels
                )));
            }
            if desc.array_layers > max_layers {
                return Err(GpuError::InvalidArgument(format!(
                    "external image array_layers {} exceeds driver limit {max_layers}",
                    desc.array_layers
                )));
            }

            let device = &gpu.device;
            let mut ext_image_info =
                vk::ExternalMemoryImageCreateInfo::default().handle_types(handle_type);
            let image = device
                .create_image(
                    &vk::ImageCreateInfo::default()
                        .flags(merged_flags)
                        .image_type(image_type)
                        .format(vk_format)
                        .extent(vk::Extent3D {
                            width: desc.width,
                            height: desc.height,
                            depth: 1,
                        })
                        .mip_levels(desc.mip_levels)
                        .array_layers(desc.array_layers)
                        .samples(samples)
                        .tiling(tiling)
                        .usage(merged_usage)
                        .initial_layout(vk::ImageLayout::UNDEFINED)
                        .push_next(&mut ext_image_info),
                    None,
                )
                .map_err(GpuError::from)?;

            let requirements = device.get_image_memory_requirements(image);
            if desc.memory_offset > 0
                && requirements.alignment > 0
                && desc.memory_offset % requirements.alignment != 0
            {
                device.destroy_image(image, None);
                return Err(GpuError::InvalidArgument(format!(
                    "external memory_offset {} is not aligned to required alignment {}",
                    desc.memory_offset, requirements.alignment
                )));
            }
            let mut allowed_type_bits = requirements.memory_type_bits;
            let is_opaque = matches!(
                handle_type,
                vk::ExternalMemoryHandleTypeFlags::OPAQUE_WIN32
                    | vk::ExternalMemoryHandleTypeFlags::OPAQUE_WIN32_KMT
            );
            if !is_opaque {
                let ext_win32 = ash::khr::external_memory_win32::Device::new(&gpu.instance, device);
                let mut handle_props = vk::MemoryWin32HandlePropertiesKHR::default();
                if let Err(err) = ext_win32.get_memory_win32_handle_properties(
                    handle_type,
                    desc.raw_handle as vk::HANDLE,
                    &mut handle_props,
                ) {
                    device.destroy_image(image, None);
                    return Err(GpuError::from(err));
                }
                allowed_type_bits &= handle_props.memory_type_bits;
            }
            let Some(type_index) = gpu.external_memory_type_index_for_bits(allowed_type_bits)
            else {
                device.destroy_image(image, None);
                return Err(GpuError::Allocation(
                    "no driver-compatible memory type for imported Win32 external image".into(),
                ));
            };

            let mut import_win32 = vk::ImportMemoryWin32HandleInfoKHR::default()
                .handle_type(handle_type)
                .handle(desc.raw_handle as vk::HANDLE);
            let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(image);
            let alloc_size = requirements
                .size
                .saturating_add(desc.memory_offset)
                .max(desc.allocation_size);
            let mut alloc_info = vk::MemoryAllocateInfo::default()
                .allocation_size(alloc_size)
                .memory_type_index(type_index)
                .push_next(&mut import_win32);
            if desc.should_use_dedicated_allocation() {
                alloc_info = alloc_info.push_next(&mut dedicated);
            }

            let memory = match device.allocate_memory(&alloc_info, None) {
                Ok(mem) => mem,
                Err(err) => {
                    device.destroy_image(image, None);
                    return Err(GpuError::from(err));
                }
            };
            if let Err(err) = device.bind_image_memory(image, memory, desc.memory_offset) {
                device.destroy_image(image, None);
                device.free_memory(memory, None);
                return Err(GpuError::from(err));
            }

            Ok(RawImportedWin32Image {
                image,
                memory,
                vk_format,
            })
        }
    }

    #[cfg(not(windows))]
    #[expect(
        dead_code,
        reason = "Keep unified internal signature on non-Windows for cfg callers"
    )]
    pub(crate) fn import_win32_image_and_memory(
        _gpu: &crate::device::Gpu,
        _desc: &ExternalImageDesc,
        _image_flags: ash::vk::ImageCreateFlags,
        _usage: ash::vk::ImageUsageFlags,
    ) -> Result<RawImportedWin32Image, crate::device::GpuError> {
        Err(crate::device::GpuError::UnsupportedFeatures(vec![
            "VK_KHR_external_memory_win32",
        ]))
    }

    #[cfg(windows)]
    pub(crate) fn import_win32_sampled_image_non_blocking(
        gpu: &crate::device::Gpu,
        desc: &ExternalImageDesc,
        heap_cache: &mut ExternalHeapCache,
    ) -> Result<ImportedNonBlockingWin32Image, crate::device::GpuError> {
        use crate::device::GpuError;
        use ash::vk;

        if !gpu.features.external_memory_win32 {
            return Err(GpuError::UnsupportedFeatures(vec![
                "VK_KHR_external_memory_win32",
            ]));
        }
        let (vk_format, handle_type, support) = Self::prepare_sampled_import_for_gpu(gpu, desc)?;

        // SAFETY: 已校验扩展、格式采样特性与描述符；任一步骤失败均完整回滚图像与堆引用。
        unsafe {
            let image_flags = desc.resolved_vk_image_flags();
            let usage = desc.resolved_vk_usage_flags() | vk::ImageUsageFlags::SAMPLED;
            let image_type = desc.resolved_vk_image_type();
            let tiling = desc.resolved_vk_tiling();
            let samples = desc.resolved_vk_samples();
            let mut ext_fmt_info =
                vk::PhysicalDeviceExternalImageFormatInfo::default().handle_type(handle_type);
            let fmt_info = vk::PhysicalDeviceImageFormatInfo2::default()
                .format(vk_format)
                .ty(image_type)
                .tiling(tiling)
                .usage(usage)
                .flags(image_flags)
                .push_next(&mut ext_fmt_info);
            let mut ext_fmt_props = vk::ExternalImageFormatProperties::default();
            let mut fmt_props = vk::ImageFormatProperties2::default().push_next(&mut ext_fmt_props);
            if let Err(err) = gpu.instance.get_physical_device_image_format_properties2(
                gpu.physical,
                &fmt_info,
                &mut fmt_props,
            ) {
                return Err(GpuError::InvalidArgument(format!(
                    "physical device does not support importing external format {vk_format:?} ({handle_type:?}): {err:?}"
                )));
            }
            let max_extent = fmt_props.image_format_properties.max_extent;
            let max_mips = fmt_props.image_format_properties.max_mip_levels;
            let max_layers = fmt_props.image_format_properties.max_array_layers;
            let ext_features = ext_fmt_props
                .external_memory_properties
                .external_memory_features;
            if !ext_features.contains(vk::ExternalMemoryFeatureFlags::IMPORTABLE) {
                return Err(GpuError::InvalidArgument(format!(
                    "external format {vk_format:?} ({handle_type:?}) lacks IMPORTABLE feature"
                )));
            }
            if desc.width > max_extent.width || desc.height > max_extent.height {
                return Err(GpuError::InvalidArgument(format!(
                    "external image extent {}x{} exceeds driver limit {}x{}",
                    desc.width, desc.height, max_extent.width, max_extent.height
                )));
            }
            if desc.mip_levels > max_mips || desc.array_layers > max_layers {
                return Err(GpuError::InvalidArgument(format!(
                    "external image mips/layers {}/{} exceed driver limit {max_mips}/{max_layers}",
                    desc.mip_levels, desc.array_layers
                )));
            }

            let device = &gpu.device;
            let mut ext_image_info =
                vk::ExternalMemoryImageCreateInfo::default().handle_types(handle_type);
            let image = device
                .create_image(
                    &vk::ImageCreateInfo::default()
                        .flags(image_flags)
                        .image_type(image_type)
                        .format(vk_format)
                        .extent(vk::Extent3D {
                            width: desc.width,
                            height: desc.height,
                            depth: 1,
                        })
                        .mip_levels(desc.mip_levels)
                        .array_layers(desc.array_layers)
                        .samples(samples)
                        .tiling(tiling)
                        .usage(usage)
                        .initial_layout(vk::ImageLayout::UNDEFINED)
                        .push_next(&mut ext_image_info),
                    None,
                )
                .map_err(GpuError::from)?;

            let requirements = device.get_image_memory_requirements(image);
            if desc.memory_offset > 0
                && requirements.alignment > 0
                && desc.memory_offset % requirements.alignment != 0
            {
                device.destroy_image(image, None);
                return Err(GpuError::InvalidArgument(format!(
                    "external memory_offset {} is not aligned to required alignment {}",
                    desc.memory_offset, requirements.alignment
                )));
            }

            let mut allowed_type_bits = requirements.memory_type_bits;
            let is_opaque = matches!(
                handle_type,
                vk::ExternalMemoryHandleTypeFlags::OPAQUE_WIN32
                    | vk::ExternalMemoryHandleTypeFlags::OPAQUE_WIN32_KMT
            );
            if !is_opaque {
                let ext_win32 = ash::khr::external_memory_win32::Device::new(&gpu.instance, device);
                let mut handle_props = vk::MemoryWin32HandlePropertiesKHR::default();
                if let Err(err) = ext_win32.get_memory_win32_handle_properties(
                    handle_type,
                    desc.raw_handle as vk::HANDLE,
                    &mut handle_props,
                ) {
                    device.destroy_image(image, None);
                    return Err(GpuError::from(err));
                }
                allowed_type_bits &= handle_props.memory_type_bits;
            }
            let Some(type_index) = gpu.external_memory_type_index_for_bits(allowed_type_bits)
            else {
                device.destroy_image(image, None);
                return Err(GpuError::Allocation(
                    "no driver-compatible memory type for imported Win32 external image".into(),
                ));
            };

            let required_end = requirements.size.saturating_add(desc.memory_offset);
            let alloc_size = required_end.max(desc.allocation_size);

            let (memory, heap_lease) = if let Some(cache_key) = desc.heap_cache_key {
                if let Some(cached_size) = heap_cache.key_allocation_size(cache_key)
                    && (desc.memory_offset >= cached_size
                        || required_end > cached_size
                        || desc.allocation_size > cached_size)
                {
                    device.destroy_image(image, None);
                    return Err(GpuError::InvalidArgument(format!(
                        "external heap cache key {cache_key:#x} has size {cached_size} bytes, \
                         insufficient for offset {} + image size {} (desc allocation_size {})",
                        desc.memory_offset, requirements.size, desc.allocation_size
                    )));
                }
                match heap_cache.acquire_or_insert(cache_key, || {
                    let mut import_win32 = vk::ImportMemoryWin32HandleInfoKHR::default()
                        .handle_type(handle_type)
                        .handle(desc.raw_handle as vk::HANDLE);
                    let alloc_info = vk::MemoryAllocateInfo::default()
                        .allocation_size(alloc_size)
                        .memory_type_index(type_index)
                        .push_next(&mut import_win32);
                    let mem = device
                        .allocate_memory(&alloc_info, None)
                        .map_err(GpuError::from)?;
                    Ok((mem, alloc_size))
                }) {
                    Ok((lease_id, mem)) => (mem, Some(lease_id)),
                    Err(err) => {
                        device.destroy_image(image, None);
                        return Err(err);
                    }
                }
            } else {
                let mut import_win32 = vk::ImportMemoryWin32HandleInfoKHR::default()
                    .handle_type(handle_type)
                    .handle(desc.raw_handle as vk::HANDLE);
                let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(image);
                let mut alloc_info = vk::MemoryAllocateInfo::default()
                    .allocation_size(alloc_size)
                    .memory_type_index(type_index)
                    .push_next(&mut import_win32);
                if desc.should_use_dedicated_allocation() {
                    alloc_info = alloc_info.push_next(&mut dedicated);
                }
                match device.allocate_memory(&alloc_info, None) {
                    Ok(mem) => (mem, None),
                    Err(err) => {
                        device.destroy_image(image, None);
                        return Err(GpuError::from(err));
                    }
                }
            };

            let cleanup_memory =
                |heap_cache: &mut ExternalHeapCache,
                 memory: vk::DeviceMemory,
                 heap_lease: Option<HeapLeaseId>| {
                    if let Some(lease_id) = heap_lease {
                        if let Some(freed) = heap_cache.release_lease(lease_id) {
                            device.free_memory(freed, None);
                        }
                    } else {
                        device.free_memory(memory, None);
                    }
                };

            if let Err(err) = device.bind_image_memory(image, memory, desc.memory_offset) {
                device.destroy_image(image, None);
                cleanup_memory(heap_cache, memory, heap_lease);
                return Err(GpuError::from(err));
            }

            let view = match device.create_image_view(
                &vk::ImageViewCreateInfo::default()
                    .image(image)
                    .view_type(vk::ImageViewType::TYPE_2D)
                    .format(vk_format)
                    .subresource_range(
                        vk::ImageSubresourceRange::default()
                            .aspect_mask(support.aspect_mask())
                            .level_count(desc.mip_levels)
                            .layer_count(1),
                    ),
                None,
            ) {
                Ok(v) => v,
                Err(err) => {
                    device.destroy_image(image, None);
                    cleanup_memory(heap_cache, memory, heap_lease);
                    return Err(GpuError::from(err));
                }
            };

            Ok(ImportedNonBlockingWin32Image {
                image,
                memory,
                heap_lease,
                view,
                support,
                mip_levels: desc.mip_levels,
                array_layers: desc.array_layers,
            })
        }
    }

    #[cfg(not(windows))]
    pub(crate) fn import_win32_sampled_image_non_blocking(
        _gpu: &crate::device::Gpu,
        _desc: &ExternalImageDesc,
        _heap_cache: &mut ExternalHeapCache,
    ) -> Result<ImportedNonBlockingWin32Image, crate::device::GpuError> {
        Err(crate::device::GpuError::UnsupportedFeatures(vec![
            "VK_KHR_external_memory_win32",
        ]))
    }

    #[cfg(windows)]
    pub(crate) fn import_win32_sampled_image_synced(
        gpu: &crate::device::Gpu,
        desc: &ExternalImageDesc,
        sync: Option<Win32ExternalSyncBinding>,
    ) -> Result<(ash::vk::Image, ash::vk::DeviceMemory, ash::vk::ImageView), crate::device::GpuError>
    {
        use crate::device::GpuError;
        use ash::vk;

        if let Some(binding) = sync {
            binding.check_supported(gpu.win32_external_sync_capabilities())?;
            binding
                .validate()
                .map_err(|msg| GpuError::InvalidArgument(msg.to_string()))?;
        }
        let (_, _, support) = Self::prepare_sampled_import_for_gpu(gpu, desc)?;

        let raw = Self::import_win32_image_and_memory(
            gpu,
            desc,
            vk::ImageCreateFlags::empty(),
            vk::ImageUsageFlags::SAMPLED,
        )?;
        // SAFETY: `raw.image` 与 `raw.memory` 已成功绑定，失败时立即销毁视图、图像与显存。
        // `u_atlas_rgba[]` 在 `uber.frag` 中为 `sampler2D`，多图层资源仅绑定 slice 0 为 `TYPE_2D`。
        unsafe {
            let view = match gpu.device.create_image_view(
                &vk::ImageViewCreateInfo::default()
                    .image(raw.image)
                    .view_type(vk::ImageViewType::TYPE_2D)
                    .format(raw.vk_format)
                    .subresource_range(
                        vk::ImageSubresourceRange::default()
                            .aspect_mask(support.aspect_mask())
                            .level_count(desc.mip_levels)
                            .layer_count(1),
                    ),
                None,
            ) {
                Ok(v) => v,
                Err(err) => {
                    gpu.device.destroy_image(raw.image, None);
                    gpu.device.free_memory(raw.memory, None);
                    return Err(GpuError::from(err));
                }
            };

            let imported_semaphore = match sync {
                Some(Win32ExternalSyncBinding::ExternalSemaphore(sem_desc)) => {
                    match Self::import_win32_semaphore(gpu, &sem_desc) {
                        Ok(sem) => Some(sem),
                        Err(err) => {
                            gpu.device.destroy_image_view(view, None);
                            gpu.device.destroy_image(raw.image, None);
                            gpu.device.free_memory(raw.memory, None);
                            return Err(err);
                        }
                    }
                }
                _ => None,
            };

            let barrier = [vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::TOP_OF_PIPE)
                .src_access_mask(vk::AccessFlags2::NONE)
                .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                .src_queue_family_index(vk::QUEUE_FAMILY_EXTERNAL)
                .dst_queue_family_index(gpu.families.graphics)
                .image(raw.image)
                .subresource_range(
                    vk::ImageSubresourceRange::default()
                        .aspect_mask(support.aspect_mask())
                        .level_count(desc.mip_levels)
                        .layer_count(desc.array_layers),
                )];
            let cmd = match gpu.begin_single_time() {
                Ok(cmd) => cmd,
                Err(err) => {
                    if let Some(sem) = imported_semaphore {
                        gpu.device.destroy_semaphore(sem.semaphore, None);
                    }
                    gpu.device.destroy_image_view(view, None);
                    gpu.device.destroy_image(raw.image, None);
                    gpu.device.free_memory(raw.memory, None);
                    return Err(err);
                }
            };
            gpu.device.cmd_pipeline_barrier2(
                *cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&barrier),
            );
            let submit_result = match (sync, imported_semaphore) {
                (Some(Win32ExternalSyncBinding::KeyedMutex(km)), _) => cmd.finish_with_keyed_mutex(
                    raw.memory,
                    km.acquire_key,
                    km.release_key,
                    km.timeout_ms,
                ),
                (Some(Win32ExternalSyncBinding::ExternalSemaphore(_)), Some(sem)) => cmd
                    .finish_with_wait_semaphore(
                        sem.semaphore,
                        vk::PipelineStageFlags::ALL_COMMANDS,
                    ),
                _ => gpu.end_single_time(cmd),
            };
            if let Some(sem) = imported_semaphore {
                gpu.device.destroy_semaphore(sem.semaphore, None);
            }
            if let Err(err) = submit_result {
                gpu.device.destroy_image_view(view, None);
                gpu.device.destroy_image(raw.image, None);
                gpu.device.free_memory(raw.memory, None);
                return Err(err);
            }
            Ok((raw.image, raw.memory, view))
        }
    }
}

#[cfg_attr(
    not(windows),
    expect(dead_code, reason = "Placeholder struct on non-Windows platforms")
)]
pub(crate) struct RawImportedWin32Image {
    pub(crate) image: ash::vk::Image,
    pub(crate) memory: ash::vk::DeviceMemory,
    pub(crate) vk_format: ash::vk::Format,
}

pub(crate) struct ImportedNonBlockingWin32Image {
    pub(crate) image: ash::vk::Image,
    pub(crate) memory: ash::vk::DeviceMemory,
    pub(crate) heap_lease: Option<HeapLeaseId>,
    pub(crate) view: ash::vk::ImageView,
    pub(crate) support: SampledFormatSupport,
    pub(crate) mip_levels: u32,
    pub(crate) array_layers: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extended_external_slots_allocate_all_256_and_reclaim() {
        let mut slots = ExtendedExternalSlots::new(64);
        assert_eq!(slots.capacity(), EXTENDED_EXTERNAL_SLOTS);
        assert_eq!(slots.used(), 0);

        let mut allocated = Vec::new();
        while let Some(s) = slots.allocate() {
            assert!(slots.owns(s));
            allocated.push(s);
        }
        assert_eq!(allocated.len(), EXTENDED_EXTERNAL_SLOTS as usize);
        assert_eq!(slots.used(), EXTENDED_EXTERNAL_SLOTS);
        assert_eq!(slots.allocate(), None);

        assert!(slots.release(allocated[137]));
        assert!(!slots.release(allocated[137]));
        assert_eq!(slots.used(), EXTENDED_EXTERNAL_SLOTS - 1);
        assert_eq!(slots.allocate(), Some(allocated[137]));
    }

    #[test]
    fn texture_inspector_channel_mask_and_exposure_work() {
        let mut params = TextureInspectorParams {
            channel_mask: ChannelMask::Red,
            exposure: 1.0,
            ..Default::default()
        };
        let out = params.evaluate_texel([0.25, 0.8, 0.1, 0.5]);
        assert!((out[0] - 0.5).abs() < 1e-5);
        assert_eq!(out[0], out[1]);
        assert_eq!(out[1], out[2]);
        assert_eq!(out[3], 1.0);

        params.channel_mask = ChannelMask::Alpha;
        let alpha_out = params.evaluate_texel([0.25, 0.8, 0.1, 0.4]);
        assert!((alpha_out[0] - 0.4).abs() < 1e-5);
    }

    #[test]
    fn external_image_desc_validates_parameters() {
        let valid = ExternalImageDesc {
            width: 1920,
            height: 1080,
            mip_levels: 1,
            array_layers: 1,
            vk_format_raw: 37,
            handle_kind: ExternalMemoryHandleKind::D3D11Texture,
            raw_handle: 0x1234,
            allocation_size: 1920 * 1080 * 4,
            memory_offset: 0,
            heap_cache_key: None,
            vk_image_flags_raw: 0,
            vk_usage_flags_raw: 0,
            vk_tiling_raw: ash::vk::ImageTiling::OPTIMAL.as_raw(),
            vk_samples_raw: ash::vk::SampleCountFlags::TYPE_1.as_raw(),
            vk_image_type_raw: ash::vk::ImageType::TYPE_2D.as_raw(),
        };
        assert!(valid.validate().is_ok());
        assert!(valid.handle_kind.requires_dedicated_allocation());

        let invalid = ExternalImageDesc {
            raw_handle: 0,
            ..valid
        };
        assert!(invalid.validate().is_err());
    }

    #[test]
    fn texture_inspector_params_builds_gpu_payload() {
        let params = TextureInspectorParams {
            channel_mask: ChannelMask::Rgb,
            exposure: 1.5,
            gamma: 2.2,
            mip_level: 2.0,
            range_min: 0.1,
            range_max: 4.0,
            ..Default::default()
        };
        let payload = params.to_gpu_payload(
            [0.0, 0.0],
            [1.0, 1.0],
            crate::data::ExternalTextureFilter::Nearest,
            crate::pipeline::TextureAddressMode::ClampToEdge,
            true,
        );
        assert!(payload.image_linear_input());
        assert!(payload.image_has_inspector_params());
        assert_ne!(payload.flags & crate::data::IMAGE_FLAG_DISABLE_ALPHA, 0);
        assert_eq!(payload.image_inspector_range(), (0.1, 4.0));
        assert_eq!(payload.image_inspector_exposure(), 1.5);
        assert_eq!(payload.image_inspector_gamma(), 2.2);
        assert_eq!(payload.image_inspector_mip_level(), 2.0);
    }

    #[test]
    fn hdr_inspector_params_to_gpu_params_and_tone_maps_work() {
        let mut params = HdrInspectorParams {
            tone_map: HdrToneMapOp::ReinhardExtended,
            reinhard_white_point: 6.0,
            exposure_ev: 1.5,
            gamma: 2.2,
            srgb_output: true,
            source_srgb: true,
            range_enabled: true,
            range_min: 0.1,
            range_max: 2.5,
            mip_level: 3.0,
            channel_mode: HdrChannelMode::Rgb,
            alpha_mode: HdrAlphaMode::Premultiplied,
            snorm_remap: true,
            normal_mode: HdrNormalMode::Dxt5nm,
            flip_normal_green: true,
            diagnostics: HdrDiagnosticsConfig {
                enabled: true,
                highlight_nan: true,
                highlight_inf: true,
                highlight_negative: true,
                highlight_overexposed: true,
                overexposure_threshold: 1.5,
            },
        };
        let gpu = params.to_gpu_params();
        assert_eq!(
            gpu.tone_map_op,
            crate::data::INSPECTOR_TONEMAP_REINHARD_EXTENDED
        );
        assert_eq!(gpu.channel_mode, crate::data::INSPECTOR_CHANNEL_RGB);
        assert_eq!(gpu.alpha_mode, crate::data::INSPECTOR_ALPHA_PREMULTIPLIED);
        assert_eq!(gpu.normal_mode, crate::data::INSPECTOR_NORMAL_DXT5NM);
        assert_eq!(gpu.exposure_ev, 1.5);
        assert_eq!(gpu.gamma, 2.2);
        assert_eq!(gpu.reinhard_white_point, 6.0);
        assert_eq!(gpu.mip_level, 3.0);
        assert_eq!(gpu.range_min, 0.1);
        assert_eq!(gpu.range_max, 2.5);
        assert_eq!(gpu.overexposure_threshold, 1.5);
        assert_ne!(gpu.flags & crate::data::INSPECTOR_FLAG_SRGB_OUTPUT, 0);
        assert_ne!(gpu.flags & crate::data::INSPECTOR_FLAG_SOURCE_SRGB, 0);
        assert_ne!(gpu.flags & crate::data::INSPECTOR_FLAG_RANGE_ENABLED, 0);
        assert_ne!(gpu.flags & crate::data::INSPECTOR_FLAG_SNORM_REMAP, 0);
        assert_ne!(gpu.flags & crate::data::INSPECTOR_FLAG_FLIP_NORMAL_GREEN, 0);
        assert_ne!(gpu.flags & crate::data::INSPECTOR_FLAG_DIAG_ENABLED, 0);

        params = HdrInspectorParams::default();
        for op in [
            HdrToneMapOp::Linear,
            HdrToneMapOp::AcesFilmic,
            HdrToneMapOp::AgX,
            HdrToneMapOp::KhronosPbrNeutral,
            HdrToneMapOp::ReinhardExtended,
        ] {
            params.tone_map = op;
            let px = params.evaluate_texel([4.0, 1.5, 0.25, 0.8], [0.5, 0.5]);
            assert!(px.iter().all(|c| c.is_finite() && (0.0..=1.0).contains(c)));
            assert!((px[3] - 0.8).abs() < 1e-6);
        }
    }

    #[test]
    fn hdr_inspector_diagnostics_and_normal_reconstruction_match_spec() {
        let mut params = HdrInspectorParams {
            diagnostics: HdrDiagnosticsConfig {
                enabled: true,
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(
            params.evaluate_texel([f32::NAN, 0.5, 0.5, 1.0], [0.5, 0.5]),
            [1.0, 0.0, 1.0, 1.0]
        );
        assert_eq!(
            params.evaluate_texel([f32::INFINITY, 0.5, 0.5, 1.0], [0.5, 0.5]),
            [0.0, 1.0, 1.0, 1.0]
        );
        assert_eq!(
            params.evaluate_texel([-0.25, 0.5, 0.5, 1.0], [0.5, 0.5]),
            [72.0 / 255.0, 48.0 / 255.0, 1.0, 1.0]
        );
        let stripe_on = params.evaluate_texel([2.0, 0.5, 0.5, 1.0], [0.5, 0.5]);
        assert_eq!(stripe_on, [1.0, 72.0 / 255.0, 24.0 / 255.0, 1.0]);
        let stripe_off = params.evaluate_texel([2.0, 0.5, 0.5, 1.0], [4.5, 0.5]);
        assert_ne!(stripe_off, stripe_on);
        assert_eq!(stripe_off[3], 1.0);

        params.diagnostics.enabled = false;
        params.normal_mode = HdrNormalMode::RgReconstructZ;
        let flat_n = params.evaluate_texel([0.5, 0.5, 0.0, 1.0], [0.5, 0.5]);
        assert!((flat_n[0] - 0.5).abs() < 1e-5);
        assert!((flat_n[1] - 0.5).abs() < 1e-5);
        assert!((flat_n[2] - 1.0).abs() < 1e-5);
        assert_eq!(flat_n[3], 1.0);
    }

    #[test]
    fn external_image_desc_accepts_bgra8_and_rejects_undefined_format() {
        let bgra = ExternalImageDesc::from_format(
            1280,
            720,
            crate::external_texture::ExternalTextureFormat::Bgra8Unorm,
            ExternalMemoryHandleKind::D3D11Texture,
            0x2000,
            1280 * 720 * 4,
        );
        assert_eq!(bgra.vk_format_raw, ash::vk::Format::B8G8R8A8_UNORM.as_raw());
        assert_eq!(
            bgra.external_format(),
            Some(crate::external_texture::ExternalTextureFormat::Bgra8Unorm)
        );
        let (fmt, handle_ty) =
            ExternalMemoryImporter::prepare_sampled_import(&bgra).expect("Bgra8Unorm must pass");
        assert_eq!(fmt, ash::vk::Format::B8G8R8A8_UNORM);
        assert_eq!(
            handle_ty,
            ash::vk::ExternalMemoryHandleTypeFlags::D3D11_TEXTURE
        );

        let undefined = ExternalImageDesc {
            vk_format_raw: ash::vk::Format::UNDEFINED.as_raw(),
            ..bgra
        };
        assert!(undefined.validate().is_err());

        let depth_sampled = ExternalImageDesc {
            vk_format_raw: ash::vk::Format::D32_SFLOAT.as_raw(),
            ..bgra
        };
        assert!(ExternalMemoryImporter::prepare_sampled_import(&depth_sampled).is_ok());
        assert!(is_depth_format(ash::vk::Format::D32_SFLOAT));
        assert_eq!(
            image_aspect_for_sampled_format(ash::vk::Format::D32_SFLOAT),
            ash::vk::ImageAspectFlags::DEPTH
        );

        let bc7_srgb = ExternalImageDesc {
            vk_format_raw: ash::vk::Format::BC7_SRGB_BLOCK.as_raw(),
            ..bgra
        };
        assert!(ExternalMemoryImporter::prepare_sampled_import(&bc7_srgb).is_ok());
        assert!(is_srgb_format(ash::vk::Format::BC7_SRGB_BLOCK));
    }

    #[test]
    fn win32_sync_binding_validates_handles_and_checks_capabilities() {
        let km = Win32ExternalSyncBinding::KeyedMutex(Win32KeyedMutexSync {
            acquire_key: 0,
            release_key: 1,
            timeout_ms: 1000,
        });
        assert!(km.validate().is_ok());
        assert_eq!(km.required_extension_name(), "VK_KHR_win32_keyed_mutex");

        let bad_sem = Win32ExternalSyncBinding::ExternalSemaphore(ExternalSemaphoreDesc {
            handle_kind: ExternalSemaphoreHandleKind::OpaqueWin32,
            raw_handle: 0,
            temporary: true,
        });
        assert!(bad_sem.validate().is_err());

        let valid_sem = Win32ExternalSyncBinding::ExternalSemaphore(ExternalSemaphoreDesc {
            handle_kind: ExternalSemaphoreHandleKind::D3D12Fence,
            raw_handle: 0x4444,
            temporary: false,
        });
        assert!(valid_sem.validate().is_ok());
        assert_eq!(
            valid_sem.required_extension_name(),
            "VK_KHR_external_semaphore_win32"
        );

        let mem_only = crate::device::Win32ExternalSyncCapabilities {
            external_memory_win32: true,
            external_semaphore_win32: false,
            win32_keyed_mutex: false,
        };
        assert!(matches!(
            km.check_supported(mem_only),
            Err(crate::device::GpuError::UnsupportedFeatures(ref list))
                if list.as_slice() == ["VK_KHR_win32_keyed_mutex"]
        ));
        assert!(matches!(
            valid_sem.check_supported(mem_only),
            Err(crate::device::GpuError::UnsupportedFeatures(ref list))
                if list.as_slice() == ["VK_KHR_external_semaphore_win32"]
        ));
    }
    #[test]
    fn external_image_desc_validates_memory_offset_mips_layers_and_dedicated_policy() {
        let placed = ExternalImageDesc::from_vk_format(
            512,
            512,
            ash::vk::Format::BC7_UNORM_BLOCK,
            ExternalMemoryHandleKind::D3D12Heap,
            0x3000,
            1024 * 1024,
        )
        .with_memory_offset(65536)
        .with_mip_levels(4)
        .with_array_layers(6)
        .with_heap_cache_key(0xDEAD_BEEF);

        assert!(placed.validate().is_ok());
        assert_eq!(placed.memory_offset, 65536);
        assert_eq!(placed.mip_levels, 4);
        assert_eq!(placed.array_layers, 6);
        assert_eq!(placed.heap_cache_key, Some(0xDEAD_BEEF));
        assert!(!placed.should_use_dedicated_allocation());

        let bad_offset = ExternalImageDesc {
            memory_offset: placed.allocation_size,
            ..placed
        };
        assert!(bad_offset.validate().is_err());

        let dedicated_res = ExternalImageDesc::from_vk_format(
            256,
            256,
            ash::vk::Format::R8G8B8A8_UNORM,
            ExternalMemoryHandleKind::D3D12Resource,
            0x4000,
            256 * 256 * 4,
        );
        assert!(dedicated_res.should_use_dedicated_allocation());
        assert!(
            !dedicated_res
                .with_memory_offset(4096)
                .should_use_dedicated_allocation()
        );
        assert!(
            !dedicated_res
                .with_heap_cache_key(7)
                .should_use_dedicated_allocation()
        );
    }

    #[test]
    fn external_heap_cache_ref_counting_eviction_and_aba_isolation() {
        let mut cache: ExternalHeapCache<u32> = ExternalHeapCache::new();
        let mut next_mem = 100u32;

        let (lease_a1, mem_a1) = cache
            .acquire_or_insert(1, || -> Result<(u32, u64), ()> {
                next_mem += 1;
                Ok((next_mem, 4096))
            })
            .expect("first acquire");
        assert_eq!(mem_a1, 101);
        assert_eq!(cache.active_key_count(), 1);
        assert_eq!(cache.live_lease_count(), 1);
        assert_eq!(cache.key_ref_count(1), Some(1));

        let (lease_a2, mem_a2) = cache
            .acquire_or_insert(1, || -> Result<(u32, u64), ()> {
                panic!("should reuse cached heap");
            })
            .expect("second acquire");
        assert_eq!(lease_a2, lease_a1);
        assert_eq!(mem_a2, 101);
        assert_eq!(cache.key_ref_count(1), Some(2));

        assert_eq!(cache.release_lease(lease_a1), None);
        assert_eq!(cache.key_ref_count(1), Some(1));

        let freed_now = cache.evict_heaps(&[1]);
        assert!(freed_now.is_empty());
        assert_eq!(cache.active_key_count(), 0);
        assert_eq!(cache.live_lease_count(), 1);

        let (lease_b, mem_b) = cache
            .acquire_or_insert(1, || -> Result<(u32, u64), ()> {
                next_mem += 1;
                Ok((next_mem, 8192))
            })
            .expect("re-acquire after evict");
        assert_ne!(lease_b, lease_a1);
        assert_eq!(mem_b, 102);
        assert_eq!(cache.active_key_count(), 1);
        assert_eq!(cache.live_lease_count(), 2);

        assert_eq!(cache.release_lease(lease_a2), Some(101));
        assert_eq!(cache.live_lease_count(), 1);

        assert_eq!(cache.release_lease(lease_b), None);
        assert_eq!(cache.key_ref_count(1), Some(0));
        assert_eq!(cache.evict_heaps(&[1]), vec![102]);
        assert_eq!(cache.active_key_count(), 0);
        assert_eq!(cache.live_lease_count(), 0);
    }

    #[test]
    fn sampled_format_support_probes_optimal_features_and_depth_nearest() {
        let color_props = ash::vk::FormatProperties {
            linear_tiling_features: ash::vk::FormatFeatureFlags::empty(),
            optimal_tiling_features: ash::vk::FormatFeatureFlags::SAMPLED_IMAGE
                | ash::vk::FormatFeatureFlags::SAMPLED_IMAGE_FILTER_LINEAR,
            buffer_features: ash::vk::FormatFeatureFlags::empty(),
        };
        let bc7_srgb =
            SampledFormatSupport::from_vk_properties(ash::vk::Format::BC7_SRGB_BLOCK, color_props);
        assert!(bc7_srgb.sampled_image);
        assert!(bc7_srgb.linear_filter);
        assert!(!bc7_srgb.is_depth);
        assert!(bc7_srgb.is_srgb);
        assert_eq!(bc7_srgb.aspect_mask(), ash::vk::ImageAspectFlags::COLOR);

        let depth =
            SampledFormatSupport::from_vk_properties(ash::vk::Format::D32_SFLOAT, color_props);
        assert!(depth.sampled_image);
        assert!(!depth.linear_filter);
        assert!(depth.is_depth);
        assert!(!depth.is_srgb);
        assert_eq!(depth.aspect_mask(), ash::vk::ImageAspectFlags::DEPTH);

        let unsupported = SampledFormatSupport::from_vk_properties(
            ash::vk::Format::R8G8B8A8_UNORM,
            ash::vk::FormatProperties::default(),
        );
        assert!(!unsupported.sampled_image);
    }

    #[test]
    fn choose_external_memory_type_falls_back_across_driver_heaps() {
        use ash::vk::{MemoryPropertyFlags as F, MemoryType};
        let types = [
            MemoryType::default().property_flags(F::DEVICE_LOCAL),
            MemoryType::default().property_flags(F::HOST_VISIBLE | F::HOST_COHERENT),
            MemoryType::default().property_flags(F::HOST_VISIBLE | F::HOST_CACHED),
        ];
        assert_eq!(
            crate::device::choose_external_memory_type(&types, 0b111),
            Some(0)
        );
        assert_eq!(
            crate::device::choose_external_memory_type(&types, 0b110),
            Some(1)
        );
        assert_eq!(
            crate::device::choose_external_memory_type(&types, 0b100),
            Some(2)
        );
        assert_eq!(crate::device::choose_external_memory_type(&types, 0), None);
    }

    #[test]
    fn external_image_desc_flags_usage_tiling_samples_type_and_heap_size() {
        use ash::vk;

        let base = ExternalImageDesc::from_vk_format(
            676,
            208,
            vk::Format::BC3_UNORM_BLOCK,
            ExternalMemoryHandleKind::D3D12Heap,
            0x5000,
            256 * 1024,
        );
        assert!(base.validate().is_ok());
        assert_eq!(
            base.resolved_vk_image_flags(),
            vk::ImageCreateFlags::empty()
        );
        assert_eq!(base.resolved_vk_usage_flags(), vk::ImageUsageFlags::SAMPLED);
        assert_eq!(base.resolved_vk_tiling(), vk::ImageTiling::OPTIMAL);
        assert_eq!(base.resolved_vk_samples(), vk::SampleCountFlags::TYPE_1);
        assert_eq!(base.resolved_vk_image_type(), vk::ImageType::TYPE_2D);

        let configured = base
            .with_mutable_format(true)
            .with_vk_usage_flags(
                vk::ImageUsageFlags::SAMPLED
                    | vk::ImageUsageFlags::COLOR_ATTACHMENT
                    | vk::ImageUsageFlags::STORAGE
                    | vk::ImageUsageFlags::TRANSFER_DST,
            )
            .with_vk_tiling(vk::ImageTiling::LINEAR)
            .with_vk_samples(vk::SampleCountFlags::TYPE_4)
            .with_vk_image_type(vk::ImageType::TYPE_2D)
            .with_memory_offset(65536)
            .with_heap_cache_key(0xCAFE);
        assert!(configured.validate().is_ok());
        assert!(
            configured
                .resolved_vk_image_flags()
                .contains(vk::ImageCreateFlags::MUTABLE_FORMAT)
        );
        assert!(
            configured
                .resolved_vk_usage_flags()
                .contains(vk::ImageUsageFlags::COLOR_ATTACHMENT)
        );
        assert!(
            configured
                .resolved_vk_usage_flags()
                .contains(vk::ImageUsageFlags::STORAGE)
        );
        assert!(
            configured
                .resolved_vk_usage_flags()
                .contains(vk::ImageUsageFlags::TRANSFER_DST)
        );
        assert_eq!(configured.resolved_vk_tiling(), vk::ImageTiling::LINEAR);
        assert_eq!(
            configured.resolved_vk_samples(),
            vk::SampleCountFlags::TYPE_4
        );
        assert!(
            !configured
                .with_mutable_format(false)
                .resolved_vk_image_flags()
                .contains(vk::ImageCreateFlags::MUTABLE_FORMAT)
        );

        let bad_samples = ExternalImageDesc {
            vk_samples_raw: vk::SampleCountFlags::TYPE_1.as_raw()
                | vk::SampleCountFlags::TYPE_4.as_raw(),
            ..base
        };
        assert!(bad_samples.validate().is_err());

        let mut cache: ExternalHeapCache<u32> = ExternalHeapCache::new();
        assert_eq!(cache.key_allocation_size(0xCAFE), None);
        let (lease, _) = cache
            .acquire_or_insert(0xCAFE, || Ok::<_, ()>((1, 256 * 1024)))
            .expect("insert heap");
        assert_eq!(cache.key_allocation_size(0xCAFE), Some(256 * 1024));
        let _ = cache.release_lease(lease);
        let _ = cache.evict_heaps(&[0xCAFE]);
        assert_eq!(cache.key_allocation_size(0xCAFE), None);
    }
}
