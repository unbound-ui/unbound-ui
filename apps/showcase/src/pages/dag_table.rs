//! 通用 DAG 泳道表格与行内多徽标折叠条交互演示页（`PageId::DagTable`，#2205 / ADR-0145）。
//! lang-allow: bilingual dag table showcase page labels; Chinese is the zh-CN half
//!
//! 领域无关的实时交互舞台，演示：
//! - Balanced（`32px`）与 Compact（`28px`）双视觉密度切换；
//! - Light / Dark / HighContrast 三主题与高对比度 `2.5px` 线宽 + 节点几何双编码；
//! - 第 0 列冻结泳道列拖拽调宽与自动推荐列宽封顶 `min(viewport/3, 240px)`；
//! - `InlineBadgeStrip` 单枚 `140px` 省略、`<= 45%` 主列预算与 `+N` 溢出胶囊点击/悬停提示；
//! - 单选 / 扩展多选（`Single` / `Extended`）、悬停高亮、双击、右键菜单事件日志与 `ScrollNearEnd` 增量追加批次；
//! - `FluentIcon::GitBranch` 标准 T0 单色图标展示。

use std::cell::Cell;

use unbound_app::Locale;
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};
use unbound_math::{Rect, Vec2};
use unbound_theme::{ThemeKind, Token};
use unbound_ui::widgets::{
    DAG_LANE_COLUMN_AUTO_MAX_WIDTH, DagInputNode, DagLayoutEngine, DagNodeGlyph, DagNodeId,
    DagSelectionMode, DagTableDensity, DagTableDesc, DagTableEvent, DagTableRow, DagTableState,
    EdgeStyle, InlineBadgeItem, InlineBadgeStripDesc, LaneColorSlot, RowEmphasis,
    SelectionModifiers, dag_lane_resize_node, dag_row_node, emit_dag_table,
    emit_inline_badge_strip, inline_badge_overflow_node, measure_inline_badge_strip,
    recommended_lane_column_width,
};
use unbound_widgets::button::{ButtonDesc, ButtonSize, ButtonVariant, emit_button};
use unbound_widgets::{BadgeVariant, ColumnSpec, ControlState, ElideMode, ScrollPersistence};

use crate::canvas::{AlignX, AlignY, Canvas};
use crate::pages::{ExampleDef, PageInfo};
use crate::state::GalleryState;

/// `DagTable` 主控件节点键。
pub const KEY_DAG_TABLE: u64 = 0x5348_DA60_0001;
/// 行内多徽标条节点键基址（按行索引异或派生，保证全页命中键唯一）。
pub const KEY_DAG_BADGE_STRIP_BASE: u64 = 0x5348_DA62_0000_0000;

/// 工具栏按钮：切换 Balanced（`32px`）密度。
pub const KEY_DAG_DENSITY_BALANCED: u64 = 0x5348_DA60_1001;
/// 工具栏按钮：切换 Compact（`28px`）密度。
pub const KEY_DAG_DENSITY_COMPACT: u64 = 0x5348_DA60_1002;
/// 工具栏按钮：切换 Light 主题。
pub const KEY_DAG_THEME_LIGHT: u64 = 0x5348_DA60_1003;
/// 工具栏按钮：切换 Dark 主题。
pub const KEY_DAG_THEME_DARK: u64 = 0x5348_DA60_1004;
/// 工具栏按钮：切换 HighContrast 主题。
pub const KEY_DAG_THEME_HC: u64 = 0x5348_DA60_1005;
/// 工具栏按钮：切换扩展多选（`Extended`）模式。
pub const KEY_DAG_SEL_EXTENDED: u64 = 0x5348_DA60_1006;
/// 工具栏按钮：切换单选（`Single`）模式。
pub const KEY_DAG_SEL_SINGLE: u64 = 0x5348_DA60_1007;
/// 工具栏按钮：重置冻结泳道列宽为自动推荐值。
pub const KEY_DAG_RESET_LANE_WIDTH: u64 = 0x5348_DA60_1008;
/// 工具栏按钮：滚动至接近末尾触发 `ScrollNearEnd` 增量追加。
pub const KEY_DAG_SCROLL_NEAR_END: u64 = 0x5348_DA60_1009;
/// 工具栏按钮：手动增量追加下一批拓扑节点。
pub const KEY_DAG_APPEND_BATCH: u64 = 0x5348_DA60_100A;

/// 每次增量追加的拓扑批次行数。
const BATCH_SIZE: usize = 16;
/// 事件日志保留条数上限。
const MAX_EVENT_LOG: usize = 6;

/// 静态页面元数据。
pub const DAG_TABLE_INFO: PageInfo = PageInfo {
    title: "DAG lane table & inline badge strip",
    short: "DAG lane table",
    description: "Single-scroll-host virtualized DAG lane table with frozen resizable lane column, analytic Bezier curves, InlineBadgeStrip 140px elision +N collapse, and decoupled selection/scroll events.",
    crates: &["unbound-dag-layout", "unbound-widgets", "unbound-ui"],
    keywords: "dag lane table graph topology pipeline inline badge strip overflow elide virtualized scroll",
};

/// DAG 泳道表格演示页采用整页定制交互舞台，不使用旧版静态画布卡片数组。
pub const DAG_TABLE_EXAMPLES: &[ExampleDef] = &[];

/// 计算指定行对应的行内徽标折叠条节点键。
#[must_use]
pub const fn dag_badge_strip_node(row_index: usize) -> u64 {
    KEY_DAG_BADGE_STRIP_BASE ^ (row_index as u64)
}

/// 反向解析命中节点是否为某行的 `DagTable` 行键。
#[must_use]
pub fn decode_dag_row_node(node: u64, total_rows: usize) -> Option<usize> {
    let base = dag_row_node(KEY_DAG_TABLE, 0);
    let idx = (node ^ base) as usize;
    (idx < total_rows && dag_row_node(KEY_DAG_TABLE, idx) == node).then_some(idx)
}

/// 反向解析命中节点是否为某行 `InlineBadgeStrip` 的 `+N` 溢出胶囊键。
#[must_use]
pub fn decode_dag_overflow_node(node: u64, total_rows: usize) -> Option<usize> {
    let base = inline_badge_overflow_node(dag_badge_strip_node(0));
    let idx = (node ^ base) as usize;
    (idx < total_rows && inline_badge_overflow_node(dag_badge_strip_node(idx)) == node)
        .then_some(idx)
}

/// 单行领域无关拓扑演示记录。
#[derive(Clone, Debug)]
pub struct DagDemoEntry {
    /// 稳定逻辑节点标识。
    pub id: DagNodeId,
    /// 来自 `unbound-dag-layout` 的预计算行级泳道布局。
    pub layout: unbound_ui::widgets::DagRowLayout,
    /// 主列摘要文案（严格通用领域词汇）。
    pub summary: String,
    /// 负责流水线/团队名称。
    pub owner: String,
    /// 阶段标识。
    pub stage: String,
    /// 相对时间戳标签。
    pub timestamp: String,
    /// 行级视觉强调级别。
    pub emphasis: RowEmphasis,
    /// 行内多徽标折叠条输入项。
    pub badges: Vec<InlineBadgeItem>,
}

/// DAG 泳道表格演示页交互状态。
#[derive(Clone, Debug)]
pub struct DagTableDemoState {
    engine: DagLayoutEngine,
    /// 当前已加载的全部拓扑行（按展示行序排列）。
    pub rows: Vec<DagDemoEntry>,
    /// 与 `rows` 对齐的稳定节点标识列表（供 `DagTableState` 交互查询）。
    pub ordered_ids: Vec<DagNodeId>,
    /// 当前活跃最大泳道数。
    pub max_lanes: u16,
    /// 已增量加载的批次数。
    pub batches_loaded: usize,
    /// 下一个待分配节点编号（自顶向下递减构造逆拓扑序）。
    next_id: u64,
    /// 视觉密度（Balanced `32px` / Compact `28px`）。
    pub density: DagTableDensity,
    /// 选区交互模式（Extended / Single）。
    pub selection_mode: DagSelectionMode,
    /// 单滚动宿主 `DagTableState` 状态机。
    pub table_state: DagTableState,
    /// 最近一帧渲染时的表格外框矩形（供事件处理器构造一致 `DagTableDesc`）。
    pub last_table_rect: Cell<Rect>,
    /// 最近一次指针/键盘交互捕获的修饰键状态。
    pub last_modifiers: SelectionModifiers,
    /// 当前激活的 `+N` 溢出胶囊隐藏徽标提示（行索引 + 被折叠完整文案列表）。
    pub active_overflow_tooltip: Option<(usize, Vec<String>)>,
    /// 实时事件日志（最新在末尾）。
    pub event_log: Vec<String>,
    /// 各类解耦事件累计触发次数（便于交互回显与集成测试验证）。
    pub click_count: usize,
    pub double_click_count: usize,
    pub selection_change_count: usize,
    pub context_menu_count: usize,
    pub hover_change_count: usize,
    pub scroll_near_end_count: usize,
}

impl Default for DagTableDemoState {
    fn default() -> Self {
        let mut state = Self {
            engine: DagLayoutEngine::new(),
            rows: Vec::new(),
            ordered_ids: Vec::new(),
            max_lanes: 1,
            batches_loaded: 0,
            next_id: 1000,
            density: DagTableDensity::Balanced,
            selection_mode: DagSelectionMode::Extended,
            table_state: DagTableState::new(),
            last_table_rect: Cell::new(Rect::new(0.0, 0.0, 960.0, 420.0)),
            last_modifiers: SelectionModifiers::NONE,
            active_overflow_tooltip: None,
            event_log: Vec::new(),
            click_count: 0,
            double_click_count: 0,
            selection_change_count: 0,
            context_menu_count: 0,
            hover_change_count: 0,
            scroll_near_end_count: 0,
        };
        state.append_initial_batch();
        state.push_log("Ready: click rows, drag lane divider, hover +N pills, or scroll near end.");
        state
    }
}

impl DagTableDemoState {
    /// 追加一条结构化事件日志（保持最新 `MAX_EVENT_LOG` 条）。
    pub fn push_log(&mut self, entry: impl Into<String>) {
        if self.event_log.len() >= MAX_EVENT_LOG {
            self.event_log.remove(0);
        }
        self.event_log.push(entry.into());
    }

    /// 构造与当前视口几何同步的 [`DagTableDesc`]。
    #[must_use]
    pub fn build_desc(&self, rect: Rect, high_contrast: bool) -> DagTableDesc {
        let lane_cap = recommended_lane_column_width(self.max_lanes, self.density, rect.size.x);
        let current_lane_w = self.table_state.lane_column_width(
            &DagTableDesc::new(rect, Vec::new(), ScrollPersistence::Ephemeral)
                .with_density(self.density),
            self.max_lanes,
        );
        let reserved = current_lane_w.max(lane_cap.min(rect.size.x * 0.33)) + 112.0 + 96.0 + 84.0;
        let summary_w = (rect.size.x - reserved).max(260.0);

        DagTableDesc::new(
            rect,
            vec![
                ColumnSpec::new("Summary", summary_w),
                ColumnSpec::new("Owner", 112.0),
                ColumnSpec::new("Stage", 96.0),
                ColumnSpec::new("Time", 84.0).right_aligned(),
            ],
            ScrollPersistence::Ephemeral,
        )
        .with_label("Task Graph DAG Table")
        .with_lane_column_title("Lanes")
        .with_density(self.density)
        .with_selection_mode(self.selection_mode)
        .with_high_contrast(high_contrast)
        .with_near_end_threshold_rows(6)
    }

    /// 记录并消费 `DagTableState` 产出的解耦事件。
    pub fn record_events(&mut self, events: Vec<DagTableEvent>) {
        for ev in events {
            match ev {
                DagTableEvent::RowClicked { row_index, node_id } => {
                    self.click_count += 1;
                    self.push_log(format!(
                        "RowClicked: row={row_index} node=#{}",
                        node_id.raw()
                    ));
                }
                DagTableEvent::RowDoubleClicked { row_index, node_id } => {
                    self.double_click_count += 1;
                    self.push_log(format!(
                        "RowDoubleClicked: row={row_index} node=#{}",
                        node_id.raw()
                    ));
                }
                DagTableEvent::SelectionChanged { selected, focused } => {
                    self.selection_change_count += 1;
                    let focus_txt =
                        focused.map_or_else(|| "none".to_owned(), |id| format!("#{}", id.raw()));
                    self.push_log(format!(
                        "SelectionChanged: count={} focused={focus_txt}",
                        selected.len()
                    ));
                }
                DagTableEvent::RowContextMenuRequested {
                    row_index,
                    node_id,
                    position,
                } => {
                    self.context_menu_count += 1;
                    self.push_log(format!(
                        "RowContextMenuRequested: row={row_index} node=#{} at ({:.0}, {:.0})",
                        node_id.raw(),
                        position.x,
                        position.y
                    ));
                }
                DagTableEvent::RowHoverChanged { hovered } => {
                    self.hover_change_count += 1;
                    let label =
                        hovered.map_or_else(|| "none".to_owned(), |id| format!("#{}", id.raw()));
                    self.push_log(format!("RowHoverChanged: hovered={label}"));
                }
                DagTableEvent::ScrollNearEnd {
                    visible_end,
                    total_rows,
                    remaining_rows,
                } => {
                    self.scroll_near_end_count += 1;
                    self.push_log(format!(
                        "ScrollNearEnd: visible_end={visible_end}/{total_rows} rem={remaining_rows} -> appending batch"
                    ));
                    self.append_next_batch();
                }
            }
        }
    }

    /// 初始化首批 24 行多泳道拓扑数据（覆盖主干、并行流水线分叉、收敛合并、虚线占位节点与多徽标折叠）。
    fn append_initial_batch(&mut self) {
        let base = self.next_id;
        type InitialNodeSpec<'a> = (
            u64,
            &'a [u64],
            DagNodeGlyph,
            EdgeStyle,
            RowEmphasis,
            &'static str,
            &'static str,
            &'static str,
            &'static str,
        );
        let specs: &[InitialNodeSpec<'_>] = &[
            (
                base,
                &[base - 1],
                DagNodeGlyph::HollowRing,
                EdgeStyle::Dashed,
                RowEmphasis::Muted,
                "Pending synthetic schedule checkpoint",
                "Scheduler",
                "Queued",
                "now",
            ),
            (
                base - 1,
                &[base - 2, base - 3],
                DagNodeGlyph::DoubleRing,
                EdgeStyle::Solid,
                RowEmphasis::Bold,
                "Promote Release v2.4 pipeline artifacts to production",
                "ReleaseOps",
                "Publish",
                "2m ago",
            ),
            (
                base - 2,
                &[base - 4, base - 5],
                DagNodeGlyph::Diamond,
                EdgeStyle::Solid,
                RowEmphasis::Normal,
                "Verify multi-region canary telemetry gate",
                "Telemetry",
                "Verify",
                "8m ago",
            ),
            (
                base - 3,
                &[base - 6],
                DagNodeGlyph::SolidDot,
                EdgeStyle::Solid,
                RowEmphasis::Normal,
                "Build shader cache bundle for desktop targets",
                "BuildFarm",
                "Build",
                "12m ago",
            ),
            (
                base - 4,
                &[base - 7],
                DagNodeGlyph::SolidDot,
                EdgeStyle::Solid,
                RowEmphasis::Normal,
                "Run deterministic layout benchmark suite",
                "Quality",
                "Test",
                "19m ago",
            ),
            (
                base - 5,
                &[base - 7, base - 8],
                DagNodeGlyph::Diamond,
                EdgeStyle::Solid,
                RowEmphasis::Normal,
                "Synthesize localization bundles across 7 locales",
                "Content",
                "Package",
                "24m ago",
            ),
            (
                base - 6,
                &[base - 9],
                DagNodeGlyph::SolidDot,
                EdgeStyle::Solid,
                RowEmphasis::Normal,
                "Sign installer archive and checksum manifest",
                "Security",
                "Sign",
                "31m ago",
            ),
            (
                base - 7,
                &[base - 10],
                DagNodeGlyph::SolidDot,
                EdgeStyle::Solid,
                RowEmphasis::Normal,
                "Validate high-contrast palette luminance ratios",
                "DesignSys",
                "Audit",
                "42m ago",
            ),
            (
                base - 8,
                &[base - 10],
                DagNodeGlyph::SolidDot,
                EdgeStyle::Solid,
                RowEmphasis::Normal,
                "Generate vector icon atlas mip levels",
                "Graphics",
                "Build",
                "48m ago",
            ),
            (
                base - 9,
                &[base - 11, base - 12],
                DagNodeGlyph::Diamond,
                EdgeStyle::Solid,
                RowEmphasis::Normal,
                "Aggregate worker pool cache warm-up metrics",
                "Infra",
                "Monitor",
                "1h ago",
            ),
            (
                base - 10,
                &[base - 11],
                DagNodeGlyph::SolidDot,
                EdgeStyle::Solid,
                RowEmphasis::Normal,
                "Compile core workspace crates with incremental cache",
                "BuildFarm",
                "Build",
                "1h ago",
            ),
            (
                base - 11,
                &[base - 13],
                DagNodeGlyph::DoubleRing,
                EdgeStyle::Solid,
                RowEmphasis::Bold,
                "Milestone M4: core pipeline synchronization point",
                "ReleaseOps",
                "Milestone",
                "2h ago",
            ),
            (
                base - 12,
                &[base - 13],
                DagNodeGlyph::SolidDot,
                EdgeStyle::Solid,
                RowEmphasis::Normal,
                "Archive cold telemetry traces to object storage",
                "Infra",
                "Archive",
                "2h ago",
            ),
            (
                base - 13,
                &[base - 14, base - 15],
                DagNodeGlyph::SolidDot,
                EdgeStyle::Solid,
                RowEmphasis::Normal,
                "Split verification jobs across Linux and Windows runners",
                "Scheduler",
                "Dispatch",
                "3h ago",
            ),
            (
                base - 14,
                &[base - 16],
                DagNodeGlyph::SolidDot,
                EdgeStyle::Solid,
                RowEmphasis::Normal,
                "Execute headless layout sanitizer suite on Linux",
                "Quality",
                "Test",
                "3h ago",
            ),
            (
                base - 15,
                &[base - 16],
                DagNodeGlyph::SolidDot,
                EdgeStyle::Solid,
                RowEmphasis::Normal,
                "Execute Lavapipe offscreen smoke checks on Windows",
                "Quality",
                "Test",
                "4h ago",
            ),
            (
                base - 16,
                &[base - 17, base - 18],
                DagNodeGlyph::Diamond,
                EdgeStyle::Solid,
                RowEmphasis::Normal,
                "Converge cross-platform verification artifacts",
                "ReleaseOps",
                "Verify",
                "4h ago",
            ),
            (
                base - 17,
                &[base - 19],
                DagNodeGlyph::SolidDot,
                EdgeStyle::Solid,
                RowEmphasis::Normal,
                "Refresh static dependency manifest lockfile",
                "BuildFarm",
                "Prep",
                "5h ago",
            ),
            (
                base - 18,
                &[base - 19],
                DagNodeGlyph::SolidDot,
                EdgeStyle::Solid,
                RowEmphasis::Normal,
                "Run static language guard and lint checks",
                "Quality",
                "Gate",
                "5h ago",
            ),
            (
                base - 19,
                &[base - 20],
                DagNodeGlyph::SolidDot,
                EdgeStyle::Solid,
                RowEmphasis::Normal,
                "Snapshot runtime frame-pacing baseline",
                "PerfLab",
                "Bench",
                "6h ago",
            ),
            (
                base - 20,
                &[base - 21, base - 22],
                DagNodeGlyph::SolidDot,
                EdgeStyle::Solid,
                RowEmphasis::Normal,
                "Launch parallel typography and vector regressions",
                "Scheduler",
                "Dispatch",
                "7h ago",
            ),
            (
                base - 21,
                &[base - 23],
                DagNodeGlyph::SolidDot,
                EdgeStyle::Solid,
                RowEmphasis::Normal,
                "Verify bidirectional shaping and fallback chain",
                "TextTeam",
                "Test",
                "7h ago",
            ),
            (
                base - 22,
                &[base - 23],
                DagNodeGlyph::SolidDot,
                EdgeStyle::Solid,
                RowEmphasis::Normal,
                "Verify analytic arc and quadratic Bezier stroke shaders",
                "Graphics",
                "Test",
                "8h ago",
            ),
            (
                base - 23,
                &[base - 24],
                DagNodeGlyph::HollowRing,
                EdgeStyle::Solid,
                RowEmphasis::Normal,
                "Batch 1 tail node (open edge continues into next batch)",
                "ReleaseOps",
                "Checkpoint",
                "9h ago",
            ),
        ];

        let parent_lists: Vec<Vec<DagNodeId>> = specs
            .iter()
            .map(|&(_, parents, ..)| parents.iter().copied().map(DagNodeId).collect())
            .collect();
        let inputs: Vec<DagInputNode<'_>> = specs
            .iter()
            .enumerate()
            .map(|(idx, &(id, _, glyph, style, ..))| {
                DagInputNode::new(DagNodeId(id), &parent_lists[idx])
                    .with_glyph(glyph)
                    .with_edge_style(style)
            })
            .collect();

        let start_len = self.engine.len();
        self.engine.push_batch(&inputs);
        self.max_lanes = self.max_lanes.max(self.engine.max_lanes());
        for (idx, layout) in self.engine.rows()[start_len..].iter().cloned().enumerate() {
            let &(id, _, _, _, emphasis, summary, owner, stage, timestamp) = &specs[idx];
            let badges = sample_badges_for_row(idx, layout.color);
            self.ordered_ids.push(DagNodeId(id));
            self.rows.push(DagDemoEntry {
                id: DagNodeId(id),
                layout,
                summary: summary.to_owned(),
                owner: owner.to_owned(),
                stage: stage.to_owned(),
                timestamp: timestamp.to_owned(),
                emphasis,
                badges,
            });
        }

        self.next_id = base - specs.len() as u64;
        self.batches_loaded = 1;
    }

    /// 通过 `DagLayoutEngine::push_batch` 增量追加下一批 16 行拓扑节点。
    pub fn append_next_batch(&mut self) {
        let batch_no = self.batches_loaded + 1;
        let base = self.next_id;
        let mut parent_lists: Vec<Vec<DagNodeId>> = Vec::with_capacity(BATCH_SIZE);
        let mut glyphs = Vec::with_capacity(BATCH_SIZE);
        let mut meta = Vec::with_capacity(BATCH_SIZE);

        for offset in 0..BATCH_SIZE {
            let id = base.saturating_sub(offset as u64);
            let next_primary = id.saturating_sub(1);
            let parents: Vec<DagNodeId> = if offset % 5 == 1 && offset + 2 < BATCH_SIZE {
                vec![DagNodeId(next_primary), DagNodeId(id.saturating_sub(2))]
            } else if next_primary > 0 {
                vec![DagNodeId(next_primary)]
            } else {
                Vec::new()
            };
            let glyph = match offset % 4 {
                0 => DagNodeGlyph::DoubleRing,
                1 => DagNodeGlyph::Diamond,
                2 => DagNodeGlyph::HollowRing,
                _ => DagNodeGlyph::SolidDot,
            };
            let emphasis = if offset == 0 {
                RowEmphasis::Bold
            } else {
                RowEmphasis::Normal
            };
            parent_lists.push(parents);
            glyphs.push(glyph);
            meta.push((
                id,
                emphasis,
                format!("Batch {batch_no} pipeline stage #{offset:02} verification task"),
                if offset % 2 == 0 {
                    "BuildFarm"
                } else {
                    "Quality"
                },
                if offset == 0 { "Milestone" } else { "Stage" },
                format!("{}h ago", 9 + batch_no + offset / 4),
            ));
        }

        let inputs: Vec<DagInputNode<'_>> = meta
            .iter()
            .enumerate()
            .map(|(offset, (id, ..))| {
                DagInputNode::new(DagNodeId(*id), &parent_lists[offset])
                    .with_glyph(glyphs[offset])
                    .with_edge_style(EdgeStyle::Solid)
            })
            .collect();

        let start_len = self.engine.len();
        self.engine.push_batch(&inputs);
        self.max_lanes = self.max_lanes.max(self.engine.max_lanes());
        let start_row = self.rows.len();
        for (idx, layout) in self.engine.rows()[start_len..].iter().cloned().enumerate() {
            let (id, emphasis, summary, owner, stage, timestamp) = &meta[idx];
            let badges = if idx == 0 {
                vec![
                    InlineBadgeItem::new(format!("batch-{batch_no}"))
                        .with_priority(90)
                        .with_lane_dot(layout.color),
                    InlineBadgeItem::new("streamed-topology-checkpoint-long-identifier")
                        .with_priority(60)
                        .with_elide_mode(ElideMode::Middle),
                    InlineBadgeItem::new("verified").with_priority(30),
                ]
            } else if idx % 6 == 0 {
                vec![
                    InlineBadgeItem::new(format!("stage-{:02}", start_row + idx))
                        .with_priority(50)
                        .with_lane_dot(layout.color),
                ]
            } else {
                Vec::new()
            };
            self.ordered_ids.push(DagNodeId(*id));
            self.rows.push(DagDemoEntry {
                id: DagNodeId(*id),
                layout,
                summary: summary.clone(),
                owner: (*owner).to_owned(),
                stage: (*stage).to_owned(),
                timestamp: timestamp.clone(),
                emphasis: *emphasis,
                badges,
            });
        }

        self.next_id = base.saturating_sub(BATCH_SIZE as u64);
        self.batches_loaded = batch_no;
        self.push_log(format!(
            "Appended batch #{batch_no} (+{BATCH_SIZE} rows, total={})",
            self.rows.len()
        ));
    }
}

/// 为首批演示行生成领域无关的多优先级行内徽标数据（含超 140px 长标签与多枚溢出 `+N` 场景）。
fn sample_badges_for_row(row_index: usize, color: LaneColorSlot) -> Vec<InlineBadgeItem> {
    match row_index {
        0 => vec![
            InlineBadgeItem::new("virtual-slot")
                .with_priority(80)
                .with_variant(BadgeVariant::Neutral),
            InlineBadgeItem::new("queued-draft").with_priority(40),
        ],
        1 => vec![
            InlineBadgeItem::new("release-v2.4")
                .with_priority(100)
                .with_lane_dot(color),
            InlineBadgeItem::new("pipeline-core-orchestration-verification-stage")
                .with_priority(85)
                .with_elide_mode(ElideMode::End),
            InlineBadgeItem::new("canary-west").with_priority(70),
            InlineBadgeItem::new("milestone-q4").with_priority(50),
            InlineBadgeItem::new("signed-artifact").with_priority(20),
        ],
        2 => vec![
            InlineBadgeItem::new("canary-gate")
                .with_priority(90)
                .with_lane_dot(color),
            InlineBadgeItem::new("telemetry-latency-threshold-check-v3")
                .with_priority(75)
                .with_elide_mode(ElideMode::Middle),
            InlineBadgeItem::new("auto-promote").with_priority(40),
            InlineBadgeItem::new("region-eu").with_priority(25),
        ],
        5 => vec![
            InlineBadgeItem::new("i18n-pack")
                .with_priority(80)
                .with_lane_dot(color),
            InlineBadgeItem::new("7-locales").with_priority(50),
        ],
        11 => vec![
            InlineBadgeItem::new("milestone-m4")
                .with_priority(100)
                .with_lane_dot(color),
            InlineBadgeItem::new("sync-barrier").with_priority(70),
            InlineBadgeItem::new("approved").with_priority(45),
            InlineBadgeItem::new("lts-candidate").with_priority(30),
        ],
        16 => vec![
            InlineBadgeItem::new("cross-platform")
                .with_priority(80)
                .with_lane_dot(color),
            InlineBadgeItem::new("matrix-pass").with_priority(50),
        ],
        _ => Vec::new(),
    }
}

/// 按当前激活语言返回双语文案。
const fn tr(locale: Locale, en: &'static str, zh: &'static str) -> &'static str {
    if locale.is_zh() { zh } else { en }
}

/// 在 `Canvas` 上绘制一枚标准 Fluent 按钮并注册其命中与无障碍节点。
fn draw_toolbar_button(
    canvas: &mut Canvas<'_>,
    node: u64,
    x: f32,
    y: f32,
    label: &str,
    active: bool,
) -> f32 {
    let text_w = canvas.labels.measure(label, 12.0).x;
    let w = (text_w + 22.0).max(68.0);
    let rect = Rect::new(x, y, w, 28.0);
    let variant = if active {
        ButtonVariant::Primary
    } else {
        ButtonVariant::Secondary
    };
    let desc = ButtonDesc::new(rect, label)
        .with_variant(variant)
        .with_size(ButtonSize::Sm);
    let ctrl = canvas.control_state(node, false, active);
    let (mut glyphs, _) = canvas.layout_text(label, rect, 12.0, AlignX::Center, AlignY::Center);
    let out = emit_button(node, &desc, ctrl, &mut glyphs);
    canvas.control_output(node, &out);
    x + w + 8.0
}

/// 在 `Canvas` 上绘制完整的 DAG 泳道表格与行内多徽标折叠条交互演示页。
pub fn draw_dag_table_page(canvas: &mut Canvas<'_>, state: &GalleryState, content_rect: Rect) {
    let locale = state.locale;
    let demo = &state.dag_table_demo;
    let palette = *canvas.palette;
    let pad = 20.0;
    let inner_x = content_rect.origin.x + pad;
    let inner_w = (content_rect.size.x - pad * 2.0).max(0.0);
    if inner_w < 120.0 || content_rect.size.y < 160.0 {
        return;
    }

    let mut y = content_rect.origin.y + 16.0;

    // 1. 页头区：左侧展示标准 T0 单色 `FluentIcon::GitBranch`，右侧展示标题与说明。
    let icon_box = Rect::new(inner_x, y + 2.0, 32.0, 32.0);
    canvas.rect(
        icon_box,
        4.0,
        palette.card_bg,
        palette.card_border,
        1.0,
        0.0,
    );
    let icon_rect = Rect::new(icon_box.origin.x + 6.0, icon_box.origin.y + 6.0, 20.0, 20.0);
    canvas.icon(
        icon_rect,
        &IconSource::fluent(FluentIcon::GitBranch),
        IconRenderOptions::new(Token::ACCENT),
    );

    canvas.text(
        tr(
            locale,
            "DAG Lane Table & Inline Badge Strip",
            "DAG 泳道表格与行内多徽标折叠条",
        ),
        Rect::new(inner_x + 42.0, y, (inner_w - 42.0).max(1.0), 22.0),
        18.0,
        palette.text,
        AlignX::Start,
        AlignY::Center,
    );
    canvas.text(
        tr(
            locale,
            "Single-scroll-host virtualized DAG lanes · FluentIcon::GitBranch · 140px badge elision & +N overflow · 6 decoupled table events",
            "单滚动宿主虚拟化泳道 · FluentIcon::GitBranch 图标 · 140px 徽标省略与 +N 折叠 · 6 类解耦交互事件",
        ),
        Rect::new(inner_x + 42.0, y + 22.0, (inner_w - 42.0).max(1.0), 18.0),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );
    y += 46.0;

    // 2. 控制工具栏（两行自适应防止窄窗越界）：密度 / 三主题 / 选区模式 / 列宽重置与增量批次。
    let mut bx = inner_x;
    bx = draw_toolbar_button(
        canvas,
        KEY_DAG_DENSITY_BALANCED,
        bx,
        y,
        "Balanced 32px",
        demo.density == DagTableDensity::Balanced,
    );
    bx = draw_toolbar_button(
        canvas,
        KEY_DAG_DENSITY_COMPACT,
        bx,
        y,
        "Compact 28px",
        demo.density == DagTableDensity::Compact,
    );
    bx = draw_toolbar_button(
        canvas,
        KEY_DAG_THEME_LIGHT,
        bx + 6.0,
        y,
        "Light",
        state.theme == ThemeKind::Light,
    );
    bx = draw_toolbar_button(
        canvas,
        KEY_DAG_THEME_DARK,
        bx,
        y,
        "Dark",
        state.theme == ThemeKind::Dark,
    );
    bx = draw_toolbar_button(
        canvas,
        KEY_DAG_THEME_HC,
        bx,
        y,
        "High Contrast",
        state.theme == ThemeKind::HighContrast,
    );
    let _ = bx;
    y += 34.0;

    let mut bx2 = inner_x;
    bx2 = draw_toolbar_button(
        canvas,
        KEY_DAG_SEL_EXTENDED,
        bx2,
        y,
        "Extended Select",
        demo.selection_mode == DagSelectionMode::Extended,
    );
    bx2 = draw_toolbar_button(
        canvas,
        KEY_DAG_SEL_SINGLE,
        bx2,
        y,
        "Single Select",
        demo.selection_mode == DagSelectionMode::Single,
    );
    bx2 = draw_toolbar_button(
        canvas,
        KEY_DAG_RESET_LANE_WIDTH,
        bx2 + 6.0,
        y,
        "Reset Lane Width",
        false,
    );
    bx2 = draw_toolbar_button(
        canvas,
        KEY_DAG_SCROLL_NEAR_END,
        bx2,
        y,
        "Scroll Near End",
        false,
    );
    let _ = draw_toolbar_button(canvas, KEY_DAG_APPEND_BATCH, bx2, y, "Append Batch", false);
    y += 36.0;

    // 3. 遥测状态条与 `+N` 溢出胶囊提示条。
    let high_contrast = state.theme == ThemeKind::HighContrast;
    let footer_h = 104.0;
    let telemetry_h = 30.0;
    let table_h = (content_rect.max().y - y - telemetry_h - footer_h - 24.0).max(140.0);
    let table_rect = Rect::new(inner_x, y + telemetry_h + 8.0, inner_w, table_h);
    demo.last_table_rect.set(table_rect);

    let desc = demo.build_desc(table_rect, high_contrast);
    let lane_col_w = demo.table_state.lane_column_width(&desc, demo.max_lanes);
    let auto_cap = (table_rect.size.x / 3.0).min(DAG_LANE_COLUMN_AUTO_MAX_WIDTH);

    let telemetry_rect = Rect::new(inner_x, y, inner_w, telemetry_h);
    canvas.rect(
        telemetry_rect,
        4.0,
        palette.stage_bg,
        palette.card_border,
        1.0,
        0.0,
    );
    let telemetry_text = if let Some((row_idx, hidden)) = &demo.active_overflow_tooltip {
        format!(
            "Overflow (+{}) on row {row_idx}: [{}] · rows={} · lane_w={:.0}px (auto cap {:.0}px)",
            hidden.len(),
            hidden.join(", "),
            demo.rows.len(),
            lane_col_w,
            auto_cap,
        )
    } else {
        format!(
            "rows={} · batches={} · max_lanes={} · lane_w={:.0}px (cap {:.0}px) · stroke={:.1}px · selected={}",
            demo.rows.len(),
            demo.batches_loaded,
            demo.max_lanes,
            lane_col_w,
            auto_cap,
            desc.stroke_width(),
            demo.table_state.selected().len(),
        )
    };
    canvas.text(
        &telemetry_text,
        Rect::new(
            telemetry_rect.origin.x + 10.0,
            telemetry_rect.origin.y,
            (telemetry_rect.size.x - 20.0).max(1.0),
            telemetry_rect.size.y,
        ),
        12.0,
        palette.primary,
        AlignX::Start,
        AlignY::Center,
    );

    // 4. 主舞台：真实 `emit_dag_table` + 每行 `InlineBadgeStrip` 测量与发射。
    let visible_range = demo.table_state.visible_range(&desc, demo.rows.len());
    let scroll_y = demo.table_state.scroll_y_f64();

    // 塑形表头字形（第 0 列冻结泳道表头 + 4 个数据列表头）。
    let header_rect = desc.header_rect();
    let mut header_glyphs = Vec::new();
    let (lane_hdr_q, _) = canvas.layout_text(
        &desc.lane_column_title,
        Rect::new(
            header_rect.origin.x + 10.0,
            header_rect.origin.y,
            (lane_col_w - 16.0).max(1.0),
            header_rect.size.y,
        ),
        12.0,
        AlignX::Start,
        AlignY::Center,
    );
    header_glyphs.extend(lane_hdr_q);

    let mut col_x = header_rect.origin.x + lane_col_w;
    for col in &desc.data_columns {
        let align_x = if col.align == unbound_widgets::table::AlignX::End {
            AlignX::End
        } else {
            AlignX::Start
        };
        let (q, _) = canvas.layout_text(
            &col.title,
            Rect::new(
                col_x + 8.0,
                header_rect.origin.y,
                (col.width - 16.0).max(1.0),
                header_rect.size.y,
            ),
            12.0,
            align_x,
            AlignY::Center,
        );
        header_glyphs.extend(q);
        col_x += col.width;
    }

    // 逐可见行测量 `InlineBadgeStrip` 并塑形数据列文本字形。
    let mut visible_indices = Vec::with_capacity(visible_range.len());
    let mut row_glyph_vecs = Vec::with_capacity(visible_range.len());
    let mut pending_strips = Vec::new();

    for idx in visible_range {
        let Some(entry) = demo.rows.get(idx) else {
            continue;
        };
        let mut cell_glyphs = Vec::new();

        // 数据列 0：Summary（前置 `InlineBadgeStrip`，正文紧接 `remaining_text_x`）。
        if let Some(summary_cell) = desc.data_cell_rect(idx, 0, scroll_y, lane_col_w) {
            let inset_rect = Rect::new(
                summary_cell.origin.x + 8.0,
                summary_cell.origin.y,
                (summary_cell.size.x - 16.0).max(1.0),
                summary_cell.size.y,
            );
            let text_start_x = if !entry.badges.is_empty() {
                let strip_desc =
                    InlineBadgeStripDesc::new(inset_rect, entry.badges.clone()).with_z(desc.z + 20);
                let strip_layout = measure_inline_badge_strip(&strip_desc, |text| {
                    canvas.labels.measure(text, 11.0).x
                });
                let next_x = strip_layout.remaining_text_x;
                let mut vis_glyphs = Vec::with_capacity(strip_layout.visible.len());
                for placed in &strip_layout.visible {
                    let text_box = Rect::new(
                        placed.text_origin.x,
                        placed.rect.origin.y,
                        (placed.rect.max().x - placed.text_origin.x - 4.0).max(1.0),
                        placed.rect.size.y,
                    );
                    let (q, _) = canvas.layout_text(
                        &placed.display_text,
                        text_box,
                        11.0,
                        AlignX::Start,
                        AlignY::Center,
                    );
                    vis_glyphs.push(q);
                }
                let ov_glyphs = if let Some(ov) = &strip_layout.overflow {
                    let (q, _) = canvas.layout_text(
                        &ov.label,
                        ov.rect,
                        11.0,
                        AlignX::Center,
                        AlignY::Center,
                    );
                    q
                } else {
                    Vec::new()
                };
                pending_strips.push((
                    dag_badge_strip_node(idx),
                    strip_desc,
                    strip_layout,
                    vis_glyphs,
                    ov_glyphs,
                ));
                next_x
            } else {
                inset_rect.origin.x
            };

            let summary_text_rect = Rect::new(
                text_start_x,
                summary_cell.origin.y,
                (summary_cell.max().x - text_start_x - 8.0).max(1.0),
                summary_cell.size.y,
            );
            let (q, _) = canvas.layout_text(
                &entry.summary,
                summary_text_rect,
                12.0,
                AlignX::Start,
                AlignY::Center,
            );
            cell_glyphs.extend(q);
        }

        // 数据列 1：Owner。
        if let Some(cell) = desc.data_cell_rect(idx, 1, scroll_y, lane_col_w) {
            let (q, _) = canvas.layout_text(
                &entry.owner,
                Rect::new(
                    cell.origin.x + 8.0,
                    cell.origin.y,
                    (cell.size.x - 16.0).max(1.0),
                    cell.size.y,
                ),
                12.0,
                AlignX::Start,
                AlignY::Center,
            );
            cell_glyphs.extend(q);
        }

        // 数据列 2：Stage。
        if let Some(cell) = desc.data_cell_rect(idx, 2, scroll_y, lane_col_w) {
            let (q, _) = canvas.layout_text(
                &entry.stage,
                Rect::new(
                    cell.origin.x + 8.0,
                    cell.origin.y,
                    (cell.size.x - 16.0).max(1.0),
                    cell.size.y,
                ),
                12.0,
                AlignX::Start,
                AlignY::Center,
            );
            cell_glyphs.extend(q);
        }

        // 数据列 3：Timestamp。
        if let Some(cell) = desc.data_cell_rect(idx, 3, scroll_y, lane_col_w) {
            let (q, _) = canvas.layout_text(
                &entry.timestamp,
                Rect::new(
                    cell.origin.x + 8.0,
                    cell.origin.y,
                    (cell.size.x - 16.0).max(1.0),
                    cell.size.y,
                ),
                12.0,
                AlignX::End,
                AlignY::Center,
            );
            cell_glyphs.extend(q);
        }

        visible_indices.push(idx);
        row_glyph_vecs.push(cell_glyphs);
    }

    let table_rows: Vec<DagTableRow<'_>> = visible_indices
        .iter()
        .enumerate()
        .map(|(pos, &idx)| DagTableRow {
            index: idx,
            layout: &demo.rows[idx].layout,
            emphasis: demo.rows[idx].emphasis,
            cell_glyphs: &row_glyph_vecs[pos],
        })
        .collect();

    let table_out = emit_dag_table(
        KEY_DAG_TABLE,
        &desc,
        &demo.table_state,
        demo.rows.len(),
        demo.max_lanes,
        &table_rows,
        &header_glyphs,
        ControlState::default(),
    );
    canvas.control_output(KEY_DAG_TABLE, &table_out);

    // 发射各可见行的 `InlineBadgeStrip`（裁剪在表格主体视口内）。
    canvas.begin_clip(desc.body_rect());
    for (strip_node, strip_desc, strip_layout, vis_glyphs, ov_glyphs) in &pending_strips {
        let vis_slices: Vec<&[unbound_text::GlyphQuad]> =
            vis_glyphs.iter().map(Vec::as_slice).collect();
        let strip_out = emit_inline_badge_strip(
            *strip_node,
            strip_desc,
            strip_layout,
            &vis_slices,
            ov_glyphs,
        );
        canvas.control_output(*strip_node, &strip_out);
    }
    canvas.end_clip();

    // 5. 底部解耦事件日志卡（实时回显 6 类事件与累计计数）。
    let log_y = table_rect.max().y + 10.0;
    let log_rect = Rect::new(inner_x, log_y, inner_w, footer_h);
    canvas.rect(
        log_rect,
        8.0,
        palette.card_bg,
        palette.card_border,
        1.0,
        0.0,
    );
    let header_summary = format!(
        "{}  |  click={} · dbl={} · sel={} · ctx={} · hover={} · near_end={}",
        tr(locale, "Event Log", "事件日志"),
        demo.click_count,
        demo.double_click_count,
        demo.selection_change_count,
        demo.context_menu_count,
        demo.hover_change_count,
        demo.scroll_near_end_count,
    );
    canvas.text(
        &header_summary,
        Rect::new(
            log_rect.origin.x + 12.0,
            log_rect.origin.y + 6.0,
            (inner_w - 24.0).max(1.0),
            18.0,
        ),
        12.0,
        palette.text,
        AlignX::Start,
        AlignY::Center,
    );
    for (i, line) in demo.event_log.iter().rev().take(4).enumerate() {
        canvas.text(
            line,
            Rect::new(
                log_rect.origin.x + 12.0,
                log_rect.origin.y + 26.0 + (i as f32) * 18.0,
                (inner_w - 24.0).max(1.0),
                18.0,
            ),
            12.0,
            palette.text_muted,
            AlignX::Start,
            AlignY::Center,
        );
    }
}

/// 记录最近一次交互修饰键，供点击多选与区间连选复用。
pub fn update_dag_table_modifiers(primary: bool, shift: bool, state: &mut GalleryState) {
    state.dag_table_demo.last_modifiers = SelectionModifiers { primary, shift };
}

/// 处理 `PageId::DagTable` 页面点击（工具栏按钮、表格行选区、`+N` 溢出胶囊），返回是否已消费。
pub fn handle_dag_table_click(node: u64, state: &mut GalleryState) -> bool {
    let high_contrast = state.theme == ThemeKind::HighContrast;
    match node {
        KEY_DAG_DENSITY_BALANCED => {
            state.dag_table_demo.density = DagTableDensity::Balanced;
            state
                .dag_table_demo
                .push_log("Density switched to Balanced (32px).");
            state.bump();
            true
        }
        KEY_DAG_DENSITY_COMPACT => {
            state.dag_table_demo.density = DagTableDensity::Compact;
            state
                .dag_table_demo
                .push_log("Density switched to Compact (28px).");
            state.bump();
            true
        }
        KEY_DAG_THEME_LIGHT => {
            state.theme = ThemeKind::Light;
            state.dag_table_demo.push_log("Theme switched to Light.");
            state.bump();
            true
        }
        KEY_DAG_THEME_DARK => {
            state.theme = ThemeKind::Dark;
            state.dag_table_demo.push_log("Theme switched to Dark.");
            state.bump();
            true
        }
        KEY_DAG_THEME_HC => {
            state.theme = ThemeKind::HighContrast;
            state
                .dag_table_demo
                .push_log("Theme switched to HighContrast (2.5px stroke + double encoding).");
            state.bump();
            true
        }
        KEY_DAG_SEL_EXTENDED => {
            state.dag_table_demo.selection_mode = DagSelectionMode::Extended;
            state
                .dag_table_demo
                .push_log("SelectionMode switched to Extended.");
            state.bump();
            true
        }
        KEY_DAG_SEL_SINGLE => {
            state.dag_table_demo.selection_mode = DagSelectionMode::Single;
            state
                .dag_table_demo
                .push_log("SelectionMode switched to Single.");
            state.bump();
            true
        }
        KEY_DAG_RESET_LANE_WIDTH => {
            state.dag_table_demo.table_state.reset_lane_column_width();
            state
                .dag_table_demo
                .push_log("Reset frozen lane column width to auto recommendation.");
            state.bump();
            true
        }
        KEY_DAG_SCROLL_NEAR_END => {
            let rect = state.dag_table_demo.last_table_rect.get();
            let desc = state.dag_table_demo.build_desc(rect, high_contrast);
            let total = state.dag_table_demo.rows.len();
            let max_y = desc.virtual_list(total).total_height_f64();
            if let Some(ev) = state
                .dag_table_demo
                .table_state
                .jump_to_offset_f64(&desc, total, max_y)
            {
                state.dag_table_demo.record_events(vec![ev]);
            }
            state.bump();
            true
        }
        KEY_DAG_APPEND_BATCH => {
            state.dag_table_demo.append_next_batch();
            state.bump();
            true
        }
        _ => {
            let total = state.dag_table_demo.rows.len();
            if let Some(row_idx) = decode_dag_overflow_node(node, total) {
                let hidden = collect_overflow_labels(&state.dag_table_demo, row_idx, high_contrast);
                state.dag_table_demo.push_log(format!(
                    "Overflow pill clicked on row {row_idx}: hidden=[{}]",
                    hidden.join(", ")
                ));
                state.dag_table_demo.active_overflow_tooltip = Some((row_idx, hidden));
                state.bump();
                return true;
            }
            if let Some(row_idx) = decode_dag_row_node(node, total) {
                let ordered = state.dag_table_demo.ordered_ids.clone();
                let mods = state.dag_table_demo.last_modifiers;
                let mode = state.dag_table_demo.selection_mode;
                let events = state
                    .dag_table_demo
                    .table_state
                    .click_row(&ordered, row_idx, mods, mode);
                state.dag_table_demo.record_events(events);
                state.bump();
                return true;
            }
            false
        }
    }
}

/// 处理表格行双击事件，返回是否已消费。
pub fn handle_dag_table_double_click(node: u64, state: &mut GalleryState) -> bool {
    let total = state.dag_table_demo.rows.len();
    if let Some(row_idx) = decode_dag_row_node(node, total) {
        let ordered = state.dag_table_demo.ordered_ids.clone();
        if let Some(ev) = state
            .dag_table_demo
            .table_state
            .double_click_row(&ordered, row_idx)
        {
            state.dag_table_demo.record_events(vec![ev]);
            state.bump();
            return true;
        }
    }
    false
}

/// 处理表格行右键上下文菜单请求事件，返回是否已消费。
pub fn handle_dag_table_context_menu(node: u64, pos: Vec2, state: &mut GalleryState) -> bool {
    let total = state.dag_table_demo.rows.len();
    if let Some(row_idx) = decode_dag_row_node(node, total) {
        let ordered = state.dag_table_demo.ordered_ids.clone();
        let mode = state.dag_table_demo.selection_mode;
        let events = state
            .dag_table_demo
            .table_state
            .context_menu_row(&ordered, row_idx, pos, mode);
        state.dag_table_demo.record_events(events);
        state.bump();
        return true;
    }
    false
}

/// 处理冻结泳道列拖拽调宽开始，返回是否已消费。
pub fn handle_dag_table_drag_start(node: u64, pos: Vec2, state: &mut GalleryState) -> bool {
    if node != dag_lane_resize_node(KEY_DAG_TABLE) {
        return false;
    }
    let rect = state.dag_table_demo.last_table_rect.get();
    let desc = state
        .dag_table_demo
        .build_desc(rect, state.theme == ThemeKind::HighContrast);
    let current_w = state
        .dag_table_demo
        .table_state
        .lane_column_width(&desc, state.dag_table_demo.max_lanes);
    let anchor_x = rect.origin.x + current_w;
    state
        .dag_table_demo
        .table_state
        .begin_lane_resize(anchor_x, current_w);
    if state
        .dag_table_demo
        .table_state
        .update_lane_resize(&desc, pos.x)
    {
        state.bump();
    }
    true
}

/// 处理冻结泳道列拖拽调宽更新，返回是否已消费。
pub fn handle_dag_table_drag_move(pos: Vec2, state: &mut GalleryState) -> bool {
    if !state.dag_table_demo.table_state.is_resizing_lane_column() {
        return false;
    }
    let rect = state.dag_table_demo.last_table_rect.get();
    let desc = state
        .dag_table_demo
        .build_desc(rect, state.theme == ThemeKind::HighContrast);
    if state
        .dag_table_demo
        .table_state
        .update_lane_resize(&desc, pos.x)
    {
        state.bump();
    }
    true
}

/// 结束冻结泳道列拖拽调宽，返回是否已消费。
pub fn handle_dag_table_pointer_up(state: &mut GalleryState) -> bool {
    if !state.dag_table_demo.table_state.is_resizing_lane_column() {
        return false;
    }
    state.dag_table_demo.table_state.end_lane_resize();
    let rect = state.dag_table_demo.last_table_rect.get();
    let desc = state
        .dag_table_demo
        .build_desc(rect, state.theme == ThemeKind::HighContrast);
    let final_w = state
        .dag_table_demo
        .table_state
        .lane_column_width(&desc, state.dag_table_demo.max_lanes);
    state
        .dag_table_demo
        .push_log(format!("Lane column resized to {final_w:.0}px."));
    state.bump();
    true
}

/// 处理表格行与 `+N` 溢出胶囊悬停进入事件。
pub fn handle_dag_table_node_enter(node: u64, state: &mut GalleryState) -> bool {
    let total = state.dag_table_demo.rows.len();
    if let Some(row_idx) = decode_dag_row_node(node, total) {
        let node_id = state.dag_table_demo.ordered_ids[row_idx];
        if let Some(ev) = state.dag_table_demo.table_state.set_hovered(Some(node_id)) {
            state.dag_table_demo.record_events(vec![ev]);
            return true;
        }
    } else if let Some(row_idx) = decode_dag_overflow_node(node, total) {
        let hidden = collect_overflow_labels(
            &state.dag_table_demo,
            row_idx,
            state.theme == ThemeKind::HighContrast,
        );
        state.dag_table_demo.active_overflow_tooltip = Some((row_idx, hidden));
        return true;
    }
    false
}

/// 处理表格行悬停离开事件。
pub fn handle_dag_table_node_leave(node: u64, state: &mut GalleryState) -> bool {
    let total = state.dag_table_demo.rows.len();
    if let Some(row_idx) = decode_dag_row_node(node, total) {
        let node_id = state.dag_table_demo.ordered_ids[row_idx];
        if state.dag_table_demo.table_state.hovered() == Some(node_id)
            && let Some(ev) = state.dag_table_demo.table_state.set_hovered(None)
        {
            state.dag_table_demo.record_events(vec![ev]);
            return true;
        }
    }
    false
}

/// 处理表格视口内滚轮滚动，触发 `ScrollNearEnd` 时自动追加下一批拓扑数据。
pub fn handle_dag_table_wheel(pos: Vec2, delta_y: f32, state: &mut GalleryState) -> bool {
    let rect = state.dag_table_demo.last_table_rect.get();
    if !rect.contains_point(pos) {
        return false;
    }
    let desc = state
        .dag_table_demo
        .build_desc(rect, state.theme == ThemeKind::HighContrast);
    let total = state.dag_table_demo.rows.len();
    if let Some(ev) =
        state
            .dag_table_demo
            .table_state
            .scroll_by_f64(&desc, total, f64::from(-delta_y))
    {
        state.dag_table_demo.record_events(vec![ev]);
    }
    state.bump();
    true
}

/// 处理键盘上下焦点导航（含 `Shift` 区间连选）。
pub fn handle_dag_table_key_nav(
    delta: isize,
    extend_selection: bool,
    state: &mut GalleryState,
) -> bool {
    let ordered = state.dag_table_demo.ordered_ids.clone();
    let mode = state.dag_table_demo.selection_mode;
    let events =
        state
            .dag_table_demo
            .table_state
            .move_focus(&ordered, delta, extend_selection, mode);
    if !events.is_empty() {
        state.dag_table_demo.record_events(events);
        state.bump();
        return true;
    }
    false
}

/// 收集指定行被 `InlineBadgeStrip` 折叠隐藏的原始徽标文案列表。
fn collect_overflow_labels(
    demo: &DagTableDemoState,
    row_index: usize,
    high_contrast: bool,
) -> Vec<String> {
    let Some(entry) = demo.rows.get(row_index) else {
        return Vec::new();
    };
    let rect = demo.last_table_rect.get();
    let desc = demo.build_desc(rect, high_contrast);
    let lane_col_w = demo.table_state.lane_column_width(&desc, demo.max_lanes);
    let Some(cell) = desc.data_cell_rect(row_index, 0, demo.table_state.scroll_y_f64(), lane_col_w)
    else {
        return Vec::new();
    };
    let inset = Rect::new(
        cell.origin.x + 8.0,
        cell.origin.y,
        (cell.size.x - 16.0).max(1.0),
        cell.size.y,
    );
    let strip_desc = InlineBadgeStripDesc::new(inset, entry.badges.clone());
    let layout = measure_inline_badge_strip(&strip_desc, |s| s.len() as f32 * 6.5);
    layout
        .overflow
        .map(|ov| {
            ov.hidden_indices
                .into_iter()
                .filter_map(|i| entry.badges.get(i).map(|item| item.text.clone()))
                .collect()
        })
        .unwrap_or_default()
}
