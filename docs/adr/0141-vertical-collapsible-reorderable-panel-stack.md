# ADR-0141: Fluent 2 垂直可折叠、可排序面板栈布局组件（`PanelStack`）

> 注：原父 Spec `#2093` 拟定编号为 `ADR-0138`；合入前主干已顺序落地 `ADR-0138`、`ADR-0139`、`ADR-0140`，按全局唯一 4 位前缀门禁顺延定稿为 `ADR-0141`。

- **状态**：已接受（Accepted）
- **日期**：2026-12-17
- **关联工单**：`#2093`（子工单 `#2094`、`#2095`、`#2096`）
- **关联 ADR**：
  - **重申与延续**：`ADR-0031`（控件目录穷举与能力边界）、`ADR-0048`（控件清单单源一致）、`ADR-0060` / `ADR-0069` / `ADR-0126`（顶层浮层零野生、`OverlayManager` + `SurfaceChrome::overlay`）、`ADR-0062`（显式 `UiStateScope` / `ScrollPersistence` 与核心零磁盘 I/O）、`ADR-0071`（静止零空转与按需重绘）、`ADR-0078` / `ADR-0134`（单色图标与分级动效克制）、`ADR-0125`（稳定语义键无损调和与 `LinearOrderOverlay`）

---

## 1. 背景与动机

在侧栏、属性检视器、图层大纲与多区工作台等专业桌面布局中，应用常需垂直堆叠多个可折叠、可拖拽排序且承载异构子视图（属性表单、树形大纲、虚拟滚动列表、快捷工具条）的面板。框架内既有控件均无法完整覆盖该通用模式：

- `Accordion` / `ExpanderGroup` 基于数组下标位图管理展开态与固定占位高度，无法嵌入任意声明式子控件树、不支持标题栏右侧独立操作槽，也不支持按稳定语义键持久化与拖拽重排；
- `Collapsible` / `Expander` 仅覆盖单个区域；
- `SettingsExpander` 面向宽松设置流，不适配高密度侧栏与拖拽排序；
- `NavigationView` 拖拽排序面向导航条目，而非承载任意内容体的垂直面板栈。

因此需要引入统一、符合 Fluent 2 规范且具备键盘无障碍与强类型持久化能力的垂直面板栈原语 `PanelStack`。

---

## 2. 核心架构决策

### 2.1 双层复合架构与控件目录注册（`#2094` / `#2095`）

- 公开主名为 `PanelStack`，在 `crates/unbound-widgets/src/canonical.rs` 中注册为 `WidgetCatalogId::PanelStack`（`ControlClass::Exclusive` / `ParityCoverage::ExclusiveNative`），编译期穷举覆盖全部能力声明与 24 态 Stable Shape 探针。
- **控件与状态层（`crates/unbound-widgets/src/panel_stack.rs`）**：提供纯逻辑状态机 `PanelStackState`、描述类型（`PanelStackItem`、`PanelSizing`、`PanelStackDensity`、`PanelStackVariant`、`DragHandleVisibility`、`PanelStackLabels`）、原子标题栏视觉原语 `PanelStackHeaderWidget`（`emit_panel_stack_header`）与右键菜单装配器 `build_panel_stack_context_menu`。
- **声明式托管容器层（`crates/unbound-app/src/panel_stack.rs` 与 `ViewBuilder::panel_stack`）**：由 `WidgetStateStore` 按显式 `UiStateScope` 托管 `PanelStackState`，每项通过闭包声明可选 `header_trailing` 与任意 `body` 内容体，并在 `crates/unbound-ui/src/lib.rs` 门面统一重导出。

### 2.2 标题栏物理分槽与确定性节点键

- 标题栏由水平 `Row` 物理拆分为两个独立子树：
  - 左侧主热区（`flex_grow(1.0)`）承载 `PanelStackHeaderWidget`，独占左键折叠、`Alt + Left Click` 独奏/反转与 `4.0dp` 拖拽排序起手；
  - 右侧 `header_trailing` 独立子容器承载计数徽章或小操作按钮，走原生命中测试，点击/按下绝不穿透触发折叠或拖拽。
- 右键上下文菜单绑定于整行标题栏（当右侧控件未消费右键时亦可呼出）。
- 所有面板容器、标题栏主热区与内容体均基于稳定语义键 `panel_id: String` 派生确定性节点键。

### 2.3 混合高度分配、外层滚动兜底与动画裁切

- 通过 `PanelSizing` 支持两种内容体高度策略混排：
  - `PanelSizing::Intrinsic { min_height, max_height }`：自然内容高度（可选上下限钳制），适配属性表单与固定信息块；
  - `PanelSizing::Flex { weight, min_height }`（默认 `weight = 1.0`, `min_height = 80.0`）：按权重瓜分剩余视口高度，适配树形大纲与滚动列表。
- 由纯布局求解器 `compute_panel_stack_layout` 执行按权重注水分配：当所有展开面板标题栏与最小高度总和未超出视口时，`Flex` 面板精确铺满剩余空间且外层无滚动条；超出时由外层 `ScrollableArea`（强制显式声明 `ScrollPersistence`）兜底滚动。
- 折叠/展开过渡归属 `MotionCategory::Movement` 并遵循 `MotionPolicy`（`reduced_motion` 下 `0ms` 瞬切，收敛后 0-FPS 休眠）；过渡帧按 `target_height * eased_progress` 裁切，进度 `< 0.01` 时跳过构建 `body` 以实现零布局开销。

### 2.4 `Alt + Left Click` 双态状态机与 `Single-Expand` 联动

- `Alt + Left Click`（以及键盘聚焦后的 `Alt + Enter` / `Alt + Space`）仅作用于 `collapsible == true` 的面板（`collapsible == false` 的锚定面板始终展开且排除于“其余可折叠面板”集合）：
  - 若总可折叠面板数 `<= 1`，退化为常规切换当前面板；
  - 若当前面板 `P` 是唯一展开的可折叠面板且存在其他可折叠面板，执行**严格反转**（折叠 `P`、展开其余所有可折叠面板）；
  - 否则执行 **Solo**（仅展开 `P`、折叠其余所有可折叠面板）。
- 与 `exclusive_mode`（`Single-Expand Mode`）双向联动：
  - `exclusive_mode == true` 时若触发多面板展开（右键 `Expand All` 或严格反转导致其余可折叠面板数 `>= 2`），自动将 `exclusive_mode` 切回 `false`；
  - 开启 `exclusive_mode`（`false -> true`）时优先保留右键目标面板（若其已展开），否则保留当前显示顺序中首个已展开可折叠面板并折叠其余项。
- 按住 `Alt` 拖动超过 `REORDER_DRAG_THRESHOLD_DP (4.0)` 时仅执行拖拽排序，松手绝不触发 `Alt + Click`。

### 2.5 修饰键输入层无破坏透传（`PointerModifiers`）

- 在 `crates/unbound-widgets/src/ergonomics.rs` 定义轻量值类型 `PointerModifiers { shift, ctrl, alt, meta }` 并挂载于 `WidgetReduceCtx.modifiers`（附 `.with_modifiers(...)`），由 `unbound-app` 事件派发层从运行时修饰键状态统一注入。
- 保持 `WidgetInputEvent::PointerDown` 既有枚举签名零破坏，同时使全部指针与滚轮归约站点受益。

### 2.6 右键上下文菜单、7 语种本地化与单一强类型持久化

- 右键菜单通过 `ContextMenuService` 与 `MenuComposer` 按固定分区组装：`[宿主追加项]` → `Separator`（仅当宿主项非空）→ `Expand All` / `Collapse All` → `Separator` → `Single-Expand Mode`（`MenuItem::switch`，`keep_open = true`，切换开关不解散菜单）→ `Reset Panel Order`（`allow_reorder == true` 时显示，无自定义顺序时禁用）。菜单图标强制 **M0** 静默。
- `PanelStackLabels` 在 `crates/unbound-widgets/src/i18n.rs` 内置全部 7 语种（`en-US`、`zh-CN`、`zh-TW`、`ja-JP`、`ko-KR`、`de-DE`、`fr-FR`）并支持 `.with_labels(...)` 覆写。
- 在 `PersistedUiStateSnapshot` 新增向后兼容的一级强类型字段 `panel_stacks: BTreeMap<PersistKey, PersistedPanelStackState>`（`#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]`，保持 `schema_version = 1`），统一承载 `order: LinearOrderOverlay`、`expanded: BTreeMap<String, bool>` 与 `exclusive_mode: bool`，经 `reconcile_linear` 无损调和。

### 2.7 拖拽隔离、无障碍键盘与 Fluent 2 视觉动效规范

- **三道拖拽隔离边界**：仅标题栏主热区可起手重排，`body` 内拖拽绝不触发面板重排；外部文件拖放活跃时禁止起手或立即零脏标取消重排；`DragPhase::Dragging` 期间独占指针捕获且屏蔽 `body` 悬停/拖放事件。
- **拖拽浮层与边缘滚动**：复用于顶层 `OverlayManager`（`ZBand::TopMost` + `SurfaceChrome::overlay`）渲染 `ReorderInsertionLineWidget`（`2px Token::ACCENT`）与 `ReorderGhostBarWidget`，按目标面板中线（`50%`）判定 `Before / After` 且不自动展开折叠面板，支持 `24dp` `EdgeAutoScrollLease` 与 `Esc` 零脏标取消。
- **键盘与无障碍**：每个 `PanelStackHeaderWidget` 注册独立 `FocusNode`，允许重排时激活 `builtin_contexts::REORDERABLE_ITEM`，支持 `Enter`/`Space`、`Alt + Enter`/`Alt + Space` 与 `REORDER_MOVE_{UP,DOWN,TOP,BOTTOM}` 命令重排并输出 `LiveRegion` 播报。
- **Fluent 2 视觉与动效分级**：提供 `PanelStackVariant::Sidebar`（默认）与 `PanelStackVariant::Card`，以及 `Compact (28px)` / `Balanced (32px)` / `Spacious (40px)` 三档密度；圆角严格锁定 `4px`；标题栏可选前置业务图标光学尺寸锁定 `16px`（与命令栏/导航树对齐，严格 **M0** 静默），折叠 chevron（`12px`）使用 `IconDrawCommand` 定级 **M2**（`StateMorph` + `RotationExemption::Quarter90`，收敛后 `transform_idx == 0`），拖拽抓手封顶 **M1**（默认 `DragHandleVisibility::OnHover`）。
- **侧栏分割线增量配置**：`PanelStackConfig::show_dividers: bool`（默认 `true` 保持向后兼容，支持 `.with_dividers(bool)`）；为 `false` 时 `PanelStackVariant::Sidebar` 跳过面板间整宽 `1px` 分割线，改以 `4px` 组间垂直呼吸间距替代并同步计入 `compute_panel_stack_layout` 高度求解。
- **可拖拽分割条局部 Z 序与跨折叠配对契约**：
  - `SplitterBar` 局部层级固定为 `PANEL_STACK_SPLITTER_Z = 800` / `PANEL_STACK_SPLITTER_HIT_Z = 801`，严禁在组件构建处手动叠加 `stack.z_base`（统一由 `apply_z_base_with_depth` 单次叠加），确保严格高于 `PanelStackHeaderWidget(600)`、`TreeView(450/451)`、`ScrollView` 视口（`80..=480`）及常见流式正文控件（如 `Button(703)`、`ComboBox(740)`、`DatePicker(742)`），且低于 `ZResolver::PORTAL_BASE(1_000)`。
  - 每个展开的 `Flex` 面板向后查找下一个展开的 `Flex` 面板 `next_expanded_flex_idx`（跳过中间折叠面板；若遇展开的非 `Flex` 面板或底部无展开 `Flex` 面板则不生成分割条），在当前展开面板底部放置配对 `(upper_id, lower_id)` 的分割条并设置无障碍标签 `Resize {upper_id} and {lower_id}`，拖拽绝不隐式展开中间折叠面板。
  - `resizable_panels = true` 且 `show_dividers = false` 时，空闲态不绘制贯穿硬分割线（`track = Token::NONE`），仅以 `SplitGripStyle::Pill`（`Token::DIVIDER`）提供柔和居中短抓手提示；悬停/按压/拖拽时高亮 `2px Token::PRIMARY` 并切换 `ResizeNorthSouth` 光标。

---

## 3. 已否决方案

- **在 `Accordion` 上单体自绘扩展**：`Accordion` 使用下标位图与固定高度，无法承载异构子视图、右侧操作槽与语义键持久化。
- **标题栏全宽单热区 + 子 Rect 挖洞**：易引发右侧小按钮事件穿透，且破坏 24 态图元数恒定不变量。
- **直接修改 `WidgetInputEvent::PointerDown` 枚举**：破坏面波及百余处调用点，不如挂载 `WidgetReduceCtx.modifiers` 简洁且惠及全量指针事件。
- **将排序与展开态拆分存储在 `reorder_layouts` 与 `extensions`**：易导致键不同步与部分复位，统一收敛至 `PersistedUiStateSnapshot::panel_stacks`。

---

## 4. 后果与自动化护栏

- **收益**：为侧栏、检视器与工作区提供统一的高密度垂直面板栈原语；支持声明式组合、键盘无障碍、7 语种本地化与跨版本无损状态持久化。
- **自动化护栏**：
  - `crates/unbound-widgets/tests/integration/panel_stack.rs` 与 `stable_shape.rs` / `fluent_conformance.rs` 守卫 24 态图元数恒定、Fluent 2 Token/圆角、`Alt + Click` 状态机、7 语种菜单组装与键盘重排；
  - `crates/unbound-app/tests/integration_d/panel_stack.rs` 守卫物理分槽零穿透、右键 `keep_open` 开关菜单、混合高度注水与外层滚动、三道拖拽隔离边界、`Esc` 零脏标取消与持久化向后兼容回环；
  - Showcase 布局组件目录页与交互沙盒页提供完整可视化交互与视觉回归验证。
