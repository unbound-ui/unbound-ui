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
