# 桌面级焦点树、输入仲裁与浮层焦点陷阱架构（Desktop Focus & Input Arbitration Architecture）

Status: accepted

随着桌面端专业界面逐步引入多层嵌套浮层、分屏工作区、复合编辑控件与多窗口形态，早期以扁平 `Vec<u64>` 焦点表、分散可写状态（`ctx.focused`、DevTools 5 组独立布尔焦点、旁路 `RovingRegistry`）、启发式文本判断（`is_focused_text_editable()`）以及静态 `PORTAL_ROOT` 浮层隔离拼装出的焦点模型，已经出现 Tab 顺序与视觉层次漂移、文本输入快捷键冲突、浮层关闭焦点丢失、失活窗口误清焦点与跨屏/模态串扰等结构性缺陷。

我们决定为 `unbound-ui` 确立**统一、声明式、全确定性的桌面级焦点与输入仲裁架构**，包含六项核心不可逆设计：

1. **帧态扁平 Arena `FocusTree` + 每窗口持久 `FocusManager` 单一真相源**：
   - 控件与 `SceneCollector` 在每帧声明式发射 `FocusScope` 与 `FocusNode`（通过 `FocusEmit` 回放写入），构建无堆指针、跨帧 `clear()` 复用容量的扁平 Arena `FocusTree`，并计算结构指纹支持未变化帧 $O(1)$ 跳过对账。
   - 每个原生窗口独占一个持久 `FocusManager`，帧末基于 `FocusTree` 执行 `reconcile` 调和；作用域内历史记忆 `last_focused` 采用有界 LRU（默认容量 `DEFAULT_LAST_FOCUSED_CAPACITY = 256`）防止长会话内存膨胀。
   - 废除公开可写 `ctx.focused` 字段，统一收口为声明式 `PendingFocus` 请求，并执行“**同帧优先 + 图元收集前兑现**”策略，确保焦点切换在同一帧内的样式、光标与渲染状态严格一致。
   - 虚拟化大集合（`TreeView`、`DataGrid`、虚拟列表等）强制遵循**容器级单焦点实体约束**：列表项不展开为海量 `FocusNode`，仅容器持有单一 `FocusNode`，并在进入行内编辑/重命名时声明 `TextInputMode::Active`。

2. **复合控件混合模型、`TextInputMode` 唯一真相源与 6 级确定性 `InputArbiter`**：
   - 复合控件采用混合模型：外层声明自聚焦 `FocusScope`（`self_focusable: true`），内部按需条件挂载文本编辑 `FocusNode`（如 `AddressBar`、`SearchBox`、`Combobox`），同时允许单节点控件直接通过能力位在非编辑态与编辑态间切换。
   - 废弃启发式 `is_focused_text_editable()`，确立 `TextInputMode::{None, Active { ime_allowed, cursor_area }}` 为全链路唯一真相源，彻底解耦**文本编辑键位保护**（`Active` 即生效）与**平台 IME 启停**（由 `ime_allowed` 独立控制，例如 `PasswordBox` 与快捷键录制态强制 `ime_allowed: false`）。
   - 废除旧独立 `Keymap`，统一收口至 `ShortcutEngine`，并建立 6 级全序确定性 `InputArbiter`：Step 1 引擎调试热键/瞬态手势/快捷键录制态 → Step 2 IME 预编辑独占 → Step 3 聚焦控件消费与文本编辑态受保护键位 → Step 4 框架托管焦点导航（`Tab`/`F6`/`Roving`/`ContextMenu`）与浮层 `Esc` → Step 5 作用域链快捷键（沿 `FocusScope` 祖先链由内向外自动匹配）→ 全局快捷键 → Step 6 无焦点兜底广播；同时固化 `Esc` 三段逐层降级（取消 IME 预编辑 → 退出内联编辑态 → 关闭顶层可关闭浮层），明确废除无浮层场景下 `Esc` 清空焦点的反直觉行为。

3. **L1/L2/L3 键位分层、废除 `RovingRegistry` 与 4 级确定性失焦回退链**：
   - **L1（焦点遍历）**：`Tab` / `Shift+Tab` 严格过滤修饰键（携带 `Ctrl`/`Alt`/`Meta` 不触发框架遍历）并在被焦点控件显式消费时于 Step 4 短路；`F6` / `Shift+F6` 在模态陷阱激活时强隔离于模态作用域内，非模态下沿声明为 `is_landmark` 的地标区域自适应循环。
   - **L2（作用域内漫游）**：废除旁路 `RovingRegistry`，将方向键漫游收编为声明式 `FocusScope.roving`（`Linear` / `Grid` / `Tree`）配合 `TabNavigationMode::Once`，使 `Tabs`、`VerticalTabStrip`、`Toolbar`、`RadioGroup`/`RadioButtons`、`Segmented` 等小规模复合控件在 Tab 序中折叠为单个停点并在域内支持确定性漫游。
   - **L3（应用与控件动作）**：其余按键按仲裁序进入焦点控件与快捷键引擎。
   - 当当前焦点节点在帧末 `reconcile` 中消失或被禁用时，执行 **4 级确定性失焦回退链**：1. 同作用域下一/上一存活兄弟节点 → 2. 所属作用域 `last_focused` 历史栈或 `self_focusable` 自身 → 3. 祖先 `FocusScope` 链逐级向上（查 `last_focused` → 首个可用子节点 → `self_focusable` 自身，严格截断于当前活跃模态边界）→ 4. `None`（触发回退统一标记 `FocusCause::Fallback` 并继承焦点环可见性）。

4. **基于 `FocusScope` 的分级浮层焦点陷阱与统一 `ReturnFocusEntry` 恢复栈**：
   - `OverlayStack` 与 `OverlayEntry` 淘汰静态 `Vec<u64>` 焦点表与特例 `PORTAL_ROOT`，全面对齐 `ScopeId`：`Modal` 压入 `FocusTrapLevel::Modal`（`TabNavigationMode::Cycle`）并封堵外部指针穿透；`Menu`/`Popover` 轻关闭默认 `pass_through_outside_pointer = false`（吸收触发关闭的外部点击，避免误触底层按钮），按需显式 opt-in 透传；`WindowOverlay` 纳入普通 `FocusScope` 参与统一调度。
   - 所有浮层打开与关闭路径（含用户按 `Esc`/点击外部关闭、声明式条件卸载、锚点裁剪自动收起）统一经由 `ReturnFocusEntry` 恢复栈管理，关闭时按作用域键精确弹出并尝试按原有视觉策略恢复先前的逻辑焦点。

5. **多窗口独立隔离、Workspace 分屏映射与逻辑/视觉焦点分离**：
   - 每个原生窗口独立持有 `FocusManager`，收到 `WindowFocused(false)` 时保留窗口内逻辑焦点不清空（失活逻辑焦点保留），再次激活窗口时无缝恢复；彻底淘汰 DevTools 内部的 5 个独立布尔焦点标记，纳入同一 `FocusTree`/`FocusManager` 体系。
   - 严格区分 Window-Modal（仅锁住父窗口而非整个进程）与 `no_activate` 辅助窗口（不抢占主窗口激活态与逻辑焦点）。
   - `unbound-workspace` 每个分屏组（Pane Group）直接映射为一个可声明地标属性的 `FocusScope`，支持 `F6` 跨分屏跳转与域内 `last_focused` 记忆。
   - 引入 5 态 `FocusCause`（`Keyboard` / `Pointer` / `Programmatic` / `Restoration { inherit_visible }` / `Fallback`），配合 `FocusVisualPolicy` 与 `FocusVisualState` 严格分离逻辑焦点与视觉焦点环（默认仅键盘导航及显式继承恢复显示焦点环，指针点击不渲染多余外框）。

6. **`unbound-a11y::Semantics` 单向只读投影边界**：
   - `FocusManager` 与 `FocusTree` 是交互焦点的唯一权威真相源；`unbound-a11y::Semantics` 仅作为帧末单向只读投影目标，同步当前逻辑焦点与作用域语义，禁止反向写入或旁路修改焦点状态机。

## Considered Options

- **继续在扁平 `focus_order: Vec<u64>` 上叠加局部补丁（`sub_focus_order` + `RovingRegistry` + `is_focused_text_editable()` 启发式）**：实现改动最小，但无法表达嵌套 `TabNavigationMode::{Local, Cycle, Once}`、祖先链作用域快捷键匹配与 4 级确定性回退，且每新增一个复合控件或浮层都需要手写特例白名单，长期维护成本不可控。
- **在每帧为虚拟化大列表（万级行）全部实体化 `FocusNode` 并由 `FocusTree` 直接承担列表行导航**：模型表面统一，但违背虚拟化 $O(1)$ 可见窗口预算，且滚动卸载时会导致焦点频繁失效与回退抖动，因此坚持容器级单焦点实体约束。
- **使用单一全局 `FocusManager` 跨多窗口共享焦点并在失焦时清空**：实现简单，但多窗口并排编辑、独立 DevTools 窗口与 `no_activate` 浮窗会互相覆盖逻辑焦点，且切回窗口后无法恢复原焦点上下文。
- **保留旧 `Keymap` 与 `ShortcutEngine` 双轨并行**：避免迁移成本，但会导致快捷键优先级分裂、文本编辑态保护漏判以及无法沿 `FocusScope` 祖先链由内向外匹配局部快捷键。

## Consequences

- `SceneCollector`、`WidgetOutput`、`OverlaySurface` 与 `OverlayStack` 全面迁移至 `FocusTree` / `FocusEmit` / `ScopeId`，旧扁平 `focus_order`、`sub_focus_order`、`RovingRegistry`、`FocusGroup`、`is_focused_text_editable()` 与公开可写 `ctx.focused` 均已移除。
- 所有自定义纯文本或混合编辑控件必须在发射阶段显式声明 `TextInputMode`，否则 `InputArbiter` 将按非文本控件放行全局单键快捷键且平台层不会启用 IME；密码框与快捷键录制框必须显式设置 `ime_allowed: false`。
- 所有自定义浮层若需要允许外部点击穿透并直接激活底层控件，必须在 `OverlayEntry` 上显式声明 `with_pass_through_outside_pointer(true)`，默认保持吸收以防止误操作。
- `unbound-a11y` 与平台输入层在帧末只需消费 `FocusManager` 与 `FocusTree` 的只读快照即可完成无障碍焦点同步与 IME 候选窗锚定，彻底消除双源不一致。
