---
id: 2026-12-23-builtin-ui-refactor
kind: new-system
crates:
  - unbound-settings-core
  - unbound-settings
  - unbound-updater-ui
  - unbound-surfaces
  - unbound-devtools
  - unbound-welcome
  - unbound-app
  - unbound-widgets
  - unbound-ui
  - showcase
adrs: []
summary: 全量内置界面与面板净室重构及 77 项交互行为修复（T03–T12 集成分支），涵盖设置中心共享契约/壳层/14 业务页与更新器运行时、任务中心/历史/性能/命令面板、DevTools 5 面板与 3D HUD、欢迎引导页、通知抽屉/右键菜单/启动画面与 PathPicker，并补齐 7 语种词条及 visual-manifest.toml。
verification:
  - cargo check --workspace --all-targets
  - python3 scripts/check_settings_i18n_and_layout_hygiene.py
  - python3 scripts/check_ui_copy_hygiene.py
  - python3 scripts/check_i18n_escape_ratchet.py
---

# 迁移账本：全量内置界面与面板净室重构（Refs #2767）

- **日期**: 2026-12-23
- **关联 Spec**: `#2767`
- **子工单**: `#2770`–`#2779`（T03–T12）
- **异步 `ui-gap`**: `#2781`–`#2791`

## 变更范围

- **T03 (`#2770`)**: 设置共享契约键、事件状态机、重置逻辑与 7 语种 i18n 基础层。
- **T04 (`#2771`)**: 设置中心扁平侧栏壳层、搜索浮层与高危确认弹窗。
- **T05 (`#2772`)**: 设置核心域 7 业务页重构与行为修复。
- **T06 (`#2773`)**: 设置运维域 7 业务页、更新器运行时与 Showcase 接线。
- **T07 (`#2774`)**: 任务中心、历史记录与性能诊断面板重构。
- **T08 (`#2775`)**: 命令面板空态、键盘滚动、禁用字段与 Showcase 接线。
- **T09 (`#2776`)**: DevTools 5 面板、3D 爆炸视图 HUD 与窄屏全量底栏收敛。
- **T10 (`#2777`)**: 欢迎页与首次引导向导分栏工作台与行为修复。
- **T11 (`#2778`)**: 通知历史抽屉、全局右键菜单、启动画面与 PathPicker 规范化。
- **T12 (`#2779`)**: 补齐 `.github/visual-manifest.toml` 的 `ui_paths` 与 `watch_paths`。
