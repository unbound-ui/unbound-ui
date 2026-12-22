---
name: visual-boards
description: >-
{% if options["repo_lang"] | default("zh") == "en" %}
  Generic live visual gallery skill (single-board or hub-and-boards, adaptive N-platform layout) backed by `.github/visual-manifest.toml` v2. Defines media selection (WebP / high-compression H.264 MP4), adaptive layout rules (1 single image, 2-3 side-by-side table, 4+ and videos stacked), hidden-anchor idempotent self-discovery & auto-creation, live overwrite with in-place anomaly alerting, hub anomaly summary, regression tracker sync, and deterministic in-place sync via `scripts/sync-visual-board.mjs`.
  Triggers: /visual-boards, visual-boards, visual gallery, refresh visual boards, update visual baseline.
{% else %}
  通用实况视觉画廊技能（支持单板与总览目录+多模块画廊双模式、任意 N 平台自适应排版），以 `.github/visual-manifest.toml` v2 为配置真源。定义媒介选型（WebP / 高压缩 H.264 MP4）、自适应排版规范（1 平台单图、2–3 平台并排对比表、4+ 平台与短视频纵向堆叠）、隐藏锚点幂等自发现建单、主干实况如实覆盖与异常原地告警、总览异常计数汇总、视觉回归追踪同步，以及 `scripts/sync-visual-board.mjs` 确定性原地同步流程。
  Triggers: /visual-boards, visual-boards, 视觉画廊, 视觉状态刷新, 刷新画廊, 更新视觉基线.
{% endif %}
---

<!-- PENGJ_TEMPLATE_START -->
{% if options["repo_lang"] | default("zh") == "en" %}
# visual-boards -- Live Visual Gallery & Sync Standard (v2)

This skill is the single source of truth for maintaining persistent GitHub Issue visual galleries backed by `.github/visual-manifest.toml` v2. Mainline CI captures real installed artifacts and overwrites boards honestly so regressions are immediately visible rather than hidden behind stale healthy images.

## 1. Role Boundaries Across Visual Skills

| Skill | Single Responsibility | Out of Scope |
| :--- | :--- | :--- |
| `qa-accept` | Run PR/feature-level interactive acceptance, L1-L4 checks, and defect triage when visual judgment is required | Does not block mainline live gallery refreshes |
| `pr` | Attach 1-3 curated low-bandwidth `user-attachments` proofs in PR body/comments to satisfy `gate.yml` | Does not maintain main-branch persistent galleries |
| `go` | End-to-end orchestration; delegates gallery refreshes and visual closure reporting | Never writes `<details>` blocks into `[Visual Status]` |
| **`visual-boards` (this skill)** | Defines media limits, adaptive N-platform layout, anchor self-discovery, live overwrite, anomaly alerting, hub anomaly summary, regression tracker sync, and pure-display rules | Never logs engineering changelogs, never spams gallery comments, never hides broken live captures behind stale images |

## 2. Display Dimensions & Adaptive N-Platform Layouts

### 2.1 Media Selection & Low-Bandwidth Limits

| Media Type | When to Use | Format & Hard Caps |
| :--- | :--- | :--- |
| **Static Image (WebP)** | Static layout, alignment, spacing, icon sharpness, typography, dialogs, empty/error states | **`.webp` (`q=82-85`)**, target `< 300 KB`, hard cap `1 MiB`; `--check-file` hard-blocks PNG |
| **Short Video (H.264 MP4)** | Continuous motion that stills cannot prove: drag preview/drop, scroll/zoom/pan smoothness, transitions, playback | **`libx264` + `yuv420p` + `CRF 28` + `15-20fps` + `-movflags +faststart`** (`-an` if silent), `<= 20s`, target `< 1.5 MiB`, hard cap `4 MiB`; bare URL on its own line (never inside Markdown tables); `--check-file` hard-blocks WebM and GIF |

### 2.2 Adaptive N-Platform Layouts

Platforms are declared explicitly in `.github/visual-manifest.toml` (`platforms = [...]`, not hardcoded to dual-platform):

1. **1 platform static image (WebP)**: Render a single image directly without an empty table column (`![Name (Platform)](url)`).
2. **2-3 platforms static image (WebP)**: Render a side-by-side Markdown table (`| P1 | P2 |` or `| P1 | P2 | P3 |`).
3. **4+ platforms static image (WebP)**: Stack images vertically with a clear platform label above each image.
4. **Short videos (H.264 MP4)**: Never place inside Markdown tables. Always stack bare URLs vertically with platform-labeled captions.
5. **Dual-theme (Light / Dark) pairing**: Any app supporting both Light and Dark themes (including system-theme auto-follow) MUST declare `themes = ["light", "dark"]` in `.github/visual-manifest.toml` and emit `<surface>_light.webp` and `<surface>_dark.webp` (or `<surface>_<state>_light.webp` / `<surface>_<state>_dark.webp`). On 1-platform boards, `sync-visual-board.mjs` automatically pairs matching Light & Dark stills into a 2-column `| Light | Dark |` comparison table; on 2+ platform boards, it emits the Light multi-platform table immediately followed by the Dark table so contrast and hairlines can be verified side-by-side.

## 3. Live Mode, Anomaly Alerting & Regression Tracking

- **Mainline Live Mode (default)**: `sync-visual-board.mjs` overwrites boards in place **without requiring `--qa-checked`**. Broken real captures are never hidden behind stale healthy images.
- **PR-Level `--qa-checked` (optional / backward-compatible)**: Retained for explicit human/agent visual QA confirmation on PR acceptance flows.
- **Inline Anomaly Alerting**: Pass `--status anomaly --anomaly-reason "<reason>"` to insert a visible warning badge and a deterministic `<!-- visual-anomaly: <item_key> | <reason> -->` marker. Replacing the item later with `--status ok` clears the anomaly marker automatically.
- **Hub Directory Anomaly Summary (`--sync-hub`)**: Refreshes the media-free overview directory issue with full Issue URLs (`https://github.com/<owner>/<repo>/issues/<number>`) and per-module anomaly counts.
- **Single Visual Regression Tracker (`--sync-regression-issue`)**: Idempotently discovers or creates the repository's single `[Visual Regression]` issue (`<!-- visual-regression-tracker -->`) and updates a consolidated table of active anomalies in place (zero comment spam).

## 4. Pure-Display & In-Place Update Rules

1. **Zero engineering noise**: Never include dates (`YYYY-MM-DD`), PR/Spec numbers, commit SHAs, software-rasterizer environment names (`Lavapipe`/`Xvfb`/`Win2025`), or top disclaimer banners in gallery text.
2. **One human caption per asset**: Always use `**Item Name**: One concise sentence explaining what the screen shows.`
3. **Fully expanded, zero `<details>`, zero comment spam**: Edit issue bodies in place; reserve comments for reviewer feedback.
4. **Hub directory purity**: Never place images or videos in the hub overview issue.

## 5. Manifest v2 & Anchor-Based Self-Discovery

- **Three-tier contract**: `platforms` -> `[[visual_boards]]` (optional `watch_paths`, optional `issue_number`) -> `[[surfaces]]` -> `states` (WebP) / `flows` (H.264 MP4).
- **Hidden-anchor self-discovery**: Omit `issue_number` in `[[visual_boards]]`. CI/scripts discover existing issues via `<!-- visual-board-id: <board_id> -->` + the `visual-board` label, or auto-create a new issue when missing without ever writing back to the repository.

## 6. Deterministic In-Place Sync Script (`scripts/sync-visual-board.mjs`)

The script source is **100% pure ASCII** for bilingual `i18n_audit` compliance.

```bash
# 1. Local preflight check (blocks PNG, WebM, GIF, empty, and oversized files)
node .agents/skills/visual-boards/scripts/sync-visual-board.mjs \
  --check-file out.webp --check-file out.mp4

# 2. Live multi-platform upsert (adaptive 1 / 2-3 / 4+ layout; no --qa-checked required)
node .agents/skills/visual-boards/scripts/sync-visual-board.mjs \
  --board core-workspace \
  --live \
  --platforms "Windows,Linux,macOS" \
  --scene main-overview \
  --title "Main Overview" \
  --image-multi "Startup View|Default startup workspace.|https://github.com/user-attachments/assets/<u1>|https://github.com/user-attachments/assets/<u2>|https://github.com/user-attachments/assets/<u3>"

# 3. Mark an item as anomalous, refresh hub anomaly counts, and sync the single regression tracker
node .agents/skills/visual-boards/scripts/sync-visual-board.mjs \
  --board core-workspace \
  --status anomaly \
  --anomaly-reason "Image compare stuck on loading placeholder" \
  --replace-image "Startup View||https://github.com/user-attachments/assets/<broken-uuid>" \
  --sync-hub \
  --sync-regression-issue

# 4. Backward-compatible PR-level QA-checked replacement
node .agents/skills/visual-boards/scripts/sync-visual-board.mjs \
  --board core-workspace \
  --qa-checked \
  --replace-image-pair "Split Workspace||https://github.com/user-attachments/assets/<left-uuid>|https://github.com/user-attachments/assets/<right-uuid>"
```

- Pass `--dry-run` to preview changes locally without editing GitHub issues.
{% else %}
# visual-boards —— 通用实况视觉画廊与同步规范（v2）

本技能是以 `.github/visual-manifest.toml` v2 为真源的**通用实况视觉画廊展示与同步规范**。主干 CI 采集真实构建产物后如实覆盖上墙，使渲染退化与卡加载异常第一时间可见，不再被旧健康图遮蔽。

## 1. 与其他技能的职责边界

| 技能 | 唯一职责 | 不做什么 |
| :--- | :--- | :--- |
| `qa-accept` | PR / 功能级热机验收、L1–L4 巡检与缺陷分流 | 不阻塞主干实况画廊刷新 |
| `pr` | 在 PR 正文或评论放 1–3 个精选省流量 `user-attachments` 视觉证据以过 `gate.yml` | 不维护主干常驻画廊 |
| `go` | 端到端编排；委派视觉画廊刷新与收口简报 | 不再手写 `<details>` 折叠块编辑 `[Visual Status]` |
| **`visual-boards`（本技能）** | 规定媒介红线、任意 N 平台自适应排版、隐藏锚点幂等建单、实况如实覆盖、异常原地告警、总览异常汇总与回归追踪同步 | 不写工程流水账、不刷画廊评论区、不用旧健康图掩盖坏图 |

## 2. 展示维度与任意 N 平台自适应排版

### 2.1 媒介选型与省流量硬规格

| 媒介类型 | 适用场景 | 省流量格式与体积红线 |
| :--- | :--- | :--- |
| **静态图（WebP，禁直传 PNG）** | 静态布局、对齐、间距、图标清晰度、文案排版、弹窗/空态/报错态 | 统一 **`.webp`（`q=82–85`）**，单张目标 `< 300 KB`、硬上限 `1 MiB`；`--check-file` 硬拦截 PNG |
| **短视频（高压缩 H.264 MP4，禁 WebM/GIF）** | 连续动态交互：拖拽预览与落盘、滚动/缩放流畅度、动效过渡、播放与进度拖动 | **`libx264` + `yuv420p` + `CRF 28` + `15–20fps` + `-movflags +faststart`**（无声加 `-an`），`<= 20s`、目标 `< 1.5 MiB`、硬上限 `4 MiB`；裸链独占一行（严禁进 Markdown 表格）；`--check-file` 硬拦截 WebM 与 GIF |

### 2.2 自适应多平台排版规则

目标平台由 `.github/visual-manifest.toml` 的 `platforms = [...]` 显式声明（不写死双平台）：

1. **1 平台静态图（WebP）**：直接单图展示（`![名称（平台）](url)`），不留空列。
2. **2–3 平台静态图（WebP）**：自动渲染 2–3 列并排对比表（`| P1 | P2 |` 或 `| P1 | P2 | P3 |`）。
3. **4+ 平台静态图（WebP）**：按平台纵向堆叠展示，每张图上方标注平台名。
4. **短视频（H.264 MP4）**：**严禁放进 Markdown 表格**，一律按平台纵向堆叠裸链接。
5. **双主题（浅色 / 深色）实况对照**：凡支持浅色与深色双主题（含跟随系统主题）的应用，**必须**在 `.github/visual-manifest.toml` 声明 `themes = ["light", "dark"]` 并为各核心页面同时产出 `<surface>_light.webp` 与 `<surface>_dark.webp`（或 `<surface>_<state>_light.webp` / `<surface>_<state>_dark.webp`）。单平台画廊下，`sync-visual-board.mjs` 会自动将同页浅/深图合并为 2 列并排对比表（`| 浅色（Light） | 深色（Dark） |`）；多平台画廊下会自动将同页浅色多平台表与深色多平台表紧邻成对展示，杜绝深色模式对比度与细线退化盲区。

## 3. 实况模式、异常原地告警与回归追踪

- **主干实况模式（默认）**：`sync-visual-board.mjs` 默认允许实况覆盖上墙，**不再强制 `--qa-checked` 阻断**；异常画面如实上墙，避免盲区。
- **PR 级 `--qa-checked`（可选 / 向后兼容）**：保留用于 PR 验收或人工核验显式确认。
- **单条目异常原地告警**：传入 `--status anomaly --anomaly-reason "<原因>"` 时，在该条目前原地标注醒目告警与确定性隐藏标记 `<!-- visual-anomaly: <item_key> | <原因> -->`；后续以 `--status ok` 重采覆盖时自动清除告警标记。
- **总览目录异常计数汇总（`--sync-hub`）**：原地刷新无图总览目录 Issue，使用完整 Issue URL（`https://github.com/<owner>/<repo>/issues/<编号>`）并汇总各模块异常数。
- **仓库唯一「视觉回归追踪 Issue」（`--sync-regression-issue`）**：通过隐藏锚点 `<!-- visual-regression-tracker -->` 幂等自发现或新建仓库唯一 `[Visual Regression]` Issue，原地汇总全部活跃异常表（严禁刷评论区）。

## 4. 纯展示与更新铁律

1. **正文纯展示、零工程噪声**：严禁日期（`YYYY-MM-DD`）、PR/Spec 编号、Commit SHA、`Lavapipe`/`Xvfb`/`Win2025` 或顶部免责横幅。
2. **每图/每视频必带一句人话说明**：格式固定为 `**画面名称**：一句话说明界面看点`。
3. **全展开、零折叠、不刷评论**：严禁 `<details>` 折叠；仅原地编辑正文，不刷更新日志评论。
4. **总览目录纯净性**：总览目录 Issue 严禁放图片或视频。

## 5. 清单 v2 与隐藏锚点自发现

- **三级声明结构**：`platforms` → `[[visual_boards]]`（可选 `watch_paths` 与可选 `issue_number`）→ `[[surfaces]]` → `states`（WebP）/ `flows`（H.264 MP4）。
- **隐藏锚点幂等建单**：建议省略 `[[visual_boards]].issue_number`。脚本通过正文顶部 `<!-- visual-board-id: <board_id> -->` 与 `visual-board` 标签自动发现既有 Issue；不存在时自动新建，**绝不反向提交修改仓库文件**。

## 6. 确定性原地同步脚本（`scripts/sync-visual-board.mjs`）

脚本源码保持 **100% 纯英文/ASCII**（满足双向 `i18n_audit` 门禁）。

```bash
# 1. 上传前本地预检（硬拦截 PNG/WebM/GIF/空文件/超限文件）
node .agents/skills/visual-boards/scripts/sync-visual-board.mjs \
  --check-file out.webp --check-file out.mp4

# 2. 实况多平台整块更新（自适应 1 / 2-3 / 4+ 排版，无需 --qa-checked）
node .agents/skills/visual-boards/scripts/sync-visual-board.mjs \
  --board core-workspace \
  --live \
  --platforms "Windows,Linux,macOS" \
  --scene main-overview \
  --title "主界面总览" \
  --image-multi "默认启动视图|默认启动主界面布局。|https://github.com/user-attachments/assets/<u1>|https://github.com/user-attachments/assets/<u2>|https://github.com/user-attachments/assets/<u3>"

# 3. 单点异常原地告警 + 刷新总览异常计数 + 更新唯一视觉回归追踪 Issue
node .agents/skills/visual-boards/scripts/sync-visual-board.mjs \
  --board core-workspace \
  --status anomaly \
  --anomaly-reason "对比页卡在加载占位文案" \
  --replace-image "默认启动视图||https://github.com/user-attachments/assets/<broken-uuid>" \
  --sync-hub \
  --sync-regression-issue

# 4. 向后兼容：PR 验收显式 --qa-checked 原地换图
node .agents/skills/visual-boards/scripts/sync-visual-board.mjs \
  --board core-workspace \
  --qa-checked \
  --replace-image-pair "左右分屏||https://github.com/user-attachments/assets/<left-uuid>|https://github.com/user-attachments/assets/<right-uuid>"
```

- 可先追加 `--dry-run` 本地预览变更，不实际编辑 GitHub Issue。
{% endif %}
<!-- PENGJ_TEMPLATE_END -->

{% if options["repo_lang"] | default("zh") == "en" -%}
<!-- Project-specific gallery ID quick reference or overrides below (preserved across template updates; source of truth remains .github/visual-manifest.toml). -->
{% else -%}
<!-- 以下为项目专属区域（模板更新时完整保留；画廊映射真源仍为 .github/visual-manifest.toml）。 -->
{% endif -%}
