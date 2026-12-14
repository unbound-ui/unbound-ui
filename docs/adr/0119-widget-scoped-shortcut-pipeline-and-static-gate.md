# 0119：Widget-scoped 统一快捷键命令管线、L0 输入安全护栏与静态防回潮门禁（承接 ADR-0046 / ADR-0087 / ADR-0108）

- **Status**: accepted

`unbound-ui` 在 ADR-0046 中建立了 `CommandRegistry`、`ShortcutEngine`、`KeymapOverrides` 与 `ShortcutContextStack` 基础设施，并在 ADR-0087 / ADR-0108 中固化了 6 级全序 `InputArbiter` 与统一键盘语义层。但在实际运行时链路中，组件级键盘交互与快捷键系统之间存在五项结构性断裂：

1. **管线顺序倒置**：`AppRuntime::key_inner_with_consumed` 先在 Step 3 将原始 `WidgetInputEvent::KeyDown(KeyChord)` 直接送给聚焦控件，直到 Step 5 才求值 `ShortcutEngine`。48 个内置控件与 7 处宿主在 Step 3 提前硬编码消费按键，导致用户在快捷键面板中重绑定或解绑命令后对控件完全失效。
2. **缺少组件级命令分发通道**：`WidgetInputEvent` 未提供 `Command` 变体，`AppRuntime::dispatch_shortcut_matches` 仅产出应用级 `AppEvent::Command`，无法将命中命令路由回 `mounted_widgets`。
3. **控件未自动声明焦点级上下文**：`FocusNode` 与 `FocusScope` 缺少 `shortcut_context` 元数据，各控件无法在发射焦点拓扑时声明自身语义上下文，导致上下文栈长期依赖手工维护。
4. **内置命令目录覆盖不全**：`NAV_LEFT`/`NAV_RIGHT`/`NAV_HOME`/`NAV_END`/`NAV_PAGE_UP`/`NAV_PAGE_DOWN` 虽已定义常量却未在 `register_builtin_defaults()` 注册，且缺少媒体控制、地址栏、查找跳转、内联重命名、密码显隐、下拉展开、可重排列表项、UI 缩放与 DevTools/爆炸视图/性能面板等内置命令。
5. **缺少硬编码防回潮门禁**：无自动化静态检查拦截组件与宿主代码中新增的物理按键硬编码分支。

本 ADR 固化组件级统一快捷键分发底座、L0 输入安全护栏、全量内置命令契约以及防回潮静态门禁规则。

## 关键架构裁决

1. **`FocusNode` / `FocusScope` 声明式 `shortcut_context` 与自动祖先链收集（`unbound-input` / `unbound-app`）**：
   - `FocusNode` 与 `FocusScope` 新增零堆分配、保持 `Copy` 语义的 `shortcut_context: Option<&'static str>` 字段与 `const fn with_shortcut_context(&'static str)` 构建器，并纳入 `FocusTree` 增量拓扑指纹计算。
   - `FocusTree::shortcut_contexts(FocusId)` 沿根祖先 `FocusScope` → 嵌套 `FocusScope` → 当前聚焦 `FocusNode` 顺序（外层在前、内层在后）自动收集 `(context, FocusId)` 对；同名上下文保留更内层声明者。
   - `AppRuntime::collect_active_shortcut_context_stack()` 将显式 `shortcut_context_stack`、`key_context`、`FocusTree` 祖先链与 `ViewBuilder::bind_scope_shortcut_context` 统一合并为权威上下文栈，供 `ShortcutEngine` 匹配与精准目标节点（`target_node`）解析复用。

2. **Step 2.8 Widget Command 优先分派阶段与无重复求值回落（`unbound-widgets` / `unbound-app`）**：
   - `WidgetInputEvent` 新增 `Command { id: CommandId, phase: TriggerPhase }` 变体，未显式处理该变体的控件默认返回未消费（`WidgetReduceOutcome::ignored()`）。
   - `InputArbiter` 在 Step 2（IME 组合态）之后、Step 3（聚焦控件原始 `KeyDown` 冒泡）之前插入 **Step 2.8 `KeyArbitrationDecision::WidgetCommandDispatch`** 阶段：
     - 先经 L0 护栏判定；放行时对 `ShortcutEngine` 执行**单次求值**（严禁在 Step 2.8 与 Step 5 对同一按键重复驱动状态机，保护多步和弦序列）。
     - 命中命令后，优先将 `WidgetInputEvent::Command { id, phase }` 路由至上下文声明节点或当前聚焦节点的已挂载 `UiWidget::reduce`，同步桥接 `WidgetIntent` 与 `form_bindings`。
     - 若全部命中命令均被控件消费，立即短路返回，不再触发 Step 3 原始 `KeyDown` 与 Step 4/5；若控件未消费，则先回落 Step 3 原始 `KeyDown` 与 Step 3.5/4，若仍未消费则在 Step 5 直接复用未消费的匹配结果派发应用级 `AppEvent::Command`，确保零重复求值与向后兼容。

3. **L0 文本 / IME / 安全逃生护栏（`InputArbiter::is_l0_widget_command_blocked`）**：
   - **IME 组合态绝对保护**：当 `ime_preedit_active == true` 时，无条件阻断全部快捷键与 Widget Command（包括带 `Ctrl`/`Alt` 的组合键），绝不干扰候选词与预编辑。
   - **`Tab` / `Shift+Tab` 焦点遍历通道保护**：无 `Ctrl`/`Alt`/`Meta` 修饰的 `Tab` / `Shift+Tab` 永远禁止在 Step 2.8 被无修饰快捷键劫持（`Ctrl+Tab` / `Ctrl+Shift+Tab` 正常放行）。
   - **文本编辑态保护**：当 `TextInputMode::Active` 时，无 `Ctrl`/`Alt`/`Meta` 修饰的可打印字符（含 `Shift+字符`）、空格、退格/删除、方向键、`Home`/`End`、`Enter` 与 `Escape` 均被 L0 护栏拦截，直接留给文本编辑与安全逃生通道；带 `Ctrl`/`Alt`/`Meta` 修饰键或功能键（如 `Ctrl+C`、`Alt+F8`、`F3`）正常放行进入 Widget Command 分派。

4. **全量内置命令目录与零硬冲突不变量（`unbound-input::commands`）**：
   - 补齐此前遗漏的 6 条导航命令默认绑定（`NAV_LEFT`/`NAV_RIGHT`/`NAV_HOME`/`NAV_END`/`NAV_PAGE_UP`/`NAV_PAGE_DOWN`，上下文 `"List"`）。
   - 新增媒体控制（`"MediaTransport"`）、地址栏（`"AddressBar"`）、查找跳转（`"Search"`）、内联重命名（`"InlineEdit"`）、密码显隐（`"PasswordBox"`）、下拉展开收起（`"Dropdown"`）、可重排卡片（`"ReorderableItem"`：`REORDER_MOVE_UP/DOWN/TOP/BOTTOM`）、UI 缩放（全局）与 DevTools / 性能面板 / 爆炸视图（全局与面板局部）完整内置命令及规范上下文常量 `builtin_contexts`。
   - 所有出厂内置命令默认绑定必须通过 `detect_conflicts` 零 `ConflictSeverity::Hard` 冲突单测门禁。

5. **组件/宿主分批收编与 CI 静态防回潮门禁**：
   - 在本底座合入后，按爆炸半径分批将 12 个 A 类命令控件 + 7 处宿主与 36 个 B 类导航/折叠/步进控件迁移至 `FocusNode::with_shortcut_context` + `WidgetInputEvent::Command`，并以 `keyboard_rebound_tests` 验证动态改键生效、旧键失效与 L0 护栏不击穿。
   - 同步引入静态防回潮扫描脚本并接入 `just gate-check` 与 `.github/workflows/gate.yml`，拦截未经白名单豁免（如 `HotkeyInput` 录制器、原生文本字符/光标编辑）的物理按键硬编码。

## Considered Options

- **直接将 Step 5 整体前移至 Step 3 之前**：缺少 L0 文本/IME/安全逃生护栏与组件消费反馈，会导致单键快捷键劫持中文输入法与正常打字，且无法让控件优先消费自身命令，故否决。
- **在 `FocusNode` 中使用 `Option<String>` 存储 `shortcut_context`**：破坏 `FocusNode` 的 `Copy` 与 `const fn` 特性，并在每帧焦点树重建热路径引入堆分配；采用 `Option<&'static str>` 保持零堆分配与完整兼容，故采纳。
- **在 Step 2.8 与 Step 5 分别调用两次 `ShortcutEngine::process`**：会破坏多步和弦序列（如 `Ctrl+K, Ctrl+S`）与长按/连击内部状态机，并引发重复触发；在 Step 2.8 单次求值并向 Step 5 传递未消费匹配列表彻底消除状态污染。

## Consequences

- 任意挂载控件只需通过 `FocusNode::with_shortcut_context`（或祖先 `FocusScope::with_shortcut_context`）声明上下文并在 `UiWidget::reduce` 中响应 `WidgetInputEvent::Command`，即可自动获得全局一致的快捷键定制、重绑定、解绑与重置能力。
- 文本输入、中文 IME 组合、焦点 `Tab` 遍历与 `Esc` 安全逃生由 L0 护栏统一兜底，现有 28 控件无头键盘门禁保持零回归。
- 未迁移的存量控件自动沿未消费路径回落至 Step 3 原始 `KeyDown`，允许 Wave 2/3 分批平滑迁移而不阻断主干演进。
