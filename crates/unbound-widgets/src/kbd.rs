//! 独立原子化按键帽徽标与组合键序列渲染组件（`Kbd` / `KbdChord`）。
//!
//! 供 [`crate::shortcut_hint::ShortcutHint`]、命令面板、菜单项、Tooltip、设置说明与快捷键管理统一复用：
//! * 支持 `Xs (18dp)` / `Sm (20dp)` / `Md (24dp)` 三档尺寸与 `Subtle` / `Outline` / `Solid` / `Inverted` / `Plain` 五种变体；
//! * 支持键盘文本/符号键帽、矢量鼠标微图元（Left/Right/Middle/X1/X2）与矢量滚轮箭头微图元（Up/Down/Left/Right），
//!   并支持可选 `:action` 后缀 `4px` 并排展示；
//! * 单键帽始终保持 `min_width >= height` 与**绝不截断内部字符**，圆角统一 `CONTROL_RADIUS (4.0)`，
//!   全量绑定 `Token`，24 态图元数恒定且 `hit: None, focusable: false`。

use unbound_a11y::A11yNode;
use unbound_input::{
    KeyCapTokenIr, KeyDisplayDialect, MouseButton, ShortcutStepIr, WheelDirection,
};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::ergonomics::{AlignX, AlignY, TextCtx};
use crate::primitive::{curve_stroke, glyphs as emit_glyphs, outlined, surface};
use crate::{ControlState, WidgetOutput};

/// 按键帽统一圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
pub const CONTROL_RADIUS: f32 = 4.0;

/// 鼠标/滚轮微图元与动作标签之间的水平间距（逻辑像素）。
const MICRO_ICON_ACTION_GAP: f32 = 4.0;

/// 鼠标/滚轮微图元占据的固定逻辑宽度（逻辑像素）。
const MICRO_ICON_WIDTH: f32 = 12.0;

/// 按键帽尺寸档位。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum KbdSize {
    /// 超紧凑尺寸（18dp 高，适用于窄列表与密集工具栏）。
    Xs,
    /// 紧凑尺寸（20dp 高，适用于菜单项与 Tooltip）。
    Sm,
    /// 标准尺寸（24dp 高，适用于命令面板与快捷键说明）。
    #[default]
    Md,
}

impl KbdSize {
    /// 键帽高度（逻辑像素）。
    #[must_use]
    pub const fn height(self) -> f32 {
        match self {
            Self::Xs => 18.0,
            Self::Sm => 20.0,
            Self::Md => 24.0,
        }
    }

    /// 键帽最小宽度（逻辑像素，始终 `>= height()`）。
    #[must_use]
    pub const fn min_width(self) -> f32 {
        self.height()
    }

    /// 水平内边距（逻辑像素）。
    #[must_use]
    pub const fn padding_x(self) -> f32 {
        match self {
            Self::Xs => 4.0,
            Self::Sm => 5.0,
            Self::Md => 7.0,
        }
    }

    /// 键帽文本字号（逻辑像素）。
    #[must_use]
    pub const fn font_size(self) -> f32 {
        match self {
            Self::Xs => 10.5,
            Self::Sm => 11.0,
            Self::Md => 12.0,
        }
    }

    /// 估算单字符宽度（逻辑像素，无 `TextCtx` 时的回退测宽）。
    #[must_use]
    pub const fn char_width(self) -> f32 {
        match self {
            Self::Xs => 6.0,
            Self::Sm => 6.5,
            Self::Md => 7.5,
        }
    }

    /// 估算 CJK / East Asian Wide 全角字符的单字符宽度（逻辑像素，无 `TextCtx` 时的回退测宽）。
    #[must_use]
    pub const fn wide_char_width(self) -> f32 {
        match self {
            Self::Xs => 11.0,
            Self::Sm => 11.5,
            Self::Md => 12.6,
        }
    }

    /// 估算单行文本的逻辑像素宽度（区分 ASCII 半角与 CJK / East Asian Wide 全角字符）。
    #[must_use]
    pub fn estimate_text_width(self, text: &str) -> f32 {
        estimate_text_width(text, self.char_width(), self.wide_char_width())
    }

    /// 估算文本键帽整体宽度（保证 `>= min_width()` 且绝不截断内部字符）。
    #[must_use]
    pub fn measure_key_width(self, label: &str) -> f32 {
        (self.estimate_text_width(label) + self.padding_x() * 2.0).max(self.min_width())
    }
}

/// 判断字符是否属于 CJK / East Asian Wide 全角宽字符区间。
#[must_use]
pub(crate) const fn is_east_asian_wide(ch: char) -> bool {
    matches!(
        ch as u32,
        0x1100..=0x115F
            | 0x2329..=0x232A
            | 0x2E80..=0x303E
            | 0x3040..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xA000..=0xA4CF
            | 0xA960..=0xA97F
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF01..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1FAFF
            | 0x20000..=0x2FFFD
            | 0x30000..=0x3FFFD
    )
}

/// 统一无 `TextCtx` 时的回退测宽估算器：按半角/全角区分步进宽度。
#[must_use]
pub(crate) fn estimate_text_width(text: &str, ascii_width: f32, wide_width: f32) -> f32 {
    text.chars()
        .map(|ch| {
            if is_east_asian_wide(ch) {
                wide_width
            } else {
                ascii_width
            }
        })
        .sum()
}

/// 按键帽视觉变体。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum KbdVariant {
    /// 轻量扁平柔和淡底 + 细描边轮廓（默认，对齐 Fluent 2 键帽）。
    #[default]
    Subtle,
    /// 透明底板 + 细描边轮廓。
    Outline,
    /// 实心强调色底板 + 高对比前景。
    Solid,
    /// 深浅反转高对比底板（适用于深色 ToolTip / 浮层）。
    Inverted,
    /// 纯次级弱文本（无键帽底板、外框与 3D 唇边，对齐 WinUI 3 `MenuFlyoutItem`）。
    Plain,
}

impl KbdVariant {
    /// 返回该视觉变体使用的默认字重（`Plain` 为常规 `400`，其余键帽变体为中等 `500`）。
    #[must_use]
    pub const fn font_weight(self) -> u16 {
        match self {
            Self::Plain => 400,
            Self::Subtle | Self::Outline | Self::Solid | Self::Inverted => 500,
        }
    }

    /// 解析 `(fill, border, lip, text)` 主题令牌。
    #[must_use]
    pub const fn resolve_tokens(self, disabled: bool) -> (Token, Token, Token, Token) {
        if disabled {
            return match self {
                Self::Plain => (Token::NONE, Token::NONE, Token::NONE, Token::TEXT_DISABLED),
                Self::Subtle | Self::Outline => (
                    Token::CONTROL_DISABLED_BG,
                    Token::CONTROL_DISABLED_BORDER,
                    Token::NONE,
                    Token::TEXT_DISABLED,
                ),
                Self::Solid | Self::Inverted => (
                    Token::CONTROL_DISABLED_BG,
                    Token::CONTROL_DISABLED_BORDER,
                    Token::CONTROL_DISABLED_BORDER,
                    Token::TEXT_DISABLED,
                ),
            };
        }
        match self {
            Self::Subtle => (
                Token::HOVER,
                Token::CONTROL_STROKE,
                Token::NONE,
                Token::TEXT_SECONDARY,
            ),
            Self::Outline => (
                Token::NONE,
                Token::CONTROL_STROKE,
                Token::NONE,
                Token::TEXT_SECONDARY,
            ),
            Self::Solid => (
                Token::PRIMARY,
                Token::PRIMARY,
                Token::PRIMARY_PRESSED,
                Token::ON_PRIMARY,
            ),
            Self::Inverted => (
                Token::ON_SURFACE,
                Token::ON_SURFACE,
                Token::NONE,
                Token::SURFACE,
            ),
            Self::Plain => (Token::NONE, Token::NONE, Token::NONE, Token::TEXT_SECONDARY),
        }
    }
}

/// 单个键帽内部呈现内容（文本/符号、矢量鼠标微图元、矢量滚轮箭头微图元）。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum KbdContent {
    /// 文本或紧凑符号键帽。
    Text(String),
    /// 矢量鼠标按键微图元及可选动作标签（如 `Drag`）。
    Mouse {
        button: MouseButton,
        action_label: Option<String>,
    },
    /// 矢量滚轮方向箭头微图元及可选动作标签（如 `Zoom`）。
    Wheel {
        direction: WheelDirection,
        action_label: Option<String>,
    },
}

impl KbdContent {
    /// 从展示 IR 令牌与方言构建键帽内容。
    #[must_use]
    pub fn from_token(token: &KeyCapTokenIr, dialect: KeyDisplayDialect) -> Self {
        match token {
            KeyCapTokenIr::Keyboard(key) => {
                Self::Text(unbound_input::normalize_key_label(key, dialect))
            }
            KeyCapTokenIr::Mouse {
                button,
                action_label,
            } => Self::Mouse {
                button: *button,
                action_label: action_label.clone(),
            },
            KeyCapTokenIr::Wheel {
                direction,
                action_label,
            } => Self::Wheel {
                direction: *direction,
                action_label: action_label.clone(),
            },
        }
    }

    /// 返回键帽的纯文本或动作标签部分（用于测宽与无障碍回退）。
    #[must_use]
    pub fn label_text(&self) -> String {
        match self {
            Self::Text(s) => s.clone(),
            Self::Mouse {
                button,
                action_label,
            } => match action_label {
                Some(action) => format!("{}: {action}", button.label()),
                None => button.label(),
            },
            Self::Wheel {
                direction,
                action_label,
            } => match action_label {
                Some(action) => format!("{}: {action}", direction.label()),
                None => direction.label().to_owned(),
            },
        }
    }

    fn measure_inner_width(
        &self,
        size: KbdSize,
        weight: u16,
        text_ctx: Option<&mut TextCtx<'_>>,
    ) -> f32 {
        let measure = |text: &str| -> f32 {
            if text.is_empty() {
                return 0.0;
            }
            if let Some(ctx) = text_ctx {
                measure_text_width_with_ctx(ctx, text, size.font_size(), weight)
            } else {
                size.estimate_text_width(text)
            }
        };

        match self {
            Self::Text(text) => measure(text),
            Self::Mouse { action_label, .. } | Self::Wheel { action_label, .. } => {
                if let Some(action) = action_label {
                    MICRO_ICON_WIDTH + MICRO_ICON_ACTION_GAP + measure(action)
                } else {
                    MICRO_ICON_WIDTH
                }
            }
        }
    }

    /// 测量该内容在指定尺寸下的推荐键帽宽度（绝不截断内部字符且保证 `>= size.min_width()`）。
    pub fn measure_width(&self, size: KbdSize, text_ctx: Option<&mut TextCtx<'_>>) -> f32 {
        self.measure_width_for_variant(size, KbdVariant::Subtle, text_ctx)
    }

    /// 按指定视觉变体测量内容在指定尺寸下的推荐宽度。
    ///
    /// - 键帽变体保留水平内边距并保证 `>= size.min_width()`；
    /// - [`KbdVariant::Plain`] 纯弱文本变体按实际文本或微图元宽度紧排，不附加键帽底板内边距。
    pub fn measure_width_for_variant(
        &self,
        size: KbdSize,
        variant: KbdVariant,
        text_ctx: Option<&mut TextCtx<'_>>,
    ) -> f32 {
        let weight = variant.font_weight();
        let inner_w = self.measure_inner_width(size, weight, text_ctx);
        if variant == KbdVariant::Plain {
            inner_w.max(1.0)
        } else {
            (inner_w + size.padding_x() * 2.0).max(size.min_width())
        }
    }

    /// 使用外部测宽回调按指定变体测量内容在指定尺寸下的推荐宽度。
    pub(crate) fn measure_width_for_variant_with<F: FnMut(&str, f32, u16) -> f32>(
        &self,
        size: KbdSize,
        variant: KbdVariant,
        measure_text: &mut F,
    ) -> f32 {
        let weight = variant.font_weight();
        let font_size = size.font_size();
        let inner_w = match self {
            Self::Text(text) => {
                if text.is_empty() {
                    0.0
                } else {
                    measure_text(text, font_size, weight)
                }
            }
            Self::Mouse { action_label, .. } | Self::Wheel { action_label, .. } => {
                if let Some(action) = action_label.as_deref().filter(|s| !s.is_empty()) {
                    MICRO_ICON_WIDTH
                        + MICRO_ICON_ACTION_GAP
                        + measure_text(action, font_size, weight)
                } else {
                    MICRO_ICON_WIDTH
                }
            }
        };
        if variant == KbdVariant::Plain {
            inner_w.max(1.0)
        } else {
            (inner_w + size.padding_x() * 2.0).max(size.min_width())
        }
    }
}

impl From<(&KeyCapTokenIr, KeyDisplayDialect)> for KbdContent {
    fn from((token, dialect): (&KeyCapTokenIr, KeyDisplayDialect)) -> Self {
        Self::from_token(token, dialect)
    }
}

/// 将任意键名规范化为宿主默认方言下的统一按键帽文案（如 `"ctrl"` -> `"Ctrl"`、`"escape"` -> `"Esc"`）。
#[must_use]
pub fn normalize_key_label(raw: &str) -> String {
    unbound_input::normalize_key_label(raw, KeyDisplayDialect::host_default())
}

/// 单个按键帽描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct KbdDesc {
    /// 键帽边界矩形。
    pub rect: Rect,
    /// 规范化后的按键文案（用于无障碍与兼容读取）。
    pub key: String,
    /// 键帽尺寸档位。
    pub size: KbdSize,
    /// 键帽视觉变体。
    pub variant: KbdVariant,
    /// 键帽内容（文本、鼠标微图元或滚轮微图元）。
    pub content: KbdContent,
    /// 绘制 z-index。
    pub z: u16,
}

impl KbdDesc {
    /// 创建单个按键帽描述符（自动规范化键名大小写）。
    #[must_use]
    pub fn new(rect: Rect, key: impl Into<String>) -> Self {
        let normalized = normalize_key_label(&key.into());
        Self {
            rect,
            content: KbdContent::Text(normalized.clone()),
            key: normalized,
            size: KbdSize::Md,
            variant: KbdVariant::Subtle,
            z: 20,
        }
    }

    /// 从 [`KeyCapTokenIr`] 与指定方言构建按键帽描述符。
    #[must_use]
    pub fn from_token(
        origin: Vec2,
        token: &KeyCapTokenIr,
        dialect: KeyDisplayDialect,
        size: KbdSize,
    ) -> Self {
        let content = KbdContent::from_token(token, dialect);
        let w = content.measure_width(size, None);
        let h = size.height();
        Self {
            rect: Rect::new(origin.x, origin.y, w, h),
            key: token.a11y_label(dialect),
            size,
            variant: KbdVariant::Subtle,
            content,
            z: 20,
        }
    }

    /// 设置尺寸档位。
    #[must_use]
    pub const fn with_size(mut self, size: KbdSize) -> Self {
        self.size = size;
        self
    }

    /// 设置视觉变体。
    #[must_use]
    pub const fn with_variant(mut self, variant: KbdVariant) -> Self {
        self.variant = variant;
        self
    }

    /// 设置键帽内容。
    #[must_use]
    pub fn with_content(mut self, content: KbdContent) -> Self {
        self.key = content.label_text();
        self.content = content;
        self
    }

    /// 按键帽高度自动调整推荐矩形尺寸。
    #[must_use]
    pub fn sized_at(origin: Vec2, key: impl Into<String>, size: KbdSize) -> Self {
        let normalized = normalize_key_label(&key.into());
        let w = size.measure_key_width(&normalized);
        let h = size.height();
        Self {
            rect: Rect::new(origin.x, origin.y, w, h),
            content: KbdContent::Text(normalized.clone()),
            key: normalized,
            size,
            variant: KbdVariant::Subtle,
            z: 20,
        }
    }
}

/// 发射单个按键帽（24 态图元数恒定，底板固定 2 图元，鼠标/滚轮微图元固定追加 4 图元）。
#[must_use]
pub fn emit_kbd(
    _node: u64,
    desc: &KbdDesc,
    state: ControlState,
    glyphs: &[GlyphQuad],
) -> WidgetOutput {
    emit_kbd_inner(desc, state, glyphs)
}

/// 使用 [`TextCtx`] 自动排版内部文本或 `:action` 标签并发射单个按键帽。
#[must_use]
pub fn emit_kbd_with_text_ctx(
    _node: u64,
    desc: &KbdDesc,
    state: ControlState,
    text_ctx: Option<&mut TextCtx<'_>>,
) -> WidgetOutput {
    let mut effective_desc = desc.clone();
    let glyphs = match text_ctx {
        Some(ctx) => shape_kbd_content_with_ctx(&mut effective_desc, ctx),
        None => Vec::new(),
    };
    emit_kbd_inner(&effective_desc, state, &glyphs)
}

/// 使用 [`TextCtx`] 实测单行文本宽度：取排版 advance 宽与真实字形包围盒宽的较大值，
/// 防止字形光栅化外扩或悬垂导致键帽胶囊右边界被突破。
pub(crate) fn measure_text_width_with_ctx(
    ctx: &mut TextCtx<'_>,
    text: &str,
    font_size: f32,
    weight: u16,
) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let advance_w = ctx.measure_line(text, font_size, weight).x;
    let probe_rect = Rect::new(
        0.0,
        0.0,
        (advance_w + font_size * 2.0).max(64.0),
        (font_size * 2.0).max(24.0),
    );
    let quads = ctx.shape_line(
        text,
        probe_rect,
        font_size,
        weight,
        AlignX::Left,
        AlignY::Top,
    );
    let ink_w = glyphs_visual_bounds(&quads).map_or(0.0, |b| b.width());
    advance_w.max(ink_w)
}

/// 通过外部字形塑形回调发射单个按键帽（零私有图集）。
#[must_use]
pub fn emit_kbd_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    _node: u64,
    desc: &KbdDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let mut effective_desc = desc.clone();
    let glyphs = shape_kbd_content_with_shaper(&mut effective_desc, &mut shape);
    emit_kbd_inner(&effective_desc, state, &glyphs)
}

/// 计算一组字形图元的实际视觉墨水包围盒。
#[must_use]
pub(crate) fn glyphs_visual_bounds(quads: &[GlyphQuad]) -> Option<Rect> {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for q in quads {
        let x0 = q.rect.origin.x;
        let y0 = q.rect.origin.y;
        let x1 = x0 + q.rect.size.x.max(0.0);
        let y1 = y0 + q.rect.size.y.max(0.0);
        if x0.is_finite() && y0.is_finite() && x1.is_finite() && y1.is_finite() {
            min_x = min_x.min(x0);
            min_y = min_y.min(y0);
            max_x = max_x.max(x1);
            max_y = max_y.max(y1);
        }
    }
    if min_x.is_finite() && min_y.is_finite() && max_x.is_finite() && max_y.is_finite() {
        Some(Rect::new(
            min_x,
            min_y,
            (max_x - min_x).max(0.0),
            (max_y - min_y).max(0.0),
        ))
    } else {
        None
    }
}

/// 将字形集合按其实际视觉包围盒平移，使水平与垂直几何中心精确对齐 `target` 中心。
pub(crate) fn center_glyphs_in_rect(quads: &mut [GlyphQuad], target: Rect) {
    let Some(bounds) = glyphs_visual_bounds(quads) else {
        return;
    };
    let target_cx = target.origin.x + target.width() * 0.5;
    let target_cy = target.origin.y + target.height() * 0.5;
    let bounds_cx = bounds.origin.x + bounds.width() * 0.5;
    let bounds_cy = bounds.origin.y + bounds.height() * 0.5;
    let dx = target_cx - bounds_cx;
    let dy = target_cy - bounds_cy;
    for q in quads {
        q.rect.origin.x += dx;
        q.rect.origin.y += dy;
    }
}

/// 将字形集合水平左对齐到 `left_x`、垂直几何中心对齐 `target` 中心。
pub(crate) fn align_glyphs_left_middle(quads: &mut [GlyphQuad], left_x: f32, target: Rect) {
    let Some(bounds) = glyphs_visual_bounds(quads) else {
        return;
    };
    let target_cy = target.origin.y + target.height() * 0.5;
    let bounds_cy = bounds.origin.y + bounds.height() * 0.5;
    let dx = left_x - bounds.origin.x;
    let dy = target_cy - bounds_cy;
    for q in quads {
        q.rect.origin.x += dx;
        q.rect.origin.y += dy;
    }
}

fn ensure_cap_width_for_ink(desc: &mut KbdDesc, ink_width: f32, has_micro_icon: bool) {
    let is_plain = desc.variant == KbdVariant::Plain;
    let pad_x = if is_plain { 0.0 } else { desc.size.padding_x() };
    let inner_w = if has_micro_icon {
        MICRO_ICON_WIDTH + MICRO_ICON_ACTION_GAP + ink_width
    } else {
        ink_width
    };
    let required_w = if is_plain {
        inner_w.max(1.0)
    } else {
        (inner_w + pad_x * 2.0).max(desc.size.min_width())
    };
    if required_w > desc.rect.size.x {
        desc.rect.size.x = required_w;
    }
}

fn shape_kbd_content_with_ctx(desc: &mut KbdDesc, ctx: &mut TextCtx<'_>) -> Vec<GlyphQuad> {
    let font_size = desc.size.font_size();
    let is_plain = desc.variant == KbdVariant::Plain;
    let pad_x = if is_plain { 0.0 } else { desc.size.padding_x() };
    let weight = desc.variant.font_weight();
    match desc.content.clone() {
        KbdContent::Text(label) => {
            if label.is_empty() {
                return Vec::new();
            }
            // 与 `shaper` 路径对齐：即便调用方传入零宽/零高探针 `Rect`，也先以最小尺寸完成塑形，
            // 再由 `ensure_cap_width_for_ink` 按实测墨水宽度自动扩宽。
            let shape_rect = Rect::new(
                desc.rect.origin.x,
                desc.rect.origin.y,
                desc.rect.width().max(desc.size.min_width()).max(1.0),
                desc.rect.height().max(desc.size.height()).max(1.0),
            );
            let mut quads = ctx.shape_line(
                &label,
                shape_rect,
                font_size,
                weight,
                AlignX::Center,
                AlignY::Middle,
            );
            if let Some(bounds) = glyphs_visual_bounds(&quads) {
                ensure_cap_width_for_ink(desc, bounds.width(), false);
            }
            center_glyphs_in_rect(&mut quads, desc.rect);
            quads
        }
        KbdContent::Mouse { action_label, .. } | KbdContent::Wheel { action_label, .. } => {
            let Some(action) = action_label.filter(|s| !s.is_empty()) else {
                return Vec::new();
            };
            let text_x = desc.rect.origin.x + pad_x + MICRO_ICON_WIDTH + MICRO_ICON_ACTION_GAP;
            let text_w = (desc.rect.max().x - pad_x - text_x).max(font_size * 2.0);
            let text_h = desc.rect.height().max(desc.size.height()).max(1.0);
            let text_rect = Rect::new(text_x, desc.rect.origin.y, text_w, text_h);
            let mut quads = ctx.shape_line(
                &action,
                text_rect,
                font_size,
                weight,
                AlignX::Left,
                AlignY::Middle,
            );
            if let Some(bounds) = glyphs_visual_bounds(&quads) {
                ensure_cap_width_for_ink(desc, bounds.width(), true);
            }
            let left_x = desc.rect.origin.x + pad_x + MICRO_ICON_WIDTH + MICRO_ICON_ACTION_GAP;
            align_glyphs_left_middle(&mut quads, left_x, desc.rect);
            quads
        }
    }
}

fn shape_kbd_content_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    desc: &mut KbdDesc,
    shape: &mut F,
) -> Vec<GlyphQuad> {
    let font_size = desc.size.font_size();
    let pad_x = if desc.variant == KbdVariant::Plain {
        0.0
    } else {
        desc.size.padding_x()
    };
    match desc.content.clone() {
        KbdContent::Text(label) => {
            if label.is_empty() {
                return Vec::new();
            }
            let mut quads = shape(&label, Vec2::ZERO, font_size);
            if let Some(bounds) = glyphs_visual_bounds(&quads) {
                ensure_cap_width_for_ink(desc, bounds.width(), false);
            }
            center_glyphs_in_rect(&mut quads, desc.rect);
            quads
        }
        KbdContent::Mouse { action_label, .. } | KbdContent::Wheel { action_label, .. } => {
            let Some(action) = action_label.filter(|s| !s.is_empty()) else {
                return Vec::new();
            };
            let mut quads = shape(&action, Vec2::ZERO, font_size);
            if let Some(bounds) = glyphs_visual_bounds(&quads) {
                ensure_cap_width_for_ink(desc, bounds.width(), true);
            }
            let left_x = desc.rect.origin.x + pad_x + MICRO_ICON_WIDTH + MICRO_ICON_ACTION_GAP;
            align_glyphs_left_middle(&mut quads, left_x, desc.rect);
            quads
        }
    }
}

fn emit_kbd_inner(desc: &KbdDesc, state: ControlState, glyphs: &[GlyphQuad]) -> WidgetOutput {
    let r = desc.rect;
    let z = desc.z;
    let micro_count = match desc.content {
        KbdContent::Text(_) => 0,
        KbdContent::Mouse { .. } | KbdContent::Wheel { .. } => 4,
    };
    let has_box = desc.variant != KbdVariant::Plain;
    let box_count = if has_box { 2 } else { 0 };
    let mut primitives = Vec::with_capacity(box_count + micro_count + glyphs.len());
    let mut payloads = Vec::with_capacity(micro_count + glyphs.len());

    let (fill, border, lip_color, mut text_color) = desc.variant.resolve_tokens(state.disabled);
    if desc.variant == KbdVariant::Plain && !state.disabled && state.focused {
        text_color = Token::TEXT_PRIMARY;
    }

    if has_box {
        // 底部 1px 唇边槽位（Subtle/Outline/Inverted 扁平态取 Token::NONE 透明占位，
        // 严格保持 24 态图元数恒定）。
        let lip_r = Rect::new(r.origin.x, r.origin.y + 1.0, r.width(), r.height());
        primitives.push(surface(lip_r, CONTROL_RADIUS, lip_color, z));
        // 键帽主体表面。
        primitives.push(outlined(r, CONTROL_RADIUS, fill, border, 1.0, 0.0, z + 1));
    }

    // 若为鼠标或滚轮微图元，绘制固定 4 个矢量图元。
    match &desc.content {
        KbdContent::Text(_) => {}
        KbdContent::Mouse {
            button,
            action_label,
        } => {
            let icon_box = micro_icon_rect(r, desc.size, desc.variant, action_label.is_some());
            emit_mouse_micro_glyph(
                icon_box,
                *button,
                text_color,
                z + 2,
                &mut primitives,
                &mut payloads,
            );
        }
        KbdContent::Wheel {
            direction,
            action_label,
        } => {
            let icon_box = micro_icon_rect(r, desc.size, desc.variant, action_label.is_some());
            emit_wheel_micro_glyph(
                icon_box,
                *direction,
                text_color,
                z + 2,
                &mut primitives,
                &mut payloads,
            );
        }
    }

    if !glyphs.is_empty() {
        emit_glyphs(glyphs, text_color, z + 2, &mut primitives, &mut payloads);
    }

    let a11y = A11yNode::static_text(desc.key.clone(), r).disabled(state.disabled);

    WidgetOutput {
        primitives,
        payloads,
        hit: None,
        a11y: Some(a11y),
        focusable: false,
        ..Default::default()
    }
}

fn micro_icon_rect(cap_rect: Rect, size: KbdSize, variant: KbdVariant, has_action: bool) -> Rect {
    let icon_h = (cap_rect.height() - 4.0).clamp(10.0, 14.0);
    let icon_w = MICRO_ICON_WIDTH;
    let pad_x = if variant == KbdVariant::Plain {
        0.0
    } else {
        size.padding_x()
    };
    let x = if has_action {
        cap_rect.origin.x + pad_x
    } else {
        cap_rect.origin.x + (cap_rect.width() - icon_w) * 0.5
    };
    let y = cap_rect.origin.y + (cap_rect.height() - icon_h) * 0.5;
    Rect::new(x, y, icon_w, icon_h)
}

/// 发射矢量鼠标微图元（固定 4 图元：外框 + 横分线 + 中竖线 + 激活键高亮块）。
fn emit_mouse_micro_glyph(
    box_rect: Rect,
    button: MouseButton,
    color: Token,
    z: u16,
    primitives: &mut Vec<unbound_gpu::data::GpuPrimitiveInstance>,
    payloads: &mut Vec<unbound_gpu::data::GpuPayload>,
) {
    let body_w = (box_rect.width() - 2.0).max(8.0);
    let body_h = box_rect.height().max(10.0);
    let body_x = box_rect.origin.x + (box_rect.width() - body_w) * 0.5;
    let body_y = box_rect.origin.y;
    let body = Rect::new(body_x, body_y, body_w, body_h);
    let split_y = body_y + body_h * 0.42;
    let mid_x = body_x + body_w * 0.5;

    let highlight_rect = match button {
        MouseButton::Left => Rect::new(
            body_x + 1.0,
            body_y + 1.0,
            body_w * 0.5 - 1.5,
            split_y - body_y - 1.5,
        ),
        MouseButton::Right => Rect::new(
            mid_x + 0.5,
            body_y + 1.0,
            body_w * 0.5 - 1.5,
            split_y - body_y - 1.5,
        ),
        MouseButton::Middle => Rect::new(
            mid_x - 1.5,
            body_y + 1.5,
            3.0,
            (split_y - body_y - 2.5).max(2.0),
        ),
        MouseButton::X1 => Rect::new(body_x - 1.0, body_y + body_h * 0.52, 2.5, body_h * 0.24),
        MouseButton::X2 => Rect::new(body_x - 1.0, body_y + body_h * 0.30, 2.5, body_h * 0.24),
        MouseButton::Other(_) => Rect::new(body_x + 2.0, split_y + 2.0, body_w - 4.0, body_h * 0.3),
    };

    primitives.push(surface(highlight_rect, 0.0, color, z));
    primitives.push(outlined(
        body,
        CONTROL_RADIUS,
        Token::NONE,
        color,
        1.1,
        0.0,
        z,
    ));
    curve_stroke(
        [body_x + 1.0, split_y],
        [body_x + body_w - 1.0, split_y],
        1.0,
        color,
        z,
        primitives,
        payloads,
    );
    curve_stroke(
        [mid_x, body_y + 1.0],
        [mid_x, split_y],
        1.0,
        color,
        z,
        primitives,
        payloads,
    );
}

/// 发射矢量滚轮箭头微图元（固定 4 图元：滚轮外框 + 箭杆 + 左箭翼 + 右箭翼）。
fn emit_wheel_micro_glyph(
    box_rect: Rect,
    direction: WheelDirection,
    color: Token,
    z: u16,
    primitives: &mut Vec<unbound_gpu::data::GpuPrimitiveInstance>,
    payloads: &mut Vec<unbound_gpu::data::GpuPayload>,
) {
    let cx = box_rect.origin.x + box_rect.width() * 0.5;
    let cy = box_rect.origin.y + box_rect.height() * 0.5;
    let half_w = (box_rect.width() * 0.42).max(4.0);
    let half_h = (box_rect.height() * 0.42).max(4.0);

    let frame = Rect::new(cx - half_w, cy - half_h, half_w * 2.0, half_h * 2.0);
    primitives.push(outlined(
        frame,
        CONTROL_RADIUS,
        Token::NONE,
        color,
        1.0,
        0.0,
        z,
    ));

    let arm = (half_w.min(half_h) * 0.55).max(2.0);
    match direction {
        WheelDirection::Up => {
            curve_stroke(
                [cx, cy + arm],
                [cx, cy - arm],
                1.1,
                color,
                z,
                primitives,
                payloads,
            );
            curve_stroke(
                [cx - arm * 0.7, cy - arm * 0.2],
                [cx, cy - arm],
                1.1,
                color,
                z,
                primitives,
                payloads,
            );
            curve_stroke(
                [cx + arm * 0.7, cy - arm * 0.2],
                [cx, cy - arm],
                1.1,
                color,
                z,
                primitives,
                payloads,
            );
        }
        WheelDirection::Down => {
            curve_stroke(
                [cx, cy - arm],
                [cx, cy + arm],
                1.1,
                color,
                z,
                primitives,
                payloads,
            );
            curve_stroke(
                [cx - arm * 0.7, cy + arm * 0.2],
                [cx, cy + arm],
                1.1,
                color,
                z,
                primitives,
                payloads,
            );
            curve_stroke(
                [cx + arm * 0.7, cy + arm * 0.2],
                [cx, cy + arm],
                1.1,
                color,
                z,
                primitives,
                payloads,
            );
        }
        WheelDirection::Left => {
            curve_stroke(
                [cx + arm, cy],
                [cx - arm, cy],
                1.1,
                color,
                z,
                primitives,
                payloads,
            );
            curve_stroke(
                [cx - arm * 0.2, cy - arm * 0.7],
                [cx - arm, cy],
                1.1,
                color,
                z,
                primitives,
                payloads,
            );
            curve_stroke(
                [cx - arm * 0.2, cy + arm * 0.7],
                [cx - arm, cy],
                1.1,
                color,
                z,
                primitives,
                payloads,
            );
        }
        WheelDirection::Right => {
            curve_stroke(
                [cx - arm, cy],
                [cx + arm, cy],
                1.1,
                color,
                z,
                primitives,
                payloads,
            );
            curve_stroke(
                [cx + arm * 0.2, cy - arm * 0.7],
                [cx + arm, cy],
                1.1,
                color,
                z,
                primitives,
                payloads,
            );
            curve_stroke(
                [cx + arm * 0.2, cy + arm * 0.7],
                [cx + arm, cy],
                1.1,
                color,
                z,
                primitives,
                payloads,
            );
        }
    }
}

/// 组合键按键帽序列描述符（如 `Ctrl` + `Shift` + `P`）。
#[derive(Clone, Debug, PartialEq)]
pub struct KbdChordDesc {
    /// 组合键起始原点（左上角）。
    pub origin: Vec2,
    /// 规范化后的按键帽列表。
    pub keys: Vec<String>,
    /// 键帽尺寸档位。
    pub size: KbdSize,
    /// 键帽视觉变体。
    pub variant: KbdVariant,
    /// 分隔符文案（默认 `"+"`）。
    pub separator: String,
    /// 键帽与分隔符间距（默认 `4.0`）。
    pub gap: f32,
    /// 绘制 z-index。
    pub z: u16,
}

impl KbdChordDesc {
    /// 从按键切片构造组合键序列描述符。
    #[must_use]
    pub fn from_keys<S: AsRef<str>>(origin: Vec2, keys: &[S]) -> Self {
        let normalized = keys
            .iter()
            .map(|k| normalize_key_label(k.as_ref()))
            .filter(|k| !k.is_empty())
            .collect();
        Self {
            origin,
            keys: normalized,
            size: KbdSize::Md,
            variant: KbdVariant::Subtle,
            separator: "+".to_owned(),
            gap: 4.0,
            z: 20,
        }
    }

    /// 从 [`ShortcutStepIr`] 与指定方言构造组合键序列描述符。
    #[must_use]
    pub fn from_step(origin: Vec2, step: &ShortcutStepIr, dialect: KeyDisplayDialect) -> Self {
        let keys = step
            .tokens
            .iter()
            .map(|t| t.display_label(dialect))
            .collect();
        Self {
            origin,
            keys,
            size: KbdSize::Md,
            variant: KbdVariant::Subtle,
            separator: if dialect.is_compact() {
                String::new()
            } else {
                "+".to_owned()
            },
            gap: if dialect.is_compact() { 2.0 } else { 4.0 },
            z: 20,
        }
    }

    /// 设置尺寸档位。
    #[must_use]
    pub const fn with_size(mut self, size: KbdSize) -> Self {
        self.size = size;
        self
    }

    /// 设置视觉变体。
    #[must_use]
    pub const fn with_variant(mut self, variant: KbdVariant) -> Self {
        self.variant = variant;
        self
    }

    /// 设置分隔符字符串。
    #[must_use]
    pub fn with_separator(mut self, separator: impl Into<String>) -> Self {
        self.separator = separator.into();
        self
    }

    /// 计算每个按键帽的布局矩形。
    #[must_use]
    pub fn keycap_rects(&self) -> Vec<Rect> {
        let mut rects = Vec::with_capacity(self.keys.len());
        let h = self.size.height();
        let sep_w = if self.separator.is_empty() {
            0.0
        } else {
            self.size.estimate_text_width(&self.separator) + self.gap * 2.0
        };
        let mut x = self.origin.x;
        for (idx, key) in self.keys.iter().enumerate() {
            let w = if self.variant == KbdVariant::Plain {
                self.size.estimate_text_width(key).max(1.0)
            } else {
                self.size.measure_key_width(key)
            };
            rects.push(Rect::new(x, self.origin.y, w, h));
            x += w;
            if idx + 1 < self.keys.len() {
                x += if sep_w > 0.0 { sep_w } else { self.gap };
            }
        }
        rects
    }

    /// 计算相邻按键帽之间分隔符的布局矩形列表。
    #[must_use]
    pub fn separator_rects(&self) -> Vec<Rect> {
        let caps = self.keycap_rects();
        if caps.len() < 2 || self.separator.is_empty() {
            return Vec::new();
        }
        let h = self.size.height();
        caps.windows(2)
            .map(|pair| {
                let left = pair[0].max().x;
                let right = pair[1].origin.x;
                Rect::new(left, self.origin.y, (right - left).max(0.0), h)
            })
            .collect()
    }

    /// 计算整组组合键的外包矩形。
    #[must_use]
    pub fn bounds(&self) -> Rect {
        let rects = self.keycap_rects();
        let Some(first) = rects.first() else {
            return Rect::new(self.origin.x, self.origin.y, 0.0, self.size.height());
        };
        let last = rects.last().unwrap_or(first);
        Rect::new(
            first.origin.x,
            first.origin.y,
            (last.max().x - first.origin.x).max(0.0),
            self.size.height(),
        )
    }

    /// 返回用于无障碍播报的规范化组合键文本（如 `"Ctrl+Shift+P"`）。
    #[must_use]
    pub fn formatted_text(&self) -> String {
        self.keys.join(&self.separator)
    }
}

/// 发射组合键按键帽序列（每个键帽固定 2 个图元，24 态图元数恒定）。
#[must_use]
pub fn emit_kbd_chord(
    _node: u64,
    desc: &KbdChordDesc,
    state: ControlState,
    glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let rects = desc.keycap_rects();
    let sep_rects = desc.separator_rects();
    let z = desc.z;
    let has_box = desc.variant != KbdVariant::Plain;
    let box_prims = if has_box { rects.len() * 2 } else { 0 };
    let mut primitives = Vec::with_capacity(box_prims + sep_rects.len() * 2 + glyphs.len());
    let mut payloads = Vec::with_capacity(sep_rects.len() * 2 + glyphs.len());

    let (fill, border, lip_color, mut text_color) = desc.variant.resolve_tokens(state.disabled);
    if desc.variant == KbdVariant::Plain && !state.disabled && state.focused {
        text_color = Token::TEXT_PRIMARY;
    }

    if has_box {
        for r in &rects {
            let lip_r = Rect::new(r.origin.x, r.origin.y + 1.0, r.width(), r.height());
            primitives.push(surface(lip_r, CONTROL_RADIUS, lip_color, z));
            primitives.push(outlined(*r, CONTROL_RADIUS, fill, border, 1.0, 0.0, z + 1));
        }
    }

    // 绘制组合键分隔符（默认 `+` 十字微线段，24 态下数量恒定）。
    let sep_color = if state.disabled {
        Token::TEXT_DISABLED
    } else if desc.variant == KbdVariant::Plain && state.focused {
        Token::TEXT_PRIMARY
    } else {
        Token::TEXT_SECONDARY
    };
    for sr in &sep_rects {
        let cx = sr.origin.x + sr.width() * 0.5;
        let cy = sr.origin.y + sr.height() * 0.5;
        curve_stroke(
            [cx - 2.5, cy],
            [cx + 2.5, cy],
            1.2,
            sep_color,
            z + 1,
            &mut primitives,
            &mut payloads,
        );
        curve_stroke(
            [cx, cy - 2.5],
            [cx, cy + 2.5],
            1.2,
            sep_color,
            z + 1,
            &mut primitives,
            &mut payloads,
        );
    }

    if !glyphs.is_empty() {
        emit_glyphs(glyphs, text_color, z + 2, &mut primitives, &mut payloads);
    }

    let bounds = desc.bounds();
    let a11y = A11yNode::static_text(desc.formatted_text(), bounds).disabled(state.disabled);

    WidgetOutput {
        primitives,
        payloads,
        hit: None,
        a11y: Some(a11y),
        focusable: false,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kbd_normalizes_key_labels_and_converts_key_chord() {
        assert_eq!(normalize_key_label("ctrl"), "Ctrl");
        assert_eq!(normalize_key_label("escape"), "Esc");
        assert_eq!(normalize_key_label("p"), "P");
        assert_eq!(normalize_key_label("f12"), "F12");

        let chord = unbound_input::InputChord::character('p')
            .with_ctrl()
            .with_shift();
        let spec = unbound_input::ShortcutDisplaySpec::from_chord(chord);
        let desc = KbdChordDesc::from_step(
            Vec2::new(10.0, 10.0),
            &spec.branches[0].steps[0],
            KeyDisplayDialect::Windows,
        );
        assert_eq!(desc.keys, vec!["Ctrl", "Shift", "P"]);
        assert_eq!(desc.formatted_text(), "Ctrl+Shift+P");

        let rects = desc.keycap_rects();
        assert_eq!(rects.len(), 3);
        assert!(rects[0].max().x < rects[1].origin.x);
        assert!(rects[1].max().x < rects[2].origin.x);
    }

    #[test]
    fn kbd_and_kbd_chord_emit_a11y_and_stable_shape() {
        let single = KbdDesc::sized_at(Vec2::new(16.0, 16.0), "esc", KbdSize::Sm);
        let single_out = emit_kbd(1, &single, ControlState::default(), &[]);
        assert_eq!(single_out.a11y.as_ref().unwrap().label, "Esc");
        assert_eq!(single_out.primitives.len(), 2);

        let chord =
            KbdChordDesc::from_keys(Vec2::new(16.0, 48.0), &["ctrl", "k"]).with_size(KbdSize::Md);
        let chord_out = emit_kbd_chord(2, &chord, ControlState::default(), &[]);
        assert_eq!(chord_out.a11y.as_ref().unwrap().label, "Ctrl+K");
        // 2 个键帽（各 2 图元）+ 1 个 `+` 分隔符（2 线段）= 6 图元。
        assert_eq!(chord_out.primitives.len(), 6);

        // 全 24 态图元数恒定校验。
        for phase in [
            crate::PointerPhase::Idle,
            crate::PointerPhase::Hovered,
            crate::PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let st = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        assert_eq!(emit_kbd(1, &single, st, &[]).primitives.len(), 2);
                        assert_eq!(emit_kbd_chord(2, &chord, st, &[]).primitives.len(), 6);
                    }
                }
            }
        }
    }

    #[test]
    fn kbd_flat_subtle_outline_and_plain_tokens_and_24_state_stability() {
        // Subtle 与 Outline 移除 OUTLINE_STRONG 3D 唇边，采用 CONTROL_STROKE 细描边与 TEXT_SECONDARY 文本。
        assert_eq!(
            KbdVariant::Subtle.resolve_tokens(false),
            (
                Token::HOVER,
                Token::CONTROL_STROKE,
                Token::NONE,
                Token::TEXT_SECONDARY,
            )
        );
        assert_eq!(
            KbdVariant::Outline.resolve_tokens(false),
            (
                Token::NONE,
                Token::CONTROL_STROKE,
                Token::NONE,
                Token::TEXT_SECONDARY,
            )
        );
        assert_eq!(
            KbdVariant::Plain.resolve_tokens(false),
            (Token::NONE, Token::NONE, Token::NONE, Token::TEXT_SECONDARY)
        );
        assert_eq!(
            KbdVariant::Plain.resolve_tokens(true),
            (Token::NONE, Token::NONE, Token::NONE, Token::TEXT_DISABLED)
        );

        let plain_single = KbdDesc::sized_at(Vec2::new(16.0, 16.0), "esc", KbdSize::Xs)
            .with_variant(KbdVariant::Plain);
        let plain_chord = KbdChordDesc::from_keys(Vec2::new(16.0, 48.0), &["ctrl", "s"])
            .with_size(KbdSize::Xs)
            .with_variant(KbdVariant::Plain);

        // Plain 变体不发射键帽底板/外框图元，并在全部 24 态下保持图元数恒定。
        for phase in [
            crate::PointerPhase::Idle,
            crate::PointerPhase::Hovered,
            crate::PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let st = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        assert_eq!(emit_kbd(10, &plain_single, st, &[]).primitives.len(), 0);
                        // 仅包含 1 个 `+` 分隔符的 2 条线段。
                        assert_eq!(
                            emit_kbd_chord(11, &plain_chord, st, &[]).primitives.len(),
                            2
                        );
                    }
                }
            }
        }

        // Plain 变体在非禁用聚焦态升级前景至 TEXT_PRIMARY，禁用态仍维持 TEXT_DISABLED，图元数恒定。
        let sample_glyph = [GlyphQuad {
            rect: Rect::new(16.0, 18.0, 6.0, 10.0),
            uv: [0.0, 0.0, 1.0, 1.0],
            layer: 0,
            color: false,
            msdf: false,
            phase: 0,
        }];
        let idle_out = emit_kbd(12, &plain_single, ControlState::default(), &sample_glyph);
        assert_eq!(idle_out.primitives.len(), 1);
        assert_eq!(
            idle_out.primitives[0].fill_token_or_uv,
            u32::from(Token::TEXT_SECONDARY.raw())
        );

        let focused_state = ControlState {
            focused: true,
            focus_visible: true,
            ..ControlState::default()
        };
        let focused_out = emit_kbd(12, &plain_single, focused_state, &sample_glyph);
        assert_eq!(focused_out.primitives.len(), 1);
        assert_eq!(
            focused_out.primitives[0].fill_token_or_uv,
            u32::from(Token::TEXT_PRIMARY.raw())
        );

        let disabled_focused_state = ControlState {
            focused: true,
            focus_visible: true,
            disabled: true,
            ..ControlState::default()
        };
        let disabled_out = emit_kbd(12, &plain_single, disabled_focused_state, &sample_glyph);
        assert_eq!(disabled_out.primitives.len(), 1);
        assert_eq!(
            disabled_out.primitives[0].fill_token_or_uv,
            u32::from(Token::TEXT_DISABLED.raw())
        );
    }

    #[test]
    fn fallback_width_accounts_for_cjk_and_fullwidth_characters() {
        let cjk = "任意字符"; // lang-ok: CJK wide keycap measurement fixture
        let mixed = "Ctrl+任意"; // lang-ok: mixed ASCII and CJK keycap fixture
        let fullwidth = "ＡＢＣＤ"; // lang-ok: fullwidth Latin measurement fixture
        let ascii_four = "Ctrl";

        for size in [KbdSize::Xs, KbdSize::Sm, KbdSize::Md] {
            let ascii_w = size.measure_key_width(ascii_four);
            let cjk_w = size.measure_key_width(cjk);
            let fullwidth_w = size.measure_key_width(fullwidth);

            // 4 个全角汉字/全角字母的估算宽度必须显著大于 4 个 ASCII 半角字符，
            // 且至少容纳 4 * font_size + 2 * padding_x，避免宽字符越出胶囊右边界。
            let min_expected_cjk = 4.0 * size.font_size() + size.padding_x() * 2.0;
            assert!(
                cjk_w > ascii_w + 12.0 && cjk_w >= min_expected_cjk,
                "{size:?}: CJK width {cjk_w} must exceed ASCII {ascii_w} and >= {min_expected_cjk}"
            );
            assert!(
                fullwidth_w >= min_expected_cjk,
                "{size:?}: fullwidth width {fullwidth_w} must be >= {min_expected_cjk}"
            );

            // KbdContent::measure_width(_, None) 必须与 KbdSize::measure_key_width 一致。
            let content_w = KbdContent::Text(cjk.to_owned()).measure_width(size, None);
            assert!(
                (content_w - cjk_w).abs() < 0.01,
                "{size:?}: KbdContent fallback width {content_w} must match measure_key_width {cjk_w}"
            );

            // 混合字符串宽度大于纯 ASCII 等字符数。
            let mixed_w = size.measure_key_width(mixed);
            assert!(
                mixed_w > size.measure_key_width("Ctrl+AB"),
                "{size:?}: mixed width {mixed_w} must exceed same-length ASCII"
            );

            // KbdChordDesc::keycap_rects 在 Subtle 与 Plain 下均需按宽字符分配且不重叠。
            let chord = KbdChordDesc::from_keys(Vec2::ZERO, &["Ctrl", cjk]).with_size(size);
            let rects = chord.keycap_rects();
            assert_eq!(rects.len(), 2);
            assert!(rects[1].width() >= min_expected_cjk);
            assert!(rects[0].max().x < rects[1].origin.x);

            let plain_chord = chord.with_variant(KbdVariant::Plain);
            let plain_rects = plain_chord.keycap_rects();
            assert_eq!(plain_rects.len(), 2);
            assert!(plain_rects[1].width() >= 4.0 * size.font_size());
            assert!(plain_rects[0].max().x < plain_rects[1].origin.x);
        }
    }

    #[test]
    fn shaper_path_expands_for_real_glyph_bounds_and_centers_horizontally_and_vertically() {
        use unbound_gpu::data::PrimType;

        // 模拟真实 TextSystem::shape_line：origin 为 1.4*font_size 行盒顶边，
        // 字形基线落在 +0.8*line_height，且宽字符故意大于回退估算以验证实测扩宽。
        let mut mock_shaper = |text: &str, origin: Vec2, font_size: f32| -> Vec<GlyphQuad> {
            let line_h = (font_size * 1.4).round();
            let glyph_h = font_size * 0.76;
            let baseline_y = origin.y + line_h * 0.8;
            let top_y = baseline_y - glyph_h;
            let mut cursor_x = origin.x;
            let mut quads = Vec::new();
            for ch in text.chars() {
                let adv = if is_east_asian_wide(ch) {
                    font_size * 1.2
                } else if ch.is_ascii() {
                    font_size * 0.52
                } else {
                    font_size * 0.8
                };
                quads.push(GlyphQuad {
                    rect: Rect::new(cursor_x, top_y, adv, glyph_h),
                    uv: [0.0, 0.0, 1.0, 1.0],
                    layer: 0,
                    color: false,
                    msdf: false,
                    phase: 0,
                });
                cursor_x += adv;
            }
            quads
        };

        let samples = [
            "Ctrl",
            "Backspace",
            "↑",
            "任意字符",  // lang-ok: CJK wide keycap centering fixture
            "Ctrl+任意", // lang-ok: mixed ASCII and CJK keycap centering fixture
        ];

        for size in [KbdSize::Xs, KbdSize::Sm, KbdSize::Md] {
            for label in samples {
                let desc = KbdDesc::sized_at(Vec2::new(20.0, 14.0), label, size);
                let out = emit_kbd_with_shaper(1, &desc, ControlState::default(), &mut mock_shaper);

                // 第 2 个 RoundedRect（z + 1）是键帽主体外框。
                let cap_prim = out
                    .primitives
                    .iter()
                    .filter(|p| p.prim_type() == PrimType::RoundedRect)
                    .nth(1)
                    .expect("boxed Kbd must emit body RoundedRect");
                let cap_x = cap_prim.local_pos[0];
                let cap_y = cap_prim.local_pos[1];
                let cap_w = cap_prim.size[0];
                let cap_h = cap_prim.size[1];

                let mut min_x = f32::INFINITY;
                let mut min_y = f32::INFINITY;
                let mut max_x = f32::NEG_INFINITY;
                let mut max_y = f32::NEG_INFINITY;
                for p in out
                    .primitives
                    .iter()
                    .filter(|p| p.prim_type() == PrimType::Glyph)
                {
                    min_x = min_x.min(p.local_pos[0]);
                    min_y = min_y.min(p.local_pos[1]);
                    max_x = max_x.max(p.local_pos[0] + p.size[0]);
                    max_y = max_y.max(p.local_pos[1] + p.size[1]);
                }
                assert!(min_x.is_finite(), "label '{label}' must emit glyphs");
                let ink_w = max_x - min_x;
                assert!(
                    cap_w >= ink_w + size.padding_x() * 2.0 - 0.05,
                    "{size:?} '{label}': cap_w={cap_w} < ink_w={ink_w} + 2*pad"
                );
                assert!(
                    min_x >= cap_x + size.padding_x() - 0.5
                        && max_x <= cap_x + cap_w - size.padding_x() + 0.5,
                    "{size:?} '{label}': glyph X [{min_x}, {max_x}] overflowed cap [{cap_x}, {}]",
                    cap_x + cap_w
                );
                assert!(
                    min_y >= cap_y - 0.5 && max_y <= cap_y + cap_h + 0.5,
                    "{size:?} '{label}': glyph Y [{min_y}, {max_y}] overflowed cap [{cap_y}, {}]",
                    cap_y + cap_h
                );

                let glyph_cx = (min_x + max_x) * 0.5;
                let glyph_cy = (min_y + max_y) * 0.5;
                let cap_cx = cap_x + cap_w * 0.5;
                let cap_cy = cap_y + cap_h * 0.5;
                assert!(
                    (glyph_cx - cap_cx).abs() <= 0.5,
                    "{size:?} '{label}': glyph_cx={glyph_cx} != cap_cx={cap_cx}"
                );
                assert!(
                    (glyph_cy - cap_cy).abs() <= 0.5,
                    "{size:?} '{label}': glyph_cy={glyph_cy} != cap_cy={cap_cy}"
                );
            }
        }
    }
}
