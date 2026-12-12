# 57. 变换感知裁剪、遮蔽态状态冻结与受控滚动单一真源

- **Status**: accepted
- **Related**: [ADR-0087（桌面级焦点树与 Focus Adorner 分层裁剪）](0087-desktop-focus-and-input-arbitration-architecture.md)

## 背景

在长列表、虚拟瀑布流与全窗内容覆盖层（`WindowContentOverlay`）组合使用的桌面场景中，存在三类相互交织的框架级结构隐患：

1. **滚动作用域内裁剪坐标错位**：GPU 剔除着色器（`cull.comp`）与顶点/片元着色器均在应用 `GpuTransform` 后的视口/屏幕空间比较 `ClipNode.aabb`，但 `SceneCollector::push_clip` 与合入 `WidgetOutput::clips` 局部裁剪表时未对内层裁剪框应用 `transform_stack` 栈顶仿射变换，导致滚出初始视口高度后的带局部裁剪子控件在边界被截断一半，继续向下滚动后求交为空而被整块剔除。
2. **不透明覆盖层遮蔽期间误回收底层状态**：不透明 `WindowContentOverlay` 激活时会跳过或剔除 `workspace_content()` 构建，但 `WidgetStateStore::end_frame()` 仍无条件将未访问的底层工作区键判定为已卸载并回收其状态，导致退出覆盖层后底层滚动容器的 `ScrollState` 归零复位。
3. **应用层影子滚动偏移与框架状态漂移**：滚轮、滚动条拖拽与中键自动滚动均直接驱动运行时 `ScrollState` 并消费输入事件，缺少统一的只读/程序化写回 API 与偏移变更事件，迫使应用层维护第二份影子偏移而产生渲染窗口错位与状态撕裂。

## 决策

1. **CPU 侧变换感知裁剪（Transform-Aware Clipping）**：在 `unbound-widgets` 新增 `transform_clip_node`，令 `SceneCollector::push_clip` 与 `SceneCollector::push`（处理 `WidgetOutput::clips` 时）在求交前统一将内层 `aabb_clip`、`world_bounds` 及非退化 `rounded_clip_0/1` 通过当前 `transform_stack` 栈顶变换至视口空间。相比在着色器中为 `ClipNode` 新增 `transform_idx`，CPU 侧收集期一次性折叠零 GPU 额外开销，并同时保持 `cull.comp`、着色器裁剪与无障碍边界一致。
2. **遮蔽态状态冻结（Occlusion State Freeze）**：在 `WidgetStateStore` 新增 `end_frame_with_occlusion(occluding_background)`，首次进入不透明覆盖层遮蔽态时将未访问的既已挂载工作区键记入 `frozen_keys` 免予卸载与状态回收，同时对覆盖层内部新增/关闭的键保持正常挂载卸载周期；退出遮蔽态后清空 `frozen_keys`，工作区无损恢复。
3. **受控滚动单一真源（Controlled Scroll Source of Truth）**：保持运行时 `ScrollState` 为滚动容器的唯一物理真源；在 `AppContext` 暴露 `scroll_offset(key)` 与 `set_scroll_offset(key, Vec2)`，在 `ViewBuilder` 暴露 `scroll_offset(key)`，并在滚轮、滚动条按压/拖拽及中键自动滚动实际改变偏移时派发 `AppEvent::ScrollChanged { target, offset }`。

## 后果

- 所有嵌套在 `ScrollView` / `VirtualList` / `VirtualMasonry` 中的局部裁剪与圆角裁剪在任意滚动深度下均与可见图元严格对齐。
- 进出不透明 `WindowContentOverlay` 不再丢失底层工作区滚动条位置或其他控件局部状态。
- 应用层虚拟化调度、导航缩略图与程序化跳转统一读写运行时 `ScrollState`，不再需要维护独立的影子滚动偏移。
