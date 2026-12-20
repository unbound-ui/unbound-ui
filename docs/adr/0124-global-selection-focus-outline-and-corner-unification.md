# 0124：全局选中外框与焦点环外观配置、同心圆角联动与宿主统一接入（承接 ADR-0084 / ADR-0108 / ADR-0114）

- **Status**: accepted

此前 `unbound-ui` 虽已在 `unbound-settings::AppearanceSettings` 中托管全局圆角系统（`CornerSettings`）并由 `CornerContext` 在收集阶段统一驱动图元曲率与尺度，但外框与焦点视觉仍处于割裂状态：
1. 框架焦点环（`FocusRing`）的线宽与外扩间距为控件/渲染器常量，缺乏用户级外观调节入口；
2. 宿主应用（如 `dunting`）的条目选中框（`2.0px`）与轻焦点框（`1.5px`）在业务层硬编码，且文件卡片仍保留独立的 `card_corner_radius_px` 局部数值，未完全收编至框架 `CornerRole` 与 `CornerContext`，导致设置中心与主视图出现双轨割裂或双重缩放风险。

本 ADR 固化框架级「外框与焦点（Outline & Focus）」外观配置、选中外框与焦点环的双轨语义分离、同心圆角推导以及宿主应用全量接入的架构契约。

## 关键架构裁决

1. **统一配置组 + 双轨语义分离（Selection Outline vs Focus Ring）**：
   - 在 `unbound-settings::AppearanceSettings` 与 `unbound-theme::ThemeState` 中新增框架级「外框与焦点（Outline & Focus）」配置组，统一控制外框宽度、外扩贴合间距（Offset/Gap）以及焦点显示策略（`FocusVisualPolicy`：`Auto` 仅键盘触发 / `Always` 始终显示）。
   - **视觉同源联动、语义与渲染分离**：保留 **选中外框（Selection Outline，单层强调色 `outset_outline`）** 与 **焦点环（Focus Ring，双层高对比度键盘焦点指示器 `Token::FOCUS_RING` + `Token::FOCUS_RING_INNER`）** 各自独立语义与触发时机，不混为单一线型；轻焦点等派生外框宽度按主选框宽度的确定比例（如 `0.75x`）随动，禁止业务层各自硬编码 `2.0` / `1.5`。
   - 颜色继续由主题 Token（`Token::PRIMARY`、`Token::FOCUS_RING` 等）派生，不在一期外观面板引入独立描边色覆写。

2. **受控宽度范围、独立焦点环缩放基准与宿主动态安全留白**：
   - 外框主宽度采用受控范围（`1.0px ~ 4.0px` 预设下拉或自定义连续滑条，默认 **`1.0px`**），轻焦点按 `0.75x` 随动（默认 `0.75px`），避免极端线宽破坏列表行高与视图密度契约。
   - **焦点环缩放参考基准独立固定为 `2.0px`（`FOCUS_RING_SCALE_REFERENCE_WIDTH`）**：`focus_ring_scale = selection_outline_width / 2.0`。默认 `1.0px` 时对应 `0.5x`（外层 `1.0px` / 内层 `0.5px`）；选 `2.0px` 时保持 `1.0x`（`2.0px / 1.0px`）；选 `4.0px` 时保持 `2.0x`（`4.0px / 2.0px`），避免因主宽度默认值下调导致高档位焦点环倍增。
   - **外框与焦点独立设置卡片**：外观页将外框主宽度、外扩贴合间距与焦点显示策略拆分为两个独立 `SettingsCardGroup`（`200px` 预设下拉 + 末项「自定义」+ 条件无图标 `180px` 滑条子卡，并配备非持久化粘性展开标志）与一张独立 `SettingsCard`（焦点显示策略下拉），符合 Win11 设置规范的 `3px` 卡间间距与右侧双基线契约。
   - 凡依赖纯外扩 `outline` 的滚动容器与宿主页（如 `dunting` ADR-0079），其内部舞台安全留白与滚动条避让槽**必须**按 `max(默认留白, 框宽 + 安全余量)` 从主题度量动态推导，严禁在假设 `2.0px` 常量下对贴边元素做静态留白裁切。

3. **严格同心圆角推导（Concentric Radius）**：
   - 外扩选框与焦点环的圆角由 `unbound-widgets` 统一按同心规则推导：内层圆角为 `0.0`（或处于 `CornerPreset::Sharp` / `CornerRadiusScale::None` 直角模式）时，外框圆角强制为 `0.0`；内层圆角 `> 0.0` 时，外框圆角按 `内层圆角 + 外扩间距` 同心外扩，并继承当前 `CornerContext` 的超椭圆曲率 `n`。

4. **宿主圆角全面收编至 `CornerRole` + `CornerContext`**：
   - 宿主业务组件（如 `dunting` 文件卡片、列表行、缩略图裁剪遮罩与选中外框）统一消费框架 `CornerRole`（如 `CornerRole::Card` / `CornerRole::ItemSelected`）与 `CornerContext`，废除绕过 `CornerSettings` 的独立绝对像素圆角字段（旧配置在反序列化阶段平滑迁移至 `CornerRadiusScale`）。
   - 若宿主视图菜单保留圆角快捷入口，应直接联动框架 `CornerRadiusScale` 或跳转外观设置，避免双份状态与双重乘算。

## Considered Options

- **将选中框与焦点环合并为单一全局线型与宽度**：会抹除键盘无障碍高对比双层焦点环与强调色选中高亮的语义区分，导致两者同时出现时无法辨识焦点所在，已否决。
- **在设置面板开放 `0px ~ 8px` 无上限调节与自定义颜色/虚线**：破坏列表行距、滚动条避让与主题对比度保证，且与 `Theme` / `Accent` 职责重叠，已否决。
- **保留宿主独立 `card_corner_radius_px` 作为 `CornerOverride`**：导致设置中心调整全局圆角大小时主文件视图无响应或与 `CornerRadiusScale` 发生双重缩放，已否决。

## Consequences

- 用户在框架「外观」设置中可一站式统筹主题、材质、全局圆角样式/尺度以及选中/焦点外框宽度、间距与显示策略，所见即所得。
- `unbound-widgets` 与 `dunting` 等宿主应用共享同一套主题外框度量与同心圆角公式，消除业务层硬编码常量与双轨圆角割裂。
