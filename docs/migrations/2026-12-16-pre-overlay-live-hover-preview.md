---
id: 2026-12-16-pre-overlay-live-hover-preview
kind: breaking
crates:
  - unbound-gpu
  - unbound-app
  - unbound-ui
adrs:
  - ADR-0133
summary: 升级悬停预览为预浮层（Pre-Overlay）Z 切分 ROI Blit 与 AppRuntime 内置实时托管捕获闭环，调整 ActivePreviewCaptureConfig 默认节流参数并在 PostFrameRoiCaptureRequest / ActiveCaptureInput 新增 max_z_cutoff 字段。
verification:
  - cargo check --workspace
  - cargo nextest run -p unbound-gpu --test integration tab_hover_preview_roi_blit
  - cargo nextest run -p unbound-app --lib --tests tab_hover_preview_1905
  - 确认弹窗关闭或内容变化后悬停预览自动收敛至最新内容层（不含浮层残影），且静止时无自激重捕。
---

## 变更摘要

- **`unbound-gpu` 预浮层 Z 切分捕获与回收池 API**：
  - `PostFrameRoiCaptureRequest` 新增 `max_z_cutoff: Option<u16>` 字段（默认 `Some(DEFAULT_PRE_OVERLAY_Z_CUTOFF)` = `Some(1000)`）及 `.with_max_z_cutoff(Option<u16>)` 构造器；使用结构体字面量构造 `PostFrameRoiCaptureRequest` 的调用方需补充 `max_z_cutoff` 或改用 `PostFrameRoiCaptureRequest::from_physical_rect(...)` / `PostFrameRoiCaptureRequest::from_logical_rect(...)`。
  - `Renderer` 新增 `purge_snapshot_recycle_pool(&mut self)` 及观测指标（`snapshot_gpu_alloc_count`、`snapshot_recycle_hit_count`、`snapshot_recycle_pool_bytes`、`snapshot_recycle_pool_len`、`snapshot_mid_scratch_bytes`、`snapshot_recycle_and_scratch_bytes`），用于单帧显存归零与零分配复用验证。
- **`unbound-app` / `unbound-ui` 实时调度默认参数与声明式目标 API**：
  - `ActivePreviewCaptureConfig` 默认参数由 `stable_delay_ms = 120.0` / `dirty_capture_min_interval_ms = 500.0` / `active_hover_or_playback_min_interval_ms = 250.0` 升级为 `0.0ms`（切页首帧与离散变化即捕）/ `100.0ms`（非悬停连续变化 `~10 Hz`）/ `33.0ms`（悬停或活跃播放连续变化 `~30 Hz`），并新增 `ActivePreviewCaptureConfig::realtime()`（`0ms` 逐帧实时）。
  - `ActiveCaptureInput` 新增 `max_z_cutoff: Option<u16>` 字段；结构体字面量初始化需显式填充（通常为 `Some(DEFAULT_PRE_OVERLAY_Z_CUTOFF)`）或改用声明式托管入口 `ActivePreviewCaptureTarget`。
  - `AppRuntime` 与 `BeforeRenderContext` 新增 `set_active_preview_capture_target(Option<ActivePreviewCaptureTarget>)`，在 `WindowRunner` / `MultiWindowRunner` 内自动闭环内容层指纹脏检测、节流尾帧唤醒（`next_wake_in`）、ROI Blit 与 `commit_capture` 写回；移除旧手动拉取方法 `take_pending_post_frame_roi_capture`（由 `prepare_post_frame_roi_capture` 统一托管）。

## 迁移步骤

1. **改用声明式 `ActivePreviewCaptureTarget` 替代手写调度器与手动入队**：

```rust
// Before: 业务侧自行持有 ActivePreviewCaptureScheduler 并手动调用 enqueue_post_frame_roi_capture
// After: 在 on_before_render 或视图刷新阶段声明当前激活页捕获目标，由 AppRuntime 全自动闭环
// 注意：`content_roi_logical` 单位为逻辑像素（dp），格式 `[x, y, width, height]`
ctx.set_active_preview_capture_target(Some(
    ActivePreviewCaptureTarget::new(active_tab_key, content_roi_logical)
        .with_hovering_active_tab(is_hovering_active_tab)
        .with_active_playback(is_playing_media),
));
```

2. **补齐直接构造 `PostFrameRoiCaptureRequest` 或 `ActiveCaptureInput` 的 `max_z_cutoff` 字段**：
   - 推荐改用 `PostFrameRoiCaptureRequest::from_physical_rect(roi_physical, dpi_scale)` 或 `PostFrameRoiCaptureRequest::from_logical_rect(roi_logical, dpi_scale)`（默认 `max_z_cutoff = Some(1000)`，自动排除 `z >= 1000` 浮层，可按需链式调用 `.with_max_target_size(max_target_size)`）。
   - 如确需包含浮层的整帧截屏语义，显式链式调用 `.with_max_z_cutoff(None)`。

3. **如需旧版低频节流策略，显式覆盖 `ActivePreviewCaptureConfig`**：

```rust
runtime.set_active_preview_capture_config(ActivePreviewCaptureConfig {
    stable_delay_ms: 120.0,
    dirty_capture_min_interval_ms: 500.0,
    active_hover_or_playback_min_interval_ms: 250.0,
});
```

## 验证要点

- 执行 `cargo check --workspace` 确认所有 `PostFrameRoiCaptureRequest`、`ActiveCaptureInput` 构造点与 `AppRuntime` 集成代码无编译报错。
- 运行 `tab_hover_preview_roi_blit` 与 `tab_hover_preview_1905` 集成测试，验证预浮层洁净性、弹窗关闭后尾帧收敛、静止停表无自激与 `purge_all()` 单帧显存归零。
