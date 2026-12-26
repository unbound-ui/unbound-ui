use unbound_math::color::Color;

pub const DEFAULT_SYSTEM_ACCENT_SRGB: [u8; 4] = [96, 205, 255, 255];

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct SystemAccentPalette {
    pub light3: [u8; 4],
    pub light2: [u8; 4],
    pub light1: [u8; 4],
    pub base: [u8; 4],
    pub dark1: [u8; 4],
    pub dark2: [u8; 4],
    pub dark3: [u8; 4],
}

impl SystemAccentPalette {
    #[must_use]
    pub const fn from_registry_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 28 {
            return None;
        }
        let light3 = [bytes[0], bytes[1], bytes[2], 255];
        let light2 = [bytes[4], bytes[5], bytes[6], 255];
        let light1 = [bytes[8], bytes[9], bytes[10], 255];
        let base = [bytes[12], bytes[13], bytes[14], 255];
        let dark1 = [bytes[16], bytes[17], bytes[18], 255];
        let dark2 = [bytes[20], bytes[21], bytes[22], 255];
        let dark3 = [bytes[24], bytes[25], bytes[26], 255];

        let all_black = (light3[0] | light3[1] | light3[2]) == 0
            && (light2[0] | light2[1] | light2[2]) == 0
            && (light1[0] | light1[1] | light1[2]) == 0
            && (base[0] | base[1] | base[2]) == 0
            && (dark1[0] | dark1[1] | dark1[2]) == 0
            && (dark2[0] | dark2[1] | dark2[2]) == 0
            && (dark3[0] | dark3[1] | dark3[2]) == 0;
        if all_black {
            return None;
        }

        Some(Self {
            light3,
            light2,
            light1,
            base,
            dark1,
            dark2,
            dark3,
        })
    }

    #[inline]
    fn to_linear(rgba: [u8; 4]) -> Color {
        Color::from_srgb8(rgba[0], rgba[1], rgba[2], rgba[3])
    }

    #[must_use]
    pub fn light3_color(self) -> Color {
        Self::to_linear(self.light3)
    }

    #[must_use]
    pub fn light2_color(self) -> Color {
        Self::to_linear(self.light2)
    }

    #[must_use]
    pub fn light1_color(self) -> Color {
        Self::to_linear(self.light1)
    }

    #[must_use]
    pub fn base_color(self) -> Color {
        Self::to_linear(self.base)
    }

    #[must_use]
    pub fn dark1_color(self) -> Color {
        Self::to_linear(self.dark1)
    }

    #[must_use]
    pub fn dark2_color(self) -> Color {
        Self::to_linear(self.dark2)
    }

    #[must_use]
    pub fn dark3_color(self) -> Color {
        Self::to_linear(self.dark3)
    }

    #[must_use]
    pub fn dark_primary_color(self) -> Color {
        self.light2_color()
    }

    #[must_use]
    pub fn dark_hover_color(self) -> Color {
        self.light1_color()
    }

    #[must_use]
    pub fn dark_pressed_color(self) -> Color {
        self.light3_color()
    }

    #[must_use]
    pub fn light_primary_color(self) -> Color {
        self.dark1_color()
    }

    #[must_use]
    pub fn light_hover_color(self) -> Color {
        self.dark2_color()
    }

    #[must_use]
    pub fn light_pressed_color(self) -> Color {
        self.dark3_color()
    }
}

#[must_use]
pub const fn decode_abgr_accent(abgr: u32) -> [u8; 4] {
    let r = (abgr & 0xFF) as u8;
    let g = ((abgr >> 8) & 0xFF) as u8;
    let b = ((abgr >> 16) & 0xFF) as u8;
    [r, g, b, 255]
}

#[must_use]
pub const fn decode_argb_colorization(argb: u32) -> [u8; 4] {
    let r = ((argb >> 16) & 0xFF) as u8;
    let g = ((argb >> 8) & 0xFF) as u8;
    let b = (argb & 0xFF) as u8;
    [r, g, b, 255]
}

#[must_use]
pub fn read_system_accent_palette() -> Option<SystemAccentPalette> {
    #[cfg(windows)]
    {
        win32::read_accent_palette()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[must_use]
pub fn read_system_accent_srgb8() -> Option<[u8; 4]> {
    #[cfg(windows)]
    {
        if let Some(palette) = win32::read_accent_palette() {
            return Some(palette.base);
        }
        win32::read_dwm_accent_srgb8()
    }
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    {
        crate::linux_dbus::cached_appearance().accent_srgb8
    }
    #[cfg(not(any(
        windows,
        all(unix, not(target_os = "macos"), not(target_os = "android"))
    )))]
    {
        None
    }
}

#[must_use]
pub fn read_system_accent_color() -> Option<Color> {
    read_system_accent_srgb8().map(|[r, g, b, a]| Color::from_srgb8(r, g, b, a))
}

#[must_use]
pub fn system_accent_color() -> Color {
    read_system_accent_color().unwrap_or_else(|| {
        let [r, g, b, a] = DEFAULT_SYSTEM_ACCENT_SRGB;
        Color::from_srgb8(r, g, b, a)
    })
}

#[cfg(windows)]
mod win32 {
    use core::ffi::c_void;

    use ::windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD, RegGetValueW,
    };
    use ::windows::core::{PCWSTR, w};

    use super::{SystemAccentPalette, decode_abgr_accent, decode_argb_colorization};

    pub(super) fn read_accent_palette() -> Option<SystemAccentPalette> {
        let mut buf = [0u8; 32];
        let mut size = buf.len() as u32;
        // SAFETY: `HKEY_CURRENT_USER` 与静态宽字符串字面量均有效；`buf` 与 `size` 指向栈上有效内存，
        // `RRF_RT_REG_BINARY` 保证内核最多写入 `buf.len()`（32）字节。
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent"),
                w!("AccentPalette"),
                RRF_RT_REG_BINARY,
                None,
                Some(buf.as_mut_ptr().cast::<c_void>()),
                Some(&raw mut size),
            )
        };
        if status.is_ok() && (size as usize) >= 28 {
            let len = (size as usize).min(buf.len());
            SystemAccentPalette::from_registry_bytes(&buf[..len])
        } else {
            None
        }
    }

    fn read_dwm_dword(value_name: PCWSTR) -> Option<u32> {
        let mut data: u32 = 0;
        let mut size = core::mem::size_of::<u32>() as u32;
        // SAFETY: `HKEY_CURRENT_USER` 与静态宽字符串字面量均有效；`data` 与 `size` 指向栈上有效内存，
        // `RRF_RT_REG_DWORD` 保证内核最多写入 4 字节。
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!("Software\\Microsoft\\Windows\\DWM"),
                value_name,
                RRF_RT_REG_DWORD,
                None,
                Some((&raw mut data).cast::<c_void>()),
                Some(&raw mut size),
            )
        };
        if status.is_ok() && data != 0 {
            Some(data)
        } else {
            None
        }
    }

    pub(super) fn read_dwm_accent_srgb8() -> Option<[u8; 4]> {
        if let Some(abgr) = read_dwm_dword(w!("AccentColor")) {
            return Some(decode_abgr_accent(abgr));
        }
        if let Some(argb) = read_dwm_dword(w!("ColorizationColor")) {
            return Some(decode_argb_colorization(argb));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_abgr_accent_extracts_rgb_with_opaque_alpha() {
        assert_eq!(decode_abgr_accent(0xFFE5_9ADB), [0xDB, 0x9A, 0xE5, 255]);
        assert_eq!(decode_abgr_accent(0x0011_2233), [0x33, 0x22, 0x11, 255]);
    }

    #[test]
    fn decode_argb_colorization_extracts_rgb_with_opaque_alpha() {
        assert_eq!(
            decode_argb_colorization(0xC400_78D4),
            [0x00, 0x78, 0xD4, 255]
        );
    }

    #[test]
    fn accent_palette_decodes_32_byte_win11_slots_with_opaque_alpha() {
        let raw: [u8; 32] = [
            0x99, 0xEB, 0xFF, 0x00, 0x60, 0xCD, 0xFF, 0x00, 0x4C, 0xC2, 0xFF, 0x00, 0x00, 0x78,
            0xD4, 0x00, 0x00, 0x5F, 0xB8, 0x00, 0x00, 0x4E, 0x98, 0x00, 0x00, 0x3D, 0x73, 0x00,
            0xAA, 0xBB, 0xCC, 0xDD,
        ];
        let pal = SystemAccentPalette::from_registry_bytes(&raw).expect("valid 32-byte palette");
        assert_eq!(pal.light3, [0x99, 0xEB, 0xFF, 255]);
        assert_eq!(pal.light2, [0x60, 0xCD, 0xFF, 255]);
        assert_eq!(pal.light1, [0x4C, 0xC2, 0xFF, 255]);
        assert_eq!(pal.base, [0x00, 0x78, 0xD4, 255]);
        assert_eq!(pal.dark1, [0x00, 0x5F, 0xB8, 255]);
        assert_eq!(pal.dark2, [0x00, 0x4E, 0x98, 255]);
        assert_eq!(pal.dark3, [0x00, 0x3D, 0x73, 255]);

        assert_eq!(pal.dark_primary_color(), pal.light2_color());
        assert_eq!(pal.dark_hover_color(), pal.light1_color());
        assert_eq!(pal.dark_pressed_color(), pal.light3_color());
        assert_eq!(pal.light_primary_color(), pal.dark1_color());
        assert_eq!(pal.light_hover_color(), pal.dark2_color());
        assert_eq!(pal.light_pressed_color(), pal.dark3_color());

        assert!(SystemAccentPalette::from_registry_bytes(&raw[..27]).is_none());
        assert!(SystemAccentPalette::from_registry_bytes(&[0u8; 32]).is_none());
    }

    #[test]
    fn system_accent_color_returns_finite_opaque_color() {
        let color = system_accent_color();
        assert!(color.is_finite());
        assert!((color.a - 1.0).abs() < 1e-4);
        #[cfg(not(windows))]
        {
            assert!(read_system_accent_palette().is_none());
            assert!(read_system_accent_color().is_none());
            let [r, g, b, a] = DEFAULT_SYSTEM_ACCENT_SRGB;
            assert_eq!(color, Color::from_srgb8(r, g, b, a));
        }
    }
}
