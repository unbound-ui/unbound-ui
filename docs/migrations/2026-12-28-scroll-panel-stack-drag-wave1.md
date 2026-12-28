---
id: 2026-12-28-scroll-panel-stack-drag-wave1
kind: new-system
crates:
  - unbound-widgets
  - unbound-app
summary: 滚动弹簧边界同步收敛与 `OverscrollBehavior` 显式防冒泡、`PanelStackOverflowPolicy::CompressToViewport` 视口压缩布局与侧边栏静息零分隔、以及 `SceneSnapshotSource` 原样子树快照拖拽预览管线。
verification:
  - cargo test -p unbound-widgets -p unbound-app --lib --tests
---

## 变更摘要

- **滚动边界收敛与防冒泡（`unbound-widgets` / `unbound-app`）**：
  - `ScrollState` 在到达边界时同步钳位弹簧位置与速度，避免静息无位移 `reclamp` 误唤起自动隐藏滚动条。
  - 新增 `OverscrollBehavior`（`Auto` / `Contain`，由 `unbound_widgets::OverscrollBehavior` 与 `unbound_app::prelude::OverscrollBehavior` 导出），支持通过 `ScrollViewConfig::with_overscroll_behavior`、`ScrollBarDesc::with_overscroll_behavior` 与 `FixedVirtualList::with_overscroll_behavior` 显式阻断滚轮向祖先滚动容器冒泡。
- **面板栈视口压缩与侧边栏静息零分隔（`unbound-app`）**：
  - 新增 `PanelStackOverflowPolicy`（`ScrollOuter` / `CompressToViewport`，由 `unbound_app::prelude::PanelStackOverflowPolicy` 导出）及 `PanelStackConfig::with_overflow_policy`，在 `CompressToViewport` 模式下跳过外层滚动容器，按各面板最小高度预算将全部已展开面板压缩进当前视口。
  - `PanelStack` 与侧边栏分隔条在静息态关闭多余分隔线，仅在悬停或拖拽调整时显示指示线。
- **窗内拖拽原样子树快照预览（`unbound-widgets` / `unbound-app`）**：
  - 新增 `SceneSnapshotSource`（`unbound_widgets::SceneSnapshotSource`）缓存上一帧场景图元区间，并在 `ViewBuilder` 提供 `capture_element_snapshot`、`capture_drag_snapshot_composite`、`mount_drag_snapshot_preview_overlay` 与 `clear_drag_snapshot_preview`。
  - `PanelStack` 与 `NavigationView` 窗内重排自动接入原样子树快照预览，并修复兜底幽灵条标题省略号渲染。

## 迁移步骤

- 现有调用方完全兼容，默认保持 `OverscrollBehavior::Auto` 与 `PanelStackOverflowPolicy::ScrollOuter`。
- 需阻断嵌套列表或滚动容器向父级冒泡滚轮时，在 `ScrollViewConfig` 或 `FixedVirtualList` 上链式调用 `.with_overscroll_behavior(OverscrollBehavior::Contain)`。
- 需让侧边面板栈在视口内按最小高度自动压缩而非产生外层滚动条时，在 `PanelStackConfig` 上调用 `.with_overflow_policy(PanelStackOverflowPolicy::CompressToViewport)`。
- `PanelStack` 与 `NavigationView` 拖拽重排会自动启用原样子树快照预览；自定义拖拽浮层可直接调用 `ViewBuilder::mount_drag_snapshot_preview_overlay` 与 `ViewBuilder::clear_drag_snapshot_preview`。
