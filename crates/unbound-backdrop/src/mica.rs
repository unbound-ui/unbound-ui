use crate::rgba_image::RgbaImage;

use crate::selection::MaterialKind;
use crate::wallpaper::{WallpaperQuery, load_wallpaper_for_query};

pub const DEFAULT_MAX_WIDTH: u32 = 640;

pub const DEFAULT_SIGMA: f32 = 16.0;

#[inline]
#[must_use]
pub(crate) fn sanitize_sigma(sigma: f32) -> f32 {
    if sigma.is_finite() && sigma > 0.0 {
        sigma
    } else {
        0.0
    }
}

#[inline]
#[must_use]
pub(crate) const fn effective_max_width(max_width: u32) -> u32 {
    if max_width == 0 {
        DEFAULT_MAX_WIDTH
    } else {
        max_width
    }
}

#[derive(Clone, Copy, Debug)]
pub struct MicaRequest {
    pub screen_width: u32,
    pub screen_height: u32,
    pub dpi_scale: f32,
    pub dark: bool,
    pub max_width: u32,
    pub sigma: f32,
    pub wallpaper: Option<crate::wallpaper::WallpaperStamp>,
    pub material: MaterialKind,
    pub query: WallpaperQuery,
}

impl MicaRequest {
    #[must_use]
    pub fn new(screen_width: u32, screen_height: u32, dark: bool) -> Self {
        Self {
            screen_width: screen_width.max(1),
            screen_height: screen_height.max(1),
            dpi_scale: 1.0,
            dark,
            max_width: DEFAULT_MAX_WIDTH,
            sigma: DEFAULT_SIGMA,
            wallpaper: None,
            material: MaterialKind::Mica,
            query: WallpaperQuery::default(),
        }
    }

    #[must_use]
    pub fn from_texture(
        texture: &crate::plan::WallpaperTexture,
        wallpaper: Option<crate::wallpaper::WallpaperStamp>,
    ) -> Self {
        Self {
            screen_width: texture.screen_width.max(1),
            screen_height: texture.screen_height.max(1),
            dpi_scale: if texture.dpi_scale.is_finite() && texture.dpi_scale > 0.0 {
                texture.dpi_scale
            } else {
                1.0
            },
            dark: texture.dark,
            max_width: texture.effective_max_width(),
            sigma: texture.effective_sigma(),
            wallpaper,
            material: texture.material,
            query: WallpaperQuery::default(),
        }
    }

    #[must_use]
    pub fn matches(&self, other: &Self) -> bool {
        if self.material != other.material {
            return false;
        }
        if self.dark != other.dark
            || effective_max_width(self.max_width) != effective_max_width(other.max_width)
        {
            return false;
        }
        if (sanitize_sigma(self.sigma) - sanitize_sigma(other.sigma)).abs() > f32::EPSILON {
            return false;
        }
        if self.screen_width.max(1) != other.screen_width.max(1)
            || self.screen_height.max(1) != other.screen_height.max(1)
        {
            return false;
        }
        let dpi = |value: f32| {
            if value.is_finite() && value > 0.0 {
                value
            } else {
                1.0
            }
        };
        if (dpi(self.dpi_scale) - dpi(other.dpi_scale)).abs() > 1.0e-4 {
            return false;
        }
        self.wallpaper == other.wallpaper && self.query == other.query
    }

    #[must_use]
    pub const fn with_query(mut self, query: WallpaperQuery) -> Self {
        self.query = query;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MicaImage {
    pub width: u32,
    pub height: u32,
    pub png: Vec<u8>,
}

#[must_use]
pub fn generate_from_rgba8(
    wallpaper_width: u32,
    wallpaper_height: u32,
    wallpaper_rgba: Vec<u8>,
    request: &MicaRequest,
) -> Option<Vec<u8>> {
    let wallpaper = RgbaImage::from_raw(
        wallpaper_width.max(1),
        wallpaper_height.max(1),
        wallpaper_rgba,
    )?;
    let screen = (request.screen_width.max(1), request.screen_height.max(1));
    let mut image = render_blurred_only(
        &wallpaper,
        screen,
        (0, 0, screen.0, screen.1),
        effective_max_width(request.max_width),
        sanitize_sigma(request.sigma),
    )?;
    tint_in_place(
        &mut image,
        &ToneRecipe::for_material(request.material, request.dark),
    );
    Some(image.into_raw())
}

#[must_use]
pub fn generate(request: &MicaRequest) -> Option<MicaImage> {
    let screen = (request.screen_width.max(1), request.screen_height.max(1));
    let max_width = effective_max_width(request.max_width);
    let (wallpaper, ..) = load_wallpaper_for_query(request.query, max_width).ok()?;
    let mut image = render_blurred_only(
        &wallpaper,
        screen,
        (0, 0, screen.0, screen.1),
        max_width,
        sanitize_sigma(request.sigma),
    )?;
    tint_in_place(
        &mut image,
        &ToneRecipe::for_material(request.material, request.dark),
    );
    encode(image)
}

fn encode(image: RgbaImage) -> Option<MicaImage> {
    let (width, height) = image.dimensions();
    let png = image.encode_png()?;
    Some(MicaImage { width, height, png })
}

pub(crate) struct RenderedTexture {
    pub blurred: RgbaImage,
    pub reference: RgbaImage,
    pub geometry: TextureGeometry,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct TextureGeometry {
    pub scale: f64,
    pub crop_size: (u32, u32),
    pub target_size: (u32, u32),
}

impl TextureGeometry {
    pub fn screen_span(&self) -> (f64, f64) {
        (
            f64::from(self.crop_size.0) * self.scale,
            f64::from(self.crop_size.1) * self.scale,
        )
    }

    pub fn screen_per_texture(&self) -> (f64, f64) {
        if self.target_size.0 == 0 || self.target_size.1 == 0 {
            return (0.0, 0.0);
        }
        let (span_x, span_y) = self.screen_span();
        (
            span_x / f64::from(self.target_size.0),
            span_y / f64::from(self.target_size.1),
        )
    }

    pub fn texture_sigma(&self, sigma_screen: f32) -> f32 {
        let sigma_screen = sanitize_sigma(sigma_screen);
        if sigma_screen == 0.0 {
            return 0.0;
        }
        let (per_x, per_y) = self.screen_per_texture();
        let per_texture = 0.5 * (per_x + per_y);
        if !per_texture.is_finite() || per_texture <= 0.0 {
            return 0.0;
        }
        sanitize_sigma(sigma_screen / per_texture as f32)
    }
}

fn prepare_small_texture(
    wallpaper: &RgbaImage,
    screen: (u32, u32),
    viewport: (i32, i32, u32, u32),
    max_width: u32,
) -> Option<(RgbaImage, TextureGeometry)> {
    let crop = cover_crop(
        wallpaper.dimensions(),
        (f64::from(screen.0), f64::from(screen.1)),
        viewport,
    )?;
    let max_width = effective_max_width(max_width);
    let crop_width = crop.rect.2 - crop.rect.0;
    let crop_height = crop.rect.3 - crop.rect.1;
    let ratio = (f64::from(max_width) / f64::from(crop_width)).min(1.0);
    let target_width = ((f64::from(crop_width) * ratio).round() as u32).max(1);
    let target_height = ((f64::from(crop_height) * ratio).round() as u32).max(1);

    let full_wallpaper = crop.rect == (0, 0, wallpaper.width(), wallpaper.height());
    let small = if full_wallpaper {
        wallpaper.resize_triangle(target_width, target_height)
    } else {
        let crop_image = wallpaper.crop_imm(crop.rect.0, crop.rect.1, crop_width, crop_height);
        crop_image.resize_triangle(target_width, target_height)
    };

    let geometry = TextureGeometry {
        scale: crop.scale,
        crop_size: (crop_width, crop_height),
        target_size: (target_width, target_height),
    };
    Some((small, geometry))
}

fn render_blurred_only(
    wallpaper: &RgbaImage,
    screen: (u32, u32),
    viewport: (i32, i32, u32, u32),
    max_width: u32,
    sigma: f32,
) -> Option<RgbaImage> {
    let (mut small, geometry) = prepare_small_texture(wallpaper, screen, viewport, max_width)?;
    let sigma = sanitize_sigma(sigma);
    if sigma > f32::EPSILON {
        blur_in_place(&mut small, geometry.texture_sigma(sigma));
    }
    Some(small)
}

pub(crate) fn render_texture(
    wallpaper: &RgbaImage,
    screen: (u32, u32),
    viewport: (i32, i32, u32, u32),
    max_width: u32,
    sigma: f32,
) -> Option<RenderedTexture> {
    let (small, geometry) = prepare_small_texture(wallpaper, screen, viewport, max_width)?;
    let sigma = sanitize_sigma(sigma);
    let mut blurred = small.clone();
    if sigma > f32::EPSILON {
        blur_in_place(&mut blurred, geometry.texture_sigma(sigma));
    }
    Some(RenderedTexture {
        blurred,
        reference: small,
        geometry,
    })
}

#[derive(Clone, Copy, Debug)]
struct CoverCrop {
    rect: (u32, u32, u32, u32),
    scale: f64,
}

fn cover_crop(
    wallpaper: (u32, u32),
    screen: (f64, f64),
    viewport: (i32, i32, u32, u32),
) -> Option<CoverCrop> {
    if wallpaper.0 == 0 || wallpaper.1 == 0 || screen.0 <= 0.0 || screen.1 <= 0.0 {
        return None;
    }
    let scale = (screen.0 / f64::from(wallpaper.0)).max(screen.1 / f64::from(wallpaper.1));
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let offset_x = (screen.0 - f64::from(wallpaper.0) * scale) / 2.0;
    let offset_y = (screen.1 - f64::from(wallpaper.1) * scale) / 2.0;

    let (x, y, width, height) = viewport;
    let clamp_width = i64::from(wallpaper.0);
    let clamp_height = i64::from(wallpaper.1);
    let left = (((f64::from(x) - offset_x) / scale).floor() as i64).clamp(0, clamp_width) as u32;
    let top = (((f64::from(y) - offset_y) / scale).floor() as i64).clamp(0, clamp_height) as u32;
    let right = (((f64::from(x) + f64::from(width) - offset_x) / scale).ceil() as i64)
        .clamp(0, clamp_width) as u32;
    let bottom = (((f64::from(y) + f64::from(height) - offset_y) / scale).ceil() as i64)
        .clamp(0, clamp_height) as u32;

    (right > left && bottom > top).then_some(CoverCrop {
        rect: (left, top, right, bottom),
        scale,
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ToneRecipe {
    base: f32,
    minimum: f32,
    maximum: f32,
    luminance_keep: f32,
    chroma_keep: f32,
    chroma_limit: f32,
    depth_base: f32,
    depth_keep: f32,
}

impl ToneRecipe {
    pub(crate) const fn for_material(material: MaterialKind, dark: bool) -> Self {
        if matches!(material, MaterialKind::MicaAlt) {
            if dark {
                Self {
                    base: 32.0,
                    minimum: 22.0,
                    maximum: 40.0,
                    luminance_keep: 0.10,
                    chroma_keep: 0.12,
                    chroma_limit: 3.5,
                    depth_base: 24.0,
                    depth_keep: 0.75,
                }
            } else {
                Self {
                    base: 231.0,
                    minimum: 206.0,
                    maximum: 238.0,
                    luminance_keep: 0.10,
                    chroma_keep: 0.16,
                    chroma_limit: 5.0,
                    depth_base: 216.0,
                    depth_keep: 0.70,
                }
            }
        } else if dark {
            Self {
                base: 32.0,
                minimum: 28.0,
                maximum: 48.0,
                luminance_keep: 0.18,
                chroma_keep: 0.16,
                chroma_limit: 5.0,
                depth_base: 48.0,
                depth_keep: 1.0,
            }
        } else {
            Self {
                base: 243.0,
                minimum: 228.0,
                maximum: 255.0,
                luminance_keep: 0.18,
                chroma_keep: 0.16,
                chroma_limit: 5.0,
                depth_base: 255.0,
                depth_keep: 1.0,
            }
        }
    }
}

pub(crate) fn tint_in_place(image: &mut RgbaImage, recipe: &ToneRecipe) {
    for pixel in image.as_bytes_mut().chunks_exact_mut(4) {
        let (r, g, b) = (
            f32::from(pixel[0]),
            f32::from(pixel[1]),
            f32::from(pixel[2]),
        );
        let luminance = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        let compressed = (recipe.base + (luminance - recipe.base) * recipe.luminance_keep)
            .clamp(recipe.minimum, recipe.maximum);
        let depth = recipe.depth_base + (compressed - recipe.depth_base) * recipe.depth_keep;
        let mix = |channel: f32| {
            let bias = ((channel - luminance) * recipe.chroma_keep)
                .clamp(-recipe.chroma_limit, recipe.chroma_limit);
            (depth + bias).clamp(0.0, 255.0).round() as u8
        };
        pixel[0] = mix(r);
        pixel[1] = mix(g);
        pixel[2] = mix(b);
        pixel[3] = 255;
    }
}

#[cfg(test)]
pub(crate) fn tint(image: &RgbaImage, recipe: &ToneRecipe) -> RgbaImage {
    let mut out = image.clone();
    tint_in_place(&mut out, recipe);
    out
}

fn blur_in_place(image: &mut RgbaImage, sigma: f32) {
    let (width, height) = image.dimensions();
    let (width, height) = (width as usize, height as usize);
    if width == 0 || height == 0 {
        return;
    }
    let sigma = sanitize_sigma(sigma);
    if sigma == 0.0 {
        return;
    }
    let max_dim = width.max(height);
    let scaled = (f64::from(sigma) * 0.866).min(max_dim as f64);
    let radius = ((scaled as usize).saturating_add(1)).clamp(1, max_dim);

    let mut prefix = vec![[0u64; 4]; max_dim + 1];
    let data = image.as_bytes_mut();
    for _ in 0..3 {
        box_blur_pass_in_place(data, width, height, radius, &mut prefix);
    }
}

#[cfg(test)]
fn blur(image: &RgbaImage, sigma: f32) -> RgbaImage {
    let mut result = image.clone();
    blur_in_place(&mut result, sigma);
    result
}

fn box_blur_pass_in_place(
    data: &mut [u8],
    width: usize,
    height: usize,
    radius: usize,
    prefix: &mut [[u64; 4]],
) {
    let radius = radius.max(1);
    let stride = width * 4;

    for y in 0..height {
        let row = &mut data[y * stride..(y + 1) * stride];
        prefix[0] = [0; 4];
        for (x, px) in row.chunks_exact(4).enumerate() {
            let prev = prefix[x];
            prefix[x + 1] = [
                prev[0] + u64::from(px[0]),
                prev[1] + u64::from(px[1]),
                prev[2] + u64::from(px[2]),
                prev[3] + u64::from(px[3]),
            ];
        }
        for (x, px) in row.chunks_exact_mut(4).enumerate() {
            let left = x.saturating_sub(radius);
            let right = x.saturating_add(radius).min(width - 1);
            let count = (right - left + 1) as u64;
            let p_right = prefix[right + 1];
            let p_left = prefix[left];
            px[0] = ((p_right[0] - p_left[0]) / count) as u8;
            px[1] = ((p_right[1] - p_left[1]) / count) as u8;
            px[2] = ((p_right[2] - p_left[2]) / count) as u8;
            px[3] = ((p_right[3] - p_left[3]) / count) as u8;
        }
    }

    for x in 0..width {
        let col_offset = x * 4;
        prefix[0] = [0; 4];
        let mut idx = col_offset;
        for y in 0..height {
            let prev = prefix[y];
            prefix[y + 1] = [
                prev[0] + u64::from(data[idx]),
                prev[1] + u64::from(data[idx + 1]),
                prev[2] + u64::from(data[idx + 2]),
                prev[3] + u64::from(data[idx + 3]),
            ];
            idx += stride;
        }
        let mut out_idx = col_offset;
        for y in 0..height {
            let top = y.saturating_sub(radius);
            let bottom = y.saturating_add(radius).min(height - 1);
            let count = (bottom - top + 1) as u64;
            let p_bottom = prefix[bottom + 1];
            let p_top = prefix[top];
            data[out_idx] = ((p_bottom[0] - p_top[0]) / count) as u8;
            data[out_idx + 1] = ((p_bottom[1] - p_top[1]) / count) as u8;
            data[out_idx + 2] = ((p_bottom[2] - p_top[2]) / count) as u8;
            data[out_idx + 3] = ((p_bottom[3] - p_top[3]) / count) as u8;
            out_idx += stride;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_centered_viewport_maps_to_the_whole_wallpaper() {
        let crop = cover_crop((3840, 2160), (1920.0, 1080.0), (0, 0, 1920, 1080)).unwrap();
        assert_eq!(crop.rect, (0, 0, 3840, 2160));
        assert_eq!(crop.scale, 0.5);
    }

    #[test]
    fn a_taller_screen_crops_the_wallpaper_sides() {
        let crop = cover_crop((3840, 2160), (1920.0, 1200.0), (0, 0, 1920, 1200)).unwrap();
        assert_eq!((crop.rect.0, crop.rect.1), (192, 0));
        assert_eq!((crop.rect.2, crop.rect.3), (3648, 2160));
    }

    #[test]
    fn an_offscreen_viewport_is_rejected_instead_of_panicking() {
        assert!(cover_crop((100, 100), (100.0, 100.0), (-50, -50, 20, 20)).is_none());
    }

    #[test]
    fn a_degenerate_wallpaper_is_rejected() {
        assert!(cover_crop((0, 0), (1920.0, 1080.0), (0, 0, 10, 10)).is_none());
        assert!(cover_crop((100, 100), (0.0, 0.0), (0, 0, 10, 10)).is_none());
    }

    fn tint_with(image: &RgbaImage, material: MaterialKind, dark: bool) -> RgbaImage {
        tint(image, &ToneRecipe::for_material(material, dark))
    }

    fn mean_luminance(image: &RgbaImage) -> f64 {
        let sum: f64 = image
            .pixels()
            .map(|pixel| {
                0.2126 * f64::from(pixel[0])
                    + 0.7152 * f64::from(pixel[1])
                    + 0.0722 * f64::from(pixel[2])
            })
            .sum();
        sum / f64::from(image.width() * image.height())
    }

    #[test]
    fn dark_mica_compresses_luminance_into_the_win11_band() {
        let image = RgbaImage::from_pixel(2, 2, [0, 0, 0, 255]);
        let tinted = tint_with(&image, MaterialKind::Mica, true);
        assert_eq!(tinted.get_pixel(0, 0)[0], 28);

        let image = RgbaImage::from_pixel(2, 2, [255, 255, 255, 255]);
        let tinted = tint_with(&image, MaterialKind::Mica, true);
        assert_eq!(tinted.get_pixel(0, 0)[0], 48);
    }

    #[test]
    fn light_mica_compresses_luminance_into_the_win11_band() {
        let image = RgbaImage::from_pixel(2, 2, [0, 0, 0, 255]);
        let tinted = tint_with(&image, MaterialKind::Mica, false);
        assert_eq!(tinted.get_pixel(0, 0)[0], 228);

        let image = RgbaImage::from_pixel(2, 2, [255, 255, 255, 255]);
        let tinted = tint_with(&image, MaterialKind::Mica, false);
        assert_eq!(tinted.get_pixel(0, 0)[0], 245);
    }

    #[test]
    fn tinting_keeps_a_trace_of_the_wallpaper_hue() {
        let image = RgbaImage::from_pixel(2, 2, [255, 0, 0, 255]);
        let pixel = tint_with(&image, MaterialKind::Mica, true).get_pixel(0, 0);
        assert!(pixel[0] > pixel[1], "red bias must survive tinting");
        assert!(pixel[0] - pixel[1] <= 10, "bias must stay subtle");
    }

    #[test]
    fn the_mica_variant_lays_a_deeper_tone_over_standard_mica() {
        let image = RgbaImage::from_pixel(2, 2, [128, 128, 128, 255]);
        let standard = tint_with(&image, MaterialKind::Mica, true);
        let variant = tint_with(&image, MaterialKind::MicaAlt, true);
        let standard_mean = mean_luminance(&standard);
        let variant_mean = mean_luminance(&variant);
        assert!(
            variant_mean + 6.0 < standard_mean,
            "the mica variant must be clearly darker: {variant_mean} vs {standard_mean}"
        );
        assert!(
            variant.get_pixel(0, 0)[0] < standard.get_pixel(0, 0)[0],
            "every channel must sit lower in the variant"
        );
    }

    #[test]
    fn the_mica_variant_stays_darker_than_standard_mica_in_light_theme() {
        let image = RgbaImage::from_pixel(2, 2, [128, 128, 128, 255]);
        let standard = tint_with(&image, MaterialKind::Mica, false);
        let variant = tint_with(&image, MaterialKind::MicaAlt, false);
        assert!(
            mean_luminance(&variant) + 6.0 < mean_luminance(&standard),
            "the light variant must be clearly darker than the light standard mica"
        );
    }

    #[test]
    fn the_two_materials_share_one_frosting_anchor() {
        use crate::test_support::wallpaper_at;

        let screen = (1920, 1080);
        let rendered = render_texture(
            &wallpaper_at(1920, 1080),
            screen,
            (0, 0, screen.0, screen.1),
            DEFAULT_MAX_WIDTH,
            DEFAULT_SIGMA,
        )
        .expect("the wallpaper must render");

        let sigma = rendered.geometry.texture_sigma(DEFAULT_SIGMA);
        assert!(
            sigma > 0.0,
            "the calibrated blur must stay anchored on the screen"
        );
        let repeated = render_texture(
            &wallpaper_at(1920, 1080),
            screen,
            (0, 0, screen.0, screen.1),
            DEFAULT_MAX_WIDTH,
            DEFAULT_SIGMA,
        )
        .expect("the wallpaper must render");
        assert_eq!(rendered.geometry.target_size, repeated.geometry.target_size);
        assert_eq!(
            repeated.geometry.texture_sigma(DEFAULT_SIGMA),
            sigma,
            "the frosting anchor must be identical for every recipe"
        );
        assert_eq!(
            rendered.blurred, repeated.blurred,
            "the pre-tint texture must be the shared input of both recipes"
        );

        let dark_standard = tint(
            &rendered.blurred,
            &ToneRecipe::for_material(MaterialKind::Mica, true),
        );
        let dark_variant = tint(
            &rendered.blurred,
            &ToneRecipe::for_material(MaterialKind::MicaAlt, true),
        );
        assert_ne!(
            dark_standard, dark_variant,
            "the two materials must produce visibly different tints"
        );
        assert!(
            mean_luminance(&dark_variant) + 4.0 < mean_luminance(&dark_standard),
            "the variant must keep its deeper tone on the shared anchor"
        );
    }

    #[test]
    fn a_uniform_image_stays_uniform_after_blurring() {
        let image = RgbaImage::from_pixel(8, 8, [12, 34, 56, 255]);
        let blurred = blur(&image, 4.0);
        for pixel in blurred.pixels() {
            assert_eq!(pixel, &[12, 34, 56, 255]);
        }
    }

    #[test]
    fn the_same_picture_blurs_the_same_at_any_wallpaper_resolution() {
        use crate::test_support::{portrait_wallpaper, wallpaper_at};

        let screen = (1920, 1080);
        let viewport = (0, 0, screen.0, screen.1);
        let baseline = render_texture(
            &wallpaper_at(1920, 1080),
            screen,
            viewport,
            DEFAULT_MAX_WIDTH,
            DEFAULT_SIGMA,
        )
        .expect("the wallpaper must render");

        for wallpaper in [wallpaper_at(3840, 2160), portrait_wallpaper(1280)] {
            let rendered = render_texture(
                &wallpaper,
                screen,
                viewport,
                DEFAULT_MAX_WIDTH,
                DEFAULT_SIGMA,
            )
            .expect("the wallpaper must render");
            assert_eq!(rendered.geometry.target_size, baseline.geometry.target_size);
            let difference = mean_absolute_difference(&baseline.blurred, &rendered.blurred);
            assert!(
                difference < 3.0,
                "the backdrop drifted by {difference} levels at {:?}",
                wallpaper.dimensions()
            );
        }
    }

    fn mean_absolute_difference(left: &RgbaImage, right: &RgbaImage) -> f64 {
        let mut sum = 0.0;
        let mut count = 0.0;
        for (left_pixel, right_pixel) in left.pixels().zip(right.pixels()) {
            for channel in 0..3 {
                sum += f64::from(left_pixel[channel].abs_diff(right_pixel[channel]));
            }
            count += 3.0;
        }
        sum / count
    }

    #[test]
    fn only_screen_theme_or_wallpaper_changes_invalidate_the_texture() {
        use crate::wallpaper::WallpaperStamp;

        let mut base = MicaRequest::new(2560, 1440, true);
        base.dpi_scale = 1.5;
        base.wallpaper = Some(WallpaperStamp {
            path_hash: 7,
            modified_secs: 100,
            modified_nanos: 200,
            len: 300,
        });

        assert!(base.matches(&base));
        assert!(base.matches(&MicaRequest {
            dpi_scale: 1.50001,
            ..base
        }));

        let mut resized = base;
        resized.screen_width = 1920;
        assert!(!base.matches(&resized));

        let mut scaled = base;
        scaled.dpi_scale = 1.25;
        assert!(!base.matches(&scaled));

        let mut light = base;
        light.dark = false;
        assert!(!base.matches(&light));

        assert_eq!(base.material, MaterialKind::Mica);
        let mut variant = base;
        variant.material = MaterialKind::MicaAlt;
        assert!(
            !base.matches(&variant),
            "a material switch must invalidate the request"
        );
        assert!(
            !variant.matches(&base),
            "the material comparison must be symmetric"
        );

        let mut repainted = base;
        repainted.wallpaper = Some(WallpaperStamp {
            path_hash: 7,
            modified_secs: 101,
            modified_nanos: 200,
            len: 300,
        });
        assert!(!base.matches(&repainted));
    }

    #[test]
    fn dark_mica_alt_keeps_low_saturation_neutral_gray_over_vivid_wallpaper() {
        for vivid in [
            [255, 0, 0, 255],
            [0, 255, 0, 255],
            [0, 102, 255, 255],
            [255, 0, 255, 255],
        ] {
            let image = RgbaImage::from_pixel(4, 4, vivid);
            let tinted = tint_with(&image, MaterialKind::MicaAlt, true);
            let px = tinted.get_pixel(0, 0);
            let max_c = px[0].max(px[1]).max(px[2]);
            let min_c = px[0].min(px[1]).min(px[2]);
            assert!(
                max_c - min_c <= 8,
                "dark MicaAlt must suppress vivid wallpaper saturation into neutral gray, got {px:?} for {vivid:?}"
            );
            assert!(
                (20..=40).contains(&max_c),
                "dark MicaAlt luminance must stay in calm dark band, got {px:?}"
            );
        }
    }

    #[test]
    fn non_finite_and_extreme_sigma_never_panic_or_poison_cache_matching() {
        let mut base = MicaRequest::new(1920, 1080, true);
        base.sigma = 0.0;

        for bad_sigma in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -12.0] {
            let mut req = base;
            req.sigma = bad_sigma;
            assert!(
                base.matches(&req) && req.matches(&base),
                "non-finite or negative sigma {bad_sigma} must normalize to 0.0"
            );
        }

        let mut zero_width = base;
        zero_width.max_width = 0;
        let mut default_width = base;
        default_width.max_width = DEFAULT_MAX_WIDTH;
        assert!(zero_width.matches(&default_width));

        let wallpaper = RgbaImage::from_pixel(16, 16, [80, 120, 200, 255]);
        for sigma in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1.0, 1.0e20] {
            let mut req = MicaRequest::new(16, 16, true);
            req.max_width = 16;
            req.sigma = sigma;
            let raw = generate_from_rgba8(16, 16, wallpaper.as_bytes().to_vec(), &req)
                .expect("generate_from_rgba8 must succeed for sanitized sigma");
            assert_eq!(raw.len(), 16 * 16 * 4);
            assert!(raw.chunks_exact(4).all(|px| px[3] == 255));
        }

        let blurred_extreme = blur(&wallpaper, 1.0e30);
        assert_eq!(blurred_extreme, wallpaper);
    }
}
