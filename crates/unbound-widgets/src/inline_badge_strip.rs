//! 行内多徽标溢出折叠条（`InlineBadgeStrip`）：领域无关的紧凑标签布局与渲染原语。
//!
//! 本模块采用**纯测量与发射分离**设计：
//! - 复用 [`BadgeDesc::tag`] 的克制短标签视觉规范（`4px` 圆角、中性柔底、`1px` 细描边、`16px` 高度上限，可选前导泳道色圆点）；
//! - 单枚标签受 `max_badge_width`（默认 `140.0`）约束执行尾部（[`ElideMode::End`]）或中部（[`ElideMode::Middle`]）省略，
//!   且绝不退化为整枚 `"..."`；
//! - 整条徽标区占主列宽上限恒不超过 `45%`；超出宽度预算时按 `priority` 降序保留高优先级标签，
//!   并将剩余条目折叠为尾部 `+N` 中性计数胶囊，同时返回溢出胶囊几何矩形与隐藏条目索引，供调用方挂载 `ToolTip` 或 `Flyout`。

use std::cmp::Reverse;

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_dag_layout::LaneColorSlot;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::WidgetOutput;
use crate::badge::{
    BADGE_MAX_HEIGHT, BADGE_SUBTLE_RECT_RADIUS, BadgeDesc, BadgeVariant, emit_badge,
};
use crate::elided_text::{ELLIPSIS, ElideMode, elide_text_with_measure};
use crate::primitive::{circle, glyphs, outlined};
use crate::switch::CONTROL_LAYER;

/// 单枚行内徽标的默认最大宽度（逻辑像素）。
pub const INLINE_BADGE_DEFAULT_MAX_WIDTH: f32 = 140.0;
/// 整条行内徽标区占主列宽度的默认与硬性上限比例（`45%`）。
pub const INLINE_BADGE_DEFAULT_MAX_COLUMN_RATIO: f32 = 0.45;
/// 相邻行内徽标之间的默认水平间距（逻辑像素）。
pub const INLINE_BADGE_DEFAULT_GAP: f32 = 4.0;
/// 行内徽标默认高度（对齐 [`BADGE_MAX_HEIGHT`] = `16.0`）。
pub const INLINE_BADGE_HEIGHT: f32 = BADGE_MAX_HEIGHT;
/// 单枚行内徽标左右内边距（逻辑像素）。
pub const INLINE_BADGE_HORIZONTAL_PADDING: f32 = 6.0;
/// 前导状态/泳道色圆点直径（逻辑像素）。
pub const INLINE_BADGE_DOT_SIZE: f32 = 6.0;
/// 前导圆点与文本之间的水平间距（逻辑像素）。
pub const INLINE_BADGE_DOT_GAP: f32 = 4.0;
/// 溢出 `+N` 胶囊子命中节点掩码。
pub const INLINE_BADGE_OVERFLOW_HIT_MASK: u64 = 0x51A0_0000_0000_0001;

/// 生成行内徽标折叠条 `+N` 溢出胶囊的子命中节点标识。
#[must_use]
pub const fn inline_badge_overflow_node(owner: u64) -> u64 {
    owner ^ INLINE_BADGE_OVERFLOW_HIT_MASK
}

/// 行内徽标折叠条中的单枚输入条目。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineBadgeItem {
    /// 原始完整标签文本。
    pub text: String,
    /// 保留优先级（数值越大越优先保留；同优先级按原始输入顺序稳定排序）。
    pub priority: u16,
    /// 徽标语义色系（默认 [`BadgeVariant::Neutral`]，复用 [`BadgeDesc::tag`] 柔底细边风格）。
    pub variant: BadgeVariant,
    /// 可选前导圆点颜色令牌（例如通过 [`Self::with_lane_dot`] 绑定泳道色槽位）。
    pub dot_token: Option<Token>,
    /// 超出单枚宽度上限时的省略模式（支持 [`ElideMode::End`] 与 [`ElideMode::Middle`]，默认尾部省略）。
    pub elide_mode: ElideMode,
}

impl InlineBadgeItem {
    /// 构造一枚默认优先级（`0`）、中性柔底且尾部省略的行内标签。
    #[must_use]
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            priority: 0,
            variant: BadgeVariant::Neutral,
            dot_token: None,
            elide_mode: ElideMode::End,
        }
    }

    /// 设置保留优先级（数值越大越优先显示）。
    #[must_use]
    pub const fn with_priority(mut self, priority: u16) -> Self {
        self.priority = priority;
        self
    }

    /// 设置徽标语义色系。
    #[must_use]
    pub const fn with_variant(mut self, variant: BadgeVariant) -> Self {
        self.variant = variant;
        self
    }

    /// 设置前导状态圆点的主题颜色令牌。
    #[must_use]
    pub const fn with_dot_token(mut self, token: Token) -> Self {
        self.dot_token = Some(token);
        self
    }

    /// 按 [`LaneColorSlot`] 绑定对应泳道色的前导圆点（经 [`Token::dag_lane`] 取模映射）。
    #[must_use]
    pub const fn with_lane_dot(mut self, slot: LaneColorSlot) -> Self {
        self.dot_token = Some(Token::dag_lane(slot.as_usize()));
        self
    }

    /// 设置文本省略模式（尾部省略或中部省略）。
    #[must_use]
    pub const fn with_elide_mode(mut self, mode: ElideMode) -> Self {
        self.elide_mode = mode;
        self
    }
}

/// 行内多徽标折叠条描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct InlineBadgeStripDesc {
    /// 所在主列单元格矩形（`size.x` 为主列总宽，`size.y` 用于垂直居中徽标）。
    pub container_rect: Rect,
    /// 待布局的徽标条目列表。
    pub items: Vec<InlineBadgeItem>,
    /// 单枚徽标允许的最大宽度（默认 [`INLINE_BADGE_DEFAULT_MAX_WIDTH`] = `140.0`）。
    pub max_badge_width: f32,
    /// 整条徽标区占主列宽度的最大比例（默认并封顶于 [`INLINE_BADGE_DEFAULT_MAX_COLUMN_RATIO`] = `0.45`）。
    pub max_column_ratio: f32,
    /// 相邻徽标之间的水平间距（逻辑像素）。
    pub gap: f32,
    /// 徽标高度（逻辑像素，上限为 [`INLINE_BADGE_HEIGHT`] = `16.0`）。
    pub badge_height: f32,
    /// 绘制深度键。
    pub z: u16,
}

impl InlineBadgeStripDesc {
    /// 在指定主列单元格矩形内构造行内多徽标折叠条描述符。
    #[must_use]
    pub fn new(container_rect: Rect, items: Vec<InlineBadgeItem>) -> Self {
        Self {
            container_rect,
            items,
            max_badge_width: INLINE_BADGE_DEFAULT_MAX_WIDTH,
            max_column_ratio: INLINE_BADGE_DEFAULT_MAX_COLUMN_RATIO,
            gap: INLINE_BADGE_DEFAULT_GAP,
            badge_height: INLINE_BADGE_HEIGHT,
            z: 560,
        }
    }

    /// 自定义单枚徽标最大宽度（逻辑像素）。
    #[must_use]
    pub fn with_max_badge_width(mut self, max_width: f32) -> Self {
        self.max_badge_width = if max_width.is_finite() {
            max_width.max(1.0)
        } else {
            INLINE_BADGE_DEFAULT_MAX_WIDTH
        };
        self
    }

    /// 自定义整条徽标区占主列宽度的最大比例（硬封顶在 `<= 45%`）。
    #[must_use]
    pub fn with_max_column_ratio(mut self, ratio: f32) -> Self {
        self.max_column_ratio = if ratio.is_finite() {
            ratio.clamp(0.0, INLINE_BADGE_DEFAULT_MAX_COLUMN_RATIO)
        } else {
            INLINE_BADGE_DEFAULT_MAX_COLUMN_RATIO
        };
        self
    }

    /// 自定义相邻徽标水平间距（逻辑像素）。
    #[must_use]
    pub fn with_gap(mut self, gap: f32) -> Self {
        self.gap = if gap.is_finite() { gap.max(0.0) } else { 0.0 };
        self
    }

    /// 自定义绘制深度键。
    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    /// 计算当前主列宽度下允许徽标区占用的有效宽度上限（严格 `<= 45%` 主列宽）。
    #[must_use]
    pub fn effective_strip_budget(&self) -> f32 {
        if !self.container_rect.size.x.is_finite() || self.container_rect.size.x <= 0.0 {
            return 0.0;
        }
        let ratio = if self.max_column_ratio.is_finite() {
            self.max_column_ratio
                .clamp(0.0, INLINE_BADGE_DEFAULT_MAX_COLUMN_RATIO)
        } else {
            INLINE_BADGE_DEFAULT_MAX_COLUMN_RATIO
        };
        (self.container_rect.size.x * ratio).max(0.0)
    }
}

/// 单枚已放置可见徽标的几何与文本结果。
#[derive(Clone, Debug, PartialEq)]
pub struct InlineBadgePlaced {
    /// 对应 [`InlineBadgeStripDesc::items`] 中的原始条目索引。
    pub source_index: usize,
    /// 经省略处理后的实际显示文本（绝不退化为整枚 `"..."`）。
    pub display_text: String,
    /// 该徽标文本是否实际发生过省略截断。
    pub was_elided: bool,
    /// 徽标外框矩形。
    pub rect: Rect,
    /// 前导圆点矩形（若该条目启用了前导圆点）。
    pub dot_rect: Option<Rect>,
    /// 前导圆点主题颜色令牌。
    pub dot_token: Option<Token>,
    /// 徽标内部文本起点坐标（供调用方定位字形）。
    pub text_origin: Vec2,
    /// 复用 [`BadgeDesc::tag`] 语义构造的标准短标签描述符。
    pub badge: BadgeDesc,
}

/// 折叠溢出 `+N` 中性计数胶囊的几何与隐藏条目信息（供调用方挂载 `ToolTip` / `Flyout`）。
#[derive(Clone, Debug, PartialEq)]
pub struct InlineBadgeOverflow {
    /// 被折叠隐藏的条目总数 `N`。
    pub count: usize,
    /// 溢出胶囊显示文案（如 `"+3"`）。
    pub label: String,
    /// 溢出胶囊外框矩形（供定位 `ToolTip` / `Flyout` 锚点）。
    pub rect: Rect,
    /// 溢出胶囊内部文本起点坐标。
    pub text_origin: Vec2,
    /// 被折叠隐藏的原始条目索引列表（按原始输入顺序升序排列）。
    pub hidden_indices: Vec<usize>,
    /// 复用 [`BadgeDesc::tag`] 构造的中性计数胶囊描述符。
    pub badge: BadgeDesc,
}

/// 行内多徽标折叠条的纯测量布局结果。
#[derive(Clone, Debug, PartialEq)]
pub struct InlineBadgeStripLayout {
    /// 按优先级挑选并完成定位的可见徽标列表。
    pub visible: Vec<InlineBadgePlaced>,
    /// 当存在折叠项时的 `+N` 溢出胶囊信息。
    pub overflow: Option<InlineBadgeOverflow>,
    /// 本次生效的徽标区宽度预算（`<= 45%` 主列宽）。
    pub strip_budget: f32,
    /// 全部可见徽标及可选 `+N` 胶囊实际占用的总宽度（严格不超过 `strip_budget`）。
    pub total_width: f32,
    /// 徽标区结束后紧随其后的正文起始 X 坐标。
    pub remaining_text_x: f32,
}

impl InlineBadgeStripLayout {
    /// 返回溢出胶囊几何矩形（若有折叠项）。
    #[must_use]
    pub fn overflow_rect(&self) -> Option<Rect> {
        self.overflow.as_ref().map(|item| item.rect)
    }

    /// 返回被折叠隐藏的原始条目索引切片（无折叠时为空切片）。
    #[must_use]
    pub fn hidden_indices(&self) -> &[usize] {
        self.overflow
            .as_ref()
            .map_or(&[], |item| item.hidden_indices.as_slice())
    }
}

/// 计算单枚徽标除文本外所需的左右 chrome 宽度（内边距 + 可选圆点与间距）。
#[inline]
fn badge_chrome_width(has_dot: bool) -> f32 {
    let base = INLINE_BADGE_HORIZONTAL_PADDING * 2.0;
    if has_dot {
        base + INLINE_BADGE_DOT_SIZE + INLINE_BADGE_DOT_GAP
    } else {
        base
    }
}

/// 在给定最大文本宽度内对单枚标签执行省略；若会退化为整枚 `"..."` 则返回 `None`。
fn elide_badge_label<F>(
    text: &str,
    max_text_width: f32,
    mode: ElideMode,
    measure: &mut F,
) -> Option<(String, bool, f32)>
where
    F: FnMut(&str) -> f32,
{
    if !max_text_width.is_finite() || max_text_width <= 0.0 {
        return None;
    }
    if text.is_empty() {
        return Some((String::new(), false, 0.0));
    }

    let natural_w = measure(text).max(0.0);
    if natural_w <= max_text_width {
        return Some((text.to_owned(), false, natural_w));
    }

    let normalized_mode = match mode {
        ElideMode::Middle => ElideMode::Middle,
        ElideMode::End | ElideMode::Start => ElideMode::End,
    };
    let elided = elide_text_with_measure(text, max_text_width, normalized_mode, |s| {
        measure(s).max(0.0)
    });

    // 严禁退化为整枚 `"..."`（除非原始文本本身就是 `"..."`）。
    if elided.display == ELLIPSIS && text != ELLIPSIS {
        return None;
    }

    let measured = measure(&elided.display).max(0.0);
    if measured > max_text_width + 0.01 {
        return None;
    }
    Some((elided.display, elided.was_elided, measured))
}

/// 构造标准克制短标签 [`BadgeDesc`]（复用 [`BadgeDesc::tag`] 4px 圆角与柔和细描边风格）。
fn build_tag_badge(rect: Rect, text: &str, variant: BadgeVariant, z: u16) -> BadgeDesc {
    let mut badge = BadgeDesc::tag(text).variant(variant);
    badge.rect = rect;
    badge.radius = BADGE_SUBTLE_RECT_RADIUS.min(rect.size.y * 0.5);
    badge.border = Token::CONTROL_STROKE_SUBTLE;
    badge.z = z;
    badge
}

/// 纯测量并规划行内多徽标折叠条布局。
///
/// `measure_text` 返回给定文本在徽标字号（[`crate::badge::BADGE_FONT_SIZE`] = `11.0`）下的逻辑像素宽度。
/// 本函数严格遵守以下不变量：
/// 1. 单枚徽标宽度不超过 `desc.max_badge_width`（默认 `140.0`），并执行尾部或中部省略且绝不退化为整枚 `"..."`；
/// 2. 整条徽标区总宽不超过主列宽度的 `45%`（`desc.effective_strip_budget()`）；
/// 3. 空间不足时按 `priority` 降序保留高优先级徽标，其余折叠为尾部 `+N` 中性计数胶囊。
#[must_use]
pub fn measure_inline_badge_strip<F>(
    desc: &InlineBadgeStripDesc,
    mut measure_text: F,
) -> InlineBadgeStripLayout
where
    F: FnMut(&str) -> f32,
{
    let strip_budget = desc.effective_strip_budget();
    let origin_x = desc.container_rect.origin.x;
    let badge_h = desc
        .badge_height
        .clamp(1.0, INLINE_BADGE_HEIGHT)
        .min(desc.container_rect.size.y.max(1.0));
    let badge_y = desc.container_rect.origin.y + (desc.container_rect.size.y - badge_h) * 0.5;
    let gap = desc.gap.max(0.0);
    let max_badge_w = if desc.max_badge_width.is_finite() {
        desc.max_badge_width.max(1.0)
    } else {
        INLINE_BADGE_DEFAULT_MAX_WIDTH
    };

    if desc.items.is_empty() || strip_budget <= 0.0 {
        return InlineBadgeStripLayout {
            visible: Vec::new(),
            overflow: None,
            strip_budget,
            total_width: 0.0,
            remaining_text_x: origin_x,
        };
    }

    // 按 priority 降序排序；同优先级保留原始输入顺序。
    let mut ranked: Vec<usize> = (0..desc.items.len()).collect();
    ranked.sort_by_key(|&idx| (Reverse(desc.items[idx].priority), idx));

    let total_items = ranked.len();
    let mut chosen: Vec<(usize, String, bool, f32)> = Vec::new();
    let mut used_width = 0.0_f32;

    for &idx in &ranked {
        let item = &desc.items[idx];
        let hidden_if_stop = total_items.saturating_sub(chosen.len() + 1);
        let overflow_reserve = if hidden_if_stop > 0 {
            let overflow_label = format!("+{hidden_if_stop}");
            let overflow_w = badge_chrome_width(false) + measure_text(&overflow_label).max(0.0);
            gap + overflow_w
        } else {
            0.0
        };

        let leading_gap = if chosen.is_empty() { 0.0 } else { gap };
        let available = strip_budget - used_width - leading_gap - overflow_reserve;
        if available <= 0.0 {
            break;
        }

        let target_badge_w = max_badge_w.min(available);
        let chrome_w = badge_chrome_width(item.dot_token.is_some());
        let text_budget = target_badge_w - chrome_w;
        let Some((display_text, was_elided, measured_text_w)) =
            elide_badge_label(&item.text, text_budget, item.elide_mode, &mut measure_text)
        else {
            break;
        };

        let badge_w = (chrome_w + measured_text_w).min(target_badge_w);
        used_width += leading_gap + badge_w;
        chosen.push((idx, display_text, was_elided, badge_w));
    }

    let mut is_visible = vec![false; total_items];
    for &(idx, _, _, _) in &chosen {
        is_visible[idx] = true;
    }
    let hidden_indices: Vec<usize> = (0..total_items).filter(|&i| !is_visible[i]).collect();

    // 生成可见徽标几何矩形。
    let mut visible = Vec::with_capacity(chosen.len());
    let mut cursor_x = origin_x;
    for (pos, (source_index, display_text, was_elided, badge_w)) in chosen.into_iter().enumerate() {
        if pos > 0 {
            cursor_x += gap;
        }
        let item = &desc.items[source_index];
        let rect = Rect::new(cursor_x, badge_y, badge_w, badge_h);
        let dot_rect = item.dot_token.map(|_| {
            let dot_size = INLINE_BADGE_DOT_SIZE.min((badge_h - 4.0).max(2.0));
            Rect::new(
                rect.origin.x + INLINE_BADGE_HORIZONTAL_PADDING,
                rect.origin.y + (rect.size.y - dot_size) * 0.5,
                dot_size,
                dot_size,
            )
        });
        let text_x = match dot_rect {
            Some(dot) => dot.max().x + INLINE_BADGE_DOT_GAP,
            None => rect.origin.x + INLINE_BADGE_HORIZONTAL_PADDING,
        };
        let badge = build_tag_badge(rect, &display_text, item.variant, desc.z);
        visible.push(InlineBadgePlaced {
            source_index,
            display_text,
            was_elided,
            rect,
            dot_rect,
            dot_token: item.dot_token,
            text_origin: Vec2::new(text_x, rect.origin.y),
            badge,
        });
        cursor_x = rect.max().x;
    }

    // 生成尾部 `+N` 中性计数胶囊（当存在折叠条目且宽度预算足够容纳时）。
    let overflow = if !hidden_indices.is_empty() {
        let count = hidden_indices.len();
        let label = format!("+{count}");
        let pill_w = badge_chrome_width(false) + measure_text(&label).max(0.0);
        let pill_gap = if visible.is_empty() { 0.0 } else { gap };
        let current_w = (cursor_x - origin_x).max(0.0);
        if current_w + pill_gap + pill_w <= strip_budget + 0.01 {
            let pill_x = cursor_x + pill_gap;
            let rect = Rect::new(pill_x, badge_y, pill_w, badge_h);
            let badge = build_tag_badge(rect, &label, BadgeVariant::Neutral, desc.z);
            cursor_x = rect.max().x;
            Some(InlineBadgeOverflow {
                count,
                label,
                rect,
                text_origin: Vec2::new(
                    rect.origin.x + INLINE_BADGE_HORIZONTAL_PADDING,
                    rect.origin.y,
                ),
                hidden_indices,
                badge,
            })
        } else {
            // 极端窄预算（连 `+N` 都放不下）：仅保留隐藏索引而不绘制越界图元。
            None
        }
    } else {
        None
    };

    let total_width = (cursor_x - origin_x).max(0.0);
    let remaining_text_x = if total_width > 0.0 {
        origin_x + total_width + gap
    } else {
        origin_x
    };

    InlineBadgeStripLayout {
        visible,
        overflow,
        strip_budget,
        total_width,
        remaining_text_x,
    }
}

/// 发射行内多徽标折叠条的图元、命中区与无障碍节点。
///
/// - `visible_glyphs` 按顺序对应 `layout.visible` 中各枚可见徽标的已塑形字形切片；
/// - `overflow_glyphs` 对应 `layout.overflow` 的 `+N` 胶囊已塑形字形切片；
/// - 若存在溢出胶囊，则发射子命中节点 [`inline_badge_overflow_node`] 供调用方挂载 `ToolTip` 或 `Flyout`。
#[must_use]
pub fn emit_inline_badge_strip(
    node: u64,
    desc: &InlineBadgeStripDesc,
    layout: &InlineBadgeStripLayout,
    visible_glyphs: &[&[GlyphQuad]],
    overflow_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let mut out = WidgetOutput::default();

    for (idx, placed) in layout.visible.iter().enumerate() {
        let badge_glyphs = visible_glyphs.get(idx).copied().unwrap_or(&[]);
        if let (Some(dot_rect), Some(dot_token)) = (placed.dot_rect, placed.dot_token) {
            // 自定义泳道色前导圆点：保持与 `BadgeDesc::tag` 一致的 4px 圆角底板与 1px 柔和描边。
            out.primitives.push(outlined(
                placed.rect,
                placed.badge.radius,
                placed.badge.variant.fill(),
                placed.badge.border,
                1.0,
                0.0,
                placed.badge.z,
            ));
            out.primitives
                .push(circle(dot_rect, dot_token, placed.badge.z + 1));
            glyphs(
                badge_glyphs,
                placed.badge.variant.text(),
                placed.badge.z + 2,
                &mut out.primitives,
                &mut out.payloads,
            );
        } else {
            let emitted = emit_badge(&placed.badge, badge_glyphs);
            let payload_base = out.payloads.len() as u32;
            for mut prim in emitted.primitives {
                if prim.prim_type() == unbound_gpu::data::PrimType::Glyph
                    || prim.prim_type() == unbound_gpu::data::PrimType::GlyphColor
                {
                    prim.extra_payload_idx = prim.extra_payload_idx.saturating_add(payload_base);
                }
                out.primitives.push(prim);
            }
            out.payloads.extend(emitted.payloads);
        }
    }

    if let Some(overflow) = &layout.overflow {
        let emitted = emit_badge(&overflow.badge, overflow_glyphs);
        let payload_base = out.payloads.len() as u32;
        for mut prim in emitted.primitives {
            if prim.prim_type() == unbound_gpu::data::PrimType::Glyph
                || prim.prim_type() == unbound_gpu::data::PrimType::GlyphColor
            {
                prim.extra_payload_idx = prim.extra_payload_idx.saturating_add(payload_base);
            }
            out.primitives.push(prim);
        }
        out.payloads.extend(emitted.payloads);

        let overflow_key = inline_badge_overflow_node(node);
        let overflow_hit = HitRegion::new(
            overflow_key,
            CONTROL_LAYER,
            u32::from(desc.z) + 3,
            overflow.rect,
        )
        .with_shape(Shape::Rounded {
            radii: [overflow.badge.radius; 4],
            corner_n: 2.0,
        })
        .with_cursor(CursorKind::Pointer);
        let mut overflow_a11y =
            A11yNode::new(Role::Button, overflow.label.clone(), overflow.rect).clickable();
        overflow_a11y.description = format!("{} hidden badges", overflow.count);
        out.with_sub_control(overflow_key, overflow_hit, overflow_a11y, false);
    }

    let strip_rect = Rect::new(
        desc.container_rect.origin.x,
        desc.container_rect.origin.y,
        layout.total_width,
        desc.container_rect.size.y,
    );
    let label = if layout.visible.is_empty() && layout.overflow.is_none() {
        "Empty badge strip".to_owned()
    } else {
        format!(
            "{} visible badges, {} hidden",
            layout.visible.len(),
            layout.hidden_indices().len()
        )
    };
    out.a11y = Some(A11yNode::new(Role::Group, label, strip_rect));
    out
}
