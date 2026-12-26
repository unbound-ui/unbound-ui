use crate::KeyDiscriminator;
use crate::ViewBuilder;
use crate::form::{SyncOutcome, WidgetValue};
use crate::settings::select_option_key;
use unbound_world::NodeId;

impl<'a> ViewBuilder<'a> {
    #[inline]
    fn effective_form_key(&self, key: impl KeyDiscriminator) -> u64 {
        let raw_key = key.into_u64();
        if !self.key_scope.is_root() && raw_key != 0 {
            self.key_scope.key(raw_key)
        } else {
            raw_key
        }
    }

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

    pub fn bind_text<S: 'static>(
        &mut self,
        key: impl KeyDiscriminator,
        setter: impl FnMut(&mut S, &str) + 'static,
    ) {
        let effective_key = self.effective_form_key(key);
        self.form_bindings.insert_text::<S>(effective_key, setter);
    }

    pub fn bind_text_commit<S: 'static>(
        &mut self,
        key: impl KeyDiscriminator,
        on_commit: impl FnMut(&mut S, &str) + 'static,
    ) {
        let effective_key = self.effective_form_key(key);
        self.form_bindings
            .insert_text_commit::<S>(effective_key, on_commit);
    }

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

    pub fn retain_mounted_form_sync(&mut self) -> usize {
        self.form_bindings.retain_mounted_keys(self.seen_keys)
    }

    pub(crate) fn bind_select_option_actions<A: Clone + Send + Sync + 'static>(
        &mut self,
        effective_key: u64,
        disabled_flags: Vec<bool>,
        action_fn: impl Fn(usize) -> A + 'static,
    ) {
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

    #[track_caller]
    pub fn schema_form(&mut self, key: u64, mut desc: unbound_widgets::SchemaFormDesc) -> NodeId {
        if !desc.has_custom_inheritance_labels() {
            desc = desc.with_locale(self.ctx.locale);
        }
        self.add(key, desc)
    }
}
