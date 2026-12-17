---
id: 2026-12-17-frame-pacing-uncapped-interaction
kind: breaking
crates:
  - unbound-gpu
  - unbound-platform
  - unbound-app
  - unbound-ui
  - unbound-settings
adrs:
  - ADR-0136
summary: 将默认主动交互帧率上限升级为 InteractiveFrameRateCap::Unlimited，调整 PresentSyncMode::Auto 呈现解析顺位为 MAILBOX 优先并保障三缓冲，补齐框架层自动输入分类与有效悬停升级，并将 MultiWindowCoordinator 收口至平台侧单 FramePacer 事实源。
verification:
  - 确认下游宿主应用的默认帧率配置与契约测试已对齐 InteractiveFrameRateCap::Unlimited，并保留对旧版显式 FollowInputWithCap(240) 持久化配置的向后兼容。
  - 确认下游宿主应用已清理常规点击、拖拽与滚轮路径上的冗余 AppContext::notify_interactive() 手工打点，仅在无 OS 输入驱动的合成惯性/异步帧场景保留调用。
  - 确认下游宿主应用设置存储的水合与回写链路已完整同步 frame_pacing 配置。
---

## 变更摘要

- **`unbound-gpu` 呈现模式解析链与三缓冲（#2048）**：
  - `PresentSyncMode::Auto` 全平台优先解析为 `VK_PRESENT_MODE_MAILBOX_KHR`（无撕裂且非阻塞 `vkAcquireNextImageKHR`）。
  - 表面不支持 `MAILBOX_KHR` 时，仅 Windows 窗口化（非独占全屏）允许回退经 DWM 合成无撕裂的 `VK_PRESENT_MODE_IMMEDIATE_KHR → FIFO_LATEST_READY_EXT → FIFO_KHR`；Linux Wayland / X11 与独占全屏严格跳过 `IMMEDIATE_KHR` 回退 `FIFO_LATEST_READY_EXT → FIFO_KHR`。
  - 实际选用 `MAILBOX_KHR` 时，交换链图像数强制按 `(capabilities.min_image_count + 1).max(3)` 计算并受 `max_image_count`（`> 0` 时）钳制，保障真三缓冲。
- **`unbound-platform` 默认无上限交互预算、遥测放宽与自动输入分类（#2049）**：
  - `InteractiveFrameRateCap::default()` 与 `FramePacingConfig::default()` 统一升级为 `InteractiveFrameRateCap::Unlimited`，继续保留 `FollowInputWithCap(u32)` 与 `MatchDisplay` 变体。
  - `FramePacer::on_present` 瞬时 FPS 遥测 clamp 从 `2000.0` 放宽至 `8000.0`，覆盖 1000–8000 Hz 高回报率外设。
  - 平台事件归约自动将长按重复 `KeyInput`（`repeat == true`）与 `FileHover` / `FileDrop` 纳入 `note_interaction(now)`。
- **`unbound-app` / `unbound-ui` 有效悬停自动升级与多窗单 `FramePacer` 事实源（#2050）**：
  - 移除 `MultiWindowCoordinator` 窗口上下文侧重复持有的 `FramePacer`，建窗后统一直读/直写平台侧每窗 `state.pacer`；`AppContext::set_frame_pacing_config` 保持单窗作用域。
  - 单窗与多窗运行时在分发 `pointer_move()` 后，仅当本帧产生非空脏标时自动升级触发 `note_interaction(now)`，空白区空晃保持零重绘零加速。
  - `AppContext::notify_interactive()` 保留公开 API，降级为无 OS 输入驱动的合成惯性帧/异步驱动低频逃生口。
- **`unbound-settings` 透明设置页预设与文档收口（#2051）**：
  - `InteractiveFrameRateCapRepr::default()` 与 `FramePacingConfigRepr::default()` 改为 `Unlimited`；`INTERACTIVE_FRAME_RATE_CAP_PRESETS` 将 `Unlimited` 置首并保留 `FollowInputWithCap(120)`、`FollowInputWithCap(240)`、`FollowInputWithCap(360)` 与 `MatchDisplay`；`MAX_FRAME_PACING_FPS_CAP` 维持 `1000`。
  - 旧版持久化配置中显式写入的 `FollowInputWithCap(240)` 保持向后兼容反序列化不被静默覆写，缺省字段默认落 `Unlimited`。
  - 同步更新五语种 i18n 文案、全局搜索索引、`ADR-0136` 与 `GLOSSARY.md`。

## 迁移步骤

1. **对齐下游默认配置与契约测试**：
   - 将下游本地配置的默认 `interactive_cap` 从 `FollowInputWithCap(240)` 更新为 `InteractiveFrameRateCap::Unlimited`，并确保反序列化旧版显式 `240` 配置时不静默覆写。
2. **清理业务侧冗余 `notify_interactive()` 打点**：
   - 常规点击、拖拽、滚轮、分隔条与键盘长按已由框架层自动识别并触发低延迟交互预算，下游仅需在松手合成惯性滑行等无 OS 输入事件驱动的场景保留 `AppContext::notify_interactive()` 调用。
3. **核对设置存储双向同步与首帧注入**：
   - 若宿主应用存在自定义设置持久化层，确保 `display.frame_pacing` 的水合、回写与冷启动首帧注入链完整对齐。
