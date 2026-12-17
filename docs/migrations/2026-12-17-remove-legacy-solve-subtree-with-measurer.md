---
id: 2026-12-17-remove-legacy-solve-subtree-with-measurer
kind: breaking
crates:
  - unbound-layout
adrs:
  - ADR-0118
summary: 移除 `LayoutEngine::solve_subtree_with_measurer` 隐式 `prev_size` 回退旧入口，统一由 `LayoutEngine::solve_subtree_with_measurer_and_available_space` 在类型签名层强制显式传入 `available_space`。
verification:
  - cargo clippy --no-deps -p unbound-layout --lib --tests -- -D warnings
  - cargo nextest run -p unbound-layout
---

## 变更摘要

- 移除 `LayoutEngine::solve_subtree_with_measurer`，避免单轴锁定局部子树重排时隐式回退至旧尺寸 `prev_size` 截断自动换行高度。
- `LayoutEngine::solve_subtree_with_measurer_and_available_space` 直接接收显式 `available_space: Vec2`，仅对非有限/非正轴安全回退至 `viewport`。

## 迁移指引

- 将对 `layout.solve_subtree_with_measurer(world, boundary, viewport, measure_fn)` 的调用替换为 `layout.solve_subtree_with_measurer_and_available_space(world, boundary, viewport, available_space, measure_fn)`，显式传入目标边界子树的可用空间。
