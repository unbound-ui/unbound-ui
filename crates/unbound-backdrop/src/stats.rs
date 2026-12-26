use crate::rgba_image::RgbaImage;

use crate::mica::{
    TextureGeometry, ToneRecipe, effective_max_width, render_texture, sanitize_sigma, tint_in_place,
};
use crate::selection::MaterialKind;

#[derive(Clone, Copy, Debug)]
pub struct StatisticsRequest<'a> {
    pub wallpaper: &'a RgbaImage,
    pub screen: (u32, u32),
    pub max_width: u32,
    pub sigma: f32,
    pub dark: bool,
    pub material: MaterialKind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextureStatistics {
    pub spatial_gradient_energy: f64,
    pub luminance_bandwidth: f64,
    pub hue_fidelity: f64,
}

#[must_use]
pub fn texture_statistics(request: &StatisticsRequest<'_>) -> Option<TextureStatistics> {
    let screen = (request.screen.0.max(1), request.screen.1.max(1));
    let mut rendered = render_texture(
        request.wallpaper,
        screen,
        (0, 0, screen.0, screen.1),
        effective_max_width(request.max_width),
        sanitize_sigma(request.sigma),
    )?;
    tint_in_place(
        &mut rendered.blurred,
        &ToneRecipe::for_material(request.material, request.dark),
    );
    Some(TextureStatistics {
        spatial_gradient_energy: spatial_gradient_energy(&rendered.blurred, &rendered.geometry),
        luminance_bandwidth: luminance_bandwidth(&rendered.blurred),
        hue_fidelity: hue_fidelity(&rendered.blurred, &rendered.reference),
    })
}

fn spatial_gradient_energy(image: &RgbaImage, geometry: &TextureGeometry) -> f64 {
    let (width, height) = image.dimensions();
    if width < 2 || height < 2 {
        return 0.0;
    }
    let (per_x, per_y) = geometry.screen_per_texture();
    if !per_x.is_finite() || !per_y.is_finite() || per_x <= 0.0 || per_y <= 0.0 {
        return 0.0;
    }
    let (span_x, span_y) = geometry.screen_span();
    if !span_x.is_finite() || !span_y.is_finite() {
        return 0.0;
    }
    let inv_2per_x = 0.5 / per_x;
    let inv_2per_y = 0.5 / per_y;
    let w = width as usize;
    let h = height as usize;
    let stride = w * 4;
    let bytes = image.as_bytes();
    let mut sum = 0.0;
    for y in 0..h {
        let y_row = y * stride;
        let top_row = y.saturating_sub(1) * stride;
        let bottom_row = (y + 1).min(h - 1) * stride;
        for x in 0..w {
            let x_off = x * 4;
            let left_off = y_row + x.saturating_sub(1) * 4;
            let right_off = y_row + (x + 1).min(w - 1) * 4;
            let left = luminance(&bytes[left_off..left_off + 3]);
            let right = luminance(&bytes[right_off..right_off + 3]);
            let top = luminance(&bytes[top_row + x_off..top_row + x_off + 3]);
            let bottom = luminance(&bytes[bottom_row + x_off..bottom_row + x_off + 3]);
            let gradient_x = (right - left) * inv_2per_x;
            let gradient_y = (bottom - top) * inv_2per_y;
            sum += gradient_x * gradient_x + gradient_y * gradient_y;
        }
    }
    let count = (w as f64) * (h as f64);
    let density = sum / count;
    density * span_x * span_y
}

fn luminance_bandwidth(image: &RgbaImage) -> f64 {
    let mut sum = 0.0;
    let mut sum_sq = 0.0;
    let mut count = 0.0;
    for pixel in image.pixels() {
        let lum = luminance(pixel);
        sum += lum;
        sum_sq += lum * lum;
        count += 1.0;
    }
    if count <= 0.0 {
        return 0.0;
    }
    let mean = sum / count;
    let variance = (sum_sq / count - mean * mean).max(0.0);
    variance.sqrt()
}

fn hue_fidelity(finished: &RgbaImage, reference: &RgbaImage) -> f64 {
    let mut dot = 0.0;
    let mut norm_finished = 0.0;
    let mut norm_reference = 0.0;
    for (finished_pixel, reference_pixel) in finished.pixels().zip(reference.pixels()) {
        let finished_luminance = luminance(finished_pixel);
        let reference_luminance = luminance(reference_pixel);
        let finished_chroma = (
            f64::from(finished_pixel[0]) - finished_luminance,
            f64::from(finished_pixel[2]) - finished_luminance,
        );
        let reference_chroma = (
            f64::from(reference_pixel[0]) - reference_luminance,
            f64::from(reference_pixel[2]) - reference_luminance,
        );
        dot += finished_chroma.0 * reference_chroma.0 + finished_chroma.1 * reference_chroma.1;
        norm_finished +=
            finished_chroma.0 * finished_chroma.0 + finished_chroma.1 * finished_chroma.1;
        norm_reference +=
            reference_chroma.0 * reference_chroma.0 + reference_chroma.1 * reference_chroma.1;
    }
    let denominator = norm_finished.sqrt() * norm_reference.sqrt();
    if !denominator.is_finite() || denominator <= f64::EPSILON {
        return 1.0;
    }
    (dot / denominator).clamp(-1.0, 1.0)
}

fn luminance(pixel: &[u8]) -> f64 {
    0.2126 * f64::from(pixel[0]) + 0.7152 * f64::from(pixel[1]) + 0.0722 * f64::from(pixel[2])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mica::{DEFAULT_MAX_WIDTH, DEFAULT_SIGMA};
    use crate::test_support::{hard_edge_wallpaper, portrait_wallpaper, wallpaper_at};

    const WALLPAPER_TOLERANCE: f64 = 0.02;

    const SCREEN_TOLERANCE: f64 = 0.06;

    fn statistics(wallpaper: &RgbaImage, screen: (u32, u32)) -> TextureStatistics {
        statistics_for(wallpaper, screen, MaterialKind::Mica)
    }

    fn statistics_for(
        wallpaper: &RgbaImage,
        screen: (u32, u32),
        material: MaterialKind,
    ) -> TextureStatistics {
        texture_statistics(&StatisticsRequest {
            wallpaper,
            screen,
            max_width: DEFAULT_MAX_WIDTH,
            sigma: DEFAULT_SIGMA,
            dark: true,
            material,
        })
        .expect("the wallpaper must render")
    }

    fn relative_difference(left: f64, right: f64) -> f64 {
        let scale = left.abs().max(right.abs()).max(1.0e-9);
        (left - right).abs() / scale
    }

    fn assert_statistics_within(
        stats: &TextureStatistics,
        baseline: &TextureStatistics,
        tolerance: f64,
        context: &str,
    ) {
        assert!(
            relative_difference(
                stats.spatial_gradient_energy,
                baseline.spatial_gradient_energy
            ) < tolerance,
            "spatial gradient energy drifted from {} to {} at {context}",
            baseline.spatial_gradient_energy,
            stats.spatial_gradient_energy
        );
        assert!(
            relative_difference(stats.luminance_bandwidth, baseline.luminance_bandwidth)
                < tolerance,
            "luminance bandwidth drifted from {} to {} at {context}",
            baseline.luminance_bandwidth,
            stats.luminance_bandwidth
        );
        assert!(
            relative_difference(stats.hue_fidelity, baseline.hue_fidelity) < tolerance,
            "hue fidelity drifted from {} to {} at {context}",
            baseline.hue_fidelity,
            stats.hue_fidelity
        );
    }

    #[test]
    fn a_flat_wallpaper_has_no_gradient_energy_and_no_luminance_bandwidth() {
        let wallpaper = RgbaImage::from_pixel(64, 64, [120, 120, 120, 255]);
        let stats = statistics(&wallpaper, (1920, 1080));
        assert_eq!(stats.spatial_gradient_energy, 0.0);
        assert_eq!(stats.luminance_bandwidth, 0.0);
    }

    #[test]
    fn a_greyscale_wallpaper_reports_a_finite_hue_fidelity() {
        let wallpaper = RgbaImage::from_pixel(64, 64, [120, 120, 120, 255]);
        let stats = statistics(&wallpaper, (1920, 1080));
        assert!(
            (0.0..=1.0).contains(&stats.hue_fidelity),
            "hue fidelity must stay finite for a greyscale wallpaper"
        );
    }

    #[test]
    fn the_texture_statistics_do_not_depend_on_the_wallpaper_resolution() {
        let screen = (1920, 1080);
        let baseline = statistics(&wallpaper_at(1920, 1080), screen);
        for wallpaper in [wallpaper_at(3840, 2160), portrait_wallpaper(1280)] {
            let stats = statistics(&wallpaper, screen);
            assert_statistics_within(
                &stats,
                &baseline,
                WALLPAPER_TOLERANCE,
                &format!("wallpaper {:?}", wallpaper.dimensions()),
            );
        }
    }

    #[test]
    fn the_texture_statistics_do_not_depend_on_the_screen_resolution() {
        let wallpaper = wallpaper_at(1920, 1080);
        let baseline = statistics(&wallpaper, (1920, 1080));
        let stats = statistics(&wallpaper, (2560, 1440));
        assert_statistics_within(&stats, &baseline, SCREEN_TOLERANCE, "screen 2560x1440");
    }

    #[test]
    fn the_texture_statistics_stay_consistent_across_every_resolution_combination() {
        let baseline = statistics(&wallpaper_at(1920, 1080), (1920, 1080));
        for screen in [(1920, 1080), (2560, 1440)] {
            for wallpaper in [
                wallpaper_at(1920, 1080),
                wallpaper_at(3840, 2160),
                portrait_wallpaper(1280),
            ] {
                let stats = statistics(&wallpaper, screen);
                assert_statistics_within(
                    &stats,
                    &baseline,
                    SCREEN_TOLERANCE,
                    &format!("screen {screen:?} wallpaper {:?}", wallpaper.dimensions()),
                );
            }
        }
    }

    #[test]
    fn the_calibrated_blur_keeps_the_backdrop_within_the_expected_energy_band() {
        let stats = statistics(&wallpaper_at(1920, 1080), (1920, 1080));
        assert!(
            (10_000.0..13_000.0).contains(&stats.spatial_gradient_energy),
            "the calibrated blur drifted to {}",
            stats.spatial_gradient_energy
        );
    }

    #[test]
    fn the_calibrated_blur_flattens_a_hard_wallpaper_edge() {
        let stats = statistics(&hard_edge_wallpaper(1920, 1080), (1920, 1080));
        assert!(
            stats.spatial_gradient_energy < 20_000.0,
            "the hard edge survived with {} gradient energy",
            stats.spatial_gradient_energy
        );
    }

    #[test]
    fn the_statistics_seam_covers_the_mica_variant() {
        let wallpaper = wallpaper_at(1920, 1080);
        let screen = (1920, 1080);
        let standard = statistics_for(&wallpaper, screen, MaterialKind::Mica);
        let variant = statistics_for(&wallpaper, screen, MaterialKind::MicaAlt);

        assert!(
            variant.luminance_bandwidth < standard.luminance_bandwidth * 0.8,
            "the variant keeps too much luminance spread: {} vs {}",
            variant.luminance_bandwidth,
            standard.luminance_bandwidth
        );
        assert!(
            variant.spatial_gradient_energy < standard.spatial_gradient_energy * 0.8,
            "the variant keeps too much contrast: {} vs {}",
            variant.spatial_gradient_energy,
            standard.spatial_gradient_energy
        );
        assert!(
            variant.hue_fidelity > 0.9,
            "the variant lost its hue fidelity: {}",
            variant.hue_fidelity
        );
        assert!(
            variant.hue_fidelity + 0.05 > standard.hue_fidelity,
            "the variant must not trade hue fidelity for depth: {} vs {}",
            variant.hue_fidelity,
            standard.hue_fidelity
        );
        assert!(
            variant.spatial_gradient_energy > 0.0,
            "the variant must keep the blurred wallpaper structure"
        );
    }

    #[test]
    fn texture_statistics_sanitizes_non_finite_sigma_and_zero_max_width() {
        let wallpaper = wallpaper_at(320, 180);
        for sigma in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -4.0] {
            let stats = texture_statistics(&StatisticsRequest {
                wallpaper: &wallpaper,
                screen: (1920, 1080),
                max_width: 0,
                sigma,
                dark: true,
                material: MaterialKind::Mica,
            })
            .expect("sanitized request must still produce finite statistics");
            assert!(stats.spatial_gradient_energy.is_finite());
            assert!(stats.luminance_bandwidth.is_finite());
            assert!(stats.hue_fidelity.is_finite());
        }
    }
}
