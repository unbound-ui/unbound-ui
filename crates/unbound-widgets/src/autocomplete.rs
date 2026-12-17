//! 自动补全 / 提及输入框（AutoComplete / MentionInput），支持前缀、拼音/双拼过滤与建议浮层指示。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_input::{CursorKind, HitRegion};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_text::search::{SearchConfig, SearchMatcher};
use unbound_theme::Token;

use crate::primitive::{glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{
    ControlState, OverlayElevationTier, OverlaySurface, PointerPhase, SurfaceChrome, WidgetOutput,
};

/// 单条自动补全匹配结果（含综合得分与 UTF-8 字符高亮区间）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutoCompleteMatch<'a> {
    /// 命中的候选文本切片。
    pub text: &'a str,
    /// 候选在原始输入切片中的下标。
    pub index: usize,
    /// [`SearchMatcher`] 计算的综合匹配得分（空查询时为 `0`）。
    pub score: u32,
    /// 候选文本中命中的字符半开区间 `[start_char, end_char)` 列表。
    pub char_ranges: Vec<(usize, usize)>,
}

/// [`AutoCompleteDesc`] 的交互状态。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AutoCompleteState {
    /// 当前查询文本。
    pub query: String,
    /// 当前高亮的建议项索引。
    pub highlighted: usize,
    /// 建议列表是否展开。
    pub open: bool,
}

impl AutoCompleteState {
    /// 按 `query` 使用 [`SearchMatcher`] 对 `candidates` 进行中文/全拼/双拼/模糊过滤与排序。
    #[must_use]
    pub fn filter<'a>(&self, candidates: &'a [String]) -> Vec<&'a str> {
        self.filter_with_highlights(candidates)
            .into_iter()
            .map(|m| m.text)
            .collect()
    }

    /// 按 `query` 使用默认 [`SearchConfig`] 过滤 `candidates`，返回带得分与高亮区间的匹配列表。
    #[must_use]
    pub fn filter_with_highlights<'a>(
        &self,
        candidates: &'a [String],
    ) -> Vec<AutoCompleteMatch<'a>> {
        self.filter_with_config(candidates, SearchConfig::new())
    }

    /// 按 `query` 与指定 [`SearchConfig`] 过滤 `candidates`，返回带得分与高亮区间的匹配列表。
    #[must_use]
    pub fn filter_with_config<'a>(
        &self,
        candidates: &'a [String],
        config: SearchConfig,
    ) -> Vec<AutoCompleteMatch<'a>> {
        let trimmed = self.query.trim();
        if trimmed.is_empty() {
            return candidates
                .iter()
                .enumerate()
                .map(|(index, c)| AutoCompleteMatch {
                    text: c.as_str(),
                    index,
                    score: 0,
                    char_ranges: Vec::new(),
                })
                .collect();
        }

        let matcher = SearchMatcher::with_config(config);
        let mut matches: Vec<AutoCompleteMatch<'a>> = candidates
            .iter()
            .enumerate()
            .filter_map(|(index, candidate)| {
                let outcome = matcher.match_text(candidate, trimmed)?;
                let char_ranges = outcome
                    .field_matches
                    .first()
                    .map(|fm| fm.char_ranges.clone())
                    .unwrap_or_default();
                Some(AutoCompleteMatch {
                    text: candidate.as_str(),
                    index,
                    score: outcome.score,
                    char_ranges,
                })
            })
            .collect();

        matches.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.index.cmp(&b.index)));
        matches
    }
}

/// 自动补全建议项的确定性子节点 ID。
#[must_use]
pub const fn autocomplete_option_node(node: u64, index: usize) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0xB00 + index as u64)
}

/// [`AutoComplete`] 描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct AutoCompleteDesc {
    /// 边界矩形。
    pub rect: Rect,
    /// 当前输入值。
    pub value: String,
    /// 匹配的建议数量。
    pub suggestion_count: usize,
    /// `open` 为 true 时渲染的可选建议标签。
    pub suggestions: Vec<String>,
    /// 建议浮层是否展开。
    pub open: bool,
    /// 无障碍标签。
    pub label: String,
    /// 基础 z-index。
    pub z: u16,
}

impl AutoCompleteDesc {
    /// 使用显式稳定业务键生成自动补全下拉建议列表的声明式 FLIP 布局过渡快照。
    #[must_use]
    pub fn layout_transition_snapshot_with_keys(
        &self,
        suggestion_keys: &[u64],
        row_height: f32,
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        let row_h = row_height.max(1.0);
        let dropdown_rect = Rect::new(
            self.rect.origin.x,
            self.rect.max().y + 4.0,
            self.rect.width(),
            row_h * self.suggestions.len() as f32,
        );
        if !self.open {
            return crate::layout_transition::WidgetLayoutTransitionSnapshot::empty(
                dropdown_rect,
                unbound_anim::LayoutTransitionAxis::Vertical,
            );
        }
        let fallback_keys = if suggestion_keys.len() < self.suggestions.len() {
            crate::layout_transition::stable_layout_item_keys_from_labels(
                "autocomplete",
                &self.suggestions,
            )
        } else {
            Vec::new()
        };
        let mut items = Vec::with_capacity(self.suggestions.len());
        for (idx, _) in self.suggestions.iter().enumerate() {
            let local_rect = Rect::new(0.0, idx as f32 * row_h, dropdown_rect.width(), row_h);
            let key = suggestion_keys
                .get(idx)
                .copied()
                .unwrap_or_else(|| fallback_keys[idx]);
            items.push(unbound_anim::LayoutItemSnapshot::new(key, local_rect, true));
        }
        crate::layout_transition::WidgetLayoutTransitionSnapshot {
            viewport_rect: dropdown_rect,
            scroll_offset: unbound_math::Vec2::ZERO,
            axis: unbound_anim::LayoutTransitionAxis::Vertical,
            items,
            suppression: crate::layout_transition::ReorderSuppressionSignal::none(),
        }
    }

    /// 基于稳定建议文本键生成自动补全下拉建议列表的声明式 FLIP 布局过渡快照。
    #[must_use]
    pub fn layout_transition_snapshot(
        &self,
        row_height: f32,
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        self.layout_transition_snapshot_with_keys(&[], row_height)
    }

    /// 创建自动补全描述符。
    #[must_use]
    pub fn new(rect: Rect, value: impl Into<String>, suggestion_count: usize) -> Self {
        Self {
            rect,
            value: value.into(),
            suggestion_count,
            suggestions: Vec::new(),
            open: false,
            label: "AutoComplete".to_owned(),
            z: 600,
        }
    }

    /// 附加建议标签与展开状态。
    #[must_use]
    pub fn with_suggestions(mut self, suggestions: Vec<String>, open: bool) -> Self {
        self.suggestion_count = suggestions.len();
        self.suggestions = suggestions;
        self.open = open;
        self
    }
}

/// 发射固定形状的自动补全输入框（1 输入框 + 1 建议徽标 + 1 焦点环 = 3 个图元）。
#[must_use]
pub fn emit_autocomplete(
    node: u64,
    desc: &AutoCompleteDesc,
    state: ControlState,
    label_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    emit_autocomplete_with_suggestions(node, desc, state, None, label_glyphs, &[])
}

/// 发射带下拉候选文本字形与高亮索引的自动补全输入框。
#[must_use]
pub fn emit_autocomplete_with_suggestions(
    node: u64,
    desc: &AutoCompleteDesc,
    state: ControlState,
    highlighted: Option<usize>,
    label_glyphs: &[GlyphQuad],
    suggestion_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(3 + label_glyphs.len());
    let mut payloads = Vec::with_capacity(label_glyphs.len());

    let hovered = state.phase == PointerPhase::Hovered;
    // WinUI AutoSuggestBox 沿用 TextBox 模板：MinHeight = TextControlThemeMinHeight = 32，
    // CornerRadius = ControlCornerRadius = 4。
    primitives.push(outlined(
        desc.rect,
        4.0,
        if state.disabled {
            // TextControlBackgroundDisabled = ControlFillColorDisabled。
            Token::CONTROL_DISABLED_BG
        } else if hovered {
            // TextControlBackgroundPointerOver = ControlFillColorSecondary。
            Token::CONTROL_HOVER
        } else {
            // TextControlBackground = ControlFillColorDefault。
            Token::CONTROL_FILL
        },
        if state.disabled {
            Token::CONTROL_DISABLED_BORDER
        } else if state.focused {
            // TextControlBorderBrushFocused = ControlStrongStrokeColorDefault。
            Token::OUTLINE_STRONG
        } else {
            // TextControlBorderBrush = TextControlElevationBorderBrush。
            Token::CONTROL_STROKE
        },
        1.0,
        0.0,
        desc.z,
    ));

    let badge_r = Rect::new(
        desc.rect.max().x - 18.0,
        desc.rect.origin.y + (desc.rect.height() - 10.0) * 0.5,
        10.0,
        10.0,
    );
    let mut badge = surface(badge_r, 5.0, Token::PRIMARY, desc.z + 1);
    if desc.suggestion_count == 0 {
        badge.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(badge.depth_u16(), 0.0);
    }
    primitives.push(badge);

    if !label_glyphs.is_empty() {
        glyphs(
            label_glyphs,
            Token::TEXT_PRIMARY,
            desc.z + 3,
            &mut primitives,
            &mut payloads,
        );
    }

    let hit = (!state.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
            .with_cursor(CursorKind::Text)
    });
    let mut a11y =
        A11yNode::new(Role::TextInput, desc.label.clone(), desc.rect).disabled(state.disabled);
    a11y.value = desc.value.clone();

    let text_input_mode = if !state.disabled {
        unbound_input::TextInputMode::active_with_cursor_area(
            true,
            [
                desc.rect.origin.x,
                desc.rect.origin.y,
                desc.rect.size.x,
                desc.rect.size.y,
            ],
        )
    } else {
        unbound_input::TextInputMode::None
    };

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !state.disabled,
        text_input_mode,
        ..Default::default()
    };
    if out.focusable {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_text_input(text_input_mode)
                .with_shortcut_context(unbound_input::commands::builtin_contexts::DROPDOWN),
        );
    }

    if desc.open && !state.disabled {
        let count = desc.suggestions.len().min(6);
        let row_h = 26.0;
        if count > 0 {
            let popup_r = Rect::new(
                desc.rect.origin.x,
                desc.rect.max().y + 4.0,
                desc.rect.width(),
                count as f32 * row_h + 8.0,
            );
            let overlay_key = node ^ 0x4143_4F56_0001;
            // AutoSuggestBoxSuggestionsList 使用 OverlayCornerRadius = 8 与 Menu 阴影阶梯。
            let chrome = SurfaceChrome::overlay(popup_r, 0)
                .with_node(overlay_key)
                .with_radius(8.0)
                .with_elevation(OverlayElevationTier::Menu);
            let mut overlay =
                OverlaySurface::menu(overlay_key, popup_r).with_surface_chrome(chrome);
            overlay.hits.push(
                HitRegion::new(overlay_key, CONTROL_LAYER, 0, popup_r)
                    .with_cursor(CursorKind::Default),
            );
            for (idx, label) in desc.suggestions.iter().take(count).enumerate() {
                let row_r = Rect::new(
                    popup_r.origin.x + 4.0,
                    popup_r.origin.y + 4.0 + idx as f32 * row_h,
                    (popup_r.width() - 8.0).max(16.0),
                    row_h - 2.0,
                );
                let row_fill = if highlighted == Some(idx) {
                    Token::SELECTION
                } else {
                    // ListViewItem 的静息底色是透明，让浮层底色透出来。
                    Token::NONE
                };
                overlay
                    .primitives
                    // ListViewItem 圆角 = ControlCornerRadius = 4。
                    .push(surface(row_r, 4.0, row_fill, 1));
                let key = autocomplete_option_node(node, idx);
                overlay.with_sub_control(
                    key,
                    HitRegion::new(key, CONTROL_LAYER, 1, row_r).with_cursor(CursorKind::Pointer),
                    A11yNode::new(Role::ListItem, label.clone(), row_r).clickable(),
                    true,
                );
            }
            if !suggestion_glyphs.is_empty() {
                glyphs(
                    suggestion_glyphs,
                    Token::TEXT_PRIMARY,
                    2,
                    &mut overlay.primitives,
                    &mut overlay.payloads,
                );
            }
            out.overlays.push(overlay);
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_text::pinyin::ShuangpinScheme;

    #[test]
    fn filter_ranks_prefix_over_substring_and_supports_pinyin_and_highlights() {
        let candidates = vec![
            "材质球".to_owned(), // lang-ok: pinyin/shuangpin matching sample
            "着色器".to_owned(), // lang-ok: pinyin/shuangpin matching sample
            "Unbound Editor".to_owned(),
            "My Unbound Plugin".to_owned(),
        ];
        let mut st = AutoCompleteState {
            query: "unbound".to_owned(),
            highlighted: 0,
            open: true,
        };
        assert_eq!(
            st.filter(&candidates),
            vec!["Unbound Editor", "My Unbound Plugin"]
        );

        // 全拼首字母匹配中文候选并返回高亮区间
        st.query = "zsq".to_owned();
        let hits = st.filter_with_highlights(&candidates);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].text, "着色器"); // lang-ok: pinyin/shuangpin matching sample
        assert_eq!(hits[0].char_ranges, vec![(0, 3)]);

        // 小鹤双拼匹配中文候选
        st.query = "cdviqq".to_owned();
        let sp_hits = st.filter_with_config(
            &candidates,
            SearchConfig::new().with_shuangpin_scheme(ShuangpinScheme::Xiaohe),
        );
        assert_eq!(sp_hits.len(), 1);
        assert_eq!(sp_hits[0].text, "材质球"); // lang-ok: pinyin/shuangpin matching sample
    }

    #[test]
    fn suggestions_popup_routes_through_overlay_surface_with_menu_chrome() {
        let desc = AutoCompleteDesc::new(Rect::new(20.0, 20.0, 240.0, 32.0), "un", 2)
            .with_suggestions(vec!["Unbound".to_owned(), "Unity".to_owned()], true);
        let out = emit_autocomplete_with_suggestions(
            42,
            &desc,
            ControlState::default(),
            Some(0),
            &[],
            &[],
        );

        assert_eq!(out.overlays.len(), 1);
        let ov = &out.overlays[0];
        let chrome = ov
            .surface_chrome
            .expect("AutoSuggestBox popup must attach SurfaceChrome::overlay");
        assert_eq!(chrome.role, crate::SurfaceRole::Overlay);
        assert_eq!(chrome.corner_radii, [8.0; 4]);
        assert_eq!(
            chrome.elevation_shadow,
            OverlayElevationTier::Menu.shadow_radius()
        );
        assert_eq!(ov.primitives.len(), 2);
        assert_eq!(
            crate::f16::unpack_radii(ov.primitives[0].corner_radii),
            [4.0; 4]
        );

        // 验证四档 SurfaceStyle 解析与顶部微高光响应。
        let acrylic = chrome.resolve(crate::SurfaceContext::default());
        assert!(acrylic.backdrop.is_some());
        assert_eq!(acrylic.primitives.len(), 2);
        assert_ne!(acrylic.primitives[0].shadow_blur, 0);

        let translucent = chrome.resolve(crate::SurfaceContext {
            style: crate::SurfaceStyle::Translucent,
            ..crate::SurfaceContext::default()
        });
        assert!(translucent.backdrop.is_none());
        assert_eq!(translucent.primitives.len(), 2);
        assert_ne!(translucent.primitives[0].shadow_blur, 0);

        let solid = chrome.resolve(crate::SurfaceContext {
            style: crate::SurfaceStyle::Solid,
            ..crate::SurfaceContext::default()
        });
        assert!(solid.backdrop.is_none());
        assert_eq!(solid.primitives.len(), 1);
        assert_ne!(solid.primitives[0].shadow_blur, 0);

        let flat = chrome.resolve(crate::SurfaceContext {
            style: crate::SurfaceStyle::Flat,
            ..crate::SurfaceContext::default()
        });
        assert!(flat.backdrop.is_none());
        assert_eq!(flat.primitives.len(), 1);
        assert_eq!(flat.primitives[0].shadow_blur, 0);
    }
}
