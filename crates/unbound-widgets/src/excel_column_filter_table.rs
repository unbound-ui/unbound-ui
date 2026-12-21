//! 带列头筛选与三态排序的数据表格（`ExcelColumnFilterTable`）。
//!
//! 对齐 WinUI.TableView `ExcelColumnFilterTable`：在列头提供下拉筛选图标与
//! 升序/降序/无序三态排序标记，搭配斑马纹数据行，在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::search::SearchMatcher;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{curve_stroke, glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};
use crate::ergonomics::{AlignX, AlignY, TextCtx, UiWidget};

/// 表格外框圆角半径（对齐 WinUI `OverlayCornerRadius = 8.0`）。
const PANEL_RADIUS: f32 = 8.0;
/// 筛选触发按钮圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const BUTTON_RADIUS: f32 = 4.0;
/// 行表面与分隔线圆角半径。
const ROW_RADIUS: f32 = 0.0;
/// 表头高度（逻辑像素）。
const HEADER_HEIGHT: f32 = 28.0;
/// 筛选下拉箭头描边线宽（逻辑像素）。
const CHEVRON_STROKE: f32 = 1.25;
/// 表头与单元格字号（逻辑像素）。
const CELL_FONT_SIZE: f32 = 12.0;

/// 表格列筛选与排序描述符。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExcelFilterColumn {
    /// 列标题。
    pub title: String,
    /// 三态排序标记（`-1` 降序，`0` 无序，`1` 升序）。
    pub sort_order: i8,
    /// 该列是否已激活筛选条件。
    pub filtered: bool,
}

impl ExcelFilterColumn {
    /// 创建默认无序、未筛选的列描述符。
    #[must_use]
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            sort_order: 0,
            filtered: false,
        }
    }

    /// 设置三态排序标记（钳制到 `-1..=1`）。
    #[must_use]
    pub fn with_sort_order(mut self, sort_order: i8) -> Self {
        self.sort_order = sort_order.clamp(-1, 1);
        self
    }

    /// 设置列筛选激活状态。
    #[must_use]
    pub fn with_filtered(mut self, filtered: bool) -> Self {
        self.filtered = filtered;
        self
    }
}

/// 带列头筛选的数据表格描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct ExcelColumnFilterTableDesc {
    /// 表格外框矩形。
    pub rect: Rect,
    /// 列头定义列表。
    pub columns: Vec<ExcelFilterColumn>,
    /// 数据行列表（每行包含各列单元格文本）。
    pub rows: Vec<Vec<String>>,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl ExcelColumnFilterTableDesc {
    /// 使用显式稳定行业务键生成多列筛选表格的声明式 FLIP 布局过渡快照。
    #[must_use]
    pub fn layout_transition_snapshot_with_keys(
        &self,
        row_keys: &[u64],
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        let fallback_keys = if row_keys.len() < self.rows.len() {
            crate::layout_transition::stable_layout_row_keys_from_cells(
                "excel_column_filter_table",
                &self.rows,
            )
        } else {
            Vec::new()
        };
        let inner_w = (self.rect.width() - 4.0).max(0.0);
        let row_h = 26.0_f32;
        let header_h = 28.0_f32;
        let mut items = Vec::with_capacity(self.rows.len());
        for (i, _) in self.rows.iter().enumerate() {
            let local_rect = Rect::new(2.0, header_h + i as f32 * row_h, inner_w, row_h);
            let visible = local_rect.origin.y < self.rect.height();
            let key = row_keys
                .get(i)
                .copied()
                .unwrap_or_else(|| fallback_keys[i]);
            items.push(unbound_anim::LayoutItemSnapshot::new(key, local_rect, visible));
        }
        crate::layout_transition::WidgetLayoutTransitionSnapshot {
            viewport_rect: self.rect,
            scroll_offset: Vec2::ZERO,
            axis: unbound_anim::LayoutTransitionAxis::Vertical,
            items,
            suppression: crate::layout_transition::ReorderSuppressionSignal::none(),
        }
    }

    /// 基于稳定单元格内容键生成多列筛选表格的声明式 FLIP 布局过渡快照。
    #[must_use]
    pub fn layout_transition_snapshot(
        &self,
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        self.layout_transition_snapshot_with_keys(&[])
    }

    /// 创建空数据表格描述符。
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            columns: Vec::new(),
            rows: Vec::new(),
            z: 100.0,
        }
    }

    /// 设置列头定义列表。
    #[must_use]
    pub fn with_columns(mut self, columns: Vec<ExcelFilterColumn>) -> Self {
        self.columns = columns;
        self
    }

    /// 设置数据行列表。
    #[must_use]
    pub fn with_rows(mut self, rows: Vec<Vec<String>>) -> Self {
        self.rows = rows;
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（适配 `240x96`，2 列 `["Name", "Status"]` + 2 行数据）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect)
            .with_columns(vec![
                ExcelFilterColumn::new("Name").with_sort_order(1),
                ExcelFilterColumn::new("Status").with_filtered(true),
            ])
            .with_rows(vec![
                vec!["Alpha".to_owned(), "Active".to_owned()],
                vec!["Beta".to_owned(), "Paused".to_owned()],
            ])
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射筛选数据表格图元（不含文本字形塑形）。
#[must_use]
pub fn emit_excel_column_filter_table(
    node: u64,
    desc: &ExcelColumnFilterTableDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_excel_column_filter_table_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射筛选数据表格图元，并通过外部字形塑形回调绘制表头与单元格文本。
#[must_use]
pub fn emit_excel_column_filter_table_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &ExcelColumnFilterTableDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let panel_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::CARD_BG
    };
    let panel_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CARD_BORDER
    };
    let header_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::SURFACE_RAISED
    };
    let divider_color = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::DIVIDER
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let col_count = desc.columns.len();
    let row_count = desc.rows.len();
    let mut primitives = Vec::with_capacity(4 + col_count * 4 + row_count);
    let mut payloads = Vec::with_capacity(col_count * 2);

    primitives.push(outlined(
        desc.rect,
        PANEL_RADIUS,
        panel_bg,
        panel_border,
        1.0,
        0.0,
        base_z,
    ));

    let inner_x = desc.rect.origin.x + 2.0;
    let inner_y = desc.rect.origin.y + 2.0;
    let inner_w = (desc.rect.width() - 4.0).max(0.0);
    let inner_h = (desc.rect.height() - 4.0).max(0.0);
    let header_h = HEADER_HEIGHT.min(inner_h);

    let header_rect = Rect::new(inner_x, inner_y, inner_w, header_h);
    primitives.push(surface(
        header_rect,
        ROW_RADIUS,
        header_bg,
        base_z.saturating_add(1),
    ));

    let sep_rect = Rect::new(inner_x, inner_y + header_h, inner_w, 1.0);
    primitives.push(surface(
        sep_rect,
        ROW_RADIUS,
        divider_color,
        base_z.saturating_add(1),
    ));

    let col_w = if col_count > 0 {
        inner_w / col_count as f32
    } else {
        0.0
    };
    let icon_z = base_z.saturating_add(2);
    let text_z = base_z.saturating_add(3);

    for (idx, col) in desc.columns.iter().enumerate() {
        let cx = inner_x + idx as f32 * col_w;
        let btn_size = 16.0_f32.min(header_h);
        let btn_rect = Rect::new(
            cx + (col_w - btn_size - 4.0).max(0.0),
            inner_y + (header_h - btn_size) * 0.5,
            btn_size,
            btn_size,
        );
        let btn_bg = if disabled {
            Token::CONTROL_DISABLED_BG
        } else if col.filtered {
            Token::PRIMARY_SOFT
        } else if pressed {
            Token::PRESSED
        } else if hovered {
            Token::CONTROL_HOVER
        } else {
            Token::CONTROL_FILL
        };
        let btn_border = if disabled {
            Token::CONTROL_DISABLED_BORDER
        } else if col.filtered {
            Token::PRIMARY
        } else {
            Token::CONTROL_STROKE
        };
        primitives.push(outlined(
            btn_rect,
            BUTTON_RADIUS,
            btn_bg,
            btn_border,
            1.0,
            0.0,
            icon_z,
        ));

        // 恒定发射三态排序指示条（无序时使用 Token::NONE）。
        let sort_color = if col.sort_order == 0 {
            Token::NONE
        } else if disabled {
            Token::TEXT_DISABLED
        } else {
            Token::PRIMARY
        };
        let sort_y = if col.sort_order > 0 {
            inner_y + 3.0
        } else {
            inner_y + (header_h - 5.0).max(0.0)
        };
        let sort_rect = Rect::new(cx + 6.0, sort_y, (col_w * 0.25).clamp(0.0, 20.0), 2.0);
        primitives.push(surface(sort_rect, ROW_RADIUS, sort_color, icon_z));

        // 筛选下拉箭头（`v`）。
        let ax = btn_rect.origin.x + btn_rect.width() * 0.5;
        let ay = btn_rect.origin.y + btn_rect.height() * 0.5;
        let arrow_color = if disabled {
            Token::TEXT_DISABLED
        } else if col.filtered {
            Token::PRIMARY
        } else {
            Token::SUBMENU_ARROW
        };
        curve_stroke(
            [ax - 3.0, ay - 1.5],
            [ax, ay + 2.0],
            CHEVRON_STROKE,
            arrow_color,
            icon_z,
            &mut primitives,
            &mut payloads,
        );
        curve_stroke(
            [ax, ay + 2.0],
            [ax + 3.0, ay - 1.5],
            CHEVRON_STROKE,
            arrow_color,
            icon_z,
            &mut primitives,
            &mut payloads,
        );

        let title_origin = Vec2::new(
            cx + 8.0,
            inner_y + (header_h - CELL_FONT_SIZE).max(0.0) * 0.5,
        );
        let quads = shape(&col.title, title_origin, CELL_FONT_SIZE);
        emit_glyphs(&quads, text_color, text_z, &mut primitives, &mut payloads);
    }

    let body_y = inner_y + header_h + 1.0;
    let body_h = (inner_h - header_h - 1.0).max(0.0);
    let row_h = if row_count > 0 {
        body_h / row_count as f32
    } else {
        0.0
    };

    for (r_idx, row) in desc.rows.iter().enumerate() {
        let ry = body_y + r_idx as f32 * row_h;
        let row_bg = if disabled {
            Token::CONTROL_DISABLED_BG
        } else if state.selected && r_idx == 0 {
            Token::PRIMARY_SOFT
        } else if hovered && r_idx == 0 {
            Token::HOVER
        } else if r_idx % 2 == 1 {
            Token::SURFACE_SUNKEN
        } else {
            Token::CARD_BG
        };
        primitives.push(surface(
            Rect::new(inner_x, ry, inner_w, row_h),
            ROW_RADIUS,
            row_bg,
            base_z.saturating_add(1),
        ));

        for (c_idx, cell) in row.iter().take(col_count).enumerate() {
            let origin = Vec2::new(
                inner_x + c_idx as f32 * col_w + 8.0,
                ry + (row_h - CELL_FONT_SIZE).max(0.0) * 0.5,
            );
            let quads = shape(cell, origin, CELL_FONT_SIZE);
            emit_glyphs(&quads, text_color, text_z, &mut primitives, &mut payloads);
        }
    }

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, PANEL_RADIUS));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(
                Shape::Rounded {
                    radii: [PANEL_RADIUS; 4],
                    corner_n: 2.0,
                },
            )
        }),
        a11y: Some(
            A11yNode::new(Role::Table, "Column filter table", desc.rect)
                .clickable()
                .disabled(disabled),
        ),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

/// 单列去重值过滤结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExcelColumnValueMatch {
    /// 列单元格文本值。
    pub value: String,
    /// 包含该值的所有数据行索引列表。
    pub row_indices: Vec<usize>,
    /// [`SearchMatcher`] 匹配得分（查询为空时为 `0`）。
    pub score: u32,
    /// 高亮字符半开区间 `[start_char, end_char)` 列表。
    pub char_ranges: Vec<(usize, usize)>,
}

/// 使用 [`SearchMatcher`] 对指定列的去重候选值执行过滤与排序。
#[must_use]
pub fn filter_column_values(
    desc: &ExcelColumnFilterTableDesc,
    col_idx: usize,
    query: &str,
    matcher: &SearchMatcher,
) -> Vec<ExcelColumnValueMatch> {
    let mut grouped: Vec<(String, Vec<usize>)> = Vec::new();
    for (row_idx, row) in desc.rows.iter().enumerate() {
        let Some(cell) = row.get(col_idx) else {
            continue;
        };
        if let Some((_, indices)) = grouped.iter_mut().find(|(val, _)| val == cell) {
            indices.push(row_idx);
        } else {
            grouped.push((cell.clone(), vec![row_idx]));
        }
    }

    if query.trim().is_empty() {
        return grouped
            .into_iter()
            .map(|(value, row_indices)| ExcelColumnValueMatch {
                value,
                row_indices,
                score: 0,
                char_ranges: Vec::new(),
            })
            .collect();
    }

    let mut matched: Vec<ExcelColumnValueMatch> = grouped
        .into_iter()
        .filter_map(|(value, row_indices)| {
            matcher.match_text(&value, query).map(|outcome| {
                let char_ranges = outcome
                    .field_matches
                    .first()
                    .map(|fm| fm.char_ranges.clone())
                    .unwrap_or_default();
                ExcelColumnValueMatch {
                    value,
                    row_indices,
                    score: outcome.score,
                    char_ranges,
                }
            })
        })
        .collect();
    matched.sort_by_key(|item| std::cmp::Reverse(item.score));
    matched
}

/// 按指定列的 [`SearchMatcher`] 查询词过滤数据行，返回匹配的行索引列表。
#[must_use]
pub fn filter_rows_by_column_query(
    desc: &ExcelColumnFilterTableDesc,
    col_idx: usize,
    query: &str,
    matcher: &SearchMatcher,
) -> Vec<usize> {
    if query.trim().is_empty() {
        return (0..desc.rows.len()).collect();
    }
    desc.rows
        .iter()
        .enumerate()
        .filter_map(|(row_idx, row)| {
            let cell = row.get(col_idx)?;
            matcher.match_text(cell, query).map(|_| row_idx)
        })
        .collect()
}

impl UiWidget for ExcelColumnFilterTableDesc {
    type State = ();

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::VirtualCollection { kind: unbound_input::VirtualCollectionKind::List };

    const SKELETON_CONTRACT: crate::skeleton::SkeletonContract =
        crate::skeleton::SkeletonContract::Structured;

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(280.0), self.rect.height().max(120.0))
    }

    fn layout_transition_snapshot(
        &self,
        rect: Rect,
        _state: &Self::State,
    ) -> Option<crate::layout_transition::WidgetLayoutTransitionSnapshot> {
        let mut desc = self.clone();
        desc.rect = rect;
        Some(desc.layout_transition_snapshot())
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        crate::excel_column_filter_table::emit_excel_column_filter_table_with_shaper(
            node,
            &desc,
            control,
            |text, pos, size| {
                text_ctx.shape_line(
                    text,
                    Rect::new(pos.x, pos.y, rect.width().max(120.0), size + 4.0),
                    size,
                    400,
                    AlignX::Left,
                    AlignY::Top,
                )
            },
        )
    }
}

impl crate::skeleton::SkeletonDerivable for ExcelColumnFilterTableDesc {
    fn derive_skeleton(
        &self,
        viewport: crate::skeleton::SkeletonViewport,
    ) -> crate::skeleton::SkeletonPreset {
        let col_count = self.columns.len();
        let col_width = if col_count > 0 && viewport.width.is_finite() && viewport.width > 0.0 {
            (viewport.width / col_count as f32).max(1.0)
        } else {
            120.0
        };
        let columns = (0..col_count)
            .map(|idx| {
                let hint = if idx == 0 {
                    crate::skeleton::ColumnSkeletonHint::IconAndLabel
                } else {
                    crate::skeleton::ColumnSkeletonHint::TextLeft
                };
                crate::skeleton::SkeletonColumnSpec::new(col_width, hint)
            })
            .collect();
        let row_height = viewport
            .row_height_override
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(26.0);
        crate::skeleton::SkeletonPreset::Table {
            columns,
            header_height: HEADER_HEIGHT,
            row_height,
            leading_checkbox_width: 0.0,
            show_header: viewport.show_header.unwrap_or(true),
            gap: 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::excel_column_filter_table::{
        emit_excel_column_filter_table, ExcelColumnFilterTableDesc,
    };
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_has_two_columns_and_two_rows() {
        let desc = ExcelColumnFilterTableDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 96.0));
        assert_eq!(desc.columns.len(), 2);
        assert_eq!(desc.columns[0].title, "Name");
        assert_eq!(desc.columns[1].title, "Status");
        assert_eq!(desc.rows.len(), 2);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = ExcelColumnFilterTableDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 96.0));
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
                        counts.push(
                            emit_excel_column_filter_table(1, &desc, state)
                                .primitives
                                .len(),
                        );
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }

    #[test]
    fn column_value_filter_groups_duplicates_and_matches() {
        use unbound_text::search::SearchMatcher;

        use crate::excel_column_filter_table::{
            filter_column_values, filter_rows_by_column_query, ExcelFilterColumn,
        };

        let desc = ExcelColumnFilterTableDesc::new(Rect::new(0.0, 0.0, 240.0, 120.0))
            .with_columns(vec![
                ExcelFilterColumn::new("Name"),
                ExcelFilterColumn::new("Status"),
            ])
            .with_rows(vec![
                vec!["Alpha".into(), "Active".into()],
                vec!["Beta".into(), "Paused".into()],
                vec!["Gamma".into(), "Active".into()],
            ]);
        let matcher = SearchMatcher::new();
        let values = filter_column_values(&desc, 1, "act", &matcher);
        assert_eq!(values.len(), 1);
        assert_eq!(values[0].value, "Active");
        assert_eq!(values[0].row_indices, vec![0, 2]);

        let rows = filter_rows_by_column_query(&desc, 1, "pau", &matcher);
        assert_eq!(rows, vec![1]);
    }
}
