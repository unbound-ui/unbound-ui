# 0122：正交可重排卡片容器原语、抓手槽位复用与稳定业务 ID 跟焦契约（承接 ADR-0051 / ADR-0060 / ADR-0079 / ADR-0109 / ADR-0113 / ADR-0114 / ADR-0119）

- **Status**: accepted

`unbound-ui` 设置中心（ADR-0079 / ADR-0114）与通用卡片族（`Card`、`SettingsCard`、`SettingsExpander`）此前缺少通用的可拖拽与键盘排序容器原语：业务页（如 URL 镜像重写规则列表）被迫在展开体内堆砌「上移/下移」按钮，既打断心流又破坏 Win11 设置展开体的视觉节奏；同时 `virtual_views.rs` 中仅存在无输入/视觉/无障碍实现的 `ReorderableListState` 空壳占位。

本 ADR 固化正交可重排卡片容器原语 `ReorderableListController` / `ReorderHandleSlotWidget` 与声明式封装 `SettingsCardGroup::reorderable` 的架构边界、像素级抓手槽位复用规则、进程级拖拽互斥锁与稳定业务 ID 键盘排序契约。

## 关键架构裁决

1. **容器正交性不变量（严禁污染基础卡片描述符）**：
   - 重排状态机（`ReorderableListController`）、抓手控件（`ReorderHandleSlotWidget`）、`2px` 强调色插入线（`ReorderInsertionLineWidget`）与顶层 Overlay 紧凑幽灵条（`ReorderGhostBarWidget`）全部收敛在独立模块 `unbound_widgets::reorderable_list` 中，取代 `virtual_views.rs` 旧空壳。
   - `unbound_app::settings::SettingsCardGroup::reorderable`（及 `SettingsSection::reorderable`）通过声明式包装器零侵入包裹任意 `SettingsCard`、`SettingsExpander` 或自定义卡片，不向 `CardDesc`、`SettingsCardDesc`、`SettingsExpanderDesc` 注入任何重排字段。

2. **复用左侧 `dx = 17px` 图标槽位，死守 `59px` 左基线与 `3px` 卡距**：
   - 不在卡片最左侧新增独立抓手列，而是将 `ReorderHandleSlotWidget` 直接挂载至既有 `dx = 17px`、`24×20px` 前置图标槽位（配合 `18px` 槽位间距，`17 + 24 + 18 = 59px` 正文左基线与静态设置卡完全齐平，同节卡距保持 `3px`）。
   - 无图标卡片在静息态下以低对比（`0.45`）常驻六点抓手（`FluentIcon::DragHandle`），悬停/聚焦/抓起时提亮至 `1.0`；带图标卡片在静息态正常呈现原 `SettingsIconSlot`，悬停/聚焦/抓起时在同槽位平滑切换为六点抓手。
   - 抓手槽位设置 `stop_pointer_bubble()`，将指针拖拽热区严格隔离于 `24×20px` 抓手内，绝不与 `SettingsExpander` 头卡展开点击或正文文本选择冲突。

3. **进程级拖拽互斥锁 `ActiveDragKind::ItemReorder` 与 Overlay 紧凑幽灵条**：
   - 在 `unbound_workspace::ActiveDragKind` 新增 `ItemReorder { window_id, list_id, item_id }`，并接入 `DragSessionArbitrator` 与 `AppContext` / `AppRuntime`（越过 `5.0dp` 起拖阈值后加锁，期间屏蔽工作区停靠与中键自动滚动；`Esc`、右键、`PointerCancel` 与窗口失焦均自动释放锁并无损回滚）。
   - 拖拽期间不提前破坏原列表或展开卡编辑草稿，通过 `ViewBuilder::overlay_layer`（`OverlayKind::Tooltip`，`portal_root()`，非抢焦）在顶层 Overlay 渲染 `44px` 高紧凑幽灵条与 `2px` 强调色插入线，完整逃逸滚动容器或展开卡的 `NodeFlags::CLIP` 裁切。

4. **统一快捷键管线（`"ReorderableItem"`）、稳定业务 ID 跟焦、`BringIntoView` 与 `LiveRegion`**：
   - 每个可重排条目的外层 `FocusScope` 与左侧抓手 `FocusNode` 均声明 `shortcut_context = "ReorderableItem"`，接入 ADR-0119 Step 2.8 `WidgetInputEvent::Command` 管线处理 `REORDER_MOVE_UP/DOWN/TOP/BOTTOM`（默认 `Ctrl+Shift+Up/Down/Home/End`，支持 `KeymapOverrides` 动态重绑定），同时在抓手上支持 `Space` 拾起/放下、方向键/`Home`/`End` 步进与 `Escape` 取消回滚。
   - 所有条目作用域键、抓手焦点键与包装器键均由 `(list_key, stable_item_id)` 确定性派生，严禁使用列表索引。任意重排完成后强制保持焦点锚定于该稳定业务 ID、触发 `ctx.request_bring_into_view(target_focus)` 自动滚入安全视口，并经列表级 AccessKit `Role::Status` + `Live::Polite` 节点播报最新 1-based 位置。

## Considered Options

- **在 `SettingsCard` / `SettingsExpander` 描述符内直接内置拖拽字段**：破坏基础容器正交性并与 `ActiveDragKind` 进程级仲裁耦合，故否决。
- **为抓手新增独立最左侧列**：挤占 `17px` 槽位并破坏 `59px` 左基线，导致可重排卡与静态设置卡参差错位，故否决。
- **整卡空白区直接拖拽**：与折叠卡点击展开、内部控件交互及文本选择冲突，故否决。
- **按列表索引派生焦点键**：重排后焦点留在原索引位置导致焦点漂移，违反无障碍连续性，故否决。

## Consequences

- 下游设置页（如 `#1665` URL 镜像重写规则列表）只需在 `State` 中持有 `ReorderableListController`，在 `view()` 调用 `SettingsCardGroup::reorderable(...)` 并在 `reduce()` 调用 `reduce_reorderable_list_event(...)`，即可零样板获得完整的拖拽排序、键盘排序、动态改键、稳定跟焦、自动滚入视口与读屏播报能力。
- 原 `virtual_views::ReorderableListState` 升级并迁移至 `reorderable_list` 模块，保留公开重导出以确保全仓零破坏。
