# ADR-0139: DevTools 屏幕几何穿透拾取、TreeView 增强与顶栏 Tabs 迁移

- **状态**：已接受（Accepted）
- **日期**：2026-12-17
- **关联工单**：`#2041`（子工单 `#2042`、`#2043`、`#2044`、`#2045`）；`#2170`（子工单 `#2173` 紧凑 `ShellChrome` 顶栏升级）
- **关联 ADR**：
  - **重申与延续**：`ADR-0024`（`TreeView` 默认 `Standard (36px)` 行高契约）、`ADR-0062`（框架零磁盘 I/O 与 `ScrollPersistence::Ephemeral`）、`ADR-0071`（静止零空转与按需重绘）、`ADR-0074` / `ADR-0075` / `ADR-0077` / `ADR-0080`（`UiWorld` 零污染、`DEBUG_LAYER` 与 `DEVTOOLS_KEY_BASE` 键空间隔离）、`ADR-0078`（单色 `FluentIcon` 边界）

---

## 1. 背景与动机

在 F12 DevTools 演进至 5 个顶层面板（`Elements`、`Console`、`Performance`、`Frame`、`VRAM`）后，以下三处架构缺口逐渐成为日常调试体验与组件一致性的瓶颈：

1. **滚动容器内拾取错位**：`Elements` 检视器原本直接读取 `UiWorld` 的静态布局矩形（`LayoutRect`），未叠加祖先 `ScrollView` 的滚动偏移与嵌套裁剪交集，导致 `ScrollView` 内滚动后的元素无法准确高亮或拾取，且滚出视口的元素会产生悬浮越界框。
2. **DevTools 树形列表手写分叉**：`Elements` / `VRAM` / `Frame` 三个面板各自维护手写树形行循环，缺少通用水平溢出滚动、展开并滚动定位（`reveal_node`）、紧凑密度档位（`TreeViewDensity::Dense`）与级联右键子菜单复用。
3. **顶栏面板切换条手写且不可裁剪**：顶部 5 面板工具栏长期手绘矩形按钮，窄屏下缺少 `Adaptive` 宽度策略与水平滚轮溢出滚动，也不支持临时关闭不需要的面板或通过 `+` 菜单按需重新打开。

---

## 2. 核心架构决策

### 2.1 `NodeScreenGeometry` 与 `ScrollView` 穿透拾取（`#2042`）

- 引入 `NodeScreenGeometry`（`world_rect: Rect` + `visible_clip: Option<Rect>`）作为节点在屏幕空间的统一几何真源，在布局后按祖先链累加 `ScrollView` 偏移并求嵌套视口裁剪矩形的交集。
- `Elements` 悬停/选中高亮与 `PickElement` 命中测试一律消费 `NodeScreenGeometry`：盒模型覆盖层绑定 `visible_clip` 裁剪，完全滚出视口（交集为空）的节点直接跳过发射，杜绝悬浮越界标牌。
- 严格不改变 `RawNodeDesc` 的 `Pod` ABI 布局，且零写入宿主 `UiWorld`。

### 2.2 `TreeView` 增强、紧凑密度与级联上下文菜单（`#2043` / `#2044`）

- **默认配置零回归（ADR-0024）**：`TreeViewDesc` 默认密度保持 `TreeViewDensity::Standard`（行高 `36px`），现有应用侧 `TreeView` 零视觉/布局变化。
- **紧凑密度（`TreeViewDensity::Dense`）**：为 DevTools 提供 `22px` 紧凑行高、`14px` 缩进步长与水平内容宽度量，接入统一 `ScrollableArea` 双轴滚动与 `reveal_node`（展开祖先链并自动滚动至视口内）。
- **级联右键菜单**：通过 `DevToolsWidgetAdapter` 统一发射 `Elements` / `VRAM` / `Frame` 树形行与级联上下文子菜单，全部命中热区、无障碍节点与焦点指令确定性重映射至 `DEVTOOLS_KEY_BASE` 与 `DEBUG_LAYER`。

### 2.3 顶栏面板条迁移至 `tabs.rs` 紧凑 `ShellChrome` 与 `+` 面板勾选菜单（`#2045` / `#2173`）

- **单源组件迁移与紧凑 `ShellChrome` 契约**：通过 `DevToolsWidgetAdapter::emit_panel_tabs` 将 DevTools 顶栏迁移至 `unbound_widgets::tabs`（`TabViewStyle::ShellChrome` + `with_shell_bottom_divider(true)` + `TabWidthMode::Adaptive { min_width: 72.0, max_width: 144.0 }`，工具栏宽度 `< 280px` 时收紧至 `min_width: 56.0`），锁定 `DEVTOOLS_TOOLBAR_HEIGHT = 36.0` 零高度膨胀；紧凑高度下保留 `4.0px` 顶部留白（激活卡片高 `32.0px`）并与顶栏底边贴齐；保留 `Console` 未读错误/告警角标（窄屏优雅降级）与顶栏横向/纵向滚轮水平溢出滚动。暂不开 Tab 拖拽重排。
- **底板对比度、底线衔接与二级 Pivot 边界**：DevTools 顶部工具栏底板采用 `Token::SURFACE_SUNKEN`，确保亮/暗色模式下 `Token::CHROME_SURFACE` 激活标签卡片均有清晰视觉阶梯；`panel_tabs_rect` 纵向占满 `toolbar_rect.origin.y .. toolbar_rect.max().y`，工具栏在标签区左右两侧补齐 `1px Token::DIVIDER` 底线并与标签区内部 `shell_bottom_divider` 无缝衔接，绕过激活标签与左右 `8px` 外凹圆角避免底线贯穿或外凹角悬空。详情区底部二级 Pivot 标签栏（「样式 / 无障碍 / 事件」）保持下划线式不变。
- **最少 1 面板不变量与关闭回退**：`DevToolsState::open_panels` 维护当前打开的顶层面板有序集合，至少保留 1 个可见面板；仅剩 1 项时隐藏该 Tab 的关闭按钮（`closable = false`）并在 `+` 菜单中置灰禁选；关闭当前激活面板时自动切换至相邻存活面板（优先右侧同索引，否则左侧）。
- **末位 `+` 菜单与双窗键盘闭环**：末位 `+` 按钮接入 `DevToolsOverlayMenuKind::PanelAddMenu`，弹出原生勾选 `MenuDesc` 列出全部 5 个面板（含单色 `FluentIcon` 与勾选态），纳入 `close_all_devtools_menus`、点击外部关闭及停靠/独立双窗键盘会话闭环（`↑`/`↓`/`Enter`/`Esc` 与焦点归还）；`PrimaryMod+[` / `]` 仅在当前打开面板间循环。
- **键空间与容器热区隔离**：`emit_panel_tabs` 将 `tab_item_node`、`tab_close_node`、`tab_add_node` 在 `sub_hits`、`sub_a11y`、`a11y.active_descendant` 与 `focus_emits` 中全部确定性重映射至 `DEVTOOLS_KEY_BASE`，并显式清除容器兜底热区 `out.hit = None`。
- **`DevToolsLayoutSnapshot` 零破坏扩展**：新增 `open_panels: Vec<DevToolsPanel>` 与 `active_panel: DevToolsPanel` 并提供 `Default` 实现，保证下游零破坏升级，同时恪守 `ADR-0062` 框架层零磁盘 I/O 与 `ADR-0071` 静止零空转（`DevToolsState::is_animating()` 同步检查 `panel_tabs_state.is_animating()`）。

---

## 3. 后果与护栏

- **收益**：`Elements` 拾取在复杂嵌套滚动场景下像素级精准；DevTools 树形与顶栏全部收口到原生 `unbound-widgets` 组件管线，消除重复绘制代码；开发者可按需裁剪顶栏可见面板并在窄屏无缝水平滚动。
- **自动化护栏**：
  - 跨主题键空间/图层/Z 序测试：覆盖全部 5 个面板及打开的 `+` 菜单与级联菜单，断言 100% `hit`/`sub_hits`/`sub_a11y`/`focus_emits` 满足 `is_devtools_key()`、`DEBUG_LAYER` 与 `DEVTOOLS_PANEL_Z_BASE..=DEVTOOLS_PANEL_Z_MAX`，且零容器兜底热区泄露。
  - `ADR-0071` 静止零空转测试：断言静止态及面板切换/关闭/重开后 `!state.is_animating()`。
  - `ADR-0024` 默认配置零回归测试：断言 `TreeViewDesc::new(...)` 默认 `TreeViewDensity::Standard` 且行高 `36.0`。
