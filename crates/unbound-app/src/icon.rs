//! 高层应用图标管线（`AppIcon`），原生支持浅色与深色双态图标。
//!
//! 同一份资产可同时驱动：
//! - 平台原生窗口图标（任务栏 / Alt+Tab / 系统小图标，支持随主题自动热切换）；
//! - 启动画面居中大图标与自绘标题栏小图标（经外部 Bindless 纹理槽绘制）。
//!
//! 框架内置默认图标采用按主题懒解码策略：构造 [`AppIcon::framework_default`] 时不做任何
//! 同步 PNG 解码，仅在首次访问当前生效主题（浅色或深色）时解码对应 2 张 PNG 并缓存，
//! 避免启动关键路径白白解码未生效主题的 PNG 资产。

use std::io::Cursor;
use std::sync::{Arc, OnceLock};

use unbound_platform::{WindowConfig, WindowIcon, WindowIconFrame};

/// 框架内置默认浅色 256×256 PNG 图标资产。
const FRAMEWORK_LIGHT_ICON_256_PNG: &[u8] = include_bytes!("../assets/unbound-ui-256.png");
/// 框架内置默认浅色 32×32 PNG 图标资产。
const FRAMEWORK_LIGHT_ICON_32_PNG: &[u8] = include_bytes!("../assets/unbound-ui-32.png");
/// 框架内置默认深色 256×256 PNG 图标资产。
const FRAMEWORK_DARK_ICON_256_PNG: &[u8] = include_bytes!("../assets/unbound-ui-dark-256.png");
/// 框架内置默认深色 32×32 PNG 图标资产。
const FRAMEWORK_DARK_ICON_32_PNG: &[u8] = include_bytes!("../assets/unbound-ui-dark-32.png");

/// 单个主题槽位的图标帧存储（支持即时已解码帧与内置 PNG 懒解码缓存）。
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

/// 多分辨率应用图标集合（支持浅色/默认态与可选深色态）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppIcon {
    frames: IconVariant,
    dark_frames: Option<IconVariant>,
}

impl AppIcon {
    /// 返回框架内置默认双态图标（浅色与深色均采用按需懒解码，构造期零 PNG 解码开销）。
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

    /// 仅返回框架内置浅色默认图标（256×256 + 32×32，按需懒解码）。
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

    /// 仅返回框架内置深色默认图标（256×256 + 32×32，按需懒解码）。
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

    /// 从单份 PNG 字节流解码构造应用图标。
    ///
    /// # Errors
    /// 当 PNG 字节流损坏、格式不受支持或尺寸无效时返回可读错误说明。
    pub fn from_png_bytes(bytes: &[u8]) -> Result<Self, String> {
        let frame = decode_png_frame(bytes)?;
        Ok(Self {
            frames: IconVariant::Decoded(vec![frame]),
            dark_frames: None,
        })
    }

    /// 从多份不同分辨率的 PNG 字节流解码构造多分辨率应用图标。
    ///
    /// # Errors
    /// 当输入列表为空或任一 PNG 解码失败时返回可读错误说明。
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

    /// 从直通 RGBA8 像素数据构造单分辨率应用图标。
    ///
    /// # Errors
    /// 当宽高为零或像素字节数不等于 `width * height * 4` 时返回错误说明。
    pub fn from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self, String> {
        let frame = WindowIconFrame::new(width, height, rgba)
            .ok_or_else(|| format!("invalid RGBA icon buffer for dimensions {width}x{height}"))?;
        Ok(Self {
            frames: IconVariant::Decoded(vec![frame]),
            dark_frames: None,
        })
    }

    /// 绑定深色主题专用变体图标（未绑定时深色模式自动复用默认帧）。
    #[must_use]
    pub fn with_dark_variant(mut self, dark: Self) -> Self {
        if !dark.frames.is_empty_without_decoding() {
            self.dark_frames = Some(dark.frames);
        }
        self
    }

    /// 从浅色与深色两份图标组合成主题自适应图标。
    #[must_use]
    pub fn from_light_and_dark(light: Self, dark: Self) -> Self {
        light.with_dark_variant(dark)
    }

    /// 是否配置了独立的深色主题图标变体。
    #[must_use]
    pub const fn has_dark_variant(&self) -> bool {
        self.dark_frames.is_some()
    }

    /// 返回指定主题变体是否已完成解码（用于验证启动期按主题按需解码）。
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

    /// 按深浅主题返回对应图标帧切片（深色无专用变体时自动回退默认帧，仅首次访问该主题时解码）。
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

    /// 转换为平台层 [`WindowIcon`]（浅色/默认态）。
    #[must_use]
    pub fn to_window_icon(&self) -> WindowIcon {
        WindowIcon::from_frames(self.frames.frames().to_vec())
    }

    /// 若包含深色变体，返回深色态 [`WindowIcon`]。
    #[must_use]
    pub fn to_dark_window_icon(&self) -> Option<WindowIcon> {
        self.dark_frames
            .as_ref()
            .map(|variant| WindowIcon::from_frames(variant.frames().to_vec()))
    }

    /// 按深浅主题返回对应的平台层 [`WindowIcon`]。
    #[must_use]
    pub fn to_window_icon_for_theme(&self, dark: bool) -> WindowIcon {
        WindowIcon::from_frames(self.frames_for_theme(dark).to_vec())
    }

    /// 将当前双态图标写入 [`WindowConfig`]（不覆盖调用方已显式提供的图标字段）。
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

    /// 按当前生效主题按需写入 [`WindowConfig`]，仅解码当前主题对应的图标帧，
    /// 另一套主题图标推迟至实际主题切换时再解码。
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

    /// 按目标边长（像素）选择最合适的图标帧（默认/浅色态）。
    #[must_use]
    pub fn best_frame(&self, target_size: u32) -> Option<&WindowIconFrame> {
        self.best_frame_for_theme(target_size, false)
    }

    /// 按目标边长（像素）与深浅主题选择最合适的图标帧：
    /// 优先选不小于 `target_size` 的最小帧，若所有帧均小于 `target_size` 则回退至最大可用帧。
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

    /// 返回默认/浅色态包含的全部图标帧切片。
    #[must_use]
    pub fn frames(&self) -> &[WindowIconFrame] {
        self.frames.frames()
    }

    /// 图标是否不包含任何有效帧。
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

/// 将 PNG 字节流解码为直通 RGBA8 图标帧。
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

        // 仅按浅色主题应用至 WindowConfig 时，只解码浅色 2 张 PNG，深色保持未解码。
        let cfg = icon.apply_to_window_config_for_theme(WindowConfig::default(), false);
        assert!(cfg.window_icon.is_some());
        assert!(cfg.dark_window_icon.is_none());
        assert!(icon.is_theme_decoded(false));
        assert!(!icon.is_theme_decoded(true));

        // 切换到深色主题时才按需解码深色变体。
        let dark_frames = icon.frames_for_theme(true);
        assert!(!dark_frames.is_empty());
        assert!(icon.is_theme_decoded(true));
    }
}
