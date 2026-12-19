# ADR-0138: 统一声明式三层设置系统架构（SettingsStore、持久化与运行时 Bridge）

- **状态**：已接受（Accepted）
- **日期**：2026-12-16
- **关联工单**：`#1975`（子工单 `#1976`、`#1977`、`#1978`、`#1979`、`#1980`、`#1981`）
- **关联 ADR**：
  - **重申与延续**：`ADR-0062`（核心零磁盘 I/O 红线）、`ADR-0078`（四层图标边界）、`ADR-0114`（全出血单宽侧栏宿主契约）、`ADR-0115`（唯一声明式设置中心入口）、`ADR-0124`（侧栏覆盖层与业务设置解耦）、`ADR-0135`（安装产物条件内置模块与协议边界）
  - **演进与局部替代**：演进并局部替代 `ADR-0079` 与 `ADR-0114` 中关于封闭式 `SettingsState` 结构体及仅限内置模块重置边界的旧决策；彻底移除旧封闭 `SettingsState`，以开放式声明式引擎 `SettingsStore` 与三档 `ResetRegistry` 作为唯一真相源。

---

## 1. 背景与动机

在 `ADR-0079` 与 `ADR-0114` 奠定的第一代模块化设置系统中，框架通过封闭的 `SettingsState` 结构体管理 8 个基础设置模块。随着跨平台桌面应用对设置能力的演进需求不断扩展，原有封闭模型逐渐暴露出四类结构性瓶颈：

1. **宿主扩展存在大量手写胶水**：宿主自定义设置项无法共享 Schema 校验、默认态比较、单项/按域重置、敏感脱敏导出与全局搜索，往往需要平行维护私有状态字段、手写渲染卡片和手工事件反向翻译。
2. **设置中心与外部浮层割裂**：部分高频开关或检视配置位于主窗口浮动弹窗或工具栏（外部表面），但用户仍期望通过设置中心全局搜索一键直达并纳入统一重置体系。
3. **内置通用能力覆盖不足且重依赖耦合风险高**：工作区标签页、输入与拼音检索、存储缓存、快捷键管理、诊断与性能、MCP 服务权限、系统集成与权限等桌面通用设置项在多个应用中重复建设；若直接引入底层系统/网络重依赖，将破坏框架轻量化与跨平台可测性。
4. **演进期持久化安全与防抖治理缺失**：缺乏声明式 Schema 版本迁移管道、高版本配置文件只读拒写保护、未知字段无损往返保真、以及按离散/连续交互分级的后台防抖落盘机制。

为彻底解决上述问题，本决策确立 **`unbound-ui` 三层统一声明式设置系统架构**。

---

## 2. 三层设置架构

系统严格按依赖方向与 I/O 边界划分为三层，任何下层均不得逆向依赖上层，严格守住 `ADR-0062` 零磁盘 I/O 红线：

```text
Layer 2: unbound-ui::settings（门面层：I/O、编排与沙箱伪后端）
  ├── SettingsPersistenceBackend / FileSettingsPersistence (JSON + 可选 TOML) / InMemorySettingsPersistence
  ├── SettingsController（双档防抖写盘线程 + WakeHandle + decode_and_handle_action + apply_to_context + poll_bridges）
  └── 4 大零重依赖运行时 Bridge 确定性纯内存沙箱伪后端（InMemory*Bridge）
            │
            ▼
Layer 1: unbound-settings（声明式 UI 视图、统一搜索与交互解码，纯内存零 I/O）
  ├── SettingsSystemBuilder / SettingsRegistry（15 大内置模块权威分区 + 自定义/复合模块）
  ├── render_declarative_module_definitions（Schema 自动表单渲染 + store.revision() 双向同步）
  ├── SettingsSearchIndex（跨语种 + 全拼/6 套双拼/首字母 + ExternalPopup 统一检索）
  ├── 极简冻结标题头、滚动区首部 SoftRestart 三态提交栏与 PageTopBanner、滚动区页尾动作区、未知字段首告弹窗、标准化二次确认弹窗
  └── SettingsActionDecoder / 4 大零重依赖 Bridge trait 定义与运行时状态投影
            │
            ▼
Layer 0: unbound-settings-core（纯数据核心引擎，零 UI、零平台、零 I/O）
  ├── SettingsStore（强类型 BuiltinSettingsData + 开放扩展命名空间 + 变更订阅 on_change）
  ├── SettingDefinition / ControlSpec / SettingEffectLevel / SettingSurface / ValueConstraint
  ├── ResetRegistry（单项 / 按域 / 全局三档重置 + ResetScope 声明式过滤）
  ├── MigrationPipeline（版本迁移 + 高版本 FutureSchemaVersion 检测）
  ├── UnknownFieldsReport（未知字段无损保留与审计）+ DeadKeyGuard（死键防回归巡检）
  └── 脱敏导出（ExportRedactionMode）与安全导入（ImportStrategy / ImportSecretPolicy）
```

### 2.1 Layer 0：`unbound-settings-core`（纯内存核心引擎）

- **零 UI / 零平台 / 零磁盘 I/O**：仅依赖 `serde` / `serde_json` 等纯数据基础库，可在任意无头测试或非 GUI 服务中独立运行。
- **单一真相源（`SettingsStore`）**：内部同时维护强类型 `BuiltinSettingsData` 与开放的扩展命名空间（`extensions`），所有写入统一经过 `SettingDefinition::validate` 类型校验与边界钳制，递增单调 `revision`、标记 `dirty` 并按 `SubscriptionFilter` 派发 `SettingsPatch`。

### 2.2 Layer 1：`unbound-settings`（声明式视图与搜索层）

- **零磁盘 I/O 视图契约（重申 `ADR-0062` & `ADR-0115`）**：唯一公开渲染入口仍为 `render_settings_view` / `ViewBuilder::settings_system`，绝不直接读写磁盘。
- **声明式自动渲染与 `revision` 双向同步**：
  - `render_declarative_module_definitions` 按 `SettingDefinition::control_spec` 自动渲染 Win11 Fluent 2 标准控件，附带非默认指示圆点与单项重置按钮；
  - `sync_declarative_controls_from_store` 仅在 `store.revision()` 变化时将值增量同步到 `AppContext` 控件，避免每帧投影抖动；
  - `sync_declarative_inputs_to_store` 将连续控件编辑写回 `SettingsStore` 并产出强类型 `SettingsEvent::DeclarativeValueChanged`。
- **极简冻结标题头与滚动区首尾槽位（2026-12-17 修订，关联 `#2121`）**：顶层模块页、二级子页与全页搜索结果页共享唯一极简冻结标题头容器（仅含单行大标题或「返回按钮 + 面包屑」，严禁放置副标题、操作按钮槽、横幅或吸顶预览卡，彻底消除滚动假底错觉）；`SoftRestart` 三态提交栏、宿主 `SettingsExtensionSlot::PageTopBanner` 与 `module_subtitle`/搜索命中摘要依次位于滚动容器首部并随正文自然滚动；单页页尾动作区由 `SettingsPageFooterActionsConfig`（默认仅开启脏态徽章与本页重置，全局导入/导出/全部重置默认关闭）统一收口至滚动区底部，并提供可复用标准卡片组 `render_settings_backup_and_reset_section` 供宿主按需挂载至存储/运维模块。
- **统一搜索与 `ExternalPopup` 导航意图**：`SettingsSearchIndex::search_with_store` 统一索引内置模块、自定义模块与 `SettingSurface::ExternalPopup` 项，支持英文、中文、全拼、6 套双拼方案与首字母匹配；命中 `SettingsPage` 时自动切页/展开父折叠卡/滚动定位，命中 `ExternalPopup` 时发射 `SettingsNavigationIntent::OpenExternalPopup { surface_id, item_id }` 交由宿主拉起并高亮目标浮层。

### 2.3 Layer 2：`unbound-ui::settings`（门面编排、持久化与 Bridge 沙箱）

- **格式无关持久化（`SettingsPersistenceBackend`）**：
  - `FileSettingsPersistence` 默认支持 JSON，并在开启 `toml` feature 时支持 TOML，通过 `write_bytes_atomic`（同目录临时文件 + `sync_all` 刷盘 + 原子替换）防止半写损坏，并支持 `.corrupt` 损坏隔离；
  - **2026-12-19 收口（`#2366` / `#2369`）**：物理移除重复的门面适配器 `JsonSettingsStore`（`unbound-ui::settings` 与根门面 `unbound-ui` re-export），统一收口至 `FileSettingsPersistence` / `SettingsPersistenceBackend`；同时移除 `SettingsActionDecoder` 中 4 个原样转发 `SettingsSidebarReorderOps` 的浅方法，并将 `SettingsActionDecoder::sync_text_inputs` 改为显式接收 `config: &SettingsViewConfig<'_>` 以杜绝静默回退默认配置；
  - 检测到磁盘 `schema_version > CURRENT_SCHEMA_VERSION` 时进入只读写保护状态（返回 `PersistenceError::FutureSchemaVersion`），绝不覆写高版本用户数据；
  - `InMemorySettingsPersistence` 供展厅沙箱与离线集成测试使用。
- **统一控制器（`SettingsController`）**：
  - 托管 `SettingsStore`、`SettingsRegistry`、`SettingsViewState`、4 个可选运行时 Bridge 与后台单写者防抖线程；
  - 提供 `WriteUrgency::{Discrete, Continuous, Immediate}` 分级防抖（默认离散 300 ms / 连续 600 ms / 退出与 `flush()` 立即落盘），写盘完成后通过 `WakeHandle` 唤醒 UI；
  - 构造与 `load_from_file` 完成初始加载后自动调用 `store.capture_soft_restart_baseline()` 锚定启动基线；处理 `SettingsEvent::SoftRestartRequested` 时先同步 `flush()` 立即落盘防抖脏数据，再触发可选注册的 `on_soft_restart` 宿主回调，并继续向调用方透传事件；
  - 提供 `decode_and_handle_action` 一站式解码动作、执行归约、驱动 Bridge 副作用与调度落盘，提供 `apply_to_context` 热联动 `AppContext`，提供 `poll_bridges` 轮询后台修订号并唤醒重绘，提供 `parts_mut` 支持宿主安全拆分借用。

---

## 3. 声明式 Schema 与重置/软重启契约

每个设置项由唯一的 [`SettingDefinition`] 描述：

- **`ControlSpec` 控件规约**：`Toggle`、`Select`、`Slider`、`NumberInput`、`TextInput`、`SecretInput`、`ColorPicker`、`PathPicker`、`KeybindingRecorder`、`Custom { widget_id }`。
- **`SettingEffectLevel` 生效级别**：
  - `HotApply`（默认）：修改立即生效，无额外提示；
  - `SoftRestart`：修改写入后自动登记结构化待重启条目 `PendingSoftRestartChange { key, baseline_value, current_value }`，在滚动区首部驱动 **三态提交栏**（随正文自然滚动，无待重启项时零占位；`Pending` 待重启：提供 *Restart now / Later / Revert*；`Deferred` 已推迟：克制提醒；`Applied` 已应用：可关闭确认条；单项内联展示本地化项名与 `旧值 → 新值`，多项支持 `SoftRestartDetailsToggled` 展开/收起明细）：
    - **启动基线与 `mark_clean` 职责隔离**：`SettingsStore` 维护进程启动基线 `soft_restart_baselines`；仅在初始加载/启动水合完成时调用 `capture_soft_restart_baseline()` 采集当前值并清空待重启集（运行期周期快照同步严禁重置基线）；`mark_clean()` 严格仅清除 `dirty` 写盘标，绝不触碰 `pending_soft_restart`；
    - **自动消退与精确回退**：`commit_changes` 通过 `json_values_equivalent` 比对当前值与基线值，若用户将配置改回原值（`A -> B -> A`）则自动移出待重启集；触发 `SoftRestartRevertRequested` 时调用 `revert_pending_soft_restart()` 逐项恢复至 `baseline_value`（而非 `ResetLevel::Item` 出厂默认值）并产出变更补丁；
    - **控制器软重启落盘回调钩子**：Layer 2 `SettingsController` 在初始构造/`load_from_file` 后自动锚定基线，并提供 `with_soft_restart_handler` / `set_soft_restart_handler` 可选回调；收到 `SettingsEvent::SoftRestartRequested` 时先同步执行 `self.flush()` 将防抖队列脏数据落盘，再触发 `on_soft_restart` 回调，并继续向调用方透传该事件以保持向后兼容。
- **`SettingSurface` 归属表面**：
  - `SettingsPage { module_id, section_id, subpage_id }`：渲染于设置中心对应模块/子页内；
  - `ExternalPopup { surface_id, label }`：归属外部独立浮层，不重复渲染在设置中心正文，但完整参与全局搜索、脱敏导出与三档重置。
- **`ResetScope` 与 `ResetRegistry`**：
  - 统一支持三档重置：`ResetLevel::Item(key)`（单项）、`ResetLevel::Domain(domain)`（按页/按域）、`ResetLevel::All`（全局）；
  - 通过 `ResetScope::{ItemAndDomainAndAll, DomainAndAllOnly, Excluded}` 声明式控制各项是否参与对应档位重置，替代旧版仅支持内置模块硬编码重置的局限；
  - 除单项微调外，本页重置与全局重置一律经过标准化二次确认弹窗（不透明表面、`show_severity_badge(false)`、默认焦点落于 `Cancel`）。
- **`DeadKeyGuard`**：构建与测试期可对所有声明的设置键执行静态/动态巡检，防止出现未绑定消费方的孤立死键。

---

## 4. 版本迁移、未知字段无损保真与脱敏导入/导出

1. **版本迁移管道（`MigrationPipeline`）**：加载旧版 `schema_version < CURRENT_SCHEMA_VERSION` 配置时按版本顺序执行确定性迁移并输出 `MigrationReport`；若遇未来版本则保持原始数据不动并触发写保护，避免降级客户端破坏新版字段。
2. **未知字段无损保真（`UnknownFieldsReport`）**：对于来自插件卸载或高版本残留的未注册键，`SettingsStore` 将其原样保留于保真区并在序列化写回时无损吐出；首次检测到未知字段时在设置视图弹出一次性信息告警弹窗（含字段清单与确认动作），确认后不再重复打扰。
3. **敏感字段脱敏导出与安全导入**：标记 `sensitive: true` 的设置项（如代理凭据、MCP 访问令牌）在默认脱敏导出（`ExportRedactionMode::RedactSecrets`）中强制剥离或掩码，导入时由 `ImportStrategy`（合并/替换）与 `ImportSecretPolicy` 受控处理。

---

## 5. 15 大内置模块权威分区与 4 大零重依赖 Bridge 矩阵

### 5.1 15 大内置模块权威注册顺序（`BuiltinSettingsModule::ALL`）

延续 `ADR-0079` 三段式侧栏基线（`Experience` → 宿主 `App` 业务区 → `System`，`Footer <= 2`），内置模块扩展为 **15 项（10 个常显通用模块 + 5 个条件内置模块）**：

| 序号 | 侧栏分区 | 模块枚举 | 模块 ID | 显现条件 | 核心职责 |
| --- | --- | --- | --- | --- | --- |
| 1 | `Experience` | `Appearance` | `appearance` | 常显 | 三态主题、表面风格、强调色、后景材质、圆角与五分类动效 |
| 2 | `Experience` | `Background` | `background` | 常显 | 壁纸/纯色/幻灯片/视频背景与可读性薄纱 |
| 3 | `Experience` | `Display` | `display` | 常显 | UI 缩放、界面字体、等宽字体与字号缩放 |
| 4 | `Experience` | `Language` | `language` | 常显 | 开放式 BCP-47 语种选择器与日期时间格式 |
| 5 | `Experience` | `Workspace` | `workspace` | 常显（新增） | 会话恢复、标签页尺寸、垂直标签页、悬停/实时预览与欢迎页 |
| 6 | `Experience` | `InputAndSearch` | `input_and_search` | 常显（新增） | 滚轮倍率、拖拽防抖、单击冷却、右键菜单模式与全拼/双拼/首字母检索 |
| 7 | `Experience` | `Shortcuts` | `shortcuts` | 条件（新增） | 作用域/冲突筛选、预设方案、多键位录制与导入导出 |
| 8 | `System` | `Network` | `network` | 常显 | 共享网络档案、代理配置、URL 镜像重写与测速 |
| 9 | `System` | `PromptsAndBehavior` | `prompts_and_behavior` | 常显 | 已记忆弹窗决策、主窗口关闭行为与 DevTools 策略 |
| 10 | `System` | `Storage` | `storage` | 常显（新增） | 缓存目录、容量上限、自动清理与数据根模式切换 |
| 11 | `System` | `Diagnostics` | `diagnostics` | 条件（新增） | 日志级别、日志落盘、DevTools、遥测、脱敏诊断包与性能门禁 |
| 12 | `System` | `Mcp` | `mcp` | 条件（新增） | 传输模式、监听端口、Token 鉴权、白名单与分级能力权限 |
| 13 | `System` | `SystemAndPermissions` | `system_and_permissions` | 条件（新增） | 开机自启、静默托盘、应用能力权限与隐私审计 |
| 14 | `System` | `Installation` | `installation` | 条件（ADR-0135） | 快捷方式、PATH 环境变量、文件关联与修复维护 |
| 15 | `System` | `Updates` | `updates` | 常显 | 检查更新、增量差分下载、更新日志与重启交接 |

> 条件内置模块（`Shortcuts`、`Diagnostics`、`Mcp`、`SystemAndPermissions`、`Installation`）默认隐藏，仅在宿主注入对应运行时 Bridge 且快照标记可用后自动显现并参与全局搜索；宿主仍可通过 `SettingsRegistry::without_module` 显式裁剪任意模块。

### 5.2 4 大零重依赖运行时 Bridge 矩阵

所有 Bridge trait 定义于 Layer 1（`unbound-settings`），仅依赖标准库与纯数据结构（零 Tokio / HTTP / OS 原生重依赖），Layer 2（`unbound-ui::settings::bridges`）内置对应纯内存伪后端供展厅与集成测试零配置接入：

| Bridge Trait | 激活模块 | 纯内存沙箱伪后端 | 典型交互能力 |
| --- | --- | --- | --- |
| `ShortcutsBridge` | `Shortcuts` | `InMemoryShortcutsBridge` | 预设切换、键位录制与冲突检测、恢复默认、导入导出 |
| `DiagnosticsBridge` | `Diagnostics` | `InMemoryDiagnosticsBridge` | 脱敏诊断包导出、性能健康快照与日志状态刷新 |
| `McpSettingsBridge` | `Mcp` | `InMemoryMcpSettingsBridge` | 服务启停与重载、鉴权 Token 轮换、客户端白名单与分级权限同步 |
| `SystemIntegrationBridge` | `SystemAndPermissions` | `InMemorySystemIntegrationBridge` | 开机自启与托盘状态同步、权限审计记录刷新与权限切换 |

---

## 6. 演进与兼容性声明

1. **局部替代 `ADR-0079` 与 `ADR-0114`**：
   - 废止旧封闭 `SettingsState` 结构体及其手写双向字段投影模式，全面切换为 `SettingsStore` + `SettingsViewState` + `SettingsController`；
   - 扩展重置边界为声明式 `ResetRegistry`（覆盖内置项、宿主自定义声明式项与 `ExternalPopup` 表面项），不再局限于内置模块硬编码重置。
2. **严格重申的核心红线**：
   - **`ADR-0062`**：`unbound-settings-core` 与 `unbound-settings` 严禁执行任何磁盘 I/O；文件读写严格收敛于 `unbound-ui::settings::persistence`；
   - **`ADR-0078`**：设置中心严格遵守四层图标边界（L1 侧栏全彩色、正文标准行单色线框、无图标行零缩进）；
   - **`ADR-0114`**：全出血挂载与单宽侧栏契约不变，外层主导航切入设置页时自动折叠为紧凑图标轨；
   - **`ADR-0135`**：`Installation` 条件模块协议与权限边界保持不变，继续作为第 14 项位于 `Updates` 之上。

---

## 7. 展厅验收与闭环验证

`apps/showcase` 作为框架自举展厅，已全量迁移至 `SettingsSystemBuilder` + `SettingsController` + `InMemorySettingsPersistence`：

- 彻底移除旧 `SettingsState` 与手写自定义模块胶水；
- 注入 4 大纯内存沙箱伪后端，完整开放全部 7 大新增内置模块交互沙箱；
- 注册声明式自定义模块 `showcase_custom`（包含 `Toggle`、`Select` 与 `SoftRestart` `Slider`），由声明式表单渲染器自动渲染并经 `store.revision()` 双向同步；
- 注册 `SettingSurface::ExternalPopup` 演示项，验证全局搜索命中 → `SettingsNavigationIntent::OpenExternalPopup` → 轻量演示浮层拉起高亮与写回闭环。
