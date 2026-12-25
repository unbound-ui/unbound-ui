//! `ViewBuilder` 的 `focus` 域方法实现。

use crate::PendingWidget;
use crate::ViewBuilder;
use crate::WidgetSpec;
use crate::container_depth_z_offset;
use unbound_input::{FocusScope, ScopeId};

impl<'a> ViewBuilder<'a> {
    /// 声明式包裹一个 [`FocusScope`] 焦点作用域，直接向 [`SceneCollector`] 发射作用域边界。
    pub fn focus_scope(&mut self, scope: FocusScope, build: impl FnOnce(&mut Self)) {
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

    /// 声明一个参与 `F6` / `Shift+F6` 区域循环的地标焦点作用域（Landmark）。
    pub fn landmark_scope(&mut self, id: ScopeId, build: impl FnOnce(&mut Self)) {
        let scope = FocusScope::new(id).with_landmark(true);
        self.focus_scope(scope, build);
    }

    /// 声明一个局部输入直通焦点域（在 `DesktopApp` 窗口内对命中/聚焦该子树的事件套用 `BareSurface` 放行规则）。
    pub fn input_passthrough_scope(&mut self, id: ScopeId, build: impl FnOnce(&mut Self)) {
        let scope = FocusScope::new(id).with_input_passthrough(true);
        self.focus_scope(scope, build);
    }

    /// 将指定 [`ScopeId`] 绑定到局部快捷键上下文名称（供 Step 5 沿祖先作用域链由内向外自动匹配）。
    pub fn bind_scope_shortcut_context(&mut self, scope: ScopeId, context: impl Into<String>) {
        let context_str = context.into();
        self.memo_cache
            .record_scope_shortcut_context(scope, &context_str);
        self.scope_shortcut_contexts.insert(scope, context_str);
    }

    /// 返回当前窗口是否处于激活聚焦态。
    #[must_use]
    pub const fn window_focused(&self) -> bool {
        self.ctx.window_focused
    }
}
