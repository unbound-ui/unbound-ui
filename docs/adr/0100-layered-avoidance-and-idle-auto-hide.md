# ADR-0100：正交分层 UI 自动避让与指针空闲自动隐藏契约

**Status**: accepted

**Related**: [ADR-0060（统一浮层通道与五段式 Z 域分层不变量）](0060-unified-overlay-surface-channel-and-z-band-invariants.md)、[#543](https://github.com/unbound-ui/unbound-ui/issues/543)、[#544](https://github.com/unbound-ui/unbound-ui/issues/544)、[#1101](https://github.com/unbound-ui/unbound-ui/issues/1101)、[#1208](https://github.com/unbound-ui/unbound-ui/issues/1208)、[#2440](https://github.com/unbound-ui/unbound-ui/issues/2440)、[#2441](https://github.com/unbound-ui/unbound-ui/issues/2441)

## Context

`unbound-ui` 已通过 ADR-0060 建立五段式 `ZBand` 深度硬分区与 `OverlaySurface` 浮层通道，解决了浮层遮挡与裁剪逃逸问题。但在沉浸式画布、媒体播放器与多 HUD 浮动工作台场景下，仍存在两类高频共性缺口：

1. **同层浮动 Chrome 互相重叠**：工具栏、播控条、浮动信息卡、缩略导航等浮动 UI 若依赖应用各自硬编码几何分支，扩展困难；若强行按 `ZBand` 互相推挤，又会导致弹出的右键菜单、弹窗或 Toast 把底层常驻 HUD 推得四处乱跑；而视口收窄时仅支持刚性位移会导致大量面板过早落入重叠，应用侧又缺少跨层单向安全排除区与尺寸平滑过渡能力。
2. **指针静止自动隐藏与光标隐藏缺失**：沉浸式视口需要在指针静止一段时间后将浮动 Chrome 淡出并同步隐藏光标，但框架层尚无 `CursorIcon::Hidden` 变体，也缺少统一处理防抖阈值、悬停/弹窗抑制、`reduced_motion` 瞬切与 `next_wake_in` 定时唤醒（避免空转高刷）的空闲自动隐藏状态机；且自动隐藏与自动避让存在直接耦合——淡出控件若突然释放避让占位，会导致同层可见兄弟控件剧烈跳动。

## Decision

1. **引入正交于 `ZBand` 的分层 UI 自动避让纯函数内核（`AvoidanceLayerId` + `LayeredAvoidanceSolver`）**：
   - `AvoidanceLayerId` 与五段式 `ZBand` 严格正交：同一 `AvoidanceLayerId` 内的节点按角色顺序 `Fixed > Dragging > Movable`、`priority` 降序与最近交互活跃序号 `last_active_seq`（同优先级时淘汰最久未交互的 LRU 节点）自动避让、互不重叠；`Dragging` 角色可高优推开同层 `Movable` 兄弟，同时自身仍受同层 `Fixed` 硬障碍、`ExclusionZone` 与 `safe_area` 硬约束；不同避让层之间完全互不干扰。
   - **四级渐进退让阶梯（`AvoidancePlacementState`）**：`LayeredAvoidanceSolver` 保持纯函数无状态内核，对可移动节点依次执行：
     1. **第 1 级（`Full`）**：保持完整期望尺寸，依次尝试首选位 → 方向偏好迭代滑移 → 安全区镜像换边；
     2. **第 2 级（`Shrunk`）**：若声明了 `min_size` 与 `shrink_axes`（`None` / `Horizontal` / `Vertical` / `Both`），在允许轴向内弹性压缩至 `min_size` 并优先保留最大可用面积；
     3. **第 3 级（`Degraded(usize)`）**：按序尝试 `degraded_variants`（上限 3 档降级形态尺寸），命中无冲突落位即早停；
     4. **第 4 级（`OverflowPolicy`）**：默认 `OverflowPolicy::OverlapFallback` 回退至安全区内总重叠面积最小的落位（`Overlapped`），绝不擅自隐藏用户界面；显式声明 `OverflowPolicy::Suspend` 的节点标记为 `AutoSuspended` 且不占用同层 `placed` 空间，将剩余槽位让渡给后续可容纳节点。
   - **单向跨层排除区（`ExclusionZone`）与安全内缩（`safe_insets`）**：`AvoidanceLayoutConfig` 支持注入单向跨层 `ExclusionZone` 或通过 `with_safe_insets` 扣减安全区，使 `POPUP` 等独立避让层能够单向避开底层播控条、底栏等固定占位，而反向绝不推挤底层常驻 Chrome，消除业务侧重复硬编码底边距魔数。
   - **临时渲染矩形与双维平滑过渡（`AvoidanceRectAnimator`）**：求解结果仅产出相对 `desired_rect` 的临时落位矩形与偏移量，绝不覆写调用方持久化的用户自定义坐标；原仅支持位移插值的 `AvoidanceOffsetAnimator` 已零兼容替换为 `AvoidanceRectAnimator`，同时平滑插值 `origin` 与 `size`，支持 `reduced_motion` 与 `snap_immediately` 瞬切模式（如窗口连续缩放帧）。
   - **连续扫掠拖拽硬阻挡原语（`solve_drag_constraint`）**：移除存在穿模、缺间距、多障碍顺序依赖与抓点漂移缺陷的旧轴分离辅助函数，统一提供无状态纯函数 `solve_drag_constraint(prev_valid, desired_origin, safe_area, gap, hard_obstacles, policy) -> DragConstraintResult`（默认 `DragBarrierPolicy::HardSlide`，预留 `SlideOrJumpOver`）。拖拽期基于锚定虚拟期望坐标 `desired_origin` 执行连续 Swept AABB 推演并按 `gap` 外扩硬障碍严格贴边滑移，起手已重叠时首帧最小位移投影脱困，保证拖进障碍再回拉零漂移、松手零回弹。
2. **隐藏态默认保留避让占位不变量（`keeps_footprint_when_hidden = true`）**：
   - 浮动 UI 因空闲自动隐藏或声明式强制隐藏进入视觉淡出态时，默认继续保留同层避让占位，仅做不透明度淡出与命中穿透，保证同层常驻或豁免隐藏的兄弟控件绝不发生位移跳动。
3. **补齐跨平台隐藏光标与通用空闲自动隐藏控制器（`CursorIcon::Hidden` + `IdleAutoHideController`）**：
   - 在 `unbound-abi`（`NodeCursorIcon::Hidden`）、`unbound-input`（`CursorKind::Hidden`）与 `unbound-platform`（`CursorIcon::Hidden`，Win32 `SetCursor(NULL)`、Wayland `set_cursor(None)` 及无头编码）统一提供隐藏光标原语。
   - 在 `unbound-app` 提供 `IdleAutoHideController` 纯状态机（`Visible` / `FadingOut` / `Hidden` / `FadingIn`），统一管理空闲超时（默认 `2500ms`）、淡出/淡入时长（`250ms` / `120ms`）、移动防抖（`4dp`）、`reduced_motion` 瞬切、外部抑制原因（悬停/弹窗/拖拽/焦点/自定义抑制）以及 `next_wake_in()` 定时唤醒。
4. **声明式强制隐藏与唤醒屏蔽契约（`force_hidden`）**：
   - `IdleAutoHideController` 新增与 `IdleAutoHideSuppressors` 正交的布尔状态 `force_hidden`（默认 `false`），暴露 `set_force_hidden(&mut self, force_hidden: bool, policy: MotionPolicy)` 与 `is_force_hidden(&self) -> bool`，由宿主每帧根据自身权威状态单向投影覆盖，不引入命令式引用计数或令牌集合。
   - **分级优先级（从高到低）**：
     1. 交互阻断抑制：`suppressors.popup_open || suppressors.text_focused`（杜绝弹窗或输入框被连带隐藏导致盲操作）；
     2. 声明式强制隐藏：`force_hidden`；
     3. 一般保活抑制：`suppressors.hovering_chrome || suppressors.dragging || suppressors.custom_suppressed`；
     4. 静止倒计时。
   - **独立于 `config.enabled` 的有效强制隐藏语义**：定义 `effective_force_hidden = force_hidden && !(suppressors.popup_open || suppressors.text_focused)`。即使 `config.enabled == false`，有效强制隐藏仍驱动状态机淡出/瞬切（遵循 `MotionPolicy`）至并保持 `Hidden`；`set_config` 切换至禁用态时不得绕过有效强制隐藏强行拉回可见。
   - **唤醒屏蔽与光标隐藏门控**：有效强制隐藏期间，`on_pointer_move`、`on_pointer_click` 与 `reset_idle_timer` 均不得触发唤醒或重置倒计时（`on_pointer_move` 与 `on_pointer_click` 在坐标有限时仅更新 `last_wake_pos` 锚点，`on_pointer_move` 返回 `false`）；`next_wake_in()` 在 `FadingOut` 等未完成隐藏态返回 `Some(Duration::ZERO)`，在 `Hidden` 态返回 `None`；`is_hit_testable()` 在 `Hidden` 态返回 `false`；`should_hide_cursor()` 维持仅由 `config.enabled && config.hide_cursor && matches!(phase, Hidden)` 门控。
   - **退出 `force_hidden` 恢复边界**：若 `config.enabled == false`，立即恢复 `Visible`（`opacity = 1.0`, `idle_elapsed_sec = 0.0`）；若 `config.enabled == true` 且命中任一抑制条件，按常规 `wake(policy)` 恢复可见；若 `config.enabled == true` 且无任何抑制条件，保持当前 `Hidden`（或未完成淡出）态，等待下一次有效指针移动、点击或显式唤醒。

## Considered Options

- **直接复用 `ZBand` 作为避让层**：会导致同一 `ZBand` 内的弹窗/菜单与浮动 HUD 互相推挤，破坏预期叠放行为，予以否决。
- **默认由框架强制隐藏低优先级节点**：框架无法擅自替所有控件决定重要程度，故默认保留 `OverflowPolicy::OverlapFallback`，仅在节点显式声明 `OverflowPolicy::Suspend` 时才允许自动挂起。
- **保留仅插值平移的 `AvoidanceOffsetAnimator` 并新增兼容壳**：旧动画器在全仓无生产调用且无法过渡压缩/降级后的宽高变化，零兼容直接替换为 `AvoidanceRectAnimator` 可避免双轨维护。
- **自动隐藏时释放避让占位**：鼠标每次静止与晃动都会让常驻/暂停态控件跟着来回跳动，视觉干扰严重，予以否决。
- **命令式 Reason / RAII Token 集合或双层混合 API 实现强制隐藏**：多事件分支下易漏释放导致永久卡死隐藏，双层 API 还会制造双真源冲突，予以否决。
- **退出 `force_hidden` 后无条件立即淡入 `Visible`**：在 `config.enabled == true` 的高频瞬时切换场景下会反复闪烁干扰视线，予以否决。

## Consequences

- 应用层可直接通过声明式 `AvoidanceItem` 获得跨层隔离、单向 `ExclusionZone`、四级渐进退让（滑移 → 弹性压缩 → 形态降级 → 重叠回退/自动挂起）、LRU 淘汰与 `AvoidanceRectAnimator` 双维平滑归位能力，不再手写硬编码避让分支或重复底边距魔数；
- 沉浸式视口与媒体播放控件可复用 `IdleAutoHideController` + `CursorIcon::Hidden` 与 `next_wake_in()`，实现零空转功耗的平滑淡出/淡入、声明式强制隐藏与光标隐藏，且与分层避让天然零抖动协同。
