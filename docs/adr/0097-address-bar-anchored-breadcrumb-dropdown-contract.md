# ADR-0097：AddressBar 内置锚定式面包屑下拉浮层契约

- **状态**：已采纳
- **关联**：ADR-0024（双模 `AddressBar` 契约）

## 决策

将面包屑的根箭头（`RootChevron`）、各段子目录箭头（`SegmentChevron`）与溢出按钮（`OverflowButton`）触发的下拉菜单下沉为 `AddressBar` 控件内置的锚定式浮层（`BreadcrumbDropdownAnchor` / `BreadcrumbDropdownItem` / `BreadcrumbDropdownLayout`），并配套提供 `address_bar_owns_node` 子热区归属判定辅助函数。宿主仅需响应既有 `RootChevronDropdown` / `SubfolderMenuRequested` 请求填充条目并消费 `BreadcrumbDropdownItemSelected` 导航事件，不再在宿主侧手拼外部浮层或手工估算锚点坐标。

## 权衡与后果

- **备选方案**：保持由宿主自行渲染外部 `Popover` 弹层。该方案在多窗格布局、高 DPI 坐标对齐、箭头展开态旋转/高亮反馈、滚轮滚动与 `↑/↓/Enter/Esc` 键盘导航上均需每个宿主重复实现，极易与 `AddressBar` 自身失焦和裁剪状态脱节。
- **后果**：`AddressBar` 成为开箱即用的完整双模导航控件，展开态箭头使用等图元数的向下折线维持 24 态恒定图元数不变量，且完全向后兼容既有 `RootChevronDropdown` / `SubfolderMenuRequested` 事件签名。
