# ADR 0123：四分类动效策略模型、运行时单一注入闭环与外观「动画」折叠块

**Status**: accepted

- **关联议题**：#1630（主 Spec）、#1631、#1632、#1633、#1634
- **演进关系**：演进 `ADR-0037`（两级动效令牌与 `MotionPolicy`）、`ADR-0079`（模块化 Win11 设置系统）、`ADR-0107`（Tier 2 装饰动画保活）；持久化契约遵循 `ADR-0062`

## Context

1. **动效治理粒度不足**：此前 `MotionPolicy` 仅包含全局 `reduced_motion: bool` 与 `speed_scale: f32`，`smooth_scrolling: bool` 孤悬于 `MotionSettings` 之外，导致无法在不关闭柔和淡变与滚动惯性的前提下单独关闭空间位移，也无法单独停用加载环/骨架屏等装饰性连续保活循环。
2. **开关与速度语义耦合**：速度预设包含 `0.0x Off`，将“开关状态”和“播放倍速”混为一谈；同时部分宿主手动翻译 `MotionSettings` 到 `MotionPolicy` 时易遗漏 `smooth_scrolling` 或每帧无条件覆写 OS 减弱动态效果标志。
3. **设置导航冗余**：独立 `BuiltinSettingsModule::Motion` 占用侧栏一级入口，与「外观（Appearance）」模块内的主题、强调色与圆角系统割裂，且在同页聚合型设置界面中易产生重复入口。

## Decision

1. **四分类正交动效体系（`unbound-anim::MotionCategory`）**
   - `Movement`：空间位移与转场（页面滑动/入场/下钻、折叠面板与 `SettingsExpander`、导航轨/标签指示条弹簧、树形箭头旋转、避让位移、跨窗停靠预览、2D 视口过渡）。
   - `SurfaceFade`：显隐与材质过渡（Toast、缩放 OSD、闲置自动隐藏 HUD、透明图层交叉淡变、启动页淡出、主题 Oklab LUT 颜色过渡、后景材质叠化）。
   - `Scrolling`：平滑滚动与惯性（`ScrollState` 平滑滚动、惯性甩动、滚动条显隐过渡）。
   - `Decorative`：装饰与循环动效（骨架屏扫光、加载环、不确定进度条、动态矢量图标）。关闭时严格遵守 `ADR-0107` 停止 Tier 2 连续保活并降级为静态呈现，不得隐藏控件本身。

2. **开关与速度解耦、定长 `Copy` 策略与非乘法覆写**
   - `MotionPolicy` 持有 `{ enabled: bool, reduced_motion: bool, speed_scale: f32, categories: [CategoryMotionPolicy; 4] }`，保持 `Copy` 零堆分配，适配 `UiWidget::tick(..., policy: MotionPolicy)`。
   - 合成规则：
     - `effective_enabled(cat) = !self.reduced_motion && self.enabled && self.category(cat).enabled`；
     - `should_snap_for(cat, essential)`：当 `self.enabled == false` 或 `self.category(cat).enabled == false` 时恒返回 `true`（用户显式关闭总开关或分类开关时 100% 瞬切，不豁免）；仅当 `reduced_motion == true` 且总开关及分类开关均开启时，`essential == true` 允许保留必要非空间淡变。
   - **非乘法覆写**：配置层各分类速度为 `Option<f32>`（`None` 跟随全局默认 `animation_speed`，`Some(v)` 直接覆写并钳制至 `[MIN_SPEED_SCALE, MAX_SPEED_SCALE]`），不做乘法叠加；UI 预设档位统一为 `[0.5x, 0.75x, 1.0x, 1.25x, 1.5x, 2.0x]`，彻底废弃 `0.0x Off`。

3. **运行时单一注入闭环与向后兼容持久化**
   - `unbound-theme::MotionSettings::resolve_policy(&self, os_reduced_motion: bool) -> MotionPolicy` 作为唯一策略解析入口；
   - `unbound-app::AppContext::apply_motion_settings(&mut self, settings: &MotionSettings)` 作为唯一运行时注入入口（并由 `AppRuntime` / `MultiWindowCoordinator` 代理），移除 `AppContext.smooth_scrolling` 独立字段；
   - `MotionSettings` 通过 `#[serde(from = "MotionSettingsWire")]` 保持对旧版 JSON 的零损兼容（缺少 `enabled` 且 `animation_speed <= 0.01` 自动迁移为 `enabled = false, animation_speed = 1.0`；旧顶级 `smooth_scrolling` 自动迁移至 `categories.scrolling.enabled`，新序列化不再重复写出顶级 `smooth_scrolling`）。

4. **设置模块收口与外观「动画」折叠块（`unbound-settings`）**
   - 彻底移除 `BuiltinSettingsModule::Motion`，内置模块由 8 个精简为 7 个（`Appearance`、`Background`、`Display`、`Language`、`Network`、`Updates`、`PromptsAndBehavior`）。
   - 在 `Appearance` 内新增与「强调色」「圆角系统」同级的 `SettingsExpander`「动画（Animations）」（`SETTINGS_EXPANDER_ANIMATIONS_KEY`，`section_id = "appearance.animations"`）：
     - `70px` 头卡（L3 单色 `FluentIcon::Sparkles`、动态状态副标题、右侧内联动画总开关 `ToggleSwitch`）；
     - `1px` 全宽分隔线 + 6 条 `50px` 子行（减弱动态效果 `Select`、默认动画速度 `Select`、4 分类 `[速度 Select] + 8px + [ToggleSwitch]` 复合行）；
     - **防锁死禁用矩阵**：总开关关禁用 1–6 行；总开关开且减弱动态生效时**第 1 行「减弱动态效果」保持可用**，仅禁用 2–6 行并在副标题说明原因；单分类关仅禁用该行速度 `Select`。
   - `SettingsSearchIndex` 索引全部动效与四分类中英文关键词，命中后自动路由至 `Appearance` 并展开高亮 `appearance.animations` 与目标子行。

## Consequences

- 全部动效原语（`Tween`、`Spring`/`Animator`、`ScrollState`、主题过渡、Toast/OSD/Splash/Accordion/Collapsible/SettingsExpander）统一按 `MotionCategory` 消费 `MotionPolicy`，行为与无障碍语义一致。
- 宿主应用只需调用 `AppContext::apply_motion_settings` 即可完成全系统（含平滑滚动与四分类策略）同步，不再需要手写策略翻译或维护独立 `smooth_scrolling` 状态。
- 废弃 `BuiltinSettingsModule::Motion` 与 `MotionSettings::smooth_scrolling()` 过渡辅助接口，避免双套入口与冗余导航。
