# 55. 浏览器风格鼠标中键自动滚动（Middle-Mouse Auto-Scroll）

- **Status**: accepted（目标范围已由 ADR-0056 演进扩展至全仓统一 `ScrollableArea` 基础设施）

## 背景

桌面端长文档、列表与画布视图普遍需要浏览器（Chrome / Edge / Firefox）风格的鼠标中键自动滚动（Auto-Scroll）交互。此前 `unbound-ui` 的 `ScrollView` 仅支持滚轮、`ScrollBar` 拖拽及程序化滚动，鼠标中键仅用于 Tab 关闭等局部动作，缺少完整的自动滚动会话、速度曲线、视觉锚点与动态方向光标。

## 决策

1. **运行时全局会话 + 控件层纯数学/视觉分离**：在 `unbound-widgets::scroll` 中实现纯无状态的轴向判定、死区与非线性速度曲线（`compute_auto_scroll_velocity`）、即时滚动状态推进（`ScrollState::scroll_by_immediate`）以及 Fluent 锚点指示器（`build_auto_scroll_anchor_output`）；在 `unbound-app` 的 `AppRuntime` 中维护全局 `AutoScrollSession`，统一仲裁中键按下、事件隔离、帧推进与退出。
   - 相比将自动滚动分散到各个 `ScrollState`，全局会话能够天然保证单会话互斥、跨视口拖拽不中断、激活期间屏蔽底层 Hover/Tooltip/Wheel、消费退出点击以及在所有裁剪区之上绘制锚点浮层。
2. **双模式状态机与速度/时间安全模型（对标 Chromium 与 Firefox 主干实现）**：支持浏览器标准的 `PendingMiddleDown` → `HoldDrag`（移动超过 `6px` 阈值，松开中键退出）与 `ClickLocked`（原地单击中键锁定，再次点击任意鼠标键或按 `Esc` 退出）；死区采用按轴独立的方形死区（每轴 `12.0` DIP），超出死区后按连续归一化幂函数公式 `|v(d)| = 25.0 * ((|d|/12.0)^1.8 - 1.0)`（逻辑像素/秒 `DIP/s`）平滑加速并保持 $C^0$ 连续起步；取消原 `2400 px/s` 硬上限，改为防溢出安全上限 `100_000.0` DIP/s（非有限输入归零）；运行时帧推进对标 Firefox `maxTimeDelta = 100ms` 对单帧 `dt` 钳位至 `[0.0, 0.10]` 秒（非有限 `dt` 视为 `0.0`），防止卡顿或失焦恢复后瞬移到底。
3. **高 DPI 自定义光标 + 系统光标降级**：通过 `unbound_platform::register_custom_cursor` 注册矢量化栅格的中心与八向自动滚动 RGBA 位图光标（热点居中），在无头或不支持自定义位图光标的后端自动降级为系统 `Move` / `NsResize` / `EwResize` / `NwseResize` / `NeswResize`，无需改动底层 `CursorIcon` 枚举 ABI。
4. **中键快捷键目标与中键动作表面的自动滚动抑制契约**：中键按下经 `InputArbiter`（`PointerArbitrationDecision::ShortcutMatch`，详见 [ADR-0046](0046-unified-shortcut-and-trigger-system.md) 与 [ADR-0087](0087-desktop-focus-and-input-arbitration-architecture.md)）合并当前 `FocusScope` 快捷键上下文栈与指针命中目标上下文（`PointerTargetContext`）后，若当前上下文集合中存在匹配该中键和弦的有效快捷键绑定（`has_matching_shortcut_binding`，涵盖默认绑定 `MouseMiddle` `Click` 的可关闭标签页 `TAB_CLOSE_TARGET`——统一覆盖水平 `Tabs` 与垂直 `WorkspaceShell` 标签栏——以及宿主通过 `ViewBuilder::register_pointer_target_context` 声明的中键动作表面），或命中声明了 `suppress_middle_auto_scroll` 的自定义交互视口，则**必须抑制**中键自动滚动会话启动，禁止进入 `PendingMiddleDown` 状态。当用户解绑对应中键快捷键后，若该表面未显式禁用自动滚动（`auto_scroll_disabled` / `suppress_middle_auto_scroll`），中键自动滚动自动恢复生效。

## 后果

- 所有已注册的 `ScrollableArea` 默认获得与桌面浏览器一致的中键自动滚动能力，同时保留按控件关闭（`auto_scroll_disabled`）、自定义视口抑制（`suppress_middle_auto_scroll`）以及已绑定中键快捷键目标优先抑制自动滚动的确定性仲裁边界，彻底消除与标签页中键关闭等快捷键动作的冲突。
- `AppRuntime::next_wake_in` 在自动滚动激活且速度非零时主动返回短唤醒间隔（`8ms`），保证 `WaitUntil` 事件循环在鼠标静止于偏离位置时仍能持续平滑滚动。
