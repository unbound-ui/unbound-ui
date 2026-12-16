# ADR-0085: 全局表面材质体系与外观风格统一架构

**Status**: accepted

我们为 `unbound-ui` 建立跨 `unbound-theme`、`unbound-widgets`、`unbound-app` 与 `unbound-ui` 四层的**全局表面材质体系（Global Surface Material System）**，用于统一治理应用内部容器（卡片、侧栏面板、浮层弹窗）的底板视觉呈现，使其与窗口级桌面合成（窗口后景 `Window Backdrop`）及自定义壁纸（`BackgroundSettings`）正交解耦，并在外观设置中提供一键切换整套软件 UI 气质的能力。

## 核心决策

1. **三层语义表面角色（`SurfaceRole`）**：按视觉层级与 GPU 成本将应用内容器底板划分为 `Card`（内容卡片与分组框）、`Panel`（侧栏、抽屉、工具面板等大面积结构面）与 `Overlay`（菜单、Popover、下拉框、对话框、OSD 等浮层）。
2. **四档内置表面材质风格（`SurfaceStyle`）与开放物理配方（`SurfaceRecipe`）**：
   - `Acrylic`（毛玻璃）：`Overlay` 与 `Panel` 启用 ADR-0069 应用内实时亚克力模糊、明度混合、微噪点与高光描边（并在透明 DWM Mica/Tabbed 穿透区通过预乘感知连续 Alpha 保留底层后景透出）；`Card` 默认采用半透明透底薄纱且取消顶部 1px 高光白线（`fill_opacity = 1.0`，透明度由 `Token::CARD_BG*` / `Token::EXPANDER_CONTENT_BG` 语义令牌独占控制，避免着色器二次衰减；静止页面 0 常驻模糊 Pass，透出底层 Mica 或自定义壁纸；悬浮于动态画布之上的卡片可升级为 `Panel` 或显式 `SurfaceOverride` 启用真实模糊）。
   - `Solid`（不透明纯色）：全站零模糊不透明实色表面 + 1px 描边 + 海拔阴影。
   - `Translucent`（无模糊半透明薄纱）：保留通透透色感但不触发 GPU 模糊 Pass，无噪点、低功耗。
   - `Flat`（扁平纯色）：不透明实色 + 弱化/取消阴影，纯靠明度阶梯与细描边分层。
   - 底层在 `unbound-theme` 开放 `SurfaceRecipe` 结构供主题或局部控件定制；外观设置页首期仅暴露 4 档预设以保障文字 WCAG 对比度安全。
3. **声明式表面原语（`SurfaceChrome`）与统一解析边界**：控件层仅声明 `SurfaceRole`、几何矩形、圆角、海拔、Z 值、可选渐隐不透明度（`SurfaceChrome::with_opacity(f32)`，默认 `1.0`，同步衰减填充/描边/阴影图元与 `BackdropRequest::fade_opacity`）及可选局部 `SurfaceOverride` 逃生舱，禁止各控件各自硬编码模糊判断或釉面透明度；由底层统一解析器结合当前 `SurfaceStyle`、`ThemeKind` 与系统透明策略一次性生成填充、描边、阴影及按需 `BackdropRequest`。
4. **移除外观页手动「透明效果」开关与顶层「界面风格预设」，收敛为正交双轴配置与只读系统透明策略闸门**：外观设置页仅保留正交独立的「表面材质（`surface_style`）」与「窗口后景（`backdrop`）」两项配置（彻底移除顶层联动预设 `AppearanceStylePreset`，避免与两轴独立配置产生概念重叠），同步驱动 `SettingsPreviewCard` 实时预览与双语全局搜索；彻底移除与云母/毛玻璃语义重叠的手动「透明效果」开关，底层保留只读的 OS `EnableTransparency` 与 `ThemeKind::HighContrast` 运行时降级闸门——触发时无损回退至 `Solid` 纯色且不篡改用户保存的 `backdrop` / `surface_style` 偏好（旧配置 JSON 保持向后兼容反序列化）。

## Considered Options

1. **将窗口后景与内部容器材质强绑为单一开关**：实现更少字段，但破坏 ADR-0003 / ADR-0069 确立的窗口桌面合成与应用内材质边界，且无法支持“Mica 窗口 + 扁平纯色内部卡片”等组合。
2. **在 `Acrylic` 风格下对所有流内 `Card` 强制启用 GPU 实时模糊**：虽可共享同一 `split_z` 槽位，但会使无弹窗静止页面每帧常驻额外全屏 Dual-Kawase 模糊 Pass，且在 Mica/纯色底上收益微弱。
3. **在外观设置页继续保留手动「透明效果」开关**：与新增的「表面材质（毛玻璃/纯色/薄纱/扁平）」及「窗口后景（云母/无）」形成多头控制，用户选了毛玻璃或云母却被总开关静默屏蔽，心智成本高。

## Consequences

- **统一底层架构与零视觉死角**：全部 `Overlay`、`Panel`、`Card` 核心原语一次性迁移至 `SurfaceChrome`，并消除此前关闭透明时浮层前景釉面与后端模糊不同步的隐患。
- **与 ADR-0079 的演进关系**：本 ADR 更新了 ADR-0079 中外观设置页的控件布局，移除前端手动透明开关与顶层风格预设，仅保留正交的 `surface_style: SurfaceStyle` 与 `backdrop`；`unbound-platform::system_prefers_transparency()` 与 `PlatformEvent::TransparencyChanged` 继续作为只读系统策略信号保留。
- **与 ADR-0128 的演进关系**：透明云母窗口下的 sRGB-Premul Resolve 管线契约、深浅双主题全量透明云母真实 sRGB alpha 对偶校准、`Token::CARD_BG_HOVER` / `Token::CARD_BG_PRESSED` / `Token::CONTROL_PRESSED` 交互令牌契约，以及 `(Acrylic | Translucent, SurfaceRole::Card)` 统一 `fill_opacity = 1.0`（由卡片语义令牌独占透明度控制）均由 `ADR-0128` 补充定义。
