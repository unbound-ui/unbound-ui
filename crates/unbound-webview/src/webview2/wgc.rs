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
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_CPU_ACCESS_READ,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX, D3D11_RESOURCE_MISC_SHARED_NTHANDLE, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, D3D11CreateDevice,
    ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{
    DXGI_SHARED_RESOURCE_READ, IDXGIAdapter, IDXGIDevice, IDXGIKeyedMutex, IDXGIResource1,
};
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows_core::{IInspectable, Interface, PCWSTR};

use crate::capture_policy::{
    CaptureTierDecision, L1InteropEligibility, OffscreenCaptureTier, SharedTextureExportInfo,
    select_offscreen_capture_tier,
};
use crate::error::{WebViewError, WebViewResult};
use crate::types::WebViewFrame;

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
    /// 创建带 BGRA 支持的 D3D11 设备（优先物理硬件，无物理 GPU 时自动回退 WARP）。
    pub(crate) fn create() -> WebViewResult<Self> {
        let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        let mut is_hardware = false;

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
            is_hardware = true;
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
        let dxgi_device: IDXGIDevice =
            device.cast().map_err(|err| WebViewError::BackendFailure {
                reason: format!("failed to cast ID3D11Device to IDXGIDevice: {err}"),
            })?;

        let adapter_luid = query_dxgi_adapter_luid(&dxgi_device);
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

/// 查询 DXGI 设备对应的 8 字节小端序适配器 LUID。
fn query_dxgi_adapter_luid(dxgi_device: &IDXGIDevice) -> Option<[u8; 8]> {
    let adapter: IDXGIAdapter = unsafe { dxgi_device.GetAdapter().ok()? };
    let desc = unsafe { adapter.GetDesc().ok()? };
    let mut bytes = [0u8; 8];
    bytes[0..4].copy_from_slice(&desc.AdapterLuid.LowPart.to_le_bytes());
    bytes[4..8].copy_from_slice(&desc.AdapterLuid.HighPart.to_le_bytes());
    if u64::from_le_bytes(bytes) == 0 {
        None
    } else {
        Some(bytes)
    }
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
            unsafe {
                let _ = CloseHandle(handle);
            }
        }
    }
}

/// 跨线程共享的最新捕获帧与 L1 共享纹理导出状态。
#[derive(Default)]
pub(crate) struct CaptureMailbox {
    pub(crate) latest_rgba_frame: Option<WebViewFrame>,
    pub(crate) latest_shared_export: Option<SharedTextureExportInfo>,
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
    /// 自动根据 `L1InteropEligibility` 决定启用 L1 共享纹理或 L2 Staging CPU 回读。
    #[expect(clippy::too_many_arguments)]
    pub(crate) fn start(
        root_visual: &ContainerVisual,
        d3d: &D3d11CaptureDevice,
        width: u32,
        height: u32,
        vulkan_device_luid: Option<[u8; 8]>,
        vulkan_supports_ext_mem: bool,
        vulkan_supports_win32_sync: bool,
        mailbox: Arc<Mutex<CaptureMailbox>>,
        generation_counter: Arc<AtomicU64>,
    ) -> WebViewResult<Self> {
        let item = GraphicsCaptureItem::CreateFromVisual(root_visual).map_err(|err| {
            WebViewError::BackendFailure {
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
        .map_err(|err| WebViewError::BackendFailure {
            reason: format!("Direct3D11CaptureFramePool::CreateFreeThreaded failed: {err}"),
        })?;

        let session =
            frame_pool
                .CreateCaptureSession(&item)
                .map_err(|err| WebViewError::BackendFailure {
                    reason: format!("CreateCaptureSession failed: {err}"),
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
                shared_slot
            } else {
                None
            },
            adapter_luid: d3d.adapter_luid.unwrap_or([0u8; 8]),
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

        frame_pool
            .FrameArrived(&handler)
            .map_err(|err| WebViewError::BackendFailure {
                reason: format!("FrameArrived subscribe failed: {err}"),
            })?;
        session
            .StartCapture()
            .map_err(|err| WebViewError::BackendFailure {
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
    shared_slot: Option<SharedTextureSlot>,
    adapter_luid: [u8; 8],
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

/// 处理单帧 WGC 纹理：若处于 L1 则同步拷贝至共享纹理，否则平滑降级至 L2 Staging CPU 回读。
fn process_captured_texture(
    state: &mut CaptureGpuState,
    src_tex: &ID3D11Texture2D,
    mailbox: &Arc<Mutex<CaptureMailbox>>,
    generation_counter: &Arc<AtomicU64>,
) {
    let mut src_desc = D3D11_TEXTURE2D_DESC::default();
    unsafe { src_tex.GetDesc(&mut src_desc) };
    if src_desc.Width == 0 || src_desc.Height == 0 {
        return;
    }

    let generation = generation_counter.fetch_add(1, Ordering::Relaxed) + 1;

    // L1 路径：将帧拷贝到共享 NT Handle 纹理（受 KeyedMutex 保护），失败时自动回退至 L2。
    let mut l1_export = None;
    if let Some(ref mut slot) = state.shared_slot {
        if slot.width != src_desc.Width || slot.height != src_desc.Height {
            state.shared_slot =
                SharedTextureSlot::create(&state.device, src_desc.Width, src_desc.Height);
        }
        if let Some(ref slot) = state.shared_slot {
            let acquired = unsafe { slot.keyed_mutex.AcquireSync(0, 50).is_ok() };
            if acquired {
                unsafe {
                    state.context.CopyResource(&slot.texture, src_tex);
                    state.context.Flush();
                    let _ = slot.keyed_mutex.ReleaseSync(0);
                }
                l1_export = Some(slot.export_info(state.adapter_luid, generation));
            }
        }
    }

    // L2 回读路径（同时确保 `WebViewHost::take_latest_frame()` 在所有环境下都可消费有效 RGBA8 帧）。
    let mut stg_desc = D3D11_TEXTURE2D_DESC::default();
    unsafe { state.staging.GetDesc(&mut stg_desc) };
    if stg_desc.Width != src_desc.Width || stg_desc.Height != src_desc.Height {
        if let Ok(new_staging) =
            create_staging_texture(&state.device, src_desc.Width, src_desc.Height)
        {
            state.staging = new_staging;
        }
    }

    let rgba_frame = unsafe {
        state.context.CopyResource(&state.staging, src_tex);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        if state
            .context
            .Map(&state.staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
            .is_ok()
        {
            let width = src_desc.Width as usize;
            let height = src_desc.Height as usize;
            let row_pitch = mapped.RowPitch as usize;
            let mut rgba = vec![0u8; width * height * 4];
            let src_ptr = mapped.pData.cast::<u8>();
            for y in 0..height {
                let src_row = std::slice::from_raw_parts(src_ptr.add(y * row_pitch), width * 4);
                let dst_row = &mut rgba[y * width * 4..(y + 1) * width * 4];
                for x in 0..width {
                    let offset = x * 4;
                    dst_row[offset] = src_row[offset + 2];
                    dst_row[offset + 1] = src_row[offset + 1];
                    dst_row[offset + 2] = src_row[offset];
                    dst_row[offset + 3] = 0xFF;
                }
            }
            state.context.Unmap(&state.staging, 0);
            Some(WebViewFrame {
                width: src_desc.Width,
                height: src_desc.Height,
                generation,
                pixels_rgba8: rgba,
            })
        } else {
            None
        }
    };

    if let Ok(mut mb) = mailbox.lock() {
        if let Some(export) = l1_export {
            mb.latest_shared_export = Some(export);
            mb.active_tier = Some(OffscreenCaptureTier::SharedTextureL1);
        } else if state.shared_slot.is_none() {
            mb.active_tier = Some(OffscreenCaptureTier::StagingReadbackL2);
        }
        if let Some(frame) = rgba_frame {
            mb.latest_rgba_frame = Some(frame);
        }
    }
}
