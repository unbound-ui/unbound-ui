# 工作区 OS Z 序防遮挡、无预览实时停靠与嵌套/分屏拖出空白根因调研报告

- **关联工单**：Wayfinder Research #1125（地图 #1124）
- **调研分支**：`research/workspace-zorder-live-dock`
- **调研日期**：2026-12-11
- **事实来源**：`unbound-ui/unbound-ui` 仓库一手源码（以下所有结论均附精确文件路径、符号名与行号）

---

## 执行摘要

1. **OS Z 序与第三方窗口遮挡缺陷**：仓库已在 `unbound-platform` 完整实现了基于 Win32 `GetTopWindow(None)` + `GetWindow(GW_HWNDNEXT)` 的真实 OS 顶层窗口 Z 序探测模块 `z_order::probe_topmost_window_at_point`，但该能力目前**仅接入了提权窗口外部文件拖拽的降级轮询路径**，**工作区停靠的全部三条窗口命中路径均未接入**。当前多窗命中仅在应用内矩形列表上按注册序或调用方传入顺序做 `rect.contains(cursor)`，导致被第三方窗口遮挡的自有窗口仍会被“穿墙”命中并弹出 Dock 预览，多自有窗口堆叠时也无法按真实 OS Z 序仲裁。
2. **无预览实时停靠与回滚底座评估**：当前仓库存在两套并行的拖拽体系——旧体系（`WorkspaceDragCoordinator` + `DockSession` + `LivePreviewRenderMode` + `DockingOverlay`）全程只修改克隆预测树并叠画半透明高亮边框，直到松手才提交真实 `Workspace`；新体系（`LiveTabDragSession`）已在标签栏重排、越阈值拆出真窗与标签栏 `±8dp` 吸回路径上实现了实时改树 + 起拖前多窗全量快照原子回滚，但在内容区边缘分屏 / `Alt` 嵌套时仍退回预览指示框，且 `WorkspaceWindowShell` 尚未切换到 `LiveTabDragSession`。底座可高度复用，但迁移至“无预览实时修改真实布局 + 无损回滚”需攻克 4 项核心难点（边界迟滞防振荡、跨窗临时移入与退回、主窗空窗保护、拆出临时窗隐藏/复显）。
3. **嵌套 Tab 组与分屏子树拖出后内容空白根因**：经全链路排查，定位到 **5 处相互叠加的源码级断链与隐患**（`LiveTabDragSession` 拆窗未拆包且硬编码 `NodeId(1)` 碰撞、跨窗合入嵌套子树未重映射内层 `NodeId`/`SlotId` 导致 `validate_tree` 失败被静默吞掉、`TabSlotKind::Nested(_) => None` 单页假设导致 `ContentId` 迁移漏失、嵌套/分屏容器仅设 `flex_grow` 搭配子项 `height: 100%` + `NodeFlags::CLIP` 与 `SplitPane` 首帧矩形回退的风险、`from_detached_slot` 归一化失败静默回退空 `TabGroup`）。同时，现有集成测试在拆窗后未将新副窗装入 `WorkspaceWindowShell` 校验实际内容渲染与非零内容区像素，导致缺陷逃逸。

---

## 一、OS Z 序与第三方窗口遮挡缺陷根因

### 1.1 停靠目标窗口的三条命中路径现状

工作区拖拽与跨窗停靠目前分散在三条独立命中路径中，**无一例外全部基于应用内维护的矩形列表做线性 `contains` 匹配**：

| 路径 | 入口函数与位置 | 底层数据结构与遍历顺序 | 能否感知第三方遮挡 |
| :--- | :--- | :--- | :--- |
| **路径 A：多窗协调器跨窗路由** | `MultiWindowCoordinator::hit_test_screen_window_excluding` (`crates/unbound-app/src/multi_window.rs:2149-2180`)，由 `route_cross_window_drag_excluding` (`multi_window.rs:2214-2232`) 调用 | 遍历 `self.registry.iter()`；`WindowRegistry<T>` 底层为 `slots: Vec<WindowSlot<T>>` (`crates/unbound-platform/src/windows.rs:30-33, 54-68, 113-116`)，**严格按窗口创建/注册顺序**迭代，命中首个 `visible && !click_through && screen_bounds_physical().contains_point(screen_physical)` 即返回 | **不能**（无 OS Z 序，无进程外窗口信息） |
| **路径 B：工作区冻结快照停靠** | `build_candidate_stack` (`crates/unbound-workspace/src/docking.rs:1656-1665`) 与 `WorkspaceDragCoordinator::update_window_drag` (`crates/unbound-app/src/workspace_drag.rs:1719-1725`) | `snapshot.windows.iter().find(\|w\| w.bounds.contains(cursor))`；`BaselineHitSnapshot.windows` 在 `begin_tab_drag` (`workspace_drag.rs:1306-1316`) 与 `begin_window_drag` (`workspace_drag.rs:1654-1670`) 中直接按调用方传入的 `Vec<WorkspaceWindowDescriptor>` 顺序冻结（而 `WorkspaceWindowShell` 单壳启动 `workspace_shell.rs:4607` 甚至仅传入 `vec![win_desc]`） | **不能**（`WorkspaceWindowDescriptor` 与 `WindowHitSnapshot` 均无 `hwnd` / OS Z 序字段：`workspace_drag.rs:139-150`、`docking.rs:246-253`） |
| **路径 C：浏览器式实时 Tab 拖拽** | `LiveTabDragSession::probe_detached_hover_target` (`crates/unbound-workspace/src/live_tab_drag.rs:1397-1490`) | `for win in &self.windows` 跳过 `skip_window_id` 后执行 `win.bounds.contains(cursor)` / `expanded_win.contains(cursor)`；仅依赖起拖时传入的 `windows_top_to_bottom` 与内部 `promote_window_to_top` (`live_tab_drag.rs:1561-1566`) 维护内存伪 Z 序 | **不能**（`LiveWindowEntry` 无 `hwnd` 字段：`live_tab_drag.rs:34-47`，完全看不见外部进程窗口，也无法反映真实 OS 窗口堆叠变化） |

### 1.2 为什么被第三方窗口遮挡的自有窗口仍会触发 Dock 预览？

- 当指针在屏幕坐标 `(x, y)` 移动时，只要该坐标落入应用内某个自有窗口的 `bounds`（或 `screen_bounds_physical`），上述三条路径均会直接判定命中该自有窗口，完全不知道坐标 `(x, y)` 处实际处于更上层的第三方进程窗口（例如其他桌面应用、资源管理器、浏览器）。
- 随后：
  - 路径 A 构造 `DockCandidateWindow` 并调用 `overlay.update(...)` (`multi_window.rs:2242-2248`) 弹出半透明停靠预览；
  - 路径 B 在 `DockSession::update_pointer` (`docking.rs:1331-1398`) 中生成非 `TearOut` 的停靠候选，继而在 `WorkspaceDragCoordinator::finalize_tab_dock_update` (`workspace_drag.rs:2618-2727`) 或 `update_window_drag` (`workspace_drag.rs:1754-1858`) 中驱动 `LivePreviewRenderMode`；
  - 路径 C 在 `update_detached` (`live_tab_drag.rs:1010-1038`) 中直接触发标签栏吸回（`reattach_into_tab_strip`）或发射 `LiveDockIndicator`。

### 1.3 多自有窗口堆叠时的目标选择顺序

- 在 `MultiWindowCoordinator` 中，`WindowRegistry` 注释明确写明“插入顺序即事件顺序，迭代顺序稳定”（`crates/unbound-platform/src/windows.rs:8, 59-63, 113-116`）。因此当窗口 A（先创建，位于底层）与窗口 B（后创建，位于顶层）重叠时，**位于底层的旧窗口 A 反而会先于顶层新窗口 B 被命中**。
- 在 `DockSession` / `WorkspaceDragCoordinator` 中，虽然 `BaselineHitSnapshot.windows` 的文档注释声明“按视觉层级顺序排列”（`crates/unbound-workspace/src/docking.rs:260`），但运行时既没有调用 `enumerate_top_level_windows_z_order()` 按 OS Z 序重排，也没有在 `WorkspaceWindowDescriptor` 中记录原生 `HWND`，实际顺序完全取决于调用方枚举窗口的任意顺序（若来自 `WindowRegistry::iter()` 则同样是注册序，而非 OS Z 序）。

### 1.4 `unbound-platform::z_order::probe_topmost_window_at_point` 的接入现状与缺口

`crates/unbound-platform/src/z_order.rs` 已完整实现了平台无关纯逻辑与 Win32 原生扫描：
- **纯逻辑仲裁**：`resolve_topmost_window_at_point` (`z_order.rs:179-204`) 按从顶到底扫描 `TopLevelWindowEntry`，跳过 `filter.excluded_hwnds` 与不可命中窗（`!visible || minimized || cloaked || click_through || zero_alpha_layered || rect.is_empty()`，`z_order.rs:40-48`）；**首个命中的实体窗若不属于本应用立即返回 `ZOrderHitTarget::ExternalWindow`，绝不穿透**。
- **Win32 原生采集**：`win32::probe_topmost_window_at_point` (`z_order.rs:321-362`) 从 `GetTopWindow(None)` 沿 `GetWindow(GW_HWNDNEXT)` 扫描（上限 `MAX_Z_ORDER_SCAN = 512`，`z_order.rs:14`），通过 `IsWindowVisible`、`IsIconic`、`DwmGetWindowAttribute(DWMWA_CLOAKED)`、`WS_EX_TRANSPARENT` 与 `GetLayeredWindowAttributes(LWA_ALPHA == 0)` 精准剔除隐藏/虚拟桌面/穿透/全透明窗（`z_order.rs:259-319`）。

但全仓检索表明，该能力目前**完全未接入工作区停靠**，仅存在于两处非工作区停靠路径：
1. `crates/unbound-platform/src/backend.rs:3228-3256`：仅用于提权窗口跨进程外部文件拖拽的 `elevated_drop_fallback` 悬停轮询（调用 `drag_bridge::sample_elevated_drag_hover(&filter)`），且当 `app.is_internal_drag_active() == true` 时会被 `ElevatedHoverPollGate::allows_poll()` 主动跳过（`backend.rs:3233-3238`）。
2. `crates/unbound-platform/src/drag_bridge.rs:414-423, 865-872`：`InProcessDragSession::update_pointer_with_probe` 与 `NativePlatformDragProbe`（及测试替身 `VirtualPlatformDnD`，`virtual_dnd.rs:560-568`），但整个 `crates/unbound-app/src/` 生产代码（`multi_window.rs`、`workspace_drag.rs`、`workspace_shell.rs`）对其**零调用**（仅 `testing/virtual_desktop.rs:1572` 在虚拟桌面测试桩中调用）。

**具体接入缺口清单（4 处）**：
1. **窗口句柄映射缺口**：`WorkspaceWindowDescriptor` (`workspace_drag.rs:139-150`)、`WindowHitSnapshot` (`docking.rs:246-253`)、`LiveWindowEntry` (`live_tab_drag.rs:34-47`) 均未携带原生 `hwnd: Option<isize>`，缺少 `PlatformWindowId / WorkspaceWindowId <-> HWND` 的统一查询与过滤表。
2. **`MultiWindowCoordinator::hit_test_screen_window_excluding` 缺口**：`multi_window.rs:2149-2180` 未注入 `PlatformDragProbe`，未将幽灵窗（`Ghost`）、原生弹窗及被排除的拖拽源窗/拆出临时窗填入 `ZOrderProbeFilter::excluded_hwnds`，仍线性遍历 `WindowRegistry`。
3. **工作区拖拽每帧 Z 序短路缺口**：`WorkspaceDragCoordinator` 的 `update_tab_drag` (`workspace_drag.rs:1379-1503`)、`update_window_drag` (`workspace_drag.rs:1707-1799`)、`update_live_tab_drag` (`workspace_drag.rs:2142-2151`) 以及底层 `DockSession::update_pointer` / `LiveTabDragSession::probe_detached_hover_target` 均未接收当前帧的 OS 顶层命中窗口约束（`Option<WindowId>` 或 `ZOrderHitTarget`）。当 OS 探测返回 `ExternalWindow` 或 `None` 时必须直接短路为窗外自由空间，绝不回退遍历自有窗口列表；当返回 `AppWindow { hwnd, .. }` 时应仅在该单一顶层自有窗口内做组/热区命中。
4. **非 Windows 平台降级语义缺口**：`z_order.rs:221-225` 在 `#[cfg(not(windows))]` 下无条件返回 `ZOrderHitTarget::None`。若上层直接把 `None` 解释为“无任何窗口”，将导致 Linux/无头环境所有停靠失效；必须通过可注入的 `PlatformDragProbe`（生产 Windows 走 Win32、测试走 `VirtualPlatformDnD`）或显式区分 `Unsupported` 与 `DesktopBlank`。

---

## 二、无预览实时停靠与回滚底座评估

### 2.1 当前两套预览与提交路径对比

#### 体系 A：`WorkspaceDragCoordinator` + `DockSession` + `LivePreviewRenderMode` + `DockingOverlay`

- **同窗悬停预览**：`WorkspaceDragCoordinator::finalize_tab_dock_update` (`crates/unbound-app/src/workspace_drag.rs:2633-2658`) 仅在候选变更时调用纯函数 `simulate_drop(baseline_workspace, source, &hit.candidate)` 在克隆草稿上推演 `predicted_layout: LayoutNode`，配合 `LayoutTransitionAnimator` 输出 `LivePreviewRenderMode::SameWindowLiveContent` (`workspace_drag.rs:2709-2716`)。
- **跨窗悬停预览**：`finalize_tab_dock_update` (`workspace_drag.rs:2659-2692`) 与 `update_window_drag` (`workspace_drag.rs:1808-1857`) 调用 `simulate_cross_window_slot_drop(&dst_desc.workspace, slot, &hit.candidate)` 在目标窗克隆体上推演预测树，输出 `LivePreviewRenderMode::CrossWindowStructuralPreview` (`workspace_drag.rs:1849-1856, 2718-2725`)。
- **渲染与真实树修改时机**：
  - 整个悬停期间**真实 `Workspace` 布局树零修改**。
  - `WorkspaceWindowShell::render_with_overlay` (`crates/unbound-app/src/workspace_shell.rs:2985-3016`) 在本帧渲染时临时用 `preview_overlay_spec` 中的 `predicted_layout` 顶替 `self.workspace.root()`，并在 `L2 DockingOverlay` 层绘制 `LivePreviewBorderWidget` 半透明高亮框 (`workspace_shell.rs:424-470, 3461-3494`)。
  - 另一处 `DockingOverlay` / `DockOverlayState` (`crates/unbound-widgets/src/docking_overlay.rs:36-46, 110-180`) 则以 `ALLOWED_FILL_ALPHA = 0.22`、`BLOCKED_FILL_ALPHA = 0.14`、`NEST_FILL_ALPHA = 0.22` 绘制传统半透明覆盖矩形，由 `MultiWindowCoordinator::route_cross_window_drag_excluding` (`multi_window.rs:2214-2277`) 驱动。
  - 直到松手调用 `commit_tab_drag` (`workspace_drag.rs:1527-1615`) / `commit_shell_tab_drag` (`workspace_shell.rs:4687-4800`) 才通过 `WorkspaceTransaction` 真正修改 `Workspace`。

#### 体系 B：`LiveTabDragSession`（`crates/unbound-workspace/src/live_tab_drag.rs`）

- **已实现实时改树的阶段**：
  - `AttachedInTabStrip` 水平/垂直标签栏重排直接修改真实 `Workspace`；
  - 越过脱离阈值（默认 `36dp`）时，`detach_to_new_live_window` (`live_tab_drag.rs:848-979`) 立即调用 `detach_tab_for_transfer` 并创建新的实时 `LiveWindowEntry`（记入 `ephemeral_windows`）；
  - 拖入任意目标窗标签栏 `±8dp` 磁吸带时，`reattach_into_tab_strip` (`live_tab_drag.rs:1053-1178`) 立即销毁临时窗并调用 `attach_tab_from_transfer` 实时写入目标窗真实 `Workspace`；
  - 任意时刻调用 `cancel()` (`live_tab_drag.rs:1363-1393`) 直接用 `self.baseline_windows` 整表覆盖 `self.windows`，并返回 `destroyed_temp_windows` 与 `restored_window_ids`。
- **尚未实现实时改树的阶段**：
  - 拖入目标窗内容区边缘（分屏）或按住 `Alt`（嵌套）时，`update_detached` (`live_tab_drag.rs:1028-1049`) **不修改目标窗 `Workspace`**，而是返回 `hover_indicator: Some(LiveDockIndicator)` 供上层画半透明指示框，直到松手 `commit()` (`live_tab_drag.rs:1290-1345`) 才真正执行 `attach_slot_as_split` 或嵌套挂载。
  - 此外，`WorkspaceWindowShell` 目前尚未接入 `LiveTabDragSession`，点击拖拽仍走旧的 `coord.begin_tab_drag` (`workspace_shell.rs:4607`)。

### 2.2 现有底座可直接复用的资产

| 底座组件 | 源码位置 | 可复用能力 |
| :--- | :--- | :--- |
| 五步原子事务引擎 `WorkspaceTransaction` | `crates/unbound-workspace/src/transaction.rs:23-170` | `Clone → Mutate → Normalize → Validate → Commit` 原子校验，任一步失败零副作用；不调用 `record_topology_undo` 时不污染用户撤销栈（`transaction.rs:87-89, 154-160`） |
| 单窗拓扑撤销栈 `TopologyUndoStack` | `crates/unbound-workspace/src/undo.rs:28-127` | 明确规定拖拽期中间态与跨窗迁移不压入用户撤销栈（`undo.rs:3-4`），实时停靠应仅在最终 `commit` 时按单次操作记录 1 条拓扑撤销，绝不在悬停抖动时每帧压栈 |
| 起拖前多窗全量快照与原子回滚 | `crates/unbound-workspace/src/live_tab_drag.rs:1363-1393` | `baseline_windows` 已验证可在 `Esc`/右键/失焦/看门狗中断时一键无损恢复全部窗口拓扑与焦点 |
| 冻结基准几何快照与滞回算法 | `crates/unbound-workspace/src/docking.rs:259-262, 1371-1393` | `BaselineHitSnapshot` + `should_retain_with_hysteresis` 已解决“布局实时变形后热区跟着跑”的核心坐标漂移问题 |
| `ContentId` 稳定根挂载键 | `crates/unbound-app/src/workspace_shell.rs:1189-1191, 4158-4173` | `stable_content_mount_key(content_id)` + `unscoped` 确保同窗内实时改树（分屏/合并/回滚）时 `WidgetStateStore` 局部控件状态零重建 |

### 2.3 改为“无预览实时修改真实布局 + 无损回滚”的 4 大关键难点

1. **边界振荡与几何自反馈（Hysteresis & Frozen Hit Space）**：
   - 若每次悬停都直接修改真实 `Workspace` 布局树并立刻按**新树**重新计算 5 区热区，分屏让位后原热区边界瞬间移动，光标立刻落到新分屏边界的另一侧，触发“分屏 → 退回 → 再分屏”的高频抽搐。
   - **解法约束**：命中测试必须继续锚定在**进入目标窗时冻结的 `BaselineHitSnapshot`**（或引入显式退出滞回包络 `hysteresis_margin_dp` + 冷却阈值），实时改树只改变渲染树，不反向污染当前拖拽会话的命中坐标系，直到候选发生跨滞回带的实质跃迁。
2. **跨窗临时移入、反复进出与无损退回**：
   - 当被拖内容从窗口 A 临时移入窗口 B 的边缘分屏时，窗口 B 的真实 `Workspace` 已被修改，但若光标又移出窗口 B 进入自由空间或窗口 C，必须将窗口 B 精准恢复到“移入前快照”（而不能只靠反向 `detach`，因为反向 `detach` 后可能无法还原原权重比例、原 `focused_group_id`、原 `zoomed_group_id` 与原 `SlotId`/`NodeId`）。
   - **解法约束**：需为每个被临时写入的目标窗维护独立的 `target_window_pre_dock_snapshot: Workspace`（或直接从 `baseline_windows` 恢复），且实时试停期间**禁止向业务层广播不可逆销毁类 `WorkspaceLifecycleEvent`**（如 `Closed`、`PrunedOrphans`），并将所有 `AttachedFromTransfer` / `DetachedForTransfer` 标记为临时试停或延迟到最终 `commit` 统一收敛，同时严格保持 `TopologyUndoStack` 在拖拽全程不被污染。
3. **主窗空窗保护（`LastTabPolicy` vs `detach_tab_for_transfer`）**：
   - 当前 `Workspace::detach_tab_for_transfer` (`crates/unbound-workspace/src/workspace.rs:1128-1131`) 在摘离窗口最后一个标签时，检测到 `normalize_tree(probe_root).is_none()` 直接返回 `window_became_empty = true` 且**不修改原 `Workspace`**（保留原树交由宿主关窗）；这与 `close_tab` 的 `last_tab_policy(self.is_main_window)` (`workspace.rs:1370-1410`) 语义分离。
   - 在无预览实时停靠中，若用户从仅剩 1 个 Tab 的主窗拖入另一窗口实时合入：不能立即销毁主窗（否则取消拖拽时主窗进程/原生 `HWND` 已退出无法复原），也不能让主窗残留旧 Tab 造成双份重复显示。必须在实时试停期间对单标签源窗采用**“仅隐藏源窗（`visible = false`）并保留其 `Workspace` 基线快照”**，待最终 `commit` 时再按 `is_main_window` 与 `LastTabPolicy` 决定关闭空窗或替换为默认页。
4. **拆出临时窗（Ephemeral Window）的隐藏与复显（避免高频建窗/毁窗闪烁）**：
   - 目前 `LiveTabDragSession` 每次 `detach_to_new_live_window` (`live_tab_drag.rs:914-952`) 都会分配新 `WindowId`，而 `reattach_into_tab_strip` (`live_tab_drag.rs:1120`) 直接销毁临时窗。若在内容区边缘反复进出实时试停，频繁创建/销毁真实 Win32 窗口与 Vulkan Swapchain 会导致严重卡顿、焦点抢占与黑屏闪烁。
   - **解法约束**：参考 `workspace_drag.rs:2248-2297` 已有的单次拖拽复用模式（`set_target_window_visible(plat_id, false/true)` + `set_target_window_outer_position`），当拆出的临时活窗进入目标窗触发实时停靠时，**不销毁原生临时窗，而是将其隐藏（`visible = false`）并置入 `excluded_hwnds`**；若光标移出目标窗退回自由空间，立即 `set_target_window_outer_position` + `set_target_window_visible(true)` 瞬时复显；仅在最终 `commit` 或 `cancel` 时统一销毁不再需要的临时窗。

---

## 三、嵌套 Tab 组与工作区分屏子树拖出后内容空白根因 + 测试覆盖缺口

### 3.1 逐项根因与源码证据

经追踪 `TabSlotKind::Nested`、`SecondaryDockPackaging`、`package_secondary_tree_slot`、`Workspace::from_detached_slot`、`LiveTabDragSession::detach_to_new_live_window`、`Workspace::attach_tab_from_transfer` 及 `WorkspaceWindowShell` 渲染与布局链路，共定位到 **5 处精确断链/缺陷**：

#### 根因 1：`LiveTabDragSession::detach_to_new_live_window` 拖出嵌套槽位时未拆包，且硬编码 `NodeId::new(1)` 触发 `DuplicateNodeId`
- **证据位置**：`crates/unbound-workspace/src/live_tab_drag.rs:927-939`（以及 `live_tab_drag.rs:1306-1323`）
- **根因分析**：
  - `Workspace::from_detached_slot` (`crates/unbound-workspace/src/workspace.rs:93-123`) 设计了专门的拆包逻辑：遇到 `TabSlotKind::Nested(body)` 时自动拆去外层嵌套壳，以 `body` 作为新副窗根。
  - 然而 `LiveTabDragSession::detach_to_new_live_window` **完全没有调用 `Workspace::from_detached_slot`**，而是直接硬编码 `let new_group_id = NodeId::new(1);` 构造 `LayoutNode::TabGroup(TabGroupNode::new(NodeId::new(1), detached_slots))`，再调用 `Workspace::from_tree(...)`。
  - 当被拖出的槽位是 `TabSlotKind::Nested(sub)` 时，若 `sub` 内部原本已包含 `NodeId(1)`（分屏子树或嵌套工作台几乎必然包含），`Workspace::from_tree` 内部执行的 `validate_tree` (`crates/unbound-workspace/src/tree.rs:1053-1061`) 会直接报 `WorkspaceError::DuplicateNodeId(NodeId(1))` 导致拆窗失败；即便未撞车，新窗也被额外多包了一层冗余外壳。
  - 同理，`live_tab_drag.rs:1310-1321` 在 `DockCandidate::Nest` 提交时也硬编码 `NodeId::new(1)`，与目标窗既有 `NodeId(1)` 必然碰撞失败。

#### 根因 2：跨窗合入 `TabSlotKind::Nested` / 分屏副窗时，未递归重映射子树内层 `NodeId` 与 `SlotId`，导致 `validate_tree` 失败被静默吞掉
- **证据位置**：
  - `crates/unbound-workspace/src/workspace.rs:1269-1323`（`attach_tab_from_transfer`）
  - `crates/unbound-app/src/workspace_shell.rs:1378-1574`（`apply_whole_window_dock`，尤其 `1416-1426` 与 `1437-1564`）
  - `crates/unbound-app/src/workspace_drag.rs:3015-3027, 3057-3065`（`package_secondary_tree_slot`、`simulate_cross_window_slot_drop`）
- **根因分析**：
  - 当包含分屏或多标签的副窗通过 `package_secondary_tree_slot` 包装为 `TabSlotKind::Nested(sub)` 回靠到主窗，或跨窗转移一个 `TabSlotKind::Nested(sub)` 槽位时，副窗内部的组节点 ID 与槽位 ID 往往是从 `NodeId(1)` / `SlotId(1)` 分配的（因为 `from_detached_slot` / `Workspace::new` 均从独立 `IdGenerator::new()` 起步）。
  - `workspace_shell.rs:1416-1426` 的 `allocate_unique_slot_id` 与 `workspace_drag.rs:3064-3065` 的 `allocate_non_colliding_slot_id` **仅重映射了最外层 `slot.id`**，完全未递归重映射 `TabSlotKind::Nested(sub)` 内部的所有 `NodeId` 和内层 `SlotId`。
  - `workspace.rs:1285-1287` 的 `attach_tab_from_transfer` 也只调用了 `tx.ids_mut().sync_from_tree(sub)` 更新水位线，未重映射冲突 ID。
  - 于是 `tx.commit()` 触发 `validate_tree` 返回 `Err(DuplicateNodeId | DuplicateSlotId)`：
    - 在悬停预览阶段，`simulate_cross_window_slot_drop` 的 `.ok()?` 直接返回 `None`，导致跨窗预览完全缺失；
    - 在提交阶段，`apply_whole_window_dock` 多处使用 `if let Ok(events) = self.workspace.attach_tab_from_transfer(...)` 静默吞错或返回 `false`，若外层宿主同时关闭了源副窗，整棵分屏/嵌套子树的内容直接彻底消失。

#### 根因 3：`TabSlotKind::Nested(_) => None` 单页假设导致 `ContentId` 映射/路由断链
- **证据位置**：
  - `crates/unbound-app/src/workspace_shell.rs:4649-4652`（拖拽 HUD 上下文提取 `content_id` 时对 `Nested` 返回 `None`）
  - `crates/unbound-app/src/workspace_drag.rs:356-374`（`SlotTransferRequest` 仅携带 `slot_id`，未携带子树内全部叶子 `ContentId` 列表）
  - `crates/unbound-app/src/shell_context_menu.rs:784` 与参考实现 `crates/unbound-app/examples/04_docking_ide_workspace.rs:608-611, 856-861`（按 `TabSlotKind::Page(cid)` 获取单页 `content_id`，`Nested` 分支直接返回 `None`）
- **根因分析**：
  - `WorkspaceWindowShell::commit_shell_tab_drag` (`workspace_shell.rs:4764-4767`) 在 `TearOutNewWindow` 时仅将 `SlotTransferRequest` 推入 `self.pending_transfers`，**外壳本身并不创建副窗也不迁移内容委托状态**，完全依赖宿主 `drain_pending_transfers()` 自行拆离并组装新窗口。
  - 若宿主在建新副窗时仅按单个激活 `content_id`（而非递归 `slot.collect_content_ids()`）迁移或共享页面内容模型/视图状态，拖出 `TabSlotKind::Nested` 或分屏子树后，新窗口 `WorkspaceWindowShell::render_tab_group` (`workspace_shell.rs:4178-4182`) 回调 `delegate.render_content(*content_id, ...)` 时在新窗口委托中查无对应页状态，直接渲染为空白。

#### 根因 4：嵌套与分屏容器 Flex 高度传递断链 + `NodeFlags::CLIP` 裁剪 + `SplitPane` 首帧尺寸回退
- **证据位置**：
  - `crates/unbound-app/src/workspace_shell.rs:3411-3418`（`body_desc` 仅设 `.column().width(Dim::percent(100.0)).flex_grow(1.0).flags(NodeFlags::CLIP)`，未设 `height` 与 `flex_basis`）
  - `crates/unbound-app/src/workspace_shell.rs:4060-4066`（`pane_desc` 设 `.width(Dim::percent(100.0)).height(Dim::percent(100.0)).flags(NodeFlags::CLIP)`，未设 `flex_grow`）
  - `crates/unbound-app/src/workspace_shell.rs:4115-4122, 4203-4221`（`content_desc` 同样仅设 `.flex_grow(1.0)` + `min_height(0.0)` + `NodeFlags::CLIP`，未设 `height` 与 `flex_basis`，且 `TabSlotKind::Nested(sub_tree)` 将其包裹在 `pane_ui.container(mix_key(group_key, 0x4E45_5354), content_desc, ...)` 中递归渲染子 `TabGroup`/`Split`）
  - `crates/unbound-app/src/workspace_shell.rs:3838-3850, 3895-3924` 与 `crates/unbound-app/src/lib.rs:10729-10800`（`render_split_node` 构造 2 路 `SplitPane::horizontal()/vertical()` 时未调用 `with_rect(bounds)`，导致 `split_pane.desc.rect == Rect::ZERO`）
- **根因分析**：
  1. **多层 `flex_grow(1.0)` 父容器 + `height: 100%` 子容器 + `NodeFlags::CLIP` 塌陷风险**：当拆出的新副窗根为 `LayoutNode::Split`（或仍含 `TabSlotKind::Nested`）时，渲染树经过 `body_desc (height: Auto, flex_grow: 1)` → `SplitPane outer_desc (height: 100%)` → `first_desc/second_desc (min_height: 0, CLIP)` → `pane_desc (height: 100%, CLIP)` → `content_desc (height: Auto, flex_grow: 1, min_height: 0, CLIP)` → 嵌套 `sub_tree (height: 100%)`。在 Taffy Flexbox 中，子项 `height: percent(100.0)` 遇到未设 `flex_basis: 0px` / 定高的 `flex_grow` 祖先时，若交叉轴或嵌套列容器未能将确定高度穿透至内层，内层容器会被解算为 `0px` 高度并被 `NodeFlags::CLIP` 彻底裁光，表现为**标签栏尚在（或整窗无内容）而内容区完全空白**。
  2. **`SplitPane` 首帧尺寸回退失真**：`render_split_node` 未将已知 `bounds` 传入 `SplitPane::with_rect(bounds)`，在新拆出窗口首帧 `widget_rect(effective_key)` 为 `None` 时，`lib.rs:10729-10738` 会回退使用整个 `viewport_rect()` 计算最小单栏像素钳制（`min_pane_extent`），在嵌套分屏或较窄拆出副窗首帧会与实际分配矩形产生错位。

#### 根因 5：`Workspace::from_detached_slot` 在归一化异常时静默构造空 `TabGroupNode`
- **证据位置**：`crates/unbound-workspace/src/workspace.rs:99-109` 与 `crates/unbound-app/src/workspace_shell.rs:4131-4136`
- **根因分析**：
  - `Workspace::from_detached_slot` 对 `TabSlotKind::Nested(body)` 执行 `normalize_tree(*body, &policy).unwrap_or_else(...)`；若 `body` 归一化失败返回 `None`，它会**静默返回一个 `slots: Vec::new(), active_slot: None` 的空 `TabGroupNode`**，既不返回 `Err` 也不记录告警。
  - 随后 `WorkspaceWindowShell::render_tab_group` (`workspace_shell.rs:4131-4136`) 取 `active_slot` 为 `None`，跳过整个内容渲染分支，窗口直接呈现空白。

---

### 3.2 现有测试覆盖盘点与盲区清单

经逐一盘点以下 4 个核心集成测试文件：
- `crates/unbound-app/tests/integration/workspace_live_drag.rs`（9 个用例）
- `crates/unbound-app/tests/integration/workspace_ux_adversarial_qa.rs`（16 个对抗 QA 用例 `qa_01`–`qa_16`）
- `crates/unbound-app/tests/integration/workspace_acceptance_gates.rs`（4 个 L1/L2/L3 门禁测试）
- `crates/unbound-app/tests/integration/browser_live_tab_drag.rs`（5 个浏览器式实时拆窗/吸回测试）

发现 **5 类关键覆盖盲区**，直接解释了上述缺陷为何全部通过了现有 CI：

| 盲区编号 | 现有测试现状（源码证据） | 缺失场景与必须补齐的验证 |
| :--- | :--- | :--- |
| **盲区 1：第三方窗口 Z 序遮挡零覆盖** | `workspace_live_drag.rs`、`workspace_ux_adversarial_qa.rs`、`workspace_acceptance_gates.rs`、`browser_live_tab_drag.rs` 中**均未构造第三方进程遮挡窗**；仅 `unbound-platform/src/z_order.rs` 与 `virtual_dnd.rs` 有底层纯函数单测，从未联动 `MultiWindowCoordinator` / `WorkspaceDragCoordinator` / `LiveTabDragSession` | **单测/L2**：通过 `VirtualPlatformDnD::set_z_order_windows` 构造“自有窗 A（底） < 第三方窗 X（中） < 自有窗 B（顶）”堆叠，验证：(1) 指针在 X 区域内绝对不触发 A 的 Dock 预览/吸回；(2) A 与 B 重叠区永远按 OS Z 序命中 B 而非按 `WindowRegistry` 注册序命中 A。<br>**L3.5 真桌面**：真桌面打开第三方记事本/浏览器遮挡部分主窗，拖动副窗/Tab 经过第三方窗上方，截图确认后方主窗零预览、零误吸回 |
| **盲区 2：嵌套/分屏拖出后未验证新副窗实际渲染内容** | `qa_04` (`workspace_ux_adversarial_qa.rs:924-933`) 调完 `Workspace::from_detached_slot` 后**仅断言 `LayoutNode::Split` 与 `total_leaf_tab_count() == 3` 就结束**，从未把 `unwrapped_ws` 放进 `WorkspaceWindowShell` 跑 `AppRuntime::frame()`；`browser_live_tab_drag.rs:501-571` 使用假 `BrowserWindowApp`（单色背景，且只测普通单页），断言 `px[3] > 200` 连纯空白背景都能通过 | **单测/L2**：将 `from_detached_slot` 产出的嵌套/分屏 `Workspace` 装入真实 `WorkspaceWindowShell` + `AppRuntime`，跑完布局与渲染后断言：(1) 每个可见叶子 `ContentId` 均触发了 `delegate.render_content`；(2) 每个内容宿主节点布局 `Rect` 宽高均 `> 0` 且未被父 `CLIP` 裁为 0；(3) 离屏渲染内容区像素方差/非背景像素占比达标。<br>**L3.5 真桌面**：分别拖出「多标签嵌套组」「2 路/3 路分屏嵌套组」「工作区分屏窗格」成新副窗，截图验证每个窗格业务内容完整可见无空白 |
| **盲区 3：`LiveTabDragSession` 拖出 `TabSlotKind::Nested` 与跨窗 `ID` 冲突未测** | `browser_live_tab_drag.rs` 仅测试普通单页与色彩组拖出，未测试拖出 `TabSlotKind::Nested(Split)`（且内含 `NodeId(1)`）；`workspace_live_drag.rs:506-637` 只测了 `SecondaryWindowDock` 产出的 `packaging` 枚举，未测试把含冲突 `NodeId(1)`/`SlotId(1)` 的分屏副窗实际 `apply_whole_window_dock` 合入主窗 | **单测/L2**：补齐 (1) `LiveTabDragSession` 拖出内含 `NodeId(1)` 的 `TabSlotKind::Nested(Split)` 成功拆包且无 `DuplicateNodeId`；(2) 两个独立窗口均含 `NodeId(1)/SlotId(1)` 时，分屏副窗跨窗合入主窗与 `Nested` 槽位跨窗转移后全部 `NodeId`/`SlotId` 自动重映射、树校验通过、所有内容页完整存活 |
| **盲区 4：无预览实时停靠的往返振荡、主窗空窗与临时窗复显未测** | 现有测试仍断言旧的 `LivePreviewRenderMode` 半透明边框与 `LiveDockIndicator` 预览矩形（如 `workspace_ux_adversarial_qa.rs:1097`、`browser_live_tab_drag.rs:430`） | **单测/L2**：补齐 (1) 边缘分屏热区 `±hysteresis` 边界往返抖动 20 次零振荡；(2) 跨窗移入窗口 B 实时分屏 → 移出回自由空间 → 移入窗口 C → 按 `Esc` 取消，校验 A/B/C 全部像素级拓扑复原且 `TopologyUndoStack` 深度不变；(3) 单标签主窗拖入副窗试停期间主窗仅隐藏不退出，取消后完整复显。<br>**L3.5 真桌面**：真桌面多窗连续拖入边缘实时分屏、移出退回、`Esc` 回滚与 Alt+Tab 中断验收，确认零半透明预览框残留、零黑屏闪烁 |
| **盲区 5：`WorkspaceWindowShell` 真实多窗端到端链路断层** | `workspace_shell.rs:4607` 单壳调用仅传 `vec![win_desc]`，而 `workspace_ux_adversarial_qa.rs` 虽通过真实指针驱动单壳，但缺少两个真实 `WorkspaceWindowShell` 挂在同一 `MultiWindowCoordinator` + 共享 `WorkspaceDragCoordinator` 下的端到端拖拽测试 | **单测/L2 + L3.5**：建立双/三真实 `WorkspaceWindowShell` 协同测试夹具，覆盖从主窗拖出嵌套/分屏成真副窗、再从真副窗拖回主窗分屏/嵌套的全生命周期闭环 |

---

## 四、后续架构与修复建议（供主代理拆解实施工单）

1. **OS Z 序穿透根治**：在 `unbound-app` 的 `MultiWindowCoordinator` 与 `WorkspaceDragCoordinator` 引入统一的 `PlatformDragProbe` 注入点；为 `WorkspaceWindowDescriptor` / `LiveWindowEntry` 补充原生 `hwnd: Option<isize>`；在每帧拖拽路由前先调用 `probe_topmost_window_at_point`（排除 `Ghost`、弹窗及正在拖动的源/临时窗），遇到 `ExternalWindow` 或 `None` 直接短路，遇到 `AppWindow` 则精确锁定该单一目标窗。
2. **无预览实时停靠统一收口到 `LiveTabDragSession`**：以 `LiveTabDragSession` 为唯一实时拖拽内核，扩展内容区边缘分屏与 `Alt` 嵌套的实时改树 + 目标窗进入前快照回滚（冻结命中快照防振荡、试停期间延迟破坏性生命周期事件与撤销入栈、临时窗隐藏/复显复用），逐步淘汰 `DockingOverlay` / `LivePreviewRenderMode` 半透明覆盖框，并将 `WorkspaceWindowShell` 切换接入。
3. **嵌套与分屏拖出空白彻底修复**：
   - `LiveTabDragSession::detach_to_new_live_window` 统一复用 `Workspace::from_detached_slot` 拆包，修复 `live_tab_drag.rs:1310-1321` 的 `NodeId(1)` 硬编码；
   - 在 `Workspace::attach_tab_from_transfer` 与 `simulate_cross_window_slot_drop` 中新增 `remap_subtree_ids` 递归重映射 `TabSlotKind::Nested` 内部全部 `NodeId`/`SlotId`；
   - 修复 `WorkspaceWindowShell` 中 `body_desc`/`content_desc` 与 `pane_desc`/`render_split_node` 的 Flex 高度传递及 `SplitPane::with_rect(bounds)` 首帧矩形传入，并禁止 `from_detached_slot` 静默吞错返回空组；
   - 按第 3.2 节盲区清单补齐 L2 集成测试与 `/qa-accept` L3.5 真桌面验收用例。
