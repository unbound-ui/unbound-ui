# ADR-0094: 统一超椭圆圆角系统与全局圆角语义架构

**Status**: accepted

我们为 `unbound-ui` 建立跨 `unbound-math`、`unbound-theme`、`unbound-gpu`、`unbound-input`、`unbound-widgets`、`unbound-settings`、`unbound-app`、`unbound-platform` 与 `unbound-ui` 的**统一超椭圆圆角系统（Unified Superellipse Corner System）**，用于将散落各处的硬编码像素圆角常量升级为正交可控的语义圆角角色、全局尺度与连续曲率模型，在零图元扩容前提下支持直角、切角（Bevel）、标准 CSS 圆弧（$n = 2$）、小米原研哉 Alive（$n = 3$）、iOS Squircle（$n = 4.5$）以及 $[1.0, 10.0]$ 连续超椭圆曲率，并打通渲染、裁剪、模糊背板、CPU 命中测试与 Win11 DWM 窗口边框的全链路同步。

## 背景

此前引擎仅支持标准 $L_2$ 圆弧（$n = 2$），且存在四类结构性局限：

1. **硬编码圆角常量分散**：`CARD_RADIUS`、`CONTROL_RADIUS`、`OVERLAY_RADIUS` 等常量散落在控件与业务代码中，无法在外观设置里一键切换整套应用的圆角尺度或直角模式。
2. **缺少 G2 连续曲率支持**：标准圆弧在直线边与圆弧衔接处仅有 $G^1$ 切线连续、曲率发生阶跃突变，视觉上存在明显“折角感”，无法满足现代桌面/移动端（如小米 Alive $n = 3$、iOS Squircle $n = 4.5$）对平滑肩部过渡的审美诉求。
3. **语义圆角与结构正圆耦合**：全局缩放或切至直角模式时，若粗暴将所有图元半径归零，会连带破坏单选按钮圆点、开关胶囊滑块、头像圆环等结构性正圆控件。
4. **渲染与命中脱节风险**：若仅在片元着色器中修改圆角曲率而 CPU 命中与裁剪仍使用 $L_2$ 公式，高曲率角部会出现“看得见却点不到”或裁剪与边框错位的像素偏差。

## 核心决策

### 1. 数学模型与跨端单一事实源（`unbound-math::corner`）

- 采用第一象限超椭圆隐式方程 $|x|^n + |y|^n = 1$，将指数约束在 $n \in [1.0, 10.0]$：
  - $n = 1.0$：切角（Bevel，$L_1$ 范数）；
  - $n = 2.0$：标准 CSS 圆弧（$L_2$ 范数，$G^1$ 连续）；
  - $n = 3.0$：小米原研哉 Alive 曲线（$G^2$ 连续曲率）；
  - $n = 4.5$：iOS Squircle 连续曲率（$G^2$ 连续曲率）。
- 提供与 CSS `corner-shape: superellipse(K)` 对齐的双向对数映射 $K = \log_2 n$（`corner_n_to_css_k` / `css_k_to_corner_n`）。
- 在 `unbound-math::corner::sd_superellipse_box` 中实现按象限选半径（`[TL, TR, BR, BL]`）的归一化梯度除法超椭圆 SDF：先以 $m = \max(u_x, u_y)$ 归一化规避大 $n$ 幂次溢出，再除以解析梯度模长 $g = \|\nabla f\|$ 获得近似欧氏距离；`common.glsl`、`uber.frag` 与 `backdrop.frag` 严格逐项镜像该公式。

### 2. 零扩容 6-bit 编解码与 80B 裁剪节点对齐（`unbound-gpu`）

- **`GpuPrimitiveInstance` 严格维持 64B 缓存行体积**：复用 `prim_type_and_flags` 的第 `8..=15` 位——bits `8..=9` 存放 2-bit `BlendMode`（4 种混合模式恰好满载），bits `10..=15` 存放 6-bit 超椭圆圆角编码 `corner_curve_u6`（`0..=63`）：
  - `0`：标准 CSS 圆弧（$n = 2.0$，零初始化向后兼容）；
  - `1`：切角 Bevel（$n = 1.0$）；
  - `2`：小米 Alive（$n = 3.0$）；
  - `3`：iOS Squircle（$n = 4.5$）；
  - `4..=63`：在 $K = \log_2 n \in [0, \log_2 10]$ 上均匀分布的 60 档对数刻度。
- CPU 侧所有配置、主题解析与命中测试统一调用 `canonicalize_corner_n(n) = decode_corner_n_u6(encode_corner_n_u6(n))`，确保 CPU 与 GPU 消费的 $n$ 按比特完全一致。
- **`GpuClipNode` 扩容至 80B 并锁死 std430 对齐**：在 `radii_1` 之后追加 `corner_n: [f32; 2]`（对应双圆角父级槽位 `[slot0_n, slot1_n]`，默认 `[2.0, 2.0]`）与显式尾部填充 `_pad: [u32; 2]`，维持 16 字节对齐与 `Pod` 零隐式填充契约，并由 `data.rs` 单元测试同步校验 GLSL `struct ClipNode` 成员偏移。
- **背板模糊推送常量透传**：`BackdropCompositePush::params.w` 承载 `corner_n`（`<= 0.0` 安全回退 `2.0`），确保亚克力/云母裁切边缘与前景描边像素级贴合。

### 3. 着色器分级快路径与高保真防伪影策略（`common.glsl` / `uber.frag` / `backdrop.frag`）

- **标准圆弧零开销快路径**：当 `r <= 1e-4`、`n <= 0.0` 或 `|n - 2.0| < 1e-3` 时直接走传统 `length(max(q, 0.0))` 欧氏公式，默认 `CssRound` 模式下零额外 `pow()` 开销。
- **粗描边内缩等宽修正**：当非标准圆弧且边框宽度 `bw > 1.5 && |n - 2.0| >= 0.05` 时，内轮廓改由缩进尺寸与半径 `(half_size - bw, radii - bw)` 独立求值 `sd_superellipse_box`，消除单纯距离偏移 `sd + bw` 在高 $n$ 角部产生的厚薄不均。
- **远场阴影各向同性钳制**：高 $n$ 超椭圆在远场等值线容易出现对角线折痕，因此外阴影与内阴影在 `corner_n > 4.5` 时将阴影距离场指数封顶至 `4.5`，兼顾柔和发散与边缘贴合。
- **外凹圆角（`PRIM_CONCAVE_CORNER`）联动**：同步接入超椭圆距离求值；当半径退化为 `r <= 1e-4`（直角模式）时直接将覆盖率归零，不产生残留孤立像素。

### 4. 语义圆角角色、`CORNER_EXEMPT` 显式豁免与命中同步

- 在 `unbound-theme::corner` 定义正交的 `CornerPreset`（5 档）、`CornerRadiusScale`（4 档：`0.0x / 0.75x / 1.0x / 1.5x`）、`CornerSettings`、10 类语义 `CornerRole`（`Control / Card / Nav / Capsule / ItemSelected / Overlay / Dialog / Badge / Tooltip / Pill`）、局部 `CornerOverride` 逃生舱与 `CornerContext` 解析器；旧 `typography::geometry::*_RADIUS` 常量标记 `#[deprecated]` 并转发至 `CornerRole::*.base_radius()`。
- **`PrimFlags::CORNER_EXEMPT`（`prim_type_and_flags` 第 31 位）**：显式声明某图元豁免全局圆角缩放与曲率覆写。`CornerRole::Pill`（单选圆点、开关滑块/胶囊轨道、圆形头像等）以及展厅多曲率并排对比样本自动置位该标记，确保即便全局切换至 `Sharp` 或 `None`，正圆控件依然保持圆润。
- **统一提交与命中同步**：`SceneCollector` 在收集阶段将当前帧 `CornerContext` 一致应用到非豁免图元、`GpuClipNode`、`BackdropRequest` 以及 `unbound-input` 的 `HitRegion`（`Shape::Rounded { radii, corner_n }`）与 `ClipRect`，保证视觉轮廓与指针命中边界零偏差。

### 5. OS 原生窗口圆角离散映射边界（`unbound-platform`）

- Windows 11 DWM（`DWMWA_WINDOW_CORNER_PREFERENCE`）仅提供 3 档离散窗口圆角枚举，无法表达连续超椭圆指数。为此在 `unbound-theme` 引入 `WindowCornerTier`，建立确定性映射：
  - `Sharp` 预设或 `CornerRadiusScale::None` → `WindowCornerTier::DoNotRound`（`DWMWCP_DONOTROUND`）；
  - `CornerRadiusScale::Compact` → `WindowCornerTier::RoundSmall`（`DWMWCP_ROUNDSMALL`）；
  - `CornerRadiusScale::Standard` / `Generous` → `WindowCornerTier::Round`（`DWMWCP_ROUND`）。
- 当窗口处于 `WindowBackdropMaterial::Transparent` 透明异形窗模式时，运行时强制维持 `DWMWCP_DONOTROUND`（同时保留每窗配置以便退出透明模式后恢复），防止系统圆角遮罩误裁切透明内容。

## Considered Options

1. **将 `GpuPrimitiveInstance` 从 64B 扩至 80B 以直接存储 `f32 corner_n`**：实现最直观，但会打破全引擎按 64B 缓存行调优的图元内存布局，使每帧显存带宽与实例缓冲膨胀 25%。最终选择复用 `prim_type_and_flags` 空闲 6 位，兼顾 4 档精确预设与 60 档连续对数刻度。
2. **按圆角半径启发式推断（例如 `r >= min(w, h) * 0.45`）自动豁免圆形控件**：容易误伤大圆角方卡片或小尺寸按钮，且在动态尺寸变化时引发豁免抖动。最终采用显式语义角色 `CornerRole::Pill` 与 `PrimFlags::CORNER_EXEMPT` 标志位。
3. **仅在顶层窗口通过自绘裁剪模拟连续超椭圆窗口外框**：会丢失 Win11 DWM 原生阴影、贴靠与合成器加速，且在无边框缩放边缘引入额外 Alpha 混合成本。最终采用“窗口外框走 DWM 3 档离散映射 + 客户区全量走超椭圆 SDF”的分层边界。

## Consequences & Verification

- **向后兼容**：默认 `CornerSettings::default()` 为 `CssRound (n = 2.0)` + `Standard (1.0x)`，`GpuPrimitiveInstance` 零值编码 `0` 自动解码为 `2.0`，现有控件与像素差分基线零回归。
- **验证矩阵**：
  - `unbound-math::corner` 单元测试覆盖 4 档精确预设往返、60 档单调性、非有限输入防御、`n = 2` 零偏差以及 45° 对角边界符号一致性；
  - `unbound-gpu::data` 单元测试锁定 `GpuPrimitiveInstance` 64B、`GpuClipNode` 80B 与 `common.glsl` std430 成员偏移；
  - `unbound-input::hit` 单元测试验证 `Sharp / Bevel / Round / Xiaomi / iOS` 五档命中与 `ClipRect` 边界区分；
  - `unbound-theme::corner` 与 `unbound-platform::win32_frame` 测试覆盖序列化兼容、语义角色解析、`WindowCornerTier` 映射与透明窗 `DoNotRound` 保护；
  - Showcase 新增设计指南专题页 `PageId::Corners`（超椭圆数学实验室、全局控件联动墙与一键应用、粗描边/阴影/裁剪三联放大检视台）供人工目检与实时交互验证。
