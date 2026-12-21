# ADR-0166：统一事件路由、滚区继承、滚轮优先级与层级浮层边界

- **状态**：已采纳（关联 Spec `#2607`、实现工单 `#2608` / `#2609` / `#2610` / `#2611` / `#2612` / `#2613`）
- **日期**：2026-12-21
- **交叉引用**：延伸与修订 [ADR-0147](0147-seven-tier-layer-system-and-adaptive-slider.md)、[ADR-0163](0163-core-seam-deepening.md)、[ADR-0165](0165-unified-focus-navigation-and-contract-gate.md)；与 [ADR-0151](0151-settings-per-route-ephemeral-scroll.md)、[ADR-0164](0164-wave2-framework-usage-deepening.md) 完全兼容

## 背景

在 [ADR-0147](0147-seven-tier-layer-system-and-adaptive-slider.md)、[ADR-0163](0163-core-seam-deepening.md) 与 [ADR-0165](0165-unified-focus-navigation-and-contract-gate.md) 落地后，跨事件路由、滚动宿主与浮层层级边界仍存在五类结构性分叉：

1. **层编码分裂与深度越权判据**：`HitRegion::layer` 与 8 档 `LayerTier` 各自维护语义，`PORTAL_LAYER` / `POPOVER_LAYER` / `MENU_LAYER` / `MODAL_LAYER` 混用且存在 `== PORTAL_LAYER` 精确相等炸弹；部分事件/遮挡路径仍依赖 `z_index >= PORTAL_Z_BASE` 魔数判定 Portal 边界。
2. **浮层宿主上下文漏继承与哨兵间隙**：`overlay_layer`、`window_content_overlay`、`modal_scrim` 分散维护上下文保存/恢复逻辑；`WORKSPACE_Z_WINDOW_CONTENT_OVERLAY = 1020` 落在 `1000..=1023` 哨兵间隙。
3. **滚区显式契约漏传与双轨循环**：命令式与声明式滚区依赖调用方手填 `layer` / `z` / `clip_idx`；物理 `ScrollableArea` 与虚拟 `LogicalViewportArea` 维护并行双循环，造成覆盖层滚动、叠加滚动条 Z、键盘翻页与 `overscroll-behavior` 链式冒泡行为漂移。
4. **自定义视口旁路策略表**：`AppRuntime::custom_viewport_nodes` 与 `CustomViewportNodePolicy` 引入额外哈希查表与 4 处生命周期同步点，且存在 `CONSUME_WHEEL` 早于遮挡校验的顺序隐患。
5. **影子规划器与滚轮旁路**：`InputRoutingPipeline::plan` 产出的 `RoutingPlan` 仅在后 2 级被读取，并残留 `InputRoutingDecision` 与重复 `InputArbiterSnapshot`；滚轮分发缺少统一的 `plan_wheel` 纯值优先级契约。

## 核心决策与 9 条硬不变量

1. **层编码单源不变量（`HitLayer ↔ LayerTier`，`#2610` / Q1=A）**：`HitRegion::layer` 唯一由 `LayerTier` 单向纯投影为强类型 `#[repr(u8)] HitLayer`（`0 = Canvas`、`1..=8 = Flow..=TopMost`、`255 = Debug`）；物理删除 `POPOVER_LAYER` / `MENU_LAYER` / `MODAL_LAYER` 假别名；遮挡语义拆分为 `is_above_flow()` 与 `is_portal_blocking()`（`PageChrome` 默认非阻塞，仅显式带 `PORTAL_ROOT` / `OverlayStack` 时升级为阻塞），全仓禁用 `== PORTAL_LAYER` 精确相等判断。
2. **事件边界与深度解耦不变量（`#2610`）**：判定节点是否位于 Portal、模态屏障或浮层子树时，严禁读取 `z_index >= PORTAL_Z_BASE` 魔数；唯一真值源是 `NodeFlags::PORTAL_ROOT`、`OverlayStack` 归属与 `LayerTier`。
3. **哨兵间隙零驻留不变量（`#2609` / Q5=A）**：所有默认浮层/覆盖层基准深度（含 `WORKSPACE_Z_WINDOW_CONTENT_OVERLAY`）必须由合法 `LayerTier` 区间派生（如 `LayerTier::PageChrome` 基址加命名偏移，并配编译期 `const _` 边界断言），禁止驻留在 `1000..=1023` 哨兵间隙。
4. **浮层上下文全继承不变量（`#2609`）**：`overlay_layer`、`window_content_overlay`、`modal_scrim` 统一经过 `ViewBuilder::with_overlay_host_context`，集中保存与恢复 `parent`、`z_base`、`depth`、`in_tooltip_overlay`、`owner_scope`、`overlay_pending_ranges` 与 `PORTAL_ROOT` 声明。
5. **滚区作用域零隐式契约不变量（`#2608` / Q2=A）**：`ScrollHost` 接缝下注册的所有滚区自动捕获当前活跃作用域的 `HitLayer`、有效 `z`、`clip_idx` 与 `host_node`；保留 `area.id` 作为稳定状态键，`ancestor_scroll_areas_inner_to_outer` 同步匹配 `area.id == data.desc.key` 与 `area.host_node == Some(id)`，保障叠加滚动条 Z、键盘翻页与 `BringIntoView` 在浮层子树内始终生效。
6. **滚动遮挡与中键同源不变量（`#2608`）**：滚轮命中、滚轮链冒泡与中键自动滚动必须共用唯一 `resolve_wheel_occlusion` 接缝，杜绝中键自动滚动穿透覆盖层或 `STOP_WHEEL_BUBBLE` 的旁路。
7. **自定义视口策略位内聚不变量（`#2611`）**：物理移除 `AppRuntime::custom_viewport_nodes` 与 `CustomViewportNodePolicy` 旁路策略表，将 `CONSUME_WHEEL`、`SUPPRESS_MIDDLE_AUTO_SCROLL`、`PRE_DISPATCH_WHEEL` 内聚为 `HitRegion::policy: HitPolicyFlags`，命中即得策略位，零二次哈希查表。
8. **物理/逻辑滚动平权不变量（`#2612`）**：`ScrollableArea` 与 `LogicalViewportArea` 统一收敛为 `ScrollTarget`（`Physical` / `Logical` 双 adapter），在滚轮 `overscroll_behavior` 链式冒泡、键盘翻页与 `BringIntoView` 上保持完全一致的行为契约。
9. **单轨键盘与滚轮路由不变量（`#2613` / Q3=A）**：物理删除 `InputRoutingDecision`、`InputRoutingPipeline::arbitrate`、`InputArbiterSnapshot` 与重复快照构造，由单一 `build_key_routing_snapshot` 与 `RoutingPlan::allows_stage` 真实驱动键盘第 1..=10 级（保留轻量独立 `pointer_down`）。新增 `InputRoutingPipeline::plan_wheel` 与 `WheelBoundaryPolicy` 锁定滚轮优先级：`resolve_wheel_occlusion`（顶层命中 `HitLayer` / `overlay_blocks_wheel`）严格先于 `HitRegion::CONSUME_WHEEL`；`Ctrl+滚轮` 跳过 `ScrollTarget` 平移直接进入 `RouterWheelBubble`，仅未被消费且 `!overlay_blocks_wheel` 时才落入 `UiScaleFallback`（`step_ui_scale`）；嵌套浮层边界仅按 `overscroll_behavior == Contain || is_modal_portal_boundary` 硬停。

## 已否决方案及原因

- **`E1-5`（独立拆分 `runtime/input.rs` 巨型文件及重写 `handle_a11y_click` downcast）**：在未完成 T1/T3/T4 前独立拆文件属低杠杆机械搬迁，只会放大合并冲突而不消除新故障类；滚轮与边界逻辑已随 T1/T3/T4 自然收敛至 `runtime/scroll.rs` 与 `routing_pipeline.rs`。
- **`E2-4`（重构 `custom_viewport_with_overlay` 事后 `lift_custom_viewport_overlay_z`）**：影响面仅限单一窄原语且无下游故障实证；为此向 `ViewBuilder` 新增全局可变 `z_floor` 上下文会降低构树局部性。仅在 `#2610` 中替换其硬编码 `PORTAL_Z_BASE` 即可。
- **`E2-5`（强行将构建期 Z 预估与布局后 `LayerAllocator` 合二为一）**：两者服务于不同帧阶段（首帧退场 Ghost 与 `SurfaceChrome.z` 时序），在 `HitLayer` 与浮层宿主尚未稳定前强行合轨风险远高于收益，延后另行评估。
- **`E3-3`（本周期大面积迁移下游 `Flow` 局部 `LayerDepth::from_packed` 魔法偏移）**：此类偏移多为 `Flow (0..=999)` 内部局部叠序；在禁止 `PORTAL_Z_BASE` 判事件边界且移出 `1020` 哨兵间隙后即不再构成跨层风险，当前扩张上游命名槽位 API 投入产出比极低。

## 权衡与后果

- **收益**：事件路由、滚动宿主、物理/逻辑视口与层级浮层边界全部收敛为单一真相源，消除影子规划、覆盖层滚动双杀、哨兵间隙与兼容枚举残留。
- **约束**：本轮包含多项破坏性 API 变更（零 Rust 兼容层），下游应用须按 [2026-12-21-event-scroll-layer-unification.md](../migrations/2026-12-21-event-scroll-layer-unification.md) 迁移账本逐项适配。
