# ADR-0089: 统一更新运行时桥接层、纯视图更新组件与 Showcase 发布隔离边界

- 状态：Accepted
- 日期：2026-12-12
- 相关 Issue：#1212、#1214

## 背景

`unbound-settings` 已提供内置的 `Network` 与 `Updates` 模块及其纯内存事件流，但上层桌面应用仍缺少：
1. 跨应用复用的无状态全局更新横幅（`UpdateBanner`）与导航/状态栏徽标（`UpdateStatusBadge`）；
2. 将后台检查与下载线程、镜像测速与代理热重载、启动 `auto_check`、退出 `on_exit` 延迟交接、`UpdateCoordinator` 状态投影及全部 `SettingsEvent::Network*`/`Update*` 事件封装为一体的应用更新运行时；
3. 以 `apps/showcase` 为唯一发布标的的标杆自更新闭环与组件沙箱隔离约定。

若由每个宿主应用各自编写后台线程胶水与事件分发逻辑，不仅会产生大量重复样板代码，也容易在权限边界、暂停续传和退出交接上出现行为分叉。

## 决策

### 1. 严格分层零 I/O 边界

- **Layer 1（`unbound-widgets` / `unbound-settings`）**：保持 100% 纯内存与零磁盘/网络 I/O，严禁反向依赖 `unbound-updater`。全局 `UpdateBanner` 与 `UpdateStatusBadge` 仅消费无状态数据投影与回调。
- **Layer 2（`unbound-updater`）**：单向依赖 `pengj-updater`（含纯 `std` 通用外部更新器执行体 `external_updater::run_cli`）与 `unbound-settings`，新增 `AppUpdaterConfig`、`AppUpdaterRuntime`、`UpdateSettingsBridge` 以及面向横幅/徽标的纯数据投影 `UpdateBannerSnapshot` / `UpdateStatusBadgeSnapshot`。
- 下游桌面宿主仅需提供 `AppUpdaterConfig`（仓库、应用名、当前版本、通道、外部更新器名与可选 `ManifestSignatureVerifier`），将 `SettingsEvent` 交由 `UpdateSettingsBridge::handle_event` 分发，并在启动与退出时分别调用 `maybe_trigger_startup_auto_check()` / `on_exit()`。

### 2. 三类安装目录权限边界分工

- **`WritableUserOrPortable`（用户可写或便携目录）**：执行增量差分下载与隔离暂存，通过薄外部更新器（委托 `pengj_updater::external_updater::run_cli`）执行多文件原子事务替换。
- **`RequiresElevationUac`（Windows 受保护系统目录，如 `Program Files`）**：同样执行增量差分下载与隔离暂存，交接阶段由 `handoff` 经 `ShellExecuteW("runas")` UAC 提权拉起薄外部更新器完成原子替换，完整保留增量省流优势；全量安装器仅作首次安装或企业静默部署兜底。
- **`ManagedReadOnly`（Linux `/usr`、`/opt`、`.deb` 等只读包管理器受管目录）**：允许只读检查更新并推导三联手动下载链接（镜像直链 / 原站直链 / Release 页面），严格阻断应用内下载、原地覆写与外部更新器拉起，并进入 `UpdatePhaseState::ExternallyManaged` 引导用户手动升级。

### 3. Showcase 标杆验收与演示沙箱隔离

- `unbound-ui` 仓库发布流水线严格只发布 `apps/showcase`（`showcase` + 薄入口 `showcase-updater`），明确排除 `apps/gallery` 与 `tools/uipi-probe`。
- Showcase 的 `Settings -> Network / Updates` 与主壳层横幅/徽标 100% 接入真实 `AppUpdaterRuntime`；`Components` 展示页中的更新横幅/徽标交互沙箱维持独立模拟状态，绝不污染真实更新状态机。

## 后果

- 所有基于 `unbound-ui` 的桌面应用均可以零样板方式复用统一的更新运行时、网络代理热重载、镜像测速与延迟重启交接体验；
- 通用外部更新器执行体下沉至零第三方依赖的 `pengj-updater`，下游宿主仅需极简薄入口二进制，显著缩小更新器体积并消除重复维护；
- `unbound-updater` 通过 `UpdaterBackend` 高层接缝可 100% 离线确定性测试全链路事件与三类权限边界。
