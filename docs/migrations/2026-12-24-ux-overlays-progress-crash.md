---
id: 2026-12-24-ux-overlays-progress-crash
kind: new-system
crates:
  - unbound-widgets
  - unbound-app
adrs: []
summary: 重构浮层层级与命中隔离（TaskHud、右侧抽屉 top_inset、标题栏按钮遮挡防护、弹窗悬停误缩修复）、标签栏与标题栏 3 点菜单交互、通用进度遥测 ProgressTelemetry 与统一崩溃记录/零锁看门狗/兜底托盘原语（Spec #2830）。
verification:
  - cargo test -p unbound-widgets --lib -- task_hud::tests title_bar_actions::tests tab_actions_flyout::tests progress_telemetry::tests
  - cargo test -p unbound-app --lib -- crash::tests notice_host workspace_shell dialogs tray_menu_host --test-threads=1
---

## 变更摘要

- **浮层层级与事件隔离（#2831）**：
  - `TaskHud` 提升至 `HitLayer::GlobalIsland`，移除基于 `avoid_rects` 的上移避让，始终渲染关闭按钮并新增 `hidden` / `hide()` / `show()` / `reopen()` 可逆隐藏状态。
  - `StandardModal` 新增 `.top_inset(f32)`，通知历史右侧抽屉默认保留 `TITLE_BAR_HEIGHT` 顶距，不遮盖标题栏系统按钮；`sync_caption_hit_contract` 新增 `overlay_occludes_caption_rect` 拦截，阻断点击与 Win11 Snap Layout 悬停穿透。
  - `NoticeHost` 关闭 `register_avoidance`，避免兄弟弹窗/历史面板滚动时被挤压；指针移动无按键按下时清理残留的弹窗缩放拖拽状态。
- **标签栏下拉菜单与标题栏 3 点菜单（#2832）**：
  - 标签栏左侧下拉按钮收紧左留白至 `2.0px`，在横/竖标签模式下均可用，并在 `TabActionsTopAction` 中新增 `ToggleHoverPreview`。
  - `title_bar_actions` 为窗口置顶区分 `Pin`/`Unpin` 双态图标，新增独立边缘翻转子浮层布局 `TitleBarOverflowSubmenu` / `compute_title_bar_submenu_rect` 以及轻量更新检测浮层模型 `TitleBarUpdatePopoverModel` / `build_title_bar_update_popover_model`。
- **通用进度遥测（#2833）**：
  - `unbound-widgets` 新增 `ProgressTelemetry`（单调时钟耗时、EMA 平滑速率、当前/总数、不可估算时显式 `—` 占位符）及格式化辅助函数。
- **统一崩溃体系、零锁看门狗与兜底托盘（#2834）**：
  - `unbound-app::crash` 新增三态退出分类 `ExitClassification`（`NormalExit` / `ExternalOrUnknownAbruptExit` 静默 / `ConfirmedCrash`）、`CrashRecord`、`ExternalCrashProvider` trait、`CrashRecordStore` 持久化/聚合/导出，以及零锁 `MainThreadWatchdog`。
  - `unbound-app::tray_menu_host` 新增 `TrayRescueAction` 与 `build_standard_rescue_tray_menu`。

## 下游迁移建议

1. 业务侧接入 `ProgressTelemetry` 统一渲染耗时、速率、进度与预计剩余时间；高耗时撤销/迁移操作应在确认后同帧关闭弹窗并展示即时进行态。
2. 业务侧通过 `TaskHud::reopen()` 接入右下角任务悬浮窗被关闭后的可逆重开入口。
3. 业务侧迁移至 `CrashRecordStore`、`classify_exit`、`MainThreadWatchdog` 与 `build_standard_rescue_tray_menu`，移除阻塞式主线程原生卡死弹窗，外部崩溃（如注入 DLL 产生的 `.crash.txt` / `.dmp`）通过实现 `ExternalCrashProvider` 只读接入。
