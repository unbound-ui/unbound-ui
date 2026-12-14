//! ListBox：经典单选列表。
//!
//! 每行始终输出「行底 + 选中指示条」两个图元，行高由描述符决定。
//! 选中与悬停只改变填充与指示条令牌，因此滑动选择不会重组场景结构。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{
    ActivationPolicy, CursorKind, FocusId, FocusNode, HitRegion, KeyChord, KeyDisplayDialect,
    KeyName, Shape, ShortcutDisplaySpec,
};
use unbound_math::{Rect, Vec2};
use unbound_text::search::SearchMatcher;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::ergonomics::{TextCtx, WidgetIntent, WidgetReduceOutcome};
use crate::kbd::{KbdSize, KbdVariant};
use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use crate::shortcut_hint::{
    emit_shortcut_hint, emit_shortcut_hint_with_shaper, OverflowPolicy, ShortcutHintDesc,
};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, FocusEmit, PointerPhase, WidgetOutput};

/// 标准行高。
pub const LIST_BOX_ROW_HEIGHT: f32 = 32.0;
/// 选中指示条宽度。
pub const LIST_BOX_INDICATOR: f32 = 3.0;
/// 控件圆角。
pub const LIST_BOX_RADIUS: f32 = 4.0;
/// 窄行宽仲裁时左侧行文案保留的最小可读宽度（逻辑像素）。
pub const LIST_BOX_MIN_LABEL_WIDTH: f32 = 64.0;
/// 行左侧文本起始内边距（逻辑像素）。
const LIST_BOX_LABEL_LEFT_INSET: f32 = 16.0;
/// 行尾快捷键提示距行右沿的内边距（逻辑像素）。
const LIST_BOX_SHORTCUT_RIGHT_INSET: f32 = 10.0;
/// 左侧行文案与行尾快捷键提示之间的最小水平间距（逻辑像素）。
const LIST_BOX_SHORTCUT_GAP: f32 = 8.0;

/// 列表框行条目（包含显示文本与可选行尾快捷键提示）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ListBoxItem {
    /// 行显示文本。
    pub label: String,
    /// 可选行尾快捷键提示规格（默认 `None`）。
    pub shortcut: Option<ShortcutDisplaySpec>,
}

impl ListBoxItem {
    /// 创建仅含文本的列表条目。
    #[must_use]
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            shortcut: None,
        }
    }

    /// 配置行尾快捷键提示规格。
    #[must_use]
    pub fn with_shortcut(mut self, shortcut: Option<ShortcutDisplaySpec>) -> Self {
        self.shortcut = shortcut;
        self
    }
}

impl From<&str> for ListBoxItem {
    fn from(label: &str) -> Self {
        Self::new(label)
    }
}

impl From<String> for ListBoxItem {
    fn from(label: String) -> Self {
        Self::new(label)
    }
}

/// 单选列表框描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct ListBoxDesc {
    /// 控件矩形。
    pub rect: Rect,
    /// 行文本。
    pub items: Vec<String>,
    /// 各行可选行尾快捷键提示规格（按行索引对应）。
    pub item_shortcuts: Vec<Option<ShortcutDisplaySpec>>,
    /// 行尾快捷键提示使用的平台方言。
    pub shortcut_dialect: KeyDisplayDialect,
    /// 窄行宽仲裁时左侧行文案最小可读宽度。
    pub min_label_width: f32,
    /// 行高。
    pub row_height: f32,
    /// 当前选中行。
    pub selected: Option<usize>,
    /// 当前悬停行。
    pub hovered: Option<usize>,
    /// 禁用交互。
    pub disabled: bool,
    /// 绘制顺序键。
    pub z: u16,
}

impl ListBoxDesc {
    /// 创建行高为标准值的列表框。
    #[must_use]
    pub fn new(rect: Rect, items: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            rect,
            items: items.into_iter().map(Into::into).collect(),
            item_shortcuts: Vec::new(),
            shortcut_dialect: KeyDisplayDialect::host_default(),
            min_label_width: LIST_BOX_MIN_LABEL_WIDTH,
            row_height: LIST_BOX_ROW_HEIGHT,
            selected: None,
            hovered: None,
            disabled: false,
            z: 714,
        }
    }

    /// 从带可选快捷键的 [`ListBoxItem`] 列表创建列表框描述符。
    #[must_use]
    pub fn from_items(rect: Rect, items: impl IntoIterator<Item = ListBoxItem>) -> Self {
        let mut labels = Vec::new();
        let mut shortcuts = Vec::new();
        for item in items {
            labels.push(item.label);
            shortcuts.push(item.shortcut);
        }
        Self {
            item_shortcuts: shortcuts,
            ..Self::new(rect, labels)
        }
    }

    /// 批量设置各行可选行尾快捷键提示。
    #[must_use]
    pub fn with_shortcuts(
        mut self,
        shortcuts: impl IntoIterator<Item = Option<ShortcutDisplaySpec>>,
    ) -> Self {
        self.item_shortcuts = shortcuts.into_iter().collect();
        self
    }

    /// 设置指定行的行尾快捷键提示。
    #[must_use]
    pub fn with_row_shortcut(
        mut self,
        index: usize,
        shortcut: Option<ShortcutDisplaySpec>,
    ) -> Self {
        if index >= self.item_shortcuts.len() {
            self.item_shortcuts.resize(index + 1, None);
        }
        self.item_shortcuts[index] = shortcut;
        self
    }

    /// 设置行尾快捷键提示的显示方言。
    #[must_use]
    pub const fn with_shortcut_dialect(mut self, dialect: KeyDisplayDialect) -> Self {
        self.shortcut_dialect = dialect;
        self
    }

    /// 设置窄行宽仲裁时左侧行文案的最小可读宽度。
    #[must_use]
    pub fn with_min_label_width(mut self, width: f32) -> Self {
        self.min_label_width = width.max(0.0);
        self
    }

    /// 查询指定行的行尾快捷键提示规格。
    #[must_use]
    pub fn shortcut_for_row(&self, index: usize) -> Option<&ShortcutDisplaySpec> {
        self.item_shortcuts.get(index).and_then(Option::as_ref)
    }

    /// 设置选中行。
    #[must_use]
    pub fn selected(mut self, index: usize) -> Self {
        self.selected = Some(index);
        self
    }

    /// 设置悬停行。
    #[must_use]
    pub fn hovered(mut self, index: usize) -> Self {
        self.hovered = Some(index);
        self
    }

    /// 覆盖行高。
    #[must_use]
    pub fn with_row_height(mut self, height: f32) -> Self {
        self.row_height = height.max(12.0);
        self
    }

    /// 设置为禁用状态。
    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 第 `index` 行的矩形；行高会自动收缩以适配控件高度。
    #[must_use]
    pub fn row_rect(&self, index: usize) -> Option<Rect> {
        if index >= self.items.len() {
            return None;
        }
        let rows = self.items.len().max(1) as f32;
        let height = self.row_height.min(self.rect.height() / rows).max(0.0);
        Some(Rect::new(
            self.rect.origin.x,
            self.rect.origin.y + index as f32 * height,
            self.rect.width(),
            height,
        ))
    }

    /// 计算第 `index` 行行尾 `ShortcutHint` 可用的最大宽度（先保障左侧文案最小可读宽度）。
    #[must_use]
    pub fn row_shortcut_available_width(&self, index: usize) -> f32 {
        let Some(row) = self.row_rect(index) else {
            return 0.0;
        };
        let inner_w =
            (row.width() - LIST_BOX_LABEL_LEFT_INSET - LIST_BOX_SHORTCUT_RIGHT_INSET).max(0.0);
        let reserved_label = self.min_label_width.min(inner_w);
        (inner_w - reserved_label - LIST_BOX_SHORTCUT_GAP).max(0.0)
    }

    /// 计算第 `index` 行左侧文案的最大可用宽度（若存在未隐藏的行尾快捷键提示则自动扣减其宽度）。
    pub fn row_label_max_width(&self, index: usize, text_ctx: Option<&mut TextCtx<'_>>) -> f32 {
        let Some(row) = self.row_rect(index) else {
            return 0.0;
        };
        let inner_w =
            (row.width() - LIST_BOX_LABEL_LEFT_INSET - LIST_BOX_SHORTCUT_RIGHT_INSET).max(0.0);
        let Some(spec) = self.shortcut_for_row(index).filter(|s| !s.is_empty()) else {
            return inner_w;
        };
        let avail_w = self.row_shortcut_available_width(index);
        let hint_desc = ShortcutHintDesc::from_spec(
            Rect::new(0.0, 0.0, avail_w, KbdSize::Xs.height()),
            spec.clone(),
        )
        .with_variant(KbdVariant::Subtle)
        .with_size(KbdSize::Xs)
        .with_overflow_policy(OverflowPolicy::Hide)
        .with_dialect(self.shortcut_dialect)
        .with_available_width(Some(avail_w));
        let layout = hint_desc.compute_layout(text_ctx);
        if layout.is_hidden() {
            inner_w
        } else {
            (inner_w - layout.bounds.width() - LIST_BOX_SHORTCUT_GAP).max(0.0)
        }
    }
}

/// 列表框第 `index` 行对应的稳定子节点键。
#[must_use]
pub const fn list_box_item_node(node: u64, index: usize) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0x700 + index as u64)
}

/// 归约列表框键盘导航与激活意图（`Up`/`Down`/`Home`/`End`/`PageUp`/`PageDown`/`Enter`/`Space`）。
pub fn reduce_list_box_key(
    desc: &ListBoxDesc,
    selected: &mut Option<usize>,
    chord: &KeyChord,
) -> WidgetReduceOutcome {
    if desc.disabled || desc.items.is_empty() || chord.ctrl || chord.alt || chord.meta {
        return WidgetReduceOutcome::ignored();
    }
    let len = desc.items.len();
    let page = (desc.rect.height() / desc.row_height.max(1.0))
        .floor()
        .max(1.0) as usize;
    // shortcut-gate: allow: 兼容旧版直接按键调用，命令化入口为 reduce_list_box_command
    match chord.key {
        KeyName::Named("ArrowUp") => {
            let next = match *selected {
                Some(cur) => cur.saturating_sub(1),
                None => len.saturating_sub(1),
            };
            *selected = Some(next);
            WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(next))
        }
        KeyName::Named("ArrowDown") => {
            let next = match *selected {
                Some(cur) => (cur + 1).min(len - 1),
                None => 0,
            };
            *selected = Some(next);
            WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(next))
        }
        KeyName::Named("Home") => {
            *selected = Some(0);
            WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(0))
        }
        KeyName::Named("End") => {
            let last = len - 1;
            *selected = Some(last);
            WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(last))
        }
        KeyName::Named("PageUp") => {
            let cur = selected.unwrap_or(0);
            let next = cur.saturating_sub(page);
            *selected = Some(next);
            WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(next))
        }
        KeyName::Named("PageDown") => {
            let cur = selected.unwrap_or(0);
            let next = (cur + page).min(len - 1);
            *selected = Some(next);
            WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(next))
        }
        KeyName::Named("Enter" | "Space") | KeyName::Char(' ') => {
            let active = selected.unwrap_or(0).min(len - 1);
            *selected = Some(active);
            WidgetReduceOutcome::with_intent(WidgetIntent::Activate {
                sub_key: Some(active as u64),
            })
        }
        _ => WidgetReduceOutcome::ignored(),
    }
}

/// 归约列表框命令事件（上下导航、首末项、翻页与确认激活）。
pub fn reduce_list_box_command(
    desc: &ListBoxDesc,
    selected: &mut Option<usize>,
    id: &unbound_input::CommandId,
) -> WidgetReduceOutcome {
    if desc.disabled || desc.items.is_empty() {
        return WidgetReduceOutcome::ignored();
    }
    let len = desc.items.len();
    let page = (desc.rect.height() / desc.row_height.max(1.0))
        .floor()
        .max(1.0) as usize;
    let cmd = id.as_str();
    if cmd == unbound_input::commands::builtin_commands::NAV_UP {
        let next = match *selected {
            Some(cur) => cur.saturating_sub(1),
            None => len.saturating_sub(1),
        };
        *selected = Some(next);
        WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(next))
    } else if cmd == unbound_input::commands::builtin_commands::NAV_DOWN {
        let next = match *selected {
            Some(cur) => (cur + 1).min(len - 1),
            None => 0,
        };
        *selected = Some(next);
        WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(next))
    } else if cmd == unbound_input::commands::builtin_commands::NAV_HOME {
        *selected = Some(0);
        WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(0))
    } else if cmd == unbound_input::commands::builtin_commands::NAV_END {
        let last = len - 1;
        *selected = Some(last);
        WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(last))
    } else if cmd == unbound_input::commands::builtin_commands::NAV_PAGE_UP {
        let cur = selected.unwrap_or(0);
        let next = cur.saturating_sub(page);
        *selected = Some(next);
        WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(next))
    } else if cmd == unbound_input::commands::builtin_commands::NAV_PAGE_DOWN {
        let cur = selected.unwrap_or(0);
        let next = (cur + page).min(len - 1);
        *selected = Some(next);
        WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(next))
    } else if cmd == unbound_input::commands::builtin_commands::NAV_CONFIRM {
        let active = selected.unwrap_or(0).min(len - 1);
        *selected = Some(active);
        WidgetReduceOutcome::with_intent(WidgetIntent::Activate {
            sub_key: Some(active as u64),
        })
    } else {
        WidgetReduceOutcome::ignored()
    }
}

/// 输出单选列表框的图元、命中区域与语义节点。
#[must_use]
pub fn emit_list_box(
    node: u64,
    desc: &ListBoxDesc,
    control: ControlState,
    item_glyphs: &mut [GlyphQuad],
) -> WidgetOutput {
    emit_list_box_inner(
        node,
        desc,
        control,
        item_glyphs,
        None,
        None::<&mut fn(&str, Vec2, f32) -> Vec<GlyphQuad>>,
    )
}

/// 输出单选列表框（支持传入 [`TextCtx`] 以精确测宽与排版行尾 [`ShortcutHint`] 键帽字符）。
#[must_use]
pub fn emit_list_box_with_text_ctx(
    node: u64,
    desc: &ListBoxDesc,
    control: ControlState,
    item_glyphs: &mut [GlyphQuad],
    text_ctx: Option<&mut TextCtx<'_>>,
) -> WidgetOutput {
    emit_list_box_inner(
        node,
        desc,
        control,
        item_glyphs,
        text_ctx,
        None::<&mut fn(&str, Vec2, f32) -> Vec<GlyphQuad>>,
    )
}

/// 输出单选列表框（通过外部字形塑形回调排版行尾 [`ShortcutHint`] 键帽字符）。
#[must_use]
pub fn emit_list_box_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &ListBoxDesc,
    control: ControlState,
    item_glyphs: &mut [GlyphQuad],
    mut shape: F,
) -> WidgetOutput {
    emit_list_box_inner(node, desc, control, item_glyphs, None, Some(&mut shape))
}

fn emit_list_box_inner<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &ListBoxDesc,
    control: ControlState,
    item_glyphs: &mut [GlyphQuad],
    mut text_ctx: Option<&mut TextCtx<'_>>,
    mut shaper: Option<&mut F>,
) -> WidgetOutput {
    let rect = desc.rect;
    let z = desc.z;
    let disabled = control.disabled || desc.disabled;
    let hovered = !disabled && control.phase == PointerPhase::Hovered;

    let border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if control.focused {
        Token::FOCUS_RING
    } else if hovered {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CONTROL_STROKE
    };

    let mut primitives = Vec::with_capacity(3 + desc.items.len() * 2 + item_glyphs.len());
    let mut payloads = Vec::with_capacity(item_glyphs.len());

    primitives.push(outlined(
        rect,
        LIST_BOX_RADIUS,
        if disabled {
            Token::CONTROL_DISABLED_BG
        } else {
            Token::CARD_BG
        },
        border,
        1.0,
        0.0,
        z,
    ));

    for index in 0..desc.items.len() {
        let Some(row) = desc.row_rect(index) else {
            continue;
        };
        let selected = desc.selected == Some(index);
        let row_hovered = desc.hovered == Some(index);
        let fill = if disabled {
            Token::CONTROL_DISABLED_BG
        } else if selected {
            Token::PRIMARY_SOFT
        } else if row_hovered || hovered {
            Token::CONTROL_HOVER
        } else {
            Token::NONE
        };
        primitives.push(surface(row, 0.0, fill, z + 1));
        let indicator = Rect::new(row.origin.x, row.origin.y, LIST_BOX_INDICATOR, row.height());
        primitives.push(surface(
            indicator,
            0.0,
            if selected && !disabled {
                Token::PRIMARY
            } else {
                Token::NONE
            },
            z + 2,
        ));

        if let Some(spec) = desc.shortcut_for_row(index).filter(|s| !s.is_empty()) {
            let avail_w = desc.row_shortcut_available_width(index);
            let hint_h = KbdSize::Xs.height();
            let hint_y = row.origin.y + (row.height() - hint_h) * 0.5;
            let mut hint_desc = ShortcutHintDesc::from_spec(
                Rect::new(row.origin.x, hint_y, avail_w, hint_h),
                spec.clone(),
            )
            .with_variant(KbdVariant::Subtle)
            .with_size(KbdSize::Xs)
            .with_overflow_policy(OverflowPolicy::Hide)
            .with_dialect(desc.shortcut_dialect)
            .with_available_width(Some(avail_w))
            .with_z(z + 3);
            let layout = hint_desc.compute_layout(text_ctx.as_deref_mut());
            if !layout.is_hidden() {
                let hint_x = (row.max().x - LIST_BOX_SHORTCUT_RIGHT_INSET - layout.bounds.width())
                    .max(row.origin.x + LIST_BOX_LABEL_LEFT_INSET);
                hint_desc.rect = Rect::new(hint_x, hint_y, layout.bounds.width(), hint_h);
                let hint_state = ControlState {
                    disabled,
                    ..ControlState::default()
                };
                let hint_node = node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0x750 + index as u64);
                let hint_out = if let Some(shape_fn) = shaper.as_deref_mut() {
                    emit_shortcut_hint_with_shaper(hint_node, &hint_desc, hint_state, shape_fn)
                } else {
                    emit_shortcut_hint(hint_node, &hint_desc, hint_state, text_ctx.as_deref_mut())
                };
                WidgetOutput::extend_primitives_and_payloads(
                    &mut primitives,
                    &mut payloads,
                    hint_out.primitives,
                    hint_out.payloads,
                );
            }
        }
    }

    emit_glyphs(
        item_glyphs,
        if disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_PRIMARY
        },
        z + 3,
        &mut primitives,
        &mut payloads,
    );
    let focus_visual = (control.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(rect, LIST_BOX_RADIUS));

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(z), rect)
                .with_shape(Shape::Rounded {
                    radii: [LIST_BOX_RADIUS; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer)
        }),
        a11y: Some({
            let mut list_a11y = A11yNode::new(Role::ListBox, "List box", rect)
                .clickable()
                .disabled(disabled)
                .with_size_of_set(desc.items.len());
            if let Some(sel) = desc.selected.filter(|&index| index < desc.items.len()) {
                list_a11y = list_a11y.with_active_descendant(list_box_item_node(node, sel));
            }
            list_a11y
        }),
        focusable: !disabled,
        focus_emits: (!disabled)
            .then(|| {
                FocusEmit::Node(
                    FocusNode::new(FocusId::new(node))
                        .with_enabled(true)
                        .with_activation(ActivationPolicy::Custom)
                        .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
                )
            })
            .into_iter()
            .collect(),
        focus_visual,
        ..Default::default()
    };

    if !disabled {
        let total = desc.items.len();
        for (index, label) in desc.items.iter().enumerate() {
            if let Some(row) = desc.row_rect(index) {
                let key = list_box_item_node(node, index);
                let item_label = if label.trim().is_empty() {
                    format!("Item {}", index + 1)
                } else {
                    label.clone()
                };
                let mut option = A11yNode::new(Role::ListItem, item_label, row)
                    .clickable()
                    .with_position_in_set(index + 1, total);
                option.selected = desc.selected == Some(index);
                if let Some(spec) = desc.shortcut_for_row(index).filter(|s| !s.is_empty()) {
                    option.description = spec.a11y_label(desc.shortcut_dialect);
                }
                out.with_sub_control(
                    key,
                    HitRegion::new(key, CONTROL_LAYER, u32::from(z) + 1, row)
                        .with_cursor(CursorKind::Pointer),
                    option,
                    true,
                );
            }
        }
    }

    out
}

/// 列表框单行过滤匹配结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListBoxMatch {
    /// 原列表中的行索引。
    pub index: usize,
    /// 行文本标签。
    pub label: String,
    /// [`SearchMatcher`] 匹配得分（查询为空时为 `0`）。
    pub score: u32,
    /// 高亮字符半开区间 `[start_char, end_char)` 列表。
    pub char_ranges: Vec<(usize, usize)>,
}

/// 基于 [`SearchMatcher`] 对 [`ListBoxDesc::items`] 执行过滤与排序。
///
/// 查询为空白时按原始顺序返回全部条目；查询非空时按得分降序返回命中条目。
#[must_use]
pub fn filter_list_box_items(
    desc: &ListBoxDesc,
    query: &str,
    matcher: &SearchMatcher,
) -> Vec<ListBoxMatch> {
    if query.trim().is_empty() {
        return desc
            .items
            .iter()
            .enumerate()
            .map(|(index, label)| ListBoxMatch {
                index,
                label: label.clone(),
                score: 0,
                char_ranges: Vec::new(),
            })
            .collect();
    }
    let mut matched: Vec<ListBoxMatch> = desc
        .items
        .iter()
        .enumerate()
        .filter_map(|(index, label)| {
            matcher.match_text(label, query).map(|outcome| {
                let char_ranges = outcome
                    .field_matches
                    .first()
                    .map(|fm| fm.char_ranges.clone())
                    .unwrap_or_default();
                ListBoxMatch {
                    index,
                    label: label.clone(),
                    score: outcome.score,
                    char_ranges,
                }
            })
        })
        .collect();
    matched.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.index.cmp(&b.index)));
    matched
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> ListBoxDesc {
        ListBoxDesc::new(
            Rect::new(0.0, 0.0, 200.0, 128.0),
            ["Alpha", "Beta", "Gamma", "Delta"],
        )
        .selected(1)
    }

    #[test]
    fn rows_stack_without_gaps() {
        let d = desc();
        let first = d.row_rect(0).expect("row 0");
        let second = d.row_rect(1).expect("row 1");
        assert!((first.max().y - second.origin.y).abs() < 1e-4);
        assert_eq!(first.height(), 32.0);
        assert!(d.row_rect(4).is_none());
    }

    #[test]
    fn the_selected_row_draws_a_primary_indicator() {
        let d = desc();
        let output = emit_list_box(1, &d, ControlState::default(), &mut []);
        // 外框 1 个图元，随后每行 2 个；选中行是第 2 行，其指示条位于下标 4。
        let indicator = output.primitives[4].fill_token_or_uv as u16;
        assert_eq!(indicator, Token::PRIMARY.raw());
    }

    #[test]
    fn the_primitive_count_is_constant_across_states() {
        let d = desc().hovered(2);
        let mut counts = Vec::new();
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
                        counts.push(emit_list_box(1, &d, state, &mut []).primitives.len());
                    }
                }
            }
        }
        assert!(
            counts.windows(2).all(|pair| pair[0] == pair[1]),
            "{counts:?}"
        );
    }

    #[test]
    fn filter_list_box_items_matches_and_preserves_indices() {
        let d = desc();
        let matcher = SearchMatcher::new();
        let hits = filter_list_box_items(&d, "gam", &matcher);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].index, 2);
        assert_eq!(hits[0].label, "Gamma");
        assert!(!hits[0].char_ranges.is_empty());
    }

    #[test]
    fn row_shortcut_hint_uses_subtle_xs_and_hides_in_narrow_rows() {
        let spec = unbound_input::parse_shortcut_str("Ctrl+Shift+P").expect("valid shortcut");
        let wide = ListBoxDesc::from_items(
            Rect::new(0.0, 0.0, 260.0, 64.0),
            [
                ListBoxItem::new("Command Palette").with_shortcut(Some(spec.clone())),
                ListBoxItem::new("Plain Item"),
            ],
        );
        let wide_out = emit_list_box(1, &wide, ControlState::default(), &mut []);
        // 1 外框 + 2*(2 行图元) + 1 焦点环 = 6 个基础图元，附加快捷键提示后必然大于 6。
        assert!(wide_out.primitives.len() > 6);

        // 窄行宽下先保障左侧最小可读宽度，剩余宽度不足时按 OverflowPolicy::Hide 整组隐藏。
        let narrow = ListBoxDesc::from_items(
            Rect::new(0.0, 0.0, 96.0, 64.0),
            [
                ListBoxItem::new("Command Palette").with_shortcut(Some(spec)),
                ListBoxItem::new("Plain Item"),
            ],
        );
        let narrow_out = emit_list_box(1, &narrow, ControlState::default(), &mut []);
        assert_eq!(narrow_out.primitives.len(), 5);
    }

    #[test]
    fn list_box_emits_size_of_set_pos_in_set_and_active_descendant() {
        let mut desc = ListBoxDesc::new(
            Rect::new(0.0, 0.0, 200.0, 140.0),
            vec!["One".to_owned(), "Two".to_owned(), "Three".to_owned()],
        );
        desc.selected = Some(1);
        let out = emit_list_box(99, &desc, ControlState::default(), &mut []);
        let list = out.a11y.expect("list box a11y");
        assert_eq!(list.role, Role::ListBox);
        assert_eq!(list.size_of_set, Some(3));
        assert!(list.active_descendant.is_some());
        assert_eq!(out.sub_a11y.len(), 3);
        assert_eq!(out.sub_a11y[1].1.pos_in_set, Some(2));
        assert_eq!(out.sub_a11y[1].1.size_of_set, Some(3));
        assert_eq!(list.active_descendant, Some(out.sub_a11y[1].0));
    }
}
