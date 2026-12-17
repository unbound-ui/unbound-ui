# ADR-0115：框架级柔和流光骨架屏、分级加载门控（`LoadingTierPolicy`）与解析旋转加载按钮

- **状态**：已采纳（2026-12-14；2026-12-16 演进补充全局加载延迟策略、`TreeView` 原生骨架行与 Fluent 2 预乘扫光/物理统一波前/`TileGrid` 预设）
- **关联工单**：`unbound-ui/unbound-ui#1618`、`#1619`、`#1620`、`#1885`、`#1887`、`#1888`、`#2022`、`#2023`、`#2024`、`#2025`
- **关联 ADR**：ADR-0024（虚拟化导航 `TreeView` 契约）、ADR-0037（动效令牌与 `MotionPolicy`）、ADR-0062（`ScrollPersistence` 与延迟滚动恢复）、ADR-0107（声明式动画保活与局部重绘）、ADR-0110（内容切换宿主与 `LoadingGateState`）、ADR-0123（五分类动效策略与强制显式传入）

## 背景

ADR-0110 已在 `unbound-widgets` 与 `unbound-app` 中建立了通用骨架预设（`SkeletonPreset`）与单级防闪烁加载门控（`LoadingGateState`），但在真实异步桌面应用的高频交互中仍存在四类体验与能效瓶颈：

1. **硬边扫光块视觉粗糙**：既有 `SkeletonDesc` 在底色圆角矩形之上叠加第二个往返平移的小矩形块模拟扫光，存在明显硬边与额外图元开销，无法呈现 Fluent 2 柔和羽化的宽幅流光带。
2. **单级加载策略难以兼顾中短耗时与长耗时任务**：固定 `delay_ms` 后只能展示单一占位形态，缺少“静默窗（< T1）→ 轻量化即时反馈（T1，如 `Spinner`）→ 慢加载结构化骨架屏（T2）”的分级升级机制，且如果分级状态机在 T1 与 T2 间重复计提 `min_visible_ms` 会拖慢内容就绪展示。
3. **延迟窗与减弱动效下的空转功耗风险**：若静默延迟期（`PendingDelay`）或减弱动效模式下依赖连续 60fps 帧循环轮询计时器，将违背静止 0-FPS 零功耗契约。
4. **按钮加载态仍停留在静态圆环**：`ButtonDesc::with_loading(true)` 原先发射静态 360° `PrimType::Stroke`，缺乏旋转反馈，且未接入 `UiWidget::tick` 与 Tier 2 直接补丁通道。

## 决策

### 1. `unbound-gpu` 对称钟形包络渐变原语（`GRADIENT_FLAG_MIRRORED` / `GRADIENT_MIRRORED`）

- 在 `GpuPayload::flags` 中新增正交标志位 `GRADIENT_FLAG_MIRRORED = 1 << 1`（同步导出语义别名 `GRADIENT_MIRRORED`），与 `GRADIENT_FLAG_DIRECT_RGBA = 1 << 0` 正交共存。
- 提供 `GpuPayload::gradient_linear_mirrored`、`gradient_linear_rgba_mirrored`、`with_gradient_mirrored` 与 `is_mirrored_gradient`。
- 在 `shaders/common.glsl`、`shaders/uber.frag` 与 `shaders/exploded_uber.frag` 的 `FLAG_GRADIENT_LINEAR` 分支内，当 `(pl.flags & GRADIENT_FLAG_MIRRORED) != 0u` 时对钳制后的线性参数 `t ∈ [0, 1]` 施加对称钟形包络：
  $$u = \mathrm{smoothstep}(0, 1, 1 - |2t - 1|)$$
  实现两端平滑羽化回底色、中段峰值柔和过渡至高光色（`0 → 高光 → 0`），并保留既有的指数偏置与 1 LSB 蓝噪声抖动。
- `shaders/spv/uber.frag.spv` 与 `shaders/spv/exploded_uber.frag.spv` 同步经 `glslc --target-env=vulkan1.3 -O` 编译并通过 `spirv-val` 校验签入，确保无 SDK 环境的预编译回退与源码严格一致。

### 2. 柔和流光骨架屏与全局同步相位（`SkeletonDesc` / `ShimmerClock`）

- `SkeletonDesc::render_with_policy` 在启用动效且 `!policy.reduced_motion` 时，将单个骨架块收敛为 **1 个 `PrimType::RoundedRect`（置位 `PrimFlags::GRADIENT_LINEAR`）+ 1 条 `GpuPayload::gradient_linear_mirrored` 载荷**：
  - 扫光带从归一化左侧 `[-band_w, 0.0]` 单向平滑扫过至 `[1.0, 1.0 + band_w]`，天然沿圆角精确裁切，彻底消除硬边；
  - 跨帧图元数与载荷数严格恒定（1 + 1），完全兼容 Tier 2 直接补丁通道；
  - `policy.reduced_motion == true` 或静态模式下回退为 1 个纯底色块（0 载荷）。
- 新增 `SkeletonDesc::with_shared_phase(Option<f32>)` 与 `LoadingPlaceholder::with_shared_phase(Option<f32>)`，支持运行时通过统一的 `ShimmerClock` 注入全局同相扫光相位，使同屏多个骨架块同步波动。
- `LoadingPlaceholder::render` 逐块合并并重映射 `extra_payload_idx`，保证多块骨架预设下每块独立绑定自身渐变载荷。

### 3. 分级加载策略与 0-FPS 离散唤醒契约（`LoadingVisualStrategy` / `LoadingTierPolicy`）

- 新增 `LoadingTier::{Initial, Escalated}`、`LoadingVisualStrategy::{Spinner, Skeleton(SkeletonPreset), Custom, Escalating { initial, slow, escalate_after_ms }}` 与 `LoadingTierPolicy`（提供 `silent_then_spinner`、`silent_then_skeleton`、`tiered_spinner_to_skeleton`、`immediate_spinner`、`immediate_skeleton` 等便捷构造器）。
- `LoadingGateConfig` 保持 `Copy` 纯值属性并新增 `escalate_after_ms: Option<u32>`，与 `LoadingTierPolicy::gate_config()` 无损衔接。
- **跨 T1/T2 共享单次 `min_visible_ms` 预算**：`visible_elapsed` 自首次显现（T1）起单调累计，升级至 T2 时**绝不归零**，避免在 T2 刚升级后再次强制罚等。
- **离散唤醒与连续动画解耦**：
  - `LoadingGateState::next_discrete_wake_ms(&self) -> Option<u32>` 在 `PendingDelay`（距 T1）、`Visible` 初始层（距 T2）以及数据已就绪但未满 `min_visible_ms` 时返回精确剩余毫秒数，到期推进后自动清空为 `None`，供运行时以 `AnimationDemand::After` 实现 0-FPS 单次精确唤醒；
  - `LoadingGateState::needs_continuous_animation(&self, policy: MotionPolicy) -> bool` 仅在 `Visible` 或未收敛 `Revealing` 且 `!policy.reduced_motion` 时为 `true`，`PendingDelay`、`Ready` 与 `reduced_motion == true` 恒为 `false`，杜绝静默期与减弱动效期空转；
  - `MotionPolicy::reduced_motion == true` 下保留 T1/T2 离散切换计时（全程静态帧），数据就绪且满足 `min_visible_ms` 后 `0ms` 瞬切至 `Ready`。

### 4. 解析矢量旋转加载按钮（`ButtonDesc::with_loading`）

- 将 `ButtonDesc::with_loading(true)` 原先的静态 360° `PrimType::Stroke` 升级为 2 个解析矢量 `primitive::arc_stroke`（半透明轨道环 + 108° 旋转主弧，恒定 2 个 `PrimType::Arc` 图元与 2 条载荷），并新增 `loading_phase: f32` 与 `with_loading_phase`。
- `UiWidget for ButtonDesc` 的状态升级为 `SpinnerState` 并实现 `tick` 与 `supports_tier2_direct_patch`：
  - `self.loading && !policy.reduced_motion` 时按标准角速度推进相位并返回 `WidgetTickOutcome { repaint: true, relayout: false, keep_animating: true }`，仅原地补丁弧线载荷，不触发布局；
  - `policy.reduced_motion == true` 时相位归零绘制静态弧并立即回落 `WidgetTickOutcome::IDLE`；
  - 非加载态恒返回 `WidgetTickOutcome::IDLE` 且零额外开销。

### 5. 全局加载延迟策略与设置中心单一注入闭环（Spec #1885 / #1887）

- **纯值运行时策略与持久化设置**：
  - `unbound-theme` 提供 `LoadingFeedbackPolicy { delay_ms: u32, min_visible_ms: u32 }`（`Copy` 纯值，默认 `250ms` / `200ms`，构造与解析统一钳制至 `0..=2000ms`，与 `LoadingGateConfig::from_policy` 无损映射）以及 `LoadingFeedbackSettings`（支持 `serde(default)` 持久化与 `resolve_policy()`）；
  - `unbound-app` 以 `AppContext::apply_loading_feedback_settings`（及 `AppRuntime` / `MultiWindowCoordinator` 代理）作为唯一运行时注入入口，同时通过 `AppContext::loading_feedback_policy()` 向所有加载宿主与内置控件广播当前全局策略。
- **设置中心单一用户控件（`PromptsAndBehavior`）**：
  - 在内置「提示与行为（`PromptsAndBehavior`）」模块内仅暴露 1 个用户可见控件——**加载延迟（`Loading Delay`）** `Slider`（`0..=1000ms`、步长 `50ms`、默认 `250ms`，数值标签按 `"{effective_delay_ms} ms"` 渲染，`0 ms` 即零延迟立即显示占位，覆盖 5 语种文案并接入 `SettingsSearchIndex`），将防闪烁 `min_visible_ms` 保留为框架内部参数，避免向用户暴露冗余技术旋钮。

### 6. `TreeView` 原生延迟骨架行与零等待取消契约（Spec #1885 / #1888）

- **`TreeViewState` 稀疏节点级 `loading_gates`**：
  - 节点处于 `expanded && !is_loaded && is_loading` 时自动挂载稀疏 `LoadingGateState`，默认无感继承 `ctx.loading_feedback_policy()`（同时保留显式 `set_loading_feedback_policy_override(Option<LoadingFeedbackPolicy>)` 局部覆写能力）；
  - 静默等待期（`< delay_ms`）不渲染骨架且 `has_active_animations()` 恒为 `false`，仅通过 `TreeViewState::next_discrete_wake_ms()` 向运行时注册单次离散唤醒（`AnimationDemand::After`），实现 0-FPS 零空转；
  - 越过 `delay_ms` 后，在目标父节点下方**虚拟注入 3 条等高树形骨架行**（`depth = parent.depth + 1`，由 `16×16` 圆角图标块 + 宽度比例 `[0.62, 0.46, 0.54]` 的标签条组成，经 `emit_tree_skeleton_row` 复用 `SkeletonDesc::render_with_policy` 与全局同步 `ShimmerClock` 相位），绝不污染 `TreeViewState::order` 数据集；
  - 懒加载完成后严格遵守 `min_visible_ms` 最短停留防闪烁，随后以 `120ms` `SurfaceFade` 交叉淡变（`CrossFade`）切换为真实子节点；若在 `PendingDelay` 或骨架 `Visible` 期间用户折叠该父节点，立即零等待销毁门控与骨架行。

### 7. Fluent 2 预乘扫光根治、专用不透明令牌、物理统一波前与 `TileGrid` 预设（2026-12-16 演进补充，Spec #2022）

- **GPU 线性预乘渐变插值（`unbound-gpu`）**：`shaders/common.glsl::gradient_color()` 全局由非预乘（straight）RGBA `mix` 切换为线性预乘 Alpha 插值并在 `pm.a > 1e-6` 时解预乘返回 straight RGBA，同步经 `glslc --target-env=vulkan1.3 -O` 重编并通过 `spirv-val` 校验签入 `uber.frag.spv` 与 `exploded_uber.frag.spv`，根治跨透明度渐变色标在暗色背景上的二次抛物线双白峰与暗凹槽。
- **专用不透明骨架语义令牌（`unbound-theme`）**：新增 `Token::SKELETON_BASE`（槽位 154）与 `Token::SKELETON_SHIMMER`（槽位 155），全主题采用不透明实色（Win11 Dark `#2E2E2E`/`#3E3E3E`、Win11 Light `#E6E6E6`/`#F5F5F5`、HighContrast `#262626`/`#484848`），在 Opaque 与 Transparent Mica 窗口下表现一致。`SkeletonDesc` 静态/减弱动效态回退为 `Token::SKELETON_BASE`，动画态采用 `(Token::SKELETON_BASE, Token::SKELETON_SHIMMER)`。
- **纯水平 `0°` 物理像素统一波前（`unbound-widgets`）**：移除归一化 UV 纵向偏移分量（固定 `p0.y == p1.y == 0.0`），以 `SKELETON_SHIMMER_BAND_PX = 220.0`、`SKELETON_DEFAULT_WAVE_SPAN_PX = 960.0`、`SKELETON_PERIOD = 1.8`、`SKELETON_ACTIVE_DUTY = 0.84`（尾部约 16% 纯底色静息缓冲）与 `SKELETON_SHIMMER_EXPONENT = 1.25` 驱动跨任意宽高比等速扫光。`SkeletonDesc` 增量提供 `.with_wave_span` / `.with_wave_bounds`，`SkeletonPreset::layout` 与 `LoadingPlaceholder` 自动注入容器原点与跨度，完全兼容 Tier 2 直接补丁且不触发 relayout。
- **通用 `TileGrid` 预设与合规收口**：新增 `SkeletonPreset::TileGrid { columns, count, tile_height, gap, leading_size }`（左侧方形图标占位 + 右侧主/副两行文本占位）及 `SkeletonPreset::tile_grid`；将 `CardGrid` 媒体块与 `DetailSplit` 主图块圆角由 `6.0` 修正为 `8.0`；将运行时 `SkeletonBoxWidget` / `SkeletonPresetWidget` 的 `tick` 与 `supports_tier2_direct_patch` 门控统一为 `policy.should_snap_for(MotionCategory::Decorative, false)`。

## 不变量与验证

1. **图元与载荷恒定性不变量**：动画态 `SkeletonDesc` 恒定 1 图元 + 1 `GRADIENT_MIRRORED` 载荷（纯水平 `p0.y == p1.y == 0.0`、`exponent = 1.25`）；静态/`Decorative` 关闭态回退为 1 个 `Token::SKELETON_BASE` 块 + 0 载荷；加载态 `ButtonDesc` 恒定增加 2 `PrimType::Arc` + 2 载荷；跨帧推进相位绝不增减图元/载荷数量，兼容 Tier 2。
2. **预乘单调性与物理等速不变量**：线性预乘渐变合成亮度在 `t ∈ [0, 1]` 内严格单调无双峰溢出；同一容器/视口波前下任意宽高比骨架块保持 `220dp` 恒定物理带宽与一致物理移动速度。
3. **静默期与减弱动效 0-FPS 不变量**：`LoadingGateState::needs_continuous_animation` 在 `PendingDelay`、`Ready` 与 `should_snap_for(MotionCategory::Decorative, false) == true` 时恒为 `false`，运行时 `SkeletonBoxWidget` / `SkeletonPresetWidget` / `HostLoadingPlaceholderWidget` 在 `Decorative` 关闭时立即返回 `WidgetTickOutcome::IDLE`；离散阈值统一由 `next_discrete_wake_ms` 精确暴露。
4. **共享最短停留预算不变量**：T1 与 T2 共享自 T1 显现起算的单次 `min_visible_ms`，T2 升级不重置停留计时。
5. **虚拟骨架零污染不变量**：`TreeView` 懒加载骨架行仅在视觉投影与渲染层虚拟注入，绝不写入 `TreeViewState::order`，折叠取消后零残留。
6. **着色器与单测门禁**：`uber.frag.spv` / `exploded_uber.frag.spv` 经 `glslc` 编译并通过 `spirv-val` 校验；`unbound-gpu`、`unbound-widgets` 与 `unbound-app` 单元测试及集成测试全覆盖上述所有不变量。

## 淘汰方案与权衡

- **在 CPU 侧用多段矩形或透明度渐变条拼装扫光**：图元数暴涨、无法沿圆角精确裁切且难以抗锯齿；片元着色器内 1 bit 对称钟形包络仅增加数条标量 ALU 指令即可实现像素级平滑羽化。
- **在 `LoadingGateConfig` 内直接内嵌带 `Vec` 的 `SkeletonPreset`**：会破坏 `LoadingGateConfig: Copy` 与现有 `const fn` 配置入口；拆分为 `LoadingTierPolicy`（视觉 + 策略）与 `LoadingGateConfig`（`Copy` 纯时间窗配置）兼顾表达力与零破坏兼容。
- **在按钮加载态直接手写多段直线近似圆弧**：违反无点阵/折线拼弧门禁；复用 `primitive::arc_stroke`（`PrimType::Arc`）在 12px 小尺寸下仍保持解析抗锯齿与圆头端帽。
- **把 `TreeView` 骨架占位塞进真实节点列表 `order`**：会破坏键盘导航、选区索引与增量补丁映射；保持 `order` 纯净并在布局/渲染层按父节点 `loading_gates` 虚拟投影 3 条骨架行，兼顾零侵入与自动继承全局延迟策略。
