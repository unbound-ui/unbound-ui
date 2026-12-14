//! 工具栏与状态栏：密集排列的小型控件行。
//!
//! 空间不足时，工具栏会将尾部折叠进一个“»”溢出按钮，而非将每个按钮缩小到无法点击。
//! 状态栏采用相同的行布局逻辑但无交互：仅含左对齐或右对齐的标签与分隔符。
//!
//!

use accesskit::Role;
use rustc_hash::FxHashSet;
use unbound_a11y::A11yNode;
use unbound_gpu::data::{PrimType, SubElement};
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};
use unbound_input::{
    CommandId, CommandRegistry, CursorKind, HitRegion, KeymapOverrides, Shape, ShortcutDisplaySpec,
    parse_shortcut_str,
};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::icon_renderer::IconDrawCommand;
use crate::overlay::{FixedRowVirtualWindow, Placement, TOOLTIP_VIEWPORT_MARGIN, place_adaptive_popup};
use crate::primitive::{glyphs, instance, outlined};
use crate::shell::{WidgetIcon, push_widget_icon_command};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 工具栏中按钮的默认宽度（高低同宽，正方形）。
///
/// 对齐 WinUI CommandBar 中的 `AppBarButton` 紧凑图标按钮 32 × 32。
pub const TOOLBAR_BUTTON: f32 = 32.0;

/// 工具栏默认高度。
///
/// WinUI `AppBarThemeCompactHeight` = 48（`CommandBar_themeresources.xaml`）。
pub const TOOLBAR_HEIGHT: f32 = 48.0;

/// 紧凑工具栏高度。
///
/// WinUI `MediaTransportControls` 将 `AppBarThemeCompactHeight` 覆写为 40。
pub const TOOLBAR_HEIGHT_COMPACT: f32 = 40.0;

/// 分隔符宽度。
///
/// 对齐 WinUI `AppBarSeparatorWidth` = 1（`AppBarSeparator_themeresources.xaml`）。
pub const TOOLBAR_SEPARATOR: f32 = 1.0;

/// 工具栏项的类型。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolbarItemKind {
    /// 瞬时触发操作按钮。
    Button,
    /// 双态切换按钮。
    Toggle,
    /// 垂直分隔线。
    Separator,
    /// 弹性空白占位符。
    Spacer,
    /// 纯文本标签。
    Label,
}

/// 单个工具栏项。
#[derive(Clone, Debug, PartialEq)]
pub struct ToolbarItem {
    /// 稳定标识；分隔符与占位符为 0。
    pub id: u64,
    /// 项类型。
    pub kind: ToolbarItemKind,
    /// 标签或工具提示文本。
    pub label: String,
    /// 可选统一图标槽位（默认 [`WidgetIcon::None`]）。
    pub icon: WidgetIcon,
    /// 是否固定在右侧主操作区（窄窗下永不折叠进 `...` 溢出菜单）。
    pub pinned_right: bool,
    /// 可选显式宽度覆盖（如带文本标签的命令按钮）。
    pub custom_width: Option<f32>,
    /// 可选托管工具提示快捷键展示规格（由托管 ToolTip 消费，不影响工具栏 24 态图元）。
    pub tooltip_shortcut: Option<ShortcutDisplaySpec>,
    /// 可选关联命令标识（供托管 ToolTip 运行时动态解析快捷键）。
    pub shortcut_command: Option<CommandId>,
}

impl ToolbarItem {
    /// 创建瞬时操作按钮。
    #[must_use]
    pub fn button(id: u64, label: impl Into<String>) -> Self {
        Self {
            id,
            kind: ToolbarItemKind::Button,
            label: label.into(),
            icon: WidgetIcon::None,
            pinned_right: false,
            custom_width: None,
            tooltip_shortcut: None,
            shortcut_command: None,
        }
    }

    /// 创建切换按钮。
    #[must_use]
    pub fn toggle(id: u64, label: impl Into<String>) -> Self {
        Self {
            id,
            kind: ToolbarItemKind::Toggle,
            label: label.into(),
            icon: WidgetIcon::None,
            pinned_right: false,
            custom_width: None,
            tooltip_shortcut: None,
            shortcut_command: None,
        }
    }

    /// 创建垂直分隔线。
    #[must_use]
    pub fn separator() -> Self {
        Self {
            id: 0,
            kind: ToolbarItemKind::Separator,
            label: String::new(),
            icon: WidgetIcon::None,
            pinned_right: false,
            custom_width: None,
            tooltip_shortcut: None,
            shortcut_command: None,
        }
    }

    /// 创建弹性空白占位符。
    #[must_use]
    pub fn spacer() -> Self {
        Self {
            id: 0,
            kind: ToolbarItemKind::Spacer,
            label: String::new(),
            icon: WidgetIcon::None,
            pinned_right: false,
            custom_width: None,
            tooltip_shortcut: None,
            shortcut_command: None,
        }
    }

    /// 创建非交互标签。
    #[must_use]
    pub fn label(text: impl Into<String>) -> Self {
        Self {
            id: 0,
            kind: ToolbarItemKind::Label,
            label: text.into(),
            icon: WidgetIcon::None,
            pinned_right: false,
            custom_width: None,
            tooltip_shortcut: None,
            shortcut_command: None,
        }
    }

    /// 为工具栏项附加统一图标（支持单色、双色预设与多色图标）。
    #[must_use]
    pub fn with_icon(mut self, icon: impl Into<WidgetIcon>) -> Self {
        self.icon = icon.into();
        self
    }

    /// 标记为右侧固定主操作区项（窄窗溢出时优先保留，不进入 `...` 菜单）。
    #[must_use]
    pub fn pinned_right(mut self) -> Self {
        self.pinned_right = true;
        self
    }

    /// 配置是否固定在右侧主操作区。
    #[must_use]
    pub fn with_pinned_right(mut self, pinned: bool) -> Self {
        self.pinned_right = pinned;
        self
    }

    /// 显式指定该项的固定宽度。
    #[must_use]
    pub fn with_width(mut self, width: f32) -> Self {
        self.custom_width = Some(width.max(0.0));
        self
    }

    /// 为托管工具提示声明一等快捷键展示规格（空规格自动退化为 `None`）。
    #[must_use]
    pub fn with_tooltip_shortcut(mut self, shortcut: ShortcutDisplaySpec) -> Self {
        self.tooltip_shortcut = (!shortcut.is_empty()).then_some(shortcut);
        self
    }

    /// 为托管工具提示声明可选快捷键展示规格。
    #[must_use]
    pub fn with_tooltip_shortcut_opt(mut self, shortcut: Option<ShortcutDisplaySpec>) -> Self {
        self.tooltip_shortcut = shortcut.filter(|spec| !spec.is_empty());
        self
    }

    /// 通过安全字符串解析器为托管工具提示声明快捷键（空串或无效语法静默忽略）。
    #[must_use]
    pub fn with_tooltip_shortcut_str(self, raw: &str) -> Self {
        self.with_tooltip_shortcut_opt(parse_shortcut_str(raw).ok())
    }

    /// 绑定关联命令标识，供托管工具提示运行时动态求值当前快捷键。
    #[must_use]
    pub fn with_shortcut_command(mut self, command_id: impl Into<CommandId>) -> Self {
        self.shortcut_command = Some(command_id.into());
        self
    }

    /// 解析当前生效的托管工具提示快捷键（优先从 `CommandRegistry` 动态求值，否则回退静态声明）。
    #[must_use]
    pub fn resolved_tooltip_shortcut(
        &self,
        registry: &CommandRegistry,
        overrides: &KeymapOverrides,
    ) -> Option<ShortcutDisplaySpec> {
        if let Some(cmd_id) = &self.shortcut_command {
            return registry.display_spec_for(cmd_id, overrides);
        }
        self.tooltip_shortcut
            .clone()
            .filter(|spec| !spec.is_empty())
    }

    /// 该项是否可点击。
    #[must_use]
    pub fn interactive(&self) -> bool {
        matches!(self.kind, ToolbarItemKind::Button | ToolbarItemKind::Toggle)
    }
}

/// 工具栏的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct ToolbarDesc {
    /// 工具栏矩形。
    pub rect: Rect,
    /// 从左到右排列的项列表。
    pub items: Vec<ToolbarItem>,
    /// 按钮尺寸。
    pub button_size: Vec2,
    /// 项之间的间距。
    pub gap: f32,
    /// 绘制顺序键。
    pub z: u16,
    /// 可选窗口逻辑视口矩形（供溢出菜单经 [`place_adaptive_popup`] 自适应翻转与压缩）。
    pub viewport: Option<Rect>,
}

impl ToolbarDesc {
    /// 使用默认尺寸创建的工具栏。
    #[must_use]
    pub fn new(rect: Rect, items: Vec<ToolbarItem>) -> Self {
        Self {
            rect,
            items,
            // WinUI `AppBarButton` 为 32 × 32 的正方形，图标 `AppBarButtonContentHeight` = 16。
            button_size: Vec2::new(TOOLBAR_BUTTON, rect.size.y.min(TOOLBAR_BUTTON)),
            // WinUI CommandBar 分组间距 4（`AppBarSeparatorMargin` 两侧各 2）。
            gap: 4.0,
            z: 680,
            viewport: None,
        }
    }

    /// 设置溢出菜单定位所依据的窗口视口矩形。
    #[must_use]
    pub const fn with_viewport(mut self, viewport: Rect) -> Self {
        self.viewport = Some(viewport);
        self
    }

    /// 单个项的自然宽度。
    #[must_use]
    pub fn item_width(&self, item: &ToolbarItem) -> f32 {
        if let Some(w) = item.custom_width {
            return w.max(0.0);
        }
        match item.kind {
            ToolbarItemKind::Button | ToolbarItemKind::Toggle => self.button_size.x,
            ToolbarItemKind::Separator => TOOLBAR_SEPARATOR,
            ToolbarItemKind::Spacer => 0.0,
            ToolbarItemKind::Label => item.label.chars().count() as f32 * 8.0 + 8.0,
        }
    }

    /// 布局所有项，并将超出部分折叠进溢出按钮。
    ///
    /// 返回的向量与 [`Self::items`] 对齐；被隐藏的项没有矩形。
    /// 溢出点之前的弹性空白会吸收剩余宽度，因此带有一个弹性空白的工具栏外观与以往一致。
    #[must_use]
    pub fn layout(&self) -> ToolbarLayout {
        if self.items.iter().any(|item| item.pinned_right) {
            return self.layout_with_pinned_right();
        }
        let available = self.rect.size.x;
        let count = self.items.len();
        let mut widths: Vec<f32> = self
            .items
            .iter()
            .map(|item| self.item_width(item))
            .collect();
        let spacers = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.kind == ToolbarItemKind::Spacer)
            .count();
        let gaps = count.saturating_sub(1) as f32 * self.gap;
        let fixed: f32 = widths.iter().sum::<f32>() + gaps;

        let overflow = fixed > available && count > 0;
        let visible_count = if overflow {
            let mut used = self.button_size.x + self.gap;
            let mut visible = 0;
            for width in &widths {
                if used + width + self.gap > available {
                    break;
                }
                used += *width + self.gap;
                visible += 1;
            }
            visible
        } else {
            count
        };

        if spacers > 0 && visible_count > 0 {
            let visible_gaps = visible_count.saturating_sub(1) as f32 * self.gap;
            let visible_fixed: f32 = widths.iter().take(visible_count).sum::<f32>() + visible_gaps;
            let overflow_width = if overflow {
                self.button_size.x + self.gap
            } else {
                0.0
            };
            let leftover = (available - visible_fixed - overflow_width).max(0.0);
            let visible_spacers = self
                .items
                .iter()
                .take(visible_count)
                .filter(|item| item.kind == ToolbarItemKind::Spacer)
                .count();
            if visible_spacers > 0 {
                let each = leftover / visible_spacers as f32;
                for (index, item) in self.items.iter().take(visible_count).enumerate() {
                    if item.kind == ToolbarItemKind::Spacer {
                        widths[index] = each;
                    }
                }
            }
        }

        let mut rects = vec![None; count];
        let mut x = self.rect.origin.x;
        let button_height = self.button_size.y.min(self.rect.size.y);
        for index in 0..visible_count.min(count) {
            let width = widths[index];
            // 按钮按 `AppBarButton` 的 32 × 32 尺寸在工具栏内垂直居中，其余项铺满整行。
            let (y, height) = if self.items[index].interactive() {
                (
                    self.rect.origin.y + (self.rect.size.y - button_height) * 0.5,
                    button_height,
                )
            } else {
                (self.rect.origin.y, self.rect.size.y)
            };
            rects[index] = Some(Rect::new(x, y, width, height));
            x += width + self.gap;
        }
        let overflow = overflow.then(|| {
            Rect::new(
                self.rect.max().x - self.button_size.x,
                self.rect.origin.y + (self.rect.size.y - button_height) * 0.5,
                self.button_size.x,
                button_height,
            )
        });
        let hidden = (visible_count..count).collect();
        ToolbarLayout {
            rects,
            overflow,
            hidden,
        }
    }

    /// 区分左侧/中间可溢出动作组与右侧固定主操作区的双区自适应布局。
    fn layout_with_pinned_right(&self) -> ToolbarLayout {
        let available = self.rect.size.x.max(0.0);
        let count = self.items.len();
        let mut widths: Vec<f32> = self
            .items
            .iter()
            .map(|item| self.item_width(item))
            .collect();

        let left_indices: Vec<usize> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| !item.pinned_right)
            .map(|(idx, _)| idx)
            .collect();
        let pinned_indices: Vec<usize> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.pinned_right)
            .map(|(idx, _)| idx)
            .collect();

        let pinned_gaps = pinned_indices.len().saturating_sub(1) as f32 * self.gap;
        let pinned_w: f32 = pinned_indices.iter().map(|&i| widths[i]).sum::<f32>() + pinned_gaps;

        let zone_gap = if !left_indices.is_empty() && !pinned_indices.is_empty() {
            self.gap
        } else {
            0.0
        };
        let left_budget = (available - pinned_w - zone_gap).max(0.0);
        let left_gaps = left_indices.len().saturating_sub(1) as f32 * self.gap;
        let left_fixed: f32 = left_indices.iter().map(|&i| widths[i]).sum::<f32>() + left_gaps;

        let overflow_needed = left_fixed > left_budget && !left_indices.is_empty();
        let mut visible_left = Vec::with_capacity(left_indices.len());
        let mut hidden = Vec::new();

        if overflow_needed {
            let overflow_slot = self.button_size.x + self.gap;
            let visible_budget = (left_budget - overflow_slot).max(0.0);
            let mut used = 0.0_f32;
            let mut stopped = false;
            for &idx in &left_indices {
                if self.items[idx].kind == ToolbarItemKind::Spacer {
                    continue;
                }
                let w = widths[idx];
                let extra_gap = if visible_left.is_empty() {
                    0.0
                } else {
                    self.gap
                };
                if !stopped && used + extra_gap + w <= visible_budget + 1e-3 {
                    used += extra_gap + w;
                    visible_left.push(idx);
                } else {
                    stopped = true;
                    hidden.push(idx);
                }
            }
        } else {
            visible_left.extend_from_slice(&left_indices);
            let visible_spacers = visible_left
                .iter()
                .filter(|&&i| self.items[i].kind == ToolbarItemKind::Spacer)
                .count();
            if visible_spacers > 0 {
                let leftover = (left_budget - left_fixed).max(0.0);
                let each = leftover / visible_spacers as f32;
                for &idx in &visible_left {
                    if self.items[idx].kind == ToolbarItemKind::Spacer {
                        widths[idx] = each;
                    }
                }
            }
        }

        let mut rects = vec![None; count];
        let button_height = self.button_size.y.min(self.rect.size.y);
        let item_rect = |x: f32, width: f32, item: &ToolbarItem| -> Rect {
            if item.interactive() {
                Rect::new(
                    x,
                    self.rect.origin.y + (self.rect.size.y - button_height) * 0.5,
                    width,
                    button_height,
                )
            } else {
                Rect::new(x, self.rect.origin.y, width, self.rect.size.y)
            }
        };

        let mut x = self.rect.origin.x;
        for &idx in &visible_left {
            let w = widths[idx];
            rects[idx] = Some(item_rect(x, w, &self.items[idx]));
            x += w + self.gap;
        }

        let pinned_start_x = (self.rect.max().x - pinned_w).max(self.rect.origin.x);
        let overflow = overflow_needed.then(|| {
            let max_ov_x = if pinned_indices.is_empty() {
                self.rect.max().x - self.button_size.x
            } else {
                pinned_start_x - self.gap - self.button_size.x
            };
            let ov_x = x.min(max_ov_x).max(self.rect.origin.x);
            Rect::new(
                ov_x,
                self.rect.origin.y + (self.rect.size.y - button_height) * 0.5,
                self.button_size.x,
                button_height,
            )
        });

        let mut px = pinned_start_x;
        for &idx in &pinned_indices {
            let w = widths[idx];
            rects[idx] = Some(item_rect(px, w, &self.items[idx]));
            px += w + self.gap;
        }

        ToolbarLayout {
            rects,
            overflow,
            hidden,
        }
    }
}

/// 溢出弹出菜单内边距（`4px`）。
const OVERFLOW_MENU_PADDING: f32 = 4.0;
/// 溢出弹出菜单单行高度（`32px`）。
const OVERFLOW_MENU_ROW_HEIGHT: f32 = 32.0;
/// 溢出弹出菜单最小宽度（`140px`）。
const OVERFLOW_MENU_MIN_WIDTH: f32 = 140.0;
/// 溢出菜单文本字符估算宽度（`8px`）。
const OVERFLOW_MENU_CHAR_WIDTH: f32 = 8.0;
/// 溢出菜单行水平内边距总和（`32px`）。
const OVERFLOW_MENU_HORIZONTAL_PAD: f32 = 32.0;

/// 溢出弹出菜单中的单个菜单项几何布局。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToolbarOverflowMenuItem {
    /// 在 [`ToolbarDesc::items`] 中的原始索引。
    pub index: usize,
    /// 该项在溢出菜单中的行矩形。
    pub rect: Rect,
}

/// 工具栏溢出弹出菜单的几何布局。
#[derive(Clone, Debug, PartialEq)]
pub struct ToolbarOverflowMenuLayout {
    /// 弹出菜单容器矩形（锚定于 `...` 溢出按钮下方）。
    pub popup_rect: Rect,
    /// 每个被隐藏项在菜单中的行布局。
    pub item_rects: Vec<ToolbarOverflowMenuItem>,
}

/// 工具栏布局结果。
#[derive(Clone, Debug, PartialEq)]
pub struct ToolbarLayout {
    /// 每个项对应的可选矩形。
    pub rects: Vec<Option<Rect>>,
    /// 当空间不足时出现的溢出按钮矩形。
    pub overflow: Option<Rect>,
    /// 被隐藏的项索引列表。
    pub hidden: Vec<usize>,
}

impl ToolbarLayout {
    /// 计算展开后的 `...` 溢出弹出菜单几何布局（经 [`place_adaptive_popup`] 按视口安全区自适应翻转与伸缩）。
    #[must_use]
    pub fn overflow_menu_layout(&self, desc: &ToolbarDesc) -> Option<ToolbarOverflowMenuLayout> {
        let ov_r = self.overflow?;
        let interactive_hidden: Vec<usize> = self
            .hidden
            .iter()
            .copied()
            .filter(|&idx| desc.items.get(idx).is_some_and(ToolbarItem::interactive))
            .collect();
        if interactive_hidden.is_empty() {
            return None;
        }
        let menu_w = interactive_hidden
            .iter()
            .filter_map(|&idx| desc.items.get(idx))
            .map(|it| {
                (it.label.chars().count() as f32 * OVERFLOW_MENU_CHAR_WIDTH
                    + OVERFLOW_MENU_HORIZONTAL_PAD)
                    .max(OVERFLOW_MENU_MIN_WIDTH)
            })
            .fold(OVERFLOW_MENU_MIN_WIDTH, f32::max)
            .min(desc.rect.size.x.max(OVERFLOW_MENU_MIN_WIDTH));
        let menu_h = interactive_hidden.len() as f32 * OVERFLOW_MENU_ROW_HEIGHT
            + OVERFLOW_MENU_PADDING * 2.0;
        let min_h = (OVERFLOW_MENU_ROW_HEIGHT * 3.0 + OVERFLOW_MENU_PADDING * 2.0).min(menu_h);
        let viewport = desc.viewport.unwrap_or_else(|| {
            Rect::new(
                desc.rect.origin.x,
                0.0,
                desc.rect.size.x.max(menu_w + TOOLTIP_VIEWPORT_MARGIN * 2.0),
                crate::DEFAULT_VIEWPORT
                    .1
                    .max(desc.rect.max().y + menu_h + TOOLTIP_VIEWPORT_MARGIN * 2.0),
            )
        });
        let placed = place_adaptive_popup(
            ov_r,
            Vec2::new(menu_w, menu_h),
            Vec2::new(menu_w.min(OVERFLOW_MENU_MIN_WIDTH), min_h),
            viewport,
            Placement::BottomEnd,
            TOOLTIP_VIEWPORT_MARGIN,
        );
        let popup_rect = placed.rect;
        let row_w = (popup_rect.width() - OVERFLOW_MENU_PADDING * 2.0).max(16.0);
        let item_rects = interactive_hidden
            .into_iter()
            .enumerate()
            .map(|(row_idx, index)| ToolbarOverflowMenuItem {
                index,
                rect: Rect::new(
                    popup_rect.origin.x + OVERFLOW_MENU_PADDING,
                    popup_rect.origin.y
                        + OVERFLOW_MENU_PADDING
                        + row_idx as f32 * OVERFLOW_MENU_ROW_HEIGHT,
                    row_w,
                    OVERFLOW_MENU_ROW_HEIGHT - 2.0,
                ),
            })
            .collect();
        Some(ToolbarOverflowMenuLayout {
            popup_rect,
            item_rects,
        })
    }
}

/// 工具栏的实时状态。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolbarState {
    /// 当前处于开启状态的切换按钮集合。
    pub toggles: FxHashSet<u64>,
    /// 溢出菜单是否处于打开状态。
    pub overflow_open: bool,
    /// 溢出菜单列表纵向滚动偏移（逻辑像素）。
    pub overflow_scroll_y: f32,
}

impl ToolbarState {
    /// 创建所有切换按钮均关闭的工具栏状态。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 查询切换按钮是否开启。
    #[must_use]
    pub fn is_on(&self, id: u64) -> bool {
        self.toggles.contains(&id)
    }

    /// 翻转切换按钮状态并返回新状态。
    pub fn toggle(&mut self, id: u64) -> bool {
        if self.toggles.contains(&id) {
            self.toggles.remove(&id);
            false
        } else {
            self.toggles.insert(id);
            true
        }
    }

    /// 切换溢出菜单开关状态。
    pub fn toggle_overflow(&mut self) -> bool {
        self.overflow_open = !self.overflow_open;
        self.overflow_scroll_y = 0.0;
        self.overflow_open
    }

    /// 处理溢出弹出菜单滚轮滚动增量（仅在溢出菜单展开且内容超限时生效，偏移变化时返回 `true`）。
    pub fn handle_wheel(&mut self, desc: &ToolbarDesc, delta_y: f32) -> bool {
        if !self.overflow_open || !delta_y.is_finite() {
            return false;
        }
        let layout = desc.layout();
        let Some(menu) = layout.overflow_menu_layout(desc) else {
            return false;
        };
        let list_vp_h = (menu.popup_rect.height() - OVERFLOW_MENU_PADDING * 2.0).max(0.0);
        let total_h = (menu.item_rects.len().max(1) as f32) * OVERFLOW_MENU_ROW_HEIGHT;
        let max_scroll = (total_h - list_vp_h).max(0.0);
        let current = if self.overflow_scroll_y.is_finite() {
            self.overflow_scroll_y.clamp(0.0, max_scroll)
        } else {
            0.0
        };
        let next = (current + delta_y).clamp(0.0, max_scroll);
        if (next - self.overflow_scroll_y).abs() > f32::EPSILON {
            self.overflow_scroll_y = next;
            true
        } else {
            false
        }
    }

    /// 将宿主 `ScrollableArea` 的绝对纵向偏移同步写入溢出菜单状态并自动钳制。
    pub fn sync_overflow_scroll(&mut self, desc: &ToolbarDesc, scroll_y: f32) {
        let layout = desc.layout();
        let Some(menu) = layout.overflow_menu_layout(desc) else {
            self.overflow_scroll_y = 0.0;
            return;
        };
        let list_vp_h = (menu.popup_rect.height() - OVERFLOW_MENU_PADDING * 2.0).max(0.0);
        let total_h = (menu.item_rects.len().max(1) as f32) * OVERFLOW_MENU_ROW_HEIGHT;
        let max_scroll = (total_h - list_vp_h).max(0.0);
        self.overflow_scroll_y = if scroll_y.is_finite() {
            scroll_y.clamp(0.0, max_scroll)
        } else {
            0.0
        };
    }

    /// 处理工具栏与溢出菜单的点击事件；命中可交互项时返回其 `id`（命中 `...` 按钮则切换溢出菜单并返回 `None`）。
    pub fn handle_click(&mut self, desc: &ToolbarDesc, point: Vec2) -> Option<u64> {
        let layout = desc.layout();
        if self.overflow_open {
            if let Some(menu) = layout.overflow_menu_layout(desc) {
                let list_viewport = Rect::new(
                    menu.popup_rect.origin.x + OVERFLOW_MENU_PADDING,
                    menu.popup_rect.origin.y + OVERFLOW_MENU_PADDING,
                    (menu.popup_rect.width() - OVERFLOW_MENU_PADDING * 2.0).max(0.0),
                    (menu.popup_rect.height() - OVERFLOW_MENU_PADDING * 2.0).max(0.0),
                );
                let vwin = FixedRowVirtualWindow::new(
                    list_viewport,
                    OVERFLOW_MENU_ROW_HEIGHT,
                    menu.item_rects.len(),
                    self.overflow_scroll_y,
                );
                if list_viewport.contains_point(point) {
                    for row_idx in vwin.visible_range() {
                        let Some(entry) = menu.item_rects.get(row_idx) else {
                            continue;
                        };
                        let row_rect = vwin.row_rect_with_height(
                            row_idx,
                            (OVERFLOW_MENU_ROW_HEIGHT - 2.0).max(1.0),
                        );
                        if row_rect.contains_point(point) {
                            if let Some(item) = desc.items.get(entry.index) {
                                if item.kind == ToolbarItemKind::Toggle {
                                    self.toggle(item.id);
                                }
                                self.overflow_open = false;
                                self.overflow_scroll_y = 0.0;
                                return Some(item.id);
                            }
                        }
                    }
                }
            }
        }
        if layout.overflow.is_some_and(|r| r.contains_point(point)) {
            self.toggle_overflow();
            return None;
        }
        for (idx, rect_opt) in layout.rects.iter().enumerate() {
            if let Some(r) = rect_opt {
                if r.contains_point(point) {
                    if let Some(item) = desc.items.get(idx) {
                        if item.interactive() {
                            if item.kind == ToolbarItemKind::Toggle {
                                self.toggle(item.id);
                            }
                            self.overflow_open = false;
                            return Some(item.id);
                        }
                    }
                }
            }
        }
        self.overflow_open = false;
        None
    }
}

/// 工具栏绘制所用的颜色槽位。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToolbarTokens {
    /// 工具栏背景。
    pub bar: Token,
    /// 底部细分隔线。
    pub border: Token,
    /// 空闲按钮。
    pub item: Token,
    /// 悬停按钮。
    pub item_hover: Token,
    /// 按下的切换按钮。
    pub item_on: Token,
    /// 图标与标签。
    pub icon: Token,
    /// 按下状态切换按钮的图标。
    pub icon_on: Token,
    /// 分隔符。
    pub separator: Token,
    /// 标签文本。
    pub text: Token,
    /// 键盘焦点环。
    pub focus_ring: Token,
}

impl ToolbarTokens {
    /// 标准配色集。
    #[must_use]
    pub fn standard() -> Self {
        Self {
            bar: Token::HEADER_BG,
            border: Token::DIVIDER,
            item: Token::NONE,
            // WinUI `AppBarButton` 的指针悬停底色为 `SubtleFillColorSecondaryBrush`，即 HOVER 令牌。
            item_hover: Token::HOVER,
            item_on: Token::PRIMARY_SOFT,
            icon: Token::TEXT_SECONDARY,
            icon_on: Token::PRIMARY,
            separator: Token::DIVIDER,
            text: Token::TEXT_SECONDARY,
            focus_ring: Token::FOCUS_RING,
        }
    }
}

/// 构造工具栏的声明式 [`unbound_input::FocusScope`]（`TabNavigationMode::Once` + 水平循环漫游）。
#[must_use]
pub const fn toolbar_focus_scope(node: u64) -> unbound_input::FocusScope {
    unbound_input::FocusScope::new(unbound_input::ScopeId::from_raw(node))
        .with_navigation(unbound_input::TabNavigationMode::Once)
        .with_roving(
            unbound_input::RovingPolicy::linear(
                unbound_input::RovingOrientation::Horizontal,
                true,
            )
            .with_activation(unbound_input::RovingActivation::ManualActivate),
        )
}

/// 输出工具栏背景及其底部细分隔线。
#[must_use]
pub fn emit_toolbar(desc: &ToolbarDesc, tokens: ToolbarTokens) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(2);
    primitives.push(crate::primitive::surface(
        desc.rect, 0.0, tokens.bar, desc.z,
    ));
    let line = Rect::new(
        desc.rect.origin.x,
        desc.rect.max().y - 1.0,
        desc.rect.size.x,
        1.0,
    );
    primitives.push(instance(
        line,
        [0.0; 4],
        tokens.border,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Line,
        SubElement::Background,
        desc.z,
    ));
    let hit = Some(
        HitRegion::new(0, CONTROL_LAYER, u32::from(desc.z), desc.rect)
            .with_cursor(CursorKind::Default)
            .with_block_ancestor_hover(true),
    );
    WidgetOutput {
        primitives,
        hit,
        ..WidgetOutput::default()
    }
}

/// 输出单个工具栏项。
///
/// 分隔符、空白占位符与标签仅输出装饰图元；按钮与切换按钮还会输出命中区域与语义节点。
#[must_use]
pub fn emit_toolbar_item(
    desc: &ToolbarDesc,
    state: &ToolbarState,
    index: usize,
    rect: Rect,
    control: ControlState,
    label: &[GlyphQuad],
    tokens: ToolbarTokens,
) -> WidgetOutput {
    let Some(item) = desc.items.get(index) else {
        return WidgetOutput::default();
    };
    match item.kind {
        ToolbarItemKind::Separator => {
            let x = rect.origin.x + rect.size.x * 0.5;
            let inset = rect.size.y * 0.18;
            let rule = Rect::new(x, rect.origin.y + inset, 1.0, rect.size.y - inset * 2.0);
            WidgetOutput {
                primitives: vec![instance(
                    rule,
                    [0.0; 4],
                    tokens.separator,
                    Token::NONE,
                    0.0,
                    0.0,
                    PrimType::Line,
                    SubElement::Content,
                    desc.z,
                )],
                ..WidgetOutput::default()
            }
        }
        ToolbarItemKind::Spacer => WidgetOutput::default(),
        ToolbarItemKind::Label => {
            let mut primitives = Vec::with_capacity(label.len());
            let mut payloads = Vec::with_capacity(label.len());
            glyphs(label, tokens.text, desc.z, &mut primitives, &mut payloads);
            WidgetOutput {
                primitives,
                payloads,
                hit: None,
                a11y: Some(A11yNode::new(Role::Label, item.label.clone(), rect)),
                focusable: false,
                ..Default::default()
            }
        }
        ToolbarItemKind::Button | ToolbarItemKind::Toggle => {
            let on = item.kind == ToolbarItemKind::Toggle && state.is_on(item.id);
            let disabled = control.disabled;
            let mut primitives = Vec::with_capacity(3 + label.len());
            let mut payloads = Vec::with_capacity(label.len());
            let mut icons = Vec::new();
            let fill = if on {
                tokens.item_on
            } else if control.phase == PointerPhase::Hovered {
                tokens.item_hover
            } else {
                tokens.item
            };
            let ink = if disabled {
                Token::TEXT_DISABLED
            } else if on {
                tokens.icon_on
            } else {
                tokens.icon
            };
            // WinUI `ControlCornerRadius` = 4。
            primitives.push(outlined(rect, 4.0, fill, Token::NONE, 0.0, 0.0, desc.z));
            if item.icon != WidgetIcon::None {
                let icon_size = 16.0_f32
                    .min(rect.width().max(0.0))
                    .min(rect.height().max(0.0));
                let icon_rect = if label.is_empty() {
                    rect
                } else {
                    Rect::new(
                        rect.origin.x + 8.0,
                        rect.origin.y + (rect.height() - icon_size) * 0.5,
                        icon_size,
                        icon_size,
                    )
                };
                push_widget_icon_command(
                    &item.icon,
                    icon_rect,
                    icon_size,
                    ink,
                    disabled,
                    desc.z.saturating_add(1),
                    &mut icons,
                );
            }
            glyphs(
                label,
                if on { tokens.icon_on } else { tokens.icon },
                desc.z,
                &mut primitives,
                &mut payloads,
            );
            let focus_visual = (control.focus_visible)
                .then(|| crate::FocusVisualSpec::standard(rect, 4.0));

            let hit = (!disabled).then(|| {
                HitRegion::new(
                    item.id,
                    CONTROL_LAYER,
                    u32::from(desc.z.saturating_add(1)),
                    rect,
                )
                .with_shape(Shape::Rounded { radii: [4.0; 4], corner_n: 2.0 })
                .with_cursor(CursorKind::Pointer)
            });
            let mut a11y = A11yNode::new(Role::Button, item.label.clone(), rect)
                .clickable()
                .disabled(disabled);
            a11y.selected = on;

            let mut out = WidgetOutput {
                primitives,
                payloads,
                icons,
                hit,
                a11y: Some(a11y),
                focusable: !disabled,
                focus_visual,
                ..Default::default()
            };
            if !disabled {
                out.push_focus_node(
                    unbound_input::FocusNode::new(unbound_input::FocusId::new(item.id))
                        .with_activation(unbound_input::ActivationPolicy::Button),
                );
            }
            out
        }
    }
}

/// 输出“...”溢出按钮（对齐 Win11 CommandBar 三点更多图标）。
#[must_use]
pub fn emit_toolbar_overflow(
    node: u64,
    rect: Rect,
    control: ControlState,
    tokens: ToolbarTokens,
    z: u16,
) -> WidgetOutput {
    let disabled = control.disabled;
    // WinUI `AppBarButton` 悬停态使用 `SubtleFillColorSecondaryBrush`，即 HOVER 令牌。
    let fill = if control.phase == PointerPhase::Hovered {
        Token::HOVER
    } else {
        tokens.item
    };
    let mut primitives = Vec::with_capacity(1);
    let mut icons = Vec::with_capacity(1);
    // WinUI `ControlCornerRadius` = 4。
    primitives.push(outlined(rect, 4.0, fill, Token::NONE, 0.0, 0.0, z));
    icons.push(IconDrawCommand::centered(
        IconSource::fluent(FluentIcon::MoreHorizontal),
        rect,
        16.0,
        IconRenderOptions::new(tokens.icon)
            .with_disabled(disabled)
            .with_z(z.saturating_add(1)),
    ));
    let hit = (!disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(z.saturating_add(1)), rect)
            .with_shape(Shape::Rounded { radii: [4.0; 4], corner_n: 2.0 })
            .with_cursor(CursorKind::Pointer)
    });
    let mut out = WidgetOutput {
        primitives,
        icons,
        hit,
        a11y: Some(
            A11yNode::new(Role::Button, "More tools", rect)
                .clickable()
                .disabled(disabled),
        ),
        focusable: !disabled,
        ..Default::default()
    };
    if !disabled {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_activation(unbound_input::ActivationPolicy::Button),
        );
    }
    out
}

/// 输出展开后的 `...` 溢出弹出菜单（含浮层底板、行高光与可点击子命中区）。
#[must_use]
pub fn emit_toolbar_overflow_menu(
    desc: &ToolbarDesc,
    layout: &ToolbarLayout,
    state: &ToolbarState,
    tokens: ToolbarTokens,
) -> WidgetOutput {
    if !state.overflow_open {
        return WidgetOutput::default();
    }
    let Some(menu) = layout.overflow_menu_layout(desc) else {
        return WidgetOutput::default();
    };
    let overlay_key = desc
        .items
        .first()
        .map_or(0x5442_4F56_0001, |item| item.id ^ 0x5442_4F56_0001);
    let mut overlay = crate::OverlaySurface::menu(overlay_key, menu.popup_rect);
    overlay.primitives.push(outlined(
        menu.popup_rect,
        8.0,
        Token::OVERLAY_BG,
        Token::CARD_BORDER,
        1.0,
        4.0,
        0,
    ));
    overlay.hits.push(
        HitRegion::new(overlay_key, CONTROL_LAYER, 0, menu.popup_rect)
            .with_cursor(CursorKind::Default),
    );
    let list_viewport = Rect::new(
        menu.popup_rect.origin.x + OVERFLOW_MENU_PADDING,
        menu.popup_rect.origin.y + OVERFLOW_MENU_PADDING,
        (menu.popup_rect.width() - OVERFLOW_MENU_PADDING * 2.0).max(0.0),
        (menu.popup_rect.height() - OVERFLOW_MENU_PADDING * 2.0).max(0.0),
    );
    let vwin = FixedRowVirtualWindow::new(
        list_viewport,
        OVERFLOW_MENU_ROW_HEIGHT,
        menu.item_rects.len(),
        state.overflow_scroll_y,
    );
    let mut out = WidgetOutput::default();
    // 显式声明 ScrollPersistence::Ephemeral（ADR-0062），超限时激活按需滚动。
    vwin.register_popup_ephemeral_scroll(overlay_key ^ 0x5343_524C, menu.popup_rect, &mut out);
    let clip_idx = vwin.push_viewport_clip(&mut overlay);
    let prim_start = overlay.primitives.len();
    let icon_start = overlay.icons.len();
    for row_idx in vwin.visible_range() {
        let Some(entry) = menu.item_rects.get(row_idx) else {
            continue;
        };
        let Some(item) = desc.items.get(entry.index) else {
            continue;
        };
        let row_rect = vwin.row_rect_with_height(row_idx, (OVERFLOW_MENU_ROW_HEIGHT - 2.0).max(1.0));
        if !vwin.is_row_visible(row_rect) {
            continue;
        }
        let on = item.kind == ToolbarItemKind::Toggle && state.is_on(item.id);
        let row_fill = if on { tokens.item_on } else { Token::NONE };
        overlay.primitives.push(outlined(
            row_rect,
            4.0,
            row_fill,
            Token::NONE,
            0.0,
            0.0,
            1,
        ));
        if item.icon != WidgetIcon::None {
            let icon_size = 16.0_f32
                .min(row_rect.width().max(0.0))
                .min(row_rect.height().max(0.0));
            let icon_rect = Rect::new(
                row_rect.origin.x + 8.0,
                row_rect.origin.y + (row_rect.height() - icon_size) * 0.5,
                icon_size,
                icon_size,
            );
            push_widget_icon_command(
                &item.icon,
                icon_rect,
                icon_size,
                if on { tokens.icon_on } else { tokens.icon },
                false,
                2,
                &mut overlay.icons,
            );
        }
        let mut a11y = A11yNode::new(Role::MenuItem, item.label.clone(), row_rect).clickable();
        a11y.selected = on;
        overlay.with_sub_control(
            item.id,
            HitRegion::new(item.id, CONTROL_LAYER, 1, row_rect)
                .with_shape(Shape::Rounded { radii: [4.0; 4], corner_n: 2.0 })
                .with_cursor(CursorKind::Pointer),
            a11y,
            false,
        );
    }
    for prim in &mut overlay.primitives[prim_start..] {
        prim.clip_idx = clip_idx;
    }
    for icon in &mut overlay.icons[icon_start..] {
        icon.clip_idx = clip_idx;
    }
    out.overlays.push(overlay);
    out
}

/// 状态栏分段贴靠的边缘。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatusAlign {
    /// 左边缘。
    #[default]
    Left,
    /// 右边缘。
    Right,
}

/// 单个状态栏分段。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusSegment {
    /// 稳定标识，同时用作节点 ID。
    pub id: u64,
    /// 可见文本。
    pub label: String,
    /// 分段贴靠的边缘。
    pub align: StatusAlign,
}

impl StatusSegment {
    /// 创建左对齐分段。
    #[must_use]
    pub fn left(id: u64, label: impl Into<String>) -> Self {
        Self {
            id,
            label: label.into(),
            align: StatusAlign::Left,
        }
    }

    /// 创建右对齐分段。
    #[must_use]
    pub fn right(id: u64, label: impl Into<String>) -> Self {
        Self {
            id,
            label: label.into(),
            align: StatusAlign::Right,
        }
    }
}

/// 状态栏的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct StatusBarDesc {
    /// 状态栏矩形。
    pub rect: Rect,
    /// 分段列表。
    pub segments: Vec<StatusSegment>,
    /// 单个分段内部的水平内边距。
    pub padding: f32,
    /// 绘制顺序键。
    pub z: u16,
}

impl StatusBarDesc {
    /// 使用指定分段列表创建状态栏。
    #[must_use]
    pub fn new(rect: Rect, segments: Vec<StatusSegment>) -> Self {
        Self {
            rect,
            segments,
            padding: 10.0,
            z: 690,
        }
    }

    /// 每个分段的测量或估算宽度。
    #[must_use]
    pub fn widths(&self) -> Vec<f32> {
        self.segments
            .iter()
            .map(|segment| segment.label.chars().count() as f32 * 7.0 + self.padding * 2.0)
            .collect()
    }

    /// 布局所有分段：左对齐分段从左向右排布，右对齐分段从右向左排布。
    /// 两组永不重叠；若发生冲突，则丢弃靠后的分段。
    #[must_use]
    pub fn layout(&self, widths: &[f32]) -> Vec<Option<Rect>> {
        let mut rects = vec![None; self.segments.len()];
        let mut left = self.rect.origin.x;
        let right_edge = self.rect.max().x;
        let mut right = right_edge;
        for (index, segment) in self.segments.iter().enumerate() {
            let width = widths.get(index).copied().unwrap_or(0.0);
            match segment.align {
                StatusAlign::Left => {
                    if left + width <= right {
                        rects[index] =
                            Some(Rect::new(left, self.rect.origin.y, width, self.rect.size.y));
                        left += width;
                    }
                }
                StatusAlign::Right => {
                    if right - width >= left {
                        right -= width;
                        rects[index] = Some(Rect::new(
                            right,
                            self.rect.origin.y,
                            width,
                            self.rect.size.y,
                        ));
                    }
                }
            }
        }
        rects
    }
}

/// 输出状态栏背景及其顶部细分隔线。
#[must_use]
pub fn emit_status_bar(desc: &StatusBarDesc, tokens: ToolbarTokens) -> WidgetOutput {
    let primitives = vec![
        crate::primitive::surface(desc.rect, 0.0, tokens.bar, desc.z),
        instance(
            Rect::new(
                desc.rect.origin.x,
                desc.rect.origin.y,
                desc.rect.size.x,
                1.0,
            ),
            [0.0; 4],
            tokens.border,
            Token::NONE,
            0.0,
            0.0,
            PrimType::Line,
            SubElement::Background,
            desc.z,
        ),
    ];
    WidgetOutput {
        primitives,
        ..WidgetOutput::default()
    }
}

/// 输出单个状态分段。
#[must_use]
pub fn emit_status_segment(
    desc: &StatusBarDesc,
    rect: Rect,
    segment: &StatusSegment,
    label: &[GlyphQuad],
    tokens: ToolbarTokens,
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(label.len());
    let mut payloads = Vec::with_capacity(label.len());
    glyphs(label, tokens.text, desc.z, &mut primitives, &mut payloads);
    WidgetOutput {
        primitives,
        payloads,
        hit: None,
        a11y: Some(A11yNode::new(Role::Label, segment.label.clone(), rect)),
        focusable: false,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> ToolbarDesc {
        ToolbarDesc::new(
            Rect::new(0.0, 0.0, 300.0, 32.0),
            vec![
                ToolbarItem::button(1, "Bold"),
                ToolbarItem::toggle(2, "Italic"),
                ToolbarItem::separator(),
                ToolbarItem::button(3, "Link"),
            ],
        )
    }

    #[test]
    fn items_are_laid_out_left_to_right() {
        let desc = desc();
        let layout = desc.layout();
        assert!(layout.overflow.is_none());
        assert_eq!(layout.rects[0].expect("button").origin.x, 0.0);
        assert_eq!(layout.rects[1].expect("toggle").origin.x, 36.0);
        assert_eq!(layout.hidden.len(), 0);
    }

    #[test]
    fn a_narrow_toolbar_folds_its_tail_into_overflow() {
        let mut desc = desc();
        desc.rect.size.x = 100.0;
        let layout = desc.layout();
        assert!(layout.overflow.is_some());
        assert!(!layout.hidden.is_empty());
        let overflow = layout.overflow.expect("overflow");
        assert_eq!(overflow.max().x, 100.0);
        // 任何可见项均不与溢出按钮重叠。
        for rect in layout.rects.iter().flatten() {
            assert!(rect.max().x <= overflow.origin.x);
        }
    }

    #[test]
    fn a_spacer_absorbs_the_leftover_width() {
        let mut desc = desc();
        desc.items = vec![ToolbarItem::button(1, "A"), ToolbarItem::spacer()];
        let layout = desc.layout();
        let spacer = layout.rects[1].expect("spacer");
        assert!((spacer.size.x - (300.0 - 36.0)).abs() < 1e-3);
    }

    #[test]
    fn toggles_flip_and_are_remembered() {
        let mut state = ToolbarState::new();
        assert!(!state.is_on(2));
        assert!(state.toggle(2));
        assert!(state.is_on(2));
        assert!(!state.toggle(2));
        assert!(!state.is_on(2));
    }

    #[test]
    fn a_button_is_pickable_and_a_separator_is_not() {
        let desc = desc();
        let state = ToolbarState::new();
        let layout = desc.layout();
        let tokens = ToolbarTokens::standard();
        let button = emit_toolbar_item(
            &desc,
            &state,
            0,
            layout.rects[0].expect("button"),
            ControlState::default(),
            &[],
            tokens,
        );
        assert_eq!(button.hit.expect("pickable").node, 1);
        assert_eq!(button.a11y.expect("reachable").role, Role::Button);

        let separator = emit_toolbar_item(
            &desc,
            &state,
            2,
            layout.rects[2].expect("separator"),
            ControlState::default(),
            &[],
            tokens,
        );
        assert!(separator.hit.is_none());
        assert!(separator.a11y.is_none());
    }

    #[test]
    fn a_pressed_toggle_uses_the_on_tokens() {
        let desc = desc();
        let mut state = ToolbarState::new();
        state.toggle(2);
        let layout = desc.layout();
        let tokens = ToolbarTokens::standard();
        let output = emit_toolbar_item(
            &desc,
            &state,
            1,
            layout.rects[1].expect("toggle"),
            ControlState::default(),
            &[],
            tokens,
        );
        assert_eq!(
            output.primitives[0].fill_token_or_uv,
            tokens.item_on.raw() as u32
        );
        assert!(output.a11y.expect("reachable").selected);
    }

    #[test]
    fn the_overflow_button_is_pickable() {
        let output = emit_toolbar_overflow(
            99,
            Rect::new(0.0, 0.0, 30.0, 30.0),
            ControlState::default(),
            ToolbarTokens::standard(),
            10,
        );
        assert_eq!(output.hit.expect("pickable").node, 99);
        assert_eq!(output.a11y.expect("reachable").role, Role::Button);
    }

    #[test]
    fn status_segments_hug_their_edges() {
        let desc = StatusBarDesc::new(
            Rect::new(0.0, 0.0, 400.0, 22.0),
            vec![
                StatusSegment::left(1, "Ready"),
                StatusSegment::right(2, "UTF-8"),
                StatusSegment::right(3, "Ln 1"),
            ],
        );
        let widths = desc.widths();
        let rects = desc.layout(&widths);
        assert_eq!(rects[0].expect("left").origin.x, 0.0);
        // 右对齐分段从右边缘向内排布，因此第一个右分段紧贴边缘，下一个位于其左侧。
        //
        //
        assert_eq!(rects[1].expect("right").max().x, 400.0);
        assert_eq!(
            rects[2].expect("right").max().x,
            rects[1].expect("right").origin.x
        );
    }

    #[test]
    fn status_segments_never_overlap() {
        let mut desc = StatusBarDesc::new(
            Rect::new(0.0, 0.0, 60.0, 22.0),
            vec![
                StatusSegment::left(1, "Left side is long"),
                StatusSegment::right(2, "Right side is long too"),
            ],
        );
        desc.padding = 0.0;
        let rects = desc.layout(&desc.widths());
        assert!(
            rects.iter().any(Option::is_none)
                || rects[0].expect("left").max().x <= rects[1].expect("right").origin.x
        );
    }

    #[test]
    fn a_status_segment_is_a_label() {
        let desc = StatusBarDesc::new(Rect::new(0.0, 0.0, 400.0, 22.0), Vec::new());
        let segment = StatusSegment::left(1, "Ready");
        let rect = Rect::new(0.0, 0.0, 50.0, 22.0);
        let output = emit_status_segment(&desc, rect, &segment, &[], ToolbarTokens::standard());
        assert_eq!(output.a11y.expect("reachable").role, Role::Label);
        assert!(output.hit.is_none());
    }

    #[test]
    fn command_bar_44_48px_metrics_and_pinned_right_overflow_at_960_and_1600() {
        assert!((44.0..=48.0).contains(&TOOLBAR_HEIGHT));
        assert!((TOOLBAR_BUTTON - 32.0).abs() < f32::EPSILON);

        let items = vec![
            ToolbarItem::button(1, "New").with_width(88.0),
            ToolbarItem::separator(),
            ToolbarItem::button(2, "Cut").with_width(80.0),
            ToolbarItem::button(3, "Copy").with_width(80.0),
            ToolbarItem::button(4, "Paste").with_width(84.0),
            ToolbarItem::button(5, "Rename").with_width(92.0),
            ToolbarItem::button(6, "Share").with_width(84.0),
            ToolbarItem::button(7, "Delete").with_width(88.0),
            ToolbarItem::separator(),
            ToolbarItem::button(8, "Sort").with_width(88.0),
            ToolbarItem::button(9, "View").with_width(88.0),
            ToolbarItem::button(10, "Filter").with_width(88.0),
            ToolbarItem::button(11, "Properties").with_width(108.0),
            ToolbarItem::spacer(),
            ToolbarItem::toggle(100, "Details")
                .with_width(96.0)
                .pinned_right(),
            ToolbarItem::toggle(101, "Preview")
                .with_width(96.0)
                .pinned_right(),
        ];

        // 1600px 宽屏：所有项均可见，无溢出按钮，右侧固定项紧贴右边界且零裁切
        let wide_desc =
            ToolbarDesc::new(Rect::new(0.0, 0.0, 1600.0, TOOLBAR_HEIGHT), items.clone());
        assert!((4.0..=8.0).contains(&wide_desc.gap));
        let wide_layout = wide_desc.layout();
        assert!(wide_layout.overflow.is_none());
        assert!(wide_layout.hidden.is_empty());
        let p100_wide = wide_layout.rects[14].expect("pinned 100 at 1600");
        let p101_wide = wide_layout.rects[15].expect("pinned 101 at 1600");
        assert!((p101_wide.max().x - 1600.0).abs() < 1e-3);
        assert!(p100_wide.max().x <= p101_wide.origin.x);

        // 960px 窄窗：中间低频项自动收进 `...` 溢出菜单，右侧固定项零裁切且零重叠
        let narrow_desc = ToolbarDesc::new(Rect::new(0.0, 0.0, 960.0, TOOLBAR_HEIGHT), items);
        let narrow_layout = narrow_desc.layout();
        let ov_r = narrow_layout.overflow.expect("overflow button at 960");
        assert!(!narrow_layout.hidden.is_empty());
        let p100 = narrow_layout.rects[14].expect("pinned 100 at 960");
        let p101 = narrow_layout.rects[15].expect("pinned 101 at 960");
        assert!(p100.origin.x >= 0.0);
        assert!(p101.max().x <= 960.0 + 1e-3);
        assert!(ov_r.max().x <= p100.origin.x + 1e-3);
        for (idx, r_opt) in narrow_layout.rects.iter().enumerate() {
            if idx < 14 {
                if let Some(r) = r_opt {
                    assert!(
                        r.max().x <= ov_r.origin.x + 1e-3,
                        "visible middle item {idx} overlaps overflow button"
                    );
                }
            }
        }

        // 点击 `...` 展开溢出菜单、验证菜单发射输出并点击其中被折叠项触发对应 id
        let mut state = ToolbarState::new();
        assert_eq!(state.handle_click(&narrow_desc, ov_r.center()), None);
        assert!(state.overflow_open);
        let menu = narrow_layout
            .overflow_menu_layout(&narrow_desc)
            .expect("overflow menu layout");
        assert!(menu.popup_rect.max().x <= 960.0 + 1e-3);
        let menu_out = emit_toolbar_overflow_menu(
            &narrow_desc,
            &narrow_layout,
            &state,
            ToolbarTokens::standard(),
        );
        assert_eq!(menu_out.overlays.len(), 1);
        assert!(!menu_out.overlays[0].primitives.is_empty());
        assert_eq!(menu_out.overlays[0].hits.len(), menu.item_rects.len() + 1);
        let first_entry = menu.item_rects[0];
        let expected_id = narrow_desc.items[first_entry.index].id;
        assert_eq!(
            state.handle_click(&narrow_desc, first_entry.rect.center()),
            Some(expected_id)
        );
        assert!(!state.overflow_open);
    }

    #[test]
    fn toolbar_item_emits_duotone_icon_with_stable_shape_across_24_states() {
        use crate::icon_renderer::IconEmitContext;
        use unbound_icons::{DuotonePreset, IconAtlas};

        let desc = ToolbarDesc::new(
            Rect::new(0.0, 0.0, 200.0, 32.0),
            vec![
                ToolbarItem::button(1, "Copy").with_icon(DuotonePreset::Copy),
                ToolbarItem::toggle(2, "Filter").with_icon(DuotonePreset::Filter),
            ],
        );
        let layout = desc.layout();
        let tokens = ToolbarTokens::standard();
        let state = ToolbarState::new();
        let mut atlas = IconAtlas::new();
        let mut counts = Vec::new();

        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let control = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        let mut out = emit_toolbar_item(
                            &desc,
                            &state,
                            0,
                            layout.rects[0].expect("button"),
                            control,
                            &[],
                            tokens,
                        );
                        assert_eq!(out.icons.len(), 1);
                        assert_eq!(out.icons[0].options.disabled, disabled);
                        IconEmitContext::new(&mut atlas, 1.0).resolve_widget_output(&mut out);
                        counts.push(out.primitives.len());
                    }
                }
            }
        }
        assert!(
            counts.windows(2).all(|pair| pair[0] == pair[1]),
            "ToolbarItem 24-state primitive counts diverged: {counts:?}"
        );
        assert!(counts[0] > 2);
    }

    #[test]
    fn toolbar_background_blocks_ancestor_hover_and_items_elevate_above_bar() {
        use unbound_input::{PointerConfig, Router};

        let mut desc = desc();
        desc.z = 120;
        let state = ToolbarState::new();
        let layout = desc.layout();
        let tokens = ToolbarTokens::standard();

        let bar = emit_toolbar(&desc, tokens);
        let bar_hit = bar.hit.clone().expect("toolbar bar hit barrier");
        assert_eq!(bar_hit.node, 0);
        assert_eq!(bar_hit.layer, CONTROL_LAYER);
        assert_eq!(bar_hit.z, 120);
        assert_eq!(bar_hit.bounds, desc.rect);
        assert_eq!(bar_hit.cursor, Some(CursorKind::Default));
        assert!(bar_hit.block_ancestor_hover);

        let btn_rect = layout.rects[0].expect("button");
        let button = emit_toolbar_item(
            &desc,
            &state,
            0,
            btn_rect,
            ControlState::default(),
            &[],
            tokens,
        );
        let btn_hit = button.hit.clone().expect("button hit");
        assert_eq!(btn_hit.z, 121);

        let toggle_rect = layout.rects[1].expect("toggle");
        let toggle = emit_toolbar_item(
            &desc,
            &state,
            1,
            toggle_rect,
            ControlState::default(),
            &[],
            tokens,
        );
        let toggle_hit = toggle.hit.clone().expect("toggle hit");
        assert_eq!(toggle_hit.z, 121);

        // 即使按钮先于工具栏背景推送，按钮仍因 z + 1 胜出；空白间隙则由背景屏障拦截，不穿透至底层舞台。
        let mut collector = crate::SceneCollector::default();
        let stage_hit =
            HitRegion::new(9000, CONTROL_LAYER, 10, desc.rect).with_ancestor_hover(true);
        collector.push(
            9000,
            WidgetOutput {
                hit: Some(stage_hit),
                ..WidgetOutput::default()
            },
        );
        collector.push(1, button);
        collector.push(2, toggle);
        collector.push(8000, bar);

        let mut router = Router::new(PointerConfig::default());
        router.set_regions(collector.regions);
        let _ = router.pointer_move(btn_rect.center());
        assert_eq!(router.hover(), Some(1));
        assert!(!router.is_hovered(9000));

        // 悬停在分隔符所在空白处：命中工具栏背景屏障，且不向底层舞台传播祖先悬停。
        let sep_rect = layout.rects[2].expect("separator");
        let _ = router.pointer_move(sep_rect.center());
        assert_eq!(router.hover(), Some(0));
        assert!(!router.is_hovered(9000));

        // 确认点击按钮同样不会被后推送的背景吞掉。
        let _ = router.pointer_down(btn_rect.center(), 0.0);
        assert_eq!(router.hover(), Some(1));
    }

    #[test]
    fn toolbar_item_z_saturates_at_u16_max() {
        let mut desc = desc();
        desc.z = u16::MAX;
        let state = ToolbarState::new();
        let layout = desc.layout();
        let button = emit_toolbar_item(
            &desc,
            &state,
            0,
            layout.rects[0].expect("button"),
            ControlState::default(),
            &[],
            ToolbarTokens::standard(),
        );
        assert_eq!(button.hit.expect("button hit").z, u32::from(u16::MAX));
    }

    #[test]
    fn overflow_menu_wheel_updates_scroll_and_shifts_visible_rows() {
        let items: Vec<ToolbarItem> = (1..=20u64)
            .map(|id| ToolbarItem::button(id, format!("Action {id}")))
            .collect();
        let desc = ToolbarDesc::new(Rect::new(0.0, 0.0, 120.0, 36.0), items)
            .with_viewport(Rect::new(0.0, 0.0, 640.0, 220.0));
        let layout = desc.layout();
        let mut state = ToolbarState::new();
        state.overflow_open = true;

        let before = emit_toolbar_overflow_menu(&desc, &layout, &state, ToolbarTokens::standard());
        let first_before = before.overlays[0]
            .a11y
            .first()
            .expect("overflow menu must emit visible row")
            .1
            .label
            .clone();

        assert!(state.handle_wheel(&desc, OVERFLOW_MENU_ROW_HEIGHT * 3.0));
        assert!(state.overflow_scroll_y >= OVERFLOW_MENU_ROW_HEIGHT * 2.5);

        let after = emit_toolbar_overflow_menu(&desc, &layout, &state, ToolbarTokens::standard());
        let first_after = after.overlays[0]
            .a11y
            .first()
            .expect("scrolled overflow menu must emit visible row")
            .1
            .label
            .clone();
        assert_ne!(
            first_before, first_after,
            "wheel scroll must advance visible rows in toolbar overflow menu"
        );
    }
}
