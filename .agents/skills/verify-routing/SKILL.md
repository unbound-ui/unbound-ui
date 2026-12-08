---
name: verify-routing
description: >-
  跨本机、低内存免编译虚拟机、高性能 PC Dagu 节点（已配置时默认首选，直替慢速云端 CI 跑 Windows + WSL2 Linux 双环境）、公开仓库 GitHub Actions CI、私有仓库同组织 ci-worker 代理仓及跨平台云端热机池（Live DevBox Pool）的统一验证路由规范。在免编译环境（总内存 <= 4 GiB 或可用内存 < 3 GiB）下严禁本地跑 cargo check/clippy/test。
  Triggers: verify, check, test, ci, ci-worker, adhoc, prototype, live-desktop, devbox, 热机池, 低内存, 免编译, 沙盒, 远程验证, dagu, pc1, github actions.
---

<!-- PENGJ_TEMPLATE_START -->
# Verify Routing — 环境分级、Dagu 优先与云端热机池路由

按**执行环境资源**、**是否具备高性能 PC Dagu 节点**与**仓库可见性**统一路由构建与测试验证，杜绝轻量云端沙盒 OOM/爆盘，同时用本地高配算力直替慢速云端 CI。

## 1. 环境探针与免编译红线

在陌生或虚拟化环境执行构建/测试前，先探测当前资源（优先 `pengj-templates-cli doctor` / `pengj-templates-cli setup --dry-run`，回退 `free -m` 与 `df -h .`）：

- **免编译环境（No-Build Environment）**（非 CI 运行器，且**总物理内存 `<= 4 GiB`** 或**可用内存 `< 3 GiB`**）：
  - **严禁本地执行任何触发 `rustc` 或原生编译的命令**：禁止 `cargo check`、`cargo clippy`、`cargo test`、`cargo nextest`、`cargo build`、`just check`、`just test`。
  - **仅允许本地执行秒级非编译门禁**：`cargo fmt --check`、`just gate-check` / `pengj-templates-cli gate check`、`pengj-templates-cli gate check-adr`、提交标题校验（门禁与提交 scope 白名单见 `.pengj-templates/gate.toml`）。
  - **所有编译与测试一律走远程路由**（按第 2 节优先、第 3 节回落）。
- **小磁盘临时受限环境**（内存 > 4 GiB，但磁盘可用空间 `< 20 GiB`）：
  - 通过 `pengj-templates-cli setup` 关闭增量编译（`CARGO_INCREMENTAL=0`）；大型工作区避免在本地做全量编译，优先交由 Dagu 或远程热机池跑重型测试。
- **标准主力机 / 高配环境**（内存 > 4 GiB 且磁盘充裕）：
  - 按项目常规流程本地运行 `just check` / `just test` / `cargo nextest run`（启用 `bque` 层时统一经 `bque run --` 排队）。

## 2. 首选远程路由：高性能 PC Dagu（已配置时默认直替云端 CI）

- **只要会话或环境已提供高性能 PC Dagu 节点**（如 PC1，凭证位于 `~/.config/dagu_url` 与 `~/.config/dagu_token`），**研发验证与最终验收默认全走 Dagu（Windows + 同机 WSL2 Linux 双环境），直接跳过慢速云端 CI**。
- 严格遵守 `dagu` 技能规范：REST API `/api/v1`、`shell: pwsh` + `script: |` + UTF-8 头 + `working_dir` + 0 秒假绿哨兵、共享 `CARGO_TARGET_DIR` + `sccache` + `bque run --`（满血并发，严禁硬编码 `-j 1/2` 或 `--test-threads=2/4`、严禁篡改共享 `target/` 的 debug/wrapper 指纹、`verify-wsl` 外层走 Windows 侧 `bque`、严禁写入明文 `GH_TOKEN`）、就地 worktree 复用（失败保留，通过再清）与固定 DAG 名复用及收尾清理。
- **硬分支保护例外**：仅当目标仓库存在 GitHub 硬分支保护要求 `ci/*` 状态检查时，才在 **Dagu 全绿之后临合并前** 触发一次云端 CI 拿通行证。

## 3. 回落路由：跨平台云端热机池与仓库级门禁（未提供 Dagu 节点时使用）

当未提供 Dagu 节点时，先判定仓库可见性（`gh repo view --json isPrivate -q .isPrivate` 或 GitHub API）：

### A. 公开仓库（Public）—— 静态门禁 + 跨平台云端热机池
- 推送工作分支或提 PR 后，由 `gate.yml` 自动完成秒级静态门禁（提交标题、ADR 唯一性、代码语言守卫、文案语言与 `cargo fmt --check`）。
- 编译、单测与桌面视觉验收统一走第 D 节**跨平台云端热机池（`live-desktop.yml`）**；若仓库仍保留传统批处理工作流，可用 `gh run list --branch <branch>` / `gh pr checks <pr>` 轮询状态（单次轮询不超过 `240s`），失败时用 `gh run view <run_id> --log-failed`（REST API 下载日志遇 `302` 重定向**务必去掉 `Authorization` 头**）。

### B. 私有仓库（Private）—— 走同组织公开 `ci-worker` 代理仓
- 在**同一 GitHub 组织/账号**下按优先级自动发现公开 CI 代理仓：
  1. `<org>/ci-worker-<repo>`
  2. `<org>/ci-worker`
- 所有代理仓均为上游 `pengjiaxusz/ci-worker` 的**零差异 Fork**，完全由目标仓库内的 `.pengj-templates/ci-worker.toml`（代理作业清单）配置驱动，严禁修改 Fork 内的 workflow 代码。
- 迭代开发与桌面验收优先复用同组织代理仓提供的 `live-desktop.yml` 热机池；需回写 `ci/*` Commit Status 时，按 `ci-run.yml` 执行定向或全量验证。

### C. 跨平台云端热机池（Live DevBox Pool）标准开发与验收流
- **首选云端迭代模式**：替代传统按 push/PR 冷启动跑全量矩阵的重型 CI，面向高频“改一点 → 增量重编 → 定向测试 / 真窗口验收”的 Agent 研发闭环。
- **双平台与桌面模式**：
  - `os_mode=linux`、`enable_desktop=false`（无头快编默认，`ubuntu-24.04` 约 25 秒就绪）。
  - `os_mode=linux`、`enable_desktop=true`（自动就绪 `Xvfb` 1920x1080 + `openbox` + Mesa Lavapipe 软件 Vulkan + `xdotool`/`wmctrl`/`scrot`）。
  - `os_mode=windows`、`enable_desktop=true`（`windows-2025` + Lavapipe + VDD 1080p 副屏；`enable_desktop=false` 时跳过桌面驱动仅作纯编译机）。
  - 会话内强制开启 `CARGO_INCREMENTAL=1` 并在构建期停用 `RUSTC_WRAPPER=sccache`，确保连续修改真正走增量编译。
- **Agent 标准四步闭环**（统一使用 `live_desktop_client.py --repo <owner/repo> ...`）：
  1. **租用（`acquire`）**：先执行 `pool-list` / `acquire --owner <agent-id> --os <linux|windows> --desktop <true|false>` 原子抢租匹配的 `idle` 热机（0 秒冷启动直连开干）。池中无空闲机时再触发扩容（公开仓触发 `live-desktop.yml`，私有仓触发同组织 `<org>/<worker>` 的 `live-desktop.yml`），**单组织并发软上限建议控制在 8–10 台**（为 GitHub Free 20 并发留足余量）。
  2. **增量改错与桌面验收**：用 `sync git_ref` 切分支/SHA 或 `sync apply_patch` 原地打 unified diff（免频繁 push），用 `exec`（支持超时、中断 `exec-kill` 与输出分页 `exec-page`）跑增量编译/定向测试，用 `fs` 读写文件与回传产物，桌面模式下用跨平台一致的 `screenshot` / `burst-shot` / `window` / `input` / `app` 完成真窗口验收。
  3. **原地洁净合并主干终检**：准备合入 `main` 前，在当前活热机上执行 `sync merge_main`（强制校验 `git status --porcelain` 工作区洁净），原地跑通终检后再推送合并。
  4. **归还（`release`）而非销毁**：任务结束后执行 `release --owner <agent-id>`，控制桥自动 `git reset --hard && git clean -fd` 洗净源码与未跟踪文件但**完整保留 `target/`** 并切回 `idle`，供下一个任务首轮即命中增量编译；仅在主动缩容时调用 `shutdown`。
- **生命周期与缓存保鲜**：默认 **20 分钟智能空闲自动关机**（命令执行期间暂停计时，任意控制请求重置计时，支持 `set-idle-timeout` 动态调整）；单机运行至 **330 分钟（5.5 小时）软上限**自动切入 `draining` 等当前命令完成后优雅退场（回执含 `max_duration_reached: true` 供接力）；退出阶段（`if: always()`）仅按 `Cargo.lock` 哈希回写第三方依赖缓存，严禁将工作区 `incremental` 目录写入平台缓存。
<!-- PENGJ_TEMPLATE_END -->

## 本仓库（`unbound-ui`）补充约定

- 本仓库已裁撤传统冷启动重型工作流（`ci.yml`）与临时工作流（`adhoc.yml`），保留 `gate.yml`、`cache-cleanup.yml`、`parity-smoke.yml` 与跨平台热机池入口 `live-desktop.yml`。
- 在热机或本机运行 `unbound-app` 单元与集成测试时，务必加 `--lib --tests`（如 `cargo nextest run -p unbound-app --lib --tests`）或使用 `just test-fast -p unbound-app`，跳过 `examples/` 下的 10 个示例二进制以节省编译耗时；需要验收示例时再单独运行 `just test-examples`。