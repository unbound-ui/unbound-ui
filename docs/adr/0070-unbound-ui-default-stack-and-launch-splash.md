# `unbound-ui` 应用默认栈与单窗口同宿启动画面

**Status**: accepted

我们为 `unbound-ui` 高层入口确立了开箱即用的 **应用默认栈（App Default Stack）** 与 **单窗口同宿启动画面（Launch Splash）** 架构：外部桌面应用只需通过 `AppConfig::default()` 启动，即可自动获得 Win11 正式无边框自绘标题栏（`TitleBarChrome` + 46×32 贴边三键 + 独立语义关闭按钮色 `CAPTION_CLOSE_HOVER`/`CAPTION_CLOSE_PRESSED`/`ON_CAPTION_CLOSE` + 16px 左侧应用图标）、默认 Mica 云母后景（支持透明预乘合成，不支持环境无感回退不透明底色与不透明标题栏）、跟随系统深浅色主题（`ThemePreference::System` + `PlatformEvent::ThemeChanged`）、统一多分辨率 `AppIcon` 图标管线、零白屏首帧同宿启动画面，以及高层 `NavigationShell` 导航视图壳层。

## Considered Options

1. **要求业务应用在启动代码中手动拼装标题栏、云母、主题监听与图标上传**：样板代码超过数百行，极易出现非客户区热区偏移、失焦对比度缺失、深色模式关闭按钮底色失真或冷启动白屏闪烁。
2. **使用独立的第二启动窗口（Splash Window）承载启动画面**：跨窗口切换会产生任务栏图标闪烁、焦点抢占、窗口几何跳变与双 Vulkan Surface 创建开销，违背单窗口流畅过渡目标。
3. **仅在高层 `unbound-ui` 内提供单窗口默认栈，底层平台与控件保持无状态组合原语**：由 `unbound-platform` 提供跨平台多分辨率 `WindowIcon` 与 Win32 `WM_SETICON` 支持，`unbound-theme` 固化独立的关闭按钮语义令牌，`unbound-widgets` 为 `TitleBarChrome` 增加透明背景开关，`unbound-ui` 负责编排零白屏建窗、Mica 能力探测与优雅回退、单窗口启动画面状态机及 `NavigationShell` 封装。

## Consequences

- **零样板默认体验**：`AppConfig::default()` 默认启用 `custom_title_bar: true`、`backdrop: BackdropPreference::Mica`、`theme_preference: ThemePreference::System`、`show_title_bar_icon: true` 与 `splash: SplashConfig::default()`；当运行在无 DWM 云母能力的环境时，自动将清屏 alpha 恢复为 `1.0` 并切换为不透明标题栏，避免黑窗或透明空壳。
- **零白屏冷启动与确定性生命周期**：窗口以 `visible: false` 创建，在完成 DWM 暗色/云母属性下发、图标纹理上传与首帧启动画面呈现后再调用 `window.set_visible(true)`；`SplashController` 状态机完全纯 CPU 可测，统一治理双阶段就绪（`StartupHandle::mark_ready` / `UnboundApp::startup_ready`）、最短防闪烁驻留（`180ms`）、最大超时兜底（`5s`）与减弱动态效果尊重。
- **统一图标资产管线**：同一份 `AppIcon`（默认兜底内置 256×256 + 32×32 PNG）同时驱动任务栏/Alt+Tab 图标、标题栏左侧 16px 图标与启动画面居中大图标，消除多套图标资源不一致。
- **高层导航壳层开箱即用**：`NavigationShell` 封装 `NavigationViewDesc` 与 `NavigationViewState`，提供云母透明导航轨、右侧圆角内容区矩形计算、悬停/点击路由与 `UiCanvas` 一键绘制，同时保留底层描述符逃生舱。

## 2026-12-04 演进修订：浅/深双态默认图标与启动画面下沉至 `unbound-app`

- **浅/深双态应用图标（Theme-Adaptive App Icon）**：`WindowConfig` 新增可选 `dark_window_icon` 与 `resolved_window_icon(dark)`；`AppIcon::framework_default()` 内置浅色与深色两套多分辨率（256×256 + 32×32）默认图标资产。无论是 `unbound-ui` 还是 `unbound-app`（`MultiWindowRunner` / `WindowedRunner`），均在建窗与运行期深浅主题切换时自动热更新任务栏/Alt+Tab 窗口图标（`WM_SETICON`）及启动画面居中大图标。
- **启动画面生命周期下沉至 `unbound-app`**：`SplashConfig`、`SplashController`、`StartupHandle` 与 `compose_splash_overlay` 已在 `unbound-app::splash` 提供，使多窗与单窗桌面运行器通过 `MultiWindowConfig::with_splash(...)` 原生获得零白屏冷启动（`visible: false` → 首帧提交后 `set_visible(true)` → 平滑淡出）与框架默认双态图标，同时保持高层 `unbound-ui` 零破坏兼容。

## 2026-12-13 演进修订：零白屏延迟显窗直出主壳、启动画面转 opt-in 与不透明阶段跳过底层渲染

随着框架推进极速瞬开架构（详见 ADR-0096），原默认栈中强制施加的 `180ms` 最短驻留与 `180ms` 淡出（合计 `360ms`）本身已成为冷/热启动的主要延迟来源，因此对默认启动契约作出如下演进修订：

- **默认「零白屏延迟显窗 + 首帧直出真实主壳」**：`AppConfig::default()`、`MultiWindowConfig` 与 `WindowRunner` 统一保持延迟显窗（`visible: false` 建窗，直至首帧 Present 完成后调用 `window.set_visible(true)`），消除冷启动白屏与空壳闪烁；同时 `SplashConfig::default()` 改为 `SplashConfig::disabled()`，默认不再插入强制启动画面，首帧直接呈现可交互的真实主壳。
- **启动画面转为显式 opt-in**：需要承载长耗时异步初始化的应用仍可通过 `SplashConfig::enabled()` 显式开启单窗口同宿启动画面，保留原有 `StartupHandle::mark_ready`、最短防闪烁驻留、最大超时兜底与减弱动态效果尊重语义。
- **不透明 `SplashPhase::Showing` 阶段跳过底层渲染**：当应用显式启用启动画面且处于完全不透明覆盖阶段（`SplashPhase::Showing`）时，`SplashController::should_skip_underlying_frame()` 返回 `true`，宿主跳过底层 `runtime.frame(0.0)`（以 `FrameReport::empty()` 占位）与主应用 `view()` / 布局 / 文本排版计算，直至切入 `SplashPhase::FadingOut` 或 `SplashPhase::Done` 再恢复底层帧构建，消除不可见阶段的 CPU 浪费。
- **双态图标按主题按需懒解码**：`AppIcon::framework_default()` 升级为按主题懒解码（`OnceLock`），启动关键路径仅解码当前生效主题（浅色或深色）的 PNG 资产，另一套主题资产推迟至实际主题切换时再解码。
