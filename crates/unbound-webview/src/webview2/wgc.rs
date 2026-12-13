//! Windows D3D11 + WinRT WGC 离屏帧捕获与 L1 共享纹理 / L2 CPU 回读降级管线。

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{
    Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::UI::Composition::ContainerVisual;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D10::ID3D10Multithread;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_CPU_ACCESS_READ,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX, D3D11_RESOURCE_MISC_SHARED_NTHANDLE, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, D3D11CreateDevice,
    ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{
    DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_SHARED_RESOURCE_READ, IDXGIAdapter, IDXGIAdapter1,
    IDXGIDevice, IDXGIKeyedMutex, IDXGIResource1,
};
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows_core::{IInspectable, Interface, PCWSTR};

use crate::capture_policy::{
    CaptureReadbackPolicy, CaptureTierDecision, L1InteropEligibility, OffscreenCaptureTier,
    SharedTextureExportInfo, select_offscreen_capture_tier,
};
use crate::error::{WebViewError, WebViewResult};
use crate::types::{WebViewFrame, WebViewWakeCallback};

/// D3D11 设备及 LUID 元数据包。
pub(crate) struct D3d11CaptureDevice {
    pub(crate) device: ID3D11Device,
    pub(crate) context: ID3D11DeviceContext,
    pub(crate) dxgi_device: IDXGIDevice,
    pub(crate) winrt_device: IDirect3DDevice,
    pub(crate) adapter_luid: Option<[u8; 8]>,
    pub(crate) is_hardware: bool,
}

impl D3d11CaptureDevice {
    /// 创建带 BGRA 支持与多线程保护的 D3D11 设备（优先物理硬件，排除软件渲染适配器后回退 WARP）。
    pub(crate) fn create() -> WebViewResult<Self> {
        let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        let mut hw_driver_selected = false;

        let hw_ok = unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                Default::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .is_ok()
        };
        if hw_ok && device.is_some() && context.is_some() {
            hw_driver_selected = true;
        } else {
            device = None;
            context = None;
            unsafe {
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_WARP,
                    Default::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    Some(&levels),
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut context),
                )
                .map_err(|err| WebViewError::BackendFailure {
                    reason: format!("D3D11CreateDevice(WARP) failed: {err}"),
                })?;
            }
        }

        let device = device.ok_or_else(|| WebViewError::BackendFailure {
            reason: String::from("D3D11CreateDevice returned no device"),
        })?;
        let context = context.ok_or_else(|| WebViewError::BackendFailure {
            reason: String::from("D3D11CreateDevice returned no immediate context"),
        })?;

        // 开启 D3D11 即时上下文多线程保护，防止 WGC 自由线程回调与 UI 线程并发访问产生竞争。
        let multithread: ID3D10Multithread =
            device.cast().map_err(|err| WebViewError::BackendFailure {
                reason: format!("failed to cast ID3D11Device to ID3D10Multithread: {err}"),
            })?;
        // SAFETY: `multithread` 为刚创建的有效 D3D11 设备的多线程保护接口。
        unsafe {
            let _ = multithread.SetMultithreadProtected(true);
        }

        let dxgi_device: IDXGIDevice =
            device.cast().map_err(|err| WebViewError::BackendFailure {
                reason: format!("failed to cast ID3D11Device to IDXGIDevice: {err}"),
            })?;

        let (adapter_luid, adapter_is_software) = query_dxgi_adapter_info(&dxgi_device);
        // 显式通过 `DXGI_ADAPTER_FLAG_SOFTWARE` 排除 Microsoft Basic Render Driver。
        let is_hardware = hw_driver_selected && !adapter_is_software;

        let winrt_device: IDirect3DDevice = unsafe {
            CreateDirect3D11DeviceFromDXGIDevice(&dxgi_device)
                .map_err(|err| WebViewError::BackendFailure {
                    reason: format!("CreateDirect3D11DeviceFromDXGIDevice failed: {err}"),
                })?
                .cast()
                .map_err(|err| WebViewError::BackendFailure {
                    reason: format!("failed to cast WinRT IDirect3DDevice: {err}"),
                })?
        };

        Ok(Self {
            device,
            context,
            dxgi_device,
            winrt_device,
            adapter_luid,
            is_hardware,
        })
    }
}

/// 查询 DXGI 设备对应的 8 字节小端序适配器 LUID 与软件渲染标记。
fn query_dxgi_adapter_info(dxgi_device: &IDXGIDevice) -> (Option<[u8; 8]>, bool) {
    let Ok(adapter): Result<IDXGIAdapter, _> = (unsafe { dxgi_device.GetAdapter() }) else {
        return (None, true);
    };
    if let Ok(adapter1) = adapter.cast::<IDXGIAdapter1>()
        && let Ok(desc1) = unsafe { adapter1.GetDesc1() }
    {
        let mut bytes = [0u8; 8];
        bytes[0..4].copy_from_slice(&desc1.AdapterLuid.LowPart.to_le_bytes());
        bytes[4..8].copy_from_slice(&desc1.AdapterLuid.HighPart.to_le_bytes());
        let luid = if u64::from_le_bytes(bytes) == 0 {
            None
        } else {
            Some(bytes)
        };
        let is_software = (desc1.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0;
        return (luid, is_software);
    }

    let Ok(desc) = (unsafe { adapter.GetDesc() }) else {
        return (None, true);
    };
    let mut bytes = [0u8; 8];
    bytes[0..4].copy_from_slice(&desc.AdapterLuid.LowPart.to_le_bytes());
    bytes[4..8].copy_from_slice(&desc.AdapterLuid.HighPart.to_le_bytes());
    let luid = if u64::from_le_bytes(bytes) == 0 {
        None
    } else {
        Some(bytes)
    };
    (luid, false)
}

/// 托管 L1 共享纹理及其 Win32 NT Handle 的资源持有者（Drop 时自动释放句柄）。
pub(crate) struct SharedTextureSlot {
    texture: ID3D11Texture2D,
    keyed_mutex: IDXGIKeyedMutex,
    nt_handle_raw: isize,
    width: u32,
    height: u32,
}

impl SharedTextureSlot {
    /// 创建可供 `VK_KHR_external_memory_win32` + `VK_KHR_win32_keyed_mutex` 导入的 D3D11 共享纹理。
    fn create(device: &ID3D11Device, width: u32, height: u32) -> Option<Self> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
            CPUAccessFlags: 0,
            MiscFlags: (D3D11_RESOURCE_MISC_SHARED_NTHANDLE.0
                | D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX.0) as u32,
        };
        let mut tex_opt: Option<ID3D11Texture2D> = None;
        unsafe {
            device
                .CreateTexture2D(&desc, None, Some(&mut tex_opt))
                .ok()?;
        }
        let texture = tex_opt?;
        let keyed_mutex: IDXGIKeyedMutex = texture.cast().ok()?;
        let resource1: IDXGIResource1 = texture.cast().ok()?;
        let nt_handle = unsafe {
            resource1
                .CreateSharedHandle(None, DXGI_SHARED_RESOURCE_READ.0, PCWSTR::null())
                .ok()?
        };
        Some(Self {
            texture,
            keyed_mutex,
            nt_handle_raw: nt_handle.0 as isize,
            width,
            height,
        })
    }

    fn export_info(&self, adapter_luid: [u8; 8], generation: u64) -> SharedTextureExportInfo {
        SharedTextureExportInfo {
            width: self.width,
            height: self.height,
            nt_handle: self.nt_handle_raw,
            adapter_luid,
            keyed_mutex_key: 0,
            generation,
        }
    }
}

impl Drop for SharedTextureSlot {
    fn drop(&mut self) {
        let handle = HANDLE(self.nt_handle_raw as *mut core::ffi::c_void);
        if !handle.is_invalid() {
            // SAFETY: `nt_handle_raw` 由本对象经 `IDXGIResource1::CreateSharedHandle` 独占创建，
            // 且 `SharedTextureSlot` 受 `Arc` 引用计数保护，仅在最后一份引用释放时关闭一次句柄。
            unsafe {
                let _ = CloseHandle(handle);
            }
        }
    }
}

/// L1 共享纹理导出租约（RAII 守卫）。
///
/// 只要调用方仍持有本租约，底层的 D3D11 共享纹理及其 Win32 NT Handle 不会被提前 `CloseHandle`，
/// 防止 WGC 尺寸变更或会话重建导致 Vulkan 导入端拿到悬空句柄。
#[derive(Clone)]
pub struct SharedTextureLease {
    _slot: Arc<SharedTextureSlot>,
    info: SharedTextureExportInfo,
}

impl SharedTextureLease {
    /// 返回受本租约保护的共享纹理导出元数据（NT Handle、尺寸、适配器 LUID 与代次）。
    #[must_use]
    pub const fn info(&self) -> SharedTextureExportInfo {
        self.info
    }
}

/// 跨线程共享的最新捕获帧与 L1 共享纹理导出状态。
#[derive(Default)]
pub(crate) struct CaptureMailbox {
    pub(crate) latest_rgba_frame: Option<WebViewFrame>,
    pub(crate) latest_shared_lease: Option<SharedTextureLease>,
    pub(crate) active_tier: Option<OffscreenCaptureTier>,
}

/// 活跃中的 WGC 离屏捕获会话封装。
pub(crate) struct WgcCaptureSession {
    frame_pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    active_flag: Arc<AtomicBool>,
    pub(crate) decision: CaptureTierDecision,
}

impl WgcCaptureSession {
    /// 启动针对离屏 WinRT `ContainerVisual` 的 WGC 捕获会话。
    ///
    /// 自动根据 `L1InteropEligibility` 决定启用 L1 共享纹理或 L2 Staging CPU 回读，
    /// 并遵循 `readback_policy` 确保 `take_latest_frame()` 稳定产出 RGBA8 帧。
    #[expect(clippy::too_many_arguments)]
    pub(crate) fn start(
        root_visual: &ContainerVisual,
        d3d: &D3d11CaptureDevice,
        width: u32,
        height: u32,
        vulkan_device_luid: Option<[u8; 8]>,
        vulkan_supports_ext_mem: bool,
        vulkan_supports_win32_sync: bool,
        readback_policy: CaptureReadbackPolicy,
        on_wake: Option<WebViewWakeCallback>,
        mailbox: Arc<Mutex<CaptureMailbox>>,
        generation_counter: Arc<AtomicU64>,
    ) -> WebViewResult<Self> {
        if !GraphicsCaptureSession::IsSupported().unwrap_or(false) {
            return Err(WebViewError::GraphicsCaptureUnavailable {
                reason: String::from("GraphicsCaptureSession::IsSupported returned false"),
            });
        }
        let item = GraphicsCaptureItem::CreateFromVisual(root_visual).map_err(|err| {
            WebViewError::GraphicsCaptureUnavailable {
                reason: format!("GraphicsCaptureItem::CreateFromVisual failed: {err}"),
            }
        })?;
        let frame_pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &d3d.winrt_device,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            2,
            SizeInt32 {
                Width: i32::try_from(width).unwrap_or(1280),
                Height: i32::try_from(height).unwrap_or(720),
            },
        )
        .map_err(|err| WebViewError::GraphicsCaptureUnavailable {
            reason: format!("Direct3D11CaptureFramePool::CreateFreeThreaded failed: {err}"),
        })?;

        let session = frame_pool.CreateCaptureSession(&item).map_err(|err| {
            WebViewError::GraphicsCaptureUnavailable {
                reason: format!("CreateCaptureSession failed: {err}"),
            }
        })?;
        let _ = session.SetIsCursorCaptureEnabled(false);
        let _ = session.SetIsBorderRequired(false);

        let shared_slot = if d3d.is_hardware {
            SharedTextureSlot::create(&d3d.device, width, height)
        } else {
            None
        };
        let decision = select_offscreen_capture_tier(L1InteropEligibility {
            d3d11_adapter_luid: d3d.adapter_luid,
            vulkan_device_luid,
            vulkan_supports_external_memory_win32: vulkan_supports_ext_mem,
            vulkan_supports_win32_sync,
            d3d11_shared_handle_ready: shared_slot.is_some(),
        });

        let staging_tex = create_staging_texture(&d3d.device, width, height)?;
        let active_flag = Arc::new(AtomicBool::new(true));

        if let Ok(mut mb) = mailbox.lock() {
            mb.active_tier = Some(decision.tier);
        }

        let gpu_state = Arc::new(Mutex::new(CaptureGpuState {
            device: d3d.device.clone(),
            context: d3d.context.clone(),
            staging: staging_tex,
            shared_slot: if decision.tier == OffscreenCaptureTier::SharedTextureL1 {
                shared_slot.map(Arc::new)
            } else {
                None
            },
            adapter_luid: d3d.adapter_luid.unwrap_or([0u8; 8]),
            readback_policy,
            on_wake,
        }));

        let active_clone = Arc::clone(&active_flag);
        let handler =
            TypedEventHandler::<Direct3D11CaptureFramePool, IInspectable>::new(move |pool, _| {
                if !active_clone.load(Ordering::Relaxed) {
                    return Ok(());
                }
                let Some(pool) = pool.as_ref() else {
                    return Ok(());
                };
                let Ok(frame) = pool.TryGetNextFrame() else {
                    return Ok(());
                };
                if let Ok(surface) = frame.Surface()
                    && let Ok(access) = surface.cast::<IDirect3DDxgiInterfaceAccess>()
                    && let Ok(tex) = unsafe { access.GetInterface::<ID3D11Texture2D>() }
                    && let Ok(mut guard) = gpu_state.lock()
                {
                    process_captured_texture(&mut guard, &tex, &mailbox, &generation_counter);
                }
                let _ = frame.Close();
                Ok(())
            });

        frame_pool.FrameArrived(&handler).map_err(|err| {
            WebViewError::GraphicsCaptureUnavailable {
                reason: format!("FrameArrived subscribe failed: {err}"),
            }
        })?;
        session
            .StartCapture()
            .map_err(|err| WebViewError::GraphicsCaptureUnavailable {
                reason: format!("GraphicsCaptureSession::StartCapture failed: {err}"),
            })?;

        Ok(Self {
            frame_pool,
            session,
            active_flag,
            decision,
        })
    }

    /// 停止捕获会话并释放帧池。
    pub(crate) fn stop(&self) {
        self.active_flag.store(false, Ordering::Relaxed);
        let _ = self.session.Close();
        let _ = self.frame_pool.Close();
    }
}

impl Drop for WgcCaptureSession {
    fn drop(&mut self) {
        self.stop();
    }
}

struct CaptureGpuState {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    staging: ID3D11Texture2D,
    shared_slot: Option<Arc<SharedTextureSlot>>,
    adapter_luid: [u8; 8],
    readback_policy: CaptureReadbackPolicy,
    on_wake: Option<WebViewWakeCallback>,
}

fn create_staging_texture(
    device: &ID3D11Device,
    width: u32,
    height: u32,
) -> WebViewResult<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width.max(1),
        Height: height.max(1),
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_STAGING,
        BindFlags: 0,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        MiscFlags: 0,
    };
    let mut staging: Option<ID3D11Texture2D> = None;
    unsafe {
        device
            .CreateTexture2D(&desc, None, Some(&mut staging))
            .map_err(|err| WebViewError::BackendFailure {
                reason: format!("CreateTexture2D(STAGING) failed: {err}"),
            })?;
    }
    staging.ok_or_else(|| WebViewError::BackendFailure {
        reason: String::from("CreateTexture2D(STAGING) returned None"),
    })
}

/// 处理单帧 WGC 纹理：按 `CaptureReadbackPolicy` 同步保障 L2 RGBA8 帧可得，并在新帧就绪时触发 `on_wake`。
fn process_captured_texture(
    state: &mut CaptureGpuState,
    src_tex: &ID3D11Texture2D,
    mailbox: &Arc<Mutex<CaptureMailbox>>,
    generation_counter: &Arc<AtomicU64>,
) {
    let mut src_desc = D3D11_TEXTURE2D_DESC::default();
    // SAFETY: `src_tex` 是刚从当前 WGC 帧表面取出的有效 `ID3D11Texture2D` 接口指针。
    unsafe { src_tex.GetDesc(&mut src_desc) };
    if src_desc.Width == 0 || src_desc.Height == 0 {
        return;
    }

    let generation = generation_counter.fetch_add(1, Ordering::Relaxed) + 1;

    // L1 路径：将帧拷贝到受 `Arc<SharedTextureSlot>` 与 KeyedMutex 保护的共享纹理；
    // 若尺寸变更重建或 `AcquireSync` 失败，立即释放旧共享槽并降级回 L2。
    let mut l1_lease = None;
    if let Some(ref slot) = state.shared_slot {
        if slot.width != src_desc.Width || slot.height != src_desc.Height {
            state.shared_slot =
                SharedTextureSlot::create(&state.device, src_desc.Width, src_desc.Height)
                    .map(Arc::new);
        }
        if let Some(ref slot) = state.shared_slot {
            // SAFETY: `slot.keyed_mutex` 由同一 D3D11 设备上的共享纹理查询所得，键值 0 用于采集端独占写入。
            let acquired = unsafe { slot.keyed_mutex.AcquireSync(0, 50).is_ok() };
            if acquired {
                // SAFETY: `slot.texture` 与 `src_tex` 尺寸、格式均为 `B8G8R8A8_UNORM`，且当前持有 KeyedMutex。
                unsafe {
                    state.context.CopyResource(&slot.texture, src_tex);
                    state.context.Flush();
                    let _ = slot.keyed_mutex.ReleaseSync(0);
                }
                l1_lease = Some(SharedTextureLease {
                    _slot: Arc::clone(slot),
                    info: slot.export_info(state.adapter_luid, generation),
                });
            } else {
                // `AcquireSync` 超时或设备丢失：放弃失效共享槽，触发平滑降级至 L2。
                state.shared_slot = None;
            }
        }
    }

    // 按捕获回读策略决定是否产出 CPU 可消费的 RGBA8 帧，默认 `AlwaysRgba8` 防止 L1 激活时静默白屏；
    // 若检出全帧 `alpha == 0` 的未合成透明空帧，直接整帧丢弃且不更新邮箱或唤醒主循环。
    let rgba_frame = if state
        .readback_policy
        .should_readback_rgba8(l1_lease.is_some())
    {
        match readback_staging_rgba8(state, src_tex, src_desc.Width, src_desc.Height, generation) {
            StagingReadbackOutcome::Frame(frame) => Some(frame),
            StagingReadbackOutcome::EmptyTransparentFrame => return,
            StagingReadbackOutcome::Skipped => None,
        }
    } else {
        None
    };

    let has_new_output = l1_lease.is_some() || rgba_frame.is_some();
    if let Ok(mut mb) = mailbox.lock() {
        if let Some(lease) = l1_lease {
            mb.latest_shared_lease = Some(lease);
            mb.active_tier = Some(OffscreenCaptureTier::SharedTextureL1);
        } else {
            mb.latest_shared_lease = None;
            mb.active_tier = Some(OffscreenCaptureTier::StagingReadbackL2);
        }
        if let Some(frame) = rgba_frame {
            mb.latest_rgba_frame = Some(frame);
        }
    }

    if has_new_output && let Some(ref on_wake) = state.on_wake {
        on_wake();
    }
}

/// L2 D3D11 Staging 回读结果分类。
enum StagingReadbackOutcome {
    /// 已合成的有效 RGBA8 帧（至少存在一个 `alpha > 0` 的像素）。
    Frame(WebViewFrame),
    /// 全帧所有像素 `alpha == 0` 的未合成透明空帧，应直接丢弃。
    EmptyTransparentFrame,
    /// 因纹理重建失败、`Map` 失败或步长非法而安全跳过。
    Skipped,
}

/// 将 `B8G8R8A8_UNORM` 行缓冲转换为紧凑 `RGBA8`，保留源纹理真实 alpha 通道；
/// 若整帧所有像素 `alpha == 0`（未合成空帧）或尺寸/步长非法则返回 `None`。
fn convert_bgra8_rows_to_rgba8_if_composited(
    src_bytes: &[u8],
    row_pitch: usize,
    width: usize,
    height: usize,
) -> Option<Vec<u8>> {
    if width == 0 || height == 0 {
        return None;
    }
    let row_bytes = width.checked_mul(4)?;
    if row_pitch < row_bytes {
        return None;
    }
    let required_src_bytes = (height - 1)
        .checked_mul(row_pitch)?
        .checked_add(row_bytes)?;
    if src_bytes.len() < required_src_bytes {
        return None;
    }
    let total_bytes = row_bytes.checked_mul(height)?;

    let mut rgba = vec![0u8; total_bytes];
    let mut has_non_zero_alpha = false;
    for y in 0..height {
        let src_start = y * row_pitch;
        let src_row = &src_bytes[src_start..src_start + row_bytes];
        let dst_row = &mut rgba[y * row_bytes..(y + 1) * row_bytes];
        for x in 0..width {
            let offset = x * 4;
            let alpha = src_row[offset + 3];
            dst_row[offset] = src_row[offset + 2];
            dst_row[offset + 1] = src_row[offset + 1];
            dst_row[offset + 2] = src_row[offset];
            dst_row[offset + 3] = alpha;
            if alpha != 0 {
                has_non_zero_alpha = true;
            }
        }
    }

    has_non_zero_alpha.then_some(rgba)
}

/// 执行 L2 D3D11 Staging CPU 回读（保留真实 alpha、拦截全零透明空帧，步长非法时安全跳过）。
fn readback_staging_rgba8(
    state: &mut CaptureGpuState,
    src_tex: &ID3D11Texture2D,
    width_u32: u32,
    height_u32: u32,
    generation: u64,
) -> StagingReadbackOutcome {
    let mut stg_desc = D3D11_TEXTURE2D_DESC::default();
    // SAFETY: `state.staging` 为本设备持有的有效 Staging 纹理。
    unsafe { state.staging.GetDesc(&mut stg_desc) };
    if stg_desc.Width != width_u32 || stg_desc.Height != height_u32 {
        match create_staging_texture(&state.device, width_u32, height_u32) {
            Ok(new_staging) => state.staging = new_staging,
            Err(_) => return StagingReadbackOutcome::Skipped,
        }
    }

    let Ok(width) = usize::try_from(width_u32) else {
        return StagingReadbackOutcome::Skipped;
    };
    let Ok(height) = usize::try_from(height_u32) else {
        return StagingReadbackOutcome::Skipped;
    };
    if width == 0 || height == 0 {
        return StagingReadbackOutcome::Skipped;
    }
    let Some(row_bytes) = width.checked_mul(4) else {
        return StagingReadbackOutcome::Skipped;
    };

    // SAFETY: 经上述尺寸校验，`state.staging` 与 `src_tex` 宽高及格式（`B8G8R8A8_UNORM`）严格一致；
    // `Map(READ)` 成功后先校验指针非空且 `RowPitch >= width * 4` 再按精确字节范围切片读取，
    // 并在返回前无条件 `Unmap`。
    unsafe {
        state.context.CopyResource(&state.staging, src_tex);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        if state
            .context
            .Map(&state.staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
            .is_err()
        {
            return StagingReadbackOutcome::Skipped;
        }

        let row_pitch = mapped.RowPitch as usize;
        let outcome = if !mapped.pData.is_null() && row_pitch >= row_bytes {
            let required_src_bytes = (height - 1)
                .checked_mul(row_pitch)
                .and_then(|v| v.checked_add(row_bytes));
            if let Some(byte_len) = required_src_bytes {
                let src_bytes = std::slice::from_raw_parts(mapped.pData.cast::<u8>(), byte_len);
                match convert_bgra8_rows_to_rgba8_if_composited(src_bytes, row_pitch, width, height)
                {
                    Some(rgba) => StagingReadbackOutcome::Frame(WebViewFrame {
                        width: width_u32,
                        height: height_u32,
                        generation,
                        pixels_rgba8: rgba,
                    }),
                    None => StagingReadbackOutcome::EmptyTransparentFrame,
                }
            } else {
                StagingReadbackOutcome::Skipped
            }
        } else {
            StagingReadbackOutcome::Skipped
        };

        state.context.Unmap(&state.staging, 0);
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::convert_bgra8_rows_to_rgba8_if_composited;

    #[test]
    fn all_zero_transparent_frame_is_filtered_out() {
        let bgra = vec![0u8; 2 * 2 * 4];
        assert!(convert_bgra8_rows_to_rgba8_if_composited(&bgra, 8, 2, 2).is_none());
    }

    #[test]
    fn colored_rgb_with_zero_alpha_frame_is_filtered_out() {
        let bgra = [
            0x20, 0x40, 0x80, 0x00, // alpha == 0
            0xFF, 0xAA, 0x55, 0x00, // alpha == 0
        ];
        assert!(convert_bgra8_rows_to_rgba8_if_composited(&bgra, 8, 2, 1).is_none());
    }

    #[test]
    fn pure_black_opaque_page_frame_passes_through() {
        let bgra = [
            0x00, 0x00, 0x00, 0xFF, // 纯黑不透明像素
            0x00, 0x00, 0x00, 0xFF,
        ];
        let rgba = convert_bgra8_rows_to_rgba8_if_composited(&bgra, 8, 2, 1)
            .expect("opaque black frame must not be dropped");
        assert_eq!(rgba, vec![0x00, 0x00, 0x00, 0xFF, 0x00, 0x00, 0x00, 0xFF]);
    }

    #[test]
    fn bgra_to_rgba_preserves_true_alpha_and_handles_row_pitch() {
        // 宽度 2（8 字节），row_pitch 12（行尾 4 字节对齐填充），末行无尾填充
        let bgra = [
            // 第 0 行：像素 (B=10, G=20, R=30, A=128) 与 (B=0, G=0, R=0, A=0) + 4 字节填充
            10, 20, 30, 128, 0, 0, 0, 0, 0xDE, 0xAD, 0xBE, 0xEF,
            // 第 1 行：像素 (B=1, G=2, R=3, A=64) 与 (B=4, G=5, R=6, A=255)
            1, 2, 3, 64, 4, 5, 6, 255,
        ];
        let rgba = convert_bgra8_rows_to_rgba8_if_composited(&bgra, 12, 2, 2)
            .expect("composited frame with non-zero alpha must pass");
        assert_eq!(
            rgba,
            vec![
                30, 20, 10, 128, 0, 0, 0, 0, // 第 0 行保留真实 alpha
                3, 2, 1, 64, 6, 5, 4, 255, // 第 1 行保留真实 alpha
            ]
        );
    }
}
