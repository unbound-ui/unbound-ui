//! 通用轻量只读文本划词选区能力与 [`SelectableTextDesc`] 可复用控件。
//!
//! 为统一通知与提示家族（`AlertDesc`、`BannerDesc`、`ToastEntry`、`NoticeEntry`）以及外部自定义通知卡片
//! 提供统一的只读文本选区状态机、命中测试、`unbound_text::selection::merge_line_rects` 连续圆角高亮绘制，
//! 支持鼠标拖选、双击选词、三击全选、`Ctrl+C` 复制与 `Ctrl+A` 全选。

use core::ops::Range;

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::{GpuPayload, GpuPrimitiveInstance, PrimType, SubElement};
use unbound_input::{CursorKind, HitRegion, KeyName};
use unbound_math::{Rect, Vec2};
use unbound_text::selection::merge_line_rects;
use unbound_theme::Token;

use crate::copy_button::NoticeCopyState;
use crate::ergonomics::{
    AlignX, AlignY, TextCtx, UiWidget, WidgetInputEvent, WidgetReduceCtx, WidgetReduceOutcome,
};
use crate::primitive::{glyphs as emit_glyphs, instance};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, WidgetOutput};

/// 只读文本选区高亮的默认圆角半径（逻辑像素）。
pub const SELECTABLE_TEXT_HIGHLIGHT_RADIUS: f32 = 3.0;

/// 只读文本划词选区纯状态机。
///
/// 采用字节偏移表示 `anchor`（选区起点）与 `focus`（选区活动端），
/// 所有外部索引均自动钳制到合法 UTF-8 字符边界，避免多字节字符切片 panic。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReadOnlyTextSelection {
    anchor: usize,
    focus: usize,
    dragging: bool,
}

impl ReadOnlyTextSelection {
    /// 创建空选区状态。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            anchor: 0,
            focus: 0,
            dragging: false,
        }
    }

    /// 选区锚点字节偏移。
    #[must_use]
    pub const fn anchor(&self) -> usize {
        self.anchor
    }

    /// 选区活动端字节偏移。
    #[must_use]
    pub const fn focus(&self) -> usize {
        self.focus
    }

    /// 当前是否正处于鼠标左键拖选过程。
    #[must_use]
    pub const fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// 是否存在非空文本选区。
    #[must_use]
    pub const fn has_selection(&self) -> bool {
        self.anchor != self.focus
    }

    /// 返回按升序排列的非空字节选区范围；空选区返回 `None`。
    #[must_use]
    pub fn selection_range(&self) -> Option<Range<usize>> {
        if self.anchor == self.focus {
            None
        } else {
            let start = self.anchor.min(self.focus);
            let end = self.anchor.max(self.focus);
            Some(start..end)
        }
    }

    /// 从给定完整文本中切片出当前选中的子串；若无非空选区则返回 `None`。
    #[must_use]
    pub fn selected_text<'a>(&self, text: &'a str) -> Option<&'a str> {
        let range = self.selection_range()?;
        let start = clamp_char_boundary(text, range.start);
        let end = clamp_char_boundary(text, range.end);
        (start < end).then(|| text.get(start..end)).flatten()
    }

    /// 清空选区并结束拖拽；状态变化时返回 `true`。
    pub fn clear(&mut self) -> bool {
        let changed = self.anchor != self.focus || self.dragging;
        self.anchor = self.focus;
        self.dragging = false;
        changed
    }

    /// 将当前选区扩展为整段文本；选区或拖拽标志发生变化时返回 `true`。
    pub fn select_all(&mut self, text: &str) -> bool {
        let target_anchor = 0;
        let target_focus = text.len();
        let changed = self.anchor != target_anchor || self.focus != target_focus || self.dragging;
        self.anchor = target_anchor;
        self.focus = target_focus;
        self.dragging = false;
        changed
    }

    /// 双击选词：按字符类别选中包含 `byte_idx` 的连续词元（字母数字/下划线、CJK 连续词、标点或空白）。
    pub fn select_word_at(&mut self, text: &str, byte_idx: usize) -> bool {
        if text.is_empty() {
            return self.clear();
        }
        let range = word_range_at(text, byte_idx);
        let changed = self.anchor != range.start || self.focus != range.end || self.dragging;
        self.anchor = range.start;
        self.focus = range.end;
        self.dragging = false;
        changed
    }

    /// 指针左键按下：设置选区起点（`extend == true` 时保留原锚点并按 Shift 扩展选区）并进入拖选态。
    pub fn begin_drag(&mut self, text: &str, byte_idx: usize, extend: bool) -> bool {
        let idx = clamp_char_boundary(text, byte_idx);
        let next_anchor = if extend {
            clamp_char_boundary(text, self.anchor)
        } else {
            idx
        };
        let changed = self.anchor != next_anchor || self.focus != idx || !self.dragging;
        self.anchor = next_anchor;
        self.focus = idx;
        self.dragging = true;
        changed
    }

    /// 指针拖选移动：若当前处于拖选态，更新选区活动端。
    pub fn update_drag(&mut self, text: &str, byte_idx: usize) -> bool {
        if !self.dragging {
            return false;
        }
        let idx = clamp_char_boundary(text, byte_idx);
        let changed = self.focus != idx;
        self.focus = idx;
        changed
    }

    /// 指针释放：退出拖选态但保留已选中的范围。
    pub fn end_drag(&mut self) -> bool {
        if self.dragging {
            self.dragging = false;
            true
        } else {
            false
        }
    }

    /// 当外部文本内容变化时，将锚点与活动端安全钳制到新的合法字符边界。
    pub fn clamp_to_text(&mut self, text: &str) {
        self.anchor = clamp_char_boundary(text, self.anchor);
        self.focus = clamp_char_boundary(text, self.focus);
    }
}

/// 参与划词命中与高亮计算的单个视觉文本行描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct SelectableTextLine {
    /// 本行对应完整文本中的字节范围（左闭右开）。
    pub text_range: Range<usize>,
    /// 本行在逻辑坐标系中的绘制矩形。
    pub rect: Rect,
    /// 字号（逻辑像素）。
    pub font_size: f32,
    /// 字重（`400` / `600` 等）。
    pub weight: u16,
}

impl SelectableTextLine {
    /// 构造单行文本布局描述。
    #[must_use]
    pub const fn new(text_range: Range<usize>, rect: Rect, font_size: f32, weight: u16) -> Self {
        Self {
            text_range,
            rect,
            font_size,
            weight,
        }
    }
}

/// 将任意字节偏移钳制到 `text` 中最近的合法 UTF-8 字符边界。
#[must_use]
pub fn clamp_char_boundary(text: &str, byte_idx: usize) -> usize {
    let mut idx = byte_idx.min(text.len());
    while idx > 0 && !text.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CharClass {
    Word,
    Whitespace,
    Punct,
}

fn classify_char(ch: char) -> CharClass {
    if ch.is_whitespace() {
        CharClass::Whitespace
    } else if ch.is_alphanumeric() || ch == '_' {
        CharClass::Word
    } else {
        CharClass::Punct
    }
}

/// 计算 `text` 中 `byte_idx` 所在词元的字节范围（供双击选词使用）。
#[must_use]
pub fn word_range_at(text: &str, byte_idx: usize) -> Range<usize> {
    if text.is_empty() {
        return 0..0;
    }
    let clamped = clamp_char_boundary(text, byte_idx);
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    if chars.is_empty() {
        return 0..0;
    }
    // 优先命中光标右侧字符；若光标位于文本末尾则回退至最后一个字符。
    let pos = match chars.binary_search_by_key(&clamped, |&(i, _)| i) {
        Ok(i) => i.min(chars.len() - 1),
        Err(i) => i.saturating_sub(1).min(chars.len() - 1),
    };
    let target_class = classify_char(chars[pos].1);
    let mut start_i = pos;
    while start_i > 0 && classify_char(chars[start_i - 1].1) == target_class {
        start_i -= 1;
    }
    let mut end_i = pos + 1;
    while end_i < chars.len() && classify_char(chars[end_i].1) == target_class {
        end_i += 1;
    }
    let start_byte = chars[start_i].0;
    let end_byte = if end_i < chars.len() {
        chars[end_i].0
    } else {
        text.len()
    };
    start_byte..end_byte
}

/// 按字符类别估算单字符前进宽度（ASCII 取 `0.56em`，CJK 等宽字符取 `1em`）。
///
/// 该估算是「无字体引擎」路径下折行、命中测试与高度测算的唯一口径，
/// 保证 Toast 等提示控件的可见行数与卡片高度不会互相脱节。
pub(crate) fn approx_char_advance(ch: char, font_size: f32) -> f32 {
    if ch.is_ascii() {
        (font_size * 0.56).max(6.0)
    } else {
        font_size.max(8.0)
    }
}

/// 按视觉行列表将指针坐标映射到完整文本中的最近 UTF-8 字节索引。
#[must_use]
pub fn hit_test_selectable_lines(text: &str, lines: &[SelectableTextLine], pos: Vec2) -> usize {
    if text.is_empty() || lines.is_empty() {
        return 0;
    }
    // 按垂直中心距离选择目标行。
    let line = lines
        .iter()
        .min_by(|a, b| {
            let da = if pos.y < a.rect.origin.y {
                a.rect.origin.y - pos.y
            } else if pos.y > a.rect.max().y {
                pos.y - a.rect.max().y
            } else {
                0.0
            };
            let db = if pos.y < b.rect.origin.y {
                b.rect.origin.y - pos.y
            } else if pos.y > b.rect.max().y {
                pos.y - b.rect.max().y
            } else {
                0.0
            };
            da.total_cmp(&db)
        })
        .unwrap_or(&lines[0]);

    let start = clamp_char_boundary(text, line.text_range.start);
    let end = clamp_char_boundary(text, line.text_range.end);
    if start >= end {
        return start;
    }
    let rel_x = pos.x - line.rect.origin.x;
    if rel_x <= 0.0 {
        return start;
    }

    let slice = text.get(start..end).unwrap_or("");
    let mut acc = 0.0_f32;
    for (local_idx, ch) in slice.char_indices() {
        let adv = approx_char_advance(ch, line.font_size);
        if rel_x < acc + adv * 0.5 {
            return start + local_idx;
        }
        acc += adv;
    }
    end
}

/// 为提示家族（标题 + 可选正文，按 `format_copyable_notice_text` 拼接）构建对应的视觉行列表。
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn notice_selectable_lines(
    title: &str,
    message: &str,
    title_rect: Option<Rect>,
    title_font_size: f32,
    title_weight: u16,
    message_rect: Option<Rect>,
    message_font_size: f32,
    message_weight: u16,
) -> Vec<SelectableTextLine> {
    let mut lines = Vec::with_capacity(2);
    match (!title.is_empty(), !message.is_empty()) {
        (true, true) => {
            if let Some(tr) = title_rect {
                lines.push(SelectableTextLine::new(
                    0..title.len(),
                    tr,
                    title_font_size,
                    title_weight,
                ));
            }
            if let Some(mr) = message_rect {
                // `format_copyable_notice_text` 在标题与正文之间插入一个 `\n`（1 字节）。
                let msg_start = title.len() + 1;
                lines.push(SelectableTextLine::new(
                    msg_start..msg_start + message.len(),
                    mr,
                    message_font_size,
                    message_weight,
                ));
            }
        }
        (true, false) => {
            if let Some(tr) = title_rect {
                lines.push(SelectableTextLine::new(
                    0..title.len(),
                    tr,
                    title_font_size,
                    title_weight,
                ));
            }
        }
        (false, true) => {
            if let Some(mr) = message_rect {
                lines.push(SelectableTextLine::new(
                    0..message.len(),
                    mr,
                    message_font_size,
                    message_weight,
                ));
            }
        }
        (false, false) => {}
    }
    lines
}

/// 基于 [`TextCtx::measure_line`] 计算选区在各视觉行上的高亮矩形列表。
pub fn selection_line_rects(
    text: &str,
    lines: &[SelectableTextLine],
    range: Range<usize>,
    text_ctx: &mut TextCtx<'_>,
) -> Vec<Rect> {
    if text.is_empty() || range.start >= range.end {
        return Vec::new();
    }
    let sel_start = clamp_char_boundary(text, range.start);
    let sel_end = clamp_char_boundary(text, range.end);
    if sel_start >= sel_end {
        return Vec::new();
    }

    let mut rects = Vec::new();
    for line in lines {
        let line_start = clamp_char_boundary(text, line.text_range.start);
        let line_end = clamp_char_boundary(text, line.text_range.end);
        let overlap_start = sel_start.max(line_start);
        let overlap_end = sel_end.min(line_end);
        if overlap_start >= overlap_end {
            continue;
        }
        let prefix = text.get(line_start..overlap_start).unwrap_or("");
        let selected = text.get(overlap_start..overlap_end).unwrap_or("");
        let start_dx = if prefix.is_empty() {
            0.0
        } else {
            text_ctx.measure_line(prefix, line.font_size, line.weight).x
        };
        let sel_w = text_ctx
            .measure_line(selected, line.font_size, line.weight)
            .x;
        let x0 = (line.rect.origin.x + start_dx).min(line.rect.max().x);
        let x1 = (x0 + sel_w.max(2.0)).min(line.rect.max().x);
        let w = (x1 - x0).max(2.0);
        let h = line.rect.height().max(line.font_size * 1.2);
        rects.push(Rect::new(x0, line.rect.origin.y, w, h));
    }
    rects
}

/// 复用 [`unbound_text::selection::merge_line_rects`] 将逐行选区矩形合成为连续圆角高亮图元。
#[must_use]
pub fn build_selection_highlights(
    rects: &[Rect],
    radius: f32,
    color: Token,
    z: u16,
    opacity: f32,
) -> Vec<GpuPrimitiveInstance> {
    if rects.is_empty() {
        return Vec::new();
    }
    let slots = merge_line_rects(rects, radius.max(0.0));
    let clamped_opacity = opacity.clamp(0.0, 1.0);
    slots
        .into_iter()
        .map(|slot| {
            let mut prim = instance(
                slot.rect,
                slot.radii,
                color,
                Token::NONE,
                0.0,
                0.0,
                PrimType::RoundedRect,
                SubElement::Background,
                z,
            );
            if clamped_opacity < 1.0 {
                prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, clamped_opacity);
            }
            prim
        })
        .collect()
}

/// 将选区高亮图元插入到输出图元流中首个字形图元之前，确保高亮位于卡片底板之上、文字字形之下。
pub fn inject_selection_highlights(
    output: &mut WidgetOutput,
    highlights: Vec<GpuPrimitiveInstance>,
) {
    if highlights.is_empty() {
        return;
    }
    let glyph_pos = output
        .primitives
        .iter()
        .position(|p| p.prim_type() == PrimType::Glyph)
        .unwrap_or(output.primitives.len());
    output.primitives.splice(glyph_pos..glyph_pos, highlights);
}

/// 为提示家族共享执行的划词交互规约器（拖选、双击选词、三击全选、`Ctrl+C`、`Ctrl+A`、`Escape`）。
pub(crate) fn reduce_notice_selection(
    state: &mut NoticeCopyState,
    full_text: &str,
    lines: &[SelectableTextLine],
    content_rect: Rect,
    event: &WidgetInputEvent,
) -> bool {
    state.selection_mut().clamp_to_text(full_text);
    match event {
        WidgetInputEvent::PointerDown {
            pos,
            click_count,
            shift,
            ..
        } => {
            if !content_rect.contains_point(*pos) {
                return false;
            }
            if *click_count >= 3 {
                state.select_all(full_text)
            } else if *click_count == 2 {
                let idx = hit_test_selectable_lines(full_text, lines, *pos);
                state.selection_mut().select_word_at(full_text, idx)
            } else {
                let idx = hit_test_selectable_lines(full_text, lines, *pos);
                state.selection_mut().begin_drag(full_text, idx, *shift)
            }
        }
        WidgetInputEvent::PointerDrag { pos } => {
            if !state.selection().is_dragging() {
                return false;
            }
            let idx = hit_test_selectable_lines(full_text, lines, *pos);
            state.selection_mut().update_drag(full_text, idx)
        }
        WidgetInputEvent::PointerUp { .. } | WidgetInputEvent::PointerCancel => {
            state.selection_mut().end_drag()
        }
        WidgetInputEvent::Command { id, .. } => match id.as_str() {
            unbound_input::commands::builtin_commands::TEXT_SELECT_ALL => {
                state.select_all(full_text)
            }
            unbound_input::commands::builtin_commands::TEXT_COPY => {
                state.queue_copy_selection(full_text).is_some()
            }
            _ => false,
        },
        WidgetInputEvent::KeyDown(chord) => match chord.key {
            KeyName::Named("Escape") => state.clear_selection(),
            _ => false,
        },
        _ => false,
    }
}

/// 可选只读文本控件（[`SelectableTextDesc`]）的运行时状态机。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SelectableTextState {
    text: String,
    selection: ReadOnlyTextSelection,
    pending_clipboard_copy: Option<String>,
}

impl SelectableTextState {
    /// 创建绑定初始文本的只读选区状态。
    #[must_use]
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            selection: ReadOnlyTextSelection::new(),
            pending_clipboard_copy: None,
        }
    }

    /// 当前同步的完整文本内容。
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// 同步外部文本内容并安全钳制既有选区边界。
    pub fn sync_text(&mut self, text: &str) {
        if self.text != text {
            self.text.clear();
            self.text.push_str(text);
            self.selection.clamp_to_text(&self.text);
        }
    }

    /// 访问底层 [`ReadOnlyTextSelection`] 状态机。
    #[must_use]
    pub const fn selection(&self) -> &ReadOnlyTextSelection {
        &self.selection
    }

    /// 可变访问底层 [`ReadOnlyTextSelection`] 状态机。
    pub fn selection_mut(&mut self) -> &mut ReadOnlyTextSelection {
        &mut self.selection
    }

    /// 当前是否存在非空选区。
    #[must_use]
    pub const fn has_selection(&self) -> bool {
        self.selection.has_selection()
    }

    /// 返回当前选中的文本切片；若无非空选区返回 `None`。
    #[must_use]
    pub fn selected_text(&self) -> Option<&str> {
        self.selection.selected_text(&self.text)
    }

    /// 选中全部文本。
    pub fn select_all(&mut self) -> bool {
        self.selection.select_all(&self.text)
    }

    /// 清空当前选区。
    pub fn clear_selection(&mut self) -> bool {
        self.selection.clear()
    }

    /// 将当前非空选区文本排入剪贴板写入队列；无选区时返回 `None`。
    pub fn queue_copy_selection(&mut self) -> Option<String> {
        let selected = self.selected_text()?.to_owned();
        self.pending_clipboard_copy = Some(selected.clone());
        Some(selected)
    }

    /// 优先将当前选区排入剪贴板队列；无选区时回退复制整段非空文本。
    pub fn queue_copy_selection_or_all(&mut self) -> Option<String> {
        let payload = if let Some(selected) = self.selected_text() {
            selected.to_owned()
        } else if !self.text.is_empty() {
            self.text.clone()
        } else {
            return None;
        };
        self.pending_clipboard_copy = Some(payload.clone());
        Some(payload)
    }

    /// 取出待写入系统剪贴板的挂起复制文本（由应用运行时消费）。
    pub fn take_pending_clipboard_copy(&mut self) -> Option<String> {
        self.pending_clipboard_copy.take()
    }
}

/// 通用轻量只读可选文本描述符，供外部自定义通知卡片（悬浮通知卡、任务通知卡等）直接复用。
#[derive(Clone, Debug, PartialEq)]
pub struct SelectableTextDesc {
    /// 控件边界矩形（为 [`Rect::ZERO`] 时由流式布局依据文本尺寸自动测量）。
    pub rect: Rect,
    /// 待展示并支持划词选中的只读文本（支持 `\n` 显式多行）。
    pub text: String,
    /// 字号（逻辑像素，默认 `13.0`）。
    pub font_size: f32,
    /// 字重（默认 `400`）。
    pub weight: u16,
    /// 文本前景色令牌（默认 [`Token::TEXT_PRIMARY`]）。
    pub color: Token,
    /// 选区高亮填充色令牌（默认 [`Token::SELECTION`]）。
    pub selection_color: Token,
    /// 选区高亮圆角半径（默认 [`SELECTABLE_TEXT_HIGHLIGHT_RADIUS`]）。
    pub selection_radius: f32,
    /// 自定义行高（`<= 0.0` 时自动取 `font_size * 1.4`）。
    pub line_height: f32,
    /// 水平对齐方式（默认左对齐）。
    pub align_x: AlignX,
    /// 垂直对齐方式（默认顶部对齐）。
    pub align_y: AlignY,
    /// 绘制层深度（默认 [`CONTROL_LAYER`]）。
    pub z: u16,
    /// 可选无障碍标签（缺省回退为 `text`）。
    pub label: Option<String>,
}

impl SelectableTextDesc {
    /// 创建带显式矩形的只读可选文本描述符。
    #[must_use]
    pub fn new(rect: Rect, text: impl Into<String>) -> Self {
        Self {
            rect,
            text: text.into(),
            font_size: 13.0,
            weight: 400,
            color: Token::TEXT_PRIMARY,
            selection_color: Token::SELECTION,
            selection_radius: SELECTABLE_TEXT_HIGHLIGHT_RADIUS,
            line_height: 0.0,
            align_x: AlignX::Left,
            align_y: AlignY::Top,
            z: u16::from(CONTROL_LAYER.as_u8()),
            label: None,
        }
    }

    /// 创建用于自动流式布局的只读可选文本描述符（`rect = Rect::ZERO`）。
    #[must_use]
    pub fn text(text: impl Into<String>) -> Self {
        Self::new(Rect::ZERO, text)
    }

    /// 设置字号（逻辑像素）。
    #[must_use]
    pub const fn font_size(mut self, font_size: f32) -> Self {
        self.font_size = font_size;
        self
    }

    /// 设置字重（如 `400` / `600`）。
    #[must_use]
    pub const fn weight(mut self, weight: u16) -> Self {
        self.weight = weight;
        self
    }

    /// 设置文本前景色令牌。
    #[must_use]
    pub const fn color(mut self, color: Token) -> Self {
        self.color = color;
        self
    }

    /// 设置选区高亮填充色令牌。
    #[must_use]
    pub const fn selection_color(mut self, color: Token) -> Self {
        self.selection_color = color;
        self
    }

    /// 设置选区高亮圆角半径。
    #[must_use]
    pub const fn selection_radius(mut self, radius: f32) -> Self {
        self.selection_radius = radius;
        self
    }

    /// 设置自定义行高（逻辑像素）。
    #[must_use]
    pub const fn line_height(mut self, line_height: f32) -> Self {
        self.line_height = line_height;
        self
    }

    /// 设置水平与垂直对齐方式。
    #[must_use]
    pub const fn align(mut self, align_x: AlignX, align_y: AlignY) -> Self {
        self.align_x = align_x;
        self.align_y = align_y;
        self
    }

    /// 设置绘制层深度。
    #[must_use]
    pub const fn z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    /// 设置无障碍标签。
    #[must_use]
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// 返回实际生效的行高（逻辑像素）。
    #[must_use]
    pub fn effective_line_height(&self) -> f32 {
        if self.line_height > 0.0 {
            self.line_height
        } else {
            (self.font_size * 1.4).max(16.0)
        }
    }

    /// 将 `self.text` 按 `\n` 拆分为视觉行并计算各行在 `rect` 内的布局矩形。
    #[must_use]
    pub fn layout_lines(&self, rect: Rect) -> Vec<SelectableTextLine> {
        if self.text.is_empty() {
            return Vec::new();
        }
        let mut raw_ranges = Vec::new();
        let mut start = 0usize;
        for (idx, ch) in self.text.char_indices() {
            if ch == '\n' {
                raw_ranges.push(start..idx);
                start = idx + 1;
            }
        }
        raw_ranges.push(start..self.text.len());

        let line_h = self.effective_line_height();
        let total_h = line_h * raw_ranges.len() as f32;
        let base_y = match self.align_y {
            AlignY::Top => rect.origin.y,
            AlignY::Middle => rect.origin.y + ((rect.height() - total_h) * 0.5).max(0.0),
            AlignY::Bottom => rect.origin.y + (rect.height() - total_h).max(0.0),
        };

        raw_ranges
            .into_iter()
            .enumerate()
            .map(|(idx, range)| {
                let line_rect = Rect::new(
                    rect.origin.x,
                    base_y + idx as f32 * line_h,
                    rect.width().max(0.0),
                    line_h,
                );
                SelectableTextLine::new(range, line_rect, self.font_size, self.weight)
            })
            .collect()
    }
}

/// 使用调用方预塑形字形与选区高亮矩形发射通用只读可选文本图元（供目录/低阶渲染路径复用）。
#[must_use]
pub fn emit_selectable_text(
    node: u64,
    desc: &SelectableTextDesc,
    control: ControlState,
    glyphs: &[unbound_text::GlyphQuad],
    highlight_rects: &[Rect],
) -> WidgetOutput {
    let mut primitives = build_selection_highlights(
        highlight_rects,
        desc.selection_radius,
        desc.selection_color,
        desc.z,
        1.0,
    );
    let mut payloads: Vec<GpuPayload> = Vec::with_capacity(glyphs.len());
    let text_color = if control.disabled {
        Token::TEXT_DISABLED
    } else {
        desc.color
    };
    let glyph_z = desc.z.saturating_add(1);
    emit_glyphs(glyphs, text_color, glyph_z, &mut primitives, &mut payloads);

    let hit = Some(
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect).with_cursor(
            if control.disabled {
                CursorKind::Default
            } else {
                CursorKind::Text
            },
        ),
    );
    let a11y_label = desc
        .label
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(&desc.text);
    let a11y = A11yNode::new(Role::Label, a11y_label, desc.rect).disabled(control.disabled);

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !control.disabled,
        ..WidgetOutput::default()
    };
    if out.focusable {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_shortcut_context(unbound_input::commands::builtin_contexts::TEXT_INPUT),
        );
    }
    out
}

/// 发射通用只读可选文本图元（合并圆角选区高亮 + 文本字形 + 文本光标命中区）。
#[must_use]
pub fn render_selectable_text(
    node: u64,
    desc: &SelectableTextDesc,
    state: &SelectableTextState,
    control: ControlState,
    text_ctx: &mut TextCtx<'_>,
) -> WidgetOutput {
    let lines = desc.layout_lines(desc.rect);
    let mut primitives = Vec::new();
    let mut payloads: Vec<GpuPayload> = Vec::new();

    if let Some(range) = state.selection().selection_range() {
        let rects = selection_line_rects(&desc.text, &lines, range, text_ctx);
        let highlights = build_selection_highlights(
            &rects,
            desc.selection_radius,
            desc.selection_color,
            desc.z,
            1.0,
        );
        primitives.extend(highlights);
    }

    let text_color = if control.disabled {
        Token::TEXT_DISABLED
    } else {
        desc.color
    };
    let glyph_z = desc.z.saturating_add(1);
    for line in &lines {
        let slice = desc.text.get(line.text_range.clone()).unwrap_or("");
        if slice.is_empty() {
            continue;
        }
        let quads = text_ctx.shape_line(
            slice,
            line.rect,
            line.font_size,
            line.weight,
            desc.align_x,
            AlignY::Middle,
        );
        emit_glyphs(&quads, text_color, glyph_z, &mut primitives, &mut payloads);
    }

    let hit = Some(
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect).with_cursor(
            if control.disabled {
                CursorKind::Default
            } else {
                CursorKind::Text
            },
        ),
    );
    let a11y_label = desc
        .label
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(&desc.text);
    let a11y = A11yNode::new(Role::Label, a11y_label, desc.rect).disabled(control.disabled);

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !control.disabled,
        ..WidgetOutput::default()
    };
    if out.focusable {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_shortcut_context(unbound_input::commands::builtin_contexts::TEXT_INPUT),
        );
    }
    out
}

impl UiWidget for SelectableTextDesc {
    type State = SelectableTextState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::TextInput { ime_allowed: false };

    fn claims_pointer_drag(&self) -> bool {
        true
    }

    fn initial_state(&self) -> Self::State {
        SelectableTextState::new(self.text.clone())
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let line_h = self.effective_line_height();
        if self.text.is_empty() {
            return Vec2::new(self.rect.width(), self.rect.height().max(line_h));
        }
        let mut max_w = 0.0_f32;
        let mut line_count = 0usize;
        for segment in self.text.split('\n') {
            line_count += 1;
            let measured = text_ctx.measure_line(segment, self.font_size, self.weight);
            max_w = max_w.max(measured.x);
        }
        Vec2::new(
            max_w.max(self.rect.width()),
            (line_h * line_count as f32).max(self.rect.height()),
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
            state.sync_text(&self.text);
            let lines = self.layout_lines(rect);
            match event {
                WidgetInputEvent::PointerDown {
                    pos,
                    click_count,
                    shift,
                    ..
                } => {
                    if !rect.contains_point(*pos) {
                        return WidgetReduceOutcome::from_consumed(state.clear_selection());
                    }
                    if *click_count >= 3 {
                        state.select_all()
                    } else if *click_count == 2 {
                        let idx = hit_test_selectable_lines(&self.text, &lines, *pos);
                        state.selection_mut().select_word_at(&self.text, idx)
                    } else {
                        let idx = hit_test_selectable_lines(&self.text, &lines, *pos);
                        state.selection_mut().begin_drag(&self.text, idx, *shift)
                    }
                }
                WidgetInputEvent::PointerDrag { pos } => {
                    if !state.selection().is_dragging() {
                        return WidgetReduceOutcome::ignored();
                    }
                    let idx = hit_test_selectable_lines(&self.text, &lines, *pos);
                    state.selection_mut().update_drag(&self.text, idx)
                }
                WidgetInputEvent::PointerUp { .. } | WidgetInputEvent::PointerCancel => {
                    state.selection_mut().end_drag()
                }
                WidgetInputEvent::Command { id, .. } => match id.as_str() {
                    unbound_input::commands::builtin_commands::TEXT_SELECT_ALL => {
                        state.select_all()
                    }
                    unbound_input::commands::builtin_commands::TEXT_COPY => {
                        if let Some(copied) = state.queue_copy_selection() {
                            return WidgetReduceOutcome::with_intent(
                                crate::ergonomics::WidgetIntent::ClipboardCopy(copied),
                            );
                        }
                        false
                    }
                    _ => false,
                },
                WidgetInputEvent::KeyDown(chord) => match chord.key {
                    KeyName::Named("Escape") => state.clear_selection(),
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
        render_selectable_text(node, &desc, state, control, text_ctx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_selection_extracts_expected_substring() {
        let text = "Build succeeded in 420ms";
        let mut sel = ReadOnlyTextSelection::new();
        assert!(!sel.has_selection());
        assert!(sel.begin_drag(text, 6, false));
        assert!(sel.is_dragging());
        assert!(sel.update_drag(text, 15));
        assert!(sel.end_drag());
        assert!(!sel.is_dragging());
        assert_eq!(sel.selected_text(text), Some("succeeded"));
    }

    #[test]
    fn double_click_selects_word_and_triple_click_selects_all() {
        let rect = Rect::new(0.0, 0.0, 320.0, 48.0);
        let desc = SelectableTextDesc::new(rect, "alpha beta_two\ngamma delta");
        let mut state = desc.initial_state();
        let lines = desc.layout_lines(rect);
        assert_eq!(lines.len(), 2);

        // 双击第一行第二个词 `beta_two` 中部。
        let click_x = 8.0 * (desc.font_size * 0.56).max(6.0);
        let click_y = lines[0].rect.center().y;
        assert!(
            desc.reduce(
                &mut state,
                rect,
                &WidgetInputEvent::PointerDown {
                    button: unbound_input::PointerButton::Left,
                    pos: Vec2::new(click_x, click_y),
                    click_count: 2,
                    shift: false,
                },
                &crate::WidgetReduceCtx::default()
            )
            .is_consumed()
        );
        assert_eq!(state.selected_text(), Some("beta_two"));

        // 三击全选跨行完整文本。
        assert!(
            desc.reduce(
                &mut state,
                rect,
                &WidgetInputEvent::PointerDown {
                    button: unbound_input::PointerButton::Left,
                    pos: Vec2::new(click_x, click_y),
                    click_count: 3,
                    shift: false,
                },
                &crate::WidgetReduceCtx::default()
            )
            .is_consumed()
        );
        assert_eq!(state.selected_text(), Some("alpha beta_two\ngamma delta"));
    }

    #[test]
    fn ctrl_a_and_ctrl_c_queue_selected_clipboard_text() {
        let rect = Rect::new(0.0, 0.0, 260.0, 24.0);
        let desc = SelectableTextDesc::new(rect, "Sync complete");
        let mut state = desc.initial_state();

        let cmd_select_all = WidgetInputEvent::Command {
            id: unbound_input::CommandId::new(
                unbound_input::commands::builtin_commands::TEXT_SELECT_ALL,
            ),
            phase: unbound_input::TriggerPhase::Press,
        };
        assert!(
            desc.reduce(
                &mut state,
                rect,
                &cmd_select_all,
                &crate::WidgetReduceCtx::default()
            )
            .is_consumed()
        );
        assert_eq!(state.selected_text(), Some("Sync complete"));

        let cmd_copy = WidgetInputEvent::Command {
            id: unbound_input::CommandId::new(unbound_input::commands::builtin_commands::TEXT_COPY),
            phase: unbound_input::TriggerPhase::Press,
        };
        assert!(
            desc.reduce(
                &mut state,
                rect,
                &cmd_copy,
                &crate::WidgetReduceCtx::default()
            )
            .is_consumed()
        );
        assert_eq!(
            state.take_pending_clipboard_copy().as_deref(),
            Some("Sync complete")
        );
    }

    #[test]
    fn build_selection_highlights_uses_merge_line_rects_for_multiline_selection() {
        let same_span = [
            Rect::new(16.0, 10.0, 180.0, 18.0),
            Rect::new(16.0, 28.0, 180.0, 18.0),
        ];
        let merged = build_selection_highlights(&same_span, 3.0, Token::SELECTION, 10, 1.0);
        // 等宽相邻两行应由 merge_line_rects 合并为单个连续圆角高亮块。
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].prim_type(), PrimType::RoundedRect);
        assert_eq!(merged[0].size, [180.0, 36.0]);

        let ragged = [
            Rect::new(16.0, 10.0, 180.0, 18.0),
            Rect::new(16.0, 28.0, 120.0, 18.0),
        ];
        let split = build_selection_highlights(&ragged, 3.0, Token::SELECTION, 10, 1.0);
        assert_eq!(split.len(), 2);
    }

    #[test]
    fn default_selection_color_is_token_selection() {
        let desc = SelectableTextDesc::new(Rect::new(0.0, 0.0, 120.0, 24.0), "Hello");
        assert_eq!(desc.selection_color, Token::SELECTION);
        let auto = SelectableTextDesc::text("Hello");
        assert_eq!(auto.selection_color, Token::SELECTION);
    }
}
