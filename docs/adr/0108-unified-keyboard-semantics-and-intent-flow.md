# ADR-0108：统一键盘语义层核心架构与单向受控意图流

- **状态**：已采纳（2026-12-13）
- **关联议题**：`unbound-ui/unbound-ui#1401`、`#1472`、`#1473`、`#1475`、`#1601`、`#1608`
- **关联 ADR**：[ADR-0087（桌面级焦点树、输入仲裁与浮层焦点陷阱架构）](0087-desktop-focus-and-input-arbitration-architecture.md)、[ADR-0109（浮层键盘会话、安全默认动作、自动 BringIntoView 与无障碍同源单帧投影）](0109-overlay-keyboard-session-bring-into-view-and-a11y-projection.md)

## 背景

`unbound-ui` 已通过 ADR-0087 Wave 1/2 建成了桌面级帧态扁平 Arena `FocusTree`、每窗口持久 `FocusManager`、6 级确定性 `InputArbiter` 以及声明式 Focus Adorner 双层焦点环底座。然而，在真实桌面应用与无障碍使用场景下，仍存在明显的“能聚焦却无法顺畅用键盘完成操作”的结构性断层：

1. **基础控件激活语义分散且存在遗留旁路黑洞**：按钮、复选框、开关与链接对 `Enter`/`Space` 的响应各自为政，缺乏按压视觉态与按键连发（`repeat`）防护，容易与控件内部 `reduce` 产生双触发或幽灵空格泄漏；同时 5 个遗留扁平 `WidgetSpec` 变体未接入挂载分发管线，导致键盘激活失效。
2. **复合控件子焦点失联与键分裂**：当焦点落入 `NavigationView`、`Tabs`、`Segmented`、`RadioButtons`、`ToggleSplitButton`、`SearchBox`、`Combobox`、`AddressBar` 等复合控件内部子焦点节点时，`AppEvent::Key`、`Text`、`Ime` 与 `Wheel` 无法透明解析并回传挂载宿主；部分控件还存在子热区键与子焦点键分裂、或漏报 `TextInputMode.cursor_area` 导致中文 IME 候选框锚点错位的问题。
3. **缺乏作用域级声明式按键让渡与双模漫游**：`RovingPolicy` 未区分“移焦即选中”与“移焦待激活”，且框架缺乏合法的局部按键让渡机制，迫使下游专业应用（如文件管理器查看器 `Tab` 受控态、全窗 `Space` 预览、虚拟网格方向键选区与 `TypeToFilter`）在壳层堆砌侵入式按键拦截胶水。
4. **受控控件键盘改态后下帧回弹**：`Select`、`Segmented`、`Pivot`、`ToggleSplitButton`、`ThemeModeToggle`、`SettingsExpander` 等受控控件在键盘修改内部状态后缺乏与指针等价的单向语义意图回传，下一帧重建视图时即被 `sync_state` 静默覆写回滚。

## 决策

在不破坏 ADR-0087 焦点拓扑与输入仲裁不变量、坚持零兼容债的前提下，为 `unbound-ui` 建立**统一键盘语义层（Unified Keyboard Semantics Layer）**，包含五项核心架构决策：

### 1. 纯值策略下沉、`keyboard_dispatch/` 物理抽离与逐窗状态隔离

- **纯值策略下沉至 `unbound-input`**：将跨 crate 共享的纯值策略类型（`ActivationPolicy`、`RovingActivation`、`KeyCapturePolicy` 以及配套于 ADR-0109 的 `DefaultActionPolicy`、`EscapePolicy`）全部下沉至 `crates/unbound-input/src/focus/types.rs`，保持 `unbound-input` 位于依赖图最底层，供 `unbound-widgets` 与 `unbound-app` 零循环依赖地声明与消费。
- **物理抽离 `keyboard_dispatch/`**：从庞大的 `crates/unbound-app/src/lib.rs` 中将键盘路由、按压激活会话与作用域让渡仲裁物理抽离至独立模块群 `crates/unbound-app/src/keyboard_dispatch/`（`mod.rs` / `activation.rs` / `routing.rs` / `key_capture.rs`），并将核心决策逻辑纯函数化以支持无头单元测试。
- **逐窗隔离状态归属**：按键按压会话 `pressed_key_session: Option<PressedKeySession>` 存放于逐窗隔离的 `AppRuntime<A>` 实例内部，严格继承 ADR-0087 的多窗口独立隔离原则，严禁引入进程全局静态状态。

### 2. 声明式 `ActivationPolicy` 与 `PressedKeySession` 按压激活会话

在 `FocusNode` 上新增声明式 `activation: ActivationPolicy`（默认 `ActivationPolicy::None`，向后兼容既有焦点树构造），按 WAI-ARIA APG 与 WinUI 3 规范统一定义五类激活语义：

| 策略变体 | `Enter` 行为 | `Space` 行为 | 适用控件示例 |
| :--- | :--- | :--- | :--- |
| `None` | 框架不合成激活 | 框架不合成激活 | 容器、只读区域、文本输入框 |
| `Button` | 非重复 `KeyDown` 立即合成单次激活 | 非重复 `KeyDown` 进入 `PressedKeySession`（驱动 `ControlPhase::Pressed`），同节点 `KeyUp` 合成唯一 `AppEvent::Click` | `Button`、`ToggleButton`、`CopyButton` |
| `Toggle` | 不触发切换，放行给表单/弹窗 `DefaultActionPolicy` | 非重复 `KeyDown` 进入 `PressedKeySession`，同节点 `KeyUp` 合成单次切换激活 | `Checkbox`、`Switch` |
| `Link` | 非重复 `KeyDown` 立即合成单次激活 | 不触发激活，放行页面滚动或覆盖层 | `HyperlinkButton` / `Link` |
| `Custom` | 框架永不合成 `Click`，完全交由控件自定义 `reduce` | 框架永不合成 `Click`，完全交由控件自定义 `reduce` | `Slider`、`TreeView`、`VramPreviewCanvas`、`EXPLODED_VIEWPORT_FOCUS_ID` 等自定义交互控件 |

- **修饰键与连发过滤**：标准激活路径统一过滤 `Ctrl`/`Alt`/`Meta`/`Shift` 修饰键与 `repeat == true`，杜绝按住不放时的连发轰炸。
- **幽灵空格抑制**：当 `PressedKeySession` 处于 `Space` 按压期间，键盘入口必须返回 `consumed = true`，且运行时抑制紧随到达的 `AppEvent::Text(" ")`，防止向过滤或文本逻辑泄漏幽灵空格。
- **原子取消与清理**：在窗口失活（`AppRuntime::set_window_focused(false)`）、焦点变更或失焦、按下 `Esc`、模态入栈或发生 `PointerDown` 时，原子清零 `pressed_key_session` 并撤销按压视觉态，绝不产生残留按压态或切回窗口误触发。

### 3. 复合子键透明路由 `(host_key, active_sub_key)` 与 `hit_owners` 补全

- **零兼容债升级 `UiWidget::reduce`**：升级签名至 `reduce(&self, state, rect, event, ctx: &WidgetReduceCtx) -> WidgetReduceOutcome`，其中 `WidgetReduceCtx` 携带 `{ host_key: u64, active_sub_key: Option<u64>, is_key_repeat: bool }`；`WidgetInputEvent` 新增 `KeyUp(KeyChord)`（保持既有 `KeyDown(KeyChord)` 元组形态不变）。
- **子焦点归属自动登记**：`SceneCollector` 在回放 `focus_emits` 时，自动将控件发射的全部子 `FocusNode` 与 `FocusScope` ID 登记入 `hit_owners`，消除仅靠指针 `sub_hits` 登记导致的子焦点宿主反查缺失。
- **全链路前置宿主解析**：`dispatch_outcome` 对 `AppEvent::Key`（含 `KeyUp`）、`Text`、`Ime` 与 `Wheel` 全链路前置 `resolve_mounted_widget_key`，将真实的 `(host_key, active_sub_key, is_key_repeat)` 注入 `WidgetReduceCtx`。
- **复合控件一致性修复**：统一 `Segmented` 子热区键与子焦点键为单一真源；补齐 `NavigationView` 与 `WorkspaceChrome` 搜索框的 `TextInputMode.cursor_area` 上报并确保 `AddressBar` 非编辑面包屑态不误报 `TextInputMode::Active`；同步修复 `PathPicker` 空格键字符匹配与 `SettingsExpander` 未过滤修饰键等既有缺陷。

### 4. 双模 `RovingActivation` 与 Step 3.5 `KeyCapturePolicy` 作用域让渡契约

- **双模漫游激活**：在 `RovingPolicy` 上新增 `activation: RovingActivation`（默认 `ManualActivate`）：
  - `FollowFocus`（如 `RadioButtons` 及可选配置的 `Segmented`）：方向键或 `Home`/`End` 漫游移焦同帧产出选中意图；
  - `ManualActivate`（如 `Tabs`、`NavigationView`、`Toolbar`、`Menu`）：方向键仅移动焦点，等待用户显式按 `Enter`/`Space` 激活。
- **Step 3.5 作用域按键捕获让渡**：在 `FocusScope` 上新增位标志 `key_capture: KeyCapturePolicy`（默认空集，支持组合 `CAPTURE_TAB | CAPTURE_ARROWS | CAPTURE_SPACE | TYPE_TO_FILTER`）。
- 在 ADR-0087 的 6 级 `InputArbiter` 中，于 **Step 3（聚焦控件消费与冒泡）未消费之后、Step 4（框架焦点导航与激活）及 Step 5（作用域/全局快捷键）之前** 确立 **Step 3.5**：沿当前焦点所属的祖先 `FocusScope` 链由内向外匹配 `KeyCapturePolicy`；命中时抑制 Step 4/5 抢占，并将事件定向交由对应作用域宿主（`event_target = Some(scope_id)`，且跳过已在 Step 3 访问过的宿主以避免重复派发）。

### 5. 受控控件单向 `WidgetIntent` 意图流与遗留 `WidgetSpec` 旁路清零

- **同源单向语义意图流**：`UiWidget::reduce` 返回 `WidgetReduceOutcome { consumed: bool, intent: Option<WidgetIntent> }`（涵盖 `Activate { sub_key }`、`SelectIndex(usize)`、`Toggle(bool)`、`ValueChanged(f32)`、`Expanded(bool)` 等语义意图）。
- **无痛桥接现有业务绑定**：键盘与指针交互产出完全同源的 `WidgetIntent`，由 `AppRuntime` 统一优先桥接现有 `bind_action` / `select_action` / `segmented_action` / `bind_*` 绑定，无绑定时回退派发标准 `AppEvent::Click`（或对应语义事件）；业务层在同帧更新权威模型后，下一帧 `sync_state` 自然回流同步，彻底消除受控控件键盘改态回弹。
- **遗留扁平旁路彻底清零**：删除 `WidgetSpec::{Button, Checkbox, Switch, Slider, Alert}` 5 个遗留扁平旁路变体，将全仓生产与测试调用迁移至 `UiWidget`，并将 `WidgetSpec::AddressBar` 双轨收口至 `UiWidget(AddressBarDesc)`。

### 6. 检查视图作用域快捷键、`VramPreviewCanvas` `ActivationPolicy::Custom` 与无头搜索框单源化（Spec `#1601` 修订）

- **`VramPreviewCanvas` `ActivationPolicy::Custom` 边界**：VRAM 纹理预览画布焦点节点（`DEVTOOLS_VRAM_PREVIEW_CANVAS_FOCUS_ID`）显式声明 `ActivationPolicy::Custom`，使 `Space` 仅在画布聚焦时触发预览冻结/解冻；检查视图其余按钮、切换项与列表项严守标准 `ActivationPolicy::{Button, Toggle}`，不引入特例旁路。
- **跨平台 `PrimaryMod` 与严格面板/作用域隔离**：跨面板与外壳级快捷键统一采用跨平台 `PrimaryMod`（Windows/Linux `Ctrl` 与 macOS `Cmd`/`Meta` 双态等价，且不含 `Alt`），如 `PrimaryMod+[`/`]` 切换顶层面板、`PrimaryMod+F` 聚焦当前活跃面板搜索框、`PrimaryMod+R` 刷新（严格限定焦点位于 DevTools `FocusScope` 且当前面板支持刷新，绝不抢占宿主窗快捷键）、`PrimaryMod+E`/`PrimaryMod+Shift+F` 控制 Performance 录制与抓帧；单键（如 `1–5` 切 VRAM 通道、`B`/`O` 切换棋盘格与叠加框、`[`/`]`/`S`/裸 `R` 操控 3D 爆炸视图）严格绑定当前激活面板与非文本 `FocusScope`，全面板零串扰。
- **搜索框直切无头 `TextEditState`**：DevTools 4 个搜索/过滤框（Elements 节点搜索、Styles 属性过滤、Console 日志搜索、VRAM 资源搜索）直接替换为标准无头 `TextEditState`（仅保留只读字符串访问器，零双写镜像），统一享有光标移动、选区、`PrimaryMod+A/C/Z/Shift+Z` 撤销重做与双态 IME `Preedit` 保护。

## 硬约束与不变量

1. **单向防双触发不变量**：Step 3（`UiWidget::reduce` + 应用冒泡）恒先于框架激活合成；仅当 `!widget_consumed && !stopped` 时才允许进入 `ActivationPolicy` / `PressedKeySession` 路径，且 `Button`/`Checkbox`/`Switch` 严禁在 `reduce` 中私自重复消费 `Enter`/`Space`。
2. **幽灵空格抑制不变量**：`PressedKeySession` 处于 `Space` 按压期间，键盘分发入口必须返回 `consumed = true` 且运行时抑制紧随的 `AppEvent::Text(" ")`，严禁向文本输入或过滤逻辑泄漏幽灵空格。
3. **按压会话原子清理不变量**：`pressed_key_session` 必须逐窗独立存放在 `AppRuntime` 内，并在窗口失活、焦点变更/失焦、`Esc`、模态入栈及 `PointerDown` 时原子清零。
4. **`TYPE_TO_FILTER` 严格门控不变量**：`KeyCapturePolicy::TYPE_TO_FILTER` 仅在 `TextInputMode::None`、`!ime_preedit_active` 且无 `Ctrl`/`Alt`/`Meta` 修饰键时生效，绝不截胡文本输入、IME 组合或组合快捷键。
5. **与 ADR-0087 正交一致不变量**：本决策严格承接 ADR-0087 的 `FocusTree`、`FocusManager`、`TextInputMode` 唯一真源与 6 级 `InputArbiter` 顺序，不引入任何旁路焦点表或破坏性覆盖。
6. **下游零非预期破坏约束**：`Application` 与 `UnboundApp` 任何新增回调均须提供默认空实现，保证生态下游仓库（`unbound-installer`、`pengj-env`、`chahu-render-debugger`、`dunting`）级联升级可控。

## 已否决的替代方案

- **将 `PressedKeySession` 放入 `FocusManager`，或新建独立 `unbound-keyboard` crate**：前者破坏 `FocusManager` 纯焦点拓扑与调和引擎的单一职责；后者引入无谓跨 crate 治理与循环依赖成本。
- **在 Step 3 之前前置合成 `Click`，或令 `Space` 于 `KeyDown` 直接触发激活**：前置合成会剥夺控件自主消费按键的优先权；`Space` 按下即触发违背 WAI-ARIA 与 WinUI 3 桌面规范，无法支持按压视觉态及 `Esc`/移焦取消。
- **向 `WidgetInputEvent` 全部变体塞入 `sub_key`/`repeat`，或保留旧 `reduce` 同时新增 `reduce_with_context`**：前者污染 11 个事件变体并破坏下游 `KeyDown(chord)` 模式匹配人体工程学；后者违背零兼容债原则，造成长期双轨维护负担。
- **纯靠 Step 3 `Propagation::Stop` 或命令式 `KeyLayer` 闭包栈承接作用域按键**：前者强耦合脆弱持焦态，子焦点迁移即失效；后者不可被 DevTools 与无头门禁静态检查且引入闭包生命周期负担。
- **仅派发全新 `AppEvent::WidgetChanged` 强迫业务全量迁移，或键盘改态后下帧跳过 `sync_state`**：前者与现有 `bind_action`/`AppEvent::Click` 业务大盘割裂；后者会导致 UI 展示与业务模型永久撕裂。

## 影响与迁移范围

- **`unbound-input`**：新增纯值策略类型并扩展 `FocusNode`、`RovingPolicy`、`FocusScope`，默认值全量向后兼容。
- **`unbound-widgets`**：原子升级 `UiWidget::reduce` 签名、`WidgetReduceCtx`、`WidgetReduceOutcome`、`WidgetIntent` 与 `WidgetInputEvent::KeyUp`，补全 `SceneCollector` 的 `hit_owners` 登记，统一 `Segmented` 键与搜索框 IME 光标区。
- **`unbound-app` 与 `unbound-settings`**：抽离 `keyboard_dispatch/`，接入激活会话、复合子键路由、Step 3.5 让渡与 `WidgetIntent` 桥接，清零 5 个遗留 `WidgetSpec` 旁路并收口 `AddressBar`。
- **生态下游四仓**：上游验绿合入 `main` 后，下游仓可直接接入 `KeyCapturePolicy` 与标准受控意图流，卸载手工壳层仲裁与焦点白名单胶水。
