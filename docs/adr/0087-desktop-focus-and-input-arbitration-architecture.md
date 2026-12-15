# 桌面级焦点树、输入仲裁与浮层焦点陷阱架构（Desktop Focus & Input Arbitration Architecture）

Status: accepted

Related: 关联 [ADR-0046（统一快捷键引擎、全维度触发时机与内置快捷键管理面板）](0046-unified-shortcut-and-trigger-system.md)、[ADR-0055（浏览器风格鼠标中键自动滚动）](0055-browser-style-middle-mouse-auto-scroll.md)、[ADR-0060（统一浮层通道与五段式 Z 域分层不变量）](0060-unified-overlay-surface-channel-and-z-band-invariants.md)、[ADR-0057（变换感知裁剪、遮蔽态状态冻结与受控滚动单一真源）](0057-transform-aware-clipping-occlusion-freeze-and-scroll-source-of-truth.md)、[#1331](https://github.com/unbound-ui/unbound-ui/issues/1331)、[#1669](https://github.com/unbound-ui/unbound-ui/issues/1669)、[#1601](https://github.com/unbound-ui/unbound-ui/issues/1601)、[#1608](https://github.com/unbound-ui/unbound-ui/issues/1608)

随着桌面端专业界面逐步引入多层嵌套浮层、分屏工作区、复合编辑控件与多窗口形态，早期以扁平 `Vec<u64>` 焦点表、分散可写状态（`ctx.focused`、DevTools 5 组独立布尔焦点、旁路 `RovingRegistry`）、启发式文本判断（`is_focused_text_editable()`）以及静态 `PORTAL_ROOT` 浮层隔离拼装出的焦点模型，已经出现 Tab 顺序与视觉层次漂移、文本输入快捷键冲突、浮层关闭焦点丢失、失活窗口误清焦点与跨屏/模态串扰等结构性缺陷。

我们决定为 `unbound-ui` 确立**统一、声明式、全确定性的桌面级焦点与输入仲裁架构**，包含十四项核心不可逆设计（其中第 7–11 项为 Win11 焦点视觉与声明式装饰层演进修订，第 12–13 项为键鼠/滚轮统一仲裁与非左键默认隔离修订，第 14 项为框架级检查视图停靠/独立窗单核无头焦点真源与 `DEBUG_LAYER` 无头 Focus Adorner Pass 落地修订）：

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

7. **声明式 Focus Adorner Layer 管线与零局部焦点图元**：
   - 彻底废除 `unbound-widgets` 中的旧局部焦点辅助函数 `primitive::focus_ring`，禁止任何控件在 `WidgetOutput::primitives` 中内联发射 `opacity = 0` 僵尸焦点图元或手写焦点框。
   - 控件仅在满足 `state.focus_visible && !state.disabled` 时通过 `WidgetOutput::focus_visual: Option<FocusVisualSpec>` 声明宿主基准矩形、基准圆角与外扩策略（`FocusVisualMargin::{Standard, Composite, Slider}`），由 `SceneCollector` 在统一 Focus Adorner Pass 中集中发射 `SubElement::FocusRing` 双层描边图元。

8. **分层裁剪语义（`ClipKind::Layout` vs `ClipKind::ScrollViewport`）、贴边轻推与 `ZBand` 顶槽隔离**：
   - `SceneCollector` 裁剪栈显式区分 `ClipKind::Layout`（普通布局/卡片/溢出裁剪）与 `ClipKind::ScrollViewport`（滚动视口裁剪，延续 [ADR-0057](0057-transform-aware-clipping-occlusion-freeze-and-scroll-source-of-truth.md) 的变换感知裁剪真源）：Focus Adorner 默认**逃逸** `ClipKind::Layout`，防止贴边下拉框或按钮的 `-3px` 外扩描边被父容器切掉；但严格**继承**最近祖先 `ClipKind::ScrollViewport`，并在外扩描边紧贴滚动视口边沿时执行最小位移**贴边轻推（Edge Nudge）**，同时在控件滚出视口时自然被视口裁剪，杜绝越界渗漏。
   - Focus Adorner 的深度严格锁定在宿主节点所属 `ZBand` 的顶 2 槽（`[band.max() - 1, band.max()]`，遵循 [ADR-0060](0060-unified-overlay-surface-channel-and-z-band-invariants.md) 五段式 Z 域硬分区），确保 `Flow` 层焦点框绝不穿透其上方的 `Popup`、`Modal` 或 `TopMost` 浮层。

9. **`ControlState { focused, focus_visible }` 双语义契约与文本输入家族无外框规则**：
   - 全控件统一区分逻辑焦点 `ControlState::focused` 与键盘焦点环可见态 `ControlState::focus_visible`：指针点击默认将 `focus_visible` 复位为 `false`（不渲染多余外框），键盘 `Tab` / 方向键漫游 / `F6` 置为 `true`。
   - **文本输入家族**（`TextInput`、`TextArea`、`PasswordBox`、`CodeEditor`、展开态 `SearchBox`、可编辑 `Combobox` 及派生数值/快捷键/标签/富文本输入框）关闭外围双层焦点框（`focus_visual = None`），仅以 `state.focused` 驱动插入符、聚焦底色与底部 2px Accent 指示条；复合图文控件（`Switch`、`Checkbox`、`Radio`/`RadioButtons`）使用 `FocusVisualMargin::Composite`（`-7,-3`）包围完整图文外框，滑块（`Slider`）使用 `FocusVisualMargin::Slider`（`-7,0`）包围整条滑块容器。

10. **Win11 双层高对比度焦点令牌与系统强调色隔离不变量**：
    - 在 `unbound-theme` 中固化双层高对比度焦点令牌：`Token::FOCUS_RING`（外层 2px）与 `Token::FOCUS_RING_INNER`（内层 1px，Token 148）。深色主题固定为外白（`#FFFFFF`）内黑（`#000000B3`），浅色主题固定为外黑（`#000000E4`）内白（`#FFFFFFB3`）。
    - `ThemeSet::with_system_accent` / `with_win11_accent_palette` 等系统强调色派生路径**严禁**覆写 `Token::FOCUS_RING` 与 `Token::FOCUS_RING_INNER`，保证任意彩色背景与系统强调色下焦点框均维持 WCAG 高对比度辨识度。

11. **`container_dyn` `NodeFlags::FOCUSABLE` 与 `F6` 地标约束**：
    - 凡可接收键盘焦点的动态复合容器（如设置页侧栏项、下钻卡片、`SettingsExpander` 全宽 Header）必须在 `container_dyn` 上显式声明 `NodeFlags::FOCUSABLE` 并接入 `FocusVisualSpec`，确保与内嵌操作控件形成独立且可预测的 Tab 停点。
    - 应用主壳层与设置页的非模态 `F6` / `Shift+F6` 地标循环必须按确定性顺序覆盖「标题栏/顶部搜索 ↔ 侧边栏导航（`NavigationView` 垂直漫游 + `TabNavigationMode::Once`）↔ 主内容区」，且导航项的选中态 Accent 竖条与键盘双层焦点框独立共存。

12. **鼠标/滚轮与键盘共享确定性 `InputArbiter` 及 `FocusScope` 链合并规则**：
    - `InputArbiter` 统一承担鼠标按键与滚轮的确定性仲裁（`PointerArbiterSnapshot` / `PointerArbitrationDecision::{HotkeyRecording, ShortcutMatch, NormalDispatch}`），与键盘仲裁共享“Step 1 录制态优先 → IME 预编辑屏蔽快捷键 → 统一 `ShortcutEngine` 仲裁 → 常规派发”全序规则；录制态通过 `InputArbiter::allows_hotkey_pointer_record` 直接捕获非左键、带修饰键的左键组合及全部滚轮方向，裸左键保留给控件自身交互；滚轮在 `overlay_blocks_input` 为真时退回常规派发。
    - 鼠标与滚轮快捷键在仲裁前不再受“未命中任何 UI 节点”限制，而是通过 `ShortcutContextStack::with_pointer_target` 将当前活跃 `FocusScope` 祖先链的快捷键上下文与最内层指针命中目标上下文（`PointerTargetContext`）合并（指针目标位于最内层，优先于焦点栈匹配，并由 `resolve_target_with_pointer` 精确回传目标节点 ID）；一旦命中即停止传播并记录消费按键同步截断释放态，严禁继续穿透至挂载控件、应用原始指针回调或触发中键自动滚动。
    - 窗口失去激活态（`WindowFocused(false)`）在维持失活逻辑焦点保留的同时，必须调用 `ShortcutEngine::clear_transient()` 清空全部快捷键瞬态（活跃按压、待定连击与多步序列）。
    - 物理指针移动在 `AppRuntime::pointer_move` 中先于路由器拖拽拆分向 `ShortcutEngine` 喂入 `ShortcutInputEvent::Move`；一旦进入拖拽态，路由器发射 `AppEvent::DragStart` / `AppEvent::Drag` 期间不伴随发射 `AppEvent::PointerMove`，确保手势快捷键与业务拖拽回调各司其职、互不重复触发。

13. **控件指针事件按键字段补齐与非左键默认隔离契约**：
    - `WidgetInputEvent::PointerDown` 与 `WidgetInputEvent::PointerUp` 统一携带 `button: PointerButton` 字段，并在 `UiWidget`（及类型擦除层 `ErasedUiWidget`）引入 `accepts_pointer_button(&self, button: PointerButton) -> bool`，默认仅返回 `button == PointerButton::Left`，彻底废除运行时硬编码控件黑名单。
    - 运行时在 `PointerDown`、`PointerUp` 及 `Drag`（依据 `active_pointer_down_button`）阶段执行对称的按键过滤，确保按钮、开关、滑块、下拉菜单、标签页等常规挂载控件在非左键输入下默认零触发，且非左键按下或释放绝不破坏进行中的左键拖拽或选区；需要显式响应中键、右键或侧键的控件必须通过覆写 `accepts_pointer_button` 显式声明接管。
    - 工作区右键上下文菜单统一收口至 `AppEvent::ContextMenu` 阶段单次触发，移除右键按下时的重复入口。

14. **框架级检查视图单核无头 `FocusManager` 真源、`#[must_use]` `FocusPayload` 合流与 `DEBUG_LAYER` 无头 Focus Adorner Pass（Spec `#1601`）**：
    - **编译期防静默丢弃**：DevTools 渲染适配层与各面板发射入口（`Elements`/`Performance`/`VRAM`/`Console`、3D 爆炸视图双胶囊 HUD 与 `F9` 独立性能监测器）强制返回并消费 `#[must_use]` `FocusPayload`（封装 `focus_emits: Vec<FocusEmit>` 与 `focus_visuals: Vec<DevToolsFocusVisualEntry>`），彻底杜绝合流边界静默丢弃焦点元数据或焦点环声明。
    - **`DEBUG_LAYER` 无头 Focus Adorner Pass 与零宿主 `UiWorld` 污染**：合流入口（`merge_devtools_panel_output` / `build_perf_monitor_focus_payload` / `replay_perf_monitor_focus_and_emit_adorner` / `replay_exploded_hud_focus_and_emit_adorner`）在 `DEBUG_LAYER` 与独立窗 `DevToolsUndockedFrame` 阶段直接按声明顺序回放 `FocusEmit`、执行 `FocusManager::reconcile`，并仅在聚焦节点归属检查视图且 `show_focus_ring == true` 时调用无头 `unbound_widgets::build_focus_adorner_primitives` 在 `DEVTOOLS_PANEL_Z_MAX - 1..=DEVTOOLS_PANEL_Z_MAX`（3D 爆炸视图 HUD 为 `EXPLODED_HUD_Z_MAX - 1..=EXPLODED_HUD_Z_MAX`）槽位发射双层 `SubElement::FocusRing`（纹理预览画布采用外扩 `FocusVisualMargin::Standard` 防遮挡像素，高密度工具栏采用内缩焦点环）；全程严禁向宿主 `UiWorld` 写入任何节点（CI 断言 `UiWorld` 节点变更数为 `0`）。
    - **独立窗单核无头真源与零兼容层**：彻底删除 `DevToolsWindowSurface` 上未参与调和且强耦合 Vulkan 窗口的僵尸焦点字段、`populate_devtools_focus_tree` 伪焦点注册表以及 Step 1 `handle_devtools_key` 键盘抢跑旁路；保留 `AppRuntime.devtools_undocked_focus` / `devtools_undocked_focus_tree` 为独立窗唯一无头焦点真源，为 `DevToolsWindowSurface` 补齐 `sync_ime` 与 `set_ime_cursor_area` 并消费独立窗 `ImeEvent::{Preedit, Commit, Enabled, Disabled}`，确保停靠态与独立窗共用无头 `KeyboardA11yHarness` 双态可测。
    - **窗口无关 `InputArbiter` 与热切换原子事务**：停靠态（`Docked`）与独立原生窗（`Undocked`）共用 `crates/unbound-app/src/devtools_input_host.rs` 中的窗口无关 Step 2–5 仲裁驱动器；停靠↔独立窗热切换、面板切换与关闭检查器时执行原子清理事务，同步清空过期浮层会话、`Return-Focus Stack` 残留、独立窗 IME 预编辑与悬空焦点，并将焦点确定性移交至目标窗口面板根（`DEVTOOLS_PANEL_FOCUS_ID`）。
    - **`F9` 独立性能监测器与 3D 爆炸视图 HUD 动态接入**：`F9` 浮层仅在 `!click_through` 时向宿主 `FocusTree` 注册 `is_landmark = true`、`TabNavigationMode::Once` + `Roving` 的独立 `FocusScope`（`PERF_MONITOR_FOCUS_SCOPE_ID`，`Esc` 归还宿主先前焦点而不关闭浮层），`click_through == true` 时发射零焦点节点实现键鼠全穿透；3D 爆炸视图顶/底双胶囊 HUD 复用 `FocusPayload`、`FocusScope.roving` 单停点与 `F6` 地标环。

## Considered Options

- **继续在扁平 `focus_order: Vec<u64>` 上叠加局部补丁（`sub_focus_order` + `RovingRegistry` + `is_focused_text_editable()` 启发式）**：实现改动最小，但无法表达嵌套 `TabNavigationMode::{Local, Cycle, Once}`、祖先链作用域快捷键匹配与 4 级确定性回退，且每新增一个复合控件或浮层都需要手写特例白名单，长期维护成本不可控。
- **在每帧为虚拟化大列表（万级行）全部实体化 `FocusNode` 并由 `FocusTree` 直接承担列表行导航**：模型表面统一，但违背虚拟化 $O(1)$ 可见窗口预算，且滚动卸载时会导致焦点频繁失效与回退抖动，因此坚持容器级单焦点实体约束。
- **使用单一全局 `FocusManager` 跨多窗口共享焦点并在失焦时清空**：实现简单，但多窗口并排编辑、独立 DevTools 窗口与 `no_activate` 浮窗会互相覆盖逻辑焦点，且切回窗口后无法恢复原焦点上下文。
- **保留旧 `Keymap` 与 `ShortcutEngine` 双轨并行，或维持控件指针黑名单拦截非左键**：避免迁移成本，但会导致快捷键优先级分裂、文本编辑态保护漏判、无法沿 `FocusScope` 祖先链与 `PointerTargetContext` 合并匹配，且黑名单随控件增长持续漏网。

## Consequences

- `SceneCollector`、`WidgetOutput`、`OverlaySurface` 与 `OverlayStack` 全面迁移至 `FocusTree` / `FocusEmit` / `ScopeId`，旧扁平 `focus_order`、`sub_focus_order`、`RovingRegistry`、`FocusGroup`、`is_focused_text_editable()`、公开可写 `ctx.focused` 与运行时非左键黑名单均已移除。
- 所有自定义纯文本或混合编辑控件必须在发射阶段显式声明 `TextInputMode`，否则 `InputArbiter` 将按非文本控件放行全局单键快捷键且平台层不会启用 IME；密码框与快捷键录制框必须显式设置 `ime_allowed: false`。
- 所有自定义浮层若需要允许外部点击穿透并直接激活底层控件，必须在 `OverlayEntry` 上显式声明 `with_pass_through_outside_pointer(true)`，默认保持吸收以防止误操作。
- 常规挂载控件默认仅接收 `PointerButton::Left` 指针输入；任何需要处理中键、右键或侧键的自定义控件必须显式覆写 `UiWidget::accepts_pointer_button`，宿主侧基于指针命中目标触发的快捷键动作通过 `ViewBuilder::register_pointer_target_context` 纳入 `InputArbiter` + `ShortcutEngine` 统一仲裁。
- `unbound-a11y` 与平台输入层在帧末只需消费 `FocusManager` 与 `FocusTree` 的只读快照即可完成无障碍焦点同步与 IME 候选窗锚定，彻底消除双源不一致。
- 全仓旧 `primitive::focus_ring` 已彻底移除，`SubElement::FocusRing` 仅由 Focus Adorner Pass 独占发射；新增控件只需按规范返回 `FocusVisualSpec`，即可自动获得双层高对比度外观、布局裁剪逃逸、滚动视口轻推与 `ZBand` 防穿透保障。
- 框架级检查视图（DevTools 4 面板、3D 爆炸视图 HUD、`F9` 独立性能监测器）统一通过 `#[must_use] FocusPayload`、`DEBUG_LAYER` 无头 Focus Adorner Pass 与 `devtools_input_host.rs` 接入单核 `FocusManager`，停靠与独立窗 100% 同构且宿主 `UiWorld` 变更数严格为 `0`。
