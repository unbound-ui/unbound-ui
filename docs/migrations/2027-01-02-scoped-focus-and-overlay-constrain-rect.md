---
id: 2027-01-02-scoped-focus-and-overlay-constrain-rect
kind: new-system
crates:
  - unbound-app
summary: 将 `ViewBuilder::focus_scope` 与 `bind_scope_shortcut_context` 纳入 `with_key_scope` 命名空间隔离并提供 `*_unscoped` 显式逃生舱，同时为 `FloatingSurfaceDesc` 与 `FlyoutDesc` 新增 `constrain_to_rect` 局部容器约束矩形。
verification:
  - cargo test -p unbound-app --test integration_c focus_scope_and_shortcut_context_identity
  - cargo test -p unbound-app --test integration_c with_key_scope_isolates_reused_constant
  - cargo test -p unbound-app --test integration_c focus_scope_unscoped_and_shortcut_context_unscoped
  - cargo test -p unbound-app --test integration_c floating_surface_constrain_to_rect
  - cargo test -p unbound-app --test integration_c anchored_flyout_constrain_to_rect
---

## 变更摘要

- **焦点作用域命名空间隔离**：`ViewBuilder::focus_scope`（连带 `landmark_scope`、`input_passthrough_scope`）与 `ViewBuilder::bind_scope_shortcut_context` 统一经由 `self.scoped_key(...)` 派生作用域化 `ScopeId`。`key_scope_stack` 为空时 `scoped_key` 为恒等映射，既有根级调用方 100% 兼容。
- **显式全局逃生舱**：新增 `ViewBuilder::focus_scope_unscoped` 与 `ViewBuilder::bind_scope_shortcut_context_unscoped`，供确需在 `with_key_scope` 子树内注册窗口级全局作用域的场景显式使用。
- **弹层局部容器边界约束**：`FloatingSurfaceDesc` 与 `FlyoutDesc` 新增 `pub constrain_to_rect: Option<Rect>` 字段及 `with_constrain_to_rect(rect: Rect)` 构建器方法；`ViewBuilder::context_menu` 同步尊重显式传入的 `MenuDesc.viewport` 局部约束矩形。

## 迁移步骤

- **常规调用方**：无需修改；根级作用域保持原始 `ScopeId` 恒等映射，多 `with_key_scope` 子树复用常量 `ScopeId` 时自动隔离。
- **需要在 `with_key_scope` 内注册窗口级全局焦点/快捷键作用域的调用方**：显式改用 `focus_scope_unscoped` 与 `bind_scope_shortcut_context_unscoped`。
- **需要将浮层或弹层限制在局部面板/画布矩形内的调用方**：链式调用 `.with_constrain_to_rect(local_rect)`。
