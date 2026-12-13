# 密度档位、材质层级与页面骨架（Density & Layout）

> 本分片是 `unbound-ui-design-guide` 的视觉与布局参考。设置页专属像素契约（`3px/5px` 卡缝、`1000px` 限宽、`28px` 双基线）见 `win11-settings-design`；图标分层色彩与 API 选型见 `<unbound-ui-root>/docs/icon-style-guide.md`。

## 1. 共享 Fluent 2 视觉基因（跨三档恒定）

无论应用选择哪一档密度，以下底座保持完全一致，确保同一生态下的多款桌面应用具备统一的家族感与肌肉记忆：

- **圆角阶梯（严格三值）**：
  - `0px`：紧贴窗口边缘的停靠区、画布视口、全宽分隔线。
  - `4px`：所有内联交互控件（按钮、输入框、下拉框、列表行选中底板、设置卡片、标签胶囊）。
  - `8px`：浮动容器与顶层浮层（`Flyout`、`MenuFlyout`、`ContentDialog`、`CommandPalette`、悬浮工具条、内容大卡片）。
- **字阶体系**：
  - 辅助/表头/状态栏：`12px`（次级前景色 `fg.muted`）；
  - 标准正文与控件标签：`14px`（主前景色 `fg.primary`）；
  - 分节/面板标题：`16px` SemiBold；
  - 页面主标题：`20px–28px` SemiBold（仅用于 `Balanced` / `Spacious` 页顶）。
- **颜色与薄纱层级**：一律消费 `unbound_theme::Token` 语义令牌，严禁硬编码 RGB；悬停/按下反馈通过薄纱层叠加实现，确保浅色、深色、高对比度三主题自动一致。
- **焦点与反馈**：键盘焦点环统一外扩 `3px`、`2px` 宽 `Token::FOCUS_RING`；列表/导航当前选中项统一使用左侧 `3px × 16px` 强调色指示条（Selection Pill）。
- **图标分层**：遵循 `<unbound-ui-root>/docs/icon-style-guide.md` 的 T0–T4 体系（Chrome 默认 T0 单色，高频主命令栏克制使用 T1 主题双色，状态反馈 T2，文件/媒体实体 T3，顶层导航/品牌 Hero T4）。

## 2. 三档 Density Profile 详表

| 维度 | Compact（调试器 / 工程工具） | Balanced（媒体 / 文件工作台） | Spacious（轻量工具 / 设置 / 向导） |
| :--- | :--- | :--- | :--- |
| **设计目标** | 单位像素信息量最大化、零视觉噪点 | 兼顾多窗格信息密度与浏览呼吸感 | 低认知负担、清晰分组与易读性 |
| **基础步距网格** | `4px` | `4px` / `8px` | `8px` / `16px` |
| **控件默认高度** | `24px`（行内/工具栏）– `28px`（表单） | `28px`（工具条/树行）– `32px`（主控件） | `32px`（控件）/ `69–70px`（设置卡） |
| **同组元素间距** | `4px` | `4px`（紧密按钮组） / `8px`（常规控件） | `8px`（常规） / `12px`（表单项） |
| **区块/分节间距** | `8px`–`12px` | `12px`–`16px` | `20px`–`32px` |
| **面板内边距** | `6px`–`8px` | `8px`–`12px` | `16px`–`24px` |
| **窗口背景材质** | 全纯色低噪（`Solid`） | 顶栏/导航壳层 `Mica`，主内容区与视口纯色 | 壳层 `Mica` / `MicaAlt`，内容卡片半透薄纱 |
| **浮层/菜单材质** | 纯色微描边或克制 `Acrylic` | `Acrylic` + 解析阴影 | `Acrylic` + 解析阴影 |
| **图标色彩上限** | T0 单色 + T2 状态色（仅空态/品牌 T4） | Chrome 锁死 T0/T1，内容列表/网格允许 T3 | 顶层导航/Hero 用 T4，正文行严格 T0 |
| **列表/表格行高** | `24px`–`28px` | `28px`–`36px` | `40px`–`56px` |

### 选档防误判规则

1. **不要用 Spacious 间距去画工作台**：在媒体/文件工作台与调试器中套用 `16–32px` 留白或 `69px` 卡片会直接腰斩同屏信息量。
2. **不要在数据密集区铺 Mica/Acrylic**：代码、日志、3D 视口、图片缩略图、表格与曲线编辑器背后必须是纯色底板，避免桌面壁纸透色干扰色彩判断与对比度。
3. **同一应用允许局部升/降档**：例如 `Balanced` 工作台打开独立设置页时，设置页内部自动切换至 `win11-settings-design`（Spacious 卡片流）；工作台右侧属性检查器或底部日志抽屉可局部采用 `Compact` 密度。

## 3. 典型页面骨架范式

### A. Compact 工程/调试器骨架

```text
+------------------------------------------------------------------+
| TitleBar + MenuBar / Compact CommandBar (28–32px, Solid)         |
+----------------+--------------------------------+----------------+
| Left Tree /    | Primary Canvas / Viewport /    | Inspector /    |
| Pipeline /     | HexView / CodeEditor /         | PropertyGrid   |
| Resource List  | DataGrid (Solid, 0px radius)   | (Compact 24px) |
| (GridSplitter) |                                |                |
+----------------+--------------------------------+----------------+
| Bottom Dock: TerminalView / TimelineTrack / Log (collapsible)    |
+------------------------------------------------------------------+
| StatusBar (24px, T0 monochrome + T2 status badges)               |
+------------------------------------------------------------------+
```

- **布局容器**：外层用 `Dock` 或 `SplitView` + `GridSplitter` 支持面板拖拽缩放；高频切换的同级视图用 `TabView`（紧凑标签高度 `28px`）。
- **状态反馈**：帧率/内存用 `PerformanceMonitor` 或 `StatusBar` 内联指标，后台任务用 `TaskHud`，不弹模态框打断调试流。

### B. Balanced 多窗格媒体/文件工作台骨架

```text
+------------------------------------------------------------------+
| TitleBar + TabView (Mica)                                        |
| AddressBar / BreadcrumbBar + CommandBar + AutoSuggestBox         |
+---------------+---------------------------------+----------------+
| Navigation    | Main Content Area (Solid):      | Preview /      |
| TreeView      | GridView / ListView / TableView | Metadata /     |
| (200–260px)   | or Viewport2D / CustomViewport  | PropertyGrid   |
| (Mica/Subtle) | + floating CanvasToolbar (8px)  | (collapsible)  |
+---------------+---------------------------------+----------------+
| StatusBar (selection count, zoom Slider, view Switcher)          |
+------------------------------------------------------------------+
```

- **层次分离**：顶部标题栏与左侧导航栏承接 `Mica` 柔光壳层，中间主内容区切换为稳定纯色（`Solid`）衬托图片、视频与 3D 视口。
- **浏览持久化**：主文件列表、导航树与标签页滚动区必须按 `<unbound-ui-root>/docs/persistence-guide.md` 声明稳定 `PersistKey`，右键菜单与临时浮层声明 `Ephemeral`。

### C. Spacious 轻量工具 / 设置 / 向导骨架

```text
+------------------------------------------------------------------+
| TitleBar (Mica)                                                  |
+---------------+--------------------------------------------------+
| NavigationView| ScrollView (max content width 1000px)            |
| Left Pane     |   Page Title (24–28px)                           |
| (auto-collapse|   Optional InfoBar / Banner                      |
|  on narrow)   |   Section Header (16px)                          |
|               |     SettingsCard / SettingsExpander / Form       |
+---------------+--------------------------------------------------+
```

- **可读列宽**：正文卡片与表单区上限 `1000px`，宽屏下不无限拉伸以免视线扫视过长。
- **设置页转交**：若当前页面属于应用设置/偏好/扩展列表/更新页，直接转交 `win11-settings-design` 落实精确像素度量，不在本分片重复手写间距。
