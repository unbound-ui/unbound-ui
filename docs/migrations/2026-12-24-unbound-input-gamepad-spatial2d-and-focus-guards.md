---
id: 2026-12-24-unbound-input-gamepad-spatial2d-and-focus-guards
kind: breaking
crates:
  - unbound-input
adrs:
  - ADR-0165
summary: 补记 PR #2890（commit b165b5e）及 #2893 在 unbound-input 焦点与导航模块中的公开枚举/结构体扩展：向 4 个未标 #[non_exhaustive] 的公开类型新增变体与字段（FocusCause::Gamepad、NavTopology::Spatial2D、NavAction::{Cancel,TabPrev,TabNext,ScrollAxis}、NavOutcome::{cancelled,scroll_axis}），并为 FocusChanged / ReturnFocus 补齐 serde 序列化支持与 Spatial2D / FocusTrap 边界护栏。
verification:
  - python3 scripts/check_focus_contract.py --self-test
  - python3 scripts/check_focus_contract.py
  - cargo nextest run -p unbound-input
---

## 变更摘要

本迁移账本补记 PR `#2890`（commit `b165b5e`，对应 `#2884`）以及跟进修复单 `#2893` 对 `unbound-input` 公开 API 契约的破坏性扩展，供下游仓库（含 `unbound-engine`）在升级依赖 revision 时核验：

| 工单 / PR | 领域 | 变更类型 | 核心变化 |
| :--- | :--- | :--- | :--- |
| `#2890` | 焦点原因与输入来源 | `breaking` | `FocusCause` 新增 `Gamepad` 变体；新增 `InputSourceKind`（`Keyboard` / `Mouse` / `Gamepad` / `Touch`）与 `FocusManager::{last_input_source, set_input_source}`。 |
| `#2890` | 纯值导航拓扑与动作 | `breaking` | `NavTopology` 新增 `Spatial2D` 变体；`NavAction` 新增 `Cancel` / `TabPrev` / `TabNext` / `ScrollAxis(ScrollAxis)` 变体；`NavOutcome` 新增 `cancelled: bool` 与 `scroll_axis: Option<ScrollAxis>` 公开字段。 |
| `#2890` | 2D 空间寻路与焦点陷阱 | `new-system` | 新增 `Spatial2D` / `Spatial2DConfig` / `SpatialNode` / `SpatialNeighbors`、`step_nav_spatial_2d`、`FocusTrap` / `ReturnFocus` / `ReturnFocusOutcome` 与 `FocusManager::{handle_spatial_2d, handle_spatial_2d_vector, enter_focus_trap, exit_focus_trap, exit_top_focus_trap}`。 |
| `#2893` | 序列化与边界护栏 | `fix` | 为 `FocusChanged`、`ReturnFocus` 与 `F6Result` 补齐 `Serialize` / `Deserialize`；修正 `handle_spatial_2d*` 边缘撞墙未切换 `last_input_source`、`enter_focus_trap` 同作用域重入覆写外部恢复目标及首帧未入树未清焦/未挂起 `pending_focus`、以及非有限矩形坐标过滤缺口。 |

## Before-After 迁移步骤

### 1. `FocusCause` 穷尽匹配新增 `Gamepad` 分支
- **Before**: 外部对 `FocusCause` 的 `match` 仅覆盖 `Keyboard`、`Pointer`、`Programmatic`、`Restoration { .. }`、`Fallback` 五态。
- **After**: 补齐 `FocusCause::Gamepad` 分支（默认与 `Keyboard` 同等显露焦点环）：
  ```rust
  match cause {
      FocusCause::Keyboard | FocusCause::Gamepad => show_focus_ring(),
      FocusCause::Pointer | FocusCause::Programmatic => hide_focus_ring(),
      FocusCause::Restoration { inherit_visible } => set_focus_ring(inherit_visible),
      FocusCause::Fallback => keep_focus_ring(),
  }
  ```

### 2. `NavTopology` 穷尽匹配新增 `Spatial2D` 分支
- **Before**: 对 `NavTopology` 的穷尽 `match` 未包含 `Spatial2D`。
- **After**: 补齐 `NavTopology::Spatial2D` 分支，空间寻路场景调用 `step_nav_spatial_2d` 或 `FocusManager::handle_spatial_2d` / `handle_spatial_2d_vector`。

### 3. `NavAction` 穷尽匹配新增 `Cancel` / `TabPrev` / `TabNext` / `ScrollAxis`
- **Before**: 对 `NavAction` 的穷尽 `match` 仅包含方向、首尾、翻页、`Confirm`、`Expand`、`Collapse`。
- **After**: 补齐新增 4 个纯语义手柄/键盘动作变体：
  ```rust
  match action {
      NavAction::Cancel => close_or_back(),
      NavAction::TabPrev => switch_prev_tab(),
      NavAction::TabNext => switch_next_tab(),
      NavAction::ScrollAxis(axis) => apply_scroll(axis.x(), axis.y()),
      // 其余原有分支保持不变
      _ => {}
  }
  ```

### 4. `NavOutcome` 结构体字面量与解构新增 `cancelled` / `scroll_axis`
- **Before**: 直接以字面量构造或完整解构 `NavOutcome { focused_index, selected_index, moved, activated, scroll_to, tree_op }`。
- **After**: 显式补齐 `cancelled` 与 `scroll_axis` 字段，或通过 `..NavOutcome::default()` 构造：
  ```rust
  let outcome = NavOutcome {
      focused_index: Some(0),
      cancelled: false,
      scroll_axis: None,
      ..NavOutcome::default()
  };
  ```

## 验证要点

- `python3 scripts/check_focus_contract.py --self-test`
- `python3 scripts/check_focus_contract.py`
- `cargo nextest run -p unbound-input`
