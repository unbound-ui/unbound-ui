---
id: 2026-12-19-gpu-recovery-and-notice-clip
kind: breaking
crates:
  - unbound-gpu
  - unbound-app
  - unbound-widgets
adrs:
  - ADR-0102
summary: 为非 RTSS 设备丢失路径新增 Gpu 失活免等待销毁语义与 2.0s 后台超时熔断门控；将 NoticeGlyphSet::content_glyphs 拆分为显式 title_glyphs 与 body_glyphs，改用 OverlaySurface 局部 GpuClipNode 硬件裁剪并将 NOTICE_BODY_LINE_HEIGHT 提升至 18.0dp。
verification:
  - cargo clippy --no-deps -p unbound-gpu -p unbound-app -p unbound-widgets --all-targets -- -D warnings
  - cargo nextest run --lib -p unbound-gpu -p unbound-app -E 'test(gpu_recovery) | test(destroy_sequence)'
  - cargo nextest run -p unbound-widgets --test integration notice_geometry_and_glyphs
---

## 变更摘要

- **`unbound-gpu`**：新增 `GpuDestroyMode`、`Gpu::mark_device_lost()`、`Gpu::is_device_lost()` 与 `Gpu::destroy_after_device_lost()`；设备丢失销毁路径跳过 `flush_pipeline_cache()`、`device_wait_idle()`、`wait_graphics_queue_idle()` 与 `wait_for_fences()`，正常关闭路径保持完整清理。
- **`unbound-app`**：多窗与单窗恢复路径移除失活后 `wait_idle()`；`run_gpu_recovery_gate` 将旧设备销毁下沉独立后台线程并以 `2.0s` 超时门控，超时或异常退出即脱离并触发 `SharedGpuRecoveryError::UnrecoverableCircuitBreaker`（`rebuild == 0`，遵循 ADR-0102 零叠建红线）。
- **`unbound-widgets`（破坏性）**：`NoticeGlyphSet` 移除 `content_glyphs` 字段，拆分为显式 `title_glyphs` 与 `body_glyphs`；`emit_notice_with_layout` 改用 `OverlaySurface.clips` 硬件 `GpuClipNode` 对正文执行像素级裁剪，标题与按钮字形保持 `CLIP_NONE`；`NOTICE_BODY_LINE_HEIGHT` 提升至 `18.0dp`。

## 迁移步骤

1. **适配 `NoticeGlyphSet` 字段拆分**（若下游直接构造或读取 `NoticeGlyphSet`）：
   - 将原 `content_glyphs` 按标题与正文分别传入 `title_glyphs` 与 `body_glyphs`（框架内 `unbound-app` 托管宿主已完成适配）。
2. **GPU 设备丢失恢复无需改动下游调用**：
   - `unbound-app` 自动在 `DeviceLost` 路径启用免等待销毁与 `2.0s` 超时熔断，超时后通过既有 `RuntimeFaultReport` 与事件循环优雅退出链路通知宿主执行清理。
