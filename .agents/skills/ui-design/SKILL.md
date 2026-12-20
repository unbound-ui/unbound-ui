---
name: ui-design
description: >-
  分层渐进式 UI 设计规范（真源合并自 refactoring-ui 通用原则、fluent-control-design、win11-settings-design 与 unbound-ui-design-guide）：涵盖 L0 通用视觉与排版原则、L1 Fluent 2 / WinUI 3 控件风格规律、L2 Windows 11 设置页像素级契约（含 17px / 45px 右侧双基线）与 L3 unbound-ui 控件选型/密度/浮层/通知与进度反馈定性规范/视觉克制红线。当涉及界面设计、控件选型、通知/Toast/弹窗/横幅去重治理或耗时进度条（实时速率、多阶段双层进度）时使用；按任务路由仅加载命中层，严禁整包通读。
---

# ui-design — 分层渐进式 UI 设计技能

本技能是 4 个纯 UI 设计技能合并收敛后的单一真源，采用 **L0 → L1 → L2 → L3 严格分层架构**，按任务需要按需读取，杜绝跨层污染与上下文膨胀。

## 分层架构与边界铁律

| 层级 | 目录 | 职责与边界 | 禁止混入 |
| :--- | :--- | :--- | :--- |
| **L0** | `references/L0-fundamentals/` | 完全解耦的通用 UI 设计原则（从零开始、层级、间距、排版、色彩、深度、图像、收尾、审计量表、反模式） | **严禁**出现 Fluent、WinUI 3、`unbound-ui` 词汇，**严禁**依赖任何脚本、资产模板或 Tailwind 映射 |
| **L1** | `references/L1-fluent-style/` | 风格化、框架无关的 Fluent 2 / WinUI 3 控件视觉规律、材质阶梯、24 态不变量与校准基准 | **不绑死**具体 Rust API 或某业务仓内部类型（代码级选型走 L3） |
| **L2** | `references/L2-scenarios/` | 场景特化的 Windows 11 设置页像素级契约（含 `#2264` / `a23fe2a4` 恢复的普通卡 `17px` / 折叠卡与展开子行 `45px` 右侧双基线） | 仅用于设置页/设置卡片/偏好设置弹窗场景，普通工作台严禁盲套 |
| **L3** | `references/L3-unbound-ui/` | 框架耦合的 `unbound-ui` 控件选型、三档密度、五类浮层通道、通知与进度反馈定性规范及视觉克制 / Badge 去噪红线 | 仅用于基于 `unbound-ui` 构建的应用或框架自身开发 |

## 强制按需加载铁律

1. **按任务路由，只读命中层**：动工前对照下表确定「必读层」，**未命中的层与分片严禁加载**。
2. **禁止跨层越界**：通用网页/视觉评审不得加载 L1–L3；非 `unbound-ui` 项目不得加载 L3；非设置页任务不得加载 L2。
3. **单一真源**：与工程实现技能（如 `visual-boards`、`prototype`、`winui3-parity`、`icon-manage`、`cha-set`）职责正交，本技能只管 UI 设计规范。

## 任务 → 必读层 / 跳过层 硬路由表

| 任务场景 | 必读层 / 入口文件 | 跳过层（严禁加载） |
| :--- | :--- | :--- |
| 通用 UI 视觉评审、排版/配色/留白/层级优化、反模式排查（框架无关） | **L0**：`references/L0-fundamentals/` 下对应主题分片（评审优先读 `13-audit-rubric.md`、`14-antipatterns.md`） | L1, L2, L3 |
| 理解或校验 Fluent 2 / WinUI 3 控件视觉规律、圆角描边阶梯、双主题亮度方向 | **L1**：`references/L1-fluent-style/fluent-control-design.md`（需要精确 Token/对照表时再读 `REFERENCE.md`） | L0（按需）, L2, L3 |
| 设计、修改或审查 Windows 11 风格设置页、设置卡、折叠展开体、`17px / 45px` 右侧双基线 | **L2**：`references/L2-scenarios/win11-settings-design.md`（按需读 `references/*.md` 子分片） | L0, L1（仅在查控件通用规律时补读）, L3（除非用 `unbound-ui` 落地） |
| 在 `unbound-ui` 项目中选控件、规划三档密度与页面骨架、做浮层/抽屉/Tooltip | **L3**：`references/L3-unbound-ui/unbound-ui-design-guide.md`（按需读 1–2 个 `references/*.md` 子分片） | L0, L1（除非校准控件像素）, L2（除非写设置页） |
| 在 `unbound-ui` 项目中设计、审查或修复通知/Toast/InfoBar/进度条（去重防滥用、实时速率、多阶段双层进度） | **L3**：`references/L3-unbound-ui/references/notifications-and-progress.md`（涉及浮层材质/Z 序再补 `overlays-and-floating-chrome.md`） | L0, L1, L2（除非写设置页） |
| 在 `unbound-ui` 项目中开发或重构设置页 | **L2**（设置像素契约）+ **L3**（`references/L3-unbound-ui/references/visual-restraint-and-badges.md`；涉及操作反馈补 `notifications-and-progress.md`） | L0, L1 |
| 在 `unbound-ui` 框架仓校准基准控件、沉淀 Fluent 2 规律或做控件家族合规巡检 | **L1** + **L3**（涉及设置组件时再补 **L2**） | L0 |

## 各层文件索引

- **L0 (`references/L0-fundamentals/`)**：`01-starting-from-scratch.md`、`02-hierarchy.md`、`03-layout-spacing.md`、`04-typography.md`、`05-color.md`、`06-depth.md`、`07-images.md`、`08-finishing-touches.md`、`13-audit-rubric.md`、`14-antipatterns.md`
- **L1 (`references/L1-fluent-style/`)**：`fluent-control-design.md`、`REFERENCE.md`
- **L2 (`references/L2-scenarios/`)**：`win11-settings-design.md`、`references/layout-metrics.md`、`references/interaction-states.md`、`references/component-patterns.md`、`references/iconography.md`、`references/page-archetypes.md`
- **L3 (`references/L3-unbound-ui/`)**：`unbound-ui-design-guide.md`、`references/density-and-layout.md`、`references/control-selection.md`、`references/overlays-and-floating-chrome.md`、`references/notifications-and-progress.md`、`references/visual-restraint-and-badges.md`
