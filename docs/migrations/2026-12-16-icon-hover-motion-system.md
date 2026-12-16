---
id: 2026-12-16-icon-hover-motion-system
kind: new-system
crates:
  - unbound-anim
  - unbound-icons
  - unbound-widgets
  - unbound-app
  - unbound-ui
adrs:
  - ADR-0134
summary: 引入框架级 M0–M4 图标交互微动效克制体系、Tier A/B/C 三层渲染梯队与 AppRuntime 稀疏托管控制器（零控件状态侵入、双表局部脏区重绘与 0-FPS 休眠）。
verification:
  - cargo check --workspace
  - 确认业务侧自定义图标按钮按需使用 IconMotionOverride 或 CustomIconRig，且静止态与禁用态归零 transform_idx == 0。
---

## 变更摘要

- **M0–M4 分级克制体系（ADR-0134）**：按图标槽位语义角色定级（M0 实体/警报/关闭禁动、M1 高密度行内按钮极微触感、M2 标准交互入口、M3 专属多部件 Rig/矢量形变、M4 持续进行态禁止绑定悬停），并复归 `ADR-0123` 的 `Decorative` / `Movement` 分类而无额外设置开关。
- **零侵入稀疏托管与双表局部重绘**：`AppRuntime` 内置 `IconMotionController`（单窗并发上限 `MAX_CONCURRENT_HOVER_ICONS = 4`），42 个统一管线控件零状态改造即可获得图标微动效；`diff_primitives_with_damage` 升级为双表变换比对，根治 `GpuTransform` 动画触发整屏重绘问题。
- **受限 Facade 公开定制能力**：`unbound-ui` 导出 `IconMotionOverride::{Default, Disabled, Preset(SemanticIconMotion)}`、`IconMotionTier`、`SemanticIconMotion` 以及 Tier B 多部件刚体定制类型 `CustomIconRig`、`CustomIconRigLayer`、`RigLayerMotion`、`RigWaveform`、`IconLayerTransform`。

## 迁移步骤

1. **在业务按钮或高密度行内控件上按需覆写或关闭图标微动效**：

```rust
// 默认由框架按控件角色自动定级；高密度自定义入口可显式指定或禁动
let btn = ButtonDesc::new(id, "Delete")
    .with_icon(FluentIcon::Delete)
    .with_icon_motion(IconMotionOverride::Preset(SemanticIconMotion::DeleteLid));

let quiet_btn = ButtonDesc::new(quiet_id, "Info")
    .with_icon(FluentIcon::Info)
    .with_icon_motion(IconMotionOverride::Disabled);
```

2. **自定义多部件刚体动效（Tier B）**：使用 `CustomIconRig` + `CustomIconRigLayer` 声明静态图层与动态 `IconLayerTransform` 波形，无需修改 GLSL 或在运动期重光栅化。

## 验证要点

- 执行 `cargo check --workspace`。
- 在高密度列表中快速纵扫指针，确认 M0 实体图标静默不动、M1 行内按钮不闪烁，且收敛后进入 0-FPS 休眠与 1:1 物理像素锐利对齐。
