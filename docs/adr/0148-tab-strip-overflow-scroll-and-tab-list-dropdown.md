# ADR-0148: 标签栏最小可读宽度提升、溢出左右滚动按钮与左端常驻标签搜索下拉

- **状态**：已采纳
- **日期**：2026-12-19

## 背景

在 `ShellChrome` 卡片视觉（左侧留白 `12px` + 图标 `16px` + 间距 `8px` + 关闭钮 `24px` + 右留白约 `8px` ≈ `68px`）下，原 `DEFAULT_TAB_MIN_WIDTH = 100.0` / `TAB_MIN_WIDTH = 100.0` 仅留出约 `32px` 文字区，中文标题极易被截断成单字加省略号（如 `应...`）。同时，原窄分屏溢出按钮（`overflow_button_rect`）仅在溢出时显示且复用与右侧 `+ | v` 相同的 `ChevronDown` 图标，既导致双向下箭头语义撞车，也缺少 Windows Terminal 风格的 `<` / `>` 左右滚动按钮。

## 决策

1. **提高默认最小标签宽度至 `140.0`**：同步将 `DEFAULT_TAB_MIN_WIDTH` 与 `TAB_MIN_WIDTH` 由 `100.0` 提升至 `140.0`，确保中文标题在触发溢出前保持约 4–5 个字符的可读空间。
2. **左端常驻「搜索/选择标签页」下拉按钮（`workspace_tab_list_node`）**：
   - 置于标签条最左端（使用 `FluentIcon::Search`），与右端 `+ | v`（`FluentIcon::ChevronDown`）物理隔离并消除图标撞车。
   - 点击弹出紧凑锚定版 `TabActionsFlyout`（`tab_list_only_when_empty = true`）：空查询时仅列出当前标签组全部已打开标签（支持点击切换与键盘导航）；输入查询词后自动展开最近关闭与其他工作空间检索结果。
   - 保留 `workspace_tab_overflow_node` 作为 `workspace_tab_list_node` 的别名，移除原右侧冗余裸 `v` 溢出按钮（`overflow_button_rect` 恒为 `None`）。
3. **溢出态补齐 `<` / `>` 左右滚动按钮**：
   - 仅在 `is_overflowing == true` 时在可视区两侧渲染紧凑 `24px` `<`（`ChevronLeft`）与 `>`（`ChevronRight`）滚动按钮。
   - 点击按当前 `effective_tab_width` 步进滚动；到达边界时置灰禁用但保留按钮占位，防止标签条抖动。

## 权衡

- **牺牲少量横向空间换取常驻直达入口与稳定可读性**：标签条左侧常驻 `28px` 搜索按钮及更早触发溢出滚动，但在标签数量众多时可一键搜索/点选直达，且与 Windows Terminal 的 `<` / `>` 顺序浏览体验互补。

## 修订记录（2026-12-21，#2570）

1. **入口图标统一升级为 `FluentIcon::ChevronDown`**：水平标签栏左端与垂直标签栏顶部的综合 Tab 管理器入口按钮统一采用单色 `FluentIcon::ChevronDown`（取代原 `FluentIcon::Search`）。由于入口物理位于最左端且 `show_add_dropdown` 默认关闭，不再与右端 `+ | v` 发生视觉撞车，亦无需新增图集字形。
2. **零兼容层移除紧凑模式**：删除 `TabActionsFlyoutState.tab_list_only_when_empty` 字段及对应空查询隐藏分支，点击水平/垂直入口按钮与触发 `Ctrl+Shift+A`（`builtin_commands::TAB_SEARCH`）统一锚定弹出完整综合 `TabActionsFlyout`（含顶区快捷操作、带动态快捷键提示的搜索框、可折叠分组、非固定标签行内 `×` 关闭钮与最近关闭相对时间）。
3. **新增默认开启的可隐藏开关 `show_tab_list_button: bool`**：在 `WorkspaceShellConfig` 新增 `pub show_tab_list_button: bool`（`Default` 为 `true`），并下沉至 `WorkspaceTabStripLayout::compute`、`compute_fused_title_bar_layout*` 与 `VerticalTabStripLayout::compute`。设为 `false` 时彻底释放对应 UI 入口按钮槽位，但保留 `TAB_SEARCH`（`Ctrl+Shift+A`）快捷键呼出能力。
4. **垂直标签栏双态入口布局**：
   - **展开态**：`tab_list_button_rect`（`28×28`）置于顶槽左侧，与右侧 `pin_toggle_button_rect` 左右对称，不新增垂直行高；只要 `show_top_slot`、`show_tab_list_button` 或 `show_pin_toggle` 任一开启即渲染顶槽。
   - **`48dp` 折叠态**：在顶部居中预留 `28×28` 紧凑入口按钮，点击锚定该按钮矩形打开完整综合浮层并锁定 `locked_by_overlay = true`，避免悬停展开态塌陷。

## 修订记录（2026-12-23，#2738）

1. **`TabsDesc`（`TabViewStyle::ShellChrome`）对齐 ADR-0148**：为直接挂载 `TabsDesc` 的宿主（如融合标题栏与分屏窗格水平标签条）补齐 `show_tab_list_button`（最左端常驻 `28px` `FluentIcon::ChevronDown`，锚定派发 `TabViewEvent::TabListDropdownClicked` 与 `AppContext::take_tab_list_dropdown_request`）以及 `show_overflow_scroll_buttons`（溢出态可视区两侧 `24px` `ChevronLeft` / `ChevronRight`，边界禁用态保留占位防抖动，点击由运行时直接步进滚动 `TabsState`）。
2. **双 `ChevronDown` 语义区分**：当宿主同时启用左端全部标签列表下拉与右端 `+ | v` 新建选项下拉时，两者分别通过物理位置（最左端独立 `28px` 槽位 vs 尾随 `+` 附着分体）与无障碍名称（`"Search tabs"` vs `"New tab options"`）明确区分，互不干扰。
