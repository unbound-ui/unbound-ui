//! 行内文本、彩色富文本行与自动换行段落的延迟发射逻辑。

use super::EmitCtx;
use crate::AppRuntime;
use crate::Application;
use crate::PendingWidget;
use crate::TextOverflow;
use crate::WidgetSpec;
use crate::push_resolved_widget_output;
use crate::scale_text_style;
use unbound_a11y::A11yNode;
use unbound_math::Rect;
use unbound_widgets::WidgetOutput;

impl<A: Application> AppRuntime<A> {
    /// 发射单行自适应宽度的行内文本标签。
    #[inline(never)]
    pub(super) fn emit_text_inline(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::TextInline {
            text,
            style,
            color,
            overflow,
        } = &entry.spec
        else {
            return;
        };
        let rect = ctx.rect;
        let raster_scale = ctx.raster_scale;
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut self.text_engine,
            cache: &mut self.glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale,
            caret_blink_visible: true,
        };
        if !text.is_empty() && rect.width() > 0.0 && rect.height() > 0.0 {
            let scaled_size = (style.font_size * self.ctx.font_scale()).max(1.0);
            let quads = match overflow {
                TextOverflow::Clip => text_ctx.shape_line(
                    text,
                    rect,
                    scaled_size,
                    style.weight,
                    unbound_widgets::AlignX::Left,
                    unbound_widgets::AlignY::Middle,
                ),
                TextOverflow::Ellipsis => text_ctx.shape_line_ellipsized(
                    text,
                    rect,
                    scaled_size,
                    style.weight,
                    unbound_widgets::AlignX::Left,
                    unbound_widgets::AlignY::Middle,
                ),
            };
            let mut primitives = Vec::with_capacity(quads.len());
            let mut payloads = Vec::with_capacity(quads.len());
            let z = entry.z_base.saturating_add(705);
            unbound_widgets::primitive::glyphs(&quads, *color, z, &mut primitives, &mut payloads);
            push_resolved_widget_output(
                &mut self.collector,
                entry.key,
                WidgetOutput {
                    primitives,
                    payloads,
                    // 只读文本同样进入语义树：始终绑定完整原文（即使视觉已省略截断），
                    // 确保屏幕阅读器与 Agent 读到完整语义文本。
                    a11y: Some(A11yNode::static_text(text.clone(), rect)),
                    ..Default::default()
                },
                &mut self.icon_atlas,
                &mut text_ctx,
                raster_scale,
                self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
            );
        }
    }

    /// 发射单行彩色 `TextSpan` 富文本行控件。
    #[inline(never)]
    pub(super) fn emit_rich_text_line(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::RichTextLine(desc) = &entry.spec else {
            return;
        };
        let rect = ctx.rect;
        let raster_scale = ctx.raster_scale;
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut self.text_engine,
            cache: &mut self.glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale,
            caret_blink_visible: true,
        };
        if !desc.text.is_empty() && rect.width() > 0.0 && rect.height() > 0.0 {
            let mut resolved = desc.clone();
            resolved.rect = rect;
            resolved.z = entry.z_base.saturating_add(705);
            let font_scale = self.ctx.font_scale();
            if (font_scale - 1.0).abs() > 1e-4 {
                resolved.base_style = scale_text_style(&resolved.base_style, font_scale);
                for span in &mut resolved.spans {
                    span.style = scale_text_style(&span.style, font_scale);
                }
            }
            let (colored_quads, decorations) = text_ctx.shape_rich_line(&resolved);
            let output = unbound_widgets::emit_rich_text_line(
                entry.key,
                &resolved,
                &colored_quads,
                &decorations,
                unbound_widgets::ControlState::default(),
            );
            push_resolved_widget_output(
                &mut self.collector,
                entry.key,
                output,
                &mut self.icon_atlas,
                &mut text_ctx,
                raster_scale,
                self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
            );
        }
    }

    /// 发射由文本引擎测量的自动换行段落。
    #[inline(never)]
    pub(super) fn emit_text(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::Text { text, style, color } = &entry.spec else {
            return;
        };
        let rect = ctx.rect;
        let raster_scale = ctx.raster_scale;
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut self.text_engine,
            cache: &mut self.glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale,
            caret_blink_visible: true,
        };
        if !text.is_empty() && rect.width() > 0.0 && rect.height() > 0.0 {
            let scaled_style = scale_text_style(style, self.ctx.font_scale());
            let wrapped = text_ctx
                .engine
                .wrap(text, &scaled_style, rect.width().max(1.0));
            let line_h = wrapped.line_height.max(scaled_style.font_size * 1.3);
            let mut primitives = Vec::new();
            let mut payloads = Vec::new();
            let z = entry.z_base.saturating_add(705);
            for (idx, line) in wrapped.lines.iter().enumerate() {
                let start = (line.start as usize).min(text.len());
                let end = (line.end as usize).min(text.len()).max(start);
                if let Some(slice) = text.get(start..end) {
                    let trimmed = slice.trim_end_matches(['\r', '\n']);
                    if trimmed.is_empty() {
                        continue;
                    }
                    let line_r = Rect::new(
                        rect.origin.x,
                        rect.origin.y + idx as f32 * line_h,
                        rect.width(),
                        line_h,
                    );
                    let quads = text_ctx.shape_line(
                        trimmed,
                        line_r,
                        scaled_style.font_size,
                        scaled_style.weight,
                        unbound_widgets::AlignX::Left,
                        unbound_widgets::AlignY::Middle,
                    );
                    unbound_widgets::primitive::glyphs(
                        &quads,
                        *color,
                        z,
                        &mut primitives,
                        &mut payloads,
                    );
                }
            }
            push_resolved_widget_output(
                &mut self.collector,
                entry.key,
                WidgetOutput {
                    primitives,
                    payloads,
                    // 多行文本同样进入语义树：整段内容作为一个节点，
                    // Agent 一次读取即可，不必逐行拼接。
                    a11y: Some(A11yNode::static_text(text.clone(), rect)),
                    ..Default::default()
                },
                &mut self.icon_atlas,
                &mut text_ctx,
                raster_scale,
                self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
            );
        }
    }
}
