---
id: 2026-12-21-updater-ui-resilient-discovery
kind: breaking
crates:
  - unbound-updater-ui
summary: 升级 unbound-updater 至 b5c5639e 并适配多途径版本发现、Fail-Closed 密钥解析、AppUpdaterConfig 新增自定义通道索引与退避重试配置、启动静默远程镜像刷新及结构化错误文案。
verification:
  - cargo clippy --no-deps -p unbound-updater-ui --all-targets -- -D warnings
  - cargo nextest run -p unbound-updater-ui --no-fail-fast
---

## 变更背景

同步升级上游 `unbound-updater` / `unbound-updater-core` 至 `b5c5639e0585ad58395a61799aeb75b2c6acc4da`（消费 `2026-12-21-resilient-discovery-and-fail-closed`），在 UI 桥接层补齐自定义多通道索引透传、启动自动检查失败退避重试与网络恢复钩子、签名远程镜像目录静默刷新及结构化错误文案。

## 破坏性变更（breaking）

- **`AppUpdaterConfig` 新增公开字段**：新增 `channel_index_urls: Vec<String>`、`auto_check_retry_delays: Vec<Duration>` 与 `periodic_check_interval: Option<Duration>`；使用 `AppUpdaterConfig::new(...)` 构造的宿主不受影响，直接结构字面量构造需补齐对应字段。
- **`UpdaterBackend` 新增默认方法**：新增 `fetch_and_apply_signed_mirrors`（带默认空实现，自定义测试后端无需改动即可编译）。
- **Release 构建缺钥 Fail-Closed**：上游 `Ed25519ManifestVerifier::from_configured_release_key()` 升级为返回 `Result`；非 debug 构建未注入合法发布公钥时，`AppUpdaterRuntime` 不再静默退化为无验签模式。

## 新系统接入（new-system）

- 宿主可通过 `AppUpdaterConfig::with_channel_index_urls(...)` 配置自定义签名静态通道索引地址列表，通过 `with_remote_mirrors_url(...)` 启用启动阶段静默刷新签名远程镜像目录。
- 宿主在检测到系统网络恢复时，可调用 `AppUpdaterRuntime::notify_network_recovered()` 触发因离线/弱网退避耗尽后的重新检查。
