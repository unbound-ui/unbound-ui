//! 单滚动宿主虚拟化泳道表格（`DagTable`）：领域无关的 DAG 拓扑列表视图与交互状态机。
//!
//! 核心架构约束：
//! - **单滚动宿主零错位**：第 0 列独立冻结泳道列与其余数据列共享同一 [`FixedVirtualList`]（`f64` 高精度偏移）
//!   与 [`ScrollState`]，并通过 [`DagTableDesc::scroll_persistence`] 显式声明 [`ScrollPersistence`]（遵循 ADR-0062）；
//! - **冻结泳道列宽封顶与裁切**：自动推荐列宽封顶于 `min(viewport_width / 3.0, 240.0)`，支持拖拽表头调宽与列内裁剪；
//! - **纯色底板与双密度**：支持 Balanced `32px` 与 Compact `28px`，数据区强制 [`SurfaceStyle::Solid`] 纯色底板；
//! - **解析矢量描边与纵向合批**：仅使用 `quad_bezier_stroke` / `arc_stroke` / `polyline_stroke` / `dashed_line_stroke`
//!   解析原语；可见窗口内连续同泳道直通竖线执行纵向游程合并；高对比度模式线宽自动增至 `2.5px` 并保持 [`DagNodeGlyph`] 几何双编码；
//! - **Stable Shape 脏区友好**：每行悬停/选中/焦点态维持恒定 4 个行级背景/指示图元槽位（兼容 ADR-0107）；
//! - **解耦交互与事件**：[`DagTableState`] 以稳定 [`DagNodeId`] 为主键，支持单选/扩展多选与 6 类解耦事件。

use std::f32::consts::TAU;
use std::ops::Range;

use accesskit::Role;
use rustc_hash::{FxHashMap, FxHashSet};
use unbound_a11y::{A11yAction, A11yActions, A11yNode};
use unbound_dag_layout::{
    DagEdgeSegment, DagNodeGlyph, DagNodeId, DagRowLayout, EdgeStyle, LaneColorSlot, LaneIndex,
};
use unbound_gpu::data::{GpuClipNode, GpuPrimitiveInstance};
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::{SurfaceOverride, SurfaceStyle, Token};

use crate::primitive::{
    arc_stroke, circle, dashed_line_stroke, glyphs_with_opacity, polyline_stroke,
    quad_bezier_stroke, surface,
};
use crate::scroll::{
    ScrollBarDesc, ScrollPersistence, ScrollState, ScrollViewDesc, ScrollableArea, emit_scrollbar,
};
use crate::surface_chrome::SurfaceChrome;
use crate::switch::CONTROL_LAYER;
use crate::table::ColumnSpec;
use crate::virtual_views::FixedVirtualList;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// Balanced 密度行高（逻辑像素）。
pub const DAG_ROW_HEIGHT_BALANCED: f32 = 32.0;
/// Compact 密度行高（逻辑像素）。
pub const DAG_ROW_HEIGHT_COMPACT: f32 = 28.0;
/// Balanced 密度相邻泳道水平间距（逻辑像素）。
pub const DAG_LANE_PITCH_BALANCED: f32 = 14.0;
/// Compact 密度相邻泳道水平间距（逻辑像素）。
pub const DAG_LANE_PITCH_COMPACT: f32 = 12.0;
/// 常规主题下的拓扑连线宽度（逻辑像素）。
pub const DAG_STROKE_WIDTH_STANDARD: f32 = 2.0;
/// 高对比度主题下的拓扑连线宽度（逻辑像素）。
pub const DAG_STROKE_WIDTH_HIGH_CONTRAST: f32 = 2.5;
/// 常规节点几何半径（逻辑像素）。
pub const DAG_NODE_RADIUS_STANDARD: f32 = 3.5;
/// 第 0 列冻结泳道列自动推荐宽度硬封顶（逻辑像素）。
pub const DAG_LANE_COLUMN_AUTO_MAX_WIDTH: f32 = 240.0;
/// 第 0 列冻结泳道列默认最小宽度（逻辑像素）。
pub const DAG_LANE_COLUMN_MIN_WIDTH: f32 = 48.0;
/// 第 0 列冻结泳道列左右基础内边距（逻辑像素）。
pub const DAG_LANE_COLUMN_PADDING_X: f32 = 12.0;
/// 每行 Stable Shape 恒定行级装饰图元数量（底板 + 状态叠层 + 左侧选中条 + 1px 底分隔线）。
pub const DAG_ROW_CHROME_PRIMITIVE_COUNT: usize = 4;

const DAG_LANE_RESIZE_HIT_MASK: u64 = 0xDA60_0000_0000_0001;
const DAG_ROW_HIT_BASE_MASK: u64 = 0xDA61_0000_0000_0000;

/// 生成第 0 列泳道列宽拖拽手柄的子命中节点标识。
#[must_use]
pub const fn dag_lane_resize_node(owner: u64) -> u64 {
    owner ^ DAG_LANE_RESIZE_HIT_MASK
}

/// 生成指定行索引的子命中节点标识。
#[must_use]
pub const fn dag_row_node(owner: u64, row_index: usize) -> u64 {
    owner ^ DAG_ROW_HIT_BASE_MASK ^ (row_index as u64)
}

/// 泳道表格视觉密度档位。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DagTableDensity {
    /// 默认均衡密度：行高 `32px`，泳道间距 `14px`。
    #[default]
    Balanced,
    /// 紧凑密度：行高 `28px`，泳道间距 `12px`。
    Compact,
}

impl DagTableDensity {
    /// 返回该密度档位对应的统一行高（逻辑像素）。
    #[must_use]
    pub const fn row_height(self) -> f32 {
        match self {
            Self::Balanced => DAG_ROW_HEIGHT_BALANCED,
            Self::Compact => DAG_ROW_HEIGHT_COMPACT,
        }
    }

    /// 返回该密度档位对应的泳道水平中心间距（逻辑像素）。
    #[must_use]
    pub const fn lane_pitch(self) -> f32 {
        match self {
            Self::Balanced => DAG_LANE_PITCH_BALANCED,
            Self::Compact => DAG_LANE_PITCH_COMPACT,
        }
    }

    /// 返回该密度档位对应的节点几何半径（逻辑像素）。
    #[must_use]
    pub const fn node_radius(self) -> f32 {
        DAG_NODE_RADIUS_STANDARD
    }
}

/// 选区交互模式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SelectionMode {
    /// 单选模式：同时仅允许选中单行。
    Single,
    /// 扩展多选模式：支持单击、主修饰键（`Ctrl`/`Cmd`）切换多选与 `Shift` 区间连选。
    #[default]
    Extended,
}

/// 行级文本视觉强调级别（领域无关）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum RowEmphasis {
    /// 常规正文强调。
    #[default]
    Normal,
    /// 加粗突出（如当前活动项或焦点锚点行）。
    Bold,
    /// 弱化灰显（如虚拟占位项、次要项或历史归档项）。
    Muted,
}

impl RowEmphasis {
    /// 返回该强调级别对应的文本颜色令牌。
    #[must_use]
    pub const fn text_token(self) -> Token {
        match self {
            Self::Normal | Self::Bold => Token::TEXT_PRIMARY,
            Self::Muted => Token::TEXT_SECONDARY,
        }
    }

    /// 返回该强调级别对应的文本不透明度。
    #[must_use]
    pub const fn text_opacity(self) -> f32 {
        match self {
            Self::Normal | Self::Bold => 1.0,
            Self::Muted => 0.72,
        }
    }

    /// 是否需要加粗字重。
    #[must_use]
    pub const fn is_bold(self) -> bool {
        matches!(self, Self::Bold)
    }
}

/// 点击或键盘导航时的修饰键状态。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct SelectionModifiers {
    /// 主平台多选修饰键（Windows/Linux 为 `Ctrl`，macOS 为 `Cmd`）。
    pub primary: bool,
    /// 区间连选修饰键（`Shift`）。
    pub shift: bool,
}

impl SelectionModifiers {
    /// 无修饰键。
    pub const NONE: Self = Self {
        primary: false,
        shift: false,
    };

    /// 仅按下主多选修饰键（`Ctrl`/`Cmd`）。
    pub const PRIMARY: Self = Self {
        primary: true,
        shift: false,
    };

    /// 仅按下 `Shift` 区间连选修饰键。
    pub const SHIFT: Self = Self {
        primary: false,
        shift: true,
    };
}

/// [`DagTableState`] 向上层发出的 6 类解耦交互事件。
#[derive(Clone, Debug, PartialEq)]
pub enum DagTableEvent {
    /// 单击某一行。
    RowClicked {
        /// 视觉行索引。
        row_index: usize,
        /// 跨帧稳定的逻辑节点标识。
        node_id: DagNodeId,
    },
    /// 双击某一行。
    RowDoubleClicked {
        /// 视觉行索引。
        row_index: usize,
        /// 跨帧稳定的逻辑节点标识。
        node_id: DagNodeId,
    },
    /// 选区集合或焦点行发生变化。
    SelectionChanged {
        /// 当前全部已选中的节点标识（按列表行序稳定排列）。
        selected: Vec<DagNodeId>,
        /// 当前焦点节点标识。
        focused: Option<DagNodeId>,
    },
    /// 请求在指定坐标弹出某行的上下文菜单。
    RowContextMenuRequested {
        /// 视觉行索引。
        row_index: usize,
        /// 跨帧稳定的逻辑节点标识。
        node_id: DagNodeId,
        /// 指针触发位置（逻辑像素）。
        position: Vec2,
    },
    /// 悬停行发生变化。
    RowHoverChanged {
        /// 新悬停节点标识（移出时为 `None`）。
        hovered: Option<DagNodeId>,
    },
    /// 滚动接近列表末尾（供调用方触发增量分页加载）。
    ScrollNearEnd {
        /// 当前可见窗口结束行索引（开区间）。
        visible_end: usize,
        /// 当前已知总行数。
        total_rows: usize,
        /// 距离末尾剩余行数。
        remaining_rows: usize,
    },
}

/// 根据活跃最大泳道数、密度与视口宽度计算第 0 列冻结泳道列的自动推荐宽度。
///
/// 严格封顶于 `min(viewport_width / 3.0, 240.0)`，保证主数据列始终保留充足可读空间。
#[must_use]
pub fn recommended_lane_column_width(
    max_lanes: u16,
    density: DagTableDensity,
    viewport_width: f32,
) -> f32 {
    if !viewport_width.is_finite() || viewport_width <= 0.0 {
        return 0.0;
    }
    let cap = (viewport_width / 3.0).min(DAG_LANE_COLUMN_AUTO_MAX_WIDTH);
    let lanes = f32::from(max_lanes.max(1));
    let natural = DAG_LANE_COLUMN_PADDING_X * 2.0 + lanes * density.lane_pitch();
    natural.clamp(DAG_LANE_COLUMN_MIN_WIDTH.min(cap), cap)
}

/// 单滚动宿主虚拟化泳道表格的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct DagTableDesc {
    /// 整个表格外框矩形（包含固定表头与数据主体区）。
    pub rect: Rect,
    /// 无障碍名称。
    pub label: String,
    /// 第 0 列独立冻结泳道列的表头标题（默认 `"Graph"`）。
    pub lane_column_title: String,
    /// 数据列规格（位于第 0 列冻结泳道列右侧，复用 [`ColumnSpec`] 模型）。
    pub data_columns: Vec<ColumnSpec>,
    /// 视觉密度档位（Balanced `32px` / Compact `28px`）。
    pub density: DagTableDensity,
    /// 固定表头高度（逻辑像素，默认 `32.0`）。
    pub header_height: f32,
    /// 第 0 列泳道列拖拽调宽最小下限（逻辑像素，默认 `48.0`）。
    pub lane_column_min_width: f32,
    /// 第 0 列泳道列拖拽调宽最大上限（逻辑像素，默认 `480.0`；自动推荐仍封顶 `min(viewport/3, 240)`）。
    pub lane_column_max_width: f32,
    /// 显式滚动持久化策略（遵循 ADR-0062，严禁隐式绕过）。
    pub scroll_persistence: ScrollPersistence,
    /// 选区模式（单选或扩展多选）。
    pub selection_mode: SelectionMode,
    /// 是否处于高对比度模式（启用后线宽自动增至 `2.5px` 并强化几何双编码）。
    pub high_contrast: bool,
    /// 是否启用透明背景模式（跟随窗口 Mica/云雾背景；高对比度模式下强制回退为实底）。
    pub transparent_background: bool,
    /// 触发 [`DagTableEvent::ScrollNearEnd`] 的距底剩余行阈值（默认 `20`）。
    pub near_end_threshold_rows: usize,
    /// 虚拟列表上下过扫描缓冲行数（默认 `2`）。
    pub overscan_rows: usize,
    /// 绘制深度键。
    pub z: u16,
}

impl DagTableDesc {
    /// 构造泳道表格描述符（强制显式声明 `scroll_persistence` 以满足 ADR-0062）。
    #[must_use]
    pub fn new(
        rect: Rect,
        data_columns: Vec<ColumnSpec>,
        scroll_persistence: ScrollPersistence,
    ) -> Self {
        Self {
            rect,
            label: String::new(),
            lane_column_title: "Graph".to_owned(),
            data_columns,
            density: DagTableDensity::Balanced,
            header_height: 32.0,
            lane_column_min_width: DAG_LANE_COLUMN_MIN_WIDTH,
            lane_column_max_width: 480.0,
            scroll_persistence,
            selection_mode: SelectionMode::Extended,
            high_contrast: false,
            transparent_background: false,
            near_end_threshold_rows: 20,
            overscan_rows: 2,
            z: 640,
        }
    }

    /// 设置无障碍名称。
    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// 设置第 0 列冻结泳道列的表头标题。
    #[must_use]
    pub fn with_lane_column_title(mut self, title: impl Into<String>) -> Self {
        self.lane_column_title = title.into();
        self
    }

    /// 设置视觉密度档位（Balanced `32px` / Compact `28px`）。
    #[must_use]
    pub const fn with_density(mut self, density: DagTableDensity) -> Self {
        self.density = density;
        self
    }

    /// 设置选区交互模式。
    #[must_use]
    pub const fn with_selection_mode(mut self, mode: SelectionMode) -> Self {
        self.selection_mode = mode;
        self
    }

    /// 设置是否启用高对比度双编码与 `2.5px` 加粗线宽。
    #[must_use]
    pub const fn with_high_contrast(mut self, high_contrast: bool) -> Self {
        self.high_contrast = high_contrast;
        self
    }

    /// 设置是否启用透明背景模式（跟随窗口 Mica/云雾背景；高对比度模式下强制回退为实底）。
    #[must_use]
    pub const fn with_transparent_background(mut self, transparent: bool) -> Self {
        self.transparent_background = transparent;
        self
    }

    /// 设置触发 `ScrollNearEnd` 的剩余行数阈值。
    #[must_use]
    pub const fn with_near_end_threshold_rows(mut self, rows: usize) -> Self {
        self.near_end_threshold_rows = rows;
        self
    }

    /// 设置绘制深度键。
    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    /// 返回当前生效的连线描边宽度（常规 `2.0px`，高对比度 `2.5px`）。
    #[must_use]
    pub const fn stroke_width(&self) -> f32 {
        if self.high_contrast {
            DAG_STROKE_WIDTH_HIGH_CONTRAST
        } else {
            DAG_STROKE_WIDTH_STANDARD
        }
    }

    /// 返回当前密度对应的单行高度。
    #[must_use]
    pub const fn row_height(&self) -> f32 {
        self.density.row_height()
    }

    /// 返回固定表头区域矩形。
    #[must_use]
    pub fn header_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x,
            self.rect.origin.y,
            self.rect.size.x,
            self.header_height.min(self.rect.size.y).max(0.0),
        )
    }

    /// 返回数据主体视口矩形（位于固定表头下方，由单滚动宿主驱动）。
    #[must_use]
    pub fn body_rect(&self) -> Rect {
        let header_h = self.header_height.min(self.rect.size.y).max(0.0);
        Rect::new(
            self.rect.origin.x,
            self.rect.origin.y + header_h,
            self.rect.size.x,
            (self.rect.size.y - header_h).max(0.0),
        )
    }

    /// 构造共享的 `f64` 高精度固定行高虚拟列表几何模型。
    #[must_use]
    pub fn virtual_list(&self, total_rows: usize) -> FixedVirtualList {
        FixedVirtualList::new(total_rows, self.row_height())
    }

    /// 计算第 `row_index` 行在给定 `scroll_y_f64` 偏移下的完整屏幕矩形（泳道列与数据列共用此精确 Y 坐标）。
    #[must_use]
    pub fn row_rect(&self, row_index: usize, scroll_y_f64: f64) -> Rect {
        let body = self.body_rect();
        let vlist = self.virtual_list(row_index.saturating_add(1));
        let top = f64::from(body.origin.y) + vlist.item_offset_f64(row_index) - scroll_y_f64;
        Rect::new(body.origin.x, top as f32, body.size.x, self.row_height())
    }

    /// 计算第 0 列冻结泳道列的主体区域矩形（同时作为超宽泳道列内裁剪边界）。
    #[must_use]
    pub fn lane_column_body_rect(&self, lane_col_width: f32) -> Rect {
        let body = self.body_rect();
        let w = lane_col_width.clamp(0.0, body.size.x);
        Rect::new(body.origin.x, body.origin.y, w, body.size.y)
    }

    /// 计算指定行在第 0 列冻结泳道列内的精确单元格矩形。
    #[must_use]
    pub fn lane_cell_rect(&self, row_index: usize, scroll_y_f64: f64, lane_col_width: f32) -> Rect {
        let row = self.row_rect(row_index, scroll_y_f64);
        let w = lane_col_width.clamp(0.0, row.size.x);
        Rect::new(row.origin.x, row.origin.y, w, row.size.y)
    }

    /// 计算指定行在第 `data_col_index` 数据列内的精确单元格矩形。
    #[must_use]
    pub fn data_cell_rect(
        &self,
        row_index: usize,
        data_col_index: usize,
        scroll_y_f64: f64,
        lane_col_width: f32,
    ) -> Option<Rect> {
        let col = self.data_columns.get(data_col_index)?;
        let row = self.row_rect(row_index, scroll_y_f64);
        let prefix_w: f32 = self.data_columns[..data_col_index]
            .iter()
            .map(|spec| spec.width)
            .sum();
        let x = row.origin.x + lane_col_width.clamp(0.0, row.size.x) + prefix_w;
        Some(Rect::new(x, row.origin.y, col.width, row.size.y))
    }

    /// 返回包含第 0 列冻结泳道列与所有数据列的统一 [`ColumnSpec`] 视图。
    #[must_use]
    pub fn effective_columns(&self, lane_col_width: f32) -> Vec<ColumnSpec> {
        let mut cols = Vec::with_capacity(1 + self.data_columns.len());
        let mut lane_col = ColumnSpec::new(self.lane_column_title.clone(), lane_col_width)
            .frozen()
            .min_width(self.lane_column_min_width);
        lane_col.sortable = false;
        cols.push(lane_col);
        cols.extend(self.data_columns.iter().cloned());
        cols
    }
}

/// 单个可见行的渲染输入（由调用方结合 [`DagRowLayout`] 与已塑形字形组装）。
#[derive(Clone, Copy, Debug)]
pub struct DagTableRow<'a> {
    /// 列表中的绝对行索引。
    pub index: usize,
    /// 来自 `unbound-dag-layout` 的预计算行级泳道布局切片。
    pub layout: &'a DagRowLayout,
    /// 行级文本视觉强调级别。
    pub emphasis: RowEmphasis,
    /// 调用方已定位的数据列文本字形切片。
    pub cell_glyphs: &'a [GlyphQuad],
}

/// 单滚动宿主泳道表格交互状态机（以稳定 [`DagNodeId`] 为选区、焦点与悬停主键）。
#[derive(Clone, Debug)]
pub struct DagTableState {
    scroll: ScrollState,
    scroll_y_f64: f64,
    selected: FxHashSet<DagNodeId>,
    anchor: Option<DagNodeId>,
    focused: Option<DagNodeId>,
    hovered: Option<DagNodeId>,
    lane_column_width_override: Option<f32>,
    lane_resize_drag: Option<(f32, f32)>,
    lane_scroll_x: f32,
    total_rows: usize,
    near_end_notified_total: Option<usize>,
}

impl Default for DagTableState {
    fn default() -> Self {
        Self::new()
    }
}

impl DagTableState {
    /// 创建默认初始状态。
    #[must_use]
    pub fn new() -> Self {
        Self {
            scroll: ScrollState::new(),
            scroll_y_f64: 0.0,
            selected: FxHashSet::default(),
            anchor: None,
            focused: None,
            hovered: None,
            lane_column_width_override: None,
            lane_resize_drag: None,
            lane_scroll_x: 0.0,
            total_rows: 0,
            near_end_notified_total: None,
        }
    }

    /// 返回底层共享 [`ScrollState`] 引用。
    #[must_use]
    pub const fn scroll_state(&self) -> &ScrollState {
        &self.scroll
    }

    /// 返回当前 `f64` 高精度纵向滚动偏移。
    #[must_use]
    pub const fn scroll_y_f64(&self) -> f64 {
        self.scroll_y_f64
    }

    /// 返回当前可见行索引区间（由共享 [`FixedVirtualList`] 以 `f64` 精度计算）。
    #[must_use]
    pub fn visible_range(&self, desc: &DagTableDesc, total_rows: usize) -> Range<usize> {
        let body_h = f64::from(desc.body_rect().size.y);
        desc.virtual_list(total_rows).visible_range_f64(
            self.scroll_y_f64,
            body_h,
            desc.overscan_rows,
        )
    }

    /// 返回第 0 列冻结泳道列的当前有效宽度（优先使用拖拽覆盖值，否则按自动推荐封顶计算）。
    #[must_use]
    pub fn lane_column_width(&self, desc: &DagTableDesc, max_lanes: u16) -> f32 {
        if let Some(override_w) = self.lane_column_width_override {
            override_w.clamp(desc.lane_column_min_width, desc.lane_column_max_width)
        } else {
            recommended_lane_column_width(max_lanes, desc.density, desc.rect.size.x)
        }
    }

    /// 开始拖拽第 0 列泳道列右边缘调宽。
    pub fn begin_lane_resize(&mut self, pointer_x: f32, current_width: f32) {
        self.lane_resize_drag = Some((pointer_x, current_width));
    }

    /// 更新第 0 列泳道列拖拽宽度；返回宽度是否发生变化。
    pub fn update_lane_resize(&mut self, desc: &DagTableDesc, pointer_x: f32) -> bool {
        let Some((origin_x, start_w)) = self.lane_resize_drag else {
            return false;
        };
        let next = (start_w + pointer_x - origin_x)
            .clamp(desc.lane_column_min_width, desc.lane_column_max_width);
        let changed = self
            .lane_column_width_override
            .is_none_or(|prev| (prev - next).abs() > f32::EPSILON);
        self.lane_column_width_override = Some(next);
        changed
    }

    /// 结束第 0 列泳道列拖拽调宽。
    pub fn end_lane_resize(&mut self) {
        self.lane_resize_drag = None;
    }

    /// 重置第 0 列泳道列为自动推荐宽度。
    pub fn reset_lane_column_width(&mut self) {
        self.lane_column_width_override = None;
    }

    /// 是否正在拖拽调整第 0 列泳道列宽。
    #[must_use]
    pub const fn is_resizing_lane_column(&self) -> bool {
        self.lane_resize_drag.is_some()
    }

    /// 设置第 0 列超宽泳道的列内水平偏移量（非负，逻辑像素）。
    pub fn set_lane_scroll_x(&mut self, offset_x: f32) {
        self.lane_scroll_x = if offset_x.is_finite() {
            offset_x.max(0.0)
        } else {
            0.0
        };
    }

    /// 返回第 0 列超宽泳道的列内水平偏移量。
    #[must_use]
    pub const fn lane_scroll_x(&self) -> f32 {
        self.lane_scroll_x
    }

    /// 返回已选中节点集合。
    #[must_use]
    pub const fn selected(&self) -> &FxHashSet<DagNodeId> {
        &self.selected
    }

    /// 判断指定逻辑节点是否处于选中状态。
    #[must_use]
    pub fn is_selected(&self, id: DagNodeId) -> bool {
        self.selected.contains(&id)
    }

    /// 返回当前焦点节点标识。
    #[must_use]
    pub const fn focused(&self) -> Option<DagNodeId> {
        self.focused
    }

    /// 返回当前悬停节点标识。
    #[must_use]
    pub const fn hovered(&self) -> Option<DagNodeId> {
        self.hovered
    }

    /// 返回当前区间连选锚点节点标识。
    #[must_use]
    pub const fn anchor(&self) -> Option<DagNodeId> {
        self.anchor
    }

    /// 清空全部选区与锚点。
    pub fn clear_selection(&mut self) {
        self.selected.clear();
        self.anchor = None;
    }

    /// 按 `delta_y` 像素增量滚动（`f64` 高精度），并在接近末尾时产出 [`DagTableEvent::ScrollNearEnd`]。
    pub fn scroll_by_f64(
        &mut self,
        desc: &DagTableDesc,
        total_rows: usize,
        delta_y: f64,
    ) -> Option<DagTableEvent> {
        self.jump_to_offset_f64(desc, total_rows, self.scroll_y_f64 + delta_y)
    }

    /// 直接跳转到指定 `f64` 纵向滚动偏移（同步更新共享 [`ScrollState`]），并检测是否触发 `ScrollNearEnd`。
    pub fn jump_to_offset_f64(
        &mut self,
        desc: &DagTableDesc,
        total_rows: usize,
        offset_y: f64,
    ) -> Option<DagTableEvent> {
        self.total_rows = total_rows;
        let body = desc.body_rect();
        let vlist = desc.virtual_list(total_rows);
        let total_h = vlist.total_height_f64();
        let max_scroll = (total_h - f64::from(body.size.y)).max(0.0);
        let clamped = if offset_y.is_finite() {
            offset_y.clamp(0.0, max_scroll)
        } else {
            0.0
        };
        self.scroll_y_f64 = clamped;

        let view = ScrollViewDesc::new(body, Vec2::new(body.size.x, total_h as f32));
        self.scroll.jump_to(&view, Vec2::new(0.0, clamped as f32));

        self.check_scroll_near_end(desc, total_rows)
    }

    /// 检测当前滚动位置是否接近列表末尾，避免对同一 `total_rows` 重复刷屏触发。
    fn check_scroll_near_end(
        &mut self,
        desc: &DagTableDesc,
        total_rows: usize,
    ) -> Option<DagTableEvent> {
        if total_rows == 0 {
            self.near_end_notified_total = None;
            return None;
        }
        let visible = self.visible_range(desc, total_rows);
        let remaining = total_rows.saturating_sub(visible.end);
        if remaining <= desc.near_end_threshold_rows {
            if self.near_end_notified_total != Some(total_rows) {
                self.near_end_notified_total = Some(total_rows);
                return Some(DagTableEvent::ScrollNearEnd {
                    visible_end: visible.end,
                    total_rows,
                    remaining_rows: remaining,
                });
            }
        } else {
            self.near_end_notified_total = None;
        }
        None
    }

    /// 更新悬停节点；状态变更时发出 [`DagTableEvent::RowHoverChanged`]。
    pub fn set_hovered(&mut self, hovered: Option<DagNodeId>) -> Option<DagTableEvent> {
        if self.hovered == hovered {
            return None;
        }
        self.hovered = hovered;
        Some(DagTableEvent::RowHoverChanged { hovered })
    }

    /// 按列表行序收集当前已选中的节点列表，保证事件输出顺序稳定。
    fn ordered_selection(&self, ordered_ids: &[DagNodeId]) -> Vec<DagNodeId> {
        ordered_ids
            .iter()
            .copied()
            .filter(|id| self.selected.contains(id))
            .collect()
    }

    /// 处理单击某一行，依据 [`SelectionMode`] 与修饰键更新选区并发出对应事件。
    pub fn click_row(
        &mut self,
        ordered_ids: &[DagNodeId],
        row_index: usize,
        modifiers: SelectionModifiers,
        mode: SelectionMode,
    ) -> Vec<DagTableEvent> {
        let Some(&node_id) = ordered_ids.get(row_index) else {
            return Vec::new();
        };

        let prev_selected = self.selected.clone();
        let prev_focused = self.focused;

        match mode {
            SelectionMode::Single => {
                self.selected.clear();
                self.selected.insert(node_id);
                self.anchor = Some(node_id);
                self.focused = Some(node_id);
            }
            SelectionMode::Extended => {
                if modifiers.shift {
                    let anchor_idx = self
                        .anchor
                        .and_then(|aid| ordered_ids.iter().position(|&id| id == aid))
                        .unwrap_or(row_index);
                    let lo = anchor_idx.min(row_index);
                    let hi = anchor_idx.max(row_index);
                    if !modifiers.primary {
                        self.selected.clear();
                    }
                    for &id in &ordered_ids[lo..=hi] {
                        self.selected.insert(id);
                    }
                    self.focused = Some(node_id);
                    if self.anchor.is_none() {
                        self.anchor = Some(node_id);
                    }
                } else if modifiers.primary {
                    if !self.selected.remove(&node_id) {
                        self.selected.insert(node_id);
                    }
                    self.anchor = Some(node_id);
                    self.focused = Some(node_id);
                } else {
                    self.selected.clear();
                    self.selected.insert(node_id);
                    self.anchor = Some(node_id);
                    self.focused = Some(node_id);
                }
            }
        }

        let mut events = vec![DagTableEvent::RowClicked { row_index, node_id }];
        if self.selected != prev_selected || self.focused != prev_focused {
            events.push(DagTableEvent::SelectionChanged {
                selected: self.ordered_selection(ordered_ids),
                focused: self.focused,
            });
        }
        events
    }

    /// 处理双击某一行，发出 [`DagTableEvent::RowDoubleClicked`]。
    #[must_use]
    pub fn double_click_row(
        &mut self,
        ordered_ids: &[DagNodeId],
        row_index: usize,
    ) -> Option<DagTableEvent> {
        let &node_id = ordered_ids.get(row_index)?;
        self.focused = Some(node_id);
        Some(DagTableEvent::RowDoubleClicked { row_index, node_id })
    }

    /// 处理右键请求某行上下文菜单（若该行尚未选中则切换为单选该行），并发出对应事件。
    pub fn context_menu_row(
        &mut self,
        ordered_ids: &[DagNodeId],
        row_index: usize,
        position: Vec2,
        mode: SelectionMode,
    ) -> Vec<DagTableEvent> {
        let Some(&node_id) = ordered_ids.get(row_index) else {
            return Vec::new();
        };
        let mut events = Vec::new();
        if !self.selected.contains(&node_id) {
            let prev_selected = self.selected.clone();
            let prev_focused = self.focused;
            match mode {
                SelectionMode::Single | SelectionMode::Extended => {
                    self.selected.clear();
                    self.selected.insert(node_id);
                    self.anchor = Some(node_id);
                    self.focused = Some(node_id);
                }
            }
            if self.selected != prev_selected || self.focused != prev_focused {
                events.push(DagTableEvent::SelectionChanged {
                    selected: self.ordered_selection(ordered_ids),
                    focused: self.focused,
                });
            }
        }
        events.push(DagTableEvent::RowContextMenuRequested {
            row_index,
            node_id,
            position,
        });
        events
    }

    /// 键盘上下导航（支持 `↑`/`↓` 与 `Shift+↑`/`Shift+↓` 区间连选）。
    pub fn move_focus(
        &mut self,
        ordered_ids: &[DagNodeId],
        delta: isize,
        extend_selection: bool,
        mode: SelectionMode,
    ) -> Vec<DagTableEvent> {
        if ordered_ids.is_empty() {
            return Vec::new();
        }
        let current_idx = self
            .focused
            .and_then(|fid| ordered_ids.iter().position(|&id| id == fid))
            .unwrap_or(0);
        let max_idx = ordered_ids.len() - 1;
        let next_idx = if delta < 0 {
            current_idx.saturating_sub(delta.unsigned_abs())
        } else {
            current_idx.saturating_add(delta as usize).min(max_idx)
        };
        let target_id = ordered_ids[next_idx];

        let prev_selected = self.selected.clone();
        let prev_focused = self.focused;

        match (mode, extend_selection) {
            (SelectionMode::Extended, true) => {
                let anchor_idx = self
                    .anchor
                    .and_then(|aid| ordered_ids.iter().position(|&id| id == aid))
                    .unwrap_or(current_idx);
                if self.anchor.is_none() {
                    self.anchor = Some(ordered_ids[anchor_idx]);
                }
                let lo = anchor_idx.min(next_idx);
                let hi = anchor_idx.max(next_idx);
                self.selected.clear();
                for &id in &ordered_ids[lo..=hi] {
                    self.selected.insert(id);
                }
                self.focused = Some(target_id);
            }
            _ => {
                self.selected.clear();
                self.selected.insert(target_id);
                self.anchor = Some(target_id);
                self.focused = Some(target_id);
            }
        }

        if self.selected != prev_selected || self.focused != prev_focused {
            vec![DagTableEvent::SelectionChanged {
                selected: self.ordered_selection(ordered_ids),
                focused: self.focused,
            }]
        } else {
            Vec::new()
        }
    }

    /// 构造宿主在 `body_rect()` 内的垂直叠加滚动条描述符。
    #[must_use]
    pub fn scrollbar_desc(&self, desc: &DagTableDesc, total_rows: usize) -> ScrollBarDesc {
        let body = desc.body_rect();
        let total_h = desc.virtual_list(total_rows).total_height();
        ScrollBarDesc::vertical(body, total_h, self.scroll.offset().y)
    }
}

/// 可见窗口内纵向游程合并后的直通竖线片段。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct MergedPassThroughRun {
    /// 所属泳道索引。
    pub lane: LaneIndex,
    /// 泳道颜色槽位。
    pub color: LaneColorSlot,
    /// 线型样式。
    pub style: EdgeStyle,
    /// 起始行索引（含）。
    pub start_row: usize,
    /// 结束行索引（含）。
    pub end_row: usize,
}

type RunKey = (LaneIndex, LaneColorSlot, EdgeStyle);

/// [`merge_passthrough_runs_into`] 的可复用暂存缓冲，用于消除可见窗口每帧游程合并时的循环内堆分配。
#[derive(Default, Debug)]
pub struct DagPassthroughScratch {
    active: FxHashMap<RunKey, (usize, usize)>,
    seen_this_row: FxHashSet<RunKey>,
}

impl DagPassthroughScratch {
    /// 创建空暂存缓冲。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

/// 对可见行序列中的连续同泳道直通竖线（[`DagEdgeSegment::PassThrough`]）执行纵向游程合并，
/// 并写入调用方复用的 `out` 缓冲区。
///
/// 当相邻可见行（`row.index == prev_row.index + 1`）在同一 `(lane, color, style)` 均存在
/// `PassThrough` 时，将其合并为单条跨行竖线，消除行间接缝并显著压缩 GPU 图元数量。
/// 循环内部复用 `scratch.seen_this_row` 与 `active.retain(...)`，零循环内堆分配。
pub fn merge_passthrough_runs_into(
    rows: &[DagTableRow<'_>],
    scratch: &mut DagPassthroughScratch,
    out: &mut Vec<MergedPassThroughRun>,
) {
    scratch.active.clear();
    scratch.seen_this_row.clear();
    out.clear();
    let mut prev_row_index: Option<usize> = None;

    for row in rows {
        let contiguous = prev_row_index.is_some_and(|prev| row.index == prev + 1);
        if !contiguous {
            for ((lane, color, style), (start_row, end_row)) in scratch.active.drain() {
                out.push(MergedPassThroughRun {
                    lane,
                    color,
                    style,
                    start_row,
                    end_row,
                });
            }
        }

        scratch.seen_this_row.clear();
        for &seg in &row.layout.segments {
            if let DagEdgeSegment::PassThrough { lane, color, style } = seg {
                let key = (lane, color, style);
                scratch.seen_this_row.insert(key);
                scratch
                    .active
                    .entry(key)
                    .and_modify(|(_, end_row)| *end_row = row.index)
                    .or_insert((row.index, row.index));
            }
        }

        // 原地结算本行中断的活跃游程，避免每行分配临时 Vec。
        scratch
            .active
            .retain(|&(lane, color, style), &mut (start_row, end_row)| {
                if scratch.seen_this_row.contains(&(lane, color, style)) {
                    true
                } else {
                    out.push(MergedPassThroughRun {
                        lane,
                        color,
                        style,
                        start_row,
                        end_row,
                    });
                    false
                }
            });

        prev_row_index = Some(row.index);
    }

    for ((lane, color, style), (start_row, end_row)) in scratch.active.drain() {
        out.push(MergedPassThroughRun {
            lane,
            color,
            style,
            start_row,
            end_row,
        });
    }

    out.sort_by_key(|run| (run.lane, run.start_row, run.end_row));
}

/// 对可见行序列中的连续同泳道直通竖线（[`DagEdgeSegment::PassThrough`]）执行纵向游程合并。
///
/// 当相邻可见行（`row.index == prev_row.index + 1`）在同一 `(lane, color, style)` 均存在
/// `PassThrough` 时，将其合并为单条跨行竖线，消除行间接缝并显著压缩 GPU 图元数量。
#[must_use]
pub fn merge_passthrough_runs(rows: &[DagTableRow<'_>]) -> Vec<MergedPassThroughRun> {
    let mut scratch = DagPassthroughScratch::default();
    let mut completed = Vec::new();
    merge_passthrough_runs_into(rows, &mut scratch, &mut completed);
    completed
}

/// 计算指定泳道索引在泳道列内的中心 X 坐标（计入列内水平滚动偏移）。
#[inline]
fn lane_center_x(lane_col_x: f32, lane_scroll_x: f32, pitch: f32, lane: LaneIndex) -> f32 {
    lane_col_x + DAG_LANE_COLUMN_PADDING_X + (f32::from(lane.raw()) + 0.5) * pitch - lane_scroll_x
}

/// 使用对称二段解析二次贝塞尔曲线绘制从 `start` 到 `end` 的平滑 S 形弯道（严格无点绘）。
#[expect(
    clippy::too_many_arguments,
    reason = "analytic curve emitter passes geometry endpoints, style and primitive buffers directly"
)]
fn emit_s_curve_segment(
    start: [f32; 2],
    end: [f32; 2],
    thickness: f32,
    color: Token,
    style: EdgeStyle,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<unbound_gpu::data::GpuPayload>,
) {
    let mid = [(start[0] + end[0]) * 0.5, (start[1] + end[1]) * 0.5];
    let c1 = [start[0], mid[1]];
    let c2 = [end[0], mid[1]];

    match style {
        EdgeStyle::Solid => {
            quad_bezier_stroke(
                start, c1, mid, thickness, color, 1.0, z, primitives, payloads,
            );
            quad_bezier_stroke(mid, c2, end, thickness, color, 1.0, z, primitives, payloads);
        }
        EdgeStyle::Dashed => {
            // 对两段二次贝塞尔各做固定位置 de Casteljau 截断发射，保持纯解析曲线且无循环贴点。
            let (a0, a1, a2) = sub_quad_bezier(start, c1, mid, 0.0, 0.72);
            quad_bezier_stroke(a0, a1, a2, thickness, color, 0.9, z, primitives, payloads);
            let (b0, b1, b2) = sub_quad_bezier(mid, c2, end, 0.28, 1.0);
            quad_bezier_stroke(b0, b1, b2, thickness, color, 0.9, z, primitives, payloads);
        }
    }
}

/// 计算二次贝塞尔曲线在参数区间 `[t0, t1]` 上的解析子曲线控制点。
fn sub_quad_bezier(
    p0: [f32; 2],
    p1: [f32; 2],
    p2: [f32; 2],
    t0: f32,
    t1: f32,
) -> ([f32; 2], [f32; 2], [f32; 2]) {
    let eval = |t: f32| -> [f32; 2] {
        let u = 1.0 - t;
        [
            u * u * p0[0] + 2.0 * u * t * p1[0] + t * t * p2[0],
            u * u * p0[1] + 2.0 * u * t * p1[1] + t * t * p2[1],
        ]
    };
    let deriv = |t: f32| -> [f32; 2] {
        [
            2.0 * (1.0 - t) * (p1[0] - p0[0]) + 2.0 * t * (p2[0] - p1[0]),
            2.0 * (1.0 - t) * (p1[1] - p0[1]) + 2.0 * t * (p2[1] - p1[1]),
        ]
    };
    let q0 = eval(t0);
    let q2 = eval(t1);
    let d0 = deriv(t0);
    let dt = (t1 - t0) * 0.5;
    let q1 = [q0[0] + d0[0] * dt, q0[1] + d0[1] * dt];
    (q0, q1, q2)
}

/// 按节点几何形态（[`DagNodeGlyph`]）与高对比度双编码规则发射单个节点图元。
#[expect(
    clippy::too_many_arguments,
    reason = "node glyph emitter needs center, radius, stroke width, theme tokens and output buffers"
)]
fn emit_node_glyph(
    center: [f32; 2],
    radius: f32,
    stroke_width: f32,
    glyph: DagNodeGlyph,
    lane_token: Token,
    bg_token: Token,
    high_contrast: bool,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<unbound_gpu::data::GpuPayload>,
) {
    let eff_r = if high_contrast { radius + 0.5 } else { radius };
    match glyph {
        DagNodeGlyph::SolidDot => {
            let dot_rect = Rect::new(
                center[0] - eff_r,
                center[1] - eff_r,
                eff_r * 2.0,
                eff_r * 2.0,
            );
            primitives.push(circle(dot_rect, lane_token, z));
        }
        DagNodeGlyph::HollowRing => {
            let inner_rect = Rect::new(
                center[0] - eff_r,
                center[1] - eff_r,
                eff_r * 2.0,
                eff_r * 2.0,
            );
            primitives.push(circle(inner_rect, bg_token, z));
            arc_stroke(
                center,
                eff_r,
                0.0,
                TAU,
                stroke_width,
                lane_token,
                1.0,
                z + 1,
                primitives,
                payloads,
            );
        }
        DagNodeGlyph::DoubleRing => {
            let outer_r = eff_r + 1.5;
            let bg_rect = Rect::new(
                center[0] - outer_r,
                center[1] - outer_r,
                outer_r * 2.0,
                outer_r * 2.0,
            );
            primitives.push(circle(bg_rect, bg_token, z));
            arc_stroke(
                center,
                outer_r,
                0.0,
                TAU,
                (stroke_width * 0.85).max(1.5),
                lane_token,
                1.0,
                z + 1,
                primitives,
                payloads,
            );
            let inner_r = (eff_r * 0.55).max(1.5);
            let inner_rect = Rect::new(
                center[0] - inner_r,
                center[1] - inner_r,
                inner_r * 2.0,
                inner_r * 2.0,
            );
            primitives.push(circle(inner_rect, lane_token, z + 2));
        }
        DagNodeGlyph::Diamond => {
            let d = eff_r + 1.0;
            let pts = [
                [center[0], center[1] - d],
                [center[0] + d, center[1]],
                [center[0], center[1] + d],
                [center[0] - d, center[1]],
                [center[0], center[1] - d],
            ];
            let core_r = (eff_r * 0.55).max(1.5);
            let core_rect = Rect::new(
                center[0] - core_r,
                center[1] - core_r,
                core_r * 2.0,
                core_r * 2.0,
            );
            primitives.push(circle(core_rect, bg_token, z));
            polyline_stroke(
                &pts,
                stroke_width,
                lane_token,
                1.0,
                z + 1,
                primitives,
                payloads,
            );
        }
    }
}

/// 计算两个矩形的交集；无有效正面积重叠时返回 `None`。
#[inline]
fn intersect_rect(a: Rect, b: Rect) -> Option<Rect> {
    let min_x = a.origin.x.max(b.origin.x);
    let min_y = a.origin.y.max(b.origin.y);
    let max_x = a.max().x.min(b.max().x);
    let max_y = a.max().y.min(b.max().y);
    if max_x <= min_x || max_y <= min_y {
        None
    } else {
        Some(Rect::new(min_x, min_y, max_x - min_x, max_y - min_y))
    }
}

/// 发射单滚动宿主虚拟化泳道表格（含纯色底板、固定表头、Stable Shape 行装饰、裁剪后的泳道解析矢量图元、
/// 叠加滚动条、显式 [`ScrollPersistence`] 可滚动区域与完整无障碍树）。
#[must_use]
#[expect(
    clippy::too_many_arguments,
    reason = "DAG table emitter accepts descriptor, state, virtual metrics, visible rows, header glyphs and control state"
)]
pub fn emit_dag_table(
    node: u64,
    desc: &DagTableDesc,
    state: &DagTableState,
    total_rows: usize,
    max_lanes: u16,
    rows: &[DagTableRow<'_>],
    header_glyphs: &[GlyphQuad],
    control: ControlState,
) -> WidgetOutput {
    let mut out = WidgetOutput::default();
    let body = desc.body_rect();
    let header = desc.header_rect();
    let lane_col_w = state.lane_column_width(desc, max_lanes);
    let lane_body_rect = desc.lane_column_body_rect(lane_col_w);
    let stroke_w = desc.stroke_width();
    let pitch = desc.density.lane_pitch();
    let node_radius = desc.density.node_radius();

    let use_transparent = desc.transparent_background && !desc.high_contrast;
    if use_transparent {
        // 透底模式：使用半透明表面让窗口 Mica 云雾自然透出，省略不透明全屏底板。
        out.surfaces.push(
            SurfaceChrome::panel(desc.rect, desc.z)
                .with_node(node)
                .with_radius(0.0)
                .with_override(SurfaceOverride::Style(SurfaceStyle::Translucent)),
        );
    } else {
        // 默认或高对比度模式：强制数据区使用 `Solid` 纯色底板（严禁铺设 Mica / Acrylic）。
        out.surfaces.push(
            SurfaceChrome::panel(desc.rect, desc.z)
                .with_node(node)
                .with_radius(0.0)
                .with_override(SurfaceOverride::Style(SurfaceStyle::Solid)),
        );
        out.primitives
            .push(surface(desc.rect, 0.0, Token::SURFACE, desc.z));
    }

    // 固定表头底板与底部分隔线。
    let header_bg_token = if use_transparent {
        Token::CHROME_SURFACE
    } else {
        Token::HEADER_BG
    };
    out.primitives
        .push(surface(header, 0.0, header_bg_token, desc.z + 1));
    out.primitives.push(surface(
        Rect::new(header.origin.x, header.max().y - 1.0, header.size.x, 1.0),
        0.0,
        Token::DIVIDER,
        desc.z + 2,
    ));
    glyphs_with_opacity(
        header_glyphs,
        Token::TEXT_SECONDARY,
        1.0,
        desc.z + 3,
        &mut out.primitives,
        &mut out.payloads,
    );

    // 注册第 0 列冻结泳道列内裁剪节点，确保超宽泳道安全裁切不溢出到数据列。
    let lane_clip_idx = out.push_clip(GpuClipNode::from_aabb(lane_body_rect.to_min_max_array()));
    // 注册主体视口裁剪节点，确保半行滚动时行装饰与单元格文本绝不越界覆绘固定表头或溢出表底。
    let body_clip_idx = out.push_clip(GpuClipNode::from_aabb(body.to_min_max_array()));

    // 1. 发射每行行级装饰图元（实底模式恒定 4 槽 Stable Shape；透底模式省略不透明底板）与数据字形。
    let body_prim_start = out.primitives.len();
    for row in rows {
        let row_rect = desc.row_rect(row.index, state.scroll_y_f64());
        if row_rect.max().y <= body.origin.y || row_rect.origin.y >= body.max().y {
            continue;
        }
        let is_selected = state.is_selected(row.layout.id);
        let is_hovered = state.hovered() == Some(row.layout.id);

        if !use_transparent {
            let base_token = if row.index % 2 == 1 {
                Token::SURFACE_RAISED
            } else {
                Token::SURFACE
            };
            out.primitives
                .push(surface(row_rect, 0.0, base_token, desc.z + 2));
        }

        let (state_token, state_opacity) = if is_selected {
            (Token::PRIMARY_SOFT, 1.0)
        } else if is_hovered {
            (Token::HOVER, 1.0)
        } else {
            (Token::HOVER, 0.0)
        };
        let mut state_prim = surface(row_rect, 0.0, state_token, desc.z + 3);
        state_prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(desc.z + 3, state_opacity);
        out.primitives.push(state_prim);

        let pill_h = 16.0_f32.min((row_rect.size.y - 6.0).max(2.0));
        let pill_y = row_rect.origin.y + (row_rect.size.y - pill_h) * 0.5;
        let mut indicator = surface(
            Rect::new(row_rect.origin.x + 2.0, pill_y, 3.0, pill_h),
            1.5,
            Token::PRIMARY,
            desc.z + 4,
        );
        indicator.z_and_opacity =
            GpuPrimitiveInstance::pack_z_opacity(desc.z + 4, if is_selected { 1.0 } else { 0.0 });
        out.primitives.push(indicator);

        out.primitives.push(surface(
            Rect::new(
                row_rect.origin.x,
                row_rect.max().y - 1.0,
                row_rect.size.x,
                1.0,
            ),
            0.0,
            Token::DIVIDER,
            desc.z + 4,
        ));

        glyphs_with_opacity(
            row.cell_glyphs,
            row.emphasis.text_token(),
            row.emphasis.text_opacity(),
            desc.z + 7,
            &mut out.primitives,
            &mut out.payloads,
        );
    }
    for prim in &mut out.primitives[body_prim_start..] {
        prim.clip_idx = body_clip_idx;
    }

    // 2. 发射第 0 列泳道解析矢量连线与节点（全部绑定至 `lane_clip_idx` 实现列内安全裁切）。
    let lane_prim_start = out.primitives.len();

    // 2a. 先执行可见窗口内直通竖线纵向游程合并，按单条长线段发射。
    let merged_runs = merge_passthrough_runs(rows);
    for run in merged_runs {
        let start_rect = desc.row_rect(run.start_row, state.scroll_y_f64());
        let end_rect = desc.row_rect(run.end_row, state.scroll_y_f64());
        let x = lane_center_x(
            lane_body_rect.origin.x,
            state.lane_scroll_x(),
            pitch,
            run.lane,
        );
        let y0 = start_rect.origin.y;
        let y1 = end_rect.max().y;
        let color = Token::dag_lane(run.color.as_usize());
        match run.style {
            EdgeStyle::Solid => {
                let mid = [x, (y0 + y1) * 0.5];
                quad_bezier_stroke(
                    [x, y0],
                    mid,
                    [x, y1],
                    stroke_w,
                    color,
                    1.0,
                    desc.z + 5,
                    &mut out.primitives,
                    &mut out.payloads,
                );
            }
            EdgeStyle::Dashed => {
                dashed_line_stroke(
                    [x, y0],
                    [x, y1],
                    stroke_w,
                    4.0,
                    3.0,
                    color,
                    0.95,
                    desc.z + 5,
                    &mut out.primitives,
                    &mut out.payloads,
                );
            }
        }
    }

    // 2b. 逐行发射非直通连线片段（弯道、出入竖线与预留跳转）及节点几何双编码图元。
    for row in rows {
        let row_rect = desc.row_rect(row.index, state.scroll_y_f64());
        if row_rect.max().y <= body.origin.y || row_rect.origin.y >= body.max().y {
            continue;
        }
        let y_top = row_rect.origin.y;
        let y_mid = row_rect.origin.y + row_rect.size.y * 0.5;
        let y_bot = row_rect.max().y;

        for &seg in &row.layout.segments {
            match seg {
                DagEdgeSegment::PassThrough { .. } => {
                    // 已在 2a 阶段完成纵向游程合并发射。
                }
                DagEdgeSegment::IncomingTop { lane, color, style } => {
                    let x =
                        lane_center_x(lane_body_rect.origin.x, state.lane_scroll_x(), pitch, lane);
                    let token = Token::dag_lane(color.as_usize());
                    match style {
                        EdgeStyle::Solid => quad_bezier_stroke(
                            [x, y_top],
                            [x, (y_top + y_mid) * 0.5],
                            [x, y_mid],
                            stroke_w,
                            token,
                            1.0,
                            desc.z + 5,
                            &mut out.primitives,
                            &mut out.payloads,
                        ),
                        EdgeStyle::Dashed => dashed_line_stroke(
                            [x, y_top],
                            [x, y_mid],
                            stroke_w,
                            4.0,
                            3.0,
                            token,
                            0.95,
                            desc.z + 5,
                            &mut out.primitives,
                            &mut out.payloads,
                        ),
                    }
                }
                DagEdgeSegment::OutgoingBottom { lane, color, style } => {
                    let x =
                        lane_center_x(lane_body_rect.origin.x, state.lane_scroll_x(), pitch, lane);
                    let token = Token::dag_lane(color.as_usize());
                    match style {
                        EdgeStyle::Solid => quad_bezier_stroke(
                            [x, y_mid],
                            [x, (y_mid + y_bot) * 0.5],
                            [x, y_bot],
                            stroke_w,
                            token,
                            1.0,
                            desc.z + 5,
                            &mut out.primitives,
                            &mut out.payloads,
                        ),
                        EdgeStyle::Dashed => dashed_line_stroke(
                            [x, y_mid],
                            [x, y_bot],
                            stroke_w,
                            4.0,
                            3.0,
                            token,
                            0.95,
                            desc.z + 5,
                            &mut out.primitives,
                            &mut out.payloads,
                        ),
                    }
                }
                DagEdgeSegment::MergeIn {
                    from_lane,
                    to_lane,
                    color,
                    style,
                } => {
                    let x0 = lane_center_x(
                        lane_body_rect.origin.x,
                        state.lane_scroll_x(),
                        pitch,
                        from_lane,
                    );
                    let x1 = lane_center_x(
                        lane_body_rect.origin.x,
                        state.lane_scroll_x(),
                        pitch,
                        to_lane,
                    );
                    emit_s_curve_segment(
                        [x0, y_top],
                        [x1, y_mid],
                        stroke_w,
                        Token::dag_lane(color.as_usize()),
                        style,
                        desc.z + 6,
                        &mut out.primitives,
                        &mut out.payloads,
                    );
                }
                DagEdgeSegment::ForkOut {
                    from_lane,
                    to_lane,
                    color,
                    style,
                } => {
                    let x0 = lane_center_x(
                        lane_body_rect.origin.x,
                        state.lane_scroll_x(),
                        pitch,
                        from_lane,
                    );
                    let x1 = lane_center_x(
                        lane_body_rect.origin.x,
                        state.lane_scroll_x(),
                        pitch,
                        to_lane,
                    );
                    emit_s_curve_segment(
                        [x0, y_mid],
                        [x1, y_bot],
                        stroke_w,
                        Token::dag_lane(color.as_usize()),
                        style,
                        desc.z + 6,
                        &mut out.primitives,
                        &mut out.payloads,
                    );
                }
                DagEdgeSegment::LaneShift {
                    from_lane,
                    to_lane,
                    color,
                    style,
                } => {
                    let x0 = lane_center_x(
                        lane_body_rect.origin.x,
                        state.lane_scroll_x(),
                        pitch,
                        from_lane,
                    );
                    let x1 = lane_center_x(
                        lane_body_rect.origin.x,
                        state.lane_scroll_x(),
                        pitch,
                        to_lane,
                    );
                    emit_s_curve_segment(
                        [x0, y_top],
                        [x1, y_bot],
                        stroke_w,
                        Token::dag_lane(color.as_usize()),
                        style,
                        desc.z + 5,
                        &mut out.primitives,
                        &mut out.payloads,
                    );
                }
                DagEdgeSegment::TruncatedJump {
                    lane, color, style, ..
                } => {
                    let x =
                        lane_center_x(lane_body_rect.origin.x, state.lane_scroll_x(), pitch, lane);
                    let token = Token::dag_lane(color.as_usize());
                    let _ = style;
                    dashed_line_stroke(
                        [x, y_top],
                        [x, y_bot],
                        stroke_w,
                        3.0,
                        3.0,
                        token,
                        0.85,
                        desc.z + 6,
                        &mut out.primitives,
                        &mut out.payloads,
                    );
                }
            }
        }

        let node_x = lane_center_x(
            lane_body_rect.origin.x,
            state.lane_scroll_x(),
            pitch,
            row.layout.lane,
        );
        let bg_token = if row.index % 2 == 1 {
            Token::SURFACE_RAISED
        } else {
            Token::SURFACE
        };
        emit_node_glyph(
            [node_x, y_mid],
            node_radius,
            stroke_w,
            row.layout.glyph,
            Token::dag_lane(row.layout.color.as_usize()),
            bg_token,
            desc.high_contrast,
            desc.z + 7,
            &mut out.primitives,
            &mut out.payloads,
        );
    }

    // 为所有泳道图元绑定列内裁剪节点。
    for prim in &mut out.primitives[lane_prim_start..] {
        prim.clip_idx = lane_clip_idx;
    }

    // 第 0 列冻结泳道列右缘分隔线。
    let frozen_sep_x = desc.rect.origin.x + lane_col_w;
    if frozen_sep_x < desc.rect.max().x {
        out.primitives.push(surface(
            Rect::new(frozen_sep_x, desc.rect.origin.y, 1.0, desc.rect.size.y),
            0.0,
            Token::OUTLINE_STRONG,
            desc.z + 8,
        ));
    }

    // 3. 叠加垂直滚动条与显式声明 `ScrollPersistence` 的单滚动宿主区域（ADR-0062）。
    let mut bar = state.scrollbar_desc(desc, total_rows);
    bar.hovered = bar.hovered
        || (!control.disabled
            && matches!(control.phase, PointerPhase::Hovered | PointerPhase::Pressed));
    bar.disabled = control.disabled;
    let bar_out = emit_scrollbar(node, &bar);
    out.primitives.extend(bar_out.output.primitives);
    out.scroll_areas.push(ScrollableArea::from_scrollbar_desc(
        node,
        &bar,
        desc.scroll_persistence.clone(),
    ));

    // 4. 命中区域、第 0 列拖拽手柄与无障碍语义树。
    let grid_label = if desc.label.trim().is_empty() {
        "DAG Table".to_owned()
    } else {
        desc.label.clone()
    };
    let mut a11y = A11yNode::new(Role::Grid, grid_label, desc.rect)
        .clickable()
        .with_size_of_set(total_rows);
    a11y.disabled = control.disabled;

    out.hit = Some(
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
            .with_shape(Shape::Rect)
            .with_cursor(CursorKind::Default),
    );
    out.a11y = Some(a11y);
    out.focusable = !control.disabled;
    out.focus_visual = control
        .focus_visible
        .then(|| crate::FocusVisualSpec::standard(desc.rect, 0.0));
    if out.focusable {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
        );
    }

    if !control.disabled {
        // 第 0 列泳道列宽拖拽手柄子命中区。
        let resize_rect = Rect::new(
            (frozen_sep_x - 4.0).max(desc.rect.origin.x),
            header.origin.y,
            8.0,
            header.size.y,
        );
        let resize_key = dag_lane_resize_node(node);
        let splitter_a11y = A11yNode::new(
            Role::Splitter,
            format!("Resize {}", desc.lane_column_title),
            resize_rect,
        )
        .with_focusable(true)
        .with_actions(A11yActions::from_iter([
            A11yAction::Focus,
            A11yAction::Increment,
            A11yAction::Decrement,
        ]));
        out.with_sub_control(
            resize_key,
            HitRegion::new(
                resize_key,
                CONTROL_LAYER,
                u32::from(desc.z) + 9,
                resize_rect,
            )
            .with_cursor(CursorKind::ResizeEastWest),
            splitter_a11y,
            false,
        );

        // 各可见行子命中区与语义节点（严格与 `body_rect()` 求交裁剪，防止半行滚动侵入固定表头或表底）。
        for row in rows {
            let row_rect = desc.row_rect(row.index, state.scroll_y_f64());
            let Some(clipped_row) = intersect_rect(row_rect, body) else {
                continue;
            };
            let r_key = dag_row_node(node, row.index);
            let mut row_a11y =
                A11yNode::new(Role::Row, format!("Row {}", row.index + 1), clipped_row)
                    .clickable()
                    .with_position_in_set(row.index + 1, total_rows.max(1));
            row_a11y.selected = state.is_selected(row.layout.id);
            out.with_sub_control(
                r_key,
                HitRegion::new(r_key, CONTROL_LAYER, u32::from(desc.z) + 5, clipped_row)
                    .with_cursor(CursorKind::Pointer),
                row_a11y,
                false,
            );
        }
    }

    out
}

impl crate::skeleton::SkeletonDerivable for DagTableDesc {
    fn derive_skeleton(
        &self,
        viewport: crate::skeleton::SkeletonViewport,
    ) -> crate::skeleton::SkeletonPreset {
        let lane_width = if viewport.width.is_finite() && viewport.width > 0.0 {
            recommended_lane_column_width(2, self.density, viewport.width)
        } else {
            self.lane_column_min_width
        };
        let mut columns = Vec::with_capacity(self.data_columns.len() + 1);
        columns.push(crate::skeleton::SkeletonColumnSpec::badge(lane_width));
        for col in &self.data_columns {
            let hint = match col.align {
                crate::table::AlignX::End => crate::skeleton::ColumnSkeletonHint::TextRight,
                crate::table::AlignX::Start | crate::table::AlignX::Center => {
                    crate::skeleton::ColumnSkeletonHint::TextLeft
                }
            };
            columns.push(crate::skeleton::SkeletonColumnSpec::new(col.width, hint));
        }
        let row_height = viewport
            .row_height_override
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or_else(|| self.density.row_height());
        crate::skeleton::SkeletonPreset::Table {
            columns,
            header_height: self.header_height,
            row_height,
            leading_checkbox_width: 0.0,
            show_header: viewport.show_header.unwrap_or(true),
            gap: 0.0,
        }
    }
}
