---
id: 2026-12-16-icon-custom-motion-and-semantic-routing
kind: breaking
crates:
  - unbound-anim
  - unbound-icons
  - unbound-widgets
  - unbound-app
  - unbound-ui
adrs:
  - ADR-0134
summary: 升级图标交互动效体系：引入通用几何预设族 IconMotionProfile 与结构化旋转豁免 RotationExemption、升级 IconSource 一等 Duotone/Rig 变体与 CustomIconRig DSL、为 7 大核心控件暴露 .with_icon_motion(IconMotionOverride) 并将标准按钮槽位定级为 M3。
verification:
  - cargo check --workspace
  - 确认对 IconSource 的穷举匹配已覆盖 IconSource::Duotone 与 IconSource::Rig 变体。
  - 确认调用图标动效钳制 API 时已由旧布尔 state_morph_exempt 切换为显式 RotationExemption。
---

## 变更摘要

- **通用几何预设族与结构化旋转豁免（`unbound-anim`）**：
  - 新增纯数据 `Copy` 枚举 `IconMotionProfile`（`Lift`、`Bounce`、`Spin`、`HalfTurn`、`QuarterTurn`、`Wiggle`、`Nudge`、`Flip`、`PulseScale`）及方向/轴向枚举 `RotationDirection`、`NudgeDirection`、`FlipAxis`。
  - 以结构化枚举 `RotationExemption::{None, Quarter90, Half180, Full360}` 取代旧布尔 `state_morph_exempt`；M0/M1 维持 `0°` 铁律，M2/M3 仅对显式旋转预设或状态形变放行对应角度。
- **一等双色预设与自定义多部件 Rig DSL（`unbound-icons` / `unbound-ui`）**：
  - `IconSource` 新增一等变体 `IconSource::Duotone(DuotonePreset)` 与 `IconSource::Rig(Arc<CustomIconRig>)`；`WidgetIcon` 新增 `WidgetIcon::custom_rig(...)` 构造器。
  - 提供零闭包声明式 `CustomIconRig` / `CustomIconRigLayer` / `RigLayerMotion` / `RigKeyframe` / `RigWaveform` Builder DSL（支持单层最多 6 个关键帧与动态 `opacity_mul`），并在 `unbound-ui` Facade 统一受限重导出。
  - 扩编至 26 组内置 Tier B 多部件 Rig，并为全部 179 个 `FluentIcon` 与 46 个 `DuotonePreset` 提供零堆分配 `default_motion_profile()` 语义默认路由。
- **核心控件覆写 API 与标准按钮 `M3` 定级（`unbound-widgets` / `unbound-app`）**：
  - 为 `ButtonDesc`、`IconButtonDesc`、`ToggleButtonDesc`、`SplitButtonDesc`、`AppBarButtonDesc`、`ToolbarItem`、`NavItem` 暴露 `.with_icon_motion(IconMotionOverride)`。
  - 标准按钮槽位 `max_tier` 定级为 `M3`（默认未命中 Rig 时仍按 `M2` 温和幅度求值），高密度行内小按钮维持 `M1`、静态/警报/关闭槽位维持 `M0`。

## 迁移步骤

1. **为 `IconSource` 的穷举 `match` 补齐 `Duotone` 与 `Rig` 分支**：

```rust
match source {
    IconSource::Duotone(preset) => { /* 一等双色预设 */ }
    IconSource::Rig(rig) => { /* 一等自定义多部件 Rig */ }
    // ...既有分支
}
```

2. **将旧布尔旋转豁免参数迁移为 `RotationExemption`**：

```rust
// Before
clamp_motion_params(tier, params, true);

// After
clamp_motion_params(tier, params, RotationExemption::Half180);
```

3. **按需在核心交互控件上覆写图标动效**：

```rust
ButtonDesc::new("刷新")
    .with_icon(WidgetIcon::fluent(FluentIcon::Refresh))
    .with_icon_motion(IconMotionOverride::Profile(IconMotionProfile::Spin {
        direction: RotationDirection::Clockwise,
    }));
```
