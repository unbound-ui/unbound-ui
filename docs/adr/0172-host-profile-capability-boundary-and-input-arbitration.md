# ADR-0172：桌面应用与裸表面宿主能力边界、调试工具与输入仲裁契约

- **状态**：已采纳（关联父 Spec `#2910`，工单 `#2911`–`#2918`）
- **日期**：2026-12-26
- **交叉引用**：延伸 [ADR-0023](0023-multi-window-shared-vkdevice-runner.md)、[ADR-0104](0104-unified-native-headless-launch.md)、[ADR-0117](0117-managed-offscreen-snapshot-downsample-and-sandbox-capture.md)、[ADR-0165](0165-unified-focus-navigation-and-contract-gate.md)、[ADR-0166](0166-event-routing-scroll-and-layer-unification.md)

## 背景

此前 `unbound-ui` 的窗口启动器、输入分发、调试工具与崩溃治理隐式假设所有接入方均为传统桌面应用外壳，导致若干桌面专属默认行为在平台层与应用层被无条件激活：

1. 单窗运行器无条件覆写 `decorations = false` 并注入框架默认窗口图标、桌面预热、外部拖拽 HUD 与跨窗停靠协调器；
2. 全局无条件对普通只读文本弹出内置右键复制兜底菜单；
3. `ScaleOsdConfig::disabled()` 未同步关闭 `ctrl_wheel_zoom`，且 `CommandRegistry` 默认注入 40 余条桌面壳全局快捷键；
4. DevTools（单键 `F12`）、性能浮层（旧单键 `F9` 旁路 `managed_hotkey`）与 UI 3D 爆炸视图（默认热键）存在误触与冲突风险；
5. 单窗 `run_windowed*` 与多窗 `run_multi_window` / `MultiWindowConfig::new` 提供隐式默认 `DesktopApp` 入口，调用方在编译期无法感知自己是否意外退化成了桌面应用外壳。

当实时渲染程序、游戏宿主（如 `unbound-engine`）或自定义 3D 视口应用嵌入 `unbound-ui` 时，上述桌面行为会静默泄漏进业务画面，破坏游玩手感与视觉一致性。

## 核心决策

### 1. 跨层边界与唯一事实源（`HostCapabilities` / `HostProfile`）

- **平台层保持纯 OS 原语**：`unbound-platform::WindowConfig` 不引入产品形态枚举，仅新增 `enable_file_drop` 与 `enable_a11y` 两个显式开关；运行器严禁无条件覆写调用方传入的 `decorations`。
- **应用层唯一事实源**：在 `unbound-app` 定义 `HostCapabilities` 结构体与两态命名预设 `HostProfile::{DesktopApp, BareSurface}`（同步导出至 `unbound-ui` 顶层门面）。两者均刻意**不实现 `Default`**，强制调用方在编译期显式声明宿主形态，且支持通过链式 `with_*` 或结构体更新语法按字段显式覆写。
- **零游戏术语下渗**：`unbound-platform` 与 `unbound-app` 统一使用领域中性术语（`DesktopApp` / `BareSurface`），严禁引入 `GameHost` / `EditorHost` 等上层引擎概念。
- **单调合取收敛**：`HostCapabilities::apply_to_window_config` 绝不修改 `config.decorations`，并对 `enable_file_drop` 与 `enable_a11y` 执行单调合取（`config.xxx && self.xxx`），使调用方或宿主能力任一侧显式关闭均生效。

### 2. 编译期防呆与单窗粒度多窗装配（Expand–Contract 收口）

- **移除隐式默认 `DesktopApp` 入口**：完成仓内全部示例与演示程序迁移后，移除 `run_windowed`、`run_windowed_with_hwnd`、`run_windowed_with_frame_callback`、`run_windowed_with_hooks`、`run_windowed_with_before_render_context`、`run_multi_window`、`MultiWindowConfig::new` 与 `Default for MultiWindowConfig`。
- **显式启动入口**：
  - 单窗统一使用 `run_windowed_with_host(HostProfile, app, config)`、`run_windowed_with_options(WindowedRunOptions<A>)` 或 `run_windowed_with_options_and_launch`（`WindowedRunOptions` 不实现 `Default`）；
  - 多窗统一使用 `run_multi_window_with_host(HostProfile, primary_config, factory)` 或 `MultiWindowConfig::with_host` / `with_host_capabilities` + `run_multi_window_with_host_config`（或 `run_multi_window_with_config`）。
- **按单窗口粒度绑定**：多窗运行器允许每个窗口独立持有 `HostCapabilities`，支持纯多屏 `BareSurface` 以及「`BareSurface` 主窗 + `DesktopApp` 独立调试窗/次窗」混合拓扑；`BareSurface` 跳过框架默认图标、桌面启动预热、托管外部拖拽 HUD（与 `platform_file_drop` 独立解耦）及跨窗停靠协调器。

### 3. 调试工具、审查拦截模式与统一性能浮层

- **DevTools 宿主门控**：`BareSurface` 默认 `devtools = false`（零泄漏基线）；显式开启时不依赖 `debug_assertions`，禁用单键 `F12`，统一使用 `Ctrl+Shift+I`（面板开关）与 `Ctrl+Shift+C`（切换审查拦截模式）。`DesktopApp` 保留原有 `F12`、`Ctrl+Shift+I`、`Ctrl+Shift+C`。
- **审查拦截模式（Inspect Intercept Lock）**：常规游戏态默认关闭（零右键菜单注入、零 `Shift+右键` 钩子）；开启后全量吸收视口指针、滚轮与调试右键事件（检查元素、复制截图等），绝不穿透至底层画面；按 `Esc`、关闭开关或关闭 DevTools 立即退出并恢复 100% 透传。
- **统一性能浮层收口**：性能浮层 UI 归属 `unbound-app`；`BareSurface` 下默认隐藏且开启后默认鼠标穿透（不抢焦点与 `F6` 地标）。全局将默认快捷键由 `F9` 迁移至 `Ctrl+Shift+O`，淘汰旧 `managed_hotkey` 单键旁路，统一收口到 `CommandRegistry` 的 `PERF_MONITOR_TOGGLE` 命令，维持 `PerformanceCollector::snapshot()` 稳定公开只读契约。
- **UI 3D 爆炸视图去默认热键**：`Exploded View` 受 `devtools` 总开关门控，全局移除默认快捷键（`EXPLODED_VIEW_TOGGLE` 默认无绑定，仅通过界面按钮或命令面板触发并允许用户在快捷键管理器中自行绑定）；激活期间指针事件完全隔离，按 `Esc` 退出。

### 4. 非调试右键、缩放与快捷键分层仲裁 + 局部输入直通域

- **右键兜底收口**：`BareSurface` 默认关闭全局普通只读文本右键复制兜底（`text_context_menu_fallback = false`），仅对显式可编辑输入控件或显式 opt-in 的可选文本区保留标准编辑/选择右键菜单。
- **缩放缺陷修复与裁剪**：修复 `ScaleOsdConfig::disabled()` 未同步关闭 `ctrl_wheel_zoom` 的缺陷；`BareSurface` 下 `scale_osd = false`，彻底关闭 `ScaleOsd`、`ctrl_wheel_zoom` 与 `VIEW_ZOOM_*`。
- **命令注册表分层**：将 `CommandRegistry` 内置命令拆分为 `BuiltinCommandGroup::WidgetContext` 与 `BuiltinCommandGroup::DesktopShell`，按 `HostCapabilities::desktop_commands` 分层注册；`BareSurface` 不注册 `F6`、`Ctrl+F`、`Ctrl+Shift+P`、`Ctrl+K, Ctrl+S` 等桌面壳全局命令，无 UI 焦点时按键与滚轮 100% 透传。
- **局部输入直通域（Local Input Passthrough Scope）**：通过 `FocusScope::with_input_passthrough(true)` / `ViewBuilder::input_passthrough_scope` 为混合态编辑器（整窗 `DesktopApp`）提供视口级直通域标记；命中或聚焦该子树时局部套用 `BareSurface` 放行规则，焦点移回编辑器面板时自动恢复桌面交互，避免运行期动态覆写整窗 `HostCapabilities`。

### 5. 崩溃治理预设、无头自动分流与控制面策略

- **裸表面崩溃预设**：在 `unbound-app::crash::CrashPreset` 新增 `BareSurface` 档位，默认关闭交互弹窗、剪贴板覆盖、全内存转储与主线程看门狗，保留原生硬件崩溃守卫与无锁帧飞行记录仪。
- **无头分流与控制面优先级**：`HostCapabilities` 暴露 `allow_headless_routing`（默认 `true`）与 `control_plane_policy`（默认 `ControlPlanePolicy::Auto`，Release 常规启动零监听零开销）。判定优先级严格遵循：环境变量 Kill Switch（最高） > `ControlPlanePolicy::Disabled`（绝不被启动参数静默覆写） > `ControlPlanePolicy::Enabled` > `ControlPlanePolicy::Auto`。

## 已否决方案

1. **保留隐式默认 `DesktopApp` 的旧启动签名重载**：违背编译期防呆原则，调用方易遗漏宿主声明而静默退化成桌面壳。
2. **在 `unbound-app` 增加 `GameHost` / `EditorHost` 变体**：污染通用 UI 框架边界；编辑器内嵌视口由 `DesktopApp` + 局部输入直通域无损表达。
3. **在 `BareSurface` 下移除 DevTools 或保留 `F12` / `F9` / 爆炸视图默认热键**：早期游戏发布版仍需轻量 UI 合成调试，而单键 `F12` / `F9` 与游戏快捷键冲突且易误触。
4. **进出 PIE 时运行期动态覆写整窗 `HostCapabilities`**：会导致编辑器侧边栏与控制台同时丧失桌面交互并引入状态恢复竞态。
5. **多窗进程仅支持全局单一 `HostProfile`**：会破坏「`BareSurface` 主窗 + `DesktopApp` 独立调试窗」混合形态。

## 影响与迁移

- 破坏性签名变更与默认热键迁移步骤已完整记录于迁移账本 `docs/migrations/2026-12-26-host-profile-explicit-entry-and-hotkey-migration.md`。
- 本 ADR 构成跨仓宿主解耦 **Wave 1（`unbound-ui` 上游基座）** 收口基线，下游 Wave 2（`unbound-engine#209`）将基于本基线消费迁移账本并实现游戏引擎侧宿主适配。
