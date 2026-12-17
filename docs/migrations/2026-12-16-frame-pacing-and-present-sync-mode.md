---
id: 2026-12-16-frame-pacing-and-present-sync-mode
kind: new-system
crates:
  - unbound-gpu
  - unbound-platform
  - unbound-app
  - unbound-ui
  - unbound-settings
adrs:
  - ADR-0136
summary: 引入框架层双预算动态帧率限制（FramePacer）、PresentSyncMode 呈现同步策略、多屏刷新率实时同步与 unbound-settings 帧率设置卡片，新增 SettingsEvent::FramePacingChanged 变体并废弃 PresentConfig::from_capabilities。
verification:
  - cargo clippy --no-deps --workspace -- -D warnings
  - 确认所有穷举匹配 SettingsEvent 的宿主应用已处理 SettingsEvent::FramePacingChanged，并同步调用 ctx.set_frame_pacing_config(...)。
  - 确认底层交换链构建方已将已废弃的 PresentConfig::from_capabilities 迁移至 PresentConfig::from_sync_mode(..., PresentSyncMode::Auto)。
---

## 变更摘要

- **`unbound-gpu` 呈现同步策略（#1946）**：
  - 新增 `PresentSyncMode::{Auto, StrictVSync, Immediate}` 与 `PresentConfig::from_sync_mode`，默认无撕裂且优先低延迟；旧 `PresentConfig::from_capabilities` 标记为 `#[deprecated]`。
- **`unbound-platform` 双预算帧率节拍器与多屏刷新率探测（#1947）**：
  - 新增 `FramePacingConfig`、`FrameRateCap`、`InteractiveFrameRateCap`、`FramePacingTelemetry` 与 `FramePacer::on_skipped_present`；Win32/X11/Wayland 统一探测当前窗口所在显示器刷新率并通过事件循环门控收敛闲置与失焦功耗。
  - `WindowConfig::default().refresh` 对齐 ADR-0136 基线 `REFRESH_60`。
- **`unbound-app` / `unbound-ui` 运行时收口（#1948）**：
  - `AppContext` 新增 `set_frame_pacing_config` / `frame_pacing_telemetry`；`WindowedRunner`、`MultiWindowCoordinator` 与 `RunnerHost` 在 `SceneDiff` 无变化短路路径调用 `on_skipped_present` 避免空转并保持实测 FPS 准确。
- **`unbound-settings` 透明帧率设置卡片（#1949）**：
  - 在 `DisplaySettings` 新增 `frame_pacing: FramePacingConfig` 及 `sanitize_frame_pacing_config`（支持 `MIN_UNFOCUSED_IDLE_FPS = 1`）。
  - `SettingsEvent` 新增 `FramePacingChanged(FramePacingConfig)` 变体，`apply_settings_to_context` 自动同步帧率策略。

## 迁移步骤

1. **在穷举匹配 `SettingsEvent` 的宿主代码中补充 `FramePacingChanged` 分支**：

```rust
match event {
    // ... 既有分支 ...
    SettingsEvent::FramePacingChanged(_) => {
        ctx.set_frame_pacing_config(state.settings_state.display.sanitized_frame_pacing());
    }
}
```

2. **将底层交换链构造从 `PresentConfig::from_capabilities` 迁移至 `PresentConfig::from_sync_mode`**：

```rust
// Before
let present = PresentConfig::from_capabilities(&caps);

// After
let present = PresentConfig::from_sync_mode(&caps, PresentSyncMode::Auto);
```
