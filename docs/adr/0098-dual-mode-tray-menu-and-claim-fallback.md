# ADR-0098：双模系统托盘菜单与票据认领容灾回退

**Status**: accepted

**Related**: 局部修订 [ADR-0059](0059-cross-platform-managed-system-tray.md)（仅修订第 2 条菜单渲染路线，多实例句柄、零窗后台常驻、心跳急救与跨平台激活降级契约维持不变）；关联 [#496](https://github.com/unbound-ui/unbound-ui/issues/496)

## Context

[ADR-0059](0059-cross-platform-managed-system-tray.md) 此前以系统原生菜单作为跨平台默认右键菜单底座，原因在于：Linux Wayland 协议无法暴露托盘图标全局坐标，且 GUI 主线程卡死时自绘菜单会与急救能力一并失灵。但在 Windows 11 桌面环境下，原生 Win32 `HMENU` 即使启用 `uxtheme.dll` 深色模式，在圆角、阴影、亚克力质感与控件排版上仍与 WinUI 3 / Fluent 界面存在明显视觉割裂。

我们需要在 Windows 上于程序健康运行时呈现统一美观的 Fluent 自绘托盘菜单，同时在主线程无响应、瞬时阻塞或渲染异常时自动无缝回退至系统原生菜单，且绝不引入双菜单重叠或零窗休眠冷启动误触回退等体验缺陷。

## Decision

1. **单一数据源双模渲染**：
   - 宿主仍只需维护并提交一份声明式 `TrayMenuModel`，不维护两套菜单定义；
   - 正常路径由 `unbound-app` 复用 `unbound-widgets` 菜单模型渲染 Fluent 风格自绘托盘菜单（完整支持操作项、禁用态、快捷键提示、分隔线、勾选、单选、多级子菜单与深浅色主题同步）；回退路径由后台托盘线程使用同一份 `TrayMenuModel` 渲染系统原生菜单，确保功能项 100% 一致。
2. **跨平台能力诚实分级**：
   - 后端通过 `supports_custom_menu()` 声明自绘定位能力与 `TrayMenuPresentationPolicy`（`CustomWithNativeFallback` / `NativeOnly`）配置策略；
   - **Windows** 默认采用 `CustomWithNativeFallback`，后台线程优先采集 `Shell_NotifyIconGetRect`（回退 `GetCursorPos`）及所在显示器工作区与 DPI 作为精准锚点；
   - **Linux（Wayland / X11）** `supports_custom_menu()` 返回 `false` 并诚实降级为 `NativeOnly`（由桌面环境通过 `com.canonical.dbusmenu` 原生绘制），避免 Wayland 无全局托盘坐标导致的错位弹出。
3. **三态分流与单调票据认领协议（防双菜单竞态）**：
   - **心跳已停滞（`is_stalled == true`）**：后台托盘线程 **0ms 零等待**直接弹出系统原生**心跳急救菜单**；
   - **主线程健康且启用自绘优先**：后台线程签发单调递增 `TrayMenuRequestId`，将认领槽置为 `Pending(id)`，投递自定义菜单请求并唤醒主线程，同时以非阻塞定时器等待可配置超时（默认 `200ms`）；等待期间若到达新右键，直接递增票据并作废旧请求；
   - **互斥终态**：主线程就绪弹出前原子调用 `claim_custom_menu(tray_id, id)`（仅 `Pending(id) -> ClaimedByCustom(id)` 成功）；若弹窗创建或渲染报错则主动调用 `reject_custom_menu(tray_id, id)` 触发 **0ms 零等待**原生常规菜单回退；若超时到期仍为 `Pending(id)`，后台线程原子切为 `FallbackToNative(id)` 并弹出原生常规菜单，主线程随后认领失败时静默放弃，彻底消除双菜单竞态。
4. **零窗 0 FPS 休眠下的隐藏弹窗预热与交互闭环**：
   - 在支持自绘托盘菜单的平台上，惰性预热一个隐藏无装饰顶置工具窗（`skip_taskbar`、`always_on_top`，隐藏态保持 0 FPS 休眠），将零窗后台常驻唤醒后的菜单弹出压至低延迟区间，避免冷启动误触认领超时；
   - 弹出时按所在显示器工作区与 DPI 向屏内避让，绝不越界或遮挡任务栏；弹出后前置焦点，支持方向键 / `Enter` / `Esc` 键盘导航，窗口失焦或点击菜单项后立即隐藏并派发 `TrayEvent::MenuCommand`。

## Considered Options

- **继续全平台强制原生右键菜单（维持 ADR-0059 第 2 条）**：实现最简单，但 Windows 11 下经典 `HMENU` 与 Fluent 界面视觉割裂明显，无法满足桌面视觉一致性要求。
- **在 Linux X11 上额外维护一套自绘托盘浮窗、仅 Wayland 走原生**：虽可在 X11 拿到坐标，但不同窗口管理器对 `override-redirect` 焦点抓取与面板避让差异大，维护成本高，而 `DBusMenu` 本身已跟随桌面主题，故保持 Linux 统一走原生。
- **只要认领超时即一律弹出原生急救菜单**：瞬时高负载（非真正卡死）时强行展示“强制退出”急救菜单会打断用户正常操作，因此区分“心跳停滞 → 0ms 急救菜单”与“认领超时/渲染报错 → 原生常规菜单”。

## Consequences

- `ADR-0059` 第 2 条由本 ADR 局部修订；其余条款（多实例句柄、零窗后台常驻、心跳急救回调与激活降级）继续有效。
- `TrayBackend` 新增自定义菜单认领/退票与能力探测接缝，`MockTrayBackend` 同步支持无头确定性驱动认领、退票与超时回退测试。
- 宿主可通过 `TrayConfig::with_menu_presentation_policy(TrayMenuPresentationPolicy::NativeOnly)` 为远程桌面或特殊驱动用户提供一键切回原生菜单的逃生选项。
