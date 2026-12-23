//! Fluent 2 垂直可折叠、可排序面板栈核心状态机、标题栏原语与多语种右键菜单（ADR-0141）。
//!
//! 本模块提供 `PanelStack` 的双层架构底层（控件与状态层）：
//! - 纯逻辑状态机 [`PanelStackState`]：复用 [`LinearOrderOverlay`]、[`reconcile_linear`]、
//!   [`ReorderDragSession`] 与 [`MotionPolicy`]（`MotionCategory::Movement`），完整覆盖常规折叠、
//!   Photoshop 风格 `Alt + Left Click` 双态 Solo/严格反转、`exclusive_mode` 双向联动、
//!   `4.0dp` 拖拽阈值仲裁、`Esc` 零脏标取消与键盘无障碍重排；
//! - 原子标题栏视觉原语 [`PanelStackHeaderWidget`]：严格满足 24 态图元数恒定（Stable Shape）、
//!   零硬编码 RGB、圆角仅 `0 / 4 / 8`、折叠 chevron **M2** `StateMorph`（`Quarter90`）与抓手 **M1**；
//! - 右键上下文菜单装配器 [`build_panel_stack_context_menu`]：经 [`MenuComposer`] 固定分区组装
//!   宿主追加项、`Expand All`、`Collapse All`、`Single-Expand Mode` 开关胶囊（`keep_open = true`）
//!   与 `Reset Panel Order`，菜单图标严格 **M0**。

use std::collections::BTreeMap;

use accesskit::Role;
use unbound_a11y::{A11yAction, A11yActions, A11yNode};
use unbound_anim::{
    IconMotionOverride, IconMotionProfile, MotionCategory, MotionPolicy, RotationDirection,
};
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};
use unbound_input::commands::{builtin_commands, builtin_contexts};
use unbound_input::{
    CursorKind, FocusId, FocusNode, HitRegion, KeyName, PointerButton, TriggerPhase,
};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::FocusEmit;
use crate::context_menu::{MenuComposer, MenuContribution, MenuSection};
use crate::ergonomics::{
    AlignX, AlignY, PointerModifiers, TextCtx, UiWidget, WidgetInputEvent, WidgetIntent,
    WidgetReduceCtx, WidgetReduceOutcome, WidgetTickOutcome,
};
use crate::icon_renderer::IconDrawCommand;
use crate::menu::{MenuFooter, MenuItem};
use crate::shortcut_hint_popover::ShortcutHintItem;
use crate::primitive::{glyphs, outlined, surface};
use crate::reorder::{
    DragFinish, DragPhase, DragUpdate, DropPlacement, LinearDropPosition, LinearOrderOverlay,
    LinearReconciledNode, MAX_USER_NODES_PER_CONTAINER, ReorderAxis, ReorderDragSession,
    ReorderMoveDirection, compute_drop_placement_in_rect, reconcile_linear,
};
use crate::shell::{
    WidgetIcon, icon_motion_disabled_m0, icon_motion_state_morph,
    push_widget_icon_command_with_motion_and_opacity,
};
use crate::{ControlState, FocusVisualSpec, PointerPhase, WidgetOutput};

/// `Compact` 密度下的标题栏高度（逻辑像素）。
pub const PANEL_STACK_HEADER_COMPACT: f32 = 28.0;

/// `Balanced` 默认密度下的标题栏高度（逻辑像素）。
pub const PANEL_STACK_HEADER_BALANCED: f32 = 32.0;

/// `Spacious` 密度下的标题栏高度（逻辑像素）。
pub const PANEL_STACK_HEADER_SPACIOUS: f32 = 40.0;

/// Fluent 2 面板栈统一圆角（严格落于 `0 / 4 / 8` 阶梯）。
pub const PANEL_STACK_CORNER_RADIUS: f32 = 4.0;

/// `Card` 变体面板之间的垂直间距（逻辑像素）。
pub const PANEL_STACK_CARD_GAP: f32 = 4.0;

/// 标题栏折叠 chevron 图标光学尺寸（逻辑像素）。
pub const PANEL_STACK_CHEVRON_SIZE: f32 = 12.0;

/// 标题栏可选前置业务图标光学尺寸（逻辑像素，与命令栏与导航树 16px 图标体系光学对齐）。
pub const PANEL_STACK_ICON_SIZE: f32 = 16.0;

/// 标题栏悬停拖拽抓手图标光学尺寸（逻辑像素）。
pub const PANEL_STACK_DRAG_HANDLE_SIZE: f32 = 14.0;

/// 折叠动画进度低于此阈值时跳过构建 `body` 以实现零布局开销。
pub const PANEL_STACK_BODY_SKIP_EPSILON: f32 = 0.01;

/// `PanelSizing::Flex` 默认权重。
pub const PANEL_STACK_DEFAULT_FLEX_WEIGHT: f32 = 1.0;

/// `PanelSizing::Flex` 默认最小高度（逻辑像素）。
pub const PANEL_STACK_DEFAULT_FLEX_MIN_HEIGHT: f32 = 80.0;

/// 内置右键菜单项标识：全部展开。
pub const PANEL_STACK_MENU_EXPAND_ALL: &str = "panel_stack.expand_all";

/// 内置右键菜单项标识：全部折叠。
pub const PANEL_STACK_MENU_COLLAPSE_ALL: &str = "panel_stack.collapse_all";

/// 内置右键菜单项标识：切换“同时只展开一个”互斥开关。
pub const PANEL_STACK_MENU_EXCLUSIVE: &str = "panel_stack.exclusive_mode";

/// 内置右键菜单项标识：重置面板排序。
pub const PANEL_STACK_MENU_RESET_ORDER: &str = "panel_stack.reset_order";

const SECTION_HOST: MenuSection = MenuSection::new("panel_stack.host", 0);
const SECTION_EXPAND: MenuSection = MenuSection::new("panel_stack.expand", 10);
const SECTION_MODE: MenuSection = MenuSection::new("panel_stack.mode", 20);

/// 单个面板内容体的垂直高度分配策略。
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum PanelSizing {
    /// 按内容自然高度排布（可选最小/最大高度钳制），适用于表单、属性块与快捷操作组。
    Intrinsic {
        /// 可选最小高度（逻辑像素）。
        min_height: Option<f32>,
        /// 可选最大高度（逻辑像素）。
        max_height: Option<f32>,
    },
    /// 按权重瓜分容器剩余视口高度（至少保留 `min_height`），适用于树形大纲与滚动列表。
    Flex {
        /// 相对剩余空间分配权重（非正值回退为 `1.0`）。
        weight: f32,
        /// 最小保障高度（逻辑像素，默认 `80.0`）。
        min_height: f32,
    },
}

impl Default for PanelSizing {
    fn default() -> Self {
        Self::intrinsic()
    }
}

impl PanelSizing {
    /// 构造无上下限的自然高度策略。
    #[must_use]
    pub const fn intrinsic() -> Self {
        Self::Intrinsic {
            min_height: None,
            max_height: None,
        }
    }

    /// 构造带可选最小/最大高度钳制的自然高度策略。
    #[must_use]
    pub const fn intrinsic_clamped(min_height: Option<f32>, max_height: Option<f32>) -> Self {
        Self::Intrinsic {
            min_height,
            max_height,
        }
    }

    /// 构造默认弹性填充策略（`weight = 1.0`, `min_height = 80.0`）。
    #[must_use]
    pub const fn flex() -> Self {
        Self::Flex {
            weight: PANEL_STACK_DEFAULT_FLEX_WEIGHT,
            min_height: PANEL_STACK_DEFAULT_FLEX_MIN_HEIGHT,
        }
    }

    /// 构造自定义权重与最小高度的弹性填充策略。
    #[must_use]
    pub fn flex_weighted(weight: f32, min_height: f32) -> Self {
        let safe_weight = if weight.is_finite() && weight > 0.0 {
            weight
        } else {
            PANEL_STACK_DEFAULT_FLEX_WEIGHT
        };
        let safe_min = if min_height.is_finite() && min_height >= 0.0 {
            min_height
        } else {
            PANEL_STACK_DEFAULT_FLEX_MIN_HEIGHT
        };
        Self::Flex {
            weight: safe_weight,
            min_height: safe_min,
        }
    }
}

/// 面板栈三档信息密度预设。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum PanelStackDensity {
    /// 紧凑密度（标题栏 `28px`，适用于高密度侧栏与属性检视器）。
    Compact,
    /// 标准均衡密度（默认，标题栏 `32px`）。
    #[default]
    Balanced,
    /// 宽松密度（标题栏 `40px`，适用于导航向导或展示工作区）。
    Spacious,
}

impl PanelStackDensity {
    /// 返回当前密度下的标题栏标准高度（逻辑像素）。
    #[must_use]
    pub const fn header_height(self) -> f32 {
        match self {
            Self::Compact => PANEL_STACK_HEADER_COMPACT,
            Self::Balanced => PANEL_STACK_HEADER_BALANCED,
            Self::Spacious => PANEL_STACK_HEADER_SPACIOUS,
        }
    }

    /// 返回当前密度下的标题栏水平内边距（逻辑像素）。
    #[must_use]
    pub const fn horizontal_padding(self) -> f32 {
        match self {
            Self::Compact => 6.0,
            Self::Balanced => 8.0,
            Self::Spacious => 12.0,
        }
    }

    /// 返回当前密度下的标题栏字号（逻辑像素）。
    #[must_use]
    pub const fn title_font_size(self) -> f32 {
        match self {
            Self::Compact => 12.0,
            Self::Balanced => 13.0,
            Self::Spacious => 14.0,
        }
    }
}

/// 面板栈 Fluent 2 表面变体。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum PanelStackVariant {
    /// 侧栏模式（默认）：外框透明单表面，面板间 `1px Token::DIVIDER` 细线，悬停/按压走 subtle 态。
    #[default]
    Sidebar,
    /// 卡片模式：每面板独立 `Token::CARD_BG` + `1px Token::CARD_BORDER` + `4px` 圆角与间距。
    Card,
}

/// 标题栏拖拽抓手显隐策略（默认静息零视觉侵入，遵循 ADR-0026）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DragHandleVisibility {
    /// 默认：静息态不可见，悬停或聚焦标题栏时渐显。
    #[default]
    OnHover,
    /// 始终以低对比度常驻显示，悬停/拖拽时提亮。
    Always,
    /// 隐藏抓手图标（仍允许从标题栏主热区按住拖动排序）。
    Hidden,
}

/// 标题栏折叠箭头放置位置（默认 [`ChevronPlacement::Leading`] 保持向后兼容）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ChevronPlacement {
    /// 默认：折叠箭头位于标题栏最左侧（前置业务图标之前）。
    #[default]
    Leading,
    /// 尾随：折叠箭头位于 `header_trailing` 之后（整行最末尾），前置业务图标与标题零左侧缩进偏移。
    Trailing,
}

/// 标题栏折叠箭头显隐策略（默认 [`ChevronVisibility::Always`]，遵循 ADR-0141）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ChevronVisibility {
    /// 默认：只要 `collapsible` 为真即常驻显示。
    #[default]
    Always,
    /// 展开态静息时透明度置 `0.0`，折叠态、悬停、按下或拖拽中显现（保持 24 态图元数恒定）。
    OnHoverWhenExpanded,
    /// 无论展开或折叠，静息态透明度均为 `0.0`，仅在活跃态（悬停/按下/拖拽/焦点）显现。
    OnHover,
}

/// 标题栏右侧 `header_trailing` 槽位显隐策略（默认 [`HeaderTrailingVisibility::Always`]）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum HeaderTrailingVisibility {
    /// 默认：常驻显示。
    #[default]
    Always,
    /// 静息态整棵子树透明度置 `0.0`（保留挂载、几何占位与键盘可达性），活跃态显现。
    OnHover,
}

/// 面板栈中单个面板的声明式元数据。
#[derive(Clone, Debug, PartialEq)]
pub struct PanelStackItem {
    /// 稳定语义键（用于持久化排序、展开态与确定性节点键，绝不使用数组下标）。
    pub id: String,
    /// 面板标题文案。
    pub title: String,
    /// 可选前置业务图标（遵循 ADR-0078 单色或主题双色）。
    pub icon: WidgetIcon,
    /// 内容体高度分配策略。
    pub sizing: PanelSizing,
    /// 未持久化时的默认展开状态（默认 `true`）。
    pub default_expanded: bool,
    /// 是否允许折叠（`false` 表示锚定面板：始终展开且不参与 `Alt + Click` 与 `Collapse All`）。
    pub collapsible: bool,
    /// 是否允许拖拽或键盘重排（`false` 表示顺序固定）。
    pub draggable: bool,
}

impl PanelStackItem {
    /// 构造默认可折叠、可拖拽、默认展开的自然高度面板项。
    #[must_use]
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            icon: WidgetIcon::None,
            sizing: PanelSizing::intrinsic(),
            default_expanded: true,
            collapsible: true,
            draggable: true,
        }
    }

    /// 设置标题栏前置业务图标。
    #[must_use]
    pub fn with_icon(mut self, icon: WidgetIcon) -> Self {
        self.icon = icon;
        self
    }

    /// 设置面板高度分配策略。
    #[must_use]
    pub const fn with_sizing(mut self, sizing: PanelSizing) -> Self {
        self.sizing = sizing;
        self
    }

    /// 设置默认展开态。
    #[must_use]
    pub const fn with_default_expanded(mut self, default_expanded: bool) -> Self {
        self.default_expanded = default_expanded;
        self
    }

    /// 设置是否允许折叠（`false` 为始终展开的锚定面板）。
    #[must_use]
    pub const fn with_collapsible(mut self, collapsible: bool) -> Self {
        self.collapsible = collapsible;
        self
    }

    /// 设置是否允许拖拽与键盘重排。
    #[must_use]
    pub const fn with_draggable(mut self, draggable: bool) -> Self {
        self.draggable = draggable;
        self
    }
}

/// 面板栈内置右键菜单与无障碍播报文案表（`Default` 为英文，7 语种映射见 [`crate::i18n`]）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelStackLabels {
    /// 右键菜单：全部展开。
    pub expand_all: String,
    /// 右键菜单：全部折叠。
    pub collapse_all: String,
    /// 右键菜单：同时只展开一个（开关项）。
    pub single_expand_mode: String,
    /// 右键菜单：重置面板顺序。
    pub reset_order: String,
    /// 无障碍状态文案：已展开。
    pub a11y_expanded: String,
    /// 无障碍状态文案：已折叠。
    pub a11y_collapsed: String,
    /// 键盘重排 `LiveRegion` 播报模板（支持 `{title}`、`{position}`、`{total}` 占位符）。
    pub a11y_moved_template: String,
    /// 右键菜单页脚快捷键提示弹窗标题。
    pub shortcut_popover_title: String,
    /// 右键菜单页脚快捷键提示弹窗简短说明。
    pub shortcut_popover_description: String,
    /// 右键菜单页脚快捷键项：独奏 / 反转（`Alt+Left Click`）。
    pub shortcut_solo_invert: String,
    /// 右键菜单页脚快捷键项：展开 / 折叠（`Enter / Space`）。
    pub shortcut_toggle_expand: String,
    /// 右键菜单页脚快捷键项：拖拽标题栏排序（`mouse-left:Drag`）。
    pub shortcut_drag_reorder: String,
    /// 右键菜单页脚快捷键项：上移 / 下移排序（`Alt+Up / Alt+Down`）。
    pub shortcut_reorder: String,
    /// 右键菜单页脚键盘图标触发按钮与弹窗的无障碍名称。
    pub shortcut_trigger_accessible_name: String,
}

impl Default for PanelStackLabels {
    fn default() -> Self {
        Self {
            expand_all: "Expand All".to_owned(),
            collapse_all: "Collapse All".to_owned(),
            single_expand_mode: "Single-Expand Mode".to_owned(),
            reset_order: "Reset Panel Order".to_owned(),
            a11y_expanded: "Expanded".to_owned(),
            a11y_collapsed: "Collapsed".to_owned(),
            a11y_moved_template: "Moved {title} to position {position} of {total}".to_owned(),
            shortcut_popover_title: "Panel Stack Shortcuts".to_owned(),
            shortcut_popover_description:
                "Use keyboard or modifier clicks on panel headers for quick control.".to_owned(),
            shortcut_solo_invert: "Solo / Invert".to_owned(),
            shortcut_toggle_expand: "Expand / Collapse".to_owned(),
            shortcut_drag_reorder: "Drag Header to Reorder".to_owned(),
            shortcut_reorder: "Move Panel Up / Down".to_owned(),
            shortcut_trigger_accessible_name: "Panel stack keyboard shortcuts".to_owned(),
        }
    }
}

impl PanelStackLabels {
    /// 按当前模板格式化键盘重排后的无障碍 `LiveRegion` 播报文案。
    #[must_use]
    pub fn format_moved_announcement(&self, title: &str, position: usize, total: usize) -> String {
        self.fmt_a11y_moved_template(title, position, total)
    }
}

/// 传递给宿主右键菜单回调 `on_context_menu_items` 的只读上下文快照。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelStackMenuContext {
    /// 触发右键的目标面板稳定键。
    pub target_panel_id: String,
    /// 目标面板当前是否处于展开态。
    pub is_expanded: bool,
    /// 当前面板栈是否开启“同时只展开一个”互斥模式。
    pub exclusive_mode: bool,
    /// 当前面板栈是否存在相对声明序的自定义排序。
    pub has_custom_order: bool,
    /// 当前面板栈是否允许拖拽排序（为 `false` 时隐藏 `Reset Panel Order`）。
    pub allow_reorder: bool,
}

/// 面板栈内置右键菜单动作枚举（供容器自动拦截消化，非内置项透传给宿主）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum PanelStackMenuAction {
    /// 展开全部可折叠面板。
    ExpandAll,
    /// 折叠全部可折叠面板。
    CollapseAll,
    /// 切换“同时只展开一个”互斥开关（保活不解散菜单）。
    ToggleExclusiveMode,
    /// 重置为源码声明顺序。
    ResetOrder,
}

impl PanelStackMenuAction {
    /// 按菜单项语义 ID 解析内置面板栈动作；宿主自定义项返回 `None`。
    #[must_use]
    pub fn from_menu_id(id: &str) -> Option<Self> {
        match id {
            PANEL_STACK_MENU_EXPAND_ALL => Some(Self::ExpandAll),
            PANEL_STACK_MENU_COLLAPSE_ALL => Some(Self::CollapseAll),
            PANEL_STACK_MENU_EXCLUSIVE => Some(Self::ToggleExclusiveMode),
            PANEL_STACK_MENU_RESET_ORDER => Some(Self::ResetOrder),
            _ => None,
        }
    }
}

/// 经 [`MenuComposer`] 按固定分区组装面板栈标题栏右键上下文菜单。
///
/// 分区顺序严格锁定：
/// 1. `[宿主追加项（若有）]`
/// 2. `Separator`（仅当存在宿主项时自动插入）
/// 3. `Expand All` / `Collapse All`
/// 4. `Separator`
/// 5. `Single-Expand Mode`（[`MenuItem::switch`]，`is_switch = true, keep_open = true`）
/// 6. `Reset Panel Order`（`ctx.allow_reorder == true` 时显示；无自定义顺序时禁用）
///
/// 所有菜单图标均遵循 ADR-0078 单色与 ADR-0134 **M0** 静默禁动。
#[must_use]
pub fn build_panel_stack_context_menu(
    ctx: &PanelStackMenuContext,
    labels: &PanelStackLabels,
    host_items: Vec<MenuItem>,
) -> Vec<MenuItem> {
    let mut composer = MenuComposer::<PanelStackMenuContext>::new();

    if !host_items.is_empty() {
        composer.register_fn(move |_ctx, out| {
            for (idx, item) in host_items.iter().enumerate() {
                out.push(MenuContribution::new(
                    SECTION_HOST,
                    i32::try_from(idx).unwrap_or(i32::MAX),
                    item.clone(),
                ));
            }
        });
    }

    let expand_label = labels.expand_all.clone();
    let collapse_label = labels.collapse_all.clone();
    composer.register_fn(move |_ctx, out| {
        out.push(MenuContribution::new(
            SECTION_EXPAND,
            0,
            MenuItem::action(expand_label.clone())
                .with_id(PANEL_STACK_MENU_EXPAND_ALL)
                .with_widget_icon(WidgetIcon::fluent(FluentIcon::ChevronDown)),
        ));
        out.push(MenuContribution::new(
            SECTION_EXPAND,
            1,
            MenuItem::action(collapse_label.clone())
                .with_id(PANEL_STACK_MENU_COLLAPSE_ALL)
                .with_widget_icon(WidgetIcon::fluent(FluentIcon::ChevronUp)),
        ));
    });

    let exclusive_label = labels.single_expand_mode.clone();
    let reset_label = labels.reset_order.clone();
    composer.register_fn(move |menu_ctx, out| {
        out.push(MenuContribution::new(
            SECTION_MODE,
            0,
            MenuItem::switch(
                PANEL_STACK_MENU_EXCLUSIVE,
                exclusive_label.clone(),
                menu_ctx.exclusive_mode,
            ),
        ));
        if menu_ctx.allow_reorder {
            out.push(MenuContribution::new(
                SECTION_MODE,
                1,
                MenuItem::action(reset_label.clone())
                    .with_id(PANEL_STACK_MENU_RESET_ORDER)
                    .with_widget_icon(WidgetIcon::fluent(FluentIcon::ResetView))
                    .with_disabled(!menu_ctx.has_custom_order),
            ));
        }
    });

    composer.compose(ctx)
}

/// 构造面板栈标题栏右键上下文菜单的默认底部页脚（右下角快捷键悬停提示）。
///
/// 固定输出核心交互快捷键：
/// 1. 独奏 / 反转：`Alt+Left Click`；
/// 2. 展开 / 折叠：`Enter / Space`；
/// 3. 拖拽标题栏排序：`mouse-left:Drag`（仅当 `ctx.allow_reorder == true` 时显示）；
/// 4. 上移 / 下移排序：`Alt+Up / Alt+Down`（仅当 `ctx.allow_reorder == true` 时显示）。
#[must_use]
pub fn build_panel_stack_context_menu_footer(
    ctx: &PanelStackMenuContext,
    labels: &PanelStackLabels,
) -> MenuFooter {
    let mut shortcuts = vec![
        ShortcutHintItem::new(labels.shortcut_solo_invert.clone(), "Alt+Left Click"),
        ShortcutHintItem::new(labels.shortcut_toggle_expand.clone(), "Enter / Space"),
    ];
    if ctx.allow_reorder {
        shortcuts.push(ShortcutHintItem::new(
            labels.shortcut_drag_reorder.clone(),
            "mouse-left:Drag",
        ));
        shortcuts.push(ShortcutHintItem::new(
            labels.shortcut_reorder.clone(),
            "Alt+Up / Alt+Down",
        ));
    }
    MenuFooter::new()
        .with_shortcut_popover_title(labels.shortcut_popover_title.clone())
        .with_shortcut_popover_description(labels.shortcut_popover_description.clone())
        .with_shortcut_trigger_accessible_name(labels.shortcut_trigger_accessible_name.clone())
        .with_shortcuts(shortcuts)
}

/// 标题栏指针释放后的终态仲裁结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PanelStackPointerOutcome {
    /// 无活跃会话或未产生变化。
    None,
    /// 未超拖拽阈值，触发了常规点击折叠/展开。
    Toggled {
        /// 被切换的面板稳定键。
        panel_id: String,
    },
    /// 未超拖拽阈值且按住 `Alt`，触发了 Photoshop 风格 Solo / 严格反转。
    SoloOrInverted {
        /// 被点击的面板稳定键。
        panel_id: String,
    },
    /// 已跨越 `4.0dp` 阈值完成拖拽投放（若 `reordered == true` 则已提交并置脏标）。
    Dropped {
        /// 被拖拽的源面板稳定键。
        source_id: String,
        /// 本次投放是否实际改变了面板顺序。
        reordered: bool,
    },
}

/// 过滤非正或非有限的弹性权重覆盖项（水合与运行时写入共用的纯函数）。
#[must_use]
pub fn sanitize_flex_weights(weights: &BTreeMap<String, f32>) -> BTreeMap<String, f32> {
    weights
        .iter()
        .filter(|(_, w)| w.is_finite() && **w > 0.0)
        .map(|(k, &w)| (k.clone(), w))
        .collect()
}

/// `PanelStack` 纯逻辑核心状态机（排序覆盖层、展开映射、互斥模式、动画进度与拖拽会话）。
#[derive(Clone, Debug, PartialEq)]
pub struct PanelStackState {
    /// 按稳定语义键存储的一维自定义排序覆盖层。
    pub order: LinearOrderOverlay,
    /// 按稳定语义键存储的面板展开状态映射。
    pub expanded: BTreeMap<String, bool>,
    /// 按稳定语义键存储的自定义弹性高度权重覆盖映射（仅保留正有限值）。
    pub flex_weights: BTreeMap<String, f32>,
    /// 是否开启“同时只展开一个”互斥模式。
    pub exclusive_mode: bool,
    /// 按稳定语义键存储的归一化展开动画进度（`0.0..=1.0`）。
    pub anim_progress: BTreeMap<String, f32>,
    /// 复用通用一维垂直拖拽排序会话（`4.0dp` 阈值 + Preview/Commit 隔离）。
    pub drag: ReorderDragSession,
    revision: u64,
    dirty: bool,
    live_announcement: Option<String>,
    pending_alt_click: bool,
    pending_static_click_panel: Option<String>,
}

impl Default for PanelStackState {
    fn default() -> Self {
        Self::new()
    }
}

impl PanelStackState {
    /// 构造默认空面板栈状态机。
    #[must_use]
    pub fn new() -> Self {
        Self {
            order: LinearOrderOverlay::new(),
            expanded: BTreeMap::new(),
            flex_weights: BTreeMap::new(),
            exclusive_mode: false,
            anim_progress: BTreeMap::new(),
            drag: ReorderDragSession::new(ReorderAxis::Vertical),
            revision: 0,
            dirty: false,
            live_announcement: None,
            pending_alt_click: false,
            pending_static_click_panel: None,
        }
    }

    /// 从持久化快照水合状态机（水合过程绝不置脏标，动画进度直接对齐稳态）。
    #[must_use]
    pub fn from_persisted(
        order: LinearOrderOverlay,
        expanded: BTreeMap<String, bool>,
        exclusive_mode: bool,
    ) -> Self {
        Self::from_persisted_with_weights(order, expanded, exclusive_mode, &BTreeMap::new())
    }

    /// 从含自定义弹性权重的持久化快照水合状态机（自动清洗非正/非有限值，绝不置脏标）。
    #[must_use]
    pub fn from_persisted_with_weights(
        order: LinearOrderOverlay,
        expanded: BTreeMap<String, bool>,
        exclusive_mode: bool,
        flex_weights: &BTreeMap<String, f32>,
    ) -> Self {
        let anim_progress = expanded
            .iter()
            .map(|(k, &is_open)| (k.clone(), if is_open { 1.0 } else { 0.0 }))
            .collect();
        Self {
            order,
            expanded,
            flex_weights: sanitize_flex_weights(flex_weights),
            exclusive_mode,
            anim_progress,
            drag: ReorderDragSession::new(ReorderAxis::Vertical),
            revision: 0,
            dirty: false,
            live_announcement: None,
            pending_alt_click: false,
            pending_static_click_panel: None,
        }
    }

    /// 返回单调递增的已提交状态修订号（拖拽 Preview 与 `Esc` 取消绝不递增）。
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// 返回是否存在尚未刷盘/同步的已提交状态变更。
    #[must_use]
    pub const fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// 清除脏标（通常在宿主将状态写回持久化快照后调用）。
    pub fn clear_dirty(&mut self) {
        self.dirty = false;
    }

    /// 查看最近一次键盘无障碍重排生成的 `LiveRegion` 播报文案。
    #[must_use]
    pub fn live_announcement(&self) -> Option<&str> {
        self.live_announcement.as_deref()
    }

    /// 取出并清空最近一次键盘无障碍重排生成的 `LiveRegion` 播报文案。
    pub fn take_live_announcement(&mut self) -> Option<String> {
        self.live_announcement.take()
    }

    fn mark_committed(&mut self) {
        self.revision = self.revision.saturating_add(1);
        self.dirty = true;
    }

    /// 与最新源码声明的 `items` 执行无损调和并补齐缺省展开/动画初值（不置脏标）。
    ///
    /// 返回按当前显示顺序排列的活跃面板稳定键列表。
    pub fn sync_items(&mut self, items: &[PanelStackItem]) -> Vec<String> {
        let source_ids: Vec<&str> = items.iter().map(|it| it.id.as_str()).collect();
        let reconciled = reconcile_linear(&source_ids, &self.order, MAX_USER_NODES_PER_CONTAINER);
        if !self.order.is_empty() {
            self.order = reconciled.export_overlay;
        }
        for item in items {
            let initial_open = if !item.collapsible {
                true
            } else {
                *self
                    .expanded
                    .entry(item.id.clone())
                    .or_insert(item.default_expanded)
            };
            if !item.collapsible {
                self.expanded.insert(item.id.clone(), true);
                self.anim_progress.insert(item.id.clone(), 1.0);
            } else {
                self.anim_progress
                    .entry(item.id.clone())
                    .or_insert(if initial_open { 1.0 } else { 0.0 });
            }
        }
        reconciled
            .projected
            .into_iter()
            .filter_map(|node| match node {
                LinearReconciledNode::Item(id) => Some(id),
                LinearReconciledNode::UserSeparator { .. } => None,
            })
            .collect()
    }

    /// 只读投影：返回与 `items` 无损调和后的活跃面板显示顺序。
    #[must_use]
    pub fn ordered_ids(&self, items: &[PanelStackItem]) -> Vec<String> {
        let source_ids: Vec<&str> = items.iter().map(|it| it.id.as_str()).collect();
        let reconciled = reconcile_linear(&source_ids, &self.order, MAX_USER_NODES_PER_CONTAINER);
        reconciled
            .projected
            .into_iter()
            .filter_map(|node| match node {
                LinearReconciledNode::Item(id) => Some(id),
                LinearReconciledNode::UserSeparator { .. } => None,
            })
            .collect()
    }

    /// 判断当前面板显示顺序是否偏离了源码默认声明顺序。
    #[must_use]
    pub fn has_custom_order(&self, items: &[PanelStackItem]) -> bool {
        if self.order.is_empty() {
            return false;
        }
        let projected = self.ordered_ids(items);
        let default_ids: Vec<&str> = items.iter().map(|it| it.id.as_str()).collect();
        projected.len() == default_ids.len()
            && projected
                .iter()
                .zip(default_ids.iter())
                .any(|(actual, expected)| actual.as_str() != *expected)
    }

    /// 查询指定面板的逻辑展开状态（`collapsible == false` 恒返回 `true`）。
    #[must_use]
    pub fn is_expanded(&self, item: &PanelStackItem) -> bool {
        if !item.collapsible {
            return true;
        }
        self.expanded
            .get(&item.id)
            .copied()
            .unwrap_or(item.default_expanded)
    }

    /// 查询指定面板的当前归一化展开动画进度（`0.0..=1.0`）。
    #[must_use]
    pub fn progress(&self, item: &PanelStackItem) -> f32 {
        if !item.collapsible {
            return 1.0;
        }
        let fallback = if self.is_expanded(item) { 1.0 } else { 0.0 };
        self.anim_progress
            .get(&item.id)
            .copied()
            .unwrap_or(fallback)
            .clamp(0.0, 1.0)
    }

    /// 判断本帧是否应构建指定面板的内容体（进度 `< 0.01` 时跳过构建以实现零布局开销）。
    #[must_use]
    pub fn should_build_body(&self, item: &PanelStackItem) -> bool {
        !item.collapsible || self.progress(item) >= PANEL_STACK_BODY_SKIP_EPSILON
    }

    /// 构造指定目标面板的右键上下文菜单快照。
    #[must_use]
    pub fn menu_context(
        &self,
        target_panel_id: &str,
        allow_reorder: bool,
        items: &[PanelStackItem],
    ) -> PanelStackMenuContext {
        let is_expanded = items
            .iter()
            .find(|it| it.id == target_panel_id)
            .is_some_and(|it| self.is_expanded(it));
        PanelStackMenuContext {
            target_panel_id: target_panel_id.to_owned(),
            is_expanded,
            exclusive_mode: self.exclusive_mode,
            has_custom_order: self.has_custom_order(items),
            allow_reorder,
        }
    }

    /// 常规切换单个可折叠面板；若处于 `exclusive_mode` 且目标被展开，则自动折叠其余可折叠面板。
    pub fn toggle_panel(&mut self, id: &str, items: &[PanelStackItem]) -> bool {
        let Some(target) = items.iter().find(|it| it.id == id) else {
            return false;
        };
        if !target.collapsible {
            return false;
        }
        let next = !self.is_expanded(target);
        if next && self.exclusive_mode {
            for item in items {
                if item.collapsible {
                    self.expanded.insert(item.id.clone(), item.id == id);
                }
            }
        } else {
            self.expanded.insert(target.id.clone(), next);
        }
        self.mark_committed();
        true
    }

    /// Photoshop 风格 `Alt + Left Click`（或 `Alt + Enter/Space`）双态 Solo / 严格反转状态机。
    ///
    /// 规则（仅作用于 `collapsible == true` 的面板；`collapsible == false` 锚定面板始终展开且不参与判定）：
    /// - 若总可折叠面板数 `<= 1`：退化为常规 [`Self::toggle_panel`]；
    /// - 若当前面板 `id` 是唯一展开的可折叠面板且存在其他可折叠面板：**严格反转**（折叠 `id`，展开其余全部可折叠面板），
    ///   且当 `exclusive_mode == true` 且其余可折叠面板数 `>= 2` 时自动将 `exclusive_mode` 切回 `false`；
    /// - 否则：**Solo `id`**（仅展开 `id`，折叠其余全部可折叠面板）。
    pub fn solo_or_invert_toggle(&mut self, id: &str, items: &[PanelStackItem]) -> bool {
        let Some(target) = items.iter().find(|it| it.id == id) else {
            return false;
        };
        if !target.collapsible {
            return false;
        }
        let collapsible: Vec<&PanelStackItem> = items.iter().filter(|it| it.collapsible).collect();
        if collapsible.len() <= 1 {
            return self.toggle_panel(id, items);
        }

        let target_open = self.is_expanded(target);
        let other_open_count = collapsible
            .iter()
            .filter(|it| it.id != id && self.is_expanded(it))
            .count();
        let other_collapsible_count = collapsible.len().saturating_sub(1);

        if target_open && other_open_count == 0 {
            // 严格反转：折叠当前，展开其余所有可折叠面板。
            for item in &collapsible {
                self.expanded.insert(item.id.clone(), item.id != id);
            }
            if self.exclusive_mode && other_collapsible_count >= 2 {
                self.exclusive_mode = false;
            }
        } else {
            // Solo 当前：仅展开当前，折叠其余所有可折叠面板。
            for item in &collapsible {
                self.expanded.insert(item.id.clone(), item.id == id);
            }
        }

        self.mark_committed();
        true
    }

    /// 展开全部可折叠面板；若当前处于 `exclusive_mode` 且可折叠面板数 `>= 2`，自动关闭 `exclusive_mode`。
    pub fn expand_all(&mut self, items: &[PanelStackItem]) -> bool {
        let mut changed = false;
        let mut collapsible_count = 0usize;
        for item in items {
            if item.collapsible {
                collapsible_count = collapsible_count.saturating_add(1);
                if !self.is_expanded(item) {
                    changed = true;
                }
                self.expanded.insert(item.id.clone(), true);
            }
        }
        if self.exclusive_mode && collapsible_count >= 2 {
            self.exclusive_mode = false;
            changed = true;
        }
        if changed {
            self.mark_committed();
        }
        changed
    }

    /// 折叠全部可折叠面板（`collapsible == false` 的锚定面板保持展开）。
    pub fn collapse_all(&mut self, items: &[PanelStackItem]) -> bool {
        let mut changed = false;
        for item in items {
            if item.collapsible {
                if self.is_expanded(item) {
                    changed = true;
                }
                self.expanded.insert(item.id.clone(), false);
            }
        }
        if changed {
            self.mark_committed();
        }
        changed
    }

    /// 设置“同时只展开一个”互斥模式。
    ///
    /// 当从 `false -> true` 且存在多个已展开可折叠面板时，优先保留 `preferred_panel_id`
    /// （若其当前已展开且可折叠），否则保留当前显示顺序中的首个已展开可折叠面板，并折叠其余项。
    pub fn set_exclusive_mode(
        &mut self,
        enabled: bool,
        preferred_panel_id: Option<&str>,
        items: &[PanelStackItem],
    ) -> bool {
        let mut changed = self.exclusive_mode != enabled;
        self.exclusive_mode = enabled;

        if enabled {
            let ordered = self.ordered_ids(items);
            let expanded_collapsible: Vec<String> = ordered
                .into_iter()
                .filter(|id| {
                    items
                        .iter()
                        .find(|it| it.id == *id)
                        .is_some_and(|it| it.collapsible && self.is_expanded(it))
                })
                .collect();

            if expanded_collapsible.len() > 1 {
                let keep_id = preferred_panel_id
                    .filter(|pref| expanded_collapsible.iter().any(|id| id == pref))
                    .map(ToOwned::to_owned)
                    .or_else(|| expanded_collapsible.first().cloned());

                if let Some(keep) = keep_id {
                    for id in expanded_collapsible {
                        if id != keep {
                            self.expanded.insert(id, false);
                            changed = true;
                        }
                    }
                }
            }
        }

        if changed {
            self.mark_committed();
        }
        changed
    }

    /// 重置面板排序为源码默认顺序。
    pub fn reset_order(&mut self, items: &[PanelStackItem]) -> bool {
        let had_custom = self.has_custom_order(items);
        if !had_custom && self.order.is_empty() {
            return false;
        }
        self.order = LinearOrderOverlay::new();
        if had_custom {
            self.mark_committed();
        }
        had_custom
    }

    /// 读取指定面板的有效弹性权重（优先取已清洗的自定义覆盖值，否则回退至 `default_weight`）。
    #[must_use]
    pub fn effective_flex_weight(&self, panel_id: &str, default_weight: f32) -> f32 {
        if let Some(&w) = self.flex_weights.get(panel_id)
            && w.is_finite()
            && w > 0.0
        {
            return w;
        }
        if default_weight.is_finite() && default_weight > 0.0 {
            default_weight
        } else {
            PANEL_STACK_DEFAULT_FLEX_WEIGHT
        }
    }

    /// 写入指定面板的自定义弹性权重（非正/非有限值会被忽略并返回 `false`）。
    pub fn set_flex_weight(&mut self, panel_id: &str, weight: f32) -> bool {
        if !weight.is_finite() || weight <= 0.0 {
            return false;
        }
        let changed = self
            .flex_weights
            .get(panel_id)
            .is_none_or(|prev| (*prev - weight).abs() > 1e-5);
        if changed {
            self.flex_weights.insert(panel_id.to_owned(), weight);
            self.mark_committed();
        }
        changed
    }

    /// 重置相邻面板对的自定义弹性权重，使其回退至配置默认值。
    pub fn reset_flex_weight_pair(&mut self, upper_id: &str, lower_id: &str) -> bool {
        let removed_upper = self.flex_weights.remove(upper_id).is_some();
        let removed_lower = self.flex_weights.remove(lower_id).is_some();
        let changed = removed_upper || removed_lower;
        if changed {
            self.mark_committed();
        }
        changed
    }

    /// 对相邻且均展开的 `Flex` 面板对执行带 `min_height` 钳制的零和高度转移，并保持两者权重之和不变。
    #[expect(clippy::too_many_arguments)]
    pub fn resize_flex_pair(
        &mut self,
        upper_id: &str,
        lower_id: &str,
        upper_height: f32,
        lower_height: f32,
        upper_min: f32,
        lower_min: f32,
        delta_y: f32,
        default_upper_weight: f32,
        default_lower_weight: f32,
    ) -> bool {
        if !upper_height.is_finite()
            || !lower_height.is_finite()
            || !delta_y.is_finite()
            || upper_height < 0.0
            || lower_height < 0.0
        {
            return false;
        }
        let total_height = upper_height + lower_height;
        if total_height <= 1e-4 {
            return false;
        }
        let safe_upper_min = if upper_min.is_finite() && upper_min >= 0.0 {
            upper_min
        } else {
            0.0
        };
        let safe_lower_min = if lower_min.is_finite() && lower_min >= 0.0 {
            lower_min
        } else {
            0.0
        };
        let min_upper_allowed = safe_upper_min.min(total_height);
        let max_upper_allowed = (total_height - safe_lower_min).max(min_upper_allowed);
        let next_upper_h = (upper_height + delta_y).clamp(min_upper_allowed, max_upper_allowed);
        let next_lower_h = (total_height - next_upper_h).max(0.0);

        let w_upper = self.effective_flex_weight(upper_id, default_upper_weight);
        let w_lower = self.effective_flex_weight(lower_id, default_lower_weight);
        let w_sum = w_upper + w_lower;
        if !w_sum.is_finite() || w_sum <= 1e-6 {
            return false;
        }
        // 为极小权重保留最小正下界，避免 0.0 被持久化清洗丢弃。
        let min_w = (w_sum * 1e-4).max(1e-4);
        let raw_upper_w = w_sum * (next_upper_h / total_height);
        let next_upper_w = raw_upper_w.clamp(min_w, (w_sum - min_w).max(min_w));
        let next_lower_w = (w_sum - next_upper_w).max(min_w);

        let changed = self
            .flex_weights
            .get(upper_id)
            .is_none_or(|prev| (*prev - next_upper_w).abs() > 1e-5)
            || self
                .flex_weights
                .get(lower_id)
                .is_none_or(|prev| (*prev - next_lower_w).abs() > 1e-5)
            || (next_upper_h - upper_height).abs() > 1e-4
            || (next_lower_h - lower_height).abs() > 1e-4;
        if changed {
            self.flex_weights.insert(upper_id.to_owned(), next_upper_w);
            self.flex_weights.insert(lower_id.to_owned(), next_lower_w);
            self.mark_committed();
        }
        changed
    }

    /// 消化内置右键菜单动作，返回状态是否实际变化。
    pub fn apply_menu_action(
        &mut self,
        action: PanelStackMenuAction,
        target_panel_id: &str,
        items: &[PanelStackItem],
    ) -> bool {
        match action {
            PanelStackMenuAction::ExpandAll => self.expand_all(items),
            PanelStackMenuAction::CollapseAll => self.collapse_all(items),
            PanelStackMenuAction::ToggleExclusiveMode => {
                self.set_exclusive_mode(!self.exclusive_mode, Some(target_panel_id), items)
            }
            PanelStackMenuAction::ResetOrder => self.reset_order(items),
        }
    }

    /// 返回当前持有待决点击或待决拖拽按压会话的面板 ID（用于 `pointer_up` 越界取消校验）。
    #[must_use]
    pub fn pending_press_panel_id(&self) -> Option<&str> {
        self.pending_static_click_panel
            .as_deref()
            .or_else(|| self.drag.source_id())
    }

    /// 在标题栏主热区 `pointer_down` 时以显式单调时间戳 `now_ms` 登记候选点击/拖拽会话（绝不置脏标）。
    pub fn begin_header_press_at(
        &mut self,
        panel_id: &str,
        pointer: Vec2,
        modifiers: PointerModifiers,
        allow_reorder: bool,
        items: &[PanelStackItem],
        now_ms: u64,
    ) -> bool {
        let Some(item) = items.iter().find(|it| it.id == panel_id) else {
            return false;
        };
        self.pending_alt_click = modifiers.alt;
        if allow_reorder && item.draggable {
            self.pending_static_click_panel = None;
            self.drag.begin_press_at(panel_id, pointer, now_ms);
        } else {
            self.drag.cancel();
            self.pending_static_click_panel = Some(panel_id.to_owned());
        }
        true
    }

    /// 在标题栏主热区 `pointer_down` 时登记候选点击/拖拽会话（单元测试便捷封装，等价于 `now_ms = 0`）。
    pub fn begin_header_press(
        &mut self,
        panel_id: &str,
        pointer: Vec2,
        modifiers: PointerModifiers,
        allow_reorder: bool,
        items: &[PanelStackItem],
    ) -> bool {
        self.begin_header_press_at(panel_id, pointer, modifiers, allow_reorder, items, 0)
    }

    /// 在指针移动时以显式单调时间戳 `now_ms` 推进 `DragGuardSession` 阈值仲裁，并按目标面板矩形计算 `Before/After` 投放点。
    ///
    /// 当指针拖出首个面板上方或末个面板下方（含边缘自动滚动热区与底部空白区）时，
    /// 自动钳制至首个非源面板的 `Before` 或末尾非源面板的 `After`。全程仅维护瞬态 Preview，绝不置脏标。
    pub fn update_header_drag_at(
        &mut self,
        pointer: Vec2,
        panel_rects: &[(String, Rect)],
        now_ms: u64,
    ) -> DragUpdate {
        let update = self.drag.update_pointer_at(pointer, now_ms);
        if self.drag.is_dragging() {
            let source_id = self.drag.source_id().map(ToOwned::to_owned);
            let mut resolved_target = None;
            for (target_id, rect) in panel_rects {
                if source_id.as_deref() == Some(target_id.as_str()) {
                    continue;
                }
                if pointer.y >= rect.origin.y && pointer.y <= rect.max().y {
                    let placement = compute_drop_placement_in_rect(
                        pointer,
                        *rect,
                        ReorderAxis::Vertical,
                        false,
                    );
                    resolved_target = Some(crate::reorder::ReorderDropTarget::new(
                        target_id.clone(),
                        placement,
                    ));
                    break;
                }
            }
            if resolved_target.is_none() && !panel_rects.is_empty() {
                if let Some((_, first_rect)) = panel_rects.first()
                    && pointer.y < first_rect.origin.y
                {
                    if let Some((first_non_src, _)) = panel_rects
                        .iter()
                        .find(|(id, _)| source_id.as_deref() != Some(id.as_str()))
                    {
                        resolved_target = Some(crate::reorder::ReorderDropTarget::new(
                            first_non_src.clone(),
                            DropPlacement::Before,
                        ));
                    }
                } else if let Some((_, last_rect)) = panel_rects.last()
                    && pointer.y > last_rect.max().y
                {
                    if let Some((last_non_src, _)) = panel_rects
                        .iter()
                        .rev()
                        .find(|(id, _)| source_id.as_deref() != Some(id.as_str()))
                    {
                        resolved_target = Some(crate::reorder::ReorderDropTarget::new(
                            last_non_src.clone(),
                            DropPlacement::After,
                        ));
                    }
                }
            }
            self.drag.set_drop_target(resolved_target);
        }
        update
    }

    /// 在指针移动时推进拖拽阈值仲裁与投放点计算（单元测试便捷封装，等价于 `now_ms = 250`）。
    pub fn update_header_drag(
        &mut self,
        pointer: Vec2,
        panel_rects: &[(String, Rect)],
    ) -> DragUpdate {
        self.update_header_drag_at(pointer, panel_rects, 250)
    }

    /// 在标题栏主热区 `pointer_up` 时以显式单调时间戳 `now_ms` 结束会话：
    /// - 未跨拖拽阈值：执行常规切换或 `Alt + Left Click` Solo/严格反转；
    /// - 已跨拖拽阈值：经 `DragGuardSession` 校验后仅执行拖拽投放排序，绝不触发 `Alt + Click`。
    pub fn finish_header_pointer_up_at(
        &mut self,
        items: &[PanelStackItem],
        now_ms: u64,
    ) -> PanelStackPointerOutcome {
        let was_alt = self.pending_alt_click;
        self.pending_alt_click = false;

        if let Some(static_panel_id) = self.pending_static_click_panel.take() {
            return if was_alt {
                if self.solo_or_invert_toggle(&static_panel_id, items) {
                    PanelStackPointerOutcome::SoloOrInverted {
                        panel_id: static_panel_id,
                    }
                } else {
                    PanelStackPointerOutcome::None
                }
            } else if self.toggle_panel(&static_panel_id, items) {
                PanelStackPointerOutcome::Toggled {
                    panel_id: static_panel_id,
                }
            } else {
                PanelStackPointerOutcome::None
            };
        }

        match self.drag.finish_pointer_up_at(now_ms) {
            DragFinish::None => PanelStackPointerOutcome::None,
            DragFinish::Click { item_id } => {
                if was_alt {
                    if self.solo_or_invert_toggle(&item_id, items) {
                        PanelStackPointerOutcome::SoloOrInverted { panel_id: item_id }
                    } else {
                        PanelStackPointerOutcome::None
                    }
                } else if self.toggle_panel(&item_id, items) {
                    PanelStackPointerOutcome::Toggled { panel_id: item_id }
                } else {
                    PanelStackPointerOutcome::None
                }
            }
            DragFinish::Drop { source_id, target } => {
                let mut reordered = false;
                if let Some(drop_target) = target {
                    let linear_pos = match drop_target.placement {
                        DropPlacement::Before | DropPlacement::IntoGroup => {
                            LinearDropPosition::Before
                        }
                        DropPlacement::After => LinearDropPosition::After,
                    };
                    let before_order = self.ordered_ids(items);
                    self.ensure_order_materialized(items);
                    let moved =
                        self.order
                            .move_node(&source_id, &drop_target.target_id, linear_pos);
                    if moved {
                        let after_order = self.ordered_ids(items);
                        if after_order != before_order {
                            reordered = true;
                            self.mark_committed();
                        }
                    }
                }
                PanelStackPointerOutcome::Dropped {
                    source_id,
                    reordered,
                }
            }
        }
    }

    /// 在标题栏主热区 `pointer_up` 时结束会话（单元测试便捷封装，等价于 `now_ms = 400`）。
    pub fn finish_header_pointer_up(
        &mut self,
        items: &[PanelStackItem],
    ) -> PanelStackPointerOutcome {
        self.finish_header_pointer_up_at(items, 400)
    }

    /// 取消活跃拖拽或待决按下（如 `Esc`、窗口失焦或外部拖放抢占）：零脏标、不递增 `revision`。
    pub fn cancel_drag(&mut self) -> bool {
        self.pending_alt_click = false;
        let had_static = self.pending_static_click_panel.take().is_some();
        let had_drag = self.drag.cancel();
        had_static || had_drag
    }

    /// 键盘无障碍重排（响应 `REORDER_MOVE_{UP,DOWN,TOP,BOTTOM}`），并生成 `LiveRegion` 播报。
    pub fn reorder_keyboard(
        &mut self,
        panel_id: &str,
        direction: ReorderMoveDirection,
        allow_reorder: bool,
        items: &[PanelStackItem],
        labels: &PanelStackLabels,
    ) -> bool {
        if !allow_reorder {
            return false;
        }
        let Some(item) = items.iter().find(|it| it.id == panel_id) else {
            return false;
        };
        if !item.draggable {
            return false;
        }
        let before_order = self.ordered_ids(items);
        let Some(pos) = before_order.iter().position(|id| id == panel_id) else {
            return false;
        };
        let (target_id, linear_pos) = match direction {
            ReorderMoveDirection::Up => {
                if pos == 0 {
                    return false;
                }
                (&before_order[pos - 1], LinearDropPosition::Before)
            }
            ReorderMoveDirection::Down => {
                if pos + 1 >= before_order.len() {
                    return false;
                }
                (&before_order[pos + 1], LinearDropPosition::After)
            }
            ReorderMoveDirection::Top => {
                if pos == 0 {
                    return false;
                }
                (&before_order[0], LinearDropPosition::Before)
            }
            ReorderMoveDirection::Bottom => {
                if pos + 1 >= before_order.len() {
                    return false;
                }
                (
                    &before_order[before_order.len() - 1],
                    LinearDropPosition::After,
                )
            }
        };
        self.ensure_order_materialized(items);
        if !self.order.move_node(panel_id, target_id, linear_pos) {
            return false;
        }
        let after_order = self.ordered_ids(items);
        if after_order == before_order {
            return false;
        }
        if let Some(pos_idx) = after_order.iter().position(|id| id == panel_id) {
            self.live_announcement = Some(labels.format_moved_announcement(
                &item.title,
                pos_idx.saturating_add(1),
                after_order.len(),
            ));
        }
        self.mark_committed();
        true
    }

    /// 在给定 [`MotionPolicy`] 下按 `MotionCategory::Movement` 步进所有面板的折叠/展开动画进度。
    ///
    /// - `reduced_motion` 或 `Movement` 关闭时 `0ms` 瞬切至终态；
    /// - 收敛后返回 [`WidgetTickOutcome::IDLE`]，实现 0-FPS 休眠。
    pub fn tick_with_policy(
        &mut self,
        dt: f32,
        policy: MotionPolicy,
        items: &[PanelStackItem],
    ) -> WidgetTickOutcome {
        let snap = policy.should_snap_for(MotionCategory::Movement, false);
        let scaled_dt = policy.effective_dt_for(MotionCategory::Movement, dt);
        let mut any_changed = false;
        let mut any_animating = false;

        for item in items {
            let target = if self.is_expanded(item) { 1.0 } else { 0.0 };
            let entry = self.anim_progress.entry(item.id.clone()).or_insert(target);
            if !item.collapsible || snap {
                if (*entry - target).abs() > f32::EPSILON {
                    *entry = target;
                    any_changed = true;
                }
                continue;
            }
            let diff = target - *entry;
            if diff.abs() <= 0.005 {
                if (*entry - target).abs() > f32::EPSILON {
                    *entry = target;
                    any_changed = true;
                }
            } else {
                if dt > 0.0 {
                    *entry = (*entry + diff * (scaled_dt * 14.0).clamp(0.0, 1.0)).clamp(0.0, 1.0);
                    any_changed = true;
                }
                any_animating = true;
            }
        }

        if any_animating {
            WidgetTickOutcome::relayout_and_continue()
        } else if any_changed {
            WidgetTickOutcome {
                repaint: true,
                relayout: true,
                keep_animating: false,
            }
        } else {
            WidgetTickOutcome::IDLE
        }
    }

    fn ensure_order_materialized(&mut self, items: &[PanelStackItem]) {
        let source_ids: Vec<&str> = items.iter().map(|it| it.id.as_str()).collect();
        let reconciled = reconcile_linear(&source_ids, &self.order, MAX_USER_NODES_PER_CONTAINER);
        self.order = reconciled.export_overlay;
    }
}

/// 原子标题栏原语 [`PanelStackHeaderWidget`] 在 `reduce` 中产出的交互动作。
#[derive(Clone, Debug, PartialEq)]
pub enum PanelStackHeaderAction {
    /// 常规切换折叠/展开（左键点击或 `Enter` / `Space`）。
    Toggle,
    /// Photoshop 风格独奏/严格反转（`Alt + Left Click` 或 `Alt + Enter` / `Alt + Space`）。
    SoloOrInvert,
    /// 在指定屏幕坐标打开标题栏右键上下文菜单。
    OpenContextMenu(Vec2),
    /// 键盘无障碍重排命令（`REORDER_MOVE_{UP,DOWN,TOP,BOTTOM}`）。
    Reorder(ReorderMoveDirection),
    /// 取消当前拖拽会话（`Esc` / `NAV_CANCEL`）。
    CancelDrag,
}

/// [`PanelStackHeaderWidget`] 的局部交互状态。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PanelStackHeaderState {
    /// 标题栏最近一次未消费的离散交互动作（由容器或测试读取消费）。
    pub pending_action: Option<PanelStackHeaderAction>,
    pressed_origin: Option<Vec2>,
    pressed_alt: bool,
}

impl PanelStackHeaderState {
    /// 取出并清空最近一次由标题栏归约出的交互动作。
    pub fn take_action(&mut self) -> Option<PanelStackHeaderAction> {
        self.pending_action.take()
    }
}

/// `PanelStack` 左侧主热区原子标题栏视觉原语。
///
/// 严格遵守：
/// - 24 态图元数恒定（Stable Shape）：背景表面 + 卡片描边 + 底部 `1px` 分割线 + 标题字形；
/// - 折叠 chevron 使用统一 [`IconDrawCommand`] 定级 **M2**（`StateMorph` + `Quarter90`）；
/// - 拖拽抓手使用 `FluentIcon::DragHandle` 封顶 **M1**（默认 `OnHover` 静息零视觉侵入）；
/// - 注册独立 [`FocusNode`]，允许重排时激活 [`builtin_contexts::REORDERABLE_ITEM`]。
#[derive(Clone, Debug, PartialEq)]
pub struct PanelStackHeaderWidget {
    /// 面板稳定语义键。
    pub panel_id: String,
    /// 标题文案。
    pub title: String,
    /// 可选前置业务图标（单色 T0）。
    pub icon: WidgetIcon,
    /// 是否处于展开态。
    pub expanded: bool,
    /// 是否允许折叠。
    pub collapsible: bool,
    /// 面板栈是否允许排序。
    pub allow_reorder: bool,
    /// 当前面板是否允许拖拽/键盘重排。
    pub draggable: bool,
    /// 是否正在被拖拽。
    pub dragging: bool,
    /// 密度预设（控制高度、字号与水平内边距）。
    pub density: PanelStackDensity,
    /// 表面变体（`Sidebar` / `Card`）。
    pub variant: PanelStackVariant,
    /// 抓手显隐策略（默认 `OnHover`）。
    pub drag_handle_visibility: DragHandleVisibility,
    /// 折叠箭头显隐策略（默认 `Always`）。
    pub chevron_visibility: ChevronVisibility,
    /// 折叠箭头放置位置（默认 `Leading`）。
    pub chevron_placement: ChevronPlacement,
    /// 可选整行活跃态覆写（供宿主 `header_row` 统一驱动左侧箭头显隐，避免悬停 `header_trailing` 闪烁）。
    pub chevron_active_override: Option<bool>,
    /// 是否在底部绘制 `1px Token::DIVIDER`（仅 `Sidebar` 变体生效，隐藏时透明以保持图元数恒定）。
    pub show_bottom_divider: bool,
    /// 是否由标题栏自身绘制 `Card` 变体底色与外描边（独立展示默认 `true`；托管容器内嵌时置 `false` 由外层卡片统一承载）。
    pub show_card_chrome: bool,
    /// 是否由标题栏原语自身绘制悬停/按压/拖拽背景底板与描边（独立展示默认 `true`；托管容器由整行 `header_row` 统一承载时置 `false`）。
    pub show_surface_bg: bool,
    /// 可选无障碍集合位置（1-based 序号与总数）。
    pub position_in_set: Option<(usize, usize)>,
    /// 基础绘制层序键。
    pub z: u16,
}

impl PanelStackHeaderWidget {
    /// 构造默认平衡密度、`Sidebar` 变体的面板标题栏原语。
    #[must_use]
    pub fn new(panel_id: impl Into<String>, title: impl Into<String>, expanded: bool) -> Self {
        Self {
            panel_id: panel_id.into(),
            title: title.into(),
            icon: WidgetIcon::None,
            expanded,
            collapsible: true,
            allow_reorder: true,
            draggable: true,
            dragging: false,
            density: PanelStackDensity::Balanced,
            variant: PanelStackVariant::Sidebar,
            drag_handle_visibility: DragHandleVisibility::OnHover,
            chevron_visibility: ChevronVisibility::Always,
            chevron_placement: ChevronPlacement::Leading,
            chevron_active_override: None,
            show_bottom_divider: true,
            show_card_chrome: true,
            show_surface_bg: true,
            position_in_set: None,
            z: 600,
        }
    }

    /// 从 [`PanelStackItem`] 快速构造标题栏原语。
    #[must_use]
    pub fn from_item(item: &PanelStackItem, expanded: bool) -> Self {
        Self::new(item.id.clone(), item.title.clone(), expanded)
            .with_icon(item.icon.clone())
            .with_collapsible(item.collapsible)
            .with_draggable(item.draggable)
    }

    /// 设置前置业务图标。
    #[must_use]
    pub fn with_icon(mut self, icon: WidgetIcon) -> Self {
        self.icon = icon;
        self
    }

    /// 设置是否允许折叠。
    #[must_use]
    pub const fn with_collapsible(mut self, collapsible: bool) -> Self {
        self.collapsible = collapsible;
        self
    }

    /// 设置面板栈排序总开关。
    #[must_use]
    pub const fn with_allow_reorder(mut self, allow_reorder: bool) -> Self {
        self.allow_reorder = allow_reorder;
        self
    }

    /// 设置当前面板是否可重排。
    #[must_use]
    pub const fn with_draggable(mut self, draggable: bool) -> Self {
        self.draggable = draggable;
        self
    }

    /// 设置是否处于拖拽中态。
    #[must_use]
    pub const fn with_dragging(mut self, dragging: bool) -> Self {
        self.dragging = dragging;
        self
    }

    /// 设置密度预设。
    #[must_use]
    pub const fn with_density(mut self, density: PanelStackDensity) -> Self {
        self.density = density;
        self
    }

    /// 设置表面变体。
    #[must_use]
    pub const fn with_variant(mut self, variant: PanelStackVariant) -> Self {
        self.variant = variant;
        self
    }

    /// 设置抓手显隐策略。
    #[must_use]
    pub const fn with_drag_handle_visibility(mut self, visibility: DragHandleVisibility) -> Self {
        self.drag_handle_visibility = visibility;
        self
    }

    /// 设置折叠箭头显隐策略。
    #[must_use]
    pub const fn with_chevron_visibility(mut self, visibility: ChevronVisibility) -> Self {
        self.chevron_visibility = visibility;
        self
    }

    /// 设置折叠箭头放置位置（默认 [`ChevronPlacement::Leading`]）。
    #[must_use]
    pub const fn with_chevron_placement(mut self, placement: ChevronPlacement) -> Self {
        self.chevron_placement = placement;
        self
    }

    /// 覆写整行活跃态以统一驱动折叠箭头显隐（避免悬停 `header_trailing` 时闪烁）。
    #[must_use]
    pub const fn with_chevron_active(mut self, active: bool) -> Self {
        self.chevron_active_override = Some(active);
        self
    }

    /// 设置是否显示底部分割线。
    #[must_use]
    pub const fn with_bottom_divider(mut self, show: bool) -> Self {
        self.show_bottom_divider = show;
        self
    }

    /// 设置是否由标题栏自身绘制 `Card` 变体底色与外描边（托管容器内嵌时应置 `false` 避免双层描边与分槽竖线）。
    #[must_use]
    pub const fn with_card_chrome(mut self, show: bool) -> Self {
        self.show_card_chrome = show;
        self
    }

    /// 设置是否由标题栏原语自身绘制悬停/按压/拖拽背景底板与描边（托管容器由整行 `header_row` 统一绘制时应置 `false`）。
    #[must_use]
    pub const fn with_surface_bg(mut self, show: bool) -> Self {
        self.show_surface_bg = show;
        self
    }

    /// 设置无障碍集合位置（1-based 序号与总数）。
    #[must_use]
    pub const fn with_position_in_set(mut self, position: usize, total: usize) -> Self {
        self.position_in_set = Some((position, total));
        self
    }

    /// 设置基础绘制层序键。
    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    /// 判断当前标题栏是否允许启动重排（键盘或指针）。
    #[must_use]
    pub const fn can_reorder(&self) -> bool {
        self.allow_reorder && self.draggable
    }

}

/// 使用预先排版的标题字形发射固定形状的面板标题栏原语（2 个基础图元 + 标题字形 + 统一图标指令）。
#[must_use]
pub fn emit_panel_stack_header(
    node: u64,
    desc: &PanelStackHeaderWidget,
    rect: Rect,
    control: ControlState,
    title_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(2 + title_glyphs.len());
    let mut payloads = Vec::with_capacity(title_glyphs.len());
    let mut icons: Vec<IconDrawCommand> = Vec::with_capacity(2);

    let disabled = control.disabled;
    let hovered = !disabled && matches!(control.phase, PointerPhase::Hovered);
    let pressed = !disabled && (matches!(control.phase, PointerPhase::Pressed) || desc.dragging);

    // 1. 背景表面（圆角严格 4px，全走 Token；由外层整行 header_row 承载底板时置透明以保持 24 态图元数恒定）。
    let bg_token = if !desc.show_surface_bg {
        Token::NONE
    } else {
        match desc.variant {
            PanelStackVariant::Sidebar => {
                if disabled {
                    Token::NONE
                } else if pressed {
                    Token::PRESSED
                } else if hovered || control.selected {
                    Token::HOVER
                } else {
                    Token::NONE
                }
            }
            PanelStackVariant::Card => {
                if disabled {
                    if desc.show_card_chrome {
                        Token::CARD_BG
                    } else {
                        Token::NONE
                    }
                } else if pressed {
                    Token::CARD_BG_PRESSED
                } else if hovered || control.selected {
                    Token::CARD_BG_HOVER
                } else if desc.show_card_chrome {
                    Token::CARD_BG
                } else {
                    Token::NONE
                }
            }
        }
    };
    // 1. 单图元背景 + 描边（Sidebar 或托管内嵌 Card 静息时透明以保持 24 态图元数恒定且消除同位双图元暗缝）。
    let border_token = if !desc.show_surface_bg {
        Token::NONE
    } else {
        match desc.variant {
            PanelStackVariant::Sidebar => {
                if desc.dragging && !disabled {
                    Token::ACCENT
                } else {
                    Token::NONE
                }
            }
            PanelStackVariant::Card => {
                if desc.dragging && !disabled {
                    Token::ACCENT
                } else if !desc.show_card_chrome {
                    Token::NONE
                } else if hovered || pressed {
                    Token::CARD_BORDER_HOVER
                } else {
                    Token::CARD_BORDER
                }
            }
        }
    };
    primitives.push(outlined(
        rect,
        PANEL_STACK_CORNER_RADIUS,
        bg_token,
        border_token,
        1.0,
        0.0,
        desc.z,
    ));

    // 3. 底部 1px 分割线（Sidebar 模式使用 Token::DIVIDER；Card 模式或隐藏时透明以保持图元数恒定）。
    let divider_rect = Rect::new(
        rect.origin.x,
        (rect.max().y - 1.0).max(rect.origin.y),
        rect.width(),
        1.0,
    );
    let divider_token = if matches!(desc.variant, PanelStackVariant::Sidebar)
        && desc.show_bottom_divider
    {
        Token::DIVIDER
    } else {
        Token::NONE
    };
    let mut divider_prim = surface(divider_rect, 0.0, divider_token, desc.z + 1);
    if divider_token == Token::NONE {
        divider_prim.z_and_opacity =
            GpuPrimitiveInstance::pack_z_opacity(divider_prim.depth_u16(), 0.0);
    }
    primitives.push(divider_prim);

    // 4. 图标布局：可选左侧折叠 chevron（M2 StateMorph + Quarter90）+ 可选业务图标（M0）。
    let pad_x = desc.density.horizontal_padding();
    let header_h = rect.height();
    let chevron_active = desc
        .chevron_active_override
        .unwrap_or(hovered || pressed || desc.dragging);
    let leading_chevron_width = match desc.chevron_placement {
        ChevronPlacement::Leading => {
            let chevron_x = rect.origin.x + pad_x;
            let chevron_rect = Rect::new(
                chevron_x,
                rect.origin.y + (header_h - PANEL_STACK_CHEVRON_SIZE) * 0.5,
                PANEL_STACK_CHEVRON_SIZE,
                PANEL_STACK_CHEVRON_SIZE,
            );
            let chevron_ink = if disabled {
                Token::TEXT_DISABLED
            } else if chevron_active {
                Token::TEXT_PRIMARY
            } else {
                Token::TEXT_SECONDARY
            };
            let chevron_opacity = compute_chevron_opacity(
                desc.collapsible,
                desc.expanded,
                desc.chevron_visibility,
                chevron_active,
            );
            let chevron_override = if desc.collapsible {
                IconMotionOverride::Profile(IconMotionProfile::QuarterTurn {
                    direction: RotationDirection::Clockwise,
                })
            } else {
                IconMotionOverride::Disabled
            };
            let chevron_binding = icon_motion_state_morph(
                0,
                Some(node),
                if desc.expanded { 1.0 } else { 0.0 },
                disabled || !desc.collapsible,
                chevron_override,
            );
            icons.push(
                IconDrawCommand::centered(
                    IconSource::fluent(FluentIcon::ChevronRight),
                    chevron_rect,
                    PANEL_STACK_CHEVRON_SIZE,
                    IconRenderOptions::new(chevron_ink)
                        .with_opacity(chevron_opacity)
                        .with_disabled(disabled)
                        .with_z(desc.z + 2),
                )
                .with_motion_slot(chevron_binding),
            );
            PANEL_STACK_CHEVRON_SIZE + 6.0
        }
        ChevronPlacement::Trailing => 0.0,
    };

    // 标题栏不再渲染 6 点拖拽抓手图标（整行拖拽排序交互保留，操作提示改由右键菜单快捷键页脚承载）。

    // 可选前置业务图标（支持 T0 单色与 T1 主题双色，严格 M0）。
    // `ChevronPlacement::Trailing` 时从 `rect.origin.x + pad_x` 起绘，消除左侧折叠箭头占位缩进。
    if !matches!(desc.icon, WidgetIcon::None) {
        let icon_x = rect.origin.x + pad_x + leading_chevron_width;
        let icon_rect = Rect::new(
            icon_x,
            rect.origin.y + (header_h - PANEL_STACK_ICON_SIZE) * 0.5,
            PANEL_STACK_ICON_SIZE,
            PANEL_STACK_ICON_SIZE,
        );
        let icon_ink = if disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_PRIMARY
        };
        push_widget_icon_command_with_motion_and_opacity(
            &desc.icon,
            icon_rect,
            PANEL_STACK_ICON_SIZE,
            icon_ink,
            1.0,
            disabled,
            desc.z + 2,
            Some(icon_motion_disabled_m0(2, Some(node))),
            &mut icons,
        );
    }

    // 5. 标题文本字形。
    let title_ink = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    if !title_glyphs.is_empty() {
        glyphs(
            title_glyphs,
            title_ink,
            desc.z + 2,
            &mut primitives,
            &mut payloads,
        );
    }

    // 6. 焦点环、独立 FocusNode 与无障碍语义。
    let focus_visual = (control.focus_visible && !disabled)
        .then(|| FocusVisualSpec::standard(rect, PANEL_STACK_CORNER_RADIUS));

    let mut focus_node = FocusNode::new(FocusId::new(node)).with_enabled(!disabled);
    if desc.can_reorder() {
        focus_node = focus_node.with_shortcut_context(builtin_contexts::REORDERABLE_ITEM);
    }

    let mut actions = A11yActions::single(A11yAction::Focus);
    actions.insert(A11yAction::Click);
    if desc.collapsible {
        if desc.expanded {
            actions.insert(A11yAction::Collapse);
        } else {
            actions.insert(A11yAction::Expand);
        }
    }
    let mut a11y = A11yNode::new(Role::Button, desc.title.clone(), rect)
        .with_focusable(!disabled)
        .disabled(disabled)
        .expanded(desc.expanded)
        .with_actions(actions);
    if let Some((pos, total)) = desc.position_in_set {
        a11y = a11y.with_position_in_set(pos, total);
    }

    let cursor = if disabled {
        CursorKind::Default
    } else if desc.dragging {
        CursorKind::Grabbing
    } else {
        CursorKind::Pointer
    };

    let mut out = WidgetOutput {
        primitives,
        payloads,
        icons,
        hit: Some(HitRegion::ui(node, u32::from(desc.z), rect).with_cursor(cursor)),
        a11y: Some(a11y),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    };
    out.focus_emits.push(FocusEmit::Node(focus_node));
    out
}

impl UiWidget for PanelStackHeaderWidget {
    type State = PanelStackHeaderState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::LeafAction { activation: unbound_input::ActivationPolicy::Button };

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let pad_x = self.density.horizontal_padding();
        let font_size = self.density.title_font_size();
        let text_w = text_ctx.measure_line(&self.title, font_size, 600).x;
        let icon_w = if matches!(self.icon, WidgetIcon::None) {
            0.0
        } else {
            PANEL_STACK_ICON_SIZE + 6.0
        };
        let leading_chevron_w = match self.chevron_placement {
            ChevronPlacement::Leading => PANEL_STACK_CHEVRON_SIZE + 6.0,
            ChevronPlacement::Trailing => 0.0,
        };
        let total_w = pad_x * 2.0 + leading_chevron_w + icon_w + text_w;
        Vec2::new(total_w.max(96.0), self.density.header_height())
    }

    fn accepts_pointer_button(&self, button: PointerButton) -> bool {
        matches!(button, PointerButton::Left | PointerButton::Right)
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        match event {
            WidgetInputEvent::PointerDown { pos, button, .. } => match button {
                PointerButton::Left => {
                    state.pressed_origin = Some(*pos);
                    state.pressed_alt = ctx.modifiers.alt;
                    WidgetReduceOutcome::consumed()
                }
                PointerButton::Right => {
                    state.pending_action = Some(PanelStackHeaderAction::OpenContextMenu(*pos));
                    WidgetReduceOutcome::consumed()
                }
                _ => WidgetReduceOutcome::ignored(),
            },
            WidgetInputEvent::PointerUp { pos, button } => {
                if *button == PointerButton::Left && state.pressed_origin.take().is_some() {
                    let alt = state.pressed_alt;
                    state.pressed_alt = false;
                    if !rect.contains_point(*pos) || !self.collapsible {
                        return WidgetReduceOutcome::consumed();
                    }
                    state.pending_action = Some(if alt {
                        PanelStackHeaderAction::SoloOrInvert
                    } else {
                        PanelStackHeaderAction::Toggle
                    });
                    return WidgetReduceOutcome::with_intent(WidgetIntent::Expanded(
                        !self.expanded,
                    ));
                }
                WidgetReduceOutcome::ignored()
            }
            WidgetInputEvent::Command { id, phase } => {
                if !matches!(*phase, TriggerPhase::Press | TriggerPhase::PressRepeat) {
                    return WidgetReduceOutcome::ignored();
                }
                match id.as_str() {
                    builtin_commands::NAV_CONFIRM => {
                        if *phase != TriggerPhase::Press {
                            return WidgetReduceOutcome::ignored();
                        }
                        if !self.collapsible {
                            return WidgetReduceOutcome::consumed();
                        }
                        state.pending_action = Some(if ctx.modifiers.alt {
                            PanelStackHeaderAction::SoloOrInvert
                        } else {
                            PanelStackHeaderAction::Toggle
                        });
                        WidgetReduceOutcome::with_intent(WidgetIntent::Expanded(!self.expanded))
                    }
                    builtin_commands::NAV_CANCEL => {
                        if *phase != TriggerPhase::Press {
                            return WidgetReduceOutcome::ignored();
                        }
                        state.pressed_origin = None;
                        state.pressed_alt = false;
                        state.pending_action = Some(PanelStackHeaderAction::CancelDrag);
                        WidgetReduceOutcome::consumed()
                    }
                    builtin_commands::REORDER_MOVE_UP => {
                        if !self.can_reorder() {
                            return WidgetReduceOutcome::ignored();
                        }
                        state.pending_action =
                            Some(PanelStackHeaderAction::Reorder(ReorderMoveDirection::Up));
                        WidgetReduceOutcome::with_intent(WidgetIntent::Activate {
                            sub_key: ctx.active_sub_key.or(Some(ctx.host_key)),
                        })
                    }
                    builtin_commands::REORDER_MOVE_DOWN => {
                        if !self.can_reorder() {
                            return WidgetReduceOutcome::ignored();
                        }
                        state.pending_action =
                            Some(PanelStackHeaderAction::Reorder(ReorderMoveDirection::Down));
                        WidgetReduceOutcome::with_intent(WidgetIntent::Activate {
                            sub_key: ctx.active_sub_key.or(Some(ctx.host_key)),
                        })
                    }
                    builtin_commands::REORDER_MOVE_TOP => {
                        if !self.can_reorder() {
                            return WidgetReduceOutcome::ignored();
                        }
                        state.pending_action =
                            Some(PanelStackHeaderAction::Reorder(ReorderMoveDirection::Top));
                        WidgetReduceOutcome::with_intent(WidgetIntent::Activate {
                            sub_key: ctx.active_sub_key.or(Some(ctx.host_key)),
                        })
                    }
                    builtin_commands::REORDER_MOVE_BOTTOM => {
                        if !self.can_reorder() {
                            return WidgetReduceOutcome::ignored();
                        }
                        state.pending_action = Some(PanelStackHeaderAction::Reorder(
                            ReorderMoveDirection::Bottom,
                        ));
                        WidgetReduceOutcome::with_intent(WidgetIntent::Activate {
                            sub_key: ctx.active_sub_key.or(Some(ctx.host_key)),
                        })
                    }
                    _ => WidgetReduceOutcome::ignored(),
                }
            }
            // shortcut-gate: allow: 兼容直连键盘测试与 Alt+Enter/Space 独奏反转（主路径为 CommandId）
            WidgetInputEvent::KeyDown(chord) => {
                if chord.ctrl || chord.meta {
                    return WidgetReduceOutcome::ignored();
                }
                match chord.key {
                    KeyName::Named("Enter" | "Space") | KeyName::Char(' ') => {
                        if !self.collapsible {
                            return WidgetReduceOutcome::consumed();
                        }
                        let alt = chord.alt || ctx.modifiers.alt;
                        state.pending_action = Some(if alt {
                            PanelStackHeaderAction::SoloOrInvert
                        } else {
                            PanelStackHeaderAction::Toggle
                        });
                        WidgetReduceOutcome::with_intent(WidgetIntent::Expanded(!self.expanded))
                    }
                    KeyName::Named("Escape") => {
                        state.pressed_origin = None;
                        state.pressed_alt = false;
                        state.pending_action = Some(PanelStackHeaderAction::CancelDrag);
                        WidgetReduceOutcome::consumed()
                    }
                    _ => WidgetReduceOutcome::ignored(),
                }
            }
            _ => WidgetReduceOutcome::ignored(),
        }
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let pad_x = self.density.horizontal_padding();
        let icon_offset = if matches!(self.icon, WidgetIcon::None) {
            0.0
        } else {
            PANEL_STACK_ICON_SIZE + 6.0
        };
        let leading_chevron_offset = match self.chevron_placement {
            ChevronPlacement::Leading => PANEL_STACK_CHEVRON_SIZE + 6.0,
            ChevronPlacement::Trailing => 0.0,
        };
        let text_left = rect.origin.x + pad_x + leading_chevron_offset + icon_offset;
        let text_right = (rect.max().x - pad_x).max(text_left);
        let text_rect = Rect::new(
            text_left,
            rect.origin.y,
            (text_right - text_left).max(0.0),
            rect.height(),
        );
        let title_glyphs = text_ctx.shape_line_ellipsized(
            &self.title,
            text_rect,
            self.density.title_font_size(),
            600,
            AlignX::Left,
            AlignY::Middle,
        );
        emit_panel_stack_header(node, self, rect, control, &title_glyphs)
    }
}

/// 根据折叠状态、显隐策略与整行活跃态统一计算折叠箭头不透明度。
#[must_use]
pub const fn compute_chevron_opacity(
    collapsible: bool,
    expanded: bool,
    visibility: ChevronVisibility,
    active: bool,
) -> f32 {
    if !collapsible {
        0.0
    } else {
        match visibility {
            ChevronVisibility::Always => 1.0,
            ChevronVisibility::OnHoverWhenExpanded => {
                if !expanded || active {
                    1.0
                } else {
                    0.0
                }
            }
            ChevronVisibility::OnHover => {
                if active {
                    1.0
                } else {
                    0.0
                }
            }
        }
    }
}

/// 尾随折叠箭头原子原语（供 [`ChevronPlacement::Trailing`] 在 `header_trailing` 之后渲染）。
///
/// 复用 [`PanelStackHeaderState`] 以共享 `Toggle`、`Alt+Click` 独奏反转与右键菜单语义；
/// 声明 `FocusContract::Decorative` 以避免与同行的 `header_main` 重复占用 Tab 焦点停靠位。
#[derive(Clone, Debug, PartialEq)]
pub struct PanelStackTrailingChevronWidget {
    /// 对应面板标题（用于无障碍按钮标签）。
    pub title: String,
    /// 是否处于展开态。
    pub expanded: bool,
    /// 是否允许折叠。
    pub collapsible: bool,
    /// 整行活跃态（由外层 `header_row` 的 `row_active` 统一驱动，消除跨槽位闪烁）。
    pub active: bool,
    /// 折叠箭头显隐策略。
    pub chevron_visibility: ChevronVisibility,
    /// 绘制层序键。
    pub z: u16,
}

impl PanelStackTrailingChevronWidget {
    /// 构造默认配置下的尾随折叠箭头原语。
    #[must_use]
    pub fn new(title: impl Into<String>, expanded: bool) -> Self {
        Self {
            title: title.into(),
            expanded,
            collapsible: true,
            active: false,
            chevron_visibility: ChevronVisibility::Always,
            z: 602,
        }
    }

    /// 设置是否允许折叠。
    #[must_use]
    pub const fn with_collapsible(mut self, collapsible: bool) -> Self {
        self.collapsible = collapsible;
        self
    }

    /// 设置由外层 `header_row` 驱动的整行活跃态。
    #[must_use]
    pub const fn with_active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// 设置折叠箭头显隐策略。
    #[must_use]
    pub const fn with_chevron_visibility(mut self, visibility: ChevronVisibility) -> Self {
        self.chevron_visibility = visibility;
        self
    }

    /// 设置绘制层序键。
    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }
}

/// 发射尾随折叠箭头原语输出（单图标 + 命中区 + 非聚焦无障碍按钮语义）。
#[must_use]
pub fn emit_panel_stack_trailing_chevron(
    node: u64,
    desc: &PanelStackTrailingChevronWidget,
    rect: Rect,
    control: ControlState,
) -> WidgetOutput {
    let disabled = control.disabled;
    let hovered = !disabled && matches!(control.phase, PointerPhase::Hovered);
    let pressed = !disabled && matches!(control.phase, PointerPhase::Pressed);
    let active = desc.active || hovered || pressed;
    let chevron_ink = if disabled {
        Token::TEXT_DISABLED
    } else if active {
        Token::TEXT_PRIMARY
    } else {
        Token::TEXT_SECONDARY
    };
    let chevron_opacity = compute_chevron_opacity(
        desc.collapsible,
        desc.expanded,
        desc.chevron_visibility,
        active,
    );
    let chevron_override = if desc.collapsible {
        IconMotionOverride::Profile(IconMotionProfile::QuarterTurn {
            direction: RotationDirection::Clockwise,
        })
    } else {
        IconMotionOverride::Disabled
    };
    let chevron_binding = icon_motion_state_morph(
        0,
        Some(node),
        if desc.expanded { 1.0 } else { 0.0 },
        disabled || !desc.collapsible,
        chevron_override,
    );
    let icons = vec![
        IconDrawCommand::centered(
            IconSource::fluent(FluentIcon::ChevronRight),
            rect,
            PANEL_STACK_CHEVRON_SIZE,
            IconRenderOptions::new(chevron_ink)
                .with_opacity(chevron_opacity)
                .with_disabled(disabled)
                .with_z(desc.z),
        )
        .with_motion_slot(chevron_binding),
    ];

    let mut actions = A11yActions::single(A11yAction::Click);
    if desc.collapsible {
        if desc.expanded {
            actions.insert(A11yAction::Collapse);
        } else {
            actions.insert(A11yAction::Expand);
        }
    }
    let a11y = A11yNode::new(Role::Button, desc.title.clone(), rect)
        .with_focusable(false)
        .disabled(disabled)
        .expanded(desc.expanded)
        .with_actions(actions);

    let cursor = if disabled || !desc.collapsible {
        CursorKind::Default
    } else {
        CursorKind::Pointer
    };

    WidgetOutput {
        icons,
        hit: Some(HitRegion::ui(node, u32::from(desc.z), rect).with_cursor(cursor)),
        a11y: Some(a11y),
        focusable: false,
        ..Default::default()
    }
}

impl UiWidget for PanelStackTrailingChevronWidget {
    type State = PanelStackHeaderState;

    // 焦点由同行 `header_main` 统一承载，尾随箭头仅提供指针点击与非聚焦无障碍标签，避免重复 Tab 停靠。
    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::Decorative;

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(PANEL_STACK_CHEVRON_SIZE, PANEL_STACK_CHEVRON_SIZE)
    }

    fn accepts_pointer_button(&self, button: PointerButton) -> bool {
        matches!(button, PointerButton::Left | PointerButton::Right)
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        match event {
            WidgetInputEvent::PointerDown { pos, button, .. } => match button {
                PointerButton::Left => {
                    state.pressed_origin = Some(*pos);
                    state.pressed_alt = ctx.modifiers.alt;
                    WidgetReduceOutcome::consumed()
                }
                PointerButton::Right => {
                    state.pending_action = Some(PanelStackHeaderAction::OpenContextMenu(*pos));
                    WidgetReduceOutcome::consumed()
                }
                _ => WidgetReduceOutcome::ignored(),
            },
            WidgetInputEvent::PointerUp { pos, button } => {
                if *button == PointerButton::Left && state.pressed_origin.take().is_some() {
                    let alt = state.pressed_alt;
                    state.pressed_alt = false;
                    if !rect.contains_point(*pos) || !self.collapsible {
                        return WidgetReduceOutcome::consumed();
                    }
                    state.pending_action = Some(if alt {
                        PanelStackHeaderAction::SoloOrInvert
                    } else {
                        PanelStackHeaderAction::Toggle
                    });
                    return WidgetReduceOutcome::with_intent(WidgetIntent::Expanded(
                        !self.expanded,
                    ));
                }
                WidgetReduceOutcome::ignored()
            }
            _ => WidgetReduceOutcome::ignored(),
        }
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        emit_panel_stack_trailing_chevron(node, self, rect, control)
    }
}

/// 解析重排命令 ID 为 [`ReorderMoveDirection`]。
#[must_use]
pub fn parse_panel_reorder_command(id: &str) -> Option<ReorderMoveDirection> {
    match id {
        builtin_commands::REORDER_MOVE_UP => Some(ReorderMoveDirection::Up),
        builtin_commands::REORDER_MOVE_DOWN => Some(ReorderMoveDirection::Down),
        builtin_commands::REORDER_MOVE_TOP => Some(ReorderMoveDirection::Top),
        builtin_commands::REORDER_MOVE_BOTTOM => Some(ReorderMoveDirection::Bottom),
        _ => None,
    }
}

/// 面板栈拖拽阶段快照查询辅助（供外层容器决定是否独占指针捕获）。
#[must_use]
pub const fn is_panel_stack_dragging(state: &PanelStackState) -> bool {
    matches!(state.drag.phase(), DragPhase::Dragging)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reorder::REORDER_DRAG_THRESHOLD_DP;
    use unbound_input::{CommandId, KeyChord};

    fn sample_items() -> Vec<PanelStackItem> {
        vec![
            PanelStackItem::new("outline", "Outline").with_sizing(PanelSizing::flex()),
            PanelStackItem::new("properties", "Properties"),
            PanelStackItem::new("layers", "Layers").with_default_expanded(false),
        ]
    }

    #[test]
    fn regular_toggle_and_anchored_panel_exclusion() {
        let mut items = sample_items();
        items.push(
            PanelStackItem::new("pinned", "Pinned Summary")
                .with_collapsible(false)
                .with_draggable(false),
        );
        let mut state = PanelStackState::new();
        state.sync_items(&items);
        assert!(!state.is_dirty());
        assert_eq!(state.revision(), 0);
        assert!(state.is_expanded(&items[0]));
        assert!(state.is_expanded(&items[1]));
        assert!(!state.is_expanded(&items[2]));
        assert!(state.is_expanded(&items[3]));

        // 锚定面板不可折叠
        assert!(!state.toggle_panel("pinned", &items));
        assert!(state.is_expanded(&items[3]));
        assert!(!state.is_dirty());

        // 常规切换
        assert!(state.toggle_panel("outline", &items));
        assert!(!state.is_expanded(&items[0]));
        assert!(state.is_dirty());
        assert_eq!(state.revision(), 1);
    }

    #[test]
    fn alt_click_solo_and_strict_invert_with_anchored_panel() {
        let mut items = sample_items();
        items.push(PanelStackItem::new("pinned", "Pinned").with_collapsible(false));
        let mut state = PanelStackState::new();
        state.sync_items(&items);

        // 初始 outline + properties 展开，Alt+Click outline -> Solo outline
        assert!(state.solo_or_invert_toggle("outline", &items));
        assert!(state.is_expanded(&items[0]));
        assert!(!state.is_expanded(&items[1]));
        assert!(!state.is_expanded(&items[2]));
        assert!(state.is_expanded(&items[3])); // 锚定面板始终展开

        // 再次 Alt+Click 唯一展开的 outline -> 严格反转：outline 折叠，properties + layers 展开
        assert!(state.solo_or_invert_toggle("outline", &items));
        assert!(!state.is_expanded(&items[0]));
        assert!(state.is_expanded(&items[1]));
        assert!(state.is_expanded(&items[2]));
        assert!(state.is_expanded(&items[3]));
    }

    #[test]
    fn alt_click_single_collapsible_degenerates_to_regular_toggle() {
        let items = vec![
            PanelStackItem::new("only", "Only Collapsible"),
            PanelStackItem::new("pinned", "Pinned").with_collapsible(false),
        ];
        let mut state = PanelStackState::new();
        state.sync_items(&items);

        assert!(state.solo_or_invert_toggle("only", &items));
        assert!(!state.is_expanded(&items[0]));
        assert!(state.solo_or_invert_toggle("only", &items));
        assert!(state.is_expanded(&items[0]));
    }

    #[test]
    fn exclusive_mode_bidirectional_coupling() {
        let items = sample_items();
        let mut state = PanelStackState::new();
        state.sync_items(&items);

        // 开启 exclusive_mode 时优先保留目标面板 properties（已展开），折叠 outline
        assert!(state.set_exclusive_mode(true, Some("properties"), &items));
        assert!(state.exclusive_mode);
        assert!(!state.is_expanded(&items[0]));
        assert!(state.is_expanded(&items[1]));
        assert!(!state.is_expanded(&items[2]));

        // exclusive_mode 下 Alt+Click 唯一展开的 properties -> 严格反转展开 2 个其余面板，自动关闭 exclusive_mode
        assert!(state.solo_or_invert_toggle("properties", &items));
        assert!(!state.exclusive_mode);
        assert!(state.is_expanded(&items[0]));
        assert!(!state.is_expanded(&items[1]));
        assert!(state.is_expanded(&items[2]));

        // 重新开启 exclusive_mode，再执行 Expand All -> 自动关闭 exclusive_mode
        assert!(state.set_exclusive_mode(true, Some("layers"), &items));
        assert!(state.exclusive_mode);
        assert!(state.expand_all(&items));
        assert!(!state.exclusive_mode);
        assert!(state.is_expanded(&items[0]));
        assert!(state.is_expanded(&items[1]));
        assert!(state.is_expanded(&items[2]));
    }

    #[test]
    fn drag_threshold_prevents_accidental_alt_click_and_esc_cancels_cleanly() {
        let items = sample_items();
        let mut state = PanelStackState::new();
        state.sync_items(&items);
        let rects = vec![
            ("outline".to_owned(), Rect::new(0.0, 0.0, 240.0, 100.0)),
            ("properties".to_owned(), Rect::new(0.0, 100.0, 240.0, 100.0)),
            ("layers".to_owned(), Rect::new(0.0, 200.0, 240.0, 100.0)),
        ];

        // 1. 按住 Alt 拖动超过 4.0dp -> 仅执行拖拽排序，松手绝不触发 Alt+Click
        let alt_mods = PointerModifiers {
            alt: true,
            ..PointerModifiers::NONE
        };
        assert!(state.begin_header_press("outline", Vec2::new(10.0, 10.0), alt_mods, true, &items));
        assert_eq!(
            state.update_header_drag(Vec2::new(10.0, 10.0 + REORDER_DRAG_THRESHOLD_DP + 2.0), &rects),
            DragUpdate::StartedDragging
        );
        // Preview 期间绝不置脏标
        assert!(!state.is_dirty());
        assert_eq!(state.revision(), 0);

        // 拖至 layers 下半区（After）
        let _ = state.update_header_drag(Vec2::new(10.0, 280.0), &rects);
        let outcome = state.finish_header_pointer_up(&items);
        assert_eq!(
            outcome,
            PanelStackPointerOutcome::Dropped {
                source_id: "outline".to_owned(),
                reordered: true,
            }
        );
        // 顺序更新且展开态未被 Alt+Click 改动
        assert_eq!(state.ordered_ids(&items), vec!["properties", "layers", "outline"]);
        assert!(state.is_expanded(&items[0]));
        assert!(state.is_expanded(&items[1]));
        assert!(!state.is_expanded(&items[2]));
        assert!(state.is_dirty());
        let rev_after_drop = state.revision();
        state.clear_dirty();

        // 2. Esc 取消拖拽：零脏标、不递增 revision、顺序不变
        assert!(state.begin_header_press(
            "layers",
            Vec2::new(10.0, 120.0),
            PointerModifiers::NONE,
            true,
            &items,
        ));
        let _ = state.update_header_drag(Vec2::new(10.0, 10.0), &rects);
        assert!(is_panel_stack_dragging(&state));
        assert!(state.cancel_drag());
        assert!(!is_panel_stack_dragging(&state));
        assert!(!state.is_dirty());
        assert_eq!(state.revision(), rev_after_drop);
        assert_eq!(state.ordered_ids(&items), vec!["properties", "layers", "outline"]);
    }

    #[test]
    fn reduced_motion_snaps_immediately_and_sleeps_at_zero_fps() {
        let items = sample_items();
        let mut state = PanelStackState::new();
        state.sync_items(&items);
        state.toggle_panel("outline", &items);

        let reduced = MotionPolicy::reduced();
        let tick = state.tick_with_policy(0.016, reduced, &items);
        assert!(!tick.keep_animating);
        assert_eq!(state.progress(&items[0]), 0.0);
        assert!(!state.should_build_body(&items[0]));

        let idle_tick = state.tick_with_policy(0.016, reduced, &items);
        assert_eq!(idle_tick, WidgetTickOutcome::IDLE);
    }

    #[test]
    fn header_widget_handles_commands_alt_enter_and_context_menu() {
        let header = PanelStackHeaderWidget::new("outline", "Outline", true);
        let mut h_state = PanelStackHeaderState::default();
        let rect = Rect::new(0.0, 0.0, 240.0, 32.0);
        let ctx = WidgetReduceCtx::new(42);

        // REORDER_MOVE_DOWN 命令
        let cmd = WidgetInputEvent::Command {
            id: CommandId::new(builtin_commands::REORDER_MOVE_DOWN),
            phase: TriggerPhase::Press,
        };
        let out = header.reduce(&mut h_state, rect, &cmd, &ctx);
        assert!(out.is_consumed());
        assert_eq!(
            h_state.take_action(),
            Some(PanelStackHeaderAction::Reorder(ReorderMoveDirection::Down))
        );

        // Alt + Enter -> SoloOrInvert
        let alt_enter = WidgetInputEvent::KeyDown(KeyChord {
            key: KeyName::Named("Enter"),
            ctrl: false,
            shift: false,
            alt: true,
            meta: false,
        });
        let out = header.reduce(&mut h_state, rect, &alt_enter, &ctx);
        assert!(out.is_consumed());
        assert_eq!(h_state.take_action(), Some(PanelStackHeaderAction::SoloOrInvert));

        // 右键按下 -> OpenContextMenu
        let right_down = WidgetInputEvent::PointerDown {
            pos: Vec2::new(20.0, 12.0),
            button: PointerButton::Right,
            click_count: 1,
            shift: false,
        };
        let out = header.reduce(&mut h_state, rect, &right_down, &ctx);
        assert!(out.is_consumed());
        assert_eq!(
            h_state.take_action(),
            Some(PanelStackHeaderAction::OpenContextMenu(Vec2::new(20.0, 12.0)))
        );
    }

    #[test]
    fn drag_clamps_above_first_and_below_last_panel_bounds() {
        let items = sample_items();
        let mut state = PanelStackState::new();
        let rects = vec![
            ("outline".to_owned(), Rect::new(0.0, 40.0, 240.0, 80.0)),
            ("properties".to_owned(), Rect::new(0.0, 120.0, 240.0, 80.0)),
            ("layers".to_owned(), Rect::new(0.0, 200.0, 240.0, 80.0)),
        ];

        // 拖出末尾面板下方（如底部 24dp 自动滚动热区或空白区）-> 钳制至末尾非源面板 After。
        assert!(state.begin_header_press_at(
            "outline",
            Vec2::new(10.0, 50.0),
            PointerModifiers::default(),
            true,
            &items,
            100,
        ));
        let _ = state.update_header_drag_at(Vec2::new(10.0, 360.0), &rects, 150);
        let drop_bottom = state
            .drag
            .drop_target()
            .expect("pointer below last panel should clamp to last panel After");
        assert_eq!(drop_bottom.target_id, "layers");
        assert_eq!(drop_bottom.placement, DropPlacement::After);
        assert_eq!(
            state.finish_header_pointer_up_at(&items, 420),
            PanelStackPointerOutcome::Dropped {
                source_id: "outline".to_owned(),
                reordered: true,
            }
        );
        assert_eq!(
            state.ordered_ids(&items),
            vec!["properties", "layers", "outline"]
        );

        // 拖出首个面板上方 -> 钳制至首个非源面板 Before。
        let rects_after = vec![
            ("properties".to_owned(), Rect::new(0.0, 40.0, 240.0, 80.0)),
            ("layers".to_owned(), Rect::new(0.0, 120.0, 240.0, 80.0)),
            ("outline".to_owned(), Rect::new(0.0, 200.0, 240.0, 80.0)),
        ];
        assert!(state.begin_header_press_at(
            "outline",
            Vec2::new(10.0, 210.0),
            PointerModifiers::default(),
            true,
            &items,
            500,
        ));
        let _ = state.update_header_drag_at(Vec2::new(10.0, 5.0), &rects_after, 550);
        let drop_top = state
            .drag
            .drop_target()
            .expect("pointer above first panel should clamp to first panel Before");
        assert_eq!(drop_top.target_id, "properties");
        assert_eq!(drop_top.placement, DropPlacement::Before);
        assert_eq!(
            state.finish_header_pointer_up_at(&items, 820),
            PanelStackPointerOutcome::Dropped {
                source_id: "outline".to_owned(),
                reordered: true,
            }
        );
        assert_eq!(
            state.ordered_ids(&items),
            vec!["outline", "properties", "layers"]
        );
    }

    #[test]
    fn drag_guard_real_timestamps_reject_sub_intent_jitter_and_commit_after_dwell() {
        let items = sample_items();
        let mut state = PanelStackState::new();
        let rects = vec![
            ("outline".to_owned(), Rect::new(0.0, 0.0, 240.0, 80.0)),
            ("properties".to_owned(), Rect::new(0.0, 80.0, 240.0, 80.0)),
            ("layers".to_owned(), Rect::new(0.0, 160.0, 240.0, 80.0)),
        ];

        // 瞬时抖动（仅经过 10ms，远低于 reorder_min_intent_ms）松手不得提交重排。
        assert!(state.begin_header_press_at(
            "outline",
            Vec2::new(10.0, 10.0),
            PointerModifiers::default(),
            true,
            &items,
            1_000,
        ));
        let _ = state.update_header_drag_at(Vec2::new(10.0, 220.0), &rects, 1_005);
        assert_eq!(
            state.finish_header_pointer_up_at(&items, 1_010),
            PanelStackPointerOutcome::Dropped {
                source_id: "outline".to_owned(),
                reordered: false,
            }
        );
        assert_eq!(
            state.ordered_ids(&items),
            vec!["outline", "properties", "layers"]
        );
        assert!(!state.is_dirty());
    }

    #[test]
    fn panel_stack_context_menu_footer_respects_allow_reorder_and_parses_keycaps() {
        use unbound_input::{KeyCapTokenIr, MouseButton};

        let labels = PanelStackLabels::default();
        let ctx_reorder = PanelStackMenuContext {
            target_panel_id: "outline".to_owned(),
            is_expanded: true,
            exclusive_mode: false,
            has_custom_order: false,
            allow_reorder: true,
        };
        let footer_full = build_panel_stack_context_menu_footer(&ctx_reorder, &labels);
        assert!(footer_full.is_active());
        assert_eq!(
            footer_full.shortcut_popover_title.as_deref(),
            Some(labels.shortcut_popover_title.as_str())
        );
        assert_eq!(
            footer_full.effective_shortcut_popover_description(),
            Some(labels.shortcut_popover_description.as_str())
        );
        assert_eq!(
            footer_full.shortcut_trigger_accessible_name.as_deref(),
            Some(labels.shortcut_trigger_accessible_name.as_str())
        );
        assert_eq!(footer_full.shortcuts.len(), 4);

        // 1. "Alt+Left Click" 必须解析出鼠标左键矢量微图元（禁止回退纯文本键帽）。
        let solo_spec = footer_full.shortcuts[0]
            .display_spec()
            .expect("Alt+Left Click spec");
        assert_eq!(solo_spec.branches.len(), 1);
        assert_eq!(solo_spec.branches[0].steps.len(), 1);
        assert_eq!(
            solo_spec.branches[0].steps[0].tokens,
            vec![
                KeyCapTokenIr::Keyboard("Alt".to_owned()),
                KeyCapTokenIr::Mouse {
                    button: MouseButton::Left,
                    action_label: None,
                },
            ]
        );

        // 2. "Enter / Space" 必须解析为两条独立键盘分支。
        let toggle_spec = footer_full.shortcuts[1]
            .display_spec()
            .expect("Enter / Space spec");
        assert_eq!(toggle_spec.branches.len(), 2);
        assert_eq!(
            toggle_spec.branches[0].steps[0].tokens,
            vec![KeyCapTokenIr::Keyboard("Enter".to_owned())]
        );
        assert_eq!(
            toggle_spec.branches[1].steps[0].tokens,
            vec![KeyCapTokenIr::Keyboard("Space".to_owned())]
        );

        // 3. "mouse-left:Drag" 必须解析为带 Drag 动作标签的鼠标左键矢量微图元。
        assert_eq!(footer_full.shortcuts[2].label, labels.shortcut_drag_reorder);
        let drag_spec = footer_full.shortcuts[2]
            .display_spec()
            .expect("mouse-left:Drag spec");
        assert_eq!(drag_spec.branches.len(), 1);
        assert_eq!(drag_spec.branches[0].steps.len(), 1);
        assert_eq!(
            drag_spec.branches[0].steps[0].tokens,
            vec![KeyCapTokenIr::Mouse {
                button: MouseButton::Left,
                action_label: Some("Drag".to_owned()),
            }]
        );

        // 4. "Alt+Up / Alt+Down" 必须解析为两条含方向键的组合分支。
        let reorder_spec = footer_full.shortcuts[3]
            .display_spec()
            .expect("Alt+Up / Alt+Down spec");
        assert_eq!(reorder_spec.branches.len(), 2);
        assert_eq!(
            reorder_spec.branches[0].steps[0].tokens,
            vec![
                KeyCapTokenIr::Keyboard("Alt".to_owned()),
                KeyCapTokenIr::Keyboard("ArrowUp".to_owned()),
            ]
        );
        assert_eq!(
            reorder_spec.branches[1].steps[0].tokens,
            vec![
                KeyCapTokenIr::Keyboard("Alt".to_owned()),
                KeyCapTokenIr::Keyboard("ArrowDown".to_owned()),
            ]
        );

        // allow_reorder == false 时自动隐藏排序快捷键，仅保留前 2 条。
        let ctx_fixed = PanelStackMenuContext {
            allow_reorder: false,
            ..ctx_reorder
        };
        let footer_fixed = build_panel_stack_context_menu_footer(&ctx_fixed, &labels);
        assert_eq!(footer_fixed.shortcuts.len(), 2);

        // 透传至 ShortcutHintPopoverDesc 后保持本地化无障碍名称。
        let pop_desc = footer_full.to_shortcut_popover_desc(
            Rect::new(200.0, 200.0, 28.0, 28.0),
            Rect::new(0.0, 0.0, 800.0, 600.0),
        );
        assert_eq!(pop_desc.accessible_name, labels.shortcut_trigger_accessible_name);
    }

    #[test]
    fn flex_weights_sanitize_resize_and_reset() {
        let mut raw = BTreeMap::new();
        raw.insert("good".to_owned(), 2.5);
        raw.insert("zero".to_owned(), 0.0);
        raw.insert("neg".to_owned(), -1.5);
        raw.insert("nan".to_owned(), f32::NAN);
        raw.insert("inf".to_owned(), f32::INFINITY);

        let mut state = PanelStackState::from_persisted_with_weights(
            LinearOrderOverlay::new(),
            BTreeMap::new(),
            false,
            &raw,
        );
        assert!(!state.is_dirty());
        assert_eq!(state.flex_weights.len(), 1);
        assert_eq!(state.effective_flex_weight("good", 1.0), 2.5);
        assert_eq!(state.effective_flex_weight("zero", 1.25), 1.25);
        assert_eq!(state.effective_flex_weight("neg", 1.5), 1.5);

        // 非正/非有限写入被忽略且不置脏标。
        assert!(!state.set_flex_weight("bad", 0.0));
        assert!(!state.set_flex_weight("bad", f32::NAN));
        assert!(!state.is_dirty());

        // 零和高度转移 + 保持权重总和不变（1.0 + 2.0 = 3.0）。
        let changed = state.resize_flex_pair("a", "b", 100.0, 200.0, 72.0, 120.0, 50.0, 1.0, 2.0);
        assert!(changed);
        assert!(state.is_dirty());
        let wa = state.effective_flex_weight("a", 1.0);
        let wb = state.effective_flex_weight("b", 2.0);
        assert!((wa - 1.5).abs() < 1e-4, "expected wa=1.5, got {wa}");
        assert!((wb - 1.5).abs() < 1e-4, "expected wb=1.5, got {wb}");
        assert!(((wa + wb) - 3.0).abs() < 1e-4);

        // min_height 钳制：尝试把 b 压到低于 120 -> a 最多到 180，b 停在 120。
        state.clear_dirty();
        let clamped = state.resize_flex_pair("a", "b", 100.0, 200.0, 72.0, 120.0, 150.0, 1.0, 2.0);
        assert!(clamped);
        let wa_c = state.effective_flex_weight("a", 1.0);
        let wb_c = state.effective_flex_weight("b", 2.0);
        assert!((wa_c - 1.8).abs() < 1e-4, "expected wa=1.8, got {wa_c}");
        assert!((wb_c - 1.2).abs() < 1e-4, "expected wb=1.2, got {wb_c}");

        // 双击重置相邻面板对恢复配置默认值。
        state.clear_dirty();
        assert!(state.reset_flex_weight_pair("a", "b"));
        assert!(state.is_dirty());
        assert_eq!(state.effective_flex_weight("a", 1.0), 1.0);
        assert_eq!(state.effective_flex_weight("b", 2.0), 2.0);
    }
}
