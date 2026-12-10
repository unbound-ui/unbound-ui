# 对标现代桌面框架焦点架构与标准导航键位（issue #1119）

- 状态：调研完成
- 日期：2026-12-11
- 关联：焦点架构寻路地图 `unbound-ui/unbound-ui#1116`、调研工单 `unbound-ui/unbound-ui#1119`（阻塞 `#1120`、`#1122`、`#1123`）

## 1. 结论摘要

综合对标 **WinUI 3 / Windows 桌面规范**、**Flutter Desktop**、**Slint**、**Zed GPUI** 以及 **WAI-ARIA APG** 一手官方文档与源码，面向 `unbound-ui` 的焦点架构提炼出 5 条核心设计结论：

1. **焦点树必须与每帧 UI 树解耦，用持久化稳定标识 + 作用域 `last_focused` 栈保活**：Flutter 用长生命周期 `FocusNode`/`FocusScopeNode` 稀疏树 + `reparent` 应对声明式重建；GPUI 用持久化 `FocusHandle`（`FocusId`）挂载到每帧临时 `Element`（`track_focus`）上并在帧内构建 `DispatchTree`；WinUI 3 通过 `TabFocusNavigation`（`Local`/`Cycle`/`Once`）与 `GettingFocus`/`LosingFocus` 实现容器记忆与重定向。`unbound-ui` 应把焦点归属绑定在跨帧稳定的逻辑节点/作用域标识上，并在每个 `FocusScope` 内维护最近聚焦历史栈。
2. **“容器聚焦”与“文本编辑/IME 激活态”必须显式分层，禁止焦点即激活 IME**：GPUI 仅在文本元素实际进入可编辑绘制路径时调用 `Window::handle_input(&focus_handle, ElementInputHandler)` 才向平台激活 IME；Flutter 只有 `EditableTextState` 建立 `TextInputConnection` 时才接管文本输入，且 `Focus.onKeyEvent` 优先于文本输入管线；Slint 通过独立 `TextInput` 元素与 `TextInputInterface.text-input-focused` 区分普通 `FocusScope` 与文本输入态。复合控件（如可编辑表格单元、树节点重命名、组合框）在浏览选中态仅持有容器焦点，须通过显式触发（`F2` / `Enter` / 点击编辑区）才激活文本编辑与 IME。
3. **标准桌面键盘导航应按“框架焦点引擎 / 控件内部漫游 / 应用快捷键”三层划分职责**：除 `Tab`/`Shift+Tab`（控件间线性遍历）与 `F6`/`Shift+F6`（主区域/窗格循环）外，完整桌面体验还必须纳入 `Ctrl+F6`（子文档/关联窗格）、`Ctrl+Tab`/`Ctrl+Shift+Tab`（标签页切换或跳出捕获 `Tab` 的编辑器/表格）、`Esc`（逐层退出编辑态/轻关闭浮层/模态框）、`Alt`/`F10`（菜单栏与访问键 KeyTips 模式）、方向键 + `Home`/`End`/`PageUp`/`PageDown`（复合控件单 Tab 停点内部漫游）、`Enter`/`Space`/`F2`（激活与进入编辑态）及 `Shift+F10`（上下文菜单）。
4. **失焦回退与浮层陷阱必须声明式且自动化**：节点隐藏、禁用或卸载时，不能把焦点丢到空洞（`None`）导致键盘“失明”，应仿照 Flutter `UnfocusDisposition::previouslyFocusedChild -> enclosingScope` 与 WinUI 3 同步可取消的 `LosingFocus`/`GettingFocus` 机制，沿作用域历史栈自动回退；模态/轻关闭浮层（`ContentDialog`/`Popup`/`ModalRoute`/`PopupWindow`）入栈时自动压入独立 `FocusScope`（`Cycle`/`closedLoop` 陷阱），关闭时自动恢复到触发前焦点。
5. **多窗口焦点严格按窗口根隔离，焦点环按输入来源区分显示**：WinUI 3 以 `XamlRoot`（而非全局单例）隔离多窗口焦点，GPUI 由每个 `Window` 独立持有焦点状态；视觉焦点环应按 WinUI 3 `FocusState`（`Keyboard` / `Pointer` / `Programmatic`）或 Flutter `FocusHighlightMode`（`traditional` vs `touch`）区分，键盘导航必显、鼠标点击非文本控件默认隐藏、`Programmatic` 沿用上一态。

---

## 2. 现代桌面框架焦点架构横向对比矩阵

| 维度 | WinUI 3 / Windows App SDK | Flutter Desktop | Slint | Zed GPUI |
| :--- | :--- | :--- | :--- | :--- |
| **核心焦点原语** | `Control`（`IsTabStop`/`TabIndex`）+ `FocusManager` + `UIElement.TabFocusNavigation` | 稀疏树 `FocusNode` / `FocusScopeNode` + `FocusManager` 单例 | `FocusScope` 元素 + `forward-focus` 属性 | 持久化 `FocusHandle`（`FocusId`）+ 帧内 `DispatchTree` + `KeyContext` |
| **作用域与 Tab 策略** | `KeyboardNavigationMode`: `Local` / `Cycle` / `Once`；`XYFocusKeyboardNavigation` 支持 2D 空间导航 | `FocusScope` + `FocusTraversalGroup` + `FocusTraversalPolicy`（`ReadingOrder` / `Ordered` / `WidgetOrder`） | `FocusScope` 嵌套树，`focus-on-tab-navigation` / `focus-on-click` 控制参与度 | `div().track_focus(&handle).tab_index(i).tab_stop(bool).tab_group()` + `Window::focus_next/prev` |
| **重建下焦点稳定性** | 保留模式视觉树（Retained Visual Tree），节点对象持久化 | `FocusNode` 由 `State` 持有，`build` 时通过 `FocusAttachment.reparent` 挂回新树 | 声明式编译生成的持久化组件实例树，`forward-focus` 静态转发 | 混合模式：视图 `Entity` 持有持久化 `FocusHandle`，每帧重建临时 `Element` 时重新绑定 |
| **事件分发路径** | 路由事件冒泡（`KeyDown`），`GettingFocus`/`LosingFocus` 同步冒泡可取消/重定向 | `EarlyKeyEventHandler` -> `primaryFocus` 沿焦点链向上冒泡 -> `LateKeyEventHandler` | 自顶向下 `capture-key-pressed` 捕获 -> 焦点元素 `key-pressed` -> 向上冒泡至父 `FocusScope` | 沿焦点路径收集 `KeyContext` 栈 -> 匹配 `KeyBinding` 转为 `Action` -> `dispatch_action` 冒泡 |
| **文本编辑 / IME 隔离** | `TextBox`/`RichEditBox` 聚焦后接管键盘输入；程序化聚焦不弹出触摸键盘 | `EditableTextState` 聚焦时建立 `TextInputConnection`；`Focus.onKeyEvent` 早于文本输入 | 独立 `TextInput` 元素，`TextInputInterface.text-input-focused` 暴露文本输入态 | 仅在 `paint` 阶段调用 `Window::handle_input(&handle, ElementInputHandler)` 注册当帧 IME 处理器 |
| **失焦回退机制** | 禁用/移除时系统移焦；`LosingFocus`/`GettingFocus` 支持同步 `TryCancel`/`TryRedirect` | `canRequestFocus = false` 或 `dispose` 自动触发 `unfocus(previouslyFocusedChild)` 回退历史栈或父 Scope | `clear-focus()` 显式清空（后续按键丢弃直至重焦）；`enabled: false` 拒绝聚焦 | 焦点句柄未在本帧 `track_focus` 或被 drop 时，`DispatchTree` 中无活跃路径 |
| **模态 / 浮层陷阱** | `ContentDialog`（单窗单模态）与 `Popup(IsLightDismissEnabled=true)` 自建焦点域并自动恢复 | `ModalRoute` + `ModalBarrier` + `FocusScope(traversalEdgeBehavior: closedLoop)` | `PopupWindow`（`PopupClosePolicy`: `close-on-click` / `close-on-click-outside` / `no-auto-close`）+ `forward-focus` | 浮层视图创建独立 `FocusHandle` 并在关闭时由业务/组件显式恢复原 `FocusHandle` |
| **多窗口隔离与焦点环** | 按 `XamlRoot` 隔离；`FocusState`（`Keyboard`/`Pointer`/`Programmatic`）驱动视觉状态 | 单 `FocusManager` 管理多 `FocusScope`；`FocusHighlightMode` + `FocusHighlightStrategy` | 按 `Window` 隔离；`FocusReason` 枚举区分焦点变更原因 | 每个 `Window` 独立维护焦点与 `DispatchTree`；样式侧通过焦点状态决定视觉高亮 |

---

## 3. 作用域与层级模型及重建下的焦点稳定性

### 3.1 WinUI 3：容器级导航模式 + 同步可拦截焦点事件
- **作用域与遍历策略**：WinUI 3 通过 `UIElement.TabFocusNavigation` 控制容器的 Tab 遍历行为，对应 `KeyboardNavigationMode` 枚举的三个值：`Local`（默认，子树的 `TabIndex` 仅在容器内生效，到达边界后继续向外）、`Cycle`（到达首尾时在容器内循环，常用于菜单或模态框）、`Once`（整个容器及其子元素仅作为一个 Tab 停点，进入后由容器内方向键漫游，切回时默认落到上次聚焦或选中子项）[[1]](https://learn.microsoft.com/en-us/uwp/api/windows.ui.xaml.input.keyboardnavigationmode?view=winrt-28000)[[2]](https://learn.microsoft.com/en-us/windows/apps/develop/input/focus-navigation)。
- **2D 空间导航（XYFocus）**：除线性 Tab 外，WinUI 3 内置 `XYFocusKeyboardNavigation`（`Auto` / `Enabled` / `Disabled`）与 `FocusManager.FindNextElement(direction, FindNextElementOptions)`，允许通过 `SearchRoot`、`HintRect`、`ExclusionRect` 与 `XYFocusNavigationStrategyOverride`（如 `Projection`）实现自定义控件组的二维方向导航[[3]](https://learn.microsoft.com/en-us/windows/apps/develop/input/focus-navigation-programmatic)。
- **四阶段焦点生命周期**：每次焦点变更按严格顺序触发 `LosingFocus`（同步、可 `TryCancel()` 或重定向）-> `GettingFocus`（同步、可 `TryRedirect(newTarget)`，例如 `ListView` 外部切入时重定向到 `SelectedItem`）-> `LostFocus`（异步）-> `GotFocus`（异步）[[3]](https://learn.microsoft.com/en-us/windows/apps/develop/input/focus-navigation-programmatic)。

### 3.2 Flutter Desktop：稀疏持久化焦点树 + 策略模式遍历
- **声明式重建保活**：Flutter 的 `Widget` 树每帧可重建，但 `FocusNode` / `FocusScopeNode` 是长生命周期对象（由 `StatefulWidget` 的 `State` 持有并负责 `dispose`），构成独立于 Widget 树的**稀疏焦点树**。每次 `build` 时通过 `FocusAttachment.reparent()` 更新其对应的 `BuildContext`（用于读取 `RenderObject` 几何矩形），从而在任意重建下保持 `primaryFocus` 不丢失[[4]](https://docs.flutter.dev/ui/interactivity/focus)[[5]](https://api.flutter.dev/flutter/widgets/FocusScopeNode-class.html)。
- **`last_focused` 记忆栈**：每个 `FocusScopeNode` 内部维护该作用域内最近聚焦子节点的历史列表（`focusedChild`）。当聚焦一个 `FocusScopeNode` 时，框架按“最近聚焦子节点 -> 声明 `autofocus` 的子节点 -> 作用域自身”的优先级恢复焦点；且因为焦点变更可能触发祖先节点重建，所有 `requestFocus` 统一推迟到当前 build 阶段结束后的下一帧生效[[4]](https://docs.flutter.dev/ui/interactivity/focus)[[5]](https://api.flutter.dev/flutter/widgets/FocusScopeNode-class.html)。
- **可插拔遍历策略**：`FocusTraversalGroup` 将子树打包为独立遍历组并绑定 `FocusTraversalPolicy`（默认 `ReadingOrderTraversalPolicy` 按屏幕几何阅读序，也支持 `OrderedTraversalPolicy` + `NumericFocusOrder`/`LexicalFocusOrder` 及 `WidgetOrderTraversalPolicy`）[[6]](https://api.flutter.dev/flutter/widgets/FocusTraversalPolicy-class.html)。

### 3.3 Slint：静态声明式 `FocusScope` 与 `forward-focus`
- **焦点转发与嵌套**：Slint 的组件树由编译器静态实例化，`FocusScope` 同时承担焦点节点与键盘作用域双重角色。复合组件通过 `forward-focus: child_id;` 将外部对其调用的 `focus()` 或 `Window`/`PopupWindow` 的初始焦点转发到内部真实目标[[7]](https://docs.slint.dev/latest/docs/slint/guide/development/focus/)。
- **双阶段按键路由**：按键事件先自顶向下从 `Window` 经祖先 `FocusScope` 依次调用 `capture-key-pressed`（返回 `accept` 则截断），未截获时再送达拥有 `has-focus` 的目标元素执行 `key-pressed`，若返回 `reject` 则沿父链向上冒泡（即便父 `FocusScope` 的 `enabled: false`，仍会收到子级拒绝冒泡上来的事件）[[8]](https://docs.slint.dev/latest/docs/slint/reference/keyboard-input/focusscope/)。

### 3.4 Zed GPUI：持久化 `FocusHandle` + 帧内 `DispatchTree`
- **即留混合模式下的稳定句柄**：GPUI 每帧都会重建临时 `Element` 树并丢弃，但持久化视图状态（`Entity<T>`）在初始化时通过 `cx.focus_handle()` 创建并持有 `FocusHandle`（内部包含唯一 `FocusId`，且可直接用作 `ElementId::FocusHandle(FocusId)`）[[9]](https://docs.rs/gpui-ce/latest/gpui/enum.ElementId.html)。每帧 `render()` 中通过 `div().track_focus(&self.focus_handle)` 将持久句柄重新挂接到临时元素上，并可声明 `.tab_index(i)`、`.tab_stop(bool)` 与 `.tab_group()` 构建 Tab 顺序与分组[[10]](https://docs.rs/gpui/latest/src/gpui/elements/div.rs.html)。
- **上下文驱动的动作分发**：GPUI 在布局/绘制阶段重建当帧 `DispatchTree`，沿焦点链收集各层 `.key_context("...")` 形成上下文栈，键盘输入先经 `KeyBinding` 表按上下文栈匹配为强类型 `Action`，再沿焦点树执行 `dispatch_action` 冒泡，彻底解耦“按键绑定”与“控件逻辑”[[11]](https://docs.rs/gpui/latest/gpui/struct.KeyContext.html)[[12]](https://docs.rs/gpui-ce/latest/gpui/trait.Action.html)。

---

## 4. 容器聚焦 vs 文本编辑 / IME 激活态

在桌面应用中，一个高频缺陷是“选中了列表项/表格单元格/工具栏容器，却因为底层误激活了文本输入或 IME，导致单键快捷键、方向键或空格键被输入法吃掉”。四大框架均在架构层区分了**普通键盘焦点**与**文本输入/IME 激活态**：

1. **Zed GPUI（帧级显式注册 IME 处理器）**：拥有 `FocusHandle` 焦点并不自动启用 IME。只有当可编辑元素在 `paint` 阶段显式调用 `Window::handle_input(&self.focus_handle, ElementInputHandler::new(bounds, entity))`（其中视图实现 `EntityInputHandler`，处理选区、UTF-16/UTF-8 偏移与 `marked_text` 预编辑串）时，平台窗口才会在**当帧**将文本输入与 IME 组合路由给该处理器；一旦退出编辑态或不再调用 `handle_input`，下一帧 IME 自动失活[[13]](https://docs.rs/gpui-pre-ext/latest/gpui/struct.Window.html)[[14]](https://github.com/zed-industries/zed/blob/main/crates/gpui/examples/input.rs)。
2. **Flutter Desktop（`FocusNode` 与 `TextInputConnection` 解耦）**：普通 `Focus` 节点仅接收 `KeyEvent`；只有 `EditableTextState` 在获得主焦点且非只读时才通过 `TextInput.attach()` 打开 `TextInputConnection` 与平台 IME 通信[[15]](https://api.flutter.dev/flutter/widgets/EditableTextState/didUpdateWidget.html)。同时 Flutter 明确规定 **Focus 键事件处理早于文本输入事件**，因此外层 `Shortcuts` 可以在不破坏文本编辑的前提下精准拦截全局或区域快捷键（如 `Esc`、`Ctrl+S`），而未消费的字符键才进入文本流[[4]](https://docs.flutter.dev/ui/interactivity/focus)。
3. **WinUI 3（控件角色分级 + 聚焦模式感知）**：WinUI 3 规范明确区分“文本输入控件（`TextBox`/`RichEditBox`）”与“非编辑控件”：只有文本输入控件获得焦点时，所有键入与方向键才优先服务于文本编辑与光标移动（例如 `AutoSuggestBox` 下拉打开时 `Space` 仍属于文本输入而非选中命令）；并且当程序化将焦点移向非文本控件时，系统自动收起触摸键盘；若焦点在表单内普通控件（CheckBox、ComboBox、List 等）间切换时则按需管理软键盘显隐[[16]](https://learn.microsoft.com/en-us/windows/apps/develop/input/keyboard-interactions)。
4. **Slint（元素类型分离 + 全局状态信号）**：Slint 将通用键盘接收器 `FocusScope` 与文本输入元素 `TextInput` 彻底分离。只有当 `TextInput` 持有 `has-focus` 时，平台层才会激活 IME（参考 `InputMethodHints`），并同步将 `TextInputInterface.text-input-focused` 置为 `true`；普通 `FocusScope` 聚焦时不会触发 IME 组合，确保浏览区快捷键与方向键完全不受输入法干扰[[17]](https://docs.slint.dev/latest/docs/slint/reference/keyboard-input/textinput/)[[18]](https://docs.slint.dev/latest/docs/slint/reference/keyboard-input/textinputinterface/)。

**对 `unbound-ui` 的直接启示**：焦点系统应显式维护两级状态（或在 `FocusTarget` 上区分能力位）：
- **`ContainerFocused`（导航/选中态）**：接收焦点导航、复合控件方向键漫游、单键/组合快捷键，**不激活**平台 IMM32/IME 组合上下文。
- **`TextEditingActive`（编辑/IME 态）**：仅当真正的 `TextInput`/`TextEdit` 获得焦点，或复合控件（单元格/树节点/可编辑标题）经 `F2`/`Enter`/双击显式切入编辑子控件时才激活 IME；在 IME 正在组合（`preedit` 非空）期间，由输入法优先消费 `Esc`/`Enter`/方向键，`Esc` 第一次取消组合串、第二次才退出编辑态回到容器焦点（与 `unbound-ui` 既有的 `docs/research/windows-ime-inline-preedit.md` 契约完全一致）。

---

## 5. 标准焦点与区域导航键位全集及职责边界

除最基础的 `Tab` / `Shift+Tab` 与 `F6` / `Shift+F6` 之外，Windows / WinUI 3 官方键盘交互规范、Windows 传统桌面指南与 WAI-ARIA APG 共同定义了一套完整的桌面键盘导航键位体系。为了避免“焦点引擎管太多导致控件难定制”或“控件各自为政导致键位冲突”，应严格划分为 **L1 框架焦点引擎原生托管**、**L2 复合控件内部漫游与激活**、**L3 应用级命令快捷键** 三层。

### 5.1 三层职责边界全景表

| 层级 | 键位 | 标准语义与典型场景 | 职责归属与冲突边界 | 一手规范来源 |
| :--- | :--- | :--- | :--- | :--- |
| **L1 框架焦点引擎** | `Tab` / `Shift+Tab` | 在当前 `FocusScope` 内按顺序前/后移动到下一个 Tab 停点（跨组件/跨控件组） | **引擎原生托管**；复合控件应采用单 Tab 停点（`Once` / roving tabindex），避免 100 个列表项产生 100 次 Tab；仅当焦点在允许输入制表符的多行编辑器内时可被控件显式消费 | WinUI 3 [[16]](https://learn.microsoft.com/en-us/windows/apps/develop/input/keyboard-interactions), APG [[19]](https://www.w3.org/WAI/ARIA/apg/practices/keyboard-interface/) |
| **L1 框架焦点引擎** | `F6` / `Shift+F6` | 在窗口内主区域/地标窗格（Pane / Landmark，如顶栏、侧边栏、主内容区、状态栏）之间正/反向循环切换，并记忆各窗格上次聚焦项 | **引擎提供 Landmark/Pane 作用域注册与默认路由**（WinUI 3 要求应用显式监听 F6，但现代框架级支持可统一各窗格记忆与无障碍名称播报） | WinUI 3 [[16]](https://learn.microsoft.com/en-us/windows/apps/develop/input/keyboard-interactions)[[20]](https://learn.microsoft.com/en-us/windows/apps/design/accessibility/keyboard-accessibility) |
| **L1 框架焦点引擎** | `Ctrl+F6` / `Ctrl+Shift+F6` | 在同一应用内关联窗口、MDI 子文档窗格或同级子视图流之间循环切换 | **引擎多窗格/子文档级作用域支持**（当无多子文档时可不拦截，交由应用定义） | Windows Keyboard UI Guidelines [[21]](https://learn.microsoft.com/en-us/previous-versions/windows/desktop/dnacc/guidelines-for-keyboard-user-interface-design), Microsoft Learn [[22]](https://learn.microsoft.com/en-us/power-apps/user/keyboard-shortcuts) |
| **L1 框架焦点引擎** | `Esc` | 逐层取消/退出的“安全逃生舱”：1) IME 组合中先取消 preedit；2) 单元格/内联编辑态取消编辑并退回容器焦点；3) 关闭当前轻关闭浮层/菜单/模态框并恢复焦点至触发元素；**不关闭主窗口或执行页面后退** | **引擎托管浮层/模态栈关闭与焦点恢复**；控件优先处理内部取消（如 ComboBox 恢复旧值、取消编辑），未消费时冒泡给焦点引擎关闭顶层浮层 | WinUI 3 [[16]](https://learn.microsoft.com/en-us/windows/apps/develop/input/keyboard-interactions)[[23]](https://learn.microsoft.com/en-us/windows/apps/develop/ui/controls/dialogs-and-flyouts/popup), APG [[24]](https://www.w3.org/WAI/ARIA/apg/patterns/dialog-modal/) |
| **L1 框架焦点引擎** | `Alt`（单击）/ `Alt+<字母>` / `F10` | `Alt` 或 `F10` 激活菜单栏或进入访问键（Access Keys / KeyTips）显示模式；`Alt+<字母>` 将焦点跳至当前窗口带助记符的目标控件或触发菜单项；再按 `Alt`/`Esc` 退出 | **引擎托管访问键作用域（`IsAccessKeyScope` / `AccessKeyManager` 风格）与 KeyTips 状态机**，仅作用于当前活动窗口且需支持本地化 | WinUI 3 [[16]](https://learn.microsoft.com/en-us/windows/apps/develop/input/keyboard-interactions)[[25]](https://learn.microsoft.com/zh-cn/uwp/api/windows.ui.xaml.input.accesskeymanager?view=winrt-28000), Windows Guidelines [[21]](https://learn.microsoft.com/en-us/previous-versions/windows/desktop/dnacc/guidelines-for-keyboard-user-interface-design) |
| **L1 框架焦点引擎（可选）** | 2D 空间方向键（`XYFocus`） | 在显式标记为方向导航区域的控件组（如工具栏按钮组、对话框按钮行、瓷砖网格）内按几何位置移动焦点 | **引擎提供可开启的几何邻近搜索算法**（默认 `Disabled`/`Auto`，不越界跳出普通控件） | WinUI 3 [[2]](https://learn.microsoft.com/en-us/windows/apps/develop/input/focus-navigation)[[3]](https://learn.microsoft.com/en-us/windows/apps/develop/input/focus-navigation-programmatic) |
| **L2 复合控件内部** | `Ctrl+Tab` / `Ctrl+Shift+Tab` | 1) 在 `TabView`/选项卡容器中切换下一个/上一个标签页；2) 在内部消费 `Tab` 键的控件（如多行代码编辑器、DataGrid）中作为**跳出控件、移至下一个 Tab 停点**的标准逃生键 | **容器控件（TabView）与捕获 Tab 的编辑控件协同处理**；焦点引擎需提供 `focus_next_outside_scope` 能力供控件调用 | WinUI 3 [[16]](https://learn.microsoft.com/en-us/windows/apps/develop/input/keyboard-interactions), Windows DataGrid [[26]](https://learn.microsoft.com/en-us/dotnet/desktop/winforms/controls/keyboard-shortcuts-for-the-windows-forms-datagrid-control) |
| **L2 复合控件内部** | 方向键（`↑`/`↓`/`←`/`→`） | 复合控件内部漫游：ListView/Menu（`↑`/`↓`，弹出菜单首尾循环）；单行 Toolbar/TabList/Slider（`←`/`→`）；TreeView（`→` 展开/进子级，`←` 折叠/回父级）；Grid（四向，可按行主序/列主序折行）；TextBox（移动插入符） | **控件内部处理**（遵循单 Tab 停点 + roving tabindex 或 active-descendant 模式，不自动移出控件） | WinUI 3 [[16]](https://learn.microsoft.com/en-us/windows/apps/develop/input/keyboard-interactions), APG [[19]](https://www.w3.org/WAI/ARIA/apg/practices/keyboard-interface/) |
| **L2 复合控件内部** | `Home` / `End`（及 `Ctrl+Home`/`Ctrl+End`） | 列表/网格/菜单/单选组内跳至首项/末项并滚入视口；ScrollView 内滚至顶部/底部（不改焦点）；文本框内跳至行首/行尾（`Ctrl+Home/End` 跳至文档首/尾） | **控件内部处理**；框架可提供 `find_first_focusable`/`find_last_focusable` 辅助 API | WinUI 3 [[16]](https://learn.microsoft.com/en-us/windows/apps/develop/input/keyboard-interactions)[[3]](https://learn.microsoft.com/en-us/windows/apps/develop/input/focus-navigation-programmatic) |
| **L2 复合控件内部** | `PageUp` / `PageDown` | 列表/网格/表格/滚动视图按一个视口高度翻页并移动焦点到新视口顶部/底部项 | **控件内部处理** | WinUI 3 [[16]](https://learn.microsoft.com/en-us/windows/apps/develop/input/keyboard-interactions) |
| **L2 复合控件内部** | `Enter` / `Space` / `F2` | `Space`：非文本态触发当前焦点控件主动作（勾选 CheckBox、点击 Button、选中列表项）；`Enter`：激活命令按钮/对话框 `DefaultButton`、打开或提交 Picker/ComboBox、打开列表项关联动作或提交单元格编辑；`F2`：在表格单元格、树节点、文件列表项中**显式进入内联编辑/重命名态** | **控件内部处理**；对话框的 `DefaultButton` 对 `Enter` 的响应仅在当前焦点控件未消费 `Enter` 时生效 | WinUI 3 [[16]](https://learn.microsoft.com/en-us/windows/apps/develop/input/keyboard-interactions)[[27]](https://learn.microsoft.com/en-us/windows/apps/develop/ui/controls/dialogs-and-flyouts/dialogs), DataGrid [[26]](https://learn.microsoft.com/en-us/dotnet/desktop/winforms/controls/keyboard-shortcuts-for-the-windows-forms-datagrid-control) |
| **L2 复合控件内部** | `Shift+方向键`、`Ctrl+方向键` + `Ctrl+Space` / `Shift+Space` | 多选列表/表格中的锚点连续扩展选区（`Shift+方向键`）与分离焦点/选区的非连续多选（`Ctrl+方向键` 仅移焦点，`Ctrl+Space` 切换焦点项选中态） | **多选复合控件内部处理**，严格区分“焦点（唯一）”与“选区（可多项且失焦后保留）” | Windows Guidelines [[21]](https://learn.microsoft.com/en-us/previous-versions/windows/desktop/dnacc/guidelines-for-keyboard-user-interface-design), APG [[19]](https://www.w3.org/WAI/ARIA/apg/practices/keyboard-interface/) |
| **L2 复合控件内部** | `Alt+↓` / `Alt+↑` / `F4` | 展开或收起 ComboBox / DatePicker / 下拉选择器弹出列表 | **选择器控件内部处理** | Microsoft Learn [[22]](https://learn.microsoft.com/en-us/power-apps/user/keyboard-shortcuts) |
| **L2 复合控件内部** | `Shift+F10` / `ContextMenu` 键 | 在当前键盘焦点元素位置打开上下文菜单（等价于鼠标右键） | **焦点引擎可提供统一上下文菜单事件，由目标控件响应** | Windows Guidelines [[21]](https://learn.microsoft.com/en-us/previous-versions/windows/desktop/dnacc/guidelines-for-keyboard-user-interface-design), APG [[19]](https://www.w3.org/WAI/ARIA/apg/practices/keyboard-interface/) |
| **L3 应用命令快捷键** | `Ctrl+W` / `Ctrl+F4`、`Ctrl+S/F/N/P/Z/Y/A/C/X/V`、`Ctrl++`/`Ctrl+-`、`Alt+←`/`Alt+→`、`Alt+F4` | 关闭当前标签页/子文档、保存/查找/新建/撤销/剪贴板、缩放、页面历史前后导航、关闭顶层窗口 | **应用层 Keymap / `KeyboardAccelerator` 注册**；按焦点链上下文优先级匹配，不得替代基本键盘导航可达性 | WinUI 3 [[16]](https://learn.microsoft.com/en-us/windows/apps/develop/input/keyboard-interactions), APG [[19]](https://www.w3.org/WAI/ARIA/apg/practices/keyboard-interface/) |

### 5.2 必须避让的系统与辅助技术保留键位
WAI-ARIA APG 明确指出，框架与应用快捷键必须避免劫持以下键位组合，否则会导致系统功能或屏幕阅读器（Narrator/NVDA）瘫痪[[19]](https://www.w3.org/WAI/ARIA/apg/practices/keyboard-interface/)：
- **辅助技术保留修饰键**：`Caps Lock + 任意键`、`Insert + 任意键`、`Scroll Lock + 任意键`（以及 macOS 下的 `Control + Option + 任意键`）。
- **操作系统级保留键**：`Win/Meta + 单键`、`Alt + 功能键`（如 `Alt+F4` 关闭窗口）、以及随意覆盖带修饰键的 `Tab`/`Enter`/`Space`/`Esc` 系统语义。

---

## 6. 失焦回退、模态焦点陷阱、多窗口隔离与焦点环可见性

### 6.1 节点隐藏 / 禁用 / 卸载时的自动回退策略
- **问题本质**：WAI-ARIA APG 强调“焦点持久性（Persistence of focus）”——当聚焦元素因删除列表项、禁用按钮或隐藏面板而失效时，若焦点直接清空回退到空白根窗口，键盘与屏幕阅读器用户会瞬间迷失位置[[19]](https://www.w3.org/WAI/ARIA/apg/practices/keyboard-interface/)。
- **Flutter 的两级 `UnfocusDisposition` 模型**：`FocusNode.canRequestFocus` 设为 `false` 时，Flutter 源码会自动调用 `unfocus(disposition: UnfocusDisposition.previouslyFocusedChild)`[[28]](https://api.flutter.dev/flutter/widgets/FocusNode/canRequestFocus.html)。其回退链非常清晰：
  1. 若采用 `previouslyFocusedChild`：从父 `FocusScopeNode` 的历史栈中移除当前节点，并把焦点交还给栈顶上一个仍然可聚焦的历史节点（若是子 Scope 则递归向下找叶节点）；若历史栈空，则回退到该 `FocusScopeNode` 本身（保留 Tab 遍历起点上下文）[[29]](https://api.flutter.dev/flutter/widgets/FocusNode/unfocus.html)。
  2. 若采用 `scope`（默认显式 `unfocus()`）：清空当前 Scope 历史，将焦点回退到最近的可用祖先 `FocusScopeNode`[[29]](https://api.flutter.dev/flutter/widgets/FocusNode/unfocus.html)。
- **WinUI 3 的禁用与重定向机制**：`IsEnabled = false` 会自动将控件移出 Tab 顺序（除非 `AllowFocusWhenDisabled = true`，常用于工具栏/菜单中需要被屏幕阅读器发现的禁用项，与 APG `aria-disabled="true"` 理念一致）[[20]](https://learn.microsoft.com/en-us/windows/apps/design/accessibility/keyboard-accessibility)[[19]](https://www.w3.org/WAI/ARIA/apg/practices/keyboard-interface/)。自定义容器可通过同步 `LosingFocus`/`GettingFocus` 在删除某项时将焦点无缝重定向到下一项或上一项[[3]](https://learn.microsoft.com/en-us/windows/apps/develop/input/focus-navigation-programmatic)。

### 6.2 模态与轻关闭（Light Dismiss）浮层的焦点陷阱与恢复栈
- **模态对话框（Modal Dialog）**：
  - WAI-ARIA APG 规范要求：打开模态框时，背景内容变为惰性（inert），焦点立即移入框内首个合适可聚焦元素（避免落到破坏性按钮上，也不应聚焦整个大容器自身）；`Tab`/`Shift+Tab` 在框内形成闭环（trap），`Esc` 关闭对话框并**必将焦点恢复到打开它的触发控件**[[24]](https://www.w3.org/WAI/ARIA/apg/patterns/dialog-modal/)。
  - WinUI 3 `ContentDialog` 限制每窗口同时最多打开一个实例，必须显式绑定 `XamlRoot`，打开时自动聚焦内容首个可聚焦项或 `DefaultButton`[[27]](https://learn.microsoft.com/en-us/windows/apps/develop/ui/controls/dialogs-and-flyouts/dialogs)。
  - Flutter 通过 `ModalRoute` + `ModalBarrier` 配合 `FocusScope(traversalEdgeBehavior: TraversalEdgeBehavior.closedLoop)` 实现路由级焦点陷阱，路由 `pop` 后自动回到下层路由的 `FocusScope` 并由其 `focusedChild` 恢复原焦点[[30]](https://api.flutter.dev/flutter/widgets/ModalRoute-class.html)[[31]](https://api.flutter.dev/flutter/widgets/TraversalEdgeBehavior.html)。
- **轻关闭浮层（Light-Dismiss Popup / Flyout / Menu）**：
  - WinUI 3 `Popup` 开启 `IsLightDismissEnabled = true` 时（及所有 `Flyout`/`MenuFlyout`），打开自动移入焦点，点击外部（该点击手势被吸收不穿透到底层控件）或按 `Esc` 自动关闭并恢复原焦点；若未开启 `IsLightDismissEnabled`，则不自动抢夺焦点（适用于非模态浮窗/工具条）[[23]](https://learn.microsoft.com/en-us/windows/apps/develop/ui/controls/dialogs-and-flyouts/popup)[[32]](https://learn.microsoft.com/en-us/windows/apps/develop/ui/controls/dialogs-and-flyouts/flyouts)。
  - Slint `PopupWindow` 提供三档 `PopupClosePolicy`：`close-on-click`（默认，任意点击或 `Esc` 关闭）、`close-on-click-outside`（外部点击或 `Esc` 关闭）、`no-auto-close`（仅程序化 `close()` 关闭），并通过 `forward-focus` 指定打开时的初始焦点元素[[33]](https://docs.slint.dev/latest/docs/slint/reference/window/popupwindow/)[[7]](https://docs.slint.dev/latest/docs/slint/guide/development/focus/)。

### 6.3 多窗口焦点隔离
- **WinUI 3**：放弃 UWP 单窗口 `CoreWindow`/`FocusManager.GetFocusedElement()`，强制以 `XamlRoot` 为窗口/岛屿边界（`FocusManager.GetFocusedElement(xamlRoot)`），每个顶层 `Window` 拥有独立的视觉树、焦点状态与模态栈（`ContentDialog` 和 `Popup` 都必须指定目标 `XamlRoot`）[[34]](https://learn.microsoft.com/en-us/uwp/api/windows.ui.xaml.input.focusmanager.getfocusedelement?view=winrt-28000)[[35]](https://learn.microsoft.com/en-us/windows/apps/develop/ui/windowing-overview)。
- **Zed GPUI & Slint**：GPUI 的每个 `Window` 实例独立持有自己的焦点状态、输入处理器与 `DispatchTree`；Slint 的每个 `Window` 独立维护其当前焦点项。
- **独立浮动工具窗 vs 主窗**：系统级操作系统焦点同时只属于一个活动 OS 窗口，但框架侧应允许**每个窗口各自保留其逻辑焦点（`last_focused`）**，当 OS 窗口重新激活（`WM_SETFOCUS` / `WindowActivated`）时恢复该窗口先前的逻辑焦点，而不是重置到窗口首元素。

### 6.4 焦点环可见性（Keyboard vs Pointer vs Programmatic）
- **WinUI 3 `FocusState` 四态语义**：`Unfocused`、`Pointer`、`Keyboard`、`Programmatic`[[36]](https://learn.microsoft.com/en-us/uwp/api/windows.ui.xaml.controls.control.focus?view=winrt-28000)。标准控件模板中仅 `Keyboard` 聚焦（以及游戏手柄/遥控器）默认显示高可见度焦点环，`Pointer` 点击按钮等非文本控件不显示焦点环（避免视觉噪点），`Programmatic` 则沿用移焦前的焦点环显隐状态（之前可见则继续可见，之前不可见则保持隐藏）[[16]](https://learn.microsoft.com/en-us/windows/apps/develop/input/keyboard-interactions)[[37]](https://learn.microsoft.com/en-us/windows/uwp/ui-input/gamepad-and-remote-interactions)。
- **Flutter `FocusHighlightMode` / `FocusHighlightStrategy`**：`FocusManager` 根据最近一次输入事件自动在 `touch`（隐藏焦点高亮）与 `traditional`（键鼠模式显示高亮）间切换，并允许应用通过 `highlightStrategy` 强制锁定[[38]](https://api.flutter.dev/flutter/widgets/FocusManager-class.html)[[39]](https://api.flutter.dev/flutter/widgets/FocusHighlightStrategy.html)。
- **Slint `FocusReason`**：通过 `focus-gained(reason: FocusReason)` / `focus-lost(reason: FocusReason)` 将聚焦来源传递给组件，由样式按需渲染焦点环[[8]](https://docs.slint.dev/latest/docs/slint/reference/keyboard-input/focusscope/)。

---

## 7. 对 `unbound-ui` 下游架构设计（`#1120`/`#1122`/`#1123`）的直接输入

1. **按 `Window` 隔离焦点引擎实例**：每个顶层窗口维护独立的 `FocusTree` / 焦点状态机与浮层恢复栈，窗口失活时挂起 OS 焦点与 IME 组合、但保留窗口内逻辑 `last_focused`。
2. **持久化 `FocusId` + 嵌套 `FocusScope` 模型**：`FocusScope` 支持 `Local` / `Cycle` / `Once` 三种 Tab 策略及 `last_focused` 历史栈；节点隐藏/禁用/卸载时按 `previouslyFocusedChild -> enclosingScope -> firstFocusable` 自动回退。
3. **显式分离“容器聚焦”与“文本编辑/IME 激活态”**：仅当实际文本编辑节点持有焦点并进入编辑态时才向平台激活 IME；复合控件浏览态禁止拉起 IME。
4. **原生支持完整桌面导航键位分层**：引擎层统一托管 `Tab`/`Shift+Tab`、`F6`/`Shift+F6`（Landmark/Pane 作用域）、`Ctrl+F6`、`Esc`（编辑态 -> 轻关闭浮层 -> 模态框逐层退出）、`Alt`/`F10` 访问键模式与上下文菜单触发（`Shift+F10`），并为复合控件提供 `focus_next_outside_scope`（供 `Ctrl+Tab` 逃出）、`find_first/last`（供 `Home`/`End`）与可选 2D 空间搜索原语。
5. **浮层栈统一托管 Trap & Restore**：模态与轻关闭浮层入栈时自动记录 `return_focus_id` 并压入 `Cycle` 焦点域；关闭时弹出并恢复原焦点（若原目标已卸载，走同一套作用域回退链）。
6. **引入 `FocusOrigin`（`Keyboard` / `Pointer` / `Programmatic`）**：贯穿焦点事件与绘制层，默认仅 `Keyboard`（及继承自 `Keyboard` 的 `Programmatic`）渲染焦点环，`Pointer` 点击非文本控件不弹焦点环。

---

## 8. 一手参考来源

- [1] Microsoft Learn, *KeyboardNavigationMode Enum (Windows.UI.Xaml.Input)*: https://learn.microsoft.com/en-us/uwp/api/windows.ui.xaml.input.keyboardnavigationmode?view=winrt-28000
- [2] Microsoft Learn, *Focus navigation without a mouse (WinUI 3)*: https://learn.microsoft.com/en-us/windows/apps/develop/input/focus-navigation
- [3] Microsoft Learn, *Programmatic focus navigation with keyboard, gamepad, and accessibility tools*: https://learn.microsoft.com/en-us/windows/apps/develop/input/focus-navigation-programmatic
- [4] Flutter Docs, *Understanding Flutter's keyboard focus system*: https://docs.flutter.dev/ui/interactivity/focus
- [5] Flutter API, *FocusScopeNode class*: https://api.flutter.dev/flutter/widgets/FocusScopeNode-class.html
- [6] Flutter API, *FocusTraversalPolicy class*: https://api.flutter.dev/flutter/widgets/FocusTraversalPolicy-class.html
- [7] Slint Docs, *Focus Handling Guide*: https://docs.slint.dev/latest/docs/slint/guide/development/focus/
- [8] Slint Docs, *FocusScope Reference*: https://docs.slint.dev/latest/docs/slint/reference/keyboard-input/focusscope/
- [9] GPUI Rust Docs, *ElementId enum*: https://docs.rs/gpui-ce/latest/gpui/enum.ElementId.html
- [10] GPUI Source (`docs.rs`), *gpui/src/elements/div.rs* (`track_focus`, `tab_stop`, `tab_index`, `tab_group`): https://docs.rs/gpui/latest/src/gpui/elements/div.rs.html
- [11] GPUI Rust Docs, *KeyContext struct*: https://docs.rs/gpui/latest/gpui/struct.KeyContext.html
- [12] GPUI Rust Docs, *Action trait*: https://docs.rs/gpui-ce/latest/gpui/trait.Action.html
- [13] GPUI Rust Docs, *Window::handle_input / focus_next / focus_prev*: https://docs.rs/gpui-pre-ext/latest/gpui/struct.Window.html
- [14] Zed Source (GitHub), *crates/gpui/examples/input.rs* (`EntityInputHandler` / `ElementInputHandler`): https://github.com/zed-industries/zed/blob/main/crates/gpui/examples/input.rs
- [15] Flutter API, *EditableTextState.didUpdateWidget* (`TextInputConnection`): https://api.flutter.dev/flutter/widgets/EditableTextState/didUpdateWidget.html
- [16] Microsoft Learn, *Keyboard interactions (Windows apps / WinUI 3)*: https://learn.microsoft.com/en-us/windows/apps/develop/input/keyboard-interactions
- [17] Slint Docs, *TextInput Reference*: https://docs.slint.dev/latest/docs/slint/reference/keyboard-input/textinput/
- [18] Slint Docs, *TextInputInterface Reference*: https://docs.slint.dev/latest/docs/slint/reference/keyboard-input/textinputinterface/
- [19] W3C WAI-ARIA APG, *Developing a Keyboard Interface*: https://www.w3.org/WAI/ARIA/apg/practices/keyboard-interface/
- [20] Microsoft Learn, *Keyboard accessibility (Windows apps / WinUI 3)*: https://learn.microsoft.com/en-us/windows/apps/design/accessibility/keyboard-accessibility
- [21] Microsoft Learn, *Guidelines for Keyboard User Interface Design*: https://learn.microsoft.com/en-us/previous-versions/windows/desktop/dnacc/guidelines-for-keyboard-user-interface-design
- [22] Microsoft Learn, *Use keyboard shortcuts in Power Apps* (`Ctrl+F6`, `F2`, `Alt+↓`/`F4` 约定): https://learn.microsoft.com/en-us/power-apps/user/keyboard-shortcuts
- [23] Microsoft Learn, *Popup control (WinUI 3)*: https://learn.microsoft.com/en-us/windows/apps/develop/ui/controls/dialogs-and-flyouts/popup
- [24] W3C WAI-ARIA APG, *Dialog (Modal) Pattern*: https://www.w3.org/WAI/ARIA/apg/patterns/dialog-modal/
- [25] Microsoft Learn, *AccessKeyManager Class*: https://learn.microsoft.com/zh-cn/uwp/api/windows.ui.xaml.input.accesskeymanager?view=winrt-28000
- [26] Microsoft Learn, *Keyboard Shortcuts for the Windows Forms DataGrid Control*: https://learn.microsoft.com/en-us/dotnet/desktop/winforms/controls/keyboard-shortcuts-for-the-windows-forms-datagrid-control
- [27] Microsoft Learn, *Dialog controls (WinUI 3 ContentDialog)*: https://learn.microsoft.com/en-us/windows/apps/develop/ui/controls/dialogs-and-flyouts/dialogs
- [28] Flutter API, *FocusNode.canRequestFocus property*: https://api.flutter.dev/flutter/widgets/FocusNode/canRequestFocus.html
- [29] Flutter API, *FocusNode.unfocus method*: https://api.flutter.dev/flutter/widgets/FocusNode/unfocus.html
- [30] Flutter API, *ModalRoute class*: https://api.flutter.dev/flutter/widgets/ModalRoute-class.html
- [31] Flutter API, *TraversalEdgeBehavior enum*: https://api.flutter.dev/flutter/widgets/TraversalEdgeBehavior.html
- [32] Microsoft Learn, *Flyout controls (WinUI 3)*: https://learn.microsoft.com/en-us/windows/apps/develop/ui/controls/dialogs-and-flyouts/flyouts
- [33] Slint Docs, *PopupWindow Reference*: https://docs.slint.dev/latest/docs/slint/reference/window/popupwindow/
- [34] Microsoft Learn, *FocusManager.GetFocusedElement(XamlRoot)*: https://learn.microsoft.com/en-us/uwp/api/windows.ui.xaml.input.focusmanager.getfocusedelement?view=winrt-28000
- [35] Microsoft Learn, *Windowing overview for WinUI 3 and Windows App SDK*: https://learn.microsoft.com/en-us/windows/apps/develop/ui/windowing-overview
- [36] Microsoft Learn, *Control.Focus(FocusState) Method*: https://learn.microsoft.com/en-us/uwp/api/windows.ui.xaml.controls.control.focus?view=winrt-28000
- [37] Microsoft Learn, *Gamepad and remote control interactions* (`FocusState.Programmatic` 行为): https://learn.microsoft.com/en-us/windows/uwp/ui-input/gamepad-and-remote-interactions
- [38] Flutter API, *FocusManager class*: https://api.flutter.dev/flutter/widgets/FocusManager-class.html
- [39] Flutter API, *FocusHighlightStrategy enum*: https://api.flutter.dev/flutter/widgets/FocusHighlightStrategy.html
