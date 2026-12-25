//! GPU 后端：内存协议、分配器与 Vulkan 1.3 设备层。
//!
//! 模块布局按里程碑划分：
//!
//! | 模块 | 里程碑 | 职责 |
//! | :--- | :--- | :--- |
//! | [`data`] | M1 | 64B 图元 / Push Constant 内存协议 |
//! | [`tlsf`] | M1 | O(1) 设备内存分配器 |
//! | [`quarantine`] | M1 | 面向在飞帧的 epoch 延迟释放队列 |
//! | [`ring`] | M1 | 逐帧瞬态环形缓冲区 |
//! | [`pool`] | M1 | 持久化池 + 稀疏散布更新补丁 |
//! | [`sort`] | M1 | 64 位排序键编码与 CPU 参考排序 |
//! | [`device`] | M1 | Vulkan 实例/设备/特性初始化与诊断 |
//! | [`shader`] | M1 | 已编译的 SPIR-V 模块 |
//! | [`pipeline`] | M1 | Uber 着色器与计算管线 |
//! | [`frame`] | M1 | Pass 调度与间接绘制提交 |
//! | [`video`] | M2 | 双路径视频上传、YUV/HDR 计算转换与能力画像 |
//!
//! 前六个模块为纯 CPU 实现，覆盖单元测试，可在无 GPU 的任意机器（含 CI）上运行。

#![deny(unsafe_op_in_unsafe_fn)]
#![warn(missing_debug_implementations)]

pub mod atlas;
pub(crate) mod backdrop_blur;
pub mod bc7_atlas;
pub mod breadcrumb;
pub mod capture;
pub mod compare_diff;
pub mod curve;
pub mod custom_pass;
pub(crate) mod custom_viewport;
pub mod damage;
pub mod data;
pub mod debug;
pub mod deferred_destroy;
pub mod device;
pub mod diagnostic_pipelines;
pub mod exploded;
mod exploded_plan;
pub(crate) mod external_texture;
pub mod frame;
pub mod inspector;
pub mod live_motion;
mod memory_ledger;
pub mod nine_slice;
pub mod pipeline;
pub mod pipeline_cache;
pub mod pixel_history;
pub mod pool;
pub mod quarantine;
mod readback_job;
pub mod replay;
pub mod ring;
pub mod sdf;
pub mod shader;
pub mod snapshot;
pub mod sort;
pub mod staging_policy;
pub mod suballocator;
pub mod surface;
pub mod surface_extensions;
pub mod swapchain;
pub mod texture_blur;
pub mod tile_atlas;
pub mod timing;
pub mod tlsf;
pub mod ui_atlas;
pub mod ui_shader;
mod upload_plan;
pub mod video;
pub mod vram_inventory;
pub mod win32_dcomp;

pub use ash::vk;
pub use atlas::AtlasPageInfo;
pub use atlas::{AtlasKind, AtlasSet, AtlasTexture, AtlasUpload};
pub use bc7_atlas::{
    BC7_BLOCK_BYTES, BC7_BLOCK_DIM, BC7_MODE6_TRANSPARENT_BLACK, BC7_PAGE_SIZE,
    validate_bc7_subregion,
};
pub use breadcrumb::{
    AtomicGpuPhaseTracker, DevToolsWindowState, DeviceLostReport, GLOBAL_GPU_PHASE_TRACKER,
    GpuPhaseBreadcrumb,
};
pub use capture::{
    CAPTURE_SCHEMA_VERSION, CAPTURE_STORE_MAX_BYTES, CaptureMode, CaptureTrigger,
    CapturedRtTexture, DiagnosticSurface, DiagnosticViewMode, DualLayerEpoch, FrameCaptureResult,
    FrozenExternalResourceRef, FrozenSceneData, GpuMetricAvailability,
    INDIRECT_READBACK_BYTES_PER_PASS, IndirectDrawReadback, MAX_INDIRECT_READBACK_COMMANDS,
    PREVIEW_SLOT_COUNT, PassEventKind, PassEventNode, PixelHistoryEntry, PixelHistoryKind,
    PixelRejectReason, PreviewSlotBinding, PreviewSlotSource, RenderFrameCapture, RtAnchorKind,
    RtCaptureBudget, RtSnapshotMeta, SINGLE_FRAME_4K_MAX_FULL_RES_ANCHORS,
    SINGLE_FRAME_4K_PIXEL_THRESHOLD, SINGLE_FRAME_RT_BUDGET_4K_BYTES,
    SINGLE_FRAME_RT_BUDGET_1080P_BYTES, StaleResourceWarning, derive_frame_timing_from_events,
    estimate_rt_bytes,
};
pub use compare_diff::{
    COMPARE_ALPHA_CHECKER_CELL_PX, COMPARE_ALPHA_CHECKER_DARK, COMPARE_ALPHA_CHECKER_LIGHT,
    COMPARE_GAIN_EV_MAX, COMPARE_GAIN_EV_MIN, COMPARE_REL_EPSILON, CompareColorMap, CompareDiffOp,
    CompareDiffParams, CompareMode, evaluate_compare_texels, evaluate_compare_texels_in_viewport,
    evaluate_compare_texels_in_viewport_scaled, false_color_log_colormap, map_second_uv_gpu,
    turbo_colormap,
};
pub use curve::{CurveDraw, cubic_to_draws};
pub use custom_pass::{
    CustomViewportPass, MAX_VIEWPORT_RENDER_SCALE, MIN_VIEWPORT_RENDER_SCALE, RenderTargetMode,
    ViewportColorSpace, ViewportDepthMode, ViewportDeviceContext, ViewportFrameInfo, ViewportId,
    ViewportMsaa, ViewportPassContext, ViewportPrePassContext, ViewportReadback,
    ViewportRenderPassDesc, clamp_render_scale, compute_viewport_physical_extent,
};
pub use damage::{
    DEFAULT_PARTIAL_REDRAW_MAX_AREA_RATIO, DamageRect, FullRedrawReason, PartialRedrawGuards,
    PartialRedrawPlan, SwapchainDamageRing, evaluate_partial_redraw_plan,
};
pub use data::{
    BlendMode, CLIP_NONE, COMPARE_COLORMAP_FALSE_COLOR_LOG, COMPARE_COLORMAP_GRAYSCALE,
    COMPARE_COLORMAP_POS_NEG, COMPARE_COLORMAP_TURBO, COMPARE_DIFF_OP_ABS, COMPARE_DIFF_OP_REL_ABS,
    COMPARE_DIFF_OP_SIGNED, COMPARE_DIFF_OP_SQUARED, COMPARE_DIFF_OP_TOLERANCE,
    COMPARE_FLAG_ALPHA_CHECKERBOARD, COMPARE_FLAG_COLORBLIND_SAFE, COMPARE_FLAG_LINEAR_DIFF_SPACE,
    COMPARE_FLAG_PRIMARY_LINEAR_SOURCE, COMPARE_FLAG_SCREEN_SPACE_WIPE,
    COMPARE_FLAG_SECOND_LINEAR_SOURCE, COMPARE_FLAG_SWAP_DIRECTION, COMPARE_FLAG_VERTICAL_WIPE,
    COMPARE_FLAG_WIPE_CLIP_RECT, COMPARE_MODE_BLEND, COMPARE_MODE_BLINK, COMPARE_MODE_CHECKERBOARD,
    COMPARE_MODE_DIFF, COMPARE_MODE_WIPE, DrawIndirectCommand, FramePushConstants,
    GRADIENT_FLAG_DIRECT_RGBA, GRADIENT_FLAG_MIRRORED, GRADIENT_MIRRORED, GpuClipNode,
    GpuCompareDiffParams, GpuInspectorParams, GpuPayload, GpuPrimitiveInstance, GpuScatterPatch,
    GpuTransform, IMAGE_ADDRESS_MODE_MASK, IMAGE_ADDRESS_MODE_SHIFT, IMAGE_FILTER_MASK,
    IMAGE_FILTER_SHIFT, IMAGE_FLAG_COMPARE_DIFF, IMAGE_FLAG_DISABLE_ALPHA,
    IMAGE_FLAG_EXTENDED_INSPECTOR, IMAGE_FLAG_HALO_UV, IMAGE_FLAG_INSPECTOR_PARAMS,
    IMAGE_FLAG_LINEAR_INPUT, IMAGE_FLAG_LINEAR_SOURCE, IMAGE_FLAG_ROTATE_CCW90,
    IMAGE_FLAG_SUBRECT_TILE, IMAGE_FLAG_TRANSPARENT_BORDER, INSPECTOR_ALPHA_OPAQUE,
    INSPECTOR_ALPHA_PREMULTIPLIED, INSPECTOR_ALPHA_STRAIGHT, INSPECTOR_CHANNEL_ALPHA,
    INSPECTOR_CHANNEL_BLUE, INSPECTOR_CHANNEL_GREEN, INSPECTOR_CHANNEL_LUMA, INSPECTOR_CHANNEL_RED,
    INSPECTOR_CHANNEL_RGB, INSPECTOR_CHANNEL_RGBA, INSPECTOR_FLAG_DIAG_ENABLED,
    INSPECTOR_FLAG_DIAG_INF, INSPECTOR_FLAG_DIAG_NAN, INSPECTOR_FLAG_DIAG_NEGATIVE,
    INSPECTOR_FLAG_DIAG_OVEREXPOSED, INSPECTOR_FLAG_FLIP_NORMAL_GREEN,
    INSPECTOR_FLAG_RANGE_ENABLED, INSPECTOR_FLAG_SNORM_REMAP, INSPECTOR_FLAG_SOURCE_SRGB,
    INSPECTOR_FLAG_SRGB_OUTPUT, INSPECTOR_NORMAL_DXT5NM, INSPECTOR_NORMAL_NONE,
    INSPECTOR_NORMAL_RG_RECONSTRUCT_Z, INSPECTOR_TONEMAP_ACES_FILMIC, INSPECTOR_TONEMAP_AGX,
    INSPECTOR_TONEMAP_KHRONOS_PBR_NEUTRAL, INSPECTOR_TONEMAP_LINEAR,
    INSPECTOR_TONEMAP_REINHARD_EXTENDED, ImageChannelMask, NOOP_ROUNDED_CLIP, PRIMITIVE_STRIDE,
    PassLayer, PrimFlags, PrimType, PushConstants, SortedEntry, SubElement, TRANSFORM_ANIMATED_BIT,
    TRIANGLE_EDGE_AA_0, TRIANGLE_EDGE_AA_1, TRIANGLE_EDGE_AA_2, TRIANGLE_EDGE_AA_ALL,
    TransformFlags, is_finite_rounded_clip, pack_rgba8, unpack_rgba8,
};
pub use debug::{
    RecoveryError, RecoveryPolicy, RenderDoc, VALIDATION, ValidationCounter, is_device_lost,
    recover_with,
};
pub use deferred_destroy::DeferredDestroyQueue;
pub use device::{
    Buffer, CONSERVATIVE_RECOVERY_STRIPPED_PRESENT_EXTENSIONS, CompressedTextureBackend,
    CompressedTextureCapabilities, DeviceExtensionResolution, Gpu, GpuConfig, GpuError,
    GpuFeatures, GpuInitDiagnostics, GpuVramTelemetry, InstanceExtensionResolution, MemoryKind,
    PhysicalDeviceLuid, RTSS_VULKAN_LAYER_MODULE, StartupUploadBatch, TestGpuMode, Timeline,
    VramBudgetAvailability, Win32ExternalSyncCapabilities,
    apply_rtss_startup_present_extension_demotion, build_gpu_vram_telemetry,
    build_gpu_vram_telemetry_with_device_kind, choose_external_memory_type, create_headless_gpu,
    detect_rtss_vulkan_layer_loaded, explain_vk_result, filter_instance_extensions,
    is_13_backport_device_extension, is_l3_required_from_env, is_optional_device_extension,
    is_optional_instance_extension, last_init_diagnostics, resolve_device_extensions,
    strip_optional_present_extensions, sum_device_local_heap_bytes, try_headless_gpu,
};
pub use frame::{
    BackdropBlurPyramidKey, BackdropBlurStats, BackdropPyramidGroup, BackdropRequest, Camera,
    ExternalTextureFormat, FrameStats, GpuMemoryLedger, GpuMemoryWatermark, MAX_BACKDROP_TIERS,
    ManagedExternalTextureDesc, Renderer, SceneUpload, TextureReadbackJob, TierBackdropPyramidPlan,
    plan_frame_backdrop_stats, plan_tier_backdrop_pyramids,
};
pub use live_motion::{
    LIVE_MOTION_FLAG_3D, LIVE_MOTION_FLAG_DARK, LIVE_MOTION_FLAG_HIGH_CONTRAST,
    LIVE_MOTION_FLAG_ROTATE_3D, LIVE_MOTION_FLAG_SYNC_ACCENT, LiveMotionPipeline,
    LiveMotionPushConstants,
};
pub use pool::{PersistentPool, PoolHandle, PoolStats, ScatterPatch};
pub use quarantine::{EpochQuarantine, QuarantinedBlock};
pub use ring::TransientRing;
pub use sdf::SdfPipeline;
pub use snapshot::{
    DEFAULT_PRE_OVERLAY_Z_CUTOFF, MAX_PREVIEW_SNAPSHOT_HEIGHT, MAX_PREVIEW_SNAPSHOT_WIDTH,
    MAX_RECYCLED_SNAPSHOT_BYTES, MAX_RECYCLED_SNAPSHOT_COUNT, PostFrameRoiCaptureRequest,
    PostFrameRoiCaptureResult, SharedSnapshotTexture, SnapshotFeather, clamp_roi_physical,
    compute_roi_blit_target_size, compute_snapshot_physical_size,
    compute_two_step_intermediate_size, needs_two_step_roi_blit,
};
pub use sort::SortKey;
pub use staging_policy::{
    AdaptiveStagingTracker, DEFAULT_MIN_RESIDENT_BYTES, DEFAULT_ONESHOT_THRESHOLD_BYTES,
    DEFAULT_SHRINK_AFTER_FRAMES, DEFAULT_SHRINK_DIVISOR, StagingDecision, StagingShrinkPolicy,
};
pub use suballocator::{
    DEFAULT_INITIAL_BLOCK_BYTES, DEFAULT_MAX_BLOCK_BYTES, MemoryBackend, SubAllocBucketKey,
    SubAllocError, SubAllocResourceClass, SubAllocation, SubAllocator, SubAllocatorStats,
};
pub use surface::{Surface, Swapchain};
pub use swapchain::{
    PresentConfig, PresentGravity, PresentGravityAxis, PresentMode, PresentSyncMode,
    ResizeBehaviour, is_supported,
};
pub use tile_atlas::TileAtlasPageInfo;
pub use timing::{
    DynamicTimestampPool, FrameTiming, LightweightGpuTiming, MAX_QUERIES_PER_FRAME,
    RetiredTimingFrame, TimestampScope, resolve_event_gpu_ms, resolve_lightweight_gpu_timing,
    timestamp_elapsed_ms, timestamp_tick_delta,
};
pub use tlsf::{
    AllocError, MIN_BLOCK, Tlsf, TlsfBlockSegment, TlsfBlockState, TlsfBucketCell, TlsfStats,
    TlsfTopologySnapshot,
};
pub use vram_inventory::{
    GpuVramInventorySnapshot, ReadbackTextureSource, SwapchainVramMeta, TextureReadbackRequest,
    TextureReadbackResult, TransientRingInventoryInfo, VramBudgetSummary, VramCategory,
    VramResourceKind, VramResourceSummary, VramStagingBreakdown, VramSubItem, VramSubItemRect,
    VramUnsampleableReason, encode_vram_resource_id, vram_format_is_single_channel_r8,
    vram_format_needs_linear_source,
};

pub use diagnostic_pipelines::{
    DiagnosticPipelineSet, DiagnosticPipelines, mode_requires_diagnostic_pipelines,
};
pub use exploded::{
    EXPLODED_FLAG_BACK_FACE_VIEW, EXPLODED_FLAG_HIDE_SHADOWS, EXPLODED_NODE_FLAG_HIDDEN,
    ExplodedStageStyle, ExplodedViewConfig, ExplodedWireframeConfig, GpuExplodedViewParams,
    build_fallback_layer_table, build_layer_wireframes, build_stage_primitives,
    compute_auto_dist_quant_scale, compute_host_scissor, degrade_backdrop_to_proxy,
    exploded_orbit_eye, exploded_ortho_view_proj, exploded_perspective_view_proj,
    pack_exploded_layer_entry, resolve_backdrop_layer,
};
pub use inspector::{
    ChannelMask, EXTENDED_EXTERNAL_SLOTS, ExtendedExternalSlots, ExternalHeapCache,
    ExternalImageDesc, ExternalMemoryHandleKind, ExternalMemoryImporter, ExternalSemaphoreDesc,
    ExternalSemaphoreHandleKind, HDR_EXPOSURE_EV_MAX, HDR_EXPOSURE_EV_MIN, HdrAlphaMode,
    HdrChannelMode, HdrDiagnosticsConfig, HdrInspectorParams, HdrNormalMode, HdrToneMapOp,
    HeapLeaseId, ImportedExternalSemaphore, ImportedExternalTexture, SampledFormatSupport,
    TextureInspectorParams, Win32ExternalSyncBinding, Win32KeyedMutexSync,
    image_aspect_for_sampled_format, is_depth_format, is_srgb_format,
};
pub use nine_slice::{
    MAX_NINE_SLICE_TILES_PER_AXIS, NineSlice, NineSliceEmitParams, NineSliceFillMode,
    NineSliceInsets, NineSlicePatch, NineSlicePatchRole,
};
pub use pipeline::TextureAddressMode as ExternalTextureAddressMode;
pub use pipeline::{
    EXTERNAL_TEXTURE_BASE, EXTERNAL_TEXTURE_SLOTS, ExplodedPipelineSet, ExternalTextureFilter,
    MAX_ATLAS_LAYERS, MAX_RGBA_BINDLESS_SLOTS, TextureAddressMode, Tier1WarmupHandle,
};
pub use pipeline_cache::{
    CACHE_HEADER_BYTES, CacheLoadOutcome, PipelineCacheKey, default_pipeline_cache_path,
    flush_pipeline_cache_blob_with_guard, invalidate_pipeline_cache_with_guard,
    load_pipeline_cache_blob, pipeline_cache_file_size, remove_pipeline_cache_file,
    save_pipeline_cache_blob, spirv_fingerprint,
};
pub use pixel_history::{
    CpuPixelCandidate, CustomViewportPlacement, NodePrimitiveSpan, PixelHistoryQuery,
    PixelHistoryResult, bgra8_to_rgba_f32, build_ui_primitive_entry, decode_pixel_rgba_f32,
    even_aligned_2x2_scissor, filter_candidates_at_pixel, readback_single_pixel_rgba,
    resolve_node_id, rgba_changed, rgba8_to_rgba_f32,
};
pub use replay::{
    ATLAS_R8_SENTINEL_SLOT, ATLAS_RGBA_SENTINEL_SLOT, CachedReplayEntry,
    DEFAULT_REPLAY_CACHE_CAPACITY, ReplayCache, ReplayCacheKey, ReplayOutput, ReplayRequest,
    ReplayTarget, create_offscreen_replay_texture, reconcile_external_resources,
    select_segment_primitives,
};
pub use texture_blur::{
    BlurQualityTier, DEFAULT_MAX_BLUR_RADIUS, KawasePassKind, KawasePassStep, MAX_KAWASE_ROUNDS,
    MAX_SUB_REGION_BLUR_SLOTS, MIN_TWO_LEVEL_EXTENT, TextureBlurParams, TextureBlurPlan,
    TextureBlurSlotTracker, TextureBlurSourceKey, TextureBlurSyncDecision, quantize_blur_radius,
};
pub use tile_atlas::{
    DEFAULT_CELL_PX, DEFAULT_COLD_PAGE_RETAIN_FRAMES, DEFAULT_TILE_HALO_PX, DEFAULT_TILE_PX,
    MAX_TILE_GRID_DIM, MAX_TILE_PAGE_DIM, RGBA8_BYTES_PER_PIXEL, THUMBNAIL128_CELL_PX,
    THUMBNAIL128_GRID_DIM, THUMBNAIL128_HALO_PX, THUMBNAIL128_TILE_PX, TileAllocOutcome,
    TileAtlasAllocator, TileAtlasConfig, TileAtlasLayout, TileAtlasManager, TileAtlasPagePreset,
    TileCellLocation, TilePageTrimOutcome, compute_tile_cell_uv, validate_tile_rgba8_bytes,
};
pub use ui_atlas::{
    DEFAULT_UI_ATLAS_GUTTER_PX, UiAtlasBinder, UiAtlasError, UiSpriteHandle, UiSpriteId,
    UiSpriteRegion,
};
pub use ui_shader::{
    CustomUiShaderHook, CustomUiShaderPass, CustomUiShaderPipeline,
    MAX_UI_SHADER_PUSH_CONSTANT_BYTES, MAX_UI_SHADER_UNIFORM_BYTES, RegisteredUiShader,
    SPIRV_MAGIC, SPIRV_MIN_HEADER_BYTES, UI_SHADER_BINDLESS_SET_INDEX, UI_SHADER_UBO_SET_INDEX,
    UiShaderBlendMode, UiShaderDesc, UiShaderDescriptorPlan, UiShaderError, UiShaderId,
    UiShaderParamBlock, UiShaderRegistry, UiShaderSpirv, align_ubo_slot_stride,
    validate_spirv_bytes,
};
pub use video::{
    DEFAULT_HDR_PEAK_NITS, SDR_REFERENCE_WHITE_NITS, StagingRingScheduler, VideoAsyncStagingRing,
    VideoConvertPush, VideoDeferredDestroyQueue, VideoFormatMask, VideoFrameUploadResult,
    VideoUploadCapabilities, VideoUploadTier, convert_video_frame_cpu, convert_yuv_pixel_cpu,
    convert_yuv_pixel_cpu_with_peak, resolve_upload_tier,
};
pub use win32_dcomp::{
    DXGI_ALPHA_MODE_IGNORE_VALUE, DXGI_ALPHA_MODE_PREMULTIPLIED_VALUE,
    KEYED_MUTEX_D3D11_ACQUIRE_KEY, KEYED_MUTEX_D3D11_RELEASE_KEY, KEYED_MUTEX_VULKAN_ACQUIRE_KEY,
    KEYED_MUTEX_VULKAN_RELEASE_KEY, SwapchainBackend, SwapchainBackendInputs,
    Win32DCompVisualController, compute_dcomp_anchor_offset, dxgi_alpha_mode_value,
    select_swapchain_backend, supports_win32_dcomp,
};
