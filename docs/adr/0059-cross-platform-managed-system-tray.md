# ADR-0059：跨平台托管系统托盘、原生菜单底座与对称急救契约

**Status**: accepted

**Related**: 局部修订 [ADR-0014](0014-window-appearance-ledger.md)（仅修订系统托盘图标裁决，任务栏进度与气泡通知维持原裁决）；关联 [ADR-0032](0032-linux-native-wayland-backend-and-wsi-compat.md)、[ADR-0045](0045-four-tier-testing-and-offscreen-harness.md)、[#471](https://github.com/unbound-ui/unbound-ui/issues/471)

## Context

`unbound-platform` 此前已具备系统托盘雏形，但全仓尚无实际消费者，且存在四项结构性缺口：

1. **跨平台严重不对称**：Windows 侧基于独立 `HWND_MESSAGE` 线程提供 `Shell_NotifyIconW`、经典 Win32 `TrackPopupMenu` 扁平列表与心跳急救菜单；Linux 侧仅注册了极简 `org.kde.StatusNotifierItem`（图标名硬编码），既无 `DBusMenu` 菜单也无点击回调、无自定义像素图标、无面板重启重挂；macOS 为空实现。
2. **进程级全局单例与被动轮询**：图标硬编码单 `uID` 并由全局 `OnceLock` 管理，无法支持多托盘实例与隔离无头测试；托盘事件依赖宿主手动轮询，无法主动唤醒主事件循环。
3. **与运行时生命周期割裂**：[ADR-0014](0014-window-appearance-ledger.md) 曾将系统托盘裁决为无需接入框架闭环的低优先命令式调用。但在引入跨平台菜单、主题联动（Win11 暗色原生菜单）、心跳自动上报以及「关闭窗口隐藏到托盘 / 零窗后台常驻」后，托盘已具备明显的运行时状态联动与生命周期不变量。
4. **菜单渲染路线分叉**：若直接用 Unbound 自绘浮窗替代系统原生托盘菜单，会在 Wayland 上遭遇协议硬限制（客户端无法获知托盘图标全局屏幕坐标），且在 GUI 主线程卡死时导致急救菜单一并瘫痪。

## Decision

1. **分阶段跨平台范围**：
   - 首期同步落地 **Windows + Linux（Wayland 与 X11 统一走 D-Bus SNI + `com.canonical.dbusmenu`）**；
   - 领域模型与平台抽象层预留 macOS（`NSStatusItem`）语义兼容位（如 `is_template` 单色模板图标标记与点击触发降级语义），但不因 macOS 后端阻塞当前交付。
2. **原生菜单为标准底座，自绘面板作为后续可选左键扩展**：
   - 托盘标准右键菜单与心跳急救菜单统一走系统原生菜单：Windows 使用原生 `HMENU` 并通过动态加载 `uxtheme.dll`（`SetPreferredAppMode` #135 + `FlushMenuThemes` #136，失败安全降级）随应用主题切换深浅色；Linux 走 `com.canonical.dbusmenu` 交由桌面环境绘制；
   - 若未来需要复杂状态卡片（如快捷控制面板），以左键触发的可选自绘浮窗（Tray Popover）扩展，不替代原生右键菜单与急救底座。
3. **升格为 `unbound-app` 托管能力并局部修订 ADR-0014**：
   - 底层机制保留在 `unbound-platform`，`unbound-app` 负责生命周期托管：托盘事件主动唤醒主事件循环并派发为 `AppEvent::Tray`，运行器自动上报主线程心跳；
   - 支持**零窗后台常驻**：存在活跃托管托盘时允许零可见窗口保活，期间自动暂停 Vulkan 渲染进入 0 FPS 休眠，待托盘事件唤醒恢复；并提供声明式 `WindowClosePolicy`（`ExitOnLastWindow` / `HideToTray` / `Custom`）；
   - 桌面通知暂维持现有轻量接口，现代 WinRT Toast 拆分至后续独立通知子系统，避免托盘范围膨胀。
4. **多实例句柄模型、声明式菜单树与双端对称急救**：
   - 移除进程级全局单例与静态测试钩子，改为显式 `TrayId` 多实例句柄（RAII `Drop` 自动注销）；
   - 菜单采用声明式整树提交（`Action` / `CheckItem` / `RadioItem` / `Submenu` / `Separator` 与可选图标），由框架内部计算 diff 并递增 `revision`；
   - 图标支持 `Rgba`（多 DPI 像素帧）、`ThemeName`、`AppDefault`（带 `is_template` 预留位），配合 `TrayStatus`（`Active / Passive / NeedsAttention`）；
   - 跨平台点击语义诚实暴露差异：默认右键弹菜单、左键发 `Activated` 供宿主切换主窗显隐，在 GNOME AppIndicator 等不支持独立左键的宿主环境自动降级为点击弹菜单，不靠定时器伪造双击；
   - Windows（独立 `unbound-tray` 线程按多 `uID` 托管 + `TaskbarCreated` 全量重挂）与 Linux（独立 D-Bus 线程按 `/org/unbound_ui/Tray/<id>/Item|Menu` 隔离 + 监听 `StatusNotifierWatcher` 的 `NameOwnerChanged` 自动重挂）在多实例、面板自愈与心跳停滞零锁急救回调三条契约上保持 100% 行为对称。
5. **真实消费者与分层验证（对齐 ADR-0045）**：
   - `apps/showcase` 启动默认挂载真实系统托盘，并在 `systems` 页提供交互式 System Tray 控台；
   - L1 覆盖菜单 diff/revision、图标格式转换与状态机纯逻辑单测；L2 通过可注入的 `MockTrayBackend` 在无显示器 CI 覆盖事件唤醒、零窗休眠恢复、急救回调与展台控台；L4 作为 Win11/Linux 真机验收项。

## Considered Options

- **全自绘 Unbound 浮窗菜单替代原生菜单**：视觉最统一，但 Wayland 协议无法暴露托盘图标屏幕坐标，且 GUI 主线程卡死时自绘急救菜单同时失效，因此否决作为默认右键菜单底座。
- **继续停留在 `unbound-platform` 命令式函数（维持 ADR-0014 原裁决）**：会导致每个宿主重复编写事件唤醒、主线程心跳、关闭隐藏到托盘与零窗 GPU 休眠胶水，难以保证跨平台不变量，因此修订 ADR-0014 中托盘一项的裁决。
- **按最小公约数砍掉左键 `Activated` 直切窗口行为**：虽然能抹平 GNOME AppIndicator 与 Windows/KDE 差异，但破坏了 Windows 与 KDE 用户左键单击托盘切换窗口显隐的核心肌肉记忆，因此选择诚实暴露能力降级。

## Consequences

- `ADR-0014` 中「系统托盘图标」的“非框架缺陷”裁决由本 ADR 局部修订；任务栏进度与托盘气泡通知维持原裁决不变。
- `unbound-platform` 托盘模块需移除进程全局静态状态并引入可注入后端接缝，以消除 `*_for_test` 静态钩子并支撑 L2 无头并发测试。
- 宿主在 Windows 与 Linux 下可共享同一套声明式托盘菜单与心跳急救契约，同时 `apps/showcase` 成为框架首个内置真实消费者。

## 演进补充（2026-12-17）：托盘退出与多窗口 `WindowCommand::ExitApp` 契约

- 在多窗口叠加 `WindowClosePolicy::HideToTray` 场景下，托盘右键“退出应用（Quit）”及自更新“立即重启”不得复用单窗 `WindowCommand::Close`（否则仅销毁主窗与挂载其上的 `ManagedTrayHost`，其余标准窗继续存活造成托盘消失但进程未退出的孤立态）。
- 统一经由 `AppContext::exit_app()` 发出 `WindowCommand::ExitApp`：跳过所有窗口的 `HideToTray` 拦截，按“非主窗先、主窗最后”触发 `Application::on_app_exit` 后返回 `Flow::Exit`，由平台事件循环与协调器 `Drop` 完整销毁全部窗口与托管托盘。
