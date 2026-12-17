---
id: 2026-12-17-remove-deprecated-overlay-host-apis
kind: breaking
crates:
  - unbound-app
  - unbound-ui
adrs:
  - ADR-0126
  - ADR-0127
  - ADR-0131
summary: 物理移除过渡期废弃浮层宿主逃生口与历史通知宿主公开 API（FlyoutPadding::Custom、StandardModal::{radius, content_padding, backdrop_blur} 与 ToastHostDesc / ViewBuilder::toast_host / toast_host_item_key），统一收口至 OverlayPaddingPreset、SurfaceChrome 与 ViewBuilder::notice_host。
verification:
  - python3 scripts/check_design_guide_sync.py
  - python3 scripts/check_overlay_hygiene.py --self-test
  - python3 scripts/check_overlay_hygiene.py
  - cargo nextest run -p unbound-app -p unbound-ui --lib --tests
---

## 变更摘要

- **`unbound-app` — 物理移除 `FlyoutPadding::Custom(Edges)`**：
  - 删除 `FlyoutPadding::Custom(Edges)` 变体及其 `as_preset` / `to_edges` 对应分支，仅保留基于 `OverlayPaddingPreset` 的 `None` / `Compact` / `Comfortable` 三档语义内边距预设；
  - 保留 `FlyoutPadding::as_preset(self) -> Option<OverlayPaddingPreset>` 既有签名契约。
- **`unbound-app` — 物理移除 `StandardModal` 外观逃生口及其死字段**：
  - 删除 `StandardModal::content_padding`、`StandardModal::radius`、`StandardModal::backdrop_blur` 方法与对应结构体字段；
  - 模态框内容内边距统一由 `StandardModal::content_padding_preset(OverlayPaddingPreset)` 声明（未指定时默认 `OverlayPaddingPreset::Comfortable`），圆角锁定 Fluent 2 标准 `8.0 dp`（`MODAL_RADIUS`），背景模糊与材质统一由 `SurfaceChrome` / `SurfaceRole` 托管。
- **`unbound-app` & `unbound-ui` — 物理移除历史 `ToastHost` 双轨入口**：
  - 删除 `ToastHostDesc`、`ViewBuilder::toast_host` 与 `toast_host_item_key`，同步清理 `unbound-app`（根模块与 `prelude`）及 `unbound-ui` 顶层门面重导出；
  - 顶层通知堆栈、多锚点布局、TTL 自动暂停、避让注册与右侧历史抽屉统一收口至 `NoticeManager` 与 `ViewBuilder::notice_host`。

## 迁移步骤

1. **将 `FlyoutPadding::Custom(...)` 迁移为三档语义预设 `OverlayPaddingPreset`**：

```rust
// Before
let desc = FlyoutDesc::floating(origin, 320.0)
    .with_padding(FlyoutPadding::Custom(Edges::all(12.0)));

// After
let desc = FlyoutDesc::floating(origin, 320.0)
    .with_padding_preset(OverlayPaddingPreset::Comfortable);
// 或直接传入 FlyoutPadding::{None, Compact, Comfortable}
```

2. **移除 `StandardModal::{content_padding, radius, backdrop_blur}` 调用，改用语义内边距预设**：

```rust
// Before
let modal = StandardModal::new(MODAL_KEY, ModalSizePreset::Md)
    .content_padding(16.0)
    .radius(8.0)
    .backdrop_blur(0.0);

// After
let modal = StandardModal::new(MODAL_KEY, ModalSizePreset::Md)
    .content_padding_preset(OverlayPaddingPreset::Comfortable);
```

3. **将 `ViewBuilder::toast_host` / `ToastHostDesc` / `toast_host_item_key` 迁移至 `NoticeManager` 与 `ViewBuilder::notice_host`**：

```rust
// Before
let _ = ui.toast_host(
    TOAST_HOST_KEY,
    &state.toast_stack,
    ToastHostDesc::new().with_anchor(ToastAnchor::BottomEnd),
);

// After
let _ = ui.notice_host(
    NOTICE_HOST_KEY,
    &mut state.notice_manager,
    &NoticeHostConfig::default(),
);
// 单条通知确定性节点键改用 notice_host_item_key(NOTICE_HOST_KEY, notice_id)
```
