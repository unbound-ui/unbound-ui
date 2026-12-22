---
name: unbound-ui-visual
description: >-
{% if options["repo_lang"] | default("zh") == "en" %}
  Live visual capture adapter skill for `unbound-ui` projects consuming `visual-capture-reusable.yml`. Provides 100% pure-ASCII silent installer (`scripts/install-unbound-app.mjs`) supporting `unbound-installer --silent`, Linux `.deb`, and portable archives, plus semantic-tree capture driver (`scripts/capture-unbound-app.mjs`) driving real installed apps via `unbound-agent` / `unbound-mcp` / declarative control plane to produce WebP/MP4 media and `capture-report.json`.
  Triggers: /unbound-ui-visual, unbound-ui-visual, unbound visual capture, install-unbound-app, capture-unbound-app.
{% else %}
  面向 `unbound-ui` 项目的实况视觉采集 CI 适配技能（对接 `visual-capture-reusable.yml`）。提供 100% 纯 ASCII 通用静默安装适配器（`scripts/install-unbound-app.mjs`，兼容 `unbound-installer --silent`、Linux `.deb` 与便携包）与无障碍语义树实况采图驱动器（`scripts/capture-unbound-app.mjs`，通过 `unbound-agent` / `unbound-mcp` / 约定控制面驱动真实安装后的应用切页、造状态、执行操作、等待首帧稳定并配合真实桌面截屏/FFmpeg 录屏输出产物与 `capture-report.json`）。
  Triggers: /unbound-ui-visual, unbound-ui-visual, unbound 实况采图, install-unbound-app, capture-unbound-app.
{% endif %}
---

<!-- PENGJ_TEMPLATE_START -->
{% if options["repo_lang"] | default("zh") == "en" %}
# unbound-ui-visual -- Live Visual Capture Adapter for `unbound-ui`

This skill is injected only when the optional `unbound-ui` template layer is enabled. It connects `unbound-ui` desktop apps to the generic `visual-capture-reusable.yml` pipeline defined by `visual-delivery`.

## 1. Provided Scripts (100% Pure ASCII)

| Script | Responsibility |
| :--- | :--- |
| `scripts/install-unbound-app.mjs` | Silently installs `unbound-installer` (`--silent`), Linux `.deb`, `.tar.gz`/`.zip` archives, or `.AppImage`, then probes the installed binary path and emits a JSON summary. |
| `scripts/capture-unbound-app.mjs` | Launches the real installed `unbound-ui` binary, drives page navigation, state setup, and actions via `unbound-agent` (accessibility semantic tree, zero coordinate coupling), `unbound-mcp`, or a declarative scenario JSON, waits for first-frame settle, captures real desktop screenshots / FFmpeg H.264 MP4 flows, and writes `capture-report.json` (plus `driver-health.json` on issues). |

## 2. Standard Integration Contract (`visual-capture-reusable.yml`)

### 2.1 Silent Installer Hook

```bash
node .agents/skills/unbound-ui-visual/scripts/install-unbound-app.mjs \
  --installer "${VISUAL_INSTALLER_PATH}" \
  --app-dir "${VISUAL_APP_DIR}" \
  --mode auto \
  --bin-name "<app-binary-name>" \
  --output-json "${VISUAL_APP_DIR}/install-report.json"
```

Supported `--mode` values:
- `auto`: detects `.deb`, `unbound-installer` (`.exe` / executable), `.tar.gz`/`.tgz`, `.zip`, `.AppImage`.
- `unbound-silent`: executes `<installer> --silent`.
- `deb`: runs `dpkg -i` with `apt-get install -f -y -qq` recovery.
- `archive`: extracts `.tar.gz`, `.tgz`, or `.zip` into `--app-dir`.
- `custom`: delegates to `--custom-cmd` (reads `VISUAL_INSTALLER_PATH` and `VISUAL_APP_DIR`).

### 2.2 Semantic Capture Driver Hook

```bash
node .agents/skills/unbound-ui-visual/scripts/capture-unbound-app.mjs \
  --app-bin "<resolved-binary-path>" \
  --output-dir "${VISUAL_OUTPUT_DIR}" \
  --board-id "${VISUAL_BOARD_ID}" \
  --platform "${VISUAL_PLATFORM}" \
  --manifest "${VISUAL_MANIFEST}" \
  --control-mode auto \
  --scenario ".github/visual-scenarios/${VISUAL_BOARD_ID}.json"
```

Environment variables consumed automatically from `visual-capture-reusable.yml`:
- `VISUAL_OUTPUT_DIR`, `VISUAL_PLATFORM`, `VISUAL_BOARD_ID`, `VISUAL_BOARD_NAME`
- `VISUAL_MANIFEST`, `VISUAL_THEMES` (comma-separated, e.g. `light,dark`), `VISUAL_FFMPEG_BIN`, `VISUAL_APP_DIR`, `VISUAL_APP_BIN`
- `UNBOUND_AGENT_BIN`, `UNBOUND_MCP_BIN`, `UNBOUND_CONTROL_MODE`

### 2.3 Output Directory Layout

Written directly inside `VISUAL_OUTPUT_DIR`:
- `<surface>_<state>.png` (or `<surface>_light.png` / `<surface>_dark.png` for dual-theme apps): static desktop screenshots for each surface state (transcoded to WebP and health-checked by `visual-capture-reusable.yml`). When `VISUAL_THEMES` (or `--themes light,dark`) is set, apps supporting Light/Dark themes MUST expose a deterministic theme override (e.g., `--visual-theme <light|dark>` or `UNBOUND_THEME=<light|dark>`) and capture both variants so Dark Mode is never left unverified.
- `<surface>_<flow>.mp4`: H.264 MP4 flow recordings (`yuv420p`, `crf 28`, `18fps`, `-movflags +faststart`, `-an`).
- `capture-report.json`: structured per-capture status, control backend, settled timings, media list, and issues.
- `driver-health.json`: emitted when any step fails, times out, or detects a crash/blank state so CI surfaces anomalies in place without masking them behind stale images.

## 3. Declarative Scenario JSON Schema

Optional scenario file passed via `--scenario`:

```json
{
  "board_id": "core-workspace",
  "settle_ms": 1500,
  "launch_args": [],
  "steps": [
    {
      "kind": "state",
      "name": "workspace_default",
      "actions": [
        { "op": "wait_ready", "timeout_ms": 15000 },
        { "op": "click_role", "role": "button", "label": "Workspace" },
        { "op": "wait_text", "text": "Ready", "timeout_ms": 8000 }
      ]
    },
    {
      "kind": "flow",
      "name": "workspace_drag_flow",
      "duration_sec": 6,
      "actions": [
        { "op": "invoke", "selector": "toolbar.open_panel" }
      ]
    }
  ]
}
```
{% else %}
# unbound-ui-visual —— `unbound-ui` 实况视觉采集 CI 适配技能

本技能仅在启用可选 `unbound-ui` 模板层时注入，负责把 `unbound-ui` 桌面应用无缝接入 `visual-delivery` 层提供的通用 `visual-capture-reusable.yml` 免编译实况采集流水线。

## 1. 内置脚本（100% 纯 ASCII）

| 脚本 | 职责 |
| :--- | :--- |
| `scripts/install-unbound-app.mjs` | 统一适配 `unbound-installer --silent` 静默安装、Linux `.deb`、`.tar.gz`/`.zip` 便携包解压与 `.AppImage`，安装完成后自动探测真实二进制路径并输出结构化 JSON。 |
| `scripts/capture-unbound-app.mjs` | 启动真实安装后的 `unbound-ui` 应用，通过 `unbound-agent`（无障碍语义树，零坐标依赖）、`unbound-mcp` 或约定控制面驱动切页、造状态、执行操作、等待首帧稳定，并配合真实桌面截屏/FFmpeg 录屏输出符合 CI 契约的媒体与 `capture-report.json`。 |

## 2. 对接 `visual-capture-reusable.yml` 标准契约

### 2.1 静默安装入口

```bash
node .agents/skills/unbound-ui-visual/scripts/install-unbound-app.mjs \
  --installer "${VISUAL_INSTALLER_PATH}" \
  --app-dir "${VISUAL_APP_DIR}" \
  --mode auto \
  --bin-name "<app-binary-name>" \
  --output-json "${VISUAL_APP_DIR}/install-report.json"
```

支持的 `--mode` 取值：
- `auto`：自动识别 `.deb`、`unbound-installer`（`.exe` / 可执行安装包）、`.tar.gz`/`.tgz`、`.zip`、`.AppImage`。
- `unbound-silent`：执行 `<installer> --silent`。
- `deb`：执行 `dpkg -i`（失败时自动 `apt-get install -f -y -qq` 补依赖）。
- `archive`：解压 `.tar.gz`、`.tgz` 或 `.zip` 至 `--app-dir`。
- `custom`：透传执行 `--custom-cmd`（环境变量注入 `VISUAL_INSTALLER_PATH`、`VISUAL_APP_DIR`）。

### 2.2 语义树实况采图驱动入口

```bash
node .agents/skills/unbound-ui-visual/scripts/capture-unbound-app.mjs \
  --app-bin "<resolved-binary-path>" \
  --output-dir "${VISUAL_OUTPUT_DIR}" \
  --board-id "${VISUAL_BOARD_ID}" \
  --platform "${VISUAL_PLATFORM}" \
  --manifest "${VISUAL_MANIFEST}" \
  --control-mode auto \
  --scenario ".github/visual-scenarios/${VISUAL_BOARD_ID}.json"
```

自动读取的 `visual-capture-reusable.yml` 环境变量：
- `VISUAL_OUTPUT_DIR`、`VISUAL_PLATFORM`、`VISUAL_BOARD_ID`、`VISUAL_BOARD_NAME`
- `VISUAL_MANIFEST`、`VISUAL_THEMES`（逗号分隔主题列表，如 `light,dark`）、`VISUAL_FFMPEG_BIN`、`VISUAL_APP_DIR`、`VISUAL_APP_BIN`
- `UNBOUND_AGENT_BIN`、`UNBOUND_MCP_BIN`、`UNBOUND_CONTROL_MODE`

### 2.3 输出目录约定

产物直接写入 `VISUAL_OUTPUT_DIR`：
- `<surface>_<state>.png`（双主题应用统一命名为 `<surface>_light.png` / `<surface>_dark.png`）：每个界面状态的真实桌面截图（由 `visual-capture-reusable.yml` 自动转码为 WebP 并执行白屏/黑屏/纯色健康检测）。支持深浅双主题的应用在收到 `VISUAL_THEMES`（或 `--themes light,dark`）时，应提供确定性主题覆写入口（如 `--visual-theme <light|dark>` 或 `UNBOUND_THEME=<light|dark>`）并分别实拍浅色与深色两套图。
- `<surface>_<flow>.mp4`：H.264 MP4 交互录屏（`yuv420p`、`crf 28`、`18fps`、`-movflags +faststart`、`-an`）。
- `capture-report.json`：记录控制后端、各步骤耗时、产出媒体清单与异常明细。
- `driver-health.json`：当步骤失败、超时或检测到崩溃/异常占位时自动输出，供 CI 原地标记告警且不掩盖问题。

## 3. 声明式场景 JSON 契约

通过 `--scenario` 传入可选场景描述文件：

```json
{
  "board_id": "core-workspace",
  "settle_ms": 1500,
  "launch_args": [],
  "steps": [
    {
      "kind": "state",
      "name": "workspace_default",
      "actions": [
        { "op": "wait_ready", "timeout_ms": 15000 },
        { "op": "click_role", "role": "button", "label": "Workspace" },
        { "op": "wait_text", "text": "Ready", "timeout_ms": 8000 }
      ]
    },
    {
      "kind": "flow",
      "name": "workspace_drag_flow",
      "duration_sec": 6,
      "actions": [
        { "op": "invoke", "selector": "toolbar.open_panel" }
      ]
    }
  ]
}
```
{% endif %}
<!-- PENGJ_TEMPLATE_END -->
