---
id: 2026-12-17-list-transition-unified-primitives
kind: breaking
crates:
  - unbound-app
  - unbound-widgets
  - unbound-settings
  - unbound-devtools
adrs:
  - ADR-0129
summary: 升级 ViewBuilder::virtual_list* 签名原生内置稳定业务键 FLIP，新增声明式统一列表原语 ViewBuilder::list / list_with_config、原生 Overlay-aware FLIP 通道与 InputDropdown 浮层统一内核，并落地列表过渡静态防逃逸门禁。
verification:
  - python3 scripts/check_list_transition_hygiene.py --self-test
  - python3 scripts/check_list_transition_hygiene.py
  - cargo nextest run --profile fast -p unbound-app --lib --tests
  - cargo nextest run --profile fast -p unbound-widgets --lib --tests
---

## 变更摘要

- **`unbound-app` — `ViewBuilder::virtual_list*` 破坏性签名升级与声明式统一列表原语**：
  - `ViewBuilder::virtual_list`、`ViewBuilder::virtual_list_fixed`、`ViewBuilder::virtual_list_fixed_with` 直接升级签名，新增 `transition: LayoutTransitionConfig` 与稳定业务键闭包 `item_key: impl FnMut(usize) -> u64`（零兼容层），在虚拟滚动视口内原生提供容器局部坐标 FLIP 与只读 Ghost 退场；
  - 新增默认内置 FLIP 的声明式列表原语 `ViewBuilder::list` 与 `ViewBuilder::list_with_config`（配合 `ListConfig` 与 `ListLayout::{Vertical, Horizontal, Flow}`），强制传入 `scope_id`、`LayoutTransitionConfig` 与稳定业务键闭包 `item_key: impl Fn(&T) -> u64`，底层直接复用 `layout_transition_scope` / `layout_transition_item`（零第二套状态机）；
  - `LayoutTransitionRuntime` 升级原生 **Overlay-aware FLIP 通道**（`reconcile_overlay_widget_snapshot` / `apply_recorded_overlay_flip`），按 `overlay_key` 与真实 `viewport_rect` 统一归组多波 `WidgetOutput.overlays`、叠加合成 `overlay_motion` 与单行 FLIP 变换，并在 Ghost 捕获与重放时保留浮层 `clip_rect` 裁切边界。
- **`unbound-widgets` — `InputDropdown` 浮层统一内核、下拉控件家族与 Tier B 孤岛清零**：
  - 将 `InputDropdown` 升级为内置 FLIP 与 4 条浮层边界抑制契约（首帧 0ms `snap_baseline()` 由 `overlay_motion` 独占进场、关闭即时 `clear_scope()` 清场、切换分段或下拉模式变更 `dataset_epoch` 0ms 瞬切、稳定业务键严禁视觉下标或展示文案）的共享内核；
  - 全面接入 `AddressBar`（面包屑过滤、历史记录、编辑补全三类下拉）、`Combobox`、`Select`、`Cascader`、`SearchBox`、`AutoComplete`、`RichSuggestBox` 与 `TaskHud`，统一基于真实布局计算构造快照并移除硬编码行高/偏移猜测；
  - 彻底清零 6 个 Tier B 快照孤岛（`GridViewDesc`、`ItemsViewDesc`、`TableDesc`、`VirtualGridDesc`、`VirtualMasonryDesc`、`RichSuggestBoxDesc`），全部接通 `UiWidget::layout_transition_snapshot` 与运行时发射管线。
- **内建应用接入与静态防逃逸门禁**：
  - `unbound-settings`（全局搜索结果、快捷键过滤、网络镜像列表）迁至 `ViewBuilder::list*`；Direct-Rect 架构的 `unbound-devtools`（Console / Elements / VRAM 过滤排序）与 `apps/showcase`（组件与图标检索）统一复用 ADR-0129 底层 `WidgetLayoutTransition`（零第二套状态机）；
  - 新增静态门禁 `scripts/check_list_transition_hygiene.py`（已双接线至 `justfile` 与 `.github/workflows/gate.yml`），零容忍拦截快照孤岛、冻结 17 类动态/可过滤控件清单缺口及内建应用裸动态过滤/排序循环。

## 迁移步骤

1. **升级 `ViewBuilder::virtual_list` / `virtual_list_fixed` / `virtual_list_fixed_with` 调用点（补充 `transition` 与稳定 `item_key`）**：

```rust
// Before
ui.virtual_list_fixed(list_key, &virtual_list, |item_ui, idx, _rect| {
    render_row(item_ui, &items[idx]);
});

// After（使用稳定业务键，严禁传 `idx as u64`）
ui.virtual_list_fixed(
    list_key,
    &virtual_list,
    LayoutTransitionConfig::new().with_dataset_epoch(dataset_epoch),
    |idx| stable_layout_item_key("my_list", &items[idx].id),
    |item_ui, idx, _rect| {
        render_row(item_ui, &items[idx]);
    },
);
```

2. **将手写动态过滤/排序列表循环迁至声明式统一列表原语 `ViewBuilder::list*`**：

```rust
// Before（手写循环绕过布局过渡，过滤/排序时 0ms 瞬跳）
for item in &filtered_items {
    ui.card(mix_key(scope_key, item.id), |c| render_card(c, item));
}

// After（默认内置 FLIP + 只读 Ghost 退场 + 滚动/拖拽自动抑制）
ui.list_with_config(
    scope_key,
    &filtered_items,
    ListConfig::vertical(8.0),
    LayoutTransitionConfig::default(),
    |item| stable_layout_item_key("my_cards", &item.id),
    |item_ui, item| {
        item_ui.card(mix_key(scope_key, item.id), |c| render_card(c, item));
    },
);
```

3. **自定义浮层下拉列表复用 `InputDropdown` 统一内核**：
   - 新增可过滤/可排序下拉弹层时优先复用 `InputDropdownDesc` 与 `build_overlay_dropdown_snapshot`，并在 `closed -> open`、`open -> closed` 与模式/分段切换时遵守 4 条浮层边界抑制契约。
   - 若为极端自定义绝对定位舞台（异步尺寸回填瀑布流、框选冻结等）或 Direct-Rect 渲染器，分别保留低层 `layout_transition_scope` / `layout_transition_item` 或直接复用 `WidgetLayoutTransition`，不要另建第二套动画状态机。
