//! 窗口级垂直标签栏控件：固定展开态（顶部 4–5 列固定图标网格 + 持久化滚动列表）、
//! 右边缘拖拽调宽（`160..=360dp`）以及折叠窄图标条（`48dp`）悬停亚克力浮层展开（ADR-0060 / ADR-0069 / ADR-0070）。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::{
    BlendMode, GpuPayload, GpuPrimitiveInstance, PrimFlags, PrimType, SubElement, pack_rgba8,
};
use unbound_icons::{IconRenderOptions, IconSource};
use unbound_input::{
    CursorKind, FocusId, FocusNode, FocusScope, HitRegion, RovingOrientation, RovingPolicy,
    ScopeId, TabNavigationMode,
};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;

use crate::button::BUTTON_LAYER;
use crate::icon_renderer::IconDrawCommand;
use crate::overlay::BackdropRequest;
use crate::primitive::{curve_stroke, glyphs_with_opacity, instance, outlined, surface};
use crate::scroll::{PersistKey, ScrollPersistence, ScrollableArea};
use crate::shell::icon_badge_rect;
use crate::tabs::{TAB_CLOSE_HIT_SIZE, TAB_SHELL_CORNER_RADIUS};
use crate::workspace_chrome::{
    ColorGroupHeaderLayout, WorkspaceTabVisualItem, WorkspaceZLayer,
    workspace_color_group_header_node, workspace_tab_add_node, workspace_tab_card_node,
    workspace_tab_close_node,
};
use crate::{
    AlignX, AlignY, ControlState, OverlaySurface, TextCtx, UiWidget, WidgetInputEvent, WidgetOutput,
};

/// 垂直标签栏默认展开宽度（单位：dp）。
pub const VERTICAL_STRIP_DEFAULT_WIDTH: f32 = 240.0;

/// 垂直标签栏最小展开宽度（单位：dp）。
pub const VERTICAL_STRIP_MIN_WIDTH: f32 = 160.0;

/// 垂直标签栏最大展开宽度（单位：dp）。
pub const VERTICAL_STRIP_MAX_WIDTH: f32 = 360.0;

/// 垂直标签栏折叠态窄图标条宽度（单位：dp）。
pub const VERTICAL_STRIP_COLLAPSED_WIDTH: f32 = 48.0;

/// 垂直标签栏右边缘调宽热区厚度（单位：dp）。
pub const VERTICAL_STRIP_RESIZE_HANDLE_WIDTH: f32 = 5.0;

/// 垂直标签栏顶部菜单/工作空间槽位高度（单位：dp）。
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

/// 折叠态悬停浮层应用内亚克力模糊半径（ADR-0069）。
pub const VERTICAL_STRIP_FLYOUT_BLUR: f32 = 16.0;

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

/// 垂直标签栏左上角菜单/工作空间按钮槽位的确定性节点键。
#[must_use]
pub const fn vertical_tab_workspace_menu_node(group_key: u64) -> u64 {
    group_key ^ 0x5654_5753_0000_0073u64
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

/// 垂直标签栏几何布局计算结果。
#[derive(Clone, Debug, PartialEq)]
pub struct VerticalTabStripLayout {
    /// 垂直标签栏整体包围盒。
    pub bounds: Rect,
    /// 是否处于折叠窄图标条模式（`48dp`）。
    pub collapsed_mode: bool,
    /// 顶部固定图标网格列数（展开态 `4..=5`，折叠态 `1`）。
    pub pinned_columns: usize,
    /// 顶部菜单/工作空间槽位与固定钮区域矩形。
    pub top_slot_rect: Option<Rect>,
    /// 左上角工作空间/菜单按钮矩形。
    pub workspace_menu_button_rect: Option<Rect>,
    /// 固定/折叠切换按钮矩形。
    pub pin_toggle_button_rect: Option<Rect>,
    /// 顶部固定标签图标网格矩形。
    pub pinned_grid_rect: Rect,
    /// 下方普通标签与色彩组可滚动视口矩形。
    pub scroll_viewport_rect: Rect,
    /// 滚动区内容总高度（含全部展开标签、色彩组头与新建按钮）。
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
    /// 展开态色彩组左侧纵向色条列表 `(rect, rgba)`。
    pub color_group_bars: Vec<(Rect, [u8; 4])>,
    /// 底部 `+` 新建标签按钮矩形。
    pub add_button_rect: Option<Rect>,
    /// 右边缘 `5dp` 调宽手柄矩形（仅非折叠展开态存在）。
    pub resize_edge_rect: Option<Rect>,
}

impl VerticalTabStripLayout {
    /// 计算给定边界、标签列表与滚动偏移下的垂直标签栏精确几何布局。
    #[must_use]
    pub fn compute(
        bounds: Rect,
        items: &[WorkspaceTabVisualItem],
        scroll_y: f32,
        allow_add: bool,
        collapsed_mode: bool,
        show_top_slot: bool,
        show_pin_toggle: bool,
    ) -> Self {
        let count = items.len();
        let pad_x = if collapsed_mode { 6.0 } else { 8.0 };
        let inner_w = (bounds.size.x - pad_x * 2.0).max(24.0);
        let mut cursor_y = bounds.origin.y + 6.0;

        let (top_slot_rect, workspace_menu_button_rect, pin_toggle_button_rect) = if show_top_slot {
            let slot_r = Rect::new(
                bounds.origin.x + pad_x,
                cursor_y,
                inner_w,
                VERTICAL_STRIP_HEADER_HEIGHT - 6.0,
            );
            let btn_size = 26.0_f32;
            let menu_r = Rect::new(
                slot_r.origin.x,
                slot_r.origin.y + (slot_r.size.y - btn_size) * 0.5,
                if collapsed_mode {
                    inner_w.min(34.0)
                } else {
                    (inner_w - if show_pin_toggle { btn_size + 4.0 } else { 0.0 }).max(btn_size)
                },
                btn_size,
            );
            let pin_r = if show_pin_toggle && !collapsed_mode {
                Some(Rect::new(
                    slot_r.max().x - btn_size,
                    slot_r.origin.y + (slot_r.size.y - btn_size) * 0.5,
                    btn_size,
                    btn_size,
                ))
            } else {
                None
            };
            cursor_y = slot_r.max().y + 6.0;
            (Some(slot_r), Some(menu_r), pin_r)
        } else if show_pin_toggle && !collapsed_mode {
            let btn_size = 24.0_f32;
            let pin_r = Rect::new(
                bounds.max().x - pad_x - btn_size,
                cursor_y,
                btn_size,
                btn_size,
            );
            cursor_y += btn_size + 4.0;
            (None, None, Some(pin_r))
        } else {
            (None, None, None)
        };

        let mut tab_rects = vec![Rect::ZERO; count];
        let mut close_rects = vec![None; count];

        // 1. 顶部固定标签网格（展开态每行 4–5 个，折叠态收为单列图标）。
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
            cursor_y = pinned_start_y
                + rows as f32 * tile_size
                + rows.saturating_sub(1) as f32 * VERTICAL_PINNED_TILE_GAP
                + 8.0;
        }
        let pinned_grid_rect = Rect::new(
            bounds.origin.x + pad_x,
            pinned_start_y,
            inner_w,
            (cursor_y - pinned_start_y).max(0.0),
        );

        // 2. 下方普通标签与色彩组放入纵向可滚动区域。
        let scroll_viewport_y = cursor_y;
        let footer_reserve = if allow_add {
            VERTICAL_TAB_ROW_HEIGHT + 10.0
        } else {
            6.0
        };
        let scroll_viewport_h = (bounds.max().y - scroll_viewport_y - footer_reserve).max(0.0);
        let scroll_viewport_rect = Rect::new(
            bounds.origin.x,
            scroll_viewport_y,
            bounds.size.x,
            scroll_viewport_h,
        );

        // 预扫描滚动内容总高度以钳制 scroll_y。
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

        let max_scroll_y = (content_h - scroll_viewport_h).max(0.0);
        let clamped_scroll_y = scroll_y.clamp(0.0, max_scroll_y);

        // 3. 按钳制后的 scroll_y 排布普通标签、色彩组头与左色条。
        let mut color_group_headers = Vec::new();
        let mut color_group_bars = Vec::new();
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
                flow_y += VERTICAL_COLOR_GROUP_HEADER_HEIGHT + VERTICAL_TAB_ROW_GAP;

                if !tag.collapsed {
                    let bar_start_y = flow_y;
                    let member_x_indent = if collapsed_mode {
                        0.0
                    } else {
                        VERTICAL_COLOR_GROUP_BAR_WIDTH + 5.0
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
                    let bar_raw = Rect::new(
                        bounds.origin.x + pad_x,
                        bar_start_y,
                        VERTICAL_COLOR_GROUP_BAR_WIDTH,
                        bar_end_y - bar_start_y,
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

        let add_button_rect = if allow_add {
            Some(Rect::new(
                bounds.origin.x + pad_x,
                (bounds.max().y - VERTICAL_TAB_ROW_HEIGHT - 6.0).max(scroll_viewport_rect.max().y),
                inner_w,
                VERTICAL_TAB_ROW_HEIGHT,
            ))
        } else {
            None
        };

        let resize_edge_rect = if !collapsed_mode {
            Some(Rect::new(
                bounds.max().x - VERTICAL_STRIP_RESIZE_HANDLE_WIDTH,
                bounds.origin.y,
                VERTICAL_STRIP_RESIZE_HANDLE_WIDTH,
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
            workspace_menu_button_rect,
            pin_toggle_button_rect,
            pinned_grid_rect,
            scroll_viewport_rect,
            total_scroll_content_height: content_h,
            max_scroll_y,
            scroll_y: clamped_scroll_y,
            tab_rects,
            close_rects,
            color_group_headers,
            color_group_bars,
            add_button_rect,
            resize_edge_rect,
        }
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

/// 窗口级垂直标签栏控件。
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
    /// 是否显示底部 `+` 新建标签按钮。
    pub allow_add: bool,
    /// 是否在顶部预留菜单/工作空间按钮槽位（融合态）。
    pub show_top_slot: bool,
    /// 是否显示固定/折叠切换按钮。
    pub show_pin_toggle: bool,
    /// 当前是否已固定展开。
    pub is_pinned: bool,
    /// 拖拽重排/吸回时的水平 `2px` 插入线 Y 坐标（`None` 时不显示）。
    pub insert_indicator_y: Option<f32>,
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
    /// 构造默认垂直标签栏控件。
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
            show_top_slot: true,
            show_pin_toggle: true,
            is_pinned: true,
            insert_indicator_y: None,
            opacity: 1.0,
            interaction_blocked: false,
            z: WorkspaceZLayer::FusedTabStrip.z_base(),
            persistence_key: PersistKey::new("workspace.vertical_tab_strip"),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_strip_contents(
        &self,
        ui_ctx: &mut TextCtx<'_>,
        layout: &VerticalTabStripLayout,
        z: u16,
        layer: u8,
        primitives: &mut Vec<GpuPrimitiveInstance>,
        payloads: &mut Vec<GpuPayload>,
        icons: &mut Vec<IconDrawCommand>,
        hits: &mut Vec<HitRegion>,
        a11y_children: &mut Vec<(u64, A11yNode)>,
        focus_order: &mut Vec<u64>,
    ) {
        let opacity = self.opacity.clamp(0.0, 1.0);

        // 1. 顶部菜单/工作空间槽位与固定按钮。
        if let Some(menu_r) = layout.workspace_menu_button_rect {
            let menu_key = vertical_tab_workspace_menu_node(self.group_key);
            let mut bg = surface(menu_r, 6.0, Token::CARD_BG, z + 1);
            bg.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 1, opacity);
            primitives.push(bg);
            if !layout.collapsed_mode {
                let label_rect = Rect::new(
                    menu_r.origin.x + 8.0,
                    menu_r.origin.y,
                    (menu_r.size.x - 16.0).max(4.0),
                    menu_r.size.y,
                );
                emit_vertical_text(
                    ui_ctx,
                    "Workspaces",
                    label_rect,
                    12.0,
                    600,
                    AlignX::Left,
                    Token::TEXT_PRIMARY,
                    opacity,
                    z + 2,
                    primitives,
                    payloads,
                );
            }
            if !self.interaction_blocked {
                hits.push(
                    HitRegion::new(menu_key, layer, u32::from(z + 2), menu_r)
                        .with_cursor(CursorKind::Pointer),
                );
                focus_order.push(menu_key);
            }
            a11y_children.push((
                menu_key,
                A11yNode::new(Role::Button, "Workspaces".to_owned(), menu_r),
            ));
        }

        if let Some(pin_r) = layout.pin_toggle_button_rect {
            let pin_key = vertical_tab_pin_toggle_node(self.group_key);
            let mut bg = surface(pin_r, 6.0, Token::CARD_BG, z + 1);
            bg.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 1, opacity);
            primitives.push(bg);
            let pin_label = if self.is_pinned { "Unpin" } else { "Pin" };
            if !self.interaction_blocked {
                hits.push(
                    HitRegion::new(pin_key, layer, u32::from(z + 2), pin_r)
                        .with_cursor(CursorKind::Pointer),
                );
                focus_order.push(pin_key);
            }
            a11y_children.push((
                pin_key,
                A11yNode::new(Role::Button, pin_label.to_owned(), pin_r),
            ));
        }

        // 2. 色彩组左色条与可折叠组头。
        for (bar_r, rgba) in &layout.color_group_bars {
            primitives.push(rgba_surface(*bar_r, 1.5, *rgba, z + 1, opacity));
        }
        for header in &layout.color_group_headers {
            if header.rect.size.x <= 1.0 || header.rect.size.y <= 1.0 {
                continue;
            }
            let h_key = workspace_color_group_header_node(self.group_key, header.color_group_id);
            let pill = rgba_surface(header.rect, 6.0, header.rgba, z + 2, opacity * 0.85);
            primitives.push(pill);
            if header.contains_active && header.collapsed {
                let mut ring = outlined(
                    header.rect,
                    6.0,
                    Token::NONE,
                    Token::ACCENT,
                    1.5,
                    0.0,
                    z + 2,
                );
                ring.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 2, opacity);
                primitives.push(ring);
            }

            if !layout.collapsed_mode {
                let title_text = if header.title.trim().is_empty() {
                    format!("Group ({})", header.member_count)
                } else {
                    header.title.clone()
                };
                let text_r = Rect::new(
                    header.rect.origin.x + 8.0,
                    header.rect.origin.y,
                    (header.rect.size.x - 16.0).max(4.0),
                    header.rect.size.y,
                );
                emit_vertical_text(
                    ui_ctx,
                    &title_text,
                    text_r,
                    11.5,
                    600,
                    AlignX::Left,
                    Token::TEXT_PRIMARY,
                    opacity,
                    z + 3,
                    primitives,
                    payloads,
                );
            }
            if !self.interaction_blocked {
                hits.push(
                    HitRegion::new(h_key, layer, u32::from(z + 3), header.rect)
                        .with_cursor(CursorKind::Pointer),
                );
                focus_order.push(h_key);
            }
            a11y_children.push((
                h_key,
                A11yNode::new(Role::Button, header.title.clone(), header.rect),
            ));
        }

        // 3. 固定标签网格 + 普通标签行。
        for (idx, item) in self.items.iter().enumerate() {
            let rect = layout.tab_rects[idx];
            if rect.size.x <= 1.0 || rect.size.y <= 1.0 {
                continue;
            }
            let card_key = workspace_tab_card_node(self.group_key, item.slot_id);
            let fill = if item.active {
                Token::WORKSPACE_SURFACE
            } else {
                Token::CARD_BG
            };
            let mut card = if let Some(highlight) = item.border_highlight {
                outlined(
                    rect,
                    TAB_SHELL_CORNER_RADIUS,
                    fill,
                    highlight,
                    1.5,
                    0.0,
                    z + 2,
                )
            } else if item.active {
                outlined(
                    rect,
                    TAB_SHELL_CORNER_RADIUS,
                    fill,
                    Token::ACCENT,
                    1.0,
                    0.0,
                    z + 2,
                )
            } else {
                surface(rect, TAB_SHELL_CORNER_RADIUS, fill, z + 2)
            };
            card.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 2, opacity);
            primitives.push(card);

            let item_opacity = (opacity * item.opacity.clamp(0.0, 1.0)).clamp(0.0, 1.0);
            let default_badge_color = if item.active {
                Token::TEXT_PRIMARY
            } else {
                Token::TEXT_SECONDARY
            };
            if let Some((badge_icon, badge_color)) = item.icon_badge {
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

            if !item.pinned && !layout.collapsed_mode {
                let text_right_pad = if layout.close_rects[idx].is_some() {
                    26.0
                } else {
                    8.0
                };
                let text_left_pad = if item.icon_badge.is_some() {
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
            } else if !item.title.is_empty() {
                // Pinned tile or collapsed rail: show centered initial glyph.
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
            a11y_children.push((card_key, A11yNode::new(Role::Tab, item.title.clone(), rect)));

            if let Some(close_r) = layout.close_rects[idx] {
                if close_r.size.x > 1.0 && close_r.size.y > 1.0 {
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
                        A11yNode::new(Role::Button, format!("Close {}", item.title), close_r),
                    ));
                }
            }
        }

        // 4. 底部 `+` 新建标签按钮。
        if let Some(add_r) = layout.add_button_rect {
            let add_key = workspace_tab_add_node(self.group_key);
            let mut bg = surface(add_r, 6.0, Token::CARD_BG, z + 2);
            bg.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 2, opacity);
            primitives.push(bg);
            let label = if layout.collapsed_mode {
                "+"
            } else {
                "+ New Tab"
            };
            emit_vertical_text(
                ui_ctx,
                label,
                add_r,
                12.0,
                400,
                if layout.collapsed_mode {
                    AlignX::Center
                } else {
                    AlignX::Left
                },
                Token::TEXT_SECONDARY,
                opacity,
                z + 3,
                primitives,
                payloads,
            );
            if !self.interaction_blocked {
                hits.push(
                    HitRegion::new(add_key, layer, u32::from(z + 3), add_r)
                        .with_cursor(CursorKind::Pointer),
                );
                focus_order.push(add_key);
            }
            a11y_children.push((
                add_key,
                A11yNode::new(Role::Button, "New Tab".to_owned(), add_r),
            ));
        }

        // 5. 水平 `2px` 插入线（拖拽重排 / `±8dp` 吸回提示）。
        if let Some(ins_y) = self.insert_indicator_y {
            let line_r = Rect::new(
                layout.bounds.origin.x + 6.0,
                ins_y - 1.0,
                (layout.bounds.size.x - 12.0).max(1.0),
                2.0,
            );
            let mut line = surface(line_r, 1.0, Token::ACCENT, z + 6);
            line.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 6, opacity);
            primitives.push(line);
        }

        // 6. 右边缘调宽手柄。
        if let Some(edge_r) = layout.resize_edge_rect {
            if !self.interaction_blocked {
                let resize_key = vertical_tab_resize_edge_node(self.group_key);
                hits.push(
                    HitRegion::new(resize_key, layer, u32::from(z + 5), edge_r)
                        .with_cursor(CursorKind::ResizeEastWest),
                );
            }
        }
    }
}

impl UiWidget for VerticalTabStripWidget {
    type State = ();

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let w = if self.collapsed {
            VERTICAL_STRIP_COLLAPSED_WIDTH
        } else {
            self.flyout_width
                .clamp(VERTICAL_STRIP_MIN_WIDTH, VERTICAL_STRIP_MAX_WIDTH)
        };
        Vec2::new(w, 480.0)
    }

    fn reduce(&self, _state: &mut Self::State, _rect: Rect, _event: &WidgetInputEvent) -> bool {
        false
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
            self.collapsed,
            self.show_top_slot,
            self.show_pin_toggle,
        );

        let mut primitives = Vec::new();
        let mut payloads = Vec::new();
        let mut icons = Vec::new();
        let mut hits = Vec::new();
        let mut a11y_children = Vec::new();
        let mut focus_order = Vec::new();
        let z = self.z;
        let opacity = self.opacity.clamp(0.0, 1.0);

        let mut bg = surface(rect, 0.0, Token::SURFACE_SUNKEN, z);
        bg.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, opacity);
        primitives.push(bg);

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
        );

        let mut out = WidgetOutput {
            primitives,
            payloads,
            icons,
            sub_hits: hits.into(),
            sub_a11y: a11y_children.into(),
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

        // 折叠态鼠标悬停时通过 OverlaySurface(ZBand::Popup) + 应用内亚克力（ADR-0069）临时展开完整宽度。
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
                false,
                self.show_top_slot,
                self.show_pin_toggle,
            );
            let flyout_key = vertical_tab_flyout_overlay_node(self.group_key);

            let mut ov_primitives = Vec::new();
            let mut ov_payloads = Vec::new();
            let mut ov_icons = Vec::new();
            let mut ov_hits = Vec::new();
            let mut ov_a11y = Vec::new();
            let mut ov_focus = Vec::new();

            let mut ov_bg = outlined(
                flyout_rect,
                0.0,
                Token::OVERLAY_BG,
                Token::CARD_BORDER,
                1.0,
                0.0,
                0,
            );
            ov_bg.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(0, 0.92);
            ov_primitives.push(ov_bg);

            self.emit_strip_contents(
                ui_ctx,
                &flyout_layout,
                1,
                unbound_input::PORTAL_LAYER,
                &mut ov_primitives,
                &mut ov_payloads,
                &mut ov_icons,
                &mut ov_hits,
                &mut ov_a11y,
                &mut ov_focus,
            );

            let mut overlay = OverlaySurface::popover(flyout_key, flyout_rect);
            overlay.primitives = ov_primitives;
            overlay.payloads = ov_payloads;
            overlay.icons = ov_icons;
            overlay.hits = ov_hits.into();
            overlay.a11y = ov_a11y.into();
            let flyout_scope = FocusScope::new(ScopeId::from_raw(flyout_key))
                .with_navigation(TabNavigationMode::Once)
                .with_roving(RovingPolicy::linear(RovingOrientation::Vertical, true));
            overlay.begin_focus_scope(flyout_scope);
            for key in ov_focus {
                overlay.push_focus_node(FocusNode::new(FocusId::new(key)));
            }
            overlay.end_focus_scope();
            overlay.backdrop =
                BackdropRequest::new(flyout_key, flyout_rect, VERTICAL_STRIP_FLYOUT_BLUR);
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
    use crate::workspace_chrome::WorkspaceTabColorGroupTag;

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
    fn expanded_pinned_tabs_arrange_as_compact_grid() {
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
            true,
            true,
        );
        assert!(!layout.collapsed_mode);
        assert!((4..=5).contains(&layout.pinned_columns));
        assert!(layout.tab_rects[0].origin.y == layout.tab_rects[1].origin.y);
        assert!(layout.tab_rects[5].origin.y > layout.tab_rects[0].origin.y);
        assert!(layout.tab_rects[6].origin.y >= layout.scroll_viewport_rect.origin.y);
        assert!(layout.resize_edge_rect.is_some());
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
        assert_eq!(out.overlays.len(), 1);
        let overlay = &out.overlays[0];
        assert_eq!(overlay.kind, crate::overlay::OverlayKind::Popover);
        assert!((overlay.bounds.size.x - 240.0).abs() < 0.01);
        assert!(overlay.backdrop.is_some());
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
        );
        assert_eq!(layout.color_group_headers.len(), 1);
        assert!(layout.color_group_headers[0].contains_active);
        assert_eq!(layout.tab_rects[0], Rect::ZERO);
        assert_eq!(layout.tab_rects[1], Rect::ZERO);
    }

    #[test]
    fn vertical_insert_indicator_line_emits_horizontal_2px_bar() {
        let mut widget =
            VerticalTabStripWidget::new(200, vec![WorkspaceTabVisualItem::new(1, "Alpha")]);
        widget.insert_indicator_y = Some(80.0);
        let out = emit_for_test(&widget, Rect::new(0.0, 0.0, 240.0, 600.0));
        assert!(
            out.primitives
                .iter()
                .any(|p| (p.size[1] - 2.0).abs() < 0.01 && p.size[0] > 100.0)
        );
    }

    #[test]
    fn vertical_tab_item_opacity_and_icon_badge_propagate() {
        let item = WorkspaceTabVisualItem::new(1, "Alpha")
            .with_opacity(0.45)
            .with_icon_badge(Some((unbound_icons::FluentIcon::Lock, Some(Token::ACCENT))));
        assert!((item.opacity - 0.45).abs() < 0.001);
        let widget = VerticalTabStripWidget::new(201, vec![item]);
        let out = emit_for_test(&widget, Rect::new(0.0, 0.0, 240.0, 600.0));
        assert_eq!(out.icons.len(), 1);
        assert!((out.icons[0].options.opacity - 1.0).abs() < 0.001);
        assert_eq!(out.icons[0].options.color, Token::ACCENT);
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
}
