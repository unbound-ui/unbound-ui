# ADR 0128：透明窗口条件化 sRGB-Premul Resolve 契约与透明云母令牌归一

- **Status**: accepted
- **关联议题**：#1830（主 Spec）、#1831、#1834
- **演进关系**：与 `ADR-0085`（全局表面材质体系与 `SurfaceChrome`）互引，承接 `ADR-0112`（连续后景强度与高对比度/关透明降级）及 `ADR-0127`（瞬态亚克力明暗双主题配方）。

## Context

在原生 Windows 11 云母（Mica / Tabbed）透明背板窗口中，`unbound-gpu` 交换链格式为 `B8G8R8A8_SRGB`（或回退 `R8G8B8A8_SRGB`），窗口清屏 `clear_alpha < 1.0`，并采用 DWM `CompositeAlphaMode::PreMultiplied` 合成协议。

此前渲染管线将半透明图元在线性空间混合后直接写入 `*_SRGB` 交换链附件：硬件对预乘 RGB 执行 `linear_to_srgb(C_lin * a)` 编码，而 Alpha 通道保持线性值 `a`。DWM 随后在 sRGB 空间执行 `Out_sRGB = RGB_swapchain + (1 - a) * Mica_sRGB`，造成三类系统性失真：

1. **浅色白色半透明薄纱溢出截断为纯白 `#FFFFFF`**：在浅色云母（`Mica_sRGB ≈ 0.94`）上，任意白色半透明层在 `a ∈ [0.02, 0.99]` 时均满足 `a^(1/2.2) + (1 - a) * 0.94 > 1.0`，导致 `CARD_BG`、`EXPANDER_CONTENT_BG` 与控件填充完全丧失云母通透质感。
2. **浅色黑色半透明薄纱被压暗 2–3 倍**：为不透明 `#F3F3F3` 反解的高线性 alpha（如 `CONTROL_STROKE_STRONG`、`HOVER`）在透明云母上失去线性混合的 gamma 提亮，呈现近纯黑描边或发灰发绿的暗块。
3. **深色透明云母被迫依赖 `a = 1/255` 临时 hack**：`crates/unbound-theme/src/win11.rs` 此前通过 `apply_transparent_mica_dark_calibration` 将深色 `CARD_BG` / `EXPANDER_CONTENT_BG` / `NAV_SELECTED` 硬压至 `a = 1/255`，深浅两套透明云母语义分裂。

此外，`SettingsCard` 与 `SettingsExpander` 在悬停/按下态直接以 `Token::HOVER` / `Token::PRESSED`（浅色为黑色薄纱）替换 `Token::CARD_BG`，在浅色透明云母上导致整张卡片悬停瞬间变暗发灰绿。

## Decision

### 1. 透明窗口条件化 sRGB-Premul Resolve Pass（#1831）

- **严格条件化启用**：在 `crates/unbound-gpu/src/frame.rs` 中定义 `should_enable_srgb_premul_resolve(clear_alpha, composite_alpha)`，**仅当** `clear_alpha < 1.0 && composite_alpha == CompositeAlphaMode::PreMultiplied` 时启用离屏中转 + 最终全屏 Resolve Pass（`crates/unbound-gpu/shaders/srgb_premul_resolve.frag`）；不透明窗口及无 `PreMultiplied` 支持的 Wayland/Linux 路径严格零额外开销、直接绘制至交换链。
- **跨格式兼容与数学不变量**：
  - 全屏 Resolve 管线按 `vk::Format` 懒缓存，同时兼容 `B8G8R8A8_SRGB` 与 `R8G8B8A8_SRGB`；
  - 对 `a == 0.0` 输出零像素；
  - 对 `a >= 0.999999`（`a == 1.0` 不透明像素）严格恒等直通，避免任何 sRGB 往返误差；
  - 对 `0 < a < 1` 像素先还原直通线性色 `straight_lin = clamp(src.rgb / a, 0.0, 1.0)`，转 sRGB 并按 `a` 预乘后经 `srgb_to_linear` 抵消硬件 sRGB 编码，使交换链字节严格满足 DWM 预乘协议：`Out_sRGB = C_sRGB * a + (1 - a) * Mica_sRGB`。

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

## Consequences

- **正面收益**：深浅双主题透明云母彻底统一至真实 WinUI 3 sRGB alpha 语义；浅色卡片恢复云母通透感、悬停自然柔和、输入框与下拉框边框告别近黑粗框；不透明窗口与深色主题保持零退化。
- **与 `ADR-0085` 联动**：`SurfaceChrome::card` 与 `SurfaceRecipe` 在透明云母与不透明窗口上共用同一套语义令牌契约，无需在控件层编写任何平台或透明态分支。
