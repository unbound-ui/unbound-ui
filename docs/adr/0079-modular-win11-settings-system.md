# ADR-0079: 框架级模块化 Win11 风格设置系统、三态系统主题跟随与背景个性化

- **状态**：已采纳（2026-12-07）
- **关联议题**：#846（六顶思考帽评审）、#847（寻路地图）、#848（主 Spec）

> **后续演进（ADR-0123）**：独立 `BuiltinSettingsModule::Motion` 已退休并收口至 `BuiltinSettingsModule::Appearance` 内的「动画（Animations）」`SettingsExpander` 折叠块，内置模块总数为 7 个；详见 `docs/adr/0123-categorized-motion-policy-and-appearance-animations.md`。
>
> **后续修订（ADR-0142）**：Phase 1 右侧 `28px` 双基线条款已由 `docs/adr/0142-settings-trailing-alignment-and-control-sizing-policy.md` 修订演进——进入 `SettingsPage` / `SettingsSection` / `SettingsCardGroup` 作用域的 Standard 密度设置卡片统一对齐 `45.0px` 右基线，独立卡片保留 `17.0px`，并确立设置右侧槽位语义标准宽与全框架通用控件族尺寸契约。

- **关联文档**：`ADR-0034`（4 KiB 主题 LUT 过渡）、`ADR-0037`（两级动效令牌）、`ADR-0062`（UI 状态持久化与零磁盘 I/O 红线）、`ADR-0069`（应用内亚克力材质）、`ADR-0078`（统一图标系统）

## 背景

外部桌面应用此前需要各自从零拼装设置页面、主题切换、强调色色板、后景材质、多语言与设置搜索，导致：
1. 各应用的设置页面视觉间距、卡片层级与搜索体验难以统一对齐 Windows 11 Fluent 2 规范；
2. 标题栏主题按钮仅支持浅/深二态切换，切换到“跟随系统”后难以保持同步，且缺少 Windows `EnableTransparency` 与壁纸/强调色实时变更事件；
3. 缺少统一的自定义背景个性化模型（图片 / 纯色 / 幻灯片 / 跟随桌面）及与云母/亚克力后景和明暗可读性遮罩的协同层；
4. 不同应用采用 `unbound-app`（声明式 `ViewBuilder`）或 `unbound-ui`（高层门面 `UnboundApp` + `UiCanvas`）两套接入层级，需要共享同一套核心设置引擎。

## 决策

建立五层协同的框架级模块化设置系统：

1. **偏好模型下沉至 `unbound-theme`（`settings_model`）**
   - 统一 `ThemePreference`（`System` / `Light` / `Dark` / `HighContrast`），提供三态循环 `cycle_three_state()`（浅色 → 深色 → 跟随系统）与四态循环 `cycle_four_state()`（浅色 → 深色 → 跟随系统 → 高对比度 → 浅色，关联 #1703 / #1725）。
   - 定义 Win11 48 色强调色板（`WIN11_ACCENT_PALETTE`）与 24 色纯色背景板（`WIN11_SOLID_BACKGROUND_PALETTE`）。
   - 定义 `BackgroundSettings`（`BackgroundMode::{FollowDesktop, Picture, SolidColor, Slideshow}`、`BackgroundFit::{Fill, Fit, Stretch, Tile, Center, Span}`、最近使用图像历史、不透明度与 `scrim_strength`）及明暗可读性薄纱计算函数 `compute_readability_scrim`。
   - 定义 `FontSettings`、`MotionSettings` / `ReducedMotionMode`，并将 `ZoomLayers` 应用缩放上限扩展至 `5.0`（`25%..=500%`）。

2. **跨平台实时系统监听补齐（`unbound-platform`）**
   - 新增 `system_prefers_transparency() -> Option<bool>`（Windows 读取 `EnableTransparency` 注册表值）。
   - 扩展 `PlatformEvent` 增加 `SystemAccentChanged`、`TransparencyChanged`、`WallpaperChanged`，在 Windows `WM_SETTINGCHANGE` / `SPI_SETDESKWALLPAPER` 与 Linux `xdg-desktop-portal` 信号变更时去重推送。

3. **Win11 专属设置控件（`unbound-widgets`）**
   - 新增 `SettingsPreviewCardDesc`（微型桌面与窗口实时预览卡，复用 `compute_readability_scrim`，无循环贴点）与 `ThemeModeToggleDesc`（标题栏/工具栏通用明暗切换按钮，默认三态循环，支持经 `.with_include_high_contrast(true)` 开启含高对比度的四态循环）。

4. **模块化核心引擎与声明式视图（`unbound-app::settings_system`）**
   - **纯数据 + 零磁盘 I/O（遵守 ADR-0062）**：`SettingsState` 完整支持 `Serialize`/`Deserialize`/`Default`，所有滚动容器显式声明 `ScrollPersistence::Persist(PersistKey)`；变更通过强类型 `SettingsEvent` 派发给宿主持久化或走业务命令表，浏览文件/相册仅发射请求事件由宿主异步唤起系统对话框。
   - **默认全量装配 + 自由裁剪与扩展**：`SettingsRegistry::with_default_modules()` 默认包含 `Appearance`、`Background`、`Display`、`Language`、`Motion` 五大模块并开启全局搜索；下游可经 `without_module` 裁剪任意内置模块，经 `register_module` / `insert_module_at` / `reorder_modules` 挂载自定义业务模块，经 `register_extra_items` 与行插槽回调向内置模块注入业务设置行。
   - **开放多语言模块**：`Language` 模块接收开放 `Vec<LocaleOption>`（默认含 `en-US` 与 `zh-CN`），支持任意多语种扩展。
   - **内置双语全局搜索**：`SettingsSearchIndex` 跨内置与自定义模块执行中英双语关键词检索与打分排序，点击直达对应模块或子页。

5. **高层门面与开箱即用持久化（`unbound-ui::settings`）**
   - 完整重导出核心设置类型，为 `UnboundApp` + `UiCanvas` / `NavigationShell` 应用提供开箱即用的 `SettingsCanvasView` 与可选的 `JsonSettingsStore` / 文件持久化适配器（仅在门面层按需启用，不破坏核心层零磁盘 I/O 红线）。

## 后果

- **正面**：所有基于 `unbound-app` 或 `unbound-ui` 的桌面应用共享同一套 Win11 视觉规范、三态系统主题跟随、背景/后景协同与全局搜索能力，消除重复样板代码。
- **权衡**：下游应用只需将自身专属业务设置注册为自定义模块或行插槽，并消费 `SettingsEvent` 写入各自配置文件即可，无需再维护庞大的内置外观设置 UI。

## Phase 1 实测间距契约与语义化设置容器族（2026-12-10 补充，关联 #1042 / #1052）

基于 Windows 11 24H2 设置壳层（Build `26100.33828`，`96 DPI / 100%`）逐像素实测，将以下几何契约固化至 `unbound-theme::typography::geometry` 并通过高层语义容器族封闭管理：

1. **实测几何常量契约（`unbound-theme`）**
   - 同节相邻独立卡片外框间距 `SETTINGS_CARD_STACK_GAP = 3.0`（叠上下各 `1px` 描边形成 `5.0px` 视觉缝隙 `SETTINGS_CARD_VISUAL_GAP`）；
   - 跨节纵向间距 `SETTINGS_SECTION_GAP = 32.0`，分节标题到首卡 `SETTINGS_SECTION_HEADER_GAP = 8.0`；
   - 标准卡片最小高 `SETTINGS_CARD_MIN_HEIGHT = 69.0`（含开关行 `SETTINGS_CARD_TOGGLE_MIN_HEIGHT = 70.0`），统一圆角 `CARD_RADIUS = 4.0`；
   - 显式图标槽位左缩进：带前置图标（`dx = 17.0` + `24×20px` 槽位 + `18.0px` 间隙）统一 `SETTINGS_ROW_TEXT_INSET = 59.0`；显式无图标行 `SETTINGS_ICONLESS_TEXT_INSET = 17.0`（废止旧版恒定 `56px` 空白占位）；
   - 折叠展开体几何：头卡 `SETTINGS_EXPANDER_HEADER_HEIGHT = 68.0` + 全宽 `1px` 水平分隔线（`SETTINGS_EXPANDER_DIVIDER_THICKNESS = 1.0`）+ 标准子行 `SETTINGS_EXPANDER_ITEM_HEIGHT = 50.0`（子行统一 `59.0px` 左缩进）；
   - 右侧双基线对齐（`#2264` 恢复）：普通 `SettingsCard` 与 `SettingsListItemCard`（Standard 密度，宽屏 `>= 440px`）统一保持 `SETTINGS_TRAILING_INSET = 17.0`（不再受外层设置容器或同页折叠卡影响）；带尾随 `32×32px` 箭头的 `SettingsExpander` 头部、`drill_in_card` 与展开子行（`in_expander`）保持左移 `SETTINGS_TRAILING_CHEVRON_OFFSET = 28.0` 至 `SETTINGS_TRAILING_EXPANDER_INSET = 45.0`（与箭头热区保持 `4.0px` 安全间隙，无垂直分割线；`Compact` 与 `< 440px` 窄屏回流保持 `16.0`）。

2. **语义化自动排布容器族与显式图标策略（`unbound-widgets` / `unbound-app` / `unbound-ui`）**
   - **`SettingsPage` / `SettingsSection` / `SettingsCardGroup`**（及 `ViewBuilder::settings_page` / `settings_section` / `settings_card_group`）：由框架内部全权托管 `1000px` 限宽、`32px` 跨节间距、`8px` 节头间距与 `3px` 卡片间距，下游页面无需手写任何像素 gap；
   - **增强 `SettingsExpander`（`SettingsExpanderBody`）**：支持在展开体内挂载任意声明式子控件行（开关、下拉框、滑块、按钮、属性行与自定义行），由外层单一容器统一承载 `1px` 外描边与 `[4,4,4,4]` 圆角裁剪（详见 Phase 3 单外框 `1px` 接缝契约），自动插入全宽 `1px` 分隔线、对齐 `59px / 45px` 左右基线并驱动 180ms 展开动画，彻底消除下游手拼“展开”按钮的需求；
   - **显式图标槽位策略枚举（`SettingsIconSlot` / `SettingsCardIconPolicy`）**：提供 `Standard(WidgetIcon)`、`StatusBadge { base, badge_color }` 与 `ExplicitlyIconless` 三态策略，对齐 Win11 设置四层图标边界。

## Phase 2 侧边栏 L1 彩色分类图标与正文边界红线（2026-12-11 补充，关联 #1151 / #1156 / #1157）

对接 ADR-0078 Phase 2 多色图标体系，正式固化 Win11 设置系统侧边栏与正文的四层图标分级规范：

1. **设置侧边栏 L1 彩色分类图标默认启用**：
   - `SettingsModuleDescriptor.icon` 由单一 `FluentIcon` 升级为统一 `WidgetIcon` 槽位（兼容 `FluentIcon`、`FluentColorIcon`、`DuotonePreset` 与自定义 `IconSource` 的 `Into<WidgetIcon>` 零破坏转换）。
   - `SettingsRegistry::with_default_modules()` 全部 7 大内置模块（`Appearance`、`Background`、`Display`、`Language`、`Motion`、`Network`、`Updates`）默认装配对应 `FluentColorIcon` 彩色分类图标（`Appearance` / `Background` / `Display` / `Language` / `Motion` / `Network` / `Updates`），下游自定义模块（如 Showcase 的 `showcase_custom`）亦推荐传入 `FluentColorIcon` 以保持 L1 侧边栏视觉统一。
   - 高对比度主题下，宿主经 `IconEmitContext::with_high_contrast(true)` 自动将侧边栏 L1 彩色图标无损回退为单色 `FluentIcon` 字形。
2. **正文卡片严守 L3 / L2 / L4 红线（禁止 L1 全彩污染）**：
   - 设置正文区域（`SettingsCard`、`SettingsExpander` 及其子行）严格遵守 **L3 单色线性（`FluentIcon`）**、**L2 双色语义状态徽章（`SettingsIconSlot::StatusBadge` / `DuotonePreset`）** 与 **L4 显式无图标（`ExplicitlyIconless`）** 三态边界；
   - **严禁**在设置正文卡片、折叠子行或行内开关中使用 L1 全彩渐变图标（`FluentColorIcon`），防止正文视觉噪点喧宾夺主。

## Phase 3 外观 4 卡片主题预览选择器、侧栏对称边距与卡片分隔线契约（2026-12-12 补充，2026-12-13 修订，关联 #1196 / #1199 / #1200 / #1201 / #1408 / #1411）

为进一步对齐 Windows 11 设置「个性化 > 主题」交互直观性、侧栏光学呼吸感、折叠展开体接缝精度与卡片分隔线锐利度，补充并修订以下契约：

1. **外观模块 4 卡片单选主题预览选择器（`unbound-widgets` + `unbound-settings`）**：
   - `SettingsPreviewCardDesc` 新增 `PreviewThemeMode::Single(ThemeKind) | TriSplit`；在 `TriSplit` 模式下仅绘制 1 遍共享底层背景（壁纸 / 纯色 / 幻灯片 / 视频与预模糊底板），通过 `WidgetOutput::clips` 输出 3 个水平三等分 `GpuClipNode` 分别裁剪绘制 **左黑（`Dark`）/ 中白（`Light`）/ 右高对比（`HighContrast`）** 微型窗口与任务栏，并叠加两条 `1px` 柔和垂直分割线，零新增着色器与离屏纹理。
   - `Appearance` 模块移除顶部单张预览卡与「应用主题」下拉行，改为 **4 张横向单选主题预览卡片**（严格顺序：`Dark` / `Light` / `HighContrast` / `System`，窄屏自动折行），每张卡复用当前真实背景/薄纱/视频参数并在底部配标准单选圆点与标签；点击直接发射 `SettingsEvent::ThemeChanged`。
   - `Background` 模块与吸顶预览区保留单张实时预览卡；搜索词条 `"appearance.theme"` 的高亮作用于 4 卡片选择器整组容器，同时保留 `SETTINGS_SELECT_THEME_KEY` 解码分支以保障历史单测与下游兼容。
2. **设置侧栏 `12.0px` 对称内边距、头部齐平与 `20px` / `40px` 规格（`unbound-theme` + `unbound-app` + `unbound-settings` + `unbound-ui`）**：
   - 保持通用 `NAV_ICON_SIZE = 16.0` 不变（严守 WinUI 3 `NavigationView` 16px 单色图标 Parity 基准）；设置专属 `SETTINGS_NAV_ICON_SIZE = 20.0` 仅应用于 `win11_nav_sidebar_item` 与 `SettingsCanvasView` 设置侧栏。
   - 在 `unbound-theme::typography::geometry` 新增单一真相源常量 `SETTINGS_SIDEBAR_PADDING_X = 12.0`，全部三处设置侧栏入口（`unbound-app`、`unbound-settings`、`unbound-ui`）统一消费该常量，保持左右对称 **`12.0px`** 内边距、`36px` 项高 + `4px` 项间距（总节距 **`40px`**），严禁在各视图硬编码魔数。
   - 侧栏顶部标题与搜索框额外水平内缩归零（`0.0`），与导航选中胶囊左缘在 `12.0px` 处严格垂直齐平。
3. **折叠展开体单外框 `1px` 接缝与设置卡片统一硬边分隔线契约（`unbound-theme` + `unbound-gpu` + `unbound-widgets` + `unbound-app`）**：
   - **折叠展开体单外框 `1px` 接缝**：`SettingsExpander`（覆盖 `Standard` 与 `Compact` 密度）与对应控件层收口为外层单一容器承载唯一 `1px CARD_BORDER`、`[4, 4, 4, 4]` 圆角、`NodeFlags::CLIP` 裁剪与 `gap(0.0)`；内部 `header`（`CARD_BG`）与 `body`（`EXPANDER_CONTENT_BG`）移除各自重复四边 `1px` 外描边，仅在头体交界处插入唯一一条与子行同源的 `1px` 全宽分隔线，消除头体双描边叠加间隙导致的 `3px` 暗带；严格维持 `68px` 头卡 + `1px` 头体分隔线 + `50px` 子行实测契约，并保留头卡悬停 `0×0px` 物理尺寸稳定与 `CARD_BORDER_HOVER` 点亮语义。
   - **设置卡片专属分隔线令牌（`Token::SETTINGS_CARD_DIVIDER`）**：在 `unbound-theme` 新增独立语义令牌 `Token::SETTINGS_CARD_DIVIDER` 并注册至全局令牌表与名称映射，不修改既有通用 `Token::CARD_BORDER` 与 `Token::DIVIDER` 色值；双主题校准为 Dark（含不透明与 Mica 透明档位）合成命中 `#1D1D1D`、Light 命中 `#E5E5E5`、HighContrast 保持高对比可见。
   - **多行设置卡片与展开体统一硬边分隔线（`PrimType::Line` + `PrimFlags::NO_AA`）**：废除 `SettingsCard` 行分隔线发射中的展开体内外分叉，普通多行设置卡片与折叠展开体一律通过 `Token::SETTINGS_CARD_DIVIDER` + `PrimType::Line` + `PrimFlags::NO_AA` 发射 `1px` 全宽分隔线；通用非卡片分割线 `DividerDesc::rule()` 继续消费 `Token::DIVIDER`。
   - **GPU 物理像素硬边 opt-in 门控**：`unbound-gpu` 仅对图元类型为 `PRIM_LINE` 且携带 `FLAG_NO_AA` 的轴对齐线段在顶点着色器执行物理像素整数对齐并保证物理像素高度 `>= 1.0`（覆盖 `100% / 125% / 150% / 200%` 缩放及滚动/展开动画态），片元着色器走 `step(sd, 0.0)` 二值硬边绘制；严禁修改不带 `FLAG_NO_AA` 的图元或全局 `PRIM_ROUNDED_RECT` 的描边与覆盖率公式。

## Phase 4 折叠卡展开态仅头部高亮、双行全宽设置卡与无头布局不变量门禁（2026-12-14 补充，关联 #1567 / #1569）

针对设置页长路径输入、展开态折叠卡整框误亮与行容器窄屏越界回归，补充以下框架契约：

1. **`SettingsExpander` 展开态仅高亮折叠头与头底分隔线（Win11 Build `26100` 实机真值对齐）**：
   - 折叠态（`!show_body`）继续沿用外层单外框 `Token::CARD_BORDER → Token::CARD_BORDER_HOVER` 切换；
   - 展开态（`show_body`）外层单外框锁定静息 `Token::CARD_BORDER`，悬停或按下反馈严格限定于折叠头背景（`HOVER` / `PRESSED`）以及悬停态下的折叠头底部分隔线（`DividerDesc::settings_card_rule().with_rule_token(Token::CARD_BORDER_HOVER_BOTTOM)`，Light `#E5E5E5 → #CCCCCC`）；展开体背景、内部行分隔线与左/右/底外框保持零像素变化，离开后无残留完整恢复静息态，并维持 `0 × 0 px` 零尺寸抖动与零双边框暗带。
2. **一等公民双行全宽设置卡 API（`SettingsCardGroup` / `SettingsSection`）**：
   - 新增 `full_width_card`、`full_width_card_highlighted`、`full_width_card_with_action` 与 `full_width_card_with_action_highlighted`（以及 `SettingsCard::full_width_row_with_icon_slot*` 底层构建器）：上行承接标准图标槽（`24×20px` at `dx = 17px`）、标题/说明与可选右侧 `header_action` 操作槽（承载「重新探测」「保存」「应用」等按钮），下行提供全宽内容槽以自然激活宽态 `PathPicker` 并保持相邻路径框右缘齐平；
   - **左缩进硬约束**：下行全宽内容槽左缩进严格遵循 `SettingsIconSlot` 规范——有图标时为 **`59px`**（`SETTINGS_ROW_TEXT_INSET`，对齐标题起始线），显式无图标时为 **`17px`**（`SETTINGS_ICONLESS_TEXT_INSET`），超窄回流（`< 440px`）统一下落至 `16px`。
3. **行容器防溢加固与公共无头布局不变量断言器（`unbound-app::testing`）**：
   - 为 `SettingsCard::custom_row`、`ViewBuilder::row_between` 与 `ViewBuilder::settings_card` 补齐 `min_width: 0` 防溢约束，防止长文案与嵌套列反向撑破卡片边界；
   - 在 `unbound_app::testing`（并经 `prelude` 重导出）导出 `check_headless_layout_invariants` / `assert_headless_layout_invariants` / `check_text_input_glyph_clips`（及 `HeadlessTestHarness::check_layout_invariants` / `assert_layout_invariants`），供 `unbound-settings` 与下游应用设置页在 `640px` / `1280px` 双视口无头回归测试中永久拦截卡片右缘越界、流式兄弟重叠与未裁剪文本输入字形（`clip_idx == CLIP_NONE`）。

## Phase 5 三段式设置侧栏分区、单源投影器与权威命名契约（2026-12-14 补充，关联 #1629 / #1635）

为消除多款桌面应用在设置侧栏中通用项与业务项混排、命名分裂与位置漂移问题，确立以下统一架构契约：

1. **三段式首尾位置锚定（`SettingsSidebarZone`）**：
   - **顶部通用体验区（`Experience`）**：固定权威顺序为 `Appearance`（外观）→ `Background`（背景）→ `Display`（显示与字体）→ `Language`（语言与区域）→ `Motion`（动效）。
   - **中间应用专属区（`App`）**：承载宿主应用注册的全部业务模块（支持可选命名分组与区内 `reorder_modules` / `insert_module_at` 排序），与上下通用区以 `1px` 极淡细分隔线自动隔开。
   - **末尾系统与维护区（`System`）**：固定权威顺序为 `Network`（网络与代理）→ `PromptsAndBehavior`（提示与行为）→ `Updates`（更新），并允许宿主通过 `register_module_in_zone(SettingsSidebarZone::System, ...)` 追加「关于 / 诊断」等系统尾项。
   - **可选固定底栏（`Footer`）**：通过 `register_footer_module` 注册，硬限 `<= 2` 项（超出时 `debug_assert!` 并在 release 静默回落至 `System` 尾区），非空时固定在侧栏滚动区下方并自带顶部 `1px` 分隔线；空时不占高度。
2. **注册表防逃逸与零兼容破坏（`SettingsRegistry`）**：
   - 保持 `SettingsModuleDescriptor` 既有公开字段与结构体字面量构造 100% 源码兼容，分区/分组/底栏布局元数据收归 `SettingsRegistry` 内部；
   - `register_module` 对自定义模块默认归入 `App` 区；对内置模块 ID 禁止覆写标题、图标与所属分区（仅合并额外可搜索项）；`reorder_modules` 与 `insert_module_at` 收束为仅在 `App` 区内生效。
   - `BuiltinSettingsModule::ALL` 同步校准为 `[Appearance, Background, Display, Language, Motion, Network, PromptsAndBehavior, Updates]`。
3. **单一纯函数投影器（`SidebarProjection`）与双路径像素等价**：
   - `SettingsRegistry::project_sidebar(...) -> SidebarProjection` 输出 `SidebarEntry::{Header, Separator, Item}` 与 `footer_items`；`Item` 携带指向 `registry.modules()` 的真实 `module_index`，保持 `KIND_NAV_MODULE` 解码兼容，并驱动 `ContentTransitionHostDesc` 视觉转场方向。
   - 投影器自动折叠空区并剔除首尾及连续孤儿 `Separator`；声明式设置视图与画布门面统一消费该投影，键盘 `FocusScope` 导航自动跳过 `Header` 与 `Separator`。
   - `unbound-theme::typography::geometry` 新增单一真相源常量 `SETTINGS_SIDEBAR_SEPARATOR_HEIGHT = 9.0`（居中 `1px` `PrimType::Line` + `PrimFlags::NO_AA` + `Token::DIVIDER`，水平起止齐平 `SETTINGS_SIDEBAR_PADDING_X = 12.0`）与 `SETTINGS_SIDEBAR_GROUP_HEADER_HEIGHT = 24.0`（`11px` `Token::TEXT_SECONDARY` Regular，左对齐 `12.0`；自 2026-12-20 扁平侧栏重构起仅用于用户自定义重排分组 `UserGroupKind::SectionHeader`，静态注册表不再产出分组头）。
4. **权威双语命名三处同源（`i18n.rs`）**：
   - 将 `Language` 权威更新为 `Language & Region` / `语言与区域`，将 `Network` 权威更新为 `Network & Proxy` / `网络与代理`（与 `Updates` / `更新` 解耦，避免破坏性「重置」误触）；侧栏项、内容页主标题与搜索结果 `module_title` 三处同源生效，并在模块关键词中保留旧短词确保检索零退化。

## Phase 6 侧边栏双层契约（三段式默认基线 + 用户覆盖层）与镜像规则拖拽排序（2026-12-14 补充，关联 #1697 / #1714）

在完整保留 Phase 5 三段式分区作为开发者默认基线的前提下，引入与 ADR-0125 通用排序协议对齐的用户定制双层契约：

1. **双层契约（Developer Baseline + User Overlay）**：
   - **开发者默认基线（`SettingsRegistry`）**：三段式分区（`Experience` / `App` / `System`）与 `Footer` 声明保持不可变真源，继续作为首次打开默认排布与右键菜单「恢复默认排序（Reset to Default Order）」的一键回退依据；
   - **用户覆盖层（`ReorderLayoutOverlay`）**：`SettingsViewConfig` 默认开启 `allow_sidebar_reorder = true` 并绑定确定性 `PersistKey("settings/sidebar/layout")`（支持 `.with_sidebar_persist_key(...)` / `.with_sidebar_reorder_scope(...)` 显式覆写以及 `.with_allow_sidebar_reorder(false)` 关闭逃生舱）。用户可在主滚动区跨区自由拖拽排序、插入/删除自定义分隔线（`user_sep:{n}`）与创建单层可折叠分组（`user_grp:{n}`，硬限 `SETTINGS_MAX_USER_GROUP_DEPTH = 1`），右键菜单 CRUD 严格复用 ADR-0078 单色 `FluentIcon`，新建与重命名走零模态 `EditCore` 内联编辑，解散分组子项无损退回原位；
   - **固定底栏边界（`Footer`）**：`Footer`（`<= 2` 项）始终锚定在主滚动区下方，严禁与主滚动区混排，仅支持底栏内部顺序互换（持久化于派生键 `"settings/sidebar/footer_layout"`）。
2. **单源投影扩展与严格持久化边界（ADR-0062 / ADR-0118 / ADR-0125）**：
   - `SidebarEntry` 扩展 `UserSeparator { id }` 与 `CollapsibleGroup { id, title, collapsed, children }`，`SettingsRegistry::project_sidebar_with_overlay` 在无用户覆盖层时严格返回与既有 `project_sidebar` 等价的基线投影（守住 ADR-0026 静默态零视觉侵入）；
   - 侧边栏布局快照统一托管于 `WidgetStateStore::reorder_layouts` → `PersistedUiStateSnapshot::reorder_layouts`，**严禁写入 `SettingsState`**；拖拽 Preview 期、`Esc` 回滚与水合期零脏标、零版本号递增，仅在拖拽 Commit / 菜单修改 / 重置时置脏标并递增 `persisted_reorder_revision`。
3. **键盘无障碍重排与网络页 `MirrorRule` 列表升级**：
   - 侧边栏主滚动区、固定底栏与网络模块 `MirrorRule` 列表统一接入 `REORDER_MOVE_{UP,DOWN,TOP,BOTTOM}` 键盘重排（焦点严格跟随被移动项）、`4dp` 拖拽阈值、`2px Token::PRIMARY` 插入线、`25%-50%-25%` 单层分组落点、`24dp` 边缘自动滚动与 `Esc` 回滚；`MirrorRule` 拖拽与键盘重排统一发射既有 `SettingsEvent::MirrorRuleReordered { from, to }`。

## Phase 7 强类型防逃逸设置分节收口、四档 `SectionDensity` 契约与双层防贴卡门禁（2026-12-16 补充，关联 #2017 / #2018 / #2019 / #2020 / #2021）

针对历史设置页与非设置页因逃生舱 API、`DerefMut` 穿透与等距裸列导致的「分节标题贴上卡（上距小于或等于下距）」系统性回归，建立编译期、运行时与静态检查四层纵深防线：

1. **零兼容层移除逃生舱与 `DerefMut` 收口（`unbound-app` / `unbound-ui`）**：
   - 彻底移除 `ViewBuilder::settings_group_header` 与 `ViewBuilder::settings_card_stack`，不保留 `#[deprecated]` 兼容垫片；
   - 将 `ViewBuilder::settings_section`、`settings_section_with_header` 与 `settings_composite_section` 收口为 `pub(crate)`，强制外部调用方必须经由 `SettingsPage::section*` 构造 Win11 设置分节，从编译期锁定任意 `SettingsSection` 父列恒为 `SETTINGS_SECTION_GAP`（`32.0px`）；
   - 全面移除 `SettingsPage`、`SettingsSection`、`SettingsCardGroup`、`SectionStack` 与 `ContentSection` 的 `DerefMut<Target = ViewBuilder>` 实现，杜绝绕过语义容器在 `32px` 页列裸排卡片或在 `3px` 卡片组内裸插标题；仅保留显式受控逃生方法（如 `SettingsPage::section_with_header`、`SettingsPage::composite_section`、`SettingsPage::custom_block`、`SettingsSection::custom_row`、`SettingsCardGroup::custom_row`）。
2. **四档 `SectionDensity` 单源契约与通用 `SectionStack` / `ContentSection`（`unbound-theme` / `unbound-app` / `unbound-ui`）**：
   - 在 `unbound-theme::typography::geometry`（并重导出至 `unbound-theme`、`unbound-app`、`unbound-ui`）新增四档 `SectionDensity` 枚举及单源方法 `section_gap()` / `header_gap()` / `item_gap()`：
     - `Compact`：跨节 `12.0` / 标题下 `4.0` / 项间 `4.0`；
     - `Balanced`：跨节 `16.0` / 标题下 `6.0` / 项间 `4.0`；
     - `Spacious`：跨节 `24.0` / 标题下 `8.0` / 项间 `8.0`；
     - `Settings`（Win11 24H2 实测）：跨节 `32.0`（`SETTINGS_SECTION_GAP`） / 标题下 `8.0`（`SETTINGS_SECTION_HEADER_GAP`） / 项间 `3.0`（`SETTINGS_CARD_STACK_GAP`）。
   - 通过编译期 `const` 断言强制锁定全部四档恒满足格式塔接近律 `section_gap >= 2.0 * header_gap`。
   - 移除零生产调用的孤儿字号常量 `font_size::SECTION_TITLE`，全框架分节标题统一使用 `font_size::BODY_STRONG`（`14.0px`）+ `weight::SEMIBOLD`。
   - 新增通用非设置页分节容器 `ViewBuilder::section_stack(key, SectionDensity::..., |stack| ...)`（`SectionStack` + `ContentSection`，提供 `section` / `section_untitled` / `section_with_header` / `custom_block` 与 `item` / `row` / `text_primary` / `text_muted` / `text_muted_wrap` / `card`），承接向导、发布说明、表单、任务列表与弹窗等全部非设置页分节场景。
3. **强类型升级 `SettingsRenderHooks`（同步互引 ADR-0114；2026-12-17 `#2121` 极简冻结头收口）**：
   - 冻结标题头严格仅保留单行大标题或「返回按钮 + 面包屑」，彻底移除滚动区外固定横幅容器与旧钩子 `SettingsRenderHooks::render_top_banner`；宿主顶部横幅统一收口为滚动区首部强类型插槽 `SettingsExtensionSlot::PageTopBanner`，经 `SettingsPage::banner_block` / `alert` / `banner` 受控原语渲染并随正文自然滚动；
   - `SettingsRenderHooks::render_slot`（覆盖 `PageTopBanner` / `ModuleExtraOptions` / `ModuleFooterSections` / `CompositeFooterSections`）、`render_custom_module` 与 `render_subpage` 统一保持强类型 `&mut SettingsPage<'_, '_>`，从接口签名层杜绝下游扩展钩子绕开 `SettingsPage` 裸排分节。
4. **运行时无头布局不变量与零编译静态卫生门禁（`unbound-app::testing` + `scripts/`）**：
   - 为 `SettingsSection`、`ContentSection`、`SectionHeader` 与 `SettingsUpdateHero` 写入确定性 `debug_meta.role_name`；
   - 扩展 `LayoutInvariantConfig`（新增 `check_section_spacing: bool`，默认 `true`）与 `LayoutViolation`（新增 `SectionSpacingViolation` 与 `NakedSectionHeaderSticking`），在无头回归测试中自动拦截跨节间距不足（`SettingsSection < 32px`、`SettingsUpdateHero` 后 `< 14px`、通用分节 `gap_above < 1.5 * header_to_body_gap`）以及相邻卡片间直接夹着贴卡裸文本的回归；
   - 新增零编译静态卫生门禁 `scripts/check_section_spacing_hygiene.py`（支持 `--self-test` 与 `// section-spacing-hygiene-ok` 行内豁免）并双挂 `justfile`（`gate-check`）与 `.github/workflows/gate.yml`，永久拦截已淘汰逃生 API 残留及在 `.gap(0.0)` / 等距 `col_stretch` 列中手拼分节标题与卡片组的反模式。
