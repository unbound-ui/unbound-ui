# ADR 0128：透明窗口条件化 sRGB-Premul Resolve 契约与透明云母令牌归一

- **Status**: accepted
- **关联议题**：#1830（主 Spec）、#1831、#1834、#1933（字形线性等效修订 Spec）、#1934
- **演进关系**：与 `ADR-0085`（全局表面材质体系与 `SurfaceChrome`）互引，承接 `ADR-0112`（连续后景强度与高对比度/关透明降级）及 `ADR-0127`（瞬态亚克力明暗双主题配方）。

## Context

在原生 Windows 11 云母（Mica / Tabbed）透明背板窗口中，`unbound-gpu` 交换链格式为 `B8G8R8A8_SRGB`（或回退 `R8G8B8A8_SRGB`），窗口清屏 `clear_alpha < 1.0`，并采用 DWM `CompositeAlphaMode::PreMultiplied` 合成协议。

此前渲染管线将半透明图元在线性空间混合后直接写入 `*_SRGB` 交换链附件：硬件对预乘 RGB 执行 `linear_to_srgb(C_lin * a)` 编码，而 Alpha 通道保持线性值 `a`。DWM 随后在 sRGB 空间执行 `Out_sRGB = RGB_swapchain + (1 - a) * Mica_sRGB`，造成三类系统性失真：

1. **浅色白色半透明薄纱溢出截断为纯白 `#FFFFFF`**：在浅色云母（`Mica_sRGB ≈ 0.94`）上，任意白色半透明层在 `a ∈ [0.02, 0.99]` 时均满足 `a^(1/2.2) + (1 - a) * 0.94 > 1.0`，导致 `CARD_BG`、`EXPANDER_CONTENT_BG` 与控件填充完全丧失云母通透质感。
2. **浅色黑色半透明薄纱被压暗 2–3 倍**：为不透明 `#F3F3F3` 反解的高线性 alpha（如 `CONTROL_STROKE_STRONG`、`HOVER`）在透明云母上失去线性混合的 gamma 提亮，呈现近纯黑描边或发灰发绿的暗块。
3. **深色透明云母被迫依赖 `a = 1/255` 临时 hack**：`crates/unbound-theme/src/win11.rs` 此前通过 `apply_transparent_mica_dark_calibration` 将深色 `CARD_BG` / `EXPANDER_CONTENT_BG` / `NAV_SELECTED` 硬压至 `a = 1/255`，深浅两套透明云母语义分裂。

此外，`SettingsCard` 与 `SettingsExpander` 在悬停/按下态直接以 `Token::HOVER` / `Token::PRESSED`（浅色为黑色薄纱）替换 `Token::CARD_BG`，在浅色透明云母上导致整张卡片悬停瞬间变暗发灰绿。

后续在全窗容器底板按 `ADR-0132` 归零为 `Token::NONE` 后进一步暴露出双语义冲突：对半透明 UI 底板正确的全局 sRGB-Premul Resolve 会将落在半透明表面（`dst_a < 1.0`）上的抗锯齿字形边缘像素从伽马校正线性混合降级为朴素 sRGB alpha 混合，导致深色云母白字边缘墨量骤降 29%–63%（变细发虚），而浅色纯云母叠加此前无条件拉高的 `k = 0.85` 使黑字墨量暴涨至 1.77x–2.31x 并与浅色卡片产生 1.45x–1.95x 字重割裂。

## Decision

### 1. 透明窗口条件化 sRGB-Premul Resolve Pass（#1831）

- **严格条件化启用**：在 `crates/unbound-gpu/src/frame.rs` 中定义 `should_enable_srgb_premul_resolve(clear_alpha, composite_alpha)`，**仅当** `clear_alpha < 1.0 && composite_alpha == CompositeAlphaMode::PreMultiplied` 时启用离屏中转 + 最终全屏 Resolve Pass（`crates/unbound-gpu/shaders/srgb_premul_resolve.frag`）；不透明窗口及无 `PreMultiplied` 支持的 Wayland/Linux 路径严格零额外开销、直接绘制至交换链。
- **跨格式兼容与数学不变量**：
  - 全屏 Resolve 管线按 `vk::Format` 懒缓存，同时兼容 `B8G8R8A8_SRGB` 与 `R8G8B8A8_SRGB`；
  - 对 `a == 0.0` 输出零像素；
  - 对 `a >= 0.999999`（`a == 1.0` 不透明像素）严格恒等直通，避免任何 sRGB 往返误差；
  - 对 `0 < a < 1` 且无字形权重（`w <= 1e-6`）的纯 UI 像素先还原直通线性色 `straight_lin = clamp(src.rgb / a, 0.0, 1.0)`，转 sRGB 并按 `a` 预乘后经 `srgb_to_linear` 抵消硬件 sRGB 编码，使交换链字节严格满足 DWM 预乘协议：`Out_sRGB = C_sRGB * a + (1 - a) * Mica_sRGB`。

### 2. 移除 `a = 1/255` hack 并归一透明云母 WinUI 3 sRGB Alpha 语义（#1834）

- 移除 `crates/unbound-theme/src/win11.rs` 中的 `apply_transparent_mica_dark_calibration`（`a = 1/255` 临时 hack），替换为 `apply_transparent_mica_srgb_calibration`：
  - **深色透明云母**：在 `transparent_backdrop == true` 时将卡片、折叠展开体与导航选中态由不透明画布的线性 `veil` 映射回真实 WinUI 3 sRGB alpha（`CARD_BG = #0DFFFFFF`、`CARD_BG_HOVER = #14FFFFFF`、`CARD_BG_PRESSED = #08FFFFFF`、`EXPANDER_CONTENT_BG = #08FFFFFF`、`NAV_SELECTED = #0EFFFFFF`），在 `#202020` 云母上实测卡片抬升 `+11.4`（严格等价于既有 `+10..+13` 基线）。
  - **浅色透明云母**：浅色调色板原生保持 WinUI 3 真实 sRGB alpha（`CARD_BG = 70%` 白纱、`EXPANDER_CONTENT_BG = 50%` 白纱、`CONTROL_HOVER = #80F9F9F9` 半透明白纱、`CONTROL_STROKE_STRONG = #72000000` 约 `0.447` 灰），在 sRGB-Premul Resolve Pass 下直接精准合成且绝不溢出 `#FFFFFF`。
- 同步清理 `ThemeSet::standard()` 浅色调色板残留的 4 个深色硬编码令牌（`CONTROL_STROKE`、`CONTROL_STROKE_SECONDARY`、`CONTROL_STROKE_STRONG`、`CONTROL_THUMB_ON`）。

### 3. 解耦卡片悬停/按下语义令牌与下拉框鼠标展开边框（#1834）

- 新增 `Token::CARD_BG_HOVER`（Slot 150）与 `Token::CARD_BG_PRESSED`（Slot 151）：
  - 浅色对齐 WinUI 3 `CardBackgroundFillColorSecondary`（`#80F6F6F6`）与 `CardBackgroundFillColorTertiary`（`#60F0F0F0`）半透明柔白纱；
  - 深色保持现行提亮/压暗薄纱（不透明画布 `veil(20)` / `veil(8)`，透明云母 `#14FFFFFF` / `#08FFFFFF`）。
- `SettingsCard` 与 `SettingsExpander` 的悬停/按下底色统一消费 `Token::CARD_BG_HOVER` / `Token::CARD_BG_PRESSED`，彻底消除浅色卡片悬停改绘纯黑 `Token::HOVER` 导致的发灰发绿问题。
- `Select` 与 `ComboBox` 在鼠标点击展开态（`state.open`）保持 `Token::CONTROL_STROKE`（及底部 `CONTROL_STROKE_SECONDARY`），仅键盘 `focus_visible` 显示 `Token::OUTLINE_STRONG` 与双层焦点环。

### 4. 透明窗口抗锯齿字形线性等效 Resolve 契约（#1933 / #1934）

为彻底分离**半透明 UI 底板（sRGB-Premul）**与**抗锯齿字形覆盖率（伽马校正线性混合）**的双语义冲突，在透明预乘 Resolve 路径上补充条件化 `R8_UNORM` 字形权重 MRT 通道与比例线性等效求解：

- **条件化 `R8_UNORM` 辅助附件**：仅当 `needs_srgb_premul_resolve() == true` 时，与 `BackdropScratch` 并行分配同尺寸 `R8_UNORM` `glyph_weight` 附件（每帧首 Pass 清零 `0.0`）。不透明窗口及不支持 `PreMultiplied` 合成的平台严格保持单附件路径，零显存、零带宽、零管线变化。
- **全管线双附件匹配约束（Vulkan 验证层零告警）**：所有绘制于 `BackdropScratch` 的图形管线（`uber_normal`、`uber_additive`、`uber_alpha_erase`、`opaque_core`、`backdrop_erase`、`backdrop`、`exploded_uber` 及诊断管线）按 `(color_format, has_glyph_weight)` 区分缓存；当 `has_glyph_weight == true` 时，`PipelineRenderingCreateInfo`（`[color_format, R8_UNORM]`）与 `PipelineColorBlendStateCreateInfo` 均严格提供 2 个附件状态：
  - `uber.frag` 与 `exploded_uber.frag` 声明 `layout(location = 1) out vec4 out_glyph_w;`：仅 `prim_type == PRIM_GLYPH || (flags & FLAG_MSDF) != 0u` 写入 `vec4(alpha, 0.0, 0.0, alpha)`，其余图元（含 `PRIM_GLYPH_COLOR`、`PRIM_IMAGE`、`PRIM_ROUNDED_RECT`）写入 `vec4(0.0, 0.0, 0.0, alpha)`；附件 1 混合状态为 `ONE / ONE_MINUS_SRC_ALPHA`、`color_write_mask = R`（实现 `dst_w = src_w + dst_w * (1 - alpha)`），上层半透明底板覆盖底层文字时自动按 `1 - alpha` 衰减权重；
  - `opaque_core` 附件 1 设空写掩码；
  - `backdrop_erase` 与 `uber_alpha_erase` 附件 1 采用 `ZERO / ONE_MINUS_SRC_ALPHA`、`color_write_mask = R` 衰减或清零底层字形权重，`backdrop`（Pass 2）附件 1 设空写掩码，防止亚克力浮层下方字形权重泄露。
- **`glyph_alpha` 恢复标定基线**：`uber.frag` 与 `exploded_uber.frag` 逐行一致恢复 `#460` 标定公式 `light_text ? pow(c, 1.05) : c + 0.55 * c * (1.0 - c)`，消除浅底不透明与透明文字的统一过粗偏移。
- **名义背板参考色与比例线性等效求解**：`srgb_premul_resolve` 通过 16B `PushConstants`（`SrgbPremulResolvePush { nominal_backdrop_linear }`）传入 `Renderer::surface_color`（自动跟随深色 `#202020` / 浅色 `#F3F3F3` / 高对比度主题，零新增公共 API），同步采样颜色缓冲（binding 0）与权重缓冲（binding 2）：
  - `w <= 1e-6`：严格走既有 sRGB-Premul 输出，保持半透明 UI 底板与圆角 SDF 边缘零回归；
  - `w > 1e-6`：计算字形占比 `t = clamp(w / max(a, 1e-6), 0.0, 1.0)` 与线性等效目标色 `target_srgb = linear_to_srgb(buf_rgb + (1 - a) * M_lin)`，逐通道求解最小有效预乘 `(rgb_lin_sw, a_lin)` 满足 `rgb_lin_sw + (1 - a_lin) * M_srgb == target_srgb`，最终按 `mix(srgb_premul, lin_premul, t)` 输出。
- **高对比度极值防除零与合法预乘不变量**：逐通道求 `a_lin` 下界时，对纯黑背板（`M_srgb[i] <= 1e-5`）跳过 `1 - target_srgb[i] / M_srgb[i]` 分支，对纯白背板（`M_srgb[i] >= 1 - 1e-5`）跳过 `(target_srgb[i] - M_srgb[i]) / (1 - M_srgb[i])` 分支，并强制钳位满足 `0.0 <= rgb_sw[i] <= a_out <= 1.0`，杜绝 `NaN`/`Inf` 或超界预乘字节。

## Consequences

- **正面收益**：
  - 深浅双主题透明云母下的半透明 UI 底板继续统一至真实 WinUI 3 sRGB alpha 语义（零溢出、悬停自然柔和、边框清晰）；
  - 深浅双主题在纯云母、半透明卡片与不透明底板三类表面上的抗锯齿字形归一化墨量统一收敛至 WinUI 3 线性参考基准（相对误差 `< 2%`），彻底消除深色变细发虚与浅色发糊割裂；
  - 不透明窗口及不支持 `PreMultiplied` 合成的平台严格保持单附件零额外开销。
- **成本与边界**：
  - 仅在透明 `PreMultiplied` 窗口路径额外分配一张同尺寸 `R8_UNORM` 附件（约 `1 byte/px`）及双附件管线缓存变体；
  - 比例线性等效求解以当前主题名义背板色 `Renderer::surface_color` 作为背景估计，当壁纸实际色调与名义云母存在色偏时仍保持亚像素级微小误差（典型 `±12/255` 色偏下 `< 3.3%`）。
- **与 `ADR-0085` 联动**：`SurfaceChrome::card` 与 `SurfaceRecipe` 在透明云母与不透明窗口上共用同一套语义令牌契约，无需在控件层编写任何平台或透明态分支。
