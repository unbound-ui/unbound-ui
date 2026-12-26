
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

pub type TaskId = u64;

pub const DEFAULT_TASK_HISTORY_LIMIT: usize = 64;

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum TaskProgress {
    Determinate(f32),
    Indeterminate,
}

impl Default for TaskProgress {
    fn default() -> Self {
        Self::Determinate(0.0)
    }
}

impl TaskProgress {
    #[must_use]
    pub fn from_fraction(value: f32) -> Self {
        if value.is_finite() {
            Self::Determinate(value.clamp(0.0, 1.0))
        } else {
            Self::Indeterminate
        }
    }

    #[must_use]
    pub const fn fraction(self) -> Option<f32> {
        match self {
            Self::Determinate(v) => Some(v),
            Self::Indeterminate => None,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TaskStatus {
    Queued,
    #[default]
    Running,
    Warning,
    Completed,
    Failed,
    Cancelled,
}

impl TaskStatus {
    pub const ALL: [Self; 6] = [
        Self::Queued,
        Self::Running,
        Self::Warning,
        Self::Completed,
        Self::Failed,
        Self::Cancelled,
    ];

    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Warning | Self::Completed | Self::Failed | Self::Cancelled
        )
    }

    #[must_use]
    pub const fn is_active(self) -> bool {
        matches!(self, Self::Queued | Self::Running)
    }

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

    #[must_use]
    pub fn localized_label_current(self) -> &'static str {
        self.localized_label(crate::i18n::global_locale())
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        self.localized_label(crate::i18n::Locale::EnUs)
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TaskFilter {
    #[default]
    All,
    Active,
    Completed,
    Failed,
    Warning,
    Cancelled,
}

impl TaskFilter {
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

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TaskDedupPolicy {
    #[default]
    AllowMultiple,
    RejectIfActive,
    ReplaceActive,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskTransferStats {
    pub transferred_bytes: u64,
    pub total_bytes: Option<u64>,
    pub bytes_per_sec: u64,
}

impl TaskTransferStats {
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

#[derive(Clone, Debug, PartialEq)]
pub struct TaskActivityItem {
    pub id: TaskId,
    pub dedup_key: Option<String>,
    pub title: String,
    pub progress: f32,
    pub progress_mode: TaskProgress,
    pub stage_label: Option<String>,
    pub transfer: Option<TaskTransferStats>,
    pub cancellable: bool,
    pub retryable: bool,
    pub target_route: Option<String>,
    pub status: TaskStatus,
    pub message: Option<String>,
    pub detail: Option<String>,
    pub badge: Option<String>,
    pub terminal_elapsed_ms: u32,
}

impl TaskActivityItem {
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

    #[must_use]
    pub fn with_dedup_key(mut self, key: impl Into<String>) -> Self {
        let key = key.into();
        if !key.trim().is_empty() {
            self.dedup_key = Some(key);
        }
        self
    }

    #[must_use]
    pub const fn with_indeterminate(mut self) -> Self {
        self.progress_mode = TaskProgress::Indeterminate;
        self
    }

    #[must_use]
    pub fn with_stage_label(mut self, stage: impl Into<String>) -> Self {
        self.stage_label = Some(stage.into());
        self
    }

    #[must_use]
    pub const fn with_transfer(mut self, transfer: TaskTransferStats) -> Self {
        self.transfer = Some(transfer);
        self
    }

    #[must_use]
    pub const fn with_cancellable(mut self, cancellable: bool) -> Self {
        self.cancellable = cancellable;
        self
    }

    #[must_use]
    pub const fn with_retryable(mut self, retryable: bool) -> Self {
        self.retryable = retryable;
        self
    }

    #[must_use]
    pub fn with_target_route(mut self, target: impl Into<String>) -> Self {
        let target = target.into();
        if !target.trim().is_empty() {
            self.target_route = Some(target);
        }
        self
    }

    #[must_use]
    pub fn with_status(mut self, status: TaskStatus, message: Option<String>) -> Self {
        self.status = status;
        self.message = message;
        self
    }

    #[must_use]
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        let detail = detail.into();
        if !detail.trim().is_empty() {
            self.detail = Some(detail);
        }
        self
    }

    #[must_use]
    pub fn with_badge(mut self, badge: impl Into<String>) -> Self {
        let badge = badge.into();
        if !badge.trim().is_empty() {
            self.badge = Some(badge);
        }
        self
    }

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

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum UpsertOutcome {
    Inserted(TaskId),
    Updated(TaskId),
    RejectedExisting(TaskId),
    Replaced {
        new_id: TaskId,
        cancelled_old_id: TaskId,
    },
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TaskHudDirtyHint {
    None,
    PaintOnly,
    LayoutAndPaint,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskHudEvent {
    ToggleCollapsed,
    CancelRequested(TaskId),
    RetryRequested {
        id: TaskId,
        dedup_key: Option<String>,
    },
    OpenTarget {
        id: TaskId,
        target: String,
    },
    Dismissed(TaskId),
    ClearTerminal,
    HideRequested,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TaskAction {
    Cancel(TaskId),
    Retry(TaskId),
    Dismiss(TaskId),
    ClearCompleted,
    ClearHistory,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TaskHudPlacement {
    pub width: f32,
    pub inset: f32,
    pub max_list_height: f32,
    pub bottom_offset: f32,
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
    pub const MIN_WIDTH: f32 = 320.0;
    pub const MAX_WIDTH: f32 = 360.0;
    pub const AVOID_GAP: f32 = 8.0;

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

        let mut candidate = Rect::new(x, y, clamped_w, h);
        let min_y = viewport.origin.y + inset;
        let max_y = (viewport.max().y - inset - h).max(min_y);
        candidate.origin.y = candidate.origin.y.clamp(min_y, max_y);
        candidate
    }
}

#[cfg(test)]
fn rects_overlap(a: Rect, b: Rect) -> bool {
    a.origin.x < b.max().x
        && a.max().x > b.origin.x
        && a.origin.y < b.max().y
        && a.max().y > b.origin.y
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TaskHudMetrics;

impl TaskHudMetrics {
    pub const CAPSULE_HEIGHT: f32 = 44.0;
    pub const SINGLE_CARD_HEIGHT: f32 = 80.0;
    pub const HEADER_HEIGHT: f32 = 36.0;
    pub const ITEM_ROW_HEIGHT: f32 = 64.0;
    pub const MAX_EXPANDED_HEIGHT: f32 = 324.0;
    pub const PADDING_X: f32 = 12.0;
    pub const PADDING_Y: f32 = 10.0;
    pub const PROGRESS_HEIGHT: f32 = 3.0;
    pub const ACTION_BTN_SIZE: f32 = 22.0;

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

    #[must_use]
    pub fn hide_button_rect(hud_rect: Rect) -> Rect {
        Rect::new(
            hud_rect.max().x - Self::PADDING_X - Self::ACTION_BTN_SIZE,
            hud_rect.origin.y + (Self::HEADER_HEIGHT - Self::ACTION_BTN_SIZE) * 0.5,
            Self::ACTION_BTN_SIZE,
            Self::ACTION_BTN_SIZE,
        )
    }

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

    #[must_use]
    pub fn progress_track_rect(row_rect: Rect) -> Rect {
        Rect::new(
            row_rect.origin.x,
            row_rect.max().y - 10.0,
            row_rect.size.x.max(20.0),
            Self::PROGRESS_HEIGHT,
        )
    }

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

#[must_use]
pub fn task_hud_toggle_key(base_node: u64) -> u64 {
    mix_subhit_key(base_node, SUBHIT_TAG_TOGGLE, 0)
}

#[must_use]
pub fn task_hud_clear_key(base_node: u64) -> u64 {
    mix_subhit_key(base_node, SUBHIT_TAG_CLEAR, 0)
}

#[must_use]
pub fn task_hud_hide_key(base_node: u64) -> u64 {
    mix_subhit_key(base_node, SUBHIT_TAG_HIDE, 0)
}

#[must_use]
pub fn task_hud_cancel_key(base_node: u64, task_id: TaskId) -> u64 {
    mix_subhit_key(base_node, SUBHIT_TAG_CANCEL, task_id)
}

#[must_use]
pub fn task_hud_retry_key(base_node: u64, task_id: TaskId) -> u64 {
    mix_subhit_key(base_node, SUBHIT_TAG_RETRY, task_id)
}

#[must_use]
pub fn task_hud_dismiss_key(base_node: u64, task_id: TaskId) -> u64 {
    mix_subhit_key(base_node, SUBHIT_TAG_DISMISS, task_id)
}

#[must_use]
pub fn task_hud_open_key(base_node: u64, task_id: TaskId) -> u64 {
    mix_subhit_key(base_node, SUBHIT_TAG_OPEN, task_id)
}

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

#[derive(Clone, Debug, PartialEq)]
pub struct TaskHudState {
    pub tasks: Vec<TaskActivityItem>,
    pub collapsed: bool,
    pub scroll_offset: f32,
    pub hovered: bool,
    pub placement: TaskHudPlacement,
    pub completed_dismiss_ms: u32,
    pub cancelled_dismiss_ms: u32,
    pub hidden: bool,
    user_toggled_collapse: bool,
    pending_cancels: Vec<TaskId>,
    history: Vec<TaskActivityItem>,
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
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn history(&self) -> &[TaskActivityItem] {
        &self.history
    }

    #[must_use]
    pub const fn history_limit(&self) -> usize {
        self.history_limit
    }

    pub fn set_history_limit(&mut self, limit: usize) {
        self.history_limit = limit;
        if limit == 0 {
            self.history.clear();
        } else if self.history.len() > limit {
            let drop_count = self.history.len() - limit;
            self.history.drain(0..drop_count);
        }
    }

    pub fn clear_history(&mut self) -> usize {
        let count = self.history.len();
        self.history.clear();
        count
    }

    #[must_use]
    pub fn filtered_tasks(&self, filter: TaskFilter) -> Vec<&TaskActivityItem> {
        self.tasks
            .iter()
            .filter(|t| filter.matches(t.status))
            .collect()
    }

    #[must_use]
    pub fn filtered_history(&self, filter: TaskFilter) -> Vec<&TaskActivityItem> {
        self.history
            .iter()
            .filter(|t| filter.matches(t.status))
            .collect()
    }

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

    #[must_use]
    pub fn is_visible(&self) -> bool {
        !self.tasks.is_empty() && !self.hidden
    }

    pub fn hide(&mut self) {
        self.hidden = true;
    }

    pub fn show(&mut self) {
        self.hidden = false;
    }

    pub fn reopen(&mut self) {
        self.hidden = false;
    }

    #[must_use]
    pub const fn is_hidden(&self) -> bool {
        self.hidden
    }

    pub fn upsert_task(&mut self, item: TaskActivityItem) {
        let policy = if item.dedup_key.is_some() {
            TaskDedupPolicy::ReplaceActive
        } else {
            TaskDedupPolicy::AllowMultiple
        };
        let _ = self.upsert_task_with_policy(item, policy);
    }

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

    pub fn mark_warning(&mut self, id: TaskId, reason: impl Into<String>) -> bool {
        let Some(task) = self.tasks.iter_mut().find(|t| t.id == id) else {
            return false;
        };
        task.status = TaskStatus::Warning;
        task.cancellable = false;
        task.message = Some(reason.into());
        true
    }

    pub fn mark_failed(&mut self, id: TaskId, reason: impl Into<String>) -> bool {
        let Some(task) = self.tasks.iter_mut().find(|t| t.id == id) else {
            return false;
        };
        task.status = TaskStatus::Failed;
        task.cancellable = false;
        task.message = Some(reason.into());
        true
    }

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

    pub fn take_cancel_requests(&mut self) -> Vec<TaskId> {
        std::mem::take(&mut self.pending_cancels)
    }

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

    pub fn toggle_collapsed(&mut self) -> bool {
        self.collapsed = !self.collapsed;
        self.user_toggled_collapse = true;
        if self.collapsed {
            self.scroll_offset = 0.0;
        }
        self.collapsed
    }

    pub fn set_collapsed(&mut self, collapsed: bool) {
        self.collapsed = collapsed;
        self.user_toggled_collapse = true;
    }

    pub fn set_hovered(&mut self, hovered: bool) {
        self.hovered = hovered;
    }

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

    pub fn scroll_by(&mut self, delta_y: f32) {
        if self.collapsed || self.tasks.len() <= 1 {
            self.scroll_offset = 0.0;
            return;
        }
        let total_list_h = self.tasks.len() as f32 * TaskHudMetrics::ITEM_ROW_HEIGHT;
        let max_scroll = (total_list_h - self.placement.max_list_height).max(0.0);
        self.scroll_offset = (self.scroll_offset + delta_y).clamp(0.0, max_scroll);
    }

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

    #[must_use]
    pub fn active_count(&self) -> usize {
        self.tasks.iter().filter(|t| t.status.is_active()).count()
    }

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

    #[must_use]
    pub fn to_overlay_desc(&self, viewport: Rect) -> TaskHudDesc {
        let mut desc = self.to_desc(Rect::ZERO);
        desc.rect = desc.resolved_floating_rect(viewport);
        desc
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TaskHudDesc {
    pub rect: Rect,
    pub tasks: Vec<TaskActivityItem>,
    pub collapsed: bool,
    pub summary_text: String,
    pub z: u16,
    pub placement: TaskHudPlacement,
    pub scroll_offset: f32,
    pub aggregate_progress: Option<TaskProgress>,
    pub total_task_count: usize,
    pub active_task_count: usize,
    pub hidden: bool,
}

impl TaskHudDesc {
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

    #[must_use]
    pub const fn with_hidden(mut self, hidden: bool) -> Self {
        self.hidden = hidden;
        self
    }

    #[must_use]
    pub const fn with_collapsed(mut self, collapsed: bool) -> Self {
        self.collapsed = collapsed;
        self
    }

    #[must_use]
    pub fn with_placement(mut self, placement: TaskHudPlacement) -> Self {
        self.placement = placement;
        self
    }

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

    #[must_use]
    pub fn resolved_floating_rect(&self, viewport: Rect) -> Rect {
        let desired_h = TaskHudMetrics::desired_height(self);
        if desired_h <= 0.0 {
            return Rect::ZERO;
        }
        self.placement.resolve_rect(viewport, desired_h)
    }

    #[must_use]
    pub fn avoidance_item(&self, node: u64, viewport: Rect, priority: i32) -> AvoidanceItem {
        AvoidanceItem::movable(
            node,
            AvoidanceLayerId::CHROME,
            priority,
            self.resolved_floating_rect(viewport),
        )
    }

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

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TaskHudHitTarget {
    Toggle,
    Clear,
    Hide,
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

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskHudControlStates {
    pub card: ControlState,
    pub hovered_target: Option<TaskHudHitTarget>,
    pub pressed_target: Option<TaskHudHitTarget>,
}

impl TaskHudControlStates {
    #[must_use]
    pub const fn card_only(card: ControlState) -> Self {
        Self {
            card,
            hovered_target: None,
            pressed_target: None,
        }
    }

    #[must_use]
    pub const fn with_hovered_target(mut self, target: Option<TaskHudHitTarget>) -> Self {
        self.hovered_target = target;
        self
    }

    #[must_use]
    pub const fn with_pressed_target(mut self, target: Option<TaskHudHitTarget>) -> Self {
        self.pressed_target = target;
        self
    }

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

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskHudWidgetState {
    pub hovered_target: Option<TaskHudHitTarget>,
    pub pressed_target: Option<TaskHudHitTarget>,
}

impl TaskHudWidgetState {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            hovered_target: None,
            pressed_target: None,
        }
    }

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

    let chrome = SurfaceChrome::overlay(r, z)
        .with_node(node)
        .with_radius(8.0)
        .with_elevation(OverlayElevationTier::Island)
        .with_border_width(1.0);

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

        let mut cancelled_ids = Vec::new();
        assert!(!st.request_cancel(3, |id| cancelled_ids.push(id)));
        assert!(cancelled_ids.is_empty());

        assert!(st.request_cancel(2, |id| cancelled_ids.push(id)));
        assert_eq!(cancelled_ids, vec![2]);
        assert_eq!(st.take_cancel_requests(), vec![2]);

        assert!(st.mark_failed(3, "Disk full"));
        assert_eq!(st.active_count(), 0);
        assert_eq!(st.clear_completed(), 3);
        assert!(st.tasks.is_empty());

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

        let (o2, h2) = st.upsert_task_with_policy(
            TaskActivityItem::new(11, "Download v1.2 dup", 0.0).with_dedup_key("app.update"),
            TaskDedupPolicy::RejectIfActive,
        );
        assert_eq!(o2, UpsertOutcome::RejectedExisting(10));
        assert_eq!(h2, TaskHudDirtyHint::None);
        assert_eq!(st.tasks.len(), 1);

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
        assert!(desc.rect.max().y <= viewport.max().y - 16.0 + 1e-3);

        let overlay_out = emit_task_hud_overlay(77, viewport, &desc, ControlState::default(), &[]);
        assert_eq!(overlay_out.overlays.len(), 1);
        assert_eq!(
            overlay_out.overlays[0].kind,
            crate::overlay::OverlayKind::WindowOverlay
        );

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

        let completed = TaskHudDesc::new(
            r,
            vec![TaskActivityItem::new(1, "Done", 1.0).with_status(TaskStatus::Completed, None)],
        );
        let out_completed = emit_task_hud(10, &completed, ControlState::default(), &[]);
        let row_r = TaskHudMetrics::task_row_rect(r, &completed, 0);
        let btn_r = TaskHudMetrics::row_action_button_rect(row_r);
        assert_eq!(out_completed.primitives.len(), 4);
        assert_eq!(out_completed.icons.len(), 2);
        assert_eq!(
            out_completed.icons[1].source,
            IconSource::fluent(FluentIcon::Close)
        );
        assert!(btn_r.contains_rect(&out_completed.icons[1].rect));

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

        let idle = emit_task_hud(40, &desc, ControlState::default(), &[]);
        for rect in [hide_r, toggle_r, clear_r, row1_btn, row2_btn] {
            assert_eq!(find_fill(&idle, rect), Token::NONE.index() as u32);
            assert_eq!(find_icon_token(&idle, rect), Token::TEXT_SECONDARY);
        }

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

        for id in 1..=70_u64 {
            st.upsert_task(TaskActivityItem::new(id, format!("Job {id}"), 1.0));
            assert!(st.mark_completed(id));
            assert!(st.dismiss_task(id));
        }
        assert_eq!(st.history().len(), 64);
        assert_eq!(st.history().first().map(|t| t.id), Some(7));
        assert_eq!(st.history().last().map(|t| t.id), Some(70));

        st.set_history_limit(4);
        assert_eq!(st.history_limit(), 4);
        let ids: Vec<TaskId> = st.history().iter().map(|t| t.id).collect();
        assert_eq!(ids, vec![67, 68, 69, 70]);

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

        assert_eq!(
            st.apply_action(TaskAction::Cancel(1)),
            TaskHudDirtyHint::LayoutAndPaint
        );
        assert_eq!(st.tasks[0].status, TaskStatus::Cancelled);
        assert_eq!(st.take_cancel_requests(), vec![1]);
        assert_eq!(
            st.apply_action(TaskAction::Cancel(1)),
            TaskHudDirtyHint::None
        );

        assert_eq!(
            st.apply_action(TaskAction::Retry(2)),
            TaskHudDirtyHint::None
        );
        assert_eq!(st.tasks[1].status, TaskStatus::Failed);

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
