---
id: 2026-12-23-task-hud-hide-and-cancel-icon
kind: breaking
crates:
  - unbound-widgets
adrs:
  - "0078"
summary: 为 TaskHud 新增头部显式隐藏按钮热区 task_hud_hide_key 与 TaskHudEvent::HideRequested 事件，并将运行中取消动作图标从 FluentIcon::Close 解耦为 FluentIcon::Stop。
verification:
  - node .agents/skills/dependency-migrate/scripts/migration-ledger.mjs lint --dir docs/migrations
  - python3 scripts/check_focus_contract.py --self-test
  - python3 scripts/check_focus_contract.py
  - python3 scripts/check_no_dot_stamping.py
---

## 变更摘要

- **`unbound-widgets` — `TaskHudEvent::HideRequested` 与头部显式隐藏按钮**：
  - 新增 `TaskHudEvent::HideRequested` 枚举变体、`TaskHudHitTarget::Hide` 变体以及 `TaskHudMetrics::hide_button_rect(hud_rect)` 度量函数；
  - 新增并重导出 `pub fn task_hud_hide_key(base_node: u64) -> u64`，在 `decode_task_hud_hit` 中将命中该子热区的事件解码为 `TaskHudEvent::HideRequested`；
  - 头部动作按钮布局调整为自右向左 `[Clear(Delete)] [Toggle(ChevronUp/ChevronDown)] [Hide(Minimize)]`，`toggle_button_rect` 与 `clear_button_rect` 随 `hide_button_rect` 顺移避免重叠，单任务未折叠态维持无头部栏布局；
  - `TaskHudState::apply_event` 收到 `TaskHudEvent::HideRequested` 时保持队列不变并返回 `TaskHudDirtyHint::None`，由宿主层统一决定隐藏浮卡状态。
- **`unbound-widgets` — 解耦 `RowAction::Cancel` 与 `RowAction::Dismiss` 图标语义**：
  - 运行中可取消任务（`RowAction::Cancel`）改用单色语义图标 `FluentIcon::Stop`，不再复用 `FluentIcon::Close`；
  - 终态任务移除（`RowAction::Dismiss`）继续保留 `FluentIcon::Close`；
  - 失败可重试任务（`RowAction::Retry`）继续保留 `FluentIcon::Refresh`。

## 迁移步骤

1. **补齐 `TaskHudEvent` 与 `TaskHudHitTarget` 穷尽 `match` 分支**：
   - 在宿主对 `TaskHudEvent` 的 `match` 中新增 `TaskHudEvent::HideRequested => ...`，执行浮卡隐藏逻辑（如设置宿主可见性标志而不取消运行中任务）；
   - 如宿主直接匹配 `TaskHudHitTarget`，同步补齐 `TaskHudHitTarget::Hide` 分支。
2. **复用 `TaskHudMetrics` 获取头部按钮位置**：
   - 若宿主自行绘制或定位头部附加元素，请改用 `TaskHudMetrics::hide_button_rect` / `toggle_button_rect` / `clear_button_rect`，勿硬编码右侧像素偏移。
3. **验证取消与关闭语义图标预期**：
   - 若存在断言运行中取消按钮使用 `FluentIcon::Close` 的快照或测试，请同步更新为 `FluentIcon::Stop`。
