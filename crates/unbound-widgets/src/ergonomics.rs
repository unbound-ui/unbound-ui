//! 声明式构建器、[`TextCtx`] 自动文本排版与 [`UiWidget`] trait。
//!
//! 本模块将 Unbound UI 零分配扁平 POD 描述符（`*Desc`）桥接到 `unbound-app` 的双遍布局与文本排版管线：
//! 1. **无 Rect 构造函数与无前缀构建方法**（`ButtonDesc::label("Save").variant(...)`、
//!    `SliderDesc::range(0.0, 100.0, 42.0)`、`TextInputDesc::text("hello")` 等）。
//! 2. **[`TextCtx`]** 用于将单行或对齐的控件标签测量并排版为 [`GlyphQuad`]。
//! 3. **[`UiWidget`]** trait，为所有控件描述符与 [`WidgetCatalogId`] 统一实现。

use unbound_input::KeyName;
use unbound_math::{Rect, Vec2, clamp_safe_f64};
use unbound_text::GlyphQuad;

use crate::address_bar::{
    AddressBarDesc, AddressBarState, AddressBarTextVisual, compute_text_edit_visual_with_blink,
    emit_address_bar_with_dropdown,
};
use crate::alert::{AlertDesc, Severity, emit_alert};
use crate::badge::{BADGE_FONT_SIZE, BADGE_MAX_HEIGHT, BADGE_PADDING, BadgeDesc, emit_badge};
use crate::banner::{BannerDesc, emit_banner};
use crate::button::{ButtonDesc, ButtonSize, ButtonVariant, emit_button};
use crate::catalog::{CatalogParams, emit_widget_with_shaper};
use crate::checkbox::{CheckState, CheckboxDesc, CheckboxTokens, emit_checkbox};
use crate::code_editor::{
    CODE_EDITOR_TAB_WIDTH, CodeEditorDesc, CodeEditorState, ShapedLineLayout, SoftWrapImeOverride,
    SoftWrapRenderView, char_display_cols, monospace_col_advance,
    render_code_editor_with_shaped_lines, render_code_editor_with_soft_wrap,
    visible_line_range_with_padding,
};
use crate::containers::{CardDesc, CardTokens, emit_card};
use crate::data_grid::{DataGridDesc, DataGridState, emit_data_grid};
use crate::descriptions::{
    DESCRIPTION_ROW_HEIGHT, DescriptionsDesc, DescriptionsState, emit_descriptions_with_glyphs,
};
use crate::divider::{DividerDesc, DividerOrientation, DividerTokens, emit_divider};
use crate::generic_data_table::{
    GenericDataTableDesc, GenericDataTableState, emit_generic_data_table,
};
use crate::multi_split::{MultiSplitDesc, MultiSplitState, emit_multi_split};
use crate::pagination::{
    PAGINATION_TOTAL_SLOTS, PaginationDesc, PaginationState, PaginationStyle, emit_pagination,
};
use crate::performance_monitor::{
    COMPACT_HUD_SIZE, EXPANDED_PANEL_MIN_SIZE, PerformanceMonitorDesc, PerformanceMonitorMode,
    PerformanceMonitorState, STANDARD_HUD_SIZE, emit_performance_monitor_with_shaper,
};
use crate::pipeline_view::{PipelineViewDesc, emit_pipeline_view};
use crate::popconfirm::{PopconfirmDesc, emit_popconfirm};
use crate::progress::{ProgressDesc, ProgressState, emit_progress};
use crate::query_builder::{QueryBuilderDesc, emit_query_builder};
use crate::schema_form::{
    LABEL_FONT_SIZE, SchemaFormDesc, SchemaFormEvent, SchemaFormState, emit_schema_form,
};
use crate::segmented::{
    SegmentedDesc, SegmentedKey, SegmentedState, reduce_segmented_key,
    shape_and_emit_segmented_with_state,
};
use crate::select::{SelectDesc, SelectState, shape_and_emit_select};
use crate::shortcut_bar::{ShortcutBarDesc, ShortcutBarState, emit_shortcut_bar_with_state};
use crate::slider::{
    Orientation, SliderDesc, SliderKey, SliderTokens, emit_slider, reduce_slider_key,
    value_from_pointer,
};
use crate::soft_wrap::{SoftWrapLayout, VirtualImeWrap, VisualSubLine};
use crate::split_button::{
    DROPDOWN_WIDTH, SplitButtonDesc, SplitButtonState, emit_split_button_with_glyphs,
};
use crate::switch::{
    SWITCH_HEADER_GAP, SWITCH_HEADER_LINE, SWITCH_LABEL_GAP, SwitchDesc, SwitchLayout,
    SwitchTokens, emit_switch,
};
use crate::table::{ColumnSpec, TableDesc, TableRow, TableState, emit_table};
use crate::task_hud::{TaskHudDesc, TaskHudWidgetState, emit_task_hud};
use crate::terminal_view::{
    TerminalViewDesc, TerminalViewState, collect_visible_source_indices,
    emit_terminal_view_with_colored_glyphs, plain_text_for_source_row,
};
use crate::text_input::{
    TextEditState, TextInputDesc, TextInputEvent, TextInputVisual, emit_text_input,
    reduce_text_input,
};
use crate::timeline_track::{TimelineTrackDesc, TimelineTrackState, emit_timeline_track};
use crate::toggle_button::{ToggleButtonDesc, ToggleButtonState, emit_toggle_button_with_glyphs};
use crate::tooltip::{TOOLTIP_FONT_SIZE, TOOLTIP_LINE_HEIGHT, TooltipDesc, TooltipState};
use crate::tour::{TourDesc, emit_tour};
use crate::transfer::{TransferDesc, TransferState, emit_transfer};
use crate::tree_table::{
    TREE_TABLE_HEADER_HEIGHT, TREE_TABLE_ROW_HEIGHT, TreeTableDesc, TreeTableState,
    emit_tree_table_with_glyphs,
};
use crate::virtual_masonry::{VirtualMasonryDesc, VirtualMasonryState, emit_virtual_masonry};
use crate::{ControlState, WidgetCatalogId, WidgetOutput};

/// 边界矩形内的水平文本对齐方式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum AlignX {
    /// 靠前（左）边缘对齐。
    #[default]
    Left,
    /// 水平居中。
    Center,
    /// 靠后（右）边缘对齐。
    Right,
}

/// 边界矩形内的垂直文本对齐方式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum AlignY {
    /// 靠上边缘对齐。
    Top,
    /// 垂直居中。
    #[default]
    Middle,
    /// 靠下边缘对齐。
    Bottom,
}

/// 传递给 [`UiWidget`] 方法的文本排版与字形光栅化上下文。
pub struct TextCtx<'a> {
    /// 共享文本排版引擎。
    pub engine: &'a mut unbound_text::TextEngine,
    /// 共享字形光栅化与图集缓存。
    pub cache: &'a mut unbound_text::GlyphCache,
    /// 当前帧 / 图集时钟。
    pub atlas_clock: u64,
    /// 每逻辑像素对应的物理纹素光栅化缩放比（`os_scale * ui_scale`，默认 `1.0`）。
    ///
    /// 对齐 `Showcase::Labels` 与 `uber.vert` 的位图字形契约：
    /// 文本按 `size * raster_scale` 与物理起点 `origin * raster_scale` 整形及光栅化，
    /// 再将产出的 [`GlyphQuad`] 矩形除以 `raster_scale` 还原回逻辑坐标系，
    /// 使 GPU 顶点着色器乘回 `scale` 后严格实现「1 图集纹素 = 1 物理屏幕像素」。
    pub raster_scale: f32,
    /// 当前帧聚焦输入控件的光标闪烁相位是否可见（`true` 表示常亮或处于亮半周期）。
    pub caret_blink_visible: bool,
}

impl TextCtx<'_> {
    /// 返回钳制在安全正数区间 `[0.5, 6.0]` 内的物理光栅化缩放因子（支持高 DPI 叠加 300% UI 缩放）。
    #[must_use]
    pub fn effective_raster_scale(&self) -> f32 {
        if self.raster_scale.is_finite() && self.raster_scale > 0.0 {
            self.raster_scale.clamp(0.5, 6.0)
        } else {
            1.0
        }
    }

    /// 按 `size` 与 `weight` 测量单行文本（返回逻辑像素尺寸）。
    pub fn measure_line(&mut self, text: &str, size: f32, weight: u16) -> Vec2 {
        if text.is_empty() {
            return Vec2::new(0.0, size * 1.35);
        }
        let scale = self.effective_raster_scale();
        let mut style = unbound_text::TextStyle::sized(size * scale);
        style.weight = weight;
        let shaped = self.engine.shape(text, &style);
        Vec2::new(
            shaped.width / scale,
            (shaped.height / scale).max(size * 1.35),
        )
    }

    /// 将单行文本按 `max_width` 截断并以省略号收尾，防止超长文本越界覆盖相邻列或装饰图元。
    pub fn ellipsize_line(&mut self, text: &str, size: f32, weight: u16, max_width: f32) -> String {
        if !max_width.is_finite() || max_width <= 0.0 || text.is_empty() {
            return String::new();
        }
        if self.measure_line(text, size, weight).x <= max_width {
            return text.to_owned();
        }
        if self.measure_line("…", size, weight).x > max_width {
            return String::new();
        }
        let chars: Vec<char> = text.chars().collect();
        let mut low = 0usize;
        let mut high = chars.len();
        while low < high {
            let mid = (low + high).div_ceil(2);
            let mut candidate: String = chars[..mid].iter().collect();
            candidate.push('…');
            if self.measure_line(&candidate, size, weight).x <= max_width {
                low = mid;
            } else {
                high = mid - 1;
            }
        }
        let mut out: String = chars[..low].iter().collect();
        out.push('…');
        out
    }

    /// 先按 `rect.width()` 对单行文本做省略截断，再在 `rect` 内对齐排版并光栅化。
    pub fn shape_line_ellipsized(
        &mut self,
        text: &str,
        rect: Rect,
        size: f32,
        weight: u16,
        align_x: AlignX,
        align_y: AlignY,
    ) -> Vec<GlyphQuad> {
        let fitted = self.ellipsize_line(text, size, weight, rect.width());
        if fitted.is_empty() {
            return Vec::new();
        }
        self.shape_line(&fitted, rect, size, weight, align_x, align_y)
    }

    /// 在 `rect` 内对齐排版并按物理缩放因子光栅化单行文本（返回逻辑像素坐标系的 [`GlyphQuad`]）。
    pub fn shape_line(
        &mut self,
        text: &str,
        rect: Rect,
        size: f32,
        weight: u16,
        align_x: AlignX,
        align_y: AlignY,
    ) -> Vec<GlyphQuad> {
        self.shape_line_styled(text, rect, size, weight, None, align_x, align_y)
    }

    /// 在 `rect` 内按等宽字体对齐排版并光栅化单行文本（供行号槽、十六进制列等对齐场景使用）。
    pub fn shape_line_monospace(
        &mut self,
        text: &str,
        rect: Rect,
        size: f32,
        weight: u16,
        align_x: AlignX,
        align_y: AlignY,
    ) -> Vec<GlyphQuad> {
        self.shape_line_styled(
            text,
            rect,
            size,
            weight,
            Some("monospace"),
            align_x,
            align_y,
        )
    }

    /// 与 [`Self::shape_line`] 相同，但允许显式指定字体族（例如 WinUI 的
    /// 「Segoe UI Variable Text」光学尺寸）。
    #[allow(clippy::too_many_arguments)]
    pub fn shape_line_styled(
        &mut self,
        text: &str,
        rect: Rect,
        size: f32,
        weight: u16,
        family: Option<&str>,
        align_x: AlignX,
        align_y: AlignY,
    ) -> Vec<GlyphQuad> {
        if text.is_empty() || rect.width() <= 0.0 || rect.height() <= 0.0 {
            return Vec::new();
        }
        let scale = self.effective_raster_scale();
        let mut style = unbound_text::TextStyle::sized(size * scale);
        style.weight = weight;
        style.family = family.map(str::to_owned);
        let shaped = match self.engine.shape_laid_out(text, &style) {
            Some(shaped) => shaped,
            None => self.engine.shape(text, &style),
        };
        // XAML 的 `TextBlock` 在测量时把文本宽度向上取整到整像素，其
        // ContentPresenter 再按该期望宽度居中；直接用浮点宽度会让居中
        // 起点系统地偏右零点几像素。
        let logical_w = (shaped.width / scale).ceil();
        let logical_h = (shaped.height / scale).max(size);
        let x = match align_x {
            AlignX::Left => rect.origin.x,
            AlignX::Center => {
                let center_x = rect.origin.x + ((rect.width() - logical_w) * 0.5).max(0.0);
                (center_x * scale).round() / scale
            }
            AlignX::Right => (rect.max().x - logical_w).max(rect.origin.x),
        };
        let y = match align_y {
            AlignY::Top => rect.origin.y,
            // WinUI 的 ContentPresenter 以字体自然行高居中，而本引擎按
            // `font_size * 1.4` 的行盒居中，偏差随字号线性放大（14px 约 1.5–2px，
            // 20px 约 3px，28px 约 4px）；符号字体无顶部 internalLeading 虚高，
            // 保持固定 1px 偏移。
            AlignY::Middle => {
                let is_symbol = family.is_some_and(|f| {
                    f.eq_ignore_ascii_case("Segoe Fluent Icons")
                        || f.eq_ignore_ascii_case("Segoe MDL2 Assets")
                });
                let bias = if is_symbol {
                    0.0
                } else {
                    (size * 0.14 - 1.0).max(0.0)
                };
                rect.origin.y + ((rect.height() - logical_h) * 0.5).max(0.0) - bias
            }
            AlignY::Bottom => (rect.max().y - logical_h).max(rect.origin.y),
        };
        let mut quads = self.cache.quads_for(
            self.engine,
            &shaped,
            Vec2::new(x * scale, y * scale),
            weight,
            false,
        );
        if (scale - 1.0).abs() > 1e-6 {
            for quad in &mut quads {
                quad.rect.origin.x /= scale;
                quad.rect.origin.y /= scale;
                quad.rect.size.x /= scale;
                quad.rect.size.y /= scale;
            }
        }
        quads
    }

    /// Measure a single rich text line with styled [`unbound_text::TextSpan`] runs (in logical pixels).
    pub fn measure_rich_line(
        &mut self,
        text: &str,
        base: &unbound_text::TextStyle,
        spans: &[unbound_text::TextSpan],
    ) -> Vec2 {
        self.measure_rich_line_wrapped(text, base, spans, None)
    }

    /// 测量支持可选 `max_width`（逻辑像素）自动换行的富文本尺寸（返回逻辑像素宽高）。
    pub fn measure_rich_line_wrapped(
        &mut self,
        text: &str,
        base: &unbound_text::TextStyle,
        spans: &[unbound_text::TextSpan],
        max_width: Option<f32>,
    ) -> Vec2 {
        let min_h = base.font_size.max(1.0) * 1.35;
        if text.is_empty() {
            return Vec2::new(0.0, min_h);
        }
        let scale = self.effective_raster_scale();
        let mut scaled_base = base.clone();
        scaled_base.font_size *= scale;
        if scaled_base.line_height > 0.0 {
            scaled_base.line_height *= scale;
        }
        let scaled_spans: Vec<unbound_text::TextSpan> = spans
            .iter()
            .cloned()
            .map(|mut span| {
                span.style.font_size *= scale;
                if span.style.line_height > 0.0 {
                    span.style.line_height *= scale;
                }
                span
            })
            .collect();
        let scaled_max_width = max_width
            .filter(|w| w.is_finite() && *w > 0.0)
            .map(|w| w * scale);
        let shaped = shape_rich_cached(
            self.engine,
            text,
            &scaled_base,
            &scaled_spans,
            scaled_max_width,
        );
        Vec2::new(shaped.width / scale, (shaped.height / scale).max(min_h))
    }

    /// 将 [`crate::rich_text_line::RichTextLineDesc`] 塑形并光栅化为按片段着色的字形与装饰矩形。
    pub fn shape_rich_line(
        &mut self,
        desc: &crate::rich_text_line::RichTextLineDesc,
    ) -> (
        Vec<crate::rich_text_line::ColoredGlyphQuad>,
        Vec<crate::rich_text_line::SpanDecoration>,
    ) {
        let (quads, decs, _) = self.shape_rich_line_with_shaped(desc);
        (quads, decs)
    }

    /// 与 [`Self::shape_rich_line`] 相同，额外返回底层 [`unbound_text::ShapedText`] 供编辑器覆盖层精确查表。
    pub(crate) fn shape_rich_line_with_shaped(
        &mut self,
        desc: &crate::rich_text_line::RichTextLineDesc,
    ) -> (
        Vec<crate::rich_text_line::ColoredGlyphQuad>,
        Vec<crate::rich_text_line::SpanDecoration>,
        Option<std::sync::Arc<unbound_text::ShapedText>>,
    ) {
        if desc.text.is_empty() || desc.rect.width() <= 0.0 || desc.rect.height() <= 0.0 {
            return (Vec::new(), Vec::new(), None);
        }
        let scale = self.effective_raster_scale();
        let effective_base = desc.effective_base_style();
        let effective_spans = desc.effective_spans();

        let mut scaled_base = effective_base.clone();
        scaled_base.font_size *= scale;
        if scaled_base.line_height > 0.0 {
            scaled_base.line_height *= scale;
        }
        let scaled_spans: Vec<unbound_text::TextSpan> = effective_spans
            .iter()
            .cloned()
            .map(|mut span| {
                span.style.font_size *= scale;
                if span.style.line_height > 0.0 {
                    span.style.line_height *= scale;
                }
                span
            })
            .collect();

        let scaled_max_width = desc.effective_max_width().map(|w| w * scale);
        let shaped = shape_rich_cached(
            self.engine,
            &desc.text,
            &scaled_base,
            &scaled_spans,
            scaled_max_width,
        );
        let logical_w = (shaped.width / scale).ceil();
        let logical_h = (shaped.height / scale).max(effective_base.font_size);
        let x = match desc.align_x {
            AlignX::Left => desc.rect.origin.x,
            AlignX::Center => {
                let center_x =
                    desc.rect.origin.x + ((desc.rect.width() - logical_w) * 0.5).max(0.0);
                (center_x * scale).round() / scale
            }
            AlignX::Right => (desc.rect.max().x - logical_w).max(desc.rect.origin.x),
        };
        let y = match desc.align_y {
            AlignY::Top => desc.rect.origin.y,
            AlignY::Middle => {
                desc.rect.origin.y + ((desc.rect.height() - logical_h) * 0.5).max(0.0) - 1.0
            }
            AlignY::Bottom => (desc.rect.max().y - logical_h).max(desc.rect.origin.y),
        };

        let mut clustered = self.cache.quads_for_spans(
            self.engine,
            &shaped,
            &scaled_spans,
            Vec2::new(x * scale, y * scale),
            scaled_base.weight,
            scaled_base.italic,
        );
        if (scale - 1.0).abs() > 1e-6 {
            for (_, quad) in &mut clustered {
                quad.rect.origin.x /= scale;
                quad.rect.origin.y /= scale;
                quad.rect.size.x /= scale;
                quad.rect.size.y /= scale;
            }
        }

        let colored_quads = desc.resolve_colored_quads(&clustered);
        let mut decorations = Vec::new();
        let line_h_phys = shaped.line_height.max(scaled_base.font_size).max(1.0);
        let line_h_logical = (line_h_phys / scale).max(effective_base.font_size);
        let is_multiline = shaped.line_count > 1;
        for span in &desc.spans {
            if span.background.is_none() && !span.underline && !span.strikethrough {
                continue;
            }
            if !is_multiline {
                let mut min_x = f32::INFINITY;
                let mut max_x = f32::NEG_INFINITY;
                for g in &shaped.glyphs {
                    if span.range.contains(&(g.cluster as usize)) {
                        let gx = x + g.x / scale;
                        let gw = (g.w / scale).max(0.0);
                        min_x = min_x.min(gx);
                        max_x = max_x.max(gx + gw);
                    }
                }
                if !min_x.is_finite() || max_x <= min_x {
                    continue;
                }
                if let Some(bg) = span.background {
                    decorations.push(crate::rich_text_line::SpanDecoration {
                        rect: Rect::new(min_x, y, max_x - min_x, logical_h),
                        color: bg,
                    });
                }
                if span.underline {
                    decorations.push(crate::rich_text_line::SpanDecoration {
                        rect: Rect::new(min_x, y + logical_h - 1.0, max_x - min_x, 1.0),
                        color: span.color,
                    });
                }
                if span.strikethrough {
                    decorations.push(crate::rich_text_line::SpanDecoration {
                        rect: Rect::new(min_x, y + logical_h * 0.52, max_x - min_x, 1.0),
                        color: span.color,
                    });
                }
            } else {
                // 多行折行态：按物理行索引拆分为逐行装饰条带，避免跨行 span 拉出整段大矩形。
                let mut line_bounds: Vec<(usize, f32, f32)> = Vec::new();
                for g in &shaped.glyphs {
                    if !span.range.contains(&(g.cluster as usize)) {
                        continue;
                    }
                    let line_idx = ((g.y / line_h_phys).floor().max(0.0)) as usize;
                    let gx = x + g.x / scale;
                    let gw = (g.w / scale).max(0.0);
                    if let Some(slot) = line_bounds.iter_mut().find(|(idx, _, _)| *idx == line_idx)
                    {
                        slot.1 = slot.1.min(gx);
                        slot.2 = slot.2.max(gx + gw);
                    } else {
                        line_bounds.push((line_idx, gx, gx + gw));
                    }
                }
                for (line_idx, min_x, max_x) in line_bounds {
                    if !min_x.is_finite() || max_x <= min_x {
                        continue;
                    }
                    let line_y = y + line_idx as f32 * line_h_logical;
                    if let Some(bg) = span.background {
                        decorations.push(crate::rich_text_line::SpanDecoration {
                            rect: Rect::new(min_x, line_y, max_x - min_x, line_h_logical),
                            color: bg,
                        });
                    }
                    if span.underline {
                        decorations.push(crate::rich_text_line::SpanDecoration {
                            rect: Rect::new(
                                min_x,
                                line_y + line_h_logical - 1.0,
                                max_x - min_x,
                                1.0,
                            ),
                            color: span.color,
                        });
                    }
                    if span.strikethrough {
                        decorations.push(crate::rich_text_line::SpanDecoration {
                            rect: Rect::new(
                                min_x,
                                line_y + line_h_logical * 0.52,
                                max_x - min_x,
                                1.0,
                            ),
                            color: span.color,
                        });
                    }
                }
            }
        }

        (colored_quads, decorations, Some(shaped))
    }

    /// 返回当前平台与策略下解析出的可用符号字体族名称；不可用或被禁用时返回 `None`。
    #[must_use]
    pub fn symbol_font_family(&self) -> Option<&str> {
        self.engine.symbol_font_family()
    }

    /// 当前上下文是否存在可用的系统符号字体。
    #[must_use]
    pub fn has_symbol_font(&self) -> bool {
        self.engine.has_symbol_font()
    }

    /// 使用平台可用符号字体在 `rect` 内精确居中塑形并光栅化单个符号字形。
    ///
    /// - 当 `glyph` 为空、`size`/`rect` 尺寸非正或符号字体不可用（含测试禁用）时返回 `None`，
    ///   由调用方回退到 [`unbound_icons::FluentIcon`] 解析统一矢量图标；
    /// - 以 `line_height == font_size` 结合 [`unbound_text::TextEngine::measure`] 居中，
    ///   避免正文 `AlignY::Middle` 的 `-1.0` 行盒偏移影响符号垂直居中。
    pub fn shape_symbol_glyph(
        &mut self,
        glyph: &str,
        rect: Rect,
        size: f32,
    ) -> Option<Vec<GlyphQuad>> {
        if glyph.is_empty()
            || !size.is_finite()
            || size <= 0.0
            || rect.width() <= 0.0
            || rect.height() <= 0.0
        {
            return None;
        }
        let family = self.engine.symbol_font_family()?.to_owned();
        let scale = self.effective_raster_scale();
        let scaled_size = size * scale;
        let style = unbound_text::TextStyle {
            font_size: scaled_size,
            line_height: scaled_size,
            weight: 400,
            family: Some(family),
            ..unbound_text::TextStyle::default()
        };
        let measured = self.engine.measure(glyph, &style);
        let width = measured.x / scale;
        let height = (measured.y / scale).max(size);
        let origin = Vec2::new(
            ((rect.center().x - width * 0.5) * scale).round() / scale,
            ((rect.center().y - height * 0.5) * scale).round() / scale,
        );
        let shaped = match self.engine.shape_laid_out(glyph, &style) {
            Some(shaped) => shaped,
            None => self.engine.shape(glyph, &style),
        };
        let mut quads = self.cache.quads_for(
            self.engine,
            &shaped,
            Vec2::new(origin.x * scale, origin.y * scale),
            400,
            false,
        );
        if (scale - 1.0).abs() > 1e-6 {
            for quad in &mut quads {
                quad.rect.origin.x /= scale;
                quad.rect.origin.y /= scale;
                quad.rect.size.x /= scale;
                quad.rect.size.y /= scale;
            }
        }
        if quads.is_empty() { None } else { Some(quads) }
    }
}

/// 在冒泡到应用程序前提供给 [`UiWidget::reduce`] 的高层输入事件。
#[derive(Clone, Debug, PartialEq)]
pub enum WidgetInputEvent {
    /// 指针按键在屏幕坐标 `pos` 按下（附带 `button`、`click_count` 与 `shift` 修饰键状态）。
    PointerDown {
        /// 屏幕空间指针位置。
        pos: Vec2,
        /// 触发按下的鼠标按键。
        button: unbound_input::PointerButton,
        /// 连击次数（`1`、`2`、`3`）。
        click_count: u8,
        /// 按下时是否按住 Shift 键（用于选区扩展）。
        shift: bool,
    },
    /// 指针移动至屏幕坐标 `pos`（悬停追踪，未按下按键）。
    PointerMove {
        /// 屏幕空间指针位置。
        pos: Vec2,
    },
    /// 指针拖拽至屏幕坐标 `pos`。
    PointerDrag {
        /// 屏幕空间指针位置。
        pos: Vec2,
    },
    /// 指针在屏幕坐标 `pos` 释放。
    PointerUp {
        /// 屏幕空间指针位置。
        pos: Vec2,
        /// 释放的鼠标按键。
        button: unbound_input::PointerButton,
    },
    /// 指针捕获被系统或运行时取消（如 `WM_CAPTURECHANGED`、窗口失焦或主动取消拖拽）。
    PointerCancel,
    /// 鼠标滚轮增量。
    Wheel {
        /// 滚动增量。
        delta: Vec2,
    },
    /// 提交的文本 / 字符输入。
    TextInput(String),
    /// 输入法预编辑更新（替换组合区间）。
    ImePreedit {
        /// 组合文本。
        text: String,
        /// 组合文本内的光标字节偏移。
        cursor: Option<usize>,
    },
    /// 输入法提交。
    ImeCommit(String),
    /// 取消输入法组合。
    ImeCancel,
    /// 聚焦时按下的组合键。
    KeyDown(unbound_input::KeyChord),
    /// 聚焦时释放的组合键。
    KeyUp(unbound_input::KeyChord),
    /// 剪贴板粘贴文本（由宿主读取系统剪贴板后派发）。
    Paste(String),
    /// 由统一快捷键管线命中并优先路由至聚焦控件的语义命令（ADR-0119）。
    ///
    /// 未处理该变体的控件默认忽略并返回未消费状态，由运行时自动回落至 Step 3 原始 `KeyDown`
    /// 与 Step 5 应用级 `AppEvent::Command`。
    Command {
        /// 命中的稳定语义命令标识。
        id: unbound_input::CommandId,
        /// 触发该命令的快捷键阶段。
        phase: unbound_input::TriggerPhase,
    },
}

/// 声明式控件按时间步进后的状态变更与保活结果（ADR-0107）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct WidgetTickOutcome {
    /// 本次步进是否改变了视觉绘制结果（需重绘）。
    pub repaint: bool,
    /// 本次步进是否改变了固有尺寸或几何布局（需重排）。
    pub relayout: bool,
    /// 控件是否仍需在后续帧继续接收 `tick` 步进。
    pub keep_animating: bool,
}

impl WidgetTickOutcome {
    /// 无变更且无需后续动画保活的静止结果。
    pub const IDLE: Self = Self {
        repaint: false,
        relayout: false,
        keep_animating: false,
    };

    /// 仅触发一次重绘并结束保活（如 `reduced_motion` 切回静止帧）。
    #[must_use]
    pub const fn repaint_once() -> Self {
        Self {
            repaint: true,
            relayout: false,
            keep_animating: false,
        }
    }

    /// 触发纯绘制刷新并继续在后续帧保活推进。
    #[must_use]
    pub const fn repaint_and_continue() -> Self {
        Self {
            repaint: true,
            relayout: false,
            keep_animating: true,
        }
    }

    /// 触发重排重绘并继续在后续帧保活推进。
    #[must_use]
    pub const fn relayout_and_continue() -> Self {
        Self {
            repaint: true,
            relayout: true,
            keep_animating: true,
        }
    }

    /// 本次步进是否产生了视觉或布局变更。
    #[must_use]
    pub const fn is_dirty(self) -> bool {
        self.repaint || self.relayout
    }
}

/// 指针与键盘交互共享的轻量修饰键状态快照（ADR-0141）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct PointerModifiers {
    /// Shift 键是否按下。
    pub shift: bool,
    /// Ctrl 键是否按下。
    pub ctrl: bool,
    /// Alt 键是否按下。
    pub alt: bool,
    /// Meta（Win / Command）键是否按下。
    pub meta: bool,
}

impl PointerModifiers {
    /// 无修饰键按下的常量快照。
    pub const NONE: Self = Self {
        shift: false,
        ctrl: false,
        alt: false,
        meta: false,
    };

    /// 判断当前是否没有任何修饰键按下。
    #[must_use]
    pub const fn is_empty(self) -> bool {
        !self.shift && !self.ctrl && !self.alt && !self.meta
    }
}

/// 传递给 [`UiWidget::reduce`] 的只读路由与输入上下文。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WidgetReduceCtx {
    /// 当前挂载宿主控件的稳定键。
    pub host_key: u64,
    /// 若事件源于复合控件内部子焦点或子热区，则携带该子节点的稳定键。
    pub active_sub_key: Option<u64>,
    /// 当前键盘事件是否属于操作系统按键连发（`repeat`）。
    pub is_key_repeat: bool,
    /// 当前事件的单调时间戳（毫秒），供重排守卫等时钟驱动状态机消费。
    pub now_ms: u64,
    /// 当前事件派发时的全局修饰键状态（由运行时从 `current_modifiers` 注入，惠及全部指针与命令事件）。
    pub modifiers: PointerModifiers,
}

impl WidgetReduceCtx {
    /// 构造仅指定宿主控件键的上下文。
    #[must_use]
    pub const fn new(host_key: u64) -> Self {
        Self {
            host_key,
            active_sub_key: None,
            is_key_repeat: false,
            now_ms: 0,
            modifiers: PointerModifiers::NONE,
        }
    }

    /// 指定当前命中的复合控件子键。
    #[must_use]
    pub const fn with_sub_key(mut self, sub_key: Option<u64>) -> Self {
        self.active_sub_key = sub_key;
        self
    }

    /// 标记当前按键事件是否为系统连发。
    #[must_use]
    pub const fn with_key_repeat(mut self, is_key_repeat: bool) -> Self {
        self.is_key_repeat = is_key_repeat;
        self
    }

    /// 指定当前事件的单调时间戳（毫秒）。
    #[must_use]
    pub const fn with_now_ms(mut self, now_ms: u64) -> Self {
        self.now_ms = now_ms;
        self
    }

    /// 注入当前事件派发时的全局修饰键快照。
    #[must_use]
    pub const fn with_modifiers(mut self, modifiers: PointerModifiers) -> Self {
        self.modifiers = modifiers;
        self
    }
}

/// 控件在 [`UiWidget::reduce`] 中产出的单向语义意图，供运行时同源桥接业务绑定或标准事件。
#[derive(Clone, Debug, PartialEq)]
pub enum WidgetIntent {
    /// 离散激活意图（可选携带复合控件内部被激活的子键）。
    Activate {
        /// 被激活的子控件键；`None` 表示宿主控件本身。
        sub_key: Option<u64>,
    },
    /// 离散索引选择变更（如 `Select`、`Segmented`、`Pivot`、`Tabs`、`RadioButtons`）。
    SelectIndex(usize),
    /// 布尔开关或勾选状态切换（如 `Checkbox`、`Switch`、`ToggleButton`）。
    Toggle(bool),
    /// 连续数值变更（如 `Slider`、`NumberInput`）。
    ValueChanged(f32),
    /// 折叠或展开状态变更（如 `SettingsExpander`、`Expander`）。
    Expanded(bool),
    /// 控件通过统一命令系统请求将文本写入系统剪贴板（如 `TEXT_COPY` / `TEXT_CUT`）。
    ClipboardCopy(String),
}

/// [`UiWidget::reduce`] 的归约结果，统一表达事件消费状态、手势强吸收语义与可选语义意图。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WidgetReduceOutcome {
    /// 当前控件是否消费了该输入事件（为 `true` 时阻止后续默认激活或冒泡）。
    pub consumed: bool,
    /// 当前控件是否以自闭环方式强吸收本次指针手势（为 `true` 时运行时跳过 `app.reduce`
    /// 并拦截同次手势后续 `Drag`/`PointerUp`/`Click`/`DoubleClick`）。
    pub absorb_gesture: bool,
    /// 控件产出的可选单向语义意图。
    pub intent: Option<WidgetIntent>,
}

impl WidgetReduceOutcome {
    /// 表示事件已消费且无额外语义意图（观测态消费，`absorb_gesture == false`）。
    #[must_use]
    pub const fn consumed() -> Self {
        Self {
            consumed: true,
            absorb_gesture: false,
            intent: None,
        }
    }

    /// 表示事件已由控件自闭环强吸收，阻止本次指针手势穿透至宿主 `app.reduce`。
    #[must_use]
    pub const fn absorbed() -> Self {
        Self {
            consumed: true,
            absorb_gesture: true,
            intent: None,
        }
    }

    /// 表示事件未被消费且无语义意图。
    #[must_use]
    pub const fn ignored() -> Self {
        Self {
            consumed: false,
            absorb_gesture: false,
            intent: None,
        }
    }

    /// 表示事件已消费并附带指定语义意图（保持 `absorb_gesture == false`）。
    #[must_use]
    pub const fn with_intent(intent: WidgetIntent) -> Self {
        Self {
            consumed: true,
            absorb_gesture: false,
            intent: Some(intent),
        }
    }

    /// 按既有布尔消费语义构造结果（`true` 对应观测态已消费、`false` 对应忽略）。
    #[must_use]
    pub const fn from_consumed(consumed: bool) -> Self {
        Self {
            consumed,
            absorb_gesture: false,
            intent: None,
        }
    }
}

/// 统一的声明式控件契约，涵盖自动布局测量、文本排版、状态归约、时间步进与图元发射。
pub trait UiWidget: Clone + core::fmt::Debug + Send + Sync + 'static {
    /// 存储在 `WidgetStateStore` 中的持久化控件状态。
    type State: Default + Send + Sync + 'static;

    /// 首次挂载控件键时构造初始状态。
    fn initial_state(&self) -> Self::State {
        Self::State::default()
    }

    /// 当控件键已存在于状态池中时，将外部描述符的最新受控值同步进局部状态。
    fn sync_state(&self, _state: &mut Self::State) {}

    /// 使用 `text_ctx` 进行真实字体测量，计算控件的自然（固有）尺寸。
    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2;

    /// 声明该控件是否接受指定鼠标按键的 `PointerDown` / `PointerUp` / `PointerDrag` 输入。
    ///
    /// 常规挂载控件默认仅响应 `PointerButton::Left`（非左键默认隔离，ADR-0087）；
    /// 需要显式处理中键、右键或侧键的控件可覆写此方法声明接管。
    fn accepts_pointer_button(&self, button: unbound_input::PointerButton) -> bool {
        button == unbound_input::PointerButton::Left
    }

    /// 声明该控件在指针按下捕获期间是否属于直接操纵/拖拽型交互控件（如滑块、进度条、
    /// 分栏拖拽条、取色器、数值拖动、文本选区、可重排容器等）。
    ///
    /// 返回 `true` 时，运行时在其持有指针捕获期间将屏蔽鼠标长按（`TriggerPhase::Hold`）
    /// 与鼠标拖拽（`TriggerPhase::Drag`）快捷键抢占，防止拖住或按住不动时捕获被意外取消。
    fn claims_pointer_drag(&self) -> bool {
        false
    }

    /// 在持久化状态上归约控件级输入事件，返回消费状态与可选语义意图。
    fn reduce(
        &self,
        _state: &mut Self::State,
        _rect: Rect,
        _event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        WidgetReduceOutcome::ignored()
    }

    /// 按时间步长 `dt`（秒）与全局动效策略推进控件内部动画状态（默认空实现，保持零破坏）。
    ///
    /// 运行时在挂载探测阶段可能传入 `dt == 0.0` 查询 `keep_animating` 活跃性，
    /// 此时不应修改相位但应如实返回是否需要持续保活。
    fn tick(
        &self,
        _state: &mut Self::State,
        _dt: f32,
        _policy: unbound_anim::MotionPolicy,
    ) -> WidgetTickOutcome {
        WidgetTickOutcome::IDLE
    }

    /// 声明该控件在当前配置下是否满足 CPU Tier 2 原语槽位直写契约（ADR-0107）。
    ///
    /// 仅当控件满足「恒定图元数 + 恒定载荷数 + 纯视觉自驱推进（无布局/浮层/热区结构变化）」时返回 `true`。
    fn supports_tier2_direct_patch(&self) -> bool {
        false
    }

    /// 返回本帧声明式 FLIP 布局过渡快照（非集合/表格/树/搜索控件默认返回 `None`）。
    fn layout_transition_snapshot(
        &self,
        _rect: Rect,
        _state: &Self::State,
    ) -> Option<crate::layout_transition::WidgetLayoutTransitionSnapshot> {
        None
    }

    /// 将已布局的图元、载荷、命中区域与无障碍节点发射到 `rect` 中。
    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput;
}

// ============================================================================
// 无 Rect 构造函数与无前缀构建方法
// ============================================================================

impl ButtonDesc {
    /// 创建带 `label` 的无 Rect 按钮描述符（默认无重阴影、6px 圆角、13px 字号）。
    #[must_use]
    pub fn label(label: impl Into<String>) -> Self {
        Self::new(Rect::ZERO, label)
            .with_shadow(0.0)
            .with_radius(6.0)
            .with_font_size(13.0)
    }

    /// 设置按钮视觉变体。
    #[must_use]
    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    /// 设置按钮标准尺寸。
    #[must_use]
    pub fn size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }

    /// 设置加载指示器状态。
    #[must_use]
    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    /// 设置原生矢量图标（[`unbound_icons::FluentIcon`]）。
    #[must_use]
    pub fn shell_icon(self, icon: unbound_icons::FluentIcon) -> Self {
        self.with_widget_icon(crate::shell::WidgetIcon::fluent(icon))
    }
}

impl CheckboxDesc {
    /// 创建带 `label` 与 `checked` 状态的无 Rect 复选框。
    #[must_use]
    pub fn labeled(label: impl Into<String>, checked: bool) -> Self {
        Self::new(Rect::ZERO, label).with_checked(checked)
    }

    /// 设置选中状态。
    #[must_use]
    pub fn checked(self, checked: bool) -> Self {
        self.with_checked(checked)
    }

    /// 设置三态勾选位置。
    #[must_use]
    pub fn state(self, state: CheckState) -> Self {
        self.with_state(state)
    }
}

impl SwitchDesc {
    /// 创建 `on` 状态的无 Rect 开关（默认无可见文本标签，避免占位字样挤压设置行）。
    #[must_use]
    pub fn on(on: bool) -> Self {
        Self::new(Rect::ZERO, "").with_on(on)
    }

    /// 创建带标签与 `on` 状态的无 Rect 开关。
    #[must_use]
    pub fn labeled(label: impl Into<String>, on: bool) -> Self {
        Self::new(Rect::ZERO, label).with_on(on)
    }
}

impl SliderDesc {
    /// 创建带 `min`、`max` 与初始 `value` 的无 Rect 滑块。
    #[must_use]
    pub fn range(min: f32, max: f32, value: f32) -> Self {
        Self::new(Rect::ZERO, "Slider", value, min, max)
    }

    /// 设置无障碍标签。
    #[must_use]
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// 设置量化步长。
    #[must_use]
    pub fn step(self, step: f32) -> Self {
        self.with_step(step)
    }

    /// 设置滑块方向。
    #[must_use]
    pub fn orientation(self, orientation: Orientation) -> Self {
        self.with_orientation(orientation)
    }
}

impl TextInputDesc {
    /// 创建以 `initial_text` 初始化的无 Rect 文本输入框。
    ///
    /// 当 `initial_text` 非空时作为显式受控值同步到缓冲区；传空串时保持非受控空输入框，
    /// 允许用户自由键入而不会被每帧清空。
    #[must_use]
    pub fn text(initial_text: impl Into<String>) -> Self {
        let text = initial_text.into();
        let mut desc = Self::new(Rect::ZERO);
        if !text.is_empty() {
            desc.controlled_value = Some(text);
        }
        desc
    }

    /// 设置占位文本。
    #[must_use]
    pub fn placeholder(self, placeholder: impl Into<String>) -> Self {
        self.with_placeholder(placeholder)
    }

    /// 设置无障碍标签（永不写入文本缓冲区）。
    #[deprecated(note = "use with_accessible_name() for accessibility labels")]
    #[must_use]
    pub fn label(self, label: impl Into<String>) -> Self {
        self.with_accessible_name(label)
    }

    /// 设置文本水平对齐方式（例如窄页码输入框使用 [`AlignX::Center`]）。
    #[must_use]
    pub const fn text_align(self, align: AlignX) -> Self {
        self.with_text_align(align)
    }
}

impl SelectDesc {
    /// 创建带 `options` 的无 Rect 下拉选择框。
    #[must_use]
    pub fn options(options: impl IntoIterator<Item = impl AsRef<str>>) -> Self {
        Self::new(
            Rect::ZERO,
            options
                .into_iter()
                .map(|s| s.as_ref().to_string())
                .collect(),
        )
    }

    /// 设置占位文本。
    #[must_use]
    pub fn placeholder(self, placeholder: impl Into<String>) -> Self {
        self.with_placeholder(placeholder)
    }

    /// 预选指定索引的选项。
    #[must_use]
    pub fn selected(mut self, index: usize) -> Self {
        self.initial_selection = Some(index);
        self
    }
}

impl TableDesc {
    /// 创建带 `columns` 的无 Rect 表格。
    #[must_use]
    pub fn columns(columns: Vec<ColumnSpec>) -> Self {
        Self::new(Rect::ZERO, columns)
    }
}

impl BadgeDesc {
    /// 创建带 `text` 的无 Rect 胶囊徽标。
    #[must_use]
    pub fn label(text: impl Into<String>) -> Self {
        Self::new(Rect::ZERO, text)
    }

    /// 切换为主强调色胶囊样式（`ACCENT` 底 + `ON_ACCENT` 文本）。
    #[must_use]
    pub fn primary(mut self) -> Self {
        self.variant = crate::badge::BadgeVariant::Primary;
        self
    }

    /// 切换为成功语义胶囊样式（`SUCCESS_SOFT` 底 + `SUCCESS` 文本）。
    #[must_use]
    pub fn success(mut self) -> Self {
        self.variant = crate::badge::BadgeVariant::Success;
        self
    }

    /// 切换为警告语义胶囊样式（`WARNING_SOFT` 底 + `WARNING` 文本）。
    #[must_use]
    pub fn warning(mut self) -> Self {
        self.variant = crate::badge::BadgeVariant::Warning;
        self
    }

    /// 切换为危险/错误语义胶囊样式（`ERROR_SOFT` 底 + `ERROR` 文本）。
    #[must_use]
    pub fn error(mut self) -> Self {
        self.variant = crate::badge::BadgeVariant::Error;
        self
    }

    /// 切换为中性语义胶囊样式（`SURFACE_SUNKEN` 底 + `TEXT_SECONDARY` 文本）。
    #[must_use]
    pub fn neutral(mut self) -> Self {
        self.variant = crate::badge::BadgeVariant::Neutral;
        self
    }

    /// 设置是否显示前置状态圆点。
    #[must_use]
    pub fn dot(mut self, enabled: bool) -> Self {
        self.dot = enabled;
        self
    }
}

impl AlertDesc {
    /// 创建带 `severity`、`title` 与 `message` 的无 Rect 行内提示横幅。
    #[must_use]
    pub fn message(
        severity: Severity,
        title: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self::new(Rect::ZERO, severity, title).with_message(message)
    }
}

impl ProgressDesc {
    /// 创建进度为 `value`（`0.0..=1.0`）的无 Rect 线性进度条。
    #[must_use]
    pub fn bar(value: f32) -> Self {
        Self::new(Rect::ZERO).value(value)
    }

    /// 创建进度为 `value`（`0.0..=1.0`）的无 Rect 环形进度条。
    #[must_use]
    pub fn ring(value: f32) -> Self {
        Self::circular(Rect::ZERO).value(value)
    }
}

impl DividerDesc {
    /// 创建无 Rect 水平分隔线。
    #[must_use]
    pub fn rule() -> Self {
        Self::horizontal(Rect::ZERO)
    }
}

// ============================================================================
// UiWidget 实现
// ============================================================================

impl UiWidget for ButtonDesc {
    type State = crate::spinner::SpinnerState;

    fn tick(
        &self,
        state: &mut Self::State,
        dt: f32,
        policy: unbound_anim::MotionPolicy,
    ) -> WidgetTickOutcome {
        if !self.loading {
            return WidgetTickOutcome::IDLE;
        }
        state.tick(dt, policy)
    }

    fn supports_tier2_direct_patch(&self) -> bool {
        self.loading
    }

    fn reduce(
        &self,
        _state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            // 按下按钮即吞掉事件：按钮是离散交互控件，按压绝不能再冒泡给祖先。
            // 例如标题栏里的按钮若不吞掉按压，就会冒泡到标题栏根容器，连带拖走整个窗口。
            matches!(event, WidgetInputEvent::PointerDown { .. })
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let measured = text_ctx.measure_line(&self.label, self.font_size, 400);
        // WinUI `ButtonPadding = 11,5,11,6`：标准按钮的文本区两侧各让出 11px；
        // 纯图标按钮（无文案且无下拉箭头）采用 16px 紧凑水平内边距以支持 32–38px 方正热区。
        let pure_icon =
            self.variant == ButtonVariant::Icon && self.label.is_empty() && !self.dropdown_chevron;
        let pad_x = if pure_icon {
            16.0
        } else if self.left_align {
            20.0
        } else if self.size == ButtonSize::Sm {
            18.0
        } else {
            crate::button::BUTTON_PADDING.0 + crate::button::BUTTON_PADDING.2
        };
        let min_w = if self.label.chars().count() <= 2 {
            26.0
        } else if self.size == ButtonSize::Sm {
            42.0
        } else {
            56.0
        };
        let has_widget_icon = self.effective_widget_icon() != crate::shell::WidgetIcon::None;
        let icon_size = self.effective_icon_size();
        let icon_extra = if has_widget_icon {
            let slot = icon_size.max(crate::button::BUTTON_LOADING_SIZE);
            if self.label.is_empty() {
                slot
            } else {
                slot + crate::button::BUTTON_CONTENT_GAP
            }
        } else if self.reserve_loading_slot {
            if self.label.is_empty() {
                crate::button::BUTTON_LOADING_SIZE
            } else {
                crate::button::BUTTON_LOADING_SIZE + crate::button::BUTTON_CONTENT_GAP
            }
        } else {
            0.0
        };
        let chevron_extra = if self.dropdown_chevron {
            if self.label.is_empty() && !has_widget_icon {
                crate::button::BUTTON_DROPDOWN_CHEVRON_SIZE
            } else {
                crate::button::BUTTON_DROPDOWN_CHEVRON_SIZE
                    + crate::button::BUTTON_DROPDOWN_CHEVRON_GAP
            }
        } else {
            0.0
        };
        let w = (measured.x + icon_extra + chevron_extra + pad_x)
            .max(self.rect.width())
            .max(min_w);
        let h = self.size.height().max(self.rect.height());
        Vec2::new(w, h)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        if desc.loading {
            desc.loading_phase = state.phase();
        }
        desc.centre_label =
            desc.effective_widget_icon() != crate::shell::WidgetIcon::None || desc.dropdown_chevron;
        let has_widget_icon = desc.effective_widget_icon() != crate::shell::WidgetIcon::None;
        let icon_extra = if has_widget_icon {
            desc.effective_icon_size()
                .max(crate::button::BUTTON_LOADING_SIZE)
                + crate::button::BUTTON_CONTENT_GAP
        } else if desc.reserve_loading_slot {
            crate::button::BUTTON_LOADING_SIZE + crate::button::BUTTON_CONTENT_GAP
        } else {
            0.0
        };
        let chevron_extra = if desc.dropdown_chevron {
            crate::button::BUTTON_DROPDOWN_CHEVRON_SIZE + crate::button::BUTTON_DROPDOWN_CHEVRON_GAP
        } else {
            0.0
        };
        let (text_rect, align_x) = if desc.left_align {
            let inset_left = if desc.show_selection_indicator {
                desc.label_inset
                    .max(crate::selection_indicator::SELECTION_INDICATOR_MIN_TEXT_INSET)
            } else {
                desc.label_inset.max(0.0)
            };
            let avail_w = (rect.width() - inset_left - 6.0 - icon_extra - chevron_extra).max(0.0);
            (
                Rect::new(
                    rect.origin.x + inset_left,
                    rect.origin.y,
                    avail_w,
                    rect.height(),
                ),
                AlignX::Left,
            )
        } else {
            let pad_x = if desc.label.chars().count() <= 2 {
                4.0
            } else {
                8.0
            };
            let avail_w = (rect.width() - pad_x - icon_extra - chevron_extra).max(0.0);
            (
                Rect::new(
                    rect.origin.x + (rect.width() - avail_w) * 0.5,
                    rect.origin.y,
                    avail_w,
                    rect.height(),
                ),
                AlignX::Center,
            )
        };
        let mut glyphs = text_ctx.shape_line_ellipsized(
            &desc.label,
            text_rect,
            desc.font_size,
            400,
            align_x,
            AlignY::Middle,
        );
        emit_button(node, &desc, control, &mut glyphs)
    }
}

impl UiWidget for CheckboxDesc {
    type State = CheckState;

    fn initial_state(&self) -> Self::State {
        self.state
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        if self.label.trim().is_empty() {
            // 无标签纯勾选框按方框本身尺寸收缩，避免在窄列居中裁剪容器中被 120px 最小宽挤出可视区。
            let w = self.box_size.max(self.rect.width());
            let h = self.box_size.max(self.rect.height());
            return Vec2::new(w, h);
        }
        let measured = text_ctx.measure_line(&self.label, 14.0, 400);
        // WinUI：MinWidth 120、MinHeight 32、方框列 20 + 右边距 8。
        let w = (self.gap + measured.x + 8.0)
            .max(self.rect.width())
            .max(self.box_size)
            .max(crate::checkbox::CHECKBOX_MIN_WIDTH);
        let h = crate::checkbox::CHECKBOX_HEIGHT.max(self.rect.height());
        Vec2::new(w, h)
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            if self.disabled {
                return WidgetReduceOutcome::ignored();
            }
            if matches!(event, WidgetInputEvent::PointerDown { .. }) {
                *state = match *state {
                    CheckState::Checked => CheckState::Unchecked,
                    CheckState::Unchecked | CheckState::Indeterminate => CheckState::Checked,
                };
                return WidgetReduceOutcome::with_intent(WidgetIntent::Toggle(state.is_checked()));
            }
            false
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        mut control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        desc.state = *state;
        control.selected = desc.state.is_checked();
        let label_r = desc.label_rect();
        let mut glyphs = text_ctx.shape_line_ellipsized(
            &desc.label,
            label_r,
            14.0,
            400,
            AlignX::Left,
            AlignY::Middle,
        );
        // WinUI 复选框的标签行盒比标准 32px 行更高 1px：参考截图的墨迹顶端
        // 比按钮/输入框再高 1px，这里补齐剩余偏移。
        for quad in &mut glyphs {
            quad.rect.origin.y -= 1.0;
        }
        emit_checkbox(
            node,
            &desc,
            control,
            &[],
            &glyphs,
            CheckboxTokens::standard(),
        )
    }
}

impl UiWidget for SwitchDesc {
    type State = bool;

    fn initial_state(&self) -> Self::State {
        self.on
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let label_w = if self.has_visible_label() {
            text_ctx.measure_line(&self.label, 14.0, 400).x
        } else {
            0.0
        };
        let state_label_w = [self.on_label.as_deref(), self.off_label.as_deref()]
            .into_iter()
            .flatten()
            .filter(|s| !s.is_empty())
            .map(|s| text_ctx.measure_line(s, 14.0, 400).x)
            .fold(0.0_f32, f32::max);
        let (w, h) = match self.layout {
            // Header 排版：标签独占一行，轨道与可选状态文案在下一行左对齐（含左右 1px 抗锯齿安全留白）。
            SwitchLayout::Header => {
                let track_row_w = self.track_size.0
                    + crate::switch::SWITCH_TRACK_BLEED * 2.0
                    + if state_label_w > 0.0 {
                        SWITCH_LABEL_GAP + state_label_w
                    } else {
                        0.0
                    };
                (
                    label_w
                        .max(track_row_w)
                        .max(crate::switch::SWITCH_MIN_WIDTH)
                        .max(self.rect.width()),
                    (SWITCH_HEADER_LINE
                        + SWITCH_HEADER_GAP
                        + self.track_size.1
                        + crate::switch::SWITCH_HEADER_TAIL)
                        .max(self.rect.height()),
                )
            }
            // Row 排版：标签在左、可选状态文案紧邻轨道左侧（gap = 12px）；轨道含左右各 1px 抗锯齿留白（>= 42×22px 安全区）。
            SwitchLayout::Row => {
                let mut total_w = self.track_size.0 + crate::switch::SWITCH_TRACK_BLEED * 2.0;
                if state_label_w > 0.0 {
                    total_w += SWITCH_LABEL_GAP + state_label_w;
                }
                if label_w > 0.0 {
                    total_w += SWITCH_LABEL_GAP + label_w;
                }
                (
                    total_w.max(self.rect.width()),
                    (self.track_size.1 + crate::switch::SWITCH_TRACK_BLEED * 2.0)
                        .max(26.0)
                        .max(self.rect.height()),
                )
            }
        };
        Vec2::new(w, h)
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            if matches!(event, WidgetInputEvent::PointerDown { .. }) {
                *state = !*state;
                return WidgetReduceOutcome::with_intent(WidgetIntent::Toggle(*state));
            }
            false
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        mut control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        desc.on = *state;
        control.selected = desc.on;
        // Win11 设置行是「文字在左、可选状态文案在轨道左侧 12px、开关在右」；
        // WinUI 模板的 Header 排版则是「标题在上、开关在左下」。
        let state_text = desc.active_state_label().filter(|s| !s.is_empty());
        let show_visual_label = desc.has_visible_label();
        let mut glyphs = Vec::new();
        match desc.layout {
            SwitchLayout::Header => {
                if show_visual_label {
                    let label_r = Rect::new(
                        rect.origin.x,
                        rect.origin.y,
                        rect.width(),
                        SWITCH_HEADER_LINE,
                    );
                    glyphs.extend(text_ctx.shape_line_ellipsized(
                        &desc.label,
                        label_r,
                        14.0,
                        400,
                        AlignX::Left,
                        AlignY::Middle,
                    ));
                }
                if let Some(status) = state_text {
                    let track_r = desc.track_rect();
                    let status_x = track_r.max().x + SWITCH_LABEL_GAP;
                    let status_r = Rect::new(
                        status_x,
                        track_r.origin.y,
                        (rect.max().x - status_x).max(0.0),
                        track_r.height(),
                    );
                    glyphs.extend(text_ctx.shape_line_ellipsized(
                        status,
                        status_r,
                        14.0,
                        400,
                        AlignX::Left,
                        AlignY::Middle,
                    ));
                }
            }
            SwitchLayout::Row => {
                let track_left = desc.track_rect().origin.x;
                let state_right = track_left - SWITCH_LABEL_GAP;
                if let Some(status) = state_text {
                    let avail_w = (state_right - rect.origin.x).max(0.0);
                    let measured_status_w = text_ctx.measure_line(status, 14.0, 400).x.ceil();
                    if !show_visual_label {
                        let status_r =
                            Rect::new(rect.origin.x, rect.origin.y, avail_w, rect.height());
                        glyphs.extend(text_ctx.shape_line_ellipsized(
                            status,
                            status_r,
                            14.0,
                            400,
                            AlignX::Right,
                            AlignY::Middle,
                        ));
                    } else {
                        let status_w = measured_status_w.min(avail_w);
                        let status_x = state_right - status_w;
                        let label_w = (status_x - SWITCH_LABEL_GAP - rect.origin.x).max(0.0);
                        if label_w > 0.0 {
                            let label_r =
                                Rect::new(rect.origin.x, rect.origin.y, label_w, rect.height());
                            glyphs.extend(text_ctx.shape_line_ellipsized(
                                &desc.label,
                                label_r,
                                14.0,
                                400,
                                AlignX::Left,
                                AlignY::Middle,
                            ));
                        }
                        if status_w > 0.0 {
                            let status_r =
                                Rect::new(status_x, rect.origin.y, status_w, rect.height());
                            glyphs.extend(text_ctx.shape_line_ellipsized(
                                status,
                                status_r,
                                14.0,
                                400,
                                AlignX::Right,
                                AlignY::Middle,
                            ));
                        }
                    }
                } else if show_visual_label {
                    let label_r = Rect::new(
                        rect.origin.x,
                        rect.origin.y,
                        (state_right - rect.origin.x).max(0.0),
                        rect.height(),
                    );
                    glyphs.extend(text_ctx.shape_line_ellipsized(
                        &desc.label,
                        label_r,
                        14.0,
                        400,
                        AlignX::Left,
                        AlignY::Middle,
                    ));
                }
            }
        }
        emit_switch(node, &desc, control, &glyphs, SwitchTokens::standard())
    }
}

impl UiWidget for SliderDesc {
    type State = f32;

    fn claims_pointer_drag(&self) -> bool {
        true
    }

    fn initial_state(&self) -> Self::State {
        self.value
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let label_w = if self.label.is_empty() {
            0.0
        } else {
            text_ctx.measure_line(&self.label, 12.0, 400).x
        };
        match self.orientation {
            Orientation::Horizontal => {
                // 无标签滑块与按钮、输入框共享 32px 标准交互行高；
                // 非空标签滑块扩展至 44px（顶部 16px 标签区 + 4px 间距 + 底部 24px 轨道与拇指区），避免标签与拇指重叠。
                let min_height = if self.label.is_empty() {
                    unbound_theme::typography::geometry::INPUT_HEIGHT
                } else {
                    crate::slider::SLIDER_LABELED_HEIGHT
                };
                let width = if self.rect.width() > 0.0 {
                    self.rect.width()
                } else {
                    crate::slider::SLIDER_DEFAULT_LENGTH.max(label_w)
                };
                Vec2::new(width, self.rect.height().max(min_height))
            }
            Orientation::Vertical => {
                // 垂直滑块返回窄高固有尺寸；非空标签时额外在顶部叠加标签区高度。
                let min_width = unbound_theme::typography::geometry::INPUT_HEIGHT
                    .max(self.thumb_size)
                    .max(label_w);
                let min_height = if self.label.is_empty() {
                    crate::slider::SLIDER_DEFAULT_LENGTH
                } else {
                    crate::slider::SLIDER_DEFAULT_LENGTH + crate::slider::SLIDER_LABEL_AREA_HEIGHT
                };
                Vec2::new(
                    self.rect.width().max(min_width),
                    self.rect.height().max(min_height),
                )
            }
        }
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        match event {
            WidgetInputEvent::PointerDown { pos, .. } | WidgetInputEvent::PointerDrag { pos } => {
                let mut desc = self.clone();
                desc.rect = rect;
                *state = value_from_pointer(*pos, &desc);
                WidgetReduceOutcome::with_intent(WidgetIntent::ValueChanged(*state))
            }
            WidgetInputEvent::Command { id, .. } => {
                let key = match id.as_str() {
                    unbound_input::commands::builtin_commands::NAV_LEFT => SliderKey::Left,
                    unbound_input::commands::builtin_commands::NAV_RIGHT => SliderKey::Right,
                    unbound_input::commands::builtin_commands::NAV_UP => SliderKey::Up,
                    unbound_input::commands::builtin_commands::NAV_DOWN => SliderKey::Down,
                    unbound_input::commands::builtin_commands::NAV_PAGE_UP => SliderKey::PageUp,
                    unbound_input::commands::builtin_commands::NAV_PAGE_DOWN => SliderKey::PageDown,
                    unbound_input::commands::builtin_commands::NAV_HOME => SliderKey::Home,
                    unbound_input::commands::builtin_commands::NAV_END => SliderKey::End,
                    _ => return WidgetReduceOutcome::ignored(),
                };
                let mut desc = self.clone();
                desc.rect = rect;
                desc.value = *state;
                let next = reduce_slider_key(&desc, key);
                *state = if desc.snap_points.is_empty() {
                    next
                } else {
                    desc.snap_value(next)
                };
                WidgetReduceOutcome::with_intent(WidgetIntent::ValueChanged(*state))
            }
            _ => WidgetReduceOutcome::ignored(),
        }
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        desc.value = state.clamp(desc.min.min(desc.max), desc.max.max(desc.min));
        let glyphs = text_ctx.shape_line(&desc.label, rect, 12.0, 400, AlignX::Left, AlignY::Top);
        emit_slider(node, &desc, control, &glyphs, SliderTokens::standard())
    }
}

/// 将字节偏移向下夹紧到 `text` 的合法 UTF-8 字符边界。
fn floor_char_boundary(text: &str, byte_offset: usize) -> usize {
    let mut idx = byte_offset.min(text.len());
    while idx > 0 && !text.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

/// 将原始缓冲区字节偏移映射为展示文本（含密码掩码 `•`）对应的前缀切片。
fn display_prefix_for_byte_offset<'a>(
    raw_text: &str,
    display_text: &'a str,
    byte_offset: usize,
) -> &'a str {
    let clamped = floor_char_boundary(raw_text, byte_offset);
    let char_count = raw_text.get(..clamped).unwrap_or("").chars().count();
    match display_text.char_indices().nth(char_count) {
        Some((byte_idx, _)) => display_text.get(..byte_idx).unwrap_or(display_text),
        None => display_text,
    }
}

/// 在归约阶段使用字符宽估算值同步单行编辑态的 `scroll_x`，确保光标保持在可见视口内。
fn sync_edit_scroll_estimate(state: &mut TextEditState, viewport_width: f32, font_size: f32) {
    let approx_char_w = (font_size * 0.56).max(6.0);
    let clamped = floor_char_boundary(state.text(), state.cursor());
    let caret_chars = state.text().get(..clamped).unwrap_or("").chars().count();
    let total_chars = state.text().chars().count();
    state.sync_scroll_estimate(
        caret_chars as f32 * approx_char_w,
        viewport_width,
        total_chars as f32 * approx_char_w,
    );
}

/// 根据指针横坐标估算单行文本输入框内的最近 UTF-8 字符边界字节偏移（计入水平滚动偏移 `scroll_x`）。
fn text_input_pointer_byte_offset(desc: &TextInputDesc, state: &TextEditState, pos: Vec2) -> usize {
    let text_r = desc.text_content_rect_for(!state.text().is_empty(), desc.disabled);
    let approx_char_w = (desc.font_size * 0.56).max(6.0);
    let inner_w = text_r.width();
    let approx_text_w = state.text().chars().count() as f32 * approx_char_w;
    let text_start_x = if state.scroll_x() > 0.0 || approx_text_w > inner_w {
        text_r.origin.x
    } else {
        match desc.text_align {
            AlignX::Left => text_r.origin.x,
            AlignX::Center => text_r.origin.x + ((inner_w - approx_text_w) * 0.5).max(0.0),
            AlignX::Right => text_r.origin.x + (inner_w - approx_text_w).max(0.0),
        }
    };
    let rel_x = (pos.x - text_start_x + state.scroll_x()).max(0.0);
    let target_chars = (rel_x / approx_char_w).round() as usize;
    state
        .text()
        .char_indices()
        .nth(target_chars)
        .map_or_else(|| state.text().len(), |(idx, _)| idx)
}

impl UiWidget for TextInputDesc {
    type State = TextEditState;

    fn claims_pointer_drag(&self) -> bool {
        true
    }

    fn initial_state(&self) -> Self::State {
        match self.controlled_value.as_deref() {
            Some(value) if !value.is_empty() => TextEditState::with_text(value),
            _ => TextEditState::new(),
        }
    }

    fn sync_state(&self, state: &mut Self::State) {
        if let Some(value) = self.controlled_value.as_deref()
            && state.text() != value
        {
            state.set_text_preserving_cursor(value);
        }
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let width = if self.rect.width() > 0.0 {
            self.rect.width()
        } else {
            crate::text_input::TEXT_INPUT_DEFAULT_WIDTH
        };
        Vec2::new(
            width,
            // WinUI `TextBox` 与 `ComboBox` 同高：32px。
            self.rect
                .height()
                .max(unbound_theme::typography::geometry::INPUT_HEIGHT),
        )
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            if self.disabled {
                return WidgetReduceOutcome::ignored();
            }
            if self.read_only {
                // 只读输入框仍需吞掉按压：命中它即代表用户想在其中选择/复制文本，
                // 绝不能让事件继续冒泡到标题栏根容器触发窗口拖拽。
                return WidgetReduceOutcome::from_consumed(matches!(
                    event,
                    WidgetInputEvent::PointerDown { .. }
                ));
            }
            let mut desc = self.clone();
            desc.rect = rect;
            match event {
                // 按下输入框时：若命中可清除输入框右侧清除按钮则清空内容；
                // 否则按点击位置估算字符索引，支持单击定位、双击选词、三击全选，并吞掉事件防止触发标题栏拖拽。
                WidgetInputEvent::PointerDown {
                    pos, click_count, ..
                } => {
                    if self.clearable
                        && !state.text().is_empty()
                        && desc.clear_rect().contains_point(*pos)
                    {
                        // 复用「全选 + 退格」既有编辑通路清空内容，使清除动作同样进入撤销历史。
                        state.select_all();
                        let outcome = reduce_text_input(&desc, state, &TextInputEvent::Backspace);
                        state.set_scroll_x(0.0);
                        return WidgetReduceOutcome::from_consumed(outcome.changed);
                    }
                    let offset = text_input_pointer_byte_offset(&desc, state, *pos);
                    if *click_count >= 3 {
                        let _ = reduce_text_input(&desc, state, &TextInputEvent::TripleClick);
                    } else if *click_count == 2 {
                        let _ = reduce_text_input(
                            &desc,
                            state,
                            &TextInputEvent::DoubleClick { offset },
                        );
                    } else {
                        let _ = reduce_text_input(
                            &desc,
                            state,
                            &TextInputEvent::PointerDown { offset },
                        );
                    }
                    true
                }
                WidgetInputEvent::PointerDrag { pos } => {
                    let offset = text_input_pointer_byte_offset(&desc, state, *pos);
                    let changed =
                        reduce_text_input(&desc, state, &TextInputEvent::PointerDrag { offset })
                            .changed;
                    let text_r =
                        desc.text_content_rect_for(!state.text().is_empty(), desc.disabled);
                    sync_edit_scroll_estimate(state, text_r.width(), desc.font_size);
                    changed
                }
                WidgetInputEvent::PointerUp { .. } => {
                    reduce_text_input(&desc, state, &TextInputEvent::PointerUp).changed
                }
                WidgetInputEvent::TextInput(text) => {
                    let outcome =
                        reduce_text_input(&desc, state, &TextInputEvent::Insert(text.clone()));
                    if outcome.changed {
                        let text_r =
                            desc.text_content_rect_for(!state.text().is_empty(), desc.disabled);
                        sync_edit_scroll_estimate(state, text_r.width(), desc.font_size);
                    }
                    outcome.changed
                }
                WidgetInputEvent::Paste(text) => {
                    let outcome =
                        reduce_text_input(&desc, state, &TextInputEvent::Paste(text.clone()));
                    if outcome.changed {
                        let text_r =
                            desc.text_content_rect_for(!state.text().is_empty(), desc.disabled);
                        sync_edit_scroll_estimate(state, text_r.width(), desc.font_size);
                    }
                    outcome.changed
                }
                WidgetInputEvent::ImePreedit { text, cursor } => {
                    let outcome = reduce_text_input(
                        &desc,
                        state,
                        &TextInputEvent::ImePreedit {
                            text: text.clone(),
                            cursor: *cursor,
                        },
                    );
                    if outcome.changed {
                        let text_r =
                            desc.text_content_rect_for(!state.text().is_empty(), desc.disabled);
                        sync_edit_scroll_estimate(state, text_r.width(), desc.font_size);
                    }
                    outcome.changed
                }
                WidgetInputEvent::ImeCommit(text) => {
                    let outcome = reduce_text_input(
                        &desc,
                        state,
                        &TextInputEvent::ImeCommit { text: text.clone() },
                    );
                    if outcome.changed {
                        let text_r =
                            desc.text_content_rect_for(!state.text().is_empty(), desc.disabled);
                        sync_edit_scroll_estimate(state, text_r.width(), desc.font_size);
                    }
                    outcome.changed
                }
                WidgetInputEvent::ImeCancel => {
                    let changed =
                        reduce_text_input(&desc, state, &TextInputEvent::ImeCancel).changed;
                    if changed {
                        let text_r =
                            desc.text_content_rect_for(!state.text().is_empty(), desc.disabled);
                        sync_edit_scroll_estimate(state, text_r.width(), desc.font_size);
                    }
                    changed
                }
                WidgetInputEvent::Command { id, .. } => {
                    let input_ev =
                        if id.as_str() == unbound_input::commands::builtin_commands::TEXT_SUBMIT {
                            Some(TextInputEvent::Submit)
                        } else {
                            TextInputEvent::from_command(id, None)
                        };
                    if let Some(ev) = input_ev {
                        let outcome = reduce_text_input(&desc, state, &ev);
                        if outcome.changed {
                            let text_r =
                                desc.text_content_rect_for(!state.text().is_empty(), desc.disabled);
                            sync_edit_scroll_estimate(state, text_r.width(), desc.font_size);
                        }
                        if let Some(copied) = outcome.copied.or(outcome.cut) {
                            return WidgetReduceOutcome::with_intent(WidgetIntent::ClipboardCopy(
                                copied,
                            ));
                        }
                        return WidgetReduceOutcome::consumed();
                    }
                    false
                }
                // shortcut-gate: allow: L0 原生文本编辑与光标退格
                WidgetInputEvent::KeyDown(chord) => {
                    let ev = match chord.key {
                        KeyName::Named("Backspace") => {
                            if chord.ctrl {
                                Some(TextInputEvent::DeleteWordBack)
                            } else {
                                Some(TextInputEvent::Backspace)
                            }
                        }
                        KeyName::Named("Delete") => {
                            if chord.ctrl {
                                Some(TextInputEvent::DeleteWordForward)
                            } else {
                                Some(TextInputEvent::Delete)
                            }
                        }
                        KeyName::Named("ArrowLeft") => {
                            if chord.ctrl {
                                Some(TextInputEvent::MoveWordLeft {
                                    extend: chord.shift,
                                })
                            } else {
                                Some(TextInputEvent::MoveLeft {
                                    extend: chord.shift,
                                })
                            }
                        }
                        KeyName::Named("ArrowRight") => {
                            if chord.ctrl {
                                Some(TextInputEvent::MoveWordRight {
                                    extend: chord.shift,
                                })
                            } else {
                                Some(TextInputEvent::MoveRight {
                                    extend: chord.shift,
                                })
                            }
                        }
                        KeyName::Named("Home") => Some(TextInputEvent::Home {
                            extend: chord.shift,
                        }),
                        KeyName::Named("End") => Some(TextInputEvent::End {
                            extend: chord.shift,
                        }),
                        KeyName::Named("Enter") if !chord.ctrl && !chord.alt && !chord.meta => {
                            Some(TextInputEvent::Submit)
                        }
                        _ => None,
                    };
                    if let Some(input_ev) = ev {
                        let outcome = reduce_text_input(&desc, state, &input_ev);
                        if outcome.changed {
                            let text_r =
                                desc.text_content_rect_for(!state.text().is_empty(), desc.disabled);
                            sync_edit_scroll_estimate(state, text_r.width(), desc.font_size);
                        }
                        outcome.changed || outcome.submitted
                    } else {
                        false
                    }
                }
                _ => false,
            }
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let has_text = !state.text().is_empty();
        let display = if has_text {
            desc.display_text(state.text())
        } else {
            desc.placeholder.clone()
        };
        let text_r = desc.text_content_rect_for(has_text, control.disabled);
        let (scroll_x, total_w, caret_offset_x) = if has_text {
            let total_w = text_ctx.measure_line(&display, desc.font_size, 400).x;
            let prefix = display_prefix_for_byte_offset(state.text(), &display, state.cursor());
            let caret_off = text_ctx.measure_line(prefix, desc.font_size, 400).x;
            let sx =
                state.sync_scroll_for_viewport(control.focused, caret_off, text_r.width(), total_w);
            (sx, total_w, caret_off)
        } else {
            let sx = state.sync_scroll_for_viewport(false, 0.0, text_r.width(), 0.0);
            (sx, 0.0, 0.0)
        };
        let effective_align = if has_text && (scroll_x > 0.0 || total_w > text_r.width()) {
            AlignX::Left
        } else {
            desc.text_align
        };
        let shape_rect = if has_text && scroll_x > 0.0 {
            Rect::new(
                text_r.origin.x - scroll_x,
                text_r.origin.y,
                (text_r.width() + scroll_x).max(total_w),
                text_r.height(),
            )
        } else {
            text_r
        };
        let mut glyphs = text_ctx.shape_line(
            &display,
            shape_rect,
            desc.font_size,
            400,
            effective_align,
            AlignY::Middle,
        );
        let text_origin_x = match effective_align {
            AlignX::Left => text_r.origin.x,
            AlignX::Center => {
                if has_text {
                    text_r.origin.x + ((text_r.width() - total_w) * 0.5).max(0.0)
                } else {
                    text_r.origin.x + text_r.width() * 0.5
                }
            }
            AlignX::Right => {
                if has_text {
                    (text_r.max().x - total_w).max(text_r.origin.x)
                } else {
                    text_r.max().x
                }
            }
        };
        let caret_x = text_origin_x + caret_offset_x - scroll_x;
        let caret_y = rect.origin.y + 6.0;
        let caret_h = (rect.height() - 12.0).max(1.0);
        let selection = if has_text {
            state.selection().and_then(|(start, end)| {
                let start_prefix = display_prefix_for_byte_offset(state.text(), &display, start);
                let end_prefix = display_prefix_for_byte_offset(state.text(), &display, end);
                let x0 = text_origin_x + text_ctx.measure_line(start_prefix, desc.font_size, 400).x
                    - scroll_x;
                let x1 = text_origin_x + text_ctx.measure_line(end_prefix, desc.font_size, 400).x
                    - scroll_x;
                let w = (x1 - x0).max(0.0);
                (w > 0.5).then_some(Rect::new(x0, caret_y, w, caret_h))
            })
        } else {
            None
        };
        let preedit = if has_text {
            state.preedit().map(|(start, end)| {
                let start_prefix = display_prefix_for_byte_offset(state.text(), &display, start);
                let end_prefix = display_prefix_for_byte_offset(state.text(), &display, end);
                let x0 = text_origin_x + text_ctx.measure_line(start_prefix, desc.font_size, 400).x
                    - scroll_x;
                let x1 = text_origin_x + text_ctx.measure_line(end_prefix, desc.font_size, 400).x
                    - scroll_x;
                Rect::new(x0, caret_y + caret_h - 1.5, (x1 - x0).max(1.0), 1.5)
            })
        } else {
            None
        };
        let visual = TextInputVisual {
            caret: Rect::new(caret_x, caret_y, 1.5, caret_h),
            selection,
            preedit,
            caret_visible: control.focused
                && !self.disabled
                && !self.read_only
                && state.selection().is_none()
                && (state.preedit().is_some() || text_ctx.caret_blink_visible),
        };
        emit_text_input(node, &desc, control, state, &visual, &mut glyphs)
    }
}

impl UiWidget for SelectDesc {
    type State = SelectState;

    fn initial_state(&self) -> Self::State {
        SelectState {
            open: false,
            selected: self.initial_selection,
            highlighted: self.initial_selection,
        }
    }

    fn sync_state(&self, state: &mut Self::State) {
        // 受控控件：描述符里的 `initial_selection` 是选中项的唯一真源。
        // 应用侧改了值（例如下拉列表里选了另一项）之后，框架每帧把它同步回局部状态，
        // 收起态的输入框才会立刻显示新值，而不必等控件被重新挂载。
        if let Some(selected) = self.initial_selection {
            if state.selected != Some(selected) {
                state.selected = Some(selected);
            }
            if state.highlighted.is_none() {
                state.highlighted = state.selected;
            }
        }
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let width = if self.rect.width() > 0.0 {
            self.rect.width()
        } else {
            let max_text_w = self.measure_longest_display_width(text_ctx);
            (max_text_w + crate::select::SELECT_TRIGGER_CHROME_X).clamp(
                crate::select::SELECT_MIN_WIDTH,
                crate::select::SELECT_MAX_WIDTH,
            )
        };
        Vec2::new(
            width,
            // Win11 的下拉框与输入框同高（32px），不是 34px。
            self.rect
                .height()
                .max(unbound_theme::typography::geometry::INPUT_HEIGHT),
        )
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        match event {
            WidgetInputEvent::PointerDown { .. } => {
                // 只负责开合：真正的选项切换发生在应用渲染的下拉列表里。
                // 旧实现在按下时顺手把选中项跳到下一项，于是「点一下输入框」
                // 会悄悄改掉用户的设置——这既不是 WinUI 的行为，也没法承载
                // 「打开列表 → 选中某一项 → 应用变更」这条标准链路。
                state.toggle();
                WidgetReduceOutcome::consumed()
            }
            WidgetInputEvent::Command { id, .. } => {
                use unbound_input::commands::builtin_commands as bc;
                if state.open {
                    match id.as_str() {
                        bc::DROPDOWN_CLOSE | bc::NAV_CANCEL => {
                            state.close();
                            WidgetReduceOutcome::consumed()
                        }
                        bc::NAV_DOWN => {
                            state.step(self, true);
                            WidgetReduceOutcome::consumed()
                        }
                        bc::NAV_UP => {
                            state.step(self, false);
                            WidgetReduceOutcome::consumed()
                        }
                        bc::NAV_HOME => {
                            if let Some(idx) =
                                (0..self.options.len()).find(|&i| !self.option_disabled(i))
                            {
                                state.highlighted = Some(idx);
                            }
                            WidgetReduceOutcome::consumed()
                        }
                        bc::NAV_END => {
                            if let Some(idx) = (0..self.options.len())
                                .rev()
                                .find(|&i| !self.option_disabled(i))
                            {
                                state.highlighted = Some(idx);
                            }
                            WidgetReduceOutcome::consumed()
                        }
                        bc::NAV_CONFIRM => {
                            if let Some(idx) = state.commit(self) {
                                WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(idx))
                            } else if state
                                .highlighted
                                .is_some_and(|idx| self.option_disabled(idx))
                            {
                                // 当前高亮项被禁用：保持弹窗展开，不修改选中态，不派发提交。
                                WidgetReduceOutcome::consumed()
                            } else {
                                state.close();
                                WidgetReduceOutcome::consumed()
                            }
                        }
                        _ => WidgetReduceOutcome::ignored(),
                    }
                } else {
                    match id.as_str() {
                        bc::DROPDOWN_OPEN | bc::NAV_CONFIRM => {
                            state.open();
                            WidgetReduceOutcome::consumed()
                        }
                        bc::NAV_DOWN | bc::NAV_RIGHT => {
                            self.step_selection(state, true);
                            state
                                .selected
                                .filter(|&idx| !self.option_disabled(idx))
                                .map_or_else(WidgetReduceOutcome::consumed, |idx| {
                                    WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(idx))
                                })
                        }
                        bc::NAV_UP | bc::NAV_LEFT => {
                            self.step_selection(state, false);
                            state
                                .selected
                                .filter(|&idx| !self.option_disabled(idx))
                                .map_or_else(WidgetReduceOutcome::consumed, |idx| {
                                    WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(idx))
                                })
                        }
                        bc::NAV_HOME => {
                            if let Some(idx) =
                                (0..self.options.len()).find(|&i| !self.option_disabled(i))
                            {
                                state.selected = Some(idx);
                                state.highlighted = Some(idx);
                                WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(idx))
                            } else {
                                WidgetReduceOutcome::consumed()
                            }
                        }
                        bc::NAV_END => {
                            if let Some(idx) = (0..self.options.len())
                                .rev()
                                .find(|&i| !self.option_disabled(i))
                            {
                                state.selected = Some(idx);
                                state.highlighted = Some(idx);
                                WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(idx))
                            } else {
                                WidgetReduceOutcome::consumed()
                            }
                        }
                        _ => WidgetReduceOutcome::ignored(),
                    }
                }
            }
            // shortcut-gate: allow: WAI-ARIA Space 激活无对应内置 CommandId
            WidgetInputEvent::KeyDown(chord) => {
                if chord.ctrl || chord.alt || chord.meta {
                    return WidgetReduceOutcome::ignored();
                }
                // shortcut-gate: allow: WAI-ARIA Space 激活无对应内置 CommandId
                match chord.key {
                    KeyName::Named("Space") | KeyName::Char(' ') => {
                        if state.open {
                            if let Some(idx) = state.commit(self) {
                                WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(idx))
                            } else if state
                                .highlighted
                                .is_some_and(|idx| self.option_disabled(idx))
                            {
                                // 当前高亮项被禁用：保持弹窗展开，不修改选中态，不派发提交。
                                WidgetReduceOutcome::consumed()
                            } else {
                                state.close();
                                WidgetReduceOutcome::consumed()
                            }
                        } else {
                            state.open();
                            WidgetReduceOutcome::consumed()
                        }
                    }
                    _ => WidgetReduceOutcome::ignored(),
                }
            }
            _ => WidgetReduceOutcome::ignored(),
        }
    }

    fn layout_transition_snapshot(
        &self,
        rect: Rect,
        state: &Self::State,
    ) -> Option<crate::layout_transition::WidgetLayoutTransitionSnapshot> {
        if !self.searchable {
            return None;
        }
        let mut desc = self.clone();
        desc.rect = rect;
        let viewport = desc
            .viewport
            .filter(|v| v.width() > 0.0 && v.height() > 0.0)
            .unwrap_or_else(|| {
                Rect::new(0.0, 0.0, rect.max().x.max(1280.0), rect.max().y.max(800.0))
            });
        Some(desc.layout_transition_snapshot(
            state,
            &desc.search_query,
            viewport,
            desc.scroll_offset_y,
        ))
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let mut out = shape_and_emit_select(node, &desc, state, control, text_ctx);
        if desc.searchable && state.open && !control.disabled {
            let viewport = desc
                .viewport
                .filter(|v| v.width() > 0.0 && v.height() > 0.0)
                .unwrap_or_else(|| {
                    Rect::new(0.0, 0.0, rect.max().x.max(1280.0), rect.max().y.max(800.0))
                });
            let dd_out = desc.render_searchable_dropdown_overlay(node, state, viewport, text_ctx);
            out.overlays.extend(dd_out.overlays);
            out.scroll_areas.extend(dd_out.scroll_areas);
        }
        out
    }
}

impl SelectDesc {
    fn step_selection(&self, state: &mut SelectState, forward: bool) {
        if self.options.is_empty() {
            return;
        }
        state.highlighted = state.selected;
        state.step(self, forward);
        state.selected = state.highlighted;
    }
}

impl UiWidget for TableDesc {
    type State = TableState;

    fn initial_state(&self) -> Self::State {
        TableState::new()
    }

    fn layout_transition_snapshot(
        &self,
        rect: Rect,
        state: &Self::State,
    ) -> Option<crate::layout_transition::WidgetLayoutTransitionSnapshot> {
        let mut desc = self.clone();
        desc.rect = rect;
        Some(desc.layout_transition_snapshot(state))
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let w = self.total_width().max(self.rect.width()).max(240.0);
        let rows = 5.0_f32;
        let h = (self.header_height + rows * self.row_height)
            .max(self.rect.height())
            .max(120.0);
        Vec2::new(w, h)
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let mut desc = self.clone();
        desc.rect = rect;
        let total_rows = state.row_count().max(desc.visible_row_count());
        if total_rows == 0 {
            return WidgetReduceOutcome::ignored();
        }
        let current = state.selected().iter().copied().min();
        let page = desc.visible_row_count().max(1);
        match event {
            WidgetInputEvent::Command { id, .. } => {
                use unbound_input::commands::builtin_commands as bc;
                match id.as_str() {
                    bc::NAV_UP => {
                        let next = current.map_or(0, |cur| cur.saturating_sub(1));
                        state.select_row(next);
                        WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(next))
                    }
                    bc::NAV_DOWN => {
                        let next = current.map_or(0, |cur| (cur + 1).min(total_rows - 1));
                        state.select_row(next);
                        WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(next))
                    }
                    bc::NAV_HOME => {
                        state.select_row(0);
                        WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(0))
                    }
                    bc::NAV_END => {
                        let last = total_rows - 1;
                        state.select_row(last);
                        WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(last))
                    }
                    bc::NAV_PAGE_UP => {
                        let next = current.map_or(0, |cur| cur.saturating_sub(page));
                        state.select_row(next);
                        WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(next))
                    }
                    bc::NAV_PAGE_DOWN => {
                        let next = current.map_or(0, |cur| (cur + page).min(total_rows - 1));
                        state.select_row(next);
                        WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(next))
                    }
                    bc::NAV_CONFIRM => {
                        let active = current.unwrap_or(0).min(total_rows - 1);
                        state.select_row(active);
                        WidgetReduceOutcome::with_intent(WidgetIntent::Activate {
                            sub_key: Some(active as u64),
                        })
                    }
                    _ => WidgetReduceOutcome::ignored(),
                }
            }
            // shortcut-gate: allow: WAI-ARIA Space 激活无对应内置 CommandId
            WidgetInputEvent::KeyDown(chord) => {
                if chord.ctrl || chord.alt || chord.meta {
                    return WidgetReduceOutcome::ignored();
                }
                // shortcut-gate: allow: WAI-ARIA Space 激活无对应内置 CommandId
                match chord.key {
                    KeyName::Named("Space") | KeyName::Char(' ') => {
                        let active = current.unwrap_or(0).min(total_rows - 1);
                        state.select_row(active);
                        WidgetReduceOutcome::with_intent(WidgetIntent::Activate {
                            sub_key: Some(active as u64),
                        })
                    }
                    _ => WidgetReduceOutcome::ignored(),
                }
            }
            _ => WidgetReduceOutcome::ignored(),
        }
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let mut header_glyphs = Vec::new();
        for idx in 0..desc.columns.len() {
            if let Some(col_r) = desc.column_rect(idx) {
                let padded = Rect::new(
                    col_r.origin.x + 8.0,
                    col_r.origin.y,
                    (col_r.width() - 16.0).max(0.0),
                    col_r.height(),
                );
                let title = &desc.columns[idx].title;
                header_glyphs.extend(text_ctx.shape_line(
                    title,
                    padded,
                    13.0,
                    600,
                    AlignX::Left,
                    AlignY::Middle,
                ));
            }
        }
        let row_indices: Vec<usize> = if desc.row_keys.is_empty() && state.row_count() == 0 {
            (0..desc.visible_row_count()).collect()
        } else {
            let total = state.row_count().max(desc.row_keys.len());
            state.window(&desc, total).iter().collect()
        };
        let mut row_glyph_vecs: Vec<(usize, Vec<GlyphQuad>)> =
            Vec::with_capacity(row_indices.len());
        for r in row_indices {
            let row_r = desc.row_rect(r, state.offset());
            let mut row_glyphs = Vec::new();
            if desc.columns.is_empty() {
                let padded = Rect::new(
                    row_r.origin.x + 8.0,
                    row_r.origin.y,
                    (row_r.width() - 16.0).max(0.0),
                    row_r.height(),
                );
                row_glyphs.extend(text_ctx.shape_line(
                    &format!("Row {}", r + 1),
                    padded,
                    13.0,
                    400,
                    AlignX::Left,
                    AlignY::Middle,
                ));
            } else {
                let mut col_x = row_r.origin.x;
                for (c_idx, col) in desc.columns.iter().enumerate() {
                    let cell_r = Rect::new(
                        col_x + 8.0,
                        row_r.origin.y,
                        (col.width - 16.0).max(0.0),
                        row_r.height(),
                    );
                    let cell_text = match c_idx {
                        0 => format!("Item #{:02}", r + 1),
                        1 => format!("{} KB", (r + 1) * 12),
                        _ => format!("Col {}", c_idx + 1),
                    };
                    // `ColumnSpec.align` 是 table 模块的枚举，需映射到本模块文本排版用的 AlignX。
                    let align_x = match col.align {
                        crate::table::AlignX::End => AlignX::Right,
                        crate::table::AlignX::Center => AlignX::Center,
                        crate::table::AlignX::Start => AlignX::Left,
                    };
                    row_glyphs.extend(text_ctx.shape_line(
                        &cell_text,
                        cell_r,
                        13.0,
                        400,
                        align_x,
                        AlignY::Middle,
                    ));
                    col_x += col.width;
                }
            }
            row_glyph_vecs.push((r, row_glyphs));
        }
        let rows: Vec<TableRow<'_>> = row_glyph_vecs
            .iter()
            .map(|(index, g)| TableRow {
                index: *index,
                glyphs: g,
            })
            .collect();
        emit_table(node, &desc, state, &rows, &header_glyphs, control)
    }
}

impl UiWidget for BadgeDesc {
    type State = ();

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let measured = text_ctx.measure_line(&self.text, BADGE_FONT_SIZE, 500);
        let pad_x = BADGE_PADDING.0 + BADGE_PADDING.2;
        let dot_extra = if self.dot { 10.0 } else { 0.0 };
        Vec2::new(
            (measured.x + pad_x + dot_extra)
                .max(self.rect.width())
                .max(BADGE_MAX_HEIGHT),
            self.rect.height().max(BADGE_MAX_HEIGHT),
        )
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        _control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        if desc.radius <= 0.0 {
            desc.radius = rect.size.y * 0.5;
        }
        let text_r = if desc.dot {
            Rect::new(
                rect.origin.x + 10.0,
                rect.origin.y,
                (rect.width() - 12.0).max(0.0),
                rect.height(),
            )
        } else {
            rect
        };
        let glyphs = text_ctx.shape_line(
            &desc.text,
            text_r,
            BADGE_FONT_SIZE,
            500,
            AlignX::Center,
            AlignY::Middle,
        );
        emit_badge(&desc, &glyphs)
    }
}

impl UiWidget for DividerDesc {
    type State = ();

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        match self.orientation {
            DividerOrientation::Horizontal => {
                let (min_w, min_h) = match self.label.as_deref().filter(|s| !s.is_empty()) {
                    Some(lbl) => {
                        let m = text_ctx.measure_line(lbl, 12.0, 400);
                        (
                            (m.x + self.label_gap * 2.0 + 32.0).max(64.0),
                            m.y.max(16.0).max(self.thickness.max(1.0)),
                        )
                    }
                    None => (64.0, self.thickness.max(1.0)),
                };
                Vec2::new(self.rect.width().max(min_w), self.rect.height().max(min_h))
            }
            DividerOrientation::Vertical => Vec2::new(
                self.rect.width().max(self.thickness.max(1.0)),
                self.rect.height().max(24.0),
            ),
        }
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        _control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let (glyphs, w) = if let Some(lbl) = &desc.label {
            let m = text_ctx.measure_line(lbl, 12.0, 400);
            let g = text_ctx.shape_line(lbl, rect, 12.0, 400, AlignX::Center, AlignY::Middle);
            (g, m.x)
        } else {
            (Vec::new(), 0.0)
        };
        emit_divider(&desc, &glyphs, w, DividerTokens::standard())
    }
}

fn dual_line_notice_lines(
    title: &str,
    message: &str,
    rect: Rect,
    content_r: Rect,
) -> Vec<crate::selectable_text::SelectableTextLine> {
    match (!title.is_empty(), !message.is_empty()) {
        (true, true) => {
            let title_h = 18.0;
            let gap = 4.0;
            let msg_h = 16.0;
            let block_h = title_h + gap + msg_h;
            let top = rect.origin.y + (rect.height() - block_h) * 0.5;
            crate::selectable_text::notice_selectable_lines(
                title,
                message,
                Some(Rect::new(
                    content_r.origin.x,
                    top,
                    content_r.width(),
                    title_h,
                )),
                13.5,
                600,
                Some(Rect::new(
                    content_r.origin.x,
                    top + title_h + gap,
                    content_r.width(),
                    msg_h,
                )),
                12.0,
                400,
            )
        }
        (true, false) => crate::selectable_text::notice_selectable_lines(
            title,
            message,
            Some(Rect::new(
                content_r.origin.x,
                rect.origin.y,
                content_r.width(),
                rect.height(),
            )),
            13.5,
            600,
            None,
            12.0,
            400,
        ),
        (false, true) => crate::selectable_text::notice_selectable_lines(
            title,
            message,
            None,
            13.5,
            600,
            Some(Rect::new(
                content_r.origin.x,
                rect.origin.y,
                content_r.width(),
                rect.height(),
            )),
            12.5,
            400,
        ),
        (false, false) => Vec::new(),
    }
}

/// Attaches text-selection highlight primitives and text-input focus metadata to a notice widget output.
pub fn attach_notice_selection_highlights(
    node: u64,
    output: &mut WidgetOutput,
    full_text: &str,
    lines: &[crate::selectable_text::SelectableTextLine],
    selection: &crate::selectable_text::ReadOnlyTextSelection,
    opacity: f32,
    text_ctx: &mut TextCtx<'_>,
) {
    if output.focusable {
        output.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_shortcut_context(unbound_input::commands::builtin_contexts::TEXT_INPUT),
        );
    }
    if let Some(range) = selection.selection_range() {
        let rects = crate::selectable_text::selection_line_rects(full_text, lines, range, text_ctx);
        if !rects.is_empty() {
            // 浮层类通知（如 Toast 经 OverlaySurface::toast 发射）需将选区高亮注入同一浮层，
            // 防止滞留在 LayerTier::Flow 被顶层亚克力背板遮挡。
            if output.primitives.is_empty()
                && let Some(overlay) = output.overlays.first_mut()
            {
                let highlight_z = overlay
                    .primitives
                    .iter()
                    .find(|p| p.prim_type() == unbound_gpu::data::PrimType::Glyph)
                    .map(|p| p.depth_u16().saturating_sub(1))
                    .unwrap_or(1);
                let highlights = crate::selectable_text::build_selection_highlights(
                    &rects,
                    crate::selectable_text::SELECTABLE_TEXT_HIGHLIGHT_RADIUS,
                    unbound_theme::Token::ACCENT_SOFT,
                    highlight_z,
                    opacity,
                );
                let insert_at = overlay
                    .primitives
                    .iter()
                    .position(|p| p.prim_type() == unbound_gpu::data::PrimType::Glyph)
                    .unwrap_or(overlay.primitives.len());
                overlay.primitives.splice(insert_at..insert_at, highlights);
                return;
            }
            let highlight_z = output
                .primitives
                .iter()
                .find(|p| p.prim_type() == unbound_gpu::data::PrimType::Glyph)
                .map(|p| p.depth_u16().saturating_sub(1))
                .or_else(|| {
                    output
                        .primitives
                        .first()
                        .map(|p| p.depth_u16().saturating_add(1))
                })
                .unwrap_or(u16::from(crate::switch::CONTROL_LAYER));
            let highlights = crate::selectable_text::build_selection_highlights(
                &rects,
                crate::selectable_text::SELECTABLE_TEXT_HIGHLIGHT_RADIUS,
                unbound_theme::Token::ACCENT_SOFT,
                highlight_z,
                opacity,
            );
            crate::selectable_text::inject_selection_highlights(output, highlights);
        }
    }
}

impl UiWidget for AlertDesc {
    type State = crate::copy_button::NoticeCopyState;

    fn initial_state(&self) -> Self::State {
        crate::copy_button::NoticeCopyState::new()
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        if self.rect.width() > 0.0 {
            return self.measure_for_width(self.rect.width(), text_ctx.engine);
        }
        let t = text_ctx.measure_line(
            &self.title,
            crate::alert::ALERT_TITLE_FONT_SIZE,
            crate::alert::ALERT_TITLE_WEIGHT,
        );
        let m = text_ctx.measure_line(
            &self.message,
            crate::alert::ALERT_MESSAGE_FONT_SIZE,
            crate::alert::ALERT_MESSAGE_WEIGHT,
        );
        let actions_w = if self.actions.is_empty() {
            0.0
        } else {
            let widths = crate::alert::measure_action_label_widths(&self.actions, text_ctx.engine);
            let sum: f32 = self
                .actions
                .iter()
                .enumerate()
                .map(|(i, act)| {
                    crate::alert::compute_action_button_width(
                        act,
                        widths.get(i).copied().unwrap_or(0.0),
                        f32::MAX,
                    )
                })
                .sum();
            sum + crate::alert::ALERT_ACTION_GAP * (self.actions.len() as f32)
        };
        let min_h = if !self.actions.is_empty() {
            (crate::alert::ALERT_ACTION_HEIGHT + crate::alert::ALERT_VERTICAL_PADDING * 2.0)
                .max(if self.message.is_empty() { 48.0 } else { 68.0 })
        } else if self.message.is_empty() {
            48.0
        } else {
            68.0
        };
        Vec2::new(
            (t.x.max(m.x) + actions_w + self.chrome_horizontal_inset()).max(220.0),
            self.rect.height().max(min_h),
        )
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            let mut desc = self.clone();
            desc.rect = rect;
            if let WidgetInputEvent::PointerDown { pos, .. } = event {
                if desc.copy_rect().is_some_and(|r| r.contains_point(*pos)) {
                    let _ = state.queue_copy(desc.copy_text());
                    return WidgetReduceOutcome::absorbed();
                }
                if !desc.actions.is_empty() {
                    let action_layout = desc.layout_actions_estimated();
                    for (idx, btn_rect) in action_layout.rects.iter().enumerate() {
                        if btn_rect.contains_point(*pos) {
                            return WidgetReduceOutcome::with_intent(WidgetIntent::Activate {
                                sub_key: Some(crate::alert::alert_action_node(ctx.host_key, idx)),
                            });
                        }
                    }
                }
            }
            if let Some(sub_key) = ctx.active_sub_key {
                let is_confirm = matches!(
                    event,
                    WidgetInputEvent::Command {
                        id,
                        phase: unbound_input::TriggerPhase::Press,
                    } if id.as_str() == unbound_input::builtin_commands::NAV_CONFIRM
                );
                if is_confirm {
                    if sub_key == crate::alert::alert_copy_node(ctx.host_key) {
                        let _ = state.queue_copy(desc.copy_text());
                        return WidgetReduceOutcome::consumed();
                    }
                    if crate::alert::alert_action_index_for_hit(
                        ctx.host_key,
                        sub_key,
                        desc.actions.len(),
                    )
                    .is_some()
                    {
                        return WidgetReduceOutcome::with_intent(WidgetIntent::Activate {
                            sub_key: Some(sub_key),
                        });
                    }
                }
            }
            if desc.copyable {
                let full_text = desc.copy_text();
                let content_r = desc.content_rect();
                let lines = dual_line_notice_lines(&desc.title, &desc.message, rect, content_r);
                crate::selectable_text::reduce_notice_selection(
                    state, &full_text, &lines, content_r, event,
                )
            } else {
                false
            }
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        desc.copied = self.copied || state.is_copied();
        let action_layout = desc.layout_actions(text_ctx.engine);
        let content_r = desc.content_rect_with_actions(&action_layout);
        let lines = desc.wrapped_selectable_lines(rect, content_r, text_ctx.engine);
        let mut glyphs = Vec::new();
        let full_text = desc.copy_text();
        for line in &lines {
            glyphs.extend(text_ctx.shape_line(
                full_text.get(line.text_range.clone()).unwrap_or(""),
                line.rect,
                line.font_size,
                line.weight,
                AlignX::Left,
                AlignY::Middle,
            ));
        }
        let action_glyphs: Vec<Vec<unbound_text::GlyphQuad>> = desc
            .actions
            .iter()
            .zip(action_layout.rects.iter())
            .map(|(action, &btn_rect)| {
                let label_r = crate::alert::action_button_label_rect(btn_rect, action);
                text_ctx.shape_line_ellipsized(
                    &action.label,
                    label_r,
                    crate::alert::ALERT_ACTION_FONT_SIZE,
                    crate::alert::ALERT_ACTION_FONT_WEIGHT,
                    AlignX::Center,
                    AlignY::Middle,
                )
            })
            .collect();
        let mut out = if desc.actions.is_empty() {
            emit_alert(node, &desc, &glyphs, control)
        } else {
            let states =
                crate::alert::AlertControlStates::container_only(control, desc.actions.len());
            desc.render_with_actions(node, &glyphs, &action_layout, &action_glyphs, &states)
        };
        if !control.disabled {
            if let Some(mut close_hit) = out.hit.take() {
                close_hit.z = u32::from(desc.z + 2);
                out.sub_hits.push(close_hit);
            }
            if desc.copyable {
                out.hit = Some(
                    unbound_input::HitRegion::new(
                        node,
                        crate::switch::CONTROL_LAYER,
                        u32::from(desc.z),
                        content_r,
                    )
                    .with_cursor(unbound_input::CursorKind::Text),
                );
            }
        }
        out.focusable =
            (desc.copyable || desc.dismissible || !desc.actions.is_empty()) && !control.disabled;
        if desc.copyable {
            attach_notice_selection_highlights(
                node,
                &mut out,
                &full_text,
                &lines,
                state.selection(),
                1.0,
                text_ctx,
            );
        }
        out
    }
}

impl UiWidget for ProgressDesc {
    type State = ProgressState;

    fn initial_state(&self) -> Self::State {
        let mut st = ProgressState::new();
        if let Some(v) = self.value {
            st.jump_to(v);
        }
        st
    }

    fn sync_state(&self, state: &mut Self::State) {
        if let Some(v) = self.value {
            state.jump_to(v);
        }
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(160.0), self.rect.height().max(12.0))
    }

    fn tick(
        &self,
        state: &mut Self::State,
        dt: f32,
        policy: unbound_anim::MotionPolicy,
    ) -> WidgetTickOutcome {
        if let Some(target) = self.value {
            let clamped = target.clamp(0.0, 1.0);
            if policy.should_snap_for(unbound_anim::MotionCategory::Movement, false) {
                let prev = state.shown();
                state.jump_to(clamped);
                return WidgetTickOutcome {
                    repaint: (state.shown() - prev).abs() > f32::EPSILON,
                    relayout: false,
                    keep_animating: false,
                };
            }
            let changed = state.tick_with_policy(dt, Some(clamped), false, policy);
            let converged = (state.shown() - clamped).abs() <= 0.001;
            return WidgetTickOutcome {
                repaint: changed,
                relayout: false,
                keep_animating: !converged,
            };
        }
        if policy.should_snap_for(unbound_anim::MotionCategory::Decorative, false) {
            if state.phase().abs() > f32::EPSILON {
                state.reset_phase();
                return WidgetTickOutcome::repaint_once();
            }
            return WidgetTickOutcome::IDLE;
        }
        let changed = state.tick_with_policy(dt, None, true, policy);
        WidgetTickOutcome {
            repaint: changed,
            relayout: false,
            keep_animating: true,
        }
    }

    fn supports_tier2_direct_patch(&self) -> bool {
        self.value.is_none()
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        _control: ControlState,
        state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        emit_progress(&desc, state)
    }
}

impl UiWidget for CardDesc {
    type State = ();

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(160.0), self.rect.height().max(96.0))
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        _control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        emit_card(&desc, CardTokens::standard())
    }
}

impl UiWidget for DataGridDesc {
    type State = DataGridState;

    fn layout_transition_snapshot(
        &self,
        rect: Rect,
        _state: &Self::State,
    ) -> Option<crate::layout_transition::WidgetLayoutTransitionSnapshot> {
        let mut desc = self.clone();
        desc.rect = rect;
        let snap = desc.layout_transition_snapshot(0.0);
        (!snap.items.is_empty()).then_some(snap)
    }

    fn initial_state(&self) -> Self::State {
        DataGridState {
            active_cell: self.active_cell,
            editing: self.editing,
            edit_buffer: String::new(),
        }
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(280.0), self.rect.height().max(160.0))
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            match event {
                WidgetInputEvent::PointerDown { pos, .. } => {
                    let mut desc = self.clone();
                    desc.rect = rect;
                    for r in 0..desc.visible_rows() {
                        for c in 0..desc.visible_cols() {
                            if desc.cell_rect(r, c).contains_point(*pos) {
                                state.select_cell(r + desc.row_offset, c);
                                return WidgetReduceOutcome::consumed();
                            }
                        }
                    }
                    false
                }
                WidgetInputEvent::Command { id, .. } => {
                    use unbound_input::commands::builtin_commands as bc;
                    let rows = self.visible_rows().max(1);
                    let cols = self.visible_cols().max(1);
                    match id.as_str() {
                        bc::NAV_UP => {
                            state.move_cell(-1, 0, rows, cols);
                            true
                        }
                        bc::NAV_DOWN => {
                            state.move_cell(1, 0, rows, cols);
                            true
                        }
                        bc::NAV_LEFT => {
                            state.move_cell(0, -1, rows, cols);
                            true
                        }
                        bc::NAV_RIGHT => {
                            state.move_cell(0, 1, rows, cols);
                            true
                        }
                        bc::NAV_HOME => {
                            state.select_cell(state.active_cell.0, 0);
                            true
                        }
                        bc::NAV_END => {
                            state.select_cell(state.active_cell.0, cols - 1);
                            true
                        }
                        bc::NAV_PAGE_UP => {
                            state.move_cell(-(rows as isize), 0, rows, cols);
                            true
                        }
                        bc::NAV_PAGE_DOWN => {
                            state.move_cell(rows as isize, 0, rows, cols);
                            true
                        }
                        bc::NAV_CONFIRM => {
                            let linear = state
                                .active_cell
                                .0
                                .saturating_mul(cols)
                                .saturating_add(state.active_cell.1);
                            return WidgetReduceOutcome::with_intent(WidgetIntent::Activate {
                                sub_key: Some(linear as u64),
                            });
                        }
                        _ => false,
                    }
                }
                // shortcut-gate: allow: WAI-ARIA Space 激活无对应内置 CommandId
                WidgetInputEvent::KeyDown(chord) => {
                    if chord.ctrl || chord.alt || chord.meta {
                        return WidgetReduceOutcome::ignored();
                    }
                    let cols = self.visible_cols().max(1);
                    // shortcut-gate: allow: WAI-ARIA Space 激活无对应内置 CommandId
                    match chord.key {
                        KeyName::Named("Space") | KeyName::Char(' ') => {
                            let linear = state
                                .active_cell
                                .0
                                .saturating_mul(cols)
                                .saturating_add(state.active_cell.1);
                            return WidgetReduceOutcome::with_intent(WidgetIntent::Activate {
                                sub_key: Some(linear as u64),
                            });
                        }
                        _ => false,
                    }
                }
                _ => false,
            }
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        desc.active_cell = state.active_cell;
        desc.editing = state.editing;
        let rows = desc.visible_rows();
        let cols = desc.visible_cols();
        let mut glyphs = Vec::new();
        for r in 0..rows {
            for c in 0..cols {
                let cell_r = desc.cell_rect(r, c);
                let text = desc
                    .cells
                    .get(r)
                    .and_then(|row| row.get(c))
                    .cloned()
                    .unwrap_or_else(|| {
                        if r == 0 {
                            desc.columns
                                .get(c)
                                .map(|col| col.title.clone())
                                .unwrap_or_else(|| format!("Col {}", (b'A' + c as u8) as char))
                        } else {
                            format!("R{}C{}", r + desc.row_offset, c + 1)
                        }
                    });
                let weight = if r == 0 { 600 } else { 400 };
                glyphs.extend(text_ctx.shape_line(
                    &text,
                    cell_r,
                    12.5,
                    weight,
                    AlignX::Center,
                    AlignY::Middle,
                ));
            }
        }
        emit_data_grid(node, &desc, control, &glyphs)
    }
}

fn push_code_editor_token_quads(
    buckets: &mut Vec<(unbound_theme::Token, Vec<GlyphQuad>)>,
    token: unbound_theme::Token,
    quads: impl IntoIterator<Item = GlyphQuad>,
) {
    if let Some((_, existing)) = buckets.iter_mut().find(|(t, _)| *t == token) {
        existing.extend(quads);
    } else {
        let collected: Vec<GlyphQuad> = quads.into_iter().collect();
        if !collected.is_empty() {
            buckets.push((token, collected));
        }
    }
}

/// 将按字符列区间描述的 [`CodeHighlightSpan`] 列表规范化（排序、钳制、去重叠）并转换为 UTF-8 字节区间。
fn normalize_code_highlight_spans(
    line: &str,
    raw_spans: &[crate::code_editor::CodeHighlightSpan],
) -> Vec<(core::ops::Range<usize>, unbound_theme::Token)> {
    if line.is_empty() || raw_spans.is_empty() {
        return Vec::new();
    }
    let mut spans = raw_spans.to_vec();
    spans.sort_by_key(|s| (s.start_col, s.end_col));
    let mut char_bytes: Vec<usize> = line.char_indices().map(|(b, _)| b).collect();
    let char_count = char_bytes.len();
    char_bytes.push(line.len());

    let mut cursor_col = 0usize;
    let mut out = Vec::with_capacity(spans.len());
    for span in spans {
        let s_col = span.start_col.clamp(cursor_col, char_count);
        let e_col = span.end_col.clamp(s_col, char_count);
        if e_col > s_col {
            out.push((char_bytes[s_col]..char_bytes[e_col], span.token));
            cursor_col = e_col;
        }
    }
    out
}

/// 收集单行代码的词法高亮字节区间与语义颜色令牌。
fn collect_code_line_token_ranges(
    prehighlighted_spans: Option<&[crate::code_editor::CodeHighlightSpan]>,
    highlighter: Option<&crate::code_editor::CodeHighlightProvider>,
    language: unbound_text::syntax::SyntaxLanguage,
    line_state: unbound_text::syntax::LineHighlightState,
    line_idx: usize,
    line: &str,
) -> Vec<(core::ops::Range<usize>, unbound_theme::Token)> {
    if line.is_empty() {
        return Vec::new();
    }
    if let Some(spans) = prehighlighted_spans {
        return normalize_code_highlight_spans(line, spans);
    }
    if let Some(provider) = highlighter {
        let spans = provider.highlight_line(line_idx, line);
        return normalize_code_highlight_spans(line, &spans);
    }

    let (spans, _) = unbound_text::syntax::highlight_line_stateful(language, line, line_state);
    let mut cursor_byte = 0usize;
    let mut out = Vec::with_capacity(spans.len());
    for span in spans {
        let s_byte = span.range.start.clamp(cursor_byte, line.len());
        let e_byte = span.range.end.clamp(s_byte, line.len());
        if e_byte > s_byte {
            out.push((s_byte..e_byte, span.token.to_theme_token()));
            cursor_byte = e_byte;
        }
    }
    out
}

/// 将代码行中的制表符按固定列宽（[`CODE_EDITOR_TAB_WIDTH`]）展开为空格，
/// 并同步映射高亮字节区间与原字节到展开字节的映射表，使整行连续等宽塑形与光标列坐标系保持一致。
fn expand_code_line_tabs_for_rich(
    line: &str,
    token_ranges: &[(core::ops::Range<usize>, unbound_theme::Token)],
    mono_style: &unbound_text::TextStyle,
) -> (String, Vec<unbound_text::TextSpan>, Vec<usize>) {
    if !line.contains('\t') {
        let byte_map: Vec<usize> = (0..=line.len()).collect();
        let spans = token_ranges
            .iter()
            .filter(|(r, _)| r.start < r.end && r.end <= line.len())
            .map(|(r, tok)| unbound_text::TextSpan::new(r.clone(), mono_style.clone(), *tok))
            .collect();
        return (line.to_owned(), spans, byte_map);
    }

    let mut byte_map = vec![0usize; line.len() + 1];
    let mut expanded = String::with_capacity(line.len() + 16);
    let mut col = 0usize;
    for (byte_idx, ch) in line.char_indices() {
        byte_map[byte_idx] = expanded.len();
        if ch == '\t' {
            let spaces = CODE_EDITOR_TAB_WIDTH - (col % CODE_EDITOR_TAB_WIDTH);
            for _ in 0..spaces {
                expanded.push(' ');
            }
            col += spaces;
        } else {
            expanded.push(ch);
            col += char_display_cols(ch);
        }
        let next_idx = byte_idx + ch.len_utf8();
        for slot in byte_map.iter_mut().take(next_idx).skip(byte_idx + 1) {
            *slot = expanded.len();
        }
    }
    byte_map[line.len()] = expanded.len();

    let spans = token_ranges
        .iter()
        .filter_map(|(r, tok)| {
            let s = *byte_map.get(r.start)?;
            let e = *byte_map.get(r.end)?;
            (s < e).then(|| unbound_text::TextSpan::new(s..e, mono_style.clone(), *tok))
        })
        .collect();
    (expanded, spans, byte_map)
}

/// 在已塑形单行的字形簇序列中查表计算指定字节偏移处的逻辑 X 偏移（相对行起点）。
fn shaped_x_at_byte(shaped: &unbound_text::ShapedText, byte_offset: usize, scale: f32) -> f32 {
    if byte_offset == 0 {
        return 0.0;
    }
    let total_w = (shaped.width / scale).max(0.0);
    if shaped.glyphs.is_empty() {
        return total_w;
    }
    let mut prev_cluster: Option<(usize, f32, f32)> = None;
    for g in &shaped.glyphs {
        let c = g.cluster as usize;
        let gx = g.x / scale;
        let gw = (g.w / scale).max(0.0);
        if c == byte_offset {
            return gx;
        }
        if c > byte_offset {
            if let Some((pc, px, pw)) = prev_cluster {
                let span = (c - pc).max(1) as f32;
                let frac = (byte_offset - pc) as f32 / span;
                let next_x = gx.max(px + pw);
                return px + (next_x - px) * frac;
            }
            return gx;
        }
        match prev_cluster {
            Some((pc, px, pw)) if pc == c => {
                let left = px.min(gx);
                let right = (px + pw).max(gx + gw);
                prev_cluster = Some((pc, left, right - left));
            }
            _ => {
                prev_cluster = Some((c, gx, gw));
            }
        }
    }
    let last_right = prev_cluster.map_or(0.0, |(_, px, pw)| px + pw);
    total_w.max(last_right)
}

/// 光标行活动 IME 预编辑内联拼接参数。
#[derive(Copy, Clone)]
struct ImeInlinePreedit<'a> {
    split_byte: usize,
    text: &'a str,
    cursor: Option<(usize, usize)>,
}

/// 按已切片好的词法高亮字节区间对单个视觉子行执行等宽 `shape_rich` 塑形，并返回实测列 X 查找表。
#[expect(clippy::too_many_arguments)]
fn shape_code_subline_from_ranges(
    text_ctx: &mut TextCtx<'_>,
    buckets: &mut Vec<(unbound_theme::Token, Vec<GlyphQuad>)>,
    sub_line: &str,
    raw_ranges: &[(core::ops::Range<usize>, unbound_theme::Token)],
    text_origin_x: f32,
    scroll_x: f32,
    y: f32,
    line_h: f32,
    font_size: f32,
    clip_left: f32,
    clip_right: f32,
) -> ShapedLineLayout {
    let mono_style = unbound_text::TextStyle::monospace(font_size);
    let fallback_col_w = monospace_col_advance(font_size);
    if sub_line.is_empty() {
        return ShapedLineLayout {
            char_x: vec![0.0],
            col_advance: fallback_col_w,
            ime_x: None,
        };
    }

    let (expanded_line, spans, byte_map) =
        expand_code_line_tabs_for_rich(sub_line, raw_ranges, &mono_style);
    let line_x = text_origin_x - scroll_x;
    let line_w = (clip_right - line_x).max(1.0);
    let rich_desc = crate::rich_text_line::RichTextLineDesc::new(
        Rect::new(line_x, y, line_w, line_h),
        expanded_line.clone(),
        spans,
    )
    .with_base_style(mono_style)
    .with_default_color(unbound_theme::Token::CODE_TEXT)
    .with_monospace(true)
    .with_align(AlignX::Left, AlignY::Middle);

    let scale = text_ctx.effective_raster_scale();
    let (colored_quads, _, shaped_opt) = text_ctx.shape_rich_line_with_shaped(&rich_desc);
    if clip_right > clip_left {
        for colored in colored_quads {
            if colored.quad.rect.max().x <= clip_left || colored.quad.rect.origin.x >= clip_right {
                continue;
            }
            let token = match colored.color {
                unbound_text::SpanColor::Token(tok) => tok,
                unbound_text::SpanColor::Rgba(_) => unbound_theme::Token::CODE_TEXT,
            };
            push_code_editor_token_quads(buckets, token, core::iter::once(colored.quad));
        }
    }

    let Some(shaped) = shaped_opt else {
        return ShapedLineLayout {
            char_x: vec![0.0],
            col_advance: fallback_col_w,
            ime_x: None,
        };
    };

    let col_advance = shaped
        .glyphs
        .iter()
        .find_map(|g| {
            let b = g.cluster as usize;
            let ch = expanded_line.get(b..)?.chars().next()?;
            (ch.is_ascii() && g.w > 0.0).then_some(g.w / scale)
        })
        .unwrap_or(fallback_col_w);

    let mut raw_char_bytes: Vec<usize> = sub_line.char_indices().map(|(b, _)| b).collect();
    raw_char_bytes.push(sub_line.len());
    let char_x: Vec<f32> = raw_char_bytes
        .into_iter()
        .map(|raw_b| {
            let exp_b = byte_map.get(raw_b).copied().unwrap_or(expanded_line.len());
            shaped_x_at_byte(&shaped, exp_b, scale)
        })
        .collect();

    ShapedLineLayout {
        char_x,
        col_advance,
        ime_x: None,
    }
}

/// 对整行高亮代码采用等宽字体单次连续 `shape_rich` 塑形，并返回该行实测列 X 查找表供覆盖层对齐。
#[expect(clippy::too_many_arguments)]
fn shape_highlighted_code_line(
    text_ctx: &mut TextCtx<'_>,
    buckets: &mut Vec<(unbound_theme::Token, Vec<GlyphQuad>)>,
    prehighlighted_spans: Option<&[crate::code_editor::CodeHighlightSpan]>,
    highlighter: Option<&crate::code_editor::CodeHighlightProvider>,
    language: unbound_text::syntax::SyntaxLanguage,
    line_state: unbound_text::syntax::LineHighlightState,
    line_idx: usize,
    line: &str,
    ime_preedit: Option<ImeInlinePreedit<'_>>,
    text_origin_x: f32,
    scroll_x: f32,
    y: f32,
    line_h: f32,
    font_size: f32,
    clip_left: f32,
    clip_right: f32,
) -> ShapedLineLayout {
    let mono_style = unbound_text::TextStyle::monospace(font_size);
    let fallback_col_w = monospace_col_advance(font_size);
    let (full_line, raw_ranges): (String, Vec<(core::ops::Range<usize>, unbound_theme::Token)>) =
        if let Some(ImeInlinePreedit {
            split_byte,
            text: preedit,
            ..
        }) = ime_preedit
        {
            let split = split_byte.min(line.len());
            let base_ranges = collect_code_line_token_ranges(
                prehighlighted_spans,
                highlighter,
                language,
                line_state,
                line_idx,
                line,
            );
            let preedit_len = preedit.len();
            let mut remapped = Vec::with_capacity(base_ranges.len() + 1);
            for (r, tok) in base_ranges {
                if r.end <= split {
                    remapped.push((r, tok));
                } else if r.start >= split {
                    remapped.push(((r.start + preedit_len)..(r.end + preedit_len), tok));
                } else {
                    if r.start < split {
                        remapped.push((r.start..split, tok));
                    }
                    if split < r.end {
                        remapped.push(((split + preedit_len)..(r.end + preedit_len), tok));
                    }
                }
            }
            let mut combined = String::with_capacity(line.len() + preedit_len);
            combined.push_str(line.get(..split).unwrap_or(""));
            combined.push_str(preedit);
            combined.push_str(line.get(split..).unwrap_or(""));
            (combined, remapped)
        } else {
            if line.is_empty() {
                return ShapedLineLayout {
                    char_x: vec![0.0],
                    col_advance: fallback_col_w,
                    ime_x: None,
                };
            }
            let ranges = collect_code_line_token_ranges(
                prehighlighted_spans,
                highlighter,
                language,
                line_state,
                line_idx,
                line,
            );
            (line.to_owned(), ranges)
        };

    if full_line.is_empty() {
        return ShapedLineLayout {
            char_x: vec![0.0],
            col_advance: fallback_col_w,
            ime_x: None,
        };
    }

    let (expanded_line, spans, byte_map) =
        expand_code_line_tabs_for_rich(&full_line, &raw_ranges, &mono_style);
    let line_x = text_origin_x - scroll_x;
    let line_w = (clip_right - line_x).max(1.0);
    let rich_desc = crate::rich_text_line::RichTextLineDesc::new(
        Rect::new(line_x, y, line_w, line_h),
        expanded_line.clone(),
        spans,
    )
    .with_base_style(mono_style)
    .with_default_color(unbound_theme::Token::CODE_TEXT)
    .with_monospace(true)
    .with_align(AlignX::Left, AlignY::Middle);

    let scale = text_ctx.effective_raster_scale();
    let (colored_quads, _, shaped_opt) = text_ctx.shape_rich_line_with_shaped(&rich_desc);
    if clip_right > clip_left {
        for colored in colored_quads {
            if colored.quad.rect.max().x <= clip_left || colored.quad.rect.origin.x >= clip_right {
                continue;
            }
            let token = match colored.color {
                unbound_text::SpanColor::Token(tok) => tok,
                unbound_text::SpanColor::Rgba(_) => unbound_theme::Token::CODE_TEXT,
            };
            push_code_editor_token_quads(buckets, token, core::iter::once(colored.quad));
        }
    }

    let Some(shaped) = shaped_opt else {
        return ShapedLineLayout {
            char_x: vec![0.0],
            col_advance: fallback_col_w,
            ime_x: None,
        };
    };

    // 优先提取单字节 ASCII 字形的实测步进作为单列基准，保证行尾选区与括号框宽一致。
    let col_advance = shaped
        .glyphs
        .iter()
        .find_map(|g| {
            let b = g.cluster as usize;
            let ch = expanded_line.get(b..)?.chars().next()?;
            (ch.is_ascii() && g.w > 0.0).then_some(g.w / scale)
        })
        .unwrap_or(fallback_col_w);

    let mut raw_char_bytes: Vec<usize> = line.char_indices().map(|(b, _)| b).collect();
    raw_char_bytes.push(line.len());

    let (ime_split, ime_len, ime_x) = if let Some(ImeInlinePreedit {
        split_byte,
        text: preedit,
        cursor: ime_cursor,
    }) = ime_preedit
    {
        let split = split_byte.min(line.len());
        let preedit_len = preedit.len();
        let caret_in_preedit = if let Some((byte_pos, _)) = ime_cursor {
            let mut clamped = byte_pos.min(preedit_len);
            while clamped > 0 && !preedit.is_char_boundary(clamped) {
                clamped -= 1;
            }
            clamped
        } else {
            preedit_len
        };
        let exp_start = byte_map.get(split).copied().unwrap_or(expanded_line.len());
        let exp_caret = byte_map
            .get(split + caret_in_preedit)
            .copied()
            .unwrap_or(expanded_line.len());
        let exp_end = byte_map
            .get(split + preedit_len)
            .copied()
            .unwrap_or(expanded_line.len());
        let sx = shaped_x_at_byte(&shaped, exp_start, scale);
        let cx = shaped_x_at_byte(&shaped, exp_caret, scale);
        let ex = shaped_x_at_byte(&shaped, exp_end, scale);
        (Some(split), preedit_len, Some((sx, cx, ex)))
    } else {
        (None, 0, None)
    };

    let char_x: Vec<f32> = raw_char_bytes
        .into_iter()
        .map(|raw_b| {
            let combined_b = match ime_split {
                Some(split) if raw_b > split => raw_b + ime_len,
                _ => raw_b,
            };
            let exp_b = byte_map
                .get(combined_b)
                .copied()
                .unwrap_or(expanded_line.len());
            shaped_x_at_byte(&shaped, exp_b, scale)
        })
        .collect();

    ShapedLineLayout {
        char_x,
        col_advance,
        ime_x,
    }
}

impl UiWidget for CodeEditorDesc {
    type State = CodeEditorState;

    fn claims_pointer_drag(&self) -> bool {
        true
    }

    fn initial_state(&self) -> Self::State {
        let use_prehighlighted = self.uses_read_only_prehighlighted_slice();
        let mut state = if !use_prehighlighted {
            if let Some(ref initial) = self.initial_source {
                CodeEditorState::new(initial.as_ref())
            } else if !self.lines.is_empty() {
                CodeEditorState::new(self.lines.join("\n"))
            } else {
                CodeEditorState::default()
            }
        } else {
            CodeEditorState::default()
        };
        if !use_prehighlighted && (self.initial_source.is_some() || self.source_epoch != 0) {
            state.synced_source_epoch = Some(self.source_epoch);
        }
        if !use_prehighlighted {
            state.highlight_cache.set_language(self.language);
        }
        let max_line = if use_prehighlighted {
            self.lines.len().saturating_sub(1)
        } else {
            state.line_count().saturating_sub(1)
        };
        state.cursor_line = self.cursor_line.min(max_line);
        let max_col = if use_prehighlighted {
            self.lines
                .get(state.cursor_line)
                .map_or(0, |l| l.chars().count())
        } else {
            state
                .line_str(state.cursor_line)
                .map_or(0, |l| l.chars().count())
        };
        state.cursor_col = self.cursor_col.min(max_col);
        state.selection = self.selection_range.or_else(|| {
            self.selection
                .map(|(s, e)| ((state.cursor_line, s), (state.cursor_line, e)))
        });
        state.read_only = self.read_only;
        state.search_matches = self.search_matches.clone();
        state.active_match = self.active_match;
        state.ime_preedit = self.ime_preedit.clone();
        state.ime_cursor = self.ime_cursor;
        if let Some(strategy) = self.wrap_mode.strategy() {
            state.set_wrap_strategy(strategy);
        }
        state.scroll_x = if self.wrap_mode.is_enabled() {
            0.0
        } else if self.scroll.x.is_finite() {
            self.scroll.x.max(0.0)
        } else {
            0.0
        };
        state.scroll_y = if self.scroll.y.is_finite() {
            self.scroll.y.max(0.0)
        } else {
            0.0
        };
        if self.font_size.is_finite() && self.font_size > 0.0 {
            state.font_size = self.font_size;
        }
        if self.line_height.is_finite() && self.line_height > 0.0 {
            state.line_height = self.line_height;
        }
        state.zoom = self.effective_zoom();
        state
    }

    fn sync_state(&self, state: &mut Self::State) {
        let use_prehighlighted = self.uses_read_only_prehighlighted_slice();
        state.read_only = self.read_only;
        if self.font_size.is_finite() && self.font_size > 0.0 {
            state.font_size = self.font_size;
        }
        if self.line_height.is_finite() && self.line_height > 0.0 {
            state.line_height = self.line_height;
        }
        state.zoom = self.effective_zoom();
        if let Some(strategy) = self.wrap_mode.strategy() {
            state.set_wrap_strategy(strategy);
        }
        if self.wrap_mode.is_enabled() {
            state.scroll_x = 0.0;
        }
        if use_prehighlighted {
            // 只读外部预高亮可见切片快速路径：免除整窗 `lines.join("\n")` 重拼与词法高亮缓存全量失效，
            // 且在软换行开启时仍一致锁定 `scroll_x = 0.0`。
            if !state.source.is_empty() {
                state.source.clear();
            }
            let max_line = self.lines.len().saturating_sub(1);
            state.cursor_line = self.cursor_line.min(max_line);
            let max_col = self
                .lines
                .get(state.cursor_line)
                .map_or(0, |l| l.chars().count());
            state.cursor_col = self.cursor_col.min(max_col);
            state.selection = self.selection_range.or_else(|| {
                self.selection
                    .map(|(s, e)| ((state.cursor_line, s), (state.cursor_line, e)))
            });
            state.scroll_x = if self.wrap_mode.is_enabled() {
                0.0
            } else if self.scroll.x.is_finite() {
                self.scroll.x.max(0.0)
            } else {
                0.0
            };
            state.scroll_y = if self.scroll.y.is_finite() {
                self.scroll.y.max(0.0)
            } else {
                0.0
            };
            state.drag_selecting = false;
            state.drag_anchor = None;
            state.ime_preedit = None;
            state.ime_cursor = None;
            state.search_matches = self.search_matches.clone();
            state.active_match = self.active_match;
            return;
        }
        state.highlight_cache.set_language(self.language);
        let uses_epoch_sync = self.initial_source.is_some()
            || self.source_epoch != 0
            || state.synced_source_epoch.is_some();
        if uses_epoch_sync {
            if state.synced_source_epoch != Some(self.source_epoch) {
                let new_source = if let Some(ref initial) = self.initial_source {
                    initial.as_ref().to_owned()
                } else {
                    self.lines.join("\n")
                };
                let selection = self.selection_range.or_else(|| {
                    self.selection
                        .map(|(s, e)| ((self.cursor_line, s), (self.cursor_line, e)))
                });
                state.reset_for_source_epoch(
                    self.source_epoch,
                    new_source,
                    self.cursor_line,
                    self.cursor_col,
                    selection,
                    self.search_matches.clone(),
                    self.active_match,
                    if self.wrap_mode.is_enabled() {
                        Vec2::new(0.0, self.scroll.y)
                    } else {
                        self.scroll
                    },
                );
            } else if self.search_matches_explicit {
                // 同代际下仅在宿主显式通过 `with_search_matches` 传入外部查找高亮时同步，不干扰内部 `state.find()`。
                if state.search_matches != self.search_matches {
                    state.search_matches = self.search_matches.clone();
                }
                state.active_match = self.active_match;
            }
        } else if self.read_only && !self.lines.is_empty() {
            let unchanged = state
                .source
                .split('\n')
                .eq(self.lines.iter().map(String::as_str));
            if !unchanged {
                state.source = self.lines.join("\n");
                let max_line = state.line_count().saturating_sub(1);
                state.cursor_line = self.cursor_line.min(max_line);
                let max_col = state
                    .line_str(state.cursor_line)
                    .map_or(0, |l| l.chars().count());
                state.cursor_col = self.cursor_col.min(max_col);
                state.selection = None;
                state.scroll_x = 0.0;
                state.scroll_y = 0.0;
                state.drag_selecting = false;
                state.drag_anchor = None;
                state.ime_preedit = None;
                state.ime_cursor = None;
                state.search_matches.clear();
                state.active_match = None;
                state.highlight_cache.invalidate_from_line(0);
                state.invalidate_wrap_layout();
            }
            if self.search_matches_explicit {
                if state.search_matches != self.search_matches {
                    state.search_matches = self.search_matches.clone();
                }
                state.active_match = self.active_match;
            }
        } else {
            if state.source.is_empty() && !self.lines.is_empty() {
                state.source = self.lines.join("\n");
                state.invalidate_wrap_layout();
            }
            if self.search_matches_explicit {
                if state.search_matches != self.search_matches {
                    state.search_matches = self.search_matches.clone();
                }
                state.active_match = self.active_match;
            }
        }
        // 软换行开启且描述符已有有效宽度时在 `sync_state` 预热主缓存，保障静帧零重建。
        if let Some(strategy) = self.wrap_mode.strategy()
            && self.rect.width().is_finite()
            && self.rect.width() > 0.0
        {
            let max_cols = self.effective_wrap_max_cols(self.rect.width(), state.line_count());
            let _ = state.ensure_wrap_layout(max_cols, strategy);
        }
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(320.0), self.rect.height().max(180.0))
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            let read_only = self.read_only || state.read_only;
            if let Some(strategy) = self.wrap_mode.strategy() {
                state.set_wrap_strategy(strategy);
            }
            let wrap_enabled = self.wrap_mode.is_enabled();
            let word_wrap = wrap_enabled && !self.uses_read_only_prehighlighted_slice();
            let wrap_max_cols = |state: &CodeEditorState| -> usize {
                self.effective_wrap_max_cols(rect.width(), state.line_count())
            };
            let ensure_visible = |state: &mut CodeEditorState| {
                if word_wrap {
                    let max_cols = wrap_max_cols(state);
                    state.ensure_cursor_visible_wrapped(rect, max_cols);
                } else {
                    let gutter_w = self.effective_gutter_width(rect.width(), state.line_count());
                    state.ensure_cursor_visible_with_gutter(rect, gutter_w);
                    if wrap_enabled {
                        state.scroll_x = 0.0;
                    }
                }
            };
            match event {
                WidgetInputEvent::PointerDown {
                    pos,
                    click_count,
                    shift,
                    ..
                } => {
                    let _ = state.cancel_ime();
                    let gutter_w = self.effective_gutter_width(rect.width(), state.line_count());
                    let (line, col, trailing) = if word_wrap {
                        let max_cols = wrap_max_cols(state);
                        state.hit_test_wrapped_with_gutter(rect, *pos, gutter_w, max_cols)
                    } else {
                        let (l, c) = state.hit_test_line_col_with_gutter(rect, *pos, gutter_w);
                        (l, c, false)
                    };
                    if *click_count >= 3 {
                        state.select_line(line);
                        state.drag_selecting = false;
                        state.drag_anchor = None;
                    } else if *click_count == 2 {
                        state.select_word_at(line, col);
                        state.drag_selecting = false;
                        state.drag_anchor = None;
                    } else {
                        state.move_cursor_to(line, col, *shift);
                        state.cursor_wrap_end = trailing;
                        state.drag_selecting = true;
                        state.drag_anchor = if *shift {
                            state.selection.map(|(a, _)| a).or(Some((line, col)))
                        } else {
                            Some((line, col))
                        };
                    }
                    ensure_visible(state);
                    true
                }
                WidgetInputEvent::PointerDrag { pos } => {
                    if !state.drag_selecting {
                        return WidgetReduceOutcome::ignored();
                    }
                    let gutter_w = self.effective_gutter_width(rect.width(), state.line_count());
                    let (line, col, trailing) = if word_wrap {
                        let max_cols = wrap_max_cols(state);
                        state.hit_test_wrapped_with_gutter(rect, *pos, gutter_w, max_cols)
                    } else {
                        let (l, c) = state.hit_test_line_col_with_gutter(rect, *pos, gutter_w);
                        (l, c, false)
                    };
                    let anchor = state
                        .drag_anchor
                        .unwrap_or((state.cursor_line, state.cursor_col));
                    state.cursor_line = line;
                    state.cursor_col = col;
                    state.cursor_wrap_end = trailing;
                    state.preferred_visual_col = None;
                    state.selection = if anchor == (line, col) {
                        None
                    } else {
                        Some((anchor, (line, col)))
                    };
                    ensure_visible(state);
                    true
                }
                WidgetInputEvent::PointerUp { .. } => {
                    if state.drag_selecting {
                        state.drag_selecting = false;
                        state.drag_anchor = None;
                        true
                    } else {
                        false
                    }
                }
                WidgetInputEvent::Wheel { delta } => {
                    let prev_x = state.scroll_x;
                    let prev_y = state.scroll_y;
                    if word_wrap {
                        state.scroll_x = 0.0;
                        if delta.y.abs() > 1e-4 {
                            let max_cols = wrap_max_cols(state);
                            state.scroll_by_lines_wrapped(-delta.y * 3.0, rect.height(), max_cols);
                        }
                    } else {
                        if delta.y.abs() > 1e-4 {
                            state.scroll_by_lines(-delta.y * 3.0, rect.height());
                        }
                        if wrap_enabled {
                            state.scroll_x = 0.0;
                        } else if delta.x.abs() > 1e-4 {
                            let eff_font =
                                state.font_size * crate::sanitize_widget_zoom(state.zoom);
                            state.scroll_by_x(-delta.x * monospace_col_advance(eff_font) * 4.0);
                        }
                    }
                    (state.scroll_x - prev_x).abs() > 1e-4 || (state.scroll_y - prev_y).abs() > 1e-4
                }
                WidgetInputEvent::TextInput(text) => {
                    if read_only || text.is_empty() {
                        return WidgetReduceOutcome::ignored();
                    }
                    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
                    if normalized
                        .chars()
                        .all(|c| c.is_control() && c != '\n' && c != '\t')
                    {
                        return WidgetReduceOutcome::ignored();
                    }
                    let changed = state.insert_text(&normalized);
                    if changed {
                        ensure_visible(state);
                    }
                    changed
                }
                WidgetInputEvent::ImePreedit { text, cursor } => {
                    if read_only {
                        return WidgetReduceOutcome::ignored();
                    }
                    let changed = state.set_ime_preedit(text.clone(), cursor.map(|c| (c, c)));
                    if changed {
                        ensure_visible(state);
                    }
                    changed
                }
                WidgetInputEvent::ImeCommit(text) => {
                    if read_only {
                        return WidgetReduceOutcome::ignored();
                    }
                    let changed = state.commit_ime(text);
                    if changed {
                        ensure_visible(state);
                    }
                    changed
                }
                WidgetInputEvent::ImeCancel => state.cancel_ime(),
                WidgetInputEvent::Paste(text) => {
                    if !read_only && !text.is_empty() {
                        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
                        if state.insert_text(&normalized) {
                            ensure_visible(state);
                        }
                    }
                    true
                }
                WidgetInputEvent::Command { id, .. } => {
                    use unbound_input::commands::builtin_commands;
                    match id.as_str() {
                        builtin_commands::TEXT_SELECT_ALL => {
                            state.select_all();
                            true
                        }
                        builtin_commands::TEXT_COPY => {
                            if let Some(text) = state.selected_text() {
                                return WidgetReduceOutcome::with_intent(
                                    WidgetIntent::ClipboardCopy(text),
                                );
                            }
                            true
                        }
                        builtin_commands::TEXT_CUT => {
                            if !read_only {
                                if let Some(text) = state.cut_selected_text() {
                                    ensure_visible(state);
                                    return WidgetReduceOutcome::with_intent(
                                        WidgetIntent::ClipboardCopy(text),
                                    );
                                }
                            }
                            true
                        }
                        builtin_commands::TEXT_PASTE => true,
                        builtin_commands::TEXT_UNDO => {
                            if !read_only && state.undo() {
                                ensure_visible(state);
                            }
                            true
                        }
                        builtin_commands::TEXT_REDO => {
                            if !read_only && state.redo() {
                                ensure_visible(state);
                            }
                            true
                        }
                        _ => false,
                    }
                }
                // shortcut-gate: allow: L0 代码编辑器原生文本编辑与光标移动
                WidgetInputEvent::KeyDown(chord) => match chord.key {
                    KeyName::Named("ArrowLeft") => {
                        state.move_left(chord.shift);
                        ensure_visible(state);
                        true
                    }
                    KeyName::Named("ArrowRight") => {
                        state.move_right(chord.shift);
                        ensure_visible(state);
                        true
                    }
                    KeyName::Named("ArrowUp") => {
                        if word_wrap {
                            let max_cols = wrap_max_cols(state);
                            state.move_up_wrapped(max_cols, chord.shift);
                        } else {
                            state.move_up(chord.shift);
                        }
                        ensure_visible(state);
                        true
                    }
                    KeyName::Named("ArrowDown") => {
                        if word_wrap {
                            let max_cols = wrap_max_cols(state);
                            state.move_down_wrapped(max_cols, chord.shift);
                        } else {
                            state.move_down(chord.shift);
                        }
                        ensure_visible(state);
                        true
                    }
                    KeyName::Named("Home") => {
                        if word_wrap {
                            let max_cols = wrap_max_cols(state);
                            state.move_line_start_wrapped(max_cols, chord.shift);
                        } else {
                            state.move_line_start(chord.shift);
                        }
                        ensure_visible(state);
                        true
                    }
                    KeyName::Named("End") => {
                        if word_wrap {
                            let max_cols = wrap_max_cols(state);
                            state.move_line_end_wrapped(max_cols, chord.shift);
                        } else {
                            state.move_line_end(chord.shift);
                        }
                        ensure_visible(state);
                        true
                    }
                    KeyName::Named("PageUp") => {
                        if word_wrap {
                            let max_cols = wrap_max_cols(state);
                            state.page_up_wrapped(rect.height(), max_cols, chord.shift);
                        } else {
                            state.page_up(rect.height(), chord.shift);
                        }
                        ensure_visible(state);
                        true
                    }
                    KeyName::Named("PageDown") => {
                        if word_wrap {
                            let max_cols = wrap_max_cols(state);
                            state.page_down_wrapped(rect.height(), max_cols, chord.shift);
                        } else {
                            state.page_down(rect.height(), chord.shift);
                        }
                        ensure_visible(state);
                        true
                    }
                    KeyName::Named("Enter") => {
                        if !read_only && state.insert_text("\n") {
                            ensure_visible(state);
                            true
                        } else {
                            false
                        }
                    }
                    KeyName::Named("Tab") => {
                        if !read_only && state.insert_text("    ") {
                            ensure_visible(state);
                            true
                        } else {
                            false
                        }
                    }
                    KeyName::Named("Backspace") => {
                        if !read_only && state.backspace() {
                            ensure_visible(state);
                            true
                        } else {
                            false
                        }
                    }
                    KeyName::Named("Delete") => {
                        if !read_only && state.delete_forward() {
                            ensure_visible(state);
                            true
                        } else {
                            false
                        }
                    }
                    _ => false,
                },
                _ => false,
            }
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        desc.cursor_line = state.cursor_line;
        desc.cursor_col = state.cursor_col;
        desc.selection_range = state.selection;
        desc.selection = state.selection.and_then(|(a, b)| {
            let (s, e) = if a <= b { (a, b) } else { (b, a) };
            (s.0 == state.cursor_line && e.0 == state.cursor_line).then_some((s.1, e.1))
        });
        desc.matching_bracket = state.find_matching_bracket();
        desc.read_only = state.read_only || self.read_only;
        desc.search_match_count = state.search_matches.len();
        desc.search_matches = state.search_matches.clone();
        desc.active_match = state.active_match;
        desc.ime_preedit = state.ime_preedit.clone();
        desc.ime_cursor = state.ime_cursor;
        desc.scroll = Vec2::new(state.scroll_x, state.scroll_y);
        desc.font_size = state.font_size;
        desc.line_height = state.line_height;
        desc.zoom = state.zoom;

        let use_prehighlighted = desc.uses_read_only_prehighlighted_slice();
        let use_state_source =
            !use_prehighlighted && (!state.source.is_empty() || self.lines.is_empty());
        let total_lines = if use_prehighlighted {
            self.lines.len()
        } else if !state.source.is_empty() {
            state.line_count()
        } else if !self.lines.is_empty() {
            self.lines.len()
        } else {
            self.line_count.max(1)
        };
        desc.line_count = total_lines;

        let zoom = desc.effective_zoom();
        let eff_font_size = desc.effective_font_size();
        let line_h = desc.effective_line_height_for_rect(rect.height());
        let pad_y = desc.effective_padding_y();
        let text_gap_x = desc.effective_text_gap_x();
        let clip_inset = desc.effective_clip_inset();
        let gutter_w = desc.effective_gutter_width(rect.width(), total_lines);
        let scroll_y = if desc.scroll.y.is_finite() {
            desc.scroll.y.max(0.0)
        } else {
            0.0
        };
        let scroll_x = if desc.wrap_mode.is_enabled() {
            desc.scroll.x = 0.0;
            0.0
        } else if desc.scroll.x.is_finite() {
            desc.scroll.x.max(0.0)
        } else {
            0.0
        };
        if let Some(strategy) = desc.wrap_mode.strategy()
            && !use_prehighlighted
        {
            desc.scroll.x = 0.0;
            let max_cols = desc.effective_wrap_max_cols(rect.width(), total_lines);
            let owned_source;
            let source_str: &str = if use_state_source {
                &state.source
            } else {
                owned_source = self.lines.join("\n");
                &owned_source
            };
            let emit_guard;
            let owned_layout;
            let layout: &SoftWrapLayout = if use_state_source {
                if let Some(cached) = state.cached_wrap_layout()
                    && cached.max_cols() == max_cols
                    && cached.strategy() == strategy
                {
                    cached
                } else {
                    emit_guard = state.ensure_emit_wrap_cache(max_cols, strategy);
                    &emit_guard.layout
                }
            } else {
                owned_layout = SoftWrapLayout::new(source_str, max_cols, strategy);
                &owned_layout
            };

            // 光标行若存在活动 `ime_preedit`，在临时虚拟行上局部重折行且不污染主缓存。
            let ime_virtual: Option<(VirtualImeWrap, SoftWrapImeOverride)> = desc
                .ime_preedit
                .as_deref()
                .filter(|preedit| !preedit.is_empty())
                .map(|preedit| {
                    let cursor_raw_line = if source_str.is_empty() {
                        ""
                    } else {
                        source_str.split('\n').nth(desc.cursor_line).unwrap_or("")
                    };
                    let vwrap = layout.wrap_virtual_line(
                        cursor_raw_line,
                        desc.cursor_col,
                        preedit,
                        desc.ime_cursor,
                    );
                    let cursor_line_vstart = layout.visual_row_start(desc.cursor_line);
                    let orig_sub_count = layout.visual_row_count(desc.cursor_line);
                    let virtual_sub_count = vwrap.sub_lines.len().max(1);
                    let row_delta = virtual_sub_count as isize - orig_sub_count as isize;
                    let caret_vrow = cursor_line_vstart + vwrap.caret_sub_line;
                    let caret_sub = vwrap
                        .sub_lines
                        .get(vwrap.caret_sub_line)
                        .copied()
                        .unwrap_or(VisualSubLine::EMPTY);
                    let caret_local_col = vwrap
                        .caret_char
                        .saturating_sub(caret_sub.char_start)
                        .min(caret_sub.char_len());
                    let (pre_s, pre_e) = vwrap.preedit_char_range;
                    let mut underline_segments = Vec::new();
                    for (si, sub) in vwrap.sub_lines.iter().enumerate() {
                        let seg_s = pre_s.max(sub.char_start);
                        let seg_e = pre_e.min(sub.char_end);
                        if seg_s < seg_e {
                            underline_segments.push((
                                cursor_line_vstart + si,
                                seg_s - sub.char_start,
                                seg_e - sub.char_start,
                            ));
                        }
                    }
                    let ov = SoftWrapImeOverride {
                        cursor_line: desc.cursor_line,
                        cursor_line_vstart,
                        virtual_sub_count,
                        row_delta,
                        caret_vrow,
                        caret_local_col,
                        underline_segments,
                    };
                    (vwrap, ov)
                });

            let map_vrow = |vrow: usize| -> Option<(usize, usize, bool)> {
                if let Some((_, ref ov)) = ime_virtual {
                    if vrow < ov.cursor_line_vstart {
                        layout
                            .visual_to_logical(vrow)
                            .map(|(li, si)| (li, si, false))
                    } else if vrow < ov.cursor_line_vstart + ov.virtual_sub_count {
                        Some((ov.cursor_line, vrow - ov.cursor_line_vstart, true))
                    } else {
                        let base_vrow = vrow.saturating_add_signed(-ov.row_delta);
                        layout
                            .visual_to_logical(base_vrow)
                            .map(|(li, si)| (li, si, false))
                    }
                } else {
                    layout
                        .visual_to_logical(vrow)
                        .map(|(li, si)| (li, si, false))
                }
            };

            let total_vrows = if let Some((_, ref ov)) = ime_virtual {
                layout
                    .total_visual_lines()
                    .saturating_add_signed(ov.row_delta)
                    .max(1)
            } else {
                layout.total_visual_lines().max(1)
            };
            let (first_vrow, end_vrow) = visible_line_range_with_padding(
                rect.height(),
                scroll_y,
                desc.effective_line_height_unclamped(),
                pad_y,
                total_vrows,
            );

            let first_logical = map_vrow(first_vrow).map_or(0, |(li, _, _)| li);
            let last_logical =
                map_vrow(end_vrow.saturating_sub(1)).map_or(first_logical, |(li, _, _)| li);
            let logical_slice: Vec<&str> = if source_str.is_empty() {
                vec![""]
            } else {
                source_str
                    .split('\n')
                    .skip(first_logical)
                    .take(last_logical.saturating_sub(first_logical) + 1)
                    .collect()
            };

            let text_origin_x = rect.origin.x + gutter_w + text_gap_x;
            let clip_left = rect.origin.x + gutter_w + clip_inset;
            let clip_right = (rect.max().x - clip_inset).max(clip_left);
            let line_num_font_size = desc.effective_line_number_font_size();
            let mut buckets: Vec<(unbound_theme::Token, Vec<GlyphQuad>)> = Vec::with_capacity(8);
            let vis_count = end_vrow.saturating_sub(first_vrow);
            let mut visible_sublines: Vec<&str> = vec![""; vis_count];
            let mut shaped_sublines: Vec<Option<ShapedLineLayout>> = vec![None; vis_count];
            type LineTokenRanges = Vec<(core::ops::Range<usize>, unbound_theme::Token)>;
            let mut cached_line_tokens: Option<(usize, LineTokenRanges)> = None;

            for vrow in first_vrow..end_vrow {
                let offset = vrow - first_vrow;
                let Some((logical_line, sub_idx, is_virtual_cursor_line)) = map_vrow(vrow) else {
                    continue;
                };
                let raw_line = logical_line
                    .checked_sub(first_logical)
                    .and_then(|off| logical_slice.get(off).copied())
                    .unwrap_or("");
                let (sub, sub_text) =
                    if is_virtual_cursor_line && let Some((ref vwrap, _)) = ime_virtual {
                        let s = vwrap
                            .sub_lines
                            .get(sub_idx)
                            .copied()
                            .unwrap_or(VisualSubLine::EMPTY);
                        let txt = vwrap.combined.get(s.byte_start..s.byte_end).unwrap_or("");
                        (s, txt)
                    } else {
                        let s = layout
                            .sub_lines(logical_line)
                            .get(sub_idx)
                            .copied()
                            .unwrap_or(VisualSubLine::EMPTY);
                        let txt = raw_line.get(s.byte_start..s.byte_end).unwrap_or("");
                        (s, txt)
                    };
                visible_sublines[offset] = sub_text;

                let y = rect.origin.y + pad_y + vrow as f32 * line_h - scroll_y;
                if y + line_h < rect.origin.y || y > rect.max().y {
                    continue;
                }

                // 仅在逻辑行首条视觉子行绘制行号，折行续行行号槽留空（`None`）。
                if sub_idx == 0
                    && let Some(display_num) = desc.display_line_number(logical_line)
                {
                    let num_r = Rect::new(
                        rect.origin.x + clip_inset,
                        y,
                        (gutter_w - clip_inset * 2.0).max(8.0 * zoom),
                        line_h,
                    );
                    let num_quads = text_ctx.shape_line_monospace(
                        &format!("{display_num}"),
                        num_r,
                        line_num_font_size,
                        400,
                        AlignX::Right,
                        AlignY::Middle,
                    );
                    push_code_editor_token_quads(
                        &mut buckets,
                        unbound_theme::Token::TEXT_SECONDARY,
                        num_quads,
                    );
                }

                // 每个可见逻辑行仅计算一次词法高亮，按子行字节区间切片复用。
                let needs_tokens = cached_line_tokens
                    .as_ref()
                    .is_none_or(|(li, _)| *li != logical_line);
                if needs_tokens {
                    let line_state = state.highlight_cache.line_state(logical_line);
                    let raw_ranges = collect_code_line_token_ranges(
                        None,
                        desc.highlighter.as_ref(),
                        desc.language,
                        line_state,
                        logical_line,
                        raw_line,
                    );
                    let ranges = if is_virtual_cursor_line && let Some((ref vwrap, _)) = ime_virtual
                    {
                        let (pre_b_start, pre_b_end) = vwrap.preedit_byte_range;
                        let pre_len = pre_b_end.saturating_sub(pre_b_start);
                        let mut remapped = Vec::with_capacity(raw_ranges.len() + 2);
                        for (r, tok) in raw_ranges {
                            if r.end <= pre_b_start {
                                remapped.push((r, tok));
                            } else if r.start >= pre_b_start {
                                remapped.push(((r.start + pre_len)..(r.end + pre_len), tok));
                            } else {
                                if r.start < pre_b_start {
                                    remapped.push((r.start..pre_b_start, tok));
                                }
                                if pre_b_start < r.end {
                                    remapped
                                        .push(((pre_b_start + pre_len)..(r.end + pre_len), tok));
                                }
                            }
                        }
                        if pre_b_start < pre_b_end {
                            remapped
                                .push((pre_b_start..pre_b_end, unbound_theme::Token::CODE_TEXT));
                        }
                        remapped
                    } else {
                        raw_ranges
                    };
                    cached_line_tokens = Some((logical_line, ranges));
                }
                let sub_ranges: Vec<(core::ops::Range<usize>, unbound_theme::Token)> =
                    cached_line_tokens
                        .as_ref()
                        .map(|(_, ranges)| {
                            ranges
                                .iter()
                                .filter_map(|(r, tok)| {
                                    let s = r.start.max(sub.byte_start);
                                    let e = r.end.min(sub.byte_end);
                                    (s < e)
                                        .then(|| ((s - sub.byte_start)..(e - sub.byte_start), *tok))
                                })
                                .collect()
                        })
                        .unwrap_or_default();

                let shaped = shape_code_subline_from_ranges(
                    text_ctx,
                    &mut buckets,
                    sub_text,
                    &sub_ranges,
                    text_origin_x,
                    0.0,
                    y,
                    line_h,
                    eff_font_size,
                    clip_left,
                    clip_right,
                );
                shaped_sublines[offset] = Some(shaped);
            }

            let wrap_view = SoftWrapRenderView {
                layout,
                first_vrow,
                end_vrow,
                cursor_wrap_end: state.cursor_wrap_end,
                visible_sublines: &visible_sublines,
                shaped_sublines: &shaped_sublines,
                ime_override: ime_virtual.as_ref().map(|(_, ov)| ov),
            };
            return render_code_editor_with_soft_wrap(
                node,
                &desc,
                control,
                &buckets,
                text_ctx.caret_blink_visible,
                &wrap_view,
            );
        }

        let (first_line, end_line) = visible_line_range_with_padding(
            rect.height(),
            scroll_y,
            desc.effective_line_height_unclamped(),
            pad_y,
            total_lines,
        );

        // 仅切片当前视口内可见行（O(视口行数)，禁止整文档 collect）。
        let visible_lines: Vec<&str> = if use_state_source {
            if state.source.is_empty() {
                if first_line == 0 {
                    vec![""]
                } else {
                    Vec::new()
                }
            } else {
                state
                    .source
                    .split('\n')
                    .skip(first_line)
                    .take(end_line.saturating_sub(first_line))
                    .collect()
            }
        } else {
            let slice_start = first_line.min(self.lines.len());
            let slice_end = end_line.min(self.lines.len());
            self.lines[slice_start..slice_end]
                .iter()
                .map(String::as_str)
                .collect()
        };

        let text_origin_x = rect.origin.x + gutter_w + text_gap_x;
        let clip_left = rect.origin.x + gutter_w + clip_inset;
        let clip_right = (rect.max().x - clip_inset).max(clip_left);
        let line_num_font_size = desc.effective_line_number_font_size();
        let mut buckets: Vec<(unbound_theme::Token, Vec<GlyphQuad>)> = Vec::with_capacity(8);
        let mut shaped_layouts: Vec<Option<ShapedLineLayout>> = vec![None; visible_lines.len()];

        for (offset, &raw_line) in visible_lines.iter().enumerate() {
            let line_idx = first_line + offset;
            let y = rect.origin.y + pad_y + line_idx as f32 * line_h - scroll_y;
            if y + line_h < rect.origin.y || y > rect.max().y {
                continue;
            }
            // 行号槽数字（支持 `start_line` 与 `line_numbers` 续行留空，统一走等宽塑形）。
            if let Some(display_num) = desc.display_line_number(line_idx) {
                let num_r = Rect::new(
                    rect.origin.x + clip_inset,
                    y,
                    (gutter_w - clip_inset * 2.0).max(8.0 * zoom),
                    line_h,
                );
                let num_quads = text_ctx.shape_line_monospace(
                    &format!("{display_num}"),
                    num_r,
                    line_num_font_size,
                    400,
                    AlignX::Right,
                    AlignY::Middle,
                );
                push_code_editor_token_quads(
                    &mut buckets,
                    unbound_theme::Token::TEXT_SECONDARY,
                    num_quads,
                );
            }

            let prehighlighted_line = if use_prehighlighted {
                Some(
                    desc.prehighlighted_spans
                        .as_deref()
                        .and_then(|rows| rows.get(line_idx))
                        .map_or(&[][..], Vec::as_slice),
                )
            } else {
                None
            };
            let line_state = if use_prehighlighted {
                unbound_text::syntax::LineHighlightState::default()
            } else {
                state.highlight_cache.line_state(line_idx)
            };
            // 光标行若存在活动 IME 预编辑文本，则在光标列处内联拼接后整行连续等宽塑形。
            let ime_inline = if line_idx == desc.cursor_line {
                desc.ime_preedit
                    .as_deref()
                    .filter(|preedit| !preedit.is_empty())
                    .map(|preedit| {
                        let split_byte = raw_line
                            .char_indices()
                            .nth(desc.cursor_col)
                            .map_or(raw_line.len(), |(b, _)| b);
                        ImeInlinePreedit {
                            split_byte,
                            text: preedit,
                            cursor: desc.ime_cursor,
                        }
                    })
            } else {
                None
            };
            let layout = shape_highlighted_code_line(
                text_ctx,
                &mut buckets,
                prehighlighted_line,
                desc.highlighter.as_ref(),
                desc.language,
                line_state,
                line_idx,
                raw_line,
                ime_inline,
                text_origin_x,
                scroll_x,
                y,
                line_h,
                eff_font_size,
                clip_left,
                clip_right,
            );
            shaped_layouts[offset] = Some(layout);
        }

        render_code_editor_with_shaped_lines(
            node,
            &desc,
            control,
            &buckets,
            text_ctx.caret_blink_visible,
            |idx| {
                idx.checked_sub(first_line)
                    .and_then(|off| visible_lines.get(off).copied())
            },
            |idx| {
                idx.checked_sub(first_line)
                    .and_then(|off| shaped_layouts.get(off))
                    .and_then(Option::as_ref)
            },
        )
    }
}

impl UiWidget for PaginationDesc {
    type State = PaginationState;

    fn initial_state(&self) -> Self::State {
        PaginationState::new(self.current_page)
    }

    fn sync_state(&self, state: &mut Self::State) {
        let target = self.current_page.clamp(1, self.total_pages.max(1));
        if state.page != target {
            state.page = target;
        }
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(260.0), self.rect.height().max(36.0))
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            if let WidgetInputEvent::PointerDown { pos, .. } = event {
                let total_slots = PAGINATION_TOTAL_SLOTS;
                let mut desc = self.clone();
                desc.rect = rect;
                if state.page >= 1 {
                    desc.current_page = state.page.clamp(1, desc.total_pages.max(1));
                }
                let slots = desc.visible_slots();
                for idx in 0..total_slots {
                    if !desc.is_slot_visible(idx) {
                        continue;
                    }
                    let r = desc.slot_rect(idx);
                    if r.contains_point(*pos) {
                        if idx == 0 {
                            state.page = desc.current_page.saturating_sub(1).max(1);
                            return WidgetReduceOutcome::consumed();
                        } else if idx == total_slots - 1 {
                            state.page = (desc.current_page + 1).min(desc.total_pages.max(1));
                            return WidgetReduceOutcome::consumed();
                        } else if let Some(p) = slots[idx - 1] {
                            state.page = p;
                            return WidgetReduceOutcome::consumed();
                        }
                    }
                }
            }
            false
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        if state.page >= 1 {
            desc.current_page = state.page.clamp(1, desc.total_pages.max(1));
        }
        let mut glyphs = Vec::new();
        if desc.style == PaginationStyle::Numbers {
            let slots = desc.visible_slots();
            let total_slots = PAGINATION_TOTAL_SLOTS;
            for idx in 0..total_slots {
                if !desc.is_slot_visible(idx) {
                    continue;
                }
                let r = desc.slot_rect(idx);
                let txt = if idx == 0 {
                    "<".to_string()
                } else if idx == total_slots - 1 {
                    ">".to_string()
                } else if let Some(p) = slots[idx - 1] {
                    p.to_string()
                } else {
                    "...".to_string()
                };
                glyphs.extend(text_ctx.shape_line(
                    &txt,
                    r,
                    12.0,
                    500,
                    AlignX::Center,
                    AlignY::Middle,
                ));
            }
        }
        emit_pagination(node, &desc, control, &glyphs)
    }
}

impl UiWidget for TransferDesc {
    type State = TransferState;

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(320.0), self.rect.height().max(180.0))
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let (right_btn, left_btn) = desc.action_button_rects();
        let mut glyphs =
            text_ctx.shape_line(">", right_btn, 12.0, 600, AlignX::Center, AlignY::Middle);
        glyphs.extend(text_ctx.shape_line(
            "<",
            left_btn,
            12.0,
            600,
            AlignX::Center,
            AlignY::Middle,
        ));
        let pad = 6.0;
        let mid_w = 28.0;
        let pane_w = ((rect.width() - pad * 4.0 - mid_w) * 0.5).max(24.0);
        let left_hdr = Rect::new(
            rect.origin.x + pad + 8.0,
            rect.origin.y + pad + 4.0,
            (pane_w - 16.0).max(16.0),
            20.0,
        );
        let right_hdr = Rect::new(
            rect.origin.x + pad * 3.0 + pane_w + mid_w + 8.0,
            rect.origin.y + pad + 4.0,
            (pane_w - 16.0).max(16.0),
            20.0,
        );
        glyphs.extend(text_ctx.shape_line(
            &format!("Source ({})", desc.source_count),
            left_hdr,
            12.5,
            500,
            AlignX::Left,
            AlignY::Middle,
        ));
        glyphs.extend(text_ctx.shape_line(
            &format!("Target ({})", desc.target_count),
            right_hdr,
            12.5,
            500,
            AlignX::Left,
            AlignY::Middle,
        ));
        emit_transfer(node, &desc, control, &glyphs)
    }
}

impl UiWidget for PopconfirmDesc {
    type State = ();

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let m = text_ctx.measure_line(&self.title, 13.0, 500);
        Vec2::new(
            (m.x + 32.0).max(self.rect.width()).max(180.0),
            self.rect.height().max(84.0),
        )
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let title_r = Rect::new(
            rect.origin.x + 12.0,
            rect.origin.y + 10.0,
            (rect.width() - 24.0).max(0.0),
            22.0,
        );
        let mut glyphs = text_ctx.shape_line(
            &desc.title,
            title_r,
            13.0,
            500,
            AlignX::Left,
            AlignY::Middle,
        );
        let btn_w = 56.0_f32.min((rect.width() - 24.0) * 0.45);
        let btn_h = 22.0_f32.min(rect.height() * 0.4);
        let btn_y = rect.max().y - btn_h - 8.0;
        let confirm_r = Rect::new(rect.max().x - btn_w - 8.0, btn_y, btn_w, btn_h);
        let cancel_r = Rect::new(confirm_r.origin.x - btn_w - 6.0, btn_y, btn_w, btn_h);
        glyphs.extend(text_ctx.shape_line(
            &desc.cancel_label,
            cancel_r,
            11.5,
            500,
            AlignX::Center,
            AlignY::Middle,
        ));
        glyphs.extend(text_ctx.shape_line(
            &desc.confirm_label,
            confirm_r,
            11.5,
            500,
            AlignX::Center,
            AlignY::Middle,
        ));
        emit_popconfirm(node, &desc, control, &glyphs)
    }
}

impl UiWidget for TourDesc {
    type State = ();

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(320.0), self.rect.height().max(180.0))
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        if desc.target.is_empty() && desc.target_id.is_none() {
            desc.target = Rect::new(rect.origin.x + 16.0, rect.origin.y + 12.0, 96.0, 28.0);
        }
        let bubble_r = crate::tour::tour_bubble_rect(rect, desc.target);
        let title_r = Rect::new(
            bubble_r.origin.x + 16.0,
            bubble_r.origin.y + 6.0,
            (bubble_r.width() - 32.0).max(40.0),
            20.0,
        );
        let glyphs = text_ctx.shape_line(
            &desc.title,
            title_r,
            12.5,
            600,
            AlignX::Left,
            AlignY::Middle,
        );
        emit_tour(node, &desc, control, &glyphs)
    }
}

impl UiWidget for TimelineTrackDesc {
    type State = TimelineTrackState;

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(300.0), self.rect.height().max(96.0))
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let pad = 6.0;
        let lane_h = ((rect.height() - pad * 4.0) / 3.0).max(14.0);
        let mut glyphs = Vec::new();
        for (i, label) in ["Transform", "Opacity", "Camera"].iter().enumerate() {
            let lane_r = Rect::new(
                rect.origin.x + pad + 8.0,
                rect.origin.y + pad + i as f32 * (lane_h + pad),
                120.0,
                lane_h,
            );
            glyphs.extend(text_ctx.shape_line(
                label,
                lane_r,
                11.5,
                500,
                AlignX::Left,
                AlignY::Middle,
            ));
        }
        emit_timeline_track(node, &desc, control, &glyphs)
    }
}

impl UiWidget for SplitButtonDesc {
    type State = SplitButtonState;

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let m = text_ctx.measure_line(&self.label, 14.0, 500);
        Vec2::new((m.x + DROPDOWN_WIDTH + 32.0).max(120.0), 36.0)
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            if matches!(event, WidgetInputEvent::PointerDown { .. }) {
                state.menu_open = !state.menu_open;
                return WidgetReduceOutcome::consumed();
            }
            false
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let action_w = (rect.width() - DROPDOWN_WIDTH).max(0.0);
        let action_r = Rect::new(rect.origin.x, rect.origin.y, action_w, rect.height());
        let content_r = Rect::new(
            action_r.origin.x + 11.0,
            action_r.origin.y,
            (action_r.width() - 22.0).max(0.0),
            action_r.height(),
        );
        let glyphs = text_ctx.shape_line_ellipsized(
            &desc.label,
            content_r,
            14.0,
            400,
            AlignX::Left,
            AlignY::Middle,
        );
        emit_split_button_with_glyphs(node, &desc, state, control, &glyphs)
    }
}

impl UiWidget for ToggleButtonDesc {
    type State = ToggleButtonState;

    fn initial_state(&self) -> Self::State {
        ToggleButtonState::new(self.checked)
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let m = text_ctx.measure_line(&self.label, 14.0, 500);
        Vec2::new((m.x + 28.0).max(64.0), 36.0)
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            if matches!(event, WidgetInputEvent::PointerDown { .. }) {
                state.toggle();
                return WidgetReduceOutcome::with_intent(WidgetIntent::Toggle(state.checked));
            }
            false
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let inner_r = Rect::new(
            rect.origin.x + 6.0,
            rect.origin.y,
            (rect.width() - 12.0).max(0.0),
            rect.height(),
        );
        let glyphs = text_ctx.shape_line_ellipsized(
            &desc.label,
            inner_r,
            14.0,
            500,
            AlignX::Center,
            AlignY::Middle,
        );
        emit_toggle_button_with_glyphs(node, &desc, state, control, &glyphs)
    }
}

impl UiWidget for TreeTableDesc {
    type State = TreeTableState;

    fn layout_transition_snapshot(
        &self,
        rect: Rect,
        state: &Self::State,
    ) -> Option<crate::layout_transition::WidgetLayoutTransitionSnapshot> {
        let mut desc = self.clone();
        desc.rect = rect;
        Some(desc.layout_transition_snapshot(state))
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(400.0), self.rect.height().max(180.0))
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        match event {
            WidgetInputEvent::Command { id, .. } => {
                WidgetReduceOutcome::from_consumed(state.handle_command(id, &self.rows))
            }
            // shortcut-gate: allow: Space 无对应 CommandId，保持树表空格切换展开态
            WidgetInputEvent::KeyDown(chord) if chord.key == KeyName::Char(' ') => {
                WidgetReduceOutcome::from_consumed(state.handle_key("Space", &self.rows))
            }
            _ => WidgetReduceOutcome::ignored(),
        }
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let mut glyphs = Vec::new();
        let header_h = TREE_TABLE_HEADER_HEIGHT.min(rect.height());
        let mut col_x = rect.origin.x;
        for (c_idx, col) in desc.columns.iter().enumerate() {
            let col_w = state.column_width(c_idx, &desc.columns);
            let hdr_r = Rect::new(
                col_x + crate::tree_table::TREE_TABLE_HEADER_PAD_LEFT,
                rect.origin.y,
                TreeTableDesc::header_text_width(col_w),
                header_h,
            );
            glyphs.extend(text_ctx.shape_line_ellipsized(
                &col.title,
                hdr_r,
                12.5,
                600,
                AlignX::Left,
                AlignY::Middle,
            ));
            col_x += col_w;
        }
        let body_h = (rect.height() - header_h).max(0.0);
        let row_h = TREE_TABLE_ROW_HEIGHT.min(body_h / 4.0);
        for (r_idx, row) in desc.rows.iter().take(4).enumerate() {
            let row_y = rect.origin.y + header_h + r_idx as f32 * row_h;
            let mut cx = rect.origin.x;
            for (c_idx, cell) in row.cells.iter().enumerate() {
                let col_w = if c_idx < desc.columns.len() {
                    state.column_width(c_idx, &desc.columns)
                } else {
                    140.0
                };
                let indent = TreeTableDesc::cell_text_indent(c_idx, row.depth);
                let avail_w = TreeTableDesc::cell_text_width(col_w, c_idx, row.depth);
                let cell_r = Rect::new(cx + indent, row_y, avail_w, row_h);
                glyphs.extend(text_ctx.shape_line_ellipsized(
                    cell,
                    cell_r,
                    12.5,
                    400,
                    AlignX::Left,
                    AlignY::Middle,
                ));
                cx += col_w;
            }
        }
        emit_tree_table_with_glyphs(node, &desc, state, control, &glyphs)
    }
}

impl UiWidget for MultiSplitDesc {
    type State = MultiSplitState;

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(360.0), self.rect.height().max(180.0))
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        emit_multi_split(node, &desc, state, control)
    }
}

impl UiWidget for DescriptionsDesc {
    type State = DescriptionsState;

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let m = text_ctx.measure_line(&self.title, 16.0, 600);
        let cols = self.columns.max(1);
        let data_rows = self.items.len().div_ceil(cols).max(1);
        Vec2::new(
            (m.x + 120.0).max(360.0),
            DESCRIPTION_ROW_HEIGHT * (data_rows + 1) as f32,
        )
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let cols = desc.columns.max(1);
        let row_h = DESCRIPTION_ROW_HEIGHT.min(rect.height().max(1.0));
        let title_r = Rect::new(
            rect.origin.x + 12.0,
            rect.origin.y,
            (rect.width() - 24.0).max(0.0),
            row_h,
        );
        let mut glyphs = text_ctx.shape_line_ellipsized(
            &desc.title,
            title_r,
            13.5,
            600,
            AlignX::Left,
            AlignY::Middle,
        );
        let col_w = (rect.width() / cols as f32).max(1.0);
        for (idx, item) in desc.items.iter().enumerate() {
            let row_idx = idx / cols;
            let col_idx = idx % cols;
            let y = rect.origin.y + (row_idx + 1) as f32 * row_h;
            if y + row_h * 0.5 > rect.max().y {
                break;
            }
            let cell_x = rect.origin.x + col_idx as f32 * col_w;
            let key_w = (col_w * 0.36).max(16.0);
            let key_r = Rect::new(cell_x + 12.0, y, (key_w - 16.0).max(0.0), row_h);
            let val_r = Rect::new(
                cell_x + key_w + 4.0,
                y,
                (col_w - key_w - 16.0).max(0.0),
                row_h,
            );
            glyphs.extend(text_ctx.shape_line_ellipsized(
                &item.label,
                key_r,
                12.5,
                500,
                AlignX::Left,
                AlignY::Middle,
            ));
            glyphs.extend(text_ctx.shape_line_ellipsized(
                &item.value,
                val_r,
                12.5,
                400,
                AlignX::Left,
                AlignY::Middle,
            ));
        }
        emit_descriptions_with_glyphs(node, &desc, state, control, &glyphs)
    }
}

impl UiWidget for VirtualMasonryDesc {
    type State = VirtualMasonryState;

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(400.0), self.rect.height().max(240.0))
    }

    fn layout_transition_snapshot(
        &self,
        rect: Rect,
        state: &Self::State,
    ) -> Option<crate::layout_transition::WidgetLayoutTransitionSnapshot> {
        let mut desc = self.clone();
        desc.rect = rect;
        Some(desc.layout_transition_snapshot(state))
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        emit_virtual_masonry(node, &desc, state, control)
    }
}

/// 将终端检索命中字节区间叠加到 [`unbound_text::TextSpan`] 背景高亮上（保留原有 ANSI 前景色与样式）。
fn apply_terminal_search_highlight(
    spans: Vec<unbound_text::TextSpan>,
    matches: &[std::ops::Range<usize>],
    bg: unbound_text::SpanColor,
) -> Vec<unbound_text::TextSpan> {
    if matches.is_empty() || spans.is_empty() {
        return spans;
    }
    let mut out = Vec::with_capacity(spans.len() + matches.len() * 2);
    for span in spans {
        let mut cursor = span.range.start;
        let span_end = span.range.end;
        for m in matches {
            if m.end <= cursor {
                continue;
            }
            if m.start >= span_end {
                break;
            }
            let hi_start = m.start.max(cursor);
            let hi_end = m.end.min(span_end);
            if hi_start > cursor {
                let mut before = span.clone();
                before.range = cursor..hi_start;
                out.push(before);
            }
            if hi_end > hi_start {
                let mut hit = span.clone();
                hit.range = hi_start..hi_end;
                hit.background = Some(bg);
                out.push(hit);
            }
            cursor = hi_end;
        }
        if cursor < span_end {
            let mut tail = span;
            tail.range = cursor..span_end;
            out.push(tail);
        }
    }
    out
}

/// 计算终端行内 `col` 字符位置所在的词边界（用于双击选词）。
fn terminal_word_bounds_at_char(text: &str, col: usize) -> (usize, usize) {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return (0, 0);
    }
    let idx = col.min(chars.len() - 1);
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    if !is_word(chars[idx]) {
        return (idx, (idx + 1).min(chars.len()));
    }
    let mut start = idx;
    while start > 0 && is_word(chars[start - 1]) {
        start -= 1;
    }
    let mut end = idx + 1;
    while end < chars.len() && is_word(chars[end]) {
        end += 1;
    }
    (start, end)
}

/// 将指针坐标换算为终端可见 `(row, char_col)` 位置。
fn terminal_hit_row_col(
    desc: &TerminalViewDesc,
    state: &TerminalViewState,
    rect: Rect,
    pos: Vec2,
    row_count: usize,
) -> (usize, usize) {
    if row_count == 0 {
        return (0, 0);
    }
    let line_h = desc.effective_line_height(rect);
    let pad_y = desc.effective_vertical_padding();
    let pad_x = desc.effective_horizontal_padding();
    let rel_y = f64::from(pos.y - rect.origin.y - pad_y) + state.scroll_y;
    let vis_row = if rel_y <= 0.0 {
        0
    } else {
        ((rel_y / f64::from(line_h)).floor() as usize).min(row_count - 1)
    };
    let gutter_w = desc.effective_gutter_width(rect);
    let char_w = monospace_col_advance(desc.effective_font_size());
    let rel_x = (pos.x - (rect.origin.x + gutter_w + pad_x)).max(0.0);
    let raw_col = (rel_x / char_w).round() as usize;
    let source_row = state
        .visible_indices
        .get(vis_row)
        .copied()
        .unwrap_or(vis_row);
    let max_col = plain_text_for_source_row(desc, source_row).chars().count();
    (vis_row, raw_col.min(max_col))
}

impl UiWidget for TerminalViewDesc {
    type State = TerminalViewState;

    fn claims_pointer_drag(&self) -> bool {
        true
    }

    fn initial_state(&self) -> Self::State {
        let mut st = TerminalViewState::new();
        st.follow_tail_active = self.follow_tail;
        st.refresh_cache(self);
        st
    }

    fn sync_state(&self, state: &mut Self::State) {
        state.refresh_cache(self);
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(400.0), self.rect.height().max(200.0))
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            let mut desc = self.clone();
            desc.rect = rect;
            state.refresh_cache(&desc);

            let row_count = state.visible_indices.len();
            let line_h = desc.effective_line_height(rect);
            let pad_y = desc.effective_vertical_padding();
            let viewport_h = f64::from(desc.viewport_rect().height().max(1.0));
            let vlist = crate::virtual_views::FixedVirtualList::new(row_count, line_h)
                .with_padding(unbound_abi::Edges::xy(0.0, pad_y));
            let max_scroll = (vlist.total_height_f64() - viewport_h).max(0.0);
            let page_rows = (viewport_h / f64::from(line_h)).floor().max(1.0) as usize;

            match event {
                WidgetInputEvent::PointerDown {
                    pos, click_count, ..
                } => {
                    if row_count == 0 {
                        state.selection = None;
                        state.dragging_selection = false;
                        return WidgetReduceOutcome::ignored();
                    }
                    let (vis_row, col) = terminal_hit_row_col(&desc, state, rect, *pos, row_count);
                    state.cursor_line = vis_row;
                    let source_row = state
                        .visible_indices
                        .get(vis_row)
                        .copied()
                        .unwrap_or(vis_row);
                    let plain = plain_text_for_source_row(&desc, source_row);
                    let line_chars = plain.chars().count();
                    if *click_count >= 3 {
                        state.selection = Some(((vis_row, 0), (vis_row, line_chars)));
                        state.dragging_selection = false;
                    } else if *click_count == 2 {
                        let (w0, w1) = terminal_word_bounds_at_char(&plain, col);
                        state.selection = Some(((vis_row, w0), (vis_row, w1)));
                        state.dragging_selection = false;
                    } else {
                        state.selection = Some(((vis_row, col), (vis_row, col)));
                        state.dragging_selection = true;
                    }
                    true
                }
                WidgetInputEvent::PointerDrag { pos } => {
                    if !state.dragging_selection || row_count == 0 {
                        return WidgetReduceOutcome::ignored();
                    }
                    let (vis_row, col) = terminal_hit_row_col(&desc, state, rect, *pos, row_count);
                    state.cursor_line = vis_row;
                    if let Some((anchor, _)) = state.selection {
                        state.selection = Some((anchor, (vis_row, col)));
                    } else {
                        state.selection = Some(((vis_row, col), (vis_row, col)));
                    }
                    true
                }
                WidgetInputEvent::PointerUp { .. } | WidgetInputEvent::PointerCancel => {
                    if !state.dragging_selection {
                        return WidgetReduceOutcome::ignored();
                    }
                    state.dragging_selection = false;
                    if let Some((anchor, head)) = state.selection {
                        if anchor == head {
                            state.selection = None;
                        }
                    }
                    true
                }
                WidgetInputEvent::Wheel { delta } => {
                    if max_scroll <= 0.0 {
                        return WidgetReduceOutcome::ignored();
                    }
                    let step = -f64::from(delta.y) * f64::from(line_h) * 3.0;
                    let next = (state.scroll_y + step).clamp(0.0, max_scroll);
                    if (next - state.scroll_y).abs() > 0.01 {
                        state.scroll_y = next;
                        state.follow_tail_active =
                            max_scroll <= 0.0 || (max_scroll - next) <= f64::from(line_h) * 0.5;
                        return WidgetReduceOutcome::consumed();
                    }
                    false
                }
                WidgetInputEvent::Command { id, .. } => {
                    if row_count == 0 {
                        return WidgetReduceOutcome::ignored();
                    }
                    let last_row = row_count - 1;
                    use unbound_input::commands::builtin_commands;
                    match id.as_str() {
                        builtin_commands::TEXT_SELECT_ALL => {
                            let last_src = state
                                .visible_indices
                                .get(last_row)
                                .copied()
                                .unwrap_or(last_row);
                            let last_len =
                                plain_text_for_source_row(&desc, last_src).chars().count();
                            state.selection = Some(((0, 0), (last_row, last_len)));
                            true
                        }
                        builtin_commands::FIND_NEXT => {
                            if let Some(target_row) = state.next_match() {
                                state.scroll_y = vlist
                                    .scroll_offset_for_index_f64(target_row, viewport_h)
                                    .clamp(0.0, max_scroll);
                                state.follow_tail_active = false;
                                return WidgetReduceOutcome::consumed();
                            }
                            false
                        }
                        builtin_commands::FIND_PREV => {
                            if let Some(target_row) = state.prev_match() {
                                state.scroll_y = vlist
                                    .scroll_offset_for_index_f64(target_row, viewport_h)
                                    .clamp(0.0, max_scroll);
                                state.follow_tail_active = false;
                                return WidgetReduceOutcome::consumed();
                            }
                            false
                        }
                        _ => false,
                    }
                }
                // shortcut-gate: allow: L0 终端视图历史滚动与键盘交互
                WidgetInputEvent::KeyDown(chord) => {
                    if row_count == 0 {
                        return WidgetReduceOutcome::ignored();
                    }
                    let last_row = row_count - 1;
                    match chord.key {
                        KeyName::Named("ArrowUp") => {
                            let prev = state.cursor_line;
                            state.cursor_line = state.cursor_line.saturating_sub(1);
                            let row_top = vlist.item_offset_f64(state.cursor_line);
                            if row_top < state.scroll_y {
                                state.scroll_y = row_top.clamp(0.0, max_scroll);
                            }
                            state.follow_tail_active = false;
                            if chord.shift {
                                let anchor = state.selection.map_or((prev, 0), |(a, _)| a);
                                state.selection = Some((anchor, (state.cursor_line, 0)));
                            }
                            true
                        }
                        KeyName::Named("ArrowDown") => {
                            let prev = state.cursor_line;
                            state.cursor_line = (state.cursor_line + 1).min(last_row);
                            let row_bottom =
                                vlist.item_offset_f64(state.cursor_line) + f64::from(line_h);
                            if row_bottom > state.scroll_y + viewport_h {
                                state.scroll_y = (row_bottom - viewport_h).clamp(0.0, max_scroll);
                            }
                            state.follow_tail_active = max_scroll <= 0.0
                                || (max_scroll - state.scroll_y) <= f64::from(line_h) * 0.5;
                            if chord.shift {
                                let anchor = state.selection.map_or((prev, 0), |(a, _)| a);
                                state.selection = Some((anchor, (state.cursor_line, 0)));
                            }
                            true
                        }
                        KeyName::Named("PageUp") => {
                            state.cursor_line = state.cursor_line.saturating_sub(page_rows);
                            state.scroll_y = (state.scroll_y
                                - f64::from(line_h) * (page_rows as f64))
                                .clamp(0.0, max_scroll);
                            state.follow_tail_active = false;
                            true
                        }
                        KeyName::Named("PageDown") => {
                            state.cursor_line = (state.cursor_line + page_rows).min(last_row);
                            state.scroll_y = (state.scroll_y
                                + f64::from(line_h) * (page_rows as f64))
                                .clamp(0.0, max_scroll);
                            state.follow_tail_active = max_scroll <= 0.0
                                || (max_scroll - state.scroll_y) <= f64::from(line_h) * 0.5;
                            true
                        }
                        KeyName::Named("Home") => {
                            state.cursor_line = 0;
                            state.scroll_y = 0.0;
                            state.follow_tail_active = false;
                            true
                        }
                        KeyName::Named("End") => {
                            state.cursor_line = last_row;
                            state.scroll_y = max_scroll;
                            state.follow_tail_active = true;
                            true
                        }
                        _ => false,
                    }
                }
                _ => false,
            }
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let viewport = desc.viewport_rect();
        let zoom = desc.effective_zoom();
        let eff_font_size = desc.effective_font_size();
        let line_num_font_size = desc.effective_line_number_font_size();
        let pad_y = desc.effective_vertical_padding();
        let pad_x = desc.effective_horizontal_padding();
        let gutter_w = desc.effective_gutter_width(rect);
        let line_h = desc.effective_line_height(rect);
        let visible_source_rows = collect_visible_source_indices(&desc, state);
        let row_count = visible_source_rows.len();

        let mut colored_glyphs: Vec<crate::rich_text_line::ColoredGlyphQuad> = Vec::new();
        let mut decorations: Vec<crate::rich_text_line::SpanDecoration> = Vec::new();

        if row_count == 0 {
            if let Some(placeholder) = desc.placeholder.as_deref() {
                let txt_r = Rect::new(
                    rect.origin.x + gutter_w + pad_x,
                    rect.origin.y + pad_y,
                    (rect.width() - gutter_w - pad_x * 2.0).max(16.0 * zoom),
                    line_h,
                );
                let quads = text_ctx.shape_line_ellipsized(
                    placeholder,
                    txt_r,
                    eff_font_size,
                    400,
                    AlignX::Left,
                    AlignY::Middle,
                );
                colored_glyphs.extend(quads.into_iter().map(|quad| {
                    crate::rich_text_line::ColoredGlyphQuad {
                        quad,
                        color: unbound_text::SpanColor::Token(unbound_theme::Token::TEXT_SECONDARY),
                        opacity: 1.0,
                    }
                }));
            }
            return emit_terminal_view_with_colored_glyphs(
                node,
                &desc,
                state,
                control,
                &colored_glyphs,
                &decorations,
            );
        }

        let vlist = crate::virtual_views::FixedVirtualList::new(row_count, line_h)
            .with_padding(unbound_abi::Edges::xy(0.0, pad_y));
        let max_scroll = (vlist.total_height_f64() - f64::from(viewport.height())).max(0.0);
        let effective_scroll_y = state.scroll_y.clamp(0.0, max_scroll);
        let visible_range = vlist.visible_range_f64(
            effective_scroll_y,
            f64::from(viewport.height()),
            desc.overscan,
        );

        let base_style = unbound_text::TextStyle::monospace(eff_font_size);
        let default_fg = unbound_text::SpanColor::Token(unbound_theme::Token::CODE_TEXT);
        let query = desc.search_query.trim();
        let cache_fresh = state.is_cache_fresh(&desc);
        let fallback_matcher =
            (!cache_fresh && !query.is_empty()).then(unbound_text::search::SearchMatcher::new);
        let num_inset = 4.0 * zoom;

        for vis_row in visible_range {
            let Some(&source_row) = visible_source_rows.get(vis_row) else {
                continue;
            };
            let y = rect.origin.y + (vlist.item_offset_f64(vis_row) - effective_scroll_y) as f32;

            if desc.show_line_numbers {
                let num_r = Rect::new(
                    rect.origin.x + num_inset,
                    y,
                    (gutter_w - num_inset * 2.0).max(8.0 * zoom),
                    line_h,
                );
                let num_quads = text_ctx.shape_line_monospace(
                    &format!("{}", source_row + 1),
                    num_r,
                    line_num_font_size,
                    400,
                    AlignX::Right,
                    AlignY::Middle,
                );
                colored_glyphs.extend(num_quads.into_iter().map(|quad| {
                    crate::rich_text_line::ColoredGlyphQuad {
                        quad,
                        color: unbound_text::SpanColor::Token(unbound_theme::Token::TEXT_SECONDARY),
                        opacity: 1.0,
                    }
                }));
            }

            let parsed_fallback;
            let (plain, ansi_spans): (&str, &[unbound_text::ansi::AnsiSpan]) =
                if let Some(buf) = &desc.buffer {
                    match buf.lines().get(source_row) {
                        Some(line) => (&line.plain, &line.spans),
                        None => continue,
                    }
                } else {
                    match desc.lines.get(source_row) {
                        Some(raw) => {
                            parsed_fallback = unbound_text::ansi::parse_ansi_single_line(raw);
                            (&parsed_fallback.plain, &parsed_fallback.spans)
                        }
                        None => continue,
                    }
                };

            if plain.is_empty() {
                continue;
            }

            let mut text_spans = unbound_text::ansi::ansi_spans_to_text_spans(
                plain.len(),
                ansi_spans,
                &base_style,
                default_fg,
            );

            if !query.is_empty() {
                if cache_fresh {
                    if let Ok(match_idx) = state
                        .search_matches
                        .binary_search_by_key(&vis_row, |m| m.visible_row)
                    {
                        let is_active = state.active_match == Some(match_idx);
                        let hi_bg = if is_active {
                            unbound_text::SpanColor::Token(unbound_theme::Token::WARNING_SOFT)
                        } else {
                            unbound_text::SpanColor::Token(unbound_theme::Token::ACCENT_SOFT)
                        };
                        text_spans = apply_terminal_search_highlight(
                            text_spans,
                            &state.search_matches[match_idx].byte_ranges,
                            hi_bg,
                        );
                    }
                } else if let Some(matcher) = &fallback_matcher {
                    if let Some(outcome) = matcher.match_text(plain, query) {
                        if let Some(fm) = outcome.field_matches.first() {
                            let ranges = unbound_text::search::char_ranges_to_byte_ranges(
                                plain,
                                &fm.char_ranges,
                            );
                            text_spans = apply_terminal_search_highlight(
                                text_spans,
                                &ranges,
                                unbound_text::SpanColor::Token(unbound_theme::Token::ACCENT_SOFT),
                            );
                        }
                    }
                }
            }

            let txt_r = Rect::new(
                rect.origin.x + gutter_w + pad_x,
                y,
                (rect.width() - gutter_w - pad_x * 2.0).max(16.0 * zoom),
                line_h,
            );
            let rich_desc = crate::rich_text_line::RichTextLineDesc::new(txt_r, plain, text_spans)
                .with_base_style(base_style.clone())
                .with_default_color(default_fg)
                .with_monospace(true)
                .with_align(AlignX::Left, AlignY::Middle);
            let (line_quads, line_decs) = text_ctx.shape_rich_line(&rich_desc);
            colored_glyphs.extend(line_quads);
            decorations.extend(line_decs);
        }

        emit_terminal_view_with_colored_glyphs(
            node,
            &desc,
            state,
            control,
            &colored_glyphs,
            &decorations,
        )
    }
}

impl UiWidget for TooltipDesc {
    type State = TooltipState;

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        if self.label.is_empty() {
            return Vec2::new(self.size.x.max(64.0), self.size.y.max(28.0));
        }
        let scale = text_ctx.effective_raster_scale();
        let max_content_w = self.max_content_width();
        let mut style = unbound_text::TextStyle::sized(TOOLTIP_FONT_SIZE * scale);
        style.weight = 400;
        let wrapped = text_ctx
            .engine
            .wrap(&self.label, &style, max_content_w * scale);
        let line_h = (wrapped.line_height / scale).max(TOOLTIP_LINE_HEIGHT);
        let line_count = wrapped.lines.len().max(1) as f32;
        let content_w = (wrapped.width / scale).ceil().min(max_content_w);
        let content_h = (wrapped.height / scale).max(line_count * line_h);
        Vec2::new(
            (content_w + self.padding.horizontal())
                .max(self.size.x)
                .min(self.max_width.max(64.0)),
            (content_h + self.padding.vertical())
                .max(self.size.y)
                .max(28.0),
        )
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        if desc.anchor.is_empty() {
            desc.anchor = rect;
        }
        if desc.label.is_empty() {
            return desc.render_with_glyphs(node, 0, control, &[]).0;
        }
        // 对齐 Win11 Fluent ToolTip：12px 正文、左对齐、按最大内容宽度自动换行，
        // 并应用 WinUI 3 非对称内边距（左/右 9、上 6、下 8）。
        let scale = text_ctx.effective_raster_scale();
        let max_content_w = desc.max_content_width();
        let mut style = unbound_text::TextStyle::sized(TOOLTIP_FONT_SIZE * scale);
        style.weight = 400;
        let wrapped = text_ctx
            .engine
            .wrap(&desc.label, &style, max_content_w * scale);
        let line_h = (wrapped.line_height / scale).max(TOOLTIP_LINE_HEIGHT);
        let line_count = wrapped.lines.len().max(1) as f32;
        let content_w = (wrapped.width / scale).ceil().min(max_content_w);
        let content_h = (wrapped.height / scale).max(line_count * line_h);
        desc.size = Vec2::new(
            (content_w + desc.padding.horizontal())
                .max(desc.size.x)
                .min(desc.max_width.max(64.0)),
            (content_h + desc.padding.vertical())
                .max(desc.size.y)
                .max(28.0),
        );
        let text_r = desc.content_rect();
        let mut glyphs = Vec::new();
        for (idx, line) in wrapped.lines.iter().enumerate() {
            let start = (line.start as usize).min(desc.label.len());
            let end = (line.end as usize).min(desc.label.len()).max(start);
            let Some(slice) = desc.label.get(start..end) else {
                continue;
            };
            let trimmed = slice.trim_end_matches(['\r', '\n']);
            if trimmed.is_empty() {
                continue;
            }
            let line_r = Rect::new(
                text_r.origin.x,
                text_r.origin.y + idx as f32 * line_h,
                text_r.width(),
                line_h,
            );
            glyphs.extend(text_ctx.shape_line(
                trimmed,
                line_r,
                TOOLTIP_FONT_SIZE,
                400,
                AlignX::Left,
                AlignY::Top,
            ));
        }
        desc.render_with_glyphs(node, 0, control, &glyphs).0
    }
}

impl UiWidget for AddressBarDesc {
    type State = AddressBarState;

    fn claims_pointer_drag(&self) -> bool {
        true
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(
            self.rect.width().max(260.0),
            self.rect
                .height()
                .max(crate::address_bar::ADDRESS_BAR_HEIGHT),
        )
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            let mut desc = self.clone();
            desc.rect = rect;
            match event {
                WidgetInputEvent::PointerDown {
                    pos, click_count, ..
                } => {
                    if state.handle_pointer_down(&desc, *pos, *click_count, false, 0) {
                        true
                    } else {
                        state.handle_click(&desc, *pos)
                    }
                }
                WidgetInputEvent::PointerDrag { pos } => state.handle_pointer_drag(&desc, *pos),
                WidgetInputEvent::PointerUp { .. } | WidgetInputEvent::PointerCancel => {
                    state.handle_pointer_up()
                }
                WidgetInputEvent::Paste(text) => {
                    state
                        .handle_text_event(&desc, &TextInputEvent::Paste(text.clone()))
                        .changed
                }
                WidgetInputEvent::Command { id, .. } => {
                    let out = state.handle_command(&desc, id);
                    if let Some(copied) = out.copied.or(out.cut) {
                        return WidgetReduceOutcome::with_intent(WidgetIntent::ClipboardCopy(
                            copied,
                        ));
                    }
                    out.handled
                }
                // shortcut-gate: allow: L0 地址栏原生文本编辑与控制键
                WidgetInputEvent::KeyDown(chord) => {
                    // 普通可打印字符统一由 `WidgetInputEvent::TextInput` 插入（保留 Shift 大小写与符号），
                    // `KeyDown` 仅处理导航与基础编辑控制键，避免 `KeyChord` 归一化小写。
                    if matches!(chord.key, KeyName::Char(_))
                        && !chord.ctrl
                        && !chord.alt
                        && !chord.meta
                    {
                        false
                    } else {
                        state.handle_key(&desc, *chord)
                    }
                }
                WidgetInputEvent::TextInput(text) => {
                    state
                        .handle_text_event(&desc, &TextInputEvent::Insert(text.clone()))
                        .changed
                }
                WidgetInputEvent::ImePreedit { text, cursor } => {
                    state
                        .handle_text_event(
                            &desc,
                            &TextInputEvent::ImePreedit {
                                text: text.clone(),
                                cursor: *cursor,
                            },
                        )
                        .changed
                }
                WidgetInputEvent::ImeCommit(text) => {
                    state
                        .handle_text_event(&desc, &TextInputEvent::ImeCommit { text: text.clone() })
                        .changed
                }
                WidgetInputEvent::ImeCancel => {
                    state
                        .handle_text_event(&desc, &TextInputEvent::ImeCancel)
                        .changed
                }
                _ => false,
            }
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let layout = crate::address_bar::compute_layout(&desc);
        let mut primary_glyphs = Vec::new();
        let mut placeholder_glyphs = Vec::new();
        let mut dropdown_glyphs = Vec::new();
        let mut visual = AddressBarTextVisual::default();
        if state.editing {
            let edit_text = state.current_edit_text();
            let show_edit_clear = !control.disabled && !edit_text.is_empty();
            let edit_r = layout.edit_text_rect(show_edit_clear);
            let edit_w = edit_r.size.x;
            // 活动编辑态保留未省略原文并按 `scroll_x` 平移起点，确保字形与光标/选区坐标严格一致。
            let scroll_x = state.edit_core.scroll_x();
            let scrolled_edit_r = Rect::new(
                edit_r.origin.x - scroll_x,
                edit_r.origin.y,
                edit_r.size.x + scroll_x.max(0.0),
                edit_r.size.y,
            );
            if edit_w > 0.0 && !edit_text.is_empty() {
                primary_glyphs.extend(text_ctx.shape_line(
                    edit_text,
                    scrolled_edit_r,
                    crate::address_bar::ADDRESS_BAR_FONT_SIZE,
                    400,
                    AlignX::Left,
                    AlignY::Middle,
                ));
                if let Some(suffix) = desc.inline_completion_suffix(edit_text) {
                    let prefix_w = text_ctx
                        .measure_line(edit_text, crate::address_bar::ADDRESS_BAR_FONT_SIZE, 400)
                        .x;
                    let ghost_x = scrolled_edit_r.origin.x + prefix_w;
                    let ghost_w = (edit_r.max().x - ghost_x).max(0.0);
                    if ghost_w > 0.0 {
                        placeholder_glyphs.extend(text_ctx.shape_line(
                            suffix,
                            Rect::new(ghost_x, edit_r.origin.y, ghost_w, edit_r.size.y),
                            crate::address_bar::ADDRESS_BAR_FONT_SIZE,
                            400,
                            AlignX::Left,
                            AlignY::Middle,
                        ));
                    }
                }
            }
            let blink_visible = text_ctx.caret_blink_visible;
            visual.edit_visual = compute_text_edit_visual_with_blink(
                &state.edit_core,
                edit_r,
                !control.disabled,
                blink_visible,
                |candidate| {
                    text_ctx
                        .measure_line(candidate, crate::address_bar::ADDRESS_BAR_FONT_SIZE, 400)
                        .x
                },
            );
        } else {
            for seg_layout in &layout.segments {
                if let Some(seg) = desc.segments.get(seg_layout.index) {
                    let avail_w = (seg_layout.label_rect.width() - 8.0).max(0.0);
                    if avail_w > 0.0 && !seg.label.is_empty() {
                        let elided = crate::elided_text::elide_text_with_measure(
                            &seg.label,
                            avail_w,
                            crate::elided_text::ElideMode::End,
                            |candidate| {
                                text_ctx
                                    .measure_line(
                                        candidate,
                                        crate::address_bar::ADDRESS_BAR_FONT_SIZE,
                                        400,
                                    )
                                    .x
                            },
                        );
                        if !elided.display.is_empty() {
                            primary_glyphs.extend(text_ctx.shape_line(
                                &elided.display,
                                seg_layout.label_rect,
                                crate::address_bar::ADDRESS_BAR_FONT_SIZE,
                                400,
                                AlignX::Center,
                                AlignY::Middle,
                            ));
                        }
                    }
                }
            }
        }
        if let Some(sr) = layout.search_rect {
            if !layout.search_collapsed {
                let search_text = state.search_core.text();
                let is_placeholder = search_text.is_empty();
                let display = if is_placeholder {
                    desc.search_placeholder.as_str()
                } else {
                    search_text
                };
                let show_clear = !control.disabled && !is_placeholder;
                let text_r = layout.search_text_rect(show_clear).unwrap_or_else(|| {
                    Rect::new(sr.origin.x + 8.0, sr.origin.y, 0.0, sr.size.y.max(0.0))
                });
                let search_w = text_r.size.x;
                if search_w > 0.0 && !display.is_empty() {
                    if state.search_focused && !is_placeholder {
                        // 搜索聚焦输入态保留未省略原文并按 `scroll_x` 平移，避免与光标/选区错位。
                        let scroll_x = state.search_core.scroll_x();
                        let scrolled_r = Rect::new(
                            text_r.origin.x - scroll_x,
                            text_r.origin.y,
                            text_r.size.x + scroll_x.max(0.0),
                            text_r.size.y,
                        );
                        primary_glyphs.extend(text_ctx.shape_line(
                            search_text,
                            scrolled_r,
                            crate::address_bar::ADDRESS_BAR_FONT_SIZE,
                            400,
                            AlignX::Left,
                            AlignY::Middle,
                        ));
                    } else {
                        let elided = crate::elided_text::elide_text_with_measure(
                            display,
                            search_w,
                            crate::elided_text::ElideMode::End,
                            |candidate| {
                                text_ctx
                                    .measure_line(
                                        candidate,
                                        crate::address_bar::ADDRESS_BAR_FONT_SIZE,
                                        400,
                                    )
                                    .x
                            },
                        );
                        if !elided.display.is_empty() {
                            let shaped = text_ctx.shape_line(
                                &elided.display,
                                text_r,
                                crate::address_bar::ADDRESS_BAR_FONT_SIZE,
                                400,
                                AlignX::Left,
                                AlignY::Middle,
                            );
                            if is_placeholder {
                                placeholder_glyphs.extend(shaped);
                            } else {
                                primary_glyphs.extend(shaped);
                            }
                        }
                    }
                }
                if state.search_focused {
                    let blink_visible = text_ctx.caret_blink_visible;
                    visual.search_visual = compute_text_edit_visual_with_blink(
                        &state.search_core,
                        text_r,
                        !control.disabled,
                        blink_visible,
                        |candidate| {
                            text_ctx
                                .measure_line(
                                    candidate,
                                    crate::address_bar::ADDRESS_BAR_FONT_SIZE,
                                    400,
                                )
                                .x
                        },
                    );
                }
            }
        }
        if !control.disabled {
            if let Some(dd) =
                layout.compute_dropdown_layout(&desc, state.editing, state.dropdown_open)
            {
                if let Some((_, items)) = desc.active_dropdown_items(state.editing) {
                    for (idx, &row_r) in dd.item_rects.iter().enumerate() {
                        if let Some(label) = items.get(idx) {
                            let text_r = Rect::new(
                                row_r.origin.x + 8.0,
                                row_r.origin.y,
                                (row_r.width() - 16.0).max(0.0),
                                row_r.height().max(0.0),
                            );
                            if text_r.width() > 0.0 && !label.is_empty() {
                                let elided = crate::elided_text::elide_text_with_measure(
                                    label,
                                    text_r.width(),
                                    crate::elided_text::ElideMode::End,
                                    |candidate| {
                                        text_ctx
                                            .measure_line(
                                                candidate,
                                                crate::address_bar::ADDRESS_BAR_FONT_SIZE,
                                                400,
                                            )
                                            .x
                                    },
                                );
                                if !elided.display.is_empty() {
                                    dropdown_glyphs.extend(text_ctx.shape_line(
                                        &elided.display,
                                        text_r,
                                        crate::address_bar::ADDRESS_BAR_FONT_SIZE,
                                        400,
                                        AlignX::Left,
                                        AlignY::Middle,
                                    ));
                                }
                            }
                        }
                    }
                }
            }
        }
        emit_address_bar_with_dropdown(
            node,
            &desc,
            state,
            control,
            &primary_glyphs,
            &placeholder_glyphs,
            &dropdown_glyphs,
            &visual,
        )
    }
}

impl UiWidget for QueryBuilderDesc {
    type State = ();

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let h = 48.0 + self.rules.len().max(1) as f32 * 34.0;
        Vec2::new(self.rect.width().max(280.0), self.rect.height().max(h))
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let comb_r = Rect::new(rect.origin.x + 12.0, rect.origin.y + 10.0, 56.0, 24.0);
        let comb_txt = match desc.combinator {
            crate::query_builder::QueryCombinator::And => "AND",
            crate::query_builder::QueryCombinator::Or => "OR",
        };
        let mut glyphs =
            text_ctx.shape_line(comb_txt, comb_r, 11.5, 500, AlignX::Center, AlignY::Middle);
        for (idx, rule) in desc.rules.iter().enumerate() {
            let y = rect.origin.y + 42.0 + idx as f32 * 34.0;
            let row_r = Rect::new(
                rect.origin.x + 18.0,
                y,
                (rect.size.x - 36.0).max(40.0),
                28.0,
            );
            let txt = format!("{}  {}  {}", rule.field, rule.operator, rule.value);
            glyphs.extend(text_ctx.shape_line(
                &txt,
                row_r,
                12.0,
                400,
                AlignX::Left,
                AlignY::Middle,
            ));
        }
        emit_query_builder(node, &desc, control, &glyphs)
    }
}

impl UiWidget for ShortcutBarDesc {
    type State = ShortcutBarState;

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let full_w = self.measure_full_width(Some(text_ctx));
        Vec2::new(
            self.rect.width().max(full_w.max(260.0)),
            self.rect.height().max(32.0),
        )
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        WidgetReduceOutcome::from_consumed(state.reduce(self, rect, event, None))
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        emit_shortcut_bar_with_state(node, &desc, control, state, Some(text_ctx))
    }
}

impl UiWidget for PipelineViewDesc {
    type State = ();

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(280.0), self.rect.height().max(72.0))
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let count = desc.stages.len().max(1) as f32;
        let gap = 8.0;
        let stage_w = ((rect.size.x - 24.0 - (count - 1.0) * gap) / count).max(32.0);
        let mut glyphs = Vec::new();
        for (idx, stg) in desc.stages.iter().enumerate() {
            let sx = rect.origin.x + 12.0 + idx as f32 * (stage_w + gap);
            let label_r = Rect::new(
                sx + 6.0,
                rect.origin.y + 14.0,
                (stage_w - 12.0).max(16.0),
                20.0,
            );
            let txt = format!("{} {:.2}ms", stg.name, stg.duration_ms);
            glyphs.extend(text_ctx.shape_line(
                &txt,
                label_r,
                11.5,
                400,
                AlignX::Left,
                AlignY::Middle,
            ));
        }
        emit_pipeline_view(node, &desc, control, &glyphs)
    }
}

impl UiWidget for PerformanceMonitorDesc {
    type State = PerformanceMonitorState;

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let base = match self.mode {
            PerformanceMonitorMode::Compact => COMPACT_HUD_SIZE,
            PerformanceMonitorMode::Standard => STANDARD_HUD_SIZE,
            PerformanceMonitorMode::Expanded => EXPANDED_PANEL_MIN_SIZE,
        };
        Vec2::new(
            self.rect.width().max(base.x),
            self.rect.height().max(base.y),
        )
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        emit_performance_monitor_with_shaper(
            node,
            &desc,
            control,
            |text, r, size, weight, ax, ay| text_ctx.shape_line(text, r, size, weight, ax, ay),
        )
    }
}

impl UiWidget for TaskHudDesc {
    type State = TaskHudWidgetState;

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let mut desc = self.clone();
        desc.rect = if self.rect.width() > 0.0 && self.rect.height() > 0.0 {
            self.rect
        } else {
            rect
        };
        let changed = match event {
            WidgetInputEvent::PointerMove { pos } => {
                let next_hover = desc.hit_test_action_target(*pos);
                let dirty = state.hovered_target != next_hover;
                state.hovered_target = next_hover;
                dirty
            }
            WidgetInputEvent::PointerDown { pos, .. } => {
                let next = desc.hit_test_action_target(*pos);
                let dirty = state.hovered_target != next || state.pressed_target != next;
                state.hovered_target = next;
                state.pressed_target = next;
                dirty
            }
            WidgetInputEvent::PointerUp { pos, .. } => {
                let next_hover = desc.hit_test_action_target(*pos);
                let dirty = state.pressed_target.is_some() || state.hovered_target != next_hover;
                state.pressed_target = None;
                state.hovered_target = next_hover;
                dirty
            }
            _ => false,
        };
        WidgetReduceOutcome::from_consumed(changed)
    }

    fn layout_transition_snapshot(
        &self,
        rect: Rect,
        _state: &Self::State,
    ) -> Option<crate::layout_transition::WidgetLayoutTransitionSnapshot> {
        if self.collapsed || self.tasks.is_empty() {
            return None;
        }
        let mut desc = self.clone();
        let target_rect = if self.rect.width() > 0.0 && self.rect.height() > 0.0 {
            self.rect
        } else {
            rect
        };
        desc.rect = target_rect;
        desc.layout_transition_snapshot()
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let h = crate::task_hud::TaskHudMetrics::desired_height(self);
        if h <= 0.0 {
            return Vec2::ZERO;
        }
        let w = if self.rect.width() > 0.0 {
            self.rect.width()
        } else {
            self.placement.width.clamp(
                crate::task_hud::TaskHudPlacement::MIN_WIDTH,
                crate::task_hud::TaskHudPlacement::MAX_WIDTH,
            )
        };
        Vec2::new(w, self.rect.height().max(h))
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        if self.tasks.is_empty() && self.total_task_count == 0 {
            return WidgetOutput::default();
        }
        let mut desc = self.clone();
        let target_rect = if self.rect.width() > 0.0 && self.rect.height() > 0.0 {
            self.rect
        } else {
            rect
        };
        desc.rect = target_rect;

        let mut glyphs = Vec::new();
        let has_terminal = desc.tasks.iter().any(|t| t.status.is_terminal());
        let header_right_edge = if has_terminal {
            crate::task_hud::TaskHudMetrics::clear_button_rect(target_rect)
                .origin
                .x
                - 6.0
        } else {
            crate::task_hud::TaskHudMetrics::toggle_button_rect(target_rect)
                .origin
                .x
                - 6.0
        };
        let header_avail_w = (header_right_edge
            - (target_rect.origin.x + crate::task_hud::TaskHudMetrics::PADDING_X))
            .max(40.0);

        if desc.collapsed {
            let title_r = Rect::new(
                target_rect.origin.x + crate::task_hud::TaskHudMetrics::PADDING_X,
                target_rect.origin.y + 6.0,
                header_avail_w,
                18.0,
            );
            let pct_suffix = desc
                .aggregate_progress
                .and_then(crate::task_hud::TaskProgress::fraction)
                .map(|f| format!(" ({:.0}%)", f * 100.0))
                .unwrap_or_default();
            let summary = format!("{}{}", desc.summary_text, pct_suffix);
            glyphs.extend(text_ctx.shape_line_ellipsized(
                &summary,
                title_r,
                12.0,
                500,
                AlignX::Left,
                AlignY::Middle,
            ));
        } else {
            if desc.tasks.len() > 1 {
                let hdr_r = Rect::new(
                    target_rect.origin.x + crate::task_hud::TaskHudMetrics::PADDING_X,
                    target_rect.origin.y + 8.0,
                    header_avail_w,
                    20.0,
                );
                glyphs.extend(text_ctx.shape_line_ellipsized(
                    &desc.summary_text,
                    hdr_r,
                    12.0,
                    600,
                    AlignX::Left,
                    AlignY::Middle,
                ));
            }
            for (idx, task) in desc.tasks.iter().enumerate() {
                let row_r = crate::task_hud::TaskHudMetrics::task_row_rect(target_rect, &desc, idx);
                if row_r.max().y < target_rect.origin.y || row_r.origin.y > target_rect.max().y {
                    continue;
                }
                let title_r = Rect::new(
                    row_r.origin.x,
                    row_r.origin.y + 2.0,
                    (row_r.size.x - crate::task_hud::TaskHudMetrics::ACTION_BTN_SIZE - 8.0)
                        .max(40.0),
                    18.0,
                );
                let txt = match task.progress_mode {
                    crate::task_hud::TaskProgress::Determinate(v) => {
                        format!("{} ({:.0}%)", task.title, v * 100.0)
                    }
                    crate::task_hud::TaskProgress::Indeterminate => task.title.clone(),
                };
                glyphs.extend(text_ctx.shape_line_ellipsized(
                    &txt,
                    title_r,
                    12.0,
                    500,
                    AlignX::Left,
                    AlignY::Middle,
                ));
                let sub_r = Rect::new(row_r.origin.x, row_r.origin.y + 22.0, title_r.size.x, 16.0);
                let sub = task.subtitle_text();
                glyphs.extend(text_ctx.shape_line_ellipsized(
                    &sub,
                    sub_r,
                    11.0,
                    400,
                    AlignX::Left,
                    AlignY::Middle,
                ));
            }
        }
        emit_task_hud(node, &desc, state.control_states(control), &glyphs)
    }
}

impl UiWidget for SchemaFormDesc {
    type State = SchemaFormState;

    fn initial_state(&self) -> Self::State {
        SchemaFormState::from_schema(&self.fields)
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let h = 20.0 + self.fields.len().max(1) as f32 * self.row_height;
        Vec2::new(self.rect.width().max(280.0), self.rect.height().max(h))
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            if let WidgetInputEvent::PointerDown { pos, .. } = event {
                let rows = self.layout_rows_in(rect);
                let Some(hit) = self.hit_test_in(rect, *pos) else {
                    return WidgetReduceOutcome::ignored();
                };
                match hit {
                    SchemaFormEvent::ResetDot(idx) => {
                        let Some(field) = self.fields.get(idx) else {
                            return WidgetReduceOutcome::ignored();
                        };
                        state.reset_field(field);
                        state.record_event(SchemaFormEvent::ResetDot(idx));
                        return WidgetReduceOutcome::consumed();
                    }
                    SchemaFormEvent::TrailingAction(idx) => {
                        let Some(field) = self.fields.get(idx) else {
                            return WidgetReduceOutcome::ignored();
                        };
                        if !state.is_field_enabled(field) {
                            return WidgetReduceOutcome::ignored();
                        }
                        state.record_event(SchemaFormEvent::TrailingAction(idx));
                        return WidgetReduceOutcome::consumed();
                    }
                    SchemaFormEvent::ControlClicked(idx) => {
                        let Some(field) = self.fields.get(idx) else {
                            return WidgetReduceOutcome::ignored();
                        };
                        if !state.is_field_enabled(field) {
                            return WidgetReduceOutcome::ignored();
                        }
                        let Some(row) = rows.get(idx) else {
                            return WidgetReduceOutcome::ignored();
                        };
                        let current = state
                            .get(&field.key)
                            .cloned()
                            .unwrap_or_else(|| field.default_value.clone());
                        match (&field.kind, current) {
                            (
                                crate::schema_form::SchemaFieldKind::Switch,
                                crate::schema_form::SchemaValue::Bool(b),
                            ) => {
                                state.set(
                                    field.key.clone(),
                                    crate::schema_form::SchemaValue::Bool(!b),
                                );
                                state.record_event(SchemaFormEvent::ControlClicked(idx));
                                return WidgetReduceOutcome::consumed();
                            }
                            (
                                crate::schema_form::SchemaFieldKind::Select { options },
                                crate::schema_form::SchemaValue::EnumIndex(cur_i),
                            ) => {
                                if !options.is_empty() {
                                    let next = (cur_i + 1) % options.len();
                                    state.set(
                                        field.key.clone(),
                                        crate::schema_form::SchemaValue::EnumIndex(next),
                                    );
                                    state.record_event(SchemaFormEvent::ControlClicked(idx));
                                    return WidgetReduceOutcome::consumed();
                                }
                            }
                            (
                                crate::schema_form::SchemaFieldKind::Number {
                                    min, max, step, ..
                                },
                                crate::schema_form::SchemaValue::Number(cur_v),
                            ) => {
                                let ctrl_mid = row.control_rect.center().x;
                                let delta = if pos.x >= ctrl_mid { *step } else { -*step };
                                let next = clamp_safe_f64(cur_v + delta, *min, *max);
                                state.set(
                                    field.key.clone(),
                                    crate::schema_form::SchemaValue::Number(next),
                                );
                                state.record_event(SchemaFormEvent::ControlClicked(idx));
                                return WidgetReduceOutcome::consumed();
                            }
                            _ => {}
                        }
                    }
                }
            }
            false
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let rows = desc.layout_rows();
        let mut glyphs = Vec::new();
        for (row, field) in rows.iter().zip(desc.fields.iter()) {
            let full_label = desc.format_field_label(field);
            let elided = crate::elided_text::elide_text_with_measure(
                &full_label,
                row.label_rect.size.x,
                crate::elided_text::ElideMode::End,
                |sample| text_ctx.measure_line(sample, LABEL_FONT_SIZE, 400).x,
            );
            glyphs.extend(text_ctx.shape_line(
                &elided.display,
                row.label_rect,
                LABEL_FONT_SIZE,
                400,
                AlignX::Left,
                AlignY::Middle,
            ));

            let val_rect = Rect::new(
                row.control_rect.origin.x + 8.0,
                row.control_rect.origin.y,
                (row.control_rect.size.x - 16.0).max(16.0),
                row.control_rect.size.y,
            );
            let val = state.get(&field.key).unwrap_or(&field.default_value);
            let val_txt = val.display_text(&field.kind);
            let elided_val = crate::elided_text::elide_text_with_measure(
                &val_txt,
                val_rect.size.x,
                crate::elided_text::ElideMode::End,
                |sample| text_ctx.measure_line(sample, LABEL_FONT_SIZE, 400).x,
            );
            glyphs.extend(text_ctx.shape_line(
                &elided_val.display,
                val_rect,
                LABEL_FONT_SIZE,
                400,
                AlignX::Left,
                AlignY::Middle,
            ));

            if let (Some(action_r), Some(action_label)) = (
                row.trailing_action_rect,
                field.trailing_action_label.as_ref(),
            ) {
                let action_text_rect = Rect::new(
                    action_r.origin.x + 4.0,
                    action_r.origin.y,
                    (action_r.size.x - 8.0).max(16.0),
                    action_r.size.y,
                );
                let elided_action = crate::elided_text::elide_text_with_measure(
                    action_label,
                    action_text_rect.size.x,
                    crate::elided_text::ElideMode::End,
                    |sample| text_ctx.measure_line(sample, LABEL_FONT_SIZE, 500).x,
                );
                glyphs.extend(text_ctx.shape_line(
                    &elided_action.display,
                    action_text_rect,
                    LABEL_FONT_SIZE,
                    500,
                    AlignX::Center,
                    AlignY::Middle,
                ));
            }
        }
        emit_schema_form(node, &desc, state, control, &glyphs)
    }
}

impl UiWidget for GenericDataTableDesc {
    type State = GenericDataTableState;

    fn layout_transition_snapshot(
        &self,
        rect: Rect,
        state: &Self::State,
    ) -> Option<crate::layout_transition::WidgetLayoutTransitionSnapshot> {
        let mut desc = self.clone();
        desc.rect = rect;
        Some(desc.layout_transition_snapshot(state))
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let h = 36.0
            + self.visible_row_slots as f32 * self.row_height
            + if self.show_summary_footer { 28.0 } else { 0.0 };
        Vec2::new(self.rect.width().max(300.0), self.rect.height().max(h))
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            let visible_len = self.effective_visible_len(state);
            let col_widths = self.effective_column_widths(rect.width());
            match event {
                WidgetInputEvent::PointerDown { pos, .. } => {
                    let header_bottom = rect.origin.y + 33.0;
                    if pos.y <= header_bottom {
                        let mut col_x = rect.origin.x;
                        for (idx, col) in self.columns.iter().enumerate() {
                            let col_w = col_widths.get(idx).copied().unwrap_or(col.width);
                            if pos.x >= col_x && pos.x < col_x + col_w {
                                if col.sortable {
                                    state.cycle_sort(idx);
                                    return WidgetReduceOutcome::consumed();
                                }
                                break;
                            }
                            col_x += col_w;
                        }
                        return WidgetReduceOutcome::ignored();
                    }
                    let body_y = pos.y - header_bottom;
                    let slot_idx = (body_y / self.row_height.max(1.0)).floor() as usize;
                    if slot_idx < self.visible_row_slots {
                        let first_row = self.effective_first_row_index(state, visible_len);
                        let logical_idx = first_row + slot_idx;
                        if logical_idx < visible_len {
                            state.focused_row = Some(logical_idx);
                            state.selected_rows = vec![logical_idx];
                            return WidgetReduceOutcome::consumed();
                        }
                    }
                    false
                }
                WidgetInputEvent::Wheel { delta } => {
                    if visible_len <= self.visible_row_slots {
                        return WidgetReduceOutcome::ignored();
                    }
                    let max_scroll = (visible_len.saturating_sub(self.visible_row_slots) as f32)
                        * self.row_height;
                    let next =
                        (state.scroll_offset_y - delta.y * self.row_height).clamp(0.0, max_scroll);
                    if (next - state.scroll_offset_y).abs() > 0.01 {
                        state.scroll_offset_y = next;
                        return WidgetReduceOutcome::consumed();
                    }
                    false
                }
                WidgetInputEvent::Command { id, .. } => match id.as_str() {
                    unbound_input::commands::builtin_commands::NAV_UP => {
                        state.move_focus(visible_len, -1);
                        if let Some(focused) = state.focused_row {
                            let first = state.first_row_index(
                                self.row_height,
                                visible_len,
                                self.visible_row_slots,
                            );
                            if focused < first {
                                state.scroll_offset_y = focused as f32 * self.row_height;
                            }
                        }
                        true
                    }
                    unbound_input::commands::builtin_commands::NAV_DOWN => {
                        state.move_focus(visible_len, 1);
                        if let Some(focused) = state.focused_row {
                            let first = state.first_row_index(
                                self.row_height,
                                visible_len,
                                self.visible_row_slots,
                            );
                            if focused >= first + self.visible_row_slots {
                                state.scroll_offset_y =
                                    (focused + 1 - self.visible_row_slots) as f32 * self.row_height;
                            }
                        }
                        true
                    }
                    _ => false,
                },
                _ => false,
            }
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let col_widths = desc.effective_column_widths(rect.width());
        let mut glyphs = Vec::new();
        let mut hx = rect.origin.x + 10.0;
        for (col_idx, col) in desc.columns.iter().enumerate() {
            let col_w = col_widths.get(col_idx).copied().unwrap_or(col.width);
            let hr = Rect::new(hx, rect.origin.y + 2.0, (col_w - 12.0).max(24.0), 28.0);
            let title_txt = match state.sort_column {
                Some((idx, crate::generic_data_table::SortDirection::Ascending))
                    if idx == col_idx =>
                {
                    format!("{} ▲", col.title)
                }
                Some((idx, crate::generic_data_table::SortDirection::Descending))
                    if idx == col_idx =>
                {
                    format!("{} ▼", col.title)
                }
                _ => col.title.clone(),
            };
            glyphs.extend(text_ctx.shape_line(
                &title_txt,
                hr,
                12.0,
                600,
                AlignX::Left,
                AlignY::Middle,
            ));
            hx += col_w;
        }

        let header_bottom = rect.origin.y + 33.0;
        let visible_len = if desc.total_row_count.is_some() {
            let total = desc.effective_visible_len(state);
            let first_row = desc.effective_first_row_index(state, total);
            for slot_idx in 0..desc.visible_row_slots {
                let logical_idx = first_row + slot_idx;
                if logical_idx >= total {
                    break;
                }
                let Some(local_idx) = logical_idx.checked_sub(desc.row_window_start) else {
                    continue;
                };
                let Some(row_cells) = desc.rows.get(local_idx) else {
                    break;
                };
                let ry = header_bottom + slot_idx as f32 * desc.row_height;
                let mut cx = rect.origin.x + 10.0;
                for (c_idx, col) in desc.columns.iter().enumerate() {
                    let col_w = col_widths.get(c_idx).copied().unwrap_or(col.width);
                    if let Some(cell_text) = row_cells.get(c_idx) {
                        let cell_r = Rect::new(cx, ry, (col_w - 14.0).max(16.0), desc.row_height);
                        glyphs.extend(text_ctx.shape_line(
                            cell_text,
                            cell_r,
                            12.0,
                            400,
                            AlignX::Left,
                            AlignY::Middle,
                        ));
                    }
                    cx += col_w;
                }
            }
            total
        } else {
            let visible_indices = state.resolve_visible_indices(&desc.rows);
            let total = visible_indices.len();
            let first_row = desc.effective_first_row_index(state, total);
            for slot_idx in 0..desc.visible_row_slots {
                let Some(&row_idx) = visible_indices.get(first_row + slot_idx) else {
                    break;
                };
                let Some(row_cells) = desc.rows.get(row_idx) else {
                    continue;
                };
                let ry = header_bottom + slot_idx as f32 * desc.row_height;
                let mut cx = rect.origin.x + 10.0;
                for (c_idx, col) in desc.columns.iter().enumerate() {
                    let col_w = col_widths.get(c_idx).copied().unwrap_or(col.width);
                    if let Some(cell_text) = row_cells.get(c_idx) {
                        let cell_r = Rect::new(cx, ry, (col_w - 14.0).max(16.0), desc.row_height);
                        glyphs.extend(text_ctx.shape_line(
                            cell_text,
                            cell_r,
                            12.0,
                            400,
                            AlignX::Left,
                            AlignY::Middle,
                        ));
                    }
                    cx += col_w;
                }
            }
            total
        };

        if desc.show_summary_footer {
            let footer_r = Rect::new(
                rect.origin.x + 12.0,
                rect.max().y - 27.0,
                (rect.size.x - 24.0).max(24.0),
                25.0,
            );
            let summary = if !desc.summary_text.is_empty() {
                desc.summary_text.clone()
            } else {
                format!(
                    "Showing {} of {} records",
                    visible_len.min(desc.visible_row_slots),
                    visible_len
                )
            };
            glyphs.extend(text_ctx.shape_line(
                &summary,
                footer_r,
                11.5,
                500,
                AlignX::Left,
                AlignY::Middle,
            ));
        }

        emit_generic_data_table(node, &desc, state, control, &glyphs)
    }
}

// ============================================================================
// 扩展声明式控件：HotkeyInput / ColorPicker / CodeBlock / NumberInput /
// Combobox / AutoComplete / Tabs / Chart / SplitPane
// ============================================================================

impl crate::hotkey_input::HotkeyInputDesc {
    /// 创建无 Rect 的快捷键录制器描述符。
    #[must_use]
    pub fn shortcut(shortcut_text: impl Into<String>) -> Self {
        Self::new(Rect::ZERO, shortcut_text)
    }

    /// 配置强类型多步/多设备输入序列。
    #[must_use]
    pub fn sequence(mut self, sequence: Option<unbound_input::InputSequence>) -> Self {
        self.sequence = sequence;
        self
    }

    /// 配置触发时机。
    #[must_use]
    pub const fn phase(mut self, phase: unbound_input::TriggerPhase) -> Self {
        self.phase = phase;
        self
    }

    /// 配置键帽显示方言。
    #[must_use]
    pub const fn dialect(mut self, dialect: unbound_input::KeyDisplayDialect) -> Self {
        self.dialect = dialect;
        self
    }

    /// 设置录制状态。
    #[must_use]
    pub fn recording(mut self, recording: bool) -> Self {
        self.recording = recording;
        self
    }

    /// 设置冲突告警状态。
    #[must_use]
    pub fn conflict(mut self, conflict: bool) -> Self {
        self.conflict = conflict;
        self
    }

    /// 设置无障碍标签。
    #[must_use]
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }
}

impl UiWidget for crate::hotkey_input::HotkeyInputDesc {
    type State = crate::hotkey_input::HotkeyInputState;

    fn initial_state(&self) -> Self::State {
        crate::hotkey_input::HotkeyInputState {
            sequence: self.sequence.clone(),
            phase: self.phase,
            recording: self.recording,
            conflict: self.conflict,
            ..Default::default()
        }
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let hint_w = if let Some(spec) = self.resolve_display_spec() {
            crate::shortcut_hint::ShortcutHintDesc::from_spec(Rect::ZERO, spec)
                .with_variant(crate::kbd::KbdVariant::Plain)
                .with_size(crate::kbd::KbdSize::Sm)
                .with_dialect(self.dialect)
                .compute_layout(Some(text_ctx))
                .bounds
                .width()
        } else {
            text_ctx.measure_line(&self.shortcut_text, 12.5, 500).x
        };
        Vec2::new(
            (hint_w + 48.0).max(self.rect.width()).max(148.0),
            self.rect.height().max(32.0),
        )
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            match event {
                WidgetInputEvent::PointerDown { pos, .. } => {
                    let clear_r = Rect::new(
                        rect.max().x - 20.0,
                        rect.origin.y + (rect.height() - 16.0) * 0.5,
                        16.0,
                        16.0,
                    );
                    if clear_r.contains_point(*pos)
                        && (state.chord.is_some() || state.sequence.is_some())
                    {
                        state.clear();
                        return WidgetReduceOutcome::consumed();
                    }
                    state.recording = !state.recording;
                    true
                }
                // shortcut-gate: allow: HotkeyInput 快捷键录制器需捕获原始物理按键
                WidgetInputEvent::KeyDown(chord) if state.recording => {
                    let _ = state.handle_key(*chord, &[]);
                    true
                }
                _ => false,
            }
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        desc.sequence = state.sequence.clone().or_else(|| self.sequence.clone());
        desc.phase = state.phase;
        if let Some(seq_text) = state.formatted_sequence() {
            desc.shortcut_text = seq_text;
        } else if state.sequence.is_none() && state.chord.is_none() {
            desc.shortcut_text.clear();
        }
        desc.recording = state.recording;
        desc.conflict = desc.conflict || state.conflict;
        let placeholder_glyphs = if desc.recording {
            let text_r = Rect::new(
                rect.origin.x + 12.0,
                rect.origin.y + 4.0,
                (rect.width() - 36.0).max(16.0),
                (rect.height() - 8.0).max(12.0),
            );
            text_ctx.shape_line(
                "Press a shortcut...",
                text_r,
                12.0,
                500,
                AlignX::Center,
                AlignY::Middle,
            )
        } else if desc.resolve_display_spec().is_none() {
            let text_r = Rect::new(
                rect.origin.x + 12.0,
                rect.origin.y + 4.0,
                (rect.width() - 36.0).max(16.0),
                (rect.height() - 8.0).max(12.0),
            );
            text_ctx.shape_line(
                "Not bound",
                text_r,
                12.0,
                500,
                AlignX::Center,
                AlignY::Middle,
            )
        } else {
            Vec::new()
        };
        crate::hotkey_input::emit_hotkey_input_with_text_ctx(
            node,
            &desc,
            control,
            &placeholder_glyphs,
            Some(text_ctx),
        )
    }
}

impl crate::color_swatch::ColorSwatchDesc {
    /// 创建无 Rect 的颜色色块描述符。
    #[must_use]
    pub fn swatch(fill: unbound_theme::Token, label: impl Into<String>) -> Self {
        Self::new(Rect::ZERO, fill, label)
    }
}

impl UiWidget for crate::color_swatch::ColorSwatchDesc {
    type State = ();

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(
            self.rect.width().max(crate::color_swatch::SWATCH_SIZE),
            self.rect.height().max(crate::color_swatch::SWATCH_SIZE),
        )
    }

    fn reduce(
        &self,
        _state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        WidgetReduceOutcome::from_consumed(matches!(event, WidgetInputEvent::PointerDown { .. }))
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        crate::color_swatch::emit_color_swatch(node, &desc, control)
    }
}

impl crate::color_picker::ColorPickerDesc {
    /// 创建无 Rect 的颜色选择器描述符。
    #[must_use]
    pub fn picker() -> Self {
        Self::new(Rect::ZERO)
    }
    /// 设置颜色文本显示格式。
    #[must_use]
    pub fn with_format(mut self, format: crate::color_picker::ColorFormat) -> Self {
        self.format = format;
        self
    }
}

impl UiWidget for crate::color_picker::ColorPickerDesc {
    type State = crate::color_picker::ColorPickerState;

    fn claims_pointer_drag(&self) -> bool {
        true
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(220.0), self.rect.height().max(180.0))
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            let mut desc = self.clone();
            desc.rect = rect;
            let layout = desc.layout();
            match event {
                WidgetInputEvent::PointerDown { pos, .. } => {
                    if layout.sv.contains_point(*pos) {
                        state.begin(crate::color_picker::ColorPart::Sv);
                        state.set_from_pointer(
                            crate::color_picker::ColorPart::Sv,
                            pos.x,
                            pos.y,
                            layout.sv,
                        );
                        return WidgetReduceOutcome::consumed();
                    }
                    if layout.hue.contains_point(*pos) {
                        state.begin(crate::color_picker::ColorPart::Hue);
                        state.set_from_pointer(
                            crate::color_picker::ColorPart::Hue,
                            pos.x,
                            pos.y,
                            layout.hue,
                        );
                        return WidgetReduceOutcome::consumed();
                    }
                    if layout.alpha.contains_point(*pos) {
                        state.begin(crate::color_picker::ColorPart::Alpha);
                        state.set_from_pointer(
                            crate::color_picker::ColorPart::Alpha,
                            pos.x,
                            pos.y,
                            layout.alpha,
                        );
                        return WidgetReduceOutcome::consumed();
                    }
                    false
                }
                WidgetInputEvent::PointerDrag { pos } => {
                    if let Some(part) = state.active() {
                        let target_r = match part {
                            crate::color_picker::ColorPart::Sv => layout.sv,
                            crate::color_picker::ColorPart::Hue => layout.hue,
                            crate::color_picker::ColorPart::Alpha => layout.alpha,
                        };
                        state.set_from_pointer(part, pos.x, pos.y, target_r);
                        return WidgetReduceOutcome::consumed();
                    }
                    false
                }
                WidgetInputEvent::PointerUp { .. } | WidgetInputEvent::PointerCancel => {
                    if state.active().is_some() {
                        state.end();
                        return WidgetReduceOutcome::consumed();
                    }
                    false
                }
                _ => false,
            }
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let txt = desc.format.format(state.hsva());
        let label_r = Rect::new(
            rect.origin.x + 12.0,
            rect.max().y - 26.0,
            (rect.width() - 24.0).max(24.0),
            20.0,
        );
        let mut glyphs =
            text_ctx.shape_line(&txt, label_r, 11.5, 500, AlignX::Right, AlignY::Middle);
        crate::color_picker::emit_color_picker(node, &desc, state, control, &mut glyphs)
    }
}

impl crate::code_block::CodeBlockDesc {
    /// 创建无 Rect 的只读语法代码块描述符。
    #[must_use]
    pub fn code(text: impl Into<String>, language: impl Into<String>) -> Self {
        Self::new(Rect::ZERO, text, language)
    }

    /// 设置高亮行号列表（1-based）。
    #[must_use]
    pub fn with_highlight_lines(mut self, lines: Vec<usize>) -> Self {
        self.highlight_lines = lines;
        self
    }

    /// 设置是否显示行号栏。
    #[must_use]
    pub fn with_line_numbers(mut self, show_numbers: bool) -> Self {
        self.show_numbers = show_numbers;
        self
    }
}

impl UiWidget for crate::code_block::CodeBlockDesc {
    type State = crate::code_block::CodeBlockState;

    fn sync_state(&self, state: &mut Self::State) {
        state.highlight_cache.set_language(self.syntax_language());
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let z = self.effective_zoom();
        let lines = self.line_count().clamp(2, 32) as f32;
        Vec2::new(
            self.rect.width().max(320.0),
            (lines * self.effective_line_height() + 12.0 * z)
                .max(self.rect.height())
                .max(48.0 * z),
        )
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let z = desc.effective_zoom();
        let lang = desc.syntax_language();
        let lines: Vec<&str> = desc.text.lines().collect();
        let scroll_y = if state.scroll_y.is_finite() {
            state.scroll_y.max(0.0)
        } else {
            0.0
        };
        let visible = desc.visible_line_range(scroll_y);
        let mut cache = state.highlight_cache.clone();
        cache.set_language(lang);
        let base_style = unbound_text::TextStyle::monospace(desc.effective_font_size());
        let line_num_font_size = desc.effective_line_number_font_size();
        let gutter_w = desc.gutter_width();
        let mut colored_glyphs: Vec<crate::rich_text_line::ColoredGlyphQuad> = Vec::new();
        let mut decorations: Vec<crate::rich_text_line::SpanDecoration> = Vec::new();
        let mut syntax_spans: Vec<unbound_text::syntax::SyntaxSpan> = Vec::new();

        for idx in visible {
            let Some(&line) = lines.get(idx) else {
                continue;
            };
            let mut line_r = desc.line_rect(idx);
            line_r.origin.y -= scroll_y;
            if desc.show_numbers {
                let num_r = Rect::new(
                    rect.origin.x + 4.0 * z,
                    line_r.origin.y,
                    (gutter_w - 10.0 * z).max(8.0 * z),
                    line_r.height(),
                );
                for quad in text_ctx.shape_line_monospace(
                    &format!("{}", desc.start_line + idx),
                    num_r,
                    line_num_font_size,
                    400,
                    AlignX::Right,
                    AlignY::Middle,
                ) {
                    colored_glyphs.push(crate::rich_text_line::ColoredGlyphQuad {
                        quad,
                        color: unbound_text::SpanColor::Token(unbound_theme::Token::TEXT_SECONDARY),
                        opacity: 1.0,
                    });
                }
            }
            let code_r = Rect::new(
                rect.origin.x + gutter_w + 10.0 * z,
                line_r.origin.y,
                (rect.width() - gutter_w - 18.0 * z).max(16.0 * z),
                line_r.height(),
            );
            cache.highlight_visible_line(&lines, idx, &mut syntax_spans);
            let text_spans = unbound_text::syntax::spans_to_text_spans(&syntax_spans, &base_style);
            let rich_desc = crate::rich_text_line::RichTextLineDesc::new(code_r, line, text_spans)
                .with_base_style(base_style.clone())
                .with_default_color(unbound_theme::Token::CODE_TEXT)
                .with_monospace(true)
                .with_align(AlignX::Left, AlignY::Middle);
            let (line_glyphs, line_decs) = text_ctx.shape_rich_line(&rich_desc);
            colored_glyphs.extend(line_glyphs);
            decorations.extend(line_decs);
        }

        if let Some(badge_r) = desc.language_badge_rect() {
            for quad in text_ctx.shape_line(
                lang.display_name(),
                badge_r,
                desc.effective_badge_font_size(),
                500,
                AlignX::Center,
                AlignY::Middle,
            ) {
                colored_glyphs.push(crate::rich_text_line::ColoredGlyphQuad {
                    quad,
                    color: unbound_text::SpanColor::Token(unbound_theme::Token::TEXT_SECONDARY),
                    opacity: 1.0,
                });
            }
        }

        crate::code_block::emit_code_block_colored(
            node,
            &desc,
            state,
            &colored_glyphs,
            &decorations,
            control,
        )
    }
}

impl crate::number_input::NumberInputDesc {
    /// 创建无 Rect 的数字输入框描述符。
    #[must_use]
    pub fn number(min: f64, max: f64) -> Self {
        Self::new(Rect::ZERO, min, max)
    }

    /// 设置微调步长。
    #[must_use]
    pub fn with_step(mut self, step: f64) -> Self {
        self.step = step;
        self
    }

    /// 设置小数精度。
    #[must_use]
    pub fn with_precision(mut self, precision: u8) -> Self {
        self.precision = precision;
        self
    }

    /// 设置单位后缀。
    #[must_use]
    pub fn with_unit(mut self, unit: impl Into<String>) -> Self {
        self.unit = unit.into();
        self
    }
}

impl UiWidget for crate::number_input::NumberInputDesc {
    type State = crate::number_input::NumberInputState;

    fn claims_pointer_drag(&self) -> bool {
        true
    }

    fn initial_state(&self) -> Self::State {
        crate::number_input::NumberInputState::new(self.min.max(0.0).min(self.max))
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let width = if self.rect.width() > 0.0 {
            self.rect.width()
        } else {
            crate::number_input::NUMBER_INPUT_DEFAULT_WIDTH
        };
        Vec2::new(
            width,
            self.rect
                .height()
                .max(unbound_theme::typography::geometry::INPUT_HEIGHT),
        )
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        if self.disabled {
            return WidgetReduceOutcome::ignored();
        }
        let mut desc = self.clone();
        desc.rect = rect;
        match event {
            WidgetInputEvent::PointerDown { pos, .. } => {
                if crate::number_input::spin_up_rect(rect).contains_point(*pos) {
                    return if state.step_by(1, &desc) {
                        WidgetReduceOutcome::with_intent(WidgetIntent::ValueChanged(
                            state.value() as f32
                        ))
                    } else {
                        WidgetReduceOutcome::consumed()
                    };
                }
                if crate::number_input::spin_down_rect(rect).contains_point(*pos) {
                    return if state.step_by(-1, &desc) {
                        WidgetReduceOutcome::with_intent(WidgetIntent::ValueChanged(
                            state.value() as f32
                        ))
                    } else {
                        WidgetReduceOutcome::consumed()
                    };
                }
                state.begin_drag(pos.x);
                WidgetReduceOutcome::consumed()
            }
            WidgetInputEvent::PointerDrag { pos } => {
                if state.drag_to(pos.x, false, false, &desc) {
                    WidgetReduceOutcome::with_intent(WidgetIntent::ValueChanged(
                        state.value() as f32
                    ))
                } else {
                    WidgetReduceOutcome::ignored()
                }
            }
            WidgetInputEvent::PointerUp { .. } | WidgetInputEvent::PointerCancel => {
                if state.is_dragging() {
                    state.end_drag();
                    WidgetReduceOutcome::consumed()
                } else {
                    WidgetReduceOutcome::ignored()
                }
            }
            WidgetInputEvent::TextInput(text)
            | WidgetInputEvent::ImeCommit(text)
            | WidgetInputEvent::Paste(text)
                if state.is_editing() =>
            {
                let _ = state.edit_event(
                    &desc,
                    &crate::text_input::TextInputEvent::Insert(text.clone()),
                );
                WidgetReduceOutcome::consumed()
            }
            WidgetInputEvent::Command { id, .. } if !state.is_editing() => {
                use unbound_input::commands::builtin_commands as bc;
                match id.as_str() {
                    bc::NAV_UP => {
                        let _ = state.step_by(1, &desc);
                        WidgetReduceOutcome::with_intent(WidgetIntent::ValueChanged(
                            state.value() as f32
                        ))
                    }
                    bc::NAV_DOWN => {
                        let _ = state.step_by(-1, &desc);
                        WidgetReduceOutcome::with_intent(WidgetIntent::ValueChanged(
                            state.value() as f32
                        ))
                    }
                    bc::NAV_PAGE_UP => {
                        let _ = state.step_by(10, &desc);
                        WidgetReduceOutcome::with_intent(WidgetIntent::ValueChanged(
                            state.value() as f32
                        ))
                    }
                    bc::NAV_PAGE_DOWN => {
                        let _ = state.step_by(-10, &desc);
                        WidgetReduceOutcome::with_intent(WidgetIntent::ValueChanged(
                            state.value() as f32
                        ))
                    }
                    bc::NAV_HOME => {
                        let _ = state.set_value(desc.min, &desc);
                        WidgetReduceOutcome::with_intent(WidgetIntent::ValueChanged(
                            state.value() as f32
                        ))
                    }
                    bc::NAV_END => {
                        let _ = state.set_value(desc.max, &desc);
                        WidgetReduceOutcome::with_intent(WidgetIntent::ValueChanged(
                            state.value() as f32
                        ))
                    }
                    bc::NAV_CONFIRM => {
                        state.begin_edit(&desc);
                        WidgetReduceOutcome::consumed()
                    }
                    _ => WidgetReduceOutcome::ignored(),
                }
            }
            // shortcut-gate: allow: L0 数字输入框文本编辑态按键
            WidgetInputEvent::KeyDown(chord) if state.is_editing() => {
                if chord.ctrl || chord.alt || chord.meta {
                    return WidgetReduceOutcome::ignored();
                }
                // shortcut-gate: allow: L0 数值文本编辑态本地字符光标与提交逃生
                match chord.key {
                    KeyName::Named("Enter") => {
                        if let Some(committed) = state.commit_edit(&desc) {
                            WidgetReduceOutcome::with_intent(WidgetIntent::ValueChanged(
                                committed as f32,
                            ))
                        } else {
                            WidgetReduceOutcome::consumed()
                        }
                    }
                    KeyName::Named("Escape") => {
                        state.cancel_edit();
                        WidgetReduceOutcome::consumed()
                    }
                    KeyName::Named("Backspace") => {
                        let _ =
                            state.edit_event(&desc, &crate::text_input::TextInputEvent::Backspace);
                        WidgetReduceOutcome::consumed()
                    }
                    KeyName::Named("Delete") => {
                        let _ = state.edit_event(&desc, &crate::text_input::TextInputEvent::Delete);
                        WidgetReduceOutcome::consumed()
                    }
                    KeyName::Named("ArrowLeft") => {
                        let _ = state.edit_event(
                            &desc,
                            &crate::text_input::TextInputEvent::MoveLeft {
                                extend: chord.shift,
                            },
                        );
                        WidgetReduceOutcome::consumed()
                    }
                    KeyName::Named("ArrowRight") => {
                        let _ = state.edit_event(
                            &desc,
                            &crate::text_input::TextInputEvent::MoveRight {
                                extend: chord.shift,
                            },
                        );
                        WidgetReduceOutcome::consumed()
                    }
                    KeyName::Named("Home") => {
                        let _ = state.edit_event(
                            &desc,
                            &crate::text_input::TextInputEvent::Home {
                                extend: chord.shift,
                            },
                        );
                        WidgetReduceOutcome::consumed()
                    }
                    KeyName::Named("End") => {
                        let _ = state.edit_event(
                            &desc,
                            &crate::text_input::TextInputEvent::End {
                                extend: chord.shift,
                            },
                        );
                        WidgetReduceOutcome::consumed()
                    }
                    _ => WidgetReduceOutcome::ignored(),
                }
            }
            _ => WidgetReduceOutcome::ignored(),
        }
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let text_r = crate::number_input::number_text_rect(rect);
        let display = state.display_text(&desc);
        let mut glyphs =
            text_ctx.shape_line(&display, text_r, 13.0, 500, AlignX::Left, AlignY::Middle);
        crate::number_input::emit_number_input(node, &desc, state, control, &mut glyphs)
    }
}

impl crate::combobox::ComboboxDesc {
    /// 创建无 Rect 的可搜索组合框描述符。
    #[must_use]
    pub fn options(items: Vec<crate::combobox::ComboItem>) -> Self {
        Self::new(Rect::ZERO, items)
    }

    /// 设置占位文本。
    #[must_use]
    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }
}

impl UiWidget for crate::combobox::ComboboxDesc {
    type State = crate::combobox::ComboboxState;

    fn layout_transition_snapshot(
        &self,
        rect: Rect,
        state: &Self::State,
    ) -> Option<crate::layout_transition::WidgetLayoutTransitionSnapshot> {
        let mut desc = self.clone();
        desc.rect = rect;
        let viewport = desc
            .viewport
            .filter(|v| v.width() > 0.0 && v.height() > 0.0)
            .unwrap_or_else(|| {
                Rect::new(0.0, 0.0, rect.max().x.max(1280.0), rect.max().y.max(800.0))
            });
        Some(desc.layout_transition_snapshot(state, viewport))
    }

    fn initial_state(&self) -> Self::State {
        crate::combobox::ComboboxState::new(self)
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let width = if self.rect.width() > 0.0 {
            self.rect.width()
        } else {
            let max_text_w = self.measure_longest_display_width(text_ctx);
            (max_text_w + crate::combobox::COMBO_TRIGGER_CHROME_X).clamp(
                crate::combobox::COMBO_MIN_WIDTH,
                crate::combobox::COMBO_MAX_WIDTH,
            )
        };
        Vec2::new(
            width,
            self.rect
                .height()
                .max(unbound_theme::typography::geometry::INPUT_HEIGHT),
        )
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        match event {
            WidgetInputEvent::PointerDown { .. } => {
                if state.is_open() {
                    state.close();
                } else {
                    state.open(self);
                }
                WidgetReduceOutcome::consumed()
            }
            WidgetInputEvent::Command { id, .. } => {
                use unbound_input::commands::builtin_commands as bc;
                match id.as_str() {
                    bc::DROPDOWN_OPEN if !state.is_open() => {
                        state.open(self);
                        WidgetReduceOutcome::consumed()
                    }
                    bc::DROPDOWN_CLOSE if state.is_open() => {
                        state.close();
                        WidgetReduceOutcome::consumed()
                    }
                    _ => {
                        let key = match id.as_str() {
                            bc::NAV_DOWN => crate::combobox::ComboboxKey::Down,
                            bc::NAV_UP => crate::combobox::ComboboxKey::Up,
                            bc::NAV_HOME => crate::combobox::ComboboxKey::Home,
                            bc::NAV_END => crate::combobox::ComboboxKey::End,
                            bc::NAV_CONFIRM => crate::combobox::ComboboxKey::Enter,
                            bc::NAV_CANCEL => crate::combobox::ComboboxKey::Escape,
                            _ => return WidgetReduceOutcome::ignored(),
                        };
                        let outcome = state.key(self, key);
                        if let Some(idx) = outcome.committed {
                            WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(idx))
                        } else {
                            WidgetReduceOutcome::from_consumed(outcome.handled)
                        }
                    }
                }
            }
            _ => WidgetReduceOutcome::ignored(),
        }
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let display = {
            let txt = state.display_text(&desc);
            if txt.is_empty() {
                desc.placeholder.clone()
            } else {
                txt
            }
        };
        let text_r = desc.text_rect();
        let mut glyphs = text_ctx.shape_line_ellipsized(
            &display,
            text_r,
            13.0,
            400,
            AlignX::Left,
            AlignY::Middle,
        );
        let mut out =
            crate::combobox::emit_combobox_trigger(node, &desc, state, control, &mut glyphs);
        if !control.disabled {
            let viewport = desc
                .viewport
                .filter(|v| v.width() > 0.0 && v.height() > 0.0)
                .unwrap_or_else(|| {
                    Rect::new(0.0, 0.0, rect.max().x.max(1280.0), rect.max().y.max(800.0))
                });
            if let Some(popup_layout) =
                desc.compute_popup_layout_with_text_ctx(state, viewport, text_ctx)
            {
                let popup = popup_layout.popup_rect;
                let list_x = popup_layout.list_viewport.origin.x + 8.0;
                let list_w = (popup_layout.list_viewport.width() - 16.0).max(16.0);
                let row_h = crate::combobox::COMBO_ROW;
                let mut popup_glyphs = Vec::new();
                for pos in popup_layout.first_visible..popup_layout.last_visible {
                    let item_idx = state.filtered()[pos];
                    let row_rect = Rect::new(
                        list_x,
                        popup_layout.list_viewport.origin.y + pos as f32 * row_h
                            - popup_layout.scroll_y,
                        list_w,
                        row_h,
                    );
                    if let Some(item) = desc.items.get(item_idx) {
                        popup_glyphs.extend(text_ctx.shape_line_ellipsized(
                            &item.label,
                            row_rect,
                            13.0,
                            400,
                            AlignX::Left,
                            AlignY::Middle,
                        ));
                    }
                }
                let mut popup_out = crate::combobox::emit_combobox_popup_with_placement(
                    &desc,
                    state,
                    popup,
                    popup_layout.chosen_placement,
                    None,
                    &mut popup_glyphs,
                );
                let per_node_overlay_key = crate::combobox::combobox_overlay_key(node);
                for overlay in &mut popup_out.overlays {
                    overlay.key = per_node_overlay_key;
                }
                out.overlays.extend(popup_out.overlays);
                out.scroll_areas.extend(popup_out.scroll_areas);
            }
        }
        out
    }
}

impl crate::autocomplete::AutoCompleteDesc {
    /// 创建无 Rect 的自动补全输入框描述符。
    #[must_use]
    pub fn input(value: impl Into<String>, suggestions: Vec<String>) -> Self {
        let count = suggestions.len();
        Self::new(Rect::ZERO, value, count).with_suggestions(suggestions, false)
    }
}

impl UiWidget for crate::autocomplete::AutoCompleteDesc {
    type State = crate::autocomplete::AutoCompleteState;

    fn layout_transition_snapshot(
        &self,
        rect: Rect,
        state: &Self::State,
    ) -> Option<crate::layout_transition::WidgetLayoutTransitionSnapshot> {
        let mut desc = self.clone();
        desc.rect = rect;
        desc.open = desc.open || state.open;
        desc.suggestions = state
            .filter(&self.suggestions)
            .into_iter()
            .map(str::to_owned)
            .collect();
        desc.suggestion_count = desc.suggestions.len();
        Some(desc.layout_transition_snapshot_for_viewport(&[], desc.viewport))
    }

    fn initial_state(&self) -> Self::State {
        crate::autocomplete::AutoCompleteState {
            query: self.value.clone(),
            highlighted: 0,
            open: self.open,
        }
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        // AutoSuggestBox 与 NumberBox / TextBox 共用 32px 标准行高。
        Vec2::new(
            self.rect.width().max(180.0),
            self.rect
                .height()
                .max(unbound_theme::typography::geometry::INPUT_HEIGHT),
        )
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            let filtered: Vec<String> = state
                .filter(&self.suggestions)
                .into_iter()
                .map(str::to_owned)
                .collect();
            let visible_count = filtered.len().min(6);
            match event {
                WidgetInputEvent::PointerDown { pos, .. } => {
                    if state.open && visible_count > 0 {
                        let mut hit_desc = self.clone();
                        hit_desc.rect = rect;
                        hit_desc.open = true;
                        hit_desc.suggestions = filtered.clone();
                        hit_desc.suggestion_count = filtered.len();
                        if let Some(popup_layout) = hit_desc.compute_popup_layout(hit_desc.viewport)
                        {
                            if let Some(&(idx, _)) = popup_layout
                                .visible_rows
                                .iter()
                                .find(|(_, row_r)| row_r.contains_point(*pos))
                            {
                                if let Some(chosen) = filtered.get(idx) {
                                    state.query = chosen.clone();
                                    state.highlighted = idx;
                                    state.open = false;
                                    return WidgetReduceOutcome::consumed();
                                }
                            }
                        }
                    }
                    state.open = !state.open;
                    true
                }
                WidgetInputEvent::TextInput(txt) => {
                    state.query.push_str(txt);
                    state.highlighted = 0;
                    state.open = true;
                    true
                }
                WidgetInputEvent::Command { id, .. } => match id.as_str() {
                    unbound_input::commands::builtin_commands::DROPDOWN_OPEN if !state.open => {
                        state.open = true;
                        true
                    }
                    unbound_input::commands::builtin_commands::DROPDOWN_CLOSE if state.open => {
                        state.open = false;
                        true
                    }
                    _ => false,
                },
                // shortcut-gate: allow: L0 文本编辑态自动补全退格与候选导航
                WidgetInputEvent::KeyDown(chord) => match chord.key {
                    KeyName::Named("Backspace") => {
                        state.query.pop();
                        state.highlighted = 0;
                        state.open = true;
                        true
                    }
                    KeyName::Named("ArrowDown") => {
                        if !state.open {
                            state.open = true;
                        } else if visible_count > 0 {
                            state.highlighted = (state.highlighted + 1) % visible_count;
                        }
                        true
                    }
                    KeyName::Named("ArrowUp") => {
                        if !state.open {
                            state.open = true;
                        } else if visible_count > 0 {
                            state.highlighted =
                                (state.highlighted + visible_count - 1) % visible_count;
                        }
                        true
                    }
                    KeyName::Named("Enter") => {
                        if state.open {
                            if let Some(chosen) = filtered.get(state.highlighted) {
                                state.query = chosen.clone();
                            }
                            state.open = false;
                            return WidgetReduceOutcome::consumed();
                        }
                        false
                    }
                    KeyName::Named("Escape") => {
                        state.open = false;
                        true
                    }
                    _ => false,
                },
                _ => false,
            }
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        desc.value = state.query.clone();
        let filtered: Vec<String> = state
            .filter(&self.suggestions)
            .into_iter()
            .map(str::to_owned)
            .collect();
        desc.suggestion_count = filtered.len();
        desc.suggestions = filtered;
        desc.open = desc.open || state.open;
        let text_r = Rect::new(
            rect.origin.x + 10.0,
            rect.origin.y + 2.0,
            (rect.width() - 32.0).max(16.0),
            (rect.height() - 4.0).max(16.0),
        );
        let glyphs =
            text_ctx.shape_line(&desc.value, text_r, 13.0, 400, AlignX::Left, AlignY::Middle);
        let mut suggestion_glyphs = Vec::new();
        if !control.disabled
            && let Some(popup_layout) = desc.compute_popup_layout(desc.viewport)
        {
            for &(idx, row_r) in &popup_layout.visible_rows {
                let Some(item) = desc.suggestions.get(idx) else {
                    continue;
                };
                let item_r = Rect::new(
                    row_r.origin.x + 6.0,
                    row_r.origin.y,
                    (row_r.width() - 12.0).max(16.0),
                    row_r.height(),
                );
                suggestion_glyphs.extend(text_ctx.shape_line(
                    item,
                    item_r,
                    12.5,
                    400,
                    AlignX::Left,
                    AlignY::Middle,
                ));
            }
        }
        crate::autocomplete::emit_autocomplete_with_suggestions(
            node,
            &desc,
            control,
            Some(state.highlighted),
            &glyphs,
            &suggestion_glyphs,
        )
    }
}

impl UiWidget for crate::cascader::CascaderDesc {
    type State = crate::cascader::CascaderState;

    fn initial_state(&self) -> Self::State {
        crate::cascader::CascaderState {
            path: self.path.clone(),
            ..Default::default()
        }
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(220.0), self.rect.height().max(36.0))
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        match event {
            WidgetInputEvent::PointerDown { .. } => {
                state.open = !state.open;
                WidgetReduceOutcome::consumed()
            }
            WidgetInputEvent::TextInput(txt) if self.searchable => {
                let mut next = state.search.query().to_owned();
                next.push_str(txt);
                state.set_search_query(next);
                state.open = true;
                WidgetReduceOutcome::consumed()
            }
            WidgetInputEvent::Command { id, .. } => {
                use unbound_input::commands::builtin_commands as bc;
                match id.as_str() {
                    bc::DROPDOWN_OPEN if !state.open => {
                        state.open = true;
                        WidgetReduceOutcome::consumed()
                    }
                    bc::DROPDOWN_CLOSE | bc::NAV_CANCEL if state.open => {
                        state.open = false;
                        WidgetReduceOutcome::consumed()
                    }
                    _ => WidgetReduceOutcome::ignored(),
                }
            }
            _ => WidgetReduceOutcome::ignored(),
        }
    }

    fn layout_transition_snapshot(
        &self,
        rect: Rect,
        state: &Self::State,
    ) -> Option<crate::layout_transition::WidgetLayoutTransitionSnapshot> {
        if !self.searchable {
            return None;
        }
        let mut desc = self.clone();
        desc.rect = rect;
        let viewport = desc
            .viewport
            .filter(|v| v.width() > 0.0 && v.height() > 0.0)
            .unwrap_or_else(|| {
                Rect::new(0.0, 0.0, rect.max().x.max(1280.0), rect.max().y.max(800.0))
            });
        Some(desc.layout_transition_snapshot(state, viewport))
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        if !state.path.is_empty() {
            desc.path = state.path.clone();
        }
        let display = desc.path.join(" / ");
        let text_r = Rect::new(
            rect.origin.x + 10.0,
            rect.origin.y + 2.0,
            (rect.width() - 36.0).max(16.0),
            (rect.height() - 4.0).max(16.0),
        );
        let label_glyphs = if display.is_empty() {
            Vec::new()
        } else {
            text_ctx.shape_line_ellipsized(
                &display,
                text_r,
                13.0,
                400,
                AlignX::Left,
                AlignY::Middle,
            )
        };
        let mut out = crate::cascader::emit_cascader(node, &desc, control, &label_glyphs);
        if desc.searchable && state.open && !control.disabled {
            let viewport = desc
                .viewport
                .filter(|v| v.width() > 0.0 && v.height() > 0.0)
                .unwrap_or_else(|| {
                    Rect::new(0.0, 0.0, rect.max().x.max(1280.0), rect.max().y.max(800.0))
                });
            let dd_out = desc.render_searchable_dropdown_overlay(node, state, viewport, text_ctx);
            out.overlays.extend(dd_out.overlays);
            out.scroll_areas.extend(dd_out.scroll_areas);
        }
        out
    }
}

impl crate::tabs::TabsDesc {
    /// 创建无 Rect 的标签页栏描述符。
    #[must_use]
    pub fn titles(titles: &[&str]) -> Self {
        Self::new(Rect::ZERO, titles)
    }
}

impl UiWidget for crate::tabs::TabsDesc {
    type State = crate::tabs::TabsState;

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let tab_w = self.effective_tab_width();
        let w = (self.shell_left_inset() + self.count() as f32 * tab_w + self.add_cluster_width())
            .max(self.rect.width())
            .max(200.0);
        Vec2::new(w, self.rect.height().max(crate::tabs::TAB_STRIP_HEIGHT))
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let mut desc = self.clone();
        desc.rect = rect;
        match event {
            WidgetInputEvent::PointerDown { pos, .. } => {
                if desc.hit_test_close(state.scroll_x, *pos).is_some()
                    || desc.hit_test_add(state.scroll_x, *pos)
                    || desc.hit_test_add_dropdown(state.scroll_x, *pos)
                {
                    return WidgetReduceOutcome::consumed();
                }
                let left_origin = rect.origin.x + desc.shell_left_inset();
                let rel_x = pos.x - left_origin + state.scroll_x;
                let tab_w = desc.effective_tab_width().max(1.0);
                if rel_x >= 0.0 && pos.x <= left_origin + desc.strip_width() {
                    let idx = (rel_x / tab_w).floor() as usize;
                    if idx < desc.count() {
                        state.activate(&desc, idx);
                        state.snap(&desc);
                        return WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(idx));
                    }
                }
                WidgetReduceOutcome::ignored()
            }
            WidgetInputEvent::Command { id, .. } => {
                use unbound_input::commands::builtin_commands as bc;
                let count = desc.count();
                if count == 0 {
                    return WidgetReduceOutcome::ignored();
                }
                let next = match id.as_str() {
                    bc::NAV_LEFT | bc::TAB_PREV => Some((state.active + count - 1) % count),
                    bc::NAV_RIGHT | bc::TAB_NEXT => Some((state.active + 1) % count),
                    bc::NAV_HOME => Some(0),
                    bc::NAV_END => Some(count - 1),
                    bc::NAV_CONFIRM => ctx
                        .active_sub_key
                        .and_then(|sub| {
                            (0..count)
                                .find(|&idx| crate::tabs::tab_item_node(ctx.host_key, idx) == sub)
                        })
                        .or(Some(state.active.min(count - 1))),
                    _ => None,
                };
                if let Some(idx) = next {
                    state.activate(&desc, idx);
                    state.snap(&desc);
                    WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(idx))
                } else {
                    WidgetReduceOutcome::ignored()
                }
            }
            // shortcut-gate: allow: WAI-ARIA Space 激活无对应内置 CommandId
            WidgetInputEvent::KeyDown(chord) => {
                let count = desc.count();
                if count == 0 || chord.ctrl || chord.alt || chord.meta {
                    return WidgetReduceOutcome::ignored();
                }
                // shortcut-gate: allow: WAI-ARIA Space 激活无对应内置 CommandId
                let next = match chord.key {
                    KeyName::Named("Space") | KeyName::Char(' ') => ctx
                        .active_sub_key
                        .and_then(|sub| {
                            (0..count)
                                .find(|&idx| crate::tabs::tab_item_node(ctx.host_key, idx) == sub)
                        })
                        .or(Some(state.active.min(count - 1))),
                    _ => None,
                };
                if let Some(idx) = next {
                    state.activate(&desc, idx);
                    state.snap(&desc);
                    WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(idx))
                } else {
                    WidgetReduceOutcome::ignored()
                }
            }
            _ => WidgetReduceOutcome::ignored(),
        }
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let idle_sub = ControlState {
            disabled: control.disabled,
            ..ControlState::default()
        };
        crate::tabs::emit_tabs_with_control_states(
            node,
            &desc,
            state,
            text_ctx,
            |_idx| control,
            |_idx| idle_sub,
            idle_sub,
        )
    }
}

impl crate::chart::ChartDesc {
    /// 创建无 Rect 的折线/柱状/面积图表描述符。
    #[must_use]
    pub fn plot(series: Vec<crate::chart::ChartSeries>) -> Self {
        Self::new(Rect::ZERO).with_series(series)
    }

    /// 显式指定 X/Y 轴数据范围。
    #[must_use]
    pub fn with_ranges(mut self, x_range: (f32, f32), y_range: (f32, f32)) -> Self {
        self.x_range = x_range;
        self.y_range = y_range;
        self
    }
}

impl UiWidget for crate::chart::ChartDesc {
    type State = crate::chart::ChartState;

    fn claims_pointer_drag(&self) -> bool {
        true
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(320.0), self.rect.height().max(180.0))
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            match event {
                WidgetInputEvent::PointerMove { pos }
                | WidgetInputEvent::PointerDown { pos, .. }
                | WidgetInputEvent::PointerDrag { pos } => {
                    if rect.contains_point(*pos) {
                        state.hover(*pos);
                        true
                    } else if state.pointer.is_some() {
                        state.clear();
                        true
                    } else {
                        false
                    }
                }
                _ => false,
            }
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let mut tooltip_glyphs = Vec::new();
        if let Some(ptr) = state.pointer {
            if let Some((s_idx, p_idx)) = desc.nearest(ptr) {
                let pt = desc.series[s_idx].points[p_idx];
                let mapped = desc.map_point(pt);
                let plot = desc.plot_rect();
                let bubble = Rect::new(
                    (mapped.x + 14.0)
                        .min(plot.max().x - crate::chart::TOOLTIP_SIZE.0)
                        .max(plot.origin.x),
                    (mapped.y - crate::chart::TOOLTIP_SIZE.1 - 8.0).max(plot.origin.y),
                    crate::chart::TOOLTIP_SIZE.0 - 8.0,
                    crate::chart::TOOLTIP_SIZE.1,
                );
                tooltip_glyphs = text_ctx.shape_line(
                    &format!("({:.2}, {:.2})", pt.x, pt.y),
                    bubble,
                    11.5,
                    500,
                    AlignX::Center,
                    AlignY::Middle,
                );
            }
        }
        crate::chart::emit_chart(node, &desc, state, &tooltip_glyphs, control).output
    }
}

impl crate::split_pane::SplitPaneDesc {
    /// 创建无 Rect 的左右分割面板描述符。
    #[must_use]
    pub fn horizontal_pane() -> Self {
        Self::horizontal(Rect::ZERO)
    }

    /// 创建无 Rect 的上下分割面板描述符。
    #[must_use]
    pub fn vertical_pane() -> Self {
        Self::vertical(Rect::ZERO)
    }
}

impl UiWidget for crate::split_pane::SplitPaneDesc {
    type State = crate::split_pane::SplitPaneState;

    fn claims_pointer_drag(&self) -> bool {
        true
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(240.0), self.rect.height().max(160.0))
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            let mut desc = self.clone();
            desc.rect = rect;
            match event {
                WidgetInputEvent::PointerDown { pos, .. } => {
                    state.begin_drag(&desc, *pos);
                    true
                }
                WidgetInputEvent::PointerDrag { pos } => {
                    if state.dragging {
                        state.drag_to(&desc, *pos);
                        return WidgetReduceOutcome::consumed();
                    }
                    false
                }
                WidgetInputEvent::PointerUp { .. } | WidgetInputEvent::PointerCancel => {
                    if state.dragging {
                        state.end_drag();
                        return WidgetReduceOutcome::consumed();
                    }
                    false
                }
                _ => false,
            }
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        crate::split_pane::emit_split_pane(
            node,
            &desc,
            state,
            control,
            crate::split_pane::SplitPaneTokens::standard(),
        )
    }
}

impl UiWidget for WidgetCatalogId {
    type State = ();

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let m = text_ctx.measure_line(self.module_name(), 13.0, 500);
        Vec2::new((m.x + 48.0).max(220.0), 64.0)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        emit_widget_with_shaper(
            *self,
            node,
            control,
            rect,
            CatalogParams::default(),
            |text, origin, size| {
                let line_r = Rect::new(origin.x, origin.y, 400.0, (size * 1.4).max(16.0));
                text_ctx.shape_line(text, line_r, size, 400, AlignX::Left, AlignY::Top)
            },
        )
    }
}

impl UiWidget for crate::media_transport_controls::MediaProgressBarDesc {
    type State = crate::media_transport_controls::MediaProgressBarState;

    fn claims_pointer_drag(&self) -> bool {
        true
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(200.0), self.rect.height().max(24.0))
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            let mut desc = self.clone();
            desc.rect = rect;
            let track = desc.track_rect(true);
            match event {
                WidgetInputEvent::PointerMove { pos } => {
                    if rect.contains_point(*pos) {
                        let prev = state.hover_ratio();
                        let next = state.update_hover(pos.x, track);
                        prev.is_none_or(|p| (p - next).abs() > 1e-4)
                    } else if state.hover_ratio().is_some() {
                        state.clear_hover();
                        true
                    } else {
                        false
                    }
                }
                WidgetInputEvent::PointerDown { pos, .. } => {
                    if rect.contains_point(*pos) {
                        state.begin_scrub(pos.x, track);
                        true
                    } else {
                        false
                    }
                }
                WidgetInputEvent::PointerDrag { pos } => {
                    if state.is_scrubbing() {
                        state.update_scrub(pos.x, track);
                        true
                    } else {
                        false
                    }
                }
                WidgetInputEvent::PointerUp { pos, .. } => {
                    if state.is_scrubbing() {
                        state.update_scrub(pos.x, track);
                        state.end_scrub();
                        true
                    } else {
                        false
                    }
                }
                WidgetInputEvent::PointerCancel => {
                    if state.is_scrubbing() {
                        state.end_scrub();
                        true
                    } else {
                        false
                    }
                }
                WidgetInputEvent::Command { id, .. } => match id.as_str() {
                    unbound_input::commands::builtin_commands::MEDIA_SEEK_BACKWARD => {
                        state.step_seconds(
                            -crate::media_transport_controls::MEDIA_DEFAULT_STEP_SECONDS,
                        );
                        true
                    }
                    unbound_input::commands::builtin_commands::MEDIA_SEEK_FORWARD => {
                        state.step_seconds(
                            crate::media_transport_controls::MEDIA_DEFAULT_STEP_SECONDS,
                        );
                        true
                    }
                    unbound_input::commands::builtin_commands::MEDIA_SEEK_START => {
                        state.seek_to_ratio(0.0);
                        true
                    }
                    unbound_input::commands::builtin_commands::MEDIA_SEEK_END => {
                        state.seek_to_ratio(1.0);
                        true
                    }
                    _ => false,
                },
                _ => false,
            }
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        crate::media_transport_controls::emit_media_progress_bar(node, &desc, state, control, &[])
    }
}

impl UiWidget for crate::media_transport_controls::MediaTransportControlsDesc {
    type State = crate::media_transport_controls::MediaTransportControlsState;

    fn claims_pointer_drag(&self) -> bool {
        true
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let min_h = match self.layout {
            crate::media_transport_controls::MediaTransportLayout::Full => {
                crate::media_transport_controls::MEDIA_TRANSPORT_FULL_HEIGHT
            }
            crate::media_transport_controls::MediaTransportLayout::Compact => {
                crate::media_transport_controls::MEDIA_TRANSPORT_COMPACT_HEIGHT
            }
        };
        let min_w = match self.layout {
            crate::media_transport_controls::MediaTransportLayout::Full => 420.0,
            crate::media_transport_controls::MediaTransportLayout::Compact => 280.0,
        };
        Vec2::new(self.rect.width().max(min_w), self.rect.height().max(min_h))
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            let mut desc = self.clone();
            desc.rect = rect;
            let layout = desc.compute_layout();
            match event {
                WidgetInputEvent::PointerMove { pos } => {
                    let inside = rect.contains_point(*pos);
                    let mut changed = state.is_hovered() != inside;
                    state.set_hovered(inside);
                    if layout.progress_bar.contains_point(*pos) {
                        let p_desc = crate::media_transport_controls::MediaProgressBarDesc::new(
                            layout.progress_bar,
                        );
                        let track = p_desc.track_rect(true);
                        let prev = state.progress.hover_ratio();
                        let next = state.progress.update_hover(pos.x, track);
                        if prev.is_none_or(|p| (p - next).abs() > 1e-4) {
                            changed = true;
                        }
                    } else if state.progress.hover_ratio().is_some() {
                        state.progress.clear_hover();
                        changed = true;
                    }
                    changed
                }
                WidgetInputEvent::PointerDown { pos, .. } => {
                    if layout.progress_bar.contains_point(*pos) {
                        let p_desc = crate::media_transport_controls::MediaProgressBarDesc::new(
                            layout.progress_bar,
                        );
                        state.progress.begin_scrub(pos.x, p_desc.track_rect(true));
                        return WidgetReduceOutcome::consumed();
                    }
                    if layout.play_pause.contains_point(*pos) {
                        state.toggle_play_pause();
                        return WidgetReduceOutcome::consumed();
                    }
                    if layout.step_backward.is_some_and(|r| r.contains_point(*pos)) {
                        state.step_backward();
                        return WidgetReduceOutcome::consumed();
                    }
                    if layout.step_forward.is_some_and(|r| r.contains_point(*pos)) {
                        state.step_forward();
                        return WidgetReduceOutcome::consumed();
                    }
                    if layout.volume_toggle.is_some_and(|r| r.contains_point(*pos)) {
                        state.toggle_mute();
                        return WidgetReduceOutcome::consumed();
                    }
                    if let Some(vol_rect) = layout.volume_slider.filter(|r| r.contains_point(*pos))
                    {
                        let ratio =
                            crate::media_transport_controls::media_ratio_from_x(pos.x, vol_rect);
                        state.set_volume(ratio);
                        state.set_volume_scrubbing(true);
                        return WidgetReduceOutcome::consumed();
                    }
                    if layout.time_label.contains_point(*pos) {
                        state.progress.toggle_time_mode();
                        return WidgetReduceOutcome::consumed();
                    }
                    if layout.playback_rate.is_some_and(|r| r.contains_point(*pos)) {
                        state.cycle_playback_rate();
                        return WidgetReduceOutcome::consumed();
                    }
                    if layout.audio_track.is_some_and(|r| r.contains_point(*pos)) {
                        state.cycle_audio_track();
                        return WidgetReduceOutcome::consumed();
                    }
                    if layout.repeat_mode.is_some_and(|r| r.contains_point(*pos)) {
                        state.cycle_repeat_mode();
                        return WidgetReduceOutcome::consumed();
                    }
                    if layout.fullscreen.is_some_and(|r| r.contains_point(*pos)) {
                        state.toggle_fullscreen();
                        return WidgetReduceOutcome::consumed();
                    }
                    false
                }
                WidgetInputEvent::PointerDrag { pos } => {
                    if state.progress.is_scrubbing() {
                        let p_desc = crate::media_transport_controls::MediaProgressBarDesc::new(
                            layout.progress_bar,
                        );
                        state.progress.update_scrub(pos.x, p_desc.track_rect(true));
                        return WidgetReduceOutcome::consumed();
                    }
                    if state.is_volume_scrubbing() {
                        if let Some(vol_rect) = layout.volume_slider {
                            let ratio = crate::media_transport_controls::media_ratio_from_x(
                                pos.x, vol_rect,
                            );
                            state.set_volume(ratio);
                            return WidgetReduceOutcome::consumed();
                        }
                    }
                    false
                }
                WidgetInputEvent::PointerUp { pos, .. } => {
                    let mut changed = false;
                    if state.progress.is_scrubbing() {
                        let p_desc = crate::media_transport_controls::MediaProgressBarDesc::new(
                            layout.progress_bar,
                        );
                        let track = p_desc.track_rect(true);
                        state.progress.update_scrub(pos.x, track);
                        state.progress.end_scrub();
                        changed = true;
                    }
                    if state.is_volume_scrubbing() {
                        state.set_volume_scrubbing(false);
                        changed = true;
                    }
                    changed
                }
                WidgetInputEvent::PointerCancel => {
                    let mut changed = false;
                    if state.progress.is_scrubbing() {
                        state.progress.end_scrub();
                        changed = true;
                    }
                    if state.is_volume_scrubbing() {
                        state.set_volume_scrubbing(false);
                        changed = true;
                    }
                    changed
                }
                WidgetInputEvent::Command { id, .. } => match id.as_str() {
                    unbound_input::commands::builtin_commands::MEDIA_PLAY_PAUSE => {
                        state.toggle_play_pause();
                        true
                    }
                    unbound_input::commands::builtin_commands::MEDIA_SEEK_BACKWARD => {
                        state.step_backward();
                        true
                    }
                    unbound_input::commands::builtin_commands::MEDIA_SEEK_FORWARD => {
                        state.step_forward();
                        true
                    }
                    unbound_input::commands::builtin_commands::MEDIA_SEEK_START => {
                        state.progress.seek_to_ratio(0.0);
                        true
                    }
                    unbound_input::commands::builtin_commands::MEDIA_SEEK_END => {
                        state.progress.seek_to_ratio(1.0);
                        true
                    }
                    _ => false,
                },
                _ => false,
            }
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let layout = desc.compute_layout();
        let mut glyphs = Vec::new();
        let time_str = format!(
            "{} / {}",
            state.progress.formatted_time(),
            state.progress.formatted_duration()
        );
        glyphs.extend(text_ctx.shape_line_ellipsized(
            &time_str,
            layout.time_label,
            12.0,
            400,
            AlignX::Right,
            AlignY::Middle,
        ));
        if let Some(rate_rect) = layout.playback_rate {
            let rate_str = state.formatted_playback_rate();
            glyphs.extend(text_ctx.shape_line_ellipsized(
                &rate_str,
                rate_rect,
                12.0,
                500,
                AlignX::Center,
                AlignY::Middle,
            ));
        }
        crate::media_transport_controls::emit_media_transport_controls(
            node, &desc, state, control, &glyphs,
        )
    }
}

impl UiWidget for SegmentedDesc {
    type State = SegmentedState;

    fn initial_state(&self) -> Self::State {
        SegmentedState::new(self.selected.min(self.count().saturating_sub(1)))
    }

    fn sync_state(&self, state: &mut Self::State) {
        let count = self.count();
        let clamped = self.selected.min(count.saturating_sub(1));
        if state.selected != clamped {
            state.selected = clamped;
        }
        if state
            .hovered_slot
            .is_some_and(|idx| idx >= count || self.is_disabled(idx))
        {
            state.hovered_slot = None;
        }
        if state
            .pressed_slot
            .is_some_and(|idx| idx >= count || self.is_disabled(idx))
        {
            state.pressed_slot = None;
        }
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let mut total_w = 8.0_f32;
        for (idx, label) in self.labels.iter().enumerate() {
            let slot_w = self
                .item_widths
                .as_ref()
                .and_then(|w| w.get(idx).copied())
                .unwrap_or_else(|| text_ctx.measure_line(label, 13.0, 500).x + 24.0);
            total_w += slot_w.max(40.0);
        }
        Vec2::new(
            total_w.max(self.rect.width()).max(80.0),
            self.rect.height().max(32.0),
        )
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let mut desc = self.clone();
        desc.rect = rect;
        match event {
            WidgetInputEvent::PointerMove { pos } => {
                let next_hover = desc
                    .slot_index_at(*pos)
                    .filter(|&idx| !desc.is_disabled(idx));
                if state.hovered_slot != next_hover {
                    state.hovered_slot = next_hover;
                    WidgetReduceOutcome::consumed()
                } else {
                    WidgetReduceOutcome::ignored()
                }
            }
            WidgetInputEvent::PointerDown { pos, .. } => {
                let Some(idx) = desc.slot_index_at(*pos) else {
                    return WidgetReduceOutcome::ignored();
                };
                if desc.is_disabled(idx) {
                    return WidgetReduceOutcome::ignored();
                }
                state.pressed_slot = Some(idx);
                state.hovered_slot = Some(idx);
                state.selected = idx;
                WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(idx))
            }
            WidgetInputEvent::PointerUp { .. } => {
                WidgetReduceOutcome::from_consumed(state.pressed_slot.take().is_some())
            }
            WidgetInputEvent::Command { id, .. } => {
                use unbound_input::commands::builtin_commands as bc;
                let next = match id.as_str() {
                    bc::NAV_LEFT => {
                        let candidate =
                            reduce_segmented_key(&desc, state.selected, SegmentedKey::ArrowLeft);
                        (candidate != state.selected && !desc.is_disabled(candidate))
                            .then_some(candidate)
                    }
                    bc::NAV_RIGHT => {
                        let candidate =
                            reduce_segmented_key(&desc, state.selected, SegmentedKey::ArrowRight);
                        (candidate != state.selected && !desc.is_disabled(candidate))
                            .then_some(candidate)
                    }
                    bc::NAV_HOME => (0..desc.count()).find(|&idx| !desc.is_disabled(idx)),
                    bc::NAV_END => (0..desc.count()).rev().find(|&idx| !desc.is_disabled(idx)),
                    bc::NAV_CONFIRM => ctx
                        .active_sub_key
                        .and_then(|sub| {
                            (0..desc.count()).find(|&idx| {
                                !desc.is_disabled(idx)
                                    && crate::segmented::segmented_slot_node(ctx.host_key, idx)
                                        == sub
                            })
                        })
                        .or_else(|| (!desc.is_disabled(state.selected)).then_some(state.selected)),
                    _ => return WidgetReduceOutcome::ignored(),
                };
                if let Some(idx) = next {
                    state.selected = idx;
                    WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(idx))
                } else {
                    WidgetReduceOutcome::ignored()
                }
            }
            // shortcut-gate: allow: WAI-ARIA Space 激活无对应内置 CommandId
            WidgetInputEvent::KeyDown(chord) => {
                if chord.ctrl || chord.alt || chord.meta {
                    return WidgetReduceOutcome::ignored();
                }
                // shortcut-gate: allow: WAI-ARIA Space 激活无对应内置 CommandId
                let next = match chord.key {
                    KeyName::Named("Space") | KeyName::Char(' ') => ctx
                        .active_sub_key
                        .and_then(|sub| {
                            (0..desc.count()).find(|&idx| {
                                !desc.is_disabled(idx)
                                    && crate::segmented::segmented_slot_node(ctx.host_key, idx)
                                        == sub
                            })
                        })
                        .or_else(|| (!desc.is_disabled(state.selected)).then_some(state.selected)),
                    _ => return WidgetReduceOutcome::ignored(),
                };
                if let Some(idx) = next {
                    state.selected = idx;
                    WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(idx))
                } else {
                    WidgetReduceOutcome::ignored()
                }
            }
            _ => WidgetReduceOutcome::ignored(),
        }
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        shape_and_emit_segmented_with_state(node, &desc, control, state, text_ctx)
    }
}

impl UiWidget for BannerDesc {
    type State = crate::copy_button::NoticeCopyState;

    fn initial_state(&self) -> Self::State {
        crate::copy_button::NoticeCopyState::new()
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        if self.rect.width() > 0.0 {
            return self.measure_for_width(self.rect.width(), text_ctx.engine);
        }
        let title_m = text_ctx.measure_line(
            &self.title,
            crate::banner::BANNER_TITLE_FONT_SIZE,
            crate::banner::BANNER_TITLE_WEIGHT,
        );
        let msg_m = text_ctx.measure_line(
            &self.message,
            crate::banner::BANNER_MESSAGE_FONT_SIZE,
            crate::banner::BANNER_MESSAGE_WEIGHT,
        );
        let actions_w = if self.actions.is_empty() {
            0.0
        } else {
            let widths = crate::alert::measure_action_label_widths(&self.actions, text_ctx.engine);
            let sum: f32 = self
                .actions
                .iter()
                .enumerate()
                .map(|(i, act)| {
                    crate::alert::compute_action_button_width(
                        act,
                        widths.get(i).copied().unwrap_or(0.0),
                        f32::MAX,
                    )
                })
                .sum();
            sum + crate::alert::ALERT_ACTION_GAP * (self.actions.len() as f32)
        };
        let min_h = if !self.title.is_empty() && !self.message.is_empty() {
            60.0
        } else if !self.actions.is_empty() {
            (crate::alert::ALERT_ACTION_HEIGHT + crate::banner::BANNER_VERTICAL_PADDING * 2.0)
                .max(44.0)
        } else {
            44.0
        };
        Vec2::new(
            (title_m.x.max(msg_m.x) + actions_w + self.chrome_horizontal_inset())
                .max(self.rect.width())
                .max(220.0),
            self.rect.height().max(min_h),
        )
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            let mut desc = self.clone();
            desc.rect = rect;
            if let WidgetInputEvent::PointerDown { pos, .. } = event {
                if desc.copy_rect().is_some_and(|r| r.contains_point(*pos)) {
                    let _ = state.queue_copy(desc.copy_text());
                    return WidgetReduceOutcome::absorbed();
                }
                if !desc.actions.is_empty() {
                    let action_layout = desc.layout_actions_estimated();
                    for (idx, btn_rect) in action_layout.rects.iter().enumerate() {
                        if btn_rect.contains_point(*pos) {
                            return WidgetReduceOutcome::with_intent(WidgetIntent::Activate {
                                sub_key: Some(crate::banner::banner_action_node(ctx.host_key, idx)),
                            });
                        }
                    }
                }
            }
            if let Some(sub_key) = ctx.active_sub_key {
                let is_confirm = matches!(
                    event,
                    WidgetInputEvent::Command {
                        id,
                        phase: unbound_input::TriggerPhase::Press,
                    } if id.as_str() == unbound_input::builtin_commands::NAV_CONFIRM
                );
                if is_confirm {
                    if sub_key == crate::banner::banner_copy_node(ctx.host_key) {
                        let _ = state.queue_copy(desc.copy_text());
                        return WidgetReduceOutcome::consumed();
                    }
                    if crate::banner::banner_action_index_for_hit(
                        ctx.host_key,
                        sub_key,
                        desc.actions.len(),
                    )
                    .is_some()
                    {
                        return WidgetReduceOutcome::with_intent(WidgetIntent::Activate {
                            sub_key: Some(sub_key),
                        });
                    }
                }
            }
            let full_text = desc.copy_text();
            let content_r = desc.content_rect();
            let lines = if desc.title.is_empty() {
                let text_r = Rect::new(
                    content_r.origin.x,
                    content_r.origin.y,
                    content_r.width(),
                    content_r.height(),
                );
                crate::selectable_text::notice_selectable_lines(
                    "",
                    &desc.message,
                    None,
                    crate::banner::BANNER_MESSAGE_FONT_SIZE,
                    crate::banner::BANNER_MESSAGE_WEIGHT,
                    Some(text_r),
                    crate::banner::BANNER_MESSAGE_FONT_SIZE,
                    crate::banner::BANNER_MESSAGE_WEIGHT,
                )
            } else {
                dual_line_notice_lines(&desc.title, &desc.message, rect, content_r)
            };
            crate::selectable_text::reduce_notice_selection(
                state, &full_text, &lines, content_r, event,
            )
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        desc.copied = self.copied || state.is_copied();
        let action_layout = desc.layout_actions(text_ctx.engine);
        let content_r = desc.content_rect_with_actions(&action_layout);
        let full_text = desc.copy_text();
        let lines = desc.wrapped_selectable_lines(rect, content_r, text_ctx.engine);
        let mut glyphs = Vec::new();
        for line in &lines {
            glyphs.extend(text_ctx.shape_line(
                full_text.get(line.text_range.clone()).unwrap_or(""),
                line.rect,
                line.font_size,
                line.weight,
                AlignX::Left,
                AlignY::Middle,
            ));
        }
        let action_glyphs: Vec<Vec<unbound_text::GlyphQuad>> = desc
            .actions
            .iter()
            .zip(action_layout.rects.iter())
            .map(|(action, &btn_rect)| {
                let label_r = crate::alert::action_button_label_rect(btn_rect, action);
                text_ctx.shape_line_ellipsized(
                    &action.label,
                    label_r,
                    crate::alert::ALERT_ACTION_FONT_SIZE,
                    crate::alert::ALERT_ACTION_FONT_WEIGHT,
                    AlignX::Center,
                    AlignY::Middle,
                )
            })
            .collect();
        let mut out = if desc.actions.is_empty() {
            emit_banner(node, &desc, control, &glyphs)
        } else {
            let states =
                crate::banner::BannerControlStates::container_only(control, desc.actions.len());
            desc.render_with_actions(node, &glyphs, &action_layout, &action_glyphs, &states)
        };
        out.focusable = !control.disabled;
        attach_notice_selection_highlights(
            node,
            &mut out,
            &full_text,
            &lines,
            state.selection(),
            1.0,
            text_ctx,
        );
        out
    }
}

impl UiWidget for crate::toast::ToastEntry {
    type State = crate::copy_button::NoticeCopyState;

    fn initial_state(&self) -> Self::State {
        crate::copy_button::NoticeCopyState::new()
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let title = self.display_title();
        let t = text_ctx.measure_line(&title, 13.5, 600);
        let m = text_ctx.measure_line(&self.message, 12.0, 400);
        let copy_pad = if self.copyable { 32.0 } else { 0.0 };
        let action_pad = if self.action_label.is_some() {
            84.0
        } else {
            0.0
        };
        let width = (t.x.max(m.x) + 100.0 + copy_pad + action_pad).max(260.0);
        let height = self
            .measure_height_with(width, |text, font_size, max_w| {
                let weight = if font_size >= 13.0 { 600 } else { 400 };
                let measured = text_ctx.measure_line(text, font_size, weight);
                let line_h = measured.y.max(if font_size >= 13.0 { 18.0 } else { 16.0 });
                let lines = (measured.x / max_w.max(1.0)).ceil().max(1.0);
                lines * line_h
            })
            // 声明式挂载同样服从折叠 / 展开高度上限（视口相关上限由宿主布局阶段再夹紧）。
            .min(self.max_height(f32::MAX))
            .max(crate::toast::TOAST_COMPACT_HEIGHT);
        Vec2::new(width, height)
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let offset_y = self.y_spring.value + self.layout_y_spring.value;
        let shifted = Rect::new(
            rect.origin.x,
            rect.origin.y + offset_y,
            rect.width(),
            rect.height(),
        );
        if let WidgetInputEvent::PointerDown { pos, .. } = event
            && self
                .copy_rect(shifted)
                .is_some_and(|r| r.contains_point(*pos))
        {
            let _ = state.queue_copy(self.copy_text());
            return WidgetReduceOutcome::absorbed();
        }
        let max_scroll = self.max_body_scroll(shifted);
        // 展开态正文可内滚时必须吞掉滚轮：既驱动内部偏移，也阻止穿透到宿主滚动区。
        if let WidgetInputEvent::Wheel { delta } = event
            && self.expanded
            && max_scroll > 0.5
            && delta.y.abs() > f32::EPSILON
        {
            let step = -delta.y * crate::toast::TOAST_WHEEL_STEP;
            let _ = state.scroll_notice_body_by(step, self.body_scroll_y, max_scroll);
            return WidgetReduceOutcome::consumed();
        }
        let scroll = self.effective_body_scroll(state.notice_body_scroll_y(), shifted);
        let (full_text, mut lines) = self.wrapped_selectable_lines(shifted, scroll);
        if scroll > 0.0 {
            // 命中测试使用滚动后的行盒，与 [`crate::toast::emit_toast`] 的绘制位移保持一致。
            let body_top = self.body_rect(shifted).origin.y;
            for line in &mut lines {
                if line.rect.origin.y >= body_top - 0.5 {
                    line.rect.origin.y -= scroll;
                }
            }
        }
        let content_r = self.content_rect(shifted);
        WidgetReduceOutcome::from_consumed(crate::selectable_text::reduce_notice_selection(
            state, &full_text, &lines, content_r, event,
        ))
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut entry = self.clone();
        entry.copied = self.copied || state.is_copied();
        // 状态侧滚轮偏移优先于描述符自带偏移，并夹紧到当前可滚上限。
        let scroll = entry.effective_body_scroll(state.notice_body_scroll_y(), rect);
        entry.body_scroll_y = scroll;
        let (full_text, lines) = entry.wrapped_selectable_lines(rect, scroll);
        let mut glyphs = Vec::new();
        for line in &lines {
            glyphs.extend(text_ctx.shape_line(
                full_text.get(line.text_range.clone()).unwrap_or(""),
                line.rect,
                line.font_size,
                line.weight,
                AlignX::Left,
                AlignY::Middle,
            ));
        }
        let mut button_glyphs = Vec::new();
        if let (Some(action_r), Some(label)) =
            (entry.action_rect(rect), entry.action_label.as_deref())
            && !label.is_empty()
        {
            button_glyphs.extend(text_ctx.shape_line(
                label,
                action_r,
                12.0,
                500,
                AlignX::Center,
                AlignY::Middle,
            ));
        }
        if let (Some(details_r), Some(label)) =
            (entry.details_rect(rect), entry.details_label.as_deref())
        {
            let text = if label.is_empty() {
                "View details"
            } else {
                label
            };
            button_glyphs.extend(text_ctx.shape_line(
                text,
                details_r,
                12.0,
                500,
                AlignX::Center,
                AlignY::Middle,
            ));
        }
        if let Some(expand_r) = entry.expand_rect(rect) {
            button_glyphs.extend(text_ctx.shape_line(
                entry.expand_label(),
                expand_r,
                12.0,
                500,
                AlignX::Center,
                AlignY::Middle,
            ));
        }
        let body_top = entry.body_rect(rect).origin.y;
        let offset_y = entry.y_spring.value + entry.layout_y_spring.value;
        let controls = entry
            .control_states
            .unwrap_or_else(|| crate::toast::ToastControlStates::card_only(control));
        let mut out = crate::toast::render_toast_with_button_glyphs(
            node,
            &entry,
            rect,
            &glyphs,
            &button_glyphs,
            controls,
        )
        .output;
        out.focusable = !control.disabled;
        let shifted_lines: Vec<crate::selectable_text::SelectableTextLine> = lines
            .into_iter()
            .map(|mut l| {
                l.rect.origin.y += if l.rect.origin.y >= body_top - 0.5 {
                    offset_y - scroll
                } else {
                    offset_y
                };
                l
            })
            .collect();
        attach_notice_selection_highlights(
            node,
            &mut out,
            &full_text,
            &shifted_lines,
            state.selection(),
            entry.opacity(),
            text_ctx,
        );
        out
    }
}

/// 在通知卡片展开/收起滚动偏移下驱动正文划词归约。
fn reduce_notice_entry_selection(
    entry: &crate::notice::NoticeEntry,
    state: &mut crate::notice::NoticeWidgetState,
    layout: &crate::notice::NoticeCardLayout,
    event: &WidgetInputEvent,
) -> bool {
    let max_scroll = crate::notice::notice_max_body_scroll(entry, layout, state.expanded);
    let scroll = if state.expanded {
        state
            .copy_state
            .notice_body_scroll_y()
            .unwrap_or(0.0)
            .clamp(0.0, max_scroll)
    } else {
        0.0
    };
    let (full_text, mut lines) =
        crate::notice::notice_entry_selectable_lines(entry, layout, state.expanded, scroll);
    if scroll > 0.0 {
        let has_title = !entry.display_title().is_empty();
        for (line_idx, line) in lines.iter_mut().enumerate() {
            if !(has_title && line_idx == 0) {
                line.rect.origin.y -= scroll;
            }
        }
    }
    crate::selectable_text::reduce_notice_selection(
        &mut state.copy_state,
        &full_text,
        &lines,
        layout.content_rect,
        event,
    )
}

impl UiWidget for crate::notice::NoticeEntry {
    type State = crate::notice::NoticeWidgetState;

    fn initial_state(&self) -> Self::State {
        crate::notice::NoticeWidgetState::new()
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let probe_viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        crate::notice::measure_notice_size_with(self, probe_viewport, false, |text, font_size| {
            let weight = if font_size >= 13.0 { 600 } else { 400 };
            text_ctx.measure_line(text, font_size, weight).x
        })
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        // 退场动画期间放行底层指针与交互事件，不再作为指针屏障。
        if self.is_dismissing() {
            return WidgetReduceOutcome::ignored();
        }
        let layout = crate::notice::layout_notice_card(self, rect, state.expanded);
        match event {
            WidgetInputEvent::PointerMove { pos } => {
                state.hovered_target =
                    crate::notice::NoticeWidgetState::hit_test_target(&layout, *pos);
                return WidgetReduceOutcome::ignored();
            }
            WidgetInputEvent::PointerDown { pos, .. } => {
                if !rect.contains_point(*pos) {
                    state.hovered_target = None;
                    state.pressed_target = None;
                    return WidgetReduceOutcome::ignored();
                }
                let target = crate::notice::NoticeWidgetState::hit_test_target(&layout, *pos);
                state.hovered_target = target;
                state.pressed_target = target;
                if let Some(hit) = target {
                    match hit {
                        crate::notice::NoticeHitTarget::Copy => {
                            let _ = state
                                .copy_state
                                .queue_copy(crate::notice::notice_copy_text(self));
                        }
                        crate::notice::NoticeHitTarget::Expand => {
                            state.expanded = !state.expanded;
                            if !state.expanded {
                                let _ = state.copy_state.scroll_notice_body_by(0.0, 0.0, 0.0);
                            }
                        }
                        crate::notice::NoticeHitTarget::Close => {
                            state.dismiss_requested = true;
                        }
                        crate::notice::NoticeHitTarget::Details => {
                            state.details_requested = true;
                        }
                        crate::notice::NoticeHitTarget::Action(index) => {
                            if let Some(action) = self.actions.get(index) {
                                state.pending_action_id = Some(action.id.clone());
                            }
                        }
                    }
                    return WidgetReduceOutcome::absorbed();
                }
                // 非退场态整卡指针屏障：即使未命中 5 类子按钮，只要落在卡片矩形内
                // （含正文划词区、卡片留白/边框及 CompactPill，无论 copyable 真假），
                // 仍按需驱动正文划词归约并一律返回强吸收，阻止穿透至底层控件。
                if self.copyable {
                    let _ = reduce_notice_entry_selection(self, state, &layout, event);
                }
                return WidgetReduceOutcome::absorbed();
            }
            WidgetInputEvent::PointerUp { pos, .. } => {
                let was_pressed = state.pressed_target.take();
                state.hovered_target =
                    crate::notice::NoticeWidgetState::hit_test_target(&layout, *pos);
                if was_pressed.is_some() {
                    return WidgetReduceOutcome::absorbed();
                }
                if self.copyable && reduce_notice_entry_selection(self, state, &layout, event) {
                    return WidgetReduceOutcome::absorbed();
                }
                return WidgetReduceOutcome::ignored();
            }
            WidgetInputEvent::Wheel { delta } => {
                let max_scroll =
                    crate::notice::notice_max_body_scroll(self, &layout, state.expanded);
                if state.expanded && max_scroll > 0.5 && delta.y.abs() > f32::EPSILON {
                    let step = -delta.y * crate::toast::TOAST_WHEEL_STEP;
                    let _ = state
                        .copy_state
                        .scroll_notice_body_by(step, 0.0, max_scroll);
                    return WidgetReduceOutcome::consumed();
                }
            }
            _ => {}
        }

        if !self.copyable {
            return WidgetReduceOutcome::ignored();
        }
        WidgetReduceOutcome::from_consumed(reduce_notice_entry_selection(
            self, state, &layout, event,
        ))
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let layout = crate::notice::layout_notice_card_with(
            self,
            rect,
            state.expanded,
            |text, font_size| {
                let weight = if font_size >= 13.0 { 600 } else { 400 };
                text_ctx.measure_line(text, font_size, weight).x
            },
        );
        let max_scroll = crate::notice::notice_max_body_scroll(self, &layout, state.expanded);
        let scroll = if state.expanded {
            state
                .copy_state
                .notice_body_scroll_y()
                .unwrap_or(0.0)
                .clamp(0.0, max_scroll)
        } else {
            0.0
        };
        let (full_text, lines) =
            crate::notice::notice_entry_selectable_lines(self, &layout, state.expanded, scroll);
        let has_title = !self.display_title().is_empty();
        let mut glyph_set = crate::notice::NoticeGlyphSet::default();
        for (line_idx, line) in lines.iter().enumerate() {
            let shaped = text_ctx.shape_line(
                full_text.get(line.text_range.clone()).unwrap_or(""),
                line.rect,
                line.font_size,
                line.weight,
                AlignX::Left,
                AlignY::Middle,
            );
            if has_title && line_idx == 0 {
                glyph_set.title_glyphs.extend(shaped);
            } else {
                glyph_set.body_glyphs.extend(shaped);
            }
        }

        // Shape all button labels outside the scrollable body clip region.
        for action_layout in &layout.actions {
            if let Some(action) = self.actions.get(action_layout.index)
                && !action.label.is_empty()
            {
                let text_rect = if action.icon.is_some() {
                    let inset = crate::notice::NOTICE_ICON_SIZE + 12.0;
                    Rect::new(
                        action_layout.rect.origin.x + inset,
                        action_layout.rect.origin.y,
                        (action_layout.rect.width() - inset - 8.0).max(1.0),
                        action_layout.rect.height(),
                    )
                } else {
                    action_layout.rect
                };
                let shaped = text_ctx.shape_line(
                    &action.label,
                    text_rect,
                    crate::notice::NOTICE_BUTTON_FONT_SIZE,
                    500,
                    AlignX::Center,
                    AlignY::Middle,
                );
                if action_layout.emphasis == crate::notice::NoticeActionEmphasis::Primary {
                    glyph_set.primary_button_glyphs.extend(shaped);
                } else {
                    glyph_set.button_glyphs.extend(shaped);
                }
            }
        }
        if let Some(details_r) = layout.details_rect {
            glyph_set.button_glyphs.extend(text_ctx.shape_line(
                crate::notice::NOTICE_DETAILS_DEFAULT_LABEL,
                details_r,
                crate::notice::NOTICE_BUTTON_FONT_SIZE,
                500,
                AlignX::Center,
                AlignY::Middle,
            ));
        }
        if let Some(expand_r) = layout.expand_rect {
            glyph_set.button_glyphs.extend(text_ctx.shape_line(
                crate::notice::notice_expand_label(state.expanded),
                expand_r,
                crate::notice::NOTICE_BUTTON_FONT_SIZE,
                500,
                AlignX::Center,
                AlignY::Middle,
            ));
        }

        let controls = state.control_states(control, self.actions.len());
        let options = crate::notice::NoticeRenderOptions {
            opacity: 1.0,
            offset_y: 0.0,
            expanded: state.expanded,
            body_scroll_y: scroll,
            copied: state.copy_state.is_copied(),
            show_accent_bar: !matches!(self.variant, crate::notice::NoticeVariant::CompactPill),
            surface_override: None,
        };
        let mut out = crate::notice::emit_notice_with_layout(
            node, self, layout, &glyph_set, controls, options,
        )
        .output;
        out.focusable = !control.disabled;
        if self.copyable {
            let shifted_lines: Vec<crate::selectable_text::SelectableTextLine> = lines
                .into_iter()
                .enumerate()
                .map(|(line_idx, mut l)| {
                    if !(has_title && line_idx == 0) {
                        l.rect.origin.y -= scroll;
                    }
                    l
                })
                .collect();
            attach_notice_selection_highlights(
                node,
                &mut out,
                &full_text,
                &shifted_lines,
                state.copy_state.selection(),
                1.0,
                text_ctx,
            );
        }
        out
    }
}

/// 根据指针横坐标估算搜索框内的最近 UTF-8 字符边界字节偏移（计入水平滚动偏移 `scroll_x`）。
fn search_box_pointer_byte_offset(
    desc: &crate::search_box::SearchBoxDesc,
    state: &crate::search_box::SearchBoxState,
    pos: Vec2,
) -> usize {
    let text_r = desc.text_content_rect(!state.edit.text().is_empty(), desc.disabled);
    let approx_char_w = (desc.font_size * 0.56).max(6.0);
    let rel_x = (pos.x - text_r.origin.x + state.edit.scroll_x()).max(0.0);
    let target_chars = (rel_x / approx_char_w).round() as usize;
    state
        .edit
        .text()
        .char_indices()
        .nth(target_chars)
        .map_or_else(|| state.edit.text().len(), |(idx, _)| idx)
}

impl UiWidget for crate::search_box::SearchBoxDesc {
    type State = crate::search_box::SearchBoxState;

    fn claims_pointer_drag(&self) -> bool {
        true
    }

    fn layout_transition_snapshot(
        &self,
        rect: Rect,
        state: &Self::State,
    ) -> Option<crate::layout_transition::WidgetLayoutTransitionSnapshot> {
        let mut desc = self.clone();
        desc.rect = rect;
        let viewport = desc
            .viewport
            .filter(|v| v.width() > 0.0 && v.height() > 0.0)
            .unwrap_or_else(|| {
                Rect::new(
                    0.0,
                    0.0,
                    (rect.max().x + 400.0).max(1280.0),
                    (rect.max().y + 400.0).max(800.0),
                )
            });
        Some(desc.layout_transition_snapshot_for_state(state, viewport))
    }

    fn initial_state(&self) -> Self::State {
        crate::search_box::SearchBoxState::new()
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let width = if self.rect.width() > 0.0 {
            self.rect.width()
        } else {
            let measured = text_ctx.measure_line(&self.placeholder, self.font_size, 400);
            (measured.x + 64.0).max(180.0)
        };
        Vec2::new(
            width,
            self.rect
                .height()
                .max(unbound_theme::typography::geometry::INPUT_HEIGHT),
        )
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            if self.disabled {
                return WidgetReduceOutcome::ignored();
            }
            let mut desc = self.clone();
            desc.rect = rect;
            match event {
                WidgetInputEvent::PointerDown {
                    pos, click_count, ..
                } => {
                    if !state.edit.text().is_empty()
                        && desc.clear_button_rect().contains_point(*pos)
                    {
                        let out = crate::search_box::reduce_search_box(
                            &desc,
                            state,
                            &crate::search_box::SearchBoxEvent::ClickClear,
                        );
                        state.edit.set_scroll_x(0.0);
                        state.focused = true;
                        return WidgetReduceOutcome::from_consumed(
                            out.handled || out.query_changed,
                        );
                    }
                    if !rect.contains_point(*pos) {
                        return WidgetReduceOutcome::ignored();
                    }
                    state.focused = true;
                    let _ = crate::search_box::reduce_search_box(
                        &desc,
                        state,
                        &crate::search_box::SearchBoxEvent::ClickTrigger { now_ms: 0 },
                    );
                    if *click_count >= 2 {
                        state.edit.select_all();
                    } else {
                        let byte_idx = search_box_pointer_byte_offset(&desc, state, *pos);
                        state.edit.set_cursor(byte_idx, false);
                    }
                    true
                }
                WidgetInputEvent::PointerDrag { pos } => {
                    let byte_idx = search_box_pointer_byte_offset(&desc, state, *pos);
                    let handled = crate::search_box::reduce_search_box(
                        &desc,
                        state,
                        &crate::search_box::SearchBoxEvent::Text(TextInputEvent::PointerDrag {
                            offset: byte_idx,
                        }),
                    )
                    .handled;
                    let text_r =
                        desc.text_content_rect(!state.edit.text().is_empty(), desc.disabled);
                    sync_edit_scroll_estimate(&mut state.edit, text_r.width(), desc.font_size);
                    handled
                }
                WidgetInputEvent::PointerUp { .. } => {
                    crate::search_box::reduce_search_box(
                        &desc,
                        state,
                        &crate::search_box::SearchBoxEvent::Text(TextInputEvent::PointerUp),
                    )
                    .handled
                }
                WidgetInputEvent::TextInput(text) => {
                    let handled = crate::search_box::reduce_search_box(
                        &desc,
                        state,
                        &crate::search_box::SearchBoxEvent::Text(TextInputEvent::Insert(
                            text.clone(),
                        )),
                    )
                    .handled;
                    if handled {
                        let text_r =
                            desc.text_content_rect(!state.edit.text().is_empty(), desc.disabled);
                        sync_edit_scroll_estimate(&mut state.edit, text_r.width(), desc.font_size);
                    }
                    handled
                }
                WidgetInputEvent::Paste(text) => {
                    let handled = crate::search_box::reduce_search_box(
                        &desc,
                        state,
                        &crate::search_box::SearchBoxEvent::Text(TextInputEvent::Paste(
                            text.clone(),
                        )),
                    )
                    .handled;
                    if handled {
                        let text_r =
                            desc.text_content_rect(!state.edit.text().is_empty(), desc.disabled);
                        sync_edit_scroll_estimate(&mut state.edit, text_r.width(), desc.font_size);
                    }
                    handled
                }
                WidgetInputEvent::ImePreedit { text, cursor } => {
                    let handled = crate::search_box::reduce_search_box(
                        &desc,
                        state,
                        &crate::search_box::SearchBoxEvent::Text(TextInputEvent::ImePreedit {
                            text: text.clone(),
                            cursor: *cursor,
                        }),
                    )
                    .handled;
                    if handled {
                        let text_r =
                            desc.text_content_rect(!state.edit.text().is_empty(), desc.disabled);
                        sync_edit_scroll_estimate(&mut state.edit, text_r.width(), desc.font_size);
                    }
                    handled
                }
                WidgetInputEvent::ImeCommit(text) => {
                    let handled = crate::search_box::reduce_search_box(
                        &desc,
                        state,
                        &crate::search_box::SearchBoxEvent::Text(TextInputEvent::ImeCommit {
                            text: text.clone(),
                        }),
                    )
                    .handled;
                    if handled {
                        let text_r =
                            desc.text_content_rect(!state.edit.text().is_empty(), desc.disabled);
                        sync_edit_scroll_estimate(&mut state.edit, text_r.width(), desc.font_size);
                    }
                    handled
                }
                WidgetInputEvent::ImeCancel => {
                    let handled = crate::search_box::reduce_search_box(
                        &desc,
                        state,
                        &crate::search_box::SearchBoxEvent::Text(TextInputEvent::ImeCancel),
                    )
                    .handled;
                    if handled {
                        let text_r =
                            desc.text_content_rect(!state.edit.text().is_empty(), desc.disabled);
                        sync_edit_scroll_estimate(&mut state.edit, text_r.width(), desc.font_size);
                    }
                    handled
                }
                WidgetInputEvent::Command { id, .. } => {
                    if let Some(ev) = TextInputEvent::from_command(id, None) {
                        match ev {
                            TextInputEvent::Copy | TextInputEvent::Cut => {
                                let ti_desc = desc.text_input_desc();
                                let out = reduce_text_input(&ti_desc, &mut state.edit, &ev);
                                if out.changed {
                                    let text_r = desc.text_content_rect(
                                        !state.edit.text().is_empty(),
                                        desc.disabled,
                                    );
                                    sync_edit_scroll_estimate(
                                        &mut state.edit,
                                        text_r.width(),
                                        desc.font_size,
                                    );
                                }
                                if let Some(copied) = out.copied.or(out.cut) {
                                    return WidgetReduceOutcome::with_intent(
                                        WidgetIntent::ClipboardCopy(copied),
                                    );
                                }
                                return WidgetReduceOutcome::consumed();
                            }
                            TextInputEvent::Paste(_) => {
                                return WidgetReduceOutcome::consumed();
                            }
                            other => {
                                let handled = crate::search_box::reduce_search_box(
                                    &desc,
                                    state,
                                    &crate::search_box::SearchBoxEvent::Text(other),
                                )
                                .handled;
                                if handled {
                                    let text_r = desc.text_content_rect(
                                        !state.edit.text().is_empty(),
                                        desc.disabled,
                                    );
                                    sync_edit_scroll_estimate(
                                        &mut state.edit,
                                        text_r.width(),
                                        desc.font_size,
                                    );
                                }
                                return WidgetReduceOutcome::consumed();
                            }
                        }
                    }
                    false
                }
                // shortcut-gate: allow: L0 搜索框原生文本编辑与建议导航
                WidgetInputEvent::KeyDown(chord) => {
                    // 优先将搜索框导航/提交/四段式 Escape 按键交由 `reduce_search_box` 归约。
                    let nav_key = match chord.key {
                        KeyName::Named("Escape") => Some(crate::search_box::SearchBoxKey::Escape),
                        KeyName::Named("Enter") => Some(crate::search_box::SearchBoxKey::Enter),
                        KeyName::Named("ArrowDown") => {
                            Some(crate::search_box::SearchBoxKey::ArrowDown)
                        }
                        KeyName::Named("ArrowUp") => Some(crate::search_box::SearchBoxKey::ArrowUp),
                        KeyName::Named("PageDown") => {
                            Some(crate::search_box::SearchBoxKey::PageDown)
                        }
                        KeyName::Named("PageUp") => Some(crate::search_box::SearchBoxKey::PageUp),
                        KeyName::Named("Tab") => Some(crate::search_box::SearchBoxKey::Tab),
                        KeyName::Named("ArrowRight")
                            if self.completion
                                == crate::search_box::CompletionMode::InlineGhost
                                && state.edit.cursor() == state.edit.text().len() =>
                        {
                            Some(crate::search_box::SearchBoxKey::ArrowRight)
                        }
                        _ => None,
                    };
                    if let Some(sb_key) = nav_key {
                        let out = crate::search_box::reduce_search_box(
                            &desc,
                            state,
                            &crate::search_box::SearchBoxEvent::Key {
                                key: sb_key,
                                ctrl: chord.ctrl,
                                alt: chord.alt,
                                shift: chord.shift,
                            },
                        );
                        if out.handled {
                            let text_r = desc
                                .text_content_rect(!state.edit.text().is_empty(), desc.disabled);
                            sync_edit_scroll_estimate(
                                &mut state.edit,
                                text_r.width(),
                                desc.font_size,
                            );
                            return WidgetReduceOutcome::consumed();
                        }
                    }
                    let text_ev = match chord.key {
                        KeyName::Named("Backspace") => {
                            if chord.ctrl {
                                Some(TextInputEvent::DeleteWordBack)
                            } else {
                                Some(TextInputEvent::Backspace)
                            }
                        }
                        KeyName::Named("Delete") => {
                            if chord.ctrl {
                                Some(TextInputEvent::DeleteWordForward)
                            } else {
                                Some(TextInputEvent::Delete)
                            }
                        }
                        KeyName::Named("ArrowLeft") => {
                            if chord.ctrl {
                                Some(TextInputEvent::MoveWordLeft {
                                    extend: chord.shift,
                                })
                            } else {
                                Some(TextInputEvent::MoveLeft {
                                    extend: chord.shift,
                                })
                            }
                        }
                        KeyName::Named("ArrowRight") => {
                            if chord.ctrl {
                                Some(TextInputEvent::MoveWordRight {
                                    extend: chord.shift,
                                })
                            } else {
                                Some(TextInputEvent::MoveRight {
                                    extend: chord.shift,
                                })
                            }
                        }
                        KeyName::Named("Home") => Some(TextInputEvent::Home {
                            extend: chord.shift,
                        }),
                        KeyName::Named("End") => Some(TextInputEvent::End {
                            extend: chord.shift,
                        }),
                        _ => None,
                    };
                    if let Some(ev) = text_ev {
                        let handled = crate::search_box::reduce_search_box(
                            &desc,
                            state,
                            &crate::search_box::SearchBoxEvent::Text(ev),
                        )
                        .handled;
                        if handled {
                            let text_r = desc
                                .text_content_rect(!state.edit.text().is_empty(), desc.disabled);
                            sync_edit_scroll_estimate(
                                &mut state.edit,
                                text_r.width(),
                                desc.font_size,
                            );
                        }
                        handled
                    } else {
                        false
                    }
                }
                _ => false,
            }
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let has_text = !state.edit.text().is_empty();
        let text_r = desc.text_content_rect(has_text, control.disabled);
        // 直接同步回写持久化 `state.edit` 的 `scroll_x`，确保下一次指针点击命中坐标与渲染严格一致。
        let (scroll_x, total_w, caret_offset_x) = if has_text {
            let raw = state.edit.text();
            let total_w = text_ctx.measure_line(raw, desc.font_size, 400).x;
            let prefix = display_prefix_for_byte_offset(raw, raw, state.edit.cursor());
            let caret_off = text_ctx.measure_line(prefix, desc.font_size, 400).x;
            let sx = state.edit.sync_scroll_for_viewport(
                control.focused,
                caret_off,
                text_r.width(),
                total_w,
            );
            (sx, total_w, caret_off)
        } else {
            let sx = state
                .edit
                .sync_scroll_for_viewport(false, 0.0, text_r.width(), 0.0);
            (sx, 0.0, 0.0)
        };
        let mut emit_state = state.clone();
        emit_state.focused = control.focused;

        let display = if has_text {
            emit_state.edit.text()
        } else {
            desc.placeholder.as_str()
        };
        let shape_rect = if has_text && scroll_x > 0.0 {
            Rect::new(
                text_r.origin.x - scroll_x,
                text_r.origin.y,
                (text_r.width() + scroll_x).max(total_w),
                text_r.height(),
            )
        } else {
            text_r
        };
        let input_glyphs = text_ctx.shape_line(
            display,
            shape_rect,
            desc.font_size,
            400,
            AlignX::Left,
            AlignY::Middle,
        );
        let caret_x = text_r.origin.x + caret_offset_x - scroll_x;
        let caret_y = rect.origin.y + 6.0;
        let caret_h = (rect.height() - 12.0).max(1.0);
        let selection = if has_text {
            let raw = emit_state.edit.text();
            emit_state.edit.selection().and_then(|(start, end)| {
                let start_prefix = display_prefix_for_byte_offset(raw, raw, start);
                let end_prefix = display_prefix_for_byte_offset(raw, raw, end);
                let x0 = text_r.origin.x
                    + text_ctx.measure_line(start_prefix, desc.font_size, 400).x
                    - scroll_x;
                let x1 = text_r.origin.x + text_ctx.measure_line(end_prefix, desc.font_size, 400).x
                    - scroll_x;
                let w = (x1 - x0).max(0.0);
                (w > 0.5).then_some(Rect::new(x0, caret_y, w, caret_h))
            })
        } else {
            None
        };
        let preedit = if has_text {
            let raw = emit_state.edit.text();
            emit_state.edit.preedit().map(|(start, end)| {
                let start_prefix = display_prefix_for_byte_offset(raw, raw, start);
                let end_prefix = display_prefix_for_byte_offset(raw, raw, end);
                let x0 = text_r.origin.x
                    + text_ctx.measure_line(start_prefix, desc.font_size, 400).x
                    - scroll_x;
                let x1 = text_r.origin.x + text_ctx.measure_line(end_prefix, desc.font_size, 400).x
                    - scroll_x;
                Rect::new(x0, caret_y + caret_h - 1.5, (x1 - x0).max(1.0), 1.5)
            })
        } else {
            None
        };
        let visual = crate::search_box::SearchBoxVisual {
            text_visual: TextInputVisual {
                caret: Rect::new(caret_x, caret_y, 1.5, caret_h),
                selection,
                preedit,
                caret_visible: control.focused
                    && !self.disabled
                    && emit_state.edit.selection().is_none()
                    && (emit_state.edit.preedit().is_some() || text_ctx.caret_blink_visible),
            },
            input_glyphs: &input_glyphs,
            shortcut_glyphs: &[],
            ..crate::search_box::SearchBoxVisual::default()
        };
        let viewport = desc
            .viewport
            .filter(|v| v.width() > 0.0 && v.height() > 0.0)
            .unwrap_or_else(|| {
                Rect::new(
                    0.0,
                    0.0,
                    (rect.max().x + 400.0).max(1280.0),
                    (rect.max().y + 400.0).max(800.0),
                )
            });
        crate::search_box::emit_search_box_with_shaper(
            node,
            &desc,
            &mut emit_state,
            control,
            viewport,
            &visual,
            |text, pos, size| {
                text_ctx.shape_line(
                    text,
                    Rect::new(pos.x, pos.y, 240.0, size + 4.0),
                    size,
                    400,
                    AlignX::Left,
                    AlignY::Top,
                )
            },
        )
    }
}

/// `shape_rich_line` 与 `measure_rich_line` 共享的帧间塑形缓存容量（仅缓存与图集页无关的 `ShapedText`）。
const RICH_LINE_SHAPE_CACHE_CAPACITY: usize = 256;

/// 将可选折行最大宽度量化为 1/4 像素整数键（与 `unbound-text` 一致），
/// 防止宽屏与窄侧边栏在同一文本下互串折行缓存。
#[inline]
fn quantize_max_width(max_width: Option<f32>) -> Option<u32> {
    max_width
        .filter(|w| w.is_finite() && *w > 0.0)
        .map(|w| (w.max(1.0) * 4.0).round() as u32)
}

#[derive(Clone)]
struct RichLineShapeCacheEntry {
    fingerprint: u64,
    text: String,
    base: unbound_text::TextStyle,
    spans: Vec<unbound_text::TextSpan>,
    max_width_q: Option<u32>,
    shaped: std::sync::Arc<unbound_text::ShapedText>,
}

fn hash_text_style(h: &mut u64, style: &unbound_text::TextStyle) {
    const PRIME: u64 = 0x1000_0000_01B3;
    let mix = |acc: &mut u64, v: u64| {
        *acc ^= v;
        *acc = acc.wrapping_mul(PRIME);
    };
    mix(h, u64::from(style.font_size.to_bits()));
    mix(h, u64::from(style.line_height.to_bits()));
    mix(h, u64::from(style.weight));
    mix(h, u64::from(style.italic));
    mix(h, u64::from(style.letter_spacing.to_bits()));
    if let Some(family) = &style.family {
        for &b in family.as_bytes() {
            mix(h, u64::from(b));
        }
    }
}

fn rich_line_fingerprint(
    text: &str,
    base: &unbound_text::TextStyle,
    spans: &[unbound_text::TextSpan],
    max_width_q: Option<u32>,
) -> u64 {
    const PRIME: u64 = 0x1000_0000_01B3;
    let mut h: u64 = 0xCBF2_9CE4_8422_2325;
    for &b in text.as_bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(PRIME);
    }
    hash_text_style(&mut h, base);
    match max_width_q {
        Some(w) => {
            h ^= 0x517C_C1B7_2722_0A95 ^ u64::from(w);
            h = h.wrapping_mul(PRIME);
        }
        None => {
            h ^= 0x9E37_79B9_7F4A_7C15;
            h = h.wrapping_mul(PRIME);
        }
    }
    h ^= spans.len() as u64;
    h = h.wrapping_mul(PRIME);
    for span in spans {
        h ^= span.range.start as u64;
        h = h.wrapping_mul(PRIME);
        h ^= span.range.end as u64;
        h = h.wrapping_mul(PRIME);
        hash_text_style(&mut h, &span.style);
    }
    h
}

fn shape_rich_cached(
    engine: &mut unbound_text::TextEngine,
    text: &str,
    scaled_base: &unbound_text::TextStyle,
    scaled_spans: &[unbound_text::TextSpan],
    max_width: Option<f32>,
) -> std::sync::Arc<unbound_text::ShapedText> {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    thread_local! {
        static CACHE: RefCell<VecDeque<RichLineShapeCacheEntry>> =
            RefCell::new(VecDeque::with_capacity(RICH_LINE_SHAPE_CACHE_CAPACITY));
    }
    let clean_max_width = max_width.filter(|w| w.is_finite() && *w > 0.0);
    let max_width_q = quantize_max_width(clean_max_width);
    let fp = rich_line_fingerprint(text, scaled_base, scaled_spans, max_width_q);
    if let Some(hit) = CACHE.with(|cell| {
        let mut queue = cell.borrow_mut();
        let pos = queue.iter().position(|entry| {
            entry.fingerprint == fp
                && entry.max_width_q == max_width_q
                && entry.text == text
                && entry.base == *scaled_base
                && entry.spans.len() == scaled_spans.len()
                && entry
                    .spans
                    .iter()
                    .zip(scaled_spans.iter())
                    .all(|(a, b)| a.range == b.range && a.style == b.style)
        });
        pos.and_then(|idx| {
            let entry = queue.remove(idx)?;
            let shaped = std::sync::Arc::clone(&entry.shaped);
            queue.push_back(entry);
            Some(shaped)
        })
    }) {
        return hit;
    }

    let shaped = engine.shape_rich(text, scaled_base, scaled_spans, clean_max_width);
    CACHE.with(|cell| {
        let mut queue = cell.borrow_mut();
        if queue.len() >= RICH_LINE_SHAPE_CACHE_CAPACITY {
            queue.pop_front();
        }
        queue.push_back(RichLineShapeCacheEntry {
            fingerprint: fp,
            text: text.to_owned(),
            base: scaled_base.clone(),
            spans: scaled_spans.to_vec(),
            max_width_q,
            shaped: std::sync::Arc::clone(&shaped),
        });
    });
    shaped
}

impl UiWidget for crate::copy_button::ReadOnlyInputDesc {
    type State = crate::copy_button::ReadOnlyInputState;

    fn claims_pointer_drag(&self) -> bool {
        true
    }

    fn initial_state(&self) -> Self::State {
        crate::copy_button::ReadOnlyInputState::new(self.value.clone())
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let width = if self.rect.width() > 0.0 {
            self.rect.width()
        } else {
            crate::copy_button::READ_ONLY_INPUT_DEFAULT_WIDTH
        };
        Vec2::new(
            width,
            self.rect
                .height()
                .max(unbound_theme::typography::geometry::INPUT_HEIGHT),
        )
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            state.sync_external_value(&self.value);
            let mut desc = self.clone();
            desc.rect = rect;
            let font_size = crate::text_input::TEXT_INPUT_FONT_SIZE;
            let byte_index_at = |x: f32, text: &str| -> usize {
                let text_start_x = desc.text_rect().origin.x;
                let approx_char_w = (font_size * 0.56).max(6.0);
                let rel_x = (x - text_start_x).max(0.0);
                let target_chars = (rel_x / approx_char_w).round() as usize;
                text.char_indices()
                    .nth(target_chars)
                    .map_or(text.len(), |(idx, _)| idx)
            };
            match event {
                WidgetInputEvent::PointerDown {
                    pos,
                    click_count,
                    shift,
                    ..
                } => {
                    if desc.show_copy_button && desc.copy_button_rect().contains_point(*pos) {
                        let _ = state.queue_copy_selection_or_all();
                        state.set_dragging(false);
                        return WidgetReduceOutcome::absorbed();
                    }
                    if !rect.contains_point(*pos) {
                        return WidgetReduceOutcome::ignored();
                    }
                    if *click_count >= 2 {
                        state.select_all();
                        state.set_dragging(false);
                    } else {
                        let idx = byte_index_at(pos.x, state.value());
                        state.edit_mut().set_cursor(idx, *shift);
                        state.set_dragging(true);
                    }
                    true
                }
                WidgetInputEvent::PointerDrag { pos } => {
                    if !state.is_dragging() {
                        return WidgetReduceOutcome::ignored();
                    }
                    let idx = byte_index_at(pos.x, state.value());
                    state.edit_mut().set_cursor(idx, true);
                    true
                }
                WidgetInputEvent::PointerUp { .. } | WidgetInputEvent::PointerCancel => {
                    if state.is_dragging() {
                        state.set_dragging(false);
                        return WidgetReduceOutcome::consumed();
                    }
                    false
                }
                WidgetInputEvent::Command { id, .. } => match id.as_str() {
                    unbound_input::commands::builtin_commands::TEXT_SELECT_ALL => {
                        state.select_all();
                        true
                    }
                    unbound_input::commands::builtin_commands::TEXT_COPY => {
                        let copied = state.queue_copy_selection_or_all();
                        if !copied.is_empty() {
                            return WidgetReduceOutcome::with_intent(WidgetIntent::ClipboardCopy(
                                copied,
                            ));
                        }
                        true
                    }
                    _ => false,
                },
                // shortcut-gate: allow: L0 只读文本选择光标移动
                WidgetInputEvent::KeyDown(chord) => match chord.key {
                    KeyName::Named("ArrowLeft") => {
                        let ev = if chord.ctrl {
                            TextInputEvent::MoveWordLeft {
                                extend: chord.shift,
                            }
                        } else {
                            TextInputEvent::MoveLeft {
                                extend: chord.shift,
                            }
                        };
                        let ti_desc = crate::text_input::TextInputDesc::new(rect).read_only(true);
                        let _ =
                            crate::text_input::reduce_text_input(&ti_desc, state.edit_mut(), &ev);
                        true
                    }
                    KeyName::Named("ArrowRight") => {
                        let ev = if chord.ctrl {
                            TextInputEvent::MoveWordRight {
                                extend: chord.shift,
                            }
                        } else {
                            TextInputEvent::MoveRight {
                                extend: chord.shift,
                            }
                        };
                        let ti_desc = crate::text_input::TextInputDesc::new(rect).read_only(true);
                        let _ =
                            crate::text_input::reduce_text_input(&ti_desc, state.edit_mut(), &ev);
                        true
                    }
                    KeyName::Named("Home") => {
                        let ev = TextInputEvent::Home {
                            extend: chord.shift,
                        };
                        let ti_desc = crate::text_input::TextInputDesc::new(rect).read_only(true);
                        let _ =
                            crate::text_input::reduce_text_input(&ti_desc, state.edit_mut(), &ev);
                        true
                    }
                    KeyName::Named("End") => {
                        let ev = TextInputEvent::End {
                            extend: chord.shift,
                        };
                        let ti_desc = crate::text_input::TextInputDesc::new(rect).read_only(true);
                        let _ =
                            crate::text_input::reduce_text_input(&ti_desc, state.edit_mut(), &ev);
                        true
                    }
                    _ => false,
                },
                _ => false,
            }
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn tick(
        &self,
        state: &mut Self::State,
        dt: f32,
        _policy: unbound_anim::MotionPolicy,
    ) -> WidgetTickOutcome {
        if !state.copy_button().is_copied() {
            return WidgetTickOutcome::IDLE;
        }
        // 运行时挂载探测阶段可能传入 dt == 0.0，此时不推进倒计时但如实声明保活。
        if !dt.is_finite() || dt <= 0.0 {
            return WidgetTickOutcome {
                repaint: false,
                relayout: false,
                keep_animating: true,
            };
        }
        let dt_ms = ((dt * 1000.0).round().max(1.0)).min(u32::MAX as f32) as u32;
        if state.tick(dt_ms) {
            WidgetTickOutcome::repaint_once()
        } else {
            WidgetTickOutcome {
                repaint: false,
                relayout: false,
                keep_animating: true,
            }
        }
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        desc.copied = self.copied || state.copy_button().is_copied();
        let font_size = crate::text_input::TEXT_INPUT_FONT_SIZE;
        let resolved = desc.resolved_display_text(|s| text_ctx.measure_line(s, font_size, 400).x);
        let text_r = desc.text_rect();
        let glyphs = text_ctx.shape_line(
            &resolved.display,
            text_r,
            font_size,
            400,
            AlignX::Left,
            AlignY::Middle,
        );
        let mut out = crate::copy_button::emit_read_only_input(node, &desc, control, &glyphs);
        if !control.disabled
            && let Some((sel_start, sel_end)) = state.edit().selection()
        {
            let full_len = state.value().len().max(1);
            let display_text = &resolved.display;
            let (sel_x0, sel_x1) = if sel_start == 0 && sel_end >= state.value().len() {
                let w = text_ctx
                    .measure_line(display_text, font_size, 400)
                    .x
                    .min(text_r.width());
                (text_r.origin.x, text_r.origin.x + w)
            } else {
                let start_ratio = (sel_start as f32) / (full_len as f32);
                let end_ratio = (sel_end as f32) / (full_len as f32);
                let total_w = text_ctx
                    .measure_line(display_text, font_size, 400)
                    .x
                    .min(text_r.width());
                (
                    text_r.origin.x + total_w * start_ratio,
                    text_r.origin.x + total_w * end_ratio,
                )
            };
            let sel_w = (sel_x1 - sel_x0).max(2.0).min(text_r.width());
            let sel_rect = Rect::new(
                sel_x0,
                text_r.origin.y + 4.0,
                sel_w,
                (text_r.height() - 8.0).max(8.0),
            );
            out.primitives.push(crate::primitive::surface(
                sel_rect,
                2.0,
                unbound_theme::Token::PRIMARY_SOFT,
                desc.z + 2,
            ));
        }
        out
    }
}

impl UiWidget for crate::list_box::ListBoxDesc {
    type State = crate::list_box::ListBoxState;

    fn initial_state(&self) -> Self::State {
        let mut st = crate::list_box::ListBoxState::new();
        st.selected = self.selected;
        st.scroll_y = self.scroll_y;
        st
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let row_h = if self.row_height > 0.0 {
            self.row_height
        } else {
            crate::list_box::LIST_BOX_ROW_HEIGHT
        };
        let natural_h = (self.items.len() as f32 * row_h).max(row_h);
        Vec2::new(
            self.rect.width().max(220.0),
            self.rect.height().max(natural_h),
        )
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let mut desc = self.clone();
        desc.rect = rect;
        let consumed = match event {
            WidgetInputEvent::PointerDown {
                pos,
                button,
                click_count,
                ..
            } => state.handle_pointer_event(
                &desc,
                unbound_input::PointerEvent::Down {
                    target: None,
                    position: *pos,
                    button: *button,
                    click_count: *click_count,
                },
                ctx.now_ms,
            ),
            WidgetInputEvent::PointerMove { pos } => state.handle_pointer_event(
                &desc,
                unbound_input::PointerEvent::Move {
                    target: None,
                    position: *pos,
                    delta: Vec2::ZERO,
                },
                ctx.now_ms,
            ),
            WidgetInputEvent::PointerUp { pos, button } => state.handle_pointer_event(
                &desc,
                unbound_input::PointerEvent::Up {
                    target: None,
                    position: *pos,
                    button: *button,
                },
                ctx.now_ms,
            ),
            // shortcut-gate: allow: 转发至 ListBoxState 内部列表项键盘导航与选中状态机
            WidgetInputEvent::KeyDown(chord) => state.handle_key_event(&desc, chord),
            _ => false,
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn layout_transition_snapshot(
        &self,
        rect: Rect,
        state: &Self::State,
    ) -> Option<crate::layout_transition::WidgetLayoutTransitionSnapshot> {
        let mut desc = self.clone();
        desc.rect = rect;
        Some(desc.layout_transition_snapshot(Some(state)))
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        desc.scroll_y = state.scroll_y;
        let order = state.projected_item_indices(&desc);
        let projected_items: Vec<String> = order
            .iter()
            .filter_map(|&idx| desc.items.get(idx).cloned())
            .collect();
        if !desc.item_ids.is_empty() {
            desc.item_ids = order
                .iter()
                .map(|&idx| desc.item_ids.get(idx).cloned().flatten())
                .collect();
        }
        if !desc.item_shortcuts.is_empty() {
            desc.item_shortcuts = order
                .iter()
                .map(|&idx| desc.item_shortcuts.get(idx).cloned().flatten())
                .collect();
        }
        desc.selected = state
            .selected
            .and_then(|src_idx| order.iter().position(|&idx| idx == src_idx));
        desc.items = projected_items;
        let row_h = if desc.row_height > 0.0 {
            desc.row_height
        } else {
            crate::list_box::LIST_BOX_ROW_HEIGHT
        };
        let mut glyphs = Vec::new();
        for (i, item) in desc.items.iter().enumerate() {
            let row_rect = Rect::new(
                rect.origin.x + 12.0,
                rect.origin.y + i as f32 * row_h - desc.scroll_y,
                (rect.width() - 24.0).max(0.0),
                row_h,
            );
            glyphs.extend(text_ctx.shape_line(
                item.as_str(),
                row_rect,
                14.0,
                400,
                AlignX::Left,
                AlignY::Middle,
            ));
        }
        crate::list_box::emit_list_box_with_text_ctx(
            node,
            &desc,
            control,
            &mut glyphs,
            Some(text_ctx),
        )
    }
}

impl UiWidget for crate::items_repeater::ItemsRepeaterDesc {
    type State = ();

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(220.0), self.rect.height().max(120.0))
    }

    fn layout_transition_snapshot(
        &self,
        rect: Rect,
        _state: &Self::State,
    ) -> Option<crate::layout_transition::WidgetLayoutTransitionSnapshot> {
        let mut desc = self.clone();
        desc.rect = rect;
        Some(desc.layout_transition_snapshot())
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        crate::items_repeater::emit_items_repeater_with_shaper(
            node,
            &desc,
            control,
            |text, pos, size| {
                text_ctx.shape_line(
                    text,
                    Rect::new(pos.x, pos.y, rect.width().max(80.0), size + 4.0),
                    size,
                    400,
                    AlignX::Left,
                    AlignY::Top,
                )
            },
        )
    }
}

impl UiWidget for crate::adaptive_grid_view::AdaptiveGridViewDesc {
    type State = ();

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(240.0), self.rect.height().max(120.0))
    }

    fn layout_transition_snapshot(
        &self,
        rect: Rect,
        _state: &Self::State,
    ) -> Option<crate::layout_transition::WidgetLayoutTransitionSnapshot> {
        let mut desc = self.clone();
        desc.rect = rect;
        Some(desc.layout_transition_snapshot())
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        crate::adaptive_grid_view::emit_adaptive_grid_view_with_shaper(
            node,
            &desc,
            control,
            |text, pos, size| {
                text_ctx.shape_line(
                    text,
                    Rect::new(pos.x, pos.y, self.desired_width.max(64.0), size + 4.0),
                    size,
                    400,
                    AlignX::Left,
                    AlignY::Top,
                )
            },
        )
    }
}

impl UiWidget for crate::excel_column_filter_table::ExcelColumnFilterTableDesc {
    type State = ();

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(280.0), self.rect.height().max(120.0))
    }

    fn layout_transition_snapshot(
        &self,
        rect: Rect,
        _state: &Self::State,
    ) -> Option<crate::layout_transition::WidgetLayoutTransitionSnapshot> {
        let mut desc = self.clone();
        desc.rect = rect;
        Some(desc.layout_transition_snapshot())
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        crate::excel_column_filter_table::emit_excel_column_filter_table_with_shaper(
            node,
            &desc,
            control,
            |text, pos, size| {
                text_ctx.shape_line(
                    text,
                    Rect::new(pos.x, pos.y, rect.width().max(120.0), size + 4.0),
                    size,
                    400,
                    AlignX::Left,
                    AlignY::Top,
                )
            },
        )
    }
}

impl UiWidget for crate::grid_view::GridViewDesc {
    type State = Option<usize>;

    fn initial_state(&self) -> Self::State {
        self.selected
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(240.0), self.rect.height().max(160.0))
    }

    fn sync_state(&self, state: &mut Self::State) {
        if let Some(sel) = self.selected {
            if state.is_none() {
                *state = Some(sel);
            }
        }
        if let Some(cur) = *state {
            let count = self.cell_count();
            if count == 0 {
                *state = None;
            } else if cur >= count {
                *state = Some(count - 1);
            }
        }
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let mut desc = self.clone();
        desc.rect = rect;
        match event {
            WidgetInputEvent::Command { id, .. } => {
                crate::grid_view::reduce_grid_view_command(&desc, state, id)
            }
            // shortcut-gate: allow: 兼容既有网格键盘导航归约入口
            WidgetInputEvent::KeyDown(chord) => {
                crate::grid_view::reduce_grid_view_key(&desc, state, chord)
            }
            WidgetInputEvent::PointerDown { pos, .. } if !desc.disabled => {
                for idx in 0..desc.cell_count() {
                    if let Some(cell) = desc.cell_rect(idx) {
                        if cell.contains_point(*pos) {
                            *state = Some(idx);
                            return WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(
                                idx,
                            ));
                        }
                    }
                }
                WidgetReduceOutcome::ignored()
            }
            _ => WidgetReduceOutcome::ignored(),
        }
    }

    fn layout_transition_snapshot(
        &self,
        rect: Rect,
        _state: &Self::State,
    ) -> Option<crate::layout_transition::WidgetLayoutTransitionSnapshot> {
        let mut desc = self.clone();
        desc.rect = rect;
        Some(desc.layout_transition_snapshot())
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        if state.is_some() {
            desc.selected = *state;
        }
        crate::grid_view::emit_grid_view(node, &desc, control, &mut [])
    }
}

impl UiWidget for crate::items_view::ItemsViewDesc {
    type State = Option<usize>;

    fn initial_state(&self) -> Self::State {
        self.selected
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(240.0), self.rect.height().max(120.0))
    }

    fn sync_state(&self, state: &mut Self::State) {
        if let Some(sel) = self.selected {
            if state.is_none() {
                *state = Some(sel);
            }
        }
        if let Some(cur) = *state {
            if self.items == 0 {
                *state = None;
            } else if cur >= self.items {
                *state = Some(self.items - 1);
            }
        }
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        if self.disabled {
            return WidgetReduceOutcome::ignored();
        }
        let mut desc = self.clone();
        desc.rect = rect;
        if let WidgetInputEvent::PointerDown { pos, .. } = event {
            for idx in 0..desc.items {
                if let Some(item_r) = desc.item_rect(idx) {
                    if item_r.contains_point(*pos) {
                        *state = Some(idx);
                        return WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(idx));
                    }
                }
            }
        }
        WidgetReduceOutcome::ignored()
    }

    fn layout_transition_snapshot(
        &self,
        rect: Rect,
        _state: &Self::State,
    ) -> Option<crate::layout_transition::WidgetLayoutTransitionSnapshot> {
        let mut desc = self.clone();
        desc.rect = rect;
        Some(desc.layout_transition_snapshot())
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        if state.is_some() {
            desc.selected = *state;
        }
        crate::items_view::emit_items_view(node, &desc, control, &mut [])
    }
}

impl UiWidget for crate::virtual_grid::VirtualGridDesc {
    type State = crate::virtual_grid::VirtualGridState;

    fn initial_state(&self) -> Self::State {
        crate::virtual_grid::VirtualGridState::new()
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(320.0), self.rect.height().max(200.0))
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let mut desc = self.clone();
        desc.rect = rect;
        match event {
            WidgetInputEvent::Command { id, .. } => {
                if state.handle_command(id, &desc) {
                    if let Some(idx) = state.selected_index {
                        WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(idx))
                    } else {
                        WidgetReduceOutcome::consumed()
                    }
                } else {
                    WidgetReduceOutcome::ignored()
                }
            }
            WidgetInputEvent::Wheel { delta } => {
                let prev = state.scroll_y;
                state.scroll_by(-delta.y, &desc);
                if (state.scroll_y - prev).abs() > f32::EPSILON {
                    WidgetReduceOutcome::consumed()
                } else {
                    WidgetReduceOutcome::ignored()
                }
            }
            WidgetInputEvent::PointerDown { pos, .. } => {
                let win = desc.window(state.scroll_y);
                for idx in win.item_range {
                    if let Some(cell) = desc.cell_rect(idx, state.scroll_y) {
                        if cell.contains_point(*pos) {
                            state.select(idx, &desc);
                            return WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(
                                idx,
                            ));
                        }
                    }
                }
                WidgetReduceOutcome::ignored()
            }
            _ => WidgetReduceOutcome::ignored(),
        }
    }

    fn layout_transition_snapshot(
        &self,
        rect: Rect,
        state: &Self::State,
    ) -> Option<crate::layout_transition::WidgetLayoutTransitionSnapshot> {
        let mut desc = self.clone();
        desc.rect = rect;
        Some(desc.layout_transition_snapshot(state))
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let mut glyphs = Vec::new();
        if !desc.item_labels.is_empty() {
            let win = desc.window(state.scroll_y);
            for idx in win.item_range {
                let (Some(label), Some(cell_r)) = (
                    desc.item_labels.get(idx),
                    desc.cell_rect(idx, state.scroll_y),
                ) else {
                    continue;
                };
                if !cell_r.intersects(&rect) {
                    continue;
                }
                let text_r = Rect::new(
                    cell_r.origin.x + 8.0,
                    cell_r.origin.y + 8.0,
                    (cell_r.width() - 16.0).max(16.0),
                    (cell_r.height() - 16.0).max(16.0),
                );
                glyphs.extend(text_ctx.shape_line(
                    label,
                    text_r,
                    12.0,
                    400,
                    AlignX::Left,
                    AlignY::Middle,
                ));
            }
        }
        crate::virtual_grid::emit_virtual_grid(node, &desc, state, control, &glyphs)
    }
}

impl UiWidget for crate::rich_suggest_box::RichSuggestBoxDesc {
    type State = crate::search_box::SearchBoxState;

    fn initial_state(&self) -> Self::State {
        crate::search_box::SearchBoxState::new()
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(220.0), self.rect.height().max(36.0))
    }

    fn layout_transition_snapshot(
        &self,
        rect: Rect,
        state: &Self::State,
    ) -> Option<crate::layout_transition::WidgetLayoutTransitionSnapshot> {
        let mut desc = self.clone();
        desc.rect = rect;
        let viewport = desc
            .viewport
            .filter(|v| v.width() > 0.0 && v.height() > 0.0)
            .unwrap_or_else(|| {
                Rect::new(
                    0.0,
                    0.0,
                    (rect.max().x + 400.0).max(1280.0),
                    (rect.max().y + 400.0).max(800.0),
                )
            });
        Some(desc.layout_transition_snapshot_for_state(state, viewport))
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let mut out = crate::rich_suggest_box::emit_rich_suggest_box_with_shaper(
            node,
            &desc,
            control,
            |text, pos, size| {
                text_ctx.shape_line(
                    text,
                    Rect::new(pos.x, pos.y, (rect.width() - 20.0).max(40.0), size + 6.0),
                    size,
                    400,
                    AlignX::Left,
                    AlignY::Top,
                )
            },
        );
        if !control.disabled && state.open {
            let viewport = desc
                .viewport
                .filter(|v| v.width() > 0.0 && v.height() > 0.0)
                .unwrap_or_else(|| {
                    Rect::new(
                        0.0,
                        0.0,
                        (rect.max().x + 400.0).max(1280.0),
                        (rect.max().y + 400.0).max(800.0),
                    )
                });
            let dd_out = desc.render_dropdown_overlay(node, state, viewport, text_ctx);
            out.overlays.extend(dd_out.overlays);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_text::{GlyphCache, SymbolFontPolicy, TextEngine};

    #[test]
    fn shape_symbol_glyph_returns_none_when_disabled_or_empty() {
        let mut engine = TextEngine::new();
        engine.set_symbol_font_policy(SymbolFontPolicy::Disabled);
        let mut cache = GlyphCache::new();
        let mut ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        assert_eq!(ctx.symbol_font_family(), None);
        assert!(!ctx.has_symbol_font());

        let rect = Rect::new(0.0, 0.0, 32.0, 32.0);
        assert!(ctx.shape_symbol_glyph("\u{E71D}", rect, 24.0).is_none());
        assert!(ctx.shape_symbol_glyph("", rect, 24.0).is_none());
        assert!(ctx.shape_symbol_glyph("\u{E71D}", rect, 0.0).is_none());

        // 即使启用 Force 策略，空字形也必须直接返回 None。
        ctx.engine
            .set_symbol_font_policy(SymbolFontPolicy::Force("NonExistentSymbolFont"));
        assert_eq!(ctx.symbol_font_family(), Some("NonExistentSymbolFont"));
        assert!(ctx.has_symbol_font());
        assert!(ctx.shape_symbol_glyph("", rect, 24.0).is_none());
    }

    #[test]
    fn segmented_and_banner_implement_ui_widget_cleanly() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        let seg = SegmentedDesc::new(Rect::ZERO, &["All", "User", "System"]).with_selected(1);
        let seg_size = seg.intrinsic_size(&mut ctx);
        assert!(seg_size.x >= 120.0 && seg_size.y >= 32.0);
        let seg_state = seg.initial_state();
        let seg_out = seg.emit_laid_out(
            10,
            Rect::new(0.0, 0.0, seg_size.x, seg_size.y),
            ControlState::default(),
            &seg_state,
            &mut ctx,
        );
        assert!(!seg_out.primitives.is_empty());

        let banner = BannerDesc::new(Rect::ZERO, "Sync complete", Severity::Success);
        let banner_size = banner.intrinsic_size(&mut ctx);
        assert!(banner_size.x >= 220.0 && banner_size.y >= 40.0);
        let banner_out = banner.emit_laid_out(
            11,
            Rect::new(0.0, 0.0, banner_size.x, banner_size.y),
            ControlState::default(),
            &crate::copy_button::NoticeCopyState::new(),
            &mut ctx,
        );
        assert!(!banner_out.primitives.is_empty());
    }

    #[test]
    fn terminal_view_handles_empty_placeholder_and_scroll_offset() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        let rect = Rect::new(0.0, 0.0, 480.0, 100.0);
        // 空列表且未设占位文本时，不应再输出硬编码示例字形
        let empty = TerminalViewDesc::new(rect);
        let empty_out = empty.emit_laid_out(
            20,
            rect,
            ControlState::default(),
            &TerminalViewState::new(),
            &mut ctx,
        );
        let placeholder = TerminalViewDesc::new(rect).with_placeholder("No logs yet");
        let ph_out = placeholder.emit_laid_out(
            21,
            rect,
            ControlState::default(),
            &TerminalViewState::new(),
            &mut ctx,
        );
        assert!(ph_out.primitives.len() > empty_out.primitives.len());

        // 滚动偏移应平滑钳制并切出后续可见行
        let lines: Vec<String> = (1..=30).map(|i| format!("line-{i}")).collect();
        let populated = TerminalViewDesc::new(rect).with_lines(lines);
        let mut st = TerminalViewState::new();
        st.scroll_by(
            200.0,
            30,
            populated.effective_line_height(rect),
            rect.height(),
        );
        assert!(st.scroll_y > 0.0);
        let scrolled_out =
            populated.emit_laid_out(22, rect, ControlState::default(), &st, &mut ctx);
        assert!(scrolled_out.primitives.len() > empty_out.primitives.len());
    }

    #[test]
    fn descriptions_renders_more_than_three_items_and_multiple_columns() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        let mut desc_three = DescriptionsDesc::title("Overview").columns(1);
        for i in 1..=3 {
            desc_three = desc_three.item(format!("Key {i}"), format!("Val {i}"));
        }
        let mut desc_six = DescriptionsDesc::title("Overview").columns(1);
        for i in 1..=6 {
            desc_six = desc_six.item(format!("Key {i}"), format!("Val {i}"));
        }

        let rect = Rect::new(0.0, 0.0, 600.0, 260.0);
        let out_three = desc_three.emit_laid_out(
            30,
            rect,
            ControlState::default(),
            &DescriptionsState::new(),
            &mut ctx,
        );
        let out_six = desc_six.emit_laid_out(
            31,
            rect,
            ControlState::default(),
            &DescriptionsState::new(),
            &mut ctx,
        );
        assert!(
            out_six.primitives.len() > out_three.primitives.len(),
            "6-item DescriptionsDesc must render more primitives than 3-item version"
        );
    }

    #[test]
    fn narrow_text_input_respects_explicit_width_and_supports_center_alignment() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        // 显式传入窄宽度时，intrinsic_size 必须尊重 rect.width()，不得强抬至 160.0。
        let narrow = TextInputDesc::new(Rect::new(0.0, 0.0, 52.0, 28.0))
            .with_accessible_name("Page number")
            .with_text_align(AlignX::Center);
        let narrow_size = narrow.intrinsic_size(&mut ctx);
        assert!((narrow_size.x - 52.0).abs() < 1e-4);

        // 未指定宽度时仍保持 160.0 的默认下限，不误伤常规输入框。
        let default_input = TextInputDesc::text("12");
        let default_size = default_input.intrinsic_size(&mut ctx);
        assert!(default_size.x >= 160.0);

        // 窄框居中排版：字形和空态光标应落在窄内边距区间内且居中。
        let rect = Rect::new(0.0, 0.0, 52.0, 28.0);
        let empty_state = TextEditState::new();
        let out = narrow.emit_laid_out(40, rect, ControlState::default(), &empty_state, &mut ctx);
        // primitives[3] 为光标槽位，空态居中时位于中心 x = 26.0。
        assert!((out.primitives[3].local_pos[0] - 26.0).abs() < 0.5);
    }

    #[test]
    fn text_input_accessible_name_never_pollutes_buffer_while_controlled_value_syncs() {
        let a11y_only = TextInputDesc::new(Rect::ZERO)
            .with_accessible_name("MCP Listen Port")
            .with_placeholder("18420");
        assert_eq!(a11y_only.effective_accessible_name(), "MCP Listen Port");

        let mut state = a11y_only.initial_state();
        assert_eq!(state.text(), "");

        state.set_text_preserving_cursor("18420");
        a11y_only.sync_state(&mut state);
        assert_eq!(
            state.text(),
            "18420",
            "accessible_name must never overwrite existing TextEditState buffer"
        );

        #[allow(deprecated)]
        let legacy_label = TextInputDesc::new(Rect::ZERO).with_label("MCP Bearer Token");
        assert_eq!(legacy_label.effective_accessible_name(), "MCP Bearer Token");
        let mut legacy_state = legacy_label.initial_state();
        assert_eq!(legacy_state.text(), "");
        legacy_label.sync_state(&mut legacy_state);
        assert_eq!(
            legacy_state.text(),
            "",
            "legacy with_label must never pollute empty TextEditState buffer"
        );

        let controlled = TextInputDesc::new(Rect::ZERO)
            .with_accessible_name("Host")
            .with_value("127.0.0.1");
        let mut controlled_state = controlled.initial_state();
        assert_eq!(controlled_state.text(), "127.0.0.1");
        controlled_state.set_text_preserving_cursor("0.0.0.0");
        controlled.sync_state(&mut controlled_state);
        assert_eq!(controlled_state.text(), "127.0.0.1");
    }

    #[test]
    fn segmented_widget_reduce_switches_enabled_slots_and_blocks_disabled_slots() {
        let rect = Rect::new(0.0, 0.0, 240.0, 32.0);
        let desc = SegmentedDesc::new(rect, &["A", "B", "C"])
            .with_selected(0)
            .with_disabled(1, true);
        let mut state = desc.initial_state();
        assert_eq!(state.selected, 0);

        // 点击禁用槽位 1：必须被拦截且不改变状态。
        let clicked_disabled = desc
            .reduce(
                &mut state,
                rect,
                &WidgetInputEvent::PointerDown {
                    button: unbound_input::PointerButton::Left,
                    pos: Vec2::new(120.0, 16.0),
                    click_count: 1,
                    shift: false,
                },
                &WidgetReduceCtx::default(),
            )
            .consumed;
        assert!(!clicked_disabled);
        assert_eq!(state.selected, 0);

        // 点击可用槽位 2：准确切换。
        let clicked_enabled = desc
            .reduce(
                &mut state,
                rect,
                &WidgetInputEvent::PointerDown {
                    button: unbound_input::PointerButton::Left,
                    pos: Vec2::new(200.0, 16.0),
                    click_count: 1,
                    shift: false,
                },
                &WidgetReduceCtx::default(),
            )
            .consumed;
        assert!(clicked_enabled);
        assert_eq!(state.selected, 2);

        // sync_state 应同步外部变更并清理禁用槽位悬停态。
        state.hovered_slot = Some(1);
        let updated = desc.with_selected(0);
        updated.sync_state(&mut state);
        assert_eq!(state.selected, 0);
        assert_eq!(state.hovered_slot, None);
    }

    #[test]
    fn pagination_widget_syncs_external_page_and_skips_ghost_ellipsis_under_seven_pages() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        let rect = Rect::new(0.0, 0.0, 320.0, 36.0);
        let desc_three = PaginationDesc::new(rect, 3, 1);
        let mut state = desc_three.initial_state();
        assert_eq!(state.page, 1);

        // 外部变更 current_page 后 sync_state 必须同步。
        let desc_page3 = PaginationDesc::new(rect, 3, 3);
        desc_page3.sync_state(&mut state);
        assert_eq!(state.page, 3);

        // 3 页模式不得在 4..7 空槽位渲染鬼影省略号；对比 20 页带省略号模式，字形图元数应明显更少。
        let out_three =
            desc_page3.emit_laid_out(50, rect, ControlState::default(), &state, &mut ctx);
        let desc_twenty = PaginationDesc::new(rect, 20, 10);
        let state_twenty = desc_twenty.initial_state();
        let out_twenty =
            desc_twenty.emit_laid_out(51, rect, ControlState::default(), &state_twenty, &mut ctx);
        assert!(out_three.primitives.len() < out_twenty.primitives.len());
        // 3 页模式下点击槽位 2（页码 2）应使用统一 gap 命中并切换到第 2 页。
        let slot2_center = desc_page3.slot_rect(2).center();
        let changed = desc_page3
            .reduce(
                &mut state,
                rect,
                &WidgetInputEvent::PointerDown {
                    button: unbound_input::PointerButton::Left,
                    pos: slot2_center,
                    click_count: 1,
                    shift: false,
                },
                &WidgetReduceCtx::default(),
            )
            .consumed;
        assert!(changed);
        assert_eq!(state.page, 2);
    }

    #[test]
    fn empty_label_checkbox_uses_box_size_intrinsic_width() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let bare = CheckboxDesc::new(Rect::new(0.0, 0.0, 20.0, 20.0), "");
        let bare_size = bare.intrinsic_size(&mut text_ctx);
        assert!(
            (bare_size.x - 20.0).abs() < 1e-3 && (bare_size.y - 20.0).abs() < 1e-3,
            "empty-label checkbox must shrink to box_size (20x20), got {bare_size:?}"
        );

        let labeled = CheckboxDesc::new(Rect::new(0.0, 0.0, 20.0, 20.0), "Enable");
        let labeled_size = labeled.intrinsic_size(&mut text_ctx);
        assert!(
            labeled_size.x >= crate::checkbox::CHECKBOX_MIN_WIDTH,
            "labeled checkbox must retain CHECKBOX_MIN_WIDTH, got {labeled_size:?}"
        );
    }

    #[test]
    fn switch_on_has_empty_default_label_and_raster_scale_clamps_to_six() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 6.0,
            caret_blink_visible: true,
        };
        assert_eq!(text_ctx.effective_raster_scale(), 6.0);
        text_ctx.raster_scale = 8.0;
        assert_eq!(text_ctx.effective_raster_scale(), 6.0);
        text_ctx.raster_scale = 0.25;
        assert_eq!(text_ctx.effective_raster_scale(), 0.5);
        text_ctx.raster_scale = 1.0;

        let bare_switch = SwitchDesc::on(true);
        assert!(bare_switch.label.is_empty());
        let bare_size = bare_switch.intrinsic_size(&mut text_ctx);
        let expected_w = bare_switch.track_size.0 + crate::switch::SWITCH_TRACK_BLEED * 2.0;
        assert!(
            (bare_size.x - expected_w).abs() < 1e-3,
            "SwitchDesc::on must size to safe track width without stray label text, got {bare_size:?}"
        );
    }

    #[test]
    fn switch_hidden_label_omits_left_label_width_and_glyphs_while_keeping_state_and_a11y() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        let visible = SwitchDesc::labeled("Background Sync", true).with_state_labels("On", "Off");
        let hidden = SwitchDesc::labeled("Background Sync", true)
            .with_state_labels("On", "Off")
            .with_hidden_label();
        let bare_named = SwitchDesc::on(true)
            .with_state_labels("On", "Off")
            .with_accessible_name("Background Sync");

        let visible_size = visible.intrinsic_size(&mut text_ctx);
        let hidden_size = hidden.intrinsic_size(&mut text_ctx);
        let bare_size = bare_named.intrinsic_size(&mut text_ctx);

        assert!(
            hidden_size.x < visible_size.x,
            "hidden label switch must not reserve width for left label: hidden={hidden_size:?}, visible={visible_size:?}"
        );
        assert!(
            (hidden_size.x - bare_size.x).abs() < 1e-3,
            "hidden label switch must match bare switch width: hidden={hidden_size:?}, bare={bare_size:?}"
        );

        let rect = Rect::new(0.0, 0.0, hidden_size.x, hidden_size.y);
        let out_hidden =
            hidden.emit_laid_out(10, rect, ControlState::default(), &true, &mut text_ctx);
        let out_bare =
            bare_named.emit_laid_out(11, rect, ControlState::default(), &true, &mut text_ctx);

        // 仅绘制状态词 "On" 字形 + 轨道/旋钮（2 个基础图元），不发射左侧标题字形
        assert_eq!(
            out_hidden.primitives.len(),
            out_bare.primitives.len(),
            "hidden label switch must emit identical primitive count as bare switch with state label"
        );
        let a11y_hidden = out_hidden
            .a11y
            .expect("hidden label switch must emit a11y node");
        assert_eq!(a11y_hidden.role, accesskit::Role::Switch);
        assert_eq!(a11y_hidden.label, "Background Sync");

        let a11y_bare = out_bare
            .a11y
            .expect("bare switch with accessible_name must emit a11y node");
        assert_eq!(a11y_bare.role, accesskit::Role::Switch);
        assert_eq!(a11y_bare.label, "Background Sync");

        // 无状态词且隐藏标签时，仅发射轨道与旋钮（2 个图元，0 个字形）
        let track_only = SwitchDesc::labeled("Only Track", false).with_hidden_label();
        let track_only_size = track_only.intrinsic_size(&mut text_ctx);
        let expected_track_w = track_only.track_size.0 + crate::switch::SWITCH_TRACK_BLEED * 2.0;
        assert!(
            (track_only_size.x - expected_track_w).abs() < 1e-3,
            "hidden-label switch without state labels must size to track width only, got {track_only_size:?}"
        );
        let out_track_only = track_only.emit_laid_out(
            12,
            Rect::new(0.0, 0.0, track_only_size.x, track_only_size.y),
            ControlState::default(),
            &false,
            &mut text_ctx,
        );
        assert_eq!(out_track_only.primitives.len(), 2);
        assert_eq!(out_track_only.a11y.expect("a11y node").label, "Only Track");
    }

    #[test]
    fn rich_line_shape_cache_isolates_different_max_widths_and_wraps_narrow_lines() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let long_text = "The quick brown fox jumps over the lazy dog while verifying rich text word wrapping across narrow and wide viewports.";
        let base = unbound_text::TextStyle::sized(14.0);
        let spans = vec![
            unbound_text::TextSpan::new(4..19, base.clone(), unbound_theme::Token::PRIMARY),
            unbound_text::TextSpan::new(40..55, base.clone(), unbound_theme::Token::SUCCESS)
                .with_background(unbound_theme::Token::CODE_BG),
        ];

        let single_line = text_ctx.measure_rich_line(long_text, &base, &spans);
        let wide_wrap = text_ctx.measure_rich_line_wrapped(long_text, &base, &spans, Some(640.0));
        let narrow_wrap = text_ctx.measure_rich_line_wrapped(long_text, &base, &spans, Some(160.0));
        let single_line_again = text_ctx.measure_rich_line(long_text, &base, &spans);

        // 窄容器必须折行且高度显著大于单行，宽容器与单行不得被窄容器缓存污染。
        assert!(
            narrow_wrap.y > single_line.y * 1.5,
            "narrow wrapped rich text must be taller than single line: narrow={narrow_wrap:?}, single={single_line:?}"
        );
        assert!(
            narrow_wrap.y > wide_wrap.y,
            "narrow wrap height must exceed wide wrap height: narrow={narrow_wrap:?}, wide={wide_wrap:?}"
        );
        assert!(
            (single_line.x - single_line_again.x).abs() < 1e-3
                && (single_line.y - single_line_again.y).abs() < 1e-3,
            "single-line measurement must not be polluted by wrapped cache entries"
        );
        assert_ne!(
            rich_line_fingerprint(long_text, &base, &spans, None),
            rich_line_fingerprint(long_text, &base, &spans, quantize_max_width(Some(160.0))),
            "fingerprint must distinguish unwrapped vs wrapped max_width"
        );
        assert_ne!(
            rich_line_fingerprint(long_text, &base, &spans, quantize_max_width(Some(640.0))),
            rich_line_fingerprint(long_text, &base, &spans, quantize_max_width(Some(160.0))),
            "fingerprint must distinguish different max_width values"
        );

        let wrapped_desc = crate::rich_text_line::RichTextLineDesc::new(
            Rect::new(0.0, 0.0, 160.0, narrow_wrap.y + 8.0),
            long_text,
            spans,
        )
        .with_base_style(base)
        .with_word_wrap(true);
        assert_eq!(wrapped_desc.align_y, AlignY::Top);
        let (quads, decos) = text_ctx.shape_rich_line(&wrapped_desc);
        assert!(!quads.is_empty(), "wrapped rich text must emit glyph quads");
        assert!(
            !decos.is_empty(),
            "wrapped rich text must emit span decorations"
        );
    }

    #[test]
    fn code_editor_highlighted_line_uses_continuous_monospace_shaping() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let line = r#"let value = "hello_world"; // comment"#;
        let mut buckets: Vec<(unbound_theme::Token, Vec<GlyphQuad>)> = Vec::new();
        shape_highlighted_code_line(
            &mut text_ctx,
            &mut buckets,
            None,
            None,
            unbound_text::syntax::SyntaxLanguage::Rust,
            unbound_text::syntax::LineHighlightState::default(),
            0,
            line,
            None,
            48.0,
            0.0,
            8.0,
            20.0,
            13.0,
            44.0,
            640.0,
        );
        assert!(
            buckets.len() >= 2,
            "highlighted Rust line must emit multiple token color buckets, got {}",
            buckets.len()
        );
        // 收集所有字形并按 X 排序，验证连续等宽塑形下不存在剧烈重叠或异常大断层。
        let mut xs: Vec<(f32, f32)> = buckets
            .iter()
            .flat_map(|(_, quads)| quads.iter().map(|q| (q.rect.origin.x, q.rect.size.x)))
            .collect();
        xs.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert!(xs.len() >= 10, "expected glyph quads for code line");
        for pair in xs.windows(2) {
            let gap = pair[1].0 - pair[0].0;
            assert!(
                gap >= -1.0,
                "consecutive monospace glyphs must not heavily overlap: {pair:?}"
            );
        }
    }

    #[test]
    fn text_input_widget_reduce_handles_paste_and_enter_submit() {
        let desc = TextInputDesc::text("");
        let mut state = TextEditState::with_text("prefix/");
        let rect = Rect::new(0.0, 0.0, 240.0, 32.0);

        let pasted = desc
            .reduce(
                &mut state,
                rect,
                &WidgetInputEvent::Paste("sub/file.txt".to_owned()),
                &WidgetReduceCtx::default(),
            )
            .consumed;
        assert!(pasted);
        assert_eq!(state.text(), "prefix/sub/file.txt");
        assert!(!state.has_pending_submit());

        let submitted = desc
            .reduce(
                &mut state,
                rect,
                &WidgetInputEvent::KeyDown(unbound_input::KeyChord::named("Enter")),
                &WidgetReduceCtx::default(),
            )
            .consumed;
        assert!(submitted);
        assert!(state.take_pending_submit());
        assert!(!state.has_pending_submit());
        assert_eq!(state.text(), "prefix/sub/file.txt");

        // 带 Ctrl 修饰的 Enter 不触发默认单行提交。
        let mut ctrl_enter = unbound_input::KeyChord::named("Enter");
        ctrl_enter.ctrl = true;
        assert!(
            !desc
                .reduce(
                    &mut state,
                    rect,
                    &WidgetInputEvent::KeyDown(ctrl_enter),
                    &WidgetReduceCtx::default()
                )
                .consumed
        );
        assert!(!state.has_pending_submit());
    }

    #[test]
    fn widget_reduce_outcome_absorbed_vs_consumed_contract() {
        let absorbed = WidgetReduceOutcome::absorbed();
        assert!(absorbed.consumed);
        assert!(absorbed.absorb_gesture);
        assert_eq!(absorbed.intent, None);

        let consumed = WidgetReduceOutcome::consumed();
        assert!(consumed.consumed);
        assert!(!consumed.absorb_gesture);
        assert_eq!(consumed.intent, None);
        assert_ne!(absorbed, consumed);

        let ignored = WidgetReduceOutcome::ignored();
        assert!(!ignored.consumed);
        assert!(!ignored.absorb_gesture);
        assert_eq!(ignored.intent, None);
        assert_eq!(WidgetReduceOutcome::default(), ignored);

        let with_intent = WidgetReduceOutcome::with_intent(WidgetIntent::Toggle(true));
        assert!(with_intent.consumed);
        assert!(!with_intent.absorb_gesture);
        assert_eq!(with_intent.intent, Some(WidgetIntent::Toggle(true)));

        assert_eq!(WidgetReduceOutcome::from_consumed(true), consumed);
        assert_eq!(WidgetReduceOutcome::from_consumed(false), ignored);
    }

    #[test]
    fn notice_entry_non_dismissing_absorbs_whole_card_and_dismissing_ignores() {
        let rect = Rect::new(20.0, 20.0, 360.0, 140.0);
        let pointer_down = |pos: Vec2| WidgetInputEvent::PointerDown {
            button: unbound_input::PointerButton::Left,
            pos,
            click_count: 1,
            shift: false,
        };
        let pointer_up = |pos: Vec2| WidgetInputEvent::PointerUp {
            button: unbound_input::PointerButton::Left,
            pos,
        };
        let ctx = WidgetReduceCtx::default();

        // 1. StandardCard（copyable: true）命中 5 类子按钮、正文区与留白/边框均返回 absorbed()。
        let long_body = "Detailed diagnostic output line ".repeat(12);
        let entry = crate::notice::NoticeEntry::standard_card(1, "Build finished", long_body)
            .with_copyable(true)
            .with_dismissible(true)
            .with_details("Full compiler log")
            .with_action(crate::notice::NoticeAction::primary("retry", "Retry"));
        let mut state = entry.initial_state();
        let layout = crate::notice::layout_notice_card(&entry, rect, state.expanded);

        if let Some(copy_rect) = layout.copy_rect {
            assert_eq!(
                entry.reduce(&mut state, rect, &pointer_down(copy_rect.center()), &ctx),
                WidgetReduceOutcome::absorbed()
            );
            assert!(state.copy_state.take_pending_clipboard_copy().is_some());
            assert_eq!(
                entry.reduce(&mut state, rect, &pointer_up(copy_rect.center()), &ctx),
                WidgetReduceOutcome::absorbed()
            );
        } else {
            panic!("expected copy_rect on copyable standard notice card");
        }

        if let Some(expand_rect) = layout.expand_rect {
            assert_eq!(
                entry.reduce(&mut state, rect, &pointer_down(expand_rect.center()), &ctx),
                WidgetReduceOutcome::absorbed()
            );
            assert!(state.expanded);
            let _ = entry.reduce(&mut state, rect, &pointer_up(expand_rect.center()), &ctx);
            // 恢复收起态以继续测其他按钮与留白。
            state.expanded = false;
        }

        if let Some(details_rect) = layout.details_rect {
            assert_eq!(
                entry.reduce(&mut state, rect, &pointer_down(details_rect.center()), &ctx),
                WidgetReduceOutcome::absorbed()
            );
            assert!(state.details_requested);
            let _ = entry.reduce(&mut state, rect, &pointer_up(details_rect.center()), &ctx);
        }

        if let Some(action_layout) = layout.actions.first() {
            assert_eq!(
                entry.reduce(
                    &mut state,
                    rect,
                    &pointer_down(action_layout.rect.center()),
                    &ctx,
                ),
                WidgetReduceOutcome::absorbed()
            );
            assert_eq!(state.pending_action_id.as_deref(), Some("retry"));
            let _ = entry.reduce(
                &mut state,
                rect,
                &pointer_up(action_layout.rect.center()),
                &ctx,
            );
        }

        if let Some(close_rect) = layout.close_rect {
            assert_eq!(
                entry.reduce(&mut state, rect, &pointer_down(close_rect.center()), &ctx),
                WidgetReduceOutcome::absorbed()
            );
            assert!(state.dismiss_requested);
            let _ = entry.reduce(&mut state, rect, &pointer_up(close_rect.center()), &ctx);
        }

        // 正文划词区与卡片左上留白/边框均返回 absorbed()，卡片外返回 ignored()。
        assert_eq!(
            entry.reduce(
                &mut state,
                rect,
                &pointer_down(layout.body_rect.center()),
                &ctx,
            ),
            WidgetReduceOutcome::absorbed()
        );
        let padding_point = Vec2::new(rect.origin.x + 2.0, rect.origin.y + 2.0);
        assert_eq!(
            entry.reduce(&mut state, rect, &pointer_down(padding_point), &ctx),
            WidgetReduceOutcome::absorbed()
        );
        let outside_point = Vec2::new(rect.origin.x - 5.0, rect.origin.y - 5.0);
        assert_eq!(
            entry.reduce(&mut state, rect, &pointer_down(outside_point), &ctx),
            WidgetReduceOutcome::ignored()
        );

        // 2. 不可复制卡片（copyable: false）与 CompactPill 在非退场态同样全卡吸收。
        let non_copyable =
            crate::notice::NoticeEntry::standard_card(2, "Saved", "All changes saved")
                .with_copyable(false);
        let mut nc_state = non_copyable.initial_state();
        assert_eq!(
            non_copyable.reduce(&mut nc_state, rect, &pointer_down(rect.center()), &ctx),
            WidgetReduceOutcome::absorbed()
        );

        let pill_rect = Rect::new(40.0, 40.0, 220.0, 44.0);
        let pill = crate::notice::NoticeEntry::compact_pill(3, "Copied to clipboard");
        assert!(!pill.copyable);
        let mut pill_state = pill.initial_state();
        assert_eq!(
            pill.reduce(
                &mut pill_state,
                pill_rect,
                &pointer_down(pill_rect.center()),
                &ctx,
            ),
            WidgetReduceOutcome::absorbed()
        );

        // 3. 退场态（is_dismissing() == true）对按钮与卡片留白一律返回 ignored() 放行底层。
        let mut dismissing = entry.clone();
        dismissing.lifecycle = crate::notice::NoticeLifecycle::Dismissing;
        assert!(dismissing.is_dismissing());
        let mut dis_state = dismissing.initial_state();
        if let Some(copy_rect) = layout.copy_rect {
            assert_eq!(
                dismissing.reduce(
                    &mut dis_state,
                    rect,
                    &pointer_down(copy_rect.center()),
                    &ctx,
                ),
                WidgetReduceOutcome::ignored()
            );
        }
        assert_eq!(
            dismissing.reduce(&mut dis_state, rect, &pointer_down(padding_point), &ctx),
            WidgetReduceOutcome::ignored()
        );
        assert!(dis_state.copy_state.take_pending_clipboard_copy().is_none());
    }

    #[test]
    fn self_contained_copy_controls_absorb_while_observed_controls_stay_false() {
        let pointer_down = |pos: Vec2| WidgetInputEvent::PointerDown {
            button: unbound_input::PointerButton::Left,
            pos,
            click_count: 1,
            shift: false,
        };
        let ctx = WidgetReduceCtx::default();

        // ReadOnlyInputDesc 的内置复制按钮通过 PointerDown 自闭环完成，必须返回 absorbed()。
        let ro_rect = Rect::new(0.0, 0.0, 260.0, 32.0);
        let ro_desc = crate::copy_button::ReadOnlyInputDesc::new(ro_rect, "token-12345");
        let mut ro_state = ro_desc.initial_state();
        let ro_outcome = ro_desc.reduce(
            &mut ro_state,
            ro_rect,
            &pointer_down(ro_desc.copy_button_rect().center()),
            &ctx,
        );
        assert_eq!(ro_outcome, WidgetReduceOutcome::absorbed());

        // 观测态控件（ButtonDesc / SliderDesc / SelectDesc / TabsDesc）必须维持 absorb_gesture == false。
        let btn_rect = Rect::new(0.0, 0.0, 100.0, 32.0);
        let btn = ButtonDesc::new(btn_rect, "Run");
        let mut btn_state = btn.initial_state();
        let btn_out = btn.reduce(
            &mut btn_state,
            btn_rect,
            &pointer_down(btn_rect.center()),
            &ctx,
        );
        assert!(btn_out.consumed);
        assert!(!btn_out.absorb_gesture);

        let slider_rect = Rect::new(0.0, 0.0, 160.0, 24.0);
        let slider = SliderDesc::new(slider_rect, "Volume", 0.5, 0.0, 1.0);
        let mut slider_state = slider.initial_state();
        let slider_out = slider.reduce(
            &mut slider_state,
            slider_rect,
            &pointer_down(slider_rect.center()),
            &ctx,
        );
        assert!(slider_out.consumed);
        assert!(!slider_out.absorb_gesture);

        let select_rect = Rect::new(0.0, 0.0, 180.0, 32.0);
        let select = SelectDesc::new(select_rect, vec!["Alpha".to_owned(), "Beta".to_owned()]);
        let mut select_state = select.initial_state();
        let select_out = select.reduce(
            &mut select_state,
            select_rect,
            &pointer_down(select_rect.center()),
            &ctx,
        );
        assert!(select_out.consumed);
        assert!(!select_out.absorb_gesture);

        let tabs_rect = Rect::new(0.0, 0.0, 240.0, 36.0);
        let tabs = crate::tabs::TabsDesc::new(tabs_rect, &["One", "Two"]);
        let mut tabs_state = tabs.initial_state();
        let tabs_out = tabs.reduce(
            &mut tabs_state,
            tabs_rect,
            &pointer_down(Vec2::new(180.0, 18.0)),
            &ctx,
        );
        assert!(tabs_out.consumed);
        assert!(!tabs_out.absorb_gesture);
    }
}
