# ADR-0081：运行时托管界面缩放浮层（ScaleOsd）与通用九宫格锚点（RectAnchor）

**Status**: accepted

**Related**: [ADR-0060（统一浮层通道与 Z 域分段）](0060-unified-overlay-surface-channel-and-z-band-invariants.md)、[ADR-0069（应用内亚克力材质管线）](0069-in-app-acrylic-material-and-multi-tier-backdrop-split.md)、[ADR-0070（unbound-ui 默认开箱栈与启动画面）](0070-unbound-ui-default-stack-and-launch-splash.md)

我们决定在 `unbound-app` 运行时默认托管 **界面缩放浮层（`ScaleOsd`）**，将其原地升级为基于 `OverlaySurface`（`ZBand::TopMost`）与应用内亚克力（`AcrylicPreset::Transient`）的横向胶囊反馈控件，并在 `unbound-math` 抽象通用的 9 宫格枚举 **`RectAnchor`** 供全仓浮层复用。浮层默认居中显示并通过 `1.0 / ui_scale` 对几何、字号、图标与描边执行完整反缩放，确保无论界面放大或缩小至何种比例，胶囊始终维持恒定物理可读尺寸（约 `216×52` OS 逻辑像素）并跟随全局透明与高对比度开关自动回退纯色底板。

## Considered Options

1. **由业务应用各自挂载 `ScaleOsd` 控件**：会导致外部桌面应用每次接入都要重复处理 `Ctrl+滚轮` 仲裁、倒计时、悬停保活与反缩放几何，且难以保证全生态一致的交互与视觉质感；因此改为 `unbound-app` 默认托管，同时通过 `AppConfig.scale_osd` / `ctx.set_scale_osd_enabled(bool)` 提供关闭与调参能力，并通过类 `UnboundApp::draw_splash` 风格的渲染钩子开放外观自定义。
2. **使用独立原生子窗（DWM 桌面亚克力）承载缩放提示**：无法采样主窗口内部 GPU 已绘制内容，且在跨平台/无头验证中增加窗口管理复杂度；因此坚持走主窗 `OverlaySurface` + `ZBand::TopMost` + `AcrylicPreset::Transient`。
3. **将九宫格锚点与 `unbound-canvas::select::Handle` 合并**：`Handle` 携带 8 方向拖拽光标语义与 `Rotate` 旋转手柄，强行合并会污染 `Center` / `Rotate` 分支并造成跨层依赖；因此将纯几何九宫格锚点 `RectAnchor` 下沉至 `unbound-math`，`Handle` 保持独立。
4. **窗口顶层无条件拦截 `Ctrl+滚轮` 与单一 `set_ui_scale` 接口**：无条件拦截会劫持画布/3D 视口的局部缩放手势，而单一 `set_ui_scale` 会在冷启动恢复持久化缩放比时首帧闪现胶囊；因此改为“画布/3D 视口优先消费、未消费回落全局 UI 缩放”，并拆分 `set_ui_scale`（唤醒浮层）与 `set_ui_scale_silent`（静默同步）。

## Consequences

- `unbound-math::RectAnchor` 成为全仓统一的九宫格定位原语，`ScaleOsd` 默认使用 `RectAnchor::Center` 并淘汰旧 4 项 `ScaleOsdAnchor`（可按需保留过渡别名）；既有 `EdgeAnchor` / `PerformanceMonitorCorner` 可无损映射。
- `unbound-app` 在单窗与多窗模式下均按窗口独立托管 `ScaleOsd` 生命周期（`1.6s` 自动淡出、悬停保活、移出 `0.8s` 淡出、窗口失焦恢复倒计时、点击外部不拦截且立即收起、`Esc` 关闭），中央数字常态无内框并在非 `100%` 时支持悬停单击复位 `100%`。
- 所有使用 `unbound-ui` 门面的应用开箱即得一致的界面缩放反馈，并可在不重写触发与状态机的前提下随时关闭或替换视觉外观。
