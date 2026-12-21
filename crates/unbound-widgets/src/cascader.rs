//! 多级联动选择器（Cascader）。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_input::{CursorKind, HitRegion};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_text::search::{SearchConfig, SearchMatcher};
use unbound_theme::Token;

use crate::primitive::{curve_stroke, glyphs, outlined, surface};
use crate::search_box::SearchBoxState;
use crate::switch::CONTROL_LAYER;
use crate::text_input::TextEditState;
use crate::{ControlState, PointerPhase, WidgetOutput};
use unbound_math::Vec2;
use crate::ergonomics::{AlignX, AlignY, TextCtx, UiWidget, WidgetInputEvent, WidgetReduceCtx, WidgetReduceOutcome};

const MAX_LEVELS: usize = 3;

/// [`CascaderDesc`] 的层级选项节点。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CascaderOption {
    /// 选项值/ID。
    pub value: String,
    /// 显示标签。
    pub label: String,
    /// 嵌套子选项。
    pub children: Vec<CascaderOption>,
}

impl CascaderOption {
    /// 创建叶子选项。
    #[must_use]
    pub fn leaf(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            children: Vec::new(),
        }
    }

    /// 创建带子选项的分支选项。
    #[must_use]
    pub fn branch(
        value: impl Into<String>,
        label: impl Into<String>,
        children: Vec<CascaderOption>,
    ) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            children,
        }
    }
}

/// 级联选择器展平后的单条完整路径结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CascaderFlatPath {
    /// 从根到叶子的值路径（选中后直接回填到 `CascaderState::path`）。
    pub values: Vec<String>,
    /// 从根到叶子的展示标签路径。
    pub labels: Vec<String>,
    /// 拼接后的展示路径字符串（例如 `"Region / Province / City"`）。
    pub display_path: String,
    /// [`SearchMatcher`] 匹配得分（未过滤时为 `0`）。
    pub score: u32,
    /// 高亮字符半开区间 `[start_char, end_char)` 列表。
    pub char_ranges: Vec<(usize, usize)>,
}

/// [`CascaderDesc`] 的交互状态。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CascaderState {
    /// 跨层级选中的值路径。
    pub path: Vec<String>,
    /// 多列弹出面板是否展开。
    pub open: bool,
    /// 全局路径搜索模式下复用的搜索框状态。
    pub search: SearchBoxState,
}

impl CascaderState {
    /// 更新全局路径搜索查询词。
    pub fn set_search_query(&mut self, query: impl Into<String>) {
        self.search.edit = TextEditState::with_text(query);
    }

    /// 选中展平路径条目，回填完整值路径并收起面板、清空搜索词。
    pub fn select_flat_path(&mut self, flat: &CascaderFlatPath) {
        self.path = flat.values.clone();
        self.open = false;
        self.search.edit = TextEditState::new();
    }
}

/// [`Cascader`] 描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct CascaderDesc {
    /// 边界矩形。
    pub rect: Rect,
    /// 根级选项列表。
    pub options: Vec<CascaderOption>,
    /// 当前选中路径。
    pub path: Vec<String>,
    /// 是否启用全局路径搜索模式（默认 `false`）。
    pub searchable: bool,
    /// 全局路径搜索下拉单行高度（dp，默认 `32.0`）。
    pub row_height: f32,
    /// 全局路径搜索下拉纵向滚动偏移（dp）。
    pub scroll_offset_y: f32,
    /// 可选窗口视口矩形（供搜索路径下拉浮层自适应向上翻转与防越界钳制）。
    pub viewport: Option<Rect>,
    /// 无障碍标签。
    pub label: String,
    /// 基础 z-index。
    pub z: u16,
}

impl CascaderDesc {
    /// 创建级联选择器描述符。
    #[must_use]
    pub fn new(rect: Rect, options: Vec<CascaderOption>, path: Vec<String>) -> Self {
        Self {
            rect,
            options,
            path,
            searchable: false,
            row_height: 32.0,
            scroll_offset_y: 0.0,
            viewport: None,
            label: "Cascader".to_owned(),
            z: 600,
        }
    }

    /// 开启或关闭全局路径搜索模式。
    #[must_use]
    pub const fn with_searchable(mut self, searchable: bool) -> Self {
        self.searchable = searchable;
        self
    }

    /// 设置全局路径搜索下拉单行高度（dp）。
    #[must_use]
    pub const fn with_row_height(mut self, row_height: f32) -> Self {
        self.row_height = row_height.max(1.0);
        self
    }

    /// 设置全局路径搜索下拉纵向滚动偏移（dp）。
    #[must_use]
    pub const fn with_scroll_offset_y(mut self, offset: f32) -> Self {
        self.scroll_offset_y = offset.max(0.0);
        self
    }

    /// 设置窗口视口矩形（供搜索路径下拉浮层自适应向上翻转与防越界钳制）。
    #[must_use]
    pub const fn with_viewport(mut self, viewport: Rect) -> Self {
        self.viewport = Some(viewport);
        self
    }

    /// 将多级 [`CascaderOption`] 展平为完整叶子路径列表。
    #[must_use]
    pub fn flatten_paths(&self) -> Vec<CascaderFlatPath> {
        let mut out = Vec::new();
        let mut values = Vec::new();
        let mut labels = Vec::new();
        for opt in &self.options {
            flatten_option(opt, &mut values, &mut labels, &mut out);
        }
        out
    }

    /// 在全局路径搜索模式下使用 [`SearchMatcher`] 过滤并排序展平路径。
    #[must_use]
    pub fn search_paths(&self, query: &str) -> Vec<CascaderFlatPath> {
        self.search_paths_with_config(query, SearchConfig::new())
    }

    /// 使用指定 [`SearchConfig`] 搜索展平路径。
    #[must_use]
    pub fn search_paths_with_config(
        &self,
        query: &str,
        config: SearchConfig,
    ) -> Vec<CascaderFlatPath> {
        let all = self.flatten_paths();
        if !self.searchable || query.trim().is_empty() {
            return all;
        }
        let matcher = SearchMatcher::with_config(config);
        let mut matched: Vec<CascaderFlatPath> = all
            .into_iter()
            .filter_map(|mut item| {
                matcher
                    .match_text(&item.display_path, query)
                    .map(|outcome| {
                        item.score = outcome.score;
                        item.char_ranges = outcome
                            .field_matches
                            .first()
                            .map(|fm| fm.char_ranges.clone())
                            .unwrap_or_default();
                        item
                    })
            })
            .collect();
        matched.sort_by_key(|item| std::cmp::Reverse(item.score));
        matched
    }

    /// 构建可搜索级联路径下拉的共享 [`crate::input_dropdown::InputDropdownDesc`]，
    /// 供真实布局、渲染与 FLIP 快照共用单一事实源。
    #[must_use]
    pub fn searchable_dropdown_desc(
        &self,
        state: &CascaderState,
        viewport: Rect,
    ) -> crate::input_dropdown::InputDropdownDesc {
        let query = state.search.query();
        let hits = self.search_paths(query);
        let active_path = if state.path.is_empty() {
            &self.path
        } else {
            &state.path
        };
        let mut selected_pos = None;
        let items: Vec<crate::input_dropdown::InputDropdownItem> = hits
            .iter()
            .enumerate()
            .map(|(pos, flat)| {
                if !active_path.is_empty() && flat.values == *active_path {
                    selected_pos = Some(pos);
                }
                let stable_id = flat.values.join("/");
                crate::input_dropdown::InputDropdownItem::new(stable_id, flat.display_path.clone())
            })
            .collect();
        let mut dd = crate::input_dropdown::InputDropdownDesc::new(self.rect, viewport)
            .with_items(items)
            .with_show_leading_icons(false)
            .with_row_height(self.row_height)
            .with_selected_index(selected_pos);
        if !query.trim().is_empty() {
            dd = dd.with_highlight_query(query);
        }
        dd
    }

    /// 基于真实 `InputDropdown` 布局几何（含向上翻转与滚动偏移）生成级联搜索下拉 FLIP 快照。
    #[must_use]
    pub fn layout_transition_snapshot(
        &self,
        state: &CascaderState,
        viewport: Rect,
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        let dd_desc = self.searchable_dropdown_desc(state, viewport);
        let dd_state = crate::input_dropdown::InputDropdownState {
            open: state.open && self.searchable && !dd_desc.items.is_empty(),
            scroll_offset: self.scroll_offset_y.max(0.0),
            ..crate::input_dropdown::InputDropdownState::new()
        };
        dd_desc.layout_transition_snapshot(&dd_state)
    }

    /// 生成供原生 Overlay-aware FLIP 通道消费的级联搜索下拉浮层快照。
    #[must_use]
    pub fn overlay_layout_transition_snapshot(
        &self,
        node: u64,
        state: &CascaderState,
        viewport: Rect,
    ) -> Option<crate::layout_transition::OverlayLayoutTransitionSnapshot> {
        if !self.searchable || !state.open {
            return None;
        }
        let dd_desc = self.searchable_dropdown_desc(state, viewport);
        if dd_desc.items.is_empty() {
            return None;
        }
        let dd_state = crate::input_dropdown::InputDropdownState {
            open: true,
            scroll_offset: self.scroll_offset_y.max(0.0),
            ..crate::input_dropdown::InputDropdownState::new()
        };
        let snap = dd_desc.layout_transition_snapshot(&dd_state);
        Some(crate::input_dropdown::build_overlay_dropdown_snapshot(
            cascader_overlay_key(node),
            snap.viewport_rect,
            snap.scroll_offset.y,
            0,
            false,
            snap.items,
        ))
    }

    /// 复用统一 [`crate::input_dropdown::emit_input_dropdown_with_shaper`] 发射级联搜索下拉浮层。
    #[must_use]
    pub fn render_searchable_dropdown_overlay(
        &self,
        node: u64,
        state: &CascaderState,
        viewport: Rect,
        text_ctx: &mut crate::ergonomics::TextCtx<'_>,
    ) -> WidgetOutput {
        if !self.searchable || !state.open {
            return WidgetOutput::default();
        }
        let dd_desc = self.searchable_dropdown_desc(state, viewport);
        if dd_desc.items.is_empty() {
            return WidgetOutput::default();
        }
        let mut dd_state = crate::input_dropdown::InputDropdownState {
            open: true,
            scroll_offset: self.scroll_offset_y.max(0.0),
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
        let key = cascader_overlay_key(node);
        for overlay in &mut out.overlays {
            if overlay.key == crate::input_dropdown::input_dropdown_overlay_key(node) {
                overlay.key = key;
            }
        }
        out
    }
}

/// 级联搜索下拉浮层的确定性表面键。
#[must_use]
pub const fn cascader_overlay_key(node: u64) -> u64 {
    node ^ 0x4341_5343_0001u64
}

fn flatten_option(
    opt: &CascaderOption,
    values: &mut Vec<String>,
    labels: &mut Vec<String>,
    out: &mut Vec<CascaderFlatPath>,
) {
    values.push(opt.value.clone());
    labels.push(opt.label.clone());
    if opt.children.is_empty() {
        out.push(CascaderFlatPath {
            values: values.clone(),
            labels: labels.clone(),
            display_path: labels.join(" / "),
            score: 0,
            char_ranges: Vec::new(),
        });
    } else {
        for child in &opt.children {
            flatten_option(child, values, labels, out);
        }
    }
    values.pop();
    labels.pop();
}

/// 级联选择器面包屑层级胶囊（`0..3`）的确定性子节点 ID。
#[must_use]
pub const fn cascader_level_node(node: u64, level: usize) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0xA00 + level as u64)
}

/// 发射固定形状的级联选择器（1 触发器 + 3 层级胶囊 + 1 箭头 + 1 焦点环 = 6 个图元）。
#[must_use]
pub fn emit_cascader(
    node: u64,
    desc: &CascaderDesc,
    state: ControlState,
    label_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(6 + label_glyphs.len());
    let mut payloads = Vec::with_capacity(label_glyphs.len());

    let hovered = state.phase == PointerPhase::Hovered;
    // 无原生 WinUI 对应控件；触发器对齐 ComboBox：
    // CornerRadius = ControlCornerRadius = 4，底色 ControlFillColorDefault。
    primitives.push(outlined(
        desc.rect,
        4.0,
        if state.disabled {
            // ComboBoxBackgroundDisabled = ControlFillColorDisabled。
            Token::CONTROL_DISABLED_BG
        } else if hovered {
            // ComboBoxBackgroundPointerOver = ControlFillColorSecondary。
            Token::CONTROL_HOVER
        } else {
            Token::CONTROL_FILL
        },
        if state.disabled {
            Token::CONTROL_DISABLED_BORDER
        } else if state.focused {
            // ComboBoxBackgroundBorderBrushFocused = FocusStrokeColorOuter。
            Token::OUTLINE_STRONG
        } else {
            // ComboBoxBorderBrush = ControlElevationBorderBrush。
            Token::CONTROL_STROKE
        },
        1.0,
        0.0,
        desc.z,
    ));

    let pill_w = ((desc.rect.width() - 36.0) / MAX_LEVELS as f32).max(16.0);
    let pill_h = (desc.rect.height() - 10.0).max(12.0);
    for level in 0..MAX_LEVELS {
        let r = Rect::new(
            desc.rect.origin.x + 6.0 + level as f32 * (pill_w + 4.0),
            desc.rect.origin.y + 5.0,
            pill_w,
            pill_h,
        );
        let active = level < desc.path.len();
        let mut inst = surface(
            r,
            4.0,
            if active {
                Token::PRIMARY_SOFT
            } else {
                Token::SURFACE_SUNKEN
            },
            desc.z + 1,
        );
        if !active && level > 0 {
            inst.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(inst.depth_u16(), 0.0);
        }
        primitives.push(inst);
    }

    // 展开箭头：与 ComboBox 一致，12×12 图标距右沿 14px，故中心在右沿内 20px。
    let chev_cx = desc.rect.max().x - 20.0;
    let chev_cy = desc.rect.origin.y + desc.rect.height() * 0.5;
    curve_stroke(
        [chev_cx - 4.0, chev_cy - 2.0],
        [chev_cx, chev_cy + 2.0],
        1.5,
        Token::TEXT_SECONDARY,
        desc.z + 2,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        [chev_cx, chev_cy + 2.0],
        [chev_cx + 4.0, chev_cy - 2.0],
        1.5,
        Token::TEXT_SECONDARY,
        desc.z + 2,
        &mut primitives,
        &mut payloads,
    );

    let focus_visual =
        (state.focus_visible).then(|| crate::FocusVisualSpec::standard(desc.rect, 4.0));

    if !label_glyphs.is_empty() {
        glyphs(
            label_glyphs,
            Token::TEXT_PRIMARY,
            desc.z + 4,
            &mut primitives,
            &mut payloads,
        );
    }

    let hit = (!state.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
            .with_cursor(CursorKind::Pointer)
    });
    let a11y =
        A11yNode::new(Role::ComboBox, desc.label.clone(), desc.rect).disabled(state.disabled);

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !state.disabled,
        focus_visual,
        ..Default::default()
    };

    if !state.disabled {
        for (level, seg) in desc.path.iter().take(MAX_LEVELS).enumerate() {
            let r = Rect::new(
                desc.rect.origin.x + 6.0 + level as f32 * (pill_w + 4.0),
                desc.rect.origin.y + 5.0,
                pill_w,
                pill_h,
            );
            let key = cascader_level_node(node, level);
            out.with_sub_control(
                key,
                HitRegion::new(key, CONTROL_LAYER, u32::from(desc.z) + 1, r)
                    .with_cursor(CursorKind::Pointer),
                A11yNode::new(Role::Button, seg.clone(), r).clickable(),
                true,
            );
        }
    }

    out
}

impl UiWidget for CascaderDesc {
    type State = crate::cascader::CascaderState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::OverlayHost;

    fn initial_state(&self) -> Self::State {
        crate::cascader::CascaderState {
            path: self.path.clone(),
            ..Default::default()
        }
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(220.0), self.rect.height().max(36.0))
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        match event {
            WidgetInputEvent::PointerDown { .. } => {
                state.open = !state.open;
                WidgetReduceOutcome::consumed()
            }
            WidgetInputEvent::TextInput(txt) if self.searchable => {
                let mut next = state.search.query().to_owned();
                next.push_str(txt);
                state.set_search_query(next);
                state.open = true;
                WidgetReduceOutcome::consumed()
            }
            WidgetInputEvent::Command { id, .. } => {
                use unbound_input::commands::builtin_commands as bc;
                match id.as_str() {
                    bc::DROPDOWN_OPEN if !state.open => {
                        state.open = true;
                        WidgetReduceOutcome::consumed()
                    }
                    bc::DROPDOWN_CLOSE | bc::NAV_CANCEL if state.open => {
                        state.open = false;
                        WidgetReduceOutcome::consumed()
                    }
                    _ => WidgetReduceOutcome::ignored(),
                }
            }
            _ => WidgetReduceOutcome::ignored(),
        }
    }

    fn layout_transition_snapshot(
        &self,
        rect: Rect,
        state: &Self::State,
    ) -> Option<crate::layout_transition::WidgetLayoutTransitionSnapshot> {
        if !self.searchable {
            return None;
        }
        let mut desc = self.clone();
        desc.rect = rect;
        let viewport = desc
            .viewport
            .filter(|v| v.width() > 0.0 && v.height() > 0.0)
            .unwrap_or_else(|| {
                Rect::new(0.0, 0.0, rect.max().x.max(1280.0), rect.max().y.max(800.0))
            });
        Some(desc.layout_transition_snapshot(state, viewport))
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
        if !state.path.is_empty() {
            desc.path = state.path.clone();
        }
        let display = desc.path.join(" / ");
        let text_r = Rect::new(
            rect.origin.x + 10.0,
            rect.origin.y + 2.0,
            (rect.width() - 36.0).max(16.0),
            (rect.height() - 4.0).max(16.0),
        );
        let label_glyphs = if display.is_empty() {
            Vec::new()
        } else {
            text_ctx.shape_line_ellipsized(
                &display,
                text_r,
                13.0,
                400,
                AlignX::Left,
                AlignY::Middle,
            )
        };
        let mut out = crate::cascader::emit_cascader(node, &desc, control, &label_glyphs);
        if desc.searchable && state.open && !control.disabled {
            let viewport = desc
                .viewport
                .filter(|v| v.width() > 0.0 && v.height() > 0.0)
                .unwrap_or_else(|| {
                    Rect::new(0.0, 0.0, rect.max().x.max(1280.0), rect.max().y.max(800.0))
                });
            let dd_out = desc.render_searchable_dropdown_overlay(node, state, viewport, text_ctx);
            out.overlays.extend(dd_out.overlays);
            out.scroll_areas.extend(dd_out.scroll_areas);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use super::{CascaderDesc, CascaderOption, CascaderState};

    #[test]
    fn searchable_cascader_flattens_matches_and_fills_full_path() {
        let options = vec![CascaderOption::branch(
            "asia",
            "Asia",
            vec![
                CascaderOption::leaf("jp", "Japan"),
                CascaderOption::leaf("cn", "China"),
            ],
        )];
        let desc = CascaderDesc::new(Rect::new(0.0, 0.0, 220.0, 36.0), options, Vec::new())
            .with_searchable(true);
        let mut state = CascaderState {
            open: true,
            ..Default::default()
        };
        state.set_search_query("japan");

        let hits = desc.search_paths(state.search.query());
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].values, vec!["asia", "jp"]);
        assert_eq!(hits[0].display_path, "Asia / Japan");

        state.select_flat_path(&hits[0]);
        assert_eq!(state.path, vec!["asia", "jp"]);
        assert!(!state.open);
        assert!(state.search.query().is_empty());
    }

    #[test]
    fn cascader_overlay_snapshot_uses_stable_value_path_keys_flip_up_and_scroll() {
        let viewport = Rect::new(0.0, 0.0, 640.0, 220.0);
        let options = vec![
            CascaderOption::branch(
                "asia",
                "Asia",
                vec![
                    CascaderOption::leaf("jp", "Japan"),
                    CascaderOption::leaf("cn", "China"),
                    CascaderOption::leaf("kr", "Korea"),
                ],
            ),
            CascaderOption::branch(
                "eu",
                "Europe",
                vec![
                    CascaderOption::leaf("de", "Germany"),
                    CascaderOption::leaf("fr", "France"),
                    CascaderOption::leaf("es", "Spain"),
                    CascaderOption::leaf("it", "Italy"),
                    CascaderOption::leaf("nl", "Netherlands"),
                ],
            ),
        ];
        let desc = CascaderDesc::new(Rect::new(20.0, 175.0, 240.0, 36.0), options, Vec::new())
            .with_searchable(true)
            .with_scroll_offset_y(32.0)
            .with_viewport(viewport);

        let mut state = CascaderState::default();
        assert!(
            desc.overlay_layout_transition_snapshot(0xCA01, &state, viewport)
                .is_none()
        );

        state.open = true;
        let ov = desc
            .overlay_layout_transition_snapshot(0xCA01, &state, viewport)
            .expect("open searchable cascader snapshot");
        assert_eq!(ov.overlay_key, super::cascader_overlay_key(0xCA01));
        assert!(ov.clip_rect.max().y <= desc.rect.origin.y + 1.0);
        assert!((ov.snapshot.scroll_offset.y - 32.0).abs() < 1e-3);
        let key_germany = ov.snapshot.items[3].key;

        state.set_search_query("germany");
        let desc_top = desc.clone().with_scroll_offset_y(0.0);
        let ov_filtered = desc_top
            .overlay_layout_transition_snapshot(0xCA01, &state, viewport)
            .expect("filtered cascader snapshot");
        assert_eq!(ov_filtered.snapshot.items.len(), 1);
        assert_eq!(ov_filtered.snapshot.items[0].key, key_germany);
    }
}
