---
id: 2026-12-19-panel-stack-dividers-and-duotone-star
kind: new-system
crates:
  - unbound-icons
  - unbound-widgets
  - unbound-app
adrs:
  - ADR-0078
  - ADR-0141
summary: 新增通用 T1 主题双色预设 DuotonePreset::Star（Secondary + ICON_ACCENT 双层语义着色）；为 PanelStackConfig 新增 show_dividers 开关（默认 true）与 .with_dividers(bool)，Sidebar 变体关闭分割线时改以 4px 组间呼吸间距替代并同步计入高度求解；将 PANEL_STACK_ICON_SIZE 光学对齐至 16.0px。
verification:
  - python3 scripts/check_icon_motion_hygiene.py
  - python3 scripts/check_no_dot_stamping.py
  - cargo clippy --no-deps -p unbound-icons -p unbound-widgets -p unbound-app --all-targets -- -D warnings
  - cargo nextest run -p unbound-icons
  - cargo nextest run -p unbound-widgets -E 'test(panel_stack) | test(color_duotone)'
  - cargo nextest run -p unbound-app --lib --tests -E 'test(panel_stack)'
---

## 变更摘要

- **`unbound-icons`**：新增通用 T1 双色预设 `DuotonePreset::Star`（`ViewerAndMedia` 分类，外框 `IconLayerColor::Secondary` + 星心 `Token::ICON_ACCENT`，零硬编码色；`default_motion_profile() == PulseScale`，`motion_rig() == None`），`DuotonePreset::ALL` 扩充至 47 项。
- **`unbound-app`**：`PanelStackConfig` 新增公开字段 `pub show_dividers: bool`（默认 `true`，保持 100% 向后兼容）及链式构建器 `.with_dividers(bool)`、`.effective_panel_gap()`；当 `PanelStackVariant::Sidebar` 且 `!show_dividers` 时跳过面板底部 `1px` `DividerDesc::rule()` 绘制，改以 `4px` 组间垂直呼吸间距替代并精确计入 `compute_panel_stack_layout` 高度求解。
- **`unbound-widgets`**：将 `PANEL_STACK_ICON_SIZE` 从 `14.0` 调整为 `16.0`，与命令栏及导航树 16px 图标体系光学对齐；`Balanced` 32px 行高、12px M2 `Quarter90` chevron、前置图标严格 M0 静默及 4px 圆角悬停/按压态保持不变。

## 迁移步骤

1. **下游应用（如侧栏分组）按需启用无分割线模式与 `DuotonePreset::Star`**：

```rust
let config = PanelStackConfig::new(scope, scroll_persistence)
    .with_variant(PanelStackVariant::Sidebar)
    .with_dividers(false);

let fav_item = PanelStackItem::new("favorites", "Favorites")
    .with_icon(WidgetIcon::duotone_source(DuotonePreset::Star));
```

2. 若下游存在穷尽匹配 `DuotonePreset` 或硬编码 `DuotonePreset::ALL.len() == 46` 的代码，需补齐 `DuotonePreset::Star` 分支或更新为 `47`。
