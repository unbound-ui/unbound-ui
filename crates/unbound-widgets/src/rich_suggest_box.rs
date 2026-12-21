//! 富文本自动建议框（`RichSuggestBox`）。
//!
//! 对齐 Windows Community Toolkit 8.2 `RichSuggestBox`：
//! 提供支持前缀触发（如 `@`）的富文本输入外框、底边强调条与占位提示文本，
//! 并在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::{A11yAction, A11yActions, A11yNode};
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_text::search::{SearchConfig, SearchField, SearchMatcher, SearchOutcome};
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use crate::search_box::{SearchBoxState, SearchItem};
use crate::switch::CONTROL_LAYER;
use crate::text_input::TextEditState;
use crate::{ControlState, PointerPhase, WidgetOutput};
use crate::ergonomics::{AlignX, AlignY, TextCtx, UiWidget};

/// 输入框外框圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const BOX_RADIUS: f32 = 4.0;
/// 底边强调线直角圆角半径（`0.0`）。
const LINE_RADIUS: f32 = 0.0;
/// 输入框水平内边距（逻辑像素）。
const BOX_PADDING_X: f32 = 10.0;
/// 文本字号（逻辑像素）。
const INPUT_FONT_SIZE: f32 = 13.0;

/// 富文本自动建议框的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct RichSuggestBoxDesc {
    /// 输入框外框矩形。
    pub rect: Rect,
    /// 当前输入正文文本。
    pub text: String,
    /// 输入为空时的占位提示文本。
    pub placeholder: String,
    /// 自动建议触发前缀（默认 `"@"`）。
    pub prefix: String,
    /// 无障碍名称。
    pub label: String,
    /// 可选下拉候选项列表（用于 `UiWidget` 运行时自动渲染 `InputDropdown` 浮层与 FLIP 过渡）。
    pub items: Vec<SearchItem>,
    /// 可选窗口视口矩形（供下拉浮层向上翻转与边界裁切计算）。
    pub viewport: Option<Rect>,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl RichSuggestBoxDesc {
    /// 生成富文本自动建议框下拉候选列表的声明式 FLIP 布局过渡快照（基于 [`SearchItem::id`] 稳定业务键）。
    #[must_use]
    pub fn layout_transition_snapshot(
        &self,
        filtered_items: &[SearchItem],
        dropdown_rect: Rect,
        row_height: f32,
        scroll_y: f32,
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        let row_h = row_height.max(1.0);
        let scroll_offset = Vec2::new(0.0, scroll_y);
        let mut items = Vec::with_capacity(filtered_items.len());
        for (idx, item) in filtered_items.iter().enumerate() {
            let y = idx as f32 * row_h;
            let screen_y = dropdown_rect.origin.y + y - scroll_y;
            let visible =
                screen_y + row_h > dropdown_rect.origin.y && screen_y < dropdown_rect.max().y;
            let local_rect = Rect::new(0.0, y, dropdown_rect.width(), row_h);
            let key =
                crate::layout_transition::stable_layout_item_key("rich_suggest_box", &item.id);
            items.push(unbound_anim::LayoutItemSnapshot::new(
                key, local_rect, visible,
            ));
        }
        crate::layout_transition::WidgetLayoutTransitionSnapshot {
            viewport_rect: dropdown_rect,
            scroll_offset,
            axis: unbound_anim::LayoutTransitionAxis::Vertical,
            items,
            suppression: crate::layout_transition::ReorderSuppressionSignal::none(),
        }
    }

    /// 按当前输入与前缀触发状态解析可见候选项列表。
    #[must_use]
    pub fn resolved_dropdown_items(&self, state: &SearchBoxState) -> Vec<SearchItem> {
        if !state.open || self.items.is_empty() {
            return Vec::new();
        }
        if extract_prefix_trigger(&self.text, self.text.len(), &self.prefix).is_some() {
            let mut probe = state.clone();
            if let Some(matches) = filter_rich_suggestions(
                &mut probe,
                self,
                &self.items,
                self.text.len(),
                SearchConfig::new(),
            ) {
                return matches
                    .into_iter()
                    .filter_map(|m| self.items.get(m.index).cloned())
                    .collect();
            }
        }
        self.items
            .iter()
            .filter(|item| item.is_selectable())
            .cloned()
            .collect()
    }

    /// 构造复用统一 [`crate::input_dropdown::InputDropdownDesc`] 内核的下拉描述符。
    #[must_use]
    pub fn dropdown_desc(
        &self,
        state: &SearchBoxState,
        viewport: Rect,
    ) -> crate::input_dropdown::InputDropdownDesc {
        let resolved = self.resolved_dropdown_items(state);
        let items: Vec<crate::input_dropdown::InputDropdownItem> = resolved
            .iter()
            .map(|item| {
                let mut dd_item = crate::input_dropdown::InputDropdownItem::new(
                    format!("rich_suggest_box:{}", item.id),
                    item.title.clone(),
                );
                if let Some(sub) = &item.subtitle {
                    dd_item = dd_item.with_secondary(sub.clone());
                }
                dd_item
            })
            .collect();
        let mut dd = crate::input_dropdown::InputDropdownDesc::new(self.rect, viewport)
            .with_items(items)
            .with_show_leading_icons(false)
            .with_hovered_index(state.highlighted_index);
        if let Some(trigger) = extract_prefix_trigger(&self.text, self.text.len(), &self.prefix) {
            if !trigger.query.is_empty() {
                dd = dd.with_highlight_query(trigger.query);
            }
        }
        dd
    }

    /// 复用真实 `InputDropdown` 几何（含向上翻转与滚动偏移）生成富文本自动建议框的 FLIP 快照。
    #[must_use]
    pub fn layout_transition_snapshot_for_state(
        &self,
        state: &SearchBoxState,
        viewport: Rect,
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        let dd_desc = self.dropdown_desc(state, viewport);
        let dd_state = crate::input_dropdown::InputDropdownState {
            open: state.open && !dd_desc.items.is_empty(),
            scroll_offset: state.scroll_offset_y.max(0.0),
            ..crate::input_dropdown::InputDropdownState::new()
        };
        dd_desc.layout_transition_snapshot(&dd_state)
    }

    /// 生成供原生 Overlay-aware FLIP 通道消费的富文本自动建议框浮层布局过渡快照。
    #[must_use]
    pub fn overlay_layout_transition_snapshot(
        &self,
        node: u64,
        state: &SearchBoxState,
        viewport: Rect,
    ) -> Option<crate::layout_transition::OverlayLayoutTransitionSnapshot> {
        if !state.open {
            return None;
        }
        let dd_desc = self.dropdown_desc(state, viewport);
        if dd_desc.items.is_empty() {
            return None;
        }
        let dd_state = crate::input_dropdown::InputDropdownState {
            open: true,
            scroll_offset: state.scroll_offset_y.max(0.0),
            ..crate::input_dropdown::InputDropdownState::new()
        };
        let snap = dd_desc.layout_transition_snapshot(&dd_state);
        Some(crate::input_dropdown::build_overlay_dropdown_snapshot(
            rich_suggest_box_overlay_key(node),
            snap.viewport_rect,
            snap.scroll_offset.y,
            0,
            false,
            snap.items,
        ))
    }

    /// 复用统一 [`crate::input_dropdown::emit_input_dropdown_with_shaper`] 发射富文本自动建议下拉浮层。
    #[must_use]
    pub fn render_dropdown_overlay(
        &self,
        node: u64,
        state: &SearchBoxState,
        viewport: Rect,
        text_ctx: &mut crate::ergonomics::TextCtx<'_>,
    ) -> WidgetOutput {
        if !state.open {
            return WidgetOutput::default();
        }
        let dd_desc = self.dropdown_desc(state, viewport);
        if dd_desc.items.is_empty() {
            return WidgetOutput::default();
        }
        let mut dd_state = crate::input_dropdown::InputDropdownState {
            open: true,
            scroll_offset: state.scroll_offset_y.max(0.0),
            ..crate::input_dropdown::InputDropdownState::new()
        };
        let mut out = crate::input_dropdown::emit_input_dropdown_with_shaper(
            node,
            &dd_desc,
            &mut dd_state,
            |text, pos, size| {
                text_ctx.shape_line(
                    text,
                    Rect::new(
                        pos.x,
                        pos.y,
                        dd_desc.anchor_rect.width().max(200.0),
                        size + 6.0,
                    ),
                    size,
                    400,
                    crate::ergonomics::AlignX::Left,
                    crate::ergonomics::AlignY::Top,
                )
            },
        );
        let key = rich_suggest_box_overlay_key(node);
        for overlay in &mut out.overlays {
            if overlay.key == crate::input_dropdown::input_dropdown_overlay_key(node) {
                overlay.key = key;
            }
        }
        out
    }

    /// 创建指定外框与占位文本的富文本自动建议框描述符。
    #[must_use]
    pub fn new(rect: Rect, placeholder: impl Into<String>) -> Self {
        Self {
            rect,
            text: String::new(),
            placeholder: placeholder.into(),
            prefix: "@".to_owned(),
            label: "RichSuggestBox".to_owned(),
            items: Vec::new(),
            viewport: None,
            z: 710.0,
        }
    }

    /// 绑定下拉候选项列表。
    #[must_use]
    pub fn with_items(mut self, items: Vec<SearchItem>) -> Self {
        self.items = items;
        self
    }

    /// 绑定用于下拉浮层翻转与裁切计算的窗口视口矩形。
    #[must_use]
    pub const fn with_viewport(mut self, viewport: Option<Rect>) -> Self {
        self.viewport = viewport;
        self
    }

    /// 设置当前输入文本。
    #[must_use]
    pub fn with_text(mut self, text: impl Into<String>) -> Self {
        self.text = text.into();
        self
    }

    /// 设置自动建议触发前缀。
    #[must_use]
    pub fn with_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.prefix = prefix.into();
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub const fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 返回当前应展示的文本切片（正文非空时显示正文，否则显示占位文本）。
    #[must_use]
    pub fn display_text(&self) -> &str {
        if self.text.is_empty() {
            &self.placeholder
        } else {
            &self.text
        }
    }

    /// 与 WinUI 3 WCT `RichSuggestBox` 对齐的默认样例描述符。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "Type @ to mention...")
    }
}

/// 富文本自动建议框下拉浮层的确定性表面键。
#[must_use]
pub const fn rich_suggest_box_overlay_key(node: u64) -> u64 {
    node ^ 0x5253_424F_0001u64
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射富文本自动建议框图元（不含文本字形塑形）。
#[must_use]
pub fn emit_rich_suggest_box(
    node: u64,
    desc: &RichSuggestBoxDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_rich_suggest_box_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射富文本自动建议框图元，并通过外部字形塑形回调绘制输入或占位文本。
#[must_use]
pub fn emit_rich_suggest_box_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &RichSuggestBoxDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;
    let is_placeholder = desc.text.is_empty();

    let bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::INPUT_BG
    };
    let border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.focused || state.selected {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CONTROL_STROKE
    };
    let bottom_stroke = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.focused || state.selected {
        Token::PRIMARY
    } else {
        Token::CONTROL_STROKE_STRONG
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else if is_placeholder {
        Token::TEXT_SECONDARY
    } else {
        Token::TEXT_PRIMARY
    };

    let mut primitives = Vec::with_capacity(3);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect, BOX_RADIUS, bg, border, 1.0, 0.0, base_z,
    ));

    // WinUI 风格输入框底边强调线（聚焦时加粗为 2px 主题色）。
    let line_h = if state.focused && !disabled { 2.0 } else { 1.0 };
    primitives.push(surface(
        Rect::new(
            desc.rect.origin.x + 2.0,
            desc.rect.origin.y + desc.rect.height() - line_h,
            (desc.rect.width() - 4.0).max(0.0),
            line_h,
        ),
        LINE_RADIUS,
        bottom_stroke,
        base_z.saturating_add(1),
    ));

    let origin = Vec2::new(
        desc.rect.origin.x + BOX_PADDING_X,
        desc.rect.origin.y + (desc.rect.height() - INPUT_FONT_SIZE).max(0.0) * 0.5,
    );
    let quads = shape(desc.display_text(), origin, INPUT_FONT_SIZE);
    emit_glyphs(
        &quads,
        text_color,
        base_z.saturating_add(2),
        &mut primitives,
        &mut payloads,
    );

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect)
                .with_shape(Shape::Rounded {
                    radii: [BOX_RADIUS; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Text)
        }),
        a11y: Some({
            let label = if desc.label.trim().is_empty() {
                "Rich suggest box".to_owned()
            } else {
                desc.label.clone()
            };
            let mut node = A11yNode::new(Role::TextInput, label, desc.rect)
                .disabled(disabled)
                .with_focusable(!disabled);
            if !disabled {
                node = node.with_actions(A11yActions::from_iter([
                    A11yAction::Click,
                    A11yAction::Focus,
                    A11yAction::SetValue,
                ]));
            }
            node
        }),
        focusable: !disabled,
        ..Default::default()
    }
}

/// 从输入正文与光标位置提取出的前缀触发上下文（例如 `@alice`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RichSuggestTrigger<'a> {
    /// 触发前缀在原字符串中的起始字节下标。
    pub prefix_byte_index: usize,
    /// 前缀之后、光标之前的查询子串。
    pub query: &'a str,
}

/// 富文本自动建议过滤命中结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RichSuggestMatch {
    /// 候选项在输入切片中的下标。
    pub index: usize,
    /// 匹配详情与高亮区间。
    pub outcome: SearchOutcome,
}

/// 从 `text` 的 `cursor_byte` 之前提取激活的前缀触发词（默认 `@`）。
///
/// 要求前缀位于字符串开头或紧邻空白字符之后，且前缀到光标之间不含空白字符。
#[must_use]
pub fn extract_prefix_trigger<'a>(
    text: &'a str,
    cursor_byte: usize,
    prefix: &str,
) -> Option<RichSuggestTrigger<'a>> {
    if prefix.is_empty() {
        return None;
    }
    let before = unbound_text::truncate_utf8_bytes(text, cursor_byte);
    let prefix_pos = before.rfind(prefix)?;
    if prefix_pos > 0 {
        let prev_char = before.get(..prefix_pos)?.chars().next_back()?;
        if !prev_char.is_whitespace() {
            return None;
        }
    }
    let query_start = prefix_pos + prefix.len();
    let query = before.get(query_start..)?;
    if query.chars().any(char::is_whitespace) {
        return None;
    }
    Some(RichSuggestTrigger {
        prefix_byte_index: prefix_pos,
        query,
    })
}

/// 连接 [`SearchBoxState`] 与 [`RichSuggestBoxDesc`] 的前缀触发过滤辅助函数。
///
/// 当检测到激活前缀（如 `@`）时，将触发查询同步到 `state.edit` 并使用
/// [`SearchMatcher`] 对候选列表执行多字段加权过滤与排序；未处于前缀触发态则返回 `None`。
pub fn filter_rich_suggestions(
    state: &mut SearchBoxState,
    desc: &RichSuggestBoxDesc,
    candidates: &[SearchItem],
    cursor_byte: usize,
    config: SearchConfig,
) -> Option<Vec<RichSuggestMatch>> {
    let trigger = extract_prefix_trigger(&desc.text, cursor_byte, &desc.prefix)?;
    if state.query() != trigger.query {
        state.edit = TextEditState::with_text(trigger.query);
    }
    if trigger.query.is_empty() {
        state.open = !candidates.is_empty();
        return Some(
            candidates
                .iter()
                .enumerate()
                .filter(|(_, item)| item.is_selectable())
                .map(|(index, _)| RichSuggestMatch {
                    index,
                    outcome: SearchOutcome {
                        score: 0,
                        field_matches: Vec::new(),
                        truncated: false,
                    },
                })
                .collect(),
        );
    }
    let matcher = SearchMatcher::with_config(config);
    let mut matched: Vec<RichSuggestMatch> = candidates
        .iter()
        .enumerate()
        .filter(|(_, item)| item.is_selectable())
        .filter_map(|(index, item)| {
            let mut fields = vec![SearchField::new(&item.title, 100)];
            if let Some(sub) = &item.subtitle {
                fields.push(SearchField::new(sub, 60));
            }
            if let Some(kw) = &item.keywords {
                fields.push(SearchField::new(kw, 40));
            }
            matcher
                .match_fields_with_recency(&fields, trigger.query, item.recency)
                .map(|outcome| RichSuggestMatch { index, outcome })
        })
        .collect();
    matched.sort_by(|a, b| {
        b.outcome
            .score
            .cmp(&a.outcome.score)
            .then_with(|| a.index.cmp(&b.index))
    });
    state.open = !matched.is_empty();
    Some(matched)
}

/// 将选中的建议文本回填替换掉当前 `@query` 触发片段，返回 `(新文本, 新光标字节位置)`。
#[must_use]
pub fn apply_rich_suggestion(
    text: &str,
    cursor_byte: usize,
    prefix: &str,
    insertion: &str,
) -> Option<(String, usize)> {
    let trigger = extract_prefix_trigger(text, cursor_byte, prefix)?;
    let end = unbound_text::truncate_utf8_bytes(text, cursor_byte).len();
    let before_prefix = text.get(..trigger.prefix_byte_index)?;
    let after_cursor = text.get(end..)?;
    let mut next = String::with_capacity(text.len() + insertion.len() + 1);
    next.push_str(before_prefix);
    next.push_str(prefix);
    next.push_str(insertion);
    let new_cursor = next.len();
    next.push_str(after_cursor);
    Some((next, new_cursor))
}

impl UiWidget for RichSuggestBoxDesc {
    type State = crate::search_box::SearchBoxState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::TextInput { ime_allowed: true };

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
    use unbound_math::Rect;

    use crate::rich_suggest_box::{RichSuggestBoxDesc, emit_rich_suggest_box};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_shows_mention_placeholder() {
        let desc = RichSuggestBoxDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 36.0));
        assert_eq!(desc.display_text(), "Type @ to mention...");
        assert_eq!(desc.prefix, "@");
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = RichSuggestBoxDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 36.0));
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
                        counts.push(emit_rich_suggest_box(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }

    #[test]
    fn prefix_trigger_filters_via_search_box_state_and_applies() {
        use unbound_text::search::SearchConfig;

        use crate::rich_suggest_box::{apply_rich_suggestion, filter_rich_suggestions};
        use crate::search_box::{SearchBoxState, SearchItem};

        let desc = RichSuggestBoxDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 36.0))
            .with_text("Hello @ali");
        let cursor = desc.text.len();
        let mut search_state = SearchBoxState::new();
        let candidates = vec![
            SearchItem::new("1", "Alice").with_subtitle("Engineering"),
            SearchItem::new("2", "Bob").with_subtitle("Design"),
        ];
        let hits = filter_rich_suggestions(
            &mut search_state,
            &desc,
            &candidates,
            cursor,
            SearchConfig::new(),
        )
        .expect("active @ trigger");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].index, 0);
        assert!(search_state.open);

        let (updated, new_cursor) =
            apply_rich_suggestion(&desc.text, cursor, &desc.prefix, "Alice")
                .expect("apply suggestion");
        assert_eq!(updated, "Hello @Alice");
        assert_eq!(new_cursor, updated.len());
    }

    #[test]
    fn apply_rich_suggestion_handles_multibyte_cjk_and_emoji_at_any_byte_offset() {
        use crate::rich_suggest_box::apply_rich_suggestion;

        // 覆盖中文与 Emoji 混合输入的所有字节偏移（含落在多字节字符内部的偏移），确保永不 panic。
        let text = "你好 @测试🚀尾部"; // lang-ok: UTF-8 CJK+Emoji regression fixture
        for cursor_byte in 0..=text.len() + 4 {
            if let Some((updated, new_cursor)) =
                apply_rich_suggestion(text, cursor_byte, "@", "Alice")
            {
                assert!(updated.is_char_boundary(new_cursor));
                assert!(updated.starts_with("你好 @Alice")); // lang-ok: UTF-8 CJK+Emoji regression fixture
            }
        }

        // 光标落在“试”字节内部时向下对齐到“测”之后，保留“试🚀尾部”。
        let prefix_idx = text.find('@').expect("prefix @");
        let inside_second_cjk = prefix_idx + 1 + "测".len() + 1; // lang-ok: UTF-8 CJK regression fixture
        let (updated, new_cursor) = apply_rich_suggestion(text, inside_second_cjk, "@", "Alice")
            .expect("interior byte offset aligns safely");
        assert_eq!(updated, "你好 @Alice试🚀尾部"); // lang-ok: UTF-8 CJK+Emoji regression fixture
        assert_eq!(
            updated.get(..new_cursor),
            Some("你好 @Alice") // lang-ok: UTF-8 CJK+Emoji regression fixture
        );
    }
}
