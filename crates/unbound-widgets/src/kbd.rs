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
    KeyCapTokenIr, KeyDisplayDialect, MouseButton, ShortcutStepIr,
    WheelDirection,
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

    /// 估算文本键帽整体宽度（保证 `>= min_width()` 且绝不截断内部字符）。
    #[must_use]
    pub fn measure_key_width(self, label: &str) -> f32 {
        let chars = label.chars().count() as f32;
        (chars * self.char_width() + self.padding_x() * 2.0).max(self.min_width())
    }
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
    /// 解析 `(fill, border, lip, text)` 主题令牌。
    #[must_use]
    pub const fn resolve_tokens(self, disabled: bool) -> (Token, Token, Token, Token) {
        if disabled {
            return match self {
                Self::Plain => (
                    Token::NONE,
                    Token::NONE,
                    Token::NONE,
                    Token::TEXT_DISABLED,
                ),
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
            Self::Plain => (
                Token::NONE,
                Token::NONE,
                Token::NONE,
                Token::TEXT_SECONDARY,
            ),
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
                ctx.measure_line(text, size.font_size(), weight).x
            } else {
                text.chars().count() as f32 * size.char_width()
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
        let weight = if variant == KbdVariant::Plain { 400 } else { 500 };
        let inner_w = self.measure_inner_width(size, weight, text_ctx);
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
    let glyphs = match text_ctx {
        Some(ctx) => shape_kbd_content_with_ctx(desc, ctx),
        None => Vec::new(),
    };
    emit_kbd_inner(desc, state, &glyphs)
}

/// 通过外部字形塑形回调发射单个按键帽（零私有图集）。
#[must_use]
pub fn emit_kbd_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    _node: u64,
    desc: &KbdDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let glyphs = shape_kbd_content_with_shaper(desc, &mut shape);
    emit_kbd_inner(desc, state, &glyphs)
}

fn shape_kbd_content_with_ctx(desc: &KbdDesc, ctx: &mut TextCtx<'_>) -> Vec<GlyphQuad> {
    let r = desc.rect;
    let font_size = desc.size.font_size();
    let is_plain = desc.variant == KbdVariant::Plain;
    let pad_x = if is_plain { 0.0 } else { desc.size.padding_x() };
    let weight = if is_plain { 400 } else { 500 };
    match &desc.content {
        KbdContent::Text(label) => {
            if label.is_empty() {
                Vec::new()
            } else {
                ctx.shape_line(label, r, font_size, weight, AlignX::Center, AlignY::Middle)
            }
        }
        KbdContent::Mouse { action_label, .. } | KbdContent::Wheel { action_label, .. } => {
            if let Some(action) = action_label {
                let text_x = r.origin.x + pad_x + MICRO_ICON_WIDTH + MICRO_ICON_ACTION_GAP;
                let text_w = (r.max().x - pad_x - text_x).max(0.0);
                let text_rect = Rect::new(text_x, r.origin.y, text_w, r.height());
                ctx.shape_line(action, text_rect, font_size, weight, AlignX::Left, AlignY::Middle)
            } else {
                Vec::new()
            }
        }
    }
}

fn shape_kbd_content_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    desc: &KbdDesc,
    shape: &mut F,
) -> Vec<GlyphQuad> {
    let r = desc.rect;
    let font_size = desc.size.font_size();
    let pad_x = if desc.variant == KbdVariant::Plain {
        0.0
    } else {
        desc.size.padding_x()
    };
    match &desc.content {
        KbdContent::Text(label) => {
            if label.is_empty() {
                Vec::new()
            } else {
                let est_w = (label.chars().count() as f32 * desc.size.char_width()).min(r.width());
                let x = r.origin.x + ((r.width() - est_w) * 0.5).max(0.0);
                let y = r.origin.y + ((r.height() - font_size) * 0.5).max(0.0);
                shape(label, Vec2::new(x, y), font_size)
            }
        }
        KbdContent::Mouse { action_label, .. } | KbdContent::Wheel { action_label, .. } => {
            if let Some(action) = action_label {
                let x = r.origin.x + pad_x + MICRO_ICON_WIDTH + MICRO_ICON_ACTION_GAP;
                let y = r.origin.y + ((r.height() - font_size) * 0.5).max(0.0);
                shape(action, Vec2::new(x, y), font_size)
            } else {
                Vec::new()
            }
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

    let (fill, border, lip_color, text_color) = desc.variant.resolve_tokens(state.disabled);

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

fn micro_icon_rect(
    cap_rect: Rect,
    size: KbdSize,
    variant: KbdVariant,
    has_action: bool,
) -> Rect {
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
        MouseButton::Left => Rect::new(body_x + 1.0, body_y + 1.0, body_w * 0.5 - 1.5, split_y - body_y - 1.5),
        MouseButton::Right => Rect::new(mid_x + 0.5, body_y + 1.0, body_w * 0.5 - 1.5, split_y - body_y - 1.5),
        MouseButton::Middle => Rect::new(mid_x - 1.5, body_y + 1.5, 3.0, (split_y - body_y - 2.5).max(2.0)),
        MouseButton::X1 => Rect::new(body_x - 1.0, body_y + body_h * 0.52, 2.5, body_h * 0.24),
        MouseButton::X2 => Rect::new(body_x - 1.0, body_y + body_h * 0.30, 2.5, body_h * 0.24),
        MouseButton::Other(_) => Rect::new(body_x + 2.0, split_y + 2.0, body_w - 4.0, body_h * 0.3),
    };

    primitives.push(surface(highlight_rect, 0.0, color, z));
    primitives.push(outlined(body, CONTROL_RADIUS, Token::NONE, color, 1.1, 0.0, z));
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
            curve_stroke([cx, cy + arm], [cx, cy - arm], 1.1, color, z, primitives, payloads);
            curve_stroke([cx - arm * 0.7, cy - arm * 0.2], [cx, cy - arm], 1.1, color, z, primitives, payloads);
            curve_stroke([cx + arm * 0.7, cy - arm * 0.2], [cx, cy - arm], 1.1, color, z, primitives, payloads);
        }
        WheelDirection::Down => {
            curve_stroke([cx, cy - arm], [cx, cy + arm], 1.1, color, z, primitives, payloads);
            curve_stroke([cx - arm * 0.7, cy + arm * 0.2], [cx, cy + arm], 1.1, color, z, primitives, payloads);
            curve_stroke([cx + arm * 0.7, cy + arm * 0.2], [cx, cy + arm], 1.1, color, z, primitives, payloads);
        }
        WheelDirection::Left => {
            curve_stroke([cx + arm, cy], [cx - arm, cy], 1.1, color, z, primitives, payloads);
            curve_stroke([cx - arm * 0.2, cy - arm * 0.7], [cx - arm, cy], 1.1, color, z, primitives, payloads);
            curve_stroke([cx - arm * 0.2, cy + arm * 0.7], [cx - arm, cy], 1.1, color, z, primitives, payloads);
        }
        WheelDirection::Right => {
            curve_stroke([cx - arm, cy], [cx + arm, cy], 1.1, color, z, primitives, payloads);
            curve_stroke([cx + arm * 0.2, cy - arm * 0.7], [cx + arm, cy], 1.1, color, z, primitives, payloads);
            curve_stroke([cx + arm * 0.2, cy + arm * 0.7], [cx + arm, cy], 1.1, color, z, primitives, payloads);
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
            self.separator.chars().count() as f32 * self.size.char_width() + self.gap * 2.0
        };
        let mut x = self.origin.x;
        for (idx, key) in self.keys.iter().enumerate() {
            let w = if self.variant == KbdVariant::Plain {
                (key.chars().count() as f32 * self.size.char_width()).max(1.0)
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

    let (fill, border, lip_color, text_color) = desc.variant.resolve_tokens(state.disabled);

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

        let chord = unbound_input::InputChord::character('p').with_ctrl().with_shift();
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

        let chord = KbdChordDesc::from_keys(Vec2::new(16.0, 48.0), &["ctrl", "k"])
            .with_size(KbdSize::Md);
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

        let plain_single =
            KbdDesc::sized_at(Vec2::new(16.0, 16.0), "esc", KbdSize::Xs).with_variant(KbdVariant::Plain);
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
                        assert_eq!(emit_kbd_chord(11, &plain_chord, st, &[]).primitives.len(), 2);
                    }
                }
            }
        }
    }
}
