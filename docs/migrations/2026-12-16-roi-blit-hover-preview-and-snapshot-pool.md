---
id: 2026-12-16-roi-blit-hover-preview-and-snapshot-pool
kind: breaking
crates:
  - unbound-gpu
  - unbound-widgets
  - unbound-app
  - unbound-ui
adrs:
  - ADR-0133
summary: 移除旧离屏子树与沙盒捕获 API（OffscreenSnapshotHost 等），切换为主帧后 ROI GPU Blit、跨窗共享双硬顶 SnapshotCachePool 与托管 HoverPreviewSession / TabHoverPreviewCardDesc。
verification:
  - cargo check --workspace
  - 确认已移除 capture_subtree_offscreen / capture_sandbox_offscreen / OffscreenSnapshotHost 引用，且 DragProxy 的 capture_element_snapshot 路径不受影响。
  - 验证多标签悬停预览在缺失快照时自动退化至 L3 元数据卡片（零黑块）且标定色彩无二次伽马压暗。
---

## 变更摘要

- **彻底移除旧离屏子树与沙盒路径（零兼容层）**：删除 `capture_subtree_offscreen`、`capture_subtree_snapshot_offscreen`、`capture_sandbox_offscreen`、`capture_offscreen_sandbox_snapshot` 与 `OffscreenSnapshotHost`；`ADR-0105` `DragProxy` 所依赖的 `capture_element_snapshot` 保持完整可用。
- **主帧后 ROI GPU Blit 与硬件 sRGB 契约**：修复 `is_using_scratch()` 互斥黑帧缺陷，全局对硬件 sRGB `SharedSnapshotTexture` 透传 `IMAGE_FLAG_LINEAR_SOURCE`（消除暗色二次伽马压暗），并提供零 CPU 回读、物理尺寸封顶 `512×320` 的两步线性降采样 ROI Blit。
- **跨窗共享双硬顶缓存池与托管悬停预览**：
  - 新增 `SnapshotCachePool`（默认 `16 MiB` 显存 + `<= 48` Bindless 槽位双硬顶 LRU，支持 `PreviewCaptureGate`、`invalidate`、`purge_all`、`MemoryPressureBudgetCallback`）与 `ActivePreviewCaptureScheduler`。
  - 新增托管状态机 `HoverPreviewSession`（400ms 冷态延迟、300ms 同组预热、`owned_nodes` 防子节点闪烁、移入卡片保活）与 `TabHoverPreviewCardDesc`（内置 L1 热快照 → L2 静态 SDR → L3 元数据兜底退化）。

## 迁移步骤

1. **替换旧离屏沙盒捕获为 ROI Blit + `SnapshotCachePool`**：

```rust
// Before
let snap = app.capture_offscreen_sandbox_snapshot(tab_id, size);

// After: 在激活页稳定后由 ActivePreviewCaptureScheduler 调度主帧 ROI Blit 写入 SnapshotCachePool
let media = resolve_tab_preview_media(
    pool.get(&tab_key),
    static_sdr_handle,
    fallback_metadata,
);
vb.tab_hover_preview_card(TabHoverPreviewCardDesc::new(card_id, media));
```

2. **使用 `HoverPreviewSession` 接管标签悬停计时与跨节点防闪烁**：在 `HoverPreviewTarget::owned_nodes` 中登记标签主体与关闭按钮键，由 `HoverPreviewSession` 统一驱动延迟显示与静止停表。

## 验证要点

- 执行 `cargo check --workspace` 确认已移除所有 `OffscreenSnapshotHost` 及旧离屏子树捕获调用。
- 在暗色与亮色主题下验证标签悬停预览色彩还原、关闭按钮移动不闪烁以及冷启动未激活页优雅显示 L3 元数据卡片。
