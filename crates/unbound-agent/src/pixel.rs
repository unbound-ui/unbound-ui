use std::sync::Arc;

use unbound_app::control_plane::GoldenBackdrop;
use unbound_app::prelude::SpanColor;
use unbound_app::{
    AppContext, collect_backdrops_for_theme, scene_upload, sync_scene_compare_diff_params,
    sync_scene_inspector_params,
};
use unbound_gpu::atlas::{AtlasSet, AtlasUpload};
use unbound_gpu::device::{Gpu, create_headless_gpu};
use unbound_gpu::{Camera, GpuCompareDiffParams, GpuError, GpuPrimitiveInstance, Renderer};
use unbound_math::{Color, Rect, Vec2};
use unbound_theme::{AccentBrand, Palette, ProductPreset, ThemeKind, ThemeSet, ThemeState};
use unbound_widgets::{SceneCollector, primitive};

#[derive(Clone, Debug, Default)]
pub struct CapturedFrame {
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    pub pixels: Arc<[u8]>,
}

impl CapturedFrame {
    #[must_use]
    pub fn color_at(&self, pos: Vec2) -> Option<Color> {
        if !pos.x.is_finite() || !pos.y.is_finite() {
            return None;
        }
        let scale = if self.scale.is_finite() && self.scale > 0.0 {
            self.scale
        } else {
            1.0
        };
        let x = (pos.x * scale).floor();
        let y = (pos.y * scale).floor();
        if !x.is_finite() || !y.is_finite() || x < 0.0 || y < 0.0 {
            return None;
        }
        if x >= self.width as f32 || y >= self.height as f32 {
            return None;
        }
        let x = x as u32;
        let y = y as u32;
        if x >= self.width || y >= self.height {
            return None;
        }
        let index = (y as usize)
            .checked_mul(self.width as usize)
            .and_then(|row| row.checked_add(x as usize))
            .and_then(|px| px.checked_mul(4))?;
        let end = index.checked_add(4)?;
        let slice = self.pixels.get(index..end)?;
        Some(Color::from_srgb8(slice[2], slice[1], slice[0], slice[3]))
    }

    #[must_use]
    pub fn to_rgba8(&self) -> Vec<u8> {
        let mut buffer = Vec::with_capacity(self.pixels.len());
        for pixel in self.pixels.chunks_exact(4) {
            buffer.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
        }
        buffer
    }
}

pub trait PixelSource {
    fn capture(&mut self) -> Option<&CapturedFrame>;

    fn last_frame(&self) -> Option<&CapturedFrame> {
        None
    }

    fn color_at(&self, pos: Vec2) -> Option<Color> {
        self.last_frame()?.color_at(pos)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ThemeSyncKey {
    theme: ThemeKind,
    preset: ProductPreset,
    accent: AccentBrand,
    has_custom_palettes: bool,
    custom_palette_revision: u64,
}

impl ThemeSyncKey {
    #[must_use]
    fn from_context(ctx: &AppContext) -> Self {
        Self {
            theme: ctx.theme,
            preset: ctx.preset,
            accent: ctx.accent,
            has_custom_palettes: ctx.custom_palettes().is_some(),
            custom_palette_revision: ctx.custom_palette_revision(),
        }
    }
}

#[must_use]
pub fn build_golden_backdrop_primitives(
    backdrop: GoldenBackdrop,
    width: u32,
    height: u32,
    scale: f32,
) -> Vec<GpuPrimitiveInstance> {
    let eff_scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let logical_w = (width as f32 / eff_scale).max(1.0);
    let logical_h = (height as f32 / eff_scale).max(1.0);

    if let Some(rgba) = backdrop.solid_rgba8() {
        return vec![primitive::surface_colored(
            Rect::new(0.0, 0.0, logical_w, logical_h),
            0.0,
            SpanColor::Rgba(rgba),
            0,
        )];
    }

    let tile_size = 24.0_f32;
    let cols = ((logical_w / tile_size).ceil() as u32).clamp(1, 32);
    let rows = ((logical_h / tile_size).ceil() as u32).clamp(1, 32);
    let cell_w = logical_w / cols as f32;
    let cell_h = logical_h / rows as f32;

    let mut prims = Vec::with_capacity((cols * rows) as usize);
    for row in 0..rows {
        let v = if rows > 1 {
            row as f32 / (rows - 1) as f32
        } else {
            0.0
        };
        for col in 0..cols {
            let u = if cols > 1 {
                col as f32 / (cols - 1) as f32
            } else {
                0.0
            };
            let is_light = (row + col) % 2 == 0;
            let rgba = if is_light {
                let r = (220.0 + 35.0 * u).round() as u8;
                let g = (240.0 - 150.0 * v).round() as u8;
                let b = (60.0 + 190.0 * (1.0 - u)).round() as u8;
                [r, g, b, 0xFF]
            } else {
                let r = (24.0 + 160.0 * v).round() as u8;
                let g = (18.0 + 40.0 * u).round() as u8;
                let b = (56.0 + 170.0 * u).round() as u8;
                [r, g, b, 0xFF]
            };
            let rect = Rect::new(
                col as f32 * cell_w,
                row as f32 * cell_h,
                cell_w + 0.5,
                cell_h + 0.5,
            );
            prims.push(primitive::surface_colored(
                rect,
                0.0,
                SpanColor::Rgba(rgba),
                0,
            ));
        }
    }
    prims
}

pub struct OffscreenPixelSource {
    renderer: Renderer,
    atlases: Arc<AtlasSet>,
    theme_key: Option<ThemeSyncKey>,
    active_theme: ThemeKind,
    active_palette: Palette,
    transparency_enabled: bool,
    width: u32,
    height: u32,
    scale: f32,
    generation: u64,
    frame: Option<CapturedFrame>,
}

impl OffscreenPixelSource {
    pub fn new(width: u32, height: u32, scale: f32) -> Result<Self, GpuError> {
        let gpu = create_headless_gpu(64 << 20, 4 << 20)?;
        Self::with_gpu(gpu, width, height, scale)
    }

    pub fn with_gpu(gpu: Gpu, width: u32, height: u32, scale: f32) -> Result<Self, GpuError> {
        let mut renderer = Renderer::new(gpu, width, height)?;
        let atlases = Arc::new(AtlasSet::new(&renderer.gpu, 64)?);
        renderer.install_atlases(atlases.clone())?;
        Ok(Self {
            renderer,
            atlases,
            theme_key: None,
            active_theme: ThemeKind::Dark,
            active_palette: ThemeSet::standard().palette(ThemeKind::Dark).clone(),
            transparency_enabled: true,
            width,
            height,
            scale,
            generation: 0,
            frame: None,
        })
    }

    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    #[must_use]
    pub const fn scale(&self) -> f32 {
        self.scale
    }

    pub fn sync(
        &mut self,
        ctx: &AppContext,
        atlas_uploads: &[AtlasUpload],
    ) -> Result<(), GpuError> {
        let key = ThemeSyncKey::from_context(ctx);
        if self.theme_key != Some(key) {
            let theme_set = ctx.resolve_theme_set();
            self.active_theme = ctx.theme;
            self.active_palette = theme_set.palette(ctx.theme).clone();
            let theme = ThemeState::new(theme_set, ctx.theme);
            self.renderer.write_theme_lut(theme.lut())?;
            self.theme_key = Some(key);
        }
        self.transparency_enabled = ctx.transparency_enabled;
        if !atlas_uploads.is_empty() {
            self.atlases
                .upload_batch(&self.renderer.gpu, atlas_uploads)?;
        }
        Ok(())
    }

    pub fn render(&mut self, scene: &SceneCollector) -> Result<(), GpuError> {
        self.render_with_compare_diff(scene, &[])
    }

    pub fn render_with_golden_backdrop(
        &mut self,
        scene: &SceneCollector,
        backdrop: GoldenBackdrop,
    ) -> Result<(), GpuError> {
        self.render_with_compare_diff_and_backdrop(scene, &[], Some(backdrop))
    }

    pub fn render_with_compare_diff(
        &mut self,
        scene: &SceneCollector,
        compare_diff_params: &[GpuCompareDiffParams],
    ) -> Result<(), GpuError> {
        self.render_with_compare_diff_and_backdrop(scene, compare_diff_params, None)
    }

    pub fn render_with_compare_diff_and_backdrop(
        &mut self,
        scene: &SceneCollector,
        compare_diff_params: &[GpuCompareDiffParams],
        golden_backdrop: Option<GoldenBackdrop>,
    ) -> Result<(), GpuError> {
        let backdrops = collect_backdrops_for_theme(
            &scene.backdrops,
            self.scale,
            self.active_theme,
            &self.active_palette,
            self.transparency_enabled,
        );
        let camera = Camera::ui((self.width as f32, self.height as f32), self.scale);
        self.generation = self.generation.wrapping_add(1).max(1);
        let merged_primitives: Option<Vec<GpuPrimitiveInstance>> = golden_backdrop.map(|bg| {
            let bg_prims =
                build_golden_backdrop_primitives(bg, self.width, self.height, self.scale);
            let mut combined = Vec::with_capacity(bg_prims.len() + scene.primitives.len());
            combined.extend(bg_prims);
            combined.extend_from_slice(&scene.primitives);
            combined
        });
        let mut upload = scene_upload(scene, &backdrops, camera, self.generation, &[], false);
        if let Some(ref primitives) = merged_primitives {
            upload.primitives = primitives.as_slice();
        }
        sync_scene_inspector_params(&mut self.renderer, scene);
        sync_scene_compare_diff_params(&mut self.renderer, compare_diff_params);
        self.renderer.render(&upload)?;
        Ok(())
    }

    pub fn capture(&mut self) -> Option<&CapturedFrame> {
        let pixels = self.renderer.read_pixels().ok()?;
        self.frame = Some(CapturedFrame {
            width: self.width,
            height: self.height,
            scale: self.scale,
            pixels: Arc::from(pixels),
        });
        self.frame.as_ref()
    }
}

impl PixelSource for OffscreenPixelSource {
    fn capture(&mut self) -> Option<&CapturedFrame> {
        OffscreenPixelSource::capture(self)
    }

    fn last_frame(&self) -> Option<&CapturedFrame> {
        self.frame.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_at_handles_non_finite_scale_and_coordinates() {
        let frame = CapturedFrame {
            width: 2,
            height: 2,
            scale: f32::INFINITY,
            pixels: Arc::from(vec![
                0u8, 0, 255, 255, 0, 255, 0, 255, 255, 0, 0, 255, 255, 255, 255, 255,
            ]),
        };
        assert!(frame.color_at(Vec2::new(0.0, 0.0)).is_some());
        assert!(frame.color_at(Vec2::new(f32::NAN, 0.0)).is_none());
        assert!(frame.color_at(Vec2::new(0.0, f32::INFINITY)).is_none());
        assert!(frame.color_at(Vec2::new(f32::NEG_INFINITY, 0.0)).is_none());
        assert!(frame.color_at(Vec2::new(1e20, 0.0)).is_none());
    }

    #[test]
    fn theme_sync_key_tracks_custom_palette_revision() {
        let mut ctx = AppContext::new(Vec2::new(64.0, 64.0));
        ctx.set_theme(ThemeKind::Dark);
        let k0 = ThemeSyncKey::from_context(&ctx);
        assert!(!k0.has_custom_palettes);
        assert_eq!(k0.custom_palette_revision, 0);

        let base = ThemeSet::for_product(ctx.preset, ctx.accent);
        let mut dark = base.palette(ThemeKind::Dark).clone();
        dark.set_color(
            unbound_theme::Token::SURFACE,
            Color::from_srgb8(0x10, 0xE0, 0x20, 0xFF),
        );
        let custom =
            unbound_theme::CustomPaletteSet::new(base.palette(ThemeKind::Light).clone(), dark);
        ctx.set_custom_palettes(custom);
        let k1 = ThemeSyncKey::from_context(&ctx);
        assert!(k1.has_custom_palettes);
        assert_ne!(k0, k1);

        let mut dark2 = base.palette(ThemeKind::Dark).clone();
        dark2.set_color(
            unbound_theme::Token::SURFACE,
            Color::from_srgb8(0xE0, 0x10, 0x20, 0xFF),
        );
        ctx.set_custom_palettes(unbound_theme::CustomPaletteSet::new(
            base.palette(ThemeKind::Light).clone(),
            dark2,
        ));
        let k2 = ThemeSyncKey::from_context(&ctx);
        assert_ne!(k1, k2);
        assert!(k2.custom_palette_revision > k1.custom_palette_revision);
    }

    #[test]
    fn golden_backdrop_primitives_cover_all_three_modes() {
        let dark = build_golden_backdrop_primitives(GoldenBackdrop::DarkSolid, 128, 128, 1.0);
        let light = build_golden_backdrop_primitives(GoldenBackdrop::LightSolid, 128, 128, 1.0);
        let noise = build_golden_backdrop_primitives(GoldenBackdrop::HighNoise, 128, 128, 1.0);
        assert_eq!(dark.len(), 1);
        assert_eq!(light.len(), 1);
        assert_ne!(dark[0].fill_token_or_uv, light[0].fill_token_or_uv);
        assert!(noise.len() >= 16);
    }

    #[test]
    fn offscreen_pixel_source_sync_applies_custom_palette_and_golden_backdrops() {
        let Ok(mut source) = OffscreenPixelSource::new(64, 64, 1.0) else {
            return;
        };
        let mut ctx = AppContext::new(Vec2::new(64.0, 64.0));
        ctx.set_theme(ThemeKind::Dark);
        let mut scene = SceneCollector::default();
        scene.primitives.push(primitive::surface(
            Rect::new(16.0, 16.0, 32.0, 32.0),
            0.0,
            unbound_theme::Token::SURFACE,
            1,
        ));

        let base = ThemeSet::for_product(ctx.preset, ctx.accent);
        let mut dark_green = base.palette(ThemeKind::Dark).clone();
        dark_green.set_color(
            unbound_theme::Token::SURFACE,
            Color::from_srgb8(0x14, 0xD8, 0x28, 0xFF),
        );
        ctx.set_custom_palettes(unbound_theme::CustomPaletteSet::new(
            base.palette(ThemeKind::Light).clone(),
            dark_green,
        ));
        source.sync(&ctx, &[]).expect("sync green custom palette");
        source
            .render_with_golden_backdrop(&scene, GoldenBackdrop::DarkSolid)
            .expect("render dark backdrop");
        let frame_green = source.capture().expect("capture green").clone();
        let center_green = frame_green
            .color_at(Vec2::new(32.0, 32.0))
            .expect("center green");
        let corner_dark = frame_green
            .color_at(Vec2::new(4.0, 4.0))
            .expect("corner dark");

        let mut dark_red = base.palette(ThemeKind::Dark).clone();
        dark_red.set_color(
            unbound_theme::Token::SURFACE,
            Color::from_srgb8(0xDC, 0x18, 0x20, 0xFF),
        );
        ctx.set_custom_palettes(unbound_theme::CustomPaletteSet::new(
            base.palette(ThemeKind::Light).clone(),
            dark_red,
        ));
        source.sync(&ctx, &[]).expect("sync red custom palette");
        source
            .render_with_golden_backdrop(&scene, GoldenBackdrop::LightSolid)
            .expect("render light backdrop");
        let frame_red = source.capture().expect("capture red").clone();
        let center_red = frame_red
            .color_at(Vec2::new(32.0, 32.0))
            .expect("center red");
        let corner_light = frame_red
            .color_at(Vec2::new(4.0, 4.0))
            .expect("corner light");

        assert!(center_green.g > center_green.r + 0.3);
        assert!(center_red.r > center_red.g + 0.3);
        assert!(corner_light.r > corner_dark.r + 0.5);
    }
}
