---
id: 2026-12-18-tree-view-deep-indent-2d-scroll-and-split-double-click
kind: behavioral
crates:
  - unbound-widgets
  - unbound-app
  - unbound-ui
adrs:
  - "0062"
summary: 为 TreeView 新增封顶压缩缩进策略（TreeIndentPolicy::CappedCompressed）、极端深度 O(1) 内存安全与引导线视口裁剪、CJK 全角宽字符行宽估算、水平自动跟随原语（ensure_row_horizontally_visible）、运行时 2D 横向滚动全链路及行标签截断状态查询 API；为 SplitPane 与可折叠分栏新增分隔条双击自定义回调原语（on_handle_double_click）。
verification:
  - cargo fmt --all -- --check
  - just gate-check
  - cargo clippy --no-deps -p unbound-widgets -p unbound-app -p unbound-ui --all-targets -- -D warnings
  - cargo check -p showcase --bin showcase
  - cargo nextest run --no-tests=fail -p unbound-widgets -E 'test(tree_view) | test(split_pane)'
  - cargo nextest run --no-tests=fail -p unbound-app --test integration_b -E 'test(tree_view_horizontal_scroll) | test(collapsible_split_pane)'
---

## 变更摘要

- **`unbound-widgets` — `TreeView` 深层级压缩缩进、O(1) 内存安全、CJK 测宽与水平自动跟随（#2177）**：
  - 新增 `TreeIndentPolicy`（默认 `Linear` 保持 100% 兼容，新增 `CappedCompressed` 封顶压缩缩进策略并在超深层级渲染紧凑 `L<depth>` 深度徽章）；
  - 移除单行图元容器按 `depth` 线性预分配，并对缩进引导线执行水平视口裁剪，确保极端深度（如 `depth = 16_380`）下每行保持 O(1) 内存与图元上界；
  - 修复 CJK 与全角宽字符行宽估算偏窄问题，覆盖主标签、多色分段标签、尾部徽章与副文本；
  - 新增 `TreeViewState::ensure_row_horizontally_visible` 水平自动跟随原语（含非有限视口宽防御）及行标签截断状态查询/写入方法（`is_row_label_truncated` / `set_row_label_truncated` / `replace_truncated_row_labels` / `clear_truncated_row_labels`）。
- **`unbound-widgets` & `unbound-app` — `SplitPane` 分隔条双击自定义回调原语（#2178）**：
  - 为 `SplitPane`、`ViewBuilder::split_pane` 及可折叠分栏选项新增可选 `on_handle_double_click` 回调；注册后双击分隔条调用自定义回调并跳过默认 `0.5` 均分复位，未注册时严格保留既有默认复位与提交行为。
- **`unbound-app` — 运行时树形视图 2D 横向滚动全链路与截断状态暴露（#2179）**：
  - `TreeViewSpec` 新增 `scroll_x` 与 `content_width` 字段；
  - `ViewBuilder::tree_view` 同步二维滚轮与 `Shift+Wheel` 水平滚动增量（沿用增量水位机制，不覆盖程序化水平滚动），并同步行标签截断状态至 `TreeViewState`；
  - `emit_tree_view` 在开启 `horizontal_scroll` 且内容超宽时注册显式 `ScrollPersistence::Ephemeral` 双向 `ScrollableArea`（遵守 ADR-0062）并发射横向滚动条，`horizontal_scroll = false` 时严格保持单轴纵向行为零回归；
  - `shape_tree_row_label` 在开启 `horizontal_scroll` 时按真实文本宽度塑形并应用 `scroll_x` 偏移（消除深层级 `avail_width <= 0` 字形消失），并通过 `AppContext::is_tree_row_label_truncated`、`ViewBuilder::is_tree_row_label_truncated`、`AppRuntime::is_tree_row_label_truncated` 与 `TreeViewState::is_row_label_truncated` 向调用方暴露行标签截断状态。

## 迁移步骤

1. **默认 100% 向后兼容，无需强制改动现有调用方**：`TreeIndentPolicy` 默认为 `Linear`、`TreeViewDesc::horizontal_scroll` 默认为 `false`、`on_handle_double_click` 默认为 `None`，直接升级依赖即可保持既有布局、像素与交互零回归。
2. **需要支持深层级树视图与长节点名的调用方**：可在 `TreeViewDesc` 上链式启用 `.with_horizontal_scroll(true).with_indent_policy(TreeIndentPolicy::CappedCompressed)`，按需调用 `TreeViewState::ensure_row_horizontally_visible` 水平定位目标行，并通过 `is_tree_row_label_truncated` / `TreeViewState::is_row_label_truncated` 仅在标签真正截断或溢出视口时展示完整名称提示。
3. **需要自定义分栏分隔条双击语义的调用方**：可在 `SplitPane` 或可折叠分栏选项上挂载 `.on_handle_double_click(...)` 回调替代默认的 `0.5` 均分复位。
4. **直接构造 `TreeViewSpec` 的调用方（仅限底层运行时扩展）**：需补齐新增的 `scroll_x: f32` 与 `content_width: f32` 字段（普通应用经由 `ViewBuilder::tree_view` 调用不受影响）。
