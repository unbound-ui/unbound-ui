---
id: 2026-12-20-alert-fluent2-infobar-no-accent-bar
kind: breaking-api
crates:
  - unbound-widgets
  - unbound-settings
adrs:
  - ADR-0131
summary: 对齐 WinUI 3 Fluent 2 原生 InfoBar 视觉规范，移除 AlertDesc 左侧 4dp 强调色竖条及废弃常量/方法 ALERT_ACCENT_WIDTH 与 AlertDesc::accent_rect；同步收口设置页非诊断提示卡的默认复制按钮。
verification:
  - cargo clippy --no-deps -p unbound-widgets -p unbound-settings --tests -- -D warnings
  - cargo check -p showcase --bin showcase
  - cargo nextest run -p unbound-widgets -p unbound-settings
---

## 变更摘要

### 1. `AlertDesc` 对齐 WinUI 3 Fluent 2 原生 `InfoBar` 样式（`unbound-widgets`）

- 移除非 WinUI 3 原生的左侧 `4dp` 强调色竖条绘制，保留 `4dp` 圆角、柔和语义底板、`1px Token::CARD_BORDER` 描边与左侧 `16dp` 实心圆语义图标。
- 移除公开常量 `ALERT_ACCENT_WIDTH` 与方法 `AlertDesc::accent_rect()`；`icon_rect()` 起点收敛为 `rect.origin.x + ALERT_PADDING`，与 `SettingsCard` 图标列及 `BannerDesc` 保持一致。
- 图标图元在 `emit_alert` 输出中的起始索引由 `2` 前移至 `1`（背景底板位于索引 `0`，圆形语义图标位于索引 `1`）。

### 2. 设置页非诊断类内联提示克制化（`unbound-settings`）

- 显示页帧同步说明提示与更新页本地未校验提示显式设置 `.copyable(false)`，避免非报错说明类提示条出现多余复制图标；报错诊断与只读命令提示保持默认可复制。

## 宿主应用迁移步骤

1. 若宿主代码曾引用 `unbound_widgets::ALERT_ACCENT_WIDTH` 或 `AlertDesc::accent_rect()`，请直接移除并改用 `ALERT_PADDING`（`16.0dp`）。
2. 若宿主自定义测试或封装曾按索引读取 `emit_alert` 的 `primitives`，图标图元起始索引由 `2` 调整为 `1`。
