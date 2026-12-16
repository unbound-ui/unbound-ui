---
id: 2026-12-16-solid-dialog-surface-semantics
kind: breaking
crates:
  - unbound-theme
  - unbound-widgets
  - unbound-app
  - unbound-ui
adrs:
  - ADR-0085
  - ADR-0126
summary: 修复模态遮罩 Z-Order 倒置问题并新增实底 SurfaceRole::Dialog 与 SurfaceChrome::dialog 表面语义，SurfaceRole::ALL 扩充至 4 项。
verification:
  - cargo check --workspace
  - 确认所有对 SurfaceRole 的穷尽 match 分支均已覆盖 SurfaceRole::Dialog。
  - 验证自定义模态对话框与标准 AlertDialog/StandardModal 使用实底 Dialog 表面且遮罩 Z 序正确位于弹窗正下方。
---

## 变更摘要

- **新增实底 `SurfaceRole::Dialog`（PR #1952）**：`unbound-theme` 中 `SurfaceRole` 新增 `Dialog` 变体，`SurfaceRole::ALL` 从 3 项扩展为 `[Self::Card, Self::Panel, Self::Overlay, Self::Dialog]`；实底对话框表面在四档 `SurfaceStyle` 下始终保持清晰不透明高对比可读性，不再误用瞬态半透明 `Overlay` 材质。
- **新增 `SurfaceChrome::dialog(rect, z)`**：`unbound-widgets` 提供统一对话框底板入口，替代手写 `SurfaceChrome::overlay` 或裸 `Token::CARD_BG` 拼装模态弹窗。
- **修复模态遮罩 Z-Order 倒置**：`StandardModal` 与 `StandardAlertDialog` 修正遮罩层与弹窗内容层的 Z 序分配，确保遮罩严格位于弹窗下方且阻断背景交互。

## 迁移步骤

1. **补齐 `SurfaceRole` 的穷尽匹配分支**：

```rust
// Before
match role {
    SurfaceRole::Card => { /* ... */ }
    SurfaceRole::Panel => { /* ... */ }
    SurfaceRole::Overlay => { /* ... */ }
}

// After
match role {
    SurfaceRole::Card => { /* ... */ }
    SurfaceRole::Panel => { /* ... */ }
    SurfaceRole::Overlay => { /* ... */ }
    SurfaceRole::Dialog => { /* ... */ }
}
```

2. **自定义模态弹窗底板切换为 `SurfaceChrome::dialog`**：

```rust
// Before
let chrome = SurfaceChrome::overlay(dialog_rect, dialog_z);

// After
let chrome = SurfaceChrome::dialog(dialog_rect, dialog_z);
```

## 验证要点

- 执行 `cargo check --workspace` 确认所有 `SurfaceRole` 匹配与 `SurfaceChrome` 调用编译通过。
- 在暗/亮与亚克力/云母材质下打开模态弹窗，确认遮罩位于弹窗之下、对话框本体为清晰实底。
