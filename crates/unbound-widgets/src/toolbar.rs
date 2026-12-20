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
    CommandId, CommandRegistry, CursorKind, HitRegion, KeyChord, KeyName, KeymapOverrides,
    PointerButton, PointerEvent, Shape, ShortcutDisplaySpec, builtin_commands,
    commands::builtin_contexts, parse_shortcut_str,
};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::icon_renderer::IconDrawCommand;
use crate::overlay::{
    FixedRowVirtualWindow, Placement, TOOLTIP_VIEWPORT_MARGIN, place_adaptive_popup,
};
use crate::primitive::{glyphs, instance, outlined, surface};
use crate::reorder::{
    DragFinish, DropPlacement, LinearDropPosition, LinearOrderOverlay, LinearReconciledNode,
    MAX_USER_NODES_PER_CONTAINER, PersistedReorderLayout, REORDER_INSERTION_LINE_THICKNESS_DP,
    ReorderAxis, ReorderDragSession, ReorderDropTarget, ReorderMoveDirection,
    compute_drop_placement_in_rect, derive_disambiguated_keys, reconcile_linear,
    sanitize_linear_overlay,
};
use crate::scroll::PersistKey;
use crate::shell::{
    WidgetIcon, icon_motion_action, push_widget_icon_command, push_widget_icon_command_with_motion,
    widget_icon_motion_action,
};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};
use unbound_anim::{EnterDelayToken, IconMotionOverride};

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
    /// 可选稳定持久化键（默认 `None`，未设置时按 `item:{id}` 或分隔线/标签序号确定性派生）。
    pub persist_id: Option<String>,
    /// 图标交互微动效覆写模式（默认 [`IconMotionOverride::Default`]）。
    pub icon_motion: IconMotionOverride,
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
            persist_id: None,
            icon_motion: IconMotionOverride::Default,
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
            persist_id: None,
            icon_motion: IconMotionOverride::Default,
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
            persist_id: None,
            icon_motion: IconMotionOverride::Default,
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
            persist_id: None,
            icon_motion: IconMotionOverride::Default,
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
            persist_id: None,
            icon_motion: IconMotionOverride::Default,
        }
    }

    /// 为工具栏项附加统一图标（支持单色、双色预设与多色图标）。
    #[must_use]
    pub fn with_icon(mut self, icon: impl Into<WidgetIcon>) -> Self {
        self.icon = icon.into();
        self
    }

    /// 覆写工具栏项图标的交互微动效模式（默认 [`IconMotionOverride::Default`]）。
    #[must_use]
    pub const fn with_icon_motion(mut self, icon_motion: IconMotionOverride) -> Self {
        self.icon_motion = icon_motion;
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

    /// 显式指定工具栏项的稳定持久化键（零破坏可选扩展）。
    #[must_use]
    pub fn with_persist_id(mut self, id: impl Into<String>) -> Self {
        let raw = id.into();
        self.persist_id = (!raw.is_empty()).then_some(raw);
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
    /// 是否允许主区非 `pinned_right` 项与分隔线水平拖拽及键盘重排（默认 `true`）。
    pub allow_reorder: bool,
    /// 可选排序持久化键（默认 `None` 对应 `Session` 作用域，传入 `PersistKey` 即持久化）。
    pub persist_key: Option<PersistKey>,
}

impl ToolbarDesc {
    /// 使用默认尺寸创建的工具栏（默认 `allow_reorder = true`）。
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
            allow_reorder: true,
            persist_key: None,
        }
    }

    /// 控制是否允许主区工具项与分隔线拖拽及键盘重排。
    #[must_use]
    pub const fn with_allow_reorder(mut self, allow: bool) -> Self {
        self.allow_reorder = allow;
        self
    }

    /// 绑定工具栏排序持久化键（传入即接入 `PersistedReorderLayout` 持久化并启用脏标追踪）。
    #[must_use]
    pub fn with_persist_key(mut self, key: impl Into<PersistKey>) -> Self {
        self.persist_key = Some(key.into());
        self
    }

    /// 为全部主区（非 `pinned_right`）项派生确定性稳定键序列 `(source_index, key)`。
    #[must_use]
    pub fn resolved_main_item_keys(&self) -> Vec<(usize, String)> {
        let mut source_indices = Vec::new();
        let mut fallbacks = Vec::new();
        for (idx, item) in self.items.iter().enumerate() {
            if item.pinned_right {
                continue;
            }
            source_indices.push(idx);
            let fallback = if item.id != 0 {
                format!("item:{}", item.id)
            } else {
                match item.kind {
                    ToolbarItemKind::Separator => "sep".to_owned(),
                    ToolbarItemKind::Spacer => "spacer".to_owned(),
                    ToolbarItemKind::Label => format!("label:{}", item.label),
                    ToolbarItemKind::Button | ToolbarItemKind::Toggle => {
                        format!("item:{}", item.label)
                    }
                }
            };
            fallbacks.push(fallback);
        }
        let keys = derive_disambiguated_keys(source_indices.iter().zip(fallbacks.iter()).map(
            |(&idx, fb)| {
                let explicit = self.items[idx].persist_id.as_deref();
                (explicit, fb.as_str())
            },
        ));
        source_indices.into_iter().zip(keys).collect()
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

/// 工具栏离散交互与重排事件。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolbarEvent {
    /// 点击或激活了指定 `id` 的工具栏按钮或切换按钮。
    ItemClicked {
        /// 被点击工具栏项的稳定数字标识。
        id: u64,
    },
    /// 主区非 `pinned_right` 工具项或分隔线通过拖拽/键盘提交了新顺序。
    ItemReordered {
        /// 被移动项在原始 `desc.items` 中的源索引。
        item_index: usize,
        /// 移动前在主区中的视觉索引。
        from_visual_index: usize,
        /// 移动后在主区中的视觉索引。
        to_visual_index: usize,
    },
    /// 切换了 `...` 溢出弹出菜单展开状态。
    OverflowToggled {
        /// 切换后的溢出菜单是否处于打开状态。
        open: bool,
    },
}

/// 工具栏的实时状态。
#[derive(Clone, Debug, PartialEq)]
pub struct ToolbarState {
    /// 当前处于开启状态的切换按钮集合。
    pub toggles: FxHashSet<u64>,
    /// 溢出菜单是否处于打开状态。
    pub overflow_open: bool,
    /// 溢出菜单列表纵向滚动偏移（逻辑像素）。
    pub overflow_scroll_y: f32,
    /// 当前聚焦的工具栏项源索引（键盘重排时焦点跟随被移动项）。
    pub focused_item_index: Option<usize>,
    /// 主区一维排序覆盖层（仅覆盖非 `pinned_right` 项与分隔线，`None` 表示默认顺序）。
    #[doc(hidden)]
    pub reorder_overlay: Option<LinearOrderOverlay>,
    /// 主区水平拖拽排序瞬态会话（Preview 与 Commit 严格隔离）。
    #[doc(hidden)]
    pub reorder_drag: ReorderDragSession,
    /// 当前按下的右侧固定区项源索引（豁免排序，仅触发普通点击）。
    #[doc(hidden)]
    pub pressed_pinned_item: Option<usize>,
    /// 持久化排序脏标记（仅在绑定 `PersistKey` 且发生 Commit 时置位）。
    #[doc(hidden)]
    pub persisted_reorder_dirty: bool,
    /// 持久化排序提交修订号（水合与 `Esc` 取消不递增）。
    #[doc(hidden)]
    pub persisted_reorder_revision: u64,
    /// 待业务层消费的离散交互事件队列。
    #[doc(hidden)]
    pub events: Vec<ToolbarEvent>,
}

impl Default for ToolbarState {
    fn default() -> Self {
        Self {
            toggles: FxHashSet::default(),
            overflow_open: false,
            overflow_scroll_y: 0.0,
            focused_item_index: None,
            reorder_overlay: None,
            reorder_drag: ReorderDragSession::new(ReorderAxis::Horizontal),
            pressed_pinned_item: None,
            persisted_reorder_dirty: false,
            persisted_reorder_revision: 0,
            events: Vec::new(),
        }
    }
}

impl ToolbarState {
    /// 创建所有切换按钮均关闭的工具栏状态。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 取出并清空当前累积的离散交互事件。
    pub fn drain_events(&mut self) -> Vec<ToolbarEvent> {
        std::mem::take(&mut self.events)
    }

    /// 当前是否正处于主区项水平拖拽排序 Preview 态。
    #[must_use]
    pub const fn is_reordering(&self) -> bool {
        self.reorder_drag.is_dragging()
    }

    /// 返回当前拖拽 Preview 投放目标。
    #[must_use]
    pub const fn reorder_drop_target(&self) -> Option<&ReorderDropTarget> {
        self.reorder_drag.drop_target()
    }

    /// 设置当前聚焦的工具栏项源索引。
    pub fn set_focused_item(&mut self, item_index: Option<usize>) {
        self.focused_item_index = item_index;
    }

    /// 返回当前聚焦的工具栏项源索引。
    #[must_use]
    pub const fn focused_item(&self) -> Option<usize> {
        self.focused_item_index
    }

    /// 返回经无损调和后的主区（非 `pinned_right`）视觉项源索引序列。
    #[must_use]
    pub fn projected_main_item_indices(&self, desc: &ToolbarDesc) -> Vec<usize> {
        let main_keys = desc.resolved_main_item_keys();
        let Some(overlay) = &self.reorder_overlay else {
            return main_keys.into_iter().map(|(idx, _)| idx).collect();
        };
        let key_strs: Vec<&str> = main_keys.iter().map(|(_, k)| k.as_str()).collect();
        let reconciled = reconcile_linear(&key_strs, overlay, MAX_USER_NODES_PER_CONTAINER);
        let mut indices = Vec::with_capacity(main_keys.len());
        for node in reconciled.projected {
            if let LinearReconciledNode::Item(key) = node
                && let Some((src_idx, _)) = main_keys.iter().find(|(_, k)| k == &key)
            {
                indices.push(*src_idx);
            }
        }
        indices
    }

    /// 生成应用当前主区排序覆盖层后的投影 [`ToolbarDesc`]（`pinned_right` 固定区始终锚定不变）。
    #[must_use]
    pub fn projected_desc(&self, desc: &ToolbarDesc) -> ToolbarDesc {
        let Some(overlay) = &self.reorder_overlay else {
            return desc.clone();
        };
        let main_keys = desc.resolved_main_item_keys();
        let key_strs: Vec<&str> = main_keys.iter().map(|(_, k)| k.as_str()).collect();
        let reconciled = reconcile_linear(&key_strs, overlay, MAX_USER_NODES_PER_CONTAINER);
        let mut items = Vec::with_capacity(desc.items.len());
        for node in reconciled.projected {
            match node {
                LinearReconciledNode::Item(key) => {
                    if let Some((src_idx, _)) = main_keys.iter().find(|(_, k)| k == &key)
                        && let Some(item) = desc.items.get(*src_idx)
                    {
                        items.push(item.clone());
                    }
                }
                LinearReconciledNode::UserSeparator { id } => {
                    items.push(ToolbarItem::separator().with_persist_id(id));
                }
            }
        }
        for item in &desc.items {
            if item.pinned_right {
                items.push(item.clone());
            }
        }
        ToolbarDesc {
            items,
            ..desc.clone()
        }
    }

    /// 从持久化布局快照水合主区排序覆盖层（静默清洗，绝不置脏标、不递增 `revision`）。
    pub fn hydrate_reorder_layout(&mut self, layout: &PersistedReorderLayout) -> bool {
        let PersistedReorderLayout::Linear(overlay) = layout else {
            return false;
        };
        self.reorder_overlay = Some(sanitize_linear_overlay(
            overlay,
            MAX_USER_NODES_PER_CONTAINER,
        ));
        self.reorder_drag.cancel();
        true
    }

    /// 导出当前主区排序的无损持久化快照（保留已移除项的孤立引用并纳入新增项）。
    #[must_use]
    pub fn export_reorder_layout(&self, desc: &ToolbarDesc) -> Option<PersistedReorderLayout> {
        let overlay = self.reorder_overlay.as_ref()?;
        let main_keys = desc.resolved_main_item_keys();
        let key_strs: Vec<&str> = main_keys.iter().map(|(_, k)| k.as_str()).collect();
        let reconciled = reconcile_linear(&key_strs, overlay, MAX_USER_NODES_PER_CONTAINER);
        Some(PersistedReorderLayout::Linear(reconciled.export_overlay))
    }

    /// 恢复开发者默认工具栏顺序；若此前存在自定义顺序且绑定了 `PersistKey` 则置脏并递增修订号。
    pub fn reset_reorder_layout(&mut self, desc: &ToolbarDesc) -> bool {
        self.reorder_drag.cancel();
        let changed = self.reorder_overlay.take().is_some();
        if changed && desc.persist_key.is_some() {
            self.mark_persisted_reorder_dirty();
        }
        changed
    }

    /// 查询是否存在尚未刷盘的持久化排序变更。
    #[must_use]
    pub const fn is_persisted_reorder_dirty(&self) -> bool {
        self.persisted_reorder_dirty
    }

    /// 取出并清零持久化排序脏标记。
    pub fn take_persisted_reorder_dirty(&mut self) -> bool {
        std::mem::replace(&mut self.persisted_reorder_dirty, false)
    }

    /// 返回持久化排序单调递增提交修订号。
    #[must_use]
    pub const fn persisted_reorder_revision(&self) -> u64 {
        self.persisted_reorder_revision
    }

    /// 中止并回滚当前拖拽预览态（如按下 `Esc`），绝不置持久化脏标。
    pub fn cancel_reorder_drag(&mut self) -> bool {
        let cancelled = self.reorder_drag.cancel();
        self.pressed_pinned_item = None;
        cancelled
    }

    fn mark_persisted_reorder_dirty(&mut self) {
        self.persisted_reorder_dirty = true;
        self.persisted_reorder_revision = self.persisted_reorder_revision.saturating_add(1);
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

    /// 统一处理工具栏指针事件：主区非 `pinned_right` 项与分隔线支持 `4dp` 阈值水平拖拽换序，
    /// 未超阈值点击正常触发按钮动作，`pinned_right` 固定区完全豁免排序。
    pub fn handle_pointer_event(&mut self, desc: &ToolbarDesc, event: PointerEvent, now_ms: u64) -> bool {
        match event {
            PointerEvent::Down {
                position,
                button: PointerButton::Left,
                ..
            } => {
                let projected = self.projected_desc(desc);
                let layout = projected.layout();

                if layout.overflow.is_some_and(|r| r.contains_point(position)) {
                    self.reorder_drag.cancel();
                    self.pressed_pinned_item = None;
                    let open = self.toggle_overflow();
                    self.events.push(ToolbarEvent::OverflowToggled { open });
                    return true;
                }

                if let Some((src_idx, key, pinned_right)) =
                    self.hit_test_projected_item(desc, &projected, &layout, position)
                {
                    self.overflow_open = false;
                    self.focused_item_index = Some(src_idx);
                    if pinned_right || !desc.allow_reorder {
                        self.reorder_drag.cancel();
                        self.pressed_pinned_item = Some(src_idx);
                        return true;
                    }
                    self.pressed_pinned_item = None;
                    self.reorder_drag.begin_press_at(key, position, now_ms);
                    return true;
                }

                self.reorder_drag.cancel();
                self.pressed_pinned_item = None;
                self.overflow_open = false;
                false
            }
            PointerEvent::Move { position, .. }
            | PointerEvent::DragStart { position, .. }
            | PointerEvent::Drag { position, .. } => {
                if desc.allow_reorder
                    && (self.reorder_drag.is_pending() || self.reorder_drag.is_dragging())
                {
                    let _ = self.reorder_drag.update_pointer_at(position, now_ms);
                    if self.reorder_drag.is_dragging() {
                        let target = self.compute_main_zone_drop_target(desc, position);
                        self.reorder_drag.set_drop_target(target);
                    }
                    return true;
                }
                false
            }
            PointerEvent::Up {
                position,
                button: PointerButton::Left,
                ..
            } => {
                let projected = self.projected_desc(desc);
                let layout = projected.layout();

                if let Some(pinned_src_idx) = self.pressed_pinned_item.take() {
                    if let Some((hit_idx, _, _)) =
                        self.hit_test_projected_item(desc, &projected, &layout, position)
                        && hit_idx == pinned_src_idx
                        && let Some(item) = desc.items.get(pinned_src_idx)
                        && item.interactive()
                    {
                        if item.kind == ToolbarItemKind::Toggle {
                            self.toggle(item.id);
                        }
                        self.events.push(ToolbarEvent::ItemClicked { id: item.id });
                        return true;
                    }
                    return false;
                }

                if desc.allow_reorder
                    && (self.reorder_drag.is_pending() || self.reorder_drag.is_dragging())
                {
                    match self.reorder_drag.finish_pointer_up_at(now_ms) {
                        DragFinish::Click { item_id } => {
                            let main_keys = desc.resolved_main_item_keys();
                            if let Some((src_idx, _)) =
                                main_keys.iter().find(|(_, k)| k == &item_id)
                                && let Some(item) = desc.items.get(*src_idx)
                                && item.interactive()
                            {
                                if item.kind == ToolbarItemKind::Toggle {
                                    self.toggle(item.id);
                                }
                                self.events.push(ToolbarEvent::ItemClicked { id: item.id });
                                return true;
                            }
                            return false;
                        }
                        DragFinish::Drop { source_id, target } => {
                            if let Some(drop_target) = target {
                                let linear_pos = match drop_target.placement {
                                    DropPlacement::Before => LinearDropPosition::Before,
                                    DropPlacement::After | DropPlacement::IntoGroup => {
                                        LinearDropPosition::After
                                    }
                                };
                                self.commit_reorder_move(
                                    desc,
                                    &source_id,
                                    &drop_target.target_id,
                                    linear_pos,
                                );
                            }
                            return true;
                        }
                        DragFinish::None => return false,
                    }
                }
                false
            }
            PointerEvent::CaptureLost { .. } => {
                let had_pinned = self.pressed_pinned_item.take().is_some();
                let had_drag = self.reorder_drag.cancel();
                had_pinned || had_drag
            }
            _ => false,
        }
    }

    /// 响应内置键盘重排命令（`REORDER_MOVE_{UP,DOWN,TOP,BOTTOM}` 水平映射为左/右/首/尾）。
    ///
    /// 仅对非 `pinned_right` 主区项与分隔线生效，`pinned_right` 项豁免返回 `false`。
    pub fn handle_reorder_command(&mut self, desc: &ToolbarDesc, command_id: &str) -> bool {
        if !desc.allow_reorder {
            return false;
        }
        let direction = match command_id {
            builtin_commands::REORDER_MOVE_UP => ReorderMoveDirection::Up,
            builtin_commands::REORDER_MOVE_DOWN => ReorderMoveDirection::Down,
            builtin_commands::REORDER_MOVE_TOP => ReorderMoveDirection::Top,
            builtin_commands::REORDER_MOVE_BOTTOM => ReorderMoveDirection::Bottom,
            _ => return false,
        };
        self.reorder_focused_item(desc, direction)
    }

    /// 处理工具栏键盘事件：`Esc` 回滚拖拽预览态（零脏标），`Ctrl+Shift+方向/Home/End` 触发水平重排。
    // shortcut-gate: allow: 兼容直接按键调用，主路径已通过 handle_reorder_command 收编至 CommandId
    pub fn handle_key_event(&mut self, desc: &ToolbarDesc, chord: &KeyChord) -> bool {
        if chord.key == KeyName::Named("Escape")
            && !chord.ctrl
            && !chord.alt
            && !chord.meta
            && !chord.shift
        {
            return self.cancel_reorder_drag();
        }
        if !desc.allow_reorder || !chord.ctrl || !chord.shift || chord.alt || chord.meta {
            return false;
        }
        let direction = match chord.key {
            KeyName::Named("ArrowLeft" | "ArrowUp") => ReorderMoveDirection::Up,
            KeyName::Named("ArrowRight" | "ArrowDown") => ReorderMoveDirection::Down,
            KeyName::Named("Home") => ReorderMoveDirection::Top,
            KeyName::Named("End") => ReorderMoveDirection::Bottom,
            _ => return false,
        };
        self.reorder_focused_item(desc, direction)
    }

    fn hit_test_projected_item(
        &self,
        desc: &ToolbarDesc,
        projected: &ToolbarDesc,
        layout: &ToolbarLayout,
        point: Vec2,
    ) -> Option<(usize, String, bool)> {
        let main_order = self.projected_main_item_indices(desc);
        let main_keys = desc.resolved_main_item_keys();
        let pinned_indices: Vec<usize> = desc
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.pinned_right)
            .map(|(idx, _)| idx)
            .collect();

        let mut main_cursor = 0usize;
        let mut pinned_cursor = 0usize;

        for (proj_idx, rect_opt) in layout.rects.iter().enumerate() {
            let Some(item) = projected.items.get(proj_idx) else {
                continue;
            };
            if item.pinned_right {
                let src_idx = pinned_indices.get(pinned_cursor).copied();
                pinned_cursor = pinned_cursor.saturating_add(1);
                if let (Some(r), Some(src)) = (rect_opt, src_idx)
                    && r.contains_point(point)
                {
                    return Some((src, String::new(), true));
                }
            } else {
                let is_user_sep = item.kind == ToolbarItemKind::Separator
                    && item
                        .persist_id
                        .as_deref()
                        .is_some_and(crate::reorder::is_user_separator_id);
                if is_user_sep {
                    continue;
                }
                let src_idx = main_order.get(main_cursor).copied();
                main_cursor = main_cursor.saturating_add(1);
                if let (Some(r), Some(src)) = (rect_opt, src_idx) {
                    if item.kind == ToolbarItemKind::Spacer {
                        continue;
                    }
                    let hit_rect = if desc.allow_reorder && item.kind == ToolbarItemKind::Separator
                    {
                        Rect::new(r.origin.x - 4.0, r.origin.y, r.size.x + 8.0, r.size.y)
                    } else {
                        *r
                    };
                    if hit_rect.contains_point(point)
                        && let Some((_, key)) = main_keys.iter().find(|(i, _)| *i == src)
                    {
                        return Some((src, key.clone(), false));
                    }
                }
            }
        }
        None
    }

    fn compute_main_zone_drop_target(
        &self,
        desc: &ToolbarDesc,
        position: Vec2,
    ) -> Option<ReorderDropTarget> {
        let projected = self.projected_desc(desc);
        let layout = projected.layout();
        let main_order = self.projected_main_item_indices(desc);
        let main_keys = desc.resolved_main_item_keys();

        let mut visible_main: Vec<(String, Rect)> = Vec::new();
        let mut main_cursor = 0usize;
        for (proj_idx, rect_opt) in layout.rects.iter().enumerate() {
            let Some(item) = projected.items.get(proj_idx) else {
                continue;
            };
            if item.pinned_right {
                continue;
            }
            let is_user_sep = item.kind == ToolbarItemKind::Separator
                && item
                    .persist_id
                    .as_deref()
                    .is_some_and(crate::reorder::is_user_separator_id);
            if is_user_sep {
                if let (Some(r), Some(id)) = (rect_opt, item.persist_id.as_ref()) {
                    visible_main.push((id.clone(), *r));
                }
                continue;
            }
            let src_idx = main_order.get(main_cursor).copied();
            main_cursor = main_cursor.saturating_add(1);
            if let (Some(r), Some(src)) = (rect_opt, src_idx)
                && item.kind != ToolbarItemKind::Spacer
                && let Some((_, key)) = main_keys.iter().find(|(i, _)| *i == src)
            {
                visible_main.push((key.clone(), *r));
            }
        }

        let (first_key, first_rect) = visible_main.first()?;
        let (last_key, last_rect) = visible_main.last()?;

        if position.x < first_rect.origin.x {
            return Some(ReorderDropTarget::new(
                first_key.clone(),
                DropPlacement::Before,
            ));
        }
        if position.x >= last_rect.max().x {
            return Some(ReorderDropTarget::new(
                last_key.clone(),
                DropPlacement::After,
            ));
        }
        for (key, rect) in &visible_main {
            let expanded = if rect.size.x < 8.0 {
                Rect::new(
                    rect.origin.x - 4.0,
                    rect.origin.y,
                    rect.size.x + 8.0,
                    rect.size.y,
                )
            } else {
                *rect
            };
            if position.x >= expanded.origin.x && position.x < expanded.max().x {
                let placement = compute_drop_placement_in_rect(
                    position,
                    expanded,
                    ReorderAxis::Horizontal,
                    false,
                );
                return Some(ReorderDropTarget::new(key.clone(), placement));
            }
        }
        // 指针落在项间 gap 中时吸附至最近的左/右项
        let mut best: Option<(&str, Rect, f32)> = None;
        for (key, rect) in &visible_main {
            let center_x = rect.origin.x + rect.size.x * 0.5;
            let dist = (position.x - center_x).abs();
            if best.is_none_or(|(_, _, best_d)| dist < best_d) {
                best = Some((key.as_str(), *rect, dist));
            }
        }
        best.map(|(key, rect, _)| {
            let placement =
                compute_drop_placement_in_rect(position, rect, ReorderAxis::Horizontal, false);
            ReorderDropTarget::new(key.to_owned(), placement)
        })
    }

    fn commit_reorder_move(
        &mut self,
        desc: &ToolbarDesc,
        source_key: &str,
        target_key: &str,
        position: LinearDropPosition,
    ) -> bool {
        let main_keys = desc.resolved_main_item_keys();
        let Some((item_index, _)) = main_keys.iter().find(|(_, k)| k == source_key) else {
            return false;
        };
        let item_index = *item_index;
        let key_strs: Vec<&str> = main_keys.iter().map(|(_, k)| k.as_str()).collect();
        let before_order = self.projected_main_item_indices(desc);
        let Some(from_visual_index) = before_order.iter().position(|&idx| idx == item_index) else {
            return false;
        };

        let mut overlay = self
            .reorder_overlay
            .as_ref()
            .map(|ov| reconcile_linear(&key_strs, ov, MAX_USER_NODES_PER_CONTAINER).export_overlay)
            .unwrap_or_else(|| {
                LinearOrderOverlay::from_item_ids(main_keys.iter().map(|(_, k)| k.clone()))
            });

        if !overlay.move_node(source_key, target_key, position) {
            return false;
        }
        let after_reconciled = reconcile_linear(&key_strs, &overlay, MAX_USER_NODES_PER_CONTAINER);
        let after_order: Vec<usize> = after_reconciled
            .projected
            .iter()
            .filter_map(|node| match node {
                LinearReconciledNode::Item(key) => {
                    main_keys.iter().find(|(_, k)| k == key).map(|(i, _)| *i)
                }
                LinearReconciledNode::UserSeparator { .. } => None,
            })
            .collect();
        if after_order == before_order {
            return false;
        }
        let Some(to_visual_index) = after_order.iter().position(|&idx| idx == item_index) else {
            return false;
        };
        self.reorder_overlay = Some(after_reconciled.export_overlay);
        self.focused_item_index = Some(item_index);
        if desc.persist_key.is_some() {
            self.mark_persisted_reorder_dirty();
        }
        self.events.push(ToolbarEvent::ItemReordered {
            item_index,
            from_visual_index,
            to_visual_index,
        });
        true
    }

    fn reorder_focused_item(
        &mut self,
        desc: &ToolbarDesc,
        direction: ReorderMoveDirection,
    ) -> bool {
        let Some(item_index) = self
            .focused_item_index
            .filter(|&idx| desc.items.get(idx).is_some_and(|it| !it.pinned_right))
        else {
            return false;
        };
        let main_keys = desc.resolved_main_item_keys();
        let Some((_, source_key)) = main_keys.iter().find(|(i, _)| *i == item_index) else {
            return false;
        };
        let key_strs: Vec<&str> = main_keys.iter().map(|(_, k)| k.as_str()).collect();
        let before_order = self.projected_main_item_indices(desc);
        let Some(from_visual_index) = before_order.iter().position(|&idx| idx == item_index) else {
            return false;
        };

        let mut overlay = self
            .reorder_overlay
            .as_ref()
            .map(|ov| reconcile_linear(&key_strs, ov, MAX_USER_NODES_PER_CONTAINER).export_overlay)
            .unwrap_or_else(|| {
                LinearOrderOverlay::from_item_ids(main_keys.iter().map(|(_, k)| k.clone()))
            });

        if !overlay.reorder_step(source_key, direction) {
            return false;
        }
        let after_reconciled = reconcile_linear(&key_strs, &overlay, MAX_USER_NODES_PER_CONTAINER);
        let after_order: Vec<usize> = after_reconciled
            .projected
            .iter()
            .filter_map(|node| match node {
                LinearReconciledNode::Item(key) => {
                    main_keys.iter().find(|(_, k)| k == key).map(|(i, _)| *i)
                }
                LinearReconciledNode::UserSeparator { .. } => None,
            })
            .collect();
        if after_order == before_order {
            return false;
        }
        let Some(to_visual_index) = after_order.iter().position(|&idx| idx == item_index) else {
            return false;
        };
        self.reorder_overlay = Some(after_reconciled.export_overlay);
        self.focused_item_index = Some(item_index);
        if desc.persist_key.is_some() {
            self.mark_persisted_reorder_dirty();
        }
        self.events.push(ToolbarEvent::ItemReordered {
            item_index,
            from_visual_index,
            to_visual_index,
        });
        true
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
            unbound_input::RovingPolicy::linear(unbound_input::RovingOrientation::Horizontal, true)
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

/// 输出工具栏主区拖拽 Preview 态的 `2px Token::PRIMARY` 垂直插入指示线（静态默认零图元）。
#[must_use]
pub fn render_toolbar_reorder_indicator(desc: &ToolbarDesc, state: &ToolbarState) -> WidgetOutput {
    if !desc.allow_reorder || !state.is_reordering() {
        return WidgetOutput::default();
    }
    let Some(drop_target) = state.reorder_drop_target() else {
        return WidgetOutput::default();
    };
    let projected = state.projected_desc(desc);
    let layout = projected.layout();
    let main_order = state.projected_main_item_indices(desc);
    let main_keys = desc.resolved_main_item_keys();

    let mut target_rect: Option<Rect> = None;
    let mut main_cursor = 0usize;
    for (proj_idx, rect_opt) in layout.rects.iter().enumerate() {
        let Some(item) = projected.items.get(proj_idx) else {
            continue;
        };
        if item.pinned_right {
            continue;
        }
        let is_user_sep = item.kind == ToolbarItemKind::Separator
            && item
                .persist_id
                .as_deref()
                .is_some_and(crate::reorder::is_user_separator_id);
        if is_user_sep {
            if item.persist_id.as_deref() == Some(drop_target.target_id.as_str()) {
                target_rect = *rect_opt;
                break;
            }
            continue;
        }
        let src_idx = main_order.get(main_cursor).copied();
        main_cursor = main_cursor.saturating_add(1);
        if let Some(src) = src_idx
            && main_keys
                .iter()
                .any(|(i, k)| *i == src && k == &drop_target.target_id)
        {
            target_rect = *rect_opt;
            break;
        }
    }

    let Some(rect) = target_rect else {
        return WidgetOutput::default();
    };
    let thickness = REORDER_INSERTION_LINE_THICKNESS_DP;
    let raw_x = match drop_target.placement {
        DropPlacement::Before => rect.origin.x,
        DropPlacement::After | DropPlacement::IntoGroup => rect.max().x - thickness,
    };
    let max_x = (desc.rect.max().x - thickness).max(desc.rect.origin.x);
    let line_x = raw_x.clamp(desc.rect.origin.x, max_x);
    let line_y = desc.rect.origin.y + 4.0;
    let line_h = (desc.rect.size.y - 8.0).max(2.0);
    WidgetOutput {
        primitives: vec![surface(
            Rect::new(line_x, line_y, thickness, line_h),
            0.0,
            Token::PRIMARY,
            desc.z.saturating_add(4),
        )],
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
                let motion = widget_icon_motion_action(
                    &item.icon,
                    0,
                    None,
                    EnterDelayToken::Intent,
                    disabled,
                    on || control.selected,
                    item.icon_motion,
                );
                push_widget_icon_command_with_motion(
                    &item.icon,
                    icon_rect,
                    icon_size,
                    ink,
                    disabled,
                    desc.z.saturating_add(1),
                    motion,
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
            let focus_visual =
                (control.focus_visible).then(|| crate::FocusVisualSpec::standard(rect, 4.0));

            let hit = (!disabled).then(|| {
                HitRegion::new(
                    item.id,
                    CONTROL_LAYER,
                    u32::from(desc.z.saturating_add(1)),
                    rect,
                )
                .with_shape(Shape::Rounded {
                    radii: [4.0; 4],
                    corner_n: 2.0,
                })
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
                let mut fnode = unbound_input::FocusNode::new(unbound_input::FocusId::new(item.id))
                    .with_activation(unbound_input::ActivationPolicy::Button);
                if desc.allow_reorder && !item.pinned_right {
                    fnode = fnode.with_shortcut_context(builtin_contexts::REORDERABLE_ITEM);
                }
                out.push_focus_node(fnode);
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
    let more_src = IconSource::fluent(FluentIcon::MoreHorizontal);
    icons.push(
        IconDrawCommand::centered(
            more_src.clone(),
            rect,
            16.0,
            IconRenderOptions::new(tokens.icon)
                .with_disabled(disabled)
                .with_z(z.saturating_add(1)),
        )
        .with_motion_slot(icon_motion_action(
            0,
            &more_src,
            None,
            EnterDelayToken::Intent,
            disabled,
            control.selected,
            IconMotionOverride::Default,
        )),
    );
    let hit = (!disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(z.saturating_add(1)), rect)
            .with_shape(Shape::Rounded {
                radii: [4.0; 4],
                corner_n: 2.0,
            })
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
    let chrome = crate::SurfaceChrome::overlay(menu.popup_rect, 0)
        .with_node(overlay_key)
        .with_radius(8.0)
        .with_elevation(crate::OverlayElevationTier::Menu);
    let mut overlay =
        crate::OverlaySurface::menu(overlay_key, menu.popup_rect).with_surface_chrome(chrome);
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
        let row_rect =
            vwin.row_rect_with_height(row_idx, (OVERFLOW_MENU_ROW_HEIGHT - 2.0).max(1.0));
        if !vwin.is_row_visible(row_rect) {
            continue;
        }
        let on = item.kind == ToolbarItemKind::Toggle && state.is_on(item.id);
        let row_fill = if on { tokens.item_on } else { Token::NONE };
        overlay
            .primitives
            .push(outlined(row_rect, 4.0, row_fill, Token::NONE, 0.0, 0.0, 1));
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
                .with_shape(Shape::Rounded {
                    radii: [4.0; 4],
                    corner_n: 2.0,
                })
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
                        IconEmitContext::new(&mut atlas, 1.0).resolve_widget_output(
                            &mut out,
                            &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
                        );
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

    #[test]
    fn toolbar_defaults_allow_reorder_true_and_exempts_pinned_right() {
        let d = ToolbarDesc::new(
            Rect::new(0.0, 0.0, 400.0, TOOLBAR_HEIGHT),
            vec![
                ToolbarItem::button(1, "New"),
                ToolbarItem::separator(),
                ToolbarItem::button(2, "Open"),
                ToolbarItem::button(3, "Save"),
                ToolbarItem::button(99, "Settings").pinned_right(),
            ],
        )
        .with_persist_key("toolbar/editor/main");
        assert!(d.allow_reorder);
        let mut state = ToolbarState::new();

        // 1. 未超 4dp 阈值点击按钮正常触发 ItemClicked，不置脏标
        let layout = d.layout();
        let btn1 = layout.rects[0].expect("btn1");
        let btn1_center = Vec2::new(btn1.origin.x + 16.0, btn1.origin.y + 16.0);
        assert!(state.handle_pointer_event(
            &d,
            PointerEvent::Down {
                target: Some(1),
                position: btn1_center,
                button: PointerButton::Left,
                click_count: 1,
            },
        1_000,
        ));
        assert!(state.handle_pointer_event(
            &d,
            PointerEvent::Move {
                target: Some(1),
                position: Vec2::new(btn1_center.x + 2.0, btn1_center.y),
                delta: Vec2::new(2.0, 0.0),
            },
        1_060,
        ));
        assert!(!state.is_reordering());
        assert!(state.handle_pointer_event(
            &d,
            PointerEvent::Up {
                target: Some(1),
                position: Vec2::new(btn1_center.x + 2.0, btn1_center.y),
                button: PointerButton::Left,
            },
        1_200,
        ));
        assert_eq!(
            state.drain_events(),
            vec![ToolbarEvent::ItemClicked { id: 1 }]
        );
        assert!(!state.is_persisted_reorder_dirty());

        // 2. pinned_right 项不可拖拽重排，仅触发普通点击
        let pinned_rect = layout.rects[4].expect("pinned");
        let pinned_center = Vec2::new(pinned_rect.origin.x + 16.0, pinned_rect.origin.y + 16.0);
        assert!(state.handle_pointer_event(
            &d,
            PointerEvent::Down {
                target: Some(99),
                position: pinned_center,
                button: PointerButton::Left,
                click_count: 1,
            },
        1_000,
        ));
        assert!(!state.handle_pointer_event(
            &d,
            PointerEvent::Move {
                target: Some(99),
                position: Vec2::new(20.0, pinned_center.y),
                delta: Vec2::new(-300.0, 0.0),
            },
        1_060,
        ));
        assert!(!state.is_reordering());
        assert!(state.handle_pointer_event(
            &d,
            PointerEvent::Up {
                target: Some(99),
                position: pinned_center,
                button: PointerButton::Left,
            },
        1_200,
        ));
        assert_eq!(
            state.drain_events(),
            vec![ToolbarEvent::ItemClicked { id: 99 }]
        );
        assert!(!state.is_persisted_reorder_dirty());

        // 3. pinned_right 项聚焦时键盘重排也豁免
        state.set_focused_item(Some(4));
        assert!(!state.handle_reorder_command(&d, builtin_commands::REORDER_MOVE_UP));
        assert!(!state.is_persisted_reorder_dirty());
    }

    #[test]
    fn toolbar_main_zone_drag_separator_isomorphic_reorder_and_insertion_line() {
        let d = ToolbarDesc::new(
            Rect::new(0.0, 0.0, 400.0, TOOLBAR_HEIGHT),
            vec![
                ToolbarItem::button(1, "New"),
                ToolbarItem::separator(),
                ToolbarItem::button(2, "Open"),
                ToolbarItem::button(3, "Save"),
                ToolbarItem::button(99, "Settings").pinned_right(),
            ],
        )
        .with_persist_key("toolbar/editor/main");
        let mut state = ToolbarState::new();
        let layout = d.layout();

        // 静态未拖拽时插入指示线零图元
        assert!(
            render_toolbar_reorder_indicator(&d, &state)
                .primitives
                .is_empty()
        );

        // 拖拽主区按钮 New(0) 越过 Save(3) 后方
        let btn1 = layout.rects[0].expect("btn1");
        let btn3 = layout.rects[3].expect("btn3");
        assert!(state.handle_pointer_event(
            &d,
            PointerEvent::Down {
                target: Some(1),
                position: Vec2::new(btn1.origin.x + 10.0, btn1.origin.y + 16.0),
                button: PointerButton::Left,
                click_count: 1,
            },
        1_000,
        ));
        assert!(state.handle_pointer_event(
            &d,
            PointerEvent::Move {
                target: Some(1),
                position: Vec2::new(btn3.max().x - 2.0, btn1.origin.y + 16.0),
                delta: Vec2::new(100.0, 0.0),
            },
        1_060,
        ));
        assert!(state.is_reordering());
        assert!(!state.is_persisted_reorder_dirty());

        let indicator = render_toolbar_reorder_indicator(&d, &state);
        assert_eq!(indicator.primitives.len(), 1);
        assert!(
            (indicator.primitives[0].size[0] - REORDER_INSERTION_LINE_THICKNESS_DP).abs() < 0.01
        );
        assert_eq!(
            indicator.primitives[0].fill_token_or_uv as u16,
            Token::PRIMARY.raw()
        );

        assert!(state.handle_pointer_event(
            &d,
            PointerEvent::Up {
                target: Some(1),
                position: Vec2::new(btn3.max().x - 2.0, btn1.origin.y + 16.0),
                button: PointerButton::Left,
            },
        1_200,
        ));
        assert!(!state.is_reordering());
        assert_eq!(state.projected_main_item_indices(&d), vec![1, 2, 3, 0]);
        assert!(state.take_persisted_reorder_dirty());

        // 验证 pinned_right 仍锚定在投影尾部
        let projected = state.projected_desc(&d);
        assert_eq!(projected.items.last().map(|i| i.id), Some(99));
        assert!(projected.items.last().is_some_and(|i| i.pinned_right));

        // 验证分隔线(源索引 1)支持同构键盘重排且焦点跟随
        state.set_focused_item(Some(1));
        assert!(state.handle_reorder_command(&d, builtin_commands::REORDER_MOVE_DOWN));
        assert_eq!(state.projected_main_item_indices(&d), vec![2, 1, 3, 0]);
        assert_eq!(state.focused_item(), Some(1));
        assert!(state.take_persisted_reorder_dirty());
    }

    #[test]
    fn toolbar_esc_cancel_zero_dirty_persist_roundtrip_and_focus_context() {
        let d = ToolbarDesc::new(
            Rect::new(0.0, 0.0, 400.0, TOOLBAR_HEIGHT),
            vec![
                ToolbarItem::button(1, "New"),
                ToolbarItem::button(2, "Open"),
                ToolbarItem::button(3, "Save"),
                ToolbarItem::button(99, "Pin").pinned_right(),
            ],
        )
        .with_persist_key("toolbar/main");
        let mut state = ToolbarState::new();
        state.set_focused_item(Some(2));

        // 键盘移至首位
        assert!(state.handle_reorder_command(&d, builtin_commands::REORDER_MOVE_TOP));
        assert_eq!(state.projected_main_item_indices(&d), vec![2, 0, 1]);
        assert!(state.take_persisted_reorder_dirty());

        // 拖拽中按 Esc 回滚且绝不置脏标
        let layout = state.projected_desc(&d).layout();
        let first = layout.rects[0].expect("first");
        assert!(state.handle_pointer_event(
            &d,
            PointerEvent::Down {
                target: Some(3),
                position: Vec2::new(first.origin.x + 10.0, first.origin.y + 16.0),
                button: PointerButton::Left,
                click_count: 1,
            },
        1_000,
        ));
        assert!(state.handle_pointer_event(
            &d,
            PointerEvent::Move {
                target: Some(3),
                position: Vec2::new(first.origin.x + 120.0, first.origin.y + 16.0),
                delta: Vec2::new(110.0, 0.0),
            },
        1_060,
        ));
        assert!(state.is_reordering());
        assert!(state.handle_key_event(&d, &KeyChord::new(KeyName::Named("Escape"))));
        assert!(!state.is_reordering());
        assert!(!state.is_persisted_reorder_dirty());
        assert_eq!(state.projected_main_item_indices(&d), vec![2, 0, 1]);

        // 持久化导出与水合（零脏标）
        let exported = state.export_reorder_layout(&d).expect("exported");
        let mut restored = ToolbarState::new();
        assert!(restored.hydrate_reorder_layout(&exported));
        assert!(!restored.is_persisted_reorder_dirty());
        assert_eq!(restored.persisted_reorder_revision(), 0);
        assert_eq!(restored.projected_main_item_indices(&d), vec![2, 0, 1]);

        // FocusNode：主区项激活 REORDERABLE_ITEM，pinned_right 项不激活
        let tokens = ToolbarTokens::standard();
        let main_out = emit_toolbar_item(
            &d,
            &state,
            0,
            Rect::new(0.0, 0.0, 32.0, 32.0),
            ControlState::default(),
            &[],
            tokens,
        );
        assert!(main_out.focus_emits.iter().any(|emit| {
            matches!(
                emit,
                crate::FocusEmit::Node(n) if n.shortcut_context == Some(builtin_contexts::REORDERABLE_ITEM)
            )
        }));
        let pinned_out = emit_toolbar_item(
            &d,
            &state,
            3,
            Rect::new(360.0, 0.0, 32.0, 32.0),
            ControlState::default(),
            &[],
            tokens,
        );
        assert!(pinned_out.focus_emits.iter().all(|emit| {
            matches!(
                emit,
                crate::FocusEmit::Node(n) if n.shortcut_context.is_none()
            )
        }));
    }

    #[test]
    fn toolbar_overflow_menu_uses_surface_chrome_menu_elevation_and_8dp_4dp_radii() {
        let items: Vec<ToolbarItem> = (0..8)
            .map(|i| ToolbarItem::button(i as u64 + 1, format!("Tool {i}")))
            .collect();
        let desc = ToolbarDesc::new(Rect::new(20.0, 16.0, 140.0, 40.0), items)
            .with_viewport(Rect::new(0.0, 0.0, 1280.0, 720.0));
        let layout = desc.layout();
        let state = ToolbarState {
            overflow_open: true,
            ..ToolbarState::new()
        };
        let out = emit_toolbar_overflow_menu(&desc, &layout, &state, ToolbarTokens::standard());
        assert_eq!(out.overlays.len(), 1);
        let ov = &out.overlays[0];
        let chrome = ov
            .surface_chrome
            .expect("Toolbar overflow menu must attach SurfaceChrome::overlay");
        assert_eq!(chrome.role, crate::SurfaceRole::Overlay);
        assert_eq!(chrome.corner_radii, [8.0; 4]);
        assert_eq!(
            chrome.elevation_shadow,
            crate::OverlayElevationTier::Menu.shadow_radius()
        );
        assert_eq!(
            unbound_math::f16::unpack_radii(ov.primitives[0].corner_radii),
            [4.0; 4]
        );

        let acrylic = chrome.resolve(crate::SurfaceContext::default().with_supports_backdrop(true));
        assert!(acrylic.backdrop.is_some());
        assert_eq!(acrylic.primitives.len(), 1);

        let flat = chrome.resolve(crate::SurfaceContext {
            style: crate::SurfaceStyle::Flat,
            ..crate::SurfaceContext::default()
        });
        assert!(flat.backdrop.is_none());
        assert_eq!(flat.primitives.len(), 1);
        assert_eq!(flat.primitives[0].shadow_blur, 0);
    }
}
