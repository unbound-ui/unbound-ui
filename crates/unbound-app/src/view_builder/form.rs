//! lang-allow: 中文注释与文档
//! `ViewBuilder` 表单绑定域方法实现（为后续并行工单 `[4/6]` 双向代际同步预留正交边界）。

use crate::KeyDiscriminator;
use crate::ViewBuilder;
use crate::form::{SyncOutcome, WidgetValue};
use crate::settings::select_option_key;
use unbound_world::NodeId;

impl<'a> ViewBuilder<'a> {
    /// 计算受当前分层 `KeyScope` 约束后的有效表单键。
    #[inline]
    fn effective_form_key(&self, key: impl KeyDiscriminator) -> u64 {
        let raw_key = key.into_u64();
        if !self.key_scope.is_root() && raw_key != 0 {
            self.key_scope.key(raw_key)
        } else {
            raw_key
        }
    }

    /// 为指定控件键绑定强类型 Action。
    ///
    /// Action 被存入运行时局部状态池，在事件归约（`reduce`）阶段可通过
    /// [`AppContext::action`] 或 [`AppEvent::action`] 直接提取强类型意图，
    /// 无需手动遍历匹配裸 `u64` 节点键。
    ///
    /// # 交互命中与调用顺序契约
    ///
    /// - 须在创建对应 [`Self::container`] **之前**调用本方法：容器入口检测到有效键位于
    ///   `bound_action_keys` 且未显式声明 `NodeFlags::POINTER_THROUGH` 时，会自动提升为交互命中
    ///   （沿用显式光标，缺省 `CursorKind::Pointer`）。
    /// - 显式 `NodeFlags::POINTER_THROUGH` 优先级严格高于自动提升。
    /// - 若本帧收尾时某个已绑定键未产出任何 `HitRegion`（例如“先创建容器、后 `bind_action`”错序
    ///   或被条件跳过/显式穿透），运行时不会 panic，而是将其记入
    ///   `AppRuntime::unhit_bound_action_keys` 并输出 `tracing::warn!`。
    pub fn bind_action<A: Clone + Send + Sync + 'static>(
        &mut self,
        key: impl KeyDiscriminator,
        action: A,
    ) {
        let effective_key = self.effective_form_key(key);
        self.widget_state
            .borrow_mut()
            .insert_state(effective_key, action);
        self.bound_action_keys.insert(effective_key);
    }

    /// 注册文本框变更的双向状态绑定。
    pub fn bind_text<S: 'static>(
        &mut self,
        key: impl KeyDiscriminator,
        setter: impl FnMut(&mut S, &str) + 'static,
    ) {
        let effective_key = self.effective_form_key(key);
        self.form_bindings.insert_text::<S>(effective_key, setter);
    }

    /// 注册文本框提交绑定（在 `Enter`、有变更失焦或托管对话框回填完成时触发）。
    pub fn bind_text_commit<S: 'static>(
        &mut self,
        key: impl KeyDiscriminator,
        on_commit: impl FnMut(&mut S, &str) + 'static,
    ) {
        let effective_key = self.effective_form_key(key);
        self.form_bindings
            .insert_text_commit::<S>(effective_key, on_commit);
    }

    /// 执行带显式 `revision` 代际的读方向同步（模型 → 当前帧已挂载节点）。
    ///
    /// 仅当节点键已出现在本帧 `seen_keys` 挂载集中时才建立或更新同步基线；
    /// 未挂载节点绝不预写基线，且本方法绝不发射反向 `FormMutator` 事件。
    pub fn sync_bound_value(
        &mut self,
        key: impl KeyDiscriminator,
        value: WidgetValue,
        revision: u64,
    ) -> SyncOutcome {
        let effective_key = self.effective_form_key(key);
        let is_mounted = self.seen_keys.contains(&effective_key);
        self.form_bindings
            .sync_bound_value(effective_key, value, revision, is_mounted)
    }

    /// 文本框读方向代际同步快捷入口。
    pub fn sync_bound_text(
        &mut self,
        key: impl KeyDiscriminator,
        value: &str,
        revision: u64,
    ) -> SyncOutcome {
        let effective_key = self.effective_form_key(key);
        let is_mounted = self.seen_keys.contains(&effective_key);
        self.form_bindings
            .sync_bound_text(effective_key, value, revision, is_mounted)
    }

    /// 滑块读方向代际同步快捷入口。
    pub fn sync_bound_slider(
        &mut self,
        key: impl KeyDiscriminator,
        value: f32,
        revision: u64,
    ) -> SyncOutcome {
        let effective_key = self.effective_form_key(key);
        let is_mounted = self.seen_keys.contains(&effective_key);
        self.form_bindings
            .sync_bound_slider(effective_key, value, revision, is_mounted)
    }

    /// 开关读方向代际同步快捷入口。
    pub fn sync_bound_switch(
        &mut self,
        key: impl KeyDiscriminator,
        value: bool,
        revision: u64,
    ) -> SyncOutcome {
        let effective_key = self.effective_form_key(key);
        let is_mounted = self.seen_keys.contains(&effective_key);
        self.form_bindings
            .sync_bound_switch(effective_key, value, revision, is_mounted)
    }

    /// 下拉选择框读方向代际同步快捷入口。
    pub fn sync_bound_select(
        &mut self,
        key: impl KeyDiscriminator,
        value: usize,
        revision: u64,
    ) -> SyncOutcome {
        let effective_key = self.effective_form_key(key);
        let is_mounted = self.seen_keys.contains(&effective_key);
        self.form_bindings
            .sync_bound_select(effective_key, value, revision, is_mounted)
    }

    /// 按本帧 `seen_keys` 挂载集清除已卸载节点的表单同步基线，返回清除数量。
    pub fn retain_mounted_form_sync(&mut self) -> usize {
        self.form_bindings.retain_mounted_keys(self.seen_keys)
    }

    /// 在根作用域下为下拉框各可用选项绑定派生 Action，并对禁用项跳过绑定与清理残留旧 Action。
    pub(crate) fn bind_select_option_actions<A: Clone + Send + Sync + 'static>(
        &mut self,
        effective_key: u64,
        disabled_flags: Vec<bool>,
        action_fn: impl Fn(usize) -> A + 'static,
    ) {
        // `effective_key` 已包含当前 `KeyScope` 加盐，且 `render_open_select_popups`
        // 在根作用域下以 `select_option_key(effective_key, idx)` 挂载选项按钮；
        // 因此需在根作用域下绑定 Action，避免 `bind_action` 再次叠加当前 `key_scope`。
        // 禁用选项跳过绑定并清理可能残留的旧 Action，对齐 `segmented_action` 语义。
        self.unscoped(|ui| {
            for (idx, is_disabled) in disabled_flags.into_iter().enumerate() {
                let opt_key = select_option_key(effective_key, idx);
                if is_disabled {
                    ui.widget_state.borrow_mut().remove_state::<A>(opt_key);
                } else {
                    ui.bind_action(opt_key, action_fn(idx));
                }
            }
        });
    }

    /// 声明式 Schema 驱动表单快捷方式。
    #[track_caller]
    pub fn schema_form(&mut self, key: u64, mut desc: unbound_widgets::SchemaFormDesc) -> NodeId {
        if !desc.has_custom_inheritance_labels() {
            desc = desc.with_locale(self.ctx.locale);
        }
        self.add(key, desc)
    }
}
