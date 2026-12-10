# Microsoft Edge 垂直标签栏与标签组视觉/交互规范及 `unbound-ui` 现状差距调研报告

> 调研日期：2026-12-11  
> 调研范围：Microsoft Edge 官方文档、Microsoft Edge Insider 官方公告与社区讨论、Microsoft Learn WinUI / Fluent 2 控件规范、Chromium 源码与 Chrome Extensions `tabGroups` API、Mozilla Firefox 官方标签组文档，以及 `unbound-ui` 仓库现有 ADR 与源码全链路审计（`unbound-workspace` / `unbound-widgets` / `unbound-app`）。

---

## 1. 核心结论与差距总览

`unbound-ui` 在 **数据模型层（`unbound-workspace`）** 已完整落地了 ADR-0070 规划的标签色彩组（9 色 Fluent 语义色盘、连续块归一化、折叠保留激活、入/出组与整组重排），但在 **视觉呈现层（`unbound-widgets`）** 与 **壳层交互编排层（`unbound-app`）** 存在多处明显断层，直接导致当前垂直标签栏「观感厚重、按钮空白、排版错位」以及标签组「无法慢拖成组、无法拖拽入/出组、垂直拖拽失灵」：

1. **垂直标签栏视觉与布局 6 大核心缺陷**：
   - **顶部工具栏与图钉按钮空白/错位**：右上角图钉/折叠切换按钮（`pin_toggle_button_rect`）仅绘制空圆角矩形底色，**完全未绘制图标或文字**（`crates/unbound-widgets/src/vertical_tab_strip.rs:586–603`）；左上角按钮硬编码 `"Workspaces"` 文本但实际打开 `TabActionsFlyout`（`workspace_shell.rs:2302–2303`），折叠态下同样变成无图标空白方块（`vertical_tab_strip.rs:547–572`）。
   - **未激活标签与按钮滥用实心卡片底 + 零悬停反馈**：所有普通标签行、`+ New Tab` 及顶部按钮常驻 `Token::CARD_BG` 实心背景，且 `VerticalTabStripWidget::emit_laid_out` 显式忽略 `_control: ControlState`（`vertical_tab_strip.rs:914`），既无悬停浅底高光，也未按 Edge 规范在非悬停行隐藏 `×` 关闭钮（`vertical_tab_strip.rs:801–823`），视觉噪音极高。
   - **固定标签区缺少水平分割线且存在图标/首字母重影**：展开态 4–5 列固定图标网格与普通标签区之间未绘制 `1px` 分割线（`vertical_tab_strip.rs:227–256`）；且当固定/折叠态标签同时有 `icon_badge` 和 `title` 时，第 713–742 行与第 774–790 行在中心同一矩形先后叠加绘制图标和首字母，造成重影。
   - **`+ New Tab` 按钮焊死底部、无分割线、左内边距为零**：`vertical_tab_strip.rs:411–420` 无论标签数量多少均将按钮固定在栏底，违背 Edge「未溢出紧跟末标签、溢出时才吸底」规范；且缺少上方分割线，`"+ New Tab"` 文本零左内边距紧贴按钮左缘（`vertical_tab_strip.rs:832–853`），与普通标签文本（左偏 `10dp/28dp`）严重不齐。
   - **垂直栏滚动链在壳层断裂**：`workspace_shell.rs:2384–2401` 的 `AppEvent::ScrollChanged` 未监听 `vertical_tab_scroll_area_node`，且 `AppEvent::Wheel`（`workspace_shell.rs:2451–2476`）在垂直栏上错误调用水平布局 `WorkspaceTabStripLayout` 计算滚轮滚动。
   - **未固定悬停浮层无防抖延迟与弹窗保护**：`workspace_shell.rs:1861–1887` 仅凭 `PointerMove` 坐标做零延迟布尔切换，擦边即闪现/闪退，且在浮层内打开右键菜单或色彩组编辑器时未锁定浮层展开态。
2. **标签组视觉与交互 5 大核心缺陷**：
   - **慢拖自动成组（Drag-to-Group）完全缺失**：全仓无「边缘重排区 vs 中心重叠成组热区」划分、无停留计时器（dwell timer）及成组轮廓高亮预览。
   - **拖拽入/出已有色彩组在壳层未接通**：`workspace.rs:722` 已实现 `reorder_tab_with_color_group_follow`，但 `workspace_shell.rs:4717` 提交 `SameGroupReorder` 时仍调用普通 `reorder_tab`。
   - **垂直标签栏主轴拖拽未镜像**：`workspace_drag.rs:1410–1422` 与 `2952–2969` 仍硬编码按 `cursor.y` 偏离判定撕裂、按 `cursor.x` 计算插入索引，导致垂直栏内上下拖拽超过 `36dp` 即误触发拆窗，且 `vertical_insert_indicator_y`（`workspace_shell.rs:607`）从未被赋值。
   - **整组标题头拖拽未接通**：`workspace_drag.rs:2080` 已提供 `begin_live_color_group_drag`，但 `workspace_shell.rs:2041–2051` 的 `PointerDown` 未检测 `resolve_color_group_header_node`。
   - **水平/垂直色标视觉与编辑气泡细节差距**：水平栏成员标签仅各自绘制左右缩进 `4dp` 的孤立 `2px` 顶条（`workspace_chrome.rs:1610–1624`），缺少贯穿组头与所有成员的连续组色连线；垂直栏组头直接以 `85%` 不透明度铺满高饱和组色配 `TEXT_PRIMARY`（`vertical_tab_strip.rs:614–655`），缺少折叠箭头图标与对比度保障；新建组（`workspace_shell.rs:5039–5052`）未自动弹出命名/配色气泡，且气泡色板通过 `tab_group_color_swatch_token`（`workspace_shell.rs:356–369`）映射到主题 token 而非 `TabGroupColor::rgba`，存在色板预览与真实组色偏差风险。

---

## 2. 主题一：Microsoft Edge 垂直标签栏（Vertical Tabs）规范 vs `unbound-ui` 现状差距

### 2.1 一手公开权威规范与交互细节

| 维度 | Microsoft Edge / Fluent 2 一手规范 | 权威来源 |
| :--- | :--- | :--- |
| **顶部工具区与图钉/折叠切换钮** | 左上角为 **Tab actions / Search tabs** 按钮（带下拉箭头/标签操作图标），提供「开启/关闭垂直标签页（`Ctrl+Shift+,`）」「搜索打开/最近关闭标签」「整理标签页」等入口；展开固定态下，顶部右侧为 **Collapse pane（折叠为图标条）** 按钮（通常呈现向左折叠箭头 `<\|`）；取消固定收起后，右上角切换钮隐藏，待鼠标悬停展开浮层时，在浮层右上角显示 **Pin pane（图钉）** 图标用于重新固定占宽。 | [Stay Organized with Vertical Tabs — Microsoft Edge](https://explore.microsoft.com/en-us/edge/features/vertical-tabs)；[Vertical tabs preview announcement — Microsoft Edge Insider (William Devereux)](https://techcommunity.microsoft.com/discussions/edgeinsiderannouncements/vertical-tabs-preview-now-available-in-the-canary-and-dev-channels/1823751)；[Microsoft Community Hub #2946803](https://techcommunity.microsoft.com/discussions/edgeinsiderdiscussions/vertical-tabs-enable-control-of-pincollapse-pane-please/2946803) |
| **固定标签区（Pinned Tabs）与分割视觉** | 固定标签位于垂直栏顶部独立专区（不随普通标签区滚走），右键选择「Pin tab」移入，跨会话保留且**隐藏 `×` 关闭按钮**防止误关；展开态排列为紧凑图标网格（每行 4–5 个图标块），折叠态自动收拢为单列图标；固定标签区下方以清晰的 **1px 水平分割线** 与普通标签列表区分。 | [Microsoft Edge Insider 官方公告 #1823751](https://techcommunity.microsoft.com/discussions/edgeinsiderannouncements/vertical-tabs-preview-now-available-in-the-canary-and-dev-channels/1823751)；[Stay Organized with Vertical Tabs — Microsoft Edge](https://explore.microsoft.com/en-us/edge/features/vertical-tabs)；仓库 `docs/adr/0072-vertical-tab-strip-color-groups-and-workspace-spaces.md:26,43` |
| **末标签下方分割线 + `+ New tab` 按钮与溢出表现** | 行高与普通标签行一致（约 `32–36dp`），采用透明底 + 左侧 `+` 矢量图标 + 右侧 `"New tab"` 文案，悬停时呈现浅色圆角底纹。<br>**双态定位规则**：<br>1. **未溢出时**：紧随最后一个普通 Tab（及上方水平分割线）下方自然排布；<br>2. **标签溢出可滚动时**：`+ New tab` 按钮**自动吸底固定在滚动视口底部**（带顶部分割线），无需滚到底部即可新建标签页。 | [Microsoft Community Hub — Edge Insider #4395114](https://techcommunity.microsoft.com/discussions/edgeinsiderdiscussions/vertical-tabs-mode-new-tab-button-should-be-fixed-position-at-the-top-of-the-tab/4395114)；[Microsoft Community Hub #2077410](https://techcommunity.microsoft.com/discussions/edgeinsiderdiscussions/pinned-vertical-tabs-button-at-top-and-reverse-tabs/2077410/replies/2372176) |
| **未固定（Unpinned / Collapsed）模式与悬停浮层展开** | 对齐 Windows Fluent `NavigationView.CompactPaneLength`（默认 **`48 DIP`**）与 `SplitView` 的 **`CompactOverlay`** 模式：<br>1. 收起态仅占 `48dp` 宽度，单列居中排布顶部操作图标、固定标签图标、分割线、普通标签图标与 `+` 新建图标；<br>2. 鼠标悬停在图标条上时，以**悬浮覆盖层（Overlay，不挤压右侧内容区）**展开至用户设定宽度（默认 `~240dp`，支持边缘拖宽），露出完整标题、悬停 `×` 关闭钮及右上角 `Pin` 按钮；<br>3. 指针离开浮层区域（且无上下文菜单/气泡弹窗/拖拽会话打开）后短暂延迟平滑收起，防止指针擦过左缘时抖动或误盖内容区。 | [NavigationView.CompactPaneLength — Microsoft Learn](https://learn.microsoft.com/zh-cn/uwp/api/windows.ui.xaml.controls.navigationview.compactpanelength?view=winrt-28000)；[SplitView (CompactOverlay) — Microsoft Learn](https://learn.microsoft.com/zh-tw/windows/apps/develop/ui/controls/split-view)；[Stay Organized with Vertical Tabs — Microsoft Edge](https://explore.microsoft.com/en-us/edge/features/vertical-tabs)；[Microsoft Edge Insider 讨论 #4495167](https://techcommunity.microsoft.com/discussions/edgeinsiderdiscussions/regression-vertical-tabs-no-longer-collapse-in-fullscreen-f11-after-latest-edge-/4495167) |
| **普通标签行视觉层级（为何 Edge 观感清爽）** | 未激活标签**无常驻实心边框/重卡片底色**（透明融入侧栏底面），仅在鼠标悬停时显示柔和浅色圆角底纹并浮现右侧 `×` 关闭钮；激活标签采用高辨识度微提亮表面（辅以柔和边框或左侧指示条）并常显 `×`；休眠/非活跃状态通过降不透明度区分。 | [Microsoft Edge Insider 官方公告 #1823751](https://techcommunity.microsoft.com/discussions/edgeinsiderannouncements/vertical-tabs-preview-now-available-in-the-canary-and-dev-channels/1823751)；[Stay Organized with Vertical Tabs — Microsoft Edge](https://explore.microsoft.com/en-us/edge/features/vertical-tabs) |

### 2.2 `unbound-ui` 现有实现逐项差距审计

对照 `docs/adr/0072-vertical-tab-strip-color-groups-and-workspace-spaces.md`、`crates/unbound-widgets/src/vertical_tab_strip.rs`、`crates/unbound-widgets/src/workspace_chrome.rs` 与 `crates/unbound-app/src/workspace_shell.rs`，当前垂直标签栏「看起来难看且交互不符合预期」的具体代码根因如下：

| 差距编号 | 模块与精确位置 | 现状实现 | 与 Edge 规范的具体差距（及视觉/体验恶化原因） |
| :--- | :--- | :--- | :--- |
| **V-1** | `vertical_tab_strip.rs:586–603` | `pin_toggle_button_rect` 仅绘制一个 `Token::CARD_BG` 圆角矩形，没有任何 `IconDrawCommand` 或文本字形，仅写入无障碍名 `"Unpin"`/`"Pin"`。 | **右上角图钉/折叠按钮是一个纯空白方块**，用户完全无法识别其功能，也无法区分当前是固定态（应显示向左折叠图标）还是未固定浮层态（应显示图钉 `Pin` 图标）。 |
| **V-2** | `vertical_tab_strip.rs:166–185, 547–584` & `workspace_shell.rs:2300–2308` | 展开态顶部左侧按钮占满剩余宽并硬编码文本 `"Workspaces"`；折叠态（`collapsed_mode == true`）直接跳过文本绘制，同样沦为**无图标空白方块**；点击实际触发 `toggle_tab_actions_flyout()`。 | 1. 折叠态顶部出现空白方块；<br>2. 文案 `"Workspaces"` 与实际打开的「Tab actions & Search」浮层语义不符；<br>3. 未按 Edge 习惯提供清晰图标按钮（标签操作/工作空间图标 + 折叠箭头/图钉图标）。 |
| **V-3** | `vertical_tab_strip.rs:227–256, 713–790` | 计算了 `pinned_grid_rect`（展开 4–5 列、折叠 1 列，底部留 `8dp`），但**未发射任何水平分割线图元**；且第 713–742 行先居中绘制 `icon_badge`，第 774–790 行在 `else if !item.title.is_empty()` 分支未判断 `item.icon_badge.is_none()`，直接在同一居中矩形叠加首字母。 | 1. 固定区与普通标签区缺少水平 1px 分割线（对比水平栏 `workspace_chrome.rs:1837–1842` 已绘制 `pinned_divider_rect`）；<br>2. 带图标的固定标签或折叠态标签会出现**图标与标题首字母重叠重影**。 |
| **V-4** | `vertical_tab_strip.rs:259–270, 411–420, 827–865` | `add_button_rect` 始终被放在 `bounds.max().y - VERTICAL_TAB_ROW_HEIGHT - 6.0`；绘制常驻 `Token::CARD_BG` 实心底；文本 `"+ New Tab"` 直接贴齐 `add_r.origin.x`（零左内边距），无矢量 `+` 图标，上方无分割线。 | 1. 仅开 1–3 个标签时，`+ New Tab` 孤零零焊死在窗口最底端，中间留出大片空白；<br>2. 缺少末标签与新建按钮之间的水平分割线；<br>3. `"+ New Tab"` 文本紧贴左边框，与普通标签文本（左偏 `10dp` 或 `28dp`）无法纵向对齐，观感粗糙。 |
| **V-5** | `vertical_tab_strip.rs:670–705, 801–823, 914` | 所有未激活标签行常驻 `Token::CARD_BG` 实心矩形；所有可关闭普通标签常驻显示 `×`；`emit_laid_out` 忽略 `_control: ControlState`，且控件不维护每行 hover 状态。 | 1. 满屏实心灰块堆叠，缺少 Fluent 呼吸感与主次层级；<br>2. 非悬停行常显 `×` 挤占标题宽度（`26dp`）并增加视觉杂乱度；<br>3. 鼠标滑过标签、按钮、组头均无任何高亮反馈，交互手感僵硬。 |
| **V-6** | `workspace_shell.rs:1861–1887` | 未固定态下，`PointerMove` 每次触发直接判定 `pos.x <= hit_w` 并瞬时切换 `self.vertical_hover_flyout = in_zone`，无展开/收起延迟，无动画，也未检查弹窗/菜单/拖拽状态。 | 1. 光标擦过左缘瞬间弹开/闪退，极易误触；<br>2. 在悬停浮层上右键打开上下文菜单或色彩组编辑气泡时，光标移到右侧菜单项上超过 `flyout_w` 会导致底层浮层立刻塌陷关闭。 |
| **V-7** | `workspace_shell.rs:2384–2401, 2451–2476` | `AppEvent::ScrollChanged` 仅处理两个 flyout 的滚动节点，未监听 `vertical_tab_scroll_area_node`；`AppEvent::Wheel` 在命中 `strip_rects` 后直接调用水平布局 `WorkspaceTabStripLayout::compute` 与 `apply_wheel_scroll`。 | 垂直标签栏标签溢出后，**滚轮滚动与 `ScrollableArea` 滚动回调均未正确驱动垂直 `scroll_y`**，导致溢出滚动失效或偏移计算错乱。 |

---

## 3. 主题二：Microsoft Edge 标签组（Tab Groups）视觉与交互规范 vs `unbound-ui` 现状差距

### 3.1 一手公开权威规范与交互细节

| 维度 | Microsoft Edge / Chromium / 现代浏览器一手规范 | 权威来源 |
| :--- | :--- | :--- |
| **内置色盘与语义色** | Edge 基于 Chromium `TabGroupColorId` 与标准 `browser.tabGroups.Color` 枚举，内置 **9 种语义色**：`grey`、`blue`、`red`、`yellow`、`green`、`pink`、`purple`、`cyan`、`orange`，自动根据浅色/深色主题切换高对比度色值，保证组标题与色条在双主题下均清晰可读。 | [browser.tabGroups API — Chrome for Developers](https://developer.chrome.com/docs/extensions/reference/api/tabGroups)；[Chromium `components/tab_groups/tab_group_info.cc`](https://chromium.googlesource.com/chromium/src/+/refs/tags/145.0.7632.112/components/tab_groups/tab_group_info.cc) |
| **水平标签栏色标表现** | 1. 组首为**彩色圆角胶囊标题**（有标题时显示彩色底 + 高对比度文字，无标题时显示彩色实心圆点）；<br>2. 展开时，一根**连续的组色连线**（`TabGroupUnderline`，线宽 `kStrokeThickness` 约 `2–3dp`）从组标题贯穿至最后一个成员标签，将全组视觉框定为一个整体（Edge 表现为顶部/底部连贯彩色细线，激活标签外轮廓同步染组色）。 | [Microsoft Q&A — Edge 标签组顶部彩色连线与圆点说明](https://learn.microsoft.com/en-us/answers/questions/2361072/why-is-there-a-thin-red-or-blue-line-running-horiz)；[Chromium `chrome/browser/ui/views/tabs/tab_style_views.cc`](https://chromium.googlesource.com/chromium/src/+/166ca3b2fffc3d6f72a987d81de82c88eece9454/chrome/browser/ui/views/tabs/tab_style_views.cc) |
| **垂直标签栏色标表现** | 1. 色彩组标题独立占一行，展示彩色胶囊/圆点徽标 + 组名 + 折叠/展开指示（及折叠态成员计数）；<br>2. 展开时，组内成员标签**向右缩进**，左侧绘制一条连续的**组色竖条（约 `2–3dp` 宽）**贯穿所有成员行，形成清晰的树状归属感。 | [Tab groups in Firefox — Mozilla Support](https://support.mozilla.org/en-US/kb/tab-groups)；[Group and Organize your Tabs — Microsoft Edge](https://explore.microsoft.com/en-us/edge/features/tab-groups)；仓库 `docs/adr/0072-vertical-tab-strip-color-groups-and-workspace-spaces.md:32–34` |
| **慢拖自动成组（Drag-to-Group）触发机制** | 1. **热区划分**：沿标签栏主轴（水平为 X、垂直为 Y），每个非固定目标标签划分为**两侧边缘重排区（各约 20%–25%）**与**中心重叠成组热区（约 50%–60%）**；<br>2. **停留防误触（Dwell Timer）**：快速拖过目标标签或在边缘区移动时，只触发普通重排并显示插入线；仅当指针慢速进入中心重叠区并**持续停留约 350–500ms**，才切换为「成组预览态」，避免日常重排误成组（Microsoft 社区曾专门反馈早期无停留保护会导致误成组）；<br>3. **视觉预览反馈**：进入成组态后隐藏插入线，改为在目标标签外围渲染**彩色轮廓高亮 / 色环包裹预览**；松手后若目标无组则自动新建色彩组（并弹出命名/选色气泡），若目标已在组内则直接加入该组；<br>4. **入组与出组边界**：拖入已有组连续块内部（相邻成员之间或组头与首成员之间）自动吸附入组；拖出组首之前或组尾之后越过组边界即自动脱离该组；固定标签严禁参与成组。 | [Tab groups in Firefox — Mozilla Support ("Drag the tab onto another tab, wait until you see a highlighted area and then release")](https://support.mozilla.org/en-US/kb/tab-groups)；[Microsoft Q&A #2361072（Edge 拖一个标签到另一个标签上自动成组及防误触痛点）](https://learn.microsoft.com/en-us/answers/questions/2361072/why-is-there-a-thin-red-or-blue-line-running-horiz)；[Vivaldi Tab Stacking 拖拽悬停交互](https://vivaldi.com/blog/tab-management-tricks-vivaldi/) |
| **展开/折叠与激活态指示** | 单击组标题胶囊/行切换折叠或展开；允许直接折叠包含当前激活标签的组而不强行切走当前页，折叠后组标题保留明显激活强调态（高亮描边/底条）与成员数量提示；再次单击展开并恢复所有成员标签显示。 | [Group and Organize your Tabs — Microsoft Edge](https://explore.microsoft.com/en-us/edge/features/tab-groups)；仓库 `docs/adr/0072-vertical-tab-strip-color-groups-and-workspace-spaces.md:33` |
| **右键菜单与内联改名/改色气泡** | 右键组标题（或新建组后自动弹出）展示轻量编辑气泡（对应 Chromium `TabGroupEditorBubbleView`）：顶部为自动聚焦的**组名输入框**（支持 IME、实时提交或 Enter 确认、Esc 取消），紧接下方为 **8–9 色圆形色板**（点击即刻变色预览），下方为组快捷操作（组内新建标签页、取消分组、关闭组、移至新窗口等）。 | [Group and Organize your Tabs — Microsoft Edge](https://explore.microsoft.com/en-us/edge/features/tab-groups)；[Chromium `chrome/browser/ui/views/tabs/tab_group_editor_bubble_view.cc`](https://chromium.googlesource.com/chromium/src/+/5ba24c793ffc9dd40451719f7039e54ce0516ae4/chrome/browser/ui/BUILD.gn) |

### 3.2 `unbound-ui` 分层落地状态与缺失清单

对照 `crates/unbound-workspace/src/tree.rs`、`workspace.rs`、`live_tab_drag.rs`、`crates/unbound-widgets/src/tabs.rs`、`workspace_chrome.rs`、`vertical_tab_strip.rs`、`crates/unbound-app/src/workspace_shell.rs`、`workspace_drag.rs`、`shell_context_menu.rs` 的逐行审计结果如下：

#### A. 已完整落地（数据模型层 `unbound-workspace`）
- **9 色语义色盘与双主题适配**：`crates/unbound-workspace/src/tree.rs:86–151` 已定义 `TabGroupColor`（Blue/Teal/Green/Yellow/Orange/Red/Purple/Pink/Gray + `Custom([u8; 4])`）与 `rgba(dark_mode)`。
- **组数据结构与核心不变量**：`tree.rs:154–260` 定义 `TabColorGroup`、`TabSlot::color_group_id`、`TabGroupNode::color_groups`；`tree.rs:337–381` 已落地固定标签排除色彩组（`partition_pinned_slots`）与同组连续块紧缩（`compact_color_group_blocks`）。
- **全套增删改查与重排 API**：`crates/unbound-workspace/src/workspace.rs:436–660` 已实现 `create_color_group`、`rename_color_group`、`recolor_color_group`、`toggle_color_group_collapsed`、`set_color_group_collapsed`、`add_slot_to_color_group`、`remove_slot_from_color_group`、`ungroup_color_group`、`close_color_group`；`workspace.rs:722–830` 已实现拖拽随组入/出（`reorder_tab_with_color_group_follow`）与整组重排（`reorder_color_group`）；`workspace.rs:1148–1240` 已实现跨窗整组迁移（`detach/attach_color_group_for_transfer`）。
- **底层 Live 拖拽引擎部分就绪**：`crates/unbound-workspace/src/live_tab_drag.rs:771–807` 已实现按 `is_vertical` 分流计算插入索引，并调用 `reorder_color_group` 与 `reorder_tab_with_color_group_follow`。

#### B. 部分落地但存在视觉缺口（控件层 `unbound-widgets`）
| 差距编号 | 文件与行号 | 现状 | 具体缺口 |
| :--- | :--- | :--- | :--- |
| **G-V1** | `crates/unbound-widgets/src/tabs.rs:217–238` | 独立通用控件 `TabItem` / `TabsDesc` 不含色彩组字段，仅 `workspace_chrome.rs` 的 `WorkspaceTabStripWidget` 支持色彩组。 | 若宿主直接使用 `TabsDesc` 而非 `WorkspaceWindowShell`，无法渲染色彩组（架构上明确归属工作区壳层即可，但需文档确认边界）。 |
| **G-V2** | `crates/unbound-widgets/src/workspace_chrome.rs:1452–1624` | 水平栏已渲染彩色胶囊头（圆点 + 标题 + 折叠计数 + 折叠激活 2px 底条）以及单张成员标签顶部左右各缩进 `4dp` 的 `2px` 组色短条。 | **缺少贯穿整个色彩组的连续顶/底连线**：胶囊头与首成员之间、相邻成员之间均有 `8dp+` 断口，未形成 Edge/Chrome 式的整体分组连线视觉；激活组内标签也未将边框/轮廓染成组色。 |
| **G-V3** | `crates/unbound-widgets/src/vertical_tab_strip.rs:341–393, 606–667` | 垂直栏已渲染组头、成员 `8dp` 缩进与左侧 `3dp` 竖色条；折叠态含激活标签时在组头叠加 `Token::ACCENT` 外框。 | 1. 组头直接以 `opacity * 0.85` 铺满高饱和 `header.rgba` 并绘制 `Token::TEXT_PRIMARY`，浅/深主题下与亮色（如深色模式 Yellow `#FCE100`）易出现**文字对比度严重不足**；<br>2. 组头缺少折叠/展开 chevron 图标与独立圆点/胶囊视觉层次；<br>3. 折叠窄条（`48dp`）模式下，组头跳过文字后只剩一条无标识实心色块，缺少紧凑圆点或成员数徽标。 |

#### C. 缺失或未接通（交互编排层 `unbound-app`）
| 差距编号 | 文件与行号 | 现状 | 具体缺口（高优先级） |
| :--- | :--- | :--- | :--- |
| **G-I1** | `crates/unbound-app/src/workspace_drag.rs` & `workspace_shell.rs` | 全仓无慢拖成组状态机。 | **慢拖自动成组（Drag-to-Group）完全缺失**：未实现目标标签的「边缘重排区（~25%）vs 中心重叠成组区（~50%）」划分、无 `350–500ms` 悬停停留计时器（dwell timer）、无成组轮廓高亮预览与松手自动建组/并组。 |
| **G-I2** | `crates/unbound-app/src/workspace_shell.rs:4711–4718` | `WorkspaceDragCommit::SameGroupReorder` 调用 `self.workspace.reorder_tab(group_id, slot_id, insert_index)`。 | **拖拽入/出已有色彩组未接通**：未调用 `workspace.rs:722` 已实现的 `reorder_tab_with_color_group_follow`，导致把普通标签拖进或拖出已有色彩组时不会自动更新 `color_group_id`。 |
| **G-I3** | `crates/unbound-app/src/workspace_drag.rs:1410–1422, 2952–2969` & `workspace_shell.rs:607, 3080` | `workspace_drag.rs` 硬编码按 `vertical_deviation = (cursor.y - press_cursor.y).abs()` 判定离窗撕裂，按 `cursor.x < card.rect.center().x` 计算重排索引；`workspace_shell.rs` 中 `vertical_insert_indicator_y` 始终为 `None`。 | **垂直标签栏拖拽主轴未镜像**：垂直栏内上下拖动超过 `36dp` 即被误判为撕裂拆窗，无法按 Y 轴完成垂直重排，也从未驱动 `VerticalTabStripWidget::insert_indicator_y` 显示 `2px` 水平插入线。 |
| **G-I4** | `crates/unbound-app/src/workspace_drag.rs:2080` & `workspace_shell.rs:2041–2051` | `workspace_drag.rs` 已定义 `begin_live_color_group_drag`，但 `workspace_shell.rs` 的 `PointerDown` 仅检测 `resolve_tab_card_node`，未检测 `resolve_color_group_header_node`。 | **整组标题头拖拽未接通**：色彩组标题头目前仅支持左键单击折叠/展开与右键菜单，无法拖动组头实现整组重排、整组拆窗或整组 Dock。 |
| **G-I5** | `crates/unbound-app/src/workspace_shell.rs:356–369, 3606–3678, 5039–5052` | 右键组头菜单（`shell_context_menu.rs:767`）已接通 `OpenColorGroupEditor`，打开包含 `InlineEditableText`（支持键盘与 `TextInput`，见 `2684–2715, 2849–2858`）+ 9 个 `ColorSwatch` + `Done` 的气泡，且点外部自动提交（`2890–2905`）。 | 1. **新建组未自动弹出编辑气泡**：右键「添加到新色彩组」（`5039–5052`）仅静默命名为 `"Group N"`，未像 Edge/Chrome 那样立即弹出命名与选色气泡；<br>2. **色板颜色来源不一致**：气泡色板通过 `tab_group_color_swatch_token`（`356–369`）映射到主题 token（`ACCENT_SWATCH_*` / `WARNING`），未直接使用 `TabGroupColor::rgba(dark_mode)`，可能导致色板预览与标签栏实际组色脱节；<br>3. 气泡内未集成快捷组操作（组内新建/取消分组/关闭组），需再次右键。 |

---

## 4. 后续迭代建议优先级（供主代理排期参考）

1. **P0 — 修复垂直标签栏基础视觉与交互可用性**（对应 V-1 ~ V-7）：
   - 为顶部操作按钮与右上角折叠/图钉切换钮补齐 Fluent 矢量图标（展开态 `<|` 折叠图标、未固定浮层态 `Pin` 图标、折叠态顶部图标），修正按钮文案与实际浮层语义一致；
   - 去除未激活标签与 `+ New Tab` 的常驻 `CARD_BG` 实心底，接入逐行 Hover 高亮与「仅悬停/激活态显示 `×`」；
   - 修复固定/折叠态 `icon_badge` 与首字母重影，补齐固定区下方 `1px` 水平分割线；
   - 将 `+ New Tab` 改为「未溢出时紧跟末标签（带上方分割线与左对齐内边距）、溢出时自动吸底」，并接通 `AppEvent::Wheel` / `ScrollChanged` 到 `VerticalTabStripLayout` 垂直滚动；
   - 为未固定悬停浮层增加进入/离开防抖延迟（如入 `120–150ms`、出 `250–350ms`），并在右键菜单/编辑气泡/拖拽激活期间锁定浮层不收起。
2. **P1 — 补齐垂直轴拖拽镜像与标签组交互闭环**（对应 G-I1 ~ G-I5）：
   - 在 `workspace_drag.rs` 中根据 `is_vertical` 镜像主轴与撕裂轴（垂直栏内以水平偏离 `|dx| >= 36dp` 触发拆窗、纵向 `cursor.y` 计算重排索引并驱动 `vertical_insert_indicator_y`）；
   - 将 `workspace_shell.rs:4717` 切换为调用 `reorder_tab_with_color_group_follow`，并在 `PointerDown` 中接通组头拖拽（`begin_live_color_group_drag`）；
   - 实现慢拖自动成组状态机：中心 `50%` 重叠热区 + `~400ms` dwell timer + 目标标签彩色外框预览 + 松手自动建组并弹出 `ColorGroupEditorState` 气泡；
   - 同步补齐水平栏连续组色连线、垂直栏组头对比度与折叠箭头图标，以及编辑气泡色板与 `TabGroupColor::rgba` 的 1:1 对齐。

---

## 5. 一手来源索引

- Microsoft Edge 官方功能页 — 垂直标签页：[Stay Organized with Vertical Tabs](https://explore.microsoft.com/en-us/edge/features/vertical-tabs)
- Microsoft Edge 官方功能页 — 标签组：[Group and Organize your Tabs](https://explore.microsoft.com/en-us/edge/features/tab-groups)
- Microsoft Edge Insider 官方公告（William Devereux, Microsoft）：[Vertical tabs preview now available in the Canary and Dev channels](https://techcommunity.microsoft.com/discussions/edgeinsiderannouncements/vertical-tabs-preview-now-available-in-the-canary-and-dev-channels/1823751)
- Microsoft Windows Experience Blog：[Amp up your performance with Startup boost and find information blazingly fast with Microsoft Edge and Bing](https://blogs.windows.com/windowsexperience/2021/03/04/amp-up-your-performance-with-startup-boost-and-find-information-blazingly-fast-with-microsoft-edge-and-bing/)
- Microsoft Edge Insider 社区讨论（New Tab 按钮随末标签/溢出吸底行为）：[Vertical tabs mode new tab button should be fixed position at the top of the tab strip](https://techcommunity.microsoft.com/discussions/edgeinsiderdiscussions/vertical-tabs-mode-new-tab-button-should-be-fixed-position-at-the-top-of-the-tab/4395114)
- Microsoft Edge Insider 社区讨论（Pin/Collapse 按钮行为）：[Vertical Tabs! Enable control of pin/collapse pane](https://techcommunity.microsoft.com/discussions/edgeinsiderdiscussions/vertical-tabs-enable-control-of-pincollapse-pane-please/2946803)
- Microsoft Learn — WinUI `NavigationView.CompactPaneLength`（48 DIP）：[NavigationView.CompactPaneLength](https://learn.microsoft.com/zh-cn/uwp/api/windows.ui.xaml.controls.navigationview.compactpanelength?view=winrt-28000)
- Microsoft Learn — WinUI `SplitView`（CompactOverlay 48px + 悬浮覆盖展开）：[SplitView control](https://learn.microsoft.com/zh-tw/windows/apps/develop/ui/controls/split-view)
- Microsoft Q&A — Edge 标签组视觉与拖拽成组：[Why is there a thin red or blue line running horizontally across the top of some tabs in Edge?](https://learn.microsoft.com/en-us/answers/questions/2361072/why-is-there-a-thin-red-or-blue-line-running-horiz)
- Chrome for Developers — `browser.tabGroups` API（9 色规范）：[browser.tabGroups API Reference](https://developer.chrome.com/docs/extensions/reference/api/tabGroups)
- Chromium 源码 — 9 色映射与标签组描边/编辑气泡：[components/tab_groups/tab_group_info.cc](https://chromium.googlesource.com/chromium/src/+/refs/tags/145.0.7632.112/components/tab_groups/tab_group_info.cc)、[chrome/browser/ui/views/tabs/tab_style_views.cc](https://chromium.googlesource.com/chromium/src/+/166ca3b2fffc3d6f72a987d81de82c88eece9454/chrome/browser/ui/views/tabs/tab_style_views.cc)、[chrome/browser/ui/BUILD.gn](https://chromium.googlesource.com/chromium/src/+/5ba24c793ffc9dd40451719f7039e54ce0516ae4/chrome/browser/ui/BUILD.gn)
- Mozilla Support — 慢拖成组与垂直/水平组色线参考：[Tab groups in Firefox](https://support.mozilla.org/en-US/kb/tab-groups)
- Vivaldi 官方博客 — 拖拽悬停成组参考：[10 Tab Management Tricks in Vivaldi browser](https://vivaldi.com/blog/tab-management-tricks-vivaldi/)
- 仓库内审阅源码与设计文档：
  - `docs/adr/0072-vertical-tab-strip-color-groups-and-workspace-spaces.md`
  - `crates/unbound-widgets/src/vertical_tab_strip.rs`
  - `crates/unbound-widgets/src/workspace_chrome.rs`
  - `crates/unbound-widgets/src/tabs.rs`
  - `crates/unbound-workspace/src/tree.rs`
  - `crates/unbound-workspace/src/workspace.rs`
  - `crates/unbound-workspace/src/live_tab_drag.rs`
  - `crates/unbound-app/src/workspace_shell.rs`
  - `crates/unbound-app/src/workspace_drag.rs`
  - `crates/unbound-app/src/shell_context_menu.rs`
