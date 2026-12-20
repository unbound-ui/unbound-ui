---
id: 2026-12-20-frame-headroom-monitor
kind: new-system
crates:
  - unbound-platform
  - unbound-app
  - unbound-ui
  - unbound-settings
adrs:
  - 0157
summary: 新增零分配 FrameHeadroomMonitor、CPU/GPU 瓶颈归因与滞回 BlurQualityTier 推荐，并通过 FramePacer 与 AppContext::frame_headroom() 只读透传（#2456 / #2457）。
verification:
  - cargo nextest run -p unbound-platform --lib headroom
  - cargo nextest run -p unbound-platform --lib pacing
  - cargo nextest run -p unbound-app --lib app_context_exposes_and_syncs_frame_headroom
  - cargo check -p unbound-ui -p unbound-settings
---

## 变更摘要

- **`unbound-platform`**：
  - 新增 `headroom` 模块与重导出类型：`FramePressureLevel`、`FrameBottleneck`、`FrameHeadroomConfig`、`FrameHeadroomSample`、`FrameHeadroomSnapshot`、`FrameHeadroomMonitor`。
  - `FramePacer` 内置 `FrameHeadroomMonitor`，新增 `record_active_frame_timing_at(now, cpu_frame_ms, gpu_timing, timestamp_supported)` 与 `frame_headroom(now)`；保留 `record_active_frame_timing(...)` 向后兼容。
- **`unbound-app` / `unbound-ui` / `unbound-settings`**：
  - 在 `AppContext`（核心与门面）新增只读 `frame_headroom()` 与内部同步入口 `sync_frame_headroom()`。
  - 在 `window_runner.rs` 与 `multi_window.rs` 所有同步 `FramePacingTelemetry` 的位置同步 `FrameHeadroomSnapshot`。
  - 在 `unbound-app`、`unbound-ui`、`unbound-settings` 根模块重导出 `FrameHeadroom*`、`FramePressureLevel` 与 `FrameBottleneck`。
- **文档**：新增 `docs/adr/0157-frame-headroom-monitor-and-bottleneck-attribution.md` 并在 `GLOSSARY.md` 登记 `Frame Headroom`（帧性能余量）词条。

## 宿主应用接入指南（可选升级）

本变更完全向后兼容，现有宿主应用无需修改即可继续编译运行：

1. 通过 `ctx.frame_headroom()` 读取 `FrameHeadroomSnapshot`，检查 `cpu_pressure`、`gpu_pressure`、`bottleneck` 与滑动窗口卡顿计数（`recent_cpu_stutter_count` / `recent_gpu_stutter_count` / `recent_budget_stutter_count`）。
2. 如需自适应调整零拷贝模糊质量，读取 `recommended_gpu_quality_tier` 并应用到 `TextureBlurParams::with_quality_tier(...)`。当 `gpu_pressure == FramePressureLevel::Unavailable` 或 `throttled_exempt == true` 时监控器不会触发降档。
