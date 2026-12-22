# 应用内亚克力材质管线与多段后景切分

**Status**: accepted

我们为 `unbound-ui` 确立了独立的 **应用内亚克力（In-App Acrylic）** 渲染与控件体系：在 `unbound-gpu` 采用单轮 `R16G16B16A16_SFLOAT` 高精度 Dual-Kawase 金字塔（1~5 级解析推导，每级无混叠偏移约束在 `0.5..=1.75` 纹素，替代旧 3 轮 8-bit UNORM 过度扩散管线）并在 `backdrop.frag` 中完成明度混合（Luminosity Blend）、色调叠层（Tint）与程序化微噪点（Noise）合成；按去重升序 `split_z`（上限 4 段）执行多段后景切分；通过 `unbound-theme` 语义预设与 `unbound-widgets` 统一浮层底板原语，默认对 `Menu`、`Popover`、`ComboBox`、`HoverCard` 等瞬态浮层启用应用内亚克力，并在高对比度或透明效果关闭时无抖动回退到纯色底板。

## 两 Pass 精确预乘合成（透明/DWM 后景防漏字）

当窗口启用原生 DWM Mica / Tabbed / Transparent 后景时，颜色附件清屏为 `clear_alpha = 0.0`（预乘 `(0, 0, 0, 0)`）。若下层仅有稀疏高对比内容（如卡片文字），大半径 Dual-Kawase 模糊后 `bg_cov = texel.a` 极低，`effective_alpha < 1.0`；旧单 Pass 直通混合（`SRC_ALPHA / ONE_MINUS_SRC_ALPHA`）会把 `(1 - effective_alpha) * SHARP_DST` 透射进亚克力浮层内部，导致底层未模糊锐利文字穿透。

为此，`unbound-gpu` 将后景合成拆分为同一动态渲染 Pass 内逐请求顺序执行的两条管线（通过 `backdrop.frag` 特化常量 `BACKDROP_PASS_MODE` 复用同一着色器模块，**零 `dualSrcBlend` 硬件特性依赖**，在 Lavapipe / SwiftShader 与全桌面 GPU 上行为严格一致）：

1. **Pass 1（`backdrop_erase`，`BACKDROP_PASS_MODE = 1`）**：
   - 计算圆角矩形 SDF 覆盖率 `cov = clamp(0.5 - sd, 0.0, 1.0)`，输出 `vec4(0.0, 0.0, 0.0, cov)`；
   - Color 与 Alpha 混合状态均为 `ZERO / ONE_MINUS_SRC_ALPHA`，将目标像素精确擦除为：
     $$\text{dst}' = \text{dst} \cdot (1 - \text{cov})$$
2. **Pass 2（`backdrop_composite`，`BACKDROP_PASS_MODE = 0`）**：
   - 亚克力分支输出预乘 `vec4(srgb_to_linear(final_srgb) * effective_alpha * cov, effective_alpha * cov)`；
   - 纯模糊回退分支（`tint_op <= 0 && lum_op <= 0 && noise_op <= 0 && sat <= 0`）输出预乘 `texel * cov`；
   - Color 与 Alpha 混合状态均为 `ONE / ONE`，合成结果为：
     $$\text{dst}'' = \text{dst} \cdot (1 - \text{cov}) + \text{src}_{\text{premul}} \cdot \text{cov}$$

**数学不变量**：
- 圆角内部（`cov == 1.0`）：100% 抹除未模糊 `SHARP_DST`，同时保真输出预乘 `(final_linear * effective_alpha, effective_alpha)`，实底上 `effective_alpha == 1.0`，透明 DWM 穿透区保留半透明通透感；
- 圆角边缘（`0 < cov < 1`）：严格满足几何抗锯齿（AA）线性插值守恒；
- 同分段多背板重叠时按「单请求先擦除后合成」顺序录制，保持画家算法正确叠加；
- **渐隐不透明度预乘调制（`BackdropCompositePush.fade_opacity`）**：80 字节 `BackdropCompositePush` 携带 `fade_opacity: f32`（由 `SurfaceChrome::with_opacity` 传入），在 Pass 1（`backdrop_erase`）与 Pass 2（`backdrop`）同步调制覆盖率 `cov *= push.fade_opacity`，确保亚克力浮层（如 `Toast` 退场弹簧）在淡出过渡帧内与未模糊 `SHARP_DST` 平滑混合且无黑边。

## Considered Options

1. **纯半透明纯色底板叠在原始 2 级模糊上**：实现改动最小，但在浅色或高饱和底层内容上容易导致前景文字对比度崩坏、深色区域出现 8-bit 色带，且无法保留柔和的色彩晕染质感。
2. **对所有弹窗强制启用越界原生系统子窗（DWM 桌面亚克力）**：原生子窗无法采样主窗口内部 GPU 已绘制的画布与图标内容，无法呈现菜单悬浮于应用内容之上时的实时应用内透色模糊。
3. **单次 `min(split_z)` 全局切分**：当侧边抽屉上方再弹出右键菜单或主菜单弹出子菜单时，上层浮层会直接透穿到最底层主场景，无法模糊其下方的浮层表面。
4. **使用 Dual-Source Blending（`dualSrcBlend`）单 Pass 替换混合**：需要探测并启用 `VkPhysicalDeviceFeatures::dual_src_blend` 并维护无特性回退管线，增加驱动兼容性与双管线维护成本；两 Pass `backdrop_erase` + `ONE / ONE` 数学完全等价且零特性依赖。
5. **在透明底上强制输出不透明 `effective_alpha = 1.0`**：虽可遮盖 `SHARP_DST`，但会破坏原生 DWM Mica 上亚克力浮层的半透明通透感。

## Consequences

- **单层零额外开销，多层物理正确**：普通单浮层帧仅产生 1 个 `split_z` 分段，与既有两趟绘制保持相同 Pass 数；嵌套浮层最多拆分为 `MAX_BACKDROP_TIERS = 4` 段，超出上限时超限高层严禁合并至第 4 段（避免提前合成导致高层背景被中间层图元覆盖），改为自动降级为不透明 `Solid`（`Token::ACRYLIC_FALLBACK`）实底随对应高层 `UiPass` 绘制。
- **透明底零漏字与零硬件特性门禁**：两 Pass 擦除+预乘合成在同一动态渲染 Pass 内完成，彻底杜绝透明/DWM 背景下未模糊 `SHARP_DST` 透射，且不引入 `dualSrcBlend` 特性要求。
- **物理参数与主题解耦**：`unbound-gpu::BackdropRequest` 仅持有物理材质参数（色调、不透明度、明度混合、噪点、饱和度、模糊半径与圆角），全零时严格兼容旧纯模糊行为；`unbound-theme` 负责深/浅/高对比度配色与 `AcrylicPreset`（`Transient` / `Pane` / `Solid`）映射。
- **主窗视口优先 GPU 合成与禁止静态原生弹窗降级**：凡留在主窗 GPU 管线内联绘制的 `Flyout` 与瞬态浮层，未设显式 `surface_override` 时默认继承全局材质（深色主题默认应用内亚克力），**禁止仅凭 `prefer_native_popup` 声明位对主窗内联绘制浮层做静态降级**。仅当浮层真正脱离主窗进入独立 OS 原生子窗渲染、后景分层秩达到 `MAX_FLYOUT_BACKDROP_TIERS` 上限、处于拖拽/缩放过渡帧，或命中高对比度/透明效果关闭等无障碍降级时，才自动切换为 `SurfaceStyle::Translucent` / `Token::ACRYLIC_FALLBACK` 回退底板；显式 `surface_override` 始终保持最高优先级。
- **与窗口后景边界清晰**：窗口级桌面合成/壁纸后景继续归属 `unbound-backdrop`（术语“窗口后景”），应用内浮层与面板的实时下层模糊归属本体系（术语“应用内亚克力”），两者互不混淆。

## 后续修订注记（#2227 / #2229 / #2230）

- **`MAX_BACKDROP_TIERS = 4` 超限高层安全降级替代错位合批**：当同帧去重正值 `split_z` 数量超过 `MAX_BACKDROP_TIERS = 4` 时，`SceneCollector::enforce_backdrop_tier_budget` 与 `collect_backdrops_for_theme` / `plan_tier_backdrop_pyramids` / `backdrop_overlay_split_tiers` 严禁将第 5+ 层 `BackdropRequest` 合并进低层 `tiers[3]` 提前合成；改为剔除超限高层 `BackdropRequest` 并将对应 `SurfaceChrome` 主底板自动降级为不透明实底（`Token::ACRYLIC_FALLBACK`、`opacity = 1.0`），同步刷新 `OverlaySurfaceAuditRecord` 以保持零幽灵透明底板与零错位遮挡。
- **审计与离屏像素守卫**：`OverlayStackAudit` 新增 `BackdropSplitAlignment` 不变量（校验去重正值 `split_z <= MAX_BACKDROP_TIERS` 且与所属主底板 `z` 严格一致），并在 `OffscreenTestHarness` 中以 5 层并发亚克力浮层复合场景做 L3 离屏 Vulkan 背景像素回归断言。

## 后续修订注记（#2726：4 B/px 降档与半分辨率起跳）

- **像素格式由 `RGBA16F`（8 B/px）降档为 4 B/px**：桌面 Mica / Acrylic 大半径低频模糊无 HDR 负值与超高光硬需求，改用 `B10G11R11_UFLOAT_PACK32` 作为首选 4 B/px 格式；在不支持 `STORAGE_IMAGE | SAMPLED_IMAGE_FILTER_LINEAR` 或软光栅化（如 Lavapipe）的设备上自动回退 `R8G8B8A8_UNORM`，保障无头与软光栅测试零回归。
- **金字塔 L0 从半分辨率起跳并接入子分配器**：取消全分辨率 `full` 中间纹理，L0 直接为 `width/2 × height/2`（仍保留 256px 桶对齐与 `DEFAULT_BLUR_IDLE_RECLAIM_FRAMES = 120` 延迟回收），纹理内存经 `#2725` 轻量块式子分配器分配。以 `1024×1024`（5 级）为例，金字塔理论分配字节由 `~10.66 MiB` 压降至 **`1,396,736 B`（`~1.33 MiB`）**，远低于 `3.5 MiB` 预算门禁。
- **精度与色带取舍**：
  - `B10G11R11_UFLOAT_PACK32` 保留 10/11 位浮点动态范围（R/G 5 位尾数、B 4 位尾数，无符号无 Alpha 通道），可避免 `> 1.0` 亮度截断与明显暗部色带；若在透明后景场景下需要保留 Alpha 通道，则须通过着色器侧或 `R8G8B8A8_UNORM` 路径补齐。
  - `R8G8B8A8_UNORM` 回退路径完整保留 8-bit Alpha，但在深色平滑渐变上存在轻微 8-bit 色带风险，继续依赖 `backdrop.frag` 的 Interleaved Gradient Noise 程序化微噪点（典型强度 `0.015..=0.025`）缓解。
  - 半分辨率起跳配合双线性放大对大半径模糊视觉影响可忽略，后续需同步将 `backdrop.frag` 采样坐标与 `r11f_g11f_b10f` 计算着色器存储格式对齐。
