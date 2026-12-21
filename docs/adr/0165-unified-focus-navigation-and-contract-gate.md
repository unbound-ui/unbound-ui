# ADR-0165：统一焦点导航内核、单一全序仲裁管线与编译期焦点契约门禁

- **状态**：已采纳（关联 Spec `#2557`、实现工单 `#2558` / `#2559` / `#2560` / `#2561`）
- **日期**：2026-12-21
- **交叉引用**：延伸与修订 [ADR-0087](0087-input-arbiter-and-unified-key-priority.md)、[ADR-0108](0108-unified-roving-focus-and-grid-navigation.md)、[ADR-0113](0113-virtual-list-active-descendant-and-a11y.md)、[ADR-0119](0119-command-id-and-shortcut-context.md)、[ADR-0158](0158-focus-landmark-folding-lifecycle-and-guardrails.md)、[ADR-0163](0163-core-seam-deepening.md)

## 背景

在 [ADR-0163](0163-core-seam-deepening.md) 落地四级输入路由管线后，跨 `unbound-input`、`unbound-app` 与 `unbound-widgets` 仍存在四类结构性缺口：

1. **仲裁双轨与阶段不全**：`unbound-app::input_arbiter::KeyArbitrationDecision` 与 `unbound-input::routing_pipeline` 并存维护两套优先级心智模型；四级阶段枚举缺少引擎瞬态、控件命令、作用域捕获、框架导航/漫游与应用兜底等完整阶段，导致分发器仍需手工拼装分散分支。
2. **复合控件方向键算术重复且焦点/选中耦合**：`list_box`、`grid_view`、`virtual_grid`、`tabs`、`navigation_view` 各自手写方向键/翻页/首尾索引算术，`adaptive_grid_view` 与 `items_view` 未统一接入焦点树与 `active_descendant`。
3. **缺少编译期焦点角色契约**：`UiWidget` 未强制声明焦点契约，新建控件依赖 `scene_collector.rs` 静默补发无策略裸 `FocusNode`，易遗漏键盘可达性、无障碍 `active_descendant` 或快捷键上下文声明。
4. **子键派生硬编码 XOR 魔数与过滤错位**：部分复合控件使用 `^ 0x...` 硬编码魔数直接构造 `ScopeId::from_raw` / `FocusId::new`；`combobox.rs` 存在过滤列表下 `active_descendant` 使用未映射高亮索引的错位隐患。

## 核心决策

1. **统一焦点导航内核与确定性子键派生（`#2558`，延伸/修订 ADR-0108、ADR-0113）**：
   - 在 `unbound-input::focus::nav` 新增纯值 `NavTopology`（`Linear` / `FixedGrid` / `VirtualCollection` / `Tree` / `ExclusiveView` / `CustomGeometry`）、`VirtualCollectionKind`、`NavAction`、`NavState`、`NavOutcome`、`TreeNavContext` 与 `TreeNavOp`。
   - 提供无副作用转移函数 `step_nav` 与 `step_nav_with_custom`，严格分离 `focused_index`（焦点/`ActiveDescendant`）与 `selected_index`（仅 `FollowFocus` 移焦或显式 `Confirm` 时更新），预留 `CustomGeometry` 接缝承接不规则几何与分组头焦点。
   - 在 `unbound-input::focus::types` 提供带域分离与非零保证的确定性派生函数 `derive_scope_id`、`derive_focus_id` 与 `derive_item_id`，替代硬编码 XOR 魔数。

2. **单一十级全序仲裁管线与 `RoutingPlan`（`#2559`，修订 ADR-0087、ADR-0119、ADR-0163）**：
   - 将 `unbound_input::routing_pipeline::InputRoutingStage` 扩展为十级 `#[non_exhaustive]` 全序枚举：
     `EngineTransient` → `ModalTrap` → `ImeCapture` → `OverlaySession` → `WidgetCommand` → `FocusedControl` → `ScopeCapture` → `NavOrRoving` → `ShortcutScope` → `AppFallback`。
   - `InputRoutingPipeline::plan` 产出强类型 `RoutingPlan`（`primary`、`fallback_chain`、`blocks_app_fallback`、`blocks_text_fallback`）。
   - 物理移除 `unbound-app::input_arbiter::KeyArbitrationDecision` 双轨定义；`InputArbiter` 退化为薄 adapter（新增 `plan_key` 桥接至 `InputRoutingPipeline::plan`），`keyboard_dispatch/mod.rs` 按 `RoutingPlan` 执行派发。**（2026-12-21 修订：见 [ADR-0166](0166-event-routing-scroll-and-layer-unification.md) / `#2613`，进一步物理移除 `InputRoutingDecision` 与 `InputArbiterSnapshot`，由单一 `build_key_routing_snapshot` 与 `RoutingPlan::allows_stage` 真实驱动键盘 1..=10 级，并新增 `InputRoutingPipeline::plan_wheel` 与 `WheelBoundaryPolicy` 收敛滚轮路由。）**

3. **编译期 `UiWidget::FOCUS_CONTRACT` 契约与复合控件收敛（`#2560`，延伸 ADR-0158）**：
   - 在 `unbound_widgets::ergonomics::UiWidget` 新增**无默认值**的关联常量 `const FOCUS_CONTRACT: FocusContract`（`Decorative` / `LeafAction` / `TextInput` / `RovingGroup` / `VirtualCollection` / `TreeView` / `OverlayHost` / `ExclusiveView` / `CompositeCustom`），全仓 `impl UiWidget` 均须显式声明。
   - `scene_collector.rs` 停止对未声明契约的控件静默补发无策略裸 `FocusNode`。
   - 将 `list_box`、`grid_view`、`virtual_grid`、`tabs`、`navigation_view` 收敛至 `NavTopology` / `step_nav`，让 `adaptive_grid_view` 与 `items_view` 接入焦点树与 `active_descendant`，并修复 `combobox.rs` 过滤态 `active_descendant` 索引错位及键派生魔数。

4. **静态防回退门禁与协作规范收口（`#2561`）**：
   - 新增 `scripts/check_focus_contract.py`（支持 `--self-test`），静态拦截三类违规：
     1. 全仓 `crates/` 与 `apps/` 下任何 `impl ... UiWidget for ...` 缺失 `const FOCUS_CONTRACT`；
     2. `crates/unbound-widgets/src/` 下使用 `^ 0x...` 硬编码魔数直接构造 `ScopeId::from_raw` / `FocusId::new` / `with_active_descendant`；
     3. 声明 `FocusContract::VirtualCollection` 或 `FocusContract::TreeView` 的控件模块缺少 `with_active_descendant`（或 `active_descendant`）与 `with_shortcut_context`。
   - 接入 `just check-focus-contract`、`just gate-check` 与 `.github/workflows/gate.yml`，并在 `AGENTS.md`（项目专属区）与 `GLOSSARY.md` 固化规范与术语。
   - 对极少数存量历史控件（`terminal_view.rs` 作用域魔数、`excel_column_filter_table.rs`、`hex_view.rs` 语义投影）先以显式豁免登记于门禁脚本，由后续控件单点工单逐步清零。

## 已否决方案及原因

- **为 `UiWidget::FOCUS_CONTRACT` 提供默认实现**：无法在编译期强制新控件显式思考并声明焦点角色。
- **保留 `KeyArbitrationDecision` 兼容别名**：违背零兼容层原则，会延续双轨优先级心智负担。
- **在 `unbound-input` 引入 `unbound-app` 或平台键位类型**：破坏底层输入 crates 的纯值域与跨平台边界。

## 权衡与后果

- **收益**：焦点导航、按键仲裁与控件焦点角色全部收敛为单一真相源，消除双轨决策、重复导航算术、静默裸焦点补发与魔数键碰撞风险。
- **约束**：本轮包含多项破坏性 API 变更（零 Rust 兼容层），下游应用须按 [2026-12-21-unified-focus-navigation-and-contract.md](../migrations/2026-12-21-unified-focus-navigation-and-contract.md) 迁移账本逐项适配。
