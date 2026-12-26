use crate::window::ScreenRect;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureError {
    Unsupported(String),
    Failed(String),
}

impl core::fmt::Display for CaptureError {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Unsupported(reason) | Self::Failed(reason) => formatter.write_str(reason),
        }
    }
}

impl std::error::Error for CaptureError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapturedScreen {
    pub origin: ScreenRect,
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

impl CapturedScreen {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0 || self.bgra.is_empty()
    }

    #[must_use]
    pub fn index_of(&self, x: i32, y: i32) -> Option<usize> {
        let local_x = x.checked_sub(self.origin.x)?;
        let local_y = y.checked_sub(self.origin.y)?;
        if local_x < 0
            || local_y < 0
            || local_x as u32 >= self.width
            || local_y as u32 >= self.height
        {
            return None;
        }
        let byte_idx = (local_y as usize)
            .checked_mul(self.width as usize)?
            .checked_add(local_x as usize)?
            .checked_mul(4)?;
        (byte_idx.checked_add(4)? <= self.bgra.len()).then_some(byte_idx)
    }
}

#[must_use]
pub fn clamp_to_screen(requested: ScreenRect, screen: ScreenRect) -> Option<ScreenRect> {
    if requested.is_empty() || screen.is_empty() {
        return None;
    }
    let left = i64::from(requested.x).max(i64::from(screen.x));
    let top = i64::from(requested.y).max(i64::from(screen.y));
    let right = (i64::from(requested.x) + i64::from(requested.width))
        .min(i64::from(screen.x) + i64::from(screen.width));
    let bottom = (i64::from(requested.y) + i64::from(requested.height))
        .min(i64::from(screen.y) + i64::from(screen.height));
    if right <= left || bottom <= top {
        return None;
    }
    Some(ScreenRect::new(
        i32::try_from(left).ok()?,
        i32::try_from(top).ok()?,
        u32::try_from(right - left).ok()?,
        u32::try_from(bottom - top).ok()?,
    ))
}

#[must_use]
pub fn screen_rect_uv(rect: ScreenRect, screen: ScreenRect) -> [f32; 4] {
    let Some(clamped) = clamp_to_screen(rect, screen) else {
        return [0.0, 0.0, 1.0, 1.0];
    };
    [
        (i64::from(clamped.x) - i64::from(screen.x)) as f32 / screen.width as f32,
        (i64::from(clamped.y) - i64::from(screen.y)) as f32 / screen.height as f32,
        clamped.width as f32 / screen.width as f32,
        clamped.height as f32 / screen.height as f32,
    ]
}

#[must_use]
pub fn normalize_x11_bgrx_to_bgra(src: &[u8]) -> Vec<u8> {
    let mut out = src.to_vec();
    for pixel in out.chunks_exact_mut(4) {
        pixel[3] = 0xFF;
    }
    out
}

pub fn capture_screen_region(requested: ScreenRect) -> Result<CapturedScreen, CaptureError> {
    #[cfg(windows)]
    {
        capture_impl(requested)
    }
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    {
        capture_linux_impl(requested)
    }
    #[cfg(not(any(
        windows,
        all(unix, not(target_os = "macos"), not(target_os = "android"))
    )))]
    {
        let _ = requested;
        Err(CaptureError::Unsupported(
            "screen capture is not implemented on this platform".to_string(),
        ))
    }
}

#[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
fn capture_linux_impl(requested: ScreenRect) -> Result<CapturedScreen, CaptureError> {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{ConnectionExt, ImageFormat};
    use x11rb::xcb_ffi::XCBConnection;

    if crate::linux_backend::active_linux_backend()
        == Some(crate::linux_backend::LinuxBackendKind::Wayland)
    {
        return Err(CaptureError::Unsupported(
            "screen capture is unsupported on Wayland compositors without portal authorization"
                .to_string(),
        ));
    }

    let (conn, screen_num) = XCBConnection::connect(None).map_err(|e| {
        CaptureError::Unsupported(format!(
            "X11 screen capture unavailable (no X11 display or libxcb): {e}"
        ))
    })?;
    let screen = &conn.setup().roots[screen_num];
    let primary = ScreenRect::new(
        0,
        0,
        u32::from(screen.width_in_pixels),
        u32::from(screen.height_in_pixels),
    );
    let region = clamp_to_screen(requested, primary).ok_or_else(|| {
        CaptureError::Failed(format!(
            "capture region {}x{} at ({}, {}) does not intersect the primary screen",
            requested.width, requested.height, requested.x, requested.y
        ))
    })?;
    let x = i16::try_from(region.x)
        .map_err(|_| CaptureError::Failed("capture x is out of X11 range".to_string()))?;
    let y = i16::try_from(region.y)
        .map_err(|_| CaptureError::Failed("capture y is out of X11 range".to_string()))?;
    let w = u16::try_from(region.width)
        .map_err(|_| CaptureError::Failed("capture width is out of X11 range".to_string()))?;
    let h = u16::try_from(region.height)
        .map_err(|_| CaptureError::Failed("capture height is out of X11 range".to_string()))?;

    let reply = conn
        .get_image(ImageFormat::Z_PIXMAP, screen.root, x, y, w, h, !0u32)
        .map_err(|e| CaptureError::Failed(format!("X11 GetImage request failed: {e}")))?
        .reply()
        .map_err(|e| CaptureError::Failed(format!("X11 GetImage reply failed: {e}")))?;

    let expected_bytes = region.width as usize * region.height as usize * 4;
    if reply.data.len() != expected_bytes {
        return Err(CaptureError::Failed(format!(
            "X11 GetImage returned {} bytes, expected {expected_bytes}",
            reply.data.len()
        )));
    }
    let bgra = normalize_x11_bgrx_to_bgra(&reply.data);
    Ok(CapturedScreen {
        origin: region,
        width: region.width,
        height: region.height,
        bgra,
    })
}

#[cfg(windows)]
fn capture_impl(requested: ScreenRect) -> Result<CapturedScreen, CaptureError> {
    use core::mem::size_of;

    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, HGDIOBJ, RGBQUAD, ReleaseDC,
        SRCCOPY, SelectObject,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

    // SAFETY: 两个调用都是无参数的全局指标查询，不涉及指针或句柄。
    let screen = {
        let width = unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(0) as u32;
        let height = unsafe { GetSystemMetrics(SM_CYSCREEN) }.max(0) as u32;
        ScreenRect::new(0, 0, width, height)
    };
    let region = clamp_to_screen(requested, screen).ok_or_else(|| {
        CaptureError::Failed(format!(
            "capture region {}x{} at ({}, {}) does not intersect the primary screen",
            requested.width, requested.height, requested.x, requested.y
        ))
    })?;
    let width = i32::try_from(region.width)
        .map_err(|_| CaptureError::Failed("capture width is out of range".to_string()))?;
    let height = i32::try_from(region.height)
        .map_err(|_| CaptureError::Failed("capture height is out of range".to_string()))?;

    // SAFETY: 传入空窗口句柄表示整个屏幕；返回的 DC 在使用后统一释放。
    let screen_dc = unsafe { GetDC(None) };
    if screen_dc.is_invalid() {
        return Err(CaptureError::Unsupported(
            "no screen device context is available".to_string(),
        ));
    }
    // SAFETY: 屏幕 DC 有效，创建兼容 DC；失败时返回无效句柄。
    let memory_dc = unsafe { CreateCompatibleDC(Some(screen_dc)) };
    if memory_dc.is_invalid() {
        // SAFETY: 只释放本函数取得的屏幕 DC。
        unsafe { ReleaseDC(None, screen_dc) };
        return Err(CaptureError::Failed(
            "could not create a compatible device context".to_string(),
        ));
    }
    // SAFETY: 两个参数都是本函数持有的有效 DC 与正尺寸。
    let bitmap = unsafe { CreateCompatibleBitmap(screen_dc, width, height) };
    if bitmap.is_invalid() {
        // SAFETY: 释放本函数创建的资源。
        unsafe {
            let _ = DeleteDC(memory_dc);
            ReleaseDC(None, screen_dc);
        }
        return Err(CaptureError::Failed(
            "could not create a compatible bitmap".to_string(),
        ));
    }
    // SAFETY: 位图与 DC 都有效；原对象在收尾时选回，避免泄漏。
    let previous = unsafe { SelectObject(memory_dc, HGDIOBJ(bitmap.0)) };
    // SAFETY: 源 DC 是屏幕 DC，目标坐标从 0 开始，源坐标是钳制后的屏幕原点。
    let blit = unsafe {
        BitBlt(
            memory_dc,
            0,
            0,
            width,
            height,
            Some(screen_dc),
            region.x,
            region.y,
            SRCCOPY,
        )
    };

    let mut bgra = vec![0_u8; region.width as usize * region.height as usize * 4];
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        bmiColors: [RGBQUAD::default()],
    };
    let copied = if blit.is_ok() {
        // SAFETY: 缓冲区长度与位图尺寸一致，格式结构体已填好。
        unsafe {
            GetDIBits(
                memory_dc,
                bitmap,
                0,
                region.height,
                Some(bgra.as_mut_ptr().cast()),
                &mut info,
                DIB_RGB_COLORS,
            )
        }
    } else {
        0
    };

    // SAFETY: 只释放本函数创建的对象；选回原对象后再删除位图与 DC。
    unsafe {
        if !previous.is_invalid() {
            SelectObject(memory_dc, previous);
        }
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        let _ = DeleteDC(memory_dc);
        ReleaseDC(None, screen_dc);
    }

    blit.map_err(|error| CaptureError::Failed(format!("BitBlt failed: {error}")))?;
    if copied as u32 != region.height {
        return Err(CaptureError::Failed(format!(
            "GetDIBits copied {copied} of {} rows",
            region.height
        )));
    }
    Ok(CapturedScreen {
        origin: region,
        width: region.width,
        height: region.height,
        bgra,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: ScreenRect = ScreenRect::new(0, 0, 1920, 1080);

    #[test]
    fn origin_is_subtracted_from_uv() {
        let screen = ScreenRect::new(1920, 0, 1920, 1080);
        let rect = ScreenRect::new(2020, 100, 400, 300);
        let uv = screen_rect_uv(rect, screen);
        assert!((uv[0] - 100.0 / 1920.0).abs() < 1e-6, "uv = {uv:?}");
        assert!((uv[1] - 100.0 / 1080.0).abs() < 1e-6, "uv = {uv:?}");
        assert!((uv[2] - 400.0 / 1920.0).abs() < 1e-6, "uv = {uv:?}");
        assert!((uv[3] - 300.0 / 1080.0).abs() < 1e-6, "uv = {uv:?}");
    }

    #[test]
    fn partial_overflow_is_clamped_before_mapping() {
        let rect = ScreenRect::new(-200, -100, 800, 400);
        let clamped = clamp_to_screen(rect, SCREEN).expect("partial overlap should clamp");
        assert_eq!(clamped, ScreenRect::new(0, 0, 600, 300));
        let uv = screen_rect_uv(rect, SCREEN);
        assert!((uv[0]).abs() < 1e-6, "uv = {uv:?}");
        assert!((uv[1]).abs() < 1e-6, "uv = {uv:?}");
        assert!((uv[2] - 600.0 / 1920.0).abs() < 1e-6, "uv = {uv:?}");
        assert!((uv[3] - 300.0 / 1080.0).abs() < 1e-6, "uv = {uv:?}");
    }

    #[test]
    fn rect_on_another_monitor_is_clamped_into_the_screen() {
        let screen = ScreenRect::new(1920, 0, 1920, 1080);
        let rect = ScreenRect::new(1700, 500, 800, 300);
        let clamped = clamp_to_screen(rect, screen).expect("cross-screen overlap should clamp");
        assert_eq!(clamped, ScreenRect::new(1920, 500, 580, 300));
    }

    #[test]
    fn rect_outside_the_screen_has_no_intersection() {
        assert_eq!(
            clamp_to_screen(ScreenRect::new(2000, 0, 100, 100), SCREEN),
            None
        );
        assert_eq!(
            clamp_to_screen(ScreenRect::new(-500, 0, 400, 100), SCREEN),
            None
        );
        assert_eq!(
            screen_rect_uv(ScreenRect::new(2000, 0, 100, 100), SCREEN),
            [0.0, 0.0, 1.0, 1.0]
        );
    }

    #[test]
    fn captured_pixel_lookup_uses_the_capture_origin() {
        let captured = CapturedScreen {
            origin: ScreenRect::new(1920, 0, 10, 10),
            width: 10,
            height: 10,
            bgra: vec![0; 10 * 10 * 4],
        };
        assert_eq!(captured.index_of(1920, 0), Some(0));
        assert_eq!(captured.index_of(1925, 5), Some((5 * 10 + 5) * 4));
        assert_eq!(captured.index_of(1919, 0), None);
        assert_eq!(captured.index_of(1930, 0), None);

        let truncated = CapturedScreen {
            origin: ScreenRect::new(0, 0, 10, 10),
            width: 10,
            height: 10,
            bgra: vec![0; 8],
        };
        assert_eq!(truncated.index_of(0, 0), Some(0));
        assert_eq!(truncated.index_of(2, 0), None);

        let uv = screen_rect_uv(
            ScreenRect::new(0, 0, 100, 100),
            ScreenRect::new(i32::MIN, i32::MIN, u32::MAX, u32::MAX),
        );
        assert!(uv.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn normalize_x11_bgrx_to_bgra_sets_opaque_alpha() {
        let raw = vec![10, 20, 30, 0, 40, 50, 60, 128];
        let bgra = normalize_x11_bgrx_to_bgra(&raw);
        assert_eq!(bgra, vec![10, 20, 30, 255, 40, 50, 60, 255]);
    }

    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    #[test]
    fn wayland_backend_screen_capture_returns_unsupported_error() {
        let prev = crate::linux_backend::active_linux_backend();
        crate::linux_backend::set_active_linux_backend(Some(
            crate::linux_backend::LinuxBackendKind::Wayland,
        ));
        let res = capture_screen_region(ScreenRect::new(0, 0, 64, 64));
        crate::linux_backend::set_active_linux_backend(prev);
        assert!(matches!(res, Err(CaptureError::Unsupported(_))));
    }
}
