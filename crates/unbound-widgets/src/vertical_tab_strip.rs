//! 窗口级 Edge 风格垂直标签栏控件：顶部紧凑标签操作与折叠/图钉矢量按钮、
//! 顶部 4–5 列固定图标网格 + 1px 分割线、透明未激活行 + 悬停渐显关闭钮、
//! 双态新建标签页按钮（未溢出紧跟末标签且带 `Ctrl+T` 提示 / 溢出吸底固定）、
//! 右边缘拖拽调宽（`160..=360dp`）以及 `48dp` 窄图标条 `120ms`/`200ms` 防抖亚克力悬停展开与弹窗锁定
//! （ADR-0060 / ADR-0069 / ADR-0070 / Spec #1143）。

use accesskit::Role;
use unbound_a11y::{A11yAction, A11yNode};
use unbound_gpu::data::{
    BlendMode, GpuPayload, GpuPrimitiveInstance, PrimFlags, PrimType, SubElement, pack_rgba8,
};
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};
use unbound_input::{
    CursorKind, FocusId, FocusNode, FocusScope, HitRegion, RovingOrientation, RovingPolicy,
    ScopeId, TabNavigationMode,
};
use unbound_math::{Color, Rect, Vec2, clamp_safe, f16};
use unbound_text::SpanColor;
use unbound_theme::Token;

use crate::button::{BUTTON_LAYER, ButtonVariant};
use crate::icon_renderer::IconDrawCommand;
use crate::primitive::{
    curve_stroke, glyphs_colored, glyphs_with_opacity, instance, outlined, surface,
};
use crate::scroll::{PersistKey, ScrollPersistence, ScrollableArea};
use crate::shell::{WidgetIcon, icon_badge_rect, push_widget_icon_command_with_opacity};
use crate::shell::{icon_motion_action, icon_motion_m1_dense};
use crate::splitter_bar::{
    SPLIT_HANDLE, SplitGripStyle, SplitterBarDesc, SplitterBarState, SplitterBarTokens,
    SplitterLineAlign, emit_splitter_bar,
};
use crate::surface_chrome::{OverlayElevationTier, SurfaceChrome};
use crate::tab_strip_actions::{
    TAB_STRIP_ACTION_BUTTON_HEIGHT, TAB_STRIP_ACTION_BUTTON_WIDTH, TAB_STRIP_ACTION_DIVIDER_GAP,
    TAB_STRIP_ACTION_DIVIDER_H, TAB_STRIP_ACTION_DIVIDER_W, TAB_STRIP_ACTION_GAP,
    TAB_STRIP_ACTION_RADIUS, TabStripAction, TabStripActionButtonSpec,
    emit_tab_strip_action_button, emit_tab_strip_divider,
};
use crate::tabs::{TAB_CLOSE_HIT_SIZE, TAB_SHELL_CORNER_RADIUS};
use crate::workspace_chrome::{
    ColorGroupHeaderLayout, WorkspaceGroupMergePreview, WorkspaceTabVisualItem, WorkspaceZLayer,
    workspace_color_group_add_node, workspace_color_group_contrast_fg,
    workspace_color_group_edit_node, workspace_color_group_header_node,
    workspace_tab_add_dropdown_node, workspace_tab_add_node, workspace_tab_card_node,
    workspace_tab_close_node,
};
use crate::{
    AlignX, AlignY, ControlState, FocusVisualSpec, OverlaySurface, PointerPhase, TextCtx, UiWidget,
    WidgetInputEvent, WidgetOutput, WidgetReduceCtx, WidgetReduceOutcome,
};
use unbound_anim::{EnterDelayToken, IconMotionOverride};

/// 垂直标签栏默认展开宽度（单位：dp）。
pub const VERTICAL_STRIP_DEFAULT_WIDTH: f32 = 240.0;

/// 垂直标签栏最小展开宽度（单位：dp）。
pub const VERTICAL_STRIP_MIN_WIDTH: f32 = 160.0;

/// 垂直标签栏最大展开宽度（单位：dp）。
pub const VERTICAL_STRIP_MAX_WIDTH: f32 = 360.0;

/// 垂直标签栏折叠态窄图标条宽度（单位：dp）。
pub const VERTICAL_STRIP_COLLAPSED_WIDTH: f32 = 48.0;

/// 垂直标签栏顶部工具按钮槽位高度（单位：dp）。
pub const VERTICAL_STRIP_HEADER_HEIGHT: f32 = 36.0;

/// 垂直标签栏普通标签单行高度（单位：dp）。
pub const VERTICAL_TAB_ROW_HEIGHT: f32 = 34.0;

/// 垂直标签栏行间距（单位：dp）。
pub const VERTICAL_TAB_ROW_GAP: f32 = 2.0;

/// 垂直标签栏顶部固定图标网格标准方块尺寸（单位：dp）。
pub const VERTICAL_PINNED_TILE_SIZE: f32 = 36.0;

/// 垂直标签栏顶部固定图标网格窄宽紧凑方块尺寸（单位：dp）。
pub const VERTICAL_PINNED_TILE_COMPACT_SIZE: f32 = 32.0;

/// 垂直标签栏顶部固定图标网格间距（单位：dp）。
pub const VERTICAL_PINNED_TILE_GAP: f32 = 4.0;

/// 垂直标签栏色彩组标题头高度（单位：dp）。
pub const VERTICAL_COLOR_GROUP_HEADER_HEIGHT: f32 = 28.0;

/// 垂直标签栏色彩组左侧色条宽度（单位：dp）。
pub const VERTICAL_COLOR_GROUP_BAR_WIDTH: f32 = 3.0;

/// 垂直标签栏色彩组右侧快捷操作图标按钮尺寸（单位：dp）。
pub const VERTICAL_COLOR_GROUP_ACTION_SIZE: f32 = 22.0;

/// 垂直标签栏 `1px` 分割线高度（单位：dp）。
pub const VERTICAL_STRIP_DIVIDER_HEIGHT: f32 = 1.0;

/// 折叠态悬停浮层应用内亚克力模糊半径（ADR-0069）。
pub const VERTICAL_STRIP_FLYOUT_BLUR: f32 = 16.0;

/// 折叠窄条指针进入后触发展开亚克力浮层的防抖延迟（毫秒）。
pub const VERTICAL_STRIP_HOVER_OPEN_DELAY_MS: f32 = 120.0;

/// 指针离开悬停亚克力浮层后触发收起的防抖延迟（毫秒）。
pub const VERTICAL_STRIP_HOVER_CLOSE_DELAY_MS: f32 = 200.0;

/// 垂直标签栏右边缘调宽手柄的确定性节点键。
#[must_use]
pub const fn vertical_tab_resize_edge_node(group_key: u64) -> u64 {
    group_key ^ 0x5654_5253_0000_0071u64
}

/// 垂直标签栏固定/折叠切换按钮的确定性节点键。
#[must_use]
pub const fn vertical_tab_pin_toggle_node(group_key: u64) -> u64 {
    group_key ^ 0x5654_5049_0000_0072u64
}

/// 垂直标签栏顶部综合 Tab 管理器下拉入口按钮的确定性节点键。
#[must_use]
pub const fn vertical_tab_list_node(group_key: u64) -> u64 {
    group_key ^ 0x5654_544C_0000_0076u64
}

/// 垂直标签栏持久化可滚动区域（`ScrollableArea`）的确定性节点键。
#[must_use]
pub const fn vertical_tab_scroll_area_node(group_key: u64) -> u64 {
    group_key ^ 0x5654_5343_0000_0074u64
}

/// 垂直标签栏悬停展开亚克力浮层（`OverlaySurface`）的确定性节点键。
#[must_use]
pub const fn vertical_tab_flyout_overlay_node(group_key: u64) -> u64 {
    group_key ^ 0x5654_464C_0000_0075u64
}

/// 派生垂直标签栏顶部自定义操作按钮（[`TabStripAction::IconButton`]）的确定性节点键。
#[must_use]
pub const fn vertical_tab_header_action_node(group_key: u64, action_id: u64) -> u64 {
    group_key ^ 0x5654_4142_4800_0000u64 ^ action_id.wrapping_mul(0x9E37_79B9_7F4A_7C15u64) ^ 6
}

/// 派生垂直标签栏底部自定义操作按钮（[`TabStripAction::IconButton`]）的确定性节点键。
#[must_use]
pub const fn vertical_tab_footer_action_node(group_key: u64, action_id: u64) -> u64 {
    group_key ^ 0x5654_4142_4600_0000u64 ^ action_id.wrapping_mul(0x9E37_79B9_7F4A_7C15u64) ^ 7
}

/// 折叠态 `48dp` 窄图标条的 `120ms` 展开 / `200ms` 收起防抖与弹窗锁定状态机。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VerticalTabStripHoverState {
    /// 亚克力浮层当前是否处于展开态。
    pub flyout_open: bool,
    /// 指针进入后累计等待展开的毫秒数。
    pub pending_open_ms: f32,
    /// 指针离开后累计等待收起的毫秒数。
    pub pending_close_ms: f32,
    /// 当前是否被右键菜单、色彩组编辑气泡或拖拽会话强制锁定展开态。
    pub locked_by_overlay: bool,
}

impl VerticalTabStripHoverState {
    /// 构造默认关闭态的悬停展开控制器。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            flyout_open: false,
            pending_open_ms: 0.0,
            pending_close_ms: 0.0,
            locked_by_overlay: false,
        }
    }

    /// 推进一帧悬停防抖状态机；若 `flyout_open` 发生变化则返回 `true`。
    ///
    /// - 当 `locked_by_overlay == true` 时（右键菜单、编辑气泡或拖拽打开），若已展开则强制锁定绝不塌陷；
    /// - 指针进入且未展开：累计达 `120ms` 展开；
    /// - 指针离开且已展开且未锁定：累计达 `200ms` 收起。
    pub fn advance(&mut self, dt_ms: f32, pointer_inside: bool, locked_by_overlay: bool) -> bool {
        let dt = dt_ms.max(0.0);
        let prev = self.flyout_open;
        self.locked_by_overlay = locked_by_overlay;

        if locked_by_overlay {
            self.pending_close_ms = 0.0;
            if pointer_inside && !self.flyout_open {
                self.pending_open_ms += dt;
                if self.pending_open_ms >= VERTICAL_STRIP_HOVER_OPEN_DELAY_MS {
                    self.flyout_open = true;
                    self.pending_open_ms = 0.0;
                }
            } else {
                self.pending_open_ms = 0.0;
            }
            return self.flyout_open != prev;
        }

        if pointer_inside {
            self.pending_close_ms = 0.0;
            if !self.flyout_open {
                self.pending_open_ms += dt;
                if self.pending_open_ms >= VERTICAL_STRIP_HOVER_OPEN_DELAY_MS {
                    self.flyout_open = true;
                    self.pending_open_ms = 0.0;
                }
            }
        } else {
            self.pending_open_ms = 0.0;
            if self.flyout_open {
                self.pending_close_ms += dt;
                if self.pending_close_ms >= VERTICAL_STRIP_HOVER_CLOSE_DELAY_MS {
                    self.flyout_open = false;
                    self.pending_close_ms = 0.0;
                }
            }
        }
        self.flyout_open != prev
    }

    /// 立即强制展开亚克力浮层并清零防抖计时。
    pub fn force_open(&mut self) {
        self.flyout_open = true;
        self.pending_open_ms = 0.0;
        self.pending_close_ms = 0.0;
    }

    /// 立即强制收起亚克力浮层并清零防抖计时。
    pub fn force_close(&mut self) {
        self.flyout_open = false;
        self.pending_open_ms = 0.0;
        self.pending_close_ms = 0.0;
        self.locked_by_overlay = false;
    }

    /// 判定折叠态悬停亚克力浮层是否已完成 `120ms` 展开并处于稳态（可用于上层抑制展开或收起过渡期冲突弹卡）。
    #[must_use]
    pub const fn is_expand_steady(&self) -> bool {
        self.flyout_open && self.pending_close_ms <= 0.0
    }
}

/// 垂直标签栏单个色彩组标题行的紧凑药丸与右侧快捷图标布局。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VerticalColorGroupHeaderControls {
    /// 对应 `unbound_workspace::ColorGroupId` 的原始数值键。
    pub color_group_id: u64,
    /// 左侧紧凑彩色圆角药丸矩形（含折叠箭头与组名）。
    pub pill_rect: Rect,
    /// 右侧组内新建标签 (`+`) 图标按钮矩形（仅展开态可见）。
    pub add_button_rect: Option<Rect>,
    /// 右侧编辑分组 (`✎`) 图标按钮矩形（仅展开态可见）。
    pub edit_button_rect: Option<Rect>,
}

/// 垂直标签栏几何布局计算结果。
#[derive(Clone, Debug, PartialEq)]
pub struct VerticalTabStripLayout {
    /// 垂直标签栏整体包围盒。
    pub bounds: Rect,
    /// 是否处于折叠窄图标条模式（`48dp`）。
    pub collapsed_mode: bool,
    /// 顶部固定图标网格列数（展开态 `4..=5`，折叠态 `1`）。
    pub pinned_columns: usize,
    /// 顶部工具按钮行区域矩形。
    pub top_slot_rect: Option<Rect>,
    /// 综合 Tab 管理器下拉入口按钮矩形（展开态位于顶槽左侧与图钉对称，48dp 折叠态位于顶部居中）。
    pub tab_list_button_rect: Option<Rect>,
    /// 右上角固定/折叠切换矢量按钮矩形。
    pub pin_toggle_button_rect: Option<Rect>,
    /// 顶部固定标签图标网格矩形。
    pub pinned_grid_rect: Rect,
    /// 固定标签网格下方的 `1px` 水平分割线矩形（有固定标签时存在）。
    pub pinned_divider_rect: Option<Rect>,
    /// 下方普通标签与色彩组可滚动视口矩形。
    pub scroll_viewport_rect: Rect,
    /// 滚动区内容总高度（含全部展开标签与色彩组头）。
    pub total_scroll_content_height: f32,
    /// 最大可纵向滚动偏移。
    pub max_scroll_y: f32,
    /// 钳制后的实际纵向滚动偏移。
    pub scroll_y: f32,
    /// 与 `items` 等长的卡片矩形列表（折叠隐藏的色彩组成员尺寸为 `0`）。
    pub tab_rects: Vec<Rect>,
    /// 与 `items` 等长的独立 `×` 关闭钮矩形列表。
    pub close_rects: Vec<Option<Rect>>,
    /// 所有标签色彩组标题头布局列表。
    pub color_group_headers: Vec<ColorGroupHeaderLayout>,
    /// 与 `color_group_headers` 等长的紧凑药丸与右侧 `+` / `✎` 按钮布局。
    pub color_group_controls: Vec<VerticalColorGroupHeaderControls>,
    /// 展开态色彩组左侧纵向 `3px` 色条列表 `(rect, rgba)`。
    pub color_group_bars: Vec<(Rect, [u8; 4])>,
    /// 折叠态 `48dp` 窄条保留的组色点/短色条指示列表 `(rect, rgba)`。
    pub collapsed_group_dots: Vec<(Rect, [u8; 4])>,
    /// `+ New Tab` 上方的 `1px` 水平分割线矩形（双态定位）。
    pub add_divider_rect: Option<Rect>,
    /// `+ New Tab` 新建标签按钮矩形（未溢出紧跟末标签，溢出时吸底固定）。
    pub add_button_rect: Option<Rect>,
    /// `+ | v` 下拉菜单按钮矩形（展开态与悬停浮层位于 `+ New Tab` 行右侧，48dp 折叠态叠放于 `+` 正下方）。
    pub add_dropdown_button_rect: Option<Rect>,
    /// `+ New Tab` 当前是否处于溢出吸底固定态。
    pub add_button_sticky: bool,
    /// 右边缘 `SPLIT_HANDLE`（`8dp`）调宽分割条热区矩形（仅非折叠展开态存在）。
    pub resize_edge_rect: Option<Rect>,
}

impl VerticalTabStripLayout {
    /// 计算给定边界、标签列表与滚动偏移下的垂直标签栏精确几何布局。
    #[must_use]
    #[expect(clippy::too_many_arguments)]
    pub fn compute(
        bounds: Rect,
        items: &[WorkspaceTabVisualItem],
        scroll_y: f32,
        allow_add: bool,
        add_dropdown: bool,
        collapsed_mode: bool,
        show_top_slot: bool,
        show_pin_toggle: bool,
        show_tab_list_button: bool,
    ) -> Self {
        let count = items.len();
        let pad_x = if collapsed_mode { 6.0 } else { 8.0 };
        let inner_w = (bounds.size.x - pad_x * 2.0).max(24.0);
        let mut cursor_y = bounds.origin.y + 6.0;

        let (top_slot_rect, tab_list_button_rect, pin_toggle_button_rect) = if collapsed_mode {
            if show_tab_list_button {
                let btn_size = 28.0_f32.min(inner_w);
                let btn_x = bounds.origin.x + (bounds.size.x - btn_size) * 0.5;
                let list_r = Rect::new(btn_x, cursor_y, btn_size, btn_size);
                cursor_y += btn_size + 6.0;
                (None, Some(list_r), None)
            } else {
                (None, None, None)
            }
        } else if show_top_slot || show_tab_list_button || show_pin_toggle {
            let slot_r = Rect::new(
                bounds.origin.x + pad_x,
                cursor_y,
                inner_w,
                VERTICAL_STRIP_HEADER_HEIGHT - 6.0,
            );
            let btn_size = 28.0_f32.min(inner_w);
            let btn_y = slot_r.origin.y + (slot_r.size.y - btn_size) * 0.5;
            let list_r = if show_tab_list_button {
                Some(Rect::new(slot_r.origin.x, btn_y, btn_size, btn_size))
            } else {
                None
            };
            let pin_r = if show_pin_toggle {
                Some(Rect::new(
                    slot_r.max().x - btn_size,
                    btn_y,
                    btn_size,
                    btn_size,
                ))
            } else {
                None
            };
            cursor_y = slot_r.max().y + 6.0;
            (Some(slot_r), list_r, pin_r)
        } else {
            (None, None, None)
        };

        let mut tab_rects = vec![Rect::ZERO; count];
        let mut close_rects = vec![None; count];

        // 1. 顶部固定标签网格（展开态每行 4–5 个，折叠态收为单列图标），下方增设 1px 分割线。
        let pinned_indices: Vec<usize> = items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| item.pinned.then_some(i))
            .collect();
        let tile_size = if collapsed_mode {
            34.0
        } else if bounds.size.x < 200.0 {
            VERTICAL_PINNED_TILE_COMPACT_SIZE
        } else {
            VERTICAL_PINNED_TILE_SIZE
        };
        let pinned_columns = if collapsed_mode {
            1
        } else {
            let raw_cols = ((inner_w + VERTICAL_PINNED_TILE_GAP)
                / (tile_size + VERTICAL_PINNED_TILE_GAP))
                .floor() as usize;
            raw_cols.clamp(4, 5)
        };

        let pinned_start_y = cursor_y;
        let mut pinned_divider_rect = None;
        if !pinned_indices.is_empty() {
            let cols = pinned_columns.max(1);
            let cell_w = if collapsed_mode {
                inner_w
            } else {
                ((inner_w - VERTICAL_PINNED_TILE_GAP * (cols.saturating_sub(1) as f32))
                    / cols as f32)
                    .max(24.0)
            };
            for (p_idx, &item_idx) in pinned_indices.iter().enumerate() {
                let row = p_idx / cols;
                let col = p_idx % cols;
                let x = bounds.origin.x + pad_x + col as f32 * (cell_w + VERTICAL_PINNED_TILE_GAP);
                let y = pinned_start_y + row as f32 * (tile_size + VERTICAL_PINNED_TILE_GAP);
                tab_rects[item_idx] = Rect::new(x, y, cell_w, tile_size);
            }
            let rows = pinned_indices.len().div_ceil(cols);
            let grid_bottom = pinned_start_y
                + rows as f32 * tile_size
                + rows.saturating_sub(1) as f32 * VERTICAL_PINNED_TILE_GAP;
            let div_y = grid_bottom + 6.0;
            pinned_divider_rect = Some(Rect::new(
                bounds.origin.x + pad_x,
                div_y,
                inner_w,
                VERTICAL_STRIP_DIVIDER_HEIGHT,
            ));
            cursor_y = div_y + VERTICAL_STRIP_DIVIDER_HEIGHT + 6.0;
        }
        let pinned_grid_rect = Rect::new(
            bounds.origin.x + pad_x,
            pinned_start_y,
            inner_w,
            (cursor_y - pinned_start_y).max(0.0),
        );

        // 2. 预扫描下方普通标签与色彩组总高度，用于判定双态 `+ New Tab` 是紧跟末标签还是吸底固定。
        let scroll_viewport_y = cursor_y;
        let mut content_h = 0.0_f32;
        let mut scan_idx = 0;
        while scan_idx < count {
            let item = &items[scan_idx];
            if item.pinned {
                scan_idx += 1;
                continue;
            }
            if let Some(tag) = item.color_group.as_ref() {
                let cg_id = tag.color_group_id;
                let mut end = scan_idx + 1;
                while end < count {
                    let next = &items[end];
                    if !next.pinned
                        && next
                            .color_group
                            .as_ref()
                            .is_some_and(|t| t.color_group_id == cg_id)
                    {
                        end += 1;
                    } else {
                        break;
                    }
                }
                content_h += VERTICAL_COLOR_GROUP_HEADER_HEIGHT + VERTICAL_TAB_ROW_GAP;
                if !tag.collapsed {
                    let members = end - scan_idx;
                    content_h += members as f32 * (VERTICAL_TAB_ROW_HEIGHT + VERTICAL_TAB_ROW_GAP);
                }
                scan_idx = end;
            } else {
                content_h += VERTICAL_TAB_ROW_HEIGHT + VERTICAL_TAB_ROW_GAP;
                scan_idx += 1;
            }
        }

        let show_add_dropdown = allow_add && add_dropdown;
        let collapsed_dropdown_extra_h = if show_add_dropdown && collapsed_mode {
            4.0 + TAB_STRIP_ACTION_BUTTON_HEIGHT
        } else {
            0.0
        };
        let add_section_h = if allow_add {
            4.0 + VERTICAL_STRIP_DIVIDER_HEIGHT
                + 4.0
                + VERTICAL_TAB_ROW_HEIGHT
                + collapsed_dropdown_extra_h
                + 6.0
        } else {
            6.0
        };
        let avail_total_h = (bounds.max().y - scroll_viewport_y - 6.0).max(0.0);
        let add_button_sticky = allow_add && (content_h + add_section_h > avail_total_h + 0.5);
        let scroll_viewport_h = if add_button_sticky {
            (bounds.max().y - scroll_viewport_y - add_section_h).max(0.0)
        } else {
            avail_total_h
        };
        let scroll_viewport_rect = Rect::new(
            bounds.origin.x,
            scroll_viewport_y,
            bounds.size.x,
            scroll_viewport_h,
        );

        let max_scroll_y = (content_h - scroll_viewport_h).max(0.0);
        let clamped_scroll_y = scroll_y.clamp(0.0, max_scroll_y);

        // 3. 按钳制后的 scroll_y 排布普通标签、色彩组紧凑药丸头、右侧 `+`/`✎` 钮与左 `3px` 色条。
        let mut color_group_headers = Vec::new();
        let mut color_group_controls = Vec::new();
        let mut color_group_bars = Vec::new();
        let mut collapsed_group_dots = Vec::new();
        let mut flow_y = scroll_viewport_y - clamped_scroll_y;
        let mut idx = 0;
        while idx < count {
            let item = &items[idx];
            if item.pinned {
                idx += 1;
                continue;
            }
            if let Some(tag) = item.color_group.as_ref() {
                let cg_id = tag.color_group_id;
                let mut end = idx + 1;
                let mut contains_active = item.active;
                while end < count {
                    let next = &items[end];
                    if !next.pinned
                        && next
                            .color_group
                            .as_ref()
                            .is_some_and(|t| t.color_group_id == cg_id)
                    {
                        contains_active |= next.active;
                        end += 1;
                    } else {
                        break;
                    }
                }
                let header_raw = Rect::new(
                    bounds.origin.x + pad_x,
                    flow_y,
                    inner_w,
                    VERTICAL_COLOR_GROUP_HEADER_HEIGHT,
                );
                let header_clipped = clip_rect_vertical(header_raw, scroll_viewport_rect);
                color_group_headers.push(ColorGroupHeaderLayout {
                    color_group_id: cg_id,
                    title: tag.title.clone(),
                    rgba: tag.rgba,
                    collapsed: tag.collapsed,
                    contains_active,
                    member_count: end - idx,
                    first_item_index: idx,
                    rect: header_clipped,
                });

                // 计算紧凑药丸宽度与右侧 `+` / `✎` 图标按钮矩形。
                let mut pill_raw_bottom_y = header_raw.max().y;
                let (pill_rect, add_btn, edit_btn) = if header_clipped.size.y > 4.0 {
                    if collapsed_mode {
                        let dot_r = Rect::new(
                            header_clipped.origin.x + (header_clipped.size.x - 16.0).max(0.0) * 0.5,
                            header_clipped.origin.y + (header_clipped.size.y - 16.0).max(0.0) * 0.5,
                            16.0_f32.min(header_clipped.size.x),
                            16.0_f32.min(header_clipped.size.y),
                        );
                        collapsed_group_dots.push((dot_r, tag.rgba));
                        (dot_r, None, None)
                    } else {
                        let act_sz = VERTICAL_COLOR_GROUP_ACTION_SIZE.min(header_raw.size.y - 2.0);
                        let act_y = header_raw.origin.y + (header_raw.size.y - act_sz) * 0.5;
                        let edit_r = clip_rect_vertical(
                            Rect::new(header_raw.max().x - act_sz, act_y, act_sz, act_sz),
                            scroll_viewport_rect,
                        );
                        let add_r = clip_rect_vertical(
                            Rect::new(
                                header_raw.max().x - act_sz * 2.0 - 4.0,
                                act_y,
                                act_sz,
                                act_sz,
                            ),
                            scroll_viewport_rect,
                        );
                        let max_pill_w = (inner_w - act_sz * 2.0 - 12.0).max(36.0);
                        let display_len = if tag.title.trim().is_empty() {
                            format!("{}", end - idx).chars().count()
                        } else {
                            tag.title.trim().chars().count()
                        };
                        let pill_w =
                            clamp_safe((display_len as f32) * 7.2 + 30.0, 40.0, max_pill_w);
                        let pill_h = 22.0_f32.min(header_raw.size.y);
                        let pill_y = header_raw.origin.y + (header_raw.size.y - pill_h) * 0.5;
                        pill_raw_bottom_y = pill_y + pill_h;
                        let pill_r = clip_rect_vertical(
                            Rect::new(header_raw.origin.x, pill_y, pill_w, pill_h),
                            scroll_viewport_rect,
                        );
                        (
                            pill_r,
                            (add_r.size.y > 4.0).then_some(add_r),
                            (edit_r.size.y > 4.0).then_some(edit_r),
                        )
                    }
                } else {
                    (Rect::ZERO, None, None)
                };
                color_group_controls.push(VerticalColorGroupHeaderControls {
                    color_group_id: cg_id,
                    pill_rect,
                    add_button_rect: add_btn,
                    edit_button_rect: edit_btn,
                });

                flow_y += VERTICAL_COLOR_GROUP_HEADER_HEIGHT + VERTICAL_TAB_ROW_GAP;

                if !tag.collapsed {
                    let bar_start_y = flow_y;
                    let member_x_indent = if collapsed_mode {
                        5.0
                    } else {
                        VERTICAL_COLOR_GROUP_BAR_WIDTH + 6.0
                    };
                    for m_idx in idx..end {
                        let row_raw = Rect::new(
                            bounds.origin.x + pad_x + member_x_indent,
                            flow_y,
                            (inner_w - member_x_indent).max(16.0),
                            VERTICAL_TAB_ROW_HEIGHT,
                        );
                        let clipped = clip_rect_vertical(row_raw, scroll_viewport_rect);
                        tab_rects[m_idx] = clipped;
                        if !collapsed_mode && items[m_idx].closable && clipped.size.y > 4.0 {
                            close_rects[m_idx] = Some(compute_close_rect(row_raw, clipped));
                        }
                        flow_y += VERTICAL_TAB_ROW_HEIGHT + VERTICAL_TAB_ROW_GAP;
                    }
                    let bar_end_y = (flow_y - VERTICAL_TAB_ROW_GAP).max(bar_start_y);
                    // 竖条顶端上延至组头药丸底边内 3px（绘制于药丸 z+2 下层），彻底消除白底断开间隙。
                    let bar_top_y = (pill_raw_bottom_y - 3.0).max(bounds.origin.y);
                    let bar_raw = Rect::new(
                        bounds.origin.x + pad_x,
                        bar_top_y,
                        VERTICAL_COLOR_GROUP_BAR_WIDTH,
                        bar_end_y - bar_top_y,
                    );
                    let bar_clipped = clip_rect_vertical(bar_raw, scroll_viewport_rect);
                    if bar_clipped.size.y > 0.0 {
                        color_group_bars.push((bar_clipped, tag.rgba));
                    }
                }
                idx = end;
            } else {
                let row_raw = Rect::new(
                    bounds.origin.x + pad_x,
                    flow_y,
                    inner_w,
                    VERTICAL_TAB_ROW_HEIGHT,
                );
                let clipped = clip_rect_vertical(row_raw, scroll_viewport_rect);
                tab_rects[idx] = clipped;
                if !collapsed_mode && item.closable && clipped.size.y > 4.0 {
                    close_rects[idx] = Some(compute_close_rect(row_raw, clipped));
                }
                flow_y += VERTICAL_TAB_ROW_HEIGHT + VERTICAL_TAB_ROW_GAP;
                idx += 1;
            }
        }

        // 4. 双态 `+ New Tab` 按钮、`+ | v` 下拉钮与上方 `1px` 分割线：未溢出紧跟末标签，溢出时吸底固定。
        let (add_divider_rect, add_button_rect, add_dropdown_button_rect) = if allow_add {
            let div_y = if add_button_sticky {
                scroll_viewport_rect.max().y + 2.0
            } else {
                flow_y + 4.0
            };
            let btn_y = div_y + VERTICAL_STRIP_DIVIDER_HEIGHT + 4.0;
            let div_rect = Rect::new(
                bounds.origin.x + pad_x,
                div_y,
                inner_w,
                VERTICAL_STRIP_DIVIDER_HEIGHT,
            );
            if show_add_dropdown {
                if collapsed_mode {
                    let add_rect = Rect::new(
                        bounds.origin.x + pad_x,
                        btn_y,
                        inner_w,
                        VERTICAL_TAB_ROW_HEIGHT,
                    );
                    let drop_w = TAB_STRIP_ACTION_BUTTON_WIDTH.min(inner_w);
                    let drop_h = TAB_STRIP_ACTION_BUTTON_HEIGHT;
                    let drop_x = bounds.origin.x + pad_x + (inner_w - drop_w) * 0.5;
                    let drop_y = btn_y + VERTICAL_TAB_ROW_HEIGHT + 4.0;
                    let drop_rect = Rect::new(drop_x, drop_y, drop_w, drop_h);
                    (Some(div_rect), Some(add_rect), Some(drop_rect))
                } else {
                    let divider_span =
                        TAB_STRIP_ACTION_DIVIDER_GAP * 2.0 + TAB_STRIP_ACTION_DIVIDER_W;
                    let drop_w = TAB_STRIP_ACTION_BUTTON_WIDTH;
                    let drop_h = TAB_STRIP_ACTION_BUTTON_HEIGHT.min(VERTICAL_TAB_ROW_HEIGHT);
                    if inner_w > divider_span + drop_w + 56.0 {
                        let drop_x = bounds.origin.x + pad_x + inner_w - drop_w;
                        let drop_y = btn_y + (VERTICAL_TAB_ROW_HEIGHT - drop_h) * 0.5;
                        let add_w = (drop_x - divider_span - (bounds.origin.x + pad_x)).max(24.0);
                        let add_rect = Rect::new(
                            bounds.origin.x + pad_x,
                            btn_y,
                            add_w,
                            VERTICAL_TAB_ROW_HEIGHT,
                        );
                        let drop_rect = Rect::new(drop_x, drop_y, drop_w, drop_h);
                        (Some(div_rect), Some(add_rect), Some(drop_rect))
                    } else {
                        let add_rect = Rect::new(
                            bounds.origin.x + pad_x,
                            btn_y,
                            inner_w,
                            VERTICAL_TAB_ROW_HEIGHT,
                        );
                        (Some(div_rect), Some(add_rect), None)
                    }
                }
            } else {
                let add_rect = Rect::new(
                    bounds.origin.x + pad_x,
                    btn_y,
                    inner_w,
                    VERTICAL_TAB_ROW_HEIGHT,
                );
                (Some(div_rect), Some(add_rect), None)
            }
        } else {
            (None, None, None)
        };

        let resize_edge_rect = if !collapsed_mode {
            Some(Rect::new(
                bounds.max().x - SPLIT_HANDLE,
                bounds.origin.y,
                SPLIT_HANDLE,
                bounds.size.y,
            ))
        } else {
            None
        };

        Self {
            bounds,
            collapsed_mode,
            pinned_columns,
            top_slot_rect,
            tab_list_button_rect,
            pin_toggle_button_rect,
            pinned_grid_rect,
            pinned_divider_rect,
            scroll_viewport_rect,
            total_scroll_content_height: content_h,
            max_scroll_y,
            scroll_y: clamped_scroll_y,
            tab_rects,
            close_rects,
            color_group_headers,
            color_group_controls,
            color_group_bars,
            collapsed_group_dots,
            add_divider_rect,
            add_button_rect,
            add_dropdown_button_rect,
            add_button_sticky,
            resize_edge_rect,
        }
    }

    /// 将垂直滚轮增量应用至当前滚动偏移并钳制在 `0.0..=max_scroll_y`。
    #[must_use]
    pub fn apply_wheel_scroll(&self, wheel_delta_y: f32) -> f32 {
        (self.scroll_y - wheel_delta_y).clamp(0.0, self.max_scroll_y)
    }
}

fn clip_rect_vertical(raw: Rect, viewport: Rect) -> Rect {
    let top = raw.origin.y.max(viewport.origin.y);
    let bottom = raw.max().y.min(viewport.max().y);
    if bottom <= top {
        Rect::ZERO
    } else {
        Rect::new(raw.origin.x, top, raw.size.x, bottom - top)
    }
}

fn compute_close_rect(raw: Rect, clipped: Rect) -> Rect {
    let btn = TAB_CLOSE_HIT_SIZE.min(raw.size.y - 4.0).max(12.0);
    let x = (raw.max().x - btn - 6.0).max(raw.origin.x + 4.0);
    let y = raw.origin.y + (raw.size.y - btn) * 0.5;
    clip_rect_vertical(Rect::new(x, y, btn, btn), clipped)
}

/// 窗口级 Edge 风格垂直标签栏控件。
#[derive(Clone, Debug, PartialEq)]
pub struct VerticalTabStripWidget {
    /// 所属标签组键（用于派生确定性子热区键）。
    pub group_key: u64,
    /// 标签展示列表（固定标签在前，普通标签与色彩组在后）。
    pub items: Vec<WorkspaceTabVisualItem>,
    /// 当前纵向滚动偏移量（dp）。
    pub scroll_y: f32,
    /// 是否处于折叠窄图标条态（`48dp`）。
    pub collapsed: bool,
    /// 折叠态下鼠标悬停时是否打开亚克力浮层展开。
    pub hover_flyout_open: bool,
    /// 浮层展开宽度（钳制在 `160..=360dp`）。
    pub flyout_width: f32,
    /// 是否显示 `+ New Tab` 新建标签按钮。
    pub allow_add: bool,
    /// 是否显示 `+ | v` 下拉菜单按钮（展开态与悬停浮层在 `+ New Tab` 右侧，48dp 折叠态叠放于 `+` 正下方）。
    pub add_dropdown: bool,
    /// 是否在顶部预留扩展操作与折叠/图钉按钮槽位。
    pub show_top_slot: bool,
    /// 是否显示右上角固定/折叠切换按钮。
    pub show_pin_toggle: bool,
    /// 是否显示顶部综合 Tab 管理器下拉入口按钮（默认 `true`）。
    pub show_tab_list_button: bool,
    /// 当前是否已固定展开（`true` 显示取消固定图钉图标，`false` 在悬停浮层显示固定图钉图标）。
    pub is_pinned: bool,
    /// 停靠态是否省略全宽 `Token::SURFACE_SUNKEN` 实底以透出底层云母或自绘后景（默认 `false` 保持实底回退）。
    pub transparent_background: bool,
    /// 当前指针悬停的普通/固定标签槽位 ID（用于透明未激活行悬停高亮与悬停渐显关闭钮）。
    pub hovered_slot_id: Option<u64>,
    /// 当前指针是否悬停在 `+ New Tab` 按钮上。
    pub hovered_add_button: bool,
    /// 当前指针是否正按下 `+ New Tab` 按钮。
    pub pressed_add_button: bool,
    /// 当前指针是否悬停在右上角固定/取消固定图钉按钮上。
    pub hovered_pin_toggle_button: bool,
    /// 当前指针是否正按下右上角固定/取消固定图钉按钮。
    pub pressed_pin_toggle_button: bool,
    /// 右上角固定/取消固定图钉按钮当前是否获得键盘焦点。
    pub focused_pin_toggle_button: bool,
    /// 当前指针是否悬停在右边缘调宽分割条上。
    pub hovered_resize_edge: bool,
    /// 当前是否正在拖拽右边缘调宽分割条。
    pub dragging_resize_edge: bool,
    /// 右边缘调宽分割条当前是否获得键盘焦点。
    pub focused_resize_edge: bool,
    /// 顶部工具槽扩展声明式操作项列表（渲染于展开态顶部工具栏中部）。
    pub header_actions: Vec<TabStripAction>,
    /// 底部 `+ New Tab` 行右侧扩展声明式操作项列表（渲染于展开态底部右侧）。
    pub footer_actions: Vec<TabStripAction>,
    /// 当前指针悬停的自定义扩展操作按钮节点键。
    pub hovered_action_node: Option<u64>,
    /// 当前指针按下的自定义扩展操作按钮节点键。
    pub pressed_action_node: Option<u64>,
    /// 当前获得键盘焦点的自定义扩展操作按钮节点键。
    pub focused_action_node: Option<u64>,
    /// 当前指针悬停的色彩组 ID。
    pub hovered_color_group_id: Option<u64>,
    /// 慢拖成组 400ms 双标签预览态契约，同时在被拖与目标标签行外缘绘制 `2px` 组色轮廓环。
    pub group_merge_preview: Option<WorkspaceGroupMergePreview>,
    /// `+ New Tab` 右侧展示的快捷键提示（默认 `Some("Ctrl+T")`）。
    pub new_tab_shortcut_hint: Option<String>,
    /// 控件整体不透明度。
    pub opacity: f32,
    /// 底层交互是否被高优先级遮罩屏蔽。
    pub interaction_blocked: bool,
    /// 基础绘制 Z 值。
    pub z: u16,
    /// 滚动区域持久化键（ADR-0062 强制显式声明）。
    pub persistence_key: PersistKey,
}

impl VerticalTabStripWidget {
    /// 构造默认 Edge 风格垂直标签栏控件。
    #[must_use]
    pub fn new(group_key: u64, items: Vec<WorkspaceTabVisualItem>) -> Self {
        Self {
            group_key,
            items,
            scroll_y: 0.0,
            collapsed: false,
            hover_flyout_open: false,
            flyout_width: VERTICAL_STRIP_DEFAULT_WIDTH,
            allow_add: true,
            add_dropdown: false,
            show_top_slot: true,
            show_pin_toggle: true,
            show_tab_list_button: true,
            is_pinned: true,
            transparent_background: false,
            hovered_slot_id: None,
            hovered_add_button: false,
            pressed_add_button: false,
            hovered_pin_toggle_button: false,
            pressed_pin_toggle_button: false,
            focused_pin_toggle_button: false,
            hovered_resize_edge: false,
            dragging_resize_edge: false,
            focused_resize_edge: false,
            header_actions: Vec::new(),
            footer_actions: Vec::new(),
            hovered_action_node: None,
            pressed_action_node: None,
            focused_action_node: None,
            hovered_color_group_id: None,
            group_merge_preview: None,
            new_tab_shortcut_hint: Some("Ctrl+T".to_owned()),
            opacity: 1.0,
            interaction_blocked: false,
            z: WorkspaceZLayer::FusedTabStrip.z_base(),
            persistence_key: PersistKey::new("workspace.vertical_tab_strip"),
        }
    }

    /// 设置是否显示顶部综合 Tab 管理器下拉入口按钮（默认 `true`）。
    #[must_use]
    pub const fn with_show_tab_list_button(mut self, enabled: bool) -> Self {
        self.show_tab_list_button = enabled;
        self
    }

    /// 设置是否显示 `+ | v` 下拉菜单按钮。
    #[must_use]
    pub const fn with_add_dropdown(mut self, enabled: bool) -> Self {
        self.add_dropdown = enabled;
        self
    }

    /// 设置停靠态是否省略全宽不透明实底，直接透出窗口底层云母或自绘背景。
    #[must_use]
    pub const fn with_transparent_background(mut self, transparent: bool) -> Self {
        self.transparent_background = transparent;
        self
    }

    /// 配置顶部工具槽扩展声明式操作项列表。
    #[must_use]
    pub fn with_header_actions(mut self, actions: Vec<TabStripAction>) -> Self {
        self.header_actions = actions;
        self
    }

    /// 配置底部 `+ New Tab` 行右侧扩展声明式操作项列表。
    #[must_use]
    pub fn with_footer_actions(mut self, actions: Vec<TabStripAction>) -> Self {
        self.footer_actions = actions;
        self
    }

    /// 注入扩展操作按钮的悬停/按压/键盘焦点节点键。
    #[must_use]
    pub const fn with_action_pointer_state(
        mut self,
        hovered_action_node: Option<u64>,
        pressed_action_node: Option<u64>,
        focused_action_node: Option<u64>,
    ) -> Self {
        self.hovered_action_node = hovered_action_node;
        self.pressed_action_node = pressed_action_node;
        self.focused_action_node = focused_action_node;
        self
    }

    /// 解析自定义扩展操作按钮的五态 [`ControlState`]。
    #[must_use]
    fn custom_action_control_state(&self, key: u64, extra_disabled: bool) -> ControlState {
        let phase = if self.pressed_action_node == Some(key) {
            PointerPhase::Pressed
        } else if self.hovered_action_node == Some(key) {
            PointerPhase::Hovered
        } else {
            PointerPhase::Idle
        };
        let focused = self.focused_action_node == Some(key);
        ControlState {
            phase,
            focused,
            focus_visible: focused,
            disabled: self.interaction_blocked || extra_disabled,
            selected: false,
        }
    }

    /// 按稳定标签 `slot_id` 查找在垂直标签栏中的当前索引。
    #[must_use]
    pub fn tab_index_by_id(&self, slot_id: u64) -> Option<usize> {
        self.items.iter().position(|item| item.slot_id == slot_id)
    }

    /// 按稳定标签 `slot_id` 查询垂直标签卡片的确定性锚点节点键。
    #[must_use]
    pub fn tab_anchor_node(&self, slot_id: u64) -> Option<u64> {
        self.tab_index_by_id(slot_id)?;
        Some(workspace_tab_card_node(self.group_key, slot_id))
    }

    /// 计算当前垂直标签栏实际呈现交互卡片的几何布局（折叠且悬停浮层展开时返回展开态浮层布局）。
    #[must_use]
    pub fn effective_layout(&self, rect: Rect) -> VerticalTabStripLayout {
        if self.collapsed && self.hover_flyout_open {
            let expanded_w = self
                .flyout_width
                .clamp(VERTICAL_STRIP_MIN_WIDTH, VERTICAL_STRIP_MAX_WIDTH);
            let flyout_rect = Rect::new(rect.origin.x, rect.origin.y, expanded_w, rect.size.y);
            VerticalTabStripLayout::compute(
                flyout_rect,
                &self.items,
                self.scroll_y,
                self.allow_add,
                self.add_dropdown,
                false,
                self.show_top_slot,
                self.show_pin_toggle,
                self.show_tab_list_button,
            )
        } else {
            VerticalTabStripLayout::compute(
                rect,
                &self.items,
                self.scroll_y,
                self.allow_add,
                self.add_dropdown,
                self.collapsed,
                self.show_top_slot,
                self.show_pin_toggle,
                self.show_tab_list_button,
            )
        }
    }

    /// 按稳定标签 `slot_id` 查询当前可见锚点矩形（已按视口裁剪；被折叠色彩组隐藏或滚出视口时返回 `None`）。
    #[must_use]
    pub fn tab_anchor_rect(&self, rect: Rect, slot_id: u64) -> Option<Rect> {
        let index = self.tab_index_by_id(slot_id)?;
        let layout = self.effective_layout(rect);
        let tab_rect = *layout.tab_rects.get(index)?;
        (tab_rect.size.x > 1.0 && tab_rect.size.y > 1.0).then_some(tab_rect)
    }

    /// 判定垂直标签栏是否处于可安全锚定外部浮层的展开稳态。
    ///
    /// - 固定展开态（`!self.collapsed`）恒返回 `true`；
    /// - 折叠态须 `self.hover_flyout_open` 为 `true`，且（若传入 [`VerticalTabStripHoverState`]）
    ///   已完成 `120ms` 悬停展开并处于稳态（`hover_state.is_expand_steady()`）。
    #[must_use]
    pub const fn is_expand_steady(&self, hover_state: Option<&VerticalTabStripHoverState>) -> bool {
        if !self.collapsed {
            return true;
        }
        if !self.hover_flyout_open {
            return false;
        }
        match hover_state {
            Some(state) => state.is_expand_steady(),
            None => true,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_strip_contents(
        &self,
        ui_ctx: &mut TextCtx<'_>,
        layout: &VerticalTabStripLayout,
        z: u16,
        layer: unbound_input::HitLayer,
        primitives: &mut Vec<GpuPrimitiveInstance>,
        payloads: &mut Vec<GpuPayload>,
        icons: &mut Vec<IconDrawCommand>,
        hits: &mut Vec<HitRegion>,
        a11y_children: &mut Vec<(u64, A11yNode)>,
        focus_order: &mut Vec<u64>,
        focus_visual: &mut Option<FocusVisualSpec>,
    ) {
        let opacity = self.opacity.clamp(0.0, 1.0);

        // 1. 顶部共享 4px 全圆角矢量图标按钮：左端/居中 Tab 管理器入口 + 自定义 header_actions + 右上角图钉钮。
        if let Some(list_r) = layout.tab_list_button_rect {
            let list_key = vertical_tab_list_node(self.group_key);
            let list_icon = WidgetIcon::fluent(FluentIcon::ChevronDown);
            let list_out = emit_tab_strip_action_button(&TabStripActionButtonSpec {
                node: list_key,
                rect: list_r,
                icon: &list_icon,
                icon_size: 14.0,
                accessible_name: "Search tabs",
                control: self.custom_action_control_state(list_key, false),
                toggled: false,
                z: z + 2,
                hit_layer: layer,
                opacity,
                motion_slot: 1,
                trigger_node: Some(list_key),
                icon_color: Some(Token::TEXT_PRIMARY),
            });
            primitives.extend(list_out.primitives);
            icons.extend(list_out.icons);
            if let Some(mut hit) = list_out.hit {
                hit.z = u32::from(z + 3);
                hits.push(hit);
                focus_order.push(list_key);
            }
            if let Some(a11y) = list_out.a11y {
                a11y_children.push((list_key, a11y));
            }
        }

        if !layout.collapsed_mode
            && !self.header_actions.is_empty()
            && let Some(slot_r) = layout.top_slot_rect
        {
            let btn_size = 28.0_f32.min(slot_r.size.y);
            let btn_y = slot_r.origin.y + (slot_r.size.y - btn_size) * 0.5;
            let mut cursor_x = layout
                .tab_list_button_rect
                .map_or(slot_r.origin.x, |r| r.max().x + TAB_STRIP_ACTION_GAP);
            let max_x = layout
                .pin_toggle_button_rect
                .map_or(slot_r.max().x, |r| r.origin.x - TAB_STRIP_ACTION_GAP);
            let mut motion_slot = 10u16;
            for action in &self.header_actions {
                match action {
                    TabStripAction::Separator => {
                        let sep_total =
                            TAB_STRIP_ACTION_DIVIDER_GAP * 2.0 + TAB_STRIP_ACTION_DIVIDER_W;
                        if cursor_x + sep_total > max_x {
                            break;
                        }
                        let div_h = TAB_STRIP_ACTION_DIVIDER_H.min(btn_size);
                        let div_r = Rect::new(
                            cursor_x + TAB_STRIP_ACTION_DIVIDER_GAP,
                            btn_y + (btn_size - div_h) * 0.5,
                            TAB_STRIP_ACTION_DIVIDER_W,
                            div_h,
                        );
                        primitives.push(emit_tab_strip_divider(div_r, z + 2, opacity));
                        cursor_x += sep_total;
                    }
                    TabStripAction::NewTab { .. } => {
                        if cursor_x + btn_size > max_x {
                            break;
                        }
                        let key = workspace_tab_add_node(self.group_key);
                        let btn_r = Rect::new(cursor_x, btn_y, btn_size, btn_size);
                        let icon = WidgetIcon::fluent(FluentIcon::Plus);
                        let btn_out = emit_tab_strip_action_button(&TabStripActionButtonSpec {
                            node: key,
                            rect: btn_r,
                            icon: &icon,
                            icon_size: 14.0,
                            accessible_name: "New Tab",
                            control: self.custom_action_control_state(key, false),
                            toggled: false,
                            z: z + 2,
                            hit_layer: layer,
                            opacity,
                            motion_slot,
                            trigger_node: Some(key),
                            icon_color: Some(Token::TEXT_SECONDARY),
                        });
                        primitives.extend(btn_out.primitives);
                        icons.extend(btn_out.icons);
                        if let Some(mut hit) = btn_out.hit {
                            hit.z = u32::from(z + 3);
                            hits.push(hit);
                            focus_order.push(key);
                        }
                        if let Some(a11y) = btn_out.a11y {
                            a11y_children.push((key, a11y));
                        }
                        cursor_x += btn_size + TAB_STRIP_ACTION_GAP;
                        motion_slot = motion_slot.saturating_add(1);
                    }
                    TabStripAction::TabListDropdown { accessible_name } => {
                        if cursor_x + btn_size > max_x {
                            break;
                        }
                        let key = workspace_tab_add_dropdown_node(self.group_key);
                        let btn_r = Rect::new(cursor_x, btn_y, btn_size, btn_size);
                        let icon = WidgetIcon::fluent(FluentIcon::ChevronDown);
                        let label = if accessible_name.is_empty() {
                            "Tab Actions"
                        } else {
                            accessible_name.as_str()
                        };
                        let btn_out = emit_tab_strip_action_button(&TabStripActionButtonSpec {
                            node: key,
                            rect: btn_r,
                            icon: &icon,
                            icon_size: 14.0,
                            accessible_name: label,
                            control: self.custom_action_control_state(key, false),
                            toggled: false,
                            z: z + 2,
                            hit_layer: layer,
                            opacity,
                            motion_slot,
                            trigger_node: Some(key),
                            icon_color: Some(Token::TEXT_PRIMARY),
                        });
                        primitives.extend(btn_out.primitives);
                        icons.extend(btn_out.icons);
                        if let Some(mut hit) = btn_out.hit {
                            hit.z = u32::from(z + 3);
                            hits.push(hit);
                            focus_order.push(key);
                        }
                        if let Some(a11y) = btn_out.a11y {
                            a11y_children.push((key, a11y));
                        }
                        cursor_x += btn_size + TAB_STRIP_ACTION_GAP;
                        motion_slot = motion_slot.saturating_add(1);
                    }
                    TabStripAction::IconButton {
                        id,
                        icon,
                        accessible_name,
                        toggled,
                        disabled,
                        ..
                    } => {
                        if cursor_x + btn_size > max_x {
                            break;
                        }
                        let key = vertical_tab_header_action_node(self.group_key, *id);
                        let btn_r = Rect::new(cursor_x, btn_y, btn_size, btn_size);
                        let btn_out = emit_tab_strip_action_button(&TabStripActionButtonSpec {
                            node: key,
                            rect: btn_r,
                            icon,
                            icon_size: 14.0,
                            accessible_name: accessible_name.as_str(),
                            control: self.custom_action_control_state(key, *disabled),
                            toggled: *toggled,
                            z: z + 2,
                            hit_layer: layer,
                            opacity,
                            motion_slot,
                            trigger_node: Some(key),
                            icon_color: Some(Token::TEXT_SECONDARY),
                        });
                        primitives.extend(btn_out.primitives);
                        icons.extend(btn_out.icons);
                        if let Some(mut hit) = btn_out.hit {
                            hit.z = u32::from(z + 3);
                            hits.push(hit);
                            focus_order.push(key);
                        }
                        if let Some(a11y) = btn_out.a11y {
                            a11y_children.push((key, a11y));
                        }
                        cursor_x += btn_size + TAB_STRIP_ACTION_GAP;
                        motion_slot = motion_slot.saturating_add(1);
                    }
                }
            }
        }

        if let Some(pin_r) = layout.pin_toggle_button_rect {
            let pin_key = vertical_tab_pin_toggle_node(self.group_key);
            let pin_phase = if self.pressed_pin_toggle_button {
                PointerPhase::Pressed
            } else if self.hovered_pin_toggle_button {
                PointerPhase::Hovered
            } else {
                PointerPhase::Idle
            };
            let pin_icon = WidgetIcon::fluent(if self.is_pinned {
                FluentIcon::Unpin
            } else {
                FluentIcon::Pin
            });
            let pin_label = if self.is_pinned {
                "Unpin vertical tabs"
            } else {
                "Pin vertical tabs"
            };
            let pin_out = emit_tab_strip_action_button(&TabStripActionButtonSpec {
                node: pin_key,
                rect: pin_r,
                icon: &pin_icon,
                icon_size: 15.0,
                accessible_name: pin_label,
                control: ControlState {
                    phase: pin_phase,
                    focused: self.focused_pin_toggle_button,
                    focus_visible: self.focused_pin_toggle_button,
                    disabled: self.interaction_blocked,
                    selected: false,
                },
                toggled: false,
                z: z + 2,
                hit_layer: layer,
                opacity,
                motion_slot: 2,
                trigger_node: Some(pin_key),
                icon_color: Some(Token::TEXT_SECONDARY),
            });
            primitives.extend(pin_out.primitives);
            icons.extend(pin_out.icons);
            if let Some(mut hit) = pin_out.hit {
                hit.z = u32::from(z + 3);
                hits.push(hit);
                focus_order.push(pin_key);
            }
            if let Some(a11y) = pin_out.a11y {
                a11y_children.push((pin_key, a11y));
            }
        }

        // 1b. 固定标签网格下方 `1px` 水平分割线。
        if let Some(div_r) = layout.pinned_divider_rect {
            let mut div = surface(div_r, 0.0, Token::DIVIDER, z + 1);
            div.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 1, opacity);
            primitives.push(div);
        }

        // 2. 色彩组左侧连续 `3px` 竖条、Edge 风格紧凑药丸组头与右侧 `+` / `✎` 快捷按钮。
        for (bar_r, rgba) in &layout.color_group_bars {
            primitives.push(rgba_surface(*bar_r, 1.5, *rgba, z + 1, opacity));
        }
        for (header, ctrl) in layout
            .color_group_headers
            .iter()
            .zip(layout.color_group_controls.iter())
        {
            if header.rect.size.x <= 1.0 || header.rect.size.y <= 1.0 {
                continue;
            }
            let h_key = workspace_color_group_header_node(self.group_key, header.color_group_id);
            let pill_r = ctrl.pill_rect;
            if pill_r.size.x > 1.0 && pill_r.size.y > 1.0 {
                let pill_radius = if layout.collapsed_mode {
                    pill_r.size.x * 0.5
                } else {
                    7.0_f32.min(pill_r.size.y * 0.5)
                };
                primitives.push(rgba_surface(
                    pill_r,
                    pill_radius,
                    header.rgba,
                    z + 2,
                    opacity,
                ));

                if header.contains_active && header.collapsed {
                    let mut ring = outlined(
                        pill_r,
                        pill_radius,
                        Token::NONE,
                        Token::ACCENT,
                        1.5,
                        0.0,
                        z + 3,
                    );
                    ring.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 3, opacity);
                    primitives.push(ring);
                }

                if !layout.collapsed_mode {
                    let fg_rgba = workspace_color_group_contrast_fg(header.rgba);
                    let chevron_icon = if header.collapsed {
                        FluentIcon::ChevronRight
                    } else {
                        FluentIcon::ChevronDown
                    };
                    let chev_r = Rect::new(
                        pill_r.origin.x + 5.0,
                        pill_r.origin.y + (pill_r.size.y - 12.0).max(0.0) * 0.5,
                        12.0,
                        12.0,
                    );
                    // 折叠指示符改用矢量 Chevron 图标并直传精确 `fg_rgba`，确保亮色药丸（如黄色）在深浅色模式下均具备高对比度。
                    icons.push(
                        IconDrawCommand::centered(
                            IconSource::fluent(chevron_icon),
                            chev_r,
                            11.0,
                            IconRenderOptions::new(Token::TEXT_PRIMARY)
                                .with_opacity(opacity)
                                .with_disabled(self.interaction_blocked)
                                .with_z(z + 3),
                        )
                        .with_direct_color(Color::from_srgb8(
                            fg_rgba[0], fg_rgba[1], fg_rgba[2], fg_rgba[3],
                        )),
                    );

                    let title_text = if header.title.trim().is_empty() {
                        format!("{}", header.member_count)
                    } else {
                        header.title.clone()
                    };
                    let text_r = Rect::new(
                        pill_r.origin.x + 20.0,
                        pill_r.origin.y,
                        (pill_r.size.x - 26.0).max(4.0),
                        pill_r.size.y,
                    );
                    let shaped = ui_ctx.shape_line_ellipsized(
                        &title_text,
                        text_r,
                        11.5,
                        600,
                        AlignX::Left,
                        AlignY::Middle,
                    );
                    glyphs_colored(
                        &shaped,
                        SpanColor::Rgba(fg_rgba),
                        opacity,
                        z + 3,
                        primitives,
                        payloads,
                    );
                }

                if !self.interaction_blocked {
                    hits.push(
                        HitRegion::new(h_key, layer, u32::from(z + 3), pill_r)
                            .with_cursor(CursorKind::Pointer),
                    );
                    focus_order.push(h_key);
                }
                let group_a11y_label = if header.title.trim().is_empty() {
                    format!("Tab Group ({})", header.member_count)
                } else {
                    header.title.clone()
                };
                let mut group_a11y = A11yNode::new(Role::Button, group_a11y_label, pill_r)
                    .clickable()
                    .disabled(self.interaction_blocked)
                    .expanded(!header.collapsed);
                if !self.interaction_blocked {
                    group_a11y.actions.insert(if header.collapsed {
                        A11yAction::Expand
                    } else {
                        A11yAction::Collapse
                    });
                }
                a11y_children.push((h_key, group_a11y));
            }

            // 右侧快捷操作按钮：组内新建 (`+`) 与编辑分组 (`✎`)。
            if let Some(add_r) = ctrl.add_button_rect {
                let add_key = workspace_color_group_add_node(self.group_key, header.color_group_id);
                icons.push(
                    IconDrawCommand::centered(
                        IconSource::fluent(FluentIcon::Plus),
                        add_r,
                        12.0,
                        IconRenderOptions::new(Token::TEXT_SECONDARY)
                            .with_opacity(opacity)
                            .with_disabled(self.interaction_blocked)
                            .with_z(z + 3),
                    )
                    .with_motion_slot(icon_motion_m1_dense(
                        100_u16.saturating_add((header.color_group_id as u16).wrapping_mul(2)),
                        Some(add_key),
                        self.interaction_blocked,
                        false,
                    )),
                );
                if !self.interaction_blocked {
                    hits.push(
                        HitRegion::new(add_key, layer, u32::from(z + 4), add_r)
                            .with_cursor(CursorKind::Pointer),
                    );
                    focus_order.push(add_key);
                }
                a11y_children.push((
                    add_key,
                    A11yNode::new(Role::Button, "Add tab to group".to_owned(), add_r)
                        .clickable()
                        .disabled(self.interaction_blocked),
                ));
            }
            if let Some(edit_r) = ctrl.edit_button_rect {
                let edit_key =
                    workspace_color_group_edit_node(self.group_key, header.color_group_id);
                icons.push(
                    IconDrawCommand::centered(
                        IconSource::fluent(FluentIcon::Edit),
                        edit_r,
                        12.0,
                        IconRenderOptions::new(Token::TEXT_SECONDARY)
                            .with_opacity(opacity)
                            .with_disabled(self.interaction_blocked)
                            .with_z(z + 3),
                    )
                    .with_motion_slot(icon_motion_m1_dense(
                        101_u16.saturating_add((header.color_group_id as u16).wrapping_mul(2)),
                        Some(edit_key),
                        self.interaction_blocked,
                        false,
                    )),
                );
                if !self.interaction_blocked {
                    hits.push(
                        HitRegion::new(edit_key, layer, u32::from(z + 4), edit_r)
                            .with_cursor(CursorKind::Pointer),
                    );
                    focus_order.push(edit_key);
                }
                a11y_children.push((
                    edit_key,
                    A11yNode::new(Role::Button, "Edit tab group".to_owned(), edit_r)
                        .clickable()
                        .disabled(self.interaction_blocked),
                ));
            }
        }

        // 3. 固定标签网格 + 普通标签行（未激活普通行透明底 + 悬停高亮 + 仅激活/悬停显式关闭钮）。
        for (idx, item) in self.items.iter().enumerate() {
            let rect = layout.tab_rects[idx];
            if rect.size.x <= 1.0 || rect.size.y <= 1.0 {
                continue;
            }
            let card_key = workspace_tab_card_node(self.group_key, item.slot_id);
            let is_hovered = self.hovered_slot_id == Some(item.slot_id);

            // 背景与边框：未激活普通标签保持透明底面，悬停时轻高亮，激活态显示实心卡片表面。
            let card_opt = if let Some(highlight) = item.border_highlight {
                let fill = if item.active {
                    Token::WORKSPACE_SURFACE
                } else if is_hovered {
                    Token::HOVER
                } else {
                    Token::NONE
                };
                Some(outlined(
                    rect,
                    TAB_SHELL_CORNER_RADIUS,
                    fill,
                    highlight,
                    1.5,
                    0.0,
                    z + 2,
                ))
            } else if item.active {
                Some(outlined(
                    rect,
                    TAB_SHELL_CORNER_RADIUS,
                    Token::WORKSPACE_SURFACE,
                    Token::DIVIDER,
                    1.0,
                    0.0,
                    z + 2,
                ))
            } else if is_hovered {
                Some(surface(rect, TAB_SHELL_CORNER_RADIUS, Token::HOVER, z + 2))
            } else if item.pinned {
                // 固定方块默认极轻底面，保持网格秩序感（非浮层元素，使用标准卡片底色令牌）。
                let mut tile = surface(rect, TAB_SHELL_CORNER_RADIUS, Token::CARD_BG, z + 2);
                tile.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 2, opacity * 0.45);
                primitives.push(tile);
                None
            } else {
                None
            };
            if let Some(mut card) = card_opt {
                card.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 2, opacity);
                primitives.push(card);
            }

            // 慢拖成组 400ms 双标签预览轮廓色环（同时框住被拖与目标槽位）。
            if let Some(preview) = self.group_merge_preview
                && preview.matches_slot(item.slot_id)
            {
                primitives.push(rgba_outlined(
                    rect,
                    TAB_SHELL_CORNER_RADIUS,
                    [preview.rgba[0], preview.rgba[1], preview.rgba[2], 36],
                    preview.rgba,
                    2.0,
                    z + 5,
                    opacity,
                ));
            }

            let item_opacity = (opacity * item.opacity.clamp(0.0, 1.0)).clamp(0.0, 1.0);
            let default_badge_color = if item.active {
                Token::TEXT_PRIMARY
            } else {
                Token::TEXT_SECONDARY
            };
            let effective_icon = item.effective_icon();
            let has_leading_icon = effective_icon != WidgetIcon::None;
            let anchor_rect = if !item.pinned && !layout.collapsed_mode {
                Rect::new(
                    rect.origin.x + 8.0,
                    rect.origin.y + (rect.size.y - 16.0).max(0.0) * 0.5,
                    16.0_f32.min(rect.size.x.max(0.0)),
                    16.0_f32.min(rect.size.y.max(0.0)),
                )
            } else {
                let side = 16.0_f32.min(rect.size.x.max(0.0)).min(rect.size.y.max(0.0));
                Rect::new(
                    rect.origin.x + (rect.size.x - side) * 0.5,
                    rect.origin.y + (rect.size.y - side) * 0.5,
                    side,
                    side,
                )
            };
            if has_leading_icon && anchor_rect.width() > 0.0 && anchor_rect.height() > 0.0 {
                push_widget_icon_command_with_opacity(
                    &effective_icon,
                    anchor_rect,
                    anchor_rect.width().min(anchor_rect.height()),
                    default_badge_color,
                    item_opacity,
                    false,
                    z + 3,
                    icons,
                );
            }
            if let Some((badge_icon, badge_color)) = item.icon_badge {
                let badge_rect = icon_badge_rect(anchor_rect);
                if badge_rect.width() > 0.0 && badge_rect.height() > 0.0 {
                    icons.push(IconDrawCommand::centered(
                        IconSource::fluent(badge_icon),
                        badge_rect,
                        badge_rect.width(),
                        IconRenderOptions::new(badge_color.unwrap_or(default_badge_color))
                            .with_accent(Token::ACCENT)
                            .with_opacity(opacity)
                            .with_z(z + 4),
                    ));
                }
            }

            let show_close_btn =
                !item.pinned && !layout.collapsed_mode && (item.active || is_hovered);
            if !item.pinned && !layout.collapsed_mode {
                let text_right_pad = if show_close_btn && layout.close_rects[idx].is_some() {
                    26.0
                } else {
                    8.0
                };
                let text_left_pad = if has_leading_icon || item.icon_badge.is_some() {
                    28.0
                } else {
                    10.0
                };
                let text_r = Rect::new(
                    rect.origin.x + text_left_pad,
                    rect.origin.y,
                    (rect.size.x - text_left_pad - text_right_pad).max(4.0),
                    rect.size.y,
                );
                emit_vertical_text(
                    ui_ctx,
                    &item.title,
                    text_r,
                    12.5,
                    400,
                    AlignX::Left,
                    default_badge_color,
                    item_opacity,
                    z + 3,
                    primitives,
                    payloads,
                );
            } else if !has_leading_icon && item.icon_badge.is_none() && !item.title.is_empty() {
                // 仅当无前置图标与图标徽标时在固定方块或 48dp 折叠条绘制居中首字母，彻底消除重影。
                let initial: String = item.title.chars().take(1).collect();
                emit_vertical_text(
                    ui_ctx,
                    &initial,
                    rect,
                    12.0,
                    600,
                    AlignX::Center,
                    Token::TEXT_PRIMARY,
                    item_opacity,
                    z + 3,
                    primitives,
                    payloads,
                );
            }

            if !self.interaction_blocked {
                hits.push(
                    HitRegion::new(card_key, layer, u32::from(z + 2), rect)
                        .with_cursor(CursorKind::Pointer),
                );
                focus_order.push(card_key);
            }
            let tab_label = if item.title.trim().is_empty() {
                format!("Tab {}", idx + 1)
            } else {
                item.title.clone()
            };
            a11y_children.push((
                card_key,
                A11yNode::new(Role::Tab, tab_label, rect)
                    .clickable()
                    .selected(item.active)
                    .disabled(self.interaction_blocked)
                    .with_position_in_set(idx + 1, self.items.len()),
            ));

            if show_close_btn
                && let Some(close_r) = layout.close_rects[idx]
                && close_r.size.x > 1.0
                && close_r.size.y > 1.0
            {
                let close_key = workspace_tab_close_node(self.group_key, item.slot_id);
                emit_close_glyph(
                    close_r,
                    Token::TEXT_SECONDARY,
                    z + 4,
                    opacity,
                    primitives,
                    payloads,
                );
                if !self.interaction_blocked {
                    hits.push(
                        HitRegion::new(close_key, layer, u32::from(z + 4), close_r)
                            .with_cursor(CursorKind::Pointer),
                    );
                }
                a11y_children.push((
                    close_key,
                    A11yNode::new(Role::Button, format!("Close {}", item.title), close_r)
                        .clickable()
                        .disabled(self.interaction_blocked),
                ));
            }
        }

        // 4. 双态 `1px` 分割线 + 透明/悬停高亮 `+ New Tab` 按钮（右侧展示 `Ctrl+T` 提示）。
        if let Some(div_r) = layout.add_divider_rect {
            let mut div = surface(div_r, 0.0, Token::DIVIDER, z + 1);
            div.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 1, opacity);
            primitives.push(div);
        }
        if let Some(raw_add_r) = layout.add_button_rect {
            let footer_reserve = if !layout.collapsed_mode && !self.footer_actions.is_empty() {
                let mut w = 0.0_f32;
                for (idx, action) in self.footer_actions.iter().enumerate() {
                    if idx > 0 {
                        let prev_sep =
                            matches!(self.footer_actions[idx - 1], TabStripAction::Separator);
                        let curr_sep = matches!(action, TabStripAction::Separator);
                        if !prev_sep && !curr_sep {
                            w += TAB_STRIP_ACTION_GAP;
                        }
                    }
                    w += match action {
                        TabStripAction::Separator => {
                            TAB_STRIP_ACTION_DIVIDER_GAP * 2.0 + TAB_STRIP_ACTION_DIVIDER_W
                        }
                        _ => TAB_STRIP_ACTION_BUTTON_WIDTH,
                    };
                }
                if raw_add_r.size.x > w + 56.0 {
                    w + TAB_STRIP_ACTION_GAP
                } else {
                    0.0
                }
            } else {
                0.0
            };
            let add_r = Rect::new(
                raw_add_r.origin.x,
                raw_add_r.origin.y,
                (raw_add_r.size.x - footer_reserve).max(24.0),
                raw_add_r.size.y,
            );
            let add_key = workspace_tab_add_node(self.group_key);
            let icon_tokens = ButtonVariant::Icon.tokens();
            if !self.interaction_blocked && (self.pressed_add_button || self.hovered_add_button) {
                let fill = if self.pressed_add_button {
                    icon_tokens.fill_pressed
                } else {
                    icon_tokens.fill_hover
                };
                let mut bg = surface(add_r, TAB_STRIP_ACTION_RADIUS, fill, z + 2);
                bg.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 2, opacity);
                primitives.push(bg);
            }
            let add_src = IconSource::fluent(FluentIcon::Plus);
            let add_binding = icon_motion_action(
                3,
                &add_src,
                Some(add_key),
                EnterDelayToken::Micro,
                self.interaction_blocked,
                false,
                IconMotionOverride::Default,
            );
            if layout.collapsed_mode {
                icons.push(
                    IconDrawCommand::centered(
                        add_src,
                        add_r,
                        15.0,
                        IconRenderOptions::new(Token::TEXT_SECONDARY)
                            .with_opacity(opacity)
                            .with_disabled(self.interaction_blocked)
                            .with_z(z + 3),
                    )
                    .with_motion_slot(add_binding),
                );
            } else {
                let plus_r = Rect::new(
                    add_r.origin.x + 8.0,
                    add_r.origin.y + (add_r.size.y - 16.0).max(0.0) * 0.5,
                    16.0,
                    16.0,
                );
                icons.push(
                    IconDrawCommand::centered(
                        add_src,
                        plus_r,
                        14.0,
                        IconRenderOptions::new(Token::TEXT_SECONDARY)
                            .with_opacity(opacity)
                            .with_disabled(self.interaction_blocked)
                            .with_z(z + 3),
                    )
                    .with_motion_slot(add_binding),
                );
                let shortcut_reserve = if self.new_tab_shortcut_hint.is_some() {
                    52.0
                } else {
                    8.0
                };
                let label_r = Rect::new(
                    add_r.origin.x + 28.0,
                    add_r.origin.y,
                    (add_r.size.x - 28.0 - shortcut_reserve).max(4.0),
                    add_r.size.y,
                );
                emit_vertical_text(
                    ui_ctx,
                    "New Tab",
                    label_r,
                    12.5,
                    400,
                    AlignX::Left,
                    Token::TEXT_PRIMARY,
                    opacity,
                    z + 3,
                    primitives,
                    payloads,
                );
                if let Some(hint) = self.new_tab_shortcut_hint.as_deref()
                    && !hint.is_empty()
                    && add_r.size.x >= 120.0
                {
                    let hint_r =
                        Rect::new(add_r.max().x - 48.0, add_r.origin.y, 42.0, add_r.size.y);
                    emit_vertical_text(
                        ui_ctx,
                        hint,
                        hint_r,
                        11.0,
                        400,
                        AlignX::Right,
                        Token::TEXT_SECONDARY,
                        opacity,
                        z + 3,
                        primitives,
                        payloads,
                    );
                }
            }
            if !self.interaction_blocked {
                hits.push(
                    HitRegion::new(add_key, layer, u32::from(z + 3), add_r)
                        .with_cursor(CursorKind::Pointer),
                );
                focus_order.push(add_key);
            }
            a11y_children.push((
                add_key,
                A11yNode::new(Role::Button, "New Tab".to_owned(), add_r)
                    .clickable()
                    .disabled(self.interaction_blocked),
            ));

            if footer_reserve > 0.0 {
                let btn_h = TAB_STRIP_ACTION_BUTTON_WIDTH.min(raw_add_r.size.y);
                let btn_y = raw_add_r.origin.y + (raw_add_r.size.y - btn_h) * 0.5;
                let mut cursor_x = add_r.max().x + TAB_STRIP_ACTION_GAP;
                let mut motion_slot = 30u16;
                for (idx, action) in self.footer_actions.iter().enumerate() {
                    if idx > 0 {
                        let prev_sep =
                            matches!(self.footer_actions[idx - 1], TabStripAction::Separator);
                        let curr_sep = matches!(action, TabStripAction::Separator);
                        if !prev_sep && !curr_sep {
                            cursor_x += TAB_STRIP_ACTION_GAP;
                        }
                    }
                    match action {
                        TabStripAction::Separator => {
                            let div_h = TAB_STRIP_ACTION_DIVIDER_H.min(btn_h);
                            let div_r = Rect::new(
                                cursor_x + TAB_STRIP_ACTION_DIVIDER_GAP,
                                btn_y + (btn_h - div_h) * 0.5,
                                TAB_STRIP_ACTION_DIVIDER_W,
                                div_h,
                            );
                            primitives.push(emit_tab_strip_divider(div_r, z + 2, opacity));
                            cursor_x +=
                                TAB_STRIP_ACTION_DIVIDER_GAP * 2.0 + TAB_STRIP_ACTION_DIVIDER_W;
                        }
                        TabStripAction::NewTab { .. } => {
                            let btn_r =
                                Rect::new(cursor_x, btn_y, TAB_STRIP_ACTION_BUTTON_WIDTH, btn_h);
                            let icon = WidgetIcon::fluent(FluentIcon::Plus);
                            let key = workspace_tab_add_node(self.group_key);
                            let btn_out = emit_tab_strip_action_button(&TabStripActionButtonSpec {
                                node: key,
                                rect: btn_r,
                                icon: &icon,
                                icon_size: 13.0,
                                accessible_name: "New Tab",
                                control: self.custom_action_control_state(key, false),
                                toggled: false,
                                z: z + 2,
                                hit_layer: layer,
                                opacity,
                                motion_slot,
                                trigger_node: Some(key),
                                icon_color: Some(Token::TEXT_SECONDARY),
                            });
                            primitives.extend(btn_out.primitives);
                            icons.extend(btn_out.icons);
                            if let Some(mut hit) = btn_out.hit {
                                hit.z = u32::from(z + 3);
                                hits.push(hit);
                                focus_order.push(key);
                            }
                            if let Some(a11y) = btn_out.a11y {
                                a11y_children.push((key, a11y));
                            }
                            cursor_x += TAB_STRIP_ACTION_BUTTON_WIDTH;
                            motion_slot = motion_slot.saturating_add(1);
                        }
                        TabStripAction::TabListDropdown { accessible_name } => {
                            let btn_r =
                                Rect::new(cursor_x, btn_y, TAB_STRIP_ACTION_BUTTON_WIDTH, btn_h);
                            let icon = WidgetIcon::fluent(FluentIcon::ChevronDown);
                            let key = workspace_tab_add_dropdown_node(self.group_key);
                            let label = if accessible_name.is_empty() {
                                "New tab options"
                            } else {
                                accessible_name.as_str()
                            };
                            let btn_out = emit_tab_strip_action_button(&TabStripActionButtonSpec {
                                node: key,
                                rect: btn_r,
                                icon: &icon,
                                icon_size: 12.0,
                                accessible_name: label,
                                control: self.custom_action_control_state(key, false),
                                toggled: false,
                                z: z + 2,
                                hit_layer: layer,
                                opacity,
                                motion_slot,
                                trigger_node: Some(key),
                                icon_color: Some(Token::TEXT_SECONDARY),
                            });
                            primitives.extend(btn_out.primitives);
                            icons.extend(btn_out.icons);
                            if let Some(mut hit) = btn_out.hit {
                                hit.z = u32::from(z + 3);
                                hits.push(hit);
                                focus_order.push(key);
                            }
                            if let Some(a11y) = btn_out.a11y {
                                a11y_children.push((key, a11y));
                            }
                            cursor_x += TAB_STRIP_ACTION_BUTTON_WIDTH;
                            motion_slot = motion_slot.saturating_add(1);
                        }
                        TabStripAction::IconButton {
                            id,
                            icon,
                            accessible_name,
                            toggled,
                            disabled,
                            ..
                        } => {
                            let btn_r =
                                Rect::new(cursor_x, btn_y, TAB_STRIP_ACTION_BUTTON_WIDTH, btn_h);
                            let key = vertical_tab_footer_action_node(self.group_key, *id);
                            let btn_out = emit_tab_strip_action_button(&TabStripActionButtonSpec {
                                node: key,
                                rect: btn_r,
                                icon,
                                icon_size: 14.0,
                                accessible_name: accessible_name.as_str(),
                                control: self.custom_action_control_state(key, *disabled),
                                toggled: *toggled,
                                z: z + 2,
                                hit_layer: layer,
                                opacity,
                                motion_slot,
                                trigger_node: Some(key),
                                icon_color: Some(Token::TEXT_SECONDARY),
                            });
                            primitives.extend(btn_out.primitives);
                            icons.extend(btn_out.icons);
                            if let Some(mut hit) = btn_out.hit {
                                hit.z = u32::from(z + 3);
                                hits.push(hit);
                                focus_order.push(key);
                            }
                            if let Some(a11y) = btn_out.a11y {
                                a11y_children.push((key, a11y));
                            }
                            cursor_x += TAB_STRIP_ACTION_BUTTON_WIDTH;
                            motion_slot = motion_slot.saturating_add(1);
                        }
                    }
                }
            }
        }

        // 5. 原生 `+ | v` 下拉菜单按钮（展开态与悬停浮层带 1px 竖分隔线位于 `+ New Tab` 右侧，48dp 折叠态叠放于 `+` 正下方）。
        if let Some(drop_r) = layout.add_dropdown_button_rect {
            if !layout.collapsed_mode {
                let div_h = TAB_STRIP_ACTION_DIVIDER_H.min(drop_r.size.y);
                let div_r = Rect::new(
                    drop_r.origin.x - TAB_STRIP_ACTION_DIVIDER_GAP - TAB_STRIP_ACTION_DIVIDER_W,
                    drop_r.origin.y + (drop_r.size.y - div_h) * 0.5,
                    TAB_STRIP_ACTION_DIVIDER_W,
                    div_h,
                );
                primitives.push(emit_tab_strip_divider(div_r, z + 2, opacity));
            }
            let drop_key = workspace_tab_add_dropdown_node(self.group_key);
            let drop_icon = WidgetIcon::fluent(FluentIcon::ChevronDown);
            let drop_out = emit_tab_strip_action_button(&TabStripActionButtonSpec {
                node: drop_key,
                rect: drop_r,
                icon: &drop_icon,
                icon_size: 12.0,
                accessible_name: "New tab options",
                control: self.custom_action_control_state(drop_key, false),
                toggled: false,
                z: z + 2,
                hit_layer: layer,
                opacity,
                motion_slot: 4,
                trigger_node: Some(drop_key),
                icon_color: Some(Token::TEXT_PRIMARY),
            });
            primitives.extend(drop_out.primitives);
            icons.extend(drop_out.icons);
            if let Some(mut hit) = drop_out.hit {
                hit.z = u32::from(z + 3);
                hits.push(hit);
                focus_order.push(drop_key);
            }
            if let Some(a11y) = drop_out.a11y {
                a11y_children.push((drop_key, a11y));
            }
        }

        // 6. 右边缘调宽手柄（统一复用唯一分割条原语 `emit_splitter_bar`）。
        if let Some(edge_r) = layout.resize_edge_rect {
            let resize_key = vertical_tab_resize_edge_node(self.group_key);
            let width_now = f64::from(
                layout
                    .bounds
                    .size
                    .x
                    .clamp(VERTICAL_STRIP_MIN_WIDTH, VERTICAL_STRIP_MAX_WIDTH),
            );
            let desc = SplitterBarDesc::horizontal(edge_r)
                .with_align(SplitterLineAlign::EndEdge)
                .with_grip_style(SplitGripStyle::None)
                .with_idle_visible(false)
                .with_hit_layer(layer)
                .with_z(z + 4)
                .with_hit_z(u32::from(z + 5))
                .with_a11y_label("Resize vertical tab strip")
                .with_numeric_range(
                    width_now,
                    f64::from(VERTICAL_STRIP_MIN_WIDTH),
                    f64::from(VERTICAL_STRIP_MAX_WIDTH),
                    Some(8.0),
                )
                .with_value_text(format!("{width_now:.0} px"));
            let splitter_state = SplitterBarState {
                dragging: self.dragging_resize_edge,
                snapped: false,
                drag_origin: None,
            };
            let phase = if self.dragging_resize_edge {
                PointerPhase::Pressed
            } else if self.hovered_resize_edge {
                PointerPhase::Hovered
            } else {
                PointerPhase::Idle
            };
            let splitter_control = ControlState {
                phase,
                focused: self.focused_resize_edge,
                focus_visible: self.focused_resize_edge,
                disabled: self.interaction_blocked,
                selected: false,
            };
            let splitter_out = emit_splitter_bar(
                resize_key,
                &desc,
                splitter_state,
                splitter_control,
                SplitterBarTokens::standard(),
            );
            for mut prim in splitter_out.primitives {
                prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 4, opacity);
                primitives.push(prim);
            }
            if let Some(hit) = splitter_out.hit {
                hits.push(hit);
            }
            if let Some(a11y) = splitter_out.a11y {
                a11y_children.push((resize_key, a11y));
            }
            if splitter_out.focusable {
                focus_order.push(resize_key);
            }
            if let Some(fv) = splitter_out.focus_visual {
                *focus_visual = Some(fv);
            }
        }
    }
}

impl UiWidget for VerticalTabStripWidget {
    type State = ();

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::RovingGroup {
            orientation: unbound_input::RovingOrientation::Vertical,
            activation: unbound_input::RovingActivation::ManualActivate,
        };

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let w = if self.collapsed {
            VERTICAL_STRIP_COLLAPSED_WIDTH
        } else {
            self.flyout_width
                .clamp(VERTICAL_STRIP_MIN_WIDTH, VERTICAL_STRIP_MAX_WIDTH)
        };
        Vec2::new(w, 480.0)
    }

    fn reduce(
        &self,
        _state: &mut Self::State,
        _rect: Rect,
        _event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        WidgetReduceOutcome::ignored()
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        _control: ControlState,
        _state: &Self::State,
        ui_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let layout = VerticalTabStripLayout::compute(
            rect,
            &self.items,
            self.scroll_y,
            self.allow_add,
            self.add_dropdown,
            self.collapsed,
            self.show_top_slot,
            self.show_pin_toggle,
            self.show_tab_list_button,
        );

        let mut primitives = Vec::new();
        let mut payloads = Vec::new();
        let mut icons = Vec::new();
        let mut hits = Vec::new();
        let mut a11y_children = Vec::new();
        let mut focus_order = Vec::new();
        let mut focus_visual = None;
        let z = self.z;
        let opacity = self.opacity.clamp(0.0, 1.0);

        if !self.transparent_background {
            let mut bg = surface(rect, 0.0, Token::SURFACE_SUNKEN, z);
            bg.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, opacity);
            primitives.push(bg);
        }

        let mut right_border = surface(
            Rect::new(rect.max().x - 1.0, rect.origin.y, 1.0, rect.size.y),
            0.0,
            Token::DIVIDER,
            z + 1,
        );
        right_border.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 1, opacity);
        primitives.push(right_border);

        self.emit_strip_contents(
            ui_ctx,
            &layout,
            z,
            BUTTON_LAYER,
            &mut primitives,
            &mut payloads,
            &mut icons,
            &mut hits,
            &mut a11y_children,
            &mut focus_order,
            &mut focus_visual,
        );

        let mut strip_a11y = A11yNode::new(Role::TabList, "Vertical tabs", rect)
            .disabled(self.interaction_blocked)
            .with_focusable(!self.interaction_blocked)
            .with_size_of_set(self.items.len());
        if let Some(active_item) = self.items.iter().find(|it| it.active) {
            strip_a11y = strip_a11y.with_active_descendant(workspace_tab_card_node(
                self.group_key,
                active_item.slot_id,
            ));
        }

        let mut out = WidgetOutput {
            primitives,
            payloads,
            icons,
            a11y: Some(strip_a11y),
            sub_hits: hits.into(),
            sub_a11y: a11y_children.into(),
            focus_visual,
            ..Default::default()
        };
        let strip_scope = FocusScope::new(ScopeId::from_raw(self.group_key))
            .with_navigation(TabNavigationMode::Once)
            .with_roving(RovingPolicy::linear(RovingOrientation::Vertical, true));
        out.with_focus_scope(strip_scope, |o| {
            for key in focus_order {
                o.push_focus_node(FocusNode::new(FocusId::new(key)));
            }
        });

        out.scroll_areas.push(ScrollableArea::vertical(
            vertical_tab_scroll_area_node(self.group_key),
            layout.scroll_viewport_rect,
            layout.total_scroll_content_height,
            ScrollPersistence::Persist(self.persistence_key.clone()),
        ));

        // 折叠态鼠标悬停时通过 OverlaySurface(LayerTier::TransientPopup) + 应用内亚克力（ADR-0069）临时展开完整宽度。
        if self.collapsed && self.hover_flyout_open {
            let expanded_w = self
                .flyout_width
                .clamp(VERTICAL_STRIP_MIN_WIDTH, VERTICAL_STRIP_MAX_WIDTH);
            let flyout_rect = Rect::new(rect.origin.x, rect.origin.y, expanded_w, rect.size.y);
            let flyout_layout = VerticalTabStripLayout::compute(
                flyout_rect,
                &self.items,
                self.scroll_y,
                self.allow_add,
                self.add_dropdown,
                false,
                self.show_top_slot,
                self.show_pin_toggle,
                self.show_tab_list_button,
            );
            let flyout_key = vertical_tab_flyout_overlay_node(self.group_key);

            let mut ov_primitives = Vec::new();
            let mut ov_payloads = Vec::new();
            let mut ov_icons = Vec::new();
            let mut ov_hits = Vec::new();
            let mut ov_a11y = Vec::new();
            let mut ov_focus = Vec::new();
            let mut ov_focus_visual = None;

            self.emit_strip_contents(
                ui_ctx,
                &flyout_layout,
                1,
                unbound_input::HitLayer::TransientPopup,
                &mut ov_primitives,
                &mut ov_payloads,
                &mut ov_icons,
                &mut ov_hits,
                &mut ov_a11y,
                &mut ov_focus,
                &mut ov_focus_visual,
            );

            let mut overlay = OverlaySurface::popover(flyout_key, flyout_rect);
            overlay.primitives = ov_primitives;
            overlay.payloads = ov_payloads;
            overlay.icons = ov_icons;
            overlay.hits = ov_hits.into();
            overlay.a11y = ov_a11y.into();
            overlay.focus_visual = ov_focus_visual;
            let flyout_scope = FocusScope::new(ScopeId::from_raw(flyout_key))
                .with_navigation(TabNavigationMode::Once)
                .with_roving(RovingPolicy::linear(RovingOrientation::Vertical, true));
            overlay.begin_focus_scope(flyout_scope);
            for key in ov_focus {
                overlay.push_focus_node(FocusNode::new(FocusId::new(key)));
            }
            overlay.end_focus_scope();
            overlay.surface_chrome = Some(
                SurfaceChrome::overlay(flyout_rect, 0)
                    .with_node(flyout_key)
                    .with_radius(8.0)
                    .with_elevation(OverlayElevationTier::Flyout),
            );
            out.overlays.push(overlay);
        }

        out
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_vertical_text(
    ui_ctx: &mut TextCtx<'_>,
    text: &str,
    rect: Rect,
    font_size: f32,
    weight: u16,
    align_x: AlignX,
    color: Token,
    opacity: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<unbound_gpu::data::GpuPayload>,
) {
    let shaped =
        ui_ctx.shape_line_ellipsized(text, rect, font_size, weight, align_x, AlignY::Middle);
    glyphs_with_opacity(&shaped, color, opacity, z, primitives, payloads);
}

fn rgba_surface(
    rect: Rect,
    radius: f32,
    rgba: [u8; 4],
    z: u16,
    opacity: f32,
) -> GpuPrimitiveInstance {
    let mut prim = instance(
        rect,
        [radius; 4],
        Token::NONE,
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Background,
        z,
    );
    prim.fill_token_or_uv = pack_rgba8(rgba);
    prim.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
        PrimType::RoundedRect,
        BlendMode::Normal,
        PrimFlags::DIRECT_RGBA_FILL.bits(),
    );
    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, opacity);
    prim
}

fn rgba_outlined(
    rect: Rect,
    radius: f32,
    fill_rgba: [u8; 4],
    border_rgba: [u8; 4],
    border_width: f32,
    z: u16,
    opacity: f32,
) -> GpuPrimitiveInstance {
    let mut prim = instance(
        rect,
        [radius; 4],
        Token::NONE,
        Token::NONE,
        border_width,
        0.0,
        PrimType::RoundedRect,
        SubElement::Background,
        z,
    );
    prim.fill_token_or_uv = pack_rgba8(fill_rgba);
    prim.border_token_or_tex = pack_rgba8(border_rgba);
    prim.border_width = f16::f32_to_f16(border_width);
    let flags = PrimFlags::with_sub(
        SubElement::Background,
        PrimFlags(PrimFlags::DIRECT_RGBA_FILL.bits() | PrimFlags::DIRECT_RGBA_BORDER.bits()),
    );
    prim.prim_type_and_flags =
        GpuPrimitiveInstance::pack_type(PrimType::RoundedRect, BlendMode::Normal, flags.bits());
    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, opacity);
    prim
}

fn emit_close_glyph(
    close_rect: Rect,
    color: Token,
    z: u16,
    opacity: f32,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let cx = close_rect.origin.x + close_rect.size.x * 0.5;
    let cy = close_rect.origin.y + close_rect.size.y * 0.5;
    let min_dim = close_rect.size.x.min(close_rect.size.y);
    let half_span = (8.0_f32.min((min_dim - 6.0).max(3.5)).max(3.5)) * 0.5;
    for (start, end) in [
        (
            [cx - half_span, cy - half_span],
            [cx + half_span, cy + half_span],
        ),
        (
            [cx + half_span, cy - half_span],
            [cx - half_span, cy + half_span],
        ),
    ] {
        curve_stroke(start, end, 1.4, color, z, primitives, payloads);
        if let Some(prim) = primitives.last_mut() {
            prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, opacity);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace_chrome::{WorkspaceTabColorGroupTag, workspace_color_group_preset_rgba};

    fn emit_for_test(widget: &VerticalTabStripWidget, rect: Rect) -> WidgetOutput {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 0,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        widget.emit_laid_out(0, rect, ControlState::default(), &(), &mut ctx)
    }

    #[test]
    fn expanded_pinned_tabs_arrange_as_compact_grid_with_1px_divider() {
        let mut items = Vec::new();
        for i in 1..=6 {
            let mut item = WorkspaceTabVisualItem::new(i, format!("Pinned {i}"));
            item.pinned = true;
            items.push(item);
        }
        items.push(WorkspaceTabVisualItem::new(7, "Regular A"));

        let layout = VerticalTabStripLayout::compute(
            Rect::new(0.0, 0.0, 240.0, 720.0),
            &items,
            0.0,
            true,
            false,
            false,
            true,
            true,
            true,
        );
        assert!(!layout.collapsed_mode);
        assert!((4..=5).contains(&layout.pinned_columns));
        assert!(layout.tab_rects[0].origin.y == layout.tab_rects[1].origin.y);
        assert!(layout.tab_rects[5].origin.y > layout.tab_rects[0].origin.y);
        let div = layout
            .pinned_divider_rect
            .expect("pinned grid must have 1px divider below");
        assert!((div.size.y - 1.0).abs() < 0.01);
        assert!(div.origin.y > layout.tab_rects[5].max().y);
        assert!(layout.tab_rects[6].origin.y >= layout.scroll_viewport_rect.origin.y);
        assert!(layout.resize_edge_rect.is_some());
    }

    #[test]
    fn dual_state_new_tab_button_follows_last_tab_and_sticks_on_overflow() {
        let short_items = vec![
            WorkspaceTabVisualItem::new(1, "Alpha"),
            WorkspaceTabVisualItem::new(2, "Beta"),
        ];
        let short_layout = VerticalTabStripLayout::compute(
            Rect::new(0.0, 0.0, 240.0, 600.0),
            &short_items,
            0.0,
            true,
            false,
            false,
            true,
            true,
            true,
        );
        assert!(!short_layout.add_button_sticky);
        let short_add = short_layout.add_button_rect.expect("short add button");
        let short_div = short_layout.add_divider_rect.expect("short add divider");
        assert!(short_div.origin.y > short_layout.tab_rects[1].max().y);
        assert!(short_add.origin.y > short_div.max().y);
        assert!(
            short_add.max().y < 300.0,
            "non-overflowing New Tab button must follow last tab, not glue to bottom"
        );

        let long_items: Vec<WorkspaceTabVisualItem> = (1..=30)
            .map(|i| WorkspaceTabVisualItem::new(i, format!("Tab {i}")))
            .collect();
        let long_layout = VerticalTabStripLayout::compute(
            Rect::new(0.0, 0.0, 240.0, 400.0),
            &long_items,
            0.0,
            true,
            false,
            false,
            true,
            true,
            true,
        );
        assert!(long_layout.add_button_sticky);
        assert!(long_layout.max_scroll_y > 0.0);
        let long_add = long_layout.add_button_rect.expect("sticky add button");
        assert!(
            long_add.max().y >= 380.0,
            "overflowing New Tab button must stick to bottom of strip"
        );
        // 校验滚轮滚动钳制链。
        let scrolled = long_layout.apply_wheel_scroll(-120.0);
        assert!((scrolled - 120.0_f32.min(long_layout.max_scroll_y)).abs() < 0.01);
        assert_eq!(long_layout.apply_wheel_scroll(500.0), 0.0);
    }

    #[test]
    fn hover_expand_debounce_120ms_open_200ms_close_and_overlay_lock() {
        let mut hover = VerticalTabStripHoverState::new();
        assert!(!hover.flyout_open);

        // 指针进入 100ms (< 120ms)：不提前展开。
        assert!(!hover.advance(100.0, true, false));
        assert!(!hover.flyout_open);

        // 累计达到 120ms：展开亚克力浮层。
        assert!(hover.advance(25.0, true, false));
        assert!(hover.flyout_open);

        // 打开右键菜单或色彩组编辑气泡时指针移出 500ms：强制锁定绝不收起。
        assert!(!hover.advance(500.0, false, true));
        assert!(hover.flyout_open);
        assert!(hover.locked_by_overlay);

        // 释放锁定后指针移出 150ms (< 200ms)：仍保持展开。
        assert!(!hover.advance(150.0, false, false));
        assert!(hover.flyout_open);

        // 累计离开达 200ms：平滑收起。
        assert!(hover.advance(60.0, false, false));
        assert!(!hover.flyout_open);
    }

    #[test]
    fn collapsed_mode_uses_48dp_single_column_and_emits_acrylic_overlay_on_hover() {
        let mut p1 = WorkspaceTabVisualItem::new(1, "Pin 1");
        p1.pinned = true;
        let mut p2 = WorkspaceTabVisualItem::new(2, "Pin 2");
        p2.pinned = true;
        let r1 = WorkspaceTabVisualItem::new(3, "Tab 3");

        let mut widget = VerticalTabStripWidget::new(100, vec![p1, p2, r1]);
        widget.collapsed = true;
        widget.is_pinned = false;
        widget.hover_flyout_open = true;
        widget.flyout_width = 240.0;

        let layout = VerticalTabStripLayout::compute(
            Rect::new(0.0, 0.0, VERTICAL_STRIP_COLLAPSED_WIDTH, 720.0),
            &widget.items,
            0.0,
            true,
            false,
            true,
            true,
            true,
            true,
        );
        assert_eq!(layout.pinned_columns, 1);
        assert!(layout.tab_rects[1].origin.y > layout.tab_rects[0].origin.y);
        assert!(layout.resize_edge_rect.is_none());

        let out = emit_for_test(
            &widget,
            Rect::new(0.0, 0.0, VERTICAL_STRIP_COLLAPSED_WIDTH, 720.0),
        );
        assert_eq!(out.scroll_areas.len(), 1);
        assert!(matches!(
            out.scroll_areas[0].persistence,
            ScrollPersistence::Persist(_)
        ));
        // 默认启用 `show_tab_list_button = true` 时，折叠窄条顶部渲染居中 `28×28` 单色 `ChevronDown` 入口图标。
        assert!(
            out.icons
                .iter()
                .any(|ic| ic.source == IconSource::fluent(FluentIcon::ChevronDown))
        );
        assert_eq!(out.overlays.len(), 1);
        let overlay = &out.overlays[0];
        assert_eq!(overlay.kind, crate::overlay::OverlayKind::Popover);
        assert!((overlay.bounds.size.x - 240.0).abs() < 0.01);
        let chrome = overlay
            .surface_chrome
            .expect("hover flyout must attach SurfaceChrome::overlay");
        assert!(
            chrome
                .resolve(crate::SurfaceContext::default().with_supports_backdrop(true))
                .backdrop
                .is_some()
        );
        // 未固定悬停浮层右上角必须渲染 `Pin` 矢量图钉图标。
        assert!(
            overlay
                .icons
                .iter()
                .any(|ic| ic.source == IconSource::fluent(FluentIcon::Pin))
        );
    }

    #[test]
    fn inactive_rows_are_transparent_and_close_button_reveals_only_on_active_or_hover() {
        let mut t1 = WorkspaceTabVisualItem::new(1, "ActiveTab");
        t1.active = true;
        let t2 = WorkspaceTabVisualItem::new(2, "InactiveTab");
        let mut p1 = WorkspaceTabVisualItem::new(3, "PinnedTab");
        p1.pinned = true;

        let mut widget = VerticalTabStripWidget::new(300, vec![p1, t1, t2]);
        let out_idle = emit_for_test(&widget, Rect::new(0.0, 0.0, 240.0, 500.0));
        // 空闲态仅激活页(1)显示关闭钮，非激活页(2)与固定页(3)不发射关闭钮热区。
        assert!(
            out_idle
                .sub_hits
                .iter()
                .any(|h| h.node == workspace_tab_close_node(300, 1))
        );
        assert!(
            !out_idle
                .sub_hits
                .iter()
                .any(|h| h.node == workspace_tab_close_node(300, 2))
        );
        assert!(
            !out_idle
                .sub_hits
                .iter()
                .any(|h| h.node == workspace_tab_close_node(300, 3))
        );

        // 悬停非激活页(2)时渐显关闭钮。
        widget.hovered_slot_id = Some(2);
        let out_hover = emit_for_test(&widget, Rect::new(0.0, 0.0, 240.0, 500.0));
        assert!(
            out_hover
                .sub_hits
                .iter()
                .any(|h| h.node == workspace_tab_close_node(300, 2))
        );
        // 固定页即使被悬停也绝不显示关闭钮。
        widget.hovered_slot_id = Some(3);
        let out_pin_hover = emit_for_test(&widget, Rect::new(0.0, 0.0, 240.0, 500.0));
        assert!(
            !out_pin_hover
                .sub_hits
                .iter()
                .any(|h| h.node == workspace_tab_close_node(300, 3))
        );
    }

    #[test]
    fn pinned_icon_badge_suppresses_initial_letter_double_draw() {
        let mut with_icon = WorkspaceTabVisualItem::new(1, "Alpha")
            .with_icon_badge(Some((FluentIcon::Globe, Some(Token::PRIMARY))));
        with_icon.pinned = true;

        let mut widget = VerticalTabStripWidget::new(310, vec![with_icon]);
        widget.allow_add = false;
        widget.show_top_slot = false;
        widget.show_pin_toggle = false;

        let out = emit_for_test(&widget, Rect::new(0.0, 0.0, 240.0, 400.0));
        assert!(
            out.icons
                .iter()
                .any(|ic| ic.source == IconSource::fluent(FluentIcon::Globe))
        );
        // 固定方块带图标徽标时不得发射任何文字字形图元（零首字母重影）。
        assert!(
            !out.primitives
                .iter()
                .any(|p| p.prim_type() == PrimType::Glyph),
            "pinned tile with icon_badge must not double-draw initial letter glyph"
        );
    }

    #[test]
    fn color_group_vertical_pill_quick_actions_3px_bar_and_slow_drag_merge_ring() {
        let dark_teal = workspace_color_group_preset_rgba(1, true);
        let cg = WorkspaceTabColorGroupTag {
            color_group_id: 9,
            title: "Docs".to_owned(),
            rgba: dark_teal,
            collapsed: false,
        };
        let mut t1 = WorkspaceTabVisualItem::new(1, "Spec").with_color_group(Some(cg.clone()));
        t1.active = true;
        let t2 = WorkspaceTabVisualItem::new(2, "Notes").with_color_group(Some(cg));
        let t3 = WorkspaceTabVisualItem::new(3, "Solo");

        let mut widget = VerticalTabStripWidget::new(320, vec![t1, t2, t3]);
        let preview_rgba = workspace_color_group_preset_rgba(6, false);
        widget.group_merge_preview = Some(WorkspaceGroupMergePreview {
            dragged_slot_id: 2,
            target_slot_id: 3,
            rgba: preview_rgba,
        });

        let layout = VerticalTabStripLayout::compute(
            Rect::new(0.0, 0.0, 240.0, 600.0),
            &widget.items,
            0.0,
            true,
            false,
            false,
            true,
            true,
            true,
        );
        assert_eq!(layout.color_group_headers.len(), 1);
        assert_eq!(layout.color_group_bars.len(), 1);
        assert!(
            (layout.color_group_bars[0].0.size.x - VERTICAL_COLOR_GROUP_BAR_WIDTH).abs() < 0.01
        );
        let ctrl = layout.color_group_controls[0];
        assert!(
            ctrl.pill_rect.size.x < 160.0,
            "pill must be compact, not full-width"
        );
        assert!(ctrl.add_button_rect.is_some());
        assert!(ctrl.edit_button_rect.is_some());

        let out = emit_for_test(&widget, Rect::new(0.0, 0.0, 240.0, 600.0));
        assert!(
            out.sub_hits
                .iter()
                .any(|h| h.node == workspace_color_group_add_node(320, 9))
        );
        assert!(
            out.sub_hits
                .iter()
                .any(|h| h.node == workspace_color_group_edit_node(320, 9))
        );
        assert!(
            out.icons.iter().any(|cmd| matches!(
                cmd.source,
                IconSource::Fluent {
                    icon: FluentIcon::ChevronDown,
                    ..
                }
            ) && cmd.direct_color.is_some()),
            "expanded vertical color group pill must emit vector FluentIcon::ChevronDown with direct contrast color"
        );
        let packed_preview = pack_rgba8(preview_rgba);
        let preview_prims: Vec<_> = out
            .primitives
            .iter()
            .filter(|p| p.border_token_or_tex == packed_preview)
            .collect();
        assert_eq!(
            preview_prims.len(),
            2,
            "dual-tab group_merge_preview must emit 2px outline for both dragged and target rows"
        );
        let r2 = layout.tab_rects[1];
        let r3 = layout.tab_rects[2];
        assert!(
            preview_prims
                .iter()
                .any(|p| (p.local_pos[1] - r2.origin.y).abs() < 0.5)
        );
        assert!(
            preview_prims
                .iter()
                .any(|p| (p.local_pos[1] - r3.origin.y).abs() < 0.5)
        );
    }

    #[test]
    fn color_group_collapse_hides_member_tabs_and_preserves_active_accent() {
        let cg = WorkspaceTabColorGroupTag {
            color_group_id: 9,
            title: "Docs".to_owned(),
            rgba: [59, 130, 246, 255],
            collapsed: true,
        };
        let mut t1 = WorkspaceTabVisualItem::new(1, "Spec").with_color_group(Some(cg.clone()));
        t1.active = true;
        let t2 = WorkspaceTabVisualItem::new(2, "Notes").with_color_group(Some(cg));

        let layout = VerticalTabStripLayout::compute(
            Rect::new(0.0, 0.0, 240.0, 600.0),
            &[t1, t2],
            0.0,
            true,
            false,
            false,
            false,
            false,
            false,
        );
        assert_eq!(layout.color_group_headers.len(), 1);
        assert!(layout.color_group_headers[0].contains_active);
        assert_eq!(layout.tab_rects[0], Rect::ZERO);
        assert_eq!(layout.tab_rects[1], Rect::ZERO);
    }

    #[test]
    fn vertical_tab_strip_does_not_emit_2px_insert_indicator_line() {
        let widget = VerticalTabStripWidget::new(
            200,
            vec![
                WorkspaceTabVisualItem::new(1, "Alpha"),
                WorkspaceTabVisualItem::new(2, "Beta"),
            ],
        );
        let out = emit_for_test(&widget, Rect::new(0.0, 0.0, 240.0, 600.0));
        assert!(
            !out.primitives
                .iter()
                .any(|p| (p.size[1] - 2.0).abs() < 0.01 && p.size[0] > 100.0)
        );
    }

    #[test]
    fn vertical_tab_item_opacity_and_icon_badge_propagate() {
        let item = WorkspaceTabVisualItem::new(1, "Alpha")
            .with_opacity(0.45)
            .with_icon_badge(Some((FluentIcon::Lock, Some(Token::ACCENT))));
        assert!((item.opacity - 0.45).abs() < 0.001);
        let widget = VerticalTabStripWidget::new(201, vec![item]);
        let out = emit_for_test(&widget, Rect::new(0.0, 0.0, 240.0, 600.0));
        let lock_icon = out
            .icons
            .iter()
            .find(|ic| ic.source == IconSource::fluent(FluentIcon::Lock))
            .expect("Lock icon badge must be emitted");
        assert!((lock_icon.options.opacity - 1.0).abs() < 0.001);
        assert_eq!(lock_icon.options.color, Token::ACCENT);
        // 展开态顶部取消固定矢量按钮必须发射（旧左上角菜单钮已移除）。
        assert!(
            out.icons
                .iter()
                .any(|ic| ic.source == IconSource::fluent(FluentIcon::Unpin))
        );
    }

    #[test]
    fn vertical_tab_item_border_highlight_propagates() {
        let item =
            WorkspaceTabVisualItem::new(2, "Highlight").with_border_highlight(Some(Token::PRIMARY));
        assert_eq!(item.border_highlight, Some(Token::PRIMARY));
        let widget = VerticalTabStripWidget::new(202, vec![item]);
        let out = emit_for_test(&widget, Rect::new(0.0, 0.0, 240.0, 600.0));
        assert!(out.primitives.iter().any(|p| {
            p.prim_type() == PrimType::RoundedRect
                && p.border_token_or_tex == u32::from(Token::PRIMARY.raw())
        }));
    }

    #[test]
    fn vertical_tab_strip_emits_effective_icon_for_fluent_color_and_duotone_with_stable_shape() {
        use unbound_gpu::data::PrimType;
        use unbound_icons::{DuotonePreset, FluentColorIcon, IconAtlas, IconSource};
        use unbound_text::{GlyphCache, TextEngine};

        use crate::PointerPhase;
        use crate::icon_renderer::IconEmitContext;

        let mut pinned_color =
            WorkspaceTabVisualItem::new(1, "Pinned").with_icon(FluentColorIcon::Folder);
        pinned_color.pinned = true;
        let regular_color =
            WorkspaceTabVisualItem::new(2, "Settings").with_icon(FluentColorIcon::Settings);
        let regular_duotone =
            WorkspaceTabVisualItem::new(3, "Nav").with_icon(DuotonePreset::NavigationPane);

        assert_eq!(
            regular_color.effective_icon(),
            WidgetIcon::fluent_color(FluentColorIcon::Settings)
        );
        assert_eq!(
            regular_duotone.effective_icon(),
            WidgetIcon::duotone_source(DuotonePreset::NavigationPane)
        );

        let widget =
            VerticalTabStripWidget::new(300, vec![pinned_color, regular_color, regular_duotone]);
        let rect = Rect::new(0.0, 0.0, 240.0, 420.0);

        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);
        let mut engine = TextEngine::new();
        let mut cache = GlyphCache::new();

        let mut prim_counts = Vec::with_capacity(24);
        let mut icon_counts = Vec::with_capacity(24);
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let ctrl = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        let mut text_ctx = TextCtx {
                            engine: &mut engine,
                            cache: &mut cache,
                            atlas_clock: 1,
                            raster_scale: 1.0,
                            caret_blink_visible: true,
                        };
                        let state = ();
                        let mut out = widget.emit_laid_out(300, rect, ctrl, &state, &mut text_ctx);
                        icon_counts.push(out.icons.len());
                        assert_eq!(out.icons.len(), 6);
                        assert!(
                            out.icons
                                .iter()
                                .any(|c| c.source
                                    == IconSource::fluent_color(FluentColorIcon::Folder))
                        );
                        assert!(out.icons.iter().any(
                            |c| c.source == IconSource::fluent_color(FluentColorIcon::Settings)
                        ));
                        assert!(out.icons.iter().any(
                            |c| c.source == IconSource::duotone(DuotonePreset::NavigationPane)
                        ));

                        IconEmitContext::new(&mut atlas, 1.0).resolve_widget_output(
                            &mut out,
                            &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
                        );
                        prim_counts.push(out.primitives.len());
                        let image_count = out
                            .primitives
                            .iter()
                            .filter(|p| p.prim_type() == PrimType::Image)
                            .count();
                        assert_eq!(image_count, 2);
                    }
                }
            }
        }
        assert!(icon_counts.iter().all(|&c| c == 6));
        assert!(prim_counts.iter().all(|&c| c == prim_counts[0]));
    }

    #[test]
    fn vertical_tab_strip_hover_steady_state_boundary_and_anchor_queries() {
        // 1. 折叠态悬停展开防抖稳态边界：未满 120ms 返回未就绪，完成 120ms 返回就绪，离开进入 200ms 收起计数时返回未就绪。
        let mut hover = VerticalTabStripHoverState::new();
        assert!(!hover.is_expand_steady());

        assert!(!hover.advance(60.0, true, false));
        assert!(!hover.is_expand_steady());
        assert!(!hover.advance(59.5, true, false));
        assert!(!hover.is_expand_steady());

        assert!(hover.advance(0.5, true, false));
        assert!(hover.flyout_open);
        assert!(hover.is_expand_steady());

        // 指针离开进入 200ms 收起防抖期，未关闭前即应抑制新弹卡。
        assert!(!hover.advance(50.0, false, false));
        assert!(hover.flyout_open);
        assert!(!hover.is_expand_steady());

        // 指针重新进入重置收起计时，恢复稳态。
        assert!(!hover.advance(16.0, true, false));
        assert!(hover.is_expand_steady());

        // 浮层锁定时即使指针离开也不进入收起计时，保持稳态。
        assert!(!hover.advance(100.0, false, true));
        assert!(hover.is_expand_steady());

        hover.force_close();
        assert!(!hover.is_expand_steady());
        hover.force_open();
        assert!(hover.is_expand_steady());

        // 2. 展开态与折叠态单项稳定 ID 锚点查询及折叠色彩组/滚动裁剪。
        let group_tag = WorkspaceTabColorGroupTag {
            color_group_id: 9,
            title: "Docs".to_owned(),
            rgba: workspace_color_group_preset_rgba(0, true),
            collapsed: true,
        };
        let mut pinned = WorkspaceTabVisualItem::new(10, "Pinned");
        pinned.pinned = true;
        let regular = WorkspaceTabVisualItem::new(20, "Regular");
        let hidden_group_member =
            WorkspaceTabVisualItem::new(30, "Hidden").with_color_group(Some(group_tag));
        let mut widget =
            VerticalTabStripWidget::new(777, vec![pinned, regular, hidden_group_member]);

        assert_eq!(
            widget.tab_anchor_node(20),
            Some(workspace_tab_card_node(777, 20))
        );
        assert_eq!(widget.tab_anchor_node(999), None);

        let expanded_bounds = Rect::new(0.0, 0.0, 240.0, 360.0);
        assert!(widget.is_expand_steady(None));
        assert!(widget.is_expand_steady(Some(&VerticalTabStripHoverState::new())));

        let pinned_rect = widget
            .tab_anchor_rect(expanded_bounds, 10)
            .expect("pinned tile rect");
        let regular_rect = widget
            .tab_anchor_rect(expanded_bounds, 20)
            .expect("regular row rect");
        assert!(regular_rect.origin.y > pinned_rect.max().y);
        assert_eq!(widget.tab_anchor_rect(expanded_bounds, 30), None);
        assert_eq!(widget.tab_anchor_rect(expanded_bounds, 999), None);

        // 滚出视口后返回 None。
        widget.scroll_y = 200.0;
        let overflow_bounds = Rect::new(0.0, 0.0, 240.0, 140.0);
        assert_eq!(widget.tab_anchor_rect(overflow_bounds, 20), None);
        widget.scroll_y = 0.0;

        // 折叠态未展开浮层时：稳态为 false，锚点落在 48dp 窄条内。
        let collapsed_bounds = Rect::new(0.0, 0.0, VERTICAL_STRIP_COLLAPSED_WIDTH, 360.0);
        widget.collapsed = true;
        widget.hover_flyout_open = false;
        assert!(!widget.is_expand_steady(None));
        let collapsed_rect = widget
            .tab_anchor_rect(collapsed_bounds, 20)
            .expect("collapsed strip item rect");
        assert!(collapsed_rect.size.x <= VERTICAL_STRIP_COLLAPSED_WIDTH);

        // 折叠态打开悬停浮层：未达 120ms 稳态前仍返回 false；达到 120ms 稳态后返回 true 且矩形对齐展开浮层宽度。
        widget.hover_flyout_open = true;
        let mut pending_hover = VerticalTabStripHoverState::new();
        pending_hover.advance(80.0, true, false);
        assert!(!widget.is_expand_steady(Some(&pending_hover)));

        pending_hover.advance(40.0, true, false);
        assert!(widget.is_expand_steady(Some(&pending_hover)));
        let flyout_rect = widget
            .tab_anchor_rect(collapsed_bounds, 20)
            .expect("flyout expanded item rect");
        assert!(flyout_rect.size.x > VERTICAL_STRIP_COLLAPSED_WIDTH);
    }

    #[test]
    fn transparent_background_omits_docked_solid_fill_keeps_divider_and_preserves_acrylic_flyout() {
        let items = vec![
            WorkspaceTabVisualItem::new(1, "Alpha"),
            WorkspaceTabVisualItem::new(2, "Beta"),
        ];
        let docked_rect = Rect::new(0.0, 0.0, 240.0, 600.0);

        // 默认关闭透底：停靠态必须回退全宽 Token::SURFACE_SUNKEN 实底并保留右侧 1px 分割线。
        let solid_widget = VerticalTabStripWidget::new(401, items.clone());
        assert!(!solid_widget.transparent_background);
        let solid_out = emit_for_test(&solid_widget, docked_rect);
        assert!(
            solid_out.primitives.iter().any(|p| {
                p.fill_token_or_uv == u32::from(Token::SURFACE_SUNKEN.raw())
                    && (p.size[0] - docked_rect.size.x).abs() < 0.01
                    && (p.size[1] - docked_rect.size.y).abs() < 0.01
            }),
            "default docked strip must emit full-width SURFACE_SUNKEN solid background"
        );
        assert!(
            solid_out.primitives.iter().any(|p| {
                p.fill_token_or_uv == u32::from(Token::DIVIDER.raw())
                    && (p.size[0] - 1.0).abs() < 0.01
                    && (p.local_pos[0] - (docked_rect.max().x - 1.0)).abs() < 0.01
                    && (p.size[1] - docked_rect.size.y).abs() < 0.01
            }),
            "default docked strip must emit right 1px DIVIDER"
        );

        // 开启透底：停靠态不得包含任何全宽 SURFACE_SUNKEN 实底，仍保留右侧 1px 分割线。
        let transparent_widget =
            VerticalTabStripWidget::new(402, items.clone()).with_transparent_background(true);
        assert!(transparent_widget.transparent_background);
        let transparent_out = emit_for_test(&transparent_widget, docked_rect);
        assert!(
            !transparent_out
                .primitives
                .iter()
                .any(|p| p.fill_token_or_uv == u32::from(Token::SURFACE_SUNKEN.raw())),
            "transparent docked strip must omit SURFACE_SUNKEN solid fill"
        );
        assert!(
            transparent_out.primitives.iter().any(|p| {
                p.fill_token_or_uv == u32::from(Token::DIVIDER.raw())
                    && (p.size[0] - 1.0).abs() < 0.01
                    && (p.local_pos[0] - (docked_rect.max().x - 1.0)).abs() < 0.01
                    && (p.size[1] - docked_rect.size.y).abs() < 0.01
            }),
            "transparent docked strip must retain right 1px DIVIDER"
        );

        // 折叠态悬停浮层：无论 transparent_background 取何值均经 SurfaceChrome::overlay（8dp 圆角 + Flyout 阴影）渲染。
        let collapsed_rect = Rect::new(0.0, 0.0, VERTICAL_STRIP_COLLAPSED_WIDTH, 600.0);
        for transparent in [false, true] {
            let mut flyout_widget = VerticalTabStripWidget::new(403, items.clone())
                .with_transparent_background(transparent);
            flyout_widget.collapsed = true;
            flyout_widget.is_pinned = false;
            flyout_widget.hover_flyout_open = true;
            flyout_widget.flyout_width = 240.0;

            let out = emit_for_test(&flyout_widget, collapsed_rect);
            assert_eq!(out.overlays.len(), 1);
            let overlay = &out.overlays[0];
            assert_eq!(overlay.kind, crate::overlay::OverlayKind::Popover);
            assert!(
                overlay.backdrop.is_none(),
                "hover flyout must not emit standalone BackdropRequest when transparent_background={transparent}"
            );
            let chrome = overlay
                .surface_chrome
                .expect("hover flyout must emit SurfaceChrome::overlay");
            assert_eq!(chrome.role, crate::surface_chrome::SurfaceRole::Overlay);
            assert_eq!(chrome.corner_radii, [8.0; 4]);
            assert_eq!(
                chrome.elevation_shadow,
                OverlayElevationTier::Flyout.shadow_radius()
            );
            assert!((chrome.rect.size.x - 240.0).abs() < 0.01);

            let mut acrylic = crate::SceneCollector::default();
            acrylic.set_surface_context(
                crate::surface_chrome::SurfaceContext::default().with_supports_backdrop(true),
            );
            acrylic.push(403, out);
            assert_eq!(
                acrylic.backdrops.len(),
                1,
                "hover flyout must emit acrylic backdrop in SceneCollector when transparent_background={transparent}"
            );
        }
    }

    #[test]
    fn pin_toggle_uses_unpin_and_pin_icons_with_aligned_a11y_labels() {
        let items = vec![WorkspaceTabVisualItem::new(1, "Alpha")];
        let rect = Rect::new(0.0, 0.0, 240.0, 500.0);
        let group_key = 410;
        let pin_node = vertical_tab_pin_toggle_node(group_key);

        // 固定展开态：渲染 FluentIcon::Unpin，禁用旧 ChevronsLeft，a11y 标签对齐取消固定语义。
        let pinned_widget = VerticalTabStripWidget::new(group_key, items.clone());
        assert!(pinned_widget.is_pinned);
        let pinned_out = emit_for_test(&pinned_widget, rect);
        assert!(
            pinned_out
                .icons
                .iter()
                .any(|ic| ic.source == IconSource::fluent(FluentIcon::Unpin))
        );
        assert!(
            !pinned_out
                .icons
                .iter()
                .any(|ic| ic.source == IconSource::fluent(FluentIcon::ChevronsLeft))
        );
        let pinned_a11y = pinned_out
            .sub_a11y
            .iter()
            .find(|(k, _)| *k == pin_node)
            .map(|(_, node)| node.label.as_str());
        assert_eq!(pinned_a11y, Some("Unpin vertical tabs"));

        // 未固定态：维持 FluentIcon::Pin 与 "Pin vertical tabs"。
        let mut unpinned_widget = VerticalTabStripWidget::new(group_key, items);
        unpinned_widget.is_pinned = false;
        let unpinned_out = emit_for_test(&unpinned_widget, rect);
        assert!(
            unpinned_out
                .icons
                .iter()
                .any(|ic| ic.source == IconSource::fluent(FluentIcon::Pin))
        );
        let unpinned_a11y = unpinned_out
            .sub_a11y
            .iter()
            .find(|(k, _)| *k == pin_node)
            .map(|(_, node)| node.label.as_str());
        assert_eq!(unpinned_a11y, Some("Pin vertical tabs"));
    }

    #[test]
    fn vertical_add_dropdown_expanded_and_flyout_layout_and_hover_focus_fill() {
        let items = vec![WorkspaceTabVisualItem::new(1, "Alpha")];
        let rect = Rect::new(0.0, 0.0, 240.0, 500.0);
        let layout =
            VerticalTabStripLayout::compute(rect, &items, 0.0, true, true, false, true, true, true);
        let add_r = layout.add_button_rect.expect("add button rect");
        let drop_r = layout
            .add_dropdown_button_rect
            .expect("expanded add dropdown button rect");

        // 展开态 `| v` 按钮位于 `+ New Tab` 行右侧，二者不重叠且同行垂直居中。
        let divider_span = TAB_STRIP_ACTION_DIVIDER_GAP * 2.0 + TAB_STRIP_ACTION_DIVIDER_W;
        assert!((drop_r.origin.x - (add_r.max().x + divider_span)).abs() < 0.01);
        assert_eq!(add_r.intersect(&drop_r).area(), 0.0);
        assert!(drop_r.origin.y >= add_r.origin.y && drop_r.max().y <= add_r.max().y);

        let group_key = 420u64;
        let drop_key = workspace_tab_add_dropdown_node(group_key);
        let hover_fill = u32::from(ButtonVariant::Icon.tokens().fill_hover.raw());
        let has_drop_hover_fill = |out: &WidgetOutput| {
            out.primitives.iter().any(|p| {
                p.fill_token_or_uv == hover_fill
                    && (p.local_pos[0] - drop_r.origin.x).abs() < 0.01
                    && (p.local_pos[1] - drop_r.origin.y).abs() < 0.01
                    && (p.size[0] - drop_r.size.x).abs() < 0.01
                    && (p.size[1] - drop_r.size.y).abs() < 0.01
            })
        };

        // 常态：不得绘制 Token::HOVER 实心灰底，且 24 态图元数恒定。
        let mut widget =
            VerticalTabStripWidget::new(group_key, items.clone()).with_add_dropdown(true);
        let idle_out = emit_for_test(&widget, rect);
        assert!(!has_drop_hover_fill(&idle_out));
        assert!(idle_out.sub_hits.iter().any(|h| h.node == drop_key));

        // 悬停态：必须绘制交互底色。
        widget.hovered_action_node = Some(drop_key);
        let hover_out = emit_for_test(&widget, rect);
        assert!(has_drop_hover_fill(&hover_out));
        assert_eq!(idle_out.primitives.len(), hover_out.primitives.len());

        // 按压态：必须绘制按压底色且图元数恒定。
        let pressed_fill = u32::from(ButtonVariant::Icon.tokens().fill_pressed.raw());
        let has_drop_pressed_fill = |out: &WidgetOutput| {
            out.primitives.iter().any(|p| {
                p.fill_token_or_uv == pressed_fill
                    && (p.local_pos[0] - drop_r.origin.x).abs() < 0.01
                    && (p.local_pos[1] - drop_r.origin.y).abs() < 0.01
                    && (p.size[0] - drop_r.size.x).abs() < 0.01
                    && (p.size[1] - drop_r.size.y).abs() < 0.01
            })
        };
        widget.hovered_action_node = None;
        widget.pressed_action_node = Some(drop_key);
        let pressed_out = emit_for_test(&widget, rect);
        assert!(has_drop_pressed_fill(&pressed_out));
        assert_eq!(idle_out.primitives.len(), pressed_out.primitives.len());

        // 焦点态：保持透明底色与恒定图元数。
        widget.pressed_action_node = None;
        widget.focused_action_node = Some(drop_key);
        let focus_out = emit_for_test(&widget, rect);
        assert!(!has_drop_hover_fill(&focus_out));
        assert_eq!(idle_out.primitives.len(), focus_out.primitives.len());

        // 悬停亚克力展开浮层同样在 `+ New Tab` 右侧渲染 `| v` 且绑定统一节点键。
        let mut flyout_widget =
            VerticalTabStripWidget::new(group_key, items).with_add_dropdown(true);
        flyout_widget.collapsed = true;
        flyout_widget.is_pinned = false;
        flyout_widget.hover_flyout_open = true;
        let collapsed_rect = Rect::new(0.0, 0.0, VERTICAL_STRIP_COLLAPSED_WIDTH, 500.0);
        let eff_layout = flyout_widget.effective_layout(collapsed_rect);
        let flyout_drop_r = eff_layout
            .add_dropdown_button_rect
            .expect("hover flyout must export add_dropdown_button_rect");
        let flyout_add_r = eff_layout.add_button_rect.expect("flyout add button rect");
        assert!(flyout_drop_r.origin.x > flyout_add_r.max().x);
        let flyout_out = emit_for_test(&flyout_widget, collapsed_rect);
        let overlay = flyout_out
            .overlays
            .first()
            .expect("hover flyout overlay must exist");
        assert!(
            overlay.hits.iter().any(|h| h.node == drop_key),
            "hover flyout must bind workspace_tab_add_dropdown_node"
        );
    }

    #[test]
    fn vertical_48dp_collapsed_add_dropdown_stacks_28x28_below_plus_button() {
        let items = vec![
            WorkspaceTabVisualItem::new(1, "Alpha"),
            WorkspaceTabVisualItem::new(2, "Beta"),
        ];
        let collapsed_rect = Rect::new(0.0, 0.0, VERTICAL_STRIP_COLLAPSED_WIDTH, 480.0);
        let layout = VerticalTabStripLayout::compute(
            collapsed_rect,
            &items,
            0.0,
            true,
            true,
            true,
            true,
            true,
            true,
        );
        let add_r = layout.add_button_rect.expect("collapsed add button");
        let drop_r = layout
            .add_dropdown_button_rect
            .expect("collapsed 28x28 dropdown button");

        assert!((drop_r.size.x - 28.0).abs() < 0.01);
        assert!((drop_r.size.y - 28.0).abs() < 0.01);
        assert!((drop_r.origin.y - (add_r.max().y + 4.0)).abs() < 0.01);
        assert!(drop_r.origin.x >= collapsed_rect.origin.x);
        assert!(drop_r.max().x <= collapsed_rect.max().x);
        assert!(drop_r.max().y <= collapsed_rect.max().y);
        assert_eq!(add_r.intersect(&drop_r).area(), 0.0);

        // 溢出吸底态下 `28×28` 下拉按钮仍不越出底部边界且保持紧跟 `+` 正下方。
        let many_items: Vec<_> = (1..=30)
            .map(|i| WorkspaceTabVisualItem::new(i, format!("Tab {i}")))
            .collect();
        let sticky_layout = VerticalTabStripLayout::compute(
            collapsed_rect,
            &many_items,
            0.0,
            true,
            true,
            true,
            true,
            true,
            true,
        );
        assert!(sticky_layout.add_button_sticky);
        let sticky_add = sticky_layout.add_button_rect.expect("sticky add button");
        let sticky_drop = sticky_layout
            .add_dropdown_button_rect
            .expect("sticky collapsed dropdown button");
        assert!((sticky_drop.origin.y - (sticky_add.max().y + 4.0)).abs() < 0.01);
        assert!(sticky_drop.max().y <= collapsed_rect.max().y);

        let group_key = 777u64;
        let drop_key = workspace_tab_add_dropdown_node(group_key);
        let mut widget = VerticalTabStripWidget::new(group_key, items).with_add_dropdown(true);
        widget.collapsed = true;
        widget.is_pinned = false;
        let out = emit_for_test(&widget, collapsed_rect);
        assert!(out.sub_hits.iter().any(|h| h.node == drop_key));
    }

    #[test]
    fn header_and_footer_actions_emit_4px_radii_and_pressed_feedback() {
        const HDR_ID: u64 = 71;
        const FTR_ID: u64 = 72;
        let group_key = 9009u64;
        let mut widget = VerticalTabStripWidget::new(group_key, vec![])
            .with_add_dropdown(true)
            .with_header_actions(vec![TabStripAction::fluent_icon_button(
                HDR_ID,
                FluentIcon::ChevronDown,
                "Header action",
            )])
            .with_footer_actions(vec![TabStripAction::fluent_icon_button(
                FTR_ID,
                FluentIcon::PanelLeft,
                "Footer action",
            )]);
        widget.transparent_background = true;
        widget.pressed_add_button = true;
        let hdr_key = vertical_tab_header_action_node(group_key, HDR_ID);
        let ftr_key = vertical_tab_footer_action_node(group_key, FTR_ID);
        let drop_key = workspace_tab_add_dropdown_node(group_key);
        widget.hovered_action_node = Some(hdr_key);
        widget.pressed_action_node = Some(ftr_key);

        let out = emit_for_test(&widget, Rect::new(0.0, 0.0, 240.0, 480.0));
        assert!(out.sub_hits.iter().any(|h| h.node == hdr_key));
        assert!(out.sub_hits.iter().any(|h| h.node == ftr_key));
        assert!(out.sub_hits.iter().any(|h| h.node == drop_key));

        let btn_tokens = ButtonVariant::Icon.tokens();
        let pressed_prims: Vec<_> = out
            .primitives
            .iter()
            .filter(|p| p.fill_token_or_uv == u32::from(btn_tokens.fill_pressed.raw()))
            .collect();
        assert!(
            pressed_prims.len() >= 2,
            "add button and footer action must emit Pressed fill"
        );
        for p in pressed_prims {
            assert_eq!(p.radii(), [TAB_STRIP_ACTION_RADIUS; 4]);
        }
    }

    #[test]
    fn hover_flyout_surface_chrome_responds_to_four_surface_states_and_pinned_tile_is_non_overlay()
    {
        use crate::SceneCollector;
        use crate::surface_chrome::{SurfaceContext, SurfaceRole, SurfaceStyle};
        use unbound_theme::ThemeKind;

        let mut pinned_item = WorkspaceTabVisualItem::new(1, "Pinned");
        pinned_item.pinned = true;
        let mut active_item = WorkspaceTabVisualItem::new(2, "Active");
        active_item.active = true;
        let items = vec![pinned_item, active_item];
        let collapsed_rect = Rect::new(0.0, 0.0, VERTICAL_STRIP_COLLAPSED_WIDTH, 600.0);

        let mut widget = VerticalTabStripWidget::new(9010, items);
        widget.collapsed = true;
        widget.is_pinned = false;
        widget.hover_flyout_open = true;
        widget.flyout_width = 240.0;

        let out = emit_for_test(&widget, collapsed_rect);
        assert_eq!(out.overlays.len(), 1);
        let ov = &out.overlays[0];
        assert!(ov.backdrop.is_none());
        let chrome = ov
            .surface_chrome
            .expect("hover flyout must emit SurfaceChrome::overlay");
        assert_eq!(chrome.role, SurfaceRole::Overlay);
        assert_eq!(chrome.corner_radii, [8.0; 4]);
        assert_eq!(
            chrome.elevation_shadow,
            OverlayElevationTier::Flyout.shadow_radius()
        );

        // 固定标签方块为非浮层元素，使用标准 CARD_BG 而非浮层令牌。
        assert!(
            ov.primitives
                .iter()
                .any(|p| p.fill_token_or_uv == u32::from(Token::CARD_BG.raw())),
            "pinned tab tile must use non-overlay Token::CARD_BG"
        );
        assert!(
            ov.primitives.iter().all(|p| {
                p.fill_token_or_uv != u32::from(Token::OVERLAY_BG.raw())
                    && p.fill_token_or_uv != u32::from(Token::SURFACE_RAISED.raw())
            }),
            "hover flyout primitives must not contain handwritten overlay tokens"
        );

        let wrap_overlay = || {
            let mut w = WidgetOutput::default();
            w.overlays.push(ov.clone());
            w
        };

        let mut acrylic = SceneCollector::default();
        acrylic.set_surface_context(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: true,
            supports_backdrop: true,
            ..SurfaceContext::default()
        });
        acrylic.push(9010, wrap_overlay());
        assert_eq!(acrylic.backdrops.len(), 1);
        assert!(acrylic.primitives[0].opacity() < 1.0);
        assert!(acrylic.primitives[0].shadow_blur > 0);

        let mut solid = SceneCollector::default();
        solid.set_surface_context(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Solid,
            system_transparency_enabled: true,
            ..SurfaceContext::default()
        });
        solid.push(9010, wrap_overlay());
        assert!(solid.backdrops.is_empty());
        assert_eq!(solid.primitives[0].opacity(), 1.0);
        assert!(solid.primitives[0].shadow_blur > 0);

        let mut flat = SceneCollector::default();
        flat.set_surface_context(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Flat,
            system_transparency_enabled: true,
            ..SurfaceContext::default()
        });
        flat.push(9010, wrap_overlay());
        assert!(flat.backdrops.is_empty());
        assert_eq!(flat.primitives[0].opacity(), 1.0);
        assert_eq!(flat.primitives[0].shadow_blur, 0);

        let mut hc = SceneCollector::default();
        hc.set_surface_context(SurfaceContext {
            theme: ThemeKind::HighContrast,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: true,
            ..SurfaceContext::default()
        });
        hc.push(9010, wrap_overlay());
        assert!(hc.backdrops.is_empty());
        assert_eq!(hc.primitives[0].opacity(), 1.0);
    }

    #[test]
    fn vertical_tab_list_button_expanded_symmetry_and_collapsed_release() {
        let mut pinned = WorkspaceTabVisualItem::new(1, "Pinned");
        pinned.pinned = true;
        let regular = WorkspaceTabVisualItem::new(2, "Regular");
        let items = vec![pinned, regular];
        let expanded_rect = Rect::new(0.0, 0.0, 240.0, 520.0);

        // 1. 展开态双开：左侧入口按钮与右侧图钉按钮均为 28x28，在 top_slot_rect 内左右对称。
        let both = VerticalTabStripLayout::compute(
            expanded_rect,
            &items,
            0.0,
            true,
            false,
            false,
            true,
            true,
            true,
        );
        let slot = both.top_slot_rect.expect("top slot must exist");
        let list_r = both
            .tab_list_button_rect
            .expect("expanded tab list button must exist");
        let pin_r = both
            .pin_toggle_button_rect
            .expect("expanded pin toggle button must exist");
        assert!((list_r.size.x - 28.0).abs() < 0.01 && (list_r.size.y - 28.0).abs() < 0.01);
        assert!((pin_r.size.x - 28.0).abs() < 0.01 && (pin_r.size.y - 28.0).abs() < 0.01);
        assert!((list_r.origin.x - slot.origin.x).abs() < 0.01);
        assert!((slot.max().x - pin_r.max().x).abs() < 0.01);
        assert!((list_r.origin.y - pin_r.origin.y).abs() < 0.01);

        // 2. 仅开启入口按钮或仅开启图钉按钮时，均分配 top_slot_rect；全关时彻底释放顶槽。
        let only_list = VerticalTabStripLayout::compute(
            expanded_rect,
            &items,
            0.0,
            true,
            false,
            false,
            false,
            false,
            true,
        );
        assert!(only_list.top_slot_rect.is_some());
        assert!(only_list.tab_list_button_rect.is_some());
        assert!(only_list.pin_toggle_button_rect.is_none());

        let only_pin = VerticalTabStripLayout::compute(
            expanded_rect,
            &items,
            0.0,
            true,
            false,
            false,
            false,
            true,
            false,
        );
        assert!(only_pin.top_slot_rect.is_some());
        assert!(only_pin.tab_list_button_rect.is_none());
        assert!(only_pin.pin_toggle_button_rect.is_some());

        let none_open = VerticalTabStripLayout::compute(
            expanded_rect,
            &items,
            0.0,
            true,
            false,
            false,
            false,
            false,
            false,
        );
        assert!(none_open.top_slot_rect.is_none());
        assert!(none_open.tab_list_button_rect.is_none());
        assert!(none_open.pin_toggle_button_rect.is_none());
        assert!(
            (none_open.pinned_grid_rect.origin.y - (expanded_rect.origin.y + 6.0)).abs() < 0.01
        );

        // 3. 48dp 折叠态：开启时顶部居中 28x28 且位于固定标签列上方；关闭时彻底释放占位。
        let collapsed_rect = Rect::new(0.0, 0.0, VERTICAL_STRIP_COLLAPSED_WIDTH, 520.0);
        let collapsed_shown = VerticalTabStripLayout::compute(
            collapsed_rect,
            &items,
            0.0,
            true,
            false,
            true,
            true,
            true,
            true,
        );
        assert!(collapsed_shown.top_slot_rect.is_none());
        let c_list = collapsed_shown
            .tab_list_button_rect
            .expect("collapsed tab list button must exist");
        assert!((c_list.size.x - 28.0).abs() < 0.01 && (c_list.size.y - 28.0).abs() < 0.01);
        assert!((c_list.center().x - collapsed_rect.center().x).abs() < 0.01);
        assert!(collapsed_shown.tab_rects[0].origin.y > c_list.max().y);

        let collapsed_hidden = VerticalTabStripLayout::compute(
            collapsed_rect,
            &items,
            0.0,
            true,
            false,
            true,
            true,
            true,
            false,
        );
        assert!(collapsed_hidden.tab_list_button_rect.is_none());
        assert!(
            (collapsed_hidden.tab_rects[0].origin.y - (collapsed_rect.origin.y + 6.0)).abs() < 0.01
        );

        // 4. 渲染断言：双态均绑定 vertical_tab_list_node 且发射单色 FluentIcon::ChevronDown。
        let group_key = 606u64;
        let list_key = vertical_tab_list_node(group_key);

        let mut shown_widget = VerticalTabStripWidget::new(group_key, items.clone());
        shown_widget.collapsed = true;
        assert!(shown_widget.show_tab_list_button);
        let shown_out = emit_for_test(&shown_widget, collapsed_rect);
        assert!(shown_out.sub_hits.iter().any(|h| h.node == list_key));
        assert!(
            shown_out
                .icons
                .iter()
                .any(|ic| ic.source == IconSource::fluent(FluentIcon::ChevronDown))
        );

        let mut hidden_widget =
            VerticalTabStripWidget::new(group_key, items).with_show_tab_list_button(false);
        hidden_widget.collapsed = true;
        let hidden_out = emit_for_test(&hidden_widget, collapsed_rect);
        assert!(!hidden_out.sub_hits.iter().any(|h| h.node == list_key));
    }
}
