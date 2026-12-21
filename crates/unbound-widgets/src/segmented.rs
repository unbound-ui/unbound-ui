//! 分段控件：一排槽位，其中一项处于选中状态。
//!
//! 每个槽位都是独立控件——拥有各自的标识、命中区域与语义节点——
//! 但它们共享同一个描述符，因此整排的几何形状不会与其槽位发生偏移。
//!

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{
    ActivationPolicy, CursorKind, FocusId, FocusNode, FocusScope, HitRegion, RovingActivation,
    RovingOrientation, RovingPolicy, ScopeId, Shape, TabNavigationMode,
};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::{Token, concentric_inner_radii};

use crate::primitive::{glyphs, outlined, outset_outline_radii, surface, surface_radii};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 槽位在其单元格内的内边距。
pub const SEGMENT_INSET: f32 = 2.0;
/// 分段控件外槽基准圆角（对齐 WinUI `ControlCornerRadius = 4`）。
pub const SEGMENTED_FRAME_RADIUS: f32 = 4.0;
/// 分段控件内部槽位非贴角回退基准圆角（标准档 `4.0 - 2.0 = 2.0`，避免与外槽同半径碰撞）。
pub const SEGMENTED_ITEM_FALLBACK_RADIUS: f32 = 2.0;
/// 整体发射时的默认标签字号（逻辑像素）。
const SEGMENT_FONT_SIZE: f32 = 13.0;

/// 基于外槽矩形与基准圆角计算子槽位/滑块的逐角向内同心圆角。
#[must_use]
fn segment_concentric_radii(desc: &SegmentedDesc, child_rect: Rect) -> [f32; 4] {
    concentric_inner_radii(
        [
            desc.rect.origin.x,
            desc.rect.origin.y,
            desc.rect.size.x,
            desc.rect.size.y,
        ],
        [SEGMENTED_FRAME_RADIUS; 4],
        [
            child_rect.origin.x,
            child_rect.origin.y,
            child_rect.size.x,
            child_rect.size.y,
        ],
        [SEGMENTED_ITEM_FALLBACK_RADIUS; 4],
    )
}

/// 分段控件绘制所用的颜色槽位。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SegmentedTokens {
    /// 槽位背后的外框。
    pub frame: Token,
    /// 已选中的槽位。
    pub selected: Token,
    /// 已选中槽位的边框。
    pub selected_border: Token,
    /// 悬停状态的槽位。
    pub hover: Token,
    /// 已选中槽位的标签。
    pub label_selected: Token,
    /// 未选中槽位的标签。
    pub label: Token,
    /// 键盘焦点环。
    pub focus_ring: Token,
}

impl SegmentedTokens {
    /// 标准配色集（对齐 `AppBarToggleButton` 的克制 Fluent 2 选中态）。
    ///
    /// 选中槽位采用低饱和柔底（[`Token::PRIMARY_SOFT`]）搭配 2px [`Token::PRIMARY`]
    /// 底部指示条与高可读正文前景（[`Token::TEXT_PRIMARY`]），避免整块满铺亮青实心色块。
    #[must_use]
    pub fn standard() -> Self {
        Self {
            // 外框即未选中槽位的 ControlFillColorDefault。
            frame: Token::CONTROL_FILL,
            selected: Token::PRIMARY_SOFT,
            // 柔底外侧使用中性控件描边，避免高亮色边框叠加刺眼。
            selected_border: Token::CONTROL_STROKE,
            // 悬停薄纱：次级半透明填充（SubtleFillColorSecondary）。
            hover: Token::HOVER,
            label_selected: Token::TEXT_PRIMARY,
            label: Token::TEXT_PRIMARY,
            focus_ring: Token::FOCUS_RING,
        }
    }
}

/// 分段控件的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct SegmentedDesc {
    /// 外框矩形。
    pub rect: Rect,
    /// 槽位标签列表。
    pub labels: Vec<String>,
    /// 当前选中槽位的索引。
    pub selected: usize,
    /// 滑块胶囊的动画位置（以槽位为单位）。
    ///
    /// `None` 表示将胶囊绘制在 [`Self::selected`] 槽位内（逐帧稳态结果）。
    /// `Some(t)` 表示在槽位之间的 `t` 处绘制单个浮动胶囊，使切换选中项时呈现滑动而非跳变。
    pub thumb: Option<f32>,
    /// 各槽位的自定义宽度（当整行不按等宽列划分时）。
    ///
    /// 较短的列表对其余缺失槽位回退到等宽划分。
    pub item_widths: Option<Vec<f32>>,
    /// 每个槽位占一位的禁用掩码：置位表示该槽位拒绝交互。
    pub disabled_mask: u64,
    /// 绘制顺序键。
    pub z: u16,
    /// 控件级稀疏样式覆写补丁（最高优先级）。
    pub style_patch: crate::style_patch::StylePatch,
}

impl SegmentedDesc {
    /// 创建带有指定标签的分段控件。
    #[must_use]
    pub fn new(rect: Rect, labels: &[&str]) -> Self {
        Self {
            rect,
            labels: labels.iter().map(|label| (*label).to_string()).collect(),
            selected: 0,
            thumb: None,
            item_widths: None,
            disabled_mask: 0,
            z: 700,
            style_patch: crate::style_patch::StylePatch::EMPTY,
        }
    }

    /// 设置控件级稀疏样式覆写补丁。
    #[must_use]
    pub const fn with_style_patch(mut self, patch: crate::style_patch::StylePatch) -> Self {
        self.style_patch = patch;
        self
    }

    /// 与 WinUI 3 WCT `Segmented` 对齐的默认样例描述符（3 项 `["Day", "Week", "Month"]`，默认选中 `0`）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, &["Day", "Week", "Month"]).with_selected(0)
    }

    /// 切换选中的槽位索引。
    #[must_use]
    pub fn with_selected(mut self, selected: usize) -> Self {
        self.selected = selected;
        self
    }

    /// 在插值后的槽位位置绘制胶囊，而非直接吸附到选中槽位。
    #[must_use]
    pub fn with_thumb(mut self, thumb: f32) -> Self {
        self.thumb = Some(thumb);
        self
    }

    /// 为槽位指定显式宽度，替代等宽划分。
    #[must_use]
    pub fn with_item_widths(mut self, widths: Vec<f32>) -> Self {
        self.item_widths = Some(widths);
        self
    }

    /// 禁用 `mask` 中置位对应的槽位。
    #[must_use]
    pub fn with_disabled_mask(mut self, mask: u64) -> Self {
        self.disabled_mask = mask;
        self
    }

    /// 禁用单个槽位，保留掩码其余位。
    #[must_use]
    pub fn with_disabled(mut self, index: usize, disabled: bool) -> Self {
        if index < u64::BITS as usize {
            let bit = 1u64 << index;
            if disabled {
                self.disabled_mask |= bit;
            } else {
                self.disabled_mask &= !bit;
            }
        }
        self
    }

    /// 查询某个槽位是否禁用交互。
    #[must_use]
    pub fn is_disabled(&self, index: usize) -> bool {
        index < u64::BITS as usize && (self.disabled_mask >> index) & 1 == 1
    }

    /// 计算单个槽位的 x 偏移与宽度（遵循显式宽度设置）。
    fn slot_geometry(&self, index: usize) -> (f32, f32) {
        if let Some(widths) = &self.item_widths {
            if let Some(width) = widths.get(index) {
                let offset: f32 = widths[..index].iter().sum();
                return (self.rect.origin.x + offset, *width);
            }
        }
        let count = self.count();
        let width = self.rect.size.x / count as f32;
        (self.rect.origin.x + index as f32 * width, width)
    }

    /// 胶囊矩形；当设置了 [`Self::thumb`] 时返回插值位置。
    #[must_use]
    pub fn thumb_rect(&self) -> Rect {
        let count = self.count();
        let position = self
            .thumb
            .unwrap_or(self.selected as f32)
            .clamp(0.0, (count - 1) as f32);
        let lower = position.floor() as usize;
        let frac = position - lower as f32;
        let (x0, w0) = self.slot_geometry(lower);
        let (x1, w1) = self.slot_geometry((lower + 1).min(count - 1));
        Rect::new(
            x0 + (x1 - x0) * frac + SEGMENT_INSET,
            self.rect.origin.y + SEGMENT_INSET,
            (w0 + (w1 - w0) * frac - SEGMENT_INSET * 2.0).max(8.0),
            (self.rect.size.y - SEGMENT_INSET * 2.0).max(8.0),
        )
    }

    /// 控件包含的槽位数量。
    #[must_use]
    pub fn count(&self) -> usize {
        self.labels.len().max(1)
    }

    /// 单个槽位的单元格矩形：未设置 [`Self::item_widths`] 时为等宽列。
    #[must_use]
    pub fn cell_rect(&self, index: usize) -> Rect {
        let (x, width) = self.slot_geometry(index);
        Rect::new(x, self.rect.origin.y, width, self.rect.size.y)
    }

    /// 单个槽位的实际绘制矩形（由单元格向内缩进）。
    #[must_use]
    pub fn segment_rect(&self, index: usize) -> Rect {
        let cell = self.cell_rect(index);
        Rect::new(
            cell.origin.x + SEGMENT_INSET,
            cell.origin.y + SEGMENT_INSET,
            (cell.size.x - SEGMENT_INSET * 2.0).max(8.0),
            (cell.size.y - SEGMENT_INSET * 2.0).max(8.0),
        )
    }

    /// 根据指针坐标定位命中的槽位索引（同时兼容等宽与 `item_widths` 布局）。
    #[must_use]
    pub fn slot_index_at(&self, pos: Vec2) -> Option<usize> {
        if !self.rect.contains_point(pos) {
            return None;
        }
        (0..self.count()).find(|&idx| self.cell_rect(idx).contains_point(pos))
    }
}

/// 指定分段槽位（从 0 开始）的确定性子节点 ID。
#[must_use]
pub const fn segmented_slot_node(node: u64, index: usize) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0x400 + index as u64)
}

/// 分段控件的交互状态。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SegmentedState {
    /// 当前选中槽位索引。
    pub selected: usize,
    /// 当前指针悬停的槽位索引（仅非禁用槽位）。
    pub hovered_slot: Option<usize>,
    /// 当前指针按下的槽位索引（仅非禁用槽位）。
    pub pressed_slot: Option<usize>,
}

impl SegmentedState {
    /// 创建指向指定槽位的分段状态。
    #[must_use]
    pub const fn new(selected: usize) -> Self {
        Self {
            selected,
            hovered_slot: None,
            pressed_slot: None,
        }
    }
}

/// 可移动分段选区的按键。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SegmentedKey {
    /// 移动到上一个可用槽位。
    ArrowLeft,
    /// 移动到下一个可用槽位。
    ArrowRight,
}

/// 将选中项移动一个可用槽位。
///
/// 整行构成一个单选组，因此方向键会循环回绕：在首个可用槽位按左键会落到最后一个可用槽位。
/// 双向都会跳过禁用槽位；若所有槽位均被禁用，则不做任何移动并原样返回 `current`。
#[must_use]
pub fn reduce_segmented_key(desc: &SegmentedDesc, current: usize, key: SegmentedKey) -> usize {
    let count = desc.count();
    let step: isize = match key {
        SegmentedKey::ArrowLeft => -1,
        SegmentedKey::ArrowRight => 1,
    };
    let mut index = current.min(count - 1) as isize;
    for _ in 0..count {
        index = (index + step).rem_euclid(count as isize);
        if !desc.is_disabled(index as usize) {
            return index as usize;
        }
    }
    current
}

/// 计算分段槽位底部的克制强调指示条矩形（2px 高，左右内缩 6px）。
fn segmented_indicator_rect(rect: Rect) -> Rect {
    let inset = 6.0_f32.min(rect.width() * 0.25);
    Rect::new(
        rect.origin.x + inset,
        rect.max().y - 2.0,
        (rect.width() - inset * 2.0).max(0.0),
        2.0,
    )
}

/// 输出承载槽位的外框。
///
/// 外框不携带命中区域：仅槽位本身可拾取。
#[must_use]
pub fn emit_segmented_frame(desc: &SegmentedDesc, tokens: SegmentedTokens) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(4);
    let mut concentric_prim_fallbacks = smallvec::SmallVec::new();
    // WinUI ControlCornerRadius = 4。
    primitives.push(surface(
        desc.rect,
        SEGMENTED_FRAME_RADIUS,
        tokens.frame,
        desc.z,
    ));
    // 动画胶囊驻留在外框中而非槽位中：它必须是单个可移动的图元，
    // 否则填充色会在槽位间瞬移，“动画”就会变成闪烁。
    let mut outset_outlines = Vec::new();
    if desc.thumb.is_some() {
        let thumb_rect = desc.thumb_rect();
        let thumb_radii = segment_concentric_radii(desc, thumb_rect);
        let thumb_idx = primitives.len();
        primitives.push(surface_radii(
            thumb_rect,
            thumb_radii,
            tokens.selected,
            desc.z,
        ));
        concentric_prim_fallbacks.push((thumb_idx, [SEGMENTED_ITEM_FALLBACK_RADIUS; 4]));
        let outline_idx = primitives.len();
        primitives.push(outset_outline_radii(
            thumb_rect,
            thumb_radii,
            tokens.selected_border,
            1.0,
            0.0,
            1.0,
            desc.z,
        ));
        outset_outlines.push(
            crate::OutsetOutlineSpec::with_radii(
                outline_idx,
                thumb_rect,
                thumb_radii,
                crate::OutlineWidthRole::Scaled(0.5),
            )
            .with_inner_prim_index(thumb_idx),
        );
        primitives.push(surface(
            segmented_indicator_rect(thumb_rect),
            1.0,
            Token::PRIMARY,
            desc.z,
        ));
    }
    WidgetOutput {
        primitives,
        payloads: Vec::new(),
        hit: None,
        a11y: None,
        focusable: false,
        outset_outlines,
        concentric_prim_fallbacks,
        concentric_outer: Some((desc.rect, [SEGMENTED_FRAME_RADIUS; 4])),
        ..Default::default()
    }
}

/// 输出分段控件的单个槽位。
///
/// `label` 携带调用方已在槽位内定位好的字形。
#[must_use]
pub fn emit_segmented_segment(
    node: u64,
    desc: &SegmentedDesc,
    index: usize,
    state: ControlState,
    label: &[GlyphQuad],
    tokens: SegmentedTokens,
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(3 + label.len());
    let mut payloads = Vec::with_capacity(label.len());
    let mut concentric_prim_fallbacks = smallvec::SmallVec::new();
    let z = desc.z;
    let segment = desc.segment_rect(index);
    let seg_radii = segment_concentric_radii(desc, segment);
    let active = index == desc.selected;
    let disabled = state.disabled || desc.is_disabled(index);

    // 始终保留恒定槽位底板 + 纯外扩动态选框 + 底部指示条图元组：
    // 激活槽位采用柔底 + 2px 强调指示条 + 外侧纯外扩描边，非激活态保持透明占位。
    let (fill, outline_token, outline_opacity) = if desc.thumb.is_some() {
        // 外框持有主胶囊；槽位仅绘制自身的悬停填充。
        if state.phase == PointerPhase::Hovered && !active && !disabled {
            (tokens.hover, Token::NONE, 0.0)
        } else {
            (Token::NONE, Token::NONE, 0.0)
        }
    } else if active {
        if disabled {
            (
                Token::CONTROL_DISABLED_BG,
                Token::CONTROL_DISABLED_BORDER,
                1.0,
            )
        } else if state.phase == PointerPhase::Pressed {
            (Token::SURFACE_SUNKEN, tokens.selected_border, 1.0)
        } else if state.phase == PointerPhase::Hovered {
            (Token::CONTROL_HOVER, tokens.selected_border, 1.0)
        } else {
            (tokens.selected, tokens.selected_border, 1.0)
        }
    } else if disabled {
        (Token::CONTROL_DISABLED_BG, Token::NONE, 0.0)
    } else if state.phase == PointerPhase::Hovered {
        (tokens.hover, Token::NONE, 0.0)
    } else {
        (Token::NONE, Token::NONE, 0.0)
    };
    let slot_idx = primitives.len();
    primitives.push(surface_radii(segment, seg_radii, fill, z));
    concentric_prim_fallbacks.push((slot_idx, [SEGMENTED_ITEM_FALLBACK_RADIUS; 4]));
    let outline_idx = primitives.len();
    primitives.push(outset_outline_radii(
        segment,
        seg_radii,
        outline_token,
        1.0,
        0.0,
        outline_opacity,
        z,
    ));
    let outset_outlines = vec![
        crate::OutsetOutlineSpec::with_radii(
            outline_idx,
            segment,
            seg_radii,
            crate::OutlineWidthRole::Scaled(0.5),
        )
        .with_inner_prim_index(slot_idx),
    ];
    let indicator_fill = if active && !disabled && desc.thumb.is_none() {
        Token::PRIMARY
    } else {
        Token::NONE
    };
    primitives.push(surface(
        segmented_indicator_rect(segment),
        1.0,
        indicator_fill,
        z,
    ));

    let label_color = if disabled {
        Token::TEXT_DISABLED
    } else if active {
        tokens.label_selected
    } else {
        tokens.label
    };
    glyphs(label, label_color, z, &mut primitives, &mut payloads);

    // 声明式双层焦点环：禁用槽位不发射焦点环。
    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(segment, SEGMENTED_ITEM_FALLBACK_RADIUS));

    let hit = (!disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(z), segment)
            .with_shape(Shape::Rounded {
                radii: seg_radii,
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer)
    });
    let label_text = desc
        .labels
        .get(index)
        .filter(|s| !s.is_empty())
        .cloned()
        .unwrap_or_else(|| format!("Option {}", index + 1));
    let mut a11y = A11yNode::new(Role::Tab, label_text, segment)
        .clickable()
        .disabled(disabled)
        .with_position_in_set(index + 1, desc.count().max(1));
    a11y.selected = active;

    WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !disabled,
        focus_visual,
        outset_outlines,
        concentric_prim_fallbacks,
        concentric_outer: Some((desc.rect, [SEGMENTED_FRAME_RADIUS; 4])),
        ..Default::default()
    }
}

/// 整体发射分段单选条图元（不含文本字形塑形），在 24 态下维持恒定图元数。
#[must_use]
pub fn emit_segmented(node: u64, desc: &SegmentedDesc, state: ControlState) -> WidgetOutput {
    emit_segmented_with_defaults(node, desc, state, None)
}

/// 整体发射分段单选条图元并应用 4 级确定性样式优先级（局部 `StylePatch` > 应用级默认表 > Fluent 常量）。
#[must_use]
pub fn emit_segmented_with_defaults(
    node: u64,
    desc: &SegmentedDesc,
    state: ControlState,
    style_defaults: Option<&crate::style_patch::WidgetStyleDefaults>,
) -> WidgetOutput {
    emit_segmented_with_shaper_and_defaults(node, desc, state, |_, _, _| Vec::new(), style_defaults)
}

/// 整体发射分段单选条图元，并通过外部字形塑形回调绘制所有槽位标签。
#[must_use]
pub fn emit_segmented_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &SegmentedDesc,
    state: ControlState,
    shape: F,
) -> WidgetOutput {
    emit_segmented_with_shaper_and_defaults(node, desc, state, shape, None)
}

/// 整体发射分段单选条图元，支持外部字形塑形回调与 4 级确定性样式优先级。
#[must_use]
pub fn emit_segmented_with_shaper_and_defaults<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &SegmentedDesc,
    state: ControlState,
    mut shape: F,
    style_defaults: Option<&crate::style_patch::WidgetStyleDefaults>,
) -> WidgetOutput {
    let patch = crate::style_patch::resolve_patch_with_defaults(
        desc.style_patch,
        style_defaults,
        crate::style_patch::WidgetStyleKind::Segmented,
    );
    let base_z = desc.z;
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;
    let base_tokens = SegmentedTokens::standard();
    let tokens = SegmentedTokens {
        frame: patch.bg.unwrap_or(base_tokens.frame),
        selected: patch
            .bg_checked
            .or(patch.accent)
            .unwrap_or(base_tokens.selected),
        selected_border: patch.border_selected.unwrap_or(base_tokens.selected_border),
        hover: patch.bg_hover.unwrap_or(base_tokens.hover),
        label_selected: patch.fg.unwrap_or(base_tokens.label_selected),
        label: patch.fg.unwrap_or(base_tokens.label),
        focus_ring: patch.focus_ring.unwrap_or(base_tokens.focus_ring),
    };

    let frame_bg = if disabled {
        patch.bg_disabled.unwrap_or(Token::CONTROL_DISABLED_BG)
    } else {
        tokens.frame
    };
    let frame_border = if disabled {
        patch
            .border_disabled
            .unwrap_or(Token::CONTROL_DISABLED_BORDER)
    } else if state.selected {
        patch
            .border_selected
            .or(patch.accent)
            .unwrap_or(Token::PRIMARY)
    } else if hovered || pressed {
        patch.border_hover.unwrap_or(Token::INPUT_BORDER_HOVER)
    } else {
        patch.border.unwrap_or(Token::CONTROL_STROKE)
    };
    let frame_radius = patch.radius.unwrap_or(SEGMENTED_FRAME_RADIUS);
    let border_width = patch.border_width.unwrap_or(1.0);

    let count = desc.count();
    let active_index = desc.selected.min(count.saturating_sub(1));
    let mut primitives = Vec::with_capacity(2 + count * 2);
    let mut payloads = Vec::new();
    let mut outset_outlines = Vec::with_capacity(count);
    let mut concentric_prim_fallbacks = smallvec::SmallVec::new();

    primitives.push(outlined(
        desc.rect,
        frame_radius,
        frame_bg,
        frame_border,
        border_width,
        0.0,
        base_z,
    ));

    let slot_z = base_z.saturating_add(1);
    let text_z = base_z.saturating_add(2);
    for index in 0..count {
        let seg_rect = desc.segment_rect(index);
        let seg_radii = segment_concentric_radii(desc, seg_rect);
        let is_active = index == active_index;
        let slot_disabled = disabled || desc.is_disabled(index);

        let (slot_fill, slot_border, outline_opacity) = if is_active {
            if slot_disabled {
                (
                    Token::CONTROL_DISABLED_BG,
                    Token::CONTROL_DISABLED_BORDER,
                    1.0,
                )
            } else if pressed {
                (Token::SURFACE_SUNKEN, tokens.selected_border, 1.0)
            } else if hovered {
                (Token::CONTROL_HOVER, tokens.selected_border, 1.0)
            } else {
                (tokens.selected, tokens.selected_border, 1.0)
            }
        } else if slot_disabled {
            (Token::CONTROL_DISABLED_BG, Token::NONE, 0.0)
        } else if hovered {
            (tokens.hover, Token::NONE, 0.0)
        } else {
            (Token::NONE, Token::NONE, 0.0)
        };

        // dot-stamp-ok: 分段控件离散槽位底板而非曲线打点近似
        let slot_idx = primitives.len();
        primitives.push(surface_radii(seg_rect, seg_radii, slot_fill, slot_z));
        concentric_prim_fallbacks.push((slot_idx, [SEGMENTED_ITEM_FALLBACK_RADIUS; 4]));
        let outline_idx = primitives.len();
        primitives.push(outset_outline_radii(
            seg_rect,
            seg_radii,
            slot_border,
            1.0,
            0.0,
            outline_opacity,
            slot_z,
        ));
        outset_outlines.push(
            crate::OutsetOutlineSpec::with_radii(
                outline_idx,
                seg_rect,
                seg_radii,
                crate::OutlineWidthRole::Scaled(0.5),
            )
            .with_inner_prim_index(slot_idx),
        );
        let indicator_fill = if is_active && !slot_disabled {
            Token::PRIMARY
        } else {
            Token::NONE
        };
        primitives.push(surface(
            segmented_indicator_rect(seg_rect),
            1.0,
            indicator_fill,
            slot_z,
        ));

        let label_color = if slot_disabled {
            Token::ON_DISABLED
        } else if is_active {
            tokens.label_selected
        } else {
            tokens.label
        };
        if let Some(text) = desc.labels.get(index) {
            let origin = Vec2::new(
                seg_rect.origin.x,
                seg_rect.origin.y + (seg_rect.height() - SEGMENT_FONT_SIZE).max(0.0) * 0.5,
            );
            let mut quads = shape(text, origin, SEGMENT_FONT_SIZE);
            if !quads.is_empty() {
                let mut min_x = f32::INFINITY;
                let mut max_x = f32::NEG_INFINITY;
                for q in &quads {
                    min_x = min_x.min(q.rect.origin.x);
                    max_x = max_x.max(q.rect.max().x);
                }
                let ink_w = (max_x - min_x).max(0.0);
                let pad_x = 4.0;
                // 按段宽水平居中，并在窄段中按内边距裁剪防溢出。
                let target_x = seg_rect.origin.x + ((seg_rect.width() - ink_w) * 0.5).max(pad_x);
                let dx = target_x - min_x;
                for q in &mut quads {
                    q.rect.origin.x += dx;
                }
                let max_allowed_x = seg_rect.max().x - pad_x + 0.5;
                quads.retain(|q| q.rect.max().x <= max_allowed_x);
            }
            glyphs(&quads, label_color, text_z, &mut primitives, &mut payloads);
        }
    }

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, SEGMENTED_FRAME_RADIUS));

    let mut list_a11y = A11yNode::new(Role::TabList, "Segmented", desc.rect)
        .disabled(disabled)
        .with_size_of_set(count);
    if count > 0 {
        list_a11y = list_a11y.with_active_descendant(segmented_item_node(node, active_index));
    }
    let mut out = WidgetOutput {
        primitives,
        payloads,
        outset_outlines,
        concentric_prim_fallbacks,
        concentric_outer: Some((desc.rect, [SEGMENTED_FRAME_RADIUS; 4])),
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect)
                .with_shape(Shape::Rounded {
                    radii: [SEGMENTED_FRAME_RADIUS; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer)
        }),
        a11y: Some(list_a11y),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    };
    for index in 0..count {
        let seg_rect = desc.segment_rect(index);
        let slot_disabled = disabled || desc.is_disabled(index);
        let label_text = desc
            .labels
            .get(index)
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| format!("Option {}", index + 1));
        let item_a11y = A11yNode::new(Role::Tab, label_text, seg_rect)
            .clickable()
            .disabled(slot_disabled)
            .selected(index == active_index)
            .with_position_in_set(index + 1, count);
        out.sub_a11y
            .push((segmented_item_node(node, index), item_a11y));
    }
    emit_segmented_focus_scope(&mut out, node, desc, disabled);
    out
}

/// 生成分段单选条第 `index` 段的确定性焦点子节点键（与 [`segmented_slot_node`] 单一真源统一）。
#[must_use]
pub const fn segmented_item_node(node: u64, index: usize) -> u64 {
    segmented_slot_node(node, index)
}

/// 构造分段单选条的声明式 [`FocusScope`]（`TabNavigationMode::Once` + 水平循环 `ManualActivate` 漫游）。
#[must_use]
pub const fn segmented_focus_scope(node: u64, enabled: bool) -> FocusScope {
    FocusScope::new(ScopeId::from_raw(node))
        .with_navigation(TabNavigationMode::Once)
        .with_roving(
            RovingPolicy::linear(RovingOrientation::Horizontal, true)
                .with_activation(RovingActivation::ManualActivate),
        )
        .with_enabled(enabled)
}

fn emit_segmented_focus_scope(
    out: &mut WidgetOutput,
    node: u64,
    desc: &SegmentedDesc,
    disabled: bool,
) {
    let scope = segmented_focus_scope(node, !disabled)
        .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST);
    out.with_focus_scope(scope, |o| {
        for index in 0..desc.count() {
            let slot_disabled = disabled || desc.is_disabled(index);
            o.push_focus_node(
                FocusNode::new(FocusId::new(segmented_slot_node(node, index)))
                    .with_enabled(!slot_disabled)
                    .with_activation(ActivationPolicy::Button)
                    .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
            );
        }
    });
}

/// 整体发射分段单选条图元，并使用 [`crate::ergonomics::TextCtx::shape_line_ellipsized`] 居中塑形各段标签防溢出。
#[must_use]
pub fn shape_and_emit_segmented(
    node: u64,
    desc: &SegmentedDesc,
    state: ControlState,
    text_ctx: &mut crate::ergonomics::TextCtx<'_>,
) -> WidgetOutput {
    let base_z = desc.z;
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;
    let tokens = SegmentedTokens::standard();

    let frame_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        tokens.frame
    };
    let frame_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CONTROL_STROKE
    };

    let count = desc.count();
    let active_index = desc.selected.min(count.saturating_sub(1));
    let mut primitives = Vec::with_capacity(2 + count * 2);
    let mut payloads = Vec::new();
    let mut outset_outlines = Vec::with_capacity(count);
    let mut concentric_prim_fallbacks = smallvec::SmallVec::new();

    primitives.push(outlined(
        desc.rect,
        SEGMENTED_FRAME_RADIUS,
        frame_bg,
        frame_border,
        1.0,
        0.0,
        base_z,
    ));

    let slot_z = base_z.saturating_add(1);
    let text_z = base_z.saturating_add(2);
    for index in 0..count {
        let seg_rect = desc.segment_rect(index);
        let seg_radii = segment_concentric_radii(desc, seg_rect);
        let is_active = index == active_index;
        let slot_disabled = disabled || desc.is_disabled(index);

        let (slot_fill, slot_border, outline_opacity) = if is_active {
            if slot_disabled {
                (
                    Token::CONTROL_DISABLED_BG,
                    Token::CONTROL_DISABLED_BORDER,
                    1.0,
                )
            } else if pressed {
                (Token::SURFACE_SUNKEN, tokens.selected_border, 1.0)
            } else if hovered {
                (Token::CONTROL_HOVER, tokens.selected_border, 1.0)
            } else {
                (tokens.selected, tokens.selected_border, 1.0)
            }
        } else if slot_disabled {
            (Token::CONTROL_DISABLED_BG, Token::NONE, 0.0)
        } else if hovered {
            (tokens.hover, Token::NONE, 0.0)
        } else {
            (Token::NONE, Token::NONE, 0.0)
        };

        // dot-stamp-ok: 分段控件离散槽位底板而非曲线打点近似
        let slot_idx = primitives.len();
        primitives.push(surface_radii(seg_rect, seg_radii, slot_fill, slot_z));
        concentric_prim_fallbacks.push((slot_idx, [SEGMENTED_ITEM_FALLBACK_RADIUS; 4]));
        let outline_idx = primitives.len();
        primitives.push(outset_outline_radii(
            seg_rect,
            seg_radii,
            slot_border,
            1.0,
            0.0,
            outline_opacity,
            slot_z,
        ));
        outset_outlines.push(
            crate::OutsetOutlineSpec::with_radii(
                outline_idx,
                seg_rect,
                seg_radii,
                crate::OutlineWidthRole::Scaled(0.5),
            )
            .with_inner_prim_index(slot_idx),
        );
        let indicator_fill = if is_active && !slot_disabled {
            Token::PRIMARY
        } else {
            Token::NONE
        };
        primitives.push(surface(
            segmented_indicator_rect(seg_rect),
            1.0,
            indicator_fill,
            slot_z,
        ));

        let label_color = if slot_disabled {
            Token::ON_DISABLED
        } else if is_active {
            tokens.label_selected
        } else {
            tokens.label
        };
        if let Some(text) = desc.labels.get(index) {
            let pad_x = 4.0;
            let inner = Rect::new(
                seg_rect.origin.x + pad_x,
                seg_rect.origin.y,
                (seg_rect.width() - pad_x * 2.0).max(0.0),
                seg_rect.height(),
            );
            let quads = text_ctx.shape_line_ellipsized(
                text,
                inner,
                SEGMENT_FONT_SIZE,
                400,
                crate::ergonomics::AlignX::Center,
                crate::ergonomics::AlignY::Middle,
            );
            glyphs(&quads, label_color, text_z, &mut primitives, &mut payloads);
        }
    }

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, SEGMENTED_FRAME_RADIUS));

    let mut list_a11y = A11yNode::new(Role::TabList, "Segmented", desc.rect)
        .disabled(disabled)
        .with_size_of_set(count);
    if count > 0 {
        list_a11y = list_a11y.with_active_descendant(segmented_item_node(node, active_index));
    }
    let mut out = WidgetOutput {
        primitives,
        payloads,
        outset_outlines,
        concentric_prim_fallbacks,
        concentric_outer: Some((desc.rect, [SEGMENTED_FRAME_RADIUS; 4])),
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect)
                .with_shape(Shape::Rounded {
                    radii: [SEGMENTED_FRAME_RADIUS; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer)
        }),
        a11y: Some(list_a11y),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    };
    for index in 0..count {
        let seg_rect = desc.segment_rect(index);
        let slot_disabled = disabled || desc.is_disabled(index);
        let label_text = desc
            .labels
            .get(index)
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| format!("Option {}", index + 1));
        let item_a11y = A11yNode::new(Role::Tab, label_text, seg_rect)
            .clickable()
            .disabled(slot_disabled)
            .selected(index == active_index)
            .with_position_in_set(index + 1, count);
        out.sub_a11y
            .push((segmented_item_node(node, index), item_a11y));
    }
    emit_segmented_focus_scope(&mut out, node, desc, disabled);
    out
}

/// 结合 [`SegmentedState`] 发射分段单选条图元、精准单槽位悬停/按压反馈与独立子控件命中热区。
///
/// - 每个非禁用槽位通过 `with_sub_control` 注册独立键 [`segmented_slot_node`]，使点击与
///   `ViewBuilder::segmented_action` 精准路由到目标槽位；
/// - 禁用槽位不注册可拾取命中区域，并使用标准禁用语义 Token（`CONTROL_DISABLED_BG` /
///   `ON_DISABLED`），在深浅色主题下均无死黑背景与错位高亮。
#[must_use]
pub fn shape_and_emit_segmented_with_state(
    node: u64,
    desc: &SegmentedDesc,
    control: ControlState,
    widget_state: &SegmentedState,
    text_ctx: &mut crate::ergonomics::TextCtx<'_>,
) -> WidgetOutput {
    let base_z = desc.z;
    let disabled = control.disabled;
    let tokens = SegmentedTokens::standard();

    let count = desc.count();
    let active_index = widget_state.selected.min(count.saturating_sub(1));
    let any_slot_hovered = !disabled
        && widget_state
            .hovered_slot
            .is_some_and(|idx| idx < count && !desc.is_disabled(idx));
    let any_slot_pressed = !disabled
        && widget_state
            .pressed_slot
            .is_some_and(|idx| idx < count && !desc.is_disabled(idx));

    let frame_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        tokens.frame
    };
    let frame_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if control.selected {
        Token::PRIMARY
    } else if any_slot_hovered || any_slot_pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CONTROL_STROKE
    };

    let mut primitives = Vec::with_capacity(2 + count * 2);
    let mut payloads = Vec::new();
    let mut outset_outlines = Vec::with_capacity(count);
    let mut concentric_prim_fallbacks = smallvec::SmallVec::new();

    primitives.push(outlined(
        desc.rect,
        SEGMENTED_FRAME_RADIUS,
        frame_bg,
        frame_border,
        1.0,
        0.0,
        base_z,
    ));

    let slot_z = base_z.saturating_add(1);
    let text_z = base_z.saturating_add(2);
    for index in 0..count {
        let seg_rect = desc.segment_rect(index);
        let seg_radii = segment_concentric_radii(desc, seg_rect);
        let is_active = index == active_index;
        let slot_disabled = disabled || desc.is_disabled(index);
        let slot_hovered = !slot_disabled && widget_state.hovered_slot == Some(index);
        let slot_pressed = !slot_disabled && widget_state.pressed_slot == Some(index);

        let (slot_fill, slot_border, outline_opacity) = if slot_disabled {
            if is_active {
                (
                    Token::CONTROL_DISABLED_BG,
                    Token::CONTROL_DISABLED_BORDER,
                    1.0,
                )
            } else {
                (Token::CONTROL_DISABLED_BG, Token::NONE, 0.0)
            }
        } else if is_active {
            if slot_pressed {
                (Token::SURFACE_SUNKEN, tokens.selected_border, 1.0)
            } else if slot_hovered {
                (Token::CONTROL_HOVER, tokens.selected_border, 1.0)
            } else {
                (tokens.selected, tokens.selected_border, 1.0)
            }
        } else if slot_pressed {
            (Token::PRESSED, Token::NONE, 0.0)
        } else if slot_hovered {
            (tokens.hover, Token::NONE, 0.0)
        } else {
            (Token::NONE, Token::NONE, 0.0)
        };

        // dot-stamp-ok: 分段控件离散槽位底板而非曲线打点近似
        let slot_idx = primitives.len();
        primitives.push(surface_radii(seg_rect, seg_radii, slot_fill, slot_z));
        concentric_prim_fallbacks.push((slot_idx, [SEGMENTED_ITEM_FALLBACK_RADIUS; 4]));
        let outline_idx = primitives.len();
        primitives.push(outset_outline_radii(
            seg_rect,
            seg_radii,
            slot_border,
            1.0,
            0.0,
            outline_opacity,
            slot_z,
        ));
        outset_outlines.push(
            crate::OutsetOutlineSpec::with_radii(
                outline_idx,
                seg_rect,
                seg_radii,
                crate::OutlineWidthRole::Scaled(0.5),
            )
            .with_inner_prim_index(slot_idx),
        );
        let indicator_fill = if is_active && !slot_disabled {
            Token::PRIMARY
        } else {
            Token::NONE
        };
        primitives.push(surface(
            segmented_indicator_rect(seg_rect),
            1.0,
            indicator_fill,
            slot_z,
        ));

        let label_color = if slot_disabled {
            Token::ON_DISABLED
        } else if is_active {
            tokens.label_selected
        } else {
            tokens.label
        };
        if let Some(text) = desc.labels.get(index) {
            let pad_x = 4.0;
            let inner = Rect::new(
                seg_rect.origin.x + pad_x,
                seg_rect.origin.y,
                (seg_rect.width() - pad_x * 2.0).max(0.0),
                seg_rect.height(),
            );
            let quads = text_ctx.shape_line_ellipsized(
                text,
                inner,
                SEGMENT_FONT_SIZE,
                500,
                crate::ergonomics::AlignX::Center,
                crate::ergonomics::AlignY::Middle,
            );
            glyphs(&quads, label_color, text_z, &mut primitives, &mut payloads);
        }
    }

    let focus_visual = (control.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, SEGMENTED_FRAME_RADIUS));

    let mut list_a11y = A11yNode::new(Role::TabList, "Segmented", desc.rect)
        .disabled(disabled)
        .with_size_of_set(count);
    if count > 0 {
        list_a11y = list_a11y.with_active_descendant(segmented_slot_node(node, active_index));
    }
    let mut out = WidgetOutput {
        primitives,
        payloads,
        outset_outlines,
        concentric_prim_fallbacks,
        concentric_outer: Some((desc.rect, [SEGMENTED_FRAME_RADIUS; 4])),
        hit: None,
        a11y: Some(list_a11y),
        focusable: false,
        focus_visual,
        ..Default::default()
    };

    for index in 0..count {
        let seg_rect = desc.segment_rect(index);
        let seg_radii = segment_concentric_radii(desc, seg_rect);
        let is_active = index == active_index;
        let slot_disabled = disabled || desc.is_disabled(index);
        let sub_key = segmented_slot_node(node, index);
        let label_text = desc
            .labels
            .get(index)
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| format!("Option {}", index + 1));
        let mut a11y = A11yNode::new(Role::Tab, label_text, seg_rect)
            .clickable()
            .disabled(slot_disabled)
            .with_position_in_set(index + 1, count);
        a11y.selected = is_active;
        if !slot_disabled {
            out.with_sub_control(
                sub_key,
                HitRegion::new(sub_key, CONTROL_LAYER, u32::from(slot_z), seg_rect)
                    .with_shape(Shape::Rounded {
                        radii: seg_radii,
                        corner_n: 2.0,
                    })
                    .with_cursor(CursorKind::Pointer),
                a11y,
                false,
            );
        } else {
            out.sub_a11y.push((sub_key, a11y));
        }
    }
    emit_segmented_focus_scope(&mut out, node, desc, disabled);

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> SegmentedDesc {
        SegmentedDesc::new(
            Rect::new(0.0, 0.0, 300.0, 32.0),
            &["Light", "Dark", "System"],
        )
    }

    #[test]
    fn the_slots_split_the_frame_into_equal_columns() {
        let desc = desc();
        assert_eq!(desc.count(), 3);
        assert_eq!(desc.cell_rect(0).size.x, 100.0);
        assert_eq!(desc.cell_rect(1).origin.x, 100.0);
        assert_eq!(desc.cell_rect(2).origin.x, 200.0);
    }

    #[test]
    fn the_slot_is_inset_from_its_cell() {
        let desc = desc();
        let segment = desc.segment_rect(0);
        assert_eq!(segment.origin.x, 2.0);
        assert_eq!(segment.size.x, 96.0);
    }

    #[test]
    fn the_selected_slot_is_filled_and_bordered() {
        let tokens = SegmentedTokens::standard();
        assert_eq!(tokens.selected, Token::PRIMARY_SOFT);
        assert_eq!(tokens.selected_border, Token::CONTROL_STROKE);
        assert_eq!(tokens.label_selected, Token::TEXT_PRIMARY);
        let d = desc().with_selected(1);
        let seg_rect = d.segment_rect(1);
        let output = emit_segmented_segment(1, &d, 1, ControlState::default(), &[], tokens);
        // 激活槽位采用柔底 + 外侧 1.0px 纯外扩 Stroke + 底部 2px 强调指示条。
        assert_eq!(
            output.primitives[0].fill_token_or_uv,
            Token::PRIMARY_SOFT.raw() as u32
        );
        assert_eq!(output.primitives[0].border_width, 0);
        let outline = output.primitives[1];
        assert_eq!(outline.prim_type(), unbound_gpu::data::PrimType::Stroke);
        assert_eq!(
            outline.border_token_or_tex,
            tokens.selected_border.raw() as u32
        );
        assert_eq!(outline.border_width, unbound_math::f16::f32_to_f16(1.0));
        assert!((outline.opacity() - 1.0).abs() < 0.01);
        assert!((outline.local_pos[0] - (seg_rect.origin.x - 1.0)).abs() < 1e-3);
        assert!((outline.local_pos[1] - (seg_rect.origin.y - 1.0)).abs() < 1e-3);
        assert!((outline.size[0] - (seg_rect.size.x + 2.0)).abs() < 1e-3);
        assert!((outline.size[1] - (seg_rect.size.y + 2.0)).abs() < 1e-3);
        assert_eq!(
            outline.corner_radii,
            unbound_math::f16::pack_radii([3.0; 4])
        );
        let indicator = output.primitives[2];
        assert_eq!(indicator.fill_token_or_uv, Token::PRIMARY.raw() as u32);
        assert!((indicator.size[1] - 2.0).abs() < 1e-3);
    }

    #[test]
    fn an_unselected_slot_paints_nothing_on_its_own() {
        let tokens = SegmentedTokens::standard();
        let output = emit_segmented_segment(
            1,
            &desc().with_selected(1),
            0,
            ControlState::default(),
            &[],
            tokens,
        );
        // 空闲槽位保留不可见底板、透明外扩选框槽位与透明指示条占位，焦点框交由声明式 FocusVisualSpec。
        assert_eq!(output.primitives.len(), 3);
        assert!(
            output
                .primitives
                .iter()
                .all(|primitive| primitive.fill_token_or_uv == Token::NONE.raw() as u32),
            "an idle slot must not paint a fill"
        );
        assert_eq!(output.primitives[1].opacity(), 0.0);
    }

    #[test]
    fn a_hovered_unselected_slot_paints_the_hover_fill() {
        let tokens = SegmentedTokens::standard();
        let output = emit_segmented_segment(
            1,
            &desc().with_selected(1),
            0,
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &[],
            tokens,
        );
        assert_eq!(
            output.primitives[0].fill_token_or_uv,
            tokens.hover.raw() as u32
        );
    }

    #[test]
    fn the_frame_carries_no_hit_region() {
        let tokens = SegmentedTokens::standard();
        let output = emit_segmented_frame(&desc(), tokens);
        assert!(output.hit.is_none());
        assert!(output.a11y.is_none());
        assert_eq!(output.primitives.len(), 1);
    }

    #[test]
    fn every_slot_is_its_own_control() {
        let tokens = SegmentedTokens::standard();
        let desc = desc();
        for index in 0..desc.count() {
            let output = emit_segmented_segment(
                10 + index as u64,
                &desc,
                index,
                ControlState::default(),
                &[],
                tokens,
            );
            let hit = output.hit.expect("every segment must be clickable");
            assert_eq!(hit.node, 10 + index as u64);
            let a11y = output.a11y.expect("every segment must expose an a11y node");
            assert_eq!(a11y.role, Role::Tab);
        }
    }

    #[test]
    fn the_frame_paints_the_thumb_at_its_interpolated_position() {
        let tokens = SegmentedTokens::standard();
        let desc = desc().with_selected(2).with_thumb(1.5);
        // 300 px / 3 个槽位 = 每槽位 100 px；位于槽位 1 与 2 正中间。
        assert!((desc.thumb_rect().origin.x - 152.0).abs() < 0.01);
        let thumb_rect = desc.thumb_rect();
        let output = emit_segmented_frame(&desc, tokens);
        assert_eq!(output.primitives.len(), 4);
        assert_eq!(
            output.primitives[3].fill_token_or_uv,
            Token::PRIMARY.raw() as u32
        );
        assert!((output.primitives[3].size[1] - 2.0).abs() < 1e-3);
        assert_eq!(
            output.primitives[1].fill_token_or_uv,
            tokens.selected.raw() as u32
        );
        assert_eq!(output.primitives[1].border_width, 0);
        let outline = output.primitives[2];
        assert_eq!(outline.prim_type(), unbound_gpu::data::PrimType::Stroke);
        assert_eq!(
            outline.border_token_or_tex,
            tokens.selected_border.raw() as u32
        );
        assert!((outline.local_pos[0] - (thumb_rect.origin.x - 1.0)).abs() < 1e-3);
        assert!((outline.local_pos[1] - (thumb_rect.origin.y - 1.0)).abs() < 1e-3);
        assert!((outline.size[0] - (thumb_rect.size.x + 2.0)).abs() < 1e-3);
        assert!((outline.size[1] - (thumb_rect.size.y + 2.0)).abs() < 1e-3);
    }

    #[test]
    fn a_thumb_frame_leaves_the_slot_fills_empty() {
        let tokens = SegmentedTokens::standard();
        let desc = desc().with_selected(1).with_thumb(1.0);
        let output = emit_segmented_segment(1, &desc, 1, ControlState::default(), &[], tokens);
        // 外框持有主胶囊；激活槽位不得再绘制第二个胶囊。
        assert_eq!(
            output.primitives[0].fill_token_or_uv,
            Token::NONE.raw() as u32
        );
    }

    #[test]
    fn the_thumb_is_clamped_to_the_row() {
        let desc = desc();
        assert!((desc.clone().with_thumb(-1.0).thumb_rect().origin.x - 2.0).abs() < 0.01);
        assert!((desc.clone().with_thumb(9.0).thumb_rect().origin.x - 202.0).abs() < 0.01);
    }

    #[test]
    fn default_parity_has_three_time_segments() {
        let desc = SegmentedDesc::default_parity(Rect::new(0.0, 0.0, 216.0, 34.0));
        assert_eq!(desc.labels, vec!["Day", "Week", "Month"]);
        assert_eq!(desc.selected, 0);
    }

    #[test]
    fn emit_segmented_primitive_count_is_constant_across_24_states() {
        let desc = SegmentedDesc::default_parity(Rect::new(0.0, 0.0, 216.0, 34.0));
        let mut counts = Vec::with_capacity(24);
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let state = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        counts.push(emit_segmented(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }

    #[test]
    fn slot_index_at_maps_equal_and_custom_widths() {
        let equal = desc();
        assert_eq!(equal.slot_index_at(Vec2::new(10.0, 16.0)), Some(0));
        assert_eq!(equal.slot_index_at(Vec2::new(150.0, 16.0)), Some(1));
        assert_eq!(equal.slot_index_at(Vec2::new(250.0, 16.0)), Some(2));
        assert_eq!(equal.slot_index_at(Vec2::new(-1.0, 16.0)), None);

        let custom = desc().with_item_widths(vec![60.0, 140.0, 100.0]);
        assert_eq!(custom.slot_index_at(Vec2::new(50.0, 16.0)), Some(0));
        assert_eq!(custom.slot_index_at(Vec2::new(70.0, 16.0)), Some(1));
        assert_eq!(custom.slot_index_at(Vec2::new(210.0, 16.0)), Some(2));
    }

    #[test]
    fn shape_and_emit_segmented_with_state_registers_sub_controls_and_skips_disabled_hits() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut ctx = crate::ergonomics::TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let desc = desc().with_selected(0).with_disabled(1, true);
        let state = SegmentedState {
            selected: 0,
            hovered_slot: Some(2),
            pressed_slot: None,
        };
        let out = shape_and_emit_segmented_with_state(
            100,
            &desc,
            ControlState::default(),
            &state,
            &mut ctx,
        );
        assert!(out.hit.is_none());
        assert_eq!(out.sub_hits.len(), 2);
        assert_eq!(out.sub_hits[0].node, segmented_slot_node(100, 0));
        assert_eq!(out.sub_hits[1].node, segmented_slot_node(100, 2));
        // 槽位 1 禁用：使用标准禁用背景 Token，且不被槽位 2 的悬停错位高亮。
        let tokens = SegmentedTokens::standard();
        let disabled_slot_prim = out
            .primitives
            .iter()
            .find(|prim| (prim.local_pos[0] - desc.segment_rect(1).origin.x).abs() < 0.01)
            .expect("disabled slot primitive must exist");
        assert_eq!(
            disabled_slot_prim.fill_token_or_uv,
            u32::from(Token::CONTROL_DISABLED_BG.raw())
        );
        let hovered_slot_prim = out
            .primitives
            .iter()
            .find(|prim| (prim.local_pos[0] - desc.segment_rect(2).origin.x).abs() < 0.01)
            .expect("hovered slot primitive must exist");
        assert_eq!(
            hovered_slot_prim.fill_token_or_uv,
            u32::from(tokens.hover.raw())
        );
    }

    #[test]
    fn selected_slot_hover_press_disabled_and_focus_avoid_solid_accent_fill() {
        let d = desc().with_selected(1);
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            let out = emit_segmented(
                1,
                &d,
                ControlState {
                    phase,
                    focused: true,
                    focus_visible: true,
                    disabled: false,
                    selected: false,
                },
            );
            // 任何交互阶段下均不得出现满铺 Token::PRIMARY / PRIMARY_HOVER / PRIMARY_PRESSED 的槽位底板。
            for prim in &out.primitives {
                let is_large_fill = prim.size[1] > 4.0;
                if is_large_fill {
                    assert_ne!(prim.fill_token_or_uv, u32::from(Token::PRIMARY.raw()));
                    assert_ne!(prim.fill_token_or_uv, u32::from(Token::PRIMARY_HOVER.raw()));
                    assert_ne!(
                        prim.fill_token_or_uv,
                        u32::from(Token::PRIMARY_PRESSED.raw())
                    );
                }
            }
            // 底部 2px 指示条保持 Token::PRIMARY。
            assert!(out.primitives.iter().any(|p| {
                (p.size[1] - 2.0).abs() < 1e-3
                    && p.fill_token_or_uv == u32::from(Token::PRIMARY.raw())
            }));
            assert!(out.focus_visual.is_some());
        }

        // 禁用态不显示强调指示条且不发射焦点环。
        let disabled_out = emit_segmented(
            1,
            &d,
            ControlState {
                disabled: true,
                focused: true,
                focus_visible: true,
                ..ControlState::default()
            },
        );
        assert!(!disabled_out.primitives.iter().any(|p| {
            (p.size[1] - 2.0).abs() < 1e-3 && p.fill_token_or_uv == u32::from(Token::PRIMARY.raw())
        }));
        assert!(disabled_out.focus_visual.is_none());
    }

    #[test]
    fn segmented_concentric_inner_radii_match_slot_position_across_scales() {
        use unbound_theme::{CornerContext, CornerPreset, CornerRadiusScale, CornerSettings};

        let multi = desc().with_selected(0);
        let single = SegmentedDesc::new(Rect::new(0.0, 0.0, 120.0, 32.0), &["Only"]);

        // (preset, scale, expected_outer_corner, expected_fallback)
        let cases = [
            (CornerPreset::Sharp, CornerRadiusScale::Standard, 0.0, 0.0),
            (CornerPreset::CssRound, CornerRadiusScale::None, 0.0, 0.0),
            (CornerPreset::CssRound, CornerRadiusScale::Compact, 1.0, 1.5),
            (
                CornerPreset::CssRound,
                CornerRadiusScale::Standard,
                2.0,
                2.0,
            ),
            (
                CornerPreset::XiaomiAlive,
                CornerRadiusScale::Generous,
                4.0,
                3.0,
            ),
            (
                CornerPreset::IosSquircle,
                CornerRadiusScale::Generous,
                4.0,
                3.0,
            ),
        ];

        for (preset, scale, exp_outer, exp_fb) in cases {
            let corner_ctx = CornerContext::new(CornerSettings {
                preset,
                radius_scale: scale,
                custom_n: 3.0,
            });
            let mut collector = crate::SceneCollector::default();
            collector.set_corner_context(corner_ctx);
            collector.push(
                0x5E11,
                emit_segmented(0x5E11, &multi, ControlState::default()),
            );

            let seg0_x = multi.segment_rect(0).origin.x;
            let seg1_x = multi.segment_rect(1).origin.x;
            let seg2_x = multi.segment_rect(2).origin.x;
            let seg_h = multi.segment_rect(0).size.y;
            let find_slot = |x: f32| {
                collector
                    .primitives
                    .iter()
                    .find(|p| (p.local_pos[0] - x).abs() < 0.01 && (p.size[1] - seg_h).abs() < 0.01)
                    .expect("segment slot primitive must exist")
            };

            let first = find_slot(seg0_x);
            let middle = find_slot(seg1_x);
            let last = find_slot(seg2_x);
            assert_eq!(
                unbound_math::f16::unpack_radii(first.corner_radii),
                [exp_outer, exp_fb, exp_fb, exp_outer],
                "first slot mismatch for {preset:?}/{scale:?}"
            );
            assert_eq!(
                unbound_math::f16::unpack_radii(middle.corner_radii),
                [exp_fb; 4],
                "middle slot mismatch for {preset:?}/{scale:?}"
            );
            assert_eq!(
                unbound_math::f16::unpack_radii(last.corner_radii),
                [exp_fb, exp_outer, exp_outer, exp_fb],
                "last slot mismatch for {preset:?}/{scale:?}"
            );
            for slot in [first, middle, last] {
                assert!(!slot.is_corner_exempt());
                assert!((slot.corner_n() - corner_ctx.settings.effective_n()).abs() < 0.05);
            }

            // 单项 Segmented 四角全部贴合外槽角位
            let mut single_collector = crate::SceneCollector::default();
            single_collector.set_corner_context(corner_ctx);
            single_collector.push(
                0x5E12,
                emit_segmented(0x5E12, &single, ControlState::default()),
            );
            let only_rect = single.segment_rect(0);
            let only = single_collector
                .primitives
                .iter()
                .find(|p| {
                    (p.local_pos[0] - only_rect.origin.x).abs() < 0.01
                        && (p.size[1] - only_rect.size.y).abs() < 0.01
                })
                .expect("single segment slot primitive must exist");
            assert_eq!(
                unbound_math::f16::unpack_radii(only.corner_radii),
                [exp_outer; 4],
                "single slot mismatch for {preset:?}/{scale:?}"
            );
            assert!(!only.is_corner_exempt());
            assert!((only.corner_n() - corner_ctx.settings.effective_n()).abs() < 0.05);
        }
    }
}
