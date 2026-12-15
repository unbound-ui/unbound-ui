# ADR-0125：通用排序布局覆盖层、无损调和与跨重启持久化协议

- **状态**：已采纳（2026-12-14）
- **关联工单**：`unbound-ui/unbound-ui#1697`（父 Spec）、`#1711`、`#1712`、`#1713`、`#1714`、`#1715`
- **关联 ADR**：ADR-0026（WinUI 3 Parity 像素基线）、ADR-0062（UI 状态持久化与零磁盘 I/O）、ADR-0078（单色 `FluentIcon` 规范）、ADR-0079（模块化设置侧栏三段式分区）、ADR-0118（四级 `UiStateScope` 与 `PersistedUiStateSnapshot` 演进）

## 背景

在引入本决策之前，`unbound-ui` 的主导航视图（`NavigationView`）、设置中心侧边栏（`unbound-settings`）以及常见高频列表与栏位（`ColumnHeaderBar`、`ListBox`、`Toolbar`）均只支持开发者静态声明的条目顺序，既无法由终端用户拖拽重排，也无法在导航与设置侧栏中自行插入分隔线或创建自定义分组来组织高频入口。

更关键的是，即便单个控件各自实现局部排序状态，也面临四个系统性风险：
1. 按数组下标持久化在版本升级增删业务条目时极易整体错位；
2. 将设置侧栏排序写入 `SettingsState` 而将其他控件写入 `PersistedUiStateSnapshot` 会造成双真源漂移；
3. 在核心层直接写本地配置文件会破坏 ADR-0062 零磁盘 I/O 红线；
4. 在静态未拖拽态引入常驻拖拽手柄或工具条按钮会破坏 ADR-0026 WinUI 3 Parity 视觉基线。

## 决策

### 1. 双层纯数据布局覆盖层模型（`unbound-widgets::reorder`）

在 `unbound-widgets::reorder` 中建立零渲染依赖、零磁盘 I/O 的共享排序内核，按控件复杂度提供双层纯数据覆盖层，并通过统一联合体 `PersistedReorderLayout` 序列化：

- **层级/分组覆盖层 `ReorderLayoutOverlay`**（面向 `NavigationView`、`unbound-settings` 侧边栏及未来树形导航控件）：
  - `ReorderNode::ItemRef(String)`：业务条目稳定键引用；
  - `ReorderNode::UserSeparator { id }`：用户自定义分隔线（键位于 `user_sep:{n}` 单调命名空间）；
  - `ReorderNode::UserGroup { id, title, kind: SectionHeader | Collapsible, collapsed, children }`：用户自定义分组（键位于 `user_grp:{n}` 单调命名空间；“新建分组”默认 `UserGroupKind::Collapsible`，解散分组时必须将子项安全退回父级原位，绝不丢失业务项）。
- **一维排序覆盖层 `LinearOrderOverlay`**（面向 `ColumnHeaderBar`、`ListBox`、`Toolbar`）：
  - `LinearOrderNode::ItemRef(String)` 与可选 `LinearOrderNode::UserSeparator { id }`。

### 2. 零破坏稳定 ID 锚定与无损调和（Layout Reconcile）

- **稳定键派生**：为 `NavigationViewItemHeader`、`NavigationViewItemSeparator`、`ColumnHeaderSpec` 与 `ListBoxItem` 增加可选 `persist_id` 与链式构造器，不破坏既有构造函数。未显式提供时按确定性规则派生（业务项用 `"item:{id}"`、`SettingsModuleId` 用 `id.as_str()`、列头/列表项用标题/标签并在重名时按出现序追加 `#2`、`#3` 消歧）；用户节点始终隔离在 `user_sep:{n}` 与 `user_grp:{n}` 命名空间。
- **无损调和四条不变量**：
  1. 源码新增、未出现在旧快照中的业务项按声明顺序自动追加至原父级或顶层末尾，绝不丢失；
  2. 源码已移除或暂时卸载的业务项在渲染投影中静默跳过，**导出快照时原样保留孤立引用**（插件重装后自动归位）；
  3. 快照中重复出现的业务 ID 仅保留首次出现；
  4. 渲染投影自动折叠首尾及连续孤儿分隔线。

### 3. 嵌套深度硬限与水合安全清洗

- **深度硬限**：`NavigationView` 用户自定义分组最多 **2 层**（`NAV_MAX_USER_GROUP_DEPTH = 2`）；`Settings` 侧边栏用户自定义分组硬限 **1 层**（`SETTINGS_MAX_USER_GROUP_DEPTH = 1`）。
- **水合静默清洗（`sanitize_reorder_overlay` / `sanitize_linear_overlay` / `sanitize_persisted_reorder_layout`）**：
  - 超限嵌套分组自动将子项平铺提级至合法父级，严禁丢失任何业务项；
  - 检测并阻断同祖先分组 ID 的环形引用；
  - 单容器用户自定义节点（分组 + 分隔线）上限硬限 `MAX_USER_NODES_PER_CONTAINER = 128`（截断超额用户节点同时保留其内部业务项）；
  - 剥离标题控制字符，空/全空白标题回退默认本地化标题（核心层英文默认 `"New Group"`，上层按 locale 注入）。

### 4. 单一真源快照协议、运行时托管与门面可选落盘

- **`PersistedUiStateSnapshot::reorder_layouts`**：维持 `PERSISTED_UI_STATE_SCHEMA_VERSION = 1` 向后兼容，新增一级强类型字段：
  ```rust
  #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
  pub reorder_layouts: BTreeMap<PersistKey, PersistedReorderLayout>,
  ```
  所有支持持久化的控件排序布局（包括设置侧边栏）一律收口于此字段，**严禁写入 `SettingsState`**，彻底杜绝双真源。
- **四级 `UiStateScope` 托管与脏标三件套（`ReorderLayoutStore`）**：
  - `WidgetStateStore` 按 `Ephemeral` / `Scoped` / `Session` / `Persistent` 四级作用域托管排序布局，并与 `release_scope(scope_id)`（`Scoped` 级联 GC）及帧末卸载（`Ephemeral` 与 `Preview` 回收）自动联动。
  - `WidgetStateStore` 与 `AppRuntime` 统一暴露脏标三件套：`is_persisted_reorder_dirty()`、`take_persisted_reorder_dirty()`、`persisted_reorder_revision()`。
  - **Preview vs Commit 隔离**：拖拽 Preview 期仅更新瞬态 `previews`，不写入作用域存储、不置脏标、不递增 `revision`；`Esc` 取消仅丢弃 Preview；水合（`hydrate_persisted_ui_state`）自动清洗且绝不置脏、绝不递增 `revision`；仅在 `Persistent` 作用域实际 Commit 或 Reset 发生值变化时置脏并递增 `revision`。
  - **孤立键零丢失与作用域隔离**：`export_persisted_ui_state()` 仅导出 `UiStateScope::Persistent` 条目，完整保留已水合但本会话未挂载的孤立 `PersistKey`，且绝不泄漏 `Ephemeral` / `Scoped` / `Session` 与 `Preview`。
- **ADR-0062 零磁盘 I/O 与门面适配器 `JsonUiStateStore`**：
  - `unbound-widgets`、`unbound-app` 与 `unbound-settings` 保持严格零磁盘 I/O；
  - 在 `unbound-ui` 门面层提供可选 `JsonUiStateStore`（对齐 `JsonSettingsStore` 风格），支持冷启动缺省/损坏 JSON 安全回退与同目录临时文件 + `rename` 原子写入。

### 5. 交互契约与控件默认开关矩阵

- **静态零视觉侵入（ADR-0026）**：开启排序时静态默认态不渲染常驻拖拽手柄或常驻新增按钮，守住全部既有 WinUI 3 Parity 像素基线。
- **交互与无障碍**：`4dp` 位移阈值仲裁点击 vs 拖拽；进入 Preview 态后渲染 `2px Token::PRIMARY` 插入指示线、`25%/50%/25%` 分组落点分区与半透明 Ghost 预览；进入滚动容器首尾 `24dp` 热点区平滑触发边缘自动滚动；右键菜单严格使用 ADR-0078 单色 `FluentIcon` 并配合 `EditCore` 零模态内联重命名；聚焦时激活 `REORDERABLE_ITEM` 上下文并响应 `REORDER_MOVE_{UP,DOWN,TOP,BOTTOM}`，保持焦点跟随。
- **控件默认开关与作用域矩阵**：

| 控件 | 优先级 | 默认开关 | 默认 `UiStateScope` / `PersistKey` | 形态与热区边界 |
| --- | --- | --- | --- | --- |
| `NavigationView` | P0 | `allow_reorder = true` | `Persistent("nav/main/layout")`（支持前缀与覆写） | `Left` 完整分组/分隔线；`LeftCompact` 同级排序；`Top` 主区水平排序；底栏内部互换；内置 `Settings` 不可拖删 |
| `unbound-settings` 侧边栏 | P0 | `allow_reorder = true` | `Persistent("settings/sidebar/layout")` | 主滚动区跨 `Experience`/`App`/`System` 自由重排与 1 层可折叠分组；`Footer` 锚定 `<= 2` 项仅内部互换 |
| `ColumnHeaderBar` | P1 | `allow_column_reorder = true` | `Session`（传入 `PersistKey` 即持久化） | 右边缘 `8px` 调宽 > 列尾过滤 > 列主体 `4dp` 水平拖拽 > 点击排序 |
| `Toolbar` | P1 | `allow_reorder = true` | `Session`（传入 `PersistKey` 即持久化） | 仅非 `pinned_right` 主区项与分隔线水平拖拽 |
| `ListBox` | P1 | `allow_reorder = false`（显式 opt-in） | 由调用方声明；设置页 `MirrorRule` 列表默认开启 | 保护静态下拉/只读选项列表与既有测试基线 |

## 硬约束与不变量

1. **零磁盘 I/O 红线（ADR-0062）**：核心层仅通过纯内存 `PersistedUiStateSnapshot` 交换状态；可选 JSON 落盘仅允许存在于 `unbound-ui` 门面层。
2. **Preview vs Commit 隔离（ADR-0118）**：Preview 期、`Esc` 取消与快照水合绝不置脏标、绝不递增 `persisted_reorder_revision`。
3. **单一真源与作用域隔离**：所有控件排序与自定义分组/分隔线状态统一落于 `PersistedUiStateSnapshot::reorder_layouts`，`SettingsState` 不存副本；非 `Persistent` 作用域绝不泄漏进快照。
4. **业务项零丢失与防环**：解散分组、水合平铺超限嵌套、截断超额用户节点及源码增删业务项均不得丢失现有业务项，且严禁环形引用。
5. **WinUI 3 Parity 零回归（ADR-0026）**：静态未拖拽态零新增常驻视觉图元。

## 已否决方案及原因

1. **否决「仅为 `NavigationView` 构建私有排序模型」**：会导致设置侧栏、`ColumnHeaderBar`、`ListBox`、`Toolbar` 重复实现拖拽、清洗与无损调和逻辑。
2. **否决「将排序布局写入 `PersistedUiStateSnapshot::extensions` 弱类型 JSON 或另存 `SettingsState`」**：缺乏编译期强类型约束，且会造成双真源漂移。
3. **否决「在 `unbound-app` 核心层直接读写配置文件」**：直接违反 ADR-0062 零磁盘 I/O 红线。
4. **否决「按数组下标 `usize` 持久化顺序」**：软件升级增删任意业务项即导致全盘错位。
5. **否决「无限深度嵌套分组与 `ListBox` 全局默认开启排序」**：无限嵌套会引发窄轨缩进溢出与栈风险；`ListBox` 全局默认开启会误伤静态选项列表与既有测试。

## 范围之外（Out of Scope）

- `TreeView`、`Pivot`、`TagInput`、`Accordion` 等 P2 控件的拖拽排序实现（底层 `reorder` 协议保持通用可扩展，后续按需接入）。
- 修改既有 `Tabs`、`VerticalTabStrip`、`Dock` 的工作区标签拖拽与会话持久化架构（ADR-0050 / ADR-0067 / ADR-0072）。
- 与 ADR-0122（`unbound_widgets::reorderable_list` 卡片抓手槽位容器原语，5.0dp 抓手阈值）的正交分工：本 ADR 的 `unbound_widgets::reorder` 聚焦跨控件通用布局覆盖层（含用户分组/分隔线）、无损调和与跨重启持久化协议（4.0dp 阈值），两者在 `unbound_widgets` 根模块分别导出且互不替代。
