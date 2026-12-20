---
name: unbound-app-control
description: >-
  基于 unbound-ui / unbound-app 框架构建的原生桌面应用的通用自动化与远程控制规范：
  覆盖 4 种启动模式（--headless=service、--headless --offscreen、GUI + --ctl / UNBOUND_CTL=1、
  Debug 默认开启）、ControlPlanePolicy::Auto 行为、LocalIpc 控制面（<app> ctl）、
  MCP (/mcp)、多实例 --pid 寻址、PowerShell UTF-8 与 JSON 传参防坑，以及严禁 Win32 激活窗口
  或键鼠模拟操作界面的硬性禁令。
  Triggers: unbound-app, unbound-ui, ctl, headless, --headless=service, --ctl, UNBOUND_CTL, 控制面, 后台控制, 远程操作软件, 自动化控制, 无头模式, MCP, 语义树, 离屏截图.
---

# unbound-app 原生应用控制与自动化操作规范

本技能适用于所有基于 `unbound-ui` / `unbound-app` 框架构建的纯 Rust 原生桌面应用。框架内建单二进制 `LocalIpc` 控制面（Windows 命名管道 / Unix Domain Socket）与可选回环 HTTP/MCP 通道，Agent **必须**通过控制面而非桌面模拟来操作应用。

> ⚠️ **硬性禁令（严禁退化到 GUI 模拟）**：
> * **严禁**调用 Win32 `SetForegroundWindow` / `ShowWindow` / `SendKeys` / `keybd_event` / `mouse_event` / 坐标点击或任何桌面自动化工具去激活、抢焦点或点击应用窗口——这会打扰用户且极易误触。
> * **严禁**调用 Playwright / Chrome DevTools / 浏览器端口去「验证界面」：`unbound-ui` 应用为纯 Rust 原生 GPU 窗口，不存在 WebView2、Vite 或浏览器前端。
> * **严禁**在控制面不可达时退化为键鼠模拟；应按下方决策树拉起独立 `--headless=service` 实例或带 `--ctl` 的实例。

---

## 一、控制面策略与 4 种运行模式

`unbound-app` 的默认控制面策略为 `ControlPlanePolicy::Auto`（遵循 CLI 参数优先于环境变量，见 ADR-0082）：

| 构建 / 启动方式 | 控制面默认状态 | 说明 |
| :--- | :--- | :--- |
| **Debug / 测试构建** | 默认开启 | 除非显式传 `--no-ctl` 或 `UNBOUND_CTL=0` |
| **Release 常规 GUI** | **默认关闭** | 避免常驻暴露端口；需显式传 `--ctl` 或 `UNBOUND_CTL=1` 才开启 |
| **任意无头模式（`--headless*`）** | **强制开启** | 自动设为 `ControlPlanePolicy::Enabled`，不受 Release 默认关闭限制 |
| **全局 Kill Switch** | **强制关闭** | `UNBOUND_CONTROL_PLANE=off\|0\|false` 或 `UNBOUND_CTL=0\|false\|off` 优先级最高 |

### 四种标准启动模式

1. **纯服务无头模式（后台业务操作首选）**：
   ```powershell
   <app>.exe --headless=service
   # 或环境变量：UNBOUND_HEADLESS=service
   ```
   不创建窗口、不初始化 GPU 渲染器，仅托管 `LocalIpc` 控制面与 `ext app.*` 业务扩展命令。启动极快、零桌面打扰，**不会干扰用户正在运行的 Release GUI 窗口**。

2. **无头 UI / 离屏渲染模式（UI 回归与离屏截图首选）**：
   ```powershell
   <app>.exe --headless --offscreen [--headless-size 1280x720]
   # 或 UNBOUND_HEADLESS=ui / UNBOUND_OFFSCREEN=1
   ```
   完整运行 UI 布局、语义树与离屏 Vulkan 渲染，支持 `ctl tree / find / act / inspect / screenshot`。另有 `--headless-smoke` 可推进固定帧数校验基础不变量后自动退出。

3. **带控制面的常规 GUI 模式（需要与可见窗口联调时）**：
   ```powershell
   <app>.exe --ctl [--ctl-http] [--ctl-test-injectors]
   # 或 UNBOUND_CTL=1
   ```
   在可见桌面窗口上开启控制面。注意：Release 常规 GUI 默认禁止测试注入器（`dnd`/`clock` 等返回 403），仅无头模式、Debug 构建或显式 `--ctl-test-injectors` 允许。

4. **MCP 协议接入（给支持 MCP 的 Agent 工具链直连）**：
   * 单命令桥接：`<app>.exe ctl mcp`（将 LocalIpc 暴露为 stdio MCP）
   * 或启用 `--ctl-http` 后直接对接回环 HTTP `/mcp` 端点。

---

## 二、标准决策树（Agent 接手任务时按顺序执行）

1. **先探测现有控制面实例**：
   ```powershell
   <app>.exe ctl status
   ```
   若命中目标活跃实例（例如 Debug 后台实例或带 `--ctl` 启动的实例），记录其 PID 并直接用 `--pid <pid>` 精确寻址。

2. **若仅存在未开启 `--ctl` 的 Release GUI 实例（`ctl status` 报错或无实例）**：
   * **绝对不要**杀掉用户的 GUI 窗口，也**绝对不要**去激活或点击它。
   * **仅做业务操作**（启动预设、查询状态、触发任务、读写配置等）：临时拉起一个独立后台进程 `<app>.exe --headless=service`，记录其 `$svcPid`，后续所有命令统一带 `--pid $svcPid`：
     ```powershell
     <app>.exe ctl --pid $svcPid cmd list --json
     <app>.exe ctl --pid $svcPid ext app.<命令名> '{"键":"值"}'
     ```
     **任务结束后务必清理**自己拉起的临时 `$svcPid`，避免残留后台进程。
   * **需要验证 UI 布局、语义交互或截图**：拉起 `<app>.exe --headless --offscreen`（或仓库封装的后台开发任务），通过 `--pid <pid>` 驱动 `ctl tree / find / act / inspect / screenshot`。

---

## 三、控制面自省与常用子命令

**自省铁律**：严禁猜命令名、严禁猜 JSON 字段名、严禁翻源码猜参数。动工前先自省：

```powershell
# 列出全部内置命令与业务扩展命令（含 risk 与 paramsSchema）
<app>.exe ctl [--pid <pid>] cmd list
<app>.exe ctl [--pid <pid>] cmd list --json
```

### 常用 `ctl` 子命令速查

| 分类 | 命令示例 | 用途 |
| :--- | :--- | :--- |
| 实例发现 | `ctl status` / `ctl windows` | 查看活跃控制面实例与窗口列表 |
| 业务扩展 | `ctl ext app.<方法名> ['{...}']` | 在后台工作线程执行业务命令，不阻塞 UI 帧 |
| 语义树检索 | `ctl tree` / `ctl find --role button --name-contains "启动"` | 读取语义树或按角色/名称/焦点查询节点 |
| 语义交互 | `ctl act <node> click` / `ctl click <node>` / `ctl type <node> <text>` | 驱动语义动作（click/focus/toggle/set-text/select-option/scroll） |
| 布局与渲染诊断 | `ctl inspect` / `ctl screenshot [out.png]` / `ctl render <capture\|diag>` | 运行 7 条无头几何规则、离屏截图或渲染诊断 |
| 性能与开发者工具 | `ctl perf <snapshot\|memory\|vram>` / `ctl devtools navigate ...` | 采集性能/显存快照或控制 DevTools 面板 |
| 异步作业模式 | 提交作业 → 轮询查询 → 拉取结果 | 耗时业务命令遵循两步式异步作业契约，避免单次调用超时 |

全局通用选项位于 `<subcommand>` 之前：`--pid <pid>`、`--window <main|focused|id>`、`--addr <host:port>`、`--launch`、`--json`、`--no-auth`。

---

## 四、Windows / PowerShell 防坑铁律

1. **UTF-8 输出编码（中文系统必设）**：
   `<app>.exe ctl` 输出 UTF-8，而中文 Windows PowerShell 捕获外部命令默认按 GBK 解码，直接导致中文乱码与 `ConvertFrom-Json` 失败。脚本开头**必须**先执行：
   ```powershell
   [Console]::OutputEncoding = [System.Text.Encoding]::UTF8
   $OutputEncoding = [System.Text.Encoding]::UTF8
   ```

2. **安全传递 JSON 参数（严禁 `Start-Process -ArgumentList` 拼接引号）**：
   PowerShell 的 `Start-Process` 或跨层字符串拼接极易吞掉 JSON 内部的双引号导致解析失败。传递含 JSON 的参数（尤其是中文或嵌套对象）时，优先使用 `System.Diagnostics.ProcessStartInfo` 的 `.ArgumentList.Add(...)` 逐项压入，确保零转义丢失：
   ```powershell
   $psi = [System.Diagnostics.ProcessStartInfo]::new($appExe)
   $psi.UseShellExecute = $false
   $psi.RedirectStandardOutput = $true
   $psi.StandardOutputEncoding = [System.Text.Encoding]::UTF8
   foreach ($a in @("ctl", "--pid", "$svcPid", "ext", "app.示例命令", '{"键":"值"}')) {
       [void]$psi.ArgumentList.Add($a)
   }
   $p = [System.Diagnostics.Process]::Start($psi)
   $stdout = $p.StandardOutput.ReadToEnd()
   $p.WaitForExit()
   ```
