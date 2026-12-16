# 统一实时 Tab 拆窗跟随、Tab 栏精确选位、多窗标题栏整窗停靠与非阻塞关窗

- **Status**: accepted

ADR-0054 确立了浏览器式实时 Tab 拆窗与标签栏即时吸回模型，并在第 2 条中规定主/副窗标题栏空白区统一走 OS 原生 `drag_window()` 移动、废除标题栏拖回停靠。实际多窗使用中暴露出五类核心缺口：拆出真窗以默认激活模式弹出导致源窗丢失 Win32 鼠标捕获且未下发定向外框位移、Tab 子项未向运行时暴露真实矩形导致 Tab 栏候选矩形缺失而无法在 Tab 栏选位合并、屏幕命中探测未排除源窗导致标题栏拖动误触发 `"Cannot Dock Here"`、跨窗路由松手被丢弃导致整窗无法真正 Dock 合并，以及关窗销毁调用全局 `vkDeviceWaitIdle` 造成跨窗合并卡死。因此决定修订 ADR-0054 第 2 条，并将实时拆窗、Tab 栏精确选位、多窗标题栏整窗停靠与单窗围栏非阻塞销毁统一收口至框架单一权威链路（关联 Spec `#584`）。

## 关键架构裁决

1. **无激活拆窗跟随与试停期隐藏复用（Q1, Q5, Q8, Q11）**：
   - 拆出独立真窗采用无激活显示（Win32 `SW_SHOWNOACTIVATE`），鼠标捕获全程保留在源窗口不中断，避免 `WM_CAPTURECHANGED` 触发 `CaptureLost`。
   - 扩展 `WindowCommand::SetTargetOuterPosition` 支持定向目标窗口 ID，以及临时窗隐藏/复显/松手激活原语；由 `MultiWindowCoordinator` 实时同步拆出真窗外框位置（按起拖点击偏移零跳变锚定），直到最终松手未吸回时才激活该窗口。
   - 单 Tab 拆出活窗（以及 Spec `#1137` 纳入的单标签源窗）进入目标窗执行实时试停靠时，先隐藏挂起复用而非立即销毁 Swapchain，单次拖拽内再次拉出直接复显，松手提交或取消时再统一异步回收。
2. **Tab 子项真实矩形暴露与全层级 Tab 栏精确选位（Q4, Q10）**：
   - `tabs` 布局发射阶段向运行时注册每个 Tab 项的逻辑边界矩形，确保 `widget_rect(tab_item_node(...))` 返回准确几何。
   - 停靠命中与 `LiveTabDragSession` 均支持同窗跨 Tab 组与跨窗 Tab 栏直接命中 `DockDropKind::Reorder`（覆盖 Tab 条带、`+` 按钮左侧空白与 `±8dp` 垂直磁吸带，排除右侧系统窗口按钮区，输出精确 `insert_index` 与 `2px` 插入线），同时保留内容区上边缘 25% `Edge(Top)` 与面板中心「追加至末尾」兜底。
3. **多窗标题栏智能分流、Z 序自排除与整窗 Dock 权威提交（Q2, Q3, Q7, Q11）**：
   - **修订 ADR-0054 第 2 条**：仅剩 1 个存活窗口时，标题栏空白区走 OS 原生 `drag_window()` 保留系统贴边分屏；存在 `≥2` 个存活窗口时，所有窗口标题栏均走框架自驱动整窗停靠拖拽（废除旧版 `500ms` 悬停延迟与 `0.55` 半透明跟随）。
   - 多窗模式下拖动已最大化窗口标题栏越过 `4dp` 阈值时，自动还原为 `normal_bounds` 并按水平点击比例锚定；按 `Esc`/右键/系统中断时恢复原位置与最大化态。
   - 屏幕窗口命中测试与跨窗路由严格排除 `source_id`（及当前被拖活窗、幽灵窗、原生弹窗集合），杜绝自身分割与 `"Cannot Dock Here"` 误报。
   - （已由 Spec #1448 收口至 `LiveTabDragSession::begin_whole_window` 与 `MultiWindowWorkspaceHost`）：取消旧 `CrossWindowDragRoute` 与 `finish_cross_window_drag` 延迟提交路由，整窗拖拽打包语义统一为：单 Tab 窗扁平拆包为普通 Tab、单组多 Tab 窗拖入 Tab 栏/中心按序展平合入（拖入边缘形成独立分屏组）、含分屏布局窗拖入边缘保留分屏子树（拖入 Tab 栏/中心包装为嵌套工作台）。
4. **单窗围栏非阻塞关窗与拖拽同步按帧节流（Q6）**：
   - 窗口销毁阶段移除阻塞共享逻辑设备的全局 `vkDeviceWaitIdle`，改为仅等待该窗口自身 in-flight 帧围栏完成后销毁其 Swapchain 与 Surface。
   - 跨窗拖拽的几何广播与状态同步按帧合并节流，消除单次指针更新中对候选窗口命中快照的重复全量构建。

## 修订说明（Spec #1137）

基于多窗跨进程交互与嵌套/分屏拆窗的真实桌面验证结果，本 ADR 补充以下四项强制契约：

1. **彻底移除半透明 Dock 区域预览框，收口为无预览实时停靠**：
   - 废除并零兼容清退停靠路径中的 `DockArea` / `DockOverlayState`、`LivePreviewBorderWidget` 高亮边框与状态提示胶囊，由目标窗口真实工作区树直接执行实时试停靠呈现落点结果；视觉指示仅保留标签栏内 `2px` 主题色插入线与禁止态系统 `CursorKind::NotAllowed` 光标。
   - 试停靠命中严格绑定冻结的 `BaselineHitSnapshot` 并配置 `12dp` 退出滞回，同时按落点类型区分防掠过时长：标签栏 `0ms` 即时合入，四边分屏与 `Alt` 嵌套 `80ms` 稳定驻留后触发实时试停靠。
2. **确立 OS 顶层窗口 Z 序唯一权威与第三方窗不穿透短路**：
   - `MultiWindowCoordinator` 与 `WorkspaceDragCoordinator` 统一通过平台 Z 序探测获取指针下真实顶层窗口（Win32 顶到底扫描、Linux X11 `_NET_CLIENT_LIST_STACKING`），排除集合覆盖被拖源窗、拆出临时窗、幽灵窗、原生弹窗与不可命中窗。
   - 当 OS 返回第三方窗口（`ExternalWindow`）或桌面空白（`DesktopBlank`）时，直接短路为窗外自由空间，绝不穿透到被遮挡的自有窗口；返回自有窗（`AppWindow`）时锁定该唯一顶层窗口；Wayland 或无头环境返回 `Unsupported` 时，回退至进程内 **MRU（最近激活序）**。
3. **试停期隐藏复用覆盖单标签源窗与撤销栈洁净**：
   - 试停期隐藏复用机制从“拆出临时窗”扩展覆盖至“单标签源窗”：当单标签源窗被拖入另一窗口试停靠时同步隐藏复用（保留 Swapchain），移出立即复显，`Esc`/右键取消时原子回滚并恢复可见，仅在最终提交后统一关窗清理。
   - 试停期产生的一切临时拓扑变更与取消回滚严格保持撤销栈与关闭标签历史洁净，不遗留任何脏记录。
4. **嵌套/分屏子树拆窗解包与跨窗递归 ID 重映射**：
   - 拆出槽位建新窗强制校验非空（`Workspace::from_detached_slot` 返回 `Result`），禁止静默生成空窗；整窗与跨窗合并必须递归重映射子树内全部 `NodeId`/`SlotId` 并递归收集叶子 `ContentId` 迁移内容，配合窗口内容容器定高与分屏首帧矩形锁定，彻底根治嵌套/分屏子树拆出白屏。

## 实现约束备忘（2026 收口修订）

1. **`LiveTabDragStep.destroyed_windows` 唯一权威回收契约**：
   - `LiveTabDragSession::commit()` 在清空内部 `hidden_windows` 之前，统一将所有仍处于隐藏态且非最终 `active_window_id` 的空壳基线源窗与临时拆出窗收集写入 `LiveTabDragStep.destroyed_windows`。
   - `WorkspaceDragCoordinator::sync_live_tab_drag_step_to_multi_window` 以该字段为唯一真源移除映射并排入 `schedule_deferred_window_close`，禁止在 `unbound-app` 维护平行的隐藏窗口影子集合；同时 `active_source_and_target_windows` 纳入 `live_tab_drag` 的源窗、拆出活窗与试停目标窗，确保看门狗在任一关联窗口意外关闭时可靠回滚。
2. **混合多屏 DPI 强边界换算（`ScreenPx ↔ LogicalDp`）**：
   - `unbound-workspace` 内所有几何矩形、坐标点与交互阈值（`36dp` 脱离、`±8dp` 磁吸、`12dp` 滞回、`20dp` `RootEdge`）严格保持纯逻辑 `dp`。
   - `unbound-app` 桥接层通过 `DragDpiConverter` 按逐显示器/逐窗口真实 `scale_factor` 执行虚拟桌面物理像素与逻辑 `dp` 双向换算，禁止硬编码 `dpi_scale = 1.0` 或直接将逻辑坐标 `.round() as i32` 写入原生窗口位置。
3. **`WorkspaceWindowShell` 双模式实时拖拽收口**：
   - `WorkspaceWindowShell` 全面停用旧 3 阶段 `begin_tab_drag`/`update_tab_drag`/`commit_tab_drag`、`GhostPurpose::TearOutPreview` 与壳内 `DragFeedbackHud` 渲染，并统一经 `resolve_title_bar_drag_mode(live_window_count)` 分流标题栏拖拽（废除 `SecondaryTranslucentFollow` 与 `500ms` 驻留）。
   - 单窗独立模式（`StandaloneSingleWindow`）直通单窗 `LiveTabDragSession`；多窗宿主模式（`MultiWindowHostBridge`）通过 `WorkspaceShellDragCommand` 上抛 `Begin`/`Update`/`Commit`/`Cancel`，由多窗运行期汇聚全量 `LiveWindowEntry` 与 OS Z 序统一驱动并回写 `Workspace`。

## Considered Options

- **维持 ADR-0054 第 2 条所有标题栏均走 OS 原生移动**：Win32 系统模态 `SC_MOVE` 循环会接管消息泵，导致用户无法将整个窗口拖往另一窗口触发 Dock 合并，故修订为按窗口总数智能分流。
- **拆出真窗正常激活并尝试跨 HWND 强行调用 `SetCapture` 交接捕获**：在非 `WM_LBUTTONDOWN` 上下文中跨 HWND 转移捕获易丢失首帧位移并触发 `WM_CAPTURECHANGED` 竞态，故改用 `SW_SHOWNOACTIVATE` + 源窗保捕获 + 定向 `SetOuterPosition`。
- **继续按进程内窗口注册序叠加半透明预览框进行跨窗停靠**：当第三方应用窗口遮挡自有窗口时会发生跨进程穿透停靠，且半透明预览框与真实布局脱节，故在 Spec `#1137` 中统一替换为 OS Z 序短路与无预览实时停靠；随后在 Spec `#1970` 中基于实机交互反馈收敛为“标签栏 0ms 实时合入 + 内容区 L2 悬停预览 / 撒手原子分屏”混合模型。

## Consequences

- 修订 ADR-0054 第 2 条标题栏移动策略；`GLOSSARY.md` 同步收录并更新混合停靠预览、OS 顶层窗口 Z 序不穿透短路、实体拒收窗、试停期隐藏复用、保捕获视觉隐身与半透明跟随、多窗标题栏智能分流、无激活实时拆窗跟随、标签栏槽位精确合并、单窗围栏销毁与 `TabSizingSettings` / `TabWidthModePreference` 等规范术语。
- 关联规格与工单：Ref #584（#585, #586, #587, #588, #589）、#1137（#1138, #1139, #1140, #1141, #1142）、#1438（#1439, #1440）、#1448（#1449, #1450, #1451, #1452）、#1818（#1819, #1820, #1821）、#1875（#1876, #1877）、#1970（#1971, #1972, #1973, #1974）。

## 修订说明（Spec #1438）

当多窗应用中的某个实体窗口处于不透明窗口级内容覆盖层（`WindowContentOverlay`）、系统全屏或宿主显式禁入态（如模态阻断态）时，若其仍被跨窗停靠命中或被简单排除出 Z 序探针而导致穿透命中后方正常窗口，会造成拖拽目标误判甚至静默吞并窗口。为此补充以下三项强制契约：

1. **窗口级停靠准入原语与单一有效真源**：
   - `AppRuntime` / `AppContext` 新增公开通用原语 `set_dock_drop_enabled(bool)` / `dock_drop_enabled()`（默认 `true`），`MultiWindowCoordinator` 以 `effective_accepts_dock_drop(slot)` 作为单一有效准入真源：同时要求窗口可命中（可见、非点击穿透、非幽灵窗、非原生弹窗）、`dock_drop_enabled() == true`、未激活不透明背景遮挡的 `WindowContentOverlay` 且未处于系统全屏态。
   - `WindowGeometry`、`WorkspaceWindowDescriptor` 与 `LiveWindowEntry` 统一透出 `accepts_dock_drop: bool` 字段，`MultiWindowWorkspaceHost` 同步暴露 `set_window_accepts_dock_drop` / `window_accepts_dock_drop`，确保多窗几何快照与实时停靠引擎共享一致的准入视图。
2. **实体拒收窗 OS Z 序与 MRU 不穿透短路**：
   - 满足基础可命中条件但 `accepts_dock_drop == false` 的窗口定义为**实体拒收窗（Non-Dockable Opaque Window）**。
   - 在 `MultiWindowCoordinator` 与 `WorkspaceDragCoordinator`（`resolve_os_topmost_hint_with_probe` 与 `compute_live_tab_drag_os_hint`）中，实体拒收窗句柄既**不加入** `ZOrderProbeFilter::excluded_hwnds`，也**不加入** `app_target_hwnds`；即使可停靠目标窗句柄集为空，只要存在未被排除的实体拒收窗句柄，仍必须执行 OS 顶层 Z 序探测。
   - 当 OS 探针命中实体拒收窗，或在 Wayland / 无头环境的 MRU / 顶到底顺序回退扫描中首个覆盖光标的实体窗为拒收窗时，必须立即短路为 `OsTopmostWindowHint::OccludedOrExternal` / `None`（自由空间），绝不生成停靠候选、绝不触发实时试停靠或停靠预览，且绝不穿透命中位于其后方的正常窗口。
3. **拖拽进行中禁入态翻转清理与提交二次校验不变量**：
   - 实时停靠拖拽进行中（含指针静止悬停期间），一旦当前试停目标窗口的 `accepts_dock_drop` 翻转为 `false`（经 `LiveTabDragSession::set_window_accepts_dock_drop` / `WorkspaceDragCoordinator::set_live_window_accepts_dock_drop` / `MultiWindowWorkspaceHost::set_window_accepts_dock_drop`），立即回退该窗口的试停拓扑或清除停靠预览、清除 `hover_indicator` 并复显/还原被拖活窗。
   - `LiveTabDragSession::commit` 最终提交前必须二次校验当前活跃试停或预览目标窗的 `accepts_dock_drop`；若已失效，强制回退或跳过分屏提交并降级为独立窗口原地提交（`CommittedInPlace`），杜绝竞态下的静默吞并。

## 修订说明（Spec #1448）

- 全运行时生产链路（`WorkspaceWindowShell`、`MultiWindowWorkspaceHost`、`MultiWindowCoordinator` 及官方停靠样板）彻底收口为统一实时拖拽状态机，清退旧 `WindowDragSession`（`500ms` / `0.55`）、`ActiveCrossWindowDrag`、`CrossWindowDragRoute`、`GhostPurpose::TearOutPreview` 与 `unbound-widgets::DockArea`；试停期隐藏复用覆盖拆出临时窗、单标签源窗与整窗（含多标签与分屏）拖拽。

## 修订说明（Spec #1818）

基于真实 Win32 消息泵与高 DPI 多屏拖拽回归暴露的根因，本 ADR 增补以下三项平台与应用层强制契约：

1. **物理屏幕像素探测契约（`PlatformDragProbe`）**：
   - `WorkspaceDragCoordinator` 严格解耦逻辑 `dp` 与物理 `screen_px`：`cursor_logical_dp` 专供工作区热区、磁吸带与拓扑命中；传给 `PlatformDragProbe::probe_topmost_window_at_point` 的坐标**必须**为物理屏幕像素（由调用方经 `update_live_tab_drag_with_screen_px` / `update_live_tab_drag_at_with_screen_px` 显式传入，或经 `DragDpiConverter` 按多屏真实缩放比换算），严禁将逻辑 `dp` 直接取整传入。
   - `LiveTabDragSession` 与 `WorkspaceDragCoordinator` 支持运行时动态绑定阶段 1 临时活窗原生句柄（`bind_live_window_native_handle`）并自动纳入 `excluded_native_handles`，同时阶段 1 临时活窗在未落定提交前开启鼠标穿透（`SetTargetClickThrough(true)` / Win32 `WS_EX_TRANSPARENT`），落定 `CommittedInPlace` 时立即清除穿透并激活，彻底消除临时活窗自遮挡。
2. **捕获源窗保捕获视觉隐身机制（Capture-Preserving Visual Stealth）**：
   - 任何持有 OS 鼠标捕获（Win32 `SetCapture` / X11 `grab_pointer`）的拖拽源窗（含独立单标签窗与多窗整窗拖拽）在试停隐藏期间**严禁调用 `ShowWindow(SW_HIDE)` / `SetTargetVisible(false)`**（否则 OS 立即发送 `WM_CAPTURECHANGED` 销毁捕获并引发闪退/回滚）。
   - 统一通过 `WindowCommand::SetTargetVisualStealth` / `MultiWindowCoordinator::set_target_window_visual_stealth` / `NativeWindow::set_visual_stealth` 进入保捕获视觉隐身：Win32 侧保存原始扩展样式与分层透明度后施加 `WS_EX_LAYERED | WS_EX_TRANSPARENT` + `SetLayeredWindowAttributes(alpha = 0)`（窗口保持 `WS_VISIBLE` 与鼠标捕获存活，同时被 `z_order.rs` 自然跳过），退出 `12dp` 滞回带、取消、看门狗中断或会话结束时 100% 幂等还原原始样式/透明度并刷新 DWM 帧，杜绝永久透明或穿透残留。
3. **Linux X11 三项拖拽基建补齐与 Wayland 协议边界**：
   - X11 后端同步补齐：① `SetVisibleNoActivate` 写入 `_NET_WM_USER_TIME = 0` 防止拆出窗抢焦；② `ConfigureNotify` 对非 ICCCM 合成事件执行 `translate_coordinates` 换算根窗口绝对坐标；③ 显式 `grab_pointer` / `ungrab_pointer` 鼠标捕获与 `_NET_WM_WINDOW_OPACITY = 0` + 空输入区域保捕获视觉隐身。
   - Wayland 客户端协议不支持全局窗口绝对定位与跨窗指针捕获，维持 `Unsupported` 安全降级与进程内 MRU 回退边界。

## 修订说明（Spec #1875）

基于无预览实时停靠的持续打磨，本 ADR 收敛以下两项交互与渲染契约：

1. **废除内容区中心合入，收口为全域对角线四象限分屏**：
   - 彻底删除 `DockCandidate::CenterMerge` 与 `DragPolicy::{edge_zone_ratio, edge_zone_min_dp, edge_zone_max_dp}` 死字段，抽取单一公共纯函数 `detect_content_quadrant_edge` / `is_within_content_quadrant_hysteresis` 供基础停靠（`docking.rs`）与实时标签拖拽（`live_tab_drag.rs`）共用。
   - **仅目标窗口标签栏**（实时会话含 `±8dp` 磁吸带）触发 `TabBarInsert` 并入标签组；目标窗口内容区任意位置（未按 `Alt`）均按四边归一化距离最小者（对角线四象限，等距按 `Left < Right < Top < Bottom` 决胜）触发四向 `EdgeSplit`，按住 `Alt` 保留 `DockCandidate::Nest`。
   - 滞回机制升级为对角线四象限斜边裕度滞回，且标签栏 `±8dp` 磁吸带判定严格优先于内容区滞回；消除实时拖拽应用路径中 `_ =>` 静默追加合入兜底，改为显式穷举匹配。
2. **零兼容移除水平与垂直标签栏 `2px` 插入线预览**：
   - 彻底移除 `LiveTabDragSession::insert_indicator_rect`、`WorkspaceDragCoordinator::live_insert_indicator`、`WorkspaceWindowShell::{live_insert_indicator, vertical_insert_indicator_y}` 与 `VerticalTabStripWidget::insert_indicator_y`，以及 `WorkspaceWindowShell::sync_workspace_from_live_drag` 的 `insert_indicator` 参数。
   - 标签栏重排与吸回完全依赖真实工作区布局实时让位反馈位置；慢拖 `400ms` 自动成组的 `group_merge_preview`（`2px` 组色环）与不可停靠态系统 `CursorKind::NotAllowed` 光标保持完好。

## 修订说明（Spec #1970，2026-12-16）

鉴于高密度工作区下“悬停即改树分屏”容易引起目标窗重排跳变与预览干扰，本 ADR 正式将工作区停靠拖拽确立为**混合停靠模型（Hybrid Live-Strip & Deferred-Split Preview）**，并同步收口被拖窗保捕获半透明跟随规范与分屏标签宽度治理：

1. **确立“标签栏 0ms 实时合入 + 内容区 Fluent 2 L2 悬停预览 / 撒手原子提交”混合模型**：
   - **标签栏 0ms 实时合入**：光标进入同窗或跨窗任意可见标签栏（含外层及嵌套内层窗格 `tab_bar_rect` 与 `±8dp` 磁吸带）时，保持 `0ms` 实时合并与原位让位重排；从外层内容区穿行进入嵌套内层 `tab_bar_rect` 时必须 `0ms` 清除内容区悬停预览并实时合入目标标签栏（防抢占不变量）。
   - **内容区悬停预览 / 撒手原子分屏**：光标悬停于目标窗口内容区四象限（`EdgeSplit`）或按住 `Alt` 嵌套（`Nest`）满足 `80ms` 防掠过驻留后，仅在状态机中激活 `active_content_preview` 与 `hover_indicator`，**悬停期严禁改动目标窗口布局树、不产生撤销记录**；仅在用户松手 `commit()` 时先二次校验目标窗 `accepts_dock_drop`，再一次性原子写入分屏或嵌套拓扑并压入恰好 1 条撤销记录。`Esc` 取消、移出目标窗 `12dp` 斜边滞回带或目标窗 `accepts_dock_drop` 翻转失效时严格零脏树、零脏撤销。
   - **L2 单表面 Fluent 2 停靠预览叠加层（`DockingOverlay`，`z = 620`）**：预览仅分发至唯一目标窗的本地逻辑坐标，由 `WorkspaceDockingPreviewWidget` 在 L2 `DockingOverlay`（严格位于 L1 `FusedTabStrip(520)` 之上、L3 `WindowContentOverlay(660)` 之下）内单表面渲染（零独立浮窗/幽灵窗、零 `HitRegion`），采用 `Token::ACCENT_SOFT` 填充与 `Token::ACCENT` 描边，`Alt` 嵌套附加 `z = 622` 双层内描边区分，并支持 `120ms` 矩形平滑插值与 `reduced_motion` `0ms` 瞬切降级。
2. **被拖窗保捕获半透明跟随规范（`alpha = 0.65`）**：
   - 内容区悬停预览期间（`step.should_dim_dragged_window() == true`），被拖窗口（拆出临时窗、单标签源窗或整窗）不进入全隐身，而是保持 OS 可见态与鼠标捕获完整存活，通过 `WindowCommand::SetTargetVisualOpacity(0.65)`（常量 `PREVIEW_DRAGGED_WINDOW_ALPHA = 0.65`）降为半透明跟随以透视下方 L2 预览叠加层；离开预览区、实时合入标签栏、松手提交、`Esc` 取消或看门狗中断时 100% 幂等复原为 `1.0`。
   - 标签栏实时合入（`ReattachedToTabStrip`）继续遵循 Spec `#1818` 的保捕获视觉隐身（`SetTargetVisualStealth`）与单窗围栏延迟回收契约。
3. **分屏标签宽度治理与设置中心单源联动（`TabSizingSettings` / `TabWidthModePreference`）**：
   - 废除 `WorkspaceShellConfig` 中散落的旧裸 `min_tab_width` / `max_tab_width` 字段，统一收口为 `TabSizingSettings`（包含 `TabWidthModePreference::{Adaptive, Fixed}`、`fixed_width` 默认 `140dp`、`min_width` 默认 `100dp`、`max_width` 默认 `240dp`，以及 Pinned Tab 固定紧凑宽 `56dp`）。
   - 分屏窄窗格下：`Adaptive` 模式硬守 `min_width` 不被压扁并自动切入横向滚轮滚动与右侧溢出清单；`Fixed` 模式锁定 `fixed_width`（超窄视口按可用宽钳制）；Pinned Tab 保持紧凑固定宽（`56dp`）；`WorkspaceTabStripLayout` 与 `SnapshotLayoutMetrics` / `BaselineHitSnapshot` 保持 1:1 几何同源对齐。
   - 设置中心 `AppearanceSettings` 持久化并呈现 Fluent 2 标签页宽度设置卡片，通过 `MultiWindowWorkspaceHost::set_tab_sizing` 实时同步至全部工作区窗口壳层。
