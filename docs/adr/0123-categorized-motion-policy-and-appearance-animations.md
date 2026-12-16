# ADR 0123：五分类动效策略模型、运行时单一注入闭环与外观「动画」折叠块

**Status**: accepted (amended by #1825 / #1826 / #1829 / #1885)

- **关联议题**：#1630（四分类初版）、#1631–#1634；#1825（五分类修订与集合布局过渡主 Spec）、#1826、#1829；2026-12-16 演进收紧：#1885（主 Spec）、#1886、#1888
- **演进关系**：演进 `ADR-0037`（两级动效令牌与 `MotionPolicy`）、`ADR-0079`（模块化 Win11 设置系统）、`ADR-0107`（Tier 2 装饰动画保活），并与 `ADR-0129`（集合布局过渡 FLIP 与声明式对称可折叠面板托管架构）协同；持久化契约遵循 `ADR-0062`

## Context

1. **动效治理粒度不足**：此前 `MotionPolicy` 仅包含全局 `reduced_motion: bool` 与 `speed_scale: f32`，`smooth_scrolling: bool` 孤悬于 `MotionSettings` 之外，导致无法在不关闭柔和淡变与滚动惯性的前提下单独关闭空间位移，也无法单独停用加载环/骨架屏等装饰性连续保活循环。
2. **开关与速度语义耦合**：速度预设包含 `0.0x Off`，将“开关状态”和“播放倍速”混为一谈；同时部分宿主手动翻译 `MotionSettings` 到 `MotionPolicy` 时易遗漏 `smooth_scrolling` 或每帧无条件覆写 OS 减弱动态效果标志。
3. **设置导航冗余**：独立 `BuiltinSettingsModule::Motion` 占用侧栏一级入口，与「外观（Appearance）」模块内的主题、强调色与圆角系统割裂，且在同页聚合型设置界面中易产生重复入口。
4. **集合重排过渡独立治理需求（#1825 修订）**：集合排序、过滤与实时搜索触发的 FLIP 布局过渡同时包含位置/尺寸插值与新进/退场淡变；若将其塞入 `Decorative` 会导致用户关闭列表重排动画时连带停用骨架屏与加载环，若拆跨 `Movement` + `SurfaceFade` 两开关又会造成“只淡不移”视觉割裂，因此需在正交分类中新增独立的第五分类 `LayoutTransition`。
5. **旧无分类接口与隐式默认策略逃生通道（#1885 收紧）**：分类动效模型落地后，若仍保留无分类的旧版 `MotionPolicy` 方法、`pub Spring::step` / `Spring2::step` 裸步进入口、`MotionPolicy: Default` 以及隐式回退 `MotionPolicy::normal()` 的控件/主题包装方法，新代码仍可能在不知情的情况下绕过五分类治理与减弱动效契约。

## Decision

1. **五分类正交动效体系（`unbound-anim::MotionCategory`）**
   - `Movement`：空间位移与转场（页面滑动/入场/下钻、声明式可折叠分栏/侧栏、托管 `Drawer`、`SettingsExpander`、导航轨/标签指示条弹簧、树形箭头旋转与子树展开折叠、避让位移、跨窗停靠预览、2D 视口过渡、瞬态下拉弹层与右键级联子菜单 `PopupSlide` / `MotionToken::PopupSlideEnter`）。
   - `SurfaceFade`：显隐与材质过渡（Toast、缩放 OSD、闲置自动隐藏 HUD、透明图层交叉淡变、树形子树与懒加载骨架淡变、启动页淡出、主题 Oklab LUT 颜色过渡、后景材质叠化）。
   - `Scrolling`：平滑滚动与惯性（`ScrollState` 平滑滚动、惯性甩动、滚动条显隐过渡）。
   - `Decorative`：装饰与循环动效（骨架屏扫光、加载环、不确定进度条、动态矢量图标）。关闭时严格遵守 `ADR-0107` 停止 Tier 2 连续保活并降级为静态呈现，不得隐藏控件本身。
   - `LayoutTransition`：集合布局重排过渡（排序、过滤、搜索触发的 FLIP 位置/尺寸逆变换插值及关联新进/退场 Ghost 淡变，详见 `ADR-0129`）。单开关统一治理同一过渡内的位移、尺寸与淡变，默认 `enabled = true`。

2. **开关与速度解耦、定长 `Copy` 策略与非乘法覆写**
   - `MotionPolicy` 持有 `{ enabled: bool, reduced_motion: bool, speed_scale: f32, categories: [CategoryMotionPolicy; 5] }`，保持 `Copy` 零堆分配，适配 `UiWidget::tick(..., policy: MotionPolicy)`。
   - 合成规则：
     - `effective_enabled(cat) = !self.reduced_motion && self.enabled && self.category(cat).enabled`；
     - `should_snap_for(cat, essential)`：当 `self.enabled == false` 或 `self.category(cat).enabled == false` 时恒返回 `true`（用户显式关闭总开关或分类开关时 100% 瞬切，不豁免）；仅当 `reduced_motion == true` 且总开关及分类开关均开启时，`essential == true` 允许保留必要非空间淡变。
   - **非乘法覆写**：配置层各分类速度为 `Option<f32>`（`None` 跟随全局默认 `animation_speed`，`Some(v)` 直接覆写并钳制至 `[MIN_SPEED_SCALE, MAX_SPEED_SCALE]`），不做乘法叠加；UI 预设档位统一为 `[0.5x, 0.75x, 1.0x, 1.25x, 1.5x, 2.0x]`，彻底废弃 `0.0x Off`。

3. **运行时单一注入闭环与向后兼容持久化**
   - `unbound-theme::MotionSettings::resolve_policy(&self, os_reduced_motion: bool) -> MotionPolicy` 作为唯一策略解析入口；
   - `unbound-app::AppContext::apply_motion_settings(&mut self, settings: &MotionSettings)` 作为唯一运行时注入入口（并由 `AppRuntime` / `MultiWindowCoordinator` 代理），移除 `AppContext.smooth_scrolling` 独立字段；
   - `MotionSettings` 通过 `#[serde(from = "MotionSettingsWire")]` 保持对旧版 JSON 的零损兼容（缺少 `enabled` 且 `animation_speed <= 0.01` 自动迁移为 `enabled = false, animation_speed = 1.0`；旧顶级 `smooth_scrolling` 自动迁移至 `categories.scrolling.enabled`；旧版四分类配置缺失 `layout_transition` 字段时自动默认迁移为 `enabled = true, speed_scale = None`）。

4. **设置模块收口与外观「动画」折叠块（`unbound-settings`）**
   - 彻底移除 `BuiltinSettingsModule::Motion`，内置模块由 8 个精简为 7 个（`Appearance`、`Background`、`Display`、`Language`、`Network`、`Updates`、`PromptsAndBehavior`）。
   - 在 `Appearance` 内提供与「强调色」「圆角系统」同级的 `SettingsExpander`「动画（Animations）」（`SETTINGS_EXPANDER_ANIMATIONS_KEY`，`section_id = "appearance.animations"`）：
     - `70px` 头卡（L3 单色 `FluentIcon::Sparkles`、动态状态副标题、右侧内联动画总开关 `ToggleSwitch`）；
     - `1px` 全宽分隔线 + 7 条 `50px` 子行（减弱动态效果 `Select`、默认动画速度 `Select`、5 分类 `[速度 Select] + 8px + [ToggleSwitch]` 复合行）；
     - **防锁死禁用矩阵**：总开关关禁用 1–7 行；总开关开且减弱动态生效时**第 1 行「减弱动态效果」保持可用**，仅禁用 2–7 行并在副标题说明原因；单分类关仅禁用该行速度 `Select`。
   - `SettingsSearchIndex` 索引全部动效与五分类（含列表/集合重排过渡）中英文关键词，命中后自动路由至 `Appearance` 并展开高亮 `appearance.animations` 与目标子行。

5. **编译期强制显式传入 `MotionCategory` 与 `MotionPolicy`（零兼容层收紧，Spec #1885 / #1886 / #1888）**
   - **清除无分类 `MotionPolicy` 方法与 `Default` 逃生口**：直接移除 `MotionPolicy::{should_snap, effective_duration, effective_duration_with_essential, effective_dt}`、`DurationToken::effective_secs`、`Channel::category` 与 `impl Default for MotionPolicy`，调用方必须显式声明 `MotionCategory`（`should_snap_for` / `effective_duration_for` / `effective_dt_for`）或通过 `MotionPolicy::normal()` / 运行时注入显式构造策略。
   - **收窄裸弹簧步进入口**：将 `Spring::step` 与 `Spring2::step` 收窄为 `pub(crate)`，删除 `Spring::step_with_policy` / `Spring2::step_with_policy`，对外仅暴露显式接收 `(dt, policy, category)` 的 `step_with_category` 及其语义化高层原语；全仓零兼容壳。
   - **移除隐式 `MotionPolicy::normal()` 控件与主题包装**：清理隐式吞掉策略参数的旧版 `advance` / `tick` / `step` 包装入口（涵盖 `AccordionState`、`AvoidanceRectAnimator`、`CollapsibleState`、`ProgressState`、`ScrollState`、`SmoothWheelHandler`、`SkeletonState`、`LoadingGateState`、`TreeViewState`、`ThemeTransition`、`ViewportCamera2D`、`TableState`、`TextAreaState`），所有外部步进调用点必须显式传入 `MotionPolicy`。
   - **多分类正交降级典范（`TreeView`）**：`TreeView` 同时消费 `Movement`（箭头旋转 + 子树高度揭示与兄弟让位）、`SurfaceFade`（子树淡入与懒加载骨架 CrossFade）与 `Decorative`（骨架扫光流光），三类策略严格正交：单独关闭 `Movement` 时保留 `SurfaceFade` 淡入，单独关闭 `SurfaceFade` 时保留 `Movement` 位移，单独关闭 `Decorative` 时骨架静止呈现并停掉 Tier 2 连续保活。

## Consequences

- 全部动效原语（`Tween`、`Spring`/`Animator`、`ScrollState`、主题过渡、FLIP 集合布局过渡、声明式可折叠面板、托管 `Drawer`、Toast/OSD/Splash/Accordion/Collapsible/SettingsExpander/`TreeView`）统一按显式五分类 `MotionCategory` 与 `MotionPolicy` 消费策略，任何漏传策略或未分类动效在编译期即被拦截。
- 宿主应用只需调用 `AppContext::apply_motion_settings` 即可完成全系统（含平滑滚动与五分类策略）同步，不再需要手写策略翻译或维护独立 `smooth_scrolling` 状态。
- 废弃 `BuiltinSettingsModule::Motion`、`MotionSettings::smooth_scrolling()` 与全部无分类/隐式默认策略包装接口，避免双套入口、冗余导航与策略漂移。
