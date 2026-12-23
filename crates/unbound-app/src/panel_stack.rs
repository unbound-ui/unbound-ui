//! 声明式托管垂直可折叠、可排序面板栈容器与混合高度布局（ADR-0141）。
//!
//! 本模块提供 `PanelStack` 的双层架构上层（应用组合层）：
//! - 确定性节点键派生（基于稳定语义 `panel_id: &str`，绝不依赖数组下标）；
//! - [`PanelStackConfig`] 与 [`PanelStackBuilder`]：强制显式声明 [`UiStateScope`] 与
//!   [`ScrollPersistence`]，支持每项注入可选 `header_trailing` 与任意 `body` 子视图；
//! - [`compute_panel_stack_layout`]：纯函数混合高度分配器，精确求解
//!   [`PanelSizing::Intrinsic`] 与 [`PanelSizing::Flex`] 混排、折叠动画裁切（进度 `< 0.01`
//!   跳过构建 `body`）与外层滚动兜底；
//! - [`PanelStackRuntimeState`]：由 [`WidgetStateStore`] 托管，联动 [`ContextMenuService`]、
//!   [`PanelStackStore`] 强类型持久化、[`OverlayManager`] 顶层拖拽浮层与 3 条拖拽隔离边界。

#![forbid(unsafe_op_in_unsafe_fn)]

use std::fmt;
use std::sync::{Arc, Mutex};

use rustc_hash::FxHashMap;
use unbound_math::{Rect, Vec2};
use unbound_widgets::reorder::DropPlacement;
use unbound_widgets::{
    ChevronPlacement, ChevronVisibility, ContextMenuService, DragHandleVisibility,
    HeaderTrailingVisibility, MenuItem, PANEL_STACK_DEFAULT_FLEX_WEIGHT, PanelSizing,
    PanelStackDensity, PanelStackItem, PanelStackLabels, PanelStackMenuContext, PanelStackState,
    PanelStackVariant, REORDER_GHOST_BAR_HEIGHT, REORDER_INSERTION_LINE_HEIGHT, ScrollPersistence,
    stable_reorder_item_id,
};

use crate::persistence::PersistedPanelStackState;
use crate::ui_state_scope::{PanelStackStore, UiStateScope};
use crate::{ViewBuilder, mix_key};

/// 边缘自动滚动触发热区宽度（24dp，ADR-0141）。
pub const PANEL_STACK_EDGE_AUTOSCROLL_MARGIN_DP: f32 = 24.0;

/// `Sidebar` 变体关闭分割线（`show_dividers = false`）时面板之间的垂直呼吸间距（逻辑像素）。
pub const PANEL_STACK_SIDEBAR_GAP: f32 = 4.0;

/// `PanelStack` 垂直拖拽分割条的局部绘制层级。
///
/// 严格高于 `PanelStackHeaderWidget(600)`、`TreeView(450/451)`、`ScrollView` 视口（`80..=480`）
/// 以及常见流式正文控件（如 `Button(703)`、`ComboBox(740)`、`DatePicker(742)`），
/// 同时低于 `ZResolver::PORTAL_BASE(1_000)`；由 `apply_z_base_with_depth` 单次叠加 `z_base`。
pub(crate) const PANEL_STACK_SPLITTER_Z: u16 = 800;

/// `PanelStack` 垂直拖拽分割条的局部命中层级（确保 `8px` 热区在上下重叠带稳定优先于标题栏与正文控件）。
pub(crate) const PANEL_STACK_SPLITTER_HIT_Z: u32 = 801;

const MASK_SCROLL: u64 = 0x5053_5F53_4352_0001;
const MASK_ITEM: u64 = 0x5053_5F49_5445_0002;
const MASK_HEADER_ROW: u64 = 0x5053_5F48_524F_0003;
const MASK_HEADER_MAIN: u64 = 0x5053_5F48_4D41_0004;
const MASK_HEADER_TRAILING: u64 = 0x5053_5F48_5452_0005;
const MASK_BODY_SLOT: u64 = 0x5053_5F42_534C_0006;
const MASK_BODY_INNER: u64 = 0x5053_5F42_494E_0007;
const MASK_CONTEXT_MENU: u64 = 0x5053_5F43_4D4E_0008;
const MASK_INSERTION_LINE: u64 = 0x5053_5F49_4E53_0009;
const MASK_GHOST_OVERLAY: u64 = 0x5053_5F47_4853_000A;
const MASK_LIVE_REGION: u64 = 0x5053_5F4C_4956_000B;
const MASK_SPLITTER: u64 = 0x5053_5F53_504C_000C;
const MASK_HEADER_CHEVRON: u64 = 0x5053_5F48_4348_000D;

/// 派生相邻展开弹性面板之间垂直拖拽分割条的确定性节点键。
#[must_use]
pub fn panel_stack_splitter_key(stack_key: u64, upper_id: &str, lower_id: &str) -> u64 {
    let pair = mix_key(
        stable_reorder_item_id(upper_id),
        stable_reorder_item_id(lower_id),
    );
    mix_key(mix_key(stack_key, MASK_SPLITTER), pair)
}

/// 由 `SplitterBar` 回调收集、等待在下一帧构建前结算的面板栈调高操作。
#[derive(Clone, Debug)]
pub enum PanelStackResizeOp {
    /// 开始拖拽分割条（记录起始指针 Y 坐标）。
    DragStart {
        upper_id: String,
        lower_id: String,
        pointer_y: f32,
    },
    /// 拖拽移动分割条（实时更新相邻两面板权重）。
    DragMove {
        upper_id: String,
        lower_id: String,
        pointer_y: f32,
    },
    /// 结束拖拽分割条。
    DragEnd {
        upper_id: String,
        lower_id: String,
        pointer_y: f32,
    },
    /// 双击分割条将相邻面板对权重重置为配置默认值。
    ResetPair { upper_id: String, lower_id: String },
    /// 键盘无障碍微调分割条（正值向下增高上方面板，负值向上）。
    Nudge {
        upper_id: String,
        lower_id: String,
        delta_y: f32,
    },
}

/// 活跃分割条拖拽的基准快照（保证连续拖拽过程无累积浮点漂移）。
#[derive(Clone, Debug)]
pub struct PanelStackResizeDrag {
    pub upper_id: String,
    pub lower_id: String,
    pub start_pointer_y: f32,
    pub start_upper_height: f32,
    pub start_lower_height: f32,
    pub upper_min: f32,
    pub lower_min: f32,
    pub default_upper_weight: f32,
    pub default_lower_weight: f32,
}

/// 派生面板栈外层 `ScrollableArea` 的确定性节点键。
#[must_use]
pub const fn panel_stack_scroll_key(stack_key: u64) -> u64 {
    mix_key(stack_key, MASK_SCROLL)
}

/// 派生指定面板外层容器的确定性节点键。
#[must_use]
pub fn panel_stack_item_key(stack_key: u64, panel_id: &str) -> u64 {
    mix_key(
        mix_key(stack_key, MASK_ITEM),
        stable_reorder_item_id(panel_id),
    )
}

/// 派生指定面板标题栏整行 `Row` 的确定性节点键。
#[must_use]
pub fn panel_stack_header_row_key(stack_key: u64, panel_id: &str) -> u64 {
    mix_key(
        mix_key(stack_key, MASK_HEADER_ROW),
        stable_reorder_item_id(panel_id),
    )
}

/// 派生指定面板标题栏左侧主热区（`PanelStackHeaderWidget`）的确定性节点键。
#[must_use]
pub fn panel_stack_header_main_key(stack_key: u64, panel_id: &str) -> u64 {
    mix_key(
        mix_key(stack_key, MASK_HEADER_MAIN),
        stable_reorder_item_id(panel_id),
    )
}

/// 派生指定面板标题栏右侧 `header_trailing` 槽位容器的确定性节点键。
#[must_use]
pub fn panel_stack_header_trailing_key(stack_key: u64, panel_id: &str) -> u64 {
    mix_key(
        mix_key(stack_key, MASK_HEADER_TRAILING),
        stable_reorder_item_id(panel_id),
    )
}

/// 派生指定面板标题栏末尾尾随折叠箭头（[`ChevronPlacement::Trailing`]）的确定性节点键。
#[must_use]
pub fn panel_stack_header_chevron_key(stack_key: u64, panel_id: &str) -> u64 {
    mix_key(
        mix_key(stack_key, MASK_HEADER_CHEVRON),
        stable_reorder_item_id(panel_id),
    )
}

/// 派生指定面板内容体外层裁切槽位的确定性节点键。
#[must_use]
pub fn panel_stack_body_slot_key(stack_key: u64, panel_id: &str) -> u64 {
    mix_key(
        mix_key(stack_key, MASK_BODY_SLOT),
        stable_reorder_item_id(panel_id),
    )
}

/// 派生指定面板内容体内层测量容器的确定性节点键。
#[must_use]
pub fn panel_stack_body_inner_key(stack_key: u64, panel_id: &str) -> u64 {
    mix_key(
        mix_key(stack_key, MASK_BODY_INNER),
        stable_reorder_item_id(panel_id),
    )
}

/// 派生面板栈内置右键上下文菜单浮层的确定性节点键。
#[must_use]
pub const fn panel_stack_context_menu_key(stack_key: u64) -> u64 {
    mix_key(stack_key, MASK_CONTEXT_MENU)
}

/// 派生面板栈拖拽插入指示线顶层浮层的确定性节点键。
#[must_use]
pub const fn panel_stack_insertion_line_key(stack_key: u64) -> u64 {
    mix_key(stack_key, MASK_INSERTION_LINE)
}

/// 派生面板栈拖拽紧凑幽灵条顶层浮层的确定性节点键。
#[must_use]
pub const fn panel_stack_ghost_overlay_key(stack_key: u64) -> u64 {
    mix_key(stack_key, MASK_GHOST_OVERLAY)
}

/// 派生面板栈键盘无障碍重排 `LiveRegion` 的确定性节点键。
#[must_use]
pub const fn panel_stack_live_region_key(stack_key: u64) -> u64 {
    mix_key(stack_key, MASK_LIVE_REGION)
}

/// 宿主右键菜单扩展项构建回调。
pub type PanelStackContextMenuCallback =
    Arc<dyn Fn(&PanelStackMenuContext) -> Vec<MenuItem> + Send + Sync>;

/// 宿主右键菜单自定义项触发回调（参数为 `(target_panel_id, menu_item_id)`）。
pub type PanelStackHostMenuActionCallback = Arc<dyn Fn(&str, &str) + Send + Sync>;

/// `ViewBuilder::panel_stack` 的声明式配置描述符。
///
/// 构造时强制要求显式传入 [`UiStateScope`] 与外层 [`ScrollPersistence`]（ADR-0062 / ADR-0118）。
#[derive(Clone)]
pub struct PanelStackConfig {
    /// 面板栈持久化与生命周期作用域（显式声明，绝不隐式落盘）。
    pub scope: UiStateScope,
    /// 外层兜底 `ScrollableArea` 的滚动持久化策略（显式声明）。
    pub scroll_persistence: ScrollPersistence,
    /// Fluent 2 表面变体（默认 [`PanelStackVariant::Sidebar`]）。
    pub variant: PanelStackVariant,
    /// 是否在 `Sidebar` 变体面板之间绘制整宽 `1px` 水平分割线（默认 `true` 保持向后兼容）。
    ///
    /// 设为 `false` 时，[`PanelStackVariant::Sidebar`] 跳过 `1px` 分割线绘制，改以 `4px`
    /// 组间垂直呼吸间距替代并同步计入 [`compute_panel_stack_layout`] 高度求解；
    /// [`PanelStackVariant::Card`] 变体本身使用卡片间距，不受此开关影响。
    pub show_dividers: bool,
    /// 三档信息密度（默认 [`PanelStackDensity::Balanced`]）。
    pub density: PanelStackDensity,
    /// 标题栏拖拽抓手显隐策略（默认 [`DragHandleVisibility::OnHover`]）。
    pub drag_handle_visibility: DragHandleVisibility,
    /// 标题栏折叠箭头显隐策略（默认 [`ChevronVisibility::Always`]）。
    pub chevron_visibility: ChevronVisibility,
    /// 标题栏折叠箭头放置位置（默认 [`ChevronPlacement::Leading`]）。
    pub chevron_placement: ChevronPlacement,
    /// 标题栏右侧 `header_trailing` 槽位显隐策略（默认 [`HeaderTrailingVisibility::Always`]）。
    pub header_trailing_visibility: HeaderTrailingVisibility,
    /// 是否允许拖拽与键盘排序（默认 `true`）。
    pub allow_reorder: bool,
    /// 是否允许在相邻且均展开的 `Flex` 面板之间垂直拖拽调高（默认 `false` 保持向后兼容）。
    pub resizable_panels: bool,
    /// 可选自定义文案表（为 `None` 时自动使用 [`PanelStackLabels::current`] 跟随全局语种）。
    pub labels: Option<PanelStackLabels>,
    /// 可选宿主右键菜单扩展钩子（注入至顶部分区，非内置项交还宿主）。
    pub on_context_menu_items: Option<PanelStackContextMenuCallback>,
    /// 可选宿主自定义右键菜单项激活回调。
    pub on_context_menu_action: Option<PanelStackHostMenuActionCallback>,
}

impl fmt::Debug for PanelStackConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PanelStackConfig")
            .field("scope", &self.scope)
            .field("scroll_persistence", &self.scroll_persistence)
            .field("variant", &self.variant)
            .field("show_dividers", &self.show_dividers)
            .field("density", &self.density)
            .field("drag_handle_visibility", &self.drag_handle_visibility)
            .field("chevron_visibility", &self.chevron_visibility)
            .field("chevron_placement", &self.chevron_placement)
            .field(
                "header_trailing_visibility",
                &self.header_trailing_visibility,
            )
            .field("allow_reorder", &self.allow_reorder)
            .field("resizable_panels", &self.resizable_panels)
            .field("labels", &self.labels)
            .field(
                "has_context_menu_hook",
                &self.on_context_menu_items.is_some(),
            )
            .field(
                "has_context_menu_action_cb",
                &self.on_context_menu_action.is_some(),
            )
            .finish()
    }
}

impl PanelStackConfig {
    /// 创建面板栈配置，强制显式指定状态作用域与外层滚动持久化策略。
    #[must_use]
    pub fn new(scope: UiStateScope, scroll_persistence: ScrollPersistence) -> Self {
        Self {
            scope,
            scroll_persistence,
            variant: PanelStackVariant::Sidebar,
            show_dividers: true,
            density: PanelStackDensity::Balanced,
            drag_handle_visibility: DragHandleVisibility::OnHover,
            chevron_visibility: ChevronVisibility::Always,
            chevron_placement: ChevronPlacement::Leading,
            header_trailing_visibility: HeaderTrailingVisibility::Always,
            allow_reorder: true,
            resizable_panels: false,
            labels: None,
            on_context_menu_items: None,
            on_context_menu_action: None,
        }
    }

    /// 设置 Fluent 2 表面变体（`Sidebar` 或 `Card`）。
    #[must_use]
    pub const fn with_variant(mut self, variant: PanelStackVariant) -> Self {
        self.variant = variant;
        self
    }

    /// 设置是否在 `Sidebar` 变体面板之间绘制整宽 `1px` 水平分割线（默认 `true`）。
    ///
    /// 设为 `false` 时，[`PanelStackVariant::Sidebar`] 跳过 `1px` `DividerDesc::rule()` 绘制，
    /// 改以 `4px`（[`PANEL_STACK_SIDEBAR_GAP`]）组间垂直呼吸间距替代，并同步精确计入
    /// [`compute_panel_stack_layout`] 高度求解，确保折叠/展开与滚动高度零偏移。
    #[must_use]
    pub const fn with_dividers(mut self, show_dividers: bool) -> Self {
        self.show_dividers = show_dividers;
        self
    }

    /// 计算当前配置下面板项之间的有效垂直间距（逻辑像素）。
    ///
    /// - [`PanelStackVariant::Card`]：始终返回 [`unbound_widgets::PANEL_STACK_CARD_GAP`]（`4.0`）；
    /// - [`PanelStackVariant::Sidebar`] 且 `show_dividers == true`：返回 `0.0`（由 `1px` 分割线紧邻分隔）；
    /// - [`PanelStackVariant::Sidebar`] 且 `show_dividers == false`：返回 [`PANEL_STACK_SIDEBAR_GAP`]（`4.0`）。
    #[must_use]
    pub const fn effective_panel_gap(&self) -> f32 {
        match self.variant {
            PanelStackVariant::Card => unbound_widgets::PANEL_STACK_CARD_GAP,
            PanelStackVariant::Sidebar => {
                if self.show_dividers {
                    0.0
                } else {
                    PANEL_STACK_SIDEBAR_GAP
                }
            }
        }
    }

    /// 设置三档信息密度（`Compact` / `Balanced` / `Spacious`）。
    #[must_use]
    pub const fn with_density(mut self, density: PanelStackDensity) -> Self {
        self.density = density;
        self
    }

    /// 设置标题栏拖拽抓手显隐策略。
    #[must_use]
    pub const fn with_drag_handle_visibility(
        mut self,
        drag_handle_visibility: DragHandleVisibility,
    ) -> Self {
        self.drag_handle_visibility = drag_handle_visibility;
        self
    }

    /// 设置标题栏折叠箭头显隐策略。
    #[must_use]
    pub const fn with_chevron_visibility(mut self, chevron_visibility: ChevronVisibility) -> Self {
        self.chevron_visibility = chevron_visibility;
        self
    }

    /// 设置标题栏折叠箭头放置位置（默认 [`ChevronPlacement::Leading`]）。
    #[must_use]
    pub const fn with_chevron_placement(mut self, chevron_placement: ChevronPlacement) -> Self {
        self.chevron_placement = chevron_placement;
        self
    }

    /// 设置标题栏右侧 `header_trailing` 槽位显隐策略（默认 [`HeaderTrailingVisibility::Always`]）。
    #[must_use]
    pub const fn with_header_trailing_visibility(
        mut self,
        header_trailing_visibility: HeaderTrailingVisibility,
    ) -> Self {
        self.header_trailing_visibility = header_trailing_visibility;
        self
    }

    /// 设置是否允许拖拽与键盘重排。
    #[must_use]
    pub const fn with_allow_reorder(mut self, allow_reorder: bool) -> Self {
        self.allow_reorder = allow_reorder;
        self
    }

    /// 设置是否允许在相邻且均展开的 `Flex` 面板之间垂直拖拽调高（默认 `false`）。
    #[must_use]
    pub const fn with_resizable_panels(mut self, resizable_panels: bool) -> Self {
        self.resizable_panels = resizable_panels;
        self
    }

    /// 覆写内置右键菜单与无障碍文案表。
    #[must_use]
    pub fn with_labels(mut self, labels: PanelStackLabels) -> Self {
        self.labels = Some(labels);
        self
    }

    /// 注册宿主右键菜单顶部分区扩展项钩子。
    #[must_use]
    pub fn with_on_context_menu_items(
        mut self,
        hook: impl Fn(&PanelStackMenuContext) -> Vec<MenuItem> + Send + Sync + 'static,
    ) -> Self {
        self.on_context_menu_items = Some(Arc::new(hook));
        self
    }

    /// 注册宿主自定义右键菜单项激活回调（参数为 `(target_panel_id, menu_item_id)`）。
    #[must_use]
    pub fn with_on_context_menu_action(
        mut self,
        cb: impl Fn(&str, &str) + Send + Sync + 'static,
    ) -> Self {
        self.on_context_menu_action = Some(Arc::new(cb));
        self
    }

    /// 解析当前生效的文案表（未覆写时自动跟随全局 `Locale`）。
    #[must_use]
    pub fn resolved_labels(&self) -> PanelStackLabels {
        self.labels
            .clone()
            .unwrap_or_else(PanelStackLabels::current)
    }
}

/// 单个面板的混合高度求解输入。
#[derive(Clone, Debug, PartialEq)]
pub struct PanelLayoutInput {
    /// 面板稳定语义键。
    pub id: String,
    /// 高度分配策略（`Intrinsic` 或 `Flex`）。
    pub sizing: PanelSizing,
    /// 当前归一化展开进度（`0.0..=1.0`）。
    pub progress: f32,
    /// 是否应构建内容体（进度 `>= 0.01` 或不可折叠）。
    pub should_build_body: bool,
    /// 上一帧观测到的内容体自然高度（用于 `Intrinsic` 估算与动画过渡裁切）。
    pub measured_body_height: Option<f32>,
}

/// 单个面板内容体槽位的高度约束决策。
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum PanelBodySlotHeight {
    /// 跳过构建内容体（折叠进度 `< 0.01`）。
    Skipped,
    /// 按自然内容高度自动撑开，附可选 `min_height` / `max_height` 钳制。
    Auto {
        /// 可选最小高度（逻辑像素）。
        min_height: Option<f32>,
        /// 可选最大高度（逻辑像素）。
        max_height: Option<f32>,
    },
    /// 确定逻辑像素高度（用于 `Flex` 精确分配与折叠/展开过渡裁切）。
    Fixed {
        /// 当前帧裁切后槽位高度（逻辑像素）。
        slot_height: f32,
        /// 内层内容目标高度（用于动画过渡零回流裁切）。
        target_height: f32,
    },
}

/// 整个面板栈混合高度求解结果。
#[derive(Clone, Debug, PartialEq)]
pub struct PanelStackLayoutPlan {
    /// 与输入顺序一一对应的各面板内容体槽位高度决策。
    pub body_heights: Vec<PanelBodySlotHeight>,
    /// 所有面板最小高度与标题栏总和是否超出可用视口（为 `true` 时由外层滚动区兜底）。
    pub overflows_viewport: bool,
}

/// 纯函数：按 [`PanelSizing::Intrinsic`] 与 [`PanelSizing::Flex`] 混合分配每个面板的内容体高度。
///
/// - 当所有展开面板的标题栏、间距、自然高度与 `Flex` 最小高度总和未超出 `viewport_height` 时，
///   `Flex` 面板按权重比例精确瓜分剩余视口空间（带水填充下限保障），外层不溢出；
/// - 当总最小高度超出 `viewport_height` 时，每个 `Flex` 面板退回其 `min_height`，由外层
///   `ScrollableArea` 兜底滚动；
/// - 过渡帧按 `target_height * progress` 裁切；`should_build_body == false` 返回 [`PanelBodySlotHeight::Skipped`]。
#[must_use]
pub fn compute_panel_stack_layout(
    viewport_height: f32,
    header_height: f32,
    gap: f32,
    panels: &[PanelLayoutInput],
) -> PanelStackLayoutPlan {
    let count = panels.len();
    if count == 0 {
        return PanelStackLayoutPlan {
            body_heights: Vec::new(),
            overflows_viewport: false,
        };
    }

    let safe_viewport = if viewport_height.is_finite() && viewport_height > 0.0 {
        viewport_height
    } else {
        0.0
    };
    let safe_header = header_height.max(0.0);
    let safe_gap = gap.max(0.0);
    let total_headers_and_gaps =
        safe_header * (count as f32) + safe_gap * (count.saturating_sub(1) as f32);

    let mut fixed_body_sum = 0.0_f32;
    let mut flex_indices: Vec<(usize, f32, f32, f32)> = Vec::new(); // (idx, weight, min_h, progress)

    for (idx, panel) in panels.iter().enumerate() {
        if !panel.should_build_body {
            continue;
        }
        let p = panel.progress.clamp(0.0, 1.0);
        match panel.sizing {
            PanelSizing::Intrinsic {
                min_height,
                max_height,
            } => {
                let est =
                    estimate_intrinsic_height(panel.measured_body_height, min_height, max_height);
                fixed_body_sum += est * p;
            }
            PanelSizing::Flex { weight, min_height } => {
                let w = if weight.is_finite() && weight > 0.0 {
                    weight
                } else {
                    PANEL_STACK_DEFAULT_FLEX_WEIGHT
                };
                let min_h = if min_height.is_finite() && min_height >= 0.0 {
                    min_height
                } else {
                    0.0
                };
                flex_indices.push((idx, w, min_h, p));
            }
        }
    }

    let flex_min_sum: f32 = flex_indices.iter().map(|&(_, _, min_h, p)| min_h * p).sum();
    let total_min_required = total_headers_and_gaps + fixed_body_sum + flex_min_sum;
    let overflows_viewport = safe_viewport > 0.0 && total_min_required > safe_viewport + 0.5;

    // 计算各 Flex 面板的目标高度与本帧槽位高度。
    let mut flex_resolved: Vec<Option<(f32, f32)>> = vec![None; count];
    if !flex_indices.is_empty() {
        if overflows_viewport && safe_viewport > 0.0 {
            let active_p_sum: f32 = flex_indices.iter().map(|&(_, _, _, p)| p).sum();
            let weight_sum: f32 = flex_indices.iter().map(|&(_, w, _, p)| w * p).sum();
            let w_avg = if active_p_sum > f32::EPSILON && weight_sum.is_finite() {
                weight_sum / active_p_sum
            } else {
                0.0
            };
            for &(idx, w, min_h, p) in &flex_indices {
                let raw_target = if w_avg.is_finite() && w_avg > f32::EPSILON {
                    min_h * (w / w_avg)
                } else {
                    min_h
                };
                let target_h = if raw_target.is_finite() {
                    raw_target.max(min_h)
                } else {
                    min_h
                }
                .max(0.0);
                flex_resolved[idx] = Some(((target_h * p).max(0.0), target_h));
            }
        } else if safe_viewport <= 0.0 {
            for &(idx, _, min_h, p) in &flex_indices {
                flex_resolved[idx] = Some(((min_h * p).max(0.0), min_h.max(0.0)));
            }
        } else {
            let mut remaining = (safe_viewport - total_headers_and_gaps - fixed_body_sum).max(0.0);
            let mut unresolved: Vec<(usize, f32, f32, f32)> = flex_indices.clone();

            // 水填充循环：先锁定按权重分得不足 min_h * p 的弹性项，剩余空间继续按权分配。
            loop {
                let weight_sum: f32 = unresolved.iter().map(|&(_, w, _, p)| w * p).sum();
                if weight_sum <= f32::EPSILON || unresolved.is_empty() {
                    for &(idx, _, min_h, p) in &unresolved {
                        flex_resolved[idx] = Some(((min_h * p).max(0.0), min_h.max(0.0)));
                    }
                    break;
                }
                let mut clamped_any = false;
                let mut next_unresolved = Vec::with_capacity(unresolved.len());
                for &(idx, w, min_h, p) in &unresolved {
                    let share = remaining * (w * p / weight_sum);
                    let floor_h = min_h * p;
                    if share < floor_h {
                        flex_resolved[idx] = Some((floor_h.max(0.0), min_h.max(0.0)));
                        remaining = (remaining - floor_h).max(0.0);
                        clamped_any = true;
                    } else {
                        next_unresolved.push((idx, w, min_h, p));
                    }
                }
                if !clamped_any {
                    for &(idx, w, min_h, p) in &next_unresolved {
                        let share = remaining * (w * p / weight_sum);
                        let target_h = if p > 1e-4 {
                            (share / p).max(min_h)
                        } else {
                            min_h
                        };
                        flex_resolved[idx] = Some((share.max(0.0), target_h.max(0.0)));
                    }
                    break;
                }
                unresolved = next_unresolved;
            }
        }
    }

    let mut body_heights = Vec::with_capacity(count);
    for (idx, panel) in panels.iter().enumerate() {
        if !panel.should_build_body {
            body_heights.push(PanelBodySlotHeight::Skipped);
            continue;
        }
        let p = panel.progress.clamp(0.0, 1.0);
        match panel.sizing {
            PanelSizing::Intrinsic {
                min_height,
                max_height,
            } => {
                if p >= 1.0 - 1e-4 {
                    body_heights.push(PanelBodySlotHeight::Auto {
                        min_height,
                        max_height,
                    });
                } else {
                    let target_h = estimate_intrinsic_height(
                        panel.measured_body_height,
                        min_height,
                        max_height,
                    )
                    .max(1.0);
                    body_heights.push(PanelBodySlotHeight::Fixed {
                        slot_height: (target_h * p).max(0.0),
                        target_height: target_h,
                    });
                }
            }
            PanelSizing::Flex { min_height, .. } => {
                let (slot_h, target_h) = flex_resolved[idx].unwrap_or((min_height * p, min_height));
                body_heights.push(PanelBodySlotHeight::Fixed {
                    slot_height: slot_h,
                    target_height: target_h,
                });
            }
        }
    }

    PanelStackLayoutPlan {
        body_heights,
        overflows_viewport,
    }
}

fn estimate_intrinsic_height(
    measured: Option<f32>,
    min_height: Option<f32>,
    max_height: Option<f32>,
) -> f32 {
    let mut h = measured
        .filter(|v| v.is_finite() && *v > 0.0)
        .or_else(|| min_height.filter(|v| v.is_finite() && *v > 0.0))
        .unwrap_or(0.0);
    if let Some(min_h) = min_height.filter(|v| v.is_finite() && *v >= 0.0) {
        h = h.max(min_h);
    }
    if let Some(max_h) = max_height.filter(|v| v.is_finite() && *v >= 0.0) {
        h = h.min(max_h);
    }
    h
}

/// 根据目标面板矩形与投放位置计算 `2px` 强调色插入指示线矩形。
#[must_use]
pub fn compute_panel_stack_insertion_line_rect(
    stack_rect: Rect,
    target_rect: Rect,
    placement: DropPlacement,
) -> Rect {
    let y = match placement {
        DropPlacement::Before | DropPlacement::IntoGroup => {
            target_rect.origin.y - REORDER_INSERTION_LINE_HEIGHT * 0.5
        }
        DropPlacement::After => target_rect.max().y - REORDER_INSERTION_LINE_HEIGHT * 0.5,
    };
    Rect::new(
        stack_rect.origin.x,
        y.max(0.0),
        stack_rect.width().max(40.0),
        REORDER_INSERTION_LINE_HEIGHT,
    )
}

/// 根据指针位置与面板栈宽度计算紧凑拖拽幽灵条矩形（在 `LayerTier::TopMost` 渲染）。
#[must_use]
pub fn compute_panel_stack_ghost_bar_rect(pointer: Vec2, stack_width: f32) -> Rect {
    let width = stack_width.clamp(160.0, 320.0);
    let height = REORDER_GHOST_BAR_HEIGHT;
    Rect::new(
        (pointer.x - width * 0.5).max(0.0),
        (pointer.y - height * 0.5).max(0.0),
        width,
        height,
    )
}

/// 由 [`crate::WidgetStateStore`] 托管的面板栈完整运行时状态。
pub struct PanelStackRuntimeState {
    /// 纯逻辑面板栈核心状态机（排序、展开态、互斥模式、动画与拖拽会话）。
    pub state: PanelStackState,
    /// 本帧配置的持久化与生命周期作用域。
    pub scope: UiStateScope,
    /// 本帧配置的是否允许拖拽/键盘重排。
    pub allow_reorder: bool,
    /// 本帧配置的是否允许在相邻且均展开的 `Flex` 面板之间垂直拖拽调高。
    pub resizable_panels: bool,
    /// 本帧配置的密度预设。
    pub density: PanelStackDensity,
    /// 本帧配置的表面变体。
    pub variant: PanelStackVariant,
    /// 本帧生效的多语种文案表。
    pub labels: PanelStackLabels,
    /// 本帧声明的面板元数据列表（源码顺序）。
    pub items: Vec<PanelStackItem>,
    /// 外层 `ScrollableArea` 节点键。
    pub scroll_key: u64,
    /// 本帧 `compute_panel_stack_layout` 实际使用的视口高度（用于布局后同帧收敛比对）。
    pub last_layout_viewport_height: f32,
    /// 本帧构建分割条等几何时实际使用的面板栈宽度（用于布局后同帧收敛比对）。
    pub last_layout_stack_width: f32,
    /// 标题栏右键上下文菜单服务。
    pub context_menu: ContextMenuService,
    /// 当前作用域下右键上下文菜单浮层实际注册的宿主键（供事件反查）。
    pub context_menu_owner_key: u64,
    /// 当前打开右键菜单所对应的目标面板稳定键。
    pub context_menu_target_panel: Option<String>,
    /// 可选宿主右键菜单扩展钩子。
    pub on_context_menu_items: Option<PanelStackContextMenuCallback>,
    /// 可选宿主自定义右键菜单项激活回调。
    pub on_context_menu_action: Option<PanelStackHostMenuActionCallback>,
    /// 最近一帧观测到的各面板内容体自然高度（用于动画过渡裁切与 `Intrinsic` 估算）。
    pub last_measured_body_heights: FxHashMap<String, f32>,
    /// 左侧标题栏主热区节点键 -> 面板稳定键反查表。
    pub header_main_keys: FxHashMap<u64, String>,
    /// 标题栏整行 `Row` 节点键 -> 面板稳定键反查表（支持右侧未消费右键时呼出菜单）。
    pub header_row_keys: FxHashMap<u64, String>,
    /// 当前显示顺序的 `(panel_id, item_container_key)` 列表（用于拖拽落点命中矩形采集）。
    pub ordered_item_keys: Vec<(String, u64)>,
    /// 由 `SplitterBar` 回调收集、待结算的调高操作队列。
    pub pending_resize_ops: Arc<Mutex<Vec<PanelStackResizeOp>>>,
    /// 当前活跃的分割条拖拽基准快照。
    pub active_resize_drag: Option<PanelStackResizeDrag>,
    /// 上一次水合时的存储代际号。
    hydrated_generation: Option<u64>,
    /// 上一次水合时的作用域快照（作用域变更时重新水合）。
    hydrated_scope: Option<UiStateScope>,
    /// 最近一次被点击的宿主自定义右键菜单项 `(target_panel_id, menu_item_id)`。
    pub pending_host_menu_action: Option<(String, String)>,
}

impl Default for PanelStackRuntimeState {
    fn default() -> Self {
        Self {
            state: PanelStackState::new(),
            scope: UiStateScope::Ephemeral,
            allow_reorder: true,
            resizable_panels: false,
            density: PanelStackDensity::Balanced,
            variant: PanelStackVariant::Sidebar,
            labels: PanelStackLabels::default(),
            items: Vec::new(),
            scroll_key: 0,
            last_layout_viewport_height: 0.0,
            last_layout_stack_width: 0.0,
            context_menu: ContextMenuService::new(),
            context_menu_owner_key: 0,
            context_menu_target_panel: None,
            on_context_menu_items: None,
            on_context_menu_action: None,
            last_measured_body_heights: FxHashMap::default(),
            header_main_keys: FxHashMap::default(),
            header_row_keys: FxHashMap::default(),
            ordered_item_keys: Vec::new(),
            pending_resize_ops: Arc::new(Mutex::new(Vec::new())),
            active_resize_drag: None,
            hydrated_generation: None,
            hydrated_scope: None,
            pending_host_menu_action: None,
        }
    }
}

impl fmt::Debug for PanelStackRuntimeState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PanelStackRuntimeState")
            .field("scope", &self.scope)
            .field("allow_reorder", &self.allow_reorder)
            .field("resizable_panels", &self.resizable_panels)
            .field("items_len", &self.items.len())
            .field("context_menu_open", &self.context_menu.is_open())
            .field("context_menu_target_panel", &self.context_menu_target_panel)
            .finish()
    }
}

impl PanelStackRuntimeState {
    /// 若尚未水合、作用域变化或发生新的全局快照水合，则从 [`PanelStackStore`] 无损水合（零脏标）。
    pub fn ensure_hydrated(
        &mut self,
        widget_key: u64,
        scope: &UiStateScope,
        store: &PanelStackStore,
    ) {
        let persisted = store.get(widget_key, scope);
        self.ensure_hydrated_from(store.hydration_generation(), scope, persisted);
    }

    /// 供已借用 `WidgetStateStore` 时直接传入水合代际号与持久化快照的内部无损水合入口（零脏标）。
    pub fn ensure_hydrated_from(
        &mut self,
        hydration_generation: u64,
        scope: &UiStateScope,
        persisted: Option<&PersistedPanelStackState>,
    ) {
        let needs_hydrate = self.hydrated_generation != Some(hydration_generation)
            || self.hydrated_scope.as_ref() != Some(scope);
        if !needs_hydrate {
            return;
        }
        if let Some(persisted) = persisted {
            self.state = PanelStackState::from_persisted_with_weights(
                persisted.order.clone(),
                persisted.expanded.clone(),
                persisted.exclusive_mode,
                &persisted.flex_weights,
            );
        }
        self.hydrated_generation = Some(hydration_generation);
        self.hydrated_scope = Some(scope.clone());
    }

    /// 将核心状态机的已提交快照同步回 [`PanelStackStore`]（仅在 `state.is_dirty()` 时写入）。
    /// 若内部状态已脏，则构造持久化快照并清除脏标，返回 `(scope, snapshot)` 供外部写入存储。
    pub fn take_dirty_persisted(&mut self) -> Option<(UiStateScope, PersistedPanelStackState)> {
        if !self.state.is_dirty() {
            return None;
        }
        let snapshot = PersistedPanelStackState {
            order: self.state.order.clone(),
            expanded: self.state.expanded.clone(),
            flex_weights: unbound_widgets::sanitize_flex_weights(&self.state.flex_weights),
            exclusive_mode: self.state.exclusive_mode,
        };
        self.state.clear_dirty();
        Some((self.scope.clone(), snapshot))
    }

    pub fn sync_committed_to_store(
        &mut self,
        widget_key: u64,
        store: &mut PanelStackStore,
    ) -> bool {
        let Some((scope, snapshot)) = self.take_dirty_persisted() else {
            return false;
        };
        store.set(widget_key, &scope, snapshot)
    }

    /// 查询指定面板当前是否处于展开/折叠过渡动画中。
    #[must_use]
    pub fn is_any_animating(&self) -> bool {
        self.items.iter().any(|item| {
            if !item.collapsible {
                return false;
            }
            let target = if self.state.is_expanded(item) {
                1.0
            } else {
                0.0
            };
            (self.state.progress(item) - target).abs() > 0.005
        })
    }
}

/// 单个面板在 [`PanelStackBuilder`] 中暂存的声明条目（支持可选右侧槽位与内容体闭包）。
pub(crate) type PanelSlotBuilder<'a> = Box<dyn FnOnce(&mut ViewBuilder<'_>) + 'a>;

pub(crate) struct PanelStackEntry<'a> {
    pub(crate) item: PanelStackItem,
    pub(crate) header_trailing: Option<PanelSlotBuilder<'a>>,
    pub(crate) body: PanelSlotBuilder<'a>,
}

/// [`ViewBuilder::panel_stack`] 闭包内用于声明面板项的流式构建器。
pub struct PanelStackBuilder<'a> {
    pub(crate) entries: Vec<PanelStackEntry<'a>>,
}

impl<'a> PanelStackBuilder<'a> {
    pub(crate) fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// 注册一个不带标题栏右侧插槽的面板项。
    pub fn panel(
        &mut self,
        item: PanelStackItem,
        body: impl FnOnce(&mut ViewBuilder<'_>) + 'a,
    ) -> &mut Self {
        self.entries.push(PanelStackEntry {
            item,
            header_trailing: None,
            body: Box::new(body),
        });
        self
    }

    /// 注册一个带标题栏右侧独立插槽（`header_trailing`）与内容体（`body`）的面板项。
    ///
    /// `header_trailing` 物理隔离于左侧标题栏主热区之外，点击/按下绝不穿透触发折叠或拖拽。
    pub fn panel_with_trailing(
        &mut self,
        item: PanelStackItem,
        header_trailing: impl FnOnce(&mut ViewBuilder<'_>) + 'a,
        body: impl FnOnce(&mut ViewBuilder<'_>) + 'a,
    ) -> &mut Self {
        self.entries.push(PanelStackEntry {
            item,
            header_trailing: Some(Box::new(header_trailing)),
            body: Box::new(body),
        });
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hybrid_layout_fills_viewport_with_weighted_flex_without_overflow() {
        let panels = vec![
            PanelLayoutInput {
                id: "form".to_owned(),
                sizing: PanelSizing::intrinsic(),
                progress: 1.0,
                should_build_body: true,
                measured_body_height: Some(100.0),
            },
            PanelLayoutInput {
                id: "outline".to_owned(),
                sizing: PanelSizing::flex_weighted(1.0, 80.0),
                progress: 1.0,
                should_build_body: true,
                measured_body_height: None,
            },
            PanelLayoutInput {
                id: "inspector".to_owned(),
                sizing: PanelSizing::flex_weighted(2.0, 80.0),
                progress: 1.0,
                should_build_body: true,
                measured_body_height: None,
            },
        ];
        // viewport = 600, headers = 3 * 32 = 96, intrinsic = 100 -> remaining = 404
        // flex 1: 404 / 3 ≈ 134.67, flex 2: 404 * 2 / 3 ≈ 269.33
        let plan = compute_panel_stack_layout(600.0, 32.0, 0.0, &panels);
        assert!(!plan.overflows_viewport);
        assert_eq!(
            plan.body_heights[0],
            PanelBodySlotHeight::Auto {
                min_height: None,
                max_height: None,
            }
        );
        match (plan.body_heights[1], plan.body_heights[2]) {
            (
                PanelBodySlotHeight::Fixed {
                    slot_height: h1, ..
                },
                PanelBodySlotHeight::Fixed {
                    slot_height: h2, ..
                },
            ) => {
                assert!((h1 + h2 - 404.0).abs() < 0.1);
                assert!((h2 / h1 - 2.0).abs() < 0.01);
            }
            other => panic!("expected Fixed heights for flex panels, got {other:?}"),
        }
    }

    #[test]
    fn hybrid_layout_overflows_to_outer_scroll_and_respects_flex_min_heights() {
        let panels = vec![
            PanelLayoutInput {
                id: "form".to_owned(),
                sizing: PanelSizing::intrinsic_clamped(Some(100.0), None),
                progress: 1.0,
                should_build_body: true,
                measured_body_height: Some(100.0),
            },
            PanelLayoutInput {
                id: "outline".to_owned(),
                sizing: PanelSizing::flex_weighted(1.0, 120.0),
                progress: 1.0,
                should_build_body: true,
                measured_body_height: None,
            },
            PanelLayoutInput {
                id: "layers".to_owned(),
                sizing: PanelSizing::flex_weighted(1.0, 120.0),
                progress: 1.0,
                should_build_body: true,
                measured_body_height: None,
            },
        ];
        // min required = 3*32 + 100 + 120 + 120 = 436 > 300
        let plan = compute_panel_stack_layout(300.0, 32.0, 0.0, &panels);
        assert!(plan.overflows_viewport);
        assert_eq!(
            plan.body_heights[1],
            PanelBodySlotHeight::Fixed {
                slot_height: 120.0,
                target_height: 120.0,
            }
        );
        assert_eq!(
            plan.body_heights[2],
            PanelBodySlotHeight::Fixed {
                slot_height: 120.0,
                target_height: 120.0,
            }
        );
    }

    #[test]
    fn hybrid_layout_overflow_preserves_unequal_flex_weights_above_min_height() {
        let panels = vec![
            PanelLayoutInput {
                id: "outline".to_owned(),
                sizing: PanelSizing::flex_weighted(2.0, 120.0),
                progress: 1.0,
                should_build_body: true,
                measured_body_height: None,
            },
            PanelLayoutInput {
                id: "layers".to_owned(),
                sizing: PanelSizing::flex_weighted(1.0, 120.0),
                progress: 1.0,
                should_build_body: true,
                measured_body_height: None,
            },
        ];
        // min required = 2*32 + 120 + 120 = 304 > 220
        // w_avg = (2.0 + 1.0) / 2.0 = 1.5
        // outline: max(120 * 2.0 / 1.5, 120) = 160.0; layers: max(120 * 1.0 / 1.5, 120) = 120.0
        let plan = compute_panel_stack_layout(220.0, 32.0, 0.0, &panels);
        assert!(plan.overflows_viewport);
        assert_eq!(
            plan.body_heights[0],
            PanelBodySlotHeight::Fixed {
                slot_height: 160.0,
                target_height: 160.0,
            }
        );
        assert_eq!(
            plan.body_heights[1],
            PanelBodySlotHeight::Fixed {
                slot_height: 120.0,
                target_height: 120.0,
            }
        );
    }

    #[test]
    fn collapsed_panel_skips_body_and_transition_clips_proportionally() {
        let panels = vec![
            PanelLayoutInput {
                id: "collapsed".to_owned(),
                sizing: PanelSizing::intrinsic(),
                progress: 0.0,
                should_build_body: false,
                measured_body_height: Some(120.0),
            },
            PanelLayoutInput {
                id: "animating".to_owned(),
                sizing: PanelSizing::intrinsic(),
                progress: 0.5,
                should_build_body: true,
                measured_body_height: Some(120.0),
            },
        ];
        let plan = compute_panel_stack_layout(500.0, 32.0, 0.0, &panels);
        assert_eq!(plan.body_heights[0], PanelBodySlotHeight::Skipped);
        assert_eq!(
            plan.body_heights[1],
            PanelBodySlotHeight::Fixed {
                slot_height: 60.0,
                target_height: 120.0,
            }
        );
    }

    #[test]
    fn panel_stack_config_show_dividers_defaults_true_and_maps_sidebar_gap_to_4px() {
        let default_cfg =
            PanelStackConfig::new(UiStateScope::Ephemeral, ScrollPersistence::Ephemeral);
        assert!(default_cfg.show_dividers);
        assert_eq!(default_cfg.effective_panel_gap(), 0.0);

        let no_div_cfg = default_cfg.with_dividers(false);
        assert!(!no_div_cfg.show_dividers);
        assert_eq!(no_div_cfg.effective_panel_gap(), PANEL_STACK_SIDEBAR_GAP);
        assert_eq!(no_div_cfg.effective_panel_gap(), 4.0);

        let card_cfg = PanelStackConfig::new(UiStateScope::Ephemeral, ScrollPersistence::Ephemeral)
            .with_variant(PanelStackVariant::Card)
            .with_dividers(false);
        assert_eq!(
            card_cfg.effective_panel_gap(),
            unbound_widgets::PANEL_STACK_CARD_GAP
        );
    }

    #[test]
    fn panel_stack_config_chevron_visibility_defaults_always() {
        let default_cfg =
            PanelStackConfig::new(UiStateScope::Ephemeral, ScrollPersistence::Ephemeral);
        assert_eq!(default_cfg.chevron_visibility, ChevronVisibility::Always);
        assert_eq!(default_cfg.chevron_placement, ChevronPlacement::Leading);
        assert_eq!(
            default_cfg.header_trailing_visibility,
            HeaderTrailingVisibility::Always
        );

        let on_hover_cfg = default_cfg
            .with_chevron_visibility(ChevronVisibility::OnHoverWhenExpanded);
        assert_eq!(
            on_hover_cfg.chevron_visibility,
            ChevronVisibility::OnHoverWhenExpanded
        );

        let trailing_hover_cfg =
            PanelStackConfig::new(UiStateScope::Ephemeral, ScrollPersistence::Ephemeral)
                .with_chevron_placement(ChevronPlacement::Trailing)
                .with_chevron_visibility(ChevronVisibility::OnHover)
                .with_header_trailing_visibility(HeaderTrailingVisibility::OnHover);
        assert_eq!(
            trailing_hover_cfg.chevron_placement,
            ChevronPlacement::Trailing
        );
        assert_eq!(
            trailing_hover_cfg.chevron_visibility,
            ChevronVisibility::OnHover
        );
        assert_eq!(
            trailing_hover_cfg.header_trailing_visibility,
            HeaderTrailingVisibility::OnHover
        );
    }

    #[test]
    fn sidebar_without_dividers_accounts_for_4px_group_gaps_in_height_solver() {
        let panels = vec![
            PanelLayoutInput {
                id: "nav".to_owned(),
                sizing: PanelSizing::flex_weighted(1.0, 80.0),
                progress: 1.0,
                should_build_body: true,
                measured_body_height: None,
            },
            PanelLayoutInput {
                id: "smart".to_owned(),
                sizing: PanelSizing::intrinsic(),
                progress: 0.0,
                should_build_body: false,
                measured_body_height: Some(60.0),
            },
            PanelLayoutInput {
                id: "fav".to_owned(),
                sizing: PanelSizing::intrinsic(),
                progress: 0.0,
                should_build_body: false,
                measured_body_height: Some(60.0),
            },
        ];

        // 3 个面板共有 2 处 4px 组间呼吸间距（共 8px）：
        // viewport = 400, headers = 3 * 32 = 96, gaps = 2 * 4 = 8 -> flex 剩余 = 296
        let plan_no_div = compute_panel_stack_layout(400.0, 32.0, PANEL_STACK_SIDEBAR_GAP, &panels);
        assert!(!plan_no_div.overflows_viewport);
        assert_eq!(
            plan_no_div.body_heights[0],
            PanelBodySlotHeight::Fixed {
                slot_height: 296.0,
                target_height: 296.0,
            }
        );

        // 对比默认有分割线（gap = 0.0）：flex 剩余 = 304，严格保持向后兼容
        let plan_with_div = compute_panel_stack_layout(400.0, 32.0, 0.0, &panels);
        assert_eq!(
            plan_with_div.body_heights[0],
            PanelBodySlotHeight::Fixed {
                slot_height: 304.0,
                target_height: 304.0,
            }
        );
    }

    #[test]
    fn resizable_panels_default_false_and_persisted_flex_weights_roundtrip() {
        let default_cfg =
            PanelStackConfig::new(UiStateScope::Ephemeral, ScrollPersistence::Ephemeral);
        assert!(!default_cfg.resizable_panels);
        assert!(default_cfg.with_resizable_panels(true).resizable_panels);

        // 旧快照缺失 flex_weights 字段时零报错反序列化。
        let legacy: PersistedPanelStackState =
            serde_json::from_str(r#"{"expanded":{"nav":true}}"#).expect("legacy json");
        assert!(legacy.flex_weights.is_empty());

        // 非正/非有限值在 sanitize 与水合时被清洗且不置脏标。
        let mut dirty = legacy;
        dirty.flex_weights.insert("nav".to_owned(), 2.25);
        dirty.flex_weights.insert("zero".to_owned(), 0.0);
        dirty.flex_weights.insert("neg".to_owned(), -0.5);
        dirty.flex_weights.insert("nan".to_owned(), f32::NAN);

        let sanitized = crate::persistence::sanitize_persisted_panel_stack_state(&dirty);
        assert_eq!(sanitized.flex_weights.len(), 1);
        assert_eq!(sanitized.flex_weights.get("nav").copied(), Some(2.25));

        let mut rt = PanelStackRuntimeState::default();
        rt.ensure_hydrated_from(1, &UiStateScope::Ephemeral, Some(&dirty));
        assert!(!rt.state.is_dirty());
        assert_eq!(rt.state.flex_weights.len(), 1);
        assert_eq!(rt.state.effective_flex_weight("nav", 1.0), 2.25);

        assert!(rt.state.set_flex_weight("fav", 1.75));
        let (_, exported) = rt.take_dirty_persisted().expect("dirty snapshot");
        assert_eq!(exported.flex_weights.get("fav").copied(), Some(1.75));
    }

    #[test]
    fn keep_open_menu_and_patch_items_preserves_open_session() {
        let mut menu = ContextMenuService::new();
        let items = vec![
            MenuItem::action("Show All")
                .with_id("toggle_all")
                .keep_open(true),
            MenuItem::action("Item A")
                .with_id("toggle_a")
                .checked(true)
                .keep_open(true),
        ];
        let token = menu
            .open(Vec2::new(10.0, 10.0), 1, None, items)
            .expect("open menu");

        let interaction = menu
            .activate_by_path(&[1], token)
            .expect("activate keep_open item");
        assert!(matches!(
            interaction,
            unbound_widgets::MenuInteraction::Toggled { .. }
        ));
        assert!(menu.is_open());
        assert_eq!(menu.session_token(), token);

        // 原地刷新派生项，保持菜单开启与会话令牌不变。
        let rebuilt = vec![
            MenuItem::action("Hide All")
                .with_id("toggle_all")
                .checked(false)
                .keep_open(true),
            MenuItem::action("Item A")
                .with_id("toggle_a")
                .checked(false)
                .keep_open(true),
        ];
        assert!(menu.patch_items(token, rebuilt));
        assert!(menu.is_open());
        assert_eq!(menu.session_token(), token);
    }
}
