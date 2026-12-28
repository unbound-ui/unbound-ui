# ADR-0174：Unbound-UI 统一业务能力系统（Capability / Command / AsyncJob / MCP）架构契约

- **状态**：已采纳（2026-12-28）
- **日期**：2026-12-28
- **关联目标**：`missionId: unbound-ui-capability-system-goal`（Goal Issue `#2968` / Project V2 `#4`）
- **交叉引用**：
  - [ADR-0047：原生控制面与自托管 CLI](0047-native-control-plane-and-self-hosted-ctl.md)
  - [ADR-0172：HostProfile 能力边界与输入仲裁](0172-host-profile-capability-boundary-and-input-arbitration.md)

## 背景

随着 `unbound-ui` 生态扩展至 `unbound-engine`（含 `unbound-engine-hub` 与多个游戏 Demo）、`unbound-daw`（含 `unbound-daw-mcp`）、`dunting` 与 `chahu-render-debugger`（CRD），各宿主应用均面临同一类基础设施诉求：将业务命令、状态查询与长耗时任务同时暴露给 **CLI、本地 IPC（`control_plane`）、自动化测试框架与 MCP 客户端**。

当前实现存在四类结构性痛点：

1. **多入口重复定义与双名漂移**：同一业务操作在内部命令、控制面 IPC、MCP 工具与 CLI 子命令中重复声明名称、参数 Schema 与校验逻辑，维护成本高且极易语义漂移。
2. **权限压扁安全漏洞**：在 `crates/unbound-app/src/control_plane/mcp_provider.rs` 中，`UiControlToolProvider::list_tools` 将所有自定义命令硬编码映射为 `McpCapabilityTier::UiControl`，仅把 `CommandRisk` 写入提示性 `ToolAnnotations`（`read_only_hint` / `destructive_hint`），导致只读、变更与破坏性操作在真实策略鉴权层被压扁到同一权限级别。
3. **缺少零 `tokio` 的长耗时任务原语**：音频导出、工程构建、资源打包、更新下载等长任务无法在单次同步 IPC/MCP 调用内阻塞完成，若在下游各自引入 `tokio` 或自造轮询协议，将破坏 `unbound-app` / `unbound-mcp` 的轻量零异步运行时定位。
4. **下游控制面碎片化**：`unbound-engine` 的 `live_ctl`、`unbound-daw-mcp` 的 stdio 桥接以及 `dunting` / CRD 的控制通道缺乏统一契约，难以实施一致的最小权限策略（例如游戏 Demo 默认模式防侵入暴露）与实时线程隔离护栏。

本 ADR 确立 `unbound-ui` 框架层统一业务能力系统的长期架构契约、核心类型草案、安全与快慢路径边界，以及全生态分阶段收口路线（M1–M4）。

## 核心决策

### 1. 统一命名规范与 MCP 自动映射（SSOT）

- 所有业务能力在单一事实源中统一采用点分小写蛇形命名：`<namespace>.<verb>`（支持多段子命名空间，如 `app.health`、`app.graceful_exit`、`update.apply`、`daw.track.add`、`world.inspect`、`time_machine.seek`、`jobs.status`）。
- 正则约束：`^[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)+$`（至少包含一个 `.`，禁止大写字母、连字符或空白）。
- **MCP 自动映射规则**：由 `unbound-mcp` 适配器在导出 `McpToolSpec` 时自动将规范名中的 `.` 映射为 `_`（如 `daw.track.add` → `daw_track_add`），并在调用入口反向定位至唯一注册项。
- **碰撞保护**：注册期强制检查规范名与映射后 MCP 工具名双唯一；若两个不同规范名（例如 `a.b_c` 与 `a_b.c`）映射为同一 MCP 工具名，注册阶段立即返回 `CapabilityError::NameCollision` 并拒绝启动。
- **红线**：严禁应用层手工维护第二套 MCP 工具名或平行命令注册表。

### 2. 核心类型契约草案

核心能力抽象落地于 `unbound-mcp`（或同级零 `tokio` 基础 crate 并由 `unbound-mcp` / `unbound-app` 重导出），确保无 UI 宿主（如 `unbound-daw-mcp` 无头 stdio 入口）亦可零冗余复用。

```rust
/// 能力风险等级（唯一权限源，驱动控制面与 MCP 策略鉴权）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CapabilityRisk {
    /// 纯只读查询，无副作用（映射到 McpCapabilityTier::ReadOnly）
    ReadOnly,
    /// 可逆或常规状态变更（映射到 McpCapabilityTier::Write）
    Mutating,
    /// 破坏性、不可逆或高权限系统操作（映射到 McpCapabilityTier::Admin）
    Destructive,
}

/// 能力执行模型
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionMode {
    /// 短耗时同步控制面事务（立即返回 JSON 结果）
    Sync,
    /// 长耗时后台作业（立即返回 JobHandle，由 jobs.* 跟踪与取消）
    AsyncJob,
}

/// 能力元信息（CLI / IPC / 测试 / MCP 四端共享 SSOT）
#[derive(Debug, Clone)]
pub struct CapabilitySpec {
    /// 规范名：<namespace>.<verb>，例如 "app.health"、"daw.track.add"
    pub id: String,
    /// 人类与 LLM 可读的简洁描述
    pub description: String,
    /// JSON Schema（Draft 2020-12 子集），用于参数校验与 MCP 导出
    pub input_schema: serde_json::Value,
    /// 可选输出 Schema
    pub output_schema: Option<serde_json::Value>,
    /// 风险等级（权威权限依据）
    pub risk: CapabilityRisk,
    /// 同步事务或异步长任务
    pub execution_mode: ExecutionMode,
    /// 是否默认对受限宿主（如游戏 Demo 默认模式）可见
    pub default_exposed: bool,
}

/// 统一调用来源
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvocationSource {
    Cli,
    LocalIpc,
    Mcp,
    AutomationTest,
    Internal,
}

/// 每次能力调用的只读上下文
#[derive(Debug, Clone)]
pub struct InvocationContext {
    pub request_id: String,
    pub source: InvocationSource,
    /// 调用方当前已获授的最高权限集合（由控制面/MCP 策略校验产出）
    pub granted_tiers: Vec<McpCapabilityTier>,
    /// 关联的 AsyncJob 调度器句柄（用于长任务派发）
    pub jobs: JobRuntimeHandle,
}

/// 强类型统一错误模型（跨 IPC / CLI / MCP 无损映射）
#[derive(Debug, Clone)]
pub enum CapabilityError {
    NotFound { id: String },
    NameCollision { id: String, mcp_name: String },
    InvalidParams { message: String, path: Option<String> },
    PermissionDenied { id: String, required: McpCapabilityTier },
    DisabledByHostPolicy { id: String, reason: String },
    Timeout { id: String },
    Cancelled { job_id: Option<String> },
    Busy { message: String },
    Internal { message: String },
}

/// 能力执行器（同步控制面入口，严禁依赖 tokio）
pub trait CapabilityHandler: Send + Sync {
    fn invoke(
        &self,
        ctx: &InvocationContext,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, CapabilityError>;
}

/// 模块化能力提供者（用于生命周期套件、Updater、Engine/DAW/Dunting/CRD 插件化装配）
pub trait CapabilityProvider: Send + Sync {
    fn provider_id(&self) -> &str;
    fn register(&self, registry: &mut CapabilityRegistry) -> Result<(), CapabilityError>;
}
```

`CapabilityRegistry` 职责：

1. 持有所有已注册的 `(CapabilitySpec, Arc<dyn CapabilityHandler>)`，并维护规范名与 MCP 映射名的双向唯一索引。
2. 提供统一调用入口 `dispatch(id_or_mcp_name, ctx, params)`，在执行前按固定管线完成：
   - 宿主暴露策略检查（如默认只读白名单门控）；
   - 权限分级校验（基于 `CapabilityRisk` 映射后的 `McpCapabilityTier`）；
   - 参数基础校验；
   - 执行与统一错误编码。
3. 自动实现 `unbound_mcp::ToolProvider`，使上游 `McpToolRegistry` 直接以零手工胶水代码消费全部已注册能力。

### 3. 零 `tokio` 的 `AsyncJob` 长任务原语

- **运行时红线**：`unbound-app` 与 `unbound-mcp` **严禁**引入 `tokio`（及任何异步运行时框架）。`AsyncJob` 完全基于 Rust 标准库 `std::thread`、`std::sync::{Arc, Mutex, RwLock, atomic::AtomicBool}` 与有界通道实现。
- **核心模型**：
  - `JobId`：单调唯一标识符（如 `job_<hex>`）。
  - `JobState`：`Pending`、`Running { progress: Option<f32>, stage: Option<String> }`、`Succeeded { result: serde_json::Value }`、`Failed { error: CapabilityError }`、`Cancelled`。
  - `CancellationToken`：基于 `Arc<AtomicBool>` 的协作式取消令牌，工作线程在关键检查点轮询退出。
  - `JobHandle`：提交异步能力时立即返回的轻量句柄（`{ job_id, state, created_at_ms }`）。
- **资源边界**：
  - 有界工作线程并发上限（默认按 CPU 核数裁剪，防止无界线程风暴）；
  - 已完成作业按最大条数与 TTL（如默认 10 分钟或上限 256 条）自动回收，避免长运行桌面进程内存泄漏。
- **内置标准作业能力**：框架自动注册以下只读/控制能力：
  - `jobs.list`（`ReadOnly`）：列出当前活跃与近期作业摘要；
  - `jobs.status`（`ReadOnly`）：按 `job_id` 查询当前状态、进度、阶段与终态结果；
  - `jobs.cancel`（`Mutating`）：触发指定 `job_id` 的协作式取消。

### 4. 内置生命周期套件与可选 `UpdaterCapabilityProvider`

- **内置生命周期套件（默认注册）**：
  - `app.version`（`ReadOnly`，`default_exposed: true`）：返回应用名称、版本号、构建 commit 与协议版本；
  - `app.health`（`ReadOnly`，`default_exposed: true`）：返回主循环心跳、控制面就绪态与运行模式摘要；
  - `app.graceful_exit`（`Mutating`，`default_exposed: true`）：向宿主发送受控优雅退出信号（经由现有 `control_plane::signal` 投递，确保状态落盘与资源有序释放）。
- **可选 `UpdaterCapabilityProvider`**：
  - 通过 feature gate / 显式装配桥接 `unbound-updater`（位于 `unbound-updater-ui` 或独立轻量适配模块），暴露：
    - `update.check`（`ReadOnly`，`Sync`/`AsyncJob`）：检查远端可用版本与变更摘要；
    - `update.download`（`Mutating`，`AsyncJob`）：异步下载并校验安装包，通过 `AsyncJob` 上报下载进度；
    - `update.apply`（`Destructive`，`AsyncJob`）：执行更新替换与受控重启流程。

### 5. 安全边界保持与权限压扁漏洞修复

1. **传输与鉴权边界不可削弱**：完整保留 ADR-0047 确立的 `control_plane` 安全底座：
   - Windows Named Pipe 采用 `Owner-Only`（OW）DACL；
   - Unix Domain Socket 目录与套接字严格保持 `0700` 权限；
   - 本地会话鉴权强制 256-bit 随机 Bearer Token，且默认仅监听本机可信通道。
2. **修复 `mcp_provider.rs` 权限压扁漏洞**：
   - 删除 `crates/unbound-app/src/control_plane/mcp_provider.rs` 中将所有自定义命令硬编码为 `McpCapabilityTier::UiControl` 的逻辑；
   - 强制落实权威权限映射表：
     - `CapabilityRisk::ReadOnly`（及旧 `CommandRisk::ReadOnly`）→ `McpCapabilityTier::ReadOnly`
     - `CapabilityRisk::Mutating`（及旧 `CommandRisk::Mutating`）→ `McpCapabilityTier::Write`
     - `CapabilityRisk::Destructive`（及旧 `CommandRisk::Destructive`）→ `McpCapabilityTier::Admin`
   - 保留 `ToolAnnotations`（`read_only_hint` / `destructive_hint`）作为面向客户端的展示提示，但策略拦截仅以 `required_tier` 为准，并在单元测试中覆盖全部三档越权拒绝场景。
3. **游戏 Demo 最小权限默认暴露门控**：
   - 结合 ADR-0172 的 `HostProfile::BareSurface` 与 `ControlPlanePolicy`，游戏 Demo 在默认模式下仅暴露 `default_exposed: true` 的只读与生命周期能力集合（`app.version`、`app.health`、`app.graceful_exit`）。
   - `input.inject`、`world.*`、`time_machine.*` 等侵入式调试与状态操控能力默认标记为 `default_exposed: false`，仅在显式传入启动参数（如 `--dev-ctl`）或开启开发者模式时才被宿主策略放行。

### 6. 快慢路径边界（实时音频与渲染热循环零穿透）

- **严格分层**：
  - **快路径（实时热循环）**：音频实时回调线程（`unbound-daw-audio` 基于 `rtrb` 的无锁音频管线）与帧渲染热循环（`wgpu` / 逻辑帧更新）。严禁在快路径中加锁访问 `CapabilityRegistry`、分配 JSON、执行字符串路由或等待通道阻塞。
  - **慢路径（控制面与事务层）**：所有 CLI / IPC / MCP 请求均在控制面线程完成解码、鉴权与参数校验，随后通过有界命令队列 + `WakeHandle` 投递至主线程/业务事务协调器，再由业务层以无锁快照或原子参数增量安全同步给快路径。
- **长任务隔离**：`AsyncJob` 后台线程同样归属慢路径，仅与业务事务层或离线资源管线交互，严禁直接触碰音频实时线程或 GPU 渲染上下文。

### 7. `unbound-daw-mcp` 入口壳与全生态分阶段收口路线（M1 → M4）

- **`unbound-daw-mcp` 架构定位**：保留独立的无头 stdio MCP 进程壳（便于 IDE / AI Agent 直接以 stdio 方式拉起），但其工具注册表、命名映射、权限策略、Schema 导出与异步作业调度 100% 复用上游 `unbound-mcp` + `CapabilityRegistry`，不再维护任何分叉协议实现。
- **全生态分阶段收口路线**：
  - **M1（上游能力骨架、AsyncJob 原语与安全权限闭环）**：在 `unbound-ui` 完成核心类型、零 `tokio` `AsyncJob`、内置生命周期套件、可选 `UpdaterCapabilityProvider`、`mcp_provider.rs` 权限压扁修复及全套单测与依赖禁入守卫。
  - **M2（Engine 生态端到端接入）**：`unbound-engine`、`unbound-engine-hub` 与两个游戏 Demo 切换至 `CapabilityRegistry`，统一 `live_ctl` / MCP / 自动化测试入口，落地游戏 Demo 默认最小权限模式与显式开发者模式开关。
  - **M3（DAW 能力收敛与长任务异步化）**：`unbound-daw` 将业务命令与长耗时渲染/导出接入 `CapabilityRegistry` + `AsyncJob`，`unbound-daw-mcp` 切换为 100% 复用上游的薄壳，验证 `rtrb` 音频线程零穿透。
  - **M4（Dunting 与 CRD 迁移收口及全生态北极星验收）**：完成 `dunting` 与 `chahu-render-debugger` 的业务能力收口，下线历史私有命令/双轨桥接，执行全生态北极星终验。

## 已否决方案

1. **在 `unbound-app` / `unbound-mcp` 引入 `tokio` 实现异步能力**：会显著膨胀所有桌面/引擎/音频宿主的二进制体积与编译时间，并引入多线程调度器与自研 UI/音频事件循环的耦合冲突，直接违反零 `tokio` 宪法红线。
2. **在应用层同时维护内部命令名与独立 MCP 工具名**：历史实践已证明双名维护会导致文档、CLI、测试与 MCP 工具名持续漂移；采用 `<namespace>.<verb>` 单一事实源加自动 `.` → `_` 映射与碰撞检测可根治该问题。
3. **继续将所有自定义命令统一归入 `McpCapabilityTier::UiControl` 并依赖 `ToolAnnotations` 软提示**：`ToolAnnotations` 仅为客户端展示提示，无法阻止只读会话误触发破坏性命令，构成实质安全边界漏洞，必须通过 `CapabilityRisk` 强映射到 `ReadOnly` / `Write` / `Admin`。
4. **允许能力层直接注入音频线程或渲染热循环以换取低延迟**：会破坏无锁实时音频确定性（导致爆音/XRUN）与帧渲染线程安全，得不偿失。

## 影响与迁移

- **对 `unbound-ui` 上游的影响**：
  - 新增零 `tokio` 能力注册与 `AsyncJob` 模块；旧 `custom_commands` API 在 M1 期间通过薄适配层平滑桥接至 `CapabilityRegistry` 并立即修复 `mcp_provider.rs` 权限压扁漏洞，待下游迁移完成后再按弃用窗口清理。
  - CI 增加 `tokio` 依赖禁入检查与权限分级映射回归测试。
- **对下游仓库的影响**：
  - `unbound-engine` / `unbound-engine-hub` / 游戏 Demo（M2）、`unbound-daw` / `unbound-daw-mcp`（M3）、`dunting` / `chahu-render-debugger`（M4）按里程碑依次迁移，每个阶段均以端到端 CLI / IPC / MCP 一致性验证作为出口门禁。
- **无即时破坏性变更**：本 ADR 仅固化架构契约，不修改现有运行期二进制或公开 API；具体代码落地将在 M1 对应 Ticket 中分步推进。
