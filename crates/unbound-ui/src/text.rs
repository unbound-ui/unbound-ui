//! 高层文本塑形与图集上传桥接。
//!
//! 封装 `unbound-text` 的 `TextEngine`、`GlyphCache` 与字形图集增量提取，
//! 使应用层无需关心 `AtlasUpload` 或字体回退细节即可直接绘制清晰文本。

use unbound_gpu::atlas::{AtlasKind, AtlasUpload};
use unbound_math::{Rect, Vec2};
pub use unbound_text::*;

/// 面向应用层的开箱即用文本塑形器与字形缓存。
pub struct TextSystem {
    engine: TextEngine,
    cache: GlyphCache,
    atlas_clock: u64,
}

impl std::fmt::Debug for TextSystem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextSystem").finish_non_exhaustive()
    }
}

impl Default for TextSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl TextSystem {
    /// 创建带默认系统字体与回退链的文本塑形器。
    #[must_use]
    pub fn new() -> Self {
        Self {
            engine: TextEngine::new(),
            cache: GlyphCache::new(),
            atlas_clock: 0,
        }
    }

    /// 推进字形图集帧时钟并同步至底层 [`GlyphCache::begin_frame`]，防止高缩放切档时图集帧内抖动。
    pub fn begin_frame(&mut self, frame: u64) {
        self.atlas_clock = frame;
        self.cache.begin_frame(frame);
    }

    /// 返回当前字形图集帧时钟。
    #[must_use]
    pub const fn atlas_clock(&self) -> u64 {
        self.atlas_clock
    }

    /// 将单行文本塑形为逻辑像素空间中的字形四边形列表。
    pub fn shape_line(
        &mut self,
        text: &str,
        origin: Vec2,
        font_size: f32,
        scale: f32,
    ) -> Vec<GlyphQuad> {
        shape_line_with(
            &mut self.engine,
            &mut self.cache,
            text,
            origin,
            font_size,
            scale,
        )
    }

    /// 在给定矩形宽度内绘制单行尾省略文本，返回逻辑像素字形四边形列表。
    pub fn shape_elided(
        &mut self,
        text: &str,
        rect: Rect,
        font_size: f32,
        scale: f32,
    ) -> Vec<GlyphQuad> {
        shape_elided_with(
            &mut self.engine,
            &mut self.cache,
            text,
            rect,
            font_size,
            scale,
        )
    }

    /// 构造供 `unbound-widgets` 使用的文本排版与光栅化上下文。
    #[must_use]
    pub fn text_ctx(&mut self, scale: f32) -> unbound_widgets::TextCtx<'_> {
        text_ctx_with(&mut self.engine, &mut self.cache, self.atlas_clock, scale)
    }

    /// 提取自上次上传以来新增的光栅化字形图集增量。
    pub fn take_updates(&mut self) -> Vec<AtlasUpdate> {
        self.cache.take_updates()
    }

    /// 上传失败时归还字形增量，确保下一帧可重试而不丢失字形。
    pub fn restore_updates(&mut self, updates: Vec<AtlasUpdate>) {
        self.cache.restore_updates(updates);
    }

    /// 将 `AtlasUpdate` 转换为 GPU `AtlasUpload` 批处理载荷。
    #[must_use]
    pub fn to_gpu_uploads(updates: &[AtlasUpdate]) -> Vec<AtlasUpload> {
        updates
            .iter()
            .map(|update| {
                let kind = match update.target {
                    unbound_text::AtlasTarget::Coverage => AtlasKind::R8,
                    unbound_text::AtlasTarget::Color => AtlasKind::Rgba8,
                };
                AtlasUpload {
                    kind,
                    layer: update.layer,
                    x: update.x,
                    y: update.y,
                    width: update.width,
                    height: update.height,
                    data: update.data.clone(),
                }
            })
            .collect()
    }
}

/// 复用给定 [`TextEngine`] 与 [`GlyphCache`] 将单行文本塑形为逻辑像素字形四边形列表。
pub(crate) fn shape_line_with(
    engine: &mut TextEngine,
    cache: &mut GlyphCache,
    text: &str,
    origin: Vec2,
    font_size: f32,
    scale: f32,
) -> Vec<GlyphQuad> {
    if text.is_empty() || !font_size.is_finite() || font_size <= 0.0 {
        return Vec::new();
    }
    let s = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let style = TextStyle::sized(font_size * s);
    let shaped = engine.shape(text, &style);
    let mut quads = cache.quads_for(engine, &shaped, origin * s, 400, false);
    if (s - 1.0).abs() > f32::EPSILON {
        for quad in &mut quads {
            quad.rect = Rect::new(
                quad.rect.origin.x / s,
                quad.rect.origin.y / s,
                quad.rect.size.x / s,
                quad.rect.size.y / s,
            );
        }
    }
    quads
}

/// 复用给定 [`TextEngine`] 与 [`GlyphCache`] 在矩形宽度内塑形尾省略单行文本。
pub(crate) fn shape_elided_with(
    engine: &mut TextEngine,
    cache: &mut GlyphCache,
    text: &str,
    rect: Rect,
    font_size: f32,
    scale: f32,
) -> Vec<GlyphQuad> {
    if text.is_empty()
        || !font_size.is_finite()
        || font_size <= 0.0
        || !rect.size.x.is_finite()
        || rect.size.x <= 1.0
    {
        return Vec::new();
    }
    let s = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let style = TextStyle::sized(font_size * s);
    let shaped = engine.shape_elided(text, &style, (rect.size.x * s).max(1.0));
    let line_h = (shaped.ascent + shaped.descent) / s;
    let y = rect.origin.y + ((rect.size.y - line_h) * 0.5).max(0.0);
    let origin = Vec2::new(rect.origin.x, y);
    let mut quads = cache.quads_for(engine, &shaped, origin * s, 400, false);
    if (s - 1.0).abs() > f32::EPSILON {
        for quad in &mut quads {
            quad.rect = Rect::new(
                quad.rect.origin.x / s,
                quad.rect.origin.y / s,
                quad.rect.size.x / s,
                quad.rect.size.y / s,
            );
        }
    }
    quads
}

/// 基于共享 [`TextEngine`]、[`GlyphCache`] 与帧淘汰时钟构造 [`unbound_widgets::TextCtx`]。
#[must_use]
pub(crate) fn text_ctx_with<'a>(
    engine: &'a mut TextEngine,
    cache: &'a mut GlyphCache,
    atlas_clock: u64,
    scale: f32,
) -> unbound_widgets::TextCtx<'a> {
    unbound_widgets::TextCtx {
        engine,
        cache,
        atlas_clock,
        raster_scale: if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        },
        caret_blink_visible: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shape_helpers_guard_non_finite_scale_and_font_size() {
        let mut text = TextSystem::new();
        let quads_nan_font = text.shape_line("Hello", Vec2::ZERO, f32::NAN, 1.0);
        assert!(quads_nan_font.is_empty());

        let quads_inf_scale = text.shape_line("Hello", Vec2::ZERO, 14.0, f32::INFINITY);
        assert!(quads_inf_scale.iter().all(|q| q.rect.size.x.is_finite()));

        let elided_nan_width =
            text.shape_elided("Hello", Rect::new(0.0, 0.0, f32::NAN, 24.0), 14.0, 1.0);
        assert!(elided_nan_width.is_empty());

        let elided_inf_scale = text.shape_elided(
            "Hello",
            Rect::new(0.0, 0.0, 120.0, 24.0),
            14.0,
            f32::INFINITY,
        );
        assert!(elided_inf_scale.iter().all(|q| q.rect.size.x.is_finite()));
    }
}
