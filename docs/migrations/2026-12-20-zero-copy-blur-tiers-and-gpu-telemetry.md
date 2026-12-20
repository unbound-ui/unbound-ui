---
id: 2026-12-20-zero-copy-blur-tiers-and-gpu-telemetry
kind: new-system
crates:
  - unbound-gpu
  - unbound-platform
  - unbound-app
  - unbound-ui
adrs: []
summary: 新增零拷贝模糊质量分档（BlurQualityTier）、视频表面模糊槽位跨档位无缝保留与同帧重定向，以及 FramePacingTelemetry 轻量常驻 GPU 耗时遥测字段（gpu_frame_ms / gpu_blur_pass_ms / gpu_timestamp_supported / gpu_sample_seq / cpu_frame_ms）。
verification:
  - cargo nextest run -p unbound-gpu --lib texture_blur
  - cargo nextest run -p unbound-platform --lib pacing
  - cargo nextest run -p unbound-app --lib --tests
  - cargo check -p showcase --bin showcase
---

## 变更摘要

- **`unbound-gpu`**：新增 `BlurQualityTier`（`UltraLow` / `Low` / `Medium` / `High`），解除硬编码 `512px` 零拷贝模糊输出长边上限并按档位收敛 Dual-Kawase 降采样策略与采样偏移；`TextureBlurSlotTracker::previous_output_slot_for` 在档位切换或半径重算期间保留同一源槽位的上一有效模糊输出槽位。
- **`unbound-platform` & `unbound-gpu`**：在 `FramePacingTelemetry` 中暴露轻量常驻 GPU 耗时遥测字段 `gpu_frame_ms`、`gpu_blur_pass_ms`、`gpu_timestamp_supported`、`gpu_sample_seq` 与 `cpu_frame_ms`；无 `TIMESTAMP_QUERY` 硬件支持时返回 `None` 耗时且不推进 `gpu_sample_seq`。
- **`unbound-app`**：
  - `TextureBlurRequest::source_key()` 纳入 `quality_tier`，避免高档位模糊无限未命中。
  - `AssetHub` 新增 `blurred_texture_slot_with_radius_and_tier` 与 `previous_blurred_texture_slot_for_source`。
  - `emit_video_surface` 与 `emit_settings_preview_card` 在模糊未命中或切档期间优先保留同一源槽位的上一有效模糊输出槽位，首帧尚无模糊槽位时不再回退绑定清晰原视频槽位。
  - `WindowGpuOpsContext::process_video_surface_ops` 在视频表面换槽时同帧重定向关联 `TextureBlurRequest` 与 `last_blur_primitive_targets`，消除换槽引起的额外 1 帧滞后与回填断链。

## 宿主应用接入指南（可选升级）

本变更完全向后兼容，现有宿主应用无需修改即可继续编译运行：

1. 如需更高分辨率的零拷贝模糊输出，在 `TextureBlurParams` 上调用 `.with_quality_tier(BlurQualityTier::High)`（或按需在 `Medium` / `Low` / `UltraLow` 间切换）。
2. 如需实现 GPU 负载自适应降档，从 `FramePacingTelemetry` 读取 `gpu_frame_ms`、`gpu_blur_pass_ms`、`gpu_timestamp_supported`、`gpu_sample_seq` 与 `cpu_frame_ms`；仅在 `gpu_timestamp_supported == true` 且 `gpu_sample_seq` 单调递增时更新评估器。
