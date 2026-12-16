# ADR 0134：图标交互微动效分级克制体系、三层渲染梯队与稀疏托管局部重绘架构

- **Status**: accepted
- **关联议题**：#1918（主 Spec）、#1919、#1920、#1921、#1922、#1923、#1924、#1925；前置调研与裁决：#1908–#1917
- **演进关系**：承接 `ADR-0025`（24 态恒定图元 Stable Shape 不变量）、`ADR-0037`（两级动效令牌）、`ADR-0078`（统一图标管线与物理像素 R8/RGBA8 双图集）、`ADR-0107`（Tier 2 装饰动画保活与 0-FPS 休眠）、`ADR-0120`（统一图集打包与防渗色治理）、`ADR-0123`（五分类显式 `MotionPolicy` 治理与零隐式默认入口）与 `ADR-0129`（`AppRuntime` 稀疏托管状态机范式）。

## Context

`unbound-ui` 面向高信息密度的专业桌面工具与多媒体/3D 工作台，全仓包含 67 个含图标控件模块（涵盖 10 大交互角色）。在引入图标悬停与交互微动效之前，架构存在四类核心矛盾：

1. **视觉克制与高密度防扫过缺位**：若无框架级分级约束，高密度文件列表、菜单项、标签页与通知徽章极易在鼠标高速纵扫时产生大片“鬼畜”闪烁；反之若一刀切禁动，又无法为密码框小眼睛、列头排序双箭头、复制确认等强语义入口提供直觉反馈。
2. **多维触发组合爆炸与策略漂移风险**：悬停入场、驻留循环、按压、状态翻转与业务加载进行态语义迥异；若以笛卡尔积平铺字段，会合法化 `Press + Dwell`、`Hover + ActiveLoop` 等非法组合，且容易绕过 `ADR-0123` 五分类与 `reduced_motion` 降级契约。
3. **专属定制动画的渲染成本与历史 Stable Shape 债务**：多部件刚体动画若在运动期改动光栅尺寸会导致图集键爆炸与 CPU 重光栅化；既有解析矢量预设（`CheckmarkDraw`、`MenuToClose`、`opacity <= 0.0` 早退）存在图元数随进度跳变的历史违例，且 `PasswordBox`、`ColumnHeaderBar`、`SettingsExpander` 仍残留手绘几何或静态硬切债务。
4. **局部重绘退化与全仓 67 控件零侵入托管缺口**：既有 `structure_changed` 将 `transforms_changed` 与 `clips_changed` 耦合，导致任意 `GpuTransform` 动画退化为 `damage: None` 整屏重绘；同时 `WidgetInputEvent` 缺乏 `PointerEnter`/`PointerLeave` 且 `UiWidget::tick` 不接收 `ControlState`，逐个改造 67 个控件状态机成本高且无法在全局强制实施同屏并发预算。

## Decision

### 1. M0–M4 五级克制矩阵、四态抑制与三道框架级防线（`unbound-anim` / `scripts/check_icon_motion_hygiene.py`）

确立与 `ADR-0078` / `docs/icon-style-guide.md` T0–T4 色彩克制同构的「按图标槽位语义角色独立定级」体系，全局遵循优先级链：`禁用/只读抑制 > 静态信息/警报保护 > 高密度重复降阶 > 交互入口赋能`。

| 档位 | 语义定位 | 量化硬上限（运行期硬钳制） | 典型槽位 |
| :--- | :--- | :--- | :--- |
| **M0（静默禁动）** | 名词实体、静态状态、窗口/弹窗关闭、所有 `disabled` | 位移 `0dp`、缩放 `1.0x`、旋转 `0°`、`DurationToken::Instant (0ms)` | `TreeRowIcon`、文件/文档实体图标、`Alert`/`Toast` 严重级别图标、`TitleBar`/`Dock`/弹窗关闭 `×`、`MenuItem` 前置图标、无宿主语义原语图标 |
| **M1（极微触感）** | 高密度重复行内独立可交互小按钮硬封顶 | 位移 `<= 1.0dp`、缩放 `0.95..=1.04`、旋转 `0°`、`<= Quick (90ms)`、**零过冲** | 虚拟列表/表格行尾操作按钮（叠加 `EnterDelayToken::Intent = 40ms`）、标签页关闭 `×`、菜单独立快捷操作、列头过滤箭头 |
| **M2（克制交互入口）** | 标准功能入口默认档位 | 位移 `<= 2.0dp`、缩放 `0.92..=1.08`、微旋 `<= 12°`（`StateMorph` `90°/180°` 豁免）、`Quick (90ms)..=Short (120ms)`（展开旋转 `<= Medium (180ms)`）、**零过冲** | `Button`/`ToggleButton`/`SplitButton`/`AppBarButton`/`Toolbar` 主按钮、顶层导航控制按钮、`SettingsExpander`/`TreeView` 展开箭头、输入框内嵌可点击按钮 |
| **M3（专属语义动效）** | 强语义多部件刚体/矢量形变或显式 opt-in 驻留循环 | 多部件位移 `<= 2.5dp`、局部旋转 `<= 25°`、路径形变 `progress ∈ [0, 1]`、`Short (120ms)..=Medium (180ms)`、阻尼过冲 **`<= 8%`** | 首批 8 个核心 Rig（`Sort`、`Bell`、`Delete`、`Search`、`Settings`、`Eye`/`EyeOff`、`Copy`→`Check`、`Star`/`Heart`）与受控 `HoverDwellLoop` |
| **M4（持续进行态 / Hero）** | 真实业务进行态或 `>= 48dp` 焦点区（显式 opt-in） | 周期 `1.0–1.5s`，支持无界 `ActiveStateLoop`，**严禁绑定悬停触发**，离屏/失焦暂停 | `Spinner`、`RefreshSpin`、`SyncSpin`、`UpdateStatusBadge::Downloading` |

- **四态分层抑制**：`disabled == true` 100% 强制归零 M0（`transform_idx == 0`）；`read_only == true` 抑制本体交互（独立辅助按钮如 `CopyButton` 除外）；`selected`/`checked`/`expanded` 抑制重复悬停入场但保留 `Press` 与反向 `StateMorph`；所有非 M4 动效收敛后必须归零 `transform_idx == 0`，恢复 `IconFilterMode::Auto → Nearest` 1:1 物理像素锐利对齐。
- **三道纵深防线**：
  1. **编译期封顶**：封闭枚举 `IconMotionTier` 与内部 `IconMotionSlot { max_tier }`；M0 槽位在 Desc API 层不暴露动效配置；可交互控件仅暴露收窄的 `IconMotionOverride::{Default, Disabled, Preset(SemanticIconMotion)}`，超档预设自动裁切。
  2. **运行期钳制**：求值入口强制按 `IconMotionTier` 钳制幅度/时长/过冲，并在 `disabled` / `reduced_motion` / 策略关闭下短路归零。
  3. **门禁期守卫**：`just gate-check` 接入 `scripts/check_icon_motion_hygiene.py`（拦截硬编码毫秒时长、M0 锁死模块误绑动效、M4 绑定悬停触发及隐式 `MotionPolicy::default()`），叠加 `scripts/check_no_dot_stamping.py` 与 ADR-0025 恒定图元单测。

### 2. 三族互斥 ADT、`MotionPolicy` 二分映射与并发预算（`unbound-anim`）

- **三族互斥代数数据类型 `IconMotionSpec`**：
  - `OneShot`：离散触发（`HoverEnter` / `HoverDwell` / `Press` / `Release` / `FocusVisible`），仅允许 `PlayOnce` / `PingPong`，默认 `InterruptPolicy::FinishCurrent`，可选 `EnterDelayToken` 与懒比对 `CooldownToken`（`Press`/`Release`/`StateChange`/`FocusVisible` 豁免冷却），编译期禁止循环。
  - `StateMorph`：双向状态插值（`0.0 <-> 1.0`），默认 `InterruptPolicy::ReverseSmooth`，无 `Dwell`/`Cooldown`。
  - `AmbientLoop`：受控循环，严格区分为 **`HoverDwellLoop`**（仅 M3 显式 opt-in，禁作内置控件默认；仅 `HoverDwell` 触发；硬停机封顶 `max_cycles <= 3` 或 `max_duration <= 3.0s`；离开/失焦/离屏/`disabled` 立即归零）与 **`ActiveStateLoop`**（仅 M4 真实进行态，禁悬停触发，失焦/最小化暂停）。
- **四级抢占优先级**：`HardSuppress > StateChange > Press/Release > HoverEnter/HoverDwell/FocusVisible`。
- **时间令牌二分与 `speed_scale` 解耦**：播放时长统一走 `ADR-0037` `DurationToken`（随 `policy.speed_scale` 等比缩放，支持 `0.05x` 慢放验收）；交互意图计时器（`EnterDelayToken`、`DwellToken`、`CooldownToken`、`LoopCapToken`）为独立常量令牌，不受 `speed_scale` 缩放，等待期仅报 `AnimationDemand::After(Duration)`（0 FPS）。
- **单窗口并发软上限**：`MAX_CONCURRENT_HOVER_ICONS = 4`（仅计入悬停触发的 `OneShot` 及收尾态，超限按 LRU 淘汰最旧槽位并 `SnapReset` 归零；`StateMorph` 与 M4 不计入）。
- **复用 `ADR-0123` 五分类零新开关**：悬停/驻留/循环归入 `MotionCategory::Decorative`，功能方向/结构状态过渡归入 `MotionCategory::Movement`；所有状态机强制显式传入 `MotionPolicy` 与 `MotionCategory`；`unbound-settings` 仅扩充 `Decorative` 副标题与 5 语言检索关键词，不新增第 6 分类或冗余开关。

### 3. Tier A / Tier B / Tier C 三层渲染梯队（0 行 GLSL 改动）与标杆清债（`unbound-icons` / `unbound-widgets` / `unbound-ui`）

维持现行 `uber.vert` / `uber.frag` **0 行 GLSL 修改**与 ADR-0078 静态 R8/RGBA8 双图集管线，按几何自由度刚性三分并遵循“低梯队优先”：

- **Tier A（整体仿射，默认兜底）**：复用 `IconDrawCommand::transform_idx` + `GpuTransform`（置位 `TRANSFORM_ANIMATED_BIT`）+ `IconFilterMode::Auto`，覆盖全部 8 大 `IconSource`，零资产拆分。
- **Tier B（多部件刚体拆层，运动期 0 重光栅化）**：在 `IconLayer` 新增归一化动态刚体变换 `IconLayerTransform { translate, rotation_rad, scale_xy, pivot }`，严格与静态布局基线 `offset`/`scale` 分离（运动期严禁改动 `sub_rect`）。`IconEmitContext::resolve_commands` 接收 `&mut Vec<GpuTransform>`，动态层合成「父仿射 × 子层绕 `pivot` 局部仿射」压入变换表，静止帧直接继承 `cmd.transform_idx`。覆盖首批 5 个 `20×20` 刚体 Rig：`Sort`/`SortAsc`/`SortDesc`、`Bell`、`Delete`/`Trash`、`Search`、`Settings`。
- **Tier C（解析矢量形变，强制 Stable Shape）**：直连 `emit_animated_icon_source`，一次性清零 3 处历史违例（`CheckmarkDraw` 恒定 2 段 `curve_stroke`、`MenuToClose` 恒定 3 段 `curve_stroke`、`IconSource::Animated` 取消 `opacity <= 0.0` 早退改为透明占位）。覆盖首批 3 个新增/升级 Rig：`Eye`/`EyeOff`（眨眼 + 斜杠双通道正交抢占）、`Copy`→`Check`、`Star`/`Heart`，并统一收编既有 `MenuToBack`/`MenuToClose`/`Spinner`/`RefreshSpin`/`SyncSpin`。
- **轻量查询与受限 Facade**：`FluentIcon` 保持纯 `Copy`，经 `FluentIcon::motion_rig() -> Option<IconMotionRig>` 零分配查询并在槽位 `< M3` 时自动降级 Tier A；`crates/unbound-ui` 仅重导出声明式 Tier B 与覆写类型（`IconLayerTransform`、`CustomIconRig`、`CustomIconRigLayer`、`RigLayerMotion`、`RigWaveform`、`IconMotionOverride`、`IconMotionTier`、`SemanticIconMotion`），封闭 `IconMotionSlot` 构造器与 Tier C 底层原语。
- **首批全仓落地**：42 个统一管线控件全部接入槽位绑定，并清偿 `PasswordBox`（独立 `password_eye_node` 子热区 + Tier C 眨眼/斜杠双通道）、`ColumnHeaderBar`（恒定 `Sort` 双箭头透明占位 + 悬停淡入错动 + 升降序 `StateMorph`）与 `SettingsExpander`（180° `StateMorph` 旋转替换硬切）3 项标杆债务；其余 22 个手绘债务控件维持等价 M0 并留作独立债单。

### 4. `AppRuntime` 稀疏托管、双表 `diff_primitives_with_damage` 与 0-FPS 休眠契约（`unbound-app` / `unbound-widgets`）

- **稀疏托管控制器 `IconMotionController`**：挂于 `AppRuntime`，以 `(owner_node_key: u64, slot_id: u32)` 为主键、支持显式 `trigger_node_key: Option<u64>` 路由复合子热区，零侵入 67 控件 `State` 与 `UiWidget::tick` 签名。
- **单趟指令改写与静止零开销**：`IconDrawCommand` 新增轻量 `Copy` 字段 `motion_slot: Option<IconMotionBinding>`；在 `resolve_widget_output_icons` 入口单趟调用 `IconMotionController::apply_to_commands`，静止/抑制态 O(1) 跳过（0 堆分配、0 `GpuTransform` 条目、`transform_idx == 0`）。
- **双表变换脏区比对（根治整屏重绘漏洞）**：将 `transforms_changed` 从 `structure_changed` 解耦（仅 `clips_changed`、图元数变化或 `force_rebuild` 置位 `structure_changed`）；扩展 `diff_primitives_with_damage` 同时接收 `previous_transforms` 与 `current_transforms`，对任意变换变化的图元分别按旧/新变换表求 `old_rect.union(new_rect)`（含四顶点仿射外扩 AABB、阴影出血与裁剪），使 Tier A/B 动画稳定命中 Tier 1 `ZeroLayout` + ~24×24px GPU Damage 局部重绘且零残影；Tier C 继续直通 CPU Tier 2 DirectPatch。
- **0-FPS 休眠与纪元 GC**：`has_continuous_animations()` 仅在连续播放期置位，`next_discrete_wake_in()` 仅在 `PendingDelay`/`PendingDwell` 返回 `AnimationDemand::After`；收敛末帧标 `DirtyFlags::PAINT` 输出 `transform_idx == 0` 后即刻归零休眠；`WindowFocused(false)` / `WindowMinimized(true)` 广播 `HardSuppress`；每帧首尾执行 `begin_frame(frame)` / `gc_unseen(frame)` 精准回收卸载或离屏节点及其并发槽位。

## Rejected Alternatives

1. **按控件整体一刀切定级或给菜单/列表实体图标默认 M1**：复合控件同时包含名词实体与动词按钮，一刀切会引发列表扫屏闪烁或抹杀展开指示器反馈。
2. **平铺布尔/枚举笛卡尔积配置或新增第 6 个 `MotionCategory` 设置开关**：笛卡尔积会合法化非法触发组合；新增第 6 分类违背 `ADR-0123` 精简设置导航原则并制造双套策略入口。
3. **重构为运行时 SVG DOM 动画树或将全部 M3 图标走 Tier C 解析重绘**：破坏 `ADR-0078` 静态双图集管线与 Fluent 20×20 光学精度，显著推高渲染与维护成本。
4. **扩展 `UiWidget::tick` 由 67 个控件各自维护状态机**：侵入范围极大，无法在单一收敛点强约束每窗 `MAX_CONCURRENT_HOVER_ICONS = 4` 并发预算与全局失焦 `HardSuppress`。
5. **保留 `transforms_changed` 触发整屏重绘，或强行将动态变换塞入 Tier 2 DirectPatch**：前者破坏 GPU Damage Ring 局部重绘契约，后者引入复杂的变换槽位碎片管理；双表 `diff_primitives_with_damage` 简洁且同时惠及 `ADR-0129` FLIP 等全部 `GpuTransform` 动画。

## Consequences

- **正面收益**：
  - 全仓 42 个统一管线控件与 3 个标杆清债控件在零侵入控件 `State`、0 行 GLSL 修改的前提下获得克制一致的 Fluent 2 图标交互微动效，并在静止与防抖等待期严格维持 0-FPS 休眠与 1:1 物理像素锐利对齐。
  - 双表 `diff_primitives_with_damage` 根治了变换动画触发整屏重绘的历史缺口，Tier A/B 命中 ~24×24px 局部脏区、Tier C 命中 CPU Tier 2 DirectPatch。
  - `apps/showcase` `Icons` 页「Icon Motion」专题区与 `.github/visual-manifest.toml` 双场景提供了端到端慢放（`1.0x/0.25x/0.05x`）、50 行防扫过压测、无障碍降级与 F12 脏区可视化验收闭环。
- **权衡与后续**：
  - 全仓剩余 22 个手绘几何/符号债务控件本批维持等价 M0，待后续按独立债单逐步迁入统一 `IconDrawCommand` 管线即可自动继承本架构全部能力。
