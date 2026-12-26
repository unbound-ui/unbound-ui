use unbound_icons::SystemIconKind;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemIconPixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[must_use]
pub const fn system_icons_available() -> bool {
    cfg!(windows)
}

#[must_use]
pub fn extract_system_icon_rgba(
    kind: &SystemIconKind,
    desired_px: u32,
) -> Option<SystemIconPixels> {
    #[cfg(windows)]
    {
        win32_impl::extract_system_icon_rgba_win32(kind, desired_px)
    }
    #[cfg(not(windows))]
    {
        let _ = (kind, desired_px);
        None
    }
}

#[cfg(windows)]
mod win32_impl {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    use unbound_icons::{StockIconId, SystemIconKind};
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
        DeleteObject, GetDIBits, GetObjectW, HGDIOBJ,
    };
    use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
    use windows::Win32::UI::Shell::{
        SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_SMALLICON, SHGFI_USEFILEATTRIBUTES,
        SHGSI_ICON, SHGSI_LARGEICON, SHGSI_SMALLICON, SHGetFileInfoW, SHGetStockIconInfo,
        SHSTOCKICONID, SHSTOCKICONINFO, SIID_APPLICATION, SIID_DESKTOPPC, SIID_DOCNOASSOC,
        SIID_DRIVECD, SIID_DRIVEFIXED, SIID_DRIVENET, SIID_DRIVEREMOVE, SIID_ERROR, SIID_FIND,
        SIID_FOLDER, SIID_FOLDEROPEN, SIID_HELP, SIID_INFO, SIID_LINK, SIID_LOCK, SIID_RECYCLER,
        SIID_RECYCLERFULL, SIID_SETTINGS, SIID_SHIELD, SIID_WARNING,
    };
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};
    use windows::core::PCWSTR;

    use super::SystemIconPixels;

    fn map_stock_id(id: StockIconId) -> SHSTOCKICONID {
        match id {
            StockIconId::Folder => SIID_FOLDER,
            StockIconId::FolderOpen => SIID_FOLDEROPEN,
            StockIconId::Recycler => SIID_RECYCLER,
            StockIconId::RecyclerFull => SIID_RECYCLERFULL,
            StockIconId::Shield => SIID_SHIELD,
            StockIconId::Info => SIID_INFO,
            StockIconId::Warning => SIID_WARNING,
            StockIconId::Error => SIID_ERROR,
            StockIconId::Help => SIID_HELP,
            StockIconId::Find => SIID_FIND,
            StockIconId::Settings => SIID_SETTINGS,
            StockIconId::Lock => SIID_LOCK,
            StockIconId::DriveFixed => SIID_DRIVEFIXED,
            StockIconId::DriveRemovable => SIID_DRIVEREMOVE,
            StockIconId::DriveOptical => SIID_DRIVECD,
            StockIconId::DriveNet => SIID_DRIVENET,
            StockIconId::DesktopPc => SIID_DESKTOPPC,
            StockIconId::DocumentNoAssoc => SIID_DOCNOASSOC,
            StockIconId::Application => SIID_APPLICATION,
            StockIconId::LinkOverlay => SIID_LINK,
        }
    }

    fn to_wide_null(s: &OsStr) -> Vec<u16> {
        let mut wide: Vec<u16> = s.encode_wide().collect();
        wide.push(0);
        wide
    }

    pub(super) fn extract_system_icon_rgba_win32(
        kind: &SystemIconKind,
        desired_px: u32,
    ) -> Option<SystemIconPixels> {
        let use_small = desired_px <= 20;
        let hicon = match kind {
            SystemIconKind::Stock(id) => {
                let mut info = SHSTOCKICONINFO {
                    cbSize: std::mem::size_of::<SHSTOCKICONINFO>() as u32,
                    ..Default::default()
                };
                let flags = SHGSI_ICON
                    | if use_small {
                        SHGSI_SMALLICON
                    } else {
                        SHGSI_LARGEICON
                    };
                // SAFETY: `info.cbSize` 已按 Win32 契约初始化，仅读取返回的 `hIcon`。
                let hr = unsafe { SHGetStockIconInfo(map_stock_id(*id), flags, &mut info) };
                if hr.is_err() || info.hIcon.is_invalid() {
                    return None;
                }
                info.hIcon
            }
            SystemIconKind::FileExtension(ext) => {
                let name = if ext.starts_with('.') {
                    format!("file{ext}")
                } else {
                    format!("file.{ext}")
                };
                let wide = to_wide_null(OsStr::new(&name));
                let mut sfi = SHFILEINFOW::default();
                let flags = SHGFI_ICON
                    | SHGFI_USEFILEATTRIBUTES
                    | if use_small {
                        SHGFI_SMALLICON
                    } else {
                        SHGFI_LARGEICON
                    };
                // SAFETY: `wide` 以 NUL 结尾，`sfi` 为有效可写栈结构体。
                let ok = unsafe {
                    SHGetFileInfoW(
                        PCWSTR(wide.as_ptr()),
                        FILE_ATTRIBUTE_NORMAL,
                        Some(&mut sfi),
                        std::mem::size_of::<SHFILEINFOW>() as u32,
                        flags,
                    )
                };
                if ok == 0 || sfi.hIcon.is_invalid() {
                    return None;
                }
                sfi.hIcon
            }
            SystemIconKind::FilePath(path) => {
                let wide = to_wide_null(path.as_os_str());
                let mut sfi = SHFILEINFOW::default();
                let flags = SHGFI_ICON
                    | if use_small {
                        SHGFI_SMALLICON
                    } else {
                        SHGFI_LARGEICON
                    };
                // SAFETY: `wide` 以 NUL 结尾，`sfi` 为有效可写栈结构体。
                let ok = unsafe {
                    SHGetFileInfoW(
                        PCWSTR(wide.as_ptr()),
                        Default::default(),
                        Some(&mut sfi),
                        std::mem::size_of::<SHFILEINFOW>() as u32,
                        flags,
                    )
                };
                if ok == 0 || sfi.hIcon.is_invalid() {
                    return None;
                }
                sfi.hIcon
            }
        };

        let result = hicon_to_rgba8(hicon);
        // SAFETY: `hicon` 由本函数通过 Win32 API 创建，在此确定性释放。
        let _ = unsafe { DestroyIcon(hicon) };
        result
    }

    fn hicon_to_rgba8(hicon: HICON) -> Option<SystemIconPixels> {
        let mut icon_info = ICONINFO::default();
        // SAFETY: `hicon` 为有效图标句柄，`icon_info` 为可写栈结构体。
        unsafe { GetIconInfo(hicon, &mut icon_info) }.ok()?;

        let hbm_color = icon_info.hbmColor;
        let hbm_mask = icon_info.hbmMask;

        let res = (|| -> Option<SystemIconPixels> {
            if hbm_color.is_invalid() {
                return None;
            }
            let mut bm = BITMAP::default();
            // SAFETY: 读取有效 `HBITMAP` 元数据。
            let got = unsafe {
                GetObjectW(
                    HGDIOBJ(hbm_color.0),
                    std::mem::size_of::<BITMAP>() as i32,
                    Some((&mut bm as *mut BITMAP).cast()),
                )
            };
            if got == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 {
                return None;
            }
            let w = bm.bmWidth as u32;
            let h = bm.bmHeight as u32;

            // SAFETY: 创建屏幕兼容内存 DC，在本闭包结束前必定 `DeleteDC`。
            let hdc = unsafe { CreateCompatibleDC(None) };
            if hdc.is_invalid() {
                return None;
            }

            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };

            let mut bgra = vec![0u8; (w as usize) * (h as usize) * 4];
            // SAFETY: `bgra` 长度精确等于 `w * h * 4`，`bmi` 已按 32bpp top-down 初始化。
            let scanlines = unsafe {
                GetDIBits(
                    hdc,
                    hbm_color,
                    0,
                    h,
                    Some(bgra.as_mut_ptr().cast()),
                    &mut bmi,
                    DIB_RGB_COLORS,
                )
            };

            let has_alpha = bgra.chunks_exact(4).any(|p| p[3] != 0);
            if scanlines > 0 && !has_alpha && !hbm_mask.is_invalid() {
                let mut mask_bgra = vec![0u8; (w as usize) * (h as usize) * 4];
                // SAFETY: `mask_bgra` 长度与 `bmi` 匹配。
                let mask_lines = unsafe {
                    GetDIBits(
                        hdc,
                        hbm_mask,
                        0,
                        h,
                        Some(mask_bgra.as_mut_ptr().cast()),
                        &mut bmi,
                        DIB_RGB_COLORS,
                    )
                };
                if mask_lines > 0 {
                    for (px, mpx) in bgra.chunks_exact_mut(4).zip(mask_bgra.chunks_exact(4)) {
                        px[3] = if mpx[0] == 0 { 255 } else { 0 };
                    }
                }
            }

            // SAFETY: 释放本函数创建的内存 DC。
            let _ = unsafe { DeleteDC(hdc) };

            if scanlines == 0 {
                return None;
            }

            for px in bgra.chunks_exact_mut(4) {
                px.swap(0, 2);
            }

            Some(SystemIconPixels {
                width: w,
                height: h,
                rgba: bgra,
            })
        })();

        // SAFETY: 释放 `GetIconInfo` 返回的两个 GDI 位图句柄。
        if !hbm_color.is_invalid() {
            let _ = unsafe { DeleteObject(HGDIOBJ(hbm_color.0)) };
        }
        if !hbm_mask.is_invalid() {
            let _ = unsafe { DeleteObject(HGDIOBJ(hbm_mask.0)) };
        }
        res
    }
}

#[cfg(test)]
mod tests {
    use super::{extract_system_icon_rgba, system_icons_available};
    use unbound_icons::{StockIconId, SystemIconKind};

    #[test]
    fn system_icon_availability_matches_platform() {
        #[cfg(not(windows))]
        {
            assert!(!system_icons_available());
            assert!(
                extract_system_icon_rgba(&SystemIconKind::Stock(StockIconId::Folder), 20).is_none()
            );
        }
        #[cfg(windows)]
        {
            assert!(system_icons_available());
            let _ = extract_system_icon_rgba(&SystemIconKind::Stock(StockIconId::Folder), 20);
        }
    }
}
