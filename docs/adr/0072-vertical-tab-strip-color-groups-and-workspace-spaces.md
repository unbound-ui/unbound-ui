# ADR-0070：垂直标签栏、标签色彩组、命名工作空间与标准右键菜单收口

- **Status**: accepted
- **Related**: [ADR-0046（统一快捷键与 CommandRegistry）](0046-unified-shortcut-and-trigger-system.md)、[ADR-0050（内置泛化工作区引擎）](0050-built-in-workspace-engine-and-live-dock-preview.md)、[ADR-0054（浏览器式实时拆窗与吸回）](0054-browser-style-live-tab-detach-and-reattach.md)、[ADR-0056（统一可滚动区域）](0056-unified-scrollable-area-infrastructure.md)、[ADR-0060（统一浮层通道）](0060-unified-overlay-surface-channel-and-z-band-invariants.md)、[ADR-0062（状态持久化与零磁盘 I/O）](0062-scrollable-area-persistence-and-deferred-hydration.md)、[ADR-0064（统一搜索框与快捷键提示）](0064-unified-search-box-and-search-matcher.md)、[ADR-0067（统一实时拆窗与整窗停靠）](0067-unified-live-tab-and-window-docking-drag.md)、[ADR-0069（应用内亚克力材质）](0069-in-app-acrylic-material-and-multi-tier-backdrop-split.md)

## Context

`unbound-ui` 已通过 `unbound-workspace` 建立 N 路展平分屏、重型嵌套工作台（`TabSlotKind::Nested`）、固定标签分区、4 态关闭历史与浏览器式实时拆窗/停靠能力。随着标签规模与多项目并行需求增长，现有纯水平标签栏存在四类体验缺口：

1. 高标签密度下水平标签栏难以快速扫读，缺少 Microsoft Edge 风格的**垂直标签栏（可折叠图标条 + 悬停浮层展开）**；
2. 缺少同栏内轻量**彩色折叠分组**（现有 `TabSlotKind::Nested` 属于承载独立分屏树的重型嵌套工作台，语义过重）；
3. 缺少跨会话管理的**命名工作空间集合**（如按项目切换整套布局树与标签集合），且与底层单窗 `Workspace` 存在术语混淆风险；
4. 固定标签、批量关闭与迁移等低频操作缺少框架内置的标准右键菜单收口，容易导致各宿主在标签栏外露过多内联按钮。

目标是在**完整对齐 Edge 垂直标签栏、彩色分组、命名工作空间与标签搜索体验**的同时，**保留并放大 `unbound-ui` 超越浏览器的核心优势**（同窗任意四边 N 路分屏 Dock、嵌套工作台与强类型拖拽），并最大化复用框架既有基础组件。

## Decision

1. **全量下沉为框架内置能力与清晰领域边界**：
   - 纯逻辑模型进入 `unbound-workspace`，视觉控件进入 `unbound-widgets`，交互编排进入 `unbound-app::WorkspaceWindowShell`（并通过 `unbound-ui` 高层入口暴露简洁配置），由 `WorkspacePolicy` 按需开关。
   - 在 `GLOSSARY.md` 中严格区分底层单窗 `Workspace` / 窗格容器 `TabGroupNode` / 重型 `Nested Workbench`，与新增的三项一等概念：**垂直标签栏（Vertical Tab Strip）**、**标签色彩组（Tab Color Group）**、**命名工作空间（Workspace Space）**。

2. **窗口级单垂直标签栏与 N 路分屏共存**：
   - 垂直标签栏为窗口级左侧单一导航区，支持水平/垂直一键切换（命令 `Ctrl+Shift+,`）。单窗格模式下与标题栏融合、1:1 还原 Edge 体验；触发多窗格 N 路分屏时，分屏内子窗格保留紧凑水平标签条，避免多条并排垂直栏挤占横向空间。
   - 固定展开态占实布局宽度并支持边缘拖宽（默认 `240dp`，范围 `160dp ~ 360dp`）；取消固定后折叠为窄图标条（约 `48dp`），鼠标悬停时以**浮层（应用内亚克力）临时展开**，不挤压右侧主内容区。
   - 固定标签区（Pinned Tabs）在垂直展开态排布为顶部紧凑图标网格（每行 4–5 个），折叠态自动收为单列图标。

3. **主轴镜像实时拆窗、随意 Dock 与整组拖拽**：
   - 复用现有 `LiveTabDragSession`（ADR-0054 / ADR-0067），按标签栏主轴方向镜像映射交互：垂直栏内纵向拖动完成标签重排与入/出色彩组；横向偏离超过 `tab_tear_out_threshold`（默认 `36dp`）立即触发 `Live Window Detach`，拖向同窗或他窗内容区四边直接触发 **N 路分屏 Dock**（按 `Alt` 触发嵌套停靠），拖回垂直栏 `±8dp` 磁吸带立即吸回并显示水平 `2px` 插入线。
   - 拖动标签色彩组标题头支持整组重排、整组拆窗与整组停靠成独立分屏窗格。

4. **标签色彩组（Tab Color Group）核心不变量**：
   - 与 `TabSlotKind::Nested` 严格正交，仅限 **1 层扁平**（不嵌套组中组）；同组标签在标签栏内**强制保持连续块**；允许直接折叠包含当前激活标签的色彩组（折叠后标题头保留激活强调态，不强行切走当前页）。
   - 提供框架内置的 8–10 种 Fluent 语义色盘（自动适配浅色/深色主题），并保留自定义 RGBA 扩展口；水平与垂直标签栏共享同一份分组数据模型。

5. **命名工作空间（Workspace Space）单活切换与零磁盘 I/O 边界**：
   - 内置一个不可删除的默认空间（对应「默认窗口」）；每个命名工作空间独立保存名称、图标/强调色、完整 `LayoutNode` 布局树（含分屏、色彩组与嵌套）、垂直/水平栏布局偏好及业务页轻快照。
   - 默认支持**当前窗口原地热切换**（切走自动快照、切入自动恢复），同时支持右键/中键在独立新窗打开；同一命名工作空间在进程内**强制单活**（已打开则聚焦，杜绝双写冲突）。
   - `ClosedTabHistory` 默认按命名工作空间隔离（避免跨项目误恢复），搜索浮层提供可选的跨空间浏览。
   - 严守 ADR-0062 红线：框架层零磁盘 I/O，`unbound-workspace` 仅输出纯数据版本化快照结构（`WorkspaceSpacesSnapshot`），由宿主应用负责持久化落盘。

6. **标准右键菜单收口与低频按钮去外露**：
   - 清理标签栏上外露的固定等低频操作按钮：标签卡片仅保留图标、标题、固定态图标/网格视觉及普通标签的 `×` 关闭钮（固定标签隐藏 `×` 防误关）。
   - `WorkspaceWindowShell` 内置标准**标签右键菜单**（新建、添加到色彩组子菜单、复制、移至窗口/工作空间子菜单、固定/取消固定、向右/向下分屏、收纳入嵌套工作台、批量关闭、重新打开关闭标签、切换垂直标签页，并自动拼接 `WorkspaceDelegate::tab_context_menu_items` 宿主扩展项）与**色彩组标题头右键菜单**（编辑名称与颜色、组内新建、折叠/展开、取消分组、整组迁移、关闭组内全部）。

7. **最大化复用框架既有基础组件**：
   - **快捷键展示与命令联动**：菜单项、浮层动作与工具提示统一经 `CommandId`（ADR-0046）驱动 `ShortcutHint`（ADR-0064）与 `ViewBuilder::tooltip_for_command`，实现改键自动刷新与窄宽防重叠渐进降级，严禁手写快捷键拼接字符串。
   - **标签操作与搜索浮层**：左上角下拉浮层直接组合 `SearchBox` + `SearchMatcher`（ADR-0064，完整 IME 组合态、拼音/双拼与高亮），支持当前空间优先 + 跨空间一键跳转，直连 `ClosedTabHistory` 展示「最近关闭」；「整理标签页」通过 `WorkspaceDelegate` 可选钩子开放给宿主接入业务规则或 AI（框架不绑定特定 AI 服务）。
   - **浮层、材质、滚动与内联编辑**：各类浮层与悬停展开层统一走 `OverlaySurface`（`ZBand::Popup`，ADR-0060）+ `place_anchored_popup` + 应用内亚克力（ADR-0069）；右键菜单复用 `ViewBuilder::context_menu`（含二级子菜单）；垂直标签栏列表使用 `ScrollableArea(ScrollPersistence::Persist(PersistKey))`，浮层列表使用 `ScrollableArea(ScrollPersistence::Ephemeral)`（ADR-0056 / ADR-0062）；重命名与选色直接复用 `InlineEditableText` 与 `ColorSwatch` / `ColorPickerButton`。

## Considered Options

- **将标签色彩组直接映射到 `TabSlotKind::Nested`**：语义混杂，普通分组不需要独立分屏拓扑，且会与 `auto_unwrap_single_nested` 及深度上限冲突，故否决。
- **每个分屏窗格各自维护独立的垂直标签栏**：多栏分屏时出现多根并排垂直栏会严重挤压内容区横向空间，故采用窗口级单垂直栏 + 子窗格紧凑水平条。
- **命名工作空间仅支持 Edge 式多窗打开，不支持原地热切换**：对非浏览器的通用桌面应用框架而言，强制每个工作空间开独立 OS 窗口会增加桌面与显存开销，故采用默认原地热切换 + 可选新窗打开的单活模型。
- **在垂直栏/菜单/搜索浮层中手写独立输入与快捷键渲染**：会导致 IME、拼音搜索、改键同步与窄宽降级再次分裂，故强制复用 `SearchBox`、`ShortcutHint`、`OverlaySurface` 与 `ContextMenu` 既有原语。

## Consequences

- `unbound-workspace`、`unbound-widgets`、`unbound-app` 与 `unbound-ui` 将按三期渐进演进：一期落地内核模型（色彩组 + 垂直栏布局策略 + 标准右键菜单与 `ShortcutHint` 接入），二期落地垂直标签栏视觉控件、悬停亚克力展开、主轴镜像实时拆窗/Dock 与左上角标签操作搜索浮层，三期落地命名工作空间管理器、单活切换/新窗打开、版本化快照协议与 Showcase 交互示例。
- 所有新增滚动区域与可恢复布局偏好必须遵循 ADR-0062 显式声明持久化策略，所有交互验收必须经由 `VirtualDesktopHarness` 与真实指针命中链路完成（遵守反作弊端到端 UX 质检红线）。

## Revision Addendum（Spec #1143：领域正名、Edge 垂直栏精修、慢拖成组与三态休眠规范）

为彻底消除底层单窗布局树与面向用户命名工作区的术语歧义，并将垂直标签栏交互、慢拖自动成组、顶层双入口作用域与后台休眠沉淀为可验证不变量，对本 ADR 作出如下正式修订：

1. **领域正名（`WindowLayout` vs `Workspace`）**：
   - 原底层单窗口分屏/标签布局引擎正式正名为 **`WindowLayout`**（`unbound_workspace::WindowLayout`），在过渡期内保留 `pub type Workspace = WindowLayout;` 类型别名以确保现有下游调用零破坏编译。
   - 面向用户的 Edge 式命名布局集合正式扶正为 **`Workspace`**（`unbound_workspace::spaces::Workspace`，根重导出为 `NamedWorkspace` / `WorkspaceSpace`），进程级管理器正名为 **`WorkspaceManager`**（`WorkspaceSpaceManager`），标识与图标分别提供 `WorkspaceId` / `WorkspaceIcon` 正名。

2. **全局单活与三态休眠状态机（`Active` / `WarmSuspended` / `ColdSnapshot`）**：
   - 严格维持**每窗单工作区**与**全进程单活**：请求已在另一窗口打开的工作区统一返回 `FocusExistingWindow(WindowId)`，杜绝跨窗双写。
   - 命名工作区实行三态生命周期（`WorkspaceHibernationState`）：
     - **`Active(WindowId)`**：当前挂载在目标窗口运行并参与布局与渲染；
     - **`WarmSuspended`**：从窗口切走或副窗挂起时立即进入内存热缓存（默认上限 `DEFAULT_WARM_SUSPENDED_LRU_CAPACITY = 3`），保留轻量 `WindowLayout`、`ClosedTabHistory` 与 `content_snapshots` 以支持毫秒级 `WarmResumed`，同时立即派发 `WorkspaceLifecycleTransition::Suspended` 钩子供宿主释放重型纹理或暂停后台任务；
     - **`ColdSnapshot`**：从未打开或超出 `LRU = 3` 被淘汰（派发 `EvictedToColdSnapshot`）的工作区仅保留纯数据版本化快照（`WorkspaceSpacesSnapshot`），零运行时布局实例、零后台帧布局与渲染、严守 ADR-0062 零磁盘 I/O，再次切入时触发 `ColdHydrated` 懒激活。

3. **Edge 风格垂直标签栏视觉精修与窗口顶层双入口唯一性**：
   - **窗口顶层 Chrome 双入口不变量**：左上角 `v` 标签操作菜单（`TabActionsFlyout`）与命名工作区切换药丸（`WorkspaceSpacesFlyout`，`workspace_switcher_pill_key`）严格归属**窗口顶层 Chrome**、每窗唯一；水平/垂直多窗格分屏子窗格与嵌套工作台严禁重复绘制顶层双入口。标签搜索（`Ctrl+Shift+A`）聚合当前工作区全部窗格并支持跨窗格激活聚焦。
   - **视觉与防抖不变量**：右上角提供固定/取消固定切换按钮（`Unpin` / `Pin`），停靠态支持经 `transparent_background` 省略不透明实底透出底层云母并保留右侧 `1px` 分割线，左上角 `v` 按钮常态无实心灰底、仅悬停或焦点态呈现交互底色；顶部固定标签网格下方绘制 `1px` 水平分割线；`+ New Tab`（右侧附 `Ctrl+T` 提示）配备双态 `1px` 分割线（未溢出紧跟末标签、溢出吸底固定）；未固定 `48dp` 窄图标条由 `VerticalTabStripHoverState` 驱动 **`120ms` 悬停展开应用内亚克力浮层 / `200ms` 移出收起**，且在右键菜单、`ColorGroupEditorPopover`、`TabActionsFlyout`、`WorkspaceSpacesFlyout` 或拖拽会话打开时强制 `locked_by_overlay = true` 绝不塌陷；垂直标签栏滚轮与 `ScrollChanged` 经 `VerticalTabStripLayout::apply_wheel_scroll` 联动滚动。

4. **标签色彩组（`TabColorGroup`）9 色对齐、慢拖 `400ms` 自动成组与整组停靠**：
   - 内置 **9 色 Fluent 2 语义色盘**（`TabGroupColor::rgba(dark_mode)`），标签栏组色、慢拖预览环与 `ColorGroupEditorPopoverWidget` 色板 1:1 精确对齐；水平栏使用 `2px` 组色线，垂直栏使用左侧 `3px` 组色条、紧凑组头药丸及右侧 `+`（组内新建）/`✎`（内联编辑）快捷按钮。
   - **慢拖自动成组状态机（`SlowDragGroupStateMachine`）**：将非固定普通标签沿主轴（水平 X / 垂直 Y 镜像）划分为 **`25%` 前置重排 / `50%` 中心成组热区 / `25%` 后置重排**；停留 `< 400ms` 仅触发重排不误成组，满 `400ms` 显示 `2px` 组色轮廓预览环（`group_merge_preview`），松手自动新建色彩组并**立即弹出 `ColorGroupEditorPopoverWidget`**（支持命名、9 色切换、`Ungroup`、`Close Group`、`Enter` 确认与 `Esc` 保留默认）；右键新建色彩组同样自动弹出该气泡；固定标签双向免疫成组。
   - **整组实时拖拽与四边停靠**：拖动色彩组标题头药丸支持同栏整组重排、垂直栏横向偏离超 `36dp` 实时拆窗、拖入他窗标签栏整组合入及拖向四边内容区形成独立分屏窗格。
