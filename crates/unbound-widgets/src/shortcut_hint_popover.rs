//! 独立可复用的通用快捷键提示悬停弹窗组件（`ShortcutHintPopover`）。
//!
//! 严格遵循 ADR-0101 / ADR-0123 / ADR-0126 / ADR-0127：
//! * 支持独立一级弹层（[`OverlaySurface::popover`]）与嵌套二级弹层（[`OverlaySurface::nested_popover`]）双模式；
//! * 复用 [`NestedHoverPopoverState`] 零闪烁桥接走廊与 `120ms` 关闭宽限期；
//! * 底板唯一走 [`SurfaceChrome::overlay`]，圆角锁定 [`ACRYLIC_OVERLAY_RADIUS`]（`8.0 dp`），
//!   锚点定位统一经 [`place_adaptive_popup`] 自适应翻转与视口钳制（无硬编码经验高度上限）；
//! * 三段式排版：可选标题（`12px` 中粗 `Token::TEXT_PRIMARY`）→ 自动折行说明文案 `description`
//!   （`12px` 常规 `Token::TEXT_SECONDARY`）+ `1px` `Token::DIVIDER` 与 `6px` 间距 → 左文右键帽快捷键行；
//! * 同时提供 `TextCtx` 实测路径与外部 `shaper` 回调路径，避免双轨重复实现。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_anim::{EnterDelayToken, IconMotionOverride};
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};
use unbound_input::{
    CursorKind, HitRegion, KeyCapTokenIr, Shape, ShortcutBranchIr, ShortcutDisplaySpec,
    ShortcutStepIr, parse_shortcut_str,
};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::ergonomics::{AlignX, AlignY, TextCtx};
use crate::icon_renderer::IconDrawCommand;
use crate::kbd::{
    KbdSize, KbdVariant, align_glyphs_left_middle, estimate_text_width, glyphs_visual_bounds,
    is_east_asian_wide, measure_text_width_with_ctx,
};
use crate::overlay::{
    ACRYLIC_OVERLAY_RADIUS, ACRYLIC_OVERLAY_SHADOW, NestedHoverPopoverState, OverlayMotionKind,
    POPUP_GAP, Placement, TOOLTIP_VIEWPORT_MARGIN, place_adaptive_popup,
};
use crate::primitive::{glyphs as emit_glyphs, surface};
use crate::shell::icon_motion_action;
use crate::shortcut_hint::{
    OverflowPolicy, ShortcutHintDesc, emit_shortcut_hint, emit_shortcut_hint_with_shaper,
};
use crate::surface_chrome::SurfaceChrome;
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, OverlaySurface, WidgetOutput};

/// 快捷键提示悬停弹窗内边距（逻辑像素）。
pub const SHORTCUT_HINT_POPOVER_PADDING: f32 = 10.0;
/// 快捷键行高（逻辑像素）。
pub const SHORTCUT_HINT_POPOVER_ROW_HEIGHT: f32 = 28.0;
/// 可选标题栏高度（逻辑像素）。
pub const SHORTCUT_HINT_POPOVER_TITLE_HEIGHT: f32 = 22.0;
/// 标题字号（逻辑像素）。
pub const SHORTCUT_HINT_POPOVER_TITLE_FONT_SIZE: f32 = 12.0;
/// 说明文案与动作名称字号（逻辑像素）。
pub const SHORTCUT_HINT_POPOVER_BODY_FONT_SIZE: f32 = 12.0;
/// 说明文案单行折行行高（逻辑像素）。
pub const SHORTCUT_HINT_POPOVER_DESCRIPTION_LINE_HEIGHT: f32 = 17.0;
/// 说明文案下方分隔线高度（逻辑像素）。
pub const SHORTCUT_HINT_POPOVER_DIVIDER_HEIGHT: f32 = 1.0;
/// 说明文案与分隔线/快捷键行之间的垂直间距（逻辑像素）。
pub const SHORTCUT_HINT_POPOVER_DIVIDER_GAP: f32 = 6.0;
/// 快捷键行内动作名称与右侧键帽之间的最小水平间距（逻辑像素）。
pub const SHORTCUT_HINT_POPOVER_ROW_GAP: f32 = 16.0;
/// 弹窗最小宽度下限（逻辑像素）。
pub const SHORTCUT_HINT_POPOVER_MIN_WIDTH: f32 = 220.0;
/// 弹窗最大宽度上限（逻辑像素，实际受视口宽度扣减安全边距进一步钳制）。
pub const SHORTCUT_HINT_POPOVER_MAX_WIDTH: f32 = 420.0;
/// 嵌套二级弹窗海拔阴影半径（逻辑像素）。
pub const SHORTCUT_HINT_POPOVER_NESTED_SHADOW: f32 = 16.0;
/// 触发按钮图标尺寸（逻辑像素）。
pub const SHORTCUT_HINT_POPOVER_TRIGGER_ICON_SIZE: f32 = 16.0;
/// 触发按钮悬停底板圆角半径（逻辑像素）。
pub const SHORTCUT_HINT_POPOVER_TRIGGER_RADIUS: f32 = 4.0;

/// 快捷键提示弹窗状态机（直接复用 [`NestedHoverPopoverState`] 零闪烁桥接走廊与 `120ms` 宽限期）。
pub type ShortcutHintPopoverState = NestedHoverPopoverState;

/// 快捷键提示弹窗中的单条快捷键说明项。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutHintItem {
    /// 左侧动作名称。
    pub label: String,
    /// 组合键字符串表示（如 `"Ctrl+L"`、`"Up / Down"`）。
    pub chord: String,
    /// 可选拆解后的键帽标签序列；为空时自动按 `'+'` 拆分 `chord`。
    pub keys: Vec<String>,
}

impl ShortcutHintItem {
    /// 创建单条快捷键说明项，并自动按 `'+'` 拆分 `chord` 为键帽序列。
    #[must_use]
    pub fn new(label: impl Into<String>, chord: impl Into<String>) -> Self {
        let chord = chord.into();
        let keys = split_chord_keys(&chord);
        Self {
            label: label.into(),
            chord,
            keys,
        }
    }

    /// 显式覆写键帽标签序列。
    #[must_use]
    pub fn with_keys(mut self, keys: Vec<String>) -> Self {
        self.keys = keys;
        self
    }

    /// 返回用于渲染键帽的有效键名列表。
    #[must_use]
    pub fn resolved_keys(&self) -> Vec<String> {
        if !self.keys.is_empty() {
            return self.keys.clone();
        }
        split_chord_keys(&self.chord)
    }

    /// 解析为统一 [`ShortcutDisplaySpec`]（优先解析 `chord`，失败时回退按 `resolved_keys()` 组装）。
    #[must_use]
    pub fn display_spec(&self) -> Option<ShortcutDisplaySpec> {
        if !self.chord.trim().is_empty()
            && let Ok(spec) = parse_shortcut_str(&self.chord)
            && !spec.is_empty()
        {
            return Some(spec);
        }
        let keys = self.resolved_keys();
        if keys.is_empty() {
            return None;
        }
        let joined = keys.join("+");
        if let Ok(spec) = parse_shortcut_str(&joined)
            && !spec.is_empty()
        {
            return Some(spec);
        }
        let tokens: Vec<KeyCapTokenIr> = keys
            .into_iter()
            .filter_map(|k| {
                let trimmed = k.trim();
                (!trimmed.is_empty()).then(|| KeyCapTokenIr::Keyboard(trimmed.to_owned()))
            })
            .collect();
        if tokens.is_empty() {
            return None;
        }
        Some(ShortcutDisplaySpec::from_branches(
            vec![ShortcutBranchIr {
                steps: vec![ShortcutStepIr { tokens }],
            }],
            None,
        ))
    }
}

fn split_chord_keys(chord: &str) -> Vec<String> {
    let parts: Vec<String> = chord
        .split('+')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect();
    if parts.is_empty() && !chord.trim().is_empty() {
        vec![chord.trim().to_owned()]
    } else {
        parts
    }
}

/// 通用快捷键提示悬停弹窗描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct ShortcutHintPopoverDesc {
    /// 触发图标按钮在逻辑坐标系中的锚点矩形。
    pub trigger_rect: Rect,
    /// 当前窗口视口矩形（用于防溢出翻转与钳制）。
    pub viewport_rect: Rect,
    /// 可选顶部标题（`12px` 中粗、`Token::TEXT_PRIMARY`）。
    pub title: Option<String>,
    /// 可选说明文案（`12px` 常规、`Token::TEXT_SECONDARY`，按弹窗内宽自动折行）。
    pub description: Option<String>,
    /// 快捷键说明条目列表。
    pub items: Vec<ShortcutHintItem>,
    /// 首选弹出方位（默认 [`Placement::TopEnd`]）。
    pub placement: Placement,
    /// 键帽尺寸档位（默认 [`KbdSize::Xs`]）。
    pub kbd_size: KbdSize,
    /// 键帽视觉变体（默认 [`KbdVariant::Plain`]）。
    pub kbd_variant: KbdVariant,
    /// 触发按钮图标（默认 [`FluentIcon::Keyboard`]）。
    pub trigger_icon: FluentIcon,
    /// 是否作为嵌套二级浮层发射（`false` 走 [`OverlaySurface::popover`]，`true` 走 [`OverlaySurface::nested_popover`]）。
    pub nested: bool,
    /// 触发按钮与弹窗的无障碍名称。
    pub accessible_name: String,
}

impl ShortcutHintPopoverDesc {
    /// 创建默认配置的通用快捷键提示悬停弹窗描述符。
    #[must_use]
    pub fn new(trigger_rect: Rect, viewport_rect: Rect) -> Self {
        Self {
            trigger_rect,
            viewport_rect,
            title: None,
            description: None,
            items: Vec::new(),
            placement: Placement::TopEnd,
            kbd_size: KbdSize::Xs,
            kbd_variant: KbdVariant::Plain,
            trigger_icon: FluentIcon::Keyboard,
            nested: false,
            accessible_name: "Keyboard shortcuts".to_owned(),
        }
    }

    /// 设置弹窗顶部可选标题。
    #[must_use]
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// 设置弹窗顶部可选标题（`Option` 形式）。
    #[must_use]
    pub fn with_title_opt(mut self, title: Option<String>) -> Self {
        self.title = title;
        self
    }

    /// 设置弹窗说明文案（自动折行展示于标题与快捷键行之间）。
    #[must_use]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// 设置弹窗说明文案（`Option` 形式）。
    #[must_use]
    pub fn with_description_opt(mut self, description: Option<String>) -> Self {
        self.description = description;
        self
    }

    /// 设置快捷键说明条目列表。
    #[must_use]
    pub fn with_items(mut self, items: Vec<ShortcutHintItem>) -> Self {
        self.items = items;
        self
    }

    /// 设置首选弹出方位。
    #[must_use]
    pub const fn with_placement(mut self, placement: Placement) -> Self {
        self.placement = placement;
        self
    }

    /// 设置键帽尺寸档位。
    #[must_use]
    pub const fn with_kbd_size(mut self, size: KbdSize) -> Self {
        self.kbd_size = size;
        self
    }

    /// 设置键帽视觉变体。
    #[must_use]
    pub const fn with_kbd_variant(mut self, variant: KbdVariant) -> Self {
        self.kbd_variant = variant;
        self
    }

    /// 设置触发按钮图标。
    #[must_use]
    pub const fn with_trigger_icon(mut self, icon: FluentIcon) -> Self {
        self.trigger_icon = icon;
        self
    }

    /// 设置是否以嵌套二级浮层模式发射。
    #[must_use]
    pub const fn with_nested(mut self, nested: bool) -> Self {
        self.nested = nested;
        self
    }

    /// 设置触发按钮与弹窗的无障碍名称。
    #[must_use]
    pub fn with_accessible_name(mut self, name: impl Into<String>) -> Self {
        self.accessible_name = name.into();
        self
    }

    /// 判断当前弹窗是否存在任何可展示内容。
    #[must_use]
    pub fn has_content(&self) -> bool {
        !self.items.is_empty()
            || self.title.as_deref().is_some_and(|s| !s.trim().is_empty())
            || self
                .description
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
    }
}

/// 单条快捷键行的确定性几何布局。
#[derive(Clone, Debug, PartialEq)]
pub struct ShortcutHintPopoverRowLayout {
    /// 整行内容区域。
    pub row_rect: Rect,
    /// 左侧动作名称安全区域（保证与右侧键帽留出最小间距、绝不重叠）。
    pub label_rect: Rect,
    /// 右侧快捷键提示矩形。
    pub hint_rect: Rect,
    /// 实测（或估算）的快捷键提示宽度。
    pub hint_width: f32,
}

/// 快捷键提示悬停弹窗的确定性三段式几何布局结果。
#[derive(Clone, Debug, PartialEq)]
pub struct ShortcutHintPopoverLayout {
    /// 经 [`place_adaptive_popup`] 定位与钳制后的弹窗外框矩形。
    pub popover_rect: Rect,
    /// 最终生效的弹出方位。
    pub chosen_placement: Placement,
    /// 弹窗内部可用内容宽度（`popover_rect.width() - padding * 2`）。
    pub inner_width: f32,
    /// 可选标题矩形。
    pub title_rect: Option<Rect>,
    /// 按弹窗内宽自动折行后的说明文案行序列。
    pub description_lines: Vec<String>,
    /// 可选说明文案整体包围矩形。
    pub description_rect: Option<Rect>,
    /// 说明文案与快捷键列表之间的 `1px` 分隔线矩形。
    pub divider_rect: Option<Rect>,
    /// 逐行快捷键布局结果。
    pub rows: Vec<ShortcutHintPopoverRowLayout>,
}

impl ShortcutHintPopoverLayout {
    fn empty(placement: Placement) -> Self {
        Self {
            popover_rect: Rect::ZERO,
            chosen_placement: placement,
            inner_width: 0.0,
            title_rect: None,
            description_lines: Vec::new(),
            description_rect: None,
            divider_rect: None,
            rows: Vec::new(),
        }
    }
}

/// 生成独立 `ShortcutHintPopover` 浮层唯一键。
#[must_use]
pub const fn shortcut_hint_popover_overlay_key(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5348_5001
}

/// 无 `TextCtx` 时的 CJK-aware 回退测宽估算器。
#[must_use]
pub(crate) fn estimate_popover_text_width(text: &str, font_size: f32) -> f32 {
    estimate_text_width(text, font_size * 0.58, font_size * 1.02)
}

/// 按 `max_width` 与测宽回调将说明文案安全折行（支持显式换行、CJK 单字断点与英文单词边界断点，无字节切片）。
fn wrap_text_lines<M: FnMut(&str, f32, u16) -> f32>(
    text: &str,
    max_width: f32,
    font_size: f32,
    weight: u16,
    measure: &mut M,
) -> Vec<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let effective_max = max_width.max(font_size);
    let mut lines = Vec::new();

    for paragraph in trimmed.split('\n') {
        let para = paragraph.trim_end();
        if para.is_empty() {
            continue;
        }
        if measure(para, font_size, weight) <= effective_max {
            lines.push(para.to_owned());
            continue;
        }

        let tokens = tokenize_for_wrap(para);
        let mut current = String::new();
        for token in tokens {
            if current.is_empty() {
                let token_trimmed = token.trim_start();
                if token_trimmed.is_empty() {
                    continue;
                }
                if measure(token_trimmed, font_size, weight) <= effective_max {
                    current.push_str(token_trimmed);
                } else {
                    push_char_wrapped_token(
                        token_trimmed,
                        effective_max,
                        font_size,
                        weight,
                        measure,
                        &mut current,
                        &mut lines,
                    );
                }
                continue;
            }

            let mut candidate = String::with_capacity(current.len() + token.len());
            candidate.push_str(&current);
            candidate.push_str(&token);
            if measure(&candidate, font_size, weight) <= effective_max {
                current = candidate;
                continue;
            }

            let flushed = current.trim_end().to_owned();
            if !flushed.is_empty() {
                lines.push(flushed);
            }
            current.clear();

            let token_trimmed = token.trim_start();
            if token_trimmed.is_empty() {
                continue;
            }
            if measure(token_trimmed, font_size, weight) <= effective_max {
                current.push_str(token_trimmed);
            } else {
                push_char_wrapped_token(
                    token_trimmed,
                    effective_max,
                    font_size,
                    weight,
                    measure,
                    &mut current,
                    &mut lines,
                );
            }
        }
        let flushed = current.trim_end().to_owned();
        if !flushed.is_empty() {
            lines.push(flushed);
        }
    }

    lines
}

fn tokenize_for_wrap(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut ascii_word = String::new();
    for ch in text.chars() {
        if is_east_asian_wide(ch) || ch.is_whitespace() {
            if !ascii_word.is_empty() {
                tokens.push(std::mem::take(&mut ascii_word));
            }
            tokens.push(ch.to_string());
        } else {
            ascii_word.push(ch);
        }
    }
    if !ascii_word.is_empty() {
        tokens.push(ascii_word);
    }
    tokens
}

fn push_char_wrapped_token<M: FnMut(&str, f32, u16) -> f32>(
    token: &str,
    max_width: f32,
    font_size: f32,
    weight: u16,
    measure: &mut M,
    current: &mut String,
    lines: &mut Vec<String>,
) {
    for ch in token.chars() {
        if current.is_empty() {
            current.push(ch);
            continue;
        }
        let mut candidate = current.clone();
        candidate.push(ch);
        if measure(&candidate, font_size, weight) <= max_width {
            current.push(ch);
        } else {
            lines.push(std::mem::take(current));
            current.push(ch);
        }
    }
}

/// 按 `max_width` 安全截断单行文本并附加省略号（UTF-8 字符边界安全，用于极窄视口下防止标签与键帽重叠）。
pub(crate) fn ellipsize_text_with_measurer<M: FnMut(&str, f32, u16) -> f32>(
    text: &str,
    max_width: f32,
    font_size: f32,
    weight: u16,
    measure: &mut M,
) -> String {
    if text.is_empty() || !max_width.is_finite() || max_width <= 0.0 {
        return String::new();
    }
    if measure(text, font_size, weight) <= max_width {
        return text.to_owned();
    }
    if measure("…", font_size, weight) > max_width {
        return String::new();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut low = 0usize;
    let mut high = chars.len();
    while low < high {
        let mid = (low + high).div_ceil(2);
        let mut candidate: String = chars[..mid].iter().collect();
        candidate.push('…');
        if measure(&candidate, font_size, weight) <= max_width {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    let mut out: String = chars[..low].iter().collect();
    out.push('…');
    out
}

/// 计算通用快捷键提示悬停弹窗的确定性三段式布局（支持可选 [`TextCtx`] 实测或 CJK-aware 回退估算）。
#[must_use]
pub fn compute_shortcut_hint_popover_layout(
    desc: &ShortcutHintPopoverDesc,
    text_ctx: Option<&mut TextCtx<'_>>,
) -> ShortcutHintPopoverLayout {
    compute_shortcut_hint_popover_layout_inner(
        desc,
        text_ctx,
        None::<&mut fn(&str, Vec2, f32) -> Vec<GlyphQuad>>,
    )
}

/// 通过外部字形塑形回调实测字形宽度，计算通用快捷键提示悬停弹窗的确定性三段式布局。
#[must_use]
pub fn compute_shortcut_hint_popover_layout_with_shaper<F>(
    desc: &ShortcutHintPopoverDesc,
    shape: &mut F,
) -> ShortcutHintPopoverLayout
where
    F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>,
{
    compute_shortcut_hint_popover_layout_inner(desc, None, Some(shape))
}

fn measure_text_dual<F>(
    text: &str,
    font_size: f32,
    weight: u16,
    text_ctx: &mut Option<&mut TextCtx<'_>>,
    shaper: &mut Option<&mut F>,
) -> f32
where
    F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>,
{
    if text.is_empty() {
        return 0.0;
    }
    if let Some(ctx) = text_ctx.as_deref_mut() {
        return measure_text_width_with_ctx(ctx, text, font_size, weight);
    }
    if let Some(shape) = shaper.as_deref_mut() {
        let quads = shape(text, Vec2::ZERO, font_size);
        if let Some(w) = glyphs_visual_bounds(&quads)
            .map(|b| b.width())
            .filter(|&w| w > 0.0)
        {
            return w;
        }
    }
    estimate_popover_text_width(text, font_size)
}

fn measure_hint_width_dual<F>(
    item: &ShortcutHintItem,
    kbd_size: KbdSize,
    kbd_variant: KbdVariant,
    text_ctx: &mut Option<&mut TextCtx<'_>>,
    shaper: &mut Option<&mut F>,
) -> f32
where
    F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>,
{
    let Some(spec) = item.display_spec() else {
        return 0.0;
    };
    let probe = ShortcutHintDesc::from_spec(Rect::ZERO, spec)
        .with_size(kbd_size)
        .with_variant(kbd_variant);
    if let Some(ctx) = text_ctx.as_deref_mut() {
        probe.compute_layout(Some(ctx)).bounds.width()
    } else if let Some(shape) = shaper.as_deref_mut() {
        probe.compute_layout_with_shaper(shape).bounds.width()
    } else {
        probe.compute_layout(None).bounds.width()
    }
}

fn compute_shortcut_hint_popover_layout_inner<F>(
    desc: &ShortcutHintPopoverDesc,
    mut text_ctx: Option<&mut TextCtx<'_>>,
    mut shaper: Option<&mut F>,
) -> ShortcutHintPopoverLayout
where
    F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>,
{
    if desc.trigger_rect.is_empty() || !desc.has_content() {
        return ShortcutHintPopoverLayout::empty(desc.placement);
    }

    let pad = SHORTCUT_HINT_POPOVER_PADDING;
    let viewport_max_w = if desc.viewport_rect.is_empty() {
        SHORTCUT_HINT_POPOVER_MAX_WIDTH
    } else {
        (desc.viewport_rect.width() - TOOLTIP_VIEWPORT_MARGIN * 2.0)
            .clamp(0.0, SHORTCUT_HINT_POPOVER_MAX_WIDTH)
    };
    let min_w = SHORTCUT_HINT_POPOVER_MIN_WIDTH.min(viewport_max_w);

    let title_text = desc
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let title_w = title_text.map_or(0.0, |t| {
        measure_text_dual(
            t,
            SHORTCUT_HINT_POPOVER_TITLE_FONT_SIZE,
            600,
            &mut text_ctx,
            &mut shaper,
        )
    });

    let mut row_label_widths = Vec::with_capacity(desc.items.len());
    let mut row_hint_widths = Vec::with_capacity(desc.items.len());
    let mut shared_col_w = 0.0f32;
    for item in &desc.items {
        let label_w = measure_text_dual(
            &item.label,
            SHORTCUT_HINT_POPOVER_BODY_FONT_SIZE,
            400,
            &mut text_ctx,
            &mut shaper,
        );
        let hint_w = measure_hint_width_dual(
            item,
            desc.kbd_size,
            desc.kbd_variant,
            &mut text_ctx,
            &mut shaper,
        );
        row_label_widths.push(label_w);
        row_hint_widths.push(hint_w);
        shared_col_w = shared_col_w.max(hint_w);
    }
    let mut max_row_w = 0.0f32;
    for (&label_w, &hint_w) in row_label_widths.iter().zip(row_hint_widths.iter()) {
        let row_w = if hint_w > 0.0 {
            label_w + SHORTCUT_HINT_POPOVER_ROW_GAP + shared_col_w
        } else {
            label_w
        };
        max_row_w = max_row_w.max(row_w);
    }

    let desired_w = (title_w.max(max_row_w) + pad * 2.0).clamp(min_w, viewport_max_w);
    let desired_inner_w = (desired_w - pad * 2.0).max(1.0);

    let desc_text = desc
        .description
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let mut description_lines = desc_text.map_or_else(Vec::new, |text| {
        let mut measure =
            |s: &str, fs: f32, w: u16| measure_text_dual(s, fs, w, &mut text_ctx, &mut shaper);
        wrap_text_lines(
            text,
            desired_inner_w,
            SHORTCUT_HINT_POPOVER_BODY_FONT_SIZE,
            400,
            &mut measure,
        )
    });

    let compute_desired_height = |desc_line_count: usize| -> f32 {
        let mut h = pad * 2.0;
        if title_text.is_some() {
            h += SHORTCUT_HINT_POPOVER_TITLE_HEIGHT;
        }
        if desc_line_count > 0 {
            h += desc_line_count as f32 * SHORTCUT_HINT_POPOVER_DESCRIPTION_LINE_HEIGHT;
            if !desc.items.is_empty() {
                h += SHORTCUT_HINT_POPOVER_DIVIDER_GAP
                    + SHORTCUT_HINT_POPOVER_DIVIDER_HEIGHT
                    + SHORTCUT_HINT_POPOVER_DIVIDER_GAP;
            }
        }
        h += desc.items.len() as f32 * SHORTCUT_HINT_POPOVER_ROW_HEIGHT;
        h
    };

    let desired_h = compute_desired_height(description_lines.len());

    let (mut popover_rect, mut chosen_placement) = if desc.viewport_rect.is_empty() {
        (
            Rect::new(
                (desc.trigger_rect.max().x - desired_w).max(0.0),
                (desc.trigger_rect.origin.y - POPUP_GAP - desired_h).max(0.0),
                desired_w,
                desired_h,
            ),
            desc.placement,
        )
    } else {
        let min_size = Vec2::new(min_w, desired_h.min(64.0));
        let placed = place_adaptive_popup(
            desc.trigger_rect,
            Vec2::new(desired_w, desired_h),
            min_size,
            desc.viewport_rect,
            desc.placement,
            TOOLTIP_VIEWPORT_MARGIN,
        );
        (placed.rect, placed.chosen_placement)
    };

    let mut inner_width = (popover_rect.width() - pad * 2.0).max(0.0);
    if (inner_width - desired_inner_w).abs() > 0.5 && inner_width > 0.0 {
        if let Some(text) = desc_text {
            let mut measure =
                |s: &str, fs: f32, w: u16| measure_text_dual(s, fs, w, &mut text_ctx, &mut shaper);
            description_lines = wrap_text_lines(
                text,
                inner_width,
                SHORTCUT_HINT_POPOVER_BODY_FONT_SIZE,
                400,
                &mut measure,
            );
            let new_desired_h = compute_desired_height(description_lines.len());
            if (new_desired_h - desired_h).abs() > 0.5 && !desc.viewport_rect.is_empty() {
                let target_w = popover_rect.width();
                let min_size = Vec2::new(min_w.min(target_w), new_desired_h.min(64.0));
                let placed = place_adaptive_popup(
                    desc.trigger_rect,
                    Vec2::new(target_w, new_desired_h),
                    min_size,
                    desc.viewport_rect,
                    desc.placement,
                    TOOLTIP_VIEWPORT_MARGIN,
                );
                popover_rect = placed.rect;
                chosen_placement = placed.chosen_placement;
                inner_width = (popover_rect.width() - pad * 2.0).max(0.0);
            }
        }
    }

    let inner_left = popover_rect.origin.x + pad;
    let inner_right = (popover_rect.max().x - pad).max(inner_left);
    let mut cur_y = popover_rect.origin.y + pad;

    let title_rect = title_text.map(|_| {
        let r = Rect::new(
            inner_left,
            cur_y,
            inner_width,
            SHORTCUT_HINT_POPOVER_TITLE_HEIGHT,
        );
        cur_y += SHORTCUT_HINT_POPOVER_TITLE_HEIGHT;
        r
    });

    let (description_rect, divider_rect) = if !description_lines.is_empty() {
        let desc_h = description_lines.len() as f32 * SHORTCUT_HINT_POPOVER_DESCRIPTION_LINE_HEIGHT;
        let dr = Rect::new(inner_left, cur_y, inner_width, desc_h);
        cur_y += desc_h;
        let div = if !desc.items.is_empty() {
            cur_y += SHORTCUT_HINT_POPOVER_DIVIDER_GAP;
            let div_r = Rect::new(
                inner_left,
                cur_y,
                inner_width,
                SHORTCUT_HINT_POPOVER_DIVIDER_HEIGHT,
            );
            cur_y += SHORTCUT_HINT_POPOVER_DIVIDER_HEIGHT + SHORTCUT_HINT_POPOVER_DIVIDER_GAP;
            Some(div_r)
        } else {
            None
        };
        (Some(dr), div)
    } else {
        (None, None)
    };

    let hint_h = desc.kbd_size.height();
    let mut rows = Vec::with_capacity(desc.items.len());
    for (idx, _item) in desc.items.iter().enumerate() {
        let row_rect = Rect::new(
            inner_left,
            cur_y,
            (inner_right - inner_left).max(0.0),
            SHORTCUT_HINT_POPOVER_ROW_HEIGHT,
        );
        let raw_hint_w = row_hint_widths.get(idx).copied().unwrap_or(0.0);
        let max_slot_w = if row_rect.width() > SHORTCUT_HINT_POPOVER_ROW_GAP + 24.0 {
            (row_rect.width() - SHORTCUT_HINT_POPOVER_ROW_GAP - 24.0).max(0.0)
        } else {
            row_rect.width().max(0.0)
        };
        let col_w = shared_col_w.min(max_slot_w);
        let max_hint_w = if raw_hint_w > 0.0 {
            raw_hint_w.min(col_w)
        } else {
            0.0
        };
        let hint_x = if max_hint_w > 0.0 {
            (row_rect.max().x - col_w).max(row_rect.origin.x)
        } else {
            row_rect.max().x
        };
        let hint_y = row_rect.origin.y + (row_rect.height() - hint_h).max(0.0) * 0.5;
        let hint_rect = Rect::new(hint_x, hint_y, max_hint_w.max(0.0), hint_h);
        let label_w = if max_hint_w > 0.0 {
            (hint_x - SHORTCUT_HINT_POPOVER_ROW_GAP - row_rect.origin.x).max(0.0)
        } else {
            row_rect.width()
        };
        let label_rect = Rect::new(
            row_rect.origin.x,
            row_rect.origin.y,
            label_w,
            row_rect.height(),
        );
        rows.push(ShortcutHintPopoverRowLayout {
            row_rect,
            label_rect,
            hint_rect,
            hint_width: max_hint_w.max(0.0),
        });
        cur_y += SHORTCUT_HINT_POPOVER_ROW_HEIGHT;
    }

    ShortcutHintPopoverLayout {
        popover_rect,
        chosen_placement,
        inner_width,
        title_rect,
        description_lines,
        description_rect,
        divider_rect,
        rows,
    }
}

fn build_trigger_icon_command(
    trigger_key: u64,
    desc: &ShortcutHintPopoverDesc,
    state: &ShortcutHintPopoverState,
    z: u16,
) -> IconDrawCommand {
    let icon_src = IconSource::fluent(desc.trigger_icon);
    IconDrawCommand::centered(
        icon_src.clone(),
        desc.trigger_rect,
        SHORTCUT_HINT_POPOVER_TRIGGER_ICON_SIZE,
        IconRenderOptions::new(if state.open {
            Token::TEXT_PRIMARY
        } else {
            Token::TEXT_SECONDARY
        })
        .with_z(z),
    )
    .with_motion_slot(icon_motion_action(
        1,
        &icon_src,
        Some(trigger_key),
        EnterDelayToken::Micro,
        false,
        state.open,
        IconMotionOverride::Default,
    ))
}

fn build_popover_surface<F>(
    popover_key: u64,
    desc: &ShortcutHintPopoverDesc,
    layout: &ShortcutHintPopoverLayout,
    mut text_ctx: Option<&mut TextCtx<'_>>,
    mut shaper: Option<&mut F>,
) -> OverlaySurface
where
    F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>,
{
    let shadow = if desc.nested {
        SHORTCUT_HINT_POPOVER_NESTED_SHADOW
    } else {
        ACRYLIC_OVERLAY_SHADOW
    };
    let chrome = SurfaceChrome::overlay(layout.popover_rect, 0)
        .with_node(popover_key)
        .with_radius(ACRYLIC_OVERLAY_RADIUS)
        .with_shadow(shadow);
    let mut pop_surface = if desc.nested {
        OverlaySurface::nested_popover(popover_key, layout.popover_rect)
    } else {
        OverlaySurface::popover(popover_key, layout.popover_rect)
    }
    .with_surface_chrome(chrome)
    .with_motion(OverlayMotionKind::PopupSlide)
    .with_placement(layout.chosen_placement);

    pop_surface.hits.push(
        HitRegion::new(popover_key, CONTROL_LAYER, 0, layout.popover_rect)
            .with_cursor(CursorKind::Default),
    );

    // 1. 可选标题（12px 中粗 / Token::TEXT_PRIMARY）。
    if let (Some(title_rect), Some(title)) = (
        layout.title_rect,
        desc.title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
    ) {
        let title_glyphs = shape_aligned_line(
            title,
            title_rect,
            SHORTCUT_HINT_POPOVER_TITLE_FONT_SIZE,
            600,
            &mut text_ctx,
            &mut shaper,
        );
        if !title_glyphs.is_empty() {
            emit_glyphs(
                &title_glyphs,
                Token::TEXT_PRIMARY,
                2,
                &mut pop_surface.primitives,
                &mut pop_surface.payloads,
            );
        }
    }

    // 2. 可选自动折行说明文案（12px 常规 / Token::TEXT_SECONDARY）+ 1px 分隔线。
    if let Some(desc_rect) = layout.description_rect {
        for (line_idx, line) in layout.description_lines.iter().enumerate() {
            if line.is_empty() {
                continue;
            }
            let line_rect = Rect::new(
                desc_rect.origin.x,
                desc_rect.origin.y
                    + line_idx as f32 * SHORTCUT_HINT_POPOVER_DESCRIPTION_LINE_HEIGHT,
                desc_rect.width(),
                SHORTCUT_HINT_POPOVER_DESCRIPTION_LINE_HEIGHT,
            );
            let line_glyphs = shape_aligned_line(
                line,
                line_rect,
                SHORTCUT_HINT_POPOVER_BODY_FONT_SIZE,
                400,
                &mut text_ctx,
                &mut shaper,
            );
            if !line_glyphs.is_empty() {
                emit_glyphs(
                    &line_glyphs,
                    Token::TEXT_SECONDARY,
                    2,
                    &mut pop_surface.primitives,
                    &mut pop_surface.payloads,
                );
            }
        }
    }
    if let Some(div_rect) = layout.divider_rect {
        pop_surface
            .primitives
            .push(surface(div_rect, 0.0, Token::DIVIDER, 2));
    }

    // 3. 快捷键行（左动作说明 Token::TEXT_PRIMARY + 右侧列左对齐 Plain 快捷键）。
    for (idx, (item, row)) in desc.items.iter().zip(layout.rows.iter()).enumerate() {
        if !item.label.is_empty() && row.label_rect.width() > 0.0 {
            let label_glyphs = shape_ellipsized_line(
                &item.label,
                row.label_rect,
                SHORTCUT_HINT_POPOVER_BODY_FONT_SIZE,
                400,
                &mut text_ctx,
                &mut shaper,
            );
            if !label_glyphs.is_empty() {
                emit_glyphs(
                    &label_glyphs,
                    Token::TEXT_PRIMARY,
                    2,
                    &mut pop_surface.primitives,
                    &mut pop_surface.payloads,
                );
            }
        }

        if let Some(spec) = item.display_spec()
            && row.hint_rect.width() > 0.0
        {
            let hint_desc = ShortcutHintDesc::from_spec(row.hint_rect, spec)
                .with_size(desc.kbd_size)
                .with_variant(desc.kbd_variant)
                .with_available_width(Some(row.hint_rect.width()))
                .with_overflow_policy(OverflowPolicy::Visible)
                .with_z(2);
            let hint_node = popover_key ^ (0x534B_0000 + idx as u64);
            let hint_out = if let Some(ctx) = text_ctx.as_deref_mut() {
                emit_shortcut_hint(hint_node, &hint_desc, ControlState::default(), Some(ctx))
            } else if let Some(shape) = shaper.as_deref_mut() {
                emit_shortcut_hint_with_shaper(
                    hint_node,
                    &hint_desc,
                    ControlState::default(),
                    &mut *shape,
                )
            } else {
                emit_shortcut_hint(hint_node, &hint_desc, ControlState::default(), None)
            };
            pop_surface.append_child_primitives(hint_out);
        }
    }

    pop_surface.a11y.push((
        popover_key,
        A11yNode::new(
            Role::Group,
            desc.accessible_name.clone(),
            layout.popover_rect,
        ),
    ));
    pop_surface
}

fn shape_aligned_line<F>(
    text: &str,
    rect: Rect,
    font_size: f32,
    weight: u16,
    text_ctx: &mut Option<&mut TextCtx<'_>>,
    shaper: &mut Option<&mut F>,
) -> Vec<GlyphQuad>
where
    F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>,
{
    if let Some(ctx) = text_ctx.as_deref_mut() {
        return ctx.shape_line(text, rect, font_size, weight, AlignX::Left, AlignY::Middle);
    }
    if let Some(shape) = shaper.as_deref_mut() {
        let mut quads = shape(text, Vec2::ZERO, font_size);
        align_glyphs_left_middle(&mut quads, rect.origin.x, rect);
        return quads;
    }
    Vec::new()
}

fn shape_ellipsized_line<F>(
    text: &str,
    rect: Rect,
    font_size: f32,
    weight: u16,
    text_ctx: &mut Option<&mut TextCtx<'_>>,
    shaper: &mut Option<&mut F>,
) -> Vec<GlyphQuad>
where
    F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>,
{
    if let Some(ctx) = text_ctx.as_deref_mut() {
        return ctx.shape_line_ellipsized(
            text,
            rect,
            font_size,
            weight,
            AlignX::Left,
            AlignY::Middle,
        );
    }
    if let Some(shape) = shaper.as_deref_mut() {
        let fitted = {
            let mut measure = |s: &str, fs: f32, _w: u16| -> f32 {
                let q = shape(s, Vec2::ZERO, fs);
                glyphs_visual_bounds(&q)
                    .map(|b| b.width())
                    .filter(|&w| w > 0.0)
                    .unwrap_or_else(|| estimate_popover_text_width(s, fs))
            };
            ellipsize_text_with_measurer(text, rect.width(), font_size, weight, &mut measure)
        };
        if fitted.is_empty() {
            return Vec::new();
        }
        let mut quads = shape(&fitted, Vec2::ZERO, font_size);
        align_glyphs_left_middle(&mut quads, rect.origin.x, rect);
        return quads;
    }
    Vec::new()
}

fn emit_shortcut_hint_popover_inner<F>(
    node: u64,
    desc: &ShortcutHintPopoverDesc,
    state: &mut ShortcutHintPopoverState,
    mut text_ctx: Option<&mut TextCtx<'_>>,
    mut shaper: Option<&mut F>,
) -> WidgetOutput
where
    F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>,
{
    let mut out = WidgetOutput::default();
    if desc.trigger_rect.is_empty() || !desc.has_content() {
        state.close();
        return out;
    }

    let layout = compute_shortcut_hint_popover_layout_inner(
        desc,
        text_ctx.as_deref_mut(),
        shaper.as_deref_mut(),
    );
    state.set_geometry(desc.trigger_rect, layout.popover_rect);

    let trigger_fill = if state.hover_on_trigger || state.open {
        Token::HOVER
    } else {
        Token::NONE
    };
    out.primitives.push(surface(
        desc.trigger_rect,
        SHORTCUT_HINT_POPOVER_TRIGGER_RADIUS,
        trigger_fill,
        0,
    ));
    out.icons
        .push(build_trigger_icon_command(node, desc, state, 1));
    out.hit = Some(
        HitRegion::new(node, CONTROL_LAYER, 1, desc.trigger_rect)
            .with_shape(Shape::Rounded {
                radii: [SHORTCUT_HINT_POPOVER_TRIGGER_RADIUS; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer),
    );
    out.a11y = Some(
        A11yNode::new(
            Role::Button,
            desc.accessible_name.clone(),
            desc.trigger_rect,
        )
        .clickable(),
    );
    out.focusable = true;

    if state.open && !layout.popover_rect.is_empty() {
        let pop_key = shortcut_hint_popover_overlay_key(node);
        let pop_surface = build_popover_surface(pop_key, desc, &layout, text_ctx, shaper);
        out.overlays.push(pop_surface);
    }

    out
}

/// 发射独立的通用快捷键提示触发图标按钮与悬停弹窗（`TextCtx` 实测路径）。
#[must_use]
pub fn emit_shortcut_hint_popover_with_text_ctx(
    node: u64,
    desc: &ShortcutHintPopoverDesc,
    state: &mut ShortcutHintPopoverState,
    text_ctx: Option<&mut TextCtx<'_>>,
) -> WidgetOutput {
    emit_shortcut_hint_popover_inner(
        node,
        desc,
        state,
        text_ctx,
        None::<&mut fn(&str, Vec2, f32) -> Vec<GlyphQuad>>,
    )
}

/// 发射独立的通用快捷键提示触发图标按钮与悬停弹窗（外部 `shaper` 回调路径）。
#[must_use]
pub fn emit_shortcut_hint_popover_with_shaper<F>(
    node: u64,
    desc: &ShortcutHintPopoverDesc,
    state: &mut ShortcutHintPopoverState,
    mut shape: F,
) -> WidgetOutput
where
    F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>,
{
    emit_shortcut_hint_popover_inner(node, desc, state, None, Some(&mut shape))
}

/// 将触发图标按钮发射至既有宿主 [`OverlaySurface`]（例如 [`crate::InputDropdownFooter`]），
/// 并在展开态向 `out.overlays` 发射快捷键提示弹窗（消除宿主双轨重复实现）。
pub fn emit_shortcut_hint_popover_into_overlay_with_shaper<F>(
    trigger_key: u64,
    popover_key: u64,
    parent_overlay: &mut OverlaySurface,
    desc: &ShortcutHintPopoverDesc,
    state: &mut ShortcutHintPopoverState,
    out: &mut WidgetOutput,
    mut shape: F,
) where
    F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>,
{
    if desc.trigger_rect.is_empty() || !desc.has_content() {
        state.close();
        return;
    }

    let layout = compute_shortcut_hint_popover_layout_with_shaper(desc, &mut shape);
    state.set_geometry(desc.trigger_rect, layout.popover_rect);

    let trigger_fill = if state.hover_on_trigger || state.open {
        Token::HOVER
    } else {
        Token::NONE
    };
    parent_overlay.primitives.push(surface(
        desc.trigger_rect,
        SHORTCUT_HINT_POPOVER_TRIGGER_RADIUS,
        trigger_fill,
        2,
    ));
    parent_overlay
        .icons
        .push(build_trigger_icon_command(trigger_key, desc, state, 3));
    parent_overlay.with_sub_control(
        trigger_key,
        HitRegion::new(trigger_key, CONTROL_LAYER, 3, desc.trigger_rect)
            .with_shape(Shape::Rounded {
                radii: [SHORTCUT_HINT_POPOVER_TRIGGER_RADIUS; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer),
        A11yNode::new(
            Role::Button,
            desc.accessible_name.clone(),
            desc.trigger_rect,
        )
        .clickable(),
        true,
    );

    if state.open && !layout.popover_rect.is_empty() {
        let pop_surface = build_popover_surface(popover_key, desc, &layout, None, Some(&mut shape));
        out.overlays.push(pop_surface);
    }
}

/// 将快捷键提示触发图标按钮内嵌发射至既有宿主 [`WidgetOutput`]（`TextCtx` 实测路径，供 [`crate::MenuDesc`] 页脚复用），
/// 并在展开态向 `out.overlays` 推入 [`OverlaySurface::nested_popover`]（或一级 `popover`）。
///
/// 触发按钮底板固定保留 1 个圆角矩形槽位（悬停或展开填 [`Token::HOVER`]，休眠填 [`Token::NONE`]），
/// 确保状态切换不改变宿主一级图元数量（`stable_shape` 24 态契约）。
#[expect(
    clippy::too_many_arguments,
    reason = "embedded trigger and nested shortcut popover emitter targeting WidgetOutput"
)]
pub fn emit_shortcut_hint_popover_into_output_with_text_ctx(
    trigger_key: u64,
    popover_key: u64,
    desc: &ShortcutHintPopoverDesc,
    state: &mut ShortcutHintPopoverState,
    hit_layer: unbound_input::HitLayer,
    base_z: u16,
    out: &mut WidgetOutput,
    mut text_ctx: Option<&mut TextCtx<'_>>,
) {
    if desc.trigger_rect.is_empty() || !desc.has_content() {
        state.close();
        return;
    }

    let layout = compute_shortcut_hint_popover_layout_inner(
        desc,
        text_ctx.as_deref_mut(),
        None::<&mut fn(&str, Vec2, f32) -> Vec<GlyphQuad>>,
    );
    state.set_geometry(desc.trigger_rect, layout.popover_rect);

    let trigger_fill = if state.hover_on_trigger || state.open {
        Token::HOVER
    } else {
        Token::NONE
    };
    out.primitives.push(surface(
        desc.trigger_rect,
        SHORTCUT_HINT_POPOVER_TRIGGER_RADIUS,
        trigger_fill,
        base_z,
    ));
    let icon_z = base_z.saturating_add(1);
    out.icons
        .push(build_trigger_icon_command(trigger_key, desc, state, icon_z));
    out.with_sub_control(
        trigger_key,
        HitRegion::new(trigger_key, hit_layer, u32::from(icon_z), desc.trigger_rect)
            .with_shape(Shape::Rounded {
                radii: [SHORTCUT_HINT_POPOVER_TRIGGER_RADIUS; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer),
        A11yNode::new(
            Role::Button,
            desc.accessible_name.clone(),
            desc.trigger_rect,
        )
        .clickable(),
        true,
    );

    if state.open && !layout.popover_rect.is_empty() {
        let pop_surface = build_popover_surface(
            popover_key,
            desc,
            &layout,
            text_ctx,
            None::<&mut fn(&str, Vec2, f32) -> Vec<GlyphQuad>>,
        );
        out.overlays.push(pop_surface);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mock_shaper(text: &str, origin: Vec2, font_size: f32) -> Vec<GlyphQuad> {
        let mut x = origin.x;
        let line_h = (font_size * 1.4).round();
        let glyph_h = (font_size * 0.9).max(1.0);
        let baseline_top = origin.y + (line_h - glyph_h) * 0.8;
        let mut quads = Vec::new();
        for ch in text.chars() {
            let adv = if is_east_asian_wide(ch) {
                font_size * 1.0
            } else {
                font_size * 0.58
            };
            quads.push(GlyphQuad {
                rect: Rect::new(x, baseline_top, adv, glyph_h),
                uv: [0.0, 0.0, 1.0, 1.0],
                layer: 0,
                color: false,
                msdf: false,
                phase: 0,
            });
            x += adv;
        }
        quads
    }

    #[test]
    fn long_cjk_description_wraps_and_accumulates_height_with_divider() {
        let trigger = Rect::new(300.0, 320.0, 28.0, 28.0);
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let title = "子目录筛选快捷键"; // lang-ok: CJK description wrap test fixture
        let filter_label = "即时筛选"; // lang-ok: CJK description wrap test fixture
        let any_char = "任意字符"; // lang-ok: CJK wide keycap test fixture
        let open_label = "打开选中项"; // lang-ok: CJK description wrap test fixture
        let long_desc_text = "直接输入中文、拼音首字母或路径片段即可实时筛选当前目录的子文件夹列表，按上下方向键切换候选并按回车进入。"; // lang-ok: CJK long description wrap test fixture
        let base_desc = ShortcutHintPopoverDesc::new(trigger, viewport)
            .with_title(title)
            .with_items(vec![
                ShortcutHintItem::new(filter_label, any_char),
                ShortcutHintItem::new(open_label, "Enter"),
            ]);
        let long_desc = base_desc.clone().with_description(long_desc_text);

        let base_layout = compute_shortcut_hint_popover_layout(&base_desc, None);
        let long_layout = compute_shortcut_hint_popover_layout(&long_desc, None);

        assert!(long_layout.description_lines.len() >= 2);
        assert!(long_layout.description_rect.is_some());
        assert!(long_layout.divider_rect.is_some());
        assert!(
            long_layout.popover_rect.height()
                > base_layout.popover_rect.height()
                    + SHORTCUT_HINT_POPOVER_DESCRIPTION_LINE_HEIGHT
                    + SHORTCUT_HINT_POPOVER_DIVIDER_HEIGHT
        );
        assert!(viewport.contains_rect(&long_layout.popover_rect));
    }

    #[test]
    fn wide_keycap_and_long_action_label_never_overlap() {
        let trigger = Rect::new(400.0, 400.0, 28.0, 28.0);
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let title = "快捷键说明"; // lang-ok: CJK wide keycap test fixture
        let filter_label = "输入任意字符以实时筛选当前层级子目录"; // lang-ok: CJK wide keycap test fixture
        let any_char = "任意字符"; // lang-ok: CJK wide keycap test fixture
        let clear_label = "清空筛选条件或关闭下拉列表"; // lang-ok: CJK wide keycap test fixture
        let desc = ShortcutHintPopoverDesc::new(trigger, viewport)
            .with_title(title)
            .with_items(vec![
                ShortcutHintItem::new(filter_label, any_char),
                ShortcutHintItem::new(clear_label, "Ctrl+Shift+Backspace"),
            ]);
        let layout = compute_shortcut_hint_popover_layout_with_shaper(&desc, &mut mock_shaper);
        assert!(layout.popover_rect.width() >= SHORTCUT_HINT_POPOVER_MIN_WIDTH);
        assert!(layout.popover_rect.width() <= SHORTCUT_HINT_POPOVER_MAX_WIDTH);
        for row in &layout.rows {
            assert!(
                row.label_rect.max().x + SHORTCUT_HINT_POPOVER_ROW_GAP
                    <= row.hint_rect.origin.x + 0.5,
                "label rect {:?} overlapped hint rect {:?}",
                row.label_rect,
                row.hint_rect
            );
            assert!(row.hint_rect.max().x <= layout.popover_rect.max().x);
        }
    }

    #[test]
    fn narrow_viewport_clamps_width_and_keeps_popover_inside_bounds() {
        let trigger = Rect::new(210.0, 260.0, 28.0, 28.0);
        let narrow_viewport = Rect::new(0.0, 0.0, 260.0, 320.0);
        let title = "快捷键"; // lang-ok: CJK narrow viewport test fixture
        let description = "窄视口下应自动折行说明文案并钳制弹窗宽度不超出安全边距。"; // lang-ok: CJK narrow viewport wrap test fixture
        let filter_label = "快速筛选子目录"; // lang-ok: CJK narrow viewport test fixture
        let any_char = "任意字符"; // lang-ok: CJK wide keycap test fixture
        let enter_label = "进入选中目录"; // lang-ok: CJK narrow viewport test fixture
        let desc = ShortcutHintPopoverDesc::new(trigger, narrow_viewport)
            .with_title(title)
            .with_description(description)
            .with_items(vec![
                ShortcutHintItem::new(filter_label, any_char),
                ShortcutHintItem::new(enter_label, "Enter"),
            ]);
        let layout = compute_shortcut_hint_popover_layout(&desc, None);
        assert!(
            layout.popover_rect.width()
                <= narrow_viewport.width() - TOOLTIP_VIEWPORT_MARGIN * 2.0 + 0.5
        );
        assert!(narrow_viewport.contains_rect(&layout.popover_rect));
        for row in &layout.rows {
            assert!(row.label_rect.max().x <= row.hint_rect.origin.x + 0.5);
        }
    }

    #[test]
    fn standalone_and_nested_modes_emit_distinct_overlay_levels_and_surface_chrome() {
        let trigger = Rect::new(300.0, 300.0, 28.0, 28.0);
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let items = vec![ShortcutHintItem::new("Confirm", "Enter")];

        for nested in [false, true] {
            let desc = ShortcutHintPopoverDesc::new(trigger, viewport)
                .with_title("Shortcuts")
                .with_description("Hover help")
                .with_items(items.clone())
                .with_nested(nested);
            let mut state = ShortcutHintPopoverState::new();
            state.open = true;
            let out = emit_shortcut_hint_popover_with_shaper(900, &desc, &mut state, mock_shaper);
            assert_eq!(out.overlays.len(), 1);
            assert_eq!(out.overlays[0].nested_level, u8::from(nested));
            assert!(out.overlays[0].surface_chrome.is_some());
            assert_eq!(out.icons.len(), 1);
            assert!(out.hit.is_some());
            assert!(out.a11y.is_some());
        }
    }

    #[test]
    fn narrowed_horizontal_placement_recomputes_height_after_description_rewrap() {
        // 触发器位于水平居中的视口中，左右可用宽度均小于 desired_w，迫使 place_adaptive_popup 缩窄宽度；
        // 重折行后的 description_lines 增多时，popover_rect 高度必须同步扩大以完整容纳所有底部快捷键行。
        let trigger = Rect::new(256.0, 300.0, 28.0, 28.0);
        let viewport = Rect::new(0.0, 0.0, 540.0, 720.0);
        let desc = ShortcutHintPopoverDesc::new(trigger, viewport)
            .with_placement(Placement::Right)
            .with_title("Directory Filter Shortcuts")
            .with_description(
                "Type any characters or path segments to filter subdirectories immediately in the active dropdown list.",
            )
            .with_items(vec![
                ShortcutHintItem::new("Filter subdirectories in current folder", "Ctrl+Shift+F"),
                ShortcutHintItem::new("Open selected directory", "Enter"),
                ShortcutHintItem::new("Dismiss dropdown", "Esc"),
            ]);

        let layout = compute_shortcut_hint_popover_layout(&desc, None);
        assert!(layout.popover_rect.width() < 260.0);
        assert!(layout.description_lines.len() >= 3);
        assert!(viewport.contains_rect(&layout.popover_rect));
        let last_row = layout.rows.last().expect("at least one shortcut row");
        assert!(
            last_row.row_rect.max().y + SHORTCUT_HINT_POPOVER_PADDING
                <= layout.popover_rect.max().y + 0.5,
            "last row {:?} overflowed popover_rect {:?}",
            last_row.row_rect,
            layout.popover_rect
        );
    }
}
