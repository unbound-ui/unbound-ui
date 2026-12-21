//! lang-allow: 中文注释与文档
//! `ViewBuilder` 表单绑定域方法实现（为后续并行工单 `[4/6]` 双向代际同步预留正交边界）。

use crate::KeyDiscriminator;
use crate::ViewBuilder;
use crate::settings::select_option_key;
use unbound_world::NodeId;

impl<'a> ViewBuilder<'a> {
    /// 为指定控件键绑定强类型 Action。
    ///
    /// Action 被存入运行时局部状态池，在事件归约（`reduce`）阶段可通过
    /// [`AppContext::action`] 或 [`AppEvent::action`] 直接提取强类型意图，
    /// 无需手动遍历匹配裸 `u64` 节点键。
    pub fn bind_action<A: Clone + Send + Sync + 'static>(
        &mut self,
        key: impl KeyDiscriminator,
        action: A,
    ) {
        let raw_key = key.into_u64();
        let effective_key = if !self.key_scope.is_root() && raw_key != 0 {
            self.key_scope.key(raw_key)
        } else {
            raw_key
        };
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
        let raw_key = key.into_u64();
        let effective_key = if !self.key_scope.is_root() && raw_key != 0 {
            self.key_scope.key(raw_key)
        } else {
            raw_key
        };
        self.form_bindings.insert_text::<S>(effective_key, setter);
    }

    /// 注册文本框提交绑定（在 `Enter`、有变更失焦或托管对话框回填完成时触发）。
    pub fn bind_text_commit<S: 'static>(
        &mut self,
        key: impl KeyDiscriminator,
        on_commit: impl FnMut(&mut S, &str) + 'static,
    ) {
        let raw_key = key.into_u64();
        let effective_key = if !self.key_scope.is_root() && raw_key != 0 {
            self.key_scope.key(raw_key)
        } else {
            raw_key
        };
        self.form_bindings
            .insert_text_commit::<S>(effective_key, on_commit);
    }

    /// 在根作用域下为下拉框各可用选项绑定派生 Action，并对禁用项跳过绑定与清理残留旧 Action。
    fn bind_select_option_actions<A: Clone + Send + Sync + 'static>(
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
