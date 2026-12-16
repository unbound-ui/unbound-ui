---
id: 2026-12-16-categorized-motion-policy-explicit
kind: breaking
crates:
  - unbound-anim
  - unbound-theme
  - unbound-widgets
  - unbound-settings
  - unbound-app
  - unbound-ui
adrs:
  - ADR-0123
summary: 强制显式传入五分类 MotionCategory 与 MotionPolicy（移除 MotionPolicy::default()、无分类方法及裸 Spring::step），移除 BuiltinSettingsModule::Motion 与 AppContext.smooth_scrolling。
verification:
  - cargo check --workspace
  - 确认全仓调用点均显式传入 MotionPolicy 与 MotionCategory，不再使用 MotionPolicy::default() 或 Spring::step。
  - 确认设置页已移除 BuiltinSettingsModule::Motion 引用，并改用 AppContext::apply_motion_settings 同步动效配置。
---

## 变更摘要

- **五分类正交动效模型（`MotionCategory`）**：确立 `Movement`、`SurfaceFade`、`Scrolling`、`Decorative`、`LayoutTransition` 五大分类。
- **编译期强制显式传入（零兼容层收紧）**：
  - 删除 `impl Default for MotionPolicy` 以及无分类方法 `MotionPolicy::{should_snap, effective_duration, effective_duration_with_essential, effective_dt}`、`DurationToken::effective_secs`、`Channel::category`。
  - 将 `Spring::step` 与 `Spring2::step` 收窄为 `pub(crate)`，删除 `step_with_policy`，对外仅暴露显式接收 `(dt, policy, category)` 的 `step_with_category`。
  - 移除 `AccordionState`、`CollapsibleState`、`ProgressState`、`ScrollState`、`SmoothWheelHandler`、`SkeletonState`、`LoadingGateState`、`TreeViewState`、`ThemeTransition`、`ViewportCamera2D`、`TableState`、`TextAreaState` 等隐式回退 `MotionPolicy::normal()` 的旧步进包装。
- **设置模块收口与单一注入闭环**：
  - 彻底删除 `BuiltinSettingsModule::Motion`，动效控制合并至 `Appearance` 模块内的「动画（`appearance.animations`）」折叠块。
  - 移除 `AppContext.smooth_scrolling` 独立字段与 `MotionSettings::smooth_scrolling()`，统一通过 `AppContext::apply_motion_settings(&settings.motion)` 注入。

## 迁移步骤

1. **为 `MotionPolicy` 与 `Spring` 调用补齐显式 `MotionCategory`**：

```rust
// Before
let policy = MotionPolicy::default();
let snap = policy.should_snap(false);
let dur = policy.effective_duration(DurationToken::Short);
spring.step(dt);
scroll_state.tick(dt);

// After
let policy = ctx.motion_policy(); // 或无头测试显式 MotionPolicy::normal()
let snap = policy.should_snap_for(MotionCategory::Movement, false);
let dur = policy.effective_duration_for(MotionCategory::Movement, DurationToken::Short);
spring.step_with_category(dt, policy, MotionCategory::Movement);
scroll_state.tick_with_policy(dt, policy);
```

2. **切换至单一运行时注入入口并清理 `BuiltinSettingsModule::Motion`**：

```rust
// Before
ctx.smooth_scrolling = settings.motion.smooth_scrolling();
let registry = SettingsRegistry::with_default_modules()
    .without_module(BuiltinSettingsModule::Motion);

// After
ctx.apply_motion_settings(&settings.motion);
let registry = SettingsRegistry::with_default_modules();
```

## 验证要点

- 执行 `cargo check --workspace` 确认所有动画步进与设置模块枚举匹配无编译错误。
- 验证在设置中心「外观 -> 动画」中关闭总开关或单独关闭 `Movement`/`SurfaceFade`/`Scrolling`/`Decorative`/`LayoutTransition` 时，对应动效按预期瞬切或降级。
