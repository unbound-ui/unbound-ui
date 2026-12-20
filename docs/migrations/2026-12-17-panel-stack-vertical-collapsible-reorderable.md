---
id: 2026-12-17-panel-stack-vertical-collapsible-reorderable
kind: new-system
crates:
  - unbound-widgets
  - unbound-app
  - unbound-ui
adrs:
  - ADR-0141
summary: 新增 Fluent 2 垂直可折叠、可排序面板栈组件 PanelStack（WidgetCatalogId::PanelStack），并在 WidgetReduceCtx 引入向后兼容的 PointerModifiers 透传与 PersistedUiStateSnapshot::panel_stacks 强类型持久化字段。
verification:
  - cargo check --workspace
  - cargo nextest run -p unbound-widgets panel_stack
  - cargo nextest run -p unbound-app --test integration_d panel_stack
---

## 变更摘要

- **新增 `PanelStack` 控件与声明式容器（`ADR-0141`）**：
  - `unbound-widgets::panel_stack` 新增 `PanelStackState`、`PanelStackItem`、`PanelSizing`（`Intrinsic` / `Flex`）、`PanelStackDensity`（`Compact` / `Balanced` / `Spacious`）、`PanelStackVariant`（`Sidebar` / `Card`）、`DragHandleVisibility`、`PanelStackLabels`（7 语种内置）、`PanelStackHeaderWidget` 与 `build_panel_stack_context_menu`。
  - `unbound-app` 新增 `ViewBuilder::panel_stack(...)`、`PanelStackConfig`、`PanelStackBuilder`、`compute_panel_stack_layout` 及 `PersistedUiStateSnapshot::panel_stacks`（`#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]`，保持 `schema_version = 1` 向后兼容），并由 `unbound-ui` 门面统一重导出。
  - `WidgetCatalogId` 新增 `WidgetCatalogId::PanelStack`（`ControlClass::Exclusive` / `ParityCoverage::ExclusiveNative`），同步更新控件清单与目录基线。
- **新增 `PointerModifiers` 透传（零破坏扩展）**：
  - 在 `unbound-widgets::ergonomics` 新增 `PointerModifiers { shift, ctrl, alt, meta }` 并挂载为 `WidgetReduceCtx.modifiers`（附 `.with_modifiers(...)`）；保持 `WidgetInputEvent::PointerDown` 签名不变。

## 迁移步骤

1. **接入 `PanelStack`（可选新能力）**：
   - 使用真实三参签名 `view.panel_stack(key, config, |stack| { ... })` 与两参 `PanelStackConfig::new(scope, scroll_persistence)` 声明垂直可折叠、可拖拽排序的面板栈，为每个面板指定稳定 `panel_id`、`PanelSizing::Intrinsic` 或 `PanelSizing::Flex`、可选 `header_trailing` 与任意 `body` 子视图：
     ```rust
     view.panel_stack(
         ui_key!("inspector.panels"),
         PanelStackConfig::new(
             UiStateScope::session("inspector"),
             ScrollPersistence::Ephemeral,
         )
         .with_variant(PanelStackVariant::Sidebar)
         .with_density(PanelStackDensity::Balanced),
         |stack| {
             stack.panel_with_trailing(
                 PanelStackItem::new("layers", "Layers").with_sizing(PanelSizing::flex()),
                 trailing,
                 body,
             );
         },
     );
     ```
2. **自定义构造 `WidgetReduceCtx` 或穷举匹配 `WidgetCatalogId` 的下游代码（如适用）**：
   - 若下游测试或自定义控件以结构体字面量直接构造 `WidgetReduceCtx`，请补齐 `modifiers: PointerModifiers::default()`（或改用 `WidgetReduceCtx::new(...).with_modifiers(...)`）；
   - 若下游存在无通配符的 `match WidgetCatalogId` 穷举分支，请补充 `WidgetCatalogId::PanelStack`。
