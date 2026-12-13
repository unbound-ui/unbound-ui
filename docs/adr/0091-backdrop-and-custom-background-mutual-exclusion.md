# ADR-0091: 窗口后景材质与自定义背景严格二选一架构

**Status**: accepted

我们确立 `unbound-ui` 窗口后景材质（`unbound-backdrop`）与自定义背景层（`BackgroundSettings`）之间的**严格二选一（Strict Mutual Exclusion）**架构边界：窗口后景材质仅在「跟随桌面（`FollowDesktop`）」模式下生效，切入任意自定义背景模式（`Picture` / `SolidColor` / `Slideshow` / `Video`）时运行时自动挂起窗口后景并由自定义背景层完全接管底板，同时彻底废弃隐式融合函数，引入独立的自定义背景模糊强度与清晰的可读性薄纱边界。

## 核心决策

1. **严格二选一边界**：
   - `BackgroundMode::FollowDesktop` 是窗口后景材质（`Mica` / `Tabbed` / `Acrylic` / `None`）的唯一生效模式，完全交由 `unbound-backdrop`（原生 DWM 优先，不支持时走引擎自绘回退）承载。
   - 一旦切入 `Picture` / `SolidColor` / `Slideshow` / `Video`，窗口后景材质退场，自定义背景层完全接管窗口底板，不再与窗口后景隐式融合或叠加。
   - 本架构与 ADR-0085 确立的应用内部容器「表面材质（`SurfaceStyle`：`Acrylic` / `Solid` / `Translucent` / `Flat`）」保持严格正交解耦。
2. **纯色底板清晰分工**：
   - **跟随桌面 + 后景材质无（`FollowDesktop` + `BackdropPreferenceKind::None`）**：专用于跟随当前深浅色与高对比度主题自动切换的标准中性不透明纯色底（不读取也不受 `solid_color` 影响）。
   - **纯色模式（`BackgroundMode::SolidColor`）**：专用于用户自定义的固定 RGB 色值（`solid_color`），无背景模糊、无额外全窗薄纱。
3. **彻底移除隐式融合，改为独立 `blur_strength`（零兼容层）**：
   - 彻底删除 `resolve_custom_backdrop_fusion` 与 `CustomBackdropFusionParams`（不保留兼容包装层）。
   - 在 `BackgroundSettings` 新增独立的 `blur_strength: f32`（范围 `0.0..=1.0`，默认 `0.0`，带 serde 默认值以无损兼容旧配置 JSON），仅作用于自定义媒体模式（`Picture` / `Slideshow` / `Video`，由 `BackgroundMode::is_custom_media()` 统一判定），通过纯函数 `background_blur_radius(blur_strength)` 映射为逻辑像素高斯模糊半径（`0.0` 精确对应 `0.0`）。
   - 默认 `blur_strength == 0.0` 实现自定义壁纸与视频清晰直出且零额外 GPU 模糊开销；仅当处于自定义媒体模式且 `blur_strength > 0.0` 时才提交纹理模糊请求。
4. **可读性薄纱边界收敛**：
   - `BackgroundSettings::effective_scrim_strength()` 仅在自定义媒体模式（`Picture` / `Slideshow` / `Video`）返回钳制后的 `scrim_strength`，在 `FollowDesktop` 与 `SolidColor` 下恒返回 `0.0`。
   - 设置页在 `Picture` / `Slideshow` / `Video` 下统一提供适应方式、背景模糊强度、不透明度与可读性薄纱强度调节；在 `FollowDesktop` 与 `SolidColor` 下不展示也不叠加额外全窗薄纱。
5. **运行时 DWM 挂起与无损恢复**：
   - 提供统一纯函数 `resolve_effective_backdrop_preference(mode, preference, theme, system_transparency_enabled)` 与 `SettingsState::effective_window_backdrop(...)`：仅当 `FollowDesktop`、非高对比度且系统透明开启时保留用户保存的 `appearance.backdrop`；切入任意自定义背景模式时，将下发给窗口的有效后景材质挂起为 `None`（释放 DWM 合成与实时模糊开销并防止透出桌面叠影），绝不篡改持久化保存的 `appearance.backdrop` 偏好；切回 `FollowDesktop` 时无损恢复。
6. **设置页信息架构收敛（保留持久化键路径）**：
   - 将「后景材质」选择控件从外观模块移入「个性化设置背景」卡片的 `FollowDesktop` 子项下，使设置层级与真实生效关系一致；底层持久化 JSON 字段 `appearance.backdrop` 保持原路径不变，确保零配置迁移破坏。

## Considered Options

1. **继续保留隐式融合函数并将后景材质并列留在外观模块**：导致用户切换自定义壁纸后误以为后景材质仍生效、无法清晰直出自定义图片/视频，且默认付出不必要的全屏模糊开销。
2. **在切入自定义背景时直接将持久化字段 `appearance.backdrop` 改写为 `None`**：虽能释放 DWM 开销，但会破坏用户原有偏好，切回「跟随桌面」时无法自动恢复此前的 Mica/Acrylic 选择。
3. **保留 `resolve_custom_backdrop_fusion` 兼容薄包装**：会留下两套语义冲突的背景模糊真相源，增加下游维护与心智负担，因此选择一次性彻底清理。

## Consequences

- **与 ADR-0079 / ADR-0085 / ADR-0111 的演进关系**：本 ADR 更新了 ADR-0079 与 ADR-0085 中外观设置页的控件归属，将「后景材质」收纳至背景模块的「跟随桌面」子项下（`appearance.backdrop` 持久化路径不变），同时完整保留 ADR-0085 的 `surface_style` 正交轴与只读系统透明策略闸门；后续 ADR-0111 在本 ADR 确立的 `FollowDesktop` 子项下引入连续「后景强度（`backdrop_strength`）」控制轴，继续严守本 ADR 的二选一挂起与零篡改持久化契约。
- **下游级联适配**：下游应用（如 `dunting`）需在级联升级中移除对 `resolve_custom_backdrop_fusion` / `CustomBackdropFusionParams` 的引用，改用 `BackgroundSettings::blur_strength`、`background_blur_radius` 与 `SettingsState::effective_window_backdrop()`。
