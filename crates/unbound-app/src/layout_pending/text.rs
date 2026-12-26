//! 行内文本、彩色富文本行与自动换行段落的延迟发射逻辑。

use super::EmitCtx;
use super::ZResolver;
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

/// 经由单一真相源 [`ZResolver`] 解析文本图元最终绘制深度。
#[inline]
const fn resolve_text_z(z_base: u16, depth_z: u16) -> u16 {
    ZResolver::resolve_text(z_base, depth_z)
}

impl<A: Application> AppRuntime<A> {
    /// 将发射阶段的纯文本记录到本帧 `last_frame_text_arena`，与 `view.set_frame_text_arena` 共存追加。
    fn record_emitted_text_span(&mut self, rect: Rect, z: u16, text: &str) {
        if text.is_empty() || rect.width() <= 0.0 || rect.height() <= 0.0 {
            return;
        }
        let active_clip = self.collector.active_clip_index();
        let clip_idx = if active_clip != unbound_gpu::data::CLIP_NONE {
            self.collector
                .clips
                .get(active_clip as usize)
                .map_or(crate::text_copy_fallback::TEXT_CLIP_NONE, |clip| {
                    self.last_frame_text_arena.push_clip_aabb(clip.aabb_clip)
                })
        } else {
            crate::text_copy_fallback::TEXT_CLIP_NONE
        };
        self.last_frame_text_arena
            .push_span(rect, clip_idx, z, text);
    }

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
            let mut quads = match overflow {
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
            if matches!(overflow, TextOverflow::Clip) {
                let clip_aabb = if self.collector.active_transform_index() == 0 {
                    let active_clip = self.collector.active_clip_index();
                    if active_clip != unbound_gpu::data::CLIP_NONE {
                        self.collector
                            .clips
                            .get(active_clip as usize)
                            .map(|clip| clip.aabb_clip)
                    } else {
                        None
                    }
                } else {
                    None
                };
                let (vis_min_x, vis_max_x) = visible_clip_bounds_x(rect, clip_aabb);
                retain_visible_x_quads(&mut quads, vis_min_x, vis_max_x);
            }
            let mut primitives = Vec::with_capacity(quads.len());
            let mut payloads = Vec::with_capacity(quads.len());
            let z = resolve_text_z(entry.z_base, entry.depth_z);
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
                &mut self.icon_motions,
                self.ctx.motion_policy,
                raster_scale,
                self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
            );
            self.record_emitted_text_span(rect, z, text);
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
            resolved.z = resolve_text_z(entry.z_base, entry.depth_z);
            // 若当前节点或其任意祖先带有 `NodeFlags::POINTER_THROUGH`，强制抑制文本选区命中区，
            // 确保即便显式设置 `selectable: true` 也不会阻断下层交互与父级 hover。
            if resolved.selectable {
                let mut cur = entry.node;
                while let Some(node_data) = self.world.get(cur) {
                    if node_data.desc.has(unbound_abi::NodeFlags::POINTER_THROUGH) {
                        resolved.selectable = false;
                        break;
                    }
                    cur = node_data.parent;
                }
            }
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
                &mut self.icon_motions,
                self.ctx.motion_policy,
                raster_scale,
                self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
            );
            self.record_emitted_text_span(rect, resolved.z, &resolved.text);
        }
    }

    /// 发射由文本引擎测量的自动换行段落（含超长无空格串硬断行兜底）。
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
            let (lines, _, line_h, _) = wrap_plain_text_with_hard_break(
                text_ctx.engine,
                text,
                &scaled_style,
                rect.width().max(1.0),
            );
            let mut primitives = Vec::new();
            let mut payloads = Vec::new();
            let z = resolve_text_z(entry.z_base, entry.depth_z);
            for (idx, line) in lines.iter().enumerate() {
                if line.is_empty() {
                    continue;
                }
                let line_r = Rect::new(
                    rect.origin.x,
                    rect.origin.y + idx as f32 * line_h,
                    rect.width(),
                    line_h,
                );
                let quads = text_ctx.shape_line(
                    line,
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
                &mut self.icon_motions,
                self.ctx.motion_policy,
                raster_scale,
                self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
            );
            self.record_emitted_text_span(rect, z, text);
        }
    }
}

/// 计算行内文本在 `TextOverflow::Clip` 模式下可安全用于字形剔除的水平边界 `[min_x, max_x]`。
///
/// 始终受节点自身布局矩形 `rect` 约束；当不存在活跃 2D 变换（`active_transform_index == 0`）
/// 且存在父级裁剪节点时，进一步与 `clip.aabb_clip` 求交，避免 `flex_shrink = 0.0` 的超长文本
/// 在窄 `NodeFlags::CLIP` 容器内仍为不可见字形生成图元与 payload。
#[inline]
fn visible_clip_bounds_x(rect: Rect, clip_aabb: Option<[f32; 4]>) -> (f32, f32) {
    let mut min_x = rect.origin.x;
    let mut max_x = rect.max().x;
    if let Some(aabb) = clip_aabb {
        min_x = min_x.max(aabb[0]);
        max_x = max_x.min(aabb[2]);
    }
    (min_x, max_x)
}

/// 剔除水平方向完全落在 `[min_x, max_x]` 之外的字形四元组（保留部分相交字形以保持像素级裁剪一致）。
#[inline]
fn retain_visible_x_quads(quads: &mut Vec<unbound_text::GlyphQuad>, min_x: f32, max_x: f32) {
    if min_x >= max_x {
        quads.clear();
        return;
    }
    quads.retain(|q| q.rect.origin.x < max_x && q.rect.max().x > min_x);
}

/// 使用 `TextEngine` 测量单行文本的逻辑像素宽度（取 `shape` 与 `shape_laid_out` 较大值）。
fn measure_engine_line_width(
    text_engine: &mut unbound_text::TextEngine,
    text: &str,
    style: &unbound_text::TextStyle,
) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let shape_w = text_engine.shape(text, style).width;
    let laid_out_w = text_engine
        .shape_laid_out(text, style)
        .map_or(0.0, |shaped| shaped.width);
    shape_w.max(laid_out_w)
}

/// 对超出 `max_width` 的单个无空格超长片段执行 UTF-8 字符边界二分硬断行。
///
/// 与 `dialogs::hard_break_segment` 保持一致：确保每个产出子行逻辑宽度不超过 `max_width`
/// （当 `max_width` 小于单个字形宽度时至少前进 1 个 `char`，避免死循环）。
fn hard_break_segment_with_engine(
    text_engine: &mut unbound_text::TextEngine,
    segment: &str,
    style: &unbound_text::TextStyle,
    max_width: f32,
    out: &mut Vec<String>,
) {
    let mut rest = segment;
    while !rest.is_empty() {
        if measure_engine_line_width(text_engine, rest, style) <= max_width {
            out.push(rest.to_owned());
            break;
        }
        let mut boundaries: Vec<usize> = rest
            .char_indices()
            .skip(1)
            .map(|(byte_idx, _)| byte_idx)
            .collect();
        boundaries.push(rest.len());

        let mut low = 0usize;
        let mut high = boundaries.len();
        let mut best = 1usize;
        while low < high {
            let mid = low + (high - low) / 2;
            let count = mid + 1;
            let end_byte = boundaries[mid];
            let candidate = rest.get(..end_byte).unwrap_or(rest);
            if measure_engine_line_width(text_engine, candidate, style) <= max_width {
                best = count;
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        let cut_byte = boundaries[best - 1];
        out.push(rest.get(..cut_byte).unwrap_or(rest).to_owned());
        rest = rest.get(cut_byte..).unwrap_or("");
    }
}

/// 对 `WidgetSpec::Text` 多行段落执行自然折行与超长无空格串硬断行兜底。
///
/// 返回 `(折行文本列表, 测量宽度, 行高, 总高度)`，由布局测量与图元发射共用，
/// 确保超长 URL/路径在两阶段均严格约束在容器宽度之内；常规未超宽段落直接保留
/// `TextEngine::wrap` 原始宽高，避免影响既有布局基线。
pub(super) fn wrap_plain_text_with_hard_break(
    text_engine: &mut unbound_text::TextEngine,
    text: &str,
    style: &unbound_text::TextStyle,
    max_width: f32,
) -> (Vec<String>, f32, f32, f32) {
    let limit = if max_width.is_finite() && max_width > 1.0 {
        max_width
    } else {
        1.0
    };
    let wrapped = text_engine.wrap(text, style, limit);
    let line_h = wrapped.line_height.max(style.font_size * 1.3);
    if text.is_empty() {
        return (Vec::new(), 0.0, line_h, wrapped.height);
    }

    let mut lines = Vec::with_capacity(wrapped.lines.len().max(1));
    let mut needs_hard_break = false;
    if wrapped.lines.is_empty() {
        needs_hard_break = true;
        hard_break_segment_with_engine(text_engine, text, style, limit, &mut lines);
    } else {
        for line in &wrapped.lines {
            let start = (line.start as usize).min(text.len());
            let end = (line.end as usize).min(text.len()).max(start);
            let Some(slice) = text.get(start..end) else {
                continue;
            };
            let trimmed = slice.trim_end_matches(['\r', '\n']);
            if trimmed.is_empty() {
                lines.push(String::new());
                continue;
            }
            if line.width > limit || measure_engine_line_width(text_engine, trimmed, style) > limit
            {
                needs_hard_break = true;
                hard_break_segment_with_engine(text_engine, trimmed, style, limit, &mut lines);
            } else {
                lines.push(trimmed.to_owned());
            }
        }
    }

    if !needs_hard_break {
        return (lines, wrapped.width, line_h, wrapped.height);
    }

    let mut max_line_w = 0.0_f32;
    for line in &lines {
        if !line.is_empty() {
            let w = measure_engine_line_width(text_engine, line, style);
            if w > max_line_w {
                max_line_w = w;
            }
        }
    }
    let total_h = (lines.len().max(1) as f32) * line_h;
    (lines, max_line_w.min(limit), line_h, total_h)
}

#[cfg(test)]
mod tests {
    use super::{measure_engine_line_width, wrap_plain_text_with_hard_break};
    use unbound_text::{TextEngine, TextStyle};

    #[test]
    fn wrap_plain_text_hard_breaks_long_spaceless_url_within_limit() {
        let mut engine = TextEngine::new();
        let style = TextStyle::sized(14.0);
        let url = "https://example.com/very/long/unbroken/path/segment/with/query?token=abcdef0123456789abcdef0123456789";
        let limit = 160.0;

        let (lines, measured_w, line_h, measured_h) =
            wrap_plain_text_with_hard_break(&mut engine, url, &style, limit);

        assert!(
            lines.len() >= 2,
            "long spaceless URL must hard-break into multiple lines, got {lines:?}"
        );
        assert!(
            measured_w <= limit + 0.5,
            "measured width {measured_w} must not exceed limit {limit}"
        );
        assert!(
            (measured_h - lines.len() as f32 * line_h).abs() < 1e-3,
            "measured height {measured_h} must match {} * {line_h}",
            lines.len()
        );
        let rejoined: String = lines.concat();
        assert_eq!(rejoined, url, "hard break must preserve all characters");
        for line in &lines {
            let w = measure_engine_line_width(&mut engine, line, &style);
            assert!(
                w <= limit + 0.5 || line.chars().count() == 1,
                "line {line:?} width {w} exceeds limit {limit}"
            );
        }
    }

    #[test]
    fn visible_clip_bounds_x_intersects_rect_and_optional_clip_aabb() {
        let rect = unbound_math::Rect::new(10.0, 0.0, 300.0, 20.0);
        assert_eq!(super::visible_clip_bounds_x(rect, None), (10.0, 310.0));
        assert_eq!(
            super::visible_clip_bounds_x(rect, Some([20.0, 0.0, 100.0, 40.0])),
            (20.0, 100.0)
        );
        assert_eq!(
            super::visible_clip_bounds_x(rect, Some([0.0, 0.0, 500.0, 40.0])),
            (10.0, 310.0)
        );
    }

    #[test]
    fn retain_visible_x_quads_drops_fully_outside_and_keeps_partial_overlap() {
        let make_quad = |x: f32, w: f32| unbound_text::GlyphQuad {
            rect: unbound_math::Rect::new(x, 0.0, w, 12.0),
            uv: [0.0; 4],
            layer: 0,
            color: false,
            msdf: false,
            phase: 0,
        };
        let mut quads = vec![
            make_quad(0.0, 10.0),   // 完全在左侧之外（max_x == 10.0）
            make_quad(8.0, 10.0),   // 左边界部分相交
            make_quad(40.0, 10.0),  // 完全在可见区间内
            make_quad(95.0, 10.0),  // 右边界部分相交
            make_quad(100.0, 10.0), // 完全在右侧之外（origin.x == 100.0）
        ];
        super::retain_visible_x_quads(&mut quads, 10.0, 100.0);
        let kept_xs: Vec<f32> = quads.iter().map(|q| q.rect.origin.x).collect();
        assert_eq!(kept_xs, vec![8.0, 40.0, 95.0]);

        super::retain_visible_x_quads(&mut quads, 50.0, 50.0);
        assert!(quads.is_empty(), "empty clip range must clear all quads");
    }
}
