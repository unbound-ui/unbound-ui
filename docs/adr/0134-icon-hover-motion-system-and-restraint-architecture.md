# ADR 0134：图标交互微动效分级克制体系、三层渲染梯队与稀疏托管局部重绘架构

- **Status**: accepted（已修订：#1962 图标自定义与差异化动效升级；#2070 图标动效节奏、双通道弹簧与时长体系重构）
- **关联议题**：#1918（一期主 Spec）、#1919–#1925；#1962（二期主 Spec）、#1963–#1966；#2070（三期主 Spec）、#2071–#2073；前置调研与裁决：#1908–#1917
- **演进关系**：承接 `ADR-0025`（24 态恒定图元 Stable Shape 不变量）、`ADR-0037`（两级动效令牌）、`ADR-0078`（统一图标管线与物理像素 R8/RGBA8 双图集）、`ADR-0107`（Tier 2 装饰动画保活与 0-FPS 休眠）、`ADR-0120`（统一图集打包与防渗色治理）、`ADR-0123`（五分类显式 `MotionPolicy` 治理与零隐式默认入口）与 `ADR-0129`（`AppRuntime` 稀疏托管状态机范式）。

## Context

`unbound-ui` 面向高信息密度的专业桌面工具与多媒体/3D 工作台，全仓包含 67 个含图标控件模块（涵盖 10 大交互角色）。在引入图标悬停与交互微动效之前，架构存在四类核心矛盾：

1. **视觉克制与高密度防扫过缺位**：若无框架级分级约束，高密度文件列表、菜单项、标签页与通知徽章极易在鼠标高速纵扫时产生大片“鬼畜”闪烁；反之若一刀切禁动，又无法为密码框小眼睛、列头排序双箭头、复制确认等强语义入口提供直觉反馈。
2. **多维触发组合爆炸与策略漂移风险**：悬停入场、驻留循环、按压、状态翻转与业务加载进行态语义迥异；若以笛卡尔积平铺字段，会合法化 `Press + Dwell`、`Hover + ActiveLoop` 等非法组合，且容易绕过 `ADR-0123` 五分类与 `reduced_motion` 降级契约。
3. **专属定制动画的渲染成本与历史 Stable Shape 债务**：多部件刚体动画若在运动期改动光栅尺寸会导致图集键爆炸与 CPU 重光栅化；既有解析矢量预设（`CheckmarkDraw`、`MenuToClose`、`opacity <= 0.0` 早退）存在图元数随进度跳变的历史违例，且 `PasswordBox`、`ColumnHeaderBar`、`SettingsExpander` 仍残留手绘几何或静态硬切债务。
4. **局部重绘退化与全仓 67 控件零侵入托管缺口**：既有 `structure_changed` 将 `transforms_changed` 与 `clips_changed` 耦合，导致任意 `GpuTransform` 动画退化为 `damage: None` 整屏重绘；同时 `WidgetInputEvent` 缺乏 `PointerEnter`/`PointerLeave` 且 `UiWidget::tick` 不接收 `ControlState`，逐个改造 67 个控件状态机成本高且无法在全局强制实施同屏并发预算。

在一期（#1918）落地后，二期（#1962）进一步解决三大演进诉求：
5. **消除非 Rig 图标“千篇一律上浮”与旋转角度一刀切截断**：将几何动作曲线（`IconMotionProfile`）从触发生命周期（`IconMotionSpec`）正交解耦，以结构化 `RotationExemption` 精准放行单次 `90°`/`180°`/`360°` 旋转语义而不放宽全局红线。
6. **打通双色预设与自定义 Rig 的一等身份**：`IconSource::Duotone(DuotonePreset)` 与 `IconSource::Rig(Arc<CustomIconRig>)` 取代匿名擦除路径，使 46 个双色预设自动同源复用多部件 Rig 与语义路由，并向业务方提供零闭包、高上限（多段关键帧 + 动态 `opacity_mul` + 链式 Builder）的声明式 `CustomIconRig` DSL。
7. **正交双挂点与标准按钮槽位 `M3` 放行**：保持 `unbound-anim` 纯 `Copy` 零反向依赖的同时，在核心交互控件统一暴露 `.with_icon_motion(IconMotionOverride)` 并将标准按钮槽位定级为 `max_tier = M3`，使差异化预设与自定义 Rig 不再被静态 M2 截断。

## Decision

### 1. M0–M4 五级克制矩阵、结构化旋转豁免与三道框架级防线（`unbound-anim` / `scripts/check_icon_motion_hygiene.py`）

确立与 `ADR-0078` / `docs/icon-style-guide.md` T0–T4 色彩克制同构的「按图标槽位语义角色独立定级」体系，全局遵循优先级链：`禁用/只读抑制 > 静态信息/警报保护 > 高密度重复降阶 > 交互入口赋能`。

| 档位 | 语义定位 | 量化硬上限（运行期硬钳制） | 典型槽位 |
| :--- | :--- | :--- | :--- |
| **M0（静默禁动）** | 名词实体、静态状态、窗口/弹窗关闭、所有 `disabled` | 位移 `0dp`、缩放 `1.0x`、旋转 `0°`（`RotationExemption` 无效）、`DurationToken::Instant (0ms)` | `TreeRowIcon`、文件/文档实体图标、`Alert`/`Toast` 严重级别图标、`TitleBar`/`Dock`/弹窗关闭 `×`、`MenuItem` 前置图标、`ShellIconDesc` 等无宿主语义原语图标 |
| **M1（极微触感）** | 高密度重复行内独立可交互小按钮硬封顶 | 位移 `<= 1.0dp`、缩放 `0.95..=1.04`、旋转 `0°`（`RotationExemption` 无效）、`<= PopupSlide (150ms)`（`StateMorph <= 150ms`）、**零过冲** | 虚拟列表/表格行尾操作按钮（叠加 `EnterDelayToken::Intent = 40ms`）、`SubtlePress` 即时按压（`EnterDelayToken::None = 0ms`）、标签页关闭 `×`、菜单独立快捷操作、列头过滤箭头 |
| **M2（克制交互入口）** | 常规交互入口与展开指示器基线档位 | 位移 `<= 2.0dp`、缩放 `0.92..=1.08`、常规微旋 `<= 12°`（受控 `RotationExemption` 放行 `Quarter90`/`Half180`/`Full360`）、`<= Gentle (240ms)`（`StateMorph <= Slow (280ms)`，走 `IconSpringProfile::SpatialStandard`）、**零过冲** | 未命中 Rig 且走默认 `Lift`（温和微调至约 `-1.8dp, 1.07x`，叠加 `EnterDelayToken::Micro = 24ms` 防扫过误触）的标准按钮幅度基线、`SettingsExpander`/`TreeView` 展开箭头、输入框内嵌可点击按钮 |
| **M3（专属语义动效）** | 标准交互按钮槽位封顶、强语义多部件刚体/矢量形变、高表现力 `CustomIconRig` 或显式 opt-in 驻留循环 | 多部件位移 `<= 2.5dp`、常规局部旋转 `<= 25°`（受控 `RotationExemption` 放行 `Quarter90`/`Half180`/`Full360`）、路径形变 `progress ∈ [0, 1]`、`<= Long (480ms)`（常规内置 Rig 推荐 `Moderate 320ms`–`Expressive 400ms`；`StateMorph <= Expressive (400ms)` 走 `SpatialExpressive`）、阻尼过冲 **`<= 8%`** | 标准交互按钮槽位（`ButtonDesc`/`IconButtonDesc`/`ToggleButtonDesc`/`SplitButtonDesc`/`AppBarButtonDesc`/`ToolbarItem`/`NavItem` 统一 `max_tier = M3`）、26 组内置 Tier B Rig（覆盖 30 个 `FluentIcon` 与 13 个 `DuotonePreset` 变体）、Tier C 核心形变、`IconSource::Duotone` / `IconSource::Rig` 与受控 `HoverDwellLoop` |
| **M4（持续进行态 / Hero）** | 真实业务进行态或 `>= 48dp` 焦点区（显式 opt-in） | 连续循环周期由独立 `LoopCycleToken` 表达（`Standard 1200ms` / `Gentle 1500ms` / `SlowBreath 1800ms`），不再被 `DurationToken::Slow (280ms)` 截断；离散辅助过渡上限 `Long (480ms)`；支持无界 `ActiveStateLoop`，**严禁绑定悬停触发**，离屏/失焦暂停 | `Spinner`、`RefreshSpin`、`SyncSpin`、`UpdateStatusBadge::Downloading` |

- **结构化旋转豁免 `RotationExemption::{None, Quarter90, Half180, Full360}`**：取代一期布尔 `state_morph_exempt`。M0/M1 铁律 `0°` 不接受任何豁免；M2/M3 常规非旋转动作（`Wiggle`/`Lift`/`Bounce` 等）维持 `12°`/`25°` 硬钳制；仅对 `StateMorph`（如展开箭头 `90°`/`180°`）及显式旋转类 `OneShot`（类型层保证单程有界：`IconMotionProfile::QuarterTurn` / `HalfTurn` / `Spin`）放行对应角度，**严禁**放宽全局角度上限或允许悬停无限循环。
- **标准按钮 `max_tier = M3` 与温和默认**：核心交互按钮槽位统一以 `max_tier = M3` 封顶；未命中 Rig 且走默认 `Lift` 时仍按 M2 克制幅度求值，而在命中 Tier B/C Rig、显式覆写 M3 `IconMotionProfile` 或传入 `IconSource::Rig(Arc<CustomIconRig>)` 时不被静态 M2 截断。高密度行内小按钮继续硬封顶 `M1`。
- **四态分层抑制**：`disabled == true` 100% 强制归零 M0（`transform_idx == 0`）；`read_only == true` 抑制本体交互（独立辅助按钮如 `CopyButton` 除外）；`selected`/`checked`/`expanded` 抑制重复悬停入场但保留 `Press` 与反向 `StateMorph`；所有非 M4 动效收敛后必须归零 `transform_idx == 0`，恢复 `IconFilterMode::Auto → Nearest` 1:1 物理像素锐利对齐。
- **三道纵深防线**：
  1. **编译期封顶与正交双挂点**：封闭枚举 `IconMotionTier` 与内部 `IconMotionSlot { max_tier }`；M0 槽位（`MenuItem` 前置图标、`Alert`、`Toast`、`ShellIconDesc`、`TitleBar` 关闭键等）在 Desc API 层零暴露动效字段；资产侧经 `IconSource::Rig(Arc<CustomIconRig>)` + `WidgetIcon::custom_rig(...)` 承载多部件自定义 Rig，控件槽位侧经 `IconMotionOverride::{Default, Disabled, Profile(IconMotionProfile), Preset(SemanticIconMotion)}` + `.with_icon_motion(...)` 覆写行为，保持 `unbound-anim` 纯 `Copy` 且依赖 DAG 严格无环。
  2. **运行期钳制**：求值入口强制按 `IconMotionTier` 与 `RotationExemption` 钳制位移/缩放/旋转/时长/过冲（含 `CustomIconRig` 每一子层），并在 `disabled` / `reduced_motion` / 策略关闭下短路归零。
  3. **门禁期守卫**：`just gate-check` 接入 `scripts/check_icon_motion_hygiene.py`（拦截硬编码毫秒时长、M0 锁死模块及混合模块内 M0 类型 `MenuItem`/`ShellIconDesc` 暴露 `icon_motion`/`.with_icon_motion` 或绑定非 M0 槽位、M4 绑定悬停触发及隐式 `MotionPolicy::default()`），叠加 `scripts/check_no_dot_stamping.py` 与 ADR-0025 恒定图元单测。

### 2. 三族互斥 ADT、`IconMotionProfile` 正交预设族、`MotionPolicy` 二分映射与并发预算（`unbound-anim`）

- **三族互斥代数数据类型 `IconMotionSpec`**（专职触发器与生命周期）：
  - `OneShot`：离散触发（`HoverEnter` / `HoverDwell` / `Press` / `Release` / `FocusVisible`），**已于 #2070 彻底移除 `OneShotPlayback::PingPong`（并精简冗余单变体枚举）**，在类型层保证全部 `OneShot` 均为单程 `0.0 -> 1.0` 有界播放并由资产自身闭式波形或非对称包络完成首尾归零；全部自闭环 Rig 与 Tier C 解析图标统一走单程 `EasingToken::Linear`，默认 `InterruptPolicy::FinishCurrent`，可选 `EnterDelayToken`（修复延迟倒挂：`ButtonLift` 使用 `Micro 24ms` 防扫过误触，`SubtlePress` 使用 `None 0ms` 零延迟响应）与懒比对 `CooldownToken`（`Press`/`Release`/`StateChange`/`FocusVisible` 豁免冷却），编译期禁止循环。
  - `StateMorph`：双向状态插值（`0.0 <-> 1.0`），已移除死字段 `easing` 与硬编码 `ωt = 7.4` 临界阻尼公式，改为显式 **`IconSpringProfile`** 双通道物理弹簧驱动（`SpatialStandard` $\zeta \approx 0.88$ 用于 M2 展开旋转、`SpatialExpressive` $\zeta \approx 0.72$ 用于 M3 排序/复制确认并按 `max_overshoot <= 8%` 放行合法几何过冲、`EffectsFast` $\zeta = 1.0$ 严格临界阻尼零过冲用于透明度/颜色与 `ReducedMotion` 降级）；默认 `InterruptPolicy::ReverseSmooth`，无 `Dwell`/`Cooldown`。
  - `AmbientLoop`：受控循环，周期字段独立使用 **`LoopCycleToken`**（`Standard 1200ms` / `Gentle 1500ms` / `SlowBreath 1800ms`），与离散 `DurationToken` 类型隔离以编译期杜绝 `OneShot` 误绑秒级循环；严格区分为 **`HoverDwellLoop`**（仅 M3 显式 opt-in，禁作内置控件默认；仅 `HoverDwell` 触发；硬停机封顶 `max_cycles <= 3` 或 `max_duration <= 3.0s`；离开/失焦/离屏/`disabled` 立即归零）与 **`ActiveStateLoop`**（仅 M4 真实进行态，禁悬停触发，失焦/最小化暂停）。
- **纯数据 `Copy` 通用几何预设族 `IconMotionProfile`**（与 `IconMotionSpec` 正交解耦）：
  - 覆盖 `Lift`（默认轻浮，M2 限额内温和微调至约 `-1.8dp, 1.07x`）、`Bounce`（弹性微弹）、`Spin { direction }`（单次 ±360° 旋转）、`HalfTurn { direction }`（±180°）、`QuarterTurn { direction }`（±90°）、`Wiggle`（阻尼摇摆）、`Nudge { direction }`（四向轻推）、`Flip { axis }`（水平/垂直镜像翻转）与 `PulseScale`（微脉冲缩放）。
  - 单调类预设（`Lift`/`Nudge`/`Flip`/`PulseScale`）采用单程自闭环非对称包络（前 ~35% 快速冲顶、后 ~65% 慢落回正，`p = 0.0 / 1.0` 严格恒等归零），不再依赖外部倒放；方向与轴向由 `RotationDirection`、`NudgeDirection` 与 `FlipAxis` 结构化表达，配合 `rotation_exemption()` 与 `default_spec()` 自动对接运行期旋转豁免与安全有界播放。
- **四级抢占优先级**：`HardSuppress > StateChange > Press/Release > HoverEnter/HoverDwell/FocusVisible`。
- **时间令牌二分与 `speed_scale` 解耦**：离散播放时长统一走 `ADR-0037` `DurationToken`（保留既有全部档位零破坏，新增 `Gentle 240ms`、`Moderate 320ms`、`Expressive 400ms`、`Long 480ms`），连续循环周期统一走 `LoopCycleToken`（均随 `policy.speed_scale` 等比缩放，支持 `0.05x` 慢放验收）；交互意图计时器（`EnterDelayToken`、`DwellToken`、`CooldownToken`、`LoopCapToken`）为独立常量令牌，不受 `speed_scale` 缩放，等待期仅报 `AnimationDemand::After(Duration)`（0 FPS）。
- **单窗口并发软上限**：`MAX_CONCURRENT_HOVER_ICONS = 4`（仅计入悬停触发的 `OneShot` 及收尾态，超限按 LRU 淘汰最旧槽位并 `SnapReset` 归零；`StateMorph` 与 M4 不计入）。
- **复用 `ADR-0123` 五分类零新开关**：悬停/驻留/循环归入 `MotionCategory::Decorative`，功能方向/结构状态过渡归入 `MotionCategory::Movement`；所有状态机强制显式传入 `MotionPolicy` 与 `MotionCategory`；`unbound-settings` 仅扩充 `Decorative` 副标题与 5 语言检索关键词，不新增第 6 分类或冗余开关。

### 3. Tier A / Tier B / Tier C 三层渲染梯队、`IconSource` 一等化与高上限 `CustomIconRig` DSL（`unbound-icons` / `unbound-widgets` / `unbound-ui`）

维持现行 `uber.vert` / `uber.frag` **0 行 GLSL 修改**与 ADR-0078 静态 R8/RGBA8 双图集管线，按几何自由度刚性三分并遵循“低梯队优先”：

- **Tier A（整体仿射 + 语义默认差异化）**：复用 `IconDrawCommand::transform_idx` + `GpuTransform`（置位 `TRANSFORM_ANIMATED_BIT`）+ `IconFilterMode::Auto`，覆盖全部 `IconSource`，零资产拆分。全部 179 个 `FluentIcon` 与 46 个 `DuotonePreset` 均内置零堆分配 `const fn default_motion_profile()`，在未命中专属 Rig 或降级至 M1/M2 时自动路由至贴合图标语义的 `IconMotionProfile`（如 `Refresh`/`RotateCw`→顺时针 `Spin`、`RotateCcw`→逆时针 `Spin`、`Undo`/`Redo`→`QuarterTurn`、`FlipHorizontal`/`PanelLeft`→`Flip`、`Arrow*`/`Play`→`Nudge`）。
- **Tier B（26 组内置多部件刚体拆层，覆盖 30 个 `FluentIcon` 与 13 个 `DuotonePreset` 变体，运动期 0 重光栅化）**：在 `IconLayer` 维护归一化动态刚体变换 `IconLayerTransform { translate, rotation_rad, scale_xy, pivot }`，严格与静态布局基线 `offset`/`scale` 分离（运动期严禁改动 `sub_rect`）。`IconEmitContext::resolve_commands` 接收 `&mut Vec<GpuTransform>`，动态层合成「父仿射 × 子层绕 `pivot` 局部仿射」压入变换表，静止帧直接继承 `cmd.transform_idx`。
  - 覆盖 26 组 `20×20` 光学对齐刚体 Rig：强化排序系列（`Sort` 双箭反向弹性错动、`SortAsc`/`SortDesc` 三条横杠拆层错拍微动）、既有核心（`Bell`、`Delete`/`Trash`、`Search`、`Settings`）及 19 组扩编（`Filter`、`Sliders`、`Group`、`Lock`、`Unlock`、`Shield`、`Fullscreen`/`Maximize`、`Minimize`/`FitToScreen`/`FullscreenExit`、`ZoomIn`、`ZoomOut`、`Volume`、`VolumeMute`、`Sun`、`Sparkles`、`Download`、`Upload`、`Pin`、`Cut`、`Layers`）。
- **Tier C（解析矢量形变，强制 Stable Shape）**：直连 `emit_animated_icon_source`，一次性清零 3 处历史违例（`CheckmarkDraw` 恒定 2 段 `curve_stroke`、`MenuToClose` 恒定 3 段 `curve_stroke`、`IconSource::Animated` 取消 `opacity <= 0.0` 早退改为透明占位）。覆盖 `Eye`/`EyeOff`（眨眼 + 斜杠双通道正交抢占）、`Copy`→`Check`、`Star`/`Heart`，并统一收编 `MenuToBack`/`MenuToClose`/`Spinner`/`RefreshSpin`/`SyncSpin`/`Pulse`。
- **`IconSource` 一等化（零兼容层擦除）**：
  - `IconSource::Duotone(DuotonePreset)`：取代早期立即擦除为匿名 `Layered` 的路径；静止态按双层 R8 展开并保留 `PRIMARY`/`ACCENT` 语义着色，运动期直查 `DuotonePreset::motion_rig()` / `DuotonePreset::default_motion_profile()`，确保 46 项双色预设自动继承对应多部件 Rig 与语义路由。
  - `IconSource::Rig(Arc<CustomIconRig>)` 与 `WidgetIcon::custom_rig(...)`：使自定义多部件 Rig 成为一等图标源，静止态按 `progress = 0.0` 求值，运动期经 `IconMotionController` 逐层求值并按槽位 `max_tier` 硬钳制。
- **高上限声明式 `CustomIconRig` DSL（零闭包、完整 `PartialEq`）**：
  - 8 种闭式有界 `RigWaveform`：`Linear`、`PingPong`、`DampedSwing`、`BackOut`、`Spring`、`SquashStretch`、`Pulse`、`FullSpin`。
  - 有界多段关键帧轨道 `RigKeyframe`（单层上限 `MAX_KEYFRAMES = 6`，单 Rig 上限 `MAX_LAYERS = 8`）：每帧声明归一化 `t ∈ [0.0, 1.0]`、`translate`、`rotation_rad`、`scale_xy`、`opacity_mul ∈ [0.0, 1.0]` 与段间 `EasingToken`（由 `unbound-icons` 轻量依赖 `unbound-anim` 实现零重复定义）；`opacity_mul` 直接乘入 `IconLayer::opacity`，0 行 GLSL / 0 重光栅化。
  - 提供链式 Builder API（`CustomIconRig::builder()` / `CustomIconRig::with_duration(DurationToken)` / `CustomIconRigLayer::from_path(...)` / `RigLayerMotion::new().with_keyframe(...)`）：可选 `preferred_duration: Option<DurationToken>` 默认 `None` 时回退 M3 新基线 `DurationToken::Expressive (400ms)` + 单程 `EasingToken::Linear`，显式指定时运行期仍强制经槽位 `max_tier.clamp_duration` 硬钳制；严格约束 `OneShot` 在 `p = 0.0 / 1.0` 归零恒等以恢复 `transform_idx == 0` 1:1 像素对齐。
  - `crates/unbound-ui` Facade 受限重导出声明式类型（`IconLayerTransform`、`CustomIconRig`、`CustomIconRigLayer`、`RigLayerMotion`、`RigKeyframe`、`RigLayerSample`、`RigWaveform`、`IconMotionProfile`、`RotationDirection`、`NudgeDirection`、`FlipAxis`、`RotationExemption`、`IconMotionOverride`、`IconMotionTier`、`SemanticIconMotion`），继续封闭 `IconMotionSlot` 构造器与 Tier C 底层原语。
- **全仓落地**：42 个统一管线控件全部接入槽位绑定，核心交互控件（`ButtonDesc`、`IconButtonDesc`、`ToggleButtonDesc`、`SplitButtonDesc`、`AppBarButtonDesc`、`ToolbarItem`、`NavItem`）统一暴露 `icon_motion: IconMotionOverride` 与 `.with_icon_motion(...)`；清偿 `PasswordBox`、`ColumnHeaderBar` 与 `SettingsExpander` 3 项标杆债务；其余 22 个手绘债务控件维持等价 M0 并留作独立债单。

### 4. `AppRuntime` 稀疏托管、双表 `diff_primitives_with_damage` 与 0-FPS 休眠契约（`unbound-app` / `unbound-widgets`）

- **稀疏托管控制器 `IconMotionController`**：挂于 `AppRuntime`，以 `(owner_node_key: u64, slot_id: u32)` 为主键、支持显式 `trigger_node_key: Option<u64>` 路由复合子热区，零侵入 67 控件 `State` 与 `UiWidget::tick` 签名。
- **单趟指令改写与静止零开销**：`IconDrawCommand` 携带轻量 `Copy` 字段 `motion_slot: Option<IconMotionBinding>`；在 `resolve_widget_output_icons` 入口单趟调用 `IconMotionController::apply_to_commands`，静止/抑制态 O(1) 跳过（0 堆分配、0 `GpuTransform` 条目、`transform_idx == 0`）。
- **双表变换脏区比对（根治整屏重绘漏洞）**：将 `transforms_changed` 从 `structure_changed` 解耦（仅 `clips_changed`、图元数变化或 `force_rebuild` 置位 `structure_changed`）；扩展 `diff_primitives_with_damage` 同时接收 `previous_transforms` 与 `current_transforms`，对任意变换变化的图元分别按旧/新变换表求 `old_rect.union(new_rect)`（含四顶点仿射外扩 AABB、阴影出血与裁剪），使 Tier A/B 与 `CustomIconRig` 动画稳定命中 Tier 1 `ZeroLayout` + ~24×24px GPU Damage 局部重绘且零残影；Tier C 继续直通 CPU Tier 2 DirectPatch。
- **0-FPS 休眠与纪元 GC**：`has_continuous_animations()` 仅在连续播放期置位，`next_discrete_wake_in()` 仅在 `PendingDelay`/`PendingDwell` 返回 `AnimationDemand::After`；收敛末帧标 `DirtyFlags::PAINT` 输出 `transform_idx == 0` 后即刻归零休眠；`WindowFocused(false)` / `WindowMinimized(true)` 广播 `HardSuppress`；每帧首尾执行 `begin_frame(frame)` / `gc_unseen(frame)` 精准回收卸载或离屏节点及其并发槽位。

## Rejected Alternatives

1. **按控件整体一刀切定级或给菜单/列表实体图标默认 M1**：复合控件同时包含名词实体与动词按钮，一刀切会引发列表扫屏闪烁或抹杀展开指示器反馈。
2. **平铺布尔/枚举笛卡尔积配置、向业务公开原始 `IconMotionSpec` 或新增第 6 个 `MotionCategory` 开关**：笛卡尔积与裸 `IconMotionSpec` 会合法化 `M4 + Hover` 等非法组合；新增第 6 分类违背 `ADR-0123` 精简设置导航原则。
3. **保持旧布尔旋转限制或全局放宽 M2/M3 旋转上限至 360°**：前者静默截断 `Spin`/`QuarterTurn`/`HalfTurn` 语义，后者破坏普通 `Wiggle`/`Tilt` 的防失控钳制；结构化 `RotationExemption` 精准隔离豁免边界。
4. **在 `CustomIconRig` 引入 `Arc<dyn Fn(f32)>` 闭包回调，或将 `Arc<CustomIconRig>` 塞入 `IconMotionOverride`**：闭包破坏 `PartialEq` 与双表局部脏区 diff 并丧失静态可审计性；将 `Arc<CustomIconRig>` 塞入 `unbound_anim::IconMotionOverride` 会破坏 `IconMotionBinding: Copy` 并反转 `unbound-anim` / `unbound-icons` 依赖方向。
5. **保留 `IconSource::duotone` 立即擦除为匿名 `Layered`**：丢失 `DuotonePreset` 身份，导致双色图标无法自动复用 Tier B Rig 与语义路由，且遗留兼容层冗余。
6. **保留 `transforms_changed` 触发整屏重绘，或强行将动态变换塞入 Tier 2 DirectPatch**：前者破坏 GPU Damage Ring 局部重绘契约，后者引入复杂的变换槽位碎片管理；双表 `diff_primitives_with_damage` 简洁且同时惠及 `ADR-0129` FLIP 等全部 `GpuTransform` 动画。
7. **保留 `OneShotPlayback::PingPong` 兼容层**：自闭环波形与外部 `PingPong` 叠加是“2 倍频双闪抽搐”的头号根因；全仓与下游业务应用已零引用 `PingPong`，直接从类型层彻底移除可永久根治误用且零历史包袱。
8. **将 `Hover`/`Press` 全链路重构为 4 态实时持续弹簧，或新建独立 `IconDurationToken` / 将秒级循环塞入 `DurationToken`**：4 态持续弹簧与 Tier B 闭式波形及 `CustomIconRig` 多段关键帧的时间进度模型存在双模型割裂并扩大状态体积，性价比远低于“`StateMorph` 双通道弹簧 + `OneShot` 非对称包络”；新建独立时长枚举割裂 `ADR-0037`，而把 1.2s+ 循环塞入 `DurationToken` 则丧失编译期拦截 `OneShot` 误绑秒级循环的能力。

## Consequences

- **正面收益**：
  - 全仓 42 个统一管线控件、179 个 `FluentIcon`、46 个 `DuotonePreset` 与业务自定义 `CustomIconRig` 在零侵入控件 `State`、0 行 GLSL 修改与 0 次运动期重光栅化前提下获得克制且语义差异化的 Fluent 2 图标交互微动效，并在静止与防抖等待期严格维持 0-FPS 休眠与 1:1 物理像素锐利对齐。
  - 双表 `diff_primitives_with_damage` 根治了变换动画触发整屏重绘的历史缺口，Tier A/B 与 `CustomIconRig` 命中 ~24×24px 局部脏区、Tier C 命中 CPU Tier 2 DirectPatch。
  - `apps/showcase` `Icons` 页「Icon Motion」专题区提供了覆盖 Tier A 预设族、26 组 Tier B Rig（含强化排序）、一等 `DuotonePreset` 双色动效、`CustomIconRig` 关键帧/不透明度样例、50 行防扫过压测与 F12 脏区可视化的端到端验收闭环。
- **权衡与后续**：
  - 全仓剩余 22 个手绘几何/符号债务控件本批维持等价 M0，待后续按独立债单逐步迁入统一 `IconDrawCommand` 管线即可自动继承本架构全部能力。
