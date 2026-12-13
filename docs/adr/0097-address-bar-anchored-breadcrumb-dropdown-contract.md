# ADR-0097：AddressBar 内置锚定式面包屑下拉浮层契约

- **状态**：已采纳（2026-12 修订：补充内置瞬态搜索框与独立 Footer 契约）
- **关联**：ADR-0024（双模 `AddressBar` 契约）、ADR-0060（统一浮层表面通道与 `ZBand` 不变量）、ADR-0064（统一搜索框与 `SearchMatcher`）、ADR-0087（桌面焦点树与显式 `TextInputMode`）

## 决策

1. **内置锚定式下拉浮层**：将面包屑的根箭头（`RootChevron`）、各段子目录箭头（`SegmentChevron`）与溢出按钮（`OverflowButton`）触发的下拉菜单下沉为 `AddressBar` 控件内置的锚定式浮层（`BreadcrumbDropdownAnchor` / `BreadcrumbDropdownItem` / `BreadcrumbDropdownLayout`），并配套提供 `address_bar_owns_node` 子热区归属判定辅助函数。宿主仅需响应既有 `RootChevronDropdown` / `SubfolderMenuRequested` 请求填充条目并消费 `BreadcrumbDropdownItemSelected` 导航事件，不再在宿主侧手拼外部浮层或手工估算锚点坐标。
2. **默认隐藏、按任意键即时展开的内嵌瞬态搜索框**：
   - 面包屑下拉初次打开时，顶部内嵌搜索框默认隐藏（`search_box_rect == None`，不占行高），保持轻量目录菜单形态；
   - 按下任意可打印字符、触发 IME 预编辑（`TextInputEvent::ImePreedit` / `ImeCommit`）或按下 `Ctrl+F` 时，立即在面包屑下拉顶部展开基于 `TextEditState` 隔离输入法的内嵌搜索框（按 ADR-0087 对子节点 `AddressBarHitKind::BreadcrumbDropdownSearchBox` 显式声明 `TextInputMode::Active`），并吞入首字符；
   - 过滤与排序复用 `unbound_text::search::SearchMatcher`（默认跟随 `global_pinyin_config()`，支持全拼、6 套双拼、首字母、连接符容错与模糊子序列），通过 `build_highlight_spans` 高亮命中字符区间；点击或回车必须回传原始 `breadcrumb_dropdown_items` 的 `index` 与 `path`；无匹配时展示独立空状态提示；
   - `Backspace` / `Ctrl+Backspace` 删空搜索词时自动重新隐藏搜索框并恢复全量列表；`Esc` 严格执行两段退栈（IME 组合态优先取消预编辑 → 搜索框展开或有词时先清空并隐藏搜索框、保留下拉展开 → 再次按 `Esc` 关闭下拉）；关闭下拉或外部失焦时自动清空瞬态搜索词、收起搜索框与二级快捷键浮层并归还焦点。
3. **独立底部 Footer 与二级立体键帽快捷键浮层**：
   - 在 `AddressBarDesc` 提供独立字段 `breadcrumb_dropdown_footer: Option<InputDropdownFooter>` 及构建器 `with_breadcrumb_dropdown_footer`，与编辑态历史/补全下拉的 `dropdown_footer` 彻底解耦；
   - 复用 `InputDropdownFooter` 左侧提示文案 + 右侧 `28px` `FluentIcon::Keyboard` 悬停按钮，通过独立 `NestedHoverPopoverState` 与 `OverlaySurface::nested_popover` 弹出零闪烁二级立体键帽快捷键浮层，且与 `address_bar_owns_node` / `owns_popup_point` / `outside_dismiss` 保持一致的节点与命中归属。

## 权衡与后果

- **备选方案**：
  - 保持由宿主自行渲染外部 `Popover` 弹层：在多窗格布局、高 DPI 坐标对齐、箭头展开态旋转/高亮反馈、滚轮滚动与 `↑/↓/Enter/Esc` 键盘导航上均需每个宿主重复实现，极易与 `AddressBar` 自身失焦和裁剪状态脱节。
  - 与编辑态 `dropdown_footer` 共用字段：编辑态历史下拉与面包屑目录导航下拉的提示文案与快捷键清单完全不同，共用会引发文案错乱与状态耦合。
  - 删空搜索词后保持搜索框常驻：会破坏面包屑下拉“默认隐藏、键入即搜”的轻量瞬态体验。
- **后果**：`AddressBar` 成为开箱即用的完整双模导航控件，展开态箭头使用等图元数的向下折线维持 24 态恒定图元数不变量，完全向后兼容既有 `RootChevronDropdown` / `SubfolderMenuRequested` / `compute_breadcrumb_dropdown_layout` 签名，同时为所有宿主统一提供全拼/双拼即搜即滤与快捷键发现能力。
