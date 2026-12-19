//! 运行时 UI 控件状态持久化快照与延迟滚动恢复票据（ADR-0062）。
//!
//! 严格保持零磁盘 I/O（存储后端无关）：
//! - `PersistedUiStateSnapshot` 统一承载所有标记为 `ScrollPersistence::Persist` 的滚动偏移与扩展槽；
//! - `ScrollRestoreTicket` 在异步内容尺寸尚未就绪时挂起目标偏移，避免首帧越界钳制归零；
//! - 任何用户主动滚动交互立即触发 `User-Interrupt-Wins` 作废待恢复票据。

use std::collections::BTreeMap;

use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use unbound_math::Vec2;
use unbound_widgets::{
    LinearOrderOverlay, MAX_USER_NODES_PER_CONTAINER, PersistKey, PersistedReorderLayout,
    SanitizeConfig, ScrollAxis, ScrollPersistence, ScrollState, ScrollViewDesc, ScrollableArea,
    sanitize_linear_overlay, sanitize_reorder_overlay,
};

/// 当前 UI 控件持久化快照协议版本号。
pub const PERSISTED_UI_STATE_SCHEMA_VERSION: u32 = 1;

/// 延迟滚动恢复票据默认超时上限（毫秒）。
pub const DEFAULT_SCROLL_RESTORE_TIMEOUT_MS: u64 = 3_000;

/// 单条持久化滚动偏移记录。
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PersistedScrollEntry {
    /// 水平滚动偏移（逻辑像素）。
    pub x: f32,
    /// 垂直滚动偏移（逻辑像素）。
    pub y: f32,
}

impl PersistedScrollEntry {
    /// 从二维偏移向量构造持久化条目。
    #[must_use]
    pub const fn from_vec2(offset: Vec2) -> Self {
        Self {
            x: offset.x,
            y: offset.y,
        }
    }

    /// 转换为二维偏移向量（过滤非有限值并钳制为非负）。
    #[must_use]
    pub fn to_vec2(self) -> Vec2 {
        let x = if self.x.is_finite() {
            self.x.max(0.0)
        } else {
            0.0
        };
        let y = if self.y.is_finite() {
            self.y.max(0.0)
        } else {
            0.0
        };
        Vec2::new(x, y)
    }
}

/// 逐轴独立的弹窗期望逻辑尺寸（dp，ADR-0118）。
///
/// - 仅拖拽水平边时写入 `width = Some(w)`，保留 `height` 原状（未锁定时维持 `None` 自动跟随内容与安全区）；
/// - 仅拖拽垂直边时写入 `height = Some(h)`，保留 `width` 原状；
/// - 拖拽角点时同时写入双轴；
/// - 双击启用句柄复位清空双轴。
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct AxisDesiredSize {
    /// 用户主动锁定的逻辑宽度（dp）；`None` 表示宽度保持默认自适应。
    pub width: Option<f32>,
    /// 用户主动锁定的逻辑高度（dp）；`None` 表示高度保持默认自适应。
    pub height: Option<f32>,
}

impl AxisDesiredSize {
    /// 双轴均未锁定（完全默认自适应）。
    pub const NONE: Self = Self {
        width: None,
        height: None,
    };

    /// 构造逐轴期望尺寸。
    #[must_use]
    pub const fn new(width: Option<f32>, height: Option<f32>) -> Self {
        Self { width, height }
    }

    /// 同时锁定宽与高。
    #[must_use]
    pub const fn both(width: f32, height: f32) -> Self {
        Self {
            width: Some(width),
            height: Some(height),
        }
    }

    /// 从二维逻辑尺寸向量构造双轴锁定值。
    #[must_use]
    pub const fn from_vec2(size: Vec2) -> Self {
        Self::both(size.x, size.y)
    }

    /// 仅锁定宽度，高度保持默认自适应（`None`）。
    #[must_use]
    pub const fn width_only(width: f32) -> Self {
        Self {
            width: Some(width),
            height: None,
        }
    }

    /// 仅锁定高度，宽度保持默认自适应（`None`）。
    #[must_use]
    pub const fn height_only(height: f32) -> Self {
        Self {
            width: None,
            height: Some(height),
        }
    }

    /// 是否双轴均未设置。
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.width.is_none() && self.height.is_none()
    }

    /// 校验是否至少有一轴为有限正数，且所有已设置轴均为有限正数（过滤 `NaN`/`±Inf`/非正值）。
    #[must_use]
    pub fn is_valid(self) -> bool {
        let width_ok = self.width.is_none_or(|w| w.is_finite() && w > 0.0);
        let height_ok = self.height.is_none_or(|h| h.is_finite() && h > 0.0);
        (self.width.is_some() || self.height.is_some()) && width_ok && height_ok
    }

    /// 若校验合法则返回自身，否则返回 `None`。
    #[must_use]
    pub fn validated(self) -> Option<Self> {
        self.is_valid().then_some(self)
    }

    /// 以 `override_axes` 中非 `None` 的轴覆盖当前值，保留其余轴不变。
    #[must_use]
    pub const fn merge_with(self, override_axes: Self) -> Self {
        Self {
            width: match override_axes.width {
                Some(w) => Some(w),
                None => self.width,
            },
            height: match override_axes.height {
                Some(h) => Some(h),
                None => self.height,
            },
        }
    }

    /// 结合默认回退尺寸解析为完整二维逻辑尺寸（未锁定轴回退至 `fallback`）。
    #[must_use]
    pub const fn resolve_with_fallback(self, fallback: Vec2) -> Vec2 {
        Vec2::new(
            match self.width {
                Some(w) => w,
                None => fallback.x,
            },
            match self.height {
                Some(h) => h,
                None => fallback.y,
            },
        )
    }

    /// 仅当双轴均已锁定且合法时转换为 `Vec2`。
    #[must_use]
    pub fn to_both_vec2(self) -> Option<Vec2> {
        match (self.width, self.height) {
            (Some(w), Some(h)) if w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0 => {
                Some(Vec2::new(w, h))
            }
            _ => None,
        }
    }
}

/// 单条持久化弹窗逻辑像素尺寸记录（ADR-0118）。
///
/// 支持逐轴独立持久化（单轴为 `None` 时序列化自动省略），并维持 Schema v1
/// 天然向后兼容旧版 `{ "width": 400.0, "height": 300.0 }` 双轴快照 JSON。
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PersistedPopupSize {
    /// 逻辑宽度（dp）；`None` 表示宽度保持默认自适应。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
    /// 逻辑高度（dp）；`None` 表示高度保持默认自适应。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
}

impl PersistedPopupSize {
    /// 使用双轴逻辑宽高构造持久化弹窗尺寸条目。
    #[must_use]
    pub const fn new(width: f32, height: f32) -> Self {
        Self {
            width: Some(width),
            height: Some(height),
        }
    }

    /// 使用可选双轴构造持久化弹窗尺寸条目。
    #[must_use]
    pub const fn from_axes(width: Option<f32>, height: Option<f32>) -> Self {
        Self { width, height }
    }

    /// 构造仅锁定宽度的持久化弹窗尺寸条目。
    #[must_use]
    pub const fn width_only(width: f32) -> Self {
        Self {
            width: Some(width),
            height: None,
        }
    }

    /// 构造仅锁定高度的持久化弹窗尺寸条目。
    #[must_use]
    pub const fn height_only(height: f32) -> Self {
        Self {
            width: None,
            height: Some(height),
        }
    }

    /// 从逐轴期望尺寸构造持久化条目。
    #[must_use]
    pub const fn from_axis_desired(size: AxisDesiredSize) -> Self {
        Self {
            width: size.width,
            height: size.height,
        }
    }

    /// 若逐轴期望尺寸合法（至少一轴为有限正数且无非法浮点）则构造持久化条目，否则返回 `None`。
    #[must_use]
    pub fn try_from_axis_desired(size: AxisDesiredSize) -> Option<Self> {
        let entry = Self::from_axis_desired(size);
        entry.is_valid().then_some(entry)
    }

    /// 从二维尺寸向量构造双轴持久化条目。
    #[must_use]
    pub const fn from_vec2(size: Vec2) -> Self {
        Self::new(size.x, size.y)
    }

    /// 若二维尺寸为有限正数则构造双轴持久化条目，否则返回 `None`。
    #[must_use]
    pub fn try_from_vec2(size: Vec2) -> Option<Self> {
        let entry = Self::from_vec2(size);
        entry.is_valid().then_some(entry)
    }

    /// 校验是否至少有一轴为有限正数，且所有已设置轴均无 `NaN`/`±Inf`/非正值。
    #[must_use]
    pub fn is_valid(self) -> bool {
        AxisDesiredSize::new(self.width, self.height).is_valid()
    }

    /// 转换为经过合法性校验的逐轴期望尺寸。
    #[must_use]
    pub fn to_axis_desired(self) -> Option<AxisDesiredSize> {
        AxisDesiredSize::new(self.width, self.height).validated()
    }

    /// 仅当双轴均已设置且为有限正数时转换为二维逻辑尺寸向量。
    #[must_use]
    pub fn to_sanitized_vec2(self) -> Option<Vec2> {
        self.to_axis_desired()
            .and_then(AxisDesiredSize::to_both_vec2)
    }

    /// 清洗并按 `[min_size, max_size]` 与当前 `viewport_size - 2 * safe_margin` 边界钳制双轴尺寸。
    #[must_use]
    pub fn clamp_to_bounds(
        self,
        min_size: Vec2,
        max_size: Vec2,
        viewport_size: Vec2,
        safe_margin: f32,
    ) -> Option<Vec2> {
        let raw = self.to_sanitized_vec2()?;
        clamp_popup_size_to_bounds(raw, min_size, max_size, viewport_size, safe_margin)
    }
}

/// 将弹窗期望尺寸按 `[min_size, max_size]` 与 `viewport_size - 2 * safe_margin` 安全钳制。
///
/// 过滤 `NaN`、`Inf` 与非正数；当视口临时小于 `min_size` 时优雅收窄至可用视口，绝不发生 `clamp` panic。
#[must_use]
pub fn clamp_popup_size_to_bounds(
    desired_size: Vec2,
    min_size: Vec2,
    max_size: Vec2,
    viewport_size: Vec2,
    safe_margin: f32,
) -> Option<Vec2> {
    if !desired_size.x.is_finite()
        || !desired_size.y.is_finite()
        || desired_size.x <= 0.0
        || desired_size.y <= 0.0
    {
        return None;
    }

    let margin = if safe_margin.is_finite() {
        safe_margin.max(0.0)
    } else {
        0.0
    };
    let avail_w = if viewport_size.x.is_finite() && viewport_size.x > 0.0 {
        (viewport_size.x - margin * 2.0).max(1.0)
    } else {
        f32::INFINITY
    };
    let avail_h = if viewport_size.y.is_finite() && viewport_size.y > 0.0 {
        (viewport_size.y - margin * 2.0).max(1.0)
    } else {
        f32::INFINITY
    };

    let raw_max_w = if max_size.x.is_nan() {
        f32::INFINITY
    } else if max_size.x.is_infinite() {
        if max_size.x.is_sign_positive() {
            f32::INFINITY
        } else {
            1.0
        }
    } else {
        max_size.x.max(1.0)
    };
    let raw_max_h = if max_size.y.is_nan() {
        f32::INFINITY
    } else if max_size.y.is_infinite() {
        if max_size.y.is_sign_positive() {
            f32::INFINITY
        } else {
            1.0
        }
    } else {
        max_size.y.max(1.0)
    };

    let upper_w = raw_max_w.min(avail_w).max(1.0);
    let upper_h = raw_max_h.min(avail_h).max(1.0);
    let lower_w = if min_size.x.is_finite() {
        min_size.x.max(1.0).min(upper_w)
    } else {
        1.0_f32.min(upper_w)
    };
    let lower_h = if min_size.y.is_finite() {
        min_size.y.max(1.0).min(upper_h)
    } else {
        1.0_f32.min(upper_h)
    };

    Some(Vec2::new(
        desired_size.x.clamp(lower_w, upper_w),
        desired_size.y.clamp(lower_h, upper_h),
    ))
}

/// 对持久化排序布局载荷执行水合安全清洗（纯函数，不置脏标、不递增版本号）。
#[must_use]
pub fn sanitize_persisted_reorder_layout(
    layout: &PersistedReorderLayout,
    config: &SanitizeConfig,
) -> PersistedReorderLayout {
    match layout {
        PersistedReorderLayout::Hierarchical(overlay) => {
            PersistedReorderLayout::Hierarchical(sanitize_reorder_overlay(overlay, config))
        }
        PersistedReorderLayout::Linear(overlay) => {
            PersistedReorderLayout::Linear(sanitize_linear_overlay(overlay, config.max_user_nodes))
        }
    }
}

/// 清洗持久化 `f64` 归一化滚动比例至 `[0.0, 1.0]`。
fn sanitize_persisted_ratio(ratio: f64) -> f64 {
    if ratio.is_nan() {
        0.0
    } else if ratio == f64::INFINITY {
        1.0
    } else if ratio == f64::NEG_INFINITY {
        0.0
    } else {
        ratio.clamp(0.0, 1.0)
    }
}

/// 单个 `PanelStack` 的单一强类型持久化状态（ADR-0141）。
///
/// 统一按稳定语义键（`String`）存储一维排序覆盖层、面板展开态映射与互斥模式，
/// 严禁使用数组下标，核心层零磁盘 I/O。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PersistedPanelStackState {
    /// 按稳定语义键存储的一维面板排序覆盖层。
    #[serde(default, skip_serializing_if = "LinearOrderOverlay::is_empty")]
    pub order: LinearOrderOverlay,
    /// 按稳定语义键存储的面板展开/折叠状态映射。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub expanded: BTreeMap<String, bool>,
    /// 按稳定语义键存储的自定义弹性高度权重覆盖映射（仅保留正有限值）。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub flex_weights: BTreeMap<String, f32>,
    /// 是否开启“同时只展开一个”互斥模式。
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub exclusive_mode: bool,
}

impl PersistedPanelStackState {
    /// 判断该持久化条目是否全部为默认值（无自定义顺序、无展开记录、无权重覆盖且非互斥模式）。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
            && self.expanded.is_empty()
            && self.flex_weights.is_empty()
            && !self.exclusive_mode
    }
}

/// 对持久化面板栈状态执行水合安全清洗（纯函数，不置脏标、不递增版本号）。
#[must_use]
pub fn sanitize_persisted_panel_stack_state(
    state: &PersistedPanelStackState,
) -> PersistedPanelStackState {
    PersistedPanelStackState {
        order: sanitize_linear_overlay(&state.order, MAX_USER_NODES_PER_CONTAINER),
        expanded: state.expanded.clone(),
        flex_weights: unbound_widgets::sanitize_flex_weights(&state.flex_weights),
        exclusive_mode: state.exclusive_mode,
    }
}

/// 纯数据 UI 控件持久化快照（由宿主负责序列化与落盘，框架不碰磁盘 I/O）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PersistedUiStateSnapshot {
    /// 快照协议版本号。
    pub schema_version: u32,
    /// 按稳定语义键索引的滚动偏移表。
    pub scroll_offsets: BTreeMap<PersistKey, PersistedScrollEntry>,
    /// 按稳定语义键索引的虚拟视口 `f64` 归一化逻辑滚动比例表（ADR-0062）。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub logical_scroll_ratios: BTreeMap<PersistKey, f64>,
    /// 按稳定语义键索引的弹窗逻辑像素期望尺寸表（ADR-0118）。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub popup_sizes: BTreeMap<PersistKey, PersistedPopupSize>,
    /// 按稳定语义键索引的控件排序与自定义分组/分隔线布局覆盖层表（ADR-0125）。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub reorder_layouts: BTreeMap<PersistKey, PersistedReorderLayout>,
    /// 按稳定语义键索引的垂直可折叠面板栈强类型持久化状态表（ADR-0141）。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub panel_stacks: BTreeMap<PersistKey, PersistedPanelStackState>,
    /// 预留扩展槽（供后续 `SplitPane`、`TreeView` 展开态等复用，零破坏演进）。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extensions: BTreeMap<String, serde_json::Value>,
}

impl Default for PersistedUiStateSnapshot {
    fn default() -> Self {
        Self {
            schema_version: PERSISTED_UI_STATE_SCHEMA_VERSION,
            scroll_offsets: BTreeMap::new(),
            logical_scroll_ratios: BTreeMap::new(),
            popup_sizes: BTreeMap::new(),
            reorder_layouts: BTreeMap::new(),
            panel_stacks: BTreeMap::new(),
            extensions: BTreeMap::new(),
        }
    }
}

/// 延迟滚动恢复票据：挂起异步内容的待落位滚动目标，直至内容就绪、超时或用户主动中断。
#[derive(Clone, Debug, PartialEq)]
pub struct ScrollRestoreTicket {
    /// 目标持久化语义键。
    pub key: PersistKey,
    /// 目标滚动偏移（逻辑像素）。
    pub target_offset: Vec2,
    /// 票据创建时刻（单调毫秒）。
    pub created_at_ms: u64,
    /// 超时兜底时长（毫秒，默认 `3000`）。
    pub timeout_ms: u64,
    /// 宿主是否已显式通知该滚动区内容加载完毕。
    pub content_ready: bool,
}

impl ScrollRestoreTicket {
    /// 构造一张新的延迟滚动恢复票据。
    #[must_use]
    pub const fn new(key: PersistKey, target_offset: Vec2, created_at_ms: u64) -> Self {
        Self {
            key,
            target_offset,
            created_at_ms,
            timeout_ms: DEFAULT_SCROLL_RESTORE_TIMEOUT_MS,
            content_ready: false,
        }
    }

    /// 判断当前帧是否已超时。
    #[must_use]
    pub const fn is_expired(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.created_at_ms) >= self.timeout_ms
    }
}

/// 虚拟视口延迟逻辑滚动恢复票据：挂起异步虚拟视口的待落位 `f64` 归一化比例，
/// 直至内容就绪、超时或用户主动中断。
#[derive(Clone, Debug, PartialEq)]
pub struct LogicalScrollRestoreTicket {
    /// 目标持久化语义键。
    pub key: PersistKey,
    /// 目标归一化滚动比例（`[0.0, 1.0]`）。
    pub target_ratio: f64,
    /// 票据创建时刻（单调毫秒）。
    pub created_at_ms: u64,
    /// 超时兜底时长（毫秒，默认 `3000`）。
    pub timeout_ms: u64,
    /// 宿主是否已显式通知该虚拟视口内容加载完毕。
    pub content_ready: bool,
}

impl LogicalScrollRestoreTicket {
    /// 构造一张新的虚拟视口延迟恢复票据。
    #[must_use]
    pub fn new(key: PersistKey, target_ratio: f64, created_at_ms: u64) -> Self {
        Self {
            key,
            target_ratio: sanitize_persisted_ratio(target_ratio),
            created_at_ms,
            timeout_ms: DEFAULT_SCROLL_RESTORE_TIMEOUT_MS,
            content_ready: false,
        }
    }

    /// 判断当前帧是否已超时。
    #[must_use]
    pub const fn is_expired(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.created_at_ms) >= self.timeout_ms
    }
}

/// 运行时滚动持久化与延迟水合协调器（纯内存、无 I/O）。
#[derive(Clone, Debug, Default)]
pub struct ScrollPersistenceManager {
    /// 最近观测到（或已水合待恢复）的全部持久化键滚动偏移。
    last_known_offsets: BTreeMap<PersistKey, PersistedScrollEntry>,
    /// 尚未落位的延迟恢复票据表。
    pending_tickets: BTreeMap<PersistKey, ScrollRestoreTicket>,
    /// 最近观测到（或已水合待恢复）的全部虚拟视口持久化键 `f64` 归一化比例。
    last_known_logical_ratios: BTreeMap<PersistKey, f64>,
    /// 尚未落位的虚拟视口延迟逻辑恢复票据表。
    pending_logical_tickets: BTreeMap<PersistKey, LogicalScrollRestoreTicket>,
    /// 当前帧活跃滚动区 / 虚拟视口 `id` 到 `PersistKey` 的反向索引（用于用户交互中断定位）。
    area_id_to_key: FxHashMap<u64, PersistKey>,
    /// 水合快照中携带的扩展槽（透传保留，避免导出时丢失）。
    extensions: BTreeMap<String, serde_json::Value>,
    /// 票据超时配置（毫秒）。
    timeout_ms: u64,
}

impl ScrollPersistenceManager {
    /// 创建默认滚动持久化协调器。
    #[must_use]
    pub fn new() -> Self {
        Self {
            last_known_offsets: BTreeMap::new(),
            pending_tickets: BTreeMap::new(),
            last_known_logical_ratios: BTreeMap::new(),
            pending_logical_tickets: BTreeMap::new(),
            area_id_to_key: FxHashMap::default(),
            extensions: BTreeMap::new(),
            timeout_ms: DEFAULT_SCROLL_RESTORE_TIMEOUT_MS,
        }
    }

    /// 配置延迟恢复票据的默认超时时长（毫秒）。
    pub fn set_timeout_ms(&mut self, timeout_ms: u64) {
        self.timeout_ms = timeout_ms;
    }

    /// 注入持久化快照并为每条记录挂起延迟恢复票据。
    pub fn hydrate(&mut self, snapshot: PersistedUiStateSnapshot, now_ms: u64) {
        self.pending_tickets.clear();
        self.pending_logical_tickets.clear();
        self.last_known_offsets = snapshot.scroll_offsets.clone();
        self.last_known_logical_ratios = snapshot
            .logical_scroll_ratios
            .iter()
            .map(|(k, &v)| (k.clone(), sanitize_persisted_ratio(v)))
            .collect();
        self.extensions = snapshot.extensions;
        let timeout_ms = if self.timeout_ms == 0 {
            DEFAULT_SCROLL_RESTORE_TIMEOUT_MS
        } else {
            self.timeout_ms
        };
        for (key, entry) in snapshot.scroll_offsets {
            let target = entry.to_vec2();
            let mut ticket = ScrollRestoreTicket::new(key.clone(), target, now_ms);
            ticket.timeout_ms = timeout_ms;
            self.pending_tickets.insert(key, ticket);
        }
        for (key, ratio) in snapshot.logical_scroll_ratios {
            let mut ticket = LogicalScrollRestoreTicket::new(key.clone(), ratio, now_ms);
            ticket.timeout_ms = timeout_ms;
            self.pending_logical_tickets.insert(key, ticket);
        }
    }

    /// 导出当前全部持久化滚动偏移与虚拟视口比例快照（未消费的待恢复票据保留其目标，绝不回写为 0）。
    #[must_use]
    pub fn export(&self) -> PersistedUiStateSnapshot {
        let mut offsets = self.last_known_offsets.clone();
        for (key, ticket) in &self.pending_tickets {
            offsets.insert(
                key.clone(),
                PersistedScrollEntry::from_vec2(ticket.target_offset),
            );
        }
        let mut logical_ratios = self.last_known_logical_ratios.clone();
        for (key, ticket) in &self.pending_logical_tickets {
            logical_ratios.insert(key.clone(), sanitize_persisted_ratio(ticket.target_ratio));
        }
        PersistedUiStateSnapshot {
            schema_version: PERSISTED_UI_STATE_SCHEMA_VERSION,
            scroll_offsets: offsets,
            logical_scroll_ratios: logical_ratios,
            popup_sizes: BTreeMap::new(),
            reorder_layouts: BTreeMap::new(),
            panel_stacks: BTreeMap::new(),
            extensions: self.extensions.clone(),
        }
    }

    /// 查询指定持久化键是否存在尚未消费的延迟恢复票据（物理偏移或虚拟视口比例）。
    #[must_use]
    pub fn has_pending_ticket(&self, key: &PersistKey) -> bool {
        self.pending_tickets.contains_key(key) || self.pending_logical_tickets.contains_key(key)
    }

    /// 宿主显式通知指定持久化键的异步内容已加载完成，允许在下一帧立即落位并消费票据。
    pub fn mark_content_ready(&mut self, key: &PersistKey) {
        if let Some(ticket) = self.pending_tickets.get_mut(key) {
            ticket.content_ready = true;
        }
        if let Some(ticket) = self.pending_logical_tickets.get_mut(key) {
            ticket.content_ready = true;
        }
    }

    /// 宿主基于业务锚点重新计算目标偏移并覆写待恢复票据（同步更新导出水位）。
    pub fn override_target(&mut self, key: &PersistKey, target_offset: Vec2) {
        let sanitized = PersistedScrollEntry::from_vec2(target_offset).to_vec2();
        if let Some(ticket) = self.pending_tickets.get_mut(key) {
            ticket.target_offset = sanitized;
            ticket.content_ready = true;
        }
        self.last_known_offsets
            .insert(key.clone(), PersistedScrollEntry::from_vec2(sanitized));
    }

    /// 宿主基于逻辑锚点覆写虚拟视口待恢复票据的目标归一化比例（同步更新导出水位）。
    pub fn override_logical_ratio(&mut self, key: &PersistKey, target_ratio: f64) {
        let sanitized = sanitize_persisted_ratio(target_ratio);
        if let Some(ticket) = self.pending_logical_tickets.get_mut(key) {
            ticket.target_ratio = sanitized;
            ticket.content_ready = true;
        }
        self.last_known_logical_ratios
            .insert(key.clone(), sanitized);
    }

    /// 用户主动触发滚动交互时立即作废对应区域的待恢复票据（User-Interrupt-Wins）。
    pub fn cancel_on_user_interrupt(&mut self, area_id: u64) -> bool {
        if let Some(key) = self.area_id_to_key.get(&area_id).cloned() {
            let removed_phys = self.pending_tickets.remove(&key).is_some();
            let removed_logical = self.pending_logical_tickets.remove(&key).is_some();
            return removed_phys || removed_logical;
        }
        false
    }

    /// 按语义键显式作废待恢复票据。
    pub fn cancel_key(&mut self, key: &PersistKey) -> bool {
        let removed_phys = self.pending_tickets.remove(key).is_some();
        let removed_logical = self.pending_logical_tickets.remove(key).is_some();
        removed_phys || removed_logical
    }

    /// 当某虚拟视口的 `f64` 滚动比例被交互更新后同步记录到内存快照（若无挂起票据）。
    pub fn record_live_logical_ratio(&mut self, area_id: u64, ratio: f64) {
        if let Some(key) = self.area_id_to_key.get(&area_id).cloned() {
            if !self.pending_logical_tickets.contains_key(&key) {
                self.last_known_logical_ratios
                    .insert(key, sanitize_persisted_ratio(ratio));
            }
        }
    }

    /// 每帧合入虚拟视口后协调延迟恢复票据与实时 `f64` 比例记录。
    ///
    /// 返回 `Some(restored_ratio)` 表示本帧已消费待恢复票据并应向宿主派发恢复比例事件。
    pub fn resolve_frame_logical_viewport(
        &mut self,
        area_id: u64,
        persistence: &ScrollPersistence,
        current_ratio: f64,
        is_overflowing: bool,
        content_ready: bool,
        now_ms: u64,
    ) -> Option<f64> {
        let ScrollPersistence::Persist(key) = persistence else {
            self.area_id_to_key.remove(&area_id);
            return None;
        };

        self.area_id_to_key.insert(area_id, key.clone());

        if let Some(ticket) = self.pending_logical_tickets.get(key) {
            let target = sanitize_persisted_ratio(ticket.target_ratio);
            let zero_target = target <= 1e-12;
            let ready_to_apply = zero_target
                || (content_ready && is_overflowing)
                || ticket.content_ready
                || ticket.is_expired(now_ms);
            if ready_to_apply {
                self.pending_logical_tickets.remove(key);
                self.last_known_logical_ratios.insert(key.clone(), target);
                return Some(target);
            }
            // 内容尚未就绪且未超时：保持票据，不将持久化目标覆写为 0。
            return None;
        }

        self.last_known_logical_ratios
            .insert(key.clone(), sanitize_persisted_ratio(current_ratio));
        None
    }

    /// 当某 `ScrollableArea` 的滚动偏移被更新后同步记录到内存快照（若无挂起票据）。
    pub fn record_live_offset(&mut self, area_id: u64, offset: Vec2) {
        if let Some(key) = self.area_id_to_key.get(&area_id).cloned() {
            if !self.pending_tickets.contains_key(&key) {
                self.last_known_offsets
                    .insert(key, PersistedScrollEntry::from_vec2(offset));
            }
        }
    }

    /// 每帧合入 `ScrollableArea` 几何后协调延迟恢复票据与实时偏移记录。
    ///
    /// 返回 `true` 表示本帧已将一张待恢复票据实际落位到 `state`（需要触发重绘）。
    pub fn resolve_frame_area(
        &mut self,
        area: &ScrollableArea,
        desc: &ScrollViewDesc,
        state: &mut ScrollState,
        now_ms: u64,
    ) -> bool {
        let ScrollPersistence::Persist(ref key) = area.persistence else {
            self.area_id_to_key.remove(&area.id);
            return false;
        };

        self.area_id_to_key.insert(area.id, key.clone());

        if let Some(ticket) = self.pending_tickets.get(key) {
            let max_off = desc.max_offset();
            let target = ticket.target_offset;
            let zero_target = target.x <= 0.5 && target.y <= 0.5;
            let axis_satisfied = match area.axis {
                ScrollAxis::Vertical => max_off.y + 0.5 >= target.y && desc.content_size.y > 0.0,
                ScrollAxis::Horizontal => max_off.x + 0.5 >= target.x && desc.content_size.x > 0.0,
                ScrollAxis::Both => {
                    max_off.x + 0.5 >= target.x
                        && max_off.y + 0.5 >= target.y
                        && (desc.content_size.x > 0.0 || desc.content_size.y > 0.0)
                }
            };
            let ready_to_apply =
                zero_target || axis_satisfied || ticket.content_ready || ticket.is_expired(now_ms);
            if ready_to_apply {
                let clamped = desc.clamp_offset(target);
                state.jump_to(desc, clamped);
                self.pending_tickets.remove(key);
                self.last_known_offsets
                    .insert(key.clone(), PersistedScrollEntry::from_vec2(clamped));
                return true;
            }
            // 内容尚未就绪且未超时：保持票据，不将持久化目标覆写为 0。
            return false;
        }

        self.last_known_offsets
            .insert(key.clone(), PersistedScrollEntry::from_vec2(state.offset()));
        false
    }
}
