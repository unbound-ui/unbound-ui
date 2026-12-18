---
id: 2026-12-18-gpu-dual-texture-compare-diff-pipeline
kind: new-system
crates:
  - unbound-gpu
  - unbound-app
  - unbound-agent
  - unbound-ui
adrs:
  - "0144"
summary: 新增 64B GPU 双纹理视觉对比差值管线（GpuCompareDiffParams / CompareDiffParams / evaluate_compare_texels）、统一副源抽象 CompareSecondarySource、ExternalTextureDesc 与 VideoSurfaceDesc 双源对比绑定、全宿主帧级同步与 UiCanvas / Facade 透传。
verification:
  - cargo fmt --all -- --check
  - just gate-check
  - cargo clippy --no-deps -p unbound-app -p unbound-ui -p unbound-agent --all-targets -- -D warnings
  - cargo check -p showcase --bin showcase
  - cargo nextest run -p unbound-app --lib
  - cargo nextest run -p unbound-ui --lib
---

## 变更摘要

- **`unbound-gpu` — 64B `GpuCompareDiffParams` ABI 契约、帧级 BDA 通道与 CPU 参考求值器（#2186）**：
  - 新增 `IMAGE_FLAG_COMPARE_DIFF (1 << 16)`、64B `GpuCompareDiffParams`、`GpuPayload::with_compare_diff_idx` / `image_compare_diff_idx` 及 `PushConstants::from_frame_with_inspector_and_compare` / `from_frame_with_exploded_and_compare`（复用图形 Pass 空闲 `scratch_bda4`，维持 128B 零扩容）；
  - `FrameContext` 新增 `write_compare_diff_params`、`push_compare_diff_params`、`clear_compare_diff_params` 与每帧槽位独立世代同步；
  - 新增高层配置 `CompareDiffParams`（`CompareMode` / `CompareDiffOp` / `CompareColorMap`）及与着色器语义一致的纯函数参考求值器 `evaluate_compare_texels`。
- **`unbound-app` / `unbound-agent` / `unbound-ui` — `CompareSecondarySource` 统一副源绑定与全链路透传（#2188）**：
  - 新增 `CompareSecondarySource::{ExternalTexture, VideoSurface}` 与 `CompareDiffBinding`，在 `ExternalTextureDesc` 与 `VideoSurfaceDesc` 对称新增 `compare_diff` 字段及 `.with_compare_diff` / `.compare_diff` builder；
  - 场景发射阶段统一解析副源 Bindless 槽位（无效/未就绪/已释放句柄安全降级跳过 `IMAGE_FLAG_COMPARE_DIFF`；主/副任一源为线性浮点纹理时自动提升 `linear_diff_space`），并在 `AppRuntime` 与 `unbound-ui` 增加 `compare_diff_params` 脏区检测与 `sync_scene_compare_diff_params` 每帧同步；
  - 主窗口、多窗、离屏测试宿主、`unbound-agent::OffscreenPixelSource::render_with_compare_diff` 与 `unbound-ui::UiCanvas::image_with_compare_diff` / `ViewBuilder::push_with_compare_diff` 全链路透传并重新导出公开类型；同步落盘 `ADR-0144`。

## 迁移步骤

1. **无需强制修改既有调用方**：`ExternalTextureDesc::new` / `::sharp` 与 `VideoSurfaceDesc::new` 默认 `compare_diff: None`，保持零破坏向后兼容。
2. **接入双纹理视觉对比**：在 `ExternalTextureDesc` 或 `VideoSurfaceDesc` 上链式调用 `.with_compare_diff(CompareSecondarySource::ExternalTexture(handle_b), params)` 或 `.with_compare_diff(CompareSecondarySource::VideoSurface(video_b), params)` 即可启用零拷贝双源对比；使用 Facade `UiCanvas` 时可调用 `canvas.image_with_compare_diff(...)`。
3. **自建渲染循环或自定义离屏宿主**：若直接驱动 `unbound_gpu::Renderer` 渲染 `AppRuntime` 场景，请在每帧 `renderer.render(...)` 前调用 `runtime.sync_renderer_compare_diff_params(renderer)`（或 `sync_scene_compare_diff_params(renderer, params)`），确保对比参数表为空时自动清理 `scratch_bda4` 槽位。
