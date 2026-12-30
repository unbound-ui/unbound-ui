# ADR-0175: M3 游戏级美术原语（9-Slice）、安全 CustomDraw / Slang 材质钩子与零耦合交互动效音频语义流

- **状态**：已采纳（M3 实施基线，对应北极星 `unbound-ui/unbound-ui#2909`）
- **日期**：2026-12-30
- **关联议题**：`#2909`（北极星）、`#3061`（M3-T1）、`#3062`（M3-T2）、`#3063`（M3-T3）
- **关联决策**：ADR-0093（`CustomViewportPass` v2 与 `unbound-3d` 解耦边界）、ADR-0123（分类动效策略与显隐动画）、ADR-0169（三层自定义主题与 512 槽位 `ThemeLut` 分区）
- **跨仓对齐**：`unbound-ui/unbound-3d#197`（3D 渲染轨 R0–R5 已结项）

---

## 1. 背景与问题

在 `unbound-ui` 面向游戏场景的深度自定义规划（`#2909`）中，M1/M2 已完成 512 槽位 `ThemeLut`（`256..=511` 自定义槽位，ADR-0169）、全量 17 类 `WidgetStyleKind` 与 `SurfaceChrome` 接入，以及 Mesa Lavapipe 视觉硬门禁（`visual-theme-gate`）。

但在真正承接游戏 HUD、技能栏、背包、对话框架与非桌面菜单皮肤时，图形原语与交互反馈仍存在三块关键缺口：

1. **9-Slice（九宫格纹理背景）未闭环**：`crates/unbound-gpu/src/nine_slice.rs` 与 `ui_atlas.rs` 虽已存在底层拆片与图集绑定原型，但缺少线性空间颜色调制（Tint）、DPI 源密度缩放与防渗色保护、GPU 子矩形平铺快路径（当前 CPU 细分最多发 `256 × 256` 个四边形，破坏合批），且未暴露给 `Draw2dCommand` 与 `SurfaceChrome`。
2. **安全 2D `CustomDraw` / Slang 着色器扩展点不完整**：`crates/unbound-gpu/src/ui_shader.rs` 仅提供离屏 `CustomUiShaderPass`（复用 `CustomViewportPass`），缺少主 2D Pass 内联低开销自定义材质接缝，且自定义着色器无法直接只读采样宿主 `ThemeLut`（含 `256..=511` 自定义游戏色槽）与统一帧头。
3. **非桌面动效与交互音频钩子缺失**：`unbound-anim` 现有缓动曲线以桌面单调曲线为主，`ControlBehavior` 仅返回状态机迁移结果 `ControlBehaviorOutcome { state, activated }`，缺少供上层 `unbound-engine` 对接 `unbound-engine-audio` 与游戏反馈动效的领域中性语义事件流。

---

## 2. 架构决策

### 2.1 决策一：9-Slice 全链路原语设计（不破合批、不破 L3 视觉门禁）

在现有 `unbound-gpu::nine_slice` 与 `UiAtlasBinder` 基础上补齐四项契约：

1. **零额外载荷字节的线性空间 Tint 调制**
   - 在 `unbound-gpu::data` 与 `shaders/common.slang` 的 `GpuPayload.flags` 空闲位新增 `IMAGE_FLAG_TINT = 1 << 18`（不改变 64B `GpuPrimitiveInstance` 与 48B `GpuPayload` 内存布局）。
   - 当 `PrimType::Image` 置位 `IMAGE_FLAG_TINT` 时，复用 `Prim.fill_token_or_uv`：
     - 若 `PrimFlags::DIRECT_RGBA_FILL` 置位，按 `unpack_srgb_rgba8` 解码为线性 RGBA；
     - 否则按 `theme_color_for(pc, prim.fill, use_opaque)` 查询 `ThemeLut`（原生支持 `256..=511` 自定义游戏主题槽位）。
   - 在 `uber.frag.slang` 中将采样纹素（线性空间）与 Tint 颜色逐通道相乘，零额外描述符、零合批打断。
2. **DPI 无损缩放与图集半纹素防渗色**
   - 引入显式 `source_dpi_scale: f32`（例如 `@2x` 贴图源密度为 `2.0`），逻辑边角尺寸按 `inset_dp = inset_px / source_dpi_scale` 计算，并随 `target_rect` 过小时按比例均匀收缩，确保在 `1.0x / 1.25x / 1.5x / 2.0x` DPI 下边角清晰无拉伸。
   - 对位于 `UiAtlasBinder` 图集页内的子矩形施加 `0.5 / atlas_dim` 半纹素内缩（half-texel inset），消除双线性过滤下的相邻精灵渗色。
3. **GPU 子矩形单图元平铺快路径**
   - `NineSliceFillMode::Tile` 复用已有的 `GpuPayload::with_image_subrect_tiling(tile_uv0, tile_uv1)`（`IMAGE_FLAG_SUBRECT_TILE = 1 << 14`），边与中心各仅发射 1 个 `PrimType::Image` 图元，在片元着色器内完成子矩形 UV 周期折叠。
   - 任意尺寸的 9-Slice 最多发射 **9 个** `PrimType::Image` 实例（相比 CPU 细分上限 65,536 个图元降低四个数量级），完全融入 Uber 单 Pass 合批管线。
4. **上层控件与表面系统接入**
   - `crates/unbound-widgets/src/draw_list.rs` 新增 `Draw2dCommand::NineSlice`，承接图集槽位/资产 ID、`NineSliceInsets`、`NineSliceFillMode`、`Draw2dColor` Tint、`source_dpi_scale`、`radii`、`opacity`。
   - `SurfaceChrome` 预留可选 9-Slice 背景槽位；未配置时维持桌面默认 `RoundedRect` 渲染路径，保证现有 L3 视觉门禁零回归。

### 2.2 决策二：安全 2D `CustomDraw` / 自定义材质与 Slang Shader 钩子接缝

遵循 **不暴露裸 `ash::vk` 句柄**、**复用 `ThemeLut` `256..=511`** 与 **与 `unbound-3d` 零冲突隔离** 三条铁律：

1. **双形态分层：内联 2D 材质 + 离屏特效通道**
   - **内联 2D `CustomMaterial`（新增，面向高频游戏 UI 特效）**：适用于发光描边（Glow Outline）、流光渐变（Shimmer）、雷达/冷却扇形遮罩（Radial Cooldown）等无需独立离屏纹理的控件特效。调用方通过纯安全描述符 `UiCustomMaterialDesc` 注册获取不透明句柄 `UiCustomMaterialId`，在 2D 绘制流中提交 `CustomMaterialDraw { rect, material_id, params: UiShaderParamBlock, blend_mode, opacity }`。
   - 渲染器在主 2D Dynamic Rendering Pass 内仅对连续自定义材质区间执行局部冲刷（Flush），继承当前活动 `GpuClipNode` 的 AABB/Scissor 裁剪，绘制完成后立即恢复 Uber 管线合批。
   - **离屏 `CustomUiShaderPass`（保留并升级）**：继续服务需要多 Pass 或离屏采样目标的重型特效。
2. **标准 Slang 绑定 ABI（`shaders/ui_custom_material.slang`）**
   - `PushConstants`（`<= 128B`）：由框架前导注入矩形几何与材质局部参数，严禁超出 Vulkan 最小保证上限。
   - `set = 0, binding = 0`：用户 `UiShaderParamBlock`（按 `frames_in_flight` 环形隔离，按 `min_uniform_buffer_offset_alignment` 对齐，上限 `64 KiB`）。
   - `set = 0, binding = 1`：只读宿主 `UiShaderFrameHeader`（含 `viewport_size`、`dpi_scale`、`time_scaled`、`time_unscaled` 及只读 `theme_lut_bda` 指针），使 Slang 自定义材质可通过 `sample_theme_lut(uint slot)` 直接采样 `ThemeLut` `0..=511`（尤其是 `256..=511` 自定义槽位），无需 CPU 每帧手动搬运颜色。
   - `set = 1`：只读宿主 Bindless 图集（复用现有 `UI_SHADER_BINDLESS_SET_INDEX = 1`）。
3. **资源生命周期与 Fail-Fast 安全边界**
   - 注册期严格校验 SPIR-V 魔数（`0x0723_0203`）、4 字节对齐、入口点合法性与参数块尺寸上限；不合法即返回 `UiShaderError`，绝不触发未定义 Vulkan 行为。
   - `hot_reload` 递增 `revision` 并将旧管线推入按 `frames_in_flight` 延迟回收队列；`DeviceLost` 重建时从 `UiShaderRegistry` 确定性重建全部活跃 2D 材质管线。
   - 所有 2D 材质 UBO 与管线显存计入独立分类 `VramCategory::UiCustomShader`。
4. **与 `unbound-3d#197`（ADR-0093）的硬隔离边界**
   - `unbound-3d` 仅通过 `CustomViewportPass` v2（`RenderTargetMode::ExternalGraph` / `HostManaged`）合成 3D 视口。
   - M3 的 2D `CustomMaterial` 拥有独立的管线缓存、描述符池与 `VramCategory`，不共享 3D RenderGraph、深度/模板附件或 `ViewportId` 命名空间；`unbound-ui` 保持零 `unbound-3d` 依赖与零 3D 字段污染。

### 2.3 决策三：非桌面动效扩展与零音频耦合交互语义钩子

1. **非桌面游戏动效原语（`unbound-anim`）**
   - 新增 `GameEasingCurve`：`BackOut`（弹性过冲）、`ElasticOut`、`BounceOut`、`Stepped(u16)`（像素风/复古分步曲线），与桌面默认单调 `EasingToken` 正交共存。
   - `Animator` 支持注入自定义 `SpringSpec { stiffness, damping, mass }`（不局限于 4 档桌面 `SpringPreset`）。
   - 新增 `SpriteFrameTrack`（序列帧索引步进器，支持帧率、循环模式与触发重播）。
   - 所有新动效均接入双时钟契约（`AnimClockKind::Unscaled` 保证游戏暂停菜单在 `time_scale = 0` 下正常播放）与 `MotionPolicy::reduced_motion` 降级策略（非关键装饰动效自动瞬切或退化为短淡入）。
2. **领域中性 UI 交互语义事件流（严禁任何音频后端依赖）**
   - 定义纯数据事件 `UiInteractionEvent`：
     - `widget_id: u64`、`role: InteractionRole`
     - `kind: UiInteractionKind`（`HoverEnter` / `HoverLeave` / `PressDown` / `PressRelease` / `Activate` / `FocusGain` / `FocusLoss` / `Open` / `Close` / `ValueChange { normalized: f32, delta: f32 }` / `ValidationReject`）
     - `semantic_tag: Option<Cow<'static, str>>`（供游戏侧映射具体音效资产，如 `"ui.confirm"`、`"ui.tab"`）
     - `intensity: f32`（`0.0..=1.0`，用于力度/连击映射）
     - `screen_pos_norm: [f32; 2]`（`[0.0, 1.0]`，供上层音频引擎可选做立体声声像定位）
     - `timestamp_unscaled_ms: u64`
   - 由 `ControlBehavior`（遵循 ADR-0169 命名规范，不使用 `Headless` 命名）状态迁移与弹窗/浮层开关生命周期统一发射至帧内有界环形队列 `UiInteractionStream`。
   - **性能与解耦硬约束**：
     - 无订阅者时零堆分配短路；
     - `unbound-ui` 全工作区 **严禁** 引入 `unbound-engine-audio`、`rodio`、`cpal`、`kira`、FMOD 或任何操作系统音频库；上层 `unbound-engine` 每帧 `drain()` 事件流并自主分发给 `unbound-engine-audio` 或游戏侧反馈系统。

---

## 3. 范围互斥的 M3 拆单计划

| 工单 | 标题 | Domain | Scope Lock（严格互斥） | L3 Mesa Lavapipe 验证重点 |
| --- | --- | --- | --- | --- |
| `#3061` | `[M3-T1]` 9-Slice 全链路美术原语补齐 | `gpu` | `nine_slice.rs`, `ui_atlas.rs`, `data.rs`, `common.slang`, `uber.frag.slang`, `draw_list.rs`, `surface_chrome.rs`, `ui_atlas_and_shader_hook.rs` | Stretch/Tile、`Token::custom(256)` 与 RGBA8 Tint、`1.0x/2.0x` DPI 无损缩放与防渗色 |
| `#3062` | `[M3-T2]` 安全 2D CustomDraw / 自定义材质与 Slang Shader 钩子接缝 | `gpu` | `ui_shader.rs`, `custom_material.rs`(gpu/widgets/app), `ui_custom_material.slang`, `renderer.rs`, `vram.rs` | Glow Outline / Shimmer / Radial Cooldown 三参考材质、`GpuClipNode` 裁剪与 `ThemeLut 256..=511` 热更新 |
| `#3063` | `[M3-T3]` 非桌面游戏动效曲线扩展与领域中性交互音频语义钩子 | `anim` | `tokens.rs`, `curves.rs`, `sprite_track.rs`, `control_behavior.rs`, `interaction_hook.rs`, `interaction_stream.rs` | 过冲/分步/序列帧关键帧与 `MotionPolicy::reduced()` 降级帧快照、事件流与视觉同帧对齐 |

---

## 4. 后果与风险控制

- **正面收益**：为游戏皮肤提供原生 9-Slice（`<= 9` 图元）、安全可热更的 2D Slang 自定义材质（直读 `ThemeLut 256..=511`）及非桌面动效/音效语义流，使 `#2909` 的 L2/L3 游戏定制能力落地闭环。
- **风险与兜底**：
  - 9-Slice 与 `CustomMaterial` 均维持桌面默认路径零行为变更，并纳入 Mesa Lavapipe 软光栅 L3 视觉硬门禁（`UNBOUND_TEST_GPU=cpu UNBOUND_L3_REQUIRED=1 UNBOUND_REQUIRE_VULKAN_VISUAL=1`）；
  - 2D 自定义材质与 `unbound-3d` 的 `CustomViewportPass` v2 保持资源/管线/命名空间三隔离，零跨轨冲突；
  - 交互事件流纯数据、零音频依赖，杜绝音频后端泄漏进 `unbound-ui`。
