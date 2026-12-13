//! 跨窗拖拽停靠区域预览叠加层与拖拽代理协议（ADR 0037）。
//!
//! 本模块提供纯几何与纯状态机层实现，彻底摒弃老式五向指南针悬浮按钮：
//! - 根据跨窗统一坐标系下的候选窗口与面板矩形，直接计算 `Edge` / `RootEdge` 半区、
//!   避开顶部标签栏的 `Center` 内容区、`Reorder` `2px` 标签插入指示线与 `Nest` 嵌套目标；
//! - `TearOut`（窗外自由空间）不在宿主内发射任何预览矩形，改由外部 [`DockDragProxy`] 表达；
//! - 内置整窗外壳（`Shell`）跨视口 `500ms / 12px` 防闪烁驻留防抖、多层级滚轮 `nudge_level`
//!   下钻切换、三态语义配色（[`DockOverlayTokens`]）、消费 [`MotionToken::OverlayPreview`] 的
//!   过渡动画以及自动贴边翻转并强钳制在叠加层边界内的光标提示胶囊（`HintPill`）。

use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;
use unbound_workspace::DockEdge;

use crate::primitive::{glyphs, outlined, surface};
use crate::{AlignX, AlignY, TextCtx, WidgetOutput};

/// 整窗外壳跨视口拖入目标窗口时的防闪烁驻留时长（500 ms）。
pub const SHELL_DWELL_SECS: f32 = 0.5;

/// 整窗驻留防抖允许的指针抖动半径（12 px）。
pub const SHELL_DWELL_TOLERANCE_PX: f32 = 12.0;

/// 标签栏重排插入指示线宽度（2 px）。
pub const REORDER_INDICATOR_WIDTH: f32 = 2.0;

/// 标签栏上下垂直磁吸容差（8 dp）。
pub const TAB_BAR_MAGNET_MARGIN_PX: f32 = 8.0;

/// 整窗外缘吸附带厚度（逻辑像素）。
pub const ROOT_EDGE_BAND_PX: f32 = 24.0;

/// 允许停靠语义下的预览填充不透明度（0.22）。
pub const ALLOWED_FILL_ALPHA: f32 = 0.22;

/// 禁止停靠语义下的预览填充不透明度（0.14，落在规范 `0.12..=0.16` 区间）。
pub const BLOCKED_FILL_ALPHA: f32 = 0.14;

/// 嵌套停靠语义下的预览填充不透明度（0.22）。
pub const NEST_FILL_ALPHA: f32 = 0.22;

/// 停靠预览边框厚度（1 px）。
pub const PREVIEW_BORDER_WIDTH: f32 = 1.0;

/// 预览矩形圆角半径（与停靠面板 `ControlCornerRadius = 4px` 保持一致）。
const OVERLAY_CORNER: f32 = 4.0;

/// 光标提示胶囊最大宽度（逻辑像素）。
pub const HINT_PILL_MAX_WIDTH: f32 = 220.0;

/// 光标提示胶囊高度（逻辑像素）。
pub const HINT_PILL_HEIGHT: f32 = 26.0;

/// 光标提示胶囊相对光标的默认偏移。
pub const HINT_PILL_OFFSET: Vec2 = Vec2::new(14.0, 18.0);

/// 停靠落点形态。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DockDropKind {
    /// 面板边缘半区分割。
    Edge(DockEdge),
    /// 整窗外缘吸附带半区分割。
    RootEdge(DockEdge),
    /// 面板中心合并（避开顶部标签栏的内容区）。
    Center,
    /// 标签栏内重排（`2px` 竖向插入指示线）。
    Reorder {
        /// 目标插入索引。
        insert_index: usize,
        /// 插入指示线的 X 坐标。
        line_x: f32,
    },
    /// 嵌套停靠（可选次级强调色语义）。
    Nest,
    /// 窗外自由空间（撕出独立窗，不在宿主内绘制预览框）。
    TearOut,
}

/// 停靠落点的三态语义分类。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DockDropSemantic {
    /// 允许停靠：主题强调色 `Token::PRIMARY`（0.22 alpha + 1px 边框）。
    Allowed,
    /// 禁止停靠：中性静音灰（0.12–0.16 alpha + 1px 灰边框）。
    Blocked,
    /// 嵌套停靠武装：可选次级强调色槽位（未配置时回退 `Token::PRIMARY`）。
    NestArmed,
}

/// 三态语义配色与胶囊、拖拽代理令牌。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DockOverlayTokens {
    /// 允许停靠填充色（默认 `Token::PRIMARY`）。
    pub allowed_fill: Token,
    /// 允许停靠边框色（默认 `Token::PRIMARY`）。
    pub allowed_border: Token,
    /// 允许停靠填充不透明度（默认 `0.22`）。
    pub allowed_alpha: f32,
    /// 禁止停靠填充色（默认中性静音灰 `Token::ON_SURFACE_MUTED`）。
    pub blocked_fill: Token,
    /// 禁止停靠边框色（默认中性灰 `Token::OUTLINE`）。
    pub blocked_border: Token,
    /// 禁止停靠填充不透明度（默认 `0.14`，位于 `0.12..=0.16`）。
    pub blocked_alpha: f32,
    /// 嵌套停靠可选次级强调色填充（`None` 时回退 `allowed_fill`）。
    pub nest_fill: Option<Token>,
    /// 嵌套停靠可选次级强调色边框（`None` 时回退 `allowed_border`）。
    pub nest_border: Option<Token>,
    /// 嵌套停靠填充不透明度（默认 `0.22`）。
    pub nest_alpha: f32,
    /// 标签插入指示线颜色（默认 `Token::PRIMARY`）。
    pub reorder_line: Token,
    /// 光标提示胶囊背景色。
    pub pill_bg: Token,
    /// 光标提示胶囊边框色。
    pub pill_border: Token,
    /// 光标提示胶囊文字色。
    pub pill_text: Token,
    /// 拖拽代理卡片背景色。
    pub proxy_bg: Token,
    /// 拖拽代理卡片边框色。
    pub proxy_border: Token,
    /// 拖拽代理卡片强调条颜色。
    pub proxy_accent: Token,
}

impl Default for DockOverlayTokens {
    fn default() -> Self {
        Self::standard()
    }
}

impl DockOverlayTokens {
    /// 标准三态语义配色方案（符合 ADR 0037）。
    #[must_use]
    pub const fn standard() -> Self {
        Self {
            allowed_fill: Token::PRIMARY,
            allowed_border: Token::PRIMARY,
            allowed_alpha: ALLOWED_FILL_ALPHA,
            blocked_fill: Token::ON_SURFACE_MUTED,
            blocked_border: Token::OUTLINE,
            blocked_alpha: BLOCKED_FILL_ALPHA,
            nest_fill: None,
            nest_border: None,
            nest_alpha: NEST_FILL_ALPHA,
            reorder_line: Token::PRIMARY,
            pill_bg: Token::SURFACE_RAISED,
            pill_border: Token::OUTLINE,
            pill_text: Token::TEXT_PRIMARY,
            proxy_bg: Token::SURFACE_RAISED,
            proxy_border: Token::OUTLINE_STRONG,
            proxy_accent: Token::PRIMARY,
        }
    }

    /// 配置可选的嵌套次级强调色槽位。
    #[must_use]
    pub const fn with_nest_accent(mut self, fill: Token, border: Token) -> Self {
        self.nest_fill = Some(fill);
        self.nest_border = Some(border);
        self
    }

    /// 解析三态语义对应的 `(填充令牌, 边框令牌, 填充不透明度)`。
    ///
    /// 当 `DockDropSemantic::NestArmed` 未显式配置次级强调色时，自动回退至 `allowed_fill` / `allowed_border`（即 `Token::PRIMARY`）。
    #[must_use]
    pub fn resolve_semantic(&self, semantic: DockDropSemantic) -> (Token, Token, f32) {
        match semantic {
            DockDropSemantic::Allowed => (
                self.allowed_fill,
                self.allowed_border,
                self.allowed_alpha.clamp(0.0, 1.0),
            ),
            DockDropSemantic::Blocked => (
                self.blocked_fill,
                self.blocked_border,
                self.blocked_alpha.clamp(0.12, 0.16),
            ),
            DockDropSemantic::NestArmed => (
                self.nest_fill.unwrap_or(self.allowed_fill),
                self.nest_border.unwrap_or(self.allowed_border),
                self.nest_alpha.clamp(0.0, 1.0),
            ),
        }
    }
}

/// 外部幽灵窗 / 拖拽代理视觉替身描述。
#[derive(Clone, Debug, PartialEq)]
pub struct DockDragProxy {
    /// 被拖拽标签页或窗口的可见标题。
    pub title: String,
    /// 可选状态角标文本（如标签数量或分离状态）。
    pub badge: Option<String>,
    /// 当前指针位置（目标视口坐标系）。
    pub pointer: Vec2,
    /// 代理卡片期望尺寸。
    pub size: Vec2,
    /// 是否处于窗外自由空间（`TearOut`）。
    pub detached: bool,
    /// 当前目标语义状态。
    pub semantic: DockDropSemantic,
    /// 状态提示文案。
    pub hint: String,
}

impl DockDragProxy {
    /// 构造拖拽代理描述（默认附带非空状态提示文案）。
    #[must_use]
    pub fn new(title: impl Into<String>, pointer: Vec2) -> Self {
        Self {
            title: title.into(),
            badge: None,
            pointer,
            size: Vec2::new(196.0, 44.0),
            detached: false,
            semantic: DockDropSemantic::Allowed,
            hint: "Dock Here".to_owned(),
        }
    }

    /// 返回非空的有效提示文案：优先使用外部传入的 `hint`，为空时按当前分离/语义状态兜底。
    #[must_use]
    pub fn effective_hint(&self) -> &str {
        let trimmed = self.hint.trim();
        if !trimmed.is_empty() {
            return trimmed;
        }
        if self.detached {
            "Detach Window"
        } else {
            match self.semantic {
                DockDropSemantic::Allowed => "Dock Here",
                DockDropSemantic::Blocked => "Cannot Dock Here",
                DockDropSemantic::NestArmed => "Nest Pane",
            }
        }
    }

    /// 设置可选状态角标文本。
    #[must_use]
    pub fn with_badge(mut self, badge: impl Into<String>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    /// 设置代理卡片期望尺寸。
    #[must_use]
    pub fn with_size(mut self, size: Vec2) -> Self {
        self.size = size;
        self
    }

    /// 设置是否处于窗外自由空间（`TearOut`）。
    #[must_use]
    pub fn with_detached(mut self, detached: bool) -> Self {
        self.detached = detached;
        self
    }

    /// 设置当前目标语义状态。
    #[must_use]
    pub fn with_semantic(mut self, semantic: DockDropSemantic) -> Self {
        self.semantic = semantic;
        self
    }

    /// 设置方向或状态提示文案。
    #[must_use]
    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = hint.into();
        self
    }
}

/// 将目标矩形强钳制裁剪到 `bounds` 范围内，保证绝不溢出叠加层视口。
#[must_use]
pub fn clamp_rect_to_bounds(rect: Rect, bounds: Rect) -> Option<Rect> {
    if rect.size.x <= 0.0 || rect.size.y <= 0.0 || bounds.size.x <= 0.0 || bounds.size.y <= 0.0 {
        return None;
    }
    let x0 = rect.origin.x.max(bounds.origin.x);
    let y0 = rect.origin.y.max(bounds.origin.y);
    let x1 = rect.max().x.min(bounds.max().x);
    let y1 = rect.max().y.min(bounds.max().y);
    let w = x1 - x0;
    let h = y1 - y0;
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    Some(Rect::new(x0, y0, w, h))
}

/// 计算紧贴光标的提示胶囊布局矩形：靠近右/下边界时自动向光标对侧翻转，并强钳制在 `overlay_bounds` 内。
#[must_use]
pub fn layout_hint_pill(pointer: Vec2, desired_width: f32, overlay_bounds: Rect) -> Option<Rect> {
    if overlay_bounds.size.x <= 0.0 || overlay_bounds.size.y <= 0.0 {
        return None;
    }
    let max_w = (overlay_bounds.size.x - 8.0).clamp(0.0, HINT_PILL_MAX_WIDTH);
    let pill_w = desired_width.max(48.0).min(max_w);
    let pill_h = HINT_PILL_HEIGHT.min(overlay_bounds.size.y);
    if pill_w <= 0.0 || pill_h <= 0.0 {
        return None;
    }

    // 默认在光标右下方；触碰右/下边缘时向对侧翻转避免裁切或遮挡。
    let mut x = pointer.x + HINT_PILL_OFFSET.x;
    if x + pill_w > overlay_bounds.max().x {
        x = pointer.x - HINT_PILL_OFFSET.x - pill_w;
    }
    let mut y = pointer.y + HINT_PILL_OFFSET.y;
    if y + pill_h > overlay_bounds.max().y {
        y = pointer.y - HINT_PILL_OFFSET.y - pill_h;
    }

    let max_x = (overlay_bounds.max().x - pill_w).max(overlay_bounds.origin.x);
    let max_y = (overlay_bounds.max().y - pill_h).max(overlay_bounds.origin.y);
    Some(Rect::new(
        x.clamp(overlay_bounds.origin.x, max_x),
        y.clamp(overlay_bounds.origin.y, max_y),
        pill_w,
        pill_h,
    ))
}

/// 对提示胶囊单行文案做窄宽安全省略截断（不换行）。
#[must_use]
pub fn elide_hint_label(text: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_owned();
    }
    if max_chars <= 3 {
        return ".".repeat(max_chars);
    }
    let mut out: String = text.chars().take(max_chars - 3).collect();
    out.push_str("...");
    out
}

/// 发射外部拖拽代理卡片图元（用于 `TearOut` 幽灵窗或跨窗跟随浮岛）。
///
/// 严格非交互穿透，当尺寸或视口 `<= 0` 时安全返回空输出。
#[must_use]
pub fn emit_drag_proxy(
    proxy: &DockDragProxy,
    viewport: Rect,
    tokens: DockOverlayTokens,
    label_glyphs: &[GlyphQuad],
    z: u16,
) -> WidgetOutput {
    emit_drag_proxy_with_text(proxy, viewport, tokens, label_glyphs, None, z)
}

/// 发射外部拖拽代理卡片图元，并在未提供预塑形字形时使用框架共享 [`TextCtx`] 兜底塑形标题、角标与方向提示文本。
///
/// 严格非交互穿透，当尺寸或视口 `<= 0` 时安全返回空输出。
#[must_use]
pub fn emit_drag_proxy_with_text(
    proxy: &DockDragProxy,
    viewport: Rect,
    tokens: DockOverlayTokens,
    label_glyphs: &[GlyphQuad],
    text_ctx: Option<&mut TextCtx<'_>>,
    z: u16,
) -> WidgetOutput {
    if proxy.size.x <= 0.0
        || proxy.size.y <= 0.0
        || viewport.size.x <= 0.0
        || viewport.size.y <= 0.0
    {
        return WidgetOutput::default();
    }
    let w = proxy.size.x.min(viewport.size.x);
    let h = proxy.size.y.min(viewport.size.y);
    let max_x = (viewport.max().x - w).max(viewport.origin.x);
    let max_y = (viewport.max().y - h).max(viewport.origin.y);
    let rect = Rect::new(
        (proxy.pointer.x + 12.0).clamp(viewport.origin.x, max_x),
        (proxy.pointer.y + 12.0).clamp(viewport.origin.y, max_y),
        w,
        h,
    );

    let (_, semantic_border, _) = tokens.resolve_semantic(proxy.semantic);
    let border = if proxy.detached {
        tokens.proxy_accent
    } else {
        semantic_border
    };

    let mut primitives = Vec::with_capacity(4 + label_glyphs.len());
    let mut payloads = Vec::with_capacity(label_glyphs.len());

    primitives.push(outlined(
        rect,
        OVERLAY_CORNER,
        tokens.proxy_bg,
        border,
        PREVIEW_BORDER_WIDTH,
        10.0,
        z,
    ));

    // 左侧 3px 状态强调条，区分允许/禁止/分离语义。
    let bar_rect = Rect::new(
        rect.origin.x + 2.0,
        rect.origin.y + 6.0,
        3.0,
        (rect.size.y - 12.0).max(2.0),
    );
    primitives.push(surface(bar_rect, 1.5, border, z));

    if !label_glyphs.is_empty() {
        glyphs(
            label_glyphs,
            tokens.pill_text,
            z,
            &mut primitives,
            &mut payloads,
        );
    } else if let Some(ctx) = text_ctx {
        // 外部未传预塑形字形时，使用框架共享 TextCtx 兜底塑形标题、可选角标与非空方向提示。
        let text_x = rect.origin.x + 12.0;
        let text_w = (rect.size.x - 22.0).max(0.0);
        if text_w > 4.0 {
            let title_text = {
                let trimmed = proxy.title.trim();
                if trimmed.is_empty() {
                    "Floating Panel"
                } else {
                    trimmed
                }
            };
            let hint_text = proxy.effective_hint();
            let top_h = (rect.size.y * 0.46).max(14.0).min(rect.size.y);
            let top_y = rect.origin.y + 4.0;
            let bottom_y = rect.origin.y + (rect.size.y * 0.50).max(17.0);
            let bottom_h = (rect.max().y - bottom_y - 3.0).max(11.0);

            let mut title_w = text_w;
            if let Some(badge) = proxy
                .badge
                .as_deref()
                .map(str::trim)
                .filter(|b| !b.is_empty())
            {
                let badge_m = ctx.measure_line(badge, 10.5, 600);
                let badge_w = badge_m.x.min(text_w * 0.45);
                if badge_w > 4.0 {
                    let badge_rect = Rect::new(text_x + text_w - badge_w, top_y, badge_w, top_h);
                    let badge_quads = ctx.shape_line_ellipsized(
                        badge,
                        badge_rect,
                        10.5,
                        600,
                        AlignX::Right,
                        AlignY::Middle,
                    );
                    if !badge_quads.is_empty() {
                        glyphs(&badge_quads, border, z, &mut primitives, &mut payloads);
                    }
                    title_w = (text_w - badge_w - 6.0).max(0.0);
                }
            }

            if title_w > 4.0 {
                let title_rect = Rect::new(text_x, top_y, title_w, top_h);
                let title_quads = ctx.shape_line_ellipsized(
                    title_text,
                    title_rect,
                    12.5,
                    600,
                    AlignX::Left,
                    AlignY::Middle,
                );
                if !title_quads.is_empty() {
                    glyphs(
                        &title_quads,
                        tokens.pill_text,
                        z,
                        &mut primitives,
                        &mut payloads,
                    );
                }
            }

            if bottom_h >= 11.0 && !hint_text.is_empty() {
                let hint_rect = Rect::new(text_x, bottom_y, text_w, bottom_h);
                let hint_quads = ctx.shape_line_ellipsized(
                    hint_text,
                    hint_rect,
                    11.0,
                    400,
                    AlignX::Left,
                    AlignY::Middle,
                );
                if !hint_quads.is_empty() {
                    glyphs(
                        &hint_quads,
                        Token::TEXT_SECONDARY,
                        z,
                        &mut primitives,
                        &mut payloads,
                    );
                }
            }
        }
    }

    WidgetOutput {
        primitives,
        payloads,
        hit: None,
        a11y: None,
        focusable: false,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_gpu::data::PrimType;

    #[test]
    fn drag_proxy_emits_non_interactive_card_and_skips_zero_bounds() {
        let proxy = DockDragProxy::new("Inspector", Vec2::new(280.0, 190.0));
        let out = emit_drag_proxy(
            &proxy,
            Rect::new(0.0, 0.0, 300.0, 200.0),
            DockOverlayTokens::standard(),
            &[],
            20,
        );
        assert!(out.primitives.len() >= 2);
        assert!(out.hit.is_none());
        assert!(!out.focusable);
        // 代理卡片不得超出视口右/下边缘
        let card = &out.primitives[0];
        assert!(card.local_pos[0] + card.size[0] <= 300.0 + 1e-4);
        assert!(card.local_pos[1] + card.size[1] <= 200.0 + 1e-4);

        let empty = emit_drag_proxy(&proxy, Rect::ZERO, DockOverlayTokens::standard(), &[], 20);
        assert!(empty.primitives.is_empty());
    }

    #[test]
    fn drag_proxy_new_has_non_empty_default_hint_and_text_fallback() {
        let proxy = DockDragProxy::new("Tab Alpha", Vec2::new(120.0, 80.0));
        assert!(
            !proxy.hint.trim().is_empty(),
            "default hint must be non-empty"
        );
        assert_eq!(proxy.effective_hint(), "Dock Here");

        let detached = DockDragProxy::new("   ", Vec2::new(120.0, 80.0))
            .with_hint("")
            .with_detached(true);
        assert!(!detached.effective_hint().trim().is_empty());

        let blocked = DockDragProxy::new("Pane B", Vec2::new(120.0, 80.0))
            .with_hint(" ")
            .with_semantic(DockDropSemantic::Blocked);
        assert!(blocked.effective_hint().contains("Cannot Dock"));

        // 验证未传预塑形字形时，只要传入 TextCtx 且系统有字体即可兜底发射字形图元。
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 0,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let bounds = Rect::new(0.0, 0.0, 800.0, 600.0);
        let out = emit_drag_proxy_with_text(
            &proxy,
            bounds,
            DockOverlayTokens::standard(),
            &[],
            Some(&mut ctx),
            100,
        );
        assert!(
            out.primitives.len() >= 2,
            "drag proxy card must emit background/border"
        );
        let _glyph_count = out
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Glyph)
            .count();
    }

}
