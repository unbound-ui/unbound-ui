# 内置泛化工作区引擎、受控 N 路分屏与实时停靠布局预览

- **Status**: accepted

桌面应用若各自在应用层拼装工作区布局树、分屏比例同步与多窗停靠，极易演变成双份状态机、跨窗撕出串台与测试绕过命中链路的长期维护负担。因此决定在框架内新增零 GPU、零平台依赖的纯逻辑 crate `unbound-workspace`，将泛化工作区拓扑、五步原子布局事务（`Clone → Mutate → Normalize → Validate → Commit`）、停靠候选计算、进程级 4 态标签关闭历史（`ClosedTabHistory`）与策略配置（`WorkspacePolicy`）下沉为框架一等内置能力，并与 `unbound-widgets` / `unbound-app` 形成统一闭环。

## 关键架构裁决

1. **N 路同向展平分屏与受控单一事实源**：工作区树采用 N 路 `Split(orientation, children, weights)`，归一化时自动展平同向子分屏，拖动第 `i` 根分隔条仅调整相邻两栏权重且不影响其他兄弟栏。`SplitPane` / `MultiSplit` 全面改为受控模式，每帧消费工作区树权重作为唯一事实源，分隔条由框架原生指针捕获接管（彻底修复父/子键与非冒泡 `Drag` 错配）；拖动中执行比例 `[0.20, 0.80]` 与最小像素（默认 `180dp`，小窗退化为 `pair_extent / 2`）双钳制、等分磁吸（`gap * 2`）、双击复位与纵向顶部死区避让，松手单次提交事务。
2. **多层嵌套工作台与单窗格壳层融合**：两者均作为框架可配置一等能力内置。嵌套工作台（`TabSlot::Nested`）支持 `Alt` 停靠、多标签/分屏副窗回靠与显式命令创建，默认 `max_nesting_depth = 3`、强制防循环自嵌套、未固定且未命名时剩最后 1 个普通 `Page` 自动拆包坍缩；内部普通标签启用 `RootEdge` 免疫（允许拖入外层标签栏或拖出独立窗），后台未激活嵌套按祖先 `active_slot` 链路严格隔离，渲染层固化级联 `top_inset`、按深度递进主题视觉 Token 与节点级 `min_size = 0 + CLIP`。
3. **冻结基准树驱动的实时停靠（已由 Spec #1137 升级为无预览实时停靠）**：为发挥框架高帧率渲染优势并彻底避免“布局一让位就把光标下热区移跑”的反馈振荡，起拖及切换目标窗时冻结 `BaselineHitSnapshot` 专用于热区命中计算，滚轮与 `↑`/`←`（上浮外层）、`↓`/`→`（下钻内层）实时切换嵌套层级（移动超 `72dp` 自动复位）。原半透明停靠预览框与高亮边框方案已于 Spec `#1137` 正式废除，升级为下文所述的**无预览实时停靠**。
4. **同窗零重建、精确生命周期事件与 4 态关闭历史**：同窗内始终以 `ContentId` 作为稳定渲染键保证零重建；事务提交产出 `WorkspaceLifecycleEvent` 取代宿主手写全树孤儿扫描，并内置 `before_close` 拦截钩子与空副窗帧尾异步销毁。进程级 `ClosedTabHistory` 按时间倒序记录 `SingleTab`、`BatchTabs`、`NestedWorkbench`、`ClosedWindow` 四态复合条目（仅存轻量纯数据快照，默认上限 50 条，支持跨重启持久化与 `persistable: false` 隐私豁免），恢复时沿 `RestoreAnchor` 优雅降级。
5. **开箱即用扩展契约（`WorkspaceDelegate`）与标准窗口分层**：宿主只需实现 `tab_meta` 与 `render_content` 两项必填方法即可运行完整工作区，其余单例、克隆（含 `Ctrl+拖拽` 复制与嵌套递归过滤克隆）、状态快照、菜单扩展与关闭策略均为带默认值的可选钩子。`WorkspaceWindowShell` 固化标准 Z 序插槽（含 `WindowContentOverlay` 并在激活时屏蔽底层工作区拖拽）与统一 `Esc` 取消优先级链。

## 修订说明（Spec #1137）

针对多窗停靠实践中暴露的半透明预览框视觉割裂、第三方窗口遮挡穿透、拆出嵌套/分屏子树白屏及试停期窗口闪烁问题，本 ADR 新增以下强制架构契约：

1. **废除半透明 Dock 预览框，升级为无预览实时停靠**：
   - 彻底移除半透明 Dock 区域预览框、高亮边框与悬停提示胶囊，拖拽悬停候选目标窗时直接对真实工作区树执行实时试停靠，界面仅保留标签栏内 `2px` 主题色插入线与禁止态系统 `CursorKind::NotAllowed` 光标。
   - 沿用并固化冻结目标窗 `BaselineHitSnapshot` 命中机制，叠加 `12dp` 退出滞回防抖；标签栏合入采用 `0ms` 即时响应，四边分屏与 `Alt` 嵌套采用 `80ms` 防掠过延迟，避免指针快速划过时误触布局重排。
2. **跨进程 OS 顶层窗口 Z 序唯一权威命中与不穿透短路**：
   - 屏幕级窗口命中必须以操作系统真实顶层窗口堆叠顺序为唯一权威（Win32 顶到底扫描、Linux X11 `_NET_CLIENT_LIST_STACKING`），并显式排除被拖源窗、拆出临时窗、幽灵窗、原生弹窗与不可命中窗。
   - 当 OS 探测命中的是第三方应用窗口（`ExternalWindow`）或桌面空白（`DesktopBlank`）时，立即短路为窗外自由空间，严禁穿透命中被遮挡的底层自有窗口；命中自有窗口（`AppWindow`）时锁定该单一顶层自有窗；在 Wayland 或无头环境返回 `Unsupported` 时，回退至进程内 **MRU（最近激活序）** 替代旧注册序。
3. **试停期隐藏复用与撤销栈洁净不变量**：
   - 拆出临时窗与单标签源窗在跨窗试停吸回期间统一执行隐藏复用保护（不销毁 Swapchain），光标移出目标窗即刻复显，仅在最终松手提交或取消时统一清理或回收。
   - 拖拽试停期间产生的所有实时试停靠变更与 `Esc`/右键/中断取消回滚均不得写入撤销栈或 `ClosedTabHistory`，仅最终提交动作记录历史。
4. **嵌套/分屏子树拆窗解包与跨窗递归 ID 重映射契约**：
   - 由拆出槽位构造新工作区（`Workspace::from_detached_slot`）改为返回 `Result`，拒绝空子树并严禁静默构造空白窗口。
   - 跨窗停靠与整窗合并时必须递归重映射被移入子树内全部 `NodeId` 与 `SlotId`（消除跨窗 ID 碰撞），并递归收集子树内全部叶子 `ContentId` 完成业务内容迁移；窗口内容壳层锁定主区域定高并在渲染分屏节点时显式锁定首帧矩形，杜绝嵌套与分屏子树拆出后高度塌陷或白屏。

## Considered Options

- **仅在框架层修补 `SplitPane` 与 `Ghost`，把工作区树与停靠编排留在应用层**：无法消除各应用重复维护双份 `DockOverlayState`、分屏比例同步队列与孤儿扫描的根因，故否决。
- **采用纯二叉树分屏**：连续 3 栏同向分屏时拖动左侧分隔条会按比例挤压右侧全部子栏，且难以提供直观的多等分磁吸，故选用 N 路同向展平。
- **在实时预览中直接拿变形后的布局做命中测试**：会触发剧烈热区振荡，故强制采用「冻结基准树命中 + 实时试停靠渲染」分离。
- **继续保留半透明 Dock 区域预览框叠加在实时布局之上**：半透明遮罩与真实分屏结果存在视觉双轨割裂，且易掩盖布局塌陷缺陷，故在 Spec `#1137` 中彻底废除。

## Consequences

- `unbound-workspace` 保持纯逻辑零渲染依赖，所有拓扑、嵌套、无预览实时试停靠、递归重映射与关闭历史不变量均可在毫秒级单测中完备覆盖。
- 所有分屏拖动、壳层融合、Z 序不穿透短路与无预览实时停靠测试遵循三层防假绿验收口径（L1/L2 纯逻辑单测、多窗虚拟桌面夹具对抗测试及 L3.5 真实桌面像素级非空白校验），严禁手工伪造目标节点 `AppEvent::Drag` 绕过命中链路。
- 关联规格追踪：Ref #373, #1137, #1448, #2256（`WorkspaceShell` N 路分屏与 `SplitPane` / `MultiSplit` 统一收口至唯一分割条原语 `SplitterBar` / `emit_splitter_bar`，删除私有 `MultiSplitGutterWidget` 并接入 `scripts/check_splitter_hygiene.py` 静态门禁）。

## 修订说明（Spec #1448）

1. **受管多窗宿主门面收口与旧预览/停靠链路零兼容清退**：
   - 新增一等受管多窗门面 `MultiWindowWorkspaceHost<D: WorkspaceDelegate>` 统一收口多窗 `WorkspaceWindowShell` 映射、共享 `WorkspaceDragCoordinator`、跨窗 `ContentId` 实时渲染与单窗围栏延迟回收。
   - 彻底清退 `unbound-widgets` 旧独立 `DockArea` / `DockOverlayState` / `DockCandidatePane` / `DockHover` 控件及 `WorkspaceWindowShell` 旧 `WindowDragSession`（`500ms` / `0.55`）与 `live_preview` 双轨分支，单窗、多窗与整窗拖拽全量运行于 `LiveTabDragSession` 无预览实时停靠引擎。
