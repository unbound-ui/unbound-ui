---
id: 2026-12-23-autoscroll-velocity-curve
kind: breaking
crates:
  - unbound-widgets
adrs:
  - ADR-0055
summary: 移除公开常量 AUTO_SCROLL_MAX_SPEED（无兼容别名），替换为 AUTO_SCROLL_SAFETY_MAX_SPEED（100_000.0 DIP/s）并导出曲线参数常量 AUTO_SCROLL_BASE_SPEED 与 AUTO_SCROLL_POWER_EXPONENT；compute_auto_scroll_velocity 升级为按轴独立方形死区与连续归一化幂函数。
verification:
  - git diff --check
  - git grep -n AUTO_SCROLL_MAX_SPEED
---

## 变更摘要

- **`unbound-widgets` — 移除 `AUTO_SCROLL_MAX_SPEED` 并导出新速度曲线常量（#2743）**：
  - 删除 `AUTO_SCROLL_MAX_SPEED`（`2400.0` DIP/s）及其 `unbound_widgets` 根模块重导出（不保留旧常量别名）；
  - 新增并导出 `AUTO_SCROLL_BASE_SPEED`（`25.0`）、`AUTO_SCROLL_POWER_EXPONENT`（`1.8`）与防溢出安全上限 `AUTO_SCROLL_SAFETY_MAX_SPEED`（`100_000.0` DIP/s）。
- **`unbound-widgets` — `compute_auto_scroll_velocity` 曲线与死区重构（函数签名不变）**：
  - 由欧氏径向死区 + 分段二次曲线改为按轴独立方形死区（`12.0` DIP）与连续归一化幂函数 `25.0 * ((|d| / 12.0)^1.8 - 1.0)`；
  - 任一轴输入非有限时返回 `(Vec2::ZERO, AutoScrollDirection::Center)`，并基于最终有效速度向量 `vel` 判定八向 `AutoScrollDirection`。

## 迁移步骤

1. **替换旧常量引用**：将 `unbound_widgets::AUTO_SCROLL_MAX_SPEED` 替换为 `unbound_widgets::AUTO_SCROLL_SAFETY_MAX_SPEED`（如仅用于防溢出安全上限）；如需引用曲线参数，可使用 `AUTO_SCROLL_BASE_SPEED` 与 `AUTO_SCROLL_POWER_EXPONENT`。
2. **确认方向与速度预期**：`compute_auto_scroll_velocity(delta, axes)` 签名保持不变；双轴容器中仅单轴超出 `12.0` DIP 时另一轴速度严格为 `0.0` 且返回正交方向。
