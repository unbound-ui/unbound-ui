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
    PersistKey, ScrollAxis, ScrollPersistence, ScrollState, ScrollViewDesc, ScrollableArea,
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
