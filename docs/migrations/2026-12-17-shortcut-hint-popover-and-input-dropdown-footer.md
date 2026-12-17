---
id: 2026-12-17-shortcut-hint-popover-and-input-dropdown-footer
kind: new-system
crates:
  - unbound-widgets
  - unbound-ui
adrs:
  - ADR-0101
  - ADR-0123
  - ADR-0126
  - ADR-0127
summary: 新增独立可复用通用快捷键提示悬停弹窗 ShortcutHintPopover，收敛 InputDropdownFooter 有快捷键时的页脚文案至悬停弹窗说明区，并在 unbound-ui 顶层 Facade 重导出 Kbd* / ShortcutHint* / ShortcutHintPopover*。
verification:
  - cargo clippy --no-deps -p unbound-widgets -p unbound-ui -p unbound-settings --lib --tests -- -D warnings
  - cargo nextest run -p unbound-widgets --lib
  - cargo nextest run -p unbound-widgets --test integration shortcut_hint_popover_contract
  - python3 scripts/check_overlay_hygiene.py
---

## 变更摘要

- **`unbound-widgets` — 新增通用快捷键提示悬停弹窗 `ShortcutHintPopover`**：
  - 新增 `crates/unbound-widgets/src/shortcut_hint_popover.rs`，提供 `ShortcutHintItem`、`ShortcutHintPopoverDesc`、`ShortcutHintPopoverState`（复用 `NestedHoverPopoverState`）、`ShortcutHintPopoverLayout`、`compute_shortcut_hint_popover_layout`、`compute_shortcut_hint_popover_layout_with_shaper`、`emit_shortcut_hint_popover_with_text_ctx` 与 `emit_shortcut_hint_popover_with_shaper`；
  - 支持 `nested: bool` 在独立一级浮层（`OverlaySurface::popover`）与嵌套二级浮层（`OverlaySurface::nested_popover`）间切换，底板唯一走 `SurfaceChrome::overlay` 与 `ACRYLIC_OVERLAY_RADIUS`（`8.0 dp`），无硬编码高度上限并由 `place_adaptive_popup` 自适应钳制；
  - 采用三段式排版（可选标题 → 自动折行说明文案 `description` + `1px Token::DIVIDER` → 左文右键帽快捷键行），实测自适应宽度为 `220dp..=(viewport.width() - margin * 2).min(420.0)`。
- **`unbound-widgets` — `InputDropdownFooter` 委托复用与页脚文案收敛**：
  - `InputDropdownShortcutItem` 改为 `pub type InputDropdownShortcutItem = ShortcutHintItem;` 保持源码零破坏兼容；
  - `InputDropdownFooter` 新增 `shortcut_popover_description: Option<String>` 及 `.with_shortcut_popover_description(...)`，内部直接委托 `ShortcutHintPopover`；
  - 只要 `footer.shortcuts` 非空，页脚底栏仅绘制右侧键盘图标、不再绘制 `caption`，并自动将 `shortcut_popover_description.or(caption)` 收敛展示至悬停弹窗说明区（`caption` 字段保留兼容，仅当 `shortcuts` 为空时截断兜底绘制）。
- **`unbound-ui` — 顶层 Facade 重导出**：
  - 在 `crates/unbound-ui/src/lib.rs` 顶层重导出 `Kbd*`、`ShortcutHint*` 与 `ShortcutHintPopover*` 全套公开类型与发射器。

## 迁移步骤

1. **下游输入下拉页脚改用 `.with_shortcut_popover_description(...)`（可选推荐）**：

```rust
// Before（继续兼容：存在 shortcuts 时 caption 会自动收敛进悬停弹窗说明区，不再在页脚底栏绘制）
let footer = InputDropdownFooter::new()
    .with_caption("输入任意字符即时筛选")
    .with_shortcut_popover_title("快捷键")
    .with_shortcuts(vec![InputDropdownShortcutItem::new("即时筛选", "任意字符")]);

// After（显式语义，推荐新代码使用）
let footer = InputDropdownFooter::new()
    .with_shortcut_popover_title("快捷键")
    .with_shortcut_popover_description("输入任意字符即时筛选")
    .with_shortcuts(vec![ShortcutHintItem::new("即时筛选", "任意字符")]);
```

2. **顶层 Facade 直接导入 `Kbd*` / `ShortcutHint*` / `ShortcutHintPopover*`**：

```rust
use unbound_ui::{
    KbdSize, KbdVariant, ShortcutHintDesc, ShortcutHintItem, ShortcutHintPopoverDesc,
    ShortcutHintPopoverState, emit_shortcut_hint_popover_with_text_ctx,
};
```
