# ADR-0113：框架级柔和流光骨架屏、分级加载门控（`LoadingTierPolicy`）与解析旋转加载按钮

- **状态**：已采纳（2026-12-14）
- **关联工单**：`unbound-ui/unbound-ui#1618`、`#1619`、`#1620`
- **关联 ADR**：ADR-0037（动效令牌与 `MotionPolicy`）、ADR-0062（`ScrollPersistence` 与延迟滚动恢复）、ADR-0107（声明式动画保活与局部重绘）、ADR-0110（内容切换宿主与 `LoadingGateState`）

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

## 不变量与验证

1. **图元与载荷恒定性不变量**：动画态 `SkeletonDesc` 恒定 1 图元 + 1 `GRADIENT_MIRRORED` 载荷；加载态 `ButtonDesc` 恒定增加 2 `PrimType::Arc` + 2 载荷；跨帧推进相位绝不增减图元/载荷数量，兼容 Tier 2。
2. **静默期与减弱动效 0-FPS 不变量**：`LoadingGateState::needs_continuous_animation` 在 `PendingDelay`、`Ready` 与 `reduced_motion == true` 时恒为 `false`；离散阈值统一由 `next_discrete_wake_ms` 精确暴露。
3. **共享最短停留预算不变量**：T1 与 T2 共享自 T1 显现起算的单次 `min_visible_ms`，T2 升级不重置停留计时。
4. **着色器与单测门禁**：`uber.frag.spv` / `exploded_uber.frag.spv` 经 `glslc` 编译并通过 `spirv-val` 校验；`unbound-gpu` 与 `unbound-widgets` 单元测试及集成测试全覆盖上述所有不变量。

## 淘汰方案与权衡

- **在 CPU 侧用多段矩形或透明度渐变条拼装扫光**：图元数暴涨、无法沿圆角精确裁切且难以抗锯齿；片元着色器内 1 bit 对称钟形包络仅增加数条标量 ALU 指令即可实现像素级平滑羽化。
- **在 `LoadingGateConfig` 内直接内嵌带 `Vec` 的 `SkeletonPreset`**：会破坏 `LoadingGateConfig: Copy` 与现有 `const fn` 配置入口；拆分为 `LoadingTierPolicy`（视觉 + 策略）与 `LoadingGateConfig`（`Copy` 纯时间窗配置）兼顾表达力与零破坏兼容。
- **在按钮加载态直接手写多段直线近似圆弧**：违反无点阵/折线拼弧门禁；复用 `primitive::arc_stroke`（`PrimType::Arc`）在 12px 小尺寸下仍保持解析抗锯齿与圆头端帽。
