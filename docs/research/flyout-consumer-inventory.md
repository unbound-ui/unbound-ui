# `unbound-ui` 与 `dunting` 全量弹窗与下拉消费方盘点及统一 `Flyout` 迁移差异

> **调研基准快照（一手源码核验）**
> - `unbound-ui`：`origin/main` @ `cba79d8`（`crates/unbound-widgets/src/*`、`crates/unbound-app/src/*`）
> - `dunting`：`main` @ `86c03355`（`src/*`）
> - **关联工单**：`unbound-ui/unbound-ui#1096`

---

## 1. 核心结论速览

1. **材质管线出现“两张皮”断层**：`unbound-widgets` 底层已有 10+ 个浮层控件迁入 `SurfaceChrome(SurfaceRole::Overlay / Panel)`（ADR-0085），但 `unbound-app` 供声明式业务使用的两大高频外壳 `ViewBuilder::acrylic_flyout` / `floating_acrylic_column`（`crates/unbound-app/src/lib.rs:9573-9678`）以及 `ViewBuilder::modal_scrim` / `modal` / `alert_dialog`（`crates/unbound-app/src/lib.rs:9201-9252`、`crates/unbound-app/src/dialogs.rs:1497,1691`）仍走旧式 `WidgetSpec::AcrylicBackdrop` 或硬编码 `Token::OVERLAY_BG` / `SURFACE_RAISED`，**完全绕过全局 `SurfaceStyle`（`Acrylic`/`Solid`/`Translucent`/`Flat`）与系统透明策略**。这导致 `dunting` 业务侧 **0 处直接接入 `SurfaceChrome`**。
2. **高度与定位普遍硬编码，缺乏“内容自适应 + 视口钳制”统一外壳**：`ViewBuilder::popover`（`crates/unbound-app/src/lib.rs:8363-8404`）要求调用方预先给定固定 `size: Vec2`，缺乏内容自适应测量、标准 Header/Footer 槽位与内置贴边滚动；`dunting` 被迫在 20+ 处弹窗各自手写高度公式与 `overlay_layer` 样板，引发诸如**快捷键速查 HUD 与预览设置弹窗在任意内容量下均纵向撑满视口**（`src/查看器/覆盖层宿主.rs:110-140`、`src/查看器/设置弹窗.rs:857-866`）、**标签栏 `+` 菜单硬编码 `x = 160.0, y = 42.0`**（`src/外壳/工作区/标签与右键命中.rs:42-47`）等典型缺陷。
3. **常驻锚点与 `OverlayManager::prune_anchors` 存在生命周期冲突**：`dunting` 多处业务弹层（标签栏 `+` 菜单、全局菜单、快捷键速查、任务快捷浮层）被迫采用“自锚定”黑魔法（`OverlayEntry::popover(key, self_card_key, rect)`），并在源码注释中明确记录原因：若锚定常驻顶栏按钮，动作关闭菜单后旧条目仍残留在浮层栈导致下次点击被判为外部点击而打不开（`src/外壳/工作区/标签与右键命中.rs:34-36`、`src/外壳/扩展与运维/全局菜单与外观.rs:260-262`、`src/查看器/覆盖层宿主.rs:8515-8517`）。
4. **跨屏原生窗口（`SyncNativePopup`）已是 10 处业务弹层的硬依赖**：`dunting` 有 10 处 `OverlayEntry::popover(...).with_prefer_native_popup(true)` 消费方（覆盖标签栏 `+`、列筛选、卡片元信息、密度弹层、扁平高级选项、分组设置/导出、任务快捷浮层等），统一 `Flyout` 必须将 `prefer_native_popup` 与 `SyncNativePopup`（`crates/unbound-app/src/lib.rs:19301-19356`）保留为底座一等能力。

---

## 2. `unbound-ui` 内置浮层/下拉控件全量盘点

### 2.1 `unbound-widgets` 控件对比矩阵

| 控件 | 源码路径与行号 | 底板材质（是否走 `SurfaceChrome`） | 圆角 / 描边 / 阴影 | Padding | Header / Footer | 滚动条 | 定位方式 | 键盘焦点 / 轻关闭契约 |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **`Popup`** | `crates/unbound-widgets/src/popup.rs:18-32,132-200` | **否**；手绘 `outlined(Token::OVERLAY_BG, CARD_BORDER)`，无背板模糊 | `8.0px` / `1px CARD_BORDER` / `0.0px`（无阴影） | `12px` 水平、`10px` 垂直 | 固定内嵌 `title`（`22px`）+ 分隔线 + `body`，无 Footer | 无 | 调用方传绝对 `desc.rect`（非锚定） | `focusable: true`（绘制 `focus_ring`），**未接入 `OverlayEntry` / 轻关闭**，仅作 24 态静态对等展示原语 |
| **`Popover`** | `crates/unbound-widgets/src/popover.rs:23-27,136-189` | **是**；`SurfaceChrome::overlay`（`:149-154`），`backdrop_blur <= 0` 或 disabled 降级 `Solid` | `8.0px` / `1px` / `24.0px`；可选 `8px` 指向箭头（`:158-166`） | **无内置 padding**（纯外壳，由子元素自理） | 无 | 无 | `place_anchored_popup_detailed`（`:82-89`），支持 `Placement` 翻转与视口钳制 | `focusable: false`；返回 `OverlayEntry::popover`（`light_dismiss = true`, `escape_closes = true`）；命中层 `PORTAL_LAYER` |
| **`InputDropdown`** | `crates/unbound-widgets/src/input_dropdown.rs:30-57,588-625,868-879,1000-1035` | **是**；一级列表与二级快捷键浮层均走 `SurfaceChrome::overlay`（`:1008-1014`, `:870-875`） | 一级 `8.0px` / `1px FLYOUT_STROKE` / `ACRYLIC_OVERLAY_SHADOW`；二级 `8.0px` / `16.0px` | 一级 `4.0px`；二级 `10.0px` | 无 Header；内置可选 **`36px` Footer**（说明文案 + `28px` 键盘图标按钮，悬停触发 `OverlaySurface::nested_popover`） | 内置 `FixedRowVirtualWindow` + `ScrollPersistence::Ephemeral`（`:1021-1028`） | `place_anchored_popup_detailed`（`Placement::BottomStart`；二级 `Placement::TopEnd`） | 焦点保留在宿主输入框；支持键盘上下导航与二级悬停零闪烁闭环；`OverlaySurface::popover` 通道 |
| **`Select`** | `crates/unbound-widgets/src/select.rs:31-41,259-317,553-626` | 展开浮层**委托 `MenuDesc`**（间接走 `SurfaceChrome::overlay`）；收起框为 `4px` `CONTROL_FILL` | 触发框 `4.0px` / `1px CONTROL_STROKE`；弹层继承 `Menu`（`8.0px` / `18.0px`） | 继承 `Menu`（`4.0px`），行高 `37.0px` | 无（`searchable` 模式通过 `filtered_menu` 过滤，无独立内置 Footer） | 继承 `Menu` 按需 `OverlayScrollbar`（`Ephemeral`） | `place_combo_popup`（选中项对齐触发框），超视口高回退 `place_adaptive_popup`（`:276-297`） | `Up/Down` 移动高亮、`Enter` 确认、`Escape` 取消并关闭；返回 `Menu` 的 `OverlayEntry::menu` |
| **`Combobox`** | `crates/unbound-widgets/src/combobox.rs:644-680` | **是**；`SurfaceChrome::overlay`（`:652-657`） | `COMBO_POPUP_RADIUS`（`8.0px`） / `ACRYLIC_OVERLAY_SHADOW` | `COMBO_ROW_INSET` / `COMBO_PADDING` | 无 | 内置虚拟切片 + `ScrollableArea(Ephemeral)`（`:659-678`） | 调用方传 `popup: Rect`（配 `OverlaySurface::menu`） | 输入框保焦 + `Up/Down/Enter/Escape`；`OverlayKind::Menu` 轻关闭 |
| **`Menu`** | `crates/unbound-widgets/src/menu.rs:39-100,1948-2000,2413-2444` | **是**；`SurfaceChrome::overlay`（`:1957-1962`） | `8.0px` / `1px` / `18.0px`（`MENU_SHADOW`）；行高亮胶囊 `4.0px` | `MENU_PANEL_PADDING = 4.0px`；常规项高 `37px` / 右键菜单 `32px` | 支持 Win11 24H2 **顶部 `48px` 横向快捷操作栏**（`quick_actions`，`:1975-2000`）；无 Footer | 内容溢出时按需发射 `emit_scrollbar` + `ScrollableArea(Ephemeral)`（`:2415-2435`） | 调用方通过 `MenuDesc.rect` 指定；子菜单由 `place_submenu_rect` 级联定位（`overlays.rs:299-300`） | `focusable: false`（子项 `Role::MenuItem`/`Role::Slider` 可聚焦）；支持保活勾选/分段/滑块项（`keep_open`）；`OverlayEntry::menu` 轻关闭 |
| **`ContextMenu`** | `crates/unbound-widgets/src/context_menu.rs:19-104,191-235` | 渲染完全委托 `Menu`（**是**，`SurfaceChrome::overlay`） | 同 `Menu` | 同 `Menu`（`CONTEXT_MENU_ITEM_HEIGHT = 32px`） | 同 `Menu`（支持 `quick_actions` 与懒加载子菜单） | 同 `Menu` | `place_adaptive_popup` 锚定点击点（`:17`） | 单会话 `SessionToken` + 8 类收敛解散原因（`Escape/ClickOutside/Activated/Scroll/FocusLost/DockMutation/Replaced/HostGone`）+ `return_focus` 恢复 |
| **`CommandBarFlyout`** | `crates/unbound-widgets/src/command_bar_flyout.rs:18-20,150-238` | **否**；手绘 `outlined(Token::OVERLAY_BG, CARD_BORDER, shadow=4.0)`（`:150-162`） | `8.0px` / `1px CARD_BORDER` / `4.0px` | 固定 `pad = 4.0px`，图标槽 `32×32px` + 竖分隔线 + `更多` 按钮 | 无（单行迷你工具条） | 无 | 调用方传绝对 `desc.rect` | `hit` 落在 `BUTTON_LAYER`（非 `PORTAL_LAYER`），`focusable: true`，**未接入 `OverlayEntry` / 轻关闭** |
| **`TabActionsFlyout`** | `crates/unbound-widgets/src/tab_actions_flyout.rs:47-63,685-725,803-805` | **是**；经 `AnchoredFlyoutFrame::build_popover_surface` 走 `SurfaceChrome::overlay`（`overlay.rs:898-910`） | `8.0px` / `1px` / `ACRYLIC_OVERLAY_SHADOW` | `8.0px`（`TAB_ACTIONS_FLYOUT_PADDING`） | 顶区动作行（`32px/行`）+ 分隔线 + 内嵌 `SearchBox`（`32px`）；无 Footer | 内置 `FixedRowVirtualWindow` + `ScrollableArea(Ephemeral)` | `AnchoredFlyoutFrame::place_adaptive`（`Placement::BottomStart`） | 完整焦点流转 + 内嵌 `SearchBox` 四段式 `Esc` + `OverlaySurface::popover` 轻关闭 |
| **`WorkspaceSpacesFlyout`** | `crates/unbound-widgets/src/workspace_spaces_flyout.rs:30-46,406-466` | **是**；经 `AnchoredFlyoutFrame::build_popover_surface` 走 `SurfaceChrome::overlay`（`:406-408`） | `8.0px` / `1px` / `ACRYLIC_OVERLAY_SHADOW` | `8.0px` | 顶部 `30px` Header（标题 + 计数）+ 底部 `36px` Footer（`New workspace`）+ 内联新建/编辑区（`124px`） | 内置 `FixedRowVirtualWindow` + `register_popup_ephemeral_scroll`（`:457-464`） | `AnchoredFlyoutFrame::place_adaptive` | `OverlaySurface::popover` + `PORTAL_LAYER` 命中 + 内联编辑焦点 |
| **`Tooltip`** | `crates/unbound-widgets/src/tooltip.rs:42-66,1349-1409` | **否**；手绘 `PrimType::Shadow` + `surface(OVERLAY_BG)` + `Border(CARD_BORDER)`（`:1357-1381`） | `4.0px`（`ControlCornerRadius`） / `1px CARD_BORDER` / `8.0px` | 非对称 WinUI 默认 `9, 6, 9, 8`（左/上/右/下） | 无（支持正文 + 一等 `ShortcutHint` 徽章或富展示子内容） | 无 | `place_tooltip_in_window` 自动翻转与视口安全边距钳制 | **强制鼠标穿透（`hit: None`, `sub_hits.clear()`）且 `focusable: false`**；`OverlayEntry::tooltip`（`escape_closes = false`，`400ms` 延迟 + `300ms` 预热） |
| **`Drawer`** | `crates/unbound-widgets/src/drawer.rs:36-39,175-212,231-272` | **是**；`SurfaceChrome::panel`（`:243-247`，`SurfaceRole::Panel` 而非 `Overlay`）+ 全屏 `Token::SCRIM` | 内侧 `8.0px` / `32.0px` 阴影；`backdrop_blur = 12.0` | 无内置 padding | 无 | 无 | 四边缘滑入（`Left/Right/Top/Bottom`），单标量弹簧 `openness: 0..1` | 模态语义：`MODAL_LAYER` + 全屏 `scrim` 吞事件 + `OverlayEntry::modal` 焦点陷阱；`dismissible` 控制 `Esc` 与遮罩关闭 |
| **`Modal`** | `crates/unbound-widgets/src/modal.rs:23-38,147-206,214-259,310-367` | **是**（widget 层）；`SurfaceChrome::overlay`（`:321-326`）+ `Token::SCRIM` | `8.0px` / `1px` / `40.0px`（`MODAL_SHADOW`） | Footer 水平 `24.0px`；支持 `Sm/Md/Lg/Xl/Full` 五档居中预设 | 标题栏（`44px` + 可选 `24px` 关闭叉号）+ 可选 Footer 操作栏（右对齐 `88×32px` 按钮） | 无内置 | 视口居中（`ModalSizePreset::resolve_centered_rect` 钳制 `vp - 32px`） | `MODAL_LAYER` + 全屏 `scrim` + `ModalFocus` 嵌套焦点陷阱栈（`FocusManager::set_trap` 与关闭恢复） |
| **`AlertDialog`** | `crates/unbound-widgets/src/alert_dialog.rs:457-485` | **是**（widget 层）；`SurfaceChrome::overlay` + `OverlaySurface(Modal)` | `8.0px` / `1px` / `DIALOG_SHADOW` | 标准对话框内边距 | 标题 + 正文 + 主/次确认按钮 | 无 | 视口居中 | `OverlayEntry::modal` + `scrim` 遮罩；确认/取消子控件可聚焦 |
| **其他内置浮层**（`HoverCard` / `SearchBox` / `AddressBar` / `TeachingTip` / `Popconfirm`） | `hover_card.rs:190`、`search_box.rs:2005-2016`、`address_bar.rs:4809,4935`、`teaching_tip.rs:221-245`、`popconfirm.rs:85-96` | `HoverCard` / `AddressBar` **已走 `SurfaceChrome::overlay`**；`SearchBox` 仍走旧 `acrylic_surface_primitives`；`TeachingTip` / `Popconfirm` 仍手绘 `outlined(OVERLAY_BG)` | 均 `8.0px` 圆角；阴影在 `18px–24px` 间不等 | 各自硬编码（`4px`–`12px`） | `SearchBox` / `AddressBar` 复用或仿写 `InputDropdown` Footer；`TeachingTip` 含尾标尖角+关闭+双按钮 | `SearchBox` / `AddressBar` 含 `Ephemeral` 虚拟滚动 | `HoverCard`/`SearchBox`/`AddressBar` 走锚定定位；`TeachingTip`/`Popconfirm` 由调用方传 `rect` | `HoverCard` 可交互悬停卡片；`TeachingTip`/`Popconfirm` 尚未接入 `OverlayEntry` |

### 2.2 `unbound-app` 声明式封装层与基础设施缺口

1. **声明式亚克力外壳未接 `SurfaceChrome`**（最严重断层）：
   - `ViewBuilder::acrylic_flyout`（`crates/unbound-app/src/lib.rs:9573-9604`）与 `ViewBuilder::floating_acrylic_row / floating_acrylic_column`（`crates/unbound-app/src/lib.rs:9607-9678`）均推送 `WidgetSpec::AcrylicBackdrop { preset, radius }`，其发射函数 `emit_acrylic_backdrop`（`crates/unbound-app/src/layout_pending/surfaces.rs:411-486`）**仅判断 `HighContrast || AcrylicPreset::Solid`，完全不读取 `SurfaceContext.style` 与 `system_transparency_enabled`**，且外框仍由 `RawNodeDesc::container().border(Token::FLYOUT_STROKE, 1.0)` + `shadow_blur` 硬编码。
2. **声明式模态封装同样绕过 `SurfaceChrome`**：
   - `ViewBuilder::modal_scrim`（`crates/unbound-app/src/lib.rs:9201-9252`）硬编码 `Token::SURFACE_RAISED` + `OUTLINE_STRONG` + `shadow_blur = 24.0`，且传入空 `focus_scope: Vec::new()`。
   - `ViewBuilder::alert_dialog` 与 `ViewBuilder::modal`（`crates/unbound-app/src/dialogs.rs:1469-1499, 1647-1695`）硬编码 `Token::OVERLAY_BG`，未复用 `unbound-widgets` 已迁完的 `SurfaceChrome::overlay`。
3. **跨屏原生弹出窗通道（`SyncNativePopup`）**：
   - `AppRuntime::sync_native_popups`（`crates/unbound-app/src/lib.rs:19301-19356`）遍历 `OverlayStack::visible_entries()`，当 `entry.bounds` 越出主窗口客户区 **或 `entry.prefer_native_popup == true`** 时，自动下发 `WindowCommand::SyncNativePopup { id, config }`（由 `window_runner.rs:1194` / `multi_window.rs:3791,4445` 承接；`OverlayKind::Tooltip` 自动设 `click_through = true`）。
4. **`OverlayManager` 锚点裁剪与轻关闭契约**：
   - `OverlayManager`（`crates/unbound-app/src/overlay_manager.rs:16-410`）统一管理 `OverlayStack` 与 `OverlayHub`，支持焦点无关的 `Escape` 链式穿透、外部点击级联轻关闭与 `prune_anchors`。但当调用方声明 `OverlayEntry::popover(overlay_key, persistent_anchor_key, rect)` 时，若仅由业务态隐藏而不显式调用关闭，或锚点在布局重建中瞬态消失，易产生旧条目残留或误裁剪（直接迫使 `dunting` 多处改用“自锚定”）。

---

## 3. `dunting` 业务弹窗与下拉消费方全量盘点

### 3.1 重点核心消费方详表

| 业务消费方 | 源码路径与行号 | 当前实现方式 | 现存缺陷与问题 | 迁移到统一 `Flyout` 所需能力 / 特殊例外 |
| :--- | :--- | :--- | :--- | :--- |
| **1. 查看器媒体信息面板** | `src/查看器/信息面板.rs:1258-1345`；调用点 `src/单图查看视图.rs:6666-6689` | `RawNodeDesc::container().absolute().portal_root()` + `floating_acrylic_column` + 手写拖拽柄顶栏 + `Divider` + `scroll_view_with` | 1. 绕过 `SurfaceChrome`（走 `AcrylicBackdrop`）；<br>2. 未注册 `OverlayEntry`（靠手写 `z_index` + `stop_pointer_bubble` 维护层级）；<br>3. 自定义自适应矩形公式 `计算自适应悬浮矩形` 与外部避让求解器耦合 | 需支持：**非模态常驻（不触发点击外部关闭）**、**标题栏拖拽重定位**、Header + 贴边滚动内容区、与避让求解器协同；属于 **可拖拽浮动面板变体**（`OverlayKind::WindowOverlay` 语义） |
| **2. 预览设置弹窗** | `src/查看器/设置弹窗.rs:857-866, 982-1065` | 手写全屏 `SCRIM(0.24)` 遮罩容器 + `view.overlay_layer(OverlayEntry::modal)` + `floating_acrylic_column` + 顶栏 + `scroll_view_with` + `settings_card_group` | 1. **纵向撑满视口**：`当前设置弹窗矩形` 固定 `高 = 视口高 - 顶 - 72dp`（`:863`），精简音频/PDF 模式下底部大片留白；<br>2. 绕过 `SurfaceChrome`；<br>3. 手写遮罩与 `OverlayEntry::modal(..., Vec::new())` 空焦点陷阱 | 需支持：**内容自适应高度 + 最大高度钳制（避让底栏 72dp）**、右侧锚定定位、可选轻量点击外部关闭遮罩（或 `Flyout` 轻关闭）、标准 Header + 贴边滚动区 |
| **3. 快捷键速查 HUD（双实现分裂）** | **实现 A（覆盖层宿主）**：`src/查看器/覆盖层宿主.rs:110-140, 8512-8605`<br>**实现 B（单图查看器）**：`src/单图查看视图.rs:6609-6663` | **实现 A**：`view.overlay_layer(自锚定 Popover)` + `floating_acrylic_column` + 顶栏（标题+模式徽标+关闭）+ 固定 `SearchBox` + 滚动分组列表<br>**实现 B**：裸 `RawNodeDesc::container().fill(SURFACE_RAISED).radius(10.0).opacity(0.95).z_index(46)`，无搜索框 | 1. **严重缺陷（撑满视口）**：实现 A 的 `当前快捷键速查矩形`（`:126-128`）在 `可用高 >= 160` 时无条件取 `高 = 可用高`（`视口高 - 96 - 72`），搜索筛选仅剩 1–2 条时面板依然拉满整屏；<br>2. **两套实现视觉与交互割裂**（实现 B 圆角 `10px`、无亚克力、未走 `overlay_layer`、无搜索过滤）；<br>3. 实现 A 被迫自锚定规避 `prune_anchors` | 合并为单一 `Flyout` 消费方；需支持：**Header（标题+徽标+关闭）+ 固定吸顶子区（`SearchBox`）+ 自适应高度可滚动主体** + 锚定右下角/避让底部浮岛 + 统一轻关闭 |
| **4. 地址栏下拉** | `src/文件浏览视图/导航与地址栏.rs:679-765` | 直接委托上游 `AddressBarDesc::with_dropdown_footer(InputDropdownFooter)`；内部已走 `InputDropdown`（`SurfaceChrome::overlay` + 二级快捷键 `nested_popover`） | 已基本对齐规范；仅需确保与 `Flyout` 的圆角/描边/阴影/材质 token 保持单一真源 | **保持专用组件**（与 `Flyout` 共享 `SurfaceChrome::overlay` 与 `AnchoredFlyoutFrame` 原语），无需强行用通用 `Flyout` 重写虚拟列表 |
| **5. 标签栏 `+` 新建下拉** | `src/外壳/工作区/标签与右键命中.rs:29-130` | `view.overlay_layer(自锚定 Popover + prefer_native_popup(true))` + `acrylic_flyout` + 手写顶栏 + `scroll_view_with` + 9 个 `ButtonDesc::list_item` | 1. **硬编码坐标**：`弹层x = 160.0, y = 42.0`（`:42,47`），未锚定真实 `+` 按钮矩形；<br>2. 手算高度 `56 + 9*36 + 24` 与滚动高 `弹层高 - 48`；<br>3. 被迫自锚定规避常驻按钮 `prune_anchors` bug（`:34-36`）；<br>4. 绕过 `SurfaceChrome` | 直接迁入统一 `Flyout`（或基于 `Menu`）：需支持 **真实锚点定位 + `prefer_native_popup(true)` 跨屏原生窗** + Header + 自适应高度 + 解决常驻触发器重复开关契约 |
| **6. 按钮下拉菜单族** | **命令栏 `+ 新建/排序/查看/更多`**：`src/文件浏览视图/菜单与浮层.rs:845-928`<br>**全局菜单**：`src/外壳/扩展与运维/全局菜单与外观.rs:250-285`<br>**导航树根节点 / 面包屑右键**：`src/文件浏览视图/菜单与浮层.rs:2344-2455` | 命令栏 4 菜单已走 `view.context_menu(MenuDesc::context_menu)`（`SurfaceChrome::overlay`）；但**全局菜单、导航树根节点菜单、面包屑菜单**仍手写 `overlay_layer + acrylic_flyout + ButtonDesc::list_item` | 1. 同一类按钮下拉分裂为 `context_menu` 与 `acrylic_flyout` 两套实现；<br>2. 全局菜单同样被迫自锚定（`:260-262`）；<br>3. 导航树与面包屑菜单硬编码固定高度（`292px`/`178px`）且绕过 `SurfaceChrome` | 纯动作/勾选列表类统一收口到 `Menu`/`ContextMenu`；含自定义头部或复选控件的下拉统一迁入 `Flyout` + `prefer_native_popup(true)` |
| **7. 快捷打标弹窗** | `src/文件浏览视图/菜单与浮层.rs:2555-2600`；输入同步 `src/外壳/事件归约/多格式扩展分发.rs:23-50` | `view.overlay_layer(Popover, 锚定虚拟视口)` + `acrylic_flyout` + 搜索输入 + 标签勾选列表 + 新建标签输入 | 1. 手算高度 `204 + len * 30` 且硬编码居中偏上 `y = 0.32 * h`；<br>2. 绕过 `SurfaceChrome`；<br>3. 依赖外部每帧轮询同步两个输入框文本（`同步快捷打标弹窗输入`）且用 `epoch` 拼键规避状态残留 | 直接迁入统一 `Flyout`（支持视口居中/锚定双模式、Header + 搜索/表单区 + 滚动勾选列表 + Footer + 焦点自动落入搜索框 + `Esc` 轻闭） |

### 3.2 `dunting` 其余业务浮层消费方全量补遗

| 消费方 | 源码路径与行号 | 当前外壳与材质 | 是否启用 `prefer_native_popup` | 迁移归类与主要问题 |
| :--- | :--- | :--- | :---: | :--- |
| **文件浏览多维筛选浮层** | `src/文件浏览视图/菜单与浮层.rs:931-964` | `overlay_layer(Popover)` + `acrylic_flyout` + `scroll_view_with` | 否 | 迁入 `Flyout`；硬编码 `388 × 496`，绕过 `SurfaceChrome` |
| **详情列筛选弹窗** | `src/文件浏览视图/菜单与浮层.rs:1486-1525` | `overlay_layer(Popover)` + `acrylic_flyout` | **是**（`:1495`） | 迁入 `Flyout`（保留 `prefer_native_popup`）；手写顶栏与高度 |
| **卡片元信息字段设置弹窗** | `src/文件浏览视图/菜单与浮层.rs:1875-1920` | `overlay_layer(Popover)` + `acrylic_flyout` | **是**（`:1890`） | 迁入 `Flyout`（保留 `prefer_native_popup`）；靠 `epoch` 规避旧条目 |
| **文件/批量重命名弹窗** | `src/文件浏览视图/菜单与浮层.rs:2130-2175` | `overlay_layer(Popover)` + **`CardDesc`**（非亚克力！） | 否 | 应迁入 `StandardModal` 或 `Flyout`；当前用 `Card` 充当浮层底板、材质不一致 |
| **新建文件夹三键弹窗** | `src/文件浏览视图/工作台增强.rs:511-550` | `overlay_layer(Popover)` + `acrylic_flyout(12, 8)` | 否 | 迁入 `Flyout`（或 `Modal`）；硬编码 `432 × 196` 居中 |
| **状态栏详情透视弹窗** | `src/文件浏览视图/工作台增强.rs:725-780` | `overlay_layer(Popover)` + `acrylic_flyout` + `scroll_view_with` | 否 | 迁入 `Flyout`；绕过 `SurfaceChrome` |
| **状态栏显示密度弹层** | `src/文件浏览视图/工作台增强.rs:930-1015` | `place_adaptive_popup(TopEnd)` + `overlay_layer(Popover)` + `acrylic_flyout(16, 12)` | **是**（`:996`） | 迁入 `Flyout`（保留 `prefer_native_popup` + `Placement::TopEnd` 锚定间距） |
| **扁平穿透高级选项弹窗** | `src/文件浏览视图/工作台增强.rs:1733-1810` | `overlay_layer(Popover)` + `acrylic_flyout(16, 12)` | **是**（`:1783`） | 迁入 `Flyout`（保留 `prefer_native_popup`）；绕过 `SurfaceChrome` |
| **文件浏览分组设置 / 导出弹窗** | `src/文件浏览视图/分组与轮播.rs:1945-1970, 2440-2465` | `overlay_layer(Popover)` + `acrylic_flyout` | **是**（`:1958, 2451`） | 迁入 `Flyout`（保留 `prefer_native_popup`）；按 Tab 手写死高度 `468/408/392` |
| **设置搜索下拉 + 二级快捷键浮层** | `src/设置与任务视图/设置视图.rs:1368-1392, 1545-1575` | 复用 `InputDropdownLayout` 计算，但渲染仍手写 `overlay_layer` + `acrylic_flyout` + `with_parent_overlay` | 否 | 应直接复用 `InputDropdown` 或迁入 `Flyout` 嵌套子层；当前未走 `SurfaceChrome` |
| **悬浮播控 5 弹层**（缩略图气泡 / 倍速 / 循环 / 音轨 / 音量） | `src/媒体/悬浮播控视图.rs:1014-1025, 1125-1145, 1247-1265, 1322-1340, 1565-1585` | 4 个走 `overlay_layer + acrylic_flyout`，缩略图气泡与胶囊菜单（`:1949-1960`）走裸 `RawNodeDesc::container` | 否 | 4 个交互弹层迁入 `Flyout`（锚定播控条上方 `Top`）；进度条预览气泡与胶囊菜单保留专用轻量化原语 |
| **历史面板浮层** | `src/历史面板视图.rs:317-335` | `overlay_layer(Popover)` + `acrylic_flyout` | 否 | 迁入 `Flyout`；绕过 `SurfaceChrome` |
| **任务与通知快捷浮层** | `src/设置与任务视图/任务与通知视图.rs:2175-2205` | `overlay_layer(自锚定 Popover + prefer_native_popup)` + `acrylic_flyout` | **是**（`:2191`） | 迁入 `Flyout`（保留 `prefer_native_popup` + 居中顶部锚定） |
| **Alt+拖拽上下文菜单** | `src/外壳/工作区/拖拽视觉与菜单.rs:1108-1130` | `overlay_layer(Popover)` + 裸 `RawNodeDesc::container().fill(SURFACE_RAISED).shadow(20, 6)` | 否 | 迁入 `Menu`/`ContextMenu` 或 `Flyout`；未走 `SurfaceChrome` |
| **即时过滤浮层条（HUD）** | `src/文件浏览视图/菜单与浮层.rs:1730-1775` | `overlay_layer(OverlayEntry::window_overlay)` + `floating_acrylic_row` | 否 | **特例（`WindowOverlay`）**：非模态常驻、不触发 light-dismiss，只需将 `floating_acrylic_row` 底层切到 `SurfaceChrome::overlay` |
| **后台小岛（胶囊 + 展开面板）** | `src/媒体/后台小岛视图.rs:766-776, 875-886` | `overlay_layer(Popover)` + 裸 `RawNodeDesc::container`（支持拖拽偏移） | 否 | 展开面板可迁入 `Flyout`，常驻胶囊与拖拽偏移保留 `WindowOverlay` 语义 |
| **通用模态弹窗 / 存储冲突 / 热键冲突** | `src/通用弹窗视图.rs:1-45`、`src/设置与任务视图/设置视图.rs:2065-2090`、`src/设置与任务视图/快捷键分区.rs:273-290` | 通用弹窗走 `StandardModal`/`StandardAlertDialog`；存储冲突走 `Popover + Card`；热键冲突手写 `sunken_box` 遮罩 | 否 | 统一收口至 `StandardModal`/`StandardAlertDialog`，并将 `dialogs.rs` 底层底板切到 `SurfaceChrome::overlay` |
| **缩放 OSD / 镜面速览 / 全局右键菜单** | `src/外壳/鼠标防抖与缩放.rs:687`、`src/文件浏览视图/镜面速览层.rs:1006`、`src/设置与任务视图/右键上下文菜单.rs:2303-2342` | 缩放 OSD 走 `ScaleOsd`（已走 `SurfaceChrome::overlay` + `Tooltip` 穿透）；右键菜单走 `view.context_menu`（已走 `SurfaceChrome::overlay`） | 否 | **无需迁入 `Flyout`**（各自属于穿透 OSD / 沉浸速览 / 多级级联右键菜单专责域） |

---

## 4. 统一 `Flyout` 底座的特性交集与边界划分

### 4.1 统一 `Flyout` 必须具备的核心能力交集

综合 `unbound-ui` 内置浮层与 `dunting` 25+ 业务消费方的实证需求，统一声明式 `Flyout`（`ViewBuilder::flyout` + 底层 `FlyoutDesc`）应收敛以下 7 项核心能力：

1. **单一材质真源（`SurfaceChrome::overlay`）**：彻底废弃 `WidgetSpec::AcrylicBackdrop` 直连路径，由 `SurfaceChrome::overlay` 统一解析 `SurfaceContext`（`Acrylic` / `Solid` / `Translucent` / `Flat` + `HighContrast` + `system_transparency_enabled`），统一默认圆角 `8.0px`、描边 `1.0px`、海拔阴影 `18–24px`，并保留 `SurfaceOverride` 逃生舱。
2. **两阶段内容自适应尺寸 + 视口安全区钳制**：支持 `min_width / max_width / max_height / viewport_insets`（如查看器底栏 `72dp` 安全区），依据内容自然高度收缩而非撑满视口，彻底根治快捷键速查与预览设置弹窗“拉满整屏”问题。
3. **标准槽位化布局（Header / Sticky Subheader / Scrollable Body / Footer）**：
   - 可选 `Header`（标题、徽标、右侧操作/关闭按钮 + 自动 `1px Divider`）；
   - 可选 `Sticky Subheader`（如快捷键速查的固定 `SearchBox`、快捷打标的搜索框）；
   - 自动 `ScrollableArea(ScrollPersistence::Ephemeral)` 贴边滚动主体（滚动条紧贴浮层右缘，内容区留右侧净空）；
   - 可选 `Footer`（操作按钮行或 `InputDropdownFooter` 提示栏）。
4. **双模式定位 + 嵌套子浮层**：支持锚定模式（复用 `place_adaptive_popup` / `AnchoredFlyoutFrame`，自动读取 `widget_rect(anchor_key)` 并支持 `Placement` 翻转）与视口相对定位模式（居中 / 右上 / 右下避让），并原生支持 `parent_overlay` 级联不误关（如设置搜索二级快捷键弹层）。
5. **跨屏原生窗口一等透传**：暴露 `prefer_native_popup: bool`（直接映射 `OverlayEntry::with_prefer_native_popup` → `SyncNativePopup`），无缝承接 `dunting` 现有 10 处跨屏原生弹层。
6. **修复常驻锚点生命周期与轻关闭契约**：解耦“几何定位锚点”与“生命周期裁剪锚点”（允许锚定常驻顶栏按钮并在业务关闭时立即出栈，不再因 `prune_anchors` 残留导致第二次点击被吞），统一 `ClickOutside` + `Escape` + `return_focus` 恢复。
7. **声明式外壳同步治理**：将 `ViewBuilder::acrylic_flyout` / `floating_acrylic_column` / `floating_acrylic_row` / `modal_scrim` / `dialogs.rs` 底层底板同步迁入 `SurfaceChrome`，作为旧消费方渐进迁移前的即刻材质统一垫片。

### 4.2 迁移边界矩阵：直接迁入 vs 共享原语 vs 保持独立

| 分层 | 涵盖控件与消费方 | 架构决策 | 原因说明 |
| :--- | :--- | :--- | :--- |
| **第一层：直接基于统一 `Flyout` 重构** | `Popover`、`TabActionsFlyout`、`WorkspaceSpacesFlyout`、`Popconfirm`；`dunting` 的预览设置弹窗、快捷键速查 HUD（合并双实现）、标签栏 `+` 菜单、快捷打标弹窗、全局菜单、多维/列筛选、卡片元信息、显示密度、扁平高级选项、分组设置/导出、新建文件夹、状态详情透视、历史面板、任务快捷浮层、悬浮播控 4 交互弹层 | **统一收口到 `Flyout`** | 全部属于轻关闭、单层/双层交互式浮层，共享材质、自适应高度、Header/Scroll/Footer、锚定防溢出与 `prefer_native_popup` 交集 |
| **第二层：共享原语（`SurfaceChrome` + `AnchoredFlyoutFrame` + `FixedRowVirtualWindow`），保留专用控件** | `Menu` / `ContextMenu`（含命令栏 4 下拉与全局右键菜单）、`Select` / `Combobox`、`InputDropdown`（含地址栏与设置搜索下拉）、`CommandBarFlyout`、`TeachingTip`、`HoverCard` | **保留领域控件，统一底层材质与定位原语** | `ContextMenu` 需多级级联、单会话 `SessionToken`、懒加载子菜单与保活滑块；`InputDropdown` 需宿主输入框保焦与虚拟行切片；`CommandBarFlyout` 为迷你横向图标条；`TeachingTip` 需指向尾标尖角；仅需将未迁的 `CommandBarFlyout`/`SearchBox`/`TeachingTip` 补齐 `SurfaceChrome::overlay` |
| **第三层：严格保持独立语义与宿主机制** | `Tooltip`、`ScaleOsd`（鼠标穿透无焦点）；`Modal` / `AlertDialog` / `Drawer`（全屏 `SCRIM` 遮罩 + 强焦点陷阱 `FocusManager::set_trap`）；`WindowOverlay` 常驻悬浮浮卡（查看器可拖拽信息面板、即时过滤条、后台小岛胶囊）；`SyncNativePopup`（平台跨屏弹出窗宿主） | **不合并为 `Flyout`，保持正交协议** | 交互契约本质互斥：`Tooltip`/`ScaleOsd` 禁止命中与聚焦；`Modal`/`Drawer` 禁止点击穿透并强锁 `Tab` 焦点；`WindowOverlay` 禁止外部点击轻关闭；`SyncNativePopup` 是 `OverlayStack` 之下的平台窗口承载体，为 `Flyout`/`Menu`/`Tooltip` 共同服务 |
