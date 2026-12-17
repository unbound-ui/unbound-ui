---
id: 2026-12-17-app-exit-command-and-hook
kind: breaking
crates:
  - unbound-app
  - unbound-updater-ui
adrs:
  - ADR-0023
  - ADR-0059
summary: 在 unbound-app 新增与单窗关闭正交的进程级退出原语 WindowCommand::ExitApp、AppContext::exit_app() / AppRuntime::exit_app() 与退出前同步清理钩子 Application::on_app_exit，并明确多窗口宿主退出与更新重启交接迁移契约。
verification:
  - cargo clippy --no-deps -p unbound-app -p showcase -p unbound-updater-ui --lib --tests --bins -- -D warnings
  - cargo check -p showcase --bin showcase
  - cargo nextest run -p unbound-app --lib --tests
  - cargo nextest run -p showcase
  - just gate-check
---

## 变更摘要

- **破坏性变更（`WindowCommand::ExitApp`）**：
  - `unbound_app::WindowCommand` 新增进程级退出变体 `WindowCommand::ExitApp`（未标注 `#[non_exhaustive]`，保留编译期穷尽 `match` 检查）。
  - 既有 `WindowCommand::RequestClose`、`WindowCommand::Close`、`WindowCommand::CloseWindow(WindowId)`、`WindowCommand::CloseFloatingWindow(WindowId)` 与 `WindowClosePolicy` 保持纯单窗语义，100% 向后兼容。
- **新增应用级退出便捷方法与每窗同步清理钩子**：
  - 新增 `AppContext::exit_app(&mut self)` 与 `AppRuntime::exit_app(&mut self)`，向窗口命令队列推入 `WindowCommand::ExitApp`，无条件跳过所有窗口的 `WindowClosePolicy` 与 `HideToTray`。
  - 在 `Application` trait 新增默认空实现的不可拦截同步钩子 `fn on_app_exit(&mut self, _state: &mut Self::State, _ctx: &mut AppContext) {}`：
    - 无论进程经由 `WindowCommand::ExitApp` 还是自然关闭最后一个 `WindowRole::Standard` 窗口触发退出，单窗运行器、多窗协调器与无头控制面宿主均会在销毁渲染资源与 `drop` 运行时之前，按**非主窗先、主窗最后**的确定性顺序对全部仍存活窗口各触发恰好一次 `on_app_exit`；
    - 每窗维护幂等防重入标记，钩子执行期间新推入的任何 `WindowCommand`（如再开窗、嵌套关窗或重复 `ExitApp`）一律排空忽略；
    - Live 路径执行完全部 `on_app_exit` 后直接返回 `Flow::Exit`，交由原生平台事件循环与协调器 `Drop` 零残留销毁全部窗口句柄、Vulkan 表面与托管系统托盘；Headless 路径同步清空窗口注册表（含浮窗与调试窗）。
- **更新桥接与参考实现对齐**：
  - `unbound_updater_ui::BridgeHostAction::RequestAppExitAfterHandoff` 文档注释明确要求多窗口宿主调用 `ctx.exit_app()` 而非单窗 `WindowCommand::Close`，防止残留标准窗导致外部更新器等待主进程 PID 退出时超时卡死。

## 迁移步骤

1. **补齐自定义 `match WindowCommand` 的 `WindowCommand::ExitApp` 分支**（若宿主自行消费 `WindowCommand`）：

```rust
match cmd {
    WindowCommand::Close => {
        // 仅关闭当前窗口
    }
    WindowCommand::ExitApp => {
        // 触发整个进程有序退出，跳过 WindowClosePolicy / HideToTray
    }
    // ...
}
```

2. **将多窗口宿主中的应用级退出入口迁移至 `ctx.exit_app()`**：
   - 系统托盘菜单“退出应用（Quit）”；
   - 自更新横幅“立即重启”与设置页 `BridgeHostAction::RequestAppExitAfterHandoff`；
   - 菜单栏 / 快捷键应用级退出（区别于单窗“关闭当前窗口”）。

```rust
// Before（多窗口下仅关闭当前窗及挂载托盘，其余标准窗残留且进程不退出）
ctx.push_window_command(WindowCommand::Close);

// After（无条件关闭全部窗口、注销托盘并有序退出整个进程）
ctx.exit_app();
```

3. **在 `Application::on_app_exit` 中实现按窗口角色分治的退出前收尾**：
   - 副窗（非主窗）仅释放本窗瞬态租约与后台任务，不覆写主窗全局几何与持久化配置；
   - 主窗（保证最后执行）完成唯一一次全局配置刷盘与延迟更新交接（若此前已通过 `RequestAppExitAfterHandoff` 拉起外部更新器，须通过原子标记跳过延迟交接防重复拉起）。
