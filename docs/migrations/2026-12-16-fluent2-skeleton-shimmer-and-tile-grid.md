---
id: 2026-12-16-fluent2-skeleton-shimmer-and-tile-grid
kind: new-system
crates:
  - unbound-gpu
  - unbound-theme
  - unbound-widgets
  - unbound-app
  - unbound-ui
adrs:
  - ADR-0115
summary: 根治 GPU 渐变非预乘插值双峰问题，新增专用不透明骨架令牌 SKELETON_BASE/SKELETON_SHIMMER、纯水平 0° 物理统一波前与 SkeletonPreset::TileGrid 预设，并收口 8px 圆角与 Decorative 0-FPS 门控。
verification:
  - cargo nextest run -p unbound-gpu -p unbound-theme -p unbound-widgets --lib --tests
  - cargo nextest run -p unbound-app --lib --test integration_d -E 'test(skeleton)'
  - 确认自定义代码若对 SkeletonPreset 穷举匹配已覆盖新增 TileGrid 变体，且不再断言骨架块输出旧令牌 SURFACE_SUNKEN/CONTROL_HOVER。
---

## 变更摘要

- **GPU 线性预乘渐变插值（`unbound-gpu`）**：`shaders/common.glsl::gradient_color()` 全局切换为线性预乘 Alpha 插值并在 `pm.a > 1e-6` 时解预乘返回 straight RGBA，同步重编并校验 `uber.frag.spv` / `exploded_uber.frag.spv`，根治跨透明度色标插值产生的双白峰与中心暗凹槽。
- **专用不透明骨架语义令牌（`unbound-theme`）**：新增 `Token::SKELETON_BASE`（154）与 `Token::SKELETON_SHIMMER`（155），全内置调色板采用不透明实色（Win11 Dark `#2E2E2E`/`#3E3E3E`、Win11 Light `#E6E6E6`/`#F5F5F5`、HighContrast `#262626`/`#484848`），Opaque 与 Transparent Mica 表现一致。
- **纯水平 `0°` 物理像素统一波前（`unbound-widgets`）**：
  - 扫光方向固定为纯水平 `0°`（`p0.y == p1.y == 0.0`），移除归一化 UV 纵向偏移；
  - 新增常量 `SKELETON_SHIMMER_BAND_PX = 220.0`、`SKELETON_DEFAULT_WAVE_SPAN_PX = 960.0`、`SKELETON_ACTIVE_DUTY = 0.84`、`SKELETON_SHIMMER_EXPONENT = 1.25`，默认周期更新为 `SKELETON_PERIOD = 1.8`；
  - `SkeletonDesc` 增量扩展可选 `wave_span_px` / `wave_origin_x` 及 `.with_wave_span` / `.with_wave_bounds`，`SkeletonPreset::layout` 与 `LoadingPlaceholder` 自动注入容器波前边界。
- **新增通用 `SkeletonPreset::TileGrid` 与合规收口（`unbound-widgets` / `unbound-app`）**：
  - 新增 `SkeletonPreset::TileGrid { columns, count, tile_height, gap, leading_size }` 与 `SkeletonPreset::tile_grid(columns, count)`；
  - `CardGrid` 媒体块与 `DetailSplit` 主图块圆角由 `6.0` 修正为 `8.0`；
  - `SkeletonBoxWidget` 与 `SkeletonPresetWidget` 的 `tick` 及 `supports_tier2_direct_patch` 统一改为 `policy.should_snap_for(MotionCategory::Decorative, false)`。

## 迁移步骤

1. **检查对 `SkeletonPreset` 的穷举 `match`**：若消费方对 `SkeletonPreset` 进行了穷举匹配，请补充 `SkeletonPreset::TileGrid { .. }` 分支；需要横向紧凑磁贴占位时可直接采用 `SkeletonPreset::tile_grid(columns, count)`。
2. **更新单测中对骨架屏旧令牌的断言**：若自定义测试曾断言 `SkeletonDesc` 输出 `Token::SURFACE_SUNKEN` 或 `Token::CONTROL_HOVER`，请同步更新为 `Token::SKELETON_BASE` 与 `Token::SKELETON_SHIMMER`。
3. **可选容器波前对齐**：在自定义容器中直接拼装独立 `SkeletonDesc` 时，可按需调用 `.with_wave_bounds(container.origin.x, container.width())` 或 `.with_wave_span(Some(container.width()))`；不调用时自动使用全局 `960dp` 默认物理波前，无需强制改动。

## 验证要点

- 运行 `cargo nextest run -p unbound-widgets --lib --tests` 与 `cargo nextest run -p unbound-app --lib --test integration_d -E 'test(skeleton)'` 确认物理统一波前、`TileGrid`、圆角合规与 `Decorative` 关闭 0-FPS 回归全绿。
- 在 Win11 Dark / Light 双主题下检视 Showcase `Components → Skeleton` 页全部预设（含 `TileGrid`），确认扫光纯水平单调柔和、无双峰斑马纹。
