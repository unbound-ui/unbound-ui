# 图标色彩与分层风格指导（Icon Style Guide）

> **关联规范**：底层统一图标数据模型与物理像素光栅化管线见 `ADR-0078`（`crates/unbound-icons`）；Windows 11 设置页专属像素槽位与 L1–L4 细则见 `.agents/skills/win11-settings-design/references/iconography.md`。本文档定义跨场景通用的色彩决策原则与 API 选型约束，供框架控件与下游桌面应用共同遵循。

## 1. 核心原则：默认单色，彩色克制分层

`unbound-ui` 面向高信息密度的专业桌面工具与多媒体/3D 工作台，图标色彩遵循四条铁律：

1. **内容优先，界面退后（Chrome Recedes）**：工作区内的照片、视频缩略图、3D 视口与代码/数据才是视觉主角。工具栏、菜单、面板标题栏与 HUD 等界面骨架（Chrome）必须克制色彩，避免与内容争夺注意力。
2. **区分「动词（操作）」与「名词（对象）」**：高频操作按钮依靠**固定位置 + 轮廓形状**建立肌肉记忆，默认使用单色（或极克制的主题双色）；文件系统对象与媒体实体依靠**预注意色彩特征**加速列表扫描，允许在受控色板内使用多色。
3. **保护语义色的警报效力**：成功、警告、错误与危险操作颜色只用于状态反馈与风险提示；普通静态入口不得挪用红/黄/绿高饱和色，防止警报失敏。
4. **主题自适应与小尺寸清晰度**：优先使用 `R8` 单色掩码 + 语义令牌实时着色（切换亮/暗/高对比度主题零重光栅化），严格限制多色位图/SVG（`RGBA8`）的使用边界。

## 2. 五层图标决策矩阵与 API 映射

| 层级 | 色彩策略 | 推荐 `unbound-icons` API | 允许出现的位置 | 禁止 / 反模式 |
| :--- | :--- | :--- | :--- | :--- |
| **T0：通用操作与 Chrome（默认，约 70%）** | **纯单色**（跟随 `fg.primary` / `fg.muted` / 选中态 `accent`） | `FluentIcon`（`IconVariant::Regular` / 激活态 `Filled`）、`SvgColorMode::Monochrome`（默认） | 顶栏工具栏、右键菜单、路径/面包屑动作、侧边栏常规导航、3D 视口 HUD、属性检查器、普通 `SettingsCard` / `SettingsExpander` | 严禁给普通工具按钮或菜单项塞入 `FluentColorIcon` 或硬编码彩色 SVG |
| **T1：高频动作主题双色（克制强调）** | **单主题双色**（仅 `Token::ICON_PRIMARY` + `Token::ICON_ACCENT` / `IconLayerColor::Secondary` / `AccentSoft`，**非彩虹多色**） | `DuotonePreset`（`LayoutAndPanes` / `CommandBar` / `ViewerAndMedia`）、`SvgColorMode::SemanticTokens { primary, accent }` | 主命令栏（Command Bar）高频操作、窗格与视图布局切换、查看器/媒体控制条 | 严禁引入独立于主题强调色之外的自定义硬编码多色；不得在密集小列表行内滥用 |
| **T2：状态与语义反馈** | **语义单色** 或 **单色底图 + 语义小徽章** | `LayeredIconSource`（单色底图 + 右下角语义徽章）、绑定 `status.{info,success,warning,danger}` 令牌 | 更新提示（`UpdateStatusBadge`）、安全/健康监测卡、同步/校验异常、危险删除操作、只读/锁定角标 | 严禁把状态语义色（红/黄/绿）用于普通装饰性图标 |
| **T3：实体对象与文件类型（受控多色）** | **受控多色 / 系统原生图标**（按媒体大类收敛到 6~8 个低饱和色系） | `FluentColorIcon`（`FluentColorCategory::FilesAndWorkspace`）、`SystemIconSource`（`StockIconId` / `SystemIconKind`）、`SvgColorMode::Multicolor` | 文件列表/网格中的文件夹与无缩略图文件类型、磁盘/网络驱动器/挂载点、用户自定义彩色标签（Tag）、第三方应用/扩展品牌图标 | 严禁为几十种文件扩展名各自随机分配高饱和霓虹色；有真实媒体缩略图时优先显示缩略图 |
| **T4：顶层模块与品牌 Hero** | **完整多色 / 品牌插画** | `FluentColorIcon`（`FluentColorCategory::Settings`）、独立多色矢量/位图资产 | 设置中心左侧顶层 `NavigationView` 分类轨、页面顶部无框 Hero 状态区（`72px+`）、应用主图标、关于页与空状态插画 | 严禁将 `Settings` 类彩色图标下沉复用到页面正文普通设置卡片中 |

## 3. 光学尺寸与视觉密度约束

- **`16px` 紧凑列表 / 菜单 / 徽章**：优先 `FluentIcon` 单色线框或简洁 `DuotonePreset`；复杂多色渐变在小尺寸下极易糊成色块，非必要不使用 `SvgColorMode::Multicolor`。
- **`20px`–`24px` 命令栏 / 导航轨 / 标准卡片槽位**：常规操作用 `FluentIcon` 或 `DuotonePreset`；文件列表行图标与设置顶层导航轨允许使用经过像素对齐设计的 `FluentColorIcon`。
- **`48px+` 大网格 / Hero / 空状态**：文件网格中优先展示真实媒体缩略图，仅对文件夹和无缩略图格式回退至大尺寸多色文件图标；描边线宽须随光学尺寸比例缩放（见 `AGENTS.md` 解析矢量描边原语红线）。

## 4. 下游应用选型补充（工作台 vs. 工程工具）

- **文件与媒体工作台（如 Dunting）**：
  - **工作区文件视图**是彩色实体图标的主要承载面：按大类归并色相（文件夹暖黄、图片蓝、视频品红/珊瑚、音频绿、3D 模型青/紫、归档橙、文档中性灰蓝），并在暗色主题下压低明度与刺眼饱和度。
  - **左侧导航树**保持克制：仅顶级设备/磁盘/特殊系统目录按需使用 `FluentColorIcon::FilesAndWorkspace`，或统一采用单色 + 选中态主题强调色，避免与中间文件列表形成双重色块竞争。
  - **3D 视口 HUD、媒体播放器控制栏、右键菜单与普通设置卡**严格锁定在 T0（单色）或 T1（主题双色）。
- **工程与调试工具（如渲染调试器、环境管理 GUI）**：默认全界面收敛在 T0（单色）+ T2（语义状态色），仅在应用品牌与空状态使用 T4 彩色。

## 5. 代码评审快速自检（PR Checklist）

1. 新增工具栏、菜单、HUD 或普通设置卡图标是否默认使用了 `FluentIcon`（`SvgColorMode::Monochrome`）或经核准的 `DuotonePreset`？
2. 若使用了 `FluentColorIcon` 或 `SvgColorMode::Multicolor`，其位置是否明确属于 T3（文件/对象实体）或 T4（顶层设置导航轨 / Hero / 品牌）？
3. 是否避免了在业务代码中硬编码 RGB 颜色覆盖单色图标，而是绑定 `Token::ICON_PRIMARY` / `Token::ICON_ACCENT` / `status.*` 语义令牌？
4. 设置页卡片是否显式声明了图标槽位（遵守 `win11-settings-design/references/iconography.md` 的 `17px` / `59px` 对齐契约）？
