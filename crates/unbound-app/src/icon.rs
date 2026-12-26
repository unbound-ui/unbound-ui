use std::io::Cursor;
use std::sync::{Arc, OnceLock};

use unbound_platform::{WindowConfig, WindowIcon, WindowIconFrame};

const FRAMEWORK_LIGHT_ICON_256_PNG: &[u8] = include_bytes!("../assets/unbound-ui-256.png");
const FRAMEWORK_LIGHT_ICON_32_PNG: &[u8] = include_bytes!("../assets/unbound-ui-32.png");
const FRAMEWORK_DARK_ICON_256_PNG: &[u8] = include_bytes!("../assets/unbound-ui-dark-256.png");
const FRAMEWORK_DARK_ICON_32_PNG: &[u8] = include_bytes!("../assets/unbound-ui-dark-32.png");

#[derive(Clone, Debug)]
enum IconVariant {
    Decoded(Vec<WindowIconFrame>),
    LazyEmbedded {
        png_256: &'static [u8],
        png_32: &'static [u8],
        fallback_rgba: [u8; 4],
        decoded: Arc<OnceLock<Vec<WindowIconFrame>>>,
    },
}

impl IconVariant {
    fn lazy_embedded(
        png_256: &'static [u8],
        png_32: &'static [u8],
        fallback_rgba: [u8; 4],
    ) -> Self {
        Self::LazyEmbedded {
            png_256,
            png_32,
            fallback_rgba,
            decoded: Arc::new(OnceLock::new()),
        }
    }

    fn frames(&self) -> &[WindowIconFrame] {
        match self {
            Self::Decoded(frames) => frames.as_slice(),
            Self::LazyEmbedded {
                png_256,
                png_32,
                fallback_rgba,
                decoded,
            } => decoded
                .get_or_init(|| decode_embedded_pair_frames(png_256, png_32, *fallback_rgba))
                .as_slice(),
        }
    }

    fn is_decoded(&self) -> bool {
        match self {
            Self::Decoded(_) => true,
            Self::LazyEmbedded { decoded, .. } => decoded.get().is_some(),
        }
    }

    fn is_empty_without_decoding(&self) -> bool {
        match self {
            Self::Decoded(frames) => frames.is_empty(),
            Self::LazyEmbedded { .. } => false,
        }
    }
}

impl PartialEq for IconVariant {
    fn eq(&self, other: &Self) -> bool {
        self.frames() == other.frames()
    }
}

impl Eq for IconVariant {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppIcon {
    frames: IconVariant,
    dark_frames: Option<IconVariant>,
}

impl AppIcon {
    #[must_use]
    pub fn framework_default() -> Self {
        Self {
            frames: IconVariant::lazy_embedded(
                FRAMEWORK_LIGHT_ICON_256_PNG,
                FRAMEWORK_LIGHT_ICON_32_PNG,
                [0x3B, 0x82, 0xF6, 0xFF],
            ),
            dark_frames: Some(IconVariant::lazy_embedded(
                FRAMEWORK_DARK_ICON_256_PNG,
                FRAMEWORK_DARK_ICON_32_PNG,
                [0x1E, 0x29, 0x3B, 0xFF],
            )),
        }
    }

    #[must_use]
    pub fn framework_default_light() -> Self {
        Self {
            frames: IconVariant::lazy_embedded(
                FRAMEWORK_LIGHT_ICON_256_PNG,
                FRAMEWORK_LIGHT_ICON_32_PNG,
                [0x3B, 0x82, 0xF6, 0xFF],
            ),
            dark_frames: None,
        }
    }

    #[must_use]
    pub fn framework_default_dark() -> Self {
        Self {
            frames: IconVariant::lazy_embedded(
                FRAMEWORK_DARK_ICON_256_PNG,
                FRAMEWORK_DARK_ICON_32_PNG,
                [0x1E, 0x29, 0x3B, 0xFF],
            ),
            dark_frames: None,
        }
    }

    pub fn from_png_bytes(bytes: &[u8]) -> Result<Self, String> {
        let frame = decode_png_frame(bytes)?;
        Ok(Self {
            frames: IconVariant::Decoded(vec![frame]),
            dark_frames: None,
        })
    }

    pub fn from_png_frames(slices: &[&[u8]]) -> Result<Self, String> {
        if slices.is_empty() {
            return Err(String::from("icon PNG frame list cannot be empty"));
        }
        let mut frames = Vec::with_capacity(slices.len());
        for bytes in slices {
            frames.push(decode_png_frame(bytes)?);
        }
        Ok(Self {
            frames: IconVariant::Decoded(frames),
            dark_frames: None,
        })
    }

    pub fn from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self, String> {
        let frame = WindowIconFrame::new(width, height, rgba)
            .ok_or_else(|| format!("invalid RGBA icon buffer for dimensions {width}x{height}"))?;
        Ok(Self {
            frames: IconVariant::Decoded(vec![frame]),
            dark_frames: None,
        })
    }

    #[must_use]
    pub fn with_dark_variant(mut self, dark: Self) -> Self {
        if !dark.frames.is_empty_without_decoding() {
            self.dark_frames = Some(dark.frames);
        }
        self
    }

    #[must_use]
    pub fn from_light_and_dark(light: Self, dark: Self) -> Self {
        light.with_dark_variant(dark)
    }

    #[must_use]
    pub const fn has_dark_variant(&self) -> bool {
        self.dark_frames.is_some()
    }

    #[must_use]
    pub fn is_theme_decoded(&self, dark: bool) -> bool {
        if dark {
            self.dark_frames
                .as_ref()
                .map_or_else(|| self.frames.is_decoded(), IconVariant::is_decoded)
        } else {
            self.frames.is_decoded()
        }
    }

    #[must_use]
    pub fn frames_for_theme(&self, dark: bool) -> &[WindowIconFrame] {
        if dark {
            self.dark_frames
                .as_ref()
                .map_or_else(|| self.frames.frames(), IconVariant::frames)
        } else {
            self.frames.frames()
        }
    }

    #[must_use]
    pub fn to_window_icon(&self) -> WindowIcon {
        WindowIcon::from_frames(self.frames.frames().to_vec())
    }

    #[must_use]
    pub fn to_dark_window_icon(&self) -> Option<WindowIcon> {
        self.dark_frames
            .as_ref()
            .map(|variant| WindowIcon::from_frames(variant.frames().to_vec()))
    }

    #[must_use]
    pub fn to_window_icon_for_theme(&self, dark: bool) -> WindowIcon {
        WindowIcon::from_frames(self.frames_for_theme(dark).to_vec())
    }

    #[must_use]
    pub fn apply_to_window_config(&self, mut config: WindowConfig) -> WindowConfig {
        if config.window_icon.is_none() {
            config.window_icon = Some(self.to_window_icon());
        }
        if config.dark_window_icon.is_none() {
            config.dark_window_icon = self.to_dark_window_icon();
        }
        config
    }

    #[must_use]
    pub fn apply_to_window_config_for_theme(
        &self,
        mut config: WindowConfig,
        dark: bool,
    ) -> WindowConfig {
        if dark {
            if config.dark_window_icon.is_none() {
                config.dark_window_icon = Some(self.to_window_icon_for_theme(true));
            }
        } else if config.window_icon.is_none() {
            config.window_icon = Some(self.to_window_icon_for_theme(false));
        }
        config
    }

    #[must_use]
    pub fn best_frame(&self, target_size: u32) -> Option<&WindowIconFrame> {
        self.best_frame_for_theme(target_size, false)
    }

    #[must_use]
    pub fn best_frame_for_theme(&self, target_size: u32, dark: bool) -> Option<&WindowIconFrame> {
        let mut best_ge: Option<&WindowIconFrame> = None;
        let mut largest: Option<&WindowIconFrame> = None;
        for frame in self.frames_for_theme(dark).iter().filter(|f| f.is_valid()) {
            let side = frame.width.min(frame.height);
            if side >= target_size && best_ge.is_none_or(|cur| side < cur.width.min(cur.height)) {
                best_ge = Some(frame);
            }
            if largest.is_none_or(|cur| side > cur.width.min(cur.height)) {
                largest = Some(frame);
            }
        }
        best_ge.or(largest)
    }

    #[must_use]
    pub fn frames(&self) -> &[WindowIconFrame] {
        self.frames.frames()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty_without_decoding()
    }
}

fn decode_embedded_pair_frames(
    png_256: &[u8],
    png_32: &[u8],
    fallback_rgba: [u8; 4],
) -> Vec<WindowIconFrame> {
    let mut frames = Vec::with_capacity(2);
    if let Ok(frame) = decode_png_frame(png_256) {
        frames.push(frame);
    }
    if let Ok(frame) = decode_png_frame(png_32) {
        frames.push(frame);
    }
    if frames.is_empty() {
        let fallback = fallback_rgba.repeat(32 * 32);
        if let Some(frame) = WindowIconFrame::new(32, 32, fallback) {
            frames.push(frame);
        }
    }
    frames
}

fn decode_png_frame(bytes: &[u8]) -> Result<WindowIconFrame, String> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|err| format!("failed to read PNG header: {err}"))?;
    let buf_size = reader
        .output_buffer_size()
        .ok_or_else(|| String::from("PNG output buffer size overflow"))?;
    let mut buf = vec![0u8; buf_size];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|err| format!("failed to decode PNG frame: {err}"))?;
    let src = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => src.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((info.width as usize) * (info.height as usize) * 4);
            for px in src.chunks_exact(3) {
                out.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity((info.width as usize) * (info.height as usize) * 4);
            for px in src.chunks_exact(2) {
                out.extend_from_slice(&[px[0], px[0], px[0], px[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity((info.width as usize) * (info.height as usize) * 4);
            for &g in src {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        other => {
            return Err(format!("unsupported PNG color type: {other:?}"));
        }
    };
    WindowIconFrame::new(info.width, info.height, rgba).ok_or_else(|| {
        format!(
            "decoded PNG dimensions {}x{} are invalid",
            info.width, info.height
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn framework_default_provides_distinct_light_and_dark_multi_resolution_icons() {
        let icon = AppIcon::framework_default();
        assert!(!icon.is_empty());
        assert!(icon.has_dark_variant());
        assert_eq!(icon.frames_for_theme(false).len(), 2);
        assert_eq!(icon.frames_for_theme(true).len(), 2);

        let light_256 = icon.best_frame_for_theme(256, false).expect("light 256");
        let dark_256 = icon.best_frame_for_theme(256, true).expect("dark 256");
        assert_eq!((light_256.width, light_256.height), (256, 256));
        assert_eq!((dark_256.width, dark_256.height), (256, 256));
        assert_ne!(light_256.rgba, dark_256.rgba);

        let cfg = icon.apply_to_window_config(WindowConfig::default());
        assert!(cfg.window_icon.is_some());
        assert!(cfg.dark_window_icon.is_some());
        assert_ne!(
            cfg.resolved_window_icon(false),
            cfg.resolved_window_icon(true)
        );
    }

    #[test]
    fn single_variant_icon_falls_back_cleanly_in_dark_mode() {
        let single = AppIcon::from_rgba(16, 16, vec![200; 16 * 16 * 4]).expect("16x16");
        assert!(!single.has_dark_variant());
        assert_eq!(
            single.best_frame_for_theme(16, false),
            single.best_frame_for_theme(16, true)
        );
    }

    #[test]
    fn framework_default_decodes_each_theme_lazily_on_demand() {
        let icon = AppIcon::framework_default();
        assert!(icon.has_dark_variant());
        assert!(!icon.is_theme_decoded(false));
        assert!(!icon.is_theme_decoded(true));

        let cfg = icon.apply_to_window_config_for_theme(WindowConfig::default(), false);
        assert!(cfg.window_icon.is_some());
        assert!(cfg.dark_window_icon.is_none());
        assert!(icon.is_theme_decoded(false));
        assert!(!icon.is_theme_decoded(true));

        let dark_frames = icon.frames_for_theme(true);
        assert!(!dark_frames.is_empty());
        assert!(icon.is_theme_decoded(true));
    }
}
