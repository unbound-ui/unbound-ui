---
id: 2026-12-20-focus-landmark-folding-lifecycle-and-guardrails
kind: breaking
crates:
  - unbound-input
  - unbound-widgets
  - unbound-app
adrs:
  - ADR-0158
summary: 新增有效叶子地标折叠与显式排序、AppEvent::FocusChanged 生命周期通知、焦点保留键护栏与自聚焦容器焦点指示器兜底。
verification:
  - cargo check --workspace --tests
  - 确认所有穷举匹配 AppEvent 的下游 match 分支已补充 AppEvent::FocusChanged(_) 处理。
  - 确认快捷键录制与注册入口按需迁移至 ShortcutEngine::try_bind / validate_binding。
---

## 变更摘要

1. **`unbound-app`（破坏性变更）**：`AppEvent` 未标记 `#[non_exhaustive]`，本次新增 `AppEvent::FocusChanged(FocusChanged)` 变体，所有穷举匹配 `AppEvent` 的调用点需补齐对应分支。事件仅在 `from != to` 时经单一 `emit_focus_changed` 出口派发，默认不强制触发重排。
2. **`unbound-input`**：
   - `FocusTree::landmarks` 改为纯有效叶子地标折叠语义，空容器或无有效子地标的父地标自动退化为有效叶子地标。
   - `FocusScope` 新增 `#[serde(default)] pub landmark_order: i32` 及 `with_landmark_order(i32)`，默认 `0` 保持 DFS 声明顺序。
   - 新增焦点保留键校验函数（裸 `Tab` / `Shift+Tab` / `F6` / `Shift+F6`），`ShortcutEngine` 新增 `try_bind` / `validate_binding`（保留既有 `bind` / `set_bindings` 签名不破坏调用方）。
3. **`unbound-widgets`**：`SceneCollector` 新增 `record_self_focusable_scope_rect` 与 `apply_self_focusable_scope_adorner_fallback`，在满足 `show_focus_ring == true`、非 `FocusVisualPolicy::Never`、无显式 `focus_adorner_spans` 上报、非文本输入节点且矩形为正时兜底补画双层焦点指示器。

## 迁移步骤

### 1. 适配 `AppEvent` 穷举匹配

Before:
```rust
match event {
    AppEvent::PointerMove { .. } => { /* ... */ }
    AppEvent::Key { .. } => { /* ... */ }
    // ...
}
```

After:
```rust
match event {
    AppEvent::FocusChanged(_changed) => {
        // 可按需消费 left_scopes / entered_scopes / cause 并返回 DirtyFlags::PAINT
        EventOutcome::none()
    }
    AppEvent::PointerMove { .. } => { /* ... */ }
    AppEvent::Key { .. } => { /* ... */ }
    // ...
}
```

### 2. （可选）接入显式地标顺序与保留键硬拦截

- 如需固定 `F6` 区域循环顺序，可在 `FocusScope` 上链式调用 `.with_landmark_order(order)`。
- 快捷键录制与注册入口建议切换至 `ShortcutEngine::try_bind` 或先调用 `validate_binding`；舞台级捕获 `Tab` 且存在可逃出 `F6` 地标时显式传入 `FocusKeyExemption`。

## 验证要点

- 运行 `cargo check --workspace --tests`，确认全仓无 `AppEvent` 穷举匹配缺失报错。
- 在具备多地标与嵌套分屏的视图中确认 `F6` / `Shift+F6` 仅停靠有效叶子地标且无双停点冗余。
- 确认键盘落焦自聚焦容器时呈现焦点指示器，而指针点击态、失活窗口与文本输入控件不误画或双画。
