---
id: 2026-12-17-remove-deprecated-widgets-popup-and-pill-filter
kind: breaking
crates:
  - unbound-widgets
adrs:
  - ADR-0126
  - ADR-0127
summary: 物理移除 `unbound-widgets` 过渡期废弃的 `PopupDesc` / `emit_popup*`、`WidgetCatalogId::Popup` 与 `ButtonDesc::pill_filter`，并收紧静态防回潮门禁至全局零例外。
verification:
  - cargo check --workspace
  - cargo nextest run -p unbound-widgets --lib --tests
  - python3 scripts/check_overlay_hygiene.py && python3 scripts/check_overlay_hygiene.py --self-test
  - python3 scripts/check_showcase_visual_hygiene.py && python3 scripts/check_showcase_visual_hygiene.py --self-test
---

## 变更摘要

- **彻底物理删除历史非锚定弹层 API**：删除 `crates/unbound-widgets/src/popup.rs` 模块、`PopupDesc`、`emit_popup`、`emit_popup_with_shaper` 顶层导出以及 `WidgetCatalogId::Popup` 目录变体（无空壳别名或重定向包装）。
- **彻底物理删除胶囊筛选按钮逃生口**：删除 `ButtonDesc::pill_filter` 构造器及其旧兼容单元测试。
- **同步展台、控件清单与静态门禁**：移除展台中的 `WidgetCatalogId::Popup` 目录条目（保留 `apps/showcase/src/parity.rs` 已切至官方 `emit_popover` 的 `"Popup"` 像素对照基线），同步更新 `docs/winui3-control-inventory.md` 统计（233 → 232，Baseline 110 → 109，ReferenceBacked 139 → 138），并移除 `check_overlay_hygiene.py` 与 `check_showcase_visual_hygiene.py` 中的旧定义/演示舞台豁免白名单。

## 迁移步骤

1. **将 `PopupDesc` / `emit_popup*` 迁移至官方浮层原语（`Flyout` / `Popover` / `FloatingSurface`）**：

```rust
// Before
let desc = PopupDesc::new(rect, "Quick Inspector", "Details");
let out = emit_popup(node, &desc, state);

// After
let mut desc = PopoverDesc::new(anchor_rect, viewport, Vec2::new(320.0, 128.0));
desc.placement = Placement::BottomStart;
let popover = emit_popover(node, anchor_node, &desc, state);
```

2. **将 `ButtonDesc::pill_filter` 迁移至 `Segmented` 或 `ButtonDesc::list_item`**：

```rust
// Before
let btn = ButtonDesc::pill_filter("All", active);

// After（横向分组筛选用 Segmented；单选列表项用 ButtonDesc::list_item）
let btn = ButtonDesc::list_item("All", active);
```

## 验证要点

- 执行 `cargo check --workspace` 确认全仓无 `PopupDesc`、`emit_popup*`、`WidgetCatalogId::Popup` 或 `ButtonDesc::pill_filter` 残留引用。
- 执行 `python3 scripts/check_overlay_hygiene.py --self-test` 与 `python3 scripts/check_showcase_visual_hygiene.py --self-test` 确认全局零例外拦截生效。
