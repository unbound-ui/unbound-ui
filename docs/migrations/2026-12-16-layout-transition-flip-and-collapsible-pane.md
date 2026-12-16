---
id: 2026-12-16-layout-transition-flip-and-collapsible-pane
kind: breaking
crates:
  - unbound-anim
  - unbound-widgets
  - unbound-app
  - unbound-ui
adrs:
  - ADR-0129
summary: 移除旧命令式可折叠分栏入口（collapsible_split_pane_with 等），切换为运行时全托管的声明式对称可折叠分栏/侧栏/Drawer，并新增 FLIP 集合布局过渡原语。
verification:
  - cargo check --workspace
  - 确认已清除 collapsible_split_pane_with / step_collapsible_pane_dirty / preempt_collapsible_pane_on_pointer_down 调用并迁移至声明式 API。
  - 验证集合视图（如有接入）在切换数据集时通过 dataset_epoch 实现 0ms 瞬切，无误触闪烁。
---

## 变更摘要

- **删除旧命令式可折叠面板胶水（零兼容层）**：直接移除 `ViewBuilder::collapsible_split_pane_with`、`step_collapsible_pane_dirty` 与 `preempt_collapsible_pane_on_pointer_down`。
- **新增声明式对称可折叠面板与托管 `Drawer`**：
  - `ViewBuilder::collapsible_split_pane(key, split_pane, side, open, options, first, second)` 同时对称支持 `SplitSide::First`（左/上）与 `SplitSide::Second`（右/下）及 `collapsed_extent > 0.0` 紧凑图标条形态。
  - 新增 `ViewBuilder::collapsible_side_pane`（`Push` / `Overlay`）与运行时自动步进的 `ViewBuilder::drawer`。
  - 暴露只读查询 `ViewBuilder::is_pane_transitioning(key)` 与 `CollapsiblePaneOptions::on_settled`。
- **新增两层 FLIP 集合布局过渡引擎（`MotionCategory::LayoutTransition`）**：
  - `ViewBuilder::layout_transition_scope(scope_key, config, ...)` + `ViewBuilder::layout_transition_item(item_key, ...)`，支持零重排 `Tier1ZeroLayout` 插值、只读 Ghost 退场以及 `dataset_epoch` / `suppressed` 防误触抑制。

## 迁移步骤

1. **将命令式 `CollapsiblePaneAnimator` 胶水替换为声明式 `collapsible_split_pane`**：

```rust
// Before: 应用状态持有 CollapsiblePaneAnimator，并在 Tick / PointerDown 中手工步进与抢占
vb.collapsible_split_pane_with(&self.pane_anim, split_pane, first, second);

// After: 删除应用层动画器字段与手工步进逻辑，直接声明式挂载
vb.collapsible_split_pane(
    key,
    split_pane,
    SplitSide::Second,
    self.inspector_open,
    CollapsiblePaneOptions::default(),
    first,
    second,
);
```

2. **按需为排序/过滤集合视图接入 FLIP 过渡作用域**：

```rust
// After
let cfg = LayoutTransitionConfig::default()
    .with_dataset_epoch(self.current_dir_epoch)
    .with_suppressed(vb.is_pane_transitioning(sidebar_key));

vb.layout_transition_scope(list_scope_key, cfg, |vb| {
    for item in &self.filtered_items {
        vb.layout_transition_item(item.stable_id, |vb| {
            // 渲染条目
        });
    }
});
```

## 验证要点

- 执行 `cargo check --workspace` 确认所有可折叠分栏与 `Drawer` 调用点编译通过。
- 在展开/收起左右侧栏及拖拽分隔条时，确认无手工动画器残留且收敛后进入 0-FPS 休眠。
