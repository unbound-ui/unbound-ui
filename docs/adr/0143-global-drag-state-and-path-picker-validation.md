# ADR-0143: 框架级单源全局拖拽状态上下文与 PathPicker 零 I/O 静态路径校验及零抖动错误提示

- **状态**：已接受（Accepted）
- **日期**：2026-12-17
- **关联工单**：`#2144`（子工单 `#2145`、`#2146`、`#2147`、`#2148`）
- **关联 ADR**：
  - **承接与演进**：`ADR-0051`（进程级强类型拖拽仲裁、多形态拖拽载荷与落点协商）、`ADR-0095`（通用 `PathPicker` 路径组件与双阶段零布局抖动拖放区）、`ADR-0140`（框架级多层防误触拖拽守卫体系 `DragGuardSession` 与 `DropCommitGrant`）
  - **重申与延续**：`ADR-0062`（框架零磁盘 I/O 红线）、`ADR-0067`（独立真窗 Tab/Window 拖拽与跨类型隔离，Tab 拖拽严禁叠加 HUD）、`ADR-0078`（单色图标与分层风格边界）、`ADR-0086`（表单零高度跳动不变量）、`ADR-0126`（统一浮层 `ZBand` 与 `SurfaceChrome` 规范）

---

## 1. 背景与动机

`ADR-0051`、`ADR-0095` 与 `ADR-0140` 分别建立了进程级拖拽仲裁、路径选择组件与多层防误触守卫体系，但在真实桌面应用表单与资产管理工作流中仍暴露出三处结构性断层：

1. **缺少框架级单源全局拖拽状态上下文**：此前 `PathPicker` 仅消费面向 OS 外部拖入的私有旁路 `PathPickerExternalDragContext`，对进程内发起的数据拖拽（如从资产网格拖起文件夹/文件）完全失明；下游控件无法在渲染与事件上下文中零样板读取“当前是否处于拖拽”及“正在拖拽什么载荷”。
2. **阶段 1（`Standby`）缺少载荷语义前置过滤，且应用内投放未统一收口**：阶段 1 仅凭 `!files.is_empty()` 无差别亮框，导致向目录框拖入多选或 `.txt` 文件时仍提示可投放，误导用户直至悬停才报错；同时应用内数据拖拽松手命中 `PathPicker` 时缺少统一的 `DragGuardSession` 防误触闭环与防重复消费信号。
3. **非法路径静态校验过宽且键入期间不可见**：旧版静态校验放行了 `"asdfgh"` 等裸乱码、不完整 Windows 盘符（`Z:foo`）与不完整 UNC（`\\server`），未结合 `PathPickerMode` 与 `accept_extensions` 校验输入；同时在默认不预留辅助文本槽位（`show_helper_slot == false`）时，`TextInput` 聚焦错误态会隐藏底部强调条，用户仅凭悬停才可见错误原因，键入期间几乎零感知。

因此决定在 `unbound-workspace ← unbound-widgets ← unbound-app ← unbound-ui` 严格单向无环 DAG 上建立单源全局拖拽状态上下文，并升级 `PathPicker` 的零 I/O 静态路径校验与零抖动高可见提示通道。

---

## 2. 已决方案

### 2.1 单源全局拖拽状态上下文与 `ViewContext: Copy` 零破坏拆分

- **契约归属层（`crates/unbound-workspace/src/drag.rs`）**：定义纯逻辑只读数据模型 `GlobalDragState`、`DragPayloadSummary`、`DragPathEntry`、`DragEntryKind`（`Directory | File | Symlink | Unknown`）与 `DropAcceptance`（`Compatible | Optimistic | Incompatible(reason)`）。
- **`ViewContext: Copy` 零破坏拆分**：
  - `unbound_app::ViewContext` 严格维持 `Copy`，仅新增轻量字段 `active_drag_kind: ActiveDragKind` 与 `drag_generation: u64`，并将 `drag_generation` 纳入 `MemoContextStamp` 防止 Memo 缓存屏蔽拖拽态首帧刷新；
  - 完整只读 `&GlobalDragState` 经 `ViewBuilder::global_drag_state(&self)`、`unbound_app::AppContext::global_drag_state(&self)` 与 Facade `unbound_ui::AppContext::global_drag_state(&self)` 零拷贝暴露。
- **进程内数据拖拽生命周期 API**：在 `unbound_app::AppContext` 与 `unbound_ui::AppContext` 同步新增 `begin_data_drag`、`update_data_drag`、`end_data_drag`、`cancel_data_drag`，统一驱动 `DragSessionArbitrator` 与 `DragGuardSession`。
- **零兼容层单源收敛**：物理移除 `PathPickerExternalDragContext`，将 `crates/unbound-app/src/external_drag_probe.rs` 的 `ExternalPathKind` 直接收敛为 `unbound_workspace::DragEntryKind`；OS 外部拖入与进程内数据拖拽统一汇流至单一 `GlobalDragState`，任意生命周期变更或后台异步探盘回填均单调递增 `drag_generation` 并标脏请求重绘。

### 2.2 细粒度载荷元数据与 `ADR-0062` 零磁盘 I/O 边界

- **`DragPayloadSummary` 覆盖多形态与便捷匹配**：包含 `total_count`、`files: Vec<DragPathEntry>`（含 `path`、`kind: DragEntryKind`、归一化小写无前导点 `extension`）、`probe_pending`、`elevated_mode`、`has_text` / `has_url` / `has_image` / `has_virtual_files`、`mime_types`、`custom_namespaces`、`custom_type_ids`、`primary_label`，并提供 `from_files`、`from_directory`、`from_drag_payload`、`has_custom_namespace`、`has_custom_type::<T>`、`matches_extension` 等低样板构造与匹配辅助。
- **零磁盘 I/O 条目类型判定**：
  - 应用内 `begin_data_drag` 允许发起方 0-ms 精确标注 `DragEntryKind` 与自定义命名空间/`TypeId`（零磁盘 I/O）；
  - OS 外部拖入首帧 0-ms 标为 `DragEntryKind::Unknown` + `probe_pending = true`，后台 `ExternalDragProbeCoordinator`（32 项 / 150ms 预算）完成后原地回填 `GlobalDragState` 并递增 `drag_generation` 触发重绘。

### 2.3 基于载荷语义的主动引导态与 `ADR-0140` 应用内投放闭环

- **阶段 1（`Standby`）前置语义过滤**：
  - 仅在 `ActiveDragKind::DataDrag`（包含 `DragGuardPhase::Arming` 起拖即亮）且未被模态阻断时参与判定；
  - `DropAcceptance::Compatible` 与 `DropAcceptance::Optimistic`（OS 异步探测未完成）首帧即刻亮起阶段 1 `Standby` 引导态；
  - 已知 `DropAcceptance::Incompatible(reason)` 在阶段 1 保持静默 `Normal` 不制造视觉噪音，仅在光标悬停于控件上时切为阶段 2 `HoverReject(reason)` 明确告知拒收原因。
- **应用内投放 `PathPicker` 编译期防误触闭环**：
  - 应用内 `DataDrag` 松手命中可见且未受模态阻断的 `PathPicker` 时，由 `AppRuntime` 统一经 `DragGuardSession::evaluate_release(..., DropSafetyClass::Reversible)` 签发 `DropCommitGrant`；
  - 放行后执行 `apply_path_picker_drop(&grant, ...)`（路径规范化 + 写回输入框 + 触发 `on_change` / `on_commit`），并向宿主暴露 `consumed_by_widget` 防止底层容器重复消费；
  - `Arming` 态快甩或回原点松手由 `DragGuardSession` 安全拦截并静默复位。
- **开箱接入与按需消费边界**：本轮开箱将 `PathPicker` 与 `FileDrop` 接入 `GlobalDragState`；`TreeView`、`GenericDataTable`、`VirtualMasonry` 及业务控件经 `ViewBuilder::global_drag_state()` 与声明式辅助方法按需零样板消费，不侵入其既有列表 `reduce` 落盘逻辑。

### 2.4 `PathPicker` 增强零 I/O 静态校验与零抖动聚焦错误气泡

- **静态路径校验规则增强（`PathValidationOptions`）**：在既有 `Empty`、`ControlCharacter`、`InvalidCharacter`、`TrailingDotOrSpace`、`ReservedDeviceName` 基础上新增并默认启用：
  1. `IncompleteDrivePath`：拒绝缺少根分隔符的 Windows 盘符（如 `Z:`、`Z:foo`）；
  2. `IncompleteUncPath`：拒绝缺少服务器名或共享名的 UNC 路径（如 `\\`、`\\server`）；
  3. `TrailingSeparatorForFile` 与 `UnsupportedExtension`：`File` / `SaveFile` 模式拒绝末尾分隔符并校验 `accept_extensions` 白名单；
  4. `NotAbsolute`：默认开启 `require_absolute: true`（接受 `X:\`、`X:/`、`/`、`~/` 或 `\\server\share`），拦截 `"asdfgh"` 等裸乱码；提供 `.with_allow_relative(true)` 给确需相对路径的表单显式放行。
- **“键入即刻可见”且严守 `0×0px` 零布局偏移的三合一提示**：
  1. 修复 `TextInput` 聚焦错误态隐藏 2px 底部错误强调条的缺陷，聚焦与失焦期间均保持清晰错误指示；
  2. 在 `PathPicker` 输入框尾部（浏览按钮左侧）内嵌单色状态图标（`FluentIcon::Error` / `FluentIcon::Warning`，严守 `ADR-0078`）；
  3. 当未预留内联辅助槽（`show_helper_slot == false`）且存在错误/警告时，在输入框聚焦（键入期间）或鼠标悬停期间，通过 `POINTER_THROUGH` 且不抢焦点的浮层（遵循 `ADR-0126` `ZBand` 规范）锚定输入框正下方展示轻量错误气泡，严守 `ADR-0095` / `ADR-0086` `0×0px` 纵向零布局偏移不变量；业务侧异步存在性校验结果经 `with_error_text` / `with_validation` 无缝复用同一呈现通道。

---

## 3. 硬约束与不变量

1. **零磁盘 I/O 红线（`ADR-0062`）**：核心 UI / widgets / app / settings 在输入、静态校验、渲染与拖拽命中阶段严禁同步探测文件系统存在性；OS 外拖仅允许经后台限时异步探测回填内存快照。
2. **零布局偏移不变量（`ADR-0095` / `ADR-0086`）**：`PathPicker` 在拖放四态及合法/错误态切换时严格保持 `0×0px` 纵向零抖动；聚焦错误气泡必须 `POINTER_THROUGH` 且不抢焦点。
3. **跨类型拖拽绝对隔离（`ADR-0051` / `ADR-0067`）**：`TabDrag`、`WindowDrag`、`SplitResizeDrag`、`MarqueeSelect`、`ItemReorder` 期间所有数据投放区强制静默且严禁叠加 HUD。
4. **防误触编译期门禁（`ADR-0140`）**：应用内投放 `PathPicker` 必须经 `DragGuardSession::evaluate_release(..., DropSafetyClass::Reversible)` 签发 `DropCommitGrant` 后方可回填；严禁生产代码引入系统时钟直读、`cfg!(test)` 后门、裸拖拽阈值常量或 `requires_hold_gate`。
5. **单色图标与主题令牌红线（`ADR-0078` / `ADR-0126`）**：零硬编码 RGB、圆角字面量仅取 `0`/`4`/`8`、内嵌状态图标严守单色图标边界。
6. **零兼容层清理**：物理移除 `PathPickerExternalDragContext` 与重复 `ExternalPathKind` 定义，不保留历史旁路分支。

---

## 4. 已否决方案及原因

| 淘汰方案 | 否决原因 |
|---|---|
| 保留 `PathPickerExternalDragContext` 并新增平行的应用内拖拽上下文 | 造成双事实源分叉，OS 外拖与进程内拖拽语义、模态阻断与复位逻辑易漂移，违背单源与零兼容层原则。 |
| 将非 `Copy` 的 `GlobalDragState` 直接塞入 `ViewContext` | 破坏 `ViewContext: Copy` 全仓签名约定，引发大面积非必要改动与每帧深拷贝开销。 |
| 阶段 1（`Standby`）继续仅判断 `!files.is_empty()` 无差别亮框 | 向目录框或受限扩展名框拖入不兼容载荷时仍亮起“可投放”提示，误导用户直至悬停才报错。 |
| 应用内拖拽松手到 `PathPicker` 绕过 `DragGuardSession` 直接回填 | 违背 `ADR-0140` 防误触编译期门禁，易导致快速误甩或回原点松手意外覆盖表单路径。 |
| `PathPicker` 默认放行无前缀相对路径与裸字符串 | 无法检出用户随手输入的 `"asdfgh"` / `"12345"` 等明显非法路径，无法解决核心痛点。 |
| 校验错误时动态增删底部 `helper_key` 文本行 | 直接破坏 `ADR-0095` 与 `ADR-0086` 纵向 `0×0px` 零布局偏移不变量，造成表单跳动。 |

---

## 5. 后果与影响

- **正面后果**：
  - 全框架拥有单一事实源的全局拖拽状态上下文，任何内置或业务控件只需读取 `view.global_drag_state()` 即可首帧响应拖拽并按载荷语义精准过滤；
  - `PathPicker` 静态校验拦截绝大多数明显非法路径且在键入瞬间零抖动呈现清晰错误原因，不再依赖悬停猜测；
  - `apps/showcase` 提供可运行的 `PageId::PathPicker` 交互演示页与无头集成测试，持续守卫视觉、校验与拖放闭环。
- **破坏性变更与迁移成本**：
  - `PathPickerExternalDragContext` 已物理移除、`ExternalPathKind` 收敛为 `unbound_workspace::DragEntryKind`、`PathPickerDesc` 默认开启 `require_absolute = true`；下游依赖相对路径的表单需显式调用 `.with_allow_relative(true)`，迁移细节记录于 `docs/migrations/2026-12-17-global-drag-state-and-path-picker-validation.md`。
