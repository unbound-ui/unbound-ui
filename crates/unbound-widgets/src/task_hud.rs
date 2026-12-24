//! Win11 风格后台任务进度悬浮浮卡与活动队列栈（`TaskHud`）。
//!
//! 提供：
//! - 多任务队列状态机（[`TaskHudState`]）：支持 `dedup_key` 逻辑键去重防僵尸（[`TaskDedupPolicy`]）、
//!   真实 `0.0..=1.0` 进度与速率追踪（[`TaskProgress`] / [`TaskTransferStats`]）、
//!   多任务默认折叠单行摘要胶囊、终态自动延时收起（悬停冻结倒计时）以及
//!   [`TaskHudDirtyHint`] 局部重绘分级；
//! - 统一几何与避让求解（[`TaskHudPlacement`] / [`TaskHudMetrics`]）：右下角固定宽
//!   `320–360dp`、距右下 `16dp` 悬浮定位，支持底部避让偏移与 `avoid_rects` 避让；
//! - 图元与图标发射器（[`emit_task_hud`]）与 `LayerTier::GlobalIsland` 浮层封装
//!   （[`emit_task_hud_overlay`]），内置展开/收起、取消、重试、关闭、清除与跳转独立子热区及内容硬件裁剪。

use accesskit::{Live, Role};
use unbound_a11y::{A11yAction, A11yNode};
use unbound_input::{CursorKind, HitRegion};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use unbound_gpu::data::{GpuClipNode, GpuPrimitiveInstance};
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};

use crate::avoidance::{
    AvoidanceItem, AvoidanceLayerId, AvoidanceLayoutConfig, LayeredAvoidanceSolver,
};
use crate::icon_renderer::IconDrawCommand;
use crate::primitive::{glyphs as emit_glyphs, surface};
use crate::surface_chrome::{OverlayElevationTier, SurfaceChrome};
use crate::{ControlState, OverlaySurface, WidgetOutput};

const LAYER: unbound_input::HitLayer = unbound_input::HitLayer::GlobalIsland;
const TASK_HUD_CONTENT_CLIP_IDX: u32 = 0;
const TASK_HUD_ACTION_ICON_SIZE: f32 = 12.0;

/// 任务稳定唯一标识。
pub type TaskId = u64;

/// 后台任务历史归档环形队列的默认上限。
pub const DEFAULT_TASK_HISTORY_LIMIT: usize = 64;

/// 后台任务真实进度语义（废除区间压缩映射，严格保持 `0.0..=1.0`）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum TaskProgress {
    /// 确定性进度，严格钳制在 `0.0..=1.0`。
    Determinate(f32),
    /// 未知总长的不确定态进度。
    Indeterminate,
}

impl Default for TaskProgress {
    fn default() -> Self {
        Self::Determinate(0.0)
    }
}

impl TaskProgress {
    /// 从浮点比例构造进度值；非有限值自动降级为 [`Self::Indeterminate`]。
    #[must_use]
    pub fn from_fraction(value: f32) -> Self {
        if value.is_finite() {
            Self::Determinate(value.clamp(0.0, 1.0))
        } else {
            Self::Indeterminate
        }
    }

    /// 返回确定性 `0.0..=1.0` 浮点进度；不确定态返回 `None`。
    #[must_use]
    pub const fn fraction(self) -> Option<f32> {
        match self {
            Self::Determinate(v) => Some(v),
            Self::Indeterminate => None,
        }
    }
}

/// 后台任务生命周期状态。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TaskStatus {
    /// 排队等待执行。
    Queued,
    /// 运行中（默认）。
    #[default]
    Running,
    /// 告警（存在非致命异常或部分完成警告）。
    Warning,
    /// 已完成。
    Completed,
    /// 执行失败。
    Failed,
    /// 已取消。
    Cancelled,
}

impl TaskStatus {
    /// 全部任务状态变体列表（按生命周期顺序）。
    pub const ALL: [Self; 6] = [
        Self::Queued,
        Self::Running,
        Self::Warning,
        Self::Completed,
        Self::Failed,
        Self::Cancelled,
    ];

    /// 是否属于终态（可被一键清除或按策略自动收起）。
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Warning | Self::Completed | Self::Failed | Self::Cancelled
        )
    }

    /// 是否属于活跃执行态（排队或运行中）。
    #[must_use]
    pub const fn is_active(self) -> bool {
        matches!(self, Self::Queued | Self::Running)
    }

    /// 返回指定语种对应的状态展示标签（由 `unbound-i18n-codegen` 编译期生成）。
    #[must_use]
    pub const fn localized_label(self, locale: crate::i18n::Locale) -> &'static str {
        let labels = crate::BuiltinWidgetLabels::for_locale(locale);
        match self {
            Self::Queued => labels.task_status_queued,
            Self::Running => labels.task_status_running,
            Self::Warning => labels.task_status_warning,
            Self::Completed => labels.task_status_completed,
            Self::Failed => labels.task_status_failed,
            Self::Cancelled => labels.task_status_cancelled,
        }
    }

    /// 返回当前全局激活语种对应的状态展示标签。
    #[must_use]
    pub fn localized_label_current(self) -> &'static str {
        self.localized_label(crate::i18n::global_locale())
    }

    /// 返回状态对应的英文展示标签（向后兼容入口，桥接至 [`Self::localized_label`]）。
    #[must_use]
    pub const fn label(self) -> &'static str {
        self.localized_label(crate::i18n::Locale::EnUs)
    }
}

/// 任务列表与归档队列的状态筛选条件。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TaskFilter {
    /// 显示全部任务（默认）。
    #[default]
    All,
    /// 仅显示活跃任务（排队或运行中）。
    Active,
    /// 仅显示已完成任务。
    Completed,
    /// 仅显示失败任务。
    Failed,
    /// 仅显示告警任务。
    Warning,
    /// 仅显示已取消任务。
    Cancelled,
}

impl TaskFilter {
    /// 判断给定 [`TaskStatus`] 是否匹配当前筛选条件。
    #[must_use]
    pub const fn matches(self, status: TaskStatus) -> bool {
        match self {
            Self::All => true,
            Self::Active => status.is_active(),
            Self::Completed => matches!(status, TaskStatus::Completed),
            Self::Failed => matches!(status, TaskStatus::Failed),
            Self::Warning => matches!(status, TaskStatus::Warning),
            Self::Cancelled => matches!(status, TaskStatus::Cancelled),
        }
    }
}

/// 同 `dedup_key` 逻辑键冲突时的去重策略。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TaskDedupPolicy {
    /// 允许同逻辑键并存多条任务。
    #[default]
    AllowMultiple,
    /// 若存在同 `dedup_key` 的活跃任务，幂等拒绝新任务并返回已有任务 ID。
    RejectIfActive,
    /// 若存在同 `dedup_key` 的活跃任务，原子终结旧项并记录取消请求，以新任务替代（杜绝僵尸双任务）。
    ReplaceActive,
}

/// 后台下载或传输类任务的实时字节统计。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskTransferStats {
    /// 已传输字节数。
    pub transferred_bytes: u64,
    /// 预计总字节数（`None` 表示未知总长）。
    pub total_bytes: Option<u64>,
    /// 当前传输速率（字节/秒）。
    pub bytes_per_sec: u64,
}

impl TaskTransferStats {
    /// 格式化紧凑速率与字节进度摘要（如 `"12.0 MB / 48.0 MB · 4.0 MB/s"`）。
    #[must_use]
    pub fn format_summary(&self) -> String {
        let done = format_bytes_compact(self.transferred_bytes);
        let speed = format_bytes_compact(self.bytes_per_sec);
        match self.total_bytes {
            Some(total) => format!("{done} / {} - {speed}/s", format_bytes_compact(total)),
            None => format!("{done} - {speed}/s"),
        }
    }
}

/// 格式化紧凑字节数。
fn format_bytes_compact(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// 单个后台任务进度项。
#[derive(Clone, Debug, PartialEq)]
pub struct TaskActivityItem {
    /// 任务唯一标识。
    pub id: TaskId,
    /// 可选逻辑去重键（例如 `"app.update.download"`），用于防止同源任务僵尸重复。
    pub dedup_key: Option<String>,
    /// 任务标题。
    pub title: String,
    /// 进度范围 `0.0..=1.0`（与 [`Self::progress_mode`] 保持同步）。
    pub progress: f32,
    /// 精确进度模式（确定性 `0.0..=1.0` 或不确定态）。
    pub progress_mode: TaskProgress,
    /// 可选当前阶段说明文案（如 `"Applying delta"`、`"Verifying signature"`）。
    pub stage_label: Option<String>,
    /// 可选实时字节速率与总量统计。
    pub transfer: Option<TaskTransferStats>,
    /// 是否允许取消。
    pub cancellable: bool,
    /// 失败或取消后是否允许直接重试。
    pub retryable: bool,
    /// 可选点击卡片主体跳转的目标页面标识（如 `"settings.updates"`）。
    pub target_route: Option<String>,
    /// 当前任务状态。
    pub status: TaskStatus,
    /// 可选失败或状态说明信息。
    pub message: Option<String>,
    /// 可选扩展详情文本槽位（供宿主或 `TaskCenter` 承载通用附加说明，不含业务语义）。
    pub detail: Option<String>,
    /// 可选自定义角标/徽章文案槽位（供宿主或 `TaskCenter` 展示通用标签）。
    pub badge: Option<String>,
    /// 进入可自动收起终态后已累计的毫秒数。
    pub terminal_elapsed_ms: u32,
}

impl TaskActivityItem {
    /// 创建运行中确定性进度任务项（默认允许取消）。
    #[must_use]
    pub fn new(id: TaskId, title: impl Into<String>, progress: f32) -> Self {
        let clamped = if progress.is_finite() {
            progress.clamp(0.0, 1.0)
        } else {
            0.0
        };
        Self {
            id,
            dedup_key: None,
            title: title.into(),
            progress: clamped,
            progress_mode: TaskProgress::from_fraction(progress),
            stage_label: None,
            transfer: None,
            cancellable: true,
            retryable: false,
            target_route: None,
            status: TaskStatus::Running,
            message: None,
            detail: None,
            badge: None,
            terminal_elapsed_ms: 0,
        }
    }

    /// 绑定逻辑去重键。
    #[must_use]
    pub fn with_dedup_key(mut self, key: impl Into<String>) -> Self {
        let key = key.into();
        if !key.trim().is_empty() {
            self.dedup_key = Some(key);
        }
        self
    }

    /// 标记为不确定态进度。
    #[must_use]
    pub const fn with_indeterminate(mut self) -> Self {
        self.progress_mode = TaskProgress::Indeterminate;
        self
    }

    /// 设置当前阶段文案。
    #[must_use]
    pub fn with_stage_label(mut self, stage: impl Into<String>) -> Self {
        self.stage_label = Some(stage.into());
        self
    }

    /// 设置传输字节与速率统计。
    #[must_use]
    pub const fn with_transfer(mut self, transfer: TaskTransferStats) -> Self {
        self.transfer = Some(transfer);
        self
    }

    /// 设置是否允许取消。
    #[must_use]
    pub const fn with_cancellable(mut self, cancellable: bool) -> Self {
        self.cancellable = cancellable;
        self
    }

    /// 设置失败后是否允许重试。
    #[must_use]
    pub const fn with_retryable(mut self, retryable: bool) -> Self {
        self.retryable = retryable;
        self
    }

    /// 设置点击卡片主体时的跳转目标路由标识。
    #[must_use]
    pub fn with_target_route(mut self, target: impl Into<String>) -> Self {
        let target = target.into();
        if !target.trim().is_empty() {
            self.target_route = Some(target);
        }
        self
    }

    /// 设置任务状态与可选说明。
    #[must_use]
    pub fn with_status(mut self, status: TaskStatus, message: Option<String>) -> Self {
        self.status = status;
        self.message = message;
        self
    }

    /// 设置可扩展详情文本槽位（空字符串忽略）。
    #[must_use]
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        let detail = detail.into();
        if !detail.trim().is_empty() {
            self.detail = Some(detail);
        }
        self
    }

    /// 设置自定义角标/徽章文案槽位（空字符串忽略）。
    #[must_use]
    pub fn with_badge(mut self, badge: impl Into<String>) -> Self {
        let badge = badge.into();
        if !badge.trim().is_empty() {
            self.badge = Some(badge);
        }
        self
    }

    /// 组合次级状态行文案（阶段 / 速率 / 错误消息）。
    #[must_use]
    pub fn subtitle_text(&self) -> String {
        if let Some(msg) = self.message.as_deref().filter(|m| !m.trim().is_empty()) {
            return msg.to_owned();
        }
        match (self.stage_label.as_deref(), self.transfer.as_ref()) {
            (Some(stage), Some(stats)) => format!("{stage} - {}", stats.format_summary()),
            (Some(stage), None) => stage.to_owned(),
            (None, Some(stats)) => stats.format_summary(),
            (None, None) => self.status.label().to_owned(),
        }
    }
}

/// 插入/更新任务项的确定性结果。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum UpsertOutcome {
    /// 新增插入。
    Inserted(TaskId),
    /// 按同 `id` 原地更新。
    Updated(TaskId),
    /// 命中 `RejectIfActive` 策略，幂等拒绝并返回已存在的活跃任务 ID。
    RejectedExisting(TaskId),
    /// 命中 `ReplaceActive` 策略，已原子取消旧任务并插入新任务。
    Replaced {
        /// 新插入的任务 ID。
        new_id: TaskId,
        /// 被原子终结并加入取消队列的旧任务 ID。
        cancelled_old_id: TaskId,
    },
}

/// 状态变化对应的重绘/布局脏标记建议。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TaskHudDirtyHint {
    /// 无变化，无需唤醒重绘。
    None,
    /// 仅进度条填充或速率文本变化，走 `DirtyFlags::PAINT` 局部重绘即可。
    PaintOnly,
    /// 任务增删、状态跃迁、折叠切换或高度变化，需同步触发布局与重绘。
    LayoutAndPaint,
}

/// `TaskHud` 子热区交互解码后的强类型事件。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskHudEvent {
    /// 点击展开或收起多任务摘要胶囊。
    ToggleCollapsed,
    /// 点击指定任务的取消按钮。
    CancelRequested(TaskId),
    /// 点击失败任务的重试按钮。
    RetryRequested {
        /// 任务 ID。
        id: TaskId,
        /// 可选逻辑去重键。
        dedup_key: Option<String>,
    },
    /// 点击任务卡片主体跳转至目标页面。
    OpenTarget {
        /// 任务 ID。
        id: TaskId,
        /// 目标页面路由标识。
        target: String,
    },
    /// 点击单条终态任务的关闭按钮。
    Dismissed(TaskId),
    /// 点击一键清除所有终态任务。
    ClearTerminal,
    /// 点击头部显式隐藏按钮请求隐藏浮卡。
    HideRequested,
}

/// 面向宿主与 `TaskCenter` 的统一任务控制命令事件。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TaskAction {
    /// 请求取消指定活跃任务。
    Cancel(TaskId),
    /// 请求重试指定可重试任务（由宿主决定具体重试执行）。
    Retry(TaskId),
    /// 关闭并归档指定任务。
    Dismiss(TaskId),
    /// 清除所有已进入终态的任务并归档至历史队列。
    ClearCompleted,
    /// 清空历史归档队列。
    ClearHistory,
}

/// `TaskHud` 悬浮定位与避让配置（右下角固定宽 `320–360dp`，距右下 `16dp`）。
#[derive(Clone, Debug, PartialEq)]
pub struct TaskHudPlacement {
    /// 浮卡目标宽度（默认 `340.0`，自动钳制在 `320.0..=360.0`）。
    pub width: f32,
    /// 距离视口右下角边距（默认 `16.0`）。
    pub inset: f32,
    /// 展开态列表区域最大高度（默认 `288.0`，可视 3–4 条，超出内部滚动）。
    pub max_list_height: f32,
    /// 额外底部避让偏移（如存在底部状态栏时避开状态栏高度，默认 `0.0`）。
    pub bottom_offset: f32,
    /// 额外需要避让的屏幕矩形列表（与浮卡重叠时自动上移留出安全距）。
    pub avoid_rects: Vec<Rect>,
}

impl Default for TaskHudPlacement {
    fn default() -> Self {
        Self {
            width: 340.0,
            inset: 16.0,
            max_list_height: 288.0,
            bottom_offset: 0.0,
            avoid_rects: Vec::new(),
        }
    }
}

impl TaskHudPlacement {
    /// 浮卡最小宽度（dp）。
    pub const MIN_WIDTH: f32 = 320.0;
    /// 浮卡最大宽度（dp）。
    pub const MAX_WIDTH: f32 = 360.0;
    /// 与避让矩形之间的安全间隙（dp）。
    pub const AVOID_GAP: f32 = 8.0;

    /// 在给定逻辑视口矩形与期望内容高度下，求解右下角紧凑悬浮矩形（永不越出视口且自动避让）。
    #[must_use]
    pub fn resolve_rect(&self, viewport: Rect, desired_height: f32) -> Rect {
        let inset = self.inset.max(0.0);
        let available_w = (viewport.width() - inset * 2.0).max(160.0);
        let clamped_w = self
            .width
            .clamp(Self::MIN_WIDTH, Self::MAX_WIDTH)
            .min(available_w);
        let max_h = (viewport.height() - inset * 2.0).max(TaskHudMetrics::CAPSULE_HEIGHT);
        let h = desired_height
            .clamp(
                TaskHudMetrics::CAPSULE_HEIGHT,
                TaskHudMetrics::MAX_EXPANDED_HEIGHT,
            )
            .min(max_h);

        let x = (viewport.max().x - inset - clamped_w).max(viewport.origin.x + inset);
        let y = viewport.max().y - inset - self.bottom_offset.max(0.0) - h;

        // 角落悬浮任务 HUD 独立位于 GlobalIsland 层级，不再受下方页面按钮或分割线避让挤压。
        let mut candidate = Rect::new(x, y, clamped_w, h);
        let min_y = viewport.origin.y + inset;
        let max_y = (viewport.max().y - inset - h).max(min_y);
        candidate.origin.y = candidate.origin.y.clamp(min_y, max_y);
        candidate
    }
}

/// 判断两个矩形是否严格相交。
#[cfg(test)]
fn rects_overlap(a: Rect, b: Rect) -> bool {
    a.origin.x < b.max().x
        && a.max().x > b.origin.x
        && a.origin.y < b.max().y
        && a.max().y > b.origin.y
}

/// 驱动 `TaskHud` 布局、图元、文本与子热区坐标的统一度量常量。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TaskHudMetrics;

impl TaskHudMetrics {
    /// 折叠态单行摘要胶囊高度（dp）。
    pub const CAPSULE_HEIGHT: f32 = 44.0;
    /// 单任务紧凑浮卡高度（dp）。
    pub const SINGLE_CARD_HEIGHT: f32 = 80.0;
    /// 展开态顶部摘要栏高度（dp）。
    pub const HEADER_HEIGHT: f32 = 36.0;
    /// 展开态单条任务行高（dp）。
    pub const ITEM_ROW_HEIGHT: f32 = 64.0;
    /// 展开态整体最大高度（header 36 + list 288 = 324dp）。
    pub const MAX_EXPANDED_HEIGHT: f32 = 324.0;
    /// 水平内边距（dp）。
    pub const PADDING_X: f32 = 12.0;
    /// 顶部内边距（dp）。
    pub const PADDING_Y: f32 = 10.0;
    /// WinUI 进度条高度（dp）。
    pub const PROGRESS_HEIGHT: f32 = 3.0;
    /// 行尾动作按钮尺寸（dp）。
    pub const ACTION_BTN_SIZE: f32 = 22.0;

    /// 计算当前描述符期望的浮卡高度（零任务返回 `0.0`）。
    #[must_use]
    pub fn desired_height(desc: &TaskHudDesc) -> f32 {
        let count = desc.tasks.len();
        if count == 0 && desc.total_task_count == 0 {
            return 0.0;
        }
        if desc.collapsed {
            return Self::CAPSULE_HEIGHT;
        }
        if count == 1 {
            return Self::SINGLE_CARD_HEIGHT;
        }
        let list_h = (count as f32 * Self::ITEM_ROW_HEIGHT).min(desc.placement.max_list_height);
        (Self::HEADER_HEIGHT + list_h + Self::PADDING_Y).min(Self::MAX_EXPANDED_HEIGHT)
    }

    /// 计算「隐藏任务浮卡」按钮热区（位于头部最右侧）。
    #[must_use]
    pub fn hide_button_rect(hud_rect: Rect) -> Rect {
        Rect::new(
            hud_rect.max().x - Self::PADDING_X - Self::ACTION_BTN_SIZE,
            hud_rect.origin.y + (Self::HEADER_HEIGHT - Self::ACTION_BTN_SIZE) * 0.5,
            Self::ACTION_BTN_SIZE,
            Self::ACTION_BTN_SIZE,
        )
    }

    /// 计算展开/折叠切换按钮热区（紧邻隐藏按钮左侧）。
    #[must_use]
    pub fn toggle_button_rect(hud_rect: Rect) -> Rect {
        let hide = Self::hide_button_rect(hud_rect);
        Rect::new(
            hide.origin.x - Self::ACTION_BTN_SIZE - 6.0,
            hide.origin.y,
            Self::ACTION_BTN_SIZE,
            Self::ACTION_BTN_SIZE,
        )
    }

    /// 计算「一键清除终态」按钮热区（紧邻展开按钮左侧）。
    #[must_use]
    pub fn clear_button_rect(hud_rect: Rect) -> Rect {
        let toggle = Self::toggle_button_rect(hud_rect);
        Rect::new(
            toggle.origin.x - Self::ACTION_BTN_SIZE - 6.0,
            toggle.origin.y,
            Self::ACTION_BTN_SIZE,
            Self::ACTION_BTN_SIZE,
        )
    }

    /// 计算展开态任务列表视口裁切矩形（折叠或空队列返回 `Rect::ZERO`）。
    #[must_use]
    pub fn list_viewport_rect(hud_rect: Rect, desc: &TaskHudDesc) -> Rect {
        if desc.collapsed || desc.tasks.is_empty() {
            return Rect::ZERO;
        }
        let top_inset = if desc.tasks.len() == 1 {
            Self::PADDING_Y
        } else {
            Self::HEADER_HEIGHT
        };
        Rect::new(
            hud_rect.origin.x,
            hud_rect.origin.y + top_inset,
            hud_rect.size.x,
            (hud_rect.size.y - top_inset).max(0.0),
        )
    }

    /// 计算第 `idx` 条任务项的行矩形（已计入 `scroll_offset`）。
    #[must_use]
    pub fn task_row_rect(hud_rect: Rect, desc: &TaskHudDesc, idx: usize) -> Rect {
        let base_y = if desc.collapsed {
            hud_rect.origin.y + 6.0
        } else if desc.tasks.len() == 1 {
            hud_rect.origin.y + Self::PADDING_Y
        } else {
            hud_rect.origin.y + Self::HEADER_HEIGHT + idx as f32 * Self::ITEM_ROW_HEIGHT
                - desc.scroll_offset.max(0.0)
        };
        let row_h = if desc.collapsed {
            Self::CAPSULE_HEIGHT - 12.0
        } else {
            Self::ITEM_ROW_HEIGHT
        };
        Rect::new(
            hud_rect.origin.x + Self::PADDING_X,
            base_y,
            (hud_rect.size.x - Self::PADDING_X * 2.0).max(40.0),
            row_h,
        )
    }

    /// 计算单条任务行的进度条轨道矩形。
    #[must_use]
    pub fn progress_track_rect(row_rect: Rect) -> Rect {
        Rect::new(
            row_rect.origin.x,
            row_rect.max().y - 10.0,
            row_rect.size.x.max(20.0),
            Self::PROGRESS_HEIGHT,
        )
    }

    /// 计算单条任务行尾的主操作按钮矩形（运行中为取消，失败为重试，终态为关闭）。
    #[must_use]
    pub fn row_action_button_rect(row_rect: Rect) -> Rect {
        Rect::new(
            row_rect.max().x - Self::ACTION_BTN_SIZE,
            row_rect.origin.y + 2.0,
            Self::ACTION_BTN_SIZE,
            Self::ACTION_BTN_SIZE,
        )
    }
}

// ── 确定性子热区节点键编解码 ──

const SUBHIT_TAG_TOGGLE: u64 = 0x7A5C_0001;
const SUBHIT_TAG_CLEAR: u64 = 0x7A5C_0002;
const SUBHIT_TAG_HIDE: u64 = 0x7A5C_0003;
const SUBHIT_TAG_CANCEL: u64 = 0x7A5C_0010;
const SUBHIT_TAG_RETRY: u64 = 0x7A5C_0020;
const SUBHIT_TAG_DISMISS: u64 = 0x7A5C_0030;
const SUBHIT_TAG_OPEN: u64 = 0x7A5C_0040;

fn mix_subhit_key(base: u64, tag: u64, task_id: u64) -> u64 {
    let mut h = base ^ tag.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9) ^ task_id.wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^ (h >> 31)
}

/// 生成展开/折叠切换按钮的确定性子热区节点 ID。
#[must_use]
pub fn task_hud_toggle_key(base_node: u64) -> u64 {
    mix_subhit_key(base_node, SUBHIT_TAG_TOGGLE, 0)
}

/// 生成「清除终态任务」按钮的确定性子热区节点 ID。
#[must_use]
pub fn task_hud_clear_key(base_node: u64) -> u64 {
    mix_subhit_key(base_node, SUBHIT_TAG_CLEAR, 0)
}

/// 生成「隐藏任务浮卡」按钮的确定性子热区节点 ID。
#[must_use]
pub fn task_hud_hide_key(base_node: u64) -> u64 {
    mix_subhit_key(base_node, SUBHIT_TAG_HIDE, 0)
}

/// 生成指定任务「取消」按钮的确定性子热区节点 ID。
#[must_use]
pub fn task_hud_cancel_key(base_node: u64, task_id: TaskId) -> u64 {
    mix_subhit_key(base_node, SUBHIT_TAG_CANCEL, task_id)
}

/// 生成指定任务「重试」按钮的确定性子热区节点 ID。
#[must_use]
pub fn task_hud_retry_key(base_node: u64, task_id: TaskId) -> u64 {
    mix_subhit_key(base_node, SUBHIT_TAG_RETRY, task_id)
}

/// 生成指定终态任务「关闭」按钮的确定性子热区节点 ID。
#[must_use]
pub fn task_hud_dismiss_key(base_node: u64, task_id: TaskId) -> u64 {
    mix_subhit_key(base_node, SUBHIT_TAG_DISMISS, task_id)
}

/// 生成指定任务卡片主体「跳转目标页」的确定性子热区节点 ID。
#[must_use]
pub fn task_hud_open_key(base_node: u64, task_id: TaskId) -> u64 {
    mix_subhit_key(base_node, SUBHIT_TAG_OPEN, task_id)
}

/// 将命中的子热区节点 ID 解码为强类型 [`TaskHudEvent`]。
#[must_use]
pub fn decode_task_hud_hit(
    base_node: u64,
    hit_node: u64,
    tasks: &[TaskActivityItem],
) -> Option<TaskHudEvent> {
    if hit_node == task_hud_toggle_key(base_node) {
        return Some(TaskHudEvent::ToggleCollapsed);
    }
    if hit_node == task_hud_clear_key(base_node) {
        return Some(TaskHudEvent::ClearTerminal);
    }
    if hit_node == task_hud_hide_key(base_node) {
        return Some(TaskHudEvent::HideRequested);
    }
    for task in tasks {
        if hit_node == task_hud_cancel_key(base_node, task.id) {
            return Some(TaskHudEvent::CancelRequested(task.id));
        }
        if hit_node == task_hud_retry_key(base_node, task.id) {
            return Some(TaskHudEvent::RetryRequested {
                id: task.id,
                dedup_key: task.dedup_key.clone(),
            });
        }
        if hit_node == task_hud_dismiss_key(base_node, task.id) {
            return Some(TaskHudEvent::Dismissed(task.id));
        }
        if hit_node == task_hud_open_key(base_node, task.id) {
            if let Some(target) = &task.target_route {
                return Some(TaskHudEvent::OpenTarget {
                    id: task.id,
                    target: target.clone(),
                });
            }
        }
    }
    None
}

/// 后台任务队列交互状态机。
#[derive(Clone, Debug, PartialEq)]
pub struct TaskHudState {
    /// 任务队列。
    pub tasks: Vec<TaskActivityItem>,
    /// 是否折叠为单行摘要胶囊（多任务场景默认自动折叠）。
    pub collapsed: bool,
    /// 展开态列表内部滚动偏移（dp）。
    pub scroll_offset: f32,
    /// 鼠标指针当前是否悬停在浮卡上（悬停期间冻结终态自动收起倒计时）。
    pub hovered: bool,
    /// 悬浮定位与避让配置。
    pub placement: TaskHudPlacement,
    /// `Completed` 终态自动收起延时（毫秒，默认 `4000`）。
    pub completed_dismiss_ms: u32,
    /// `Cancelled` 终态自动收起延时（毫秒，默认 `2000`）。
    pub cancelled_dismiss_ms: u32,
    /// 用户是否显式手动关闭/隐藏浮卡（隐藏后不会因任务进度刷新自动重开，仅由显式入口重新唤起）。
    pub hidden: bool,
    /// 用户是否显式切换过折叠态（避免覆盖用户手动展开选择）。
    user_toggled_collapse: bool,
    /// 等待宿主消费的取消请求任务 ID 队列。
    pending_cancels: Vec<TaskId>,
    /// 已结束或被移除任务的 FIFO 环形归档历史队列（默认上限 [`DEFAULT_TASK_HISTORY_LIMIT`]）。
    history: Vec<TaskActivityItem>,
    /// 历史归档队列最大保留条数（`0` 表示禁用归档）。
    history_limit: usize,
}

impl Default for TaskHudState {
    fn default() -> Self {
        Self {
            tasks: Vec::new(),
            collapsed: false,
            scroll_offset: 0.0,
            hovered: false,
            placement: TaskHudPlacement::default(),
            completed_dismiss_ms: 4_000,
            cancelled_dismiss_ms: 2_000,
            hidden: false,
            user_toggled_collapse: false,
            pending_cancels: Vec::new(),
            history: Vec::new(),
            history_limit: DEFAULT_TASK_HISTORY_LIMIT,
        }
    }
}

impl TaskHudState {
    /// 创建空任务队列状态。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 返回当前历史归档队列的只读切片（按归档先后 FIFO 排列，队尾最新）。
    #[must_use]
    pub fn history(&self) -> &[TaskActivityItem] {
        &self.history
    }

    /// 返回当前历史归档队列上限。
    #[must_use]
    pub const fn history_limit(&self) -> usize {
        self.history_limit
    }

    /// 动态调整历史归档队列上限；若小于当前归档数量，立即按 FIFO 淘汰最旧记录。
    pub fn set_history_limit(&mut self, limit: usize) {
        self.history_limit = limit;
        if limit == 0 {
            self.history.clear();
        } else if self.history.len() > limit {
            let drop_count = self.history.len() - limit;
            self.history.drain(0..drop_count);
        }
    }

    /// 清空历史归档队列，返回清除条数。
    pub fn clear_history(&mut self) -> usize {
        let count = self.history.len();
        self.history.clear();
        count
    }

    /// 按状态筛选当前活跃/留存任务列表。
    #[must_use]
    pub fn filtered_tasks(&self, filter: TaskFilter) -> Vec<&TaskActivityItem> {
        self.tasks
            .iter()
            .filter(|t| filter.matches(t.status))
            .collect()
    }

    /// 按状态筛选历史归档队列。
    #[must_use]
    pub fn filtered_history(&self, filter: TaskFilter) -> Vec<&TaskActivityItem> {
        self.history
            .iter()
            .filter(|t| filter.matches(t.status))
            .collect()
    }

    /// 将单条已移出任务队列的记录按 FIFO 规则归档至 `history`（同 `id` 去重并移至队尾）。
    fn archive_task(&mut self, item: TaskActivityItem) {
        if self.history_limit == 0 {
            return;
        }
        if let Some(pos) = self.history.iter().position(|t| t.id == item.id) {
            self.history.remove(pos);
        }
        while self.history.len() >= self.history_limit {
            self.history.remove(0);
        }
        self.history.push(item);
    }

    /// 当前浮卡是否应当显示（零任务或用户手动关闭隐藏时为 `false`）。
    #[must_use]
    pub fn is_visible(&self) -> bool {
        !self.tasks.is_empty() && !self.hidden
    }

    /// 显式隐藏任务浮卡（不取消后台任务，且后续进度更新不会自动重开）。
    pub fn hide(&mut self) {
        self.hidden = true;
    }

    /// 显式重新显示/唤起任务浮卡。
    pub fn show(&mut self) {
        self.hidden = false;
    }

    /// 重新唤起任务浮卡（`show` 的语义别名）。
    pub fn reopen(&mut self) {
        self.hidden = false;
    }

    /// 查询当前是否处于用户手动隐藏态。
    #[must_use]
    pub const fn is_hidden(&self) -> bool {
        self.hidden
    }

    /// 新增或按 `id` 更新任务项；若携带 `dedup_key`，默认按 [`TaskDedupPolicy::ReplaceActive`]
    /// 原子终结旧活跃任务并防僵尸重复。
    pub fn upsert_task(&mut self, item: TaskActivityItem) {
        let policy = if item.dedup_key.is_some() {
            TaskDedupPolicy::ReplaceActive
        } else {
            TaskDedupPolicy::AllowMultiple
        };
        let _ = self.upsert_task_with_policy(item, policy);
    }

    /// 按显式去重策略插入或更新任务项，返回确定性结果与脏标记建议。
    pub fn upsert_task_with_policy(
        &mut self,
        item: TaskActivityItem,
        policy: TaskDedupPolicy,
    ) -> (UpsertOutcome, TaskHudDirtyHint) {
        if let Some(existing) = self.tasks.iter_mut().find(|t| t.id == item.id) {
            *existing = item;
            return (
                UpsertOutcome::Updated(existing.id),
                TaskHudDirtyHint::LayoutAndPaint,
            );
        }

        let prev_len = self.tasks.len();
        let mut replaced_old: Option<TaskId> = None;

        if let Some(key) = item.dedup_key.as_deref() {
            if let Some(pos) = self
                .tasks
                .iter()
                .position(|t| !t.status.is_terminal() && t.dedup_key.as_deref() == Some(key))
            {
                let old_id = self.tasks[pos].id;
                match policy {
                    TaskDedupPolicy::AllowMultiple => {}
                    TaskDedupPolicy::RejectIfActive => {
                        return (
                            UpsertOutcome::RejectedExisting(old_id),
                            TaskHudDirtyHint::None,
                        );
                    }
                    TaskDedupPolicy::ReplaceActive => {
                        // 原子终结旧活跃任务并写入取消队列，同时归档旧项，杜绝僵尸双任务。
                        self.tasks[pos].status = TaskStatus::Cancelled;
                        self.tasks[pos].cancellable = false;
                        self.pending_cancels.push(old_id);
                        let removed = self.tasks.remove(pos);
                        self.archive_task(removed);
                        replaced_old = Some(old_id);
                    }
                }
            }
        }

        let new_id = item.id;
        self.tasks.push(item);

        // 多任务首次进入时默认折叠为单行摘要胶囊（尊重用户手动展开选择）。
        if prev_len <= 1 && self.tasks.len() >= 2 && !self.user_toggled_collapse {
            self.collapsed = true;
        }

        let outcome = match replaced_old {
            Some(cancelled_old_id) => UpsertOutcome::Replaced {
                new_id,
                cancelled_old_id,
            },
            None => UpsertOutcome::Inserted(new_id),
        };
        (outcome, TaskHudDirtyHint::LayoutAndPaint)
    }

    /// 更新指定任务的进度（自动钳制到 `0.0..=1.0`）；任务不存在时返回 `false`。
    pub fn update_progress(&mut self, id: TaskId, progress: f32) -> bool {
        let Some(task) = self.tasks.iter_mut().find(|t| t.id == id) else {
            return false;
        };
        let clamped = if progress.is_finite() {
            progress.clamp(0.0, 1.0)
        } else {
            0.0
        };
        task.progress = clamped;
        task.progress_mode = TaskProgress::from_fraction(progress);
        if task.status.is_active() && clamped >= 1.0 {
            task.status = TaskStatus::Completed;
            task.cancellable = false;
            task.terminal_elapsed_ms = 0;
        }
        true
    }

    /// 精细更新指定任务的真实进度、阶段说明与字节速率，并返回脏标记建议
    /// （纯进度/速率变化返回 [`TaskHudDirtyHint::PaintOnly`]）。
    pub fn update_progress_detailed(
        &mut self,
        id: TaskId,
        progress: TaskProgress,
        stage_label: Option<String>,
        transfer: Option<TaskTransferStats>,
    ) -> TaskHudDirtyHint {
        let Some(task) = self.tasks.iter_mut().find(|t| t.id == id) else {
            return TaskHudDirtyHint::None;
        };
        let prev_status = task.status;
        task.progress_mode = progress;
        if let TaskProgress::Determinate(v) = progress {
            task.progress = v.clamp(0.0, 1.0);
        }
        if let Some(stage) = stage_label {
            task.stage_label = Some(stage);
        }
        if let Some(stats) = transfer {
            task.transfer = Some(stats);
        }
        if task.status == TaskStatus::Queued {
            task.status = TaskStatus::Running;
        }
        if task.status.is_active() && matches!(progress, TaskProgress::Determinate(v) if v >= 1.0) {
            task.status = TaskStatus::Completed;
            task.cancellable = false;
            task.terminal_elapsed_ms = 0;
        }
        if task.status != prev_status {
            TaskHudDirtyHint::LayoutAndPaint
        } else {
            TaskHudDirtyHint::PaintOnly
        }
    }

    /// 将指定任务标记为已完成。
    pub fn mark_completed(&mut self, id: TaskId) -> bool {
        let Some(task) = self.tasks.iter_mut().find(|t| t.id == id) else {
            return false;
        };
        task.progress = 1.0;
        task.progress_mode = TaskProgress::Determinate(1.0);
        task.status = TaskStatus::Completed;
        task.cancellable = false;
        task.terminal_elapsed_ms = 0;
        true
    }

    /// 将指定任务标记为告警并附带说明。
    pub fn mark_warning(&mut self, id: TaskId, reason: impl Into<String>) -> bool {
        let Some(task) = self.tasks.iter_mut().find(|t| t.id == id) else {
            return false;
        };
        task.status = TaskStatus::Warning;
        task.cancellable = false;
        task.message = Some(reason.into());
        true
    }

    /// 将指定任务标记为失败并附带原因说明。
    pub fn mark_failed(&mut self, id: TaskId, reason: impl Into<String>) -> bool {
        let Some(task) = self.tasks.iter_mut().find(|t| t.id == id) else {
            return false;
        };
        task.status = TaskStatus::Failed;
        task.cancellable = false;
        task.message = Some(reason.into());
        true
    }

    /// 请求取消指定任务（触发回调并记录到 `pending_cancels`）；若不可取消或不存在则返回 `false`。
    pub fn request_cancel<F>(&mut self, id: TaskId, on_cancel: F) -> bool
    where
        F: FnOnce(TaskId),
    {
        let Some(task) = self.tasks.iter_mut().find(|t| t.id == id) else {
            return false;
        };
        if !task.cancellable || task.status.is_terminal() {
            return false;
        }
        task.status = TaskStatus::Cancelled;
        task.cancellable = false;
        task.terminal_elapsed_ms = 0;
        self.pending_cancels.push(id);
        on_cancel(id);
        true
    }

    /// 取出并清空待宿主处理的取消请求 ID 列表。
    pub fn take_cancel_requests(&mut self) -> Vec<TaskId> {
        std::mem::take(&mut self.pending_cancels)
    }

    /// 移除指定单条任务项并归档至 `history`（常用于关闭失败/告警终态卡）。
    pub fn dismiss_task(&mut self, id: TaskId) -> bool {
        let Some(pos) = self.tasks.iter().position(|t| t.id == id) else {
            return false;
        };
        let removed = self.tasks.remove(pos);
        self.archive_task(removed);
        if self.tasks.len() <= 1 {
            self.collapsed = false;
            self.user_toggled_collapse = false;
            self.scroll_offset = 0.0;
        }
        true
    }

    /// 切换折叠（单行摘要胶囊）/ 展开（完整任务清单）模式。
    pub fn toggle_collapsed(&mut self) -> bool {
        self.collapsed = !self.collapsed;
        self.user_toggled_collapse = true;
        if self.collapsed {
            self.scroll_offset = 0.0;
        }
        self.collapsed
    }

    /// 显式设置折叠态。
    pub fn set_collapsed(&mut self, collapsed: bool) {
        self.collapsed = collapsed;
        self.user_toggled_collapse = true;
    }

    /// 设置指针悬停态（悬停期间冻结终态自动收起倒计时）。
    pub fn set_hovered(&mut self, hovered: bool) {
        self.hovered = hovered;
    }

    /// 推进终态自动收起计时器（`Completed` 默认 `4000ms`、`Cancelled` 默认 `2000ms`；
    /// `Warning` / `Failed` 永不自动收起；悬停期间冻结倒计时；被收起项自动归档至 `history`）。
    pub fn tick_auto_dismiss(&mut self, delta_ms: u32) -> TaskHudDirtyHint {
        if self.hovered || delta_ms == 0 || self.tasks.is_empty() {
            return TaskHudDirtyHint::None;
        }
        let completed_limit = self.completed_dismiss_ms;
        let cancelled_limit = self.cancelled_dismiss_ms;
        let mut kept = Vec::with_capacity(self.tasks.len());
        let mut dismissed = Vec::new();
        for mut task in self.tasks.drain(..) {
            let keep = match task.status {
                TaskStatus::Completed => {
                    task.terminal_elapsed_ms = task.terminal_elapsed_ms.saturating_add(delta_ms);
                    task.terminal_elapsed_ms < completed_limit
                }
                TaskStatus::Cancelled => {
                    task.terminal_elapsed_ms = task.terminal_elapsed_ms.saturating_add(delta_ms);
                    task.terminal_elapsed_ms < cancelled_limit
                }
                TaskStatus::Queued
                | TaskStatus::Running
                | TaskStatus::Warning
                | TaskStatus::Failed => true,
            };
            if keep {
                kept.push(task);
            } else {
                dismissed.push(task);
            }
        }
        self.tasks = kept;
        let dismissed_any = !dismissed.is_empty();
        for task in dismissed {
            self.archive_task(task);
        }
        if dismissed_any {
            if self.tasks.len() <= 1 {
                self.collapsed = false;
                self.user_toggled_collapse = false;
                self.scroll_offset = 0.0;
            }
            TaskHudDirtyHint::LayoutAndPaint
        } else {
            TaskHudDirtyHint::None
        }
    }

    /// 在展开态滚动任务列表，自动钳制在合法滚动范围内。
    pub fn scroll_by(&mut self, delta_y: f32) {
        if self.collapsed || self.tasks.len() <= 1 {
            self.scroll_offset = 0.0;
            return;
        }
        let total_list_h = self.tasks.len() as f32 * TaskHudMetrics::ITEM_ROW_HEIGHT;
        let max_scroll = (total_list_h - self.placement.max_list_height).max(0.0);
        self.scroll_offset = (self.scroll_offset + delta_y).clamp(0.0, max_scroll);
    }

    /// 将解码后的 [`TaskHudEvent`] 归约到状态机。
    pub fn apply_event(&mut self, event: &TaskHudEvent) -> TaskHudDirtyHint {
        match event {
            TaskHudEvent::ToggleCollapsed => {
                self.toggle_collapsed();
                TaskHudDirtyHint::LayoutAndPaint
            }
            TaskHudEvent::CancelRequested(id) => {
                if self.request_cancel(*id, |_| {}) {
                    TaskHudDirtyHint::LayoutAndPaint
                } else {
                    TaskHudDirtyHint::None
                }
            }
            TaskHudEvent::Dismissed(id) => {
                if self.dismiss_task(*id) {
                    TaskHudDirtyHint::LayoutAndPaint
                } else {
                    TaskHudDirtyHint::None
                }
            }
            TaskHudEvent::ClearTerminal => {
                if self.clear_completed() > 0 {
                    TaskHudDirtyHint::LayoutAndPaint
                } else {
                    TaskHudDirtyHint::None
                }
            }
            TaskHudEvent::HideRequested => {
                if !self.hidden {
                    self.hidden = true;
                    TaskHudDirtyHint::LayoutAndPaint
                } else {
                    TaskHudDirtyHint::None
                }
            }
            TaskHudEvent::RetryRequested { .. } | TaskHudEvent::OpenTarget { .. } => {
                TaskHudDirtyHint::None
            }
        }
    }

    /// 将宿主或 `TaskCenter` 发出的 [`TaskAction`] 命令归约到状态机。
    ///
    /// [`TaskAction::Retry`] 由宿主决定具体重试执行策略，此处保持幂等无副作用并返回
    /// [`TaskHudDirtyHint::None`]。
    pub fn apply_action(&mut self, action: TaskAction) -> TaskHudDirtyHint {
        match action {
            TaskAction::Cancel(id) => {
                if self.request_cancel(id, |_| {}) {
                    TaskHudDirtyHint::LayoutAndPaint
                } else {
                    TaskHudDirtyHint::None
                }
            }
            TaskAction::Retry(_) => TaskHudDirtyHint::None,
            TaskAction::Dismiss(id) => {
                if self.dismiss_task(id) {
                    TaskHudDirtyHint::LayoutAndPaint
                } else {
                    TaskHudDirtyHint::None
                }
            }
            TaskAction::ClearCompleted => {
                if self.clear_completed() > 0 {
                    TaskHudDirtyHint::LayoutAndPaint
                } else {
                    TaskHudDirtyHint::None
                }
            }
            TaskAction::ClearHistory => {
                if self.clear_history() > 0 {
                    TaskHudDirtyHint::LayoutAndPaint
                } else {
                    TaskHudDirtyHint::None
                }
            }
        }
    }

    /// 清除所有已进入终态（Warning / Completed / Failed / Cancelled）的任务并归档至 `history`，返回清除数量。
    pub fn clear_completed(&mut self) -> usize {
        let mut kept = Vec::with_capacity(self.tasks.len());
        let mut cleared = Vec::new();
        for task in self.tasks.drain(..) {
            if task.status.is_terminal() {
                cleared.push(task);
            } else {
                kept.push(task);
            }
        }
        self.tasks = kept;
        let cleared_count = cleared.len();
        for task in cleared {
            self.archive_task(task);
        }
        if self.tasks.len() <= 1 {
            self.collapsed = false;
            self.user_toggled_collapse = false;
            self.scroll_offset = 0.0;
        }
        cleared_count
    }

    /// 当前仍在活跃执行（排队或运行中）的任务数。
    #[must_use]
    pub fn active_count(&self) -> usize {
        self.tasks.iter().filter(|t| t.status.is_active()).count()
    }

    /// 计算全部活跃任务的同源聚合进度（供折叠胶囊与宿主系统任务栏共享）。
    #[must_use]
    pub fn aggregate_progress(&self) -> Option<TaskProgress> {
        let mut active_any = false;
        let mut det_sum = 0.0_f32;
        let mut det_count = 0_u32;
        for task in &self.tasks {
            if !task.status.is_active() {
                continue;
            }
            active_any = true;
            if let TaskProgress::Determinate(v) = task.progress_mode {
                det_sum += v.clamp(0.0, 1.0);
                det_count += 1;
            }
        }
        if !active_any {
            return None;
        }
        if det_count == 0 {
            Some(TaskProgress::Indeterminate)
        } else {
            Some(TaskProgress::Determinate(
                (det_sum / det_count as f32).clamp(0.0, 1.0),
            ))
        }
    }

    /// 折叠胶囊单行摘要文案。
    #[must_use]
    pub fn summary_text(&self) -> String {
        let active = self.active_count();
        let warnings = self
            .tasks
            .iter()
            .filter(|t| t.status == TaskStatus::Warning)
            .count();
        if self.tasks.is_empty() {
            "No active tasks".to_owned()
        } else if active == 0 && warnings > 0 {
            if warnings == 1 {
                "1 task finished with warning".to_owned()
            } else {
                format!("{warnings} tasks finished with warnings")
            }
        } else if active == 0 {
            format!("{} tasks finished", self.tasks.len())
        } else if active == 1 {
            "1 task running".to_owned()
        } else {
            format!("{active} tasks running")
        }
    }

    /// 基于当前队列与折叠态构造用于发射的 [`TaskHudDesc`]。
    #[must_use]
    pub fn to_desc(&self, rect: Rect) -> TaskHudDesc {
        let visible_tasks = if self.collapsed {
            self.tasks.iter().take(1).cloned().collect()
        } else {
            self.tasks.clone()
        };
        TaskHudDesc {
            rect,
            tasks: visible_tasks,
            collapsed: self.collapsed,
            summary_text: self.summary_text(),
            z: unbound_abi::LayerTier::GLOBAL_ISLAND_BASE,
            placement: self.placement.clone(),
            scroll_offset: self.scroll_offset,
            aggregate_progress: self.aggregate_progress(),
            total_task_count: self.tasks.len(),
            active_task_count: self.active_count(),
            hidden: self.hidden,
        }
    }

    /// 面向整窗逻辑视口构造右下角悬浮定位的 [`TaskHudDesc`]。
    #[must_use]
    pub fn to_overlay_desc(&self, viewport: Rect) -> TaskHudDesc {
        let mut desc = self.to_desc(Rect::ZERO);
        desc.rect = desc.resolved_floating_rect(viewport);
        desc
    }
}

/// 后台任务 HUD 描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct TaskHudDesc {
    /// 浮卡矩形（若宽或高为 `0`，由 [`Self::resolved_floating_rect`] 基于视口右下角自动求解）。
    pub rect: Rect,
    /// 当前可见任务列表。
    pub tasks: Vec<TaskActivityItem>,
    /// 是否处于单行摘要胶囊折叠态。
    pub collapsed: bool,
    /// 折叠态单行摘要与无障碍状态值。
    pub summary_text: String,
    /// 绘制深度（默认对齐 [`unbound_abi::LayerTier::GLOBAL_ISLAND_BASE`]）。
    pub z: u16,
    /// 右下角悬浮定位与避让配置。
    pub placement: TaskHudPlacement,
    /// 展开态列表内部滚动偏移（dp）。
    pub scroll_offset: f32,
    /// 聚合活跃任务进度。
    pub aggregate_progress: Option<TaskProgress>,
    /// 队列总任务数（含折叠隐藏项）。
    pub total_task_count: usize,
    /// 队列活跃任务数。
    pub active_task_count: usize,
    /// 用户是否已手动关闭/隐藏浮卡。
    pub hidden: bool,
}

impl TaskHudDesc {
    /// 构造默认展开的 [`TaskHudDesc`]。
    #[must_use]
    pub fn new(rect: Rect, tasks: Vec<TaskActivityItem>) -> Self {
        let active = tasks.iter().filter(|t| t.status.is_active()).count();
        let summary_text = if tasks.is_empty() {
            "No active tasks".to_owned()
        } else {
            format!("{active} tasks running")
        };
        let total_task_count = tasks.len();
        Self {
            rect,
            tasks,
            collapsed: false,
            summary_text,
            z: unbound_abi::LayerTier::GLOBAL_ISLAND_BASE,
            placement: TaskHudPlacement::default(),
            scroll_offset: 0.0,
            aggregate_progress: None,
            total_task_count,
            active_task_count: active,
            hidden: false,
        }
    }

    /// 设置用户手动隐藏态。
    #[must_use]
    pub const fn with_hidden(mut self, hidden: bool) -> Self {
        self.hidden = hidden;
        self
    }

    /// 设置折叠态。
    #[must_use]
    pub const fn with_collapsed(mut self, collapsed: bool) -> Self {
        self.collapsed = collapsed;
        self
    }

    /// 设置悬浮定位与避让配置。
    #[must_use]
    pub fn with_placement(mut self, placement: TaskHudPlacement) -> Self {
        self.placement = placement;
        self
    }

    /// 生成后台任务 HUD 展开态任务列表的声明式 FLIP 布局过渡快照。
    ///
    /// 遵循浮层首帧/关闭抑制契约：
    /// - 折叠态或任务队列为空时返回 `None`，促使运行时即时清空作用域与退场 Ghost，
    ///   从而保证下次展开首帧从干净基线 0ms 静默建帧；
    /// - 展开态使用 `TaskActivityItem::id` 派生稳定业务键，并绑定真实列表视口裁切区与 `scroll_offset`。
    #[must_use]
    pub fn layout_transition_snapshot(
        &self,
    ) -> Option<crate::layout_transition::WidgetLayoutTransitionSnapshot> {
        if self.collapsed
            || self.tasks.is_empty()
            || self.rect.width() <= 0.0
            || self.rect.height() <= 0.0
        {
            return None;
        }
        let list_viewport = TaskHudMetrics::list_viewport_rect(self.rect, self);
        if list_viewport.width() <= 0.0 || list_viewport.height() <= 0.0 {
            return None;
        }
        let scroll_y = self.scroll_offset.max(0.0);
        let scroll_offset = unbound_math::Vec2::new(0.0, scroll_y);
        let mut items = Vec::with_capacity(self.tasks.len());
        for (idx, task) in self.tasks.iter().enumerate() {
            let row_r = TaskHudMetrics::task_row_rect(self.rect, self, idx);
            let visible =
                row_r.max().y > list_viewport.origin.y && row_r.origin.y < list_viewport.max().y;
            let local_rect = crate::layout_transition::to_container_local_rect(
                row_r,
                list_viewport.origin,
                scroll_offset,
            );
            let key = crate::layout_transition::stable_layout_item_key_u64("task_hud", task.id);
            items.push(unbound_anim::LayoutItemSnapshot::new(
                key, local_rect, visible,
            ));
        }
        Some(crate::layout_transition::WidgetLayoutTransitionSnapshot {
            viewport_rect: list_viewport,
            scroll_offset,
            axis: unbound_anim::LayoutTransitionAxis::Vertical,
            items,
            suppression: crate::layout_transition::ReorderSuppressionSignal::none(),
        })
    }

    /// 基于当前视口求解右下角紧凑悬浮浮卡矩形。
    #[must_use]
    pub fn resolved_floating_rect(&self, viewport: Rect) -> Rect {
        let desired_h = TaskHudMetrics::desired_height(self);
        if desired_h <= 0.0 {
            return Rect::ZERO;
        }
        self.placement.resolve_rect(viewport, desired_h)
    }

    /// 构造参与分层避让求解（[`AvoidanceLayerId::CHROME`]）的避让描述符。
    #[must_use]
    pub fn avoidance_item(&self, node: u64, viewport: Rect, priority: i32) -> AvoidanceItem {
        AvoidanceItem::movable(
            node,
            AvoidanceLayerId::CHROME,
            priority,
            self.resolved_floating_rect(viewport),
        )
    }

    /// 结合视口级分层避让求解器与额外排除矩形求解最终悬浮矩形。
    #[must_use]
    pub fn resolved_floating_rect_avoiding(
        &self,
        node: u64,
        viewport: Rect,
        exclusions: &[Rect],
    ) -> Rect {
        let desired = self.resolved_floating_rect(viewport);
        if desired.width() <= 0.0 || desired.height() <= 0.0 || exclusions.is_empty() {
            return desired;
        }
        let inset = self.placement.inset.max(0.0);
        let config = AvoidanceLayoutConfig::new(viewport)
            .with_safe_insets(inset, inset, inset, inset)
            .with_exclusion_rects(exclusions.iter().copied());
        let item = AvoidanceItem::movable(node, AvoidanceLayerId::CHROME, 0, desired);
        let solution = LayeredAvoidanceSolver::solve(&config, &[item]);
        solution.rect_of(node).unwrap_or(desired)
    }
}

/// `TaskHud` 内部可交互图标按钮子目标（用于独立追踪悬停与按下态，避免整卡悬停串扰）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TaskHudHitTarget {
    /// 顶部展开/折叠切换按钮。
    Toggle,
    /// 顶部一键清除终态任务按钮。
    Clear,
    /// 顶部显式隐藏浮卡按钮。
    Hide,
    /// 指定任务行尾动作按钮（取消、重试或关闭）。
    RowAction(TaskId),
}

impl TaskHudHitTarget {
    #[must_use]
    const fn eq_const(self, other: Self) -> bool {
        match (self, other) {
            (Self::Toggle, Self::Toggle)
            | (Self::Clear, Self::Clear)
            | (Self::Hide, Self::Hide) => true,
            (Self::RowAction(a), Self::RowAction(b)) => a == b,
            _ => false,
        }
    }
}

/// `TaskHud` 卡片与内部图标子按钮的独立交互态集合。
///
/// 避免将卡片本体的悬停或按下态串扰至折叠、清理或行尾取消/关闭按钮。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskHudControlStates {
    /// 卡片本体交互态（决定禁用态与焦点环）。
    pub card: ControlState,
    /// 当前悬停的子图标按钮目标（如有）。
    pub hovered_target: Option<TaskHudHitTarget>,
    /// 当前按下的子图标按钮目标（如有）。
    pub pressed_target: Option<TaskHudHitTarget>,
}

impl TaskHudControlStates {
    /// 仅设置卡片本体交互态，各子图标按钮保持空闲态（仅继承禁用位，不继承悬停/按下态）。
    #[must_use]
    pub const fn card_only(card: ControlState) -> Self {
        Self {
            card,
            hovered_target: None,
            pressed_target: None,
        }
    }

    /// 指定当前悬停的子图标按钮目标。
    #[must_use]
    pub const fn with_hovered_target(mut self, target: Option<TaskHudHitTarget>) -> Self {
        self.hovered_target = target;
        self
    }

    /// 指定当前按下的子图标按钮目标。
    #[must_use]
    pub const fn with_pressed_target(mut self, target: Option<TaskHudHitTarget>) -> Self {
        self.pressed_target = target;
        self
    }

    /// 解析指定子图标按钮对应的独立交互态。
    #[must_use]
    pub const fn button_state(&self, target: TaskHudHitTarget) -> ControlState {
        let phase = if self.card.disabled {
            crate::PointerPhase::Idle
        } else if matches!(self.pressed_target, Some(t) if t.eq_const(target)) {
            crate::PointerPhase::Pressed
        } else if matches!(self.hovered_target, Some(t) if t.eq_const(target)) {
            crate::PointerPhase::Hovered
        } else {
            crate::PointerPhase::Idle
        };
        ControlState {
            phase,
            focused: false,
            focus_visible: false,
            disabled: self.card.disabled,
            selected: false,
        }
    }
}

impl From<ControlState> for TaskHudControlStates {
    fn from(card: ControlState) -> Self {
        Self::card_only(card)
    }
}

/// `TaskHudDesc` 通过 `UiWidget` 挂载时的持久交互态（按子图标按钮独立追踪悬停/按下态）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskHudWidgetState {
    /// 当前悬停的子图标按钮目标（如有）。
    pub hovered_target: Option<TaskHudHitTarget>,
    /// 当前按下的子图标按钮目标（如有）。
    pub pressed_target: Option<TaskHudHitTarget>,
}

impl TaskHudWidgetState {
    /// 构造默认空闲态。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            hovered_target: None,
            pressed_target: None,
        }
    }

    /// 由当前子按钮悬停/按下态构造 [`TaskHudControlStates`]，避免整卡悬停串扰子按钮。
    #[must_use]
    pub const fn control_states(&self, card: ControlState) -> TaskHudControlStates {
        TaskHudControlStates {
            card,
            hovered_target: self.hovered_target,
            pressed_target: self.pressed_target,
        }
    }
}

impl TaskHudDesc {
    /// 命中检测 `pos` 落入的 `TaskHud` 内部图标按钮子目标（未命中按钮时返回 `None`）。
    #[must_use]
    pub fn hit_test_action_target(&self, pos: unbound_math::Vec2) -> Option<TaskHudHitTarget> {
        let r = self.rect;
        if !r.contains_point(pos) {
            return None;
        }
        if TaskHudMetrics::hide_button_rect(r).contains_point(pos) {
            return Some(TaskHudHitTarget::Hide);
        }
        if self.collapsed || self.total_task_count > 1 || self.tasks.len() > 1 {
            if TaskHudMetrics::toggle_button_rect(r).contains_point(pos) {
                return Some(TaskHudHitTarget::Toggle);
            }
            if self.tasks.iter().any(|t| t.status.is_terminal())
                && TaskHudMetrics::clear_button_rect(r).contains_point(pos)
            {
                return Some(TaskHudHitTarget::Clear);
            }
        }
        for (idx, task) in self.tasks.iter().enumerate() {
            let has_action = (task.status.is_active() && task.cancellable)
                || (task.status == TaskStatus::Failed && task.retryable)
                || task.status.is_terminal();
            if !has_action {
                continue;
            }
            let row_r = TaskHudMetrics::task_row_rect(r, self, idx);
            if TaskHudMetrics::row_action_button_rect(row_r).contains_point(pos) {
                return Some(TaskHudHitTarget::RowAction(task.id));
            }
        }
        None
    }
}

/// 计算 Fluent 2 Subtle 图标按钮底板与前景令牌（空闲与禁用态透明底，仅悬停或按下时浮现底板）。
#[must_use]
const fn subtle_action_button_visual(btn: ControlState) -> (Token, Token) {
    if btn.disabled {
        return (Token::NONE, Token::TEXT_DISABLED);
    }
    match btn.phase {
        crate::PointerPhase::Pressed => (Token::PRESSED, Token::TEXT_PRIMARY),
        crate::PointerPhase::Hovered => (Token::CONTROL_HOVER, Token::TEXT_PRIMARY),
        crate::PointerPhase::Idle => (Token::NONE, Token::TEXT_SECONDARY),
    }
}

/// 发射后台任务 HUD（外框交由 `SurfaceChrome::overlay` 统一解析，有效动作按钮发射对应 Fluent 图标，字形绑定内容安全区硬件裁剪）。
///
/// 卡片悬停态不会串扰内部图标按钮；可传入 `ControlState`（各子按钮保持空闲态）或 [`TaskHudControlStates`] 驱动单个子按钮的悬停/按下态。
#[must_use]
pub fn emit_task_hud(
    node: u64,
    desc: &TaskHudDesc,
    controls: impl Into<TaskHudControlStates>,
    glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let controls = controls.into();
    enum RowAction {
        Cancel,
        Retry,
        Dismiss,
    }

    let control = controls.card;
    let mut primitives = Vec::with_capacity(desc.tasks.len() * 3 + 2 + glyphs.len());
    let mut payloads = Vec::with_capacity(glyphs.len());
    let mut icons = Vec::with_capacity(desc.tasks.len() + 2);
    let mut sub_hits = smallvec::SmallVec::new();
    let r = desc.rect;
    let z = desc.z;

    // 浮层底板、1px 微描边与 Island(20dp) 海拔阴影统一交由 `SurfaceChrome::overlay` 解析。
    let chrome = SurfaceChrome::overlay(r, z)
        .with_node(node)
        .with_radius(8.0)
        .with_elevation(OverlayElevationTier::Island)
        .with_border_width(1.0);

    // 只要存在任务（含单任务展开态），右上角始终发射可点击的关闭/隐藏按钮（FluentIcon::Close）。
    if !desc.tasks.is_empty() || desc.total_task_count > 0 {
        let hide_r = TaskHudMetrics::hide_button_rect(r);
        let (hide_fill, hide_icon_color) =
            subtle_action_button_visual(controls.button_state(TaskHudHitTarget::Hide));
        primitives.push(surface(hide_r, 4.0, hide_fill, z + 2));
        icons.push(IconDrawCommand::centered(
            IconSource::fluent(FluentIcon::Close),
            hide_r,
            TASK_HUD_ACTION_ICON_SIZE,
            IconRenderOptions::new(hide_icon_color)
                .with_disabled(control.disabled)
                .with_z(z + 3),
        ));
        if !control.disabled {
            sub_hits.push(
                HitRegion::new(task_hud_hide_key(node), LAYER, u32::from(z) + 5, hide_r)
                    .with_cursor(CursorKind::Pointer),
            );
        }
    }

    if desc.collapsed || desc.total_task_count > 1 || desc.tasks.len() > 1 {
        let toggle_r = TaskHudMetrics::toggle_button_rect(r);
        let toggle_icon = if desc.collapsed {
            FluentIcon::ChevronUp
        } else {
            FluentIcon::ChevronDown
        };
        let (toggle_fill, toggle_icon_color) =
            subtle_action_button_visual(controls.button_state(TaskHudHitTarget::Toggle));
        primitives.push(surface(toggle_r, 4.0, toggle_fill, z + 2));
        icons.push(IconDrawCommand::centered(
            IconSource::fluent(toggle_icon),
            toggle_r,
            TASK_HUD_ACTION_ICON_SIZE,
            IconRenderOptions::new(toggle_icon_color)
                .with_disabled(control.disabled)
                .with_z(z + 3),
        ));
        if !control.disabled {
            sub_hits.push(
                HitRegion::new(task_hud_toggle_key(node), LAYER, u32::from(z) + 5, toggle_r)
                    .with_cursor(CursorKind::Pointer),
            );
        }
        if desc.tasks.iter().any(|t| t.status.is_terminal()) {
            let clear_r = TaskHudMetrics::clear_button_rect(r);
            let (clear_fill, clear_icon_color) =
                subtle_action_button_visual(controls.button_state(TaskHudHitTarget::Clear));
            primitives.push(surface(clear_r, 4.0, clear_fill, z + 2));
            icons.push(IconDrawCommand::centered(
                IconSource::fluent(FluentIcon::Delete),
                clear_r,
                TASK_HUD_ACTION_ICON_SIZE,
                IconRenderOptions::new(clear_icon_color)
                    .with_disabled(control.disabled)
                    .with_z(z + 3),
            ));
            if !control.disabled {
                sub_hits.push(
                    HitRegion::new(task_hud_clear_key(node), LAYER, u32::from(z) + 5, clear_r)
                        .with_cursor(CursorKind::Pointer),
                );
            }
        }
    }

    for (idx, task) in desc.tasks.iter().enumerate() {
        let row_r = TaskHudMetrics::task_row_rect(r, desc, idx);
        let track_r = TaskHudMetrics::progress_track_rect(row_r);
        // 进度条按 WinUI ProgressBar 规格：3px 高、1.5px 圆角。
        primitives.push(surface(track_r, 1.5, Token::CONTROL_TRACK, z + 1));

        let fraction = if desc.collapsed {
            desc.aggregate_progress
                .and_then(TaskProgress::fraction)
                .unwrap_or(task.progress.clamp(0.0, 1.0))
        } else {
            task.progress.clamp(0.0, 1.0)
        };
        let fill_r = Rect::new(
            track_r.origin.x,
            track_r.origin.y,
            track_r.size.x * fraction,
            track_r.size.y,
        );
        let fill_tok = match task.status {
            TaskStatus::Queued | TaskStatus::Running => Token::PRIMARY,
            TaskStatus::Warning => Token::WARNING,
            TaskStatus::Completed => Token::SUCCESS,
            TaskStatus::Failed => Token::ERROR,
            TaskStatus::Cancelled => Token::TEXT_DISABLED,
        };
        primitives.push(surface(fill_r, 1.5, fill_tok, z + 2));

        let row_action = if task.status.is_active() && task.cancellable {
            Some(RowAction::Cancel)
        } else if task.status == TaskStatus::Failed && task.retryable {
            Some(RowAction::Retry)
        } else if task.status.is_terminal() {
            Some(RowAction::Dismiss)
        } else {
            None
        };

        if let Some(action) = row_action {
            let btn_r = TaskHudMetrics::row_action_button_rect(row_r);
            let (btn_fill, btn_icon_color) = subtle_action_button_visual(
                controls.button_state(TaskHudHitTarget::RowAction(task.id)),
            );
            primitives.push(surface(btn_r, 4.0, btn_fill, z + 2));
            let action_icon = match action {
                RowAction::Cancel => FluentIcon::Stop,
                RowAction::Dismiss => FluentIcon::Close,
                RowAction::Retry => FluentIcon::Refresh,
            };
            icons.push(IconDrawCommand::centered(
                IconSource::fluent(action_icon),
                btn_r,
                TASK_HUD_ACTION_ICON_SIZE,
                IconRenderOptions::new(btn_icon_color)
                    .with_disabled(control.disabled)
                    .with_z(z + 3),
            ));
            if !control.disabled {
                let hit_key = match action {
                    RowAction::Cancel => task_hud_cancel_key(node, task.id),
                    RowAction::Retry => task_hud_retry_key(node, task.id),
                    RowAction::Dismiss => task_hud_dismiss_key(node, task.id),
                };
                sub_hits.push(
                    HitRegion::new(hit_key, LAYER, u32::from(z) + 6, btn_r)
                        .with_cursor(CursorKind::Pointer),
                );
            }
        }

        if !control.disabled && task.target_route.is_some() {
            let body_r = Rect::new(
                row_r.origin.x,
                row_r.origin.y,
                (row_r.size.x - TaskHudMetrics::ACTION_BTN_SIZE - 4.0).max(20.0),
                row_r.size.y,
            );
            sub_hits.push(
                HitRegion::new(
                    task_hud_open_key(node, task.id),
                    LAYER,
                    u32::from(z) + 4,
                    body_r,
                )
                .with_cursor(CursorKind::Pointer),
            );
        }
    }

    let clip_left = (r.origin.x + 4.0).min(r.max().x);
    let clip_right = (r.max().x - 4.0).max(clip_left);
    let clip_top = (r.origin.y + 4.0).min(r.max().y);
    let clip_bottom = (r.max().y - 4.0).max(clip_top);
    let clips = vec![GpuClipNode::from_aabb([
        clip_left,
        clip_top,
        clip_right,
        clip_bottom,
    ])];

    let glyph_start = primitives.len();
    emit_glyphs(
        glyphs,
        Token::HUD_TEXT,
        z + 3,
        &mut primitives,
        &mut payloads,
    );
    for prim in &mut primitives[glyph_start..] {
        prim.clip_idx = TASK_HUD_CONTENT_CLIP_IDX;
    }

    let focus_visual = (control.focus_visible && !control.disabled)
        .then(|| crate::FocusVisualSpec::standard(r, 8.0));

    WidgetOutput {
        primitives,
        payloads,
        clips,
        icons,
        hit: (!control.disabled)
            .then(|| HitRegion::new(node, LAYER, u32::from(z), r).with_cursor(CursorKind::Pointer)),
        sub_hits,
        a11y: Some({
            let mut node = A11yNode::new(Role::Status, "Active Tasks", r)
                .with_value(desc.summary_text.clone())
                .with_live(Live::Polite)
                .expanded(!desc.collapsed)
                .disabled(control.disabled);
            node.actions.insert(A11yAction::Expand);
            node.actions.insert(A11yAction::Collapse);
            node
        }),
        focusable: !control.disabled,
        focus_visual,
        ..Default::default()
    }
    .with_surface(chrome)
}

/// 将 `TaskHud` 挂载为独立 [`OverlaySurface`]（`OverlayKind::WindowOverlay` / `LayerTier::GlobalIsland`），
/// 零流式占位，外部区域完全透传指针与滚轮事件；零任务时返回空输出自动隐藏。
#[must_use]
pub fn emit_task_hud_overlay(
    node: u64,
    viewport: Rect,
    desc: &TaskHudDesc,
    control: ControlState,
    glyphs: &[GlyphQuad],
) -> WidgetOutput {
    build_task_hud_overlay_avoiding(node, viewport, desc, control, glyphs, &[])
}

/// 将 `TaskHud` 挂载为独立 [`OverlaySurface`] 并接入视口级分层避让求解（避开给定排除矩形）。
#[must_use]
pub fn build_task_hud_overlay_avoiding(
    node: u64,
    viewport: Rect,
    desc: &TaskHudDesc,
    control: ControlState,
    glyphs: &[GlyphQuad],
    exclusions: &[Rect],
) -> WidgetOutput {
    if desc.hidden || (desc.tasks.is_empty() && desc.total_task_count == 0) {
        return WidgetOutput::default();
    }
    let base_rect = desc.resolved_floating_rect(viewport);
    let floating_rect = desc.resolved_floating_rect_avoiding(node, viewport, exclusions);
    if floating_rect.width() <= 0.0 || floating_rect.height() <= 0.0 {
        return WidgetOutput::default();
    }
    let delta = floating_rect.origin - base_rect.origin;
    let shifted_glyphs: Vec<GlyphQuad> = if delta.x == 0.0 && delta.y == 0.0 {
        glyphs.to_vec()
    } else {
        glyphs
            .iter()
            .copied()
            .map(|mut q| {
                q.rect.origin += delta;
                q
            })
            .collect()
    };
    let mut positioned = desc.clone();
    positioned.rect = floating_rect;
    positioned.z = 0;
    let mut inner = emit_task_hud(node, &positioned, control, &shifted_glyphs);
    let chrome = inner.surfaces.pop();
    let mut surface = OverlaySurface::from_widget_output(
        node,
        crate::overlay::OverlayKind::WindowOverlay,
        floating_rect,
        inner,
    );
    if let Some(chrome) = chrome {
        for prim in &mut surface.primitives {
            let shifted = prim.depth_u16().saturating_add(1);
            prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(shifted, prim.opacity());
        }
        for cmd in &mut surface.icons {
            cmd.options.z = cmd.options.z.saturating_add(1);
        }
        surface = surface.with_surface_chrome(chrome.with_node(node));
    }
    let mut out = WidgetOutput::default();
    out.overlays.push(surface);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_headless::{FrameBuilder, Harness, NodeKind};

    #[test]
    fn task_hud_state_queue_lifecycle_cancel_and_collapse() {
        let mut st = TaskHudState::new();
        assert_eq!(st.active_count(), 0);
        assert!(!st.is_visible());
        assert_eq!(st.summary_text(), "No active tasks");

        // 并发写入多个任务并推进进度（多任务默认自动折叠为摘要胶囊）。
        st.upsert_task(TaskActivityItem::new(1, "Capture Frame", 0.25));
        assert!(!st.collapsed);
        st.upsert_task(TaskActivityItem::new(2, "Build Shaders", 0.50));
        assert!(st.collapsed);
        st.upsert_task(TaskActivityItem::new(3, "Export Trace", 0.10).with_cancellable(false));
        assert_eq!(st.active_count(), 3);
        assert_eq!(st.summary_text(), "3 tasks running");

        assert!(st.update_progress(1, 1.0));
        assert_eq!(st.tasks[0].status, TaskStatus::Completed);
        assert_eq!(st.active_count(), 2);

        // 不可取消的任务拒绝取消。
        let mut cancelled_ids = Vec::new();
        assert!(!st.request_cancel(3, |id| cancelled_ids.push(id)));
        assert!(cancelled_ids.is_empty());

        // 可取消的任务触发取消回调并记录请求。
        assert!(st.request_cancel(2, |id| cancelled_ids.push(id)));
        assert_eq!(cancelled_ids, vec![2]);
        assert_eq!(st.take_cancel_requests(), vec![2]);

        // 标记任务 3 失败后清除所有终态任务。
        assert!(st.mark_failed(3, "Disk full"));
        assert_eq!(st.active_count(), 0);
        assert_eq!(st.clear_completed(), 3);
        assert!(st.tasks.is_empty());

        // 折叠态手动切换。
        st.upsert_task(TaskActivityItem::new(4, "Upload", 0.4));
        st.upsert_task(TaskActivityItem::new(5, "Index", 0.6));
        assert!(st.collapsed);
        assert!(!st.toggle_collapsed());
        assert!(st.toggle_collapsed());
        let collapsed_desc = st.to_desc(Rect::new(20.0, 20.0, 340.0, 44.0));
        assert!(collapsed_desc.collapsed);
        assert_eq!(collapsed_desc.tasks.len(), 1);
    }

    #[test]
    fn task_hud_empty_queue_and_headless_geometry() {
        let rect = Rect::new(20.0, 20.0, 340.0, 56.0);
        let st = TaskHudState::new();
        let desc = st.to_desc(rect);
        let out = emit_task_hud(1, &desc, ControlState::default(), &[]);
        assert!(out.primitives.is_empty());
        assert_eq!(out.surfaces.len(), 1);

        // 零任务浮层输出应完全隐藏。
        let overlay_out = emit_task_hud_overlay(
            1,
            Rect::new(0.0, 0.0, 1280.0, 720.0),
            &desc,
            ControlState::default(),
            &[],
        );
        assert!(overlay_out.overlays.is_empty());

        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let mut frame = FrameBuilder::new(viewport);
        frame.open(NodeKind::Container, viewport, "Root");
        frame.open(
            NodeKind::Interactive {
                min_size: NodeKind::DEFAULT_MIN_SIZE,
                occluded: false,
            },
            rect,
            "TaskHud",
        );
        frame.close();
        frame.close();
        assert!(Harness::assert_clean(&frame.build()).is_clean());
    }

    #[test]
    fn task_hud_warning_status_renders_warning_token_and_summary() {
        let mut st = TaskHudState::new();
        st.upsert_task(TaskActivityItem::new(7, "Verify Assets", 0.75));
        assert!(st.mark_warning(7, "2 optional files skipped"));
        assert_eq!(st.tasks[0].status, TaskStatus::Warning);
        assert!(st.tasks[0].status.is_terminal());
        assert_eq!(st.tasks[0].status.label(), "Warning");
        assert_eq!(st.summary_text(), "1 task finished with warning");

        let desc = st.to_desc(Rect::new(20.0, 20.0, 340.0, 80.0));
        let out = emit_task_hud(9, &desc, ControlState::default(), &[]);
        // 1 个 SurfaceChrome::overlay 外框 + 常驻隐藏按钮(1) + 1 个任务项的 3 个图元（轨道、告警填充、操作按钮）。
        assert_eq!(out.surfaces.len(), 1);
        assert_eq!(out.primitives.len(), 4);
        assert_eq!(
            out.primitives[2].fill_token_or_uv,
            u32::from(Token::WARNING.raw())
        );
    }

    #[test]
    fn task_hud_dedup_key_reject_and_replace_prevents_zombies() {
        let mut st = TaskHudState::new();
        let (o1, h1) = st.upsert_task_with_policy(
            TaskActivityItem::new(10, "Download v1.2", 0.2).with_dedup_key("app.update"),
            TaskDedupPolicy::RejectIfActive,
        );
        assert_eq!(o1, UpsertOutcome::Inserted(10));
        assert_eq!(h1, TaskHudDirtyHint::LayoutAndPaint);

        // RejectIfActive 幂等拒绝重复活跃任务。
        let (o2, h2) = st.upsert_task_with_policy(
            TaskActivityItem::new(11, "Download v1.2 dup", 0.0).with_dedup_key("app.update"),
            TaskDedupPolicy::RejectIfActive,
        );
        assert_eq!(o2, UpsertOutcome::RejectedExisting(10));
        assert_eq!(h2, TaskHudDirtyHint::None);
        assert_eq!(st.tasks.len(), 1);

        // ReplaceActive 原子替代并终结旧任务，不留僵尸双任务。
        let (o3, h3) = st.upsert_task_with_policy(
            TaskActivityItem::new(12, "Download v1.3", 0.1).with_dedup_key("app.update"),
            TaskDedupPolicy::ReplaceActive,
        );
        assert_eq!(
            o3,
            UpsertOutcome::Replaced {
                new_id: 12,
                cancelled_old_id: 10
            }
        );
        assert_eq!(h3, TaskHudDirtyHint::LayoutAndPaint);
        assert_eq!(st.tasks.len(), 1);
        assert_eq!(st.tasks[0].id, 12);
        assert_eq!(st.take_cancel_requests(), vec![10]);
    }

    #[test]
    fn task_hud_placement_bottom_right_avoid_rects_and_hover_auto_dismiss() {
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let mut st = TaskHudState::new();
        st.placement.bottom_offset = 28.0;
        st.placement
            .avoid_rects
            .push(Rect::new(900.0, 620.0, 380.0, 100.0));
        st.upsert_task(
            TaskActivityItem::new(1, "Sync Assets", 0.5)
                .with_target_route("settings.updates")
                .with_retryable(true),
        );

        let desc = st.to_overlay_desc(viewport);
        assert!(desc.rect.width() >= TaskHudPlacement::MIN_WIDTH);
        assert!(desc.rect.width() <= TaskHudPlacement::MAX_WIDTH);
        assert!((desc.rect.max().x - (1280.0 - 16.0)).abs() < 1e-3);
        // 角落悬浮任务 HUD 位于独立 GlobalIsland 层级，不再受下方页面按钮 avoid_rects 挤压上移。
        assert!(desc.rect.max().y <= viewport.max().y - 16.0 + 1e-3);

        // 浮层挂载于 WindowOverlay。
        let overlay_out = emit_task_hud_overlay(77, viewport, &desc, ControlState::default(), &[]);
        assert_eq!(overlay_out.overlays.len(), 1);
        assert_eq!(
            overlay_out.overlays[0].kind,
            crate::overlay::OverlayKind::WindowOverlay
        );

        // 子热区解码：取消与跳转。
        assert_eq!(
            decode_task_hud_hit(77, task_hud_cancel_key(77, 1), &st.tasks),
            Some(TaskHudEvent::CancelRequested(1))
        );
        assert_eq!(
            decode_task_hud_hit(77, task_hud_open_key(77, 1), &st.tasks),
            Some(TaskHudEvent::OpenTarget {
                id: 1,
                target: "settings.updates".to_owned()
            })
        );

        // 精细进度更新返回 PaintOnly，达 1.0 跃迁 Completed 返回 LayoutAndPaint。
        let hint_mid = st.update_progress_detailed(
            1,
            TaskProgress::from_fraction(0.75),
            Some("Downloading".to_owned()),
            Some(TaskTransferStats {
                transferred_bytes: 3_000_000,
                total_bytes: Some(4_000_000),
                bytes_per_sec: 1_000_000,
            }),
        );
        assert_eq!(hint_mid, TaskHudDirtyHint::PaintOnly);
        assert_eq!(
            st.aggregate_progress(),
            Some(TaskProgress::Determinate(0.75))
        );

        let hint_done =
            st.update_progress_detailed(1, TaskProgress::from_fraction(1.0), None, None);
        assert_eq!(hint_done, TaskHudDirtyHint::LayoutAndPaint);

        // 悬停期间冻结自动收起倒计时，离开后到时自动收起。
        st.set_hovered(true);
        assert_eq!(st.tick_auto_dismiss(5_000), TaskHudDirtyHint::None);
        assert_eq!(st.tasks.len(), 1);
        st.set_hovered(false);
        assert_eq!(
            st.tick_auto_dismiss(4_000),
            TaskHudDirtyHint::LayoutAndPaint
        );
        assert!(st.tasks.is_empty());
    }

    #[test]
    fn task_hud_overlay_uses_surface_chrome_and_responds_to_surface_style_and_avoidance() {
        use crate::SceneCollector;
        use crate::surface_chrome::{SurfaceContext, SurfaceRole, SurfaceStyle};
        use unbound_theme::ThemeKind;

        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let mut st = TaskHudState::new();
        st.upsert_task(TaskActivityItem::new(1, "Sync Assets", 0.5));
        let desc = st.to_overlay_desc(viewport);

        let overlay_out = emit_task_hud_overlay(77, viewport, &desc, ControlState::default(), &[]);
        assert_eq!(overlay_out.overlays.len(), 1);
        let ov = &overlay_out.overlays[0];
        let chrome = ov
            .surface_chrome
            .expect("TaskHud overlay must carry SurfaceChrome::overlay");
        assert_eq!(chrome.role, SurfaceRole::Overlay);
        assert!(ov.backdrop.is_none(), "no standalone BackdropRequest");

        // 四种 SurfaceStyle 与高对比/无透明降级一致响应。
        let mut acrylic = SceneCollector::default();
        acrylic.set_surface_context(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: true,
            supports_backdrop: true,
            ..SurfaceContext::default()
        });
        acrylic.push(
            77,
            emit_task_hud_overlay(77, viewport, &desc, ControlState::default(), &[]),
        );
        assert_eq!(acrylic.backdrops.len(), 1);
        assert!(acrylic.primitives[0].opacity() < 1.0);

        let mut flat = SceneCollector::default();
        flat.set_surface_context(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Flat,
            system_transparency_enabled: true,
            ..SurfaceContext::default()
        });
        flat.push(
            77,
            emit_task_hud_overlay(77, viewport, &desc, ControlState::default(), &[]),
        );
        assert!(flat.backdrops.is_empty());
        assert_eq!(flat.primitives[0].opacity(), 1.0);
        assert_eq!(flat.primitives[0].shadow_blur, 0);

        let mut hc = SceneCollector::default();
        hc.set_surface_context(SurfaceContext {
            theme: ThemeKind::HighContrast,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: true,
            ..SurfaceContext::default()
        });
        hc.push(
            77,
            emit_task_hud_overlay(77, viewport, &desc, ControlState::default(), &[]),
        );
        assert!(hc.backdrops.is_empty());
        assert_eq!(hc.primitives[0].opacity(), 1.0);

        // 分层避让求解：避开右下角排除区。
        let blocker = Rect::new(900.0, 620.0, 380.0, 100.0);
        let avoided = build_task_hud_overlay_avoiding(
            77,
            viewport,
            &desc,
            ControlState::default(),
            &[],
            &[blocker],
        );
        assert_eq!(avoided.overlays.len(), 1);
        assert!(
            !avoided.overlays[0].bounds.intersects(&blocker),
            "TaskHud overlay {:?} must avoid exclusion rect {:?}",
            avoided.overlays[0].bounds,
            blocker
        );
    }

    fn dummy_glyph(rect: Rect) -> GlyphQuad {
        GlyphQuad {
            rect,
            uv: [0.0, 0.0, 1.0, 1.0],
            layer: 0,
            color: false,
            msdf: false,
            phase: 0,
        }
    }

    #[test]
    fn task_hud_row_action_icons_and_non_cancellable_omits_button() {
        let r = Rect::new(20.0, 20.0, 340.0, 80.0);

        // Completed -> Close
        let completed = TaskHudDesc::new(
            r,
            vec![TaskActivityItem::new(1, "Done", 1.0).with_status(TaskStatus::Completed, None)],
        );
        let out_completed = emit_task_hud(10, &completed, ControlState::default(), &[]);
        let row_r = TaskHudMetrics::task_row_rect(r, &completed, 0);
        let btn_r = TaskHudMetrics::row_action_button_rect(row_r);
        // 含常驻隐藏按钮(1) + 任务行(3)
        assert_eq!(out_completed.primitives.len(), 4);
        assert_eq!(out_completed.icons.len(), 2);
        assert_eq!(
            out_completed.icons[1].source,
            IconSource::fluent(FluentIcon::Close)
        );
        assert!(btn_r.contains_rect(&out_completed.icons[1].rect));

        // Failed (retryable) -> Refresh
        let failed = TaskHudDesc::new(
            r,
            vec![
                TaskActivityItem::new(2, "Sync", 0.4)
                    .with_retryable(true)
                    .with_status(TaskStatus::Failed, Some("Network error".to_owned())),
            ],
        );
        let out_failed = emit_task_hud(11, &failed, ControlState::default(), &[]);
        assert_eq!(out_failed.primitives.len(), 4);
        assert_eq!(out_failed.icons.len(), 2);
        assert_eq!(
            out_failed.icons[1].source,
            IconSource::fluent(FluentIcon::Refresh)
        );
        assert!(btn_r.contains_rect(&out_failed.icons[1].rect));

        // Running (cancellable) -> Stop（与终态 Dismiss 的 Close 语义分离）
        let running_cancel = TaskHudDesc::new(
            r,
            vec![TaskActivityItem::new(3, "Build", 0.5).with_cancellable(true)],
        );
        let out_cancel = emit_task_hud(12, &running_cancel, ControlState::default(), &[]);
        assert_eq!(out_cancel.primitives.len(), 4);
        assert_eq!(out_cancel.icons.len(), 2);
        assert_eq!(
            out_cancel.icons[1].source,
            IconSource::fluent(FluentIcon::Stop)
        );
        assert_ne!(
            out_cancel.icons[1].source,
            out_completed.icons[1].source,
            "cancel and dismiss icons must be distinct"
        );
        assert!(btn_r.contains_rect(&out_cancel.icons[1].rect));

        // Running (non-cancellable) -> 无行内动作按钮，但右上角仍保留常驻隐藏/关闭按钮
        let running_locked = TaskHudDesc::new(
            r,
            vec![TaskActivityItem::new(4, "Commit", 0.5).with_cancellable(false)],
        );
        let out_locked = emit_task_hud(13, &running_locked, ControlState::default(), &[]);
        assert_eq!(out_locked.primitives.len(), 3);
        assert_eq!(out_locked.icons.len(), 1);
        assert_eq!(
            out_locked.icons[0].source,
            IconSource::fluent(FluentIcon::Close)
        );
        assert_eq!(out_locked.sub_hits.len(), 1);
    }

    #[test]
    fn task_hud_multi_header_toggle_and_clear_emit_icons() {
        let r = Rect::new(20.0, 20.0, 340.0, 180.0);
        let hide_r = TaskHudMetrics::hide_button_rect(r);
        let toggle_r = TaskHudMetrics::toggle_button_rect(r);
        let clear_r = TaskHudMetrics::clear_button_rect(r);
        assert!(!rects_overlap(hide_r, toggle_r));
        assert!(!rects_overlap(toggle_r, clear_r));
        assert!(!rects_overlap(hide_r, clear_r));

        // 展开态多任务且含终态：hide=Close，toggle=ChevronDown，clear=Delete。
        let expanded = TaskHudDesc::new(
            r,
            vec![
                TaskActivityItem::new(1, "Upload", 0.6),
                TaskActivityItem::new(2, "Index", 1.0).with_status(TaskStatus::Completed, None),
            ],
        );
        let out_expanded = emit_task_hud(20, &expanded, ControlState::default(), &[]);
        assert!(
            out_expanded.icons.iter().any(|c| {
                c.source == IconSource::fluent(FluentIcon::Close)
                    && hide_r.contains_rect(&c.rect)
            }),
            "expanded header must emit Close inside hide_button_rect"
        );
        assert!(
            out_expanded.icons.iter().any(|c| {
                c.source == IconSource::fluent(FluentIcon::ChevronDown)
                    && toggle_r.contains_rect(&c.rect)
            }),
            "expanded header must emit ChevronDown inside toggle_button_rect"
        );
        assert!(
            out_expanded.icons.iter().any(|c| {
                c.source == IconSource::fluent(FluentIcon::Delete) && clear_r.contains_rect(&c.rect)
            }),
            "header with terminal task must emit Delete inside clear_button_rect"
        );

        // 折叠态胶囊：hide=Close，toggle=ChevronUp。
        let collapsed = TaskHudDesc::new(
            Rect::new(20.0, 20.0, 340.0, TaskHudMetrics::CAPSULE_HEIGHT),
            vec![TaskActivityItem::new(1, "Upload", 0.6)],
        )
        .with_collapsed(true);
        let out_collapsed = emit_task_hud(21, &collapsed, ControlState::default(), &[]);
        assert!(
            out_collapsed.icons.iter().any(|c| {
                c.source == IconSource::fluent(FluentIcon::Close)
                    && hide_r.contains_rect(&c.rect)
            }),
            "collapsed capsule must emit Close inside hide_button_rect"
        );
        assert!(
            out_collapsed.icons.iter().any(|c| {
                c.source == IconSource::fluent(FluentIcon::ChevronUp)
                    && toggle_r.contains_rect(&c.rect)
            }),
            "collapsed capsule must emit ChevronUp inside toggle_button_rect"
        );
    }

    #[test]
    fn task_hud_glyphs_bound_to_hardware_clip_node() {
        let r = Rect::new(20.0, 20.0, 340.0, 80.0);
        let desc = TaskHudDesc::new(r, vec![TaskActivityItem::new(1, "Very Long Task", 0.3)]);
        let raw_glyphs = [
            dummy_glyph(Rect::new(32.0, 32.0, 10.0, 12.0)),
            dummy_glyph(Rect::new(400.0, 32.0, 10.0, 12.0)),
        ];
        let out = emit_task_hud(30, &desc, ControlState::default(), &raw_glyphs);
        assert_eq!(out.clips.len(), 1);
        let [min_x, min_y, max_x, max_y] = out.clips[0].aabb_clip;
        assert!(min_x >= r.origin.x);
        assert!(min_y >= r.origin.y);
        assert!(max_x <= r.max().x);
        assert!(max_y <= r.max().y);

        let glyph_start = out.primitives.len() - raw_glyphs.len();
        assert!(
            out.primitives[glyph_start..]
                .iter()
                .all(|p| p.clip_idx == TASK_HUD_CONTENT_CLIP_IDX
                    && p.clip_idx != unbound_gpu::data::CLIP_NONE)
        );
    }

    #[test]
    fn task_hud_action_buttons_use_subtle_transparent_idle_and_independent_hover() {
        let r = Rect::new(20.0, 20.0, 340.0, 180.0);
        let desc = TaskHudDesc::new(
            r,
            vec![
                TaskActivityItem::new(1, "Migrate Data", 0.25),
                TaskActivityItem::new(2, "Index", 1.0).with_status(TaskStatus::Completed, None),
            ],
        );

        let hide_r = TaskHudMetrics::hide_button_rect(r);
        let toggle_r = TaskHudMetrics::toggle_button_rect(r);
        let clear_r = TaskHudMetrics::clear_button_rect(r);
        let row1_btn =
            TaskHudMetrics::row_action_button_rect(TaskHudMetrics::task_row_rect(r, &desc, 0));
        let row2_btn =
            TaskHudMetrics::row_action_button_rect(TaskHudMetrics::task_row_rect(r, &desc, 1));

        let find_fill = |out: &WidgetOutput, target: Rect| -> u32 {
            out.primitives
                .iter()
                .find(|p| {
                    (p.local_pos[0] - target.origin.x).abs() < 0.01
                        && (p.local_pos[1] - target.origin.y).abs() < 0.01
                        && (p.size[0] - target.size.x).abs() < 0.01
                        && (p.size[1] - target.size.y).abs() < 0.01
                })
                .expect("action button primitive must exist")
                .fill_token_or_uv
        };
        let find_icon_token = |out: &WidgetOutput, target: Rect| -> Token {
            out.icons
                .iter()
                .find(|c| target.contains_rect(&c.rect))
                .expect("action button icon must exist")
                .options
                .color
        };

        // 1. 空闲态：全部图标按钮均为透明底（Token::NONE）与次级前景色（Token::TEXT_SECONDARY）。
        let idle = emit_task_hud(40, &desc, ControlState::default(), &[]);
        for rect in [hide_r, toggle_r, clear_r, row1_btn, row2_btn] {
            assert_eq!(find_fill(&idle, rect), Token::NONE.index() as u32);
            assert_eq!(find_icon_token(&idle, rect), Token::TEXT_SECONDARY);
        }

        // 2. 卡片本体悬停（未悬停到按钮）绝不串扰至任意图标按钮。
        let card_hovered = emit_task_hud(
            40,
            &desc,
            ControlState {
                phase: crate::PointerPhase::Hovered,
                ..Default::default()
            },
            &[],
        );
        for rect in [hide_r, toggle_r, clear_r, row1_btn, row2_btn] {
            assert_eq!(find_fill(&card_hovered, rect), Token::NONE.index() as u32);
            assert_eq!(find_icon_token(&card_hovered, rect), Token::TEXT_SECONDARY);
        }

        // 3. 仅悬停行 1 关闭按钮时，只高亮行 1 按钮，其余按钮仍保持透明底与次级前景色。
        let row1_hovered = emit_task_hud(
            40,
            &desc,
            TaskHudControlStates::default()
                .with_hovered_target(Some(TaskHudHitTarget::RowAction(1))),
            &[],
        );
        assert_eq!(find_fill(&row1_hovered, row1_btn), Token::CONTROL_HOVER.index() as u32);
        assert_eq!(find_icon_token(&row1_hovered, row1_btn), Token::TEXT_PRIMARY);
        for rect in [hide_r, toggle_r, clear_r, row2_btn] {
            assert_eq!(find_fill(&row1_hovered, rect), Token::NONE.index() as u32);
            assert_eq!(find_icon_token(&row1_hovered, rect), Token::TEXT_SECONDARY);
        }

        // 4. 仅按下顶部折叠按钮时，只高亮折叠按钮为 Token::PRESSED。
        let toggle_pressed = emit_task_hud(
            40,
            &desc,
            TaskHudControlStates::default()
                .with_pressed_target(Some(TaskHudHitTarget::Toggle)),
            &[],
        );
        assert_eq!(find_fill(&toggle_pressed, toggle_r), Token::PRESSED.index() as u32);
        assert_eq!(find_icon_token(&toggle_pressed, toggle_r), Token::TEXT_PRIMARY);
        assert_eq!(find_fill(&toggle_pressed, row1_btn), Token::NONE.index() as u32);

        // 5. 禁用态：所有图标按钮保持透明底与禁用前景色（Token::TEXT_DISABLED）。
        let disabled = emit_task_hud(
            40,
            &desc,
            TaskHudControlStates::card_only(ControlState {
                disabled: true,
                ..Default::default()
            })
            .with_hovered_target(Some(TaskHudHitTarget::RowAction(1))),
            &[],
        );
        for rect in [hide_r, toggle_r, clear_r, row1_btn, row2_btn] {
            assert_eq!(find_fill(&disabled, rect), Token::NONE.index() as u32);
            assert_eq!(find_icon_token(&disabled, rect), Token::TEXT_DISABLED);
        }

        // 6. 命中检测精确区分卡片留白与各图标按钮。
        assert_eq!(
            desc.hit_test_action_target(row1_btn.center()),
            Some(TaskHudHitTarget::RowAction(1))
        );
        assert_eq!(
            desc.hit_test_action_target(hide_r.center()),
            Some(TaskHudHitTarget::Hide)
        );
        assert_eq!(
            desc.hit_test_action_target(toggle_r.center()),
            Some(TaskHudHitTarget::Toggle)
        );
        assert_eq!(
            desc.hit_test_action_target(clear_r.center()),
            Some(TaskHudHitTarget::Clear)
        );
        assert_eq!(
            desc.hit_test_action_target(unbound_math::Vec2::new(r.origin.x + 24.0, r.origin.y + 52.0)),
            None
        );
    }

    #[test]
    fn task_hud_hide_key_decodes_and_does_not_collide_with_other_keys() {
        let base = 0x1234_u64;
        let tasks = vec![
            TaskActivityItem::new(1, "Build", 0.5).with_target_route("settings.tasks"),
            TaskActivityItem::new(2, "Sync", 1.0).with_status(TaskStatus::Completed, None),
        ];
        assert_eq!(
            decode_task_hud_hit(base, task_hud_hide_key(base), &tasks),
            Some(TaskHudEvent::HideRequested)
        );
        assert_eq!(
            decode_task_hud_hit(base, task_hud_toggle_key(base), &tasks),
            Some(TaskHudEvent::ToggleCollapsed)
        );
        assert_eq!(
            decode_task_hud_hit(base, task_hud_clear_key(base), &tasks),
            Some(TaskHudEvent::ClearTerminal)
        );

        let keys = [
            task_hud_hide_key(base),
            task_hud_toggle_key(base),
            task_hud_clear_key(base),
            task_hud_cancel_key(base, 1),
            task_hud_retry_key(base, 1),
            task_hud_dismiss_key(base, 1),
            task_hud_open_key(base, 1),
        ];
        for i in 0..keys.len() {
            for j in (i + 1)..keys.len() {
                assert_ne!(keys[i], keys[j], "subhit keys at ({i}, {j}) collided");
            }
        }

        let mut st = TaskHudState::new();
        st.upsert_task(tasks[0].clone());
        assert_eq!(
            st.apply_event(&TaskHudEvent::HideRequested),
            TaskHudDirtyHint::LayoutAndPaint
        );
        assert!(st.is_hidden());
        assert!(!st.is_visible());
        assert_eq!(st.tasks.len(), 1);
        st.reopen();
        assert!(!st.is_hidden());
        assert!(st.is_visible());
    }

    #[test]
    fn task_hud_history_ring_buffer_default_limit_64_fifo_and_configure() {
        let mut st = TaskHudState::new();
        assert_eq!(st.history_limit(), DEFAULT_TASK_HISTORY_LIMIT);
        assert_eq!(DEFAULT_TASK_HISTORY_LIMIT, 64);
        assert!(st.history().is_empty());

        // 依次归档 70 条任务，默认上限 64 应按 FIFO 淘汰最旧的 1..=6。
        for id in 1..=70_u64 {
            st.upsert_task(TaskActivityItem::new(id, format!("Job {id}"), 1.0));
            assert!(st.mark_completed(id));
            assert!(st.dismiss_task(id));
        }
        assert_eq!(st.history().len(), 64);
        assert_eq!(st.history().first().map(|t| t.id), Some(7));
        assert_eq!(st.history().last().map(|t| t.id), Some(70));

        // 缩小上限至 4 应立即淘汰最旧项，仅保留 67..=70。
        st.set_history_limit(4);
        assert_eq!(st.history_limit(), 4);
        let ids: Vec<TaskId> = st.history().iter().map(|t| t.id).collect();
        assert_eq!(ids, vec![67, 68, 69, 70]);

        // clear_completed / tick_auto_dismiss / ReplaceActive 均应归档。
        st.upsert_task(TaskActivityItem::new(101, "Warn Job", 0.8));
        assert!(st.mark_warning(101, "Partial"));
        assert_eq!(st.clear_completed(), 1);
        assert_eq!(st.history().last().map(|t| t.id), Some(101));

        st.upsert_task(TaskActivityItem::new(102, "Auto Dismiss Job", 1.0));
        assert!(st.mark_completed(102));
        assert_eq!(st.tick_auto_dismiss(4_000), TaskHudDirtyHint::LayoutAndPaint);
        assert_eq!(st.history().last().map(|t| t.id), Some(102));

        let _ = st.upsert_task_with_policy(
            TaskActivityItem::new(103, "First", 0.2).with_dedup_key("sync.key"),
            TaskDedupPolicy::ReplaceActive,
        );
        let _ = st.upsert_task_with_policy(
            TaskActivityItem::new(104, "Second", 0.1).with_dedup_key("sync.key"),
            TaskDedupPolicy::ReplaceActive,
        );
        assert_eq!(st.history().last().map(|t| t.id), Some(103));
        assert_eq!(st.history().len(), 4);

        // 清空历史与上限设为 0。
        assert_eq!(st.clear_history(), 4);
        assert!(st.history().is_empty());

        st.set_history_limit(0);
        st.upsert_task(TaskActivityItem::new(200, "Disabled Archive", 1.0));
        assert!(st.dismiss_task(200));
        assert!(st.history().is_empty());
    }

    #[test]
    fn task_hud_filter_matches_active_and_history_items() {
        let mut st = TaskHudState::new();
        st.upsert_task(
            TaskActivityItem::new(1, "Queued", 0.0).with_status(TaskStatus::Queued, None),
        );
        st.upsert_task(TaskActivityItem::new(2, "Running", 0.5));
        st.upsert_task(
            TaskActivityItem::new(3, "Failed", 0.3)
                .with_retryable(true)
                .with_status(TaskStatus::Failed, Some("IO error".to_owned())),
        );
        st.upsert_task(
            TaskActivityItem::new(4, "Warning", 0.9)
                .with_status(TaskStatus::Warning, Some("Skipped 1".to_owned())),
        );

        assert_eq!(st.filtered_tasks(TaskFilter::All).len(), 4);
        let active_ids: Vec<TaskId> = st
            .filtered_tasks(TaskFilter::Active)
            .into_iter()
            .map(|t| t.id)
            .collect();
        assert_eq!(active_ids, vec![1, 2]);
        assert_eq!(st.filtered_tasks(TaskFilter::Failed).len(), 1);
        assert_eq!(st.filtered_tasks(TaskFilter::Warning).len(), 1);
        assert!(st.filtered_tasks(TaskFilter::Completed).is_empty());
        assert!(st.filtered_tasks(TaskFilter::Cancelled).is_empty());

        // 归档部分任务后验证 filtered_history。
        assert!(st.dismiss_task(3));
        assert!(st.dismiss_task(4));
        st.upsert_task(
            TaskActivityItem::new(5, "Done", 1.0).with_status(TaskStatus::Completed, None),
        );
        assert!(st.dismiss_task(5));

        assert_eq!(st.filtered_history(TaskFilter::All).len(), 3);
        assert_eq!(st.filtered_history(TaskFilter::Failed)[0].id, 3);
        assert_eq!(st.filtered_history(TaskFilter::Warning)[0].id, 4);
        assert_eq!(st.filtered_history(TaskFilter::Completed)[0].id, 5);
        assert!(st.filtered_history(TaskFilter::Active).is_empty());
    }

    #[test]
    fn task_activity_item_retryable_detail_and_badge_slots() {
        let item = TaskActivityItem::new(42, "Background Sync", 0.4)
            .with_retryable(true)
            .with_detail("Retrying chunk 3 of 8")
            .with_badge("IO");
        assert!(item.retryable);
        assert_eq!(item.detail.as_deref(), Some("Retrying chunk 3 of 8"));
        assert_eq!(item.badge.as_deref(), Some("IO"));

        let empty_slots = TaskActivityItem::new(43, "Plain", 0.2)
            .with_detail("   ")
            .with_badge("");
        assert!(!empty_slots.retryable);
        assert!(empty_slots.detail.is_none());
        assert!(empty_slots.badge.is_none());
    }

    #[test]
    fn task_action_cancel_retry_dismiss_and_clear_history() {
        let mut st = TaskHudState::new();
        st.upsert_task(TaskActivityItem::new(1, "Cancellable", 0.3));
        st.upsert_task(
            TaskActivityItem::new(2, "Failed Retryable", 0.6)
                .with_retryable(true)
                .with_status(TaskStatus::Failed, Some("Timeout".to_owned())),
        );

        // Cancel 活跃任务：状态转为 Cancelled 并写入待处理取消队列。
        assert_eq!(
            st.apply_action(TaskAction::Cancel(1)),
            TaskHudDirtyHint::LayoutAndPaint
        );
        assert_eq!(st.tasks[0].status, TaskStatus::Cancelled);
        assert_eq!(st.take_cancel_requests(), vec![1]);
        // 再次 Cancel 已取消任务返回 None。
        assert_eq!(
            st.apply_action(TaskAction::Cancel(1)),
            TaskHudDirtyHint::None
        );

        // Retry 由宿主决定执行策略，状态机保持幂等。
        assert_eq!(
            st.apply_action(TaskAction::Retry(2)),
            TaskHudDirtyHint::None
        );
        assert_eq!(st.tasks[1].status, TaskStatus::Failed);

        // Dismiss 移除并归档任务。
        assert_eq!(
            st.apply_action(TaskAction::Dismiss(2)),
            TaskHudDirtyHint::LayoutAndPaint
        );
        assert_eq!(st.history().len(), 1);
        assert_eq!(st.history()[0].id, 2);
        assert_eq!(
            st.apply_action(TaskAction::Dismiss(2)),
            TaskHudDirtyHint::None
        );

        // ClearHistory 清空归档并返回脏标记，二次清空返回 None。
        assert_eq!(
            st.apply_action(TaskAction::ClearHistory),
            TaskHudDirtyHint::LayoutAndPaint
        );
        assert!(st.history().is_empty());
        assert_eq!(
            st.apply_action(TaskAction::ClearHistory),
            TaskHudDirtyHint::None
        );
    }

    #[test]
    fn task_status_localized_labels_cover_all_seven_locales() {
        use crate::i18n::Locale;
        assert_eq!(Locale::ALL.len(), 7);
        for locale in Locale::ALL {
            let builtin = crate::BuiltinWidgetLabels::for_locale(locale);
            for status in TaskStatus::ALL {
                let text = status.localized_label(locale);
                assert!(!text.is_empty(), "empty label for {status:?} in {locale:?}");
                let expected = match status {
                    TaskStatus::Queued => builtin.task_status_queued,
                    TaskStatus::Running => builtin.task_status_running,
                    TaskStatus::Warning => builtin.task_status_warning,
                    TaskStatus::Completed => builtin.task_status_completed,
                    TaskStatus::Failed => builtin.task_status_failed,
                    TaskStatus::Cancelled => builtin.task_status_cancelled,
                };
                assert_eq!(text, expected);
            }
        }
        // 兼容入口 label() 严格等同 EnUs 词典值。
        for status in TaskStatus::ALL {
            assert_eq!(status.label(), status.localized_label(Locale::EnUs));
        }
        assert_eq!(
            TaskStatus::Running.localized_label(Locale::ZhCn),
            crate::BuiltinWidgetLabels::for_locale(Locale::ZhCn).task_status_running
        );
    }

    #[test]
    fn single_task_expanded_hit_tests_hide_button_and_hidden_overlay_is_empty() {
        let viewport = Rect::new(0.0, 0.0, 1280.0, 800.0);
        let item = TaskActivityItem::new(7, "Migration Undo", 0.5)
            .with_status(TaskStatus::Running, None);
        let mut desc = TaskHudDesc::new(Rect::ZERO, vec![item]);
        let floating = desc.resolved_floating_rect(viewport);
        desc.rect = floating;

        let hide_rect = TaskHudMetrics::hide_button_rect(floating);
        assert_eq!(
            desc.hit_test_action_target(hide_rect.center()),
            Some(TaskHudHitTarget::Hide),
            "single-task expanded TaskHud must hit-test its close/hide button"
        );

        let visible_out = build_task_hud_overlay_avoiding(
            42,
            viewport,
            &desc,
            ControlState::default(),
            &[],
            &[],
        );
        assert_eq!(visible_out.overlays.len(), 1);

        desc.hidden = true;
        let hidden_out = build_task_hud_overlay_avoiding(
            42,
            viewport,
            &desc,
            ControlState::default(),
            &[],
            &[],
        );
        assert!(
            hidden_out.overlays.is_empty(),
            "build_task_hud_overlay_avoiding must return empty output when desc.hidden is true"
        );
    }
}
