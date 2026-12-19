# ADR-0153: 下载进度语义、内置镜像池幂等增补与分层连通性自检契约

- **状态**: 已采纳（Accepted）
- **日期**: 2026-12-19
- **关联工单**: `#2371` / `#2372` / `#2373` / `#2374`
- **关联仓库**: `unbound-updater`（commit `65710644dfde8f2f937fbc2b7cc5722203ccb358`）→ `unbound-ui`

## 背景

用户在自动更新下载与网络配置过程中遇到了多项跨仓契约缺陷：

1. **断点续传速率失真**：下载引擎以包含 `.part` 续传历史字节的累计值除以当前会话耗时，导致恢复下载瞬间速率虚高、ETA 失真。
2. **多源并发进度闪烁**：默认多连接并发下载时，各分片线程逐包覆盖上报 `active_mirror_name`，UI 在多个镜像节点与直连原站间高频跳变，用户难以判断是并发下载还是反复重试。
3. **内置镜像池演进与用户主权冲突**：旧版仅一次性布尔标记播种 2 条镜像，后续新增 `v4.gh-proxy.org`、`v6.gh-proxy.org` 等优选节点时无法在不覆盖用户修改的前提下安全增补。
4. **连通性自检与单条测速判定分裂**：`test_connectivity` 直接探测 `manifest_url()` 且在 HTTP 404 时无回退，而单条镜像测速会在 404 时回退默认连通性探针，造成「下方测速绿灯、上方自检全 404 红框」；同时错误提示将原始 Rust Debug 直接塞入固定高度容器，截断且不可复制。

## 决策

### 1. 会话增量速率（Session-Delta Transfer Rate）
- 下载速率与 ETA 一律基于**当前传输会话新增字节**（`bytes.saturating_sub(session_baseline)`）经滑动窗口 / 平滑计算，严格排除续传前已落盘历史字节。
- 耗时极短时不得将累计字节直接当速率返回。

### 2. 并发主导源防抖与活跃源计数（Active Primary Source & `active_source_count`）
- 上游下载引擎按稳定时间窗口（≥1.5s）或字节主导占比防抖聚合上报单一 `active_mirror_name`，杜绝逐包闪烁。
- `UpdateProgressSnapshot` 与 `UpdatePhaseState::Downloading` 均携带可选 `active_source_count`；当 `active_source_count > 1` 时，UI 层清晰展示多源并发态与主导源（如 `多源并发（N 个源）· 主: <name>` / `Multi-source (N) · Main: <name>`）。
- 不将完整分片 URL/字节明细列表透传至 UI 主进度条，避免跨仓契约过重与信息过载。

### 3. 内置镜像池按 builtin ID 幂等增补与 `ghfast.top` 降权
- 内置分级公开 HTTPS GitHub 镜像池扩展为 7 条：
  1. `hk.gh-proxy.org`（priority 10）
  2. `v4.gh-proxy.org`（priority 12）
  3. `v6.gh-proxy.org`（priority 15）
  4. `edgeone.gh-proxy.org`（priority 20，仅 Releases/Archive 主机）
  5. `cdn.gh-proxy.org`（priority 30）
  6. `gh-proxy.org`（priority 50）
  7. `ghfast.top`（priority 90，降权保留而不硬删，避免误伤部分可达地区）
- 通过已播种 `builtin ID` 集合执行**幂等增补**（`supplement_builtin_mirrors`）：新增内置规则仅对从未播种过的新 ID 生效，绝不覆写、复活或重排用户已编辑、禁用或删除的既有规则。

### 4. 分层连通性自检与报错分层契约
- `test_connectivity` / `check_connectivity` 与单条测速对齐 **404 分层判定**：当 `manifest_url()` 返回 HTTP 404 时继续探测默认连通性探针，区分 `Reachable`、`NetworkReachableManifestNotFound` 与 `NetworkUnreachable`。
- `unbound-updater` 保持纯英文字符串与日志门禁，面向用户的中文文案与状态映射（如 `downloading <file>` → `正在下载 <file>`、`增量省流 38%`）统一在 UI 层完成。
- `unbound-updater-ui` 将失败与自检结果拆分为「面向用户的友好摘要」与「可复制的技术诊断详情」；UI 错误横幅与连通性自检容器一律使用 `Dim::AUTO` 自适应多行高度，杜绝垂直裁切，并保持 `AlertDesc` 默认 `copyable: true`（仅纯静态说明条显式 `.copyable(false)`）。

## 不立 ADR 项

常规控件缺陷修复（`ButtonDesc::loading_rect` 与 `intrinsic_size` 对齐、`AlertDesc` `Dim::AUTO` 高度与单元测试）及设置页文案去黑话均不单立 ADR。

## 后果

- **正向**：断点续传速率准确、多源并发进度稳定可理解、新内置节点平滑下发且尊重用户主权、连通性自检与单条测速口径一致、诊断报错可完整复制排查。
- **代价与约束**：`UpdatePhaseState::Downloading` 与 `NetworkSettingsState` 新增可选/非序列化字段；后续调整内置镜像池时必须新增唯一 builtin ID 并走幂等增补函数，严禁硬覆盖用户规则。
