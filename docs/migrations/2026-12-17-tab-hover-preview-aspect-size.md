---
id: 2026-12-17-tab-hover-preview-aspect-size
kind: breaking
crates:
  - unbound-gpu
  - unbound-widgets
  - unbound-app
  - unbound-ui
adrs:
  - ADR-0133
summary: 物理删除 TabHoverPreviewCardDesc 固定图像高度 API（TAB_PREVIEW_CARD_IMAGE_HEIGHT / image_height / with_image_height），改为按纹理真实纵横比与视口自适应高度、放大默认卡片宽度至 360dp、移除预览图内描边并升级快照包络至 768×768 / 6 MiB。
verification:
  - cargo check --workspace
  - 确认已移除 TAB_PREVIEW_CARD_IMAGE_HEIGHT、TabHoverPreviewCardDesc::image_height 与 with_image_height 调用，未再硬编码固定预览图高度。
  - 在横屏、方屏、竖长分屏与矮窗视口下确认标签悬停预览保持真实纵横比无压缩、预览图无内描边且不溢出窗口安全边界。
---

## 变更摘要

- **物理移除固定图像高度 API（零兼容层）**：删除 `TAB_PREVIEW_CARD_IMAGE_HEIGHT` 常量、`TabHoverPreviewCardDesc::image_height` 字段与 `TabHoverPreviewCardDesc::with_image_height(...)` 方法，并清理 `unbound-widgets`、`unbound-app`（含 `prelude`）与 `unbound-ui` 中的全部重导出。
- **真实纵横比自适应高度与零压缩 `contain`**：`TabHoverPreviewCardDesc::layout()` 依据 `TabPreviewMedia::ready_texture()` 返回的真实 `physical_size` 动态推导自然高度，继续复用 `place_adaptive_popup`（ADR-0106）按窗口安全视口钳制；高度受限时保持稳定卡片宽度，并在可用图像槽内对 `media_rect` 执行严格 `contain` 等比缩放与水平居中（极小槽 `< 16.0dp` 或零维纹理安全跳过图像槽）。
- **放大预览卡片与升级快照物理包络**：`TAB_PREVIEW_CARD_WIDTH` 由 `248.0` 上调至 `360.0`；`unbound-gpu` 中 `MAX_PREVIEW_SNAPSHOT_WIDTH` / `MAX_PREVIEW_SNAPSHOT_HEIGHT` 由 `512×320` 升级为对称 `768×768`，`MAX_RECYCLED_SNAPSHOT_BYTES` 由 `2.5 MiB`（`2_621_440`）上调至 `6 MiB`（`6_291_456`）。
- **去除预览图内描边**：移除 `emit_tab_hover_preview_card` 中套在 `media_rect` 上的 1px `Token::CONTROL_STROKE` 描边图元，保留 `4.0dp` 图像内圆角与外层 `SurfaceChrome::overlay` 标准浮层边框。

## 迁移步骤

1. **移除 `with_image_height` / `TAB_PREVIEW_CARD_IMAGE_HEIGHT` 调用**：

```rust
// Before
let desc = TabHoverPreviewCardDesc::new(anchor, viewport, title)
    .with_image_height(TAB_PREVIEW_CARD_IMAGE_HEIGHT)
    .with_media(media);

// After: 高度自动依据 media 的真实 physical_size 与 viewport 自适应推导
let desc = TabHoverPreviewCardDesc::new(anchor, viewport, title)
    .with_media(media);
```

2. **核对自定义快照尺寸与单测断言**：若下游在集成测试中硬编码断言了旧 `512×320` 快照硬顶、`2_621_440` 回收池字节上限或 `248.0` 卡片默认宽度，请同步更新为 `768×768`、`6_291_456` 与 `360.0`。

## 验证要点

- 运行 `cargo check --workspace` 确认已彻底移除 `TAB_PREVIEW_CARD_IMAGE_HEIGHT`、`image_height` 与 `with_image_height` 引用。
- 在常规桌面窗口与矮窗环境下验证标签悬停预览保持原画面比例、无多余内描边、高分屏清晰度达标且不超出窗口边界。
