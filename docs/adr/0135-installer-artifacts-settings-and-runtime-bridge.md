# ADR 0135：条件内置安装产物设置模块、零重依赖运行时桥接与跨仓维护协议架构

- **Status**: accepted
- **关联议题**：#1940（主 Spec）、#1941（Layer 1 设置模块）、#1942（Layer 2 桥接运行时与门面默认接线）、#1943（Showcase 运行时接入、独立沙箱与架构沉淀）
- **演进关系**：承接 `ADR-0062`（状态持久化与核心层零磁盘 I/O 红线）、`ADR-0078`（图标色彩分层与单色正文约束）、`ADR-0079`（Win11 `SettingsCard` 几何一致性）、`ADR-0089`（Layer 1 / Layer 2 更新桥接分层与 Showcase 组件沙箱隔离范式）与 `ADR-0114`（三段式设置侧栏与统一设置中心架构）；跨仓协同 `unbound-installer` Phase 1 `ADR-0005`（纯 Stub 维护代理与版本化 JSON 协议 v1）。

## Context

使用 `unbound-ui` 构建的桌面应用（如 `dunting`、`chahu-render-debugger`、`showcase`）通过 `unbound-installer` 安装后，面临两类长期架构矛盾：

1. **安装后产物维护入口缺失与自更新器职责边界**：应用内自更新器（`unbound-updater`）仅同步 `.unbound-installer-receipt.json` 的版本与已安装文件清单，严禁触碰或复活桌面/开始菜单快捷方式、PATH 环境变量或文件关联等安装产物（遵守安装器“已删可选快捷方式不复活”契约）。当用户误删快捷方式或希望调整系统集成项时，设置中心缺乏统一的声明式管理入口。
2. **多运行形态自动感知与零耦合约束**：同一份桌面应用二进制可能以安装器安装态、便携版 ZIP、Linux `.deb` 系统包或 `cargo run` 本地开发态运行，且部分下游应用（如 `pengj-env-gui`）完全不接入 `unbound-installer`。若在编译期写死设置入口，会在非安装态产生无效控件或报错；若让 `unbound-ui` 直接依赖 `unbound-installer` crate，则会与 `unbound-installer-ui -> unbound-ui` 形成跨仓循环依赖，并导致所有应用背负 Win32 COM/Shell 依赖与编译期锁死产物枚举。

## Decision

### 1. 严格双层零 I/O 与零重依赖分层（`unbound-settings` / `unbound-installer-bridge` / `unbound-ui`）

- **Layer 1（`crates/unbound-settings`，100% 纯内存零 I/O）**：
  - 新增第 8 个内置设置模块 `BuiltinSettingsModule::Installation`，默认位于 `SettingsSidebarZone::System`、`Updates` 之上，标记 `conditional = true`；宿主仍可通过 `without_module(BuiltinSettingsModule::Installation)` 显式裁剪。
  - 保持既有 `SettingsRegistry::project_sidebar` 与 `project_sidebar_with_overlay` 签名 100% 向后兼容并默认过滤未激活条件模块，新增 `project_sidebar_for_state` 供显式状态投影；`render_settings_view`、`SettingsSearchIndex` 及活跃页校验统一按 `state.install_artifacts.is_available()` 过滤，当模块隐藏且当前活跃页为 `Installation` 时自动回退至首个可见模块。
  - 定义纯内存模型 `InstallArtifactsState`（默认 `Unavailable`）、`InstallArtifactDescriptor`、`InstallArtifactCategory`（`Shortcuts` / `SystemIntegration` / `Maintenance`）、`InstallArtifactKind`（`Toggle` / `Action`）、`InstallArtifactStatus`（`Present` / `Missing` / `Drifted` / `Unavailable`）及 5 个强类型事件 `SettingsEvent::InstallArtifact*`（`Refresh` / `SetEnabled` / `Repair` / `ApplyBatch` / `DiscardPending`），严禁出现任何 `std::fs` 或 `std::process::Command`。
  - 图标色彩严格遵循 `ADR-0078`：仅侧栏 L1 分类轨使用 `FluentColorIcon`，页面正文卡片统一使用单色 `FluentIcon`（`Link` / `Terminal` / `Settings` / `Refresh` / `Shield`），并完全复用 `SettingsPage` / `SettingsSection` / `SettingsCardGroup` / `SettingsCard`。
- **Layer 2（新建独立轻量子 crate `crates/unbound-installer-bridge`）**：
  - 仅依赖标准库、`serde`、`serde_json` 与 `unbound-settings`——**零 Win32 FFI crate、零网络库、与 `updater` feature 完全解耦、严禁依赖任何 `unbound-installer*` crate**。
  - 定义测试与沙箱最高层接缝 `InstallArtifactsBackend`，提供纯标准库 `DefaultInstallArtifactsBackend`、后台异步运行时 `InstallArtifactsRuntime`（独立线程 + `WakeCallback` 唤醒静止的 `FramePacer`）以及设置事件适配器 `InstallArtifactsSettingsBridge`。
- **`unbound-ui` 门面默认零样板接线**：
  - `crates/unbound-ui` 默认启用并重导出 `unbound-installer-bridge` 及 `create_default_install_artifacts_bridge`、`bind_install_artifacts_wake`、`route_settings_event_with_install_artifacts` 辅助函数，使接入 `SettingsRegistry::with_default_modules()` 的应用在安装态自动生效、非安装态自动隐身。

### 2. 跨仓版本化维护协议（`InstallArtifactsProtocol` v1）与零开销自动探测

- **协议边界（`protocol_version = 1`）**：
  - `unbound-installer` 安装目录留存的纯 Stub 卸载程序作为 OS 集成与收据写回的唯一真相源，提供 `artifacts query --json` 与 `artifacts apply --plan-file <p> --result-file <r>` 两个无头维护子命令。
  - 反序列化默认忽略未知字段，并对未来新增的产物分类、交互形态与状态提供优雅前向降级，确保未来安装器扩展新产物时无需修改或重编 `unbound-ui`。
  - **原始注册表隔离不变量**：协议与 UI 严禁将底层 `[[registry_entries]]` 1-to-1 自动暴露为设置开关，防止污染设置页并与业务自有系统集成冲突。
- **高性能零污染探测与旧版 Stub 静默降级**：
  - 后台启动探测首步对 `exe_dir/.unbound-installer-receipt.json` 执行单次 `std::fs::metadata()` 检查；**文件不存在时立即返回 `Ok(None)`，不拉起任何子进程**，实现便携版/开发态/未接入应用零启动开销与零报错隐身。
  - 存量不支持 `artifacts` 子命令的旧版 `uninstall.exe` 退出非零时，探测层静默判定为不可用并隐藏模块。
- **提权临时文件安全与无窗调用**：
  - Windows 调用子进程通过 `std::os::windows::process::CommandExt::creation_flags(CREATE_NO_WINDOW)` 隐藏控制台黑框（零 Win32 FFI crate）。
  - 每次 `apply` 在当前用户临时目录下创建独立随机子目录（Unix 显式设置 `0o700`，拒绝复用已有目录）存放 `--plan-file` 与 `--result-file`，回读完成后由 RAII 守卫立即删除；提权子进程侧校验非符号链接/重解析点。

### 3. 双层多语言（i18n）、分作用域 UAC 状态机与进页防抖刷新

- **双层多语言归属**：
  - 已知 `builtin_i18n_key`（桌面快捷方式、开始菜单快捷方式、PATH、文件关联）优先映射至 `unbound-settings` 内置 7 语种原生文案（`EnUs` / `ZhCn` / `ZhTw` / `JaJp` / `KoKr` / `DeDe` / `FrFr`）；
  - 未来扩展产物（无已知 `builtin_i18n_key`）自动回退消费协议下发的 `LocalizedText`（按当前 `Locale` 匹配并兜底 `en`）；两类文本均纳入 `SettingsSearchIndex` 支持跨语种检索。
- **分作用域交互与强制产物约束**：
  - `PerUser`（零 UAC）：点击开关或「修复」立即在后台异步执行并展示卡片内加载态与错误反馈。
  - Windows `PerMachine`（`elevation_supported = true`）：页顶展示管理员提权说明，进入**暂存草稿 + 单次 UAC 批量提交**模式（带 `Shield` 图标的「应用更改」与「放弃更改」按钮）；用户取消 UAC（`ElevationCancelled`）时优雅保留全部草稿并展示取消提示，避免多次弹窗打断。
  - Linux `PerMachine`（`elevation_supported = false`）：自动降级为只读状态展示并提示需在终端以 `sudo` 执行对应维护命令。
  - `mandatory = true` 产物不可关闭，仅在 `Missing` / `Drifted` 态允许触发「修复」。
- **外部漂移刷新**：每次切换进入 `Installation` 设置页时，在 `INSTALL_ARTIFACTS_REFRESH_DEBOUNCE_MS`（`1500ms`）防抖窗口外自动触发后台 `InstallArtifactRefresh`，并在页顶保留显式「重新检查」按钮。

### 4. Showcase 真实运行时接入与组件沙箱隔离（承接 ADR-0089 §3）

- `apps/showcase` 设置中心通过 `InstallArtifactsSettingsBridge` 接入真实后台运行时与 `AppEventSender` 唤醒闭环，开发态与便携态自动隐身、安装态自动显现。
- 在 `Components -> SettingsCard` 展厅中参照 `update_sandbox` 范式提供完全隔离的 `install_artifacts_sandbox` 模拟预览面板（支持 `Unavailable` / `PerUser` / Windows `PerMachine` 含模拟 UAC 取消 / Linux `PerMachine` / 含未知扩展产物 5 态切换），严禁触碰真实运行时状态；并补充 `--install-artifacts-preview <preset>` CLI 参数供 Windows 视觉交付采集。

## Rejected Alternatives

1. **抽离共享 Rust 执行库供 `unbound-ui` 与 `unbound-installer` 共同依赖**：会引入跨仓循环依赖与 Win32 COM/Shell 体积膨胀，且编译期锁死产物枚举，无法支持未来安装器独立扩展新产物。
2. **在 `unbound-ui` 侧直接读取收据并重实现 `.lnk`/`.desktop`/PATH 操作**：破坏 `unbound-installer` 唯一真相源原则，重复维护 AUMID、XDG 与事务回滚逻辑。
3. **将安装产物桥接并入 `unbound-updater-ui` / `updater` feature**：会将安装产物管理与在线自更新器强绑定，导致仅使用 `unbound-installer` 的应用无法启用。
4. **在 `unbound-settings` 内直接执行 `std::fs::metadata` 探测收据**：直接违反 `ADR-0062` / `ADR-0089` 的 Layer 1 纯内存零 I/O 红线。
5. **将安装产物塞入 `BuiltinSettingsModule::Updates` 底部区块**：违背 Win11 设置信息架构，且裁剪 `Updates` 的应用会连带丢失入口。
6. **全作用域即点即用或在桥接层直接调 Win32 FFI 提权**：前者导致 `PerMachine` 连续操作反复弹 UAC；后者污染 `unbound-installer-bridge` 的纯标准库零重依赖边界。
7. **将原始 `[[registry_entries]]` 1-to-1 自动暴露为设置开关**：会把底层技术注册表项泄露给终端用户，并与业务自有系统集成设置冲突。

## Consequences

- **正面收益**：
  - 下游基于 `unbound-ui` 的桌面应用在安装态零样板获得跨语种、可扩展、支持搜索与分作用域 UAC 批处理的安装产物设置页；便携版、开发态及未接入安装器的应用（如 `pengj-env-gui`）自动零开销隐身。
  - `unbound-settings` 与 `unbound-installer-bridge` 通过 `InstallArtifactsBackend` 接缝实现 100% 离线确定性测试，不依赖 `unbound-installer` 二进制即可独立演进与回归。
  - `apps/showcase` 同时提供真实运行时接线、隔离组件沙箱与 CLI 视觉采集入口，完整闭环视觉验收。
- **权衡与后续**：
  - 安装态维护能力依赖同目录 `uninstall.exe`/`uninstall` 升级至支持 `artifacts` Protocol v1 的 `unbound-installer` 版本；旧版卸载程序静默隐藏该模块，待下次安装包升级后自动激活。
