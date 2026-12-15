# ADR-0109：浮层键盘会话、安全默认动作、自动 BringIntoView 与无障碍同源单帧投影

- **状态**：已采纳（2026-12-13）
- **关联议题**：`unbound-ui/unbound-ui#1401`、`#1471`、`#1475`、`#1476`、`#1601`、`#1608`
- **关联 ADR**：[ADR-0057（变换感知裁剪、遮蔽态状态冻结与受控滚动单一真源）](0057-transform-aware-clipping-occlusion-freeze-and-scroll-source-of-truth.md)、[ADR-0060（统一浮层通道与五段式 Z 域分层不变量）](0060-unified-overlay-surface-channel-and-z-band-invariants.md)、[ADR-0087（桌面级焦点树、输入仲裁与浮层焦点陷阱架构）](0087-desktop-focus-and-input-arbitration-architecture.md)、[ADR-0106（统一 Flyout 控件、单帧自适应测量管线、三层正交边界与多浮层亚克力合批）](0106-unified-flyout-adaptive-layout-avoidance-and-backdrop-batching.md)、[ADR-0108（统一键盘语义层核心架构与单向受控意图流）](0108-unified-keyboard-semantics-and-intent-flow.md)（并承接下游 `dunting` ADR-0073 永删确认安全红线）

## 背景

在确立统一键盘语义层核心分发机制（ADR-0108）之后，桌面级键盘与无障碍体验仍存在四类端到端闭环缺口：

1. **浮层键盘会话分散且存在并发改造边界**：右键菜单、下拉选择框与组合框缺少统一的运行时顶层键盘分发槽，子菜单多级展开/收起与首字母定位未接入主循环；同时在途 PR `#1393`（`feat/flyout-unify-1391`）已确立 Flyout 自动入焦策略，必须严守零冲突边界。
2. **高危弹窗安全风险与强模态 `Esc` 穿透**：既有 `AlertDialogState::handle_key` 将 `Enter` 无条件映射为 `Confirmed`，在焦点位于取消按钮或快捷键连发首帧时存在误删风险；布尔型 `escape_dismissible` 在栈顶为禁 `Esc` 强模态时会继续向下扫描并穿透关闭底层浮层，迫使下游应用手写双层拦截胶水。
3. **视口外幽灵焦点**：键盘 `Tab`/漫游移焦、树节点展开或虚拟列表高亮项移动后，目标控件不会自动沿嵌套 `ScrollableArea` 滚入可见安全区，焦点框常被滚动视口裁剪或被吸顶表头遮挡。
4. **视觉焦点与无障碍树撕裂、外部动作回流缺失与缺乏验收红线**：`unbound-a11y` 尚未投影 `ActiveDescendant` 与活动模态背景隔离，且平台宿主尚未将 UIA / AT-SPI 外部无障碍动作路由回 `InputArbiter`，导致屏幕阅读器既可能穿透模态操作背景控件、又无法通过标准 `Invoke` 激活声明式控件；同时缺乏明确的 P1 控件覆盖范围与常驻 CI 无头门禁。

## 决策

与 ADR-0108 配套，确立浮层键盘会话、弹窗安全策略、自动 `BringIntoView`、AccessKit 单源同帧投影以及 P1 28 控件无头验收门禁五项核心架构决策：

### 1. Step 2.5 `OverlayKeyboardSession` 顶层分发槽与 PR `#1393` 零冲突边界

- **逐层键盘会话元数据**：在 `OverlayManager` 中为浮层栈逐层登记 `OverlayKeyboardSession`（`kind: Menu | Select | Combobox | ModalDialog | Popover`、宿主节点键与导航拦截/文本编辑透传策略）。
- **Step 2.5 顶层浮层分发槽**：在 `keyboard_dispatch/` 中、位于 **Step 2（IME 预编辑独占）之后与 Step 3（聚焦节点冒泡）之前** 设立统一的顶层浮层键盘分发槽：
  - **`Menu` / `ContextMenu`**：维持 `default_auto_focus_for_kind(OverlayKind::Menu) == false` 不变，由顶层槽直接拦截 `Up`/`Down`/`Home`/`End`/`Left`/`Right`/`Enter`/`Space`/`Esc`/字符 typeahead；升级 `ContextMenuState::key` 返回 `(open_path, item_index)` 并补齐 `Home`/`End`/`Space`/首字母定位，子菜单项支持 `Enter`/`Right` 展开、`Left` 收起，仅根层 `Esc` 退栈。
  - **`Select` / `Combobox`（输入附着型浮层）**：保持 `auto_focus_on_open = false` 使真实焦点滞留于触发器或文本框，顶层槽仅在展开态拦截导航/确认/关闭键（`Up`/`Down`/`Home`/`End`/`Enter`/`Esc`），其余字符与文本编辑键原样透传给聚焦文本框。
  - **`ModalDialog`**：不再走旧 `AlertDialogState::handle_key`，交由 Step 3 聚焦节点冒泡，未消费 `Enter` 时落入 `DefaultActionPolicy` 末位兜底。
- **PR `#1393` 零冲突边界**：严禁修改 PR `#1393` 触及的 Flyout 自动入焦默认策略（`Popover | Modal = true`、`Menu | Tooltip | WindowOverlay = false`）与自动入焦队列逻辑；高危或显式初始焦点统一通过优先级高于 `pending_flyout_auto_focus_scopes` 的 `pending_focus_request` 下发。

### 2. 弹窗 `DefaultActionPolicy` 安全默认动作与 `EscapePolicy::StrongModal` 防穿透

- **声明式 `DefaultActionPolicy`**：定义 `DefaultActionPolicy::{Confirm(u64), CancelSafe(u64), None}` 并挂载于 `OverlayEntry`、`StandardModal` 与 `StandardAlertDialog`：
  - `Destructive` 严重级别强制默认 `CancelSafe(cancel_btn)` 并将初始焦点锁定至取消按钮（承接 `dunting` ADR-0073 高危永删防误触红线）；普通确认弹窗默认 `Confirm(primary_btn)`；复杂自定义表单可选 `None`。
  - **冒泡末位兜底**：仅在 Step 3 聚焦节点冒泡未消费 `Enter` 后生效；若当前焦点位于 `ActivationPolicy::Button`/`Link`、多行 `TextArea` 或处于 IME 组合态，绝不越权抢占 `Enter`；若焦点位于 `Checkbox`/`Switch`（ADR-0108 裁定 `Toggle` 放行 `Enter`）或单行 `TextInput`，可自然落入默认动作。
  - **首帧惯性抑制**：模态首次入栈时记录 `opened_frame_id`，抑制首帧 `Enter`、`repeat == true` 以及呼出弹窗前尚未抬起的残留 `Enter` 按压会话，杜绝快捷键连发误确认。
- **枚举化 `EscapePolicy` 强模态防穿透**：以 `EscapePolicy::{Dismiss, StrongModal}` 取代布尔 `escape_dismissible`。当浮层栈顶有效模态声明为 `StrongModal` 时，`OverlayManager` 的 `Esc` 处理链路**立即终止向下扫描并返回被强模态吞没状态**，彻底阻断 `Esc` 向下穿透关闭底层 `Menu`/`Popover`/`CommandPalette`。
- 正式废弃 `AlertDialogState::handle_key` 中无条件 `Enter => Confirmed` 的不安全语义。

### 3. 布局后嵌套自动 `BringIntoView` 与滚动容器键盘翻页

- **非指针触发源与延迟队列**：仅在 `FocusCause::Keyboard | Programmatic` 引起的真实焦点变更、`ActiveDescendant` 变更或外部 `A11yAction::ScrollIntoView` / `SemanticActionSpec::ScrollIntoView` 时记录 `pending_bring_into_view: Option<BringIntoViewRequest { target, align }>`；**指针点击移焦默认不触发**，避免点击边界半露项导致视口突跳。
- **布局后单次自内向外求解**：在每帧布局求解与 `finalize_scroll_areas_and_overlays` 收敛后、渲染提交前统一执行一次，读取本帧真实几何矩形；沿目标祖先链自内向外遍历全部 `ScrollableArea`，每层以最小位移（Minimal Scroll）将目标矩形外扩 `FocusVisualMargin`（默认 `4.0px`）并扣减 `ScrollableArea::sticky_insets: Edges`（吸顶表头/底栏安全内缩，默认 `Edges::ZERO`）后钳制入可见视口，并将本层位移累加至目标坐标供外层滚动区继续求解。
- **Step 4 滚动翻页与控制面打通**：在 Step 3 控件及 Step 3.5 `CAPTURE_ARROWS` 未消费时，Step 4 为最近可滚祖先 `ScrollableArea` 提供 `PageUp`/`PageDown`（单页 `0.85 * viewport`）与 `Home`/`End`（`Ctrl+Home`/`Ctrl+End` 强制滚顶/底）翻页；同步将控制面桥接中的 `SemanticActionSpec::ScrollIntoView` 接入真实滚动管线。

### 4. `ActiveDescendant` 单源投影、AccessKit 模态背景子树裁剪与外部动作回流

- **`ActiveDescendant` 单一真源**：在 `FocusManager` 中维护 `active_descendant: Option<(FocusId, FocusId)>`（宿主容器与虚拟活动子项），在宿主失焦、焦点离开宿主或关联陷阱退栈时自动清零；`A11yNode` 与 `SemanticIntent` 新增 `active_descendant: Option<u64>` 与 `modal: bool`，在转换为 AccessKit `Node` 时准确映射 `set_active_descendant` 与 `set_modal`。
- **活动模态背景子树树裁剪**：`Semantics` 维护由 `OverlayManager::top_modal_node()` 同帧同步的 `active_modal_root: Option<u64>`。存在有效活动模态根时，`collect_reachable_snapshot` 在窗口根层级仅保留通往顶层活动模态根的路径分支并为模态根打标 `modal = true`，使被遮罩的背景兄弟子树完全不进入 `TreeUpdate` 可达树；模态关闭时同帧以增量方式自动恢复背景子树，保持静止无变更帧 `take_update() == None`（0% CPU）与无孤立节点 panic。
- **跨平台 `accessibility_action` 经 `InputArbiter` 回流**：在 `WindowedRunner` 与 `MultiWindowCoordinator` 覆盖实现 `PlatformApp::accessibility_action`，将外部无障碍动作路由至 `AppRuntime::a11y`。入口严格遵循 ADR-0087 单向只读投影原则——不反向私改 `FocusManager`，而是经 `InputArbiter` 与模态陷阱统一门禁校验（活动模态期间拒绝背景子树一切动作），将 `A11yAction::Click` 桥接至与键盘 `ActivationPolicy` 同源的标准激活路径，将 `A11yAction::ScrollIntoView` 桥接至 `BringIntoView` 管线。
- **独立原生弹出窗边界**：独立原生 OS 弹出窗（`is_popup()`）的独立 UIA/AT-SPI 树明确留作后续专项工单，不阻塞主窗口与多窗口闭环。

### 5. P1 28 控件键盘覆盖分级矩阵与 `KeyboardA11yHarness` 6 条 CI 硬门禁

本次架构落地覆盖 **P1 5 组 28 个核心桌面控件**，其余 150+ 展示型与专业图形控件（`Chart`、`NodeGraph`、`CurveEditor`、`HexView`、`CanvasView` 等）划入 P2，后续按需复用同一套 `ActivationPolicy` / `KeyCapturePolicy` / `ActiveDescendant` 原语扩展：

| 分组 | P1 控件清单（共 28 个） | 焦点与激活契约 | 漫游 / 浮层 / 滚动契约 | AccessKit 投影要求 |
| :--- | :--- | :--- | :--- | :--- |
| **1. 基础触发与切换（6）** | `Button`、`ToggleButton`、`Checkbox`、`Switch`、`HyperlinkButton`/`Link`、`CopyButton` | `Button`/`ToggleButton`/`CopyButton`：`Button`；`Checkbox`/`Switch`：`Toggle`；`Link`：`Link` | 纳入 `Tab`/`Shift+Tab`，受 `PressedKeySession` 保护 | `focus` 同帧同步；`A11yAction::Click` 桥接标准激活 |
| **2. 单选、导航与分组（7）** | `RadioButtons`、`Tabs`、`Segmented`、`NavigationView`、`Breadcrumb`、`Toolbar`、`Collapsible`/`Accordion` | `RadioButtons`：`FollowFocus`；`Tabs`/`Segmented`/`NavigationView`/`Toolbar`：`ManualActivate`；`Collapsible`/`Accordion`：标题展开折叠 | `RovingPolicy` 方向键 + `Home`/`End`；搜索框走 `TextInputMode` | `selected`/`expanded` 与 `focus` 同帧同步 |
| **3. 浮层、选择与弹窗（7）** | `Menu`、`ContextMenu`、`Select`、`Combobox`、`Popover`、`Modal`（`StandardModal`）、`AlertDialog`（`StandardAlertDialog`） | `Modal`/`AlertDialog`：`DefaultActionPolicy` + `EscapePolicy` + 首帧抑制；`Menu`/`Select`/`Combobox`：`Enter` 确认/展开 | Step 2.5 `OverlayKeyboardSession`；`Menu` 支持多级展开收起与 typeahead；`Combobox` 放行文本编辑键 | `Menu`/`Select`/`Combobox` 投影 `active_descendant`；弹窗触发 `set_modal` + 背景裁剪 |
| **4. 设置与数据容器（5）** | `SettingsExpander`、`SettingsCard`、`ListBox`、`TreeView`、`GridView`/`Table`/`DataGrid` | 容器单焦点 + 项激活；`SettingsExpander` 标题切换展开 | `TreeView` 方向键展开/入子/折叠/回父；集合控件支持方向键/`Home`/`End`/`PageUp`/`PageDown` + `BringIntoView` | 虚拟/复合容器投影 `active_descendant` 与 `expanded`/`selected` |
| **5. 数值、范围与滚动（3）** | `Slider`、`NumberInput`、`ScrollableArea` | `NumberInput` 编辑态走 `TextInputMode::Active`，步进走 `ActivationPolicy` | `Slider` 细步/大步/极值；`NumberInput` `Up`/`Down` 步进；`ScrollableArea` Step 4 翻页 + `BringIntoView` | `value` 实时投影；支持 `Increment`/`Decrement`/`SetValue`/`ScrollIntoView` |

在 `unbound-app` 测试工具模块中复用 `HeadlessTestHarness` 作为唯一高层接缝，薄封装 `KeyboardA11yHarness`，在云端 CI 强制校验 **6 条硬门禁**：

1. **Tab 遍历与焦点环门禁**：`Tab`/`Shift+Tab` 全覆盖无死循环、无焦点丢失；键盘移焦 `focus_visible == true`，指针点击后 `focus_visible == false`。
2. **按压会话与取消门禁**：`Space` 按压视觉态 → 同节点 `KeyUp` 单次激活且无幽灵空格；`Esc`/移焦/失焦/切窗取消绝不误触。
3. **弹窗安全与强模态门禁**：`StrongModal` 禁 `Esc` 零穿透；`Destructive` 弹窗 `CancelSafe` 裸 `Enter` 零误删且首帧惯性抑制生效。
4. **嵌套自动滚入视口门禁**：键盘/`ActiveDescendant`/`ScrollIntoView` 触发 `BringIntoView` 后，目标矩形外扩 `FocusVisualMargin` 完全落入全部祖先 `ScrollableArea`（扣减 `sticky_insets`）可见区，且指针点击不突跳。
5. **AccessKit 同源与模态隔离门禁**：`TreeUpdate.focus` / `active_descendant` 与 `FocusManager` 同帧严格一致；活动模态期间背景节点在 `TreeUpdate` 不可达，外部 `A11yAction::Click` 无法击穿模态。
6. **IME 与文本输入保护门禁**：IME 组合态与 `TextInputMode::Active` 下单键热键与 `TypeToFilter` 零劫持，且 `AddressBar` 非编辑态不误报文本输入态。

### 6. 检查视图轻量 `DevToolsOverlaySession`、6 级 `Esc` 退栈阶梯与双态 `KeyboardA11yHarness` 6 条扩展门禁（Spec `#1601` 修订）

为在不耦合宿主 `OverlayManager`/`UiWorld` 的前提下使框架级检查视图获得与主应用同构的浮层键盘会话与无障碍门禁，对本 ADR 补充三项检查视图契约：

- **Step 2.5 轻量 `DevToolsOverlaySession`**：在 `crates/unbound-app/src/devtools_input_host.rs` 中建立独立于宿主 `self.overlays`/`UiWorld` 的轻量浮层会话状态机 `DevToolsOverlaySession`，直接复用 `unbound-input` 纯值契约（`OverlayKeyboardSessionKind::{Menu, Select}`、`EscapePolicy::{Dismiss, StrongModal}`、`opened_frame_id` 首帧惯性抑制与 `Return-Focus` 单槽），统一纳管 12 类 `DevToolsOverlayMenuKind`（4 面板右键上下文菜单、外壳 `?` 快捷键速查浮层、工具栏停靠/目标窗口下拉、VRAM 分类/排序/通道下拉及 3D 爆炸视图 HUD Filter/Overflow 弹出菜单），支持方向键/`Home`/`End`/`Enter`/`Esc` 键盘导航，并在切换顶层面板或停靠↔独立窗热切换时自动剪枝失效会话与 `Return-Focus Stack`。
- **确定性 6 级 `Esc` 退栈阶梯与虚拟列表契约**：彻底撤除 Step 1 键盘抢跑后，检查视图按确定性全序执行 6 级 `Esc` 退栈：① Step 2 取消活跃 IME `Preedit`（不失焦搜索框）→ ② Step 2 尾取消活跃 `PressedKeySession` → ③ Step 2.5 关闭顶层 `DevToolsOverlaySession` 并按 `Return-Focus` 恢复先前焦点（`StrongModal` 时吞没防穿透）→ ④ Step 3/4 DevTools 搜索框有文本先清空文本、空文本失焦退回当前面板主容器 → ⑤ Step 5 退出活跃 `Pick Mode`（`Element` / `Pixel`）→ ⑥ Step 5 兜底退出 3D 爆炸视图。同时，Elements/VRAM/Performance/Console 虚拟列表严守容器级单 `FocusNode` + `ActiveDescendant` 单源投影 + 布局后 `BringIntoView`，`VramPreviewCanvas` 声明 `ActivationPolicy::Custom` 以隔离 `Space` 冻结/解冻。
- **双态 `KeyboardA11yHarness` 6 条扩展 CI 硬门禁**：在 `KeyboardA11yHarness` 上扩展 `DevToolsHarnessMode::{Docked, Undocked}` 参数化无头驱动，除上述主应用 6 条硬门禁外，在 `devtools_focus_a11y_gates.rs` 与 `devtools_a11y_full_matrix_1608.rs` 中对检查视图全矩阵（4 面板 × 双态 + 3D 爆炸视图 HUD + `F9` 独立性能监测器）强制锁死 6 条扩展硬门禁：
  1. **双态焦点环与几何门禁**：`DEBUG_LAYER` 与 `DevToolsUndockedFrame` 中双层 `SubElement::FocusRing` 存在且 Z 序落入 `DEVTOOLS_PANEL_Z_MAX - 1..=DEVTOOLS_PANEL_Z_MAX`，外扩/内缩几何正确；
  2. **指针零闪环门禁**：`FocusCause::Pointer` 鼠标点击检查视图控件绝不闪出焦点环（`focus_visible == false`），且立即熄灭既有键盘焦点环；
  3. **零宿主 `UiWorld` 污染门禁**：开启、切面板、聚焦、热切换与渲染全检查视图全程宿主 `UiWorld` 节点变更数严格等于 `0`；
  4. **双态 IME 预编辑零抢键门禁**：`Docked` 与 `Undocked` 态下 IME `Preedit` 激活期零单键/快捷键抢吃，`Escape` 仅取消组合、`Commit` 正常写入，独立窗输出非零物理光标区；
  5. **热切换与切面板零残留门禁**：停靠↔独立窗热切换、面板切换与关闭检查器后零悬空焦点、零 `Return-Focus Stack` 与过期浮层残留；
  6. **跨面板快捷键零串扰门禁**：跨面板按下 `Arrow`/`H`/`Ctrl+F`/`R`/`PrimaryMod+R` 严格隔离于当前活跃面板与聚焦作用域，宿主聚焦时停靠态 DevTools 零抢吃。

## 硬约束与不变量

1. **PR `#1393` 零冲突不变量**：严禁修改 Flyout 自动入焦默认策略与队列；菜单与输入框附着浮层保持 `auto_focus_on_open = false`，统一经 Step 2.5 与 `ActiveDescendant` 驱动。
2. **高危确认安全不变量（承接 ADR-0073）**：`Destructive` 弹窗初始焦点必落取消按钮、`DefaultActionPolicy` 必为 `CancelSafe`、入栈首帧及残留 `Enter` 必被抑制；聚焦于 `Button`/`Link`/多行 `TextArea`/IME 组合态时绝不抢占 `Enter`。
3. **强模态零穿透不变量**：浮层栈顶存在 `EscapePolicy::StrongModal` 时，`Esc` 必被强模态吞没且不穿透下层浮层；活动模态期间键盘分发与 `AppRuntime::a11y` 对背景子树实行双向硬阻断。
4. **非指针触发滚动不变量**：自动 `BringIntoView` 仅响应键盘、程序化、`ActiveDescendant` 或无障碍动作，指针点击移焦不得触发自动滚动。
5. **AccessKit 单源同帧不变量（承接 ADR-0087）**：`TreeUpdate.focus`、`active_descendant` 与模态可见树裁剪必须与 `FocusManager`/`OverlayManager` 同帧同源产出，零异步延迟、零孤立节点 panic、静止态 0% CPU；外部无障碍动作只经 `InputArbiter` 回流，绝不反向旁路写入焦点状态机。

## 已否决的替代方案

- **全浮层强制开启 `auto_focus_on_open = true`，或继续在主循环堆砌分散浮层特判**：前者直接与 PR `#1393` 冲突并破坏 `Combobox` 编辑态焦留文本框；后者无法统一驱动 `ActiveDescendant` 与 `BringIntoView`。
- **仅靠初始焦点区分高危弹窗安全（无 `DefaultActionPolicy`/首帧抑制），或强模态返回 `None` 透传 `Esc`**：前者无法支持普通弹窗勾选复选框后 `Enter` 确认且无法防御快捷键连发误删；后者继续迫使下游双写防穿透胶水。
- **按键事件当场用上一帧矩形改写 `ScrollState`，或仅滚动最近一层且不留外边距**：前者对首帧新挂载/展开节点无有效矩形极易滚偏；后者无法应对嵌套滚动区与吸顶表头遮挡。
- **模态隔离仅标记 `set_hidden()` 保留背景节点，或 `AppRuntime::a11y` 不经 `InputArbiter` 直接派发事件**：前者破坏增量更新“静止态 0% CPU”且屏幕阅读器兼容性不一；后者留下模态击穿漏洞且纯声明式控件对 UIA `Invoke` 无响应。
- **仅覆盖 10 个基础控件，或一次性覆盖 180+ 全量控件**：前者无法卸载下游核心业务胶水；后者战线失控阻塞合入。

## 影响与范围边界

- **`unbound-input`**：维护 `FocusManager::active_descendant` 单一真源并导出 `DefaultActionPolicy`、`EscapePolicy`。
- **`unbound-a11y`**：补齐 `A11yNode`/`SemanticIntent` 的 `active_descendant` 与 `modal` 投影，以及 `Semantics` 活动模态背景子树裁剪与关闭恢复。
- **`unbound-widgets`**：为 `ScrollableArea` 增加 `sticky_insets`，升级 `ContextMenuState::key`，废弃 `AlertDialogState::handle_key` 不安全确认语义，并完成 P1 28 控件的键盘与意图流闭环。
- **`unbound-app` 与 `unbound-settings`**：落地 Step 2.5 `OverlayKeyboardSession`、弹窗默认动作与强模态防穿透、布局后嵌套 `BringIntoView`、跨平台 `accessibility_action` 回流以及 `KeyboardA11yHarness` 6 条硬门禁与 28 控件“零鼠标通关”回归套件。
- **范围之外**：P2 150+ 展示/专业图形控件、独立原生 OS 弹出窗（`is_popup()`）的独立 UIA 树以及生态下游四仓的级联适配均划为后续独立推进范围。
