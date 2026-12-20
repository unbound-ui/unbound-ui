# ADR 0157：帧性能余量监控（FrameHeadroomMonitor）与 CPU/GPU 瓶颈归因

- **Status**：accepted
- **关联议题**：#2458（主 Spec）、#2456（`unbound-platform` 零分配余量监控与滞回推荐）、#2457（`unbound-app` / `unbound-ui` / `unbound-settings` 透传与文档收口）
- **演进关系**：承接并互引 `ADR-0136`（双预算帧率节拍与主动交互窗口），基于 `docs/migrations/2026-12-20-zero-copy-blur-tiers-and-gpu-telemetry.md` 暴露的 `BlurQualityTier` 与轻量常驻 GPU 耗时遥测构建只读归因与滞回推荐层。

## Context

`FramePacingTelemetry` 已经能够透传活跃帧的 `cpu_frame_ms` 与硬件 `TIMESTAMP_QUERY` 退役样本 `gpu_frame_ms`、`gpu_blur_pass_ms`、`gpu_timestamp_supported` 与 `gpu_sample_seq`，但宿主应用若要实现自适应降档或诊断卡顿根因，仍面临以下问题：

1. **缺乏统一的 CPU/GPU 瓶颈归因**：仅凭瞬时墙钟帧时间无法区分纯 CPU 掉帧、GPU 瓶颈掉帧或双端同时过载，容易在 CPU 尖刺时错误降低 GPU 模糊画质。
2. **缺少无时间戳硬件与节流态保护**：在不支持 `TIMESTAMP_QUERY` 的驱动或 `Suspended` / `ThrottledFps` 节流态下，如果误用陈旧样本或墙钟耗时推进降档计数器，会导致无谓降档。
3. **缺少抗抖动滞回机制**：单帧尖刺或短暂恢复不应引发 `BlurQualityTier` 高频振荡；需要统一维护连续样本计数、最小驻留时长（dwell）与降档后升级冷却（cooldown）。

## Decision

### 1. 零堆分配纯逻辑监控器（`unbound-platform::headroom`）

- 新增 `FramePressureLevel`（`Unavailable` / `Healthy` / `Tight` / `Overloaded`）、`FrameBottleneck`（`None` / `CpuBound` / `GpuBound` / `Both`）、`FrameHeadroomConfig`、`FrameHeadroomSample`、`FrameHeadroomSnapshot` 与 `FrameHeadroomMonitor`。
- `FrameHeadroomMonitor` 采用固定容量环形缓冲区（`MAX_WINDOW_CAPACITY = 30`）统计最近滑动窗口（默认 `5_000 ms` / 最多 `30` 帧）内的 `recent_cpu_stutter_count`、`recent_gpu_stutter_count` 与 `recent_budget_stutter_count`，全程零堆分配且满足 `Copy + Clone + Debug`。
- 有效帧预算由 `FrameHeadroomSample::effective_budget_ms()` 推导：优先采用有限正值 `effective_cap_hz`，其次 `display_refresh_hz`，异常值回退 `60.0 Hz`（除数下限 `1.0 Hz`）。

### 2. 安全降档与滞回状态机契约

- **节流豁免**：`throttled_exempt == true`（`Suspended` 或 `ThrottledFps`）时不递增 `active_frame_seq`、不写入卡顿窗口、不推进降档/升级计数。
- **硬件时间戳门禁**：`gpu_timestamp_supported == false` 时强制保持 `gpu_pressure = Unavailable` 与 `recommended_gpu_quality_tier = BlurQualityTier::High`，绝不依据 CPU 墙钟时间降档。
- **新鲜样本去重**：仅在 `gpu_sample_seq` 严格递增且 `gpu_frame_ms` 有限非负时更新 GPU 连续计数与压力等级。
- **GPU 主导判据**：当 `gpu_frame_ms > budget_ms * 0.85` 且满足 `gpu_frame_ms >= cpu_frame_ms * 0.80` 或 `gpu_blur_pass_ms >= budget_ms * 0.25` 时记为 GPU 卡顿；纯 CPU 掉帧不推进 GPU 降档计数。
- **滞回约束**：连续 `3` 次 GPU 卡顿且距上次切档满足最小驻留 `1_000 ms` 才向下退一档（`High -> Medium -> Low -> UltraLow`）；连续 `10` 次低于预算 `60%` 且满足降档后冷却 `4_000 ms` 与最小驻留 `1_000 ms` 才向上升一档。

### 3. `FramePacer` 集成与只读上下文透传

- `FramePacer` 内置 `FrameHeadroomMonitor` 与单调起点 `headroom_origin`，新增 `record_active_frame_timing_at(now, ...)`（保留 `record_active_frame_timing(...)` 向后兼容）与只读查询 `frame_headroom(now)`。
- `unbound-app`（`window_runner` 与 `multi_window`）、`unbound-ui` 门面 `AppContext` 在所有同步 `FramePacingTelemetry` 的路径同步 `FrameHeadroomSnapshot`，暴露只读 `AppContext::frame_headroom()`，并在 `unbound-app`、`unbound-ui`、`unbound-settings` 根模块重导出相关类型。
- 监控器本身**不直接修改**渲染器或控件模糊档位，由宿主按需消费 `recommended_gpu_quality_tier`。

## Consequences

- **正面收益**：宿主应用无需重复实现滑动窗口、预算推导与滞回状态机即可获得可靠的 CPU/GPU 瓶颈归因与 `BlurQualityTier` 推荐；无时间戳硬件与节流态默认安全不降档。
- **边界与成本**：`FramePacer` 仅增加固定大小的栈内环形缓冲与状态字段，热路径零堆分配；若宿主未显式消费 `recommended_gpu_quality_tier`，现有渲染行为保持 100% 不变。
