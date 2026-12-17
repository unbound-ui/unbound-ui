//! 通用四级 UI 状态生命周期作用域与弹窗期望尺寸存储（ADR-0118）。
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
use unbound_widgets::{PersistKey, PersistedReorderLayout, SanitizeConfig};

use crate::persistence::{
    AxisDesiredSize, PersistedPanelStackState, PersistedPopupSize,
    sanitize_persisted_panel_stack_state, sanitize_persisted_reorder_layout,
};

/// 通用四级 UI 状态生命周期作用域（ADR-0118）。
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
    ephemeral: FxHashMap<u64, AxisDesiredSize>,
    /// 作用域级尺寸表（外层键为 `scope_id`，`release_scope` 可 O(1) 级联清理）。
    scoped: FxHashMap<u64, FxHashMap<String, AxisDesiredSize>>,
    /// 进程会话级尺寸表（不参与 `PersistedUiStateSnapshot` 导出）。
    session: FxHashMap<String, AxisDesiredSize>,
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

    /// 读取指定弹窗在对应作用域下已记录的逐轴期望尺寸（已过滤非法浮点与非正值）。
    #[must_use]
    pub fn get(&self, popup_key: u64, scope: &UiStateScope) -> Option<AxisDesiredSize> {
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
                .and_then(|entry| entry.to_axis_desired()),
        };
        candidate.and_then(AxisDesiredSize::validated)
    }

    /// 写入指定弹窗在对应作用域下的逐轴期望尺寸。
    ///
    /// 返回 `true` 表示输入合法且已写入；若为 `UiStateScope::Persistent` 且值实际变化，
    /// 会同步置位持久化脏标并递增版本号。
    pub fn set(&mut self, popup_key: u64, scope: &UiStateScope, size: AxisDesiredSize) -> bool {
        let Some(entry) = PersistedPopupSize::try_from_axis_desired(size) else {
            return false;
        };
        let sanitized = AxisDesiredSize::new(entry.width, entry.height);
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

/// 按四级 [`UiStateScope`] 分层管理控件排序布局覆盖层的纯内存存储（ADR-0125）。
///
/// 严格遵循 Preview vs Commit 隔离与零磁盘 I/O 红线（ADR-0062 / ADR-0118）：
/// - 拖拽 Preview 期仅写入瞬态 `previews`，不污染作用域存储、不置脏标、不递增版本号；
/// - 仅在 Commit / Reset 且目标为 `UiStateScope::Persistent` 且值实际变化时置脏并递增版本号；
/// - 水合（`hydrate_persisted`）自动执行安全清洗，绝不置脏标、绝不递增版本号，并完整保留未挂载孤立键；
/// - `Ephemeral` / `Scoped` / `Session` 与 `previews` 绝不泄漏进 `export_persisted` 快照。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReorderLayoutStore {
    /// 瞬态布局表（按控件节点键索引；控件卸载时自动回收）。
    ephemeral: FxHashMap<u64, PersistedReorderLayout>,
    /// 作用域级布局表（外层键为 `scope_id`，`release_scope` 可 O(1) 级联清理）。
    scoped: FxHashMap<u64, FxHashMap<String, PersistedReorderLayout>>,
    /// 进程会话级布局表（不参与 `PersistedUiStateSnapshot` 导出）。
    session: FxHashMap<String, PersistedReorderLayout>,
    /// 跨重启持久化布局表（导出与水合至 `PersistedUiStateSnapshot::reorder_layouts`）。
    persistent: BTreeMap<PersistKey, PersistedReorderLayout>,
    /// 拖拽 Preview 期瞬态覆盖表（按控件节点键索引，绝不置脏标或进入导出快照）。
    previews: FxHashMap<u64, PersistedReorderLayout>,
    /// 持久化排序布局自上次消费脏标以来是否发生过用户提交或复位变更。
    persistent_dirty: bool,
    /// 持久化排序布局单调递增版本号（仅实际提交或复位变更时递增，水合不递增）。
    persistent_revision: u64,
}

impl ReorderLayoutStore {
    /// 创建空的四级排序布局存储。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 读取指定控件在对应作用域下已提交的排序布局（不含瞬态 Preview）。
    #[must_use]
    pub fn get(&self, widget_key: u64, scope: &UiStateScope) -> Option<&PersistedReorderLayout> {
        match scope {
            UiStateScope::Ephemeral => self.ephemeral.get(&widget_key),
            UiStateScope::Scoped { scope_id, key } => {
                self.scoped.get(scope_id).and_then(|bucket| bucket.get(key))
            }
            UiStateScope::Session(key) => self.session.get(key),
            UiStateScope::Persistent(key) => self.persistent.get(key),
        }
    }

    /// 解析指定控件当帧应渲染的排序布局（拖拽 Preview 期间优先返回 Preview，否则回退已提交状态）。
    #[must_use]
    pub fn resolve(
        &self,
        widget_key: u64,
        scope: &UiStateScope,
    ) -> Option<&PersistedReorderLayout> {
        self.previews
            .get(&widget_key)
            .or_else(|| self.get(widget_key, scope))
    }

    /// 更新拖拽 Preview 态布局（仅更新瞬态内存，绝不写作用域存储、不置脏标、不递增版本号）。
    pub fn set_preview(&mut self, widget_key: u64, layout: PersistedReorderLayout) {
        self.previews.insert(widget_key, layout);
    }

    /// 只读查看指定控件当前活跃的拖拽 Preview 布局。
    #[must_use]
    pub fn preview(&self, widget_key: u64) -> Option<&PersistedReorderLayout> {
        self.previews.get(&widget_key)
    }

    /// 判断指定控件当前是否处于拖拽 Preview 态。
    #[must_use]
    pub fn has_preview(&self, widget_key: u64) -> bool {
        self.previews.contains_key(&widget_key)
    }

    /// 取消并丢弃指定控件的拖拽 Preview 态（例如按 `Esc` 中止拖拽）；
    /// 绝不写作用域存储、不置脏标、不递增版本号。
    pub fn cancel_preview(&mut self, widget_key: u64) -> bool {
        self.previews.remove(&widget_key).is_some()
    }

    /// 将指定控件的拖拽 Preview 态以默认清洗配置一次性提交至目标 `UiStateScope`。
    ///
    /// 返回 `true` 表示存在活跃 Preview 并已触发实际状态变更。
    pub fn commit_preview(&mut self, widget_key: u64, scope: &UiStateScope) -> bool {
        self.commit_preview_with_config(widget_key, scope, &SanitizeConfig::default())
    }

    /// 将指定控件的拖拽 Preview 态按指定 [`SanitizeConfig`] 一次性提交至目标 `UiStateScope`。
    pub fn commit_preview_with_config(
        &mut self,
        widget_key: u64,
        scope: &UiStateScope,
        config: &SanitizeConfig,
    ) -> bool {
        let Some(preview) = self.previews.remove(&widget_key) else {
            return false;
        };
        self.set_with_config(widget_key, scope, preview, config)
    }

    /// 以默认清洗配置提交排序布局至目标 `UiStateScope`（同时清理该控件残留 Preview）。
    ///
    /// 返回 `true` 表示存储内容发生实际变化；仅 `UiStateScope::Persistent` 且发生实际变化时
    /// 置位持久化脏标并递增版本号。
    pub fn set(
        &mut self,
        widget_key: u64,
        scope: &UiStateScope,
        layout: PersistedReorderLayout,
    ) -> bool {
        self.set_with_config(widget_key, scope, layout, &SanitizeConfig::default())
    }

    /// 按指定 [`SanitizeConfig`] 清洗并提交排序布局至目标 `UiStateScope`（同时清理该控件残留 Preview）。
    pub fn set_with_config(
        &mut self,
        widget_key: u64,
        scope: &UiStateScope,
        layout: PersistedReorderLayout,
        config: &SanitizeConfig,
    ) -> bool {
        let _ = self.previews.remove(&widget_key);
        let sanitized = sanitize_persisted_reorder_layout(&layout, config);
        match scope {
            UiStateScope::Ephemeral => {
                let changed = self.ephemeral.get(&widget_key) != Some(&sanitized);
                self.ephemeral.insert(widget_key, sanitized);
                changed
            }
            UiStateScope::Scoped { scope_id, key } => {
                let bucket = self.scoped.entry(*scope_id).or_default();
                let changed = bucket.get(key) != Some(&sanitized);
                bucket.insert(key.clone(), sanitized);
                changed
            }
            UiStateScope::Session(key) => {
                let changed = self.session.get(key) != Some(&sanitized);
                self.session.insert(key.clone(), sanitized);
                changed
            }
            UiStateScope::Persistent(key) => {
                let changed = self.persistent.get(key) != Some(&sanitized);
                self.persistent.insert(key.clone(), sanitized);
                if changed {
                    self.persistent_dirty = true;
                    self.persistent_revision = self.persistent_revision.saturating_add(1);
                }
                changed
            }
        }
    }

    /// 移除指定控件在对应作用域下的排序布局（用于“恢复默认排序”），同时清理残留 Preview。
    ///
    /// 返回 `true` 表示此前存在已提交记录并已移除；仅 `UiStateScope::Persistent` 且实际移除时
    /// 置位持久化脏标并递增版本号。
    pub fn remove(&mut self, widget_key: u64, scope: &UiStateScope) -> bool {
        let _ = self.previews.remove(&widget_key);
        match scope {
            UiStateScope::Ephemeral => self.ephemeral.remove(&widget_key).is_some(),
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

    /// 清理单个控件节点的瞬态布局与未提交 Preview（控件卸载时自动调用）。
    pub fn clear_ephemeral(&mut self, widget_key: u64) -> bool {
        let removed_ephemeral = self.ephemeral.remove(&widget_key).is_some();
        let removed_preview = self.previews.remove(&widget_key).is_some();
        removed_ephemeral || removed_preview
    }

    /// 级联释放指定 `scope_id` 关联的全部 `UiStateScope::Scoped` 排序布局条目，返回清理条目数。
    pub fn release_scope(&mut self, scope_id: u64) -> usize {
        self.scoped
            .remove(&scope_id)
            .map_or(0, |bucket| bucket.len())
    }

    /// 导出全部 `UiStateScope::Persistent` 排序布局条目。
    ///
    /// - 严禁包含 `Ephemeral` / `Scoped` / `Session` 与 `previews`；
    /// - 完整保留所有尚未挂载或已卸载的孤立 `PersistKey`（插件重装后可自动归位）。
    #[must_use]
    pub fn export_persisted(&self) -> BTreeMap<PersistKey, PersistedReorderLayout> {
        self.persistent.clone()
    }

    /// 以默认清洗配置从快照水合持久化排序布局表。
    ///
    /// 水合过程自动执行安全清洗（超限嵌套平铺提级、去重、防环、`<= 128` 用户节点截断、
    /// 控制字符剥离与空标题回退），且**绝不置脏标、绝不递增 `persistent_revision`**。
    pub fn hydrate_persisted(&mut self, entries: &BTreeMap<PersistKey, PersistedReorderLayout>) {
        self.hydrate_persisted_with(entries, &SanitizeConfig::default());
    }

    /// 按指定 [`SanitizeConfig`] 从快照水合持久化排序布局表（零脏标、不递增 `persistent_revision`）。
    pub fn hydrate_persisted_with(
        &mut self,
        entries: &BTreeMap<PersistKey, PersistedReorderLayout>,
        config: &SanitizeConfig,
    ) {
        self.persistent.clear();
        for (key, layout) in entries {
            let sanitized = sanitize_persisted_reorder_layout(layout, config);
            self.persistent.insert(key.clone(), sanitized);
        }
        self.persistent_dirty = false;
    }

    /// 清空全部持久化排序布局记录（供宿主 `ResetScope::All` 场景使用）。
    ///
    /// 若此前存在至少一条记录，返回 `true` 并置位持久化脏标、递增版本号。
    pub fn clear_all_persistent(&mut self) -> bool {
        if self.persistent.is_empty() {
            return false;
        }
        self.persistent.clear();
        self.persistent_dirty = true;
        self.persistent_revision = self.persistent_revision.saturating_add(1);
        true
    }

    /// 查询持久化排序布局是否存在尚未消费的变更脏标。
    #[must_use]
    pub const fn is_persistent_dirty(&self) -> bool {
        self.persistent_dirty
    }

    /// 消费并返回持久化排序布局脏标（读取后重置为 `false`）。
    #[must_use]
    pub fn take_persistent_dirty(&mut self) -> bool {
        core::mem::replace(&mut self.persistent_dirty, false)
    }

    /// 显式清除持久化排序布局脏标。
    pub fn clear_persistent_dirty(&mut self) {
        self.persistent_dirty = false;
    }

    /// 返回持久化排序布局单调递增版本号。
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

    /// 返回当前活跃 Preview 条目数量。
    #[must_use]
    pub fn preview_len(&self) -> usize {
        self.previews.len()
    }
}

/// 按四级 [`UiStateScope`] 分层管理垂直可折叠面板栈状态的纯内存存储（ADR-0141）。
///
/// 严格遵循 Preview vs Commit 隔离与零磁盘 I/O 红线（ADR-0062 / ADR-0118 / ADR-0125）：
/// - 拖拽 Preview 期与 `Esc` 取消绝不写入本存储、绝不置脏标、绝不递增版本号；
/// - 仅在已提交变更且目标为 `UiStateScope::Persistent` 且值实际变化时置脏并递增版本号；
/// - 水合（`hydrate_persisted`）自动执行安全清洗，绝不置脏标、绝不递增版本号，并保留未挂载孤立键；
/// - `Ephemeral` / `Scoped` / `Session` 绝不泄漏进 `export_persisted` 快照。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PanelStackStore {
    /// 瞬态面板栈状态表（按容器节点键索引；卸载时自动回收）。
    ephemeral: FxHashMap<u64, PersistedPanelStackState>,
    /// 作用域级面板栈状态表（外层键为 `scope_id`，`release_scope` 可 O(1) 级联清理）。
    scoped: FxHashMap<u64, FxHashMap<String, PersistedPanelStackState>>,
    /// 进程会话级面板栈状态表（不参与 `PersistedUiStateSnapshot` 导出）。
    session: FxHashMap<String, PersistedPanelStackState>,
    /// 跨重启持久化面板栈状态表（导出与水合至 `PersistedUiStateSnapshot::panel_stacks`）。
    persistent: BTreeMap<PersistKey, PersistedPanelStackState>,
    /// 持久化面板栈状态自上次消费脏标以来是否发生过用户提交变更。
    persistent_dirty: bool,
    /// 持久化面板栈状态单调递增版本号（仅实际提交或复位变更时递增，水合不递增）。
    persistent_revision: u64,
    /// 水合代际计数（每次 `hydrate_persisted` 递增，驱动已挂载面板栈重新同步快照而不置脏）。
    hydration_generation: u64,
}

impl PanelStackStore {
    /// 创建空的四级面板栈状态存储。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 读取指定面板栈在对应作用域下已提交的强类型持久化状态。
    #[must_use]
    pub fn get(&self, widget_key: u64, scope: &UiStateScope) -> Option<&PersistedPanelStackState> {
        match scope {
            UiStateScope::Ephemeral => self.ephemeral.get(&widget_key),
            UiStateScope::Scoped { scope_id, key } => {
                self.scoped.get(scope_id).and_then(|bucket| bucket.get(key))
            }
            UiStateScope::Session(key) => self.session.get(key),
            UiStateScope::Persistent(key) => self.persistent.get(key),
        }
    }

    /// 清洗并提交面板栈状态至目标 `UiStateScope`。
    ///
    /// 返回 `true` 表示存储内容发生实际变化；仅 `UiStateScope::Persistent` 且发生实际变化时
    /// 置位持久化脏标并递增版本号。
    pub fn set(
        &mut self,
        widget_key: u64,
        scope: &UiStateScope,
        state: PersistedPanelStackState,
    ) -> bool {
        let sanitized = sanitize_persisted_panel_stack_state(&state);
        match scope {
            UiStateScope::Ephemeral => {
                let changed = self.ephemeral.get(&widget_key) != Some(&sanitized);
                self.ephemeral.insert(widget_key, sanitized);
                changed
            }
            UiStateScope::Scoped { scope_id, key } => {
                let bucket = self.scoped.entry(*scope_id).or_default();
                let changed = bucket.get(key) != Some(&sanitized);
                bucket.insert(key.clone(), sanitized);
                changed
            }
            UiStateScope::Session(key) => {
                let changed = self.session.get(key) != Some(&sanitized);
                self.session.insert(key.clone(), sanitized);
                changed
            }
            UiStateScope::Persistent(key) => {
                let changed = self.persistent.get(key) != Some(&sanitized);
                self.persistent.insert(key.clone(), sanitized);
                if changed {
                    self.persistent_dirty = true;
                    self.persistent_revision = self.persistent_revision.saturating_add(1);
                }
                changed
            }
        }
    }

    /// 移除指定面板栈在对应作用域下的状态记录。
    pub fn remove(&mut self, widget_key: u64, scope: &UiStateScope) -> bool {
        match scope {
            UiStateScope::Ephemeral => self.ephemeral.remove(&widget_key).is_some(),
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

    /// 清理单个面板栈节点的瞬态状态记录（卸载时自动调用）。
    pub fn clear_ephemeral(&mut self, widget_key: u64) -> bool {
        self.ephemeral.remove(&widget_key).is_some()
    }

    /// 级联释放指定 `scope_id` 关联的全部 `UiStateScope::Scoped` 面板栈状态条目。
    pub fn release_scope(&mut self, scope_id: u64) -> usize {
        self.scoped
            .remove(&scope_id)
            .map_or(0, |bucket| bucket.len())
    }

    /// 导出全部 `UiStateScope::Persistent` 面板栈条目（不含瞬态/作用域/会话条目，保留未挂载孤立键）。
    #[must_use]
    pub fn export_persisted(&self) -> BTreeMap<PersistKey, PersistedPanelStackState> {
        self.persistent.clone()
    }

    /// 从快照水合持久化面板栈状态表（自动安全清洗，绝不置脏标、绝不递增 `persistent_revision`）。
    pub fn hydrate_persisted(&mut self, entries: &BTreeMap<PersistKey, PersistedPanelStackState>) {
        self.persistent.clear();
        for (key, state) in entries {
            self.persistent
                .insert(key.clone(), sanitize_persisted_panel_stack_state(state));
        }
        self.persistent_dirty = false;
        self.hydration_generation = self.hydration_generation.saturating_add(1);
    }

    /// 清空全部持久化面板栈记录（供宿主 `ResetScope::All` 场景使用）。
    pub fn clear_all_persistent(&mut self) -> bool {
        if self.persistent.is_empty() {
            return false;
        }
        self.persistent.clear();
        self.persistent_dirty = true;
        self.persistent_revision = self.persistent_revision.saturating_add(1);
        self.hydration_generation = self.hydration_generation.saturating_add(1);
        true
    }

    /// 查询持久化面板栈状态是否存在尚未消费的变更脏标。
    #[must_use]
    pub const fn is_persistent_dirty(&self) -> bool {
        self.persistent_dirty
    }

    /// 消费并返回持久化面板栈状态脏标（读取后重置为 `false`）。
    #[must_use]
    pub fn take_persistent_dirty(&mut self) -> bool {
        core::mem::replace(&mut self.persistent_dirty, false)
    }

    /// 显式清除持久化面板栈状态脏标。
    pub fn clear_persistent_dirty(&mut self) {
        self.persistent_dirty = false;
    }

    /// 返回持久化面板栈状态单调递增版本号。
    #[must_use]
    pub const fn persistent_revision(&self) -> u64 {
        self.persistent_revision
    }

    /// 返回当前水合代际号。
    #[must_use]
    pub const fn hydration_generation(&self) -> u64 {
        self.hydration_generation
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
