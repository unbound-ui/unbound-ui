# 图标色彩与分层风格指导（Icon Style Guide）

> **关联规范**：底层统一图标数据模型与物理像素光栅化管线见 `ADR-0078`（`crates/unbound-icons`）；图标交互微动效分级克制体系（M0–M4）、三层渲染梯队与局部重绘契约见 `ADR-0134`（`docs/adr/0134-icon-hover-motion-system-and-restraint-architecture.md`）；Windows 11 设置页专属像素槽位与 L1–L4 细则见 `.agents/skills/ui-design/references/L2-scenarios/references/iconography.md`。本文档定义跨场景通用的色彩决策原则、动效克制矩阵与 API 选型约束，供框架控件与下游桌面应用共同遵循。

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
| **T1：高频动作主题双色（克制强调）** | **单主题双色**（仅 `Token::ICON_PRIMARY` + `Token::ICON_ACCENT` / `IconLayerColor::Secondary` / `AccentSoft`，**非彩虹多色**） | `IconSource::Duotone(DuotonePreset)`（一等双色源，覆盖 `LayoutAndPanes` / `CommandBar` / `ViewerAndMedia` 47 项并自动复用同源 Rig/动效）、`SvgColorMode::SemanticTokens { primary, accent }` | 主命令栏（Command Bar）高频操作、窗格与视图布局切换、查看器/媒体控制条 | 严禁引入独立于主题强调色之外的自定义硬编码多色；严禁将 `DuotonePreset` 手动拍平为匿名 `Layered` 从而丢失同源动效身份；不得在密集小列表行内滥用 |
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

## 5. 图标交互微动效克制矩阵（M0–M4，ADR-0134）

与上文 T0–T4 色彩分层严格同构，图标交互微动效同样按「**图标槽位语义角色**」独立定级，并遵守全局优先级链：**禁用/只读抑制 > 静态信息/警报保护 > 高密度重复降阶 > 交互入口赋能**（完整架构、三族 ADT、`IconMotionProfile`、Tier A/B/C 渲染梯队与 0-FPS 休眠契约见 `ADR-0134`）。

| 档位 | 语义角色 | 幅度 / 时长硬上限（运行期自动钳制） | 允许位置 | 禁止 / 反模式 |
| :--- | :--- | :--- | :--- | :--- |
| **M0：静默禁动** | 名词实体、静态状态与窗口/弹窗关闭 | 位移 `0dp`、缩放 `1.0x`、旋转 `0°`（**不接受 `RotationExemption`**）、`DurationToken::Instant (0ms)` | 文件/文件夹行前置图标（`TreeRowIcon`）、`MenuItem` 前置图标、`Alert`/`Toast` 严重级别与关闭 `×`、`TitleBar`/`Dock` 窗口控制、`ShellIconDesc` 等无宿主原语图标、全部 `disabled == true` 控件 | 严禁在 M0 槽位绑定非 M0 预设或暴露 `icon_motion` / `.with_icon_motion` 配置字段（`check_icon_motion_hygiene.py` 硬拦截） |
| **M1：极微触感** | 高密度重复行内独立可交互小按钮硬封顶 | 位移 `<= 1.0dp`、缩放 `0.95..=1.04`、旋转 `0°`（**不接受 `RotationExemption`**）、`<= Quick (90ms)`、**零过冲** | 虚拟列表/表格行尾独立操作按钮（叠加 `EnterDelayToken::Intent = 40ms`）、标签页关闭 `×`、菜单独立快捷按钮、列尾过滤箭头 | 严禁在高密度列表/表格行内升级至 M2/M3 或叠加弹跳/旋转 |
| **M2：克制交互入口（基线）** | 常规交互入口幅度基线与状态展开指示器 | 位移 `<= 2.0dp`、缩放 `0.92..=1.08`、常规微旋 `<= 12°`（仅 `StateMorph` 或显式旋转 `OneShot::PlayOnce` 命中 `RotationExemption::{Quarter90, Half180, Full360}` 放行）、`Quick..=Short (90–120ms)`（展开 `<= Medium 180ms`）、**零过冲** | 未命中 Rig 且走默认 `Lift` 时的标准按钮幅度基线、`SettingsExpander`/`TreeView` 展开箭头、输入框内嵌可点击按钮 | 严禁硬编码毫秒时长、绕过显式 `MotionPolicy` 注入或全局放宽非旋转动作的角度上限 |
| **M3：专属语义动效（标准按钮封顶）** | 标准交互按钮槽位封顶、强语义多部件刚体（Tier B）、解析形变（Tier C）、`CustomIconRig` 或显式 opt-in `HoverDwellLoop` | 多部件位移 `<= 2.5dp`、常规局部旋转 `<= 25°`（仅 `StateMorph` 或显式旋转 `OneShot::PlayOnce` 命中 `RotationExemption::{Quarter90, Half180, Full360}` 放行）、路径形变 `progress ∈ [0, 1]`、`Short..=Medium (120–180ms)`、阻尼过冲 **`<= 8%`** | 标准交互按钮槽位（`ButtonDesc`/`IconButtonDesc`/`ToggleButtonDesc`/`SplitButtonDesc`/`AppBarButtonDesc`/`ToolbarItem`/`NavItem` 统一 `max_tier = M3`）、26 组内置 Tier B Rig（覆盖 30 个 `FluentIcon` 与 13 个 `DuotonePreset` 变体，含强化排序、过滤/滑块/锁/盾牌/缩放/音量/星光/传输/图钉/剪刀/叠层等）、Tier C 核心形变、`IconSource::Duotone`/`Rig` 与受控 `HoverDwellLoop`（上限 `<= 3` 周期 / `<= 3.0s`） | 严禁将 `HoverDwellLoop` 设为内置控件默认行为；Tier B / `CustomIconRig` 运动期严禁改写光栅 `sub_rect`；严禁允许悬停无限循环 |
| **M4：持续进行态 / Hero** | 真实业务加载/同步进行态或 `>= 48dp` 焦点区 | 周期 `1.0–1.5s`，支持无界 `ActiveStateLoop`，离屏/失焦必须暂停 | `Spinner`、`RefreshSpin`、`SyncSpin`、`UpdateStatusBadge::Downloading` | 严禁将 M4 绑定悬停触发（`HoverEnter`/`HoverDwell`） |

- **旋转豁免边界（`RotationExemption`）**：
  - M0/M1 槽位恒定锁死 `0°`，任何 `RotationExemption` 均不生效；
  - M2/M3 槽位中，普通非旋转动作（`Lift`/`Bounce`/`Wiggle`/`Nudge`/`Flip`/`PulseScale` 及未声明旋转豁免的 Rig 子层）严格受 `12°`/`25°` 硬钳制；
  - 仅当动效为 `StateMorph`（如展开/折叠指示器 `90°`/`180°`）或显式旋转类 `OneShot::PlayOnce`（`IconMotionProfile::QuarterTurn` → `Quarter90`、`HalfTurn` → `Half180`、`Spin` → `Full360`）时，运行期才放行对应角度，且必须在 `p = 0.0 / 1.0` 归零回正，严禁借豁免引入悬停无限自旋。
- **双色预设与 `CustomIconRig` 复用边界**：
  - `IconSource::Duotone(DuotonePreset)` 始终保持 T1 单主题双色 R8 掩码定位（`ICON_PRIMARY` + `ICON_ACCENT` / `Secondary` / `AccentSoft`），在交互槽位中自动直查 `DuotonePreset::motion_rig()` / `default_motion_profile()` 与同名 `FluentIcon` 同源复用 20×20 刚体 Rig，严禁为追求动效而改写为硬编码多色位图或每帧重光栅化。
  - 业务自定义高表现力多部件图标一律通过资产侧 `IconSource::Rig(Arc<CustomIconRig>)`（或 `WidgetIcon::custom_rig(...)`）经链式 Builder 编排，遵守 `MAX_LAYERS = 8`、`MAX_KEYFRAMES = 6`、`opacity_mul ∈ [0.0, 1.0]` 与 `OneShot` 首尾归零契约；控件槽位侧仅通过正交的 `.with_icon_motion(IconMotionOverride)` 覆写触发/预设（保持 `Copy` 零开销），且全量接受槽位 `max_tier` 与 `MotionPolicy` 运行期硬钳制。
- **稳态像素对齐与并发预算**：每窗口悬停 `OneShot` 并发软上限为 `MAX_CONCURRENT_HOVER_ICONS = 4`（超限 LRU 归零）；非 M4 动效收敛末帧必须归零 `transform_idx == 0`，恢复 `IconFilterMode::Auto → Nearest` 1:1 物理像素锐利对齐并进入 0-FPS 休眠。
- **策略与无障碍联动**：悬停/驻留微交互归属 `MotionCategory::Decorative`，状态方向/结构过渡归属 `MotionCategory::Movement`；开启 `reduced_motion` 或关闭对应分类开关时，悬停动效静默归零、`StateMorph` 直接瞬切终态。

## 6. 代码评审快速自检（PR Checklist）

1. 新增工具栏、菜单、HUD 或普通设置卡图标是否默认使用了 `FluentIcon`（`SvgColorMode::Monochrome`）或一等 `IconSource::Duotone(DuotonePreset)`？
2. 若使用了 `FluentColorIcon` 或 `SvgColorMode::Multicolor`，其位置是否明确属于 T3（文件/对象实体）或 T4（顶层设置导航轨 / Hero / 品牌）？
3. 是否避免了在业务代码中硬编码 RGB 颜色覆盖单色图标，而是绑定 `Token::ICON_PRIMARY` / `Token::ICON_ACCENT` / `status.*` 语义令牌？
4. 设置页卡片是否显式声明了图标槽位（遵守 `ui-design/references/L2-scenarios/references/iconography.md` 的 `17px` / `59px` 对齐契约）？
5. 新增或修改交互图标槽位是否遵循 `ADR-0134` M0–M4 分级（M0 实体/状态/窗口控制/`MenuItem`/`ShellIconDesc` 零暴露 `icon_motion`/`.with_icon_motion`、高密度行操作封顶 M1、标准交互按钮封顶 M3、旋转仅经 `RotationExemption` 有界放行、M4 严禁悬停触发），使用 `DurationToken` 与显式 `MotionPolicy`，并通过 `scripts/check_icon_motion_hygiene.py` 与 `scripts/check_no_dot_stamping.py` 门禁？
