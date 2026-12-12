# 弹窗决策系统、提示与行为设置模块及净帧隐藏机制（承接 ADR-0062 / ADR-0079）

- **Status**: accepted

桌面应用在使用确认弹窗、主窗口关闭策略与调试工具入口时，长期存在四类框架级结构缺口：

1. **已记忆的“不再提示”决策缺少统一治理入口**：用户勾选“不再提示”后，设置界面缺乏集中查看、改选合法动作或恢复“每次询问”的标准位置，也难以安全清理旧版本或已下线模块残留的未注册决策键；
2. **高危操作缺少框架级抑制护栏**：破坏性或不可逆确认弹窗若由上层手工拼接复选框与持久化布尔值，极易误暴露“不再提示”或将敏感操作写入持久记忆；
3. **主窗口关闭策略与弹窗记忆容易产生双份状态撕裂**：若把“关闭主窗口行为”与“关窗确认弹窗记忆”分头存放，既会造成设置页与弹窗决策失步，也会在用户点击“清空全部决策”时意外重置其专门配置好的关窗策略；
4. **关闭模态确认框后立即隐藏窗口存在残影闪现**：弹窗关闭后若直接调用原生平台隐藏窗口，交换链前缓冲仍保留含旧弹窗的上一帧画面；下次经单实例唤醒或系统重新显示窗口时，桌面合成器在首帧新画面提交前会短暂闪现一帧旧确认框残影。

## 关键架构裁决

1. **`unbound-app` 零 I/O 弹窗决策存储、三级作用域与无环依赖落位**：
   - **无环分层落位**：由于 `unbound-settings` 依赖 `unbound-app`，纯内存零 I/O 的弹窗决策核心模型（`PromptSuppressionScope`、`PromptDisplayPlacement`、`PromptActionOption`、`PromptDescriptor`、`PromptDecisionStore`、`PromptDecisionRegistry`、`PromptDecisionRecord`、`PromptDecisionError`、`PROMPT_ID_WINDOW_CLOSE` 及相关常量）定义在 `unbound-app` 中，并由 `unbound-settings` 与 `unbound-ui` 门面层统一重导出，使 `StandardAlertDialog` 与模块化设置系统共享同一套领域类型且零循环依赖。
   - **零磁盘 I/O 契约（遵循 ADR-0062）**：`PromptDecisionStore` 与 `SettingsState` 保持纯内存零磁盘 I/O；`serde` 序列化严格只落盘 `Persistent` 条目，所有状态变更均经强类型 `SettingsEvent` 由 `apply_event` 确定性归约，持久化介质与落盘时机完全交由宿主应用或门面层可选适配器掌控。
   - **三级抑制作用域一等建模（`PromptSuppressionScope`）**：
     - `Persistent`：持久记忆，支持 `serde` 跨重启保留，在设置页可见、可改选、可撤销；
     - `SessionOnly`：仅本次会话内存瞬态，绝不参与 `serde` 序列化落盘；
     - `NeverSuppress`：高危或不可逆操作强制禁止抑制，存储层拒绝写入并返回 `PromptDecisionError::NeverSuppress`，弹窗层同步强制隐藏复选框。

2. **`BuiltinSettingsModule::PromptsAndBehavior`、`PROMPT_ID_WINDOW_CLOSE` 单一真相源与 `DedicatedControl` 所见即所清边界**：
   - **第 8 内置设置模块（承接 ADR-0079）**：新增 `BuiltinSettingsModule::PromptsAndBehavior`（中文「提示与行为」，英文 `Prompts & Behavior`），内含「已记忆弹窗决策（Remembered Prompt Decisions）」与「窗口与调试行为（Window & Debug Behavior）」两个分节，自动接入 `SettingsSearchIndex` 中英双语全局搜索，并支持宿主经 `SettingsExtensionSlot` 追加自定义行为行。
   - **单一真相源（SSOT）**：框架预置标准决策键 `PROMPT_ID_WINDOW_CLOSE = "unbound.window.close"`（合法动作值 `exit` / `minimize_to_tray`，无记录即 `ask` / 每次询问），作为主窗口关闭行为的唯一真相源，彻底消除关窗配置与关窗弹窗记忆的双份状态撕裂。
   - **归位隔离与所见即所清**：`PromptDescriptor` 通过 `PromptDisplayPlacement` 显式区分 `GenericList` 与 `DedicatedControl`。`PROMPT_ID_WINDOW_CLOSE` 标记为 `DedicatedControl`，仅在分节 2 的专有下拉控件中展示（且仅当宿主在视图配置中声明支持托盘/关窗策略时呈现），不在分节 1 通用列表中重复出现；分节 1 的计数统计与「清空全部决策」严格只作用于 `GenericList` 条目及未注册残留旧键，保证“所见即所清”，绝不误清 `DedicatedControl` 专有策略。
   - **未注册残留旧键兜底**：当 `PromptDecisionStore` 含有 `PromptDecisionRegistry` 未注册的历史旧键时，分节 1 以只读文案配合独立「清除」按钮优雅展示，既允许安全清理孤儿配置又避免运行时崩溃。

3. **全 `Select` 下拉交互与 `StandardAlertDialog` 复选框护栏解耦**：
   - **统一 `Select` 下拉控件**：第 8 模块两分节全部采用 `Select` 下拉菜单替代横向分段按钮组，涵盖已记忆通用决策的合法动作改选与切回「每次询问」、关闭主窗口行为选择，以及「UI 调试工具（UI DevTools）」对 `DevToolsPolicy`（`Enabled` / `HotkeyOnly` / `Disabled`，通过稳定字符串 `serde` 适配器持久化并同步至运行时，非禁用态附带轻量「打开 (F12)」按钮）的配置，兼顾双语长文案容纳、窄视口排布一致性与可扩展动作列表。
   - **存储/注册表与弹窗控件正交解耦**：`PromptDecisionStore` 与 `PromptDecisionRegistry` 不绑定具体 UI 弹窗实现；在 `unbound-app` 的 `StandardAlertDialog` 上提供与 `PromptSuppressionScope` / `PromptDescriptor` 对接的便捷护栏契约（`suppression_scope`、`with_prompt_descriptor`、`with_suppression_checkbox`、`with_descriptor_checkbox`、`effective_checkbox`）：当作用域为 `NeverSuppress` 时强制忽略复选框配置、不渲染也不进入焦点环，从控件层兜底防止高危操作误暴露“不再提示”。同时提供标准三按钮关窗确认弹窗构造辅助 `StandardAlertDialog::window_close_confirm`（最小化到托盘 / 退出应用 / 取消，含可选勾选槽位）。

4. **`DeferredHideState`（`HideAfterCleanPresent`）对称复用 `DeferredRevealState` 根治隐藏残影闪现**：
   - **对称状态机设计**：在 `unbound-app` 对称复用既有 `DeferredRevealState` 架构，新增 `DeferredHideState`、`WindowCommand::HideAfterCleanPresent` 与 `AppContext::hide_window_after_present()`，统一接入单窗（`WindowedRunner`）与多窗宿主渲染/呈现生命周期。
   - **先净帧呈现、再真实隐藏**：收到净帧隐藏请求后进入挂起态，保持窗口短暂可见并立即请求重绘 1 帧已移除模态弹窗的干净画面；待该帧完成 `present` 刷新交换链后，立即执行真实隐藏，确保下次重新显示窗口时交换链首帧绝不闪现旧确认框残影。
   - **取消竞态与兜底防卡死**：挂起等待期间若收到显窗或前台激活请求，立即自动取消挂起隐藏，避免竞态将刚唤醒的窗口重新隐藏；若遇窗口已最小化、`0x0` 尺寸、帧跳过/呈现失败或超过极短超时阈值，则走兜底路径直接完成隐藏，杜绝窗口永久卡在可见态。

## Considered Options

- **将弹窗决策模型放进 `unbound-settings`**：会导致 `unbound-app` 的 `StandardAlertDialog` 无法直接消费 `PromptSuppressionScope` 与 `PromptDescriptor`，要么产生循环依赖，要么迫使 `unbound-app` 维护第二套镜像枚举导致语义漂移；下沉至 `unbound-app` 并由上层重导出成本最低且保持严格无环。
- **在框架层直接读写磁盘保存弹窗决策**：虽能减少宿主接入代码，但直接违背 ADR-0062 零磁盘 I/O 红线，剥夺宿主对配置文件格式、存储目录与原子落盘时机的控制权。
- **为“关闭主窗口行为”单独建配置字段，或允许「清空全部决策」无差别清空整个 `PromptDecisionStore`**：分头建字段会引入双份真相源与同步竞态；无差别清空则会导致用户在「已记忆弹窗决策」点击清空时意外丢失「窗口与调试行为」中的专有配置，违背“所见即所清”直觉。
- **在弹窗关闭后使用固定 `sleep` 延时再隐藏，或依赖系统动画掩盖残影**：固定延时既无法保证交换链确实完成 1 帧干净 `present`（高负载下仍会闪现），又会在正常帧率下引入无谓延迟；基于 `DeferredHideState` 锚定真实 `present` 完成信号兼顾零残影与最低延迟。

## Consequences

- 上层桌面应用可通过声明式 `PromptDecisionRegistry`、纯内存 `PromptDecisionStore` 与强类型 `SettingsEvent` 零样板接入通用“不再提示”决策治理、高危操作防误抑制护栏及托盘关窗单一真相源，同时完全保留自身持久化边界。
- 所有依赖 `BuiltinSettingsModule` 的穷举匹配（含 `unbound-ui` 门面设置画布与设置搜索索引）统一扩展至 8 个内置模块。
- 单窗与多窗宿主在隐藏窗口到托盘等场景下获得确定性的 1 帧净帧刷新保障，并通过无头状态机接缝可 100% 离线验证正常路径、显窗取消与异常兜底。
- 关联架构基线：承接 ADR-0062（状态持久化零磁盘 I/O 红线）与 ADR-0079（模块化 Win11 设置系统）。
