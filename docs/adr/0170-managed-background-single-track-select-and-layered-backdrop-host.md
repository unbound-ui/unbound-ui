# ADR-0170: 托管背景配置节、单轨下拉选择契约与统一分层云母合成宿主

- **状态**: 已采纳（Accepted）
- **日期**: 2026-12-22
- **关联议题**: #2707, #2708, #2709, #2710
- **关联 ADR**: ADR-0062, ADR-0079, ADR-0091, ADR-0112, ADR-0162, ADR-0168

## 背景与问题

桌面应用在集成设置中心与窗口后景材质（Mica / Tabbed / Acrylic）时，反复出现两类高复发体验缺陷：

1. **选项「点不动 / 点了弹回」**：
   - 宿主持久化结构将上游 `BackgroundSettings` 拆成扁平字段并在运行期手工逐字段投影（末尾用 `..BackgroundSettings::default()` 补齐），每当上游新增 `live_motion` 或 `*_source` 等字段时，宿主回写与快照同步即静默重置新增字段，导致选项一选即弹回；
   - 部分固定长度下拉框滞留在 `BuiltinSelect` 编译期穷举枚举之外，手写位偏移槽位（`50 << 16`、`54 << 16`、`55 << 16`）与并行手工解码分支，曾导致槽位冲突与死点击；
   - 缺乏可在框架和下游 CI 中复用的 Dead-Click / Zero-Rebound 契约门禁。
2. **选择云母后观感如纯色且无原因提示**：
   - 宿主自绘背景底板时在非纯色模式下硬编码 `alpha = 1.0` 不透明矩形，直接覆盖底层 DWM 云母；
   - 宿主未接入自绘云母（`MicaBackdrop`）回退，且未知后景材质字符串解析存在不一致回退值；
   - 当高对比度、系统关闭透明效果、上层背景 `opacity = 1.0` 全不透明遮挡或预乘 Alpha 不可用导致后景退化时，界面静默退化成纯色而未给出结构化说明。

## 决策

### 1. 托管配置节（Managed Config Section）与后景回退单一真源

- 冻结 `unbound_theme::BackgroundSettings`（含 `BACKGROUND_SETTINGS_SCHEMA_VERSION = 1` 与 `normalize_in_place` / `normalized`）为可直接 `#[serde(default)]` 嵌入宿主配置的托管配置节，补齐 `BackgroundMode` / `BackgroundFit` 的 `snake_case` 与 `PascalCase` 兼容反序列化别名。
- 新增 `LegacyFlatBackgroundSettings` 一次性迁移辅助结构，供存量扁平键配置在反序列化阶段无损迁移，彻底消除运行期手工字段投影与 `..BackgroundSettings::default()` 吞字段路径。
- 在 `unbound_settings_core::BackdropPreference` 上提供权威的 `as_str` 与 `parse_or_default`，未知值统一回退至 `BackdropPreference::default()`（`Mica`）。

### 2. `BuiltinSelect` 穷举收编与 Dead-Click / Zero-Rebound 契约套件

- 将 `BgSource`（槽位 55）、`BgLiveMotionPreset`（槽位 50）与 `BgLiveMotionDimension`（槽位 54）全部收编至 `BuiltinSelect` 编译期穷举枚举，清除 `keys.rs` 中手写槽位偏移常量与 `decoder.rs` 对应并行 `match_idx` 分支；仅对真正动态长度的 `locale`、`mirror_preset`、`download_threads` 保留显式白名单。
- 新增并导出 `unbound_settings::contract` 模块，提供 `assert_builtin_selects_unique_and_decodable`、`assert_builtin_background_selects_no_dead_click_and_zero_rebound` 与面向下游宿主的 `assert_host_background_zero_rebound` 零回弹门禁。

### 3. 统一分层背景合成宿主与 6 态结构化退化原因

- 在 `unbound_app::layered_background` 抽出统一 `LayeredBackgroundHost`、`LayeredBackgroundInputs`、`LayeredBackgroundFrame` 与 `derive_backdrop_degradation_reason`，集中封装底层 DWM / 自绘云母回退、实时动效激活、`SolidColor` 按 `opacity` 混合与前景可读性薄纱；默认 `BackgroundMode::None` 保持根背景透明以透出云母，且绝不擅自改写用户显式持久化的 `opacity = 1.0`。
- 在 `unbound_backdrop` 定义 6 态 `BackdropDegradationReason` 枚举（`HighContrast`、`SystemTransparencyDisabled`、`OccludedByOpaqueContent`、`PremultipliedAlphaUnavailable`、`NativeUnavailable`、`NoSelfDrawnVariant`），在 `unbound-settings` 配套完整 7 语种编译期 TOML 译文（遵循 ADR-0168），经 `SettingsViewConfig::backdrop_degradation_reason` 注入并在后景材质卡片内联展示（零弹窗打扰）。

## 后果

- **正面**：框架新增背景字段时，直接嵌入托管配置节的宿主自动继承完整持久化和零回弹行为；新增静态下拉框在编译期由 `BuiltinSelect` 与契约套件硬拦截槽位冲突与死点击；云母遮挡与环境退化状态在设置页清晰可见。
- **迁移成本**：存量手工投影 `BackgroundSettings` 或手绘背景底板的宿主需按 `docs/migrations/2026-12-22-managed-background-and-layered-backdrop-host.md` 一次性切换为嵌套托管配置节并接入 `LayeredBackgroundHost`。
