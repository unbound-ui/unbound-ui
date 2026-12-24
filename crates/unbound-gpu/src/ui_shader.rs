//! 自定义 UI Shader 钩子、SPIR-V 校验注册表与参数 Uniform 绑定契约。
//!
//! 严格遵循 `unbound-gpu` 既有的 Vulkan 1.3（`ash`）+ SPIR-V + [`CustomViewportPass`] 架构
//! （不引入 `wgpu` 或 `naga` 冗余后端），面向游戏 HUD 冷却扇形遮罩、描边、流光与自定义血条等效果提供：
//! * [`UiShaderSpirv`] 与 [`validate_spirv_bytes`]：在触碰 Vulkan 驱动前完成 SPIR-V 魔数、
//!   4 字节对齐、最小头长与指纹哈希校验；
//! * [`UiShaderDesc`] 与 [`UiShaderRegistry`]：支持离线编译 SPIR-V 产物注册、
//!   Push Constants / Uniform Buffer 布局校验与安全热重载；
//! * [`UiShaderParamBlock`]：面向 `bytemuck::Pod` 的零 `unsafe` 强类型参数载荷封装；
//! * [`CustomUiShaderHook`]、[`CustomUiShaderPipeline`] 与 [`CustomUiShaderPass`]：
//!   直接对接 `Renderer::register_viewport_pass` 的安全 Vulkan 1.3 Dynamic Rendering 管线钩子，
//!   按 `frames_in_flight` 隔离逐帧持久映射 UBO 槽位，并固定 `set = 0`（UBO/占位）与
//!   `set = 1`（宿主只读 Bindless 图集）描述符集索引契约。

#![forbid(unsafe_op_in_unsafe_fn)]

use std::collections::BTreeMap;
use std::ffi::CString;
use std::fmt;
use std::io::Cursor;

use ash::vk;
use bytemuck::Pod;

use crate::custom_pass::{
    CustomViewportPass, ViewportDeviceContext, ViewportId, ViewportPassContext,
    ViewportRenderPassDesc,
};
use crate::device::{GpuError, MemoryKind};
use crate::shader;

/// SPIR-V 二进制小端序魔数（`0x07230203`）。
pub const SPIRV_MAGIC: u32 = 0x0723_0203;

/// SPIR-V 最小头部长度（5 个 32 位字 = 20 字节：Magic / Version / Generator / Bound / Schema）。
pub const SPIRV_MIN_HEADER_BYTES: usize = 20;

/// 自定义 UI Shader Push Constants 最大允许字节数（对齐 Vulkan 1.3 最小保证上限 128B）。
pub const MAX_UI_SHADER_PUSH_CONSTANT_BYTES: u32 = 128;

/// 自定义 UI Shader 单个 Uniform Buffer 最大允许字节数（64 KiB，对齐 Vulkan `maxUniformBufferRange` 最小保证）。
pub const MAX_UI_SHADER_UNIFORM_BYTES: u32 = 65_536;

/// 自定义 UI Shader Uniform Buffer 固定的描述符集索引（`set = 0, binding = 0`）。
pub const UI_SHADER_UBO_SET_INDEX: u32 = 0;

/// 宿主只读 Bindless 图集固定的描述符集索引（`set = 1`，与 `custom_pass` 约定一致）。
pub const UI_SHADER_BINDLESS_SET_INDEX: u32 = 1;

/// 计算单个在飞帧 UBO 槽位按硬件 `minUniformBufferOffsetAlignment` 向上对齐后的步长（字节）。
#[must_use]
pub const fn align_ubo_slot_stride(ubo_size: u64, min_alignment: u64) -> u64 {
    let align = if min_alignment == 0 { 1 } else { min_alignment };
    let rem = ubo_size % align;
    if rem == 0 {
        ubo_size
    } else {
        ubo_size.saturating_add(align - rem)
    }
}

/// 自定义 UI Shader 强类型唯一标识。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UiShaderId(pub u64);

impl UiShaderId {
    /// 返回底层原始 `u64` 数值。
    #[inline]
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// 自定义 UI Shader 颜色混合模式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum UiShaderBlendMode {
    /// 预乘 Alpha 混合（默认，匹配主 UI 与 `LiveMotionPipeline` 约定）。
    #[default]
    PremultipliedAlpha,
    /// 标准非预乘 Alpha 混合（`SrcAlpha / OneMinusSrcAlpha`）。
    AlphaBlend,
    /// 加法混合（适合流光、发光特效）。
    Additive,
    /// 关闭混合（直接覆写颜色目标）。
    Opaque,
}

impl UiShaderBlendMode {
    /// 转换为 Vulkan 颜色附件混合状态。
    pub fn vk_color_blend_attachment(self) -> vk::PipelineColorBlendAttachmentState {
        let base = vk::PipelineColorBlendAttachmentState::default()
            .color_write_mask(vk::ColorComponentFlags::RGBA);
        match self {
            Self::PremultipliedAlpha => base
                .blend_enable(true)
                .src_color_blend_factor(vk::BlendFactor::ONE)
                .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
                .color_blend_op(vk::BlendOp::ADD)
                .src_alpha_blend_factor(vk::BlendFactor::ONE)
                .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
                .alpha_blend_op(vk::BlendOp::ADD),
            Self::AlphaBlend => base
                .blend_enable(true)
                .src_color_blend_factor(vk::BlendFactor::SRC_ALPHA)
                .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
                .color_blend_op(vk::BlendOp::ADD)
                .src_alpha_blend_factor(vk::BlendFactor::ONE)
                .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
                .alpha_blend_op(vk::BlendOp::ADD),
            Self::Additive => base
                .blend_enable(true)
                .src_color_blend_factor(vk::BlendFactor::SRC_ALPHA)
                .dst_color_blend_factor(vk::BlendFactor::ONE)
                .color_blend_op(vk::BlendOp::ADD)
                .src_alpha_blend_factor(vk::BlendFactor::ONE)
                .dst_alpha_blend_factor(vk::BlendFactor::ONE)
                .alpha_blend_op(vk::BlendOp::ADD),
            Self::Opaque => base.blend_enable(false),
        }
    }
}

/// 自定义 UI Shader 校验、管线构建与运行时录制错误。
#[derive(Debug)]
pub enum UiShaderError {
    /// SPIR-V 字节流为空或不足 20 字节头部长度。
    SpirvTooShort { actual: usize },
    /// SPIR-V 字节长度不是 4 的整数倍。
    SpirvUnaligned { actual: usize },
    /// SPIR-V 头部魔数不等于 `0x07230203`。
    InvalidSpirvMagic { found: u32 },
    /// 着色器名称或入口点为空或含非法 NUL 字节。
    InvalidEntryPoint(String),
    /// Push Constant 字节数超出上限或未按 4 字节对齐。
    InvalidPushConstantSize { size: u32 },
    /// Uniform Buffer 字节数超出上限或未按 16 字节对齐。
    InvalidUniformBufferSize { size: u32 },
    /// 传入参数块大小超过着色器声明的绑定容量。
    ParameterSizeMismatch { expected: usize, actual: usize },
    /// 着色器声明启用宿主 Bindless 图集，但宿主上下文缺少有效的描述符集布局或句柄。
    MissingHostBindlessAtlas,
    /// 传入的在飞帧槽位超出管线分配的 UBO 槽位数量。
    InvalidFrameSlot { slot: usize, slot_count: usize },
    /// 管线尚未构建或已销毁。
    PipelineNotReady,
    /// 指定的着色器 ID 未在注册表中注册。
    UnknownShader(UiShaderId),
    /// 底层 Vulkan 错误。
    Gpu(GpuError),
}

impl fmt::Display for UiShaderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SpirvTooShort { actual } => write!(
                f,
                "SPIR-V blob too short: {actual} bytes (minimum {SPIRV_MIN_HEADER_BYTES})"
            ),
            Self::SpirvUnaligned { actual } => {
                write!(f, "SPIR-V byte length {actual} is not a multiple of 4")
            }
            Self::InvalidSpirvMagic { found } => write!(
                f,
                "invalid SPIR-V magic 0x{found:08x} (expected 0x{SPIRV_MAGIC:08x})"
            ),
            Self::InvalidEntryPoint(msg) => write!(f, "invalid shader entry point: {msg}"),
            Self::InvalidPushConstantSize { size } => write!(
                f,
                "invalid push constant size {size} (must be 4-byte aligned and <= {})",
                MAX_UI_SHADER_PUSH_CONSTANT_BYTES
            ),
            Self::InvalidUniformBufferSize { size } => write!(
                f,
                "invalid uniform buffer size {size} (must be 16-byte aligned and <= {})",
                MAX_UI_SHADER_UNIFORM_BYTES
            ),
            Self::ParameterSizeMismatch { expected, actual } => write!(
                f,
                "custom UI shader parameter size mismatch: expected <= {expected} bytes, got {actual}"
            ),
            Self::MissingHostBindlessAtlas => write!(
                f,
                "custom UI shader requires host bindless atlas at set={UI_SHADER_BINDLESS_SET_INDEX}, but host layout/set handle is null"
            ),
            Self::InvalidFrameSlot { slot, slot_count } => write!(
                f,
                "custom UI shader frame_slot {slot} out of range for {slot_count} allocated UBO slots"
            ),
            Self::PipelineNotReady => write!(f, "custom UI shader pipeline is not ready"),
            Self::UnknownShader(id) => write!(f, "unknown custom UI shader id {}", id.0),
            Self::Gpu(err) => write!(f, "custom UI shader GPU error: {err}"),
        }
    }
}

impl std::error::Error for UiShaderError {}

impl From<GpuError> for UiShaderError {
    fn from(value: GpuError) -> Self {
        Self::Gpu(value)
    }
}

/// 校验离线编译 SPIR-V 字节流并解码为 `Vec<u32>` 字数组。
///
/// # Errors
/// 当字节流为空、过短、未按 4 字节对齐或魔数不匹配时返回 [`UiShaderError`]。
pub fn validate_spirv_bytes(bytes: &[u8]) -> Result<Vec<u32>, UiShaderError> {
    if bytes.len() < SPIRV_MIN_HEADER_BYTES {
        return Err(UiShaderError::SpirvTooShort {
            actual: bytes.len(),
        });
    }
    if bytes.len() % 4 != 0 {
        return Err(UiShaderError::SpirvUnaligned {
            actual: bytes.len(),
        });
    }
    let magic = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    if magic != SPIRV_MAGIC {
        return Err(UiShaderError::InvalidSpirvMagic { found: magic });
    }
    let mut cursor = Cursor::new(bytes);
    ash::util::read_spv(&mut cursor).map_err(|_| UiShaderError::SpirvUnaligned {
        actual: bytes.len(),
    })
}

/// 已通过合法性校验的不可变 SPIR-V 着色器字节码载体。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiShaderSpirv {
    words: Vec<u32>,
    hash: u64,
}

impl UiShaderSpirv {
    /// 从离线编译的 SPIR-V 字节切片构造并完成合法性校验。
    ///
    /// # Errors
    /// 当 SPIR-V 字节流非法时返回 [`UiShaderError`]。
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, UiShaderError> {
        let words = validate_spirv_bytes(bytes)?;
        let hash = fnv1a_64_words(&words);
        Ok(Self { words, hash })
    }

    /// 返回解码后的 SPIR-V 32 位字切片（可直接传给 `vkCreateShaderModule`）。
    #[inline]
    #[must_use]
    pub fn words(&self) -> &[u32] {
        &self.words
    }

    /// 返回确定性 64 位 FNV-1a 内容指纹哈希（用于管线缓存键与热重载变更判定）。
    #[inline]
    #[must_use]
    pub const fn hash(&self) -> u64 {
        self.hash
    }
}

/// 自定义 UI Shader 的描述符集布局规划（固定 `set = 0` / `set = 1` 契约，避免 set 索引漂移）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct UiShaderDescriptorPlan {
    /// `set = 0` 是否包含真实 UBO 绑定（`binding = 0`）。
    pub has_ubo_binding: bool,
    /// 无 UBO 但启用宿主 Bindless 时，`set = 0` 是否使用空描述符集布局占位以保持 Bindless 固定在 `set = 1`。
    pub needs_empty_set0_placeholder: bool,
    /// `set = 1` 是否绑定宿主只读 Bindless 图集描述符集。
    pub bind_host_bindless: bool,
    /// `VkPipelineLayoutCreateInfo::pSetLayouts` 的固定长度（`0`、`1` 或 `2`）。
    pub set_layout_count: usize,
}

/// 自定义 UI Shader 描述符（离线 SPIR-V 产物 + 混合模式 + 参数绑定布局）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiShaderDesc {
    /// 便于诊断与 DevTools 显示的着色器名称。
    pub name: String,
    /// 着色器入口函数名（默认 `"main"`）。
    pub entry_point: String,
    /// 可选自定义顶点着色器 SPIR-V；为 `None` 时默认复用内置全屏三角形 `backdrop.vert`。
    pub vertex_spirv: Option<UiShaderSpirv>,
    /// 自定义片元着色器 SPIR-V。
    pub fragment_spirv: UiShaderSpirv,
    /// 颜色混合模式。
    pub blend_mode: UiShaderBlendMode,
    /// Push Constants 字节大小（`0` 表示不使用；非零须 4 字节对齐且 `<= 128`）。
    pub push_constant_size: u32,
    /// Uniform Buffer 字节大小（`0` 表示不使用；非零须 16 字节对齐且 `<= 65536`，固定绑定于 `set = 0, binding = 0`）。
    pub uniform_buffer_size: u32,
    /// 是否绑定宿主只读 Bindless 图集描述符集（始终固定于 `set = 1`，与 `custom_pass` 约定一致）。
    pub use_host_bindless_atlas: bool,
}

impl UiShaderDesc {
    /// 以片元 SPIR-V 构造默认全屏三角形自定义 UI Shader 描述符。
    #[must_use]
    pub fn new(name: impl Into<String>, fragment_spirv: UiShaderSpirv) -> Self {
        Self {
            name: name.into(),
            entry_point: "main".to_string(),
            vertex_spirv: None,
            fragment_spirv,
            blend_mode: UiShaderBlendMode::PremultipliedAlpha,
            push_constant_size: 0,
            uniform_buffer_size: 0,
            use_host_bindless_atlas: false,
        }
    }

    /// 指定自定义顶点着色器 SPIR-V。
    #[must_use]
    pub fn with_vertex_spirv(mut self, vertex_spirv: UiShaderSpirv) -> Self {
        self.vertex_spirv = Some(vertex_spirv);
        self
    }

    /// 指定颜色混合模式。
    #[must_use]
    pub const fn with_blend_mode(mut self, blend_mode: UiShaderBlendMode) -> Self {
        self.blend_mode = blend_mode;
        self
    }

    /// 声明 Push Constants 参数块大小（字节）。
    #[must_use]
    pub const fn with_push_constants(mut self, size_bytes: u32) -> Self {
        self.push_constant_size = size_bytes;
        self
    }

    /// 声明 Uniform Buffer 参数块大小（字节，固定绑定于 `set = 0, binding = 0`）。
    #[must_use]
    pub const fn with_uniform_buffer(mut self, size_bytes: u32) -> Self {
        self.uniform_buffer_size = size_bytes;
        self
    }

    /// 声明是否绑定宿主只读 Bindless 图集描述符集（固定绑定于 `set = 1`）。
    #[must_use]
    pub const fn with_host_bindless_atlas(mut self, enabled: bool) -> Self {
        self.use_host_bindless_atlas = enabled;
        self
    }

    /// 返回当前着色器描述符对应的固定描述符集槽位规划。
    #[must_use]
    pub const fn descriptor_plan(&self) -> UiShaderDescriptorPlan {
        let has_ubo_binding = self.uniform_buffer_size > 0;
        let bind_host_bindless = self.use_host_bindless_atlas;
        let needs_empty_set0_placeholder = !has_ubo_binding && bind_host_bindless;
        let set_layout_count = if bind_host_bindless {
            2
        } else if has_ubo_binding {
            1
        } else {
            0
        };
        UiShaderDescriptorPlan {
            has_ubo_binding,
            needs_empty_set0_placeholder,
            bind_host_bindless,
            set_layout_count,
        }
    }

    /// 校验描述符中的入口点与参数布局约束。
    ///
    /// # Errors
    /// 当入口点非法或 Push Constant / UBO 大小越界未对齐时返回 [`UiShaderError`]。
    pub fn validate(&self) -> Result<(), UiShaderError> {
        if self.entry_point.is_empty() || self.entry_point.as_bytes().contains(&0) {
            return Err(UiShaderError::InvalidEntryPoint(self.entry_point.clone()));
        }
        if self.push_constant_size > MAX_UI_SHADER_PUSH_CONSTANT_BYTES
            || self.push_constant_size % 4 != 0
        {
            return Err(UiShaderError::InvalidPushConstantSize {
                size: self.push_constant_size,
            });
        }
        if self.uniform_buffer_size > MAX_UI_SHADER_UNIFORM_BYTES
            || self.uniform_buffer_size % 16 != 0
        {
            return Err(UiShaderError::InvalidUniformBufferSize {
                size: self.uniform_buffer_size,
            });
        }
        Ok(())
    }

    /// 校验参数块字节长度是否与当前着色器声明的 Push Constants / Uniform Buffer 布局兼容。
    ///
    /// # Errors
    /// 当参数块超出声明容量或 Push Constants 未按 4 字节对齐时返回 [`UiShaderError`]。
    pub fn validate_param_block(&self, params: &UiShaderParamBlock) -> Result<(), UiShaderError> {
        validate_push_constant_payload(self.push_constant_size, params.push_constants())?;
        let ubo_cap = self.uniform_buffer_size as usize;
        if params.uniform_bytes().len() > ubo_cap {
            return Err(UiShaderError::ParameterSizeMismatch {
                expected: ubo_cap,
                actual: params.uniform_bytes().len(),
            });
        }
        Ok(())
    }
}

/// 强类型自定义 UI Shader 参数块载体（支持 `bytemuck::Pod` 零 `unsafe` 序列化）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UiShaderParamBlock {
    push_constants: Vec<u8>,
    uniform_bytes: Vec<u8>,
    revision: u64,
}

impl UiShaderParamBlock {
    /// 创建空参数块。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            push_constants: Vec::new(),
            uniform_bytes: Vec::new(),
            revision: 0,
        }
    }

    /// 以 `Pod` 结构体初始化 Push Constants 参数块。
    #[must_use]
    pub fn from_push_constants_pod<T: Pod>(value: &T) -> Self {
        Self {
            push_constants: bytemuck::bytes_of(value).to_vec(),
            uniform_bytes: Vec::new(),
            revision: 1,
        }
    }

    /// 以 `Pod` 结构体初始化 Uniform Buffer 参数块。
    #[must_use]
    pub fn from_uniform_pod<T: Pod>(value: &T) -> Self {
        Self {
            push_constants: Vec::new(),
            uniform_bytes: bytemuck::bytes_of(value).to_vec(),
            revision: 1,
        }
    }

    /// 写入新的 Push Constants `Pod` 参数并递增修订号。
    pub fn set_push_constants_pod<T: Pod>(&mut self, value: &T) {
        self.push_constants.clear();
        self.push_constants
            .extend_from_slice(bytemuck::bytes_of(value));
        self.revision = self.revision.saturating_add(1);
    }

    /// 写入新的 Uniform Buffer `Pod` 参数并递增修订号。
    pub fn set_uniform_pod<T: Pod>(&mut self, value: &T) {
        self.uniform_bytes.clear();
        self.uniform_bytes
            .extend_from_slice(bytemuck::bytes_of(value));
        self.revision = self.revision.saturating_add(1);
    }

    /// 返回当前 Push Constants 字节视图。
    #[inline]
    #[must_use]
    pub fn push_constants(&self) -> &[u8] {
        &self.push_constants
    }

    /// 返回当前 Uniform Buffer 字节视图。
    #[inline]
    #[must_use]
    pub fn uniform_bytes(&self) -> &[u8] {
        &self.uniform_bytes
    }

    /// 返回参数块单调递增的修订号。
    #[inline]
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }
}

/// 注册表中的单条自定义 UI Shader 记录。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegisteredUiShader {
    /// 稳定着色器 ID。
    pub id: UiShaderId,
    /// 热重载修订号（初始为 `1`，每次热重载单调自增）。
    pub revision: u64,
    /// 校验通过的着色器描述符。
    pub desc: UiShaderDesc,
}

/// 纯 CPU 确定性自定义 UI Shader 注册表（支持注册、查询、热重载与注销）。
#[derive(Debug, Default)]
pub struct UiShaderRegistry {
    next_id: u64,
    entries: BTreeMap<UiShaderId, RegisteredUiShader>,
}

impl UiShaderRegistry {
    /// 创建空注册表。
    #[must_use]
    pub fn new() -> Self {
        Self {
            next_id: 1,
            entries: BTreeMap::new(),
        }
    }

    /// 注册一个新的自定义 UI Shader 描述符（先校验入口点与绑定布局）。
    ///
    /// # Errors
    /// 当描述符校验失败时返回 [`UiShaderError`]。
    pub fn register(&mut self, desc: UiShaderDesc) -> Result<UiShaderId, UiShaderError> {
        desc.validate()?;
        let id = UiShaderId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        self.entries.insert(
            id,
            RegisteredUiShader {
                id,
                revision: 1,
                desc,
            },
        );
        Ok(id)
    }

    /// 热重载已有自定义 UI Shader 的 SPIR-V 与绑定布局，返回最新修订号。
    ///
    /// # Errors
    /// 当 ID 不存在或新描述符校验失败时返回 [`UiShaderError`]。
    pub fn hot_reload(&mut self, id: UiShaderId, desc: UiShaderDesc) -> Result<u64, UiShaderError> {
        desc.validate()?;
        let entry = self
            .entries
            .get_mut(&id)
            .ok_or(UiShaderError::UnknownShader(id))?;
        entry.desc = desc;
        entry.revision = entry.revision.saturating_add(1);
        Ok(entry.revision)
    }

    /// 注销指定自定义 UI Shader。
    pub fn unregister(&mut self, id: UiShaderId) -> bool {
        self.entries.remove(&id).is_some()
    }

    /// 按 ID 查询已注册着色器条目。
    #[must_use]
    pub fn get(&self, id: UiShaderId) -> Option<&RegisteredUiShader> {
        self.entries.get(&id)
    }

    /// 返回当前已注册着色器数量。
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// 判断注册表是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// 自定义 UI Shader 帧级参数钩子契约（用于冷却遮罩、血条、流光等每帧动态驱动）。
pub trait CustomUiShaderHook: Send + Sync + fmt::Debug {
    /// 返回该钩子绑定的着色器描述符。
    fn shader_desc(&self) -> &UiShaderDesc;

    /// 每帧录制前回调，允许钩子根据帧号更新内部 Uniform / Push Constants 参数。
    fn prepare_frame(&mut self, _frame_index: u64) {}

    /// 返回本帧要绑定的 Push Constants 字节视图。
    fn push_constant_bytes(&self) -> &[u8] {
        &[]
    }

    /// 返回本帧要上传的 Uniform Buffer 字节视图。
    fn uniform_bytes(&self) -> &[u8] {
        &[]
    }
}

/// 静态参数块实现的内置 [`CustomUiShaderHook`]。
#[derive(Clone, Debug)]
struct StaticUiShaderHook {
    desc: UiShaderDesc,
    params: UiShaderParamBlock,
}

impl CustomUiShaderHook for StaticUiShaderHook {
    fn shader_desc(&self) -> &UiShaderDesc {
        &self.desc
    }

    fn push_constant_bytes(&self) -> &[u8] {
        self.params.push_constants()
    }

    fn uniform_bytes(&self) -> &[u8] {
        self.params.uniform_bytes()
    }
}

/// 指向 `HostVisible | HostCoherent` 帧级环形 UBO 显存的持久映射裸指针包装。
#[derive(Copy, Clone, Debug)]
struct MappedUboPtr(*mut u8);

// SAFETY: 底层 Vulkan 持久映射内存在管线生命周期内固定有效，各在飞帧按互不相交的
// `frame_slot * ubo_slot_stride` 切片写入，且在 `destroy` 释放显存前先 `unmap_memory`。
unsafe impl Send for MappedUboPtr {}
// SAFETY: 同上；写入路径仅触达宿主帧同步所保护的当前活跃 `frame_slot` 独占区间。
unsafe impl Sync for MappedUboPtr {}

impl MappedUboPtr {
    const fn null() -> Self {
        Self(std::ptr::null_mut())
    }

    fn is_null(self) -> bool {
        self.0.is_null()
    }
}

/// 自定义 UI Shader 管线与帧级环形 Uniform Buffer 的 Vulkan 1.3 运行时资源。
#[derive(Debug)]
pub struct CustomUiShaderPipeline {
    ubo_set_layout: vk::DescriptorSetLayout,
    ubo_pool: vk::DescriptorPool,
    ubo_sets: Vec<vk::DescriptorSet>,
    ubo_buffer: vk::Buffer,
    ubo_memory: vk::DeviceMemory,
    ubo_mapped: MappedUboPtr,
    ubo_capacity: u64,
    ubo_slot_stride: u64,
    ubo_allocation_bytes: u64,
    pipeline_layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
    push_constant_size: u32,
    use_host_bindless_atlas: bool,
}

impl Default for CustomUiShaderPipeline {
    fn default() -> Self {
        Self::empty()
    }
}

impl CustomUiShaderPipeline {
    /// 创建尚未挂载设备的空管线占位实例。
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            ubo_set_layout: vk::DescriptorSetLayout::null(),
            ubo_pool: vk::DescriptorPool::null(),
            ubo_sets: Vec::new(),
            ubo_buffer: vk::Buffer::null(),
            ubo_memory: vk::DeviceMemory::null(),
            ubo_mapped: MappedUboPtr::null(),
            ubo_capacity: 0,
            ubo_slot_stride: 0,
            ubo_allocation_bytes: 0,
            pipeline_layout: vk::PipelineLayout::null(),
            pipeline: vk::Pipeline::null(),
            push_constant_size: 0,
            use_host_bindless_atlas: false,
        }
    }

    /// 在受控设备上下文中根据 [`UiShaderDesc`] 编译 Vulkan 1.3 Dynamic Rendering 管线并分配帧级环形 UBO。
    ///
    /// * 当声明 `uniform_buffer_size > 0` 时，按 `dev.frames_in_flight.max(1)` 分配互不相交的
    ///   持久映射 UBO 槽位（每槽位按 `minUniformBufferOffsetAlignment` 对齐）与独立 `DescriptorSet`；
    /// * 当声明 `use_host_bindless_atlas == true` 时，强制要求 `dev.bindless_set_layout` 非空，
    ///   且始终将其固定于 `set = 1`（无 UBO 时在 `set = 0` 放入空描述符集布局占位）。
    ///
    /// # Errors
    /// 当描述符非法、缺失宿主 Bindless 布局、SPIR-V 不可用、显存分配或管线编译失败时返回 [`GpuError`]。
    pub fn build(
        dev: &ViewportDeviceContext<'_>,
        desc: &UiShaderDesc,
        color_format: vk::Format,
        depth_format: vk::Format,
        sample_count: vk::SampleCountFlags,
    ) -> Result<Self, GpuError> {
        desc.validate()
            .map_err(|e| GpuError::InvalidArgument(e.to_string()))?;

        let plan = desc.descriptor_plan();
        if plan.bind_host_bindless && dev.bindless_set_layout == vk::DescriptorSetLayout::null() {
            return Err(GpuError::InvalidArgument(
                UiShaderError::MissingHostBindlessAtlas.to_string(),
            ));
        }

        let entry_cstr = CString::new(desc.entry_point.as_str())
            .map_err(|e| GpuError::InvalidArgument(e.to_string()))?;

        let vert_words: Vec<u32> = match &desc.vertex_spirv {
            Some(spv) => spv.words().to_vec(),
            None => shader::backdrop_vert()
                .words()
                .map_err(|e| GpuError::Allocation(e.to_string()))?,
        };
        let frag_words = desc.fragment_spirv.words();

        let device = dev.device;
        let mut out = Self::empty();
        out.push_constant_size = desc.push_constant_size;
        out.use_host_bindless_atlas = desc.use_host_bindless_atlas;

        let build_result: Result<(), GpuError> = (|| {
            // 1. 构建 `set = 0`：存在 UBO 时按 `frames_in_flight` 创建持久映射环形槽位与每帧描述符集；
            //    无 UBO 但启用宿主 Bindless 时创建空布局占位，确保 Bindless 始终固定在 `set = 1`。
            if plan.has_ubo_binding {
                let slot_count = dev.frames_in_flight.max(1);
                let ubo_size = u64::from(desc.uniform_buffer_size);
                let min_align = dev
                    .properties
                    .limits
                    .min_uniform_buffer_offset_alignment
                    .max(1);
                let slot_stride = align_ubo_slot_stride(ubo_size, min_align);
                let total_ubo_size =
                    slot_stride.checked_mul(slot_count as u64).ok_or_else(|| {
                        GpuError::Allocation("UI shader UBO ring size overflow".into())
                    })?;

                let binding = [vk::DescriptorSetLayoutBinding::default()
                    .binding(0)
                    .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                    .descriptor_count(1)
                    .stage_flags(vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT)];
                // SAFETY: 逻辑设备有效，失败时外层统一调用 `out.destroy(device)` 清理。
                out.ubo_set_layout = unsafe {
                    device.create_descriptor_set_layout(
                        &vk::DescriptorSetLayoutCreateInfo::default().bindings(&binding),
                        None,
                    )?
                };
                // SAFETY: 创建覆盖全部在飞帧槽位的 HostVisible 环形统一缓冲区。
                out.ubo_buffer = unsafe {
                    device.create_buffer(
                        &vk::BufferCreateInfo::default()
                            .size(total_ubo_size)
                            .usage(vk::BufferUsageFlags::UNIFORM_BUFFER)
                            .sharing_mode(vk::SharingMode::EXCLUSIVE),
                        None,
                    )?
                };
                // SAFETY: `out.ubo_buffer` 刚创建有效。
                let req = unsafe { device.get_buffer_memory_requirements(out.ubo_buffer) };
                let mem_type = dev
                    .memory_type_index_for_bits(req.memory_type_bits, MemoryKind::HostVisible)
                    .ok_or_else(|| {
                        GpuError::Allocation("no host-visible memory for UI shader UBO".into())
                    })?;
                // SAFETY: 内存类型已通过物理设备掩码校验，且 `HostVisible` 保证含 `HOST_COHERENT`。
                out.ubo_memory = unsafe {
                    device.allocate_memory(
                        &vk::MemoryAllocateInfo::default()
                            .allocation_size(req.size)
                            .memory_type_index(mem_type),
                        None,
                    )?
                };
                // SAFETY: 缓冲区与刚分配内存一一对应且偏移为 0。
                unsafe {
                    device.bind_buffer_memory(out.ubo_buffer, out.ubo_memory, 0)?;
                }
                // SAFETY: `ubo_memory` 为 `HostVisible | HostCoherent`，持久映射在 `destroy` 释放前解除。
                let mapped = unsafe {
                    device.map_memory(
                        out.ubo_memory,
                        0,
                        total_ubo_size,
                        vk::MemoryMapFlags::empty(),
                    )?
                };
                out.ubo_mapped = MappedUboPtr(mapped.cast::<u8>());
                out.ubo_capacity = ubo_size;
                out.ubo_slot_stride = slot_stride;
                out.ubo_allocation_bytes = req.size;

                let pool_sizes = [vk::DescriptorPoolSize::default()
                    .ty(vk::DescriptorType::UNIFORM_BUFFER)
                    .descriptor_count(slot_count as u32)];
                // SAFETY: 创建容纳 `slot_count` 个在飞帧 UBO 描述符集的专用池。
                out.ubo_pool = unsafe {
                    device.create_descriptor_pool(
                        &vk::DescriptorPoolCreateInfo::default()
                            .max_sets(slot_count as u32)
                            .pool_sizes(&pool_sizes),
                        None,
                    )?
                };
                let alloc_layouts = vec![out.ubo_set_layout; slot_count];
                // SAFETY: 池容量等于 `slot_count` 且所有布局均有效。
                let sets = unsafe {
                    device.allocate_descriptor_sets(
                        &vk::DescriptorSetAllocateInfo::default()
                            .descriptor_pool(out.ubo_pool)
                            .set_layouts(&alloc_layouts),
                    )?
                };
                for (slot, &set) in sets.iter().enumerate() {
                    let buf_info = [vk::DescriptorBufferInfo::default()
                        .buffer(out.ubo_buffer)
                        .offset((slot as u64) * slot_stride)
                        .range(ubo_size)];
                    let write = [vk::WriteDescriptorSet::default()
                        .dst_set(set)
                        .dst_binding(0)
                        .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                        .buffer_info(&buf_info)];
                    // SAFETY: 每个槽位指向互不相交且按硬件对齐的 UBO 偏移区间，尚无在飞命令引用。
                    unsafe {
                        device.update_descriptor_sets(&write, &[]);
                    }
                }
                out.ubo_sets = sets;
            } else if plan.needs_empty_set0_placeholder {
                // SAFETY: 创建 `set = 0` 空布局占位，保证宿主 Bindless 描述符集固定位于 `set = 1`。
                out.ubo_set_layout = unsafe {
                    device.create_descriptor_set_layout(
                        &vk::DescriptorSetLayoutCreateInfo::default(),
                        None,
                    )?
                };
            }

            // 2. 在栈上组装 PipelineLayout（固定 `set = 0` 为 UBO/占位、`set = 1` 为宿主 Bindless）。
            let mut set_layouts = [vk::DescriptorSetLayout::null(); 2];
            let mut set_layout_count = 0usize;
            if plan.has_ubo_binding || plan.needs_empty_set0_placeholder {
                set_layouts[set_layout_count] = out.ubo_set_layout;
                set_layout_count += 1;
            }
            if plan.bind_host_bindless {
                debug_assert_eq!(set_layout_count, UI_SHADER_BINDLESS_SET_INDEX as usize);
                set_layouts[set_layout_count] = dev.bindless_set_layout;
                set_layout_count += 1;
            }
            debug_assert_eq!(set_layout_count, plan.set_layout_count);

            let push_range_storage = [vk::PushConstantRange::default()
                .stage_flags(vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT)
                .offset(0)
                .size(desc.push_constant_size)];
            let push_ranges = if desc.push_constant_size > 0 {
                &push_range_storage[..]
            } else {
                &[]
            };
            // SAFETY: 描述符集布局切片与 PushConstantRange 均合法有效。
            out.pipeline_layout = unsafe {
                device.create_pipeline_layout(
                    &vk::PipelineLayoutCreateInfo::default()
                        .set_layouts(&set_layouts[..set_layout_count])
                        .push_constant_ranges(push_ranges),
                    None,
                )?
            };

            // 3. 创建临时 ShaderModule 并构建 Dynamic Rendering 图形管线。
            // SAFETY: `vert_words` 与 `frag_words` 均通过 SPIR-V 魔数与对齐校验。
            let vert_module = unsafe {
                device.create_shader_module(
                    &vk::ShaderModuleCreateInfo::default().code(&vert_words),
                    None,
                )?
            };
            // SAFETY: 失败前必须销毁已创建的 `vert_module`。
            let frag_module = match unsafe {
                device.create_shader_module(
                    &vk::ShaderModuleCreateInfo::default().code(frag_words),
                    None,
                )
            } {
                Ok(m) => m,
                Err(e) => {
                    // SAFETY: `vert_module` 有效且尚未被其他对象引用。
                    unsafe { device.destroy_shader_module(vert_module, None) };
                    return Err(GpuError::from(e));
                }
            };

            let vert_entry = if desc.vertex_spirv.is_some() {
                entry_cstr.as_c_str()
            } else {
                c"main"
            };
            let stages = [
                vk::PipelineShaderStageCreateInfo::default()
                    .stage(vk::ShaderStageFlags::VERTEX)
                    .module(vert_module)
                    .name(vert_entry),
                vk::PipelineShaderStageCreateInfo::default()
                    .stage(vk::ShaderStageFlags::FRAGMENT)
                    .module(frag_module)
                    .name(entry_cstr.as_c_str()),
            ];
            let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
            let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
                .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
            let viewport_state = vk::PipelineViewportStateCreateInfo::default()
                .viewport_count(1)
                .scissor_count(1);
            let raster = vk::PipelineRasterizationStateCreateInfo::default()
                .polygon_mode(vk::PolygonMode::FILL)
                .cull_mode(vk::CullModeFlags::NONE)
                .line_width(1.0);
            let multisample = vk::PipelineMultisampleStateCreateInfo::default()
                .rasterization_samples(sample_count);
            let depth_stencil = vk::PipelineDepthStencilStateCreateInfo::default()
                .depth_test_enable(false)
                .depth_write_enable(false);
            let blend_attachments = [desc.blend_mode.vk_color_blend_attachment()];
            let color_blend = vk::PipelineColorBlendStateCreateInfo::default()
                .logic_op_enable(false)
                .attachments(&blend_attachments);
            let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
            let dynamic =
                vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);
            let color_formats = [color_format];
            let mut rendering = vk::PipelineRenderingCreateInfo::default()
                .color_attachment_formats(&color_formats)
                .depth_attachment_format(depth_format);

            // SAFETY: Dynamic Rendering 管线创建信息完整且所有句柄有效。
            let pipe_res = unsafe {
                device.create_graphics_pipelines(
                    vk::PipelineCache::null(),
                    &[vk::GraphicsPipelineCreateInfo::default()
                        .stages(&stages)
                        .vertex_input_state(&vertex_input)
                        .input_assembly_state(&input_assembly)
                        .viewport_state(&viewport_state)
                        .rasterization_state(&raster)
                        .multisample_state(&multisample)
                        .depth_stencil_state(&depth_stencil)
                        .color_blend_state(&color_blend)
                        .dynamic_state(&dynamic)
                        .layout(out.pipeline_layout)
                        .push_next(&mut rendering)],
                    None,
                )
            };

            // SAFETY: 管线创建完成后即可释放临时 ShaderModule。
            unsafe {
                device.destroy_shader_module(vert_module, None);
                device.destroy_shader_module(frag_module, None);
            }

            match pipe_res {
                Ok(pipes) => {
                    out.pipeline = pipes[0];
                    Ok(())
                }
                Err((_, e)) => Err(GpuError::from(e)),
            }
        })();

        if let Err(err) = build_result {
            out.destroy(device);
            return Err(err);
        }

        Ok(out)
    }

    /// 返回当前管线分配的设备显存字节数（仅统计已分配的 UBO 显存）。
    #[inline]
    #[must_use]
    pub const fn vram_bytes(&self) -> u64 {
        self.ubo_allocation_bytes
    }

    /// 返回已分配的帧级 UBO 槽位数量（未声明 UBO 时为 `0`）。
    #[inline]
    #[must_use]
    pub fn ubo_slot_count(&self) -> usize {
        self.ubo_sets.len()
    }

    /// 返回单个 UBO 槽位按硬件对齐后的字节步长（未声明 UBO 时为 `0`）。
    #[inline]
    #[must_use]
    pub const fn ubo_slot_stride(&self) -> u64 {
        self.ubo_slot_stride
    }

    /// 判断 Vulkan 图形管线是否已就绪。
    #[inline]
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.pipeline != vk::Pipeline::null()
    }

    /// 将 CPU 侧 Uniform 字节写入指定 `frame_slot` 对应的持久映射 UBO 槽位。
    ///
    /// # Errors
    /// 当传入非空 Uniform 数据但管线未分配 UBO、字节数超出声明容量，或 `frame_slot` 越界时返回 [`UiShaderError`]。
    pub fn write_uniforms(&self, frame_slot: usize, bytes: &[u8]) -> Result<(), UiShaderError> {
        if bytes.is_empty() {
            return Ok(());
        }
        if self.ubo_capacity == 0 || self.ubo_sets.is_empty() || self.ubo_mapped.is_null() {
            return Err(UiShaderError::ParameterSizeMismatch {
                expected: 0,
                actual: bytes.len(),
            });
        }
        if bytes.len() > self.ubo_capacity as usize {
            return Err(UiShaderError::ParameterSizeMismatch {
                expected: self.ubo_capacity as usize,
                actual: bytes.len(),
            });
        }
        if frame_slot >= self.ubo_sets.len() {
            return Err(UiShaderError::InvalidFrameSlot {
                slot: frame_slot,
                slot_count: self.ubo_sets.len(),
            });
        }
        let byte_offset = (frame_slot as u64)
            .checked_mul(self.ubo_slot_stride)
            .and_then(|v| usize::try_from(v).ok())
            .ok_or(UiShaderError::InvalidFrameSlot {
                slot: frame_slot,
                slot_count: self.ubo_sets.len(),
            })?;
        // SAFETY: `ubo_mapped` 指向已持久映射的 `HostVisible | HostCoherent` 显存，
        // `frame_slot < ubo_sets.len()` 且 `bytes.len() <= ubo_capacity <= ubo_slot_stride`，
        // 写入区间严格落在本帧独占槽位内。
        unsafe {
            std::ptr::copy_nonoverlapping(
                bytes.as_ptr(),
                self.ubo_mapped.0.add(byte_offset),
                bytes.len(),
            );
        }
        Ok(())
    }

    /// 在活跃 Dynamic Rendering Pass 内录制全屏三角形绘制并绑定参数（热路径零堆分配）。
    ///
    /// # Errors
    /// 当管线未就绪、Push Constants / Uniform 越界或未对齐、`frame_slot` 越界，或声明启用宿主
    /// Bindless 图集但 `ctx.frame.bindless_set` 为空时返回 [`UiShaderError`]。
    pub fn record_fullscreen_draw(
        &self,
        ctx: &ViewportPassContext<'_>,
        push_constants: &[u8],
        uniform_bytes: &[u8],
    ) -> Result<(), UiShaderError> {
        if self.pipeline == vk::Pipeline::null() {
            return Err(UiShaderError::PipelineNotReady);
        }
        if ctx.extent.0 == 0 || ctx.extent.1 == 0 {
            return Ok(());
        }

        validate_push_constant_payload(self.push_constant_size, push_constants)?;

        if self.use_host_bindless_atlas && ctx.frame.bindless_set == vk::DescriptorSet::null() {
            return Err(UiShaderError::MissingHostBindlessAtlas);
        }

        let has_ubo = self.ubo_capacity > 0;
        if has_ubo && ctx.frame.frame_slot >= self.ubo_sets.len() {
            return Err(UiShaderError::InvalidFrameSlot {
                slot: ctx.frame.frame_slot,
                slot_count: self.ubo_sets.len(),
            });
        }

        self.write_uniforms(ctx.frame.frame_slot, uniform_bytes)?;

        let viewport = vk::Viewport {
            x: 0.0,
            y: 0.0,
            width: ctx.extent.0 as f32,
            height: ctx.extent.1 as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        };
        let scissor = vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent: vk::Extent2D {
                width: ctx.extent.0,
                height: ctx.extent.1,
            },
        };

        // SAFETY: `ctx.cmd` 处于活跃的 Dynamic Rendering Pass 内，所有绑定句柄与切片边界均已校验。
        unsafe {
            ctx.device
                .cmd_bind_pipeline(ctx.cmd, vk::PipelineBindPoint::GRAPHICS, self.pipeline);
            ctx.device.cmd_set_viewport(ctx.cmd, 0, &[viewport]);
            ctx.device.cmd_set_scissor(ctx.cmd, 0, &[scissor]);

            match (has_ubo, self.use_host_bindless_atlas) {
                (true, true) => {
                    let sets = [self.ubo_sets[ctx.frame.frame_slot], ctx.frame.bindless_set];
                    ctx.device.cmd_bind_descriptor_sets(
                        ctx.cmd,
                        vk::PipelineBindPoint::GRAPHICS,
                        self.pipeline_layout,
                        UI_SHADER_UBO_SET_INDEX,
                        &sets,
                        &[],
                    );
                }
                (true, false) => {
                    let sets = [self.ubo_sets[ctx.frame.frame_slot]];
                    ctx.device.cmd_bind_descriptor_sets(
                        ctx.cmd,
                        vk::PipelineBindPoint::GRAPHICS,
                        self.pipeline_layout,
                        UI_SHADER_UBO_SET_INDEX,
                        &sets,
                        &[],
                    );
                }
                (false, true) => {
                    let sets = [ctx.frame.bindless_set];
                    ctx.device.cmd_bind_descriptor_sets(
                        ctx.cmd,
                        vk::PipelineBindPoint::GRAPHICS,
                        self.pipeline_layout,
                        UI_SHADER_BINDLESS_SET_INDEX,
                        &sets,
                        &[],
                    );
                }
                (false, false) => {}
            }

            if !push_constants.is_empty() {
                ctx.device.cmd_push_constants(
                    ctx.cmd,
                    self.pipeline_layout,
                    vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                    0,
                    push_constants,
                );
            }
            ctx.device.cmd_draw(ctx.cmd, 3, 1, 0, 0);
        }

        Ok(())
    }

    /// 确定性销毁全部 Vulkan 管线与 UBO 资源（幂等）。
    pub fn destroy(&mut self, device: &ash::Device) {
        // SAFETY: 调用方保证在 `on_detach` 或构建失败回滚路径执行，无在飞命令引用。
        unsafe {
            if self.pipeline != vk::Pipeline::null() {
                device.destroy_pipeline(self.pipeline, None);
                self.pipeline = vk::Pipeline::null();
            }
            if self.pipeline_layout != vk::PipelineLayout::null() {
                device.destroy_pipeline_layout(self.pipeline_layout, None);
                self.pipeline_layout = vk::PipelineLayout::null();
            }
            if self.ubo_pool != vk::DescriptorPool::null() {
                device.destroy_descriptor_pool(self.ubo_pool, None);
                self.ubo_pool = vk::DescriptorPool::null();
            }
            self.ubo_sets.clear();
            if self.ubo_buffer != vk::Buffer::null() {
                device.destroy_buffer(self.ubo_buffer, None);
                self.ubo_buffer = vk::Buffer::null();
            }
            if !self.ubo_mapped.is_null() && self.ubo_memory != vk::DeviceMemory::null() {
                device.unmap_memory(self.ubo_memory);
                self.ubo_mapped = MappedUboPtr::null();
            }
            if self.ubo_memory != vk::DeviceMemory::null() {
                device.free_memory(self.ubo_memory, None);
                self.ubo_memory = vk::DeviceMemory::null();
            }
            if self.ubo_set_layout != vk::DescriptorSetLayout::null() {
                device.destroy_descriptor_set_layout(self.ubo_set_layout, None);
                self.ubo_set_layout = vk::DescriptorSetLayout::null();
            }
        }
        self.ubo_capacity = 0;
        self.ubo_slot_stride = 0;
        self.ubo_allocation_bytes = 0;
    }
}

/// 将任意 [`CustomUiShaderHook`] 桥接为 [`CustomViewportPass`] 的即插即用渲染 Pass。
#[derive(Debug)]
pub struct CustomUiShaderPass {
    viewport_desc: ViewportRenderPassDesc,
    hook: Box<dyn CustomUiShaderHook>,
    pipeline: CustomUiShaderPipeline,
    last_record_error: Option<UiShaderError>,
}

impl CustomUiShaderPass {
    /// 以静态 [`UiShaderDesc`] 与 [`UiShaderParamBlock`] 构造自定义 UI Shader Pass。
    #[must_use]
    pub fn new(
        viewport_id: ViewportId,
        shader_desc: UiShaderDesc,
        params: UiShaderParamBlock,
    ) -> Self {
        let mut viewport_desc = ViewportRenderPassDesc::new(viewport_id);
        viewport_desc.clear_color = [0.0, 0.0, 0.0, 0.0];
        Self {
            viewport_desc,
            hook: Box::new(StaticUiShaderHook {
                desc: shader_desc,
                params,
            }),
            pipeline: CustomUiShaderPipeline::empty(),
            last_record_error: None,
        }
    }

    /// 以动态 [`CustomUiShaderHook`] 实现构造自定义 UI Shader Pass。
    #[must_use]
    pub fn from_hook(
        viewport_desc: ViewportRenderPassDesc,
        hook: Box<dyn CustomUiShaderHook>,
    ) -> Self {
        Self {
            viewport_desc,
            hook,
            pipeline: CustomUiShaderPipeline::empty(),
            last_record_error: None,
        }
    }

    /// 返回当前关联的 [`ViewportRenderPassDesc`]。
    #[inline]
    #[must_use]
    pub const fn viewport_desc(&self) -> &ViewportRenderPassDesc {
        &self.viewport_desc
    }

    /// 判断内部 Vulkan 管线是否已完成挂载编译。
    #[inline]
    #[must_use]
    pub fn is_pipeline_ready(&self) -> bool {
        self.pipeline.is_ready()
    }

    /// 返回最近一次 `record_pass` 录制中捕获的参数或绑定错误（无错时返回 `None`）。
    #[inline]
    #[must_use]
    pub fn last_record_error(&self) -> Option<&UiShaderError> {
        self.last_record_error.as_ref()
    }
}

impl CustomViewportPass for CustomUiShaderPass {
    fn viewport_id(&self) -> ViewportId {
        self.viewport_desc.viewport_id
    }

    fn debug_label(&self) -> Option<&str> {
        Some(&self.hook.shader_desc().name)
    }

    fn render_pass_desc(&self) -> ViewportRenderPassDesc {
        self.viewport_desc
    }

    fn on_attach(&mut self, dev: &ViewportDeviceContext<'_>) -> Result<(), GpuError> {
        self.pipeline.destroy(dev.device);
        self.last_record_error = None;
        let color_format = self.viewport_desc.color_space.vk_format();
        let sample_count = self.viewport_desc.sample_count.vk_sample_count();
        self.pipeline = CustomUiShaderPipeline::build(
            dev,
            self.hook.shader_desc(),
            color_format,
            vk::Format::D32_SFLOAT,
            sample_count,
        )?;
        Ok(())
    }

    fn on_detach(&mut self, dev: &ViewportDeviceContext<'_>) {
        self.pipeline.destroy(dev.device);
        self.last_record_error = None;
    }

    fn vram_bytes(&self) -> u64 {
        self.pipeline.vram_bytes()
    }

    fn record_pass(&mut self, ctx: &ViewportPassContext<'_>) {
        self.last_record_error = None;
        self.hook.prepare_frame(ctx.frame.frame_index);
        if let Err(err) = self.pipeline.record_fullscreen_draw(
            ctx,
            self.hook.push_constant_bytes(),
            self.hook.uniform_bytes(),
        ) {
            self.last_record_error = Some(err);
        }
    }
}

/// 校验运行时 Push Constants 载荷字节长度与 4 字节对齐约束（禁止静默截断）。
fn validate_push_constant_payload(declared_size: u32, payload: &[u8]) -> Result<(), UiShaderError> {
    if payload.is_empty() {
        return Ok(());
    }
    let cap = declared_size as usize;
    if payload.len() > cap {
        return Err(UiShaderError::ParameterSizeMismatch {
            expected: cap,
            actual: payload.len(),
        });
    }
    if payload.len() % 4 != 0 {
        return Err(UiShaderError::InvalidPushConstantSize {
            size: payload.len() as u32,
        });
    }
    Ok(())
}

/// 确定性 64 位 FNV-1a 哈希（用于 SPIR-V 字数组指纹计算）。
fn fnv1a_64_words(words: &[u32]) -> u64 {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut hash = OFFSET_BASIS;
    for &word in words {
        for byte in word.to_le_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(PRIME);
        }
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytemuck::Zeroable;

    #[repr(C)]
    #[derive(Copy, Clone, Debug, Default, Pod, Zeroable)]
    struct CooldownRadialParams {
        progress: f32,
        start_angle: f32,
        outline_width: f32,
        shimmer_phase: f32,
    }

    #[test]
    fn spirv_validation_accepts_embedded_shaders_and_rejects_malformed_blobs() {
        let frag = UiShaderSpirv::from_bytes(shader::live_motion_frag().spirv)
            .expect("embedded live_motion.frag should be valid SPIR-V");
        assert!(!frag.words().is_empty());
        assert_ne!(frag.hash(), 0);

        assert!(matches!(
            UiShaderSpirv::from_bytes(&[]),
            Err(UiShaderError::SpirvTooShort { actual: 0 })
        ));
        assert!(matches!(
            UiShaderSpirv::from_bytes(&[0u8; 22]),
            Err(UiShaderError::SpirvUnaligned { actual: 22 })
        ));
        let mut bad_magic = vec![0u8; 24];
        bad_magic[0..4].copy_from_slice(&0xDEAD_BEEFu32.to_le_bytes());
        assert!(matches!(
            UiShaderSpirv::from_bytes(&bad_magic),
            Err(UiShaderError::InvalidSpirvMagic { found: 0xDEAD_BEEF })
        ));
    }

    #[test]
    fn shader_desc_and_registry_enforce_layout_guards_and_hot_reload() {
        let frag_a = UiShaderSpirv::from_bytes(shader::live_motion_frag().spirv).expect("frag A");
        let frag_b = UiShaderSpirv::from_bytes(shader::backdrop_frag().spirv).expect("frag B");

        // 校验 Push Constants 与 UBO 边界守卫。
        let bad_pc = UiShaderDesc::new("bad_pc", frag_a.clone()).with_push_constants(132);
        assert!(matches!(
            bad_pc.validate(),
            Err(UiShaderError::InvalidPushConstantSize { size: 132 })
        ));
        let bad_ubo = UiShaderDesc::new("bad_ubo", frag_a.clone()).with_uniform_buffer(20);
        assert!(matches!(
            bad_ubo.validate(),
            Err(UiShaderError::InvalidUniformBufferSize { size: 20 })
        ));

        let mut registry = UiShaderRegistry::new();
        let desc = UiShaderDesc::new("hud_cooldown_mask", frag_a)
            .with_blend_mode(UiShaderBlendMode::PremultipliedAlpha)
            .with_uniform_buffer(core::mem::size_of::<CooldownRadialParams>() as u32)
            .with_host_bindless_atlas(true);
        let id = registry.register(desc).expect("register valid UI shader");
        assert_eq!(registry.len(), 1);
        assert_eq!(registry.get(id).expect("entry").revision, 1);

        // 热重载更新 SPIR-V 与参数布局。
        let updated = UiShaderDesc::new("hud_cooldown_mask_v2", frag_b)
            .with_blend_mode(UiShaderBlendMode::Additive)
            .with_push_constants(16);
        let rev = registry.hot_reload(id, updated).expect("hot reload");
        assert_eq!(rev, 2);
        assert_eq!(
            registry.get(id).expect("updated entry").desc.name,
            "hud_cooldown_mask_v2"
        );

        assert!(registry.unregister(id));
        assert!(registry.is_empty());
    }

    #[test]
    fn param_block_pod_round_trips_and_tracks_revision() {
        let p1 = CooldownRadialParams {
            progress: 0.75,
            start_angle: 0.0,
            outline_width: 2.0,
            shimmer_phase: 0.5,
        };
        let mut block = UiShaderParamBlock::from_uniform_pod(&p1);
        assert_eq!(block.revision(), 1);
        assert_eq!(block.uniform_bytes().len(), 16);

        let p2 = CooldownRadialParams {
            progress: 0.25,
            ..p1
        };
        block.set_uniform_pod(&p2);
        assert_eq!(block.revision(), 2);
        let decoded: &CooldownRadialParams = bytemuck::from_bytes(block.uniform_bytes());
        assert_eq!(decoded.progress, 0.25);
        assert_eq!(decoded.outline_width, 2.0);
    }

    #[test]
    fn custom_ui_shader_pass_exposes_expected_viewport_contract() {
        let frag = UiShaderSpirv::from_bytes(shader::live_motion_frag().spirv).expect("frag");
        let desc = UiShaderDesc::new("hud_shimmer", frag).with_push_constants(48);
        let pass = CustomUiShaderPass::new(ViewportId::new(901), desc, UiShaderParamBlock::new());
        assert_eq!(pass.viewport_id(), ViewportId::new(901));
        assert_eq!(pass.debug_label(), Some("hud_shimmer"));
        assert!(!pass.is_pipeline_ready());
        assert_eq!(pass.vram_bytes(), 0);
        assert!(pass.last_record_error().is_none());
    }

    #[test]
    fn descriptor_plan_pins_bindless_to_set1_even_without_ubo() {
        let frag = UiShaderSpirv::from_bytes(shader::live_motion_frag().spirv).expect("frag");

        let none_plan = UiShaderDesc::new("none", frag.clone()).descriptor_plan();
        assert_eq!(
            none_plan,
            UiShaderDescriptorPlan {
                has_ubo_binding: false,
                needs_empty_set0_placeholder: false,
                bind_host_bindless: false,
                set_layout_count: 0,
            }
        );

        let ubo_only = UiShaderDesc::new("ubo_only", frag.clone())
            .with_uniform_buffer(64)
            .descriptor_plan();
        assert_eq!(
            ubo_only,
            UiShaderDescriptorPlan {
                has_ubo_binding: true,
                needs_empty_set0_placeholder: false,
                bind_host_bindless: false,
                set_layout_count: 1,
            }
        );

        // 无 UBO 但启用 Bindless：必须在 set = 0 放入空布局占位，确保 Bindless 仍位于 set = 1。
        let bindless_only = UiShaderDesc::new("bindless_only", frag.clone())
            .with_host_bindless_atlas(true)
            .descriptor_plan();
        assert_eq!(
            bindless_only,
            UiShaderDescriptorPlan {
                has_ubo_binding: false,
                needs_empty_set0_placeholder: true,
                bind_host_bindless: true,
                set_layout_count: 2,
            }
        );

        let both = UiShaderDesc::new("both", frag)
            .with_uniform_buffer(64)
            .with_host_bindless_atlas(true)
            .descriptor_plan();
        assert_eq!(
            both,
            UiShaderDescriptorPlan {
                has_ubo_binding: true,
                needs_empty_set0_placeholder: false,
                bind_host_bindless: true,
                set_layout_count: 2,
            }
        );
    }

    #[test]
    fn ubo_slot_stride_alignment_and_strict_payload_errors_are_enforced() {
        assert_eq!(align_ubo_slot_stride(16, 256), 256);
        assert_eq!(align_ubo_slot_stride(256, 256), 256);
        assert_eq!(align_ubo_slot_stride(272, 256), 512);
        assert_eq!(align_ubo_slot_stride(64, 64), 64);
        assert_eq!(align_ubo_slot_stride(48, 0), 48);

        // 空管线写入非空 UBO 数据应显式报错而非静默忽略。
        let empty = CustomUiShaderPipeline::empty();
        assert!(empty.write_uniforms(0, &[]).is_ok());
        assert!(matches!(
            empty.write_uniforms(0, &[1u8; 16]),
            Err(UiShaderError::ParameterSizeMismatch {
                expected: 0,
                actual: 16
            })
        ));

        // Push Constants 越界或非 4 字节对齐应显式报错，绝不静默截断。
        assert!(validate_push_constant_payload(16, &[]).is_ok());
        assert!(validate_push_constant_payload(16, &[0u8; 16]).is_ok());
        assert!(matches!(
            validate_push_constant_payload(16, &[0u8; 20]),
            Err(UiShaderError::ParameterSizeMismatch {
                expected: 16,
                actual: 20
            })
        ));
        assert!(matches!(
            validate_push_constant_payload(16, &[0u8; 6]),
            Err(UiShaderError::InvalidPushConstantSize { size: 6 })
        ));
    }
}
