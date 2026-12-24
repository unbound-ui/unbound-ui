//! 独立可复用响应式底部状态栏标准控件（[`ResponsiveStatusBarDesc`] / [`StatusBarState`] / [`emit_responsive_status_bar`]）。
//!
//! 统一封装桌面应用与工具面板底部状态条的公共契约：
//! 1. **优先级折叠（`P0` / `P1` / `P2`）**：随容器宽度收窄，自动按 `P2 -> P1 -> P0(尾项)` 顺序隐藏低优先级条目，
//!    避免文本硬截断或重叠；
//! 2. **`+N` 溢出 Popover 菜单**：当存在被折叠条目时在右端展示可点击 `+N` 按钮，点击向上弹出完整溢出清单，
//!    支持 `Esc` 键与外部点击关闭；
//! 3. **语义化无障碍与 Design Token**：全部色彩走语义 Token（原生适配浅/深色主题），输出 `Role::Status`、
//!    `Role::Button` 与 `Role::Menu` / `Role::MenuItem` 无障碍节点。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::{PrimType, SubElement};
use unbound_input::{CursorKind, HitLayer, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;

use crate::WidgetOutput;
use crate::primitive::{instance, surface};
use crate::switch::CONTROL_LAYER;

/// 状态栏条目默认高度（逻辑像素）。
pub const STATUS_BAR_DEFAULT_HEIGHT: f32 = 24.0;
/// 溢出 Popover 单行高度（逻辑像素）。
pub const STATUS_BAR_POPOVER_ROW_HEIGHT: f32 = 26.0;
/// 溢出 Popover 内边距（逻辑像素）。
pub const STATUS_BAR_POPOVER_PADDING: f32 = 6.0;
/// 溢出 Popover 与底栏间距（逻辑像素）。
pub const STATUS_BAR_POPOVER_GAP: f32 = 4.0;
/// 溢出 Popover 最小宽度（逻辑像素）。
pub const STATUS_BAR_POPOVER_MIN_WIDTH: f32 = 180.0;

/// 状态栏条目保留优先级：容器收窄时按 `P2 -> P1 -> P0` 顺序折叠进 `+N` 溢出菜单。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum StatusBarPriority {
    /// 关键核心指标（最高优先级，最后折叠）。
    P0 = 0,
    /// 标准辅助指标（中等优先级，次先折叠）。
    #[default]
    P1 = 1,
    /// 低优先级扩展信息（空间不足时最先折叠）。
    P2 = 2,
}

/// 状态栏条目对齐分组。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum StatusBarAlign {
    /// 左端主信息区。
    #[default]
    Start,
    /// 右端状态指标区（紧邻 `+N` 溢出按钮左侧）。
    End,
}

/// 状态栏条目语义色调（均映射至语义化 Design Token）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum StatusBarTone {
    /// 默认次要中性文本。
    #[default]
    Neutral,
    /// 主强调色。
    Accent,
    /// 正常/成功语义色。
    Success,
    /// 警告语义色。
    Warning,
    /// 错误/危险语义色。
    Danger,
}

impl StatusBarTone {
    /// 映射为对应的语义前景 Token。
    #[must_use]
    pub const fn text_token(self) -> Token {
        match self {
            Self::Neutral => Token::TEXT_SECONDARY,
            Self::Accent => Token::PRIMARY,
            Self::Success => Token::SUCCESS,
            Self::Warning => Token::WARNING,
            Self::Danger => Token::ERROR,
        }
    }
}

/// 单个状态栏条目描述。
#[derive(Debug, Clone, PartialEq)]
pub struct StatusBarItem {
    /// 条目稳定标识（用于业务事件分发或无障碍描述）。
    pub id: String,
    /// 条目主标签。
    pub label: String,
    /// 可选附加值（如 `60 FPS`、`1280×800`）。
    pub value: Option<String>,
    /// 响应式折叠优先级。
    pub priority: StatusBarPriority,
    /// 水平停靠分区（左端或右端）。
    pub align: StatusBarAlign,
    /// 语义色调。
    pub tone: StatusBarTone,
    /// 可选预设宽度（逻辑像素；`<= 0.0` 时按文本字符数自动估算）。
    pub estimated_width: f32,
    /// 是否可点击交互（例如切换开关或跳转面板）。
    pub interactive: bool,
    /// 可选辅助提示文案。
    pub tooltip: Option<String>,
}

impl StatusBarItem {
    /// 创建默认 `P1` 优先级、左对齐的中性状态栏条目。
    #[must_use]
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            value: None,
            priority: StatusBarPriority::P1,
            align: StatusBarAlign::Start,
            tone: StatusBarTone::Neutral,
            estimated_width: 0.0,
            interactive: false,
            tooltip: None,
        }
    }

    /// 设置附加值文本。
    #[must_use]
    pub fn with_value(mut self, value: impl Into<String>) -> Self {
        self.value = Some(value.into());
        self
    }

    /// 设置响应式折叠优先级。
    #[must_use]
    pub const fn with_priority(mut self, priority: StatusBarPriority) -> Self {
        self.priority = priority;
        self
    }

    /// 设置水平对齐分区。
    #[must_use]
    pub const fn with_align(mut self, align: StatusBarAlign) -> Self {
        self.align = align;
        self
    }

    /// 设置语义色调。
    #[must_use]
    pub const fn with_tone(mut self, tone: StatusBarTone) -> Self {
        self.tone = tone;
        self
    }

    /// 设置估算展示宽度（逻辑像素）。
    #[must_use]
    pub const fn with_estimated_width(mut self, width: f32) -> Self {
        self.estimated_width = width;
        self
    }

    /// 设置条目是否支持点击激活。
    #[must_use]
    pub const fn with_interactive(mut self, interactive: bool) -> Self {
        self.interactive = interactive;
        self
    }

    /// 设置辅助提示文案。
    #[must_use]
    pub fn with_tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    /// 组合展示文本（`label` 或 `label: value`）。
    #[must_use]
    pub fn display_text(&self) -> String {
        match &self.value {
            Some(v) if !v.is_empty() => format!("{}: {v}", self.label),
            _ => self.label.clone(),
        }
    }

    /// 估算条目在底栏中所需最小展示宽度（逻辑像素）。
    #[must_use]
    pub fn measure_width(&self) -> f32 {
        if self.estimated_width.is_finite() && self.estimated_width > 0.0 {
            return self.estimated_width;
        }
        let text = self.display_text();
        let char_units: f32 = text
            .chars()
            .map(|c| if c.is_ascii() { 6.6 } else { 11.2 })
            .sum();
        (char_units + 14.0).clamp(32.0, 260.0)
    }
}

/// 响应式 [`ResponsiveStatusBarDesc`] 控件描述。
#[derive(Debug, Clone, PartialEq)]
pub struct ResponsiveStatusBarDesc {
    /// 底栏外框矩形。
    pub rect: Rect,
    /// 全部状态条目列表。
    pub items: Vec<StatusBarItem>,
    /// 底栏基础层级。
    pub z_index: u16,
    /// 溢出 Popover 浮层层级（应高于常规内容层）。
    pub popover_z_index: u16,
    /// 条目间水平间距（逻辑像素）。
    pub item_gap: f32,
    /// 左右内边距（逻辑像素）。
    pub padding_x: f32,
    /// `+N` 溢出按钮最小宽度（逻辑像素）。
    pub overflow_button_min_width: f32,
    /// 状态栏无障碍名称。
    pub a11y_label: String,
    /// `+N` 溢出按钮前缀（默认 `"+"`）。
    pub overflow_label_prefix: String,
    /// `+N` 溢出按钮无障碍名称。
    pub overflow_a11y_label: String,
    /// 是否绘制顶栏 1px 分隔线（默认 `true`）。
    pub show_top_divider: bool,
    /// 是否绘制底栏背景面（默认 `true`；嵌入已有底栏容器时可设为 `false`）。
    pub show_background: bool,
    /// 热区命中层级（默认 `CONTROL_LAYER`；嵌入 DevTools 等调试层时可设为 `DEBUG_LAYER`）。
    pub hit_layer: HitLayer,
}

impl ResponsiveStatusBarDesc {
    /// 使用默认紧凑参数构造响应式状态栏描述。
    #[must_use]
    pub fn new(rect: Rect, items: Vec<StatusBarItem>) -> Self {
        Self {
            rect,
            items,
            z_index: 100,
            popover_z_index: 420,
            item_gap: 6.0,
            padding_x: 8.0,
            overflow_button_min_width: 34.0,
            a11y_label: "Status bar".to_string(),
            overflow_label_prefix: "+".to_string(),
            overflow_a11y_label: "More status items".to_string(),
            show_top_divider: true,
            show_background: true,
            hit_layer: CONTROL_LAYER,
        }
    }

    /// 设置热区命中层级（如 `DEBUG_LAYER`）。
    #[must_use]
    pub const fn with_hit_layer(mut self, hit_layer: HitLayer) -> Self {
        self.hit_layer = hit_layer;
        self
    }

    /// 设置基础绘制层级。
    #[must_use]
    pub const fn with_z_index(mut self, z_index: u16) -> Self {
        self.z_index = z_index;
        self
    }

    /// 设置溢出 Popover 绘制层级。
    #[must_use]
    pub const fn with_popover_z_index(mut self, popover_z_index: u16) -> Self {
        self.popover_z_index = popover_z_index;
        self
    }

    /// 设置状态栏无障碍名称。
    #[must_use]
    pub fn with_a11y_label(mut self, label: impl Into<String>) -> Self {
        self.a11y_label = label.into();
        self
    }

    /// 设置溢出按钮无障碍名称。
    #[must_use]
    pub fn with_overflow_a11y_label(mut self, label: impl Into<String>) -> Self {
        self.overflow_a11y_label = label.into();
        self
    }

    /// 控制是否绘制底栏背景与顶部分隔线（适合内嵌进复合底栏容器时复用）。
    #[must_use]
    pub const fn with_chrome(mut self, show_background: bool, show_top_divider: bool) -> Self {
        self.show_background = show_background;
        self.show_top_divider = show_top_divider;
        self
    }
}

/// 单个可见状态栏条目的排版槽位。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StatusBarSlot {
    /// 对应 [`ResponsiveStatusBarDesc::items`] 中的下标。
    pub item_index: usize,
    /// 渲染矩形。
    pub rect: Rect,
}

/// 状态栏布局计算结果。
#[derive(Debug, Clone, PartialEq)]
pub struct StatusBarLayout {
    /// 状态栏外框矩形。
    pub bar_rect: Rect,
    /// 可见条目槽位列表（保持稳定索引引用）。
    pub visible_slots: Vec<StatusBarSlot>,
    /// 被优先级折叠进 `+N` 溢出菜单的条目下标（按原声明顺序排列）。
    pub overflow_indices: Vec<usize>,
    /// `+N` 溢出按钮矩形（无溢出项时为 `None`）。
    pub overflow_button_rect: Option<Rect>,
    /// 溢出 Popover 菜单外框矩形（无溢出项时为 `None`）。
    pub overflow_popover_rect: Option<Rect>,
    /// 溢出 Popover 内各行矩形（与 `overflow_indices` 一一对应）。
    pub overflow_item_rects: Vec<(usize, Rect)>,
}

/// 状态栏无头交互状态（独立于渲染，可跨帧持久化）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StatusBarState {
    /// `+N` 溢出 Popover 是否处于展开状态。
    pub overflow_open: bool,
    /// 当前悬停的可见条目下标。
    pub hovered_item: Option<usize>,
    /// 当前是否悬停在 `+N` 溢出按钮上。
    pub hovered_overflow: bool,
    /// 当前悬停的溢出菜单条目下标（原 `items` 下标）。
    pub hovered_overflow_item: Option<usize>,
}

/// 状态栏交互事件。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusBarEvent {
    /// 无状态变化。
    None,
    /// 溢出 Popover 展开或收起。
    OverflowToggled(bool),
    /// 溢出 Popover 被 `Esc` 或外部点击关闭。
    OverflowDismissed,
    /// 点击激活了某个可交互状态条目（参数为原 `items` 下标）。
    ItemActivated(usize),
}

impl StatusBarState {
    /// 切换溢出 Popover 开关状态。
    pub fn toggle_overflow(&mut self) -> StatusBarEvent {
        self.overflow_open = !self.overflow_open;
        if !self.overflow_open {
            self.hovered_overflow_item = None;
        }
        StatusBarEvent::OverflowToggled(self.overflow_open)
    }

    /// 关闭溢出 Popover。
    pub fn dismiss_overflow(&mut self) -> StatusBarEvent {
        if self.overflow_open {
            self.overflow_open = false;
            self.hovered_overflow_item = None;
            StatusBarEvent::OverflowDismissed
        } else {
            StatusBarEvent::None
        }
    }

    /// 处理 `Esc` 按键：若溢出 Popover 已打开则关闭并返回 [`StatusBarEvent::OverflowDismissed`]。
    pub fn handle_escape(&mut self) -> StatusBarEvent {
        self.dismiss_overflow()
    }

    /// 处理主指针按下：支持切换 `+N` Popover、外部点击关闭以及点击可见/溢出条目。
    pub fn handle_pointer_down(
        &mut self,
        pos: Vec2,
        desc: &ResponsiveStatusBarDesc,
        layout: &StatusBarLayout,
    ) -> StatusBarEvent {
        if let Some(btn_rect) = layout.overflow_button_rect
            && btn_rect.contains_point(pos)
        {
            return self.toggle_overflow();
        }

        if self.overflow_open {
            if let Some(pop_rect) = layout.overflow_popover_rect
                && pop_rect.contains_point(pos)
            {
                for &(item_idx, row_rect) in &layout.overflow_item_rects {
                    if row_rect.contains_point(pos) {
                        self.overflow_open = false;
                        self.hovered_overflow_item = None;
                        if desc
                            .items
                            .get(item_idx)
                            .is_some_and(|item| item.interactive)
                        {
                            return StatusBarEvent::ItemActivated(item_idx);
                        }
                        return StatusBarEvent::OverflowDismissed;
                    }
                }
                return StatusBarEvent::None;
            }
            return self.dismiss_overflow();
        }

        for slot in &layout.visible_slots {
            if slot.rect.contains_point(pos)
                && desc
                    .items
                    .get(slot.item_index)
                    .is_some_and(|item| item.interactive)
            {
                return StatusBarEvent::ItemActivated(slot.item_index);
            }
        }

        StatusBarEvent::None
    }

    /// 同步容器变宽后的状态：若已无溢出项，则自动收起 Popover。
    pub fn sync_with_layout(&mut self, layout: &StatusBarLayout) {
        if layout.overflow_indices.is_empty() && self.overflow_open {
            self.overflow_open = false;
            self.hovered_overflow_item = None;
        }
    }
}

/// 为状态栏根节点派生稳定 HitTest/A11y 键。
#[must_use]
pub const fn status_bar_root_node(base_id: u64) -> u64 {
    base_id
}

/// 为状态栏指定条目派生稳定 HitTest/A11y 键。
#[must_use]
pub const fn status_bar_item_node(base_id: u64, item_index: usize) -> u64 {
    base_id.wrapping_add(100).wrapping_add(item_index as u64)
}

/// 为状态栏 `+N` 溢出按钮派生稳定 HitTest/A11y 键。
#[must_use]
pub const fn status_bar_overflow_button_node(base_id: u64) -> u64 {
    base_id.wrapping_add(1)
}

/// 为状态栏溢出 Popover 容器派生稳定 HitTest/A11y 键。
#[must_use]
pub const fn status_bar_overflow_popover_node(base_id: u64) -> u64 {
    base_id.wrapping_add(2)
}

/// 按 `P2 -> P1 -> P0` 优先级计算响应式状态栏的可见槽位、溢出列表与 `+N` Popover 几何。
#[must_use]
pub fn compute_status_bar_layout(desc: &ResponsiveStatusBarDesc) -> StatusBarLayout {
    let bar = desc.rect;
    let inner_w = (bar.size.x - desc.padding_x * 2.0).max(0.0);
    if desc.items.is_empty() || bar.size.x <= 4.0 || bar.size.y <= 4.0 {
        return StatusBarLayout {
            bar_rect: bar,
            visible_slots: Vec::new(),
            overflow_indices: Vec::new(),
            overflow_button_rect: None,
            overflow_popover_rect: None,
            overflow_item_rects: Vec::new(),
        };
    }

    let widths: Vec<f32> = desc
        .items
        .iter()
        .map(StatusBarItem::measure_width)
        .collect();
    let mut visible = vec![true; desc.items.len()];

    let total_visible_width = |vis: &[bool]| -> f32 {
        let mut count = 0usize;
        let mut sum = 0.0f32;
        for (idx, &is_vis) in vis.iter().enumerate() {
            if is_vis {
                sum += widths[idx];
                count += 1;
            }
        }
        if count > 1 {
            sum += desc.item_gap * ((count - 1) as f32);
        }
        sum
    };

    let needs_overflow = total_visible_width(&visible) > inner_w;
    if needs_overflow {
        // 预留 `+N` 溢出按钮宽度及左侧间距。
        let overflow_budget = desc.overflow_button_min_width + desc.item_gap;
        let target_w = (inner_w - overflow_budget).max(0.0);

        for target_priority in [
            StatusBarPriority::P2,
            StatusBarPriority::P1,
            StatusBarPriority::P0,
        ] {
            if total_visible_width(&visible) <= target_w {
                break;
            }
            for idx in (0..desc.items.len()).rev() {
                if !visible[idx] || desc.items[idx].priority != target_priority {
                    continue;
                }
                visible[idx] = false;
                if total_visible_width(&visible) <= target_w {
                    break;
                }
            }
        }
    }

    let overflow_indices: Vec<usize> = visible
        .iter()
        .enumerate()
        .filter_map(|(i, &vis)| (!vis).then_some(i))
        .collect();

    let item_h = (bar.size.y - 4.0).max(12.0);
    let item_y = bar.origin.y + (bar.size.y - item_h) * 0.5;
    let left_x = bar.origin.x + desc.padding_x;
    let mut right_edge = bar.max().x - desc.padding_x;

    let overflow_button_rect = if !overflow_indices.is_empty() {
        let badge_text = format!("{}{}", desc.overflow_label_prefix, overflow_indices.len());
        let btn_w = ((badge_text.len() as f32) * 7.5 + 14.0)
            .max(desc.overflow_button_min_width)
            .min(inner_w.max(24.0));
        let btn_x = (right_edge - btn_w).max(left_x);
        right_edge = (btn_x - desc.item_gap).max(left_x);
        Some(Rect::new(btn_x, item_y, btn_w, item_h))
    } else {
        None
    };

    let mut visible_slots = Vec::new();
    let mut start_x = left_x;
    for (idx, item) in desc.items.iter().enumerate() {
        if !visible[idx] || item.align != StatusBarAlign::Start {
            continue;
        }
        let avail = (right_edge - start_x).max(0.0);
        if avail <= 2.0 {
            break;
        }
        let w = widths[idx].min(avail);
        visible_slots.push(StatusBarSlot {
            item_index: idx,
            rect: Rect::new(start_x, item_y, w, item_h),
        });
        start_x += w + desc.item_gap;
    }

    let mut end_cursor = right_edge;
    let mut end_slots = Vec::new();
    for (idx, item) in desc.items.iter().enumerate().rev() {
        if !visible[idx] || item.align != StatusBarAlign::End {
            continue;
        }
        let avail = (end_cursor - start_x).max(0.0);
        if avail <= 2.0 {
            break;
        }
        let w = widths[idx].min(avail);
        let x = end_cursor - w;
        end_slots.push(StatusBarSlot {
            item_index: idx,
            rect: Rect::new(x, item_y, w, item_h),
        });
        end_cursor = (x - desc.item_gap).max(start_x);
    }
    end_slots.reverse();
    visible_slots.extend(end_slots);

    let (overflow_popover_rect, overflow_item_rects) = if let Some(btn_rect) = overflow_button_rect
    {
        let max_row_w = overflow_indices
            .iter()
            .map(|&idx| widths[idx] + 24.0)
            .fold(STATUS_BAR_POPOVER_MIN_WIDTH, f32::max)
            .min(bar.size.x.max(STATUS_BAR_POPOVER_MIN_WIDTH));
        let pop_w = max_row_w;
        let pop_h = STATUS_BAR_POPOVER_PADDING * 2.0
            + (overflow_indices.len() as f32) * STATUS_BAR_POPOVER_ROW_HEIGHT;
        let pop_x = (btn_rect.max().x - pop_w).clamp(
            bar.origin.x + 2.0,
            (bar.max().x - pop_w - 2.0).max(bar.origin.x + 2.0),
        );
        let pop_y = (bar.origin.y - pop_h - STATUS_BAR_POPOVER_GAP).max(4.0);
        let pop_rect = Rect::new(pop_x, pop_y, pop_w, pop_h);
        let mut row_rects = Vec::with_capacity(overflow_indices.len());
        for (row_idx, &item_idx) in overflow_indices.iter().enumerate() {
            let ry = pop_rect.origin.y
                + STATUS_BAR_POPOVER_PADDING
                + (row_idx as f32) * STATUS_BAR_POPOVER_ROW_HEIGHT;
            row_rects.push((
                item_idx,
                Rect::new(
                    pop_rect.origin.x + STATUS_BAR_POPOVER_PADDING,
                    ry,
                    (pop_rect.size.x - STATUS_BAR_POPOVER_PADDING * 2.0).max(0.0),
                    STATUS_BAR_POPOVER_ROW_HEIGHT,
                ),
            ));
        }
        (Some(pop_rect), row_rects)
    } else {
        (None, Vec::new())
    };

    StatusBarLayout {
        bar_rect: bar,
        visible_slots,
        overflow_indices,
        overflow_button_rect,
        overflow_popover_rect,
        overflow_item_rects,
    }
}

/// 发射标准响应式 [`ResponsiveStatusBarDesc`] 背景图元、热区与无障碍节点，并返回布局快照。
#[must_use]
pub fn emit_responsive_status_bar(
    out: &mut WidgetOutput,
    base_id: u64,
    desc: &ResponsiveStatusBarDesc,
    state: &StatusBarState,
) -> StatusBarLayout {
    let layout = compute_status_bar_layout(desc);
    if desc.rect.size.x <= 4.0 || desc.rect.size.y <= 4.0 {
        return layout;
    }

    let z_bg = desc.z_index;
    let z_fg = desc.z_index.saturating_add(2);
    let root_id = status_bar_root_node(base_id);

    if desc.show_background {
        out.primitives
            .push(surface(desc.rect, 0.0, Token::SURFACE_RAISED, z_bg));
    }
    if desc.show_top_divider {
        out.primitives.push(surface(
            Rect::new(
                desc.rect.origin.x,
                desc.rect.origin.y,
                desc.rect.size.x,
                1.0,
            ),
            0.0,
            Token::DIVIDER,
            z_bg.saturating_add(1),
        ));
    }

    out.sub_a11y.push((
        root_id,
        A11yNode::new(Role::Status, desc.a11y_label.clone(), desc.rect),
    ));

    for slot in &layout.visible_slots {
        let item = &desc.items[slot.item_index];
        let item_id = status_bar_item_node(base_id, slot.item_index);
        let hovered = state.hovered_item == Some(slot.item_index);
        if item.interactive && hovered {
            out.primitives
                .push(surface(slot.rect, 4.0, Token::SURFACE, z_bg + 1));
        }
        if item.interactive {
            let mut hit = HitRegion::new(item_id, desc.hit_layer, u32::from(z_fg), slot.rect);
            hit.cursor = Some(CursorKind::Pointer);
            out.sub_hits.push(hit);
        }
        let role = if item.interactive {
            Role::Button
        } else {
            Role::Label
        };
        out.sub_a11y
            .push((item_id, A11yNode::new(role, item.display_text(), slot.rect)));
    }

    if let Some(btn_rect) = layout.overflow_button_rect {
        let overflow_btn_id = status_bar_overflow_button_node(base_id);
        let badge_text = format!(
            "{}{}",
            desc.overflow_label_prefix,
            layout.overflow_indices.len()
        );
        let fill_token = if state.overflow_open || state.hovered_overflow {
            Token::SURFACE
        } else {
            Token::SURFACE_SUNKEN
        };
        let border_token = if state.overflow_open {
            Token::PRIMARY
        } else {
            Token::DIVIDER
        };
        out.primitives.push(instance(
            btn_rect,
            [4.0; 4],
            fill_token,
            border_token,
            1.0,
            0.0,
            PrimType::RoundedRect,
            SubElement::Background,
            z_bg.saturating_add(1),
        ));
        let mut btn_hit =
            HitRegion::new(overflow_btn_id, desc.hit_layer, u32::from(z_fg), btn_rect);
        btn_hit.cursor = Some(CursorKind::Pointer);
        out.sub_hits.push(btn_hit);
        let mut btn_a11y = A11yNode::new(
            Role::Button,
            format!("{} ({badge_text})", desc.overflow_a11y_label),
            btn_rect,
        );
        btn_a11y.expanded = Some(state.overflow_open);
        out.sub_a11y.push((overflow_btn_id, btn_a11y));
    }

    if state.overflow_open && !layout.overflow_indices.is_empty() {
        emit_responsive_status_bar_overflow_popover(out, base_id, desc, state, &layout);
    }

    layout
}

/// 发射状态栏 `+N` 溢出 Popover 菜单背景图元、热区与无障碍节点。
pub fn emit_responsive_status_bar_overflow_popover(
    out: &mut WidgetOutput,
    base_id: u64,
    desc: &ResponsiveStatusBarDesc,
    state: &StatusBarState,
    layout: &StatusBarLayout,
) {
    let Some(pop_rect) = layout.overflow_popover_rect else {
        return;
    };
    if layout.overflow_item_rects.is_empty() {
        return;
    }

    let z_pop = desc.popover_z_index;
    let z_pop_fg = z_pop.saturating_add(2);
    let popover_id = status_bar_overflow_popover_node(base_id);

    out.primitives.push(instance(
        pop_rect,
        [6.0; 4],
        Token::SURFACE_RAISED,
        Token::DIVIDER,
        1.0,
        6.0,
        PrimType::RoundedRect,
        SubElement::Background,
        z_pop,
    ));
    out.sub_hits.push(HitRegion::new(
        popover_id,
        desc.hit_layer,
        u32::from(z_pop),
        pop_rect,
    ));
    out.sub_a11y.push((
        popover_id,
        A11yNode::new(Role::Menu, desc.overflow_a11y_label.clone(), pop_rect),
    ));

    for &(item_idx, row_rect) in &layout.overflow_item_rects {
        let item = &desc.items[item_idx];
        let item_id = status_bar_item_node(base_id, item_idx);

        if state.hovered_overflow_item == Some(item_idx) {
            out.primitives.push(surface(
                row_rect,
                4.0,
                Token::SURFACE,
                z_pop.saturating_add(1),
            ));
        }

        let mut row_hit = HitRegion::new(item_id, desc.hit_layer, u32::from(z_pop_fg), row_rect);
        row_hit.cursor = item.interactive.then_some(CursorKind::Pointer);
        out.sub_hits.push(row_hit);
        out.sub_a11y.push((
            item_id,
            A11yNode::new(Role::MenuItem, item.display_text(), row_rect),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_items() -> Vec<StatusBarItem> {
        vec![
            StatusBarItem::new("nodes", "Nodes")
                .with_value("42")
                .with_priority(StatusBarPriority::P0)
                .with_align(StatusBarAlign::Start)
                .with_estimated_width(96.0),
            StatusBarItem::new("fps", "FPS")
                .with_value("60.0")
                .with_priority(StatusBarPriority::P1)
                .with_align(StatusBarAlign::End)
                .with_estimated_width(88.0),
            StatusBarItem::new("viewport", "Viewport")
                .with_value("1280x800")
                .with_priority(StatusBarPriority::P2)
                .with_align(StatusBarAlign::End)
                .with_estimated_width(120.0)
                .with_interactive(true),
            StatusBarItem::new("dock", "Dock")
                .with_value("Right")
                .with_priority(StatusBarPriority::P2)
                .with_align(StatusBarAlign::End)
                .with_estimated_width(92.0)
                .with_interactive(true),
        ]
    }

    #[test]
    fn wide_bar_shows_all_items_without_overflow_button() {
        let desc = ResponsiveStatusBarDesc::new(Rect::new(0.0, 776.0, 640.0, 24.0), sample_items());
        let layout = compute_status_bar_layout(&desc);
        assert_eq!(layout.visible_slots.len(), 4);
        assert!(layout.overflow_indices.is_empty());
        assert!(layout.overflow_button_rect.is_none());
        assert!(layout.overflow_popover_rect.is_none());
    }

    #[test]
    fn narrowing_bar_collapses_p2_before_p1_and_keeps_p0_visible() {
        let medium =
            ResponsiveStatusBarDesc::new(Rect::new(0.0, 776.0, 260.0, 24.0), sample_items());
        let layout_med = compute_status_bar_layout(&medium);
        assert_eq!(layout_med.overflow_indices, vec![2, 3]);
        assert!(layout_med.overflow_button_rect.is_some());
        assert!(layout_med.visible_slots.iter().any(|s| s.item_index == 0));
        assert!(layout_med.visible_slots.iter().any(|s| s.item_index == 1));

        let narrow =
            ResponsiveStatusBarDesc::new(Rect::new(0.0, 776.0, 170.0, 24.0), sample_items());
        let layout_narrow = compute_status_bar_layout(&narrow);
        assert_eq!(layout_narrow.overflow_indices, vec![1, 2, 3]);
        assert_eq!(layout_narrow.visible_slots.len(), 1);
        assert_eq!(layout_narrow.visible_slots[0].item_index, 0);
    }

    #[test]
    fn overflow_popover_toggles_activates_and_dismisses_on_outside_click_or_escape() {
        let desc = ResponsiveStatusBarDesc::new(Rect::new(0.0, 776.0, 240.0, 24.0), sample_items());
        let layout = compute_status_bar_layout(&desc);
        let btn = layout.overflow_button_rect.expect("overflow button");
        let mut state = StatusBarState::default();

        assert_eq!(
            state.handle_pointer_down(btn.center(), &desc, &layout),
            StatusBarEvent::OverflowToggled(true)
        );
        assert!(state.overflow_open);

        assert_eq!(
            state.handle_pointer_down(Vec2::new(10.0, 10.0), &desc, &layout),
            StatusBarEvent::OverflowDismissed
        );
        assert!(!state.overflow_open);

        assert_eq!(
            state.handle_pointer_down(btn.center(), &desc, &layout),
            StatusBarEvent::OverflowToggled(true)
        );
        assert_eq!(state.handle_escape(), StatusBarEvent::OverflowDismissed);
        assert!(!state.overflow_open);

        state.toggle_overflow();
        let (interactive_idx, interactive_row_rect) = layout
            .overflow_item_rects
            .iter()
            .copied()
            .find(|&(idx, _)| desc.items[idx].interactive)
            .expect("interactive overflow item");
        assert_eq!(
            state.handle_pointer_down(interactive_row_rect.center(), &desc, &layout),
            StatusBarEvent::ItemActivated(interactive_idx)
        );
        assert!(!state.overflow_open);
    }

    #[test]
    fn emit_responsive_status_bar_emits_status_role_overflow_button_and_popover_menu() {
        let desc = ResponsiveStatusBarDesc::new(Rect::new(0.0, 776.0, 240.0, 24.0), sample_items());
        let mut state = StatusBarState {
            overflow_open: true,
            ..StatusBarState::default()
        };
        let mut out = WidgetOutput::default();
        let layout = emit_responsive_status_bar(&mut out, 0x9900, &desc, &state);
        assert!(!layout.overflow_indices.is_empty());
        assert!(out.sub_a11y.iter().any(|(_, n)| n.role == Role::Status));
        assert!(
            out.sub_a11y
                .iter()
                .any(|(_, n)| n.role == Role::Button && n.expanded == Some(true))
        );
        assert!(out.sub_a11y.iter().any(|(_, n)| n.role == Role::Menu));
        assert_eq!(
            out.sub_a11y
                .iter()
                .filter(|(_, n)| n.role == Role::MenuItem)
                .count(),
            layout.overflow_indices.len()
        );

        let wide = ResponsiveStatusBarDesc::new(Rect::new(0.0, 776.0, 640.0, 24.0), sample_items());
        let wide_layout = compute_status_bar_layout(&wide);
        state.sync_with_layout(&wide_layout);
        assert!(!state.overflow_open);
    }
}
