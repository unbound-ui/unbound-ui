//! 历史面板双形态、悬浮钳制、虚拟滚动窗口与视图状态。

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use unbound_widgets::ScrollPersistence;

use super::model::{HistoryNodeId, HistoryTreeSnapshot};

/// 默认单行像素高度（虚拟滚动等高行计算基准）。
pub const DEFAULT_HISTORY_ROW_HEIGHT: f32 = 28.0;
/// 默认虚拟滚动上下缓冲行数。
pub const DEFAULT_HISTORY_OVERSCAN_ROWS: usize = 4;
/// 默认悬浮面板宽度（逻辑像素）。
pub const DEFAULT_FLOATING_PANEL_WIDTH: f32 = 320.0;
/// 默认悬浮面板高度（逻辑像素）。
pub const DEFAULT_FLOATING_PANEL_HEIGHT: f32 = 420.0;
/// 默认悬浮视口外边距（逻辑像素）。
pub const DEFAULT_FLOATING_MARGIN: f32 = 12.0;

/// 历史面板载体形态。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HistoryPanelMode {
    /// 嵌入式形态：无浮窗外壳与关闭按钮，直接融入侧栏/标签页/抽屉。
    #[default]
    Embedded,
    /// 悬浮式形态：携带浮窗头部、关闭操作与安全区钳制的自由拖拽偏移。
    Floating,
}

/// 逻辑像素视口尺寸。
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ViewportSize {
    /// 视口宽度。
    pub width: f32,
    /// 视口高度。
    pub height: f32,
}

impl ViewportSize {
    /// 构造视口尺寸。
    #[must_use]
    pub const fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }
}

/// 视口四边安全区留白（如标题栏、状态栏或系统避让区）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SafeInsets {
    /// 顶部安全区。
    pub top: f32,
    /// 右侧安全区。
    pub right: f32,
    /// 底部安全区。
    pub bottom: f32,
    /// 左侧安全区。
    pub left: f32,
}

impl SafeInsets {
    /// 零安全区常量。
    pub const ZERO: Self = Self {
        top: 0.0,
        right: 0.0,
        bottom: 0.0,
        left: 0.0,
    };

    /// 构造四边等宽安全区。
    #[must_use]
    pub const fn uniform(value: f32) -> Self {
        Self {
            top: value,
            right: value,
            bottom: value,
            left: value,
        }
    }
}

/// 悬浮面板相对视口左上角的拖拽偏移。
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FloatingOffset {
    /// 水平偏移（逻辑像素）。
    pub x: f32,
    /// 垂直偏移（逻辑像素）。
    pub y: f32,
}

impl FloatingOffset {
    /// 构造悬浮偏移。
    #[must_use]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

/// 悬浮面板位置钳制参数。
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FloatingPlacementConfig {
    /// 悬浮面板期望宽度。
    pub panel_width: f32,
    /// 悬浮面板期望高度。
    pub panel_height: f32,
    /// 视口安全区留白。
    pub safe_insets: SafeInsets,
    /// 安全区内的额外视觉边距。
    pub margin: f32,
}

impl Default for FloatingPlacementConfig {
    fn default() -> Self {
        Self {
            panel_width: DEFAULT_FLOATING_PANEL_WIDTH,
            panel_height: DEFAULT_FLOATING_PANEL_HEIGHT,
            safe_insets: SafeInsets::ZERO,
            margin: DEFAULT_FLOATING_MARGIN,
        }
    }
}

/// 将非有限或负值安全归一化为非负有限值。
#[must_use]
fn sanitize_non_negative(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

/// 按视口尺寸、安全区与面板尺寸钳制悬浮面板拖拽偏移。
///
/// 当视口小于「面板尺寸 + 安全区 + 边距」时，安全回退到左/上安全起点而不产生 `clamp` panic。
#[must_use]
pub fn clamp_floating_offset(
    offset: FloatingOffset,
    viewport: ViewportSize,
    config: &FloatingPlacementConfig,
) -> FloatingOffset {
    let vp_w = sanitize_non_negative(viewport.width);
    let vp_h = sanitize_non_negative(viewport.height);
    let panel_w = sanitize_non_negative(config.panel_width);
    let panel_h = sanitize_non_negative(config.panel_height);
    let margin = sanitize_non_negative(config.margin);

    let min_x = sanitize_non_negative(config.safe_insets.left) + margin;
    let min_y = sanitize_non_negative(config.safe_insets.top) + margin;
    let right_limit = vp_w - sanitize_non_negative(config.safe_insets.right) - margin - panel_w;
    let bottom_limit = vp_h - sanitize_non_negative(config.safe_insets.bottom) - margin - panel_h;

    let max_x = right_limit.max(min_x);
    let max_y = bottom_limit.max(min_y);

    let raw_x = if offset.x.is_finite() {
        offset.x
    } else {
        min_x
    };
    let raw_y = if offset.y.is_finite() {
        offset.y
    } else {
        min_y
    };

    FloatingOffset::new(raw_x.clamp(min_x, max_x), raw_y.clamp(min_y, max_y))
}

/// 虚拟滚动窗口配置。
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VirtualScrollConfig {
    /// 固定行高（逻辑像素）。
    pub row_height: f32,
    /// 可见区上下额外预渲染的缓冲行数。
    pub overscan_rows: usize,
}

impl Default for VirtualScrollConfig {
    fn default() -> Self {
        Self {
            row_height: DEFAULT_HISTORY_ROW_HEIGHT,
            overscan_rows: DEFAULT_HISTORY_OVERSCAN_ROWS,
        }
    }
}

/// 单帧虚拟滚动可见窗口计算结果。
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VirtualWindow {
    /// 需渲染的起始行索引（含）。
    pub start_index: usize,
    /// 需渲染的结束行索引（不含）。
    pub end_index: usize,
    /// 当前展平后的总行数。
    pub total_rows: usize,
    /// 顶部占位高度（逻辑像素）。
    pub top_spacer_px: f32,
    /// 底部占位高度（逻辑像素）。
    pub bottom_spacer_px: f32,
    /// 当前窗口绑定的数据集代际号。
    pub dataset_epoch: u64,
    /// 是否允许行位移/淡入过渡动画；代际变化时强制为 `false` 以防 Ghost 动画。
    pub animate_transitions: bool,
}

impl VirtualWindow {
    /// 返回本次窗口内需要实际挂载的行数。
    #[must_use]
    pub const fn rendered_len(&self) -> usize {
        self.end_index.saturating_sub(self.start_index)
    }

    /// 返回窗口是否为空。
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.rendered_len() == 0
    }
}

/// 计算等高行虚拟滚动可见区间、上下占位高度与 `dataset_epoch` Ghost 动画抑制标记。
#[must_use]
pub fn compute_virtual_window(
    total_rows: usize,
    scroll_offset_y: f32,
    viewport_height: f32,
    config: &VirtualScrollConfig,
    dataset_epoch: u64,
    last_dataset_epoch: Option<u64>,
) -> VirtualWindow {
    let animate_transitions = last_dataset_epoch == Some(dataset_epoch);
    let row_height = if config.row_height.is_finite() && config.row_height > 0.0 {
        config.row_height
    } else {
        DEFAULT_HISTORY_ROW_HEIGHT
    };

    if total_rows == 0 {
        return VirtualWindow {
            start_index: 0,
            end_index: 0,
            total_rows: 0,
            top_spacer_px: 0.0,
            bottom_spacer_px: 0.0,
            dataset_epoch,
            animate_transitions,
        };
    }

    let safe_scroll = sanitize_non_negative(scroll_offset_y);
    let safe_viewport = sanitize_non_negative(viewport_height);

    let first_visible = (safe_scroll / row_height).floor() as usize;
    let visible_count = if safe_viewport > 0.0 {
        (safe_viewport / row_height).ceil() as usize
    } else {
        0
    };

    let start_index = first_visible
        .saturating_sub(config.overscan_rows)
        .min(total_rows);
    let end_index = first_visible
        .saturating_add(visible_count)
        .saturating_add(config.overscan_rows)
        .min(total_rows)
        .max(start_index);

    let top_spacer_px = (start_index as f32) * row_height;
    let bottom_spacer_px = (total_rows.saturating_sub(end_index) as f32) * row_height;

    VirtualWindow {
        start_index,
        end_index,
        total_rows,
        top_spacer_px,
        bottom_spacer_px,
        dataset_epoch,
        animate_transitions,
    }
}

/// 历史面板局部视图状态（零业务状态源，零磁盘 I/O）。
#[derive(Clone, Debug, PartialEq)]
pub struct HistoryPanelViewState {
    /// 当前面板形态（嵌入式/悬浮式）。
    pub mode: HistoryPanelMode,
    /// 当前已展开的分组节点标识集合。
    pub expanded_ids: BTreeSet<HistoryNodeId>,
    /// 悬浮形态拖拽偏移。
    pub floating_offset: FloatingOffset,
    /// 虚拟滚动当前纵向偏移（逻辑像素）。
    pub scroll_offset_y: f32,
    /// 显式声明的滚动持久化策略（默认 [`ScrollPersistence::Ephemeral`]）。
    pub scroll_persistence: ScrollPersistence,
    /// 上一次观察到的数据集代际号（用于检测切换并抑制 Ghost 动画）。
    pub last_dataset_epoch: Option<u64>,
    /// 虚拟滚动参数。
    pub virtual_config: VirtualScrollConfig,
    /// 悬浮形态钳制参数。
    pub floating_config: FloatingPlacementConfig,
    /// 可选搜索过滤词（大小写不敏感匹配 label / detail / scope_tag，BG-HP-07）。
    pub search_query: String,
    /// 当前键盘高亮/选中节点标识（BG-HP-07）。
    pub selected_node_id: Option<HistoryNodeId>,
}

impl Default for HistoryPanelViewState {
    fn default() -> Self {
        Self {
            mode: HistoryPanelMode::Embedded,
            expanded_ids: BTreeSet::new(),
            floating_offset: FloatingOffset::default(),
            scroll_offset_y: 0.0,
            scroll_persistence: ScrollPersistence::Ephemeral,
            last_dataset_epoch: None,
            virtual_config: VirtualScrollConfig::default(),
            floating_config: FloatingPlacementConfig::default(),
            search_query: String::new(),
            selected_node_id: None,
        }
    }
}

impl HistoryPanelViewState {
    /// 按指定形态创建默认历史面板视图状态。
    #[must_use]
    pub fn new(mode: HistoryPanelMode) -> Self {
        Self {
            mode,
            ..Self::default()
        }
    }

    /// 创建嵌入式历史面板视图状态。
    #[must_use]
    pub fn embedded() -> Self {
        Self::new(HistoryPanelMode::Embedded)
    }

    /// 创建悬浮式历史面板视图状态。
    #[must_use]
    pub fn floating() -> Self {
        Self::new(HistoryPanelMode::Floating)
    }

    /// 显式设置滚动持久化策略。
    #[must_use]
    pub fn with_scroll_persistence(mut self, persistence: ScrollPersistence) -> Self {
        self.scroll_persistence = persistence;
        self
    }

    /// 设置虚拟滚动配置。
    #[must_use]
    pub fn with_virtual_config(mut self, config: VirtualScrollConfig) -> Self {
        self.virtual_config = config;
        self
    }

    /// 设置悬浮钳制配置。
    #[must_use]
    pub fn with_floating_config(mut self, config: FloatingPlacementConfig) -> Self {
        self.floating_config = config;
        self
    }

    /// 判断指定分组节点当前是否处于展开状态。
    #[must_use]
    pub fn is_expanded(&self, node_id: &HistoryNodeId) -> bool {
        self.expanded_ids.contains(node_id)
    }

    /// 切换指定分组节点的展开/折叠状态，返回切换后的状态。
    pub fn toggle_group(&mut self, node_id: &HistoryNodeId) -> bool {
        if self.expanded_ids.remove(node_id) {
            false
        } else {
            self.expanded_ids.insert(node_id.clone());
            true
        }
    }

    /// 展开快照内全部包含子节点的分组，返回集合是否发生变化。
    pub fn expand_all(&mut self, snapshot: &HistoryTreeSnapshot) -> bool {
        let all_groups = snapshot.collect_group_ids();
        if self.expanded_ids == all_groups {
            false
        } else {
            self.expanded_ids = all_groups;
            true
        }
    }

    /// 折叠全部已展开分组，返回集合是否发生变化。
    pub fn collapse_all(&mut self) -> bool {
        if self.expanded_ids.is_empty() {
            false
        } else {
            self.expanded_ids.clear();
            true
        }
    }

    /// 按视口与安全区钳制并更新悬浮面板偏移，返回是否发生数值变化。
    pub fn set_floating_offset_clamped(
        &mut self,
        offset: FloatingOffset,
        viewport: ViewportSize,
    ) -> bool {
        let clamped = clamp_floating_offset(offset, viewport, &self.floating_config);
        if self.floating_offset == clamped {
            false
        } else {
            self.floating_offset = clamped;
            true
        }
    }

    /// 同步数据集代际号；若代际发生变化则归零滚动位置并返回 `true`（应抑制 Ghost 动画）。
    pub fn sync_dataset_epoch(&mut self, dataset_epoch: u64) -> bool {
        let changed = self.last_dataset_epoch != Some(dataset_epoch);
        if changed {
            self.scroll_offset_y = 0.0;
            self.last_dataset_epoch = Some(dataset_epoch);
        }
        changed
    }

    /// 基于当前视图状态计算虚拟滚动窗口。
    #[must_use]
    pub fn virtual_window(
        &self,
        total_rows: usize,
        viewport_height: f32,
        dataset_epoch: u64,
    ) -> VirtualWindow {
        compute_virtual_window(
            total_rows,
            self.scroll_offset_y,
            viewport_height,
            &self.virtual_config,
            dataset_epoch,
            self.last_dataset_epoch,
        )
    }

    /// 返回当前显式声明的滚动持久化策略。
    #[must_use]
    pub const fn scroll_persistence(&self) -> &ScrollPersistence {
        &self.scroll_persistence
    }

    /// 判断快照内全部可折叠分组是否均已展开（BG-HP-02/06）。
    #[must_use]
    pub fn are_all_groups_expanded(&self, snapshot: &HistoryTreeSnapshot) -> bool {
        let groups = snapshot.collect_group_ids();
        !groups.is_empty() && groups.iter().all(|id| self.expanded_ids.contains(id))
    }

    /// 判断当前是否没有任何分组处于展开状态（BG-HP-02/06）。
    #[must_use]
    pub fn are_all_groups_collapsed(&self, snapshot: &HistoryTreeSnapshot) -> bool {
        let groups = snapshot.collect_group_ids();
        groups.is_empty() || groups.iter().all(|id| !self.expanded_ids.contains(id))
    }

    /// 按当前 `search_query` 过滤展平后的可见行（Unicode 大小写不敏感，BG-HP-07）。
    #[must_use]
    pub fn filter_rows(
        &self,
        rows: Vec<super::model::HistoryFlatRow>,
    ) -> Vec<super::model::HistoryFlatRow> {
        let needle = self.search_query.trim().to_lowercase();
        if needle.is_empty() {
            return rows;
        }
        rows.into_iter()
            .filter(|row| {
                row.label.to_lowercase().contains(&needle)
                    || row
                        .detail
                        .as_deref()
                        .is_some_and(|d| d.to_lowercase().contains(&needle))
                    || row
                        .scope_tag
                        .as_deref()
                        .is_some_and(|t| t.to_lowercase().contains(&needle))
            })
            .collect()
    }

    /// 切换嵌入/悬浮形态，返回切换后的新形态（BG-HP-04）。
    pub fn toggle_mode(&mut self) -> HistoryPanelMode {
        self.mode = match self.mode {
            HistoryPanelMode::Embedded => HistoryPanelMode::Floating,
            HistoryPanelMode::Floating => HistoryPanelMode::Embedded,
        };
        self.mode
    }

    /// 定位至当前激活节点并同步 `scroll_offset_y` 与 `selected_node_id`（BG-HP-07）。
    pub fn locate_current(
        &mut self,
        snapshot: &HistoryTreeSnapshot,
        rows: &[super::model::HistoryFlatRow],
    ) -> Option<HistoryNodeId> {
        let active_id = snapshot.active_id.as_ref()?;
        let row_idx = rows.iter().position(|r| &r.node_id == active_id)?;
        let row_h =
            if self.virtual_config.row_height.is_finite() && self.virtual_config.row_height > 0.0 {
                self.virtual_config.row_height
            } else {
                DEFAULT_HISTORY_ROW_HEIGHT
            };
        self.scroll_offset_y = (row_idx as f32) * row_h;
        self.selected_node_id = Some(active_id.clone());
        Some(active_id.clone())
    }
}
