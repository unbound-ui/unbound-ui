//! 独立实时性能监测器组件（`PerformanceMonitor`，ADR-0071）。
//!
//! 面向所有下游应用与 Showcase 提供统一的只读性能快照（[`PerformanceSnapshot`]）与
//! 多形态可视化组件（[`PerformanceMonitorDesc`] / [`PerformanceMonitorState`]）：
//! - **Compact**：紧凑单行浮层胶囊（状态指示灯 + FPS/帧耗时 + 真实实时迷你柱状折线）；
//! - **Standard**：标准浮层卡片（应用内亚克力底板、核心三组指标摘要、真实滚动曲线与预算参考线）；
//! - **Expanded**：嵌入式完整详情面板（四联 KPI 卡片、可切换指标滚动曲线、CPU/GPU 阶段拆解条、
//!   缓冲池/TLSF/图集水位与下游自定义指标区）。
//!
//! 本模块严格遵守单向分层边界：仅消费只读快照与纯值配置，绝不反向依赖 `unbound-app`。

use crate::ergonomics::{AlignX, AlignY};
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::GpuPayload;
use unbound_gpu::{FrameTiming, GpuMemoryWatermark, GpuPrimitiveInstance};
use unbound_icons::{FluentIcon, IconSource};
use unbound_input::{
    ActivationPolicy, CursorKind, FocusId, FocusNode, FocusScope, HitRegion, RovingOrientation,
    RovingPolicy, ScopeId, TabNavigationMode,
};
use unbound_math::{Rect, RectAnchor, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;
use unbound_theme::typography::{font_size, weight};

use crate::overlay::{ACRYLIC_OVERLAY_RADIUS, AcrylicPreset, BackdropRequest};
use crate::primitive::{
    dashed_line_stroke, glyphs as emit_glyphs, outlined, polyline_stroke, surface,
};
use crate::surface_chrome::{
    OverlayElevationTier, SurfaceChrome, SurfaceContext, SurfaceOverride, SurfaceStyle,
};
use crate::{
    ControlState, FocusEmit, IconDrawCommand, IconRenderOptions, PointerPhase, WidgetOutput,
};

pub mod status_bar_item;
pub mod telemetry_types;
pub use status_bar_item::{
    PerfMetricSection, PerfStatusBarAction, PerfStatusBarItemDesc, PerfStatusBarItemState,
    PerfStatusBarStyle, PerfStatusLabels, PerfStatusNoisePolicy, emit_perf_status_bar_item,
    emit_perf_status_bar_item_with_shaper, perf_status_flyout_overlay_key,
};
pub use telemetry_types::{
    AllocatorStatsSnapshot, CapturedPass, CapturedPrimitive, CapturedResourcePreview,
    DEFAULT_MAX_CAPTURED_PRIMITIVES, DEFAULT_OVERDRAW_GRID_COLS, DEFAULT_OVERDRAW_GRID_ROWS,
    DroppedFrameSpike, FrameCaptureSnapshot, MetricAvailability, OverdrawSummary,
    PerformanceBaselineSample, PerformanceDiffReport, PerformanceMetricDelta,
    PerformanceRecordingSummary, RamLedger, TelemetryMode, VramLedgerSnapshot,
};

/// 默认滑动历史窗口容量（帧）。
pub const DEFAULT_PERF_HISTORY_CAP: usize = 120;
/// 默认单帧目标预算（毫秒，对应 60 FPS）。
pub const DEFAULT_PERF_BUDGET_MS: f32 = 16.666_666;
/// 浮层停靠默认外边距（逻辑像素）。
pub const DEFAULT_PERF_MARGIN: f32 = 14.0;
/// Compact 胶囊默认尺寸。
pub const COMPACT_HUD_SIZE: Vec2 = Vec2::new(240.0, 36.0);
/// Standard 浮层卡片默认尺寸（容纳顶栏、双栏 KPI、4 档指标标签、图表区、CPU/GPU 占比条与底栏，杜绝溢出）。
pub const STANDARD_HUD_SIZE: Vec2 = Vec2::new(316.0, 304.0);
/// Expanded 嵌入式面板默认最小尺寸。
pub const EXPANDED_PANEL_MIN_SIZE: Vec2 = Vec2::new(520.0, 320.0);

const LAYER: unbound_input::HitLayer = unbound_input::HitLayer::Flow;
const TOGGLE_KEY_SALT: u64 = 0x5045_5246_0000_0001;
const METRIC_KEY_SALT: u64 = 0x5045_5246_0000_0002;
const PAUSE_KEY_SALT: u64 = 0x5045_5246_0000_0003;
const CORNER_KEY_SALT: u64 = 0x5045_5246_0000_0004;
const EXPAND_KEY_SALT: u64 = 0x5045_5246_0000_0005;
const COPY_KEY_SALT: u64 = 0x5045_5246_0000_0006;
const METRIC_TAB_KEY_BASE: u64 = 0x5045_5246_0000_0010;

/// 派生「展开/收起（Compact ↔ Standard）」切换按钮的稳定子节点键。
#[must_use]
pub const fn toggle_button_key(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ TOGGLE_KEY_SALT
}

/// 派生「循环切换滚动曲线指标」按钮的稳定子节点键。
#[must_use]
pub const fn metric_button_key(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ METRIC_KEY_SALT
}

/// 派生「冻结/恢复采样」按钮的稳定子节点键。
#[must_use]
pub const fn pause_button_key(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ PAUSE_KEY_SALT
}

/// 派生「切换停靠角落」按钮的稳定子节点键。
#[must_use]
pub const fn corner_button_key(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ CORNER_KEY_SALT
}

/// 派生「展开/还原完整分析面板（Standard ↔ Expanded）」按钮的稳定子节点键。
#[must_use]
pub const fn expand_button_key(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ EXPAND_KEY_SALT
}

/// 派生「复制性能快照摘要」按钮的稳定子节点键。
#[must_use]
pub const fn copy_button_key(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ COPY_KEY_SALT
}

/// 派生第 `index` 个（`0..4`）指标分段标签的稳定子节点键。
#[must_use]
pub const fn metric_tab_key(node: u64, index: usize) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (METRIC_TAB_KEY_BASE + index as u64)
}

/// 判断给定节点键是否属于以 `node` 为根的 `PerformanceMonitor` 可聚焦子控件。
#[must_use]
pub const fn is_performance_monitor_focus_key(node: u64, key: u64) -> bool {
    key == toggle_button_key(node)
        || key == metric_button_key(node)
        || key == pause_button_key(node)
        || key == corner_button_key(node)
        || key == expand_button_key(node)
        || key == copy_button_key(node)
        || key == metric_tab_key(node, 0)
        || key == metric_tab_key(node, 1)
        || key == metric_tab_key(node, 2)
        || key == metric_tab_key(node, 3)
}

/// 判断给定节点键是否属于以 `node` 为根的 `PerformanceMonitor` 浮层本体或其任一子控件。
#[must_use]
pub const fn is_performance_monitor_key(node: u64, key: u64) -> bool {
    key == node || is_performance_monitor_focus_key(node, key)
}

/// 构造 `PerformanceMonitor` 独立的地标漫游焦点作用域（`is_landmark = true` + 单停点 `Roving`）。
#[must_use]
const fn perf_monitor_focus_scope(node: u64) -> FocusScope {
    FocusScope::new(ScopeId::from_raw(node))
        .with_landmark(true)
        .with_navigation(TabNavigationMode::Once)
        .with_roving(RovingPolicy::linear(RovingOrientation::Both, true))
}

/// 构造 `PerformanceMonitor` 内部标准按钮/分段标签的焦点节点。
#[must_use]
const fn perf_monitor_button_focus_node(key: u64) -> FocusNode {
    FocusNode::new(FocusId::new(key)).with_activation(ActivationPolicy::Button)
}

/// 单帧 CPU 分阶段耗时（毫秒）。
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct CpuStageTiming {
    /// 动画与定时器推进耗时。
    pub tick_ms: f32,
    /// 声明式视图构建耗时。
    pub view_ms: f32,
    /// 布局求解耗时。
    pub layout_ms: f32,
    /// 场景 diff 与增量上传准备耗时。
    pub upload_ms: f32,
    /// 命令提交与呈现调度耗时。
    pub render_ms: f32,
}

impl CpuStageTiming {
    /// CPU 各阶段累计总耗时（毫秒）。
    #[must_use]
    pub fn total_ms(&self) -> f32 {
        (self.tick_ms.max(0.0)
            + self.view_ms.max(0.0)
            + self.layout_ms.max(0.0)
            + self.upload_ms.max(0.0)
            + self.render_ms.max(0.0))
        .max(0.0)
    }
}

/// 单帧 GPU 分阶段增量耗时（毫秒）。
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct GpuStageTiming {
    pub scatter_ms: f32,
    pub cull_ms: f32,
    pub sort_ms: f32,
    pub indirect_ms: f32,
    pub graphics_ms: f32,
    pub total_ms: f32,
}

impl From<FrameTiming> for GpuStageTiming {
    fn from(timing: FrameTiming) -> Self {
        let (scatter_ms, cull_ms, sort_ms, indirect_ms, graphics_ms) = timing.stage_durations_ms();
        Self {
            scatter_ms,
            cull_ms,
            sort_ms,
            indirect_ms,
            graphics_ms,
            total_ms: timing.total_ms.max(0.0),
        }
    }
}

/// 引擎内部缓冲池与图集水位快照（零新增 OS 依赖）。
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct ResourceWatermarks {
    pub pool_live_bytes: u32,
    pub pool_capacity_bytes: u32,
    pub pool_live_slots: u32,
    pub tlsf_allocated_bytes: u32,
    pub tlsf_capacity_bytes: u32,
    pub tlsf_fragmentation: f32,
    pub glyph_atlas_bytes: u32,
}

impl From<GpuMemoryWatermark> for ResourceWatermarks {
    fn from(wm: GpuMemoryWatermark) -> Self {
        Self {
            pool_live_bytes: wm.pool_live_bytes,
            pool_capacity_bytes: wm.pool_capacity_bytes,
            pool_live_slots: wm.pool_live_slots,
            tlsf_allocated_bytes: wm.tlsf_allocated_bytes,
            tlsf_capacity_bytes: wm.tlsf_capacity_bytes,
            tlsf_fragmentation: wm.tlsf_fragmentation,
            glyph_atlas_bytes: 0,
        }
    }
}

/// 滑动历史窗口内的单帧采样点。
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct PerformanceFrameSample {
    /// 本帧实际工作耗时（毫秒，不受按需重绘空闲休眠污染）。
    pub work_ms: f32,
    /// 与上一呈现帧之间的时间间隔（毫秒）。
    pub interval_ms: f32,
    /// 可选 GPU 总耗时（毫秒）。
    pub gpu_ms: Option<f32>,
    /// 本帧上传至 GPU 的字节数。
    pub upload_bytes: u32,
    /// 本帧绘制调用数。
    pub draw_calls: u32,
    /// 本帧提交图元数。
    pub primitives: u32,
    /// 本帧是否由按需重绘空闲休眠（`> 250 ms`）唤醒。
    pub is_idle_wake: bool,
}

/// 性能状态严重度分级（用于状态栏指示灯、徽章与浮层语义着色）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum PerfSeverity {
    /// 空闲/静止态（按需重绘未活跃或尚无采样）。
    #[default]
    Idle,
    /// 健康态（帧耗时远低于预算）。
    Good,
    /// 信息提示态（常规状态或轻度业务事件）。
    Info,
    /// 警戒态（接近帧预算或业务指标出现警告）。
    Caution,
    /// 严重告警态（超出帧预算或业务指标出现错误）。
    Critical,
}

impl PerfSeverity {
    /// 返回严重度单调排序权重（`Idle = 0` .. `Critical = 4`）。
    #[must_use]
    pub const fn rank(&self) -> u8 {
        match self {
            Self::Idle => 0,
            Self::Good => 1,
            Self::Info => 2,
            Self::Caution => 3,
            Self::Critical => 4,
        }
    }

    /// 合并两个严重度并返回更高一级。
    #[must_use]
    pub const fn max_severity(self, other: Self) -> Self {
        if self.rank() >= other.rank() {
            self
        } else {
            other
        }
    }

    /// 根据 [`PerformanceSnapshot`] 的空闲状态与帧预算占比派生严重度。
    #[must_use]
    pub fn from_snapshot(snapshot: &PerformanceSnapshot) -> Self {
        if snapshot.is_idle {
            return Self::Idle;
        }
        let ratio = snapshot.budget_ratio();
        if ratio >= 1.0 {
            Self::Critical
        } else if ratio >= 0.75 {
            Self::Caution
        } else {
            Self::Good
        }
    }

    /// 状态圆点语义色令牌（Fluent 2）。
    #[must_use]
    pub const fn dot_token(&self) -> Token {
        match self {
            Self::Idle => Token::TEXT_SECONDARY,
            Self::Good => Token::SUCCESS,
            Self::Info => Token::INFO,
            Self::Caution => Token::WARNING,
            Self::Critical => Token::ERROR,
        }
    }

    /// 柔和底板语义色令牌（用于告警胶囊或徽章背景）。
    #[must_use]
    pub const fn soft_surface_token(&self) -> Token {
        match self {
            Self::Idle => Token::SECONDARY_SOFT,
            Self::Good => Token::SUCCESS_SOFT,
            Self::Info => Token::INFO_SOFT,
            Self::Caution => Token::WARNING_SOFT,
            Self::Critical => Token::ERROR_SOFT,
        }
    }

    /// 描边语义色令牌（Fluent 2）。
    #[must_use]
    pub const fn border_token(&self) -> Token {
        match self {
            Self::Idle => Token::CONTROL_STROKE_SUBTLE,
            Self::Good => Token::SUCCESS,
            Self::Info => Token::INFO,
            Self::Caution => Token::WARNING,
            Self::Critical => Token::ERROR,
        }
    }

    /// 文本语义色令牌（Fluent 2）。
    #[must_use]
    pub const fn text_token(&self) -> Token {
        match self {
            Self::Idle => Token::TEXT_SECONDARY,
            Self::Good => Token::SUCCESS,
            Self::Info => Token::INFO,
            Self::Caution => Token::WARNING,
            Self::Critical => Token::ERROR,
        }
    }
}

/// 下游应用可追加注册的业务自定义指标项。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomMetric {
    pub label: String,
    pub value: String,
    pub detail: Option<String>,
    /// 可选单条指标严重度（用于自动上浮状态栏严重度与浮层语义着色）。
    pub severity: Option<PerfSeverity>,
    /// 可选逻辑分组标题（未指定时归入默认自定义指标分组）。
    pub group: Option<String>,
}

impl CustomMetric {
    /// 创建一条自定义性能指标。
    #[must_use]
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            detail: None,
            severity: None,
            group: None,
        }
    }

    /// 追加可选补充说明。
    #[must_use]
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// 设置该条指标的独立严重度分级。
    #[must_use]
    pub const fn with_severity(mut self, severity: PerfSeverity) -> Self {
        self.severity = Some(severity);
        self
    }

    /// 设置该条指标的逻辑分组标题。
    #[must_use]
    pub fn with_group(mut self, group: impl Into<String>) -> Self {
        self.group = Some(group.into());
        self
    }
}

/// 运行时每帧汇总的只读性能快照（`GLOSSARY.md`：性能快照）。
#[derive(Clone, Debug, PartialEq)]
pub struct PerformanceSnapshot {
    /// 平滑显示帧率（FPS）。
    pub fps: f32,
    /// 滑动窗口内有效活跃帧的 1% Low 帧率（FPS）。
    pub fps_1_percent_low: f32,
    /// 当前/节流显示帧工作耗时（毫秒）。
    pub frame_ms: f32,
    /// 滑动窗口内有效帧平均工作耗时（毫秒）。
    pub frame_ms_avg: f32,
    /// 滑动窗口内有效帧 P95 工作耗时（毫秒）。
    pub frame_ms_p95: f32,
    /// 目标单帧预算（毫秒）。
    pub budget_ms: f32,
    /// 窗口是否处于按需重绘静止状态。
    pub is_idle: bool,
    /// 信息性展示：当前帧率上限（`0` 表示无限制）。
    pub fps_limit: u32,
    /// CPU 分阶段耗时。
    pub cpu: CpuStageTiming,
    /// 按需非阻塞 GPU 分阶段耗时；关闭或硬件不支持时为 `None`（界面显示 `N/A`）。
    pub gpu: Option<GpuStageTiming>,
    /// 本帧提交的图元总数。
    pub submitted_primitives: u32,
    /// 经视口剔除后的可见图元数。
    pub visible_primitives: u32,
    /// 本帧字形实例数。
    pub glyph_count: u32,
    /// 本帧绘制调用数。
    pub draw_calls: u32,
    /// 本帧上传字节数。
    pub upload_bytes: u32,
    /// 本帧是否走增量补丁路径（`false` 表示全量上传）。
    pub incremental_upload: bool,
    /// 引擎内部缓冲池与图集水位。
    pub watermarks: ResourceWatermarks,
    /// 滑动窗口帧历史（按时间升序，最多 120 帧）。
    pub history: Vec<PerformanceFrameSample>,
    /// 下游应用注册的自定义指标。
    pub custom_metrics: Vec<CustomMetric>,
}

impl Default for PerformanceSnapshot {
    fn default() -> Self {
        Self {
            fps: 0.0,
            fps_1_percent_low: 0.0,
            frame_ms: 0.0,
            frame_ms_avg: 0.0,
            frame_ms_p95: 0.0,
            budget_ms: DEFAULT_PERF_BUDGET_MS,
            is_idle: true,
            fps_limit: 0,
            cpu: CpuStageTiming::default(),
            gpu: None,
            submitted_primitives: 0,
            visible_primitives: 0,
            glyph_count: 0,
            draw_calls: 0,
            upload_bytes: 0,
            incremental_upload: true,
            watermarks: ResourceWatermarks::default(),
            history: Vec::new(),
            custom_metrics: Vec::new(),
        }
    }
}

impl PerformanceSnapshot {
    /// 计算真实帧预算占比（`0.0..`），绝不使用硬编码字面量。
    #[must_use]
    pub fn budget_ratio(&self) -> f32 {
        let budget = self.budget_ms.max(0.1);
        (self.frame_ms.max(0.0) / budget).clamp(0.0, 9.99)
    }

    /// 计算真实帧预算百分比（例如 `42.5` 表示 `42.5%`）。
    #[must_use]
    pub fn budget_percent(&self) -> f32 {
        self.budget_ratio() * 100.0
    }

    /// 供组件目录预览与文档测试使用的确定性真实样本快照。
    #[must_use]
    pub fn catalog_preview() -> Self {
        let mut history = Vec::with_capacity(48);
        for i in 0..48u32 {
            // 确定性阶梯采样，模拟真实活跃工作负载波动。
            let work_ms = 3.2 + ((i * 7) % 11) as f32 * 0.35;
            history.push(PerformanceFrameSample {
                work_ms,
                interval_ms: 8.33,
                gpu_ms: Some(work_ms * 0.42),
                upload_bytes: 4096 + (i % 4) * 1024,
                draw_calls: 2 + (i % 2),
                primitives: 640 + i * 2,
                is_idle_wake: false,
            });
        }
        Self {
            fps: 120.0,
            fps_1_percent_low: 112.0,
            frame_ms: 4.6,
            frame_ms_avg: 4.5,
            frame_ms_p95: 6.4,
            budget_ms: 8.333_333,
            is_idle: false,
            fps_limit: 120,
            cpu: CpuStageTiming {
                tick_ms: 0.35,
                view_ms: 1.15,
                layout_ms: 0.82,
                upload_ms: 0.48,
                render_ms: 0.60,
            },
            gpu: Some(GpuStageTiming {
                scatter_ms: 0.12,
                cull_ms: 0.24,
                sort_ms: 0.31,
                indirect_ms: 0.08,
                graphics_ms: 1.18,
                total_ms: 1.93,
            }),
            submitted_primitives: 734,
            visible_primitives: 682,
            glyph_count: 412,
            draw_calls: 2,
            upload_bytes: 6144,
            incremental_upload: true,
            watermarks: ResourceWatermarks {
                pool_live_bytes: 184_320,
                pool_capacity_bytes: 1_048_576,
                pool_live_slots: 12,
                tlsf_allocated_bytes: 262_144,
                tlsf_capacity_bytes: 1_048_576,
                tlsf_fragmentation: 0.04,
                glyph_atlas_bytes: 524_288,
            },
            history,
            custom_metrics: vec![CustomMetric::new("Assets", "248 cached")],
        }
    }

    /// 格式化便于复制与排障的纯文本性能快照摘要。
    #[must_use]
    pub fn format_summary(&self) -> String {
        let gpu = self
            .gpu
            .map_or_else(|| "N/A".to_owned(), |g| format!("{:.2} ms", g.total_ms));
        format!(
            "FPS: {:.0} (1% Low {:.0}) | Frame: {:.2} ms (P95 {:.1}, Budget {:.1} ms) | CPU: {:.2} ms | GPU: {gpu} | Primitives: {}/{} | Glyphs: {} | Draw: {} dc | Upload: {}",
            self.fps,
            self.fps_1_percent_low,
            self.frame_ms,
            self.frame_ms_p95,
            self.budget_ms,
            self.cpu.total_ms(),
            self.visible_primitives,
            self.submitted_primitives,
            self.glyph_count,
            self.draw_calls,
            format_bytes_compact(self.upload_bytes),
        )
    }
}

/// 性能监测器展示形态。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum PerformanceMonitorMode {
    /// 紧凑单行浮层胶囊（FPS · ms · 迷你折线）。
    Compact,
    /// 标准浮层卡片（三组摘要 + 滚动曲线 + 预算线）。
    #[default]
    Standard,
    /// 嵌入式完整面板（KPI 卡片 + 滚动曲线 + CPU/GPU 阶段拆解 + 池水位 + 自定义指标）。
    Expanded,
}

/// 浮层停靠角落。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum PerformanceMonitorCorner {
    TopLeft,
    TopRight,
    BottomLeft,
    #[default]
    BottomRight,
}

impl PerformanceMonitorCorner {
    /// 按顺时针顺序轮换停靠角落，便于一键避让下方内容。
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::BottomRight => Self::BottomLeft,
            Self::BottomLeft => Self::TopLeft,
            Self::TopLeft => Self::TopRight,
            Self::TopRight => Self::BottomRight,
        }
    }
}

impl From<PerformanceMonitorCorner> for RectAnchor {
    #[inline]
    fn from(corner: PerformanceMonitorCorner) -> Self {
        match corner {
            PerformanceMonitorCorner::TopLeft => Self::TopLeft,
            PerformanceMonitorCorner::TopRight => Self::TopRight,
            PerformanceMonitorCorner::BottomLeft => Self::BottomLeft,
            PerformanceMonitorCorner::BottomRight => Self::BottomRight,
        }
    }
}

/// 滚动曲线当前展示的指标序列。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum PerformanceChartMetric {
    #[default]
    FrameTimeMs,
    GpuTimeMs,
    UploadBytes,
    DrawCalls,
}

impl PerformanceChartMetric {
    /// 全部四档指标顺序，供分段标签页直接渲染与索引。
    pub const ALL: [Self; 4] = [
        Self::FrameTimeMs,
        Self::GpuTimeMs,
        Self::UploadBytes,
        Self::DrawCalls,
    ];

    /// 循环切换至下一个曲线指标。
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::FrameTimeMs => Self::GpuTimeMs,
            Self::GpuTimeMs => Self::UploadBytes,
            Self::UploadBytes => Self::DrawCalls,
            Self::DrawCalls => Self::FrameTimeMs,
        }
    }

    /// 返回指标英文短标签。
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::FrameTimeMs => "Frame ms",
            Self::GpuTimeMs => "GPU ms",
            Self::UploadBytes => "Upload B",
            Self::DrawCalls => "Draw calls",
        }
    }

    /// 返回用于四档分段标签页的紧凑标签。
    #[must_use]
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::FrameTimeMs => "Frame ms",
            Self::GpuTimeMs => "GPU ms",
            Self::UploadBytes => "Upload",
            Self::DrawCalls => "Draws",
        }
    }

    /// 从单个采样点提取对应数值。
    #[must_use]
    pub fn sample_value(self, sample: &PerformanceFrameSample) -> f32 {
        match self {
            Self::FrameTimeMs => sample.work_ms.max(0.0),
            Self::GpuTimeMs => sample.gpu_ms.unwrap_or(0.0).max(0.0),
            Self::UploadBytes => sample.upload_bytes as f32,
            Self::DrawCalls => sample.draw_calls as f32,
        }
    }
}

/// 性能监测器子控件点击产生的语义动作。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PerformanceMonitorAction {
    /// 未命中任何子控件。
    None,
    /// 展示形态已切换。
    ModeChanged(PerformanceMonitorMode),
    /// 图表指标已切换。
    MetricChanged(PerformanceChartMetric),
    /// 浮层停靠角落已轮换。
    CornerChanged(PerformanceMonitorCorner),
    /// 采样冻结状态已切换。
    PausedChanged(bool),
    /// 请求复制当前性能快照文本摘要。
    CopySnapshot,
}

/// 性能监测器运行时交互状态（瞬态诊断状态，不落盘，符合 ADR-0062）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PerformanceMonitorState {
    pub visible: bool,
    pub mode: PerformanceMonitorMode,
    pub corner: PerformanceMonitorCorner,
    pub metric: PerformanceChartMetric,
    /// 是否冻结实时采样以便排查单帧尖峰。
    pub paused: bool,
}

impl Default for PerformanceMonitorState {
    fn default() -> Self {
        Self {
            visible: false,
            mode: PerformanceMonitorMode::Standard,
            corner: PerformanceMonitorCorner::BottomRight,
            metric: PerformanceChartMetric::FrameTimeMs,
            paused: false,
        }
    }
}

impl PerformanceMonitorState {
    /// 切换显隐并返回新状态。
    pub fn toggle_visible(&mut self) -> bool {
        self.visible = !self.visible;
        self.visible
    }

    /// 在 Compact 胶囊与 Standard 浮层卡片之间切换。
    pub fn toggle_compact(&mut self) {
        self.mode = match self.mode {
            PerformanceMonitorMode::Compact => PerformanceMonitorMode::Standard,
            PerformanceMonitorMode::Standard | PerformanceMonitorMode::Expanded => {
                PerformanceMonitorMode::Compact
            }
        };
    }

    /// 在 Standard 浮层与 Expanded 完整分析面板之间切换。
    pub fn toggle_expanded(&mut self) {
        self.mode = match self.mode {
            PerformanceMonitorMode::Expanded => PerformanceMonitorMode::Standard,
            PerformanceMonitorMode::Compact | PerformanceMonitorMode::Standard => {
                PerformanceMonitorMode::Expanded
            }
        };
    }

    /// 切换采样冻结状态并返回新值。
    pub fn toggle_paused(&mut self) -> bool {
        self.paused = !self.paused;
        self.paused
    }

    /// 顺时针切换浮层停靠角。
    pub fn cycle_corner(&mut self) {
        self.corner = self.corner.next();
    }

    /// 切换滚动曲线指标。
    pub fn cycle_metric(&mut self) {
        self.metric = self.metric.next();
    }

    /// 处理全部子部件点击事件并返回语义动作。
    pub fn handle_action(&mut self, base_node: u64, clicked_key: u64) -> PerformanceMonitorAction {
        if clicked_key == toggle_button_key(base_node) {
            self.toggle_compact();
            return PerformanceMonitorAction::ModeChanged(self.mode);
        }
        if clicked_key == expand_button_key(base_node) {
            self.toggle_expanded();
            return PerformanceMonitorAction::ModeChanged(self.mode);
        }
        if clicked_key == pause_button_key(base_node) {
            let paused = self.toggle_paused();
            return PerformanceMonitorAction::PausedChanged(paused);
        }
        if clicked_key == corner_button_key(base_node) {
            self.cycle_corner();
            return PerformanceMonitorAction::CornerChanged(self.corner);
        }
        if clicked_key == copy_button_key(base_node) {
            return PerformanceMonitorAction::CopySnapshot;
        }
        if clicked_key == metric_button_key(base_node) {
            self.cycle_metric();
            return PerformanceMonitorAction::MetricChanged(self.metric);
        }
        for (idx, &metric) in PerformanceChartMetric::ALL.iter().enumerate() {
            if clicked_key == metric_tab_key(base_node, idx) {
                self.metric = metric;
                return PerformanceMonitorAction::MetricChanged(metric);
            }
        }
        PerformanceMonitorAction::None
    }

    /// 处理子部件点击事件；命中返回 `true`。
    pub fn handle_click(&mut self, base_node: u64, clicked_key: u64) -> bool {
        self.handle_action(base_node, clicked_key) != PerformanceMonitorAction::None
    }
}

/// 根据视口矩形、停靠角与形态计算浮层默认边界矩形。
#[must_use]
pub fn place_performance_monitor(
    viewport: Rect,
    corner: PerformanceMonitorCorner,
    mode: PerformanceMonitorMode,
    margin: f32,
) -> Rect {
    place_performance_monitor_with_safe_insets(
        viewport,
        corner,
        mode,
        margin,
        unbound_abi::Edges::ZERO,
    )
}

/// 根据视口矩形、停靠角、形态与安全区内边距计算浮层默认边界矩形。
///
/// 顶部停靠（`TopLeft` / `TopRight`）会在 `margin` 基础上动态叠加 `safe_insets.top`，
/// 避免覆盖自定义标题栏与系统三键；无自定义标题栏时传入 [`unbound_abi::Edges::ZERO`] 即退化为默认边距，
/// 兼容 LTR 与 RTL 方向且不硬编码标题栏高度。
#[must_use]
pub fn place_performance_monitor_with_safe_insets(
    viewport: Rect,
    corner: PerformanceMonitorCorner,
    mode: PerformanceMonitorMode,
    margin: f32,
    safe_insets: unbound_abi::Edges,
) -> Rect {
    let base = match mode {
        PerformanceMonitorMode::Compact => COMPACT_HUD_SIZE,
        PerformanceMonitorMode::Standard => STANDARD_HUD_SIZE,
        PerformanceMonitorMode::Expanded => EXPANDED_PANEL_MIN_SIZE,
    };
    let top_inset = if safe_insets.top.is_finite() {
        safe_insets.top.max(0.0)
    } else {
        0.0
    };
    let bottom_inset = if safe_insets.bottom.is_finite() {
        safe_insets.bottom.max(0.0)
    } else {
        0.0
    };
    let left_inset = if safe_insets.left.is_finite() {
        safe_insets.left.max(0.0)
    } else {
        0.0
    };
    let right_inset = if safe_insets.right.is_finite() {
        safe_insets.right.max(0.0)
    } else {
        0.0
    };
    // 顶部停靠时若无有效 top_inset 则仍尊重侧边安全区，避免 RTL/LTR 下贴边侵入三键区。
    let use_side_insets = top_inset <= 0.0;
    let min_x = viewport.origin.x + margin + if use_side_insets { left_inset } else { 0.0 };
    let max_x = viewport.max().x - margin - if use_side_insets { right_inset } else { 0.0 };
    let min_y = viewport.origin.y + margin + top_inset;
    let max_y = viewport.max().y - margin - bottom_inset;
    let w = base.x.min((max_x - min_x).max(140.0));
    let h = base.y.min((max_y - min_y).max(30.0));
    let x = match corner {
        PerformanceMonitorCorner::TopLeft | PerformanceMonitorCorner::BottomLeft => min_x,
        PerformanceMonitorCorner::TopRight | PerformanceMonitorCorner::BottomRight => {
            (max_x - w).max(min_x)
        }
    };
    let y = match corner {
        PerformanceMonitorCorner::TopLeft | PerformanceMonitorCorner::TopRight => min_y,
        PerformanceMonitorCorner::BottomLeft | PerformanceMonitorCorner::BottomRight => {
            (max_y - h).max(min_y)
        }
    };
    Rect::new(x, y, w, h)
}

/// 将任意性能浮层矩形夹紧在视口安全区内（含自定义标题栏顶部与侧边安全区）。
#[must_use]
pub fn clamp_performance_monitor_rect(
    rect: Rect,
    viewport: Rect,
    margin: f32,
    safe_insets: unbound_abi::Edges,
) -> Rect {
    let left_inset = if safe_insets.left.is_finite() {
        safe_insets.left.max(0.0)
    } else {
        0.0
    };
    let right_inset = if safe_insets.right.is_finite() {
        safe_insets.right.max(0.0)
    } else {
        0.0
    };
    let top_inset = if safe_insets.top.is_finite() {
        safe_insets.top.max(0.0)
    } else {
        0.0
    };
    let bottom_inset = if safe_insets.bottom.is_finite() {
        safe_insets.bottom.max(0.0)
    } else {
        0.0
    };
    let min_x = viewport.origin.x + margin + left_inset;
    let max_x = (viewport.max().x - margin - right_inset - rect.size.x).max(min_x);
    let min_y = viewport.origin.y + margin + top_inset;
    let max_y = (viewport.max().y - margin - bottom_inset - rect.size.y).max(min_y);
    let x = rect.origin.x.clamp(min_x, max_x);
    let y = rect.origin.y.clamp(min_y, max_y);
    Rect::new(x, y, rect.size.x, rect.size.y)
}

/// 性能监测器组件描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct PerformanceMonitorDesc {
    pub rect: Rect,
    pub mode: PerformanceMonitorMode,
    pub metric: PerformanceChartMetric,
    pub snapshot: PerformanceSnapshot,
    /// 底板材质预设；浮层默认 `AcrylicPreset::Transient`，嵌入式默认 `AcrylicPreset::Solid`。
    pub acrylic: AcrylicPreset,
    /// 是否启用鼠标穿透（`true` 时不发射命中热区，仅作只读叠层）。
    pub click_through: bool,
    /// 是否绘制目标帧预算参考线。
    pub show_budget_line: bool,
    /// 当前是否处于冻结采样态（用于显示徽标与暂停/恢复图标）。
    pub paused: bool,
    /// 当前悬停的子控件键（用于真实悬停微交互反馈）。
    pub hovered_sub_key: Option<u64>,
    /// 当前按下的子控件键（用于真实按下微交互反馈）。
    pub pressed_sub_key: Option<u64>,
    /// 绘制基准 Z 层级。
    pub z: u16,
}

impl PerformanceMonitorDesc {
    /// 构造标准形态描述符。
    #[must_use]
    pub fn new(rect: Rect, snapshot: PerformanceSnapshot) -> Self {
        Self {
            rect,
            mode: PerformanceMonitorMode::Standard,
            metric: PerformanceChartMetric::FrameTimeMs,
            snapshot,
            acrylic: AcrylicPreset::Transient,
            click_through: false,
            show_budget_line: true,
            paused: false,
            hovered_sub_key: None,
            pressed_sub_key: None,
            z: 1,
        }
    }

    /// 按视口与停靠角构造浮层 HUD 描述符（默认应用内亚克力底板与 `PERF_MONITOR_Z_BASE`）。
    #[must_use]
    pub fn floating(
        viewport: Rect,
        corner: PerformanceMonitorCorner,
        mode: PerformanceMonitorMode,
        snapshot: PerformanceSnapshot,
    ) -> Self {
        let rect = place_performance_monitor(viewport, corner, mode, DEFAULT_PERF_MARGIN);
        Self {
            rect,
            mode,
            metric: PerformanceChartMetric::FrameTimeMs,
            snapshot,
            acrylic: AcrylicPreset::Transient,
            click_through: false,
            show_budget_line: true,
            paused: false,
            hovered_sub_key: None,
            pressed_sub_key: None,
            z: unbound_abi::PERF_MONITOR_Z_BASE,
        }
    }

    /// 构造嵌入式完整详情面板描述符（默认纯色 Fluent 卡片底板）。
    #[must_use]
    pub fn embedded(rect: Rect, snapshot: PerformanceSnapshot) -> Self {
        Self {
            rect,
            mode: PerformanceMonitorMode::Expanded,
            metric: PerformanceChartMetric::FrameTimeMs,
            snapshot,
            acrylic: AcrylicPreset::Solid,
            click_through: false,
            show_budget_line: true,
            paused: false,
            hovered_sub_key: None,
            pressed_sub_key: None,
            z: 1,
        }
    }

    #[must_use]
    pub const fn with_rect(mut self, rect: Rect) -> Self {
        self.rect = rect;
        self
    }

    #[must_use]
    pub const fn with_mode(mut self, mode: PerformanceMonitorMode) -> Self {
        self.mode = mode;
        self
    }

    #[must_use]
    pub const fn with_metric(mut self, metric: PerformanceChartMetric) -> Self {
        self.metric = metric;
        self
    }

    #[must_use]
    pub const fn with_acrylic(mut self, acrylic: AcrylicPreset) -> Self {
        self.acrylic = acrylic;
        self
    }

    #[must_use]
    pub const fn with_click_through(mut self, click_through: bool) -> Self {
        self.click_through = click_through;
        self
    }

    #[must_use]
    pub const fn with_budget_line(mut self, show: bool) -> Self {
        self.show_budget_line = show;
        self
    }

    #[must_use]
    pub const fn with_paused(mut self, paused: bool) -> Self {
        self.paused = paused;
        self
    }

    #[must_use]
    pub const fn with_pointer_states(
        mut self,
        hovered_sub_key: Option<u64>,
        pressed_sub_key: Option<u64>,
    ) -> Self {
        self.hovered_sub_key = hovered_sub_key;
        self.pressed_sub_key = pressed_sub_key;
        self
    }

    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    /// 构造当前性能监测浮层对应的声明式表面材质（[`SurfaceChrome::overlay`] + [`OverlayElevationTier::Island`]）。
    #[must_use]
    pub fn surface_chrome(&self, node: u64) -> SurfaceChrome {
        let radius = if self.mode == PerformanceMonitorMode::Compact {
            (self.rect.size.y * 0.5).min(16.0)
        } else {
            ACRYLIC_OVERLAY_RADIUS
        };
        let mut chrome = SurfaceChrome::overlay(self.rect, self.z)
            .with_node(node)
            .with_radius(radius)
            .with_elevation(OverlayElevationTier::Island);
        if matches!(self.acrylic, AcrylicPreset::Solid) {
            chrome = chrome.with_override(SurfaceOverride::Style(SurfaceStyle::Solid));
        }
        chrome
    }

    /// 若当前配置需要实时应用内亚克力背板模糊，则返回经由 [`SurfaceChrome::overlay`] 解析的 [`BackdropRequest`]。
    #[must_use]
    pub fn backdrop_request(&self, node: u64) -> Option<BackdropRequest> {
        self.surface_chrome(node)
            .resolve(SurfaceContext::default().with_supports_backdrop(true))
            .backdrop
    }
}

/// 将字节数格式化为紧凑易读的英文单位字符串。
#[must_use]
pub fn format_bytes_compact(bytes: u32) -> String {
    if bytes >= 1_048_576 {
        format!("{:.1} MiB", bytes as f32 / 1_048_576.0)
    } else if bytes >= 1024 {
        format!("{:.1} KiB", bytes as f32 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

/// 根据帧预算占比与空闲状态返回语义状态颜色令牌。
#[must_use]
pub fn status_token(snapshot: &PerformanceSnapshot) -> Token {
    PerfSeverity::from_snapshot(snapshot).dot_token()
}

/// 不带字体塑形器的发射入口（适用于无头几何、热区与可访问性契约测试）。
#[must_use]
pub fn emit_performance_monitor(
    node: u64,
    desc: &PerformanceMonitorDesc,
    control: ControlState,
) -> WidgetOutput {
    emit_performance_monitor_with_shaper(node, desc, control, |_, _, _, _, _, _| Vec::new())
}

/// 完整发射性能监测器（含文本塑形、真实滚动曲线、预算线、CPU/GPU 拆解条与交互热区）。
pub fn emit_performance_monitor_with_shaper<F>(
    node: u64,
    desc: &PerformanceMonitorDesc,
    control: ControlState,
    mut shape: F,
) -> WidgetOutput
where
    F: FnMut(&str, Rect, f32, u16, AlignX, AlignY) -> Vec<GlyphQuad>,
{
    let mut out = WidgetOutput::default();
    let rect = desc.rect;
    if rect.size.x <= 1.0 || rect.size.y <= 1.0 {
        return out;
    }

    let z = desc.z;
    // 底板：嵌入式走标准 Fluent 卡片，浮层走应用内亚克力（Solid 时自动回退高可读纯色底板）。
    let border_token = match control.phase {
        PointerPhase::Hovered | PointerPhase::Pressed => Token::PRIMARY,
        PointerPhase::Idle => Token::CARD_BORDER,
    };
    if desc.mode == PerformanceMonitorMode::Expanded && matches!(desc.acrylic, AcrylicPreset::Solid)
    {
        out.primitives.push(outlined(
            rect,
            10.0,
            Token::SURFACE,
            border_token,
            1.0,
            0.0,
            z,
        ));
    } else {
        let radius = if desc.mode == PerformanceMonitorMode::Compact {
            (rect.size.y * 0.5).min(16.0)
        } else {
            ACRYLIC_OVERLAY_RADIUS
        };
        let mut chrome = desc.surface_chrome(node);
        if matches!(control.phase, PointerPhase::Hovered | PointerPhase::Pressed) {
            chrome = chrome.with_border_token(Token::PRIMARY);
        }
        out.surfaces.push(chrome);
        // 恒定图元数外框描边，确保悬停/按下态具备清晰视觉反馈且满足 Stable Shape 契约。
        out.primitives.push(outlined(
            rect,
            radius,
            Token::NONE,
            border_token,
            1.0,
            0.0,
            z + 1,
        ));
    }

    let mut push_text = |out: &mut WidgetOutput,
                         text: &str,
                         box_rect: Rect,
                         size: f32,
                         weight: u16,
                         align_x: AlignX,
                         align_y: AlignY,
                         color: Token,
                         text_z: u16| {
        if box_rect.size.x <= 2.0 || box_rect.size.y <= 2.0 || text.is_empty() {
            return;
        }
        let quads = shape(text, box_rect, size, weight, align_x, align_y);
        emit_glyphs(
            &quads,
            color,
            text_z,
            &mut out.primitives,
            &mut out.payloads,
        );
    };

    let snap = &desc.snapshot;
    let badge_color = status_token(snap);

    match desc.mode {
        PerformanceMonitorMode::Compact => {
            emit_compact(node, desc, badge_color, &mut out, &mut push_text);
        }
        PerformanceMonitorMode::Standard => {
            emit_standard(node, desc, badge_color, &mut out, &mut push_text);
        }
        PerformanceMonitorMode::Expanded => {
            emit_expanded(node, desc, badge_color, &mut out, &mut push_text);
        }
    }

    let summary = if snap.is_idle {
        format!(
            "Performance Monitor Idle, last frame {:.2} ms",
            snap.frame_ms
        )
    } else {
        format!(
            "Performance Monitor {:.0} FPS, {:.2} ms, {:.0}% budget",
            snap.fps,
            snap.frame_ms,
            snap.budget_percent()
        )
    };
    out.a11y = Some(A11yNode::new(Role::Status, summary, rect));
    out
}

fn emit_compact<T>(
    node: u64,
    desc: &PerformanceMonitorDesc,
    badge_color: Token,
    out: &mut WidgetOutput,
    push_text: &mut T,
) where
    T: FnMut(&mut WidgetOutput, &str, Rect, f32, u16, AlignX, AlignY, Token, u16),
{
    let rect = desc.rect;
    let z = desc.z;
    let snap = &desc.snapshot;

    // 左侧状态圆点
    let dot_color = if desc.paused {
        Token::WARNING
    } else {
        badge_color
    };
    let dot = Rect::new(
        rect.origin.x + 11.0,
        rect.origin.y + (rect.size.y - 8.0) * 0.5,
        8.0,
        8.0,
    );
    out.primitives.push(surface(dot, 4.0, dot_color, z + 2));

    let label = if desc.paused {
        format!("Paused · {:.1} ms", snap.frame_ms)
    } else if snap.is_idle {
        format!("Idle · {:.1} ms", snap.frame_ms)
    } else {
        format!("{:.0} FPS · {:.1} ms", snap.fps, snap.frame_ms)
    };
    let expand_sz = 20.0;
    let expand_rect = Rect::new(
        rect.max().x - expand_sz - 8.0,
        rect.origin.y + (rect.size.y - expand_sz) * 0.5,
        expand_sz,
        expand_sz,
    );
    let spark_w = 48.0;
    let spark = Rect::new(
        expand_rect.origin.x - spark_w - 8.0,
        rect.origin.y + 8.0,
        spark_w,
        (rect.size.y - 16.0).max(6.0),
    );
    let text_w = (spark.origin.x - (rect.origin.x + 25.0) - 6.0).max(72.0);
    push_text(
        out,
        &label,
        Rect::new(rect.origin.x + 25.0, rect.origin.y, text_w, rect.size.y),
        font_size::MICRO,
        weight::SEMIBOLD,
        AlignX::Left,
        AlignY::Middle,
        Token::TEXT_PRIMARY,
        z + 2,
    );

    // 右侧解析矢量迷你折线（基于 `polyline_stroke`，平滑抗锯齿）
    emit_sparkline_curve(
        &mut out.primitives,
        &mut out.payloads,
        spark,
        &snap.history,
        snap.budget_ms,
        dot_color,
        24,
        z + 2,
    );

    // 最右侧幽灵展开图标按钮（Fluent 2 标准 `FluentIcon::Plus`，静止无硬框）
    let toggle_key = toggle_button_key(node);
    let compact_pressed = desc.pressed_sub_key == Some(toggle_key);
    let compact_hovered = desc.hovered_sub_key == Some(toggle_key);
    let compact_fill = if compact_pressed {
        Token::CONTROL_PRESSED
    } else if compact_hovered {
        Token::CONTROL_HOVER
    } else {
        Token::NONE
    };
    let compact_border = if compact_hovered || compact_pressed {
        Token::CARD_BORDER_HOVER
    } else {
        Token::NONE
    };
    out.primitives.push(outlined(
        expand_rect,
        4.0,
        compact_fill,
        compact_border,
        1.0,
        0.0,
        z + 2,
    ));
    out.icons.push(IconDrawCommand::centered(
        IconSource::fluent(FluentIcon::Plus),
        expand_rect,
        12.0,
        IconRenderOptions::new(Token::TEXT_PRIMARY).with_z(z + 3),
    ));

    if !desc.click_through {
        let toggle_key = toggle_button_key(node);
        out.hit = Some(
            HitRegion::new(toggle_key, LAYER, u32::from(z), rect).with_cursor(CursorKind::Pointer),
        );
        out.sub_a11y.push((
            toggle_key,
            A11yNode::new(Role::Button, "Expand performance monitor", rect),
        ));
        out.focus_emits
            .push(FocusEmit::BeginScope(perf_monitor_focus_scope(node)));
        out.focus_emits
            .push(FocusEmit::Node(perf_monitor_button_focus_node(toggle_key)));
        out.focus_emits.push(FocusEmit::EndScope);
    }
}

fn emit_standard<T>(
    node: u64,
    desc: &PerformanceMonitorDesc,
    badge_color: Token,
    out: &mut WidgetOutput,
    push_text: &mut T,
) where
    T: FnMut(&mut WidgetOutput, &str, Rect, f32, u16, AlignX, AlignY, Token, u16),
{
    let rect = desc.rect;
    let z = desc.z;
    let snap = &desc.snapshot;
    let pad = 12.0;
    let inner_w = (rect.size.x - pad * 2.0).max(120.0);

    // 1. 顶栏：状态圆点 + 标题 + 预算徽标 + 四个可点击解析矢量图标按钮（Pause / Corner / Collapse / Expand）
    let header_y = rect.origin.y + 8.0;
    let dot_color = if desc.paused {
        Token::WARNING
    } else {
        badge_color
    };
    out.primitives.push(surface(
        Rect::new(rect.origin.x + pad, header_y + 6.0, 7.0, 7.0),
        3.5,
        dot_color,
        z + 2,
    ));
    push_text(
        out,
        "PERFORMANCE",
        Rect::new(rect.origin.x + pad + 12.0, header_y, 92.0, 20.0),
        font_size::MICRO,
        weight::SEMIBOLD,
        AlignX::Left,
        AlignY::Middle,
        Token::TEXT_SECONDARY,
        z + 2,
    );

    let btn_w = 22.0;
    let btn_h = 18.0;
    let btn_gap = 4.0;
    let btn_y = header_y + 1.0;
    let expand_rect = Rect::new(rect.max().x - pad - btn_w, btn_y, btn_w, btn_h);
    let collapse_rect = Rect::new(expand_rect.origin.x - btn_gap - btn_w, btn_y, btn_w, btn_h);
    let corner_rect = Rect::new(
        collapse_rect.origin.x - btn_gap - btn_w,
        btn_y,
        btn_w,
        btn_h,
    );
    let copy_rect = Rect::new(corner_rect.origin.x - btn_gap - btn_w, btn_y, btn_w, btn_h);
    let pause_rect = Rect::new(copy_rect.origin.x - btn_gap - btn_w, btn_y, btn_w, btn_h);

    let status_label = if desc.paused {
        "PAUSED".to_owned()
    } else if snap.is_idle {
        "IDLE".to_owned()
    } else {
        format!("{:.0}%", snap.budget_percent())
    };
    let badge_w = (pause_rect.origin.x - (rect.origin.x + pad + 104.0) - 6.0).max(34.0);
    push_text(
        out,
        &status_label,
        Rect::new(pause_rect.origin.x - badge_w - 6.0, header_y, badge_w, 20.0),
        font_size::MICRO,
        weight::SEMIBOLD,
        AlignX::Right,
        AlignY::Middle,
        dot_color,
        z + 2,
    );

    // 五个 Fluent 2 幽灵工具按钮 + 标准 `FluentIcon`（Pause / Copy / Corner / Collapse / Expand），
    // 静止态无硬框底板，悬停/按下/激活态消费语义令牌，24 态图元与图标数量恒定。
    let pause_icon = if desc.paused {
        FluentIcon::Play
    } else {
        FluentIcon::Pause
    };
    for (btn_key, btn_rect, active, icon) in [
        (pause_button_key(node), pause_rect, desc.paused, pause_icon),
        (copy_button_key(node), copy_rect, false, FluentIcon::Copy),
        (
            corner_button_key(node),
            corner_rect,
            false,
            FluentIcon::Snap,
        ),
        (
            toggle_button_key(node),
            collapse_rect,
            false,
            FluentIcon::Minus,
        ),
        (
            expand_button_key(node),
            expand_rect,
            false,
            FluentIcon::Plus,
        ),
    ] {
        let is_pressed = desc.pressed_sub_key == Some(btn_key);
        let is_hovered = desc.hovered_sub_key == Some(btn_key);
        let fill_tok = if is_pressed {
            Token::CONTROL_PRESSED
        } else if is_hovered {
            Token::CONTROL_HOVER
        } else if active {
            Token::PRIMARY_SOFT
        } else {
            Token::NONE
        };
        let border_tok = if active {
            Token::CONTROL_STROKE_SUBTLE
        } else if is_hovered || is_pressed {
            Token::CARD_BORDER_HOVER
        } else {
            Token::NONE
        };
        out.primitives.push(outlined(
            btn_rect,
            4.0,
            fill_tok,
            border_tok,
            1.0,
            0.0,
            z + 2,
        ));
        let fg_tok = if active {
            Token::PRIMARY
        } else {
            Token::TEXT_PRIMARY
        };
        out.icons.push(IconDrawCommand::centered(
            IconSource::fluent(icon),
            btn_rect,
            12.0,
            IconRenderOptions::new(fg_tok).with_z(z + 3),
        ));
    }

    // 2. 双栏核心 KPI 卡（FPS + Frame ms）
    let kpi_y = header_y + 26.0;
    let kpi_h = 50.0;
    let kpi_gap = 8.0;
    let kpi_w = (inner_w - kpi_gap) * 0.5;
    let left_kpi = Rect::new(rect.origin.x + pad, kpi_y, kpi_w, kpi_h);
    let right_kpi = Rect::new(left_kpi.max().x + kpi_gap, kpi_y, kpi_w, kpi_h);

    let fps_main = if snap.is_idle {
        "Idle".to_owned()
    } else {
        format!("{:.0} FPS", snap.fps)
    };
    let fps_sub = format!("1% Low {:.0}", snap.fps_1_percent_low);
    let frame_main = format!("{:.2} ms", snap.frame_ms);
    let frame_sub = format!("P95 {:.1} · Bud {:.1}", snap.frame_ms_p95, snap.budget_ms);

    for (card, main_val, sub_val, val_col) in [
        (left_kpi, fps_main, fps_sub, dot_color),
        (right_kpi, frame_main, frame_sub, Token::TEXT_PRIMARY),
    ] {
        out.primitives.push(outlined(
            card,
            7.0,
            Token::SURFACE_SUNKEN,
            Token::CARD_BORDER,
            1.0,
            0.0,
            z + 1,
        ));
        push_text(
            out,
            &main_val,
            Rect::new(
                card.origin.x + 8.0,
                card.origin.y + 6.0,
                (card.size.x - 16.0).max(20.0),
                22.0,
            ),
            font_size::SUBTITLE,
            weight::SEMIBOLD,
            AlignX::Center,
            AlignY::Middle,
            val_col,
            z + 2,
        );
        push_text(
            out,
            &sub_val,
            Rect::new(
                card.origin.x + 6.0,
                card.origin.y + 30.0,
                (card.size.x - 12.0).max(20.0),
                14.0,
            ),
            font_size::MICRO,
            weight::REGULAR,
            AlignX::Center,
            AlignY::Middle,
            Token::TEXT_SECONDARY,
            z + 2,
        );
    }

    // 3. 四档可点击指标分段标签（Frame ms / GPU ms / Upload / Draws）
    let tabs_y = kpi_y + kpi_h + 8.0;
    let tabs_h = 22.0;
    let tabs_track = Rect::new(rect.origin.x + pad, tabs_y, inner_w, tabs_h);
    out.primitives.push(outlined(
        tabs_track,
        6.0,
        Token::SURFACE_SUNKEN,
        Token::CARD_BORDER,
        1.0,
        0.0,
        z + 1,
    ));
    let tab_w = (inner_w - 4.0) / PerformanceChartMetric::ALL.len() as f32;
    let mut tab_rects = [Rect::new(0.0, 0.0, 0.0, 0.0); 4];
    for (idx, &metric) in PerformanceChartMetric::ALL.iter().enumerate() {
        let tr = Rect::new(
            tabs_track.origin.x + 2.0 + idx as f32 * tab_w,
            tabs_track.origin.y + 2.0,
            tab_w,
            tabs_h - 4.0,
        );
        tab_rects[idx] = tr;
        let selected = desc.metric == metric;
        let tab_key = metric_tab_key(node, idx);
        let tab_pressed = desc.pressed_sub_key == Some(tab_key);
        let tab_hovered = desc.hovered_sub_key == Some(tab_key);
        if selected || tab_hovered || tab_pressed {
            let tab_fill = if tab_pressed {
                Token::CONTROL_PRESSED
            } else if tab_hovered && !selected {
                Token::CONTROL_HOVER
            } else {
                Token::PRIMARY_SOFT
            };
            let tab_border = if selected {
                Token::CONTROL_STROKE_SUBTLE
            } else {
                Token::CARD_BORDER_HOVER
            };
            out.primitives
                .push(outlined(tr, 4.0, tab_fill, tab_border, 1.0, 0.0, z + 2));
        }
        push_text(
            out,
            metric.short_label(),
            tr,
            font_size::MICRO,
            if selected {
                weight::SEMIBOLD
            } else {
                weight::REGULAR
            },
            AlignX::Center,
            AlignY::Middle,
            if selected {
                Token::TEXT_PRIMARY
            } else {
                Token::TEXT_SECONDARY
            },
            z + 3,
        );
    }

    // 4. 底部锚定区：紧凑底栏 + CPU/GPU 图例与细圆角比例条（严格收在 `rect.max().y - pad` 内）
    let footer_h = 14.0;
    let footer_y = (rect.max().y - pad - footer_h).max(tabs_y + tabs_h + 4.0);
    let legend_h = 14.0;
    let bar_gap = 5.0;
    let bar_h = 7.0;
    let cpu_bar_h = legend_h + bar_gap + bar_h;
    let cpu_bar_y = footer_y - cpu_bar_h - 6.0;

    let cap_str = if snap.fps_limit == 0 {
        "Inf".to_owned()
    } else {
        snap.fps_limit.to_string()
    };
    let footer_text = format!(
        "{}/{} · {} gl | {} dc · {} | Cap {}",
        snap.visible_primitives,
        snap.submitted_primitives,
        snap.glyph_count,
        snap.draw_calls,
        format_bytes_compact(snap.upload_bytes),
        cap_str
    );
    if footer_y + footer_h <= rect.max().y - 4.0 {
        push_text(
            out,
            &footer_text,
            Rect::new(rect.origin.x + pad, footer_y, inner_w, footer_h),
            font_size::MICRO,
            weight::REGULAR,
            AlignX::Center,
            AlignY::Middle,
            Token::TEXT_SECONDARY,
            z + 2,
        );
    }

    // CPU / GPU 拆解：上方双端独立图例 + 下方细圆角双段比例条（永不溢出且 24 态图元数恒定）
    if cpu_bar_y >= tabs_y + tabs_h + 6.0 {
        let cpu_ms = snap.cpu.total_ms();
        let gpu_ms = snap.gpu.map_or(0.0, |g| g.total_ms);
        let sum_ms = (cpu_ms + gpu_ms).max(0.001);
        let cpu_frac = if snap.gpu.is_some() {
            (cpu_ms / sum_ms).clamp(0.08, 0.92)
        } else {
            1.0
        };

        let dot_size = 6.0;
        let dot_y = cpu_bar_y + (legend_h - dot_size) * 0.5;
        let half_w = ((inner_w - 8.0) * 0.5).max(40.0);

        // 左侧图例：圆点 + CPU 耗时
        let left_dot = Rect::new(rect.origin.x + pad, dot_y, dot_size, dot_size);
        out.primitives
            .push(surface(left_dot, dot_size * 0.5, Token::PRIMARY, z + 2));
        let cpu_label = format!("CPU {:.2} ms", cpu_ms);
        push_text(
            out,
            &cpu_label,
            Rect::new(
                left_dot.max().x + 5.0,
                cpu_bar_y,
                (half_w - dot_size - 5.0).max(24.0),
                legend_h,
            ),
            font_size::MICRO,
            weight::REGULAR,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_PRIMARY,
            z + 2,
        );

        // 右侧图例：GPU 耗时 / N/A + 圆点
        let right_dot = Rect::new(rect.max().x - pad - dot_size, dot_y, dot_size, dot_size);
        out.primitives.push(surface(
            right_dot,
            dot_size * 0.5,
            Token::CONTROL_STROKE_STRONG,
            z + 2,
        ));
        let gpu_label = snap.gpu.map_or_else(
            || "GPU N/A".to_owned(),
            |g| format!("GPU {:.2} ms", g.total_ms),
        );
        push_text(
            out,
            &gpu_label,
            Rect::new(
                right_dot.origin.x - 5.0 - (half_w - dot_size - 5.0).max(24.0),
                cpu_bar_y,
                (half_w - dot_size - 5.0).max(24.0),
                legend_h,
            ),
            font_size::MICRO,
            weight::REGULAR,
            AlignX::Right,
            AlignY::Middle,
            Token::TEXT_SECONDARY,
            z + 2,
        );

        // 下方 7px 细圆角双段比例条（无内嵌文字，遵循 ADR-0127 克制配色）
        let bar_y = cpu_bar_y + legend_h + bar_gap;
        let bar_rect = Rect::new(rect.origin.x + pad, bar_y, inner_w, bar_h);
        out.primitives
            .push(surface(bar_rect, bar_h * 0.5, Token::SURFACE_SUNKEN, z + 1));

        let seg_gap = if snap.gpu.is_some() { 2.0 } else { 0.0 };
        let usable_w = (inner_w - seg_gap).max(0.0);
        let cpu_w = (usable_w * cpu_frac).clamp(0.0, usable_w);
        let gpu_w = if snap.gpu.is_some() {
            (usable_w - cpu_w).max(0.0)
        } else {
            0.0
        };
        let cpu_seg = Rect::new(bar_rect.origin.x, bar_y, cpu_w, bar_h);
        out.primitives
            .push(surface(cpu_seg, bar_h * 0.5, Token::PRIMARY, z + 2));
        let gpu_seg = Rect::new(cpu_seg.max().x + seg_gap, bar_y, gpu_w, bar_h);
        out.primitives.push(surface(
            gpu_seg,
            bar_h * 0.5,
            Token::CONTROL_STROKE_STRONG,
            z + 2,
        ));
    }

    // 5. 严格受控的滚动图表区（绝不向下冲出卡片边框）
    let chart_top = tabs_y + tabs_h + 8.0;
    let chart_bottom = (cpu_bar_y - 6.0).min(rect.max().y - pad);
    let chart_h = chart_bottom - chart_top;
    if chart_h >= 20.0 {
        let chart_rect = Rect::new(rect.origin.x + pad, chart_top, inner_w, chart_h);
        out.primitives.push(outlined(
            chart_rect,
            6.0,
            Token::SURFACE_SUNKEN,
            Token::CARD_BORDER,
            1.0,
            0.0,
            z + 1,
        ));
        emit_history_bars(
            &mut out.primitives,
            &mut out.payloads,
            chart_rect.inflate(-4.0),
            &snap.history,
            desc.metric,
            snap.budget_ms,
            desc.show_budget_line,
            48,
            z + 2,
        );
    }

    // 6. 交互热区、无障碍节点与动态焦点作用域（仅 `!click_through` 发射）
    if !desc.click_through {
        out.hit = Some(HitRegion::new(node, LAYER, u32::from(z), rect));
        out.focus_emits
            .push(FocusEmit::BeginScope(perf_monitor_focus_scope(node)));
        for (key, r, label) in [
            (
                pause_button_key(node),
                pause_rect,
                if desc.paused {
                    "Resume performance monitor"
                } else {
                    "Pause performance monitor"
                },
            ),
            (
                copy_button_key(node),
                copy_rect,
                "Copy performance snapshot",
            ),
            (
                corner_button_key(node),
                corner_rect,
                "Snap performance monitor corner",
            ),
            (
                toggle_button_key(node),
                collapse_rect,
                "Collapse performance monitor",
            ),
            (
                expand_button_key(node),
                expand_rect,
                "Expand performance monitor",
            ),
        ] {
            out.sub_hits.push(
                HitRegion::new(key, LAYER, u32::from(z + 4), r).with_cursor(CursorKind::Pointer),
            );
            out.sub_a11y
                .push((key, A11yNode::new(Role::Button, label, r)));
            out.focus_emits
                .push(FocusEmit::Node(perf_monitor_button_focus_node(key)));
        }
        for (idx, &metric) in PerformanceChartMetric::ALL.iter().enumerate() {
            let key = metric_tab_key(node, idx);
            let r = tab_rects[idx];
            out.sub_hits.push(
                HitRegion::new(key, LAYER, u32::from(z + 4), r).with_cursor(CursorKind::Pointer),
            );
            out.sub_a11y.push((
                key,
                A11yNode::new(Role::Tab, format!("Show {} chart", metric.label()), r),
            ));
            out.focus_emits
                .push(FocusEmit::Node(perf_monitor_button_focus_node(key)));
        }
        out.focus_emits.push(FocusEmit::EndScope);
    }
}

fn emit_expanded<T>(
    node: u64,
    desc: &PerformanceMonitorDesc,
    badge_color: Token,
    out: &mut WidgetOutput,
    push_text: &mut T,
) where
    T: FnMut(&mut WidgetOutput, &str, Rect, f32, u16, AlignX, AlignY, Token, u16),
{
    let rect = desc.rect;
    let z = desc.z;
    let snap = &desc.snapshot;
    let pad = 14.0;
    let gap = 10.0;
    let inner_w = (rect.size.x - pad * 2.0).max(160.0);

    // 顶部四联 KPI 卡片（全真实数值，无硬编码百分比）
    let card_cols = if inner_w >= 460.0 { 4 } else { 2 };
    let card_w = (inner_w - gap * (card_cols - 1) as f32) / card_cols as f32;
    let card_h = 62.0;
    let fps_main = if snap.is_idle {
        "Idle".to_owned()
    } else {
        format!("{:.0} FPS", snap.fps)
    };
    let fps_sub = format!(
        "1% Low {:.0} · Limit {}",
        snap.fps_1_percent_low,
        if snap.fps_limit == 0 {
            "∞".to_owned()
        } else {
            snap.fps_limit.to_string()
        }
    );
    let frame_main = format!("{:.2} ms", snap.frame_ms);
    let frame_sub = format!(
        "Avg {:.1} · P95 {:.1} · {:.0}%",
        snap.frame_ms_avg,
        snap.frame_ms_p95,
        snap.budget_percent()
    );
    let gpu_main = snap
        .gpu
        .map_or_else(|| "N/A".to_owned(), |g| format!("{:.2} ms", g.total_ms));
    let cg_sub = format!("CPU {:.2} ms · GPU {gpu_main}", snap.cpu.total_ms());
    let draw_main = format!("{} dc", snap.draw_calls);
    let draw_sub = format!(
        "{}/{} prim · {} {}",
        snap.visible_primitives,
        snap.submitted_primitives,
        format_bytes_compact(snap.upload_bytes),
        if snap.incremental_upload {
            "inc"
        } else {
            "full"
        }
    );

    let kpis = [
        ("FRAME PACING", fps_main, fps_sub, badge_color),
        ("FRAME WORK", frame_main, frame_sub, Token::PRIMARY),
        ("GPU TIME", gpu_main, cg_sub, Token::TEXT_PRIMARY),
        ("RENDER & UPLOAD", draw_main, draw_sub, Token::TEXT_PRIMARY),
    ];

    for (idx, (title, value, detail, val_color)) in kpis.iter().enumerate() {
        let col = idx % card_cols;
        let row = idx / card_cols;
        let cell = Rect::new(
            rect.origin.x + pad + col as f32 * (card_w + gap),
            rect.origin.y + pad + row as f32 * (card_h + gap),
            card_w,
            card_h,
        );
        out.primitives.push(outlined(
            cell,
            8.0,
            Token::SURFACE_SUNKEN,
            Token::CARD_BORDER,
            1.0,
            0.0,
            z + 1,
        ));
        push_text(
            out,
            title,
            Rect::new(
                cell.origin.x + 10.0,
                cell.origin.y + 6.0,
                cell.size.x - 20.0,
                12.0,
            ),
            font_size::MICRO,
            600,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_SECONDARY,
            z + 2,
        );
        push_text(
            out,
            value,
            Rect::new(
                cell.origin.x + 10.0,
                cell.origin.y + 20.0,
                cell.size.x - 20.0,
                22.0,
            ),
            font_size::SUBTITLE,
            600,
            AlignX::Left,
            AlignY::Middle,
            *val_color,
            z + 2,
        );
        push_text(
            out,
            detail,
            Rect::new(
                cell.origin.x + 10.0,
                cell.max().y - 18.0,
                cell.size.x - 20.0,
                13.0,
            ),
            font_size::MICRO,
            400,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_SECONDARY,
            z + 2,
        );
    }

    let kpi_rows = kpis.len().div_ceil(card_cols);
    let body_top = rect.origin.y + pad + kpi_rows as f32 * (card_h + gap);
    let custom_h = if snap.custom_metrics.is_empty() {
        0.0
    } else {
        32.0
    };
    let body_h = (rect.max().y - pad - custom_h - body_top).max(96.0);

    // 左栏：真实滚动曲线 + 指标切换按钮
    let left_w = (inner_w * 0.56).max(160.0);
    let right_w = (inner_w - left_w - gap).max(120.0);
    let left_rect = Rect::new(rect.origin.x + pad, body_top, left_w, body_h);
    let right_rect = Rect::new(left_rect.max().x + gap, body_top, right_w, body_h);

    out.primitives.push(outlined(
        left_rect,
        8.0,
        Token::SURFACE_SUNKEN,
        Token::CARD_BORDER,
        1.0,
        0.0,
        z + 1,
    ));

    let metric_rect = Rect::new(
        left_rect.origin.x + 10.0,
        left_rect.origin.y + 8.0,
        86.0,
        20.0,
    );
    out.primitives.push(outlined(
        metric_rect,
        5.0,
        Token::CONTROL_FILL,
        Token::CARD_BORDER,
        1.0,
        0.0,
        z + 2,
    ));
    push_text(
        out,
        desc.metric.label(),
        metric_rect,
        font_size::MICRO,
        600,
        AlignX::Center,
        AlignY::Middle,
        Token::TEXT_PRIMARY,
        z + 3,
    );
    let copy_rect = Rect::new(
        left_rect.max().x - 62.0,
        left_rect.origin.y + 8.0,
        52.0,
        20.0,
    );
    let pause_rect = Rect::new(
        copy_rect.origin.x - 60.0,
        left_rect.origin.y + 8.0,
        54.0,
        20.0,
    );
    for (r, text, active) in [
        (
            pause_rect,
            if desc.paused { "Resume" } else { "Freeze" },
            desc.paused,
        ),
        (copy_rect, "Copy", false),
    ] {
        out.primitives.push(outlined(
            r,
            5.0,
            if active {
                Token::PRIMARY_SOFT
            } else {
                Token::CONTROL_FILL
            },
            if active {
                Token::PRIMARY
            } else {
                Token::CONTROL_STROKE_SUBTLE
            },
            1.0,
            0.0,
            z + 2,
        ));
        push_text(
            out,
            text,
            r,
            font_size::MICRO,
            500,
            AlignX::Center,
            AlignY::Middle,
            if active {
                Token::PRIMARY
            } else {
                Token::TEXT_PRIMARY
            },
            z + 3,
        );
    }
    let chart_hint = format!("{}f · {:.1}ms", snap.history.len(), snap.budget_ms);
    let hint_w = (pause_rect.origin.x - metric_rect.max().x - 12.0).max(0.0);
    if hint_w >= 48.0 {
        push_text(
            out,
            &chart_hint,
            Rect::new(
                metric_rect.max().x + 6.0,
                left_rect.origin.y + 8.0,
                hint_w,
                20.0,
            ),
            font_size::MICRO,
            400,
            AlignX::Right,
            AlignY::Middle,
            Token::TEXT_SECONDARY,
            z + 2,
        );
    }

    let plot_rect = Rect::new(
        left_rect.origin.x + 10.0,
        metric_rect.max().y + 8.0,
        (left_rect.size.x - 20.0).max(40.0),
        (left_rect.max().y - 10.0 - (metric_rect.max().y + 8.0)).max(36.0),
    );
    emit_history_bars(
        &mut out.primitives,
        &mut out.payloads,
        plot_rect,
        &snap.history,
        desc.metric,
        snap.budget_ms,
        desc.show_budget_line,
        DEFAULT_PERF_HISTORY_CAP,
        z + 2,
    );

    // 右栏：CPU / GPU 阶段拆解条 + 缓冲池/TLSF/图集水位
    out.primitives.push(outlined(
        right_rect,
        8.0,
        Token::SURFACE_SUNKEN,
        Token::CARD_BORDER,
        1.0,
        0.0,
        z + 1,
    ));
    let mut ry = right_rect.origin.y + 8.0;
    let bar_w = (right_rect.size.x - 20.0).max(60.0);
    let budget = snap.budget_ms.max(0.1);

    let cpu_stages = [
        (
            "CPU build",
            snap.cpu.tick_ms + snap.cpu.view_ms,
            Token::PRIMARY,
        ),
        ("CPU layout", snap.cpu.layout_ms, Token::PRIMARY),
        (
            "CPU upload",
            snap.cpu.upload_ms + snap.cpu.render_ms,
            Token::PRIMARY,
        ),
    ];
    for (name, ms, color) in cpu_stages {
        emit_stage_row(
            out,
            Rect::new(right_rect.origin.x + 10.0, ry, bar_w, 20.0),
            name,
            &format!("{ms:.2} ms"),
            (ms / budget).clamp(0.0, 1.0),
            color,
            z + 2,
            push_text,
        );
        ry += 22.0;
    }

    if let Some(gpu) = snap.gpu {
        let gpu_stages = [
            (
                "GPU cull/sort",
                gpu.scatter_ms + gpu.cull_ms + gpu.sort_ms + gpu.indirect_ms,
                Token::SUCCESS,
            ),
            ("GPU draw", gpu.graphics_ms, Token::SUCCESS),
        ];
        for (name, ms, color) in gpu_stages {
            emit_stage_row(
                out,
                Rect::new(right_rect.origin.x + 10.0, ry, bar_w, 20.0),
                name,
                &format!("{ms:.2} ms"),
                (ms / budget).clamp(0.0, 1.0),
                color,
                z + 2,
                push_text,
            );
            ry += 22.0;
        }
    } else {
        push_text(
            out,
            "GPU timing: N/A",
            Rect::new(right_rect.origin.x + 10.0, ry, bar_w, 18.0),
            font_size::MICRO,
            500,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_SECONDARY,
            z + 2,
        );
        ry += 22.0;
    }

    // 引擎缓冲池 / TLSF / 图集水位摘要
    let wm = &snap.watermarks;
    let pool_text = format!(
        "Pool {} / {}",
        format_bytes_compact(wm.pool_live_bytes),
        format_bytes_compact(wm.pool_capacity_bytes)
    );
    let tlsf_text = format!(
        "TLSF {} ({:.0}% frag) · Atlas {}",
        format_bytes_compact(wm.tlsf_allocated_bytes),
        wm.tlsf_fragmentation * 100.0,
        format_bytes_compact(wm.glyph_atlas_bytes)
    );
    if ry + 16.0 <= right_rect.max().y {
        push_text(
            out,
            &pool_text,
            Rect::new(right_rect.origin.x + 10.0, ry, bar_w, 16.0),
            font_size::MICRO,
            500,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_SECONDARY,
            z + 2,
        );
        ry += 16.0;
    }
    if ry + 16.0 <= right_rect.max().y {
        push_text(
            out,
            &tlsf_text,
            Rect::new(right_rect.origin.x + 10.0, ry, bar_w, 16.0),
            font_size::MICRO,
            400,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_SECONDARY,
            z + 2,
        );
    }

    // 底部：下游自定义指标条
    if !snap.custom_metrics.is_empty() {
        let strip_y = body_top + body_h + 8.0;
        let count = snap.custom_metrics.len().min(4);
        let chip_w = (inner_w - gap * (count - 1) as f32) / count as f32;
        for (idx, metric) in snap.custom_metrics.iter().take(count).enumerate() {
            let chip = Rect::new(
                rect.origin.x + pad + idx as f32 * (chip_w + gap),
                strip_y,
                chip_w,
                22.0,
            );
            out.primitives.push(outlined(
                chip,
                6.0,
                Token::SURFACE_SUNKEN,
                Token::CARD_BORDER,
                1.0,
                0.0,
                z + 1,
            ));
            let text = format!("{}: {}", metric.label, metric.value);
            push_text(
                out,
                &text,
                Rect::new(
                    chip.origin.x + 8.0,
                    chip.origin.y,
                    (chip.size.x - 16.0).max(20.0),
                    chip.size.y,
                ),
                font_size::MICRO,
                500,
                AlignX::Left,
                AlignY::Middle,
                Token::TEXT_PRIMARY,
                z + 2,
            );
        }
    }

    if !desc.click_through {
        out.hit = Some(HitRegion::new(node, LAYER, u32::from(z), rect));
        out.focus_emits
            .push(FocusEmit::BeginScope(perf_monitor_focus_scope(node)));
        for (key, r, label) in [
            (metric_button_key(node), metric_rect, "Switch chart metric"),
            (
                pause_button_key(node),
                pause_rect,
                if desc.paused {
                    "Resume performance monitor"
                } else {
                    "Freeze performance monitor"
                },
            ),
            (
                copy_button_key(node),
                copy_rect,
                "Copy performance snapshot",
            ),
        ] {
            out.sub_hits.push(
                HitRegion::new(key, LAYER, u32::from(z + 3), r).with_cursor(CursorKind::Pointer),
            );
            out.sub_a11y
                .push((key, A11yNode::new(Role::Button, label, r)));
            out.focus_emits
                .push(FocusEmit::Node(perf_monitor_button_focus_node(key)));
        }
        out.focus_emits.push(FocusEmit::EndScope);
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_stage_row<T>(
    out: &mut WidgetOutput,
    row: Rect,
    label: &str,
    value: &str,
    fill_ratio: f32,
    fill_color: Token,
    z: u16,
    push_text: &mut T,
) where
    T: FnMut(&mut WidgetOutput, &str, Rect, f32, u16, AlignX, AlignY, Token, u16),
{
    push_text(
        out,
        label,
        Rect::new(row.origin.x, row.origin.y, row.size.x * 0.58, 12.0),
        font_size::MICRO,
        500,
        AlignX::Left,
        AlignY::Middle,
        Token::TEXT_SECONDARY,
        z,
    );
    push_text(
        out,
        value,
        Rect::new(
            row.origin.x + row.size.x * 0.58,
            row.origin.y,
            row.size.x * 0.42,
            12.0,
        ),
        font_size::MICRO,
        600,
        AlignX::Right,
        AlignY::Middle,
        Token::TEXT_PRIMARY,
        z,
    );
    let track = Rect::new(row.origin.x, row.origin.y + 14.0, row.size.x, 4.0);
    out.primitives
        .push(surface(track, 2.0, Token::CARD_BORDER, z));
    let fw =
        (track.size.x * fill_ratio.clamp(0.0, 1.0)).max(if fill_ratio > 0.0 { 2.0 } else { 0.0 });
    if fw > 0.0 {
        out.primitives.push(surface(
            Rect::new(track.origin.x, track.origin.y, fw, track.size.y),
            2.0,
            fill_color,
            z + 1,
        ));
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_sparkline_curve(
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
    plot: Rect,
    history: &[PerformanceFrameSample],
    budget_ms: f32,
    color: Token,
    max_points: usize,
    z: u16,
) {
    if plot.size.x <= 4.0 || plot.size.y <= 4.0 || history.len() < 2 {
        return;
    }
    let slice = if history.len() > max_points {
        &history[history.len() - max_points..]
    } else {
        history
    };
    let y_max = (budget_ms.max(1.0) * 1.5).max(
        slice
            .iter()
            .map(|s| s.work_ms.max(0.0))
            .fold(0.0f32, f32::max),
    );
    let step = plot.size.x / (slice.len() - 1).max(1) as f32;
    let mut points = Vec::with_capacity(slice.len());
    for (idx, sample) in slice.iter().enumerate() {
        let frac = (sample.work_ms.max(0.0) / y_max.max(0.001)).clamp(0.05, 1.0);
        let x = plot.origin.x + idx as f32 * step;
        let y = plot.max().y - plot.size.y * frac;
        points.push([x, y]);
    }
    polyline_stroke(&points, 1.4, color, 1.0, z, primitives, payloads);
}

#[allow(clippy::too_many_arguments)]
fn emit_history_bars(
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
    plot: Rect,
    history: &[PerformanceFrameSample],
    metric: PerformanceChartMetric,
    budget_ms: f32,
    show_budget_line: bool,
    max_bars: usize,
    z: u16,
) {
    if plot.size.x <= 4.0 || plot.size.y <= 4.0 {
        return;
    }
    let slice = if history.len() > max_bars {
        &history[history.len() - max_bars..]
    } else {
        history
    };
    let y_max = match metric {
        PerformanceChartMetric::FrameTimeMs => (budget_ms.max(1.0) * 2.0).max(
            slice
                .iter()
                .map(|s| metric.sample_value(s))
                .fold(0.0f32, f32::max),
        ),
        _ => {
            slice
                .iter()
                .map(|s| metric.sample_value(s))
                .fold(1.0f32, f32::max)
                * 1.2
        }
    };

    if !slice.is_empty() {
        let count = slice.len().max(1);
        let step = plot.size.x / count as f32;
        let bar_w = (step - 1.0).max(1.5);
        for (idx, sample) in slice.iter().enumerate() {
            let val = metric.sample_value(sample);
            let frac = (val / y_max.max(0.001)).clamp(0.04, 1.0);
            let h = (plot.size.y * frac).max(1.5);
            let x = plot.origin.x + idx as f32 * step;
            let color = if sample.is_idle_wake {
                Token::CONTROL_STROKE_STRONG
            } else if metric == PerformanceChartMetric::FrameTimeMs && val > budget_ms {
                Token::ERROR
            } else if metric == PerformanceChartMetric::FrameTimeMs && val > budget_ms * 0.75 {
                Token::WARNING
            } else {
                Token::PRIMARY
            };
            primitives.push(surface(
                Rect::new(x, plot.max().y - h, bar_w, h),
                1.0,
                color,
                z,
            ));
        }
    }

    if show_budget_line && metric == PerformanceChartMetric::FrameTimeMs && budget_ms > 0.0 {
        let frac = (budget_ms / y_max.max(0.001)).clamp(0.0, 1.0);
        let line_y = plot.max().y - plot.size.y * frac;
        dashed_line_stroke(
            [plot.origin.x, line_y],
            [plot.max().x, line_y],
            1.2,
            5.0,
            4.0,
            Token::WARNING,
            0.95,
            z + 1,
            primitives,
            payloads,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_percent_uses_real_snapshot_values() {
        let mut snap = PerformanceSnapshot {
            frame_ms: 8.333_333,
            budget_ms: 16.666_666,
            is_idle: false,
            ..PerformanceSnapshot::default()
        };
        assert!((snap.budget_percent() - 50.0).abs() < 0.2);
        snap.frame_ms = 20.0;
        assert!(snap.budget_percent() > 119.0);
        assert_eq!(status_token(&snap), Token::ERROR);
    }

    #[test]
    fn state_handles_toggle_and_metric_cycle() {
        let mut state = PerformanceMonitorState::default();
        assert!(!state.visible);
        assert!(state.toggle_visible());
        assert_eq!(state.mode, PerformanceMonitorMode::Standard);

        assert!(state.handle_click(42, toggle_button_key(42)));
        assert_eq!(state.mode, PerformanceMonitorMode::Compact);
        assert!(state.handle_click(42, toggle_button_key(42)));
        assert_eq!(state.mode, PerformanceMonitorMode::Standard);

        assert!(state.handle_click(42, metric_button_key(42)));
        assert_eq!(state.metric, PerformanceChartMetric::GpuTimeMs);
        assert!(!state.handle_click(42, 9999));
    }

    #[test]
    fn emit_all_three_modes_and_click_through_contract() {
        let snap = PerformanceSnapshot::catalog_preview();
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);

        let compact = PerformanceMonitorDesc::floating(
            viewport,
            PerformanceMonitorCorner::BottomRight,
            PerformanceMonitorMode::Compact,
            snap.clone(),
        );
        let out_c = emit_performance_monitor(10, &compact, ControlState::default());
        assert!(!out_c.primitives.is_empty());
        assert!(out_c.hit.is_some());
        assert!(compact.backdrop_request(10).is_some());

        let standard = PerformanceMonitorDesc::floating(
            viewport,
            PerformanceMonitorCorner::TopRight,
            PerformanceMonitorMode::Standard,
            snap.clone(),
        )
        .with_click_through(true);
        assert!(!out_c.focus_emits.is_empty());

        let out_s = emit_performance_monitor(11, &standard, ControlState::default());
        assert!(out_s.hit.is_none());
        assert!(out_s.sub_hits.is_empty());
        assert!(out_s.focus_emits.is_empty());

        let expanded = PerformanceMonitorDesc::embedded(Rect::new(0.0, 0.0, 640.0, 320.0), snap);
        let out_e = emit_performance_monitor(12, &expanded, ControlState::default());
        assert!(!out_e.primitives.is_empty());
        assert!(expanded.backdrop_request(12).is_none());
        assert!(
            out_e
                .sub_hits
                .iter()
                .any(|h| h.node == metric_button_key(12))
        );
    }

    #[test]
    fn standard_mode_never_overflows_card_bounds() {
        let snap = PerformanceSnapshot::catalog_preview();
        for size in [STANDARD_HUD_SIZE, Vec2::new(240.0, 180.0)] {
            let card = Rect::new(100.0, 100.0, size.x, size.y);
            let desc = PerformanceMonitorDesc::new(card, snap.clone());
            let out = emit_performance_monitor(77, &desc, ControlState::default());
            for prim in &out.primitives {
                let p_bottom = prim.local_pos[1] + prim.size[1];
                assert!(
                    p_bottom <= card.max().y + 3.0,
                    "primitive overflowed card bottom: {p_bottom} > {} (card size {size:?})",
                    card.max().y
                );
            }
        }
    }

    #[test]
    fn state_handles_pause_corner_expand_copy_and_metric_tabs() {
        let mut state = PerformanceMonitorState::default();
        assert_eq!(
            state.handle_action(9, pause_button_key(9)),
            PerformanceMonitorAction::PausedChanged(true)
        );
        assert!(state.paused);
        assert_eq!(
            state.handle_action(9, corner_button_key(9)),
            PerformanceMonitorAction::CornerChanged(PerformanceMonitorCorner::BottomLeft)
        );
        assert_eq!(
            state.handle_action(9, expand_button_key(9)),
            PerformanceMonitorAction::ModeChanged(PerformanceMonitorMode::Expanded)
        );
        assert_eq!(
            state.handle_action(9, metric_tab_key(9, 2)),
            PerformanceMonitorAction::MetricChanged(PerformanceChartMetric::UploadBytes)
        );
        assert_eq!(
            state.handle_action(9, copy_button_key(9)),
            PerformanceMonitorAction::CopySnapshot
        );
    }

    #[test]
    fn performance_monitor_corner_converts_losslessly_to_rect_anchor() {
        let pairs = [
            (PerformanceMonitorCorner::TopLeft, RectAnchor::TopLeft),
            (PerformanceMonitorCorner::TopRight, RectAnchor::TopRight),
            (PerformanceMonitorCorner::BottomLeft, RectAnchor::BottomLeft),
            (
                PerformanceMonitorCorner::BottomRight,
                RectAnchor::BottomRight,
            ),
        ];
        for (corner, expected) in pairs {
            assert_eq!(RectAnchor::from(corner), expected);
        }
    }

    #[test]
    fn stable_shape_24_states_and_fluent_icon_bar_contract() {
        let snap = PerformanceSnapshot::catalog_preview();
        let vp = Rect::new(0.0, 0.0, 1280.0, 720.0);
        for mode in [
            PerformanceMonitorMode::Compact,
            PerformanceMonitorMode::Standard,
        ] {
            let desc = PerformanceMonitorDesc::floating(
                vp,
                PerformanceMonitorCorner::BottomRight,
                mode,
                snap.clone(),
            );
            let mut prim_counts = Vec::new();
            let mut icon_counts = Vec::new();
            for phase in [
                PointerPhase::Idle,
                PointerPhase::Hovered,
                PointerPhase::Pressed,
            ] {
                for focused in [false, true] {
                    for disabled in [false, true] {
                        for selected in [false, true] {
                            let state = ControlState {
                                phase,
                                focused,
                                focus_visible: focused,
                                disabled,
                                selected,
                            };
                            let out = emit_performance_monitor(88, &desc, state);
                            prim_counts.push(out.primitives.len());
                            icon_counts.push(out.icons.len());
                        }
                    }
                }
            }
            assert_eq!(prim_counts.len(), 24);
            assert!(
                prim_counts.iter().all(|&c| c == prim_counts[0]),
                "{mode:?} primitive count must be constant across 24 states: {prim_counts:?}"
            );
            assert!(
                icon_counts.iter().all(|&c| c == icon_counts[0]),
                "{mode:?} icon count must be constant across 24 states: {icon_counts:?}"
            );
        }

        let std_desc = PerformanceMonitorDesc::floating(
            vp,
            PerformanceMonitorCorner::TopRight,
            PerformanceMonitorMode::Standard,
            snap,
        );
        let std_out = emit_performance_monitor(89, &std_desc, ControlState::default());
        assert_eq!(std_out.icons.len(), 5);
        assert_eq!(
            std_out.icons[0].source,
            IconSource::fluent(FluentIcon::Pause)
        );
        assert_eq!(
            std_out.icons[1].source,
            IconSource::fluent(FluentIcon::Copy)
        );
        assert_eq!(
            std_out.icons[2].source,
            IconSource::fluent(FluentIcon::Snap)
        );
        assert_eq!(
            std_out.icons[3].source,
            IconSource::fluent(FluentIcon::Minus)
        );
        assert_eq!(
            std_out.icons[4].source,
            IconSource::fluent(FluentIcon::Plus)
        );
    }
}
