use crate::glyph::RasterBackend;
use crate::settings::PhaseMode;

#[cfg(all(windows, feature = "backend-directwrite"))]
const EMOJI_FAMILY: &str = "Segoe UI Emoji";

#[cfg(all(windows, feature = "backend-directwrite"))]
fn emoji_palette_count() -> Option<u32> {
    use std::sync::OnceLock;

    static COUNT: OnceLock<Option<u32>> = OnceLock::new();
    *COUNT.get_or_init(|| {
        let mut rasterizer = crate::directwrite::DirectWriteRasterizer::new()?;
        rasterizer.color_palette_count(&crate::directwrite::FaceKey {
            family: EMOJI_FAMILY.to_string(),
            weight: 400,
            italic: false,
        })
    })
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum CapabilityStatus {
    Available,
    Unavailable(&'static str),
    NotCompiled,
}

impl CapabilityStatus {
    #[must_use]
    pub fn is_available(self) -> bool {
        matches!(self, Self::Available)
    }

    #[must_use]
    pub fn reason(self) -> Option<&'static str> {
        match self {
            Self::Unavailable(reason) => Some(reason),
            Self::NotCompiled => Some("Feature not included in this build"),
            Self::Available => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextCapabilities {
    pub directwrite: CapabilityStatus,
    pub cosmic: CapabilityStatus,
    pub sdf: CapabilityStatus,
    pub mtsdf: CapabilityStatus,
    pub subpixel_phase_8: CapabilityStatus,
    pub subpixel_phase_4: CapabilityStatus,
    pub subpixel_phase_1: CapabilityStatus,
    pub color_glyphs: CapabilityStatus,
    pub color_palettes: CapabilityStatus,
    pub mono_fallback: CapabilityStatus,
    pub mono_directwrite: CapabilityStatus,
    pub color_directwrite: CapabilityStatus,
    pub hinting: CapabilityStatus,
    pub subpixel_antialiasing: CapabilityStatus,
}

impl TextCapabilities {
    #[must_use]
    pub fn probe() -> Self {
        #[cfg(all(windows, feature = "backend-directwrite"))]
        let directwrite = {
            let is_ok = crate::directwrite::DirectWriteRasterizer::new().is_some();
            if is_ok {
                CapabilityStatus::Available
            } else {
                CapabilityStatus::Unavailable("DirectWrite initialization failed")
            }
        };

        #[cfg(not(all(windows, feature = "backend-directwrite")))]
        let directwrite = CapabilityStatus::NotCompiled;

        #[cfg(all(windows, feature = "backend-directwrite"))]
        let (mono_directwrite, color_directwrite, color_palettes) = if directwrite.is_available() {
            (
                CapabilityStatus::Available,
                CapabilityStatus::Available,
                if emoji_palette_count().unwrap_or(0) > 1 {
                    CapabilityStatus::Available
                } else {
                    CapabilityStatus::Unavailable("Font provides a single color palette")
                },
            )
        } else {
            (
                CapabilityStatus::Unavailable("DirectWrite initialization failed"),
                CapabilityStatus::Unavailable("DirectWrite initialization failed"),
                CapabilityStatus::Unavailable("DirectWrite initialization failed"),
            )
        };

        #[cfg(not(all(windows, feature = "backend-directwrite")))]
        let (mono_directwrite, color_directwrite, color_palettes) = (
            CapabilityStatus::NotCompiled,
            CapabilityStatus::NotCompiled,
            if cfg!(feature = "backend-swash") {
                CapabilityStatus::Unavailable("Swash backend uses default color palette")
            } else {
                CapabilityStatus::NotCompiled
            },
        );

        #[cfg(feature = "backend-swash")]
        let cosmic = CapabilityStatus::Available;
        #[cfg(not(feature = "backend-swash"))]
        let cosmic = CapabilityStatus::NotCompiled;

        let color_glyphs = if color_directwrite.is_available() || cfg!(feature = "backend-swash") {
            CapabilityStatus::Available
        } else {
            match color_directwrite {
                CapabilityStatus::Unavailable(reason) => CapabilityStatus::Unavailable(reason),
                _ => CapabilityStatus::NotCompiled,
            }
        };

        Self {
            directwrite,
            cosmic,
            sdf: CapabilityStatus::Available,
            mtsdf: CapabilityStatus::Unavailable("Pipeline not wired up"),
            subpixel_phase_8: CapabilityStatus::Available,
            subpixel_phase_4: CapabilityStatus::Available,
            subpixel_phase_1: CapabilityStatus::Available,
            color_glyphs,
            color_palettes,
            mono_fallback: CapabilityStatus::Available,
            mono_directwrite,
            color_directwrite,
            hinting: CapabilityStatus::Unavailable("Hinting is not supported by current backends"),
            subpixel_antialiasing: CapabilityStatus::Unavailable(
                "Mutually exclusive with transparent layers and background blending",
            ),
        }
    }

    #[must_use]
    pub fn backend_status(&self, backend: RasterBackend) -> CapabilityStatus {
        match backend {
            RasterBackend::DirectWrite => self.directwrite,
            RasterBackend::Cosmic => self.cosmic,
        }
    }

    #[must_use]
    pub fn phase_mode_status(&self, mode: PhaseMode) -> CapabilityStatus {
        match mode {
            PhaseMode::Eight => self.subpixel_phase_8,
            PhaseMode::Four => self.subpixel_phase_4,
            PhaseMode::One => self.subpixel_phase_1,
        }
    }
}
