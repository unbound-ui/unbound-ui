# ADR-0082: 框架原生统一无头启动与运行器自动分流

Status: accepted

## 背景

`ADR-0047` 与 `ADR-0052` 已经在 `unbound-app` 中建立了原生控制面网关（`ControlPlaneGateway`）、自托管 `<app> ctl`、单窗无头宿主（`run_headless_control_host`）与多窗虚拟桌面无头宿主（`run_headless_multi_window_control_host`）。但运行器主入口（`run_multi_window_with_config`、`run_windowed_with_hooks`、`unbound_ui::run_app`）仍无条件创建操作系统窗口，导致各上层应用各自维护分叉的无头启动逻辑：

- `apps/showcase` 在 `run_gallery` 中手写 `if options.headless` 分支，绕过 `MultiWindowConfig` 的 `on_before_render` 钩子并硬编码 `1280×800`；
- `dunting` 在 `src/main.rs` 中单独维护无头单窗宿主分支并重复初始化数据面与控制面配置；
- `chahu-render-debugger` 使用私有环境变量 `CHAHU_HEADLESS`，跳过 UI 运行时并手工调用 `ControlPlaneGateway::start` + `ctrl_c` 挂起。

这种割裂造成桌面与无头双路径漂移、CLI 旗标重复声明冲突，以及终端 `Ctrl+C` 强杀导致发现清单残留。

## 决策

1. **统一启动模式（`LaunchMode` / `LaunchOptions`）与框架保留旗标**：
   - `unbound-app` 启动期按「CLI 参数优先于环境变量」统一裁决启动模式，零历史私有别名兼容：
     - `--headless` / `--headless=ui` 或 `UNBOUND_HEADLESS=1|true|ui` → `LaunchMode::HeadlessUi`（完整无头 UI 宿主，默认 L2 纯逻辑）；
     - `--headless=service` 或 `UNBOUND_HEADLESS=service` → `LaunchMode::HeadlessService`（纯服务无头宿主，跳过 UI 树与帧循环，仅托管 `ControlPlaneGateway` + `custom_commands` + `gateway_extension`）；
     - `--headless-smoke` → `LaunchMode::HeadlessSmoke`（运行固定首帧与基础布局/语义不变量自检后以退出码 0 自动退出）；
     - 其余默认 `LaunchMode::Windowed`。
   - 显式叠加 `--offscreen` 或 `UNBOUND_OFFSCREEN=1|true` 开启离屏 Vulkan 渲染（无硬件 GPU 时走 Lavapipe/SwiftShader）；显式请求离屏但初始化失败时**直接报错返回**，严禁静默降级至 L2 防假绿。
   - 默认视口尺寸直接继承 `WindowConfig`（`primary_config`）的 `width × height`，可选通过 `--headless-size <WxH>` 或 `UNBOUND_HEADLESS_SIZE=<WxH>` 覆盖。
   - 任何无头模式下自动隐含启用控制面（`policy = ControlPlanePolicy::Enabled`、`headless = true`、`allow_test_injectors = true`），不再强制要求额外传入 `--ctl`。

2. **框架保留旗标剥离与前置生命周期只读探测**：
   - 对外暴露无副作用的 `unbound_app::launch_options()`、`unbound_app::is_headless_requested()` 与 `unbound_app::app_args()`（自动剥离 `--headless*`、`--headless-smoke`、`--offscreen`、`--headless-size`、`--ctl*`），业务 CLI 解析器只需消费 `app_args()` 即可零冲突、零重复声明。
   - `unbound_app::crash` 在无头模式下自动强制禁用交互式崩溃弹窗，不依赖业务手传开关。

3. **运行器原生透明分流与钩子 100% 同构**：
   - `run_multi_window_with_config`、`run_windowed_with_hooks`（及 `run_windowed*`、`unbound_ui::run_app`）内部自动检测 `LaunchOptions` 并分流至对应无头宿主，应用只需维护**唯一一份**配置与 `factory`。
   - `HeadlessUi` / `HeadlessSmoke` 100% 复用 `on_before_render`、`control_extension`、`custom_commands` 与 `gateway_extension`，静默跳过 OS 窗口专属项（`PlatformWindow::new`、`on_window_created`、Splash、托盘、DWM 材质）。
   - 所有无头宿主内置跨平台 `SIGINT`/`SIGTERM` 优雅退出信号监听，退出时保证 `Drop` 释放 `ControlPlaneGateway` 并自动清理实例发现清单与离屏 GPU 资源。

## 权衡与备选方案

- **仅保留单一 `HeadlessUi` 档位而取消 `HeadlessService`**：虽然少一个枚举变体，但会让纯后台 IPC 服务场景（如 `chahu-render-debugger`）被迫承担无意义的 UI 树构建与帧循环开销，或再次诱发业务侧手写 `ControlPlaneGateway::start` 分叉；将其收编为框架原生档位成本极低且边界清晰。
- **`--headless` 默认开启离屏 Vulkan 并在失败时降级**：会导致纯逻辑自动化脚本平白付出 Vulkan 驱动初始化成本，且静默降级违背防假绿红线，故坚持 L2 默认 + 显式 `--offscreen` 硬失败策略。
- **保留下游私有环境变量兼容层（如 `CHAHU_HEADLESS`）**：当前无外部历史包袱，直接一刀切统一可彻底清除分裂口径。

## 影响

- 所有基于 `unbound-ui` 的桌面应用零无头样板代码即可开箱支持 `--headless`、`--headless=service`、`--headless --offscreen`、`--headless-smoke` 与 `<app> ctl`。
- `apps/showcase` 移除手写 `if options.headless` 分支；下游 `DuntingProject/dunting` 与 `ChahuProject/chahu-render-debugger` 同步升级并删除各自私有无头开关与重复宿主胶水。
- `GLOSSARY.md` 同步补充统一启动模式、纯服务无头宿主与框架保留启动旗标定义。
