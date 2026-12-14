//! 通用四级 UI 状态生命周期作用域与弹窗期望尺寸存储（ADR-0113）。
//!
//! 严格遵循零磁盘 I/O 红线（ADR-0062）：
//! - `Ephemeral`：关闭即失，仅单次打开会话内可调整；
//! - `Scoped { scope_id, key }`：跟随 `ScopedFreeze` 作用域（如 Tab / Document）存活，
//!   在 `WidgetStateStore::release_scope(scope_id)` 时自动级联 GC；
//! - `Session(String)`：进程级内存态，跨弹窗开关与跨 Tab 保留，不进入持久化快照；
//! - `Persistent(PersistKey)`：跨重启持久化态，仅此层级纳入 `PersistedUiStateSnapshot`。

#![forbid(unsafe_op_in_unsafe_fn)]

use std::collections::BTreeMap;

use rustc_hash::FxHashMap;
use unbound_math::Vec2;
use unbound_widgets::PersistKey;

use crate::persistence::PersistedPopupSize;

/// 通用四级 UI 状态生命周期作用域（ADR-0113）。
///
/// 作为弹窗尺寸及未来 `SplitPane`、`Drawer`、筛选面板等控件的统一状态作用域底座，
/// 强制调用方显式声明生命周期语义，避免隐式全局污染或意外持久化。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum UiStateScope {
    /// 瞬态：关闭即失，仅单次打开会话内可调整。
    Ephemeral,
    /// 作用域级：跟随 `ScopedFreeze` 作用域（如 Tab / Document）存活，
    /// 关闭再开保留，调用 `WidgetStateStore::release_scope(scope_id)` 时自动级联清理。
    Scoped {
        /// 关联的 `WidgetStateStore` / `ScopedFreeze` 作用域标识。
        scope_id: u64,
        /// 作用域内稳定的逻辑状态键。
        key: String,
    },
    /// 进程会话级：本次进程生命周期内有效，跨开关与跨 Tab 保留，不参与持久化快照序列化。
    Session(String),
    /// 跨重启持久化级：纳入 `PersistedUiStateSnapshot` 导出与水合（严守零磁盘 I/O 红线）。
    Persistent(PersistKey),
}

impl UiStateScope {
    /// 构造作用域级生命周期策略。
    #[must_use]
    pub fn scoped(scope_id: u64, key: impl Into<String>) -> Self {
        Self::Scoped {
            scope_id,
            key: key.into(),
        }
    }

    /// 构造进程会话级生命周期策略。
    #[must_use]
    pub fn session(key: impl Into<String>) -> Self {
        Self::Session(key.into())
    }

    /// 构造跨重启持久化级生命周期策略。
    #[must_use]
    pub fn persistent(key: impl Into<PersistKey>) -> Self {
        Self::Persistent(key.into())
    }

    /// 是否为瞬态作用域。
    #[must_use]
    pub const fn is_ephemeral(&self) -> bool {
        matches!(self, Self::Ephemeral)
    }

    /// 是否为作用域级生命周期。
    #[must_use]
    pub const fn is_scoped(&self) -> bool {
        matches!(self, Self::Scoped { .. })
    }

    /// 是否为进程会话级生命周期。
    #[must_use]
    pub const fn is_session(&self) -> bool {
        matches!(self, Self::Session(_))
    }

    /// 是否为跨重启持久化级生命周期。
    #[must_use]
    pub const fn is_persistent(&self) -> bool {
        matches!(self, Self::Persistent(_))
    }

    /// 若为 `Scoped`，返回关联的作用域标识。
    #[must_use]
    pub const fn scope_id(&self) -> Option<u64> {
        match self {
            Self::Scoped { scope_id, .. } => Some(*scope_id),
            Self::Ephemeral | Self::Session(_) | Self::Persistent(_) => None,
        }
    }

    /// 若为 `Persistent`，返回其稳定持久化键引用。
    #[must_use]
    pub const fn persist_key(&self) -> Option<&PersistKey> {
        match self {
            Self::Persistent(key) => Some(key),
            Self::Ephemeral | Self::Scoped { .. } | Self::Session(_) => None,
        }
    }
}

/// 按四级 [`UiStateScope`] 分层管理弹窗期望尺寸（`desired_size`）的纯内存存储。
///
/// 仅存储用户主动调整后的逻辑像素期望尺寸，不存储单帧经视口安全区或避让收缩后的
/// `effective_size`，确保主窗口临时缩小不会污染用户偏好。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PopupSizeStore {
    /// 瞬态尺寸表（按弹窗节点键索引；弹窗卸载或关闭时自动回收）。
    ephemeral: FxHashMap<u64, Vec2>,
    /// 作用域级尺寸表（外层键为 `scope_id`，`release_scope` 可 O(1) 级联清理）。
    scoped: FxHashMap<u64, FxHashMap<String, Vec2>>,
    /// 进程会话级尺寸表（不参与 `PersistedUiStateSnapshot` 导出）。
    session: FxHashMap<String, Vec2>,
    /// 跨重启持久化尺寸表（导出与水合至 `PersistedUiStateSnapshot::popup_sizes`）。
    persistent: BTreeMap<PersistKey, PersistedPopupSize>,
    /// 持久化尺寸自上次消费脏标以来是否发生过用户变更（提交缩放或双击复位）。
    persistent_dirty: bool,
    /// 持久化尺寸单调递增版本号（每次实际变更递增，供宿主防抖落盘与跨窗合并）。
    persistent_revision: u64,
}

impl PopupSizeStore {
    /// 创建空的四级弹窗尺寸存储。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 读取指定弹窗在对应作用域下已记录的期望尺寸（已过滤非法浮点与非正值）。
    #[must_use]
    pub fn get(&self, popup_key: u64, scope: &UiStateScope) -> Option<Vec2> {
        let candidate = match scope {
            UiStateScope::Ephemeral => self.ephemeral.get(&popup_key).copied(),
            UiStateScope::Scoped { scope_id, key } => self
                .scoped
                .get(scope_id)
                .and_then(|bucket| bucket.get(key))
                .copied(),
            UiStateScope::Session(key) => self.session.get(key).copied(),
            UiStateScope::Persistent(key) => self
                .persistent
                .get(key)
                .and_then(|entry| entry.to_sanitized_vec2()),
        };
        candidate.filter(|size| is_valid_popup_size(*size))
    }

    /// 写入指定弹窗在对应作用域下的期望尺寸。
    ///
    /// 返回 `true` 表示输入合法且已写入；若为 `UiStateScope::Persistent` 且值实际变化，
    /// 会同步置位持久化脏标并递增版本号。
    pub fn set(&mut self, popup_key: u64, scope: &UiStateScope, size: Vec2) -> bool {
        let Some(entry) = PersistedPopupSize::try_from_vec2(size) else {
            return false;
        };
        let sanitized = Vec2::new(entry.width, entry.height);
        match scope {
            UiStateScope::Ephemeral => {
                self.ephemeral.insert(popup_key, sanitized);
            }
            UiStateScope::Scoped { scope_id, key } => {
                self.scoped
                    .entry(*scope_id)
                    .or_default()
                    .insert(key.clone(), sanitized);
            }
            UiStateScope::Session(key) => {
                self.session.insert(key.clone(), sanitized);
            }
            UiStateScope::Persistent(key) => {
                let changed = self.persistent.get(key).copied() != Some(entry);
                self.persistent.insert(key.clone(), entry);
                if changed {
                    self.persistent_dirty = true;
                    self.persistent_revision = self.persistent_revision.saturating_add(1);
                }
            }
        }
        true
    }

    /// 移除指定弹窗在对应作用域下的期望尺寸（用于双击边缘/角点复位默认尺寸）。
    ///
    /// 返回 `true` 表示此前存在记录并已移除；若为 `UiStateScope::Persistent` 且实际移除，
    /// 会同步置位持久化脏标并递增版本号。
    pub fn remove(&mut self, popup_key: u64, scope: &UiStateScope) -> bool {
        match scope {
            UiStateScope::Ephemeral => self.ephemeral.remove(&popup_key).is_some(),
            UiStateScope::Scoped { scope_id, key } => {
                let removed = self
                    .scoped
                    .get_mut(scope_id)
                    .is_some_and(|bucket| bucket.remove(key).is_some());
                if self.scoped.get(scope_id).is_some_and(FxHashMap::is_empty) {
                    self.scoped.remove(scope_id);
                }
                removed
            }
            UiStateScope::Session(key) => self.session.remove(key).is_some(),
            UiStateScope::Persistent(key) => {
                let removed = self.persistent.remove(key).is_some();
                if removed {
                    self.persistent_dirty = true;
                    self.persistent_revision = self.persistent_revision.saturating_add(1);
                }
                removed
            }
        }
    }

    /// 清理单个弹窗节点的瞬态尺寸记录（弹窗关闭或卸载时调用）。
    pub fn clear_ephemeral(&mut self, popup_key: u64) -> bool {
        self.ephemeral.remove(&popup_key).is_some()
    }

    /// 级联释放指定 `scope_id` 关联的全部 `UiStateScope::Scoped` 尺寸条目，返回清理条目数。
    pub fn release_scope(&mut self, scope_id: u64) -> usize {
        self.scoped
            .remove(&scope_id)
            .map_or(0, |bucket| bucket.len())
    }

    /// 导出全部 `UiStateScope::Persistent` 条目（严禁包含 `Ephemeral` / `Scoped` / `Session`）。
    #[must_use]
    pub fn export_persisted(&self) -> BTreeMap<PersistKey, PersistedPopupSize> {
        self.persistent
            .iter()
            .filter(|(_, entry)| entry.is_valid())
            .map(|(k, v)| (k.clone(), *v))
            .collect()
    }

    /// 从快照水合持久化弹窗尺寸表（自动过滤 `NaN`/`Inf`/非正数；水合本身不触发用户变更脏标）。
    pub fn hydrate_persisted(&mut self, entries: &BTreeMap<PersistKey, PersistedPopupSize>) {
        self.persistent.clear();
        for (key, &entry) in entries {
            if entry.is_valid() {
                self.persistent.insert(key.clone(), entry);
            }
        }
        self.persistent_dirty = false;
    }

    /// 清空全部持久化弹窗尺寸记录（供宿主 `ResetScope::All` 场景使用）。
    ///
    /// 若此前存在至少一条记录，返回 `true` 并置位持久化脏标。
    pub fn clear_all_persistent(&mut self) -> bool {
        if self.persistent.is_empty() {
            return false;
        }
        self.persistent.clear();
        self.persistent_dirty = true;
        self.persistent_revision = self.persistent_revision.saturating_add(1);
        true
    }

    /// 查询持久化弹窗尺寸是否存在尚未消费的变更脏标。
    #[must_use]
    pub const fn is_persistent_dirty(&self) -> bool {
        self.persistent_dirty
    }

    /// 消费并返回持久化弹窗尺寸脏标（读取后重置为 `false`）。
    #[must_use]
    pub fn take_persistent_dirty(&mut self) -> bool {
        core::mem::replace(&mut self.persistent_dirty, false)
    }

    /// 显式清除持久化弹窗尺寸脏标。
    pub fn clear_persistent_dirty(&mut self) {
        self.persistent_dirty = false;
    }

    /// 返回持久化弹窗尺寸单调递增版本号。
    #[must_use]
    pub const fn persistent_revision(&self) -> u64 {
        self.persistent_revision
    }

    /// 返回指定 `scope_id` 下当前持有的 `Scoped` 条目数。
    #[must_use]
    pub fn scoped_entry_count(&self, scope_id: u64) -> usize {
        self.scoped.get(&scope_id).map_or(0, FxHashMap::len)
    }

    /// 返回当前瞬态条目数量。
    #[must_use]
    pub fn ephemeral_len(&self) -> usize {
        self.ephemeral.len()
    }

    /// 返回当前进程会话级条目数量。
    #[must_use]
    pub fn session_len(&self) -> usize {
        self.session.len()
    }

    /// 返回当前持久化条目数量。
    #[must_use]
    pub fn persistent_len(&self) -> usize {
        self.persistent.len()
    }
}

/// 校验逻辑像素尺寸是否为有限正数。
#[inline]
#[must_use]
pub(crate) fn is_valid_popup_size(size: Vec2) -> bool {
    size.x.is_finite() && size.y.is_finite() && size.x > 0.0 && size.y > 0.0
}
