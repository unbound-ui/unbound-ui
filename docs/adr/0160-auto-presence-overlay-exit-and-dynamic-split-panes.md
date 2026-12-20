# ADR-0160：自动显隐 Presence、OverlayMotion 双向退场与动态分栏一等原语

- **状态**：已采纳（关联 Issue `unbound-ui/unbound-ui#2483`，子工单 `#2484`–`#2487`）
- **日期**：2026-12-20
- **关联 ADR**：ADR-0107（`CpuRedrawTier`）、ADR-0110（`SingleEnter`）、ADR-0123（五分类 `MotionPolicy`）、ADR-0129（强身份与 `LayoutTransition`）、ADR-0132（单表面所有权）、ADR-0141（`PanelStack` 跳过构建优化）

## 背景

在框架演进过程中，浮层、下拉菜单、模态框与分栏的显隐及拓扑变化存在四类结构性缺口：

1. **浮层关闭 0ms 硬关**：弹层关闭当帧即从运行时状态表中移除，缺少平滑退场、原子包络 Z 序保持与同键快速重开反相衔接。
2. **分栏推挤成本高且缺乏动态多栏一等原语**：可折叠分栏过渡中间帧易触发全树重建与重排，垂直/水平方向切换与基于稳定 `pane_key` 的动态多栏增删重排缺少声明式一等原语。
3. **缺少无节点纯状态机原语**：自定义动效或浮动面板易退化为零尺寸侧栏借壳反模式，产生空容器占位与双份状态机漂移。
4. **策略门控不一致**：工作区壳层 `docking_preview_motion` 仅传递 `reduced_motion: bool`，绕过了框架既有的五分类正交 `MotionPolicy` 门控。

## 核心决策

### 1. 分层默认启用白名单

- **默认自动启用**：浮层/下拉菜单/模态框、`collapsible_split_pane` 与 `dynamic_split_panes`、条件显隐 Presence 容器、`PanelStack` 既有折叠、`LayoutTransition` 列表/网格项。
- **维持现状或显式 opt-in**：`ContentHost` 页面/路由切换维持既有 `SingleEnter`（`DualSlide` / `CrossFade` 维持 opt-in）；纯静态 `split_pane_with` 保持静态布局语义。
- **永不自动动画**：无稳定 `key` 的瞬态匿名节点、虚拟化滚动复用槽位、纯文本或装饰叶子节点。

### 2. 统一状态机、抑制位掩码与 Ghost 策略（`unbound-anim`）

- **`PresencePhase`**：`Entering | Settled | Exiting`，支持 `reverse_to_exit()` 与 `reverse_to_enter()` 在任意中途进度平滑反相衔接。
- **`PresenceSuppressionReason`**：单一可组合位掩码，覆盖 `COLD_START`、`SCOPED_FREEZE`、`RESIZE`、`VIRTUAL_REUSE`、`DATASET_EPOCH_CHANGE`、`DRAG_PREEMPT`、`POLICY_DISABLED` 与 `PARENT_TRANSITION_ACTIVE`。任一位命中即 0ms 瞬切、立即 `clear()` 活跃 Ghost 且不请求连续帧唤醒。
- **`GhostPolicy`**：提供 `Snapshot`（标准只读图元快照）、`ShellPlaceholder`（安全壳层占位淡出，外部纹理/媒体/3D/自定义绘制视口默认，严禁保活外部纹理句柄）与 `Suppress`（显式禁用退场 Ghost）。
- **`PopupSlideMotion` 与 `MotionToken::PopupSlideExit`**：升级为双向状态机并补充快速收起令牌（Accelerate，110–120ms）。

### 3. OverlayMotion 只读 Ghost 退场生命周期（`unbound-app`）

- 关闭当帧先完成 `OverlayManager` 退栈、焦点恢复与 `HitRegion` 释放，再按策略采集只读图元切片完成退场重放；严守 `!(live_mounted && ghost_active)`，退场期零交互残留、零焦点劫持、零 `UiWorld` 节点滞留。
- 退场 Ghost 锁定关闭前快照 `z_base`，严守 `[z_base, z_base + 63]` 原子包络；模态内下拉退场不穿透至下层模态背后；零新增 `split_z` 毛玻璃 tier，严守 `MAX_BACKDROP_TIERS = 4`。
- 复用 `shadow_safe_clip_rect`（`POPUP_SLIDE_SHADOW_BLEED_DP = 32.0`）并与父级裁剪框求交。
- 同 `panel_key` 在退场未收敛时重开：立即取消活跃 Ghost，沿当前进度平滑反相切回 `Entering`。
- 全程守住 `CpuRedrawTier::Tier1ZeroLayout`，仅置位 `DirtyFlags::PAINT`、严禁 `force_rebuild = true` 或 Taffy 重排；收敛后精确满足 `has_active_animations() == false` 与 `DirtyFlags::NONE`。

### 4. 无节点原语、自动抑制广播与动态分栏一等原语（`unbound-app`）

- **`use_presence_motion(key, open, options)`**：无节点纯状态机原语（零 `UiWorld` 节点、零布局槽位、零空节点描述）。
- **`TransitionScopeContext`**：`ViewBuilder` 维护轻量栈式上下文，分栏/动态多栏/侧栏过渡期自动向子树广播 `ParentTransitionActive`，提供 `is_in_layout_transition()` 并向后兼容保留 `is_pane_transitioning(key)`；下游 `layout_transitions` 默认据此抑制次级 FLIP，同时保留 `PanelStack` 进度 `< 0.01` 跳过 `body` 构建优化（ADR-0141）。
- **`collapsible_split_pane`**：解耦只读 Ghost 退场、支持水平↔垂直方向切换交叉淡出（同帧并发时抢占合并为方向切换），推动 Push 过渡中间帧迈向 `Tier1ZeroLayout`。
- **`dynamic_split_panes`**：按稳定 `pane_key` 识别新增/移除/重排/方向变更，关闭副栏当帧立即卸载业务子树并回收数据源，受 `MAX_ANIMATED_ITEMS = 96` 预算护栏约束。

### 5. `docking_preview_motion` 五分类策略收口（`unbound-widgets` / `unbound-app`）

- 将 `WorkspaceDockingPreviewMotionState::{resolved_motion, set_target, step}` 及 `WorkspaceWindowShell::set_docking_preview_target_with_policy` 统一升级为显式传入完整 `MotionPolicy`，移除仅传 `reduced_motion: bool` 的遗留接口。
- 透明度淡入淡出归属 `MotionCategory::SurfaceFade`，预览矩形象限切换 ease-out 插值归属 `MotionCategory::Movement`；单分类关闭仅退化对应通道，双关、`enabled == false` 或 `reduced_motion == true` 时严格 0ms 瞬切。

## 已否决方案及原因

- **全节点隐式 Presence / `ViewBuilder` 隐式 `if/else` 拓扑 diff**：违背 ADR-0110 `SingleEnter` 与 ADR-0129 强身份原则，冷启动与数据换代易误触并击穿帧预算。
- **Push 分栏继续每帧 `FullRebuild`**：违背 ADR-0107 纯视觉过渡禁 `force_rebuild` 约束，CPU 耗时随整树节点数线性劣化。
- **延迟卸载 / 保活 `OverlayEntry` 或业务侧保活活体子树**：容易在命中、Esc、焦点树与状态存储路径漏网导致幽灵吃点击、悬空句柄 panic。
- **各子系统独立布尔抑制位**：易出现跨子系统漏判与撕裂态。
- **退场 Ghost 统一压入固定底层**：会导致模态内下拉退场穿透到模态遮罩背后。
- **退场期保留独立 `BackdropRequest` / `split_z`**：连续开关 4 个以上浮层会击穿 `MAX_BACKDROP_TIERS = 4`。
- **同键重开丢弃 Ghost 从 `t = 0` 重播**：快速连点会产生跳变回弹与闪黑。
- **一刀切绑定单一动效分类**：无法正交门控 `Movement` 与 `SurfaceFade`，违背 ADR-0123。
- **退场期保活外部纹理句柄或回调 `paint`**：存在悬空句柄、异步销毁竞态与显存泄漏风险。
- **方向切换默认 0ms 瞬切或几何旋转/非等比拉伸**：前者产生轴向硬跳，后者造成子内容畸变。
- **为 `collapsible_side_pane` 增加 `headless` 标志位**：保留空容器占位并产生双份状态机漂移风险。

## 权衡与后果

- **收益**：浮层与分栏动画语义统一收敛至五分类策略与单一抑制位掩码；关闭当帧零延迟释放业务子树与交互热区；外部纹理零悬空风险；`showcase` 提供可复现交互验证场景。
- **兼容性**：`WorkspaceWindowShell::set_docking_preview_target_with_reduced_motion` 已替换为 `set_docking_preview_target_with_policy`；`WorkspaceDockingPreviewMotionState::{resolved_motion, set_target, step}` 改为接收 `MotionPolicy`。详见 `docs/migrations/2026-12-20-auto-presence-overlay-exit-and-dynamic-split.md`。
