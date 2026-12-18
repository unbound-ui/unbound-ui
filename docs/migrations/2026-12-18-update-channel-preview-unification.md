---
id: 2026-12-18-update-channel-preview-unification
kind: breaking
crates:
  - unbound-settings-core
  - unbound-settings
  - unbound-updater-ui
adrs: []
summary: 将更新通道统一为 Stable / Preview 两档（保留 beta/nightly/prerelease serde 兼容别名），升级 unbound-updater 至资产就绪发现版本，打通 AppUpdaterRuntime 通道选择与 HTTP 404 静默 UpToDate 处理。
verification:
  - cargo fmt --all -- --check
  - cargo clippy -p unbound-settings-core -p unbound-settings -p unbound-updater-ui -p showcase --all-targets -- -D warnings
  - cargo nextest run -p unbound-settings-core -p unbound-settings -p unbound-updater-ui
  - cargo nextest run -p showcase --test integration updater
  - python3 scripts/check_settings_i18n_and_layout_hygiene.py
---

## 变更摘要

- **`unbound-settings-core`**：
  - `UpdateChannel` 统一收敛为 `UpdateChannel::Stable` 与 `UpdateChannel::Preview` 两档；`Preview` 声明 `#[serde(alias = "beta", alias = "nightly", alias = "prerelease")]`，保证存量 `settings.toml` 无缝迁移。
  - `updates.channel` 的 schema 枚举选项与 `schema_i18n` 五语文案同步收敛为 `stable` / `preview`。
- **`unbound-settings`**：
  - UI 层 `UpdateChannel` 收敛为 `Stable | Preview | Custom(String)`，`SettingsStrings` 将 `updates_channel_beta` / `updates_channel_nightly` 合并为 `updates_channel_preview`（覆盖 en/zh-CN/zh-TW/ja/ko 五语）。
  - 更新设置页下拉框（`view/builtin_pages/updates.rs`）与事件解码器（`view/decoder.rs`）同步调整为稳定版 / 预览版两档。
- **`unbound-updater-ui`**：
  - 升级上游 `unbound-updater` / `unbound-updater-core` 至 `9ff03f3764eb23ba78d2df0599b43a9261ebcfe8`。
  - `AppUpdaterRuntime::build_incremental_request()` 读取运行时 `guard.updates.channel` 并映射为 `unbound_updater::ReleaseChannel::{Stable, Preview}`，传入 `github_repo` 启用 GitHub Releases 资产就绪发现，移除硬编码 `/releases/latest/download`。
  - 当前平台资产尚未就绪或清单返回 HTTP 404 时静默返回 `UpdatePhaseState::UpToDate`，不再误报网络故障。

## 迁移步骤

1. **替换旧枚举分支**：下游代码中所有引用 `UpdateChannel::Beta` 或 `UpdateChannel::Nightly` 的匹配与构造改为 `UpdateChannel::Preview`。
2. **自定义 `ArtifactFetcher` 测试桩**：若下游测试手动构造 `HttpDownloadResponse`，按 `unbound-updater` 迁移要求补充 `etag: None` 字段；未配置 `manifest_url_override` 的 GitHub 模拟测试需注册 `https://api.github.com/repos/{repo}/releases?per_page=20` 响应或使用显式 `manifest_url_override`。
3. **存量用户配置无需手动迁移**：用户本地已保存的 `channel = "beta"` / `"nightly"` / `"prerelease"` 将在反序列化时自动映射为 `UpdateChannel::Preview`。
