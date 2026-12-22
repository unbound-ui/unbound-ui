---
id: 2026-12-22-managed-background-and-layered-backdrop-host
kind: new-system
crates:
  - unbound-settings-core
  - unbound-theme
  - unbound-backdrop
  - unbound-app
  - unbound-settings
adrs:
  - ADR-0170
summary: 冻结 BackgroundSettings 托管配置节与 BackdropPreference::parse_or_default 单一真源；将 BgSource/BgLiveMotionPreset/BgLiveMotionDimension 收编进 BuiltinSelect 并导出 Dead-Click/Zero-Rebound 契约测试套件；抽出统一 LayeredBackgroundHost 与 6 态 7 语种 BackdropDegradationReason 内联退化提示。
verification:
  - cargo nextest run -p unbound-settings-core -p unbound-theme -p unbound-backdrop -p unbound-app -p unbound-settings --lib
  - python3 scripts/check_settings_i18n_and_layout_hygiene.py
  - python3 scripts/check_ui_copy_hygiene.py
  - python3 scripts/check_i18n_escape_ratchet.py
---

# 迁移账本：托管背景配置节、零回弹契约与分层云母合成宿主（ADR-0170）

- **日期**: 2026-12-22
- **关联 ADR**: `docs/adr/0170-managed-background-single-track-select-and-layered-backdrop-host.md`
- **影响范围**: 使用 `unbound-settings`、`unbound-theme::BackgroundSettings` 或窗口后景材质的桌面应用宿主

## 变更摘要

1. **`unbound-theme` / `unbound-settings-core`**：
   - `BackgroundSettings` 冻结为可直接 `#[serde(default)]` 嵌入宿主配置的托管配置节，新增 `BACKGROUND_SETTINGS_SCHEMA_VERSION`、`BackgroundSettings::normalize_in_place` / `normalized` 与 `LegacyFlatBackgroundSettings`（一次性旧扁平键迁移）。
   - `BackdropPreference` 新增 `as_str()` 与 `parse_or_default(&str)`，未知字符串统一回退至 `BackdropPreference::default()`（`Mica`）。
2. **`unbound-settings`**：
   - `BuiltinSelect` 新增 `BgSource`、`BgLiveMotionPreset`、`BgLiveMotionDimension` 三个编译期穷举变体；原有常量 `SETTINGS_SELECT_BG_*_KEY` 保持不变并由枚举派发。
   - 新增公开契约测试模块 `unbound_settings::contract`，提供 `assert_host_background_zero_rebound` 供宿主测试直接调用。
   - `SettingsViewConfig` 新增 `backdrop_degradation_reason: Option<BackdropDegradationReason>` 与 `.with_backdrop_degradation_reason(...)`，在后景材质卡片内联展示 7 语种退化原因。
3. **`unbound-backdrop` / `unbound-app`**：
   - 新增 6 态 `BackdropDegradationReason` 枚举。
   - 新增 `unbound_app::LayeredBackgroundHost`、`LayeredBackgroundInputs`、`LayeredBackgroundFrame` 与 `derive_backdrop_degradation_reason`。

## 下游迁移步骤

1. **移除手工字段投影，直接嵌入托管配置节**：
   - 在宿主持久化配置结构中新增 `#[serde(default)] pub background: unbound_theme::BackgroundSettings`。
   - 对存量配置文件，仅在反序列化阶段使用 `LegacyFlatBackgroundSettings` 将旧 `background_*` 扁平键一次性迁移至 `background` 并调用 `.normalize_in_place()`。
   - 彻底删除运行期逐字段拷贝函数及 `..BackgroundSettings::default()` 展开写法；处理 `SettingsEvent::BackgroundChanged(bg)` 时直接整节赋值 `self.background = bg.normalized()`。
   - 将所有手写 `backdrop_material` 字符串解析替换为 `BackdropPreference::parse_or_default(...)`。
2. **接入统一分层背景与云母合成宿主**：
   - 移除在非 `SolidColor` 模式下硬编码 `alpha = 1.0` 不透明底板的自绘代码。
   - 使用 `LayeredBackgroundHost` 统一推导每帧 `LayeredBackgroundFrame`（含 `root_background_transparent`、`live_motion_active`、`solid_overlay` 与 `degradation_reason`），并在 `BackgroundMode::LiveMotion` 激活时保持根背景透明。
   - 将 `frame.degradation_reason` 经 `SettingsViewConfig::with_backdrop_degradation_reason(...)` 传入设置视图。
3. **接入 Zero-Rebound 契约门禁测试**：
   - 在宿主测试中调用 `unbound_settings::contract::assert_host_background_zero_rebound(...)`，确保后续改动不再引入选项回弹或静默丢字段。
