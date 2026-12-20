---
id: 2026-12-20-auto-presence-overlay-exit-and-dynamic-split
kind: breaking-change
crates:
  - unbound-anim
  - unbound-widgets
  - unbound-app
adrs:
  - ADR-0160
summary: 统一 Presence 状态机与抑制位掩码（unbound-anim）、接入 OverlayMotion 只读 Ghost 退场与原子 Z 序锁定、新增 use_presence_motion / TransitionScopeContext / dynamic_split_panes 一等原语，并将 docking_preview_motion 收敛至完整五分类 MotionPolicy（移除仅传 reduced_motion: bool 的遗留签名）。
verification:
  - cargo test -p unbound-anim --lib
  - cargo test -p unbound-widgets --lib workspace_chrome
  - cargo test -p unbound-app --test integration_d docking_preview_motion
  - cargo check -p showcase --bin showcase
---

## 变更摘要

### 新增公开 API（向后兼容）

- **`unbound-anim::presence`**：新增 `PresencePhase`、`PresenceSuppressionReason`、`GhostPolicy`、`PresenceMotionOptions`、`PresenceMotion`；`PopupSlideMotion` 升级为双向状态机（`start_exit`、`reverse_to_exit`、`reverse_to_enter`、`step_with_suppression`、`sample_with_categories`）并新增 `MotionToken::PopupSlideExit`。
- **`unbound-app::overlay_motion`**：接入只读 Ghost 退场队列、原子 `z_base` 包络（`[z_base, z_base + 63]`）、零新增 `split_z`、父级裁剪求交与 `Tier1ZeroLayout` Paint 重放。
- **`unbound-app::presence` / `ViewBuilder`**：新增无节点纯状态机 `use_presence_motion`、栈式 `TransitionScopeContext`（自动广播 `ParentTransitionActive`，提供 `is_in_layout_transition()`）、`dynamic_split_panes` 一等原语；升级 `collapsible_split_pane` 支持 Ghost 解耦与方向切换交叉淡出。

### 破坏性签名变更（需下游迁移）

- **`unbound-widgets::workspace_chrome::WorkspaceDockingPreviewMotionState`**：
  - `resolved_motion(reduced_motion: bool)` → `resolved_motion(policy: MotionPolicy)`（归属 `MotionCategory::SurfaceFade`）
  - `set_target(target, reduced_motion: bool)` → `set_target(target, policy: MotionPolicy)`（正交门控 `SurfaceFade` 透明度与 `Movement` 矩形插值）
  - `step(dt_secs, reduced_motion: bool)` → `step(dt_secs, policy: MotionPolicy)`
- **`unbound-app::workspace_shell::WorkspaceWindowShell`**：
  - 移除 `set_docking_preview_target_with_reduced_motion(spec, bool)`，替换为 `set_docking_preview_target_with_policy(spec, MotionPolicy)`。

## 下游迁移指南

1. 将所有 `set_docking_preview_target_with_reduced_motion(spec, true)` 替换为 `set_docking_preview_target_with_policy(spec, MotionPolicy::reduced())`（强制立即清场场景可使用 `MotionPolicy::disabled()`）。
2. 将所有 `set_docking_preview_target_with_reduced_motion(spec, false)` 替换为传入运行时当前 `ctx.motion_policy()`（或 `MotionPolicy::normal()`）。
3. 若直接调用 `WorkspaceDockingPreviewMotionState::{resolved_motion, set_target, step}`，请改传完整 `unbound_anim::MotionPolicy`。
4. 涉及外部纹理/媒体/3D/自定义绘制视口的退场容器建议显式标注 `GhostPolicy::ShellPlaceholder`（默认安全降级）或 `GhostPolicy::Suppress`。
