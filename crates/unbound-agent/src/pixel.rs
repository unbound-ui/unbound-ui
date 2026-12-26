use std::sync::Arc;

use unbound_app::{
    AppContext, collect_backdrops_for_theme, scene_upload, sync_scene_compare_diff_params,
    sync_scene_inspector_params,
};
use unbound_gpu::atlas::{AtlasSet, AtlasUpload};
use unbound_gpu::device::{Gpu, create_headless_gpu};
use unbound_gpu::{Camera, GpuCompareDiffParams, GpuError, Renderer};
use unbound_math::{Color, Vec2};
use unbound_theme::{Palette, ThemeKind, ThemeSet, ThemeState};
use unbound_widgets::SceneCollector;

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

pub struct OffscreenPixelSource {
    renderer: Renderer,
    atlases: Arc<AtlasSet>,
    theme_key: Option<(
        unbound_theme::ThemeKind,
        unbound_theme::ProductPreset,
        unbound_theme::AccentBrand,
    )>,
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
        let key = (ctx.theme, ctx.preset, ctx.accent);
        if self.theme_key != Some(key) {
            let theme_set = ThemeSet::for_product(ctx.preset, ctx.accent);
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

    pub fn render_with_compare_diff(
        &mut self,
        scene: &SceneCollector,
        compare_diff_params: &[GpuCompareDiffParams],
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
        let upload = scene_upload(scene, &backdrops, camera, self.generation, &[], false);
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
}
