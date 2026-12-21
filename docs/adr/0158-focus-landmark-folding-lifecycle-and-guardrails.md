# 焦点地标折叠、生命周期通知与保留键护栏

**Status**: accepted（2026-12-21 由 [ADR-0163](0163-core-seam-deepening.md) 补充统一输入路由四级单向有序仲裁管线）
**Cross-reference**: [ADR-0163](0163-core-seam-deepening.md)

为解决嵌套分屏或组合容器中父子地标导致的 `F6` 双停点冗余、运行时缺少结构化焦点/作用域进出通知、快捷键误绑裸导航键以及自聚焦容器键盘落焦缺少视觉指示四类问题，我们决定在输入、渲染收集与运行时三层引入统一契约：

1. **纯有效叶子地标折叠与显式排序（`FocusTree::landmarks` / `FocusScope::landmark_order`）**：先递归收集子树中的有效子地标；若存在任意有效子地标，则仅透传子地标而不保留父地标（空容器或无有效子地标的父地标自动退化为有效叶子地标）。每个地标携带 `landmark_order: i32`（默认 `0`），收集后按稳定升序排列，`0` 保持 DFS 声明顺序。模态 `trap_root` 子树内遵循相同语义。
2. **焦点与作用域进出生命周期通知（`AppEvent::FocusChanged(FocusChanged)`）**：在 `AppEvent` 新增变体，复用 `unbound_input::FocusChanged { from, to, cause, left_scopes, entered_scopes }`（`left_scopes` 由内向外，`entered_scopes` 由外向内）。`AppRuntime` 通过单一 `emit_focus_changed` 出口统一覆盖 `Tab`/`Shift+Tab`、`F6`/`Shift+F6`、`F6Result::PassThrough` 兜底、方向键漫游、指针聚焦、程序化聚焦与失焦回退；仅在 `from != to` 时发射，默认不强制触发重排，由宿主按需返回 `DirtyFlags`。
3. **焦点保留键护栏（`commands.rs` / `ShortcutEngine`）**：限定无 `Ctrl`/`Alt`/`Meta` 修饰的裸单键 `Tab`、`Shift+Tab`、`F6`、`Shift+F6`。裸 `F6`/`Shift+F6` 一律禁止注册为普通快捷键；裸 `Tab`/`Shift+Tab` 默认禁止，仅在显式声明 `FocusKeyExemption { captures_tab: true, has_escapable_f6_landmark: true }` 时豁免。保留既有 `bind` / `set_bindings` 签名以保持向后兼容，新增 `try_bind` / `validate_binding` 作为硬拦截契约。
4. **自聚焦容器焦点指示器兜底（`SceneCollector` Focus Adorner Pass）**：仅在 `scope.self_focusable == true` 时记录容器几何矩形与 `FocusAdornerContext`；帧末兜底步骤仅在 `focused_id == scope_id.as_focus_id()`、`show_focus_ring == true`、本帧无显式 `focus_adorner_spans` 上报、矩形尺寸为正、`focus_visual_policy != FocusVisualPolicy::Never` 且非文本输入节点时，复用 `build_focus_adorner_primitives_in_context` 自动补画双层焦点指示器。

## Considered Options

- **混合保留父地标**：若父容器顶栏含直属可聚焦控件仍会复发双停点冗余。
- **手标 `collapse_when_has_child_landmark`**：容易漏标导致回归，纯有效叶子折叠零手标心智负担。
- **直接将 `ShortcutEngine::bind` 改为返回 `Result`**：破坏现有调用方与测试兼容性。
- **仅在 `FocusScope` 增加视觉样式字段**：污染纯输入域模型并引入几何/视觉耦合。
- **仅依赖各容器手写 `WidgetOutput::focus_visual`**：漏写即出现键盘落焦无视觉指示。

## Consequences

- `AppEvent` 未标记 `#[non_exhaustive]`，新增 `AppEvent::FocusChanged(FocusChanged)` 对穷举匹配 `AppEvent` 的下游代码构成破坏性变更，详见对应迁移账本。
- 兜底焦点指示器仅面向 `self_focusable == true` 的容器作用域，绝不触碰普通子节点或文本输入家族，也不会与显式 `WidgetOutput::focus_visual` 双画。
