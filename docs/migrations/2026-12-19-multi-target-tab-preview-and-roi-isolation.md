---
id: 2026-12-19-multi-target-tab-preview-and-roi-isolation
kind: new-system
crates:
  - unbound-app
  - unbound-ui
adrs:
  - ADR-0133
summary: 扩展 AppRuntime / BeforeRenderContext 与 ActivePreviewCaptureScheduler 原生支持单窗口多目标声明式悬停预览托管与 per-ROI 内容层指纹隔离，保持单目标接口 100% 向后兼容。
verification:
  - cargo check -p showcase --bin showcase
  - cargo clippy --no-deps -p unbound-app --lib --tests -- -D warnings
  - cargo nextest run --no-tests=fail -p unbound-app --lib --tests -E 'test(active_preview) | test(tab_hover_preview)'
  - 确认多窗格分屏场景下所有可见标签组的悬停预览均自动收敛至最新预浮层内容，拖拽分屏改变子面板尺寸触发重捕，且相邻面板画布/视频不跨 ROI 误触发静态面板。
---

## 变更摘要

- **多目标声明式托管接口（向后兼容）**：
  - `AppRuntime` 与 `BeforeRenderContext` 新增 `set_active_preview_capture_targets(impl IntoIterator<Item = ActivePreviewCaptureTarget>)` 与只读查询 `active_preview_capture_targets(&self) -> &[ActivePreviewCaptureTarget]`，支持单窗口多窗格分屏同时声明所有可见激活标签组。
  - 保留既有单目标 `set_active_preview_capture_target(Option<ActivePreviewCaptureTarget>)` 作为薄委托兼容入口，既有单窗调用方零改动兼容。
- **Per-key 调度状态表与单帧预算优先级仲裁**：
  - `ActivePreviewCaptureScheduler` 内部升级为按 `SnapshotCacheKey` 隔离的状态表，新增 `evaluate_many`、`retain_active_keys`、`pending_trailing_capture_for_key`、`next_deadline_ms_for_key` 与 `clear_pending_trailing_for_key`。
  - `prepare_post_frame_roi_capture` 每帧严格按 `hovering > active_playback > missing/Stale > dirty` 优先级至多排入 **1** 个主帧预浮层 ROI Blit 票据，其余变更键保留独立尾帧截止时刻并由 `next_wake_in` 汇集最小剩余时长；移出目标集合的旧键自动清理，杜绝尾帧定时器泄漏。
  - `has_pending_post_frame_roi_capture_work` 与 `should_request_redraw_after_snapshot_commit` 同步覆盖完整多目标集合。
- **Per-ROI 内容层指纹三项隔离修复**：
  - `compute_active_preview_content_revision` 纳入 `roi_logical` 量化尺寸（`viewport_to_bucket`），分屏拖拽改变子面板宽高即使整窗视口不变也必然触发重捕。
  - `CanvasPass` 图元与画布相机仅在与目标 `roi_logical`（及图元 `aabb_clip`）相交时参与哈希，消除跨分屏面板画布误触发。
  - 全局视频帧上传计数仅在 `target.active_playback == true` 时合入，避免相邻面板播视频导致静态面板每帧误重捕。

## 迁移步骤

1. **多窗格分屏宿主改用声明式多目标入口**（单窗单组宿主无需改动）：

```rust
// Before: 手动维护每组调度器或交替覆写单目标 set_active_preview_capture_target
// After: 在 on_before_render 或视图刷新阶段一次性提交所有可见激活标签组目标
ctx.set_active_preview_capture_targets(visible_active_tabs.into_iter().map(|tab| {
    let mut target = ActivePreviewCaptureTarget::new(tab.cache_key, tab.content_roi_logical)
        .with_hovering_active_tab(tab.is_hovered)
        .with_active_playback(tab.is_playing_media);
    if let Some(explicit_rev) = tab.in_place_pixel_revision {
        target = target.with_content_revision(explicit_rev);
    }
    target
}));
```

2. **清理业务侧手写脏标与手工入队代码**：
   - 仅当页面存在「图元几何与纹理句柄 ID 均不变、但纹理像素原地覆写」的特殊场景时附带 `.with_content_revision(...)`；普通 UI/设置/列表/画布页面传 `None`，由运行时自动内容层指纹统一负责。

## 验证要点

- 运行 `cargo nextest run --no-tests=fail -p unbound-app --lib --tests -E 'test(active_preview) | test(tab_hover_preview)'`，确认多目标优先级仲裁、独立尾帧收敛、旧键清理、per-ROI 指纹隔离与预浮层 Z 切分防自激全部通过。
