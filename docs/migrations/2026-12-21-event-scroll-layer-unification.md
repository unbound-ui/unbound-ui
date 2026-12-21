---
id: 2026-12-21-event-scroll-layer-unification
kind: breaking
crates:
  - unbound-app
  - unbound-input
  - unbound-widgets
adrs:
  - ADR-0147
  - ADR-0163
  - ADR-0165
  - ADR-0166
summary: 统一事件路由、滚区继承与层级浮层边界（#2608–#2613 / ADR-0166）：对齐 HitLayer 至 8 档 LayerTier 并移除 PORTAL_LAYER/PORTAL_Z_BASE 事件判据、迁移 1020 哨兵间隙至 PageChrome、收口 ScrollHost 与 ScrollTarget 双适配器、移除 custom_viewport_nodes 旁路表并内聚 HitPolicyFlags、物理删除 InputRoutingDecision/InputArbiterSnapshot 并启用 RoutingPlan 1..=10 级单轨驱动与 plan_wheel 七级滚轮路由。
verification:
  - cargo nextest run --no-tests=fail --profile fast -p unbound-input -E 'test(routing_pipeline)'
  - cargo nextest run --no-tests=fail --profile fast -p unbound-app --lib -E 'test(input_arbiter)'
  - cargo nextest run --no-tests=fail --profile fast -p unbound-app --test integration_c -E 'test(input_routing_pipeline) | test(focus_architecture)'
  - cargo check -p showcase --bin showcase
---

## 变更摘要

本次迁移账本汇总工单 `#2608`–`#2613`（父 Spec `#2607` / ADR-0166）的全部破坏性变更与新增核心契约，零 Rust 兼容层：

| 工单 | 领域 | 变更类型 | 核心变化 |
| :--- | :--- | :--- | :--- |
| `#2608` | 滚动宿主与遮挡 | `breaking` | `ScrollHost` 自动继承活跃作用域的 `HitLayer`、有效 `z`、`clip_idx` 与 `host_node`；滚轮与中键自动滚动统一复用 `resolve_wheel_occlusion`。 |
| `#2609` | 浮层宿主上下文 | `breaking` | 新增 `ViewBuilder::with_overlay_host_context` 统一保存/恢复浮层上下文；`WORKSPACE_Z_WINDOW_CONTENT_OVERLAY` 从 `1020` 哨兵间隙迁入 `LayerTier::PageChrome` 派生区间。 |
| `#2610` | 层级单源编码 | `breaking` | `HitRegion::layer` 改为 `LayerTier` 单向纯投影 `HitLayer`；物理移除 `POPOVER_LAYER` / `MENU_LAYER` / `MODAL_LAYER` / `PORTAL_LAYER`；清除 `z_index >= PORTAL_Z_BASE` 事件与遮挡判据。 |
| `#2611` | 自定义视口策略位 | `breaking` | 物理移除 `AppRuntime::custom_viewport_nodes` 与 `CustomViewportNodePolicy`，策略位内聚为 `HitRegion::policy: HitPolicyFlags`（`CONSUME_WHEEL` / `SUPPRESS_MIDDLE_AUTO_SCROLL` / `PRE_DISPATCH_WHEEL`）。 |
| `#2612` | 统一滚动目标模型 | `breaking` | `ScrollableArea` 与 `LogicalViewportArea` 收敛为 `ScrollTarget`（`Physical` / `Logical` 双 adapter），共享 `overscroll_behavior` 冒泡、键盘翻页与 `BringIntoView`。 |
| `#2613` | 单轨路由与滚轮计划 | `breaking` / `new-system` | 物理删除 `InputRoutingDecision`、`InputRoutingPipeline::arbitrate` 与 `InputArbiterSnapshot`；新增单一 `build_key_routing_snapshot` 与 `RoutingPlan::allows_stage` 真实驱动键盘 1..=10 级；新增 `InputRoutingPipeline::plan_wheel`、`WheelRoutingStage`、`WheelRoutingSnapshot`、`WheelRoutingPlan` 与 `WheelBoundaryPolicy`。 |

## 迁移步骤

### 1. `HitLayer` 强类型层编码与 `PORTAL_Z_BASE` 解耦（`#2610`）
- **Before**: 向 `HitRegion::new` 传入裸 `u8` 常量（`PORTAL_LAYER` / `POPOVER_LAYER` / `MENU_LAYER` / `MODAL_LAYER`），或用 `hit.layer == PORTAL_LAYER`、`z_index >= PORTAL_Z_BASE` 判定 Portal 遮挡与事件边界。
- **After**: 改用 `unbound_input::HitLayer`（由 `LayerTier` 单向派生）；遮挡判定改用 `layer.is_above_flow()` / `layer.is_portal_blocking()` 与 `NodeFlags::PORTAL_ROOT` / `OverlayStack` 归属。

### 2. `WORKSPACE_Z_WINDOW_CONTENT_OVERLAY` 迁出 `1020` 哨兵间隙（`#2609`）
- **Before**: 依赖硬编码 `1020`（`PORTAL_Z_BASE + 20`）位于 `1000..=1023` 哨兵间隙。
- **After**: 改由 `WORKSPACE_Z_WINDOW_CONTENT_OVERLAY` 命名常量引用（已派生自 `LayerTier::PageChrome` 并带编译期边界断言）。

### 3. `HitPolicyFlags` 替代 `custom_viewport_nodes`（`#2611`）
- **Before**: 读写 `AppRuntime::custom_viewport_nodes` 或引用 `CustomViewportNodePolicy`。
- **After**: 在构建 `HitRegion` 时直接设置 `HitPolicyFlags::{CONSUME_WHEEL, SUPPRESS_MIDDLE_AUTO_SCROLL, PRE_DISPATCH_WHEEL}`，命中读取端直接查询 `hit.policy`。

### 4. 删除 `InputRoutingDecision` 与 `InputArbiterSnapshot`（`#2613`）
- **Before**: 调用 `InputRoutingPipeline::arbitrate(&snapshot, key)`、`InputArbiter::arbitrate_routing_pipeline(...)`，或构造 `InputArbiterSnapshot { ... }.to_routing_snapshot(...)`。
- **After**: 使用 `unbound_app::build_key_routing_snapshot(...)` 构造 `InputRoutingSnapshot`，调用 `InputArbiter::plan_key(...)` / `InputRoutingPipeline::plan(...)` 获取 `RoutingPlan`，并通过 `plan.allows_stage(stage)` 或 `plan.stages()` 执行全部 1..=10 级路由。

### 5. 滚轮路由接入 `plan_wheel` 与 `WheelBoundaryPolicy`（`#2613`）
- **Before**: 分散手工判断遮挡、`CONSUME_WHEEL`、`Ctrl+滚轮` 缩放兜底与 `in_portal` 无条件硬停。
- **After**: 统一调用 `InputRoutingPipeline::plan_wheel(&WheelRoutingSnapshot { ... })`，遵循：
  1. `resolve_wheel_occlusion`（顶层命中 `HitLayer` / `overlay_blocks_wheel`）严格先于 `HitRegion::CONSUME_WHEEL`；
  2. `Ctrl+滚轮` 跳过 `ScrollTarget` 平移直接进入 `RouterWheelBubble`，未被消费且 `!overlay_blocks_wheel` 才落入 `UiScaleFallback`（`step_ui_scale`）；
  3. 嵌套浮层边界仅按 `WheelBoundaryPolicy::new(overscroll_contain, is_modal_portal_boundary).should_hard_stop()` 硬停。

## 下游升级指引

- 按波次升级上游依赖后执行 `cargo check` 与对应 UI/滚动/浮层集成测试。
- 重点回归：覆盖层内的滚动与叠加滚动条、模态 vs 非模态浮层嵌套滚动链式冒泡、`Ctrl+滚轮` 缩放与画布交互互斥、以及文本输入态与 IME 预编辑态的快捷键阻断。
- 若下游存在 `Flow` 内部局部 `LayerDepth::from_packed` 偏移且未越过 `PORTAL_Z_BASE` 事件边界判据，本轮无需机械搬迁。
