//! lang-allow: 中文注释与文档
//! 表单状态绑定系统：支持声明期绑定与运行时事件突变双向同步。

use rustc_hash::{FxHashMap, FxHashSet};
use std::any::Any;

/// 表单控件传递的值枚举。
#[derive(Debug, Clone, PartialEq)]
pub enum WidgetValue {
    Text(String),
    Float(f32),
    Bool(bool),
    Index(usize),
}

impl WidgetValue {
    #[must_use]
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(s) => Some(s.as_str()),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_float(&self) -> Option<f32> {
        match self {
            Self::Float(v) => Some(*v),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_index(&self) -> Option<usize> {
        match self {
            Self::Index(i) => Some(*i),
            _ => None,
        }
    }
}

/// 单个受控表单节点的显式代际同步基线快照。
///
/// 仅在节点处于挂载态时驻留于 [`FormBindingStore`]；节点卸载时自动清除。
#[derive(Debug, Clone, PartialEq)]
pub struct BoundSyncState {
    /// 最近一次被接纳的模型变更代际号（单调递增）。
    pub revision: u64,
    /// 最近一次对齐至控件状态的模型值或本地交互值快照。
    pub value: WidgetValue,
}

impl BoundSyncState {
    /// 构造指定代际号与值快照的同步基线。
    #[must_use]
    pub const fn new(revision: u64, value: WidgetValue) -> Self {
        Self { revision, value }
    }
}

/// 读方向代际同步（模型 → 已挂载控件）的执行结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncOutcome {
    /// 节点当前未挂载：绝不预写基线，不修改控件状态。
    SkippedUnmounted,
    /// 节点首次挂载：已建立初始基线，应以模型当前值初始化控件状态（零反向事件发射）。
    Initialized,
    /// 模型 `revision` 严格递增且值发生变化：已推进基线，应回写已挂载控件状态。
    Updated,
    /// 同代际、旧代际，或 `revision` 递增但值未发生变化：保持控件当前草稿态不变。
    Unchanged,
}

impl SyncOutcome {
    /// 是否需要将模型值写入已挂载控件状态（首次挂载初始化或新代际值变化更新）。
    #[must_use]
    pub const fn should_apply_to_widget(self) -> bool {
        matches!(self, Self::Initialized | Self::Updated)
    }
}

/// 类型擦除的状态突变器闭包。
pub type FormMutator = Box<dyn FnMut(&mut dyn Any, &WidgetValue)>;

/// 类型擦除的滑块 Action 派生闭包：将最新滑块浮点值映射为强类型 Action 并写入状态池。
pub type SliderActionBinder = Box<dyn Fn(f32, &mut crate::WidgetStateStore)>;

/// 表单双向绑定存储：记录节点键（`u64`）到对应状态突变器与代际同步基线的映射。
#[derive(Default)]
pub struct FormBindingStore {
    bindings: FxHashMap<u64, FormMutator>,
    commit_bindings: FxHashMap<u64, FormMutator>,
    slider_action_bindings: FxHashMap<u64, SliderActionBinder>,
    sync_states: FxHashMap<u64, BoundSyncState>,
    mutation_seq: u64,
}

impl FormBindingStore {
    #[must_use]
    pub fn new() -> Self {
        Self {
            bindings: FxHashMap::default(),
            commit_bindings: FxHashMap::default(),
            slider_action_bindings: FxHashMap::default(),
            sync_states: FxHashMap::default(),
            mutation_seq: 0,
        }
    }

    /// 返回表单绑定表的单调递增变更序号（用于记忆化非纯副作用检测）。
    #[must_use]
    pub(crate) const fn mutation_seq(&self) -> u64 {
        self.mutation_seq
    }

    /// 清空本帧注册的突变器绑定（含实时变更与提交绑定）。
    ///
    /// 保留 `sync_states` 代际基线，以免每帧重建视图前清空突变器时丢失已挂载控件的基线；
    /// 节点真卸载时请调用 [`Self::retain_mounted`] / [`Self::retain_mounted_keys`] /
    /// [`Self::remove_sync_state`] 清除基线，彻底重置请调用 [`Self::clear_all`]。
    pub fn clear(&mut self) {
        self.bindings.clear();
        self.commit_bindings.clear();
        self.slider_action_bindings.clear();
    }

    /// 仅清空全部受控同步基线快照。
    pub fn clear_sync_states(&mut self) {
        if !self.sync_states.is_empty() {
            self.sync_states.clear();
            self.mutation_seq = self.mutation_seq.wrapping_add(1);
        }
    }

    /// 清空全部绑定与全部受控同步基线快照。
    pub fn clear_all(&mut self) {
        self.clear();
        self.clear_sync_states();
    }

    /// 查询指定节点键当前的受控同步基线快照。
    #[must_use]
    pub fn sync_state(&self, key: u64) -> Option<&BoundSyncState> {
        self.sync_states.get(&key)
    }

    /// 返回当前驻留的受控同步基线数量。
    #[must_use]
    pub fn sync_state_count(&self) -> usize {
        self.sync_states.len()
    }

    /// 主动移除指定节点键的同步基线快照。
    pub fn remove_sync_state(&mut self, key: u64) -> Option<BoundSyncState> {
        let removed = self.sync_states.remove(&key);
        if removed.is_some() {
            self.mutation_seq = self.mutation_seq.wrapping_add(1);
        }
        removed
    }

    /// 仅保留仍处于挂载态的节点同步基线，自动清除已卸载节点的基线，返回被清除数量。
    pub fn retain_mounted(&mut self, mut is_mounted: impl FnMut(u64) -> bool) -> usize {
        let before = self.sync_states.len();
        self.sync_states.retain(|key, _| is_mounted(*key));
        let removed = before.saturating_sub(self.sync_states.len());
        if removed > 0 {
            self.mutation_seq = self.mutation_seq.wrapping_add(1);
        }
        removed
    }

    /// 仅保留存在于 `mounted_keys` 集合中的节点同步基线，返回被清除数量。
    pub fn retain_mounted_keys(&mut self, mounted_keys: &FxHashSet<u64>) -> usize {
        self.retain_mounted(|key| mounted_keys.contains(&key))
    }

    /// 执行带显式 `revision` 代际的读方向同步（模型 → 已挂载控件）。
    ///
    /// 严格维护四条核心不变量：
    /// 1. `is_mounted == false` 时绝不预写基线，返回 [`SyncOutcome::SkippedUnmounted`]；
    ///    节点从树卸载时经 [`Self::retain_mounted`] / [`Self::remove_sync_state`] 自动清除基线。
    /// 2. 节点首次挂载（尚无基线）时以 `(revision, value)` 建立初始基线并返回
    ///    [`SyncOutcome::Initialized`]，绝不触发反向 `FormMutator`。
    /// 3. 仅当 `revision > baseline.revision` 且 `value != baseline.value` 时才推进基线并
    ///    返回 [`SyncOutcome::Updated`]；同代际或旧代际绝不覆盖用户正在编辑的草稿态。
    /// 4. 本方法绝不触发任何反向突变器，仅真实用户交互可通过
    ///    [`Self::apply_user_interaction`] / [`Self::apply_user_commit`] / [`Self::apply`] 反向发射。
    pub fn sync_bound_value(
        &mut self,
        key: u64,
        value: WidgetValue,
        revision: u64,
        is_mounted: bool,
    ) -> SyncOutcome {
        if !is_mounted {
            return SyncOutcome::SkippedUnmounted;
        }

        if let Some(baseline) = self.sync_states.get_mut(&key) {
            if revision <= baseline.revision {
                return SyncOutcome::Unchanged;
            }
            // 值未变化时仍推进代际水位，避免旧代际回流，但返回 Unchanged 保护本地草稿态。
            baseline.revision = revision;
            if baseline.value == value {
                SyncOutcome::Unchanged
            } else {
                baseline.value = value;
                self.mutation_seq = self.mutation_seq.wrapping_add(1);
                SyncOutcome::Updated
            }
        } else {
            self.sync_states
                .insert(key, BoundSyncState::new(revision, value));
            self.mutation_seq = self.mutation_seq.wrapping_add(1);
            SyncOutcome::Initialized
        }
    }

    /// 文本框读方向代际同步快捷入口（未挂载时零字符串分配）。
    pub fn sync_bound_text(
        &mut self,
        key: u64,
        value: &str,
        revision: u64,
        is_mounted: bool,
    ) -> SyncOutcome {
        if !is_mounted {
            return SyncOutcome::SkippedUnmounted;
        }
        self.sync_bound_value(key, WidgetValue::Text(value.to_owned()), revision, true)
    }

    /// 滑块读方向代际同步快捷入口。
    pub fn sync_bound_slider(
        &mut self,
        key: u64,
        value: f32,
        revision: u64,
        is_mounted: bool,
    ) -> SyncOutcome {
        self.sync_bound_value(key, WidgetValue::Float(value), revision, is_mounted)
    }

    /// 开关读方向代际同步快捷入口。
    pub fn sync_bound_switch(
        &mut self,
        key: u64,
        value: bool,
        revision: u64,
        is_mounted: bool,
    ) -> SyncOutcome {
        self.sync_bound_value(key, WidgetValue::Bool(value), revision, is_mounted)
    }

    /// 下拉选择框读方向代际同步快捷入口。
    pub fn sync_bound_select(
        &mut self,
        key: u64,
        value: usize,
        revision: u64,
        is_mounted: bool,
    ) -> SyncOutcome {
        self.sync_bound_value(key, WidgetValue::Index(value), revision, is_mounted)
    }

    /// 检查指定键是否注册了提交绑定（`on_commit`）。
    #[must_use]
    pub fn contains_commit(&self, key: u64) -> bool {
        self.commit_bindings.contains_key(&key)
    }

    /// 注册一个通用的提交突变器（在 Enter、有变更失焦或对话框回填完成时触发）。
    pub fn insert_commit(&mut self, key: u64, mutator: FormMutator) {
        self.mutation_seq = self.mutation_seq.wrapping_add(1);
        self.commit_bindings.insert(key, mutator);
    }

    /// 注册文本框提交绑定（`on_commit`）。
    pub fn insert_text_commit<S: 'static>(
        &mut self,
        key: u64,
        mut setter: impl FnMut(&mut S, &str) + 'static,
    ) {
        self.insert_commit(
            key,
            Box::new(move |any_state: &mut dyn Any, val: &WidgetValue| {
                if let Some(state) = any_state.downcast_mut::<S>() {
                    if let Some(text) = val.as_text() {
                        setter(state, text);
                    }
                }
            }),
        );
    }

    /// 检查指定键是否注册了表单绑定。
    #[must_use]
    pub fn contains(&self, key: u64) -> bool {
        self.bindings.contains_key(&key)
    }

    /// 注册一个通用的表单突变器。
    pub fn insert(&mut self, key: u64, mutator: FormMutator) {
        self.mutation_seq = self.mutation_seq.wrapping_add(1);
        self.bindings.insert(key, mutator);
    }

    /// 注册文本框输入绑定。
    pub fn insert_text<S: 'static>(
        &mut self,
        key: u64,
        mut setter: impl FnMut(&mut S, &str) + 'static,
    ) {
        self.insert(
            key,
            Box::new(move |any_state: &mut dyn Any, val: &WidgetValue| {
                if let Some(state) = any_state.downcast_mut::<S>() {
                    if let Some(text) = val.as_text() {
                        setter(state, text);
                    }
                }
            }),
        );
    }

    /// 检查指定键是否注册了滑块 Action 派生绑定。
    #[must_use]
    pub fn contains_slider_action(&self, key: u64) -> bool {
        self.slider_action_bindings.contains_key(&key)
    }

    /// 注册滑块 Action 派生绑定（每次滑块值变更时以最新 `f32` 更新节点上的强类型 Action）。
    pub fn insert_slider_action<A: Clone + Send + Sync + 'static>(
        &mut self,
        key: u64,
        action_fn: impl Fn(f32) -> A + 'static,
    ) {
        self.mutation_seq = self.mutation_seq.wrapping_add(1);
        self.slider_action_bindings.insert(
            key,
            Box::new(move |val: f32, store: &mut crate::WidgetStateStore| {
                store.insert_state(key, action_fn(val));
            }),
        );
    }

    /// 执行指定键的滑块 Action 派生绑定，将最新强类型 Action 写入控件状态池。
    pub fn apply_slider_action(
        &self,
        key: u64,
        val: f32,
        store: &mut crate::WidgetStateStore,
    ) -> bool {
        if let Some(binder) = self.slider_action_bindings.get(&key) {
            binder(val, store);
            true
        } else {
            false
        }
    }

    /// 注册滑块浮点值绑定。
    pub fn insert_slider<S: 'static>(
        &mut self,
        key: u64,
        mut setter: impl FnMut(&mut S, f32) + 'static,
    ) {
        self.insert(
            key,
            Box::new(move |any_state: &mut dyn Any, val: &WidgetValue| {
                if let Some(state) = any_state.downcast_mut::<S>() {
                    if let Some(v) = val.as_float() {
                        setter(state, v);
                    }
                }
            }),
        );
    }

    /// 注册开关布尔值绑定。
    pub fn insert_switch<S: 'static>(
        &mut self,
        key: u64,
        mut setter: impl FnMut(&mut S, bool) + 'static,
    ) {
        self.insert(
            key,
            Box::new(move |any_state: &mut dyn Any, val: &WidgetValue| {
                if let Some(state) = any_state.downcast_mut::<S>() {
                    if let Some(b) = val.as_bool() {
                        setter(state, b);
                    }
                }
            }),
        );
    }

    /// 注册下拉选择框索引选择绑定。
    pub fn insert_select<S: 'static>(
        &mut self,
        key: u64,
        mut setter: impl FnMut(&mut S, usize) + 'static,
    ) {
        self.insert(
            key,
            Box::new(move |any_state: &mut dyn Any, val: &WidgetValue| {
                if let Some(state) = any_state.downcast_mut::<S>() {
                    if let Some(idx) = val.as_index() {
                        setter(state, idx);
                    }
                }
            }),
        );
    }

    /// 应用指定键的绑定，将新值突变写回应用状态。
    pub fn apply(&mut self, key: u64, state: &mut dyn Any, val: &WidgetValue) -> bool {
        if let Some(mutator) = self.bindings.get_mut(&key) {
            mutator(state, val);
            true
        } else {
            false
        }
    }

    /// 应用指定键的提交绑定（`on_commit`），将规范化后的最终值写回应用状态。
    pub fn apply_commit(&mut self, key: u64, state: &mut dyn Any, val: &WidgetValue) -> bool {
        if let Some(mutator) = self.commit_bindings.get_mut(&key) {
            mutator(state, val);
            true
        } else {
            false
        }
    }

    /// 仅在真实用户交互发生时反向发射突变器，并同步更新当前基线值以防同代际回环。
    pub fn apply_user_interaction(
        &mut self,
        key: u64,
        state: &mut dyn Any,
        val: &WidgetValue,
    ) -> bool {
        if let Some(baseline) = self.sync_states.get_mut(&key) {
            baseline.value = val.clone();
        }
        self.apply(key, state, val)
    }

    /// 仅在真实用户提交交互发生时反向发射 `on_commit` 突变器，并同步更新当前基线值。
    pub fn apply_user_commit(&mut self, key: u64, state: &mut dyn Any, val: &WidgetValue) -> bool {
        if let Some(baseline) = self.sync_states.get_mut(&key) {
            baseline.value = val.clone();
        }
        self.apply_commit(key, state, val)
    }
}

impl core::fmt::Debug for FormBindingStore {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("FormBindingStore")
            .field("count", &self.bindings.len())
            .field("commit_count", &self.commit_bindings.len())
            .field("slider_action_count", &self.slider_action_bindings.len())
            .field("sync_count", &self.sync_states.len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct TestModel {
        text: String,
        slider: f32,
        enabled: bool,
        selected: usize,
        change_events: usize,
        commit_events: usize,
    }

    /// 不变量 1：未挂载绝不预写基线；卸载时自动清除基线；重挂载重新进入首次初始化。
    #[test]
    fn unmounted_skips_baseline_and_unmount_clears_baseline() {
        let mut store = FormBindingStore::new();
        let key = 42_u64;

        // 未挂载阶段不预写任何基线
        let outcome = store.sync_bound_text(key, "hidden", 1, false);
        assert_eq!(outcome, SyncOutcome::SkippedUnmounted);
        assert!(!outcome.should_apply_to_widget());
        assert!(store.sync_state(key).is_none());
        assert_eq!(store.sync_state_count(), 0);

        // 挂载后首次初始化建立基线
        let mounted = store.sync_bound_text(key, "visible", 2, true);
        assert_eq!(mounted, SyncOutcome::Initialized);
        assert!(mounted.should_apply_to_widget());
        assert_eq!(
            store.sync_state(key),
            Some(&BoundSyncState::new(
                2,
                WidgetValue::Text("visible".to_owned())
            ))
        );

        // 模拟帧尾 retain_mounted：节点卸载后基线被自动清除
        let mut mounted_keys = FxHashSet::default();
        let cleared = store.retain_mounted_keys(&mounted_keys);
        assert_eq!(cleared, 1);
        assert!(store.sync_state(key).is_none());
        assert_eq!(store.sync_state_count(), 0);

        // 重新挂载时再次按 Initialized 流程建立新基线
        mounted_keys.insert(key);
        let remounted = store.sync_bound_text(key, "reborn", 3, true);
        assert_eq!(remounted, SyncOutcome::Initialized);
        assert_eq!(
            store.sync_state(key),
            Some(&BoundSyncState::new(
                3,
                WidgetValue::Text("reborn".to_owned())
            ))
        );
        assert_eq!(store.retain_mounted_keys(&mounted_keys), 0);
    }

    /// 不变量 2：首次挂载仅初始化控件状态，绝不触发反向 FormMutator 或提交回调。
    #[test]
    fn initial_mount_emits_zero_reverse_events() {
        let mut store = FormBindingStore::new();
        let model = TestModel::default();
        let text_key = 10_u64;
        let slider_key = 11_u64;
        let switch_key = 12_u64;
        let select_key = 13_u64;

        store.insert_text::<TestModel>(text_key, |m, v| {
            m.text = v.to_owned();
            m.change_events += 1;
        });
        store.insert_text_commit::<TestModel>(text_key, |m, v| {
            m.text = v.to_owned();
            m.commit_events += 1;
        });
        store.insert_slider::<TestModel>(slider_key, |m, v| {
            m.slider = v;
            m.change_events += 1;
        });
        store.insert_switch::<TestModel>(switch_key, |m, v| {
            m.enabled = v;
            m.change_events += 1;
        });
        store.insert_select::<TestModel>(select_key, |m, v| {
            m.selected = v;
            m.change_events += 1;
        });

        assert_eq!(
            store.sync_bound_text(text_key, "init", 1, true),
            SyncOutcome::Initialized
        );
        assert_eq!(
            store.sync_bound_slider(slider_key, 0.5, 1, true),
            SyncOutcome::Initialized
        );
        assert_eq!(
            store.sync_bound_switch(switch_key, true, 1, true),
            SyncOutcome::Initialized
        );
        assert_eq!(
            store.sync_bound_select(select_key, 2, 1, true),
            SyncOutcome::Initialized
        );

        assert_eq!(model.change_events, 0);
        assert_eq!(model.commit_events, 0);
        assert!(model.text.is_empty());
        assert!(!model.enabled);
        assert_eq!(model.selected, 0);
    }

    /// 不变量 3：仅当 revision 严格递增且值发生变化时才回写已挂载控件。
    #[test]
    fn revision_guards_against_same_or_stale_overwrite() {
        let mut store = FormBindingStore::new();
        let key = 99_u64;

        // 首次挂载：rev 5, "alpha"
        assert_eq!(
            store.sync_bound_text(key, "alpha", 5, true),
            SyncOutcome::Initialized
        );

        // 同代际不同值：绝不覆盖用户正在编辑的草稿态
        assert_eq!(
            store.sync_bound_text(key, "draft-collision", 5, true),
            SyncOutcome::Unchanged
        );
        assert_eq!(
            store.sync_state(key).map(|s| s.value.clone()),
            Some(WidgetValue::Text("alpha".to_owned()))
        );

        // 旧代际不同值：同样绝不回退覆盖
        assert_eq!(
            store.sync_bound_text(key, "stale", 4, true),
            SyncOutcome::Unchanged
        );

        // 递增代际但值未变化：推进 revision 水位但不触发覆盖
        assert_eq!(
            store.sync_bound_text(key, "alpha", 6, true),
            SyncOutcome::Unchanged
        );
        assert_eq!(store.sync_state(key).map(|s| s.revision), Some(6));

        // 递增代际且值发生变化：正常回写控件
        let updated = store.sync_bound_text(key, "beta", 7, true);
        assert_eq!(updated, SyncOutcome::Updated);
        assert!(updated.should_apply_to_widget());
        assert_eq!(
            store.sync_state(key),
            Some(&BoundSyncState::new(
                7,
                WidgetValue::Text("beta".to_owned())
            ))
        );

        // 每帧 clear() 仅清突变器，必须保留 sync_states 基线
        store.clear();
        assert_eq!(
            store.sync_bound_text(key, "beta", 7, true),
            SyncOutcome::Unchanged
        );
        assert_eq!(store.sync_state(key).map(|s| s.revision), Some(7));
    }

    /// 不变量 4：仅真实用户交互反向发射 FormMutator / 回调，且不引发同代际回环。
    #[test]
    fn only_user_interaction_emits_reverse_mutator() {
        let mut store = FormBindingStore::new();
        let mut model = TestModel::default();
        let key = 77_u64;

        store.insert_text::<TestModel>(key, |m, v| {
            m.text = v.to_owned();
            m.change_events += 1;
        });
        store.insert_text_commit::<TestModel>(key, |m, v| {
            m.text = v.to_owned();
            m.commit_events += 1;
        });

        // 读方向初始化与更新均不触发反向突变器
        assert_eq!(
            store.sync_bound_text(key, "v1", 1, true),
            SyncOutcome::Initialized
        );
        assert_eq!(
            store.sync_bound_text(key, "v2", 2, true),
            SyncOutcome::Updated
        );
        assert_eq!(model.change_events, 0);
        assert_eq!(model.commit_events, 0);

        // 真实用户交互：触发反向突变器并同步基线值（保持 revision = 2）
        let user_val = WidgetValue::Text("typed".to_owned());
        assert!(store.apply_user_interaction(key, &mut model, &user_val));
        assert_eq!(model.text, "typed");
        assert_eq!(model.change_events, 1);
        assert_eq!(model.commit_events, 0);
        assert_eq!(
            store.sync_state(key),
            Some(&BoundSyncState::new(2, user_val.clone()))
        );

        // 同代际回读不引发回环
        assert_eq!(
            store.sync_bound_text(key, "typed", 2, true),
            SyncOutcome::Unchanged
        );
        assert_eq!(model.change_events, 1);

        // 用户提交：触发 commit 突变器
        let commit_val = WidgetValue::Text("committed".to_owned());
        assert!(store.apply_user_commit(key, &mut model, &commit_val));
        assert_eq!(model.text, "committed");
        assert_eq!(model.commit_events, 1);
        assert_eq!(
            store.sync_state(key),
            Some(&BoundSyncState::new(2, commit_val))
        );
    }
}
