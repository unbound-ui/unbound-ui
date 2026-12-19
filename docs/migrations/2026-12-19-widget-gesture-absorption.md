---
id: 2026-12-19-widget-gesture-absorption
kind: breaking
crates:
  - unbound-widgets
  - unbound-app
adrs:
  - ADR-0150
summary: 为 WidgetReduceOutcome 新增公开字段 absorb_gesture: bool 与构造器 WidgetReduceOutcome::absorbed()，建立观测态消费（consumed）与自闭环手势强吸收（absorbed）双语义分层；升级 NoticeEntry 为非退场态整卡指针屏障并将 ReadOnlyInputDesc / AlertDesc / BannerDesc / ToastEntry 等自闭环复制控件切至 absorbed()。
verification:
  - python3 scripts/check_migration_snippets.py
  - cargo clippy --no-deps -p unbound-widgets --all-targets -- -D warnings
  - cargo nextest run -p unbound-widgets
---

## 变更摘要

- **`WidgetReduceOutcome` 双语义分层**：在 `unbound_widgets::WidgetReduceOutcome` 新增公开字段 `pub absorb_gesture: bool` 及 `pub const fn absorbed() -> Self`（`consumed: true, absorb_gesture: true, intent: None`）。既有 `consumed()`、`ignored()`、`with_intent(...)`、`from_consumed(...)` 及 `Default::default()` 均保持 `absorb_gesture: false`（观测态消费），保障依赖 `AppEvent::Click` 或观测态语义的声明式控件（如 `SliderDesc`、`SelectDesc`、`ButtonDesc`、`TabsDesc`、`TextInputDesc`）零回归。
- **`NoticeEntry` 非退场态整卡指针屏障**：在 `!self.is_dismissing()` 时，只要 `PointerDown` 落在通知卡片矩形内（含 5 类子按钮、正文划词区、卡片留白/边框及 `CompactPill`，无论 `copyable` 真假）一律返回 `WidgetReduceOutcome::absorbed()`；退场动画期间（`self.is_dismissing() == true`）维持返回 `WidgetReduceOutcome::ignored()` 放行底层交互。
- **自闭环复制控件升级**：`AlertDesc`、`BannerDesc`、`ToastEntry`、`ReadOnlyInputDesc` 中通过 `PointerDown` 自闭环完成复制处理的分支切至 `WidgetReduceOutcome::absorbed()`；独立的 `CopyButtonDesc` 因不持有待复制文本且依赖宿主响应 `AppEvent::Click` 写入剪贴板，保持 `WidgetReduceOutcome::consumed()`。

## 迁移步骤

1. **结构体字面量构造补齐字段**：若下游代码直接使用结构体字面量构造 `WidgetReduceOutcome`，请补齐 `absorb_gesture` 字段或改用标准构造器方法：

```rust
// Before
let outcome = WidgetReduceOutcome {
    consumed: true,
    intent: None,
};

// After
let observed = WidgetReduceOutcome::consumed();
let absorbed = WidgetReduceOutcome::absorbed();
```

2. **自定义自闭环浮层或独立按钮控件**：若自定义 `UiWidget` 在 `PointerDown` 内部自闭环完成操作且不希望宿主 `AppRuntime` 将本次手势继续派发至 `app.reduce`，请返回 `WidgetReduceOutcome::absorbed()`；若仍依赖宿主观测或 `AppEvent::Click`，继续使用 `WidgetReduceOutcome::consumed()` 或 `WidgetReduceOutcome::with_intent(...)`。
