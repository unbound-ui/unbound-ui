# ADR-0112：窗口后景强度连续化、双路径预乘同构与零闪烁通道保留契约

- **状态**：已采纳（2026-12-13）
- **关联工单**：`unbound-ui/unbound-ui#1416`、`#1417`、`#1418`、`#1419`、`#1420`
- **关联 ADR**：ADR-0001、ADR-0002、ADR-0003、ADR-0004、ADR-0014、ADR-0034、ADR-0062、ADR-0085、ADR-0091

## 背景

在引入可调节后景材质强弱之前，`unbound-backdrop::BackdropPlan` 的 `clear_alpha` 仅存在二值状态（`0.0` 全透出系统后景 / `1.0` 不透明纯色底），自绘路径 `MicaBackdrop` 亦以恒定 `1.0` 不透明度铺设壁纸磨砂纹理。桌面应用用户在不同壁纸亮度、屏幕对比度与专注场景下，需要连续微调云母（`Mica` / `Tabbed`）与亚克力（`Acrylic` / `AcrylicTint`）后景材质的透出强弱，同时必须守住以下框架硬不变量：

1. **零额外 GPU Pass 与零交换链重建（ADR-0001 / ADR-0003）**：拖拽滑块以 60fps 实时预览时，不得新增离屏渲染 Pass、不得重建 swapchain，亦不得在自绘路径触发 CPU 壁纸模糊重算；
2. **原生与自绘双路径视觉同构**：同一 `backdrop_strength` 数值在 Windows 原生 DWM / AccentPolicy 路径与跨平台自绘路径下须满足同一合成公式；
3. **拖拽触底零闪烁**：当用户将滑块拖至 `0%` 再回拉时，不得反复启停系统材质通道触发 `DwmSetWindowAttribute` + `SWP_FRAMECHANGED` 导致整窗闪烁；
4. **严格正交与零磁盘 I/O 边界**：与 ADR-0004 屏幕物理像素磨砂锚点、ADR-0085 应用内容器表面材质（`SurfaceStyle`）、ADR-0091 自定义背景严格二选一契约及 ADR-0062 纯数据持久化边界保持正交。

## 决策

### 1. 连续标量语义与入口规范化（`0.0..=1.0`）

- 全链路采用材质无关的通用标量命名 **`backdrop_strength: f32`**（`BackdropInputs.strength`、`AppearanceSettings.backdrop_strength`、`SettingsEvent::BackdropStrengthChanged(f32)`、`AppContext::set_backdrop_strength(f32)`、`AppRuntime::set_backdrop_strength(f32)`、`WindowAppearance::set_backdrop_strength(f32)`、`AppConfig.backdrop_strength`）。
- 定义域统一为连续闭区间 **`0.0..=1.0`**，默认值 **`DEFAULT_BACKDROP_STRENGTH = 1.0`**（`100%` 标准后景效果；`0.0` 等效主题中性纯色底 `Token::SURFACE`）。
- 统一入口规范化纯函数 `sanitize_backdrop_strength(value: f32) -> f32`：所有配置反序列化、事件归约、运行时 API 与 `BackdropPlan::derive` 均须先过滤非有限值（`NaN` / `±inf` 回退至 `1.0`），再执行 `.clamp(0.0, 1.0)`。
- 不提供 `> 1.0` 的超标准增强档位；更强的桌面色调透出由既有材质档位 `Mica` → `Tabbed (MicaAlt)` 承担。
- `AppearanceSettings.backdrop_strength` 携带 `#[serde(default = "default_backdrop_strength")]`，无损兼容历史 JSON，并严守 ADR-0062 零磁盘 I/O 边界。

### 2. `BackdropPlan::clear_alpha` 连续化与双路径 `Token::SURFACE` 预乘同构公式

以 $s = \text{sanitize}(\text{strength}) \in [0.0, 1.0]$ 表示后景强度，原生与自绘双路径对根表面主题底色 $C_{\text{surface}}$（`Token::SURFACE`）严格服从同一线性混合方程：

$$C_{\text{out}} = (1 - s)\,C_{\text{surface}} + s\,C_{\text{backdrop}}$$

- **原生路径（Windows DWM / AccentPolicy）**：
  - `BackdropPlan::derive` 将 `clear_alpha` 由二值 `{0.0, 1.0}` 连续化为 `clear_alpha = (1.0 - s).clamp(0.0, 1.0)`，同时输出 `self_drawn_opacity = 0.0`。
  - 硬件清屏写入预乘颜色 `(surface_rgb * clear_alpha, clear_alpha)`，经由 `Renderer::set_clear_alpha(clear_alpha)` 下发，由系统桌面合成器执行标准 Source-Over 合成，零额外 Pass、零交换链重建。
- **自绘路径（`BackdropSource::SelfDrawn`）**：
  - `BackdropPlan::derive` 保持不透明硬件清屏 `clear_alpha = 1.0`（以 `Token::SURFACE` 作为底板），并输出 `self_drawn_opacity = s`。
  - `MicaBackdrop::set_strength(plan.self_drawn_opacity)` 将稳态与主题过渡双纹理叠化期的绘制不透明度均乘以 `self_drawn_opacity`；当 `self_drawn_opacity <= 0.001` 时跳过图元提交并将 `visible` 置为 `false`（同时 `needs_frame()` 返回 `false` 避免空转），60fps 拖拽全程零 CPU 模糊重算。

### 3. `root_background_transparent < 0.999` 统一不变量与暗色薄纱校准门控

- `BackdropPlan::derive` 的 `root_background_transparent` 判定由历史二值 `clear_alpha == 0.0` 放宽为连续容差不变量：
  ```rust
  clear_alpha < 0.999 || (self_drawn && inputs.self_drawn_ready && self_drawn_opacity > 0.001)
  ```
- 该阈值与宿主渲染层既有 `applied_clear_alpha() < 0.999` 判定及暗色薄纱校准门控（`apply_transparent_mica_dark_calibration`）精确对齐，确保任意 `s > 0.001` 的半透状态均不会被不透明根背景盖死，而 `s == 0.0` 时根背景平滑回到不透明主题底色。本次不引入随 `clear_alpha` 连续插值的主题校准表。

### 4. `strength == 0.0` 保留系统材质通道防闪烁决策

- 当存在有效系统材质请求（`has_system_request == true`，即 `FollowDesktop` + 非 `None` 有效原生材质 + 非高对比度 + 系统透明开启）且 `strength == 0.0` 时：
  - `BackdropPlan::derive` **保留** `material` / `accent_tint` 不变；
  - 仅输出 `clear_alpha = 1.0`、`self_drawn_opacity = 0.0`、`root_background_transparent = false`。
- 由此，用户将滑块拖到 `0%` 再回拉至 `> 0%` 的整个过程仅改变硬件清屏 `clear_alpha`，绝不反复调用 `DwmSetWindowAttribute` 或 `SWP_FRAMECHANGED`，从根源消除窗口闪烁。
- 当切入 `BackdropPreferenceKind::None`、非 `FollowDesktop` 自定义背景模式（ADR-0091）、`ThemeKind::HighContrast` 或系统关闭透明效果时，按既有契约正常挂起并关闭系统材质通道，且绝不篡改持久化保存的 `appearance.backdrop_strength`。

### 5. 顶层窗口激活态（`window_active`）与双路径失焦退化契约

- `BackdropInputs` 新增 `pub window_active: bool`（默认 `true`），代表**顶层窗口激活态**而非客户区键盘焦点：
  - 平台层新增 `PlatformEvent::ActiveChanged(bool)`；Win32 由 `WM_ACTIVATE` 驱动（`WM_KILLFOCUS` 焦点让渡给嵌入式子窗口时仍保持 `window_active == true`），`WM_NCACTIVATE` 恒透传真实 `wparam`（保留 `IsIconic` 早退与临时摘除 `WS_CAPTION` + `LPARAM(-1)` 防经典标题栏穿帮）；
  - 彻底移除 `lock_mica` 机制（零兼容层、零死开关）。
- 失活退化（`window_active == false`）规则收束于纯函数 `BackdropPlan::derive`：
  - **自绘路径（`BackdropSource::SelfDrawn`）**：输出 `self_drawn_opacity = 0.0`、`root_background_transparent = false`，跳过壁纸模糊图元提交，零交换链重建、零 CPU 模糊重算；
  - **自定义色调亚克力通道（`MaterialChannel::AccentPolicy`）**：保留 `accent_tint` 系统通道不变（零闪烁），将 `clear_alpha` 覆盖为 `1.0` 退化回 `Token::SURFACE` 纯色底；
  - **原生 DWM 通道（`Mica` / `Tabbed` / `Acrylic`）**：不强写 `clear_alpha`，交由 Win11 DWM 原生响应 `WM_NCACTIVATE(0)` 完成过渡，不叠加引擎侧逐帧补间动画。

### 6. 单一真相源数据流与消费者闭环（ADR-0014）

- **唯一真相源链路**：`BackdropInputs { strength, window_active }` → `BackdropPlan::derive` 产出 `{ clear_alpha, self_drawn_opacity, root_background_transparent }` → `WindowAppearance` 账本持状态并产出 `AppearanceDiff` → `WindowAppearanceHost` / `WindowBackdropController` 下发 `renderer.set_clear_alpha(clear_alpha)` 与 `MicaBackdrop::set_strength(plan.self_drawn_opacity)`。
- **Facade 与设置闭环**：`unbound-settings` 在背景模块 `FollowDesktop` 静态 `SettingsCard` 下以条件附属子行提供 `0.0..=1.0`（步进 `0.01`）实时滑块与双语搜索项 `appearance.backdrop_strength`；`unbound-ui` Facade 与 `apps/showcase`（设置页 + 后景对照页）同步接入 `SettingsEvent::BackdropStrengthChanged` 与双路径实时预览。
- **边界保持**：本次不将 `MicaBackdrop` / `WindowBackdropController` 自动托管强塞进 `WindowedRunner` 或 `unbound-ui` Facade，自绘控制器继续由显式自绘宿主与展台持有。

## 考虑并淘汰的方案

1. **离散档位枚举（如 Low / Medium / High）**：底层 `Renderer::set_clear_alpha` 与自绘不透明度已原生支持连续 `f32`，人为离散化会丧失 60fps 连续微调手感且无任何性能收益。
2. **提供 `> 1.0` 超标准增强**：原生 `DWMWA_SYSTEMBACKDROP_TYPE` 无浓度放大接口，若强切自绘放大会导致原生与自绘观感突变；更强透出已由 `Tabbed (MicaAlt)` 承担。
3. **专有命名 `mica_strength` 或仅对云母生效**：预乘 `clear_alpha` 模型天然覆盖全部后景材质，专有命名会在未来扩展时造成字段分裂。
4. **`strength == 0.0` 时关闭 DWM / AccentPolicy 通道**：滑块拖拽触底回拉会反复触发 `SWP_FRAMECHANGED` 引起整窗闪烁，且不透明清屏（`clear_alpha = 1.0`）已能精确呈现纯色主题底。

## 影响

- `crates/unbound-backdrop` 穷举测试与 `crates/unbound-app` 外观账本 / 控制器单测同步覆盖 `strength ∈ {0.0, 0.25, 0.5, 1.0, NaN, -0.5, 1.5}` 的双路径同构、通道保留与 Diff 去重断言；
- 术语表 `GLOSSARY.md` 新增「后景强度（Backdrop Strength）」词条，明确区分于 ADR-0004 磨砂锚点、ADR-0085 `SurfaceStyle` 与 ADR-0091 `BackgroundSettings::blur_strength`。

## 后续修订注记（#2726：应用内亚克力金字塔 4 B/px 与半分辨率起跳协同）

- 本 ADR 约束的窗口级后景强度（`backdrop_strength`）通过硬件清屏 `clear_alpha` 与自绘不透明度实现，不依赖离屏模糊金字塔格式，因此 `unbound-gpu` 将 Dual-Kawase 应用内亚克力金字塔由 `RGBA16F`（8 B/px）降档为 4 B/px（优先 `B10G11R11_UFLOAT_PACK32`，不支持或软光栅环境回退 `R8G8B8A8_UNORM`）并从半分辨率 L0 起跳（`1024×1024` 5 级理论分配 `~1.33 MiB <= 3.5 MiB`，保留 `DEFAULT_BLUR_IDLE_RECLAIM_FRAMES = 120` 空闲回收）不会破坏双路径预乘同构公式。
- **精度与色带取舍**：低频大半径背景模糊经双线性放大后无明显细节损失；`B10G11R11_UFLOAT_PACK32` 无 Alpha 通道且为无符号浮点，而 `R8G8B8A8_UNORM` 回退保留 Alpha 并借助 `backdrop.frag` 微噪点抑制深色渐变的 8-bit 色带。在透明 DWM `clear_alpha < 0.999` 路径下，须确保采样坐标（半分辨率）及无 Alpha 格式的覆盖度处理与 `backdrop.frag` 保持一致。
