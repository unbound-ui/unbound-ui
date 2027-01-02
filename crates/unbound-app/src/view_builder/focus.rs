use crate::PendingWidget;
use crate::ViewBuilder;
use crate::WidgetSpec;
use crate::container_depth_z_offset;
use unbound_input::{FocusScope, ScopeId};

impl<'a> ViewBuilder<'a> {
    pub fn focus_scope(&mut self, mut scope: FocusScope, build: impl FnOnce(&mut Self)) {
        scope.id = ScopeId::from_raw(self.scoped_key(scope.id.raw()));
        self.focus_scope_unscoped(scope, build);
    }

    pub fn focus_scope_unscoped(&mut self, scope: FocusScope, build: impl FnOnce(&mut Self)) {
        let node = self.parent;
        let z_base = self.z_base;
        self.pending.push(PendingWidget {
            key: scope.id.raw(),
            node,
            spec: WidgetSpec::FocusScopeBegin(scope),
            z_base,
            depth_z: container_depth_z_offset(z_base, self.depth.saturating_sub(1)),
        });
        build(self);
        self.pending.push(PendingWidget {
            key: 0,
            node,
            spec: WidgetSpec::FocusScopeEnd,
            z_base,
            depth_z: container_depth_z_offset(z_base, self.depth.saturating_sub(1)),
        });
    }

    pub fn landmark_scope(&mut self, id: ScopeId, build: impl FnOnce(&mut Self)) {
        let scope = FocusScope::new(id).with_landmark(true);
        self.focus_scope(scope, build);
    }

    pub fn input_passthrough_scope(&mut self, id: ScopeId, build: impl FnOnce(&mut Self)) {
        let scope = FocusScope::new(id).with_input_passthrough(true);
        self.focus_scope(scope, build);
    }

    pub fn bind_scope_shortcut_context(&mut self, scope: ScopeId, context: impl Into<String>) {
        let scoped = ScopeId::from_raw(self.scoped_key(scope.raw()));
        self.bind_scope_shortcut_context_unscoped(scoped, context);
    }

    pub fn bind_scope_shortcut_context_unscoped(
        &mut self,
        scope: ScopeId,
        context: impl Into<String>,
    ) {
        let context_str = context.into();
        self.memo_cache
            .record_scope_shortcut_context(scope, &context_str);
        self.scope_shortcut_contexts.insert(scope, context_str);
    }

    #[must_use]
    pub const fn window_focused(&self) -> bool {
        self.ctx.window_focused
    }
}
