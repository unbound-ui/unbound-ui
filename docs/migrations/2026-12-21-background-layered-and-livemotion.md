---
id: 2026-12-21-background-layered-and-livemotion
kind: new-system
crates:
  - unbound-theme
  - unbound-settings-core
  - unbound-settings
  - unbound-widgets
  - unbound-app
  - unbound-ui
adrs:
  - ADR-0062
  - ADR-0091
  - ADR-0112
summary: 重构个性化背景为「底层窗口后景材质 + 上层背景内容」双层独立叠加模型，收敛为单个折叠卡片，并接入 10 款低开销程序化「实时动效（LiveMotion）」预设、零分配缓存与失焦平滑放慢速度时钟。
verification:
  - cargo check -p unbound-gpu -p unbound-theme -p unbound-settings-core -p unbound-widgets -p unbound-settings -p unbound-app -p unbound-ui
  - cargo check -p showcase --bin showcase
  - cargo nextest run -p unbound-theme --lib settings_model
  - cargo nextest run -p unbound-settings-core --lib
  - cargo nextest run -p unbound-widgets --lib -E 'test(live_motion) | test(settings_preview_card)'
  - cargo nextest run -p unbound-settings --lib -E 'test(background) | test(backdrop) | test(preview_card) | test(live_motion)'
  - cargo nextest run -p unbound-settings --test integration -E 'test(uui_2129) | test(uui_2128)'
  - cargo nextest run -p unbound-ui --lib backdrop
---

## 变更摘要

- **`unbound-theme` / `unbound-settings-core`**：
  - 将背景模型拆分为两层独立配置：底层窗口后景材质（`BackdropPreference`：`Mica` / `Tabbed` / `Acrylic` / `None` + 无损保留 `backdrop_strength`）与上层背景内容（`BackgroundMode`：`None` / `Picture` / `SolidColor` / `Slideshow` / `LiveMotion` / `Video` + 独立 `opacity`）。
  - 移除顶层 `BackgroundMode::FollowDesktop`（反序列化自动迁移为 `BackgroundMode::None` 且保留底层材质），将 `BackgroundSource`（`FollowDesktop` | `Custom`）下沉至 `Picture` / `SolidColor` / `Slideshow`。
  - 新增 `resolve_effective_backdrop_preference_layered`；仅在 `HighContrast`、系统透明关闭、材质为 `None` 或上层存在完全不透明内容（`opacity >= 1.0`）时挂起底层 DWM 材质。
  - 新增 `LiveMotionSettings` / `LiveMotionSection`（默认预设 `vector_field`，共 10 款预设：`vector_field`、`neural_topology`、`latent_manifold`、`attention_matrix`、`dot_matrix`、`topo_contours`、`fluid_mesh`、`silk_ribbons`、`prism_facets`、`ambient_drift`），支持连续 `density: f32`（`0.4..=3.0`，默认 `1.2`，步长 `0.1`，兼容旧字符串枚举反序列化）、`dimension`（2D/3D，纯 2D 预设隐藏）、`rotate_3d`（仅 3D 模式可开启）、`speed`、`sync_accent_color`、`custom_color_rgb: Option<u32>`（关闭同步强调色时生效）与 `slow_when_unfocused: bool`（默认 `true`，带 `#[serde(default)]`）；已彻底移除 `color_tone` / `LiveMotionColorTone`（旧 JSON 中字段自动忽略）。
- **`unbound-settings`**：
  - 拆除 `BuiltinExpander::BackgroundStyle` 巨型折叠卡，重构为顶部预览卡 + 3 个平铺分节（`窗口后景材质（底层）`、`背景内容（上层）`、`页面背景模式`），各模式参数平铺为独立卡片，纯色与实时动效自定义主色接入 `ColorPickerButton` / 可展开 `ColorPickerDesc::picker()` + 预设色块 + Hex 双向同步。
  - 更新 `BuiltinSelect::BgMode` 选项数为 6，将 `SETTINGS_SELECT_BG_SOURCE_KEY` 迁移至独立槽位 `55 << 16`（消除与 `BuiltinSelect::PageBgMode => 49` 的撞键），画面密度/速率/不透明度/模糊/薄纱改为连续滑块并注册到 `SettingsActionDecoder::is_draggable_control_key`。
  - 同步更新全部 7 个语种 TOML 文案（移除废弃 `color_tone` 与旧密度枚举词条，补齐自定义颜色、密度说明、页面背景模式标题与桌面壁纸未检测到提示）。
- **`unbound-widgets` / `unbound-ui`**：
  - 新增 `LiveMotionLayerCache`（零堆分配复用缓冲，`UltraDense` 档位下全部 10 款预设图元数 `<= 160` 图元/帧）与 `LiveMotionClock`（增量相位积分 `phase += dt * base_speed * smoothed_factor`，失焦时平滑指数衰减至 `0.28x`，聚焦时平滑恢复 `1.0x`，无瞬时跳变）。
  - 新增 `UiCanvas::push_raw_background_layer` 支持无中间分配地提交背景图元层。
