---
name: visual-boards
description: >-

  通用纯展示视觉画廊技能（支持单板与总览目录+多模块画廊双模式、单平台与双平台并排对比），以 `.github/visual-manifest.toml` 为配置真源。定义媒介选型（WebP / 高压缩 H.264 MP4）、单/双平台排版规范、状态覆盖维度、上墙前 6 项一票否决视觉 QA 门禁与自动缺陷分流、5 条纯展示铁律，以及 `scripts/sync-visual-board.mjs` 确定性原地同步流程。
  Triggers: /visual-boards, visual-boards, 视觉画廊, 视觉状态刷新, 刷新画廊, 更新视觉基线.

---

<!-- PENGJ_TEMPLATE_START -->

# visual-boards —— 通用纯展示视觉画廊与采图即 QA 规范

本技能是以 `.github/visual-manifest.toml` 为真源的**通用视觉画廊展示与同步规范**，目标是让不在电脑旁、只能通过手机或浏览器看图的开发者，**彻底看明白每个界面在各目标平台上的真实状态，且不必靠人工肉眼替 Agent 抓明显的渲染或采图缺陷**。

## 1. 与其他技能的职责边界（零重复）

| 技能 | 唯一职责 | 不做什么 |
| :--- | :--- | :--- |
| `qa-accept` | 跑热机验收、L1–L4 巡检、原始截录、6 项采图即 QA 门禁与缺陷自动分流（归集唯一草稿 `spec`） | 不手拼画廊排版；采完并过视觉自检后委派 `visual-boards` 换图 |
| `pr` | 在 PR 正文或评论放 1–3 个精选省流量 `user-attachments` 视觉证据以过 `gate.yml` | 不维护主干常驻画廊 |
| `autopilot` | 端到端编排；涉及 UI 改动合入或父 `spec` 关单时发布四段式《视觉收口简报》并委派 `visual-boards` 更新画廊 | 不再手写 `<details>` 折叠块编辑 `[Visual Status]` |
| **`visual-boards`（本技能）** | 规定展示维度、单/双平台排版、**上墙前 6 项视觉 QA 门禁与缺陷分流**、5 条纯展示铁律、确定性原地换图 | 不写工程流水账、不刷画廊评论区、不把残次图充数上墙 |

## 2. 展示维度标准

### 2.1 媒介选型与省流量硬规格

| 媒介类型 | 适用场景 | 省流量格式与体积红线 |
| :--- | :--- | :--- |
| **单张静态图（WebP，禁直传 PNG）** | 静态布局、对齐、间距、图标清晰度、文案排版、弹窗/空态/报错态 | 统一 **`.webp`（`q=82–85`）**，单张目标 `< 300 KB`、硬上限 `1 MiB`；`--check-file` 硬拦截 PNG |
| **多态对照图（2–3 张同视角 WebP）** | 离散状态切换：亮色 vs 暗色、折叠 vs 展开、单窗格 vs 分屏、100% vs 150%/200% DPI、宽屏 vs 窄窗、常态 vs 悬停/选中 | 统一 **`.webp`（`q=82–85`）**，同视角构图，每项配一句人话说明 |
| **短视频（高压缩 H.264 MP4，禁 WebM/GIF）** | 静态图看不出好坏的连续动态交互：拖拽预览与落盘、滚动/缩放流畅度、动效过渡、多路播放与进度拖动 | **`libx264` + `yuv420p` + `CRF 28` + `15–20fps` + `-movflags +faststart`**（无声加 `-an`），`<= 20s`、目标 `< 1.5 MiB`、硬上限 `4 MiB`；裸链独占一行（严禁 `#alt`、严禁进 Markdown 表格）；`--check-file` 硬拦截 WebM 与 GIF |

### 2.2 单平台与双平台排版规范

1. **双平台共有静态图（WebP）**：采用 2 列并排对比表（默认 `| Windows | Linux |`，可通过 `--platforms "Left,Right"` 自定义），上方一句统一说明：
   ```markdown
   **左右分屏（暗色主题）**：进入分屏后顶栏切换为 40px 简洁模式，左右窗格各自显示独立标签栏。

   | Windows | Linux |
   | :---: | :---: |
   | ![左右分屏（暗色主题） - Windows](https://github.com/user-attachments/assets/<left-uuid>) | ![左右分屏（暗色主题） - Linux](https://github.com/user-attachments/assets/<right-uuid>) |
   ```
2. **单平台静态图（WebP）**：直接单图展示（平台专属界面在名称末尾标注 `（Windows）`/`（Linux）`/`（macOS）`），绝不留空列：
   ```markdown
   **融合标题栏（Windows）**：无边框窗口顶部 48px 融合标题栏，标签页与窗口控制区一体化排布。

   ![融合标题栏（Windows）](https://github.com/user-attachments/assets/<uuid>)
   ```
3. **短视频（H.264 MP4）**：**严禁放进 Markdown 表格**，裸链接紧跟说明下方独占一行；双平台录屏按平台上下排列：
   ```markdown
   **分屏切换与拖拽录屏（Windows）**：连续拖拽预览、分屏切换与吸附反馈实机录屏。

   https://github.com/user-attachments/assets/<left-video-uuid>

   **分屏切换与拖拽录屏（Linux）**：连续拖拽预览、分屏切换与吸附反馈实机录屏。

   https://github.com/user-attachments/assets/<right-video-uuid>
   ```

### 2.3 状态覆盖维度

按功能实际具备的状态覆盖（不具备的维度直接跳过，绝不凑数）：
1. **默认主态**：打开该模块第一眼看到的常规状态。
2. **交互 / 激活态**：悬停、选中、展开抽屉、弹出右键菜单或弹窗。
3. **主题与缩放态**：涉及配色、DPI 或密度改动时，补齐暗色 + 亮色或 150%/200% 缩放。
4. **边界与异常态**：长文本截断、窄窗口折行、空列表或异常警示条。
5. **动态过程态**：涉及动画、拖拽、播放或连续滚动时，补 1 段短视频呈现完整手感。

## 3. 采图即 QA：上墙前 6 项强制视觉自检与自动缺陷分流

每张待上墙的截图/录屏在调用 `sync-visual-board.mjs` 前，执行 Agent **必须逐张实际看图验收**（严禁仅凭进程退出码或文件非空盲传）。

### 3.1 六项一票否决视觉门禁（任一命中即阻断上墙）

1. **文字与字形完整**：无方块乱码（`□□□`）、无缺字/断字/字形图集花屏重叠、无非预期语言混入。
2. **图标与主题材质完整**：无图标退化为纯白/纯黑占位块、无亮/暗主题撕裂或低对比度看不清。
3. **页面与场景 100% 对号入座**：截图内容与标题/说明严格一致，无错页、无跨条或跨板复贴同一张截图。
4. **零异常环境污染**：非刻意演示异常态的场景，画面不得残留异常红/黄报错条、系统任务栏或空占位舞台。
5. **平台标签真实一致**：标明平台来源的截图/录屏必须真实采集自对应平台环境。
6. **省流量格式与体积达标**：上传前通过 `--check-file`——静态图必须为 WebP（`<= 1 MiB`、目标 `< 300 KB`，硬拦截 PNG）；短视频必须为 H.264 MP4（`<= 4 MiB`、目标 `< 1.5 MiB`，硬拦截 WebM/GIF）。

### 3.2 自动缺陷分流（零人工决策）

- **采图脚本或热机环境问题**（缺字体/运行库、切页点错、软光栅首帧未稳定、误留报错条、直传 PNG）：**当场自修并重采**，直到 6 项全绿再上墙。
- **产品真实渲染或 UI Bug**（丢字花屏、白块图标、主题撕裂、布局错乱）：**严禁把坏图硬塞画廊充数**；保持该槽位为 `_待修复后补采_`（或保留上一版健康图），并将缺陷截图与复现路径统一归集到仓库唯一草稿 `spec` Issue（遵循 `qa-accept` 规范），待修复合入后再补采。

## 4. 五条展示与更新铁律

1. **动什么就换什么图**：改动影响某些界面状态时，合入前重新采集、通过 6 项自检并**原地替换**对应旧图/视频，保证画廊始终与默认分支一致。
2. **正文纯展示、零工程噪声**：画廊正文**严禁**出现日期（`YYYY-MM-DD`）、PR/Spec 编号、Commit SHA、底层验证环境名（`Lavapipe`/`Xvfb`/`Win2025`）、测试通过数或顶部说明横幅。
3. **每图/每视频必带一句人话说明**：格式固定为 `**画面名称**：一句话说明界面看点`，严禁光秃秃贴图或裸链。
4. **全展开、零折叠、不刷评论**：严禁 `<details>` 折叠；更新画廊只原地编辑正文，**严禁**往画廊评论区发更新日志（评论区留给审查者提意见）。
5. **多板总览目录纯净性（`hub-and-boards` 模式）**：总览目录 Issue 严禁放图片或视频，且目录表必须使用完整 Issue URL（`https://github.com/<owner>/<repo>/issues/<编号>`）。

## 5. 画廊双模式与清单映射（真源：`.github/visual-manifest.toml`）

- **`single-board`（单板模式）**：未声明 `[[visual_boards]]` 时的默认模式。通过 `[visual_status].issue_number` 指向唯一常驻画廊 Issue；调用脚本时省略 `--board`（或传 `--board default`）。
- **`hub-and-boards`（目录+多画廊模式）**：声明 `[[visual_boards]]` 或显式 `mode = "hub-and-boards"` 时启用。调用脚本时必须传 `--board <id>` 指向具体模块画廊；省略 `--board` 会被拦截以保护无图总览目录。
- 需要临时指定目标时，可用 `--issue <编号>` 显式覆盖清单解析。

## 6. 确定性原地换图脚本（`scripts/sync-visual-board.mjs`）

上传前先将原始图/录屏压成省流量格式、跑 `--check-file` 过本地硬预检，再经 `gh >= v2.107.0 --attach` 直传目标仓原生 `user-attachments`（私有仓严禁上传至公开代理仓）：

```bash
# 1. 截图转 WebP（q=82–85）
python3 -c 'from PIL import Image; Image.open("raw.png").save("out.webp", "WEBP", quality=84, method=6)'

# 2. 录屏压成高压缩 H.264 MP4（无声交互加 -an；需测音频时保留 -c:a aac -b:a 96k）
ffmpeg -y -i raw.mp4 -c:v libx264 -pix_fmt yuv420p -crf 28 -r 20 -movflags +faststart -an out.mp4

# 3. 上传前本地预检（硬拦截 PNG/WebM/GIF/空文件/超限文件）
node .agents/skills/visual-boards/scripts/sync-visual-board.mjs \
  --check-file out.webp --check-file out.mp4
```

实际写入画廊必须传入 `--qa-checked`（`--dry-run` 除外）；未显式传 `--repo` 时脚本自动经 `gh repo view` / `git remote get-url origin` 推断仓库。

### 方式 A：单张图 / 双平台对比图 / 视频精准原地替换

```bash
# 同时替换双平台对比表左右图（留空说明可保留原说明）
node .agents/skills/visual-boards/scripts/sync-visual-board.mjs \
  --board core-workspace \
  --qa-checked \
  --replace-image-pair "左右分屏（暗色主题）||https://github.com/user-attachments/assets/<left-uuid>|https://github.com/user-attachments/assets/<right-uuid>"

# 只替换左/右单侧图（--replace-image-win / --replace-image-linux 或 --replace-image-left / --replace-image-right）
node .agents/skills/visual-boards/scripts/sync-visual-board.mjs \
  --board core-workspace \
  --qa-checked \
  --replace-image-win "左右分屏（暗色主题）||https://github.com/user-attachments/assets/<left-uuid>"

# 替换单平台图或双平台视频（单板模式下可省略 --board）
node .agents/skills/visual-boards/scripts/sync-visual-board.mjs \
  --qa-checked \
  --replace-image "融合标题栏（Windows）||https://github.com/user-attachments/assets/<uuid>"

node .agents/skills/visual-boards/scripts/sync-visual-board.mjs \
  --qa-checked \
  --replace-video-pair "分屏切换与拖拽录屏||https://github.com/user-attachments/assets/<left-mp4>|https://github.com/user-attachments/assets/<right-mp4>"
```

### 方式 B：整块新增或重写场景区块

```bash
node .agents/skills/visual-boards/scripts/sync-visual-board.mjs \
  --board core-workspace \
  --qa-checked \
  --platforms "Windows,Linux" \
  --lang zh \
  --scene main-layout \
  --title "主工作区与左右分屏" \
  --image "融合标题栏（Windows）|无边框窗口顶部 48px 融合标题栏。|https://github.com/user-attachments/assets/<single-uuid>" \
  --image-pair "左右分屏（暗色主题）|顶栏切换为 40px 简洁模式，左右窗格独立显示标签栏。|https://github.com/user-attachments/assets/<left-uuid>|https://github.com/user-attachments/assets/<right-uuid>" \
  --video-pair "分屏切换与拖拽录屏|连续拖拽预览与吸附反馈动态演示。|https://github.com/user-attachments/assets/<left-mp4>|https://github.com/user-attachments/assets/<right-mp4>"
```

- 可先追加 `--dry-run` 本地预览变更，确认无误后再去掉 `--dry-run` 并带 `--qa-checked` 实际写入。

<!-- PENGJ_TEMPLATE_END -->

<!-- 以下为项目专属区域（模板更新时完整保留；画廊映射真源仍为 .github/visual-manifest.toml）。 -->
