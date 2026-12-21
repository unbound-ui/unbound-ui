---
id: 2026-12-21-unified-focus-navigation-and-contract
kind: breaking
crates:
  - unbound-app
  - unbound-input
  - unbound-settings
  - unbound-ui
  - unbound-widgets
adrs:
  - ADR-0087
  - ADR-0108
  - ADR-0113
  - ADR-0119
  - ADR-0158
  - ADR-0163
  - ADR-0164
summary: 统一焦点与容器级导航架构收口：UiWidget 新增无默认值 const FOCUS_CONTRACT；移除 KeyArbitrationDecision 并由 RoutingPlan / InputArbiter::plan_key 取代；InputRoutingStage 扩展为 10 级 #[non_exhaustive] 全序阶段；新增纯值 NavTopology / step_nav 与确定性 derive_scope_id / derive_focus_id / derive_item_id 键派生并接入 check_focus_contract.py 静态门禁。
verification:
  - python3 scripts/check_focus_contract.py --self-test
  - python3 scripts/check_focus_contract.py
  - cargo nextest run -p unbound-input -p unbound-widgets
  - cargo nextest run -p unbound-app --lib --tests
  - cargo check -p showcase --bin showcase
---

## 变更摘要

本次迁移账本汇总工单 `#2558`–`#2561`（ADR-0164）的全部破坏性变更与新增焦点导航/仲裁契约，零 Rust 兼容层：

| 工单 | 领域 | 变更类型 | 核心变化 |
| :--- | :--- | :--- | :--- |
| `#2558` | 焦点导航内核与键派生 | `new-system` / `breaking` | 新增 `NavTopology`、`step_nav` / `step_nav_with_custom` 与确定性派生 `derive_scope_id` / `derive_focus_id` / `derive_item_id`；`InputRoutingStage` 扩展为 10 级 `#[non_exhaustive]`，新增 `InputRoutingPipeline::plan` 与 `RoutingPlan`。 |
| `#2559` | 输入仲裁单一化 | `breaking` | 移除 `unbound_app::input_arbiter::KeyArbitrationDecision`；`InputArbiter` 改为薄 adapter，通过 `plan_key` 产出 `RoutingPlan` 驱动 `keyboard_dispatch`。 |
| `#2560` | 编译期焦点契约与控件收敛 | `breaking` | `UiWidget` 新增无默认值 `const FOCUS_CONTRACT: FocusContract`；`scene_collector.rs` 停止静默补发无策略裸 `FocusNode`；复合/虚拟集合控件收敛至 `NavTopology` / `step_nav` 并修复 `combobox.rs` 过滤态 `active_descendant` 错位。 |
| `#2561` | 静态门禁与文档收口 | `chore` | 新增 `scripts/check_focus_contract.py`（含 `--self-test`），接入 `just check-focus-contract`、`just gate-check` 与 `.github/workflows/gate.yml`；更新 `AGENTS.md`、`GLOSSARY.md` 与 `ADR-0164`。 |

## Before-After 迁移步骤

### 1. `UiWidget::FOCUS_CONTRACT` 必填迁移（`#2560`）
- **Before**: 自定义控件仅实现 `type State`、`intrinsic_size`、`reduce`、`emit`，未声明焦点角色契约。
- **After**: 每个 `impl UiWidget for ...` 必须显式声明无默认值的 `const FOCUS_CONTRACT: FocusContract`：
  ```rust
  impl UiWidget for MyWidget {
      type State = MyState;
      const FOCUS_CONTRACT: FocusContract = FocusContract::LeafAction {
          activation: unbound_input::ActivationPolicy::EnterAndSpace,
      };
      // ...
  }
  ```
  按实际语义选择 `Decorative`、`LeafAction`、`TextInput`、`RovingGroup`、`VirtualCollection`、`TreeView`、`OverlayHost`、`ExclusiveView` 或 `CompositeCustom { reason }`。

### 2. 移除 `KeyArbitrationDecision`，改用 `RoutingPlan` / `InputArbiter::plan_key`（`#2559`）
- **Before**: 调用 `InputArbiter::arbitrate_key(...)` 并匹配 `KeyArbitrationDecision::{...}`。
- **After**: 调用 `InputArbiter::plan_key(...)` 或 `InputRoutingPipeline::plan(&snapshot, key_kind)`，消费强类型 `RoutingPlan`（读取 `plan.primary`、`plan.fallback_chain`、`plan.blocks_app_fallback`、`plan.blocks_text_fallback`）。

### 3. `InputRoutingStage` 扩展为 10 级 `#[non_exhaustive]`（`#2558`）
- **Before**: 穷尽匹配原四级 `InputRoutingStage`（`ModalTrap` / `OverlayLayer` / `TextInputCapture` / `ShortcutScope`）。
- **After**: `InputRoutingStage` 标注为 `#[non_exhaustive]` 并扩展为十级全序阶段（`EngineTransient`、`ModalTrap`、`ImeCapture`、`OverlaySession`、`WidgetCommand`、`FocusedControl`、`ScopeCapture`、`NavOrRoving`、`ShortcutScope`、`AppFallback`）；所有外部 `match` 分支必须补全通配 `_ => ...` 并按需要适配 `OverlaySession` / `FocusedControl` 命名。

### 4. 新系统 `NavTopology` / `step_nav` / `derive_*` 接入指引（`#2558` / `#2560`）
- **Before**: 在控件 `reduce` 中手写方向键/翻页/首尾索引算术、将焦点与选中耦合为同一字段，或使用 `ScopeId::from_raw(node ^ 0x...)` / `FocusId::new(node ^ 0x...)` 构造子键。
- **After**:
  - 导航统一调用 `unbound_input::focus::nav::step_nav(topology, state, action, activation, tree_ctx)`（不规则几何调用 `step_nav_with_custom`），并在控件状态中分离 `focused_index` 与 `selected_index`；
  - 子作用域/子焦点/条目 ID 统一使用 `unbound_input::{derive_scope_id, derive_focus_id, derive_item_id}`；
  - 虚拟化集合与树控件必须投影 `active_descendant` 并声明 `with_shortcut_context`。

## 验证要点

- `python3 scripts/check_focus_contract.py --self-test`
- `python3 scripts/check_focus_contract.py`
- `cargo nextest run -p unbound-input -p unbound-widgets`
- `cargo nextest run -p unbound-app --lib --tests`
- `cargo check -p showcase --bin showcase`
