# ADR 0127：暗色瞬态亚克力防透脏配方、克制选中态与零布局扰动设计规范

- **Status**: accepted
- **关联议题**：#1807（主 Spec）、#1808、#1809、#1810；#1830（浅色瞬态亚克力与着色器亮度分流修订）、#1831、#1834；#2279（暗色透明云母瞬态浮层双层不透明度联动校准修订）、#2280、#2281；#2316（暗色透明云母瞬态浮层亚克力可见性校准与信噪比门禁修订）、#2317
- **演进关系**：承接 `ADR-0034`（焦点环与选中外框正交契约）、`ADR-0085`（四档 `SurfaceStyle` 与 `SurfaceChrome`）、`ADR-0112`（后景强度与高对比度/关透明降级）、`ADR-0124`（全局选中框与圆角统一）及 `ADR-0126`（五类官方浮层与 `OverlayPaddingPreset`）；透明窗口 sRGB-Premul Resolve 与透明云母令牌归一见 `ADR-0128`。

## Context

在桌面媒体与创作类应用集成 `unbound-ui` 的真实渲染验证中，暴露出三类影响视觉质感与交互稳定性的框架级与规范级断层：

1. **暗色瞬态亚克力在高饱和底图上浑浊透脏**：`AcrylicRecipe::resolve(ThemeKind::Dark, AcrylicPreset::Transient)` 原先配置 `saturation = 1.25`、`tint_color.alpha = 0.18`、`luminosity_opacity = 0.74`，叠加 `SurfaceChrome::overlay` 暗色 `fill_opacity = 0.28`，当浮层悬停于高饱和彩色媒体或画布之上时，着色器对底图增饱和后再压暗，造成暗黄或暗紫红的浑浊透底现象。
2. **分段与分裂开关控件选中态满铺亮青实心块**：`Segmented` 与 `ToggleSplitButton` 在激活/选中态默认采用高饱和 `Token::PRIMARY` 实心填充与 `Token::ON_PRIMARY` 前景，导致工具栏和设置浮层中出现大面积刺眼亮色块，淹没了唯一主操作按钮（主 CTA）的视觉层级，也与 `AppBarToggleButton` 的 Fluent 2 克制样式不一致。
3. **下游布局扰动与浮层视觉预算缺少硬约束**：`unbound-ui-design-guide` 尚未明确禁止在高频工作区内容上方流内插入条件横幅/筛选芯片条下推主区、未锁定工具栏固定前缀顺序与定宽，也缺少单浮层 `Accent` 实心色块预算与禁用 `pill_filter` 大药丸的明确约束。

## Decision

### 1. 暗色防透脏与浅色防洗白 `AcrylicPreset::Transient` 双主题配方（#1808 / #1831 / #1834 / #2279 / #2280 / #2316 / #2317）

- **暗色防透脏内核与透明云母可见性校准（#1808 / #2279 / #2280 / #2316 / #2317）**：
  - **Pass 2 防透脏不变量**：`crates/unbound-theme/src/lib.rs` 中 `AcrylicRecipe::resolve(ThemeKind::Dark, AcrylicPreset::Transient)` 保持 `blur = 20.0`、`saturation = 0.85`（严格 `<= 1.0`，禁止对彩色底图增饱和）与 `tint_color.alpha = 0.28`（在 `saturation = 0.85` 下维持该值以守住 `Token::ERROR` 实底色度 `<= 64` 硬门禁）。
  - **双层叠加与 `OPT-4` 可见性/信噪比校准（#2316 / #2317）**：在 `#2279` / `#2280` 将 `fill_opacity` 由 `0.38` 调至 `0.12`、`min_translucent_alpha` 由 `0.58` 调至 `0.48` 后，暗色透明云母上 `Overlay` 合成总 Alpha 仍为 `0.542–0.566`，且跨卡片边界梯度相对颗粒噪点偏弱（基线信噪比 `SNR ≈ 0.50`）。经像素反演排除管线 Bug 后，按 `OPT-4` 参数表联动校准：
    - `AcrylicRecipe::resolve(ThemeKind::Dark, AcrylicPreset::Transient)`：`luminosity_opacity` 由 `0.78` 调为 **`0.58`**，`noise_opacity` 由 `0.016` 调为 **`0.008`**（减半以消除噪点淹没）；
    - `SurfaceRecipe::resolve(ThemeKind::Dark, SurfaceStyle::Acrylic, SurfaceRole::Overlay)`：`fill_opacity` 由 `0.12` 调为 **`0.04`**（相对 `0.0` 保留色度与亮底对比度安全裕度）；
    - `crates/unbound-gpu/shaders/backdrop.frag` 与 CPU 降级代理镜像 `crates/unbound-gpu/src/exploded.rs` 暗色分支（`luma(tint_srgb) <= 0.5`）：`min_translucent_alpha` 由 `0.48` 调为 **`0.32`**（上限保持 `0.84`），同步重编 `backdrop.frag.spv`。
    - 纯公式 `translucent_alpha` 由受钳制的 `0.480` 降至 **`0.425`**；透明云母合成总 Alpha `comp_a` 在间隙降至 **`0.448 (114)`**、在卡片降至 **`0.476 (121)`**；跨卡片边界信噪比提升至脱离噪点淹没区，实底黑→白动态范围由 `38..74` 扩大至 `31..106`，白字 WCAG 对比度纯白底达 AA（`5.40`）、`ERROR` / 卡片 / 间隙均达 AAA（`>= 7.5:1`）。
  - **`chroma <= 64` 门禁定义域说明**：既有防透脏量化门禁 `max(R,G,B) - min(R,G,B) <= 64` 明确锚定于 `crates/unbound-app/tests/integration_b/surface_material_l3.rs` 中的 `Token::ERROR (255,153,164)` 与 `Token::SUCCESS (108,203,95)` 实底（`bg_cov = 1.0`）测试夹具（非理论满饱和纯红极值 `(255,0,0)`）；`OPT-4` 下演算色度分别约 `61.0` 与 `55.7`，均保留安全裕度。
- **角色隔离边界（`Panel` / `Card` / `Dialog`）**：
  - `SurfaceRole::Panel`（`fill_opacity` 浅色 `0.36` / 暗色 `0.32`）与 `AcrylicPreset::Pane` 配方保持零改动（暗色透明云母总 Alpha 维持 `0.650`），继续显著厚重于瞬态 `Overlay` 以维持层级区分；
  - `SurfaceRole::Card` 遵循 `ADR-0128` 由 `Token::CARD_BG*` 独占控透（`fill_opacity = 1.0`），`SurfaceRole::Dialog` 维持全不透明零模糊实底，二者均零改动。
- **浅色防洗白配方与着色器亮度分流（#1831 / #1834）**：
  - 此前浅色瞬态浮层叠加高 `luminosity_opacity = 0.78`、`saturation = 1.15` 与 `SurfaceRecipe` 二次白纱 `fill_opacity = 0.30`，导致浅色下拉菜单与弹窗在浅色云母/卡片上被洗成纯白不透明块；
  - 收敛 `AcrylicRecipe::resolve(ThemeKind::Light, AcrylicPreset::Transient)`：`luminosity_opacity` 由 `0.78` 降至 **`0.52`**，`saturation` 由 `1.15` 降至 **`1.05`**（保持 `blur = 20.0`、`tint_color.alpha = 0.16`）；
  - 联动收敛 `SurfaceRecipe::resolve(ThemeKind::Light, SurfaceStyle::Acrylic, SurfaceRole::Overlay)` 的二次白纱 `fill_opacity`：由 `0.30` 降至 **`0.08`**；
  - 在 `crates/unbound-gpu/shaders/backdrop.frag` 中按 `luma(tint_srgb) > 0.5` 执行明暗分流：暗色分支 `translucent_alpha` 区间为 **`0.32..0.84`**，浅色分支下限保持 **`0.44`**（爆炸视图代理透明度同步镜像），配合 `ADR-0128` 透明窗口 sRGB-Premul Resolve Pass 保留双主题毛玻璃层次。
- **不变量保留**：`ThemeKind::HighContrast` 与关闭系统透明效果（`transparency_enabled == false`）时仍强制回退至 `SurfaceStyle::Solid`（`fill_opacity = 1.0`、`acrylic_preset = None`）。

### 2. `Segmented` 与 `ToggleSplitButton` 克制选中态收敛（#1809）

- **`Segmented`**：`SegmentedTokens::standard()` 与绘制输出收敛为 **`Token::PRIMARY_SOFT` 柔底** + **`Token::CONTROL_STROKE` 中性描边** + **`Token::TEXT_PRIMARY` 前景**，并在激活槽位底部绘制 **`2px` 高 `Token::PRIMARY` 强调指示条**（含胶囊动画滑块路径与静态槽位路径）；悬停态使用 `Token::CONTROL_HOVER`，按下态使用 `Token::SURFACE_SUNKEN`。
- **`ToggleSplitButton`**：`checked == true` 时的主区与下拉区背景统一收敛为 **`Token::PRIMARY_SOFT`**（悬停 `Token::CONTROL_HOVER`、按下 `Token::SURFACE_SUNKEN`），搭配 **`Token::TEXT_PRIMARY` 前景**与主区底部 **`2px` `Token::PRIMARY` 指示条**，与 `AppBarToggleButton` 保持同一套 Fluent 2 克制视觉语言。
- 严格保留浅色、深色、高对比度三主题全 `Token` 解析以及单层选中外框与双层 `Token::FOCUS_RING` 键盘焦点环的正交契约。

### 3. `Accent` 实心色块预算、零布局扰动与设计指南同步（#1810）

- **Accent 实心色块预算**：
  - 整张浮层或每个独立功能区块**最多允许 1 个 `Token::PRIMARY` 实心主 CTA**；
  - 多选/分段控件与工具栏状态开关走 `4.0 dp` 圆角柔底 + `2px` 指示条；
  - 浮层内单选选项列表走 `ButtonDesc::list_item`（`Token::NAV_SELECTED` 浅底 + 左侧 `3px` `Token::PRIMARY` 竖条），禁止用 `ButtonVariant::Primary` 堆砌单选行；
  - 禁止 `ButtonDesc::pill_filter` 大药丸进入桌面工具栏与设置浮层；设置与信息浮层统一选用 `OverlayPaddingPreset::Comfortable`（`>= 16 dp` 主侧留白）。
- **工具栏肌肉记忆与零布局扰动（Zero Layout Shift）**：
  - 工具栏固定核心前缀顺序与占位宽度永久锁定（计数/状态用不撑宽角标表达，禁止激活后扩宽按钮）；
  - 上下文动态项一律追加于固定前缀之后、`spacer` 之前的尾部上下文槽，并在窄窗下优先纳入溢出折叠；
  - 禁止在主内容区上方流内动态插入条件横幅或筛选芯片条下推视口，改由脱离文档流的 `FloatingSurface`（`OverlayKind::FloatingChrome`）或浮层头部承载，实现 `0px` 纵向推挤。

## Consequences

- **正面收益**：暗色瞬态浮层在彩色媒体底图上保持干净通透、文字高对比；工具栏与浮层视觉重心回归核心内容与唯一主 CTA；下游应用可依据 `unbound-ui-design-guide` 稳定落地零布局扰动与肌肉记忆锁定。
- **约束与门禁**：`unbound-ui-design-guide/SKILL.md` 继续受 `scripts/check_design_guide_sync.py` 80 行上限与 `canonical.rs` 控件名同步门禁校验，本 ADR 编号由 `pengj-templates-cli gate check-adr` 保证全局唯一。
