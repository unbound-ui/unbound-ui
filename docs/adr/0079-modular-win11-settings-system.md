# ADR-0079: 框架级模块化 Win11 风格设置系统、三态系统主题跟随与背景个性化

- **状态**：已采纳（2026-12-07）
- **关联议题**：#846（六顶思考帽评审）、#847（寻路地图）、#848（主 Spec）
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
   - 统一 `ThemePreference`（`System` / `Light` / `Dark` / `HighContrast`）及三态循环 `cycle_three_state()`（浅色 → 深色 → 跟随系统）。
   - 定义 Win11 48 色强调色板（`WIN11_ACCENT_PALETTE`）与 24 色纯色背景板（`WIN11_SOLID_BACKGROUND_PALETTE`）。
   - 定义 `BackgroundSettings`（`BackgroundMode::{FollowDesktop, Picture, SolidColor, Slideshow}`、`BackgroundFit::{Fill, Fit, Stretch, Tile, Center, Span}`、最近使用图像历史、不透明度与 `scrim_strength`）及明暗可读性薄纱计算函数 `compute_readability_scrim`。
   - 定义 `FontSettings`、`MotionSettings` / `ReducedMotionMode`，并将 `ZoomLayers` 应用缩放上限扩展至 `5.0`（`25%..=500%`）。

2. **跨平台实时系统监听补齐（`unbound-platform`）**
   - 新增 `system_prefers_transparency() -> Option<bool>`（Windows 读取 `EnableTransparency` 注册表值）。
   - 扩展 `PlatformEvent` 增加 `SystemAccentChanged`、`TransparencyChanged`、`WallpaperChanged`，在 Windows `WM_SETTINGCHANGE` / `SPI_SETDESKWALLPAPER` 与 Linux `xdg-desktop-portal` 信号变更时去重推送。

3. **Win11 专属设置控件（`unbound-widgets`）**
   - 新增 `SettingsPreviewCardDesc`（微型桌面与窗口实时预览卡，复用 `compute_readability_scrim`，无循环贴点）与 `ThemeModeToggleDesc`（标题栏/工具栏通用三态明暗切换按钮，太阳 / 月亮 / 跟随系统三态循环）。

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
