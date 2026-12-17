---
id: 2026-12-17-icon-motion-timing-and-spring-refactor
kind: breaking
crates:
  - unbound-anim
  - unbound-icons
  - unbound-widgets
  - unbound-app
  - unbound-ui
adrs:
  - ADR-0134
summary: 重构图标动画节奏、物理弹簧与时长体系（#2070）：扩充 DurationToken 离散长档位并新增独立 LoopCycleToken，引入 StateMorph 双通道 IconSpringProfile 弹簧与 CustomIconRig::with_duration，彻底移除 OneShotPlayback（含 PingPong）及死字段 StateMorph.easing。
verification:
  - cargo check --workspace
  - 确认全仓及下游业务代码不再引用 `OneShotPlayback`、`IconMotionSpec::OneShot::playback`、`IconMotionSpec::StateMorph::easing` 或 `IconMotionSpec::state_morph_spring`。
  - 确认 `IconMotionSpec::AmbientLoop::cycle_duration` 已切换为 `LoopCycleToken`，且自定义 `CustomIconRig` 按需使用 `.with_duration(DurationToken)` 并保持 `p = 0.0 / 1.0` 归零恒等。
---

## 变更摘要

- **时长与循环周期令牌解耦（`unbound-anim`）**：
  - 保留既有 `DurationToken` 档位数值不变，新增离散长档位 `Gentle (240ms)`、`Moderate (320ms)`、`Expressive (400ms)`、`Long (480ms)`。
  - 新增独立 `LoopCycleToken`（`Standard = 1200ms`、`Gentle = 1500ms`、`SlowBreath = 1800ms`）专供 `IconMotionSpec::AmbientLoop::cycle_duration`，使 M4 `ActiveSpin` 稳定在 `1.2s/圈` 且编译期阻止 `OneShot` 误绑秒级循环。
  - 重标定 `IconMotionTier::limits()` 时长上限：`M1 <= 150ms`、`M2 <= 240ms`（`StateMorph <= 280ms`）、`M3 <= 480ms`（`StateMorph <= 400ms`）、`M4` 连续循环走 `LoopCycleToken`。
- **彻底移除 `OneShotPlayback` / `PingPong` 与死字段 `StateMorph.easing`（`unbound-anim` / `unbound-widgets` / `unbound-app`）**：
  - 删除 `OneShotPlayback` 枚举、`IconMotionSpec::OneShot::playback` 字段、`IconMotionSpec::StateMorph::easing` 字段及 `IconMotionPhase::{Playing, Finishing}::forward` 字段；所有 `OneShot` 在类型层保证单程 `0.0 -> 1.0` 有界播放并由自闭环波形或非对称包络（前 ~35% 快起、后 ~65% 慢落归零）收口。
  - `IconMotionSpec::one_shot(...)` 移除 `playback` 参数；`IconMotionSpec::state_morph(...)` 移除 `easing` 参数并移除过渡构造函数 `state_morph_spring`。
  - 修复悬停/按压延迟倒挂：`ButtonLift` 使用 `EnterDelayToken::Micro (24ms)`，`SubtlePress` 使用 `EnterDelayToken::None (0ms)`；`Lift` 在 M2 限额内微调至约 `(-1.8dp, 1.07x)`。
- **`StateMorph` 双通道物理弹簧（`unbound-anim` / `unbound-app`）**：
  - 新增 `IconSpringProfile::{SpatialStandard, SpatialExpressive, EffectsFast}` 取代硬编码 `ωt = 7.4`；M3 `SpatialExpressive` 按 `max_overshoot <= 8%` 放行合法几何过冲，M0–M2、`EffectsFast` 与透明度/颜色通道严格零过冲。
- **`CustomIconRig` 可选时长建议（`unbound-icons` / `unbound-widgets` / `unbound-ui`）**：
  - `CustomIconRig` 新增 `preferred_duration: Option<DurationToken>`、`.with_duration(DurationToken)` Builder 与 `preferred_duration()` 访问器；缺省回退 M3 基线 `DurationToken::Expressive (400ms)` + 单程 `EasingToken::Linear`，运行期强制经槽位 `max_tier.clamp_duration` 硬钳制。

## 迁移步骤

1. **移除 `OneShotPlayback` 与 `StateMorph.easing` 引用**（若未直接构造底层 `IconMotionSpec` 则无需改动）：

```rust
// Before
IconMotionSpec::one_shot(
    MotionCategory::Decorative,
    OneShotTrigger::HoverEnter,
    OneShotPlayback::PlayOnce,
    DurationToken::Short,
    EasingToken::FastOutSlowIn,
    EnterDelayToken::Micro,
    CooldownToken::Standard,
);
IconMotionSpec::state_morph(
    MotionCategory::Movement,
    MorphTrigger::StateChange,
    DurationToken::Gentle,
    DurationToken::Medium,
    EasingToken::Linear,
);

// After
IconMotionSpec::one_shot(
    MotionCategory::Decorative,
    OneShotTrigger::HoverEnter,
    DurationToken::Gentle,
    EasingToken::Linear,
    EnterDelayToken::Micro,
    CooldownToken::Standard,
);
IconMotionSpec::state_morph(
    MotionCategory::Movement,
    MorphTrigger::StateChange,
    DurationToken::Gentle,
    DurationToken::Medium,
);
```

2. **将 `AmbientLoop::cycle_duration` 切换为 `LoopCycleToken`**：

```rust
// Before
IconMotionSpec::active_state_loop(DurationToken::Slow)

// After
IconMotionSpec::active_state_loop(LoopCycleToken::Standard)
```

3. **按需为自定义 `CustomIconRig` 标注建议时长**（默认 `None` 自动升级至 `400ms Expressive`）：

```rust
let rig = CustomIconRig::builder()
    .with_duration(DurationToken::Moderate) // 可选：320ms，运行期仍受槽位 max_tier 钳制
    .with_layer(/* ... */);
```
